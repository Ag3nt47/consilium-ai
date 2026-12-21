import { useEffect, useLayoutEffect, useState, type CSSProperties, type ReactNode } from "react";

type EventIdentity = { id: string };
type RecentEvent = EventIdentity & { kind: string; ts: number };
type FreshArrival = { expires: number; presented: Set<string> };
const FRESH_MS = 1800;
const RECENT_DELIVERY_MS = 30_000;
const REVEAL_ACTIVE_MS = 1250;

/** Tracks real arrivals independently of which transcript rows are mounted. */
export function createCardArrivals() {
  const known = new Set<string>();
  const fresh = new Map<string, FreshArrival>();
  const openedAt = Date.now();
  function arrive(id: string) {
    if (known.has(id)) return;
    known.add(id);
    const now = performance.now();
    for (const [key, arrival] of fresh) {
      if (arrival.expires <= now) fresh.delete(key);
    }
    fresh.set(id, { expires: now + FRESH_MS, presented: new Set() });
  }
  return {
    remember(events: readonly EventIdentity[]) {
      for (const event of events) known.add(event.id);
    },
    arrive,
    receiveBatch(events: readonly RecentEvent[]) {
      const now = Date.now();
      const recent = Math.max(openedAt, now - RECENT_DELIVERY_MS);
      for (const event of events) {
        if (event.kind !== "seen" && event.ts >= recent && event.ts <= now + RECENT_DELIVERY_MS) {
          arrive(event.id);
        } else {
          known.add(event.id);
        }
      }
    },
    isFresh(id: string) {
      const arrival = fresh.get(id);
      return Boolean(arrival && arrival.expires > performance.now());
    },
    claim(id: string, surface: string) {
      const arrival = fresh.get(id);
      if (!arrival || arrival.expires <= performance.now() || arrival.presented.has(surface)) return false;
      arrival.presented.add(surface);
      return true;
    },
  };
}

export type CardArrivals = ReturnType<typeof createCardArrivals>;

export function RevealOnArrival({ arrivals, eventId, surface, enabled, activeDuration = REVEAL_ACTIVE_MS, readyToReveal, children }: {
  arrivals: CardArrivals;
  eventId: string;
  surface: string;
  enabled: boolean;
  activeDuration?: number;
  readyToReveal?: () => boolean;
  children: (active: boolean, waiting: boolean) => ReactNode;
}) {
  const [started, setStarted] = useState<{ arrivals: CardArrivals; eventId: string; surface: string; waiting: boolean } | null>(null);
  useLayoutEffect(() => {
    if (arrivals.claim(eventId, surface) && enabled) setStarted({ arrivals, eventId, surface, waiting: Boolean(readyToReveal) });
    if (!enabled) setStarted(null);
  }, [arrivals, eventId, surface, enabled, readyToReveal]);
  useEffect(() => {
    if (!started) return;
    if (started.waiting) {
      // Reserve the finished geometry while the transcript follows it. Two settled frames
      // keep an early scroll-anchoring adjustment from starting the entrance in mid-glide.
      let frame = 0;
      let settled = 0;
      const check = () => {
        settled = !readyToReveal || readyToReveal() ? settled + 1 : 0;
        if (settled >= 2) {
          setStarted(current => current === started ? { ...current, waiting: false } : current);
        } else {
          frame = requestAnimationFrame(check);
        }
      };
      frame = requestAnimationFrame(check);
      return () => cancelAnimationFrame(frame);
    }
    const timer = window.setTimeout(() => {
      setStarted((current) => current === started ? null : current);
    }, activeDuration);
    return () => window.clearTimeout(timer);
  }, [started, activeDuration, readyToReveal]);
  const arriving = enabled && started?.arrivals === arrivals && started.eventId === eventId && started.surface === surface;
  return children(arriving && !started.waiting, arriving && started.waiting);
}

export function nestedRevealStyle(index: number): CSSProperties {
  return { "--reveal-order": Math.min(index, 5) } as CSSProperties;
}

export function CardReveal({ children }: { children: ReactNode }) {
  return (
    <>
      <span className="reveal-decoration" aria-hidden="true">
        <span className="reveal-aperture"><span className="reveal-surface" /></span>
        <span className="reveal-anchor" />
        <span className="reveal-anchor reveal-anchor-opposite" />
      </span>
      <div className="reveal-content">{children}</div>
    </>
  );
}

export type CommandRevealState = "running" | "success" | "failed" | "denied" | "pending" | "unknown";

type CommandReport = { sender: string; kind: string; text: string };

export function commandRevealReceipt(event: CommandReport) {
  if (event.sender !== "human" || event.kind !== "message" || !event.text.startsWith("Ran command from ")) return null;
  const receipt = /\n\(command ref ([^\s#)]+)#(\d+)\)\s*$/.exec(event.text);
  if (!receipt) return null;
  const header = event.text.slice(0, event.text.indexOf("\n"));
  const report = /\((?:exit (-?\d+), (succeeded|failed)|(ended by a signal|stopped after \d+ minutes without finishing)), (\d+(?:\.\d+)?) s\):$/.exec(header);
  let outcome: "success" | "failed" | "unknown" = "unknown";
  if (report?.[1] === "0" && report[2] === "succeeded") outcome = "success";
  if (report?.[3] || (report?.[1] && Number(report[1]) !== 0 && report[2] === "failed")) outcome = "failed";
  return {
    key: `${receipt[1]}#${receipt[2]}`,
    eventId: receipt[1],
    blockIndex: Number(receipt[2]),
    outcome,
    exitCode: outcome !== "unknown" ? report?.[1] : undefined,
    elapsedSeconds: outcome !== "unknown" ? report?.[4] : undefined,
  } as const;
}

/** A completed receipt can also be a failure or timeout. Only its exit report establishes that. */
export function commandRevealOutcomes(events: readonly CommandReport[]) {
  const outcomes = new Map<string, "success" | "failed">();
  for (const event of events) {
    const receipt = commandRevealReceipt(event);
    if (receipt && receipt.outcome !== "unknown") outcomes.set(receipt.key, receipt.outcome);
  }
  return outcomes;
}
