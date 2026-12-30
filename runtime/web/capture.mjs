import { encodeWav, MAX_RECORDING_SECONDS } from "./wav.mjs";

export async function captureMicrophone(signal, onLimit) {
  if (!navigator.mediaDevices?.getUserMedia || !window.AudioContext || !window.AudioWorkletNode) {
    throw new Error("Microphone recording needs a supported browser on localhost or HTTPS");
  }
  const context = new AudioContext();
  const resumed = context.resume().then(() => null, error => error);
  let stream;
  let node;
  let closed = false;
  const stopTracks = () => stream?.getTracks().forEach(track => track.stop());
  const close = () => {
    stopTracks();
    if (closed) return;
    closed = true;
    signal.removeEventListener("abort", close);
    node?.disconnect();
    node?.port.close();
    void context.close().catch(() => {});
  };
  signal.addEventListener("abort", close, { once: true });
  try {
    signal.throwIfAborted();
    stream = await navigator.mediaDevices.getUserMedia({
      audio: { channelCount: 1 },
      video: false,
    });
    signal.throwIfAborted();
    const resumeError = await resumed;
    if (resumeError) throw resumeError;
    await context.audioWorklet.addModule("/pcm-worklet.mjs");
    signal.throwIfAborted();
    node = new AudioWorkletNode(context, "microphone-capture", {
      processorOptions: { maxFrames: Math.floor(context.sampleRate * MAX_RECORDING_SECONDS) },
    });
    const mute = context.createGain();
    mute.gain.value = 0;
    const source = context.createMediaStreamSource(stream);
    const result = new Promise(resolve => {
      node.port.onmessage = ({ data }) => {
        if (data.limit) stopTracks();
        resolve(data.samples);
        if (data.limit) onLimit();
      };
    });
    source.connect(node).connect(mute).connect(context.destination);

    return {
      async finish() {
        stopTracks();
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
    // A permission prompt may resolve after close(), so also stop newly acquired tracks.
    stopTracks();
    throw error;
  }
}
