import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { parseDoctorArgs } from "../scripts/peer-sync-doctor.mjs";

test("a profile override needs exactly one directory and cannot consume an option", () => {
  for (const tail of [[], [""], [" \t "], ["--json"], ["--repair"], ["--data", "other"], ["-h"]]) {
    for (const prefix of [[], ["--repair"]]) {
      assert.throws(() => parseDoctorArgs([...prefix, "--data", ...tail]), /--data requires a directory/);
    }
  }
  for (const tail of [[], ["other"], ["private-marker"]]) {
    assert.throws(() => parseDoctorArgs(["--repair", "--data", "private-marker", "--data", ...tail]),
      { message: "Specify --data only once." });
  }
});

test("the omitted profile still uses the default and a selected path stays exact", () => {
  assert.deepEqual(parseDoctorArgs([]), { dataDir: null, json: false, repair: false });
  assert.deepEqual(parseDoctorArgs(["--repair", "--json"]), { dataDir: null, json: true, repair: true });
  for (const dataDir of ["project copies/one", " isolated ", "./-profile", "/tmp/fixture", "C:\\Test Profile"]) {
    assert.deepEqual(parseDoctorArgs(["--repair", "--data", dataDir, "--json"]), { dataDir, json: true, repair: true });
    assert.deepEqual(parseDoctorArgs(["--json", "--data", dataDir]), { dataDir, json: true, repair: false });
  }
  assert.throws(() => parseDoctorArgs(["--unknown"]), /Unknown option/);
});

test("repair with a missing directory exits with a usage error before producing a report", t => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "sync-doctor-args-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const script = fileURLToPath(new URL("../scripts/peer-sync-doctor.mjs", import.meta.url));
  const result = spawnSync(process.execPath, [script, "--repair", "--json", "--data"], {
    cwd: dir, env: { ...process.env, CONSILIUM_DATA: dir }, encoding: "utf8", timeout: 10000,
  });
  assert.ifError(result.error);
  assert.equal(result.status, 2);
  assert.equal(result.stdout, "");
  assert.match(result.stderr, /peer-sync-doctor: --data requires a directory/);
});
