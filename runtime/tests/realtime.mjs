import assert from "node:assert/strict";
import test from "node:test";
import { packet, Playback, realtime } from "../web/realtime.mjs";

test("100 ms microphone blocks and tail retain the turn and signed PCM", () => {
  for (const rate of [16000, 44100, 48000]) {
    const block = packet(new Float32Array(rate / 10).fill(-1), rate, 257);
    assert.equal(block.byteLength, 3204);
    assert.equal(new DataView(block).getUint32(0, true), 257);
    assert.equal(new DataView(block).getInt16(4, true), -32768);
  }
  assert.equal(packet(new Float32Array(72), 48000, 1).byteLength, 52);
});

test("playback schedules in order, waits for drain and cancels bounded audio", async () => {
  const starts = [], stopped = [];
  const player = new Playback({
    currentTime: 2,
    createBuffer: (_, n, rate) => ({ duration: n / rate, getChannelData: () => new Float32Array(n) }),
    createBufferSource: () => ({ connect() {}, start: at => starts.push(at), stop: () => stopped.push(1) }),
    close: async () => {},
  });
  const data = packet(new Float32Array(24000), 16000, 1);
  player.append(data, 2);
  player.append(data, 1);
  player.append(data, 1);
  assert.deepEqual(starts, [2, 3]);
  let drained = false;
  player.drained.then(() => { drained = true; });
  const [a,b] = player.sources;
  a.onended();
  await Promise.resolve();
  assert.equal(drained, false);
  b.onended();
  await player.drained;
  assert.ok(drained);
  for (let i = 0; i < 3; i++) player.append(data, 1);
  assert.throws(() => player.append(data, 1), /full/);
  player.stop();
  assert.equal(stopped.length, 3);
});

const nativeSocket = globalThis.WebSocket;
test.afterEach(() => {
  globalThis.WebSocket = nativeSocket;
  delete globalThis.location;
  delete globalThis.window;
  delete globalThis.AudioContext;
  delete globalThis.AudioWorkletNode;
  delete navigator.mediaDevices;
});

test("socket construction failure closes the playback context", t => {
  let closed = 0;
  globalThis.location = { href: "http://localhost/" };
  globalThis.AudioContext = class {
    async resume() {}
    async close() { closed++; }
  };
  t.mock.method(globalThis, "WebSocket", function () { throw new Error("blocked"); });
  assert.throws(() => realtime({}), /blocked/);
  assert.equal(closed, 1);
});

function browser(t, continuous = true) {
  const sent = [], sources = [], ports = [], results = [], previews = [];
  const track = new EventTarget();
  let socket, contexts = 0;
  Object.assign(track, { readyState: "live", stop() { this.readyState = "ended"; } });
  const stream = { getAudioTracks: () => [track], getTracks: () => [track] };
  const node = { connect(next) { return next; }, disconnect() {} };
  globalThis.window = globalThis;
  globalThis.location = { href: "http://localhost/" };
  navigator.mediaDevices = { getUserMedia: async () => stream };
  globalThis.WebSocket = class {
    static OPEN = 1;
    readyState = 1;
    bufferedAmount = 0;
    constructor() { assert.equal(socket, undefined); socket = this; }
    send(data) { sent.push(typeof data === "string" ? JSON.parse(data) : data); }
    close() { this.readyState = 3; }
  };
  globalThis.AudioWorkletNode = class {
    constructor() {
      Object.assign(this, node);
      this.port = { close() {} };
      ports.push(this.port);
      queueMicrotask(() => this.port.onmessage({ data: { ready: true } }));
    }
  };
  globalThis.AudioContext = class {
    constructor() { contexts++; }
    sampleRate = 16000;
    currentTime = 0;
    state = "running";
    audioWorklet = { async addModule() {} };
    async resume() {}
    async close() { contexts--; }
    createMediaStreamSource() { return node; }
    createGain() { return { ...node, gain: {} }; }
    createBuffer() { return { duration: 1, getChannelData: () => new Float32Array(1600) }; }
    createBufferSource() {
      const source = { ...node, start() {}, stop() { this.stopped = true; } };
      sources.push(source);
      return source;
    }
  };
  const client = realtime({ continuous, status() {}, update(card) { if (card.reply) previews.push(card.reply); }, complete: e => results.push(e) });
  t.after(() => {
    client.cancel();
    assert.equal(contexts, 0);
    assert.equal(track.readyState, "ended");
    assert.equal(results.length, 1);
  });
  const event = (type, turn = 1, text = "") =>
    socket.onmessage({ data: JSON.stringify({ type, turn, text }) });
  async function speak() {
    await event("ready");
    await event("started");
    await event("started");
    assert.equal(ports.length, 1);
    const upload = () => ports[0].onmessage({ data: { block: new Float32Array(1600) } });
    upload();
    await event("endpoint");
    upload();
    await event("final", 1, "hello");
    for (const part of ["o", "k"]) {
      await event("reply_delta", 1, part);
      await socket.onmessage({ data: packet(new Float32Array(1600), 16000, 1) });
    }
    await event("reply", 1, "ok");
    upload();
    assert.equal(sent.length, 2);
    assert.ok(sent[1] instanceof ArrayBuffer);
  }
  return { client, event, speak, sent, sources, ports, track, results, socket, previews };
}

test("continuous waits for every source and done, ignores duplicates and stale uploads", async t => {
  const { event, speak, sources, sent, ports } = browser(t);
  await speak();
  const drain = event("audio_end");
  await event("audio_end");
  sources[1].onended();
  await event("done");
  assert.equal(sent.length, 2);
  sources[0].onended();
  await drain;
  assert.deepEqual(sent.slice(2), [{ type: "played", turn: 1 }]);
  await event("done");
  await event("done");
  await event("started", 2);
  ports[0].onmessage({ data: { block: new Float32Array(1600) } });
  assert.equal(ports.length, 2);
  assert.deepEqual(sent.slice(3), [{ type: "start", stream: true, turn: 2 }]);
  await event("endpoint", 2);
  await event("final", 2);
  await event("done", 2);
  assert.deepEqual(sent.at(-1), { type: "start", stream: true, turn: 3 });
});

for (const reason of ["stop", "disconnect", "device loss"]) {
  test(reason + " during drain prevents acknowledgement and restart", async t => {
    const { event, speak, client, socket, track, sent, results } = browser(t);
    await speak();
    const drain = event("audio_end");
    if (reason === "stop") client.cancel();
    if (reason === "disconnect") socket.onclose();
    if (reason === "device loss") track.dispatchEvent(new Event("ended"));
    await drain;
    await event("done");
    assert.equal(results.length, 1);
    assert.equal(sent.filter(m => m.type === "start" || m.type === "played").length, 1);
  });
}

test("explicit realtime completes after one silent turn", async t => {
  const { event, sent, results } = browser(t, false);
  for (const type of ["ready", "started", "endpoint", "final", "done"]) await event(type);
  assert.deepEqual(results, ["No speech detected"]);
  assert.deepEqual(sent, [{ type: "start", stream: true, turn: 1 }]);
});

test("partial streaming failure stops playback and ignores stale text and audio", async t => {
  const { event, previews, sources, socket, sent, results } = browser(t);
  for (const type of ["ready", "started", "endpoint"]) await event(type);
  await event("final", 1, "hello");
  await event("reply_delta", 1, "สวัสดี");
  await socket.onmessage({ data: packet(new Float32Array(1600), 16000, 1) });
  await event("reply_delta", 1, "ครับ");
  await event("error");
  await event("reply_delta", 1, "late");
  await socket.onmessage({ data: packet(new Float32Array(1600), 16000, 1) });
  assert.deepEqual(previews, ["สวัสดี", "สวัสดีครับ"]);
  assert.equal(sources.length, 1);
  assert.equal(sources[0].stopped, true);
  assert.equal(results.length, 1);
  assert.equal(sent.some(m => m.type === "played"), false);
});
