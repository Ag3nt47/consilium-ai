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
  const owners = new Set();
  const observers = new Set();

  const notify = () => {
    for (const observer of observers) {
      try {
        observer(current?.snapshot ?? null);
      } catch (error) {
        console.warn("Microphone observer failed", error);
      }
    }
  };

  async function open() {
    let stream, context, source, analyser;
    let closed = false;
    const close = () => {
      if (closed) return;
      closed = true;
      source?.disconnect();
      analyser?.disconnect();
      stream?.getTracks().forEach((track) => track.stop());
      if (context) void context.close().catch(() => {});
    };
    try {
      stream = await getUserMedia();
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
      };
    } catch (error) {
      close();
      throw error;
    }
  }

  function resource() {
    if (current) return Promise.resolve(current);
    if (!opening) {
      opening = open();
      opening.then(
        (capture) => {
          opening = null;
          if (owners.size) {
            current = capture;
            notify();
          } else {
            // Permission may arrive after every requester has cancelled.
            capture.close();
          }
        },
        () => { opening = null; },
      );
    }
    return opening;
  }

  function acquire(signal) {
    const aborted = () => new DOMException("Microphone capture cancelled.", "AbortError");
    if (signal?.aborted) return Promise.reject(aborted());
    return new Promise((resolve, reject) => {
      const owner = {};
      let released = false;
      let settled = false;
      const release = () => {
        if (released) return;
        released = true;
        signal?.removeEventListener("abort", cancel);
        owners.delete(owner);
        if (!owners.size && current) {
          const previous = current;
          current = null;
          previous.close();
          notify();
        }
      };
      const cancel = () => {
        release();
        if (!settled) {
          settled = true;
          reject(aborted());
        }
      };
      owners.add(owner);
      signal?.addEventListener("abort", cancel, { once: true });
      resource().then(
        (capture) => {
          if (released) return;
          settled = true;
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
    getCurrent: () => current?.snapshot ?? null,
    subscribe(observer) {
      observers.add(observer);
      try {
        observer(current?.snapshot ?? null);
      } catch (error) {
        observers.delete(observer);
        throw error;
      }
      return () => { observers.delete(observer); };
    },
  };
}

export const microphone = createMicrophoneHub();