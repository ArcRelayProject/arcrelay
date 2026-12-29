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

/// Keep a sustained pointer burst on its nominal cadence. Adding the full
/// interval to every late timer wake accumulates millisecond-scale drift.
/// After a stall or idle period, restart instead of sending catch-up frames.
pub(super) fn pointer_deadline(previous: Option<Instant>, now: Instant) -> Instant {
    let interval = super::POINTER_DISPATCH_INTERVAL;
    previous
        .filter(|deadline| now.saturating_duration_since(*deadline) <= interval / 2)
        .unwrap_or(now)
        + interval
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn pointer_pacing_corrects_timer_rounding_but_never_replays_missed_ticks() {
        let start = Instant::now();
        let ms = |n| start + Duration::from_millis(n);
        let first = pointer_deadline(None, start);
        assert_eq!(first, ms(4));
        let second = pointer_deadline(Some(first), ms(5));
        assert_eq!(second, ms(8));
        assert_eq!(pointer_deadline(Some(second), ms(10)), ms(12));
        assert_eq!(pointer_deadline(Some(second), ms(11)), ms(15));
        assert_eq!(pointer_deadline(Some(second), ms(1000)), ms(1004));
    }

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
