// Drives the Control Room, Ctrl/Cmd+K and Settings in a real browser, with the keyboard, in all
// three themes. It uses the browser demo, so no engine, app data or account is touched.
//   node scripts/check-control-room-ui.mjs            (needs the playwright package and Chromium)
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-room-"));
const server = await createServer({ cacheDir, logLevel: "error", server: { host: "127.0.0.1", port: 0, strictPort: false, hmr: false } });
await server.listen();
const base = `http://127.0.0.1:${server.httpServer.address().port}/`;
const browser = await chromium.launch();

const SWITCHES = [
  { id: "turn_facts", title: "Keep facts about each turn", note: "A line for each answer.", pane: "council", needs: "", widens_ai: false },
  { id: "sealed_run", title: "Run code in a sealed folder", note: "Small programs run without asking.", pane: "access", needs: "A container program", widens_ai: true },
];
const errors = [];
async function open(theme, query, size = { width: 1440, height: 900 }) {
  const page = await browser.newPage({ viewport: size, reducedMotion: "reduce" });
  page.on("pageerror", (error) => errors.push(`${theme}: ${error.message}`));
  await page.addInitScript((list) => { window.__consiliumCapabilities = list; }, SWITCHES);
  await page.goto(`${base}?theme=${theme}&scene=cards&step=99${query}`);
  await page.locator(".sidebar .room-open").waitFor({ state: "attached" });
  return page;
}
const at = (page) => page.evaluate(() => {
  const now = document.activeElement;
  return now?.dataset.tile ?? now?.getAttribute("aria-label") ?? now?.textContent?.trim() ?? "";
});
const room = (page) => page.locator(".control-room");
const chosen = (page) => page.locator(".room-chosen h3");
const until = (page, wanted) => page.waitForFunction((tile) => document.activeElement?.dataset.tile === tile, wanted);

/** Words that are too faint on what is really behind them, by the browser's own computed colours. */
const faint = (page, root) => page.locator(root).evaluate((top) => {
  const canvas = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  const rgba = (colour) => { canvas.clearRect(0, 0, 1, 1); canvas.fillStyle = colour; canvas.fillRect(0, 0, 1, 1); const [r, g, b, a] = canvas.getImageData(0, 0, 1, 1).data; return [r, g, b, a / 255]; };
  const over = (front, back) => [0, 1, 2].map((i) => front[i] * front[3] + back[i] * (1 - front[3])).concat(1);
  const light = (c) => { const [r, g, b] = c.map((v) => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
  const out = [];
  for (const element of top.querySelectorAll("*")) {
    if (![...element.childNodes].some((node) => node.nodeType === 3 && node.textContent.trim()) || !element.getClientRects().length) continue;
    if (element.closest(".visually-hidden, :disabled, .btn.primary")) continue;
    const behind = [];
    for (let up = element; up; up = up.parentElement) behind.unshift(rgba(getComputedStyle(up).backgroundColor));
    const back = behind.reduce((under, colour) => over(colour, under), [10, 10, 14, 1]);
    const front = over(rgba(getComputedStyle(element).color), back);
    const [low, high] = [light(front), light(back)].sort((a, b) => a - b), ratio = (high + 0.05) / (low + 0.05);
    if (ratio < 4.5) out.push(`${element.className || element.tagName}: “${element.textContent.trim().slice(0, 30)}” ${ratio.toFixed(2)}`);
  }
  return out;
});

try {
  for (const theme of ["netrunner", "glass", "retro84"]) {
    const page = await open(theme, "");
    // In from the sidebar, out with Escape, and the focus is back on the button.
    await page.locator(".room-open").focus();
    await page.keyboard.press("Enter");
    await room(page).waitFor();
    assert.equal(await at(page), "Find a capability");
    assert.equal(await page.locator(".sidebar").evaluate((node) => getComputedStyle(node).visibility), "hidden", "nothing behind it can be reached");
    assert.deepEqual(await faint(page, ".control-room"), [], `${theme}: every word of the Control Room can be read`);
    await page.keyboard.press("Escape");
    await room(page).waitFor({ state: "detached" });
    assert.match(await at(page), /^Control Room/);

    // In from Ctrl/Cmd+K, whose list has the features' commands too.
    await page.keyboard.press("Control+k");
    await page.keyboard.type("facts about each");
    assert.match(await page.locator(".palette-item").first().textContent(), /Facts about each turn/);
    await page.locator(".palette-backdrop input").fill("control room");
    await page.keyboard.press("Enter");
    await room(page).waitFor();

    // The arrows move over the board, a letter goes on with the search, Escape first clears it.
    await page.keyboard.press("ArrowDown");
    const first = await at(page);
    await page.keyboard.press("ArrowRight");
    assert.notEqual(await at(page), first);
    await page.keyboard.press("ArrowLeft");
    assert.equal(await at(page), first);
    await page.keyboard.press("End");
    assert.equal(await at(page), "manage-ais");
    await page.keyboard.press("Home");
    assert.equal(await at(page), "waiting");
    await page.keyboard.type("facts");
    assert.equal(await page.locator(".room-search").inputValue(), "facts");
    assert.equal(await chosen(page).textContent(), "Facts about each turn");

    // Space turns a switch, and the tile, its lamp and the count all say so.
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Space");
    await page.locator('.room-cell[data-kind="on"] [data-tile="turn-facts"]').waitFor();
    // Enter opens its panel above the room; closing that leads back to the same tile.
    await page.keyboard.press("Enter");
    const panel = page.getByRole("dialog", { name: "Facts about each turn" });
    await panel.waitFor();
    await panel.locator("tbody tr").first().waitFor();
    assert.equal(await panel.getByRole("switch").isChecked(), true, "the panel shows the same switch");
    assert.deepEqual(await faint(page, ".kit-dialog"), [], `${theme}: every word of a panel can be read`);
    await page.keyboard.press("Tab");
    assert.equal(await panel.evaluate((node) => node.contains(document.activeElement)), true);
    await page.keyboard.press("Escape");
    await panel.waitFor({ state: "detached" });
    await until(page, "turn-facts");
    await page.keyboard.press("Space");
    await page.locator('.room-cell[data-kind="off"] [data-tile="turn-facts"]').waitFor();

    // A switch that lets the AIs do more asks first, and its safe answer has the focus.
    await page.keyboard.press("Escape");
    await page.keyboard.type("sealed");
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Space");
    await page.locator(".room-chosen .kit-approval").waitFor();
    await page.waitForFunction(() => document.activeElement?.textContent === "Keep it off");
    assert.equal(await page.locator('.room-cell[data-kind="off"] [data-tile="sealed_run"]').count(), 1, "it is still off while it asks");
    await page.keyboard.press("Escape");
    assert.equal(await page.locator(".room-chosen .kit-approval").count(), 0);
    assert.equal(await at(page), "sealed_run");
    await page.keyboard.press("Space");
    await page.locator(".room-chosen .kit-approval").getByRole("button", { name: "Turn on" }).click();
    await page.locator('.room-cell[data-kind="on"] [data-tile="sealed_run"]').waitFor();

    // The lamps cut the board down to one state.
    await page.keyboard.press("Escape");
    await page.locator('.room-lamps [data-filter="off"]').click();
    assert.equal(await page.locator(".room-cell").count(), await page.locator('.room-cell[data-kind="off"]').count());
    await page.locator('.room-lamps [data-filter="off"]').click();
    await page.locator(".room-search").fill("no such thing at all");
    await page.getByRole("button", { name: "Show everything" }).click();

    // Settings opened from the room stands above it, on the pane that was asked for, and leads back.
    await page.locator(".room-search").fill("search by meaning");
    await page.keyboard.press("Enter");
    const settings = page.locator(".settings-modal");
    await settings.waitFor();
    assert.equal(await settings.locator('.settings-sections [aria-current="true"]').textContent(), "AI permissions");
    assert.equal(await settings.locator(".settings-pane:visible").count(), 1);
    assert.equal(await at(page), "Find a setting");
    await settings.locator(".settings-pane:visible").getByText("Optional capabilities").waitFor();
    // Found by words, opened with Enter, and the control itself has the focus.
    await page.keyboard.type("keep facts");
    await page.keyboard.press("Enter");
    await page.waitForFunction(() => document.activeElement?.closest('[data-capability="turn_facts"]'));
    assert.equal(await settings.locator('.settings-sections [aria-current="true"]').textContent(), "Council and automation");
    for (const name of await settings.locator(".settings-sections button").all()) {
      await name.click();
      assert.equal(await settings.locator(".settings-pane:visible h3").first().textContent(), await name.textContent());
      const wide = await settings.locator(".settings-pane:visible").evaluate((node) => node.scrollWidth - node.clientWidth);
      assert.ok(wide <= 1, `${theme}: ${await name.textContent()} does not scroll sideways (${wide}px)`);
    }
    // A switch leads to its feature's panel, which stands above Settings and leads back to it.
    await settings.locator(".settings-sections button", { hasText: "Council and automation" }).click();
    const opens = settings.getByRole("button", { name: "Open Facts about each turn" });
    await opens.focus();
    await page.keyboard.press("Enter");
    await panel.waitFor();
    assert.equal(await panel.evaluate((node) => { const box = node.getBoundingClientRect(); return node.contains(document.elementFromPoint(box.left + box.width / 2, box.top + 20)); }), true, "nothing covers it");
    await page.keyboard.press("Escape");
    await panel.waitFor({ state: "detached" });
    assert.equal(await at(page), "Open Facts about each turn");
    assert.equal(await settings.count(), 1);
    await page.keyboard.press("Escape");
    await settings.waitFor({ state: "detached" });
    assert.equal(await room(page).count(), 1, "Escape closed Settings and not the room behind it");
    await page.waitForFunction(() => document.querySelector(".control-room").contains(document.activeElement));
    await page.close();
  }

  // Small windows: everything is still inside the window.
  for (const width of [900, 640, 380]) {
    const page = await open("netrunner", "&room=1", { width, height: 800 });
    await room(page).waitFor();
    const sideways = await page.locator(".control-room, .room-board, .room-chosen").evaluateAll((parts) => parts.filter((part) => part.scrollWidth > part.clientWidth + 1 || part.getBoundingClientRect().right > innerWidth + 1).map((part) => part.className));
    assert.deepEqual(sideways, [], `nothing is cut off at ${width}`);
    assert.ok(await page.locator(".room-board").evaluate((node) => node.clientHeight) > 200, `the board has room at ${width}`);
    await page.keyboard.type("search by meaning");
    await page.keyboard.press("Enter");
    const pane = page.locator(".settings-pane:visible");
    await pane.waitFor();
    assert.ok(await pane.evaluate((node) => node.clientHeight) > 300, `a settings pane has room at ${width}`);
    await page.close();
  }
  // A panel over the open window: Tab goes round inside it, and what is covered stays out of reach.
  {
    const page = await open("glass", "&turnfacts=1");
    const panel = page.getByRole("dialog", { name: "Facts about each turn" });
    await panel.locator("tbody tr").first().waitFor();
    for (const key of ["Shift+Tab", ...Array(24).fill("Tab"), ...Array(24).fill("Shift+Tab")]) {
      await page.keyboard.press(key);
      assert.equal(await panel.evaluate((node) => node.contains(document.activeElement)), true, `${key} left the panel`);
    }
    await page.keyboard.press("Escape");
    await panel.waitFor({ state: "detached" });
    // Opened from Ctrl/Cmd+K, whose list is gone afterwards: the focus ends in the message box.
    await page.keyboard.press("Control+k");
    await page.keyboard.type("control room");
    await page.keyboard.press("Enter");
    await room(page).waitFor();
    await page.keyboard.press("Escape");
    await room(page).waitFor({ state: "detached" });
    await page.waitForFunction(() => document.activeElement?.matches(".composer-row textarea"));
    await page.close();
  }

  // A wide panel with nothing in it but its switch, because the feature is off, is no taller than that.
  {
    const page = await open("glass", "&rehearsal=1");
    const box = await page.getByRole("dialog", { name: "Rehearse a change" }).boundingBox();
    assert.ok(box.height < 360, `an empty panel is ${Math.round(box.height)}px high`);
    await page.close();
  }

  // In Settings: the arrow keys take the focus along the rail, and the second question is answered
  // from the keyboard with the focus back on its switch.
  {
    const page = await open("glass", "&settings=1");
    const settings = page.locator(".settings-modal");
    await settings.locator(".settings-sections button").first().focus();
    await page.keyboard.press("ArrowDown");
    assert.equal(await at(page), "AI permissions");
    const box = settings.locator('[data-capability="sealed_run"] input'), focused = () => page.waitForFunction(() => document.activeElement?.matches('[data-capability="sealed_run"] input'));
    await box.focus();
    for (const [keys, on] of [[["Enter"], false], [["Shift+Tab", "Enter"], true]]) {
      await page.keyboard.press("Space");
      await page.waitForFunction(() => document.activeElement?.textContent === "Keep it off");
      assert.equal(await box.isChecked(), false, "it is off while it asks");
      for (const key of keys) await page.keyboard.press(key);
      await focused();
      assert.equal(await box.isChecked(), on);
    }
    await page.close();
  }
  assert.deepEqual(errors, []);
  console.log("PASS: Control Room, its switches and panels, Ctrl/Cmd+K and Settings, by keyboard, in three themes and at four widths");
} finally {
  await browser.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
