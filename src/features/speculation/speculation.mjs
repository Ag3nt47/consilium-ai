// What a measurement of guessing ahead means, in plain words.

export const WAYS = { off: "Off", text: "Guess from the text so far", model: "Guess with a small second model" };

const about = (now, before) => {
  const share = Math.round((now / before - 1) * 100);
  return Math.abs(share) < 5 ? "about as fast" : share > 0 ? `${share}% faster` : `${-share}% slower`;
};

/** A way against no guessing, once both were measured. Null until then.
 *  @returns {{ tone: string, text: string } | null} */
export function compared(speeds, way) {
  const off = speeds.off, now = speeds[way];
  if (way === "off" || !off || !now) return null;
  const fresh = about(now.fresh, off.fresh), repeated = about(now.repeated, off.repeated);
  const better = [fresh, repeated].filter((one) => one.endsWith("faster")).length, worse = [fresh, repeated].filter((one) => one.endsWith("slower")).length;
  return { tone: better && !worse ? "good" : worse && !better ? "bad" : "info", text: `${fresh[0].toUpperCase()}${fresh.slice(1)} on new text, ${repeated} where it repeats text.` };
}

/** How often the guesses were right. */
export function hits({ guessed, right }) {
  return guessed ? `${right} of ${guessed} guessed tokens were right` : "nothing was guessed";
}

/** Whether the server runs with what is chosen, or with an earlier choice. */
export function pending({ on, running, choice }) {
  if (!on) return "It counts from the next start.";
  if (!running) return "The server was already running, so how it was started is not known. Turn the model off and on for this to count.";
  const same = running.way === choice.way && (choice.way !== "model" || (running.draft === choice.draft && running.ahead === choice.ahead));
  return same ? "" : "The server still runs with the earlier choice. Turn the model off and on for this one to count.";
}
