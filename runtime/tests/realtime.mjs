import assert from "node:assert/strict";
import test from "node:test";
import { packet, Playback } from "../web/realtime.mjs";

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
