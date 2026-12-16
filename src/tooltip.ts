// Quick hover explanations for every control. Any element with a `title` (or
// `data-tip`) gets a styled bubble after a short pause, instead of the slow
// native tooltip. The title is moved into `data-tip` while hovering so the
// native tooltip is suppressed while the bubble is active, including inherited titles.
// Rows can opt into keyboard focus with data-tip-focus on their focusable control.

import { CARD_WRITING_STEP_MS, HINT_WRITING_DELAY_MS, cardWritingFrames } from "./card-writing.mjs";

const DELAY_MS = 350;
const TIP_ID = "consilium-hover-tip";

function layer(tag: "div" | "span", className: string) {
  const element = document.createElement(tag);
  element.className = className;
  return element;
}

export function installHoverTips(): () => void {
  const bubble = layer("div", "hover-tip");
  const decoration = layer("span", "reveal-decoration");
  const aperture = layer("span", "reveal-aperture");
  const content = layer("div", "reveal-content");
  const writing = layer("span", "card-writing");
  const reserve = layer("span", "card-writing-reserve");
  const overlay = layer("span", "card-writing-overlay");

  bubble.id = TIP_ID;
  bubble.hidden = true;
  bubble.setAttribute("role", "tooltip");
  bubble.setAttribute("data-reveal", "hint");
  decoration.setAttribute("aria-hidden", "true");
  overlay.setAttribute("aria-hidden", "true");
  aperture.append(layer("span", "reveal-surface"));
  decoration.append(aperture, layer("span", "reveal-anchor"));
  writing.append(reserve, overlay);
  bubble.append(decoration, content);
  document.body.appendChild(bubble);

  let target: HTMLElement | null = null;
  let timer: number | undefined;
  let focused: HTMLElement | null = null;
  let described: HTMLElement | null = null;
  let writingDelay: number | undefined;
  let writingInterval: number | undefined;
  const parkedTitles = new Map<HTMLElement, string>();

  const tipOf = (el: HTMLElement) => el.getAttribute("data-tip") ?? "";

  function removeDescription() {
    if (!described) return;
    const ids = (described.getAttribute("aria-describedby") ?? "").split(/\s+/).filter(id => id && id !== TIP_ID);
    if (ids.length) described.setAttribute("aria-describedby", ids.join(" "));
    else described.removeAttribute("aria-describedby");
    described = null;
  }

  function stopWriting() {
    window.clearTimeout(writingDelay);
    window.clearInterval(writingInterval);
  }

  function hide() {
    window.clearTimeout(timer);
    stopWriting();
    removeDescription();
    bubble.hidden = true;
    bubble.removeAttribute("data-reveal-active");
    if (target?.hasAttribute("data-tip-from-title")) {
      target.removeAttribute("data-tip");
      target.removeAttribute("data-tip-from-title");
    }
    for (const [element, title] of parkedTitles) {
      if (element.getAttribute("title") === "") element.setAttribute("title", title);
      element.removeAttribute("data-tip-parked");
    }
    parkedTitles.clear();
    target = null;
    focused = null;
  }

  function parkTitles(el: HTMLElement) {
    for (let element: HTMLElement | null = el; element; element = element.parentElement) {
      const title = element.getAttribute("title");
      if (!title) continue;
      parkedTitles.set(element, title);
      element.setAttribute("title", "");
      element.setAttribute("data-tip-parked", "");
    }
  }

  function place(el: HTMLElement) {
    const r = el.getBoundingClientRect();
    const b = bubble.getBoundingClientRect();
    const gap = 8;
    let top = r.bottom + gap;
    if (top + b.height > window.innerHeight - 4) top = r.top - b.height - gap;
    let left = r.left + r.width / 2 - b.width / 2;
    left = Math.max(6, Math.min(left, window.innerWidth - b.width - 6));
    bubble.style.top = `${Math.max(4, top)}px`;
    bubble.style.left = `${left}px`;
  }

  function nearestTip(node: EventTarget | null) {
    if (!(node instanceof Element) || node.closest("button[data-chat-hint]:not(:disabled)")) return null;
    return node.closest<HTMLElement>("[title]:not([title='']),[data-tip],[data-tip-parked]");
  }

  function writeTip(text: string, animate: boolean) {
    stopWriting();
    bubble.removeAttribute("data-reveal-active");
    if (!animate) {
      content.textContent = text;
      return;
    }

    reserve.textContent = text;
    overlay.textContent = "";
    content.replaceChildren(writing);
    bubble.setAttribute("data-reveal-active", "true");
    const frames = cardWritingFrames(text);
    let index = 0;
    writingDelay = window.setTimeout(() => {
      writingInterval = window.setInterval(() => {
        overlay.textContent = frames[index++];
        if (index === frames.length) stopWriting();
      }, CARD_WRITING_STEP_MS);
    }, HINT_WRITING_DELAY_MS);
  }

  function show(el: HTMLElement, focusTarget: HTMLElement | null = null) {
    if (target !== el) {
      hide();
      const title = el.getAttribute("title");
      if (!(el.getAttribute("data-tip") ?? title)?.trim()) return;
      if (title && !el.hasAttribute("data-tip")) {
        el.setAttribute("data-tip", title);
        el.setAttribute("data-tip-from-title", "");
      }
      parkTitles(el);
      target = el;
    }

    focused = focusTarget;
    window.clearTimeout(timer);
    const reveal = () => {
      if (target !== el || !el.isConnected) return;
      const anchor = focusTarget ?? el;
      const animate = !focusTarget && document.documentElement.dataset.effects !== "off"
        && !window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
      writeTip(tipOf(el), animate);
      if (described !== anchor) {
        removeDescription();
        const ids = (anchor.getAttribute("aria-describedby") ?? "").split(/\s+/).filter(Boolean);
        anchor.setAttribute("aria-describedby", [...new Set([...ids, TIP_ID])].join(" "));
        described = anchor;
      }
      bubble.hidden = false;
      place(anchor);
    };
    if (focusTarget) reveal();
    else timer = window.setTimeout(reveal, DELAY_MS);
  }

  function over(e: MouseEvent) {
    const el = nearestTip(e.target);
    if (focused || el === target || el === nearestTip(e.relatedTarget)) return;
    if (el) show(el);
    else hide();
  }

  function focusIn(e: FocusEvent) {
    const el = e.target;
    if (!(el instanceof HTMLElement) || !el.hasAttribute("data-tip-focus")) return;
    const tip = nearestTip(el);
    if (tip) show(tip, el);
  }

  function focusOut(e: FocusEvent) {
    if (focused && e.target === focused) hide();
  }

  function keyDown(e: KeyboardEvent) {
    if (!focused || e.key === "Escape") hide();
  }

  function reposition(e: Event) {
    if (!focused?.isConnected) {
      hide();
      return;
    }
    const anchor = focused.getBoundingClientRect();
    const scroller = e.target instanceof Element && e.target.contains(focused)
      ? e.target.getBoundingClientRect()
      : null;
    if (anchor.bottom <= Math.max(0, scroller?.top ?? 0)
      || anchor.top >= Math.min(window.innerHeight, scroller?.bottom ?? window.innerHeight)) {
      hide();
      return;
    }
    place(focused);
  }

  document.addEventListener("mouseover", over);
  document.addEventListener("focusin", focusIn);
  document.addEventListener("focusout", focusOut);
  document.addEventListener("mousedown", hide, true);
  document.addEventListener("keydown", keyDown, true);
  window.addEventListener("scroll", reposition, true);
  window.addEventListener("resize", reposition);
  window.addEventListener("blur", hide);
  return () => {
    hide();
    document.removeEventListener("mouseover", over);
    document.removeEventListener("focusin", focusIn);
    document.removeEventListener("focusout", focusOut);
    document.removeEventListener("mousedown", hide, true);
    document.removeEventListener("keydown", keyDown, true);
    window.removeEventListener("scroll", reposition, true);
    window.removeEventListener("resize", reposition);
    window.removeEventListener("blur", hide);
    bubble.remove();
  };
}
