// Frame-by-frame recorder for the promotional video.
//
// The app is opened in its browser demo mode (docs/DEMO.md) inside a stage page, with the page's
// clock under our control. Each frame advances the clock by exactly 1/fps, steps every CSS
// animation by the same amount, and takes one 2560x1440 screenshot. The result is a video whose
// timing does not depend on how fast this computer draws.
//
// A scene is an async function that receives a Recorder and calls its helpers (move, click, type,
// wait, say, ...). Every helper spends whole frames, so the scene's code is its timeline.

import { createRequire } from "node:module";
import { spawn } from "node:child_process";
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const { chromium } = require("playwright");
const HERE = dirname(fileURLToPath(import.meta.url));

export const ORIGIN = process.env.PROMO_ORIGIN ?? "http://127.0.0.1:4173";
/** The stage is laid out at 1600x900 and drawn at `scale`: 1.6 gives 2560x1440, 2.4 gives 3840x2160, 1 is a quick draft. */
export const STAGE = { width: 1600, height: 900, scale: Number(process.env.PROMO_SCALE ?? 1.6) };
/** Where the app's window sits on the stage, in stage pixels. */
export const WINDOW = { x: 56, y: 12, width: 1488, height: 837 };

const ease = (t) => (t < 0.5 ? 4 * t * t * t : 1 - (-2 * t + 2) ** 3 / 2);
const easeOut = (t) => 1 - (1 - t) ** 3;

/** Runs inside the page: step every animation of this document and its same-origin frames. */
function stepAnimations(dt) {
  const docs = [document];
  for (let i = 0; i < docs.length; i++) {
    for (const frame of docs[i].querySelectorAll("iframe")) {
      try { if (frame.contentDocument) docs.push(frame.contentDocument); } catch { /* another origin */ }
    }
  }
  for (const doc of docs) {
    for (const animation of doc.getAnimations()) {
      const state = animation.playState;
      if (state === "finished" || state === "idle") continue;
      if (state === "paused" && !animation.__stepped) continue; // paused by the page itself
      const now = Number(animation.currentTime ?? 0);
      if (!animation.__stepped) { animation.__stepped = true; try { animation.pause(); } catch { continue; } }
      const next = now + dt * (animation.playbackRate || 1);
      let end = Infinity;
      try { end = Number(animation.effect?.getComputedTiming().endTime ?? Infinity); } catch { /* no effect */ }
      try {
        if (Number.isFinite(end) && next >= end) animation.finish();
        else animation.currentTime = next;
      } catch { /* an animation that went away */ }
    }
  }
}

const PROBE = Number(process.env.PROMO_PROBE ?? 0);
// How long the pointer's moves and pauses take, against the times written in the scenes: under 1 is brisker.
const PACE = Number(process.env.PROMO_PACE ?? 0.62);

export class Recorder {
  constructor({ name, fps, outDir, page, client, encoder, voice }) {
    Object.assign(this, { name, fps, outDir, page, client, encoder, voice });
    this.frames = 0;
    this.clockMs = 0;
    this.mouse = { x: STAGE.width * 0.62, y: STAGE.height * 0.55 };
    this.zoomState = { scale: 1, x: 0, y: 0 };
    this.beats = [];
    this.missed = [];
    this.capturing = true;
  }

  /** The app's own frame inside the stage. */
  get app() { return this.page.frame({ name: "app" }); }
  get seconds() { return this.frames / this.fps; }

  /** Advance one frame of time and, unless `silent`, write it to the video. */
  async frame(count = 1, { silent = false } = {}) {
    for (let i = 0; i < count; i++) {
      const target = Math.round(((this.ticks ?? 0) + 1) * 1000 / this.fps);
      const dt = target - this.clockMs;
      this.ticks = (this.ticks ?? 0) + 1;
      this.clockMs = target;
      await this.page.clock.runFor(dt);
      await this.page.evaluate(stepAnimations, dt);
      for (const frame of this.page.frames()) {
        if (frame === this.page.mainFrame() || frame.url().startsWith(ORIGIN) || frame.url() === "about:blank" || frame.url().startsWith("about:srcdoc")) continue;
        await frame.evaluate(stepAnimations, dt).catch(() => undefined);
      }
      if (silent || !this.capturing) continue;
      // A probe films one frame in N, to try a scene's steps quickly; the picture it makes is not for use.
      if (PROBE && (this.frames + 1) % PROBE) { this.frames++; continue; }
      const shot = await this.client.send("Page.captureScreenshot", { format: "jpeg", quality: 96, optimizeForSpeed: true });
      const data = Buffer.from(shot.data, "base64");
      if (!this.encoder.stdin.write(data)) await new Promise((resolve) => this.encoder.stdin.once("drain", resolve));
      this.frames++;
      if (PROBE || (process.env.PROMO_SNAP && this.frames % Number(process.env.PROMO_SNAP) === 0)) {
        writeFileSync(join(this.outDir, `${this.name}-snap-${String(this.frames).padStart(5, "0")}.jpg`), data);
      }
    }
  }

  async wait(seconds, options) { await this.frame(Math.max(1, Math.round(seconds * (options?.exact ? 1 : PACE) * this.fps)), options); }
  /** A wait the pace does not shorten: for what the app itself takes time over. */
  async hold(seconds) { await this.wait(seconds, { exact: true }); }
  /** Time that passes for the page but is not filmed: loading, settling. */
  async settle(seconds = 1) { await this.wait(seconds, { silent: true, exact: true }); }

  async point(target) {
    if (target && typeof target.x === "number") return target;
    const locator = typeof target === "string" ? this.app.locator(target).first() : target;
    try {
      // The page's clock only moves with the film, so what is still arriving is waited for in frames.
      for (let waited = 0; !(await locator.isVisible()); waited++) {
        if (waited >= this.fps * 3) throw new Error("it did not appear");
        await this.frame(1);
      }
      let box = await locator.boundingBox();
      for (let steady = 0; steady < 20; steady++) {
        await this.frame(1);
        const next = await locator.boundingBox();
        const still = box && next && Math.abs(next.x - box.x) < 0.5 && Math.abs(next.y - box.y) < 0.5;
        box = next;
        if (still) break;
      }
      if (!box) throw new Error("it has no box");
      return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
    } catch (error) {
      // A draft carries on, so one run shows everything that is missing; the final render stops.
      this.missed.push(`${this.seconds.toFixed(1)} s: ${String(target)}`);
      console.log(`MISS at ${this.seconds.toFixed(1)} s in ${this.name}: ${String(target)}`);
      if (process.env.PROMO_STRICT) throw error;
      return { ...this.mouse, missed: true };
    }
  }

  async setCursor(x, y) {
    this.mouse = { x, y };
    await this.page.mouse.move(x, y);
    await this.page.evaluate(([cx, cy]) => window.stage.cursor(cx, cy), [x, y]);
  }

  /** Glide the pointer to a place: a locator in the app, a selector, or stage coordinates. */
  async move(target, seconds = 0.7, { dx = 0, dy = 0 } = {}) {
    const to = await this.point(target);
    const from = { ...this.mouse };
    const end = { x: to.x + dx, y: to.y + dy };
    const distance = Math.hypot(end.x - from.x, end.y - from.y);
    const steps = Math.max(2, Math.round(seconds * PACE * this.fps));
    // A slight arc reads as a hand, a straight line as a machine.
    const bow = Math.min(60, distance * 0.12);
    const nx = distance ? -(end.y - from.y) / distance : 0, ny = distance ? (end.x - from.x) / distance : 0;
    for (let i = 1; i <= steps; i++) {
      const t = ease(i / steps), arc = Math.sin(Math.PI * t) * bow;
      await this.setCursor(from.x + (end.x - from.x) * t + nx * arc, from.y + (end.y - from.y) * t + ny * arc);
      await this.frame();
    }
  }

  async press({ hold = 0.1 } = {}) {
    await this.page.evaluate(([x, y]) => window.stage.ripple(x, y), [this.mouse.x, this.mouse.y]);
    await this.page.mouse.down();
    await this.wait(hold);
    await this.page.mouse.up();
  }

  async click(target, { seconds = 0.7, after = 0.35, dx = 0, dy = 0, follow = false } = {}) {
    if (target) {
      const to = await this.point(target);
      if (to.missed) return;
      await this.move(to, seconds, { dx, dy });
      // Where the page is still settling, the target can slide away while the pointer travels.
      for (let tries = 0; follow && tries < 4; tries++) {
        const now = await this.point(target);
        if (now.missed || Math.hypot(now.x + dx - this.mouse.x, now.y + dy - this.mouse.y) < 2) break;
        await this.move(now, 0.25, { dx, dy });
      }
    }
    await this.wait(0.12);
    await this.press();
    await this.wait(after);
  }

  /** Bring something in the app into view, as a turn of the wheel would. */
  async reveal(target, { block = "center" } = {}) {
    const locator = typeof target === "string" ? this.app.locator(target).first() : target;
    await locator.evaluate((element, where) => element.scrollIntoView({ block: where, behavior: "instant" }), block).catch(() => console.log(`MISS reveal in ${this.name}: ${String(target)}`));
    await this.wait(0.3);
  }

  /** Press and drag, as when turning a 3D model. `path` is a list of [dx, dy] from where it starts. */
  async drag(target, path, seconds = 2) {
    await this.move(target, 0.6);
    const origin = { ...this.mouse };
    await this.page.mouse.down();
    const steps = Math.round(seconds * PACE * this.fps);
    for (let i = 1; i <= steps; i++) {
      const at = (i / steps) * (path.length - 1), k = Math.min(path.length - 2, Math.floor(at)), t = ease(at - k);
      const [ax, ay] = path[k], [bx, by] = path[k + 1];
      await this.setCursor(origin.x + ax + (bx - ax) * t, origin.y + ay + (by - ay) * t);
      await this.frame();
    }
    await this.page.mouse.up();
    await this.wait(0.2);
  }

  async type(text, { cps = 28 } = {}) {
    const every = (this.fps / cps) * PACE;
    let due = 0;
    for (const char of text) {
      await this.page.keyboard.type(char);
      due += every * (/[.,?!]/.test(char) ? 2.4 : char === " " ? 1.2 : 1);
      const whole = Math.max(0, Math.round(due));
      due -= whole;
      if (whole) await this.frame(whole);
    }
  }

  async key(name, after = 0.2) { await this.page.keyboard.press(name); await this.wait(after); }

  async scroll(target, dy, seconds = 0.9) {
    const at = await this.point(target);
    await this.setCursor(at.x, at.y);
    const steps = Math.max(2, Math.round(seconds * PACE * this.fps));
    let done = 0;
    for (let i = 1; i <= steps; i++) {
      const want = dy * ease(i / steps);
      await this.page.mouse.wheel(0, want - done);
      done = want;
      await this.frame();
    }
  }

  /** Words at the foot of the stage. */
  async caption(text = "") { await this.page.evaluate((value) => window.stage.caption(value), text); }
  /** The chapter name at the right of the foot. */
  async chapter(text = "") { await this.page.evaluate((value) => window.stage.chapter(value), text); }
  /** A full-screen title card; `null` takes it away. */
  async card(card) { await this.page.evaluate((value) => window.stage.card(value), card); }

  /** Push in on part of the app's window. `at` is a locator, a selector or stage coordinates. */
  async zoom(scale, at = null, seconds = 0.9) {
    const from = { ...this.zoomState };
    let to = { scale: 1, x: 0, y: 0 };
    if (scale !== 1) {
      // Work the target out with the window unzoomed, so it does not depend on where we are now.
      await this.page.evaluate(() => window.stage.zoom(1, 0, 0));
      const p = at ? await this.point(at) : { x: WINDOW.x + WINDOW.width / 2, y: WINDOW.y + WINDOW.height / 2 };
      await this.page.evaluate(([s, x, y]) => window.stage.zoom(s, x, y), [from.scale, from.x, from.y]);
      const cx = WINDOW.x + WINDOW.width / 2, cy = WINDOW.y + WINDOW.height / 2;
      // Keep the window's edges on the stage: the push-in never shows what is behind it.
      const maxX = (WINDOW.width * (scale - 1)) / 2, maxY = (WINDOW.height * (scale - 1)) / 2;
      to = { scale, x: Math.max(-maxX, Math.min(maxX, (cx - p.x) * scale)), y: Math.max(-maxY, Math.min(maxY, (cy - p.y) * scale)) };
    }
    const steps = Math.max(1, Math.round(seconds * PACE * this.fps));
    for (let i = 1; i <= steps; i++) {
      const t = ease(i / steps);
      this.zoomState = { scale: from.scale + (to.scale - from.scale) * t, x: from.x + (to.x - from.x) * t, y: from.y + (to.y - from.y) * t };
      await this.page.evaluate(([s, x, y]) => window.stage.zoom(s, x, y), [this.zoomState.scale, this.zoomState.x, this.zoomState.y]);
      await this.frame();
    }
  }

  /** Run a function inside the app with its demo controls: `(demo, ...args) => ...`. */
  async demo(fn, ...args) {
    return this.app.evaluate(([source, values]) => (0, eval)(`(${source})`)(window.__consiliumDemo, ...values), [fn.toString(), args]);
  }

  /** One AI answers: it is shown working, its words arrive as it writes, then the message lands. */
  async reply(agent, text, { think = 0.9, write = 1.6, label = "Thinking", prose = null } = {}) {
    await this.demo((demo, id, what) => { demo.turn({ agent: id, agents: [id] }); demo.activity(id, what); }, agent, label);
    await this.wait(think);
    // Only the words are shown while it writes; a card is drawn when the message is whole.
    const words = (prose ?? text.split("```")[0]).trim();
    const steps = Math.max(1, Math.round(write * this.fps / 2));
    for (let i = 1; i <= steps && words; i++) {
      const upto = Math.ceil((words.length * i) / steps);
      await this.demo((demo, id, draft) => demo.draft(id, draft), agent, words.slice(0, upto));
      await this.frame(2);
    }
    await this.demo((demo, id, whole) => { demo.draft(id, ""); demo.say(id, whole); demo.turn({ state: "idle" }); }, agent, text);
    await this.wait(0.3);
  }

  /** A button in the app by the words on it, whatever their case. */
  button(words, within = "") { return this.app.locator(`${within} button:text-matches("^\\s*${words}\\s*$", "i")`).first(); }

  /** Type a request into the message box and press Send; the script's next line is the person's. */
  async ask(text, { cps = 62 } = {}) {
    await this.click("textarea[placeholder^='Message the council']", { seconds: 0.6, after: 0.15 });
    await this.type(text, { cps });
    await this.wait(0.25);
    await this.click(this.button("send"), { seconds: 0.5, after: 0.25 });
  }

  /** The script's next line arrives. With `prose`, its words are first shown being written. */
  async deliver(agent = null, prose = "", { think = 0.7, write = 1.3, label = "Thinking", fresh = false } = {}) {
    if (agent) {
      await this.demo((demo, id, what) => { demo.turn({ agent: id, agents: [id] }); demo.activity(id, what); }, agent, label);
      await this.wait(think);
      const steps = prose ? Math.max(1, Math.round(write * PACE * this.fps / 2)) : 0;
      for (let i = 1; i <= steps; i++) {
        await this.demo((demo, id, draft) => demo.draft(id, draft), agent, prose.slice(0, Math.ceil((prose.length * i) / steps)));
        await this.frame(2);
      }
      await this.demo((demo, id) => demo.draft(id, ""), agent);
    }
    await this.demo((demo) => { demo.next(); demo.turn({ state: "idle" }); });
    await this.wait(0.35);
    // `fresh` puts the card that just arrived beside the chat, in place of the one already there.
    if (fresh) {
      await this.app.locator(".msg").last().locator(".genui-pin:not(.genui-send-back)").first().evaluate((button) => button.click()).catch(() => console.log(`MISS pin at ${this.seconds.toFixed(1)} s in ${this.name}`));
      await this.wait(0.25);
    }
  }

  /** Let real time pass without the page's clock moving: for what comes over the network, such as map tiles. */
  async network(ms = 1500) { await this.page.waitForTimeout(ms); await this.frame(2, { silent: true }); }

  /**
   * A stretch of the video that one line of narration is read over. The scene's actions run, and
   * the stretch is then held until the line (and a breath after it) has been said.
   */
  async beat(id, actions = async () => undefined, { gap = 0.22, lead = 0.1 } = {}) {
    const start = this.seconds;
    const line = this.voice?.[id];
    if (line?.caption !== undefined) await this.caption(line.caption);
    this.beats.push({ id, start: start + lead, duration: line?.duration ?? 0 });
    await actions();
    const needed = (line?.duration ?? 0) + lead + gap;
    const left = needed - (this.seconds - start);
    if (left > 0) await this.hold(left);
  }
}

/** Record one scene to `<outDir>/<name>.mp4`, with `<name>.json` saying what happened when. */
export async function record({ name, query = "?scene=script&step=0", given = null, fps = 30, outDir, scene, startAt = "2026-11-14T15:32:00Z", stageOnly = false }) {
  mkdirSync(outDir, { recursive: true });
  const voice = (() => { try { return JSON.parse(readFileSync(join(outDir, "..", "voice", "voice.json"), "utf8")); } catch { return {}; } })();
  const browser = await chromium.launch({ args: [`--force-device-scale-factor=${STAGE.scale}`, "--force-color-profile=srgb", "--hide-scrollbars", "--font-render-hinting=none", "--ignore-gpu-blocklist", "--enable-unsafe-swiftshader"] });
  const context = await browser.newContext({ viewport: { width: STAGE.width, height: STAGE.height }, deviceScaleFactor: STAGE.scale, timezoneId: "UTC", locale: "en-US", reducedMotion: "no-preference", colorScheme: "dark" });
  // The conversation this scene plays, read by the app's demo as `?scene=script`.
  if (given) await context.addInitScript((value) => { window.__consiliumDemoScene = value; }, given);
  const page = await context.newPage();
  const problems = [];
  page.on("pageerror", (error) => problems.push(String(error.message).slice(0, 300)));
  if (process.env.PROMO_CONSOLE) page.on("console", (message) => { if (["error", "warning"].includes(message.type())) console.log(`[${message.type()}] ${message.text().slice(0, 240)}`); });
  await page.clock.install({ time: new Date(startAt) });
  await page.clock.pauseAt(new Date(startAt));
  const stageHtml = readFileSync(join(HERE, "stage.html"), "utf8");
  await page.route("**/__stage", (route) => route.fulfill({ contentType: "text/html", body: stageHtml }));
  await page.route("**/__icon.png", (route) => route.fulfill({ contentType: "image/png", body: readFileSync(join(HERE, "..", "..", "assets", "icon-1024.png")) }));
  await page.goto(`${ORIGIN}/__stage`);
  const client = await context.newCDPSession(page);
  const file = join(outDir, `${name}.mp4`);
  const encoder = spawn("ffmpeg", ["-loglevel", "error", "-y", "-f", "image2pipe", "-framerate", String(fps), "-c:v", "mjpeg", "-i", "-",
    "-vf", `crop=${Math.round(STAGE.width * STAGE.scale)}:${Math.round(STAGE.height * STAGE.scale)}:0:0,scale=in_color_matrix=bt601:in_range=pc:out_color_matrix=bt709:out_range=tv,format=yuv420p`, "-c:v", "libx264", "-preset", "veryfast", "-crf", "12", "-g", String(fps),
    "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv", "-movflags", "+faststart", file], { stdio: ["pipe", "inherit", "inherit"] });
  const encoded = new Promise((resolve, reject) => encoder.on("close", (code) => (code === 0 ? resolve() : reject(new Error(`ffmpeg exited ${code}`)))));
  const recorder = new Recorder({ name, fps, outDir, page, client, encoder, voice });
  await page.evaluate(([x, y]) => window.stage.cursor(x, y), [recorder.mouse.x, recorder.mouse.y]);
  if (!stageOnly) {
    await page.evaluate((src) => window.stage.open(src), `${ORIGIN}/${query}`);
    // The app reads its chunks over the network in real time; our clock only moves when we say so.
    for (let i = 0; i < 40; i++) {
      await page.waitForTimeout(150);
      await recorder.frame(3, { silent: true });
      if (recorder.app && await recorder.app.locator("textarea").count().catch(() => 0)) break;
    }
    await recorder.settle(1.5);
  }
  const started = Date.now();
  try {
    await scene(recorder);
  } finally {
    encoder.stdin.end();
    await encoded.catch((error) => problems.push(String(error)));
    await browser.close();
  }
  const report = { name, fps, frames: recorder.frames, seconds: recorder.seconds, beats: recorder.beats, problems, missed: recorder.missed, tookSeconds: Math.round((Date.now() - started) / 1000) };
  writeFileSync(join(outDir, `${name}.json`), JSON.stringify(report, null, 2));
  console.log(`${name}: ${recorder.frames} frames, ${recorder.seconds.toFixed(1)} s of video in ${report.tookSeconds} s${problems.length ? `, ${problems.length} page errors: ${problems.slice(0, 3).join(" | ")}` : ""}${recorder.missed.length ? `, ${recorder.missed.length} missed` : ""}`);
  return report;
}
