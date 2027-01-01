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

test("publication checks both native receipts, the draft digest and the other platforms", {
  skip: process.platform === "win32" || spawnSync("jq", ["--version"]).status !== 0 ? "requires bash and jq" : false,
}, (t) => {
  const { run } = fixture(t);
  const names = ["Consilium-macOS.dmg", "Consilium-Windows-Setup.exe", "Consilium-Linux-x86_64.AppImage", "Consilium-Linux-amd64.deb", "Consilium-Linux-x86_64.rpm"];
  const assets = names.map((name) => ({ name, state: "uploaded", size: 5, digest: "sha256:" + digest }));
  const script = 'gh() { if [[ "$2" == view ]]; then echo "$ASSETS"; else echo "$*"; fi; }\n' + shell(publish);
  const attempt = (files, intelDigest = digest) => run(script, {
    TAG: "v1.2.3", MAC_SHA256: digest, INTEL_SHA256: intelDigest, ASSETS: JSON.stringify({ assets: files }),
  });
  const ok = attempt(assets);
  assert.equal(ok.status, 0, ok.stderr);
  assert.ok(ok.stdout.includes("--target " + sha + " --draft=false --latest"));
  for (const denied of [attempt(assets, ""), attempt(assets, "f".repeat(64)), attempt(assets.slice(0, -1)),
    attempt([...assets, assets[0]]), attempt([{ ...assets[0], digest: "sha256:" + "f".repeat(64) }, ...assets.slice(1)])]) {
    assert.equal(denied.status, 1, denied.stdout + denied.stderr);
    assert.doesNotMatch(denied.stdout, /release edit/);
  }
});
