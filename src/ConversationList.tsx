import { useEffect, useState } from "react";
import { api, onConversationSyncChanged, type Conversation } from "./api";
import { conversationSyncBadge, createConversationSyncReader, type ConversationSyncSnapshot } from "./conversation-sync.mjs";

/** Shared rows reflect verified per-conversation sync; local conversations keep their usual row. */
export function ConversationList({ conversations, current, onSelect, onSyncChanged }: {
  conversations: Conversation[];
  current: string | null;
  onSelect: (id: string) => void;
  onSyncChanged: () => Promise<unknown>;
}) {
  const [sync, setSync] = useState<ConversationSyncSnapshot>({ statuses: {}, verified: false });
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

  return (
    <nav className="conversations" aria-label="Conversations">
      {conversations.map((conversation) => {
        const badge = conversationSyncBadge(sync.statuses[conversation.id], sync.verified);
        const explanation = badge ? `${badge.label}. ${badge.reason}` : "";
        return (
          <button
            key={conversation.id}
            type="button"
            className={`conv${conversation.id === current ? " active" : ""}${badge ? ` conv-shared conv-sync-${badge.state}` : ""}`}
            onClick={() => onSelect(conversation.id)}
            title={badge ? `${conversation.title}\n${explanation}` : conversation.title}
            aria-label={badge ? `${conversation.title}. ${explanation}` : undefined}
            aria-current={conversation.id === current ? "page" : undefined}
          >
            {badge ? <>
              <span className="conv-title">{conversation.title}</span>
              <span className="conv-sync-mark" aria-hidden="true">{badge.mark}</span>
            </> : conversation.title}
          </button>
        );
      })}
    </nav>
  );
}
