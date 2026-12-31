# Plan

## Phase 0 decision

Rust is approved as the primary implementation language. See [BENCHMARK.md](BENCHMARK.md) for the original comparison and platform evidence. The prototypes are command-line evidence for local CPU inference. Their shared bridge and raw file formats were chosen to keep the experiment small and reproducible.

## Phase 0.1 cross-platform validation

- Run the existing Rust prototype on native GitHub Actions runners for Linux x86-64, Linux ARM64, macOS ARM64, and Windows x86-64 where available.
- Verify native builds, both model loads, STT, TTS, and runtime library resolution from a relocated package. Record unpacked and archive sizes including required bundled libraries, models, and notices.
- Feed the existing 16 kHz speech fixture in paced 100 ms blocks. Record first meaningful text, queue lag, finalization time, and transcript. Report whether the runner kept pace on this fixture.
- Record completed job outcomes and explicit blockers. The Go comparison remains historical. Phase 1 requires separate approval.

Phase 0.1 is complete. All four GitHub-hosted targets passed build, package, functional and pacing checks on the existing fixture. [CI matrix and platform evidence](BENCHMARK.md#github-actions-matrix)

## Phase 1 Voice Runtime Core

Phase 1 is approved. Build and validate the standalone local HTTP runtime using the pinned Rust prototype engines.

- Expose health, model listing, multipart transcription and JSON speech routes. Document accepted fields, WAV and PCM formats and the API error envelope.
- Load the pinned models and Thai frontend once before serving. Keep the STT and TTS provider interfaces replaceable independently.
- Run inference on one dedicated blocking worker per provider. Bound queued work and incoming request bodies. Enforce request deadlines, structured logs, loopback defaults and graceful shutdown.
- Cover successful and invalid requests, concurrent providers, queue saturation and startup failure with targeted tests. Exercise the real pinned models through the server, and verify native builds and CLI fixture parity on the four Phase 0.1 architectures.

Phase 1 is complete. The native CLI checks, Rust tests and localhost smoke test passed on Linux x86-64, Linux ARM64, macOS ARM64 and Windows x86-64. Later phases require separate approval. [GitHub Actions run](https://github.com/BuKeMod/voice-runtime/actions/runs/52763577625)

## Phase 2 Voice Assistant MVP

Phase 2 is approved after the Phase 1 gate. Serve an embedded, same-origin HTML, CSS and vanilla JavaScript page.

- Capture one push-to-talk turn at a time. Convert audio to 16 kHz mono signed 16-bit PCM WAV, stop the microphone on release or cancellation, and keep it locked while the turn is processing or playing.
- Reuse the existing audio APIs and add a replaceable deterministic mock reply provider. Show the transcript, response, state, errors and stage timings. Keep session data in memory.
- Verify audio conversion, API behavior, queue and turn state, and the model flow using targeted automated tests. Use the [manual checklist](README.md#manual-browser-acceptance-checklist) for physical microphone and audible playback behavior.

- Verify server startup and real-model STT and TTS from both the source tree and an extracted runtime under a CommonJS parent. Include the generated ESM package.json with the Thai G2P assets.

- Require a live, unmuted track and buffered frames before Recording. Allow an explicitly enabled microphone session to reuse the stream, with a fresh recorder per press. Stop the session on disable, device loss, hidden tab or page exit. Never retain or send idle audio.
- Accept intermittent physical capture failures as a known Phase 2 limitation. The root cause remains unresolved even with stream reuse. Temporarily show Preparing for a configurable 1,500 ms after readiness, buffering throughout, before showing Recording.
- Silence should produce no reply or playback. Keep raw audio out of diagnostic logs.

**PASS with Known Limitation.** The project owner accepted intermittent capture failures. Physical input and audible playback passed on macOS ARM64. Three successful turns averaged 209.3 ms of browser-reported processing before the workaround. Its physical effectiveness remains unverified. See [manual and automated results](HANDOFF.md#phase-2--pass-with-known-limitation).

## Phase 3 Realtime Voice

**PASS. Phase 3 is closed.** The owner passed all 12 physical acceptance checks and confirmed that each completed turn requires an explicit restart. Phase 2 stays closed. Keep every REST contract and the default push-to-talk flow unchanged. Add an opt-in, half-duplex browser mode with explicit start per turn and automatic speech endpoint detection. Keep the deterministic mock LLM. Exclude continuous listening, voice interruption during playback, session persistence and external services.

### Turn flow

1. Use Axum’s WebSocket feature and the browser’s native WebSocket API at `/v1/realtime`. Keep loopback defaults and reject foreign browser origins before upgrade. One connection owns one in-memory session. Exchange JSON controls and events with turn IDs. Allow one active turn per session and accept binary audio only in the corresponding capture or playback stage.
2. After start acknowledgement, reuse the AudioWorklet and resampler to send ordered 16 kHz mono PCM16 little-endian blocks (100 ms plus a possible short tail). Preserve readiness checks and buffer from the first frame, including Preparing. Never capture for transmission between turns. Keep devices and playback in the browser.
3. Feed a fresh tinyasr streaming session on the existing STT worker. Emit revised partial text as replacements. Use the pinned Silero VAD for speech activity. Count silence in audio samples, independent of network pauses and partial text.
4. After speech begins, tolerate brief pauses and finish on sustained silence, explicit finish or the existing 30-second audio cap. Use 800 ms of unvoiced frames. Stop input, ignore trailing frames for that turn and flush STT once. No detected speech or an empty final ends the turn without reply or audio. Only a nonempty speech final triggers one mock reply.
5. Reuse the local Thai frontend and stream Capy output from the TTS worker as ordered 24 kHz mono PCM16 little-endian chunks as produced. Schedule playback incrementally. Keep input locked through playback drain. Distinguish server audio completion from browser playback completion before returning to ready.

### Lifecycle and limits

- Bound sessions, frame size, queued audio, browser socket backlog and scheduled playback. Reuse provider queue limits and deadlines. Keep model ownership on the existing blocking workers and avoid holding a worker while waiting for network I/O. Coalesce superseded partials. Reject excess work as busy or fail a stalled turn with an explicit error. Never silently drop active audio or accumulate an unbounded backlog.
- Allow cancellation during capture, inference and playback. Stop capture and scheduled sound, clear buffers and per-turn state, skip queued work and suppress late results. Native calls already running may finish. Acknowledge cancellation before accepting a new turn and isolate stale audio across turn boundaries. Each turn has one terminal outcome.
- Apply the same cleanup on timeout, device loss, hidden tab, page exit, disconnect and shutdown. Expire idle sessions and reconnect with fresh state. Keep raw audio and transcript text out of diagnostics.

### Acceptance checks

- Exercise the real localhost WebSocket with paced Thai speech. Observe a partial before finish, one expected final, one mock reply and ordered non-silent audio. Prove first-chunk delivery before synthesis completes on a multi-chunk reply. Record first partial, endpoint delay, finalization, first audio and maximum queue lag separately.
- Test digital silence, short utterances, brief and sustained pauses, manual finish racing automatic finish, the duration cap and repeated turns. Cover malformed frames, invalid state, origin rejection, saturation, slow peers, cancellation at each stage, disconnect and shutdown. Verify bounded resources, no stale output and successful recovery.
- Check REST and push-to-talk compatibility under concurrent streaming load. Run focused Rust and browser tests and the new streaming smoke path on the existing native target matrix. Manually verify permission, capture, autoplay, audible continuity, cancellation and microphone lock through playback.

**Carried limitations.** Intermittent physical capture failures and physical silence results remain unexplained despite optional stream reuse. Retain the configurable 1,500 ms Preparing cue. Its effectiveness is unverified. Digital silence and fixture tests cannot establish microphone reliability. Phase 2 processing timings exclude audible end-to-end latency. Record browser and device details separately for physical trials. Preserve the packaged Thai ESM scope and bundled native library requirements documented in [HANDOFF.md](HANDOFF.md).

### Realtime contract and milestones

- **3.1 Transport (complete).** Same-origin browser or originless native WebSocket. Server sends `ready`. JSON messages use `type` and increasing positive u32 `turn` IDs (one ID per turn). Client sends `start`, waits for `started`, sends binary PCM and optionally `finish`. Server emits replacement `partial` events, `endpoint`, `final`, `reply` (text in `text`), binary PCM and `audio_end`. Client sends `played` after drain. Terminal events are `done` (also for silence), `cancelled` after `cancel`, or `error` with `code`. Wait for terminal before another start. Prefix binary in both directions with little-endian u32 turn. Endpoint reports maximum pending audio queue wait in `maxQueueMs`. Ignore late frames from finished turns. Invalid protocol closes the session.
- **Limits.** Four sockets, 3,204 bytes per inbound message, 1 KiB JSON, 1,600 samples per block except one final short block. Buffer at most 10 pending input blocks, 8 pending synthesis chunks, 32 KiB browser upload backlog and 5 s scheduled playback. Keep existing provider queue (4 waiting by default). Idle 60 s, input gap 5 s, capture wall limit 45 s, socket write 2 s, playback acknowledgement 10 s. Use configured request deadline (default 30 s) per STT job and whole synthesis. Reject overload, never retry audio.
- **3.2 Recognition (complete).** Pinned tinyasr streams commit, replacement and partial words. Its C API lacks raw Silero activity. Expose last voiced 40 ms frame in the runtime build only. Endpoint after 800 ms consecutive unvoiced audio following speech.
- **3.3 Output (complete).** Use the verified Capy callback per native step and opt-in browser playback. Cancel locally immediately and discard late output.
- **3.4 Validation (PASS).** All four [native targets](https://github.com/BuKeMod/voice-runtime/actions/runs/52958734976) passed. Synthetic browser trials passed. See [manual acceptance and timing caveats](HANDOFF.md#phase-3-realtime-voice).

## Phase 3.5 Continuous Conversation

**PASS. Phase 3.5 is closed.** The owner confirmed all 10 physical checks passed. Keep push-to-talk as the default and Start realtime as a single turn. Add an explicit continuous start and stop. Reuse the existing WebSocket, streaming providers and deterministic mock reply. Keep barge-in, wake words and real LLM integration out of scope.

- Use one session with increasing turn IDs. Keep the microphone stream available, attach capture only after each start acknowledgement and stop uploading at finish or endpoint.
- Wait for every scheduled playback source to end before acknowledging playback. Start once after the matching server completion. An empty final skips playback and resumes listening after completion under the same 30-second turn cap.
- Stop on cancellation, connection failure, device loss, hidden tab or page exit. Release owned resources even when setup fails. Ignore stale callbacks and require a fresh user start after stopping.
- Local lifecycle tests, real-model streaming and [physical acceptance](HANDOFF.md#phase-35-continuous-conversation) passed. The playback AudioContext cleanup issue on WebSocket construction failure is resolved.
