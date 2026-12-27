import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { api, IN_APP, type ChatEvent } from "./api";
import { commandRevealReceipt } from "./CardReveal";
import { fencedBlocks } from "./commands";
import { demoData } from "./demo-data";
import { followMessages } from "./progress-lines.mjs";
import { describeCommand, estimate, isVisible, liveProgress, statusText } from "./live-progress.mjs";
import "./live-progress.css";

if (!IN_APP && demoData()?.demoProgress) {
  localStorage.setItem("consilium.live-progress.collapsed", new URLSearchParams(location.search).get("open") === "1" ? "0" : "1");
  const now = Date.now();
  liveProgress.post({ id: "demo:build", title: "npm run app:build", percent: 72, startedAt: now - 1_542_857 });
  liveProgress.post({ id: "demo:checks", title: "image-service: GitHub checks", detail: "main @9a2f1b0", startedAt: now - 200_000 });
  liveProgress.post({ id: "demo:timer", title: "Usage limit resets", startedAt: now - 1_800_000, endsAt: now + 1_500_000 });
}

/**
 * Whether Consilium draws its own list of running work (command boxes, checks, downloads, builds)
 * over the chat, in the status dock (see StatusBox.tsx). Off at the owner's request until the
 * windows AIs make are good enough to carry it: the progress starter window shows the same list.
 */
export const LIVE_PROGRESS_BOX: boolean = false;
/**
 * Whether Consilium keeps that list at all. It stays on with the box off, because a window an AI
 * makes reads it through the window bridge's `running` topic (see window-bridge.mjs).
 */
export const LIVE_PROGRESS_FEEDS: boolean = true;

const COLLAPSED_KEY = "consilium.live-progress.collapsed";
const POLL_MS = 3_000;
/** A receipt normally lands within a second of the command ending. */
const RECEIPT_WAIT_MS = 10_000;

function savedCollapsed() {
  try { return localStorage.getItem(COLLAPSED_KEY) !== "0"; } catch { return true; }
}

/**
 * Posts every command box running on this computer. The engine reports only the running keys, so a
 * command already running at the first poll has an unknown start and shows no time.
 */
export function useCommandProgress(events: readonly ChatEvent[]) {
  const latest = useRef(events);
  useEffect(() => { latest.current = events; }, [events]);
  useEffect(() => {
    if (!IN_APP || !LIVE_PROGRESS_FEEDS) return;
    let live = true;
    let first = true;
    const running = new Set<string>();
    const ending = new Map<string, number>();
    const poll = async () => {
      let keys: string[];
      try { keys = await api.runningCommands(); } catch { return; }
      if (!live) return;
      const now = new Set(keys);
      for (const key of now) {
        ending.delete(key);
        if (running.has(key)) continue;
        running.add(key);
        const split = key.lastIndexOf("#");
        const event = latest.current.find((candidate) => candidate.id === key.slice(0, split));
        const fence = event && fencedBlocks(event.text)[Number(key.slice(split + 1))];
        const command = fence ? describeCommand(fence.code) : null;
        liveProgress.post({
          id: `command:${key}`,
          title: command?.title ?? "Command in another chat",
          historyKey: command?.repeats ? `command:${command.line}` : undefined,
          startedAt: first ? null : undefined,
          showAfterMs: 4_000,
        });
      }
      first = false;
      for (const key of running) {
        if (now.has(key)) continue;
        running.delete(key);
        ending.set(key, Date.now());
      }
      for (const [key, since] of ending) {
        let receipt: ReturnType<typeof commandRevealReceipt> = null;
        for (let index = latest.current.length - 1; index >= 0 && !receipt; index--) {
          const found = commandRevealReceipt(latest.current[index]);
          if (found?.key === key) receipt = found;
        }
        if (!receipt && Date.now() - since < RECEIPT_WAIT_MS) continue;
        ending.delete(key);
        const outcome = receipt && receipt.outcome !== "unknown" ? receipt.outcome : "ended";
        const seconds = Number(receipt?.elapsedSeconds);
        liveProgress.finish(`command:${key}`, outcome, seconds > 0 ? { elapsedMs: seconds * 1000 } : undefined);
      }
    };
    void poll();
    const timer = window.setInterval(() => void poll(), POLL_MS);
    return () => { live = false; window.clearInterval(timer); };
  }, []);
}

/** Posts what `PROGRESS:` lines in the open chat report. */
export function useMessageProgress(conversation: string | null, events: readonly ChatEvent[], nameOf: (sender: string) => string) {
  const follower = useRef<ReturnType<typeof followMessages> | null>(null);
  const names = useRef(nameOf);
  names.current = nameOf;
  useEffect(() => {
    if (!LIVE_PROGRESS_FEEDS) return;
    const following = followMessages(liveProgress);
    follower.current = following;
    return () => following.stop();
  }, [conversation]);
  useEffect(() => { follower.current?.update(events, names.current); }, [conversation, events]);
}

/** Consilium's own box in the status dock: what is running, how far it is and about how long is left. */
export function LiveProgress() {
  const items = useSyncExternalStore(liveProgress.subscribe, liveProgress.getSnapshot);
  const [now, setNow] = useState(() => Date.now());
  const [collapsed, setCollapsed] = useState(savedCollapsed);
  const active = items.length > 0;
  useEffect(() => {
    if (!active) return;
    setNow(Date.now());
    const timer = window.setInterval(() => { liveProgress.sweep(); setNow(Date.now()); }, 1_000);
    return () => window.clearInterval(timer);
  }, [active]);

  // An item posted since the last tick is newer than `now`.
  const at = items.reduce((latest, item) => Math.max(latest, item.updatedAt), now);
  const shown = items.filter((item) => isVisible(item, at));
  const finished = shown.filter((item) => item.state !== "running");
  const running = shown.length - finished.length;
  const failed = finished.filter((item) => item.state === "failed").length;
  const heading = [failed && `${failed} failed`, running && `${running} running`].filter(Boolean).join(", ") || "Finished";
  // The pill has room for one item: the newest failure, else the first with a known percentage.
  const brief = [...finished].reverse().find((item) => item.state === "failed")
    ?? shown.find((item) => item.state === "running" && estimate(item, at).percent !== null) ?? shown[0];
  const toggle = () => {
    setCollapsed(!collapsed);
    try { localStorage.setItem(COLLAPSED_KEY, collapsed ? "0" : "1"); } catch { /* It applies until the restart. */ }
  };

  return (
    <>
      <div className="live-progress-announcer" role="status">
        {finished.map((item) => `${item.title}: ${statusText(item, at)}`).join(". ")}
      </div>
      {shown.length > 0 && (
        <section className="live-progress" data-open={!collapsed} aria-label="Running now">
          <button type="button" className="live-progress-head" aria-expanded={!collapsed} onClick={toggle}>
            <span className="live-progress-dot" data-state={failed ? "failed" : running ? "running" : "success"} aria-hidden="true" />
            <span className="live-progress-count">{heading}</span>
            {collapsed && <span className="live-progress-brief" title={brief.title}>{statusText(brief, at)}</span>}
            <span className="live-progress-chevron" aria-hidden="true">{collapsed ? "▾" : "▴"}</span>
          </button>
          {!collapsed && (
            <ul>
              {shown.map((item) => {
                const { percent } = estimate(item, at);
                const status = statusText(item, at);
                return (
                  <li key={item.id} data-state={item.state}>
                    <div className="live-progress-title">
                      <span title={item.title}>{item.title}</span>
                      <button type="button" aria-label={`Hide ${item.title}`} title="Hide. The work carries on."
                        onClick={() => liveProgress.dismiss(item.id)}>×</button>
                    </div>
                    {item.state === "running" && (
                      <div className="live-progress-track" role="progressbar" aria-label={item.title} aria-valuemin={0} aria-valuemax={100}
                        aria-valuenow={percent === null ? undefined : Math.floor(percent)} aria-valuetext={status}
                        data-unknown={percent === null || undefined}>
                        <span style={percent === null ? undefined : { transform: `scaleX(${percent / 100})` }} />
                      </div>
                    )}
                    <small>{status}{item.detail ? ` · ${item.detail}` : ""}</small>
                  </li>
                );
              })}
            </ul>
          )}
        </section>
      )}
    </>
  );
}
