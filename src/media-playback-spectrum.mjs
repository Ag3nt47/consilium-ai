import { PLAYBACK_BAND_COUNT, SILENT_PLAYBACK_BANDS } from "./playback-spectrum.mjs";

const flat = (state) => ({ state, bands: SILENT_PLAYBACK_BANDS, peak: 0 });

/** Measures only the Audio element owned by a reply, never a microphone or the desktop. */
export function createMediaPlaybackHub({
  createContext = () => new AudioContext(),
  later = (fn, ms) => setTimeout(fn, ms),
  cancelLater = (id) => clearTimeout(id),
  repeat = (fn, ms) => setInterval(fn, ms),
  cancelRepeat = (id) => clearInterval(id),
  now = () => performance.now(),
} = {}) {
  let current = null;
  const observers = new Set();
  function notify(owner) {
    if (owner !== current) return;
    for (const observer of observers) { try { observer(owner?.snapshot ?? null); } catch {} }
  }

  function observe(audio) {
    const owner = { snapshot: flat("waiting"), closed: false };
    current = owner;
    notify(owner);
    let context, source, analyser, frequency, waveform, timer, poll, deadline, finishStartup, disconnected = false;
    let playing = false, healthy = false, lastClock = 0, lastProgress = now();
    const events = [];
    const on = (name, handler) => { audio.addEventListener(name, handler); events.push([name, handler]); };
    function publish(snapshot) { owner.snapshot = snapshot; notify(owner); }
    function disconnect() {
      if (disconnected) return;
      disconnected = true;
      for (const node of [source, analyser]) { try { node?.disconnect(); } catch {} }
      if (context) {
        context.removeEventListener?.("statechange", sample);
        try { void context.close().catch(() => {}); } catch {}
      }
    }
    function sample() {
      if (owner.closed) return;
      if (!healthy || context.state !== "running") { publish(flat("unavailable")); return; }
      if (!playing || audio.paused || audio.ended || audio.muted || audio.volume === 0) {
        publish(flat("running")); return;
      }
      if (context.currentTime > lastClock) { lastClock = context.currentTime; lastProgress = now(); }
      if (now() - lastProgress > 250) { publish(flat("unavailable")); return; }
      try {
        analyser.getFloatFrequencyData(frequency);
        analyser.getFloatTimeDomainData(waveform);
        const bands = Array.from({ length: PLAYBACK_BAND_COUNT }, (_, band) => {
          const low = 64 * 250 ** (band / PLAYBACK_BAND_COUNT);
          const high = 64 * 250 ** ((band + 1) / PLAYBACK_BAND_COUNT);
          const first = Math.max(1, Math.ceil(low * analyser.fftSize / context.sampleRate));
          const end = Math.min(frequency.length, Math.ceil(high * analyser.fftSize / context.sampleRate));
          let db = -Infinity;
          for (let i = first; i < end; i++) if (Number.isFinite(frequency[i])) db = Math.max(db, frequency[i]);
          return Math.max(0, Math.min(1, (db + 72) / 72));
        });
        let peak = 0;
        for (const value of waveform) if (Number.isFinite(value)) peak = Math.max(peak, Math.abs(value));
        publish({ state: "running", bands, peak: Math.min(1, peak) });
      } catch { publish(flat("unavailable")); }
    }
    function quiet() {
      playing = false;
      if (timer !== undefined) cancelRepeat(timer);
      timer = undefined;
      if (!owner.closed) publish(flat(healthy ? "running" : "unavailable"));
    }
    function close() {
      if (owner.closed) return;
      owner.closed = true;
      finishStartup?.(false);
      if (timer !== undefined) cancelRepeat(timer);
      for (const [name, handler] of events) audio.removeEventListener(name, handler);
      disconnect();
      if (current === owner) { current = null; notify(null); }
    }
    on("playing", () => {
      playing = true;
      lastClock = context?.currentTime ?? 0; lastProgress = now();
      if (timer === undefined) timer = repeat(sample, 50);
      sample();
    });
    on("pause", quiet);
    on("volumechange", sample);
    on("ended", close);
    on("error", close);
    const ready = (async () => {
      try {
        context = createContext();
        analyser = context.createAnalyser();
        analyser.fftSize = 4096;
        analyser.smoothingTimeConstant = 0;
        frequency = new Float32Array(analyser.frequencyBinCount);
        waveform = new Float32Array(analyser.fftSize);
        const advancing = await new Promise((resolve) => {
          let settled = false;
          finishStartup = (ok) => {
            if (settled) return;
            settled = true; cancelLater(deadline); cancelLater(poll); resolve(ok);
          };
          deadline = later(() => finishStartup(false), 1500);
          Promise.resolve(context.resume()).then(() => {
            if (settled || owner.closed) return;
            const before = context.currentTime;
            const check = () => {
              if (settled || owner.closed) return;
              if (context.state === "running" && context.currentTime - before >= 0.02) finishStartup(true);
              else poll = later(check, 25);
            };
            check();
          }, () => finishStartup(false));
        });
        if (!advancing || owner.closed) throw new Error("Playback analysis clock unavailable");
        // Committing a MediaElementSource reroutes this element. Keep the full output
        // graph connected for its playback lifetime, independently of UI subscriptions.
        source = context.createMediaElementSource(audio);
        source.connect(analyser);
        analyser.connect(context.destination);
        healthy = true;
        context.addEventListener?.("statechange", sample);
        publish(flat("running"));
        return true;
      } catch {
        finishStartup?.(false);
        disconnect();
        if (!owner.closed) publish(flat("unavailable"));
        return false;
      }
    })();
    return Object.freeze({ ready, close });
  }
  return Object.freeze({
    observe,
    subscribe(observer) {
      observers.add(observer); observer(current?.snapshot ?? null);
      // A meter unmount must never disconnect a still-playing Audio element.
      return () => observers.delete(observer);
    },
  });
}

export const mediaPlayback = createMediaPlaybackHub();

export function measuredPlayback(native, media) {
  return media ?? native;
}
