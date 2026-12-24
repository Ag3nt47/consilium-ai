export type LifecycleState = "loading" | "partial" | "ready" | "stale" | "error";
export type ThemeOverride = "app" | "light" | "dark";
export type WidgetType = "chart" | "diff" | "approval" | "tree" | "diagram" | "model" | "map" | "table" | "kanban" | "timeline" | "matrix" | "stats" | "poll" | "form" | "steps";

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

interface PartBase { name: string; position: [number, number, number]; rotation: [number, number, number]; color: string }
export type ModelPart = PartBase & (
  | { shape: "box"; size: [number, number, number] }
  | { shape: "sphere"; radius: number }
  | { shape: "cylinder"; radius: number; radiusTop: number; height: number }
  | { shape: "cone"; radius: number; height: number }
  | { shape: "capsule"; radius: number; height: number }
  | { shape: "torus"; radius: number; tube: number }
  | { shape: "lathe"; profile: [number, number][] }
  | { shape: "extrude"; outline: [number, number][]; depth: number }
);
export interface ModelData { units: string; note: string; parts: ModelPart[] }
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
export interface StepsData { steps: { id: string; title: string; state: "done" | "doing" | "todo" | "failed" | "skipped"; command: string; output: string; seconds: number | null }[] }

interface WidgetBase { id: string; version: number; title: string; state: LifecycleState; run: string; theme: ThemeOverride; message: string; digest: string }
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
  | (WidgetBase & { type: "steps"; data: StepsData | null });

/** Who drew a card. `via` names the linked computer that AI is on, when it is not this one. */
export interface WidgetAuthor { sender: string; via?: string | null }
export interface ActionEvent { widget_id: string; version: number; card: string; action: string; payload: Record<string, unknown>; key: string }
export interface SentAction extends ActionEvent { at: number }
export interface WidgetIndex {
  latest: Map<string, { version: number; card: string }>;
  newest: Map<string, string>;
  /** By card (`cardRef`). */
  sent: Map<string, SentAction[]>;
}
export type DispatchResult =
  | { ok: true; repeated?: true }
  | { ok: false; reason: "unknown-action" | "not-ready" | "superseded" | "answered" | "failed" };

export const WIDGET_LANGUAGES: Set<string>;
export const MAX_WIDGET_BYTES: number;
export const LIFECYCLE_STATES: readonly LifecycleState[];
export const THEME_OVERRIDES: readonly ThemeOverride[];
export const ACTION_PREFIX: string;
export const WIDGET_TYPES: Record<WidgetType, { label: string; actions: Record<string, { once?: boolean }> }>;
export function isWidgetLanguage(language: unknown): boolean;
export function parseWidget(source: string): { ok: true; widget: Widget } | { ok: false; error: string };
export function widgetFallback(source: string, error: string): { title: string; reason: string; lines: string[] };
export function widgetText(widget: Widget): string[];
export const CHANGE_ACTION: "request_change";
export function chartCsv(data: ChartData): string;
export function tableCsv(data: TableData): string;
export function cardRef(event: { id: string; source_event?: string | null }, widget: Widget): string;
export function isReplaced(index: WidgetIndex, widget: Widget, card: string, author: WidgetAuthor): boolean;
export function actionEvent(widget: Widget, card: string, action: string, payload?: Record<string, unknown>): ActionEvent | null;
export function actionLine(event: ActionEvent, author?: WidgetAuthor): string;
export function readActionLine(text: string): ActionEvent | null;
export function indexWidgets(events: readonly { id: string; sender: string; kind: string; text: string; ts: number; via?: string | null; source_event?: string | null }[]): WidgetIndex;
export function createActionRouter(options: {
  index: () => WidgetIndex;
  deliver: (event: ActionEvent, author: WidgetAuthor) => unknown;
}): { dispatch(widget: Widget, card: string, author: WidgetAuthor, action: string, payload?: Record<string, unknown>): Promise<DispatchResult> };
