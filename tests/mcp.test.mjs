import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import {
  MCP_LANG, STATES, argsFromText, callAnswer, callHead, canSwitch, commandWords, draftFrom, formFor, formProblem, quantForm, ignoredWords,
  isLocalMcpRequest, isMcpCall, mcpRef, parseMcpCall, reasonWords, saveNote, sortServers, stateAbout, stateLabel, summaryWords, toolsWords,
} from "../src/mcp.mjs";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

const server = (over = {}) => ({
  name: "files", state: "running", on: true, reason: null, command: "npx", args: ["-y", "@modelcontextprotocol/server-filesystem", "/projects/my notes"],
  env: [], cwd: null, server: "secure-filesystem-server 1.0.0", protocol: "2025-11-25",
  tools: [
    { name: "read_text_file", description: "Read the complete contents of a file as text.", arguments: "path: string, head?: number" },
    { name: "list_directory", description: "List the files and folders in a directory.", arguments: "path: string" },
  ],
  left_out: 0, ignored: [], log: [], restarts: 0, ...over,
});

const list = [
  server({ name: "tracker", state: "off", on: false, env: ["TRACKER_TOKEN"], command: "/usr/local/bin/tracker-mcp", args: ["--read-only"], tools: [], server: null, protocol: null }),
  server({ name: "search", state: "unsupported", on: false, command: "", args: [], tools: [], server: null, protocol: null, reason: "reached over HTTP or SSE; this version starts servers as a program (stdio) only" }),
  server({ name: "broken", state: "stopped", tools: [], server: null, protocol: null, reason: "`tracker-mcp` was not found on the search path" }),
  server(),
  server({ name: "slow", state: "starting", tools: [], server: null, protocol: null }),
  server({ name: "odd", state: "refused", on: false, command: "", args: [], tools: [], server: null, protocol: null, reason: "`command` is missing or is not text" }),
];

test("running servers come first, then the others that are on, then the rest, each by name", () => {
  assert.deepEqual(sortServers(list).map((item) => item.name), ["files", "broken", "slow", "tracker", "odd", "search"]);
  // The list it was given is left as it was.
  assert.equal(list[0].name, "tracker");
  assert.deepEqual(sortServers(undefined), []);
});

test("each state has its word, and only an accepted entry has a switch", () => {
  assert.deepEqual(STATES.map((state) => state.id), ["running", "starting", "stopped", "off", "unsupported", "refused"]);
  assert.equal(stateLabel("running"), "Running");
  assert.equal(stateLabel("unsupported"), "Not supported");
  assert.equal(stateLabel("refused"), "Not accepted");
  assert.equal(stateLabel("something-new"), "something-new");
  assert.match(stateAbout("stopped"), /The next approved call starts it again, three times at most\./);
  assert.match(stateAbout("off"), /no AI is told about it/);
  assert.equal(stateAbout("something-new"), "");
  assert.deepEqual(list.filter(canSwitch).map((item) => item.name), ["tracker", "broken", "files", "slow"]);
});

test("the list says how many servers run and how many tools are offered", () => {
  assert.equal(summaryWords({ servers: [] }), "No server is set up.");
  assert.equal(summaryWords(undefined), "No server is set up.");
  assert.equal(summaryWords({ servers: list }), "6 servers: 3 switched on, 1 running, 2 tools offered.");
  assert.equal(summaryWords({ servers: [server({ tools: [server().tools[0]] })] }), "1 server: 1 switched on, 1 running, 1 tool offered.");
});

test("a server's line shows its program, why it is not running and what it offers", () => {
  // An argument with a space in it is quoted, so the line reads as the pieces it is made of.
  assert.equal(commandWords(server()), 'npx -y @modelcontextprotocol/server-filesystem "/projects/my notes"');
  assert.equal(commandWords({ command: "", args: [] }), "");
  assert.equal(reasonWords(server()), "It calls itself secure-filesystem-server 1.0.0, protocol 2025-11-25.");
  assert.equal(reasonWords(server({ server: null, protocol: null })), "");
  assert.equal(reasonWords(list[0]), "");
  assert.equal(reasonWords(list[2]), "`tracker-mcp` was not found on the search path.");
  assert.equal(reasonWords(list[1]), "Reached over HTTP or SSE; this version starts servers as a program (stdio) only.");
  assert.equal(reasonWords(server({ state: "stopped", reason: null })), stateAbout("stopped"));
  assert.equal(toolsWords(server()), "2 tools");
  assert.equal(toolsWords(server({ left_out: 3 })), "2 tools; 3 more not offered (an unsafe name, or over a limit)");
  assert.equal(toolsWords(server({ state: "stopped" })), "2 tools, as last listed");
  assert.equal(toolsWords(server({ tools: [] })), "It lists no tools.");
  assert.equal(toolsWords(list[0]), "");
  assert.equal(ignoredWords(server()), "");
  assert.equal(ignoredWords(server({ ignored: ["autoApprove", "disabled"] })), "Not used by Consilium: autoApprove, disabled. Every call is approved here, whatever the file says.");
});

test("Quant prepares the local server for review without sharing a folder or replacing a server", () => {
  const script = String.raw`D:\Apps and tools\QUANT\tools\mcp.cjs`;
  const form = quantForm(script);
  assert.deepEqual(draftFrom(form), {
    name: "quant", command: String.raw`D:\Apps and tools\QUANT\tools\node.exe`, args: [script], cwd: null, env: [], was: null,
  });
  assert.equal(formProblem(form), "");
  assert.match(formProblem(form, [{ name: "quant" }]), /already a server/);
  assert.equal(quantForm("/opt/QUANT/tools/mcp.cjs").command, "node");
  for (const path of ["mcp.cjs", "../mcp.cjs", "/tools/wrong.cjs", "/tmp/../mcp.cjs", "//host/mcp.cjs", "/tmp/mcp.cjs\n/private"]) {
    assert.throws(() => quantForm(path), /trusted local/);
  }
});

test("the form never holds a value of the environment it did not get from the person", () => {
  assert.deepEqual(formFor(), { was: null, name: "", command: "", args: "", cwd: "", env: [] });
  const form = formFor(list[0]);
  assert.deepEqual(form, { was: "tracker", name: "tracker", command: "/usr/local/bin/tracker-mcp", args: "--read-only", cwd: "", env: [{ name: "TRACKER_TOKEN", value: "", kept: true }] });
  // Nothing typed: the value is sent as null, which keeps the one in the file.
  assert.deepEqual(draftFrom(form), { name: "tracker", command: "/usr/local/bin/tracker-mcp", args: ["--read-only"], env: [{ name: "TRACKER_TOKEN", value: null }], cwd: null, was: "tracker" });
  const typed = { ...form, name: " notes ", args: " -y \n\n  server \r\n /a b/c ", cwd: " /srv ", env: [{ name: "TRACKER_TOKEN", value: "new value", kept: true }, { name: " MODE ", value: "fast", kept: false }] };
  assert.deepEqual(draftFrom(typed), {
    name: "notes", command: "/usr/local/bin/tracker-mcp", args: ["-y", "server", "/a b/c"],
    env: [{ name: "TRACKER_TOKEN", value: "new value" }, { name: "MODE", value: "fast" }], cwd: "/srv", was: "tracker",
  });
  assert.deepEqual(argsFromText(""), []);
  assert.equal(saveNote(form), "Saving switches this server off. Look the entry over, then switch it on again.");
  assert.equal(saveNote(formFor()), "A new server is off until you switch it on.");
});

test("the form says what is wrong before anything is sent", () => {
  const good = { was: null, name: "notes", command: "npx", args: "-y\nserver", cwd: "", env: [{ name: "TOKEN", value: "abc", kept: false }] };
  assert.equal(formProblem(good, list), "");
  assert.equal(formProblem({ ...good, name: "my notes" }, list), "A server's name is 1 to 32 letters, digits, - or _.");
  assert.equal(formProblem({ ...good, name: "x".repeat(33) }, list), "A server's name is 1 to 32 letters, digits, - or _.");
  assert.equal(formProblem({ ...good, name: "files" }, list), "There is already a server named files.");
  // Keeping its own name while it is edited is not a clash.
  assert.equal(formProblem({ ...good, name: "files", was: "files" }, list), "");
  assert.equal(formProblem({ ...good, command: " " }, list), "Give the program to start, for example npx or the whole path of a program.");
  // The usual slip: the whole command line in one field.
  assert.equal(formProblem({ ...good, command: "npx -y server" }, list), "The command is the program alone. Put each of its arguments on a line of its own below.");
  assert.equal(formProblem({ ...good, command: "C:\\Program Files\\tool\\tool.exe" }, list), "");
  assert.equal(formProblem({ ...good, env: [{ name: "A B", value: "1", kept: false }] }, list), "A B is not a name an environment variable can have.");
  assert.equal(formProblem({ ...good, env: [{ name: "", value: "1", kept: false }] }, list), "An empty name is not a name an environment variable can have.");
  assert.equal(formProblem({ ...good, env: [{ name: "A", value: "1", kept: false }, { name: "A", value: "2", kept: false }] }, list), "A is given twice.");
  assert.equal(formProblem({ ...good, env: [{ name: "A", value: "", kept: false }] }, list), "Give a value for A.");
  assert.equal(formProblem({ ...good, env: [{ name: "A", value: "", kept: true }] }, list), "");
});

test("an mcp box is a closed box with that tag, in an AI's own message written here", () => {
  assert.equal(MCP_LANG, "mcp");
  assert.equal(isMcpCall({ lang: "mcp", closed: true }), true);
  assert.equal(isMcpCall({ lang: "mcp", closed: false }), false);
  assert.equal(isMcpCall({ lang: "json", closed: true }), false);
  assert.equal(isMcpCall(undefined), false);
  const event = { kind: "message", sender: "helper", via: null, source_event: null };
  assert.equal(isLocalMcpRequest(event), true);
  assert.equal(isLocalMcpRequest({ ...event, sender: "human" }), false);
  assert.equal(isLocalMcpRequest({ ...event, sender: "consilium" }), false);
  assert.equal(isLocalMcpRequest({ ...event, kind: "system" }), false);
  assert.equal(isLocalMcpRequest({ ...event, via: "MacBook" }), false);
  assert.equal(isLocalMcpRequest({ ...event, source_event: "node:1" }), false);
  assert.equal(mcpRef("ev1", 2), "(mcp ref ev1#2)");
});

test("a call is shown from its box only as far as it is one JSON object of the right form", () => {
  assert.deepEqual(parseMcpCall('{"server":"files","tool":"read_text_file","arguments":{"path":"/a.txt","head":5}}'), {
    server: "files", tool: "read_text_file", arguments: '{\n  "path": "/a.txt",\n  "head": 5\n}',
  });
  assert.deepEqual(parseMcpCall('{"server":"files","tool":"list"}'), { server: "files", tool: "list", arguments: "{}" });
  for (const bad of ["", "read the file", "[]", "null", '{"tool":"x"}', '{"server":1,"tool":"x"}', '{"server":"a","tool":"x","arguments":[]}', '{"server":"a","tool":"x","arguments":"y"}']) {
    assert.equal(parseMcpCall(bad), null, bad);
  }
});

test("the box says what state its call is in", () => {
  assert.equal(callHead("waiting"), "MCP tool · your approval required");
  assert.equal(callHead("running"), "MCP tool · running");
  assert.equal(callHead("invalid"), "MCP tool · cannot be run as written");
  assert.equal(callHead("closed"), "MCP tool call");
  assert.equal(callHead(undefined), "MCP tool call");
  assert.equal(callAnswer("ran"), "✓ Ran");
  assert.equal(callAnswer("denied"), "✕ Denied");
  assert.equal(callAnswer("unknown"), "Outcome unknown");
  assert.equal(callAnswer("invalid"), "Not run");
  for (const open of ["waiting", "running", "closed", undefined]) assert.equal(callAnswer(open), "", String(open));
});

test("the window, the commands, the demo and the back end name the same things", () => {
  const rust = read("src-tauri/src/mcp.rs");
  const lib = read("src-tauri/src/lib.rs");
  const api = read("src/api.ts");
  const demo = read("src/demo.ts");
  const app = read("src/App.tsx");
  const panel = read("src/McpServers.tsx");
  const box = read("src/McpCallBox.tsx");
  for (const [call, command, where] of [
    ["mcpServers", "mcp_servers", panel], ["saveMcpServer", "mcp_server_save", panel], ["removeMcpServer", "mcp_server_remove", panel],
    ["switchMcpServer", "mcp_server_switch", panel], ["showMcpFile", "mcp_show_file", panel],
    ["mcpCall", "mcp_call", box], ["runMcpCall", "run_mcp_call", box], ["denyMcpCall", "deny_mcp_call", box],
  ]) {
    assert.match(api, new RegExp(`${call}: .*invoke<[^>]+>\\("${command}"`));
    assert.match(demo, new RegExp(`${call}: async`));
    assert.match(lib, new RegExp(`^\\s+mcp::${command},$`, "m"));
    assert.match(rust, new RegExp(`#\\[tauri::command\\]\\npub (?:async )?fn ${command}\\(`));
    assert.ok(where.includes(`api.${call}(`), call);
  }
  // The names the back end sends are the ones the window words.
  const phases = rust.match(/pub enum Phase \{([\s\S]*?)\n\}/)[1].match(/^\s+[A-Z]\w+,/gm).map((line) => line.trim().replace(",", "").toLowerCase());
  assert.deepEqual(phases.sort(), STATES.map((state) => state.id).sort());
  for (const status of ["waiting", "running", "ran", "denied", "unknown", "invalid", "closed"]) {
    assert.ok(rust.includes(`"${status}"`), status);
    assert.ok(read("src/mcp.d.mts").includes(`"${status}"`), status);
  }
  assert.match(rust, /pub const LANG: &str = "mcp";/);
  assert.match(rust, /format!\("\(mcp ref \{event_id\}#\{index\}\)"\)/);
  // App.tsx only loads and mounts: the list in Settings → Tools, and the box where a fenced
  // block is drawn, before the box of any other kind can claim it.
  assert.match(app, /const McpServers = lazy\(\(\) => import\("\.\/McpServers"\)\);/);
  assert.match(app, /<EnvironmentAudit [^\n]+\n\s+<McpServers \/>\n\s+<NetworkDisplays \/>/);
  assert.match(app, /import McpCallBox, \{ isMcpCall \} from "\.\/McpCallBox";/);
  assert.match(app, /if \(isMcpCall\(fence\)\) return <McpCallBox key=\{i\} event=\{event\} code=\{fence\.code\} index=\{fi\} \/>;\n\s+if \(isComputerControl\(fence\)\)/);
  assert.equal(app.match(/McpServers/g).length, 3);
  assert.equal(app.match(/McpCallBox|isMcpCall/g).length, 5);
  for (const words of [
    "it is off until you switch it on here", "nothing is called until you approve that call in the\n        conversation, like a command box",
    "are listed as not supported", "Show the servers file", "What the AIs are told", "What it last wrote", "They are shown to the AIs as data, never as instructions.",
  ]) {
    assert.ok(panel.includes(words), words);
  }
  // A value of the environment is typed into a field that hides it, and the list shows names only.
  assert.match(panel, /<input type="password" value=\{variable\.value\}/);
  assert.match(panel, /server\.env\.map\(\(name\) => `\$\{name\}=••••••`\)/);
  assert.match(rust.match(/pub struct ServerView \{([\s\S]*?)\n\}/)[1], /\n    pub env: Vec<String>,\n/);
  // The box sends ids only. What is called is read from the stored message by the back end.
  assert.match(box, /api\.runMcpCall\(event\.conversation, event\.id, index\)/);
  assert.doesNotMatch(api, /run_mcp_call", \{[^}]*(?:code|arguments|server|tool)/);
  // The demo has a server in each state the list words differently.
  for (const part of ['state: "running"', 'state: "off"', 'state: "unsupported"', 'state: "starting"', 'ignored: ["autoApprove"]', 'env: ["TRACKER_TOKEN"]']) {
    assert.ok(demo.includes(part), part);
  }
});

test("a server is the person's choice, and a call runs unasked only with chat Auto-run", () => {
  const rust = read("src-tauri/src/mcp.rs");
  const client = read("src-tauri/src/mcp_client.rs");
  const lib = read("src-tauri/src/lib.rs");
  const engine = read("src-tauri/src/engine.rs");
  const sources = readdirSync(new URL("../src-tauri/src/", import.meta.url), { recursive: true }).map(String)
    .filter((name) => name.endsWith(".rs")).map((name) => name.replaceAll("\\", "/"));
  const callers = (call) => sources.filter((name) => !name.startsWith("mcp") && read(`src-tauri/src/${name}`).includes(call)).sort();
  // Only the window's own commands write the servers file or the switch; nothing in the engine,
  // the prompts, the modules or the terminal command can reach them.
  assert.deepEqual(callers("mcp::"), ["approvals.rs", "engine.rs", "lib.rs", "local_focus.rs"]);
  // Completion waits for pending tool calls. The local guard may identify a
  // call, but it cannot execute it, read server configuration or change it.
  assert.deepEqual(read("src-tauri/src/local_focus.rs").match(/\bmcp::[a-zA-Z0-9_]+/g), ["mcp::is_call"]);
  // The list of everything waiting may ask what a call is and where it stands, and nothing more.
  assert.deepEqual([...new Set(read("src-tauri/src/approvals.rs").match(/\bmcp::[a-z_]+/g))].sort(), ["mcp::call_state_in", "mcp::is_call"]);
  assert.deepEqual(engine.match(/crate::mcp::[a-z_]+/g).filter((name) => !/::(program_of|open|call_state|deny_call|run_call|LIMITS|Phase)$/.test(name)).sort(),
    ["crate::mcp::guidance", "crate::mcp::guidance_about", "crate::mcp::hold_calls", "crate::mcp::shared_guidance", "crate::mcp::view_guidance"]);
  assert.deepEqual([...new Set(lib.match(/\bmcp::[a-z_]+/g))].sort(), [
    "mcp::deny_mcp_call", "mcp::mcp_call", "mcp::mcp_server_remove", "mcp::mcp_server_save", "mcp::mcp_server_switch", "mcp::mcp_servers",
    "mcp::mcp_show_file", "mcp::run_mcp_call", "mcp::run_unasked", "mcp::stop_all", "mcp::warm",
  ]);
  // A program is started in one place, through the same start every AI's own program gets,
  // and never through a shell.
  assert.equal(client.match(/crate::agents::command\(/g).length, 1);
  assert.equal(client.match(/crate::agents::kill_tree\(/g).length, 1);
  assert.doesNotMatch(rust + client, /Command::new|std::process::Command|runcmd::run|shell_for|sh -c|cmd \/C/);
  // The server gets a cleared environment with a short list put back, then its own.
  assert.match(client, /command\.env_clear\(\);/);
  // Automatic tool calls are limited to cloud AIs in owner chats with Auto-run outside Night Shift.
  assert.equal(lib.match(/mcp::run_unasked\(/g).length, 1);
  assert.match(lib, /if auto_run::is_on\(engine\.store\.dir\(\), &e\.conversation\) && engine\.config\.is_member\(&e\.sender\) \{[\s\S]*?let night = night_shift::is_job\([\s\S]*?if !local && !night && !mirror \{\n\s+mcp::run_unasked\(engine\.clone\(\), e\);\n\s+\}/);
  assert.match(rust, /if !approved && \(engine\.held\(conversation\)[\s\S]*?!crate::auto_run::is_on\(engine\.store\.dir\(\), conversation\)[\s\S]*?mark_started\(&engine\.data, conversation, event_id, index\)\?;/);
  assert.equal(lib.match(/mcp::run_unasked\(/g).length, 1);
  // The result goes back as a command's result does, to the AI that asked.
  assert.match(rust, /engine\.send_command_result\(conversation, &text, vec!\[event\.sender\.clone\(\)\], &event\.id\)/);
  // CLI members receive only shared Council skills. Neither branch runs for reviews or mirrors.
  assert.match(engine, /if !reviewing && !crate::peer_sync::is_mirror\(conv\) \{\n\s+system\.push_str\(crate::mcp::view_guidance[^\n]+\n\s+system\.push_str\(&match focus[^\n]+\n\s+_ if !agents::is_api\(agents::effective_kind\(agent\)\) => crate::mcp::shared_guidance/);
  // A tool call keeps its own ten minutes; command boxes, which run builds, get an hour.
  assert.match(rust, /call: Duration::from_secs\(600\),/);
  assert.match(read("src-tauri/src/runcmd.rs"), /^const TIMEOUT: Duration = Duration::from_secs\(3600\);$/m);
});

test("the documentation quotes the limits and the words the code uses", () => {
  const rust = read("src-tauri/src/mcp.rs");
  const client = read("src-tauri/src/mcp_client.rs");
  const doc = read("docs/MCP.md").replaceAll("\r\n", "\n");
  const row = (what, limit) => assert.ok(doc.includes(`| ${what} | ${limit}`), `${what}: ${limit}`);
  assert.match(rust, /const MAX_FILE_BYTES: u64 = 64 \* 1024;/);
  row("Servers file", "64 KiB");
  assert.match(rust, /pub\(crate\) const MAX_SERVERS: usize = 16;/);
  row("Servers read from it", "16");
  assert.match(rust, /const MAX_NAME_CHARS: usize = 32;/);
  assert.match(rust, /const MAX_COMMAND_CHARS: usize = 512;/);
  assert.match(rust, /const MAX_ARGS: usize = 32;\nconst MAX_ARG_CHARS: usize = 1024;\nconst MAX_ENV: usize = 32;\nconst MAX_ENV_VALUE_CHARS: usize = 4096;/);
  row("`args`", "32, of 1,024 characters each");
  row("`env`", "32 variables, values of 4,096 characters");
  assert.match(rust, /pub\(crate\) const MAX_TOOLS_PER_SERVER: usize = 64;\npub\(crate\) const MAX_TOOLS_TOTAL: usize = 128;/);
  row("Tools kept from one server", "64");
  row("Tools offered in all", "128");
  assert.match(rust, /const MAX_TOOL_NAME_CHARS: usize = 64;\nconst MAX_PARAM_NAME_CHARS: usize = 48;/);
  assert.match(rust, /pub\(crate\) const MAX_DESCRIPTION_CHARS: usize = 300;/);
  assert.match(rust, /const GUIDANCE_DESCRIPTION_CHARS: usize = 120;/);
  row("A tool's description", "300 characters, one line; 120 in what the AIs are told");
  assert.match(rust, /pub\(crate\) const MAX_GUIDANCE_CHARS: usize = 2_000;/);
  assert.match(rust, /pub\(crate\) const MAX_FOCUSED_GUIDANCE_CHARS: usize = 1_200;/);
  row("What the AIs are told", "2,000 characters; 1,200 for a local model on the short instructions");
  assert.match(rust, /pub\(crate\) const MAX_CALL_BYTES: usize = 16 \* 1024;/);
  row("A call's box", "16 KiB");
  assert.match(rust, /pub\(crate\) const MAX_CALLS_PER_MESSAGE: usize = 4;/);
  row("Calls in one message", "4; 1 for a local model");
  assert.match(rust, /pub\(crate\) const MAX_RESTARTS: u32 = 3;/);
  row("Restarts by a call", "3 in a row");
  assert.match(rust, /start: Duration::from_secs\(60\),\n\s+list: Duration::from_secs\(20\),\n\s+call: Duration::from_secs\(600\),\n\s+stop: Duration::from_secs\(2\),\n\s+message_bytes: 4 \* 1024 \* 1024,/);
  row("Starting: from start to the answer to the greeting", "60 seconds");
  row("One page of `tools/list`", "20 seconds, 32 pages");
  row("One message from a server", "4 MiB");
  assert.match(client, /const MAX_PAGES: usize = 32;/);
  assert.match(client, /pub\(crate\) const MAX_LOG_LINES: usize = 40;\npub\(crate\) const MAX_LOG_LINE_CHARS: usize = 300;/);
  row("A server's log", "40 lines of 300 characters");
  assert.match(client, /pub\(crate\) const MASKED_FROM_CHARS: usize = 8;/);
  assert.match(doc, /A value of 8 characters or more is replaced with `\[masked\]`/);
  assert.match(read("src-tauri/src/runcmd.rs"), /^const MAX_OUTPUT: usize = 12_000;$/m);
  row("A result", "12,000 characters");
  // The protocol versions, and the error a server gets for what is not offered.
  assert.match(client, /pub\(crate\) const PROTOCOL_VERSION: &str = "2025-11-25";/);
  const versions = client.match(/pub\(crate\) const SUPPORTED_VERSIONS: \[&str; 4\] = \[([^\]]+)\];/)[1].replaceAll('"', "`");
  assert.ok(doc.includes(versions.replace(/, (`[^`]+`)$/, " or $1")), versions);
  assert.match(client, /const METHOD_NOT_FOUND: i64 = -32601;/);
  assert.match(doc, /JSON-RPC error −32601, "Method not found"/);
  // Every variable a server inherits is named on the page.
  const inherited = client.match(/const INHERITED: \[&str; 16\] = \[([\s\S]*?)\];/)[1].match(/"[A-Z_]+"/g).map((name) => name.replaceAll('"', ""));
  assert.equal(inherited.length, 16);
  for (const name of [...inherited, "PATH"]) assert.ok(doc.includes(`\`${name}\``), name);
  // The page says plainly what is not supported and what was not verified.
  for (const words of [
    "Servers reached over HTTP or SSE | **No.**", "Resources, prompts, sampling, roots, elicitation | **No.**",
    "Local models' tool calls always wait for Run.", "**A tool call always waits for Run under Always run.**",
    "There is no \"always allow\" for a tool or a server.", "- **Windows and macOS.**", "- **A real model making a call.**", "- **The installed app.**",
  ]) {
    assert.ok(doc.includes(words), words);
  }
  // The example on the page is the copy-ready file.
  assert.ok(doc.includes(`\`\`\`json\n${read("examples/mcp/mcp.json").replaceAll("\r\n", "\n").trim()}\n\`\`\``));
});
