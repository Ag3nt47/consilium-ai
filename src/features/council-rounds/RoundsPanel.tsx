import { useMemo, useState } from "react";
import { dateAndTime } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { ApprovalRow, Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Section } from "../kit";
import { share } from "../measuring/figures.mjs";
import { nameIn } from "../measuring/names";
import { KeepFocus } from "../measuring/KeepFocus";
import type { PanelProps } from "../registry";
import { roundsView, setPreset, startIdeas, stopRound, type Preset, type Round } from "./api";

const WAYS: { id: Preset | null; title: string; note: string }[] = [
  { id: null, title: "As usual", note: "Your message goes to the AIs you picked." },
  { id: "offline_only", title: "Offline only", note: "Only models on this computer answer in this chat. A cloud AI is not asked here, not even when it is named. If no local model is ready, nothing is sent. A linked computer has its own setting for its copy of the chat." },
  { id: "draft_audit", title: "Local draft, cloud check", note: "A model on this computer writes the answer, and one cloud AI checks it once. One request leaves this computer for each message." },
  { id: "consensus", title: "Vote on the answer", note: "Everyone you ask answers, then votes for the answer that is right. Twice as many requests as usual. Beside cloud AIs, a model on this computer stands by as always and does not vote." },
];
const WHAT: Record<Round["what"], string> = { ideas: "Ideas", consensus: "Vote", audit: "Draft and check" };

export function RoundsPanel({ ctx, onClose }: PanelProps) {
  const ideas = useCapability("ideation_rounds"), presets = useCapability("swarm_presets");
  const { data, error, refresh } = useEngine(() => roundsView({ conversation: ctx.conversation }), "rounds/changed", [ctx.conversation]);
  const [topic, setTopic] = useState("");
  const [out, setOut] = useState<string[]>([]);
  const [asking, setAsking] = useState(false);
  const [problem, setProblem] = useState("");
  const nameOf = useMemo(() => nameIn(ctx), [ctx]);
  const conversation = ctx.conversation;
  const agents = ctx.members.map((agent) => agent.id).filter((id) => !out.includes(id));
  const attempt = async (what: () => Promise<unknown>) => { setProblem(""); try { await what(); await refresh(); } catch (reason) { setProblem(sentence(reason)); } };
  return (
    <Dialog title="Ideas and ways to share the work" size="wide" note="Consilium counts the votes. Every step is an ordinary turn that Stop ends." onClose={onClose}
      footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <KeepFocus />
      {(error || problem) && <p className="kit-error" role="alert">{problem || error}</p>}
      {!conversation && <EmptyState title="Open a conversation first.">Both work in one conversation.</EmptyState>}
      {conversation && data?.round && (
        <Section title="Under way" actions={<button type="button" className="btn small-btn" onClick={() => void attempt(() => stopRound({ conversation }))}>Give up this round</button>}>
          <p>{WHAT[data.round.what]}{data.round.topic && `: ${data.round.topic}`}. {data.round.phase === "first" ? (data.round.what === "audit" ? "The draft is being written." : "Everyone writes on their own.") : data.round.what === "audit" ? `${nameOf(data.round.auditor ?? "")} is checking the draft.` : "Everyone votes."}</p>
        </Section>
      )}
      <Section title="Rounds of ideas">
        <CapabilitySwitch id="ideation_rounds" />
        {ideas.on && conversation && (
          <>
            <label className="measure-field"><span>Ideas about</span><input value={topic} maxLength={600} placeholder="How could we make the street greener?" onChange={(event) => { setTopic(event.target.value); setAsking(false); }} /></label>
            <fieldset className="measure-choices"><legend>Who takes part</legend>
              {ctx.members.map((agent) => <label key={agent.id}><input type="checkbox" checked={!out.includes(agent.id)} onChange={() => { setAsking(false); setOut(out.includes(agent.id) ? out.filter((id) => id !== agent.id) : [...out, agent.id]); }} />{agent.name}</label>)}
            </fieldset>
            {asking ? <ApprovalRow title={`Ask for ${agents.length * 2} answers?`} exact={`Ideas about: ${topic.trim()}\n${agents.map(nameOf).join(", ")}\nTwo answers from each: the ideas, then the vote.`} approve="Start" deny="Not now"
              onOnce={async () => { await startIdeas({ conversation, topic, agents }); setAsking(false); setTopic(""); await refresh(); }} onDeny={() => setAsking(false)} />
              : <div className="kit-row"><button type="button" className="btn" disabled={!topic.trim() || agents.length < 2 || ctx.busy || Boolean(data?.round)} onClick={() => setAsking(true)}>Start a round</button></div>}
          </>
        )}
      </Section>
      <Section title="How this chat shares the work">
        <CapabilitySwitch id="swarm_presets" />
        {presets.on && conversation && data && (
          <fieldset className="measure-options" aria-label="How this chat shares the work">
            {WAYS.map((way) => <label key={way.id ?? "usual"}><input type="radio" name="council-preset" checked={data.preset === way.id} onChange={() => void attempt(() => setPreset({ conversation, preset: way.id }))} /><strong>{way.title}</strong><span className="kit-note">{way.note}</span></label>)}
          </fieldset>
        )}
        {data && data.audited > 0 && <p className="kit-note">Drafts that passed the check as they were: {share(data.passed, data.audited)}.</p>}
      </Section>
      {data && data.over.length > 0 && (
        <Section title="Finished in this conversation">
          <ul className="measure-list">
            {data.over.map((round) => (
              <li key={round.id}>
                <div className="measure-line"><Badge tone={round.agreed === null ? "plain" : round.agreed ? "good" : "warn"}>{WHAT[round.what]}</Badge><strong>{round.topic || round.ended}</strong><time dateTime={new Date(round.since).toISOString()}>{dateAndTime(round.since)}</time></div>
                {round.topic && <p>{round.ended}</p>}
                {round.what === "ideas" && round.items.length > 0 && <DataTable caption={`Ideas about ${round.topic}`} rows={round.items} rowKey={(item) => String(item.number)} columns={[
                  { id: "text", label: "Idea", render: (item) => item.text }, { id: "by", label: "By", render: (item) => nameOf(item.by) }, { id: "points", label: "Points", figure: true, render: (item) => item.points },
                ]} />}
              </li>
            ))}
          </ul>
        </Section>
      )}
    </Dialog>
  );
}
