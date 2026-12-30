import { useEffect, useRef } from "react";

/**
 * Keeps the keyboard inside a window whose controls come and go. A button that is pressed and then
 * removed or switched off takes the focus with it, and Escape and Tab would reach nothing. The
 * window itself takes the focus over then. Put one anywhere inside a Dialog.
 */
export function KeepFocus() {
  const at = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    const panel = at.current?.closest<HTMLElement>('[role="dialog"]');
    if (!panel) return;
    const look = () => {
      const now = document.activeElement;
      if (!now || now === document.body || (panel.contains(now) && now.matches(":disabled"))) panel.focus({ preventScroll: true });
    };
    const watch = new MutationObserver(look);
    watch.observe(panel, { subtree: true, childList: true, attributeFilter: ["disabled"] });
    return () => watch.disconnect();
  }, []);
  return <span ref={at} hidden />;
}
