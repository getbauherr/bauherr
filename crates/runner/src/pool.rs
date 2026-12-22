use std::future::Future;
use std::time::Duration;

use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

/// A fixed number of concurrent runs, topped up every tick.
pub struct Pool {
    stop: CancellationToken,
    task: tokio::task::JoinHandle<()>,
}

impl Pool {
    /// Starts `run_one` until `max` calls are in flight, once now and again every `interval`. A call that
    /// panics is logged and the pool carries on.
    pub fn start<F, Fut>(max: usize, interval: Duration, run_one: F) -> Self
    where
        F: Fn() -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let stop = CancellationToken::new();
        let token = stop.clone();
        let task = tokio::spawn(async move {
            let mut running = JoinSet::new();
            let mut ticker = tokio::time::interval(interval);
            loop {
                while let Some(finished) = running.try_join_next() {
                    if let Err(error) = finished {
                        tracing::error!(%error, "run-agent failed");
                    }
                }
                while running.len() < max {
                    running.spawn(run_one());
                }
                tokio::select! {
                    () = token.cancelled() => break,
                    _ = ticker.tick() => {}
                    Some(finished) = running.join_next() => {
                        if let Err(error) = finished {
                            tracing::error!(%error, "run-agent failed");
                        }
                    }
                }
            }
            while running.join_next().await.is_some() {}
        });
        Self { stop, task }
    }

    /// Starts no further run and waits for the ones in flight to end.
    pub async fn stop(self) {
        self.stop.cancel();
        let _ = self.task.await;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[tokio::test]
    async fn never_runs_more_than_max_waits_on_stop_and_survives_a_panic() {
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let started = Arc::new(AtomicUsize::new(0));
        let (a, p, s) = (Arc::clone(&active), Arc::clone(&peak), Arc::clone(&started));
        let pool = Pool::start(2, Duration::from_millis(10), move || {
            let (a, p, s) = (Arc::clone(&a), Arc::clone(&p), Arc::clone(&s));
            async move {
                let order = s.fetch_add(1, Ordering::SeqCst);
                let now = a.fetch_add(1, Ordering::SeqCst) + 1;
                p.fetch_max(now, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(40)).await;
                a.fetch_sub(1, Ordering::SeqCst);
                assert_ne!(order, 1, "the second run panics");
            }
        });
        tokio::time::sleep(Duration::from_millis(200)).await;
        pool.stop().await;
        assert_eq!(peak.load(Ordering::SeqCst), 2);
        assert_eq!(
            active.load(Ordering::SeqCst),
            0,
            "stop waited for every run in flight"
        );
        assert!(
            started.load(Ordering::SeqCst) > 3,
            "the pool kept starting runs after the panic"
        );
    }
}
