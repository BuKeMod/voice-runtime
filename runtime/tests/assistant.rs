use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use serde_json::{Value, json};
use tower::ServiceExt;
use voice_runtime::{LlmProvider, MockLlm, ReplyError, ReplyStream, assistant_router};

fn reply(body: Value) -> Request<Body> {
    Request::post("/v1/assistant/reply")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn body_json(router: axum::Router, request: Request<Body>, status: StatusCode) -> Value {
    let response = router.oneshot(request).await.unwrap();
    assert_eq!(response.status(), status);
    if status == StatusCode::OK {
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    }
    serde_json::from_slice(&to_bytes(response.into_body(), 8192).await.unwrap()).unwrap()
}

#[tokio::test]
async fn serves_assistant_assets_and_deterministic_replies() {
    let router = assistant_router(MockLlm);
    for (path, mime) in [
        ("/", "text/html"),
        ("/assistant.css", "text/css"),
        ("/assistant.mjs", "text/javascript"),
        ("/turn.mjs", "text/javascript"),
        ("/capture.mjs", "text/javascript"),
        ("/wav.mjs", "text/javascript"),
        ("/pcm-worklet.mjs", "text/javascript"),
    ] {
        let response = router
            .clone()
            .oneshot(Request::get(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            response.headers()[header::CONTENT_TYPE]
                .to_str()
                .unwrap()
                .starts_with(mime)
        );
        assert!(
            !to_bytes(response.into_body(), 16 * 1024)
                .await
                .unwrap()
                .is_empty()
        );
    }

    for (transcript, expected) in [
        (" สวัสดี ", "สวัสดีครับ"),
        ("วันนี้อากาศดี", "ได้รับข้อความแล้วครับ"),
        ("วันนี้อากาศดี", "ได้รับข้อความแล้วครับ"),
    ] {
        let response = body_json(
            router.clone(),
            reply(json!({"transcript": transcript})),
            StatusCode::OK,
        )
        .await;
        assert_eq!(response, json!({"text": expected}));
    }
}

#[tokio::test]
async fn validates_reply_requests_and_accepts_a_replacement_provider() {
    struct Stub;
    impl LlmProvider for Stub {
        fn reply<'a>(&'a self, transcript: &'a str) -> ReplyStream<'a> {
            let result = if transcript == "fail" {
                Err(ReplyError::Failed)
            } else {
                Ok(transcript.into())
            };
            Box::pin(futures_util::stream::iter([Ok("reply to ".into()), result]))
        }
    }
    let router = assistant_router(Stub);
    let success = body_json(
        router.clone(),
        reply(json!({"transcript":" test "})),
        StatusCode::OK,
    )
    .await;
    assert_eq!(success["text"], "reply to test");
    for (input, status, code) in [
        (
            json!({"transcript":" "}),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            json!({"transcript":"a".repeat(4001)}),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            json!({"transcript":"ก".repeat(6000)}),
            StatusCode::PAYLOAD_TOO_LARGE,
            "body_too_large",
        ),
        (
            json!({"transcript":"ok","model":"other"}),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            json!({"transcript":"fail"}),
            StatusCode::BAD_GATEWAY,
            "reply_failed",
        ),
    ] {
        let error = body_json(router.clone(), reply(input), status).await;
        assert_eq!(error["error"]["code"], code);
        assert!(!error.to_string().contains("private provider diagnostic"));
    }
}

#[test]
fn openai_startup_fails_closed_without_logging_private_settings() {
    for (opt_in, timeout, expected) in [
        ("false", "5", "ALLOW_EXTERNAL"),
        ("true", "0", "CONNECT_TIMEOUT_SECS"),
    ] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_voice-runtime"))
            .env("RUST_LOG", "trace")
            .env("VOICE_LLM_PROVIDER", "openai")
            .env("VOICE_LLM_BASE_URL", "https://private-sentinel.example/v1")
            .env("VOICE_LLM_ALLOW_EXTERNAL", opt_in)
            .env("VOICE_LLM_API_KEY", "key-sentinel")
            .env("VOICE_LLM_MODEL", "model-sentinel")
            .env("VOICE_LLM_SYSTEM_PROMPT", "prompt-sentinel")
            .env("VOICE_LLM_CONNECT_TIMEOUT_SECS", timeout)
            .output()
            .unwrap();
        assert!(!output.status.success());
        let logs = String::from_utf8([output.stdout, output.stderr].concat()).unwrap();
        assert!(!logs.contains("sentinel"));
        assert!(logs.contains(expected), "{logs}");
    }
}
