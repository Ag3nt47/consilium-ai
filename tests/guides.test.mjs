import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

test("the switch for explaining features on demand reaches a command that exists", () => {
  assert.match(read("src/api.ts"), /setGuidesOnDemand: .*invoke<void>\("set_guides_on_demand"/);
  assert.match(read("src-tauri/src/lib.rs"), /^ {12}set_guides_on_demand,$/m);
  assert.match(read("src/demo.ts"), /setGuidesOnDemand: async/);
  assert.match(read("src/App.tsx"), /council\?\.guides_on_demand \?\? true/);
  assert.match(read("src-tauri/src/config.rs"), /guides_on_demand: true,/);
});

test("the switch for the shorter history reaches a command that exists", () => {
  assert.match(read("src/api.ts"), /setShortHistory: .*invoke<void>\("set_short_history"/);
  assert.match(read("src-tauri/src/lib.rs"), /^ {12}set_short_history,$/m);
  assert.match(read("src/demo.ts"), /setShortHistory: async/);
  assert.match(read("src/App.tsx"), /council\?\.short_history \?\? true/);
  assert.match(read("src-tauri/src/config.rs"), /short_history: true,/);
});

test("the guides know the fences and answers the window uses", () => {
  const guides = read("src-tauri/src/guides.rs");
  for (const mark of ["```widget", "WIDGET-ACTION:", "```material", "```strata", "```status", "```scene", "SCENE-ACTION:", "WORKSPACE:", "```computer-control"]) {
    assert.ok(guides.includes(mark), mark);
  }
});
