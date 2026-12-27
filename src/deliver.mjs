// What the window hands to the engine: a message, a request, a new conversation. One place owns
// the three things each of them needs: a second click joins the first instead of doing it again,
// a failure puts back what was taken without touching what was typed since, and it is shown.

const reason = (error) => (error instanceof Error ? error.message : String(error));

/** `showError(message)` puts a failure in front of the person. */
export function createDeliver(showError) {
  const underWay = new Map();
  let sending = 0;

  /** Runs `work`, or joins it when the same `key` is still running. A failure goes to the caller. */
  function once(key, work) {
    const running = underWay.get(key);
    if (running) return running;
    const run = (async () => work())().finally(() => underWay.delete(key));
    underWay.set(key, run);
    return run;
  }

  /**
   * Runs `work` and never rejects: `{ ok: true, value }`, or `{ ok: false, error }` once `back`
   * has put things back and `failed(reason)` has been shown. With a `key`, once at a time.
   */
  function deliver(work, { key, back, failed = (why) => why } = {}) {
    const run = async () => {
      sending += 1;
      try {
        return { ok: true, value: await work() };
      } catch (error) {
        back?.();
        showError(failed(reason(error)));
        return { ok: false, error };
      } finally {
        sending -= 1;
      }
    };
    return key ? once(key, run) : run();
  }
  deliver.once = once;
  /** Whether anything is still on its way. */
  deliver.sending = () => sending > 0;
  return deliver;
}

/** The message box after a send failed: what was not sent, above what was typed since. */
export function putBack(now, unsent) {
  if (!unsent.trim() || now.trim() === unsent.trim()) return now;
  return now.trim() ? `${unsent.trimEnd()}\n\n${now}` : unsent;
}

/** The message box after a card or a window offers text for it: below what is there, once. */
export function addBelow(now, text) {
  const typed = now.trimEnd();
  if (!typed.trim()) return text;
  return typed.endsWith(text.trimEnd()) && (typed === text.trimEnd() || typed.endsWith(`\n\n${text.trimEnd()}`)) ? now : `${typed}\n\n${text}`;
}
