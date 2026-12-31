// Wording and form handling for the MCP servers list in Settings and for the box an AI asks for
// a tool call in. No React and no Tauri here, so it is tested with plain data
// (tests/mcp.test.mjs). Nothing in this file decides whether a call may run: `mcp.rs` does.

/** The language tag of the box an AI asks for a tool call in. */
export const MCP_LANG = "mcp";

/** The states a server can be in, as `mcp.rs` names them. */
export const STATES = [
  { id: "running", label: "Running", about: "Its program is running and its tools are offered to the AIs that have none of their own." },
  { id: "starting", label: "Starting…", about: "Its program was started and has not listed its tools yet." },
  { id: "stopped", label: "Stopped", about: "Switched on, but its program is not running. The next approved call starts it again, three times at most." },
  { id: "off", label: "Off", about: "Switched off. Its program is not started and no AI is told about it." },
  { id: "unsupported", label: "Not supported", about: "A server reached over HTTP or SSE. This version starts servers as a program only." },
  { id: "refused", label: "Not accepted", about: "This entry of the file does not pass the checks, so it can never be started." },
];

/** A server's name, as `mcp.rs` accepts it. */
const NAME = /^[A-Za-z0-9_-]{1,32}$/;
/** An environment variable's name. */
const VARIABLE = /^[A-Za-z_][A-Za-z0-9_]{0,63}$/;

export function stateLabel(state) {
  return STATES.find((item) => item.id === state)?.label ?? String(state ?? "");
}

export function stateAbout(state) {
  return STATES.find((item) => item.id === state)?.about ?? "";
}

/** Whether the on/off switch can be used: only an entry that passed the checks can be started. */
export function canSwitch(server) {
  return server.state !== "unsupported" && server.state !== "refused";
}

/** Running first, then the others that are switched on, then the rest; each group by name. */
export function sortServers(servers) {
  const rank = (server) => (server.state === "running" ? 0 : server.on ? 1 : canSwitch(server) ? 2 : 3);
  return [...(servers ?? [])].sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name));
}

const count = (n, one, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/** One line over the list: how many servers, how many run, how many tools the AIs are offered. */
export function summaryWords(view) {
  const servers = view?.servers ?? [];
  if (!servers.length) return "No server is set up.";
  const running = servers.filter((server) => server.state === "running");
  const tools = running.reduce((sum, server) => sum + server.tools.length, 0);
  const on = servers.filter((server) => server.on).length;
  return `${count(servers.length, "server")}: ${on} switched on, ${running.length} running, ${count(tools, "tool")} offered.`;
}

/** The program and its arguments on one line, for reading only. It is never run as a line. */
export function commandWords(server) {
  const quoted = (server.args ?? []).map((arg) => (/^[\w@%+=:,./-]+$/.test(arg) ? arg : JSON.stringify(arg)));
  return [server.command, ...quoted].filter(Boolean).join(" ");
}

/** What is said under a server's name: why it is not running, or what it calls itself. */
export function reasonWords(server) {
  if (server.state === "running") {
    const said = [server.server, server.protocol && `protocol ${server.protocol}`].filter(Boolean).join(", ");
    return said ? `It calls itself ${said}.` : "";
  }
  if (server.state === "off") return "";
  const reason = server.reason ? `${server.reason[0].toUpperCase()}${server.reason.slice(1)}` : stateAbout(server.state);
  return /[.!?…]$/.test(reason) ? reason : `${reason}.`;
}

/** How many of its tools are offered, and how many it listed that are not. */
export function toolsWords(server) {
  const left = server.left_out > 0 ? `; ${server.left_out} more not offered (an unsafe name, or over a limit)` : "";
  if (!server.tools.length) return server.state === "running" ? `It lists no tools${left}.` : "";
  const when = server.state === "running" ? "" : server.on ? ", as last listed" : "";
  return `${count(server.tools.length, "tool")}${when}${left}`;
}

/** Keys of the entry another program honours and Consilium does not, said so nobody relies on them. */
export function ignoredWords(server) {
  const keys = server.ignored ?? [];
  if (!keys.length) return "";
  return `Not used by Consilium: ${keys.join(", ")}. Every call is approved here, whatever the file says.`;
}

/** A running HUD or an enabled server alone cannot answer a view request. */
export function aureliaStatus(servers) {
  const server = servers.find((entry) => entry.name === "aurelia");
  if (!server) return "Waiting for an Aurelia MCP connection.";
  if (server.state === "starting") return "Connecting to Aurelia…";
  if (!server.on || server.state !== "running") return "Aurelia is offline or switched off.";
  return server.tools.some((tool) => tool.name === "gods_eye_view")
    ? "Available through Aurelia. Each request needs approval."
    : "This Aurelia build does not offer gods_eye_view.";
}

/** Prepare a draft only. The user still reviews, saves and switches it on. */
export function quantForm(script) {
  if (typeof script !== "string" || /[\r\n\0]/.test(script) ||
      !/^(?:[A-Za-z]:[\\/]|\/(?!\/))/.test(script) ||
      !/(?:^|[\\/])mcp\.cjs$/i.test(script) || /(?:^|[\\/])\.\.?(?:[\\/]|$)/.test(script)) {
    throw new Error("Choose the mcp.cjs file from a trusted local QUANT installation.");
  }
  const windows = /^[A-Za-z]:/.test(script);
  const command = windows ? script.replace(/mcp\.cjs$/i, "node.exe") : "node";
  return { ...formFor(), name: "quant", command, args: script };
}

/** An empty form, or the form for changing `server`. Environment values are never in it. */
export function formFor(server) {
  if (!server) return { was: null, name: "", command: "", args: "", cwd: "", env: [] };
  return {
    was: server.name,
    name: server.name,
    command: server.command,
    args: (server.args ?? []).join("\n"),
    cwd: server.cwd ?? "",
    // `kept` marks a variable whose value stays as the file has it unless a new one is typed.
    env: (server.env ?? []).map((name) => ({ name, value: "", kept: true })),
  };
}

/** One argument a line; empty lines are not arguments. */
export function argsFromText(text) {
  return String(text ?? "").split(/\r?\n/).map((line) => line.trim()).filter(Boolean);
}

/** What is wrong with the form, in words, or "" when it can be sent. `mcp.rs` checks again. */
export function formProblem(form, servers = []) {
  const name = form.name.trim();
  if (!NAME.test(name)) return "A server's name is 1 to 32 letters, digits, - or _.";
  if (name !== form.was && servers.some((server) => server.name === name)) return `There is already a server named ${name}.`;
  const command = form.command.trim();
  if (!command) return "Give the program to start, for example npx or the whole path of a program.";
  if (/\s/.test(command) && !/[\\/]/.test(command)) return "The command is the program alone. Put each of its arguments on a line of its own below.";
  const seen = new Set();
  for (const variable of form.env) {
    const variableName = variable.name.trim();
    if (!VARIABLE.test(variableName)) return `${variableName || "An empty name"} is not a name an environment variable can have.`;
    if (seen.has(variableName)) return `${variableName} is given twice.`;
    seen.add(variableName);
    if (!variable.kept && !variable.value) return `Give a value for ${variableName}.`;
  }
  return "";
}

/**
 * The form as `mcp_server_save` takes it. A kept variable with nothing typed is sent without a
 * value, which tells the back end to keep the one in the file.
 */
export function draftFrom(form) {
  return {
    name: form.name.trim(),
    command: form.command.trim(),
    args: argsFromText(form.args),
    env: form.env.map((variable) => ({ name: variable.name.trim(), value: variable.kept && !variable.value ? null : variable.value })),
    cwd: form.cwd.trim() || null,
    was: form.was,
  };
}

/** What changing or adding a server does to its switch, said before the person saves. */
export function saveNote(form) {
  return form.was
    ? "Saving switches this server off. Look the entry over, then switch it on again."
    : "A new server is off until you switch it on.";
}

/** Whether a fenced box is a closed `mcp` box: the form an AI asks for a tool call in. */
export function isMcpCall(fence) {
  return fence?.closed === true && fence.lang === MCP_LANG;
}

/** Whether a message can ask for a tool here at all: an AI's own message, written on this computer. */
export function isLocalMcpRequest(event) {
  return event.kind === "message" && !["human", "consilium"].includes(event.sender) && !event.via && !event.source_event;
}

/** The line that ties the human's Ran or Denied message to one call, as `mcp.rs` writes it. */
export function mcpRef(eventId, index) {
  return `(mcp ref ${eventId}#${index})`;
}

/**
 * The call a box holds, for showing only: {server, tool, arguments} with the arguments as
 * indented JSON, or null when the box is not one JSON object of that form.
 */
export function parseMcpCall(code) {
  try {
    const value = JSON.parse(code);
    if (!value || typeof value !== "object" || Array.isArray(value)) return null;
    if (typeof value.server !== "string" || typeof value.tool !== "string") return null;
    const args = value.arguments ?? {};
    if (!args || typeof args !== "object" || Array.isArray(args)) return null;
    return { server: value.server, tool: value.tool, arguments: JSON.stringify(args, null, 2) };
  } catch {
    return null;
  }
}

/** The words in the head of the box for each state `mcp_call` reports. */
export function callHead(status) {
  switch (status) {
    case "waiting": return "MCP tool · your approval required";
    case "running": return "MCP tool · running";
    case "ran": return "MCP tool · ran";
    case "denied": return "MCP tool · denied";
    case "unknown": return "MCP tool · outcome unknown";
    case "invalid": return "MCP tool · cannot be run as written";
    default: return "MCP tool call";
  }
}

/** What a finished or unusable call says where the buttons would be; "" while it can be decided. */
export function callAnswer(status) {
  switch (status) {
    case "ran": return "✓ Ran";
    case "denied": return "✕ Denied";
    case "unknown": return "Outcome unknown";
    case "invalid": return "Not run";
    default: return "";
  }
}
