// The Explainability box: a short feed of what the working AIs do. What changed last is typed in at
// the bottom and older lines move up; the box is never taller than FEED_LINES lines.

export const FEED_LINES = 3;

const says = (line) => (line.detail ? `${line.label} · ${line.detail}` : line.label);

/** A feed with nothing in it. `last` is what each working AI was last heard doing. */
export const emptyFeed = Object.freeze({ rows: [], last: {}, count: 0 });

/**
 * The feed after the working AIs reported `lines` (one each, with a `key`). An AI doing something
 * new adds a row; a percentage that moves changes its row in place. The same feed comes back when
 * nothing changed. One row more than is shown is kept, so that it can be seen moving out.
 */
export function nextFeed(feed, lines) {
  const last = {};
  let { rows, count } = feed;
  const fresh = [];
  for (const line of lines) {
    const text = says(line);
    last[line.key] = text;
    if (feed.last[line.key] !== text) { fresh.push({ ...line, text }); continue; }
    const at = rows.findLastIndex((row) => row.key === line.key);
    if (at >= 0 && rows[at].percent !== line.percent) rows = rows.map((row, i) => (i === at ? { ...row, percent: line.percent } : row));
  }
  // Changes that arrive together are told in the order they happened.
  fresh.sort((a, b) => (a.at ?? 0) - (b.at ?? 0));
  if (fresh.length) rows = [...rows, ...fresh.map((row) => ({ ...row, id: count++ }))].slice(-(FEED_LINES + 1));
  const same = rows === feed.rows && Object.keys(feed.last).length === lines.length;
  return same ? feed : { rows, last, count };
}

/** Whether a row still says what its AI is doing, not what it did before. */
export const isCurrent = (feed, row) => feed.last[row.key] === row.text
  && feed.rows.findLast((other) => other.key === row.key) === row;
