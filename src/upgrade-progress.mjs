const taskStates = new Map([
  ["✅", "Verified"], ["🔨", "In progress"], ["🟡", "Partly verified"],
  ["⏭", "Next"], ["🕓", "Later"], ["⛔", "Excluded"],
]);

// Follow-ups sit outside the numbered blueprints. Show them without changing any
// document's denominator or interpreting the notes column as markup.
export function parseUpgradeFollowUps(ledger) {
  const tasks = [];
  let collecting = false;
  for (const line of ledger.split(/\r?\n/)) {
    if (line.startsWith("## ")) collecting = /^## Next steps found while building(?: |$)/.test(line);
    if (!collecting || !line.startsWith("|")) continue;
    const [, title, symbol] = line.split("|", 3).map((cell) => cell.trim());
    const status = taskStates.get(symbol);
    if (title && status) tasks.push({ title, status });
  }
  return tasks;
}

export function parseUpgradeProgress(ledger) {
  const documents = new Map();
  let document;

  for (const line of ledger.split(/\r?\n/)) {
    if (line.startsWith("## ")) {
      const heading = /^## Document (\d+): (.+)$/.exec(line);
      document = heading ? { title: heading[2], done: 0, total: 0, active: 0, excluded: 0, remaining: [] } : undefined;
      if (heading) {
        if (documents.has(heading[1])) throw new Error(`Repeated document number ${heading[1]}`);
        documents.set(heading[1], document);
      }
    }
    if (!document || !line.startsWith("|")) continue;
    const [, item, status] = line.split("|", 3).map((cell) => cell.trim());
    if (status === "Status" || /^:?-+:?$/.test(status)) continue;
    if (status === "⛔") {
      document.excluded++;
      continue;
    }
    if (!taskStates.has(status)) {
      throw new Error(`Unknown status for "${item}" in "${document.title}"`);
    }
    document.total++;
    if (status === "✅") document.done++;
    else document.remaining.push({ title: item, status: taskStates.get(status) });
    if (status === "🔨" || status === "🟡") document.active++;
  }

  const requiredNumbers = ["1", "2", "3", "4", "5", "6", "7"];
  if (requiredNumbers.some((number) => !documents.has(number))) {
    throw new Error("Expected required document sections 1 through 7.");
  }
  if ([...documents.values()].some(({ total }) => total === 0)) {
    throw new Error("Expected document sections with at least one feasible item each.");
  }
  return [...documents].map(([number, document]) => ({
    number,
    ...document,
    percentage: Math.round(100 * document.done / document.total),
    activePercentage: Math.round(100 * document.active / document.total),
  }));
}

// The shared board deduplicates on the normalized title (140 characters). Keep the
// source document stable even as individual rows move between verification states.
export function upgradeTaskTitle(number, title) {
  const label = `Consilium · Doc ${number} · ${title.trim().replace(/\s+/g, " ")}`;
  if ([...label].length > 140) return null;
  return label;
}

export function upgradeQueue(doc, board) {
  const existing = new Map(board.map((task) => [task.title.toLowerCase(), task]));
  return doc.remaining.map(({ title, status }) => {
    const key = upgradeTaskTitle(doc.number, title);
    const task = (key && existing.get(key.toLowerCase())) || existing.get(title.toLowerCase());
    return { title, status, key, task };
  });
}

export function upgradeTotals(documents) {
  const counts = { total: 0, verified: 0, partial: 0, building: 0, next: 0, later: 0 };
  for (const doc of documents) {
    counts.total += doc.total;
    counts.verified += doc.done;
    for (const item of doc.remaining) {
      if (item.status === "Partly verified") counts.partial++;
      if (item.status === "In progress") counts.building++;
      if (item.status === "Next") counts.next++;
      if (item.status === "Later") counts.later++;
    }
  }
  return counts;
}
