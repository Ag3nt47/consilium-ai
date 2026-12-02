import { invoke } from "@tauri-apps/api/core";
import { IN_APP } from "./api";
import { OS } from "./platform";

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

  constructor(private readonly complete: (retryLocally: boolean) => void) {}

  get started(): boolean {
    return this.begun;
  }

  async start(voice: Voice, text: string) {
    try {
      const bytes = await invoke<ArrayBuffer>("synthesize_azure_speech", { voice, text });
      if (this.stopped) return;
      this.url = URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: "audio/mpeg" }));
      const audio = this.audio = new Audio(this.url);
      audio.onplaying = () => { this.begun = true; };
      audio.onended = () => this.complete(false);
      audio.onerror = () => this.handleError();
      if (!this.paused) this.play();
    } catch {
      this.handleError();
    }
  }

  private play() {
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

  stop() {
    this.stopped = true;
    if (this.audio) {
      this.audio.onplaying = this.audio.onended = this.audio.onerror = null;
      this.audio.pause();
      this.audio.removeAttribute("src");
      this.audio.load();
      this.audio = null;
    }
    if (this.url) {
      URL.revokeObjectURL(this.url);
      this.url = null;
    }
  }
}
