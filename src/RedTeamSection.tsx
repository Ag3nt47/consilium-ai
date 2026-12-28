import type { AgentInfo } from "./api";
import type { ArchiveCard } from "./council-groups.mjs";
import { LocalPowerButton } from "./localpower";
import { ArchiveActions, type Recovery, type TransferFor } from "./ModelStorage";
import { TransferMark } from "./TransferMark";
import { CouncilSection } from "./CouncilSection";
import { references } from "./council-harnesses";

/** Only this computer's private configuration can supply display names. */
export function RedTeamSection({ agents, archives, recover, move, conversation, onChanged, onError, transferFor }: {
  agents: AgentInfo[];
  archives: ArchiveCard[];
  recover: Recovery;
  move: (model: string, after: () => void) => Promise<void>;
  conversation: string | null;
  onChanged: () => Promise<void>;
  onError: (error: string) => void;
  transferFor?: TransferFor;
}) {
  const stored = archives.filter((item) => item.red_team);
  const live = agents.filter((agent) => agent.local_model && agent.red_team && agent.local_power &&
    !stored.some((item) => item.model === agent.ollama_tag));
  return <CouncilSection kind="red-team" label="Red Team AI" count={live.length}>
    {!live.length && !stored.length && <p className="muted small">No private Red Team models configured on this computer.</p>}
    <div className="red-team-list">
      <ol aria-label="Harnesses">
        {references.map((card, index) => (
          <li className="model-storage-card red-team-harness" key={card.id}>
            <strong className="red-team-name">
              <span className="red-team-rank">{index + 1}.</span>
              <span className="agent-favorite-star" aria-label="Starred priority" role="img" title="Starred priority">★</span>
              {card.name}
            </strong>
            <small className="muted">Harness · Off</small>
            <small>Reference only. No runnable adapter is connected.</small>
          </li>
        ))}
      </ol>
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
