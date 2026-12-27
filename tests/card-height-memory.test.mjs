import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { heightToRemember, rememberCardHeights } from "../src/card-height-memory.mjs";

function fakeCard() {
  const attributes = {};
  const style = {};
  return {
    attributes,
    style: { values: style, setProperty: (name, value) => { style[name] = value; } },
    setAttribute: (name, value) => { attributes[name] = value; },
  };
}

function fakeBrowser() {
  const browser = { observed: [], sizeCallback: null, listCallback: null, disconnected: 0 };
  browser.ResizeObserver = class {
    constructor(callback) { browser.sizeCallback = callback; }
    observe(card) { browser.observed.push(card); }
    disconnect() { browser.disconnected += 1; }
  };
  browser.MutationObserver = class {
    constructor(callback) { browser.listCallback = callback; }
    observe(target, options) { browser.listOptions = options; }
    disconnect() { browser.disconnected += 1; }
  };
  return browser;
}

test("a drawn height is kept to the hundredth of a pixel, and nothing is kept for a card with no height", () => {
  assert.equal(heightToRemember(138), "138px");
  assert.equal(heightToRemember(93.756), "93.76px");
  assert.equal(heightToRemember(0), null);
  assert.equal(heightToRemember(-4), null);
  assert.equal(heightToRemember(undefined), null);
  assert.equal(heightToRemember(Number.NaN), null);
});

test("every card's latest drawn height is written on the card", () => {
  const browser = fakeBrowser();
  const cards = [fakeCard(), fakeCard()];
  rememberCardHeights({ querySelectorAll: () => cards }, browser);
  assert.deepEqual(browser.observed, cards);

  browser.sizeCallback([{ target: cards[0], contentBoxSize: [{ blockSize: 26 }] }]);
  browser.sizeCallback([{ target: cards[0], contentBoxSize: [{ blockSize: 212.4 }] }]);
  assert.equal(cards[0].style.values["contain-intrinsic-block-size"], "212.4px");
  assert.equal(cards[0].attributes["data-height-known"], "true");
  assert.deepEqual(cards[1].attributes, {}, "a card that has not been measured is not marked");
});

test("a card with no height yet is left unmarked so it keeps being drawn", () => {
  const browser = fakeBrowser();
  const card = fakeCard();
  rememberCardHeights({ querySelectorAll: () => [card] }, browser);
  browser.sizeCallback([{ target: card, contentBoxSize: [{ blockSize: 0 }] }]);
  assert.deepEqual(card.attributes, {});
  assert.deepEqual(card.style.values, {});
});

test("cards added later are watched once each, and stopping releases both observers", () => {
  const browser = fakeBrowser();
  const cards = [fakeCard()];
  const stop = rememberCardHeights({ querySelectorAll: () => cards }, browser);
  assert.deepEqual(browser.listOptions, { childList: true });
  cards.push(fakeCard());
  browser.listCallback();
  browser.listCallback();
  assert.equal(browser.observed.length, 2);
  stop();
  assert.equal(browser.disconnected, 2);
});

test("an engine without the observers records nothing and does not throw", () => {
  const stop = rememberCardHeights({ querySelectorAll: () => { throw new Error("not reached"); } }, {});
  assert.doesNotThrow(stop);
});

test("only cards with a recorded height may be skipped, and never the one arriving or in use", () => {
  const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8").replace(/\r\n/g, "\n");
  const rule = css.match(/@supports \(content-visibility: auto\) and \(overflow-clip-margin: 1px\) \{\n([\s\S]*?)\n\}\n/);
  assert.ok(rule, "the skip rule is gated on both properties");
  assert.match(rule[1], /\.messages > \[data-reveal="message"\]\[data-height-known="true"\]:not\(\[data-reveal-active="true"\], \[data-reveal-waiting="true"\], :hover, :focus-within\) \{/);
  assert.match(rule[1], /content-visibility: auto;/);
  assert.match(rule[1], /overflow-clip-margin: \d+px;/);
  assert.match(rule[1], /flex-shrink: 0;/, "a skipped card in the flex column would otherwise be squashed to its padding");
  assert.equal((css.match(/content-visibility: auto;/g) ?? []).length, 1, "no other rule skips drawing");
});

test("the chat list records its cards' heights", () => {
  const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
  assert.match(app, /import \{ rememberCardHeights \} from "\.\/card-height-memory\.mjs";/);
  assert.match(app, /rememberCardHeights\(list\)/);
  // Strict mode runs the cleanup and then the effects again; a cleanup that stopped recording but
  // kept the list would leave the restarted effect believing it was still recording.
  assert.match(app, /cardHeights\.current\?\.stop\(\);\s+cardHeights\.current = null;/);
});
