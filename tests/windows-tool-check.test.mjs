import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const windows = process.platform === "win32";
const system = windows ? join(process.env.SystemRoot, "System32") : "";
// Always exercise the Desktop edition on Windows. An explicitly supplied pwsh
// can repeat the process and pipe checks on Unix without using the user's PATH.
const shell = windows ? join(system, "WindowsPowerShell", "v1.0", "powershell.exe") : process.env.CONSILIUM_TEST_PWSH;
const script = fileURLToPath(new URL("../docs/local-skills/tools/tool-check.ps1", import.meta.url));

test("tool-check reads Git, stops a stalled program and drains both pipes before continuing", {
  skip: !shell && "Run on Windows or set CONSILIUM_TEST_PWSH to a PowerShell executable.",
}, (t) => {
  const dir = mkdtempSync(join(tmpdir(), "consilium tool-check "));
  t.after(() => rmSync(dir, { force: true, recursive: true, maxRetries: 5, retryDelay: 150 }));
  const bin = join(dir, "bin & tools!");
  mkdirSync(bin);
  const shadow = join(dir, "shadow tools");
  mkdirSync(shadow);
  const env = {
    HOME: dir, TEMP: dir, TMP: dir, TMPDIR: dir, PATH: [bin, shadow].join(windows ? ";" : ":"),
    POWERSHELL_TELEMETRY_OPTOUT: "1", GIT_CONFIG_NOSYSTEM: "1",
    GIT_CONFIG_GLOBAL: join(dir, "empty.gitconfig"), PROBE_PID: join(dir, "probe.pid"),
  };
  if (windows) {
    const { SystemRoot, ProgramFiles } = process.env;
    Object.assign(env, {
      SystemRoot, ProgramFiles, WINDIR: SystemRoot, USERPROFILE: dir, ComSpec: join(system, "cmd.exe"),
      PATH: [bin, join(ProgramFiles, "Git", "cmd"), shadow, system].join(";"), PATHEXT: ".COM;.EXE;.BAT;.CMD",
    });
    // A real process with a bounded lifetime, even if the probe fails to kill it.
    const fixture = join(dir, "slow.cs");
    writeFileSync(fixture, `class Slow {
      static void Main(string[] args) {
        if (args.Length != 1 || args[0] != "--version") return;
        System.IO.File.WriteAllText(System.Environment.GetEnvironmentVariable("PROBE_PID"),
          System.Diagnostics.Process.GetCurrentProcess().Id.ToString());
        System.Threading.Thread.Sleep(12000);
      }
    }`);
    const compiler = join(SystemRoot, "Microsoft.NET", "Framework64", "v4.0.30319", "csc.exe");
    const build = spawnSync(compiler, ["/nologo", "/out:" + join(bin, "gh.exe"), fixture],
      { cwd: dir, env, encoding: "utf8", timeout: 30_000 });
    assert.equal(build.status, 0, String(build.error ?? build.stdout + build.stderr));
    writeFileSync(join(shadow, "git.cmd"), "@echo off\r\necho incorrect shadow git\r\n");
    writeFileSync(join(shadow, "node.cmd"), "@echo off\r\necho incorrect shadow node\r\n");
    writeFileSync(join(bin, "node.cmd"), "@echo off\r\necho probe %~1\r\nfor /L %%i in (1,1,3000) do echo version details on a second pipe 1>&2\r\n");
    writeFileSync(join(bin, "java.cmd"), "@echo off\r\necho Picked up options 1>&2\r\necho stderr %~1 1>&2\r\n");
  } else {
    const stub = (name, body) => writeFileSync(join(bin, name), "#!/bin/sh\n" + body + "\n", { mode: 0o700 });
    stub("git", 'echo "git version fixture"');
    writeFileSync(join(shadow, "git"), "#!/bin/sh\necho incorrect shadow git\n", { mode: 0o700 });
    writeFileSync(join(shadow, "node"), "#!/bin/sh\necho incorrect shadow node\n", { mode: 0o700 });
    stub("gh", 'test "$1" = --version || exit 1\necho $$ > "$PROBE_PID"\nexec /bin/sleep 12');
    stub("node", 'echo "probe $1"\n/usr/bin/head -c 100000 /dev/zero >&2');
    stub("java", 'echo "Picked up options" >&2\necho "stderr $1" >&2');
  }
  const result = spawnSync(shell, ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "RemoteSigned", "-File", script],
    { cwd: dir, env, encoding: "utf8", timeout: 30_000, windowsHide: true });
  assert.equal(result.status, 0, String(result.error ?? result.stderr));
  assert.match(result.stdout, /^\s*git\s+git version /m);
  assert.match(result.stdout, /^\s*gh\s+<timed out/m);
  assert.match(result.stdout, /^\s*node\s+probe --version/m);
  assert.match(result.stdout, /^\s*java\s+stderr -version/m);
  assert.doesNotMatch(result.stdout, /incorrect shadow/);
  assert.match(result.stdout, /^Not found: .*\bnpm\b/m);
  const pid = Number(readFileSync(env.PROBE_PID, "utf8"));
  assert.ok(Number.isInteger(pid) && pid > 0);
  assert.throws(() => process.kill(pid, 0), { code: "ESRCH" }, "the timed-out process must be gone");
});
