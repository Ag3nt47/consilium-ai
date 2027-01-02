import { useRef, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, type OllamaModel } from "./api";
import { later } from "./later";
import { nextServiceSelection, scanIsCurrent } from "./custom-ai-form.mjs";

const LocalModelFit = later(() => import("./LocalModelFit").then((module) => module.LocalModelFit));

/** Common services and local model servers. Each only fills in the form; the person can change anything. */
const PRESETS: { label: string; name: string; url: string; local: boolean; model?: string; hint: string }[] = [
  { label: "Ollama (this computer)", name: "Llama", url: "http://localhost:11434/v1", local: true, model: "llama3.2", hint: "Install Ollama, run `ollama pull llama3.2`, and leave it running. No key needed." },
  { label: "Strata (this computer)", name: "Strata", url: "http://127.0.0.1:8080/v1", local: true, hint: "Optional: install Strata from its official release, launch a model, then scan it here. No key is needed for the default local-only server." },
  { label: "LM Studio (this computer)", name: "LMStudio", url: "http://localhost:1234/v1", local: true, hint: "In LM Studio, load a model and start the local server. No key needed." },
  { label: "OpenRouter", name: "OpenRouter", url: "https://openrouter.ai/api/v1", local: false, hint: "One key for hundreds of models. Create it at openrouter.ai/keys." },
  { label: "Mistral", name: "Mistral", url: "https://api.mistral.ai/v1", local: false, model: "mistral-large-latest", hint: "Create a key at console.mistral.ai." },
  { label: "Groq", name: "Groq", url: "https://api.groq.com/openai/v1", local: false, hint: "Create a key at console.groq.com." },
  { label: "Together AI", name: "Together", url: "https://api.together.xyz/v1", local: false, hint: "Create a key at api.together.ai." },
  { label: "OpenAI API", name: "OpenAIAPI", url: "https://api.openai.com/v1", local: false, model: "gpt-4.1", hint: "Uses an OpenAI API key, billed separately from a ChatGPT plan." },
  { label: "Other (any OpenAI-compatible API)", name: "", url: "", local: false, hint: "Enter the service's API address; it usually ends in /v1." },
];

/** "Add your own AI": any OpenAI-compatible service with a key, or a model on this computer or home network. */
export function CustomAiForm({ onAdded, onError, availableGiB }: { onAdded: (id: string) => void; onError: (e: string) => void; availableGiB?: number }) {
  const [preset, setPreset] = useState(-1);
  const [name, setName] = useState("");
  const [url, setUrl] = useState("");
  const [model, setModel] = useState("");
  const [local, setLocal] = useState(false);
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [ollamaModels, setOllamaModels] = useState<OllamaModel[]>([]);
  const [probingOllama, setProbingOllama] = useState(false);
  const [strataModels, setStrataModels] = useState<string[]>([]);
  const [probingStrata, setProbingStrata] = useState(false);
  const ollamaScan = useRef(0);
  const strataScan = useRef(0);
  const [placementRevision, setPlacementRevision] = useState(0);

  function invalidateOllamaScan() {
    ollamaScan.current += 1;
    setProbingOllama(false);
  }

  function invalidateStrataScan() {
    strataScan.current += 1;
    setProbingStrata(false);
  }

  // A typed key and discovered models belong only to the destination the person entered them for.
  function changeService(address: string, isLocal: boolean, presetOverride?: number) {
    const next = nextServiceSelection({ url, local, preset }, address, isLocal, presetOverride);
    invalidateOllamaScan();
    invalidateStrataScan();
    if (next.changed) {
      setKey("");
      setOllamaModels([]);
      setStrataModels([]);
    }
    setPreset(next.preset);
    setUrl(next.url);
    setLocal(next.local);
  }

  function pick(i: number) {
    const p = PRESETS[i];
    if (!p) return;
    setName(p.name);
    changeService(p.url, p.local, i);
    setModel(p.model ?? "");
    setOllamaModels([]);
    setStrataModels([]);
    if (p.label.startsWith("Ollama")) {
      scanOllama(p.url);
    } else if (p.label.startsWith("Strata")) {
      scanStrata(p.url);
    }
  }

  async function scanStrata(customUrl?: string) {
    const scan = ++strataScan.current;
    setProbingStrata(true);
    try {
      const target = customUrl ?? (url.trim() ? url.trim() : undefined);
      const models = await api.probeStrata(target);
      if (!scanIsCurrent(scan, strataScan.current)) return;
      setStrataModels(models.map(({ id }) => id));
      if (models.length === 1) setModel(models[0].id);
      if (models.length === 0 && !customUrl) {
        onError("Strata connected, but no running model was reported. Launch one in Strata, then scan again.");
      }
    } catch (e) {
      if (scanIsCurrent(scan, strataScan.current) && !customUrl) onError(String(e));
    } finally {
      if (scanIsCurrent(scan, strataScan.current)) setProbingStrata(false);
    }
  }

  async function scanOllama(customUrl?: string) {
    const scan = ++ollamaScan.current;
    setOllamaModels([]);
    setProbingOllama(true);
    try {
      const target = customUrl ?? (url.trim() ? url.trim() : undefined);
      const models = await api.probeOllama(target);
      if (!scanIsCurrent(scan, ollamaScan.current)) return;
      setOllamaModels(models);
      if (models.length === 0 && !customUrl) {
        onError("Ollama connected, but no models found. Run `ollama pull llama3.2`.");
      }
    } catch (e) {
      if (scanIsCurrent(scan, ollamaScan.current) && !customUrl) {
        onError(String(e));
      }
    } finally {
      if (scanIsCurrent(scan, ollamaScan.current)) setProbingOllama(false);
    }
  }

  async function importModel(m: OllamaModel) {
    setBusy(true);
    try {
      const id = await api.importOllamaModel(m, url.trim() ? url.trim() : undefined);
      setPlacementRevision((revision) => revision + 1);
      onAdded(id);
    } catch (e) {
      onError(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function add() {
    setBusy(true);
    try {
      const id = await api.addCustomAi(name, url, model, local, local ? "" : key);
      setKey("");
      changeService("", local, -1);
      setName("");
      setModel("");
      setPlacementRevision((revision) => revision + 1);
      onAdded(id);
    } catch (e) {
      onError(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="addai-card custom-ai-form">
      <div className="addai-head">
        <span className="agent-name">Add your own AI</span>
        <span className="muted small">a service with your own key, or a model on your computer</span>
      </div>
      <div className="custom-ai-presets">
        {PRESETS.map((p, i) => (
          <button key={p.label} title={p.hint} className={`btn ghost small-btn${preset === i ? " active" : ""}`} onClick={() => pick(i)}>
            {p.label}
          </button>
        ))}
      </div>
      {preset >= 0 && <p className="muted small">{PRESETS[preset].hint}</p>}
      {PRESETS[preset]?.label.startsWith("Strata") && (
        <p className="muted small">
          <button
            type="button"
            className="link"
            onClick={() => void openUrl("https://github.com/Niko1221/Strata/releases/latest").catch((e) => onError(`Couldn't open the Strata download: ${e}`))}
          >
            Download Strata from the official release
          </button>
          {" "}· Windows, Linux, and Apple-silicon Mac
        </p>
      )}
      <LocalModelFit availableGiB={availableGiB} ollamaModels={ollamaModels} refreshKey={placementRevision} />
      <div className="custom-ai-fields">
        <label>
          Name <span className="muted small">(you'll @mention it by this)</span>
          <input value={name} maxLength={24} onChange={(e) => setName(e.target.value)} placeholder="Mistral" />
        </label>
        <label>
          API address
          <input
            value={url}
            spellCheck={false}
            onChange={(e) => changeService(e.target.value, local)}
            placeholder="https://api.example.com/v1"
          />
        </label>
        {(preset === 0 || url.includes("11434")) && (
          <div className="ollama-scan-box" style={{ marginTop: "4px", marginBottom: "4px" }}>
            <div className="row wrap" style={{ gap: "6px", alignItems: "center" }}>
              <button
                type="button"
                className="btn ghost small-btn"
                disabled={probingOllama || busy}
                onClick={() => scanOllama()}
              >
                {probingOllama ? "Scanning Ollama…" : "Scan Installed Ollama Models"}
              </button>
              {ollamaModels.map((m) => (
                <button
                  key={m.name}
                  type="button"
                  title={`Import ${m.name} as Council AI`}
                  className="btn secondary small-btn"
                  disabled={busy}
                  onClick={() => importModel(m)}
                >
                  + {m.name}
                </button>
              ))}
            </div>
          </div>
        )}
        {(PRESETS[preset]?.label.startsWith("Strata") || url.includes(":8080/v1")) && (
          <div className="ollama-scan-box" style={{ marginTop: "4px", marginBottom: "4px" }}>
            <div className="row wrap" style={{ gap: "6px", alignItems: "center" }}>
              <button
                type="button"
                className="btn ghost small-btn"
                disabled={probingStrata || busy}
                onClick={() => scanStrata()}
              >
                {probingStrata ? "Scanning Strata…" : "Scan Running Strata Models"}
              </button>
              {strataModels.map((id) => (
                <button
                  key={id}
                  type="button"
                  title={`Use ${id} for this council AI`}
                  className={`btn secondary small-btn${model === id ? " active" : ""}`}
                  disabled={busy}
                  onClick={() => setModel(id)}
                >
                  {id}
                </button>
              ))}
            </div>
          </div>
        )}
        <label>
          Model <span className="muted small">(optional: blank uses the first the service lists)</span>
          <input
            value={model}
            spellCheck={false}
            onChange={(e) => {
              invalidateStrataScan();
              setModel(e.target.value);
            }}
            placeholder="model-name"
          />
        </label>
        <label className="row">
          <input type="checkbox" checked={local} onChange={(e) => changeService(url, e.target.checked)} />
          Runs on this computer or my home network (no key)
        </label>
        {!local && (
          <label>
            API key <span className="muted small">(saved only on this computer, never in the chat)</span>
            <input type="password" autoComplete="off" spellCheck={false} value={key} onChange={(e) => setKey(e.target.value)} placeholder="API key" />
          </label>
        )}
      </div>
      <div className="row end">
        <button
          title="Save this AI on this computer; then add it to the council from the list above"
          className="btn primary small-btn"
          disabled={busy || !name.trim() || !url.trim() || (!local && !key.trim())}
          onClick={add}
        >
          {busy ? "Adding…" : "Add AI"}
        </button>
      </div>
    </div>
  );
}
