// Only the installed desktop writes decisions. Check the source journals after it exits.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { mkdir, mkdtemp, readFile, readdir, realpath, rm, writeFile } from "node:fs/promises";
import { isAbsolute, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

export function fixtures() {
  const now = Date.now();
  return [
    ["Amber review", '```computer-control\n{"action":"inspect","reason":"Read the Amber example window"}\n```'],
    ["Willow notes", "Willow has no pending actions"],
  ].map(([title, text], i) => {
    const id = randomUUID(), ts = now - (2 - i) * 2000;
    return {
      meta: { id, title, created: ts, updated: ts },
      event: { id: randomUUID(), seq: 1, ts, conversation: id, sender: "localreader", kind: "message", text },
    };
  });
}

export function verify(chats, { journals, starts, council, autoRun }, begin, end) {
  assert.deepEqual(council.members, []);
  assert.equal(council.auto_run_commands, false);
  assert.equal(council.auto_continue, false);
  assert.deepEqual(autoRun, []);
  assert.deepEqual(starts, [], "A denied request must leave no action start record");
  assert.deepEqual(Object.keys(journals).sort(), chats.map(c => c.meta.id).sort());
  const [source, other] = chats;
  for (const { meta, event } of chats) {
    const rows = journals[meta.id];
    assert.deepEqual(rows[0], event);
    assert(rows.every((r, i) => r.seq === i + 1 && r.conversation === meta.id));
    assert(rows.slice(1).every(r => r.id && r.id !== event.id && r.ts >= begin && r.ts <= end));
  }
  const amber = journals[source.meta.id];
  assert.equal(amber.length, 2);
  const decision = amber[1];
  assert.equal(decision.kind, "message");
  assert.equal(decision.sender, "human");
  assert.equal(decision.text, "Denied computer control from localreader's message.\n(computer-control ref "
    + source.event.id + "#0)");
  assert.deepEqual(decision.to ?? [], []);
  const willow = journals[other.meta.id];
  assert(willow.length <= 2);
  if (willow.length === 2) {
    const report = willow[1];
    assert.equal(report.sender, "consilium");
    assert.equal(report.kind, "system");
    assert.match(report.text, /^Startup check on /);
    assert(report.text.includes("nobody is in the council yet."));
    assert(!report.text.includes("computer-control ref"));
  }
}

async function run() {
  const env = process.env;
  assert(process.platform === "win32" && env.RUNNER_OS === "Windows" && env.RUNNER_ENVIRONMENT === "github-hosted"
    && env.GITHUB_ACTIONS === "true" && env.GITHUB_REPOSITORY === "Ag3nt47/consilium-ai" && isAbsolute(env.RUNNER_TEMP ?? ""),
    "Only a disposable hosted Windows runner can run this test");
  const root = await mkdtemp(join(await realpath(env.RUNNER_TEMP), "consilium-inbox-"));
  const profile = join(root, "profile"), dir = join(profile, "conversations");
  const read = path => readFile(path, "utf8");
  const write = (path, value) => writeFile(path, JSON.stringify(value) + "\n", { flag: "wx" });
  const chats = fixtures();
  try {
    await mkdir(dir, { recursive: true });
    await writeFile(join(profile, "last-version.txt"), env.VERSION, { flag: "wx" });
    await write(join(profile, "council.json"), {
      members: [], local_joined: [], auto_install_updates: false, auto_update_agent_clis: false,
      auto_update_switchblade: false, auto_continue: false, auto_run_commands: false, auto_local_backup: false,
    });
    await write(join(profile, "features.json"), { terminal_watch: true });
    await write(join(profile, "custom-ais.json"), []);
    await write(join(dir, "auto-run.json"), []);
    for (const { meta, event } of chats) {
      await write(join(dir, meta.id + ".json"), meta);
      await write(join(dir, meta.id + ".jsonl"), event);
    }
    const begin = Date.now();
    execFileSync("powershell.exe", ["-STA", "-NoProfile", "-NonInteractive", "-File",
      fileURLToPath(new URL("./windows-inbox-control.ps1", import.meta.url)), "-Fixture", root],
      { stdio: "inherit", timeout: 300_000 });
    const journals = {};
    for (const name of (await readdir(dir)).filter(s => s.endsWith(".jsonl"))) {
      journals[name.slice(0, -6)] = (await read(join(dir, name))).trim().split(/\r?\n/).map(line => JSON.parse(line));
    }
    const starts = [];
    for (const name of ["computer-control-started", "run-started", "mcp-started"]) {
      if ((await readdir(profile)).includes(name)) starts.push(...await readdir(join(profile, name)));
    }
    verify(chats, { journals, starts, council: JSON.parse(await read(join(profile, "council.json"))),
      autoRun: JSON.parse(await read(join(dir, "auto-run.json"))) }, begin, Date.now());
    console.log("Verified both original messages, one exact denial in Amber, no starts and unchanged automatic approval policy.");
  } finally {
    assert.equal(await realpath(root), root);
    await rm(root, { recursive: true, maxRetries: 5, retryDelay: 250 });
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  run().catch(error => { console.error(error); process.exitCode = 1; });
}
