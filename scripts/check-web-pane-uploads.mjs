// Verify the exact injected script in a browser. No system clipboard, disk file, or website is used.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

const source = readFileSync(new URL("../src-tauri/src/web_panes.rs", import.meta.url), "utf8");
const guard = /const NO_DROPPED_FILES: &str = r#"([\s\S]*?)"#;/.exec(source)?.[1];
assert.ok(guard);
assert.equal(source.match(/initialization_script_for_all_frames\(NO_DROPPED_FILES\)/g)?.length, 2);
const playwright = process.env.CONSILIUM_PLAYWRIGHT_MODULE
  ? await import(pathToFileURL(process.env.CONSILIUM_PLAYWRIGHT_MODULE).href)
  : await import("playwright");
const engine = process.env.CONSILIUM_BROWSER || "chromium";
const browser = await playwright[engine].launch({
  executablePath: engine === "chromium" ? process.env.CONSILIUM_CHROMIUM : undefined,
});
try {
  const page = await browser.newPage();
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.addInitScript({ content: guard });
  await page.goto("data:text/html," + encodeURIComponent('<input type=file><iframe srcdoc="<input type=file>"></iframe>'));
  assert.equal(page.frames().length, 2);
  for (const frame of page.frames()) {
    const results = await frame.evaluate(() => {
      const seen = [];
      const cancelled = [];
      for (const type of ["paste", "dragenter", "dragover", "drop"]) {
        window.addEventListener(type, () => seen.push(type));
        for (const files of [false, true]) {
          const data = new DataTransfer();
          if (files) data.items.add(new File(["fixture"], "sample.txt", { type: "text/plain" }));
          else data.setData("text/plain", "text");
          const event = type === "paste"
            ? new ClipboardEvent(type, { clipboardData: data, cancelable: true })
            : new DragEvent(type, { dataTransfer: data, cancelable: true });
          window.dispatchEvent(event);
          cancelled.push(event.defaultPrevented);
        }
      }
      return { seen, cancelled };
    });
    assert.deepEqual(results.seen, ["paste", "dragenter", "dragover", "drop"]);
    assert.deepEqual(results.cancelled, [false, true, false, true, false, true, false, true]);

    const input = frame.locator("input");
    const chooser = page.waitForEvent("filechooser");
    await input.click();
    await (await chooser).setFiles({ name: "approved.txt", mimeType: "text/plain", buffer: Buffer.from("approved") });
    assert.equal(await input.evaluate((node) => node.files[0].text()), "approved");
  }
  assert.deepEqual(errors, []);
  console.log("Web pane file checks passed in the page and its embedded frame.");
} finally {
  await browser.close();
}
