import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const workflow = readFileSync(new URL("../.github/workflows/release.yml", import.meta.url), "utf8");

// The release job can write releases, and a tag or branch can be moved to different code.
test("the release workflow runs only actions pinned to an exact commit", () => {
  const used = [...workflow.matchAll(/^\s*(?:-\s+)?uses:\s*(\S+)/gm)].map((match) => match[1]);
  assert.ok(used.length > 0);
  const movable = used.filter((action) => !action.startsWith("./") && !/@[0-9a-f]{40}$/.test(action));
  assert.deepEqual(movable, []);
});

test("the pinned Rust action is still told which toolchain to install", () => {
  assert.match(workflow, /dtolnay\/rust-toolchain@[0-9a-f]{40}[^\n]*\n\s+with:\s*\n\s+toolchain: stable\b/);
});
