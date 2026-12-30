import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { api, onEvent, senderName, type ChatEvent } from "../../api";
import { participantColor } from "../../chat-highlights.mjs";
import { orderConversationEvents } from "../../conversation-events.mjs";
import { num } from "../../fmt";
import { useEngine } from "../backend";
import { DataTable, Dialog, EmptyState, Tabs } from "../kit";
import type { PanelProps } from "../registry";
import { readCode, readHistory } from "./api";
import { layoutCode, layoutDebate, layoutHistory, neighbours, type SpaceGraph, type SpaceNode } from "./layout.mjs";
import { createScene, type ImmersiveMode, type Look, type Scene } from "./scene";

type View = "code" | "history" | "debate";
const VIEWS = [{ id: "code", label: "Architecture" }, { id: "history", label: "History" }, { id: "debate", label: "Debate" }] as const;
const LINES: Record<View, { to: string; from: string; word: string }> = {
  code: { to: "Uses", from: "Used by", word: "files" }, history: { to: "Comes from", from: "Leads to", word: "commits" }, debate: { to: "Answers", from: "Answered by", word: "messages" },
};
const TOKENS = ["--accent", "--k-good", "--k-warn", "--k-info", "--k-bad", "--k-busy", "--k-dim"];
const sentence = (error: unknown) => (error instanceof Error ? error.message : String(error));

/** Any colour of the page as plain red, green and blue, which is all the 3D library reads. */
function plain(colour: string, element: Element) {
  const probe = document.createElement("i");
  probe.style.color = colour;
  element.append(probe);
  const pen = Object.assign(document.createElement("canvas"), { width: 1, height: 1 }).getContext("2d", { willReadFrequently: true })!;
  pen.fillStyle = getComputedStyle(probe).color;
  probe.remove();
  pen.fillRect(0, 0, 1, 1);
  const [red, green, blue] = pen.getImageData(0, 0, 1, 1).data;
  return `rgb(${red}, ${green}, ${blue})`;
}

/** The headset ways this window offers. Most windows offer none. */
function useImmersive() {
  const [modes, setModes] = useState<ImmersiveMode[] | null>(null);
  useEffect(() => {
    let over = false;
    const look = async () => {
      const found: ImmersiveMode[] = [];
      for (const mode of ["immersive-vr", "immersive-ar"] as const) if (await navigator.xr?.isSessionSupported(mode).catch(() => false)) found.push(mode);
      if (!over) setModes(found);
    };
    void look();
    // A headset can be plugged in while this is open.
    navigator.xr?.addEventListener?.("devicechange", look);
    return () => { over = true; navigator.xr?.removeEventListener?.("devicechange", look); };
  }, []);
  return modes;
}

function useGraph(view: View, { ctx }: PanelProps) {
  const { conversation, agents } = ctx;
  const nothing = () => Promise.resolve(null);
  const code = useEngine(() => (conversation && view === "code" ? readCode({ conversation }) : nothing()), undefined, [conversation, view]);
  const history = useEngine(() => (conversation && view === "history" ? readHistory({ conversation }) : nothing()), undefined, [conversation, view]);
  const debate = useEngine<ChatEvent[] | null>(() => (conversation && view === "debate" ? api.load(conversation).then(orderConversationEvents) : nothing()), undefined, [conversation, view]);
  const { refresh } = debate;
  useEffect(() => {
    if (view !== "debate" || !conversation) return;
    let timer = 0;
    const heard = onEvent((event) => { if (event.conversation === conversation && event.kind === "message") { window.clearTimeout(timer); timer = window.setTimeout(() => void refresh(), 400); } });
    return () => { window.clearTimeout(timer); void heard.then((stop) => stop()); };
  }, [view, conversation, refresh]);
  const graph = useMemo<SpaceGraph | null>(() => (view === "code" ? code.data && layoutCode(code.data) : view === "history" ? history.data && layoutHistory(history.data)
    : debate.data && layoutDebate(debate.data, (sender) => senderName(sender, [...agents]))), [view, code.data, history.data, debate.data, agents]);
  const hidden = graph?.hidden ?? 0, unread = view === "code" ? code.data?.left_out ?? 0 : 0;
  const note = hidden || unread ? [hidden && `${num(hidden)} more files are not drawn: the best connected are.`, unread && `${num(unread)} source files were not read: too many, too large, or a link.`].filter(Boolean).join(" ") : view === "history" && history.data?.cut ? "Only the newest 500 commits are drawn." : "";
  const { error, loading } = { code, history, debate }[view];
  return { graph, note, error, loading };
}

export function SpacePanel({ ctx, onClose }: PanelProps) {
  const [view, setView] = useState<View>(ctx.workspace ? "code" : "debate");
  const { graph, note, error, loading } = useGraph(view, { ctx, onClose });
  const [chosen, setChosen] = useState<string | null>(null);
  const [find, setFind] = useState("");
  const [list, setList] = useState(false);
  const [problem, setProblem] = useState("");
  const [inside, setInside] = useState(false);
  const host = useRef<HTMLDivElement>(null), room = useRef<HTMLDivElement>(null), scene = useRef<Scene | null>(null);
  const [ready, setReady] = useState(false);
  const modes = useImmersive();
  const at = graph && chosen ? graph.nodes.findIndex((node) => node.id === chosen) : -1;
  const node = graph && at >= 0 ? graph.nodes[at] : null;
  const newest = useRef(graph);
  newest.current = graph;

  useEffect(() => {
    let over = false;
    createScene(host.current!, (picked) => setChosen(picked === null ? null : newest.current?.nodes[picked]?.id ?? null)).then((made) => {
      if (over) return made.dispose();
      scene.current = made;
      setReady(true);
    }, (why) => { if (!over) { setProblem(`This window cannot draw in 3D (${sentence(why)}). The list shows the same.`); setList(true); } });
    return () => { over = true; scene.current?.dispose(); scene.current = null; };
  }, []);
  const look = useMemo<Look | null>(() => {
    const element = room.current;
    if (!graph || !element || !ready) return null;
    const styles = getComputedStyle(element);
    return {
      colours: Object.fromEntries(graph.groups.map(({ name }, nth) => {
        const sender = view === "debate" ? graph.nodes.find((one) => one.group === name)?.sender : undefined;
        return [name, plain(sender && sender !== "human" ? participantColor(sender, ctx.agents) : `var(${TOKENS[nth % TOKENS.length]})`, element)];
      })),
      line: plain("var(--k-dim)", element), text: plain("var(--text)", element), back: plain("var(--k-well)", element), font: styles.fontFamily,
    };
  }, [graph, ready, view, ctx.agents, ctx.facts.theme]);
  useEffect(() => { if (graph && look) scene.current?.show(graph, look); }, [graph, look]);
  useEffect(() => { if (ready) scene.current?.choose(at < 0 ? null : at); }, [at, ready, look]);

  const change = (next: View) => { setView(next); setChosen(null); setFind(""); };
  const keys = (event: KeyboardEvent) => {
    const act = { ArrowLeft: () => scene.current?.turn(-0.03, 0), ArrowRight: () => scene.current?.turn(0.03, 0), ArrowUp: () => scene.current?.turn(0, -0.02), ArrowDown: () => scene.current?.turn(0, 0.02),
      "+": () => scene.current?.zoom(0.88), "=": () => scene.current?.zoom(0.88), "-": () => scene.current?.zoom(1.14) }[event.key];
    if (act) { event.preventDefault(); act(); }
  };
  const enter = async (mode: ImmersiveMode) => {
    setProblem("");
    try { await scene.current?.enter(mode, () => setInside(false)); setInside(true); } catch (why) { setProblem(`The headset could not be used: ${sentence(why)}`); }
  };
  const words = LINES[view];
  const found = useMemo(() => { const low = find.trim().toLowerCase(); return low && graph ? graph.nodes.filter((one) => `${one.label} ${one.detail}`.toLowerCase().includes(low)).slice(0, 12) : []; }, [find, graph]);
  const joined = graph && node ? neighbours(graph.edges, at) : null;
  const links = (title: string, places: number[]) => places.length > 0 && (
    <section><h4>{title} <small>{num(places.length)}</small></h4><ul>{places.slice(0, 40).map((one) => (
      <li key={one}><button type="button" className="link" title={graph!.nodes[one].detail} onClick={() => setChosen(graph!.nodes[one].id)}>{graph!.nodes[one].label}</button></li>
    ))}</ul></section>
  );
  const empty = graph && !graph.nodes.length;
  return (
    <Dialog title="3D view of the work" size="full" className="space" onClose={onClose}
      note={modes === null ? "Looking for a headset…" : modes.length ? "Drag to turn, scroll to come closer. A headset is ready." : "Drag to turn, scroll to come closer. This window offers no headset, and none is needed."}
      footer={<>
        <button type="button" className="btn ghost" aria-pressed={list} onClick={() => setList(!list)}>{list ? "Show in 3D" : "Show as a list"}</button>
        {inside ? <button type="button" className="btn primary" onClick={() => scene.current?.leave()}>Leave the headset</button>
          : modes?.map((mode) => <button key={mode} type="button" className="btn primary" disabled={!graph?.nodes.length || !ready} onClick={() => void enter(mode)}>{mode === "immersive-vr" ? "View in the headset" : "Place it in the room"}</button>)}
        <button type="button" className={modes?.length ? "btn ghost" : "btn primary"} onClick={onClose}>Done</button>
      </>}>
      <Tabs label="What to look at" tabs={VIEWS} value={view} onChange={change} />
      {(error || problem) && <p className="kit-error" role="alert">{error || problem}</p>}
      <div className="space-split">
        <div className="space-room" ref={room} hidden={list || !!empty}>
          {/* An application of its own: the arrow keys turn it instead of reading. */}
          <div className="space-stage" ref={host} role="application" tabIndex={0} onKeyDown={keys}
            aria-label={graph ? `${num(graph.nodes.length)} ${words.word} in 3D. Arrow keys turn it, plus and minus come closer and go back. The same is in the list and in the search beside it.` : "3D view"} />
          {loading && !graph && <p className="kit-note space-wait" role="status">Reading…</p>}
        </div>
        {list && graph && !empty && <div className="space-list"><DataTable<SpaceNode> caption={`All ${words.word}`} rows={graph.nodes} rowKey={(one) => one.id} height="100%" columns={[
          { id: "name", label: "Name", sort: (one) => one.label, render: (one) => <button type="button" className="link" onClick={() => setChosen(one.id)}>{one.label}</button> },
          { id: "group", label: view === "code" ? "Part" : view === "history" ? "Line" : "Who", sort: (one) => one.group, render: (one) => one.group },
          { id: "detail", label: "About", render: (one) => <span className="space-about">{one.detail}</span> },
        ]} /></div>}
        {empty && <EmptyState title={view === "debate" ? "Nobody has said anything yet." : "Nothing to draw."}>{view === "code" ? "The project has no Rust, TypeScript, JavaScript, CSS or Python file that Git knows." : null}</EmptyState>}
        <aside aria-label="Details">
          <input type="search" value={find} placeholder={`Find in ${num(graph?.nodes.length ?? 0)} ${words.word}`} aria-label={`Find in the ${words.word}`} onChange={(event) => setFind(event.target.value)} />
          {find.trim() && <ul className="space-found">{found.map((one) => <li key={one.id}><button type="button" className="link" onClick={() => { setChosen(one.id); setFind(""); }}>{one.label}</button></li>)}{!found.length && <li className="kit-note">Nothing found.</li>}</ul>}
          {node && joined ? <div className="space-node" aria-live="polite">
            <h3>{node.label}</h3><p>{node.detail}</p>
            {links(words.to, joined.to)}{links(words.from, joined.from)}
            <button type="button" className="btn ghost small-btn" onClick={() => setChosen(null)}>Show everything</button>
          </div> : graph && look && <ul className="space-groups">{graph.groups.slice(0, 16).map(({ name, count }) => (
            <li key={name}><i aria-hidden="true" style={{ background: look.colours[name] }} /><span>{name}</span><small>{num(count)}</small></li>
          ))}</ul>}
          {note && <p className="kit-note">{note}</p>}
        </aside>
      </div>
    </Dialog>
  );
}
