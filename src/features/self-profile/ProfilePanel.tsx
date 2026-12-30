import { useMemo } from "react";
import { dateAndTime } from "../../fmt";
import { useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { CapabilitySwitch, DataTable, Dialog, EmptyState, Section, type Column } from "../kit";
import { amount, share } from "../measuring/figures.mjs";
import { nameIn } from "../measuring/names";
import { KeepFocus } from "../measuring/KeepFocus";
import type { PanelProps } from "../registry";
import { profiles, type Shown } from "./api";

export function ProfilePanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("self_profile");
  const { data, error } = useEngine(() => profiles({}), "self-profile/changed");
  const nameOf = useMemo(() => nameIn(ctx), [ctx]);
  const cost: Column<Shown>[] = [
    { id: "agent", label: "AI", sort: (row) => nameOf(row.agent), render: (row) => nameOf(row.agent) },
    { id: "answers", label: "Answers", figure: true, sort: (row) => row.record.answers, render: (row) => amount(row.record.answers) },
    { id: "read", label: "Read per answer", figure: true, sort: (row) => (row.record.counted ? row.record.read / row.record.counted : null), render: (row) => amount(row.record.counted ? Math.round(row.record.read / row.record.counted) : null) },
    { id: "written", label: "Written per answer", figure: true, sort: (row) => (row.record.counted ? row.record.written / row.record.counted : null), render: (row) => amount(row.record.counted ? Math.round(row.record.written / row.record.counted) : null) },
    { id: "cached", label: "From the cache", figure: true, sort: (row) => (row.record.read ? row.record.cached / row.record.read : null), render: (row) => (row.record.read ? `${Math.round((row.record.cached / row.record.read) * 100)}%` : "Not reported") },
    { id: "sent", label: "Instructions and history", figure: true, render: (row) => (row.sent ? `${amount(row.sent[0])} + ${amount(row.sent[1])}` : "Not kept") },
    { id: "rate", label: "Tokens a second", figure: true, sort: (row) => row.record.rate, render: (row) => (row.record.rate ? row.record.rate.toFixed(1) : "Not reported") },
  ];
  const work: Column<Shown>[] = [
    cost[0],
    { id: "errors", label: "Ended in an error", figure: true, sort: (row) => row.record.errors, render: (row) => amount(row.record.errors) },
    { id: "failed", label: "Commands failed", figure: true, sort: (row) => (row.record.commands ? row.record.failed_commands / row.record.commands : null), render: (row) => share(row.record.failed_commands, row.record.commands) },
    { id: "repeated", label: "Run again for nothing", figure: true, sort: (row) => row.record.repeated_commands, render: (row) => amount(row.record.repeated_commands) },
    { id: "checks", label: "Checks failed", figure: true, sort: (row) => row.record.checks_failed, render: (row) => share(row.record.checks_failed, row.record.checks_failed + row.record.checks_passed) },
    { id: "ratings", label: "You found good", figure: true, sort: (row) => (row.ratings.of ? row.ratings.good / row.ratings.of : null), render: (row) => share(row.ratings.good, row.ratings.of) },
  ];
  return (
    <Dialog title="Measured record of each AI" size="wide" note={`Counted from the conversations on this computer${data ? ` of the last ${data.days} days` : ""}.`} onClose={onClose}
      footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <KeepFocus />
      <CapabilitySwitch id="self_profile" />
      {error && <p className="kit-error" role="alert">The records could not be read: {error}</p>}
      {data?.agents.length ? (
        <>
          <Section title="What an answer takes" note={`Tokens. Counted ${dateAndTime(data.ts)}. Instructions and history are in characters, and are known while “Keep facts about each turn” is on.`}>
            <DataTable caption="Tokens of each AI" columns={cost} rows={data.agents} rowKey={(row) => row.agent} firstSort={{ column: "answers", direction: "descending" }} />
          </Section>
          <Section title="How the work went" note="Commands are the ones offered in a box and run in the app. What a cloud AI runs with its own tools is not visible here.">
            <DataTable caption="Work of each AI" columns={work} rows={data.agents} rowKey={(row) => row.agent} />
          </Section>
          <Section title="What each AI is told about itself" note={`Only its own figures, and nothing before it has given ${data.least} answers.`}>
            {data.agents.map((row) => <div key={row.agent}><strong>{nameOf(row.agent)}</strong>{row.findings.length ? <ul>{row.findings.map((text) => <li key={text}>{text}</li>)}</ul> : <p className="kit-note">{row.record.answers < data.least ? "Not enough answers yet." : "Nothing stands out, so it is told nothing."}</p>}</div>)}
          </Section>
        </>
      ) : data && <EmptyState title={on ? "Nothing to count yet." : "The record is off."}>{on ? "It is worked out every five minutes." : "Turn it on above. Nothing is counted while it is off."}</EmptyState>}
    </Dialog>
  );
}
