export interface SpeechSegment {
  type: "segment";
  samples: Float32Array;
  sampleRate: number;
  reason: "pause" | "limit";
}
export type SpeechSegmentEvent = { type: "speech-start" } | SpeechSegment;

export interface SpeechSegmenter {
  push(chunk: Float32Array): SpeechSegmentEvent[];
  /** Discards all captured speech and any incomplete input frame. */
  reset(): void;
}

export function createSpeechSegmenter(options: {
  sampleRate: number;
  pauseMs?: number;
  maxSeconds?: number;
  minSpeechMs?: number;
  preRollMs?: number;
  threshold?: number;
}): SpeechSegmenter;
