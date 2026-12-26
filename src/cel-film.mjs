// Plays drawings (cel-draw.mjs) as a 2D film: which drawing stands where, which cel each part
// shows, where the camera looks and what is said, all worked out from checked data and a time.
// Characters move on twos, the camera moves on every frame, as in hand-drawn animation. The
// stage is 1920 by 1080 whatever size the picture is drawn at.
import { shotAt, valueAt } from "./film-plan.mjs";
import { drawDrawing } from "./cel-draw.mjs";

export const STAGE = [1920, 1080];
const clamp = (value, low = 0, high = 1) => Math.min(high, Math.max(low, value));
const jitter = (n) => { const x = Math.sin(n * 91.17 + 7.3) * 24634.6345; return (x - Math.floor(x)) * 2 - 1; };
const ease = (t) => t * t * (3 - 2 * t);
/** How a movement is timed between two keys: `hold` waits and jumps, `out` arrives softly, `in` gathers speed, `pop` overshoots and settles. */
const TIMING = { even: (t) => t, soft: ease, out: (t) => 1 - (1 - t) ** 3, in: (t) => t ** 3, hold: () => 0, pop: (t) => 1 + 2.7 * (t - 1) ** 3 + 1.7 * (t - 1) ** 2 };

function keyed(keys, at, timing) {
  if (timing === "even") return valueAt(keys, at);
  if (at <= keys[0][0]) return keys[0].slice(1);
  for (let index = 1; index < keys.length; index += 1) {
    const from = keys[index - 1], to = keys[index];
    if (at >= to[0]) continue;
    const t = TIMING[timing]((at - from[0]) / (to[0] - from[0]));
    return from.slice(1).map((value, n) => value + (to[n + 1] - value) * t);
  }
  return keys[keys.length - 1].slice(1);
}

/** The line being spoken at a moment of a shot, and how open the mouth is. `voices` holds each recording's loudness, 30 to the second. */
export function speechAt(shot, at, voices) {
  for (const say of shot.say) {
    const voice = voices?.get(say.id), seconds = voice?.seconds ?? say.seconds, into = at - say.at;
    if (into < 0 || into > seconds) continue;
    // Without its recording a line still moves the mouth, so the timing can be judged.
    if (!voice) return { say, open: 0.45 + 0.4 * jitter(Math.floor(into * 9)) };
    return { say, open: voice.loud[Math.min(voice.loud.length - 1, Math.floor(into * 30))] ?? 0 };
  }
  return null;
}

/** What one layer's drawing shows at a moment. */
export function poseAt(layer, at, speech) {
  // Without a prototype, a part may have any name, also one every object already has.
  const cels = Object.create(null), parts = Object.create(null);
  for (const [when, part, cel] of layer.cels) if (when <= at + 1e-6) cels[part] = cel;
  for (const [part, move] of Object.entries(layer.moves)) {
    const [x, y, turn, sx, sy] = keyed(move.keys, at, move.timing);
    parts[part] = { x, y, turn, sx, sy };
  }
  if (layer.blink && cels[layer.blink.part] === undefined) {
    const beat = (at + layer.blink.offset) % layer.blink.every;
    if (beat < 0.13) cels[layer.blink.part] = layer.blink.cel;
  }
  if (layer.talk && speech?.say.by === layer.id) {
    // Three mouth shapes chosen by how loud the voice is, as a mouth is animated by ear.
    const [shut, small, wide] = layer.talk.cels;
    cels[layer.talk.part] = speech.open > 0.55 ? wide : speech.open > 0.16 ? small : shut;
  }
  return { cels, parts, wind: layer.wind };
}

const TWOS = 15;
/**
 * Draws one moment. `sheets` maps a sheet's name to its checked data; `lay` draws the effects
 * that lie over the picture; `look` is given for a pencil version.
 */
export function drawFilm(pen, width, height, film, sheets, time, { voices, lay, look, words = true, subtitle } = {}) {
  const now = shotAt(film, time);
  if (!now) return;
  const { shot, at } = now, scale = height / STAGE[1], held = Math.floor(at * TWOS + 1e-6) / TWOS;
  const [cx, cy, zoom, tilt] = keyed(shot.camera.keys, at, shot.camera.timing);
  let sx = 0, sy = 0;
  for (const [from, seconds, amount] of shot.camera.shake) {
    if (at < from || at > from + seconds) continue;
    const left = 1 - (at - from) / seconds, n = Math.floor(at * 30);
    sx += jitter(n) * amount * left; sy += jitter(n + 500) * amount * left;
  }
  pen.fillStyle = look?.pencil ? look.paper : shot.paper;
  pen.fillRect(0, 0, width, height);
  const speech = speechAt(shot, at, voices);
  const layer = (layer) => {
    const step = layer.smooth ? at : held;
    const [x, y, size, turn, alpha, stretch] = keyed(layer.keys, step, layer.timing);
    if (alpha <= 0 || size === 0) return;
    const sheet = sheets.get(layer.sheet), drawing = sheet?.drawings.find((each) => each.id === layer.drawing);
    if (!drawing) return;
    pen.save();
    if (layer.depth !== null) {
      // Far layers follow the camera less, as sheets of glass at different heights do.
      const near = layer.depth, z = 1 + (zoom - 1) * near;
      pen.translate(960 + sx * near, 540 + sy * near); pen.rotate((tilt * near * Math.PI) / 180); pen.scale(z, z);
      pen.translate(-960 - (cx - 960) * near, -540 - (cy - 540) * near);
    }
    pen.translate(x, y); pen.rotate((turn * Math.PI) / 180); pen.scale(size * layer.flip * (1 / Math.sqrt(stretch)), size * Math.sqrt(stretch));
    const origin = layer.origin ?? drawing.origin ?? [0, 0];
    pen.translate(-origin[0], -origin[1]);
    pen.globalAlpha = clamp(alpha);
    if (layer.blend) pen.globalCompositeOperation = layer.blend;
    drawDrawing(pen, sheet, drawing, poseAt(layer, step, speech), step + now.start, look);
    pen.restore();
  };
  // A layer marked `over` is drawn after the effects, so rain or speed lines never cross a caption.
  for (const over of [false, true]) {
    pen.save();
    pen.scale(width / STAGE[0], scale);
    for (const each of shot.layers) if (Boolean(each.over) === over && at >= each.from && at < each.until) layer(each);
    pen.restore();
    if (!over) lay?.(pen, width, height, shot, at);
  }
  if (words && speech?.say.en) (subtitle ?? drawSubtitle)(pen, width, height, speech.say.en);
}

/** A subtitle at the foot of the picture, on two lines when it is long. */
export function drawSubtitle(pen, width, height, text) {
  pen.save();
  pen.font = `600 ${height * 0.052}px Inter, "DejaVu Sans", sans-serif`;
  pen.textAlign = "center"; pen.lineJoin = "round"; pen.lineWidth = height * 0.012;
  pen.strokeStyle = "#120f22"; pen.fillStyle = "#ffffff";
  let rows = [text];
  const words = text.split(" ");
  if (words.length > 1 && pen.measureText(text).width > width * 0.8) {
    let least = Infinity;
    for (let index = 1; index < words.length; index += 1) {
      const halves = [words.slice(0, index).join(" "), words.slice(index).join(" ")];
      // The two lines are as even as they can be, and rather part where the sentence pauses.
      const long = Math.max(...halves.map((half) => pen.measureText(half).width)) - (/[!?.,]$/.test(words[index - 1]) ? width * 0.08 : 0);
      if (long < least) { least = long; rows = halves; }
    }
  }
  rows.forEach((row, index) => { const y = height * (0.925 - (rows.length - 1 - index) * 0.064); pen.strokeText(row, width / 2, y); pen.fillText(row, width / 2, y); });
  pen.restore();
}
