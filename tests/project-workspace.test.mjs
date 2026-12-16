import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const panel = readFileSync(new URL("../src/ProjectWorkspace.tsx", import.meta.url), "utf8");
const mermaid = readFileSync(new URL("../src/WorkspaceMermaid.tsx", import.meta.url), "utf8");
const model = readFileSync(new URL("../src/WorkspaceModel.tsx", import.meta.url), "utf8");
const moduleRenderer = readFileSync(new URL("../src/WorkspaceModuleRenderer.tsx", import.meta.url), "utf8");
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
  assert.doesNotMatch(panel, /allow-same-origin/);
  assert.match(native, /connect-src 'none'/);
  assert.match(native, /form-action 'none'/);
  assert.match(native, /canonicalize\(&candidate\)/);
  assert.match(native, /!file\.starts_with\(root\)/);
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
  assert.match(panel, /navigate-to 'none'/);
  assert.match(panel, /connect-src 'none'/);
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
  assert.match(panel, /shareRetryMs = eco \? 30_000 : 15_000/);
  assert.match(panel, /path\.startsWith\("@linked\/"\)/);
  assert.match(panel, /linked asset\$\{notice\.omitted === 1 \? "" : "s"\} omitted/);
});
