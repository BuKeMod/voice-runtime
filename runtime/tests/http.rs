use std::{
    future::{Future, poll_fn},
    io::Cursor,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    task::Poll,
    time::Duration,
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
    response::Response,
};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tower::ServiceExt;
use voice_runtime::{Limits, ProviderError, SttProvider, TtsProvider, Workers, start};

struct SpeechStub;
impl TtsProvider for SpeechStub {
    fn synthesize(&mut self, _: &str) -> Result<Vec<f32>, ProviderError> {
        Ok(vec![0.25, -0.25])
    }
}

struct TranscriptStub;
impl SttProvider for TranscriptStub {
    fn transcribe(&mut self, samples: &[f32]) -> Result<String, ProviderError> {
        assert_eq!(samples, [0.5, -0.5]);
        Ok("สวัสดี".into())
    }
}

fn wav(rate: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    let spec = hound::WavSpec {
        sample_rate: rate,
        channels: 1,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::new(Cursor::new(&mut bytes), spec).unwrap();
    writer.write_sample(16384_i16).unwrap();
    writer.write_sample(-16384_i16).unwrap();
    writer.finalize().unwrap();
    bytes
}

fn form(audio: &[u8], fields: &[(&str, &str)]) -> Request<Body> {
    let mut data = Vec::new();
    for (name, value) in fields {
        data.extend_from_slice(format!(
            "--voice-boundary\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
        ).as_bytes());
    }
    data.extend_from_slice(b"--voice-boundary\r\nContent-Disposition: form-data; name=\"file\"; filename=\"test.wav\"\r\nContent-Type: audio/wav\r\n\r\n");
    data.extend_from_slice(audio);
    data.extend_from_slice(b"\r\n--voice-boundary--\r\n");
    Request::post("/v1/audio/transcriptions")
        .header(
            header::CONTENT_TYPE,
            "multipart/form-data; boundary=voice-boundary",
        )
        .body(Body::from(data))
        .unwrap()
}

fn transcription() -> Request<Body> {
    form(&wav(16_000), &[("model", "tinyasr-th-lo")])
}

fn speech_with(value: Value) -> Request<Body> {
    Request::post("/v1/audio/speech")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(value.to_string()))
        .unwrap()
}

fn speech() -> Request<Body> {
    speech_with(json!({"model":"capy-nano-tts","input":"สวัสดี","voice":"clean_male"}))
}

async fn json_body(response: Response) -> Value {
    let buffer = to_bytes(response.into_body(), 65_536).await.unwrap();
    serde_json::from_slice(&buffer).unwrap()
}

async fn stubs(limits: Limits) -> (Router, Workers) {
    start(limits, || Ok(TranscriptStub), || Ok(SpeechStub))
        .await
        .unwrap()
}

#[tokio::test]
async fn exposes_models_and_both_audio_response_formats() {
    let (router, workers) = stubs(Limits::default()).await;
    for endpoint in ["/health", "/v1/models"] {
        let response = router
            .clone()
            .oneshot(Request::get(endpoint).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = json_body(response).await;
        if endpoint == "/health" {
            assert_eq!(body["status"], "ok");
        } else {
            assert_eq!(body["data"][0]["id"], "tinyasr-th-lo");
            assert_eq!(body["data"][1]["id"], "capy-nano-tts");
        }
    }

    let response = router.clone().oneshot(transcription()).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["text"], "สวัสดี");

    let response = router
        .clone()
        .oneshot(form(
            &wav(16_000),
            &[
                ("model", "tinyasr-th-lo"),
                ("language", "th"),
                ("response_format", "text"),
            ],
        ))
        .await
        .unwrap();
    assert!(
        response.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/plain")
    );
    assert_eq!(
        to_bytes(response.into_body(), 1024).await.unwrap().as_ref(),
        "สวัสดี".as_bytes()
    );

    let response = router.clone().oneshot(speech()).await.unwrap();
    assert_eq!(response.headers()[header::CONTENT_TYPE], "audio/wav");
    let bytes = to_bytes(response.into_body(), 1024).await.unwrap();
    let wav = hound::WavReader::new(Cursor::new(bytes)).unwrap();
    assert_eq!(wav.spec().sample_rate, 24_000);
    assert_eq!(wav.duration(), 2);

    let response = router
        .oneshot(speech_with(json!({
            "model":"capy-nano-tts","input":"สวัสดี","voice":"clean_male","response_format":"pcm"
        })))
        .await
        .unwrap();
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "application/octet-stream"
    );
    assert_eq!(
        to_bytes(response.into_body(), 1024).await.unwrap().as_ref(),
        &[0, 32, 0, 224]
    );
    workers.join().await.unwrap();
}

#[tokio::test]
async fn rejects_invalid_inputs_and_enforces_limits_with_json_errors() {
    let (router, workers) = stubs(Limits {
        body_bytes: 1024,
        ..Limits::default()
    })
    .await;
    let cases = [
        (
            form(&wav(8_000), &[("model", "tinyasr-th-lo")]),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            form(b"bad wav", &[("model", "tinyasr-th-lo")]),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            form(
                &wav(16_000),
                &[("model", "tinyasr-th-lo"), ("model", "tinyasr-th-lo")],
            ),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            form(&wav(16_000), &[("model", "missing")]),
            StatusCode::NOT_FOUND,
            "model_not_found",
        ),
        (
            form(&[0; 1800], &[("model", "tinyasr-th-lo")]),
            StatusCode::PAYLOAD_TOO_LARGE,
            "body_too_large",
        ),
        (
            speech_with(
                json!({"model":"capy-nano-tts","input":"x".repeat(1800),"voice":"clean_male"}),
            ),
            StatusCode::PAYLOAD_TOO_LARGE,
            "body_too_large",
        ),
        (
            speech_with(json!({"model":"capy-nano-tts","input":"hello","voice":"clean_male"})),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            speech_with(
                json!({"model":"capy-nano-tts","input":"สวัสดี","voice":"clean_male","speed":2}),
            ),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            Request::post("/v1/audio/speech")
                .body(Body::from("wrong media type"))
                .unwrap(),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "invalid_content_type",
        ),
        (
            Request::post("/v1/audio/transcriptions")
                .header(header::CONTENT_TYPE, "multipart/form-data")
                .body(Body::empty())
                .unwrap(),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            Request::get("/v1/audio/speech")
                .body(Body::empty())
                .unwrap(),
            StatusCode::METHOD_NOT_ALLOWED,
            "method_not_allowed",
        ),
        (
            Request::get("/missing").body(Body::empty()).unwrap(),
            StatusCode::NOT_FOUND,
            "not_found",
        ),
    ];
    for (request, status, code) in cases {
        let response = router.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), status);
        assert_eq!(json_body(response).await["error"]["code"], code);
    }
    drop(router);
    workers.join().await.unwrap();
}

#[derive(Default)]
struct Gate(Mutex<bool>, Condvar);

impl Gate {
    fn release(&self) {
        *self.0.lock().unwrap() = true;
        self.1.notify_all();
    }
}

struct ReleaseOnDrop(Arc<Gate>);
impl Drop for ReleaseOnDrop {
    fn drop(&mut self) {
        self.0.release();
    }
}

struct GatedStt {
    entered: Option<oneshot::Sender<()>>,
    gate: Arc<Gate>,
    calls: Arc<AtomicUsize>,
}

impl SttProvider for GatedStt {
    fn transcribe(&mut self, _: &[f32]) -> Result<String, ProviderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some(entered) = self.entered.take() {
            let _ = entered.send(());
            let state = self.gate.0.lock().unwrap();
            let _guard = self.gate.1.wait_while(state, |ready| !*ready).unwrap();
        }
        Ok("สวัสดี".into())
    }
}

#[tokio::test]
async fn saturates_one_lane_and_keeps_the_other_available() {
    let gate = Arc::new(Gate::default());
    let _release_on_drop = ReleaseOnDrop(gate.clone());
    let (entered, waiting) = oneshot::channel();
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let worker_gate = gate.clone();
    let loads = Arc::new(AtomicUsize::new(0));
    let init = loads.clone();
    let (router, workers) = start(
        Limits {
            queue_capacity: 1,
            ..Limits::default()
        },
        move || {
            init.fetch_add(1, Ordering::SeqCst);
            Ok(GatedStt {
                entered: Some(entered),
                gate: worker_gate,
                calls: count,
            })
        },
        || Ok(SpeechStub),
    )
    .await
    .unwrap();
    let active = tokio::spawn(router.clone().oneshot(transcription()));
    tokio::time::timeout(Duration::from_secs(3), waiting)
        .await
        .unwrap()
        .unwrap();
    let mut queued = Box::pin(router.clone().oneshot(transcription()));
    poll_fn(|cx| {
        assert!(queued.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;

    let rejected = router.clone().oneshot(transcription()).await.unwrap();
    assert_eq!(rejected.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(rejected.headers()[header::RETRY_AFTER], "1");
    assert_eq!(json_body(rejected).await["error"]["code"], "queue_full");

    let independent =
        tokio::time::timeout(Duration::from_secs(3), router.clone().oneshot(speech()))
            .await
            .unwrap()
            .unwrap();
    assert_eq!(independent.status(), StatusCode::OK);
    gate.release();

    assert_eq!(active.await.unwrap().unwrap().status(), StatusCode::OK);
    assert_eq!(queued.await.unwrap().status(), StatusCode::OK);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(loads.load(Ordering::SeqCst), 1);
    drop(router);
    workers.join().await.unwrap();
}

#[tokio::test]
async fn initialization_failure_does_not_start_http_and_releases_initialized_provider() {
    struct DropProbe(Arc<AtomicUsize>);
    impl SttProvider for DropProbe {
        fn transcribe(&mut self, _: &[f32]) -> Result<String, ProviderError> {
            panic!("provider must not receive a request")
        }
    }
    impl Drop for DropProbe {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let tts_called = Arc::new(AtomicUsize::new(0));
    let called = tts_called.clone();
    let failed = start(
        Limits::default(),
        || Err::<TranscriptStub, _>("model missing".into()),
        move || {
            called.fetch_add(1, Ordering::SeqCst);
            Ok(SpeechStub)
        },
    )
    .await
    .err()
    .unwrap();
    assert_eq!(failed, "stt: model missing");
    assert_eq!(tts_called.load(Ordering::SeqCst), 0);

    let drops = Arc::new(AtomicUsize::new(0));
    let count = drops.clone();
    let failed = start(
        Limits::default(),
        move || Ok(DropProbe(count)),
        || Err::<SpeechStub, _>("voice missing".into()),
    )
    .await
    .err()
    .unwrap();
    assert_eq!(failed, "tts: voice missing");
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn timeout_expires_the_queued_job_without_interrupting_active_inference() {
    let gate = Arc::new(Gate::default());
    let _release_on_drop = ReleaseOnDrop(gate.clone());
    let worker_gate = gate.clone();
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let (entered, waiting) = oneshot::channel();
    let (router, workers) = start(
        Limits {
            queue_capacity: 1,
            ..Limits::default()
        },
        move || {
            Ok(GatedStt {
                entered: Some(entered),
                gate: worker_gate,
                calls: count,
            })
        },
        || Ok(SpeechStub),
    )
    .await
    .unwrap();

    let active = tokio::spawn(router.clone().oneshot(transcription()));
    tokio::time::timeout(Duration::from_secs(3), waiting)
        .await
        .unwrap()
        .unwrap();
    tokio::time::pause();
    let mut queued = Box::pin(router.clone().oneshot(transcription()));
    poll_fn(|cx| {
        assert!(queued.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;
    assert_eq!(
        router
            .clone()
            .oneshot(transcription())
            .await
            .unwrap()
            .status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    tokio::time::advance(Duration::from_secs(31)).await;
    for response in [active.await.unwrap().unwrap(), queued.await.unwrap()] {
        assert_eq!(response.status(), StatusCode::GATEWAY_TIMEOUT);
        assert_eq!(
            json_body(response).await["error"]["code"],
            "request_timeout"
        );
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    gate.release();
    drop(router);
    workers.join().await.unwrap();
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "expired work reached inference"
    );
}
