import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const source = readFileSync(new URL("../src/ConversationList.tsx", import.meta.url), "utf8");
const styles = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");

test("ConversationList renders a Chat Selection trigger button that expands on click or hover", () => {
  assert.match(source, /Chat Selection/);
  assert.match(source, /className=\{`btn wide chat-select-btn\$\{isOpen \? " open" : ""\}`\}/);
  assert.match(source, /aria-haspopup="menu"/);
  assert.match(source, /onMouseEnter=\{enter\}/);
  assert.match(source, /onMouseLeave=\{leave\}/);
  assert.match(source, /onClick=\{\(\) => \{/);
});

test("Chat Selection opens a portal scrollable menu with existing sync badges and selection", () => {
  assert.match(source, /createPortal\(/);
  assert.match(source, /className=\{`folder-panel chat-select-panel side-\$\{pos\.side\}`\}/);
  assert.match(source, /className="conversations folder-list chat-select-list"/);
  assert.match(source, /conversationSyncBadge\(sync\.statuses\[conversation\.id\], sync\.verified\)/);
  assert.match(source, /onSelect\(conversation\.id\);/);
});

test("Chat Selection styles keep the list scrollable and bridged for pointer travel", () => {
  assert.match(styles, /\.chat-select-list\.conversations\s*\{[^}]*overflow-y:\s*auto/);
  assert.match(styles, /\.chat-select-panel\.side-right::before\s*\{/);
  assert.match(styles, /\.chat-select-panel\.side-below::before\s*\{/);
});
