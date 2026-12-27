//! Explicit async retry for operations the application knows are safe to repeat.
//!
//! Poll on an application-owned Tokio runtime with time enabled. Dropping the
//! retry future drops its pending attempt or wait. No worker is spawned. This
//! cannot undo remote effects or stop independent tasks started by an attempt.
//! A lost reply alone does not establish that a write is safe to retry.

use std::{error::Error, fmt, future::poll_fn, pin::pin, task::Poll, time::Duration};
use tokio::time::{Instant, sleep_until};

#[cfg(test)]
mod tests;

const MIN: Duration = Duration::from_millis(1);
const MAX: Duration = Duration::from_secs(24 * 60 * 60);

/// How to vary each delay after applying the exponential cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Jitter {
    /// Wait for the full capped delay.
    None,
    /// Sample the upper half of the delay with a 1 ms floor. If OS randomness
    /// is unavailable, wait for the full capped delay.
    Equal,
}

impl Jitter {
    fn delay(self, cap: Duration) -> Duration {
        let mut bytes = [0; 8];
        if self == Self::None || getrandom::getrandom(&mut bytes).is_err() {
            return cap;
        }
        equal_delay(cap, u64::from_ne_bytes(bytes))
    }
}

fn equal_delay(cap: Duration, sample: u64) -> Duration {
    // The 24-hour limit keeps nanoseconds within u64. Scale in u128 to
    // include both endpoints without overflowing the intermediate product.
    let upper = cap.as_nanos() as u64;
    let lower = upper.div_ceil(2).max(MIN.as_nanos() as u64);
    let offset = (u128::from(sample) * u128::from(upper - lower + 1)) >> 64;
    Duration::from_nanos(lower + offset as u64)
}

/// A zero attempt count, out-of-range duration or inverted backoff bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidPolicy;

impl fmt::Display for InvalidPolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid retry attempt count, timeout or backoff bounds")
    }
}

impl Error for InvalidPolicy {}

#[derive(Debug, PartialEq, Eq)]
pub enum RetryError<E> {
    /// The application declined to retry this error.
    Stopped(E),
    /// The last permitted attempt returned a retryable error.
    Exhausted(E),
    /// The total time budget ran out, including any in-flight attempt.
    DeadlineExceeded,
}

impl<E> fmt::Display for RetryError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Stopped(_) => "operation failed with a non-retryable error",
            Self::Exhausted(_) => "retry attempts exhausted",
            Self::DeadlineExceeded => "retry deadline exceeded",
        })
    }
}

impl<E: Error + 'static> Error for RetryError<E> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Stopped(e) | Self::Exhausted(e) => Some(e),
            Self::DeadlineExceeded => None,
        }
    }
}

/// Reusable bounds. Each call to [Self::retry] has a separate budget.
#[derive(Debug, Clone, Copy)]
pub struct RetryPolicy {
    max_attempts: u32,
    timeout: Duration,
    initial_backoff: Duration,
    max_backoff: Duration,
    jitter: Jitter,
}

impl RetryPolicy {
    /// Include the initial attempt in the nonzero count. All durations must
    /// be between 1 ms and 24 hours inclusive, with initial backoff at most
    /// the maximum. Actual wakeups depend on timer resolution and scheduling.
    pub fn new(
        max_attempts: u32,
        timeout: Duration,
        initial_backoff: Duration,
        max_backoff: Duration,
        jitter: Jitter,
    ) -> Result<Self, InvalidPolicy> {
        if max_attempts == 0
            || !(MIN..=MAX).contains(&timeout)
            || !(MIN..=MAX).contains(&initial_backoff)
            || !(initial_backoff..=MAX).contains(&max_backoff)
        {
            return Err(InvalidPolicy);
        }
        Ok(Self {
            max_attempts,
            timeout,
            initial_backoff,
            max_backoff,
            jitter,
        })
    }

    /// Invoke the operation with one-based attempt numbers. Return immediately
    /// on success. Classify each failure, including the last. Only `true`
    /// permits another attempt within both bounds. The delay doubles after
    /// each wait up to the cap, independently of each jitter sample.
    ///
    /// One exclusive deadline starts on first poll and includes attempts,
    /// classification and waits. Blocking code cannot be preempted. Callbacks
    /// and futures must cooperate by returning or yielding promptly. A result
    /// observed at or after the deadline is discarded. To cancel, drop this
    /// future, for example by selecting another branch in `tokio::select!`.
    ///
    /// # Panics
    /// Polling requires a Tokio runtime with its time driver enabled.
    pub async fn retry<T, E, F>(
        &self,
        mut operation: impl FnMut(u32) -> F,
        mut retryable: impl FnMut(&E) -> bool,
    ) -> Result<T, RetryError<E>>
    where
        F: Future<Output = Result<T, E>>,
    {
        use RetryError::{DeadlineExceeded, Exhausted, Stopped};
        let deadline = Instant::now()
            .checked_add(self.timeout)
            .ok_or(DeadlineExceeded)?;
        let mut timer = pin!(sleep_until(deadline));
        let mut backoff = self.initial_backoff;
        let mut attempt = 1;
        loop {
            if Instant::now() >= deadline {
                return Err(DeadlineExceeded);
            }
            let result = {
                let mut work = pin!(operation(attempt));
                // Check the deadline before polling work even when both wake
                // together. The timer also wakes an otherwise pending attempt.
                poll_fn(|cx| {
                    if Instant::now() >= deadline || timer.as_mut().poll(cx).is_ready() {
                        return Poll::Ready(Err(DeadlineExceeded));
                    }
                    work.as_mut().poll(cx).map(Ok)
                })
                .await?
            };
            if Instant::now() >= deadline {
                return Err(DeadlineExceeded);
            }
            let error = match result {
                Ok(value) => return Ok(value),
                Err(error) => error,
            };
            let again = retryable(&error);
            if Instant::now() >= deadline {
                return Err(DeadlineExceeded);
            }
            if !again {
                return Err(Stopped(error));
            }
            if attempt == self.max_attempts {
                return Err(Exhausted(error));
            }
            drop(error);
            let delay = self.jitter.delay(backoff);
            let wake = Instant::now().checked_add(delay).unwrap_or(deadline);
            sleep_until(wake.min(deadline)).await;
            backoff = backoff.saturating_mul(2).min(self.max_backoff);
            attempt += 1;
        }
    }
}
