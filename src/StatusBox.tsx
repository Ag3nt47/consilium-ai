import { useEffect, useMemo, useState } from "react";
import { LiveProgress, LIVE_PROGRESS_BOX } from "./LiveProgress";
import { briefText, liveStatusBoxes, parseStatusBox, sparkPath, timerText, type StatusBlock, type StatusBox } from "./status-boxes.mjs";
import "./status-box.css";

// A box in a message has no route to the message box of its own; the dock lends it the app's.
let sayInMessageBox: ((text: string) => void) | null = null;

const STEP_MARK = { done: "✓", doing: "▸", todo: "·", failed: "✕" } as const;

function Block({ block, now, onSay }: { block: StatusBlock; now: number; onSay?: (text: string) => void }) {
  switch (block.type) {
    case "text":
      return <p className="status-box-text">{block.text}</p>;
    case "bar":
      return (
        <div className="status-box-bar">
          <div className="status-box-row">
            <span>{block.label}</span>
            <span className="status-box-value">{block.percent === null ? block.note : `${Math.floor(block.percent)}%`}</span>
          </div>
          <div className="live-progress-track" role="progressbar" aria-label={block.label || "Progress"} aria-valuemin={0} aria-valuemax={100}
            aria-valuenow={block.percent === null ? undefined : Math.floor(block.percent)} data-unknown={block.percent === null || undefined}>
            <span style={block.percent === null ? undefined : { transform: `scaleX(${block.percent / 100})` }} />
          </div>
          {block.percent !== null && block.note && <small>{block.note}</small>}
        </div>
      );
    case "timer":
      return (
        <div className="status-box-row status-box-timer">
          <span>{block.label || (block.endsAt === null ? "Running for" : "Time left")}</span>
          <span className="status-box-value">{timerText(block, now)}</span>
        </div>
      );
    case "steps":
      return (
        <ol className="status-box-steps">
          {block.items.map((item, index) => (
            <li key={index} data-state={item.state}><span aria-hidden="true">{STEP_MARK[item.state]}</span>{item.text}</li>
          ))}
        </ol>
      );
    case "stats":
      return (
        <dl className="status-box-stats">
          {block.items.map((item, index) => <div key={index}><dt>{item.label}</dt><dd>{item.value}</dd></div>)}
        </dl>
      );
    case "spark":
      return (
        <div className="status-box-spark">
          <div className="status-box-row">
            <span>{block.label}</span>
            <span className="status-box-value">{block.values[block.values.length - 1]}</span>
          </div>
          <svg viewBox="0 0 200 28" preserveAspectRatio="none" role="img" aria-label={`${block.label || "Values"}: ${block.values.join(", ")}`}>
            <path d={sparkPath(block.values, 200, 26)} transform="translate(0 1)" />
          </svg>
        </div>
      );
    case "buttons":
      return (
        <div className="status-box-buttons">
          {block.items.map((item, index) => (
            <button key={index} type="button" disabled={!onSay} title={`Puts this in your message box: ${item.say}`} onClick={() => onSay?.(item.say)}>
              {item.label}
            </button>
          ))}
        </div>
      );
  }
}

/** How long a box in the dock stays open after it appears or finishes, before it tucks itself away. */
const SETTLE_MS = 7_000;

/**
 * One box, drawn from its blocks. In the dock it opens when it appears, then folds to its heading so
 * it does not sit over the conversation; the mouse opens it again, and a click keeps it open or shut.
 */
export function StatusBoxView({ box, by, now, inline, onSay, onDismiss }: {
  box: StatusBox;
  by?: string;
  now: number;
  inline?: boolean;
  onSay?: (text: string) => void;
  onDismiss?: () => void;
}) {
  const [pinned, setPinned] = useState<boolean | null>(null);
  const [settled, setSettled] = useState(false);
  const [hovered, setHovered] = useState(false);
  useEffect(() => {
    if (inline) return;
    setSettled(false);
    const timer = window.setTimeout(() => setSettled(true), SETTLE_MS);
    return () => window.clearTimeout(timer);
  }, [inline, box.state]);
  const open = inline || (pinned ?? (!settled || hovered));
  return (
    <section className="live-progress status-box" data-open={open} data-state={box.state} data-inline={inline || undefined} aria-label={`Status: ${box.title}`}
      onPointerEnter={inline ? undefined : () => setHovered(true)} onPointerLeave={inline ? undefined : () => setHovered(false)}>
      <div className="status-box-head">
        <button type="button" className="live-progress-head" aria-expanded={open} disabled={inline}
          title={inline ? undefined : open ? "Fold to the heading" : "Keep open"} onClick={() => setPinned(!open)}>
          <span className="live-progress-dot" data-state={box.state === "done" ? "success" : box.state} aria-hidden="true" />
          <span className="live-progress-count">{box.title}</span>
          <span className="live-progress-brief">{briefText(box, now)}{by ? ` · ${by}` : ""}</span>
        </button>
        {onDismiss && <button type="button" className="status-box-hide" aria-label={`Hide ${box.title}`} title="Hide. It stays in its message." onClick={onDismiss}>×</button>}
      </div>
      {open && box.blocks.length > 0 && (
        <div className="status-box-body">
          {box.blocks.map((block, index) => <Block key={index} block={block} now={now} onSay={onSay} />)}
        </div>
      )}
    </section>
  );
}

function useNow(ticking: boolean) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!ticking) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 1_000);
    return () => window.clearInterval(timer);
  }, [ticking]);
  return now;
}

/** A `status` fence where it was written: the box as that message left it. */
export function StatusBoxCard({ source, at }: { source: string; at: number }) {
  const parsed = useMemo(() => parseStatusBox(source, at), [source, at]);
  const timed = parsed.ok && parsed.box.state === "running" && parsed.box.blocks.some((block) => block.type === "timer");
  const now = useNow(timed);
  if (!parsed.ok) return <div className="note note-error status-box-error">{parsed.error}</div>;
  if (parsed.box.close) return <div className="note status-box-closed">Closed the status box “{parsed.box.title}”.</div>;
  return <StatusBoxView box={parsed.box} now={now} inline onSay={(text) => sayInMessageBox?.(text)} />;
}

/**
 * The boxes that are live now, centred over the top of the chat: the ones AIs drew in this
 * conversation, and Consilium's own list of what is running.
 */
export function StatusDock({ events, nameOf, onSay }: {
  events: readonly { id: string; sender: string; kind: string; text: string; ts: number }[];
  nameOf: (sender: string) => string;
  onSay: (text: string) => void;
}) {
  const [hidden, setHidden] = useState<readonly string[]>([]);
  // Boxes leave by the clock as well as by a new message.
  const [sweep, setSweep] = useState(0);
  const boxes = useMemo(
    () => liveStatusBoxes(events, Date.now(), nameOf).filter((live) => !hidden.includes(`${live.key}@${live.at}`)),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [events, hidden, sweep],
  );
  const now = useNow(boxes.length > 0);
  useEffect(() => {
    sayInMessageBox = onSay;
    return () => { sayInMessageBox = null; };
  });
  useEffect(() => {
    if (!boxes.length) return;
    const timer = window.setInterval(() => setSweep((count) => count + 1), 5_000);
    return () => window.clearInterval(timer);
  }, [boxes.length]);
  return (
    <div className="status-dock">
      {boxes.map((live) => (
        <StatusBoxView key={live.key} box={live.box} by={live.by} now={now} onSay={onSay}
          onDismiss={() => setHidden((keys) => [...keys, `${live.key}@${live.at}`])} />
      ))}
      {LIVE_PROGRESS_BOX && <LiveProgress />}
    </div>
  );
}
