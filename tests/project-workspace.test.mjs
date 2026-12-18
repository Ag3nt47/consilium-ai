import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  completeScopedWorkspaceSave,
  openScopedWorkspaceFile,
  reconcileWorkspaceSave,
  workspacePreviewUrl,
} from "../src/project-workspace-actions.mjs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const panel = readFileSync(new URL("../src/ProjectWorkspace.tsx", import.meta.url), "utf8");
const native = readFileSync(new URL("../src-tauri/src/project_workspace.rs", import.meta.url), "utf8");
const nativeApp = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");
const config = readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8");
const prompt = readFileSync(new URL("../src-tauri/src/prompt.rs", import.meta.url), "utf8");

test("project workspace stays hidden until a project conversation has an open pane", () => {
  assert.match(app, /current && projectWorkspaceRoot && projectWorkspace\.layout\.panes\.length/);
  assert.match(app, /conversation-shell\$\{projectWorkspaceVisible \? " with-project-workspace" : ""\}/);
  assert.match(app, /Chat full width/);
});

test("HTML previews have local assets but no Tauri or network authority", () => {
  assert.match(panel, /sandbox="allow-scripts"/);
  assert.match(panel, /convertFileSrc\("", "consilium-workspace"\)/);
  assert.match(panel, /name="consilium-project-workspace-preview"/);
  assert.doesNotMatch(panel, /allow-same-origin/);
  assert.match(native, /connect-src 'none'/);
  assert.match(native, /form-action 'none'/);
  assert.match(native, /same_file\(&file, &final_handle\)/);
  assert.match(native, /canonicalize\(&candidate\)/);
  assert.match(native, /!final_path\.starts_with\(root\)/);
  assert.match(config, /consilium-workspace:/);
});

test("native preview route is registered and bounded by the conversation project", () => {
  assert.match(nativeApp, /register_uri_scheme_protocol\("consilium-workspace"/);
  assert.match(nativeApp, /project_workspace_preview/);
  assert.match(nativeApp, /\.meta\(&id\)/);
  assert.match(native, /TEXT_LIMIT: u64 = 2 \* 1024 \* 1024/);
  assert.match(native, /ASSET_LIMIT: u64 = 12 \* 1024 \* 1024/);
});

test("project-scoped AI instructions describe open and non-destructive close commands", () => {
  assert.match(prompt, /WORKSPACE: open <project-relative path>/);
  assert.match(prompt, /WORKSPACE: update <project-relative path>/);
  assert.match(prompt, /WORKSPACE: close <project-relative path>/);
  assert.match(prompt, /close the pane without deleting the file/);
  assert.match(prompt, /show both versions when a newer revision is detected before replacement/);
});

test("editable workspace saves are hash-guarded and conflicts keep both versions", () => {
  assert.match(nativeApp, /project_workspace_save/);
  assert.match(native, /base_revision/);
  assert.match(native, /SaveResult::Conflict/);
  assert.match(panel, /Keep my reviewed draft/);
  assert.match(panel, /Use newer file/);
  assert.match(panel, /sandbox=\{preview\.kind === "html" \? "allow-scripts" : ""\}/);
  assert.doesNotMatch(panel, /navigate-to 'none'/);
  assert.match(panel, /name=\{preview\.kind === "html" \? "consilium-project-workspace-preview"/);
  assert.match(panel, /connect-src 'none'/);
  assert.match(native, /ReplaceFileW/);
  assert.match(native, /replace_if_revision_with/);
  assert.doesNotMatch(native, /replace_file\(&temporary, file\)/);
});

test("typing that arrives while a workspace save is pending remains unsaved", () => {
  assert.deepEqual(reconcileWorkspaceSave("first draft", "first draft", "first draft"), {
    draft: "first draft",
    dirty: false,
    typedDuringSave: false,
  });
  assert.deepEqual(reconcileWorkspaceSave("first draft plus more", "first draft", "first draft"), {
    draft: "first draft plus more",
    dirty: true,
    typedDuringSave: true,
  });
});

test("late saves cannot change a different or reopened editor generation", async () => {
  assert.match(panel, /editorScope\.current = scope/);
  assert.match(panel, /if \(editorScope\.current === scope\) editorScope\.current = null/);
  assert.match(panel, /isCurrent: \(\) => editorScope\.current === scope/);
  assert.match(panel, /api\.projectWorkspaceSave\(scope\.conversation, scope\.path, submitted, baseRevision, preview\.workspace_root\)/);
  for (const destination of [
    { conversation: "b", root: "/project-a", path: "book.md" },
    { conversation: "a", root: "/project-b", path: "book.md" },
    { conversation: "a", root: "/project-a", path: "other.md" },
    { conversation: "a", root: "/project-a", path: "book.md" },
    null,
  ]) {
    const scope = { conversation: "a", root: "/project-a", path: "book.md" };
    for (const failed of [false, true]) {
      let active = scope;
      let finish;
      let reject;
      const pending = new Promise((resolve, fail) => { finish = resolve; reject = fail; });
      const callbacks = [];
      const saving = completeScopedWorkspaceSave({
        save: () => pending,
        isCurrent: () => active === scope,
        apply: (result) => callbacks.push(result),
        fail: (error) => callbacks.push(error),
        settle: () => callbacks.push("settled"),
      });
      active = destination;
      if (failed) reject(new Error("old save failed"));
      else finish({ status: "saved", preview: { path: "book.md" } });
      await saving;
      assert.deepEqual(callbacks, [], "stale save must not alter preview, conflict, attribution, or saving state");
    }
  }
});

test("a current workspace save still applies its conflict and settles its own editor", async () => {
  const conflict = { status: "conflict", current: { path: "book.md", content: "# AI draft" } };
  const callbacks = [];
  await completeScopedWorkspaceSave({
    save: async () => conflict,
    isCurrent: () => true,
    apply: (result) => callbacks.push(result),
    fail: (error) => callbacks.push(error),
    settle: () => callbacks.push("settled"),
  });
  assert.deepEqual(callbacks, [conflict, "settled"]);
});

test("hidden workspace panes stay mounted so unsaved drafts survive layout toggles", () => {
  assert.match(app, /projectWorkspaceMounted/);
  assert.match(panel, /hidden=\{!visiblePaths\.has\(pane\.path\)\}/);
  assert.match(panel, /<section className="project-workspace" aria-label="Project Workspace" hidden=\{hidden\}>/);
});

test("workspace attribution distinguishes human, declared AI, and external edits", () => {
  assert.match(panel, /recordWorkspaceRevision\(current, path, revision, "human"/);
  assert.match(panel, /Changed by \{ownerName\(pane\.lastActor/);
  assert.match(panel, /another app or unreported AI/);
});

test("platform custom-protocol origins keep the token as a real path segment", () => {
  assert.equal(
    workspacePreviewUrl("http://consilium-workspace.localhost/", "token/site/index.html", "a b"),
    "http://consilium-workspace.localhost/token/site/index.html?revision=a%20b",
  );
  assert.equal(
    workspacePreviewUrl("consilium-workspace://localhost/", "/token/site/index.html", "12"),
    "consilium-workspace://localhost/token/site/index.html?revision=12",
  );
});

test("a picker result cannot add the old project's file after the conversation switches", async () => {
  let finishPick;
  const picked = new Promise((resolve) => { finishPick = resolve; });
  let scope = { conversation: "a", root: "/project-a" };
  let previews = 0;
  let commits = 0;
  const opening = openScopedWorkspaceFile({
    conversation: "a",
    root: "/project-a",
    pick: () => picked,
    preview: async () => { previews += 1; return { path: "old.html" }; },
    isCurrent: (conversation, root) => scope.conversation === conversation && scope.root === root,
    commit: () => { commits += 1; },
  });
  scope = { conversation: "b", root: "/project-b" };
  finishPick("/project-a/old.html");
  assert.equal(await opening, "stale");
  assert.equal(previews, 0);
  assert.equal(commits, 0);
});
