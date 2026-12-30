import { useMemo, useState } from "react";
import { participantColor } from "../../chat-highlights.mjs";
import { dateAndTime, num } from "../../fmt";
import { SideBySide } from "../../SideBySide";
import { useEngine } from "../backend";
import { CapabilitySwitch, Dialog, EmptyState } from "../kit";
import type { FeatureContext, PanelProps } from "../registry";
import { keyOf, listChanges, readChanges, type ChangeKind, type ChangeSource } from "./api";

const GROUPS: { kind: ChangeKind; title: string }[] = [
  { kind: "uncommitted", title: "The project folder" },
  { kind: "branch", title: "Branches not merged" },
  { kind: "mission", title: "Missions" },
  { kind: "command", title: "Commands" },
];

/** `round` counts the presses on Read again: the files can have changed while the list says the same. */
function Reader({ ctx, conversation, source, round }: { ctx: FeatureContext; conversation: string; source: ChangeSource; round: number }) {
  const { kind, repo, name, files, added, removed } = source;
  const { data, error, refresh } = useEngine(() => readChanges({ conversation, kind, repo, name }), undefined, [conversation, kind, repo, name, files, added, removed, round]);
  const by = source.agent && (ctx.agents.find((agent) => agent.id === source.agent)?.name ?? source.agent);
  return (
    <section className="changes-read" aria-label={source.title}>
      <header>
        <h3>{source.title}</h3>
        <p className="kit-note">{[source.detail, by && `by ${by}`, kind !== "uncommitted" && dateAndTime(source.ts)].filter(Boolean).join(" · ")}</p>
      </header>
      {error ? <p className="kit-error" role="alert">{error} <button type="button" className="btn small-btn" onClick={() => void refresh()}>Try again</button></p>
        : data ? <SideBySide key={`${kind} ${repo} ${name}`} patch={data.patch} cut={data.cut} /> : <p className="kit-note" role="status">Reading the changes…</p>}
    </section>
  );
}

export function ChangesPanel({ ctx, onClose }: PanelProps) {
  const conversation = ctx.conversation;
  const { data, error, loading, refresh } = useEngine(() => (conversation ? listChanges({ conversation }) : Promise.resolve({ sources: [], note: "Open a conversation first: its project is the one that is read." })), "command_changes/changed", [conversation]);
  const [chosen, setChosen] = useState<string | null>(null);
  const [round, setRound] = useState(0);
  const sources = data?.sources ?? [];
  const source = sources.find((one) => keyOf(one) === chosen) ?? sources[0];
  const groups = useMemo(() => GROUPS.map((group) => ({ ...group, sources: sources.filter((one) => one.kind === group.kind) })).filter((group) => group.sources.length), [sources]);
  return (
    <Dialog title="Changes side by side" note="The old text on the left, the new on the right. Reading changes nothing in the project." size="full" className="changes" onClose={onClose}
      footer={<><button type="button" className="btn ghost" disabled={loading} onClick={() => { setRound(round + 1); void refresh(); }}>{loading ? "Reading…" : "Read again"}</button>
        <button type="button" className="btn ghost" onClick={() => { onClose(); ctx.run("branches"); }}>Merge or discard branches</button>
        <button type="button" className="btn primary" onClick={onClose}>Done</button></>}>
      {error && <p className="kit-error" role="alert">The changes could not be listed: {error}</p>}
      {data?.note && sources.length > 0 && <p className="kit-error" role="status">{data.note}</p>}
      <div className="changes-split">
        <nav className="changes-list" aria-label="Where the changes are">
          {groups.map((group) => (
            <section key={group.kind}>
              <h4>{group.title}</h4>
              {group.sources.map((one) => (
                <button key={keyOf(one)} type="button" aria-current={one === source ? "true" : undefined} title={one.title} onClick={() => setChosen(keyOf(one))}>
                  <span className="changes-name">{one.agent && <i aria-hidden="true" style={{ background: participantColor(one.agent, ctx.agents) }} />}<span>{one.title}</span></span>
                  <small>{num(one.files)} {one.files === 1 ? "file" : "files"} <b className="changes-come">+{num(one.added)}</b> <b className="changes-gone">−{num(one.removed)}</b></small>
                </button>
              ))}
            </section>
          ))}
          <CapabilitySwitch id="command_changes" />
        </nav>
        {source && conversation ? <Reader ctx={ctx} conversation={conversation} source={source} round={round} />
          : <EmptyState title={loading && !data ? "Reading the project…" : "Nothing to compare."}>{data?.note || "The project folder has no change that is not committed, and no branch or mission has work of its own."}</EmptyState>}
      </div>
    </Dialog>
  );
}
