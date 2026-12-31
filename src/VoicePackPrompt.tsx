import { useEffect, useState } from "react";
import "./voice-packs.css";
import { cancelVoicePack, declineVoicePack, installVoicePack, refreshVoicePacks, type VoicePackMissing } from "./voice-packs";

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
