use std::{net::SocketAddr, process::ExitCode, sync::Arc};

use voice_runtime::{
    Capy, Config, LlmConfig, LlmProvider, MockLlm, OpenAi, TinyAsr, assistant_router,
};

#[tokio::main]
async fn main() -> ExitCode {
    use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};
    tracing_subscriber::registry()
        .with(tracing_subscriber::filter::filter_fn(|meta| {
            meta.target().starts_with("voice_runtime")
        }))
        .with(tracing_subscriber::fmt::layer().json())
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "voice runtime stopped");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    let llm: Arc<dyn LlmProvider> = match config.llm {
        LlmConfig::Mock => Arc::new(MockLlm),
        LlmConfig::OpenAi(settings) => Arc::new(OpenAi::new(*settings)?),
    };
    let stt_assets = config.assets.clone();
    let (router, workers) = voice_runtime::start_with_llm(
        config.limits,
        move || TinyAsr::load(&stt_assets),
        move || Capy::load(&config.assets, &config.node, &config.phonemizer),
        llm.clone(),
    )
    .await?;
    let stop = workers.shutdown_handle();
    let shutdown_rx = stop.subscribe();
    let assistant = assistant_router(llm).layer(axum::middleware::from_fn(
        move |request, next: axum::middleware::Next| {
            let mut shutdown = shutdown_rx.clone();
            async move {
                tokio::select! {
                    _ = shutdown.changed() => axum::response::IntoResponse::into_response(axum::http::StatusCode::SERVICE_UNAVAILABLE),
                    response = next.run(request) => response,
                }
            }
        },
    ));
    let router = router.merge(assistant);
    let result = async move {
        let listener = tokio::net::TcpListener::bind(config.bind).await?;
        let address: SocketAddr = listener.local_addr()?;
        tracing::info!(%address, queue_capacity = config.limits.queue_capacity, "voice runtime listening");
        axum::serve(listener, router).with_graceful_shutdown(async move { shutdown().await; let _ = stop.send(()); }).await
    }.await;
    workers.join().await?;
    result?;
    Ok(())
}

async fn shutdown() {
    let interrupt = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = interrupt => {},
                _ = terminate.recv() => {},
            }
        } else {
            interrupt.await;
        }
    }
    #[cfg(windows)]
    {
        if let Ok(mut break_signal) = tokio::signal::windows::ctrl_break() {
            tokio::select! {
                _ = interrupt => {},
                _ = break_signal.recv() => {},
            }
        } else {
            interrupt.await;
        }
    }
    tracing::info!("shutdown requested");
}
