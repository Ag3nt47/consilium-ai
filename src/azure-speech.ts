import { invoke } from "@tauri-apps/api/core";
import { IN_APP } from "./api";
import { OS } from "./platform";
import { mediaPlayback } from "./media-playback-spectrum.mjs";

const customVoices = ["amanda", "cora", "christopher", "brandon", "davis", "samuel"] as const;
type Voice = "ava" | "ryan" | "andrew" | "brian" | "jenny" | typeof customVoices[number];
const providerVoices = new Map<string, Voice>([
  ["gpt", "ava"], ["claude", "ryan"], ["gemini", "andrew"], ["grok", "brian"], ["deepseek", "jenny"],
]);

export const azureSpeechAvailable = IN_APP && OS === "windows";
let speechRegion: string | null = null;
let loadSettings: Promise<void> | null = null;

export async function azureSpeechRegion(): Promise<string | null> {
  if (!azureSpeechAvailable) return null;
  loadSettings ??= invoke<string | null>("azure_speech_region")
    .then((region) => { speechRegion = region; })
    .catch(() => { loadSettings = null; });
  await loadSettings;
  return speechRegion;
}

export async function saveAzureSpeech(region: string | null, key?: string): Promise<string | null> {
  await azureSpeechRegion();
  speechRegion = await invoke<string | null>("set_azure_speech", { region, key: region === null ? undefined : key });
  return speechRegion;
}

function presetFor(agent: string): Voice {
  const preferred = providerVoices.get(agent.split("-", 1)[0]);
  if (preferred) return preferred;
  let hash = 0;
  for (const character of agent) {
    hash = (hash * 31 + (character.codePointAt(0) ?? 0)) >>> 0;
  }
  return customVoices[hash % customVoices.length];
}

export function azureVoiceName(agent: string): string {
  const name = presetFor(agent);
  return name[0].toUpperCase() + name.slice(1);
}

export function azureVoiceFor(agent: string, chosen: string | undefined): Voice | null {
  return speechRegion && !chosen ? presetFor(agent) : null;
}

/** Plays the result in this WebView so the speaker, interrupt controls and audio meter share it. */
export class AzurePlayback {
  private audio: HTMLAudioElement | null = null;
  private url: string | null = null;
  private stopped = false;
  private paused = false;
  private begun = false;
  private failed = false;
  private prepared = false;
  private meter: ReturnType<typeof mediaPlayback.observe> | null = null;

  constructor(private readonly complete: (retryLocally: boolean) => void) {}

  get started(): boolean {
    return this.begun;
  }

  async start(voice: Voice, text: string) {
    try {
      const bytes = await invoke<ArrayBuffer>("synthesize_azure_speech", { voice, text });
      if (this.stopped) return;
      this.url = URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: "audio/mpeg" }));
      const makeAudio = () => {
        const audio = new Audio(this.url!);
        audio.onplaying = () => { if (!this.stopped && this.audio === audio) this.begun = true; };
        audio.onended = () => { if (!this.stopped && this.audio === audio) this.complete(false); };
        audio.onerror = () => { if (!this.stopped && this.audio === audio) this.handleError(); };
        return audio;
      };
      this.audio = makeAudio();
      const meter = this.meter = mediaPlayback.observe(this.audio);
      const measured = await meter.ready;
      if (this.stopped || this.meter !== meter) return;
      if (!measured) {
        // A MediaElementSource cannot be detached back into plain HTML playback.
        // Discard the never-played element on analysis failure, preserving the Blob.
        this.clearAudio();
        this.audio = makeAudio();
      }
      this.prepared = true;
      if (!this.paused) this.play();
    } catch {
      this.handleError();
    }
  }

  private play() {
    if (!this.prepared) return;
    void this.audio?.play().catch(() => {
      if (!this.paused) this.handleError();
    });
  }

  private handleError() {
    if (this.stopped) return;
    // An interruption can pause a reply before its audio arrives. Wait for Resume before retrying.
    if (this.paused && !this.begun) this.failed = true;
    else this.complete(!this.begun);
  }

  pause() {
    this.paused = true;
    this.audio?.pause();
  }

  resume() {
    this.paused = false;
    if (this.failed) this.handleError();
    else this.play();
  }

  private clearAudio() {
    if (this.audio) {
      this.audio.onplaying = this.audio.onended = this.audio.onerror = null;
      this.audio.pause();
      this.audio.removeAttribute("src");
      this.audio.load();
      this.audio = null;
    }
  }

  stop() {
    this.stopped = true;
    this.clearAudio();
    this.meter?.close();
    this.meter = null;
    if (this.url) {
      URL.revokeObjectURL(this.url);
      this.url = null;
    }
  }
}
