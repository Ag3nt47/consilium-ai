// A card while an AI is still writing it: the part that has arrived is closed as if it were the
// end, and read by the same check as a finished card. What does not pass is not drawn yet.
import { fencedBlocks } from "../../commands.ts";
import { isWidgetLanguage, parseWidget, WIDGET_TYPES } from "../../genui.mjs";

/** Kinds that load a map or a 3D library, or are one long script: they are drawn when finished. */
const LATER = new Set(["model", "film", "drawings", "anime", "map", "diagram", "dashboard"]);
/** How far back a cut is looked for. The last item is often half there, the one before it whole. */
const TRIES = 14;

/** The text of each card in a draft, in the order they stand. */
export const cardsBeingWritten = (text) => fencedBlocks(text).filter((fence) => isWidgetLanguage(fence.lang)).map((fence) => fence.code);

/** Unfinished JSON closed at its end and at the last places where something was whole, best first. */
export function closings(source) {
  // Keep offsets only. Copying the stack at every cut costs quadratic work on nested drafts.
  const cuts = new Array(TRIES), open = [];
  let count = 0, quoted = false, escaped = false;
  for (let at = 0; at < source.length; at += 1) {
    const letter = source[at];
    if (quoted) {
      if (escaped) escaped = false;
      else if (letter === "\\") escaped = true;
      else if (letter === '"') quoted = false;
      continue;
    }
    if (letter === '"') { quoted = true; continue; }
    if (letter === "{" || letter === "[") open.push(letter === "{" ? "}" : "]");
    else if (letter === "}" || letter === "]") { if (open.pop() !== letter) return []; }
    else if (letter !== ",") continue;
    cuts[count++ % TRIES] = at;
  }
  let suffix = open.reverse().join("");
  // An escape or a surrogate that is half there would spoil the text it stands in.
  const end = quoted ? source.replace(/\\(?:u[0-9a-f]{0,3})?$/i, "").replace(/[\ud800-\udbff]$/, "") + '"' : source;
  const result = [end + suffix];
  // Undo each delimiter to recover exactly the suffix that applied at the previous cut.
  for (let i = count - 1; i >= Math.max(0, count - TRIES); i--) {
    const at = cuts[i % TRIES], letter = source[at];
    result.push(source.slice(0, letter === "," ? at : at + 1) + suffix);
    if (letter === "{" || letter === "[") suffix = suffix.slice(1);
    else if (letter !== ",") suffix = letter + suffix;
  }
  return result;
}

/** The card as far as it is written, as the source of a card that is still arriving, or null. */
export function grownCard(source) {
  if (!source.trim().startsWith("{")) return null;
  let previous;
  for (const text of closings(source)) {
    // A closing bracket and the following comma often produce the same candidate.
    if (text === previous) continue;
    previous = text;
    let raw;
    try { raw = JSON.parse(text); } catch { continue; }
    if (!raw || typeof raw !== "object" || LATER.has(raw.type) || !raw.data) continue;
    // Avoid a second JSON round trip for huge rejected tables. The row count is only a
    // performance hint. The shared validator decides, and every success still goes through parseWidget.
    if (raw.type === "table" && Array.isArray(raw.data.rows) && raw.data.rows.length > 300
        && !WIDGET_TYPES.table.check(raw.data).ok) continue;
    // The parts an AI writes last are filled in, so that the ones before them can be seen.
    let whole;
    try {
      whole = JSON.stringify({ ...raw, version: raw.version ?? 1, source_run_id: raw.source_run_id ?? "draft", lifecycle_state: "partial" });
    } catch { return null; } // A deeply nested draft can exceed the serializer's stack.
    if (parseWidget(whole).ok) return whole;
  }
  return null;
}
