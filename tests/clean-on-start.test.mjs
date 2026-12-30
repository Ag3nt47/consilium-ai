import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync, utimesSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as wait } from "node:timers/promises";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { watchAppStarts } from "../scripts/clean.mjs";

test("only completed launches trigger cleanup, including restarts on the same version", async (t) => {
  const dataDir = mkdtempSync(join(tmpdir(), "startup-marker-"));
  const marker = join(dataDir, "last-version.txt");
  let count = 0;
  const stop = watchAppStarts(() => count++, { dataDir, interval: 25 });
  t.after(() => {
    stop();
    rmSync(dataDir, { recursive: true, force: true });
  });
  const expectCount = async (n) => {
    const deadline = Date.now() + 8000;
    while (count < n && Date.now() < deadline) await wait(30);
    assert.equal(count, n);
  };
  await wait(100);
  writeFileSync(marker, "");
  await wait(100);
  writeFileSync(marker, "not a version");
  await wait(100);
  assert.equal(count, 0);
  writeFileSync(marker, "0.6.0");
  await expectCount(1);
  const future = new Date(Date.now() + 4000);
  utimesSync(marker, future, future);
  await expectCount(2);
  rmSync(marker);
  await wait(100);
  stop();
  writeFileSync(marker, "0.6.1");
  await wait(100);
  assert.equal(count, 2);
});

test("startup cannot be combined with manual, forced or broad cleanup", () => {
  const script = fileURLToPath(new URL("../scripts/clean.mjs", import.meta.url));
  for (const option of ["--all", "--force", "--post-update", "--notify", "--long-run"]) {
    const p = spawnSync(process.execPath, [script, "--watch-start", option], { encoding: "utf8", timeout: 15000 });
    assert.equal(p.status, 2, p.stderr);
    assert.match(p.stderr, /only accepts --dry-run/);
  }
});
