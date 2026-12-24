import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { emptyWorkspaceLayout, openWorkspacePane, workspaceAddress } from "../src/workspace-state.mjs";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");

test("in the app a live site or map opens in the workspace, never in a frame in the chat", () => {
  const material = read("../src/MaterialCard.tsx");
  assert.match(material, /if \(IN_APP\) return openLive\(\);/);
  assert.match(material, /IN_APP \? openLive\(\) : setWindowLive/);
  assert.match(material, /openInWorkspace\(material\.content, material\.title\)/);
  assert.match(read("../src/WidgetMap.tsx"), /if \(IN_APP\) openInWorkspace\(/);
});

test("the workspace opens what a card asks for, in the conversation being shown", () => {
  const workspace = read("../src/ProjectWorkspace.tsx");
  assert.match(workspace, /onOpenInWorkspace\(\(\{ address, title \}\) => \{\s*setStored\(\(layout\) => openWorkspacePane\(layout, address, "human", title\)\)/);
  const layout = openWorkspacePane({ ...emptyWorkspaceLayout(), chatOnly: true }, "https://example.com/", "human", "Example");
  assert.equal(layout.selected, "https://example.com/");
  assert.equal(layout.panes[0].title, "Example");
  assert.equal(layout.chatOnly, false);
});

test("a map card's point is always an address the workspace takes", () => {
  for (const degrees of [0, 1e-7, -1e-7, 48.8566, -89.9999999]) {
    const point = Number(degrees.toFixed(6));
    assert.ok(workspaceAddress(`map:${point},${point},12`), String(degrees));
  }
});
