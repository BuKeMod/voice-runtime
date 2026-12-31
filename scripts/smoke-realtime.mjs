import assert from "node:assert/strict";
import fs from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";
import { packet } from "../runtime/web/realtime.mjs";

const [base, fixture, expected, mode] = process.argv.slice(2);
const bytes = fs.readFileSync(fixture);
const samples = new Float32Array(bytes.buffer, bytes.byteOffset, bytes.length / 4);
const url = base.replace(/^http/, "ws") + "/v1/realtime";
const socket = new WebSocket(url);
socket.binaryType = "arraybuffer";
const queue = [];
const waiters = [];
socket.onmessage = ({data}) => {
  const msg = typeof data === "string" ? JSON.parse(data) : data;
  const next = waiters.shift();
  if (next) next(msg);
  else queue.push(msg);
};
const receive = () => queue.length ? queue.shift() : new Promise(resolve => waiters.push(resolve));
let turn = 0;
function send(type) { socket.send(JSON.stringify({ type, turn })); }
async function expect(type) {
  const msg = await receive();
  assert.equal(msg.type, type, JSON.stringify(msg));
  if (turn) assert.equal(msg.turn, turn);
  return msg;
}
async function start() {
  turn++;
  if (mode === "stream") socket.send(JSON.stringify({ type: "start", turn, stream: true }));
  else send("start");
  await expect("started");
}
const silence = new Float32Array(1600);
const upload = block => socket.send(packet(block, 16000, turn));

await expect("ready");
await start();
upload(silence);
send("cancel");
await expect("cancelled");
upload(silence); // Stale audio must not contaminate the next turn.
await start();
for (let i = 0; i < 5; i++) upload(silence);
send("finish");
await expect("endpoint");
assert.equal((await expect("final")).text, "");
await expect("done");

await start();
const startTime = performance.now();
const elapsed = () => Math.round(performance.now() - startTime);
const timing = { maxSendLagMs: 0 };
let stopped = false;
async function pace() {
  for (let i = 0; i < samples.length + 48000 && !stopped; i += 1600) {
    const due = i / 16;
    await sleep(Math.max(0, due - elapsed()));
    if (stopped) break;
    const block = new Float32Array(1600);
    block.set(samples.subarray(i, i + 1600));
    upload(block);
    timing.maxSendLagMs = Math.max(timing.maxSendLagMs, elapsed() - due);
  }
}
const pacing = pace();
const concurrent = (async () => {
  const form = new FormData();
  const { encodeWav } = await import("../runtime/web/wav.mjs");
  form.set("model", "tinyasr-th-lo");
  form.set("file", new Blob([encodeWav(samples, 16000)], {type:"audio/wav"}), "speech.wav");
  const response = await fetch(base + "/v1/audio/transcriptions", {method:"POST", body:form});
  assert.equal((await response.json()).text, expected);
})();
for (;;) {
  const msg = await receive();
  assert.equal(msg.turn, turn);
  if (msg.type === "endpoint") {
    assert.ok(msg.maxQueueMs >= 0);
    timing.maxQueueMs = msg.maxQueueMs;
    break;
  }
  assert.equal(msg.type, "partial");
  if (msg.text) timing.firstPartialMs ??= elapsed();
}
stopped = true;
const endpoint = elapsed();
timing.endpointFromFixtureEndMs = endpoint - Math.round(samples.length / 16);
assert.ok(timing.firstPartialMs < endpoint);
send("finish"); // Race a manual finish against automatic endpoint.
assert.equal((await expect("final")).text, expected);
timing.finalAfterEndpointMs = elapsed() - endpoint;
if (!mode) assert.equal((await expect("reply")).text, "ได้รับข้อความแล้วครับ");
let preview = "", complete = false, phrases = 0;
let chunks = 0, audible = false;
for (;;) {
  const data = await receive();
  if (data.type === "audio_end") break;
  if (mode && data.type === "reply_delta") {
    assert.equal(data.turn, turn);
    preview += data.text;
    phrases++;
    continue;
  }
  if (mode && data.type === "reply") {
    assert.equal(data.text, preview);
    assert.equal(phrases, 2);
    complete = true;
    continue;
  }
  if (mode) assert.ok(phrases && !complete);
  assert.ok(data instanceof ArrayBuffer);
  timing.firstAudioMs ??= elapsed();
  assert.equal(new DataView(data).getUint32(0, true), turn);
  audible ||= new Int16Array(data, 4).some(x => x !== 0);
  chunks++;
}
assert.ok(chunks > 1 && audible);
if (mode) assert.ok(complete);
send("played");
await expect("done");
await Promise.all([pacing, concurrent]);
await start();
socket.close();
const closed = await new Promise(resolve => { socket.onclose = resolve; });
assert.ok(closed.wasClean);
console.log("Realtime Thai fixture", { chunks, ...timing });
