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
    let stream, context, source, analyser, gain, frequency, waveform, timer, poll, deadline, disconnected = false;
    let playing = false, healthy = false, starting = false, failed = false, settled = false, resolveReady;
    let lastClock = 0, lastProgress = now();
    const ready = new Promise(resolve => { resolveReady = resolve; });
    const events = [];
    const on = (name, handler) => { audio.addEventListener(name, handler); events.push([name, handler]); };
    function publish(snapshot) { owner.snapshot = snapshot; notify(owner); }
    function finishStartup(ok) {
      if (settled) return;
      settled = true; cancelLater(deadline); cancelLater(poll); resolveReady(ok);
    }
    function disconnect() {
      if (disconnected) return;
      disconnected = true;
      for (const node of [source, analyser, gain]) { try { node?.disconnect(); } catch {} }
      for (const track of stream?.getTracks() ?? []) track.stop();
      if (context) {
        context.removeEventListener?.("statechange", sample);
        try { void context.close().catch(() => {}); } catch {}
      }
    }
    function sample() {
      if (owner.closed) return;
      if (!healthy) { publish(flat(failed ? "unavailable" : "waiting")); return; }
      if (context.state !== "running" || !stream.getAudioTracks().some(track => track.readyState === "live")) {
        publish(flat("unavailable")); return;
      }
      if (!playing || audio.paused || audio.ended || audio.muted || audio.volume === 0) {
        publish(flat("running")); return;
      }
      if (context.currentTime > lastClock) { lastClock = context.currentTime; lastProgress = now(); }
      if (now() - lastProgress > 250) { publish(flat("unavailable")); return; }
      try {
        analyser.getFloatFrequencyData(frequency);
        analyser.getFloatTimeDomainData(waveform);
        // captureStream is independent of the element's volume/mute controls.
        const attenuation = 20 * Math.log10(audio.volume);
        const bands = Array.from({ length: PLAYBACK_BAND_COUNT }, (_, band) => {
          const low = 64 * 250 ** (band / PLAYBACK_BAND_COUNT);
          const high = 64 * 250 ** ((band + 1) / PLAYBACK_BAND_COUNT);
          const first = Math.max(1, Math.ceil(low * analyser.fftSize / context.sampleRate));
          const end = Math.min(frequency.length, Math.ceil(high * analyser.fftSize / context.sampleRate));
          let db = -Infinity;
          for (let i = first; i < end; i++) if (Number.isFinite(frequency[i])) db = Math.max(db, frequency[i]);
          return Math.max(0, Math.min(1, (db + attenuation + 72) / 72));
        });
        let peak = 0;
        for (const value of waveform) if (Number.isFinite(value)) peak = Math.max(peak, Math.abs(value));
        publish({ state: "running", bands, peak: Math.min(1, peak * audio.volume) });
      } catch { publish(flat("unavailable")); }
    }
    function quiet() {
      playing = false;
      if (timer !== undefined) cancelRepeat(timer);
      timer = undefined;
      if (!owner.closed) publish(flat(healthy ? "running" : failed ? "unavailable" : "waiting"));
    }
    function close() {
      if (owner.closed) return;
      owner.closed = true;
      finishStartup(false);
      if (timer !== undefined) cancelRepeat(timer);
      for (const [name, handler] of events) audio.removeEventListener(name, handler);
      stream?.removeEventListener("removetrack", sample);
      disconnect();
      if (current === owner) { current = null; notify(null); }
    }
    on("playing", () => {
      playing = true;
      armDeadline();
      capture();
      lastClock = context?.currentTime ?? 0; lastProgress = now();
      if (!failed && timer === undefined) timer = repeat(sample, 50);
      sample();
    });
    on("pause", quiet);
    on("loadedmetadata", capture);
    on("volumechange", sample);
    on("ended", close);
    on("error", close);
    function fail() {
      if (owner.closed || failed) return;
      if (timer !== undefined) cancelRepeat(timer);
      timer = undefined;
      failed = true; finishStartup(false); disconnect(); publish(flat("unavailable"));
    }
    function armDeadline() {
      if (deadline === undefined && !settled) deadline = later(fail, 1500);
    }
    function capture() {
      if (owner.closed || failed) return;
      try {
        if (!stream) {
          if (typeof audio.captureStream !== "function") { fail(); return; }
          stream = audio.captureStream();
          stream.addEventListener("addtrack", ({ track }) => {
            // A queued captured track must never outlive cancellation or failed setup.
            if (owner.closed || failed) track.stop();
            else capture();
          });
          stream.addEventListener("removetrack", sample);
        }
        if (starting || !stream.getAudioTracks().some(track => track.readyState === "live")) return;
        starting = true;
        armDeadline();
        context = createContext();
        analyser = context.createAnalyser();
        analyser.fftSize = 4096;
        analyser.smoothingTimeConstant = 0;
        frequency = new Float32Array(analyser.frequencyBinCount);
        waveform = new Float32Array(analyser.fftSize);
        gain = context.createGain();
        gain.gain.value = 0;
        Promise.resolve(context.resume()).then(() => {
            if (settled || owner.closed || failed) return;
            const before = context.currentTime;
            const check = () => {
              if (settled || owner.closed || failed) return;
              if (context.state !== "running" || context.currentTime - before < 0.02) { poll = later(check, 25); return; }
              try {
                // Only the captured copy enters Web Audio. The original element keeps
                // its normal audible output even if this context later suspends.
                source = context.createMediaStreamSource(stream);
                source.connect(analyser); analyser.connect(gain); gain.connect(context.destination);
                healthy = true;
                context.addEventListener?.("statechange", sample);
                finishStartup(true); sample();
              } catch { fail(); }
            };
            check();
        }, fail);
      } catch { fail(); }
    }
    if (typeof audio.captureStream !== "function") fail();
    else if (audio.readyState >= 1) capture();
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
