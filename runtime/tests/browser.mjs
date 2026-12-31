import assert from "node:assert/strict";
import { setImmediate } from "node:timers/promises";
import { test } from "node:test";

import { VoiceTurn } from "../web/turn.mjs";
import { encodeWav } from "../web/wav.mjs";

function deferred() {
  let resolve;
  const promise = new Promise(done => { resolve = done; });
  return { promise, resolve };
}

test("converts a 48 kHz waveform to little-endian mono PCM WAV", () => {
  const buffer = encodeWav(new Float32Array([-1, -1, -1, 0, 0, 0, 1.5, 1.5, 1.5]), 48000);
  const wav = new DataView(buffer);
  assert.equal(new TextDecoder().decode(buffer.slice(0, 4)), "RIFF");
  assert.equal(wav.getUint32(4, true), 42);
  assert.equal(wav.getUint16(20, true), 1);
  assert.equal(wav.getUint16(22, true), 1);
  assert.equal(wav.getUint32(24, true), 16000);
  assert.equal(wav.getUint16(34, true), 16);
  assert.equal(wav.getUint32(40, true), 6);
  assert.deepEqual([44, 46, 48].map(offset => wav.getInt16(offset, true)), [-32768, 0, 32767]);
});

test("handles 44.1 kHz input without adding samples and rejects empty audio", () => {
  const buffer = encodeWav(new Float32Array(44100).fill(0.5), 44100);
  const wav = new DataView(buffer);
  assert.equal(wav.getUint32(40, true), 32000);
  assert.equal(wav.getInt16(44, true), 16384);
  assert.equal(wav.getInt16(buffer.byteLength - 2, true), 16384);
  assert.throws(() => encodeWav(new Float32Array(), 48000), /No microphone audio/);
});

function stub(overrides = {}) {
  let tick = 0;
  const states = [];
  const turns = [];
  const controller = new VoiceTurn({
    readinessDelayMs: 0,
    capture: async () => ({ finish: async () => new Blob(["WAV"]), cancel() {} }),
    transcribe: async () => "สวัสดี",
    reply: async () => "สวัสดีครับ",
    synthesize: async () => new Blob(["reply"]),
    play: async () => {},
    state: (name, detail) => states.push({ name, detail }),
    update: turn => turns.push(turn),
    now: () => ++tick,
    ...overrides,
  });
  return { controller, states, turns };
}

test("releasing while permission is pending discards the late stream", async () => {
  const permission = deferred();
  let signal;
  let cancelled = 0;
  const { controller, states } = stub({
    capture: active => { signal = active; return permission.promise; },
    transcribe: async () => assert.fail("released recording was submitted"),
  });
  assert.ok(controller.press("pointer"));
  controller.release("pointer");
  assert.equal(signal.aborted, true);
  assert.equal(controller.press("keyboard"), false);
  permission.resolve({ finish: async () => assert.fail("released recording was finalized"), cancel: () => cancelled++ });
  await setImmediate();
  assert.equal(cancelled, 1);
  assert.equal(states.at(-1).name, "ready");
});

test("serializes the turn and keeps the microphone blocked during playback", async () => {
  const transcription = deferred();
  const playing = deferred();
  const calls = [];
  const { controller, states, turns } = stub({
    capture: async () => {
      calls.push("capture");
      return { finish: async () => { calls.push("stop mic"); return new Blob(); }, cancel() {} };
    },
    transcribe: () => { calls.push("stt"); return transcription.promise; },
    reply: async text => { calls.push(text); return "สวัสดีครับ"; },
    synthesize: async text => { calls.push(text); return new Blob(); },
    play: async (_audio, _signal, state) => {
      calls.push("play");
      state(true);
      await playing.promise;
    },
  });
  assert.ok(controller.press("p"));
  assert.equal(controller.press("k"), false);
  await setImmediate();
  controller.release("k");
  assert.equal(states.at(-1).name, "recording");
  controller.release("p");
  await setImmediate();
  assert.equal(controller.press("k"), false);
  transcription.resolve("สวัสดี");
  await setImmediate();
  assert.equal(states.at(-1).name, "playback-blocked");
  assert.equal(controller.press("k"), false);
  assert.deepEqual(calls, ["capture", "stop mic", "stt", "สวัสดี", "สวัสดีครับ", "play"]);
  assert.deepEqual(turns.at(-1).times, { transcribe: 1, reply: 1, synthesize: 1 });
  playing.resolve();
  await setImmediate();
  assert.equal(states.at(-1).name, "ready");
});

test("surfaces a failed stage and allows a subsequent turn", async () => {
  const denied = deferred();
  const { controller, states, turns } = stub({
    transcribe: () => denied.promise,
    synthesize: async () => assert.fail("synthesis ran after an empty transcript"),
  });
  assert.ok(controller.press("p"));
  await setImmediate();
  controller.release("p");
  denied.resolve(" ");
  await setImmediate();
  assert.equal(states.at(-1).name, "error");
  assert.match(states.at(-1).detail, /No speech/);
  assert.deepEqual(turns.at(-1).times, { transcribe: 1 });
  assert.ok(controller.press("p"));
  controller.cancelRecording();
  await setImmediate();
  assert.equal(states.at(-1).name, "ready");
});

test("recording waits for input and preserves the first and last captured blocks", async t => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { captureMicrophone, openMicrophone } = await import("../web/capture.mjs");
  let processor, Capture;
  let stopped = false;
  let connected = false;
  const graph = {
    disconnect() { connected = false; },
    connect(next) { connected = true; return next; },
    gain: {},
  };
  const globals = {
    window: globalThis,
    AudioWorkletProcessor: class { port = {}; },
    registerProcessor: (_, type) => { Capture = type; },
    AudioContext: class {
      sampleRate = 48000;
      async resume() {}
      async close() {}
      audioWorklet = { addModule: async () => {} };
      createGain() { return graph; }
      createMediaStreamSource() { return graph; }
    },
    AudioWorkletNode: class {
      constructor(_, name, options) {
        processor = new Capture(options);
        processor.port.postMessage = data => this.port.onmessage({ data });
      }
      port = { postMessage: () => processor.port.onmessage(), close() {} };
      connect(next) { return next; }
      disconnect() {}
    },
  };
  for (const [key, value] of Object.entries(globals)) {
    globalThis[key] = value;
    t.after(() => { delete globalThis[key]; });
  }
  const track = Object.assign(new EventTarget(), {
    muted: true, readyState: "live", stop() { stopped = true; },
  });
  let opens = 0;
  navigator.mediaDevices = { getUserMedia: async () => {
    opens++;
    return { getTracks: () => [track], getAudioTracks: () => [track] };
  } };
  t.after(() => { delete navigator.mediaDevices; });
  await import("../web/pcm-worklet.mjs");
  let wav, stats;
  const { controller, states } = stub({
    readinessDelayMs: undefined,
    capture: (signal, limit) => captureMicrophone(signal, limit, data => { stats = data; }),
    transcribe: async blob => { wav = blob; return ""; },
  });
  controller.press("p");
  await setImmediate();
  processor?.process([[]]);
  processor?.process([[new Float32Array(128)]]);
  await setImmediate();
  assert.equal(states.at(-1).name, "opening");
  controller.release("p");
  await setImmediate();
  assert.equal(states.at(-1).name, "ready");
  assert.ok(stopped);
  assert.equal(stats, undefined);

  stopped = false;
  track.muted = false;
  controller.press("p");
  await setImmediate();
  t.mock.timers.tick(2000);
  assert.equal(states.at(-1).name, "opening");
  processor.process([[new Float32Array(6).fill(0.5)]]);
  await setImmediate();
  t.mock.timers.tick(1499);
  assert.equal(states.at(-1).name, "preparing");
  t.mock.timers.tick(1);
  assert.equal(states.at(-1).name, "recording");
  processor.process([[new Float32Array(6).fill(-0.5)]]);
  controller.release("p");
  await setImmediate();
  assert.ok(stopped);
  assert.deepEqual(stats, { session: false, leadingZeroMs: 0, sampleCount: 12, sampleRate: 48000, durationMs: 0.25, rms: 0.5, peak: 0.5 });
  const view = new DataView(await wav.arrayBuffer());
  assert.equal(view.byteLength, 52);
  assert.equal(view.getInt16(44, true), 16384);
  assert.equal(view.getInt16(50, true), -16384);
  assert.match(states.at(-1).detail, /No speech/);

  // A session owns only the device. Each press creates its own graph and buffer.
  stopped = false;
  const session = new AbortController();
  const stream = await openMicrophone(session.signal);
  assert.equal(connected, false);
  track.muted = true;
  for (const level of [0, 0.25]) {
    const previous = processor;
    const pending = captureMicrophone(new AbortController().signal, assert.fail,
      data => { stats = data; }, stream);
    await setImmediate();
    if (track.muted) {
      assert.equal(processor, previous);
      track.muted = false;
      track.dispatchEvent(new Event("unmute"));
      await setImmediate();
    }
    assert.notEqual(processor, previous);
    assert.ok(connected);
    processor.process([[new Float32Array(48).fill(level)]]);
    const recording = await pending;
    const blob = await recording.finish();
    assert.equal(connected, false);
    assert.equal(stopped, false);
    assert.equal(processor.process([[new Float32Array(48).fill(1)]]), false);
    assert.equal(blob.size, 44 + 16 * 2);
    assert.equal(stats.session, true);
    assert.equal(stats.leadingZeroMs, level ? 0 : 1);
    assert.equal(stats.rms, level);
  }
  assert.equal(opens, 3);
  session.abort();
  assert.ok(stopped);
});

test("disabling a session stops a late permission grant", async t => {
  const { openMicrophone } = await import("../web/capture.mjs");
  const permission = deferred();
  navigator.mediaDevices = { getUserMedia: () => permission.promise };
  t.after(() => { delete navigator.mediaDevices; });
  const session = new AbortController();
  const pending = openMicrophone(session.signal);
  session.abort();
  let stopped = false;
  permission.resolve({ getTracks: () => [{ stop() { stopped = true; } }] });
  await assert.rejects(pending, { name: "AbortError" });
  assert.ok(stopped);
});

test("session UI releases the microphone on disable, hide, device loss and page exit", async t => {
  const controls = new Map();
  const document = Object.assign(new EventTarget(), {
    querySelector(selector) {
      const control = Object.assign(new EventTarget(), { dataset: {}, setAttribute() {} });
      controls.set(selector, control);
      return control;
    },
  });
  const window = new EventTarget();
  Object.assign(globalThis, { document, window, location: { search: "" } });
  t.after(() => {
    delete globalThis.document;
    delete globalThis.window;
    delete globalThis.location;
    delete navigator.mediaDevices;
  });
  let track, stops = 0;
  navigator.mediaDevices = { getUserMedia: async () => {
    track = Object.assign(new EventTarget(), {
      readyState: "live", muted: true, stop() { stops++; },
    });
    return { getTracks: () => [track], getAudioTracks: () => [track] };
  } };
  await import("../web/assistant.mjs");
  const session = controls.get("#session");
  const talk = controls.get("#talk");
  assert.equal(session.checked, false);
  assert.equal(track, undefined);
  for (const action of ["disable", "ended", "hide", "pagehide"]) {
    document.hidden = false;
    session.checked = true;
    session.dispatchEvent(new Event("change"));
    await setImmediate();
    assert.ok(talk.disabled);
    track.muted = false;
    track.dispatchEvent(new Event("unmute"));
    assert.equal(talk.disabled, false);
    if (action === "disable") {
      session.checked = false;
      session.dispatchEvent(new Event("change"));
    } else if (action === "ended") {
      track.dispatchEvent(new Event("ended"));
    } else if (action === "hide") {
      document.hidden = true;
      document.dispatchEvent(new Event("visibilitychange"));
    } else {
      window.dispatchEvent(new Event("pagehide"));
    }
    assert.equal(session.checked, false);
  }
  assert.equal(stops, 4);

  // A permission grant after hiding must release the stream without starting.
  let grant, socket, closed = 0;
  location.href = "http://localhost/";
  navigator.mediaDevices.getUserMedia = () => new Promise(resolve => { grant = resolve; });
  globalThis.AudioContext = class {
    async resume() {}
    async close() { closed++; }
  };
  t.after(() => { delete globalThis.AudioContext; });
  t.mock.method(globalThis, "WebSocket", function () {
    socket = { close() { closed++; }, send: assert.fail };
    return socket;
  });
  const continuous = controls.get("#continuous");
  continuous.dispatchEvent(new Event("click"));
  assert.ok(talk.disabled && continuous.disabled && controls.get("#live").disabled);
  assert.equal(controls.get("#cancel-live").textContent, "Stop conversation");
  const opening = socket.onmessage({ data: '{"type":"ready"}' });
  document.hidden = true;
  document.dispatchEvent(new Event("visibilitychange"));
  grant({ getTracks: () => [track] });
  await opening;
  assert.equal(stops, 5);
  assert.equal(closed, 2);
  assert.equal(continuous.disabled, false);
  assert.equal(controls.get("#cancel-live").hidden, true);
});

test("release sends buffered audio during Preparing, while cancellation discards it", async t => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  let submitted = 0, aborted = 0;
  const { controller, states } = stub({
    readinessDelayMs: 250,
    capture: async signal => {
      signal.addEventListener("abort", () => aborted++);
      return { finish: async () => new Blob(["early"]), cancel() {} };
    },
    transcribe: async wav => {
      submitted++;
      assert.equal(await wav.text(), "early");
      return "speech";
    },
  });
  controller.press("p");
  await setImmediate();
  assert.equal(states.at(-1).name, "preparing");
  controller.release("p");
  await setImmediate();
  assert.equal(states.at(-1).name, "ready");
  controller.press("p");
  await setImmediate();
  controller.cancelRecording();
  assert.equal(aborted, 1);
  assert.equal(submitted, 1);
  t.mock.timers.tick(500);
  assert.equal(states.at(-1).name, "ready");
  assert.ok(!states.some(state => state.name === "recording"));
  controller.press("p");
  await setImmediate();
  t.mock.timers.tick(250);
  assert.equal(states.at(-1).name, "recording");
  controller.cancel();
});
