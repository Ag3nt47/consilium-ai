import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { api, IN_APP, type ChatEvent, type LocalModelConfig, type OllamaModel } from "./api";

type TraceKind = "reply" | "diff" | "voice_summary";
type Trace = { id: string; kind: TraceKind; prompt: string; response: string; source_ref: string; approved_at: number };
type Evaluation = { promote: boolean; base: number; candidate: number; rows: number; clearly_worse: number; reasons: string[] };
type Adapter = { version: number; base_tag: string; candidate_tag: string; method: string; train_rows: number; eval_rows: number; modelfile: string; exported: boolean; evaluation: Evaluation | null };
type Activation = { version: number; tag: string; previous_model: string | null };
type Status = { storage: string; enabled: boolean; trainer_installed: boolean; qlora_installed: boolean; job: string | null; traces: Trace[]; adapters: Adapter[]; active: Record<string, Activation>; log: string };

const traceNames: Record<TraceKind, string> = { reply: "Conversation reply", diff: "Accepted code diff", voice_summary: "Preferred voice summary" };

export function TrainingPacks({ events, conversation, onModelChanged }: { events: ChatEvent[]; conversation: string | null; onModelChanged: () => void }) {
  const [status, setStatus] = useState<Status | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [note, setNote] = useState("");
  const [kind, setKind] = useState<TraceKind>("reply");
  const [selectedReply, setSelectedReply] = useState("");
  const [prompt, setPrompt] = useState("");
  const [response, setResponse] = useState("");
  const [sourceRef, setSourceRef] = useState("");
  const [basePath, setBasePath] = useState("");
  const [baseTag, setBaseTag] = useState("");
  const [qlora, setQlora] = useState(false);
  const [tags, setTags] = useState<OllamaModel[]>([]);
  const [agents, setAgents] = useState<LocalModelConfig[]>([]);
  const [agent, setAgent] = useState("");

  const refresh = async () => setStatus(await invoke<Status>("training_status"));
  useEffect(() => {
    if (!IN_APP) return;
    void refresh().catch((cause) => setError(String(cause)));
    void api.localModels().then((models) => {
      const local = models.filter((model) => model.runner === "ollama" && (!model.host || model.host === "local"));
      setAgents(local);
      setAgent(local[0]?.id ?? "");
    }).catch((cause) => setError(String(cause)));
  }, []);
  useEffect(() => {
    if (!IN_APP || (!busy && !status?.job)) return;
    const timer = window.setInterval(() => void refresh().catch((cause) => setError(String(cause))), 2000);
    return () => window.clearInterval(timer);
  }, [busy, status?.job]);

  async function action(command: string, args: Record<string, unknown> = {}, changed = false) {
    setBusy(true);
    setError("");
    setNote("");
    try {
      await invoke(command, args);
      await refresh();
      if (changed) onModelChanged();
      setNote(command === "training_approve" ? "Approved trace saved locally." : "Completed.");
      if (command === "training_approve") { setPrompt(""); setResponse(""); setSourceRef(""); setSelectedReply(""); }
    } catch (cause) { setError(String(cause)); }
    finally { setBusy(false); void refresh().catch((cause) => setError(String(cause))); }
  }

  async function chooseFolder() {
    try {
      const path = await open({ directory: true, title: "Select the local Hugging Face model folder" });
      if (typeof path === "string") setBasePath(path);
    } catch (cause) { setError(String(cause)); }
  }

  async function detectModels() {
    setError("");
    try { setTags(await api.probeOllama()); }
    catch (cause) { setError(String(cause)); }
  }

  function selectReply(id: string) {
    setSelectedReply(id);
    const index = events.findIndex((event) => event.id === id);
    if (index < 0) { setPrompt(""); setResponse(""); setSourceRef(""); return; }
    const reply = events[index];
    const human = events.slice(0, index).reverse().find((event) => event.sender === "human" && event.kind === "message");
    setPrompt(human?.text ?? "");
    setResponse(reply.text);
    setSourceRef(`${conversation ?? reply.conversation}/${reply.id}`);
  }

  if (!IN_APP) return <p className="muted small">Offline adapters and the approved traces collector are available in the desktop app.</p>;
  const working = busy || Boolean(status?.job);
  const replies = events.filter((event) => event.kind === "message" && event.sender !== "human" && event.sender !== "consilium").slice(-80).reverse();
  const runtimeReady = qlora ? status?.qlora_installed : status?.trainer_installed;
  return (
    <>
      <p className="muted small">Train a versioned adapter from examples you approve. Training reads local safetensors model files in an isolated Python environment. A matching Ollama base tag is needed to evaluate and activate the adapter.</p>
      <label className="toggle"><input type="checkbox" checked={status?.enabled ?? false} disabled={!status || working} onChange={(event) => void action("training_set_enabled", { enabled: event.target.checked })} /> Enable approved traces collector</label>
      {status && <p className="muted small">{status.traces.length} approved trace(s) · storage <code>{status.storage}</code></p>}
      <details>
        <summary>Approve and review training examples</summary>
        <label className="field">Example type <select value={kind} onChange={(event) => { setKind(event.target.value as TraceKind); setSelectedReply(""); setPrompt(""); setResponse(""); setSourceRef(""); }}>
          {Object.entries(traceNames).map(([id, label]) => <option key={id} value={id}>{label}</option>)}
        </select></label>
        {kind === "reply" && <label className="field">Choose an AI reply from this conversation <select value={selectedReply} onChange={(event) => selectReply(event.target.value)}>
          <option value="">Enter or paste an example</option>
          {replies.map((reply) => <option key={reply.id} value={reply.id}>{reply.sender} · {reply.text.replace(/\s+/g, " ").slice(0, 90)}</option>)}
        </select></label>}
        <label className="field">Prompt or original task <textarea style={{ width: "100%", resize: "vertical" }} rows={3} value={prompt} onChange={(event) => setPrompt(event.target.value)} /></label>
        <label className="field">Approved answer, diff or preferred summary <textarea style={{ width: "100%", resize: "vertical" }} rows={5} value={response} onChange={(event) => setResponse(event.target.value)} /></label>
        <label className="field">Source reference (optional) <input value={sourceRef} onChange={(event) => setSourceRef(event.target.value)} /></label>
        <button type="button" className="btn primary" disabled={!status?.enabled || working || !prompt.trim() || !response.trim()} onClick={() => void action("training_approve", { kind, prompt, response, sourceRef })}>Approve this trace 👍</button>
        <p className="muted small">Review the prompt and preferred answer before approving. Known secrets and home paths are masked on save. At least 25 independent prompts are needed for five training examples and twenty held-out evaluation prompts.</p>
        {status?.traces.slice().reverse().map((trace) => <details key={trace.id}>
          <summary>{traceNames[trace.kind]} · {trace.prompt.replace(/\s+/g, " ").slice(0, 80)}</summary>
          <p className="muted small">{new Date(trace.approved_at).toLocaleString()} · {trace.source_ref || "Manual approval"}</p>
          <pre style={{ whiteSpace: "pre-wrap", overflowWrap: "anywhere", maxHeight: 200, overflow: "auto" }}>{trace.prompt}{"\n\n→\n"}{trace.response}</pre>
          <button type="button" className="btn small-btn deny" disabled={working} onClick={() => void action("training_remove_trace", { id: trace.id })}>Remove trace from dataset</button>
        </details>)}
      </details>
      <div className="section-label">Optional offline LoRA trainer</div>
      <label className="field">Method <select value={qlora ? "qlora" : "lora"} disabled={working} onChange={(event) => setQlora(event.target.value === "qlora")}>
        <option value="lora">LoRA (CPU, CUDA, Apple MPS)</option><option value="qlora">QLoRA (CUDA, 4-bit)</option>
      </select></label>
      <div className="row">
        <span className="small">{runtimeReady ? "Installed" : "Not installed"}</span>
        <button className="btn ghost" type="button" disabled={working || !status || !!runtimeReady} onClick={() => void action("training_install", { qlora })}>Download and install trainer</button>
      </div>
      <p className="muted small">Installation downloads Python packages, including PyTorch, into a separate virtual environment. QLoRA needs CUDA-enabled PyTorch. The local unquantized Hugging Face base must match the Ollama model exactly.</p>
      <label className="field">Local Hugging Face base model directory <input value={basePath} placeholder="Folder containing config.json and safetensors" onChange={(event) => setBasePath(event.target.value)} /></label>
      <button className="btn ghost" type="button" disabled={working} onClick={() => void chooseFolder()}>Choose model folder</button>
      <label className="field">Matching installed Ollama model tag <input list="training-ollama-tags" value={baseTag} placeholder="For example qwen2.5:7b" onChange={(event) => setBaseTag(event.target.value)} /></label>
      <datalist id="training-ollama-tags">{tags.map((tag) => <option key={tag.name} value={tag.name} />)}</datalist>
      <div className="row">
        <button className="btn ghost" type="button" disabled={working} onClick={() => void detectModels()}>Detect local Ollama models</button>
        <button className="btn primary" type="button" disabled={working || !runtimeReady || !status?.enabled || status.traces.length < 5 || !basePath.trim() || !baseTag.trim()} onClick={() => void action("training_run", { basePath, baseTag, qlora })}>Train new adapter</button>
      </div>
      {status?.job && <div role="status" className="row"><span>{status.job}…</span><button type="button" className="btn deny" onClick={() => void invoke("training_cancel").catch((cause) => setError(String(cause)))}>Cancel</button></div>}
      {status && <p className="muted small">Trainer activity log <code>{status.log}</code></p>}
      <div className="section-label">Adapter versions &amp; evaluation</div>
      <label className="field">Local council AI <select value={agent} onChange={(event) => setAgent(event.target.value)}><option value="">Choose Ollama AI</option>{agents.map((model) => <option value={model.id} key={model.id}>{model.name} ({model.model})</option>)}</select></label>
      {status?.active[agent] && <div className="row"><b>Active v{status.active[agent].version}</b><button className="btn ghost" type="button" disabled={working} onClick={() => void action("training_rollback", { agent }, true)}>Rollback</button></div>}
      {status?.adapters.length === 0 && <p className="muted small">No completed adapter versions.</p>}
      {status?.adapters.slice().reverse().map((adapter) => <details key={adapter.version}>
        <summary>v{adapter.version} · {adapter.method.toUpperCase()} · {adapter.base_tag} · {adapter.evaluation?.promote ? "Passed evaluation" : adapter.evaluation ? "Failed evaluation" : "Awaiting evaluation"}</summary>
        <p className="muted small">{adapter.train_rows} approved training examples · {adapter.eval_rows} held-out prompts</p>
        <p className="small">Ollama tag <code>{adapter.candidate_tag}</code></p>
        <p className="small" style={{ overflowWrap: "anywhere" }}>Ollama Modelfile <code>{adapter.modelfile}</code></p>
        <p className="muted small">Export merges this adapter into a separate full safetensors model for Ollama import, using local storage for another copy of the base weights.</p>
        <div className="row">
          <button type="button" className="btn ghost small-btn" disabled={working || adapter.exported} onClick={() => void action("training_export", { version: adapter.version })}>{adapter.exported ? "Export ready" : "Prepare Ollama export"}</button>
          <button type="button" className="btn ghost small-btn" disabled={!adapter.exported} onClick={() => void navigator.clipboard.writeText(adapter.modelfile).then(() => setNote("Modelfile path copied."), (cause) => setError(String(cause)))}>Copy Modelfile path</button>
          <button type="button" className="btn ghost small-btn" disabled={working || adapter.eval_rows < 20} onClick={() => void action("training_evaluate", { version: adapter.version })}>Create and evaluate Ollama tag</button>
          <button type="button" className="btn primary small-btn" disabled={working || !agent || !adapter.evaluation?.promote || status.active[agent]?.version === adapter.version} onClick={() => void action("training_activate", { version: adapter.version, agent }, true)}>Activate evaluated adapter</button>
        </div>
        {adapter.evaluation && <p className="small">Held-out word-overlap scores {adapter.evaluation.base.toFixed(3)} base, {adapter.evaluation.candidate.toFixed(3)} candidate. {adapter.evaluation.clearly_worse} clearly worse result(s). {adapter.evaluation.reasons.join(" ")}</p>}
      </details>)}
      {error && <p className="small error" role="alert">{error}</p>}
      {note && <p className="muted small" role="status">{note}</p>}
    </>
  );
}
