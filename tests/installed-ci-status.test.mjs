import test from "node:test";
import assert from "node:assert/strict";
import { gradeCiStatus } from "../scripts/check-installed-ci-status.mjs";

const repo = "Ag3nt47/consilium-ai";
const pass = { sha: "8c0c26dcc73dbc199ee519ff398061283bbc83b9" };
const fail = { sha: "12918e7ede5737c7723e9a9b7b20b9ef8a7b84f2", id: 15, name: "Rust test", marker: "fixture failed" };
const url = "https://github.com/" + repo + "/actions/runs/123/job/15";
const check = { id: 15, status: "completed", conclusion: "failure", name: "Rust test", html_url: url };
const other = { id: 16, status: "completed", conclusion: "success", name: "Front end" };
const prefix = "Checks for " + fail.sha.slice(0, 7) + " on " + repo + ":\n  completed    failure    Rust test\n  completed    success    Front end\nRESULT: FAILED (1 of 2).\n";
const follow = "Check the first failure before making changes.\n";

test("readable failed log must show the known real failure and a bounded tail", () => {
  const good = prefix + "--- end of the log of: Rust test ---\nfixture failed\n" + follow;
  assert.deepEqual(gradeCiStatus(good, [check, other], fail), { checks: 2, failed: 1, log: "readable known failure" });
  assert.throws(() => gradeCiStatus(good.replace("fixture failed", "unrelated"), [check, other], fail), /known real failure/);
  assert.throws(() => gradeCiStatus(good.replace("fixture failed", "fixture failed\n" + "line\n".repeat(40)), [check, other], fail), /known real failure/);
  assert.throws(() => gradeCiStatus(good.replace(follow, ""), [check, other], fail), /known real failure/);
});

test("unavailable log must retain exact failed-job link, not represent it as a readable log", () => {
  const good = prefix + "Log unavailable for Rust test. See " + url + "\n" + follow;
  assert.deepEqual(gradeCiStatus(good, [check, other], fail), { checks: 2, failed: 1, log: "exact job link only" });
  for (const value of [url.replace("/15", "/16"), "https://example.org/", "https://github.com/" + repo + "/commit/" + fail.sha]) {
    assert.throws(() => gradeCiStatus(good.replace(url, value), [check, other], fail), /exact failed-job link/);
  }
  assert.throws(() => gradeCiStatus(good.replace(url, "https://example.org/"), [{ ...check, html_url: "https://example.org/" }, other], fail), /exact failed-job link/);
  assert.throws(() => gradeCiStatus(good.replace("1 of 2", "1 of 1"), [check, other], fail), /Wrong failed check/);
});

test("all live check rows must agree, and unstable or wrong-commit fixtures cannot pass", () => {
  const good = "Checks for " + pass.sha.slice(0, 7) + " on " + repo + ":\n  completed    success    Front end\nRESULT: ALL PASSED (1).\n";
  assert.deepEqual(gradeCiStatus(good, [other], pass), { checks: 1, failed: 0, log: "not required" });
  assert.throws(() => gradeCiStatus(good.replace("Front end", "Different job"), [other], pass), /differ/);
  assert.throws(() => gradeCiStatus(good, [other, other], pass), /differ/);
  assert.throws(() => gradeCiStatus(good.replace(pass.sha.slice(0, 7), "0000000"), [other], pass), /Wrong commit/);
  assert.throws(() => gradeCiStatus(good, [{ ...other, status: "queued" }], pass), /not settled/);
  assert.throws(() => gradeCiStatus(good.replace("ALL PASSED", "STILL RUNNING"), [other], pass), /all-passed/);
});
