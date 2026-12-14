import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const typed = readFileSync(new URL("../src/typed.tsx", import.meta.url), "utf8");

test("every theme types each Explainability activity and detail at the existing pace", () => {
  assert.match(app, /<span className="activity-task">\s*<TypedText text=\{activity\.detail \? `\$\{activity\.label\} · \$\{activity\.detail\}` : activity\.label\} enabled \/>/);
  assert.doesNotMatch(app + typed, /TYPED_THEMES/, "typing is no longer limited to some themes");
  assert.match(typed, /\}, 35\);/, "the Netrunner frame rate is unchanged");
  assert.match(typed, /prefers-reduced-motion: reduce/, "reduced motion still turns typing off");
});
