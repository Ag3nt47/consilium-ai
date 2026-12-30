// Drives Browser and web tests, Changes side by side, the picture editor, the dock, the monitor and
// the card examples in a real browser, in all three themes. It uses the browser demo: no engine.
//   node scripts/check-lane-panels-ui.mjs [folder for pictures]
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-panels-")), pictures = process.argv[2];
const server = await createServer({ cacheDir, logLevel: "error", server: { host: "127.0.0.1", port: Number(process.env.PORT ?? 0), strictPort: false, hmr: false } });
await server.listen();
const base = `http://127.0.0.1:${server.httpServer.address().port}/`;
const browser = await chromium.launch();
const errors = [];

try {
  for (const theme of ["netrunner", "glass", "retro84"]) {
    const open = async (query, wait) => {
      const page = await browser.newPage({ viewport: { width: 1280, height: 820 }, reducedMotion: "reduce" });
      page.on("pageerror", (error) => errors.push(`${theme} ${query}: ${error.message}`));
      await page.goto(`${base}?theme=${theme}&scene=cards&step=99&${query}=1`);
      await page.locator(wait).first().waitFor();
      return page;
    };
    const picture = (page, name) => pictures && page.screenshot({ path: join(pictures, `${theme}-${name}.png`) });

    // Tests: unsaved steps are not thrown away by a press beside them, and a deleted test is gone.
    let page = await open("webtests", ".web-steps li");
    const name = page.locator(".web-title input"), warning = page.locator(".web-leaving"), test = (title) => page.locator(".web-split nav").getByRole("button", { name: title });
    await page.locator(".web-steps li").nth(1).locator("input").first().fill("Family name");
    await test("The front page on a phone").click();
    await warning.waitFor();
    assert.equal(await name.inputValue(), "Someone can join", "it stays until the person says so");
    await picture(page, "webtests-unsaved");
    await page.keyboard.press("Enter");
    await warning.waitFor({ state: "detached" });
    assert.equal(await page.locator(".web-steps li").nth(1).locator("input").first().inputValue(), "Family name");
    await page.keyboard.press("Escape");
    await warning.waitFor();
    assert.ok(await page.locator(".web-agent").isVisible(), "Escape does not throw them away either");
    await warning.getByRole("button", { name: "Go on editing" }).click();
    await page.getByRole("button", { name: "Delete test" }).click();
    await page.waitForFunction(() => document.querySelector(".web-title input")?.value === "The front page on a phone");
    assert.equal(await test("Someone can join").count(), 0);
    await page.keyboard.press("Escape");
    await page.locator(".web-agent").waitFor({ state: "detached" });
    await page.close();

    // The picture keeps its shape, and a part is covered with the keyboard alone.
    page = await open("screenshot", ".shot");
    await page.keyboard.press("Enter");
    await page.locator(".shot-stage").waitFor();
    await page.setViewportSize({ width: 1280, height: 520 });
    const box = await page.locator(".shot-stage").boundingBox(), room = await page.locator(".shot-room").boundingBox();
    assert.ok(Math.abs(box.width / box.height - 1280 / 800) < 0.02, `${box.width} by ${box.height}`);
    assert.ok(box.height <= room.height && box.width <= room.width);
    await page.getByRole("button", { name: "Cover", exact: true }).press("Enter");
    await page.locator(".shot-stage").focus();
    for (const key of ["ArrowRight", "Shift+ArrowDown", "Enter"]) await page.keyboard.press(key);
    assert.equal(await page.locator(".shot-cover").count(), 1);
    await picture(page, "screenshot");
    await page.close();

    for (const [query, wait] of [["changes", ".changes-read .sbs"], ["dock", ".card-dock"], ["monitor", ".monitor"], ["morecards", ".more-cards .card-heat"], ["space", ".space-stage canvas"]]) {
      page = await open(query, wait);
      if (query === "changes") {
        await page.getByRole("button", { name: "Read again" }).click();
        await page.locator(".changes-read .sbs").first().waitFor();
      }
      if (query === "dock") {
        await page.locator(".dock-offer").getByRole("button", { name: /Waypoints/i }).press("Enter");
        await page.locator(".card-dock .genui-card table").waitFor();
        await page.reload();
        await page.locator(".card-dock .genui-card table").waitFor();
      }
      await page.waitForTimeout(400);
      await picture(page, query);
      await page.keyboard.press("Escape");
      await page.locator(wait).first().waitFor({ state: "detached" });
      await page.close();
    }
    console.log(`${theme}: ok`);
  }
  assert.deepEqual(errors, []);
} finally {
  await browser.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
