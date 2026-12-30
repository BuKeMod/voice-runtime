const WAV_RATE = 16000;
export const MAX_RECORDING_SECONDS = 30;

// Average the input over each output sample interval. This also handles non-integer rates.
export function encodeWav(samples, sourceRate) {
  if (!Number.isFinite(sourceRate) || sourceRate <= 0 || samples.length > sourceRate * MAX_RECORDING_SECONDS) {
    throw new Error("Invalid microphone audio");
  }
  const stride = sourceRate / WAV_RATE;
  const frames = Math.floor(samples.length / stride);
  if (frames < 1) throw new Error("No microphone audio was captured");

  const wav = new ArrayBuffer(44 + frames * 2);
  const view = new DataView(wav);
  function tag(offset, text) {
    for (let i = 0; i < text.length; i++) view.setUint8(offset + i, text.charCodeAt(i));
  }
  tag(0, "RIFF");
  view.setUint32(4, wav.byteLength - 8, true);
  tag(8, "WAVE");
  tag(12, "fmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true); // PCM
  view.setUint16(22, 1, true); // mono
  view.setUint32(24, WAV_RATE, true);
  view.setUint32(28, WAV_RATE * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  tag(36, "data");
  view.setUint32(40, frames * 2, true);

  for (let i = 0; i < frames; i++) {
    const start = i * stride;
    const end = Math.min((i + 1) * stride, samples.length);
    let sum = 0;
    for (let j = Math.floor(start); j < end; j++) {
      const width = Math.min(j + 1, end) - Math.max(j, start);
      sum += (Number.isFinite(samples[j]) ? samples[j] : 0) * width;
    }
    const value = Math.max(-1, Math.min(1, sum / (end - start)));
    view.setInt16(44 + i * 2, Math.max(-32768, Math.min(32767, Math.round(value * 32768))), true);
  }
  return wav;
}
