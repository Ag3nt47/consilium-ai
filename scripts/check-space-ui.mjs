// Drives the 3D view in a real browser: its three views, the keyboard, the list, and a headset
// that this file plays itself, with two eyes, a pointer and a trigger. No engine or headset needed.
//   node scripts/check-space-ui.mjs            (needs the playwright package and Chromium)
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-space-"));
const server = await createServer({ cacheDir, logLevel: "error", server: { host: "127.0.0.1", port: 0, strictPort: false, hmr: false } });
await server.listen();
const base = `http://127.0.0.1:${server.httpServer.address().port}/`;
const browser = await chromium.launch({ args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"] });
const errors = [];

/** The least of WebXR that a renderer needs. Its frames come from the page's own clock. */
function headset() {
  const matrix = (x = 0, y = 0, z = 0) => new Float32Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, x, y, z, 1]);
  const placed = (x, y, z) => ({ matrix: matrix(x, y, z), position: { x, y, z, w: 1 }, orientation: { x: 0, y: 0, z: 0, w: 1 }, inverse: { matrix: matrix(-x, -y, -z) } });
  const far = 100, near = 0.1, view = new Float32Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, -(far + near) / (far - near), -1, 0, 0, (-2 * far * near) / (far - near), 0]);
  const seen = (window.__headset = { frames: 0, asked: [], session: null });
  class Session extends EventTarget {
    renderState = {}; environmentBlendMode = "opaque"; visibilityState = "visible"; enabledFeatures = []; over = false;
    hand = Object.assign(new EventTarget(), { handedness: "right", targetRayMode: "tracked-pointer", profiles: [], targetRaySpace: {}, gripSpace: null, hand: null, gamepad: { axes: [0, 0, 0, 0], buttons: [] } });
    inputSources = [];
    updateRenderState(next) { Object.assign(this.renderState, next); }
    async requestReferenceSpace() { return Object.assign(new EventTarget(), { getOffsetReferenceSpace() { return this; } }); }
    requestAnimationFrame(draw) {
      return requestAnimationFrame((time) => {
        if (this.over) return;
        seen.frames += 1;
        draw(time, { session: this, getPose: () => ({ transform: placed(0, 0, 0), emulatedPosition: false }), getViewerPose: () => ({ transform: placed(0, 0, 0), views: [-0.03, 0.03].map((x, at) => ({ eye: at ? "right" : "left", projectionMatrix: view, transform: placed(x, 0, 0) })) }) });
      });
    }
    cancelAnimationFrame(id) { cancelAnimationFrame(id); }
    async end() { this.over = true; this.dispatchEvent(new Event("end")); }
    connect() { this.inputSources = [this.hand]; this.dispatchEvent(Object.assign(new Event("inputsourceschange"), { added: [this.hand], removed: [] })); }
    pull() { this.dispatchEvent(Object.assign(new Event("select"), { inputSource: this.hand, frame: { session: this, getPose: () => null } })); }
  }
  window.XRWebGLLayer = class {
    constructor(_session, gl) { this.framebuffer = null; this.framebufferWidth = gl.drawingBufferWidth; this.framebufferHeight = gl.drawingBufferHeight; this.gl = gl; }
    getViewport({ eye }) { const half = this.framebufferWidth / 2; return { x: eye === "right" ? half : 0, y: 0, width: half, height: this.framebufferHeight }; }
  };
  delete window.XRWebGLBinding;
  Object.defineProperty(WebGL2RenderingContext.prototype, "makeXRCompatible", { value: async () => {} });
  const system = Object.assign(new EventTarget(), {
    isSessionSupported: async (mode) => mode === "immersive-vr",
    requestSession: async (mode) => { seen.asked.push(mode); seen.session = new Session(); return seen.session; },
  });
  Object.defineProperty(navigator, "xr", { value: system, configurable: true });
}

async function open(theme, xr) {
  const page = await browser.newPage({ viewport: { width: 1200, height: 800 }, reducedMotion: "reduce" });
  page.on("pageerror", (error) => errors.push(`${theme}: ${error.message}`));
  page.on("console", (message) => { if (message.type() === "error") errors.push(`${theme}: ${message.text()}`); });
  if (xr) await page.addInitScript(headset);
  else await page.addInitScript(() => Object.defineProperty(navigator, "xr", { value: undefined, configurable: true }));
  await page.goto(`${base}?theme=${theme}&scene=cards&step=99&space=1`);
  await page.locator(".space-groups li").first().waitFor();
  return page;
}
const stage = (page) => page.locator(".space-stage");
/** How many different colours the drawing holds: an empty one has a single colour. */
const drawn = async (page) => page.evaluate(async (data) => {
  const image = new Image(); image.src = `data:image/png;base64,${data}`; await image.decode();
  const canvas = Object.assign(document.createElement("canvas"), { width: image.width, height: image.height }), pen = canvas.getContext("2d");
  pen.drawImage(image, 0, 0);
  const all = new Uint32Array(pen.getImageData(0, 0, image.width, image.height).data.buffer), counts = new Map();
  for (const point of all) counts.set(point, (counts.get(point) ?? 0) + 1);
  return 1 - Math.max(...counts.values()) / all.length;
}, (await stage(page).screenshot()).toString("base64"));

try {
  for (const theme of ["netrunner", "glass", "retro84"]) {
    const page = await open(theme, false);
    await page.getByText("This window offers no headset").waitFor();
    assert.equal(await page.getByRole("button", { name: "View in the headset" }).count(), 0);
    await page.waitForTimeout(400);
    for (const view of ["Architecture", "History", "Debate"]) {
      await page.getByRole("tab", { name: view }).click();
      await page.waitForTimeout(700);
      assert.ok(await drawn(page) > 0.01, `${theme}: ${view} is drawn`);
    }
    const before = await stage(page).screenshot();
    await stage(page).focus();
    await page.keyboard.press("ArrowRight");
    await page.waitForTimeout(300);
    assert.notDeepEqual(await stage(page).screenshot(), before, "the arrow keys turn it");
    // Everything in the drawing can be reached without seeing it.
    await page.getByRole("tab", { name: "Architecture" }).click();
    await page.getByRole("searchbox", { name: "Find in the files" }).fill("app.tsx");
    await page.locator(".space-found button").first().click();
    await page.locator(".space-node").getByText("Uses", { exact: false }).first().waitFor();
    await page.locator(".space-node li button", { hasText: "Map.tsx" }).click();
    assert.equal(await page.locator(".space-node h3").textContent(), "Map.tsx");
    await page.getByRole("button", { name: "Show as a list" }).click();
    assert.equal(await page.locator(".space-list tbody tr").count(), 20);
    await page.close();
  }

  const page = await open("netrunner", true);
  await page.getByRole("button", { name: "View in the headset" }).click();
  await page.getByRole("button", { name: "Leave the headset" }).waitFor();
  await page.waitForFunction(() => window.__headset.frames > 10);
  assert.deepEqual(await page.evaluate(() => window.__headset.asked), ["immersive-vr"]);
  // Both eyes are drawn. The page's own picture is read in the frame that drew it.
  const eyes = await page.evaluate(() => new Promise((resolve) => {
    const canvas = document.querySelector(".space-stage canvas"), session = window.__headset.session;
    session.requestAnimationFrame(() => {
      const gl = canvas.getContext("webgl2"), half = gl.drawingBufferWidth / 2;
      resolve([0, half].map((x) => { const points = new Uint8Array(half * gl.drawingBufferHeight * 4); gl.readPixels(x, 0, half, gl.drawingBufferHeight, gl.RGBA, gl.UNSIGNED_BYTE, points); return points.some((value) => value > 0); }));
    });
  }));
  assert.deepEqual(eyes, [true, true]);
  // Pointing at something and pulling the trigger chooses it, as a click does.
  await page.evaluate(() => window.__headset.session.connect());
  let chosen = 0;
  for (let look = 0; look < 40 && !chosen; look += 1) {
    await page.evaluate(() => { window.__headset.session.hand.gamepad.axes[2] = 1; window.__headset.session.pull(); });
    await page.waitForTimeout(60);
    chosen = await page.locator(".space-node").count();
  }
  assert.equal(chosen, 1, "turning with the stick and pulling the trigger reaches a file");
  await page.getByRole("button", { name: "Leave the headset" }).click();
  await page.getByRole("button", { name: "View in the headset" }).waitFor();
  await page.waitForTimeout(400);
  assert.ok(await drawn(page) > 0.01, "the drawing is back on the screen");
  assert.deepEqual(errors, []);
  console.log("The 3D view passes: three views in three themes, keyboard, list, and a played headset.");
} finally {
  await browser.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
