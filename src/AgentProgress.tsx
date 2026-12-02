import { senderName, type AgentActivity, type AgentInfo, type LinkPeer, type TurnState } from "./api";
import { getPeerProgressEntries, getProgressEntries } from "./agent-progress.mjs";

/** Observable provider plans, kept outside the conversation transcript. */
export function AgentProgress({ conversation, turn, activities, agents, peers }: {
  conversation: string | null;
  turn: TurnState | null;
  activities: Record<string, AgentActivity>;
  agents: AgentInfo[];
  peers: LinkPeer[];
}) {
  const entries = [
    ...getProgressEntries(conversation, turn, activities).map((entry) => ({ ...entry, node: "local" })),
    ...getPeerProgressEntries(conversation, peers),
  ].filter((entry) => entry.percent !== null);
  if (!entries.length) return null;
  return (
    <section className="agent-progress" aria-label="AI task progress">
      <div className="agent-progress-list" tabIndex={entries.length ? 0 : undefined} role="region" aria-label="Current AI tasks">
        {entries.map(({ id, node, task, percent }) => {
          const name = senderName(id, agents);
          return (
            <article className="agent-progress-item" key={`${node}:${id}`}>
              <strong className="agent-progress-name">{name}</strong>
              <span className="agent-progress-task">{task}</span>
              <span className="agent-progress-value">{percent}%</span>
            </article>
          );
        })}
      </div>
    </section>
  );
}
