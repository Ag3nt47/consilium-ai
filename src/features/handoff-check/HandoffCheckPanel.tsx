import { useMemo, useState } from "react";
import { dateAndTime, num } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Section, type Column } from "../kit";
import type { PanelProps } from "../registry";
import { askCheck, checkView, stopCheck, type Round } from "./api";

const points = (round: Round) => round.answers.flatMap((answer) => answer.points);
const share = (round: Round) => { const all = points(round); return all.length ? all.filter((point) => point.met).length / all.length : null; };
const wordsOf = (round: Round) => { const read = round.answers.filter((answer) => !answer.error); return read.length ? Math.round(read.reduce((sum, answer) => sum + answer.words, 0) / read.length) : null; };

export function HandoffCheckPanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("handoff_check"), conversation = ctx.conversation;
  const { data, error, refresh } = useEngine(() => checkView({ conversation }), "handoff-check/changed", [conversation]);
  const [who, setWho] = useState(""), [said, setSaid] = useState<{ text: string; bad: boolean } | null>(null), [picked, setPicked] = useState<string | null>(null);
  const nameOf = useMemo(() => (id: string) => ctx.agents.find((agent) => agent.id === id)?.name ?? id, [ctx.agents]);
  const columns = useMemo<Column<Round>[]>(() => [
    { id: "agent", label: "AI", sort: (round) => nameOf(round.agent), render: (round) => <button type="button" className="btn ghost" aria-pressed={round.id === picked} onClick={() => setPicked(round.id)}>{nameOf(round.agent)}</button> },
    { id: "met", label: "Points met", figure: true, sort: share, render: (round) => { const all = points(round); return all.length ? `${num(all.filter((point) => point.met).length)} of ${num(all.length)}` : "None yet"; } },
    { id: "words", label: "Words an answer", figure: true, sort: wordsOf, render: (round) => { const words = wordsOf(round); return words === null ? "Not known" : num(words); } },
    { id: "tokens", label: "Tokens", figure: true, sort: (round) => round.tokens || null, render: (round) => (round.tokens ? num(round.tokens) : "Not known") },
    { id: "at", label: "When", sort: (round) => round.at, render: (round) => <>{dateAndTime(round.at)} {round.running && <Badge tone="busy">At work</Badge>}</> },
  ], [nameOf, picked]);
  const ready = data?.ready ?? [], agent = ready.includes(who) ? who : ready[0], results = data?.results ?? [];
  const shown = results.find((round) => round.id === picked) ?? results[0], running = results.some((round) => round.running);
  const act = (work: Promise<unknown>, text: string) => work.then(() => { setSaid({ text, bad: false }); refresh(); }, (reason) => setSaid({ text: sentence(reason), bad: true }));
  return (
    <Dialog size="wide" title="Hand-off check" note="Four made-up situations, the same every time, asked with the rules every real turn has." onClose={onClose} footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <CapabilitySwitch id="handoff_check" />
      <Section title="Ask an AI" note="Each of the four questions counts as one answer on its plan or key. A card in the chat asks you before anything is sent.">
        <div className="kit-row handoff-ask">
          <select aria-label="AI to ask" value={agent ?? ""} disabled={!ready.length} onChange={(event) => setWho(event.target.value)}>{ready.length ? ready.map((id) => <option key={id} value={id}>{nameOf(id)}</option>) : <option value="">No AI is ready</option>}</select>
          <button type="button" className="btn primary" disabled={!on || !agent || !conversation || running} onClick={() => void act(askCheck({ conversation: conversation!, agent: agent! }), "The card is in the chat. Nothing is asked before you approve it.")}>Ask four questions</button>
          {running && <button type="button" className="btn" onClick={() => void act(stopCheck(), "It stops.")}>Stop</button>}
        </div>
        {said && <p className={said.bad ? "kit-error" : "kit-note"} role={said.bad ? "alert" : "status"}>{said.text}</p>}
      </Section>
      <Section title="Results">
        {error ? <p className="kit-error" role="alert">{error}</p> : <DataTable caption="Hand-off results" columns={columns} rows={results} rowKey={(round) => round.id} firstSort={{ column: "at", direction: "descending" }} empty="No AI was asked yet." />}
      </Section>
      {shown && <Section title={`What ${nameOf(shown.agent)} wrote`} note={shown.why ?? undefined}>
        {!shown.answers.length && <EmptyState title="No answer yet.">The first one shows here as soon as it is there.</EmptyState>}
        {shown.answers.map((answer) => (
          <div key={answer.case}>
            <h4>{answer.title}</h4>
            {answer.error ? <p className="kit-error">{answer.error}</p> : <>
              <ul className="handoff-points">{answer.points.map((point) => <li key={point.what}><Badge tone={point.met ? "good" : "bad"}>{point.met ? "Met" : "Missed"}</Badge>{point.what}</li>)}</ul>
              <pre className="handoff-said" tabIndex={0} aria-label={`Answer: ${answer.title}`}>{answer.said}</pre>
            </>}
          </div>
        ))}
      </Section>}
    </Dialog>
  );
}
