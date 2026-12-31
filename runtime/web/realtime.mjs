import { captureMicrophone, openMicrophone } from "./capture.mjs";
import { encodeWav } from "./wav.mjs";

export function packet(samples, rate, turn) {
  // Reuse the WAV resampler and replace the header with the wire turn ID.
  const bytes = encodeWav(samples, rate).slice(40);
  new DataView(bytes).setUint32(0, turn, true);
  return bytes;
}

export class Playback {
  constructor(context) {
    this.context = context;
    this.until = 0;
    this.sources = new Set();
    this.drained = Promise.resolve();
  }

  append(bytes, turn) {
    const view = new DataView(bytes);
    if (view.getUint32(0, true) !== turn) return;
    const ctx = this.context;
    const buffer = ctx.createBuffer(1, (bytes.byteLength - 4) / 2, 24000);
    const pcm = buffer.getChannelData(0);
    for (let i = 0; i < pcm.length; i++) pcm[i] = view.getInt16(4 + 2 * i, true) / 32768;
    const start = Math.max(ctx.currentTime, this.until);
    this.until = start + buffer.duration;
    if (this.until - ctx.currentTime > 5) throw new Error("Playback queue full");
    const source = ctx.createBufferSource();
    source.buffer = buffer;
    source.connect(ctx.destination);
    this.sources.add(source);
    this.drained = new Promise(resolve => {
      source.onended = () => {
        this.sources.delete(source);
        resolve();
      };
    });
    source.start(start);
  }

  stop() {
    for (const source of this.sources) source.stop();
    this.sources.clear();
    void this.context.close().catch(() => {});
  }
}

// A new connection per explicit browser turn keeps reconnect and cancellation isolated.
export function realtime({ stream, delay, status, update, complete }) {
  const ctx = new AudioContext();
  const output = new Playback(ctx);
  const resumed = ctx.resume().catch(() => fail("Allow audio playback and try again"));
  const capture = new AbortController();
  let mic = stream;
  const ws = new WebSocket(new URL("/v1/realtime", location.href).href.replace(/^http/, "ws"));
  ws.binaryType = "arraybuffer";
  const turn = 1;
  const card = { id: Symbol(), times: {} };
  let cue, recording, closed = false, finishing = false;
  const timer = setTimeout(() => fail("Realtime connection timed out"), 10000);
  const send = type => ws.send(JSON.stringify({ type, turn }));

  function close(error) {
    if (closed) return;
    closed = true;
    clearTimeout(timer);
    clearTimeout(cue);
    capture.abort();
    output.stop();
    ws.close();
    complete(error);
  }
  function fail(error) {
    if (!closed && ws.readyState === WebSocket.OPEN) send("cancel");
    close(error);
  }
  function upload(samples, rate) {
    if (capture.signal.aborted || samples.length * 16000 < rate) return;
    const data = packet(samples, rate, turn);
    if (ws.readyState !== WebSocket.OPEN || ws.bufferedAmount + data.byteLength > 32768) {
      return fail("Microphone upload stalled");
    }
    ws.send(data);
  }
  async function finish() {
    if (!recording || finishing || capture.signal.aborted) return;
    finishing = true;
    clearTimeout(cue);
    status("Finishing…");
    try {
      await recording.finish();
      if (!capture.signal.aborted) {
        send("finish");
        capture.abort();
      }
    } catch (e) {
      if (!capture.signal.aborted) fail(e.message);
    }
  }
  async function start() {
    await resumed;
    if (closed) return;
    if (ctx.state !== "running") return fail("Allow audio playback and try again");
    try {
      recording = await captureMicrophone(capture.signal, finish, null, mic, {
        upload, lost: () => fail("Microphone disconnected"),
      });
      if (capture.signal.aborted) return;
      status("Preparing…", true);
      cue = setTimeout(() => status("Listening — pause to send", true), delay);
    } catch (e) {
      if (!capture.signal.aborted) fail(e.message);
    }
  }
  ws.onmessage = async ({ data }) => {
    if (closed) return;
    try {
      if (data instanceof ArrayBuffer) {
        output.append(data, turn);
        return;
      }
      const msg = JSON.parse(data);
      if (msg.type === "ready") {
        clearTimeout(timer);
        status("Opening microphone…");
        mic ??= await openMicrophone(capture.signal);
        if (!closed) send("start");
        return;
      }
      if (msg.turn !== turn) return;
      switch (msg.type) {
        case "started": await start(); break;
        case "endpoint":
          clearTimeout(cue);
          capture.abort();
          status("Transcribing…");
          break;
        case "partial":
        case "final":
          card.transcript = msg.text;
          update(card);
          break;
        case "reply":
          card.reply = msg.text;
          update(card);
          status("Speaking…");
          break;
        case "audio_end":
          await output.drained;
          if (!closed) send("played");
          break;
        case "done": close(card.transcript ? null : "No speech detected"); break;
        case "error": close("Realtime error — " + msg.code); break;
        case "cancelled": close(); break;
      }
    } catch (e) { fail(e.message); }
  };
  ws.onclose = ws.onerror = () => close("Realtime connection lost");
  return { finish, cancel: () => fail() };
}
