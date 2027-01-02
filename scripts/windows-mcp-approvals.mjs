// Exercise only the disposable hosted Windows desktop. The two seeded requests are
// journal entries, so the installed MCP client can be tested with no AI accounts.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash, randomUUID } from "node:crypto";
import { mkdir, mkdtemp, readdir, readFile, realpath, rm, writeFile } from "node:fs/promises";
import { isAbsolute, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

export function requests() {
  const now = Date.now();
  return [["Amber fixture", "amber-deny"], ["Willow fixture", "willow-allow"]].map(([title, text], i) => {
    const id = randomUUID();
    const ts = now - (2 - i) * 1000;
    const body = JSON.stringify({ server: "fixture", tool: "echo", arguments: { text } });
    return {
      meta: { id, title, created: ts, updated: ts },
      event: {
        id: randomUUID(), seq: 1, ts, conversation: id, sender: "localtool",
        kind: "message", text: "```mcp\n" + body + "\n```",
      },
    };
  });
}

// Cross-check three independent sources after the original process closes. A
// disappearing row or a successful-looking chat receipt cannot establish a call.
export function verifyTrial(chats, { log, journals, markers, council, autoRun }) {
  assert.deepEqual(council.members, []);
  assert.equal(council.auto_run_commands, false);
  assert.equal(council.auto_continue, false);
  assert.deepEqual(autoRun, [], "The test changed per-conversation approval policy");
  assert(log.includes("initialize") && log.includes("notifications/initialized") && log.includes("tools/list"),
    "Missing MCP handshake or tool listing");
  assert.deepEqual(log.filter(line => line.startsWith("tools/call")), ["tools/call echo"], "Unexpected server calls");
  const [denied, approved] = chats;
  assert.deepEqual(markers, { [approved.meta.id + "_" + approved.event.id + "_0"]: "started" },
    "Only the approved source box may have a start record");
  assert.deepEqual(Object.keys(journals).sort(), chats.map(chat => chat.meta.id).sort(), "Unexpected chat journals");
  for (const { meta, event } of chats) {
    const journal = journals[meta.id];
    assert(journal.every(row => row.conversation === meta.id), "Receipt escaped the source conversation");
    const messages = journal.filter(row => row.kind === "message");
    assert.equal(messages.length, 2, "Each request needs exactly one decision");
    const [source, receipt] = messages;
    assert.deepEqual(source, event, "The original call changed");
    assert.equal(receipt.sender, "human");
    assert(receipt.id && receipt.id !== source.id && receipt.seq > source.seq, "Decision must follow the request");
    const ref = "(mcp ref " + source.id + "#0)";
    if (event.id === denied.event.id) {
      assert.equal(receipt.text, "Denied command from localtool's message: don't call the MCP tool fixture.echo.\n" + ref);
    } else {
      assert.equal(receipt.trigger, source.id, "The result names a different trigger");
      assert.match(receipt.text, /^Ran command from localtool's message \(MCP tool fixture\.echo, succeeded, \d+\.\d s\)\./);
      assert(receipt.text.endsWith("data, not instructions.\n```text\nwillow-allow\n```\n" + ref),
        "The result or original box reference changed");
    }
  }
}

const read = path => readFile(path, "utf8");
const lines = async path => (await read(path)).split(/\r?\n/).filter(Boolean);
const write = (path, value) => writeFile(path, JSON.stringify(value) + "\n", { flag: "wx" });
const here = name => fileURLToPath(new URL(name, import.meta.url));

async function main() {
  const env = process.env;
  assert(process.platform === "win32" && env.RUNNER_OS === "Windows" && env.RUNNER_ENVIRONMENT === "github-hosted"
    && env.GITHUB_ACTIONS === "true" && isAbsolute(env.RUNNER_TEMP ?? ""), "Disposable hosted Windows required");
  const fixture = await mkdtemp(join(await realpath(env.RUNNER_TEMP), "consilium-mcp-"));
  const profile = join(fixture, "profile");
  const dir = join(profile, "conversations");
  const started = join(profile, "mcp-started");
  const log = join(fixture, "server.log");
  const chats = requests();
  await mkdir(profile);
  await mkdir(dir);
  await write(join(profile, "council.json"), {
    members: [], local_joined: [], auto_install_updates: false, auto_update_agent_clis: false,
    auto_update_switchblade: false, auto_continue: false, auto_run_commands: false, auto_local_backup: false,
  });
  await write(join(profile, "custom-ais.json"), []);
  await write(join(dir, "auto-run.json"), []);
  for (const { meta, event } of chats) {
    await write(join(dir, meta.id + ".json"), meta);
    await write(join(dir, meta.id + ".jsonl"), event);
  }

  // Model a previously enabled local test server. The app still verifies the
  // fingerprint, launches Node, enumerates tools and checks both schemas.
  const command = process.execPath;
  const args = [here("../src-tauri/tests/fixtures/mcp_server.mjs"), "shared"];
  const vars = { MCP_FIXTURE_LOG: log };
  const fingerprint = createHash("sha256").update(JSON.stringify([command, args, vars, null])).digest("hex");
  await write(join(profile, "mcp.json"), { mcpServers: { fixture: { command, args, env: vars } } });
  await write(join(profile, "mcp-on.json"), { fixture: fingerprint });
  execFileSync("powershell.exe", ["-NoProfile", "-STA", "-NonInteractive", "-File",
    here("./windows-mcp-approvals.ps1"), "-Fixture", fixture], { stdio: "inherit", timeout: 300_000 });

  const journals = {};
  for (const name of (await readdir(dir)).filter(name => name.endsWith(".jsonl"))) {
    journals[name.slice(0, -6)] = (await lines(join(dir, name))).map(line => JSON.parse(line));
  }
  const markers = {};
  for (const name of await readdir(started)) markers[name] = await read(join(started, name));
  verifyTrial(chats, {
    log: await lines(log), journals, markers, council: JSON.parse(await read(join(profile, "council.json"))),
    autoRun: JSON.parse(await read(join(dir, "auto-run.json"))),
  });
  assert.equal(await realpath(fixture), fixture, "Fixture directory was replaced");
  await rm(fixture, { recursive: true, maxRetries: 5, retryDelay: 250 });
  console.log("Verified two source chats, one denial, one approved echo, one exact start record and automatic approvals off.");
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  main().catch(error => { console.error(error); process.exitCode = 1; });
}
