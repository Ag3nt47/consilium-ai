// Pure helpers for the update button's project workflows. Kept outside React so prompts and
// cross-platform workspace selection are covered by the fast Node test suite.

function parts(path) {
  const windows = /^[A-Za-z]:[\\/]/.test(path) || path.includes("\\");
  const separator = windows ? "\\" : "/";
  const normalized = path.replace(/[\\/]+$/, "");
  const prefix = windows
    ? (/^[A-Za-z]:/.exec(normalized)?.[0] ?? "")
    : normalized.startsWith("/") ? "/" : "";
  const rest = prefix === "/" ? normalized.slice(1) : normalized.slice(prefix.length).replace(/^[\\/]+/, "");
  return { windows, separator, prefix, segments: rest.split(/[\\/]+/).filter(Boolean) };
}

/** The narrowest folder that grants file access to every selected project. */
export function commonProjectRoot(paths) {
  const unique = [...new Set(paths.filter(Boolean))];
  if (!unique.length) return null;
  if (unique.length === 1) return unique[0];
  const parsed = unique.map(parts);
  const first = parsed[0];
  const same = (left, right) => first.windows ? left.toLowerCase() === right.toLowerCase() : left === right;
  if (parsed.some((path) => path.windows !== first.windows || !same(path.prefix, first.prefix))) return null;
  let count = first.segments.length;
  for (const path of parsed.slice(1)) {
    count = Math.min(count, path.segments.length);
    for (let index = 0; index < count; index += 1) {
      if (!same(path.segments[index], first.segments[index])) {
        count = index;
        break;
      }
    }
  }
  if (!count) return first.prefix || null;
  const joined = first.segments.slice(0, count).join(first.separator);
  if (first.prefix === "/") return `/${joined}`;
  return first.prefix ? `${first.prefix}${first.separator}${joined}` : joined;
}

function projectLines(projects) {
  const clean = (value) => String(value ?? "").replace(/[\r\n\t]+/g, " ").slice(0, 500);
  return projects.map((project) => {
    const remote = clean(project.github_remote);
    return `- ${clean(project.name)}: ${clean(project.path)}${remote ? ` (${remote})` : ""}`;
  }).join("\n");
}

/** A review request focuses the council; it does not pre-authorize installing or merging changes. */
export function projectUpdatePrompt(projects, all = false) {
  const scope = all
    ? `Review all ${projects.length} discovered GitHub projects`
    : `Focus this council on ${projects.length === 1 ? "this GitHub project" : `these ${projects.length} GitHub projects`}`;
  return [
    `${scope}:`,
    projectLines(projects),
    "For each project, inspect its current branch, open pull requests, CI, upstream releases, dependency advisories, and recent issue history. Identify useful upstream updates, bug fixes, performance enhancements, and security patches.",
    "Start with a concise findings table and a proposed task split. Do not install dependencies, modify files, merge, publish, or update an application until the normal council permission and review rules allow that action. Use isolated worktrees for concurrent code changes, preserve local work, and verify every change before proposing integration.",
  ].join("\n");
}
