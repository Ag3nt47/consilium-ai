// Council messages sent from the update button's hover menu.

/** Whether `child` is `parent` or inside it (either path separator, case kept). */
export function folderContains(parent, child) {
  if (!parent || !child) return false;
  const norm = (p) => p.replace(/\\/g, "/").replace(/\/+$/, "");
  const a = norm(parent);
  const b = norm(child);
  return b === a || b.startsWith(`${a}/`);
}

/** "Project focus" message for one or several chosen projects. */
export function focusPrompt(picks) {
  const list = picks.map((p) => `${p.label} (${p.path})`).join("; ");
  return picks.length === 1
    ? `Project focus: work only on ${list} until I say otherwise. Read its open PRs, failing checks and task board items first, then carry on with what matters most there.`
    : `Project focus: work only on these ${picks.length} projects until I say otherwise: ${list}. Split them among the council by remaining plan usage, claim each with a TASK: line, and work in worktrees.`;
}

/** "Update All" message naming every discovered GitHub project. */
export function updateAllPrompt(root, projects) {
  const list = projects.map((p) => `- ${p.github} (${p.path})`).join("\n");
  return `Update All: review each of these ${projects.length} GitHub projects in ${root} for dependency and toolchain updates, bug fixes, performance improvements and security patches (advisories, Dependabot and CodeQL alerts, failing checks). Skip projects I've put on hold.\n${list}\nReply first with one short plan: findings per project and owners, split by remaining plan usage, claimed with TASK: lines. Then work in worktrees, open one PR per project with one named reviewer, and merge only after checks pass. Nothing is installed, merged or published without passing checks and the usual approvals.`;
}
