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