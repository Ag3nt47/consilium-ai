import { useId, useRef, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, IN_APP, type AgentInfo, type ScoutCandidate } from "./api";
import { redTeamCard, redTeamCatalogue, type ArchiveCard, type RedTeamCard } from "./council-groups.mjs";
import { hiveCapacity } from "./hive-fit.mjs";
import { LocalPowerButton } from "./localpower";
import { ArchiveActions, type Recovery } from "./ModelStorage";
import { references } from "./council-harnesses";
import { CatalogPilot, type PilotMenu } from "./PilotPicker";

function isOn(agent: AgentInfo) {
  return agent.local_power === "on" || (!agent.local_power && agent.available);
}

/** Red Team AI catalogue entries can connect to configured or Ollama local models and runnable harnesses. */
export function RedTeamSection({ agents, pilots, archives, recover, move, openHarness, conversation, onChanged, onError, memoryMb }: {
  agents: AgentInfo[];
  pilots: PilotMenu;
  archives: ArchiveCard[];
  recover: Recovery;
  move: (model: string, after: () => void) => Promise<void>;
  openHarness?: (id: string) => void;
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
  const localHeading = useRef<HTMLHeadingElement>(null);
  const { locals, models: modelCards } = redTeamCatalogue(agents, archives);
  const active = modelCards.filter(({ member, archive }) => !archive && member && isOn(member)).length
    + locals.filter(isOn).length;
  const memory = (memoryMb ?? 0) / 1024;
  async function scan() {
    if (busy) return;
    setBusy(true);
    try {
      const next = await api.scoutLocalModels();
      const found = next.candidates.filter((item) => redTeamCard(item.model));
      setSplitMb(found.some((item) => item.fit === "too_big") ? await hiveCapacity(api, next.machine) : 0);
      setModels(found);
    } catch (e) {
      setModels(null);
      onError(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function joinCouncil(resolveId: () => Promise<string>) {
    if (busy) return;
    setBusy(true);
    try {
      await api.setMember(await resolveId(), true);
      await onChanged();
    } catch (e) {
      onError(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function add(card: RedTeamCard, item: ScoutCandidate) {
    if (redTeamCard(item.model)?.id !== card.id) return;
    await joinCouncil(async () =>
      item.agent ?? api.addCustomAi(card.shortName ?? card.name, "http://127.0.0.1:11434/v1", item.model, true, ""));
  }

  async function enableMember(agentId: string) {
    await joinCouncil(async () => agentId);
  }
  return <section className="red-team" aria-label="Red Team AI">
    <button type="button" className="council-divider red-team-toggle" aria-expanded={open} aria-controls={listId}
      onClick={() => setOpen(!open)}>
      <span className="council-divider-label">Red Team AI</span>
      <span className="council-divider-status">{active}/{modelCards.length + locals.length} on</span>
      <span aria-hidden="true" className="red-team-chevron">{open ? "▴" : "▾"}</span>
    </button>
    <div id={listId} hidden={!open}>
      <div className="red-team-list">
        <ol aria-label="Harnesses">
          {references.map((card, index) => {
            const saved = pilots.saved.find((h) => h.id === card.id);
            const pilot = saved?.agent ? pilots.agents.find((a) => a.id === saved.agent) : undefined;
            const pilotState = pilot?.local_power === "off" ? " · Off" : pilot?.local_power === "starting" ? " · Starting…" : "";
            return <li className="model-storage-card red-team-harness" key={card.id}>
              <strong className="red-team-name">
                <span className="red-team-rank">{index + 1}.</span>
                <span className="agent-favorite-star" aria-label="Starred priority" role="img" title="Starred priority">★</span>
                {card.name}
              </strong>
              <small className="muted">
                {pilot ? `Harness · ${pilot.name}${pilotState}` : saved?.agent ? `Harness · ${saved.agent} unavailable` : "Harness · Ready"}
              </small>
              <CatalogPilot menu={pilots} harness={card} />
              {saved && openHarness && <button type="button" className="link" onClick={() => openHarness(card.id)}>Run…</button>}
            </li>;
          })}
        </ol>
        {pilots.error && <small role="alert">{pilots.error}</small>}
        {locals.length > 0 && <>
          <h3 className="section-label" ref={localHeading} tabIndex={-1}>Local AIs</h3>
          <ul aria-label="Local AIs">
            {locals.map((agent) => <li className="model-storage-card red-team-local" key={agent.id}>
              <strong className="red-team-name">{agent.name}</strong>
              <small className="muted">
                {agent.local_power === "starting" ? "Starting…" : agent.local_power === "off" ? "Off" :
                  agent.local_power === "on" ? "On" : agent.available ? "Available" : "Unavailable"}
              </small>
              {agent.member ? <LocalPowerButton agent={agent} conversation={conversation}
                onChanged={onChanged} onError={onError} compact /> :
                <button type="button" className="link" disabled={busy}
                  onClick={() => void enableMember(agent.id)}>Add to Council</button>}
            </li>)}
          </ul>
          <h3 className="section-label">Red Team models</h3>
        </>}
        <ul aria-label="Red Team AI models">
          {modelCards.map(({ card, member, configuredMatch, archive }) => {
            const installed = models?.find((item) => redTeamCard(item.model)?.id === card.id);
            const tooLarge = memory > 0 && card.sizeGiB && card.sizeGiB > memory;
            const canRun = installed?.fit === "comfortable" || installed?.fit === "tight";
            const split = installed?.fit === "too_big" && installed.size_mb > 0 && installed.size_mb <= splitMb;
            const tag = member?.ollama_tag ?? installed?.model;
            return <li className="model-storage-card" key={card.id}>
              <strong className="red-team-name">{card.name}</strong>
              <small className="muted">
                {archive ? `Off · Archived on ${archive.folder}` : member && isOn(member) ? "On" :
                  member?.local_power === "starting" ? "Starting…" : installed ?
                    `Off · ${(installed.size_mb / 1024).toFixed(1)} GiB · ${canRun ? "Fits locally" : split ? "Possible hive split" : "Cannot run locally"}` :
                  member ? "Off" : configuredMatch ? "Off · Configured locally" : card.source ?
                    `Off · ${card.sizeGiB} GiB${tooLarge ? " · Exceeds RAM" : models ? " · Not in Ollama" : " · Source weights"}` :
                  models ? "Off · Not in Ollama" : "Off"}
              </small>
              {archive && <ArchiveActions item={archive} recover={recover} />}
              {!archive && member?.local_power && (
                <LocalPowerButton agent={member} conversation={conversation} onChanged={onChanged} onError={onError} compact />
              )}
              {!archive && !member && configuredMatch && <button type="button" className="link"
                disabled={busy} onClick={() => void enableMember(configuredMatch.id)}>Add to Council</button>}
              {!archive && !member && !configuredMatch && installed && <button type="button" className="link"
                disabled={busy} onClick={() => void add(card, installed)}>Add to Council</button>}
              {!archive && tag && (!member || member.local_power === "off") &&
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
      <div className="red-team-actions">
        {locals.length > 0 && <button type="button" className="link" onClick={() => {
          localHeading.current?.focus({ preventScroll: true });
          localHeading.current?.scrollIntoView({ block: "start" });
        }}>Local AIs ({locals.length})</button>}
        <button type="button" className="link red-team-scan" disabled={busy} onClick={() => void scan()}>
          {busy ? "Checking…" : models ? `Scan again · ${models.length} found` : "Check installed models"}
        </button>
      </div>
    </div>
  </section>;
}
