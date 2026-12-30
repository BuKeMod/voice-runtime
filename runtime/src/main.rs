use std::{net::SocketAddr, process::ExitCode};

use voice_runtime::{Capy, Config, MockLlm, TinyAsr, assistant_router};

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(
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
    let stt_assets = config.assets.clone();
    let (router, workers) = voice_runtime::start(
        config.limits,
        move || TinyAsr::load(&stt_assets),
        move || Capy::load(&config.assets, &config.node, &config.phonemizer),
    )
    .await?;
    let router = router.merge(assistant_router(MockLlm));
    let result = async move {
        let listener = tokio::net::TcpListener::bind(config.bind).await?;
        let address: SocketAddr = listener.local_addr()?;
        tracing::info!(%address, queue_capacity = config.limits.queue_capacity, "voice runtime listening");
        axum::serve(listener, router).with_graceful_shutdown(shutdown()).await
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
