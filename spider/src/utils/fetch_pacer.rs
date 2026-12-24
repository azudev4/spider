use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Spaces the fetches of a crawl loop: one new request per throttle delay.
///
/// Only a fetch starts the delay, so collecting a finished page or skipping a
/// link costs none. The delay (ms) is read from the shared atomic each time, so
/// a change made while the crawl runs applies to the next fetch.
pub(crate) struct FetchPacer {
    /// The runtime-mutable delay in milliseconds, 0 for no pacing.
    delay: Arc<AtomicU64>,
    /// When the last fetch started.
    last_fetch: Option<Instant>,
}

impl FetchPacer {
    /// A pacer that allows the first fetch right away.
    pub(crate) fn new(delay: Arc<AtomicU64>) -> Self {
        Self {
            delay,
            last_fetch: None,
        }
    }

    /// Record that a fetch starts now.
    pub(crate) fn mark_fetch(&mut self) {
        self.last_fetch = Some(Instant::now());
    }

    /// The time left before the next fetch may start.
    fn remaining(&self) -> Duration {
        let delay = Duration::from_millis(self.delay.load(Ordering::Relaxed));

        self.last_fetch
            .map_or(Duration::ZERO, |last| delay.saturating_sub(last.elapsed()))
    }

    /// May the next fetch start now?
    pub(crate) fn is_ready(&self) -> bool {
        self.remaining().is_zero()
    }

    /// Wait until the next fetch may start. Holds no link or page, so it can be
    /// cancelled at any time by a `select!`.
    pub(crate) async fn ready(&self) {
        loop {
            let remaining = self.remaining();

            if remaining.is_zero() {
                break;
            }

            tokio::time::sleep(remaining).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_a_fetch_starts_the_delay() {
        let delay = Arc::new(AtomicU64::new(40));
        let mut pacer = FetchPacer::new(delay.clone());
        assert!(pacer.is_ready());

        pacer.mark_fetch();
        let start = Instant::now();
        assert!(!pacer.is_ready());
        pacer.ready().await;
        assert!(start.elapsed() >= Duration::from_millis(39));
        assert!(pacer.is_ready());

        // Raised after the fetch: applies to the wait already due.
        delay.store(10_000, Ordering::Relaxed);
        assert!(!pacer.is_ready());
        delay.store(0, Ordering::Relaxed);
        assert!(pacer.is_ready());
    }
}
