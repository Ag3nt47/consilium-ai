class ConsiliumPcmCapture extends AudioWorkletProcessor {
  constructor() {
    super();
    this.samples = new Float32Array(2048);
    this.used = 0;
  }

  process(inputs, outputs) {
    // This node must never play microphone audio through the speakers.
    for (const output of outputs) {
      for (const channel of output) channel.fill(0);
    }
    const channels = inputs[0];
    if (!channels?.length) return true;

    for (let frame = 0; frame < channels[0].length; frame++) {
      let value = 0;
      for (const channel of channels) {
        const sample = channel[frame];
        value += Number.isFinite(sample) ? sample : 0;
      }
      this.samples[this.used++] = Math.max(-1, Math.min(1, value / channels.length));
      if (this.used === this.samples.length) {
        this.port.postMessage(this.samples, [this.samples.buffer]);
        this.samples = new Float32Array(2048);
        this.used = 0;
      }
    }
    return true;
  }
}
registerProcessor("consilium-pcm-capture", ConsiliumPcmCapture);
