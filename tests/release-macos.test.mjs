import test from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const read = (file) => readFileSync(new URL("../" + file, import.meta.url), "utf8").replaceAll("\r\n", "\n");
const workflow = read(".github/workflows/release.yml");
const check = read("scripts/verify-macos-installer.sh");
const build = workflow.split("\n  build:\n")[1].split("\n  verify-intel:\n")[0];
const intel = workflow.split("\n  verify-intel:\n")[1].split("\n  publish:\n")[0];
const publish = workflow.split("\n  publish:\n")[1];
const shell = (job, step = "") => {
  const script = job.slice(job.indexOf(step)).split("        run: |\n")[1];
  return script.split(/\n(?= {6}- )/)[0].replace(/^ {10}/gm, "");
};
const posix = { skip: process.platform === "win32" && "requires bash" };
const sha = "9".repeat(40);
const dmg = "fixture universal disk image";
const digest = createHash("sha256").update(dmg).digest("hex");

test("release and preview require the same universal installer on both native Mac runners", () => {
  assert.match(build, /platform: macos-26\n\s+args: --target universal-apple-darwin/);
  assert.match(build, /runs-on: \$\{\{ matrix.platform \}\}/);
  assert.match(build, /aarch64-apple-darwin,x86_64-apple-darwin/);
  assert.match(build, /Verify universal macOS installer on Apple silicon\n\s+if: runner.os == 'macOS'\n/);
  assert.match(build, /mac_artifact: \$\{\{ steps.mac.outputs.artifact \}\}/);
  assert.match(build, /mac_sha256: \$\{\{ steps.mac.outputs.sha256 \}\}/);
  assert.match(build, /name: \$\{\{ steps.mac.outputs.artifact \}\}\n\s+path: oneclick\/Consilium-macOS.dmg\n\s+if-no-files-found: error\n\s+retention-days: 1/);
  assert.match(build, /name: Consilium-preview-\$\{\{ matrix.platform \}\}-\$\{\{ github.run_attempt \}\}/);
  assert.match(intel, /needs: \[prepare, build\]\n\s+if: needs.prepare.outputs.id != '' \|\| needs.prepare.outputs.preview == 'true'/);
  assert.match(intel, /runs-on: macos-26-intel/);
  assert.match(intel, /contents: read\n\s+actions: read/);
  assert.match(intel, /ref: \$\{\{ needs.prepare.outputs.sha \}\}\n\s+persist-credentials: false/);
  assert.doesNotMatch(intel, /: write|continue-on-error|github.run_attempt|tauri-action|npm ci/);
  assert.match(intel, /mac_sha256: \$\{\{ steps.launch.outputs.sha256 \}\}/);
  assert.match(publish, /needs: \[prepare, build, verify-intel\]\n\s+if: needs.prepare.outputs.id != '' && \(github.event_name != 'workflow_dispatch' \|\| !inputs.draft_only\)/);
  assert.match(publish, /INTEL_SHA256: \$\{\{ needs.verify-intel.outputs.mac_sha256 \}\}/);
  assert.match(check, /lipo "\$binary" -verify_arch arm64 x86_64/);
  assert.match(check, /CGWindowListCopyWindowInfo\(\.optionOnScreenOnly/);
  assert.match(check, /kCGWindowOwnerPID as String\] as\? Int\) == pid/);
  assert.match(check, /kCGWindowLayer as String\] as\? Int\) == 0/);
});

function fixture(t) {
  const dir = mkdtempSync(join(tmpdir(), "consilium release "));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const write = (name, body) => writeFileSync(join(dir, name), body, { mode: 0o755 });
  for (const folder of ["tools", "oneclick", "scripts"]) mkdirSync(join(dir, folder));
  const tool = (name, body) => write("tools/" + name, "#!/bin/bash\nset -eu\n" + body + "\n");
  // Stub the macOS binaries. Use real Bash, process IDs, filesystem and SHA-256.
  write("scripts/verify-macos-installer.sh", check.replace("/usr/libexec/PlistBuddy", "PlistBuddy"));
  write("oneclick/Consilium-macOS.dmg", dmg);
  write("package.json", JSON.stringify({ version: "1.2.3" }));
  tool("git", 'echo "$HEAD_SHA"');
  tool("uname", 'if [ "$1" = "-s" ]; then echo Darwin; else echo "$HOST_ARCH"; fi');
  tool("sysctl", 'echo "${TRANSLATED:-0}"');
  tool("hdiutil", `if [ "$1" = detach ]; then echo detached; exit; fi
[[ "$1" == attach && "$3" == -readonly && "$4" == -nobrowse && "$5" == -mountpoint ]]
echo mounted
mkdir -p "$6/Consilium.app/Contents/MacOS"
cp tools/app "$6/Consilium.app/Contents/MacOS/Consilium"`);
  tool("ditto", 'cp -R "$1" "$2"');
  tool("PlistBuddy", "echo Consilium");
  tool("lipo", '[[ "$2" == -verify_arch && "$3" == arm64 && "$4" == x86_64 && "${THIN:-no}" == no ]]');
  tool("app", `if [[ "\${1:-}" == --version ]]; then echo "consilium \${VERSION:-1.2.3}"; exit; fi
grep -q '"auto_install_updates":false,"members":\\[\\]' "$CONSILIUM_DATA/council.json"
echo "$$" > "$CONSILIUM_DATA/pid"
exec sleep 30`);
  tool("swiftc", 'cp tools/check-window "$3"');
  tool("check-window", `for i in {1..100}; do
  if [[ -f "$CONSILIUM_DATA/pid" ]]; then
    [[ "$(cat "$CONSILIUM_DATA/pid")" == "$1" && "\${WINDOW:-yes}" == yes ]] && kill -0 "$1" && exit 0
    exit 1
  fi
  sleep 0.05
done
exit 1`);
  const run = (script, env = {}) => spawnSync("bash", ["-c", script], {
    cwd: dir, encoding: "utf8", timeout: 30_000,
    env: { PATH: join(dir, "tools") + ":" + process.env.PATH, SHA: sha, HEAD_SHA: sha, RUNNER_TEMP: dir,
      GITHUB_REPOSITORY: "owner/repo", GITHUB_RUN_ID: "12345", GITHUB_RUN_ATTEMPT: "2", GITHUB_OUTPUT: join(dir, "out"),
      HOST_ARCH: "arm64", PLATFORM: "macos-26", PREVIEW: "", DIGEST: digest, ...env },
  });
  return { dir, write, run, output: () => readFileSync(join(dir, "out"), "utf8") };
}

test("partial retries download the producing attempt of this run and launch the exact DMG", posix, (t) => {
  const { run, write, output } = fixture(t);
  const produce = shell(build, "Verify universal macOS installer on Apple silicon");
  const download = 'gh() { echo "$*"; mkdir "$RUNNER_TEMP/mac-installer"; cp oneclick/* "$RUNNER_TEMP/mac-installer/"; }\n' + shell(intel, "Download this run");
  const launch = shell(intel, "Verify universal macOS installer on Intel");
  const release = run(produce);
  assert.equal(release.status, 0, release.stderr + release.stdout);
  const artifact = "Consilium-macOS-check-" + sha + "-2";
  assert.equal(output(), "artifact=" + artifact + "\nsha256=" + digest + "\n");
  const retry = run(download, { ARTIFACT: artifact, GITHUB_RUN_ATTEMPT: "3" });
  assert.equal(retry.status, 0, retry.stderr);
  assert.ok(retry.stdout.includes("run download 12345 --repo owner/repo --name " + artifact + " --dir "));
  const wrongCommit = run(download, { ARTIFACT: artifact, HEAD_SHA: "0".repeat(40) });
  assert.equal(wrongCommit.status, 1);
  assert.doesNotMatch(wrongCommit.stdout, /run download/);
  write("out", "");
  const ok = run(launch, { HOST_ARCH: "x86_64" });
  assert.equal(ok.status, 0, ok.stderr + ok.stdout);
  assert.match(ok.stdout, /onscreen macOS window on x86_64/);
  assert.equal(output(), "sha256=" + digest + "\n");
  write("out", "");
  assert.equal(run(produce, { PREVIEW: "true" }).status, 0);
  assert.equal(output(), "artifact=Consilium-preview-macos-26-2\nsha256=" + digest + "\n");
});

test("a changed DMG, wrong host, thin app, wrong version or absent window cannot produce an Intel receipt", posix, (t) => {
  const { run, dir, write, output } = fixture(t);
  mkdirSync(join(dir, "mac-installer"));
  write("mac-installer/Consilium-macOS.dmg", dmg);
  write("out", "");
  const launch = shell(intel, "Verify universal macOS installer on Intel");
  for (const env of [{ DIGEST: "0".repeat(64) }, { DIGEST: "" }, { HOST_ARCH: "arm64" }, { TRANSLATED: "1" },
    { THIN: "yes" }, { VERSION: "1.2.4" }, { WINDOW: "no" }]) {
    const result = run(launch, { HOST_ARCH: "x86_64", ...env });
    assert.equal(result.status, 1, JSON.stringify({ env, result }));
    if (env.THIN || env.VERSION || env.WINDOW) assert.match(result.stdout, /detached/);
    else assert.doesNotMatch(result.stdout, /mounted/);
    assert.equal(output(), "");
  }
});

test("automatic releases run native package version checks and bind their receipts to publication", () => {
  assert.match(build, /Verify Windows package installation\n\s+if: runner.os == 'Windows'\n\s+id: windows_package/);
  assert.match(build, /Verify Linux DEB package installation\n\s+if: runner.os == 'Linux'\n\s+id: linux_deb/);
  assert.match(build, /Verify Linux AppImage and RPM executables\n\s+if: runner.os == 'Linux'\n\s+id: linux_portable/);
  assert.match(build, /windows_sha256: \$\{\{ steps.windows_package.outputs.sha256 \}\}/);
  assert.match(build, /deb_sha256: \$\{\{ steps.linux_deb.outputs.sha256 \}\}/);
  assert.match(build, /appimage_sha256: \$\{\{ steps.linux_portable.outputs.appimage_sha256 \}\}/);
  assert.match(build, /rpm_sha256: \$\{\{ steps.linux_portable.outputs.rpm_sha256 \}\}/);
  assert.match(build, /Verify Windows preview desktop launch\n\s+if: needs.prepare.outputs.preview == 'true' && runner.os == 'Windows'/);
  for (const output of ["WINDOWS", "DEB", "APPIMAGE", "RPM"]) {
    assert.ok(publish.includes(output + "_SHA256: ${{ needs.build.outputs." + output.toLowerCase() + "_sha256 }}"));
  }
});

const powershell = [process.env.CONSILIUM_TEST_PWSH, "pwsh"].find((name) =>
  name && spawnSync(name, ["-NoProfile", "-Command", "exit 0"], { timeout: 10_000, stdio: "ignore" }).status === 0);
test("the Windows package check refuses failed installation, wrong version or changed bytes", {
  skip: !powershell && "requires PowerShell",
}, (t) => {
  const { dir, write, output } = fixture(t);
  const source = "fixture Windows package bytes";
  write("oneclick/Consilium-Windows-Setup.exe", source);
  // Execute the workflow's actual PowerShell step. Only the OS-specific
  // installer and version-resource reader are stand-ins; hashing is real.
  const stubs = String.raw`
$ErrorActionPreference = 'Stop'
function Start-Process {
  param([string]$FilePath, [string[]]$ArgumentList, [switch]$Wait, [switch]$PassThru)
  if ((Split-Path -Leaf $FilePath) -ne 'Consilium-Windows-Setup.exe' -or
      ($ArgumentList -join ' ') -ne '/S /UPDATE' -or !$Wait -or !$PassThru) { throw 'Unexpected installer call' }
  if ($env:MUTATE_PACKAGE -eq 'yes') { [IO.File]::AppendAllText($FilePath, 'changed') }
  [pscustomobject]@{ ExitCode = [int]$env:FIXTURE_EXIT }
}
function Get-Item {
  param([string]$LiteralPath)
  if ($LiteralPath -ne (Join-Path $env:LOCALAPPDATA 'Consilium/consilium.exe')) { throw 'Unexpected installed path' }
  [pscustomobject]@{ VersionInfo = [pscustomobject]@{ ProductVersion = $env:FIXTURE_VERSION } }
}
`;
  write("verify-windows.ps1", shell(build, "Verify Windows package installation"));
  write("windows-fixture.ps1", stubs + String.raw`
$package = Join-Path $PSScriptRoot 'oneclick/Consilium-Windows-Setup.exe'
$cases = @(
  @{ exitCode = '0'; version = '1.2.3'; mutate = 'no' },
  @{ exitCode = '7'; version = '1.2.3'; mutate = 'no' },
  @{ exitCode = '0'; version = '1.2.4'; mutate = 'no' },
  @{ exitCode = '0'; version = '1.2.3'; mutate = 'yes' }
)
$original = [IO.File]::ReadAllBytes($package)
$records = foreach ($case in $cases) {
  $env:FIXTURE_EXIT = $case.exitCode
  $env:FIXTURE_VERSION = $case.version
  $env:MUTATE_PACKAGE = $case.mutate
  [IO.File]::WriteAllBytes($package, $original)
  [IO.File]::WriteAllText($env:GITHUB_OUTPUT, '')
  $why = ''
  try { & (Join-Path $PSScriptRoot 'verify-windows.ps1') | Out-Null }
  catch { $why = $_.Exception.Message }
  [pscustomobject]@{ error = $why; receipt = [IO.File]::ReadAllText($env:GITHUB_OUTPUT).Trim() }
}
ConvertTo-Json -InputObject @($records) -Compress
`);
  const result = spawnSync(powershell, ["-NoProfile", "-NonInteractive", "-File", join(dir, "windows-fixture.ps1")], {
    cwd: dir, encoding: "utf8", timeout: 45_000,
    env: { ...process.env, LOCALAPPDATA: dir, GITHUB_OUTPUT: join(dir, "out") },
  });
  assert.equal(result.status, 0, result.stderr + result.stdout);
  const records = JSON.parse(result.stdout);
  assert.equal(records.length, 4);
  assert.deepEqual(records[0], { error: "", receipt: "sha256=" + createHash("sha256").update(source).digest("hex") });
  for (const [i, expectedError] of [[1, /Installer exited with code 7/], [2, /Expected Consilium 1\.2\.3/],
    [3, /Windows package changed/]]) {
    assert.match(records[i].error, expectedError);
    assert.equal(records[i].receipt, "");
  }
  assert.equal(output(), "");
});

test("Linux package verification emits the exact digests only after matching versions", {
  skip: process.platform !== "linux" && "requires Linux package-check commands",
}, (t) => {
  const { dir, write, run, output } = fixture(t);
  const versionProgram = '#!/bin/bash\n[[ "$1" == --version ]]\nprintf "consilium %s\\n" "${FIXTURE_VERSION:-1.2.3}"\n';
  mkdirSync(join(dir, "installed"));
  write("installed/consilium", versionProgram);
  write("oneclick/Consilium-Linux-amd64.deb", "fixture DEB bytes");
  write("tools/sudo", '#!/bin/bash\nset -eu\n[[ "$1" == apt-get && "$2" == install && "$3" == -y ]]\nif [[ "${MUTATE_PACKAGE:-no}" == yes && "$4" == *.deb ]]; then printf "changed" >> "$4"; fi\n');
  write("tools/dpkg-deb", '#!/bin/bash\necho consilium\n');
  write("tools/dpkg-query", '#!/bin/bash\nprintf "%s\\n" "$RUNNER_TEMP/installed/consilium"\n');
  // Never install a fixture on the host; only translate the fixed executable path.
  const debCheck = shell(build, "Verify Linux DEB package installation")
    .replaceAll("/usr/bin/consilium", '"$RUNNER_TEMP/installed/consilium"');
  const checkDeb = run(debCheck);
  assert.equal(checkDeb.status, 0, checkDeb.stderr + checkDeb.stdout);
  assert.equal(output(), "sha256=" + createHash("sha256").update("fixture DEB bytes").digest("hex") + "\n");
  for (const env of [{ FIXTURE_VERSION: "1.2.4" }, { MUTATE_PACKAGE: "yes" }]) {
    write("out", "");
    const denied = run(debCheck, env);
    assert.equal(denied.status, 1, denied.stderr + denied.stdout);
    assert.equal(output(), "");
  }

  write("oneclick/Consilium-Linux-x86_64.AppImage",
    '#!/bin/bash\nset -eu\n[[ "$1" == --appimage-extract ]]\nmkdir -p squashfs-root\ncp "$RUNNER_TEMP/installed/consilium" squashfs-root/AppRun\n');
  write("oneclick/Consilium-Linux-x86_64.rpm", "fixture RPM bytes");
  write("tools/bsdtar", '#!/bin/bash\nset -eu\n[[ "$1" == -xf ]]\nmkdir -p usr/bin\ncp "$RUNNER_TEMP/installed/consilium" usr/bin/consilium\nif [[ "${MUTATE_PACKAGE:-no}" == yes ]]; then printf changed >> "$2"; fi\n');
  const portable = shell(build, "Verify Linux AppImage and RPM executables");
  write("out", "");
  const ok = run(portable);
  assert.equal(ok.status, 0, ok.stderr + ok.stdout);
  const appDigest = createHash("sha256").update(readFileSync(join(dir, "oneclick/Consilium-Linux-x86_64.AppImage"))).digest("hex");
  const rpmDigest = createHash("sha256").update("fixture RPM bytes").digest("hex");
  assert.equal(output(), "appimage_sha256=" + appDigest + "\nrpm_sha256=" + rpmDigest + "\n");
  for (const env of [{ FIXTURE_VERSION: "1.2.4" }, { MUTATE_PACKAGE: "yes" }]) {
    write("out", "");
    const denied = run(portable, env);
    assert.equal(denied.status, 1, denied.stderr + denied.stdout);
    assert.equal(output(), "");
  }
});

test("publication checks both native receipts, the draft digest and the other platforms", {
  skip: process.platform === "win32" || spawnSync("jq", ["--version"]).status !== 0 ? "requires bash and jq" : false,
}, (t) => {
  const { run } = fixture(t);
  const win = "1".repeat(64), appimage = "2".repeat(64), deb = "3".repeat(64), rpm = "4".repeat(64);
  const names = [
    ["Consilium-macOS.dmg", digest],
    ["Consilium-Windows-Setup.exe", win], ["Consilium_1.2.3_x64-setup.exe", win],
    ["Consilium-Linux-x86_64.AppImage", appimage], ["Consilium_1.2.3_amd64.AppImage", appimage],
    ["Consilium-Linux-amd64.deb", deb], ["Consilium_1.2.3_amd64.deb", deb],
    ["Consilium-Linux-x86_64.rpm", rpm], ["Consilium-1.2.3-1.x86_64.rpm", rpm],
  ];
  const assets = names.map(([name, verified]) => ({ name, state: "uploaded", size: 5, digest: "sha256:" + verified }));
  const script = 'gh() { if [[ "$2" == view ]]; then echo "$ASSETS"; else echo "$*"; fi; }\n' + shell(publish);
  const attempt = (files, intelDigest = digest, receipts = {}) => run(script, {
    TAG: "v1.2.3", MAC_SHA256: digest, INTEL_SHA256: intelDigest, ASSETS: JSON.stringify({ assets: files }),
    WINDOWS_SHA256: win, APPIMAGE_SHA256: appimage, DEB_SHA256: deb, RPM_SHA256: rpm, ...receipts,
  });
  const ok = attempt(assets);
  assert.equal(ok.status, 0, ok.stderr);
  assert.ok(ok.stdout.includes("--target " + sha + " --draft=false --latest"));
  const changed = (index, override) => assets.map((asset, i) => i === index ? { ...asset, ...override } : asset);
  for (const denied of [attempt(assets, ""), attempt(assets, "f".repeat(64)), attempt(assets.slice(0, -1)),
    attempt([...assets, assets[0]]), attempt(changed(0, { digest: "sha256:" + "f".repeat(64) })),
    attempt(assets, digest, { WINDOWS_SHA256: "" }), attempt(assets, digest, { DEB_SHA256: appimage }),
    attempt(changed(1, { digest: "sha256:" + rpm })), attempt(changed(4, { digest: "sha256:" + rpm })),
    attempt(changed(6, { size: 0 })), attempt(changed(8, { state: "new" })), attempt([...assets, assets[2]])]) {
    assert.equal(denied.status, 1, denied.stdout + denied.stderr);
    assert.doesNotMatch(denied.stdout, /release edit/);
  }
});
