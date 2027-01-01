import { useEffect, useMemo, useRef, useState } from "react";
import { api, senderName, type AgentInfo } from "./api";
import {
  MIN_QUERY, flatResults, highlightParts, searchSummary, searchTerms, type SearchOutcome,
} from "./conversation-search.mjs";
import { SimilarMessages, useSimilar } from "./MeaningSearch";
import { similarHits, similarRows } from "./meaning-search.mjs";
import "./conversation-search.css";

const WAIT_MS = 180;

function when(ts: number): string {
  const date = new Date(ts);
  const sameYear = date.getFullYear() === new Date().getFullYear();
  return date.toLocaleDateString(undefined, { month: "short", day: "numeric", ...(sameYear ? {} : { year: "numeric" }) });
}

function Marked({ text, terms }: { text: string; terms: string[] }) {
  return <>{highlightParts(text, terms).map((part, i) => (part.hit ? <mark key={i}>{part.text}</mark> : part.text))}</>;
}

/** Find a message in any conversation on this computer. Enter or a click opens it in place. */
export function ConversationSearch({ agents, current, onOpen, onClose }: {
  agents: AgentInfo[];
  current: string | null;
  onOpen: (conversation: string, event: string | null) => void;
  onClose: () => void;
}) {
  const [query, setQuery] = useState("");
  const [answer, setAnswer] = useState<{ query: string; outcome: SearchOutcome } | null>(null);
  // Hide old rows immediately, including during the debounce before a new search.
  const outcome = answer?.query === query ? answer.outcome : null;
  const [searching, setSearching] = useState(false);
  const [failed, setFailed] = useState("");
  const [index, setIndex] = useState(0);
  const listRef = useRef<HTMLDivElement>(null);
  const terms = useMemo(() => searchTerms(query), [query]);
  const ready = terms.length > 0;
  const similar = useSimilar(query, ready);
  const alike = useMemo(() => similarHits(similar.found, outcome), [similar.found, outcome]);
  const wordRows = useMemo(() => flatResults(outcome), [outcome]);
  // The word matches keep their places; similar messages arrive later and come after them.
  const rows = useMemo(() => [...wordRows, ...similarRows(alike)], [wordRows, alike]);

  useEffect(() => {
    setFailed("");
    if (!ready) {
      setAnswer(null);
      setSearching(false);
      return;
    }
    // Only the newest query's answer is kept: an earlier, slower search must not replace it.
    let stale = false;
    setSearching(true);
    const timer = window.setTimeout(() => {
      api.searchConversations(query)
        .then((found) => {
          if (stale) return;
          setAnswer({ query, outcome: found });
          setIndex(0);
        })
        .catch((error) => {
          if (stale) return;
          setAnswer(null);
          setFailed(String(error));
        })
        .finally(() => { if (!stale) setSearching(false); });
    }, WAIT_MS);
    return () => {
      stale = true;
      window.clearTimeout(timer);
    };
  }, [query, ready]);

  useEffect(() => {
    listRef.current?.querySelector<HTMLElement>(".search-row.active")?.scrollIntoView({ block: "nearest" });
  }, [index]);

  const open = (at: number) => {
    const row = rows[at];
    if (!row) return;
    onOpen(row.conversation, row.event);
    onClose();
  };

  let at = -1;
  return (
    <div className="palette-backdrop" onClick={onClose}>
      <div className="palette-modal search-modal" role="dialog" aria-modal="true" aria-label="Search every conversation" onClick={(e) => e.stopPropagation()}>
        <div className="palette-input-wrap">
          <input
            ref={(el) => el?.focus()}
            className="palette-input"
            type="search"
            aria-label="Search every conversation"
            placeholder="Search every conversation…"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                onClose();
              } else if (e.key === "ArrowDown") {
                e.preventDefault();
                setIndex((i) => Math.min(rows.length - 1, i + 1));
              } else if (e.key === "ArrowUp") {
                e.preventDefault();
                setIndex((i) => Math.max(0, i - 1));
              } else if (e.key === "Enter") {
                e.preventDefault();
                open(index);
              }
            }}
          />
          <span className="palette-shortcut-badge">Esc</span>
        </div>
        <div className="palette-list search-list" ref={listRef}>
          {!ready && (
            <div className="palette-empty">
              Type {MIN_QUERY} or more letters. A message is found when it holds every word, in any order.
            </div>
          )}
          {ready && failed && <div className="palette-empty search-failed" role="alert">The search could not run: {failed}</div>}
          {ready && !failed && outcome && outcome.groups.length === 0 && (
            <div className="palette-empty">No message or title holds {terms.length === 1 ? "that word" : "all of those words"}.</div>
          )}
          {ready && !failed && !outcome && searching && <div className="palette-empty">Searching…</div>}
          {outcome?.groups.map((group) => {
            at += 1;
            const groupAt = at;
            return (
              <div className="search-group" key={group.conversation}>
                <button
                  type="button"
                  className={`search-row search-title ${groupAt === index ? "active" : ""}`}
                  onMouseEnter={() => setIndex(groupAt)}
                  onClick={() => open(groupAt)}
                >
                  <span className="search-title-text"><Marked text={group.title} terms={terms} /></span>
                  <small>
                    {group.conversation === current ? "open now · " : ""}
                    {group.total > group.hits.length ? `${group.total} messages · ` : ""}
                    {when(group.updated)}
                  </small>
                </button>
                {group.hits.map((hit) => {
                  at += 1;
                  const hitAt = at;
                  return (
                    <button
                      type="button"
                      key={hit.event}
                      className={`search-row search-hit ${hitAt === index ? "active" : ""}`}
                      onMouseEnter={() => setIndex(hitAt)}
                      onClick={() => open(hitAt)}
                    >
                      <span className="search-who">{senderName(hit.sender, agents)}</span>
                      <span className="search-snippet"><Marked text={hit.snippet} terms={terms} /></span>
                      <small>{when(hit.ts)}</small>
                    </button>
                  );
                })}
              </div>
            );
          })}
          {ready && (
            <SimilarMessages
              {...similar}
              hits={alike}
              agents={agents}
              when={when}
              row={(hit, n, content) => (
                <button
                  type="button"
                  key={hit.event}
                  className={`search-row search-hit ${wordRows.length + n === index ? "active" : ""}`}
                  onMouseEnter={() => setIndex(wordRows.length + n)}
                  onClick={() => open(wordRows.length + n)}
                >
                  {content}
                </button>
              )}
            />
          )}
        </div>
        {ready && outcome && !failed && (
          <div className="search-foot" aria-live="polite">
            <span>{alike.length && !wordRows.length ? "No word matches" : searchSummary(outcome)}{alike.length ? ` · ${alike.length} similar in meaning` : ""}{searching ? " · searching…" : ""}</span>
            <span>↑ ↓ to move · Enter to open</span>
          </div>
        )}
      </div>
    </div>
  );
}
