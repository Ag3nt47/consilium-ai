export type HarnessDoor = "scripting" | "command-line" | "remote-control";
export type HarnessSource = "built-in" | "own";
export type HarnessTried = "ran" | "script-only" | "not-run";
export type HarnessShow = "all" | "found" | "missing";

/** One adapter with what was found for it, as `app_harness.rs` sends it. */
export interface HarnessAdapter {
  id: string;
  name: string;
  door: HarnessDoor;
  source: HarnessSource;
  /** The program's path, when the app is on this computer. */
  found: string | null;
  version: string | null;
  /** The program said so ("asked"), or its install folder's name does ("folder"). */
  version_from: "asked" | "folder" | null;
  can: string[];
  /** The command form with its placeholders; null for an app that is only described. */
  command: string | null;
  script: string;
  result: string;
  cautions: string[];
  /** Which part of the command form is not certain; null when all of it is. */
  unverified: string | null;
  tried: HarnessTried;
}

/** An adapter file that was not accepted. It is never shown to an AI. */
export interface HarnessRefused {
  file: string;
  reason: string;
}

export interface HarnessView {
  /** The folder the person's own adapters are read from. */
  folder: string;
  /** When the apps were last looked for, in milliseconds since 1970. */
  scanned_at: number;
  adapters: HarnessAdapter[];
  refused: HarnessRefused[];
  /** Exactly what the AIs are told; empty when no app was found. */
  guidance: string;
}

export const DOORS: { id: HarnessDoor; label: string; about: string }[];
export const SHOWS: { id: HarnessShow; label: string }[];
export function doorLabel(id: string): string;
export function doorAbout(id: string): string;
export function sourceLabel(source: string): string;
export function stateLabel(adapter: HarnessAdapter): string;
export function versionWords(adapter: HarnessAdapter): string;
export function triedWords(adapter: HarnessAdapter): string;
export function triedMark(adapter: HarnessAdapter): string;
export function sortAdapters(adapters: HarnessAdapter[]): HarnessAdapter[];
export function filterAdapters(adapters: HarnessAdapter[], filter?: { show?: HarnessShow; text?: string }): HarnessAdapter[];
export function summaryWords(view: HarnessView | null | undefined): string;
export function lookedWords(scannedAt: number, now?: number): string;
export function guidanceWords(view: HarnessView | null | undefined): string;
