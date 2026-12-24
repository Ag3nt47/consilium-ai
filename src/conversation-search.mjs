// Search across every conversation: the words of a query and how a result is highlighted.
//
// The search itself runs in the backend (`src-tauri/src/search.rs`). This file splits a query
// the same way so the words found can be marked in a result, and searches the demo's
// conversations in a browser, where there is no backend. Keep the two in step.

/** Shortest query that is searched. */
export const MIN_QUERY = 2;
const MAX_QUERY = 200;
const MAX_TERMS = 8;
const PER_CONVERSATION = 4;
const MAX_SHOWN = 80;
const SNIPPET = 180;
const LEAD = 50;

function foldChar(c) {
  if (c.codePointAt(0) < 128) return c.toLowerCase();
  const lower = c.toLowerCase();
  const first = String.fromCodePoint(lower.codePointAt(0));
  return first.codePointAt(0) < 128 ? c : first;
}

/** Folded for comparison, one character for one character. */
export function fold(text) {
  let out = "";
  for (const c of String(text)) out += foldChar(c);
  return out;
}

/** The words of a query, folded, without repeats. Empty when there is too little to search for. */
export function searchTerms(query) {
  const cut = Array.from(String(query ?? "")).slice(0, MAX_QUERY).join("");
  if (Array.from(cut.trim()).length < MIN_QUERY) return [];
  const out = [];
  for (const word of cut.split(/\s+/).filter(Boolean)) {
    const folded = fold(word);
    if (!out.includes(folded)) out.push(folded);
    if (out.length === MAX_TERMS) break;
  }
  return out;
}

/**
 * A snippet cut into runs, the words found marked. Overlapping words are one run.
 * @returns {{ text: string, hit: boolean }[]}
 */
export function highlightParts(text, terms) {
  const chars = Array.from(String(text ?? ""));
  const folded = chars.map(foldChar);
  const marked = new Array(chars.length).fill(false);
  for (const term of terms) {
    const want = Array.from(term);
    if (!want.length) continue;
    for (let i = 0; i + want.length <= folded.length; i += 1) {
      let same = true;
      for (let j = 0; j < want.length; j += 1) {
        if (folded[i + j] !== want[j]) { same = false; break; }
      }
      if (same) for (let j = 0; j < want.length; j += 1) marked[i + j] = true;
    }
  }
  const parts = [];
  for (let i = 0; i < chars.length; i += 1) {
    const last = parts[parts.length - 1];
    if (last && last.hit === marked[i]) last.text += chars[i];
    else parts.push({ text: chars[i], hit: marked[i] });
  }
  return parts;
}

function snippet(text, terms) {
  const chars = Array.from(text);
  const folded = chars.map(foldChar).join("");
  let first = -1;
  for (const term of terms) {
    const at = folded.indexOf(term);
    if (at >= 0 && (first < 0 || at < first)) first = at;
  }
  const at = first < 0 ? 0 : Array.from(folded.slice(0, first)).length;
  let start = Math.max(0, at - LEAD);
  if (start > 0) {
    const space = chars.slice(start, at).findIndex((c) => /\s/.test(c));
    if (space >= 0) start += space + 1;
  }
  const end = Math.min(chars.length, start + SNIPPET);
  const body = chars.slice(start, end).join("").replace(/[\s\u0000-\u001f]+/g, " ").trim();
  return `${start > 0 ? "…" : ""}${body}${end < chars.length ? "…" : ""}`;
}

/**
 * The backend's search over conversations already in memory (the demo). Same shape of answer.
 * @param {{ id: string, title: string, updated: number }[]} conversations newest first
 * @param {(id: string) => { id: string, sender: string, ts: number, kind: string, text: string }[]} eventsOf
 */
export function searchLoaded(conversations, eventsOf, query) {
  const terms = searchTerms(query);
  const outcome = { groups: [], messages: 0, partial: false };
  if (!terms.length) return outcome;
  const holds = (text) => { const f = fold(text); return terms.every((term) => f.includes(term)); };
  let shown = 0;
  for (const meta of conversations) {
    const title_match = holds(meta.title);
    const found = eventsOf(meta.id).filter((event) => event.kind === "message" && event.text && holds(event.text));
    if (!found.length && !title_match) continue;
    outcome.messages += found.length;
    const room = Math.min(PER_CONVERSATION, Math.max(0, MAX_SHOWN - shown));
    const hits = found.slice().reverse().slice(0, room)
      .map((event) => ({ event: event.id, sender: event.sender, ts: event.ts, snippet: snippet(event.text, terms) }));
    shown += hits.length;
    outcome.groups.push({ conversation: meta.id, title: meta.title, updated: meta.updated, title_match, total: found.length, hits });
  }
  return outcome;
}

/** The results as one list a keyboard can walk: a conversation row, then its messages. */
export function flatResults(outcome) {
  const rows = [];
  for (const group of outcome?.groups ?? []) {
    rows.push({ kind: "conversation", conversation: group.conversation, event: null });
    for (const hit of group.hits) rows.push({ kind: "message", conversation: group.conversation, event: hit.event });
  }
  return rows;
}

/** "3 messages in 2 conversations", in plain words. */
export function searchSummary(outcome) {
  const groups = outcome?.groups?.length ?? 0;
  const messages = outcome?.messages ?? 0;
  if (!groups) return "Nothing found";
  const shown = outcome.groups.reduce((sum, group) => sum + group.hits.length, 0);
  const m = `${messages} message${messages === 1 ? "" : "s"}`;
  const c = `${groups} conversation${groups === 1 ? "" : "s"}`;
  const base = messages ? `${m} in ${c}` : `${c} by title`;
  const more = messages > shown ? `, newest ${shown} shown` : "";
  return `${base}${more}${outcome.partial ? ". Not every conversation was read in time; add a word to narrow it" : ""}`;
}

/** The id of a message's element in the chat, so a result can be scrolled to. */
export function messageElementId(eventId) {
  return `msg-${eventId}`;
}
