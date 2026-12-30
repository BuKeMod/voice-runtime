# Plan

## Phase 0 decision

Use [BENCHMARK.md](BENCHMARK.md) to review the Rust recommendation, the equivalent Go implementation and the OS gaps. The prototypes are command-line evidence for local CPU inference. Their shared bridge and raw file formats were chosen to keep the experiment small and reproducible.

## Proposed work after approval

1. Build on macOS arm64 and Windows x64 with native toolchains. Confirm loader behavior, clean-machine runtime dependencies, CPU instructions available to the inference kernels, and the minimum supported OS. Run the same fixtures, including a voice with representative Thai speech recorded independently of Capy. Add other architectures as supported distribution targets are agreed.
2. Validate a Rust integration for tinyasr using its typed model, file and session APIs. Verify fixture parity and measure the effect of removing the C host seam for STT. For Capy, keep one CPU ONNX Runtime integration and a small boundary for its model inputs, state, and audio chunks. Retain the pinned models and their notices.
3. Test real-time input and output with a microphone and speaker. Measure first meaningful partial, final commit, time from text to the first playable buffer, sustained throughput, cancellation and backpressure. Use live-paced fixtures and an actual device to confirm behavior.
4. Validate Thai normalization, segmentation, tone symbols, numerals, names, and Thai-English code-switching with a small reviewed corpus. Measure the offline G2P footprint and startup cost before deciding how to package it.
5. Build the Voice Assistant's speech path after the runtime acceptance checks. Discord and desktop clients can use the same local APIs when those applications enter scope.

Each step assumes local CPU inference and minimal runtime dependencies. No LLM choice or production architecture decision is needed to close this phase.
