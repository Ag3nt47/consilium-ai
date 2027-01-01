import { useEffect, useState, type ReactNode } from "react";
import type { AuditEntry, AuditKind } from "./qol";
import { dateAndTime } from "./fmt";
import { capturePlayback, movePlayback, stillVisible, type PlaybackMove, type PlaybackSnapshot } from "./audit-playback.mjs";
import "./audit-playback.css";

type Labels = Record<AuditKind, string>;

export function AuditPlayback({ entries, labels, children }: {
  entries: AuditEntry[]; labels: Labels; children: ReactNode;
}) {
  const [snapshot, setSnapshot] = useState<PlaybackSnapshot>();
  const visible = snapshot && stillVisible(snapshot, entries);
  useEffect(() => {
    if (snapshot && !visible) setSnapshot(undefined);
  }, [snapshot, visible]);

  if (!snapshot || !visible) return <>
    <div className="audit-review-start">
      <button type="button" className="btn small ghost" disabled={!entries.length}
        onClick={() => setSnapshot(capturePlayback(entries))}>Audit playback</button>
      <span className="muted small">Review in arrival order</span>
    </div>
    {children}
  </>;

  return <Player snapshot={snapshot} labels={labels} close={() => setSnapshot(undefined)} />;
}

const motionQuery = "(prefers-reduced-motion: reduce)";

function Player({ snapshot, labels, close }: { snapshot: PlaybackSnapshot; labels: Labels; close: () => void }) {
  const count = snapshot.rows.length;
  const [state, setState] = useState({ index: 0, playing: false });
  const [seconds, setSeconds] = useState(3);
  const [reduced, setReduced] = useState(() => !!window.matchMedia?.(motionQuery).matches);
  const { index, playing } = state;
  const row = snapshot.rows[index];
  const move = (action: PlaybackMove) => setState((current) => movePlayback(current, action, count));

  useEffect(() => {
    const preference = window.matchMedia?.(motionQuery);
    function pause() { setState((current) => ({ ...current, playing: false })); }
    function changed() {
      setReduced(!!preference?.matches);
      if (preference?.matches) pause();
    }
    function visibility() { if (document.hidden) pause(); }
    preference?.addEventListener("change", changed);
    document.addEventListener("visibilitychange", visibility);
    return () => {
      preference?.removeEventListener("change", changed);
      document.removeEventListener("visibilitychange", visibility);
    };
  }, []);

  useEffect(() => {
    if (!playing || reduced) return;
    const timer = window.setTimeout(() => {
      setState((current) => movePlayback(current, document.hidden ? "pause" : "tick", count));
    }, seconds * 1000);
    return () => window.clearTimeout(timer);
  }, [playing, reduced, seconds, index, count]);

  return (
    <section className="audit-review small" aria-label="Read-only audit playback">
      <div className="row between wrap gap-sm">
        <strong>Audit playback</strong>
        <button type="button" className="btn small ghost" onClick={close}>Back to live log</button>
      </div>
      <p className="muted">Fixed snapshot of {count < snapshot.total ? `the latest ${count} of ${snapshot.total}` : count} matching entries in local arrival order. No actions run.</p>
      <div className="row between">
        <strong>Entry {index + 1} of {count}</strong>
        <span>{playing ? "Playing" : index === count - 1 ? "End of snapshot" : "Paused"}</span>
      </div>
      <input type="range" aria-label="Audit playback position" aria-valuetext={`Entry ${index + 1} of ${count}`}
        min={1} max={count} value={index + 1} disabled={count === 1} onChange={(event) => move(Number(event.target.value) - 1)} />
      <div className="row wrap gap-sm">
        <button type="button" className="btn small ghost" disabled={!index} onClick={() => move(index - 1)}>Previous</button>
        <button type="button" className="btn small primary" disabled={reduced || index === count - 1}
          onClick={() => move(playing ? "pause" : "play")}>{playing ? "Pause" : "Play"}</button>
        <button type="button" className="btn small ghost" disabled={index === count - 1} onClick={() => move(index + 1)}>Next</button>
        <button type="button" className="btn small ghost" onClick={() => move("reset")}>Reset</button>
        <select aria-label="Time per entry" disabled={reduced} value={seconds} onChange={(event) => setSeconds(Number(event.target.value))}>
          {[1, 3, 5, 10].map((n) => <option key={n} value={n}>{n} s</option>)}
        </select>
      </div>
      {reduced && <p className="muted">Reduced motion is on. Use Previous, Next or the slider to review entries.</p>}
      <article aria-live={playing ? "off" : "polite"} aria-atomic="true">
        <div><strong>{labels[row.kind]}</strong> · {row.who}</div>
        <time className="muted">{dateAndTime(row.ts)}</time>
        <p>{row.text}</p>
      </article>
    </section>
  );
}
