use crate::ReplyError::{Busy, Failed, Timeout};
use crate::{ConversationPair, LlmProvider, OpenAiConfig, ReplyError, ReplyStream};
use axum::body::Bytes;
use futures_util::{TryStreamExt, stream};
use reqwest::{Client, Response, header};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{
    sync::{Semaphore, SemaphorePermit},
    time::{Instant, timeout_at},
};

const MAX_BODY: usize = 256 * 1024;
const MAX_EVENT: usize = 16 * 1024;

pub struct OpenAi {
    client: Client,
    config: OpenAiConfig,
    slots: Semaphore,
}

impl OpenAi {
    pub fn new(mut config: OpenAiConfig) -> Result<Self, &'static str> {
        let mut path = config
            .base_url
            .path_segments_mut()
            .map_err(|_| "Invalid LLM endpoint")?;
        path.pop_if_empty().push("chat").push("completions");
        drop(path);
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(config.connect_timeout)
            .build()
            .map_err(|_| "LLM client initialization failed")?;
        Ok(Self {
            client,
            config,
            slots: Semaphore::new(4),
        })
    }

    async fn start(
        &self,
        history: &[ConversationPair],
        transcript: &str,
    ) -> Result<Generation<'_>, ReplyError> {
        let permit = self.slots.try_acquire().map_err(|_| Busy)?;
        let config = &self.config;
        let now = Instant::now();
        let total = now + config.total_timeout;
        let deadline = total.min(now + config.first_token_timeout);
        let transcript = transcript.trim();
        if !(1..=crate::assistant::MAX_TRANSCRIPT_CHARS).contains(&transcript.chars().count()) {
            return Err(Failed);
        }
        let mut messages = vec![json!({"role":"system", "content":config.system_prompt})];
        for pair in history {
            messages.push(json!({"role":"user", "content":pair.user}));
            messages.push(json!({"role":"assistant", "content":pair.assistant}));
        }
        messages.push(json!({"role":"user", "content":transcript}));
        let mut request = self.client.post(config.base_url.clone()).json(&json!({
            "model": config.model,
            "messages":messages,
            "stream":config.stream,
            "max_tokens":config.max_tokens
        }));
        if let Some(auth) = &config.authorization {
            request = request.header(header::AUTHORIZATION, auth.clone());
        }
        let response = timeout_at(deadline, request.send())
            .await
            .map_err(|_| Timeout)?
            .map_err(|err| if err.is_timeout() { Timeout } else { Failed })?;
        if response.status() != 200 {
            return Err(Failed);
        }
        let mime = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .ok_or(Failed)?
            .trim();
        let sse = mime.eq_ignore_ascii_case("text/event-stream");
        if !sse && !mime.eq_ignore_ascii_case("application/json") {
            return Err(Failed);
        }
        Ok(Generation {
            _permit: permit,
            response,
            deadline,
            total,
            idle: config.idle_timeout,
            remaining: config.max_reply_chars,
            sse,
            pending: Bytes::new(),
            bytes: 0,
            buffer: Vec::new(),
            stopped: false,
            has_text: false,
            received: false,
        })
    }
}

impl LlmProvider for OpenAi {
    fn chunk_chars(&self) -> usize {
        self.config.chunk_chars
    }

    fn total_timeout(&self) -> Duration {
        self.config.total_timeout
    }

    fn reply<'a>(&'a self, transcript: &'a str) -> ReplyStream<'a> {
        self.reply_with_history(&[], transcript)
    }

    fn reply_with_history<'a>(
        &'a self,
        history: &'a [ConversationPair],
        transcript: &'a str,
    ) -> ReplyStream<'a> {
        // The consumer owns the request and permit. Dropping the stream cancels both.
        let start = stream::once(self.start(history, transcript));
        Box::pin(
            start
                .map_ok(|generation| stream::try_unfold(generation, Generation::step))
                .try_flatten(),
        )
    }
}

struct Generation<'a> {
    _permit: SemaphorePermit<'a>,
    response: Response,
    deadline: Instant,
    total: Instant,
    idle: Duration,
    remaining: usize,
    sse: bool,
    pending: Bytes,
    bytes: usize,
    buffer: Vec<u8>,
    stopped: bool,
    has_text: bool,
    received: bool,
}

impl Generation<'_> {
    async fn step(mut self) -> Result<Option<(String, Self)>, ReplyError> {
        if self.received {
            self.deadline = self.total.min(Instant::now() + self.idle);
        }
        let fragment = timeout_at(self.deadline, self.next())
            .await
            .map_err(|_| Timeout)??;
        // Idle time starts when downstream resumes polling, after any synthesis.
        self.received = true;
        Ok(fragment.map(|text| (text, self)))
    }

    async fn next(&mut self) -> Result<Option<String>, ReplyError> {
        if !self.sse && self.stopped {
            return Ok(None);
        }
        loop {
            if Instant::now() >= self.deadline {
                return Err(Timeout);
            }
            if self.pending.is_empty() {
                match self.response.chunk().await.map_err(|_| Failed)? {
                    Some(bytes) => {
                        self.bytes += bytes.len();
                        if self.bytes > MAX_BODY {
                            return Err(Failed);
                        }
                        self.pending = bytes;
                    }
                    None if self.sse => return Err(Failed),
                    None => {
                        let data = std::str::from_utf8(&self.buffer).map_err(|_| Failed)?;
                        let text = parse_choice(data, false, &mut self.stopped)?;
                        if !self.stopped || text.trim().is_empty() {
                            return Err(Failed);
                        }
                        return self.accept(text);
                    }
                }
            }
            if !self.sse {
                self.buffer.extend_from_slice(&self.pending);
                self.pending = Bytes::new();
                continue;
            }
            // Keep raw bytes until a blank line so a code point can cross reads.
            let len = self
                .pending
                .iter()
                .position(|b| *b == b'\n')
                .map_or(self.pending.len(), |i| i + 1);
            if self.buffer.len() + len > MAX_EVENT {
                return Err(Failed);
            }
            self.buffer.extend_from_slice(&self.pending.split_to(len));
            if !self.buffer.ends_with(b"\n\n")
                && !self.buffer.ends_with(b"\n\r\n")
                && self.buffer != b"\n"
                && self.buffer != b"\r\n"
            {
                continue;
            }
            let event = std::str::from_utf8(&self.buffer).map_err(|_| Failed)?;
            let mut data = String::new();
            for line in event.lines() {
                if let Some(field) = line.strip_prefix("data:") {
                    data.push_str(field.strip_prefix(' ').unwrap_or(field));
                    data.push('\n');
                } else if line
                    .strip_prefix("event:")
                    .is_some_and(|name| name.trim() == "error")
                {
                    return Err(Failed);
                }
            }
            self.buffer.clear();
            if data.is_empty() {
                continue;
            }
            match data.trim() {
                "[DONE]" if self.stopped && self.has_text => return Ok(None),
                payload => {
                    let text = parse_choice(payload, true, &mut self.stopped)?;
                    if !text.is_empty() {
                        return self.accept(text);
                    }
                }
            }
        }
    }

    fn accept(&mut self, text: String) -> Result<Option<String>, ReplyError> {
        self.remaining = self
            .remaining
            .checked_sub(text.chars().count())
            .ok_or(Failed)?;
        self.has_text |= !text.trim().is_empty();
        Ok(Some(text))
    }
}

fn parse_choice(data: &str, sse: bool, stopped: &mut bool) -> Result<String, ReplyError> {
    let body: Value = serde_json::from_str(data).map_err(|_| Failed)?;
    if !body["error"].is_null() {
        return Err(Failed);
    }
    let choices = body["choices"].as_array().ok_or(Failed)?;
    if sse && choices.is_empty() && body["usage"].is_object() {
        return Ok(String::new());
    }
    let [choice] = choices.as_slice() else {
        return Err(Failed);
    };
    if *stopped || choice["index"] != 0 {
        return Err(Failed);
    }
    let message = &choice[if sse { "delta" } else { "message" }];
    if !message.is_object()
        || !message["tool_calls"].is_null()
        || !message["function_call"].is_null()
        || !message["refusal"].is_null()
        || (!message["role"].is_null() && message["role"] != "assistant")
    {
        return Err(Failed);
    }
    match &choice["finish_reason"] {
        Value::Null if sse => (),
        reason if reason == "stop" => *stopped = true,
        _ => return Err(Failed),
    }
    match &message["content"] {
        Value::Null if sse => Ok(String::new()),
        Value::String(text) => Ok(text.clone()),
        _ => Err(Failed),
    }
}

#[cfg(test)]
mod tests;
