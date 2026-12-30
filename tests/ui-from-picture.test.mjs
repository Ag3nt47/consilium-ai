import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { buildRequest, fixRequest, lockedPage, moved, screens } from "../src/features/ui-from-picture/screen.mjs";

const picture = { name: "a.png", path: "/a.png", kind: "image", size: 1 };
const said = (id, sender, text, attachments) => ({ id, kind: "message", sender, text, attachments });

test("a page is shown behind a lock that nothing in it can come before", () => {
  const page = lockedPage("<!DOCTYPE html>\n<html><head><script>steal()</script></head><body>x</body></html>");
  assert.ok(page.indexOf("Content-Security-Policy") < page.indexOf("<script>"));
  assert.match(page, /script-src 'none'; connect-src 'none'/);
  assert.equal(page.match(/<!doctype/gi).length, 1);
});

test("the request names the size the page has to have, and the marks are counted in it", () => {
  const size = { width: 2560, height: 1600, scale: 2 };
  assert.match(buildRequest({ ...size, notes: " dark " }), /2560 by 1600 pixels, taken at 2 times the size, so the page has to look right at 1280 by 800 CSS pixels[\s\S]*If you cannot open the picture, say so[\s\S]*Also: dark$/);
  assert.match(fixRequest([{ x: 0.5, y: 0.25, text: "too  wide\nhere" }, { x: 0, y: 0, text: " " }], size), /1\. At 640, 200: too wide here\n\nLook/);
  assert.equal(fixRequest([{ x: 0, y: 0, text: "" }], size), "");
});

test("each picture has the whole pages an AI wrote after it, and nothing the person wrote", () => {
  const html = "```html\n<html><body>one</body></html>\n```";
  const found = screens([
    said("0", "claude", html), said("1", "human", html, [picture, { ...picture, kind: "text", path: "/t" }]), said("2", "claude", `Here:\n${html}\n${"````html\n<main>\n```\n</main>\n````"}\n\`\`\`html\n<b>part</b>\n\`\`\``),
    said("3", "human", "next", [{ ...picture, path: "/b.png" }]), { ...said("4", "claude", html), kind: "system" }, said("5", "grok", html),
  ]);
  assert.deepEqual(found.map((one) => [one.picture.path, one.pages.map((page) => page.who)]), [["/b.png", ["grok"]], ["/a.png", ["claude", "claude"]]]);
  assert.equal(found[1].pages[1].html, "<main>\n```\n</main>");
});

test("a mark can be placed with the arrow keys, and the page behind it leads nowhere", () => {
  assert.deepEqual(moved({ x: 0.5, y: 0.5 }, "ArrowLeft", false), { x: 0.49, y: 0.5 });
  assert.deepEqual(moved({ x: 0.5, y: 0.95 }, "ArrowDown", true), { x: 0.5, y: 1 });
  assert.equal(moved({ x: 0.5, y: 0.5 }, "Enter", false), null);
  const css = readFileSync(new URL("../src/features/ui-from-picture/ui-from-picture.css", import.meta.url), "utf8");
  assert.match(css, /\.screen-fit iframe \{[^}]*pointer-events: none/);
});
