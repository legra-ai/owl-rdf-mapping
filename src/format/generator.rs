//! A stream driven by a future that owns what it borrows from.

use std::{
    future::Future,
    pin::Pin,
    task::{Context, Poll},
};

use futures_core::Stream;
use tokio::sync::mpsc;

type Producer = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Items a producer future sends one at a time. The channel holds one item,
/// so the producer runs only as far as the consumer pulls; it is polled
/// inside `poll_next` and needs no runtime of its own.
pub(super) struct Generator<T> {
    producer: Option<Producer>,
    items: mpsc::Receiver<T>,
}

/// Where a producer sends its items.
pub(super) struct Yield<T>(mpsc::Sender<T>);

impl<T: Send + 'static> Yield<T> {
    /// Hand over `item`; `false` once the consumer is gone.
    pub(super) async fn send(&self, item: T) -> bool {
        self.0.send(item).await.is_ok()
    }
}

impl<T: Send + 'static> Generator<T> {
    pub(super) fn new<F, Fut>(produce: F) -> Self
    where
        F: FnOnce(Yield<T>) -> Fut,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let (sender, items) = mpsc::channel(1);
        Self {
            producer: Some(Box::pin(produce(Yield(sender)))),
            items,
        }
    }
}

impl<T> Stream for Generator<T> {
    type Item = T;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<T>> {
        loop {
            if let Poll::Ready(item) = self.items.poll_recv(context) {
                return Poll::Ready(item);
            }
            let Some(producer) = self.producer.as_mut() else {
                return Poll::Pending;
            };
            match producer.as_mut().poll(context) {
                Poll::Ready(()) => self.producer = None,
                Poll::Pending => {
                    if let Poll::Ready(item) = self.items.poll_recv(context) {
                        return Poll::Ready(item);
                    }
                    return Poll::Pending;
                }
            }
        }
    }
}

impl<T> Unpin for Generator<T> {}
