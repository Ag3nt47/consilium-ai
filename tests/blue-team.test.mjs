import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { blueModels } from "../src/blue-models.mjs";
import * as blueTeam from "../src/blue-team.mjs";
import { addBlueSpecialist, bluePilots, bluePrompt, blueReady, blueSetupTag, blueSpecialist, canAddBlue } from "../src/blue-team.mjs";

const model = blueModels[0].id;
const pilot = {
  id: "specialist", name: "Specialist", member: true, local_model: true, local_power: "on",
  path: "http://127.0.0.1:11434/v1", ollama_tag: model, available: true, signed_in: true,
};
const installed = { model, agent: null, in_council: false, size_mb: 2400, fit: "comfortable" };

test("only supported defensive Ollama tags qualify, regardless of an agent's display name", () => {
  assert.ok(blueModels.length);
  for (const card of blueModels) assert.equal(blueSpecialist(card.id)?.id, card.id);
  assert.equal(blueSpecialist("private-specialist"), undefined);
  const rejected = [
    { ollama_tag: "qwen2.5-coder:7b", name: blueModels[0].name }, { ollama_tag: undefined },
    { local_model: false }, { member: false }, { red_team: "other" }, { local_power: null },
    { ollama_tag: model + ":cloud" }, { path: null }, { path: "http://localhost.example.org:11434/v1" },
    { path: "http://192.168.0.2:11434/v1" }, { path: "https://127.0.0.1:1234/v1" },
  ].map((patch) => ({ ...pilot, ...patch }));
  assert.deepEqual(bluePilots([...rejected, pilot]), [pilot]);
  assert.ok(rejected.every((agent) => !blueReady(agent)));
});

test("the setup tag identifies the exact specialist and archived tags cannot run or be added", async () => {
  const tag = "hf.co/joker4747/blueteam-gguf:Q4_K_M";
  const specialist = blueSpecialist(tag);
  assert.equal(specialist.id, "blueteam-gguf");
  assert.equal(blueSetupTag(specialist), tag);
  const agent = { ...pilot, ollama_tag: tag };
  assert.deepEqual(bluePilots([agent]), [agent]);
  assert.deepEqual(bluePilots([agent], [{ model: tag.toLowerCase() }]), []);
  const archives = [{ model: "registry.ollama.ai/library/" + model + ":latest" }];
  assert.deepEqual(bluePilots([pilot], archives), []);
  assert.equal(canAddBlue(installed, archives), false);
  await assert.rejects(addBlueSpecialist({
    scoutLocalModels: async () => ({ candidates: [installed] }), archivedModels: async () => archives,
  }, installed), /changed/);
});

test("powered-off specialists retain power controls but cannot run until ready", () => {
  const off = { ...pilot, local_power: "off", path: "http://localhost:11434/v1" };
  const starting = { ...pilot, local_power: "starting", path: "http://[::1]:11434/v1" };
  assert.deepEqual(bluePilots([off, starting]), [off, starting]);
  assert.ok(blueReady(pilot));
  for (const patch of [off, starting, { available: false }, { signed_in: false },
    { benched_until: Date.now() + 60000 }, { usage: { overall: { remaining_percent: 0 } } }]) {
    assert.equal(blueReady({ ...pilot, ...patch }), false);
  }
});

test("a scan alone cannot add a model or choose the general fallback", async () => {
  const calls = [];
  const client = {
    scoutLocalModels: async () => ({ candidates: [installed] }),
    archivedModels: async () => [],
    addCustomAi: async (...args) => { calls.push(args); return "specialist"; },
    setMember: async (...args) => calls.push(args),
  };
  for (const patch of [{ model: "generic" }, { fit: "too_big" }, { fit: "not_for_chat" },
    { size_mb: 0 }, { in_council: true }]) {
    assert.equal(canAddBlue({ ...installed, ...patch }), false);
    await assert.rejects(addBlueSpecialist(client, { ...installed, ...patch }));
  }
  assert.deepEqual(calls, []);
  await addBlueSpecialist(client, installed);
  assert.equal(calls.length, 2);
  assert.deepEqual(calls[0].slice(1), ["http://127.0.0.1:11434/v1", model, true, ""]);
  assert.deepEqual(calls[1], ["specialist", true]);
});

test("adding an existing specialist rechecks installation and local placement before membership", async () => {
  const candidate = { ...installed, agent: pilot.id, fit: "tight" };
  let live = { ...pilot, member: false, path: "http://other.local:11434/v1" };
  let found = [];
  const joined = [];
  const client = {
    scoutLocalModels: async () => ({ candidates: found }),
    archivedModels: async () => [],
    agents: async () => [live],
    setMember: async (...args) => joined.push(args),
  };
  await assert.rejects(addBlueSpecialist(client, candidate), /changed/);
  found = [candidate];
  await assert.rejects(addBlueSpecialist(client, candidate), /on this computer/);
  live = { ...pilot, member: false, local_power: "off" };
  assert.deepEqual(joined, []);
  await addBlueSpecialist(client, candidate);
  assert.deepEqual(joined, [[pilot.id, true]]);
});

test("the defensive review asks for evidence and advice without execution", () => {
  const prompt = bluePrompt("  failed logins  ");
  assert.match(prompt, /Focus the review on failed logins\n/);
  assert.match(prompt, /Do not run commands/);
  assert.match(prompt, /Redact secrets/);
  assert.equal(bluePrompt("  "), bluePrompt(""));
});

test("the panel sends exactly one explicit review and never reuses a draft in another chat", async (t) => {
  let ts;
  try { ts = (await import("typescript-ast")).default; }
  catch (error) {
    if (error.code !== "ERR_MODULE_NOT_FOUND") throw error;
    return t.skip("UI checks run with frontend dependencies installed");
  }
  const code = ts.transpileModule(readFileSync(new URL("../src/BlueTeamContents.tsx", import.meta.url), "utf8"), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022, jsx: ts.JsxEmit.ReactJSX },
  }).outputText;
  const slots = [], sent = [], saved = new Map(), exports = {};
  let cursor;
  const jsx = (type, props) => ({ type, ...props });
  const react = {
    useId: () => "test",
    useRef(initial) { return slots[cursor++] ??= { current: initial }; },
    useState(initial) {
      const index = cursor++;
      if (!(index in slots)) slots[index] = typeof initial === "function" ? initial() : initial;
      return [slots[index], (next) => { slots[index] = typeof next === "function" ? next(slots[index]) : next; }];
    },
  };
  const imports = {
    react, "react/jsx-runtime": { jsx, jsxs: jsx }, "./blue-models.mjs": { blueModels }, "./blue-team.mjs": blueTeam,
    "./api": { api: {} }, "./localpower": { LocalPowerButton: "power" }, "@tauri-apps/plugin-opener": {}, "./blue-team.css": {},
  };
  vm.runInNewContext(code, { exports, require: (name) => imports[name],
    localStorage: { getItem: (key) => saved.get(key), setItem: (key, value) => saved.set(key, value) } });
  const props = {
    agents: [pilot, { ...pilot, id: "other" }], conversation: "a", busy: false,
    onError: assert.fail, onRun: async (...args) => sent.push(args),
  };
  function render(changes = {}) {
    cursor = 0;
    const tree = exports.BlueTeamContents({ ...props, ...changes });
    const nodes = [];
    function visit(node) {
      if (Array.isArray(node)) return node.forEach(visit);
      if (!node || typeof node !== "object") return;
      nodes.push(node);
      visit(node.children);
    }
    visit(tree);
    return { radios: nodes.filter((n) => n.type === "radio"), field: nodes.find((n) => n.type === "textarea"),
      run: nodes.find((n) => n.className === "btn primary") };
  }
  assert.equal(render().run.disabled, true);
  render().radios[1].onChange();
  render().field.onChange({ target: { value: "login alerts" } });
  assert.equal(render({ conversation: "b" }).field.value, "");
  assert.equal(render({ agents: [pilot] }).run.disabled, true);
  assert.equal(render({ conversation: null }).run.disabled, true);
  assert.equal(render({ busy: true }).run.disabled, true);
  assert.deepEqual(sent, []);
  const { run } = render();
  assert.equal(run.disabled, false);
  run.onClick();
  run.onClick();
  await new Promise(setImmediate);
  assert.deepEqual(sent, [["other", bluePrompt("login alerts")]]);
  assert.equal(render().field.value, "");
  slots.length = 0;
  assert.equal(render().radios[1].checked, true);
  assert.equal(render({ agents: [{ ...pilot, id: "other", ollama_tag: blueModels[1].id }] }).run.disabled, true);
});
