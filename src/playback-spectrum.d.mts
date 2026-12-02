export const PLAYBACK_BAND_COUNT: 24;
export const SILENT_PLAYBACK_BANDS: readonly number[];

export interface PlaybackSnapshot {
  state: "waiting" | "running" | "unavailable";
  bands: readonly number[];
  peak: number;
}

export function watchPlaybackSpectrum(
  transport: {
    listen: (onFrame: (event: unknown) => void) => Promise<() => void>;
    start: () => Promise<unknown>;
    stop: (leaseId: string) => Promise<unknown>;
  },
  onSnapshot: (snapshot: PlaybackSnapshot) => void,
): () => void;
