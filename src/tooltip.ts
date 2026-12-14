// Quick hover explanations for every control. Any element with a `title` (or
// `data-tip`) gets a styled bubble after a short pause, instead of the slow
// native tooltip. The title is moved into `data-tip` while hovering so the
// native tooltip is suppressed while the bubble is active, including inherited titles.
// Rows can opt into keyboard focus with data-tip-focus on their focusable control.

const DELAY_MS = 350;

export function installHoverTips(): () => void {
  const bubble = document.createElement("div");
  bubble.className = "hover-tip";
  bubble.setAttribute("role", "tooltip");
  document.body.appendChild(bubble);

  let target: HTMLElement | null = null;
  let timer: number | undefined;
  let focused: HTMLElement | null = null;
  const parkedTitles = new Map<HTMLElement, string>();

  const tipOf = (el: HTMLElement) => el.getAttribute("data-tip") ?? "";

  function hide() {
    window.clearTimeout(timer);
    bubble.classList.remove("show");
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
    return node instanceof Element
      ? node.closest<HTMLElement>("[title]:not([title='']),[data-tip],[data-tip-parked]")
      : null;
  }

  function show(el: HTMLElement, focusTarget: HTMLElement | null = null) {
    if (target !== el) {
      hide();
      const title = el.getAttribute("title");
      if (title && !el.hasAttribute("data-tip")) {
        el.setAttribute("data-tip", title);
        el.setAttribute("data-tip-from-title", "");
      }
      if (!tipOf(el).trim()) return;
      parkTitles(el);
      target = el;
    }

    focused = focusTarget;
    window.clearTimeout(timer);
    const reveal = () => {
      if (target !== el || !el.isConnected) return;
      bubble.textContent = tipOf(el);
      bubble.classList.add("show");
      place(focusTarget ?? el);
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
