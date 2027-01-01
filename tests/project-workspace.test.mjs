import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { emptyWorkspaceLayout, openLinkedCopy, openWorkspacePane } from "../src/workspace-state.mjs";
import {
  completeScopedWorkspaceSave,
  openScopedWorkspaceFile,
  reconcileWorkspaceSave,
  stageScopedWorkspaceDraft,
  workspacePreviewUrl,
} from "../src/project-workspace-actions.mjs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const panel = readFileSync(new URL("../src/ProjectWorkspace.tsx", import.meta.url), "utf8");
// The frame a project's HTML runs in; ProjectWorkspace.tsx gives it the address.
const bridgedFrame = readFileSync(new URL("../src/WindowBridge.tsx", import.meta.url), "utf8");
const mermaid = readFileSync(new URL("../src/WorkspaceMermaid.tsx", import.meta.url), "utf8");
const model = readFileSync(new URL("../src/WorkspaceModel.tsx", import.meta.url), "utf8");
const moduleRenderer = readFileSync(new URL("../src/WorkspaceModuleRenderer.tsx", import.meta.url), "utf8");
const native = readFileSync(new URL("../src-tauri/src/project_workspace.rs", import.meta.url), "utf8");
const nativeApp = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");
const cleanup = readFileSync(new URL("../src-tauri/src/conversation_cleanup.rs", import.meta.url), "utf8");
const peerSync = readFileSync(new URL("../src-tauri/src/peer_sync.rs", import.meta.url), "utf8");
const config = readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8");
const prompt = readFileSync(new URL("../src-tauri/src/prompt.rs", import.meta.url), "utf8");

test("project workspace stays hidden until a project conversation has an open pane", () => {
  assert.match(app, /current && workspaceIsOpen\(projectWorkspace\.layout\) && !projectWorkspace\.layout\.chatOnly/);
  assert.match(app, /conversation-shell\$\{projectWorkspaceVisible \? " with-project-workspace" : ""\}/);
  // One button, in the row under the chat, named and reachable; the pane's Close does the same.
  assert.equal(app.match(/className=\{`btn [^`]*workspace-toggle/g).length, 1);
  assert.match(app, /aria-pressed=\{projectWorkspaceVisible\} onClick=\{\(\) => projectWorkspace\.update\(toggleWorkspace\)\}/);
  assert.match(panel, /onClick=\{\(\) => update\(toggleWorkspace\)\}>\s+Close/);
});

test("HTML previews have local assets but no Tauri or network authority", () => {
  assert.match(bridgedFrame, /sandbox="allow-scripts"\n/);
  assert.doesNotMatch(panel, /sandbox="allow-scripts/, "every scripted project frame goes through BridgedFrame");
  assert.match(panel, /convertFileSrc\("", "consilium-workspace"\)/);
  assert.match(panel, /name="consilium-project-workspace-preview"/);
  assert.doesNotMatch(panel + bridgedFrame, /allow-same-origin/);
  assert.match(native, /connect-src 'none'/);
  assert.match(native, /form-action 'none'/);
  assert.match(native, /same_file\(&file, &final_handle\)/);
  assert.match(native, /canonicalize\(&candidate\)/);
  assert.match(native, /!final_path\.starts_with\(root\)/);
  assert.match(config, /consilium-workspace:/);
});

test("native preview route is registered and bounded by the conversation project", () => {
  assert.match(nativeApp, /register_asynchronous_uri_scheme_protocol\("consilium-workspace"/);
  assert.match(nativeApp, /project_workspace_preview/);
  assert.match(nativeApp, /\.meta\(&id\)/);
  assert.match(native, /TEXT_LIMIT: u64 = 2 \* 1024 \* 1024/);
  assert.match(native, /ASSET_LIMIT: u64 = 12 \* 1024 \* 1024/);
});

test("protocol assets validate the persisted project in the bound profile before opening files", () => {
  const store = readFileSync(new URL("../src-tauri/src/store.rs", import.meta.url), "utf8");
  const settings = readFileSync(new URL("../src-tauri/src/config.rs", import.meta.url), "utf8");
  assert.match(nativeApp, /context\.app_handle\(\)\.try_state::<AppState>\(\)/);
  assert.match(nativeApp, /responder\.respond\(project_workspace::protocol\(engine\.as_deref\(\), request\)\)/);
  assert.match(native, /File::open\(profile\.join\("project-workspace\.lock"\)\)[\s\S]*?try_lock_shared\(\)/);
  assert.match(native, /store\.saved_workspace\(conversation\)\?[\s\S]*?config\.saved_default_workspace\(\)\?/);
  assert.match(native, /binding\.profile\.as_path\(\) != profile/);
  assert.match(native, /current_workspace\(&binding\)\.and_then\(\|workspace\| canonical_root\(&workspace\)\)/);
  assert.match(native, /fn live_binding_root[\s\S]*?store\.saved_workspace\(&binding\.conversation\)\?[\s\S]*?linked_preview_root\(&binding\.profile, &binding\.conversation, &expected\.transfer\)[\s\S]*?saved_effective_workspace\(store, config, &binding\.conversation\)/);
  const readMeta = store.slice(store.indexOf("fn saved_workspace("), store.indexOf("pub fn rename("));
  assert.match(readMeta, /fs::File::open\(self\.meta_path\(id\)\)/);
  assert.doesNotMatch(readMeta, /recover_meta\(|write_meta\(/);
  const readDefault = settings.slice(settings.indexOf("fn saved_default_workspace("), settings.indexOf("pub fn access("));
  assert.match(readDefault, /std::fs::File::open\(&self\.path\)/);
  assert.doesNotMatch(readDefault, /self\.current\(|self\.save\(/);
});

test("project preview admission and deletion share the edit lease; reading never renews a stale token", () => {
  const admission = native.slice(native.indexOf("fn admit_preview("), native.indexOf("fn read_admitted_preview("));
  assert.match(admission, /let _lock = lock_edits\(profile\)\?;[\s\S]*?current_workspace\(\)[\s\S]*?project_token_for\(profile, conversation, &root, folder\)/);
  const reading = native.slice(native.indexOf("fn read_admitted_preview("), native.indexOf("const HTML_CSP"));
  assert.match(reading, /preview_in_root\(&admission\.token, &admission\.root, requested, admission\.linked, admission\.copy_folder\.as_deref\(\)\)/);
  const fileRead = native.slice(native.indexOf("fn preview_in_root("), native.indexOf("fn replace_project_file("));
  assert.doesNotMatch(fileRead, /token_for\(/);
  assert.match(nativeApp, /project_workspace::preview_scoped\(\s*&engine\.data, &id,[\s\S]*?\|\| command_workspace\(&engine, &id\)/);
  assert.match(nativeApp, /fn command_workspace\([^{]+\{\s*working_folder\(&engine\.store, id, engine\.config\.get\(\)\.default_workspace\)/);
  assert.match(nativeApp, /fn working_folder\([^{]+\{\s*if let Some\(selected\) = store\.saved_workspace\(id\)\?\.or\(default\)/);
  assert.match(nativeApp, /async fn delete_conversation\([\s\S]*?lock_edits\(&engine\.data\)\?[\s\S]*?engine\.store\.delete\(&id\)[\s\S]*?revoke_conversation\(&id\)/);
  assert.match(nativeApp, /async fn delete_all_conversations\([\s\S]*?conversation_cleanup::confirm\(&state\.engine, operation_id\)\.await/);
  const applyCleanup = cleanup.slice(cleanup.indexOf("async fn apply("), cleanup.indexOf("pub(crate) fn is_control("));
  assert.match(applyCleanup, /lock_edits\(&data\)\?[\s\S]*?still_authorized\(\)[\s\S]*?operation\.finish\(&store\)[\s\S]*?revoke_conversation\(id\)/);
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
  assert.match(panel, /<BridgedFrame[\s\S]*?src=\{htmlPreviewUrl\}/);
  assert.doesNotMatch(panel, /navigate-to 'none'/);
  assert.match(panel, /name="consilium-project-workspace-preview"/);
  assert.match(native, /connect-src 'none'/);
  assert.match(native, /ReplaceFileW/);
  assert.match(native, /replace_if_revision_with/);
  assert.doesNotMatch(native, /replace_file\(&temporary, file\)/);
});

test("desktop HTML keeps the tokenized URI; only Markdown and the demo's own windows use srcdoc", () => {
  assert.match(panel, /if \(preview\.kind !== "markdown"\) return null;/);
  // HTML text reaches a frame only in the browser demo, whose files the demo itself supplies.
  assert.match(panel, /preview\.kind === "html" && !IN_APP && \(\s*<BridgedFrame[\s\S]*?srcDoc=\{renderedDraft\}/);
  assert.equal(panel.match(/srcDoc=\{renderedDraft\}/g).length, 1);
  assert.match(panel, /sandbox=""[\s\S]*?srcDoc=\{liveDocument\}/);
  assert.doesNotMatch(panel, /htmlEditorDocument|EDITOR_HTML_CSP/);
  assert.match(panel, /!IN_APP \|\| linked \|\| hidden \|\| !showPreview/);
  assert.match(panel, /projectWorkspaceStageHtmlDraft\(draftRequest\.conversation, draftRequest\.path, draftRequest\.content, draftRequest\.root, draftRequest\.token\)/);
  assert.match(panel, /editorScope\.current === scope && draftGeneration\.current === draftRequest/);
  assert.match(panel, /projectWorkspaceReleaseHtmlDraft\(draftRequest\.token, nonce\)/);
  assert.match(panel, /current\.url === next\.url && current\.workspace_root === next\.workspace_root/,
    "a refreshed token must supersede the expired URL even when file bytes are unchanged");
  assert.match(nativeApp, /project_workspace_stage_html_draft,\s+project_workspace_release_html_draft,/);
  assert.match(native, /draft_bytes\(&token, &file, nonce\)/);
  assert.match(native, /header\("Content-Security-Policy", HTML_CSP\)/);
});

test("stale draft registration releases its nonce without replacing a newer visible preview", async () => {
  let activeGeneration = "first";
  let resolveFirst;
  let resolveSecond;
  const visible = [];
  const released = [];
  const errors = [];
  const release = async (nonce) => { released.push(nonce); };
  const stopFirst = stageScopedWorkspaceDraft({
    stage: () => new Promise((resolve) => { resolveFirst = resolve; }),
    isCurrent: () => activeGeneration === "first",
    publish: (nonce) => visible.push(nonce), fail: (error) => errors.push(error), release,
  });
  activeGeneration = "second";
  const stopSecond = stageScopedWorkspaceDraft({
    stage: () => new Promise((resolve) => { resolveSecond = resolve; }),
    isCurrent: () => activeGeneration === "second",
    publish: (nonce) => visible.push(nonce), fail: (error) => errors.push(error), release,
  });
  resolveSecond("second-nonce");
  await Promise.resolve();
  resolveFirst("first-nonce");
  await Promise.resolve();
  stopFirst();
  assert.deepEqual(visible, ["second-nonce"]);
  assert.deepEqual(released, ["first-nonce"]);
  stopSecond();
  stopSecond();
  assert.deepEqual(released, ["first-nonce", "second-nonce"]);
  assert.deepEqual(errors, []);
});

test("closing a pending draft releases its late nonce, and a current error is visible", async () => {
  let finish;
  const published = [];
  const released = [];
  const errors = [];
  const close = stageScopedWorkspaceDraft({
    stage: () => new Promise((resolve) => { finish = resolve; }),
    isCurrent: () => true,
    publish: (nonce) => published.push(nonce), fail: (error) => errors.push(error),
    release: async (nonce) => { released.push(nonce); },
  });
  close();
  finish("closed-nonce");
  await Promise.resolve();
  const failed = new Error("workspace changed");
  stageScopedWorkspaceDraft({
    stage: async () => { throw failed; }, isCurrent: () => true,
    publish: (nonce) => published.push(nonce), fail: (error) => errors.push(error),
    release: async (nonce) => { released.push(nonce); },
  });
  await Promise.resolve();
  assert.deepEqual(published, []);
  assert.deepEqual(released, ["closed-nonce"]);
  assert.deepEqual(errors, [failed]);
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
  assert.match(native, /linked_token_for\(data, conversation, &root, &manifest\)/);
  assert.match(native, /live\.linked\.is_none\(\) && live\.profile\.as_path\(\) == profile/);
  assert.match(native, /if linked \|\| preview_kind\(&file\) != Some\("html"\)/);
  assert.match(panel, /const editable = !linked &&/);
  assert.match(panel, /projectWorkspaceShare\(conversation, pane\.path, root\)/);
});

test("a received workspace becomes editable through the explicit project copy action", () => {
  assert.match(panel, /IN_APP && root && pane\.path\.startsWith\("@linked\/"\)/);
  assert.match(panel, /else void copyLinked\(root\)/);
  assert.match(panel, /await api\.projectWorkspaceCopyLinked\(conversation, pane\.path, from\)[\s\S]*?if \(!mounted\.current\) return;[\s\S]*?openWorkspacePane\(current, path, "human"\)/);
  assert.match(nativeApp, /project_workspace_copy_linked,/);
  assert.match(native, /full_revision\(&files\) != manifest\.revision/);
  assert.match(native, /crate::store::rename_new\(&staging, &destination\)/);
});

test("opening a project copy selects it without replacing the mirror or the existing local file", () => {
  const transfer = "1234567890abcdef".repeat(2);
  const main = "site/index.html";
  const mirror = `@linked/${transfer}/${main}`;
  const copy = `linked-copy-${transfer}/${main}`;
  const original = openWorkspacePane(emptyWorkspaceLayout(), main, "human");
  const received = openLinkedCopy(original, mirror, "other-computer");
  const opened = openWorkspacePane(received, copy, "human");
  const again = openWorkspacePane(opened, copy, "human");
  assert.equal(again.selected, copy);
  assert.deepEqual(again.panes.map(({ path }) => path), [main, mirror, copy]);
  assert.deepEqual(again.panes[1].owners, ["other-computer"]);
  assert.deepEqual(again.panes[2].owners, ["human"]);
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
  for (const origin of ["http://consilium-workspace.localhost", "consilium-workspace://localhost"]) {
    const draft = workspacePreviewUrl(origin, "token/site/index.html", "12", "nonce");
    assert.equal(draft, `${origin}/token/site/index.html?revision=12&consilium-draft=nonce`);
    assert.equal(new URL("assets/app.js", draft).href, `${origin}/token/site/assets/app.js`);
    assert.equal(new URL("../assets/site.css", draft).href, `${origin}/token/assets/site.css`);
  }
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

test("a project pane exports a copy only to the place chosen in the system dialog", () => {
  const start = panel.indexOf("const exportCopy = async");
  const flow = panel.slice(start, panel.indexOf("<article", start));
  assert.ok(start > 0);
  assert.match(flow, /await saveDialog\([\s\S]*if \(!destination\) return;[\s\S]*api\.projectWorkspaceExport\(conversation, pane\.path, from, destination\)/);
  assert.match(nativeApp, /project_workspace_preview,\s+project_workspace_export,/);
});
