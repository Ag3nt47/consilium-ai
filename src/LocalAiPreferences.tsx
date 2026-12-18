import { useId, useRef, useState } from "react";
import type { AgentInfo } from "./api";
import { wrappedFocusIndex } from "./feature-request.mjs";
import { isLocalOffline } from "./localpower";

/** Mirrors the priority rule for the Council's local fallback candidates. */
export function orderLocalAis(agents: AgentInfo[], favorite: string | null, order: string[]): AgentInfo[] {
  const remaining = new Map(agents.map((agent) => [agent.id, agent]));
  const prioritized: AgentInfo[] = [];
  const preferred = favorite ? [favorite, ...order] : order;
  for (const id of preferred) {
    const agent = remaining.get(id);
    if (agent) {
      prioritized.push(agent);
      remaining.delete(id);
    }
  }
  return [...prioritized, ...remaining.values()];
}

export function LocalAiPreferences({ agents, favorite, order, customOrder, onSave, onClose }: {
  agents: AgentInfo[];
  favorite: string | null;
  order: string[];
  customOrder: boolean;
  onSave: (favorite: string | null, order: string[]) => Promise<void>;
  onClose: () => void;
}) {
  const title = useId();
  const dialog = useRef<HTMLDivElement>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const ids = agents.map((agent) => agent.id);

  async function save(nextFavorite: string | null, nextOrder: string[]) {
    if (saving) return;
    const focused = document.activeElement;
    setSaving(true);
    setError("");
    try {
      await onSave(nextFavorite, nextOrder);
    } catch (error) {
      setError(`Couldn't save local AI preferences: ${error}`);
    } finally {
      setSaving(false);
      // Moving a keyed row can blur its focused button. Keep keyboard navigation in the dialog.
      if (focused instanceof HTMLButtonElement) {
        requestAnimationFrame(() => {
          if (document.activeElement === document.body && dialog.current?.contains(focused)) {
            focused.focus();
          }
        });
      }
    }
  }

  function move(index: number, to: number) {
    const firstFallback = favorite && ids[0] === favorite ? 1 : 0;
    if (index < firstFallback || to < firstFallback || to >= ids.length) return;
    const next = ids.slice();
    const [id] = next.splice(index, 1);
    next.splice(to, 0, id);
    void save(favorite, next);
  }

  function close() {
    if (!saving) onClose();
  }

  return (
    <div className="modal-backdrop" onClick={close}>
      <div
        ref={dialog}
        className="modal local-ai-preferences"
        role="dialog"
        aria-modal="true"
        aria-labelledby={title}
        aria-busy={saving}
        onClick={(event) => event.stopPropagation()}
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            event.stopPropagation();
            close();
          }
          if (event.key !== "Tab") return;
          const buttons = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>("button"));
          const next = wrappedFocusIndex(buttons.indexOf(document.activeElement as HTMLButtonElement), buttons.length, event.shiftKey);
          if (next >= 0) {
            event.preventDefault();
            buttons[next].focus();
          }
        }}
      >
        <h2 id={title}>Local AIs</h2>
        <p className="muted small">
          Available local AIs are tried in backup order. Your favorite always stays first; reorder the remaining backups.
        </p>
        {agents.length ? (
          <ol className="local-ai-order" role="list" aria-label="Local AI backup order">
            {agents.map((agent, index) => {
              const starred = favorite === agent.id;
              return (
                <li key={agent.id} className="local-ai-order-row">
                  <span className="local-ai-rank">
                    <span className="visually-hidden">Backup position </span>{index + 1}
                  </span>
                  <span className="local-ai-order-name">
                    <strong>{agent.name}</strong>
                    {isLocalOffline(agent) && <small className="muted">{agent.local_power === "starting" ? "Starting" : "Off"}</small>}
                  </span>
                  <button
                    type="button"
                    className="btn ghost local-ai-order-action local-ai-star"
                    aria-pressed={starred}
                    aria-disabled={saving}
                    aria-label={`Favorite ${agent.name}`}
                    title={starred ? `Clear ${agent.name} as favorite` : `Make ${agent.name} your favorite`}
                    onClick={() => void save(starred ? null : agent.id, order)}
                  >
                    <span aria-hidden="true">{starred ? "\u2605" : "\u2606"}</span>
                  </button>
                  <button
                    type="button"
                    className="btn ghost local-ai-order-action"
                    aria-disabled={saving || index === 0 || (favorite === ids[0] && index === 1)}
                    aria-label={`Move ${agent.name} up`}
                    title={`Move ${agent.name} up`}
                    onClick={() => move(index, index - 1)}
                  >
                    <span aria-hidden="true">↑</span>
                  </button>
                  <button
                    type="button"
                    className="btn ghost local-ai-order-action"
                    aria-disabled={saving || starred || index === agents.length - 1}
                    aria-label={`Move ${agent.name} down`}
                    title={`Move ${agent.name} down`}
                    onClick={() => move(index, index + 1)}
                  >
                    <span aria-hidden="true">↓</span>
                  </button>
                </li>
              );
            })}
          </ol>
        ) : (
          <p className="muted small">Add a local AI to the Council to set its backup position.</p>
        )}
        {error && <p className="error small" role="alert">{error}</p>}
        {saving && <span className="visually-hidden" role="status">Saving local AI preferences…</span>}
        <div className="row end">
          {(customOrder || agents.length > 1) && (
            <button
              type="button"
              className="btn ghost"
              aria-disabled={saving}
              onClick={() => void save(favorite, customOrder ? [] : ids)}
            >
              {customOrder ? "Use default order" : "Use this order"}
            </button>
          )}
          <button type="button" autoFocus className="btn primary" aria-disabled={saving} onClick={close}>Done</button>
        </div>
      </div>
    </div>
  );
}
