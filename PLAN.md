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

**PASS with Known Limitation.** The project owner accepted intermittent capture failures. Physical input and audible playback passed on macOS ARM64. Three successful turns averaged 209.3 ms of browser-reported processing before the workaround. Its physical effectiveness remains unverified. See [manual and automated results](HANDOFF.md#phase-2--pass-with-known-limitation). Phase 3 requires separate approval.
