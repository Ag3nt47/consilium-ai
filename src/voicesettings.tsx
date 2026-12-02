// Settings for the voices that read each AI's replies aloud.
import { useEffect, useState } from "react";
import { azureSpeechAvailable, azureSpeechRegion, azureVoiceName, saveAzureSpeech } from "./azure-speech";
import { OS } from "./platform";
import { availableVoices, canSpeak, loadVoiceChoices, saveVoiceChoice, voiceFor } from "./voice";

export function VoiceSettings({ agents, preview }: {
  agents: { id: string; name: string }[];
  preview: (agent: string, name: string) => void;
}) {
  const [voices, setVoices] = useState<SpeechSynthesisVoice[]>(() => availableVoices());
  const [choices, setChoices] = useState<Record<string, string>>(loadVoiceChoices);
  const [region, setRegion] = useState<string | null>(null);
  useEffect(() => {
    if (!azureSpeechAvailable) return;
    let mounted = true;
    void azureSpeechRegion().then((value) => { if (mounted) setRegion(value); });
    return () => { mounted = false; };
  }, []);
  useEffect(() => {
    if (!canSpeak) return;
    const load = () => setVoices(availableVoices());
    load();
    window.speechSynthesis.addEventListener("voiceschanged", load);
    return () => window.speechSynthesis.removeEventListener("voiceschanged", load);
  }, []);
  if (!canSpeak) return <p className="muted small">Read-aloud isn't available on this system.</p>;
  return (
    <>
      <p className="muted small">
        Automatic picks a voice for each AI. {OS === "mac"
          ? "You can add installed voices in System Settings → Accessibility → Read & Speak."
          : OS === "windows" ? "You can add installed voices in Windows Settings → Time & language → Speech." : ""}
      </p>
      {azureSpeechAvailable && <AzureSpeechSettings region={region} onChange={setRegion} />}
      {agents.map((a) => (
        <div className="row" key={a.id}>
          <span style={{ minWidth: "6em" }}>{a.name}</span>
          <select
            title={`Voice used to read ${a.name}'s replies aloud`}
            value={choices[a.id] ?? ""}
            onChange={(e) => {
              saveVoiceChoice(a.id, e.target.value);
              setChoices(loadVoiceChoices());
            }}
          >
            <option value="">
              Automatic ({region ? `Azure Speech · ${azureVoiceName(a.id)}` : voiceFor(a.id)?.name ?? "system default"})
            </option>
            {voices.map((v) => (
              <option key={v.voiceURI} value={v.name}>
                {v.name}
                {v.localService ? "" : " (online)"}
              </option>
            ))}
          </select>
          <button title={`Hear a sample of ${a.name}'s voice`} className="btn ghost small" onClick={() => preview(a.id, a.name)}>
            Preview
          </button>
        </div>
      ))}
    </>
  );
}

function AzureSpeechSettings({ region, onChange }: {
  region: string | null;
  onChange: (value: string | null) => void;
}) {
  const [regionInput, setRegionInput] = useState("");
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  async function change(value: string | null) {
    setBusy(true);
    setError("");
    try {
      onChange(await saveAzureSpeech(value, key));
      setKey("");
    } catch (cause) {
      setError(typeof cause === "string" ? cause : "Couldn't save the Azure Speech settings.");
    } finally {
      setBusy(false);
    }
  }

  return (
    <details>
      <summary>Azure Speech {region ? `· Connected (${region})` : "· Optional"}</summary>
      <p className="muted small">
        With a Speech resource connected, Automatic sends the text it reads aloud to Microsoft. Consilium uses an
        installed voice if you're offline or Azure Speech is unavailable.
      </p>
      <div className="row">
        <label>
          Azure region{" "}
          <input placeholder={region ?? "eastus"} value={regionInput} onChange={(e) => setRegionInput(e.target.value)} />
        </label>
        <label>
          Speech resource key{" "}
          <input type="password" autoComplete="off" value={key} onChange={(e) => setKey(e.target.value)} />
        </label>
      </div>
      <div className="row">
        <button type="button" className="btn small" disabled={busy || !(regionInput.trim() || region) || !key.trim()}
          onClick={() => void change(regionInput.trim() || region)}>
          {busy ? "Checking…" : "Connect"}
        </button>
        {region && <button type="button" className="btn ghost small" disabled={busy} onClick={() => void change(null)}>
          Disconnect
        </button>}
      </div>
      {error && <p role="alert" className="small">{error}</p>}
    </details>
  );
}
