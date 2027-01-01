// These are suggestions for an editable draft. A new mission must prove every condition again.
// Never forward command text, old approvals, file contents, model prose or the old transcript.
export function sameProjectChats(list, current, workspace) {
  if (!workspace?.trim()) return [];
  const eligible = list.filter((c) => c.mirrored_at == null && c.workspace === workspace);
  return eligible.some((c) => c.id === current) ? eligible : [];
}

const marker = "\n\n[Consilium checkpoint]\n";

export function handoffDraft(mission) {
  if (!["stopped", "gaps"].includes(mission.state) || mission.undone) return null;
  const report = mission.report;
  const evidence = [];
  for (const [i, text] of mission.done_when.entries()) {
    const checked = report?.conditions[i];
    if (checked?.text === text && ["command", "file"].includes(checked.proof.kind)) evidence.push(i + 1);
  }
  const guidance = "Inspect current files first. Keep valid work, recheck every condition and complete the gaps. Do not repeat external actions or assume prior approvals.";
  const absent = "No saved report. Recheck all conditions.";
  // Keep the original goal across handoffs. Remove only the exact suffix generated here.
  const at = mission.goal.lastIndexOf(marker);
  const [previous, end, ...extra] = at < 0 ? [] : mission.goal.slice(at + marker.length).split("\n");
  const generated = previous === absent || /^Previous evidence for conditions (?:none|\d+(?:, \d+)*)\. Files changed: \d+\. Failed commands: \d+\.$/.test(previous ?? "");
  const goal = generated && end === guidance && !extra.length ? mission.goal.slice(0, at) : mission.goal;
  const summary = report
    ? `Previous evidence for conditions ${evidence.join(", ") || "none"}. Files changed: ${report.files}. Failed commands: ${report.commands_failed}.`
    : absent;
  const draft = goal + marker + summary + "\n" + guidance;
  // A goal at the engine limit is kept verbatim. Never cut a condition or project constraint.
  const fits = [...draft].length <= 4000;
  return {
    goal: fits ? draft : goal, conditions: mission.done_when.map((text, i) => `${i + 1}. ${text}`).join("\n"),
    evidence, summary, fits,
  };
}
