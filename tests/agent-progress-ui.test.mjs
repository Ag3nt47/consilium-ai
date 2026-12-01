import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import vm from "node:vm";
// The secrets gate runs tests/ without npm ci; the front-end job runs this file with dependencies.
let React, renderToStaticMarkup, ts;
try {
  React = (await import("react")).default;
  ({ renderToStaticMarkup } = await import("react-dom/server"));
  ts = (await import("typescript-ast")).default;
} catch {
  test("agent progress UI (needs npm ci)", { skip: "react/typescript not installed" }, () => {});
}
import * as progress from "../src/agent-progress.mjs";
const require = createRequire(import.meta.url);
if (React) {
const source = readFileSync(new URL("../src/AgentProgress.tsx", import.meta.url), "utf8");
const output = ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.CommonJS, jsx: ts.JsxEmit.ReactJSX, target: ts.ScriptTarget.ES2022 } }).outputText;
const exports = {};
vm.runInNewContext(output, { exports, require: (name) => name === "./agent-progress.mjs" ? progress : name === "./api" ? { senderName: (id, agents) => agents.find((a) => a.id === id)?.name || id } : require(name) });
const Component = exports.AgentProgress;
const turn = { conversation: "chat", state: "running", agents: ["gpt", "claude"] };
const doing = (id, plan, extra = {}) => ({ conversation: "chat", agent: id, kind: "running", label: "Running tests", detail: "PRIVATE_LOG", started_at: 1, updated_at: 2, progress: plan, ...extra });
function render(activities = {}, extra = {}) { return renderToStaticMarkup(React.createElement(Component, { conversation: "chat", turn, activities, agents: [{ id: "gpt", name: "GPT" }, { id: "claude", name: "Claude" }], peers: [], ...extra })); }
const text = (html) => { let prev; do { prev = html; html = html.replace(/<[^>]*>/g, ""); } while (html !== prev); return html; };
test("actual component renders only AI/task/concrete percentage rows", () => {
  const html = render({ gpt: doing("gpt", { completed: 2, total: 5, current_task: "Check deployment" }), claude: doing("claude", { completed: 1, total: 2, current_task: "Review changes" }) });
  assert.equal(text(html), "GPTCheck deployment40%ClaudeReview changes50%");
  assert.equal((html.match(/class="agent-progress-item"/g) || []).length, 2);
  assert.doesNotMatch(html, /<header|<progress|<meter|PRIVATE_LOG|Working|completed steps|Computer/);
});
test("no plan, no activity and unavailable percentages hide the entire actual box", () => {
  for (const activities of [{}, { gpt: doing("gpt", undefined) }, { gpt: doing("gpt", { completed: 1, total: 0 }) }, { gpt: doing("gpt", { completed: "1", total: 2 }) }]) assert.equal(render(activities), "");
});
test("unknown workers do not add placeholders next to one concrete worker", () => {
  const html = render({ gpt: doing("gpt", undefined), claude: doing("claude", { completed: 1, total: 4, current_task: "Verify fix" }) });
  assert.equal(text(html), "ClaudeVerify fix25%");
  assert.doesNotMatch(html, /Waiting|GPT|indeterminate/);
});
test("zero and fully complete measured plans are concrete percentages", () => {
  assert.equal(text(render({ gpt: doing("gpt", { completed: 0, total: 3, current_task: "Inspect" }) })), "GPTInspect0%");
  assert.equal(text(render({ gpt: doing("gpt", { completed: 3, total: 3, current_task: "Verify result" }) })), "GPTVerify result100%");
});
test("idle and other conversations cannot render stale local rows", () => {
  const activities = { gpt: doing("gpt", { completed: 1, total: 2, current_task: "Old task" }) };
  assert.equal(render(activities, { turn: { ...turn, state: "idle" } }), "");
  assert.equal(render(activities, { conversation: "other" }), "");
  assert.equal(render({ gpt: doing("gpt", { completed: 1, total: 2 }, { kind: "failed" }) }), "");
});
test("peer progress renders the same three values without a computer name or logs", () => {
  const peers = [{ node_id: "private-node", name: "PRIVATE_COMPUTER", connected: true, work_activities: [doing("gpt", { completed: 1, total: 2, current_task: "Run acceptance" })] }];
  const html = render({}, { turn: null, peers });
  assert.equal(text(html), "GPTRun acceptance50%");
  assert.doesNotMatch(html, /PRIVATE_COMPUTER|private-node|PRIVATE_LOG/);
  assert.equal(render({}, { turn: null, peers: [{ ...peers[0], connected: false }] }), "");
});
test("task labels are text and cannot inject markup", () => {
  const html = render({ gpt: doing("gpt", { completed: 1, total: 2, current_task: '<img src=x onerror="alert(1)">' }) });
  assert.match(html, /&lt;img/);
  assert.doesNotMatch(html, /<img/);
});
}
