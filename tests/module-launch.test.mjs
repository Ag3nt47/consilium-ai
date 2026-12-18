import assert from "node:assert/strict";
import test from "node:test";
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

test("only the built-in Optimus status card has a first-party releases link", () => {
  assert.equal(builtinModuleReleaseUrl("optimus-status"), "https://github.com/Ag3nt47/Optimus/releases/latest");
  assert.equal(builtinModuleReleaseUrl("optimus"), null);
  assert.equal(builtinModuleReleaseUrl("constructor"), null);
});
