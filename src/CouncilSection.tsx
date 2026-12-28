import { useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";

/** A preview never shifts a Start or Stop button underneath the pointer. */
export function CouncilSection({ kind, label, count, children, action }: {
  kind: "linked-council" | "red-team" | "blue-team" | "harness-list";
  label: string;
  count: ReactNode;
  children: ReactNode;
  action?: ReactNode;
}) {
  const [mode, setMode] = useState<"closed" | "preview" | "pinned">("closed");
  const trigger = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const id = useId();
  const open = mode !== "closed";
  const pinned = mode === "pinned";

  useLayoutEffect(() => {
    const sheet = panel.current;
    const button = trigger.current;
    if (!open || !sheet || !button) return;
    if (pinned) {
      button.closest(".council-section")?.scrollIntoView({ block: "nearest" });
      return;
    }
    // Short windows scroll the Council itself. Keep the preview out of that
    // clipping area, without detaching its buttons from the tab order.
    const scroller = button.closest(".agents");
    const place = () => {
      const rect = button.getBoundingClientRect();
      const bounds = scroller?.getBoundingClientRect();
      if (!rect.width || (bounds && (rect.bottom <= bounds.top || rect.top >= bounds.bottom))) {
        setMode("closed");
        return;
      }
      const below = rect.top < window.innerHeight - rect.bottom;
      sheet.dataset.below = String(below);
      if (typeof sheet.showPopover !== "function") return;
      sheet.style.left = rect.left + "px";
      sheet.style.width = rect.width + "px";
      sheet.style.top = below ? rect.bottom + "px" : "auto";
      sheet.style.bottom = below ? "auto" : window.innerHeight - rect.top + "px";
    };
    place();
    sheet.showPopover?.();
    const resize = new ResizeObserver(place);
    if (scroller) resize.observe(scroller);
    resize.observe(button);
    scroller?.addEventListener("scroll", place);
    window.addEventListener("resize", place);
    return () => {
      resize.disconnect();
      scroller?.removeEventListener("scroll", place);
      window.removeEventListener("resize", place);
      if (sheet.hidePopover && sheet.hasAttribute("popover")) sheet.hidePopover?.();
      sheet.removeAttribute("style");
    };
  }, [open, pinned]);

  useEffect(() => {
    if (!open) return;
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented || document.querySelector('[aria-modal="true"]')) return;
      if (document.querySelector(".council-control-popover")) return;
      if (pinned && !trigger.current?.closest(".council-section")?.contains(document.activeElement)) return;
      if (panel.current?.contains(document.activeElement)) trigger.current?.focus();
      setMode("closed");
    };
    document.addEventListener("keydown", escape);
    return () => document.removeEventListener("keydown", escape);
  }, [open, pinned]);

  return (
    <section className={"council-section " + kind} aria-label={label}
      onPointerEnter={(event) => {
        if (event.pointerType === "mouse" && !open) setMode("preview");
      }}
      onPointerLeave={() => {
        if (!pinned && !panel.current?.querySelector(":focus-visible")) setMode("closed");
      }}
      onBlur={(event) => {
        if (!pinned && !event.currentTarget.matches(":hover") && !event.currentTarget.contains(event.relatedTarget)) {
          setMode("closed");
        }
      }}>
      <div className="council-section-heading">
        <button type="button" ref={trigger} className={"council-divider council-section-toggle " + kind + "-toggle"}
          aria-expanded={open} aria-controls={id} aria-pressed={pinned}
          title={pinned ? "Collapse " + label : "Hover to preview, click to keep open"}
          onClick={() => setMode(pinned ? "closed" : "pinned")}>
          <span className="council-divider-label">{label}</span>
          <span className="council-divider-status">{count}</span>
          {pinned && <svg className="council-section-pin" aria-hidden="true" width="13" height="13" viewBox="0 0 24 24"
            fill="none" stroke="currentColor" strokeWidth="2" strokeLinejoin="round" strokeLinecap="round">
            <path d="M8 3h8l-1 7 4 4v1H5v-1l4-4zM12 15v6" />
          </svg>}
          <span aria-hidden="true" className="council-section-arrow">{open ? "▴" : "▾"}</span>
        </button>
        {action && <span className="council-divider-actions">{action}</span>}
      </div>
      <div id={id} ref={panel} className={"council-section-panel " + kind + "-panel"} popover={pinned ? undefined : "manual"} hidden={!open}>
        {children}
      </div>
    </section>
  );
}
