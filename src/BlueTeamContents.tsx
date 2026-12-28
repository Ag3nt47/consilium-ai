import { useId, useRef, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, IN_APP, type AgentInfo, type ScoutCandidate } from "./api";
import { blueModels } from "./blue-models.mjs";
import { addBlueSpecialist, bluePilots, bluePrompt, blueReady, blueSetupTag, blueSpecialist, canAddBlue } from "./blue-team.mjs";
import { LocalPowerButton } from "./localpower";
import { TransferMark } from "./TransferMark";
import type { TransferFor } from "./ModelStorage";
import type { ArchiveCard } from "./council-groups.mjs";
import type { Recovery } from "./ModelStorage";
import "./blue-team.css";

const preference = "consilium.blue-team.pilot.v1";
const pilotKey = (agent: AgentInfo) => JSON.stringify([agent.id, agent.ollama_tag]);

function savedPilot() {
  try { return localStorage.getItem(preference) ?? ""; }
  catch { return ""; }
}

export function BlueTeamContents({ agents, conversation, onChanged, onError, onRun, archives = [], recover, busy, transferFor }: {
  transferFor?: TransferFor;
  agents: AgentInfo[];
  conversation: string | null;
  onChanged: () => Promise<void>;
  onError: (error: string) => void;
  onRun: (agent: string, prompt: string) => Promise<void>;
  archives?: ArchiveCard[];
  recover?: Recovery;
  busy: boolean;
}) {
  const group = useId();
  const [selected, setSelected] = useState(savedPilot);
  const [draft, setDraft] = useState({ conversation, text: "" });
  const [installed, setInstalled] = useState<ScoutCandidate[] | null>(null);
  const [pending, setPending] = useState<"scan" | "add" | "review" | null>(null);
  const inFlight = useRef(false);
  const pilots = bluePilots(agents, archives);
  const stored = archives.flatMap((item) => {
    const card = !item.red_team && blueSpecialist(item.model);
    return card ? [{ item, card }] : [];
  });
  const pilot = pilots.find((agent) => pilotKey(agent) === selected);
  const focus = draft.conversation === conversation ? draft.text : "";
  const ready = pilot && blueReady(pilot);
  const available = blueModels.filter((card) => !pilots.some((agent) => blueSpecialist(agent.ollama_tag)?.id === card.id));

  function choose(agent: AgentInfo) {
    const key = pilotKey(agent);
    setSelected(key);
    try { localStorage.setItem(preference, key); }
    catch { onError("This computer couldn’t save your Blue Team selection. It still works for this session."); }
  }

  async function perform(action: NonNullable<typeof pending>, work: () => Promise<void>) {
    if (inFlight.current || busy) return;
    inFlight.current = true;
    setPending(action);
    try { await work(); }
    catch (error) { onError(String(error)); }
    finally { inFlight.current = false; setPending(null); }
  }

  function scan() {
    void perform("scan", async () => {
      setInstalled(null);
      const report = await api.scoutLocalModels();
      setInstalled(report.candidates.filter((item) => blueSpecialist(item.model)));
    });
  }

  function add(item: ScoutCandidate) {
    void perform("add", async () => {
      await addBlueSpecialist(api, item);
      setInstalled(null);
      await onChanged();
    });
  }

  function review() {
    if (!conversation || !pilot || !blueReady(pilot)) return;
    void perform("review", async () => {
      await onRun(pilot.id, bluePrompt(focus));
      setDraft((current) => current.conversation === conversation ? { conversation, text: "" } : current);
    });
  }

  function source(repo: string) {
    const url = `https://huggingface.co/${repo}`;
    if (IN_APP) void openUrl(url).catch((error) => onError(String(error)));
    else window.open(url, "_blank", "noopener,noreferrer");
  }

  return <div className="blue-team-contents">
    {pilots.length ? <>
      <fieldset disabled={busy || !!pending} className="blue-team-pilots">
        <legend>Choose one local specialist</legend>
        {pilots.map((agent) => {
          const active = blueReady(agent);
          const state = agent.local_power === "off" ? "Off" : agent.local_power === "starting" ? "Starting…" :
            active ? "Ready" : "Unavailable";
          return <div key={agent.id} className="model-storage-card blue-team-pilot">
            <label>
              <input type="radio" name={group} checked={pilot === agent} onChange={() => choose(agent)} />
              <strong>{agent.name}{transferFor && <TransferMark state={transferFor(agent.ollama_tag ?? "")} />}</strong>
            </label>
            <small className="muted">{agent.ollama_tag}</small>
            <div className="blue-team-actions">
              <span className={active ? "blue-team-ready" : "muted"}>{state}</span>
              <LocalPowerButton agent={agent} conversation={conversation} onChanged={onChanged} onError={onError} compact />
            </div>
          </div>;
        })}
      </fieldset>
      <label className="blue-team-focus">Review focus (optional)
        <textarea rows={2} maxLength={1200} placeholder="An alert, log entry or setting in this chat"
          value={focus} disabled={!!pending || !conversation}
          onChange={(event) => setDraft({ conversation, text: event.target.value })} />
      </label>
      <button type="button" className="btn primary" disabled={!conversation || !ready || busy || !!pending} onClick={review}>
        {pending === "review" ? "Sending…" : "Run defensive review"}
      </button>
      <small className="muted" role="status">{!conversation ? "Open a chat to request a review." :
        busy ? "Wait for this turn to finish." : !pilot ? "Select a specialist to run a review." :
        !ready ? "The selected specialist must be on and ready." : "Reviews evidence shared in this chat and replies here."}</small>
    </> : <p>{stored.length ? "Restore a saved specialist or check this computer’s installed models." :
      "No Blue Team specialist is set up here. Check Ollama or install one of the tags below."}</p>}

    {stored.map(({ item, card }) => <div className="model-storage-card" key={item.model}>
      <strong>{card.name}{transferFor && <TransferMark state={transferFor(item.model)} />}</strong>
      <small className="muted">{item.model} · Archived on {item.folder}</small>
      <div className="blue-team-actions">
        {recover && <button type="button" className="link" disabled={busy || !!pending}
          aria-label={`Restore ${card.name} from ${item.folder}`} onClick={() => recover(item, "Restore")}>Restore</button>}
        <button type="button" className="link" aria-label={`View ${card.name} on Hugging Face`}
          onClick={() => source(card.source)}>Model source ↗</button>
      </div>
    </div>)}

    {available.length > 0 && <>
      <div className="blue-team-actions">
        <button type="button" className="link" disabled={busy || !!pending} onClick={scan}>
          {pending === "scan" ? "Checking Ollama…" : "Check installed models"}
        </button>
      </div>
      {installed?.length === 0 && <small role="status">No supported specialists found in local Ollama.</small>}
      <ul aria-label="Supported Blue Team specialists" className="blue-team-catalogue">
        {available.map((card) => {
          const matches = installed?.filter((item) => blueSpecialist(item.model)?.id === card.id) ?? [];
          if (stored.some((archive) => archive.card.id === card.id) && !matches.some((item) => canAddBlue(item, archives))) return null;
          return <li key={card.id} className="model-storage-card">
            <strong>{card.name}</strong>
            <small className="muted">{card.description}</small>
            <code className="blue-team-tag" title="Ollama model tag">{blueSetupTag(card)}</code>
            {matches.map((item) => canAddBlue(item, archives) ?
              <button key={item.model} type="button" className="link" disabled={busy || !!pending} onClick={() => add(item)}>
                Add {item.model}
              </button> :
              <small key={item.model}>{item.model} · {item.in_council ? "Already in Council" : item.why}</small>)}
            <button type="button" className="link" aria-label={`View ${card.name} on Hugging Face`}
              onClick={() => source(card.source)}>Model source ↗</button>
          </li>;
        })}
      </ul>
    </>}
  </div>;
}
