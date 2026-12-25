import { memo, useEffect, useMemo, useState, type CSSProperties } from "react";
import { api, onDraft, onEvent, onTurn, senderName, type AgentInfo } from "./api";
import { draftParts, draftsOfTurn, withDraft, withoutDraft, type Drafts } from "./live-drafts.mjs";
import "./live-drafts.css";

/**
 * What each AI is writing right now, at the end of the conversation. It listens for itself, so
 * text arriving several times a second redraws only the draft and not the window around it.
 * Give it `key={conversation}`: a draft belongs to one conversation.
 */
export function LiveDrafts({ conversation, agents, colorOf }: {
  conversation: string;
  agents: AgentInfo[];
  colorOf: (agent: string, agents: AgentInfo[]) => string;
}) {
  const [drafts, setDrafts] = useState<Drafts>({});

  useEffect(() => {
    let gone = false;
    let heard = false;
    const listening = [
      onDraft((draft) => {
        if (draft.conversation !== conversation) return;
        heard = true;
        setDrafts((now) => withDraft(now, conversation, draft));
      }),
      // The finished message takes the draft's place.
      onEvent((event) => {
        if (event.conversation !== conversation) return;
        heard = true;
        setDrafts((now) => withoutDraft(now, event.sender));
      }),
      onTurn((turn) => {
        if (turn.conversation !== conversation) return;
        heard = true;
        setDrafts((now) => draftsOfTurn(now, turn));
      }),
    ];
    // A window opened, reloaded or switched here halfway through an answer missed the earlier
    // drafts. Anything heard since asking is newer than this snapshot.
    void Promise.all(listening).then(() => {
      if (gone) return;
      heard = false;
      return api.liveTurn(conversation).then((live) => {
        if (gone || heard || !live) return;
        setDrafts(live.drafts.reduce<Drafts>((all, draft) => withDraft(all, conversation, draft), {}));
      });
    }).catch(() => undefined);
    return () => {
      gone = true;
      for (const one of listening) void one.then((stop) => stop()).catch(() => undefined);
    };
  }, [conversation]);

  return Object.keys(drafts).sort().map((agent) => (
    <Draft key={agent} agent={agent} name={senderName(agent, agents)} color={colorOf(agent, agents)} text={drafts[agent]} />
  ));
}

const Draft = memo(function Draft({ agent, name, color, text }: { agent: string; name: string; color: string; text: string }) {
  const parts = useMemo(() => draftParts(text), [text]);
  return (
    // Not announced as it grows: a screen reader would start over with every word. The
    // Explainability line says who is working, and the finished message is read as usual.
    <article className={`msg live-draft from-${agent}`} style={{ "--sender": color } as CSSProperties} aria-busy="true" aria-label={`${name} is writing`}>
      <div className="msg-head">
        <span className="who">{name}</span>
        <span className="live-draft-mark">writing…</span>
      </div>
      <div className="body">
        {parts.map((part, index) => part.kind === "text" ? <div key={index} className="live-draft-text">{part.text}</div>
          : part.kind === "code" ? <pre key={index}><code>{part.text}</code></pre>
          : <div key={index} className="live-draft-drawn">{part.text}{part.closed ? "" : "…"}</div>)}
      </div>
    </article>
  );
});

/** The switch for live drafts, in Settings with the other choices about how AIs answer. */
export function LiveRepliesSwitch({ on, onSaved, onError }: {
  on: boolean;
  onSaved: (on: boolean) => void;
  onError: (message: string) => void;
}) {
  return (
    <>
      <label className="toggle">
        <input
          type="checkbox"
          checked={on}
          onChange={(event) => {
            const next = event.target.checked;
            api.setLiveReplies(next).then(() => onSaved(next)).catch((error) => onError(`Couldn't update setting: ${error}`));
          }}
        />
        Show answers while they are being written
      </label>
      <p className="muted small">
        On unless you turn it off. Claude, Antigravity, chat-API and local AIs show their answer as it grows; Codex shows each
        passage when it is finished; Gemini CLI shows its answer at the end. Commands, cards and requests appear with the finished
        message, and only that is saved.
      </p>
    </>
  );
}
