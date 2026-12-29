// Render intro-title.html into the README's animated title, docs/media/consilium-intro.gif.
//   node tools/readme-intro/build-intro.mjs [--stills 0.5,1.2,2.5,6]
// It needs Playwright with Chromium, and ffmpeg.
import { createRequire } from "node:module";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const { chromium } = createRequire(import.meta.url)("playwright");
const here = dirname(fileURLToPath(import.meta.url));
const FPS = 20;
const at = process.argv.indexOf("--stills");
const stills = at > 0 ? process.argv[at + 1].split(",").map(Number) : null;
const frames = mkdtempSync(join(tmpdir(), "consilium-intro-"));

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1080, height: 300 }, deviceScaleFactor: 1 });
const errors = [];
page.on("pageerror", (error) => errors.push(String(error)));
await page.goto(pathToFileURL(join(here, "intro-title.html")).href);
await page.evaluate(() => window.READY);
const duration = await page.evaluate(() => window.DURATION);
const stage = page.locator("#stage");
const times = stills ?? Array.from({ length: Math.round(duration * FPS) }, (_, i) => i / FPS);
for (const [i, t] of times.entries()) {
  await page.evaluate((seconds) => window.seek(seconds), t);
  await stage.screenshot({ path: join(frames, `i${String(i).padStart(4, "0")}.png`) });
}
await browser.close();
if (errors.length) throw new Error(errors.join("\n"));

if (stills) console.log(`stills in ${frames}`);
else {
  const media = join(here, "..", "..", "docs", "media");
  mkdirSync(media, { recursive: true });
  const out = join(media, "consilium-intro.gif");
  execFileSync("ffmpeg", ["-loglevel", "error", "-y", "-framerate", String(FPS), "-i", join(frames, "i%04d.png"), "-filter_complex",
    "split[a][b];[a]palettegen=max_colors=128:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle", "-loop", "0", out]);
  rmSync(frames, { recursive: true, force: true });
  console.log(`${out}  ${times.length} frames, ${(statSync(out).size / 1e6).toFixed(2)} MB`);
}
