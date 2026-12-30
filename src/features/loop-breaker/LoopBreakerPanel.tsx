import { useEffect, useState } from "react";
import { dateAndTime } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Section, type Column } from "../kit";
import type { PanelProps } from "../registry";
import { breakerView, goBack, type FileState } from "./api";

const NOTHING = { states: [], tripped: null };

export function LoopBreakerPanel({ ctx, onClose }: PanelProps) {
  const { conversation, busy } = ctx;
  const { data, error, refresh } = useEngine(async () => (conversation ? breakerView({ conversation }) : NOTHING), undefined, [conversation, busy]);
  const [working, setWorking] = useState(false);
  const [said, setSaid] = useState<{ bad: boolean; text: string } | null>(null);
  // A state is saved a moment after the answer it belongs to.
  useEffect(() => { const timer = window.setInterval(() => void refresh(), 3000); return () => window.clearInterval(timer); }, [refresh]);
  const back = async (state: FileState) => {
    if (!conversation) return;
    setWorking(true);
    try {
      const done = await goBack({ conversation, id: state.id });
      setSaid({ bad: false, text: done.restored.length || done.kept.length ? `Put back ${done.restored.length} ${done.restored.length === 1 ? "file" : "files"}.${done.kept.length ? ` Left alone, because they changed meanwhile: ${done.kept.join(", ")}.` : ""} What was there before is the newest state in the list.` : "The files are like that already." });
    } catch (reason) { setSaid({ bad: true, text: sentence(reason) }); } finally { setWorking(false); await refresh(); }
  };
  const nameOf = (id: string) => (id === "you" ? "Before you went back" : `After ${ctx.agents.find((agent) => agent.id === id)?.name ?? id}`);
  const columns: Column<FileState>[] = [
    { id: "ts", label: "When", render: (state) => dateAndTime(state.ts), sort: (state) => state.ts },
    { id: "by", label: "State", render: (state) => nameOf(state.by) },
    { id: "files", label: "Changed since the state before", render: (state) => (state.files.length ? <code>{state.files.join(", ")}{state.count > state.files.length ? ` and ${state.count - state.files.length} more` : ""}</code> : "") },
    { id: "same", label: "Seen", render: (state) => (state.same > 1 ? <Badge tone={state.same > 2 ? "warn" : "plain"} mark>{state.same} times</Badge> : "Once") },
    { id: "back", label: "Files", render: (state) => <button type="button" className="btn small-btn" disabled={working || busy} aria-label={`Go back to the files of ${dateAndTime(state.ts)}`} onClick={() => void back(state)}>Go back to this</button> },
  ];
  return (
    <Dialog title="Loop breaker" size="wide" note="Every new message from you starts the count again." onClose={onClose}
      footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <CapabilitySwitch id="chat_breaker" />
      {error && <p className="kit-error" role="alert">{error}</p>}
      {said && <p className={said.bad ? "kit-error" : "kit-note"} role={said.bad ? "alert" : "status"}>{said.text}</p>}
      {data?.tripped && <Section title="Last stop here">
        <p>{dateAndTime(data.tripped.ts)}: {data.tripped.why}.</p>
        {data.tripped.files.length > 0 && <p className="kit-note">What changed back and forth: {data.tripped.files.join(", ")}</p>}
      </Section>}
      {data && <Section title="States of the project files" note={busy ? "The AIs are at work. Stop them before you go back." : "Going back touches only the files that differ. Your branch and staged changes stay as they are."}>
        <DataTable caption="States of the project files in this chat" columns={columns} rows={data.states} rowKey={(state) => String(state.id)} firstSort={{ column: "ts", direction: "descending" }}
          empty={<EmptyState title="No states yet.">They are saved after each answer in a chat with a project that uses Git.</EmptyState>} />
      </Section>}
    </Dialog>
  );
}
