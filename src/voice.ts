// Voice chat: replies read aloud with the system's speech synthesis, and the human's speech
// transcribed with the WebKit speech recogniser when the window offers one.
import type { ChatEvent } from "./api";
import { AzurePlayback, azureVoiceFor } from "./azure-speech";
import { pickVoice } from "./voice-pick.mjs";

/** Whether voice chat is on in a conversation: the latest "Voice chat is on/off" note from Consilium decides. */
export function voiceOn(events: ChatEvent[]): boolean {
  for (let i = events.length - 1; i >= 0; i--) {
    const e = events[i];
    if (e.sender !== "consilium" || e.kind !== "system") continue;
    if (e.text.startsWith("Voice chat is on")) return true;
    if (e.text.startsWith("Voice chat is off")) return false;
  }
  return false;
}

/** Text as it should be spoken: no code, markdown punctuation or long URLs. */
export function speakable(text: string): string {
  return text
    .replace(/```[\s\S]*?```/g, " (code shown in the chat) ")
    .replace(/`([^`]+)`/g, "$1")
    .replace(/https?:\/\/\S+/g, "a link")
    .replace(/^\s*REQUEST:\s*/gim, "Request: ")
    .replace(/^\s*#+\s*/gm, "")
    .replace(/^\s*[-*•]\s+/gm, "")
    .replace(/\*\*|__|[*_~>|]/g, "")
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
    .replace(/\s+/g, " ")
    .trim();
}

const synth: SpeechSynthesis | null = typeof window !== "undefined" && "speechSynthesis" in window ? window.speechSynthesis : null;
export const canSpeak = synth !== null;

// Each AI keeps the same voice; pitch differs too in case the system has only one voice.
const PITCH: Record<string, number> = { gpt: 1.0, claude: 0.9, gemini: 1.12 };
const VOICES_KEY = "consilium.voices";

/** The human's chosen voice per AI (voice name), or none for automatic. */
export function loadVoiceChoices(): Record<string, string> {
  try {
    return JSON.parse(localStorage.getItem(VOICES_KEY) || "{}");
  } catch {
    return {};
  }
}

export function saveVoiceChoice(agent: string, voiceName: string) {
  const all = loadVoiceChoices();
  if (voiceName) all[agent] = voiceName;
  else delete all[agent];
  try {
    localStorage.setItem(VOICES_KEY, JSON.stringify(all));
  } catch {
    /* applies until the app closes */
  }
}

/** Installed voices in the system language, for the Settings picker. */
export function availableVoices(): SpeechSynthesisVoice[] {
  const lang = (navigator.language || "en").slice(0, 2);
  return (synth?.getVoices() ?? []).filter((v) => v.lang.startsWith(lang));
}

/** Until this time (ms), online voices are skipped because one just failed to speak. */
let onlineVoicesFailedUntil = 0;

/** True while online voices shouldn't be used: offline, or one failed in the last minute. */
function localVoicesOnly(): boolean {
  return navigator.onLine === false || Date.now() < onlineVoicesFailedUntil;
}

export function voiceFor(agent: string, localOnly = localVoicesOnly()): SpeechSynthesisVoice | null {
  // Prefers installed Natural and Premium/Enhanced voices; see voice-pick.mjs.
  return pickVoice(agent, availableVoices(), loadVoiceChoices()[agent], localOnly);
}

export interface VoicePlaybackItem {
  agent: string;
  name: string;
}

export interface VoicePlaybackState {
  current: VoicePlaybackItem | null;
  queued: VoicePlaybackItem[];
}

/**
 * Reads messages aloud one after another. `onPlayback` identifies the AI that is speaking and the
 * replies waiting behind it, so voice chat can show an honest per-AI status instead of one generic
 * "an AI is speaking" animation.
 *
 * WebKit sometimes never fires `onend` (notably when the utterance object is garbage-collected or
 * speech is interrupted), which used to leave voice chat stuck on "Reading … aloud" with the
 * microphone off. So the current utterance is held strongly, a watchdog advances once the
 * synthesiser has gone quiet, and a generation counter ignores late or duplicate end events.
 */
export class Speaker {
  private queue: { agent: string; name: string; text: string; localOnly?: boolean; rate?: number }[] = [];
  private current: VoicePlaybackItem | null = null;
  private utterance: SpeechSynthesisUtterance | null = null;
  private azure: { playback: AzurePlayback; text: string } | null = null;
  private gen = 0;
  private watchdog: number | undefined;
  private paused = false;
  constructor(private onPlayback: (state: VoicePlaybackState) => void) {}

  private report() {
    this.onPlayback({
      current: this.current,
      queued: this.queue.map(({ agent, name }) => ({ agent, name })),
    });
  }

  say(agent: string, name: string, text: string) {
    const t = speakable(text);
    if (!synth || !t) return;
    this.enqueue(agent, name, `${name}: ${t}`);
  }

  preview(agent: string, name: string) {
    this.enqueue(agent, name, `Hello, this is ${name}.`);
  }

  private enqueue(agent: string, name: string, text: string) {
    this.queue.push({ agent, name, text });
    if (!this.current) this.next();
    else this.report();
  }

  /** Quick spoken acknowledgement in voice chat while an AI prepares its answer. */
  sayThinking(agent = "gemini", name = "Gemini") {
    if (!synth || this.current || this.queue.length > 0) return;
    const phrases = ["Thinking…", "One moment…", "On it…", "Checking that…"];
    const phrase = phrases[Math.floor(Math.random() * phrases.length)];
    // Acknowledgements use the same generation, retry, watchdog and queue path as replies. If the
    // answer arrives before this phrase ends, completing the phrase advances to that answer once.
    this.queue.push({ agent, name, text: phrase, rate: 1.15 });
    this.next();
  }

  private clearWatchdog() {
    window.clearInterval(this.watchdog);
    this.watchdog = undefined;
  }

  private stopAzure() {
    this.azure?.playback.stop();
    this.azure = null;
  }

  private next() {
    this.clearWatchdog();
    this.stopAzure();
    const gen = ++this.gen;
    const item = this.queue.shift();
    this.utterance = null;
    if (!synth || !item) {
      this.current = null;
      this.utterance = null;
      this.report();
      return;
    }
    this.current = { agent: item.agent, name: item.name };
    this.paused = false;
    this.report();
    const localOnly = item.localOnly === true || localVoicesOnly();
    // Keep the quick acknowledgement on the system-speech path.
    const cloudVoice = !localOnly && item.rate === undefined
      ? azureVoiceFor(item.agent, loadVoiceChoices()[item.agent])
      : null;
    if (cloudVoice) {
      const playback = new AzurePlayback((retryLocally) => {
        if (gen !== this.gen || this.azure?.playback !== playback) return;
        if (retryLocally) {
          onlineVoicesFailedUntil = Date.now() + 60_000;
          this.queue.unshift({ ...item, localOnly: true });
        }
        this.next();
      });
      this.azure = { playback, text: item.text };
      void playback.start(cloudVoice, item.text);
      return;
    }
    const v = voiceFor(item.agent, localOnly);
    if (localOnly && !v) {
      // No local voice is available. An unspecified default could use the network.
      this.next();
      return;
    }
    const u = new SpeechSynthesisUtterance(item.text);
    if (v) u.voice = v;
    u.rate = item.rate ?? 1;
    u.pitch = PITCH[item.agent] ?? 1;
    const done = () => {
      if (gen === this.gen && this.utterance === u) this.next();
    };
    let sounded = false;
    u.onstart = () => {
      sounded = true;
    };
    u.onend = done;
    u.onerror = (ev: SpeechSynthesisErrorEvent) => {
      // An online voice that fails before making a sound (no connection, service down) is retried
      // once with the best local voice, and online voices are skipped for a minute.
      const retry = !item.localOnly && !sounded && v && !v.localService && ev.error !== "canceled" && ev.error !== "interrupted";
      if (retry && gen === this.gen && this.utterance === u) {
        onlineVoicesFailedUntil = Date.now() + 60_000;
        this.queue.unshift({ ...item, localOnly: true });
        this.next();
        return;
      }
      done();
    };
    this.utterance = u;
    synth.speak(u);
    // Advance if the synthesiser has been silent for two checks in a row without telling us.
    // Give slow-loading voices time to start first, and also bound a WebKit `speaking` flag that
    // itself gets stuck true after the audio has ended.
    let started = Date.now();
    const words = item.text.trim().split(/\s+/).length;
    const hardLimit = Math.min(90_000, Math.max(15_000, words * 750 + 10_000));
    let heardSpeaking = false;
    let quiet = 0;
    this.watchdog = window.setInterval(() => {
      if (gen !== this.gen) return;
      // Paused for a possible interruption: the clock stops so the reply isn't cut short.
      if (this.paused) {
        started += 500;
        quiet = 0;
        return;
      }
      const elapsed = Date.now() - started;
      if (synth.speaking || synth.pending) {
        heardSpeaking = true;
        quiet = 0;
      } else if (heardSpeaking || elapsed > 3_000) {
        quiet++;
      }
      if (quiet >= 2 || elapsed > hardLimit) {
        if (elapsed > hardLimit) synth.cancel();
        done();
      }
    }, 500);
  }

  /** The text being read aloud now, so the listener can tell the AI's own voice from the human's. */
  get speakingText(): string {
    if (this.azure?.playback.started) return this.azure.text;
    return this.utterance?.text ?? "";
  }

  get isPaused(): boolean {
    return this.paused;
  }

  /** Holds the reply mid-sentence while the human may be interrupting. */
  pause() {
    if (!this.current || this.paused || !synth) return;
    this.paused = true;
    if (this.azure) this.azure.playback.pause();
    else synth.pause();
  }

  /** Carries on reading where `pause` stopped. */
  resume() {
    if (!this.paused || !synth) return;
    this.paused = false;
    if (this.azure) this.azure.playback.resume();
    else synth.resume();
  }

  /** Stops the reply being read now and moves on to the next one. */
  skip() {
    if (!this.current) return;
    this.gen++; // the cancelled utterance's end event must not advance twice
    this.paused = false;
    if (!this.azure) synth?.cancel();
    this.next();
  }

  /** Stops speaking and drops everything queued. */
  stop() {
    this.clearWatchdog();
    this.paused = false;
    this.gen++;
    this.queue = [];
    if (this.azure) this.stopAzure();
    else synth?.cancel();
    this.current = null;
    this.utterance = null;
    this.report();
  }
}

// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Recognition = any;
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const RecognitionCtor: (new () => Recognition) | undefined =
  typeof window !== "undefined" ? (window as any).SpeechRecognition ?? (window as any).webkitSpeechRecognition : undefined;
export const canListen = RecognitionCtor !== undefined;

/**
 * Listens continuously. Interim text goes to `onInterim`; once the human has been quiet for
 * `pauseMs` after speaking, the whole utterance goes to `onUtterance`.
 */
export class Listener {
  private rec: Recognition | null = null;
  private wanted = false;
  private final = "";
  private timer: number | undefined;

  constructor(
    private onInterim: (text: string) => void,
    private onUtterance: (text: string) => void,
    private onError: (message: string) => void,
    private pauseMs = 800,
  ) {}

  start() {
    if (!RecognitionCtor || this.wanted) return;
    this.wanted = true;
    this.open();
  }

  private open() {
    if (!RecognitionCtor) return;
    const rec = new RecognitionCtor();
    rec.continuous = true;
    rec.interimResults = true;
    rec.lang = navigator.language || "en-US";
    rec.onresult = (ev: Recognition) => {
      let interim = "";
      for (let i = ev.resultIndex; i < ev.results.length; i++) {
        const r = ev.results[i];
        if (r.isFinal) this.final += r[0].transcript + " ";
        else interim += r[0].transcript;
      }
      this.onInterim((this.final + interim).trim());
      window.clearTimeout(this.timer);
      this.timer = window.setTimeout(() => this.flush(), this.pauseMs);
    };
    rec.onerror = (ev: Recognition) => {
      if (ev.error === "not-allowed" || ev.error === "service-not-allowed") {
        this.wanted = false;
        this.onError("Consilium isn't allowed to use the microphone or speech recognition. Allow it in System Settings → Privacy & Security, then switch voice chat on again.");
      }
    };
    // The recogniser stops by itself after a while; keep it going while voice chat wants it.
    rec.onend = () => {
      if (this.wanted && this.rec === rec) setTimeout(() => this.wanted && this.rec === rec && this.open(), 250);
    };
    this.rec = rec;
    try {
      rec.start();
    } catch {
      /* already started */
    }
  }

  private flush() {
    const text = this.final.trim();
    this.final = "";
    if (text) this.onUtterance(text);
  }

  /** Stops listening. Anything heard but not yet sent is dropped. */
  stop() {
    this.wanted = false;
    window.clearTimeout(this.timer);
    this.final = "";
    const rec = this.rec;
    this.rec = null;
    try {
      rec?.abort();
    } catch {
      /* not running */
    }
  }
}

/** How long a reply stays paused for a possible interruption before reading carries on. */
export const RESUME_AFTER_MS = 5000;

const words = (t: string) => t.toLowerCase().replace(/[^a-z0-9' ]+/g, " ").split(/\s+/).filter(Boolean);

/**
 * Whether `heard` is most likely the microphone picking up the AI's own voice from the speakers:
 * most of its words appear in the text being read aloud.
 */
export function isEcho(heard: string, spoken: string): boolean {
  const h = words(heard);
  if (!h.length) return true;
  const s = new Set(words(spoken));
  const matched = h.filter((w) => s.has(w)).length;
  return matched / h.length >= 0.6;
}

/** Whether speech heard while a reply is being read counts as the human starting to interrupt. */
export function startsInterrupt(heard: string, spoken: string): boolean {
  return words(heard).length >= 2 && !isEcho(heard, spoken);
}

export type VoiceCommand =
  | { kind: "action"; action: "settings" | "palette" | "audit" | "usage" | "status" | "new" | "text-chat" | "add-ai" }
  | { kind: "theme"; theme: "netrunner" | "glass" | "retro84" }
  | { kind: "speech"; action: "stop" | "skip" }
  | { kind: "open-app"; app: string }
  | { kind: "computer"; instruction: string };

const WAKE = /^\s*(?:hey\s+|ok(?:ay)?\s+)?(?:consilium|council|computer)\b[\s,.:!-]*/i;

/**
 * Reads a spoken command. Commands start with "Consilium" (or "Computer"), so ordinary speech is
 * never mistaken for one: "Consilium, open settings", "Computer, open Safari". Returns null for
 * anything else, which goes to the AIs as a normal message.
 */
export function parseVoiceCommand(text: string): VoiceCommand | null {
  const m = text.match(WAKE);
  if (!m) return null;
  const rest = text.slice(m[0].length).replace(/[.!?]+$/, "").trim();
  if (!rest) return null;
  const r = rest.toLowerCase();
  const has = (re: RegExp) => re.test(r);
  if (has(/^(stop|be quiet|quiet|silence|stop (talking|reading))$/)) return { kind: "speech", action: "stop" };
  if (has(/^(skip|next)( (this|it|reply|one))?$/)) return { kind: "speech", action: "skip" };
  if (has(/^(open |show |go to )?(the )?settings$/)) return { kind: "action", action: "settings" };
  if (has(/^(open |show )?(the )?(command palette|commands|command menu)$/)) return { kind: "action", action: "palette" };
  if (has(/^(open |show )?(the )?audit( log)?$/)) return { kind: "action", action: "audit" };
  if (has(/^(open |show )?(the )?(token )?usage$/)) return { kind: "action", action: "usage" };
  if (has(/^(request |get )?(council )?status( report)?$/)) return { kind: "action", action: "status" };
  if (has(/^(start a |open a |make a )?new (conversation|chat)$/)) return { kind: "action", action: "new" };
  if (has(/^(add|manage) (an? )?(ai|ais)$/)) return { kind: "action", action: "add-ai" };
  if (has(/^(switch to |go to )?text( chat)?$|^(stop|end|turn off) voice( chat)?$/)) return { kind: "action", action: "text-chat" };
  const theme = r.match(/^(?:switch to |use |change to )?(?:the )?(?:theme )?(netrunner|glass|vision ?os(?: glass)?|retro(?: 84| eighty[- ]four)?)(?: theme)?$/);
  if (theme) {
    const t = theme[1];
    return { kind: "theme", theme: t.startsWith("retro") ? "retro84" : t === "netrunner" ? "netrunner" : "glass" };
  }
  const open = rest.match(/^(?:open|launch|start|run)\s+(?:the\s+)?(?:app\s+|application\s+|program\s+)?([A-Za-z0-9][A-Za-z0-9 .+-]{0,59})$/i);
  if (open) return { kind: "open-app", app: open[1].replace(/\s+(?:app|application)$/i, "").trim() };
  return { kind: "computer", instruction: rest };
}
