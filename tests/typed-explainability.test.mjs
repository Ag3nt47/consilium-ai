import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const feed = readFileSync(new URL("../src/ActivityFeed.tsx", import.meta.url), "utf8");
const typed = readFileSync(new URL("../src/typed.tsx", import.meta.url), "utf8");

test("every theme types the status in each Explainability row at Netrunner's pace", () => {
  assert.match(feed, /<TypedText text=\{row\.text\} enabled \/>/);
  assert.match(feed, /<TypedText text="Working" enabled \/>/);
  assert.doesNotMatch(feed + typed, /TYPED_THEMES/, "typing is no longer limited to some themes");
  assert.match(typed, /\}, 35\);/, "the Netrunner frame rate is unchanged");
  assert.match(typed, /prefers-reduced-motion: reduce/, "reduced motion still turns typing off");
});

test("the live row exposes the full current status to assistive technology rather than the animated prefix", () => {
  assert.match(feed, /role="region" aria-label="AI activity"/);
  assert.match(feed, /className="activity-lines" role="log"/);
  assert.match(feed, /<span className="visually-hidden">\{row\.name\} · \{row\.text\}/);
  assert.match(feed, /className="activity-task" aria-hidden="true"><TypedText/);
});
