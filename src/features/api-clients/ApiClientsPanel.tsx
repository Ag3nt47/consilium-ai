import { useEffect, useMemo, useRef, useState } from "react";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { ApprovalRow, Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Section, Tabs } from "../kit";
import { Field } from "../reach/Field";
import type { PanelProps } from "../registry";
import { apiClients, apiStep, type ApiClient, type ApiDone, type ApiStep } from "./api";
import { LANGUAGES, type Api, type Operation } from "./generate.mjs";
import { asJson } from "./yaml.mjs";

type Act = (step: ApiStep) => Promise<ApiDone | null>;

export function ApiClientsPanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("api_clients");
  const { data: clients, error, refresh } = useEngine(apiClients, "api-clients/changed", [on]);
  const [chosen, setChosen] = useState("");
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState("");
  const act: Act = async (step) => {
    setBusy(true); setFailed("");
    try { return await apiStep({ step }); } catch (reason) { setFailed(sentence(reason)); return null; } finally { await refresh(); setBusy(false); }
  };
  const client = clients?.find((one) => one.id === chosen) ?? null;
  return (
    <Dialog title="API clients" size="wide" note="From an OpenAPI 3 file: code that you can use anywhere, and calls from here." onClose={onClose}
      footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <CapabilitySwitch id="api_clients" />
      {error && <p className="kit-error" role="alert">The clients could not be read: {error}</p>}
      {failed && <p className="kit-error" role="alert">{failed}</p>}
      {clients && on && (client
        ? <One key={client.id} client={client} busy={busy} act={act} fail={setFailed} workspace={ctx.workspace ? ctx.conversation : null} back={() => { setChosen(""); setFailed(""); }} />
        : <>
          <Section title="Your clients">
            {clients.length ? clients.map((one) => <div className="reach-state" key={one.id}><strong>{one.name}</strong>
              <p className="kit-note">{one.base}, operations: {one.api.operations.length}</p>
              <Badge tone={one.has_key ? "good" : "plain"} mark={one.has_key}>{one.has_key ? "Key in the vault" : "No key"}</Badge>
              <button type="button" className="btn" aria-label={`Open ${one.name}`} onClick={() => { setChosen(one.id); setFailed(""); }}>Open</button></div>)
              : <EmptyState title="No API client yet.">Give an OpenAPI file below.</EmptyState>}
          </Section>
          <Add busy={busy} act={act} fail={setFailed} done={setChosen} />
          <Section title="Calls an AI asks for" note="An AI writes which call it wants. It waits in the chat until you say yes, and a yes is good for that one call.">
            <CapabilitySwitch id="api_calls" />
          </Section>
        </>)}
    </Dialog>
  );
}

function Add({ busy, act, fail, done }: { busy: boolean; act: Act; fail: (why: string) => void; done: (id: string) => void }) {
  const [text, setText] = useState("");
  const [read, setRead] = useState<{ api: Api; json: string } | null>(null);
  const [typed, setTyped] = useState({ name: "", base: "", key: "" });
  const set = (part: Partial<typeof typed>) => setTyped((now) => ({ ...now, ...part }));
  const look = async (source: string) => {
    let json: string;
    try { json = asJson(source); } catch (reason) { return fail(`This YAML could not be read. ${sentence(reason)}`); }
    const api = (await act({ what: "read", text: json }))?.api;
    if (api) { setRead({ api, json }); setTyped({ name: api.title.replace(/[^A-Za-z0-9 ._-]/g, "").trim().slice(0, 40), base: api.servers[0] ?? "", key: "" }); }
  };
  if (!read) return (
    <Section title="Make one" note="JSON or YAML. Only give a description whose maker you trust: it decides which calls there are.">
      <div className="reach-form">
        <label className="btn reach-file">Choose a file<input type="file" accept=".json,.yaml,.yml,application/json" onChange={async (event) => {
          const file = event.target.files?.[0]; event.target.value = "";
          if (!file) return;
          if (file.size > 2 * 1024 * 1024) return fail("The file is larger than 2 MB.");
          const given = await file.text(); setText(given); await look(given);
        }} /></label>
        <Field label="Or paste it" mono rows={5} value={text} onChange={setText} placeholder={"openapi: 3.0.3\ninfo: …"} />
        <div className="kit-row"><button type="button" className="btn primary" disabled={busy || !text.trim()} onClick={() => void look(text)}>Read it</button></div>
      </div>
    </Section>
  );
  const { api } = read;
  return (
    <Section title={`Make a client for ${api.title}`} note={`Read. Operations: ${api.operations.length}. Types: ${Object.keys(api.types).length}.`}>
      <LeftOut api={api} />
      <form className="reach-form" onSubmit={async (event) => {
        event.preventDefault();
        if (await act({ what: "add", text: read.json, ...typed })) { done(typed.name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "")); }
      }}>
        <div className="reach-fields">
          <Field label="Name" value={typed.name} onChange={(name) => set({ name })} />
          <Field label="Server" value={typed.base} onChange={(base) => set({ base })} placeholder="https://api.example.org/v1" note="Calls go here and nowhere else." />
          {api.sign.is !== "none" && <Field label="Key (optional)" secret value={typed.key} onChange={(key) => set({ key })} note="It goes into the Secrets vault." />}
        </div>
        <div className="kit-row"><button type="submit" className="btn primary" disabled={busy || !typed.name || !typed.base}>Make the client</button><button type="button" className="btn ghost" onClick={() => setRead(null)}>Back</button></div>
      </form>
    </Section>
  );
}

function LeftOut({ api }: { api: Api }) {
  if (!api.left_out.length) return null;
  return <details><summary>{api.left_out.length} left out</summary><ul className="reach-steps">{api.left_out.map((why) => <li key={why}>{why}</li>)}</ul></details>;
}

function One({ client, busy, act, fail, workspace, back }: { client: ApiClient; busy: boolean; act: Act; fail: (why: string) => void; workspace: string | null; back: () => void }) {
  const [tab, setTab] = useState<"calls" | "code" | "key">("calls");
  const [operation, setOperation] = useState<Operation | null>(null);
  const [sure, setSure] = useState(false);
  const [key, setKey] = useState("");
  return <>
    <div className="reach-state">
      <button type="button" className="btn ghost" onClick={back}>All clients</button><strong>{client.name}</strong><p className="kit-note">{client.base}</p>
      <button type="button" className="btn ghost" onClick={() => setSure(true)}>Remove</button>
    </div>
    {sure && <ApprovalRow title={`Remove ${client.name}?`} why="Its key is deleted from the vault. Code you saved into a project stays." risk="high" approve="Remove it" deny="Keep it"
      onOnce={async () => { if (await act({ what: "remove", id: client.id })) back(); }} onDeny={() => setSure(false)} />}
    <LeftOut api={client.api} />
    <Tabs label={client.name} value={tab} onChange={setTab} tabs={[{ id: "calls", label: "Calls" }, { id: "code", label: "Code" }, { id: "key", label: "Key" }]}>
      {tab === "calls" ? <div className="reach-stack">
        {operation && <Try key={operation.id} client={client} operation={operation} busy={busy} act={act} fail={fail} close={() => setOperation(null)} />}
        <DataTable caption={`Operations of ${client.name}`} rowKey={(row) => row.id} rows={client.api.operations} columns={[
          { id: "id", label: "Operation", sort: (row) => row.id.toLowerCase(), render: (row) => <><strong>{row.id}</strong> <span className="kit-note">{row.about}</span></> },
          { id: "path", label: "Address", sort: (row) => row.path, render: (row) => <code>{row.method} {row.path}</code> },
          { id: "try", label: "", render: (row) => <button type="button" className="btn ghost" aria-label={`Try ${row.id}`} onClick={() => setOperation(row)}>Try</button> },
        ]} />
      </div> : tab === "code" ? <Code client={client} busy={busy} act={act} workspace={workspace} /> : (
        <form className="reach-form" onSubmit={async (event) => { event.preventDefault(); if (await act({ what: "key", id: client.id, key })) setKey(""); }}>
          <p className="kit-note">{client.api.sign.is === "none" ? "The description names no way of signing in, so calls are made without a key." : client.has_key ? "There is a key in the Secrets vault. A new one replaces it." : "There is no key yet. Calls are made without one."}</p>
          {client.api.sign.is !== "none" && <><Field label="Key" secret value={key} onChange={setKey} />
            <div className="kit-row"><button type="submit" className="btn primary" disabled={busy || !key}>Keep it in the vault</button>
              {client.has_key && <button type="button" className="btn ghost" disabled={busy} onClick={() => void act({ what: "key", id: client.id, key: "" })}>Delete the key</button>}</div></>}
        </form>)}
    </Tabs>
  </>;
}

/** What to start typing from: every field that is needed, empty. */
function example(operation: Operation) {
  const needed = operation.params.filter((param) => param.required).map((param) => [param.name, param.kind.is === "integer" || param.kind.is === "number" ? 0 : ""]);
  return JSON.stringify({ params: Object.fromEntries(needed), ...(operation.body ? { body: {} } : {}) }, null, 2);
}

function Try({ client, operation, busy, act, fail, close }: { client: ApiClient; operation: Operation; busy: boolean; act: Act; fail: (why: string) => void; close: () => void }) {
  const [given, setGiven] = useState(() => example(operation));
  const [look, setLook] = useState<{ words: string; given: unknown } | null>(null);
  const [answer, setAnswer] = useState<ApiDone | null>(null);
  // The list below may be long, and the button that opened this far down in it.
  const place = useRef<HTMLDivElement>(null);
  useEffect(() => { place.current?.querySelector("textarea")?.focus({ preventScroll: true }); place.current?.scrollIntoView({ block: "start" }); }, []);
  return (
    <div ref={place}><Section title={operation.id} note={operation.about} actions={<button type="button" className="btn ghost" onClick={close}>Close</button>}>
      {operation.params.length > 0 && <ul className="reach-steps">{operation.params.map((param) => <li key={`${param.place}/${param.name}`}><code>{param.name}</code> in the {param.place}{param.required ? ", needed" : ""}{param.about && `: ${param.about}`}</li>)}</ul>}
      <Field label="What to send, as JSON" mono rows={6} value={given} onChange={(text) => { setGiven(text); setLook(null); }} />
      {look ? <ApprovalRow title="Send this?" exact={look.words} risk={operation.method === "GET" ? "normal" : "high"} approve="Send" deny="Not yet"
        onDeny={() => setLook(null)} onOnce={async () => { setLook(null); setAnswer(await act({ what: "send", id: client.id, operation: operation.id, given: look.given })); }} />
        : <div className="kit-row"><button type="button" className="btn" disabled={busy} onClick={async () => {
          let value: unknown;
          try { value = JSON.parse(given); } catch { return fail("What to send is not JSON that can be read."); }
          const words = (await act({ what: "look", id: client.id, operation: operation.id, given: value }))?.text;
          if (words) setLook({ words, given: value });
        }}>Show what would be sent</button></div>}
      {answer && <div role="status"><Badge tone={answer.status < 400 ? "good" : "bad"} mark>HTTP {answer.status}</Badge><pre className="reach-text">{answer.text || "(no content)"}</pre></div>}
    </Section></div>
  );
}

function Code({ client, busy, act, workspace }: { client: ApiClient; busy: boolean; act: Act; workspace: string | null }) {
  const [language, setLanguage] = useState(LANGUAGES[0]);
  const [said, setSaid] = useState("");
  const code = useMemo(() => language.make(client.api, client.base), [language, client]);
  return (
    <div className="reach-form">
      <fieldset className="reach-checks"><legend>Language</legend>
        {LANGUAGES.map((one) => <label key={one.id}><input type="radio" name="api-language" checked={one === language} onChange={() => { setLanguage(one); setSaid(""); }} />{one.label}</label>)}</fieldset>
      <div className="reach-state">
        <button type="button" className="btn primary" disabled={busy || !workspace} onClick={async () => { const path = (await act({ what: "save", id: client.id, conversation: workspace ?? "", language: language.id, code }))?.text; if (path) setSaid(`Written to ${path}.`); }}>Save into the project</button>
        <button type="button" className="btn ghost" onClick={async () => { try { await navigator.clipboard.writeText(code); setSaid("Copied."); } catch { setSaid("It could not be copied. Select the text instead."); } }}>Copy</button>
        <p className="kit-note" role="status">{said || (workspace ? "It needs nothing installed. The key is not in it: you give it when you use the client." : "Choose a project folder for this chat to save it there.")}</p>
      </div>
      <pre className="reach-text">{code}</pre>
    </div>
  );
}
