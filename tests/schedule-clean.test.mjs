// Tests for scripts/schedule-clean.mjs. Windows registration uses only a disabled, uniquely named
// node --version task, removed afterwards; the production cleanup is never installed or run.
import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { mkdirSync, mkdtempSync, readFileSync, rmdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { LABEL, TASK_NAME, UNIT, cleanArgs, crontabLine, launchdPlist, parseDays, plan, schtasksXml, stableRoot, systemdUnits, writeScheduleFile } from "../scripts/schedule-clean.mjs";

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

test("Windows checks hourly, catches up missed checks and also checks at the current user's logon", () => {
  const p = plan({ os: "win32", home: "C:\\Users\\example", node: "C:\\Program Files\\nodejs\\node.exe", root: "D:\\src\\app", days: 2, env: { USERDOMAIN: "EXAMPLE-PC", USERNAME: "example" } });
  assert.equal(p.kind, "Task Scheduler task");
  assert.equal(p.files.length, 1);
  assert.equal(p.files[0].path, "C:\\Users\\example\\AppData\\Roaming\\io.github.ag3nt47.consilium\\clean-task.xml");
  const args = p.install[0].args;
  assert.deepEqual(args, ["/Create", "/F", "/TN", TASK_NAME, "/XML", p.files[0].path]);
  assert.ok(!args.includes("/RL") && !args.includes("/RU"), "no elevation and no other account");
  const task = p.files[0].content;
  assert.match(task, /^<\?xml version="1\.0" encoding="UTF-16"\?>/);
  assert.equal(p.files[0].encoding, "utf16le");
  assert.match(task, /<CalendarTrigger>\s*<Repetition>\s*<Interval>PT1H<\/Interval>\s*<Duration>P1D<\/Duration>\s*<StopAtDurationEnd>false<\/StopAtDurationEnd>\s*<\/Repetition>/);
  assert.equal(task.match(/<Repetition>/g)?.length, 1, "logon should not add another hourly timer");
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

test("schedule files use the declared encoding and Windows XML has a Unicode byte-order mark", () => {
  const home = mkdtempSync(join(tmpdir(), "consilium-test-schedule-encoding-"));
  const file = join(home, "task.xml");
  try {
    const p = plan({ os: "win32", home: "C:\\Users\\example", node: "C:\\node.exe", root: "D:\\résumé", env: { USERNAME: "example" } });
    writeScheduleFile(p.files[0], file);
    const bytes = readFileSync(file);
    assert.deepEqual([...bytes.subarray(0, 2)], [0xff, 0xfe]);
    assert.equal(bytes.subarray(2).toString("utf16le"), p.files[0].content);
    assert.ok(bytes.toString("utf16le").includes("D:\\résumé"));

    const mac = plan({ os: "darwin", home: "/Users/example", node: "/usr/bin/node", root: "/résumé", env: {} });
    writeScheduleFile(mac.files[0], file);
    assert.equal(readFileSync(file, "utf8"), mac.files[0].content, "other systems retain UTF-8 files without a BOM");
  } finally {
    rmSync(file, { force: true });
    rmdirSync(home);
  }
});

test("Windows accepts the task definition with both triggers and missed-run catch-up", { skip: process.platform !== "win32" }, () => {
  const root = "D:\\source & test\\app";
  const p = plan({ root });
  // XmlText is a COM Unicode string, matching the task's UTF-16 declaration.
  const encoded = Buffer.from(p.files[0].content).toString("base64");
  const readBack = execFileSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", `
$ErrorActionPreference = 'Stop'
$service = New-Object -ComObject Schedule.Service
$service.Connect()
$definition = $service.NewTask(0)
$definition.XmlText = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('${encoded}'))
[pscustomobject]@{
  Triggers = @($definition.Triggers.Item(1).Type, $definition.Triggers.Item(2).Type)
  Interval = $definition.Triggers.Item(1).Repetition.Interval
  Duration = $definition.Triggers.Item(1).Repetition.Duration
  StopAtEnd = $definition.Triggers.Item(1).Repetition.StopAtDurationEnd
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
    Interval: "PT1H",
    Duration: "P1D",
    StopAtEnd: false,
    Command: process.execPath,
    Arguments: `"${p.script}" --long-run --if-due 2 --notify`,
    Directory: root,
    CatchUp: true,
    RunLevel: 0, // least privilege
    LogonType: 3, // current interactive user, no password stored
  });
});

test("Windows registers the encoded XML file as a disabled harmless temporary task", { skip: process.platform !== "win32" }, () => {
  const home = mkdtempSync(join(tmpdir(), "consilium-test-schedule-file-"));
  const file = join(home, "scheduler résumé.xml");
  const name = `ConsiliumScheduleTest-${randomUUID()}`;
  const options = { timeout: 20_000, windowsHide: true };
  let created = false;
  try {
    const p = plan({ root: home });
    const content = p.files[0].content
      .replace("  <Triggers>", "  <RegistrationInfo><Description>Scheduler encoding test</Description></RegistrationInfo>\n  <Triggers>")
      .replace("  <Settings>", "  <Settings>\n    <Enabled>false</Enabled>")
      .replace(/<Arguments>[^<]*<\/Arguments>/, "<Arguments>--version</Arguments>");
    assert.ok(name !== TASK_NAME);
    assert.doesNotMatch(content, /--long-run|clean\.mjs/);
    writeScheduleFile({ ...p.files[0], path: file, content });
    // Never /F: a collision must fail rather than overwrite an existing task.
    execFileSync("schtasks", ["/Create", "/TN", name, "/XML", file], options);
    created = true;
    const bytes = execFileSync("schtasks", ["/Query", "/TN", name, "/XML"], options);
    const registered = bytes.toString(bytes.includes(0) ? "utf16le" : "utf8");
    const unxml = (text) => text.replace(/&quot;/g, '"').replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&");
    assert.equal(unxml(/<Command>([^<]*)<\/Command>/.exec(registered)?.[1] || ""), process.execPath);
    assert.match(registered, /<Arguments>--version<\/Arguments>/);
    assert.match(registered, /<Settings>[\s\S]*?<Enabled>false<\/Enabled>[\s\S]*?<\/Settings>/);
    assert.match(registered, /<StartWhenAvailable>true<\/StartWhenAvailable>/);
    assert.match(registered, /<LogonTrigger[\s>]/);
    assert.match(registered, /<CalendarTrigger[\s>][\s\S]*?<Interval>PT1H<\/Interval>[\s\S]*?<Duration>P1D<\/Duration>/);
    assert.match(registered, /<MultipleInstancesPolicy>IgnoreNew<\/MultipleInstancesPolicy>/);
    assert.match(registered, /Scheduler encoding test/);
    assert.doesNotMatch(registered, /--long-run|clean\.mjs/);
  } finally {
    try {
      if (created) execFileSync("schtasks", ["/Delete", "/F", "/TN", name], options);
    } finally {
      rmSync(file, { force: true });
      rmdirSync(home);
    }
  }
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
