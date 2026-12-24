use super::{
    CaptureError, CaptureSnapshot, CaptureStatus, FieldPolicy, LogIdentity, LoggingLayer,
    RecordLimits, capture::suppress_capture,
};
use crate::composition::{ManagedResource, ReleaseCompletion};
use std::{
    collections::VecDeque,
    fmt,
    io::{self, Write},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    task::{Context, Poll, Wake, Waker},
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime},
};

/// Maximum outstanding work for a destination, including its active write.
#[derive(Clone, Copy, Debug)]
pub struct SinkLimits {
    pub records: usize,
    /// Retained JSON payload, including each trailing newline.
    pub bytes: usize,
    /// Cooperative budget for a single synchronous operation. Native writes
    /// cannot be interrupted. Shutdown may reduce this to zero while draining.
    /// Managed release also uses this as the total drain window for this sink,
    /// independent of the HostGroup's time available for each poll.
    pub operation_budget: Duration,
}

/// A one-shot acknowledgement. No outcome triggers automatic retries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteOutcome {
    /// The whole line was accepted. This does not imply durable storage.
    Delivered,
    Failed,
    /// Partial write, missing acknowledgement or otherwise unknown result.
    Uncertain,
}

/// Sanitized callback failure. Keep native error details at the destination.
#[derive(Debug, Clone, Copy)]
pub struct SinkError;

/// Synchronous, worker-owned destination. Do not spawn detached emitters or
/// enqueue a second pipeline. Respect operation budgets where possible. Only
/// SDK capture on this worker is suppressed during callbacks. Keep diagnostics
/// on other threads outside all SDK capture policies.
///
/// Release runs even after a failed acquisition. Never rely on unwinding for
/// ordinary failures. The application's panic hook is outside SDK control.
pub trait LogSink: Send + 'static {
    fn acquire(&mut self, _budget: Duration) -> Result<(), SinkError> {
        Ok(())
    }
    /// One complete UTF-8 JSON line, including the newline.
    fn write(&mut self, line: &[u8], budget: Duration) -> WriteOutcome;
    fn flush(&mut self, _budget: Duration) -> Result<(), SinkError> {
        Ok(())
    }
    fn release(&mut self, _budget: Duration) -> Result<(), SinkError> {
        Ok(())
    }
}

struct Stdout;

impl LogSink for Stdout {
    fn write(&mut self, line: &[u8], _: Duration) -> WriteOutcome {
        match io::stdout().lock().write_all(line) {
            Ok(()) => WriteOutcome::Delivered,
            Err(_) => WriteOutcome::Uncertain,
        }
    }

    fn flush(&mut self, _: Duration) -> Result<(), SinkError> {
        io::stdout().flush().map_err(|_| SinkError)
    }
}

/// An inert, explicitly selected destination. Names appear in status and must
/// be non-sensitive ASCII identifiers of 1–64 bytes (letters, digits, ., _, -).
pub struct SinkSpec {
    name: &'static str,
    limits: SinkLimits,
    sink: Box<dyn LogSink>,
}

impl SinkSpec {
    pub fn stdout(name: &'static str, limits: SinkLimits) -> Self {
        Self::custom(name, limits, Stdout)
    }

    pub fn custom(name: &'static str, limits: SinkLimits, sink: impl LogSink) -> Self {
        Self {
            name,
            limits,
            sink: Box::new(sink),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoggingError {
    Capture(CaptureError),
    InvalidSinks,
    Acquire,
    Closed,
    Release,
}

impl fmt::Display for LoggingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "logging: {self:?}")
    }
}
impl std::error::Error for LoggingError {}

/// Sanitized reason, never a record or the destination's error text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SinkFailure {
    Acquire,
    Write,
    Uncertain,
    Flush,
    Release,
    Panic,
}

/// A single destination's saturating counts and lifecycle observations.
/// Accepted equals delivered + failed + discarded + pending. Uncertain is a
/// subset of failed, contention a subset of rejected. Flush is independent.
#[derive(Clone, Copy, Debug, Default)]
pub struct SinkSnapshot {
    pub name: &'static str,
    pub accepted: u64,
    pub delivered: u64,
    pub failed: u64,
    pub uncertain: u64,
    pub rejected: u64,
    pub contention: u64,
    pub discarded: u64,
    pub attempts: u64,
    pub retries: u64,
    pub pending: usize,
    pub pending_bytes: usize,
    pub last_delivery: Option<SystemTime>,
    pub closed: bool,
    pub saturated: bool,
    pub failing: bool,
    pub last_failure: Option<SinkFailure>,
    /// None until the corresponding callback has returned.
    pub acquired: Option<bool>,
    pub flushed: Option<bool>,
    pub released: Option<bool>,
}

impl SinkSnapshot {
    fn fail(&mut self, reason: SinkFailure) {
        self.failing = true;
        self.last_failure = Some(reason);
    }
}

#[derive(Default)]
struct State {
    stats: SinkSnapshot,
    lines: VecDeque<Arc<[u8]>>,
    drain: Option<(Instant, Duration)>,
    waiter: Option<Waker>,
    done: bool,
}

impl State {
    fn remaining(&self, budget: Duration) -> Duration {
        self.drain.map_or(budget, |(start, limit)| {
            budget.min(limit.saturating_sub(start.elapsed()))
        })
    }

    fn discard(&mut self) {
        self.stats.discarded += self.lines.len() as u64;
        self.stats.pending = 0;
        self.stats.pending_bytes = 0;
        self.lines.clear();
    }
}

struct Destination {
    limits: SinkLimits,
    contention: AtomicU64,
    state: Mutex<State>,
    ready: Condvar,
}

impl Destination {
    fn admit(&self, line: &Arc<[u8]>) {
        let Ok(mut state) = self.state.try_lock() else {
            let _ = self
                .contention
                .try_update(Relaxed, Relaxed, |n| n.checked_add(1));
            return;
        };
        let stats = &mut state.stats;
        if stats.closed
            || stats.accepted == u64::MAX
            || stats.pending >= self.limits.records
            || line.len() > self.limits.bytes - stats.pending_bytes
        {
            stats.rejected = stats.rejected.saturating_add(1);
            return;
        }
        // The ring is preallocated. Both reservations and enqueue commit
        // together. Refuse admission at u64::MAX so subsets cannot wrap.
        stats.accepted += 1;
        stats.pending += 1;
        stats.pending_bytes += line.len();
        state.lines.push_back(line.clone());
        self.ready.notify_one();
    }

    fn snapshot(&self) -> SinkSnapshot {
        let mut stats = self.state.lock().unwrap().stats;
        stats.contention = self.contention.load(Relaxed);
        stats.rejected = stats.rejected.saturating_add(stats.contention);
        stats.saturated = stats.pending == self.limits.records
            || stats.pending_bytes == self.limits.bytes
            || stats.accepted == u64::MAX;
        stats
    }

    fn drain(&self, sink: &mut dyn LogSink) {
        let mut state = self.state.lock().unwrap();
        loop {
            let budget = state.remaining(self.limits.operation_budget);
            if budget.is_zero() {
                state.discard();
                return;
            }
            let Some(line) = state.lines.pop_front() else {
                if state.drain.is_some() {
                    return;
                }
                state = self.ready.wait(state).unwrap();
                continue;
            };
            state.stats.attempts += 1;
            drop(state);
            let outcome = callback(|| sink.write(&line, budget));
            let bytes = line.len();
            drop(line);
            state = self.state.lock().unwrap();
            let stats = &mut state.stats;
            stats.pending -= 1;
            stats.pending_bytes -= bytes;
            match outcome {
                Ok(WriteOutcome::Delivered) => {
                    stats.delivered += 1;
                    stats.last_delivery = Some(SystemTime::now());
                    stats.failing = false;
                }
                Ok(WriteOutcome::Failed) => {
                    stats.failed += 1;
                    stats.fail(SinkFailure::Write);
                }
                result => {
                    stats.uncertain += 1;
                    stats.failed += 1;
                    if result.is_err() {
                        stats.fail(SinkFailure::Panic);
                        stats.closed = true;
                        state.discard();
                        return;
                    }
                    stats.fail(SinkFailure::Uncertain);
                }
            }
        }
    }

    fn run(&self, mut sink: Box<dyn LogSink>) -> Result<(), LoggingError> {
        let budget = self.limits.operation_budget;
        let acquired = callback(|| sink.acquire(budget)).is_ok_and(|r| r.is_ok());
        let waiter = {
            let mut state = self.state.lock().unwrap();
            state.stats.acquired = Some(acquired);
            if !acquired {
                state.stats.fail(SinkFailure::Acquire);
            }
            state.waiter.take()
        };
        if let Some(waker) = waiter {
            waker.wake();
        }

        let remaining = || self.state.lock().unwrap().remaining(budget);
        if acquired {
            self.drain(&mut *sink);
            let flushed = callback(|| sink.flush(remaining())).is_ok_and(|r| r.is_ok());
            let mut state = self.state.lock().unwrap();
            state.stats.flushed = Some(flushed);
            if !flushed {
                state.stats.fail(SinkFailure::Flush);
            }
        }
        let released = callback(|| sink.release(remaining())).is_ok_and(|r| r.is_ok());
        let dropped = callback(|| drop(sink)).is_ok();
        let mut state = self.state.lock().unwrap();
        let stats = &mut state.stats;
        stats.released = Some(released && dropped);
        if !released || !dropped {
            stats.fail(SinkFailure::Release);
        }
        let ok = released
            && dropped
            && stats.flushed != Some(false)
            && stats.last_failure != Some(SinkFailure::Panic);
        state.done = true;
        let waiter = state.waiter.take();
        drop(state);
        if let Some(waker) = waiter {
            waker.wake();
        }
        if ok {
            Ok(())
        } else {
            Err(LoggingError::Release)
        }
    }
}

fn callback<T>(f: impl FnOnce() -> T) -> Result<T, SinkError> {
    suppress_capture(|| catch_unwind(AssertUnwindSafe(f)).map_err(|_| SinkError))
}

/// Read-only observations in configuration order. Each destination is sampled
/// separately. No worker holds its queue lock during a sink operation.
#[derive(Clone)]
pub struct LoggingStatus {
    capture: CaptureStatus,
    destinations: Arc<[Arc<Destination>]>,
}

impl LoggingStatus {
    pub fn capture(&self) -> CaptureSnapshot {
        self.capture.snapshot()
    }

    pub fn sinks(&self) -> Vec<SinkSnapshot> {
        self.destinations.iter().map(|d| d.snapshot()).collect()
    }
}

pub struct Logging;

impl Logging {
    /// Validate and prepare without starting I/O. Select 1–16 uniquely named
    /// destinations. All limits must be positive. Aggregate ceilings are
    /// 1,048,576 records and 256 MiB of payload. Queue slots are preallocated.
    pub fn prepare(
        identity: LogIdentity,
        limits: RecordLimits,
        policy: FieldPolicy,
        sinks: Vec<SinkSpec>,
    ) -> Result<(LoggingOwner, LoggingLayer, LoggingStatus), LoggingError> {
        if !(1..=16).contains(&sinks.len()) {
            return Err(LoggingError::InvalidSinks);
        }
        let (mut records, mut bytes) = (0usize, 0usize);
        for (index, spec) in sinks.iter().enumerate() {
            let l = spec.limits;
            records = records
                .checked_add(l.records)
                .ok_or(LoggingError::InvalidSinks)?;
            bytes = bytes
                .checked_add(l.bytes)
                .ok_or(LoggingError::InvalidSinks)?;
            if !(1..=64).contains(&spec.name.len())
                || !spec
                    .name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
                || sinks[..index].iter().any(|s| s.name == spec.name)
                || l.records == 0
                || l.bytes == 0
                || l.operation_budget.is_zero()
                || Instant::now().checked_add(l.operation_budget).is_none()
                || records > 1_048_576
                || bytes > 256 * 1024 * 1024
            {
                return Err(LoggingError::InvalidSinks);
            }
        }

        let destinations: Arc<[_]> = sinks
            .iter()
            .map(|s| {
                Arc::new(Destination {
                    limits: s.limits,
                    contention: AtomicU64::new(0),
                    ready: Condvar::new(),
                    state: Mutex::new(State {
                        stats: SinkSnapshot {
                            name: s.name,
                            closed: true,
                            ..Default::default()
                        },
                        lines: VecDeque::with_capacity(s.limits.records),
                        ..Default::default()
                    }),
                })
            })
            .collect();
        let outputs = destinations.clone();
        let (layer, capture) = LoggingLayer::new(identity, limits, policy, move |line| {
            for output in outputs.iter() {
                output.admit(&line);
            }
        })
        .map_err(LoggingError::Capture)?;

        let workers = sinks
            .into_iter()
            .zip(destinations.iter())
            .map(|(spec, output)| Worker {
                output: output.clone(),
                sink: Some(spec.sink),
                join: None,
            })
            .collect();
        let owner = LoggingOwner {
            workers,
            started: false,
            closing: false,
            result: Ok(()),
        };
        Ok((
            owner,
            layer,
            LoggingStatus {
                capture,
                destinations,
            },
        ))
    }
}

struct Worker {
    output: Arc<Destination>,
    sink: Option<Box<dyn LogSink>>,
    join: Option<JoinHandle<Result<(), LoggingError>>>,
}

impl Worker {
    fn poll_start(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), LoggingError>> {
        if let Some(sink) = self.sink.take() {
            let output = self.output.clone();
            match thread::Builder::new().spawn(move || output.run(sink)) {
                Ok(join) => self.join = Some(join),
                Err(_) => {
                    let mut state = self.output.state.lock().unwrap();
                    state.stats.acquired = Some(false);
                    state.stats.fail(SinkFailure::Acquire);
                }
            }
        }
        let waiter = cx.waker().clone();
        let mut state = self.output.state.lock().unwrap();
        match state.stats.acquired {
            Some(true) => Poll::Ready(Ok(())),
            Some(false) => Poll::Ready(Err(LoggingError::Acquire)),
            None => {
                let old = state.waiter.replace(waiter);
                drop(state);
                drop(old);
                Poll::Pending
            }
        }
    }

    fn poll_join(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), LoggingError>> {
        let Some(join) = self.join.as_ref() else {
            return Poll::Ready(Ok(()));
        };
        if join.is_finished() {
            let result = self
                .join
                .take()
                .unwrap()
                .join()
                .unwrap_or(Err(LoggingError::Release));
            return Poll::Ready(result);
        }
        let waiter = cx.waker().clone();
        let mut state = self.output.state.lock().unwrap();
        if state.done {
            // The completion wake can precede the thread returning. Recheck
            // is_finished on a later poll rather than blocking this caller.
            drop(state);
            waiter.wake();
        } else {
            let old = state.waiter.replace(waiter);
            drop(state);
            drop(old);
        }
        Poll::Pending
    }
}

/// Use directly or install the inert owner as a ManagedResource. On Pending
/// or failed startup keep this owner and drive shutdown to Released. Dropping
/// a live owner closes admission and joins all workers synchronously. That
/// fallback can block indefinitely on a stuck callback or stdout.
#[must_use]
pub struct LoggingOwner {
    workers: Vec<Worker>,
    started: bool,
    closing: bool,
    result: Result<(), LoggingError>,
}

impl LoggingOwner {
    /// Drive startup on a blocking caller thread for at most the cooperative
    /// budget. Pending retains the original acquisition for resumption.
    pub fn start_within(&mut self, budget: Duration) -> Poll<Result<(), LoggingError>> {
        drive(budget, |cx, _| self.poll_acquire(cx))
    }

    /// Close admission and wait cooperatively. The first budget sets the drain
    /// deadline. Subsequent calls observe the same cleanup, including after
    /// expiry, without extending that deadline. Zero skips queued work.
    pub fn shutdown_within(&mut self, budget: Duration) -> ReleaseCompletion<LoggingError> {
        match drive(budget, |cx, remaining| self.finish(cx, Some(remaining))) {
            Poll::Ready(result) => ReleaseCompletion::Released(result),
            Poll::Pending => ReleaseCompletion::Pending,
        }
    }

    fn close(&mut self, direct_budget: Option<Duration>) {
        if self.closing {
            return;
        }
        self.closing = true;
        let start = Instant::now();
        for worker in &self.workers {
            let mut state = worker.output.state.lock().unwrap();
            state.stats.closed = true;
            state.drain = Some((
                start,
                direct_budget.unwrap_or(worker.output.limits.operation_budget),
            ));
            worker.output.ready.notify_one();
        }
    }

    fn finish(
        &mut self,
        cx: &mut Context<'_>,
        direct_budget: Option<Duration>,
    ) -> Poll<Result<(), LoggingError>> {
        self.close(direct_budget);
        for worker in &mut self.workers {
            if let Err(error) = std::task::ready!(worker.poll_join(cx)) {
                self.result = Err(error);
            }
        }
        Poll::Ready(self.result)
    }
}

impl ManagedResource for LoggingOwner {
    type Error = LoggingError;

    fn poll_acquire(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        if self.closing {
            return Poll::Ready(Err(LoggingError::Closed));
        }
        if !self.started {
            for worker in &mut self.workers {
                std::task::ready!(worker.poll_start(cx))?;
            }
            self.started = true;
            for worker in &self.workers {
                worker.output.state.lock().unwrap().stats.closed = false;
            }
        }
        Poll::Ready(Ok(()))
    }

    fn poll_release(
        &mut self,
        cx: &mut Context<'_>,
        _budget: Duration,
    ) -> Result<ReleaseCompletion<Self::Error>, Self::Error> {
        // A zero observation budget still permits the worker to drain.
        // Only observe completion here, without waiting for callbacks.
        Ok(match self.finish(cx, None) {
            Poll::Ready(result) => ReleaseCompletion::Released(result),
            Poll::Pending => ReleaseCompletion::Pending,
        })
    }
}

impl Drop for LoggingOwner {
    fn drop(&mut self) {
        self.close(Some(Duration::ZERO));
        for worker in &mut self.workers {
            if let Some(join) = worker.join.take() {
                let _ = join.join();
            }
        }
    }
}

struct Caller(thread::Thread);

impl Wake for Caller {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn drive<T>(
    budget: Duration,
    mut poll: impl FnMut(&mut Context<'_>, Duration) -> Poll<T>,
) -> Poll<T> {
    let start = Instant::now();
    let waker = Waker::from(Arc::new(Caller(thread::current())));
    let mut cx = Context::from_waker(&waker);
    loop {
        let result = poll(&mut cx, budget.saturating_sub(start.elapsed()));
        let remaining = budget.saturating_sub(start.elapsed());
        if result.is_ready() || remaining.is_zero() {
            return result;
        }
        thread::park_timeout(remaining);
    }
}

#[cfg(test)]
#[path = "delivery_tests.rs"]
mod tests;
