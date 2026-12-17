use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};

pub struct DetachedHandle {
    #[cfg(not(target_family = "wasm"))]
    inner: tokio::task::JoinHandle<()>,
    finished: std::sync::Arc<AtomicBool>,
    #[cfg(target_family = "wasm")]
    cancelled: Arc<AtomicBool>,
}

impl DetachedHandle {
    pub fn abort(&self) {
        #[cfg(not(target_family = "wasm"))]
        self.inner.abort();
        #[cfg(target_family = "wasm")]
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn is_finished(&self) -> bool {
        #[cfg(not(target_family = "wasm"))]
        {
            self.inner.is_finished()
        }
        #[cfg(target_family = "wasm")]
        {
            self.finished.load(Ordering::SeqCst)
        }
    }
}

#[cfg(target_family = "wasm")]
struct CancelGuard<F> {
    fut: Pin<Box<F>>,
    cancelled: Arc<AtomicBool>,
}

#[cfg(target_family = "wasm")]
impl<F: Future<Output = ()>> Future for CancelGuard<F> {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.cancelled.load(Ordering::SeqCst) {
            return Poll::Ready(());
        }
        match self.fut.as_mut().poll(cx) {
            Poll::Ready(()) => Poll::Ready(()),
            Poll::Pending => Poll::Pending,
        }
    }
}

#[cfg(not(target_family = "wasm"))]
pub fn spawn_detached<F>(fut: F) -> DetachedHandle
where
    F: Future<Output = ()> + Send + 'static,
{
    let finished = Arc::new(AtomicBool::new(false));
    let wrapped = {
        let finished = finished.clone();
        async move {
            fut.await;
            finished.store(true, Ordering::SeqCst);
        }
    };
    DetachedHandle {
        inner: tokio::spawn(wrapped),
        finished,
    }
}

#[cfg(target_family = "wasm")]
pub fn spawn_detached<F>(fut: F) -> DetachedHandle
where
    F: Future<Output = ()> + 'static,
{
    let finished = Arc::new(AtomicBool::new(false));
    let wrapped = {
        let finished = finished.clone();
        async move {
            fut.await;
            finished.store(true, Ordering::SeqCst);
        }
    };
    let cancelled = Arc::new(AtomicBool::new(false));
    wasm_bindgen_futures::spawn_local(CancelGuard {
        fut: Box::pin(wrapped),
        cancelled: cancelled.clone(),
    });
    DetachedHandle {
        finished,
        cancelled,
    }
}

pub async fn sleep_ms(ms: u64) {
    matrix_sdk::sleep::sleep(std::time::Duration::from_millis(ms)).await;
}
