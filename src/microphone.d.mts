export interface MicrophoneSnapshot {
  readonly stream: MediaStream;
  readonly context: AudioContext;
  readonly analyser: AnalyserNode;
}
export interface MicrophoneLease extends MicrophoneSnapshot {
  release(): void;
}
export interface MicrophoneHub {
  acquire(signal?: AbortSignal): Promise<MicrophoneLease>;
  getCurrent(): MicrophoneSnapshot | null;
  subscribe(observer: (capture: MicrophoneSnapshot | null) => void): () => void;
}
export function createMicrophoneHub(options?: {
  getUserMedia?: () => Promise<MediaStream>;
  createContext?: () => AudioContext;
}): MicrophoneHub;
export const microphone: MicrophoneHub;
export function fillSpectrumBands(frequencies: Uint8Array, levels: Uint8Array): void;
