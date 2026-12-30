import { useId, type ReactNode } from "react";
import "./reach.css";

/** One labelled box to type in. `secret` hides what is typed and keeps browsers from storing it. */
export function Field({ label, note, value, onChange, secret = false, rows, placeholder, disabled, mono }: {
  label: ReactNode; note?: ReactNode; value: string; onChange: (value: string) => void;
  secret?: boolean; rows?: number; placeholder?: string; disabled?: boolean; mono?: boolean;
}) {
  const id = useId();
  const shared = { id, value, placeholder, disabled, "aria-describedby": note ? `${id}-note` : undefined, spellCheck: false, autoComplete: secret ? "new-password" : "off", "data-mono": mono || undefined };
  return (
    <div className="reach-field">
      <label htmlFor={id}>{label}</label>
      {rows ? <textarea {...shared} rows={rows} onChange={(event) => onChange(event.target.value)} />
        : <input {...shared} type={secret ? "password" : "text"} onChange={(event) => onChange(event.target.value)} />}
      {note && <p id={`${id}-note`} className="kit-note">{note}</p>}
    </div>
  );
}
