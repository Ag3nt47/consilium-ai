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

// These checks predate the follow-up table and can overlap the blueprints.
// Stable names keep existing board links intact when sections are reordered.
const reviewNames = new Map([
  ["Local AI: focus, toolkit, scout and care", "Local AI"],
  ["Rule books for local AIs", "Rule books"],
  ["Maintenance review for 0.4.2 (2026-12-26)", "Maintenance 0.4.2"],
  ["Bug and performance review (2026-12-19)", "Review 2026-12-19"],
  ["Bug and performance review (2026-12-25)", "Review 2026-12-25"],
  ["Reliability and portability added during the upgrade", "Reliability"],
  ["Local AIs, the left menu and linked computers for 0.4.3 (2026-12-26)", "Review 0.4.3"],
]);

export function parseUpgradeReviews(ledger) {
  return parseSections(ledger, true);
}

export function parseUpgradeProgress(ledger) {
  return parseSections(ledger, false);
}

function parseSections(ledger, reviews) {
  const documents = new Map();
  let document;

  for (const line of ledger.split(/\r?\n/)) {
    if (line.startsWith("## ")) {
      const title = line.slice(3).trim();
      const review = reviews && reviewNames.get(title);
      const heading = reviews ? (review && [line, review, title]) : /^## Document (\d+): (.+)$/.exec(line);
      document = heading ? { title: heading[2], done: 0, total: 0, active: 0, excluded: 0, remaining: [] } : undefined;
      if (heading) {
        if (documents.has(heading[1])) throw new Error(`Repeated document number ${heading[1]}`);
        documents.set(heading[1], document);
      }
    }
    if (!document || !line.startsWith("|")) continue;
    const [, item, status] = line.split("|", 3).map((cell) => cell.trim());
    if (status === "Status" || (reviews && status === "State") || /^:?-+:?$/.test(status)) continue;
    if (status === "⛔" || (reviews && status === "Retired")) {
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
  if (!reviews && requiredNumbers.some((number) => !documents.has(number))) {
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
  const source = /^\d+$/.test(number) ? `Doc ${number}` : number;
  const label = `Consilium · ${source} · ${title.trim().replace(/\s+/g, " ")}`;
  if ([...label].length > 140) return null;
  return label;
}

// Native tasks.rs clean() trims backticks at the ends of the entire board title.
// Normalize for lookup only. Keep the ledger wording and the staged label intact.
function boardKey(title) {
  return title.replace(/^[\s`]+|[\s`]+$/g, "").replace(/\s+/g, " ").toLowerCase();
}

export function upgradeQueue(doc, board) {
  const existing = new Map(board.map((task) => [boardKey(task.title), task]));
  return doc.remaining.map(({ title, status }) => {
    const key = upgradeTaskTitle(doc.number, title);
    const task = (key && existing.get(boardKey(key))) || existing.get(boardKey(title));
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
