//! Blocking, application-started workers for a single [JobStore] namespace.
//!
//! Register all kinds present in the store. Use a consistent system clock
//! across workers, bound handler and store latency within the lease, and
//! reconcile external effects by [JobId]. A lease can expire during a handler
//! and allow another worker to recover the job. There is no automatic renewal
//! or retry of a failed call.

use super::{Claim, InvalidJob, Job, JobId, JobStore, Outcome, identifier, lease_expiry};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, btree_map::Entry},
    fmt,
    marker::PhantomData,
    sync::{Arc, Condvar, Mutex},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// A registered kind paired with its payload schema.
#[derive(Debug)]
pub struct JobKind<T>(String, PhantomData<fn(T) -> T>);

impl<T: Serialize> JobKind<T> {
    /// Build an immediate (zero) or delayed submission for this handler.
    pub fn job(&self, id: &str, available_at_ms: i64, payload: &T) -> Result<Job, InvalidJob> {
        Job::new(id, &self.0, available_at_ms, payload)
    }
}

type Handler<R> = dyn Fn(&Claim) -> Result<R, RunError> + Send + Sync;
type Routes<R> = BTreeMap<String, Box<Handler<R>>>;

#[cfg(feature = "jobs-retry")]
use super::retry::{Decision, Policy, RetryStore};

#[cfg(feature = "jobs-retry")]
/// Typed handlers for a single retry-enabled namespace.
#[derive(Default)]
pub struct RetryHandlers(Routes<Decision>);

#[cfg(feature = "jobs-retry")]
impl RetryHandlers {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register the opted-in kind. Already submitted jobs always use their
    /// own saved limit and delay, even if the application policy has changed.
    pub fn register<T, F>(&mut self, policy: &Policy, handler: F) -> Result<JobKind<T>, InvalidJob>
    where
        T: DeserializeOwned + 'static,
        F: Fn(&JobId, T) -> Decision + Send + Sync + 'static,
    {
        register(&mut self.0, policy.kind(), handler)
    }
}

/// Explicit, case-sensitive routing shared by all workers in one run.
#[derive(Default)]
pub struct Handlers(Routes<Outcome>);

impl Handlers {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reject invalid or duplicate kinds without replacing an existing handler.
    /// The callback receives the original ID, including on recovered deliveries.
    pub fn register<T, F>(&mut self, kind: &str, handler: F) -> Result<JobKind<T>, InvalidJob>
    where
        T: DeserializeOwned + 'static,
        F: Fn(&JobId, T) -> Outcome + Send + Sync + 'static,
    {
        register(&mut self.0, kind, handler)
    }
}

fn register<T, F, R>(
    routes: &mut Routes<R>,
    kind: &str,
    handler: F,
) -> Result<JobKind<T>, InvalidJob>
where
    T: DeserializeOwned + 'static,
    F: Fn(&JobId, T) -> R + Send + Sync + 'static,
{
    let name = identifier(kind)?;
    let Entry::Vacant(slot) = routes.entry(name.clone()) else {
        return Err(InvalidJob("duplicate job handler"));
    };
    slot.insert(Box::new(move |claim| {
        let job = &claim.job;
        let payload = job
            .decode::<T>()
            .map_err(|_| RunError::InvalidPayload(job.id().clone()))?;
        if now_ms()? >= claim.expires_at_ms {
            return Err(RunError::Expired(job.id().clone()));
        }
        Ok(handler(job.id(), payload))
    }));
    Ok(JobKind(name, PhantomData))
}

fn dispatch<R>(routes: &Routes<R>, claim: &Claim) -> Result<R, RunError> {
    let job = &claim.job;
    let handle = routes
        .get(job.kind())
        .ok_or_else(|| RunError::UnknownKind(job.id().clone()))?;
    handle(claim)
}

/// A run stops on worker error. A reported error does not roll back other
/// admitted work. Reconcile uncertain effects and unsettled jobs in the store.
#[derive(Debug, PartialEq, Eq)]
pub enum RunError {
    Spawn,
    WorkerPanicked,
    /// Opening a store or claiming a job failed.
    Store,
    Clock,
    UnknownKind(JobId),
    InvalidPayload(JobId),
    /// Lease already expired before handler dispatch.
    Expired(JobId),
    /// The store refused the original claim's fence.
    Refused(JobId),
    /// The finish call failed and the durable outcome may be uncertain.
    Settlement(JobId),
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "job runner stopped: {self:?}")
    }
}

impl std::error::Error for RunError {}

fn now_ms() -> Result<i64, RunError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| RunError::Clock)?
        .as_millis()
        .try_into()
        .map_err(|_| RunError::Clock)
}

/// Cloneable, one-way shutdown signal for a runner.
#[derive(Clone, Debug)]
pub struct Stop(Arc<(Mutex<bool>, Condvar)>);

impl Stop {
    /// Close admission and wake all idle workers. This does not wait for them.
    pub fn stop(&self) {
        *self.0.0.lock().unwrap() = true;
        self.0.1.notify_all();
    }

    fn stopped(&self) -> bool {
        *self.0.0.lock().unwrap()
    }

    fn wait(&self, poll: Duration) {
        let (flag, wake) = &*self.0;
        drop(
            wake.wait_timeout_while(flag.lock().unwrap(), poll, |stopped| !*stopped)
                .unwrap(),
        );
    }
}

// Signal peers even when a callback unwinds while another worker is joining.
struct StopOnExit<'a>(&'a Stop);

impl Drop for StopOnExit<'_> {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// One blocking run with at most one outstanding claim per worker.
#[derive(Debug)]
pub struct Runner {
    workers: usize,
    lease_ms: i64,
    poll: Duration,
    stop: Stop,
}

impl Runner {
    /// Select a positive worker count and lease and idle polling intervals
    /// of 1 ms through 24 hours each. Construction starts no threads.
    pub fn new(workers: usize, lease_ms: i64, poll_ms: i64) -> Result<Self, InvalidJob> {
        if workers == 0 {
            return Err(InvalidJob("worker count must be positive"));
        }
        lease_expiry(0, lease_ms)?;
        if !(1..=86_400_000).contains(&poll_ms) {
            return Err(InvalidJob("invalid job poll interval"));
        }
        Ok(Self {
            workers,
            lease_ms,
            poll: Duration::from_millis(poll_ms as u64),
            stop: Stop(Arc::default()),
        })
    }

    pub fn stop_handle(&self) -> Stop {
        self.stop.clone()
    }

    /// Block until stopped or a worker fails, draining admitted work and
    /// joining all spawned threads. Each worker opens its own store using
    /// the application's factory. Set timeouts there and in handlers.
    /// Shutdown is cooperative and cannot interrupt blocking calls.
    ///
    /// Admission is the stop check immediately before each claim attempt.
    /// An admitted attempt can claim, dispatch and settle after [Stop::stop].
    /// Workers do not prefetch. On multiple failures one error is returned.
    pub fn run<S, F>(self, handlers: Handlers, open: F) -> Result<(), RunError>
    where
        S: JobStore,
        F: Fn() -> Result<S, S::Error> + Sync,
    {
        self.run_with(open, |store| {
            let Some(claim) = store
                .claim(now_ms()?, self.lease_ms)
                .map_err(|_| RunError::Store)?
            else {
                return Ok(false);
            };
            let outcome = dispatch(&handlers.0, &claim)?;
            if !store
                .finish(&claim, now_ms()?, outcome)
                .map_err(|_| RunError::Settlement(claim.job.id().clone()))?
            {
                return Err(RunError::Refused(claim.job.id().clone()));
            }
            Ok(true)
        })
    }

    #[cfg(feature = "jobs-retry")]
    /// Run retry-enabled kinds with the same supervision and admission
    /// contract as [Self::run]. Store clocks are sampled under lock.
    /// Delayed jobs stay in storage while workers continue polling.
    pub fn run_retry<S, F>(self, handlers: RetryHandlers, open: F) -> Result<(), RunError>
    where
        S: RetryStore,
        F: Fn() -> Result<S, S::Error> + Sync,
    {
        // Negative time is invalid in every store and therefore fails closed.
        let clock = || now_ms().unwrap_or(-1);
        self.run_with(open, |store| {
            let Some(claim) = store
                .claim(clock, self.lease_ms)
                .map_err(|_| RunError::Store)?
            else {
                return Ok(false);
            };
            let decision = dispatch(&handlers.0, &claim)?;
            if !store
                .settle(&claim, clock, decision)
                .map_err(|_| RunError::Settlement(claim.job.id().clone()))?
            {
                return Err(RunError::Refused(claim.job.id().clone()));
            }
            Ok(true)
        })
    }

    fn run_with<S, E>(
        &self,
        open: impl Fn() -> Result<S, E> + Sync,
        step: impl Fn(&mut S) -> Result<bool, RunError> + Sync,
    ) -> Result<(), RunError> {
        thread::scope(|scope| {
            let mut threads = Vec::new();
            let mut result = Ok(());
            for _ in 0..self.workers {
                if self.stop.stopped() {
                    break;
                }
                match thread::Builder::new().spawn_scoped(scope, || {
                    // Signal peers before the application store is dropped.
                    let mut store;
                    let _shutdown = StopOnExit(&self.stop);
                    store = open().map_err(|_| RunError::Store)?;
                    while !self.stop.stopped() {
                        if !step(&mut store)? {
                            self.stop.wait(self.poll);
                        }
                    }
                    Ok(())
                }) {
                    Ok(worker) => threads.push(worker),
                    Err(_) => {
                        self.stop.stop();
                        result = Err(RunError::Spawn);
                        break;
                    }
                }
            }
            for worker in threads {
                result = result.and(worker.join().unwrap_or(Err(RunError::WorkerPanicked)));
            }
            result
        })
    }
}
