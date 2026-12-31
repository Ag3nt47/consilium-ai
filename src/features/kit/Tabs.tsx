import { useId, useRef, type KeyboardEvent, type ReactNode } from "react";

export interface Tab<Id extends string = string> { id: Id; label: ReactNode; badge?: ReactNode }

/** Views of one thing. The arrow keys, Home and End move between them, and the view follows. */
export function Tabs<Id extends string>({ label, tabs, value, onChange, children }: {
  label: string; tabs: readonly Tab<Id>[]; value: Id; onChange: (id: Id) => void; children?: ReactNode;
}) {
  const base = useId();
  const list = useRef<HTMLDivElement>(null);
  const move = (event: KeyboardEvent) => {
    const at = tabs.findIndex((tab) => tab.id === value);
    const to = event.key === "ArrowRight" ? (at + 1) % tabs.length : event.key === "ArrowLeft" ? (at + tabs.length - 1) % tabs.length
      : event.key === "Home" ? 0 : event.key === "End" ? tabs.length - 1 : -1;
    if (to < 0) return;
    event.preventDefault();
    onChange(tabs[to].id);
    list.current?.querySelectorAll<HTMLElement>('[role="tab"]')[to]?.focus();
  };
  return (
    <div className="kit kit-tabs">
      <div ref={list} className="kit-tablist" role="tablist" aria-label={label} onKeyDown={move}>
        {tabs.map((tab) => (
          <button key={tab.id} type="button" role="tab" id={`${base}-${tab.id}`} aria-selected={tab.id === value}
            aria-controls={children === undefined ? undefined : `${base}-view`} tabIndex={tab.id === value ? 0 : -1} onClick={() => onChange(tab.id)}>
            {tab.label}{tab.badge !== undefined && <span className="kit-tab-badge">{tab.badge}</span>}
          </button>
        ))}
      </div>
      {children !== undefined && <div id={`${base}-view`} role="tabpanel" aria-labelledby={`${base}-${value}`} className="kit-tabpanel" tabIndex={0}>{children}</div>}
    </div>
  );
}
