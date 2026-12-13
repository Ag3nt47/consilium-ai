import { useState } from "react";
import { api, type AgentInfo } from "./api";

/** Whether this AI is a local model on this computer that is switched off (or still starting). */
export function isLocalOffline(a: AgentInfo): boolean {
  return a.local_power === "off" || a.local_power === "starting";
}

/** Plain-words summary of a Turn On attempt that stopped because memory was short. */
export function shortMemoryMessage(r: { detail: string; freed: string[]; top_apps: string[] }): string {
  const lines = [r.detail];
  if (r.freed.length) lines.push("", "Already done to make room:", ...r.freed.map((f) => `• ${f}`));
  if (r.top_apps.length) lines.push("", "Using the most memory now:", ...r.top_apps.map((a) => `• ${a}`));
  lines.push("", "Start it anyway?");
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
  if (!agent.local_power) return null;
  const on = agent.local_power === "on";
  const starting = busy || agent.local_power === "starting";

  async function toggle() {
    if (starting) return;
    setBusy(true);
    try {
      if (on) {
        await api.localPowerOff(agent.id, conversation);
      } else {
        let r = await api.localPowerOn(agent.id, false, conversation);
        if (r.state !== "on" && r.short_by_mb != null) {
          if (!confirm(shortMemoryMessage(r))) return;
          r = await api.localPowerOn(agent.id, true, conversation);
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
  return (
    <button
      type="button"
      className={`local-power-btn ${on ? "is-on" : "is-off"}${compact ? " compact" : ""}`}
      onClick={(e) => {
        e.stopPropagation();
        void toggle();
      }}
      disabled={starting}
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
  );
}
