import { useState } from "react";
import { clockShort, dateAndTime } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { ApprovalRow, Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Section, Tabs } from "../kit";
import { Field } from "../reach/Field";
import type { PanelProps } from "../registry";
import { gatewayStep, gatewayView, type GatewayDone, type GatewayStep, type GatewayView } from "./api";

type Act = (step: GatewayStep) => Promise<GatewayDone | null>;
type Made = GatewayDone & { name: string };
const TABS = [{ id: "apps", label: "Apps" }, { id: "internet", label: "From the internet" }, { id: "calls", label: "What they did" }] as const;

export function GatewayPanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("local_gateway");
  const { data: view, error, refresh } = useEngine(gatewayView, "local-gateway/changed", [on]);
  const [tab, setTab] = useState<(typeof TABS)[number]["id"]>("apps");
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState("");
  // Up here, because the key is shown only once and a look at another tab must not lose it.
  const [made, setMade] = useState<Made | null>(null);
  const act: Act = async (step) => {
    setBusy(true); setFailed("");
    try { return await gatewayStep({ step }); } catch (reason) { setFailed(sentence(reason)); return null; } finally { await refresh(); setBusy(false); }
  };
  const title = (id: string) => view?.conversations.find(([other]) => other === id)?.[1] ?? "a conversation that is gone";
  return (
    <Dialog title="Gateway for other apps" size="wide" note="A few fixed actions behind a key. None of them runs a command, changes a file or answers for you." onClose={onClose}
      footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <CapabilitySwitch id="local_gateway" />
      {error && <p className="kit-error" role="alert">The gateway could not be read: {error}</p>}
      {view && on && <>
        <div className="reach-state">
          <Badge tone={view.problem ? "bad" : view.listening ? "good" : "off"} mark>{view.problem ? "Not listening" : view.listening ? "Listening" : "Closed"}</Badge>
          <p className="kit-note">{view.problem || (view.listening ? <>On this computer at <code>http://127.0.0.1:{view.listening}</code></> : "It opens when the first app is let in.")}</p>
          {view.open && <Badge tone="warn" mark>Reachable from the internet</Badge>}
        </div>
        {failed && <p className="kit-error" role="alert">{failed}</p>}
        {view.suggestions.map((one) => <ApprovalRow key={one.id} title={`${one.app} suggests a message for “${title(one.conversation)}”`} exact={one.text}
          why={one.conversation === ctx.conversation ? "It goes into the message box, where you can change it. You send it." : "Open that conversation to use it."}
          approve="Put it in the message box" deny="Dismiss" onDeny={() => void act({ what: "dismiss", id: one.id })}
          onOnce={() => {
            if (one.conversation !== ctx.conversation) return setFailed(`Open “${title(one.conversation)}” first, and then use the suggestion.`);
            ctx.offerDraft(one.text); void act({ what: "dismiss", id: one.id }); onClose();
          }} />)}
        <Tabs label="Gateway" tabs={TABS.map((one) => ({ ...one }))} value={tab} onChange={setTab}>
          {tab === "apps" ? <Apps view={view} busy={busy} act={act} title={title} made={made} setMade={setMade} /> : tab === "internet" ? <Internet view={view} busy={busy} act={act} /> : (
            <DataTable caption="The newest calls since Consilium started" rowKey={(row) => `${row.at}/${row.app}/${row.what}`} rows={view.calls} empty={<EmptyState title="No app has asked for anything yet." />}
              columns={[{ id: "at", label: "When", sort: (row) => row.at, render: (row) => dateAndTime(row.at) }, { id: "app", label: "App", sort: (row) => row.app, render: (row) => row.app },
                { id: "what", label: "Action", sort: (row) => row.what, render: (row) => <code>{row.what}</code> }, { id: "fine", label: "Result", render: (row) => <Badge tone={row.fine ? "good" : "warn"} mark>{row.fine ? "Done" : "Refused"}</Badge> }]} />
          )}
        </Tabs>
      </>}
    </Dialog>
  );
}

function Checks({ legend, all, chosen, onChange }: { legend: string; all: [string, string, string?][]; chosen: string[]; onChange: (chosen: string[]) => void }) {
  return (
    <fieldset className="reach-checks"><legend>{legend}</legend>
      {all.map(([id, label, note]) => <label key={id}>
        <input type="checkbox" checked={chosen.includes(id)} onChange={(event) => onChange(event.target.checked ? [...chosen, id] : chosen.filter((one) => one !== id))} />
        <span>{label}{note && <small>{note}</small>}</span></label>)}
    </fieldset>
  );
}

function Apps({ view, busy, act, title, made, setMade }: { view: GatewayView; busy: boolean; act: Act; title: (id: string) => string; made: Made | null; setMade: (made: Made | null) => void }) {
  const [name, setName] = useState("");
  const [actions, setActions] = useState<string[]>(["status", "list_conversations", "read_conversation"]);
  const [chats, setChats] = useState<string[]>([]);
  const [sure, setSure] = useState("");
  return <div className="reach-stack">
    {made && <Section title={`${made.name}: its key`} note="Shown only now. Keep it like a password, and paste it into that app alone." actions={<button type="button" className="btn ghost" onClick={() => setMade(null)}>I have copied it</button>}>
      <pre className="reach-text">{made.key}</pre>
      <details><summary>The description for a custom GPT's actions (OpenAPI)</summary><pre className="reach-text">{made.openapi}</pre></details>
    </Section>}
    {view.apps.length > 0 && <Section title="Let in">
      {view.apps.map((app) => sure === app.id
        ? <ApprovalRow key={app.id} title={`Put ${app.name} out?`} why="Its key stops working at once." approve="Put it out" deny="Keep it" onOnce={async () => { await act({ what: "remove", id: app.id }); setSure(""); }} onDeny={() => setSure("")} />
        : <div className="reach-state" key={app.id}><strong>{app.name}</strong>
          <p className="kit-note">{app.actions.map((id) => view.actions.find(([other]) => other === id)?.[1] ?? id).join("; ")}. In: {app.conversations.map(title).join(", ")}.</p>
          <button type="button" className="btn ghost" aria-label={`Put ${app.name} out`} onClick={() => setSure(app.id)}>Put out</button></div>)}
    </Section>}
    <Section title="Let an app in">
      <form className="reach-form" onSubmit={async (event) => {
        event.preventDefault();
        const done = await act({ what: "add", name: name.trim(), actions, conversations: chats });
        if (done) { setMade({ ...done, name: name.trim() }); setName(""); setChats([]); }
      }}>
        <Field label="Name" value={name} onChange={setName} placeholder="Planning GPT" />
        <Checks legend="What it may do" all={view.actions.map(([id, label, writes]) => [id, label, writes ? "Leaves something here" : undefined])} chosen={actions} onChange={setActions} />
        <Checks legend="In which conversations" all={view.conversations.slice(0, 20)} chosen={chats} onChange={setChats} />
        <div className="kit-row"><button type="submit" className="btn primary" disabled={busy || !name.trim() || !actions.length || !chats.length}>Make its key</button></div>
      </form>
    </Section>
  </div>;
}

function Internet({ view, busy, act }: { view: GatewayView; busy: boolean; act: Act }) {
  const [address, setAddress] = useState(view.own_address);
  const base = view.open?.[1] || view.own_address;
  return <div className="reach-stack">
    <Section title="A tunnel" note="Apps on the web cannot reach this computer by themselves. A tunnel makes the gateway, and nothing else here, reachable from the internet. Consilium never opens one by itself.">
      {view.open ? <div className="reach-state">
        <Badge tone="warn" mark>Open since {clockShort(view.open[2])}</Badge><p className="kit-note"><code>{view.open[1]}</code> It closes by itself after four hours.</p>
        <button type="button" className="btn primary" disabled={busy} onClick={() => void act({ what: "close" })}>Close it</button>
      </div> : view.tunnels.map((one) => <div className="reach-state" key={one.id}>
        <strong>{one.name}</strong>
        <p className="kit-note">{one.command ? <>Runs <code>{one.command}</code></> : <>Not installed. Consilium looks for a program called <code>{one.id}</code> and does not install it.</>}</p>
        {one.command && <button type="button" className="btn" disabled={busy || !view.listening} onClick={() => void act({ what: "open", program: one.id })}>Open…</button>}
      </div>)}
    </Section>
    <Section title="A tunnel of your own" note="If you run one yourself, give its address. The gateway answers to no other name.">
      <form className="reach-fields" onSubmit={(event) => { event.preventDefault(); void act({ what: "address", address }); }}>
        <Field label="Address" value={address} onChange={setAddress} placeholder="https://gateway.example.org" />
        <button type="submit" className="btn reach-beside" disabled={busy || address === view.own_address}>Save</button>
      </form>
    </Section>
    <Section title="Connecting an app">
      <ul className="reach-steps">
        <li><strong>Custom GPT:</strong> in its Actions, paste the description you got with the key. For authentication choose API key, type Bearer, and paste the key.</li>
        <li><strong>claude.ai:</strong> add a custom connector with the address <code>{base || "https://your-tunnel"}/mcp</code>. A page asks for the key.</li>
        <li><strong>A script here:</strong> <code>POST http://127.0.0.1:{view.listening ?? "port"}/v1/status</code> with the header <code>Authorization: Bearer</code> and the key.</li>
      </ul>
      <p className="kit-note">A quick Cloudflare tunnel gets a new address each time. The description has to be pasted again then.</p>
    </Section>
  </div>;
}
