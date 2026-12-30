import { captureMicrophone } from "./capture.mjs";
import { VoiceTurn } from "./turn.mjs";

const talk = document.querySelector("#talk");
const talkLabel = document.querySelector("#talk-label");
const status = document.querySelector("#status");
const empty = document.querySelector("#empty");
const turns = document.querySelector("#turns");
const audio = document.querySelector("#audio");
const playback = document.querySelector("#playback");
const skip = document.querySelector("#skip");

const states = {
  ready: "Ready",
  opening: "Opening microphone…",
  closing: "Waiting for the microphone prompt to close…",
  recording: "Recording…",
  encoding: "Preparing audio…",
  transcribe: "Transcribing…",
  reply: "Preparing reply…",
  synthesize: "Synthesizing speech…",
  playing: "Playing reply…",
  "playback-blocked": "Press Play to hear the reply, or skip audio.",
};

function setState(phase, error) {
  const recording = phase === "recording";
  const idle = phase === "ready" || phase === "error";
  talk.setAttribute("aria-pressed", String(recording));
  talk.setAttribute("aria-disabled", String(!idle && !recording && phase !== "opening"));
  talkLabel.textContent = recording ? "Release to send" : "Hold to talk";
  status.dataset.state = phase;
  status.dataset.error = String(phase === "error");
  status.textContent = error || states[phase];
}

function element(tag, className, text) {
  const result = document.createElement(tag);
  if (className) result.className = className;
  if (text) result.textContent = text;
  return result;
}

let latest;
function renderTurn(turn) {
  if (!latest || latest.id !== turn.id) {
    const card = element("article", "turn");
    const transcript = element("p", "utterance");
    const reply = element("p", "utterance");
    const speeds = element("ul", "timings");
    transcript.lang = reply.lang = "th";
    card.append(element("p", "speaker", "You"), transcript, element("p", "speaker", "Assistant"), reply, speeds);
    latest = { id: turn.id, transcript, reply, speeds };
    empty.hidden = true;
    turns.prepend(card);
    if (turns.childElementCount > 12) turns.lastElementChild.remove();
  }
  latest.transcript.textContent = turn.transcript || "—";
  latest.reply.textContent = turn.reply || "—";
  const names = { transcribe: "Transcription", reply: "Reply", synthesize: "Speech" };
  latest.speeds.replaceChildren(...Object.entries(turn.times).map(([stage, ms]) =>
    element("li", "", `${names[stage]} ${Math.round(ms)} ms`)
  ));
}

async function post(path, body, signal, json = true) {
  const response = await fetch(path, {
    method: "POST",
    cache: "no-store",
    signal,
    headers: json ? { "Content-Type": "application/json" } : undefined,
    body: json ? JSON.stringify(body) : body,
  });
  if (!response.ok) {
    const payload = await response.json().catch(() => null);
    throw new Error(payload?.error?.message || `Request failed (${response.status})`);
  }
  return response;
}

async function transcribe(wav, signal) {
  const form = new FormData();
  form.append("model", "tinyasr-th-lo");
  form.append("language", "th");
  form.append("file", wav, "recording.wav");
  return (await (await post("/v1/audio/transcriptions", form, signal, false)).json()).text;
}

async function reply(transcript, signal) {
  const response = await post("/v1/assistant/reply", { transcript }, signal);
  return (await response.json()).text;
}

async function synthesize(input, signal) {
  const response = await post("/v1/audio/speech", {
    model: "capy-nano-tts", voice: "clean_male", response_format: "wav", input,
  }, signal);
  return response.blob();
}

async function play(blob, signal, playbackState) {
  signal.throwIfAborted();
  const url = URL.createObjectURL(blob);
  const listeners = new AbortController();
  try {
    playback.hidden = false;
    audio.src = url;
    await new Promise((resolve, reject) => {
      const options = { signal: listeners.signal };
      audio.addEventListener("ended", () => resolve(), options);
      audio.addEventListener("playing", () => playbackState(false), options);
      audio.addEventListener("error", () => reject(new Error("Unable to play the assistant reply")), options);
      skip.addEventListener("click", () => resolve(), options);
      signal.addEventListener("abort", () => reject(signal.reason), options);
      audio.play().catch(error => {
        if (listeners.signal.aborted) return;
        if (error.name === "NotAllowedError") playbackState(true);
        else reject(error);
      });
    });
  } finally {
    listeners.abort();
    audio.pause();
    audio.removeAttribute("src");
    audio.load();
    playback.hidden = true;
    URL.revokeObjectURL(url);
  }
}

const turn = new VoiceTurn({
  capture: captureMicrophone, transcribe, reply, synthesize, play,
  state: setState, update: renderTurn,
});
setState("ready");

function pointerKey(event) { return `pointer:${event.pointerId}`; }
talk.addEventListener("pointerdown", event => {
  if (!event.isPrimary || event.button !== 0) return;
  event.preventDefault();
  talk.focus({ preventScroll: true });
  if (turn.press(pointerKey(event))) talk.setPointerCapture(event.pointerId);
});
window.addEventListener("pointerup", event => turn.release(pointerKey(event)));
window.addEventListener("pointercancel", event => turn.cancelRecording(pointerKey(event)));
talk.addEventListener("lostpointercapture", event => turn.cancelRecording(pointerKey(event)));

function isTalkKey(key) { return key === " " || key === "Enter"; }
talk.addEventListener("keydown", event => {
  if (!isTalkKey(event.key)) return;
  event.preventDefault();
  if (!event.repeat) turn.press(`key:${event.key}`);
});
window.addEventListener("keyup", event => {
  if (isTalkKey(event.key)) turn.release(`key:${event.key}`);
});
window.addEventListener("blur", () => turn.cancelRecording());
document.addEventListener("visibilitychange", () => {
  if (document.hidden) turn.cancelRecording();
});
window.addEventListener("pagehide", () => turn.cancel());
