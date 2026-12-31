// What is done to a picture of the screen before anyone sees it: cut, cover and mark. Every part
// is in the picture's own points, whatever size it is drawn at.

/** The part between two corners, inside a picture of `width` by `height`, in whole points. */
export function partOf(a, b, width, height) {
  const inside = (value, most) => Math.round(Math.min(Math.max(value, 0), most));
  const [left, right] = [inside(Math.min(a.x, b.x), width), inside(Math.max(a.x, b.x), width)];
  const [top, bottom] = [inside(Math.min(a.y, b.y), height), inside(Math.max(a.y, b.y), height)];
  return { x: left, y: top, width: right - left, height: bottom - top };
}

/** Moves a part with the arrow keys, or its far corner when `size` is set. It stays in the picture. */
export function nudge(part, key, size, width, height) {
  const step = Math.max(1, Math.round(Math.max(width, height) / 100));
  const [dx, dy] = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] }[key] ?? [0, 0];
  const fit = (value, low, high) => Math.min(Math.max(value, low), high);
  if (size) return { ...part, width: fit(part.width + dx, step, width - part.x), height: fit(part.height + dy, step, height - part.y) };
  return { ...part, x: fit(part.x + dx, 0, width - part.width), y: fit(part.y + dy, 0, height - part.height) };
}

/** Too small to have been meant: a click that moved a little. */
export const isSlip = (part) => part.width < 4 || part.height < 4;

/** What the edits come to: the cut that counts, and what is painted, in the order it was done. */
export function result(edits, width, height) {
  const cut = edits.filter((edit) => edit.kind === "cut").pop()?.part ?? { x: 0, y: 0, width, height };
  return { cut, painted: edits.filter((edit) => edit.kind !== "cut") };
}

/** Paints the finished picture. What is covered is gone from it, not only hidden. */
export function paint(context, image, edits, width, height) {
  const { cut, painted } = result(edits, width, height);
  context.drawImage(image, cut.x, cut.y, cut.width, cut.height, 0, 0, cut.width, cut.height);
  for (const { kind, part } of painted) {
    const at = [part.x - cut.x, part.y - cut.y, part.width, part.height];
    if (kind === "cover") { context.fillStyle = "#000"; context.fillRect(...at); }
    else { context.strokeStyle = "#ff2e4d"; context.lineWidth = Math.max(3, Math.round(Math.max(width, height) / 400)); context.strokeRect(...at); }
  }
}
