import { useEffect, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { IN_APP } from "./api";
import "./voice-packs.css";
import {
  automaticPan, cancelVoicePack, connectVoiceProvider, declineVoicePack, installVoicePack,
  refreshVoicePacks, setVoiceOptions, setVoicePersona, setVoiceSharing, setVoiceStorage, subscribeVoicePacks,
  uninstallVoicePack, verifyVoicePack, voicePackState,
  type VoicePackItem, type VoicePackMissing, type VoicePackState,
} from "./voice-packs";

function useVoicePacks() {
  const [status, setStatus] = useState(voicePackState);
  const [error, setError] = useState("");
  useEffect(() => {
    if (!IN_APP) return;
    const unsubscribe = subscribeVoicePacks(setStatus);
    void refreshVoicePacks().catch((cause) => setError(String(cause)));
    return unsubscribe;
  }, []);
  return { status, error, setError };
}

function VoiceOptions({ status }: { status: VoicePackState }) {
  const [model, setModel] = useState(status.options.briefing_model);
  const [pronunciations, setPronunciations] = useState(() => Object.entries(status.options.phonetics).map(([term, pronunciation]) =>
    term + " = " + pronunciation).join("\n"));
  const [notice, setNotice] = useState("");
  async function save() {
    setNotice("");
    const phonetics: Record<string, string> = {};
    for (const raw of pronunciations.split("\n")) {
      if (!raw.trim()) continue;
      const split = raw.indexOf("=");
      if (split < 1 || !raw.slice(split + 1).trim()) { setNotice("Use one term = pronunciation pair per line."); return; }
      phonetics[raw.slice(0, split).trim()] = raw.slice(split + 1).trim();
    }
    try { await setVoiceOptions(model.trim(), phonetics); setNotice("Briefing preferences saved."); }
    catch (cause) { setNotice(String(cause)); }
  }
  return (
    <details>
      <summary>Spoken briefings and pronunciation</summary>
      <p className="muted small">Replies arrive in chat in full. Voice chat groups nearby replies and requests short spoken summaries from an installed local Ollama model, with an offline text fallback.</p>
      <label>Ollama briefing model <input value={model} placeholder="Automatic · small Qwen or Llama" onChange={(e) => setModel(e.target.value)} /></label>
      <label>Phonetic dictionary
        <textarea rows={6} value={pronunciations} onChange={(e) => setPronunciations(e.target.value)} spellCheck={false} />
      </label>
      <button className="btn small" onClick={() => void save()}>Save briefing settings</button>
      {notice && <p role="status" className="small">{notice}</p>}
    </details>
  );
}

function CloudVoiceSettings({ item, onError }: { item: VoicePackItem; onError: (error: string) => void }) {
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const connected = item.state === "Installed" || item.state === "Active";
  async function save(value: string) {
    setBusy(true);
    onError("");
    try { await connectVoiceProvider(item.pack.engine, value); setKey(""); }
    catch (cause) { onError(String(cause)); }
    finally { setBusy(false); }
  }
  return (
    <div className="row">
      <input type="password" aria-label={item.pack.name + " API key"} autoComplete="off" value={key}
        placeholder="Provider API key" onChange={(e) => setKey(e.target.value)} />
      <button className="btn small" disabled={busy || !key.trim()} onClick={() => void save(key.trim())}>Save key</button>
      {connected && <button className="btn ghost small" disabled={busy} onClick={() => void save("")}>Disconnect</button>}
    </div>
  );
}

export function VoicePacksSettings({ agents, preview }: {
  agents: { id: string; name: string }[];
  preview: (agent: string, name: string) => void;
}) {
  const { status, error, setError } = useVoicePacks();
  const [busyId, setBusyId] = useState<string | null>(null);
  const [installingId, setInstallingId] = useState<string | null>(null);
  const [notice, setNotice] = useState("");
  useEffect(() => {
    if (!IN_APP) return;
    const timer = window.setInterval(() => { void refreshVoicePacks().catch(() => undefined); }, busyId ? 900 : 15_000);
    return () => window.clearInterval(timer);
  }, [busyId]);

  async function operate(id: string, operation: () => Promise<unknown>, success: string) {
    setBusyId(id);
    setError("");
    setNotice("");
    try { await operation(); setNotice(success); }
    catch (cause) { setError(String(cause)); }
    finally {
      setBusyId(null);
      void refreshVoicePacks().catch(() => undefined);
    }
  }

  async function storage() {
    try {
      const path = await openDialog({ directory: true, multiple: false, title: "Choose voice-pack storage" });
      if (typeof path === "string") await operate("storage", () => setVoiceStorage(path), "Voice storage changed.");
    } catch (cause) { setError(String(cause)); }
  }

  if (!IN_APP) return <p className="muted small">Optional voice engines and their cache are managed by the desktop app.</p>;
  if (!status) return <p className="muted small">{error || "Reading voice pack status…"}</p>;
  const profiles = status.packs.filter((item) => item.pack.voices.length);
  const peerVoices = status.peer_voices ?? [];
  return (
    <>
      <p className="muted small">Local ONNX voices run on the CPU. Installed local voices are available automatically. Cloud voices send AI-generated spoken text to the provider only when selected for a persona.</p>
      <div className="row">
        <span className="muted small" title={status.storage} style={{ overflowWrap: "anywhere" }}>{status.storage}</span>
        <button className="btn ghost small" disabled={!!busyId} onClick={() => void storage()}>Storage path</button>
        <button className="btn ghost small" disabled={!!busyId} onClick={() => void operate("storage", () => setVoiceStorage(null), "Default voice storage restored.")}>Default storage</button>
      </div>
      <p className="muted small">Install or remove packs individually. Changing storage selects a different cache; existing files stay in their current folder.</p>
      {status.packs.map((item) => {
        const { pack } = item;
        const downloading = item.state === "Downloading";
        const canVerify = item.state === "Installed" || item.state === "Active" || item.state === "Update Available";
        return (
          <div className="voice-pack-card" key={pack.id}>
            <div className="row">
              <strong>{pack.name}</strong>
              <span className="voice-pack-state small" data-state={item.state} role="status">{item.state}</span>
            </div>
            <p className="muted small">{pack.hardware_target} · {pack.approx_size_mb ? "~" + pack.approx_size_mb + " MB" : "No local download"} · {pack.license}</p>
            {pack.planned ? <p className="muted small">Expressive engine adapter reserved for an optional GPU runtime.</p> :
              pack.category === "cloud" ? <CloudVoiceSettings item={item} onError={setError} /> :
              <div className="row">
                {downloading || installingId === pack.id ? <>
                  {item.total_bytes > 0 && <progress aria-label={pack.name + " download"} max={item.total_bytes} value={item.downloaded_bytes} />}
                  <button className="btn ghost small" onClick={() => void cancelVoicePack(pack.id)}>Cancel download</button>
                </> : <>
                  <button className="btn small" disabled={!!busyId}
                    onClick={() => {
                      setInstallingId(pack.id);
                      void operate(pack.id, () => installVoicePack(pack.id), pack.name + " installed.").finally(() => setInstallingId(null));
                    }}>
                    {canVerify ? "Repair / update" : "Download / install"}
                  </button>
                  <button className="btn ghost small" disabled={!!busyId || !canVerify}
                    onClick={() => void operate(pack.id, () => verifyVoicePack(pack.id), pack.name + " verified.")}>{pack.sha256 ? "Verify checksum" : "Verify runtime"}</button>
                  <button className="btn ghost small" disabled={!!busyId || !item.present}
                    onClick={() => void operate(pack.id, () => uninstallVoicePack(pack.id), pack.name + " removed.")}>Uninstall / purge</button>
                </>}
              </div>}
          </div>
        );
      })}
      <div className="section-label">Paired computer voices</div>
      <label className="row">
        <input type="checkbox" checked={!!status.share_local_voices} disabled={!!busyId}
          onChange={(e) => void operate("voice-sharing", () => setVoiceSharing(e.target.checked), "Voice sharing saved.")} />
        Share installed local voices over PeerLink
      </label>
      <p className="muted small">Paired computers can synthesize speech with the installed local engines when sharing is enabled. Select a paired voice below to send spoken text to that computer. Playback falls back to available local speech if the host disconnects.</p>
      <div className="section-label">Agent personas</div>
      {agents.map((agent) => {
        const persona = status.personas[agent.id];
        return (
          <div className="row" key={agent.id}>
            <label style={{ minWidth: "6em" }}>{agent.name}</label>
            <select aria-label={agent.name + " engine voice"} value={persona?.voice_id ?? ""} disabled={!!busyId}
              onChange={(e) => void operate(agent.id, () => setVoicePersona(agent.id, e.target.value, persona?.stereo_pan ?? null), "Voice saved.")}>
              <option value="">Automatic local voice</option>
              {persona?.voice_id.startsWith("peer:") && !peerVoices.some((voice) => voice.id === persona.voice_id) &&
                <option value={persona.voice_id}>Paired voice · unavailable</option>}
              {peerVoices.length > 0 && <optgroup label="Paired computer voices">
                {peerVoices.map((voice) => <option key={voice.id} value={voice.id}>{voice.name} · {voice.computer}</option>)}
              </optgroup>}
              {profiles.map((item) => (
                <optgroup key={item.pack.id} label={item.pack.name}>
                  {item.pack.voices.map((voice) => <option key={voice.id} value={voice.id}>{voice.name}{item.ready ? "" : " · optional"}</option>)}
                </optgroup>
              ))}
            </select>
            <select aria-label={agent.name + " stereo position"} value={persona?.stereo_pan ?? ""} disabled={!!busyId}
              onChange={(e) => void operate(agent.id, () => setVoicePersona(agent.id, persona?.voice_id ?? "", e.target.value === "" ? null : Number(e.target.value)), "Stereo position saved.")}>
              <option value="">Auto ({automaticPan(agent.id).toFixed(2)})</option>
              <option value={-0.75}>Far left</option><option value={-0.35}>Left</option><option value={0}>Center</option>
              <option value={0.35}>Right</option><option value={0.75}>Far right</option>
            </select>
            <button className="btn ghost small" disabled={!!busyId} onClick={() => preview(agent.id, agent.name)}>Preview</button>
          </div>
        );
      })}
      <VoiceOptions status={status} />
      {error && <p role="alert" className="small">{error}</p>}
      {notice && <p role="status" className="small">{notice}</p>}
    </>
  );
}

/** A voice request can propose a download, but only the user's button installs the pack. */
export function VoicePackPrompt({ onSettings }: { onSettings: () => void }) {
  const [prompt, setPrompt] = useState<VoicePackMissing | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [error, setError] = useState("");
  useEffect(() => {
    function receive(event: Event) {
      const detail = (event as CustomEvent<VoicePackMissing>).detail;
      setPrompt((previous) => previous ?? detail);
    }
    window.addEventListener("voice_pack_missing", receive);
    return () => window.removeEventListener("voice_pack_missing", receive);
  }, []);
  useEffect(() => {
    if (!busyId) return;
    const timer = window.setInterval(() => { void refreshVoicePacks().catch(() => undefined); }, 900);
    return () => window.clearInterval(timer);
  }, [busyId]);
  if (!prompt) return null;
  const requested = prompt;
  async function install() {
    setError("");
    try {
      for (const id of requested.pack_ids) {
        setBusyId(id);
        await installVoicePack(id);
      }
      setPrompt(null);
    } catch (cause) { setError(String(cause)); }
    finally { setBusyId(null); }
  }
  async function decline(never: boolean) {
    setError("");
    try {
      for (const id of requested.pack_ids) await declineVoicePack(id, never);
      setPrompt(null);
    } catch (cause) { setError(String(cause)); }
  }
  return (
    <div className="voice-pack-prompt voice-bar" role="status">
      <span>{requested.name}: {requested.cloud ? "My selected voice service needs its API key." :
        "I'm set up for " + requested.pack_name + ". Install the optional pack to hear my natural voice?"}</span>
      {requested.cloud
        ? <button className="btn small" onClick={() => { setPrompt(null); onSettings(); }}>Connect in Settings</button>
        : busyId
          ? <><span>Installing optional voice pack…</span><button className="btn ghost small" onClick={() => void cancelVoicePack(busyId)}>Cancel</button></>
          : <button className="btn small" onClick={() => void install()}>Install</button>}
      <button className="btn ghost small" disabled={!!busyId} onClick={() => void decline(false)}>Later</button>
      <button className="btn ghost small" disabled={!!busyId} onClick={() => void decline(true)}>Don't ask again</button>
      {error && <span role="alert">{error}</span>}
    </div>
  );
}
