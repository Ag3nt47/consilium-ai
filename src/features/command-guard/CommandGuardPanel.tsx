import { useState } from "react";
import { dateAndTime } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Section, type Column } from "../kit";
import type { PanelProps } from "../registry";
import { clearRefused, guardView, tryCommand, type Finding, type Refusal } from "./api";
import { caughtAt, programNote, programState, type Program } from "./words.mjs";

export function CommandGuardPanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("command_guard");
  const { data, error, refresh } = useEngine(() => guardView({}), "command_guard/changed", [on]);
  const [code, setCode] = useState("");
  const [verdict, setVerdict] = useState<{ code: string; found: Finding | null } | null>(null);
  const [failed, setFailed] = useState("");
  const nameOf = (id: string) => ctx.agents.find((agent) => agent.id === id)?.name ?? id;
  const programs: Column<Program>[] = [
    { id: "name", label: "Program", render: (row) => row.name },
    { id: "state", label: "Now", render: (row) => { const state = programState(row, on); return <Badge tone={state.tone} mark>{state.text}</Badge>; } },
    { id: "note", label: "What that means", render: programNote },
  ];
  const refused: Column<Refusal>[] = [
    { id: "ts", label: "When", sort: (row) => row.ts, render: (row) => dateAndTime(row.ts) },
    { id: "agent", label: "AI", sort: (row) => nameOf(row.agent), render: (row) => nameOf(row.agent) },
    { id: "part", label: "What it would have run", render: (row) => <><code>{row.part}</code><br />{row.why}</> },
    { id: "at", label: "Caught", render: (row) => caughtAt(row.at) },
  ];
  const judge = async () => {
    setFailed("");
    try { setVerdict({ code, found: await tryCommand({ conversation: ctx.conversation, code }) }); } catch (reason) { setVerdict(null); setFailed(sentence(reason)); }
  };
  return (
    <Dialog title="Command judge" size="wide" note="Reads each command before it runs. It looks for lasting damage and cannot see everything a program might do." onClose={onClose}
      footer={<><button type="button" className="btn ghost" disabled={!data?.refused.length} onClick={() => void clearRefused({}).then(refresh, (reason) => setFailed(sentence(reason)))}>Clear the list</button>
        <button type="button" className="btn primary" onClick={onClose}>Done</button></>}>
      <CapabilitySwitch id="command_guard" />
      {(error || failed) && <p className="kit-error" role="alert">{error || failed}</p>}
      <Section title="Who is judged" note="Each AI works through its own program, and not every program can be asked to wait.">
        <DataTable caption="What each AI's program does before a command" columns={programs} rows={data?.programs ?? []} rowKey={(row) => row.name} empty="Looking for the programs…" />
      </Section>
      <Section title="Try a command" note="Only reads it. Nothing is run.">
        <form className="kit-row guard-try" onSubmit={(event) => { event.preventDefault(); void judge(); }}>
          <input aria-label="A command to judge" value={code} spellCheck={false} autoComplete="off" placeholder="rm -rf ~/old" onChange={(event) => setCode(event.target.value)} />
          <button type="submit" className="btn" disabled={!code.trim()}>Judge it</button>
        </form>
        {verdict && <p className="guard-verdict" role="status">
          <Badge tone={verdict.found === null ? "good" : verdict.found.level === "stop" ? "bad" : "warn"} mark>{verdict.found === null ? "Nothing found" : verdict.found.level === "stop" ? "Refused" : "Worth a look"}</Badge>{" "}
          <code>{verdict.found?.part ?? verdict.code}</code>{verdict.found && <> {verdict.found.why}.</>}
        </p>}
      </Section>
      <Section title="Refused so far" note="Kept on this computer, with secrets masked.">
        <DataTable caption="Commands that were refused" columns={refused} rows={data?.refused ?? []} rowKey={(row) => `${row.ts}-${row.agent}-${row.part}`} firstSort={{ column: "ts", direction: "descending" }} height="40vh"
          empty={<EmptyState title="Nothing refused.">{on ? "A command that would do lasting damage is listed here." : "Turn it on above. Until then only the simple check on running commands is at work."}</EmptyState>} />
      </Section>
    </Dialog>
  );
}
