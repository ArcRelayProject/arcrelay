use std::sync::Arc;
use tokio::{sync::Notify, time::Instant};

/// Keep this future pinned across select iterations. The first sample after
/// idle is ready immediately. Only a burst needs a timer, and only until
/// the previous dispatch's deadline, regardless of intervening key events.
pub(super) async fn next(notify: Arc<Notify>, deadline: Option<Instant>) {
    notify.notified().await;
    if let Some(deadline) = deadline.filter(|deadline| *deadline > Instant::now()) {
        tokio::time::sleep_until(deadline).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test(start_paused = true)]
    async fn idle_is_immediate_and_only_bursts_wait_for_the_remaining_interval() {
        let signal = Arc::new(Notify::new());
        let idle = tokio::spawn(next(signal.clone(), None));
        tokio::time::advance(Duration::from_secs(300)).await;
        assert!(!idle.is_finished());
        let start = Instant::now();
        signal.notify_one();
        idle.await.unwrap();
        assert_eq!(Instant::now(), start);

        let deadline = start + Duration::from_millis(4);
        tokio::time::advance(Duration::from_millis(2)).await;
        for _ in 0..100 {
            signal.notify_one();
        }
        let burst = tokio::spawn(next(signal.clone(), Some(deadline)));
        tokio::task::yield_now().await;
        tokio::time::advance(Duration::from_millis(1)).await;
        assert!(!burst.is_finished());
        burst.await.unwrap();
        assert_eq!(Instant::now(), deadline);

        let idle = tokio::spawn(next(
            signal.clone(),
            Some(deadline + Duration::from_millis(4)),
        ));
        tokio::time::advance(Duration::from_secs(300)).await;
        assert!(!idle.is_finished());
        let resume = Instant::now();
        signal.notify_one();
        idle.await.unwrap();
        assert_eq!(Instant::now(), resume);
    }
}
