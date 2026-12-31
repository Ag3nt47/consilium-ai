import { useId, useRef, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { overWindow, useHeldFocus } from "./focus";

/** A panel along the right edge that leaves the rest of the window in use. Escape closes it. */
export function Drawer({ title, note, actions, className = "", onClose, children }: {
  title: ReactNode; note?: ReactNode; actions?: ReactNode; className?: string; onClose: () => void; children: ReactNode;
}) {
  const panel = useRef<HTMLElement>(null);
  const id = useId();
  useHeldFocus(panel, false);
  return createPortal(
    <aside ref={panel} className={`kit kit-drawer ${className}`} aria-labelledby={id} tabIndex={-1}
      onKeyDown={(event) => { if (event.key === "Escape" && !event.defaultPrevented) { event.stopPropagation(); onClose(); } }}>
      <header className="kit-dialog-head">
        <div className="kit-dialog-title"><h2 id={id}>{title}</h2>{note && <p>{note}</p>}</div>
        {actions}
        <button type="button" className="kit-close" title="Close (Esc)" aria-label="Close" onClick={onClose}><span aria-hidden="true" /></button>
      </header>
      <div className="kit-dialog-body">{children}</div>
    </aside>,
    overWindow(),
  );
}
