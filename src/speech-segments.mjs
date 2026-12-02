/** Splits normalized mono PCM into bounded utterances using audio time. */
export function createSpeechSegmenter({
  sampleRate,
  pauseMs = 800,
  maxSeconds = 10,
  minSpeechMs = 120,
  preRollMs = 160,
  threshold = 0.012,
}) {
  if (!Number.isInteger(sampleRate) || sampleRate < 8000 || sampleRate > 192000) {
    throw new RangeError("Invalid microphone sample rate.");
  }
  if (![pauseMs, maxSeconds, minSpeechMs, preRollMs, threshold].every(Number.isFinite) ||
      pauseMs <= 0 || maxSeconds <= 0 || maxSeconds > 10 ||
      minSpeechMs <= 0 || preRollMs < 0 || threshold <= 0 || threshold > 1) {
    throw new RangeError("Invalid speech segmentation settings.");
  }

  const frameSize = Math.round(sampleRate * 0.02);
  const maxFrames = Math.floor(sampleRate * maxSeconds / frameSize);
  const minFrames = Math.ceil(minSpeechMs * sampleRate / 1000 / frameSize);
  const pauseFrames = Math.ceil(pauseMs * sampleRate / 1000 / frameSize);
  if (maxFrames < minFrames) {
    throw new RangeError("Recording limit is shorter than minimum speech.");
  }
  const historyLimit = Math.min(
    Math.ceil(preRollMs * sampleRate / 1000 / frameSize),
    maxFrames - minFrames,
  );

  let pending, used, history, frames, voiced, quiet, announced;

  function reset() {
    pending = new Float32Array(frameSize);
    used = 0;
    history = [];
    frames = null;
    voiced = 0;
    quiet = 0;
    announced = false;
  }
  reset();

  function consume(frame, events) {
    let power = 0;
    for (const value of frame) power += value * value;
    const speech = Math.sqrt(power / frame.length) >= threshold;

    if (frames === null) {
      if (!speech) {
        history.push(frame);
        if (history.length > historyLimit) history.shift();
        return;
      }
      frames = history;
      history = [];
    }

    frames.push(frame);
    if (speech) {
      voiced++;
      quiet = 0;
    } else {
      quiet++;
    }

    if (!announced && voiced >= minFrames) {
      announced = true;
      events.push({ type: "speech-start" });
    }

    if (quiet < pauseFrames && frames.length < maxFrames) return;

    const reason = quiet >= pauseFrames ? "pause" : "limit";
    const captured = frames;
    const valid = announced;
    frames = null;
    voiced = 0;
    quiet = 0;
    announced = false;
    history = reason === "pause" && historyLimit
      ? captured.slice(-historyLimit)
      : [];

    if (valid) {
      const samples = new Float32Array(captured.length * frameSize);
      captured.forEach((part, index) => samples.set(part, index * frameSize));
      events.push({ type: "segment", samples, sampleRate, reason });
    }
  }

  return {
    reset,
    push(chunk) {
      // Validate before changing state, so malformed input cannot leave half a frame.
      for (const value of chunk) {
        if (!Number.isFinite(value) || value < -1 || value > 1) {
          throw new RangeError("PCM samples must be finite and between -1 and 1.");
        }
      }
      const events = [];
      let offset = 0;
      while (offset < chunk.length) {
        const count = Math.min(frameSize - used, chunk.length - offset);
        pending.set(chunk.subarray(offset, offset + count), used);
        used += count;
        offset += count;
        if (used === frameSize) {
          const frame = pending;
          pending = new Float32Array(frameSize);
          used = 0;
          consume(frame, events);
        }
      }
      return events;
    },
  };
}
