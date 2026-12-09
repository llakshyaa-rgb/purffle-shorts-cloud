use anyhow::Result;
use futures::{stream, StreamExt};
use std::{future::Future, sync::Arc};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

/// Bounded async fan-out: prevents a burst of jobs from exhausting mobile RAM or sockets.
#[derive(Clone)]
pub struct JobLimiter { permits: Arc<Semaphore> }

impl JobLimiter {
    pub fn new(max_parallel: usize) -> Self {
        Self { permits: Arc::new(Semaphore::new(max_parallel.max(1))) }
    }

    pub async fn run<F, Fut, T>(&self, jobs: Vec<F>) -> Vec<Result<T>>
    where F: FnOnce(CancellationToken) -> Fut + Send,
          Fut: Future<Output = Result<T>> + Send,
          T: Send,
    {
        let permits = self.permits.clone();
        stream::iter(jobs.into_iter().map(|job| {
            let permits = permits.clone();
            async move {
                let _permit = permits.acquire_owned().await?;
                job(CancellationToken::new()).await
            }
        }))
        .buffer_unordered(self.permits.available_permits().max(1))
        .collect().await
    }
}
