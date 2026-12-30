# Phase 0 benchmark

**Rust is approved as the primary implementation language.** The comparison below records the original Phase 0 measurements. On Linux, the Rust CLI was 62% smaller and used about 2 MiB less peak RAM than the Go CLI. Both produced identical transcripts and PCM in the timed workloads. Warm median inference differed by less than 4% for either model and the trial distributions overlap. Rust also has a direct, typed tinyasr API. Go can embed the same engine, but this build requires Go, Rust, cgo and a C linker.

## Upstream inspection

| Component | Pinned version and verified details | Sources |
| --- | --- | --- |
| tinyasr STT | Commit `c2e03f26442ab2e4b9e14c3919a85eede2f86d84`. Rust edition 2024, no Cargo dependencies, optional `c-api` static library. The Rust API exposes `Models`, `Session` and `Transcription`. Corresponding C entry points emit JSON events or timed word batches. Input is 16 kHz mono float PCM. The engine recognizes one selected language per session. | [Cargo manifest](https://github.com/dkaraush/tinyasr/blob/c2e03f26442ab2e4b9e14c3919a85eede2f86d84/Cargo.toml), [C API](https://github.com/dkaraush/tinyasr/blob/c2e03f26442ab2e4b9e14c3919a85eede2f86d84/include/tinyasr.h), [Rust API](https://github.com/dkaraush/tinyasr/blob/c2e03f26442ab2e4b9e14c3919a85eede2f86d84/src/lib.rs) |
| tinyasr weights and VAD | Hugging Face snapshot `0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239`. Thai/Lao INT4 Zipformer in custom TZF7, 41,183,271 bytes unpacked. Silero VAD ONNX is 2,204,103 bytes unpacked. tinyasr reads both with its own Rust code. Optional language ID and paragraph models were omitted. Code and ASR weights are Apache-2.0. Upstream lists Silero VAD as MIT and YODAS v3 training data as CC BY 3.0. | [Model snapshot](https://huggingface.co/TelegramMessenger/TinyASR/tree/0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239), [License and provenance](https://github.com/dkaraush/tinyasr/blob/c2e03f26442ab2e4b9e14c3919a85eede2f86d84/README.md#license) |
| Capy Nano TTS | Stable v0.2.5 model files pinned at repo commit `4414c7c32663fb6df4f8bdc202207979560b32ef`. The browser and Python reference paths expose the streaming ONNX tensor contract. The graph takes phoneme IDs, a 224-float voice vector, the number of IDs to commit and nine state tensors. It returns mono 24 kHz PCM chunks and updated state. The tested 992,441-byte INT8_MIN export mixes INT8 and FP16 tables. The PyTorch checkpoint is unnecessary for inference. Capy code and weights are Apache-2.0. Its notices credit the CC BY 4.0 MakHamTTS training text and describe the voice model provenance. | [Model details](https://github.com/redeian/capy-nano-tts/blob/4414c7c32663fb6df4f8bdc202207979560b32ef/docs/model/README.md), [Reference inference](https://github.com/redeian/capy-nano-tts/blob/4414c7c32663fb6df4f8bdc202207979560b32ef/tools/build_web_preset_audio.py), [Notices](https://github.com/redeian/capy-nano-tts/blob/4414c7c32663fb6df4f8bdc202207979560b32ef/NOTICE.md) |
| Native ONNX Runtime | CPU release v1.23.2, MIT with bundled third-party notices. Both CLIs use its C API, sequential execution and one intra-op and one inter-op thread. The upstream browser demo uses a separate WASM build. | [Native release and checksums](https://github.com/microsoft/onnxruntime/releases/tag/v1.23.2), [License](https://github.com/microsoft/onnxruntime/blob/v1.23.2/LICENSE) |

### Model and fixture integrity

The setup verifies the compressed Thai/Lao model and VAD against Hugging Face's published LFS SHA-256 digests and the Capy graph against its published SHA-256. The Capy voice vector, phoneme preset, PCM source clip and vocabulary are locked to SHA-256 values recorded from the pinned repository. Native ONNX Runtime archives are verified against their release digests. [Asset pins and checks](scripts/prepare.py)

The STT fixture is Capy's published v0.2.5 Thai device-announcement speech, converted from MP3 to 4.950 seconds of mono 16 kHz f32le PCM. Both hosts returned the same timed words, `อุปกรณ์พร้อมใช้งานแล้วครับ อุณหภูมิปัจจุบัน 25 องศาเซลเซียส`. The TTS fixture uses the published male queue preset `คิวที่ 42 กรุณามาที่ช่อง 3 ครับ`, with 72 IDs, voice `clean_male`, 36 initial IDs, an 8-ID increment to the next commit size and 8 IDs of lookahead. Both hosts emitted 66,300 identical float samples, or 2.7625 seconds, with peak absolute amplitude 0.359. This synthetic speech fixture verifies integration. Independent recording quality and recognition accuracy remain unmeasured. [Capy speech manifest](https://github.com/redeian/capy-nano-tts/blob/4414c7c32663fb6df4f8bdc202207979560b32ef/docs/audio/manifest.json), [Raw output checks](results/linux-x86_64.json)

## Linux x86-64 measurements

Cloud VM with Debian 13.7, Linux 6.18.64, glibc 2.41 and an Intel Xeon Platinum 8573C. The guest exposed five logical CPUs with a four-CPU cgroup quota. The runner and both children were pinned to logical CPU 2. Go 1.25.5, Rust 1.95.0, GCC 14.2.0 and FFmpeg 7.1.5 were used. Both hosts statically link the same tinyasr release archive and C bridge and dynamically load the same CPU ONNX Runtime.

Each row represents eight fresh processes. Each process loaded one model and ran six times, giving eight first inferences and forty warm inferences per row. Executions were sequential with alternating host order. Unmeasured smoke runs primed the file cache and established byte parity. A second setup from an empty asset directory rebuilt both hosts and reproduced every recorded fixture and output hash. Model load excludes input fixture reads and includes the engine's setup. Inference wall time includes per-utterance state, output writes and stream finalization. STT used the file decoder with beam 4 and 100 ms input blocks. File decoding keeps the scheduled work fixed for the comparison.

| Workload | Host | Load median ms | First inference median ms | Warm inference median / p95 ms | First output warm median ms | Process CPU median s / % | Max peak RSS MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| STT | Go | 356.0 | 505.6 | 512.7 / 764.4 | 511.7 | 3.466 / 99.7 | 70.2 |
| STT | Rust | 340.2 | 528.4 | 520.3 / 701.6 | 519.6 | 3.595 / 99.6 | 67.8 |
| TTS | Go | 310.0 | 56.8 | 37.2 / 73.2 | 21.0 | 0.616 / 99.1 | 46.5 |
| TTS | Rust | 277.9 | 44.9 | 35.8 / 61.8 | 19.2 | 0.516 / 99.0 | 44.5 |

First output is the first timed word batch or the first nonempty PCM chunk, measured from inference entry. CPU seconds are user plus system time for the process, including startup, model load and all six inferences. CPU % divides that total by process wall time. On this test 100% is one logical CPU. Peak RSS is the largest `wait4` high-water mark among the eight processes in each row. These are separate STT and TTS processes. Combined residency and OS-cold loads remain unmeasured. [Measurement code](scripts/benchmark.py), [Raw samples](results/linux-x86_64.json)

| Artifact | Go | Rust |
| --- | ---: | ---: |
| Stripped CLI | 3,546,408 bytes | 1,358,152 bytes |
| Shared ONNX Runtime library | 22,326,072 bytes | 22,326,072 bytes |
| CLI plus core shared ONNX Runtime library | 25,872,480 bytes | 23,684,224 bytes |

Both CLIs resolve the same Linux dependencies through `ldd`, including ONNX Runtime, the dynamic loader, libc, libm, libgcc_s and ONNX Runtime's libstdc++, libdl, librt and libpthread dependencies. The archive also ships a 14,632-byte shared-provider library absent from the observed dependency list. The CPU build exercised here has no GPU requirement. The highest glibc symbol versions observed by `readelf` are 2.39 for the Go CLI, 2.34 for the Rust CLI and 2.27 for the core ORT library. These describe the measured artifacts. Older-distribution support requires a native build and clean-machine check. [Binary and library records](results/linux-x86_64.json)

## Streaming and Thai G2P

- **STT.** Both hosts exercised tinyasr live sessions using 100 ms input blocks and emitted partial text and final commits. tinyasr can throttle streaming and second-pass refreshes based on measured compute time. Partial revisions varied between native smoke runs while the committed words agreed. The engine also exposes end-of-turn events conditional on model and audio. One unpaced smoke run per host produced 12 and 11 partials with text, respectively. The full live-session paths took 6.41 s and 6.09 s for the 4.95 s clip during concurrent setup work, so real-time streaming was not demonstrated by that test. Device I/O, live pacing and assistant-turn latency still need native device tests. [Streaming implementation](https://github.com/dkaraush/tinyasr/blob/c2e03f26442ab2e4b9e14c3919a85eede2f86d84/src/session.rs)
- **TTS.** Both hosts passed each of the nine states to the next ONNX call and emitted multiple chunks with the upstream schedule. The first PCM metric covers the model path through that first chunk. Assistant playback will add text processing, audio buffering and device time. [Capy schedule](https://github.com/redeian/capy-nano-tts/blob/4414c7c32663fb6df4f8bdc202207979560b32ef/tools/build_web_preset_audio.py)
- **Thai text.** The pinned Apache-2.0 FastThaiG2P JS front end from Capy ran offline under Node.js 24.22.3. For `สวัสดีครับ วันนี้อากาศดี`, it produced 48 Capy vocabulary IDs including boundary tokens. Go and Rust rendered identical PCM, converted to a 2.08-second mono WAV. The dictionary alone is about 3.1 MB. The benchmark used precomputed IDs, so neither Node nor G2P costs are included. The upstream browser path also has a TLTK name/OOV fallback and misaki-js for English. Validate those on a reviewed corpus before choosing a deployment strategy. [Thai smoke tool](scripts/thai-g2p.mjs), [Capy G2P sources](https://github.com/redeian/capy-nano-tts/tree/4414c7c32663fb6df4f8bdc202207979560b32ef/docs/vendor/makham-g2p)

## Build and maintenance assessment

| Target | Verified | Remaining platform work |
| --- | --- | --- |
| Linux x86-64 | Both hosts built and ran STT and TTS with the pinned native libraries. `ldd` resolved the dependencies. | Test supported distributions on a clean host and record the minimum glibc and CPU requirements. |
| Linux ARM64 | ONNX Runtime publishes a matching CPU archive. tinyasr includes ARM SIMD kernels. The prepare/build scripts select the ARM64 Linux artifact. | Native build, runtime and numerical parity remain unverified. |
| macOS arm64 and x86-64 | ONNX Runtime publishes both CPU archives. The setup selects the native architecture. | Build using Xcode command-line tools, check dylib install names and runtime search paths, then confirm signing and distribution behavior. No macOS shell was available in Cloud. |
| Windows x64 | ONNX Runtime publishes a CPU x64 ZIP. tinyasr provides Windows-capable Rust sources and a C API. | At the end of Phase 0, the Windows build, loader and RSS harness were unverified. See Phase 0.1 below for the current Rust validation status. |

A separate Linux smoke check using the typed Rust `Models` and `Transcription` APIs returned the same four words as the benchmark. This path can remove the cgo/static-library boundary from the production STT integration. Both languages still need a CPU ONNX Runtime integration and the same Capy scheduling contract. Go's simpler host code is viable if the product already needs a Go runtime. Here, Rust reduces the build stack for the proposed STT path and has a measured size advantage. The model and ONNX Runtime dominate the total installed footprint.

The Cloud workspace provided one virtual Linux host. It did not supply native Windows, macOS or ARM64 environments, or a verified microphone/speaker path for this experiment. The standard shell sandbox could not reach the configured network proxy. Approved fetches obtained the pinned assets, after which builds and inference ran locally. The results characterize this host and these fixtures. Phase 1 requires separate approval.

## Phase 0.1 Rust validation

### GitHub Actions matrix

The final attempt of run 52753635097 passed on all four targets using commit `608ae6f` and the existing workflow. Each inference job ran from the extracted distribution, verified native dependencies and both model loads, and checked file STT, TTS and paced STT. [GitHub Actions run](https://github.com/BuKeMod/voice-runtime/actions/runs/52753635097/attempts/3), [recorded job reports](results/phase-0.1-github-actions-52753635097.json)

| Target | Build, package and inference | Paced STT | Distribution |
| --- | --- | --- | --- |
| Linux x86-64 | Passed on retry | Passed | 71,353,981 bytes unpacked, 49,249,166 bytes tar.gz |
| Linux ARM64 | Passed | Passed | 67,341,029 bytes unpacked, 48,023,514 bytes tar.gz |
| macOS ARM64 | Passed on retry | Passed | 80,855,781 bytes unpacked, 49,795,876 bytes tar.gz |
| Windows x86-64 | Passed | Passed | 63,488,742 bytes unpacked, 46,528,596 bytes ZIP |

| Target | First text | Peak block delivery lag | Ingestion complete after capture | Finalization after capture |
| --- | ---: | ---: | ---: | ---: |
| Linux x86-64 | 510.85 ms | 14.54 ms | 0.17 ms | 489.17 ms |
| Linux ARM64 | 509.73 ms | 0.76 ms | 0.22 ms | 410.71 ms |
| macOS ARM64 | 541.03 ms | 76.23 ms | 23.07 ms | 406.26 ms |
| Windows x86-64 | 516.69 ms | 15.60 ms | 7.00 ms | 190.76 ms |

The pacing limit is 100 ms for both block-delivery and end-of-ingestion lag. All four GitHub-hosted runners met the limit on the same 4.95-second fixture. Finalization delay is reported separately. Each job returned the expected transcript and 66,300 finite, non-silent TTS samples. The Linux jobs resolved the packaged ONNX Runtime, libstdc++ and libgcc_s. macOS inspected dylib dependencies and ran from the extracted package. Windows inspected import dependencies and ran with the bundled ONNX Runtime and app-local MSVC CRT DLLs. [Linux x86-64 job](https://github.com/BuKeMod/voice-runtime/actions/runs/52753635097/job/163291946399), [Linux ARM64 job](https://github.com/BuKeMod/voice-runtime/actions/runs/52753635097/job/163276562372), [macOS ARM64 job](https://github.com/BuKeMod/voice-runtime/actions/runs/52753635097/job/163290824133), [Windows x86-64 job](https://github.com/BuKeMod/voice-runtime/actions/runs/52753635097/job/163276562119)

The initial Linux x86-64 job hit the configured 25-minute timeout during APT installation from the Ubuntu Azure package mirror. The initial macOS job received HTTP 403 fetching the pinned tinyasr tree. Both issues occurred before compilation. Each targeted retry passed without workflow or code changes. The completed ARM64 Linux and Windows jobs were retained. [Initial Linux x86-64 job](https://github.com/BuKeMod/voice-runtime/actions/runs/52753635097/job/163276562236), [initial macOS job](https://github.com/BuKeMod/voice-runtime/actions/runs/52753635097/job/163276561736)

### Linux x86-64 Cloud run

Rust 1.95.0 built the existing prototype. The validator packaged it, extracted the archive under a second path, then ran the pinned models from there. `ldd` resolved ONNX Runtime, libstdc++ and libgcc_s inside the package. The system loader and glibc libraries were supplied by Debian 13.7. File STT and TTS matched the original output hashes. The single run measured 683 ms to load STT and 355 ms to load TTS. TTS emitted 66,300 finite samples with a nonzero peak.

| Distribution contents | Bytes |
| --- | ---: |
| Stripped executable | 1,359,408 |
| Bundled native libraries | 25,006,696 |
| Models and voice vector | 44,380,711 |
| License and notice files | 512,070 |
| **Unpacked total** | **71,258,885** |
| **Compressed tar.gz** | **49,223,681** |

The package uses the existing precomputed phoneme-ID input for TTS. The Linux size includes the CLI, CPU inference libraries, Thai/Lao STT and VAD models, Capy TTS model, voice vector, and notices. System glibc libraries are host prerequisites. The report contains per-file sizes and each library lookup. [Linux Cloud report](results/phase-0.1-linux-x86_64-cloud.json)

The 4.950 s Thai fixture was released in 100 ms blocks on a monotonic schedule, using the existing live STT mode. First meaningful text arrived at 463 ms. The stream produced 11 partials with text, and the final words matched the reference. The worst block delivery lag was 1,131 ms, ingestion completed 982 ms after the final sample was due, and stream finalization completed 3,423 ms after capture end. The test classifies one block (100 ms) as the allowed lag for keeping up. This Cloud run exceeded it. Microphone and device latency were outside the test. [Paced validation code](scripts/validate-rust.py), [Linux Cloud report](results/phase-0.1-linux-x86_64-cloud.json)

### Paced STT investigation

The original 3.423 s after capture comprised 0.982 s of delivery and processing backlog and 2.440 s inside the path from the last push to the end of session finalization. The original run had no per-stage trace. The diagnosis below comes from scoped timings of the same release configuration and fixture on the Cloud host.

| Stage | Observation |
| --- | --- |
| Capture scheduling and buffering | The fixture is read before inference. The bridge offers 1,600 samples every 100 ms against an absolute monotonic deadline and calls tinyasr synchronously. In the traced baseline, wakeup error when the bridge could sleep was at most 1.1 ms and buffered event writes took 0.095 ms in total. A slow call to `push` delays the next block. There is no separate capture or decoder queue in this fixture harness. |
| Chunk sizing and API | The session takes arbitrary-sized 16 kHz mono f32 blocks, processes 40 ms frames, and retains partial frames until enough samples arrive or `finish` pads the remainder. Silero consumes 32 ms blocks. The pinned TZF7 reports a 320 ms causal model chunk. Changing the caller from 100 ms to 40 ms did not remove stalls in the scoped test. The existing `push` and `finish` calls match the upstream session contract. |
| Ingestion compute | The profiled one-thread baseline spent 2,319 ms in causal acceptance and 2,003 ms in 11 periodic full-context passes. Most measured full-pass time was encoder work. VAD accounted for about 20 ms including the residual frame processed at finish. This work runs inline, which explains block backlog despite timely wakeups. The trace includes causal/VAD work from the residual frame. |
| Finalization | In the profiled baseline, `finish` took 1,390 ms. It spent 184 ms on the residual frame, 669 ms on the causal flush that pads with at least one second of silence, 325 ms on the final full-context pass, and 210 ms on `close_last` and its end-of-turn inference. The final full-context pass spent 269 ms in the encoder and 55 ms in beam search. |
| Build and Cloud CPU | tinyasr used Cargo release (optimization level 3, thin LTO), the Rust CLI and bridge used optimization level 3, and the original live session used one calling thread. The guest exposed five logical CPUs with a four-CPU quota. Tests used CPUs 1–4. The cgroup throttled-time counter did not increase during the measured trials. Cloud timings varied between runs. Host contention and physical-device performance remain unmeasured. |

The bridge now gives live STT two threads and enables tinyasr's low-CPU mode. This makes periodic refreshes less frequent and uses greedy search for them. The final beam stays at 4. The upstream build and 100 ms paced input are the same. Stage timings came from an instrumented scratch copy of the pinned upstream source. The comparison uses uninstrumented release executables. [tinyasr live session](https://github.com/dkaraush/tinyasr/blob/c2e03f26442ab2e4b9e14c3919a85eede2f86d84/src/session.rs), [tinyasr causal stream](https://github.com/dkaraush/tinyasr/blob/c2e03f26442ab2e4b9e14c3919a85eede2f86d84/src/model.rs)

Three interleaved runs per release build used the same pinned models, CPUs 1–4, and 4.950 s fixture. Values are medians. CPU time includes model load and inference.

| Metric | Before (1 thread, default) | After (2 threads, low CPU) |
| --- | ---: | ---: |
| First meaningful text | 465 ms | 558 ms |
| Peak block delivery lag per run | 829 ms | 364 ms |
| Ingestion complete after capture | 800 ms | 171 ms |
| Finish call after ingestion | 1,518 ms | 1,254 ms |
| Finalization complete after capture | 2,318 ms | 1,425 ms |
| Process CPU time | 6,481 ms | 7,611 ms |

All six runs committed the expected Thai words. The change reduced median block lag by 56% and finalization after capture by 39%, with later first text and 17% more process CPU time. The updated build's peak block lag ranged from 320 to 617 ms, so all three runs exceeded the 100 ms keep-up limit. The separately extracted package also passed the paced transcript check and exceeded that limit. The historical Cloud run and the controlled comparison are reported separately because timings varied. Recognition quality beyond this fixture remains open. See the GitHub Actions matrix above for native runner results. [Trial and profiling data](results/phase-0.1-paced-stt-linux-x86_64-cloud.json)
