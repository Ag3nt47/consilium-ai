import type { OllamaDiagnosis, OllamaDown } from "./api";
export type OllamaAction = "restart" | "off" | "diagnose";
export function ollamaCard(down: OllamaDown): { title: string; text: string; actions: { id: OllamaAction; label: string; main?: boolean }[] };
export function helpRequest(down: OllamaDown, found: OllamaDiagnosis): string;
