import assert from "node:assert/strict";
import test from "node:test";
import {
  FEATURE_DESCRIPTION_MAX,
  FEATURE_NAME_MAX,
  buildFeatureRequest,
  wrappedFocusIndex,
} from "../src/feature-request.mjs";

test("builds a bounded council request with the normal workflow guardrails", () => {
  const prompt = buildFeatureRequest(`  Quick\nbutton  `, `  Show a compact action.\r\nKeep it accessible.  `);
  assert.match(prompt, /^Add Button\/Feature request from the human:/);
  assert.match(prompt, /Name: Quick button/);
  assert.match(prompt, /> Show a compact action\.\n> Keep it accessible\./);
  assert.match(prompt, /shared task board/);
  assert.match(prompt, /does not bypass/);
});

test("requires both fields and removes null bytes", () => {
  assert.throws(() => buildFeatureRequest("", "description"), /both a name and description/i);
  assert.throws(() => buildFeatureRequest("name", "  "), /both a name and description/i);
  assert.doesNotMatch(buildFeatureRequest("na\0me", "de\0scription"), /\0/);
});

test("caps dialog fields even when called outside the UI", () => {
  const prompt = buildFeatureRequest("n".repeat(FEATURE_NAME_MAX + 20), "d".repeat(FEATURE_DESCRIPTION_MAX + 20));
  assert.match(prompt, new RegExp(`Name: n{${FEATURE_NAME_MAX}}\\n`));
  assert.doesNotMatch(prompt, new RegExp(`n{${FEATURE_NAME_MAX + 1}}`));
  assert.match(prompt, new RegExp(`> d{${FEATURE_DESCRIPTION_MAX}}\\n\\nPlease inspect`));
});

test("wraps keyboard focus inside the feature-request dialog", () => {
  assert.equal(wrappedFocusIndex(0, 4), 1);
  assert.equal(wrappedFocusIndex(3, 4), 0);
  assert.equal(wrappedFocusIndex(0, 4, true), 3);
  assert.equal(wrappedFocusIndex(-1, 4), 0);
  assert.equal(wrappedFocusIndex(-1, 4, true), 3);
  assert.equal(wrappedFocusIndex(0, 0), -1);
});
