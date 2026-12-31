// Rebuilding a screen from a picture: what the AI is asked, and what may run of what it answers.

/** Nothing the page loads or runs: no script, no network, no form. Its own styles and drawings show. */
const LOCK = "default-src 'none'; img-src data: blob:; style-src 'unsafe-inline'; font-src data:; script-src 'none'; connect-src 'none'; frame-src 'none'; object-src 'none'; form-action 'none'; base-uri 'none'";
/** The page as it is shown beside the picture. The lock comes first, so nothing before it can load. */
export function lockedPage(html) {
  return `<!doctype html><html><head><meta http-equiv="Content-Security-Policy" content="${LOCK}"><meta name="referrer" content="no-referrer"></head>${html.replace(/^\s*<!doctype[^>]*>/i, "")}</html>`;
}

/** The request that goes with the picture. */
export function buildRequest({ width, height, scale, notes }) {
  const across = Math.round(width / scale), down = Math.round(height / scale);
  return [
    `Rebuild the screen in the attached picture as one web page. The picture is ${width} by ${height} pixels${scale > 1 ? `, taken at ${scale} times the size` : ""}, so the page has to look right at ${across} by ${down} CSS pixels.`,
    "Look at the picture itself first: its columns, spacing, type sizes, weights, colours, borders and corner sizes. Then write the page.",
    "Give one complete ```html document with its styles inside. Use no script, no outside file, no web font and no picture address: draw icons as inline SVG and put a plain box of the same size where a photo is. Use real elements for what they are (nav, button, label with input, headings in order), so it works with the keyboard and a screen reader. Copy the visible text exactly, and mark any you cannot read.",
    "If you cannot open the picture, say so and write no page.",
    notes.trim() && `Also: ${notes.trim()}`,
  ].filter(Boolean).join("\n\n");
}

const WAY = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
/** The place for the next mark after an arrow key: a small step, or a large one with Shift. Null for
 *  another key. */
export function moved(spot, key, far) {
  const way = WAY[key], step = far ? 0.1 : 0.01, within = (at) => Math.min(1, Math.max(0, Math.round(at * 100) / 100));
  return way ? { x: within(spot.x + way[0] * step), y: within(spot.y + way[1] * step) } : null;
}

/** The corrections, each with its place on the page. */
export function fixRequest(marks, { width, height, scale }) {
  const list = marks.filter((mark) => mark.text.trim()).map((mark, at) => `${at + 1}. At ${Math.round(mark.x * width / scale)}, ${Math.round(mark.y * height / scale)}: ${mark.text.trim().replace(/\s+/g, " ")}`);
  if (!list.length) return "";
  return `I laid your page over the picture. These places differ, counted in CSS pixels from the top left of the ${Math.round(width / scale)} by ${Math.round(height / scale)} page:\n${list.join("\n")}\n\nLook at the picture again at these places, correct them, leave the rest as it is, and give the whole \`\`\`html document again.`;
}

const BLOCK = /^[ \t]*(`{3,})html[^\n]*\n([\s\S]*?)\n[ \t]*\1[ \t]*$/gm;
/** The pictures of a conversation, newest first, each with the whole pages an AI answered after it. */
export function screens(events) {
  const found = [];
  for (const event of events) {
    if (event.kind !== "message") continue;
    if (event.sender === "human") {
      for (const picture of event.attachments ?? []) if (picture.kind === "image") found.push({ picture, pages: [] });
      continue;
    }
    const last = found.at(-1);
    if (!last) continue;
    for (const [, , html] of event.text.matchAll(BLOCK)) if (/<(?:html|body|main|style)\b/i.test(html)) last.pages.push({ id: `${event.id}#${last.pages.length}`, who: event.sender, html });
  }
  return found.reverse();
}
