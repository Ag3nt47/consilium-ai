// A card while an AI is still writing it: the part that has arrived is closed as if it were the
// end, and read by the same check as a finished card. What does not pass is not drawn yet.
import { fencedBlocks } from "../../commands.ts";
import { isWidgetLanguage, parseWidget } from "../../genui.mjs";

/** Kinds that load a map or a 3D library, or are one long script: they are drawn when finished. */
const LATER = new Set(["model", "film", "drawings", "anime", "map", "diagram", "dashboard"]);
/** How far back a cut is looked for. The last item is often half there, the one before it whole. */
const TRIES = 14;

/** The text of each card in a draft, in the order they stand. */
export const cardsBeingWritten = (text) => fencedBlocks(text).filter((fence) => isWidgetLanguage(fence.lang)).map((fence) => fence.code);

/** Unfinished JSON closed at its end and at the last places where something was whole, best first. */
export function closings(source) {
  const cuts = [], open = [];
  let quoted = false, escaped = false;
  const closed = () => [...open].reverse().join("");
  for (let at = 0; at < source.length; at += 1) {
    const letter = source[at];
    if (quoted) {
      if (escaped) escaped = false;
      else if (letter === "\\") escaped = true;
      else if (letter === '"') quoted = false;
    } else if (letter === '"') quoted = true;
    else if (letter === "{" || letter === "[") { open.push(letter === "{" ? "}" : "]"); cuts.push(source.slice(0, at + 1) + closed()); }
    else if (letter === "}" || letter === "]") { if (open.pop() !== letter) return []; cuts.push(source.slice(0, at + 1) + closed()); }
    else if (letter === ",") cuts.push(source.slice(0, at) + closed());
    // Only the last few are ever tried, and a long card is read many times.
    if (cuts.length > 4 * TRIES) cuts.splice(0, cuts.length - TRIES);
  }
  // An escape or a surrogate that is half there would spoil the text it stands in.
  const end = quoted ? `${source.replace(/\\(?:u[0-9a-f]{0,3})?$/i, "").replace(/[\ud800-\udbff]$/, "")}"${closed()}` : source + closed();
  return [end, ...cuts.slice(-TRIES).reverse()];
}

/** The card as far as it is written, as the source of a card that is still arriving, or null. */
export function grownCard(source) {
  if (!source.trim().startsWith("{")) return null;
  for (const text of closings(source)) {
    let raw;
    try { raw = JSON.parse(text); } catch { continue; }
    if (!raw || typeof raw !== "object" || LATER.has(raw.type) || !raw.data) continue;
    // The parts an AI writes last are filled in, so that the ones before them can be seen.
    const whole = JSON.stringify({ ...raw, version: raw.version ?? 1, source_run_id: raw.source_run_id ?? "draft", lifecycle_state: "partial" });
    if (parseWidget(whole).ok) return whole;
  }
  return null;
}
