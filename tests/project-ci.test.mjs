import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { ciDotTitle, makeCiDots, makeWorkspaceCiDots, CI_DOT_TTL } from "../src/project-ci.mjs";

const st = (path, state, extra = {}) => ({
  project: path, path, branch: "main", commit: "abc1234", state, failed: [], runs: 1, url: null, detail: null, checked_at: 0, ...extra,
});

test("dot tooltips name the state, commit and failed jobs", () => {
  assert.equal(ciDotTitle(st("a", "pass")), "GitHub checks passing on main @abc1234");
  const fail = ciDotTitle(st("a", "fail", { failed: ["CI › Rust"], url: "https://github.com/o/a/actions/runs/1" }));
  assert.match(fail, /failing on main @abc1234\nFailed: CI › Rust\nClick the dot/);
  assert.match(ciDotTitle(st("a", "error", { detail: "gh not signed in" })), /unknown.*\ngh not signed in/);
});

test("lookups batch, share in-flight requests and expire after the TTL", async () => {
  let t = 0;
  const asked = [];
  const lookup = makeCiDots(async (paths) => {
    asked.push(paths);
    return paths.filter((p) => p !== "/w/private").map((p) => st(p, p === "/w/b" ? "fail" : "pass"));
  }, () => t);
  const [one, two] = await Promise.all([lookup(["/w/a", "/w/b", "/w/private"]), lookup(["/w/a"])]);
  assert.deepEqual(asked, [["/w/a", "/w/b", "/w/private"]]);
  assert.equal(one.get("/w/b").state, "fail");
  assert.equal(one.has("/w/private"), false);
  assert.equal(two.get("/w/a").state, "pass");
  await lookup(["/w/a", "/w/b"]);
  assert.equal(asked.length, 1, "fresh answers are reused");
  t += CI_DOT_TTL + 1;
  await lookup(["/w/a"]);
  assert.deepEqual(asked.at(-1), ["/w/a"]);
});

test("a failed request leaves dots unknown and retries next time", async () => {
  let fail = true;
  const lookup = makeCiDots(async (paths) => {
    if (fail) throw new Error("offline");
    return paths.map((p) => st(p, "pass"));
  });
  assert.equal((await lookup(["/w/a"])).size, 0);
  fail = false;
  assert.equal((await lookup(["/w/a"])).get("/w/a").state, "pass");
});

test("published rows in the chooser carry a CI dot", () => {
  const src = readFileSync(new URL("../src/UpdateMenu.tsx", import.meta.url), "utf8");
  assert.match(src, /e\.github && <CiDot status=\{ci\.get\(e\.path\)\} onDemand=\{e\.branch !== undefined\} \/>/);
  assert.match(src, /api\.githubProjectCi\(key, entry\.branch\)/);
  const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
  assert.match(css, /\.folder-ci\.ci-pass \{ background: #22c55e/);
  assert.match(css, /\.folder-ci\.ci-fail \{ background: #ef4444/);
});

test("each workspace asks the backend with its own root", async () => {
  const asked = [];
  const lookup = makeWorkspaceCiDots(async (root, paths) => {
    asked.push([root, paths]);
    return paths.map((p) => st(p, "pass"));
  });
  assert.equal((await lookup("/one", ["/one/a"])).get("/one/a").state, "pass");
  assert.equal((await lookup("/two", ["/two/b"])).get("/two/b").state, "pass");
  await lookup("/one", ["/one/a"]);
  assert.deepEqual(asked, [["/one", ["/one/a"]], ["/two", ["/two/b"]]]);
});

test("clearing the workspace lookup asks GitHub again even inside the two-minute window", async () => {
  let calls = 0;
  const lookup = makeWorkspaceCiDots(async (_root, want) => {
    calls += 1;
    return want.map((path) => ({ path, state: "pass", branch: "main", commit: "abc", failed: [], url: null, detail: null }));
  }, () => 0);
  await lookup("/w", ["/w/a"]);
  await lookup("/w", ["/w/a"]);
  assert.equal(calls, 1);
  lookup.clear();
  await lookup("/w", ["/w/a"]);
  assert.equal(calls, 2);
});

test("the update menu re-reads folders and GitHub checks every time it opens", () => {
  const src = readFileSync(new URL("../src/UpdateMenu.tsx", import.meta.url), "utf8");
  assert.match(src, /if \(!open\) return;\s*listings\.clear\(\);\s*ciFor\.clear\(\);\s*accountChecks\.clear\(\);\s*\}, \[open\]\);/);
});
