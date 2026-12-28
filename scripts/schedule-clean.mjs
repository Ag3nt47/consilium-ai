#!/usr/bin/env node
// Runs the long-run cleanup (scripts/clean.mjs --long-run) by itself every couple of days, so a
// council that works for days at a time does not fill the disk with finished worktrees, build
// caches and old snapshots. The cleanup never touches conversations or task boards.
//
// Usage:
//   node scripts/schedule-clean.mjs install [--days 2]   Schedule it (replaces an earlier schedule)
//   node scripts/schedule-clean.mjs status [--check]     Say whether it is scheduled (--check: exit 1 if not)
//   node scripts/schedule-clean.mjs remove               Stop it
//   node scripts/schedule-clean.mjs print [--days 2] [--out DIR]   Show what install would set up (or write its files to DIR); installs nothing
//   node scripts/schedule-clean.mjs selftest [--strict-run] [--here]   Install, check, start once and remove (used by CI)
//
// macOS uses a launchd agent, Windows a Task Scheduler task and Linux a systemd user timer, all
// for the current user only: nothing here needs administrator rights.
//
// Each system checks hourly for post-update cleanup. Windows also checks at logon.
// `clean.mjs --if-due N` lets regular upkeep run every N days, or sooner when the disk
// is nearly full. A plain "every N days" timer
// starts counting again after a restart on all three systems, so a computer restarted daily
// would never be cleaned. `--notify` posts a summary of a run that mattered in the newest
// conversation, where every linked computer and AI sees it.

import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { homedir, platform, userInfo } from "node:os";
import { dirname, join, posix, resolve, win32 } from "node:path";
import { fileURLToPath } from "node:url";
import { listWorktrees } from "./clean-worktrees.mjs";

const ROOT = resolve(fileURLToPath(new URL(".", import.meta.url)), "..");
const ID = "io.github.ag3nt47.consilium";

export const LABEL = `${ID}.long-run-clean`;
export const TASK_NAME = "Consilium Long-Run Cleanup";
export const UNIT = "consilium-long-run-clean";
export const DEFAULT_DAYS = 2;

// Paths are built for the system being scheduled, so a plan reads the same wherever it is made.
const pathsOf = (os) => (os === "win32" ? win32 : posix);

export function dataDir(os = platform(), home = homedir(), env = process.env) {
  const { join } = pathsOf(os);
  if (env.CONSILIUM_DATA) return env.CONSILIUM_DATA;
  if (os === "darwin") return join(home, "Library", "Application Support", ID);
  if (os === "win32") return join(env.APPDATA || join(home, "AppData", "Roaming"), ID);
  return join(env.XDG_DATA_HOME || join(home, ".local", "share"), ID);
}

/** Whole days between runs, from `--days N`. */
export function parseDays(value) {
  if (value === undefined) return DEFAULT_DAYS;
  const days = Number(value);
  if (value === "" || !Number.isInteger(days) || days < 1 || days > 30) throw new Error("--days takes a whole number from 1 to 30");
  return days;
}

/** What each check runs. The cleanup script decides whether any work is due. */
export function cleanArgs(script, days) {
  return [script, "--long-run", "--if-due", String(days), "--notify"];
}

const xml = (text) => String(text).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

/** The launchd agent: checks at login and every hour, at low priority. */
export function launchdPlist({ node, script, root, days, errors, path }) {
  const args = [node, ...cleanArgs(script, days)].map((a) => `    <string>${xml(a)}</string>`).join("\n");
  return `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>${xml(LABEL)}</string>
  <key>ProgramArguments</key>
  <array>
${args}
  </array>
  <key>WorkingDirectory</key>
  <string>${xml(root)}</string>
  <key>EnvironmentVariables</key>
  <dict>
    <key>PATH</key>
    <string>${xml(path)}</string>
  </dict>
  <key>StartInterval</key>
  <integer>3600</integer>
  <key>RunAtLoad</key>
  <true/>
  <key>ProcessType</key>
  <string>Background</string>
  <key>LowPriorityIO</key>
  <true/>
  <key>Nice</key>
  <integer>10</integer>
  <key>StandardErrorPath</key>
  <string>${xml(errors)}</string>
</dict>
</plist>
`;
}

/** Repeat the daily trigger hourly. A separate logon check never starts a second timer. */
export function schtasksXml({ node, script, root, days, user }) {
  const [file, ...rest] = cleanArgs(script, days);
  return `<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers>
    <CalendarTrigger>
      <Repetition>
        <Interval>PT1H</Interval>
        <Duration>P1D</Duration>
        <StopAtDurationEnd>false</StopAtDurationEnd>
      </Repetition>
      <StartBoundary>2020-01-01T03:30:00</StartBoundary>
      <Enabled>true</Enabled>
      <ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay>
    </CalendarTrigger>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>${xml(user)}</UserId>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="CurrentUser">
      <UserId>${xml(user)}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <StartWhenAvailable>true</StartWhenAvailable>
  </Settings>
  <Actions Context="CurrentUser">
    <Exec>
      <Command>${xml(node)}</Command>
      <Arguments>${xml(`"${file}" ${rest.join(" ")}`)}</Arguments>
      <WorkingDirectory>${xml(root)}</WorkingDirectory>
    </Exec>
  </Actions>
</Task>
`;
}

/** XML supports missed-run settings and separate executable/argument paths without /TR's limit. */
export function schtasksCreateArgs({ file }) {
  return ["/Create", "/F", "/TN", TASK_NAME, "/XML", file];
}

const unitQuote = (text) => `"${String(text).replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`;

/** The systemd user service and its hourly timer, which catches up after time switched off. */
export function systemdUnits({ node, script, root, days }) {
  const service = `[Unit]
Description=Consilium long-run cleanup (finished worktrees, idle build caches, old snapshots)

[Service]
Type=oneshot
WorkingDirectory=${root}
ExecStart=${[node, ...cleanArgs(script, days)].map((a) => (a.startsWith("--") || /^\d+$/.test(a) ? a : unitQuote(a))).join(" ")}
Nice=10
IOSchedulingClass=idle
`;
  const timer = `[Unit]
Description=Check each hour whether the Consilium long-run cleanup is due

[Timer]
OnCalendar=hourly
Persistent=true

[Install]
WantedBy=timers.target
`;
  return { service, timer };
}

/** The line for `crontab -e` on a Linux system without a systemd user session. */
export function crontabLine({ node, script, days }) {
  return `0 * * * * ${[node, ...cleanArgs(script, days)].map((a) => (/\s/.test(a) ? `"${a}"` : a)).join(" ")}`;
}

/**
 * Everything install, status, remove and selftest do on one system: files to write, then
 * commands to run. A command marked `optional` may fail (removing a schedule that is not there).
 */
export function plan({ os = platform(), home = homedir(), uid = userInfo().uid, node = process.execPath, root, days = DEFAULT_DAYS, env = process.env } = {}) {
  const { join, dirname } = pathsOf(os);
  const script = join(root, "scripts", "clean.mjs");
  const data = dataDir(os, home, env);
  const common = { os, days, script, node, data, stamp: join(data, "clean-last-run.txt"), log: join(data, "clean.log") };
  if (os === "darwin") {
    const file = join(home, "Library", "LaunchAgents", `${LABEL}.plist`);
    const domain = `gui/${uid}`;
    const path = [dirname(node), join(home, ".local", "bin"), "/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"].join(":");
    return {
      ...common,
      kind: "launchd agent",
      files: [{ path: file, content: launchdPlist({ node, script, root, days, errors: join(data, "clean-error.log"), path }) }],
      install: [
        { cmd: "launchctl", args: ["bootout", `${domain}/${LABEL}`], optional: true },
        { cmd: "launchctl", args: ["bootstrap", domain, file] },
      ],
      status: { cmd: "launchctl", args: ["print", `${domain}/${LABEL}`] },
      start: { cmd: "launchctl", args: ["kickstart", `${domain}/${LABEL}`] },
      remove: [{ cmd: "launchctl", args: ["bootout", `${domain}/${LABEL}`], optional: true }],
    };
  }
  if (os === "win32") {
    const file = join(data, "clean-task.xml");
    const user = env.USERNAME ? [env.USERDOMAIN, env.USERNAME].filter(Boolean).join("\\") : userInfo().username;
    return {
      ...common,
      kind: "Task Scheduler task",
      files: [{ path: file, content: schtasksXml({ node, script, root, days, user }), encoding: "utf16le" }],
      install: [{ cmd: "schtasks", args: schtasksCreateArgs({ file }) }],
      status: { cmd: "schtasks", args: ["/Query", "/TN", TASK_NAME] },
      start: { cmd: "schtasks", args: ["/Run", "/TN", TASK_NAME] },
      remove: [{ cmd: "schtasks", args: ["/Delete", "/F", "/TN", TASK_NAME], optional: true }],
    };
  }
  const dir = join(env.XDG_CONFIG_HOME || join(home, ".config"), "systemd", "user");
  const units = systemdUnits({ node, script, root, days });
  return {
    ...common,
    kind: "systemd user timer",
    files: [
      { path: join(dir, `${UNIT}.service`), content: units.service },
      { path: join(dir, `${UNIT}.timer`), content: units.timer },
    ],
    install: [
      { cmd: "systemctl", args: ["--user", "daemon-reload"] },
      { cmd: "systemctl", args: ["--user", "enable", "--now", `${UNIT}.timer`] },
    ],
    status: { cmd: "systemctl", args: ["--user", "is-enabled", `${UNIT}.timer`] },
    start: { cmd: "systemctl", args: ["--user", "start", `${UNIT}.service`] },
    remove: [
      { cmd: "systemctl", args: ["--user", "disable", "--now", `${UNIT}.timer`], optional: true },
      { cmd: "systemctl", args: ["--user", "daemon-reload"], optional: true },
    ],
    // A server or container may have no systemd session for the user; cron does the same job.
    available: { cmd: "systemctl", args: ["--user", "show-environment"] },
    fallback: `This system has no systemd session for your user. Add this line with \`crontab -e\` instead:\n  ${crontabLine({ node, script, days })}`,
  };
}

/**
 * The checkout the schedule should run from: the repository's main checkout, never an AI's
 * worktree, which the cleanup itself removes once its work is merged.
 */
export function stableRoot(root = ROOT, worktrees = listWorktrees(root)) {
  const main = worktrees.find((wt) => wt.main)?.path;
  const chosen = main ? resolve(main) : root;
  const script = join(chosen, "scripts", "clean.mjs");
  if (!existsSync(script) || !readFileSync(script, "utf8").includes("--if-due")) {
    throw new Error(`${script} does not have the scheduled cleanup yet. Update that checkout (git pull) and run this again.`);
  }
  return chosen;
}

function run({ cmd, args, optional }) {
  try {
    return execFileSync(cmd, args, { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], windowsHide: true }) ?? "";
  } catch (err) {
    if (optional) return null;
    const detail = String(err.stderr || err.message || "").trim();
    throw new Error(`${cmd} ${args.join(" ")} failed${detail ? `: ${detail}` : ""}`);
  }
}

const works = (step) => run({ ...step, optional: true }) !== null;

/** schtasks reads XML as Unicode: match its declaration and include the UTF-16 byte-order mark. */
export function writeScheduleFile(file, path = file.path) {
  const encoding = file.encoding || "utf8";
  writeFileSync(path, `${encoding === "utf16le" ? "\ufeff" : ""}${file.content}`, encoding);
}

function install(p) {
  if (p.available && !works(p.available)) throw new Error(p.fallback);
  for (const file of p.files) {
    mkdirSync(dirname(file.path), { recursive: true });
    writeScheduleFile(file);
  }
  mkdirSync(p.data, { recursive: true });
  for (const step of p.install) run(step);
}

function remove(p) {
  for (const step of p.remove) run(step);
  for (const file of p.files) rmSync(file.path, { force: true });
}

const sleep = (ms) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);

/**
 * Proves the schedule on this system: installs it, checks the system registered exactly the
 * command that was asked for, starts it once and waits for the cleanup to record its run, then
 * removes it. A system that cannot start a background job for this user (a CI runner without a
 * desktop session) fails only when `strictRun` is set.
 */
function selftest(p, { strictRun }) {
  const say = (line) => console.log(line);
  if (p.available && !works(p.available)) {
    say(`skip: ${p.kind} needs a systemd session for this user, and there is none here.`);
    say(p.fallback);
    return true;
  }
  let ok = true;
  const before = existsSync(p.stamp) ? statSync(p.stamp).mtimeMs : 0;
  const logBefore = existsSync(p.log) ? statSync(p.log).mtimeMs : 0;
  // Due on its first check, whenever an earlier cleanup ran.
  rmSync(p.stamp, { force: true });
  try {
    install(p);
    say(`ok: installed the ${p.kind}`);
    if (!works(p.status)) throw new Error("the system does not list the schedule after installing it");
    say("ok: the system lists it");
    if (p.os === "win32") {
      // Quoting is where a Windows command line goes wrong: read back what was registered.
      const registered = run({ cmd: "schtasks", args: ["/Query", "/TN", TASK_NAME, "/XML"] }).replace(/\0/g, "");
      const command = /<Command>([^<]*)<\/Command>/.exec(registered)?.[1] ?? "";
      const args = /<Arguments>([^<]*)<\/Arguments>/.exec(registered)?.[1] ?? "";
      const unxml = (text) => text.replace(/&quot;/g, '"').replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&");
      const whole = `${unxml(command)} ${unxml(args)}`.replace(/"/g, "").replace(/\s+/g, " ").trim();
      const wanted = `${p.node} ${cleanArgs(p.script, p.days).join(" ")}`;
      if (whole.toLowerCase() !== wanted.toLowerCase()) throw new Error(`Task Scheduler registered "${whole}" instead of "${wanted}"`);
      say("ok: Task Scheduler registered the exact command");
      if (!/<StartWhenAvailable>true<\/StartWhenAvailable>/.test(registered) || !/<LogonTrigger[\s>]/.test(registered)) {
        throw new Error("Task Scheduler did not register missed-run catch-up and the logon trigger");
      }
      if (!/<CalendarTrigger[\s>][\s\S]*?<Interval>PT1H<\/Interval>/.test(registered)) {
        throw new Error("Task Scheduler did not register hourly checks");
      }
      say("ok: Task Scheduler checks hourly, catches up after missed checks and runs at logon");
    }
    run({ ...p.start, optional: true });
    // Starting is what proves the schedule. A real cleanup can take minutes on a busy computer,
    // so once it has started it is given time to finish instead of being removed mid-run.
    let started = false;
    let ran = false;
    for (let waited = 0; waited < 900_000 && !ran; waited += 1000) {
      ran = existsSync(p.stamp) && statSync(p.stamp).mtimeMs > before;
      started = started || ran || (existsSync(p.log) && statSync(p.log).mtimeMs > logBefore);
      if (ran || (!started && waited >= 180_000)) break;
      sleep(1000);
    }
    if (ran) {
      say(`ok: the scheduled cleanup ran and recorded it in ${p.stamp}`);
    } else if (started) {
      say(`ok: the scheduled cleanup started (see ${p.log}); it was still running after 15 minutes`);
    } else if (strictRun) {
      throw new Error(`the scheduled cleanup did not start within 3 minutes (nothing new in ${p.log})`);
    } else {
      say("note: the job was registered but did not start here within 3 minutes (no desktop session for this user?).");
    }
  } catch (err) {
    ok = false;
    console.error(`FAILED: ${err.message}`);
  } finally {
    remove(p);
    if (works(p.status)) {
      ok = false;
      console.error("FAILED: the schedule is still listed after removing it");
    } else {
      say("ok: removed");
    }
  }
  return ok;
}

if (process.argv[1] && resolve(process.argv[1]) === resolve(fileURLToPath(import.meta.url))) {
  const [action = "status", ...rest] = process.argv.slice(2);
  try {
    const at = rest.indexOf("--days");
    const days = parseDays(at >= 0 ? rest[at + 1] ?? "" : undefined);
    if (action === "status") {
      const p = plan({ root: ROOT, days });
      const on = works(p.status);
      console.log(on ? `The long-run cleanup is scheduled (${p.kind}). Its log is ${p.log}.` : "The long-run cleanup is not scheduled. Run `npm run clean:schedule` to schedule it.");
      if (!on && rest.includes("--check")) process.exit(1);
    } else if (action === "remove") {
      remove(plan({ root: ROOT, days }));
      console.log("The long-run cleanup is no longer scheduled.");
    } else if (action === "print") {
      const p = plan({ root: stableRoot(), days });
      const out = rest.indexOf("--out");
      if (out >= 0 && rest[out + 1]) {
        // The files only, in a folder of the caller's choosing, to check them without installing.
        mkdirSync(rest[out + 1], { recursive: true });
        for (const file of p.files) writeScheduleFile(file, join(rest[out + 1], file.path.split(/[\\/]/).pop()));
      } else {
        for (const file of p.files) console.log(`# ${file.path}\n${file.content}`);
        for (const step of p.install) console.log(`$ ${step.cmd} ${step.args.join(" ")}`);
      }
    } else if (action === "install") {
      const p = plan({ root: stableRoot(), days });
      install(p);
      console.log(`The ${p.kind} checks for updates and low space every hour${p.os === "win32" ? " and at logon" : ""}. Regular cleanup runs every ${days} day(s) or sooner when the disk is nearly full. Its log is ${p.log}.`);
      console.log("It removes finished worktrees (branches kept), idle build caches and old snapshots, never touches conversations or task boards, and posts a summary in the newest conversation after a run that mattered.");
    } else if (action === "selftest") {
      // `--here` proves a checkout that is not the main one yet (a branch under review).
      const root = rest.includes("--here") ? ROOT : stableRoot();
      const ok = selftest(plan({ root, days }), { strictRun: rest.includes("--strict-run") });
      process.exit(ok ? 0 : 1);
    } else {
      console.error("Usage: node scripts/schedule-clean.mjs install|status|remove|print|selftest [--days N]");
      process.exit(2);
    }
  } catch (err) {
    console.error(err.message);
    process.exit(1);
  }
}
