import type { MicrophoneHub } from "./microphone.mjs";

export interface PcmListener {
  readonly running: boolean;
  start(): Promise<boolean>;
  stop(): void;
}

export function createPcmListener(options: {
  microphone: MicrophoneHub;
  transcribe: (
    requestId: string,
    samples: Float32Array,
    sampleRate: number,
  ) => Promise<{ request_id: string; text: string }>;
  cancel: (requestId: string) => unknown;
  workletUrl: string;
  pauseMs?: number;
  requestId?: () => string;
  createNode?: (context: AudioContext) => AudioWorkletNode;
}, callbacks: {
  onTranscript(text: string): void;
  onError(message: string): void;
  onSpeechStart?(): void;
}): PcmListener;
