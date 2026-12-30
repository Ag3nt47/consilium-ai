import { useCallback, useEffect, useRef, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { api, IN_APP } from "./api";
import {
  aureliaStatus, canSwitch, commandWords, draftFrom, formFor, formProblem, quantForm, ignoredWords, reasonWords, saveNote, sortServers, stateAbout, stateLabel,
  summaryWords, toolsWords, type McpForm, type McpServer, type McpView,
} from "./mcp.mjs";
import "./mcp.css";

/** How often the list is read again while a server is starting, so its tools appear by themselves. */
const STARTING_POLL_MS = 700;

/**
 * The form for one server. An environment value is typed into a password field and is never
 * shown again: a variable the file already has says only that its value is kept.
 */
function ServerForm({ form, servers, busy, onChange, onSave, onCancel }: {
  form: McpForm;
  servers: McpServer[];
  busy: boolean;
  onChange: (form: McpForm) => void;
  onSave: () => void;
  onCancel: () => void;
}) {
  const problem = formProblem(form, servers);
  const setEnv = (at: number, change: Partial<McpForm["env"][number]>) =>
    onChange({ ...form, env: form.env.map((variable, index) => (index === at ? { ...variable, ...change } : variable)) });
  return (
    <form
      className="mcp-form"
      onSubmit={(event) => {
        event.preventDefault();
        if (!problem) onSave();
      }}
    >
      <label>
        <span>Name</span>
        <input value={form.name} maxLength={32} placeholder="files" spellCheck={false} autoComplete="off"
          onChange={(event) => onChange({ ...form, name: event.target.value })} />
      </label>
      <label>
        <span>Command</span>
        <input value={form.command} placeholder="npx" spellCheck={false} autoComplete="off"
          onChange={(event) => onChange({ ...form, command: event.target.value })} />
      </label>
      <label>
        <span>Arguments, one a line</span>
        <textarea value={form.args} rows={3} spellCheck={false} placeholder={"-y\n@modelcontextprotocol/server-filesystem\n/path/to/a/folder"}
          onChange={(event) => onChange({ ...form, args: event.target.value })} />
      </label>
      <label>
        <span>Folder to start it in (optional, a whole path)</span>
        <input value={form.cwd} spellCheck={false} autoComplete="off" onChange={(event) => onChange({ ...form, cwd: event.target.value })} />
      </label>
      <div className="mcp-form-env">
        <span>Environment variables (optional). A value may be a key: it is saved in the file and never shown here again. Write vault:Name to use a secret of that name from your Secrets vault instead.</span>
        {form.env.map((variable, at) => (
          <div className="row" key={at}>
            <input value={variable.name} placeholder="NAME" aria-label="Variable name" spellCheck={false} autoComplete="off"
              onChange={(event) => setEnv(at, { name: event.target.value })} />
            <input type="password" value={variable.value} aria-label={`Value of ${variable.name || "the variable"}`} autoComplete="new-password"
              placeholder={variable.kept ? "kept as it is" : "value"}
              title={variable.kept ? "Leave this empty to keep the value the file has. Type a new one to replace it." : "The value is saved in the servers file and is not shown here again."}
              onChange={(event) => setEnv(at, { value: event.target.value })} />
            <button type="button" className="btn ghost small-btn" onClick={() => onChange({ ...form, env: form.env.filter((_, index) => index !== at) })}>
              Remove
            </button>
          </div>
        ))}
        <button type="button" className="btn ghost small-btn" onClick={() => onChange({ ...form, env: [...form.env, { name: "", value: "", kept: false }] })}>
          Add a variable
        </button>
      </div>
      <p className="muted small">{saveNote(form)}</p>
      {problem && (form.name || form.command) && <p className="muted small" role="status">{problem}</p>}
      <div className="row mcp-bar">
        <button type="submit" className="btn small-btn" disabled={busy || Boolean(problem)}>{busy ? "Saving…" : form.was ? "Save the change" : "Add the server"}</button>
        <button type="button" className="btn ghost small-btn" disabled={busy} onClick={onCancel}>Cancel</button>
      </div>
    </form>
  );
}

/**
 * Settings → Tools → MCP servers: the servers whose tools the AIs without tools of their own can
 * ask for. A server is an entry of the servers file and is off until it is switched on here. A
 * program is started only for a server that is on; a tool is called only when a call is approved
 * in the conversation, like a command box.
 */
export default function McpServers() {
  const [view, setView] = useState<McpView>();
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const [form, setForm] = useState<McpForm>();
  const mounted = useRef(true);
  // Set again on every mount: in development React mounts a component twice.
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  const act = useCallback(async (what: string, failed: string, call: () => Promise<McpView | void>) => {
    setBusy(what);
    setError("");
    try {
      const next = await call();
      if (next && mounted.current) setView(next);
      return true;
    } catch (failure) {
      if (mounted.current) setError(`${failed}: ${failure}`);
      return false;
    } finally {
      if (mounted.current) setBusy("");
    }
  }, []);
  useEffect(() => { void act("load", "Couldn't read the servers file", () => api.mcpServers()); }, [act]);

  // A server that is starting finishes by itself: the list is read again until none is.
  const starting = view?.servers.some((server) => server.state === "starting") ?? false;
  useEffect(() => {
    if (!starting) return;
    const timer = window.setInterval(() => {
      api.mcpServers().then((next) => { if (mounted.current) setView(next); }).catch(() => undefined);
    }, STARTING_POLL_MS);
    return () => window.clearInterval(timer);
  }, [starting]);

  const servers = sortServers(view?.servers);

  function addQuant() {
    void act("quant", "Couldn't prepare Quant", async () => {
      const detected = (await api.toolCatalog()).find((item) => item.name === "Quant")?.installed;
      if (!detected && !IN_APP) throw new Error("Choose your QUANT installation in the desktop app.");
      const script = detected ?? await openDialog({
        title: "Choose QUANT’s tools/mcp.cjs", directory: false, multiple: false,
        filters: [{ name: "QUANT MCP server", extensions: ["cjs"] }],
      });
      if (script && mounted.current) setForm(quantForm(script));
    });
  }

  async function save() {
    if (!form) return;
    if (await act("save", "Couldn't save the server", () => api.saveMcpServer(draftFrom(form)))) setForm(undefined);
  }

  return (
    <details className="small mcp-servers">
      <summary>MCP servers</summary>
      <p className="muted small">
        Cloud and local chat API models can use the tools you enable here. Council members using Claude Code, Codex and Gemini
        can also use the four supported Quant actions and Aurelia’s God’s Eye View. A server
        is a program on this computer that you choose; it is off until you switch it on here, and Consilium starts it only while
        it is on. An AI asks for a tool in an <code>mcp</code> box, and nothing is called until you approve that call in the
        conversation, like a command box. Only servers started as a program (stdio) work in this version; ones reached over HTTP
        are listed as not supported.
      </p>
      <div className="row mcp-bar">
        <button type="button" className="btn small-btn" disabled={Boolean(busy)} title="Read the servers file again" onClick={() => void act("load", "Couldn't read the servers file", () => api.mcpServers())}>
          {busy === "load" ? "Reading…" : "Refresh"}
        </button>
        <button type="button" className="btn small-btn" disabled={Boolean(busy) || form !== undefined} onClick={() => setForm(formFor())}>
          Add a server
        </button>
        {!servers.some((server) => server.name === "quant") && (
          <button type="button" className="btn small-btn" disabled={!view || !!view.problem || Boolean(busy) || !!form}
            title="Find QUANT’s local MCP server or select mcp.cjs and review the setup" onClick={addQuant}>
            {busy === "quant" ? "Finding Quant…" : "Add Quant"}
          </button>
        )}
        {!servers.some((server) => server.name === "aurelia") && (
          <button type="button" className="btn small-btn" disabled={!view || !!view.problem || Boolean(busy) || !!form}
            onClick={() => setForm({ ...formFor(), name: "aurelia" })}>Add Aurelia</button>
        )}
        <button type="button" className="btn ghost small-btn" title="Show the servers file, to edit by hand or paste an existing mcpServers config into"
          onClick={() => void act("", "Couldn't show the servers file", () => api.showMcpFile())}>
          Show the servers file
        </button>
      </div>
      {error && <p role="alert">{error}</p>}
      {view && <p className="muted small" role="status">God’s Eye View · {aureliaStatus(servers)}</p>}
      {form?.name === "aurelia" && (
        <p className="muted small">Use the local MCP command and arguments supplied by a compatible Aurelia build.
          Keep the name <code>aurelia</code>. The HUD alone cannot provide this view. Each query needs your approval.</p>
      )}
      {form?.name === "quant" && (
        <p className="muted small">Check the program and script paths before saving. Quant offers catalog search and color analysis.
          For file metadata, add the absolute path of a dedicated folder on the second argument line. Keep private files out of it.
          Save, then switch Quant on to share these actions with the Council.</p>
      )}
      {form && !form.was && (
        <ServerForm form={form} servers={servers} busy={busy === "save"} onChange={setForm} onSave={() => void save()} onCancel={() => setForm(undefined)} />
      )}
      {view === undefined ? (
        !error && <p className="muted small" role="status">Reading the servers file…</p>
      ) : (
        <>
          {view.problem && <p role="alert">{view.problem}. No server is started until the file is fixed.</p>}
          <p className="muted small" role="status">{summaryWords(view)}</p>
          {servers.length > 0 && (
            <ul className="tool-list">
              {servers.map((server) => {
                const reason = reasonWords(server);
                const tools = toolsWords(server);
                const ignored = ignoredWords(server);
                const switching = busy === `switch:${server.name}`;
                return (
                  <li key={server.name}>
                    <div className="tool-head">
                      <b>{server.name}</b>
                      <span className={`tool-state mcp-state-${server.state} ${server.state === "running" ? "on" : ""}`} title={stateAbout(server.state)}>
                        {stateLabel(server.state)}
                      </span>
                      {canSwitch(server) && (
                        <label className="toggle mcp-switch" title={server.on ? "Stop its program and stop offering its tools" : "Start its program and offer its tools to the AIs that have none"}>
                          <input
                            type="checkbox"
                            role="switch"
                            checked={server.on}
                            disabled={Boolean(busy)}
                            aria-label={`${server.name}: ${server.on ? "on" : "off"}`}
                            onChange={(event) => void act(`switch:${server.name}`, `Couldn't switch ${server.name}`, () => api.switchMcpServer(server.name, event.target.checked))}
                          />
                          <span>{switching ? "…" : server.on ? "On" : "Off"}</span>
                        </label>
                      )}
                    </div>
                    {server.command && <div className="muted small"><code>{commandWords(server)}</code></div>}
                    {(server.env.length > 0 || server.cwd) && (
                      <div className="muted small">
                        {server.env.length > 0 && <>Environment: {server.env.map((name) => `${name}=••••••`).join(", ")}</>}
                        {server.env.length > 0 && server.cwd && " · "}
                        {server.cwd && <>Starts in <code>{server.cwd}</code></>}
                      </div>
                    )}
                    {reason && <div className={`small ${server.state === "running" ? "muted" : "mcp-reason"}`}>{reason}</div>}
                    {ignored && <div className="muted small">{ignored}</div>}
                    {tools && (
                      <details className="mcp-more">
                        <summary>{tools}</summary>
                        <ul className="mcp-tools">
                          {server.tools.map((tool) => (
                            <li key={tool.name}>
                              <code>{tool.name}({tool.arguments})</code>
                              {tool.description && <div className="muted">{tool.description}</div>}
                            </li>
                          ))}
                        </ul>
                        <p className="muted small">Names and descriptions are the server's own words, cut short. They are shown to the AIs as data, never as instructions.</p>
                      </details>
                    )}
                    {server.log.length > 0 && (
                      <details className="mcp-more">
                        <summary>What it last wrote ({server.log.length} {server.log.length === 1 ? "line" : "lines"})</summary>
                        <pre className="mcp-log">{server.log.join("\n")}</pre>
                      </details>
                    )}
                    {form?.was === server.name ? (
                      <ServerForm form={form} servers={servers} busy={busy === "save"} onChange={setForm} onSave={() => void save()} onCancel={() => setForm(undefined)} />
                    ) : (
                      <div className="row mcp-bar">
                        {canSwitch(server) && (
                          <button type="button" className="btn ghost small-btn" disabled={Boolean(busy) || form !== undefined} onClick={() => setForm(formFor(server))}>Edit</button>
                        )}
                        <button type="button" className="btn ghost small-btn" disabled={Boolean(busy) || form !== undefined}
                          title="Take this server out of the file. Its program is stopped."
                          onClick={() => { if (window.confirm(`Remove the MCP server ${server.name} from the servers file?`)) void act("remove", `Couldn't remove ${server.name}`, () => api.removeMcpServer(server.name)); }}>
                          Remove
                        </button>
                      </div>
                    )}
                  </li>
                );
              })}
            </ul>
          )}
          <details className="mcp-more">
            <summary>What the AIs are told</summary>
            <p className="muted small">
              An AI on a chat API gets exactly this, and only while a server that is switched on has tools. It is never longer than
              2,000 characters: every tool that fits is listed before any description is, and the rest are counted. A local model
              on the short instructions hears only of the servers its request names. The file is <code>{view.file}</code>; its
              format and every limit are in <code>docs/MCP.md</code>.
            </p>
            <pre className="mcp-log">{view.guidance.trim() || "Nothing: no server that is switched on has tools."}</pre>
          </details>
        </>
      )}
    </details>
  );
}
