import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { api } from "./api";
import { PILOT_ACTION, PilotPicker, type PilotMenu } from "./PilotPicker";
import { sortAdapters, triedMark, type HarnessAdapter } from "./app-harness.mjs";
import { HarnessIcon } from "./HarnessIcon";
import { connectAgentToHarnesses, harnessPilotNote } from "./harness-adapter.mjs";
import { PRESETS, SUPER_HARNESS, appHarness, harnessBlocker, harnessPrompt, nameTaken, pilotsFor, presetHarness, references, type Harness } from "./council-harnesses";

interface Props {
  versionMark?: React.ReactNode;
  switchBladeUpdates?: React.ReactNode;
  pilots: PilotMenu;
  save: (next: Harness[]) => void;
  initial: string;
  back?: () => void;
  conversation: string | null;
  workspace: string | null;
  busy: boolean;
  launch: (agent: string, prompt: string) => Promise<void>;
  close: () => void;
}

export default function CouncilHarnesses({ pilots, save, initial, back, conversation, workspace, busy, launch, close, versionMark, switchBladeUpdates }: Props) {
  const { saved } = pilots;
  const dialog = useRef<HTMLDialogElement>(null);
  const openedIn = useRef(conversation);
  const sending = useRef(false);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const [active, setActive] = useState(initial);
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [removing, setRemoving] = useState(false);
  const [editing, setEditing] = useState(false);
  const [name, setName] = useState("");
  const [instructions, setInstructions] = useState("");
  const [catalogId, setCatalogId] = useState("");
  const [pilotDrafts, setPilotDrafts] = useState<Record<string, string>>({});
  const [connectAllAgent, setConnectAllAgent] = useState("");
  const [newPilot, setNewPilot] = useState("");
  const [adapters, setAdapters] = useState<HarnessAdapter[]>();
  const [appError, setAppError] = useState("");
  const [scan, setScan] = useState(0);
  const selected = saved.find((h) => h.id === active);
  const agents = selected ? pilotsFor(selected, pilots.agents) : pilots.agents;
  const runner = agents.find((a) => a.id === selected?.agent);
  const preset = PRESETS.find((p) => p.id === active);
  const task = drafts[active] ?? "";
  const apps = adapters?.filter((a) => !saved.some((h) => h.id === appHarness(a).id)) ?? [];
  const cards = references.filter((card) => !saved.some((h) => h.id === card.id));
  const referenceAdapter = selected?.kind === "reference"
    ? adapters?.find((a) => `reference:${a.id}` === selected.id)
    : undefined;
  const app = apps.find((a) => appHarness(a).id === catalogId);
  const catalogItem = app ? appHarness(app) : cards.find((card) => card.id === catalogId);
  const blocker = !conversation ? "Open a conversation before running a harness."
    : conversation !== openedIn.current ? "The conversation changed. Reopen Harnesses in the new chat."
    : busy ? "Wait for the current turn to finish before running a harness."
    : !agents.length ? "No AI is ready. Check sign-in, usage and the power switches in this chat."
    : selected ? harnessBlocker(selected, runner, workspace, adapters) : "";
  const pilotNote = selected ? harnessPilotNote(runner) : "";

  useLayoutEffect(() => {
    const element = dialog.current!;
    element.showModal();
    return () => element.close();
  }, []);

  useEffect(() => {
    let cancelled = false;
    setAppError("");
    setAdapters(undefined);
    const request = scan ? api.refreshAppHarness() : api.appHarness();
    request.then((view) => {
      if (!cancelled) setAdapters(sortAdapters(view.adapters));
    }).catch((reason) => {
      if (!cancelled) {
        setAdapters([]);
        setAppError(`Couldn’t load apps. ${reason}`);
      }
    });
    return () => { cancelled = true; };
  }, [scan]);

  function choose(id: string) {
    setActive(id);
    setEditing(false);
    setRemoving(false);
    setCatalogId("");
    setNewPilot("");
    setError("");
  }

  function add(item: Harness) {
    pilots.assign(item, pilotDrafts[item.id] ?? item.agent);
    const remaining = { ...pilotDrafts };
    delete remaining[item.id];
    setPilotDrafts(remaining);
    choose(item.id);
  }

  function draftPicker(item: Harness) {
    return <PilotPicker key={item.id} agents={agents} name={item.name} value={pilotDrafts[item.id] ?? ""}
      choose={(agent) => setPilotDrafts({ ...pilotDrafts, [item.id]: agent })} />;
  }

  function editCustom() {
    setName(selected?.name ?? "");
    setInstructions(selected?.kind === "custom" ? selected.instructions : "");
    if (selected) setNewPilot(selected.agent);
    setEditing(true);
    setRemoving(false);
    setError("");
  }

  function saveCustom() {
    if (!name.trim() || !instructions.trim()) return;
    if (nameTaken(name, saved, active, adapters)) {
      setError("This name is already used by another harness or app. Choose a different name.");
      return;
    }
    const next: Harness = {
      kind: "custom", id: active || `custom:${crypto.randomUUID()}`, agent: newPilot,
      name: name.trim(), instructions: instructions.trim(),
    };
    add(next);
  }

  function connectAllHarnesses() {
    if (!connectAllAgent) return;
    const allTargets: Harness[] = [
      SUPER_HARNESS,
      ...PRESETS.map(presetHarness),
      ...(adapters?.map(appHarness) ?? []),
      ...references,
      ...saved.filter((h) => h.kind === "custom"),
    ];
    save(connectAgentToHarnesses(saved, allTargets, connectAllAgent));
    setError("");
  }

  function remove() {
    const next = saved.filter((h) => h.id !== active);
    save(next);
    const remaining = { ...drafts };
    delete remaining[active];
    setDrafts(remaining);
    choose(next[0]?.id ?? "");
  }

  async function run() {
    if (sending.current || !selected || !runner || blocker || !task.trim()) return;
    sending.current = true;
    setPending(true);
    setError("");
    try {
      await launch(runner.id, harnessPrompt(selected, task, referenceAdapter));
      close();
    } catch (reason) {
      setError(`Couldn’t start the harness. ${reason}`);
    } finally {
      sending.current = false;
      setPending(false);
    }
  }

  const refresh = <button type="button" className="link" disabled={!adapters || pending}
    onClick={() => setScan((n) => n + 1)}>{adapters ? "Refresh apps" : "Checking apps…"}</button>;

  return <dialog ref={dialog} className="modal council-harnesses" aria-modal="true" aria-labelledby="harness-title"
    onCancel={(event) => { event.preventDefault(); if (!sending.current) close(); }}>
    <header className="harness-row">
      <h2 id="harness-title">Harnesses</h2>
      <button type="button" className="link harness-close" aria-label="Close harnesses" disabled={pending} onClick={close}>×</button>
    </header>
    <div className={saved.length ? "harness-layout" : ""}>
      {saved.length > 0 && <nav aria-label="Harnesses in Council">
        <div className="section-label">In Council</div>
        {saved.map((h) => <button type="button" key={h.id} disabled={pending} aria-current={active === h.id}
          onClick={() => choose(h.id)}>
          <strong>{h.name}{h.kind === "builtin" && versionMark}</strong>
          <small>{h.agent ? pilotsFor(h, pilots.agents).find((a) => a.id === h.agent)?.name ?? "AI unavailable" : PILOT_ACTION}</small>
        </button>)}
        <button type="button" disabled={pending} aria-current={!active} onClick={() => choose("")}>＋ Add harness</button>
      </nav>}
      <section className="harness-content">
        {editing ? <>
          <h3>{selected ? "Edit harness" : "Custom harness"}</h3>
          <label>Name
            <input autoFocus maxLength={80} value={name} onChange={(e) => setName(e.target.value)} placeholder="Level design review" />
          </label>
          <label>Reusable instructions
            <textarea rows={6} maxLength={8000} value={instructions} onChange={(e) => setInstructions(e.target.value)}
              placeholder="Review the level layout for pacing, landmarks and difficulty spikes. Suggest three changes and a playtest for each." />
          </label>
          <PilotPicker agents={agents} name={selected?.name} value={newPilot} choose={setNewPilot} />
          <small>Saved on this computer. Each run includes these instructions in the chat.</small>
          <div className="harness-row">
            <button type="button" className="btn ghost" onClick={() => choose(active)}>Cancel</button>
            <button type="button" className="btn primary" disabled={!name.trim() || !instructions.trim()} onClick={saveCustom}>
              {selected ? "Save changes" : "Add to Council"}
            </button>
          </div>
        </> : !selected ? <>
          <h3>Add a harness to the Council</h3>
          <p>Choose any cloud or local AI for each harness, or connect one AI to all harnesses at once.</p>
          <div className="harness-row">
            <PilotPicker agents={pilots.agents} name="all harnesses" value={connectAllAgent} choose={setConnectAllAgent} />
            <button type="button" className="btn" disabled={!connectAllAgent} onClick={connectAllHarnesses}>
              Connect to all harnesses
            </button>
          </div>
          <div className="harness-presets">
            {PRESETS.map((p) => {
              const added = saved.find((h) => h.id === p.id);
              const item = presetHarness(p);
              return <div className="harness-preset" key={p.id}>
                <HarnessIcon id={p.id} />
                <strong>{p.name}</strong>
                <small>{p.description}</small>
                {added ? <PilotPicker agents={agents} name={added.name} value={added.agent}
                  choose={(agent) => pilots.assign(added, agent)} /> : draftPicker(item)}
                {added ? <button type="button" className="link" aria-label={`Manage ${p.name} in Council`}
                  onClick={() => choose(p.id)}>✓ In Council</button> :
                  <button type="button" className="link" aria-label={`Add ${p.name} to Council`}
                    onClick={() => add(item)}>＋ Add to Council</button>}
              </div>;
            })}
          </div>
          <div className="harness-row">
            <strong>Apps and catalogue harnesses</strong>
            {refresh}
          </div>
          {apps.length > 0 || cards.length > 0 ? <>
            <div className="harness-row">
              <select aria-label="App or catalogue harness" value={catalogItem?.id ?? ""} onChange={(e) => setCatalogId(e.target.value)}>
                <option value="">Choose a harness…</option>
                {apps.length > 0 && <optgroup label="App harnesses">
                  {apps.map((a) => <option key={appHarness(a).id} value={appHarness(a).id}>
                    {a.name}{a.source === "own" ? " · Custom adapter" : ""}{!a.command ? " · Reference only" : !a.found ? " · Not found" : ""}
                  </option>)}
                </optgroup>}
                {cards.length > 0 && <optgroup label="Red Team AI">
                  {cards.map((card) => <option key={card.id} value={card.id}>{card.name}</option>)}
                </optgroup>}
              </select>
              <button type="button" className="btn" disabled={!catalogItem} onClick={() => catalogItem && add(catalogItem)}>Add to Council</button>
            </div>
            {catalogItem && draftPicker(catalogItem)}
            {app && <small>{app.can.join(" · ")} {triedMark(app)}</small>}
            {catalogItem?.kind === "reference" && <small>Run through your chosen pilot in this chat.</small>}
          </> : adapters && !appError && <small>No more apps to add. Manage adapters in Settings → Tools → App harness.</small>}
          <button type="button" className="btn ghost" onClick={editCustom}>＋ Create custom harness</button>
          {back && <button type="button" className="link harness-back" onClick={back}>Back</button>}
        </> : <>
          <div className="harness-row">
            <h3>{selected.name}{selected.kind === "builtin" && versionMark}</h3>
            {selected.kind === "custom" && <button type="button" className="link" disabled={pending} onClick={editCustom}>Edit</button>}
            {selected.kind === "builtin" ? <span className="harness-included">Free · Built in</span> :
              <button type="button" className="link" disabled={pending} onClick={() => setRemoving(true)}>Remove</button>}
          </div>
          {selected.kind === "builtin" && switchBladeUpdates}
          {removing ? <>
            <p>Remove {selected.name} from the Council?{selected.kind === "custom" && " This also deletes its saved instructions."} Past chats stay intact.</p>
            <div className="harness-row">
              <button type="button" className="btn ghost" onClick={() => setRemoving(false)}>Cancel</button>
              <button type="button" className="btn" onClick={remove}>Remove from Council</button>
            </div>
          </> : <>
            {selected.kind === "builtin" ? <p>
              Give any cloud or local AI short coding, reasoning or writing guidance. Supported calculations run directly.
              SwitchBlade installs and updates with Consilium. This run works even when automatic use is off.
            </p> : selected.kind === "custom" ? <details>
              <summary>Saved instructions</summary><p>{selected.instructions}</p>
            </details> : selected.kind === "app" ? <div className="harness-row">
              <small>App harness</small>{refresh}
            </div> : selected.kind === "reference" ? <p>
              Run the {selected.name} Red Team AI workflow with your chosen pilot within this chat’s permissions.
            </p> : preset && <p>{preset.description}</p>}
            <PilotPicker agents={agents} name={selected.name} disabled={pending} value={selected.agent}
              choose={(agent) => { pilots.assign(selected, agent); setError(""); }} />
            {pilotNote && <small role="status">{pilotNote}</small>}
            <label>Task
              <textarea rows={4} maxLength={12000} disabled={pending} value={task}
                placeholder={selected.kind === "builtin" ? "Try 17.5% of 360, or paste a failing test and ask for a fix." : preset?.example ?? "What should the AI do on this run?"}
                onChange={(e) => { setDrafts({ ...drafts, [active]: e.target.value }); setError(""); }} />
            </label>
            {blocker ? <small role="status">{blocker}</small> :
              <small>{!workspace || runner?.access === "chat" ? "Chat only. Include any relevant code in the task." :
                "This run uses the current project and the AI’s existing permissions."} Results appear in this chat.</small>}
            <div className="harness-row">
              <small>{runner && `Assigned to ${runner.name}`}</small>
              <button type="button" className="btn primary" disabled={pending || !runner || !task.trim() || !!blocker}
                onClick={() => void run()}>{pending ? "Starting…" : "Run harness"}</button>
            </div>
          </>}
        </>}
        {appError && !editing && (!selected || selected.kind === "app") && <small role="alert">{appError}</small>}
        {pilots.error && <small role="alert">{pilots.error}</small>}
        {error && <small role="alert">{error}</small>}
      </section>
    </div>
  </dialog>;
}
