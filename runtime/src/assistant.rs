use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State, rejection::JsonRejection},
    http::header,
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::{
    StreamExt,
    stream::{self, BoxStream},
};
use serde::{Deserialize, Serialize};

use crate::http::ApiError;

pub(crate) const MAX_TRANSCRIPT_CHARS: usize = 4_000;

#[derive(Debug)]
pub enum ReplyError {
    Busy,
    Timeout,
    Failed,
}

pub type ReplyStream<'a> = BoxStream<'a, Result<String, ReplyError>>;

pub struct ConversationPair {
    pub user: String,
    pub assistant: String,
}

pub trait LlmProvider: Send + Sync {
    fn chunk_chars(&self) -> usize {
        80
    }

    fn total_timeout(&self) -> std::time::Duration {
        crate::config::DEFAULT_LLM_TOTAL
    }

    /// Stateless providers can ignore prior completed turns.
    fn reply_with_history<'a>(
        &'a self,
        _history: &'a [ConversationPair],
        transcript: &'a str,
    ) -> ReplyStream<'a> {
        self.reply(transcript)
    }

    /// Yield ordered fragments, end on success, and cancel when dropped.
    fn reply<'a>(&'a self, transcript: &'a str) -> ReplyStream<'a>;
}

impl LlmProvider for Arc<dyn LlmProvider> {
    fn chunk_chars(&self) -> usize {
        self.as_ref().chunk_chars()
    }

    fn reply_with_history<'a>(
        &'a self,
        history: &'a [ConversationPair],
        transcript: &'a str,
    ) -> ReplyStream<'a> {
        self.as_ref().reply_with_history(history, transcript)
    }

    fn total_timeout(&self) -> std::time::Duration {
        self.as_ref().total_timeout()
    }

    fn reply<'a>(&'a self, transcript: &'a str) -> ReplyStream<'a> {
        self.as_ref().reply(transcript)
    }
}

pub struct MockLlm;

impl LlmProvider for MockLlm {
    fn reply<'a>(&'a self, transcript: &'a str) -> ReplyStream<'a> {
        let response = if transcript.contains("สวัสดี") {
            "สวัสดีครับ"
        } else {
            "ได้รับข้อความแล้วครับ"
        };
        Box::pin(stream::iter([Ok(response.into())]))
    }
}

pub(crate) async fn collect_reply(mut stream: ReplyStream<'_>) -> Result<String, ReplyError> {
    let mut text = String::new();
    while let Some(fragment) = stream.next().await {
        text.push_str(&fragment?);
    }
    Ok(text)
}

pub fn assistant_router(provider: impl LlmProvider + 'static) -> Router {
    let provider: Arc<dyn LlmProvider> = Arc::new(provider);
    Router::new()
        .route(
            "/",
            get(|| async {
                asset(
                    "text/html; charset=utf-8",
                    include_str!("../web/index.html"),
                )
            }),
        )
        .route(
            "/assistant.css",
            get(|| async {
                asset(
                    "text/css; charset=utf-8",
                    include_str!("../web/assistant.css"),
                )
            }),
        )
        .route(
            "/assistant.mjs",
            get(|| async { script(include_str!("../web/assistant.mjs")) }),
        )
        .route(
            "/turn.mjs",
            get(|| async { script(include_str!("../web/turn.mjs")) }),
        )
        .route(
            "/realtime.mjs",
            get(|| async { script(include_str!("../web/realtime.mjs")) }),
        )
        .route(
            "/capture.mjs",
            get(|| async { script(include_str!("../web/capture.mjs")) }),
        )
        .route(
            "/wav.mjs",
            get(|| async { script(include_str!("../web/wav.mjs")) }),
        )
        .route(
            "/pcm-worklet.mjs",
            get(|| async { script(include_str!("../web/pcm-worklet.mjs")) }),
        )
        .route(
            "/v1/assistant/reply",
            post(reply).layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .layer(middleware::from_fn(crate::http::log_request))
        .with_state(provider)
}

fn asset(content_type: &'static str, content: &'static str) -> Response {
    ([
        (header::CONTENT_TYPE, content_type),
        (header::CONTENT_SECURITY_POLICY, "default-src 'self'; media-src 'self' blob:; base-uri 'none'; frame-ancestors 'none'"),
    ], content).into_response()
}

fn script(source: &'static str) -> Response {
    asset("text/javascript; charset=utf-8", source)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Transcript {
    transcript: String,
}

#[derive(Serialize)]
struct Reply {
    text: String,
}

async fn reply(
    State(provider): State<Arc<dyn LlmProvider>>,
    request: Result<Json<Transcript>, JsonRejection>,
) -> Result<impl IntoResponse, ApiError> {
    let Json(request) =
        request.map_err(|e| ApiError::body(e.status(), "Expected a JSON transcript"))?;
    let transcript = request.transcript.trim();
    if transcript.is_empty() || transcript.chars().count() > MAX_TRANSCRIPT_CHARS {
        return Err(ApiError::invalid(
            "Transcript must contain 1 to 4,000 characters",
            Some("transcript"),
        ));
    }
    let text = collect_reply(provider.reply(transcript))
        .await
        .map_err(ApiError::reply)?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(Reply { text })))
}
