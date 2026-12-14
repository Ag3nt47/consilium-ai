import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { ACTIVITY_COLOR_GROUPS, activityColorGroup, activityLegendText } from "../src/activity-colors.mjs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");

test("every reported activity kind has its own color group", () => {
  const kinds = ["preparing", "planning", "thinking", "reading", "researching", "coding", "running", "tool", "delegating", "reporting", "working"];
  for (const kind of kinds) assert.ok(ACTIVITY_COLOR_GROUPS.some((g) => g.kinds.includes(kind)), kind);
  assert.equal(new Set(ACTIVITY_COLOR_GROUPS.map((g) => g.color)).size, ACTIVITY_COLOR_GROUPS.length, "colors are distinct");
  assert.equal(activityColorGroup("running").id, "running");
  assert.equal(activityColorGroup("coding").id, "editing");
  assert.equal(activityColorGroup("", "Waiting for Gemini").id, "waiting");
  assert.equal(activityColorGroup("something-new").id, "working");
  assert.match(activityLegendText(), /Running commands/);
});

test("Explainability shows each working AI once with separate name and activity colors", () => {
  assert.match(app, /nameColor: participantColor\(id, agents\)/);
  assert.match(app, /className="activity-agent" style=\{\{ color: activity\.nameColor \}\}/);
  assert.match(app, /style=\{\{ "--activity": activity\.group\.color \} as CSSProperties\}/);
  assert.match(app, /"--activity": leadActivityColor/);
  assert.match(css, /\.activity-task \{[^}]*var\(--activity\)/);
  assert.match(css, /\.thinking \.pulse \{ background: var\(--activity/);
  assert.doesNotMatch(app + css, /activity-chip/);
  assert.doesNotMatch(app, /nativeActivity\.join/);
});
