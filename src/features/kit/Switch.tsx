import { useId, type ReactNode } from "react";

/** An on/off setting: a real checkbox, so the keyboard and screen readers treat it as one. */
export function Switch({ on, label, note, disabled = false, busy = false, onChange }: {
  on: boolean; label: ReactNode; note?: ReactNode; disabled?: boolean; busy?: boolean; onChange: (on: boolean) => void;
}) {
  const id = useId();
  return (
    <div className="kit kit-switch" data-busy={busy || undefined}>
      <label className="toggle">
        <input type="checkbox" role="switch" checked={on} disabled={disabled || busy} aria-describedby={note ? id : undefined}
          onChange={(event) => onChange(event.target.checked)} />
        <span>{label}</span>
      </label>
      {note && <p id={id} className="kit-note">{note}</p>}
    </div>
  );
}
