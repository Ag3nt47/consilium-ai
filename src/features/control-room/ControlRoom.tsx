// The Control Room: one surface over the whole window where every capability stands in its place,
// with what it is doing now. The board is read like an instrument panel: a tile is only its name,
// its state and its switch, and whatever is chosen is explained beside the board.
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent } from "react";
import { participantColor } from "../../chat-highlights.mjs";
import { setCapability, useCapabilities, useCapability } from "../capabilities";
import { openTile } from "../hub";
import { Lamp, type Tone } from "../kit/Badge";
import { WidensAsk } from "../kit/CapabilitySwitch";
import { giveFocusBack, overWindow } from "../kit/focus";
import { FeatureGuard } from "../guard";
import { Switch } from "../kit/Switch";
import type { FeatureContext, PanelProps } from "../registry";
import { STATES, STATIONS, countStates, memberState, nextBox, passes, searchScore, type StateFilter, type StateKind } from "../tiles.mjs";
import { useRoomTiles, type ShownTile } from "./room-tiles";

const TONES: Record<StateKind, Tone> = { failed: "bad", needs: "warn", working: "busy", on: "good", off: "off", ready: "plain" };
const FILTERS: { id: StateFilter; label: string; tone?: Tone }[] = [
  { id: "all", label: "All" }, { id: "needs", label: "Needs you", tone: "warn" }, { id: "working", label: "Working", tone: "busy" },
  { id: "on", label: "On", tone: "good" }, { id: "off", label: "Off", tone: "off" }, { id: "ready", label: "Ready", tone: "plain" },
];
/** Whether a tile has a switch that is not on, so that there is nothing to open yet. */
const resting = ({ tile, on }: ShownTile) => Boolean(tile.capability) && on !== true;
/** Where the person was last, so the room opens as it was left. */
let lastChosen: string | null = null;

/** The AIs of the council, each in its own colour: who is answering, who can, and what each has left. */
function CouncilStrip({ ctx }: { ctx: FeatureContext }) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => { const timer = window.setInterval(() => setNow(Date.now()), 30_000); return () => window.clearInterval(timer); }, []);
  if (!ctx.members.length) return <p className="room-council-none">No AI is in the council yet. Add one from the sidebar.</p>;
  return (
    <ul className="room-council" aria-label="The council now" tabIndex={0}>
      {ctx.members.map((agent) => {
        const state = memberState(agent, ctx.speaking, now);
        return (
          <li key={agent.id} data-kind={state.kind} style={{ "--who": participantColor(agent.id, [...ctx.agents]) } as CSSProperties}>
            <span className="room-who">{agent.name}</span>
            <span className="room-does"><Lamp tone={TONES[state.kind]} />{state.text}</span>
            {state.left !== null && <span className="room-left" title={`${Math.round(state.left)}% of its allowance left`}>
              <i style={{ transform: `scaleX(${Math.max(0, Math.min(1, state.left / 100))})` }} /><b>{Math.round(state.left)}%</b></span>}
          </li>
        );
      })}
    </ul>
  );
}

function Cell({ shown, chosen, stop, onChoose, onPress, onThrow }: {
  shown: ShownTile; chosen: boolean; stop: boolean; onChoose: () => void; onPress: () => void; onThrow: () => void;
}) {
  const { tile, state, on, saving } = shown;
  // A state that changes while it is looked at marks its tile once, so the eye finds what moved.
  const cell = useRef<HTMLDivElement>(null), before = useRef(state.kind);
  useEffect(() => {
    if (before.current === state.kind) return;
    before.current = state.kind;
    const element = cell.current;
    element?.setAttribute("data-changed", "");
    const timer = window.setTimeout(() => element?.removeAttribute("data-changed"), 1200);
    return () => window.clearTimeout(timer);
  }, [state.kind]);
  return (
    <div ref={cell} className="room-cell" role="listitem" data-kind={state.kind} data-chosen={chosen || undefined}>
      <button type="button" className="room-cell-main" data-tile={tile.id} tabIndex={stop ? 0 : -1} aria-current={chosen || undefined}
        onFocus={onChoose} onClick={onPress}>
        <Lamp tone={TONES[state.kind]} />
        <span className="room-cell-name">{tile.title}</span>
        {/* A tile that is only ready has nothing to report, and an instrument at rest is quiet. */}
        <span className={state.text === STATES.ready.word ? "visually-hidden" : "room-cell-says"}>{state.text}</span>
      </button>
      {on !== null && <button type="button" className="kit-throw" data-on={on} data-busy={saving}
        role="switch" aria-checked={on} aria-label={`${tile.title}: switch`} tabIndex={-1} onClick={onThrow} />}
    </div>
  );
}

/** The switch of the chosen tile, with the second question for one that widens what the AIs may do. */
function Chosen({ ctx, shown, asking, setAsking }: { ctx: FeatureContext; shown: ShownTile; asking: boolean; setAsking: (on: boolean) => void }) {
  const { tile, state } = shown;
  const capability = useCapability(tile.capability ?? "");
  const has = Boolean(tile.capability), Detail = tile.detail;
  const station = STATIONS.find((one) => one.id === tile.station);
  return (
    <>
      <p className="room-chosen-station">{station?.title}</p>
      <h3>{tile.title}</h3>
      <p className="room-chosen-state" data-kind={state.kind}><Lamp tone={TONES[state.kind]} />{state.text}</p>
      <p className="room-chosen-note">{tile.note}</p>
      {has && capability.known && (
        <div className="room-chosen-switch">
          <Switch on={capability.on} busy={capability.saving} label={capability.on ? "Switched on" : "Switched off"}
            onChange={(on) => { if (on && capability.info?.widens_ai) setAsking(true); else { setAsking(false); void capability.set(on); } }} />
          {capability.info?.needs && <p className="kit-note"><b>Needs</b> {capability.info.needs}</p>}
          {capability.info?.widens_ai && !asking && <p className="kit-note"><b>Widens</b> what the AIs may do, so it asks twice.</p>}
          {asking && !capability.on && <WidensAsk title={tile.title} onNo={() => setAsking(false)} onYes={async () => { await capability.set(true); setAsking(false); }} />}
          {capability.error && <p className="kit-error" role="alert">That was not saved: {capability.error}</p>}
        </div>
      )}
      {(tile.panel || tile.open) && (
        <div className="kit-row"><button type="button" className="btn primary" onClick={() => openTile(tile)}>{tile.openLabel ?? "Open"}</button></div>
      )}
      {Detail && <FeatureGuard what={`More about ${tile.title}`}><div className="room-chosen-detail"><Detail ctx={ctx} /></div></FeatureGuard>}
    </>
  );
}

export function ControlRoom({ ctx, onClose }: PanelProps) {
  const room = useRef<HTMLDivElement>(null), search = useRef<HTMLInputElement>(null), board = useRef<HTMLDivElement>(null);
  const { tiles, error } = useRoomTiles(ctx);
  const capabilities = useCapabilities();
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<StateFilter>("all");
  // What was chosen, and for which search: new words choose their best answer again.
  const [chosen, setChosen] = useState<{ id: string | null; query: string }>(() => ({ id: lastChosen, query: "" }));
  const [asking, setAsking] = useState(false);
  const counts = useMemo(() => countStates(tiles.map(({ state }) => state)), [tiles]);

  const scored = useMemo(() => tiles.map((shown) => ({ shown, score: searchScore(query, shown.tile) })), [tiles, query]);
  const visible = useMemo(() => scored.filter(({ shown, score }) => score > 0 && passes(filter, shown.state)), [scored, filter]);
  const best = query.trim() ? visible.reduce<(typeof visible)[number] | null>((top, one) => (!top || one.score > top.score ? one : top), null)?.shown.tile.id : null;
  // What the person chose, while it is on the board; otherwise the best answer to the search, or what needs them first.
  const current = visible.find(({ shown }) => shown.tile.id === (chosen.query === query ? chosen.id : best ?? chosen.id))?.shown
    ?? visible.find(({ shown }) => shown.state.kind === "needs" || shown.state.kind === "failed")?.shown ?? visible[0]?.shown ?? null;

  const choose = (id: string) => { if (id !== current?.tile.id) setAsking(false); lastChosen = id; setChosen({ id, query }); };
  const boxes = () => [...(board.current?.querySelectorAll<HTMLButtonElement>("[data-tile]") ?? [])];
  const goTo = (id: string | undefined) => { const box = boxes().find((one) => one.dataset.tile === id); box?.focus(); box?.scrollIntoView({ block: "nearest" }); };

  const turn = ({ tile }: ShownTile) => {
    const entry = capabilities.list.find((one) => one.id === tile.capability);
    choose(tile.id);
    if (!entry) return;
    if (!entry.on && entry.widens_ai) {
      setAsking(true); // The question takes the focus by itself.
    } else {
      setAsking(false);
      void setCapability(entry.id, !entry.on);
    }
  };
  const press = (shown: ShownTile) => {
    choose(shown.tile.id);
    if (resting(shown)) return;
    if (shown.tile.panel || shown.tile.open) openTile(shown.tile);
  };

  // The chosen tile stays in view when the board is cut down or filled again.
  const at = current?.tile.id;
  useEffect(() => { boxes().find((box) => box.dataset.tile === at)?.scrollIntoView({ block: "nearest" }); }, [at, query, filter]);

  // Everything behind the room is out of sight and out of reach while it is open, and dialogs open above it.
  useLayoutEffect(() => {
    document.documentElement.dataset.room = "open";
    return () => { delete document.documentElement.dataset.room; };
  }, []);
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    search.current?.focus({ preventScroll: true });
    return () => giveFocusBack(before);
  }, []);
  // A window opened from here may not take the focus by itself, and may leave it nowhere when it closes.
  useEffect(() => {
    const look = () => {
      const above = [...document.querySelectorAll<HTMLElement>('[aria-modal="true"]')].filter((dialog) => dialog !== room.current && dialog.getClientRects().length > 0).pop();
      const at = document.activeElement;
      if (above && !above.contains(at) && (at === document.body || room.current?.contains(at))) {
        (above.querySelector<HTMLElement>("button:not(:disabled), input:not(:disabled), select, textarea, a[href]") ?? above).focus();
      } else if (!above && at === document.body) (boxes().find((box) => box.tabIndex === 0) ?? search.current)?.focus({ preventScroll: true });
    };
    // After the window's own effects had their turn.
    const watch = new MutationObserver(() => window.setTimeout(look, 0));
    for (const place of new Set([overWindow(), document.body])) watch.observe(place, { childList: true });
    return () => watch.disconnect();
  }, []);

  const keys = (event: KeyboardEvent) => {
    if (event.defaultPrevented) return;
    const inSearch = event.target === search.current, box = (event.target as HTMLElement).dataset.tile;
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      if (asking) { setAsking(false); goTo(current?.tile.id); } else if (query) { setQuery(""); search.current?.focus(); } else if (filter !== "all") setFilter("all"); else onClose();
      return;
    }
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    if (inSearch) {
      if (event.key === "Enter" && current) { event.preventDefault(); if (resting(current)) goTo(current.tile.id); else press(current); }
      if (event.key === "ArrowDown") { event.preventDefault(); goTo(current?.tile.id); }
      return;
    }
    if (box === undefined || !current) return;
    if (event.key === " ") { event.preventDefault(); if (current.tile.capability) turn(current); return; }
    if (event.key.startsWith("Arrow") || event.key === "Home" || event.key === "End") {
      event.preventDefault();
      const all = boxes(), at = all.findIndex((one) => one.dataset.tile === box);
      const next = nextBox(event.key, at, all.map((one) => one.getBoundingClientRect()));
      if (next >= 0) { all[next].focus(); all[next].scrollIntoView({ block: "nearest" }); }
      else if (event.key === "ArrowUp") search.current?.focus();
      return;
    }
    // Any letter goes on with the search, wherever the focus is on the board.
    if (event.key.length === 1) { event.preventDefault(); setQuery((now) => now + event.key); search.current?.focus(); }
  };

  return (
    <div ref={room} className="kit control-room" role="dialog" aria-modal="true" aria-labelledby="control-room-title" onKeyDown={keys}>
      <header className="room-head">
        <h2 id="control-room-title">Control Room</h2>
        <input ref={search} type="search" className="room-search" value={query} placeholder="Find a capability" aria-label="Find a capability"
          aria-controls="room-board" spellCheck={false} onChange={(event) => setQuery(event.target.value)} />
        <button type="button" className="kit-close" title="Back to the conversation (Esc)" aria-label="Close the Control Room" onClick={onClose}><span aria-hidden="true" /></button>
      </header>
      <CouncilStrip ctx={ctx} />
      <div className="room-lamps" role="group" aria-label="Show">
        {FILTERS.map(({ id, label, tone }) => (
          <button key={id} type="button" aria-pressed={filter === id} data-filter={id} data-lit={(id !== "all" && counts[id] > 0) || undefined}
            disabled={id !== "all" && counts[id] === 0 && filter !== id} onClick={() => setFilter(filter === id ? "all" : id)}>
            {tone && <Lamp tone={tone} />}{label}<b>{counts[id]}</b>
          </button>
        ))}
        {capabilities.read && error && <p className="kit-error" role="alert">The switches could not be read, so all of them count as off: {error}</p>}
      </div>
      <div ref={board} id="room-board" className="room-board">
        {STATIONS.map((station) => {
          const here = visible.filter(({ shown }) => shown.tile.station === station.id);
          if (!here.length) return null;
          return (
            <section key={station.id} className="room-station" aria-labelledby={`room-${station.id}`}>
              <header><h3 id={`room-${station.id}`}>{station.title}</h3><p>{station.what}</p></header>
              <div className="room-cells" role="list">
                {here.map(({ shown }) => (
                  <Cell key={shown.tile.id} shown={shown} chosen={shown.tile.id === current?.tile.id} stop={shown.tile.id === current?.tile.id}
                    onChoose={() => choose(shown.tile.id)} onPress={() => press(shown)} onThrow={() => turn(shown)} />
                ))}
              </div>
            </section>
          );
        })}
        {!visible.length && (
          <div className="room-none" role="status">
            <strong>{query.trim() ? `Nothing here answers “${query.trim()}”.` : "Nothing is in that state now."}</strong>
            <button type="button" className="btn" onClick={() => { setQuery(""); setFilter("all"); search.current?.focus(); }}>Show everything</button>
          </div>
        )}
      </div>
      <aside className="room-chosen" aria-label="About the chosen capability">
        {current && <Chosen key={current.tile.id} ctx={ctx} shown={current} asking={asking} setAsking={setAsking} />}
      </aside>
      <footer className="room-keys" aria-hidden="true">
        <span><kbd>type</kbd> find</span><span><kbd>arrows</kbd> move</span><span><kbd>Enter</kbd> open</span><span><kbd>Space</kbd> switch</span><span><kbd>Esc</kbd> back</span>
      </footer>
    </div>
  );
}
