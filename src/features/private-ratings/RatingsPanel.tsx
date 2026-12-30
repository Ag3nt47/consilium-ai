import { useEffect, useMemo, useState } from "react";
import { clock } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { ApprovalRow, CapabilitySwitch, DataTable, Dialog, EmptyState, Section, Tabs, type Column } from "../kit";
import { KINDS, share } from "../measuring/figures.mjs";
import { nameIn } from "../measuring/names";
import { KeepFocus } from "../measuring/KeepFocus";
import type { PanelProps } from "../registry";
import { Rating } from "./Rating";
import { clearRatings, judgePair, nextPair, ratings, type Blind, type Tally, type Unveiled } from "./api";

const VIEWS = [{ id: "answers", label: "Answers here" }, { id: "blind", label: "Compare without names" }, { id: "sum", label: "What it adds up to" }] as const;
interface SumRow { kind: string; agent: string; tally: Tally }

export function RatingsPanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("private_ratings");
  const [view, setView] = useState<(typeof VIEWS)[number]["id"]>("answers");
  const [clearing, setClearing] = useState(false);
  const { data, error, refresh } = useEngine(() => ratings({ conversation: ctx.conversation }), "ratings/changed", [ctx.conversation]);
  // An answer that arrives while this is open is one more to rate.
  useEffect(() => { if (!ctx.busy) void refresh(); }, [ctx.busy, refresh]);
  const nameOf = useMemo(() => nameIn(ctx), [ctx]);
  const rows = useMemo(() => Object.entries(data?.tallies ?? {}).flatMap(([kind, all]) => Object.entries(all).map(([agent, tally]): SumRow => ({ kind, agent, tally }))), [data]);
  const columns = useMemo((): Column<SumRow>[] => [
    { id: "kind", label: "Kind of request", sort: (row) => KINDS[row.kind], render: (row) => (row.kind === "general" ? "All together" : KINDS[row.kind]) },
    { id: "agent", label: "AI", sort: (row) => nameOf(row.agent), render: (row) => nameOf(row.agent) },
    { id: "good", label: "Good", figure: true, sort: (row) => row.tally.good / row.tally.of, render: (row) => share(row.tally.good, row.tally.of) },
  ], [nameOf]);
  return (
    <Dialog title="Private ratings" className="measure-stack" note="A yes or no, the AI and the kind of request. Never the words, and never sent anywhere." onClose={onClose}
      footer={<><button type="button" className="btn ghost" disabled={!rows.length || clearing} onClick={() => setClearing(true)}>Delete all ratings</button><button type="button" className="btn primary" onClick={onClose}>Done</button></>}>
      <KeepFocus />
      <CapabilitySwitch id="private_ratings" />
      {error && <p className="kit-error" role="alert">The ratings could not be read: {error}</p>}
      {clearing && <ApprovalRow title="Delete every rating?" why="They cannot be brought back." risk="high" approve="Delete" deny="Keep them"
        onOnce={async () => { await clearRatings({}).catch((reason) => { throw new Error(sentence(reason)); }); setClearing(false); await refresh(); }} onDeny={() => setClearing(false)} />}
      <Tabs label="Ratings" tabs={VIEWS} value={view} onChange={setView}>
        {view === "answers" && (!on ? <EmptyState title="Ratings are off.">Turn them on above.</EmptyState> : !ctx.conversation || !data?.answers.length ? <EmptyState title="No answers here yet.">Open a conversation in which an AI has answered.</EmptyState> : (
          <ul className="measure-list">
            {data.answers.map((answer) => (
              <li key={answer.event}>
                <div className="measure-line"><strong>{nameOf(answer.agent)}</strong><time dateTime={new Date(answer.ts).toISOString()}>{clock(answer.ts)}</time></div>
                <p>{answer.preview}</p>
                <Rating conversation={ctx.conversation!} answer={answer} changed={() => void refresh()} />
              </li>
            ))}
          </ul>
        ))}
        {view === "blind" && (on ? <BlindPair nameOf={nameOf} /> : <EmptyState title="Ratings are off.">Turn them on above.</EmptyState>)}
        {view === "sum" && <DataTable caption="Ratings by kind of request" columns={columns} rows={rows} rowKey={(row) => `${row.kind} ${row.agent}`} firstSort={{ column: "kind", direction: "ascending" }} empty={<EmptyState title="Nothing rated yet." />} />}
      </Tabs>
    </Dialog>
  );
}

function BlindPair({ nameOf }: { nameOf: (id: string) => string }) {
  const { data, error, loading, refresh } = useEngine<Blind | null>(() => nextPair({}));
  const [names, setNames] = useState<Unveiled | null>(null);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const choose = async (choice: "first" | "second" | "same") => {
    setBusy(true); setProblem("");
    try { setNames(await judgePair({ key: data!.key, choice })); } catch (reason) { setProblem(sentence(reason)); } finally { setBusy(false); }
  };
  if (error) return <p className="kit-error" role="alert">{error}</p>;
  if (!data) return loading ? null : <EmptyState title="No pair to compare.">Run the evaluation suite with two AIs, best with “Short writing”, and their answers to the same task appear here.</EmptyState>;
  return (
    <Section title="Which answer is better?" note={data.request}>
      <div className="measure-pair">
        {([["first", data.first], ["second", data.second]] as const).map(([side, text]) => (
          <div key={side} className="measure-field">
            <strong>{names ? nameOf(names[side]) : side === "first" ? "Left" : "Right"}</strong>
            <pre className="measure-text" tabIndex={0}>{text || "The answer was empty."}</pre>
          </div>
        ))}
      </div>
      {problem && <p className="kit-error" role="alert">{problem}</p>}
      {names ? <div className="kit-row"><button type="button" className="btn" onClick={() => { setNames(null); void refresh(); }}>Next pair</button></div> : (
        <div className="kit-row">
          <button type="button" className="btn" disabled={busy} onClick={() => void choose("first")}>Left is better</button>
          <button type="button" className="btn" disabled={busy} onClick={() => void choose("second")}>Right is better</button>
          <button type="button" className="btn ghost" disabled={busy} onClick={() => void choose("same")}>Neither</button>
        </div>
      )}
    </Section>
  );
}
