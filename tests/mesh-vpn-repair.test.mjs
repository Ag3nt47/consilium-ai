import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { spawnSync } from "node:child_process";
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
  assert.match(powershell, /Get-NetFirewallRule -Name \$state\.ruleId/);
  assert.match(powershell, /catch \{[\s\S]*Remove-NetFirewallRule[\s\S]*Remove-NetRoute/);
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

test("the Windows repair parser self-tests when PowerShell is available", { skip: process.platform !== "win32" }, () => {
  const result = spawnSync("powershell.exe", ["-NoProfile", "-File", "scripts\\consilium-mesh-vpn.ps1", "self-test"], {
    cwd: new URL("..", import.meta.url),
    encoding: "utf8",
  });
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /self-test passed/);
});
