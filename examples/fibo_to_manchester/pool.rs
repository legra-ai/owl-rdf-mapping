//! A bounded pool of conversion threads, each with its own current-thread
//! runtime, pulling documents from one bounded channel.
//!
//! rustc cannot yet prove the borrowed conversion futures `Send` for every
//! lifetime, which `tokio::spawn` requires, so each thread drives its own
//! documents to completion; the channel bounds the documents in flight.
use std::future::Future;
use std::sync::Arc;

use tokio::sync::{Mutex, mpsc};

use crate::error::RunError;

/// Threads in the pool: half the available parallelism, at least one.
/// Each thread holds a document's index and its own allocator arena; on
/// FIBO, threads past half the hardware threads added resident memory
/// without shortening the run.
pub fn parallelism() -> usize {
    std::thread::available_parallelism()
        .map_or(4, std::num::NonZeroUsize::get)
        .div_ceil(2)
}

/// Run `job` on every document of `documents` across the pool, in order,
/// handing each result to `sink` on the calling task as it completes. The
/// first error is returned once every thread has stopped.
pub async fn for_each<D, J, Fut, T>(
    documents: &[D],
    job: J,
    mut sink: impl FnMut(T) -> Result<(), RunError>,
) -> Result<(), RunError>
where
    D: Clone + Send + 'static,
    J: Fn(D) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<T, RunError>>,
    T: Send + 'static,
{
    let workers = parallelism();
    let job = Arc::new(job);
    let (queued, queue) = mpsc::channel::<D>(workers);
    let queue = Arc::new(Mutex::new(queue));
    let (results, mut outcomes) = mpsc::channel(workers);
    let threads: Vec<_> = (0..workers)
        .map(|_| {
            let (job, queue, results) = (Arc::clone(&job), Arc::clone(&queue), results.clone());
            std::thread::spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("a current-thread runtime starts");
                runtime.block_on(async move {
                    loop {
                        let next = queue.lock().await.recv().await;
                        let Some(document) = next else { return };
                        if results.send(job(document).await).await.is_err() {
                            return;
                        }
                    }
                });
            })
        })
        .collect();
    drop(results);
    let feed = async move {
        for document in documents.iter().cloned() {
            if queued.send(document).await.is_err() {
                break;
            }
        }
    };
    let collect = async {
        let mut first_error = None;
        while let Some(done) = outcomes.recv().await {
            if let Err(error) = done.and_then(&mut sink) {
                first_error.get_or_insert(error);
            }
        }
        first_error.map_or(Ok(()), Err)
    };
    let ((), collected) = tokio::join!(feed, collect);
    for thread in threads {
        thread.join().map_err(|_| RunError::WorkerPanicked)?;
    }
    collected
}
