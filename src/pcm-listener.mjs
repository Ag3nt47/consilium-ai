import { createSpeechSegmenter } from "./speech-segments.mjs";

const modules = new WeakMap();

function loadModule(context, url) {
  let urls = modules.get(context);
  if (!urls) modules.set(context, urls = new Map());
  if (!urls.has(url)) {
    const loading = context.audioWorklet.addModule(url);
    urls.set(url, loading);
    void loading.catch(() => {
      if (urls.get(url) === loading) urls.delete(url);
    });
  }
  return urls.get(url);
}

/** Owns one capture lease and a bounded, serial transcription queue. */
export function createPcmListener({
  microphone,
  transcribe,
  cancel,
  workletUrl,
  pauseMs = 800,
  requestId = () => globalThis.crypto.randomUUID(),
  createNode = (context) => new AudioWorkletNode(
    context,
    "consilium-pcm-capture",
    { numberOfInputs: 1, numberOfOutputs: 1, outputChannelCount: [1] },
  ),
}, {
  onTranscript,
  onError,
  onSpeechStart = () => {},
}) {
  let active = null;

  function stop() {
    const run = active;
    if (!run) return;
    active = null;

    run.queue.length = 0;
    run.segmenter?.reset();
    for (const track of run.tracks) {
      track.removeEventListener("ended", run.ended);
    }
    if (run.node) {
      run.node.port.onmessage = null;
      run.node.onprocessorerror = null;
      try { run.node.port.close(); } catch {}
    }
    for (const node of [run.source, run.node, run.gain]) {
      try { node?.disconnect(); } catch {}
    }
    run.controller.abort();
    run.lease?.release();
    run.lease = null;

    if (run.request !== null) {
      try {
        void Promise.resolve(cancel(run.request)).catch(() => {});
      } catch {}
    }
  }

  function fail(run, error) {
    if (active !== run) return;
    stop();
    onError(error instanceof Error ? error.message : String(error));
  }

  async function drain(run) {
    if (run.busy || active !== run) return;
    run.busy = true;
    try {
      while (active === run && run.queue.length) {
        const segment = run.queue.shift();
        const id = requestId();
        run.request = id;
        let result;
        try {
          result = await transcribe(id, segment.samples, segment.sampleRate);
        } finally {
          if (run.request === id) run.request = null;
        }
        if (active !== run) return;
        if (result?.request_id !== id || typeof result.text !== "string") {
          throw new Error("Transcription returned an unexpected response.");
        }
        const text = result.text.trim();
        if (text) onTranscript(text);
      }
    } catch (error) {
      fail(run, error);
    } finally {
      run.busy = false;
    }
  }

  function receive(run, chunk) {
    if (active !== run) return;
    try {
      if (!(chunk instanceof Float32Array)) {
        throw new Error("The microphone returned invalid audio samples.");
      }
      for (const event of run.segmenter.push(chunk)) {
        if (active !== run) break;
        if (event.type === "speech-start") {
          onSpeechStart();
        } else {
          // At most one active request and two pending ten-second segments.
          if (run.queue.length >= 2) {
            throw new Error(
              "Transcription cannot keep up with the microphone. Switch voice chat off and on to retry.",
            );
          }
          run.queue.push(event);
          void drain(run);
        }
      }
    } catch (error) {
      fail(run, error);
    }
  }

  async function open(run) {
    try {
      const lease = await microphone.acquire(run.controller.signal);
      if (active !== run) {
        lease.release();
        return false;
      }
      run.lease = lease;
      run.tracks = lease.stream.getAudioTracks();
      if (!run.tracks.length || run.tracks.some((track) => track.readyState !== "live")) {
        throw new Error("The microphone is no longer available.");
      }
      run.ended = () => fail(run, new Error(
        "The microphone disconnected or its permission was revoked. Switch voice chat off and on to retry.",
      ));
      for (const track of run.tracks) {
        track.addEventListener("ended", run.ended);
      }

      const context = lease.context;
      if (!context.audioWorklet) {
        throw new Error("AudioWorklet microphone recording is unavailable in this window.");
      }
      await loadModule(context, workletUrl);
      if (active !== run) return false;

      run.segmenter = createSpeechSegmenter({
        sampleRate: context.sampleRate,
        pauseMs,
        maxSeconds: 10,
      });
      run.node = createNode(context);
      run.node.port.onmessage = (event) => receive(run, event.data);
      run.node.onprocessorerror = () => fail(
        run, new Error("Microphone audio processing stopped unexpectedly."),
      );
      run.source = context.createMediaStreamSource(lease.stream);
      run.gain = context.createGain();
      run.gain.gain.value = 0;
      run.source.connect(run.node);
      run.node.connect(run.gain);
      run.gain.connect(context.destination);

      // The worklet emits silence; the zero-gain connection keeps processing active.
      await context.resume();
      return active === run;
    } catch (error) {
      fail(run, error);
      return false;
    }
  }

  return {
    get running() { return active !== null; },
    start() {
      if (active) return active.ready;
      const run = {
        controller: new AbortController(),
        lease: null,
        tracks: [],
        ended: null,
        node: null,
        source: null,
        gain: null,
        segmenter: null,
        queue: [],
        busy: false,
        request: null,
        ready: null,
      };
      active = run;
      run.ready = open(run);
      return run.ready;
    },
    stop,
  };
}
