// Tests for scripts/schedule-clean.mjs: what gets scheduled on each system. Nothing is installed.
import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { LABEL, TASK_NAME, UNIT, cleanArgs, crontabLine, launchdPlist, parseDays, plan, schtasksXml, stableRoot, systemdUnits } from "../scripts/schedule-clean.mjs";

test("the interval is a whole number of days and defaults to two", () => {
  assert.equal(parseDays(undefined), 2);
  assert.equal(parseDays("3"), 3);
  for (const bad of ["0", "31", "1.5", "soon", ""]) assert.throws(() => parseDays(bad), /--days/);
});

test("every system runs the cleanup only when it is due and reports it in the chat", () => {
  assert.deepEqual(cleanArgs("/app/scripts/clean.mjs", 2), ["/app/scripts/clean.mjs", "--long-run", "--if-due", "2", "--notify"]);
});

test("macOS schedules a low-priority launchd agent that checks at login and every hour", () => {
  const p = plan({ os: "darwin", home: "/Users/example", uid: 501, node: "/opt/node/bin/node", root: "/Users/example/Projects/app", days: 2, env: {} });
  assert.equal(p.kind, "launchd agent");
  assert.equal(p.files.length, 1);
  assert.equal(p.files[0].path, `/Users/example/Library/LaunchAgents/${LABEL}.plist`);
  const plist = p.files[0].content;
  assert.match(plist, /<string>\/opt\/node\/bin\/node<\/string>\n\s*<string>\/Users\/example\/Projects\/app\/scripts\/clean\.mjs<\/string>\n\s*<string>--long-run<\/string>\n\s*<string>--if-due<\/string>\n\s*<string>2<\/string>\n\s*<string>--notify<\/string>/);
  assert.match(plist, /<key>StartInterval<\/key>\n\s*<integer>3600<\/integer>/, "an hourly check; the cleanup itself decides whether it is due");
  assert.match(plist, /<key>RunAtLoad<\/key>\n\s*<true\/>/);
  assert.match(plist, /<key>Nice<\/key>\n\s*<integer>10<\/integer>/);
  assert.match(plist, /<string>\/opt\/node\/bin:[^<]*\/usr\/bin:/, "git and ps must be on the job's PATH");
  assert.equal(p.stamp, "/Users/example/Library/Application Support/io.github.ag3nt47.consilium/clean-last-run.txt");
  assert.deepEqual(p.install.at(-1), { cmd: "launchctl", args: ["bootstrap", "gui/501", p.files[0].path] });
  assert.equal(p.install[0].optional, true, "replacing an earlier schedule may find none");
  assert.deepEqual(p.status.args, ["print", `gui/501/${LABEL}`]);
});

test("paths with XML characters are escaped in the launchd agent", () => {
  const plist = launchdPlist({ node: "/n", script: "/a & b/<c>/clean.mjs", root: "/a & b", days: 1, errors: "/e", path: "/bin" });
  assert.match(plist, /<string>\/a &amp; b\/&lt;c&gt;\/clean\.mjs<\/string>/);
  assert.doesNotMatch(plist, /a & b/);
});

test("Windows catches up missed nightly cleanup and checks at the current user's logon", () => {
  const p = plan({ os: "win32", home: "C:\\Users\\example", node: "C:\\Program Files\\nodejs\\node.exe", root: "D:\\src\\app", days: 2, env: { USERDOMAIN: "EXAMPLE-PC", USERNAME: "example" } });
  assert.equal(p.kind, "Task Scheduler task");
  assert.equal(p.files.length, 1);
  assert.equal(p.files[0].path, "C:\\Users\\example\\AppData\\Roaming\\io.github.ag3nt47.consilium\\clean-task.xml");
  const args = p.install[0].args;
  assert.deepEqual(args, ["/Create", "/F", "/TN", TASK_NAME, "/XML", p.files[0].path]);
  assert.ok(!args.includes("/RL") && !args.includes("/RU"), "no elevation and no other account");
  const task = p.files[0].content;
  assert.match(task, /<StartBoundary>[^<]*T03:30:00<\/StartBoundary>/);
  assert.match(task, /<ScheduleByDay><DaysInterval>1<\/DaysInterval><\/ScheduleByDay>/);
  assert.match(task, /<LogonTrigger>\s*<Enabled>true<\/Enabled>\s*<UserId>EXAMPLE-PC\\example<\/UserId>\s*<\/LogonTrigger>/);
  assert.match(task, /<Principal id="CurrentUser">\s*<UserId>EXAMPLE-PC\\example<\/UserId>\s*<LogonType>InteractiveToken<\/LogonType>\s*<RunLevel>LeastPrivilege<\/RunLevel>/);
  assert.match(task, /<StartWhenAvailable>true<\/StartWhenAvailable>/);
  assert.match(task, /<MultipleInstancesPolicy>IgnoreNew<\/MultipleInstancesPolicy>/, "logon and catch-up cannot overlap cleanup");
  assert.match(task, /<DisallowStartIfOnBatteries>false<\/DisallowStartIfOnBatteries>/);
  assert.match(task, /<StopIfGoingOnBatteries>false<\/StopIfGoingOnBatteries>/);
  assert.match(task, /<Command>C:\\Program Files\\nodejs\\node.exe<\/Command>/);
  assert.match(task, /<Arguments>"D:\\src\\app\\scripts\\clean.mjs" --long-run --if-due 2 --notify<\/Arguments>/);
  assert.match(task, /<WorkingDirectory>D:\\src\\app<\/WorkingDirectory>/);
  assert.equal(p.stamp, "C:\\Users\\example\\AppData\\Roaming\\io.github.ag3nt47.consilium\\clean-last-run.txt");
});

test("Windows XML preserves long paths and escapes XML characters without shell interpretation", () => {
  const deep = `D:\\${"very-long-folder-name\\".repeat(12)}app\\scripts\\clean.mjs`;
  const task = schtasksXml({ node: "C:\\node & tools\\node.exe", script: deep, root: "D:\\a & b", days: 2, user: "PC\\a & b" });
  assert.ok(task.includes(`<Arguments>"${deep}" --long-run --if-due 2 --notify</Arguments>`), "XML avoids the schtasks /TR command-length limit");
  assert.match(task, /<Command>C:\\node &amp; tools\\node.exe<\/Command>/);
  assert.match(task, /<WorkingDirectory>D:\\a &amp; b<\/WorkingDirectory>/);
  assert.match(task, /<UserId>PC\\a &amp; b<\/UserId>/);
  assert.doesNotMatch(task, /cmd\.exe|powershell|HighestAvailable|Password/);
});

test("Windows accepts the task definition with both triggers and missed-run catch-up", { skip: process.platform !== "win32" }, () => {
  const root = "D:\\source & test\\app";
  const p = plan({ root });
  // Validate through Task Scheduler without registering or running a task. XmlText is a COM
  // Unicode string rather than a UTF-8 file, so omit only the file's encoding declaration.
  const encoded = Buffer.from(p.files[0].content.replace(' encoding="UTF-8"', "")).toString("base64");
  const readBack = execFileSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", `
$ErrorActionPreference = 'Stop'
$service = New-Object -ComObject Schedule.Service
$service.Connect()
$definition = $service.NewTask(0)
$definition.XmlText = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('${encoded}'))
[pscustomobject]@{
  Triggers = @($definition.Triggers.Item(1).Type, $definition.Triggers.Item(2).Type)
  Command = $definition.Actions.Item(1).Path
  Arguments = $definition.Actions.Item(1).Arguments
  Directory = $definition.Actions.Item(1).WorkingDirectory
  CatchUp = $definition.Settings.StartWhenAvailable
  RunLevel = $definition.Principal.RunLevel
  LogonType = $definition.Principal.LogonType
} | ConvertTo-Json -Compress
`], { encoding: "utf8", timeout: 20_000, windowsHide: true });
  assert.deepEqual(JSON.parse(readBack), {
    Triggers: [2, 9], // daily calendar and logon
    Command: process.execPath,
    Arguments: `"${p.script}" --long-run --if-due 2 --notify`,
    Directory: root,
    CatchUp: true,
    RunLevel: 0, // least privilege
    LogonType: 3, // current interactive user, no password stored
  });
});

test("Linux schedules a systemd user timer that catches up after time switched off", () => {
  const p = plan({ os: "linux", home: "/home/example", node: "/usr/bin/node", root: "/home/example/app", days: 3, env: {} });
  assert.equal(p.kind, "systemd user timer");
  assert.deepEqual(p.files.map((f) => f.path), [
    `/home/example/.config/systemd/user/${UNIT}.service`,
    `/home/example/.config/systemd/user/${UNIT}.timer`,
  ]);
  assert.match(p.files[0].content, /ExecStart="\/usr\/bin\/node" "\/home\/example\/app\/scripts\/clean\.mjs" --long-run --if-due 3 --notify\n/);
  assert.match(p.files[1].content, /OnCalendar=hourly/);
  assert.match(p.files[1].content, /Persistent=true/);
  assert.deepEqual(p.install.at(-1).args, ["--user", "enable", "--now", `${UNIT}.timer`]);
  assert.match(p.fallback, /crontab -e/);
  assert.match(p.fallback, /0 \* \* \* \* \/usr\/bin\/node \/home\/example\/app\/scripts\/clean\.mjs --long-run --if-due 3 --notify/);
  const quoted = systemdUnits({ node: '/opt/my "node"/node', script: "/s", root: "/r", days: 1 });
  assert.match(quoted.service, /ExecStart="\/opt\/my \\"node\\"\/node" "\/s" --long-run --if-due 1 --notify/);
  assert.equal(crontabLine({ node: "/opt/my node/node", script: "/s", days: 2 }), '0 * * * * "/opt/my node/node" /s --long-run --if-due 2 --notify');
});

test("the schedule runs from the main checkout, never from an AI's worktree", () => {
  const home = mkdtempSync(join(tmpdir(), "consilium-test-schedule-"));
  try {
    const main = join(home, "app");
    const worktree = join(home, "app-feature");
    mkdirSync(join(main, "scripts"), { recursive: true });
    mkdirSync(join(worktree, "scripts"), { recursive: true });
    writeFileSync(join(worktree, "scripts", "clean.mjs"), "// --if-due\n");
    const worktrees = [{ path: main, main: true }, { path: worktree, main: false }];

    writeFileSync(join(main, "scripts", "clean.mjs"), "// an older script\n");
    assert.throws(() => stableRoot(worktree, worktrees), /does not have the scheduled cleanup yet/);

    writeFileSync(join(main, "scripts", "clean.mjs"), "// --if-due\n");
    assert.equal(stableRoot(worktree, worktrees), main);
    assert.equal(stableRoot(main, []), main, "outside git, the script's own checkout is used");
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
});
