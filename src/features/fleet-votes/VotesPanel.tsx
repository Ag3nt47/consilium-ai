import { useEffect, useState } from "react";
import { dateAndTime } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { Badge, CapabilitySwitch, Dialog, EmptyState, Meter, Section } from "../kit";
import type { PanelProps } from "../registry";
import { startVote, votesView, type Vote } from "./api";

function Result({ vote }: { vote: Vote }) {
  if (vote.outcome.state === "decided") return <Badge tone="good" mark>Decided: {vote.options[vote.outcome.choice]}</Badge>;
  return vote.outcome.state === "open" ? <Badge tone="busy" mark>Waiting for ballots</Badge> : <Badge tone="warn" mark>No decision</Badge>;
}

export function VotesPanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("fleet_votes");
  const { data, error, refresh } = useEngine(() => votesView(), "fleet-votes/changed");
  const [question, setQuestion] = useState("");
  const [answers, setAnswers] = useState("");
  const [left, setLeft] = useState<readonly string[]>([]);
  const [asking, setAsking] = useState(false);
  const [failed, setFailed] = useState("");
  // Nothing signals that a computer joined, so look again while the panel is open.
  useEffect(() => { const timer = window.setInterval(() => void refresh(), 5_000); return () => window.clearInterval(timer); }, [refresh]);
  const options = answers.split("\n").map((line) => line.trim()).filter(Boolean);
  const nodes = data?.computers.filter((one) => one.ready && !left.includes(one.node)).map((one) => one.node) ?? [];
  const ready = on && question.trim() !== "" && options.length >= 2 && options.length <= 6 && nodes.length > 0;
  async function ask() {
    setAsking(true); setFailed("");
    try {
      await startVote({ question, options, nodes, conversation: ctx.conversation ?? null });
      setQuestion(""); setAnswers("");
      await refresh();
    } catch (reason) { setFailed(sentence(reason)); } finally { setAsking(false); }
  }
  return (
    <Dialog title="Votes among linked computers" note="One AI on each computer gives one ballot. It gets your question and answers, and none of your files." onClose={onClose}
      footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <CapabilitySwitch id="fleet_votes" />
      <Section title="Ask">
        <form className="votes-form" onSubmit={(event) => { event.preventDefault(); if (ready) void ask(); }}>
          <label>Question<textarea rows={2} maxLength={2000} value={question} onChange={(event) => setQuestion(event.target.value)} /></label>
          <label>Answers to choose from, one on each line, two to six<textarea rows={3} value={answers} onChange={(event) => setAnswers(event.target.value)} /></label>
          <fieldset>
            <legend>Computers that vote</legend>
            <label><input type="checkbox" checked disabled /> {data?.here ?? "This computer"}{data ? data.voter ? ` (${data.voter})` : " (no AI can answer here now)" : ""}</label>
            {data?.computers.map((one) => <label key={one.node}><input type="checkbox" disabled={!one.ready} checked={one.ready && !left.includes(one.node)}
              onChange={() => setLeft((now) => (now.includes(one.node) ? now.filter((node) => node !== one.node) : [...now, one.node]))} /> {one.name}{one.ready ? "" : " (away, or votes are off there)"}</label>)}
          </fieldset>
          {data && !data.computers.some((one) => one.ready) && <p className="kit-note">No linked computer takes part right now. Turn this on there too.</p>}
          <div className="kit-row"><button type="submit" className="btn primary" disabled={!ready || asking}>{asking ? "Asking…" : nodes.length ? `Ask ${nodes.length + 1} computers` : "Ask"}</button></div>
          {failed && <p className="kit-error" role="alert">{failed}</p>}
        </form>
      </Section>
      <Section title="Votes">
        {error && <p className="kit-error" role="alert">{error}</p>}
        {data && !data.votes.length && <EmptyState title="No votes yet.">A decided vote is also told in the conversation it was asked from. Nothing is done with the outcome by itself.</EmptyState>}
        {data?.votes.map((vote) => (
          <article className="votes-one" key={vote.id}>
            <header><h4>{vote.question}</h4><Result vote={vote} /></header>
            <p className="kit-note">{dateAndTime(vote.asked_at)}. {vote.needed} of {vote.asked.length} have to agree.</p>
            {vote.options.map((option, index) => {
              const count = vote.ballots.filter((ballot) => ballot.choice === index).length;
              return <Meter key={index} label={option} value={count} max={vote.asked.length} text={`${count} of ${vote.asked.length}`} tone={vote.outcome.state === "decided" && vote.outcome.choice === index ? "good" : "info"} />;
            })}
            <ul>{vote.asked.map((voter) => {
              const ballot = vote.ballots.find((one) => one.node === voter.node);
              const name = ballot && (ctx.agents.find((agent) => agent.id === ballot.agent)?.name ?? ballot.agent);
              return <li key={voter.node}><strong>{voter.name}</strong>{ballot ? `${name ? `, ${name}` : ""}: ${ballot.choice === null ? "no ballot" : vote.options[ballot.choice]}. ${ballot.why}` : vote.outcome.state === "open" ? ": not yet" : ": no ballot came"}</li>;
            })}</ul>
          </article>
        ))}
      </Section>
    </Dialog>
  );
}
