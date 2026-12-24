use super::*;
use crate::composition::{Host, HostActivity, HostGroup, Managed, ResourceGroup, WorkerCompletion};
use std::sync::{OnceLock, atomic::AtomicUsize, mpsc};
use tracing::{Dispatch, dispatcher::with_default};
use tracing_subscriber::{Layer, prelude::*};

const WAIT: Duration = Duration::from_secs(5);
const LIMITS: SinkLimits = SinkLimits {
    records: 8,
    bytes: 8192,
    operation_budget: WAIT,
};

fn prepare(
    sinks: Vec<SinkSpec>,
) -> Result<(LoggingOwner, LoggingLayer, LoggingStatus), LoggingError> {
    Logging::prepare(
        LogIdentity::new("app", "instance", "run").unwrap(),
        RecordLimits::default(),
        FieldPolicy {
            targets: &["service"],
            events: &["processed"],
            fields: &["value"],
        },
        sinks,
    )
}

fn emit() {
    tracing::info!(target: "service", event = "processed", value = 1, credential = "PRIVATE", request = "PRIVATE");
}

fn reconcile(stats: SinkSnapshot) {
    assert_eq!(
        stats.accepted,
        stats.delivered + stats.failed + stats.discarded + stats.pending as u64
    );
    assert_eq!(stats.retries, 0);
    assert_eq!(stats.pending, 0);
    assert_eq!(stats.pending_bytes, 0);
    assert_eq!(stats.attempts, stats.delivered + stats.failed);
    assert!(stats.closed);
}

#[test]
fn inert_validation_checks_each_destination_and_aggregate_before_start() {
    let stdout = |limits| SinkSpec::stdout("out", limits);
    let invalid = |specs| assert!(matches!(prepare(specs), Err(LoggingError::InvalidSinks)));
    invalid(vec![]);
    invalid((0..17).map(|_| stdout(LIMITS)).collect());
    invalid(vec![stdout(LIMITS), stdout(LIMITS)]);
    invalid(vec![SinkSpec::stdout("bad name", LIMITS)]);
    for limits in [
        SinkLimits {
            records: 0,
            ..LIMITS
        },
        SinkLimits { bytes: 0, ..LIMITS },
        SinkLimits {
            operation_budget: Duration::ZERO,
            ..LIMITS
        },
        SinkLimits {
            records: 1_048_576,
            ..LIMITS
        },
        SinkLimits {
            bytes: 256 * 1024 * 1024,
            ..LIMITS
        },
        SinkLimits {
            records: usize::MAX,
            ..LIMITS
        },
        SinkLimits {
            bytes: usize::MAX,
            ..LIMITS
        },
    ] {
        invalid(vec![stdout(LIMITS), SinkSpec::stdout("other", limits)]);
    }
    let (owner, _, status) = prepare(vec![stdout(LIMITS)]).unwrap();
    assert_eq!(status.sinks()[0].acquired, None);
    drop(owner);
    assert_eq!(status.sinks()[0].released, None);
}

struct Observer(Arc<AtomicUsize>);
impl<S: tracing::Subscriber> Layer<S> for Observer {
    fn on_event(&self, _: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        self.0.fetch_add(1, Relaxed);
    }
}

struct DiagnosticSink {
    dispatch: Arc<OnceLock<Dispatch>>,
    lines: mpsc::Sender<Vec<u8>>,
    fail: bool,
}

impl DiagnosticSink {
    fn report(&self) {
        with_default(self.dispatch.get().unwrap(), emit);
    }
}

impl LogSink for DiagnosticSink {
    fn acquire(&mut self, budget: Duration) -> Result<(), SinkError> {
        assert_eq!(budget, WAIT);
        self.report();
        Ok(())
    }
    fn write(&mut self, line: &[u8], _: Duration) -> WriteOutcome {
        self.report();
        self.lines.send(line.to_vec()).unwrap();
        if self.fail {
            WriteOutcome::Failed
        } else {
            WriteOutcome::Delivered
        }
    }
    fn flush(&mut self, _: Duration) -> Result<(), SinkError> {
        self.report();
        if self.fail { Err(SinkError) } else { Ok(()) }
    }
    fn release(&mut self, _: Duration) -> Result<(), SinkError> {
        self.report();
        Ok(())
    }
}

#[test]
fn worker_callbacks_suppress_all_sdk_layers_but_keep_application_diagnostics() {
    let dispatch = Arc::new(OnceLock::new());
    let count = Arc::new(AtomicUsize::new(0));
    let (tx, rx) = mpsc::channel();
    let spec = |name, fail| {
        SinkSpec::custom(
            name,
            LIMITS,
            DiagnosticSink {
                dispatch: dispatch.clone(),
                lines: tx.clone(),
                fail,
            },
        )
    };
    let (mut owner, layer, status) = prepare(vec![spec("ok", false), spec("fails", true)]).unwrap();
    let (other_owner, other_layer, other_status) =
        prepare(vec![SinkSpec::stdout("unused", LIMITS)]).unwrap();
    dispatch
        .set(Dispatch::new(
            tracing_subscriber::registry()
                .with(layer)
                .with(other_layer)
                .with(Observer(count.clone())),
        ))
        .unwrap();
    assert_eq!(owner.start_within(WAIT), Poll::Ready(Ok(())));
    with_default(dispatch.get().unwrap(), emit);
    for _ in 0..2 {
        let line = rx.recv_timeout(WAIT).unwrap();
        let text = std::str::from_utf8(&line).unwrap();
        assert!(text.ends_with('\n') && !text.contains("PRIVATE"));
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&line).unwrap()["attributes"]["value"],
            1
        );
    }
    assert_eq!(
        owner.shutdown_within(WAIT),
        ReleaseCompletion::Released(Err(LoggingError::Release))
    );
    assert_eq!(count.load(Relaxed), 9);
    assert_eq!(other_status.sinks()[0].rejected, 1);
    assert!(rx.try_recv().is_err());
    let snapshots = status.sinks();
    assert!(!format!("{snapshots:?}").contains("PRIVATE"));
    for stats in &snapshots {
        reconcile(*stats);
        assert_eq!(
            (stats.accepted, stats.rejected, stats.released),
            (1, 0, Some(true))
        );
    }
    assert_eq!(
        (snapshots[0].delivered, snapshots[0].flushed),
        (1, Some(true))
    );
    assert_eq!(
        (snapshots[1].failed, snapshots[1].flushed),
        (1, Some(false))
    );
    assert_eq!(snapshots[1].last_failure, Some(SinkFailure::Flush));
    drop(other_owner);
}

struct Held {
    entered: mpsc::Sender<usize>,
    resume: mpsc::Receiver<()>,
    outcome: WriteOutcome,
}

impl LogSink for Held {
    fn write(&mut self, line: &[u8], budget: Duration) -> WriteOutcome {
        assert!(!budget.is_zero() && budget <= WAIT);
        self.entered.send(line.len()).unwrap();
        self.resume.recv_timeout(WAIT).unwrap();
        self.outcome
    }
}

struct Healthy(mpsc::Sender<()>);
impl LogSink for Healthy {
    fn write(&mut self, _: &[u8], _: Duration) -> WriteOutcome {
        self.0.send(()).unwrap();
        WriteOutcome::Delivered
    }
}

#[test]
fn held_write_charges_count_and_bytes_until_completion_while_peer_delivers() {
    let line: Arc<[u8]> = Arc::from(b"{}\n".as_slice());
    for (records, bytes) in [(2, 1024), (16, line.len() * 2)] {
        let (entered, writing) = mpsc::channel();
        let (resume, gate) = mpsc::channel();
        let (sent, received) = mpsc::channel();
        let (mut owner, _, status) = prepare(vec![
            SinkSpec::custom(
                "held",
                SinkLimits {
                    records,
                    bytes,
                    ..LIMITS
                },
                Held {
                    entered,
                    resume: gate,
                    outcome: WriteOutcome::Uncertain,
                },
            ),
            SinkSpec::custom("healthy", LIMITS, Healthy(sent)),
        ])
        .unwrap();
        let [held, healthy] = &*status.destinations else {
            unreachable!()
        };
        held.admit(&line);
        assert_eq!(held.snapshot().rejected, 1);
        assert_eq!(owner.start_within(WAIT), Poll::Ready(Ok(())));
        held.admit(&line);
        assert_eq!(writing.recv_timeout(WAIT).unwrap(), line.len());
        assert_eq!(held.snapshot().pending_bytes, line.len());
        held.admit(&line);
        held.admit(&line);
        let full = held.snapshot();
        assert_eq!(
            (
                full.accepted,
                full.pending,
                full.pending_bytes,
                full.rejected
            ),
            (2, 2, 6, 2)
        );
        assert!(full.saturated);

        let lock = held.state.lock().unwrap();
        held.admit(&line);
        healthy.admit(&line);
        received.recv_timeout(WAIT).unwrap();
        drop(lock);
        assert_eq!(held.snapshot().contention, 1);
        assert_eq!(
            owner.shutdown_within(Duration::ZERO),
            ReleaseCompletion::Pending
        );
        held.admit(&line);
        assert_eq!((held.snapshot().pending, held.snapshot().rejected), (2, 4));
        assert_eq!(held.snapshot().flushed, None);
        resume.send(()).unwrap();
        assert_eq!(
            owner.shutdown_within(WAIT),
            ReleaseCompletion::Released(Ok(()))
        );
        assert!(owner.workers.iter().all(|w| w.join.is_none()));
        let final_stats = held.snapshot();
        reconcile(final_stats);
        reconcile(healthy.snapshot());
        assert_eq!(
            (
                final_stats.uncertain,
                final_stats.failed,
                final_stats.discarded
            ),
            (1, 1, 1)
        );
        assert_eq!(final_stats.last_failure, Some(SinkFailure::Uncertain));
        assert!(healthy.snapshot().last_delivery.is_some());
        assert_eq!(healthy.snapshot().delivered, 1);
        assert_eq!(
            owner.start_within(WAIT),
            Poll::Ready(Err(LoggingError::Closed))
        );
    }
}

#[test]
fn counters_do_not_wrap_or_accept_an_unaccountable_record() {
    let (mut owner, _, status) = prepare(vec![SinkSpec::stdout("unused", LIMITS)]).unwrap();
    let d = &status.destinations[0];
    let mut state = d.state.lock().unwrap();
    state.stats.rejected = u64::MAX;
    state.stats.accepted = u64::MAX;
    state.stats.closed = false;
    d.contention.store(u64::MAX, Relaxed);
    d.admit(&Arc::from([]));
    drop(state);
    d.admit(&Arc::from([]));
    assert_eq!(d.snapshot().pending, 0);
    assert_eq!(d.snapshot().rejected, u64::MAX);
    assert_eq!(d.snapshot().contention, u64::MAX);
    assert_eq!(
        owner.shutdown_within(WAIT),
        ReleaseCompletion::Released(Ok(()))
    );
}

struct Partial(mpsc::Receiver<()>);
impl LogSink for Partial {
    fn acquire(&mut self, _: Duration) -> Result<(), SinkError> {
        self.0.recv_timeout(WAIT).unwrap();
        Err(SinkError)
    }
    fn write(&mut self, _: &[u8], _: Duration) -> WriteOutcome {
        unreachable!()
    }
}

#[test]
fn pending_and_failed_acquisition_retain_partial_workers_until_release() {
    let (resume, gate) = mpsc::channel();
    let (mut owner, _, status) = prepare(vec![
        SinkSpec::stdout("first", LIMITS),
        SinkSpec::custom("second", LIMITS, Partial(gate)),
        SinkSpec::stdout("never", LIMITS),
    ])
    .unwrap();
    assert_eq!(owner.start_within(Duration::from_millis(20)), Poll::Pending);
    assert!(status.sinks().iter().all(|s| s.closed));
    resume.send(()).unwrap();
    assert_eq!(
        owner.start_within(WAIT),
        Poll::Ready(Err(LoggingError::Acquire))
    );
    assert_eq!(status.sinks()[0].acquired, Some(true));
    assert_eq!(status.sinks()[0].released, None);
    assert_eq!(status.sinks()[1].acquired, Some(false));
    assert_eq!(
        owner.shutdown_within(WAIT),
        ReleaseCompletion::Released(Ok(()))
    );
    let stats = status.sinks();
    assert_eq!(stats[0].released, Some(true));
    assert_eq!(stats[1].released, Some(true));
    assert_eq!(stats[1].flushed, None);
    assert_eq!(stats[2].acquired, None);
    assert_eq!(stats[2].released, None);
    assert!(owner.workers.iter().all(|w| w.join.is_none()));
}

struct Panics;
impl LogSink for Panics {
    fn write(&mut self, _: &[u8], _: Duration) -> WriteOutcome {
        panic!("PRIVATE");
    }
}

#[test]
fn unwinding_write_is_uncertain_and_cleanup_is_terminal() {
    let (mut owner, layer, status) =
        prepare(vec![SinkSpec::custom("sink", LIMITS, Panics)]).unwrap();
    assert_eq!(owner.start_within(WAIT), Poll::Ready(Ok(())));
    tracing::subscriber::with_default(tracing_subscriber::registry().with(layer), emit);
    for _ in 0..2 {
        assert_eq!(
            owner.shutdown_within(WAIT),
            ReleaseCompletion::Released(Err(LoggingError::Release))
        );
    }
    let stats = status.sinks()[0];
    reconcile(stats);
    assert_eq!(stats.uncertain, 1);
    assert_eq!(stats.last_failure, Some(SinkFailure::Panic));
    assert!(!format!("{stats:?}").contains("PRIVATE"));
}

struct Demo(LoggingOwner);
struct Activity;
impl Host for Demo {
    type Error = LoggingError;
    type Activity = Activity;
    type Resources = Managed<LoggingOwner, ()>;
    fn name(&self) -> &'static str {
        "demo"
    }
    fn into_resources(self) -> ResourceGroup<Activity, Self::Resources> {
        ResourceGroup::new(Activity).with_managed_resource("logging", self.0)
    }
}

impl HostActivity for Activity {
    type Error = LoggingError;
    fn poll_start(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }
    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }
    fn poll_finished(&mut self, _: &mut Context<'_>) -> Poll<()> {
        Poll::Ready(())
    }
    fn request_shutdown(&mut self, _: &mut Context<'_>) -> Result<(), Self::Error> {
        Ok(())
    }
    fn poll_join(
        &mut self,
        _: &mut Context<'_>,
        _: Duration,
    ) -> Result<WorkerCompletion<Self::Error>, Self::Error> {
        Ok(WorkerCompletion::Joined(Ok(())))
    }
}

#[test]
fn managed_host_drives_same_inert_owner_through_acquire_and_release() {
    let (owner, _, status) = prepare(vec![SinkSpec::stdout("stream", LIMITS)]).unwrap();
    let mut hosts = HostGroup::new().with_host(Demo(owner)).build().unwrap();
    assert_eq!(status.sinks()[0].acquired, None);
    hosts.run().unwrap();
    let stats = status.sinks()[0];
    assert_eq!(stats.acquired, Some(true));
    assert_eq!(stats.flushed, Some(true));
    assert_eq!(stats.released, Some(true));
    reconcile(stats);
}

#[test]
fn orderly_drain_finishes_queued_work_before_flush_and_release() {
    managed_drain(WAIT);
}

#[test]
fn zero_budget_managed_poll_allows_queued_delivery() {
    managed_drain(Duration::ZERO);
}

fn managed_drain(observation_budget: Duration) {
    let (entered, writing) = mpsc::channel();
    let (resume, gate) = mpsc::channel();
    let (mut owner, _, status) = prepare(vec![SinkSpec::custom(
        "held",
        LIMITS,
        Held {
            entered,
            resume: gate,
            outcome: WriteOutcome::Delivered,
        },
    )])
    .unwrap();
    let destination = &status.destinations[0];
    let line: Arc<[u8]> = Arc::from(b"{}\n".as_slice());
    assert_eq!(owner.start_within(WAIT), Poll::Ready(Ok(())));
    destination.admit(&line);
    assert_eq!(writing.recv_timeout(WAIT).unwrap(), line.len());
    destination.admit(&line);
    let mut cx = Context::from_waker(Waker::noop());
    assert_eq!(
        owner.poll_release(&mut cx, observation_budget),
        Ok(ReleaseCompletion::Pending)
    );
    assert!(destination.snapshot().closed);
    resume.send(()).unwrap();
    assert_eq!(writing.recv_timeout(WAIT).unwrap(), line.len());
    assert_eq!(destination.snapshot().flushed, None);
    resume.send(()).unwrap();
    assert_eq!(
        owner.shutdown_within(WAIT),
        ReleaseCompletion::Released(Ok(()))
    );
    let stats = destination.snapshot();
    reconcile(stats);
    assert_eq!(
        (stats.attempts, stats.delivered, stats.discarded),
        (2, 2, 0)
    );
    assert_eq!((stats.flushed, stats.released), (Some(true), Some(true)));
}
