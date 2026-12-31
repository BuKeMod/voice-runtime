export class VoiceTurn {
  #active = null;
  #nextId = 0;

  constructor({ capture, transcribe, reply, synthesize, play, state, update, readinessDelayMs = 1500, now = () => performance.now() }) {
    Object.assign(this, { capture, transcribe, reply, synthesize, play, state, update, readinessDelayMs, now });
  }

  press(key) {
    if (this.#active) return false;
    const turn = {
      key,
      id: ++this.#nextId,
      abort: new AbortController(),
      phase: "opening",
      times: {},
    };
    this.#active = turn;
    this.state("opening");
    void this.#open(turn);
    return true;
  }

  async #open(turn) {
    try {
      turn.recording = await this.capture(turn.abort.signal, () => {
        if (this.#active === turn) this.release(turn.key);
      });
      turn.abort.signal.throwIfAborted();
      turn.phase = "recording";
      // Delay only the cue. The live buffer already belongs to this press.
      if (this.readinessDelayMs > 0) {
        this.state("preparing");
        turn.cue = setTimeout(() => this.state("recording"), this.readinessDelayMs);
      } else {
        this.state("recording");
      }
    } catch (error) {
      this.#complete(turn, turn.abort.signal.aborted ? null : error);
    }
  }

  release(key) {
    const turn = this.#active;
    if (!turn || turn.key !== key) return;
    if (turn.phase === "opening") {
      this.cancelRecording();
    } else if (turn.phase === "recording") {
      clearTimeout(turn.cue);
      turn.phase = "processing";
      this.state("encoding");
      void this.#process(turn);
    }
  }

  cancelRecording(key) {
    const turn = this.#active;
    if (!turn || (key !== undefined && turn.key !== key)) return;
    if (turn.phase === "opening") {
      turn.phase = "closing";
      turn.abort.abort();
      this.state("closing");
    } else if (turn.phase === "recording") {
      clearTimeout(turn.cue);
      turn.abort.abort();
      this.#complete(turn, null);
    }
  }

  cancel() {
    const turn = this.#active;
    if (!turn) return;
    if (turn.phase === "processing") {
      turn.abort.abort();
    } else {
      this.cancelRecording();
    }
  }

  async #process(turn) {
    const signal = turn.abort.signal;
    try {
      const wav = await turn.recording.finish();
      signal.throwIfAborted();
      await this.#measure(turn, "transcribe", async () => {
        turn.transcript = await this.transcribe(wav, signal);
        if (!turn.transcript.trim()) throw new Error("No speech was recognized");
      });
      await this.#measure(turn, "reply", async () => {
        turn.reply = await this.reply(turn.transcript, signal);
      });
      let speech;
      await this.#measure(turn, "synthesize", async () => {
        speech = await this.synthesize(turn.reply, signal);
      });
      this.state("playing");
      await this.play(speech, signal, blocked => {
        this.state(blocked ? "playback-blocked" : "playing");
      });
      this.#complete(turn, null);
    } catch (error) {
      this.#complete(turn, signal.aborted ? null : error);
    }
  }

  async #measure(turn, stage, task) {
    turn.abort.signal.throwIfAborted();
    this.state(stage);
    const start = this.now();
    try {
      await task();
      turn.abort.signal.throwIfAborted();
    } finally {
      turn.times[stage] = this.now() - start;
      if (!turn.abort.signal.aborted) {
        this.update({ id: turn.id, transcript: turn.transcript, reply: turn.reply, times: { ...turn.times } });
      }
    }
  }

  #complete(turn, error) {
    turn.recording?.cancel();
    this.#active = null;
    this.state(error ? "error" : "ready", error?.message);
  }
}
