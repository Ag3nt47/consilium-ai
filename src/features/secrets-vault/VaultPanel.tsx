import { useMemo, useState } from "react";
import { dateAndTime } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { ApprovalRow, Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Section, type Column } from "../kit";
import { Field } from "../reach/Field";
import type { PanelProps } from "../registry";
import { vaultStep, vaultView, type VaultRow, type VaultStep, type VaultView } from "./api";

const KINDS: Record<string, string> = { own: "Yours", provider: "An AI's API key", bridge: "Phone bridge", gateway: "Gateway", api: "API client" };
const EMPTY = { name: "", note: "", value: "" };

export function VaultPanel({ onClose }: PanelProps) {
  const { on } = useCapability("secrets_vault");
  const { data: view, error, loading, refresh } = useEngine(vaultView, "secrets-vault/changed", [on]);
  const [asking, setAsking] = useState<VaultStep | null>(null);
  const [failed, setFailed] = useState("");
  const [busy, setBusy] = useState(false);
  const act = async (step: VaultStep) => {
    setBusy(true);
    setFailed("");
    try { await vaultStep({ step }); await refresh(); return true; } catch (reason) { setFailed(sentence(reason)); return false; } finally { setBusy(false); }
  };
  const columns = useMemo<Column<VaultRow>[]>(() => [
    { id: "name", label: "Name", sort: (row) => row.name.toLowerCase(), render: (row) => <><strong>{row.name}</strong>{row.note && <span className="kit-note"> {row.note}</span>}</> },
    { id: "kind", label: "What for", sort: (row) => KINDS[row.kind] ?? row.kind, render: (row) => KINDS[row.kind] ?? row.kind },
    { id: "changed", label: "Changed", sort: (row) => row.changed, render: (row) => dateAndTime(row.changed) },
    { id: "remove", label: "", render: (row) => <button type="button" className="btn ghost" aria-label={`Delete ${row.name}`} onClick={() => setAsking({ what: "remove", kind: row.kind, name: row.name })}>Delete</button> },
  ], []);
  return (
    <Dialog title="Secrets vault" size="wide" note="Keys and passwords, encrypted on this computer. They are never shown again, not here either." onClose={onClose}
      footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <CapabilitySwitch id="secrets_vault" />
      {error && <p className="kit-error" role="alert">The vault could not be read: {error}</p>}
      {loading && !view && <p className="kit-note">Opening the vault…</p>}
      {view && (view.state === "none" ? on && <Create view={view} busy={busy} act={act} /> : <Lock view={view} busy={busy} act={act} ask={setAsking} />)}
      {failed && <p className="kit-error" role="alert">{failed}</p>}
      {asking && <Sure step={asking} act={async (step) => { if (await act(step)) setAsking(null); }} close={() => setAsking(null)} />}
      {view && view.state !== "none" && view.state !== "damaged" && <>
        <Section title="What is kept" note="Names only. A value can be replaced or deleted, and not looked at.">
          <DataTable caption="Secrets in the vault" columns={columns} rows={view.entries} rowKey={(row) => `${row.kind}/${row.name}`} firstSort={{ column: "name", direction: "ascending" }}
            empty={<EmptyState title="Nothing is kept yet.">Add a secret below, or move your AIs' keys in.</EmptyState>} />
        </Section>
        {on && view.state === "open" && <Add busy={busy} act={act} />}
        <Section title="The AIs' own API keys">
          <div className="reach-state">
            <Badge tone={view.provider_keys ? "good" : view.plain_keys ? "warn" : "plain"} mark>{view.provider_keys ? "In the vault" : view.plain_keys ? `${view.plain_keys} in a plain file` : "None saved"}</Badge>
            <p className="kit-note">{view.provider_keys ? "While the vault is locked, the AIs that need a key cannot answer."
              : "Keys you gave in Add AI lie in a file only your account can read, but anything running as you can read it too."}</p>
            <button type="button" className="btn" disabled={busy || view.state !== "open" || (!on && !view.provider_keys)} onClick={() => (view.provider_keys ? setAsking({ what: "move_keys", into: false }) : void act({ what: "move_keys", into: true }))}>
              {view.provider_keys ? "Move them back out" : "Move them into the vault"}</button>
          </div>
        </Section>
      </>}
      <Section title="Using a secret in a command" note="The AI writes the secret's name and the exact command. You approve both on a card in the chat, and once more in your system's own dialog.">
        <CapabilitySwitch id="vault_release" />
      </Section>
    </Dialog>
  );
}

type Act = (step: VaultStep) => Promise<boolean>;

function Create({ view, busy, act }: { view: VaultView; busy: boolean; act: Act }) {
  const [typed, setTyped] = useState(false);
  return (
    <Section title="Set it up" note="Something has to keep the key that opens the vault.">
      <div className="kit-row">
        <button type="button" className="btn primary" disabled={busy} onClick={() => void act({ what: "create", passphrase: null })}>Use {view.system}</button>
        <button type="button" className="btn ghost" aria-expanded={typed} disabled={busy} onClick={() => setTyped(!typed)}>Use a passphrase</button>
      </div>
      <p className="kit-note">{view.system[0].toUpperCase() + view.system.slice(1)} opens the vault by itself while you are signed in. A passphrase is asked for after each start of Consilium.</p>
      {typed && <Passphrase busy={busy} verb="Make the vault" onGive={(passphrase) => act({ what: "create", passphrase })} />}
    </Section>
  );
}

function Passphrase({ busy, verb, once = false, onGive }: { busy: boolean; verb: string; once?: boolean; onGive: (passphrase: string) => Promise<boolean> }) {
  const [first, setFirst] = useState("");
  const [again, setAgain] = useState("");
  const differs = !once && again !== "" && first !== again;
  return (
    <form className="reach-form" onSubmit={async (event) => { event.preventDefault(); if (await onGive(first)) { setFirst(""); setAgain(""); } }}>
      <div className="reach-fields">
        <Field label="Passphrase" secret value={first} onChange={setFirst} note={once ? undefined : "At least 10 characters. A few unrelated words are easy to remember."} />
        {!once && <Field label="The same again" secret value={again} onChange={setAgain} note={differs ? "The two are not the same." : "Nobody can recover it. Without it the vault stays shut."} />}
      </div>
      <div className="kit-row"><button type="submit" className="btn primary" disabled={busy || !first || (!once && first !== again)}>{busy ? "One moment…" : verb}</button></div>
    </form>
  );
}

function Lock({ view, busy, act, ask }: { view: VaultView; busy: boolean; act: Act; ask: (step: VaultStep) => void }) {
  const [changing, setChanging] = useState(false);
  const open = view.state === "open", system = view.how === "system";
  return (
    <Section title="The lock">
      <div className="reach-state">
        <Badge tone={open ? "good" : "warn"} mark>{open ? "Open" : view.state === "damaged" ? "Cannot be read" : "Locked"}</Badge>
        <p className="kit-note">{open ? (system ? `The key is kept by ${view.system}.` : "Opened with your passphrase. It is asked for again after a restart.") : view.detail}</p>
        {open && <button type="button" className="btn ghost" disabled={busy} onClick={() => void act({ what: "lock" })}>Lock now</button>}
        {open && <button type="button" className="btn ghost" aria-expanded={changing} disabled={busy} onClick={() => setChanging(!changing)}>{system ? "Use a passphrase instead" : "Change the lock"}</button>}
        {view.state === "locked" && system && <button type="button" className="btn primary" disabled={busy} onClick={() => void act({ what: "unlock", passphrase: null })}>Open</button>}
        {!open && <button type="button" className="btn ghost" disabled={busy} onClick={() => ask({ what: "start_over" })}>Start a new vault</button>}
      </div>
      {view.state === "locked" && !system && <Passphrase busy={busy} once verb="Open" onGive={(passphrase) => act({ what: "unlock", passphrase })} />}
      {open && changing && <>
        {!system && <div className="kit-row"><button type="button" className="btn" disabled={busy} onClick={async () => { if (await act({ what: "protect", passphrase: null })) setChanging(false); }}>Let {view.system} keep the key</button></div>}
        <Passphrase busy={busy} verb="Use this passphrase" onGive={async (passphrase) => { const done = await act({ what: "protect", passphrase }); if (done) setChanging(false); return done; }} />
      </>}
    </Section>
  );
}

function Add({ busy, act }: { busy: boolean; act: Act }) {
  const [typed, setTyped] = useState(EMPTY);
  const set = (part: Partial<typeof EMPTY>) => setTyped((now) => ({ ...now, ...part }));
  return (
    <Section title="Add or replace a secret" note="Type it here and never in the chat, which every AI reads.">
      <form className="reach-form" onSubmit={async (event) => { event.preventDefault(); if (await act({ what: "put", ...typed, name: typed.name.trim() })) setTyped(EMPTY); }}>
        <div className="reach-fields">
          <Field label="Name" value={typed.name} onChange={(name) => set({ name })} placeholder="Deploy token" note="The AIs may see the name." />
          <Field label="Secret" secret value={typed.value} onChange={(value) => set({ value })} />
          <Field label="Note for yourself" value={typed.note} onChange={(note) => set({ note })} placeholder="Where it is used" />
        </div>
        <div className="kit-row"><button type="submit" className="btn primary" disabled={busy || !typed.name.trim() || !typed.value}>Keep it</button></div>
      </form>
    </Section>
  );
}

function Sure({ step, act, close }: { step: VaultStep; act: (step: VaultStep) => Promise<void>; close: () => void }) {
  if (step.what === "remove") return <ApprovalRow title={`Delete “${step.name}”?`} why={step.kind === "own" ? "It cannot be brought back." : "Whatever signs in with it stops working until you give it again."} risk="high" approve="Delete" deny="Keep it" onOnce={() => act(step)} onDeny={close} />;
  if (step.what === "move_keys") return <ApprovalRow title="Move the AIs' keys out of the vault?" why="They are written to api-keys.json as plain text again, where anything running as you can read them." risk="high" approve="Move them out" deny="Leave them" onOnce={() => act(step)} onDeny={close} />;
  return <ApprovalRow title="Start a new, empty vault?" why="The old one is kept beside it in Consilium's data folder, still locked. Everything in it has to be given again." risk="high" approve="Start a new one" deny="Keep this one" onOnce={() => act(step)} onDeny={close} />;
}
