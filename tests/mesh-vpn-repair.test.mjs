import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

test("VPN repair scripts are bounded, reversible and preserve Proton policy", () => {
  const powershell = read("scripts/consilium-mesh-vpn.ps1");
  const shell = read("scripts/consilium-mesh-vpn.sh");
  const docs = read("docs/PROTONVPN_LOCAL_MESH.md");

  for (const source of [powershell, shell]) {
    assert.match(source, /check/);
    assert.match(source, /fix/);
    assert.match(source, /undo/);
    assert.match(source, /self-test/);
    assert.match(source, /8470/);
    assert.match(source, /private|Private/);
    assert.doesNotMatch(source, /(?:New-NetRoute|route[^\n]*)[^\n]*0\.0\.0\.0\/0|Set-DnsClientServerAddress|setdnsservers|kill switch (?:off|disable)/i);
  }
  assert.match(powershell, /DestinationPrefix \$destination/);
  assert.match(powershell, /\[uint64\]4294967295/);
  assert.match(powershell, /New-NetFirewallRule -Name \$RuleId[\s\S]*-RemoteAddress \$Address/);
  assert.match(powershell, /Get-NetFirewallRule -PolicyStore PersistentStore -ErrorAction Stop\s*\|\s*Where-Object \{ \$_\.Name -eq \$RuleId \}/);
  assert.match(powershell, /Remove-NetRoute/);
  assert.match(powershell, /Remove-NetFirewallRule/);
  assert.match(shell, /add -host "\$peer" -interface "\$device"/);
  assert.match(shell, /delete -host "\$saved_peer" -interface "\$device"/);
  assert.match(docs, /Allow LAN connections/);
  assert.match(docs, /never change Proton settings, DNS, the default route/);
});

test("the macOS repair parser rejects public peers and matches subnets without mutation", { skip: process.platform === "win32" }, () => {
  const result = spawnSync("/bin/sh", ["scripts/consilium-mesh-vpn.sh", "self-test"], {
    cwd: new URL("..", import.meta.url),
    encoding: "utf8",
  });
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /self-test passed/);
});

test("macOS repair keeps its undo record through ambiguous add and failed deletion", { skip: process.platform !== "darwin" }, (t) => {
  const folder = mkdtempSync(join(tmpdir(), "mesh-repair-test-"));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const state = join(folder, "mesh-vpn-repair.state");
  const source = read("scripts/consilium-mesh-vpn.sh")
    .replace(/^state_dir=.*$/m, 'state_dir="$REPAIR_FIXTURE"')
    .replace("$(/usr/bin/id -u)", "0")
    .replaceAll("/sbin/route", "fixture_route")
    .replaceAll("/usr/sbin/netstat", "fixture_netstat")
    .replace("case $action in", `
direct_device() { printf '%s\\n' en4; }
fixture_netstat() {
    if [ -f "$state_dir/route" ]; then
        printf '%s\\n' '192.168.4.90 link#4 UHS en4'
    fi
}
fixture_route() {
    case $2 in
        add)
            [ -s "$state_file" ] || return 1
            : > "$state_dir/route"
            return 1
            ;;
        delete)
            [ "$ALLOW_FIXTURE_DELETE" = yes ] || return 1
            /bin/rm "$state_dir/route"
            ;;
    esac
}
case $action in`);
  const run = (allowDelete, ...args) => spawnSync("/bin/sh", ["-s", ...args], {
    env: { ...process.env, REPAIR_FIXTURE: folder, ALLOW_FIXTURE_DELETE: allowDelete },
    input: source,
    encoding: "utf8",
  });

  const fix = run("no", "fix", "192.168.4.90");
  assert.equal(fix.status, 1, fix.stderr);
  assert.match(fix.stderr, /Repair state was retained/);
  assert.match(readFileSync(state, "utf8"), /^schema=1\npeer=192\.168\.4\.90\ndevice=en4\n$/);

  const failedUndo = run("no", "undo");
  assert.equal(failedUndo.status, 1, failedUndo.stderr);
  assert.match(failedUndo.stderr, /Repair state was retained/);
  assert.ok(existsSync(state));

  const retry = run("yes", "undo");
  assert.equal(retry.status, 0, retry.stderr);
  assert.ok(!existsSync(state));
  assert.ok(!existsSync(join(folder, "route")));
});

test("the Windows repair parser self-tests when PowerShell is available", { skip: process.platform !== "win32" }, () => {
  const result = spawnSync("powershell.exe", ["-NoProfile", "-File", "scripts\\consilium-mesh-vpn.ps1", "self-test"], {
    cwd: new URL("..", import.meta.url),
    encoding: "utf8",
  });
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /self-test passed/);
});
