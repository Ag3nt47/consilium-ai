import { useId, type ReactNode } from "react";

/** A titled part of a panel: the title on its own rule, a sentence under it, then the content. */
export function Section({ title, note, actions, className = "", children }: {
  title: ReactNode; note?: ReactNode; actions?: ReactNode; className?: string; children: ReactNode;
}) {
  const id = useId();
  return (
    <section className={`kit kit-section ${className}`} aria-labelledby={id}>
      <header className="kit-section-head"><h4 id={id}>{title}</h4>{actions}</header>
      {note && <p className="kit-note">{note}</p>}
      {children}
    </section>
  );
}
