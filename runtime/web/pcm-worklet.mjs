class MicrophoneCapture extends AudioWorkletProcessor {
  constructor({ processorOptions }) {
    super();
    this.buffer = new Float32Array(processorOptions.maxFrames);
    this.length = 0;
    this.block = processorOptions.block;
    this.sent = 0;
    this.port.onmessage = () => this.finish(false);
  }

  finish(limit) {
    if (!this.buffer) return;
    const samples = this.buffer.subarray(this.sent, this.length);
    this.buffer = null;
    this.port.postMessage({ samples, limit }, [samples.buffer]);
  }

  process([channels]) {
    if (!this.buffer) return false;
    if (!channels?.length) return true;
    const count = Math.min(channels[0].length, this.buffer.length - this.length);
    const first = this.length === 0 && count > 0;
    for (let i = 0; i < count; i++) {
      let sum = 0;
      for (const channel of channels) sum += channel[i];
      this.buffer[this.length++] = sum / channels.length;
    }
    if (first) this.port.postMessage({ ready: true });
    if (this.block && this.length - this.sent >= this.block) {
      const block = this.buffer.slice(this.sent, this.sent + this.block);
      this.sent += this.block;
      this.port.postMessage({ block }, [block.buffer]);
    }
    if (this.length === this.buffer.length) this.finish(true);
    return this.buffer !== null;
  }
}

registerProcessor("microphone-capture", MicrophoneCapture);
