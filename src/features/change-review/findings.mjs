// What a review found, put into the words and the order in which the window shows it.

/** The most serious first. */
export const SEVERITIES = [
  { id: "serious", label: "Serious", tone: "bad" },
  { id: "warning", label: "Warning", tone: "warn" },
  { id: "note", label: "Note", tone: "info" },
];

const things = (count, one, many) => `${count} ${count === 1 ? one : many}`;

/** How many findings of each severity, without the ones that have none. */
export function counted(findings) {
  return SEVERITIES.map((severity) => ({ ...severity, count: findings.filter((finding) => finding.severity === severity.id).length })).filter((severity) => severity.count > 0);
}

/** One word and one tone for a review. A review that could not read everything is never "clean". */
export function verdict(review) {
  const worst = counted(review.findings)[0];
  if (worst) return { tone: worst.tone, text: worst.id === "serious" ? `${worst.count} serious` : things(worst.count, worst.id, `${worst.id}s`) };
  return review.problems.length ? { tone: "warn", text: "Not whole" } : { tone: "good", text: "Nothing found" };
}

export const place = (finding) => (finding.line > 0 ? `${finding.path}:${finding.line}` : finding.path);

export const what = (review) => (review.what === "commit" ? `Commit ${review.commit.slice(0, 8)}` : review.what === "open" ? "Not committed" : "Whole project");

export function size(review) {
  const files = things(review.files, "file", "files");
  return review.what === "whole" ? `${files}, ${things(review.added, "line", "lines")}` : `${files}, ${review.added} added, ${review.removed} taken out`;
}

/** What two AIs made of a change, in one sentence. `running` lists the reviews that are read now. */
export function reading(review, running) {
  const found = review.reading;
  if (running.includes(review.id)) return { tone: "busy", text: "Two AIs are reading this change." };
  if (!found) return null;
  // Marked as working and not running: Consilium was closed in the middle.
  if (found.state === "working") return { tone: "warn", text: "The reading was cut off. Start it again." };
  if (found.state === "failed") return { tone: "bad", text: found.why || "The reading did not finish." };
  if (!found.points.length) return { tone: "good", text: "The red reader found nothing to say." };
  const held = found.points.filter((point) => point.verdict === "confirmed").length;
  return { tone: held ? "warn" : "good", text: `${things(found.points.length, "point", "points")}, ${held === 0 ? "none confirmed" : `${held} confirmed`} by the blue reader.` };
}

/** What the tile says: the newest review of each project counts, and only what is worth a look. */
export function tileState(reviews) {
  const newest = new Map();
  for (const review of [...reviews].sort((a, b) => b.ts - a.ts)) if (!newest.has(review.project)) newest.set(review.project, review);
  const serious = [...newest.values()].reduce((sum, review) => sum + review.findings.filter((finding) => finding.severity === "serious").length, 0);
  return serious ? { kind: "needs", text: `${serious} serious` } : null;
}
