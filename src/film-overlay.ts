// What is laid over a film's picture: subtitles, speech bubbles and titles, the lines of speed
// and shock, weather in the air, flashes and fades. All of it is drawn here from a name and a
// few numbers, at any size, and is the same each time a moment is drawn.
import type { FilmData, FilmEffect, FilmSay, FilmShot } from "./genui.mjs";

type Pen = CanvasRenderingContext2D;
/** The colour of the paper a sketch is drawn on. */
export const paper = "#f5f1e8";
const FONT = 'Inter, "Segoe UI", system-ui, -apple-system, "Helvetica Neue", sans-serif';

const scatter = (n: number) => { const x = Math.sin(n * 12.9898 + 4.1414) * 43758.5453; return x - Math.floor(x); };
const clamp = (value: number, low = 0, high = 1) => Math.min(high, Math.max(low, value));
const rgba = (hex: string, alpha: number) => `rgba(${[1, 3, 5].map((at) => parseInt(hex.slice(at, at + 2), 16)).join()},${alpha})`;

/** A thin wedge from a wide end to a point, the way a pen draws a line of speed. */
function wedge(pen: Pen, x: number, y: number, tx: number, ty: number, thick: number) {
  const dx = tx - x, dy = ty - y, length = Math.hypot(dx, dy) || 1, nx = (-dy / length) * thick, ny = (dx / length) * thick;
  pen.moveTo(x + nx, y + ny);
  pen.lineTo(tx, ty);
  pen.lineTo(x - nx, y - ny);
  pen.closePath();
}

function focusLines(pen: Pen, width: number, height: number, effect: FilmEffect, beat: number, colour: string, strength: number) {
  const cx = width * effect.x, cy = height * effect.y, far = Math.hypot(width, height);
  const count = Math.round(50 + 110 * effect.amount);
  pen.fillStyle = colour;
  pen.beginPath();
  for (let n = 0; n < count; n += 1) {
    const seed = n + beat * 37.7, angle = ((n + scatter(seed)) / count) * Math.PI * 2;
    // The clear middle is an oval as wide as the picture is.
    const clear = height * (0.62 - 0.2 * strength + 0.2 * scatter(seed * 1.3));
    const ex = cx + Math.cos(angle) * clear * 1.35, ey = cy + Math.sin(angle) * clear;
    wedge(pen, cx + Math.cos(angle) * far, cy + Math.sin(angle) * far, ex, ey, height * (0.002 + 0.011 * scatter(seed * 2.1)) * (0.5 + strength));
  }
  pen.fill();
}

function speedLines(pen: Pen, width: number, height: number, effect: FilmEffect, beat: number) {
  const angle = (effect.angle * Math.PI) / 180, far = Math.hypot(width, height);
  pen.save();
  pen.translate(width / 2, height / 2);
  pen.rotate(angle);
  pen.fillStyle = rgba(effect.color || "#ffffff", 0.8);
  pen.beginPath();
  const count = Math.round(16 + 60 * effect.amount);
  for (let n = 0; n < count; n += 1) {
    const seed = n + beat * 19.3, side = scatter(seed) < 0.5 ? -1 : 1;
    // Fewer across the middle, where the character is.
    const y = side * (0.12 + 0.88 * scatter(seed * 1.7) ** 0.7) * (far / 2) * 0.72, x = (scatter(seed * 2.3) - 0.5) * far, long = far * (0.12 + 0.4 * scatter(seed * 3.1));
    const thick = height * (0.0008 + 0.0035 * scatter(seed * 4.7));
    wedge(pen, x, y, x + long, y, thick);
    wedge(pen, x, y, x - long * 0.3, y, thick);
  }
  pen.fill();
  pen.restore();
}

function weather(pen: Pen, width: number, height: number, effect: FilmEffect, at: number) {
  const { kind } = effect;
  const count = Math.round((kind === "rain" ? 260 : kind === "snow" ? 130 : 60) * (0.15 + effect.amount));
  const colour = effect.color || { petals: "#ffc2d4", snow: "#ffffff", rain: "#cfe0ff", sparkles: "#ffe9a8" }[kind as "petals"] || "#ffffff";
  for (let n = 0; n < count; n += 1) {
    // Three depths: the nearest is large, quick and out of focus.
    const near = scatter(n * 5.1), depth = 0.35 + near * near * 1.15;
    const px = scatter(n * 1.9), py = scatter(n * 2.7), own = scatter(n * 3.3);
    if (kind === "rain") {
      const fall = (py + at * (1.9 + depth)) % 1.2, x = ((px * 1.3 - fall * 0.16) % 1.3) * width, y = (fall - 0.1) * height, long = height * 0.07 * depth;
      pen.strokeStyle = rgba(colour, 0.16 + 0.26 * near);
      pen.lineWidth = height * 0.0014 * depth;
      pen.beginPath(); pen.moveTo(x, y); pen.lineTo(x - long * 0.16, y + long); pen.stroke();
      continue;
    }
    if (kind === "sparkles") {
      const x = px * width + Math.sin(at * 0.6 + n) * width * 0.012, y = (((py - at * 0.035 * depth) % 1) + 1) % 1 * height;
      const shine = Math.max(0, Math.sin(at * (1.4 + own * 2.2) + own * 20)) ** 2, r = height * 0.011 * depth * shine;
      if (r < 0.4) continue;
      const glow = pen.createRadialGradient(x, y, 0, x, y, r * 2.6);
      glow.addColorStop(0, rgba(colour, 0.75 * shine)); glow.addColorStop(1, rgba(colour, 0));
      pen.fillStyle = glow;
      pen.fillRect(x - r * 3, y - r * 3, r * 6, r * 6);
      pen.fillStyle = "rgba(255,255,255,0.95)";
      pen.beginPath();
      for (let p = 0; p < 8; p += 1) { const reach = p % 2 ? r * 0.2 : r * 1.25; pen.lineTo(x + Math.cos((p * Math.PI) / 4) * reach * (p % 4 === 0 ? 0.7 : 1), y + Math.sin((p * Math.PI) / 4) * reach); }
      pen.fill();
      continue;
    }
    const speed = (kind === "snow" ? 0.07 : 0.11) * depth;
    const fall = (py + at * speed) % 1.1, sway = Math.sin(at * (0.8 + own) + own * 9) * 0.03;
    const x = ((((px + sway + at * 0.05 * depth) % 1.1) + 1.1) % 1.1 - 0.05) * width, y = (fall - 0.05) * height;
    pen.fillStyle = rgba(colour, kind === "snow" ? 0.5 + 0.4 * near : 0.85);
    if (kind === "snow") { pen.beginPath(); pen.arc(x, y, height * 0.0042 * depth, 0, 7); pen.fill(); continue; }
    pen.save();
    pen.translate(x, y);
    pen.rotate(at * (0.7 + own * 1.6) + own * 6);
    pen.scale(1, 0.35 + 0.65 * Math.abs(Math.sin(at * (1.1 + own) + own * 12)));
    const r = height * 0.0105 * depth;
    pen.beginPath(); pen.moveTo(0, -r); pen.bezierCurveTo(r * 1.1, -r * 0.9, r * 0.9, r * 0.7, 0, r); pen.bezierCurveTo(-r * 0.9, r * 0.7, -r * 1.1, -r * 0.9, 0, -r); pen.fill();
    pen.restore();
  }
}

/** Everything drawn over the picture that is not words. */
export function layEffects(pen: Pen, width: number, height: number, shot: FilmShot, at: number) {
  for (const effect of shot.effects) {
    const into = at - effect.at;
    if (into < 0 || (into > effect.seconds && effect.kind !== "fade")) continue;
    const share = clamp(into / effect.seconds), beat = Math.floor(into * 12);
    pen.save();
    if (effect.kind === "focus") focusLines(pen, width, height, effect, beat, rgba(effect.color || "#ffffff", 0.85), 0.55 + 0.45 * effect.amount);
    else if (effect.kind === "speed") speedLines(pen, width, height, effect, beat);
    else if (effect.kind === "flash") { pen.fillStyle = rgba(effect.color || "#fffdf2", (1 - share) ** 1.6); pen.fillRect(0, 0, width, height); }
    else if (effect.kind === "fade") { pen.fillStyle = rgba(effect.color || "#04050c", share); pen.fillRect(0, 0, width, height); }
    else if (effect.kind === "impact") {
      // An impact frame: for a moment the picture is only ink on paper, light and dark changing places on each drawing.
      pen.globalCompositeOperation = "saturation"; pen.fillStyle = "#808080"; pen.fillRect(0, 0, width, height);
      pen.globalCompositeOperation = "color-dodge"; pen.fillStyle = "#9a9a9a"; pen.fillRect(0, 0, width, height);
      if (beat % 2 === 0) { pen.globalCompositeOperation = "difference"; pen.fillStyle = "#ffffff"; pen.fillRect(0, 0, width, height); }
      pen.globalCompositeOperation = "source-over";
      focusLines(pen, width, height, effect, beat, beat % 2 ? "#ffffff" : "#05060c", 1);
    } else weather(pen, width, height, effect, at);
    pen.restore();
  }
}

function wrap(pen: Pen, text: string, most: number): string[] {
  const lines: string[] = [];
  let line = "";
  for (const word of text.split(" ")) {
    const longer = line ? `${line} ${word}` : word;
    if (line && pen.measureText(longer).width > most) { lines.push(line); line = word; } else line = longer;
  }
  if (line) lines.push(line);
  if (lines.length === 2) {
    // Two lines of about the same length read more easily than a long one and a scrap.
    const words = text.split(" ");
    let best = lines, gap = Infinity;
    for (let at = 1; at < words.length; at += 1) {
      const pair = [words.slice(0, at).join(" "), words.slice(at).join(" ")], [a, b] = pair.map((part) => pen.measureText(part).width);
      if (Math.max(a, b) <= most && Math.abs(a - b) < gap) { gap = Math.abs(a - b); best = pair; }
    }
    return best;
  }
  return lines;
}

function subtitle(pen: Pen, width: number, height: number, say: FilmSay, name: string, colour: string, fade: number) {
  const size = height * 0.046, caption = say.as === "caption";
  pen.globalAlpha = fade;
  pen.textAlign = "center"; pen.textBaseline = "alphabetic"; pen.lineJoin = "round";
  pen.font = `${caption ? "italic 500" : "600"} ${size}px ${FONT}`;
  const lines = wrap(pen, say.text, width * 0.76);
  const bottom = height * 0.935;
  lines.forEach((line, index) => {
    const y = bottom - (lines.length - 1 - index) * size * 1.28;
    pen.strokeStyle = "rgba(8,8,24,0.88)"; pen.lineWidth = size * 0.2;
    pen.strokeText(line, width / 2, y);
    pen.fillStyle = "#ffffff";
    pen.fillText(line, width / 2, y);
  });
  if (name && !caption) {
    pen.font = `700 ${size * 0.6}px ${FONT}`;
    const y = bottom - lines.length * size * 1.28 + size * 0.1;
    pen.strokeStyle = "rgba(8,8,24,0.88)"; pen.lineWidth = size * 0.16;
    pen.strokeText(name, width / 2, y);
    pen.fillStyle = colour;
    pen.fillText(name, width / 2, y);
  }
}

const sides = new WeakMap<FilmSay, number>();
function bubble(pen: Pen, width: number, height: number, say: FilmSay, head: [number, number] | null, into: number, fade: number) {
  const size = height * 0.044;
  pen.font = `700 ${size}px ${FONT}`;
  pen.textAlign = "center"; pen.textBaseline = "middle";
  const lines = wrap(pen, say.text, width * 0.26);
  const wide = Math.max(...lines.map((line) => pen.measureText(line).width)) / 2 + size * 1.1, tall = (lines.length * size * 1.2) / 2 + size * 0.72;
  const [hx, hy] = head ? [head[0] * width, head[1] * height] : [width / 2, height];
  // It stays on the side it opened on, however the speaker or the camera moves.
  if (into < 0.05 || !sides.has(say)) sides.set(say, hx > width * 0.56 ? -1 : 1);
  const side = sides.get(say) ?? 1;
  const x = clamp(hx + side * (wide + width * 0.12), wide + width * 0.03, width - wide - width * 0.03), y = clamp(hy - height * 0.12, tall + height * 0.05, height * 0.72);
  const pop = into < 0.16 ? 0.7 + 0.36 * (into / 0.16) : into < 0.24 ? 1.06 - 0.06 * ((into - 0.16) / 0.08) : 1;
  pen.globalAlpha = fade;
  pen.translate(x, y); pen.scale(pop, pop);
  pen.beginPath();
  pen.ellipse(0, 0, wide, tall, 0, 0, Math.PI * 2);
  const angle = Math.atan2(hy - y, hx - x), reach = Math.hypot(hx - x, hy - y) * 0.52;
  const tail = new Path2D();
  tail.moveTo(Math.cos(angle - 0.22) * wide * 0.92, Math.sin(angle - 0.22) * tall * 0.92);
  tail.lineTo(Math.cos(angle) * Math.max(reach, Math.min(wide, tall) * 1.3), Math.sin(angle) * Math.max(reach, Math.min(wide, tall) * 1.3));
  tail.lineTo(Math.cos(angle + 0.22) * wide * 0.92, Math.sin(angle + 0.22) * tall * 0.92);
  pen.lineWidth = height * 0.0045; pen.strokeStyle = "#151425"; pen.lineJoin = "round";
  pen.fillStyle = "#ffffff";
  pen.fill(); pen.stroke(); pen.fill(tail); pen.stroke(tail);
  pen.beginPath(); pen.ellipse(0, 0, wide - pen.lineWidth / 2, tall - pen.lineWidth / 2, 0, 0, Math.PI * 2); pen.fill();
  pen.fillStyle = "#151425";
  lines.forEach((line, index) => pen.fillText(line, 0, (index - (lines.length - 1) / 2) * size * 1.2));
}

function title(pen: Pen, width: number, height: number, say: FilmSay, colour: string, into: number, fade: number) {
  const [main, under] = say.text.split(" | ");
  let size = height * 0.105;
  const spaced = (text: string) => [...text.toUpperCase()].join("\u2009");
  pen.textAlign = "center"; pen.textBaseline = "middle"; pen.lineJoin = "round";
  pen.font = `800 ${size}px ${FONT}`;
  const words = spaced(main), wide = pen.measureText(words).width;
  if (wide > width * 0.84) { size *= (width * 0.84) / wide; pen.font = `800 ${size}px ${FONT}`; }
  const y = height * 0.47, open = clamp(into / 0.7), reach = Math.min(width * 0.42, pen.measureText(words).width / 2) * (1 - (1 - open) ** 3);
  pen.globalAlpha = fade;
  pen.fillStyle = colour;
  for (const at of [-0.82, 0.82]) pen.fillRect(width / 2 - reach, y + at * size - height * 0.0012, reach * 2, height * 0.0024);
  pen.shadowColor = "rgba(6,8,30,0.75)"; pen.shadowBlur = size * 0.3;
  pen.fillStyle = "#ffffff";
  pen.fillText(words, width / 2, y);
  if (under) { pen.font = `500 ${size * 0.34}px ${FONT}`; pen.fillText(under, width / 2, y + size * 1.24); }
}

/** The words of a moment: who says what, as a subtitle or in a bubble, and the film's titles. */
export function layWords(pen: Pen, width: number, height: number, film: FilmData, shot: FilmShot, at: number, headOf: (who: string) => [number, number] | null) {
  for (const say of shot.say) {
    const into = at - say.at;
    if (into < 0 || into > say.seconds) continue;
    const slow = say.as === "title" ? 0.5 : 0.1;
    const fade = clamp(into / slow) * clamp((say.seconds - into) / slow);
    const who = film.cast.find((member) => member.id === say.who);
    pen.save();
    if (say.as === "bubble") bubble(pen, width, height, say, say.who ? headOf(say.who) : null, into, fade);
    else if (say.as === "title") title(pen, width, height, say, who?.color || "#ffd98a", into, fade);
    else subtitle(pen, width, height, say, who?.name ?? "", who?.color || "#ffd98a", fade);
    pen.restore();
  }
}
