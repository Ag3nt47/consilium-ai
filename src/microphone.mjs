/** One microphone capture shared by transcription and visualisation. */
export function createMicrophoneHub({
  getUserMedia = () => {
    if (!globalThis.navigator?.mediaDevices?.getUserMedia) {
      throw new Error("Microphone capture is unavailable in this window.");
    }
    return navigator.mediaDevices.getUserMedia({
      audio: {
        echoCancellation: true,
        noiseSuppression: true,
        autoGainControl: true,
      },
      video: false,
    });
  },
  createContext = () => {
    const Context = globalThis.AudioContext ?? globalThis.webkitAudioContext;
    if (!Context) throw new Error("Audio processing is unavailable in this window.");
    return new Context();
  },
} = {}) {
  let current = null;
  let opening = null;
  const observers = new Set();

  const notify = () => {
    for (const observer of observers) {
      try {
        observer(current?.capture.snapshot ?? null);
      } catch (error) {
        console.warn("Microphone observer failed", error);
      }
    }
  };

  function invalidate(generation) {
    generation.ended = true;
    if (opening === generation) opening = null;
    const wasCurrent = current === generation;
    if (wasCurrent) current = null;
    generation.capture?.close();
    if (wasCurrent) notify();
  }

  async function open(onEnded) {
    let stream, context, source, analyser;
    let tracks = [];
    let closed = false;
    const isLive = () => !closed && tracks.some((track) => track.readyState !== "ended");
    const ended = () => { if (!isLive()) onEnded(); };
    const close = () => {
      if (closed) return;
      closed = true;
      tracks.forEach((track) => track.removeEventListener?.("ended", ended));
      source?.disconnect();
      analyser?.disconnect();
      tracks.forEach((track) => track.stop());
      if (context) void context.close().catch(() => {});
    };
    try {
      stream = await getUserMedia();
      tracks = stream.getTracks();
      tracks.forEach((track) => track.addEventListener?.("ended", ended));
      context = createContext();
      analyser = context.createAnalyser();
      analyser.fftSize = 1024;
      analyser.smoothingTimeConstant = 0.75;
      source = context.createMediaStreamSource(stream);
      source.connect(analyser);
      // Never connect the microphone to the speakers.
      if (context.state === "suspended") void context.resume().catch(() => {});
      return {
        snapshot: Object.freeze({ stream, context, analyser }),
        close,
        isLive,
      };
    } catch (error) {
      close();
      throw error;
    }
  }

  function resource(owner) {
    if (current && !current.capture.isLive()) invalidate(current);
    let generation = current ?? opening;
    if (!generation) {
      // Stale leases belong to the ended capture, never to its replacement.
      generation = { owners: new Set(), capture: null, ended: false, promise: null };
      opening = generation;
      generation.promise = open(() => invalidate(generation)).then(
        (capture) => {
          generation.capture = capture;
          if (opening === generation) opening = null;
          if (!generation.ended && capture.isLive() && generation.owners.size) {
            current = generation;
            notify();
          } else {
            // Permission may arrive after every requester has cancelled.
            generation.ended = true;
            capture.close();
          }
          return capture;
        },
        (error) => {
          if (opening === generation) opening = null;
          generation.ended = true;
          throw error;
        },
      );
    }
    generation.owners.add(owner);
    return generation;
  }

  function acquire(signal) {
    const aborted = () => new DOMException("Microphone capture cancelled.", "AbortError");
    if (signal?.aborted) return Promise.reject(aborted());
    return new Promise((resolve, reject) => {
      const owner = {};
      let generation;
      let released = false;
      let settled = false;
      const release = () => {
        if (released) return;
        released = true;
        signal?.removeEventListener("abort", cancel);
        generation?.owners.delete(owner);
        if (generation && !generation.owners.size) {
          generation.capture?.close();
          if (current === generation) {
            current = null;
            notify();
          }
        }
      };
      const cancel = () => {
        release();
        if (!settled) {
          settled = true;
          reject(aborted());
        }
      };
      signal?.addEventListener("abort", cancel, { once: true });
      generation = resource(owner);
      generation.promise.then(
        (capture) => {
          if (released) return;
          settled = true;
          if (generation.ended || !capture.isLive()) {
            release();
            reject(new DOMException("Microphone capture ended.", "NotReadableError"));
            return;
          }
          resolve(Object.freeze({ ...capture.snapshot, release }));
        },
        (error) => {
          if (released) return;
          settled = true;
          release();
          reject(error);
        },
      );
    });
  }

  return {
    acquire,
    getCurrent: () => current?.capture.snapshot ?? null,
    subscribe(observer) {
      observers.add(observer);
      try {
        observer(current?.capture.snapshot ?? null);
      } catch (error) {
        observers.delete(observer);
        throw error;
      }
      return () => { observers.delete(observer); };
    },
  };
}

/** Reduce the entire FFT to display bands without discarding narrow peaks. */
export function fillSpectrumBands(frequencies, levels) {
  levels.fill(0);
  if (!frequencies.length) return;
  for (let i = 0; i < levels.length; i++) {
    const start = Math.floor(i * frequencies.length / levels.length);
    const end = Math.min(frequencies.length, Math.max(start + 1, Math.floor((i + 1) * frequencies.length / levels.length)));
    for (let bin = start; bin < end; bin++) levels[i] = Math.max(levels[i], frequencies[bin]);
  }
}

export const microphone = createMicrophoneHub();
