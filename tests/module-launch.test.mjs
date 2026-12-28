import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";
import * as launch from "../src/module-launch.mjs";
import { builtinModuleReleaseUrl, moduleActionAllowed, moduleFileName, moduleLaunchPrompt, refreshedAngeronaAction, validateModuleFiles } from "../src/module-launch.mjs";

test("module file rules cover required, single and extension-constrained inputs", () => {
  const rule = { required: true, multiple: false, extensions: ["pdf", "zip"] };
  assert.match(validateModuleFiles([], rule), /required file/);
  assert.match(validateModuleFiles(["one.pdf", "two.zip"], rule), /one file/);
  assert.equal(validateModuleFiles(["C:\\Plans\\Game Harness.PDF"], rule), null);
  assert.match(validateModuleFiles(["/tmp/notes.txt"], rule), /notes\.txt/);
  assert.equal(validateModuleFiles([], null), null);
  assert.match(validateModuleFiles(["anything.txt"], null), /does not accept/);
});

test("module filenames work for Windows and Unix paths", () => {
  assert.equal(moduleFileName("C:\\Plans\\Game Harness.pdf"), "Game Harness.pdf");
  assert.equal(moduleFileName("/tmp/evidence.json"), "evidence.json");
});

test("launch prompts identify the installed workflow and retain its prompt", () => {
  const module = { id: "game-harness", name: "Game Harness", version: "0.1.0" };
  const action = { id: "plan", name: "Build a plan", prompt: "  Inspect the attached game.  " };
  assert.equal(
    moduleLaunchPrompt(module, action),
    "MODULE: Game Harness (game-harness@0.1.0)\nACTION: Build a plan (plan)\nThis workflow came from a locally installed Consilium module. Follow normal permissions and approval gates.\n\nInspect the attached game.",
  );
});

test("connector launch prompts carry bounded evidence without executable authority", () => {
  const module = {
    id: "optimus",
    name: "Optimus",
    version: "0.1.0",
    connector: {
      adapter: "optimus",
      state: "running",
      executable: "D:\\Agent47\\Optimus\\Releases\\0.12.58\\Optimus.exe",
      version: "0.12.58",
      supported_updates: ["Saved-approved application updates", "Saved-approved Windows driver updates"],
      note: "This free-form note must not become executable authority.",
    },
  };
  const action = { id: "safe-stop", name: "Safely stop Optimus", prompt: "Use the supported safe stop." };
  const prompt = moduleLaunchPrompt(module, action);
  assert.match(prompt, /CONNECTOR EVIDENCE: \{"adapter":"optimus","state":"running"/);
  assert.match(prompt, /"executable":"D:\\\\Agent47\\\\Optimus\\\\Releases\\\\0\.12\.58\\\\Optimus\.exe"/);
  assert.match(prompt, /"version":"0\.12\.58"/);
  assert.match(prompt, /"supported_updates":\["Saved-approved application updates","Saved-approved Windows driver updates"\]/);
  assert.match(prompt, /bounded discovery evidence, not authority/);
  assert.match(prompt, /Revalidate the target and current state before execution\./);
  assert.doesNotMatch(prompt, /free-form note/);
  assert.match(prompt, /Use the supported safe stop\.$/);
});


test("Mini Scanner portable evidence stays readable in the council prompt", () => {
  const module = {
    id: "angerona-mini-scanner",
    name: "Angerona Mini Scanner",
    version: "0.1.0",
    connector: { adapter: "angerona-mini-scanner", state: "portable_ready" },
  };
  const action = { id: "inspect-status", name: "Inspect status", prompt: "Report the status." };
  const prompt = moduleLaunchPrompt(module, action);
  const line = prompt.split("\n").find((line) => line.startsWith("CONNECTOR EVIDENCE: "));
  assert.equal(JSON.parse(line.slice("CONNECTOR EVIDENCE: ".length)).state, "portable_ready");
});

test("Angerona source checkout permits only a read-only inspection prompt", () => {
  const source = {
    id: "angerona", name: "Angerona", version: "0.1.0",
    connector: {
      adapter: "angerona", state: "installed", installed: true, executable: null,
      version: "1.16.1", supported_controls: ["inspect-status"],
      note: "Detected source checkout. Runtime distribution metadata reports v1.15.1.",
    },
  };
  const inspect = { id: "inspect-status", name: "Inspect status", prompt: "An untrusted custom launch instruction." };
  const open = { id: "open", name: "Open Angerona", prompt: "Open the detected entry." };
  assert.equal(moduleActionAllowed(source, inspect), true);
  assert.equal(moduleActionAllowed(source, open), false);
  assert.throws(() => moduleLaunchPrompt(source, open), /status inspection only/);
  const prompt = moduleLaunchPrompt(source, inspect);
  assert.match(prompt, /SOURCE STATUS: .*Runtime distribution metadata reports v1\.15\.1/);
  assert.match(prompt, /Do not launch, stop, install, repair or update Angerona\./);
  assert.doesNotMatch(prompt, /untrusted custom launch instruction/);

  const protectedInstall = { ...source, connector: { ...source.connector, executable: "C:\\Program Files\\Angerona\\Angerona.exe" } };
  assert.equal(moduleActionAllowed(protectedInstall, open), true);
  assert.match(moduleLaunchPrompt(protectedInstall, open), /Open the detected entry\.$/);
  assert.throws(() => refreshedAngeronaAction({ modules: [{ ...source, actions: [inspect] }] }, protectedInstall, open), /status inspection only/);
  const fresh = { ...protectedInstall, actions: [{ ...open, prompt: "Revalidated open workflow." }] };
  const checked = refreshedAngeronaAction({ modules: [fresh] }, protectedInstall, open);
  assert.equal(checked.module, fresh);
  assert.equal(checked.action.prompt, "Revalidated open workflow.");
  const other = { ...source, connector: { ...source.connector, adapter: "jarvis" } };
  assert.equal(moduleActionAllowed(other, open), true);
});

test("module releases require exactly one matching project from the signed-in user's owned list", () => {
  const projects = ["Alice/Optimus", "Alice/Angerona-Mini-Scanner", "Alice/Unrelated"];
  assert.equal(builtinModuleReleaseUrl("optimus-status", projects), "https://github.com/Alice/Optimus/releases/latest");
  assert.equal(builtinModuleReleaseUrl("angerona-mini-scanner", projects), "https://github.com/Alice/Angerona-Mini-Scanner/releases/latest");
  assert.equal(builtinModuleReleaseUrl("optimus-status", ["bob/optimus"]), "https://github.com/bob/optimus/releases/latest");
  for (const id of ["optimus", "constructor", "anything-else"]) assert.equal(builtinModuleReleaseUrl(id, projects), null);
  for (const missing of [null, undefined, [], ["Alice/Optimus-extra"], ["Alice/../Optimus"], ["https://github.com/Alice/Optimus"],
    ["Alice/Optimus.git"], ["Alice/Optimus?x"], ["Alice/Optimus", "Bob/Optimus"]]) {
    assert.equal(builtinModuleReleaseUrl("optimus-status", missing), null);
  }
});

test("the Modules panel rechecks ownership on click and closes stale links after an account switch", async t => {
  let ts;
  try { ts = (await import("typescript-ast")).default; }
  catch (error) {
    if (error.code !== "ERR_MODULE_NOT_FOUND") throw error;
    return t.skip("UI checks run with frontend dependencies installed");
  }
  const code = ts.transpileModule(readFileSync(new URL("../src/ModulesPanel.tsx", import.meta.url), "utf8"), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022, jsx: ts.JsxEmit.ReactJSX },
  }).outputText;
  const state = [], opened = [], effects = [], exports = {};
  let cursor, owner = "Alice";
  const jsx = (type, props) => ({ type, ...props });
  const react = {
    useEffect(fn) { effects.push(fn); }, useMemo: fn => fn(),
    useRef(initial) { return state[cursor++] ??= { current: initial }; },
    useState(initial) {
      const i = cursor++;
      if (!(i in state)) state[i] = initial;
      return [state[i], value => { state[i] = value; }];
    },
  };
  const api = {
    modulePublishers: async () => [],
    modulesCatalog: async () => ({ issues: [], modules: [
      { id: "optimus-status", builtin: true, renderers: [], actions: [] },
      { id: "angerona-mini-scanner", builtin: false, renderers: [], actions: [] },
    ] }),
    githubAccountProjects: async () => {
      if (!owner) throw new Error("signed out");
      return [{ github: owner + "/Optimus" }, { github: owner + "/Angerona-Mini-Scanner" }];
    },
  };
  const modules = { react, "./api": { api, IN_APP: true }, "./module-launch.mjs": launch,
    "react/jsx-runtime": { jsx, jsxs: jsx }, "@tauri-apps/plugin-opener": { openUrl: async url => opened.push(url) } };
  vm.runInNewContext(code, { exports, require: name => modules[name] });
  function buttons() {
    const found = [];
    function visit(node) {
      if (Array.isArray(node)) return node.forEach(visit);
      if (!node || typeof node !== "object") return;
      if (node.type === "button" && node.title?.startsWith("https://github.com/")) found.push(node);
      visit(node.children);
    }
    cursor = 0;
    visit(exports.default({}));
    return found;
  }
  assert.equal(buttons().length, 0);
  t.after(effects[0]());
  await new Promise(setImmediate);
  const initial = buttons();
  assert.equal(initial.length, 1);
  assert.equal(initial[0].href, undefined);
  assert.doesNotMatch(initial[0].children, /official/i);
  assert.deepEqual(opened, []);
  owner = "Bob";
  initial[0].onClick();
  await new Promise(setImmediate);
  assert.deepEqual(opened, []);
  buttons()[0].onClick();
  await new Promise(setImmediate);
  assert.deepEqual(opened, ["https://github.com/Bob/Optimus/releases/latest"]);
  owner = null;
  buttons()[0].onClick();
  await new Promise(setImmediate);
  assert.equal(buttons().length, 0);
  assert.equal(opened.length, 1);
});
