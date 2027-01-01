import { useCallback, useEffect, useRef, useState } from "react";
import { api, IN_APP, senderName, type AgentInfo } from "./api";
import { awayText, catchUpScene, chatLines, createPresence, hasNews, headline, type CatchUp } from "./catch-up.mjs";
import { aureliaLink } from "./SceneChip";
import { toWire } from "./scene.mjs";
import "./catch-up.css";

const SEEN_KEY = "consilium.last-here";
const DAY_MS = 24 * 60 * 60_000;

const readSeen = () => { try { return localStorage.getItem(SEEN_KEY); } catch { return null; } };
const writeSeen = (now: number) => { try { localStorage.setItem(SEEN_KEY, String(now)); } catch { /* The next absence is not told. */ } };

/**
 * Notices when the person comes back after a while and reads what happened meanwhile.
 * `offer` is that briefing until it is opened or dismissed. Nothing opens by itself.
 *
 * Only what the person does counts as being here. A window left in front while they walk away
 * keeps the focus, and that is the absence most worth telling them about.
 */
export function useCatchUp(): { offer: CatchUp | null; dismiss: () => void } {
  const [offer, setOffer] = useState<CatchUp | null>(null);
  const presence = useRef(createPresence({ read: readSeen, write: writeSeen }));
  useEffect(() => {
    if (!IN_APP) return;
    let live = true;
    const here = () => {
      const since = presence.current.here(Date.now());
      if (since === null) return;
      api.catchUpSince(since)
        .then((found) => { if (live && hasNews(found)) setOffer(found); })
        .catch(() => { /* The panel says what went wrong when it is opened by hand. */ });
    };
    here();
    const signs = ["focus", "pointermove", "pointerdown", "keydown", "wheel"];
    for (const sign of signs) window.addEventListener(sign, here, { passive: true });
    return () => {
      live = false;
      for (const sign of signs) window.removeEventListener(sign, here);
    };
  }, []);
  const dismiss = useCallback(() => { presence.current.told(); setOffer(null); }, []);
  return { offer, dismiss };
}

export function CatchUpButton({ offer, onOpen, onDismiss }: { offer: CatchUp | null; onOpen: () => void; onDismiss: () => void }) {
  if (!offer) return null;
  return (
    <div className="catch-up-offer">
      <button type="button" className="btn wide" onClick={onOpen} title={headline(offer, 0)}>While you were away</button>
      <button type="button" className="link" onClick={onDismiss} aria-label="Dismiss the briefing" title="Dismiss">✕</button>
    </div>
  );
}

/** The briefing. Opened by hand without an offer, it covers the last 24 hours. */
export function CatchUpPanel({ offer, waiting, agents, onShow, onWaiting, onClose }: {
  offer: CatchUp | null;
  waiting: number;
  agents: AgentInfo[];
  onShow: (conversation: string, event: string | null) => void;
  onWaiting: () => void;
  onClose: () => void;
}) {
  const title = offer ? "While you were away" : "The last 24 hours";
  const [found, setFound] = useState(offer);
  const [failed, setFailed] = useState("");
  const [told, setTold] = useState("");
  const panel = useRef<HTMLDivElement>(null);
  const nameOf = (id: string) => senderName(id, agents);
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    panel.current?.focus();
    return () => before?.focus?.();
  }, []);
  useEffect(() => {
    if (offer) return;
    let live = true;
    api.catchUpSince(Date.now() - DAY_MS).then((next) => { if (live) setFound(next); }, (error) => { if (live) setFailed(String(error)); });
    return () => { live = false; };
  }, [offer]);

  function brief() {
    if (!found) return;
    const sent = aureliaLink.send(toWire(catchUpScene(found, waiting, nameOf, offer ? "absence" : "day"), "consilium"));
    setTold(sent ? (aureliaLink.hudOpen() ? "Aurelia is telling it now." : "Sent. Aurelia will tell it when its HUD is open.") : "Aurelia is not running.");
  }

  return (
    <div className="modal-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose(); }}>
      <div ref={panel} className="modal catch-up" role="dialog" aria-modal="true" aria-label={title} tabIndex={-1}
        onKeyDown={(event) => { if (event.key === "Escape") { event.stopPropagation(); onClose(); } }}>
        <div className="catch-up-head">
          <h2>{title}</h2>
          <button type="button" className="btn small-btn" onClick={onClose}>Close</button>
        </div>
        {failed ? <p className="error-text" role="alert">Couldn't read your conversations: {failed}</p>
          : <p aria-live="polite">{!found ? "Reading your conversations…" : hasNews(found) || waiting ? headline(found, waiting) : offer ? headline(found, 0) : "Nothing happened."}
            {found && offer && <small className="muted"> You were away for {awayText(found.until - found.since)}.</small>}</p>}
        {found && (
          <div className="catch-up-list">
            {found.chats.map((chat) => (
              <section key={chat.conversation} aria-label={chat.title}>
                <h3>{chat.title}</h3>
                <ul>{chatLines(chat, nameOf).map((line) => <li key={line.text} data-tone={line.tone}>{line.text}</li>)}</ul>
                {chat.newest && <blockquote>{nameOf(chat.newest.sender)}: {chat.newest.text}</blockquote>}
                <button type="button" className="btn small-btn" onClick={() => onShow(chat.conversation, chat.newest?.event ?? null)}>Show in chat</button>
              </section>
            ))}
            {found.more > 0 && <p className="muted small">And {found.more} more {found.more === 1 ? "conversation" : "conversations"}.</p>}
            {found.tasks_total > 0 && (
              <section aria-label="Tasks done">
                <h3>Tasks done</h3>
                <ul>{found.tasks.map((task, index) => <li key={index} data-tone="good">{task}</li>)}
                  {found.tasks_total > found.tasks.length && <li data-tone="muted">and {found.tasks_total - found.tasks.length} more</li>}</ul>
              </section>
            )}
          </div>
        )}
        <div className="catch-up-actions">
          {waiting > 0 && <button type="button" className="btn small-btn approve" onClick={onWaiting}>Answer what is waiting ({waiting})</button>}
          {found && hasNews(found) && <button type="button" className="btn small-btn" onClick={brief} title="Aurelia tells this in order, with captions or its voice">Brief me on the HUD</button>}
          {told && <small role="status">{told}</small>}
        </div>
        <p className="muted small">Read from saved messages, command receipts, missions and the task board on this computer. No AI was asked.</p>
      </div>
    </div>
  );
}

