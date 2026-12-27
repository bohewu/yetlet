#![cfg(all(
    feature = "jobs-retry",
    any(feature = "jobs-sqlite", feature = "jobs-postgres"),
    not(target_arch = "wasm32")
))]

//! Run the same transitions on dedicated SQLite files and on an explicitly
//! selected disposable loopback PostgreSQL database.

use std::{
    env,
    fmt::Debug,
    fs,
    io::ErrorKind,
    path::Path,
    process::Command,
    sync::Barrier,
    thread,
    time::{Duration, Instant},
};
use yetlet::jobs::{
    Job, JobStore, Outcome, Status,
    retry::{Decision, Policy, RetryStore, State},
};

fn job(id: &str) -> Job {
    Job::new(id, "invoice", 10, &42).unwrap()
}

fn policy(limit: i64) -> Policy {
    Policy::new("invoice", limit, 7).unwrap()
}

fn transitions<S: RetryStore + Send>(open: impl Fn(&str) -> S)
where
    S::Error: Debug,
{
    let mut db = open("leases");
    let mut other = open("different");
    let task = job("lease");
    for store in [&mut db, &mut other] {
        assert!(store.submit(&task, &policy(2)).unwrap());
        let initial = store.status(task.id()).unwrap().unwrap();
        assert_eq!(initial.attempts, 0);
        assert_eq!(initial.state, State::Pending);
        assert!(store.claim(|| 9, 20).unwrap().is_none());
    }
    let old = db.claim(|| 10, 20).unwrap().unwrap();
    let foreign = other.claim(|| 10, 20).unwrap().unwrap();
    assert_eq!(old.job, foreign.job);
    for decision in [Decision::Succeeded, Decision::Failed, Decision::Retryable] {
        assert!(!db.settle(&foreign, || 11, decision).unwrap());
        assert!(!db.settle(&old, || 30, decision).unwrap());
    }
    assert_eq!(
        db.status(task.id()).unwrap().unwrap().state,
        State::Claimed { expires_at_ms: 30 }
    );
    let next = db.claim(|| 30, 20).unwrap().unwrap();
    assert_eq!((next.generation, next.expires_at_ms), (2, 50));
    for decision in [Decision::Succeeded, Decision::Failed, Decision::Retryable] {
        assert!(!db.settle(&old, || 31, decision).unwrap());
    }
    assert!(db.settle(&next, || 49, Decision::Retryable).unwrap());
    assert_eq!(db.status(task.id()).unwrap().unwrap().state, State::Failed);

    for (id, limit, decision, expected) in [
        ("one", 1, Decision::Retryable, State::Failed),
        ("permanent", 3, Outcome::Failed.into(), State::Failed),
        ("success", 3, Decision::Succeeded, State::Succeeded),
    ] {
        let task = job(id);
        assert!(db.submit(&task, &policy(limit)).unwrap());
        let claim = db.claim(|| 100, 10).unwrap().unwrap();
        assert!(db.settle(&claim, || 101, decision).unwrap());
        assert!(!db.settle(&claim, || 101, Decision::Retryable).unwrap());
        assert_eq!(db.status(task.id()).unwrap().unwrap().state, expected);
    }
    for limit in [1, 3] {
        let task = job(&format!("expire-{limit}"));
        assert!(db.submit(&task, &policy(limit)).unwrap());
        for n in 1..=limit {
            let claim = db.claim(|| 100 + n, 1).unwrap().unwrap();
            assert_eq!(claim.generation, n);
        }
        // No other work can be dispatched, but the scan must still commit.
        assert!(db.claim(|| 101 + limit, 1).unwrap().is_none());
        let status = open("leases").status(task.id()).unwrap().unwrap();
        assert_eq!((status.state, status.attempts), (State::Failed, limit));
    }
    assert!(db.claim(|| 200, 10).unwrap().is_none());

    // An abandoned backlog is recovered in bounded transactions.
    let abandoned = (0..17)
        .map(|n| job(&format!("backlog-{n}")))
        .collect::<Vec<_>>();
    for task in &abandoned {
        assert!(db.submit(task, &policy(1)).unwrap());
        assert!(db.claim(|| 150, 1).unwrap().is_some());
    }
    for count in [16, 17] {
        assert!(db.claim(|| 151, 1).unwrap().is_none());
        assert_eq!(
            abandoned
                .iter()
                .filter(|task| { db.status(task.id()).unwrap().unwrap().state == State::Failed })
                .count(),
            count
        );
    }

    let task = job("race");
    assert!(db.submit(&task, &policy(3)).unwrap());
    let claim = &db.claim(|| 200, 10).unwrap().unwrap();
    let mut peer = open("leases");
    let start = &Barrier::new(2);
    let result = thread::scope(|scope| {
        [
            (&mut db, Decision::Succeeded),
            (&mut peer, Decision::Retryable),
        ]
        .map(|(store, decision)| {
            scope.spawn(move || {
                start.wait();
                store.settle(claim, || 201, decision).unwrap()
            })
        })
        .map(|worker| worker.join().unwrap())
    });
    let expected = match result {
        [true, false] => State::Succeeded,
        [false, true] => State::Waiting { retry_at_ms: 208 },
        _ => panic!("expected exactly one settlement"),
    };
    assert_eq!(db.status(task.id()).unwrap().unwrap().state, expected);
}

fn invalid<S: RetryStore>(mut db: S, corrupt: impl Fn())
where
    S::Error: Debug,
{
    for (limit, delay) in [(0, 1), (-1, 1), (1, 0), (1, -1)] {
        assert!(Policy::new("invoice", limit, delay).is_err());
    }
    let task = job("validation");
    assert!(
        db.submit(&task, &Policy::new("other", 2, 7).unwrap())
            .is_err()
    );
    assert!(db.status(task.id()).unwrap().is_none());
    assert!(db.submit(&task, &policy(2)).unwrap());
    for (now, lease) in [(-1, 1), (10, 0), (10, 86_400_001), (i64::MAX, 1)] {
        assert!(db.claim(|| now, lease).is_err());
    }
    let claim = db.claim(|| i64::MAX - 5, 5).unwrap().unwrap();
    assert_eq!(claim.generation, 1);
    let active = db.status(task.id()).unwrap();
    for now in [-1, i64::MAX - 4] {
        assert!(db.settle(&claim, || now, Decision::Retryable).is_err());
        assert_eq!(db.status(task.id()).unwrap(), active);
    }
    corrupt();
    assert!(db.status(task.id()).is_err());
    assert!(
        db.settle(&claim, || i64::MAX - 4, Decision::Succeeded)
            .is_err()
    );
}

fn checkpoint(dir: &Path, phase: &str) -> ! {
    fs::write(dir.join(phase), []).unwrap();
    thread::sleep(Duration::from_secs(20));
    panic!("worker was not killed at {phase}");
}

// One synthetic business effect keyed by original ID, outside the queue.
fn effect(dir: &Path, task: &Job) -> bool {
    match fs::File::create_new(dir.join(task.id().as_str())) {
        Ok(file) => {
            file.sync_all().unwrap();
            true
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => false,
        Err(e) => panic!("effect failed: {e}"),
    }
}

fn restart<S: RetryStore + Send>(test: &str, dir: &Path, open: impl Fn() -> S)
where
    S::Error: Debug,
{
    let task = job("original");
    if let Ok(phase) = env::var("YETLET_RETRY_PHASE") {
        let mut db = open();
        let now = match phase.as_str() {
            "dispatch" => 10,
            "effect" => 30,
            "uncommitted" => 50,
            "reply" => 70,
            _ => panic!("unexpected phase"),
        };
        let claim = db.claim(|| now, 20).unwrap().unwrap();
        assert_eq!(claim.job, task);
        if phase != "dispatch" {
            assert_eq!(effect(dir, &claim.job), phase == "effect");
        }
        if phase == "uncommitted" {
            for id in ["last-a", "last-b"] {
                assert!(db.submit(&job(id), &policy(1)).unwrap());
                assert!(db.claim(|| 51, 1).unwrap().is_some());
            }
            // The scan samples a cutoff, then rechecks each locked row.
            // Interrupt at row two, after row one's UPDATE but before COMMIT.
            let calls = std::cell::Cell::new(0);
            db.claim(
                || {
                    calls.set(calls.get() + 1);
                    if calls.get() == 3 {
                        checkpoint(dir, "uncommitted");
                    }
                    52
                },
                1,
            )
            .unwrap();
            panic!("expected an interrupted transaction");
        }
        if phase == "reply" {
            // The store committed, but the worker dies before its caller
            // receives an outcome. The parent must reconcile by ID.
            assert!(db.settle(&claim, || 72, Decision::Retryable).unwrap());
        }
        checkpoint(dir, &phase);
    }

    assert!(open().submit(&task, &policy(5)).unwrap());
    for (index, phase) in ["dispatch", "effect", "uncommitted", "reply"]
        .into_iter()
        .enumerate()
    {
        let mut child = Command::new(env::current_exe().unwrap())
            .args(["--exact", test, "--include-ignored"])
            .env("YETLET_RETRY_DIR", dir)
            .env("YETLET_RETRY_PHASE", phase)
            .spawn()
            .unwrap();
        let start = Instant::now();
        while !dir.join(phase).exists() && start.elapsed() < Duration::from_secs(10) {
            assert!(
                child.try_wait().unwrap().is_none(),
                "worker exited at {phase}"
            );
            thread::sleep(Duration::from_millis(10));
        }
        child.kill().unwrap();
        let exit = child.wait().unwrap();
        assert!(dir.join(phase).exists() && !exit.success(), "{phase}");
        let mut db = open();
        let status = db.status(task.id()).unwrap().unwrap();
        let attempts = index as i64 + 1;
        assert_eq!(status.attempts, attempts);
        assert_eq!(status.policy, policy(5));
        assert_eq!(status.available_at_ms, 10);
        let expected = if phase == "reply" {
            State::Waiting { retry_at_ms: 79 }
        } else {
            State::Claimed {
                expires_at_ms: 10 + attempts * 20,
            }
        };
        assert_eq!(status.state, expected);
        if index >= 2 {
            for id in ["last-a", "last-b"] {
                let final_attempt = db.status(job(id).id()).unwrap().unwrap();
                let expected = if phase == "uncommitted" {
                    State::Claimed { expires_at_ms: 52 }
                } else {
                    State::Failed
                };
                assert_eq!(final_attempt.state, expected);
            }
        }
        assert_eq!(dir.join(task.id().as_str()).exists(), index != 0);
        eprintln!("{phase}: {exit}, reconciled attempt {attempts} as {expected:?}");
    }
    let mut first = open();
    let mut second = open();
    let replacement = Job::new("original", "other", 0, &123).unwrap();
    assert!(
        !first
            .submit(&replacement, &Policy::new("other", 10, 99).unwrap())
            .unwrap()
    );
    let status = first.status(task.id()).unwrap().unwrap();
    assert_eq!(status.policy, policy(5));
    assert_eq!(status.state, State::Waiting { retry_at_ms: 79 });
    assert!(first.claim(|| 78, 20).unwrap().is_none());
    let start = &Barrier::new(2);
    let claims = thread::scope(|scope| {
        [&mut first, &mut second]
            .map(|db| {
                scope.spawn(move || {
                    start.wait();
                    db.claim(|| 79, 20).unwrap()
                })
            })
            .map(|worker| worker.join().unwrap())
    });
    let mut winners = claims.into_iter().flatten();
    let claim = winners.next().unwrap();
    assert!(winners.next().is_none());
    assert_eq!(claim.job, task);
    assert_eq!(claim.generation, 5);
    assert!(!effect(dir, &claim.job));
    assert!(first.settle(&claim, || 80, Decision::Succeeded).unwrap());
    assert!(!first.submit(&task, &policy(10)).unwrap());
    assert_eq!(
        open().status(task.id()).unwrap().unwrap().state,
        State::Succeeded
    );
    assert!(second.claim(|| 100, 20).unwrap().is_none());
}

#[cfg(feature = "jobs-runner")]
fn typed<S: RetryStore>(
    open: impl Fn(&str) -> S + Sync,
    incompatible: impl Fn() -> Result<S, S::Error> + Sync,
) where
    S::Error: Debug,
{
    use std::sync::mpsc;
    use yetlet::jobs::{
        retry::Handlers,
        runner::{RunError, Runner},
    };

    let failed = Runner::new(1, 60_000, 100)
        .unwrap()
        .run_retry(Handlers::new(), incompatible);
    assert_eq!(failed, Err(RunError::Store));
    let mut db = open("drain");
    let mut handlers = Handlers::new();
    let (send, started) = mpsc::channel();
    let kind = handlers
        .register::<u32, _>(&policy(1), move |id, value| {
            let (release, wait) = mpsc::channel();
            send.send((id.clone(), value, release)).unwrap();
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
            Decision::Retryable
        })
        .unwrap();
    let task = kind.job("first", 0, &42).unwrap();
    // The handler's new limit must not override a saved policy.
    assert!(db.submit(&task, &policy(2)).unwrap());
    let next = kind.job("second", 0, &123).unwrap();
    let runner = Runner::new(1, 60_000, 100).unwrap();
    let stop = runner.stop_handle();
    thread::scope(|scope| {
        let run = scope.spawn(|| runner.run_retry(handlers, || Ok(open("drain"))));
        let result = started.recv_timeout(Duration::from_secs(5));
        stop.stop();
        let (id, value, release) = result.unwrap();
        assert_eq!((&id, value), (task.id(), 42));
        // Another writer can submit while the admitted callback is blocked.
        assert!(db.submit(&next, &policy(1)).unwrap());
        release.send(()).unwrap();
        run.join().unwrap().unwrap();
    });
    assert_eq!(db.status(next.id()).unwrap().unwrap().state, State::Pending);
    assert!(matches!(
        db.status(task.id()).unwrap().unwrap().state,
        State::Waiting { .. }
    ));

    for (name, expected) in [
        ("unknown", RunError::UnknownKind(task.id().clone())),
        ("decode", RunError::InvalidPayload(task.id().clone())),
        ("panicked", RunError::WorkerPanicked),
    ] {
        let mut db = open(name);
        assert!(db.submit(&task, &policy(2)).unwrap());
        let mut handlers = Handlers::new();
        if name == "decode" {
            handlers
                .register::<String, _>(&policy(2), |_, _| panic!("wrong type"))
                .unwrap();
        } else if name == "panicked" {
            handlers
                .register::<u32, _>(&policy(2), |_, _| panic!("interrupted handler"))
                .unwrap();
        }
        let run = Runner::new(1, 60_000, 100).unwrap();
        assert_eq!(run.run_retry(handlers, || Ok(open(name))), Err(expected));
        let status = db.status(task.id()).unwrap().unwrap();
        assert_eq!(status.attempts, 1);
        assert!(matches!(status.state, State::Claimed { .. }));
    }
}

fn legacy<S: JobStore>(open: impl Fn() -> S, reject: impl Fn())
where
    S::Error: Debug,
{
    let task = job("legacy");
    assert!(open().submit(&task).unwrap());
    reject();
    let mut db = open();
    assert_eq!(
        db.status(task.id()).unwrap(),
        Some(Status::Pending {
            available_at_ms: 10
        })
    );
    let old = db.claim(10, 5).unwrap().unwrap();
    let current = db.claim(15, 5).unwrap().unwrap();
    assert_eq!(current.generation, 2);
    assert_eq!(current.job, task);
    assert!(!db.finish(&old, 16, Outcome::Succeeded).unwrap());
    assert!(db.finish(&current, 16, Outcome::Succeeded).unwrap());
    assert_eq!(open().status(task.id()).unwrap(), Some(Status::Succeeded));
}

#[cfg(feature = "jobs-dashboard")]
fn dashboard_rejects_v2(grant: yetlet::jobs::dashboard::Grant) {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let request = Request::get("/api/counts")
            .extension(grant)
            .body(Body::empty())
            .unwrap();
        let response = yetlet::jobs::dashboard::router()
            .oneshot(request)
            .await
            .unwrap();
        assert_eq!(response.status(), 503);
    });
}

fn with_directory(run: impl FnOnce(&Path)) {
    if let Some(dir) = env::var_os("YETLET_RETRY_DIR") {
        run(Path::new(&dir));
    } else {
        let dir = tempfile::tempdir().unwrap();
        run(dir.path());
        dir.close().unwrap();
    }
}

#[cfg(feature = "jobs-sqlite")]
#[test]
fn sqlite_retry() {
    use yetlet::jobs::{retry::SqliteStore, sqlite::SqliteStore as V1};
    with_directory(|dir| {
        let open = |name: &str| SqliteStore::open(dir.join(name)).unwrap();
        restart("sqlite_retry", dir, || open("restart"));
        eprintln!("SQLite {}", rusqlite::version());
        transitions(open);
        invalid(open("invalid"), || {
            rusqlite::Connection::open(dir.join("invalid"))
                .unwrap()
                .execute("UPDATE jobs SET payload=X'FF'", [])
                .unwrap();
        });
        legacy(
            || V1::open(dir.join("legacy")).unwrap(),
            || assert!(SqliteStore::open(dir.join("legacy")).is_err()),
        );
        #[cfg(feature = "jobs-runner")]
        typed(open, || SqliteStore::open(dir.join("legacy")));
        assert!(V1::open(dir.join("restart")).is_err());
        #[cfg(feature = "jobs-dashboard")]
        dashboard_rejects_v2(yetlet::jobs::dashboard::Grant::sqlite(dir.join("restart")));
        let db = rusqlite::Connection::open(dir.join("restart")).unwrap();
        db.execute_batch("ALTER TABLE jobs ADD COLUMN extra TEXT")
            .unwrap();
        assert!(SqliteStore::open(dir.join("restart")).is_err());
    });
}

#[cfg(feature = "jobs-postgres")]
#[test]
#[ignore = "requires a fresh disposable loopback PostgreSQL database named yetlet_jobs_test"]
fn postgres_retry() {
    use postgres::{Client, Config, NoTls, config::Host};
    use secrecy::{ExposeSecret, SecretString};
    use yetlet::jobs::{postgres::PostgresStore as V1, retry::PostgresStore};

    let file = env::var_os("YETLET_TEST_POSTGRES_DSN_FILE").unwrap();
    let secret = SecretString::from(fs::read_to_string(file).unwrap());
    let dsn = secret.expose_secret().trim();
    let config = dsn
        .parse::<Config>()
        .unwrap_or_else(|_| panic!("invalid test connection"));
    assert!(matches!(config.get_hosts(), [Host::Tcp(host)] if host == "127.0.0.1"));
    assert!(config.get_hostaddrs().is_empty());
    assert!(config.get_dbname() == Some("yetlet_jobs_test"));

    let open = |name: &str| PostgresStore::open(dsn, name, NoTls).unwrap();
    let connect =
        || Client::connect(dsn, NoTls).unwrap_or_else(|_| panic!("test connection failed"));
    with_directory(|dir| {
        restart("postgres_retry", dir, || open("restart"));
    });
    transitions(open);
    invalid(open("invalid"), || {
        connect()
            .execute("UPDATE invalid.jobs SET payload=decode('ff','hex')", &[])
            .unwrap();
    });
    legacy(
        || V1::open(dsn, "legacy", NoTls).unwrap(),
        || assert!(PostgresStore::open(dsn, "legacy", NoTls).is_err()),
    );
    #[cfg(feature = "jobs-runner")]
    typed(open, || PostgresStore::open(dsn, "legacy", NoTls));
    assert!(V1::open(dsn, "restart", NoTls).is_err());
    #[cfg(feature = "jobs-dashboard")]
    dashboard_rejects_v2(yetlet::jobs::dashboard::Grant::postgres(
        dsn, "restart", NoTls,
    ));
    connect()
        .batch_execute("ALTER TABLE restart.jobs ADD COLUMN extra text")
        .unwrap();
    assert!(PostgresStore::open(dsn, "restart", NoTls).is_err());
}
