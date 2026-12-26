import { useEffect, useMemo, useRef, useState, type MutableRefObject } from "react";
import { filmLines, loudness, matchVoices, scheduleAnime, type Voice } from "./anime-sound.mjs";
import { drawFilm } from "./cel-film.mjs";
import { layEffects } from "./film-overlay";
import { shotAt, shotStarts } from "./film-plan.mjs";
import { parseWidget, type AnimeData, type animeSheets, type DrawingsData, type FilmData, type FilmShot } from "./genui.mjs";
import { soundOut } from "./sound-out";
import { canEncode, encodeVideo, recordScreen, VIDEO_STOPPED } from "./video-encode";
import { VIDEO_SIZES } from "./video-sizes";
import type { FilmExports } from "./WidgetFilm";

export const PENCIL = { pencil: "#3b3f52", paper: "#f5f1e8" };
/** Recordings chosen for a card's lines. They are kept until the app closes, so a newer version of the card has them too. */
const VOICES = new Map<string, Map<string, Voice>>();
const NONE: ReadonlyMap<string, Voice> = new Map();
/** The effects of a hand-drawn film are the same as those of a film made from models. */
const lay = (pen: CanvasRenderingContext2D, width: number, height: number, shot: AnimeData["shots"][number], at: number) => layEffects(pen, width, height, shot as unknown as FilmShot, at);
const clock = (seconds: number) => `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, "0")}`;

interface Rig { show(): void; play(on: boolean): void; board(): void }

/**
 * A hand-drawn film: the conversation's cards of drawings moved, talked and lit shot by shot,
 * played, scrubbed, seen as a storyboard, or saved as one video. Everything is drawn on one flat
 * canvas, so it needs no graphics context of its own.
 */
export default function WidgetAnime({ id, data, sheets: given, exports }: {
  id: string;
  data: AnimeData;
  sheets: ReturnType<typeof animeSheets>;
  exports: MutableRefObject<FilmExports | null>;
}) {
  const card = useRef<HTMLDivElement>(null);
  const host = useRef<HTMLDivElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  const rig = useRef<Rig | null>(null);
  const [visible, setVisible] = useState(false);
  const inView = useRef(false);
  const making = useRef(false);
  const [error, setError] = useState<string | null>(null);
  const [ready, setReady] = useState(false);
  const [time, setTime] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [pencil, setPencil] = useState(data.pencil);
  const [words, setWords] = useState(true);
  const [sound, setSound] = useState(true);
  const [board, setBoard] = useState<string[] | null>(null);
  const [voices, setVoices] = useState<ReadonlyMap<string, Voice>>(() => VOICES.get(id) ?? NONE);
  const [heard, setHeard] = useState("");
  useEffect(() => { setPencil(data.pencil); }, [data]);
  const at = useRef<number | null>(null);
  const wanted = useRef({ pencil, words, sound, voices });
  wanted.current = { pencil, words, sound, voices };

  // Each sheet is checked again here, once for each version of it: a card is never drawn unchecked.
  const sources = given.map((sheet) => sheet.source).join("\u0000");
  const sheets = useMemo(() => {
    const made = new Map<string, DrawingsData>();
    for (const sheet of given) {
      const parsed = sheet.source ? parseWidget(sheet.source) : null;
      if (parsed?.ok && parsed.widget.type === "drawings" && parsed.widget.data) made.set(sheet.id, parsed.widget.data as DrawingsData);
    }
    return made;
    // The list is new on every message; its sources change only when a card does.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sources]);
  const missing = given.filter((sheet) => !sheets.has(sheet.id));
  const starts = useMemo(() => shotStarts(data as unknown as FilmData), [data]);
  const lines = useMemo(() => filmLines(data), [data]);

  useEffect(() => {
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
    const element = host.current, canvas = document.createElement("canvas"), pen = canvas.getContext("2d");
    if (!element || !visible) return;
    if (!pen) return setError("This computer's browser engine cannot draw this film.");
    setError(null);
    element.replaceChildren(canvas);
    let disposed = false, frame = 0, last = 0, on = false, busy = false, told = -1;
    let bus: GainNode | null = null;
    const paint = (now: number, look: { pencil: boolean; words: boolean; voices: ReadonlyMap<string, Voice> }) =>
      drawFilm(pen, canvas.width, canvas.height, data, sheets, Math.min(now, data.seconds - 1e-3), { voices: look.voices, lay, words: look.words, ...(look.pencil ? { look: PENCIL } : {}) });
    const draw = () => paint(at.current ?? data.shots[0].seconds * 0.6, wanted.current);
    const size = () => {
      const ratio = Math.min(window.devicePixelRatio || 1, 2), width = Math.max(160, Math.min(1920, Math.round(element.clientWidth * ratio)));
      canvas.width = width; canvas.height = Math.round((width * 9) / 16);
    };
    const hush = () => { bus?.disconnect(); bus = null; };
    const sing = () => {
      hush();
      if (!on || !wanted.current.sound) return;
      const audio = soundOut();
      bus = audio.createGain();
      bus.connect(audio.destination);
      scheduleAnime(audio, bus, data, wanted.current.voices, audio.currentTime + 0.05, at.current ?? 0);
    };
    const stop = () => { on = false; last = 0; hush(); setPlaying(false); setTime(at.current ?? 0); };
    const tick = (now: number) => {
      frame = 0;
      if (!on || busy) return;
      at.current = (at.current ?? 0) + (last ? Math.min(0.5, (now - last) / 1000) : 0);
      last = now;
      if (at.current >= data.seconds) { at.current = null; stop(); return draw(); }
      draw();
      if (Math.floor(at.current * 4) !== told) { told = Math.floor(at.current * 4); setTime(at.current); }
      frame = requestAnimationFrame(tick);
    };
    const resized = new ResizeObserver(() => { if (!busy) { size(); draw(); } });
    try {
      size(); draw();
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "This film could not be drawn.");
      return;
    }
    resized.observe(element);
    setReady(true);
    rig.current = {
      show: () => { if (!busy) { if (on) sing(); draw(); } },
      play: (go) => {
        if (busy || go === on) return;
        if (!go) return stop();
        if (at.current === null || at.current >= data.seconds - 0.02) at.current = 0;
        on = true; last = 0; told = -1;
        setPlaying(true); sing();
        frame = requestAnimationFrame(tick);
      },
      board: () => {
        const pictures: string[] = [];
        const next = () => {
          if (disposed || busy) return;
          const shot = data.shots[pictures.length];
          if (!shot) { size(); draw(); return setBoard(pictures); }
          canvas.width = 480; canvas.height = 270;
          paint(starts[pictures.length] + shot.seconds * 0.6, { ...wanted.current, words: false });
          pictures.push(canvas.toDataURL("image/jpeg", 0.86));
          setBoard([...pictures]);
          window.setTimeout(next, 0);
        };
        next();
      },
    };
    const aside = async <T,>(wide: keyof typeof VIDEO_SIZES, make: () => Promise<T>): Promise<T> => {
      stop();
      busy = making.current = true;
      [canvas.width, canvas.height] = VIDEO_SIZES[wide];
      try { return await make(); } finally {
        busy = making.current = false;
        if (!disposed) { size(); draw(); if (!inView.current) setVisible(false); }
      }
    };
    exports.current = {
      still: (wide) => aside(wide, async () => {
        draw();
        const picture = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, "image/png"));
        if (!picture) throw new Error("That picture could not be made.");
        return picture;
      }),
      video: (wide, progress) => aside(wide, async () => {
        const look = { ...wanted.current };
        if (await canEncode(wide)) {
          return encodeVideo({
            canvas, size: wide, seconds: data.seconds, progress, alive: () => !disposed,
            frame: (now) => paint(now, look), sound: (context, level) => { level.gain.value = 1; scheduleAnime(context, level, data, look.voices, 0); },
          });
        }
        const audio = soundOut(), tap = audio.createMediaStreamDestination(), line = audio.createGain();
        line.connect(tap);
        try {
          return await recordScreen(canvas, tap.stream, wide, () => new Promise<void>((resolve, reject) => {
            const begun = performance.now();
            scheduleAnime(audio, line, data, look.voices, audio.currentTime + 0.05);
            const step = () => {
              const now = (performance.now() - begun) / 1000;
              if (disposed) return reject(new Error(VIDEO_STOPPED));
              paint(now, look);
              progress(Math.min(now, data.seconds), data.seconds);
              if (now >= data.seconds) return resolve();
              requestAnimationFrame(step);
            };
            step();
          }));
        } finally { line.disconnect(); }
      }),
    };
    return () => {
      disposed = true;
      cancelAnimationFrame(frame); resized.disconnect(); hush();
      rig.current = null; exports.current = null;
      setReady(false); setPlaying(false);
      element.replaceChildren();
    };
  }, [data, sheets, exports, visible, starts]);

  useEffect(() => { rig.current?.show(); }, [pencil, words, sound, voices]);
  const showingBoard = board !== null;
  useEffect(() => { if (showingBoard && ready) rig.current?.board(); }, [pencil, ready, showingBoard]);

  const choose = async (files: File[]) => {
    const { files: matched, unknown } = matchVoices(files.map((file) => file.name), lines), next = new Map(voices), refused: string[] = [];
    for (const [line, index] of matched) {
      try {
        const buffer = await soundOut().decodeAudioData(await files[index].arrayBuffer());
        if (buffer.duration > 60) throw new Error("too long");
        next.set(line, { buffer, seconds: buffer.duration, loud: loudness(buffer.getChannelData(0), buffer.sampleRate) });
      } catch { refused.push(files[index].name); }
    }
    VOICES.set(id, next); setVoices(next);
    setHeard([refused.length ? `Not a recording this app can play, or longer than a minute: ${refused.slice(0, 3).join(", ")}.` : "", unknown.length ? `No line has this name: ${unknown.slice(0, 3).join(", ")}${unknown.length > 3 ? ` and ${unknown.length - 3} more` : ""}. A file is named after its line, like ${lines[0].id}.wav.` : ""].filter(Boolean).join(" "));
  };
  const go = (to: number) => { at.current = Math.max(0, Math.min(data.seconds, to)); setTime(at.current); rig.current?.show(); };
  const open = (index: number) => { setBoard(null); go(starts[index] + 0.001); };
  const now = shotAt(data as unknown as FilmData, time), voiced = lines.filter((line) => voices.has(line.id)).length;
  return (
    <div ref={card} className="genui-film">
      <div ref={host} className="genui-film-view" role="img" hidden={showingBoard}
        aria-label={`Hand-drawn film of ${data.shots.length} shots, ${Math.round(data.seconds)} seconds. Shot ${(now?.index ?? 0) + 1}: ${now?.shot.title ?? ""}`} />
      {showingBoard && (
        <ol className="genui-film-board" aria-label="Storyboard">
          {data.shots.map((shot, index) => (
            <li key={shot.id}>
              <button type="button" onClick={() => open(index)} aria-label={`Go to shot ${index + 1}: ${shot.title}`}>
                {board[index] ? <img src={board[index]} alt="" /> : <span className="genui-film-blank" />}
              </button>
              <b>{index + 1}. {shot.title}</b><small>{Math.round(shot.seconds * 10) / 10} s</small>
              {(shot.note || shot.say.length > 0) && <p>{shot.note || shot.say.map((line) => line.en || line.text).join(" ")}</p>}
            </li>
          ))}
        </ol>
      )}
      {error && <div className="genui-error" role="alert">{error}</div>}
      {missing.length > 0 && <div className="genui-note" role="note">Not in the picture: {missing.map((sheet) => sheet.reason || `\`${sheet.widget}\` could not be drawn.`).join(" ")}</div>}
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
        <button type="button" className="btn small-btn" aria-pressed={pencil} data-chat-hint="Show the drawings in pencil, without colour."
          onClick={() => setPencil(!pencil)}>Pencil</button>
        <button type="button" className="btn small-btn" aria-pressed={words} data-chat-hint="Show the subtitles."
          onClick={() => setWords(!words)}>Words</button>
        <button type="button" className="btn small-btn" aria-pressed={sound} data-chat-hint="Play the film with its sounds, music and voices."
          onClick={() => setSound(!sound)}>Sound</button>
        {lines.length > 0 && (
          <>
            <button type="button" className="btn small-btn" data-chat-hint="Choose a recording for each spoken line. Each file is named after its line. They stay on this computer, until the app closes."
              onClick={() => picker.current?.click()}>Voices… {voiced}/{lines.length}</button>
            <input ref={picker} type="file" accept="audio/*,.wav,.mp3,.ogg,.flac,.m4a" multiple hidden aria-label="Recordings of the spoken lines"
              onChange={(event) => { const files = [...(event.target.files ?? [])]; event.target.value = ""; void choose(files); }} />
          </>
        )}
        <span className="genui-model-facts">{data.shots.length} shots · {data.sheets.length} sheets of drawings{now ? ` · ${now.index + 1}. ${now.shot.title}` : ""}</span>
      </div>
      {heard && <div className="genui-note" role="status">{heard}</div>}
      {data.note && <small>{data.note}</small>}
    </div>
  );
}
