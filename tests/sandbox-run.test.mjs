import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const windows = process.platform === "win32";
const tool = fileURLToPath(new URL("../docs/local-skills/tools/sandbox-run." + (windows ? "ps1" : "sh"), import.meta.url));

// Record native arguments, including boundaries. A batch file would split --pull=never at '='.
// Simulate an image that disappears between a successful inspection and launch.
function fixture(t) {
  const root = realpathSync(mkdtempSync(join(tmpdir(), "consilium sandbox ")));
  t.after(() => rmSync(root, { recursive: true, force: true, maxRetries: 5 }));
  const bin = join(root, "bin");
  mkdirSync(bin);
  const env = { HOME: root, TEMP: root, TMP: root, TMPDIR: root, PATH: bin };
  const engine = name => join(bin, name + (windows ? ".exe" : ""));
  let shell = "/bin/bash";
  if (windows) {
    const { SystemRoot, ProgramFiles } = process.env;
    const system = join(SystemRoot, "System32");
    shell = join(system, "WindowsPowerShell", "v1.0", "powershell.exe");
    Object.assign(env, { SystemRoot, ProgramFiles, WINDIR: SystemRoot, USERPROFILE: root,
      ComSpec: join(system, "cmd.exe"), PATHEXT: ".EXE", SANDBOX_TOOL: tool });
    const source = join(root, "Engine.cs");
    writeFileSync(source, `class Engine {
      static int Main(string[] args) {
        System.IO.File.AppendAllText("calls.txt", string.Join("\\t", args) + "\\n");
        return args[0] == "run" ? 125 : 0;
      }
    }`);
    const compiler = join(SystemRoot, "Microsoft.NET", "Framework64", "v4.0.30319", "csc.exe");
    const build = spawnSync(compiler, ["/nologo", "/out:" + engine("docker"), source],
      { cwd: root, env, encoding: "utf8", timeout: 30_000 });
    assert.equal(build.status, 0, String(build.error ?? build.stdout + build.stderr));
  } else {
    writeFileSync(engine("docker"), "#!/bin/sh\nIFS='\t'\nprintf '%s\\n' \"$*\" >> calls.txt\n" +
      "if [ \"$1\" = run ]; then exit 125; fi\nexit 0\n", { mode: 0o700 });
  }
  const log = join(root, "calls.txt");
  function check(args, status) {
    rmSync(log, { force: true });
    const command = windows ? ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "RemoteSigned", "-Command",
      "[string[]]$a = ConvertFrom-Json -InputObject $env:SANDBOX_ARGS; & $env:SANDBOX_TOOL @a; exit $LASTEXITCODE"]
      : [tool, ...args];
    const result = spawnSync(shell, command, { env: { ...env, SANDBOX_ARGS: JSON.stringify(args) },
      cwd: root, encoding: "utf8", timeout: 10_000, killSignal: "SIGKILL", windowsHide: true });
    assert.ifError(result.error);
    assert.equal(result.status, status, JSON.stringify(args) + "\n" + result.stderr + result.stdout);
    if (status === 2) {
      assert.match(result.stdout, /Usage: sandbox-run/);
      assert.equal(existsSync(log), false, "invalid input must not contact an engine");
      return;
    }
    assert.match(result.stdout, /RESULT: exit 125 \(in the sandbox\)/);
    return readFileSync(log, "utf8").trimEnd().split("\n").map(line => line.split("\t"));
  }
  return { check, root, usePodman: () => renameSync(engine("docker"), engine("podman")) };
}

test("sandbox-run rejects a missing image operand or option before any engine call", t => {
  const { check } = fixture(t);
  for (const args of [
    ["--image"], ["--net", "--image"], ["--image", "", "echo"], ["--image", "--net", "echo"],
    ["--image", "two names", "echo"], ["--image", 'bad"name', "echo"], ["--image", "fixture:1"],
  ]) check(args, 2);
});

test("sandbox-run forbids implicit pulls after inspection, including with --net", t => {
  const { check, root, usePodman } = fixture(t);
  function expected(image, network) {
    return [["info"], ["image", "inspect", image],
      ["run", "--rm", ...network, "--cap-drop", "ALL", "--security-opt", "no-new-privileges",
        "--pids-limit", "512", "--memory", "4g", "--pull=never", "-v", root + ":/work", "-w", "/work",
        image, "sh", "-c", "echo fixture"]];
  }
  const image = "localhost:5000/example/test:1";
  assert.deepEqual(check(["--image", image, "--", "echo", "fixture"], 125), expected(image, ["--network", "none"]));
  usePodman();
  assert.deepEqual(check(["--net", "echo", "fixture"], 125), expected("debian:stable-slim", []));
});
