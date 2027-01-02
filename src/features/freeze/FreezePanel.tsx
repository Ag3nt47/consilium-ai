import { useEffect, useMemo, useState } from "react";
import { sentence, useEngine } from "../backend";
import { Badge, DataTable, Dialog, EmptyState, Section, type Column } from "../kit";
import type { PanelProps } from "../registry";
import { freeze, liveRuns, stillOff } from "../terminal-watch/api";
import { doneText, freezeRows, howLong, type FreezeAction, type FreezeRow, type LiveRun } from "../terminal-watch/runs.mjs";

export function FreezePanel({ ctx, onClose }: PanelProps) {
  const { conversation, members } = ctx;
  const { data, error, refresh } = useEngine(async () => ({
    runs: await liveRuns({ conversation: null, lines: false }),
    off: conversation ? (await stillOff({ conversation })).off : [],
  }), "terminal_watch/changed", [conversation]);
  const [now, setNow] = useState(Date.now());
  const [busy, setBusy] = useState("");
  const [said, setSaid] = useState<{ bad: boolean; text: string } | null>(null);
  useEffect(() => { const timer = window.setInterval(() => setNow(Date.now()), 1000); return () => window.clearInterval(timer); }, []);
  const runs = useMemo(() => (data?.runs ?? []).filter((run) => run.ended === null), [data]);
  // The demo's runs belong to whatever conversation is open there.
  const here = useMemo(() => runs.filter((run) => run.conversation === conversation || run.conversation === "demo"), [runs, conversation]);
  const rows = useMemo(() => freezeRows(members, here, data?.off ?? []), [members, here, data]);
  const boxes = here.filter((run) => run.what === "box");
  const beside = here.filter((run) => run.what === "beside").length;
  const loose = runs.filter((run) => run.conversation === "").length;
  const others = runs.length - here.length;
  const act = async (action: FreezeAction, target: { agent?: string; run?: number; everywhere?: boolean; name?: string }) => {
    setBusy(`${action}-${target.agent ?? target.run ?? "all"}`);
    setSaid(null);
    try {
      const done = await freeze({ conversation: target.everywhere ? null : conversation, agent: target.agent ?? null, run: target.run ?? null, action });
      setSaid({ bad: false, text: doneText(action, done, target.name) });
    } catch (reason) { setSaid({ bad: true, text: sentence(reason) }); } finally { setBusy(""); await refresh(); }
  };
  const columns: Column<FreezeRow>[] = [
    { id: "name", label: "AI", render: (row) => row.name },
    { id: "state", label: "Now", render: (row) => (row.state === "working" ? <Badge tone="busy" mark>{row.since === null ? "At work" : howLong(now - row.since)}</Badge> : <Badge tone={row.state === "off" ? "off" : "plain"} mark>{row.state === "off" ? "Switched off here" : "Not answering"}</Badge>) },
    { id: "command", label: "Command", render: (row) => (row.command ? <code>{row.command}</code> : "") },
    { id: "actions", label: "End it", render: (row) => (
      <span className="kit-row">
        <button type="button" className="btn small-btn" disabled={!row.can.interrupt || busy !== ""} aria-label={`Interrupt ${row.name}`} onClick={() => void act("interrupt", { agent: row.id, name: row.name })}>Interrupt</button>
        <button type="button" className="btn small-btn" disabled={!row.can.kill || busy !== ""} aria-label={`Kill ${row.name}`} onClick={() => void act("kill", { agent: row.id, name: row.name })}>Kill</button>
        <button type="button" className="btn small-btn" disabled={!row.can.restart || busy !== ""} aria-label={`Restart ${row.name}`} onClick={() => void act("restart", { agent: row.id, name: row.name })}>{busy === `restart-${row.id}` ? "Restarting…" : row.state === "off" ? "Start again" : "Restart"}</button>
      </span>
    ) },
  ];
  const boxColumns: Column<LiveRun>[] = [
    { id: "command", label: "Command box", render: (run) => <code>{run.command ?? "starting"}</code> },
    { id: "time", label: "For", render: (run) => howLong(now - run.started) },
    { id: "actions", label: "End it", render: (run) => (
      <span className="kit-row">
        <button type="button" className="btn small-btn" disabled={busy !== ""} onClick={() => void act("interrupt", { run: run.id, name: "the command box" })}>Interrupt</button>
        <button type="button" className="btn small-btn" disabled={busy !== ""} onClick={() => void act("kill", { run: run.id, name: "the command box" })}>Kill</button>
      </span>
    ) },
  ];
  return (
    <Dialog title="Freeze controls" size="wide" note="They work at once, without a second question." onClose={onClose}
      footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <Section title="Everyone here">
        <div className="kit-row">
          <button type="button" className="btn" disabled={busy !== "" || !conversation} onClick={() => void act("interrupt", {})}>Interrupt all</button>
          <button type="button" className="btn" disabled={busy !== "" || !conversation} onClick={() => void act("kill", {})}>Kill all</button>
          <button type="button" className="btn" disabled={busy !== "" || !here.some((run) => run.what === "turn")} onClick={() => void act("restart", {})}>Restart all</button>
          {others > 0 && <button type="button" className="btn ghost" disabled={busy !== ""} onClick={() => void act("kill", { everywhere: true })}>Kill all, in every conversation ({others} more)</button>}
        </div>
        <p className="kit-note">Interrupt ends the answers. Kill also ends every program they started, one by one if it must. After either of these on all, the AIs wait here until you write or approve something.</p>
        {beside > 0 && <p className="kit-note">Background work here: {beside} (an AI working beside the chat, such as a worker, a specialist or a mentor). Interrupt all, Kill all and Restart all end current background runs. To pause a worker job, use its panel.</p>}
        {loose > 0 && <p className="kit-note">Background work of no conversation: {loose} (such as a measurement or a vote). Only the button for every conversation ends it here.</p>}
        {said && <p className={said.bad ? "kit-error" : "kit-note"} role={said.bad ? "alert" : "status"}>{said.text}</p>}
        {error && <p className="kit-error" role="alert">What is running could not be read: {error}</p>}
      </Section>
      <Section title="One AI" note="Kill keeps the AI switched off in this conversation until you start it again. Restart ends its answer and current background work here, then asks it again. Command boxes keep running.">
        <DataTable caption="The AIs of this conversation" columns={columns} rows={rows} rowKey={(row) => row.id} empty={<EmptyState title="No AI is in the council." />} />
      </Section>
      {boxes.length > 0 && <Section title="Command boxes" note="A box runs only once, so it cannot be restarted. Its AI is told that you stopped it.">
        <DataTable caption="Command boxes that are running" columns={boxColumns} rows={boxes} rowKey={(run) => String(run.id)} />
      </Section>}
    </Dialog>
  );
}
