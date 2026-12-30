import { useEffect, useState } from "react";
import { dateAndTime, num } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Section, Switch, Tabs, type Column } from "../kit";
import type { FeatureContext, PanelProps } from "../registry";
import { Question } from "./Question";
import { beginReading, clearReviews, reviewNow, reviewView, saveOwnRules, setRule, stopReading, type Rule, type View } from "./api";
import { SEVERITIES, place, reading, size, verdict, what, type Review } from "./findings.mjs";

type Act = (work: () => Promise<unknown>) => Promise<void>;
const TABS = [{ id: "reviews", label: "Reviews" }, { id: "rules", label: "Rules" }, { id: "yours", label: "Your rules" }] as const;
const FROM = { built_in: "Consilium", yours: "You", project: "The project" };

function Readers({ review, view, ctx, act, busy }: { review: Review; view: View; ctx: FeatureContext; act: Act; busy: boolean }) {
  const said = reading(review, view.reading), running = view.reading.includes(review.id), found = review.reading;
  const name = (id: string) => ctx.agents.find((agent) => agent.id === id)?.name ?? id;
  return (
    <Section title="Red and blue readers" note={found ? `${name(found.red)} attacked this change and ${name(found.blue)} defended it.${found.cut ? " It was too long, so its end was not read." : ""}` : "One AI looks for what could go wrong, a second one checks each point. The text of the change is sent to both, with secrets masked and without files that usually hold them, and uses their plans."}
      actions={running ? <button type="button" className="btn ghost" onClick={() => void act(() => stopReading({ id: review.id }))}>Stop</button>
        : review.what !== "whole" && <button type="button" className="btn ghost" disabled={busy} onClick={() => void act(() => beginReading({ id: review.id }))}>{found ? "Read again" : "Ask two AIs"}</button>}>
      {said && <Badge tone={said.tone} mark>{said.text}</Badge>}
      {!!found?.points.length && <ul className="guard-items">{found.points.map((point, at) => (
        <li key={at} className="guard-item">
          <span className="kit-row"><Badge tone={point.risk === "high" ? "bad" : point.risk === "medium" ? "warn" : "info"}>{point.risk} risk</Badge>
            <Badge tone={point.verdict === "confirmed" ? "warn" : point.verdict === "refuted" ? "good" : "off"}>{point.verdict === "open" ? "not answered" : point.verdict}</Badge><code>{point.place}</code></span>
          <p>{point.text}</p>
          {point.answer && <p className="guard-dim">{point.verdict === "confirmed" ? "Remedy: " : "Answer: "}{point.answer}</p>}
        </li>
      ))}</ul>}
    </Section>
  );
}

function OneReview({ review, ...rest }: { review: Review; view: View; ctx: FeatureContext; act: Act; busy: boolean }) {
  return (
    <div className="guard-detail kit">
      <div><h4>{review.title || what(review)}</h4><p className="guard-dim">{review.name}, {what(review)}, {dateAndTime(review.ts)}. {size(review)}. {num(review.rules)} rules.</p></div>
      {review.problems.map((problem) => <p key={problem} className="kit-error" role="note">{problem}</p>)}
      {review.findings.length ? <ul className="guard-items">{review.findings.map((finding, at) => {
        const severity = SEVERITIES.find((one) => one.id === finding.severity)!;
        return (
          <li key={at} className="guard-item">
            <span className="kit-row"><Badge tone={severity.tone}>{severity.label}</Badge><strong>{finding.title}</strong>{finding.control && <Badge>{finding.control}</Badge>}</span>
            <code>{place(finding)}</code>
            {finding.excerpt && <code className="guard-dim">{finding.excerpt}</code>}
            {finding.why && <p className="guard-dim">{finding.why}</p>}
          </li>
        );
      })}</ul> : <EmptyState title={review.problems.length ? "Nothing was found in what could be read." : "The rules found nothing."}>They look for known patterns. No finding does not mean no fault.</EmptyState>}
      <Readers review={review} {...rest} />
    </div>
  );
}

function OwnRules({ text, act, busy, toast }: { text: string; act: Act; busy: boolean; toast: (text: string) => void }) {
  const [draft, setDraft] = useState(text);
  useEffect(() => setDraft(text), [text]);
  return (
    <Section title="Rules of your own" note="A rule names files and one question about a change: a new line that matches a pattern, a line that was taken out, a secret, a file that was touched, or many new lines without a test. A project can keep more in .consilium/rules.json; those can only add.">
      <div className="guard-form">
        <label>Your rules, as JSON<textarea rows={14} spellCheck={false} value={draft} onChange={(event) => setDraft(event.target.value)} /></label>
        <details><summary>An example</summary><pre className="guard-code">{`{ "id": "no-print", "title": "Use the log, not print", "severity": "warning",
  "control": "Handbook 4.2", "paths": ["src/**"], "except": ["src/tools/**"],
  "check": { "kind": "added", "pattern": "\\\\bprint\\\\(" } }`}</pre></details>
        <div className="kit-row"><button type="button" className="btn primary" disabled={busy || draft === text} onClick={() => void act(async () => { await saveOwnRules({ text: draft }); toast("Your rules are saved."); })}>Save</button>
          <button type="button" className="btn ghost" disabled={draft === text} onClick={() => setDraft(text)}>Undo</button></div>
      </div>
    </Section>
  );
}

export function ChangeReviewPanel({ ctx, onClose }: PanelProps) {
  const [tab, setTab] = useState<(typeof TABS)[number]["id"]>("reviews");
  const [chosen, setChosen] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState(""), [clearing, setClearing] = useState(false);
  const { data, error, refresh } = useEngine(() => reviewView({ conversation: ctx.conversation }), "change_review/*", [ctx.conversation]);
  const act: Act = async (work) => {
    setBusy(true); setProblem("");
    try { await work(); await refresh(); } catch (reason) { setProblem(sentence(reason)); } finally { setBusy(false); }
  };
  const now = (kind: "open" | "whole") => act(async () => { const made = await reviewNow({ conversation: ctx.conversation!, what: kind }); setChosen(made[0]?.id ?? null); });
  const reviews = data?.reviews ?? [], review = reviews.find((one) => one.id === chosen) ?? reviews[0];
  const columns: Column<Rule>[] = [
    { id: "on", label: "On", render: (rule) => (rule.origin === "project" ? "In the project" : <Switch on={rule.on} label={<span className="visually-hidden">{rule.title}</span>} busy={busy} onChange={(on) => void act(() => setRule({ id: rule.id, on }))} />) },
    { id: "title", label: "Rule", sort: (rule) => rule.title, render: (rule) => <><strong>{rule.title}</strong>{rule.why && <p className="guard-dim">{rule.why}</p>}</> },
    { id: "severity", label: "Severity", sort: (rule) => SEVERITIES.findIndex((one) => one.id === rule.severity), render: (rule) => { const one = SEVERITIES.find((of) => of.id === rule.severity)!; return <Badge tone={one.tone}>{one.label}</Badge>; } },
    { id: "control", label: "Requirement", sort: (rule) => rule.control, render: (rule) => rule.control || "None" },
    { id: "origin", label: "From", sort: (rule) => rule.origin, render: (rule) => FROM[rule.origin] },
  ];
  return (
    <Dialog title="Change review" note="Rules read your changes on this computer. They only find; nothing is changed or blocked." size="wide" onClose={onClose}
      footer={<><button type="button" className="btn ghost" disabled={busy || clearing || !reviews.length} onClick={() => setClearing(true)}>Clear the list</button>
        <button type="button" className="btn ghost" disabled={busy || !data?.projects.length} title={data?.why_none ?? undefined} onClick={() => void now("open")}>Review open work</button>
        <button type="button" className="btn primary" disabled={busy || !data?.projects.length} title={data?.why_none ?? undefined} onClick={() => void now("whole")}>Review whole project</button></>}>
      <CapabilitySwitch id="change_review" />
      <CapabilitySwitch id="review_readers" />
      {(problem || error) && <p className="kit-error" role="alert">{problem || `The reviews could not be read: ${error}`}</p>}
      {clearing && <Question title="Clear the list of reviews?" exact={`${reviews.length} ${reviews.length === 1 ? "review" : "reviews"}, of every project`} risk="high" why="What two AIs said about them goes too, and later evidence packs will not have them. Nothing old is reviewed again." approve="Clear" deny="Keep them"
        onOnce={async () => { await act(() => clearReviews()); setClearing(false); }} onDeny={() => setClearing(false)} />}
      {data?.problems.map((one) => <p key={one} className="kit-error">{one}</p>)}
      <Tabs label="Change review" tabs={TABS} value={tab} onChange={setTab}>
        {!data ? <p className="kit-note">Reading…</p>
          : tab === "rules" ? <DataTable caption="Rules for changes" columns={columns} rows={data.rules} rowKey={(rule) => rule.id} height="56vh" />
          : tab === "yours" ? <OwnRules text={data.own_rules} act={act} busy={busy} toast={ctx.toast} />
          : review ? <div className="guard-split">
            <ul className="guard-list" aria-label="Reviews, newest first">{reviews.map((one) => {
              const said = verdict(one);
              return <li key={one.id}><button type="button" aria-current={one.id === review.id} onClick={() => setChosen(one.id)}><strong>{one.title || what(one)}</strong><small>{one.name}, {what(one)}</small><Badge tone={said.tone} mark>{said.text}</Badge></button></li>;
            })}</ul>
            <OneReview key={review.id} review={review} view={data} ctx={ctx} act={act} busy={busy} />
          </div>
          : <EmptyState title="No change was reviewed yet.">{data.why_none ?? "The next commit is reviewed by itself while the switch is on. You can review the open work or the whole project now."}</EmptyState>}
      </Tabs>
    </Dialog>
  );
}
