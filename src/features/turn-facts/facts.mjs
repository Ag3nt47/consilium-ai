// Adds up the lines of the turn log for one table: a row for each AI.

/** `facts` as the engine gives them. A row counts answers, their tokens and the turns taken for another AI. */
export function factRows(facts, nameOf = (id) => id) {
  const rows = new Map();
  const row = (id) => {
    if (!rows.has(id)) rows.set(id, { id, name: nameOf(id), answers: 0, tokens: null, stoodIn: 0, failed: 0, last: null });
    return rows.get(id);
  };
  for (const { ts, kind, fields } of facts) {
    if (kind === "answer" && fields?.agent) {
      const mine = row(fields.agent);
      mine.answers += 1;
      mine.last = Math.max(mine.last ?? 0, ts);
      // An AI that reports no tokens keeps "not known": a zero would claim that it used none.
      const used = [fields.input_tokens, fields.output_tokens].filter((count) => typeof count === "number");
      if (used.length) mine.tokens = (mine.tokens ?? 0) + used.reduce((sum, count) => sum + count, 0);
    } else if (kind === "stand_in" && fields?.agent && fields.failed) {
      row(fields.agent).stoodIn += 1;
      row(fields.failed).failed += 1;
    }
  }
  return [...rows.values()];
}
