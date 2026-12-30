import { useId, useRef, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { keepTab, overWindow, useHeldFocus } from "./focus";

export type DialogSize = "narrow" | "normal" | "wide" | "full";

/**
 * A window over Consilium: a title, a body that scrolls, and buttons that stay in view below it.
 * Escape, the Close button and a press outside close it. The focus goes in when it opens (to the
 * part marked `data-autofocus`, or to the window itself) and back where it was when it closes.
 */
export function Dialog({ title, note, size = "normal", actions, footer, className = "", onClose, children }: {
  title: ReactNode;
  /** One sentence under the title. */
  note?: ReactNode;
  size?: DialogSize;
  /** Small controls beside the title, before Close. */
  actions?: ReactNode;
  footer?: ReactNode;
  className?: string;
  onClose: () => void;
  children: ReactNode;
}) {
  const panel = useRef<HTMLDivElement>(null);
  const id = useId();
  useHeldFocus(panel);
  return createPortal(
    <div className="modal-backdrop kit-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose(); }}>
      <div ref={panel} className={`modal kit kit-dialog ${className}`} data-size={size} role="dialog" aria-modal="true" tabIndex={-1}
        aria-labelledby={`${id}-title`} aria-describedby={note ? `${id}-note` : undefined}
        onKeyDown={(event) => { if (event.key === "Escape" && !event.defaultPrevented) { event.stopPropagation(); onClose(); } else keepTab(event); }}>
        <header className="kit-dialog-head">
          <div className="kit-dialog-title">
            <h2 id={`${id}-title`}>{title}</h2>
            {note && <p id={`${id}-note`}>{note}</p>}
          </div>
          {actions}
          <button type="button" className="kit-close" title="Close (Esc)" aria-label="Close" onClick={onClose}><span aria-hidden="true" /></button>
        </header>
        <div className="kit-dialog-body">{children}</div>
        {footer && <footer className="kit-dialog-foot">{footer}</footer>}
      </div>
    </div>,
    overWindow(),
  );
}
