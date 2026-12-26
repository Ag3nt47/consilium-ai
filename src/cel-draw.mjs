// Draws flat 2D drawings the way cel animation is made: areas of flat colour with hard-edged
// shade held inside them, and ink lines that swell and taper like a pen's. A drawing is data
// checked by genui.mjs (`drawings`): curves, colours and joints. Nothing here reads a file or an
// address, and the same drawing at the same moment is always the same picture, at any size.

const TAU = Math.PI * 2;
const commands = /([MLCQZ])([^MLCQZ]*)/g;

/** A path's curves as straight runs, each `{ points: [x, y, …], closed }`, fine enough for the size it is drawn at. */
export function flatten(d, step = 7) {
  const runs = [];
  let run = null, x = 0, y = 0;
  for (const [, command, rest] of d.matchAll(commands)) {
    const n = rest.trim() ? rest.trim().split(/[\s,]+/).map(Number) : [];
    if (command === "M") { run = { points: [n[0], n[1]], closed: false }; runs.push(run); [x, y] = n; for (let i = 2; i < n.length; i += 2) { run.points.push(n[i], n[i + 1]); x = n[i]; y = n[i + 1]; } }
    else if (!run) continue;
    else if (command === "L") for (let i = 0; i < n.length; i += 2) { run.points.push(n[i], n[i + 1]); x = n[i]; y = n[i + 1]; }
    else if (command === "C" || command === "Q") {
      const size = command === "C" ? 6 : 4;
      for (let i = 0; i + size <= n.length; i += size) {
        const c = command === "C" ? n.slice(i, i + 6)
          : [x + (n[i] - x) * 2 / 3, y + (n[i + 1] - y) * 2 / 3, n[i + 2] + (n[i] - n[i + 2]) * 2 / 3, n[i + 3] + (n[i + 1] - n[i + 3]) * 2 / 3, n[i + 2], n[i + 3]];
        const long = Math.hypot(c[0] - x, c[1] - y) + Math.hypot(c[2] - c[0], c[3] - c[1]) + Math.hypot(c[4] - c[2], c[5] - c[3]);
        const parts = Math.max(3, Math.min(40, Math.ceil(long / step)));
        for (let k = 1; k <= parts; k += 1) {
          const t = k / parts, u = 1 - t;
          run.points.push(u * u * u * x + 3 * u * u * t * c[0] + 3 * u * t * t * c[2] + t * t * t * c[4], u * u * u * y + 3 * u * u * t * c[1] + 3 * u * t * t * c[3] + t * t * t * c[5]);
        }
        x = c[4]; y = c[5];
      }
    } else if (command === "Z") run.closed = true;
  }
  return runs;
}

/** The same line with points along its straight runs too: a pen thins between two points only if there is something between them. */
function divided(points, parts = 12) {
  const long = points.reduce((sum, point, i) => (i ? sum + Math.hypot(point[0] - points[i - 1][0], point[1] - points[i - 1][1]) : 0), 0) / parts;
  return points.flatMap((point, i) => {
    if (!i) return [point];
    const [x, y] = points[i - 1], steps = Math.max(1, Math.ceil(Math.hypot(point[0] - x, point[1] - y) / long - 1e-6));
    return Array.from({ length: steps }, (_, k) => [x + ((point[0] - x) * (k + 1)) / steps, y + ((point[1] - y) * (k + 1)) / steps]);
  });
}

/**
 * The area a pen covers along a path. An open line comes to a point at its ends as far as `taper`
 * says (0 to 1). A closed one is heavier on its lower right, where the shade falls.
 */
export function inkArea(d, width, taper) {
  let out = "";
  const f = (value) => value.toFixed(1);
  for (const { points, closed } of flatten(d)) {
    let p = [];
    for (let i = 0; i < points.length; i += 2) if (!p.length || Math.hypot(points[i] - p[p.length - 1][0], points[i + 1] - p[p.length - 1][1]) > 0.4) p.push([points[i], points[i + 1]]);
    if (closed && p.length > 2 && Math.hypot(p[0][0] - p[p.length - 1][0], p[0][1] - p[p.length - 1][1]) > 0.4) p.push([...p[0]]);
    if (p.length < 2) continue;
    if (!closed && taper) p = divided(p);
    const along = [0];
    for (let i = 1; i < p.length; i += 1) along.push(along[i - 1] + Math.hypot(p[i][0] - p[i - 1][0], p[i][1] - p[i - 1][1]));
    const total = along[along.length - 1], left = [], right = [], half = [];
    const turnAt = (i) => {
      const a = p[i ? i - 1 : p.length - 2], b = p[i], c = p[i < p.length - 1 ? i + 1 : 1];
      return Math.abs(Math.atan2((b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]), (b[0] - a[0]) * (c[0] - b[0]) + (b[1] - a[1]) * (c[1] - b[1])));
    };
    // A closed line thins toward its sharp corners, as a pen lifts at the end of a stroke.
    const sharp = closed ? along.filter((_, i) => turnAt(i) > 1.5) : [], reach = width * 5;
    const lift = (at) => sharp.reduce((least, corner) => Math.min(least, Math.abs(at - corner), total - Math.abs(at - corner)), reach) / reach;
    for (let i = 0; i < p.length; i += 1) {
      const before = p[i ? i - 1 : closed ? p.length - 2 : 0], after = p[i < p.length - 1 ? i + 1 : closed ? 1 : i];
      const dx = after[0] - before[0], dy = after[1] - before[1], long = Math.hypot(dx, dy) || 1, nx = -dy / long, ny = dx / long;
      let w = width / 2;
      if (closed) w *= (0.78 + 0.34 * Math.abs(nx * 0.45 + ny * 0.9)) * (0.45 + 0.55 * lift(along[i]));
      else {
        const t = along[i] / total, end = Math.min(t, 1 - t) * 2;
        w *= 1 - taper + taper * Math.sin(Math.min(1, end * 1.25) * Math.PI / 2);
      }
      half.push(w);
      left.push([p[i][0] + nx * w, p[i][1] + ny * w]); right.push([p[i][0] - nx * w, p[i][1] - ny * w]);
    }
    for (let i = 1; i < p.length; i += 1) out += `M${f(left[i - 1][0])} ${f(left[i - 1][1])}L${f(left[i][0])} ${f(left[i][1])}L${f(right[i][0])} ${f(right[i][1])}L${f(right[i - 1][0])} ${f(right[i - 1][1])}Z`;
    // A round nib where the line turns sharply, so a corner has no notch.
    for (let i = closed ? 0 : 1; i < p.length - 1; i += 1) {
      const turn = turnAt(i);
      if (turn < 0.35) continue;
      const r = half[i], b = p[i];
      if (turn > 1.2) {
        // A real corner ends in a point, as two pen strokes that cross do.
        const a = p[i ? i - 1 : p.length - 2], c = p[i + 1], unit = (x, y) => { const l = Math.hypot(x, y) || 1; return [x / l, y / l]; };
        const u = unit(b[0] - a[0], b[1] - a[1]), v = unit(b[0] - c[0], b[1] - c[1]), [dx, dy] = unit(u[0] + v[0], u[1] + v[1]), long = r * 2.2;
        out += `M${f(b[0] - dy * r)} ${f(b[1] + dx * r)}L${f(b[0] + dx * long)} ${f(b[1] + dy * long)}L${f(b[0] + dy * r)} ${f(b[1] - dx * r)}Z`;
        continue;
      }
      for (let k = 0; k <= 8; k += 1) out += `${k ? "L" : "M"}${f(b[0] + Math.cos(-k * TAU / 8) * r)} ${f(b[1] + Math.sin(-k * TAU / 8) * r)}`;
      out += "Z";
    }
  }
  return out;
}

const kept = new WeakMap();
const made = (shape) => {
  let found = kept.get(shape);
  if (!found) {
    found = { box: null, area: shape.d ? new Path2D(shape.d) : null, ink: shape.d && shape.ink ? new Path2D(inkArea(shape.d, shape.width, shape.taper)) : null,
      rims: (shape.d ? shape.rims ?? [] : []).map((rim) => [rim.ink, new Path2D(inkArea(shape.d, rim.width, 0))]) };
    kept.set(shape, found);
  }
  return found;
};
export const rgba = (hex, alpha) => `rgba(${parseInt(hex.slice(1, 3), 16)},${parseInt(hex.slice(3, 5), 16)},${parseInt(hex.slice(5, 7), 16)},${alpha})`;

function boxOf(shape) {
  const own = made(shape);
  if (own.box) return own.box;
  let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
  for (const { points } of flatten(shape.d, 30)) for (let i = 0; i < points.length; i += 2) { x0 = Math.min(x0, points[i]); x1 = Math.max(x1, points[i]); y0 = Math.min(y0, points[i + 1]); y1 = Math.max(y1, points[i + 1]); }
  own.box = [x0, y0, x1 - x0, y1 - y0];
  return own.box;
}

/** A colour of the sheet: a plain one, or one that runs across the shape. `from`, `to` and `radius` are shares of the shape's own size. */
function colourOf(pen, palette, name, shape) {
  const found = name[0] === "#" ? name : palette[name];
  if (!found) return "#ff00ff";
  if (typeof found === "string") return found;
  const [x, y, w, h] = boxOf(shape), at = ([px, py]) => [x + px * w, y + py * h], from = at(found.from), to = at(found.to ?? [0, 1]);
  const run = found.radius ? pen.createRadialGradient(...from, 0, ...from, Math.max(1, found.radius * Math.max(w, h))) : pen.createLinearGradient(...from, ...to);
  for (const [share, colour, alpha] of found.stops) run.addColorStop(share, alpha === undefined ? colour : rgba(colour, alpha));
  return run;
}

function shapeOn(pen, palette, shape, look) {
  const { area, ink, rims } = made(shape);
  pen.save();
  if (shape.alpha !== 1) pen.globalAlpha *= shape.alpha;
  if (shape.blend) pen.globalCompositeOperation = shape.blend;
  if (shape.soft) {
    // A soft dab: the airbrush of a painted sky, a blush or a glow.
    const { x, y, rx, ry, turn } = shape.soft, colour = colourOf(pen, palette, shape.fill);
    pen.translate(x, y); pen.rotate(turn * Math.PI / 180); pen.scale(rx, ry);
    const glow = pen.createRadialGradient(0, 0, 0, 0, 0, 1);
    for (const [at, a] of [[0, 1], [0.35, 0.8], [0.7, 0.28], [1, 0]]) glow.addColorStop(at, rgba(colour, a));
    pen.fillStyle = glow; pen.beginPath(); pen.arc(0, 0, 1, 0, TAU); pen.fill();
    return pen.restore();
  }
  if (!look.pencil) for (const [colour, rim] of rims) { pen.fillStyle = colourOf(pen, palette, colour, shape); pen.fill(rim); pen.fill(area); }
  if (shape.fill && !look.pencil) { pen.fillStyle = colourOf(pen, palette, shape.fill, shape); pen.fill(area); }
  else if (shape.fill && shape.ink) { pen.fillStyle = look.paper; pen.fill(area); }
  if (shape.inside.length) {
    pen.save(); pen.clip(area);
    for (const each of shape.inside) shapeOn(pen, palette, each, look);
    pen.restore();
  }
  if (ink) { pen.fillStyle = look.pencil ? look.pencil : colourOf(pen, palette, shape.ink, shape); pen.fill(ink); }
  pen.restore();
}

const FINISHED = { pencil: null, paper: "#f5f1e8" };
/**
 * One drawing on a canvas, in the drawing's own coordinates. `pose` says, for this moment, which
 * cel each part shows and how each part is turned, moved and scaled; `at` moves what sways.
 */
export function drawDrawing(pen, sheet, drawing, pose = {}, at = 0, look = FINISHED) {
  const parts = new Map(drawing.parts.map((part) => [part.id, part]));
  const place = (part) => {
    if (part.parent) place(parts.get(part.parent));
    const own = pose.parts?.[part.id], [px, py] = part.pivot;
    const sway = part.sway ? Math.sin((at / part.sway.seconds + part.sway.phase) * TAU) * part.sway.degrees * (pose.wind ?? 1) : 0;
    if (!own && !sway) return;
    pen.translate(px + (own?.x ?? 0), py + (own?.y ?? 0));
    pen.rotate(((own?.turn ?? 0) + sway) * Math.PI / 180);
    if (own) pen.scale(own.sx ?? 1, own.sy ?? 1);
    pen.translate(-px, -py);
  };
  for (const part of drawing.parts) {
    const cel = pose.cels?.[part.id] ?? part.shows, shapes = part.cels ? part.cels[cel] ?? [] : part.shapes;
    if (!shapes?.length || pose.parts?.[part.id]?.alpha === 0) continue;
    pen.save();
    place(part);
    if (pose.parts?.[part.id]?.alpha !== undefined) pen.globalAlpha *= pose.parts[part.id].alpha;
    for (const shape of shapes) shapeOn(pen, sheet.palette, shape, look);
    pen.restore();
  }
}
