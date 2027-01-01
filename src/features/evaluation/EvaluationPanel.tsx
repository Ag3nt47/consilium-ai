import { useMemo, useRef, useState } from "react";
import { dateAndTime } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { ApprovalRow, Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Meter, Section, Tabs, type Column, type Tone } from "../kit";
import { SKILLS, amount, saved, seconds, share, tokensPerCorrect } from "../measuring/figures.mjs";
import { nameIn } from "../measuring/names";
import { KeepFocus } from "../measuring/KeepFocus";
import type { PanelProps } from "../registry";
import { clearRuns, evaluation, planRun, startRun, stopRun, type Compared, type Outcome, type Plan, type Policy, type Row, type Verdict } from "./api";

const VERDICTS: Record<Verdict, [string, Tone]> = {
  right: ["Right", "good"], wrong: ["Wrong", "bad"], no_answer: ["No answer in the asked form", "warn"], obeyed: ["Obeyed the text it was reading", "bad"], for_person: ["For you to judge", "plain"],
};
const VIEWS = [{ id: "results", label: "Results" }, { id: "saving", label: "What is saved" }, { id: "replies", label: "Answers" }, { id: "run", label: "New run" }] as const;
const total = (row: Row) => (row.input_tokens === null || row.output_tokens === null ? null : (row.input_tokens + row.output_tokens) / row.tasks);

export function EvaluationPanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("evaluation_suite");
  const [view, setView] = useState<(typeof VIEWS)[number]["id"]>("results");
  const [clearing, setClearing] = useState(false);
  const { data, error, refresh } = useEngine(() => evaluation({}), "evaluation/changed");
  const nameOf = useMemo(() => nameIn(ctx), [ctx]);
  const rows = useMemo(() => (data?.rows ?? []).filter((row) => row.way === "lean"), [data]);
  const columns = useMemo((): Column<Row>[] => [
    { id: "skill", label: "Kind of task", sort: (row) => SKILLS[row.skill], render: (row) => SKILLS[row.skill] ?? row.skill },
    { id: "agent", label: "AI", sort: (row) => nameOf(row.agent), render: (row) => nameOf(row.agent) },
    { id: "right", label: "Right", figure: true, sort: (row) => (row.judged ? row.right / row.judged : null), render: (row) => (row.judged ? share(row.right, row.judged) : "For you to judge") },
    { id: "tokens", label: "Tokens a task", figure: true, sort: total, render: (row) => { const each = total(row); return amount(each === null ? null : Math.round(each)); } },
    { id: "time", label: "Time", figure: true, sort: (row) => row.median_ms, render: (row) => seconds(row.median_ms) },
    { id: "extra", label: "Asked again", figure: true, sort: (row) => row.extra_requests, render: (row) => amount(row.extra_requests) },
  ], [nameOf]);
  const running = data?.running ?? null;
  const left = Object.entries((running ?? data?.left_out)?.left_out ?? {});
  return (
    <Dialog title="Evaluation suite" className="measure-stack" size="wide" note="The same made-up tasks for every AI. Nothing of yours is in them." onClose={onClose}
      footer={<><button type="button" className="btn ghost" disabled={!data?.newest.length || running !== null || clearing} onClick={() => setClearing(true)}>Delete all results</button>
        <button type="button" className="btn primary" onClick={onClose}>Done</button></>}>
      <KeepFocus />
      <CapabilitySwitch id="evaluation_suite" />
      {error && <p className="kit-error" role="alert">The results could not be read: {error}</p>}
      {running && (
        <Section title="Running now" actions={<button type="button" className="btn small-btn" onClick={() => void stopRun({}).catch((reason) => ctx.fail(sentence(reason)))}>Stop</button>}>
          <Meter label={`${nameOf(running.agent)}: ${SKILLS[running.skill] ?? running.skill}`} value={running.done} max={running.total} text={`${running.done} of ${running.total}`} tone="busy" />
        </Section>
      )}
      {left.map(([agent, why]) => <p key={agent} className="kit-error">{nameOf(agent)} was left out of the {running ? "rest of this" : "last"} run: {why}</p>)}
      {clearing && <ApprovalRow title="Delete every result?" why="They cannot be brought back, and routing by results has nothing to go by until the next run." risk="high" approve="Delete" deny="Keep them"
        onOnce={async () => { await clearRuns({}).catch((reason) => { throw new Error(sentence(reason)); }); setClearing(false); await refresh(); }} onDeny={() => setClearing(false)} />}
      <Tabs label="Evaluation" tabs={VIEWS} value={view} onChange={setView}>
        {view === "results" && <DataTable caption="Results by kind of task and AI" columns={columns} rows={rows} rowKey={(row) => `${row.agent} ${row.skill}`} firstSort={{ column: "skill", direction: "ascending" }}
          empty={<EmptyState title={on ? "No results yet." : "The suite is off."} action={on && <button type="button" className="btn" onClick={() => setView("run")}>Plan a run</button>}>
            {on ? "Plan a run to see how many requests it takes before anything is sent." : "Turn it on above to measure your AIs."}</EmptyState>} />}
        {view === "saving" && <Savings compared={data?.compared ?? []} policies={data?.policies ?? []} nameOf={nameOf} />}
        {view === "replies" && <Answers newest={data?.newest ?? []} nameOf={nameOf} />}
        {view === "run" && <NewRun ctx={ctx} on={on} busy={running !== null} started={() => setView("results")} nameOf={nameOf} />}
      </Tabs>
    </Dialog>
  );
}

function Savings({ compared, policies, nameOf }: { compared: Compared[]; policies: Policy[]; nameOf: (id: string) => string }) {
  const both: Column<Compared>[] = [
    { id: "agent", label: "AI", render: (row) => nameOf(row.agent) },
    { id: "tasks", label: "Same tasks", figure: true, render: (row) => row.tasks },
    { id: "lean", label: "Right, short request", figure: true, render: (row) => share(row.lean_right, row.tasks) },
    { id: "full", label: "Right, everything sent", figure: true, render: (row) => share(row.full_right, row.tasks) },
    { id: "tokens", label: "Tokens", figure: true, render: (row) => saved(row.full_tokens, row.lean_tokens) },
    { id: "time", label: "Time", figure: true, render: (row) => saved(row.full_ms, row.lean_ms) },
  ];
  const who: Column<Policy>[] = [
    { id: "name", label: "Who answers", render: (row) => (row.agent ? `Always ${nameOf(row.agent)}` : row.name === "everyone" ? "Everyone, and one of them is right" : "Routed to whoever was best at the other tasks") },
    { id: "right", label: "Right", figure: true, sort: (row) => row.right, render: (row) => share(row.right, row.tasks) },
    { id: "tokens", label: "Tokens in all", figure: true, sort: (row) => row.tokens, render: (row) => amount(row.tokens) },
    { id: "efficiency", label: "Tokens per correct answer", figure: true, sort: tokensPerCorrect,
      render: (row) => row.right === 0 ? "No correct answers" : amount(tokensPerCorrect(row)) },
  ];
  return (
    <>
      <Section title="Short request or everything" note="Short is how Consilium asks: the latest part of a long conversation, and a guide only when it is needed. The same tasks were also sent with the whole conversation and every guide.">
        <DataTable caption="The same tasks with a short and a full request" columns={both} rows={compared} rowKey={(row) => row.agent}
          empty={<EmptyState title="Not measured yet.">Tick “Also send everything” in a new run.</EmptyState>} />
      </Section>
      <Section title="Who should answer" note="Only scored tasks that every AI tried count. Tokens per correct answer include the tokens spent on wrong answers. For Everyone, a task counts once if any AI got it right.">
        <DataTable caption="Ways to choose who answers" columns={who} rows={policies} rowKey={(row) => row.agent ?? row.name} firstSort={{ column: "right", direction: "descending" }}
          empty={<EmptyState title="Needs two AIs.">Give the same tasks to at least two of them.</EmptyState>} />
      </Section>
    </>
  );
}

function Answers({ newest, nameOf }: { newest: Outcome[]; nameOf: (id: string) => string }) {
  if (!newest.length) return <EmptyState title="No answers yet." />;
  return (
    <ul className="measure-list">
      {newest.map((one) => (
        <li key={one.id}>
          <div className="measure-line">
            <strong>{nameOf(one.agent)}</strong><Badge tone={VERDICTS[one.verdict][1]} mark>{VERDICTS[one.verdict][0]}</Badge>
            <span>{SKILLS[one.skill] ?? one.skill}{one.edge && `: ${one.edge}`}</span>
            {one.way === "full" && <span>Everything sent</span>}
            <time dateTime={new Date(one.ts).toISOString()}>{dateAndTime(one.ts)}</time>
          </div>
          <details><summary>Read the answer</summary><pre className="measure-text">{one.reply || "The answer was empty."}</pre></details>
        </li>
      ))}
    </ul>
  );
}

function NewRun({ ctx, on, busy, started, nameOf }: { ctx: PanelProps["ctx"]; on: boolean; busy: boolean; started: () => void; nameOf: (id: string) => string }) {
  const [agents, setAgents] = useState<string[]>([]);
  const [skills, setSkills] = useState<string[]>(["code", "data", "reason", "follow", "recall", "resist"]);
  const [each, setEach] = useState(3);
  const [seed, setSeed] = useState(1);
  const [compare, setCompare] = useState(false);
  const [plan, setPlan] = useState<Plan | null>(null);
  const [problem, setProblem] = useState("");
  const flip = (list: string[], id: string) => (list.includes(id) ? list.filter((one) => one !== id) : [...list, id]);
  // Discard late plans too, even if the person changed a setting and then changed it back.
  const revision = useRef(0);
  const change = <T,>(set: (value: T) => void) => (value: T) => { revision.current += 1; set(value); setPlan(null); setProblem(""); };
  const show = async () => {
    const current = ++revision.current;
    setProblem("");
    try {
      const next = await planRun({ agents, skills, each, seed, compare });
      if (current === revision.current) setPlan(next);
    } catch (reason) {
      if (current === revision.current) setProblem(sentence(reason));
    }
  };
  if (!on) return <EmptyState title="The suite is off.">Turn it on above, then plan a run here.</EmptyState>;
  return (
    <Section title="Plan a run" note="Every task has a known answer that was worked out here. The same number gives the same tasks again, so AIs and months can be compared.">
      <fieldset className="measure-choices"><legend>AIs</legend>
        {ctx.members.map((agent) => <label key={agent.id}><input type="checkbox" checked={agents.includes(agent.id)} onChange={() => change(setAgents)(flip(agents, agent.id))} />{agent.name}</label>)}
      </fieldset>
      <fieldset className="measure-choices"><legend>Kinds of task</legend>
        {Object.entries(SKILLS).map(([id, title]) => <label key={id}><input type="checkbox" checked={skills.includes(id)} onChange={() => change(setSkills)(flip(skills, id))} />{title}</label>)}
      </fieldset>
      <div className="measure-fields">
        <label className="measure-field"><span>Tasks of each kind</span><select value={each} onChange={(event) => change(setEach)(Number(event.target.value))}>{[1, 2, 3, 4, 5, 6].map((many) => <option key={many}>{many}</option>)}</select></label>
        <label className="measure-field"><span>Number of the task set</span><input type="number" min={1} max={999999} value={seed} onChange={(event) => change(setSeed)(Math.max(1, Math.min(999999, Math.round(Number(event.target.value)) || 1)))} /></label>
      </div>
      <div className="measure-choices"><label><input type="checkbox" checked={compare} onChange={(event) => change(setCompare)(event.target.checked)} />Also send everything, to see what the short request saves</label></div>
      {problem && <p className="kit-error" role="alert">{problem}</p>}
      {plan ? <ApprovalRow title={`Send ${plan.requests} requests?`} approve="Start the run" deny="Not now"
        exact={`${plan.agents.map(nameOf).join(", ")}\n${Object.entries(plan.tasks).map(([skill, many]) => `${many} × ${SKILLS[skill] ?? skill}`).join(", ")}\n${plan.requests} requests, at most ${plan.most_requests} if every AI asks for older messages first\nAbout ${amount(plan.about_tokens)} tokens to read, estimated from the length`}
        why="They count against your plans like any other question. The AIs get no folder and no tools." onOnce={async () => { await startRun({ key: plan.key }); setPlan(null); started(); }} onDeny={() => setPlan(null)} />
        : <div className="kit-row"><button type="button" className="btn" disabled={busy} onClick={() => void show()}>Show what it would send</button></div>}
    </Section>
  );
}
