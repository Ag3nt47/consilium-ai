import { invoke } from "@tauri-apps/api/core";

export interface TranscriptionStatus {
  installed: boolean;
  downloading: boolean;
  downloaded_bytes: number;
  total_bytes: number;
  model: string;
}

export interface PcmTranscript {
  request_id: string;
  text: string;
  audio_ms: number;
}

export function getTranscriptionStatus(): Promise<TranscriptionStatus> {
  return invoke<TranscriptionStatus>("transcription_status");
}

/** Called only when the person chooses the one-time model download. */
export function installTranscriptionModel(): Promise<TranscriptionStatus> {
  return invoke<TranscriptionStatus>("transcription_install_model");
}

export function transcribePcm(
  requestId: string,
  samples: Float32Array,
  sampleRate: number,
): Promise<PcmTranscript> {
  return invoke<PcmTranscript>("transcribe_pcm", {
    requestId,
    samples: Array.from(samples),
    sampleRate,
  });
}

export function cancelTranscription(requestId: string): Promise<boolean> {
  return invoke<boolean>("cancel_transcription", { requestId });
}
