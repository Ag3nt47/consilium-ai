/** How long the council list is left alone after the pointer, wheel, touch or keyboard used it. */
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

  let target = null;
  let smooth = false;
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
    if (Math.abs(top - list.scrollTop) >= 1) list.scrollTo({ top, behavior: smooth ? "smooth" : "auto" });
  };
  const schedule = () => {
    if (!frame) frame = view.requestAnimationFrame(() => { frame = 0; settle(); });
  };
  const used = () => {
    touched = now();
    if (target !== null) later(COUNCIL_FOCUS_IDLE_MS);
  };
  const left = () => {
    touched = Math.min(touched, now() - COUNCIL_FOCUS_IDLE_MS + COUNCIL_FOCUS_LEAVE_MS);
    if (target !== null) later(COUNCIL_FOCUS_LEAVE_MS);
  };

  const events = ["pointermove", "pointerdown", "wheel", "touchstart", "touchmove", "keydown"];
  for (const name of events) list.addEventListener(name, used, { passive: true });
  list.addEventListener("pointerleave", left);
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
      list.removeEventListener("pointerleave", left);
      resize.disconnect();
      view.clearTimeout(timer);
      if (frame) view.cancelAnimationFrame(frame);
    },
  };
}
