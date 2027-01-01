export const PLAYBACK_LIMIT = 500;
const clip = (text, limit) => text.length > limit
  ? text.slice(0, limit - 1).replace(/[\uD800-\uDBFF]$/, "") + "…" : text;

// Journal sequence records local arrival, while timestamps can be backdated during
// sync. Stable sort keeps multiple requests from a single event in their listed order.
export function capturePlayback(entries) {
  const ordered = entries.slice().sort((a, b) => a.seq - b.seq);
  return {
    total: ordered.length,
    rows: ordered.slice(-PLAYBACK_LIMIT).map(({ id, ts, kind, who, text }) => ({
      id, ts, kind, who: clip(who, 120), text: clip(text, 2000),
    })),
  };
}

// An arrival must not move the cursor. A removal must not leave an old entry visible.
export function stillVisible(snapshot, entries) {
  const live = new Set(entries.map(({ id }) => id));
  return snapshot.rows.every(({ id }) => live.has(id));
}

export function movePlayback(state, action, count) {
  const last = Math.max(0, count - 1);
  switch (action) {
    case "play": return { index: state.index, playing: state.index < last };
    case "pause": return { index: state.index, playing: false };
    case "reset": return { index: 0, playing: false };
    case "tick":
      if (!state.playing) return state;
      return { index: Math.min(last, state.index + 1), playing: state.index + 1 < last };
    default: return { index: Math.max(0, Math.min(last, action)), playing: false };
  }
}
