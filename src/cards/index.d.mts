import type { SentAction } from "../genui.mjs";

/** One line for each kind in index.mjs: its name, and what its check returns as `data`. */
export interface ExtraKinds {
  decision: DecisionData;
  heatmap: HeatmapData;
  network: NetworkData;
}
export interface DecisionData { question: string; criteria: { id: string; label: string; weight: number }[]; options: { id: string; label: string; note: string; scores: Record<string, number> }[] }
export interface HeatmapData { columns: string[]; rows: { label: string; values: (number | null)[] }[]; unit: string; low: number | null; high: number | null; caption: string }
export interface NetworkData { nodes: { id: string; label: string; note: string; tone: "plain" | "good" | "busy" | "info" | "warn" | "bad" | "off" }[]; edges: { from: string; to: string; label: string }[] }
export type ExtraWidgetType = keyof ExtraKinds;

/** What the body of a kind is given. `data` has passed the kind's own check. */
export interface CardBodyProps<Data = Record<string, unknown>> {
  data: Data;
  title: string;
  /** What was already sent from this version, and the one of these that settled it. */
  sent: readonly SentAction[];
  answer: SentAction | undefined;
  /** Nothing may be sent: the card is still loading, out of date or failed. */
  locked: boolean;
  /** Sends one of the kind's own `actions` to the AI that drew the card. */
  send: (action: string, payload?: Record<string, unknown>) => Promise<boolean>;
}

type Checked = { ok: true; data: Record<string, unknown> } | { ok: false; error: string };
/** The readers of genui.mjs. Each returns something safe to draw, or an empty value. */
export interface CardKit {
  isObject(value: unknown): value is Record<string, unknown>;
  line(value: unknown, limit: number): string;
  block(value: unknown, limit: number): string;
  number(value: unknown): number | null;
  bad(error: string): { ok: false; error: string };
  ID: RegExp;
  idList(value: unknown, most: number, what: string, build: (raw: Record<string, unknown>, id: string) => unknown): { ok: true; list: unknown[] } | { ok: false; error: string };
  cell(value: unknown): string | number;
  names(value: unknown, most: number): string[];
  hex(value: unknown): string;
  within(value: unknown, low: number, high: number, fallback: number): number;
}
export interface CardKind {
  type: string; guidance: string; example: Record<string, unknown>; refused: Record<string, unknown>;
  make(kit: CardKit): { label: string; actions: Record<string, { once?: boolean }>; check(data: Record<string, unknown>): Checked; text(data: never): string[] };
}
export const EXTRA_KINDS: readonly CardKind[];
export function extraWidgetTypes(kit: CardKit, taken?: object, kinds?: readonly CardKind[]): Record<string, ReturnType<CardKind["make"]>>;
