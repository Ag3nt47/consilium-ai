import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { api, type AgentInfo, type LocalPowerReport } from "./api";
import { PILOT_ACTION, PilotPicker, type PilotMenu } from "./PilotPicker";
import { LowMemoryWarning } from "./localpower";
import { sortAdapters, triedMark, type HarnessAdapter } from "./app-harness.mjs";
import { HarnessIcon } from "./HarnessIcon";
import { DEFENSIVE_REVIEW, PRESETS, SUPER_HARNESS, appHarness, harnessBlocker, harnessPrompt, isReportReview, nameTaken, presetHarness, references, startHarnessPilot, type Harness } from "./council-harnesses";
import { planHarnessAssignments } from "./harness-assignment";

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
  pilotBlocker: (agent: AgentInfo) => string;
  connect: (agent: AgentInfo) => Promise<void>;
  refreshPilots: () => Promise<void>;
  launch: (agent: string, prompt: string) => Promise<void>;
  close: () => void;
}

function AssignAcrossHarnesses({ pilots, adapters, save }: Pick<Props, "pilots" | "save"> & { adapters: HarnessAdapter[] }) {
  const [id, setId] = useState("");
  const [replace, setReplace] = useState(false);
  const [notice, setNotice] = useState("");
  const pilot = pilots.agents.find((a) => a.id === id);
  const catalog = [SUPER_HARNESS, ...PRESETS.map(presetHarness), ...references,
    ...adapters.map(appHarness), ...pilots.saved.filter((h) => h.kind === "custom")];
  const plan = planHarnessAssignments(pilots.saved, catalog, pilots.agents, id, replace);
  const changes = plan.added + plan.assigned + plan.replaced;
  return <details className="harness-batch">
    <summary>Assign one pilot across harnesses</summary>
    <div>
      <small>Includes SwitchBlade, presets, custom harnesses, app cards and defensive report reviews.
        This saves choices on this computer. It won’t add an AI to the Council, start a model or send a task.</small>
      <PilotPicker name="all harnesses" agents={pilots.agents} value={id}
        choose={(value) => { setId(value); setReplace(false); setNotice(""); }} />
      <label><input type="checkbox" checked={replace} disabled={!pilot}
        onChange={(e) => { setReplace(e.target.checked); setNotice(""); }} /> Replace existing pilot assignments</label>
      <div className="harness-row">
        <small role="status">{notice || (pilot
          ? `${plan.added} new · ${plan.assigned} unassigned · ${plan.replaced} replacements`
          : "Choose a pilot to preview changes.")}</small>
        <button type="button" className="btn" disabled={!pilot || !changes} onClick={() => {
          if (!pilot || !changes) return;
          save(plan.next);
          setNotice(`Assigned ${pilot.name} to ${changes} ${changes === 1 ? "harness" : "harnesses"}.`);
          setReplace(false);
        }}>Apply assignments</button>
      </div>
    </div>
  </details>;
}

export default function CouncilHarnesses({ pilots, save, initial, back, conversation, workspace, busy, pilotBlocker, connect, refreshPilots, launch, close, versionMark, switchBladeUpdates }: Props) {
  const { saved, agents } = pilots;
  const dialog = useRef<HTMLDialogElement>(null);
  const openedIn = useRef(conversation);
  const sending = useRef(false);
  const [action, setAction] = useState<"run" | "connect" | null>(null);
  const runButton = useRef<HTMLButtonElement>(null);
  const currentStart = useRef<symbol | LocalPowerReport | null>(null);
  const [startup, setStartup] = useState<"starting" | LocalPowerReport | null>(null);
  const requestId = useRef("");
  const [report, setReport] = useState("");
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
  const reviewing = selected && isReportReview(selected);
  const runner = agents.find((a) => a.id === selected?.agent);
  const preset = PRESETS.find((p) => p.id === active);
  const task = drafts[active] ?? "";
  const apps = adapters?.filter((a) => !saved.some((h) => h.id === appHarness(a).id)) ?? [];
  const cards = references.filter((card) => !saved.some((h) => h.id === card.id));
  const app = apps.find((a) => appHarness(a).id === catalogId);
  const catalogItem = app ? appHarness(app) : cards.find((card) => card.id === catalogId);
  const chatBlocker = !conversation ? "Open a conversation before running a harness."
    : conversation !== openedIn.current ? "The conversation changed. Reopen Harnesses in the new chat."
    : busy ? "Wait for the current turn to finish before running a harness." : "";
  const needsConnection = !!runner && !runner.member;
  const providerBlocker = runner ? pilotBlocker(runner) : "";
  const blocker = chatBlocker || providerBlocker || (selected
    ? harnessBlocker(selected, runner, workspace, adapters) : "");
  const working = action !== null || startup !== null;

  useLayoutEffect(() => {
    const element = dialog.current!;
    element.showModal();
    return () => {
      currentStart.current = null;
      if (requestId.current) void api.cancelHarnessReview(requestId.current).catch(() => {});
      element.close();
    };
  }, []);

  function updateStart(value: symbol | LocalPowerReport | null) {
    currentStart.current = value;
    setStartup(typeof value === "symbol" ? "starting" : value);
  }

  // Invalidate the original click even if the user later switches back to the same chat or pilot.
  useLayoutEffect(() => {
    if (!currentStart.current) return;
    updateStart(null);
    setError("The chat or assigned AI changed. Nothing was sent.");
  }, [conversation, workspace, chatBlocker, providerBlocker, selected, task,
    runner?.id, runner?.access, runner?.model, runner?.ollama_tag, runner?.path, runner?.local_model]);

  // Wait for the refreshed roster to render before using the current chat and pilot permissions.
  useLayoutEffect(() => {
    if (!startup || startup === "starting" || startup !== currentStart.current) return;
    if (startup.state === "off" && runner?.local_power === "off" && !blocker) return;
    updateStart(null);
    if (startup.state === "on" && runner?.local_power === "on" && !blocker && dialog.current?.open) {
      void run();
    } else {
      setError("Couldn’t confirm the assigned AI is ready. Nothing was sent.");
    }
  }, [startup, runner?.local_power, blocker]);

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
    setReport("");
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

  async function startPilot(approval: LocalPowerReport | null) {
    if (currentStart.current !== approval || !conversation || runner?.local_power !== "off" || blocker) return;
    const attempt = Symbol();
    const isCurrent = () => currentStart.current === attempt;
    updateStart(attempt);
    try {
      const result = await startHarnessPilot(runner.id, conversation, !!approval, api.localPowerOn, refreshPilots);
      if (isCurrent()) updateStart(result);
    } catch (reason) {
      if (!isCurrent()) return;
      updateStart(null);
      setError(`Couldn’t start ${runner.name}. ${reason}`);
    }
  }

  async function run() {
    if (sending.current || currentStart.current || !conversation || !selected || !runner || blocker || !task.trim()) return;
    setError("");
    setReport("");
    if (runner.local_power === "off") return startPilot(null);
    sending.current = true;
    setAction("run");
    try {
      if (reviewing) {
        requestId.current = crypto.randomUUID();
        const text = await api.reviewHarnessEvidence(conversation, runner.id, requestId.current, task);
        setReport(text);
        return;
      }
      await launch(runner.id, harnessPrompt(selected, task));
      close();
    } catch (reason) {
      setError(reviewing ? String(reason) : `Couldn’t start the harness. ${reason}`);
    } finally {
      requestId.current = "";
      sending.current = false;
      setAction(null);
    }
  }

  function dismiss() {
    if (sending.current) return;
    currentStart.current = null;
    close();
  }

  async function connectPilot() {
    if (sending.current || !runner || !needsConnection || chatBlocker) return;
    sending.current = true;
    setAction("connect");
    setError("");
    try {
      await connect(runner);
    } catch (reason) {
      setError(`Couldn’t add the AI to the Council. ${reason}`);
    } finally {
      sending.current = false;
      setAction(null);
    }
  }

  const refresh = <button type="button" className="link" disabled={!adapters || working}
    onClick={() => setScan((n) => n + 1)}>{adapters ? "Refresh apps" : "Checking apps…"}</button>;

  return <dialog ref={dialog} className="modal council-harnesses" aria-modal="true" aria-labelledby="harness-title"
    onCancel={(event) => { event.preventDefault(); dismiss(); }}>
    <header className="harness-row">
      <h2 id="harness-title">Harnesses</h2>
      <button type="button" className="link harness-close" aria-label="Close harnesses" disabled={!!action} onClick={dismiss}>×</button>
    </header>
    <div className={saved.length ? "harness-layout" : ""}>
      {saved.length > 0 && <nav aria-label="Harnesses in Council">
        <div className="section-label">In Council</div>
        {saved.map((h) => <button type="button" key={h.id} disabled={working} aria-current={active === h.id}
          onClick={() => choose(h.id)}>
          <strong>{h.name}{h.kind === "builtin" && versionMark}</strong>
          <small>{h.agent ? agents.find((a) => a.id === h.agent)?.name ?? "AI unavailable" : PILOT_ACTION}</small>
        </button>)}
        <button type="button" disabled={working} aria-current={!active} onClick={() => choose("")}>＋ Add harness</button>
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
          <PilotPicker agents={agents}
            name={selected?.name} value={newPilot} choose={setNewPilot} />
          <small>Saved on this computer. Each run includes these instructions in the chat.</small>
          <div className="harness-row">
            <button type="button" className="btn ghost" onClick={() => choose(active)}>Cancel</button>
            <button type="button" className="btn primary" disabled={!name.trim() || !instructions.trim()} onClick={saveCustom}>
              {selected ? "Save changes" : "Add to Council"}
            </button>
          </div>
        </> : !selected ? <>
          <h3>Add a harness to the Council</h3>
          {adapters && !appError && <AssignAcrossHarnesses pilots={pilots} adapters={adapters}
            save={(next) => { save(next); setPilotDrafts({}); setCatalogId(""); }} />}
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
            {catalogItem?.kind === "reference" && <small>Review an existing report and get suggested fixes.</small>}
          </> : adapters && !appError && <small>No more apps to add. Manage adapters in Settings → Tools → App harness.</small>}
          <button type="button" className="btn ghost" onClick={editCustom}>＋ Create custom harness</button>
          {back && <button type="button" className="link harness-back" onClick={back}>Back</button>}
        </> : <>
          <div className="harness-row">
            <h3>{selected.name}{selected.kind === "builtin" && versionMark}</h3>
            {selected.kind === "custom" && <button type="button" className="link" disabled={working} onClick={editCustom}>Edit</button>}
            {selected.kind === "builtin" ? <span className="harness-included">Free · Built in</span> :
              <button type="button" className="link" disabled={working} onClick={() => setRemoving(true)}>Remove</button>}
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
              Give the selected AI short coding, reasoning or writing guidance. Supported calculations run directly.
              SwitchBlade installs and updates with Consilium. This run works even when automatic use is off.
            </p> : selected.kind === "custom" ? <details>
              <summary>Saved instructions</summary><p>{selected.instructions}</p>
            </details> : selected.kind === "app" ? <div className="harness-row">
              <small>App harness</small>{refresh}
            </div> : selected.kind === "reference" ? <p>
              Paste an existing {selected.name} report for remediation advice. This review won’t launch {selected.name}.
            </p> : preset && <p>{preset.description}</p>}
            <PilotPicker agents={agents} name={selected.name} disabled={working} value={selected.agent}
              choose={(agent) => { pilots.assign(selected, agent); setError(""); setReport(""); }} />
            {needsConnection && <button type="button" className="btn ghost" disabled={working || !!chatBlocker}
              onClick={() => void connectPilot()}>{action === "connect" ? "Adding…" : `Add ${runner.name} to Council`}</button>}
            <label>{reviewing ? "Evidence to review" : "Task"}
              <textarea rows={4} maxLength={12000} disabled={working} value={task}
                placeholder={reviewing ? DEFENSIVE_REVIEW.example : selected.kind === "builtin" ? "Try 17.5% of 360, or paste a failing test and ask for a fix." : preset?.example ?? "What should the AI do on this run?"}
                onChange={(e) => { setDrafts({ ...drafts, [active]: e.target.value }); setError(""); setReport(""); }} />
            </label>
            {startup === "starting" ? <small role="status">Starting {runner?.name}… Close this window to cancel the request.</small>
            : blocker ? <small role="status">{blocker}</small> : reviewing ?
              <small>Only the pasted evidence and review instructions go to {runner ? (runner.local_model ? runner.name + "’s configured model server" : runner.company) : "the chosen pilot"}.
                The answer stays in this window until you switch harnesses or close it.</small> :
              <small>{!workspace || runner?.access === "chat" ? "Chat only. Include any relevant code in the task." :
                "This run uses the current project and the AI’s existing permissions."} Results appear in this chat.</small>}
            <div className="harness-row">
              <small>{runner && (!blocker && !working && runner.local_power === "off"
                ? `${reviewing ? "Review evidence" : "Run harness"} will turn on ${runner.name} first.`
                : `Assigned to ${runner.name}`)}</small>
              {reviewing && action === "run" ?
                <button type="button" className="btn" onClick={() => void api.cancelHarnessReview(requestId.current)
                  .catch((e) => setError(String(e)))}>Stop review</button> :
                <button ref={runButton} type="button" className="btn primary" disabled={working || !runner || !task.trim() || !!blocker}
                  onClick={() => void run()}>{startup || action === "run" ? "Starting…" : reviewing ? "Review evidence" : "Run harness"}</button>}
            </div>
            {reviewing && report && <div className="harness-report" role="region" aria-label="Review result"
              aria-live="polite" tabIndex={0}>{report}</div>}
          </>}
        </>}
        {appError && !editing && (!selected || selected.kind === "app") && <small role="alert">{appError}</small>}
        {pilots.error && <small role="alert">{pilots.error}</small>}
        {error && <small role="alert">{error}</small>}
      </section>
    </div>
    {runner && startup && startup !== "starting" && startup.state === "off" &&
      <LowMemoryWarning agent={runner} report={startup} proceed={() => void startPilot(startup)}
        cancel={() => {
          updateStart(null);
          requestAnimationFrame(() => runButton.current?.focus({ preventScroll: true }));
        }} />}
  </dialog>;
}
