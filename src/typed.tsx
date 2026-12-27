import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { CARD_WRITING_STEP_MS, advanceCardWriting, commonWritingPrefix, writingStepsDue } from "./card-writing.mjs";

function reduceMotion(): boolean {
  return typeof window !== "undefined" && Boolean(window.matchMedia?.("(prefers-reduced-motion: reduce)").matches);
}

/**
 * Text that types itself out when it changes. Only the part after what's already on screen is typed,
 * so "Claude: Reading · a.ts" → "Claude: Reading · b.ts" retypes just the file name. Each change finishes
 * within about two thirds of a second, so fast-changing activity never falls behind. With `enabled` off
 * or reduced motion, the text simply changes.
 */
export function TypedText({ text, enabled }: { text: string; enabled: boolean }) {
  const [shown, setShown] = useState("");
  const shownRef = useRef("");
  const initialRef = useRef(true);

  useEffect(() => {
    if (!enabled || reduceMotion()) {
      shownRef.current = text;
      setShown(text);
      return;
    }
    const from = shownRef.current;
    let common = 0;
    if (!initialRef.current) {
      while (common < from.length && common < text.length && from[common] === text[common]) common++;
    }
    initialRef.current = false;

    const remaining = text.length - common;
    if (remaining <= 0) {
      shownRef.current = text;
      setShown(text);
      return;
    }
    // ~18 frames at most: a long line types in big steps, a short one character by character.
    const step = Math.max(1, Math.ceil(remaining / 18));
    let at = common;
    shownRef.current = text.slice(0, at);
    setShown(shownRef.current);
    // A busy window runs this timer late and drops the turns it missed. Each turn therefore
    // types every frame that is due by the clock, so the line still finishes on time.
    let due = performance.now() + 35;
    const timer = window.setInterval(() => {
      const frames = writingStepsDue(due, performance.now(), 35);
      due += frames * 35;
      at = Math.min(text.length, at + step * frames);
      shownRef.current = text.slice(0, at);
      setShown(shownRef.current);
      if (at >= text.length) window.clearInterval(timer);
    }, 35); // 35 ms a frame: slowed by another 10%, as requested.
    return () => {
      window.clearInterval(timer);
    };
  }, [text, enabled]);
  return <span className={enabled ? "typed" : undefined}>{enabled ? shown : text}</span>;
}

/** The delay belongs to the card's first reveal. Streaming updates only advance its target. */
export function useCardTyping(text: string, enabled: boolean, delay: number) {
  const [shown, setShown] = useState(enabled ? "" : text);
  const visible = useRef(shown);
  const target = useRef(text);
  const deadline = useRef<number | null>(null);
  const timer = useRef<number | undefined>(undefined);
  // When the next frame of the 31 ms cadence is due, so a late timer can draw what it missed.
  const due = useRef(0);

  function paint(value: string) {
    visible.current = value;
    setShown(value);
  }

  function stop() {
    window.clearTimeout(timer.current);
    timer.current = undefined;
  }

  useLayoutEffect(() => {
    target.current = text;
    if (!enabled || reduceMotion()) {
      stop();
      deadline.current = null;
      paint(text);
      return;
    }
    if (deadline.current === null) {
      deadline.current = performance.now() + delay;
      paint("");
    } else if (!text.startsWith(visible.current)) {
      paint(commonWritingPrefix(visible.current, text));
    }
    // Don't cancel a pending frame as tokens arrive faster than its cadence.
    if (timer.current !== undefined || visible.current === text) return;
    // The writing keeps to the clock. On a window too busy to run every 31 ms timer, a late
    // frame draws all the characters due by then; taking one timer for each frame made the text
    // outlast its card's reveal, which then replaced the half-written text with the whole.
    const tick = () => {
      timer.current = undefined;
      const now = performance.now();
      const next = advanceCardWriting(visible.current, target.current, due.current, now);
      due.current = next.dueAt;
      paint(next.shown);
      if (visible.current !== target.current) timer.current = window.setTimeout(tick, Math.max(0, due.current - now));
    };
    const wait = Math.max(CARD_WRITING_STEP_MS, deadline.current - performance.now());
    due.current = performance.now() + wait;
    timer.current = window.setTimeout(tick, wait);
  }, [text, enabled, delay]);

  useLayoutEffect(() => {
    const motion = window.matchMedia?.("(prefers-reduced-motion: reduce)");
    const onMotionChange = (preference: MediaQueryListEvent) => {
      if (!preference.matches) return;
      stop();
      paint(target.current);
    };
    motion?.addEventListener("change", onMotionChange);
    return () => {
      stop();
      motion?.removeEventListener("change", onMotionChange);
    };
  }, []);

  return enabled && !reduceMotion() ? shown : text;
}

/** Keep the complete content in the layout and expose only the written prefix visually. */
export function CardWritingView({ full, visible, cursor = false }: { full: ReactNode; visible: ReactNode; cursor?: boolean }) {
  return (
    <span className="card-writing">
      <span className="card-writing-reserve">{full}</span>
      <span className="card-writing-overlay" aria-hidden="true">{visible}{cursor && <span className="card-writing-cursor">█</span>}</span>
    </span>
  );
}

/** The visual layer types over full text that reserves space and remains accessible. */
export function CardWriting({ text, enabled, delay = 0, cursor = false }: { text: string; enabled: boolean; delay?: number; cursor?: boolean }) {
  const shown = useCardTyping(text, enabled, delay);
  if (!enabled || !text || typeof window === "undefined" || reduceMotion()) return text;
  return <CardWritingView full={text} visible={shown} cursor={cursor && shown !== text} />;
}
