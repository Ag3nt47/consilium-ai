import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const typed = readFileSync(new URL("../src/typed.tsx", import.meta.url), "utf8");

test("every theme types the status in each Explainability row at Netrunner's pace", () => {
  assert.match(app, /const description = activity\.detail \? `\$\{activity\.label\} · \$\{activity\.detail\}` : activity\.label;/);
  assert.match(app, /<TypedText text=\{description\} enabled \/>/);
  assert.match(app, /<TypedText text="Working" enabled \/>/);
  assert.match(app, /className="activity-round">round \{turn\.round\} of \{turn\.rounds\}/);
  assert.doesNotMatch(app + typed, /TYPED_THEMES/, "typing is no longer limited to some themes");
  assert.match(typed, /\}, 35\);/, "the Netrunner frame rate is unchanged");
  assert.match(typed, /prefers-reduced-motion: reduce/, "reduced motion still turns typing off");
});

test("the live row exposes the full current status to assistive technology rather than the animated prefix", () => {
  assert.match(app, /role="region" aria-label="AI activity"/);
  assert.match(app, /role="status"\s*>\s*<span className="visually-hidden">\{activity\.name\} · \{description\}/);
  assert.match(app, /className="activity-task" aria-hidden="true">\s*<TypedText/);
});
