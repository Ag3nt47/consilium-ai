import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const tasks = readFileSync(new URL("../src/tasks.tsx", import.meta.url), "utf8");
const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");

test("each task row expands into nested task actions", () => {
  assert.match(tasks, /<details className="task-tree-item">/);
  assert.match(tasks, /className="task-tree-children" role="group"/);
  assert.match(tasks, /<details className="task-tree-branch">[\s\S]*Assign/);
  assert.match(tasks, /<details className="task-tree-branch">[\s\S]*Priority/);
  assert.match(tasks, /<details className="task-tree-branch">[\s\S]*Effort/);
  assert.doesNotMatch(tasks, /className="task-assign"/);
});

test("each council card has one accessible folder control that opens its three actions", () => {
  assert.match(app, /function CouncilControlTree/);
  assert.match(app, /aria-label={`Open actions for \$\{agent\.name\}`}/);
  assert.match(app, /className="council-control-panel folder-panel"/);
  assert.match(app, /className="council-control-action power"/);
  assert.match(app, /className="council-control-action model-picker-btn"/);
  assert.match(app, /className="council-control-action access-picker-btn"/);
});

test("expanded task and council controls use connected tree styling", () => {
  assert.match(css, /\.task-tree-children::before/);
  assert.match(css, /\.task-tree-branch-children::before/);
  assert.match(css, /\.folder-panel\.council-control-panel/);
  assert.match(css, /\.council-control-list \{ display: grid/);
});
