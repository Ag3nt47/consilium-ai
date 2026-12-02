// The human meter observes the shared microphone. On Windows the AI meter observes app playback.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";
import { IN_APP } from "./api";
import { fillSpectrumBands, microphone, type MicrophoneSnapshot } from "./microphone.mjs";
import { OS } from "./platform";
import { SILENT_PLAYBACK_BANDS, watchPlaybackSpectrum, type PlaybackSnapshot } from "./playback-spectrum.mjs";
import { measuredMeterCadence, runMeterDrawing } from "./visualizer-motion.mjs";
import { mediaPlayback, measuredPlayback } from "./media-playback-spectrum.mjs";

export type VisualizerStyle = "bars" | "orb";
const KEY = "consilium.visualizer";
const BINS = 24;

export function savedVisualizerStyle(): VisualizerStyle {
  try {
    return localStorage.getItem(KEY) === "orb" ? "orb" : "bars";
  } catch {
    return "bars";
  }
}


const STYLE_EVENT = "consilium-visualizer-style";

/** The saved style, kept in step when it's switched anywhere in the window. */
function useVisualizerStyle(): [VisualizerStyle, (s: VisualizerStyle) => void] {
  const [style, setStyle] = useState<VisualizerStyle>(savedVisualizerStyle);
  useEffect(() => {
    const on = () => setStyle(savedVisualizerStyle());
    window.addEventListener(STYLE_EVENT, on);
    return () => window.removeEventListener(STYLE_EVENT, on);
  }, []);
  const set = (next: VisualizerStyle) => {
    try {
      localStorage.setItem(KEY, next);
    } catch {
      /* not saved; still switches for now */
    }
    setStyle(next);
    window.dispatchEvent(new Event(STYLE_EVENT));
  };
  return [style, set];
}

export type AgentVoiceMode = "speaking" | "working" | "queued" | "stalled" | "idle" | "off";

export function usePlaybackSpectrum(active: boolean, conversation: string | null) {
  const samples = useRef<PlaybackSnapshot | null>(null);
  const [state, setState] = useState<PlaybackSnapshot["state"]>("unavailable");
  useEffect(() => {
    if (!active || !conversation || !IN_APP || OS !== "windows") return;
    let native: PlaybackSnapshot | null = null;
    let media: PlaybackSnapshot | null = null;
    const publish = () => {
      const sample = measuredPlayback(native, media);
      const previous = samples.current?.state;
      samples.current = sample;
      if (sample?.state !== previous) setState(sample?.state ?? "unavailable");
    };
    const unobserve = mediaPlayback.subscribe((sample) => { media = sample; publish(); });
    const close = watchPlaybackSpectrum({
      listen: (onFrame) => listen("consilium://app-audio", ({ payload }) => onFrame(payload)),
      start: () => invoke("start_app_audio_visualizer"),
      stop: (leaseId) => invoke("stop_app_audio_visualizer", { leaseId }),
    }, (sample) => {
      native = sample;
      publish();
    });
    return () => {
      close();
      unobserve();
      samples.current = null;
    };
  }, [active, conversation]);
  return { samples, state };
}

/** One AI's measured playback or current council status. */
export function AgentVoiceMeter({ id, name, mode, status, detail, playback, eco }: {
  id: string; name: string; mode: AgentVoiceMode; status: string; detail?: string;
  playback: ReturnType<typeof usePlaybackSpectrum>;
  eco: boolean;
}) {
  const [style, setStyle] = useVisualizerStyle();
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const orbRef = useRef<HTMLDivElement | null>(null);
  const { samples, state } = playback;

  useEffect(() => {
    const reduce = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches || eco;
    const speaking = mode === "speaking";
    const amp = mode === "working" ? 0.35 : mode === "queued" ? 0.15 : 0;
    const seed = [...id].reduce((h, c) => h + c.charCodeAt(0), 0);
    const draw = (t: number) => {
      const sample = speaking ? samples.current : null;
      const levels = speaking ? sample?.bands ?? SILENT_PLAYBACK_BANDS : Array.from({ length: 10 }, (_, i) => {
        const v = Math.sin(t / 150 + i * 0.9 + seed) * 0.5 + Math.sin(t / 83 + i * 2.1) * 0.3 + Math.sin(t / 390 + seed) * 0.2;
        return Math.max(0.08, amp * (0.55 + 0.45 * v));
      });
      const c = canvasRef.current;
      if (style === "bars" && c) {
        const g = c.getContext("2d");
        if (g) {
          const { width: w, height: h } = c;
          g.clearRect(0, 0, w, h);
          const step = w / levels.length;
          const bw = step - (speaking ? 1 : 2);
          const grad = g.createLinearGradient(0, h, 0, 0);
          grad.addColorStop(0, mode === "stalled" ? "#ef4444" : "#3b82f6");
          grad.addColorStop(1, mode === "stalled" ? "#f97316" : "#8b5cf6");
          g.fillStyle = grad;
          levels.forEach((l, i) => {
            const bh = Math.max(2, l * h);
            g.fillRect(i * step, h - bh, bw, bh);
          });
        }
      }
      const orb = orbRef.current;
      if (style === "orb" && orb) {
        const vol = speaking ? sample?.peak ?? 0 : levels.reduce((a, b) => a + b, 0) / levels.length;
        orb.style.transform = `scale(${0.85 + vol * 0.5})`;
        orb.style.boxShadow = `0 0 ${4 + vol * 18}px rgba(139, 92, 246, ${0.3 + vol * 0.6})`;
      }
    };
    return runMeterDrawing({
      draw,
      continuous: !reduce && (amp > 0 || (speaking && state === "running")),
      // Reduced-motion and eco modes still refresh real measurements at 5 Hz.
      // They suppress only decorative interpolation, not changes in actual audio.
      sampled: reduce && speaking && state === "running",
    });
  }, [mode, style, id, samples, state, eco]);

  const measurement = mode === "speaking" && state !== "running"
    ? (state === "waiting" ? " · Waiting for playback audio" : " · Playback meter unavailable") : "";
  const tip = `${name}: ${status}${detail ? ` · ${detail}` : ""}${measurement}. Click to switch every meter to ${style === "bars" ? "pulsing orbs" : "spectrum bars"}.`;
  const visibleStatus = mode === "speaking" && state !== "running"
    ? (state === "waiting" ? "Speaking · meter starting…" : "Speaking · meter unavailable")
    : status;
  return (
    <button type="button" className={`agent-voice ${mode} ${style}`} title={tip} aria-label={tip} onClick={() => setStyle(style === "bars" ? "orb" : "bars")}>
      <span className="agent-voice-viz">{style === "bars" ? <canvas ref={canvasRef} width={60} height={18} /> : <span ref={orbRef} className="voice-orb" />}</span>
      <span className="agent-voice-name">{name}</span>
      <span className="agent-voice-status">{visibleStatus}</span>
    </button>
  );
}

export function VoiceVisualizer({ active, eco }: { active: boolean; eco: boolean }) {
  const [style, setStyle] = useVisualizerStyle();
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const orbRef = useRef<HTMLDivElement | null>(null);
  const micRef = useRef<MicrophoneSnapshot | null>(null);
  const [live, setLive] = useState(false);

  // Observe the transcription capture without opening another microphone stream.
  useEffect(() => {
    if (!active) return;
    const unsubscribe = microphone.subscribe((capture) => {
      micRef.current = capture;
      setLive(capture !== null);
    });
    return () => {
      unsubscribe();
      micRef.current = null;
      setLive(false);
    };
  }, [active]);

  useEffect(() => {
    if (!active) return;
    const reduce = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches || eco;
    const data = new Uint8Array(BINS);
    const rgb = "6, 182, 212";
    const draw = () => {
      const mic = micRef.current;
      if (mic) {
        const full = new Uint8Array(mic.analyser.frequencyBinCount);
        mic.analyser.getByteFrequencyData(full);
        fillSpectrumBands(full, data);
      } else {
        // No capture means no measured microphone activity.
        data.fill(0);
      }
      const canvas = canvasRef.current;
      if (style === "bars" && canvas) {
        const g = canvas.getContext("2d");
        if (g) {
          const w = canvas.width;
          const h = canvas.height;
          g.clearRect(0, 0, w, h);
          const bw = w / BINS - 2;
          const grad = g.createLinearGradient(0, h, 0, 0);
          grad.addColorStop(0, "#06b6d4");
          grad.addColorStop(1, "#3b82f6");
          g.fillStyle = grad;
          for (let i = 0; i < BINS; i++) {
            const bh = Math.max(2, (data[i] / 255) * h);
            g.fillRect(i * (bw + 2), h - bh, bw, bh);
          }
        }
      }
      const orb = orbRef.current;
      if (style === "orb" && orb) {
        let sum = 0;
        for (let i = 0; i < BINS; i++) sum += data[i];
        const vol = sum / BINS;
        const glow = 8 + (vol / 128) * 22;
        orb.style.transform = `scale(${1 + (vol / 128) * 0.35})`;
        orb.style.boxShadow = `0 0 ${glow}px rgba(${rgb}, 0.8), inset 0 0 ${glow / 2}px rgba(${rgb}, 0.6)`;
      }
    };
    return runMeterDrawing({ draw, ...measuredMeterCadence(reduce, live) });
  }, [active, style, live, eco]);

  function toggle() {
    setStyle(style === "bars" ? "orb" : "bars");
  }

  const who = live ? "your measured microphone level" : "waiting for microphone audio";
  return (
    <button
      type="button"
      className={`voice-viz ${style} user`}
      onClick={toggle}
      title={`Shows ${who}. Click to switch to ${style === "bars" ? "the pulsing orb" : "spectrum bars"}.`}
      aria-label={`Voice visualizer: ${who} (${style === "bars" ? "spectrum bars" : "pulsing orb"}); click to switch style`}
    >
      {style === "bars" ? <canvas ref={canvasRef} width={96} height={22} /> : <div ref={orbRef} className="voice-orb" />}
    </button>
  );
}
