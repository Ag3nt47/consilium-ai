/** One Explainability row per AI: a reported plan shows its task and percentage once;
 *  otherwise the live activity label and detail show, with no percentage.
 *  `colorLabel` is always the activity label, so row colors follow the activity, not the task text. */
export function explainabilityRow(task, percent, activity, fallback) {
  const planned = typeof percent === "number" && Boolean(task);
  const activityLabel = activity?.label || fallback;
  return {
    label: planned ? task : activityLabel,
    colorLabel: activityLabel,
    percent: planned ? percent : null,
    detail: planned ? undefined : activity?.detail || undefined,
  };
}
/** A window of at most `cap` rows starting at `start`, wrapping around, so every row gets shown in turn. */
export function cycleWindow(rows, start, cap = 3) {
  if (rows.length <= cap) return rows;
  const first = ((start % rows.length) + rows.length) % rows.length;
  return Array.from({ length: cap }, (_, i) => rows[(first + i) % rows.length]);
}

export const EXPLAINABILITY_MAX_FEED_ROWS = 40;

const PLACEHOLDER_LABELS = new Set(["Thinking", "Working", "Waiting for task details"]);

export function explainabilityDescription(row) {
  return row.detail ? `${row.label} · ${row.detail}` : row.label;
}

function isPlaceholderRow(row) {
  return row.percent == null && !row.detail && PLACEHOLDER_LABELS.has(row.label);
}

/** Empty rolling Explainability feed state for one active turn. */
export function createExplainabilityFeed() {
  return { entries: [], seq: 0 };
}

/**
 * Appends new AI task explainability entries at the bottom of the rolling feed while updating
 * unchanged descriptions (such as percentage ticks) in place, so the 3-line viewport scrolls up
 * whenever a new explainability line is written.
 */
export function nextExplainabilityFeed(state, rows, active, maxRows = EXPLAINABILITY_MAX_FEED_ROWS) {
  if (!active) {
    return state.entries.length === 0 ? state : createExplainabilityFeed();
  }
  const entries = state.entries.slice();
  let seq = state.seq;
  let changed = false;

  for (const row of rows) {
    const description = explainabilityDescription(row);
    let lastIdx = -1;
    for (let i = entries.length - 1; i >= 0; i--) {
      if (entries[i].key === row.key) {
        lastIdx = i;
        break;
      }
    }
    if (lastIdx === -1) {
      entries.push({ ...row, entryKey: `${row.key}#${seq++}`, description });
      changed = true;
      continue;
    }
    const prev = entries[lastIdx];
    if (prev.description === description) {
      if (
        prev.percent !== row.percent
        || prev.name !== row.name
        || prev.nameColor !== row.nameColor
        || prev.kind !== row.kind
        || prev.colorLabel !== row.colorLabel
        || prev.group?.color !== row.group?.color
      ) {
        entries[lastIdx] = { ...row, entryKey: prev.entryKey, description };
        changed = true;
      }
      continue;
    }
    if (isPlaceholderRow(prev) && !isPlaceholderRow(row)) {
      entries.splice(lastIdx, 1);
    }
    entries.push({ ...row, entryKey: `${row.key}#${seq++}`, description });
    changed = true;
  }

  if (!changed) return state;
  const bounded = entries.length > maxRows ? entries.slice(entries.length - maxRows) : entries;
  return { entries: bounded, seq };
}