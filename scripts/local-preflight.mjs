import { spawnSync } from "node:child_process";
import { extname, isAbsolute, relative, resolve, sep } from "node:path";
import { existsSync, lstatSync, realpathSync, statSync } from "node:fs";
import { parseSource, readSource, supportedSourceExtensions } from "./parse-source.mjs";
import { programFault } from "./syntax-programs.mjs";
import { bracketFaults, textLanguage } from "./text-outline.mjs";

const MAX_FILES = 16;
const script = (path) => supportedSourceExtensions.has(extname(path).toLowerCase());
/** Every other language that can be checked here. Prose has no syntax to get wrong. */
const other = (path) => { const language = textLanguage(path); return Boolean(language) && language.name !== "Markdown"; };

// Launchers (including Git hooks) can export a different checkout and index.
// Let Git discover this worktree's own .git file from the working directory.
// Keep user configuration, discovery ceilings and the caller's environment intact.
const checkoutVars = new Set([
  "GIT_DIR", "GIT_WORK_TREE", "GIT_IMPLICIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_INDEX_FILE", "GIT_PREFIX",
  "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_SHALLOW_FILE", "GIT_GRAFT_FILE", "GIT_REPLACE_REF_BASE",
  // Discovery uses an attribute exclusion. Other checks pass literal names.
  "GIT_LITERAL_PATHSPECS", "GIT_GLOB_PATHSPECS", "GIT_NOGLOB_PATHSPECS", "GIT_ICASE_PATHSPECS",
]);
const gitEnv = Object.fromEntries(Object.entries(process.env).filter(([key]) => !checkoutVars.has(key.toUpperCase())));

function git(args) {
  return spawnSync("git", args, { env: gitEnv, encoding: "utf8", timeout: 10_000, maxBuffer: 64 * 1024 });
}

function stop(message) {
  console.error(message);
  process.exit(2);
}

function gitPaths(result) {
  if (result.status !== 0) stop("Git could not list the changed files in this worktree.");
  return result.stdout.split("\0").filter(Boolean);
}

// The index can remain unmerged after all markers disappear from the file.
// Check automatic scopes before filtering changed paths, and treat explicit
// names literally so checking item[1].sh does not inspect item1.sh.
function requireResolved(root, files) {
  const conflicts = git(["--literal-pathspecs", "-C", root, "ls-files", "--unmerged", "-z", "--", ...files]);
  if (conflicts.status !== 0) stop("Git could not check the selected scope for unresolved conflicts.");
  if (conflicts.stdout) stop("Resolve worktree conflicts in the selected scope before checking this task.");
}

function trackedFile(root, path) {
  // HEAD:path can also name an entire deleted directory or a submodule.
  const object = git(["-C", root, "cat-file", "-t", "HEAD:" + path.split(sep).join("/")]);
  return object.status === 0 && object.stdout.trim() === "blob";
}

function changedSources(root, diffBases) {
  // Git distinguishes a set attribute from one with the literal value "true".
  const scope = [".", ":(exclude,attr:linguist-generated)", ":(exclude,attr:linguist-generated=true)"];
  const tracked = diffBases.flatMap((base) => gitPaths(git([
    "-C", root, "diff", "--name-only", "--no-renames", "--no-ext-diff", "--no-textconv",
    "--diff-filter=ACMRT", "-z", ...base, "--", ...scope,
  ])));
  const untracked = gitPaths(git([
    "-C", root, "ls-files", "--others", "--exclude-standard", "-z", "--", ...scope,
  ]));
  return [...new Set([...tracked, ...untracked])]
    .filter((path) => script(path) || other(path))
    .map((path) => resolve(root, path))
    .filter((path) => {
      const entry = lstatSync(path, { throwIfNoEntry: false });
      // A changed source link is not a checked source. Do not follow it into
      // another checkout or silently certify an incomplete automatic scope.
      if (entry?.isSymbolicLink()) stop("Changed source scope contains a symbolic link. Review the link and pass regular files explicitly.");
      return entry?.isFile();
    });
}

const args = process.argv.slice(2);
const json = args[0] === "--json";
const selection = json ? args.slice(1) : args;
const since = selection[0] === "--since";
const auto = since || selection[0] === "--changed";
const explicitFiles = [...new Set(selection)];
if (!selection.length || (auto && selection.length !== (since ? 2 : 1)) || explicitFiles.length > MAX_FILES) {
  stop("Usage: node scripts/local-preflight.mjs [--json] (--changed | --since <full-commit> | <file> [up to 16 files])");
}

const rootResult = git(["rev-parse", "--show-toplevel"]);
if (rootResult.status !== 0) stop("Run preflight from a Git worktree.");

const root = realpathSync(rootResult.stdout.replace(/\r?\n$/, ""));
const outside = (path) => path === ".." || /^\.\.[\\/]/.test(path) || isAbsolute(path);
if (outside(relative(root, realpathSync(process.cwd())))) stop("Git selected a worktree outside the current folder.");
const head = git(["-C", root, "rev-parse", "--verify", "--quiet", "HEAD"]);
if (head.status !== 0 && head.status !== 1) stop("Git could not inspect HEAD.");
const checkedHead = head.stdout.trim();
const baseCommit = since ? selection[1].toLowerCase() : checkedHead;
if (since) {
  // Check the task's exact starting point. Branch names can move while the job runs.
  if (!checkedHead || !/^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(baseCommit) ||
      git(["-C", root, "rev-parse", "--verify", "--quiet", `${baseCommit}^{commit}`]).stdout?.trim() !== baseCommit ||
      git(["-C", root, "merge-base", "--is-ancestor", baseCommit, checkedHead]).status !== 0) {
    stop("Use the full commit ID where this task began. It must be an ancestor of the current HEAD.");
  }
}
if (auto) requireResolved(root, []);
const diffBases = head.status === 0 ? [[baseCommit]] : [["--cached"], []];
const files = auto ? changedSources(root, diffBases) : explicitFiles;
if (files.length > MAX_FILES) {
  stop(`Found ${files.length} changed source files. Pass up to ${MAX_FILES} files from the current task explicitly.`);
}
const paths = files.map((file) => {
  const absolute = resolve(file);
  const present = existsSync(absolute);
  // existsSync follows the final link. A missing or cyclic target does not
  // mean the tracked entry itself was deleted.
  if (!present && lstatSync(absolute, { throwIfNoEntry: false })?.isSymbolicLink()) {
    stop("Cannot resolve a symbolic link in the selected scope. Review the link and try again.");
  }
  const path = relative(root, present ? realpathSync(absolute) : absolute);
  if (!path || outside(path)) {
    stop("Every file must be inside the current Git worktree.");
  }
  if (present ? !statSync(absolute).isFile() : !trackedFile(root, path)) {
    stop(`Expected a worktree file or a tracked deletion: ${JSON.stringify(file)}`);
  }
  return { absolute, path };
});

const scope = paths.map(({ path }) => path);
if (!auto) {
  // An in-tree link can itself have a conflict independent of its target.
  const requested = paths.map(({ absolute }) => relative(root, absolute)).filter((path) => !outside(path));
  requireResolved(root, [...new Set([...scope, ...requested])]);
}
const patchDiagnostics = [];
function recordPatchFailure(result) {
  const lines = (result.stdout ?? "").split(/\r?\n/).filter((line) => !line.startsWith("+") && line.trim());
  patchDiagnostics.push(...(lines.length ? lines.slice(0, 6) : ["Git could not complete the patch check."]));
}
if (scope.length) {
  for (const base of diffBases) {
    const diff = git([
      "--literal-pathspecs", "-C", root, "-c", "core.whitespace=cr-at-eol", "diff",
      "--no-ext-diff", "--no-textconv", "--check", ...base, "--", ...scope,
    ]);
    if (diff.status !== 0) recordPatchFailure(diff);
  }
  const untracked = git(["--literal-pathspecs", "-C", root, "ls-files", "--others", "-z", "--", ...scope]);
  if (untracked.status !== 0) recordPatchFailure(untracked);
  for (const path of (untracked.stdout ?? "").split("\0").filter(Boolean)) {
    const result = git([
      "-C", root, "-c", "core.whitespace=cr-at-eol", "diff", "--no-index",
      "--no-ext-diff", "--no-textconv", "--check", "--", "/dev/null", `./${path}`,
    ]);
    // A no-index comparison returns 1 for a clean difference.
    if (result.status !== 0 && result.status !== 1) recordPatchFailure(result);
  }
}
const syntaxDiagnostics = [];
let checked = 0;
for (const { absolute, path } of paths) {
  if (!(script(path) || other(path)) || !existsSync(absolute)) continue;
  checked++;
  try {
    if (script(path)) { parseSource(absolute); continue; }
    const text = readSource(absolute), said = programFault(absolute, text);
    // The language's own program knows best; without one, only what cannot be meant is said.
    const wrong = said ?? bracketFaults(path, text)[0];
    if (wrong) throw new Error(`Parse error at ${wrong}`);
  } catch (error) {
    const diagnostic = error.message.split(/\r?\n/).find((line) => line.trim());
    syntaxDiagnostics.push({ path, message: (diagnostic ?? "Syntax check failed.").slice(0, 240) });
  }
}
if (since) {
  const finalHead = git(["-C", root, "rev-parse", "--verify", "--quiet", "HEAD"]);
  if (finalHead.status !== 0 || finalHead.stdout.trim() !== checkedHead) {
    stop("HEAD changed during preflight. Run the task check again.");
  }
}
const failed = patchDiagnostics.length > 0 || syntaxDiagnostics.length > 0;
const patchErrors = [...new Set(patchDiagnostics)].slice(0, 6).map((line) => line.slice(0, 240));
if (json) {
  console.log(JSON.stringify({
    ok: !failed, syntaxChecked: checked, patchErrors, syntaxErrors: syntaxDiagnostics,
    ...(since ? { baseCommit, checkedHead } : {}),
  }));
} else {
  if (patchErrors.length) {
    console.error("Patch check failed.");
    for (const line of patchErrors) console.error(line);
  }
  for (const { path, message } of syntaxDiagnostics) console.error(`${JSON.stringify(path)}: ${message}`);
  console.log(`Patch check and ${checked} syntax checks complete.`);
}
process.exitCode = failed ? 1 : 0;
