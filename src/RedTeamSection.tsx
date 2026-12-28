import { useId, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, IN_APP, type AgentInfo, type ScoutCandidate } from "./api";
import { redTeamCard, redTeamCards, type ArchiveCard, type RedTeamCard } from "./council-groups.mjs";
import { hiveCapacity } from "./hive-fit.mjs";
import { LocalPowerButton } from "./localpower";
import { ArchiveActions, type Recovery } from "./ModelStorage";

const modelCards = redTeamCards.filter((card) => card.kind !== "harness");
const harnessCards = redTeamCards.filter((card) => card.kind === "harness");

function AvailableAiPreview({ agents }: { agents: AgentInfo[] }) {
  const [selection, setSelection] = useState("");
  const selected = agents.find((agent) => agent.id === selection);
  return <div className="red-team-preview">
    <label>Available AIs
      <select value={selected?.id ?? ""} disabled={!agents.length} onChange={(event) => setSelection(event.target.value)}>
        <option value="">{agents.length ? "Choose an AI to preview" : "No AIs available"}</option>
        {agents.map((agent) => <option key={agent.id} value={agent.id}>{agent.name}</option>)}
      </select>
    </label>
    {selected && <small role="status">{selected.local_model ? "Local" : "Cloud"} · {selected.model || selected.ollama_tag || selected.version || selected.company}</small>}
    <small className="muted">Preview only. No harness is connected.</small>
  </div>;
}

/** Catalogue entries never join the Council or start a server just by being displayed. */
export function RedTeamSection({ agents, available, archives, recover, move, conversation, onChanged, onError, memoryMb }: {
  agents: AgentInfo[];
  available: AgentInfo[];
  archives: ArchiveCard[];
  recover: Recovery;
  move: (model: string, after: () => void) => Promise<void>;
  conversation: string | null;
  onChanged: () => Promise<void>;
  onError: (error: string) => void;
  memoryMb?: number;
}) {
  const [open, setOpen] = useState(false);
  const [models, setModels] = useState<ScoutCandidate[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [splitMb, setSplitMb] = useState(0);
  const listId = useId();
  const active = modelCards.filter((card) => agents.some((agent) => agent.red_team === card.id && agent.local_power === "on"));
  const memory = (memoryMb ?? 0) / 1024;
  async function scan() {
    if (busy) return;
    setBusy(true);
    try {
      const next = await api.scoutLocalModels();
      const found = next.candidates.filter((item) => redTeamCard(item.model)?.source);
      setSplitMb(found.some((item) => item.fit === "too_big") ? await hiveCapacity(api, next.machine) : 0);
      setModels(found);
    } catch (e) {
      setModels(null);
      onError(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function add(card: RedTeamCard, item: ScoutCandidate) {
    if (busy || !card.source || redTeamCard(item.model)?.id !== card.id) return;
    setBusy(true);
    try {
      const id = item.agent ?? await api.addCustomAi(card.shortName ?? card.name, "http://127.0.0.1:11434/v1", item.model, true, "");
      await api.setMember(id, true);
      await onChanged();
    } catch (e) {
      onError(String(e));
    } finally {
      setBusy(false);
    }
  }
  return <section className="red-team" aria-label="Red Team AI">
    <button type="button" className="council-divider red-team-toggle" aria-expanded={open} aria-controls={listId}
      onClick={() => setOpen(!open)}>
      <span className="council-divider-label">Red Team AI</span>
      <span className="council-divider-status">{active.length}/{modelCards.length} on</span>
      <span aria-hidden="true" className="red-team-chevron">{open ? "▴" : "▾"}</span>
    </button>
    <div id={listId} hidden={!open}>
      <div className="red-team-list">
        <ol aria-label="Harnesses">
          {harnessCards.map((card) => (
            <li className="model-storage-card red-team-harness" key={card.id}>
              <strong className="red-team-name">
                <span className="red-team-rank">{card.priority}.</span>
                <span className="agent-favorite-star" aria-label="Starred priority" role="img" title="Starred priority">★</span>
                {card.name}
              </strong>
              <small className="muted">Harness · Off</small>
              <small>Needs another AI to run.</small>
            </li>
          ))}
        </ol>
        <AvailableAiPreview agents={available} />
        <ul aria-label="Red Team AI models">
          {modelCards.map((card) => {
            const member = agents.find((agent) => agent.red_team === card.id);
            const archive = archives.find((item) => item.red_team === card.id);
            const installed = models?.find((item) => redTeamCard(item.model)?.id === card.id);
            const tooLarge = memory > 0 && card.sizeGiB && card.sizeGiB > memory;
            const canRun = installed?.fit === "comfortable" || installed?.fit === "tight";
            const split = installed?.fit === "too_big" && installed.size_mb > 0 && installed.size_mb <= splitMb;
            const tag = member?.ollama_tag ?? installed?.model;
            return <li className="model-storage-card" key={card.id}>
              <strong className="red-team-name">{card.name}</strong>
              <small className="muted">
                {archive ? `Off · Archived on ${archive.folder}` : member?.local_power === "on" ? "On" :
                  member?.local_power === "starting" ? "Starting…" : installed ?
                    `Off · ${(installed.size_mb / 1024).toFixed(1)} GiB · ${canRun ? "Fits locally" : split ? "Possible hive split" : "Cannot run locally"}` :
                  member ? "Off" : card.source ?
                    `Off · ${card.sizeGiB} GiB${tooLarge ? " · Exceeds RAM" : models ? " · Not in Ollama" : " · Source weights"}` : "Off · Reference only"}
              </small>
              {archive && card.source && <ArchiveActions item={archive} recover={recover} />}
              {!archive && card.source && member?.local_power && (
                <LocalPowerButton agent={member} conversation={conversation} onChanged={onChanged} onError={onError} compact />
              )}
              {!archive && !member && installed && canRun && <button type="button" className="link"
                disabled={busy} onClick={() => void add(card, installed)}>Add to Council</button>}
              {!archive && card.source && tag && (!member || member.local_power === "off") &&
                <button type="button" className="link" disabled={busy}
                  onClick={() => void move(tag, () => setModels(null)).catch((e) => onError(String(e)))}>Move to drive…</button>}
              {card.source && (archive || (!member && !installed)) && <button type="button" className="link"
                title="Open the publisher’s model files on Hugging Face"
                aria-label={`Model files for ${card.name} on Hugging Face`}
                onClick={() => {
                  const url = `https://huggingface.co/${card.source}/tree/main`;
                  if (IN_APP) void openUrl(url).catch((e) => onError(String(e)));
                  else window.open(url, "_blank", "noopener,noreferrer");
                }}>{archive ? "Redownload ↗" : "Model files ↗"}</button>}
            </li>;
          })}
        </ul>
      </div>
      <button type="button" className="link red-team-scan" disabled={busy} onClick={() => void scan()}>
        {busy ? "Checking…" : models ? `Scan again · ${models.length} found` : "Check installed models"}
      </button>
    </div>
  </section>;
}
