// "Search by meaning": which results to show and the words for how far the index is.
//
// The search and the index are in the backend (`src-tauri/src/meaning.rs`). Nothing here makes a
// result look more certain than it is: there is always a closest message, so none is given a
// score, and the text says when the list may be missing some.

/** Results shown under the word matches. */
export const MEANING_SHOWN = 8;

const count = (n) => Number(n || 0).toLocaleString("en-US");
const messages = (n) => `${count(n)} message${n === 1 ? "" : "s"}`;

/** Megabytes, in the size people read on a disk. */
export function sizeWords(bytes) {
  const mb = Number(bytes || 0) / 1e6;
  return mb < 0.1 ? "less than 0.1 MB" : `${mb < 10 ? mb.toFixed(1) : Math.round(mb)} MB`;
}

/** The results worth a row: those the word matches above do not already show. */
export function similarHits(found, outcome) {
  const shown = new Set((outcome?.groups ?? []).flatMap((group) => group.hits.map((hit) => hit.event)));
  return (found?.hits ?? []).filter((hit) => !shown.has(hit.event)).slice(0, MEANING_SHOWN);
}

/** The similar messages as rows the keyboard walks after the word matches. */
export function similarRows(hits) {
  return hits.map((hit) => ({ kind: "message", conversation: hit.conversation, event: hit.event }));
}

/** Whether the search panel has anything to ask: on, with a model. */
export function canAsk(status) {
  return Boolean(status?.on && status.model);
}

// Skipped messages already count toward indexed. Other pieces of them can still match.
function indexLimits(status) {
  const parts = [];
  if (status.left_out > 0) parts.push(`The index is as large as it may get: the oldest ${messages(status.left_out)} are not in it.`);
  if (status.skipped > 0) parts.push(`The model skipped text in ${messages(status.skipped)}. Search by meaning may miss matches.`);
  return parts.join(" ");
}

/** What the list may be missing, or "" when everything is in the index. */
export function coverageNote(status) {
  // Just after a start there is an index to search before anyone has counted what it lacks.
  if (status?.phase === "reading" && status.total === 0) return "Consilium is still checking which messages are indexed, so this list may miss some.";
  if (!status || status.total === 0) return "";
  const waiting = status.total - status.left_out - status.indexed;
  const progress = waiting > 0 ? `${count(status.indexed)} of ${messages(status.total)} are indexed so far, so this list may miss some.` : "";
  return [progress, indexLimits(status)].filter(Boolean).join(" ");
}

/** One line for Settings on what the indexing is doing. */
export function progressText(status) {
  const phase = phaseText(status);
  if (!canAsk(status)) return phase;
  return [phase, indexLimits(status)].filter(Boolean).join(" ");
}

function phaseText(status) {
  const done = `${count(status.indexed)} of ${messages(status.total)} indexed`;
  switch (status.phase) {
    case "off": return "Off.";
    case "no_model": return "No model is chosen yet, so nothing is indexed and nothing is sent.";
    case "reading": return "Looking through your conversations…";
    case "indexing": return `Indexing your messages: ${count(status.indexed)} of ${count(status.total)} so far.`;
    case "waiting": return `${done}. Waiting for ${status.note || "this computer to be free"}.`;
    case "paused": return `Paused until you continue or Consilium restarts. ${done}.`;
    case "problem": return `${done}. It stopped and will try again by itself: ${status.note}`;
    default: return `Ready: ${done}, ${sizeWords(status.bytes)} on disk.`;
  }
}

/** The models found, those known to do this apart from those nobody could say about. */
export function modelChoices(found) {
  const choice = (model) => ({ ...model, key: `${model.server} ${model.model}` });
  return {
    known: found.filter((model) => model.known).map(choice),
    unsure: found.filter((model) => !model.known).map(choice),
  };
}
