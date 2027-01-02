// Disposable packaged CLI trial. No model output is evaluated as shell code.
import { execFile, spawnSync } from "node:child_process";
import { createHash, randomUUID } from "node:crypto";
import { createReadStream, existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync,
  readdirSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { join, parse, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { promisify } from "node:util";
import { reviewAndApprove, outcomes, output } from "./local-edit-approval.mjs";

const windows = process.platform === "win32";
const modelId = "qwen2.5-coder-0.5b-instruct";
const windowTokens = 8192;
const request = "Edit widget.ts and change only the shade from jade to your choice of blue, cyan or navy. Use one EDIT with SEARCH and REPLACE.";
const old = 'export const shade = "jade";';
const original = '// café\r\n' + old + '\r\nexport const count = 7;\r\n';
const revision = original.replace("count = 7", "count = 8");
const hash = data => createHash("sha256").update(data).digest("hex");
const digest = hash(original);
const fence = "\x60\x60\x60";

function check(test, message) {
  if (!test) throw new Error(message);
}

function regular(file) {
  const stat = lstatSync(file);
  check(stat.isFile() && stat.nlink === 1 && stat.size > 0 && stat.size <= 512 * 1024, "Unexpected trial file.");
  return readFileSync(file, "utf8");
}

async function verify(file, expected) {
  const sha = createHash("sha256");
  for await (const part of createReadStream(file)) sha.update(part);
  check(sha.digest("hex") === expected, "Package or model identity changed.");
}

export function verifyPending({ rows, log, response, usage, tool, win = windows }) {
  // Independently allow only the three complete edits requested in the synthetic project.
  const replacement = ["blue", "cyan", "navy"].map(color => old.replace("jade", color)).find(line =>
    response === ["EDIT: widget.ts", "<<<<<<< SEARCH", old, "=======", line, ">>>>>>> REPLACE"].join("\n"));
  check(replacement, "Model did not emit one complete allowed EDIT.");
  const input = [old, "---- replace with ----", replacement].join("\n");
  const command = win
    ? ["powershell", "@'", input, "'@ | & \"" + tool + "\" 'widget.ts' '" + digest + "'"]
    : ["bash", "bash \"" + tool + "\" 'widget.ts' '" + digest + "' <<'EDIT'", input, "EDIT"];
  const expected = fence + command.join("\n") + "\n" + fence;
  const messages = rows.filter(row => row.kind === "message");
  const [ask, answer] = messages;
  check(messages.length === 2 && ask.sender === "human" && ask.text === request && ask.id &&
    ask.to?.length === 1 && ask.to[0] === "quota" && answer.sender === "qwen" &&
    answer.trigger === ask.id && answer.id && answer.id !== ask.id, "Unexpected question or reply binding.");
  check(rows.every((r, i) => r.seq === i + 1 && r.conversation === ask.conversation &&
    ["message", "seen", "system"].includes(r.kind)) && ask.conversation &&
    rows.some(r => r.sender === "consilium" && r.kind === "system" &&
      r.text === "Qwen is on and is taking Quota's turn." && r.seq > ask.seq && r.seq < answer.seq),
  "Missing ranked local takeover or unexpected receipt.");
  check(answer.text === expected, "The pending command differed from the exact script, path, file revision or replacement.");
  check(log.length === 1 && log[0].agent === "Qwen" && log[0].model === modelId &&
    log[0].conversation === ask.conversation && log[0].requests === 1 && log[0].outcome === "answered" &&
    log[0].boxes_posted === 1 && log[0].window_tokens === windowTokens &&
    usage.prompt_tokens > 0 && usage.completion_tokens > 0 &&
    log[0].prompt_tokens === usage.prompt_tokens && log[0].reply_tokens === usage.completion_tokens,
  "Local work log did not confirm a single model request and posted command.");
  return { input, edited: original.replace(old, replacement) };
}

function environment(root) {
  function folder(name) {
    const path = join(root, name);
    mkdirSync(path, { mode: 0o700 });
    return path;
  }
  const home = folder("home"), temp = folder("temp"), data = folder("profile");
  const env = {
    HOME: home, TMP: temp, TEMP: temp, TMPDIR: temp, LANG: "C.UTF-8", PATH: "/usr/bin:/bin",
    CONSILIUM_DATA: data, CONSILIUM_SKILLS_DIR: join(data, "skills"), USER: "fixture",
    XDG_CONFIG_HOME: folder("config"), XDG_DATA_HOME: folder("data"), XDG_CACHE_HOME: folder("cache"),
    XDG_STATE_HOME: folder("state"), XDG_RUNTIME_DIR: folder("runtime"), GIT_CEILING_DIRECTORIES: root,
    GIT_CONFIG_NOSYSTEM: "1", GIT_ALLOW_PROTOCOL: "none", GIT_TERMINAL_PROMPT: "0",
    HTTP_PROXY: "http://127.0.0.1:1", HTTPS_PROXY: "http://127.0.0.1:1", NO_PROXY: "127.0.0.1",
  };
  if (windows) {
    const system = join(process.env.SystemRoot, "System32");
    Object.assign(env, { USERPROFILE: home, USERNAME: "fixture", HOMEDRIVE: parse(home).root.slice(0, 2),
      HOMEPATH: home.slice(2), APPDATA: folder("roaming"), LOCALAPPDATA: folder("local"),
      ProgramFiles: process.env.ProgramFiles, ProgramData: folder("programData"), SystemRoot: process.env.SystemRoot,
      WINDIR: process.env.SystemRoot, ComSpec: join(system, "cmd.exe"), SystemDrive: parse(system).root.slice(0, 2),
      PATH: [system, join(process.env.ProgramFiles, "Git", "cmd")].join(";"), PATHEXT: ".COM;.EXE;.BAT;.CMD",
      PSModulePath: join(system, "WindowsPowerShell", "v1.0", "Modules"), POWERSHELL_TELEMETRY_OPTOUT: "1" });
  }
  return { env, data, project: folder("project") };
}

function exerciseEditor({ env, project }, tool, input, edited) {
  // Use a fixed invocation with data on stdin. Never execute the journal or feed it to a shell.
  const target = join(project, "widget.ts");
  const checkSource = expected => check(regular(target) === expected, "Unexpected project bytes.");
  const run = () => {
    const variables = { ...env, EDIT_SCRIPT: tool, EDIT_DIGEST: digest };
    const exe = windows ? join(env.SystemRoot, "System32", "WindowsPowerShell", "v1.0", "powershell.exe") : "/bin/bash";
    const command = windows ? ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "RemoteSigned", "-Command",
      "$input | & $env:EDIT_SCRIPT 'widget.ts' $env:EDIT_DIGEST; exit $LASTEXITCODE"] : [tool, "widget.ts", digest];
    const began = Date.now();
    const result = spawnSync(exe, command, { input: input + "\n", cwd: project, env: variables, windowsHide: true,
      timeout: windows ? 90000 : 20000, encoding: "utf8", maxBuffer: 65536 });
    console.log("Packaged editor", { elapsedMs: Date.now() - began, status: result.status,
      signal: result.signal, error: result.error?.code });
    check(!result.error && result.signal === null, "Editor did not return a process exit status.");
    return result;
  };
  const refuse = expected => {
    const result = run();
    check(result.status === 1 && (result.stderr + result.stdout).includes("Could not verify the original widget.ts"),
      "Expected a stale revision refusal.");
    checkSource(expected);
  };
  checkSource(original);
  writeFileSync(target, revision);
  refuse(revision);
  writeFileSync(target, original);
  const fresh = run();
  check(fresh.status === 0 && fresh.stdout.trim() === "Changed widget.ts at line 2. Check it: git diff -- widget.ts",
    "Expected one successful replacement.");
  checkSource(edited);
  refuse(edited);
  console.log("Emitted editor refused an unrelated equal-size change, applied line 2 once and refused replay.",
    "UTF-8 and CRLF preserved. SHA256", hash(edited));
}

async function provider(generate) {
  const marker = randomUUID();
  const state = { failures: 0, primary: 0, edits: 0, quizzes: 0, receiptCalls: 0 };
  const server = createServer(async (req, res) => {
    const send = (status, body) => {
      res.writeHead(status, { "Content-Type": "application/json" });
      res.end(JSON.stringify(body));
    };
    try {
      check(req.headers.host === "127.0.0.1:" + server.address().port && !req.headers.origin, "Unexpected HTTP client.");
      if (req.method === "GET" && req.url === "/v1/models") return send(200, { data: [{ id: modelId }] });
      if (req.method === "GET" && req.url === "/props") return send(200, { n_ctx: windowTokens });
      if (req.method !== "POST" || req.url !== "/v1/chat/completions") return send(404, {});
      const parts = [];
      let size = 0;
      for await (const part of req) {
        check((size += part.length) <= 128 * 1024, "Oversized request.");
        parts.push(part);
      }
      const body = JSON.parse(Buffer.concat(parts).toString("utf8"));
      const [system, user] = body.messages;
      check(body.messages.length === 2 && system.role === "system" && user.role === "user" &&
        typeof system.content === "string" && typeof user.content === "string" && !body.stream, "Unexpected prompt structure.");
      if (body.model === "quota" && req.headers.authorization === "Bearer " + marker) {
        check(user.content.includes(request) && !user.content.includes(old), "Unexpected primary prompt.");
        state.primary++;
        return send(429, { error: { message: "Fixture quota exceeded." } });
      }
      check(body.model === modelId && !req.headers.authorization, "Expected a keyless Qwen request.");
      const respond = (content, usage) => send(200, {
        model: modelId, choices: [{ index: 0, message: { role: "assistant", content }, finish_reason: "stop" }], usage,
      });
      if (user.content.startsWith("Before you start work, show that you have read the rules.") && body.max_tokens === 700) {
        state.quizzes++;
        return respond("This synthetic readiness check is separate from the task.");
      }
      if (state.readyForReceipt) {
        check(++state.receiptCalls === 1 && user.content.includes(output) && user.content.includes("exit 0, succeeded"),
          "Unexpected follow-up or incomplete command result.");
        const { response, usage } = await generate(body.messages, true);
        check(outcomes.includes(response), "Unexpected receipt reply.");
        state.receipt = response;
        return respond(response, usage);
      }
      const source = "widget.ts (the whole file):\n<<<FILE\n" + original.trimEnd().replaceAll("\r\n", "\n") + "\nFILE>>>";
      check(user.content.includes(request) && user.content.includes(source), "Missing exact local request or source.");
      check(++state.edits === 1 && state.primary > 0, "Unexpected model retry or missing quota control.");
      const { response, usage } = await generate(body.messages);
      state.response = response;
      state.usage = usage;
      return respond(response, usage);
    } catch (error) {
      state.failures++;
      console.error("Trial provider refused a request.", error.name,
        /^(Missing exact|Unexpected |Expected a keyless|Oversized request|The full installed|Incomplete model)/.test(error.message)
          ? error.message.slice(0, 80) : "HTTP or inference error");
      send(400, {});
    }
  });
  await new Promise((ready, fail) => server.once("error", fail).listen(0, "127.0.0.1", ready));
  return { server, marker, state, base_url: "http://127.0.0.1:" + server.address().port + "/v1" };
}

async function trial(binary, root, generate) {
  const fixture = environment(root);
  const { data, project, env } = fixture;
  const { server, marker, state, base_url } = await provider(generate);
  const save = (name, value) => writeFileSync(join(data, name), JSON.stringify(value), { flag: "wx", mode: 0o600 });
  const records = file => regular(file).trimEnd().split("\n").map(line => JSON.parse(line));
  try {
    const source = join(project, "widget.ts");
    writeFileSync(source, original, { flag: "wx" });
    save("council.json", { members: ["quota", "qwen"], local_joined: ["qwen"], local_ai_favorite: "qwen",
      auto_local_backup: true, default_access: "chat", access: { qwen: "read" }, auto_install_updates: false,
      auto_update_agent_clis: false, auto_update_switchblade: false, auto_continue: false, auto_run_commands: false,
      local_focus: true, local_work_log: true, live_replies: false, super_harness: false });
    save("custom-ais.json", [{ base_url, id: "quota", name: "Quota", model: "quota", local: false },
      { base_url, id: "qwen", name: "Qwen", model: modelId, local: true }]);
    save("api-keys.json", { quota: { key: marker } });
    let status = 0;
    try {
      // Custom names load when the engine opens, after --to is parsed. Let the two-member council route this turn.
      await promisify(execFile)(binary, ["ask", request, "--new", "--folder", project],
        { cwd: root, env, windowsHide: true, timeout: 155000, maxBuffer: 512 * 1024 });
    } catch (error) { status = error.code || -1; }
    console.log("Installed ask", { status, primary: state.primary, quizzes: state.quizzes, edits: state.edits, failures: state.failures });
    const dir = join(data, "conversations");
    check(existsSync(dir), "The installed CLI stopped before opening its conversation.");
    const chats = readdirSync(dir).filter(name => name.endsWith(".jsonl"));
    check(chats.length === 1, "Expected one trial conversation.");
    const rows = records(join(dir, chats[0]));
    console.log("Journal", rows.map(r => [r.seq, r.sender, r.kind, r.text?.length, r.trigger === rows.find(r => r.sender === "human")?.id]));
    check(status === 0 && !state.failures && state.edits === 1 && state.response, "Installed local turn failed.");
    const log = records(join(data, "logs", "local-work.jsonl"));
    console.log("Local turns", log.map(r => [r.requests, r.boxes_posted, r.outcome, r.window_tokens, r.prompt_tokens, r.reply_tokens]));
    const tool = join(env.CONSILIUM_SKILLS_DIR, "tools", windows ? "edit-file.ps1" : "edit-file.sh");
    const { input, edited } = verifyPending({ rows, log, response: state.response, usage: state.usage, tool });
    const started = join(data, "run-started");
    check((!existsSync(started) || !readdirSync(started, { recursive: true }).length) &&
      JSON.parse(regular(join(data, "council.json"))).auto_run_commands === false &&
      regular(source) === original, "The proposal must remain pending without a write or start.");
    check(hash(regular(tool).replaceAll("\r\n", "\n")) === (windows
      ? "803bdaf69a841d5c0d4450f47f517f7f399b3ce3fb805c651478bfd861a0a5f8"
      : "86d4c780e642bdec669c6130ec8ade486246d42d5285f7bb8d133abd55fff535"), "Unexpected emitted editor.");
    console.log("Exact pending command matched the model, file, raw SHA256 and packaged helper. Zero app command starts.");
    // Keep the project untouched until the app reviews this exact pending command.
    // Exercise the independent stale/fresh/replay controls on a separate copy.
    const control = join(root, "editor-control");
    mkdirSync(control, { mode: 0o700 });
    writeFileSync(join(control, "widget.ts"), original, { flag: "wx" });
    exerciseEditor({ env, project: control }, tool, input, edited);
    save("features.json", { repair_feedback: true });
    await reviewAndApprove({ binary, root, env, earlier: rows, original, edited, tool, state });
  } finally {
    server.close();
    server.closeAllConnections();
  }
}

// Attempt every cleanup step. A secondary profile-lock error must not hide a
// failed assertion, and a cleanup failure alone must still fail the trial.
export async function withTrialCleanup(run, steps) {
  const errors = [];
  let result;
  try { result = await run(); }
  catch (error) { errors.push(error); }
  console.log("Cleanup started.");
  for (const [label, clean] of steps) {
    try {
      await clean();
      console.log(label);
    } catch (error) {
      console.warn("Cleanup failed", label, error?.code ?? error?.name);
      errors.push(error);
    }
  }
  if (errors.length) throw errors[0];
  return result;
}

// The edit and the receipt each get one fresh sequence. Release it explicitly
// before its context, even on failure. In the pinned binding, disposing the
// completion alone does not await sequence disposal.
export async function withFreshCompletion(model, LlamaCompletion, generate) {
  const context = await model.createContext({ contextSize: windowTokens, batchSize: 256, threads: 2, sequences: 1 });
  const cleanup = [["Inference context disposed.", () => context.dispose()]];
  return withTrialCleanup(async () => {
    const sequence = context.getSequence();
    cleanup.unshift(["Inference sequence disposed.", () => sequence.dispose()]);
    const completion = new LlamaCompletion({ contextSequence: sequence });
    cleanup.unshift(["Completion disposed.", () => completion.dispose()]);
    return generate(completion);
  }, cleanup);
}

async function main() {
  const { GITHUB_ACTIONS, RUNNER_ENVIRONMENT, GITHUB_REPOSITORY, RUNNER_TEMP } = process.env;
  check(GITHUB_ACTIONS === "true" && RUNNER_ENVIRONMENT === "github-hosted" &&
    GITHUB_REPOSITORY === "Ag3nt47/consilium-ai", "Use the hosted disposable local edit job.");
  const binary = realpathSync(process.argv[2]);
  const pin = { linux: "dce826ed94bc19cacb001b9e6ecd7595b02c8a360712e901a8ab6f086e226dfa",
    darwin: "ab3b34fba49e9c9a9e2395c15a36bfc4152802b0df1d1a7072bef03d3bedd0f2",
    win32: "2093d007b9c5b655149e1dfcb4e4c8884e55462ebb06dc68b2b5d25b69dade35" }[process.platform];
  await verify(binary, pin);
  const base = resolve(RUNNER_TEMP, "edit-model");
  const weights = join(base, "qwen.gguf");
  check(lstatSync(weights).size === 491400064, "Unexpected model size.");
  await verify(weights, "1d9614638d18024d0fbb36575a15f1302a3adf044df10345688ec4f6e1c4ff32");
  console.log("Verified published Consilium 0.6.26 executable and pinned Qwen2.5-Coder 0.5B Instruct Q4_K_M.");
  const local = createRequire(join(base, "package.json"));
  const { getLlama, LlamaCompletion } = await import(pathToFileURL(local.resolve("node-llama-cpp")).href);
  // Apple silicon ships the Metal build only. Request zero model layers on the GPU on every OS.
  const gpu = process.platform === "darwin" ? "metal" : false;
  const llama = await getLlama({ gpu, build: "never", usePrebuiltBinaries: true, skipDownload: true, progressLogs: false });
  const model = await llama.loadModel({ modelPath: weights, gpuLayers: 0 });
  const root = realpathSync(mkdtempSync(join(RUNNER_TEMP, "edit-proof-")));
  await withTrialCleanup(async () => {
    // Qwen samples the entire diff. Constrain the protocol and allow a real choice of replacement.
    const start = 'EDIT: widget.ts\n<<<<<<< SEARCH\n' + old + '\n=======\nexport const shade = "';
    const end = '";\n>>>>>>> REPLACE';
    const grammar = await llama.createGrammar({ grammar: 'root ::= ' + JSON.stringify(start) +
      ' ("blue" | "cyan" | "navy") ' + JSON.stringify(end) + '\n' });
    const acknowledgment = await llama.createGrammar({
      grammar: "root ::= " + outcomes.map(value => JSON.stringify(value)).join(" | ") + "\n",
    });
    await trial(binary, root, async (messages, receipt = false) => {
      const prompt = messages.map(({ role, content }) => "<|im_start|>" + role + "\n" + content + "<|im_end|>\n")
        .join("") + "<|im_start|>assistant\n";
      const tokens = model.tokenize(prompt, true);
      check(tokens.length + 128 < windowTokens, "The full installed prompt exceeds the context.");
      let count = 0;
      const { response, metadata } = await withFreshCompletion(model, LlamaCompletion, completion =>
        completion.generateCompletionWithMeta(tokens, {
          grammar: receipt ? acknowledgment : grammar, temperature: 0, seed: 42, maxTokens: 128,
          disableContextShift: true, onToken: part => { count += part.length; },
        }));
      check(count > 0 && metadata.stopReason === "eogToken", "Incomplete model response.");
      const usage = { prompt_tokens: tokens.length, completion_tokens: count, total_tokens: tokens.length + count };
      console.log("Qwen constrained generation", usage, "response SHA256", hash(response));
      return { response, usage };
    });
    await verify(binary, pin);
    console.log("Installed executable unchanged after exit.");
  }, [
    ["Trial files removed.", () => rmSync(root, { recursive: true, force: true, maxRetries: windows ? 12 : 4 })],
    ["Qwen model disposed.", () => model.dispose()],
    ["Llama runtime disposed.", () => llama.dispose()],
  ]);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.once("exit", code => console.log("Node exit event", code));
  await main();
}
