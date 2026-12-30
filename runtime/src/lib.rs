mod assistant;
mod audio;
mod config;
mod http;
mod native;
mod worker;

use std::{sync::Arc, thread::JoinHandle};

use tokio::sync::Semaphore;

pub use assistant::{LlmProvider, MockLlm, assistant_router};
pub use config::{Config, Limits};
pub use native::{Capy, TinyAsr};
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
pub trait SttProvider {
    fn transcribe(&mut self, samples: &[f32]) -> Result<String, ProviderError>;
}

/// Returns mono 24 kHz floating-point PCM on its dedicated worker.
pub trait TtsProvider {
    fn synthesize(&mut self, text: &str) -> Result<Vec<f32>, ProviderError>;
}

struct Runtime {
    stt: Worker<Vec<f32>, String>,
    tts: Worker<String, Vec<f32>>,
    stt_admission: Semaphore,
    tts_admission: Semaphore,
    limits: Limits,
}

pub struct Workers([JoinHandle<()>; 2]);

impl Workers {
    /// Call after the server and any router clones have released their senders.
    pub async fn join(self) -> Result<(), String> {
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
    if !(1..=64).contains(&limits.queue_capacity) {
        return Err("Queue capacity must be between 1 and 64".into());
    }
    let (stt, stt_thread) = Worker::start(
        "stt",
        limits.queue_capacity,
        stt,
        |provider, samples: Vec<f32>| provider.transcribe(&samples),
    )
    .await?;
    let (tts, tts_thread) = match Worker::start(
        "tts",
        limits.queue_capacity,
        tts,
        |provider, input: String| provider.synthesize(&input),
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
    let admission = limits.queue_capacity + 1;
    Ok((
        http::router(Arc::new(Runtime {
            stt,
            tts,
            limits,
            stt_admission: Semaphore::new(admission),
            tts_admission: Semaphore::new(admission),
        })),
        Workers([stt_thread, tts_thread]),
    ))
}
