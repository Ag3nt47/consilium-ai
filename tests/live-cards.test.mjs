import assert from "node:assert/strict";
import test from "node:test";
import {
  emptyWorkspaceLayout, openWorkspacePane, visibleWorkspacePanes,
  workspaceCardUpdate, workspaceTarget,
} from "../src/workspace-state.mjs";

test("a card cannot turn a local file, private app page or malformed address into a workspace pane", () => {
  for (const address of [
    "notes.md", "../.env", "/etc/config", "@linked/mac/index.html", "C:\\project\\app.txt",
    "file:///tmp/test", "javascript:alert(0)", "data:text/html,hi", "http://example.org",
    "https://user:secret@example.com", "https://consilium-workspace.localhost/private",
    "map:1,2,23", "map:1,2,4/../../report", "map:0.00000001,0,12", "x".repeat(2050),
  ]) assert.equal(workspaceCardUpdate(address, "Title"), null, address);
});

test("a card reveals its address even over a maximized pane without altering project files", () => {
  let layout = emptyWorkspaceLayout();
  for (const name of ["a", "b", "c", "d"]) layout = openWorkspacePane(layout, name + ".txt", "human");
  const original = { ...layout, chatOnly: true, maximized: "b.txt" };
  const open = workspaceCardUpdate("https://Example.com/article", "Article");
  const shown = open(original);
  assert.equal(shown.chatOnly, false);
  assert.equal(shown.maximized, null);
  assert.equal(shown.selected, "https://example.com/article");
  assert.deepEqual(visibleWorkspacePanes(shown).at(-1).owners, ["human"]);
  assert.equal(visibleWorkspacePanes(shown).at(-1).title, "Article");
  assert.deepEqual(shown.panes.slice(0, 4), layout.panes);
  assert.deepEqual(open(shown), shown, "reopening reuses a pane");
  const map = workspaceCardUpdate("map:0,18.25,12", "A map")(shown);
  assert.deepEqual(workspaceTarget(map.selected), { kind: "map", latitude: 0, longitude: 18.25, zoom: 12 });
  assert.equal(visibleWorkspacePanes(map).at(-1).path, map.selected);
});
