import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { IN_APP, type ChatEvent } from "./api";
import { liveProgress } from "./live-progress.mjs";
import { mediaPlayback } from "./media-playback-spectrum.mjs";
import { DEFAULT_PHONETICS, fallbackBriefing, isNoise, limitBriefing, sanitizeForSpeech, speechPriority } from "./speech-briefing.mjs";
import { loadVoiceChoices, Speaker, type PackPlayback, type VoicePlaybackState } from "./voice";

export interface VoiceProfile {
  id: string;
  name: string;
  lang: string;
}
export interface VoicePack {
  id: string;
  name: string;
  engine: string;
  category: "local_fast" | "local_expressive" | "cloud";
  kind: "engine" | "voice_pack";
  hardware_target: string;
  approx_size_mb: number;
  license: string;
  sha256: string | null;
  download_url_or_pip: string;
  install_subdir: string;
  planned: boolean;
  voices: VoiceProfile[];
}
export interface VoicePackItem {
  pack: VoicePack;
  state: "Not Installed" | "Downloading" | "Installed" | "Update Available" | "Active" | "Adapter planned";
  ready: boolean;
  present: boolean;
  downloaded_bytes: number;
  total_bytes: number;
}
export interface VoicePersona {
  voice_id: string;
  stereo_pan: number | null;
}
export interface PeerVoiceProfile extends VoiceProfile { computer: string }
export interface VoicePackState {
  storage: string;
  packs: VoicePackItem[];
  personas: Record<string, VoicePersona>;
  declined: Record<string, { last_install_declined_at: number; never: boolean }>;
  options: { briefing_model: string; phonetics: Record<string, string> };
  share_local_voices: boolean;
  peer_voices: PeerVoiceProfile[];
}
export interface VoicePackMissing {
  agent: string;
  name: string;
  voice_id: string;
  pack_ids: string[];
  pack_name: string;
  cloud: boolean;
  installed_engines: string[];
  missing_for_persona: string[];
  last_install_declined_at: number | null;
}
export interface SpecialistVoiceResult {
  conversation: string;
  id: string;
  agent: string;
  role: string;
  voice_id: string;
  stereo_pan: number;
  text: string;
}

let state: VoicePackState | null = null;
const observers = new Set<(status: VoicePackState) => void>();
const prompted = new Set<string>();
const specialistVoices = new Map<string, VoicePersona>();

export function onSpecialistVoice(listener: (result: SpecialistVoiceResult) => void) {
  return IN_APP ? listen<SpecialistVoiceResult>("specialist-voice-result", (event) => listener(event.payload)) :
    Promise.resolve(() => undefined);
}

export function voicePackState() { return state; }

export function subscribeVoicePacks(listener: (status: VoicePackState) => void) {
  observers.add(listener);
  return () => { observers.delete(listener); };
}

async function command(name: string, args?: Record<string, unknown>) {
  if (!IN_APP) throw new Error("Voice packs are available in the desktop app.");
  state = await invoke<VoicePackState>(name, args);
  for (const listener of observers) listener(state);
  postDownloads(state);
  return state;
}

const downloading = new Set<string>();
let downloadPoll: number | undefined;

/** Shows pack downloads in the live progress box, and keeps reading them after Settings closes. */
function postDownloads(status: VoicePackState) {
  for (const item of status.packs) {
    const id = `voice-pack:${item.pack.id}`;
    if (item.state === "Downloading") {
      downloading.add(id);
      liveProgress.post({
        id, title: `${item.pack.name} download`, staleAfterMs: 60_000,
        percent: item.total_bytes > 0 ? (100 * item.downloaded_bytes) / item.total_bytes : null,
      });
    } else if (downloading.delete(id)) {
      liveProgress.finish(id, readyState(item) ? "success" : "ended");
    }
  }
  window.clearTimeout(downloadPoll);
  if (downloading.size) downloadPoll = window.setTimeout(() => void refreshVoicePacks().catch(() => undefined), 2_000);
}

export const refreshVoicePacks = () => command("voice_pack_status");
export const installVoicePack = (id: string) => command("voice_pack_install", { id });
export const cancelVoicePack = (id: string) => invoke<boolean>("voice_pack_cancel", { id });
export const verifyVoicePack = (id: string) => command("voice_pack_verify", { id });
export const uninstallVoicePack = (id: string) => command("voice_pack_uninstall", { id });
export const setVoiceStorage = (storage: string | null) => command("voice_pack_set_storage", { storage });
export const connectVoiceProvider = (engine: string, key: string) => command("voice_pack_set_key", { engine, key });
export const setVoiceSharing = (on: boolean) => command("voice_pack_set_sharing", { on });
export const setVoicePersona = (agent: string, voiceId: string, stereoPan: number | null) =>
  command("voice_pack_set_persona", { agent, voiceId, stereoPan });
export const declineVoicePack = (id: string, never: boolean) => command("voice_pack_decline", { id, never });
export const setVoiceOptions = (briefingModel: string, phonetics: Record<string, string>) =>
  command("voice_pack_set_options", { briefingModel, phonetics });

const readyState = (item: VoicePackItem) => item.state === "Installed" || item.state === "Active";

function stableHash(agent: string) {
  let hash = 0;
  for (const character of agent) hash = (31 * hash + character.codePointAt(0)!) >>> 0;
  return hash;
}

export function automaticPan(agent: string) {
  const known: Record<string, number> = { gpt: -0.35, claude: 0.35, gemini: 0, grok: -0.6, deepseek: 0.6 };
  return known[agent.split("-", 1)[0]] ?? ((stableHash(agent) % 7) - 3) * 0.18;
}

function promptForMissing(agent: string, name: string, profile: VoiceProfile, item: VoicePackItem) {
  if (!state) return;
  const engine = state.packs.find((entry) => entry.pack.id === item.pack.engine);
  const missing = [...new Set([engine && !readyState(engine) ? engine.pack.id : "", !readyState(item) ? item.pack.id : ""].filter(Boolean))];
  if (!missing.length) return;
  const id = missing[0];
  const declined = state.declined[id];
  if (prompted.has(id) || declined?.never || (declined && Date.now() - declined.last_install_declined_at < 60 * 60_000)) return;
  prompted.add(id);
  const event: VoicePackMissing = {
    agent, name, voice_id: profile.id, pack_ids: missing,
    pack_name: item.pack.category === "cloud" ? item.pack.name : engine?.pack.name ?? item.pack.name,
    cloud: item.pack.category === "cloud",
    installed_engines: state.packs.filter((entry) => entry.pack.kind === "engine" && readyState(entry)).map((entry) => entry.pack.id),
    missing_for_persona: missing, last_install_declined_at: declined?.last_install_declined_at ?? null,
  };
  window.dispatchEvent(new CustomEvent<VoicePackMissing>("voice_pack_missing", { detail: event }));
}

function pickPackVoice(agent: string, name: string, localOnly: boolean): VoiceProfile | null {
  if (!state) return null;
  // A specialist's generated blueprint cannot opt into sending speech to another computer.
  const specialist = specialistVoices.get(agent);
  const persona = specialist?.voice_id.startsWith("peer:") ? state.personas[agent] : specialist ?? state.personas[agent];
  const chosen = persona?.voice_id;
  if (chosen?.startsWith("peer:")) {
    // Native dispatch rechecks the selected host and its current shared capability. A saved
    // remote selection can recover after reconnect without a settings refresh or reinstall.
    return state.peer_voices?.find((voice) => voice.id === chosen) ?? { id: chosen, name: "Paired voice", lang: "" };
  }
  if (chosen) {
    const item = state.packs.find((entry) => entry.pack.voices.some((voice) => voice.id === chosen));
    const profile = item?.pack.voices.find((voice) => voice.id === chosen);
    if (item && profile) {
      if (item.ready && (item.pack.category !== "cloud" || !localOnly)) return profile;
      if (!item.ready) promptForMissing(agent, name, profile, item);
    }
  } else if (!persona && loadVoiceChoices()[agent]) {
    // Preserve explicit system-voice selections saved by older Consilium versions.
    return null;
  }
  const candidates = state.packs.filter((item) => item.pack.category === "local_fast" && item.ready && item.pack.voices.length);
  const kokoro = candidates.find((item) => item.pack.engine === "kokoro");
  const voices = kokoro?.pack.voices ?? candidates.flatMap((item) => item.pack.voices);
  if (voices.length) return voices[stableHash(agent) % voices.length];
  if (!chosen || !state.packs.some((item) => item.pack.voices.some((profile) => profile.id === chosen))) {
    const preferred = state.packs.find((item) => item.pack.id === "kokoro-voices");
    if (preferred?.pack.voices.length) promptForMissing(agent, name, preferred.pack.voices[0], preferred);
  }
  return null;
}

interface PcmChunk {
  sample_rate: number;
  pcm_base64: string;
  done: boolean;
}

/** Stream native PCM through WebAudio, with complete-file playback for unsupported WebViews. */
class NativePlayback implements PackPlayback {
  private readonly requestId = crypto.randomUUID();
  private audio: HTMLAudioElement | null = null;
  private url: string | null = null;
  private stopped = false;
  private paused = false;
  private begun = false;
  private failed = false;
  private pending = false;
  private context: AudioContext | null = null;
  private output: AudioNode | null = null;
  private streamDone = false;
  private streamDeadline: number | undefined;
  private playhead = 0;
  private sources = new Set<AudioBufferSourceNode>();
  private meter: ReturnType<typeof mediaPlayback.observe> | null = null;

  constructor(private readonly complete: (retry: boolean) => void) {}

  get started() { return this.begun; }

  async start(profile: VoiceProfile, text: string, pan: number) {
    try {
      const remote = profile.id.startsWith("peer:");
      const webAudio = await this.prepareStream(pan);
      if (this.stopped) return;
      this.pending = true;
      if (!remote && webAudio) {
        const onAudio = new Channel<PcmChunk>();
        onAudio.onmessage = (packet) => {
          if (this.stopped) return;
          try { this.receivePcm(packet); } catch { this.error(); }
        };
        await invoke("voice_synthesize_stream", { requestId: this.requestId, voiceId: profile.id, text, onAudio });
        this.pending = false;
        if (!this.stopped && !this.streamDone) {
          this.streamDeadline = window.setTimeout(() => { if (!this.streamDone) this.error(); }, 2500);
        }
        return;
      }
      const bytes = await invoke<ArrayBuffer>("voice_synthesize", { requestId: this.requestId, voiceId: profile.id, text });
      this.pending = false;
      if (this.stopped) return;
      if (remote && webAudio && this.context && this.output) {
        // Paired hosts transfer bounded complete WAV files, then playback uses the same stereo
        // output and pause/stop lifecycle as streamed speech.
        const buffer = await this.context.decodeAudioData(bytes.slice(0));
        if (this.stopped) return;
        const source = this.context.createBufferSource();
        source.buffer = buffer;
        source.connect(this.output);
        this.sources.add(source);
        this.streamDone = true;
        source.onended = () => {
          this.sources.delete(source);
          source.disconnect();
          this.finishStream();
        };
        source.start();
        if (!this.paused) this.begun = true;
        return;
      }
      const mime = profile.id.startsWith("elevenlabs/") ? "audio/mpeg" : "audio/wav";
      this.url = URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: mime }));
      const audio = this.audio = new Audio(this.url);
      audio.onplaying = () => { if (!this.stopped) this.begun = true; };
      audio.onended = () => { if (!this.stopped) this.complete(false); };
      audio.onerror = () => this.error();
      try { this.meter = mediaPlayback.observe(audio); } catch { /* The meter is optional. */ }
      if (!this.paused) this.play();
    } catch {
      this.pending = false;
      this.error();
    }
  }

  private async prepareStream(pan: number) {
    if (typeof AudioContext === "undefined") return false;
    let deadline: number | undefined;
    try {
      const context = this.context = new AudioContext();
      let output: AudioNode;
      if (typeof context.createStereoPanner === "function") {
        const panner = context.createStereoPanner();
        panner.pan.value = pan;
        output = panner;
      } else output = context.createGain();
      output.connect(context.destination);
      // Autoplay-restricted WebViews may leave resume() unresolved. Use their ordinary audio
      // element path instead of waiting indefinitely before requesting synthesis.
      const running = await Promise.race([
        context.resume().then(() => context.state === "running"),
        new Promise<boolean>((resolve) => { deadline = window.setTimeout(() => resolve(false), 650); }),
      ]);
      if (!running || this.stopped) throw new Error("WebAudio unavailable");
      this.output = output;
      if (this.paused) await context.suspend();
      return true;
    } catch {
      void this.context?.close().catch(() => undefined);
      this.context = null;
      this.output = null;
      return false;
    } finally { window.clearTimeout(deadline); }
  }

  private receivePcm(packet: PcmChunk) {
    const context = this.context;
    const output = this.output;
    if (!context || !output || this.streamDone) return;
    if (packet.done) {
      window.clearTimeout(this.streamDeadline);
      this.streamDone = true;
      this.finishStream();
      return;
    }
    const binary = atob(packet.pcm_base64);
    const sampleCount = binary.length / 2;
    if (!sampleCount || !Number.isInteger(sampleCount) || packet.sample_rate < 8000 || packet.sample_rate > 48000) {
      throw new Error("Invalid voice PCM chunk");
    }
    const buffer = context.createBuffer(1, sampleCount, packet.sample_rate);
    const samples = buffer.getChannelData(0);
    for (let index = 0; index < sampleCount; index++) {
      const raw = binary.charCodeAt(index * 2) | (binary.charCodeAt(index * 2 + 1) << 8);
      samples[index] = (raw >= 32768 ? raw - 65536 : raw) / 32768;
    }
    const source = context.createBufferSource();
    source.buffer = buffer;
    source.connect(output);
    this.sources.add(source);
    source.onended = () => {
      this.sources.delete(source);
      source.disconnect();
      this.finishStream();
    };
    const start = Math.max(context.currentTime + (this.playhead ? 0.015 : 0.12), this.playhead);
    source.start(start);
    this.playhead = start + buffer.duration;
    if (!this.paused) this.begun = true;
  }

  private finishStream() {
    if (this.stopped || !this.streamDone || this.sources.size) return;
    this.complete(!this.begun);
  }

  private play() {
    if (this.context) {
      void this.context.resume().then(() => { if (!this.stopped && !this.paused && this.sources.size) this.begun = true; }).catch(() => this.error());
    }
    void this.audio?.play().catch(() => { if (!this.paused) this.error(); });
  }

  private error() {
    if (this.stopped) return;
    if (this.paused && !this.begun) this.failed = true;
    else this.complete(!this.begun);
  }

  pause() {
    this.paused = true;
    this.audio?.pause();
    void this.context?.suspend().catch(() => undefined);
  }
  resume() {
    this.paused = false;
    if (this.failed) this.error();
    else this.play();
  }
  stop() {
    this.stopped = true;
    window.clearTimeout(this.streamDeadline);
    if (this.pending) void invoke("voice_cancel", { requestId: this.requestId }).catch(() => undefined);
    if (this.audio) {
      this.audio.onplaying = this.audio.onended = this.audio.onerror = null;
      this.audio.pause();
      this.audio.removeAttribute("src");
      this.audio.load();
      this.audio = null;
    }
    this.meter?.close();
    this.meter = null;
    for (const source of this.sources) {
      source.onended = null;
      try { source.stop(); } catch { /* Source may have ended already. */ }
      source.disconnect();
    }
    this.sources.clear();
    this.output?.disconnect();
    this.output = null;
    void this.context?.close().catch(() => undefined);
    this.context = null;
    if (this.url) URL.revokeObjectURL(this.url);
    this.url = null;
  }
}

function nativePlayback(agent: string, name: string, text: string, localOnly: boolean, complete: (retry: boolean) => void) {
  const profile = pickPackVoice(agent, name, localOnly);
  if (!profile || !IN_APP) return null;
  const pan = specialistVoices.get(agent)?.stereo_pan ?? state?.personas[agent]?.stereo_pan ?? automaticPan(agent);
  // Retry a different installed local engine before falling back to system speech. Never
  // retry with another cloud provider the persona did not select.
  const differentEngine = state?.packs.find((item) => item.ready && item.pack.category === "local_fast" &&
    item.pack.engine !== profile.id.split("/", 1)[0] && item.pack.voices.length)?.pack.voices[0];
  let active: NativePlayback;
  let paused = false;
  let stopped = false;
  function attempt(voice: VoiceProfile, alternate: VoiceProfile | undefined) {
    const playback = new NativePlayback((retry) => {
      if (stopped || active !== playback) return;
      if (retry && alternate) {
        playback.stop();
        attempt(alternate, undefined);
      } else complete(retry);
    });
    active = playback;
    if (paused) playback.pause();
    void playback.start(voice, text, pan);
  }
  attempt(profile, differentEngine);
  return {
    get started() { return active.started; },
    pause() { paused = true; active.pause(); },
    resume() { paused = false; active.resume(); },
    stop() { stopped = true; active.stop(); },
  };
}

interface PendingReply { agent: string; name: string; text: string; priority: number }
interface Briefing { should_speak: boolean; urgency: number; intent: string; summary: string }

/** Gives the spoken conversation one floor while preserving every original chat event in UI. */
export class VoiceDirector extends Speaker {
  private replies: PendingReply[] = [];
  private timer: number | undefined;
  private generation = 0;
  private briefingInFlight = false;
  private seen = new Set<string>();
  private recent: string[] = [];

  constructor(listener: (playback: VoicePlaybackState) => void) {
    super(listener, nativePlayback);
  }

  sayEvent(event: ChatEvent, name: string) {
    if (event.sender === "human") return;
    if (event.kind !== "message" && event.kind !== "error") return;
    this.accept(event.id, event.sender, name, event.text, event.kind, event.requests);
  }

  saySpecialist(result: SpecialistVoiceResult) {
    specialistVoices.set(result.agent, { voice_id: result.voice_id, stereo_pan: Math.max(-1, Math.min(1, result.stereo_pan)) });
    if (specialistVoices.size > 100) specialistVoices.delete(specialistVoices.keys().next().value!);
    this.accept(result.id, result.agent, result.role, result.text, "message");
  }

  private accept(id: string, agent: string, name: string, raw: string, kind: string, requests?: string[]) {
    if (this.seen.has(id)) return;
    this.seen.add(id);
    if (this.seen.size > 500) this.seen.delete(this.seen.values().next().value!);
    const text = sanitizeForSpeech(raw.slice(0, 12_000), state?.options.phonetics ?? DEFAULT_PHONETICS);
    if (isNoise(text)) return;
    const priority = speechPriority({ kind, text, requests });
    if (priority < 8 && this.recent.includes(text)) return;
    if (priority >= 8) {
      super.say(agent, name, limitBriefing(text), priority);
      return;
    }
    this.replies.push({ agent, name, text, priority });
    if (this.replies.length > 24) this.replies.shift();
    if (this.replies.length >= 12) { void this.flush(); return; }
    this.timer ??= window.setTimeout(() => { void this.flush(); }, 2500);
  }

  private async flush() {
    window.clearTimeout(this.timer);
    this.timer = undefined;
    if (this.briefingInFlight || !this.replies.length) return;
    this.briefingInFlight = true;
    const generation = this.generation;
    const replies = this.replies.splice(0, 12);
    const leader = replies.reduce((best, reply) => reply.priority > best.priority ? reply : best);
    const combined = new Set(replies.map((reply) => reply.agent)).size > 1;
    const name = combined ? "Council" : leader.name;
    let spoken = fallbackBriefing(replies.map((reply) => reply.text));
    let priority = leader.priority;
    try {
      if (IN_APP) {
        const messages = replies.map((reply) => reply.name + ": " + reply.text.slice(0, 1400));
        const briefing = await invoke<Briefing | null>("voice_briefing", { messages, recent: this.recent.map((text) => text.slice(0, 500)) });
        if (briefing) {
          if (!briefing.should_speak || briefing.intent === "pass") spoken = "";
          else if (briefing.summary.trim()) spoken = limitBriefing(sanitizeForSpeech(briefing.summary, state?.options.phonetics ?? DEFAULT_PHONETICS));
          priority = Math.max(priority, Math.min(10, briefing.urgency));
        }
      }
    } catch { /* The bounded offline briefing remains available. */ }
    if (generation === this.generation && spoken) {
      this.recent = [...this.recent, ...replies.map((reply) => reply.text)].slice(-6);
      super.say(leader.agent, name, spoken, priority);
    }
    this.briefingInFlight = false;
    if (this.replies.length && this.timer === undefined) this.timer = window.setTimeout(() => { void this.flush(); }, 2500);
  }

  override stop() {
    super.stop();
    window.clearTimeout(this.timer);
    this.timer = undefined;
    this.replies = [];
    this.generation++;
    this.seen.clear();
    this.recent = [];
    specialistVoices.clear();
  }
}
