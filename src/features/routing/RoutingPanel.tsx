import { useMemo, useState } from "react";
import { ScorecardButton } from "../../ScorecardButton";
import { dateAndTime } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Section, Tabs, type Column } from "../kit";
import { KINDS } from "../measuring/figures.mjs";
import { nameIn } from "../measuring/names";
import { KeepFocus } from "../measuring/KeepFocus";
import type { PanelProps } from "../registry";
import { clearDecisions, decisions, elections, tryMessage, type Candidate, type Election } from "./api";
import { VOTERS, WHAT, selectedForDecision, voteValue } from "./votes.mjs";

const VIEWS = [{ id: "kinds", label: "Who would answer" }, { id: "try", label: "Try a message" }, { id: "log", label: "Decisions" }] as const;

export function RoutingPanel({ ctx, onClose }: PanelProps) {
  const [view, setView] = useState<(typeof VIEWS)[number]["id"]>("kinds");
  const nameOf = useMemo(() => nameIn(ctx), [ctx]);
  const members = ctx.members.map((agent) => agent.id).join(" ");
  const targets = useMemo(() => members.split(" ").filter(Boolean), [members]);
  return (
    <Dialog title="Route each message by results" className="measure-stack" size="wide" note="What was measured votes, and the vote is counted here. No AI is asked who should answer." onClose={onClose}
      footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <KeepFocus />
      <CapabilitySwitch id="electoral_routing" />
      <p className="kit-note">It decides only about a message that would go to several AIs at once. A name with @, a discussion and anything Consilium starts by itself are left alone. Where not every AI has been judged at that kind of work, everyone answers as before.</p>
      <Tabs label="Routing" tabs={VIEWS} value={view} onChange={setView}>
        {view === "kinds" && <Kinds targets={targets} nameOf={nameOf} measure={() => ctx.open("evaluation")} />}
        {view === "try" && <Try targets={targets} nameOf={nameOf} />}
        {view === "log" && <Log nameOf={nameOf} ctx={ctx} />}
      </Tabs>
    </Dialog>
  );
}

function Kinds({ targets, nameOf, measure }: { targets: string[]; nameOf: (id: string) => string; measure: () => void }) {
  const { data, error } = useEngine(() => elections({ targets }), "ratings/changed", [targets]);
  if (error) return <p className="kit-error" role="alert">{error}</p>;
  if (!data) return null;
  const rows = Object.entries(data).map(([kind, election]) => ({ kind, election }));
  return (
    <>
      <DataTable caption="Who would answer each kind of request" rows={rows} rowKey={(row) => row.kind} columns={[
        { id: "kind", label: "Kind of request", render: (row) => KINDS[row.kind] ?? row.kind },
        { id: "who", label: "Goes to", render: (row) => (row.election.decided ? row.election.chosen.map(nameOf).join(" and ") : "Everyone") },
        { id: "why", label: "Why", render: (row) => row.election.why },
      ]} />
      {rows.some((row) => !row.election.decided) && <div className="kit-row"><button type="button" className="btn" onClick={measure}>Measure more</button></div>}
    </>
  );
}

function Result({ election, nameOf }: { election: Election; nameOf: (id: string) => string }) {
  const columns: Column<Candidate>[] = [
    { id: "agent", label: "AI", render: (row) => <>{nameOf(row.agent)} {election.decided && election.chosen.includes(row.agent) && <Badge tone="good" mark>Answers</Badge>}{row.below_floor && <Badge tone="warn" mark>Right too seldom</Badge>}</> },
    { id: "score", label: "Points of 100", figure: true, render: (row) => Math.round(row.score * 100) },
    ...(election.candidates[0]?.votes ?? []).map((vote, at): Column<Candidate> => ({ id: vote.voter, label: `${VOTERS[vote.voter]} × ${vote.weight}`, figure: true, render: (row) => voteValue(row.votes[at]) })),
  ];
  return (
    <>
      <p>{election.why}</p>
      {election.candidates.length > 0 && election.candidates[0].votes.length > 0 && <DataTable caption="The votes" columns={columns} rows={election.candidates} rowKey={(row) => row.agent} />}
      {election.abstained.length > 0 && <p className="kit-note">Abstained, because not every AI has a figure: {election.abstained.map((voter) => VOTERS[voter].toLowerCase()).join(", ")}.</p>}
    </>
  );
}

function Try({ targets, nameOf }: { targets: string[]; nameOf: (id: string) => string }) {
  const [text, setText] = useState("");
  const [found, setFound] = useState<Election | null>(null);
  const [problem, setProblem] = useState("");
  const look = async () => {
    setProblem("");
    try { setFound(await tryMessage({ text, targets })); } catch (reason) { setFound(null); setProblem(sentence(reason)); }
  };
  return (
    <Section title="Where would this go?" note="Nothing is sent.">
      <label className="measure-field"><span>Message</span><textarea value={text} onChange={(event) => { setText(event.target.value); setFound(null); }} /></label>
      <div className="kit-row"><button type="button" className="btn" disabled={!text.trim()} onClick={() => void look()}>Count the votes</button></div>
      {problem && <p className="kit-error" role="alert">{problem}</p>}
      {found && <><p>Read as <strong>{(KINDS[found.kind] ?? found.kind).toLowerCase()}</strong>, {found.weight}.</p><Result election={found} nameOf={nameOf} /></>}
    </Section>
  );
}

function Log({ nameOf, ctx }: { nameOf: (id: string) => string; ctx: PanelProps["ctx"] }) {
  const { data, error, refresh } = useEngine(() => decisions({ conversation: null }), "decisions/added");
  const [problem, setProblem] = useState("");
  if (error) return <p className="kit-error" role="alert">{error}</p>;
  if (!data) return null;
  if (!data.length) return <EmptyState title="No decisions yet.">What Consilium decides by itself is listed here with its reason: who a message went to, which AI sat out at a limit, which check sent work back.</EmptyState>;
  return (
    <Section title="What Consilium decided by itself" note="The newest 200. No question or answer is in this list."
      actions={<button type="button" className="btn small-btn" onClick={() => void clearDecisions({}).then(refresh, (reason) => setProblem(sentence(reason)))}>Delete the list</button>}>
      {problem && <p className="kit-error" role="alert">{problem}</p>}
      <ul className="measure-list">
        {data.map((one, at) => {
          const selected = selectedForDecision(one);
          return <li key={`${one.ts} ${data.length - at}`}>
            <div className="measure-line"><Badge>{WHAT[one.what] ?? one.what}</Badge><strong>{one.agents.map(nameOf).join(", ")}</strong><time dateTime={new Date(one.ts).toISOString()}>{dateAndTime(one.ts)}</time></div>
            {selected.length > 0 && <ScorecardButton conversation={one.conversation} members={ctx.members} agents={ctx.agents} selected={selected} />}
            {one.ballot ? <details><summary>{one.why}</summary><Result election={one.ballot} nameOf={nameOf} /></details> : <p>{one.why}</p>}
          </li>;
        })}
      </ul>
    </Section>
  );
}
