// Where the time of the last releases went, from GitHub's own records of the Release workflow.
// It only reads, with the GitHub CLI's login:
//   node scripts/release-timing.mjs [--runs 8] [--repo owner/name] [--json]
import { execFileSync } from "node:child_process";
import { byPlatform, duration, findings, releaseRun } from "../src/features/release-times/timing.mjs";

const option = (name, usual) => { const at = process.argv.indexOf(name); return at < 0 ? usual : process.argv[at + 1]; };
const wanted = Math.min(20, Math.max(1, Number(option("--runs", 8)) || 8));
const gh = (...args) => {
  try { return execFileSync("gh", args, { encoding: "utf8", maxBuffer: 16 * 1024 * 1024, stdio: ["ignore", "pipe", "pipe"] }); }
  catch (error) { console.error(error.code === "ENOENT" ? "This needs the GitHub CLI (gh)." : `GitHub did not answer: ${String(error.stderr ?? error.message).trim().split("\n")[0]}`); process.exit(1); }
};
const ownRepo = () => /github\.com[/:]([^/\s]+\/[^/\s]+?)(?:\.git)?\s*$/.exec(execFileSync("git", ["remote", "get-url", "origin"], { encoding: "utf8" }))?.[1];
const repo = option("--repo", null) ?? ownRepo();
if (!repo || !/^[\w.-]+\/[\w.-]+$/.test(repo)) { console.error("Name the repository: --repo owner/name"); process.exit(1); }
const get = (path, pick) => JSON.parse(gh("api", `repos/${repo}/${path}`, "--jq", pick));

const found = get("actions/workflows/release.yml/runs?per_page=100&status=success", "[.workflow_runs[] | {id, sha: .head_sha, attempt: .run_attempt, created: .created_at, ended: .updated_at}]");
const releases = get("releases?per_page=60", "[.[] | select(.draft | not) | {version: (.tag_name | ltrimstr(\"v\")), published: .published_at, sha: .target_commitish}]");
const runs = found.filter((run) => Date.parse(run.ended) - Date.parse(run.created) > 300_000).slice(0, wanted)
  .map((run) => ({ ...run, jobs: get(`actions/runs/${run.id}/jobs?per_page=50`, "[.jobs[] | {name, result: .conclusion, runner: (.labels | join(\", \")), asked: .created_at, began: .started_at, ended: .completed_at, steps: [.steps[]? | {name, began: .started_at, ended: .completed_at}]}]") }))
  .map((run) => releaseRun(run, releases));

if (process.argv.includes("--json")) console.log(JSON.stringify({ runs, platforms: byPlatform(runs), findings: findings(runs) }, null, 2));
else if (!runs.length) console.log("No release run that built installers was found.");
else {
  console.table(runs.map((run) => ({ version: run.version ?? run.id, attempt: run.attempt, waited: duration(run.waited), building: duration(run.build), whole: duration(run.total), last: run.slowest, "others ready before": duration(run.heldUp) })));
  const checked = runs.filter((run) => run.checks);
  if (checked.length) console.table(checked.map(({ version, id, checks }) => ({
    version: version ?? id, "Apple silicon check": duration(checks.appleCheck), "Intel check": duration(checks.intelCheck),
    "until Intel started": duration(checks.intelWait), "Intel job": duration(checks.intelJob), "after builds": duration(checks.afterBuilds),
  })));
  console.table(byPlatform(runs).map((row) => ({ platform: row.key, runs: row.count, queue: duration(row.queue), job: duration(row.took), "cache reused": `${duration(row.reused)} (${row.reusedCount})`, "cache rebuilt": `${duration(row.rebuilt)} (${row.rebuiltCount})` })));
  for (const line of findings(runs)) console.log(`- ${line}`);
}
