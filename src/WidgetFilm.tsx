import { useEffect, useMemo, useRef, useState, type MutableRefObject } from "react";
import { shotAt, shotStarts } from "./film-plan.mjs";
import { prepareSurfaces } from "./model-surfaces";
import type { FilmStage } from "./film-stage";
import { parseWidget, type FilmData, type filmCast, type ModelData } from "./genui.mjs";
import { scheduleFilm } from "./model-audio.mjs";
import { soundOut } from "./sound-out";
import { canEncode, encodeVideo, recordScreen, VIDEO_STOPPED } from "./video-encode";
import { VIDEO_SIZES, type VideoSize } from "./video-sizes";

/** What a film can be saved as, made when asked for and as the card shows it: sketch or finished, with or without words. */
export interface FilmExports {
  /** The whole film with its sound, as one video. */
  video(size: VideoSize, progress: (done: number, of: number) => void): Promise<{ blob: Blob; extension: string }>;
  /** The moment the card is at, as a PNG picture. */
  still(size: VideoSize): Promise<Blob>;
}

interface Rig { show(): void; play(on: boolean): void; board(): void }

const clock = (seconds: number) => `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, "0")}`;

/**
 * A film drawn from a film widget: its shots in order, played, scrubbed, seen as a storyboard,
 * or saved as one video. The characters and sets are the conversation's own model cards. Like a
 * model, it holds a graphics context only while the card is on screen.
 */
export default function WidgetFilm({ data, members, exports }: {
  data: FilmData;
  /** The cast as the conversation has it now: each model card's source, or why it is not there. */
  members: ReturnType<typeof filmCast>;
  exports: MutableRefObject<FilmExports | null>;
}) {
  const card = useRef<HTMLDivElement>(null);
  const host = useRef<HTMLDivElement>(null);
  const rig = useRef<Rig | null>(null);
  const [visible, setVisible] = useState(false);
  const inView = useRef(false);
  const making = useRef(false);
  const [error, setError] = useState<string | null>(null);
  const [ready, setReady] = useState(false);
  const [time, setTime] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [sketch, setSketch] = useState(data.sketch);
  const [words, setWords] = useState(true);
  const [sound, setSound] = useState(true);
  const [board, setBoard] = useState<string[] | null>(null);
  // A newer version of the card says for itself whether it is a sketch.
  useEffect(() => { setSketch(data.sketch); }, [data]);
  /** Where the film is. Null until it is first played or moved: the card then shows a moment that is worth looking at. */
  const at = useRef<number | null>(null);
  const wanted = useRef({ sketch, words, sound });
  wanted.current = { sketch, words, sound };

  // The cast is checked again here, once for each version of it: a card is never drawn unchecked.
  const sources = members.map((member) => member.source).join("\u0000");
  const cast = useMemo(() => {
    const models = new Map<string, ModelData>();
    for (const member of members) {
      const parsed = member.source ? parseWidget(member.source) : null;
      if (parsed?.ok && parsed.widget.type === "model" && parsed.widget.data) models.set(member.id, parsed.widget.data as ModelData);
    }
    return models;
    // The members are a new list on every message; their sources change only when a card does.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sources]);
  const missing = members.filter((member) => !cast.has(member.id));
  const starts = useMemo(() => shotStarts(data), [data]);

  useEffect(() => {
    // The whole card is watched, not the picture: the picture is put away while the storyboard is up.
    const element = card.current;
    if (!element) return;
    const observer = new IntersectionObserver(([entry]) => {
      inView.current = entry.isIntersecting;
      if (entry.isIntersecting || !making.current) setVisible(entry.isIntersecting);
    }, { rootMargin: "200px" });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    const element = host.current;
    if (!element || !visible) return;
    let disposed = false;
    const cleanups: Array<() => void> = [];
    setError(null);
    void (async () => {
      try {
        const [THREE, { createFilmStage }] = await Promise.all([import("three"), import("./film-stage")]);
        if (!disposed && !element.firstChild) element.textContent = "Painting…";
        const surfaces = await prepareSurfaces(cast.values(), () => !disposed);
        if (disposed) return;
        const stage: FilmStage = createFilmStage(THREE, data, cast, surfaces);
        cleanups.push(() => stage.dispose(), () => element.replaceChildren());
        element.replaceChildren(stage.canvas);

        let frame = 0, last = 0, on = false, busy = false, told = -1;
        // Like the model card: a page that keeps a list under this name is told what is heard and when.
        const noted = (kind: string, name = "") => {
          (window as unknown as { __consiliumSoundLog?: object[] }).__consiliumSoundLog?.push({ at: performance.now(), kind, name });
        };
        let bus: GainNode | null = null;
        const hush = () => { if (bus) { bus.disconnect(); bus = null; noted("film-off"); } };
        const sing = () => {
          hush();
          if (!on || !wanted.current.sound) return;
          const audio = soundOut();
          bus = audio.createGain();
          bus.gain.value = 0.8;
          bus.connect(audio.destination);
          noted("film-on", String(Math.round((at.current ?? 0) * 1000) / 1000));
          scheduleFilm(audio, bus, data, audio.currentTime + 0.05, at.current ?? 0);
        };
        const moment = () => at.current ?? data.shots[0].seconds * 0.6;
        const draw = () => stage.draw(moment(), wanted.current);
        const size = () => {
          const ratio = Math.min(window.devicePixelRatio || 1, 2), width = Math.max(160, Math.min(1920, Math.round(element.clientWidth * ratio)));
          stage.size(width, Math.round((width * 9) / 16));
        };
        const stop = () => { on = false; last = 0; hush(); setPlaying(false); setTime(at.current ?? 0); };
        const tick = (now: number) => {
          frame = 0;
          if (!on || busy) return;
          at.current = (at.current ?? 0) + (last ? Math.min(0.5, (now - last) / 1000) : 0);
          last = now;
          if (at.current >= data.seconds) { at.current = null; stop(); return draw(); }
          draw();
          // The page's own numbers move four times a second; the picture moves on every frame.
          if (Math.floor(at.current * 4) !== told) { told = Math.floor(at.current * 4); setTime(at.current); }
          frame = requestAnimationFrame(tick);
        };
        const resized = new ResizeObserver(() => { if (!busy) { size(); draw(); } });
        resized.observe(element);
        cleanups.push(() => resized.disconnect(), () => cancelAnimationFrame(frame), hush);
        size();
        draw();
        setReady(true);
        cleanups.push(() => { rig.current = null; exports.current = null; setReady(false); setPlaying(false); });

        rig.current = {
          show: () => { if (!busy) { if (on) sing(); draw(); } },
          play: (go) => {
            if (busy || go === on) return;
            if (!go) return stop();
            if (at.current === null || at.current >= data.seconds - 0.02) at.current = 0;
            on = true; last = 0; told = -1;
            setPlaying(true);
            sing();
            frame = requestAnimationFrame(tick);
          },
          // One still of each shot, at the moment most of it is seen.
          board: () => {
            const pictures: string[] = [];
            const next = () => {
              if (disposed || busy) return;
              const index = pictures.length, shot = data.shots[index];
              if (!shot) { size(); draw(); return setBoard(pictures); }
              stage.size(480, 270);
              stage.draw(starts[index] + shot.seconds * 0.6, { ...wanted.current, words: false });
              pictures.push(stage.canvas.toDataURL("image/jpeg", 0.86));
              setBoard([...pictures]);
              window.setTimeout(next, 0);
            };
            next();
          },
        };

        /** Makes something at a size of its own, with the card held still meanwhile. */
        const aside = async <T,>(wide: VideoSize, make: () => Promise<T>): Promise<T> => {
          stop();
          busy = making.current = true;
          const [width, height] = VIDEO_SIZES[wide];
          stage.size(width, height);
          try { return await make(); } finally {
            busy = making.current = false;
            if (!disposed) { size(); draw(); if (!inView.current) setVisible(false); }
          }
        };
        exports.current = {
          still: (wide) => aside(wide, async () => {
            draw();
            const picture = await new Promise<Blob | null>((resolve) => stage.canvas.toBlob(resolve, "image/png"));
            if (!picture) throw new Error("That picture could not be made.");
            return picture;
          }),
          video: (wide, progress) => aside(wide, async () => {
            const look = { ...wanted.current };
            if (await canEncode(wide)) {
              return encodeVideo({
                canvas: stage.canvas, size: wide, seconds: data.seconds, progress, alive: () => !disposed,
                frame: (now) => stage.draw(now, look), sound: (context, level) => scheduleFilm(context, level, data, 0),
              });
            }
            // An engine that cannot encode by itself: the film is played once and recorded as it plays.
            const audio = soundOut(), tap = audio.createMediaStreamDestination(), line = audio.createGain();
            line.gain.value = 0.8;
            line.connect(tap);
            try {
              return await recordScreen(stage.canvas, tap.stream, wide, () => new Promise<void>((resolve, reject) => {
                const begun = performance.now();
                scheduleFilm(audio, line, data, audio.currentTime + 0.05);
                const step = () => {
                  const now = (performance.now() - begun) / 1000;
                  if (disposed) return reject(new Error(VIDEO_STOPPED));
                  stage.draw(Math.min(now, data.seconds), look);
                  progress(Math.min(now, data.seconds), data.seconds);
                  if (now >= data.seconds) return resolve();
                  requestAnimationFrame(step);
                };
                step();
              }));
            } finally { line.disconnect(); }
          }),
        };
        if (disposed) for (const cleanup of cleanups.splice(0).reverse()) cleanup();
      } catch (reason) {
        if (!disposed) setError(reason instanceof Error ? reason.message : "This film could not be drawn.");
      }
    })();
    return () => { disposed = true; for (const cleanup of cleanups.splice(0).reverse()) cleanup(); };
  }, [data, cast, exports, visible, starts]);

  useEffect(() => { rig.current?.show(); }, [sketch, words, sound]);
  // A storyboard is of one look and one cast: when either changes, it is drawn again.
  const showingBoard = board !== null;
  useEffect(() => { if (showingBoard && ready) rig.current?.board(); }, [sketch, ready, showingBoard]);

  const go = (to: number) => { at.current = Math.max(0, Math.min(data.seconds, to)); setTime(at.current); rig.current?.show(); };
  /** A shot is opened once it is fully there: after the dissolve or wipe that brings it in. */
  const open = (index: number) => { const shot = data.shots[index]; setBoard(null); go(starts[index] + (shot.cut === "cut" ? 0.001 : shot.cutSeconds)); };
  const now = shotAt(data, time);
  return (
    <div ref={card} className="genui-film">
      <div ref={host} className="genui-film-view" role="img" hidden={showingBoard}
        aria-label={`Film of ${data.shots.length} shots, ${Math.round(data.seconds)} seconds. Shot ${(now?.index ?? 0) + 1}: ${now?.shot.title ?? ""}`} />
      {showingBoard && (
        <ol className="genui-film-board" aria-label="Storyboard">
          {data.shots.map((shot, index) => (
            <li key={shot.id}>
              <button type="button" onClick={() => open(index)} aria-label={`Go to shot ${index + 1}: ${shot.title}`}>
                {board[index] ? <img src={board[index]} alt="" /> : <span className="genui-film-blank" />}
              </button>
              <b>{index + 1}. {shot.title}</b><small>{shot.seconds} s</small>
              {(shot.note || shot.say.length > 0) && <p>{shot.note || shot.say.map((line) => line.text).join(" ")}</p>}
            </li>
          ))}
        </ol>
      )}
      {error && <div className="genui-error" role="alert">{error}</div>}
      {missing.length > 0 && <div className="genui-note" role="note">Not in the picture: {missing.map((member) => `${member.name}. ${member.reason || "Its card could not be drawn."}`).join(" ")}</div>}
      <div className="genui-film-strip" role="group" aria-label="Shots">
        {data.shots.map((shot, index) => (
          <button key={shot.id} type="button" style={{ flexGrow: shot.seconds }} aria-pressed={now?.index === index} title={`${index + 1}. ${shot.title}`} aria-label={`Shot ${index + 1}: ${shot.title}`}
            onClick={() => open(index)}>{index + 1}</button>
        ))}
      </div>
      <div className="genui-model-row" role="group" aria-label="Film">
        <button type="button" className="btn small-btn" disabled={!ready} aria-label={playing ? "Pause" : "Play"}
          onClick={() => { setBoard(null); rig.current?.play(!playing); }}>{playing ? "❚❚ Pause" : "▶ Play"}</button>
        <input type="range" className="genui-film-time" aria-label="Time" min={0} max={data.seconds} step={0.05} value={time} disabled={!ready}
          onChange={(event) => { setBoard(null); go(Number(event.target.value)); }} />
        <span className="genui-model-facts">{clock(time)} / {clock(data.seconds)}</span>
      </div>
      <div className="genui-model-row" role="group" aria-label="View">
        <button type="button" className="btn small-btn" disabled={!ready} aria-pressed={showingBoard} data-chat-hint="Every shot as a still picture, in order."
          onClick={() => { rig.current?.play(false); setBoard(showingBoard ? null : []); }}>Storyboard</button>
        <button type="button" className="btn small-btn" aria-pressed={sketch} data-chat-hint="Draw it as a pencil sketch, to judge the shots and the timing before the look."
          onClick={() => setSketch(!sketch)}>Sketch</button>
        <button type="button" className="btn small-btn" aria-pressed={words} data-chat-hint="Show the subtitles, speech bubbles and titles."
          onClick={() => setWords(!words)}>Words</button>
        <button type="button" className="btn small-btn" aria-pressed={sound} data-chat-hint="Play the film with its sounds and music."
          onClick={() => setSound(!sound)}>Sound</button>
        <span className="genui-model-facts">{data.shots.length} shots · {data.cast.length} in the cast{now ? ` · ${now.index + 1}. ${now.shot.title}` : ""}</span>
      </div>
      {data.note && <small>{data.note}</small>}
    </div>
  );
}
