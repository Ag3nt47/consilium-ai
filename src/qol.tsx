// Persona chips above the prompt box, and the audit log drawer.
// Both are screen-only, so they can arrive through Apply Now without a restart.
import { clock, dateAndTime } from "./fmt";
import { useMemo, useState } from "react";
import { api, type ChatEvent, type LinkStatus } from "./api";
import { auditRequestEntries, createAuditReceipt, compareAuditReceipt, MAX_RECEIPT_CHARS, type AuditComparison } from "./audit-receipts.mjs";
import { FEATURES } from "./features/all";
import { AuditPlayback } from "./AuditPlayback";

export interface Persona {
  id: string;
  label: string;
  hint: string;
  /** Prepended to the human's message so every AI answers in this role. */
  brief: string;
}

export const PERSONAS: Persona[] = [
  {
    id: "security",
    label: "Security Auditor",
    hint: "Answer as security reviewers: threats, secrets, permissions, unsafe input, with severity",
    brief:
      "Answer as a security auditor: look for vulnerabilities, leaked secrets, unsafe input handling, excess permissions and supply-chain risk. Rank findings by severity and give a concrete fix for each.",
  },
  {
    id: "refactor",
    label: "Code Refactor",
    hint: "Answer as refactoring reviewers: simpler, smaller, behaviour unchanged, with tests",
    brief:
      "Answer as a refactoring reviewer: make the code simpler and smaller without changing behaviour, remove duplication, keep public interfaces stable, and say how the change is tested.",
  },
  {
    id: "debug",
    label: "Debugger",
    hint: "Answer as debuggers: reproduce, find the root cause, then the smallest fix",
    brief:
      "Answer as a debugger: reproduce the problem first, find the root cause rather than the symptom, then propose the smallest fix and a test that would have caught it.",
  },
  {
    id: "explain",
    label: "Explain Simply",
    hint: "Answer in plain language for a non-expert, short and without jargon",
    brief: "Answer in plain language for a non-expert: short sentences, no jargon, and an everyday example where it helps.",
  },
  {
    id: "general",
    label: "General CLI",
    hint: "Answer as hands-on command-line helpers: exact commands to run, and what each does",
    brief: "Answer as a hands-on command-line helper: give the exact commands to run, in order, and say what each one does.",
  },
];
/** These, and the ones features bring. */
const personas = () => [...PERSONAS, ...FEATURES.flatMap((feature) => feature.personas ?? [])];

const PERSONA_KEY = "consilium.persona";

export function loadPersona(): string {
  try {
    const id = localStorage.getItem(PERSONA_KEY) || "";
    return personas().some((p) => p.id === id) ? id : "";
  } catch {
    return "";
  }
}

export function savePersona(id: string) {
  try {
    if (id) localStorage.setItem(PERSONA_KEY, id);
    else localStorage.removeItem(PERSONA_KEY);
  } catch {
    /* the choice still applies until the window reloads */
  }
}

/** The message as sent: the persona's brief first, then what the human typed. */
export function withPersona(text: string, personaId: string): string {
  const p = personas().find((x) => x.id === personaId);
  if (!p || !text.trim()) return text;
  return `(Persona: ${p.label}. ${p.brief})\n\n${text}`;
}

export function PersonaChips({ value, onChange }: { value: string; onChange: (id: string) => void }) {
  return (
    <div className="persona-chips" role="radiogroup" aria-label="Persona">
      <span className="section-label">Persona</span>
      {personas().map((p) => (
        <button
          key={p.id}
          type="button"
          role="radio"
          aria-checked={value === p.id}
          className={`chip persona ${value === p.id ? "on" : ""}`}
          title={`${p.hint}. Click again to turn it off.`}
          onClick={() => onChange(value === p.id ? "" : p.id)}
        >
          {p.label}
        </button>
      ))}
    </div>
  );
}

export type AuditKind = "approved" | "denied" | "response" | "withdrawn" | "request" | "update" | "council" | "phone" | "error";

export interface AuditEntry {
  id: string;
  seq: number;
  ts: number;
  kind: AuditKind;
  who: string;
  text: string;
}

const UPDATE_RE = /\b(updated from|installing \d|Update Now|Apply Now|restarted)\b/i;
const PHONE_RE = /\b(Signal|from your phone|phone)\b/i;

/** Every approval, request, update, council change, phone message and error, newest first. */
export function auditEntries(events: ChatEvent[], names: Record<string, string>): AuditEntry[] {
  const out: AuditEntry[] = [];
  const who = (s: string, via?: string | null) => (s === "human" ? (via ? `You (${via})` : "You") : via ? `${names[s] || s} (${via})` : names[s] || s);
  for (const e of events) {
    const first = e.text.split("\n")[0].trim();
    if (e.kind === "error") {
      out.push({ id: `${e.id}-err`, seq: e.seq, ts: e.ts, kind: "error", who: who(e.sender, e.via), text: first });
      continue;
    }
    if (e.kind === "system") {
      const kind: AuditKind = UPDATE_RE.test(first) ? "update" : PHONE_RE.test(first) ? "phone" : "council";
      out.push({ id: e.id, seq: e.seq, ts: e.ts, kind, who: "Consilium", text: first });
      continue;
    }
    const entries = auditRequestEntries(e);
    entries.forEach(({ kind, text }, i) => out.push({
      id: e.sender === "human" ? e.id : `${e.id}-${kind === "request" ? "r" : "w"}${i}`,
      seq: e.seq, ts: e.ts, kind, who: who(e.sender, e.via), text,
    }));
    if (entries.length && e.sender === "human") continue;
    if (!entries.length) e.requests?.forEach((r, i) => out.push({ id: `${e.id}-r${i}`, seq: e.seq, ts: e.ts, kind: "request", who: who(e.sender, e.via), text: r }));
    e.add_ai?.forEach((a, i) => out.push({ id: `${e.id}-a${i}`, seq: e.seq, ts: e.ts, kind: "council", who: who(e.sender, e.via), text: `Proposed adding ${a}` }));
  }
  return out.sort((a, b) => b.ts - a.ts);
}

const LABELS: Record<AuditKind, string> = {
  approved: "Approved",
  denied: "Denied",
  response: "Response",
  withdrawn: "Withdrawal",
  request: "Request",
  update: "Update",
  council: "Council",
  phone: "Phone",
  error: "Error",
};

function ReceiptCheck({ events, conversation, link }: { events: ChatEvent[]; conversation: string; link: LinkStatus }) {
  const [open, setOpen] = useState(false);
  const [selected, setSelected] = useState(link.peers[0].node_id);
  const peer = link.peers.find(p => p.node_id === selected) ?? link.peers[0];
  return (
    <details onToggle={event => setOpen(event.currentTarget.open)} className="small" style={{ padding: "6px 12px", overflowY: "auto", maxHeight: "50%", flexShrink: 0 }}>
      <summary>Compare linked audit records</summary>
      <p>Choose the other computer. Create a receipt here for what arrived from it, then paste it there to compare. Reverse the steps to check the other direction.</p>
      <select aria-label="Other linked computer" value={peer.node_id} onChange={e => setSelected(e.target.value)}>
        {link.peers.map(p => <option key={p.node_id} value={p.node_id}>{p.name}</option>)}
      </select>
      {open && <ReceiptExchange key={peer.node_id} events={events} conversation={conversation} local={link.node_id} peer={peer.node_id} />}
    </details>
  );
}

function ReceiptExchange(scope: { events: ChatEvent[]; conversation: string; local: string; peer: string }) {
  const [input, setInput] = useState("");
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<{ events: ChatEvent[]; report?: AuditComparison; receipt?: string; error?: string } | null>(null);
  const run = async (create: boolean) => {
    setBusy(true);
    setResult(null);
    const { events } = scope;
    try {
      const status = await api.conversationSyncStatus();
      if (!status[scope.conversation]?.shared) throw new Error("Open a shared conversation first.");
      if (create) setResult({ events, receipt: await createAuditReceipt(scope) });
      else setResult({ events, report: await compareAuditReceipt(scope, input) });
    } catch (error) {
      setResult({ events, error: error instanceof Error ? error.message : String(error) });
    } finally {
      setBusy(false);
    }
  };
  const numbers = (seq: number[]) => seq.slice(0, 10).map(n => `#${n}`).join(", ") + (seq.length > 10 ? "…" : "");
  const report = result?.report;
  return <>
    <p>Loaded history only, up to 4,096 records. Receipts contain fingerprints of message IDs, audit messages including full request responses and withdrawals, review outcomes and approval references. Share privately. Nothing is sent automatically.</p>
    <button className="btn small" type="button" disabled={busy} onClick={() => void run(true)}>Create receipt</button>
    <textarea readOnly={busy} spellCheck={false} autoComplete="off" aria-label="Receipt from the other computer" rows={2} style={{ width: "100%" }} placeholder="Paste the other computer’s receipt"
      value={input} disabled={busy} onChange={e => { setInput(e.target.value.slice(0, MAX_RECEIPT_CHARS + 1)); setResult(null); }} />
    <button className="btn small" type="button" disabled={busy || !input.trim()} onClick={() => void run(false)}>Compare locally</button>
    <div role="status">
      {busy ? "Checking…" : result && result.events !== scope.events ? "The chat changed. Run the check again." : result?.error || (result?.receipt ?
        <label>Copy this receipt to the other computer
          <textarea readOnly spellCheck={false} rows={2} style={{ width: "100%" }} value={result.receipt} onFocus={e => e.currentTarget.select()} />
        </label> : report && <>
          <p>Matching messages {report.matching} · Proof details matched {report.proofDetails} · Only there {report.onlyThere}</p>
          {report.version < 3 && <p>Receipt v{report.version} can miss responses, withdrawals and approvals or denials with different capitalization. Update both computers and create a fresh receipt to check these.</p>}
          {report.proofIds > 0 && <p>Older receipt · {report.proofIds} proof IDs and types matched. Decision details were not checked.</p>}
          <p>Missing there {report.missing.length} {numbers(report.missing)}<br />Changed {report.changed.length} {numbers(report.changed)}</p>
          <p>These counts describe a snapshot. A pasted receipt cannot verify delivery or authorize an action.</p>
        </>)}
    </div>
  </>;
}

export function AuditDrawer({ events, names, conversation, link, onClose }: {
  events: ChatEvent[]; names: Record<string, string>; conversation: string | null; link: LinkStatus | null; onClose: () => void;
}) {
  const [filter, setFilter] = useState<AuditKind | "">("");
  const all = useMemo(() => auditEntries(events, names), [events, names]);
  const shown = filter ? all.filter((e) => e.kind === filter) : all;
  return (
    <aside className="audit-drawer" aria-label="Audit log">
      <header>
        <b>Audit log</b>
        <span className="muted small">{all.length} loaded entries</span>
        <span className="spacer" />
        <button className="btn small ghost" onClick={onClose} title="Close the audit log">
          ×
        </button>
      </header>
      {conversation && link?.enabled && link.peers.length > 0 &&
        <ReceiptCheck key={`${conversation}/${link.node_id}`} events={events} conversation={conversation} link={link} />}
      <div className="audit-filters">
        <button className={`chip ${filter === "" ? "on" : ""}`} onClick={() => setFilter("")} title="Show every entry">
          All
        </button>
        {(Object.keys(LABELS) as AuditKind[]).map((k) => (
          <button key={k} className={`chip ${filter === k ? "on" : ""}`} onClick={() => setFilter(filter === k ? "" : k)} title={`Show only ${LABELS[k].toLowerCase()} entries`}>
            {LABELS[k]}
          </button>
        ))}
      </div>
      <AuditPlayback key={JSON.stringify([conversation, filter])} entries={shown} labels={LABELS}>
        <ol className="audit-list">
          {shown.map((e) => (
            <li key={e.id} className={`audit-${e.kind}`}>
              <span className="audit-kind">{LABELS[e.kind]}</span>
              <time title={dateAndTime(e.ts)}>{clock(e.ts)}</time>
              <span className="audit-who">{e.who}{link?.enabled && ` #${e.seq}`}</span>
              <span className="audit-text">{e.text}</span>
            </li>
          ))}
          {!shown.length && <li className="muted small">Nothing logged yet.</li>}
        </ol>
      </AuditPlayback>
    </aside>
  );
}
