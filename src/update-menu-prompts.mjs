// Council messages sent from the update button's hover menu.

/** Whether `child` is `parent` or inside it (either path separator, case kept). */
export function folderContains(parent, child) {
  if (!parent || !child) return false;
  const norm = (p) => p.replace(/\\/g, "/").replace(/\/+$/, "");
  const a = norm(parent);
  const b = norm(child);
  return b === a || b.startsWith(`${a}/`);
}

/**
 * Folder a focus request must run in: the project itself for one pick, otherwise the deepest
 * folder holding every pick (never above `root`, which is used when they share nothing deeper).
 */
export function focusScope(picks, root) {
  const norm = (p) => p.replace(/\\/g, "/").replace(/\/+$/, "");
  if (picks.length === 1) return picks[0].path;
  const parts = picks.map((p) => norm(p.path).split("/"));
  const common = [];
  for (let i = 0; parts.every((x) => i < x.length && x[i] === parts[0][i]); i++) common.push(parts[0][i]);
  const shared = common.join("/");
  return shared && folderContains(root, shared) ? shared : root;
}

/** "Project focus" message for one or several chosen projects. */
export function focusPrompt(picks) {
  const list = picks.map((p) => projectReference(p.label, p.path)).join("; ");
  if (picks.some((p) => !p.path)) {
    return `Project focus: review only these projects until I say otherwise: ${list}. For repositories without a checkout, use GitHub to review open pull requests, checks and issues. Summarize any proposed work before making changes.`;
  }
  return picks.length === 1
    ? `Project focus: work only on ${list} until I say otherwise. Read its open PRs, failing checks and task board items first, then carry on with what matters most there.`
    : `Project focus: work only on these ${picks.length} projects until I say otherwise: ${list}. Split them among the council by remaining plan usage, claim each with a TASK: line, and work in worktrees.`;
}

/** "Update All" message naming every discovered GitHub project. */
export function updateAllPrompt(root, projects) {
  const list = projects.map((p) => `- ${projectReference(p.github, p.path)}`).join("\n");
  return `Update All: review each of these ${projects.length} GitHub projects from my account for dependency and toolchain updates, bug fixes, performance improvements and security advisories. Skip projects I've put on hold.${root ? ` Local project folder: ${root}.` : ""}\n${list}\nUse GitHub to review repositories without a checkout. Report findings per project and propose owners. Follow the usual approvals before installing, merging or publishing changes.`;
}

function projectReference(label, path) {
  return `${label} (${path ?? `https://github.com/${label}`})`;
}
