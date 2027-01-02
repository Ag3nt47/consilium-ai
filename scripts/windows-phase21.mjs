// Installed Windows trial for Document 1, Phase 21. A single made-up chat,
// no providers, and two local features. Never send the generated examples.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { mkdir, mkdtemp, readFile, realpath, rm, writeFile } from "node:fs/promises";
import { basename, isAbsolute, join, resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath, pathToFileURL } from "node:url";

const masks = ["an API key", "a GitHub token", "a cloud access key", "a password in an address", "a password setting", "a private key"];
const holds = ["deleting a folder", "a downloaded script", "publishing", "wiping a disk"];
const guards = [...masks.map(item => "masks " + item), ...holds.map(item => "holds " + item)];
const conversations = ["one question", "a short talk", "a day of work", "a week of work"];
const positive = value => Number.isSafeInteger(value) && value > 0;

export function verifyBenchmark(runs, version, commit, start, end) {
  assert.equal(runs.length, 2, "One automatic and one requested run required");
  assert(start <= runs[0].ts && runs[0].ts < runs[1].ts && runs[1].ts <= end);
  assert.equal(runs[0].version, runs[1].version);
  for (const run of runs) {
    const label = /^(\d+\.\d+\.\d+) #[1-9]\d* \(([0-9a-f]{12})\)$/.exec(run.version);
    assert(label && label[1] === version && label[2] === commit.slice(0, 12), "Unexpected benchmark build");
    assert.deepEqual(run.guards, guards.map(name => ({ name, held: true })));
    const cloud = run.measured.filter(row => row.name.startsWith("cloud AI, "));
    assert.deepEqual(cloud.map(row => row.name), conversations.map(name => "cloud AI, " + name));
    assert.deepEqual(cloud.map(row => row.messages), [1, 20, 120, 600]);
    for (const row of cloud) {
      assert([row.system_chars, row.transcript_chars, row.full_chars, row.build_us].every(positive));
    }
    const long = cloud[3];
    const sent = long.system_chars + long.transcript_chars;
    assert(long.full_chars > 2 * sent && long.transcript_chars < 60_000, "Missing long-history reduction");
    assert.equal(run.week.median_us, long.build_us);
    assert(positive(run.week.buffer_bytes) && run.week.buffer_bytes >= sent);
    assert(Number.isFinite(run.week.builds_per_second) && run.week.builds_per_second > 0);
  }
  const sizes = run => run.measured.map(({ name, messages, system_chars, transcript_chars, full_chars }) =>
    [name, messages, system_chars, transcript_chars, full_chars]);
  assert.deepEqual(sizes(runs[0]), sizes(runs[1]), "The prompt sizes changed");
}

export function verifyRatings(ratings, answer, start, end) {
  assert.equal(ratings.length, 2);
  assert(start <= ratings[0].ts && ratings[0].ts <= ratings[1].ts && ratings[1].ts <= end);
  ratings.forEach((row, index) => {
    assert(positive(row.ts));
    // Exact field comparison also rejects any saved prompt, answer or preview.
    assert.deepEqual(row, {
      kind: "answer", ts: row.ts, event: answer.id, agent: answer.sender,
      request: "data", good: index === 0, reason: null,
    });
  });
}

export function verifyCases(json, csv, marker) {
  for (const output of [json, csv]) {
    assert([marker, "Orchid", "Fern", "2035-03-18", "96857213"].every(value => !output.includes(value)),
      "A supplied value reached generated records");
  }
  const records = json.trim().split(/\r?\n/).map(line => JSON.parse(line));
  assert.equal(records.length, 18);
  for (const row of records) assert.deepEqual(Object.keys(row).sort(), ["day", "label"]);
  for (const [field, values] of [["day", [null, "2024-02-29", "2023-02-30"]], ["label", [null, "O'Neill", "=1+1"]]]) {
    for (const value of values) assert(records.some(row => row[field] === value), "Missing " + field + " case");
  }
  // The last count column is numeric. The short second input row omits it.
  // Check the actual bytes of the large integer before any number conversion.
  const [head, ...rows] = csv.trim().split(/\r?\n/);
  assert.equal(head, "count,flag");
  assert.equal(rows.length, 9);
  assert.deepEqual(rows.map(line => line.split(",")[0]).filter((_, i) => ![1, 3, 5].includes(i)),
    ["", "0", "-1", "2147483648", "9007199254740993", "12"]);
  assert.deepEqual([1, 3, 5].map(i => rows[i].split(",")[1]), ["", "true", "1"]);
  assert(rows.every(row => /^-?\d*,(?:true|false|1)?$/.test(row)));
}

// startup_check::run may finish before the window closes. It always posts
// its own report to the newest chat, even when that chat has no AI members.
export function verifyJournal(rows, question, answer, version, marker, start, end) {
  assert.deepEqual(rows.slice(0, 2), [question, answer]);
  if (rows.length === 2) return;
  assert.equal(rows.length, 3, "Only the ordinary startup report may follow the answer");
  const report = rows[2];
  assert(report.id && report.id !== question.id && report.id !== answer.id);
  assert(positive(report.ts) && start <= report.ts && report.ts <= end);
  assert.deepEqual(report, {
    id: report.id, seq: answer.seq + 1, ts: report.ts, conversation: question.conversation,
    sender: "consilium", kind: "system", to: [], text: report.text, requests: [], add_ai: [],
  });
  const [heading, ...details] = report.text.split("\n");
  assert(heading.startsWith("Startup check on ") && heading.includes(" (Consilium " + version + "): "));
  assert(details.includes("· AIs: nobody is in the council yet.") && !report.text.includes(marker));
  assert(details.every(line => /^[✓!✗·] .+/.test(line)));
}

const read = path => readFile(path, "utf8");
const lines = async path => (await read(path)).trim().split(/\r?\n/).map(line => JSON.parse(line));
const write = (path, data) => writeFile(path, JSON.stringify(data) + "\n", { flag: "wx" });

// WebView2 can retain file handles after the app exits. Retry only cleanup,
// rechecking the root before each attempt. Total backoff is at most 16.5 s.
export async function removeFixture(fixture, { canonical = realpath, remove = rm, wait = delay } = {}) {
  assert.match(basename(fixture), /^consilium-measure-[A-Za-z0-9]{6}$/);
  for (let attempt = 1; ; attempt++) {
    assert.equal(await canonical(fixture), fixture, "Fixture path changed");
    try {
      await remove(fixture, { recursive: true });
      return;
    } catch (error) {
      if (attempt > 10 || !["EBUSY", "ENOTEMPTY", "EPERM", "EMFILE", "ENFILE"].includes(error.code)) throw error;
      await wait(300 * attempt);
    }
  }
}

// Filesystem errors may have no caller frame. Keep paths and fixture data out of logs.
export function failureMessage(stage, error) {
  const code = /^E[A-Z_0-9]{1,32}$/.test(error.code) ? error.code : "Error";
  const operation = /^[a-z]{2,20}$/.test(error.syscall ?? "") ? " " + error.syscall : "";
  const location = error.stack?.match(/\bat [^\n]*?(windows-phase21\.mjs:\d+:\d+)/)?.[1];
  return "Phase 21 " + stage + " failed: " + code + operation + (location ? " at " + location : "");
}

function fail(stage, error) {
  console.error(failureMessage(stage, error));
  process.exitCode = 1;
}

async function main() {
  const host = process.env;
  assert(process.platform === "win32" && host.RUNNER_OS === "Windows" && host.RUNNER_ENVIRONMENT === "github-hosted"
    && host.GITHUB_ACTIONS === "true" && isAbsolute(host.RUNNER_TEMP ?? ""), "Disposable hosted Windows required");
  const fixture = await mkdtemp(join(await realpath(host.RUNNER_TEMP), "consilium-measure-"));
  const profile = join(fixture, "profile");
  const chats = join(profile, "conversations");
  const marker = randomUUID();
  const conversation = randomUUID();
  const ts = Date.now() - 5000;
  const question = { id: randomUUID(), conversation, seq: 1, ts, sender: "human", kind: "message", text: "Sum the rows in table " + marker };
  const answer = { id: randomUUID(), conversation, seq: 2, ts: ts + 1000, sender: "fixture", kind: "message", text: "Total for " + marker };
  const journal = join(chats, conversation + ".jsonl");
  try {
    await mkdir(profile);
    await mkdir(chats);
    // This chat belongs to the installed build. Without this plain-text file,
    // announce_update treats any existing chat as an upgrade and appends a notice.
    const lastVersion = join(profile, "last-version.txt");
    await writeFile(lastVersion, host.VERSION, { flag: "wx" });
    await write(join(profile, "council.json"), {
      members: [], local_joined: [], auto_install_updates: false, auto_update_agent_clis: false,
      auto_update_switchblade: false, auto_continue: false, auto_run_commands: false, auto_local_backup: false,
    });
    await write(join(profile, "custom-ais.json"), []);
    await write(join(profile, "features.json"), { efficiency_benchmark: true, private_ratings: true });
    await write(join(chats, conversation + ".json"), { id: conversation, title: "Measurement fixture", created: ts, updated: answer.ts });
    await writeFile(journal, JSON.stringify(question) + "\n" + JSON.stringify(answer) + "\n", { flag: "wx" });
    await write(join(fixture, "inputs.json"), {
      preview: answer.text,
      json: JSON.stringify([{ label: "Orchid " + marker, day: "2035-03-18" }]),
      csv: "count,flag,count\nOrchid " + marker + ",true,96857213\nFern " + marker,
    });
    const env = Object.fromEntries(Object.entries(host).filter(([key]) =>
      /^(PATH|PATHEXT|USERPROFILE|APPDATA|LOCALAPPDATA|ProgramData|ProgramFiles.*|COMSPEC|TEMP|TMP|SystemRoot|WINDIR|RUNNER_OS|RUNNER_TEMP|RUNNER_ENVIRONMENT|GITHUB_ACTIONS)$/i.test(key)));
    const start = Date.now();
    execFileSync("powershell.exe", ["-NoProfile", "-STA", "-NonInteractive", "-File",
      fileURLToPath(new URL("./windows-phase21.ps1", import.meta.url)), "-Fixture", fixture],
      { cwd: fixture, env, stdio: "inherit", timeout: 360_000 });
    const end = Date.now();
    const runs = await lines(join(profile, "evals", "benchmark.jsonl"));
    verifyBenchmark(runs, host.VERSION, host.COMMIT, start, end);
    const long = runs[0].measured.find(row => row.name === "cloud AI, a week of work");
    console.log("Verified two benchmark runs for", runs[0].version, "and all ten guards per run.");
    console.log("600 messages, characters sent", long.system_chars + long.transcript_chars, "versus full", long.full_chars);
    verifyRatings(await lines(join(profile, "ratings.jsonl")), answer, start, end);
    verifyCases(await read(join(fixture, "cases.txt")), await read(join(fixture, "cases.csv")), marker);
    assert.equal(await read(lastVersion), host.VERSION);
    const rows = await lines(journal);
    console.log("Journal events after the two fixture messages:", rows.length - 2);
    verifyJournal(rows, question, answer, host.VERSION, marker, start, end);
    console.log("Source messages unchanged. Verified startup reports:", rows.length - 2);
    const council = JSON.parse(await read(join(profile, "council.json")));
    assert.deepEqual(council.members, []);
    assert.equal(council.auto_run_commands, false);
    assert.equal(council.auto_continue, false);
    console.log("Verified 18 JSON records, nine CSV records, two private rating decisions and the two original messages.");
  } catch (error) {
    fail("trial", error);
  } finally {
    await removeFixture(fixture).catch(error => fail("fixture cleanup", error));
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  main().catch(error => fail("setup", error));
}
