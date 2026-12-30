use std::thread::{self, JoinHandle};

use tokio::sync::{mpsc, oneshot};

use crate::ProviderError;

type Reply<O> = oneshot::Sender<Result<O, ProviderError>>;
type Job<I, O> = (I, Reply<O>);

pub struct Worker<I, O>(pub mpsc::Sender<Job<I, O>>);

pub enum SubmitError {
    Full,
    Closed,
    Provider(ProviderError),
}

impl<I: Send + 'static, O: Send + 'static> Worker<I, O> {
    pub async fn start<P>(
        name: &'static str,
        capacity: usize,
        initialize: impl FnOnce() -> Result<P, String> + Send + 'static,
        mut infer: impl FnMut(&mut P, I) -> Result<O, ProviderError> + Send + 'static,
    ) -> Result<(Self, JoinHandle<()>), String>
    where
        P: 'static,
    {
        let (send, mut receive) = mpsc::channel::<Job<I, O>>(capacity);
        let (ready, initialized) = oneshot::channel();
        let thread = thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let mut provider = match initialize() {
                    Ok(provider) => provider,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                if ready.send(Ok(())).is_err() {
                    return;
                }
                while let Some((input, reply)) = receive.blocking_recv() {
                    if !reply.is_closed() {
                        let result = infer(&mut provider, input);
                        let _ = reply.send(result);
                    }
                }
            })
            .map_err(|e| format!("{name} worker creation failed: {e}"))?;
        match initialized.await {
            Ok(Ok(())) => Ok((Self(send), thread)),
            result => {
                let _ = thread.join();
                let error = result
                    .ok()
                    .and_then(Result::err)
                    .unwrap_or_else(|| "worker exited during startup".into());
                Err(format!("{name}: {error}"))
            }
        }
    }

    pub async fn submit(&self, input: I) -> Result<O, SubmitError> {
        let (reply, response) = oneshot::channel();
        self.0
            .try_send((input, reply))
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => SubmitError::Full,
                mpsc::error::TrySendError::Closed(_) => SubmitError::Closed,
            })?;
        response
            .await
            .map_err(|_| SubmitError::Closed)?
            .map_err(SubmitError::Provider)
    }
}
