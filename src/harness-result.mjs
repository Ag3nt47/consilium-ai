import { localCommandReceipt } from "./local-command-receipt.mjs";

// A read-only view of an existing command receipt. The original box identifies the
// adapter. Output is untrusted text and can never select an app, file or action.
const WAIT_ON_WINDOWS = " | Out-Default; if ($LASTEXITCODE) { exit $LASTEXITCODE }";
const LABEL = { input: "Input", output: "Requested output", script: "Script" };
const unsafe = /[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/u;

// Match only a single, literal invocation. Anything needing shell evaluation stays
// in the ordinary command view. Support quoted paths and --option="a file.png".
function words(code, shell) {
  if (typeof code !== "string" || !code || code.length > 4096 || unsafe.test(code)) return null;
  const powershell = shell === "PowerShell";
  const windows = powershell || shell === "Command Prompt";
  let line = code.trim();
  const wait = powershell && line.endsWith(WAIT_ON_WINDOWS);
  if (wait) line = line.slice(0, -WAIT_ON_WINDOWS.length);
  const call = powershell && /^& +/.test(line);
  if (call) line = line.slice(1).trimStart();
  if ((powershell && !call && /^["']/.test(line)) || (!windows && line.includes("\\")) || /""|''/.test(line) ||
      /[&;|<>$`%!*?{}#^]/.test(line)) return null;
  const args = [];
  let part = "", quote = "";
  for (const c of line) {
    if (quote) {
      if (c === quote) quote = "";
      else part += c;
    } else if (c === '"' || c === "'") {
      if (c === "'" && shell === "Command Prompt") return null;
      quote = c;
    } else if (c === " ") {
      if (part) args.push(part);
      part = "";
    } else {
      if ("()".includes(c)) return null;
      part += c;
    }
  }
  if (quote || !part) return null;
  args.push(part);
  const program = args.shift();
  if (program.includes("=") || program.startsWith("-")) return null;
  return { windows, wait, program, args };
}

function executable(path, windows) {
  const name = path.split(/[\\/]/).pop();
  return windows ? name.toLowerCase().replace(/\.(exe|com)$/, "") : name;
}

function appNames(adapter, systems) {
  const names = new Set();
  for (const system of systems) {
    const places = adapter.find?.[system];
    for (const path of [...(places?.names ?? []), ...(places?.locations ?? [])]) {
      const name = executable(path, system === "windows");
      if (name && !name.includes("*")) names.add(name);
    }
  }
  return names;
}

function parameters(form, args) {
  if (form.length !== args.length) return null;
  const rows = [];
  for (let i = 0; i < form.length; i++) {
    const match = /^(.*?)\{(script|input|output)\}(.*)$/.exec(form[i]);
    const arg = args[i];
    if (!match) {
      if (form[i] !== arg) return null;
      continue;
    }
    const [, prefix, key, suffix] = match;
    if (!arg.startsWith(prefix) || !arg.endsWith(suffix)) return null;
    const value = arg.slice(prefix.length, arg.length - suffix.length);
    if (!value.trim() || value.startsWith("-") || value.length > 512) return null;
    rows.push({ label: LABEL[key], value });
  }
  return rows;
}

export function createHarnessReader(adapters) {
  const forms = adapters.filter((app) => app.hand_over?.args?.length && app.door !== "remote-control").map(app => ({
    app, windows: appNames(app, ["windows"]), unix: appNames(app, ["macos", "linux"]),
  }));
  return (event, source, receipt, fence, shell) => {
    if (!receipt || !fence?.closed || typeof shell !== "string" || !shell || receipt.outcome === "unknown") return null;
    const saved = localCommandReceipt(event, source);
    if (!saved || receipt.eventId !== source.id || receipt.blockIndex !== saved.blockIndex ||
        saved.success !== (receipt.outcome === "success")) return null;
    const { raw, status, elapsed, who } = saved;
    const cmd = words(fence.code, shell);
    if (!cmd) return null;
    const name = executable(cmd.program, cmd.windows);
    let matched = null;
    for (const { app, windows, unix } of forms) {
      if (!(cmd.windows ? windows : unix).has(name) || (cmd.wait && !app.windowed_on_windows)) continue;
      const rows = parameters(app.hand_over.args, cmd.args);
      if (!rows) continue;
      if (matched) return null;
      matched = { app, rows };
    }
    if (!matched) return null;
    const { app, rows } = matched;
    const exit = status.match(/^exit (-?\d+)/)?.[1];
    const title = exit !== undefined ? (exit === "0" ? "Command succeeded" : "Command failed")
      : status.startsWith("stopped") ? "Command timed out" : "Command ended by a signal";
    const last = raw.trim().split(/\r?\n/).at(-1)?.trim();
    const facts = [{ label: "Requested by", value: who }, { label: "Shell", value: shell }, ...rows];
    if (app.result) facts.push({ label: "Expected result", value: app.result });
    if (last && last !== "(no output)" && !unsafe.test(last)) {
      facts.push({ label: "Last output line", value: last.length > 240 ? last.slice(0, 239) + "…" : last });
    }
    return {
      provider: "App harness · " + app.name,
      title: [title, exit !== undefined && "exit " + exit, elapsed + " s"].filter(Boolean).join(" · "),
      summary: exit === "0" ? "Check the expected output in your project. A successful exit alone cannot confirm the files were written."
        : "Review the command output for details. A partial file may remain in your project.",
      rows: facts, raw,
    };
  };
}
