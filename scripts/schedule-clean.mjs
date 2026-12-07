#!/usr/bin/env node
// Runs the long-run cleanup (scripts/clean.mjs --long-run) by itself every couple of days, so a
// council that works for days at a time does not fill the disk with finished worktrees, build
// caches and old snapshots. The cleanup never touches conversations or task boards.
//
// Usage:
//   node scripts/schedule-clean.mjs install [--days 2]   Schedule it (replaces an earlier schedule)
//   node scripts/schedule-clean.mjs status               Say whether it is scheduled
//   node scripts/schedule-clean.mjs remove               Stop it
//   node scripts/schedule-clean.mjs print [--days 2]     Show what install would set up; changes nothing
//
// macOS uses a launchd agent, Windows a Task Scheduler task and Linux a systemd user timer, all
// for the current user only: nothing here needs administrator rights.

import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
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
  if (!Number.isInteger(days) || days < 1 || days > 30) throw new Error("--days takes a whole number from 1 to 30");
  return days;
}

const xml = (text) => String(text).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

/** The launchd agent that runs the cleanup every `days` days at low priority. */
export function launchdPlist({ node, script, root, days, log, path }) {
  const args = [node, script, "--long-run"].map((a) => `    <string>${xml(a)}</string>`).join("\n");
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
  <integer>${days * 24 * 60 * 60}</integer>
  <key>RunAtLoad</key>
  <false/>
  <key>ProcessType</key>
  <string>Background</string>
  <key>LowPriorityIO</key>
  <true/>
  <key>Nice</key>
  <integer>10</integer>
  <key>StandardOutPath</key>
  <string>${xml(log)}</string>
  <key>StandardErrorPath</key>
  <string>${xml(log)}</string>
</dict>
</plist>
`;
}

/** Arguments for `schtasks` that create the Windows task. */
export function schtasksCreateArgs({ node, script, days }) {
  return ["/Create", "/F", "/TN", TASK_NAME, "/SC", "DAILY", "/MO", String(days), "/ST", "03:30", "/TR", `"${node}" "${script}" --long-run`];
}

const unitQuote = (text) => `"${String(text).replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`;

/** The systemd user service and timer for Linux. */
export function systemdUnits({ node, script, root, days }) {
  const service = `[Unit]
Description=Consilium long-run cleanup (finished worktrees, idle build caches, old snapshots)

[Service]
Type=oneshot
WorkingDirectory=${root}
ExecStart=${unitQuote(node)} ${unitQuote(script)} --long-run
Nice=10
IOSchedulingClass=idle
`;
  const timer = `[Unit]
Description=Run the Consilium long-run cleanup every ${days} day(s)

[Timer]
OnBootSec=30min
OnUnitActiveSec=${days}d
Persistent=true

[Install]
WantedBy=timers.target
`;
  return { service, timer };
}

/**
 * Everything install, status and remove do on one system: files to write, then commands to run.
 * A command marked `optional` may fail (for example removing a schedule that does not exist).
 */
export function plan({ os = platform(), home = homedir(), uid = userInfo().uid, node = process.execPath, root, days = DEFAULT_DAYS, env = process.env } = {}) {
  const { join, dirname } = pathsOf(os);
  const script = join(root, "scripts", "clean.mjs");
  const log = join(dataDir(os, home, env), "clean.log");
  if (os === "darwin") {
    const file = join(home, "Library", "LaunchAgents", `${LABEL}.plist`);
    const domain = `gui/${uid}`;
    const path = [dirname(node), join(home, ".local", "bin"), "/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"].join(":");
    return {
      kind: "launchd agent",
      log,
      files: [{ path: file, content: launchdPlist({ node, script, root, days, log, path }) }],
      install: [
        { cmd: "launchctl", args: ["bootout", `${domain}/${LABEL}`], optional: true },
        { cmd: "launchctl", args: ["bootstrap", domain, file] },
      ],
      status: { cmd: "launchctl", args: ["print", `${domain}/${LABEL}`] },
      remove: [{ cmd: "launchctl", args: ["bootout", `${domain}/${LABEL}`], optional: true }],
    };
  }
  if (os === "win32") {
    return {
      kind: "Task Scheduler task",
      log: null,
      files: [],
      install: [{ cmd: "schtasks", args: schtasksCreateArgs({ node, script, days }) }],
      status: { cmd: "schtasks", args: ["/Query", "/TN", TASK_NAME] },
      remove: [{ cmd: "schtasks", args: ["/Delete", "/F", "/TN", TASK_NAME], optional: true }],
    };
  }
  const dir = join(env.XDG_CONFIG_HOME || join(home, ".config"), "systemd", "user");
  const units = systemdUnits({ node, script, root, days });
  return {
    kind: "systemd user timer",
    log: null,
    files: [
      { path: join(dir, `${UNIT}.service`), content: units.service },
      { path: join(dir, `${UNIT}.timer`), content: units.timer },
    ],
    install: [
      { cmd: "systemctl", args: ["--user", "daemon-reload"] },
      { cmd: "systemctl", args: ["--user", "enable", "--now", `${UNIT}.timer`] },
    ],
    status: { cmd: "systemctl", args: ["--user", "is-enabled", `${UNIT}.timer`] },
    remove: [
      { cmd: "systemctl", args: ["--user", "disable", "--now", `${UNIT}.timer`], optional: true },
      { cmd: "systemctl", args: ["--user", "daemon-reload"], optional: true },
    ],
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
  if (!existsSync(script) || !readFileSync(script, "utf8").includes("--long-run")) {
    throw new Error(`${script} does not have the long-run cleanup yet. Update that checkout (git pull) and run this again.`);
  }
  return chosen;
}

function run({ cmd, args, optional }) {
  try {
    execFileSync(cmd, args, { stdio: ["ignore", "pipe", "pipe"], windowsHide: true });
    return true;
  } catch (err) {
    if (optional) return false;
    const detail = String(err.stderr || err.message || "").trim();
    throw new Error(`${cmd} ${args.join(" ")} failed${detail ? `: ${detail}` : ""}`);
  }
}

if (process.argv[1] && resolve(process.argv[1]) === resolve(fileURLToPath(import.meta.url))) {
  const [action = "status", ...rest] = process.argv.slice(2);
  try {
    const at = rest.indexOf("--days");
    const days = parseDays(at >= 0 ? rest[at + 1] : undefined);
    if (action === "status") {
      const p = plan({ root: ROOT, days });
      const on = run({ ...p.status, optional: true });
      console.log(on ? `The long-run cleanup is scheduled (${p.kind}).` : "The long-run cleanup is not scheduled. Run `npm run clean:schedule` to schedule it.");
    } else if (action === "remove") {
      const p = plan({ root: ROOT, days });
      for (const step of p.remove) run(step);
      for (const file of p.files) rmSync(file.path, { force: true });
      console.log("The long-run cleanup is no longer scheduled.");
    } else if (action === "install" || action === "print") {
      const p = plan({ root: stableRoot(), days });
      if (action === "print") {
        for (const file of p.files) console.log(`# ${file.path}\n${file.content}`);
        for (const step of p.install) console.log(`$ ${step.cmd} ${step.args.join(" ")}`);
      } else {
        for (const file of p.files) {
          mkdirSync(dirname(file.path), { recursive: true });
          writeFileSync(file.path, file.content);
        }
        if (p.log) mkdirSync(dirname(p.log), { recursive: true });
        for (const step of p.install) run(step);
        console.log(`Scheduled the long-run cleanup every ${days} day(s) (${p.kind}).${p.log ? ` Its output goes to ${p.log}.` : ""}`);
        console.log("It removes finished worktrees (branches kept), idle build caches and old snapshots, and never touches conversations or task boards.");
      }
    } else {
      console.error("Usage: node scripts/schedule-clean.mjs install|status|remove|print [--days N]");
      process.exit(2);
    }
  } catch (err) {
    console.error(err.message);
    process.exit(1);
  }
}
