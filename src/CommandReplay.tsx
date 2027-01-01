import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { commandReplay, type RecordEvent } from "./command-replay";
import "./command-replay.css";

/** Read the open transcript only. Keep the set of events at opening, but respect
 * subsequent deletions. Nothing in this dialog submits a message or runs code. */
export function CommandReplay({ conversation, title, events, onShow, onClose }: {
  conversation: string;
  title: string;
  events: readonly RecordEvent[];
  onShow: (id: string) => void;
  onClose: () => void;
}) {
  const heading = useId();
  const dialog = useRef<HTMLDialogElement>(null);
  const [opened] = useState(() => new Set(events.filter(e => e.conversation === conversation).map(e => e.id)));
  const { steps, skipped } = useMemo(() => commandReplay(conversation, events.filter(e => opened.has(e.id))), [conversation, events, opened]);
  const failures = useMemo(() => steps.filter(step => !step.success), [steps]);
  const [failedOnly, filter] = useState(false);
  const [index, select] = useState(0);
  const [playing, play] = useState(false);
  const shown = failedOnly ? failures : steps;
  const cursor = Math.min(index, Math.max(0, shown.length - 1));
  const current = shown[cursor];
  const last = cursor >= shown.length - 1;

  useLayoutEffect(() => {
    const element = dialog.current!;
    element.showModal();
    return () => element.close();
  }, []);
  useEffect(() => {
    if (!playing) return;
    if (last) { play(false); return; }
    const timeout = window.setTimeout(() => select(cursor + 1), 4000);
    return () => window.clearTimeout(timeout);
  }, [playing, cursor, last]);

  function move(to: number) {
    play(false);
    select(to);
  }

  return (
    <dialog className="modal command-replay" ref={dialog} aria-labelledby={heading}
      onKeyDown={event => event.stopPropagation()}
      onCancel={event => { event.preventDefault(); onClose(); }}>
      <header>
        <div><h2 id={heading}>Replay command results</h2><p>{title}</p></div>
        <button type="button" className="btn ghost small-btn" onClick={onClose}>Close</button>
      </header>
      <p className="muted small">Read-only history of local commands in this chat. Playback never runs a command.</p>
      {steps.length > 0 && (
        <div className="command-replay-filter">
          <strong>{steps.length} saved {steps.length === 1 ? "result" : "results"}</strong>
          <label>
            <input type="checkbox" checked={failedOnly} disabled={!failedOnly && !failures.length}
              onChange={event => { move(0); filter(event.currentTarget.checked); }} />
            Failures only ({failures.length})
          </label>
        </div>
      )}
      {current ? (
        <>
          <div className="command-replay-controls">
            <button type="button" className="btn small-btn" disabled={!cursor} onClick={() => move(cursor - 1)}>Previous</button>
            <input type="range" min={1} max={shown.length} value={cursor + 1} disabled={shown.length === 1}
              aria-label="Saved result" aria-valuetext={`${cursor + 1} of ${shown.length}`}
              onChange={event => move(Number(event.currentTarget.value) - 1)} />
            <button type="button" className="btn small-btn" disabled={last} onClick={() => move(cursor + 1)}>Next</button>
            <button type="button" className="btn small-btn" disabled={shown.length < 2} onClick={() => {
              if (!playing && last) select(0);
              play(!playing);
            }}>{playing ? "Pause history" : last && shown.length > 1 ? "Play again" : "Play history"}</button>
          </div>
          <div className="command-replay-status" role="status">
            <strong>{cursor + 1} of {shown.length}</strong>
            <span data-success={current.success}>{current.status}</span>
            <span>{current.elapsed} s</span>
          </div>
          <section key={current.id} aria-label="Saved command and result" className="command-replay-body">
            <p>{current.who} · {current.shell} · Box {current.blockIndex + 1} · {new Date(current.at).toLocaleString()}</p>
            <h3>Command</h3>
            <pre tabIndex={0}><code>{current.code}</code></pre>
            <h3>Saved output</h3>
            <pre tabIndex={0}>{current.raw}</pre>
          </section>
        </>
      ) : <p role="status">{failedOnly && steps.length ? "No failed commands left." : "No matching local receipts in this chat."}</p>}
      <footer>
        <small>Only unedited commands matched to a saved result appear here.{skipped > 0 && ` ${skipped} omitted.`}</small>
        {current && <button type="button" className="btn ghost small-btn" onClick={() => onShow(current.id)}>Show in chat</button>}
      </footer>
    </dialog>
  );
}
