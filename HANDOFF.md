# Voice runtime handoff

## Phase 4.5A.1 — English and mixed-language speech

**Physical listening pending.** Run `python3 scripts/prepare.py` again before building. Keep `scripts/thai-g2p.mjs`, the vocabulary, both prepared vendor directories and their generated ES module markers together when relocating the runtime. The existing Node process loads US misaki-js once and uses local Capy for all speech. No additional voice, service or LLM is required. Thai STT is unchanged.

- [CI run 52992668435](https://github.com/BuKeMod/voice-runtime/actions/runs/52992668435) passed on `9fe9637` for Linux x64, Linux ARM64, macOS ARM64 and Windows x64. Each passed 18 browser and 30 Rust tests, relocation and license file checks, real Capy WAV synthesis in all three language cases, and English then mixed-language streaming from loopback SSE. The separate gated timing test ran locally.
- For owner review on the development Mac, play `.phase0/listening-451/{thai,english,mixed}.wav`. Check Thai tone preservation, English clarity, the pronunciation of API and transitions between languages. The WAV files are local only.
- The pinned [misaki-js distribution](https://github.com/redeian/capy-nano-tts/tree/4414c7c32663fb6df4f8bdc202207979560b32ef/docs/vendor/misaki-js) adds about 18 MiB of prepared files. Git blob checks cover all 19 selected files. Retain LICENSE, NOTICE, THIRD_PARTY_NOTICES.md and licenses/spacy.txt. Upstream identifies the English code, lexicons, tagger and BART pronunciation fallback as Apache-2.0 and the spaCy tokenizer rules as MIT. Spanish assets are excluded.
- Local macOS ARM64 verification passed 31 Rust tests including gated Capy, the relocated frontend check, real Thai STT with loopback SSE, and shutdown cancellation. Thai phoneme IDs matched the pre-change fixture byte for byte. Three local 24 kHz mono WAV samples measured 2.250 s Thai, 2.475 s English and 3.038 s mixed, with no full-scale samples. These measurements do not establish intelligibility.
- English input supports ASCII letters and common punctuation. Accented Latin letters, unsupported symbols, inputs over 500 characters or more than 512 IDs are rejected. Check acronyms, number reading and transitions by ear. Stop here for owner listening approval.

## Phase 4.5A — Integration readiness

**PASS for integration readiness.** [Voice Runtime Validation run 52987163851](https://github.com/BuKeMod/voice-runtime/actions/runs/52987163851) completed successfully on public branch `phase-4-5a-validation` at [a72db4b](https://github.com/BuKeMod/voice-runtime/commit/a72db4bd2b82636e6481d525739aa65b4b033ff5). No retries or code changes were needed. Unmerged against `main` at `d79305d`. No external LLM calls or LLM downloads. Stop for owner approval before real-provider acceptance. Phase 5 remains closed.

| Hosted target | Job result |
| --- | --- |
| Linux x64 | [Passed](https://github.com/BuKeMod/voice-runtime/actions/runs/52987163851/job/164060423598) |
| Linux ARM64 | [Passed](https://github.com/BuKeMod/voice-runtime/actions/runs/52987163851/job/164060423806) |
| macOS ARM64 | [Passed](https://github.com/BuKeMod/voice-runtime/actions/runs/52987163851/job/164060423865) |
| Windows x64 | [Passed](https://github.com/BuKeMod/voice-runtime/actions/runs/52987163851/job/164060423641) |

Each job passed 18 Node tests and 30 Rust tests, native validation, mock smoke and real STT with loopback SSE, incremental Capy audio and shutdown cancellation. The standard Rust command skips one gated timing test. Its separate local result follows.

### Review and evidence

- Reviewed provider configuration, request/response handling, SSE limits, shutdown, socket ownership, playback and history. A stalled loopback REST generation previously held SIGTERM past the 8 s smoke cutoff. The server now signals pending assistant requests and realtime sessions before graceful drain. The same smoke passed after rebuilding. The chunker now preserves the Thai abbreviation mark in `ฯลฯ` for the pinned normalizer.
- Rust 1.95 release tests with `--locked --offline -- --include-ignored` passed 31 tests including real Capy. Node passed 18 tests. Local native relocation validation and `python3 scripts/smoke-runtime.py` passed. The smoke uses real Thai STT and Capy with both default mock and loopback Chat Completions SSE. It ignores ambient LLM settings. Tests cover isolated sessions, stale acknowledgements, cancellation, bounded queues, provider errors and redaction. The gated synthetic STT fixture measured 0.177 ms to first parsed text and 14.869 ms to first PCM from final transcript receipt in one run. The fixture withheld completion until PCM arrived. These timings exclude real model inference and physical playback.
- Pinned [Capy source](https://github.com/redeian/capy-nano-tts/tree/4414c7c32663fb6df4f8bdc202207979560b32ef) uses the v0.2.5 INT8_MIN export (`4e7fd0e3…`, full SHA-256 matched `scripts/prepare.py`). Its [NOTICE](https://github.com/redeian/capy-nano-tts/blob/4414c7c32663fb6df4f8bdc202207979560b32ef/NOTICE.md#L28) describes misaki-js 0.2.0 for English spans. The newer v0.3 browser demo is a different model. The pinned native CLI with clean_male and 15 manually supplied IDs including boundaries for `həlˈO wˈɜɹld.` produced 26,700 finite samples, peak 0.339. This proves phoneme acceptance only. The 4.5A Thai frontend rejected mixed text before synthesis. Milestone 4.5A.1 addresses that limitation.
- ICU4X 2.1.2 uses only `compiled_data` with dictionary and grapheme segmentation. Four extra locked crates, no system ICU or network lookup. A temporary macOS ARM64 release comparison with the same build settings measured 11,698,096 bytes with segmentation versus 7,811,072 with the dictionary/grapheme fallback removed (about 3.71 MiB difference). This is an estimate, not a package size for other targets. Locked Cargo trees resolved for Linux x64/ARM64, macOS ARM64 and Windows x64. Hosted builds and smoke passed on all four targets.

### Launch reference for later owner-approved acceptance

Run from the repository root in Bash with local speech assets prepared. These commands are documentation only. Start one runtime at a time and open [the local assistant](http://127.0.0.1:8080/). Stop with Ctrl+C. For the default mock:

```bash
RUSTUP_TOOLCHAIN=1.95.0 python3 scripts/build-runtime.py build
VOICE_BIND=127.0.0.1:8080 VOICE_LLM_PROVIDER=mock ./runtime/target/release/voice-runtime
```

For local Ollama, use a trusted local installation and an already installed local model. In a separate terminal, if the server is not already running, use `OLLAMA_HOST=127.0.0.1:11434 ollama serve`. Do not use a cloud-backed model. In the runtime terminal run:

```bash
ollama list
(
  read -r -p 'Exact installed local model tag: ' VOICE_LLM_MODEL
  export VOICE_LLM_MODEL VOICE_BIND=127.0.0.1:8080
  export VOICE_LLM_PROVIDER=openai VOICE_LLM_BASE_URL=http://127.0.0.1:11434/v1
  export VOICE_LLM_ALLOW_EXTERNAL=false VOICE_LLM_STREAM=true
  unset VOICE_LLM_API_KEY
  exec ./runtime/target/release/voice-runtime
)
```

For an approved cloud Chat Completions endpoint, enter the exact HTTPS API root including its version path (for example `https://api.openai.com/v1`), without `/chat/completions`. Enter a model supporting system messages, `max_tokens`, and the [4.2 response contract](PLAN.md#42--chat-completions-and-rest). Use synthetic input only. The service receives system instructions, final text and any prior completed session pairs. Keep the key out of shell history, logs and browser settings.

```bash
(
  set +x
  read -r -p 'Approved HTTPS API root: ' VOICE_LLM_BASE_URL
  read -r -p 'Approved model ID: ' VOICE_LLM_MODEL
  read -r -s -p 'Bearer key: ' VOICE_LLM_API_KEY
  printf '\n'
  export VOICE_LLM_BASE_URL VOICE_LLM_MODEL VOICE_LLM_API_KEY
  export VOICE_BIND=127.0.0.1:8080 VOICE_LLM_PROVIDER=openai
  export VOICE_LLM_ALLOW_EXTERNAL=true VOICE_LLM_STREAM=true
  exec ./runtime/target/release/voice-runtime
)
```

Use `VOICE_LLM_STREAM=false` for JSON-only providers. This defers audio until the complete response. Defaults are 256 output tokens, 500 reply characters, 80 characters per speech chunk and 5/30/15/120 s connect/first-text/idle/total budgets. Keep the runtime on loopback. Neither configuration has been tested with a real provider. Physical Thai intelligibility, playback gaps, five continuous turns, provider-specific format support and live TLS remain acceptance work.

## Phase 3.5 Continuous Conversation

**PASS. Phase 3.5 is closed.** The owner reported all 10 physical checks passed on 2026-12-31. Five consecutive hands-free turns completed with continuous audible playback and automatic listening restart after each reply. Silence handling, stopping during capture and playback, hidden-tab cleanup, push-to-talk and explicit-start realtime also passed.

**AudioContext cleanup debt resolved.** The browser closes the playback AudioContext if WebSocket construction throws. The regression test reproduced the leak before the fix and passed afterward.

On macOS ARM64, 17 Node tests passed across `runtime/tests/browser.mjs` and `runtime/tests/realtime.mjs`. Built with `RUSTUP_TOOLCHAIN=1.95.0 python3 scripts/build-runtime.py build`. The localhost `python3 scripts/smoke-runtime.py` run passed with real Thai STT, a mock reply, two Capy audio chunks, concurrent REST transcription and session reuse. Browser lifecycle tests used simulated audio and socket events. The smoke client acknowledges playback itself.

Physical acceptance was qualitative. It does not measure end-to-end audible latency or rule out the intermittent capture failures documented in Phase 2.

## Phase 3 Realtime Voice

**PASS. Phase 3 is closed.** The owner confirmed all 12 physical acceptance checks passed. Each completed turn returns to Ready and requires an explicit restart by design. [Protocol and defaults](PLAN.md#realtime-contract-and-milestones)

- **3.1** The bounded WebSocket path shares the REST workers. Tests cover origin and admission checks, malformed input, cancellation, expiry, turn isolation and shutdown.
- **3.2** A runtime-only copy of pinned tinyasr exposes Silero frame timing. The paced Thai fixture produced partial revisions and the expected final. A 300 ms pause allowed speech to resume. Sustained silence ended the turn.
- **3.3** The mock reply yielded two Capy chunks. A gated provider test proved delivery before synthesis completed. Withholding playback acknowledgement produced a timeout and successful reuse of the session.
- **3.4** [CI on `15e8279`](https://github.com/BuKeMod/voice-runtime/actions/runs/52958734976) passed Linux x86-64, Linux ARM64, macOS ARM64 and Windows x86-64 with 14 Rust tests, 11 Node tests, native fixtures and the localhost REST and streaming smoke checks. The earlier Windows run failed printing a Unicode arrow after its checks. The success message now uses ASCII.

One local macOS ARM64 run with concurrent REST transcription measured 413 ms to first partial, 122 ms maximum pending audio wait, 652 ms from fixture end to endpoint, 575 ms from endpoint to final and 6,188 ms from the start acknowledgement to first PCM. The client sent the first 100 ms block immediately. Endpoint delay uses the nominal fixture end. Queue wait excludes provider queue time. These are single-run measurements, excluding speaker latency.

Headless Edge returned silence with the file-backed virtual microphone. A synthetic Web Audio stream verified the expected Thai final, short manual finish, playback lock and drain, cancellation, simulated permission denial, hidden-page cleanup and concurrent keyboard push-to-talk. Output was muted.

**Physical acceptance (12/12).** The owner verified microphone startup, live partials, brief pauses, automatic endpoint detection, manual finish, silence, cancellation during capture and playback, five consecutive turns, hidden-page cleanup, push-to-talk compatibility and audible continuity. The earlier intermittent microphone failures and unexplained physical silence results remain documented below. These trials do not isolate the effect of the Preparing cue or measure end-to-end audible latency.

The Phase 1 HTTP runtime lives in `runtime/`. The original command-line prototypes remain available for fixture checks. The Go and Rust hosts call the same in-process C bridge, which uses tinyasr's static library for STT and the CPU build of ONNX Runtime for Capy. Both hosts accept the same files and produce the same formats. See [BENCHMARK.md](BENCHMARK.md) for the decision and [PLAN.md](PLAN.md) for the approval gate.

## Phase 2 — PASS with Known Limitation

The project owner accepted the microphone limitation for Phase 2. Phase 3 carries that limitation forward.

**Manual macOS ARM64 acceptance, before the readiness workaround.** Physical microphone input and audible playback were verified. The user perceived an immediate response after release. Three successful browser turns produced these processing times in milliseconds.

| Stage | Turn 1 | Turn 2 | Turn 3 | Mean |
| --- | ---: | ---: | ---: | ---: |
| STT | 135 | 239 | 188 | 187.3 |
| Mock LLM | 5 | 5 | 5 | 5 |
| TTS | 14 | 19 | 18 | 17 |
| Combined | 154 | 263 | 211 | 209.3 |

Idle RSS was 87,328 KiB for Rust and 92,704 KiB for Node.js (175.8 MiB combined). Both reported 0.0% idle CPU. Exact browser version, manual peak resource use and audible end-to-end latency were not measured. Physical effectiveness of the later 1,500 ms cue remains unverified.

**Separate automated macOS ARM64 HTTP run.** On an Apple M3 (Mac15,12), one warm-up and five localhost turns using the 4.95 s fixture returned the expected Thai text and WAV replies. Median STT, mock reply and TTS times were 751.69, 0.90 and 23.83 ms respectively. This path bypassed the browser, microphone, readiness delay and playback. After warm-up, settled idle RSS was 105.22 MiB for Rust and 192.47 MiB for Node.js with 0.0% CPU each. Highest observed active readings were 84.7% CPU and 118.45 MiB for Rust, 0.1% and 192.55 MiB for Node.js. One-second sampling plus a final snapshot can miss peaks.

**Known Phase 2 limitation.** Intermittent physical capture failures persisted with microphone session reuse. The root cause remains unresolved. Earlier trials passed 2/5 immediate speech, 4/5 natural speech, 1/5 short utterances and 0/3 silence. Waiting for the OS indicator helped.

**Temporary workaround.** Hold through Preparing and speak when Recording appears. After the live, unmuted track and first buffered frames pass the existing checks, the UI waits 1,500 ms. Audio during Preparing counts toward the 30-second limit. Release sends the buffered turn, including initial samples. Cancellation discards it. Override the cue delay with `/?readinessDelayMs=1000` (integer milliseconds from 0 through 29999, zero disables the delay). Invalid values use the default.

**Keep microphone on between turns** remains optional. Only the stream stays open between presses. Uncheck to stop it. Hiding the tab, leaving the page or losing the device also ends the session.

Digital silence returned empty text in all four local checks, including after speech. The UI shows “No speech was recognized” for empty text. Physical silence trial outcomes remain unexplained. Optional `/?diagnostics=1` logs aggregate capture statistics and STT outcomes without audio or transcript text.

On macOS ARM64 with Node.js 24.22.1, the parent CommonJS scope caused startup to fail at the first import in `g2p.js`. Run `python3 scripts/prepare.py` once for existing caches. It writes `.phase0/capy/docs/vendor/makham-g2p/package.json` even on cache hits. Include that file when copying or archiving the assets.

The source tree and a temporary extracted runtime archive under CommonJS parents passed `python3 scripts/smoke-runtime.py` on 2026-12-31. Both served localhost, returned the expected Thai transcript and synthesized non-silent 24 kHz mono WAV audio from the mock reply. The extracted check used `DYLD_LIBRARY_PATH` pointing to its bundled ONNX Runtime library directory.

The same binary serves the [push-to-talk UI](README.md#push-to-talk-assistant) at `/`. The browser captures bounded mono audio with an AudioWorklet, resamples it to 16 kHz, and runs a turn through transcription, mock reply and speech on the local server. The replaceable reply provider is defined in `runtime/src/assistant.rs`. The assistant router is composed with the standalone voice runtime in the binary.

Use `node runtime/tests/browser.mjs` to check WAV encoding, release during permission, turn serialization, and the playback lock. Use `python3 scripts/build-runtime.py test` for Rust API tests and `python3 scripts/smoke-runtime.py` for the full assistant model path. The [manual acceptance checklist](README.md#manual-browser-acceptance-checklist) covers real microphone and speaker behavior.

Final macOS checks passed nine Rust tests, nine Node.js tests and the real-model smoke test. Earlier Phase 2 verification on Linux passed nine Rust tests, five Node.js tests, the real-model localhost smoke test, formatting and Clippy. Headless Chromium used the pinned speech fixture as a synthetic microphone. It recorded and uploaded a WAV, displayed the transcript and reply with all three timings, played the synthesized audio through the browser media element, and kept the microphone closed during playback. Permission and autoplay behavior on other browsers remain manual checks.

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
