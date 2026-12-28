import { useRef, useState } from "react";
import { api, type AgentInfo } from "./api";
import { redTeamLocalModels, type ArchiveCard } from "./council-groups.mjs";
import { LocalPowerButton } from "./localpower";
import { ArchiveActions, type Recovery, type TransferFor } from "./ModelStorage";
import { TransferMark } from "./TransferMark";
import { CouncilSection } from "./CouncilSection";
import { references } from "./council-harnesses";
import { CatalogPilot, PilotPicker, type PilotMenu } from "./PilotPicker";

/** Red Team AI harnesses can connect to configured local models and Council pilots. */
export function RedTeamSection({ agents, archives, recover, move, pilots, openHarness, conversation, onChanged, onError, transferFor }: {
  agents: AgentInfo[];
  archives: ArchiveCard[];
  recover: Recovery;
  move: (model: string, after: () => void) => Promise<void>;
  pilots?: PilotMenu;
  openHarness?: (id: string) => void;
  conversation: string | null;
  onChanged: () => Promise<void>;
  onError: (error: string) => void;
  transferFor?: TransferFor;
}) {
  const [busy, setBusy] = useState(false);
  const [connectAllPilot, setConnectAllPilot] = useState("");
  const localHeading = useRef<HTMLHeadingElement>(null);
  const stored = archives.filter((item) => item.red_team);
  const live = agents.filter((agent) => agent.local_model && agent.red_team && agent.local_power &&
    !stored.some((item) => item.model === agent.ollama_tag));
  const locals = redTeamLocalModels(agents, archives);
  const readyLocals = locals.filter((agent) => agent.local_power === "on" || (!agent.local_power && agent.available)).length;

  async function enableMember(agentId: string) {
    if (busy) return;
    setBusy(true);
    try {
      await api.setMember(agentId, true);
      await onChanged();
    } catch (e) {
      onError(String(e));
    } finally {
      setBusy(false);
    }
  }

  return <CouncilSection kind="red-team" label="Red Team AI" count={live.length + readyLocals}>
    {!live.length && !stored.length && !locals.length &&
      <p className="muted small">No private Red Team models or local AIs configured on this computer.</p>}
    {locals.length > 0 && <div className="red-team-actions">
      <button type="button" className="link" onClick={() => localHeading.current?.scrollIntoView({ block: "start" })}>
        Local AIs ({locals.length})
      </button>
    </div>}
    {pilots && <div className="red-team-actions">
      <PilotPicker agents={pilots.agents} name="all Red Team harnesses" value={connectAllPilot} choose={setConnectAllPilot} />
      <button type="button" className="link" disabled={!connectAllPilot} onClick={() => {
        if (!connectAllPilot) return;
        if (pilots.assignMany) pilots.assignMany(references, connectAllPilot);
        else for (const card of references) pilots.assign(card, connectAllPilot);
      }}>Connect to all Red Team</button>
    </div>}
    <div className="red-team-list">
      <ol aria-label="Harnesses">
        {references.map((card, index) => {
          const saved = pilots?.saved.find((h) => h.id === card.id);
          const pilot = saved?.agent ? pilots?.agents.find((a) => a.id === saved.agent) : undefined;
          const pilotState = pilot?.local_power === "off" ? " · Off" : pilot?.local_power === "starting" ? " · Starting…" : "";
          return <li className="model-storage-card red-team-harness" key={card.id}>
            <strong className="red-team-name">
              <span className="red-team-rank">{index + 1}.</span>
              <span className="agent-favorite-star" aria-label="Starred priority" role="img" title="Starred priority">★</span>
              {card.name}
            </strong>
            <small className="muted">
              {pilot ? `Harness · ${pilot.name}${pilotState}` : saved?.agent ? `Harness · ${saved.agent} · Unavailable` : "Harness · No pilot assigned"}
            </small>
            {openHarness && <button type="button" className="link" onClick={() => openHarness(card.id)}>{pilot ? "Run" : "Manage"}</button>}
            {pilots && <CatalogPilot menu={pilots} harness={card} />}
          </li>;
        })}
      </ol>
      {locals.length > 0 && <>
        <h4 ref={localHeading} className="section-label">Local AIs</h4>
        <ul aria-label="Local AIs">
          {locals.map((agent) => <li key={agent.id} className="model-storage-card red-team-local">
            <strong className="red-team-name">{agent.name}
              <TransferMark state={agent.ollama_tag ? transferFor?.(agent.ollama_tag) : undefined} />
            </strong>
            <small className="muted">
              {agent.local_power === "on" ? "On" : agent.local_power === "starting" ? "Starting…"
                : agent.local_power === "off" ? "Off" : "Configured"}
            </small>
            {agent.local_power &&
              <LocalPowerButton agent={agent} conversation={conversation} onChanged={onChanged} onError={onError} compact />}
            {!agent.member && <button type="button" className="link" disabled={busy}
              onClick={() => void enableMember(agent.id)}>Add to Council</button>}
            {agent.ollama_tag && agent.local_power === "off" &&
              <button type="button" className="link" disabled={busy} onClick={() => void move(agent.ollama_tag!, onChanged)
                .catch((e) => onError(String(e)))}>Move to drive…</button>}
          </li>)}
        </ul>
      </>}
      {live.map((agent) => <div key={agent.id} className="model-storage-card">
        <strong className="red-team-name">{agent.name}
          <TransferMark state={agent.ollama_tag ? transferFor?.(agent.ollama_tag) : undefined} />
        </strong>
        <LocalPowerButton agent={agent} conversation={conversation} onChanged={onChanged} onError={onError} compact />
        {agent.ollama_tag && agent.local_power === "off" &&
          <button type="button" className="link" onClick={() => void move(agent.ollama_tag!, onChanged)
            .catch((e) => onError(String(e)))}>Move to drive…</button>}
      </div>)}
      {stored.map((item) => <div key={item.model} className="model-storage-card">
        <strong>{item.name}<TransferMark state={transferFor?.(item.model)} /></strong>
        <small className="muted">Archived on {item.folder}</small>
        <ArchiveActions item={item} recover={recover} />
      </div>)}
    </div>
  </CouncilSection>;
}
