import { useMemo, useState } from "react";
import { dateAndTime } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { Badge, CapabilitySwitch, Dialog, EmptyState, Section, type Tone } from "../kit";
import { nameIn } from "../measuring/names";
import { KeepFocus } from "../measuring/KeepFocus";
import type { PanelProps } from "../registry";
import { forget, mentorView, saveRules, settle, type Case, type Rules, type Stage } from "./api";

const STAGES: Record<Stage, [string, Tone]> = {
  ready: ["About to ask you", "busy"], asked: ["Waits for your answer in the chat", "warn"], refused: ["You said no", "off"], sent: ["The mentor is answering", "busy"],
  answered: ["Read the answer", "warn"], failed: ["No answer came", "bad"], closed: ["Done", "good"],
};
const MOST = 400;

export function MentorPanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("mentor_reports");
  const { data, error, refresh } = useEngine(() => mentorView({}), "mentor/changed");
  const [problem, setProblem] = useState("");
  const nameOf = useMemo(() => nameIn(ctx), [ctx]);
  const attempt = async (what: () => Promise<unknown>) => { setProblem(""); try { await what(); await refresh(); } catch (reason) { setProblem(sentence(reason)); } };
  const set = (rules: Partial<Rules>) => void attempt(() => saveRules({ rules: { ...data!.rules, ...rules } }));
  return (
    <Dialog title="Help from a mentor" note="Nothing is sent before you have read every word of it and said yes, each time." onClose={onClose}
      footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <KeepFocus />
      <CapabilitySwitch id="mentor_reports" />
      {(error || problem) && <p className="kit-error" role="alert">{problem || error}</p>}
      {data && (
        <>
          <Section title="When and who" note={on && !data.rules.mentor ? "Choose a mentor. Without one you are never asked." : undefined}>
            <div className="measure-fields">
              <label className="measure-field"><span>Mentor</span><select value={data.rules.mentor ?? ""} onChange={(event) => set({ mentor: event.target.value || null })}><option value="">Nobody</option>{ctx.members.map((agent) => <option key={agent.id} value={agent.id}>{agent.name}</option>)}</select></label>
              <label className="measure-field"><span>Ask me after</span><select value={data.rules.after} onChange={(event) => set({ after: Number(event.target.value) })}>{[2, 3, 4, 5].map((times) => <option key={times} value={times}>{times} failures of the same check</option>)}</select></label>
            </div>
          </Section>
          <Section title="Reports">
            {data.cases.length ? <ul className="measure-list">{data.cases.map((one) => <Report key={one.id} one={one} nameOf={nameOf} attempt={attempt} />)}</ul>
              : <EmptyState title="No report yet.">When a model on this computer fails the same check {data.rules.after} times in a row, a card in its chat shows you the report.</EmptyState>}
          </Section>
          <Section title="Lessons" note="Shown to a model on this computer when its task has the same words in it.">
            {data.lessons.length ? (
              <ul className="measure-list">{data.lessons.map((lesson) => (
                <li key={lesson.id}><div className="measure-line"><strong>{lesson.check}</strong><time dateTime={new Date(lesson.ts).toISOString()}>{dateAndTime(lesson.ts)}</time></div><p>{lesson.text}</p>
                  <div className="kit-row"><button type="button" className="btn small-btn" onClick={() => void attempt(() => forget({ lesson: lesson.id }))}>Delete</button></div></li>
              ))}</ul>
            ) : <EmptyState title="No lessons yet.">Keep an answer that helped, and it is there the next time.</EmptyState>}
          </Section>
        </>
      )}
    </Dialog>
  );
}

function Report({ one, nameOf, attempt }: { one: Case; nameOf: (id: string) => string; attempt: (what: () => Promise<unknown>) => Promise<void> }) {
  // The answer can arrive after the report mounts. An empty edit still belongs to the reviewer.
  const [draft, setDraft] = useState<string>();
  const lesson = draft ?? one.answer.slice(0, MOST);
  const waits = one.stage === "answered";
  return (
    <li>
      <div className="measure-line"><strong>{nameOf(one.agent)} asks {nameOf(one.mentor)}</strong><Badge tone={STAGES[one.stage][1]} mark>{STAGES[one.stage][0]}</Badge><time dateTime={new Date(one.ts).toISOString()}>{dateAndTime(one.ts)}</time></div>
      <details open={waits}><summary>The report</summary><pre className="measure-text" data-code>{one.report}</pre></details>
      {one.answer && <details open={waits}><summary>The answer</summary><pre className="measure-text">{one.answer}</pre></details>}
      {waits && (
        <>
          <label className="measure-field"><span>What to remember, in at most {MOST} characters</span><textarea maxLength={MOST} value={lesson} onChange={(event) => setDraft(event.target.value)} /></label>
          <div className="kit-row">
            <button type="button" className="btn" onClick={() => void attempt(() => settle({ id: one.id, action: "pass", text: null }))}>Give the answer to {nameOf(one.agent)}</button>
            <button type="button" className="btn" disabled={!lesson.trim()} onClick={() => void attempt(() => settle({ id: one.id, action: "keep", text: lesson }))}>Keep as a lesson</button>
            <button type="button" className="btn ghost" onClick={() => void attempt(() => settle({ id: one.id, action: "close", text: null }))}>Close without a lesson</button>
          </div>
        </>
      )}
    </li>
  );
}
