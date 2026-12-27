#![cfg(all(feature = "jobs-runner", not(target_arch = "wasm32")))]

use std::{sync::mpsc, thread, time::Duration};
use yetlet::jobs::{
    Claim, Job, JobId, JobStore, Outcome, Status,
    runner::{Handlers, RunError, Runner},
};

const WATCHDOG: Duration = Duration::from_secs(5);

#[test]
fn invalid_kinds_and_zero_capacity_are_rejected() {
    assert!(
        Handlers::new()
            .register::<u32, _>("bad kind", |_, _| panic!("invalid registration"))
            .is_err()
    );
    assert!(Runner::new(0, 60_000, 100).is_err());
}

#[cfg(feature = "jobs-sqlite")]
#[test]
fn two_slots_claim_only_two_and_stop_drains_both() {
    use yetlet::jobs::sqlite::SqliteStore;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("jobs.db");
    let mut store = SqliteStore::open(&path).unwrap();
    let mut handlers = Handlers::new();
    let (entered, started) = mpsc::channel();
    let kind = handlers
        .register::<u32, _>("index", move |id, value| {
            // Each callback keeps its slot until the application signals release.
            let (release, wait) = mpsc::channel();
            entered.send((id.clone(), value, release)).unwrap();
            wait.recv_timeout(WATCHDOG).unwrap();
            Outcome::Succeeded
        })
        .unwrap();
    assert!(
        handlers
            .register::<String, _>("index", |_, _| panic!("replaced handler"))
            .is_err()
    );
    let jobs = [1, 2, 3].map(|index| kind.job(&format!("item-{index}"), 0, &index).unwrap());
    for job in &jobs {
        assert!(store.submit(job).unwrap());
    }

    let runner = Runner::new(2, 60_000, 100).unwrap();
    let stop = runner.stop_handle();
    thread::scope(|s| {
        let file = &path;
        let running = s.spawn(move || runner.run(handlers, || SqliteStore::open(file)));
        let calls = [
            started.recv_timeout(WATCHDOG),
            started.recv_timeout(WATCHDOG),
        ];
        let states = jobs.each_ref().map(|job| store.status(job.id()));
        stop.stop();
        let mut dispatched = calls.map(|call| {
            let (id, value, release) = call.unwrap();
            release.send(()).unwrap();
            (id, value)
        });
        running.join().unwrap().unwrap();
        dispatched.sort();
        assert_eq!(
            dispatched,
            [(jobs[0].id().clone(), 1), (jobs[1].id().clone(), 2)]
        );
        let [a, b, c] = states.map(Result::unwrap);
        for active in [a, b] {
            assert!(matches!(
                active,
                Some(Status::Claimed { generation: 1, .. })
            ));
        }
        assert_eq!(c, Some(Status::Pending { available_at_ms: 0 }));
        assert!(started.try_recv().is_err());
    });

    drop(store);
    let mut reopened = SqliteStore::open(&path).unwrap();
    for job in &jobs[..2] {
        assert_eq!(reopened.status(job.id()).unwrap(), Some(Status::Succeeded));
    }
    assert_eq!(
        reopened.status(jobs[2].id()).unwrap(),
        Some(Status::Pending { available_at_ms: 0 })
    );
    drop(reopened);
    dir.close().unwrap();
    assert!(!path.exists());
}

// One scripted poll isolates dispatcher and settlement failures that a healthy
// SQLite connection cannot reproduce on demand.
#[derive(Debug, PartialEq)]
enum Event {
    Poll,
    Dispatch(JobId, u32),
    Finish(Claim, Outcome),
}

struct OnePoll {
    events: mpsc::Sender<Event>,
    item: Result<Option<Claim>, ()>,
    finish: Result<bool, ()>,
}

impl JobStore for OnePoll {
    type Error = ();
    fn submit(&mut self, _: &Job) -> Result<bool, ()> {
        unreachable!()
    }
    fn status(&mut self, _: &JobId) -> Result<Option<Status>, ()> {
        unreachable!()
    }
    fn claim(&mut self, _: i64, _: i64) -> Result<Option<Claim>, ()> {
        self.events.send(Event::Poll).unwrap();
        std::mem::replace(&mut self.item, Err(()))
    }
    fn finish(&mut self, claim: &Claim, _: i64, outcome: Outcome) -> Result<bool, ()> {
        self.events
            .send(Event::Finish(claim.clone(), outcome))
            .unwrap();
        self.finish
    }
}

#[test]
fn idle_poll_is_interrupted_by_stop() {
    let (events, polls) = mpsc::channel();
    let (done, finished) = mpsc::channel();
    let runner = Runner::new(1, 60_000, 20_000).unwrap();
    let stop = runner.stop_handle();
    let mut handlers = Handlers::new();
    handlers
        .register::<u32, _>("index", |_, _| panic!("no job"))
        .unwrap();
    thread::scope(|s| {
        let running = s.spawn(move || {
            let result = runner.run(handlers, || {
                Ok(OnePoll {
                    events: events.clone(),
                    item: Ok(None),
                    finish: Ok(true),
                })
            });
            done.send(result).unwrap();
        });
        let first = polls.recv_timeout(WATCHDOG);
        stop.stop();
        let result = finished.recv_timeout(WATCHDOG);
        running.join().unwrap();
        assert_eq!(first.unwrap(), Event::Poll);
        assert_eq!(result.unwrap(), Ok(()));
        assert!(polls.try_recv().is_err());
    });
}

fn dispatch(item: Claim, settlement: Result<bool, ()>) -> (RunError, Vec<Event>) {
    let (events, log) = mpsc::channel();
    let mut handlers = Handlers::new();
    let called = events.clone();
    handlers
        .register::<u32, _>("index", move |id, value| {
            called.send(Event::Dispatch(id.clone(), value)).unwrap();
            Outcome::Succeeded
        })
        .unwrap();
    let runner = Runner::new(1, 60_000, 100).unwrap();
    let error = runner
        .run(handlers, || {
            Ok(OnePoll {
                events: events.clone(),
                item: Ok(Some(item.clone())),
                finish: settlement,
            })
        })
        .unwrap_err();
    (error, log.try_iter().collect())
}

#[test]
fn unknown_kind_bad_payload_and_expired_claim_do_not_dispatch_or_settle() {
    let id = JobId::new("item").unwrap();
    for (job, expiry, error) in [
        (
            Job::new("item", "unregistered", 0, &42).unwrap(),
            i64::MAX,
            RunError::UnknownKind(id.clone()),
        ),
        (
            Job::new("item", "index", 0, "wrong type").unwrap(),
            i64::MAX,
            RunError::InvalidPayload(id.clone()),
        ),
        (
            Job::new("item", "index", 0, &42).unwrap(),
            1,
            RunError::Expired(id),
        ),
    ] {
        let item = Claim {
            job,
            generation: 1,
            expires_at_ms: expiry,
        };
        assert_eq!(dispatch(item, Ok(true)), (error, vec![Event::Poll]));
    }
}

#[test]
fn refused_and_uncertain_settlement_are_reported_once() {
    let item = Claim {
        job: Job::new("item", "index", 0, &42).unwrap(),
        generation: 7,
        expires_at_ms: i64::MAX,
    };
    let id = item.job.id().clone();
    for (response, error) in [
        (Ok(false), RunError::Refused(id.clone())),
        (Err(()), RunError::Settlement(id.clone())),
    ] {
        assert_eq!(
            dispatch(item.clone(), response),
            (
                error,
                vec![
                    Event::Poll,
                    Event::Dispatch(id.clone(), 42),
                    Event::Finish(item.clone(), Outcome::Succeeded),
                ]
            )
        );
    }
}

#[test]
fn handler_panic_wakes_idle_sibling_without_settlement() {
    use std::sync::Mutex;

    let item = Mutex::new(Some(Claim {
        job: Job::new("item", "index", 0, &42).unwrap(),
        generation: 1,
        expires_at_ms: i64::MAX,
    }));
    let (events, polls) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let wait = Mutex::new(wait);
    let (done, finished) = mpsc::channel();
    let runner = Runner::new(2, 60_000, 20_000).unwrap();
    let stop = runner.stop_handle();
    let mut handlers = Handlers::new();
    handlers
        .register::<u32, _>("index", move |_, _| {
            wait.lock().unwrap().recv_timeout(WATCHDOG).unwrap();
            panic!("expected application panic");
        })
        .unwrap();
    thread::scope(|s| {
        let running = s.spawn(move || {
            let result = runner.run(handlers, || {
                Ok(OnePoll {
                    events: events.clone(),
                    item: Ok(item.lock().unwrap().take()),
                    finish: Ok(true),
                })
            });
            done.send(result).unwrap();
        });
        // Only one factory call can take the job. Let both workers poll before panicking.
        let first = polls.recv_timeout(WATCHDOG);
        let second = polls.recv_timeout(WATCHDOG);
        let released = release.send(());
        let result = finished.recv_timeout(WATCHDOG);
        if result.is_err() {
            stop.stop();
        }
        running.join().unwrap();
        assert_eq!(first.unwrap(), Event::Poll);
        assert_eq!(second.unwrap(), Event::Poll);
        released.unwrap();
        assert_eq!(result.unwrap(), Err(RunError::WorkerPanicked));
        assert!(polls.try_recv().is_err());
    });
}
