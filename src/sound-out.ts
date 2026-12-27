// The page's one sound output. Every model card plays through it, so a conversation with many
// cards opens one output, not one each. A page may only start sound after a click: the card's
// Sound and Music buttons are that click, and so is the demo's Start button.
let out: AudioContext | null = null;

export function soundOut(): AudioContext {
  if (!out || out.state === "closed") out = new AudioContext();
  if (out.state === "suspended") void out.resume();
  return out;
}
