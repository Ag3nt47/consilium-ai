// What a proof check found, in plain words and one tone each.

const COUNT = (count, one, many = `${one}s`) => `${count} ${count === 1 ? one : many}`;

/** @returns {{ tone: string, badge: string, text: string }} */
export function verdict(report) {
  const { theorems, checker } = report, name = checker.replace(/ Proof Assistant, version/, "");
  switch (report.verdict) {
    case "proved": return { tone: "good", badge: "Proved", text: `${name} accepts ${COUNT(theorems.length, "theorem")} with no gap and no added assumption.` };
    case "assumes": return { tone: "warn", badge: "Proved with assumptions", text: `${name} accepts the proof, but only if what it takes for granted is true. Read the list under each theorem.` };
    case "accepted": return { tone: "info", badge: "No named theorem", text: `${name} found no mistake. Without a theorem that has a name, there is nothing it can be asked about.` };
    case "unclear": return { tone: "warn", badge: "Not settled", text: `${name} found no mistake in the text, but for some theorem it did not say what the proof rests on.` };
    case "gap": return { tone: "bad", badge: "Not finished", text: "A proof has a gap that was left open, so nothing is proved by it." };
    case "failed": return { tone: "bad", badge: "Not proved", text: `${name} does not accept this text. The notes say where.` };
    case "outoftime": return { tone: "warn", badge: "Stopped after 2 minutes", text: "The check took too long, so there is no result. That says nothing about the proof." };
    default: return { tone: "off", badge: "Stopped", text: "The check was stopped, so there is no result." };
  }
}

export const theoremMark = {
  proved: ["good", "Proved"], assumes: ["warn", "With assumptions"], gap: ["bad", "Has a gap"], unclear: ["warn", "Not settled"],
};

/** The result for the message box: what the checker said, for the AI to go on from. */
export function reportText(report) {
  const { badge, text } = verdict(report);
  const theorems = report.theorems.map((one) => `- ${one.says || one.name}: ${theoremMark[one.verdict]?.[1] ?? one.verdict}${one.assumes.length ? ` (${one.assumes.join("; ")})` : ""}`);
  const notes = report.notes.map((note) => `- ${note.line ? `Line ${note.line}, ` : ""}${note.error ? "mistake" : "note"}: ${note.text.replace(/\s+/g, " ")}`);
  return [`I had the proof checked by ${report.checker}: ${badge}. ${text}`, ...theorems, ...(notes.length ? ["What it said:", ...notes] : [])].join("\n") + "\n";
}

/** The first line of a proof that says something, for the list. */
export function heading(text) {
  const lines = text.split("\n").map((line) => line.trim()).filter(Boolean);
  return (lines.find((line) => /^(?:private |protected |@\[[^\]]*\] )*(?:theorem|lemma|corollary|proposition|fact|remark|example|property)\b/i.test(line)) ?? lines.find((line) => !/^(?:import|open|From|Require|--|\/-|\(\*)/.test(line)) ?? lines[0] ?? "").slice(0, 140);
}
