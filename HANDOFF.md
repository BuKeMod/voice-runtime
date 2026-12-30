# Voice runtime handoff

The Phase 1 HTTP runtime lives in `runtime/`. The original command-line prototypes remain available for fixture checks. The Go and Rust hosts call the same in-process C bridge, which uses tinyasr's static library for STT and the CPU build of ONNX Runtime for Capy. Both hosts accept the same files and produce the same formats. See [BENCHMARK.md](BENCHMARK.md) for the decision and [PLAN.md](PLAN.md) for the approval gate.

## Phase 2

**Manual acceptance pending on macOS ARM64.** Use the `phase-2-assistant` branch for the [Apple Silicon setup](README.md#macos-arm64-setup-for-manual-acceptance), [manual browser checklist](README.md#manual-browser-acceptance-checklist), and [latency, CPU and RAM instructions](README.md#measure-a-manual-session). Capture the commit, device and browser versions, checklist outcomes, and measurements. Physical microphone input and audible speaker output remain unverified. Phase 2 awaits those results before any merge to `main` or Phase 3 work.

The same binary serves the [push-to-talk UI](README.md#push-to-talk-assistant) at `/`. The browser captures bounded mono audio with an AudioWorklet, resamples it to 16 kHz, and runs a turn through transcription, mock reply and speech on the local server. The replaceable reply provider is defined in `runtime/src/assistant.rs`. The assistant router is composed with the standalone voice runtime in the binary.

Use `node runtime/tests/browser.mjs` to check WAV encoding, release during permission, turn serialization, and the playback lock. Use `python3 scripts/build-runtime.py test` for Rust API tests and `python3 scripts/smoke-runtime.py` for the full assistant model path. The [manual acceptance checklist](README.md#manual-browser-acceptance-checklist) covers real microphone and speaker behavior.

Phase 2 verification on Linux passed nine Rust tests, five Node.js tests, the real-model localhost smoke test, formatting and Clippy. Headless Chromium used the pinned speech fixture as a synthetic microphone. It recorded and uploaded a WAV, displayed the transcript and reply with all three timings, played the synthesized audio through the browser media element, and kept the microphone closed during playback. Physical input, audible speaker output, and permission or autoplay behavior on other browsers remain manual checks.

## Phase 1

The [README](README.md) covers model setup, server configuration and the HTTP contract. The [Phase 1 workflow](.github/workflows/phase-1.yml) checks the unit and HTTP integration tests, the pinned native fixture path and a localhost server smoke test.

Use `python3 scripts/build-runtime.py test` for the targeted Rust tests. Build with `python3 scripts/build-runtime.py build` and run `python3 scripts/smoke-runtime.py` for real model loads, STT, TTS and shutdown. The established Phase 0.1 repro below remains the CLI regression path.

The speech worker owns a persistent local Node.js process for the validated Thai frontend. The HTTP interface supports Thai and mono PCM WAV input. Request cancellation bounds HTTP wait time and skips abandoned queued jobs. Native calls that have started return on their own schedule.

### Phase 1 verification

Commit `33be35c` passed the pinned native CLI fixture checks, two Rust unit tests, four HTTP integration tests and the real-model localhost smoke test on every target listed below. The smoke test covers model initialization failure, health, model discovery, both audio endpoints, invalid input and graceful shutdown. [GitHub Actions run](https://github.com/BuKeMod/voice-runtime/actions/runs/52763577625)

| Native target | GitHub Actions |
| --- | --- |
| Linux x86-64 | [Passed](https://github.com/BuKeMod/voice-runtime/actions/runs/52763577625/job/163310211712) |
| Linux ARM64 | [Passed](https://github.com/BuKeMod/voice-runtime/actions/runs/52763577625/job/163310211385) |
| macOS ARM64 | [Passed](https://github.com/BuKeMod/voice-runtime/actions/runs/52763577625/job/163310211376) |
| Windows x86-64 | [Passed](https://github.com/BuKeMod/voice-runtime/actions/runs/52763577625/job/163310210852) |

The local Linux build also passed formatting and Clippy checks. The raw CLI STT and TTS fixture hashes matched the Phase 0.1 Cloud reference. The Phase 1 gate confirmed HTTP deadlines, expiry of queued requests, saturation backpressure, and Node.js child exit on server shutdown. The gate ran on Linux with controlled Rust time and the real pinned model smoke test. The production runtime needed no change.

## Phase 0.1

Rust is approved. Phase 0.1 validated native builds, model loads, package extraction, STT, TTS and paced STT on Linux x86-64, Linux ARM64, macOS ARM64 and Windows x86-64. The first macOS and Linux x86-64 attempts hit runner setup failures. The individual retries passed on the same commit and workflow. [CI matrix and reports](BENCHMARK.md#github-actions-matrix), [completed GitHub Actions run](https://github.com/BuKeMod/voice-runtime/actions/runs/52753635097/attempts/3)

After preparation, reproduce the Rust-only validation using the native Rust 1.95.0 toolchain. Run Windows from an x64 Visual Studio Developer Command Prompt. Replace the target below with the runner's native target.

```sh
python3 scripts/prepare.py
python3 scripts/validate-rust.py x86_64-unknown-linux-gnu
```

The validator writes the report and distribution archive under `.phase0/validation/`. Each started CI job uploads its JSON report if one was produced. Phase 0.1 is approved and Phase 1 uses the validated native workflow and assets.

### Paced STT

The live Rust check now uses two tinyasr threads and low-CPU refreshes with final beam 4. It met the 100 ms pacing limit on all four GitHub-hosted runners. The separate Cloud test exceeded that limit. The [before/after results](BENCHMARK.md#paced-stt-investigation) show the reduced backlog and the remaining causal flush and full-context work.

Run the paced STT check alone with the prepared fixture and native target. On Linux, allow the process at least two CPUs to exercise the worker configuration.

```sh
python3 scripts/validate-rust.py x86_64-unknown-linux-gnu --paced-only
```

## Reproduce the original Phase 0 comparison

Prerequisites are Python 3.11+, curl, tar, FFmpeg, a C compiler and archiver, Go, and Rust with its standard library and Cargo. The measurements used Go 1.25.5 and Rust 1.95.0. The setup script selects the pinned CPU runtime for Linux x64/ARM64 or macOS x64/ARM64. Linux x64 is the platform exercised here. Node.js 22.7+ is optional and used for the Thai text smoke test.

```sh
python3 scripts/prepare.py
scripts/build.sh
python3 scripts/benchmark.py --pairs 8 --repeats 6
```

On Linux, run the benchmark under `taskset -c CPU` to use one available logical CPU. The recorded run used CPU 2. Use `taskset -pc $$` to see which CPUs are available to your shell. The benchmark records the actual affinity. On macOS, run it directly and record the machine and power mode with the result.

For the existing Cloud workspace, use the toolchains already downloaded under `.phase0/tools` if your shell has no compiler for either language.

```sh
export CARGO_HOME="$PWD/.phase0/tools/cargo"
export RUSTUP_HOME="$PWD/.phase0/tools/rustup"
export PATH="$PWD/.phase0/tools/go/bin:$CARGO_HOME/bin:$PATH"
export GOCACHE="$PWD/.phase0/go-cache"
```

Preparation downloads sources and models by commit and checks the relevant SHA-256 values before unpacking. It also verifies tinyasr source blobs against the pinned Git tree. Model loading and inference run with local files after preparation. Binaries are built with a search path to the prepared ONNX Runtime library. Rebuild after moving the workspace.

## Run either host

Each invocation takes a mode, model path, auxiliary file, input path, output path, and repeat count. The CLI prints model-load time, per-run latency and first output latency in nanoseconds. A first output of `-1` means the run emitted no text or PCM. In `stt-stream` mode, capture the events file for partial and committed words.

```sh
host=.phase0/bin/voice-rust  # or .phase0/bin/voice-go
capy=.phase0/capy/docs/model

"$host" stt .phase0/th-lo.tzf .phase0/silero_vad.onnx \
  .phase0/fixtures/speech.f32 .phase0/transcript.jsonl 1

"$host" stt-stream .phase0/th-lo.tzf .phase0/silero_vad.onnx \
  .phase0/fixtures/speech.f32 .phase0/events.jsonl 1

"$host" tts "$capy/capy_nano_tts_stream_int8_min_perrow.onnx" \
  "$capy/voices/clean_male.bin" .phase0/fixtures/queue.i64 .phase0/voice.f32 1

ffmpeg -f f32le -ar 24000 -ac 1 -i .phase0/voice.f32 .phase0/voice.wav
```

STT input is mono 16 kHz f32le PCM. To try your own speech, convert it with `ffmpeg -i input.wav -ar 16000 -ac 1 -f f32le .phase0/my-speech.f32`. TTS input is little-endian signed 64-bit phoneme IDs. Its output is mono 24 kHz f32le PCM. Use the optional local dictionary front end to generate IDs from Thai text.

```sh
node scripts/thai-g2p.mjs 'สวัสดีครับ วันนี้อากาศดี' .phase0/fixtures/thai-text.i64
"$host" tts "$capy/capy_nano_tts_stream_int8_min_perrow.onnx" \
  "$capy/voices/clean_male.bin" .phase0/fixtures/thai-text.i64 .phase0/thai-voice.f32 1
```

The dictionary-only tool measures the integration seam. Capy's full text front end also handles out-of-vocabulary names, mixed-language input, and more text normalization. See [BENCHMARK.md](BENCHMARK.md) for the tested scope and evidence.

## Files

| File | Purpose |
| --- | --- |
| [Go host](go-prototype/main.go) and [Rust host](rust-prototype/src/main.rs) | Equivalent CLI and timing loops |
| [Shared native bridge](native/engine.c) | tinyasr lifecycle, native ONNX session and Capy chunk state |
| [Preparation](scripts/prepare.py) and [build](scripts/build.sh) | Pinned inputs, digest validation, fixture creation and offline compilation |
| [Benchmark runner](scripts/benchmark.py) and [raw results](results/linux-x86_64.json) | Process metrics, repeated timings and output parity |
| [Thai G2P smoke tool](scripts/thai-g2p.mjs) | Local Thai text to Capy phoneme IDs |
