import { useId, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { api, type AgentInfo, type LocalPowerReport } from "./api";
import { wrappedFocusIndex } from "./feature-request.mjs";

/** Whether this AI is a local model on this computer that is switched off (or still starting). */
export function isLocalOffline(a: AgentInfo): boolean {
  return a.local_power === "off" || a.local_power === "starting";
}

/** Plain-words summary of a Turn On attempt that stopped because memory was short. */
export function shortMemoryMessage(r: { detail: string; freed: string[]; top_apps: string[] }): string {
  const lines = [r.detail];
  if (r.freed.length) lines.push("", "Already done to make room:", ...r.freed.map((f) => `• ${f}`));
  if (r.top_apps.length) lines.push("", "Using the most memory now:", ...r.top_apps.map((a) => `• ${a}`));
  return lines.join("\n");
}

/**
 * The Turn On / Turn Off switch for a local offline model. Off by default: the model takes no
 * memory or CPU until this is pressed. Turning on frees room first (stops other local models
 * Consilium started) and asks before starting when memory is still short.
 */
export function LocalPowerButton({
  agent,
  onChanged,
  onError,
  compact = false,
  conversation = null,
}: {
  agent: AgentInfo;
  onChanged: () => void;
  onError: (message: string) => void;
  compact?: boolean;
  /** The open conversation, where Consilium posts each on/off status note. */
  conversation?: string | null;
}) {
  const [busy, setBusy] = useState(false);
  const [memoryWarning, setMemoryWarning] = useState<LocalPowerReport | null>(null);
  const titleId = useId();
  const detailsId = useId();
  const powerButton = useRef<HTMLButtonElement>(null);
  const restoreFocus = useRef(false);
  const on = agent.local_power === "on";
  const starting = busy || agent.local_power === "starting";

  useLayoutEffect(() => {
    if (memoryWarning || starting || !restoreFocus.current) return;
    restoreFocus.current = false;
    // The opener is disabled while the warning or a power request is in progress.
    if (document.activeElement === document.body) powerButton.current?.focus({ preventScroll: true });
  }, [memoryWarning, starting]);

  if (!agent.local_power) return null;

  function dismissWarning() {
    restoreFocus.current = true;
    setMemoryWarning(null);
  }

  async function toggle(force = false) {
    if (starting || (force && on)) return;
    if (memoryWarning) dismissWarning();
    setBusy(true);
    try {
      if (on) {
        await api.localPowerOff(agent.id, conversation);
      } else {
        const report = await api.localPowerOn(agent.id, force, conversation);
        if (report.state !== "on" && report.short_by_mb != null && !force) {
          setMemoryWarning(report);
        }
      }
    } catch (e) {
      onError(String(e));
    } finally {
      setBusy(false);
      onChanged();
    }
  }

  const label = starting ? "Starting…" : on ? "Turn Off" : "Turn On";
  return <>
    <button
      ref={powerButton}
      type="button"
      className={`local-power-btn ${on ? "is-on" : "is-off"}${compact ? " compact" : ""}`}
      onClick={(e) => {
        e.stopPropagation();
        void toggle();
      }}
      disabled={starting || memoryWarning !== null}
      aria-pressed={on}
      aria-label={`${label} ${agent.name}`}
      title={
        on
          ? `Turn ${agent.name} off: its model server stops and its memory is released`
          : `Turn ${agent.name} on: Consilium frees memory if needed, then starts its model server on this computer`
      }
    >
      <span className="local-power-icon" aria-hidden="true">⏻</span> {label}
    </button>
    {memoryWarning && createPortal(
      <div className="modal-backdrop" onClick={(event) => {
        event.stopPropagation();
        dismissWarning();
      }}>
        <div
          className="modal confirm-modal"
          role="alertdialog"
          aria-modal="true"
          aria-labelledby={titleId}
          aria-describedby={detailsId}
          onClick={(event) => event.stopPropagation()}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.preventDefault();
              event.stopPropagation();
              dismissWarning();
            }
            if (event.key === "Tab") {
              const buttons = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>("button:not(:disabled)"));
              const next = wrappedFocusIndex(buttons.indexOf(document.activeElement as HTMLButtonElement), buttons.length, event.shiftKey);
              if (next >= 0) {
                event.preventDefault();
                event.stopPropagation();
                buttons[next].focus();
              }
            }
          }}
        >
          <h2 id={titleId}>Start {agent.name} with low memory?</h2>
          <p id={detailsId} style={{ whiteSpace: "pre-line" }}>{shortMemoryMessage(memoryWarning)}</p>
          <div className="confirm-actions">
            <button type="button" className="btn" autoFocus onClick={dismissWarning}>
              Cancel
            </button>
            <button type="button" className="btn primary" onClick={() => void toggle(true)}>
              Start anyway
            </button>
          </div>
        </div>
      </div>,
      document.body,
    )}
  </>;
}
