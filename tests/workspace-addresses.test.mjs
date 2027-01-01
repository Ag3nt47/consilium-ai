import assert from "node:assert/strict";
import test from "node:test";
import {
  applyWorkspaceEvents, closeWorkspacePane, emptyWorkspaceLayout, normalizeWorkspacePath, openWorkspacePane,
  parseWorkspaceCommands, sanitizeWorkspaceLayout, workspaceAddress, workspaceAddressFromEntry, workspaceHasFiles,
  toggleWorkspace, workspaceIsOpen, workspaceMapEmbedUrl, workspacePaneLabel, workspaceTarget,
} from "../src/workspace-state.mjs";

test("a pane can be named by a secure web address, kept exactly as one spelling", () => {
  assert.equal(workspaceAddress("https://example.com"), "https://example.com/");
  assert.equal(workspaceAddress("  HTTPS://Example.com/a//b?q=1#top "), "https://example.com/a//b?q=1#top");
  assert.equal(normalizeWorkspacePath("https://example.com/a//b"), "https://example.com/a//b", "slashes in an address are not collapsed like a path's");
  assert.equal(normalizeWorkspacePath('"https://example.com/play"'), "https://example.com/play");
});

test("addresses that could leak or run something are refused, not treated as files", () => {
  for (const bad of [
    "http://example.com", "https://user:secret@example.com/", "https://", "https://exa mple.com",
    "https://localhost/", "https://tauri.localhost/index.html", "https://consilium-workspace.localhost/x", "https://LOCALHOST.:8443/",
    "javascript:alert(1)", "data:text/html,<script>1</script>", "file:///C:/Users/me/secret.txt",
    "ftp://example.com/x", "blob:https://example.com/1", "about:blank", "view-source:https://example.com",
    `https://example.com/${"a".repeat(2100)}`,
  ]) {
    assert.equal(workspaceAddress(bad), null, bad);
    assert.equal(normalizeWorkspacePath(bad), null, `${bad} must not become a file pane`);
  }
});

test("project file paths are read as before", () => {
  assert.equal(normalizeWorkspacePath("./site//index.html"), "site/index.html");
  assert.equal(normalizeWorkspacePath("docs\\plan.md"), "docs/plan.md");
  assert.equal(normalizeWorkspacePath("@linked/mac/site/index.html"), "@linked/mac/site/index.html");
  assert.equal(normalizeWorkspacePath("maps/europe.svg"), "maps/europe.svg");
  assert.equal(normalizeWorkspacePath("map-notes.md"), "map-notes.md");
  assert.deepEqual(workspaceTarget("site/index.html"), { kind: "file", path: "site/index.html" });
});

test("a map is a point with a zoom, in either spelling", () => {
  assert.equal(workspaceAddress("map:48.8584,2.2945"), "map:48.8584,2.2945,12");
  assert.equal(workspaceAddress("map 48.8584, 2.2945, 15"), "map:48.8584,2.2945,15");
  assert.equal(workspaceAddress("MAP: -33.86 , 151.21"), "map:-33.86,151.21,12");
  assert.deepEqual(workspaceTarget("map:48.8584,2.2945,15"), { kind: "map", latitude: 48.8584, longitude: 2.2945, zoom: 15 });
  for (const bad of ["map:91,0", "map:0,181", "map:0,0,0", "map:0,0,20", "map:paris", "map 1,2,3,4"]) {
    assert.equal(workspaceAddress(bad), null, bad);
    assert.equal(normalizeWorkspacePath(bad), null, `${bad} must not become a file pane`);
  }
});

test("a map pane loads an OpenStreetMap view centred on its point", () => {
  const url = new URL(workspaceMapEmbedUrl({ latitude: 48.8584, longitude: 2.2945, zoom: 15 }));
  assert.equal(url.origin + url.pathname, "https://www.openstreetmap.org/export/embed.html");
  assert.equal(url.searchParams.get("marker"), "48.8584,2.2945");
  const [west, south, east, north] = url.searchParams.get("bbox").split(",").map(Number);
  assert.ok(west < 2.2945 && 2.2945 < east && south < 48.8584 && 48.8584 < north);
  assert.ok(east - west < 0.1, "zoom 15 is a few streets, not a country");
  const wide = new URL(workspaceMapEmbedUrl({ latitude: 0, longitude: 179.9, zoom: 2 })).searchParams.get("bbox").split(",").map(Number);
  assert.ok(wide[0] >= -180 && wide[2] <= 180 && wide[1] >= -85 && wide[3] <= 85, "the view stays on the map");
});

test("what a person types in the address box becomes a web page or a map, never a file", () => {
  assert.equal(workspaceAddressFromEntry("example.com"), "https://example.com/");
  assert.equal(workspaceAddressFromEntry("www.example.com/games?level=2"), "https://www.example.com/games?level=2");
  assert.equal(workspaceAddressFromEntry("https://example.com/x"), "https://example.com/x");
  assert.equal(workspaceAddressFromEntry("map 51.5, -0.12"), "map:51.5,-0.12,12");
  for (const bad of ["", "   ", "hello world", "http://example.com", "javascript:alert(1)", "localhost", "notes", "C:\\Users\\me\\file.txt"]) {
    assert.equal(workspaceAddressFromEntry(bad), null, bad);
  }
});

test("a pane with no title is named after its site, its point or its file", () => {
  assert.equal(workspacePaneLabel("https://www.example.com/a/b"), "example.com");
  assert.equal(workspacePaneLabel("map:48.8584,2.2945,15"), "Map 48.8584, 2.2945");
  assert.equal(workspacePaneLabel("site/index.html"), "index.html");
});

test("an AI opens and closes a web page or a map with the same WORKSPACE lines as a file", () => {
  const text = [
    "WORKSPACE: open https://example.com/play as Chess",
    "WORKSPACE: open map 48.8584, 2.2945, 15 as Eiffel Tower",
    "WORKSPACE: open http://example.com/insecure",
    "```",
    "WORKSPACE: open https://example.com/in-a-code-block",
    "```",
  ].join("\n");
  assert.deepEqual(parseWorkspaceCommands(text), [
    { action: "open", path: "https://example.com/play", title: "Chess" },
    { action: "open", path: "map:48.8584,2.2945,15", title: "Eiffel Tower" },
  ]);
  let layout = applyWorkspaceEvents(emptyWorkspaceLayout(), [{ seq: 1, ts: 10, kind: "message", sender: "claude", text }]);
  assert.deepEqual(layout.panes.map((pane) => [pane.path, pane.title, pane.owners]), [
    ["https://example.com/play", "Chess", ["claude"]],
    ["map:48.8584,2.2945,15", "Eiffel Tower", ["claude"]],
  ]);
  layout = applyWorkspaceEvents(layout, [{ seq: 2, ts: 20, kind: "message", sender: "claude", text: "WORKSPACE: close https://example.com/play" }]);
  assert.deepEqual(layout.panes.map((pane) => pane.path), ["map:48.8584,2.2945,15"]);
});

test("the box can be open with nothing in it, and stops being 'empty' once something opens", () => {
  let layout = { ...emptyWorkspaceLayout(), launcher: true };
  assert.equal(workspaceIsOpen(emptyWorkspaceLayout()), false);
  assert.equal(workspaceIsOpen(layout), true);
  assert.equal(sanitizeWorkspaceLayout(layout).launcher, true);
  layout = openWorkspacePane(layout, "https://example.com/", "human");
  assert.equal(layout.launcher, false);
  assert.equal(workspaceIsOpen(layout), true);
  assert.equal(sanitizeWorkspaceLayout({ ...layout, launcher: true }).launcher, false, "a saved layout with panes never restores as empty");
  assert.equal(workspaceIsOpen(closeWorkspacePane(layout, "https://example.com/")), false);
});

test("only file panes need the project folder", () => {
  let layout = openWorkspacePane(emptyWorkspaceLayout(), "https://example.com/", "human");
  layout = openWorkspacePane(layout, "map:1,2,3", "human");
  assert.equal(workspaceHasFiles(layout), false);
  assert.equal(workspaceHasFiles(openWorkspacePane(layout, "README.md", "human")), true);
});

test("saved layouts keep web and map panes and drop any that are no longer allowed", () => {
  const saved = {
    version: 1, selected: "https://example.com/", maximized: null, chatPercent: 38, chatOnly: false, lastSeq: 3,
    panes: [{ path: "https://example.com/", owners: ["human"] }, { path: "javascript:alert(1)", owners: [] }, { path: "map:1,2,3", owners: [] }],
  };
  assert.deepEqual(sanitizeWorkspaceLayout(saved).panes.map((pane) => pane.path), ["https://example.com/", "map:1,2,3"]);
});

test("only the web pane may run a page with its own origin, and it can never take over the app window", async () => {
  const { readFileSync } = await import("node:fs");
  const pane = readFileSync(new URL("../src/WorkspaceAddressPane.tsx", import.meta.url), "utf8");
  const sandbox = /const WEB_PANE_SANDBOX = "([^"]+)"/.exec(pane)?.[1].split(" ") ?? [];
  assert.ok(sandbox.includes("allow-scripts") && sandbox.includes("allow-same-origin"));
  for (const refused of ["allow-top-navigation", "allow-top-navigation-by-user-activation", "allow-downloads"]) {
    assert.ok(!sandbox.includes(refused), refused);
  }
  assert.match(pane, /referrerPolicy="no-referrer"/);
  assert.match(pane, /\{!hidden && <WebPageView url=\{address\}[^\n]*fallback=\{frame\} \/>\}/, "hidden sites and maps stop running, both use the separate view when visible");
  assert.match(readFileSync(new URL("../src/ProjectWorkspace.tsx", import.meta.url), "utf8"), /<WorkspaceAddressPane [^\n]*hidden=\{idle\}/, "the whole workspace can be put away too");
});

test("files reach a web pane only through its system file picker", async () => {
  const { readFileSync } = await import("node:fs");
  const { runInNewContext } = await import("node:vm");
  const source = readFileSync(new URL("../src-tauri/src/web_panes.rs", import.meta.url), "utf8");
  const guard = /const NO_DROPPED_FILES: &str = r#"([\s\S]*?)"#;/.exec(source)?.[1] ?? "";
  assert.doesNotThrow(() => new Function(guard));
  class Event {
    preventDefault() { this.prevented = true; }
    stopImmediatePropagation() { this.stopped = true; }
  }
  class DataTransfer {
    constructor(types, files = []) { this._types = types; this._files = files; }
    get types() { return this._types; }
    get files() { return this._files; }
    set dropEffect(value) { this.effect = value; }
  }
  class DragEvent extends Event {
    constructor(transfer) { super(); this.transfer = transfer; }
    get dataTransfer() { return this.transfer; }
  }
  class ClipboardEvent extends Event {
    constructor(transfer) { super(); this.transfer = transfer; }
    get clipboardData() { return this.transfer; }
  }
  const listeners = new Map();
  const window = { addEventListener: (kind, run, capture) => {
    assert.equal(capture, true);
    listeners.set(kind, run);
  } };
  runInNewContext(guard, { window, Event, DataTransfer, DragEvent, ClipboardEvent });

  const textDrag = new DragEvent(new DataTransfer(["text/plain"]));
  listeners.get("drop")(textDrag);
  assert.equal(textDrag.prevented, undefined, "ordinary page dragging still works");
  const fileDrag = new DragEvent(new DataTransfer(["Files"], [{}]));
  listeners.get("dragover")(fileDrag);
  assert.deepEqual([fileDrag.prevented, fileDrag.stopped, fileDrag.transfer.effect], [true, true, "none"]);
  const textPaste = new ClipboardEvent(new DataTransfer(["text/plain"]));
  listeners.get("paste")(textPaste);
  assert.equal(textPaste.prevented, undefined, "ordinary text paste still works");
  const filePaste = new ClipboardEvent(new DataTransfer(["image/png"], [{}]));
  listeners.get("paste")(filePaste);
  assert.deepEqual([filePaste.prevented, filePaste.stopped], [true, true]);
});

test("AIs are told how to open a web page, a map and a window of their own, and what they cannot do", async () => {
  const { readFileSync } = await import("node:fs");
  const prompt = readFileSync(new URL("../src-tauri/src/prompt.rs", import.meta.url), "utf8");
  const guidance = /PROJECT_WORKSPACE_GUIDANCE: &str = "([^"]+)"/.exec(prompt)?.[1] ?? "";
  assert.match(guidance, /WORKSPACE: open https:\/\/<address> \[as <title>\]/);
  assert.match(guidance, /WORKSPACE: open map <latitude>,<longitude>\[,<zoom>\]/);
  assert.match(guidance, /you cannot see or act inside those/);
  assert.match(guidance, /one self-contained HTML file in the project, with no network requests/);
  for (const example of ["https://example.com/a", "map 48.85,2.35", "map 48.85,2.35,14"]) {
    assert.ok(normalizeWorkspacePath(example), `${example} must open as the guidance says`);
  }
});

test("the Workspace button opens an empty workspace, and puts one with panes away without losing them", () => {
  const empty = emptyWorkspaceLayout();
  const opened = toggleWorkspace(empty);
  assert.ok(workspaceIsOpen(opened) && !opened.chatOnly);
  assert.equal(workspaceIsOpen(toggleWorkspace(opened)), false);
  const map = openWorkspacePane(opened, "map:48.85,2.35,12", "human");
  const away = toggleWorkspace(map);
  assert.deepEqual([away.chatOnly, away.panes], [true, map.panes]);
  assert.equal(toggleWorkspace(away).chatOnly, false);
  // The last pane was closed while the workspace was away: the button still opens it.
  assert.ok(workspaceIsOpen(toggleWorkspace({ ...empty, chatOnly: true })) && !toggleWorkspace({ ...empty, chatOnly: true }).chatOnly);
});

test("a web page's own view is drawn only where nothing of Consilium's is in front of it", async () => {
  const { webPanePlace } = await import("../src/web-pane-place.mjs");
  const window = { width: 1000, height: 700 };
  const rect = { left: 400, top: 100, width: 500, height: 400 };
  assert.deepEqual(webPanePlace(rect, window, () => true), { x: 400, y: 100, width: 500, height: 400, viewport: 1000 });
  // A menu 80 px square anywhere over the pane hides the page.
  for (const [left, top] of [[400, 100], [610, 250], [820, 420]]) {
    const menu = (x, y) => x >= left && x <= left + 80 && y >= top && y <= top + 80;
    assert.equal(webPanePlace(rect, window, (x, y) => !menu(x, y)), null, `${left},${top}`);
  }
  assert.equal(webPanePlace({ ...rect, top: 400 }, window, () => true), null, "partly below the window");
  assert.equal(webPanePlace({ ...rect, left: -50 }, window, () => true), null, "partly off the side");
  assert.equal(webPanePlace({ ...rect, width: 0 }, window, () => true), null, "chat at full width");
});

test("a pane says what happened to a download, and never at unreadable length", async () => {
  const { webPaneNotice } = await import("../src/web-pane-place.mjs");
  assert.equal(webPaneNotice("download", "a.zip"), "Downloading a.zip. Choose where to save it.");
  assert.equal(webPaneNotice("saved", "/tmp/a.zip"), "Saved to /tmp/a.zip");
  assert.match(webPaneNotice("download-cancelled", "a.zip"), /cancelled/);
  assert.match(webPaneNotice("download-failed", "a.zip: the download did not finish"), /^Not downloaded/);
  assert.match(webPaneNotice("blocked", "http://example.com/"), /blocked an address/);
  assert.ok(webPaneNotice("blocked", `https://example.com/${"a".repeat(5000)}`).length < 300);
});
