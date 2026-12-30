# Plan

## Phase 0 decision

Rust is approved as the primary implementation language. See [BENCHMARK.md](BENCHMARK.md) for the original comparison and platform evidence. The prototypes are command-line evidence for local CPU inference. Their shared bridge and raw file formats were chosen to keep the experiment small and reproducible.

## Phase 0.1 cross-platform validation

- Run the existing Rust prototype on native GitHub Actions runners for Linux x86-64, Linux ARM64, macOS ARM64, and Windows x86-64 where available.
- Verify native builds, both model loads, STT, TTS, and runtime library resolution from a relocated package. Record unpacked and archive sizes including required bundled libraries, models, and notices.
- Feed the existing 16 kHz speech fixture in paced 100 ms blocks. Record first meaningful text, queue lag, finalization time, and transcript. Report whether the runner kept pace on this fixture.
- Record completed job outcomes and explicit blockers. The Go comparison remains historical. Phase 1 requires separate approval.

Phase 0.1 is complete. All four GitHub-hosted targets passed build, package, functional and pacing checks on the existing fixture. [CI matrix and platform evidence](BENCHMARK.md#github-actions-matrix)

## Proposed work after Phase 1 approval

1. Validate a Rust integration for tinyasr using its typed model, file and session APIs. Verify fixture parity and measure the effect of removing the C host seam for STT. For Capy, keep one CPU ONNX Runtime integration and a small boundary for its model inputs, state, and audio chunks. Retain the pinned models and their notices.
2. Test real-time input and output with a microphone and speaker. Measure first meaningful partial, final commit, time from text to the first playable buffer, sustained throughput, cancellation and backpressure. Use live-paced fixtures and an actual device to confirm behavior.
3. Validate Thai normalization, segmentation, tone symbols, numerals, names, and Thai-English code-switching with a small reviewed corpus. Measure the offline G2P footprint and startup cost before deciding how to package it.
4. Build the Voice Assistant's speech path after the runtime acceptance checks. Discord and desktop clients can use the same local APIs when those applications enter scope.

Each step assumes local CPU inference and minimal runtime dependencies. No LLM choice or production architecture decision is needed to close this phase.
