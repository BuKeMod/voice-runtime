use std::sync::Arc;
use std::time::Instant;

use axum::{
    Json, Router,
    extract::{
        DefaultBodyLimit, FromRequest, Multipart, Request, State, multipart::MultipartError,
    },
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::json;
use tokio::time::timeout;

use crate::{ProviderError, Runtime, STT_MODEL, TTS_MODEL, audio, worker::SubmitError};

const MAX_TEXT_CHARS: usize = 500;

pub fn router(runtime: Arc<Runtime>) -> Router {
    Router::new()
        .route("/v1/realtime", get(crate::realtime::upgrade))
        .route("/health", get(health))
        .route("/v1/models", get(models))
        .route("/v1/audio/transcriptions", post(transcriptions))
        .route("/v1/audio/speech", post(speech))
        .fallback(async || {
            ApiError::new(StatusCode::NOT_FOUND, "not_found", "Route not found", None)
        })
        .method_not_allowed_fallback(async || {
            ApiError::new(
                StatusCode::METHOD_NOT_ALLOWED,
                "method_not_allowed",
                "Method not allowed",
                None,
            )
        })
        .layer(DefaultBodyLimit::max(runtime.limits.body_bytes))
        .layer(middleware::from_fn(log_request))
        .with_state(runtime)
}

pub(crate) async fn log_request(request: Request, next: Next) -> Response {
    let method = request.method().clone();
    let route = request
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .map(|path| path.as_str().to_owned())
        .unwrap_or_else(|| "<unmatched>".into());
    let started = Instant::now();
    let response = next.run(request).await;
    tracing::info!(%method, %route, status = response.status().as_u16(),
                   elapsed_ms = started.elapsed().as_secs_f64() * 1000.0, "request completed");
    response
}

async fn health(State(runtime): State<Arc<Runtime>>) -> Result<Json<serde_json::Value>, ApiError> {
    if runtime.stt.0.is_closed() || runtime.tts.0.is_closed() {
        Err(ApiError::unavailable())
    } else {
        Ok(Json(json!({"status": "ok"})))
    }
}

async fn models() -> Json<serde_json::Value> {
    Json(json!({"object": "list", "data": [
        {"id": STT_MODEL, "object": "model", "created": 0, "owned_by": "local"},
        {"id": TTS_MODEL, "object": "model", "created": 0, "owned_by": "local"}
    ]}))
}

#[derive(Default)]
struct TranscriptionForm {
    model: Option<String>,
    language: Option<String>,
    format: Option<String>,
    file: Option<axum::body::Bytes>,
}

async fn transcriptions(
    State(runtime): State<Arc<Runtime>>,
    request: Request,
) -> Result<Response, ApiError> {
    let _admitted = runtime
        .stt_admission
        .try_acquire()
        .map_err(|_| ApiError::busy())?;
    timeout(
        runtime.limits.request_timeout,
        transcribe(&runtime, request),
    )
    .await
    .map_err(|_| ApiError::timeout())?
}

async fn transcribe(runtime: &Runtime, request: Request) -> Result<Response, ApiError> {
    if !request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("multipart/form-data"))
    {
        return Err(ApiError::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "invalid_content_type",
            "Expected multipart/form-data",
            None,
        ));
    }
    let mut multipart = Multipart::from_request(request, &())
        .await
        .map_err(|e| ApiError::body(e.into_response().status(), "Invalid multipart request"))?;
    let mut form = TranscriptionForm::default();
    while let Some(field) = multipart.next_field().await.map_err(ApiError::multipart)? {
        match field.name() {
            Some("file") if form.file.is_none() => {
                form.file = Some(field.bytes().await.map_err(ApiError::multipart)?)
            }
            Some("model") if form.model.is_none() => {
                form.model = Some(field.text().await.map_err(ApiError::multipart)?)
            }
            Some("language") if form.language.is_none() => {
                form.language = Some(field.text().await.map_err(ApiError::multipart)?)
            }
            Some("response_format") if form.format.is_none() => {
                form.format = Some(field.text().await.map_err(ApiError::multipart)?)
            }
            _ => {
                return Err(ApiError::invalid(
                    "Unsupported or duplicate multipart field",
                    None,
                ));
            }
        }
    }
    check_model(form.model.as_deref(), STT_MODEL)?;
    if !matches!(form.language.as_deref(), None | Some("th")) {
        return Err(ApiError::invalid(
            "Only Thai language code th is supported",
            Some("language"),
        ));
    }
    let plain = match form.format.as_deref() {
        None | Some("json") => false,
        Some("text") => true,
        _ => {
            return Err(ApiError::invalid(
                "Use json or text",
                Some("response_format"),
            ));
        }
    };
    let file = form
        .file
        .ok_or_else(|| ApiError::invalid("A WAV file is required", Some("file")))?;
    let samples =
        audio::decode_wav(&file).map_err(|error| ApiError::invalid(error, Some("file")))?;
    let text = runtime
        .stt
        .submit(crate::SttJob::File(samples))
        .await
        .map_err(ApiError::submit)?
        .text;
    if plain {
        Ok(text.into_response())
    } else {
        Ok(Json(json!({"text": text})).into_response())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpeechRequest {
    model: String,
    input: String,
    voice: String,
    response_format: Option<String>,
    speed: Option<f64>,
}

async fn speech(
    State(runtime): State<Arc<Runtime>>,
    request: Request,
) -> Result<Response, ApiError> {
    let _admitted = runtime
        .tts_admission
        .try_acquire()
        .map_err(|_| ApiError::busy())?;
    timeout(
        runtime.limits.request_timeout,
        synthesize(&runtime, request),
    )
    .await
    .map_err(|_| ApiError::timeout())?
}

pub(crate) fn valid_speech(text: &str) -> bool {
    let thai = |ch: char| ('\u{0e01}'..='\u{0e5b}').contains(&ch);
    text.chars().count() <= MAX_TEXT_CHARS
        && text.chars().any(|ch| thai(ch) || ch.is_ascii_alphabetic())
        && text.chars().all(|ch| {
            thai(ch)
                || ch.is_ascii_alphanumeric()
                || ch.is_whitespace()
                || ".,!?;:'’\"()-–—…".contains(ch)
        })
}

async fn synthesize(runtime: &Runtime, request: Request) -> Result<Response, ApiError> {
    let Json(request) = Json::<SpeechRequest>::from_request(request, &())
        .await
        .map_err(|e| {
            ApiError::body(
                e.status(),
                "Expected a JSON speech request with supported fields",
            )
        })?;
    check_model(Some(&request.model), TTS_MODEL)?;
    if request.voice != "clean_male" {
        return Err(ApiError::invalid("Use the clean_male voice", Some("voice")));
    }
    if request.speed.is_some_and(|speed| speed != 1.0) {
        return Err(ApiError::invalid(
            "Only speed 1 is supported",
            Some("speed"),
        ));
    }
    let format = match request.response_format.as_deref() {
        None | Some("wav") => ("audio/wav", true),
        Some("pcm") => ("application/octet-stream", false),
        _ => return Err(ApiError::invalid("Use wav or pcm", Some("response_format"))),
    };
    let text = request.input.trim();
    if !valid_speech(text) {
        return Err(ApiError::invalid(
            "Use up to 500 characters of Thai or English text",
            Some("input"),
        ));
    }
    let samples = runtime
        .tts
        .submit(crate::TtsJob::File(text.to_owned()))
        .await
        .map_err(ApiError::submit)?;
    let bytes = audio::encode_speech(samples, format.1).map_err(|_| ApiError::internal())?;
    Ok(([(header::CONTENT_TYPE, format.0)], bytes).into_response())
}

fn check_model(model: Option<&str>, expected: &str) -> Result<(), ApiError> {
    match model {
        Some(model) if model == expected => Ok(()),
        Some(_) => Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "model_not_found",
            "Model not found for this endpoint",
            Some("model"),
        )),
        None => Err(ApiError::invalid("A model is required", Some("model"))),
    }
}

pub(crate) struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: &'static str,
    param: Option<&'static str>,
}

impl ApiError {
    fn new(
        status: StatusCode,
        code: &'static str,
        message: &'static str,
        param: Option<&'static str>,
    ) -> Self {
        Self {
            status,
            code,
            message,
            param,
        }
    }
    pub(crate) fn invalid(message: &'static str, param: Option<&'static str>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_request", message, param)
    }
    pub(crate) fn body(status: StatusCode, message: &'static str) -> Self {
        match status {
            StatusCode::PAYLOAD_TOO_LARGE => Self::new(
                status,
                "body_too_large",
                "Request exceeds the body limit",
                None,
            ),
            StatusCode::UNSUPPORTED_MEDIA_TYPE => {
                Self::new(status, "invalid_content_type", message, None)
            }
            _ => Self::invalid(message, None),
        }
    }
    fn multipart(error: MultipartError) -> Self {
        Self::body(error.status(), "Invalid multipart request")
    }
    fn busy() -> Self {
        Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            "queue_full",
            "Inference queue is full",
            None,
        )
    }
    fn timeout() -> Self {
        Self::new(
            StatusCode::GATEWAY_TIMEOUT,
            "request_timeout",
            "Request exceeded the configured deadline",
            None,
        )
    }
    fn unavailable() -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "worker_unavailable",
            "Inference worker is unavailable",
            None,
        )
    }
    pub(crate) fn reply(error: crate::ReplyError) -> Self {
        match error {
            crate::ReplyError::Busy => Self::busy(),
            crate::ReplyError::Timeout => Self::timeout(),
            crate::ReplyError::Failed => Self::new(
                StatusCode::BAD_GATEWAY,
                "reply_failed",
                "Reply generation failed",
                None,
            ),
        }
    }
    fn internal() -> Self {
        tracing::error!("inference failed");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "inference_failed",
            "Inference failed",
            None,
        )
    }
    fn submit(error: SubmitError) -> Self {
        match error {
            SubmitError::Full => Self::busy(),
            SubmitError::Closed => Self::unavailable(),
            SubmitError::Provider(ProviderError::InvalidInput(message)) => {
                Self::invalid(message, Some("input"))
            }
            SubmitError::Provider(ProviderError::Failed(_)) => Self::internal(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let kind = match self.status {
            StatusCode::TOO_MANY_REQUESTS => "rate_limit_error",
            status if status.is_server_error() => "server_error",
            _ => "invalid_request_error",
        };
        let mut response = (
            self.status,
            Json(json!({"error": {
                "message": self.message, "type": kind, "param": self.param, "code": self.code
            }})),
        )
            .into_response();
        if self.status == StatusCode::TOO_MANY_REQUESTS {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, header::HeaderValue::from_static("1"));
        }
        response
    }
}
