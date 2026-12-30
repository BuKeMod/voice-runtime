# Voice Runtime

A local CPU voice server built with Rust, Axum and Tokio. It uses the pinned tinyasr Thai/Lao model for Thai transcription and the Capy Nano TTS CPU model for Thai speech. Each model loads once per server process. Blocking inference runs on two dedicated threads, one per provider.

## Prepare and run

Use Rust 1.95.0, Python 3.11+, curl, FFmpeg, a native C toolchain, and Node.js 24 for the local Thai text frontend. Linux and macOS also use tar. On Windows, run the setup and build from an x64 Visual Studio Developer Command Prompt with the MSVC C toolchain. Install the matching MSVC redistributable if it is absent on a Windows runtime machine.

From the repository root:

```sh
python3 scripts/prepare.py
python3 scripts/build-runtime.py build
./runtime/target/release/voice-runtime
```

On Windows run `runtime\target\release\voice-runtime.exe`. The setup downloads the same pinned models and CPU ONNX Runtime as Phase 0.1, verifies their digests and leaves them under `.phase0/`. The Linux and macOS builds link to the prepared ONNX Runtime library directory. The Windows build copies its DLLs beside the executable. Build again after relocating the Unix workspace, or configure the loader to find the matching library. The HTTP server and Thai frontend work offline after preparation.

The default address is `127.0.0.1:8080`. The server has no built-in authentication. Keep the default loopback binding for direct use.

## Push-to-talk assistant

Open [http://127.0.0.1:8080/](http://127.0.0.1:8080/) in a browser with AudioWorklet support. Grant microphone access, hold the mic button or focus it and hold Space, speak Thai, then release to send. The browser converts the recording to 16 kHz mono signed 16-bit PCM WAV. It sends the WAV to STT, submits the transcript to the local mock, and sends the mock reply to TTS.

The page shows the transcript, deterministic reply, and elapsed time for transcription, reply and synthesis. Timings include the local HTTP exchange. The mic stays locked through processing and playback. Use **Skip audio** to finish early, or the audio controls if the browser blocks autoplay. Recordings stop at 30 seconds. The most recent 12 turns live in the tab. Reloading clears them.

### Manual browser acceptance checklist

Use a physical microphone and speakers or headphones on localhost. The automated checks below use a synthetic fixture.

- [ ] Grant access and hold to record a short Thai utterance. Release and confirm that the microphone indicator goes out before the transcript and reply appear.
- [ ] Repeat with the Space key while the microphone button has focus. Check that a second press during processing, playback or paused audio starts no recording.
- [ ] Hear the reply. If playback is blocked, use Play or Skip audio and verify that another turn is possible.
- [ ] Release while the permission prompt is open. Grant permission and verify that the recording is discarded, the mic indicator goes out, and no turn is sent. Deny permission separately and verify that an error appears.
- [ ] Move focus away or hide the tab while recording and verify cancellation. Hold through the 30-second limit and verify that it stops and submits once.
- [ ] Check that all three stage timings appear and that reloading clears the conversation.

## HTTP API

| Method and path | Supported request | Response |
| --- | --- | --- |
| `GET /health` | None | `{"status":"ok"}` when both inference workers are available |
| `GET /v1/models` | None | OpenAI-shaped model list containing `tinyasr-th-lo` and `capy-nano-tts` |
| `POST /v1/audio/transcriptions` | Multipart `file` and `model=tinyasr-th-lo`. Optional `language=th` and `response_format=json\|text` | `{"text":"..."}` by default or UTF-8 plain text |
| `POST /v1/assistant/reply` | JSON with a non-empty `transcript` of up to 4,000 characters | `{"text":"..."}` containing a deterministic Thai mock reply |
| `POST /v1/audio/speech` | JSON `model=capy-nano-tts`, `voice=clean_male` and Thai `input`. Optional `response_format=wav\|pcm` and `speed=1` | Mono 24 kHz signed 16-bit PCM as WAV by default, or raw little-endian PCM |

Transcription accepts mono 16 kHz signed 16-bit PCM WAV up to 30 seconds. Speech accepts up to 500 characters of Thai text with spaces and digits, and limits the resulting phoneme sequence to 512 IDs. The offline dictionary frontend supports Thai. Inputs outside its model vocabulary receive a JSON error. Requests that supply unsupported parameters, languages, voices or codecs produce an error. These endpoints return complete results for each HTTP request.

```sh
curl http://127.0.0.1:8080/v1/models

curl http://127.0.0.1:8080/v1/audio/transcriptions \
  -F model=tinyasr-th-lo -F language=th -F file=@speech.wav

curl http://127.0.0.1:8080/v1/audio/speech \
  -H 'Content-Type: application/json' \
  -d '{"model":"capy-nano-tts","voice":"clean_male","input":"สวัสดีครับ","response_format":"wav"}' \
  --output speech.wav
```

Errors use an `error` object with `message`, `type`, `param` and `code`. Invalid inputs return 400, unknown models return 404, oversized bodies return 413, and unsupported content types return 415. A full queue returns 429 with `Retry-After: 1`. Worker or inference failures use 503 or 500, and the request deadline returns 504.

## Configuration

Set environment variables before starting the server.

| Variable | Default | Meaning |
| --- | --- | --- |
| `VOICE_BIND` | `127.0.0.1:8080` | IP address and port |
| `VOICE_ASSETS` | `.phase0` | Root of the prepared assets |
| `VOICE_NODE` | `node` | Node.js executable used for the persistent Thai frontend |
| `VOICE_G2P_SCRIPT` | `scripts/thai-g2p.mjs` | Local Thai frontend script |
| `VOICE_QUEUE_CAPACITY` | `4` | Queued requests per provider, in addition to one active job. Range 1–64 |
| `VOICE_MAX_BODY_BYTES` | `2097152` | Maximum body size per audio request. Range 1,024–8,388,608 |
| `VOICE_REQUEST_TIMEOUT_SECS` | `30` | Deadline covering request body, queue and response. Range 1–300 seconds |
| `RUST_LOG` | `info` | Filter for structured JSON logs |

The server waits for both providers before serving HTTP. Ctrl+C or Unix SIGTERM stops new connections and drains accepted HTTP work. A native inference call already in progress is allowed to return even if its request expires or disconnects. Queued jobs with closed reply channels are skipped. The health endpoint reports worker availability. Request logs include route, status and elapsed time.

## Verify

```sh
python3 scripts/build-runtime.py test
node runtime/tests/browser.mjs
python3 scripts/smoke-runtime.py
```

The smoke test uses the built server and the existing pinned fixture to check the full STT → mock reply → TTS flow. Node.js tests cover WAV encoding and turn state. See [HANDOFF.md](HANDOFF.md) for the verification record and [PLAN.md](PLAN.md) for phase acceptance criteria.
