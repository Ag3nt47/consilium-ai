// The YouTube thumbnail: a hive of eight results cut from the recorded scenes, laid out by thumbnail.html.
//   node thumbnail.mjs [scenes folder]        (default out/final)
import { createRequire } from "node:module";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const { chromium } = createRequire(import.meta.url)("playwright");
const here = dirname(fileURLToPath(import.meta.url));
const scenes = resolve(process.argv[2] ?? join(here, "out", "final"));
const VERSION = JSON.parse(readFileSync(join(here, "..", "..", "package.json"), "utf8")).version;
const work = join(here, "out", "build", "thumbnail");
mkdirSync(work, { recursive: true });

// The eight cells of the hive, row by row around the core. Most are a frame of a recorded scene; two come
// from the conversations the app's own demo carries (a T. rex for a game, a short anime), opened here
// and photographed. `crop` is the part to keep, as fractions: left, top, width, height. A cell is
// taller than it is wide.
const ORIGIN = process.env.PROMO_ORIGIN ?? "http://127.0.0.1:4173";
const CELLS = [
  { label: "3D models", scene: "ask", frame: 900, crop: [0.362, 0.1275, 0.261, 0.5355] },
  { label: "Game assets", demo: "?scene=trex&step=7", crop: [0.405, 0, 0.371, 1] },
  { label: "Anime", demo: "?scene=anime&step=12", shot: "9", crop: [0.2, 0, 0.487, 1] },
  { label: "Charts", scene: "ask", frame: 300, crop: [0.29, 0.2, 0.19, 0.32] },
  { label: "Maps", scene: "ask", frame: 510, crop: [0.356, 0.119, 0.26, 0.534] },
  { label: "Dashboards", scene: "ask", frame: 1500, crop: [0.246, 0.17, 0.241, 0.48] },
  { label: "Films", scene: "film", frame: 630, crop: [0.377, 0.1275, 0.22, 0.4125] },
  { label: "3D sets", scene: "film", frame: 300, crop: [0.385, 0.2, 0.25, 0.45] },
];
// A draft can be cut from the one-a-second frames of a probe run instead of the finished scenes.
const draft = Boolean(process.env.THUMB_DRAFT);
const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader", "--ignore-gpu-blocklist", "--force-device-scale-factor=2"] });

/** The picture in the newest 3D or film card of one of the app's demo conversations. */
async function photograph(cell, file) {
  if (existsSync(file) && !process.env.THUMB_FRESH) return;
  const page = await browser.newPage({ viewport: { width: 1600, height: 900 }, deviceScaleFactor: 2 });
  await page.goto(ORIGIN + "/" + cell.demo);
  const card = page.locator(".genui-card, .genui").filter({ has: page.locator("canvas") }).last();
  await card.locator("canvas").first().waitFor({ timeout: 120_000 });
  for (let waited = 0; waited < 180 && await card.locator("text=Painting").count(); waited++) await page.waitForTimeout(1000);
  await page.waitForTimeout(3000);
  if (cell.shot) { await card.locator(`button:text-is('${cell.shot}')`).first().click(); await page.waitForTimeout(1500); }
  const picture = card.locator("canvas").first();
  await picture.evaluate((element) => element.scrollIntoView({ block: "center", behavior: "instant" }));
  await page.waitForTimeout(1200);
  await page.screenshot({ path: file, clip: await picture.boundingBox() });
  await page.close();
}

const cells = [];
for (const [index, cell] of CELLS.entries()) {
  const [x, y, w, h] = cell.crop, file = join(work, `cell-${index}.png`);
  let from;
  if (cell.demo) {
    const whole = join(work, `demo-${index}.png`);
    await photograph(cell, whole);
    from = ["-i", whole];
  } else if (draft) from = ["-i", join(scenes, `${cell.scene}-snap-${String(cell.frame).padStart(5, "0")}.jpg`)];
  else from = ["-ss", (cell.frame / 30).toFixed(3), "-i", join(scenes, `${cell.scene}.mp4`)];
  execFileSync("ffmpeg", ["-loglevel", "error", "-y", ...from, "-frames:v", "1", "-vf", `crop=iw*${w}:ih*${h}:iw*${x}:ih*${y}`, file]);
  cells.push({ label: cell.label, image: pathToFileURL(file).href });
}
const given = new URLSearchParams({ version: VERSION, icon: pathToFileURL(join(here, "..", "..", "public", "icon.png")).href, cells: JSON.stringify(cells) });

const page = await browser.newPage({ viewport: { width: 1280, height: 720 }, deviceScaleFactor: 2 });
await page.goto(`${pathToFileURL(join(here, "thumbnail.html")).href}?${given}`);
await page.waitForLoadState("networkidle");
await page.evaluate(() => document.fonts.ready);
await page.screenshot({ path: join(work, "thumbnail.png") });
await browser.close();

// YouTube takes 1280x720 and up, under 2 MB.
const out = join(here, "out", `Consilium-${VERSION}-thumbnail.jpg`);
execFileSync("ffmpeg", ["-loglevel", "error", "-y", "-i", join(work, "thumbnail.png"), "-vf", "scale=1920:1080:flags=lanczos", "-q:v", "2", out]);
console.log(`${out}  ${(statSync(out).size / 1e6).toFixed(2)} MB`);
