import type { ModelClip, ModelMusic, ModelSound } from "./genui.mjs";

type AnyAudioContext = BaseAudioContext;

export const SAMPLE_RATE: number;
export function noteFrequency(midi: number): number;
export function musicSeconds(music: ModelMusic): number;
export function noiseSamples(length?: number, seed?: number): Float32Array;
export function scheduleSound(context: AnyAudioContext, out: AudioNode, sound: Pick<ModelSound, "layers">, when: number, volume?: number): void;
export function scheduleMusic(context: AnyAudioContext, out: AudioNode, music: ModelMusic, when: number, volume?: number): number;
export function encodeWav(channels: Float32Array[], sampleRate?: number): Uint8Array;
export function renderWav(seconds: number, schedule: (context: AnyAudioContext, out: AudioNode) => void): Promise<Uint8Array>;
export function soundWav(sound: ModelSound): Promise<Uint8Array>;
export function musicWav(music: ModelMusic): Promise<Uint8Array>;
export function eventsBetween(clip: Pick<ModelClip, "duration" | "loop" | "events">, from: number, to: number): { sound: string; at: number }[];
