// install.sh and install.ps1, run for real against an invented release: the programs that reach
// the network or the system are replaced by small stand-ins, and everything is in a temporary home.
import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const BASE = "https://github.com/Ag3nt47/consilium-ai/releases/download/v9.9.9/";
const program = (name, version = "9.9.9") => `#!/bin/sh\ncase "$1" in --version) echo "${name} ${version}" ;; install-cli) exit 0 ;; esac\n`;
const sha = (text) => createHash("sha256").update(text).digest("hex");
const posix = { skip: process.platform === "win32" && "a script for macOS and Linux" };

const release = (files, spaces) => JSON.stringify({
  url: "https://api.github.com/repos/Ag3nt47/consilium-ai/releases/1", tag_name: "v9.9.9", name: "Consilium v9.9.9",
  assets: Object.entries(files).map(([name, { text, digest = `sha256:${sha(text)}` }], id) => ({
    url: `https://api.github.com/repos/Ag3nt47/consilium-ai/releases/assets/${id}`, name,
    uploader: { login: "bot", url: "https://api.github.com/users/bot" }, digest, browser_download_url: BASE + name,
  })),
  body: 'Notes with {braces}, commas and "digest": "sha256:none".',
}, null, spaces);

const CURL = `#!/bin/sh
out=""; url=""
while [ $# -gt 0 ]; do case "$1" in -o) out="$2"; shift ;; -H) shift ;; http*) url="$1" ;; esac; shift; done
case "$url" in
  https://api.github.com/*) cat "$FIXTURE/release.json"; exit ;;
esac
file="$FIXTURE/files/\${url##*/}"
[ -f "$file" ] || { echo "curl: (22) 404" >&2; exit 22; }
if [ -n "\${STALL:-}" ] && [ "\${url##*.}" != png ]; then printf half > "$out"; : > "$FIXTURE/stalled"; exec sleep 60; fi
cat "$file" > "$out"
`;

function fixture(files, { system = "Linux", spaces } = {}) {
  const home = mkdtempSync(join(tmpdir(), "consilium-installer-"));
  const bin = join(home, "stand-ins");
  mkdirSync(join(home, "files"), { recursive: true });
  mkdirSync(join(home, "tmp"));
  mkdirSync(bin);
  const tool = (name, text) => { writeFileSync(join(bin, name), text); chmodSync(join(bin, name), 0o755); };
  tool("curl", CURL);
  tool("uname", `#!/bin/sh\n[ "$1" = -m ] && echo x86_64 || echo ${system}\n`);
  writeFileSync(join(home, "release.json"), release(files, spaces));
  for (const [name, { text }] of Object.entries(files)) writeFileSync(join(home, "files", name), text);
  const env = { ...process.env, HOME: home, FIXTURE: home, TMPDIR: join(home, "tmp"), PATH: `${bin}:${process.env.PATH}` };
  const target = join(home, ".local", "bin", "consilium.AppImage");
  return {
    home, tool, env, target,
    run: (more = {}) => spawnSync("bash", [join(root, "install.sh")], { env: { ...env, ...more }, encoding: "utf8" }),
    /** An older copy that works, to be kept or replaced. */
    installed() { mkdirSync(join(target, ".."), { recursive: true }); writeFileSync(target, program("consilium", "1.0.0")); chmodSync(target, 0o755); },
    version: () => execFileSync(target, ["--version"], { encoding: "utf8" }).trim(),
    /** Nothing half-made beside the app, and no temporary files. */
    tidy() {
      assert.deepEqual(readdirSync(join(target, "..")).filter((name) => name.includes(".new")), []);
      assert.deepEqual(readdirSync(join(home, "tmp")), []);
    },
    done: () => rmSync(home, { recursive: true, force: true }),
  };
}
const APP = { text: program("consilium") };

/** Starts the installer, waits for its download to be half done, and stops it. */
async function interrupted(f, signal) {
  const child = spawn("bash", [join(root, "install.sh")], { env: { ...f.env, STALL: "1" }, detached: true, stdio: "ignore" });
  const ended = new Promise((resolve) => child.on("exit", (code, by) => resolve(code ?? by)));
  while (!existsSync(join(f.home, "stalled"))) {
    assert.equal(child.exitCode, null, "the installer ended before its download");
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
  process.kill(-child.pid, signal);
  return ended;
}

test("install.sh installs, runs again, and takes the build's own file over the fixed-name copy", posix, () => {
  for (const spaces of [undefined, 2]) {
    const f = fixture({ "Consilium-Linux-x86_64.AppImage": { text: program("linuxdeploy") }, "Consilium_9.9.9_amd64.AppImage": APP }, { spaces });
    try {
      for (const time of ["first", "second"]) {
        const result = f.run();
        assert.equal(result.status, 0, `${time}: ${result.stderr}`);
        assert.equal(f.version(), "consilium 9.9.9");
        f.tidy();
      }
      assert.match(readFileSync(join(f.home, ".local/share/applications/consilium.desktop"), "utf8"), /^Exec=.*consilium\.AppImage$/m);
    } finally { f.done(); }
  }
});

test("install.sh says what went wrong, exits 1 and keeps the installed copy", posix, () => {
  const cases = [
    ["no file for this system", { "Consilium-macOS.dmg": APP }, /no AppImage for x86_64/],
    ["a wrong checksum", { "Consilium_9.9.9_amd64.AppImage": { ...APP, digest: `sha256:${"0".repeat(64)}` } }, /doesn't match its published checksum/],
    ["another program", { "Consilium-Linux-x86_64.AppImage": { text: program("linuxdeploy") } }, /doesn't start as Consilium/],
    ["a program that can't run", { "Consilium_9.9.9_amd64.AppImage": { text: "#!/bin/sh\nexit 127\n" } }, /doesn't start as Consilium/],
  ];
  for (const [name, files, message] of cases) {
    const f = fixture(files);
    try {
      f.installed();
      const result = f.run();
      assert.equal(result.status, 1, name);
      assert.match(result.stderr, message, name);
      assert.equal(f.version(), "consilium 1.0.0", name);
      f.tidy();
    } finally { f.done(); }
  }
  const f = fixture({ "Consilium_9.9.9_amd64.AppImage": APP });
  try {
    f.installed();
    rmSync(join(f.home, "files", "Consilium_9.9.9_amd64.AppImage"));
    const result = f.run();
    assert.equal(result.status, 1);
    assert.match(result.stderr, /Error:.* the download failed/);
    assert.equal(f.version(), "consilium 1.0.0");
    f.tidy();
  } finally { f.done(); }
});

test("install.sh says so when there is no checksum to check", posix, () => {
  const f = fixture({ "Consilium-Linux-x86_64.AppImage": { text: "x" }, "Consilium_9.9.9_amd64.AppImage": { ...APP, digest: null } });
  try {
    const result = f.run();
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stdout, /GitHub gives no checksum for this file, so it was not checked/);
  } finally { f.done(); }
});

test("install.sh stopped during its download leaves the installed copy, and a second run finishes", posix, async () => {
  for (const [signal, code] of [["SIGTERM", 143], ["SIGKILL", "SIGKILL"]]) {
    const f = fixture({ "Consilium_9.9.9_amd64.AppImage": APP });
    try {
      f.installed();
      assert.equal(await interrupted(f, signal), code);
      assert.equal(f.version(), "consilium 1.0.0", signal);
      if (signal === "SIGTERM") f.tidy();
      rmSync(join(f.home, "tmp"), { recursive: true });
      mkdirSync(join(f.home, "tmp"));
      const again = f.run();
      assert.equal(again.status, 0, again.stderr);
      assert.equal(f.version(), "consilium 9.9.9");
      f.tidy();
    } finally { f.done(); }
  }
});

test("install.sh cut short on its way in does nothing", posix, () => {
  const f = fixture({ "Consilium_9.9.9_amd64.AppImage": APP });
  try {
    const text = readFileSync(join(root, "install.sh"), "utf8");
    for (const part of [0.5, 0.8, 0.97]) {
      spawnSync("bash", [], { env: f.env, input: text.slice(0, Math.floor(text.length * part)) });
      assert.ok(!existsSync(f.target), `${part} of the script`);
      assert.deepEqual(readdirSync(join(f.home, "tmp")), []);
    }
  } finally { f.done(); }
});

// Only on Linux: on a real Mac the script would use the real /Applications.
test("install.sh swaps the Mac app and puts the old one back when the swap fails", { skip: process.platform !== "linux" && "needs a system without /Applications" }, () => {
  const f = fixture({ "Consilium-macOS.dmg": { text: "image" } }, { system: "Darwin" });
  const app = join(f.home, "Applications", "Consilium.app", "Contents", "MacOS");
  const version = () => execFileSync(join(app, "consilium"), ["--version"], { encoding: "utf8" }).trim();
  try {
    f.tool("hdiutil", `#!/bin/sh
[ "$1" = attach ] || exit 0
while [ $# -gt 0 ]; do [ "$1" = -mountpoint ] && at="$2"; shift; done
mkdir -p "$at/Consilium.app/Contents/MacOS"
cp "$FIXTURE/files/consilium" "$at/Consilium.app/Contents/MacOS/consilium"
`);
    f.tool("xattr", "#!/bin/sh\n");
    f.tool("open", "#!/bin/sh\n");
    writeFileSync(join(f.home, "files", "consilium"), program("consilium"), { mode: 0o755 });
    mkdirSync(app, { recursive: true });
    writeFileSync(join(app, "consilium"), program("consilium", "1.0.0"), { mode: 0o755 });

    f.tool("mv", `#!/bin/sh\ncase "$1" in *.Consilium.new.*) exit 1 ;; esac\nexec /bin/mv "$@"\n`);
    assert.equal(f.run().status, 1);
    assert.equal(version(), "consilium 1.0.0");

    rmSync(join(f.home, "stand-ins", "mv"));
    const result = f.run();
    assert.equal(result.status, 0, result.stderr);
    assert.equal(version(), "consilium 9.9.9");
    assert.deepEqual(readdirSync(join(f.home, "Applications")), ["Consilium.app"]);

    // Killed between the two halves of the swap: the next run finds the app under its other name.
    execFileSync("mv", [join(f.home, "Applications", "Consilium.app"), join(f.home, "Applications", ".Consilium.previous")]);
    writeFileSync(join(f.home, "files", "consilium"), program("linuxdeploy"));
    assert.equal(f.run().status, 1);
    assert.equal(version(), "consilium 9.9.9");
    assert.deepEqual(readdirSync(join(f.home, "tmp")), []);
  } finally { f.done(); }
});

const shell = [process.env.CONSILIUM_TEST_PWSH, "pwsh", "powershell"].find((name) => name && spawnSync(name, ["-NoProfile", "-Command", "exit 0"]).status === 0);

test("install.ps1 checks the download, notices a failed installer and cleans up", { skip: !shell && "PowerShell is not installed" }, () => {
  const home = mkdtempSync(join(tmpdir(), "consilium-installer-ps-"));
  try {
    const run = (name, { digest = `sha256:${sha("setup")}`, setup = 0, asset = "Consilium_9.9.9_x64-setup.exe" } = {}) => {
      const local = join(home, name);
      mkdirSync(join(local, "Consilium"), { recursive: true });
      mkdirSync(join(local, "tmp"));
      writeFileSync(join(local, "Consilium", "consilium.exe"), "");
      const details = digest === undefined ? "" : `digest = ${digest === null ? "$null" : `'${digest}'`};`;
      const script = join(local, "run.ps1");
      writeFileSync(script, `
$env:LOCALAPPDATA = '${local}'
$env:TMP = $env:TEMP = $env:TMPDIR = '${join(local, "tmp")}'
function Invoke-RestMethod { [pscustomobject]@{ tag_name = 'v9.9.9'; assets = @([pscustomobject]@{ name = '${asset}'; ${details} browser_download_url = '${BASE}${asset}' }) } }
function Invoke-WebRequest { param($Uri, $OutFile, [switch]$UseBasicParsing) [IO.File]::WriteAllText($OutFile, 'setup') }
function Start-Process { param($FilePath, $ArgumentList, [switch]$Wait, [switch]$PassThru, [switch]$NoNewWindow)
  Write-Host "started: $ArgumentList"
  [pscustomobject]@{ ExitCode = $(if ($ArgumentList -eq '/S') { ${setup} } else { 0 }) } }
Get-Content -LiteralPath '${join(root, "install.ps1")}' -Raw | Invoke-Expression
Write-Host "after: $ErrorActionPreference"
`);
      const result = spawnSync(shell, ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script], { encoding: "utf8" });
      assert.deepEqual(readdirSync(join(local, "tmp")).filter((entry) => entry.startsWith("consilium-install-")), [], `${name} left files`);
      // PowerShell wraps an error to the width of its window and colours it.
      return { status: result.status, text: `${result.stdout}${result.stderr}`.replace(/\x1b\[[\d;]*m/g, "").replace(/\s*\|?\s*[\r\n]+[\s|]*/g, " ") };
    };
    const good = run("good");
    assert.equal(good.status, 0, good.text);
    assert.match(good.text, /started: \/S.*started: install-cli.*Installed\. Start Consilium/);
    assert.match(good.text, /after: Continue/, "the window's own settings stay as they were");

    const changed = run("changed", { digest: `sha256:${"0".repeat(64)}` });
    assert.notEqual(changed.status, 0);
    assert.match(changed.text, /doesn't match its published checksum/);
    assert.doesNotMatch(changed.text, /started:/, "a wrong file is never started");

    const failed = run("failed", { setup: 2 });
    assert.notEqual(failed.status, 0);
    assert.match(failed.text, /installer stopped with code 2/);
    assert.doesNotMatch(failed.text, /==> Installed/);

    assert.match(run("unlisted", { digest: null }).text, /GitHub gives no checksum.*==> Installed/);
    const none = run("none", { asset: "Consilium.msi" });
    assert.notEqual(none.status, 0);
    assert.match(none.text, /no Windows installer/);
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
});
