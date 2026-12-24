// Consilium's plug into Aurelia's scene bus.
//
// Aurelia hosts a WebSocket on this computer only and writes where it is, with a token made
// new each time it starts, into a file only the signed-in user can read. This asks the app for
// that file, connects, greets, and from then on passes messages both ways. When Aurelia is not
// running it waits quietly and looks again.
//
// Everything it needs from outside is handed in, so it runs the same in the app and in a test:
//
//   readBus()         -> Promise<{ url, token } | null>   the bus file, or null when there is none
//   openSocket(url)   -> a WebSocket (onopen, onmessage, onclose, send, close)
//   onChange(status)  -> the link came up, went down, or the HUD came or went
//   onMessage(frame)  -> something Aurelia sent: SYNC_FOCUS, USER_ACTION, WINDOW_CLOSED,
//                        SCENE_RESOLVE, or ERROR when it refused a message

import { SCENE_PROTOCOL } from "./scene.mjs";

/** The only address the app's content policy lets it reach: Aurelia's default port. */
export const SCENE_BUS_URL = "ws://127.0.0.1:8765";
const LOOK_AGAIN_MS = 8_000;
const RETRY_MS = 3_000;
const REFUSED_RETRY_MS = 20_000;
const GREETING_MS = 5_000;

/**
 * States: "absent" (no bus file, Aurelia is not running), "connecting", "ready" (greeted; see
 * `hud` for whether a HUD is there to draw), "refused" (Aurelia turned the greeting down; see
 * `reason`).
 */
export function createSceneLink({ readBus, openSocket, onChange = () => {}, onMessage = () => {}, clientId = "consilium", timers = globalThis }) {
  let status = { state: "absent", hud: false, reason: "" };
  let socket = null;
  let timer = null;
  let running = false;
  let generation = 0;

  const set = (next) => {
    const merged = { ...status, ...next };
    if (merged.state === status.state && merged.hud === status.hud && merged.reason === status.reason) return;
    status = merged;
    onChange(status);
  };
  const later = (ms) => {
    timers.clearTimeout(timer);
    if (running) timer = timers.setTimeout(look, ms);
  };

  async function look() {
    if (!running || socket) return;
    const mine = ++generation;
    let bus = null;
    try { bus = await readBus(); } catch { bus = null; }
    if (!running || mine !== generation) return;
    if (!bus || bus.url !== SCENE_BUS_URL || typeof bus.token !== "string" || !bus.token) {
      // Aurelia on another port cannot be reached from here; say so instead of looking absent.
      set(bus && bus.url !== SCENE_BUS_URL
        ? { state: "refused", hud: false, reason: `Aurelia is listening on ${bus.url}. Consilium can reach it only on ${SCENE_BUS_URL}.` }
        : { state: "absent", hud: false, reason: "" });
      later(LOOK_AGAIN_MS);
      return;
    }
    set({ state: "connecting", hud: false, reason: "" });
    let greeted = false;
    let wait = RETRY_MS;
    let opened;
    try { opened = openSocket(bus.url); } catch { later(RETRY_MS); set({ state: "absent" }); return; }
    socket = opened;
    const greeting = timers.setTimeout(() => { if (!greeted) opened.close(); }, GREETING_MS);
    opened.onopen = () => opened.send(JSON.stringify({ type: "HELLO", protocol: SCENE_PROTOCOL, role: "provider", client_id: clientId, token: bus.token }));
    opened.onmessage = (event) => {
      let frame;
      try { frame = JSON.parse(typeof event.data === "string" ? event.data : ""); } catch { return; }
      if (!frame || typeof frame !== "object" || typeof frame.type !== "string") return;
      if (!greeted) {
        if (frame.type === "WELCOME") {
          greeted = true;
          set({ state: "ready", hud: frame.hud_online === true, reason: "" });
        } else if (frame.type === "ERROR") {
          // A stale file from an Aurelia that has since restarted gives a bad token: look again
          // soon. Anything else will not get better by asking quickly.
          wait = frame.code === "bad_token" ? RETRY_MS : REFUSED_RETRY_MS;
          set({ state: "refused", hud: false, reason: typeof frame.message === "string" ? frame.message : "Aurelia refused the connection." });
        }
        return;
      }
      if (frame.type === "PRESENCE") set({ hud: frame.hud_online === true });
      else onMessage(frame);
    };
    opened.onclose = () => {
      timers.clearTimeout(greeting);
      if (socket !== opened) return;
      socket = null;
      if (status.state !== "refused") set({ state: "absent", hud: false, reason: "" });
      later(wait);
    };
    opened.onerror = () => {};
  }

  return {
    /** Starts looking for Aurelia. Safe to call twice. */
    start() {
      if (running) return;
      running = true;
      look();
    },
    stop() {
      running = false;
      generation += 1;
      timers.clearTimeout(timer);
      const open = socket;
      socket = null;
      open?.close();
      set({ state: "absent", hud: false, reason: "" });
    },
    /** Looks now instead of at the next interval, for a button. */
    retry() {
      if (running && !socket) look();
    },
    status: () => status,
    /** Sends one message. False when there is no greeted link to send it on. */
    send(message) {
      if (status.state !== "ready" || !socket) return false;
      try { socket.send(JSON.stringify(message)); } catch { return false; }
      return true;
    },
  };
}
