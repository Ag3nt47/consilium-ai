import type { PlaybackSnapshot } from "./playback-spectrum.mjs";
export interface MediaPlaybackHub {
  observe(audio: HTMLAudioElement): { ready: Promise<boolean>; close(): void };
  subscribe(observer: (snapshot: PlaybackSnapshot | null) => void): () => void;
}
export function createMediaPlaybackHub(options?: Record<string, unknown>): MediaPlaybackHub;
export const mediaPlayback: MediaPlaybackHub;
export function measuredPlayback(native: PlaybackSnapshot | null, media: PlaybackSnapshot | null): PlaybackSnapshot | null;
