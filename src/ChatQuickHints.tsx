import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { CardReveal } from "./CardReveal";
import { CardWriting } from "./typed";
import { HINT_WRITING_DELAY_MS } from "./card-writing.mjs";

const HOVER_DELAY_MS = 220;
const VIEWPORT_MARGIN = 8;
const HINT_GAP = 8;

type Hint = { target: HTMLButtonElement; text: string; animate: boolean };

function hintButton(target: EventTarget | null) {
  return target instanceof Element
    ? target.closest<HTMLButtonElement>("button[data-chat-hint]:not(:disabled)")
    : null;
}

/** Chat controls have one themed tooltip without replacing their own buttons or handlers. */
export function ChatQuickHints() {
  const hintId = useId();
  const bubbleRef = useRef<HTMLDivElement>(null);
  const [hint, setHint] = useState<Hint | null>(null);

  useEffect(() => {
    let hovered: HTMLButtonElement | null = null;
    let focused: HTMLButtonElement | null = null;
    let timer: number | undefined;

    function dismiss() {
      window.clearTimeout(timer);
      hovered = null;
      focused = null;
      setHint(null);
    }

    function show() {
      window.clearTimeout(timer);
      const target = focused ?? hovered;
      if (!target) {
        setHint(null);
        return;
      }
      const animate = !focused;
      const reveal = () => {
        const text = target.dataset.chatHint?.trim();
        if (!text || !target.isConnected || target.disabled) {
          setHint(null);
          return;
        }
        setHint((previous) => previous?.target === target && previous.text === text && previous.animate === animate
          ? previous
          : { target, text, animate });
      };
      if (focused) {
        reveal();
      } else {
        setHint((previous) => previous?.target === target ? previous : null);
        timer = window.setTimeout(reveal, HOVER_DELAY_MS);
      }
    }

    function pointerOver(event: PointerEvent) {
      if (event.pointerType === "touch") return;
      const target = hintButton(event.target);
      if (target === hovered || target === hintButton(event.relatedTarget)) return;
      hovered = target;
      show();
    }

    function pointerOut(event: PointerEvent) {
      if (event.pointerType === "touch" || !hovered || hintButton(event.target) !== hovered || hintButton(event.relatedTarget) === hovered) return;
      hovered = null;
      show();
    }

    function focusIn(event: FocusEvent) {
      const target = hintButton(event.target);
      if (!target || !target.matches(":focus-visible")) return;
      focused = target;
      show();
    }

    function focusOut(event: FocusEvent) {
      if (event.target !== focused) return;
      focused = null;
      show();
    }

    function keyDown(event: KeyboardEvent) {
      if (event.key === "Escape") dismiss();
    }

    document.addEventListener("pointerover", pointerOver);
    document.addEventListener("pointerout", pointerOut);
    document.addEventListener("focusin", focusIn);
    document.addEventListener("focusout", focusOut);
    document.addEventListener("pointerdown", dismiss, true);
    document.addEventListener("keydown", keyDown, true);
    window.addEventListener("scroll", dismiss, true);
    window.addEventListener("resize", dismiss);
    window.addEventListener("blur", dismiss);
    return () => {
      window.clearTimeout(timer);
      document.removeEventListener("pointerover", pointerOver);
      document.removeEventListener("pointerout", pointerOut);
      document.removeEventListener("focusin", focusIn);
      document.removeEventListener("focusout", focusOut);
      document.removeEventListener("pointerdown", dismiss, true);
      document.removeEventListener("keydown", keyDown, true);
      window.removeEventListener("scroll", dismiss, true);
      window.removeEventListener("resize", dismiss);
      window.removeEventListener("blur", dismiss);
    };
  }, []);

  useLayoutEffect(() => {
    const bubble = bubbleRef.current;
    if (!hint || !bubble) return;
    const { target } = hint;
    const descriptionIds = () => (target.getAttribute("aria-describedby") ?? "").split(/\s+/).filter(Boolean);
    target.setAttribute("aria-describedby", [...new Set([...descriptionIds(), hintId])].join(" "));

    function position() {
      if (!bubble) return;
      const anchor = target.getBoundingClientRect();
      if (!target.isConnected || target.disabled || anchor.width === 0 || anchor.height === 0) {
        setHint((current) => current?.target === target ? null : current);
        return;
      }
      const { width, height } = bubble.getBoundingClientRect();
      const below = anchor.bottom + HINT_GAP;
      const top = below + height <= window.innerHeight - VIEWPORT_MARGIN ? below : anchor.top - height - HINT_GAP;
      const left = anchor.left + (anchor.width - width) / 2;
      bubble.style.left = `${Math.max(VIEWPORT_MARGIN, Math.min(left, window.innerWidth - width - VIEWPORT_MARGIN))}px`;
      bubble.style.top = `${Math.max(VIEWPORT_MARGIN, Math.min(top, window.innerHeight - height - VIEWPORT_MARGIN))}px`;
      bubble.style.visibility = "visible";
    }

    position();
    const observer = new ResizeObserver(position);
    observer.observe(target);
    observer.observe(bubble);
    const changes = new MutationObserver(() => {
      const text = target.dataset.chatHint?.trim();
      if (!text || target.disabled) setHint((current) => current?.target === target ? null : current);
      else if (text !== hint.text) setHint((current) => current?.target === target ? { ...current, text } : current);
    });
    changes.observe(target, { attributes: true, attributeFilter: ["data-chat-hint", "disabled"] });
    return () => {
      observer.disconnect();
      changes.disconnect();
      const remaining = descriptionIds().filter((id) => id !== hintId);
      if (remaining.length) target.setAttribute("aria-describedby", remaining.join(" "));
      else target.removeAttribute("aria-describedby");
    };
  }, [hint, hintId]);

  const animate = hint?.animate && document.documentElement.dataset.effects !== "off";

  return hint ? createPortal(
    <div key={hint.text} ref={bubbleRef} id={hintId} role="tooltip" className="chat-quick-hint"
      data-reveal="hint" data-reveal-active={animate ? "true" : undefined} style={{ visibility: "hidden" }}>
      <CardReveal>
        <CardWriting text={hint.text} enabled={Boolean(animate)} delay={HINT_WRITING_DELAY_MS} />
      </CardReveal>
    </div>,
    document.body,
  ) : null;
}
