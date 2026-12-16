import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  openScopedWorkspaceFile,
  reconcileWorkspaceSave,
  workspacePreviewUrl,
} from "../src/project-workspace-actions.mjs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const panel = readFileSync(new URL("../src/ProjectWorkspace.tsx", import.meta.url), "utf8");
const mermaid = readFileSync(new URL("../src/WorkspaceMermaid.tsx", import.meta.url), "utf8");
const model = readFileSync(new URL("../src/WorkspaceModel.tsx", import.meta.url), "utf8");
const moduleRenderer = readFileSync(new URL("../src/WorkspaceModuleRenderer.tsx", import.meta.url), "utf8");
const native = readFileSync(new URL("../src-tauri/src/project_workspace.rs", import.meta.url), "utf8");
const nativeApp = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");
const peerSync = readFileSync(new URL("../src-tauri/src/peer_sync.rs", import.meta.url), "utf8");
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
  assert.match(prompt, /show both versions if another edit arrived first/);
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

test("v3 renderers keep rich previews inside their intended security boundaries", () => {
  assert.match(mermaid, /securityLevel: "strict"/);
  assert.match(mermaid, /htmlLabels: false/);
  assert.match(model, /STLLoader/);
  assert.match(model, /GLTFLoader/);
  assert.match(model, /setURLModifier/);
  assert.match(model, /references an asset outside this project workspace/);
  assert.match(model, /powerPreference: eco \? "low-power"/);
  assert.match(moduleRenderer, /sandbox="allow-scripts"/);
  assert.doesNotMatch(moduleRenderer, /allow-same-origin/);
  assert.match(moduleRenderer, /connect-src 'none'/);
  assert.match(moduleRenderer, /postMessage/);
});

test("linked workspaces sync only bounded open-file bundles and never overwrite projects", () => {
  assert.match(nativeApp, /project_workspace_share/);
  assert.match(nativeApp, /consilium:\/\/workspace/);
  assert.match(native, /SYNC_TOTAL_LIMIT: u64 = 16 \* 1024 \* 1024/);
  assert.match(native, /SYNC_FILE_COUNT: usize = 16/);
  assert.match(native, /does not walk the project tree/);
  assert.match(native, /join\("files"\)/);
  assert.match(panel, /Share this bounded file bundle with linked computers/);
  assert.doesNotMatch(panel, /shareRetryMs/);
  assert.match(nativeApp, /Linked workspace mirrors are read-only/);
  assert.match(native, /requested\.trim\(\)\.starts_with\(LINKED_PREFIX\)/);
  assert.match(peerSync, /replayed_workspace_transfer_cleans_chunks_without_reopening_the_pane/);
  assert.match(peerSync, /do not reopen the pane or/);
  assert.match(panel, /linked asset\$\{notice\.omitted === 1 \? "" : "s"\} omitted/);
  assert.match(native, /opened\.path = requested\.to_string\(\)/);
});

test("model and Module fetches may read only the confined workspace protocol", () => {
  const csp = JSON.parse(config).app.security.csp;
  assert.match(csp, /connect-src[^;]*consilium-workspace:/);
  assert.match(csp, /connect-src[^;]*http:\/\/consilium-workspace\.localhost/);
  assert.match(csp, /img-src[^;]*consilium-workspace:/);
  assert.match(moduleRenderer, /fetch\(url/);
  assert.match(model, /fetch\(previewUrl/);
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
