import assert from "node:assert/strict";
import test from "node:test";
import {
  applyWorkspaceEvents,
  closeWorkspacePane,
  emptyWorkspaceLayout,
  loadWorkspaceLayout,
  moveWorkspacePane,
  observeWorkspaceRevision,
  openWorkspacePane,
  parseWorkspaceCommands,
  recordWorkspaceRevision,
  resolveWorkspacePane,
  saveWorkspaceLayout,
  visibleWorkspacePanes,
  workspaceOverflowPanes,
} from "../src/workspace-state.mjs";

test("workspace directives accept quoted paths and ignore examples in fences", () => {
  assert.deepEqual(parseWorkspaceCommands([
    "WORKSPACE: open docs/guide.md as Reader guide",
    "WORKSPACE: update \"site/home page.html\" as \"Landing page\"",
    "```text",
    "WORKSPACE: open should-not-open.html",
    "```",
    "WORKSPACE: close docs/guide.md",
  ].join("\n")), [
    { action: "open", path: "docs/guide.md", title: "Reader guide" },
    { action: "update", path: "site/home page.html", title: "Landing page" },
    { action: "close", path: "docs/guide.md", title: null },
  ]);
});

test("events open shared panes once, preserve owners and never replay handled commands", () => {
  const events = [
    { seq: 1, ts: 100, kind: "message", sender: "gpt", text: "WORKSPACE: open site/index.html as Demo" },
    { seq: 2, ts: 200, kind: "message", sender: "claude", text: "WORKSPACE: update site/index.html" },
    { seq: 3, kind: "message", sender: "human", text: "Looks good" },
  ];
  const first = applyWorkspaceEvents(emptyWorkspaceLayout(), events);
  assert.equal(first.panes.length, 1);
  assert.deepEqual(first.panes[0].owners, ["gpt", "claude"]);
  assert.equal(first.panes[0].pendingActor, "claude");
  assert.equal(first.lastSeq, 3);
  assert.deepEqual(applyWorkspaceEvents(first, events), first);
});

test("observed revisions bind AI declarations, human saves, and otherwise say external", () => {
  let layout = applyWorkspaceEvents(emptyWorkspaceLayout(), [
    { seq: 1, ts: 100, kind: "message", sender: "gpt", text: "WORKSPACE: open book.md" },
  ]);
  layout = observeWorkspaceRevision(layout, "book.md", "rev-1", 150);
  assert.equal(layout.panes[0].lastActor, "gpt");
  assert.equal(layout.panes[0].lastChangedAt, 100);

  layout = observeWorkspaceRevision(layout, "book.md", "rev-2", 300);
  assert.equal(layout.panes[0].lastActor, "external");
  assert.equal(layout.panes[0].lastChangedAt, 300);

  layout = recordWorkspaceRevision(layout, "book.md", "rev-3", "human", 400);
  assert.equal(layout.panes[0].lastActor, "human");
  assert.equal(layout.panes[0].fileRevision, "rev-3");
  assert.ok(layout.panes[0].owners.includes("human"));
});

test("a declaration arriving after the reader saw the bytes corrects external attribution", () => {
  let layout = openWorkspacePane(emptyWorkspaceLayout(), "site/index.html", "human");
  layout = observeWorkspaceRevision(layout, "site/index.html", "rev-1", 100);
  layout = observeWorkspaceRevision(layout, "site/index.html", "rev-2", 200);
  assert.equal(layout.panes[0].lastActor, "external");
  layout = applyWorkspaceEvents(layout, [
    { seq: 1, ts: 180, kind: "message", sender: "claude", text: "WORKSPACE: update site/index.html" },
  ]);
  layout = observeWorkspaceRevision(layout, "site/index.html", "rev-2", 220);
  assert.equal(layout.panes[0].lastActor, "claude");
  assert.equal(layout.panes[0].lastChangedAt, 180);
});

test("human layout changes persist per conversation", () => {
  const memory = new Map();
  const storage = {
    getItem: (key) => memory.get(key) ?? null,
    setItem: (key, value) => memory.set(key, value),
  };
  let layout = emptyWorkspaceLayout();
  for (const path of ["a.md", "b.html", "c.ts", "d.svg", "e.png"]) {
    layout = openWorkspacePane(layout, path, "human");
  }
  layout = moveWorkspacePane(layout, "e.png", -4);
  layout = { ...layout, chatPercent: 44, maximized: "c.ts" };
  saveWorkspaceLayout(storage, "chat-1", layout);
  const restored = loadWorkspaceLayout(storage, "chat-1");
  assert.equal(restored.panes[0].path, "e.png");
  assert.equal(restored.chatPercent, 44);
  assert.equal(restored.maximized, "c.ts");
  assert.equal(loadWorkspaceLayout(storage, "chat-2").panes.length, 0);
});

test("four tiles remain visible and additional panes use the fourth tile as tabs", () => {
  let layout = emptyWorkspaceLayout();
  for (const path of ["a.md", "b.md", "c.md", "d.md", "e.md", "f.md"]) {
    layout = openWorkspacePane(layout, path, "gpt");
  }
  layout = { ...layout, selected: "f.md" };
  assert.deepEqual(visibleWorkspacePanes(layout).map((pane) => pane.path), ["a.md", "b.md", "c.md", "f.md"]);
  assert.deepEqual(workspaceOverflowPanes(layout).map((pane) => pane.path), ["d.md", "e.md", "f.md"]);
  layout = { ...layout, maximized: "b.md" };
  assert.deepEqual(visibleWorkspacePanes(layout).map((pane) => pane.path), ["b.md"]);
});

test("canonical paths merge owners and close keeps the source file untouched", () => {
  let layout = openWorkspacePane(emptyWorkspaceLayout(), "/project/docs/readme.md", "human");
  layout = openWorkspacePane(layout, "docs/readme.md", "gpt");
  layout = resolveWorkspacePane(layout, "/project/docs/readme.md", "docs/readme.md");
  assert.equal(layout.panes.length, 1);
  assert.deepEqual(layout.panes[0].owners, ["gpt", "human"]);
  layout = closeWorkspacePane(layout, "docs/readme.md");
  assert.equal(layout.panes.length, 0);
});
