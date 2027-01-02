import { Component, createContext, Fragment, lazy, Suspense, useContext, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ComponentType, type CSSProperties, type ReactNode } from "react";
import { save as saveDialog } from "@tauri-apps/plugin-dialog";
import { api, saveTextFile } from "./api";
import { forget, putInPlace, type MadeFile } from "./made-file";
import { IN_SHELL } from "./demo-guard.mjs";
import { CardReveal, nestedRevealStyle } from "./CardReveal";
import { netrunnerNestedWritingDelay } from "./card-writing.mjs";
import { CardWriting } from "./typed";
import { createCardHud } from "./card-hud.mjs";
import { CardFocus, useCardFocus } from "./card-focus";
import { cardWindow } from "./card-scene.mjs";
import { diagramPng } from "./diagram-hud.mjs";
import { orderConversationEvents } from "./conversation-events.mjs";
import { clock } from "./fmt";
import {
  CHANGE_ACTION, WIDGET_TYPES, animeSheets, chartCsv, tableCsv, createActionRouter, currentWidget, dashboardCells, editKey, filmCast, indexWidgets, parseWidget, readActionLine, readWidgetEdit, widgetFallback, widgetText,
  type ActionEvent, type ApprovalData, type ChartData, type DashboardData, type DiffData, type DispatchResult, type ModelData,
  type SentAction, type TableData, type ThemeOverride, type TreeData, type TreeNode, type Widget, type WidgetAuthor, type WidgetIndex,
} from "./genui.mjs";
import type { FilmExports } from "./WidgetFilm";
import type { ModelExports } from "./WidgetModel";
import type { CardBodyProps } from "./cards/index.mjs";
import { aureliaLink } from "./SceneChip";
import { VIDEO_SIZES, type VideoSize } from "./video-sizes";
import { FormWidget, KanbanWidget, MatrixWidget, PollWidget, StatsWidget, StepsWidget, TableWidget, TimelineWidget } from "./WidgetKinds";
import { DockButton } from "./features/card-dock/DockButton";
import "./genui.css";

const WorkspaceMermaid = lazy(() => import("./WorkspaceMermaid"));
const WidgetAnime = lazy(() => import("./WidgetAnime"));
const WidgetDrawings = lazy(() => import("./WidgetDrawings"));
const WidgetFilm = lazy(() => import("./WidgetFilm"));
const WidgetModel = lazy(() => import("./WidgetModel"));
const WidgetMap = lazy(() => import("./WidgetMap"));
/** The bodies of the kinds that features bring, by name: src/cards/<kind>.card.tsx. */
const EXTRA_BODIES = new Map(Object.entries(import.meta.glob<{ default: ComponentType<CardBodyProps<never>> }>("./cards/*.card.tsx"))
  .map(([path, load]) => [path.slice("./cards/".length, -".card.tsx".length), lazy(load) as unknown as ComponentType<CardBodyProps>]));

// ---------------------------------------------------------------------------------------------
// The hub: what the open conversation says about its widgets, and how an action leaves the app.
// The app feeds it (useWidgetHub); every card reads it.

/** The author and conversation come from the event that belongs to this card. */
type Deliver = (event: ActionEvent, widget: Widget, author: WidgetAuthor | undefined, conversation?: string) => unknown;

const EMPTY: WidgetIndex = { latest: new Map(), sent: new Map(), sources: new Map(), failed: new Map(), types: new Map(), broken: new Map() };
let hubIndex = EMPTY;
/** The conversation `hubIndex` was built from, read off its own messages. */
let hubConversation: string | null = null;
let hubDeliver: Deliver | null = null;
/** An AI's name as the chat shows it. Until the app supplies one, it is the sender's id. */
let hubNameOf: (sender: string) => string = (sender) => sender;
const hubListeners = new Set<() => void>();
const subscribeHub = (listener: () => void) => { hubListeners.add(listener); return () => { hubListeners.delete(listener); }; };
const readHub = () => hubIndex;

// A docked card and its HUD window share the same in-flight answer, even across chat switches.
const pending = new Set<string>();
const router = createActionRouter({
  pending,
  index: readHub,
  deliver: (event, widget) => {
    if (!hubDeliver) throw new Error("No conversation is open.");
    return hubDeliver(event, widget, hubIndex.latest.get(widget.id), hubConversation ?? undefined);
  },
});

// The pinned view: one widget kept beside the chat, where new messages do not push it away.
// A widget pins itself when it arrives. Its down arrow sends it back to its message, where it
// then sits minimized until the pointer rests on it or a click keeps it open.
interface Pinned { eventId: string; id: string; version: number; source: string; by: string; at: number }
let pinned: Pinned | null = null;
const sentBack = new Set<string>();
const stageListeners = new Set<() => void>();
const subscribeStage = (listener: () => void) => { stageListeners.add(listener); return () => { stageListeners.delete(listener); }; };
const readStage = () => pinned;
function pin(next: Pinned | null) {
  if (next) sentBack.delete(`${next.id}@${next.version}`);
  pinned = next;
  for (const listener of stageListeners) listener();
}
function sendBack() {
  if (pinned) sentBack.add(`${pinned.id}@${pinned.version}`);
  pin(null);
}

/** Called once by the app: keeps the widget index in step with the chat and supplies the way out. */
export function useWidgetHub(events: readonly { id: string; sender: string; kind: string; text: string; ts: number; conversation?: string }[], deliver: Deliver, nameOf?: (sender: string) => string) {
  const index = useMemo(() => indexWidgets(events), [events]);
  const conversation = events.length ? events[events.length - 1].conversation ?? null : null;
  useLayoutEffect(() => {
    if (conversation !== hubConversation) { pin(null); sentBack.clear(); }
    hubIndex = index;
    hubConversation = conversation;
    for (const listener of hubListeners) listener();
    // A pinned widget belongs to the conversation it came from.
    if (pinned && !index.latest.has(pinned.id)) pin(null);
    // A card the person put on the HUD takes its newer versions there, where it stands.
    if (conversation) cardHud.sync(conversation, index);
  }, [index, conversation]);
  useLayoutEffect(() => {
    hubDeliver = deliver;
    if (nameOf) hubNameOf = nameOf;
    return () => { hubDeliver = null; };
  });
}

const REFUSED: Record<Exclude<DispatchResult, { ok: true }>["reason"], string> = {
  "missing-author": "Reply not sent. The AI that posted this card is unavailable. Check the council and linked computers, then try again.",
  "unknown-action": "This widget cannot send that.",
  "not-ready": "This widget is not ready for an answer.",
  superseded: "Reply not sent. This card changed or was removed. Open the latest card in its chat.",
  answered: "This widget was already answered.",
  failed: "That could not be sent. Try again.",
};

// ---------------------------------------------------------------------------------------------
// A card on the Aurelia HUD. The person puts it there ("Show on HUD"); Aurelia draws it as a
// window of its own and Consilium draws nothing of it (card-scene.mjs is the translation,
// card-hud.mjs keeps track). It goes over the scene chip's link: the app holds one socket.
//
// An answer given on the HUD is handed to the router above, so it is a click on this card in
// every way that matters: refused when a newer version exists or the card was answered, sent to
// the AI that drew the card as the same `WIDGET-ACTION:` line, and shown in the chat as the
// person's own message. An approval answered there approves and runs nothing, here or on the
// HUD: it is the person's reply to the AI, and a command the AI then runs still follows the
// Auto-run setting.

let hudRevision = 0;
const hudListeners = new Set<() => void>();
const subscribeHud = (listener: () => void) => { hudListeners.add(listener); return () => { hudListeners.delete(listener); }; };
const readHud = () => hudRevision;
function hudChanged() {
  hudRevision += 1;
  for (const listener of hudListeners) listener();
}

/**
 * An answer for a card whose conversation is not the one open. That conversation's messages are
 * read again and the same router rules are applied to them, so a version replaced or answered
 * while the person was elsewhere is still refused.
 */
async function dispatchElsewhere(conversation: string, widget: Widget, action: string, payload: Record<string, unknown>): Promise<DispatchResult> {
  const deliver = hubDeliver;
  if (!deliver) return { ok: false, reason: "failed" };
  let index: WidgetIndex;
  try { index = indexWidgets(orderConversationEvents(await api.load(conversation))); } catch { return { ok: false, reason: "failed" }; }
  const there = createActionRouter({ pending, index: () => index, deliver: (event, card) => deliver(event, card, index.latest.get(card.id), conversation) });
  return there.dispatch(widget, action, payload);
}

const cardHud = createCardHud({
  send: aureliaLink.send,
  captionsOnly: aureliaLink.captionsOnly,
  onChange: hudChanged,
  dispatch: async (conversation, widget, action, payload) => {
    const result = await (conversation === hubConversation ? router.dispatch(widget, action, payload) : dispatchElsewhere(conversation, widget, action, payload));
    return result.ok ? { ok: true } : { ok: false, reason: REFUSED[result.reason] };
  },
});
aureliaLink.attach({
  receive: cardHud.receive,
  // Aurelia's bus and its windows go together: once the link drops, no card is on the HUD.
  linkChanged: () => {
    if (!aureliaLink.ready()) cardHud.reset();
    else if (!aureliaLink.hudOpen()) cardHud.clearFocus();
    hudChanged();
  },
});

/** A card drawn away from its message, in the dock: the conversation it is in and what that says. */
const Away = createContext<{ conversation: string; index: WidgetIndex } | null>(null);

/** It is drawn as a dashboard's cell is: nothing to pin or fold here. A dashboard is not one, so card-dock.css puts its buttons away. */
const ALONE: InCell = { holdModel: false, drawModel: () => {} };

/**
 * The newest version of a card, wherever its conversation is. An answer given here goes the way
 * one given on the HUD does: the conversation is read again and the same rules apply.
 */
export function AwayCard({ conversation, id, index }: { conversation: string; id: string; index: WidgetIndex }) {
  const newest = index.latest.get(id);
  const source = newest && index.sources.get(`${id}@${newest.version}`);
  const away = useMemo(() => ({ conversation, index }), [conversation, index]);
  if (!newest || !source) return null;
  return <Away.Provider value={away}><WidgetCard key={newest.version} source={source} eventId={newest.eventId} by={hubNameOf(newest.sender)} at={0} cell={index.types.get(id) === "dashboard" ? undefined : ALONE} /></Away.Provider>;
}

/** A card that is looked at only: one an AI is still writing, or an example. Nothing in it can be pressed or focused. */
export function DraftCard({ source, by }: { source: string; by: string }) {
  return <div className="genui-growing" inert><WidgetCard source={source} by={by} at={0} cell={ALONE} /></div>;
}

/** Sends one action and says, in the card, what happened to it. */
function useActions(widget: Widget, by: string) {
  const away = useContext(Away);
  const [note, setNote] = useState("");
  const send = async (action: string, payload?: Record<string, unknown>) => {
    const told = (result: DispatchResult) => {
      setNote(result.ok ? (result.repeated ? "Already sent." : action === CHANGE_ACTION ? "Sent to the AIs you are asking." : `Sent to ${by}.`) : REFUSED[result.reason]);
      return result.ok;
    };
    if (away && away.conversation !== hubConversation) return told(await dispatchElsewhere(away.conversation, widget, action, payload ?? {}));
    const result = await router.dispatch(widget, action, payload);
    return told(result);
  };
  return { note, send };
}

// ---------------------------------------------------------------------------------------------
// Saving what a widget made.

const TEXT_KINDS = /\.(svg|html|md|json|txt)$/i;

/** Saves what a widget made (a model, a table, a sound, a video) to a place the person chooses. */
async function saveBlob(filename: string, kind: string, file: MadeFile): Promise<string> {
  if (!IN_SHELL && file instanceof Blob) {
    const url = URL.createObjectURL(file);
    const anchor = document.createElement("a");
    anchor.href = url;
    anchor.download = filename;
    anchor.click();
    window.setTimeout(() => URL.revokeObjectURL(url), 0);
    return `Downloaded ${filename}`;
  }
  const path = await saveDialog({ title: `Export ${filename}`, defaultPath: filename, filters: [{ name: kind, extensions: [filename.split(".").pop() ?? "bin"] }] });
  if (!path) return "";
  // A drawing saved as SVG goes the way the app saves text, which checks it as text.
  if (TEXT_KINDS.test(filename) && file instanceof Blob) { await saveTextFile(path, await file.text()); return `Saved ${filename}`; }
  await putInPlace(file, path);
  return `Saved ${filename}`;
}

const saveText = (filename: string, kind: string, mime: string, content: string) => saveBlob(filename, kind, new Blob([content], { type: mime }));

const fileStem = (title: string) => title.normalize("NFKD").replace(/[^a-zA-Z0-9._-]+/g, "-").replace(/^[-_.]+|[-_.]+$/g, "").slice(0, 60) || "consilium-widget";

/** The drawn SVG as a file of its own: the theme's colours are written into it, since a file has no theme. */
function standaloneSvg(svg: SVGSVGElement): string {
  const copy = svg.cloneNode(true) as SVGSVGElement;
  const drawn = [svg, ...svg.querySelectorAll<SVGElement>("*")];
  [copy, ...copy.querySelectorAll<SVGElement>("*")].forEach((node, index) => {
    const style = getComputedStyle(drawn[index]);
    for (const property of ["fill", "stroke", "stroke-width", "stroke-dasharray", "opacity", "fill-opacity", "font-family", "font-size", "font-weight", "text-anchor"]) {
      node.setAttribute(property, style.getPropertyValue(property));
    }
    node.removeAttribute("class");
  });
  copy.setAttribute("xmlns", "http://www.w3.org/2000/svg");
  copy.style.background = getComputedStyle(svg.closest(".genui-canvas") ?? svg).backgroundColor;
  return new XMLSerializer().serializeToString(copy);
}

const MODEL_FORMATS = {
  stl: { name: "STL", mime: "model/stl", hint: "Save the model as an STL file, for a 3D printer or a CAD program." },
  obj: { name: "OBJ", mime: "model/obj", hint: "Save the model as an OBJ file, for a 3D editor." },
  gltf: { name: "glTF", mime: "model/gltf+json", hint: "Save the model with its joints, surfaces and animations as a glTF file, which game engines and 3D editors open." },
} as const;

// ---------------------------------------------------------------------------------------------
// Chart

const VIEW = { width: 640, height: 260, left: 52, right: 14, top: 12, bottom: 34 };
const SERIES = 8;

function ticks(low: number, high: number, wanted = 5): number[] {
  const span = high - low || Math.abs(high) || 1;
  const rough = span / wanted;
  const power = 10 ** Math.floor(Math.log10(rough));
  const ratio = rough / power;
  const step = power * (ratio >= 7.5 ? 10 : ratio >= 3.5 ? 5 : ratio >= 1.5 ? 2 : 1);
  const out: number[] = [];
  for (let value = Math.floor(low / step) * step; value <= high + step * 0.5 && out.length < 12; value += step) out.push(Number(value.toPrecision(12)));
  if (out[out.length - 1] < high) out.push(Number((out[out.length - 1] + step).toPrecision(12)));
  return out;
}

const short = (value: number) => (Math.abs(value) >= 10_000 ? value.toLocaleString(undefined, { notation: "compact", maximumFractionDigits: 1 }) : Number(value.toPrecision(4)).toLocaleString());

/**
 * The drawing's own size. A chart in the chat is one fixed drawing that the page scales. In a
 * dashboard's cell that would shrink its labels with it, so there it is drawn at the cell's
 * width: fewer labels, at the size they are everywhere else.
 */
function useChartView(fit: boolean) {
  const plot = useRef<HTMLDivElement | null>(null);
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const element = plot.current;
    if (!fit || !element) return;
    // A change smaller than a scroll bar is left alone. The drawing's height follows its width,
    // so following every pixel could make a scroll bar appear, narrow the cell, shorten the
    // drawing, lose the scroll bar and start again.
    const settle = (next: number) => setWidth((now) => (Math.abs(next - now) > 24 ? Math.round(next) : now));
    settle(element.getBoundingClientRect().width);
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(([entry]) => settle(entry.contentRect.width));
    observer.observe(element);
    return () => observer.disconnect();
  }, [fit]);
  const view = useMemo(() => {
    if (!fit || !width) return VIEW;
    const wide = Math.min(VIEW.width, Math.max(220, width));
    return { ...VIEW, width: wide, height: Math.round(Math.min(VIEW.height, Math.max(150, wide * 0.5))) };
  }, [fit, width]);
  return { plot, view };
}

function ChartWidget({ data, spoken, svgRef, fit = false }: { data: ChartData; spoken: string; svgRef: React.RefObject<SVGSVGElement | null>; fit?: boolean }) {
  const { plot, view: base } = useChartView(fit);
  const [hidden, setHidden] = useState<ReadonlySet<number>>(new Set());
  const [hover, setHover] = useState<number | null>(null);
  const shown = data.series.map((series, index) => ({ ...series, index })).filter((series) => !hidden.has(series.index));
  const points = shown.flatMap((series) => series.points.filter((point) => point.y !== null));
  const xs = data.categories ? data.categories.map((_, index) => index) : [...new Set(points.map((point) => point.x))].sort((a, b) => a - b);
  const ys = points.map((point) => point.y as number);
  // Bars and areas are measured from zero, so zero is always on their axis.
  const fromZero = data.kind === "bar" || data.kind === "area";
  const yTicks = ys.length ? ticks(Math.min(...ys, ...(fromZero ? [0] : [])), Math.max(...ys, ...(fromZero ? [0] : []))) : [0, 1];
  const yLow = yTicks[0];
  const yHigh = yTicks[yTicks.length - 1];
  // The upright label has a strip of its own left of the numbers. Wide numbers ("2,000m") used
  // to reach into it, so the margin grows with the widest one.
  const labelled = Boolean(data.yLabel) && (base === VIEW || base.width >= 420);
  const widest = Math.max(...yTicks.map((value) => `${short(value)}${data.unit}`.length));
  const view = labelled ? { ...base, left: Math.max(base.left, 30 + Math.ceil(widest * 5.8)) } : base;
  const inner = { width: view.width - view.left - view.right, height: view.height - view.top - view.bottom };
  const band = data.categories ? inner.width / data.categories.length : 0;
  const xLow = xs[0] ?? 0;
  const xHigh = xs[xs.length - 1] ?? 1;
  const px = (x: number) => (data.categories ? view.left + (x + 0.5) * band : view.left + (xHigh === xLow ? 0.5 : (x - xLow) / (xHigh - xLow)) * inner.width);
  const py = (y: number) => view.top + (1 - (y - yLow) / (yHigh - yLow || 1)) * inner.height;
  // The full drawing has room for ten category labels or six numbers; a fitted one for what its width holds.
  const xTicks = data.categories
    ? xs.filter((_, index) => index % Math.ceil(xs.length / (base === VIEW ? 10 : Math.max(2, Math.floor(inner.width / 56)))) === 0)
    : ticks(xLow, xHigh, base === VIEW ? 6 : Math.max(2, Math.floor(inner.width / 90))).filter((value) => value >= xLow && value <= xHigh);
  const xText = (x: number) => (data.categories ? data.categories[x] : short(x));

  const move = (event: React.PointerEvent<SVGSVGElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    const at = ((event.clientX - box.left) / box.width) * view.width;
    let nearest: number | null = null;
    for (const x of xs) if (nearest === null || Math.abs(px(x) - at) < Math.abs(px(nearest) - at)) nearest = x;
    setHover(nearest);
  };
  const toggle = (index: number) => setHidden((now) => {
    const next = new Set(now);
    if (!next.delete(index)) next.add(index);
    return next;
  });
  const barWidth = Math.max(2, (band * 0.8) / Math.max(1, shown.length));

  return (
    <div className="genui-chart">
      <div className="genui-legend" role="group" aria-label="Series">
        {data.series.map((series, index) => (
          <button key={index} type="button" className="genui-series" aria-pressed={!hidden.has(index)} onClick={() => toggle(index)}
            data-chat-hint={hidden.has(index) ? `Show ${series.name}` : `Hide ${series.name}`}>
            <i style={{ background: `var(--genui-s${(index % SERIES) + 1})` }} />{series.name}
          </button>
        ))}
      </div>
      <div className="genui-plot" ref={plot}>
        <svg ref={svgRef} viewBox={`0 0 ${view.width} ${view.height}`} role="img" aria-label={`${data.kind} chart. ${spoken}`}
          onPointerMove={move} onPointerLeave={() => setHover(null)}>
          {yTicks.map((value) => (
            <g key={value}>
              <line className="genui-grid" x1={view.left} x2={view.width - view.right} y1={py(value)} y2={py(value)} />
              <text className="genui-tick" x={view.left - 6} y={py(value) + 3.5} textAnchor="end">{short(value)}{data.unit}</text>
            </g>
          ))}
          {xTicks.map((x) => <text key={x} className="genui-tick" x={px(x)} y={view.height - view.bottom + 15} textAnchor="middle">{xText(x)}</text>)}
          {data.xLabel && <text className="genui-axis" x={view.left + inner.width / 2} y={view.height - 4} textAnchor="middle">{data.xLabel}</text>}
          {/* In a narrow fitted drawing the upright label would sit on the numbers beside it; the card's title says what they are. */}
          {labelled && <text className="genui-axis" x={12} y={view.top + inner.height / 2} textAnchor="middle" transform={`rotate(-90 12 ${view.top + inner.height / 2})`}>{data.yLabel}</text>}
          {shown.map((series, order) => {
            const color = `var(--genui-s${(series.index % SERIES) + 1})`;
            const drawn = series.points.filter((point) => point.y !== null) as { x: number; y: number }[];
            if (data.kind === "bar") {
              return drawn.map((point) => (
                <rect key={`${series.index}:${point.x}`} x={px(point.x) - (barWidth * shown.length) / 2 + order * barWidth} width={barWidth - 1}
                  y={Math.min(py(point.y), py(0))} height={Math.abs(py(point.y) - py(0))} fill={color} opacity={hover === null || hover === point.x ? 1 : 0.55} />
              ));
            }
            if (data.kind === "scatter") return drawn.map((point, index) => <circle key={`${series.index}:${index}`} cx={px(point.x)} cy={py(point.y)} r={3.2} fill={color} />);
            const path = drawn.map((point, index) => `${index ? "L" : "M"}${px(point.x).toFixed(1)} ${py(point.y).toFixed(1)}`).join(" ");
            return (
              <g key={series.index}>
                {data.kind === "area" && drawn.length > 1 && (
                  <path d={`${path} L${px(drawn[drawn.length - 1].x).toFixed(1)} ${py(Math.max(0, yLow))} L${px(drawn[0].x).toFixed(1)} ${py(Math.max(0, yLow))} Z`} fill={color} fillOpacity={0.16} stroke="none" />
                )}
                <path className="genui-line" pathLength={1} d={path} fill="none" stroke={color} strokeWidth={2} strokeLinejoin="round" strokeLinecap="round" />
                {drawn.length === 1 && <circle cx={px(drawn[0].x)} cy={py(drawn[0].y)} r={3.2} fill={color} />}
              </g>
            );
          })}
          {hover !== null && data.kind !== "bar" && <line className="genui-guide" x1={px(hover)} x2={px(hover)} y1={view.top} y2={view.height - view.bottom} />}
          {hover !== null && data.kind !== "bar" && shown.map((series) => {
            const point = series.points.find((candidate) => candidate.x === hover && candidate.y !== null);
            return point ? <circle key={series.index} cx={px(hover)} cy={py(point.y as number)} r={4} fill={`var(--genui-s${(series.index % SERIES) + 1})`} stroke="var(--genui-canvas)" strokeWidth={1.5} /> : null;
          })}
        </svg>
        {hover !== null && (
          <div className="genui-tip" style={{ left: `${(px(hover) / view.width) * 100}%` }} data-side={px(hover) > view.width * 0.62 ? "left" : "right"}>
            <b>{xText(hover)}</b>
            {shown.map((series) => {
              const point = series.points.find((candidate) => candidate.x === hover && candidate.y !== null);
              return point ? <span key={series.index}><i style={{ background: `var(--genui-s${(series.index % SERIES) + 1})` }} />{series.name}: {short(point.y as number)}{data.unit}</span> : null;
            })}
          </div>
        )}
      </div>
    </div>
  );
}

// ---------------------------------------------------------------------------------------------
// Proposed changes

type Choice = "accept" | "reject";

function DiffWidget({ data, answer, locked, send }: { data: DiffData; answer: SentAction | undefined; locked: boolean; send: (action: string, payload?: Record<string, unknown>) => Promise<boolean> }) {
  const target = useContext(CardFocus);
  const [picked, setPicked] = useState<Record<string, Choice>>({});
  const sentChoice = (id: string): Choice | undefined => {
    if (!answer) return undefined;
    return (answer.payload.accepted as string[] | undefined)?.includes(id) ? "accept" : (answer.payload.rejected as string[] | undefined)?.includes(id) ? "reject" : undefined;
  };
  const choice = (id: string) => sentChoice(id) ?? picked[id];
  const all = (value: Choice) => setPicked(Object.fromEntries(data.changes.map((change) => [change.id, value])));
  const decided = data.changes.every((change) => picked[change.id]);
  const done = Boolean(answer) || locked;
  return (
    <div className="genui-diff">
      {data.subject && <div className="genui-subject">{data.subject}</div>}
      {data.changes.map((change) => (
        <section key={change.id} {...target(change.id)} className="genui-change" data-choice={choice(change.id)}>
          <div className="genui-change-head">
            <b>{change.heading || change.id}</b>
            {change.note && <small>{change.note}</small>}
            <span className="genui-choices" role="group" aria-label={`Decision for ${change.heading || change.id}`}>
              {(["accept", "reject"] as const).map((value) => (
                <button key={value} type="button" className="genui-choice" data-value={value} aria-pressed={choice(change.id) === value} disabled={done}
                  onClick={() => setPicked((now) => ({ ...now, [change.id]: value }))}>{value === "accept" ? "Accept" : "Reject"}</button>
              ))}
            </span>
          </div>
          <div className="genui-sides">
            <pre className="genui-before" aria-label="Before">{change.before || " "}</pre>
            <pre className="genui-after" aria-label="After">{change.after || " "}</pre>
          </div>
        </section>
      ))}
      {!done && (
        <div className="genui-actions">
          <button type="button" className="btn small-btn" onClick={() => all("accept")}>Accept all</button>
          <button type="button" className="btn small-btn" onClick={() => all("reject")}>Reject all</button>
          <button type="button" className="btn small-btn genui-primary" disabled={!decided}
            data-chat-hint={decided ? "Send these decisions to the AI that proposed the changes." : "Accept or reject each change first."}
            onClick={() => void send("apply_changes", {
              accepted: data.changes.filter((change) => picked[change.id] === "accept").map((change) => change.id),
              rejected: data.changes.filter((change) => picked[change.id] === "reject").map((change) => change.id),
            })}>Send decisions</button>
        </div>
      )}
    </div>
  );
}

// ---------------------------------------------------------------------------------------------
// Approval

const ANSWERS: Record<string, string> = { approve_once: "You approved this once", approve_session: "You approved this for the session", reject: "You rejected this" };

function ApprovalWidget({ data, answer, locked, send, onHud }: { data: ApprovalData; answer: SentAction | undefined; locked: boolean; send: (action: string) => Promise<boolean>; onHud: boolean }) {
  const target = useContext(CardFocus);
  return (
    <div className="genui-approval" data-risk={data.risk}>
      <div className="genui-ask"><span className="genui-risk">{data.risk} risk</span>{data.action}</div>
      {data.command && <pre className="genui-command">{data.command}</pre>}
      {data.details.length > 0 && <ul className="genui-details">{data.details.map((detail, index) => <li key={index}>{detail}</li>)}</ul>}
      {(data.blastRadius || data.rollback) && (
        <dl className="genui-facts">
          {data.blastRadius && <><dt>Affects</dt><dd>{data.blastRadius}</dd></>}
          {data.rollback && <><dt>To undo</dt><dd>{data.rollback}</dd></>}
        </dl>
      )}
      {answer ? <div className="genui-answered" data-answer={answer.action}>{ANSWERS[answer.action] ?? "Answered"} at {clock(answer.at)}.</div> : !locked && (
        <div className="genui-actions">
          <button type="button" className="btn small-btn genui-primary" {...target("approve_once")} onClick={() => void send("approve_once")}>Approve once</button>
          <button type="button" className="btn small-btn" {...target("approve_session")} onClick={() => void send("approve_session")}>Approve for this session</button>
          <button type="button" className="btn small-btn genui-danger" {...target("reject")} onClick={() => void send("reject")}>Reject</button>
        </div>
      )}
      {/* The same is true of an answer given in the card's window on the HUD: it comes back as this card's answer. */}
      <small className="genui-caveat">Your answer{onHud ? ", given here or on the HUD," : ""} goes to the AI as a message. A command it then runs still follows your Auto-run setting.</small>
    </div>
  );
}

// ---------------------------------------------------------------------------------------------
// Work tree

const NODE_ACTIONS: Partial<Record<TreeNode["status"], { action: string; label: string }>> = {
  running: { action: "pause_task", label: "Pause" },
  queued: { action: "pause_task", label: "Pause" },
  paused: { action: "resume_task", label: "Resume" },
  failed: { action: "retry_task", label: "Retry" },
  blocked: { action: "retry_task", label: "Retry" },
};

function TreeWidget({ data, sent, locked, send }: { data: TreeData; sent: readonly SentAction[]; locked: boolean; send: (action: string, payload?: Record<string, unknown>) => Promise<boolean> }) {
  const [closed, setClosed] = useState<ReadonlySet<string>>(new Set());
  const children = useMemo(() => {
    const map = new Map<string | null, TreeNode[]>();
    for (const node of data.nodes) map.set(node.parent, [...(map.get(node.parent) ?? []), node]);
    return map;
  }, [data]);
  const branch = (parent: string | null): ReactNode => {
    const nodes = children.get(parent);
    if (!nodes) return null;
    return (
      <ul role={parent === null ? "tree" : "group"}>
        {nodes.map((node) => {
          const kids = children.has(node.id);
          const open = !closed.has(node.id);
          const offer = NODE_ACTIONS[node.status];
          const asked = offer && sent.some((taken) => taken.action === offer.action && taken.payload.node === node.id);
          return (
            <li key={node.id} role="treeitem" aria-expanded={kids ? open : undefined} aria-selected={false}>
              <div className="genui-node" data-status={node.status}>
                {kids
                  ? <button type="button" className="genui-twist" aria-label={open ? `Collapse ${node.label}` : `Expand ${node.label}`}
                    onClick={() => setClosed((now) => { const next = new Set(now); if (!next.delete(node.id)) next.add(node.id); return next; })}>{open ? "▾" : "▸"}</button>
                  : <span className="genui-twist" aria-hidden="true">·</span>}
                <i className="genui-dot" aria-hidden="true" />
                <span className="genui-label">{node.label}</span>
                <span className="genui-status">{node.status}</span>
                {node.owner && <span className="genui-owner">{node.owner}</span>}
                {offer && !locked && (
                  <button type="button" className="btn small-btn genui-node-action" disabled={asked}
                    onClick={() => void send(offer.action, { node: node.id })}>{asked ? `${offer.label} sent` : offer.label}</button>
                )}
              </div>
              {node.note && <div className="genui-node-note">{node.note}</div>}
              {kids && open && branch(node.id)}
            </li>
          );
        })}
      </ul>
    );
  };
  return <div className="genui-tree">{branch(null)}</div>;
}

// ---------------------------------------------------------------------------------------------
// Diagram

function DiagramWidget({ widget, conversation }: { widget: Extract<Widget, { type: "diagram" }>; conversation: string | null }) {
  const [rendered, setRendered] = useState<HTMLDivElement | null>(null);
  const [busy, setBusy] = useState(false);
  const [issue, setIssue] = useState("");
  const drawing = () => rendered?.querySelector<SVGSVGElement>(":scope > svg");
  async function snapshot() {
    if (busy || !conversation) return;
    const svg = drawing();
    if (!svg) return setIssue("Wait for the diagram to render before sending a snapshot.");
    setBusy(true);
    setIssue("");
    try {
      const png = await diagramPng(svg);
      if (!svg.isConnected || svg !== drawing() || conversation !== hubConversation
        || (hubIndex.latest.get(widget.id)?.version ?? 0) > widget.version) return;
      const sent = cardHud.showSnapshot(conversation, widget, png);
      if (!sent.ok) setIssue(sent.reason);
    } catch (error) {
      setIssue(error instanceof Error ? error.message : "Could not prepare this snapshot.");
    } finally {
      setBusy(false);
    }
  }
  const { data } = widget;
  if (!data) return null;
  return (
    <div className="genui-diagram">
      <Suspense fallback={<div className="genui-skeleton" aria-hidden="true"><i /><i /><i /></div>}>
        <WorkspaceMermaid key={data.code} source={data.code} eco={false} rendered={setRendered} />
      </Suspense>
      {data.caption && <small>{data.caption}</small>}
      {conversation && rendered && <button type="button" className="btn small-btn" disabled={busy} onClick={() => void snapshot()}
        data-chat-hint="Send a still PNG to Aurelia. Later versions stay here until you send another snapshot.">
        {busy ? "Preparing snapshot…" : "Send snapshot to HUD"}
      </button>}
      {issue && <small role="status">{issue}</small>}
    </div>
  );
}

// ---------------------------------------------------------------------------------------------
// Dashboard: a grid of other cards of this conversation, each drawn by the card it names.
//
// A cell holds no data of its own. It asks the conversation's index for the newest version of
// the card it names and draws that through `WidgetCard`, so it is the same card as in the chat:
// the same checks, the same components, and the same router for what a click sends. An answer
// given in a cell is therefore that card's answer, sent to the AI that drew that card, and the
// card in the chat shows it as answered too.

/** In place of a second 3D view. Each view is a WebGL context of its own, and a browser allows only a few. */
/** The cards a dashboard draws one at a time, since each is a 3D view. */
const THREE_D = new Set(["model", "film"]);

function ModelOnHold({ draw }: { draw: () => void }) {
  return (
    <div className="genui-cell-hold">
      <span>A dashboard draws one 3D card at a time.</span>
      <button type="button" className="btn small-btn" onClick={draw}>Draw this one</button>
    </div>
  );
}

function DashboardWidget({ data }: { data: DashboardData }) {
  const open = useSyncExternalStore(subscribeHub, readHub);
  const index = useContext(Away)?.index ?? open;
  // The index hands back the same source for a card until that card changes, so a cell checks
  // its card once (`WidgetCard` keeps the result) however often the conversation moves on.
  const cells = useMemo(() => dashboardCells(data, index), [data, index]);
  // One 3D model is drawn: the first, or the one the person asked for. It is drawn lazily, as
  // every model card is: only while it is in view.
  const [asked, setAsked] = useState<string | null>(null);
  const models = cells.filter((cell) => cell.state === "card" && THREE_D.has(cell.type ?? "")).map((cell) => cell.widget);
  const drawnModel = asked !== null && models.includes(asked) ? asked : models[0];
  return (
    <div className="genui-dashboard">
      {data.note && <p className="genui-dashboard-note">{data.note}</p>}
      <div className="genui-dashboard-grid" data-columns={data.columns}>
        {cells.map((cell) => (
          <div key={cell.widget} className="genui-cell" data-span={cell.span} data-height={cell.height}>
            {cell.state === "card"
              ? <WidgetCard key={`${cell.widget}@${cell.version}`} source={cell.source} by={hubNameOf(cell.sender)} eventId={index.latest.get(cell.widget)?.eventId} at={0}
                cell={{ holdModel: THREE_D.has(cell.type ?? "") && cell.widget !== drawnModel, drawModel: () => setAsked(cell.widget) }} />
              : <div className="genui-cell-empty" role="note" data-cell-state={cell.state}><b>{cell.widget}</b><span>{cell.reason}</span></div>}
          </div>
        ))}
      </div>
    </div>
  );
}

// ---------------------------------------------------------------------------------------------
// The shell every widget sits in, and the text fallback.

/** Tier 3: the widget as plain text, with the reason it was not drawn. */
function WidgetFallback({ source, error, reveal, order }: { source: string; error: string; reveal: boolean; order: number }) {
  const fallback = useMemo(() => widgetFallback(source, error), [source, error]);
  return (
    <div className="genui-card genui-fallback" role="group" aria-label={`Widget shown as text: ${fallback.title}`}
      data-reveal="module" data-reveal-nested="true" data-reveal-active={reveal ? "true" : undefined} style={nestedRevealStyle(order)}>
      <CardReveal>
        <header className="genui-head"><span className="genui-type">Text</span><span className="genui-title">{fallback.title}</span></header>
        <pre className="genui-text">{fallback.lines.join("\n")}</pre>
        <footer className="genui-foot"><span>Shown as text: {fallback.reason}</span></footer>
      </CardReveal>
    </div>
  );
}

class DrawGuard extends Component<{ fallback: ReactNode; children: ReactNode }, { failed: boolean }> {
  state = { failed: false };
  static getDerivedStateFromError() { return { failed: true }; }
  render() { return this.state.failed ? this.props.fallback : this.props.children; }
}

const OFF_HUD = { on: false, version: 0, note: "", snapshot: false, replaced: false };
const BADGES: Record<Widget["state"], string> = { loading: "Loading", partial: "Still arriving", ready: "", stale: "Out of date", error: "Failed" };
const THEME_NAMES: Record<ThemeOverride, string> = { app: "App theme", light: "Light", dark: "Dark" };

/** How long a card's content takes to fill in once its box is open. */
const ARRIVAL_MS = 1500;

/** How long the pointer rests on a minimized card before it opens, and how long after leaving it closes. */
const HOVER_OPEN_MS = 280;
const HOVER_CLOSE_MS = 380;

/** A finished video, kept until it is saved. */
interface KeptVideo { name: string; file: MadeFile; size: VideoSize; warning: string; saving: boolean }

/**
 * A card drawn in a cell of a dashboard. It is the same card, compact: nothing to pin, collapse
 * or export, and no arrival of its own. `holdModel` leaves its 3D view undrawn until asked.
 */
interface InCell { holdModel: boolean; drawModel: () => void }

function WidgetShell({ widget, source, by, at, reveal, writing, order, staged, cell }: { widget: Widget; source: string; by: string; at: number; reveal: boolean; writing: boolean; order: number; staged: boolean; cell?: InCell }) {
  const open = useSyncExternalStore(subscribeHub, readHub);
  const away = useContext(Away);
  const index = away?.index ?? open;
  const stage = useSyncExternalStore(subscribeStage, readStage);
  // Like a command box: the box opens first, then the title is typed and the content fills in
  // piece by piece. It is only how the card arrives: every control works from the first frame.
  const start = writing ? netrunnerNestedWritingDelay(order) : 0;
  const [arriving, setArriving] = useState(reveal);
  useEffect(() => { if (reveal) setArriving(true); }, [reveal]);
  useEffect(() => {
    if (!arriving) return;
    const timer = window.setTimeout(() => setArriving(false), start + ARRIVAL_MS);
    return () => window.clearTimeout(timer);
  }, [arriving, start]);
  const [collapsed, setCollapsed] = useState(false);
  const [kept, setKept] = useState(false);
  const [hover, setHover] = useState(false);
  const hoverTimer = useRef(0);
  const rest = (on: boolean) => {
    window.clearTimeout(hoverTimer.current);
    hoverTimer.current = window.setTimeout(() => setHover(on), on ? HOVER_OPEN_MS : HOVER_CLOSE_MS);
  };
  useEffect(() => () => window.clearTimeout(hoverTimer.current), []);
  const [showSource, setShowSource] = useState(false);
  const [theme, setTheme] = useState<ThemeOverride>(widget.theme);
  const [saved, setSaved] = useState("");
  const svg = useRef<SVGSVGElement | null>(null);
  const model = useRef<ModelExports | null>(null);
  const film = useRef<FilmExports | null>(null);
  const body = useId();
  const { note, send } = useActions(widget, by);
  const newest = index.latest.get(widget.id)?.version ?? widget.version;
  const replaced = newest > widget.version || (!!widget.origin?.eventId && index.latest.has(widget.id) && !currentWidget(index, widget));
  const state = replaced ? "stale" : widget.state;
  const sent = replaced ? [] : index.sent.get(`${widget.id}@${widget.version}`) ?? [];
  const answer = sent.find((taken) => WIDGET_TYPES[widget.type].actions[taken.action]?.once);
  const locked = state !== "ready" && state !== "partial";
  const ExtraBody = EXTRA_BODIES.get(widget.type);
  const visual = widget.type === "chart" || widget.type === "diagram" || widget.type === "model" || widget.type === "film" || widget.type === "drawings" || widget.type === "anime";
  /** Both kinds of film are played, saved as a video and saved as one picture in the same way. */
  const isFilm = widget.type === "film" || widget.type === "anime";
  const loading = <div className="genui-skeleton" aria-hidden="true"><i /><i /><i /></div>;
  // The app says why it refused a file (a name with the wrong ending, a folder it may not write to).
  const notSaved = (reason: unknown) => (typeof reason === "string" && reason ? `That could not be saved: ${reason}` : "That could not be saved.");
  const exportFile = (filename: string, kind: string, mime: string, content: string) => {
    saveText(filename, kind, mime, content).then(setSaved, (reason) => setSaved(notSaved(reason)));
  };
  const exportBytes = (filename: string, kind: string, blob: Blob) => {
    saveBlob(filename, kind, blob).then(setSaved, (reason) => setSaved(notSaved(reason)));
  };
  // A video takes minutes to make. One whose save was cancelled or refused is kept, so pressing
  // the button again saves it and does not make it a second time.
  const madeVideo = useRef<KeptVideo | null>(null);
  const gone = useRef(false);
  useEffect(() => {
    gone.current = false;
    return () => {
      gone.current = true;
      // Nobody can save it from a card that is closed. One being saved is let go once that is over.
      const video = madeVideo.current;
      if (video && !video.saving) { madeVideo.current = null; forget(video.file); }
    };
  }, []);
  const saveVideo = (video: KeptVideo) => {
    if (madeVideo.current && madeVideo.current.file !== video.file) forget(madeVideo.current.file);
    madeVideo.current = video;
    video.saving = true;
    const over = (note: string) => {
      video.saving = false;
      if (gone.current && madeVideo.current === video) { madeVideo.current = null; forget(video.file); }
      setSaved(video.warning ? `${note} ${video.warning}` : note);
    };
    saveBlob(video.name, "Video", video.file).then(
      (note) => {
        if (note) madeVideo.current = null;
        over(note ? `${note}.` : "The video is made but not saved. Press Export video again to choose where it goes.");
      },
      (reason) => over(`${notSaved(reason)} The video is kept: press Export video again to save it.`),
    );
  };
  /** What makes this card's video: a model shows every animation in turn, a film is the film. */
  const filmed = isFilm ? film : widget.type === "model" && widget.data && (widget.data as ModelData).animations.length > 0 ? model : null;
  const [recording, setRecording] = useState(false);
  const [videoSize, setVideoSize] = useState<VideoSize>("1080p");
  const here = { eventId: widget.origin?.eventId ?? "", id: widget.id, version: widget.version, source, by, at };
  // In its message, a widget that is pinned beside the chat is only a line saying so, and one
  // sent back from there is minimized until the pointer rests on it or a click keeps it open.
  // A cell of a dashboard is neither: it draws its card whether or not that card is also pinned.
  const elsewhere = !staged && !cell && stage?.id === widget.id && stage.version === widget.version && stage.eventId === here.eventId;
  // On the Aurelia HUD: offered on the newest version of a card Aurelia has a window for, and
  // only while Aurelia's bus is there. In a browser there is no bus, so there is no button.
  useSyncExternalStore(subscribeHud, readHud);
  const conversation = hubConversation;
  const onHud = conversation && !away && !replaced ? cardHud.status(conversation, widget.id) : OFF_HUD;
  const canSend = !away && !replaced && !onHud.replaced && !elsewhere && !cell && aureliaLink.ready();
  const offerHud = conversation && canSend && (!onHud.on || onHud.snapshot) && cardWindow(widget).ok;
  const sendModelSnapshot = widget.type === "model" && conversation && canSend && !locked && !recording
    && !(onHud.snapshot && onHud.version === widget.version)
    && index.sources.get(`${widget.id}@${widget.version}`)?.trim() === source.trim()
    ? (png: string) => {
      if (conversation !== hubConversation || index !== hubIndex || !aureliaLink.ready()) {
        throw new Error("Check the current model and the Aurelia connection before sending.");
      }
      const sent = cardHud.showSnapshot(conversation, widget, png);
      if (!sent.ok) throw new Error(sent.reason);
    } : undefined;
  const minimized = !staged && !cell && sentBack.has(`${widget.id}@${widget.version}`);
  const closed = !staged && (elsewhere || (minimized ? !(kept || hover) : collapsed));
  const interactive = ["poll", "form", "diff", "approval"].includes(widget.type);
  const point = interactive && !away && !cell && !closed && onHud.on && !onHud.replaced && aureliaLink.hudOpen()
    && onHud.version === widget.version && (widget.type !== "approval" || (!answer && !locked));
  const targets = useCardFocus(cardHud, point ? conversation : null, widget.id, widget.version);
  useEffect(() => {
    // An arriving widget takes the place beside the chat when it is free, or when it is a newer
    // version of the one already there. It never pushes out a different widget you are looking at.
    if (reveal && !staged && !cell && widget.state !== "error"
      && (!pinned || (pinned.id === widget.id && pinned.by === by && pinned.version < widget.version))) pin(here);
    // Only the arrival pins: `here` is rebuilt on every draw.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [reveal, staged]);
  const Frame = staged || cell ? Fragment : CardReveal;

  return (
    <div className="genui-card" data-genui-type={widget.type} data-genui-id={widget.id} data-genui-state={state} data-genui-theme={visual ? theme : undefined}
      data-genui-arriving={arriving ? "true" : undefined} data-genui-minimized={minimized && closed ? "true" : undefined}
      role="group" aria-label={`${WIDGET_TYPES[widget.type].label}: ${widget.title}`}
      onMouseEnter={minimized ? () => rest(true) : undefined} onMouseLeave={minimized ? () => rest(false) : undefined}
      {...(staged || cell ? {} : { "data-reveal": "module", "data-reveal-nested": "true", "data-reveal-active": reveal ? "true" : undefined })}
      style={{ ...nestedRevealStyle(order), "--genui-start": `${start}ms` } as CSSProperties}>
      <Frame>
        <header className="genui-head">
          {!staged && !elsewhere && !cell && (
            <button type="button" className="genui-collapse" aria-expanded={!closed} aria-controls={body}
              aria-label={closed ? `Expand ${widget.title}` : `Collapse ${widget.title}`}
              onClick={() => (minimized ? setKept((now) => !now) : setCollapsed((now) => !now))}>{closed ? "▸" : "▾"}</button>
          )}
          <span className="genui-type">{WIDGET_TYPES[widget.type].label}</span>
          <span className="genui-title"><CardWriting text={widget.title} enabled={writing} delay={start} cursor /></span>
          {(replaced || BADGES[widget.state]) && <span className="genui-badge">{replaced ? `Replaced by v${newest}` : BADGES[widget.state]}</span>}
          {elsewhere && <span className="genui-badge">Pinned beside the chat</span>}
          {onHud.snapshot && !elsewhere && !cell && (
            <span className="genui-badge" data-chat-hint="Aurelia received a still image. Send another snapshot to update it.">Snapshot sent · v{onHud.version}</span>
          )}
          {onHud.on && !onHud.snapshot && !onHud.replaced && !elsewhere && !cell && (
            <span className="genui-badge" data-chat-hint="Aurelia is showing this card as a window. A newer version changes it there; closing it there ends that.">
              {!aureliaLink.hudOpen() ? "Sent to Aurelia" : onHud.version === widget.version ? "On the HUD" : `On the HUD: v${onHud.version}`}
            </span>
          )}
          {offerHud && conversation && (
            <button type="button" className="genui-pin" data-chat-hint="Open this card as a window on the Aurelia HUD. A newer version changes it there, and an answer you give there is sent as if you gave it here."
              aria-label={`Show ${widget.title} on the Aurelia HUD`} onClick={() => { cardHud.show(conversation, widget); }}>Show on HUD</button>
          )}
          {conversation && !cell && !replaced && <DockButton conversation={conversation} id={widget.id} title={widget.title} />}
          {!staged && !elsewhere && !cell && (
            <button type="button" className="genui-pin" data-chat-hint="Keep this beside the chat, where new messages do not push it away."
              aria-label={`Pin ${widget.title} beside the chat`} onClick={() => pin(here)}>Pin</button>
          )}
          {staged && (
            <button type="button" className="genui-pin genui-send-back" data-chat-hint="Send this back to its message and give the chat its full width again."
              aria-label={`Send ${widget.title} back to the chat`} onClick={sendBack}>▾</button>
          )}
        </header>
        {!closed && (
          <div className="genui-body" id={body}>
            {widget.state === "loading" && <div className="genui-skeleton" role="status" aria-label="Loading"><i /><i /><i /></div>}
            {widget.state === "error" && <div className="genui-error" role="alert">{widget.message}</div>}
            {widget.data && (
              <CardFocus.Provider value={targets}>
              <div className={visual ? "genui-canvas" : undefined}>
                {widget.type === "chart" && <ChartWidget data={widget.data} spoken={widgetText(widget).join(". ")} svgRef={svg} fit={Boolean(cell)} />}
                {widget.type === "diagram" && <DiagramWidget key={`${conversation}/${widget.id}/${widget.version}`}
                  widget={widget} conversation={canSend && !locked && !(onHud.snapshot && onHud.version === widget.version) ? conversation : null} />}
                {widget.type === "model" && (cell?.holdModel
                  ? <ModelOnHold draw={cell.drawModel} />
                  : <Suspense fallback={loading}><WidgetModel data={widget.data} remember={staged ? widget.id : undefined} exports={model} saveFile={exportBytes} sendSnapshot={sendModelSnapshot} /></Suspense>)}
                {widget.type === "film" && (cell?.holdModel
                  ? <ModelOnHold draw={cell.drawModel} />
                  : <Suspense fallback={loading}><WidgetFilm data={widget.data} members={filmCast(widget.data, index)} exports={film} /></Suspense>)}
                {widget.type === "drawings" && <Suspense fallback={loading}><WidgetDrawings data={widget.data} /></Suspense>}
                {widget.type === "anime" && <Suspense fallback={loading}><WidgetAnime id={widget.id} data={widget.data} sheets={animeSheets(widget.data, index)} exports={film} /></Suspense>}
                {widget.type === "map" && <Suspense fallback={loading}><WidgetMap data={widget.data} title={widget.title} /></Suspense>}
                {widget.type === "table" && <TableWidget data={widget.data} />}
                {widget.type === "kanban" && <KanbanWidget data={widget.data} sent={sent} locked={locked} send={send} />}
                {widget.type === "timeline" && <TimelineWidget data={widget.data} />}
                {widget.type === "matrix" && <MatrixWidget data={widget.data} />}
                {widget.type === "stats" && <StatsWidget data={widget.data} />}
                {widget.type === "poll" && <PollWidget data={widget.data} answer={answer} locked={locked} send={send} />}
                {widget.type === "form" && <FormWidget data={widget.data} answer={answer} locked={locked} send={send} />}
                {widget.type === "steps" && <StepsWidget data={widget.data} sent={sent} locked={locked} send={send} />}
                {widget.type === "diff" && <DiffWidget data={widget.data} answer={answer} locked={locked} send={send} />}
                {widget.type === "approval" && <ApprovalWidget data={widget.data} answer={answer} locked={locked} send={send} onHud={onHud.on} />}
                {widget.type === "tree" && <TreeWidget data={widget.data} sent={sent} locked={locked} send={send} />}
                {/* A dashboard is never drawn inside a cell, whatever the conversation holds. */}
                {widget.type === "dashboard" && !cell && <DashboardWidget data={widget.data} />}
                {ExtraBody && <Suspense fallback={loading}><ExtraBody data={widget.data as unknown as Record<string, unknown>} title={widget.title} sent={sent} answer={answer} locked={locked} send={send} /></Suspense>}
              </div>
              </CardFocus.Provider>
            )}
            {widget.data && visual && !cell && (
              <div className="genui-actions">
                <button type="button" className="btn small-btn" data-chat-hint="Preview this under the app's theme, a light palette or a dark one."
                  onClick={() => setTheme((now) => (now === "app" ? "light" : now === "light" ? "dark" : "app"))}>Palette: {THEME_NAMES[theme]}</button>
                {widget.type === "chart" && widget.data && (
                  <>
                    <button type="button" className="btn small-btn" onClick={() => exportFile(`${fileStem(widget.title)}.csv`, "CSV data", "text/csv;charset=utf-8", chartCsv(widget.data as ChartData))}>Export CSV</button>
                    <button type="button" className="btn small-btn" onClick={() => svg.current && exportFile(`${fileStem(widget.title)}.svg`, "SVG image", "image/svg+xml;charset=utf-8", standaloneSvg(svg.current))}>Export SVG</button>
                  </>
                )}
                {widget.type === "model" && (["stl", "obj", "gltf"] as const).map((format) => (
                  <button key={format} type="button" className="btn small-btn" disabled={recording}
                    data-chat-hint={MODEL_FORMATS[format].hint}
                    onClick={() => {
                      if (!model.current) return setSaved("Scroll the model into view first.");
                      model.current[format]().then((text) => exportFile(`${fileStem(widget.title)}.${format}`, `${MODEL_FORMATS[format].name} model`, MODEL_FORMATS[format].mime, text), () => setSaved("That could not be exported."));
                    }}>Export {MODEL_FORMATS[format].name}</button>
                ))}
                {filmed && (
                  <select className="genui-video-size" aria-label="Video size" value={videoSize} disabled={recording} onChange={(event) => setVideoSize(event.target.value as VideoSize)}>
                    {(Object.keys(VIDEO_SIZES) as VideoSize[]).map((size) => <option key={size} value={size}>{size}</option>)}
                  </select>
                )}
                {filmed && (
                  <button type="button" className="btn small-btn" disabled={recording}
                    data-chat-hint={isFilm ? "Make one video of the whole film as it is shown here, with its sound." : "Make a video of every animation in turn, with its sounds and the music."}
                    onClick={() => {
                      if (madeVideo.current?.size === videoSize) return saveVideo(madeVideo.current);
                      if (!filmed.current) return setSaved(`Scroll the ${isFilm ? "film" : "model"} into view first.`);
                      setRecording(true);
                      setSaved(isFilm ? "Making the video: every shot in order…" : "Making the video: every animation in turn…");
                      filmed.current.video(videoSize, (done, of) => setSaved(`Making the video: ${Math.round((100 * done) / Math.max(1, of))}%`)).then(
                        ({ file, extension, warning }) => saveVideo({ name: `${fileStem(widget.title)}.${extension}`, file, warning, size: videoSize, saving: false }),
                        (reason) => setSaved(reason instanceof Error ? reason.message : "That could not be recorded."),
                      ).finally(() => setRecording(false));
                    }}>{recording ? "Making video…" : "Export video"}</button>
                )}
                {isFilm && widget.data && (
                  <button type="button" className="btn small-btn" disabled={recording} data-chat-hint="Save the moment the film is at as a PNG picture, in the size chosen."
                    onClick={() => {
                      if (!film.current) return setSaved("Scroll the film into view first.");
                      film.current.still(videoSize).then((picture) => exportBytes(`${fileStem(widget.title)}-frame.png`, "PNG picture", picture), (reason) => setSaved(reason instanceof Error ? reason.message : "That picture could not be made."));
                    }}>Export frame</button>
                )}
              </div>
            )}
            {widget.type === "table" && widget.data && !cell && (
              <div className="genui-actions">
                <button type="button" className="btn small-btn" onClick={() => exportFile(`${fileStem(widget.title)}.csv`, "CSV data", "text/csv;charset=utf-8", tableCsv(widget.data as TableData))}>Export CSV</button>
              </div>
            )}
            {staged && !locked && <ChangeBox title={widget.title} send={send} />}
            {(note || saved) && <div className="genui-note" role="status">{note || saved}</div>}
            {onHud.note && <div className="genui-note" role="status">{onHud.note}</div>}
          </div>
        )}
        <footer className="genui-foot">
          <span>{by}{cell ? "" : ` · ${clock(at)}`} · {widget.run} · v{widget.version}</span>
          {!cell && <button type="button" className="genui-source-toggle" aria-expanded={showSource} onClick={() => setShowSource((now) => !now)}>{showSource ? "Hide source" : "Source"}</button>}
        </footer>
        {showSource && <pre className="genui-source">{source}</pre>}
      </Frame>
    </div>
  );
}

/** Under a pinned card: say what should change, and the AIs you are asking post it again, changed. */
function ChangeBox({ title, send }: { title: string; send: (action: string, payload?: Record<string, unknown>) => Promise<boolean> }) {
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const ask = async () => {
    if (!text.trim() || busy) return;
    setBusy(true);
    try { if (await send(CHANGE_ACTION, { text })) setText(""); } finally { setBusy(false); }
  };
  return (
    <form className="genui-change-box" onSubmit={(event) => { event.preventDefault(); void ask(); }}>
      <input type="text" value={text} maxLength={2000} disabled={busy} aria-label={`Ask for a change to ${title}`}
        placeholder="Ask for a change: add a river, make the tread deeper, move this to Done…" onChange={(event) => setText(event.target.value)} />
      <button type="submit" className="btn small-btn" disabled={busy || !text.trim()}>Ask</button>
    </form>
  );
}

/** The pinned widget, beside the chat. It draws nothing while no widget is pinned. */
export function WidgetStage() {
  const stage = useSyncExternalStore(subscribeStage, readStage);
  if (!stage) return null;
  return (
    <aside className="genui-stage" aria-label="Pinned widget">
      <WidgetCard key={`${stage.id}@${stage.version}`} source={stage.source} eventId={stage.eventId} by={stage.by} at={stage.at} reveal staged />
    </aside>
  );
}

/**
 * One closed widget fence. A payload that passes its checks is drawn by Consilium in the theme; one
 * that does not, or whose drawing throws, is shown as plain text, so a bad widget never breaks
 * the chat.
 */
export function WidgetCard({ source, eventId = "", by, at, reveal = false, writing = false, order = 0, staged = false, cell }: { source: string; eventId?: string; by: string; at: number; reveal?: boolean; writing?: boolean; order?: number; staged?: boolean; cell?: InCell }) {
  const parsed = useMemo(() => {
    const result = parseWidget(source);
    if (result.ok) result.widget.origin = { eventId, source };
    return result;
  }, [source, eventId]);
  if (!parsed.ok) return <WidgetFallback source={source} error={parsed.error} reveal={reveal} order={order} />;
  const text = <WidgetFallback source={source} error="it could not be drawn on this computer." reveal={reveal} order={order} />;
  return (
    <DrawGuard fallback={text}>
      <WidgetShell key={eventId} widget={parsed.widget} source={source} by={by} at={at} reveal={reveal} writing={writing} order={order} staged={staged} cell={cell} />
    </DrawGuard>
  );
}

/** A `WIDGET-ACTION:` line in the person's own message, said in words instead of as JSON. */
/**
 * A widget made by an edit: the conversation's index has already applied the edit to the version
 * before it, so this draws the result like any widget, or says in plain text why it could not.
 */
export function WidgetEditCard({ source, eventId, by, at, reveal = false, writing = false, order = 0 }: { source: string; eventId: string; by: string; at: number; reveal?: boolean; writing?: boolean; order?: number }) {
  const index = useSyncExternalStore(subscribeHub, readHub);
  const read = useMemo(() => readWidgetEdit(source), [source]);
  if (!read.ok) return <WidgetFallback source={source} error={read.error} reveal={reveal} order={order} />;
  const key = editKey(eventId, read.edit.id, read.edit.version);
  const made = index.sources.get(key);
  if (made === undefined) {
    return <WidgetFallback source={source} error={index.failed.get(key) ?? "the widget it changes is not in this conversation."} reveal={reveal} order={order} />;
  }
  return <WidgetCard source={made} by={by} eventId={eventId} at={at} reveal={reveal} writing={writing} order={order} />;
}

export function WidgetActionLine({ text }: { text: string }) {
  const action = readActionLine(text);
  if (!action) return <>{text}</>;
  // A request to change a card is your own words, so it is shown as them.
  if (action.action === CHANGE_ACTION && typeof action.payload.text === "string") {
    return <span className="genui-action-line" title={text}>↳ change {action.widget_id} v{action.version}: {action.payload.text}</span>;
  }
  return <span className="genui-action-line" title={text}>↳ {action.action.replaceAll("_", " ")} · {action.widget_id} v{action.version}</span>;
}
