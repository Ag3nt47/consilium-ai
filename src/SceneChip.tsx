// What the chat shows for a `scene` fence: a chip, not a renderer.
//
// The Aurelia HUD draws a scene. This says which storyline went there and what became of it,
// lists what it holds so the chat still reads when Aurelia is closed, and passes the pointer
// both ways: resting on a line here lights that element on the HUD, and resting on an element
// there lights its line here. See scene.mjs for what Consilium does and does not own.

import { useEffect, useMemo, useState, useSyncExternalStore } from "react";
import { api, IN_APP } from "./api";
import { createSceneLink, type SceneLink, type SceneLinkStatus, type SceneSocket } from "./aurelia-link.mjs";
import {
  actionFromAurelia, deliverChoice, describeScene, indexScenes, parseSceneFence, pendingScenes, readSceneActionLine, sceneText, toWire, wireStoryline,
  type SceneChoice, type SceneEvent, type SceneMessage, type Storyline,
} from "./scene.mjs";
import "./scene-chip.css";

// ---------------------------------------------------------------------------------------------
// The hub: one link to Aurelia for the whole app, and what Aurelia has said about each
// storyline since the app started. The app feeds it (useAureliaScenes); every chip reads it.

/** The window must still be open after the asynchronous recipient checks. */
type Deliver = (conversation: string, choice: SceneChoice, stillOpen: () => boolean) => unknown;

interface Feedback {
  /** When Consilium last handed this storyline to Aurelia. */
  sentAt: number;
  /** The element under the pointer on the HUD. */
  focus: { window: string; key: string } | null;
  closed: string[];
  chosen: string;
  /** Why the last choice did not reach the AI. */
  unsent: string;
  ended: { summary: string; by: string } | null;
  refused: string;
}
interface Owner { conversation: string; stories: Map<string, Storyline> }

const OFF: SceneLinkStatus = { state: "absent", hud: false, reason: "" };
let link: SceneLink | null = null;
let linkStatus = OFF;
let revision = 0;
let lastSent = "";
let hubDeliver: Deliver | null = null;
const feedback = new Map<string, Feedback>();
const owners = new Map<string, Map<string, Owner>>();
const sentFences = new Set<string>();
const answered = new Set<string>();
const listeners = new Set<() => void>();
/** Who hears about the person's own cards on the HUD: `receive` answers true for a message that is about one of them. */
interface CardPort { receive(frame: Record<string, unknown>): boolean; linkChanged(): void }
let cardPort: CardPort | null = null;
const subscribe = (listener: () => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; };
const readRevision = () => revision;
function changed() {
  revision += 1;
  for (const listener of listeners) listener();
}

function noted(wireId: string): Feedback {
  let known = feedback.get(wireId);
  if (!known) {
    known = { sentAt: 0, focus: null, closed: [], chosen: "", unsent: "", ended: null, refused: "" };
    feedback.set(wireId, known);
    // Only the storylines of this sitting are remembered.
    if (feedback.size > 200) {
      const oldest = feedback.keys().next().value as string;
      feedback.delete(oldest);
      owners.delete(oldest);
    }
  }
  return known;
}

const text = (value: unknown) => (typeof value === "string" ? value : "");

/** Something Aurelia said: where the pointer is, what was closed or chosen, or a refusal. */
function fromAurelia(frame: Record<string, unknown>) {
  // A card the person put on the HUD is not a scene an AI wrote: its messages are the card's.
  if (cardPort?.receive(frame)) return;
  const wireId = text(frame.storyline_id) || (frame.type === "ERROR" ? lastSent : "");
  if (!wireId) return;
  const known = noted(wireId);
  if (frame.type === "SYNC_FOCUS") {
    known.focus = frame.active === false ? null : { window: text(frame.source_window), key: text(frame.focus_key) };
  } else if (frame.type === "WINDOW_CLOSED") {
    owners.get(wireId)?.delete(text(frame.window_id));
    known.closed = [...known.closed, text(frame.window_id)];
    if (known.focus?.window === frame.window_id) known.focus = null;
  } else if (frame.type === "SCENE_RESOLVE") {
    owners.delete(wireId);
    known.ended = { summary: text(frame.summary_badge), by: text(frame.resolved_by) || "user" };
    known.focus = null;
  } else if (frame.type === "ERROR") {
    // Only a refusal of the scene itself is the chip's business. A pointer sent to a storyline
    // that has since closed, or sent too fast, is not.
    if (!["invalid_message", "too_many_storylines", "not_owner"].includes(text(frame.code))) return;
    owners.delete(wireId);
    known.refused = text(frame.message) || "Aurelia refused the scene.";
  } else if (frame.type === "USER_ACTION") {
    // An open conversation is not proof that this deck was sent to this HUD.
    const windowId = text(frame.source_window);
    const owner = owners.get(wireId)?.get(windowId);
    const action = owner && actionFromAurelia(frame, owner.conversation, owner.stories);
    // A deck is answered once. A second click, or one Consilium cannot place, says nothing.
    const once = JSON.stringify([wireId, windowId, action?.origin.eventId]);
    if (owner && action && hubDeliver && !answered.has(once)) {
      answered.add(once);
      const send = hubDeliver;
      const stillOpen = () => owners.get(wireId)?.get(windowId) === owner && linkStatus.state === "ready" && linkStatus.hud;
      void deliverChoice(known, readSceneActionLine(action.line)?.label || text(frame.action_id), () => send(owner.conversation, action, stillOpen))
        .then((sent) => { if (!sent) { answered.delete(once); changed(); } });
    }
  }
  changed();
}

function ensureLink(): SceneLink | null {
  if (link || !IN_APP || typeof WebSocket !== "function") return link;
  link = createSceneLink({
    readBus: () => api.aureliaSceneBus(),
    openSocket: (url) => new WebSocket(url) as unknown as SceneSocket,
    onChange: (status) => {
      linkStatus = status;
      // Aurelia's bus and its storylines go together. Once the link drops, nothing sent before
      // can be assumed to be on the HUD still.
      if (status.state !== "ready") {
        owners.clear();
        answered.clear();
        for (const known of feedback.values()) { known.sentAt = 0; known.focus = null; }
      }
      cardPort?.linkChanged();
      changed();
    },
    onMessage: fromAurelia,
  });
  link.start();
  return link;
}

/** Hands messages to Aurelia. False when there is no link to send them on. */
function hand(messages: readonly SceneMessage[], conversation: string, eventId: string, stories: Map<string, Storyline>, captionsOnly: boolean): boolean {
  if (!link || linkStatus.state !== "ready") return false;
  for (const message of messages) {
    const wire = toWire(message, conversation, { captionsOnly });
    if (!link.send(wire)) return false;
    const known = noted(wire.storyline_id);
    known.sentAt = Date.now();
    known.refused = "";
    if (message.type === "SCENE_RESOLVE") owners.delete(wire.storyline_id);
    if (message.type === "SCENE_SPAWN") {
      known.ended = null; known.closed = []; known.chosen = ""; known.unsent = "";
      const story = stories.get(message.storyline_id);
      const decks = owners.get(wire.storyline_id) ?? new Map<string, Owner>();
      describeScene(message).windows.forEach((window, i) => {
        decks.delete(window.id);
        if (window.component !== "action_deck") return;
        const deck = story?.windows.get(window.id);
        if (!story || story.resolved || !deck?.origin || deck.origin.eventId !== eventId
          || deck.origin.source !== JSON.stringify(message.windows?.[i])) {
          known.unsent = "These choices are out of date. Open the latest scene in this chat.";
          return;
        }
        // A later spawn may add other windows. Keep just this deck and its own author.
        const shown = { ...story, windows: new Map([[deck.id, deck]]) };
        decks.set(deck.id, { conversation, stories: new Map([[story.id, shown]]) });
      });
      if (decks.size) owners.set(wire.storyline_id, decks);
      else owners.delete(wire.storyline_id);
    }
    lastSent = wire.storyline_id;
  }
  changed();
  return true;
}

let hubConversation: string | null = null;
let hubStories = new Map<string, Storyline>();
let hubCaptionsOnly = false;

// ---------------------------------------------------------------------------------------------
// The same link, for a card the person puts on the HUD (WidgetCard.tsx). The app holds one
// socket to Aurelia, so a card's messages go out and come back through here too.

export const aureliaLink = {
  /** Whether Aurelia's bus has greeted Consilium. False in a browser, where there is no bus. */
  ready: () => linkStatus.state === "ready",
  /** Whether a HUD is plugged into the bus to draw what is sent. */
  hudOpen: () => linkStatus.hud,
  /** Sends one message. False when there is no greeted link; nothing is kept for later. */
  send: (message: object) => linkStatus.state === "ready" && link !== null && link.send(message),
  /** Whether Consilium is reading replies aloud in `conversation`, so Aurelia should only caption. */
  captionsOnly: (conversation: string) => conversation === hubConversation && hubCaptionsOnly,
  attach(port: CardPort) { cardPort = port; },
};

/**
 * Called once by the app. Keeps the link to Aurelia up, hands it each scene as its message
 * arrives, and sends a choice made on the HUD back to the AI that drew the scene.
 * `speaking` is whether Consilium is reading replies aloud in this conversation.
 */
export function useAureliaScenes(events: readonly SceneEvent[], conversation: string | null, speaking: boolean, deliver: Deliver) {
  const stories = useMemo(() => indexScenes(events), [events]);
  const status = useSyncExternalStore(subscribe, () => linkStatus.state);
  useEffect(() => { ensureLink(); }, []);
  useEffect(() => {
    hubDeliver = deliver;
    return () => { hubDeliver = null; };
  });
  useEffect(() => {
    hubConversation = conversation;
    hubStories = stories;
    hubCaptionsOnly = speaking;
    if (!conversation || status !== "ready") return;
    for (const due of pendingScenes(events, { now: Date.now(), sent: sentFences })) {
      if (hand(due.messages, conversation, due.eventId, stories, speaking)) sentFences.add(due.key);
    }
  }, [events, conversation, stories, speaking, status]);
}

// ---------------------------------------------------------------------------------------------
// The chip.

function statusLine(known: Feedback | undefined, resolvedHere: string | null): { tone: "on" | "off" | "bad" | "done"; words: string } {
  if (known?.refused) return { tone: "bad", words: `Aurelia did not show this: ${known.refused}` };
  if (known?.unsent) return { tone: "bad", words: known.unsent };
  if (known?.ended) return { tone: "done", words: known.ended.by === "ttl" ? "Folded away in Aurelia after going unanswered" : known.ended.summary ? `Resolved in Aurelia: ${known.ended.summary}` : "Closed in Aurelia" };
  if (resolvedHere) return { tone: "done", words: `Resolved: ${resolvedHere}` };
  if (linkStatus.state === "refused") return { tone: "bad", words: linkStatus.reason };
  if (linkStatus.state !== "ready") return { tone: "off", words: "Aurelia is not running, so this is shown here as text" };
  if (!known?.sentAt) return { tone: "off", words: "Not on the HUD now" };
  if (!linkStatus.hud) return { tone: "off", words: "Sent. Aurelia will show it when its HUD is open" };
  return { tone: "on", words: known.chosen ? `Shown in Aurelia · you chose ${known.chosen}` : "Shown in Aurelia" };
}

/** A `scene` fence in a message. */
export function SceneChip({ source, eventId, conversation }: { source: string; eventId: string; conversation: string }) {
  useSyncExternalStore(subscribe, readRevision);
  const parsed = useMemo(() => parseSceneFence(source), [source]);
  const [opened, setOpened] = useState<Record<string, boolean>>({});
  if (!parsed.ok) {
    return (
      <div className="scene-chip" data-tone="bad">
        <div className="scene-chip-head"><span className="scene-chip-mark">Aurelia</span><span className="scene-chip-status">This scene could not be read: {parsed.error}</span></div>
        <pre className="scene-chip-raw">{source.length > 4000 ? `${source.slice(0, 4000)}\n…` : source}</pre>
      </div>
    );
  }
  const spawn = parsed.messages.find((message) => message.type === "SCENE_SPAWN");
  const first = parsed.messages[0];
  const wireId = wireStoryline(conversation, (spawn ?? first).storyline_id);
  const known = feedback.get(wireId);
  const story = conversation === hubConversation ? hubStories.get((spawn ?? first).storyline_id) : undefined;
  const online = linkStatus.state === "ready";
  const show = () => { hand(parsed.messages, conversation, eventId, conversation === hubConversation ? hubStories : indexScenes([]), hubCaptionsOnly); };
  const point = (window: string, key: string, active: boolean) => {
    if (online && known?.sentAt && !known.ended) link?.send({ type: "SYNC_FOCUS", storyline_id: wireId, source_window: window, focus_key: key, active });
  };
  const lit = (window: string, key: string) => known?.focus?.window === window && (known.focus.key === key || known.focus.key === "*" || key === "*");

  if (!spawn) {
    // A fence that only points or resolves: one line.
    return (
      <div className="scene-chip scene-chip-line" data-tone={online && known?.sentAt ? "on" : "off"}>
        <span className="scene-chip-mark">Aurelia</span>
        <span className="scene-chip-status">{sceneText(parsed.messages) || "Stopped pointing"}</span>
      </div>
    );
  }
  const scene = describeScene(spawn);
  const state = statusLine(known, story?.resolved ?? null);
  return (
    <div className="scene-chip" data-tone={state.tone}>
      <div className="scene-chip-head">
        <span className="scene-chip-mark">Aurelia</span>
        <span className="scene-chip-title">{scene.title}</span>
        <span className="scene-chip-status" role="status">{state.words}</span>
        {online && (state.tone !== "on" || known?.ended) && <button type="button" className="scene-chip-button" onClick={show}>{known?.sentAt ? "Show again" : "Show in Aurelia"}</button>}
        {linkStatus.state === "absent" && IN_APP && <button type="button" className="scene-chip-button" onClick={() => link?.retry()}>Look for Aurelia</button>}
      </div>
      {scene.hypothesis && <p className="scene-chip-note">{scene.hypothesis}</p>}
      {!online && scene.beats.length > 0 && <p className="scene-chip-note">{scene.beats.join(" ")}</p>}
      <ul className="scene-chip-windows">
        {scene.windows.map((window) => {
          const gone = known?.closed.includes(window.id) ?? false;
          // With Aurelia drawing it, the chat keeps to the titles. Without, it shows everything.
          const open = opened[window.id] ?? !online;
          const focused = known?.focus?.window === window.id && known.focus.key !== "*" ? known.focus.key : null;
          return (
            <li key={window.id} data-closed={gone || undefined}>
              <details open={open}>
                {/* Opened by the person's own click only, so it stays as they left it when Aurelia comes or goes. */}
                <summary data-lit={lit(window.id, "*") || undefined} data-severity={window.severity}
                  onClick={(event) => { event.preventDefault(); setOpened((was) => ({ ...was, [window.id]: !open })); }}
                  onPointerEnter={() => point(window.id, "*", true)} onPointerLeave={() => point(window.id, "*", false)}>
                  <span className="scene-chip-window">{window.title}</span>
                  <span className="scene-chip-kind">{window.kind}{gone ? " · closed" : ""}</span>
                  {focused !== null && <span className="scene-chip-focus">{window.rows.find((row) => row.key === focused)?.name ?? focused}</span>}
                </summary>
                <ul className="scene-chip-rows">
                  {window.rows.filter((row) => row.text).map((row) => (
                    <li key={row.key} data-lit={(row.key !== "*" && lit(window.id, row.key)) || undefined}
                      onPointerEnter={() => point(window.id, row.key, true)} onPointerLeave={() => point(window.id, row.key, false)}>{row.text}</li>
                  ))}
                </ul>
              </details>
            </li>
          );
        })}
      </ul>
      {scene.links.length > 0 && <p className="scene-chip-links">Linked: {scene.links.map((link) => link.text).join(" · ")}</p>}
      {scene.sources.length > 0 && <p className="scene-chip-links">Sources: {scene.sources.join("; ")}</p>}
    </div>
  );
}

/** A `SCENE-ACTION:` line in the person's own message, said in words instead of as JSON. */
export function SceneActionLine({ text: line }: { text: string }) {
  const action = readSceneActionLine(line);
  if (!action) return <>{line}</>;
  return <span className="scene-action-line" title={line}>↳ chose {action.label || action.action_id} in Aurelia · {action.storyline_id}</span>;
}
