// What a rehearsal showed, in plain words.

const some = (count, one, many = `${one}s`) => `${count.toLocaleString("en-US")} ${count === 1 ? one : many}`;

export function size(bytes) {
  if (bytes < 1_000_000) return `${Math.max(1, Math.round(bytes / 1_000))} KB`;
  return bytes < 1_000_000_000 ? `${(bytes / 1_000_000).toFixed(1)} MB` : `${(bytes / 1_000_000_000).toFixed(2)} GB`;
}

export const ended = (ran) => (ran.code === null ? "stopped after 10 minutes" : ran.ok ? "passed" : `failed (exit ${ran.code})`);

/** The one sentence at the top. What went wrong comes before what went well.
 *  @returns {{ tone: string, badge: string, text: string }} */
export function outcome(report) {
  const { change, before, after, files, beyond, outside } = report;
  const count = files.length + beyond, changed = count ? `${some(count, "file")} came out different` : "No file came out different";
  if (outside.length) return { tone: "bad", badge: "Reached the real project", text: `While it ran, ${some(outside.length, "file")} of the real project changed: ${outside.slice(0, 4).join(", ")}${outside.length > 4 ? " and more" : ""}. The command got out of the copy, or something else was working there.` };
  if (!change.ok) return { tone: "bad", badge: "The change failed", text: `The change ${ended(change)}. ${changed}.` };
  if (before && after) {
    if (before.ok && !after.ok) return { tone: "bad", badge: "Breaks the check", text: `The check passed before the change and ${after.code === null ? "did not end" : "fails"} after it. ${changed}.` };
    if (!before.ok && after.ok) return { tone: "good", badge: "Repairs the check", text: `The check failed before the change and passes after it. ${changed}.` };
    if (!before.ok) return { tone: "warn", badge: "Check fails either way", text: `The check failed before the change too, so it says nothing about it. ${changed}.` };
    return { tone: "good", badge: "Check still passes", text: `The check passes before and after the change. ${changed}.` };
  }
  return { tone: count ? "info" : "plain", badge: count ? "Changed" : "No difference", text: `${changed}. No check was given, so whether the project still works is not known.` };
}

/** What the copy did not have, so nobody takes the result for more than it is. */
export function limits(report) {
  return [
    `The copy had ${some(report.copied, "file")}${report.history ? " and the Git history" : " and no Git history"}.`,
    report.links > 0 && `${some(report.links, "link")} ${report.links === 1 ? "was" : "were"} left out.`,
    report.ignored > 0 && `${some(report.ignored, "file or folder that Git ignores", "files or folders that Git ignores")} ${report.ignored === 1 ? "was" : "were"} made too.`,
    report.links_made > 0 && `The change made ${some(report.links_made, "link")}, which cannot be taken over from here.`,
    report.beyond > 0 && `${some(report.beyond, "more changed file is", "more changed files are")} not listed.`,
  ].filter(Boolean).join(" ");
}

const MARK = { added: "new", changed: "changed", removed: "deleted" };
/** The outcome for the message box, short enough to be read. The differences go along while they fit. */
export function reportText(report, most = 6_000) {
  const { badge, text } = outcome(report);
  const fence = (body, lang) => { const ticks = "`".repeat(Math.max(3, ...[...body.matchAll(/`{3,}/g)].map(([run]) => run.length + 1))); return `${ticks}${lang}\n${body.replace(/\n$/, "")}\n${ticks}`; };
  // Four ticks and "text": this is a quote of what ran, and must not become a command box again.
  const parts = [`I rehearsed this on a copy of the project: ${badge}. ${text}`, fence(report.code, "text")];
  if (report.check) parts.push(`Check: \`${report.check.replace(/\s+/g, " ")}\`${report.before ? `, before: ${ended(report.before)}` : ""}${report.after ? `, after: ${ended(report.after)}` : ""}.`);
  const failed = [report.change, report.after].find((ran) => ran && !ran.ok && ran.output.trim());
  if (failed) parts.push("Its last lines:", fence(failed.output.trim().slice(-1_500), "text"));
  if (report.files.length) parts.push(report.files.slice(0, 40).map((file) => `- ${file.path} (${MARK[file.kind]}, +${file.more} -${file.less})`).join("\n"));
  let room = most - parts.join("\n").length;
  for (const file of report.files) {
    if (!file.diff || file.diff.length + file.path.length + 40 > room) continue;
    room -= file.diff.length + file.path.length + 40;
    parts.push(`${file.path}:`, fence(file.diff, "text"));
  }
  if (!report.applied) parts.push("Nothing of this is in the project yet.");
  return `${parts.join("\n")}\n`;
}

/** The lines of a difference with their kind, for drawing. */
export const diffLines = (diff) => diff.replace(/\n$/, "").split("\n").map((text) => ({ text, kind: text.startsWith("@@") ? "place" : text.startsWith("+") ? "more" : text.startsWith("-") ? "less" : "same" }));
