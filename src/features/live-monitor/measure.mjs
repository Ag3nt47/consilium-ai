// What the live monitor measures from the signals the window gets anyway: when an AI began, when
// its first words came, how fast they come, and how long the answer took. Kept in memory only.
// Characters, not tokens: a draft is text, and no provider says how many tokens it holds.

/** Answers remembered for each AI, and how much of the newest writing the rate is taken over. */
export const KEEP = 20, RATE_MS = 4000;
const AIS = 40;

/** @returns a fresh record: AIs at work by "conversation agent", and the last answers of each AI */
export const fresh = () => ({ working: {}, answers: {} });
const key = (conversation, agent) => `${conversation} ${agent}`;
const without = (map, gone) => Object.fromEntries(Object.entries(map).filter(([name]) => !gone(name)));

/** The AIs a turn names have begun; one it no longer names has stopped without an answer. */
export function hearTurn(state, turn, now) {
  const names = turn.state === "running" ? turn.agents ?? (turn.agent ? [turn.agent] : []) : [];
  const at = new Set(names.map((agent) => key(turn.conversation, agent)));
  const working = without(state.working, (name) => name.startsWith(`${turn.conversation} `) && !at.has(name));
  for (const agent of names) working[key(turn.conversation, agent)] ??= { conversation: turn.conversation, agent, began: now, first: null, length: 0, marks: [] };
  return { ...state, working };
}

/** Text an AI has written so far. A shorter one than before is a new start, not a negative rate. */
export function hearDraft(state, draft, now) {
  const name = key(draft.conversation, draft.agent), was = state.working[name];
  if (!was || !draft.text) return state;
  const again = draft.text.length < was.length;
  const marks = [...(again ? [] : was.marks), [now, draft.text.length]].filter(([time]) => now - time <= RATE_MS).slice(-60);
  return { ...state, working: { ...state.working, [name]: { ...was, first: was.first ?? now, length: draft.text.length, marks } } };
}

/** A finished answer: not that an AI has read something, passed or failed. One whose beginning was not seen says nothing about time and is left out. */
export function hearAnswer(state, { conversation, sender, kind, via, source_event }, now) {
  // Only local turns start these timers. A linked computer can use the same AI in the same chat.
  if (via != null || source_event != null) return state;
  const name = key(conversation, sender), was = state.working[name];
  if (!was || kind !== "message") return state;
  const one = { at: now, first: was.first === null ? null : was.first - was.began, whole: now - was.began };
  const answers = { ...state.answers, [sender]: [...(state.answers[sender] ?? []), one].slice(-KEEP) };
  const names = Object.keys(answers);
  if (names.length > AIS) delete answers[names.sort((a, b) => answers[a].at(-1).at - answers[b].at(-1).at)[0]];
  // It may answer again in a later round of the same turn: then its time begins now.
  return { working: { ...state.working, [name]: { ...was, began: now, first: null, length: 0, marks: [] } }, answers };
}

/** Characters each second over the last few seconds, or null while there is too little to say. */
export function rate({ marks }, now) {
  const kept = marks.filter(([time]) => now - time <= RATE_MS);
  if (kept.length < 2) return null;
  const [from, start] = kept[0], [, end] = kept.at(-1);
  return now - from < 250 ? null : ((end - start) * 1000) / (now - from);
}

export function middle(numbers) {
  const sorted = numbers.filter((one) => one !== null).sort((a, b) => a - b), at = sorted.length >> 1;
  return !sorted.length ? null : sorted.length % 2 ? sorted[at] : (sorted[at - 1] + sorted[at]) / 2;
}

/** One line for each AI that answered: how many, the usual wait for its first words, the usual whole time and the slowest. */
export const summary = ({ answers }) => Object.entries(answers).map(([agent, list]) => ({
  agent, count: list.length, first: middle(list.map((one) => one.first)), whole: middle(list.map((one) => one.whole)), slowest: Math.max(...list.map((one) => one.whole)),
}));

/** The round-trip times seen for each computer, newest last, at most 60. A computer that is gone is forgotten. */
export const hearPeers = (seen, peers) => Object.fromEntries(peers.map((peer) => [peer.node_id, [...(seen[peer.node_id] ?? []), peer.connected ? peer.rtt_ms ?? null : null].slice(-60)]));

/** Milliseconds as a person reads them. */
export const time = (ms) => (ms === null ? "not known" : ms < 1000 ? `${Math.round(ms)} ms` : ms < 60_000 ? `${(ms / 1000).toFixed(1)} s` : `${Math.floor(ms / 60_000)} min ${Math.round((ms % 60_000) / 1000)} s`);
