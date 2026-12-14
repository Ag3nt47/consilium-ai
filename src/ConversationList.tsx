import { useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { createPortal } from "react-dom";
import { api, onConversationSyncChanged, type Conversation } from "./api";
import { conversationSyncBadge, createConversationSyncReader, type ConversationSyncSnapshot } from "./conversation-sync.mjs";

const OPEN_DELAY = 90;
const CLOSE_DELAY = 260;
const PANEL_WIDTH = 280;

function panelPosition(rect: DOMRect, viewW: number, viewH: number) {
  const maxHeight = Math.min(420, Math.max(180, Math.round(viewH * 0.68)));
  const fitsRight = rect.right + 8 + PANEL_WIDTH <= viewW - 10;
  const left = fitsRight
    ? rect.right + 8
    : Math.max(10, Math.min(rect.left, viewW - PANEL_WIDTH - 10));
  const rawTop = fitsRight ? rect.top : rect.bottom + 6;
  const top = Math.max(10, Math.min(rawTop, viewH - maxHeight - 12));
  const side = fitsRight ? ("right" as const) : ("below" as const);
  return { left, top, maxHeight, side };
}

/** Shared rows reflect verified per-conversation sync; local conversations keep their usual row. */
export function ConversationList({ conversations, current, onSelect, onSyncChanged }: {
  conversations: Conversation[];
  current: string | null;
  onSelect: (id: string) => void;
  onSyncChanged: () => Promise<unknown>;
}) {
  const [sync, setSync] = useState<ConversationSyncSnapshot>({ statuses: {}, verified: false });
  const [hovered, setHovered] = useState(false);
  const [pinned, setPinned] = useState(false);
  const [suppressed, setSuppressed] = useState(false);
  const [pos, setPos] = useState<{ left: number; top: number; maxHeight: number; side: "right" | "below" } | null>(null);
  const [focusOnOpen, setFocusOnOpen] = useState(false);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const listRef = useRef<HTMLElement>(null);
  const openTimer = useRef<number | undefined>(undefined);
  const closeTimer = useRef<number | undefined>(undefined);

  const isOpen = pinned || (hovered && !suppressed);

  useEffect(() => {
    const reader = createConversationSyncReader(api.conversationSyncStatus, setSync);
    const refresh = () => { void reader.refresh(); };
    const invalidate = () => {
      void reader.invalidate();
      void onSyncChanged().catch(() => undefined);
    };
    const visible = () => { if (document.visibilityState === "visible") invalidate(); };
    const subscription = onConversationSyncChanged(invalidate).catch(() => () => undefined);
    const timer = setInterval(refresh, 5000);
    window.addEventListener("focus", invalidate);
    document.addEventListener("visibilitychange", visible);
    refresh();
    return () => {
      reader.stop();
      clearInterval(timer);
      window.removeEventListener("focus", invalidate);
      document.removeEventListener("visibilitychange", visible);
      void subscription.then((off) => off()).catch(() => undefined);
    };
  }, [onSyncChanged]);

  useEffect(() => () => {
    window.clearTimeout(openTimer.current);
    window.clearTimeout(closeTimer.current);
  }, []);

  const close = useCallback((refocus = false, suppressHover = false) => {
    window.clearTimeout(openTimer.current);
    window.clearTimeout(closeTimer.current);
    setPinned(false);
    setHovered(false);
    setFocusOnOpen(false);
    if (suppressHover) setSuppressed(true);
    if (refocus) triggerRef.current?.focus();
  }, []);

  const enter = () => {
    window.clearTimeout(closeTimer.current);
    window.clearTimeout(openTimer.current);
    openTimer.current = window.setTimeout(() => setHovered(true), OPEN_DELAY);
  };

  const leave = () => {
    window.clearTimeout(openTimer.current);
    window.clearTimeout(closeTimer.current);
    setSuppressed(false);
    closeTimer.current = window.setTimeout(() => setHovered(false), CLOSE_DELAY);
  };

  const updatePosition = useCallback(() => {
    const rect = triggerRef.current?.getBoundingClientRect();
    if (!rect) return;
    setPos(panelPosition(rect, window.innerWidth, window.innerHeight));
  }, []);

  useLayoutEffect(() => {
    if (!isOpen) return;
    updatePosition();
    window.addEventListener("resize", updatePosition);
    window.addEventListener("scroll", updatePosition, true);
    return () => {
      window.removeEventListener("resize", updatePosition);
      window.removeEventListener("scroll", updatePosition, true);
    };
  }, [isOpen, updatePosition]);

  useEffect(() => {
    if (!isOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        const inside = triggerRef.current === document.activeElement || panelRef.current?.contains(document.activeElement);
        close(Boolean(inside), true);
      }
    };
    const onDown = (e: MouseEvent) => {
      const target = e.target as Node;
      if (!triggerRef.current?.contains(target) && !panelRef.current?.contains(target)) {
        close(false, false);
      }
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("mousedown", onDown);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("mousedown", onDown);
    };
  }, [isOpen, close]);

  useEffect(() => {
    if (!isOpen || !focusOnOpen) return;
    const items = Array.from(listRef.current?.querySelectorAll<HTMLElement>(".conv") ?? []);
    const target = items.find((el) => el.getAttribute("aria-current") === "page") ?? items[0];
    target?.focus();
    setFocusOnOpen(false);
  }, [isOpen, focusOnOpen, pos]);

  const activeConversation = conversations.find((c) => c.id === current) ?? null;
  const activeBadge = activeConversation ? conversationSyncBadge(sync.statuses[activeConversation.id], sync.verified) : null;

  const onMenuKey = (e: ReactKeyboardEvent<HTMLElement>) => {
    const items = Array.from(listRef.current?.querySelectorAll<HTMLElement>(".conv") ?? []);
    if (!items.length) return;
    const at = items.indexOf(document.activeElement as HTMLElement);
    if (e.key === "ArrowDown" || e.key === "ArrowUp" || e.key === "Home" || e.key === "End") {
      const next = e.key === "Home" ? 0
        : e.key === "End" ? items.length - 1
        : e.key === "ArrowDown" ? (at + 1) % items.length
        : (at - 1 + items.length) % items.length;
      items[next]?.focus();
      e.preventDefault();
    } else if (e.key === "ArrowLeft") {
      close(true, true);
      e.preventDefault();
    }
  };

  return (
    <div className="chat-selection" onMouseEnter={enter} onMouseLeave={leave}>
      <button
        ref={triggerRef}
        type="button"
        className={`btn wide chat-select-btn${isOpen ? " open" : ""}`}
        aria-haspopup="menu"
        aria-expanded={isOpen}
        aria-controls="chat-selection-menu"
        onClick={() => {
          if (pinned) {
            close(false, true);
          } else {
            window.clearTimeout(openTimer.current);
            window.clearTimeout(closeTimer.current);
            setSuppressed(false);
            setPinned(true);
          }
        }}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown" || e.key === "ArrowRight") {
            setSuppressed(false);
            setPinned(true);
            setFocusOnOpen(true);
            e.preventDefault();
          }
        }}
        title={activeConversation ? `Chat Selection · Current: ${activeConversation.title}` : "Chat Selection"}
      >
        <span className="chat-select-label">
          <span className="chat-select-heading">Chat Selection</span>
          <span className="chat-select-current">
            {activeConversation ? activeConversation.title : "No conversations"}
          </span>
        </span>
        {activeBadge && <span className="conv-sync-mark" aria-hidden="true">{activeBadge.mark}</span>}
        <span className="chat-select-count">{conversations.length}</span>
        <span className="chat-select-chevron" aria-hidden>›</span>
      </button>
      {isOpen && pos && createPortal(
        <div
          id="chat-selection-menu"
          ref={panelRef}
          className={`folder-panel chat-select-panel side-${pos.side}`}
          style={{ position: "fixed", left: pos.left, top: pos.top, width: PANEL_WIDTH, zIndex: 65 }}
          onMouseEnter={enter}
          onMouseLeave={leave}
        >
          <div className="folder-panel-head">Chats · {conversations.length}</div>
          <nav
            ref={listRef}
            className="conversations folder-list chat-select-list"
            role="menu"
            aria-label="Conversations"
            style={{ maxHeight: pos.maxHeight }}
            onKeyDown={onMenuKey}
          >
            {conversations.length === 0 ? (
              <div className="folder-note">No conversations yet</div>
            ) : conversations.map((conversation, index) => {
              const badge = conversationSyncBadge(sync.statuses[conversation.id], sync.verified);
              const explanation = badge ? `${badge.label}. ${badge.reason}` : "";
              const isCurrent = conversation.id === current;
              return (
                <button
                  key={conversation.id}
                  type="button"
                  role="menuitem"
                  className={`conv folder-row${isCurrent ? " active" : ""}${badge ? ` conv-shared conv-sync-${badge.state}` : ""}`}
                  style={{ ["--i" as string]: Math.min(index, 12) }}
                  onClick={() => {
                    onSelect(conversation.id);
                    close(true, false);
                  }}
                  title={badge ? `${conversation.title}\n${explanation}` : conversation.title}
                  aria-label={badge ? `${conversation.title}. ${explanation}` : undefined}
                  aria-current={isCurrent ? "page" : undefined}
                >
                  <span className="conv-title">{conversation.title}</span>
                  {badge && <span className="conv-sync-mark" aria-hidden="true">{badge.mark}</span>}
                </button>
              );
            })}
          </nav>
        </div>,
        document.body,
      )}
    </div>
  );
}
