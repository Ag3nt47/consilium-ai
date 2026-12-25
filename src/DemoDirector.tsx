// Plays the demo by itself: a full-screen card to open, the scripted job arriving beat by beat
// with the pinned card's own buttons pressed as it goes, and a full-screen card to close.
// It presses the same buttons a person would, so what it shows is what the app does.
import { useEffect, useRef, useState } from "react";
import { closeDemo, DEMO_TOUR, IN_SHELL } from "./demo-guard.mjs";
import { ANIME_DEMO } from "./demo-anime-script";
import type { TourCard } from "./demo-tour";
import { TREX_DEMO } from "./demo-trex-script";
import { soundOut } from "./sound-out";
import "./demo-director.css";

type Live = { next(): unknown; activity(agent: string, label: string, detail?: string, kind?: string): void };
type Phase = "intro" | "playing" | "outro";
const query = new URLSearchParams(window.location.search);
/** ?auto=1 starts without a click, for recording. Sound then needs no click either: none is heard. */
const AUTO = query.get("auto") === "1";
/** &whole=0 leaves out the finished work shown by itself, for a recording that uses the exported file there. */
const WHOLE = !(AUTO && query.get("whole") === "0");
const demo = DEMO_TOUR === "anime" ? ANIME_DEMO : TREX_DEMO;
const hooks = window as unknown as { __consiliumDemo?: Live; __demoLog?: object[]; __consiliumSoundLog?: object[]; __demoDone?: boolean };
if (AUTO) { hooks.__demoLog = []; hooks.__consiliumSoundLog = []; }
const mark = (id: string) => hooks.__demoLog?.push({ at: performance.now(), id });

function Card({ card, closing, children }: { card: TourCard; closing: boolean; children?: React.ReactNode }) {
  return (
    <div className="demo-card-backdrop" data-closing={closing || undefined} role="dialog" aria-modal="true" aria-label={card.title}>
      <div className="demo-card-sweep" aria-hidden="true" />
      <div className="demo-card">
        <i className="demo-corner tl" /><i className="demo-corner tr" /><i className="demo-corner bl" /><i className="demo-corner br" />
        <div className="demo-card-tag">CONSILIUM // DEMO</div>
        <h1>{card.title}</h1>
        <p className="demo-card-kicker">{card.kicker}</p>
        <ul>{card.lines.map((line, index) => <li key={index} style={{ animationDelay: `${1.25 + index * 0.45}s` }}>{line}</li>)}</ul>
        <div className="demo-card-actions" style={{ animationDelay: `${1.4 + card.lines.length * 0.45}s` }}>{children}</div>
      </div>
    </div>
  );
}

export function DemoDirector() {
  const [phase, setPhase] = useState<Phase>("intro");
  const [closing, setClosing] = useState(false);
  const [caption, setCaption] = useState("");
  const [ring, setRing] = useState<{ left: number; top: number; width: number; height: number } | null>(null);
  const alive = useRef(true);
  const started = useRef(false);
  // After the tour the person may look around: Escape then closes whatever they opened, not the demo.
  const looking = useRef(false);

  useEffect(() => {
    alive.current = true;
    const leave = (event: KeyboardEvent) => { if (event.key === "Escape" && IN_SHELL && !looking.current && !event.defaultPrevented) closeDemo(); };
    window.addEventListener("keydown", leave);
    return () => { alive.current = false; window.removeEventListener("keydown", leave); };
  }, []);

  const start = () => {
    if (started.current) return;
    started.current = true;
    // This click is what lets the page make sound later on.
    if (!AUTO) try { soundOut(); } catch { /* no sound on this computer: the demo still plays */ }
    void run();
  };

  useEffect(() => {
    if (!AUTO) return;
    mark("intro");
    const timer = window.setTimeout(start, demo.intro.voice * 1000);
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const run = async () => {
    const wait = (seconds: number) => new Promise<void>((resolve) => window.setTimeout(resolve, seconds * 1000));
    const live = hooks.__consiliumDemo;
    const script = demo.script();
    const stage = () => document.querySelector<HTMLElement>(".genui-stage");
    const show = (element: Element | null | undefined) => {
      if (!element) return setRing(null);
      const box = element.getBoundingClientRect();
      setRing({ left: box.left - 4, top: box.top - 4, width: box.width + 8, height: box.height + 8 });
    };
    const button = (label: string) => [...(stage()?.querySelectorAll<HTMLButtonElement>("button") ?? [])].find((item) => item.textContent?.trim().toLowerCase() === label.toLowerCase());
    const press = async (label: string) => {
      const target = button(label);
      if (!target) return;
      show(target);
      await wait(0.35);
      target.click();
      await wait(0.35);
      setRing(null);
    };
    /** Pins a card by its own Pin button. A card that arrives while nothing is pinned pins itself; this one takes that place. */
    const keep = async (id: string) => {
      const find = () => [...document.querySelectorAll<HTMLButtonElement>(`.msg .genui-card[data-genui-id="${id}"] .genui-pin`)].pop();
      for (let tries = 0; tries < 20 && !find() && alive.current; tries += 1) await wait(0.3);
      const pin = find();
      pin?.scrollIntoView({ block: "center" });
      show(pin);
      await wait(0.6);
      pin?.click();
      setRing(null);
      await wait(1.5);
    };
    const type = async (text: string) => {
      const box = document.querySelector<HTMLTextAreaElement>('textarea[placeholder^="Message the council"]');
      const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set;
      if (!box || !set) return;
      const write = (value: string) => { set.call(box, value); box.dispatchEvent(new Event("input", { bubbles: true })); };
      for (let at = 3; at < text.length + 3 && alive.current; at += 3) { write(text.slice(0, at)); await wait(0.03); }
      await wait(0.7);
      write("");
    };

    setClosing(true);
    await wait(0.9);
    setPhase("playing");
    setClosing(false);
    await wait(0.6);

    for (const beat of demo.tour) {
      if (!alive.current) return;
      const began = performance.now();
      const line = script[beat.line];
      mark(beat.id);
      setCaption(beat.say);
      if (beat.type) await type(line.text);
      else { live?.activity(line.sender, "Working", "", "working"); await wait(1.6); }
      live?.next();
      await wait(2.4);
      if (beat.pin) await keep(beat.pin);
      // Where the buttons make sound, or have words of their own, the beat's words are let finish first.
      if (beat.listen) { const left = beat.voice + 0.5 - (performance.now() - began) / 1000; if (left > 0) await wait(left); }
      for (const [index, step] of (beat.presses ?? []).entries()) {
        if (!alive.current) return;
        if (step.whole && !WHOLE) continue;
        if (step.say) { mark(`${beat.id}-${index}`); setCaption(step.say); }
        if (step.whole) setCaption("");
        if (step.pin) await keep(step.pin);
        if (step.press) await press(step.press);
        await wait(Math.max(step.seconds, (step.voice ?? 0) + 0.3));
      }
      for (const label of beat.point ?? []) { show(button(label)); await wait(1.6); }
      setRing(null);
      // Never ahead of the words: the beat lasts at least as long as they take to say.
      const left = beat.voice + 0.9 - (performance.now() - began) / 1000;
      if (left > 0) await wait(left);
    }
    if (!alive.current) return;
    setCaption("");
    await wait(0.8);
    mark("outro");
    setPhase("outro");
    if (AUTO) { await wait(demo.outro.voice + 2); hooks.__demoDone = true; }
  };

  return (
    <>
      {phase === "intro" && (
        <Card card={demo.intro} closing={closing}>
          {!AUTO && <button type="button" className="demo-card-go" autoFocus onClick={start}>▶ Start the demo</button>}
          {IN_SHELL && <button type="button" onClick={closeDemo}>Back to Consilium</button>}
        </Card>
      )}
      {phase === "outro" && (
        <Card card={demo.outro} closing={false}>
          {!AUTO && <button type="button" className="demo-card-go" onClick={() => window.location.reload()}>↻ Play it again</button>}
          {!AUTO && <button type="button" onClick={() => { looking.current = true; setPhase("playing"); }}>Look around</button>}
          {IN_SHELL && <button type="button" onClick={closeDemo}>Back to Consilium</button>}
        </Card>
      )}
      {phase === "playing" && caption && <div className="demo-caption" role="status">{caption}</div>}
      {phase === "playing" && ring && <div className="demo-ring" style={ring} aria-hidden="true" />}
      {phase === "playing" && IN_SHELL && <button type="button" className="demo-exit" onClick={closeDemo}>Exit demo</button>}
    </>
  );
}
