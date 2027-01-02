use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(Clone)]
pub struct Reconnect {
    delay: Duration,
    max: Duration,
    backoff: Arc<Mutex<Duration>>,
    stopped: Arc<AtomicBool>,
}

impl Reconnect {
    pub fn new(delay: Duration, max: Duration) -> Self {
        let delay = delay.max(Duration::from_millis(100));
        Self {
            delay,
            max: max.max(delay),
            backoff: Arc::new(Mutex::new(delay)),
            stopped: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn handle(&self) -> Arc<AtomicBool> {
        self.stopped.clone()
    }

    pub fn start(&self) {
        self.stopped.store(false, Ordering::SeqCst);
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
    }

    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    pub fn reset(&self) {
        *self
            .backoff
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = self.delay;
    }

    pub async fn wait(&self) -> bool {
        if self.stopped() {
            return true;
        }
        let current = *self
            .backoff
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut random = [0u8; 8];
        let _ = getrandom::fill(&mut random);
        let millis = current.as_millis().min(u128::from(u64::MAX)) as u64;
        let jitter = u64::from_le_bytes(random) % (millis / 4 + 1);
        let mut remaining = Duration::from_millis(millis.saturating_add(jitter));
        #[cfg(not(target_family = "wasm"))]
        while remaining > Duration::ZERO {
            if self.stopped() {
                return true;
            }
            let step = remaining.min(Duration::from_millis(100));
            tokio::time::sleep(step).await;
            remaining -= step;
        }
        #[cfg(target_family = "wasm")]
        let _ = remaining;
        let mut backoff = self
            .backoff
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *backoff = backoff.saturating_mul(2).min(self.max);
        self.stopped()
    }
}
