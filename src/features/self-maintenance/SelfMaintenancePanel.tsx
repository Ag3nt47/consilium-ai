import { useEffect } from "react";
import { dateAndTime, num } from "../../fmt";
import { useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Meter, Section, type Column, type Tone } from "../kit";
import type { PanelProps } from "../registry";
import { claimsView, upkeepView, type Checkpoint, type ClaimRow, type JobState } from "./api";

const STATES: Record<JobState, { tone: Tone; text: string }> = {
  waiting: { tone: "off", text: "Waiting" }, working: { tone: "busy", text: "At work" }, reviewing: { tone: "busy", text: "In review" }, needs_you: { tone: "warn", text: "Needs you" },
  ready: { tone: "good", text: "Ready to merge" }, merged: { tone: "good", text: "Merged" }, set_aside: { tone: "bad", text: "Set aside" },
};
const COLUMNS: Column<ClaimRow>[] = [
  { id: "file", label: "File", sort: (row) => row.file, render: (row) => <span className="upkeep-file">{row.file}</span> },
  { id: "title", label: "Belongs to", sort: (row) => row.title, render: (row) => row.title },
  { id: "since", label: "Since", figure: true, sort: (row) => row.since, render: (row) => dateAndTime(row.since) },
  { id: "told", label: "Others told", figure: true, sort: (row) => row.told.length, render: (row) => num(row.told.length) },
];

function Standing({ at }: { at: Checkpoint }) {
  const parts: [string, string[]][] = [["Open", at.blockers], ["Failed", at.failures], ["Cut off", at.cut_off], ["Committed", at.steps], ["Not committed", at.uncommitted], ["Required", at.requirements]];
  return (
    <dl>
      <dt>Next</dt><dd>{at.next}</dd>
      {parts.filter(([, all]) => all.length).map(([name, all]) => [<dt key={name}>{name}</dt>, <dd key={`${name} text`}>{all.slice(-8).join("; ")}</dd>])}
      <dt>Read</dt><dd>{dateAndTime(at.at)}, at commit {at.commit.slice(0, 10)}</dd>
    </dl>
  );
}

export function SelfMaintenancePanel({ ctx, onClose }: PanelProps) {
  const idle = useCapability("idle_maintenance"), claims = useCapability("file_claims");
  const upkeep = useEngine(() => upkeepView(), "self-maintenance/*"), files = useEngine(() => claimsView(), "file-claims/*");
  const { refresh } = upkeep;
  useEffect(() => { void refresh(); }, [idle.on, ctx.busy, refresh]);
  const data = upkeep.data;
  return (
    <Dialog size="wide" title="Upkeep by itself" note="Work that goes on without a message from you, and gives way as soon as you need the council." onClose={onClose}
      footer={<><button type="button" className="btn ghost" onClick={() => { onClose(); ctx.run("night-shift"); }}>Set up the night shift</button><button type="button" className="btn primary" onClick={onClose}>Done</button></>}>
      <div className="upkeep-parts">
        <Section title="When the council is idle">
          <CapabilitySwitch id="idle_maintenance" />
          {upkeep.error && <p className="kit-error" role="alert">{upkeep.error}</p>}
          {data && <>
            {idle.on && data.now && <p role="status">{data.now}</p>}
            <p className="kit-note">{data.project ? `Project: ${data.project}. ` : "No project is chosen in the night shift. "}{data.next ? `Next job: ${data.next}.` : "There is no open job."}</p>
            {idle.on && <Meter label="Tokens in the last day" value={data.spent} max={data.allowed} text={`${num(data.spent)} of ${num(data.allowed)}`} />}
          </>}
        </Section>
        <Section title="Where each job stands" note="Read from Git and from the commands that ran, not from what an AI says. Whoever goes on with a job is given exactly this, after a restart or when an allowance runs out.">
          {data?.jobs.length ? <div>{data.jobs.map((job) => <article key={job.id} className="upkeep-job"><header><h5>{job.title}</h5><Badge tone={STATES[job.state]?.tone ?? "plain"}>{STATES[job.state]?.text ?? job.state}</Badge></header>
            {job.checkpoint ? <Standing at={job.checkpoint} /> : <p className="kit-note">{job.state === "waiting" ? "Not begun." : "Nothing is written down about it yet."}</p>}</article>)}</div>
            : data && <EmptyState title="No job is open.">The night shift's own list is where jobs come from.</EmptyState>}
        </Section>
        <Section title="Who has which file">
          <CapabilitySwitch id="file_claims" />
          {files.error ? <p className="kit-error" role="alert">{files.error}</p> : <DataTable caption="Files that belong to one piece of work" columns={COLUMNS} rows={files.data ?? []} rowKey={(row) => `${row.project} ${row.file}`} firstSort={{ column: "file", direction: "ascending" }}
            empty={claims.on ? "No two copies of a project are being changed now." : "Turn it on, and files changed in one of several copies are listed here."} />}
        </Section>
        <Section title="Faults handed back"><CapabilitySwitch id="repair_feedback" /></Section>
      </div>
    </Dialog>
  );
}
