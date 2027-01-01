import test from "node:test";
import assert from "node:assert/strict";
import { compareAudit, readLocalJson } from "../src/features/evidence-pack/npm-audit.mjs";

const pack = { packages: [["one", "1.0.0"], ["one", "2.0.0"], ["@demo/two", "3.1.0-rc.1+test"]], other: 2, omitted: 0 };
const audit = (vulnerabilities = {}) => ({ auditReportVersion: 2, vulnerabilities });
const lock = (packages, lockfileVersion = 3) => ({ lockfileVersion, packages });
const one = "node_modules/one", nested = "node_modules/parent/node_modules/one", two = "packages/app/node_modules/@demo/two";
const record = (name, ...nodes) => ({ name, nodes });

test("only audit paths with exact lock versions match, including scoped and nested packages", () => {
  const report = audit({ one: record("one", one, nested, one), "@demo/two": record("@demo/two", two) });
  const versions = lock({ [one]: { version: "1.0.0" }, [nested]: { version: "2.0.0" }, [two]: { version: "3.1.0-rc.1+test" } }, 2);
  const result = compareAudit(pack, report, versions);
  assert.equal(result.matches, 3);
  assert.deepEqual(result.rows.map(r => r.version).sort(), ["1.0.0", "2.0.0", "3.1.0-rc.1+test"]);
  assert.equal(result.unresolved, 0);
  assert.equal(result.other, 2);
});

test("without a lock file even a single candidate or a reported range only gives a name", () => {
  const result = compareAudit(pack, audit({ "@demo/two": {
    ...record("@demo/two", two), range: "3.1.0-rc.1+test", version: "3.1.0-rc.1+test",
    via: [{ title: "do not display this text", url: "https://invalid.example" }],
  } }));
  assert.equal(result.matches, 0);
  assert.equal(result.rows[0].status, "name");
  assert.equal(result.rows[0].version, null);
  assert.doesNotMatch(JSON.stringify(result), /display this|invalid\.example|node_modules/);
});

test("stale, absent, unresolved and matching versions stay distinct", () => {
  const report = audit({ one: record("one", one, nested, "node_modules/x/node_modules/one"), absent: record("absent", "node_modules/absent") });
  const result = compareAudit(pack, report, lock({ [one]: { version: "9.0.0" }, [nested]: { version: "1.0.0" }, "node_modules/absent": { version: "1.0.0" } }));
  assert.deepEqual(result.rows.map(row => row.status), ["match", "different", "name", "absent"]);
  assert.equal(result.rows[1].version, "9.0.0");
  assert.equal(result.matches, 1);
  assert.equal(result.listed, 3);
  assert.equal(result.unresolved, 1);
});

test("links, aliases, bad versions, malformed paths and missing nodes never claim an exact match", () => {
  for (const [path, entry] of [
    [one, { version: "1.0.0", link: true }], [one, { version: "1.0.0", name: "other" }],
    [one, { version: ">=1" }], [two, { version: "1.0.0", name: "one" }],
    ["../" + one, { version: "1.0.0" }], ["/" + one, { version: "1.0.0" }],
    ["C:/" + one, { version: "1.0.0" }], ["node_modules\\one", { version: "1.0.0" }],
    ["__proto__", { version: "1.0.0" }],
  ]) {
    const result = compareAudit(pack, audit({ one: record("one", path) }), lock({ [path]: entry }));
    assert.equal(result.rows[0].status, "name", path);
    assert.equal(result.unresolved, 1);
  }
  assert.equal(compareAudit(pack, audit({ one: record("one") }), lock({})).unresolved, 1);
});

test("no usable data differs from no findings, and skipped records are counted", () => {
  const empty = compareAudit(pack, audit());
  assert.equal(empty.records, 0);
  assert.equal(empty.listed, 3);
  const result = compareAudit({ packages: [["one", "latest"], ["../../other", "1.0.0"]], other: 1, omitted: 1 },
    audit({ one: record("one", one), invalid: record("other"), bad: null, missing: {} }));
  assert.equal(result.listed, 0);
  assert.equal(result.omitted, 3);
  assert.equal(result.skipped, 3);
  assert.equal(result.rows[0].status, "absent");
});

test("unsupported formats, error reports, inconsistent totals and oversized path sets fail explicitly", () => {
  for (const report of [null, [], {}, { ...audit(), error: {} }, audit([]), { ...audit(), auditReportVersion: 1 },
    { ...audit(), metadata: { vulnerabilities: { total: 2 } } }]) assert.throws(() => compareAudit(pack, report));
  for (const versions of [{}, lock([], 2), lock({}, 1)]) assert.throws(() => compareAudit(pack, audit(), versions));
  assert.throws(() => compareAudit(pack, audit({ one: { name: "one", nodes: Array(50_001).fill(one) } })), /50,000/);
});

test("file limits precede reads and parser errors never echo local file content", async () => {
  const valid = new Blob(["\uFEFF" + JSON.stringify(audit())]);
  assert.deepEqual(await readLocalJson(valid, "audit"), audit());
  for (const kind of ["audit", "lock"]) {
    let read = false;
    await assert.rejects(readLocalJson({ size: 21 * 1024 * 1024, text() { read = true; } }, kind), /MiB/);
    assert.equal(read, false);
    await assert.rejects(readLocalJson(new Blob([]), kind), /non-empty/);
    for (const value of ["null", "[]", "private contents"]) {
      await assert.rejects(readLocalJson(new Blob([value]), kind), error => error.message === "Could not read the " + kind + " file as a JSON object.");
    }
  }
});
