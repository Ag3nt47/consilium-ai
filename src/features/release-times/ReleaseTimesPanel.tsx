import { useMemo, useState } from "react";
import { dateAndTime, num } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Section, type Column } from "../kit";
import type { PanelProps } from "../registry";
import { githubTimes, updatesView, type GitHubTimes } from "./api";
import { byPlatform, duration, findings, latestStagedInstaller, releaseRun, updateRow, type PlatformRow, type ReleaseRun, type UpdateRow } from "./timing.mjs";

const span = (id: string, label: string, of: (row: UpdateRow) => number | null): Column<UpdateRow> => ({ id, label, figure: true, sort: of, render: (row) => duration(of(row)) });
const UPDATES: Column<UpdateRow>[] = [
  { id: "version", label: "Version", sort: (row) => row.began, render: (row) => <>{row.version} {row.failed && <Badge tone="bad">Not loaded</Badge>}</> },
  span("noticed", "Until noticed", (row) => row.noticed), span("load", "Loading", (row) => row.load), span("stage", "Unpacking", (row) => row.stage),
  span("waited", "Until started", (row) => row.waited), span("restart", "Install, restart", (row) => row.restart), span("total", "Altogether", (row) => row.total),
];
const RUNS: Column<ReleaseRun>[] = [
  { id: "version", label: "Version", sort: (row) => row.published, render: (row) => row.version ?? `Run ${row.id}` },
  { id: "waited", label: "Waited", figure: true, sort: (row) => row.waited, render: (row) => duration(row.waited) },
  { id: "build", label: "Building", figure: true, sort: (row) => row.build, render: (row) => duration(row.build) },
  { id: "total", label: "Altogether", figure: true, sort: (row) => row.total, render: (row) => duration(row.total) },
  { id: "slowest", label: "Built last", sort: (row) => row.slowest, render: (row) => row.slowest ?? "Not known" },
  { id: "held", label: "Others ready before", figure: true, sort: (row) => row.heldUp, render: (row) => duration(row.heldUp) },
];
const CHECKS: Column<ReleaseRun>[] = [
  RUNS[0],
  ...([["appleCheck", "Apple silicon check"], ["intelCheck", "Intel check"], ["intelWait", "Until Intel started"], ["intelJob", "Intel job"], ["afterBuilds", "After builds"]] as const)
    .map(([id, label]) => ({ id, label, figure: true, sort: (row: ReleaseRun) => row.checks?.[id] ?? null, render: (row: ReleaseRun) => duration(row.checks?.[id]) })),
];
const PLATFORMS: Column<PlatformRow>[] = [
  { id: "key", label: "Built on", sort: (row) => row.key, render: (row) => row.key },
  { id: "queue", label: "Queue", figure: true, sort: (row) => row.queue, render: (row) => duration(row.queue) },
  { id: "took", label: "Whole job", figure: true, sort: (row) => row.took, render: (row) => duration(row.took) },
  { id: "reused", label: "Cache reused", figure: true, sort: (row) => row.reused, render: (row) => `${duration(row.reused)} (${num(row.reusedCount)})` },
  { id: "rebuilt", label: "Cache rebuilt", figure: true, sort: (row) => row.rebuilt, render: (row) => `${duration(row.rebuilt)} (${num(row.rebuiltCount)})` },
];

export function ReleaseTimesPanel({ onClose }: PanelProps) {
  const { on } = useCapability("release_times"), { data, error } = useEngine(() => updatesView(), "features", [on]);
  const [github, setGithub] = useState<GitHubTimes | null>(null), [asking, setAsking] = useState(false), [failed, setFailed] = useState("");
  const runs = useMemo(() => (github ? github.runs.map((run) => releaseRun(run, github.releases)) : []), [github]);
  const checked = runs.filter((run) => run.checks);
  const updates = useMemo(() => (data ?? []).map((update) => updateRow(update, github?.releases)), [data, github]);
  const installer = latestStagedInstaller(data ?? []);
  const ask = () => {
    setAsking(true);
    githubTimes().then((found) => { setGithub(found); setFailed(""); }, (reason) => setFailed(sentence(reason))).finally(() => setAsking(false));
  };
  return (
    <Dialog size="wide" title="Release and update times" note="From the commit to the new version running on this computer." onClose={onClose} footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <CapabilitySwitch id="release_times" />
      <Section title="Updates of this computer" note={github ? "“Until noticed” counts from when GitHub published the version." : "Read the release times below, and it is also known how long each update waited to be noticed."}>
        {error ? <p className="kit-error" role="alert">{error}</p> : <DataTable caption="Updates of this computer" columns={UPDATES} rows={updates} rowKey={(row) => `${row.version} ${row.began}`} firstSort={{ column: "version", direction: "descending" }}
          empty={on ? "No update was loaded since this was turned on." : "Turn it on, and the next update is measured."} />}
        {installer && <p className="kit-note">The most recent staged installer was version {installer.version} ({num(Math.round(installer.bytes / 1_000_000))} MB). The download finished {dateAndTime(installer.loaded)}.</p>}
      </Section>
      <Section title="The last releases at GitHub" note="Read with your own GitHub login, from the place your updates come from." actions={<button type="button" className="btn" disabled={!on || asking} onClick={ask}>{asking ? "Reading…" : github ? "Read again" : "Read them now"}</button>}>
        {failed && <p className="kit-error" role="alert">{failed}</p>}
        {github && (runs.length ? <>
          <ul className="release-findings">{findings(runs).map((line) => <li key={line}>{line}</li>)}</ul>
          <DataTable caption="Release runs" columns={RUNS} rows={runs} rowKey={(row) => String(row.id)} firstSort={{ column: "version", direction: "descending" }} empty="" />
          {checked.length > 0 && <>
            <p className="kit-note">Apple silicon checks run inside the Mac build. “After builds” includes the wait for Intel and its entire job, including the Intel check.</p>
            <DataTable caption="Mac installer verification" columns={CHECKS} rows={checked} rowKey={(row) => String(row.id)} firstSort={{ column: "version", direction: "descending" }} empty="" />
          </>}
          <DataTable caption="Build times on each kind of machine" columns={PLATFORMS} rows={byPlatform(runs)} rowKey={(row) => row.key} firstSort={{ column: "took", direction: "descending" }} empty="" />
        </> : <EmptyState title="No release was found.">None of the newest runs there built installers.</EmptyState>)}
      </Section>
    </Dialog>
  );
}
