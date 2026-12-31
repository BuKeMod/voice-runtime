mod assistant;
mod audio;
mod chunk;
mod config;
mod http;
mod native;
mod openai;
mod realtime;
mod worker;

use std::{sync::Arc, thread::JoinHandle};

use tokio::sync::Semaphore;

pub use assistant::{
    ConversationPair, LlmProvider, MockLlm, ReplyError, ReplyStream, assistant_router,
};
pub use config::{Config, Limits, LlmConfig, OpenAiConfig};
pub use native::{Capy, TinyAsr};
pub use openai::OpenAi;
use worker::Worker;

pub const STT_MODEL: &str = "tinyasr-th-lo";
pub const TTS_MODEL: &str = "capy-nano-tts";

#[derive(Debug)]
pub enum ProviderError {
    InvalidInput(&'static str),
    Failed(String),
}

impl ProviderError {
    pub fn failed(message: impl Into<String>) -> Self {
        Self::Failed(message.into())
    }
}

/// Consumes mono 16 kHz floating-point PCM on its dedicated worker.
pub trait Recognition: Send {
    /// An empty block flushes the session. Return replacement text and last voiced sample.
    fn step(&mut self, samples: &[f32]) -> Result<(String, usize), ProviderError>;
}

pub trait SttProvider {
    fn begin(&mut self) -> Result<Box<dyn Recognition>, ProviderError> {
        Err(ProviderError::failed("Streaming STT unavailable"))
    }

    fn transcribe(&mut self, samples: &[f32]) -> Result<String, ProviderError>;
}

/// Returns mono 24 kHz floating-point PCM on its dedicated worker.
pub trait TtsProvider {
    fn stream(
        &mut self,
        _text: &str,
        _chunks: tokio::sync::mpsc::Sender<Vec<f32>>,
    ) -> Result<(), ProviderError> {
        Err(ProviderError::failed("Streaming TTS unavailable"))
    }

    fn synthesize(&mut self, text: &str) -> Result<Vec<f32>, ProviderError>;
}

enum TtsJob {
    File(String),
    Live(String, tokio::sync::mpsc::Sender<Vec<f32>>),
}

enum SttJob {
    File(Vec<f32>),
    Live(Option<Box<dyn Recognition>>, Vec<f32>),
}

struct Transcript {
    text: String,
    last_voice: usize,
    session: Option<Box<dyn Recognition>>,
}

struct Runtime {
    llm: Arc<dyn LlmProvider>,
    stt: Worker<SttJob, Transcript>,
    tts: Worker<TtsJob, Vec<f32>>,
    stt_admission: Semaphore,
    tts_admission: Semaphore,
    limits: Limits,
    sessions: Arc<Semaphore>,
    shutdown: tokio::sync::watch::Receiver<()>,
}

pub struct Workers([JoinHandle<()>; 2], tokio::sync::watch::Sender<()>);

impl Workers {
    pub fn shutdown_handle(&self) -> tokio::sync::watch::Sender<()> {
        self.1.clone()
    }

    /// Call after the server and any router clones have released their senders.
    pub async fn join(self) -> Result<(), String> {
        let _ = self.1.send(());
        tokio::task::spawn_blocking(|| {
            let [stt, tts] = self.0;
            let stt = stt.join();
            let tts = tts.join();
            if stt.is_err() || tts.is_err() {
                Err("Inference worker panicked".into())
            } else {
                Ok(())
            }
        })
        .await
        .map_err(|error| error.to_string())?
    }
}

pub async fn start<S, T>(
    limits: Limits,
    stt: impl FnOnce() -> Result<S, String> + Send + 'static,
    tts: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<(axum::Router, Workers), String>
where
    S: SttProvider + 'static,
    T: TtsProvider + 'static,
{
    start_with_llm(limits, stt, tts, Arc::new(MockLlm)).await
}

pub async fn start_with_llm<S, T>(
    limits: Limits,
    stt: impl FnOnce() -> Result<S, String> + Send + 'static,
    tts: impl FnOnce() -> Result<T, String> + Send + 'static,
    llm: Arc<dyn LlmProvider>,
) -> Result<(axum::Router, Workers), String>
where
    S: SttProvider + 'static,
    T: TtsProvider + 'static,
{
    if !(1..=64).contains(&limits.queue_capacity) {
        return Err("Queue capacity must be between 1 and 64".into());
    }
    let (stt, stt_thread) =
        Worker::start(
            "stt",
            limits.queue_capacity,
            stt,
            |provider, job| match job {
                SttJob::File(samples) => Ok(Transcript {
                    text: provider.transcribe(&samples)?,
                    last_voice: 0,
                    session: None,
                }),
                SttJob::Live(state, samples) => {
                    let mut session = match state {
                        Some(s) => s,
                        None => provider.begin()?,
                    };
                    let (text, last_voice) = session.step(&samples)?;
                    Ok(Transcript {
                        text,
                        last_voice,
                        session: Some(session),
                    })
                }
            },
        )
        .await?;
    let (tts, tts_thread) = match Worker::start(
        "tts",
        limits.queue_capacity,
        tts,
        |provider, job| match job {
            TtsJob::File(text) => provider.synthesize(&text),
            TtsJob::Live(text, chunks) => provider.stream(&text, chunks).map(|()| Vec::new()),
        },
    )
    .await
    {
        Ok(worker) => worker,
        Err(error) => {
            drop(stt);
            let _ = stt_thread.join();
            return Err(error);
        }
    };
    let (stop, shutdown) = tokio::sync::watch::channel(());
    let admission = limits.queue_capacity + 1;
    Ok((
        http::router(Arc::new(Runtime {
            llm,
            stt,
            tts,
            limits,
            shutdown,
            sessions: Arc::new(Semaphore::new(4)),
            stt_admission: Semaphore::new(admission),
            tts_admission: Semaphore::new(admission),
        })),
        Workers([stt_thread, tts_thread], stop),
    ))
}
