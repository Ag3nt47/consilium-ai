// Tests for scripts/schedule-clean.mjs: what gets scheduled on each system. Nothing is installed.
import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { LABEL, TASK_NAME, UNIT, launchdPlist, parseDays, plan, schtasksCreateArgs, stableRoot, systemdUnits } from "../scripts/schedule-clean.mjs";

test("the interval is a whole number of days and defaults to two", () => {
  assert.equal(parseDays(undefined), 2);
  assert.equal(parseDays("3"), 3);
  for (const bad of ["0", "31", "1.5", "soon", ""]) assert.throws(() => parseDays(bad), /--days/);
});

test("macOS schedules a low-priority launchd agent that runs the long-run cleanup", () => {
  const p = plan({ os: "darwin", home: "/Users/example", uid: 501, node: "/opt/node/bin/node", root: "/Users/example/Projects/app", days: 2, env: {} });
  assert.equal(p.kind, "launchd agent");
  assert.equal(p.files.length, 1);
  assert.equal(p.files[0].path, `/Users/example/Library/LaunchAgents/${LABEL}.plist`);
  const plist = p.files[0].content;
  assert.match(plist, /<string>\/opt\/node\/bin\/node<\/string>\n\s*<string>\/Users\/example\/Projects\/app\/scripts\/clean\.mjs<\/string>\n\s*<string>--long-run<\/string>/);
  assert.match(plist, /<key>StartInterval<\/key>\n\s*<integer>172800<\/integer>/);
  assert.match(plist, /<key>RunAtLoad<\/key>\n\s*<false\/>/);
  assert.match(plist, /<key>Nice<\/key>\n\s*<integer>10<\/integer>/);
  assert.match(plist, /Application Support\/io\.github\.ag3nt47\.consilium\/clean\.log/);
  assert.match(plist, /<string>\/opt\/node\/bin:[^<]*\/usr\/bin:/, "git and ps must be on the job's PATH");
  assert.deepEqual(p.install.at(-1), { cmd: "launchctl", args: ["bootstrap", "gui/501", p.files[0].path] });
  assert.equal(p.install[0].optional, true, "replacing an earlier schedule may find none");
  assert.deepEqual(p.status.args, ["print", `gui/501/${LABEL}`]);
});

test("paths with XML characters are escaped in the launchd agent", () => {
  const plist = launchdPlist({ node: "/n", script: "/a & b/<c>/clean.mjs", root: "/a & b", days: 1, log: "/l", path: "/bin" });
  assert.match(plist, /<string>\/a &amp; b\/&lt;c&gt;\/clean\.mjs<\/string>/);
  assert.doesNotMatch(plist, /a & b/);
});

test("Windows schedules a Task Scheduler task for the current user", () => {
  const p = plan({ os: "win32", home: "C:\\Users\\example", node: "C:\\Program Files\\nodejs\\node.exe", root: "D:\\src\\app", days: 2, env: {} });
  assert.equal(p.kind, "Task Scheduler task");
  assert.deepEqual(p.files, []);
  const args = p.install[0].args;
  assert.deepEqual(args.slice(0, 8), ["/Create", "/F", "/TN", TASK_NAME, "/SC", "DAILY", "/MO", "2"]);
  assert.match(args.at(-1), /^"C:\\Program Files\\nodejs\\node\.exe" ".*clean\.mjs" --long-run$/);
  assert.ok(!args.includes("/RL"), "no elevated run level");
  assert.deepEqual(schtasksCreateArgs({ node: "n", script: "s", days: 5 }).slice(6, 8), ["/MO", "5"]);
});

test("Linux schedules a systemd user timer", () => {
  const p = plan({ os: "linux", home: "/home/example", node: "/usr/bin/node", root: "/home/example/app", days: 3, env: {} });
  assert.equal(p.kind, "systemd user timer");
  assert.deepEqual(p.files.map((f) => f.path), [
    `/home/example/.config/systemd/user/${UNIT}.service`,
    `/home/example/.config/systemd/user/${UNIT}.timer`,
  ]);
  assert.match(p.files[0].content, /ExecStart="\/usr\/bin\/node" "\/home\/example\/app\/scripts\/clean\.mjs" --long-run/);
  assert.match(p.files[1].content, /OnUnitActiveSec=3d/);
  assert.match(p.files[1].content, /Persistent=true/);
  assert.deepEqual(p.install.at(-1).args, ["--user", "enable", "--now", `${UNIT}.timer`]);
  const quoted = systemdUnits({ node: '/opt/my "node"/node', script: "/s", root: "/r", days: 1 });
  assert.match(quoted.service, /ExecStart="\/opt\/my \\"node\\"\/node" "\/s" --long-run/);
});

test("the schedule runs from the main checkout, never from an AI's worktree", () => {
  const home = mkdtempSync(join(tmpdir(), "consilium-test-schedule-"));
  try {
    const main = join(home, "app");
    const worktree = join(home, "app-feature");
    mkdirSync(join(main, "scripts"), { recursive: true });
    mkdirSync(join(worktree, "scripts"), { recursive: true });
    writeFileSync(join(worktree, "scripts", "clean.mjs"), "// --long-run\n");
    const worktrees = [{ path: main, main: true }, { path: worktree, main: false }];

    writeFileSync(join(main, "scripts", "clean.mjs"), "// an older script\n");
    assert.throws(() => stableRoot(worktree, worktrees), /does not have the long-run cleanup yet/);

    writeFileSync(join(main, "scripts", "clean.mjs"), "// --long-run\n");
    assert.equal(stableRoot(worktree, worktrees), main);
    assert.equal(stableRoot(main, []), main, "outside git, the script's own checkout is used");
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
});
