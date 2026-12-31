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
    if (!this.sources.size) {
      this.drained = new Promise(resolve => { this.resolveDrain = resolve; });
    }
    this.sources.add(source);
    source.onended = () => {
      this.sources.delete(source);
      if (!this.sources.size) this.resolveDrain();
    };
    source.start(start);
  }

  stop() {
    for (const source of this.sources) source.stop();
    this.sources.clear();
    this.resolveDrain?.();
    void this.context.close().catch(() => {});
  }
}

export function realtime({ stream, continuous = false, delay, status, update, complete }) {
  const ctx = new AudioContext();
  const output = new Playback(ctx);
  let ws;
  try {
    ws = new WebSocket(new URL("/v1/realtime", location.href).href.replace(/^http/, "ws"));
  } catch (e) {
    output.stop();
    throw e;
  }
  ws.binaryType = "arraybuffer";
  const session = new AbortController();
  const resumed = ctx.resume().catch(() => fail("Allow audio playback and try again"));
  let mic = stream;
  let turn = 0;
  let phase = "connecting";
  let capture, recording, cue, card;
  const timer = setTimeout(() => fail("Realtime connection timed out"), 10000);
  const send = type => ws.send(JSON.stringify({ type, turn }));

  function stopInput() {
    clearTimeout(cue);
    capture?.abort();
    recording = null;
    if (!continuous) session.abort();
  }
  function close(error) {
    if (phase === "closed") return;
    phase = "closed";
    clearTimeout(timer);
    stopInput();
    session.abort();
    output.stop();
    ws.close();
    complete(error);
  }
  function fail(error) {
    if (turn && phase !== "closed" && ws.readyState === WebSocket.OPEN) send("cancel");
    close(error);
  }
  function begin() {
    phase = "starting";
    turn++;
    card = { id: Symbol(), times: {} };
    capture = new AbortController();
    status("Opening microphone…");
    ws.send(JSON.stringify({ type: "start", turn, stream: true }));
  }
  function upload(signal, samples, rate) {
    if (signal.aborted || samples.length * 16000 < rate) return;
    const data = packet(samples, rate, turn);
    if (ws.readyState !== WebSocket.OPEN || ws.bufferedAmount + data.byteLength > 32768) {
      return fail("Microphone upload stalled");
    }
    ws.send(data);
  }
  async function finish() {
    if (!recording || phase !== "listening") return;
    const { signal } = capture;
    phase = "finishing";
    clearTimeout(cue);
    status("Finishing…");
    try {
      await recording.finish();
      if (!signal.aborted) {
        send("finish");
        stopInput();
      }
    } catch (e) {
      if (!signal.aborted) fail(e.message);
    }
  }
  async function start() {
    phase = "listening";
    const { signal } = capture;
    await resumed;
    if (signal.aborted) return;
    if (ctx.state !== "running") return fail("Allow audio playback and try again");
    try {
      const recorder = await captureMicrophone(signal, () => {
        if (!signal.aborted) finish();
      }, null, mic, {
        upload: (samples, rate) => upload(signal, samples, rate),
        lost: () => fail("Microphone disconnected"),
      });
      if (signal.aborted) return;
      recording = recorder;
      status("Preparing…", true);
      cue = setTimeout(() => status("Listening — pause to send", true), delay);
    } catch (e) {
      if (!signal.aborted) fail(e.message);
    }
  }
  ws.onmessage = async ({ data }) => {
    if (phase === "closed") return;
    try {
      if (data instanceof ArrayBuffer) {
        if (phase === "speaking" || phase === "streaming") output.append(data, turn);
        return;
      }
      const msg = JSON.parse(data);
      if (msg.type === "ready" && phase === "connecting") {
        phase = "opening";
        clearTimeout(timer);
        status("Opening microphone…");
        mic ??= await openMicrophone(session.signal);
        if (session.signal.aborted) return;
        if (continuous) {
          const track = mic.getAudioTracks()[0];
          if (track.readyState !== "live") return fail("Microphone disconnected");
          track.addEventListener("ended", () => fail("Microphone disconnected"), { signal: session.signal });
        }
        begin();
        return;
      }
      if (!turn || msg.turn !== turn) return;
      switch (msg.type) {
        case "started":
          if (phase === "starting") await start();
          break;
        case "endpoint":
          if (phase !== "listening" && phase !== "finishing") return;
          phase = "processing";
          stopInput();
          status("Transcribing…");
          break;
        case "partial":
          if (phase !== "listening" && phase !== "finishing") return;
          card.transcript = msg.text;
          update(card);
          break;
        case "final":
          if (phase !== "processing") return;
          card.transcript = msg.text;
          phase = msg.text.trim() ? "reply" : "silent";
          if (phase !== "silent" || !continuous) update(card);
          break;
        case "reply_delta":
          if (phase !== "reply" && phase !== "streaming") return;
          phase = "streaming";
          card.reply = (card.reply ?? "") + msg.text;
          update(card);
          status("Speaking…");
          break;
        case "reply":
          if (phase !== "reply" && phase !== "streaming") return;
          phase = "speaking";
          card.reply = msg.text;
          update(card);
          status("Speaking…");
          break;
        case "audio_end":
          if (phase !== "speaking") return;
          phase = "draining";
          await output.drained;
          if (phase !== "draining") return;
          phase = "played";
          send("played");
          break;
        case "done":
          if (phase !== "played" && phase !== "silent") return;
          if (continuous) begin();
          else close(card.transcript ? null : "No speech detected");
          break;
        case "error": close("Realtime error — " + msg.code); break;
        case "cancelled": close(); break;
      }
    } catch (e) { fail(e.message); }
  };
  ws.onclose = ws.onerror = () => close("Realtime connection lost");
  return { finish, cancel: () => fail() };
}
