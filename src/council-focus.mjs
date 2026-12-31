/** How long to wait after keyboard or touch interaction outside a mouse hover. */
export const COUNCIL_FOCUS_IDLE_MS = 4000;
/** Once the pointer leaves the list, it returns to its resting card after this long. */
export const COUNCIL_FOCUS_LEAVE_MS = 600;

/**
 * The council card the list rests on: the top-most AI that is working, otherwise the top-most
 * AI that can still answer. `resting` marks an AI that is out of usage, switched off or not set up.
 */
export function councilFocus(members) {
  const focus = members.find((member) => member.working) ?? members.find((member) => !member.resting);
  return focus?.id ?? null;
}

/** The scroll position that puts `card` at the top of `list`, within what the list can scroll. */
export function councilRestTop(list, card, inset = 0) {
  const top = list.scrollTop + card.getBoundingClientRect().top - list.getBoundingClientRect().top - inset;
  return Math.round(Math.max(0, Math.min(top, list.scrollHeight - list.clientHeight)));
}

/**
 * Keeps the council list resting on one card. A change of card, or a change in the height of
 * the list or its cards, moves the list there; anything the person does in the list postpones
 * the move, so it never scrolls under their pointer.
 */
export function followCouncilFocus(list) {
  const view = list.ownerDocument.defaultView;
  if (!view) return { rest() {}, stop() {} };

  // The header, scrollbar and specialist controls all belong to the same Council box.
  const box = list.closest(".agents") ?? list;
  let hovering = box.matches(":hover") && view.matchMedia("(any-hover: hover)").matches;
  let target = null;
  let smooth = false;
  let glidingTo = null;
  let timer = 0;
  let frame = 0;
  let touched = -Infinity;
  const now = () => view.performance.now();
  const card = () => [...list.querySelectorAll("[data-council-member]")]
    .find((element) => element.dataset.councilMember === target);
  const later = (delay) => {
    view.clearTimeout(timer);
    timer = view.setTimeout(() => { timer = 0; settle(); }, delay);
  };
  const settle = () => {
    if (hovering) return;
    const element = target === null ? undefined : card();
    if (!element) return;
    const wait = touched + COUNCIL_FOCUS_IDLE_MS - now();
    if (wait > 0) return later(wait);
    // Someone moving through the cards with the keyboard keeps their place.
    if (list.querySelector(":focus-visible")) return later(COUNCIL_FOCUS_IDLE_MS);
    const style = view.getComputedStyle(list);
    // A short council that does not scroll keeps every card where the person can reach it.
    const top = /auto|scroll/.test(style.overflowY)
      ? councilRestTop(list, element, Number.parseFloat(style.paddingTop) || 0)
      : 0;
    if (Math.abs(top - list.scrollTop) >= 1) {
      glidingTo = smooth ? top : null;
      list.scrollTo({ top, behavior: smooth ? "smooth" : "auto" });
    }
  };
  const schedule = () => {
    if (!hovering && !timer && !frame) frame = view.requestAnimationFrame(() => { frame = 0; settle(); });
  };
  const used = () => {
    touched = now();
    if (!hovering && target !== null) later(COUNCIL_FOCUS_IDLE_MS);
  };
  const cancelMove = () => {
    view.clearTimeout(timer);
    if (frame) view.cancelAnimationFrame(frame);
    timer = frame = 0;
    // Cancelling a frame does not stop a smooth scroll the browser has already started.
    if (glidingTo !== null && Math.abs(glidingTo - list.scrollTop) >= 1) {
      list.scrollTo({ top: list.scrollTop, behavior: "instant" });
    }
    glidingTo = null;
  };
  const entered = (event) => {
    if (event.pointerType === "touch") return;
    hovering = true;
    cancelMove();
  };
  const left = (event) => {
    if (event.pointerType === "touch") return;
    hovering = false;
    touched = now() - COUNCIL_FOCUS_IDLE_MS + COUNCIL_FOCUS_LEAVE_MS;
    if (target !== null) later(COUNCIL_FOCUS_LEAVE_MS);
  };
  const finished = () => { glidingTo = null; };

  const events = ["pointermove", "pointerdown", "wheel", "touchstart", "touchmove", "keydown"];
  for (const name of events) list.addEventListener(name, used, { passive: true });
  box.addEventListener("pointerenter", entered);
  box.addEventListener("pointerleave", left);
  list.addEventListener("scrollend", finished);
  // A card that starts or stops showing live progress changes height and moves the cards below.
  const resize = new view.ResizeObserver(schedule);

  return {
    /** Rest on the card for `id` (none when null); `glide` animates the move. */
    rest(id, glide) {
      target = id;
      smooth = glide;
      resize.disconnect();
      resize.observe(list);
      for (const element of list.querySelectorAll("[data-council-member]")) resize.observe(element);
      schedule();
    },
    stop() {
      for (const name of events) list.removeEventListener(name, used);
      box.removeEventListener("pointerenter", entered);
      box.removeEventListener("pointerleave", left);
      list.removeEventListener("scrollend", finished);
      resize.disconnect();
      cancelMove();
    },
  };
}
