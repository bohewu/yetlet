use super::*;
use std::{
    cell::Cell,
    future::{pending, ready},
    task::{Context, Waker},
};
use tokio::time::{advance, sleep};

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn policy(attempts: u32, timeout_ms: u64) -> RetryPolicy {
    RetryPolicy::new(attempts, ms(timeout_ms), ms(10), ms(25), Jitter::None).unwrap()
}

#[test]
fn policy_bounds_reject_hot_loops_and_overflow() {
    let new = |count, timeout, initial, max| {
        RetryPolicy::new(count, timeout, initial, max, Jitter::Equal)
    };
    assert!(new(0, MAX, MIN, MAX).is_err());
    assert!(new(1, MAX, ms(2), MIN).is_err());
    for bad in [
        Duration::ZERO,
        MIN - Duration::from_nanos(1),
        MAX + Duration::from_nanos(1),
        Duration::MAX,
    ] {
        assert!(new(1, bad, MIN, MAX).is_err());
        assert!(new(1, MIN, bad, MAX).is_err());
        assert!(new(1, MIN, MIN, bad).is_err());
    }
    assert!(new(1, MIN, MIN, MIN).is_ok());
    assert!(new(u32::MAX, MAX, MAX, MAX).is_ok());
}

#[test]
fn equal_jitter_scales_extremes_without_exceeding_the_cap() {
    for cap in [MIN, ms(1) + Duration::from_nanos(1), ms(25), MAX] {
        let lower = (cap - cap / 2).max(MIN);
        assert_eq!(equal_delay(cap, 0), lower);
        assert_eq!(equal_delay(cap, u64::MAX), cap);
        for sample in [1, u64::MAX / 2, u64::MAX - 1] {
            assert!((lower..=cap).contains(&equal_delay(cap, sample)));
        }
        assert!((lower..=cap).contains(&Jitter::Equal.delay(cap)));
        assert_eq!(Jitter::None.delay(cap), cap);
    }
}

#[tokio::test(start_paused = true)]
async fn first_success_and_terminal_errors_do_not_wait() {
    let start = Instant::now();
    let first = policy(4, 100)
        .retry(|n| ready(Ok::<_, ()>(n)), |_| panic!())
        .await;
    assert_eq!(first, Ok(1));
    let stopped = policy(4, 100)
        .retry(|n| ready(Err::<(), _>(n)), |_| false)
        .await;
    assert_eq!(stopped, Err(RetryError::Stopped(1)));
    let one = policy(1, 100)
        .retry(|n| ready(Err::<(), _>(n)), |_| true)
        .await;
    assert_eq!(one, Err(RetryError::Exhausted(1)));
    assert_eq!(Instant::now(), start);
}

#[tokio::test(start_paused = true)]
async fn exponential_waits_are_capped_and_attempts_stop_on_success() {
    let start = Instant::now();
    let mut times = Vec::new();
    let result = policy(8, 500)
        .retry(
            |n| {
                times.push(start.elapsed());
                ready(if n == 5 { Ok("done") } else { Err(n) })
            },
            |e| *e < 5,
        )
        .await;
    assert_eq!(result, Ok("done"));
    assert_eq!(times, [0, 10, 30, 55, 80].map(ms));
}

#[tokio::test(start_paused = true)]
async fn last_error_survives_exhaustion_and_reclassification() {
    for (limit, expected) in [(3, RetryError::Exhausted(3)), (5, RetryError::Stopped(4))] {
        let mut classified = Vec::new();
        let result = policy(limit, 500)
            .retry(
                |n| ready(Err::<(), _>(n)),
                |error| {
                    classified.push(*error);
                    *error < 4
                },
            )
            .await;
        assert_eq!(result, Err(expected));
        assert_eq!(classified, (1..=limit.min(4)).collect::<Vec<_>>());
    }
}

#[tokio::test(start_paused = true)]
async fn deadline_clips_wait_and_never_starts_an_attempt_at_equality() {
    for timeout in [5, 10] {
        let start = Instant::now();
        let calls = Cell::new(0);
        let result = policy(u32::MAX, timeout)
            .retry(
                |n| {
                    calls.set(n);
                    ready(Err::<(), _>(n))
                },
                |_| true,
            )
            .await;
        assert_eq!(result, Err(RetryError::DeadlineExceeded));
        assert_eq!(calls.get(), 1);
        assert_eq!(start.elapsed(), ms(timeout));
    }
}

struct MarkDrop<'a>(&'a Cell<bool>);

impl Drop for MarkDrop<'_> {
    fn drop(&mut self) {
        self.0.set(true);
    }
}

#[tokio::test(start_paused = true)]
async fn attempts_and_waits_share_one_deadline_and_pending_work_is_dropped() {
    let start = Instant::now();
    let dropped = Cell::new(false);
    let calls = Cell::new(0);
    let result = policy(5, 35)
        .retry(
            |n| {
                calls.set(n);
                let dropped = &dropped;
                async move {
                    if n == 1 {
                        sleep(ms(8)).await;
                        return Err(());
                    }
                    let _guard = MarkDrop(dropped);
                    pending::<Result<(), ()>>().await
                }
            },
            |_| true,
        )
        .await;
    assert_eq!(result, Err(RetryError::DeadlineExceeded));
    assert_eq!(calls.get(), 2);
    assert!(dropped.get());
    assert_eq!(start.elapsed(), ms(35));
}

#[tokio::test(start_paused = true)]
async fn ready_at_the_deadline_does_not_resume_the_attempt() {
    let result = policy(1, 20)
        .retry(
            |_| async {
                sleep(ms(20)).await;
                panic!("attempt was polled after the deadline");
            },
            |_: &()| true,
        )
        .await;
    assert_eq!(result, Err::<(), _>(RetryError::DeadlineExceeded));
}

#[tokio::test(start_paused = true)]
async fn dropping_before_poll_during_work_or_during_backoff_stops_local_work() {
    let p = policy(4, 100);
    let calls = Cell::new(0);
    let dropped = Cell::new(false);
    let calls_ref = &calls;
    let dropped_ref = &dropped;
    let run = |wait: bool| {
        p.retry(
            move |_| {
                calls_ref.set(calls_ref.get() + 1);
                async move {
                    let _guard = MarkDrop(dropped_ref);
                    if wait {
                        Err(())
                    } else {
                        pending::<Result<(), ()>>().await
                    }
                }
            },
            |_| true,
        )
    };
    drop(run(false));
    assert_eq!(calls.get(), 0);
    for wait in [false, true] {
        dropped.set(false);
        let mut task = Box::pin(run(wait));
        assert!(
            task.as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        assert_eq!(dropped.get(), wait);
        drop(task);
        assert!(dropped.get());
        advance(ms(200)).await;
        tokio::task::yield_now().await;
    }
    assert_eq!(calls.get(), 2);
}
