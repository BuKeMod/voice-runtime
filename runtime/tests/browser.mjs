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
