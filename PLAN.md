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

## Phase 4 — Real LLM Integration

**Approved through 4.5A.1 speech integration only.** Real-provider acceptance and subsequent phases require separate owner approval. Baseline is main at `d79305d`. Phases 0–3.5 stay closed. Keep mock, loopback binding and push-to-talk as defaults. Only the LLM may use a configured network endpoint. Keep tinyasr, Thai G2P and Capy local. No database, persistent memory, RAG, MCP, tools, embedded LLM, barge-in or unrelated refactoring.

### 4.1 — One provider and an explicit network boundary

**Implemented and verified locally.** Mock remains the default. The server validates active provider settings at startup.

- Replace synchronous `LlmProvider::reply` with one asynchronous, cancellable stream of ordered text fragments and a success or typed failure. Mock yields its existing answer once. Construct one provider in `main.rs` and share it between `assistant_router` and `Runtime`. Remove the direct mock call in `realtime.rs`. Keep socket state out of the provider and network waits off both native workers.
- Extend `config.rs` with server environment settings. Under `VOICE_LLM_`, use `PROVIDER=mock|openai` (default mock), `BASE_URL` (API root including any version path), `MODEL`, optional `API_KEY`, `ALLOW_EXTERNAL=false`, `STREAM=true`, `SYSTEM_PROMPT`, `MAX_TOKENS=256` (1–4,096), `MAX_REPLY_CHARS=500` (1–4,000), `CHUNK_CHARS=80` (1–500), `CONNECT_TIMEOUT_SECS=5`, `FIRST_TOKEN_TIMEOUT_SECS=30`, `IDLE_TIMEOUT_SECS=15` and `TOTAL_TIMEOUT_SECS=120` (each 1–300). Mock ignores endpoint settings and makes no requests. Require explicit root and model for openai. Fail startup on invalid active settings without echoing values.
- Accept HTTP or verified HTTPS to literal loopback IPs. Treat every other host, including DNS names and LAN addresses, as external. Require both explicit external opt-in and verified HTTPS, with a nonempty bearer key. Reject userinfo, query and fragment. Disable redirects and ambient proxies. No default cloud URL, discovery, automatic fallback or client overrides. Document that even a loopback gateway can forward data and must be trusted.
- Send only the model, system instruction, bounded prior messages and current final text plus generation settings. Never send audio, partials or session identifiers. Keep the key in the server Authorization header only, remove it from the G2P child environment and keep prompt settings out of child processes. Log only fixed codes, route templates, status, counts and timing. Exclude values, headers, URLs, bodies, raw exceptions and conversation content from diagnostics, including verbose HTTP traces, child stderr and browser errors. Avoid the raw detail path in `ApiError::internal`.
- **Pass when** default startup needs no credentials or network, both paths use the same injected fake, invalid destinations fail before transmission, and tests verify child environment and redaction using sentinel secrets and text. Transport policy is enforced by the shared 4.2 client.

### 4.2 — Chat Completions and REST

**Implemented and verified against a loopback fixture.** Real provider validation remains in 4.5.

- Use one shared async `reqwest` client with JSON and Rustls. Disable proxy discovery, redirects and retries. Reuse Tokio, Serde and futures. POST once to the root plus `/chat/completions` with JSON `model`, ordered `messages` (system/user/assistant string content), `stream:true` and configured `max_tokens` (default 256). Forward a bearer key only when configured. Require this subset for local and cloud endpoints. Set `VOICE_LLM_STREAM=false` for a JSON-only provider. Accept either supported content type on the single request. Never resend a transcript to negotiate format.
- Require HTTP 200 and UTF-8. For `application/json`, require one index-zero choice with nonblank string `message.content` and `finish_reason:"stop"`. For `text/event-stream`, require the following stream contract. Parse SSE across arbitrary byte boundaries, LF/CRLF and multiline data. Ignore comments, role-only updates and usage-only frames. Accept one choice at index 0, string `delta.content`, then `finish_reason:"stop"` and `[DONE]`. Allow text with the stop event. Reject provider errors, unsupported actions, other finish reasons including length, text after stop, malformed data, premature EOF or empty output. Bound each event to 16 KiB and the entire response body in either mode to 256 KiB before buffering. Cap generated text at the configured reply limit (default 500 Unicode scalars) including punctuation. Fail on overflow without truncation.
- Default to concise spoken Thai without Markdown. Allow English technical terms and user-requested languages. Preserve Unicode reply text for display and history. Validate speech separately against the local voice. Keep direct speech validation unchanged. If the local voice cannot speak the language or the full REST reply exceeds the speech limit, preserve the visible response and report speech failure. Never silently remove words or use cloud speech.
- Apply independent LLM deadlines from request start. Connection including TLS defaults to 5 s. First content defaults to 30 s and includes headers. JSON must complete within this deadline. For SSE, only nonempty content resets the 15 s idle budget. The 120 s total cap always applies. Dropping the stream releases its slot and cancels pending I/O. Legacy realtime collects the full response before its single reply event and local speech.
- REST collects the bounded stream into one no-store `{text}` from `POST /v1/assistant/reply`. Preserve the 16 KiB body, trimmed 1–4,000 character transcript, error envelope and existing push-to-talk sequence through local speech and playback. Admit at most four active generations across REST and realtime, with no waiting queue. Return 429 `queue_full` on local saturation, 504 `request_timeout` on deadline, 502 `reply_failed` for upstream or invalid output, including upstream 401/429/5xx. Never relay provider details.
- **Pass when** a loopback fixture verifies path, optional auth and JSON, fragmented Thai bytes and SSE framing, limits at and above each cap, all failure classes and permit release. Existing mock, REST and push-to-talk tests must pass.

### 4.3 — Conversation lifetime

**Implemented and verified on localhost.** The session passes a read-only view of completed pairs to the provider. Only the session can commit a pair. REST and push-to-talk continue to send just the system prompt and current user message.

- One WebSocket session owns a deque of at most six complete user/assistant pairs or 8 KiB combined UTF-8 content, whichever limit is reached first. Evict oldest whole pairs first. If the latest pair alone exceeds the budget, clear prior context and retain none. Keep the system prompt (1–2,000 trimmed Unicode scalars) and current trimmed final (1–4,000 scalars) outside this budget. Send system first, pairs oldest first, current user last. Reject oversized finals before generation. Byte limits cannot guarantee a provider's token window.
- Stage the pair in the turn. Commit only after successful generation, synthesis, matching `played` and successful `done` write. Silence, cancellation, timeout, failure and stale input leave history unchanged. Discard on socket close, 60 s idle expiry or shutdown. Continuous turns share context. Fresh single-turn connections and reconnects start empty. REST and push-to-talk stay stateless across requests because they have no server session identity. Never infer identity from IP, browser or microphone reuse.
- **Pass when** captured fixture requests prove exact role order, prompt override, both eviction limits with Thai text, rollback on failed playback, two interleaved sockets with no leakage, empty reconnect and stateless REST.

### 4.4 — Incremental realtime speech

**Implemented.** A gated localhost SSE test with real Capy verified delivery before completion. See [the handoff](HANDOFF.md#phase-44--incremental-speech) for latency and test conditions. Physical playback and real LLM evaluation remain in 4.5.

- Preserve the original `start` contract by default (one full `reply` before PCM). Allow optional `stream:true` only on `start`. The embedded realtime client requests it in both modes. After a nonempty `final`, send one turn-tagged `reply_delta` with append-only `text` before each chunk's PCM. Concatenated deltas including separators equal the full reply. Send one authoritative `reply` replacing the preview after all chunks, then one `audio_end`, matching `played` after drain and one `done`. Silence still goes directly from empty final to done. No token-level UI protocol.
- Buffer across provider deltas. Prefer sentence punctuation or newline after 20 scalars, then whitespace at 60, otherwise use the last complete word within the configured chunk limit (default 80 Unicode scalars). Apply the cap even below these thresholds. Use Thai-aware word segmentation with lookahead across deltas. Grapheme boundaries alone cannot identify Thai words. Keep incomplete words until a confirmed boundary or clean end. Fail explicitly if a single word cannot fit. Flush the final short tail once. Validate each chunk against local speech rules. Bound chunk count by the reply character limit and require progress. Use ICU4X dictionary word boundaries with up to 16 additional scalars of lookahead before a forced cut. Require a grapheme boundary and keep leading Thai vowels with their consonants. If no safe cut fits, fail with `audio`. Preserve punctuation in the preview and history, replacing sentence and phrase separators with spaces for Capy only. Skip empty speech fragments. Unsupported speech stops the turn with the preview visible and no history commit.
- Split `Turn::speak` into per-chunk synthesis and once-per-turn completion. Submit one `TtsJob::Live` at a time, drain its ordered turn-prefixed PCM before the next job, and retain the native 512 phoneme limit. Stop polling upstream while a chunk is being spoken by the worker. Keep at most one current SSE event plus bounded reply state. Retain eight pending PCM chunks and fail on callback overflow. Pace PCM writes by 24 kHz sample duration with at most 3 s estimated lead, rebasing after gaps. Keep the browser's hard 5 s queue cap. Do not buffer a whole waveform to absorb stalls.
- Update `web/realtime.mjs` to accept PCM from the first delta, handle later deltas during playback and display text safely. Keep the microphone locked across gaps. Only matching completion after drain can restart continuous capture. Preserve explicit restart in single-turn mode.
- **Pass when** a gated fixture withholds the rest of the answer until the WebSocket client receives first PCM. Verify Thai marks and leading vowels split across deltas, punctuation, long unspaced text, short tails, exact concatenation, paced long playback, legacy ordering, single drain acknowledgement and no early restart.

### 4.5A — Integration readiness

**PASS for integration readiness only.** [Four-platform CI](https://github.com/BuKeMod/voice-runtime/actions/runs/52987163851) passed on `a72db4b`. No merge or real-provider acceptance. English G2P was deferred to 4.5A.1.

Review the cumulative changes from `d79305d`. Preserve the mock default and keep all provider tests on loopback. Require a passing existing four-target matrix on the candidate before claiming platform readiness. Verify real local STT and Capy with mock and fixture SSE, shutdown during stalled REST generation, bounded session history, ordered playback and failure rollback. See [readiness evidence and launch instructions](HANDOFF.md#phase-45a--integration-readiness).

- The pinned v0.2.5 model accepts phoneme IDs. At 4.5A the Thai-only frontend omitted upstream English G2P. Do not infer English quality from PCM generation.
- Retain ICU4X dictionary segmentation for Thai word boundaries. The measured macOS ARM64 release increase is about 3.71 MiB. Cross-target dependency resolution alone cannot establish runtime compatibility.

### 4.5A.1 — English and mixed-language speech

**Automated verification passed. Physical listening pending.** [All four targets](https://github.com/BuKeMod/voice-runtime/actions/runs/52992668435) passed on `9fe9637`. Owner approval is required before closing this milestone.

Keep Capy v0.2.5, clean_male and the existing offline Node process. Use the pinned misaki-js 0.2.0 US frontend for English phrases and the existing Thai frontend for Thai. Join phonemes in source order before vocabulary lookup with one pair of boundary IDs. Preserve Thai-only pronunciation, Thai STT, the mock default, the 500-character speech and 512-ID bounds, incremental playback, cancellation and history rollback.

- Verify digest-pinned US assets and license notices after relocation. Require non-silent 24 kHz mono WAVs for Thai, English and mixed text, plus ordered incremental delivery with English and mixed chunks on the four existing targets.
- Stop for physical listening acceptance. Check Thai tone preservation, English pronunciation and acronyms, language transitions, gaps, and stopping during playback. Real LLM acceptance remains separate.

### 4.5 — Release gate and deferred real-provider acceptance

- Keep LLM budgets independent of `VOICE_REQUEST_TIMEOUT_SECS`. From generation start enforce 5 s to connect, 30 s to first nonempty text, 15 s idle between text fragments while reading and 120 s total including downstream waits until generation ends (configurable). Heartbeats never reset these clocks. Retain the configured local deadline (default 30 s) per STT job and cumulatively for active synthesis across chunks, excluding waits for LLM text. Keep 2 s socket writes, separate 10 s playback acknowledgement and existing capture, session and worker limits.
- Keep reading controls during generation, pacing, synthesis and drain. Race pending work against cancellation, shutdown and deadlines. On REST disconnect or turn termination drop the HTTP stream, permit, queued work and PCM receiver. Native work already running may finish with output discarded. Ignore stale turn IDs and callbacks from previous sockets. No retry, resumption or mock substitution. Cancelling locally cannot retract transmitted text or audio already heard.
- Use existing realtime `busy`, `timeout`, `reply`, `provider` and `audio` error codes for admission, deadlines, LLM failures, native failures and invalid audio respectively. On partial failure stop scheduled sound, mark the turn failed and discard staged history. Send exactly one terminal `error`, `cancelled` or `done` when writable. Close on transport failure. Stop continuous mode on error or cancel and require fresh user action.
- **Pass when** deterministic tests cover stalled headers and streams, slow peers, queue saturation, cancellation before text, mid-stream, during PCM and drain, late events, shutdown and recovery. Verify concurrent REST audio remains usable. Run Rust and Node suites and real local STT/TTS smoke with mock and loopback SSE on all four existing targets. Record final-to-first-text and final-to-first-PCM separately without content. Manually verify Thai intelligibility, gaps, stop and five continuous turns plus both one-shot modes. Exercise a real local compatible endpoint with synthetic text. Verify external gating and TLS with controlled fixtures. Live cloud testing requires separate owner approval and synthetic input only.
- **Model selection and risks.** Select real models and hardware only after owner approval. Verify Thai word boundaries, mixed-language speech limitations, timeouts, and partial playback failures. External retention, cost and cancellation behavior depend on the chosen service. No external service is authorized by this plan.
