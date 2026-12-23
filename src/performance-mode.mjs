// The backend samples how busy the computer is every few seconds and names a mode for that one
// sample: "eco" at 90% or more of CPU or memory. A build pushes a healthy computer past 90% for
// seconds at a time, so following each sample made the whole app drop its animations, pick them
// up again and drop them again while the council worked.
//
// This module turns the samples into two steady answers:
//
//  - Motion. Whether the app animates at all is a fact about the computer, not about this
//    moment: only hardware the backend calls "conservative" goes still, and it stays still.
//  - Polish. The costly extras (blur, scanlines, glows, the audio visualisers) are dropped only
//    after the load has stayed high for a while, and come back only after it has stayed lower.

/** Eco begins after the backend has reported it for this long without a break. */
export const ECO_AFTER_MS = 20_000;
/** Eco ends once the load has stayed under ECO_LEAVE_PERCENT for this long. */
export const ECO_CLEAR_MS = 15_000;
/** Lower than the 90% that starts eco, so a load hovering at the line cannot flip the mode. */
export const ECO_LEAVE_PERCENT = 80;

/** @typedef {"eco" | "balanced" | "full"} Mode */
/** @typedef {{ mode: Mode, still: boolean, since: number | null }} PerformanceState */

/** Before the first sample: animate, with the middle mode. */
export const INITIAL_PERFORMANCE = Object.freeze({ mode: "balanced", still: false, since: null });

/**
 * The state after one more sample. `since` is when the run of samples that argue for changing
 * the mode began, or null while the samples agree with the current mode.
 *
 * @param {PerformanceState} state
 * @param {{ percent: number, adaptive_mode: Mode, hardware_profile: string } | null | undefined} sample
 * @param {number} now
 * @returns {PerformanceState}
 */
export function nextPerformance(state, sample, now) {
  if (!sample) return state;
  if (sample.hardware_profile === "conservative") {
    return state.mode === "eco" && state.still ? state : { mode: "eco", still: true, since: null };
  }
  const calm = sample.adaptive_mode === "eco" ? "balanced" : sample.adaptive_mode;
  if (state.still) return { mode: calm, still: false, since: null };

  if (state.mode === "eco") {
    if (sample.adaptive_mode === "eco" || sample.percent >= ECO_LEAVE_PERCENT) return keep(state, null);
    const since = state.since ?? now;
    return now - since >= ECO_CLEAR_MS ? { mode: calm, still: false, since: null } : keep(state, since);
  }
  if (sample.adaptive_mode === "eco") {
    const since = state.since ?? now;
    return now - since >= ECO_AFTER_MS ? { mode: "eco", still: false, since: null } : keep(state, since);
  }
  return state.mode === calm && state.since === null ? state : { mode: calm, still: false, since: null };
}

function keep(state, since) {
  return state.since === since ? state : { ...state, since };
}
