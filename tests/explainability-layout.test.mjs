import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");

function rule(selector) {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const match = css.match(new RegExp(`${escaped}\\s*\\{([^}]*)\\}`));
  assert.ok(match, `missing ${selector} rule`);
  return match[1];
}

test("the live explainability panel grows to fit all activity text", () => {
  const slot = rule(".thinking-slot");
  const text = rule(".thinking-text");

  assert.match(slot, /min-block-size:\s*56px/);
  assert.doesNotMatch(slot, /(^|[;\s])block-size:\s*56px/);
  assert.doesNotMatch(text, /overflow:\s*(?:auto|scroll)/);
  assert.match(text, /white-space:\s*normal/);
});
