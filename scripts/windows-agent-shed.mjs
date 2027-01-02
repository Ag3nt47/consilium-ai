// Use the installed product for proposal, approval and execution. The sole
// synthetic service provides model replies and never opens the project.
import assert from "node:assert/strict";
import { execFile, execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, readFile, readdir, realpath, rm, stat, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { basename, dirname, isAbsolute, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { promisify } from "node:util";

const provider = "shedpilot";
const draft = {
  role: "Release Reader", purpose: "Checks the release tag", tier: "balanced",
  instructions: "Report the tag from the project notes.", tools: [], memory: ["project"],
};
const propose = "Propose a specialist agent to read release tags.";
const delegate = "Delegate the release check to our Release Reader specialist.";
const task = "Find the release tag.";
const proposal = "```agent-proposal\n" + JSON.stringify(draft) + "\n```";
const title = draft.role + " specialist (" + provider + ")";

export function modelReply(body, step) {
  assert.equal(body.model, provider);
  assert.deepEqual(body.messages.map(message => message.role), ["system", "user"]);
  const [{ content: system }, { content: prompt }] = body.messages;
  switch (step) {
    case "propose":
      assert(prompt.includes(propose));
      return proposal;
    case "delegate":
      assert(prompt.includes(delegate));
      assert(prompt.includes("- " + draft.role + ": " + draft.purpose), "The approved role was not offered");
      return "SPECIALIST: " + JSON.stringify({ role: draft.role, task, provider });
    case "specialist": {
      assert(system.includes(draft.instructions) && system.includes("Tool access: Chat."));
      assert(prompt.includes("Current task:\n" + task));
      const tags = [...prompt.matchAll(/^Release tag: (finch-[a-f0-9]{8})\r?$/gm)];
      assert.equal(tags.length, 1, "Need one project-specific tag");
      return "Next release is " + tags[0][1] + ".";
    }
    default: throw new Error("Unexpected completion");
  }
}

export function verifyTrial({ chat, journal, shed, roster, tag, answered, calls }) {
  assert.deepEqual(calls, ["propose", "delegate", "specialist"]);
  assert(journal.every(row => row.conversation === chat && row.kind !== "error"));
  const one = (sender, kind, matches) => {
    const found = journal.filter(row => row.sender === sender && row.kind === kind && matches(row));
    assert.equal(found.length, 1, "Missing or duplicate " + sender + " " + kind);
    return found[0];
  };
  const offered = one(provider, "message", row => row.text === proposal);
  const card = one("consilium", "message", row => row.requests?.length === 1);
  const [request] = card.requests;
  assert(request.includes("create the agent Release Reader, as shedpilot proposed above"));
  const yes = one("human", "message", row => row.text === "Approved: " + request);
  assert.equal(answered, yes.id);
  const ask = one("human", "message", row => row.text === delegate);
  const start = one("consilium", "system", row => row.text === title + " started a task in an isolated worktree (turn 1).");
  const report = "Next release is " + tag + ".";
  const done = one("consilium", "system", row => row.text === title + " completed its task and is reusable.\n\n" + report);
  const ack = one(provider, "message", row => row.text === "The Release Reader specialist completed its request. Its report is posted above.");
  const usage = one(provider, "seen", row => row.usage?.total_tokens === 17);
  const sequence = [offered, card, yes, ask, start, usage, done, ack];
  assert(sequence.every((row, i) => i === 0 || row.seq > sequence[i - 1].seq), "Wrong handoff order");
  assert.equal(shed.agents.length, 1);
  const [agent] = shed.agents;
  assert.equal(agent.origin, provider);
  assert.equal(agent.retired, false);
  assert.equal(agent.versions.length, 1);
  const [{ version, blueprint }] = agent.versions;
  assert.equal(version, 1);
  assert.deepEqual(blueprint, {
    role: draft.role, model_tier: draft.tier, system_prompt: draft.instructions, tool_allowlist: [],
    memory_scopes: draft.memory, voice_id: "", stereo_pan: 0,
  });
  assert.equal(roster.delegated.length, 1);
  assert.equal(roster.delegated[0].conversation, chat);
  assert.equal(roster.delegated[0].generation, ask.id);
  assert.equal(roster.specialists.length, 1);
  const [s] = roster.specialists;
  assert.deepEqual(s.blueprint, blueprint);
  assert.equal(s.conversation, chat);
  assert.equal(s.provider, provider);
  assert.equal(s.task, task);
  assert.equal(s.status, "idle");
  assert.equal(s.turn_count, 1);
  assert.equal(s.summary, report);
  assert.equal(s.last_error, null);
  return s;
}

function loopback(marker, calls) {
  let failure;
  const server = createServer(async (req, res) => {
    const reply = value => { res.setHeader("Content-Type", "application/json"); res.end(JSON.stringify(value)); };
    try {
      assert(req.headers.authorization === "Bearer " + marker, "Unexpected test provider");
      if (req.method === "GET" && req.url === "/v1/models") return reply({ data: [{ id: provider }] });
      assert(req.method === "POST" && req.url === "/v1/chat/completions");
      let body = "";
      for await (const chunk of req.setEncoding("utf8")) {
        body += chunk;
        assert(body.length < 1_000_000);
      }
      const step = ["propose", "delegate", "specialist"][calls.length];
      const content = modelReply(JSON.parse(body), step);
      calls.push(step);
      const usage = { prompt_tokens: step === "specialist" ? 13 : 19, completion_tokens: 4 };
      reply({ choices: [{ message: { role: "assistant", content } }], usage: { ...usage, total_tokens: usage.prompt_tokens + 4 } });
    } catch (error) {
      failure ??= error;
      res.writeHead(400).end();
    }
  });
  return { server, check() { if (failure) throw failure; } };
}

const run = promisify(execFile);
const read = path => readFile(path, "utf8");
const json = async path => JSON.parse(await read(path));
const save = (path, value) => writeFile(path, JSON.stringify(value), { flag: "wx" });

async function main() {
  const host = process.env;
  assert(process.platform === "win32" && host.RUNNER_OS === "Windows" && host.RUNNER_ENVIRONMENT === "github-hosted"
    && host.GITHUB_ACTIONS === "true" && isAbsolute(host.RUNNER_TEMP ?? ""), "Disposable hosted Windows required");
  const exe = join(host.LOCALAPPDATA, "Consilium", "consilium.exe");
  const fixture = await mkdtemp(join(await realpath(host.RUNNER_TEMP), "shed-"));
  const profile = join(fixture, "profile");
  const project = join(fixture, "repo");
  const env = Object.fromEntries(Object.entries(host).filter(([key]) =>
    /^(PATH|PATHEXT|USERPROFILE|APPDATA|LOCALAPPDATA|ProgramData|ProgramFiles.*|COMSPEC|TEMP|TMP|SystemRoot|WINDIR|RUNNER_OS|RUNNER_ENVIRONMENT|GITHUB_ACTIONS)$/i.test(key)));
  Object.assign(env, { CONSILIUM_DATA: profile, GIT_CONFIG_NOSYSTEM: "1", GIT_CONFIG_GLOBAL: "NUL", GIT_TERMINAL_PROMPT: "0" });
  const options = { env, cwd: fixture, timeout: 90_000 };
  const git = (dir, ...args) => execFileSync("git.exe", ["-C", dir, ...args], { ...options, encoding: "utf8" }).trim();
  const calls = [];
  const marker = randomUUID();
  const { server, check } = loopback(marker, calls);
  try {
    await new Promise((accept, reject) => server.once("error", reject).listen(0, "127.0.0.1", accept));
    await mkdir(profile);
    await mkdir(project);
    await save(join(fixture, "expected.json"), draft);
    await save(join(profile, "custom-ais.json"), [{
      id: provider, name: "Shed Pilot", model: provider, base_url: "http://127.0.0.1:" + server.address().port + "/v1", local: false,
    }]);
    await save(join(profile, "api-keys.json"), { [provider]: { key: marker } });
    await save(join(profile, "features.json"), { agent_shed: true });
    await save(join(profile, "council.json"), {
      members: [provider], default_access: "chat", live_replies: false, auto_continue: false,
      auto_run_commands: false, auto_local_backup: false, auto_install_updates: false,
      auto_update_agent_clis: false, auto_update_switchblade: false, super_harness: false,
    });
    git(project, "init", "-q", "-b", "main");
    git(project, "config", "core.autocrlf", "false");
    const tag = "finch-" + randomUUID().slice(0, 8);
    const notes = "Release tag: " + tag + "\n";
    await writeFile(join(project, "CONSILIUM.md"), notes, { flag: "wx" });
    git(project, "add", "CONSILIUM.md");
    git(project, "-c", "user.name=fixture", "-c", "user.email=fixture", "commit", "-q", "-m", "test notes");
    const head = git(project, "rev-parse", "HEAD");

    await run(exe, ["ask", propose, "--new", "--folder", project], options);
    check();
    assert.deepEqual(calls, ["propose"]);
    const dir = join(profile, "conversations");
    const names = (await readdir(dir)).filter(name => name.endsWith(".jsonl"));
    assert.equal(names.length, 1);
    const chat = names[0].slice(0, -6);
    assert(!existsSync(join(profile, "agent-shed.json")), "Proposal granted before approval");
    console.log("The installed CLI produced one proposal. No agent exists yet.");
    const before = (await read(join(dir, names[0]))).split(/\r?\n/).filter(Boolean).map(line => JSON.parse(line));
    assert(before.some(row => row.sender === provider && row.conversation === chat && row.text === proposal));
    const driver = fileURLToPath(new URL("./windows-agent-shed.ps1", import.meta.url));
    const result = await run("powershell.exe", ["-NoProfile", "-STA", "-NonInteractive", "-File", driver,
      "-Fixture", fixture, "-Conversation", chat], { ...options, timeout: 300_000 });
    console.log(result.stdout.trim());
    check();
    assert.deepEqual(calls, ["propose"], "Approval itself must not run the specialist");
    const asks = join(profile, "feature-asks");
    const marks = (await readdir(asks)).filter(name => name.endsWith(".answered"));
    assert.equal(marks.length, 1);
    const answered = await read(join(asks, marks[0]));
    const question = await json(join(asks, marks[0].replace(/\.answered$/, ".json")));
    assert.equal(question.feature, "agent_shed");
    assert.equal(question.conversation, chat);
    assert.deepEqual(question.action.draft, draft);
    await run(exe, ["ask", delegate, "--conversation", chat], options);
    check();
    const journal = (await read(join(dir, names[0]))).split(/\r?\n/).filter(Boolean).map(line => JSON.parse(line));
    assert(journal.some(row => row.id === answered && row.text === "Approved: " + question.request));
    const specialist = verifyTrial({ chat, calls, tag, journal, answered, shed: await json(join(profile, "agent-shed.json")),
      roster: await json(join(profile, "agent-roster.json")) });
    const copy = await realpath(specialist.worktree);
    assert.equal(await realpath(specialist.workspace), project);
    assert.equal(dirname(dirname(dirname(copy))), join(profile, "worktrees"));
    assert.equal(basename(dirname(copy)), specialist.id);
    assert.equal(basename(copy), basename(project));
    assert((await stat(join(copy, ".git"))).isFile());
    for (const [dir, branch] of [[project, "main"], [copy, "consilium/" + specialist.id]]) {
      assert.equal(git(dir, "branch", "--show-current"), branch);
      assert.equal(git(dir, "rev-parse", "HEAD"), head);
      assert.equal(git(dir, "status", "--porcelain"), "");
      assert.equal(await read(join(dir, "CONSILIUM.md")), notes);
    }
    const council = await json(join(profile, "council.json"));
    assert.deepEqual(council.members, [provider]);
    assert.equal(council.auto_run_commands, false);
    assert.equal(council.auto_continue, false);
    console.log("Verified one delegation, separate clean Git worktree, project-specific answer, 17-token receipt and parent acknowledgement.");
  } finally {
    server.close();
    server.closeAllConnections();
    assert.equal(await realpath(fixture), fixture);
    await rm(fixture, { recursive: true, maxRetries: 6, retryDelay: 300 });
    check();
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  main().catch(error => { console.error(error.message, error.stack?.split("\n").find(line => line.includes("windows-agent-shed.mjs:"))); process.exitCode = 1; });
}
