# Phase 0 handoff

The workspace contains two local command-line prototypes. The Go and Rust hosts call the same in-process C bridge, which uses tinyasr's static library for STT and the CPU build of ONNX Runtime for Capy. Both hosts accept the same files and produce the same formats. See [BENCHMARK.md](BENCHMARK.md) for the decision and [PLAN.md](PLAN.md) for the approval gate.

## Reproduce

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

Phase 0 ends here. Production work requires approval.
