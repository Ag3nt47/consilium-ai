import { useEffect, useRef, useState } from "react";
import { CARD_WRITING_STEP_MS, cardWritingFrames } from "./card-writing.mjs";

function reduceMotion(): boolean {
  return Boolean(window.matchMedia?.("(prefers-reduced-motion: reduce)").matches);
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
    const timer = window.setInterval(() => {
      at = Math.min(text.length, at + step);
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

function AnimatedCardWriting({ text, delay }: { text: string; delay: number }) {
  const [shown, setShown] = useState("");

  useEffect(() => {
    const motion = window.matchMedia?.("(prefers-reduced-motion: reduce)");
    if (motion?.matches) {
      setShown(text);
      return;
    }
    const frames = cardWritingFrames(text);
    let index = 0;
    let interval: number | undefined;
    let timeout: number | undefined;
    const stop = () => {
      window.clearTimeout(timeout);
      window.clearInterval(interval);
      motion?.removeEventListener("change", onMotionChange);
    };
    const onMotionChange = (preference: MediaQueryListEvent) => {
      if (!preference.matches) return;
      stop();
      setShown(text);
    };
    const start = () => {
      interval = window.setInterval(() => {
        setShown(frames[index++]);
        if (index === frames.length) stop();
      }, CARD_WRITING_STEP_MS);
    };

    motion?.addEventListener("change", onMotionChange);
    if (delay > 0) timeout = window.setTimeout(start, delay);
    else start();
    return stop;
  }, [text, delay]);

  return (
    <span className="card-writing">
      <span className="card-writing-reserve">{text}</span>
      <span className="card-writing-overlay" aria-hidden="true">{shown}</span>
    </span>
  );
}

/** The visual layer types over full text that reserves space and remains accessible. */
export function CardWriting({ text, enabled, delay = 0 }: { text: string; enabled: boolean; delay?: number }) {
  if (!enabled || !text || typeof window === "undefined" || reduceMotion()) return text;
  return <AnimatedCardWriting key={text} text={text} delay={delay} />;
}
