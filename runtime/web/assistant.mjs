import { realtime } from "./realtime.mjs";
import { MAX_RECORDING_SECONDS } from "./wav.mjs";
import { captureMicrophone, openMicrophone } from "./capture.mjs";
import { VoiceTurn } from "./turn.mjs";

const continuous = document.querySelector("#continuous");
const live = document.querySelector("#live");
const cancelLive = document.querySelector("#cancel-live");
let active;
const session = document.querySelector("#session");
const sessionStatus = document.querySelector("#session-status");
let sessionController;
let sessionStream;
const talk = document.querySelector("#talk");
const talkLabel = document.querySelector("#talk-label");
const status = document.querySelector("#status");
const empty = document.querySelector("#empty");
const turns = document.querySelector("#turns");
const audio = document.querySelector("#audio");
const playback = document.querySelector("#playback");
const skip = document.querySelector("#skip");
const options = new URLSearchParams(location.search);
const delay = options.get("readinessDelayMs");
const diagnose = options.get("diagnostics") === "1"
  ? stats => console.info("Voice diagnostics", stats) : undefined;

const states = {
  ready: "Ready",
  opening: "Opening microphone…",
  preparing: "Preparing…",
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
  const recording = phase === "recording" || phase === "preparing";
  const idle = phase === "ready" || phase === "error";
  continuous.disabled = live.disabled = !idle || talk.disabled;
  session.disabled = !session.checked && !idle;
  talk.setAttribute("aria-pressed", String(recording));
  talk.setAttribute("aria-disabled", String(!idle && !recording && phase !== "opening"));
  talkLabel.textContent = phase === "preparing" ? "Preparing…" : recording ? "Release to send" : "Hold to talk";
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
  try {
    const response = await post("/v1/audio/transcriptions", form, signal, false);
    const { text } = await response.json();
    diagnose?.({ stt: text.trim() ? "recognized" : "empty" });
    return text;
  } catch (error) {
    diagnose?.({ stt: signal.aborted ? "aborted" : "error" });
    throw error;
  }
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
  readinessDelayMs: /^\d+$/.test(delay) && Number(delay) < MAX_RECORDING_SECONDS * 1000 ? Number(delay) : undefined,
  capture: (signal, onLimit) => captureMicrophone(signal, onLimit, diagnose, sessionStream),
  transcribe, reply, synthesize, play,
  state: setState, update: renderTurn,
});
setState("ready");

function disableSession(message = "") {
  active?.cancel();
  if (sessionController) turn.cancelRecording();
  sessionController?.abort();
  sessionController = sessionStream = undefined;
  session.checked = false;
  session.disabled = !["ready", "error"].includes(status.dataset.state);
  sessionStatus.textContent = message;
  talk.disabled = false;
  continuous.disabled = live.disabled = session.disabled;
}

session.checked = false;
session.addEventListener("change", async () => {
  if (!session.checked) return disableSession();
  sessionController = new AbortController();
  const { signal } = sessionController;
  continuous.disabled = live.disabled = talk.disabled = true;
  sessionStatus.textContent = "Opening microphone…";
  try {
    const stream = await openMicrophone(signal);
    signal.throwIfAborted();
    sessionStream = stream;
    const track = stream.getAudioTracks()[0];
    if (track.readyState !== "live") throw new Error("Microphone disconnected");
    track.addEventListener("ended", () => disableSession("Microphone disconnected"), { signal });
    function update() {
      if (track.muted) turn.cancelRecording();
      if (!active) {
        talk.disabled = track.muted;
        continuous.disabled = live.disabled = track.muted || !["ready", "error"].includes(status.dataset.state);
      }
      sessionStatus.textContent = track.muted ? "Microphone muted" :
        "Microphone on. Wait for the device indicator before the first turn. Uncheck to turn off.";
    }
    track.addEventListener("mute", update, { signal });
    track.addEventListener("unmute", update, { signal });
    update();
  } catch (error) {
    if (!signal.aborted) disableSession(error.message);
  }
});

live.addEventListener("click", () => active ? active.finish() : startRealtime(false));
continuous.addEventListener("click", () => startRealtime(true));

function startRealtime(repeat) {
  if (active || document.hidden) return;
  cancelLive.textContent = repeat ? "Stop conversation" : "Cancel realtime";
  talk.disabled = session.disabled = continuous.disabled = live.disabled = true;
  cancelLive.hidden = false;
  status.dataset.error = "false";
  status.textContent = "Connecting…";
  function complete(error) {
    active = null;
    live.textContent = "Start realtime";
    cancelLive.hidden = true;
    talk.disabled = Boolean(sessionStream?.getAudioTracks()[0]?.muted);
    setState(error ? "error" : "ready", error);
  }
  try {
    active = realtime({
      continuous: repeat, stream: sessionStream, delay: turn.readinessDelayMs, update: renderTurn, complete,
      status(message, listening) {
        status.textContent = message;
        live.textContent = listening ? "Finish turn" : "Start realtime";
        live.disabled = !listening;
      },
    });
  } catch (e) { complete(e.message); }
}
cancelLive.addEventListener("click", () => active?.cancel());

function pointerKey(event) { return `pointer:${event.pointerId}`; }
talk.addEventListener("pointerdown", event => {
  if (talk.disabled || !event.isPrimary || event.button !== 0) return;
  event.preventDefault();
  talk.focus({ preventScroll: true });
  if (turn.press(pointerKey(event))) talk.setPointerCapture(event.pointerId);
});
window.addEventListener("pointerup", event => turn.release(pointerKey(event)));
window.addEventListener("pointercancel", event => turn.cancelRecording(pointerKey(event)));
talk.addEventListener("lostpointercapture", event => turn.cancelRecording(pointerKey(event)));

function isTalkKey(key) { return key === " " || key === "Enter"; }
talk.addEventListener("keydown", event => {
  if (talk.disabled || !isTalkKey(event.key)) return;
  event.preventDefault();
  if (!event.repeat) turn.press(`key:${event.key}`);
});
window.addEventListener("keyup", event => {
  if (isTalkKey(event.key)) turn.release(`key:${event.key}`);
});
window.addEventListener("blur", () => turn.cancelRecording());
document.addEventListener("visibilitychange", () => {
  if (document.hidden) {
    turn.cancelRecording();
    disableSession();
  }
});
window.addEventListener("pagehide", () => {
  turn.cancel();
  disableSession();
});
