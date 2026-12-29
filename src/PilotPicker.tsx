import { useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { ACCESS_LEVELS, type AgentInfo } from "./api";
import type { Harness } from "./council-harnesses";

export interface PilotMenu {
  agents: AgentInfo[];
  saved: Harness[];
  assign: (harness: Harness, agent: string) => void;
  assignMany?: (targets: Harness[], agent: string) => void;
  error: string;
}

interface PilotProps {
  agents: AgentInfo[];
  name?: string;
  value: string;
  choose: (agent: string) => void;
}

export const PILOT_ACTION = "Choose Pilot Ai";
export const pilotLabel = (name?: string) => name ? `${PILOT_ACTION} for ${name}` : PILOT_ACTION;

/** The Council flyout and every picker use the same choices, including a stale assignment. */
export function PilotOptions({ agents, name, value, choose, children }: PilotProps & { children?: ReactNode }) {
  const unavailable = value && !agents.some((a) => a.id === value);
  function option(id: string, title: string, detail?: string, disabled = false) {
    return <button type="button" role="menuitemradio" key={id} value={id} tabIndex={-1}
      className="council-control-action" aria-checked={value === id} disabled={disabled} onClick={() => choose(id)}>
      <span className="council-control-icon" aria-hidden="true">{value === id ? "✓" : id ? title.slice(0, 1) : "–"}</span>
      <span className="council-control-text"><b>{title}</b>{detail && <small>{detail}</small>}</span>
    </button>;
  }
  return <div role="menu" className="pilot-options" aria-label={pilotLabel(name)} onKeyDown={(event) => {
    if (!["ArrowUp", "ArrowDown", "Home", "End"].includes(event.key)) return;
    event.preventDefault();
    const items = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>("button:enabled"));
    const index = items.indexOf(document.activeElement as HTMLButtonElement);
    const next = event.key === "Home" ? 0 : event.key === "End" ? items.length - 1
      : (index + (event.key === "ArrowDown" ? 1 : -1) + items.length) % items.length;
    items[next]?.focus();
  }}>
    {children}
    {unavailable && option(value, value, "Unavailable in this chat", true)}
    {!agents.length && <div className="harness-no-ai">No AIs available in this chat.</div>}
    {[false, true].map((local) => {
      const group = agents.filter((a) => !!a.local_model === local);
      const label = local ? "Local AIs" : "Cloud AIs";
      return group.length > 0 && <div key={label} role="group" aria-label={label}>
        <div className="harness-group-label">{label}</div>
        {group.map((a) => {
          const access = ACCESS_LEVELS.find((level) => level.id === a.access)?.name;
          const power = a.local_power === "off" ? "Off" : a.local_power === "starting" ? "Starting…" : "";
          const state = !a.member ? "Add to Council to run" : !a.available && !power ? "Unavailable" : "";
          const detail = [access, power, state].filter(Boolean).join(" · ") || undefined;
          return option(a.id, a.name, detail);
        })}
      </div>;
    })}
    {option("", "No pilot assigned")}
  </div>;
}

export function PilotPicker({ agents, name, value, choose, disabled }: PilotProps & { disabled?: boolean }) {
  const id = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const popup = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const pilot = agents.find((a) => a.id === value);
  const pilotPower = pilot?.local_power === "off" ? " · Off" : pilot?.local_power === "starting" ? " · Starting…" : "";
  const status = pilot ? `${pilot.name}${pilotPower}` : value ? `${value} · Unavailable in this chat`
    : agents.length ? "No pilot assigned" : "No AIs available";

  function dismiss() {
    setOpen(false);
    trigger.current?.focus({ preventScroll: true });
  }

  useLayoutEffect(() => {
    const menu = popup.current;
    const button = trigger.current;
    if (!open || !menu || !button) return;
    // Escape the scrolling catalogue and modal. Older webviews show the menu inline.
    menu.showPopover?.();
    const place = () => {
      const rect = button.getBoundingClientRect();
      const below = window.innerHeight - rect.bottom;
      const above = below < menu.scrollHeight + 12 && rect.top > below;
      Object.assign(menu.style, {
        left: `${Math.max(8, Math.min(rect.left, window.innerWidth - menu.offsetWidth - 8))}px`,
        top: above ? "auto" : `${rect.bottom + 4}px`,
        bottom: above ? `${window.innerHeight - rect.top + 4}px` : "auto",
        maxHeight: `${Math.max(80, (above ? rect.top : below) - 12)}px`,
      });
    };
    const outside = (event: Event) => {
      if (event.target instanceof Node && !button.contains(event.target) && !menu.contains(event.target)) setOpen(false);
    };
    place();
    const selected = menu.querySelector<HTMLButtonElement>('button[aria-checked="true"]:enabled:not([value=""])');
    (selected ?? menu.querySelector<HTMLButtonElement>("button:enabled"))?.focus();
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    window.addEventListener("pointerdown", outside, true);
    window.addEventListener("focusin", outside);
    return () => {
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
      window.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("focusin", outside);
    };
  }, [open]);

  return <div className="pilot-picker" onKeyDown={(event) => {
    if (open && event.key === "Tab") dismiss();
    if (open && event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      dismiss();
    }
  }}>
    <button ref={trigger} type="button" className="pilot-trigger" aria-label={pilotLabel(name)}
      aria-haspopup="menu" aria-expanded={open} aria-controls={open ? id : undefined} aria-describedby={`${id}-status`}
      disabled={disabled || (!agents.length && !value)} onClick={() => setOpen(!open)}
      onKeyDown={(event) => {
        if (event.key === "ArrowDown") { event.preventDefault(); setOpen(true); }
      }}>
      <span>{PILOT_ACTION}</span>
      <span id={`${id}-status`} className="pilot-status">{status}</span>
      <span aria-hidden="true">▾</span>
    </button>
    {open && <div id={id} ref={popup} className="pilot-popup" popover="manual">
      <PilotOptions agents={agents} name={name} value={value} choose={(agent) => {
        dismiss();
        if (agent !== value) choose(agent);
      }} />
    </div>}
  </div>;
}

/** A pilot chosen directly in a catalogue also adds the row to the Council. */
export function CatalogPilot({ menu, harness }: { menu: PilotMenu; harness: Harness }) {
  const saved = menu.saved.find((h) => h.id === harness.id);
  return <div className="catalog-pilot">
    <PilotPicker agents={menu.agents} value={saved?.agent ?? ""} name={harness.name}
      choose={(agent) => menu.assign(harness, agent)} />
    {saved ? <small role="status">In Council</small> :
      <button type="button" className="link" onClick={() => menu.assign(harness, "")}>Add to Council</button>}
  </div>;
}
