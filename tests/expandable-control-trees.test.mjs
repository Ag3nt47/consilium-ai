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

test("the member name and card hover open the same settings and keep the three controls", () => {
  assert.match(app, /function CouncilControlTree/);
  assert.match(app, /className="council-name-trigger"\s+aria-label=/);
  assert.match(app, /addEventListener\("pointerenter", enter\)/);
  assert.match(app, /setTimeout\(close, FOLDER_HOVER_CLOSE_MS\)/);
  assert.match(app, /if \(event\.pointerType === "touch"\) return/);
  assert.match(app, /key !== "Escape" \|\| pickerOpen/);
  assert.doesNotMatch(app, /council-control-trigger|council-control-folder/);
  assert.match(app, /className="council-control-panel folder-panel"/);
  assert.match(app, /className="council-control-action power"/);
  assert.match(app, /className="council-control-action model-picker-btn"/);
  assert.match(app, /className="council-control-action access-picker-btn"/);
});

test("expanded task and council controls use connected tree styling", () => {
  assert.match(css, /\.task-tree-children::before/);
  assert.match(css, /\.task-tree-branch-children::before/);
  assert.match(css, /\.folder-panel\.council-control-panel/);
  assert.match(css, /\.council-control-popover::before \{[^}]*animation: chooser-link-side/);
  assert.match(css, /animation: council-panel-open/);
  assert.match(css, /prefers-reduced-motion: reduce\) \{\s*\.folder-panel\.council-control-panel, \.council-control-popover::before \{ animation: none/);
  assert.match(css, /\.council-control-list \{ display: grid/);
});
