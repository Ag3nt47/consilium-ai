import assert from "node:assert/strict";
import test from "node:test";
import {
  applyWorkspaceEvents,
  closeWorkspacePane,
  emptyWorkspaceLayout,
  linkedPaneMissingNotice,
  loadWorkspaceLayout,
  moveWorkspacePane,
  observeWorkspaceRevision,
  openLinkedCopy,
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

const linkedOpen = (seq, path) => ({
  seq, ts: seq, kind: "message", sender: "gpt", source_event: `ev:node-mac/${seq}`, text: `WORKSPACE: update ${path}`,
});
const WINDOWS_MISSING = "Couldn't open handoff/README.md: The system cannot find the path specified. (os error 3)";

test("a file named by a linked computer explains itself when it is missing here", () => {
  const layout = applyWorkspaceEvents(emptyWorkspaceLayout(), [linkedOpen(1, "handoff/README.md")]);
  assert.match(linkedPaneMissingNotice(layout.panes[0], WINDOWS_MISSING), /on a linked computer.*choose Share/);
  // Any other failure, and any missing file named on this computer, keeps its own message.
  assert.equal(linkedPaneMissingNotice(layout.panes[0], "Access is denied. (os error 5)"), null);
  assert.equal(linkedPaneMissingNotice(layout.panes[0], null), null);
  const local = applyWorkspaceEvents(emptyWorkspaceLayout(), [{ ...linkedOpen(1, "handoff/README.md"), source_event: null }]);
  assert.equal(linkedPaneMissingNotice(local.panes[0], WINDOWS_MISSING), null);
});

test("the linked mark survives a restart and clears when this computer names the file", () => {
  const values = new Map();
  const storage = { getItem: (key) => values.get(key) ?? null, setItem: (key, value) => values.set(key, value) };
  saveWorkspaceLayout(storage, "c", applyWorkspaceEvents(emptyWorkspaceLayout(), [linkedOpen(1, "a.md")]));
  const restored = loadWorkspaceLayout(storage, "c");
  assert.equal(restored.panes[0].linked, true);
  const claimed = applyWorkspaceEvents(restored, [{ ...linkedOpen(2, "a.md"), source_event: null }]);
  assert.equal(claimed.panes[0].linked, false);
  // Once claimed here, a later linked message doesn't take it back.
  assert.equal(applyWorkspaceEvents(claimed, [linkedOpen(3, "a.md")]).panes[0].linked, false);
});

test("a linked message never marks a pane this computer opened, or a web page", () => {
  const mine = openWorkspacePane(emptyWorkspaceLayout(), "a.md", "human");
  const layout = applyWorkspaceEvents(mine, [linkedOpen(1, "a.md"), linkedOpen(2, "https://example.com/")]);
  assert.deepEqual(layout.panes.map((pane) => pane.linked), [undefined, undefined]);
});

test("a shared copy replaces the pane waiting for it, but not one showing a file that exists here", () => {
  const waiting = applyWorkspaceEvents(emptyWorkspaceLayout(), [linkedOpen(1, "handoff/README.md")]);
  const copy = "@linked/transfer-1/handoff/README.md";
  const replaced = openLinkedCopy(waiting, copy, "peer:Mac", "README.md");
  assert.deepEqual(replaced.panes.map((pane) => pane.path), [copy]);
  assert.equal(replaced.selected, copy);
  const shown = observeWorkspaceRevision(waiting, "handoff/README.md", "rev-1", 5);
  assert.deepEqual(openLinkedCopy(shown, copy, "peer:Mac").panes.map((pane) => pane.path), ["handoff/README.md", copy]);
});

test("opening a waiting file here keeps it when a shared copy arrives before the first read", () => {
  const path = "handoff/README.md";
  const copy = `@linked/transfer-1/${path}`;
  const waiting = applyWorkspaceEvents(emptyWorkspaceLayout(), [linkedOpen(1, path)]);
  const claimed = openWorkspacePane(waiting, path, "human");
  assert.equal(linkedPaneMissingNotice(claimed.panes[0], WINDOWS_MISSING), null);
  const updated = applyWorkspaceEvents(claimed, [linkedOpen(2, path)]);
  assert.deepEqual(openLinkedCopy(updated, copy, "peer:Mac").panes.map((pane) => pane.path), [path, copy]);
});

test("a human message from another computer leaves the waiting pane available for replacement", () => {
  const path = "handoff/README.md";
  const copy = `@linked/transfer-1/${path}`;
  const waiting = applyWorkspaceEvents(emptyWorkspaceLayout(), [linkedOpen(1, path)]);
  const remote = applyWorkspaceEvents(waiting, [{ ...linkedOpen(2, path), sender: "human" }]);
  assert.deepEqual(openLinkedCopy(remote, copy, "peer:Mac").panes.map((pane) => pane.path), [copy]);
});

/** A layout as versions before the linked mark saved it, after a message named the file. */
function savedBeforeUpgrade(path, sender = "gpt") {
  const values = new Map();
  const storage = { getItem: (key) => values.get(key) ?? null, setItem: (key, value) => values.set(key, value) };
  saveWorkspaceLayout(storage, "c", { ...openWorkspacePane(emptyWorkspaceLayout(), path, sender), lastSeq: 5 });
  return loadWorkspaceLayout(storage, "c");
}

test("a pane saved before the upgrade explains itself after a fresh linked update", () => {
  const layout = applyWorkspaceEvents(savedBeforeUpgrade("handoff/README.md"), [linkedOpen(6, "handoff/README.md")]);
  assert.match(linkedPaneMissingNotice(layout.panes[0], WINDOWS_MISSING), /on a linked computer/);
});

test("a pane saved before the upgrade is settled from messages already applied", () => {
  const path = "handoff/README.md";
  const linked = applyWorkspaceEvents(savedBeforeUpgrade(path), [linkedOpen(3, path)]);
  assert.match(linkedPaneMissingNotice(linked.panes[0], WINDOWS_MISSING), /on a linked computer/);
  assert.equal(linked.lastSeq, 5);
  // Named here as well, in either order: it belongs to this computer, even after a fresh linked update.
  for (const [mine, theirs] of [[2, 3], [3, 2]]) {
    const events = [{ ...linkedOpen(mine, path), source_event: null }, linkedOpen(theirs, path), linkedOpen(6, path)];
    assert.equal(applyWorkspaceEvents(savedBeforeUpgrade(path), events).panes[0].linked, false);
  }
});

test("closing a saved pane forgets who opened it before", () => {
  const path = "handoff/README.md";
  const mine = (seq) => ({ ...linkedOpen(seq, path), source_event: null });
  const close = (seq) => ({ ...linkedOpen(seq, path), text: `WORKSPACE: close ${path}` });
  // Opened here, closed, then opened again from a linked computer. Events may arrive out of order.
  const events = [linkedOpen(3, path), mine(1), close(2)];
  const reopened = applyWorkspaceEvents(savedBeforeUpgrade(path), [...events, linkedOpen(6, path)]);
  assert.match(linkedPaneMissingNotice(reopened.panes[0], WINDOWS_MISSING), /on a linked computer/);
  // The other way round, the file belongs to this computer.
  const claimed = applyWorkspaceEvents(savedBeforeUpgrade(path), [linkedOpen(1, path), close(2), mine(3)]);
  assert.equal(claimed.panes[0].linked, false);
});

test("a saved pane that a person opened or that has shown its file is never marked linked", () => {
  const opened = applyWorkspaceEvents(savedBeforeUpgrade("a.md", "human"), [linkedOpen(3, "a.md"), linkedOpen(6, "a.md")]);
  assert.equal(opened.panes[0].linked, undefined);
  const shown = observeWorkspaceRevision(savedBeforeUpgrade("a.md"), "a.md", "rev-1", 5);
  assert.equal(applyWorkspaceEvents(shown, [linkedOpen(6, "a.md")]).panes[0].linked, undefined);
});
