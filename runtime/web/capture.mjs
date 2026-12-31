import { encodeWav, MAX_RECORDING_SECONDS } from "./wav.mjs";

export async function openMicrophone(signal) {
  const stream = await navigator.mediaDevices.getUserMedia({
    audio: { channelCount: 1 }, video: false,
  });
  const stop = () => stream.getTracks().forEach(track => track.stop());
  if (signal.aborted) {
    stop();
    signal.throwIfAborted();
  }
  signal.addEventListener("abort", stop, { once: true });
  return stream;
}

async function waitForInput(track, signal) {
  while (track.muted && track.readyState === "live") {
    await new Promise(resolve => {
      function done() {
        track.removeEventListener("unmute", done);
        track.removeEventListener("ended", done);
        signal.removeEventListener("abort", done);
        resolve();
      }
      track.addEventListener("unmute", done);
      track.addEventListener("ended", done);
      signal.addEventListener("abort", done);
    });
    signal.throwIfAborted();
  }
  if (track.readyState !== "live") throw new Error("Microphone disconnected");
}

export async function captureMicrophone(signal, onLimit, diagnose, sessionStream, live) {
  if (!navigator.mediaDevices?.getUserMedia || !window.AudioContext || !window.AudioWorkletNode) {
    throw new Error("Microphone recording needs a supported browser on localhost or HTTPS");
  }
  const context = new AudioContext();
  const resumed = context.resume().then(() => null, error => error);
  const lifetime = new AbortController();
  let source;
  let node;
  let markReady;
  const ready = new Promise(resolve => { markReady = resolve; });
  let closed = false;
  const stopCapture = () => {
    source?.disconnect();
    source = null;
    lifetime.abort();
  };
  const close = () => {
    stopCapture();
    if (closed) return;
    closed = true;
    markReady(); // Unblock an aborted opening even if no input ever arrived.
    signal.removeEventListener("abort", close);
    node?.disconnect();
    node?.port.close();
    void context.close().catch(() => {});
  };
  signal.addEventListener("abort", close, { once: true });
  try {
    signal.throwIfAborted();
    const stream = sessionStream ?? await openMicrophone(lifetime.signal);
    signal.throwIfAborted();
    const resumeError = await resumed;
    if (resumeError) throw resumeError;
    await context.audioWorklet.addModule("/pcm-worklet.mjs");
    signal.throwIfAborted();
    const track = stream.getAudioTracks()[0];
    await waitForInput(track, lifetime.signal);
    signal.throwIfAborted();
    track.addEventListener("ended", markReady, { signal: lifetime.signal });
    if (live) track.addEventListener("ended", live.lost, { signal: lifetime.signal });
    node = new AudioWorkletNode(context, "microphone-capture", {
      processorOptions: { block: live ? Math.round(context.sampleRate / 10) : 0, maxFrames: Math.floor(context.sampleRate * MAX_RECORDING_SECONDS) },
    });
    const mute = context.createGain();
    mute.gain.value = 0;
    source = context.createMediaStreamSource(stream);
    const result = new Promise(resolve => {
      node.port.onmessage = ({ data }) => {
        if (data.ready) return markReady();
        if (data.block) return live.upload(data.block, context.sampleRate);
        if (data.limit) stopCapture();
        resolve(data.samples);
        if (data.limit) onLimit();
      };
    });
    source.connect(node).connect(mute).connect(context.destination);
    await ready;
    signal.throwIfAborted();
    if (track.readyState !== "live" || track.muted) throw new Error("Microphone unavailable");

    return {
      async finish() {
        stopCapture();
        node.port.postMessage("finish");
        let timer;
        try {
          const samples = await Promise.race([
            result,
            new Promise((_, reject) => {
              timer = setTimeout(() => reject(new Error("Microphone audio did not finish")), 1500);
            }),
          ]);
          signal.throwIfAborted();
          if (live) {
            if (samples.length) live.upload(samples, context.sampleRate);
            return;
          }
          if (diagnose) {
            let peak = 0;
            let energy = 0;
            for (const sample of samples) {
              peak = Math.max(peak, Math.abs(sample));
              energy += sample * sample;
            }
            const first = samples.findIndex(sample => sample !== 0);
            diagnose({ session: Boolean(sessionStream),
              leadingZeroMs: 1000 * (first < 0 ? samples.length : first) / context.sampleRate,
              sampleCount: samples.length, sampleRate: context.sampleRate,
              durationMs: 1000 * samples.length / context.sampleRate,
              rms: samples.length ? Math.sqrt(energy / samples.length) : 0, peak });
          }
          return new Blob([encodeWav(samples, context.sampleRate)], { type: "audio/wav" });
        } finally {
          clearTimeout(timer);
          close();
        }
      },
      cancel: close,
    };
  } catch (error) {
    close();
    throw error;
  }
}
