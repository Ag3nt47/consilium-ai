// A choice between options that are scored on what matters. The person may give each criterion
// another weight, sees the order change, and chooses.

/** Each option with its score from 0 to 10 under `weights`, best first. Equal scores keep their order. */
export function ranked(data, weights = Object.fromEntries(data.criteria.map((one) => [one.id, one.weight]))) {
  const total = data.criteria.reduce((sum, { id }) => sum + weights[id], 0);
  return data.options.map((option) => ({ option, score: total ? data.criteria.reduce((sum, { id }) => sum + weights[id] * option.scores[id], 0) / total : 0 })).sort((a, b) => b.score - a.score);
}

export const decision = {
  type: "decision",
  guidance: `"decision": weigh options against criteria: {"question":"Which store?","criteria":[{"id":"cost","label":"Cost","weight":3}],"options":[{"id":"a","label":"SQLite","note":"No server","scores":{"cost":9}}]}. weight 0 to 10, every option scored 0 to 10 on every criterion, higher is better (so a low price scores high). At most 8 of each. The human can change the weights; "choose" returns option and weights. Use it when the choice is theirs and more than one thing matters.`,
  example: {
    question: "Where should the notes be kept?", criteria: [{ id: "cost", label: "Low cost", weight: 3 }, { id: "speed", label: "Speed", weight: 5 }],
    options: [{ id: "file", label: "A file", note: "Nothing to run", scores: { cost: 10, speed: 4 } }, { id: "db", label: "A database", scores: { cost: 6, speed: 9 } }],
  },
  refused: { question: "Which?", criteria: [{ id: "cost", label: "Cost", weight: 3 }], options: [{ id: "a", label: "A", scores: {} }, { id: "b", label: "B", scores: { cost: 1 } }] },
  make: ({ isObject, line, number, bad, idList }) => ({
    label: "Decision",
    actions: { choose: { once: true } },
    check(data) {
      const question = line(data.question, 300);
      if (!question) return bad("A decision needs its question.");
      const criteria = idList(data.criteria, 8, "criterion", (raw, id) => {
        const label = line(raw.label, 60), weight = number(raw.weight ?? 5);
        return !label ? "Each criterion needs a label." : weight === null || weight < 0 || weight > 10 ? "A weight is a number from 0 to 10." : { id, label, weight };
      });
      if (!criteria.ok) return criteria;
      const options = idList(data.options, 8, "option", (raw, id) => {
        const label = line(raw.label, 80), scores = {};
        if (!label) return "Each option needs a label.";
        for (const one of criteria.list) {
          const score = number(isObject(raw.scores) && Object.hasOwn(raw.scores, one.id) ? raw.scores[one.id] : null);
          if (score === null || score < 0 || score > 10) return `The option ${id} needs a score from 0 to 10 for ${one.id}.`;
          scores[one.id] = score;
        }
        return { id, label, note: line(raw.note, 200), scores };
      });
      if (!options.ok) return options;
      if (options.list.length < 2) return bad("A decision needs at least two options.");
      return { ok: true, data: { question, criteria: criteria.list, options: options.list } };
    },
    text: (data) => [data.question, ...ranked(data).map(({ option, score }) => `${option.label}: ${score.toFixed(1)} of 10${option.note ? `. ${option.note}` : ""}`)],
  }),
};
