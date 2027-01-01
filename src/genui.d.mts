import type { ExtraKinds, ExtraWidgetType } from "./cards/index.mjs";
export type LifecycleState = "loading" | "partial" | "ready" | "stale" | "error";
export type ThemeOverride = "app" | "light" | "dark";
export type WidgetType = "chart" | "diff" | "approval" | "tree" | "diagram" | "model" | "map" | "table" | "kanban" | "timeline" | "matrix" | "stats" | "poll" | "form" | "steps" | "dashboard" | "film" | "drawings" | "anime" | ExtraWidgetType;

export interface ChartData {
  kind: "line" | "area" | "bar" | "scatter";
  categories: string[] | null;
  series: { name: string; points: { x: number; y: number | null }[] }[];
  xLabel: string;
  yLabel: string;
  unit: string;
}
export interface DiffData { subject: string; changes: { id: string; heading: string; before: string; after: string; note: string }[] }
export interface ApprovalData { action: string; risk: "low" | "medium" | "high"; command: string; details: string[]; blastRadius: string; rollback: string }
export type NodeStatus = "queued" | "running" | "paused" | "blocked" | "failed" | "done";
export interface TreeNode { id: string; label: string; parent: string | null; owner: string; status: NodeStatus; note: string }
export interface TreeData { nodes: TreeNode[] }
export interface DiagramData { language: "mermaid"; code: string; caption: string }

type Triple = [number, number, number];
interface PartBase {
  id: string; name: string; parent: string | null; scenery: boolean; position: Triple; rotation: Triple; offset: Triple; scale: Triple; color: string;
  color2: string; pattern: "none" | "stripes" | "spots" | "scales" | "checker" | "hide" | "noise"; patternScale: number; roughness: number; metalness: number;
  glow: boolean; opacity: number; face: FaceStyle | null;
}
export type FaceMood = "neutral" | "gentle" | "happy" | "joy" | "sad" | "crying" | "worried" | "afraid" | "surprised" | "determined" | "angry" | "awe" | "calm";
export const FACE_MOODS: readonly FaceMood[];
/** The shape of a mouth that is speaking. */
export type SpokenShape = "a" | "i" | "u" | "e" | "o" | "m";
export interface FaceStyle {
  skin: string; eyes: string; glint: string; lines: string; brows: string; blush: string; shape: "round" | "soft" | "sharp" | "bead";
  size: number; gap: number; height: number; mouth: number; brow: number; freckles: boolean;
}
/** Keys of `[seconds, x, y, z]`. */
export type ModelKeys = [number, number, number, number][];
export interface ModelClip {
  id: string; name: string; duration: number; loop: boolean;
  /** Slow away from each key and slow into the next. */
  ease: boolean;
  tracks: { part: string; rotation: ModelKeys | null; position: ModelKeys | null; scale: ModelKeys | null }[];
  events: { at: number; sound: string }[];
}
export type SoundWave = "sine" | "square" | "sawtooth" | "triangle" | "noise";
export interface SoundLayer {
  wave: SoundWave; from: number; to: number; start: number; length: number; volume: number; attack: number; release: number;
  filter: { type: "lowpass" | "highpass" | "bandpass"; from: number; to: number } | null;
  vibrato: { rate: number; depth: number } | null;
}
export interface ModelSound { id: string; name: string; duration: number; layers: SoundLayer[] }
export interface ModelMusic {
  name: string; tempo: number; beats: number; volume: number; echo: number;
  tracks: { wave: Exclude<SoundWave, "noise"> | "kick" | "snare" | "hat"; volume: number; attack: number; release: number; pluck: boolean; notes: { beat: number; midi: number; beats: number }[] }[];
}
export function noteNumber(value: unknown): number | null;
export type ModelPart = PartBase & (
  | { shape: "box"; size: [number, number, number] }
  | { shape: "sphere"; radius: number }
  | { shape: "cylinder"; radius: number; radiusTop: number; height: number }
  | { shape: "cone"; radius: number; height: number }
  | { shape: "capsule"; radius: number; height: number }
  | { shape: "torus"; radius: number; tube: number }
  | { shape: "lathe"; profile: [number, number][] }
  | { shape: "extrude"; outline: [number, number][]; depth: number }
  | { shape: "loft"; path: [number, number, number, number, number][]; side?: [number, number, number]; level?: boolean }
);
export interface ModelData {
  units: string; note: string; parts: ModelPart[];
  detail: "low" | "medium" | "high"; shading: "smooth" | "flat"; ground: boolean;
  style: ModelStyle;
  scene: Surroundings | null;
  camera: { from: Triple; to: Triple } | null;
  animations: ModelClip[]; sounds: ModelSound[]; music: ModelMusic | null;
}
export type ModelStyle = "realistic" | "cartoon" | "anime";
/** The world around a model or a shot. An empty colour is one that was not given. */
export interface Surroundings {
  sky: [string, string] | null; sun: Triple | null; shadows: boolean; water: { level: number; color: string } | null; haze: number; light: number;
  sunColor: string; shade: string; stars: number; disc: boolean;
}
/** Keys of `[seconds, ...value]` within a shot. */
export type FilmKeys = number[][];
export interface FilmAct { at: number; play: string | null; speed: number; from: number; face: FaceMood | null; look: [number, number] | null; shut: boolean }
export interface FilmActor { who: string; at: FilmKeys; turn: FilmKeys; tilt: Triple; size: FilmKeys; glow: FilmKeys; on: { who: string; part: string } | null; acts: FilmAct[] }
export interface FilmSay { at: number; seconds: number; who: string | null; text: string; as: "subtitle" | "bubble" | "title" | "caption"; quiet: boolean }
export interface FilmEffect { kind: "speed" | "focus" | "impact" | "flash" | "petals" | "snow" | "rain" | "sparkles" | "fade"; at: number; seconds: number; color: string; amount: number; x: number; y: number; angle: number }
export interface FilmShot {
  id: string; title: string; seconds: number; set: string | null; scene: Partial<Surroundings>; light: FilmKeys; actors: FilmActor[];
  camera: { from: FilmKeys; to: FilmKeys; zoom: FilmKeys; roll: FilmKeys; shake: number; ease: boolean };
  cut: "cut" | "dissolve" | "black" | "white" | "wipe"; cutSeconds: number; say: FilmSay[]; effects: FilmEffect[]; sounds: { at: number; sound: string; volume: number }[]; note: string;
}
export interface FilmMember { id: string; widget: string; name: string; color: string; voice: number | null }
export interface FilmData {
  note: string; style: ModelStyle; sketch: boolean; twos: boolean; glow: number; seconds: number;
  cast: FilmMember[]; shots: FilmShot[]; sounds: ModelSound[]; music: ModelMusic | null;
}
export interface MapData { latitude: number; longitude: number; zoom: number; label: string }

export interface TableData { columns: string[]; rows: (string | number)[][]; caption: string }
export interface KanbanData { columns: { id: string; title: string; cards: { id: string; title: string; owner: string; note: string; tag: string }[] }[] }
export interface TimelineData { items: { id: string; label: string; start: string; end: string; owner: string; status: NodeStatus; milestone: boolean }[] }
export type CellState = "pass" | "fail" | "warn" | "skip" | "running" | "none";
export interface MatrixData { columns: string[]; rows: { label: string; cells: { state: CellState; text: string }[] }[] }
export interface StatsData { items: { label: string; value: string | number; unit: string; percent: number | null; state: "ok" | "warn" | "bad" | "none"; note: string }[] }
export interface PollData { question: string; multiple: boolean; options: { id: string; label: string; note: string }[] }
export interface FormField { id: string; label: string; kind: "text" | "textarea" | "number" | "select" | "checkbox"; options: string[]; value: string | number | boolean; placeholder: string; required: boolean }
export interface FormData { intro: string; submit: string; fields: FormField[] }
export type DashboardHeight = "auto" | "short" | "medium" | "tall";
/** A layout: each item names another card of the same conversation by its `widget_id`. */
export interface DashboardItem { widget: string; span: number; height: DashboardHeight }
export interface DashboardData { columns: number; items: DashboardItem[]; note: string }
/** What one cell of a dashboard shows now (see `dashboardCells`). */
export type DashboardCell = DashboardItem & (
  | { state: "card"; type: WidgetType; version: number; sender: string; source: string }
  | { state: "missing" | "failed" | "nested"; reason: string }
);
export interface StepsData { steps: { id: string; title: string; state: "done" | "doing" | "todo" | "failed" | "skipped"; command: string; output: string; seconds: number | null }[] }

/** One flat shape of a drawing: a filled path, an inked line, or a soft dab. */
export interface CelShape { d?: string; fill: string; ink: string; width: number; taper: number; alpha: number; blend: string; rims: { ink: string; width: number }[]; inside: CelShape[]; soft?: { x: number; y: number; rx: number; ry: number; turn: number } }
export interface DrawingPart { id: string; parent: string | null; pivot: number[]; sway: { degrees: number; seconds: number; phase: number } | null; shapes: CelShape[] | null; cels: Record<string, CelShape[]> | null; shows: string }
export interface Drawing { id: string; name: string; note: string; box: number[]; origin: number[]; parts: DrawingPart[] }
export type CelColour = string | { from: number[]; to?: number[]; radius?: number; stops: (number | string)[][] };
export interface DrawingsData { note: string; paper: string; palette: Record<string, CelColour>; drawings: Drawing[] }
export interface AnimeLayer { id: string; sheet: string; drawing: string; origin: number[] | null; from: number; until: number; depth: number | null; flip: 1 | -1; smooth: boolean; over: boolean; blend: string; wind: number; timing: string; keys: number[][]; cels: [number, string, string][]; moves: Record<string, { keys: number[][]; timing: string }>; blink: { part: string; cel: string; every: number; offset: number } | null; talk: { part: string; cels: string[] } | null }
export interface AnimeSay { id: string; at: number; seconds: number; by: string; text: string; en: string }
export interface AnimeShot { id: string; title: string; note: string; seconds: number; paper: string; camera: { keys: number[][]; timing: string; shake: number[][] }; layers: AnimeLayer[]; say: AnimeSay[]; effects: FilmShot["effects"]; sounds: { at: number; sound: string; volume: number }[] }
export interface AnimeData { note: string; pencil: boolean; seconds: number; sheets: { id: string; widget: string }[]; shots: AnimeShot[]; sounds: ModelSound[]; songs: (ModelMusic & { id: string })[]; music: { song: string; from: number; to: number; volume: number }[] }

interface WidgetBase { origin?: { eventId: string; source: string }; id: string; version: number; title: string; state: LifecycleState; run: string; theme: ThemeOverride; message: string }
export type Widget =
  | (WidgetBase & { type: "chart"; data: ChartData | null })
  | (WidgetBase & { type: "diff"; data: DiffData | null })
  | (WidgetBase & { type: "approval"; data: ApprovalData | null })
  | (WidgetBase & { type: "tree"; data: TreeData | null })
  | (WidgetBase & { type: "diagram"; data: DiagramData | null })
  | (WidgetBase & { type: "model"; data: ModelData | null })
  | (WidgetBase & { type: "map"; data: MapData | null })
  | (WidgetBase & { type: "table"; data: TableData | null })
  | (WidgetBase & { type: "kanban"; data: KanbanData | null })
  | (WidgetBase & { type: "timeline"; data: TimelineData | null })
  | (WidgetBase & { type: "matrix"; data: MatrixData | null })
  | (WidgetBase & { type: "stats"; data: StatsData | null })
  | (WidgetBase & { type: "poll"; data: PollData | null })
  | (WidgetBase & { type: "form"; data: FormData | null })
  | (WidgetBase & { type: "steps"; data: StepsData | null })
  | (WidgetBase & { type: "dashboard"; data: DashboardData | null })
  | (WidgetBase & { type: "film"; data: FilmData | null })
  | (WidgetBase & { type: "drawings"; data: DrawingsData | null })
  | (WidgetBase & { type: "anime"; data: AnimeData | null })
  | { [Kind in ExtraWidgetType]: WidgetBase & { type: Kind; data: ExtraKinds[Kind] | null } }[ExtraWidgetType];

export interface WidgetAuthor {
  version: number; sender: string; eventId: string; conversation?: string; via?: string; sourceEvent?: string;
}
export interface ActionEvent { recipient?: { agent: string; event: string; node: string; handle: string }; widget_id: string; version: number; action: string; payload: Record<string, unknown>; key: string }
export interface SentAction extends ActionEvent { at: number }
export interface WidgetIndex {
  latest: Map<string, WidgetAuthor>;
  sent: Map<string, SentAction[]>;
  /** The whole source of each version by `id@version`, and of each edit by `editKey`. */
  sources: Map<string, string>;
  /** Why an edit could not be applied, by `editKey`. */
  failed: Map<string, string>;
  /** The type of each widget's newest version, by widget id. */
  types: Map<string, WidgetType>;
  /** Why a widget that was written out and has no good version failed its check, by widget id. */
  broken: Map<string, string>;
}
export type DispatchResult =
  | { ok: true; repeated?: true }
  | { ok: false; reason: "missing-author" | "unknown-action" | "not-ready" | "superseded" | "answered" | "failed" };

export const WIDGET_LANGUAGES: Set<string>;
export const MAX_WIDGET_BYTES: number;
export const LIFECYCLE_STATES: readonly LifecycleState[];
export const THEME_OVERRIDES: readonly ThemeOverride[];
export const ACTION_PREFIX: string;
export const DASHBOARD_HEIGHTS: readonly DashboardHeight[];
export const FILM_CUTS: readonly string[];
export const FILM_EFFECTS: readonly string[];
export const FILM_WORDS: readonly string[];
/** Each cast member with the source of its model card, or why there is none. */
export function filmCast(data: FilmData, index: WidgetIndex): (FilmMember & { source: string; reason: string })[];
/** The cards of drawings a film is played from, with the source of each or why there is none. */
export function animeSheets(data: AnimeData, index: WidgetIndex): { id: string; widget: string; source: string; reason: string }[];
export function dashboardCells(data: DashboardData, index: WidgetIndex): DashboardCell[];
export const CORE_WIDGET_TYPES: Record<Exclude<WidgetType, ExtraWidgetType>, { label: string; actions: Record<string, { once?: boolean }> }>;
export const WIDGET_TYPES: Record<WidgetType, { label: string; actions: Record<string, { once?: boolean }> }>;
export function isWidgetLanguage(language: unknown): boolean;
export const WIDGET_EDIT_LANGUAGES: Set<string>;
export function isWidgetEditLanguage(language: unknown): boolean;
export function editKey(eventId: string, widgetId: string, version: number): string;
export function readWidgetEdit(source: string): { ok: true; edit: { id: string; version: number; remove: unknown[]; set: Record<string, unknown> } } | { ok: false; error: string };
export function applyWidgetEdit(baseSource: string, editSource: string): { ok: true; source: string; id: string; version: number } | { ok: false; error: string };
export function parseWidget(source: string): { ok: true; widget: Widget } | { ok: false; error: string };
export function widgetFallback(source: string, error: string): { title: string; reason: string; lines: string[] };
export function widgetText(widget: Widget): string[];
export const CHANGE_ACTION: "request_change";
export function chartCsv(data: ChartData): string;
export function tableCsv(data: TableData): string;
export class WidgetReplyError extends Error {
  constructor(reason: Exclude<DispatchResult, { ok: true }>["reason"]);
}
export function currentWidget(index: WidgetIndex, widget: Widget): boolean;
export function actionEvent(widget: Widget, action: string, payload?: Record<string, unknown>): ActionEvent | null;
export function actionLine(event: ActionEvent): string;
export function readActionLine(text: string): ActionEvent | null;
export function indexWidgets(events: readonly { id: string; sender: string; kind: string; text: string; ts: number; conversation?: string; via?: string | null; source_event?: string | null }[]): WidgetIndex;
export function createActionRouter(options: {
  index: () => WidgetIndex;
  pending?: Set<string>;
  deliver: (event: ActionEvent, widget: Widget) => unknown;
}): { dispatch(widget: Widget, action: string, payload?: Record<string, unknown>): Promise<DispatchResult> };
