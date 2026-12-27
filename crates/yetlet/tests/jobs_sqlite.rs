#![cfg(all(feature = "jobs-sqlite", not(target_arch = "wasm32")))]

use rusqlite::Connection;
use std::{
    env, fs,
    path::Path,
    process::{Child, Command},
    sync::Barrier,
    thread,
    time::{Duration, Instant},
};
use yetlet::jobs::{
    Claim, Job, JobStore, Outcome, Status,
    sqlite::{Error, SqliteStore},
};

fn job(id: &str, due: i64) -> Job {
    Job::new(id, "invoice", due, &42_u64).unwrap()
}

#[test]
fn one_claim_wins_and_settlement_is_fenced() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("jobs.db");
    let mut first = SqliteStore::open(&path).unwrap();
    let mut second = SqliteStore::open(&path).unwrap();
    let original = job("once", 0);
    assert_eq!(first.status(original.id()).unwrap(), None);
    assert!(first.submit(&original).unwrap());
    let duplicate = Job::new("once", "other", 99, &false).unwrap();
    assert!(!second.submit(&duplicate).unwrap());
    assert!(first.claim(i64::MAX, 1).is_err());
    assert!(second.claim(0, 0).is_err());
    let start = &Barrier::new(2);
    let [a, b] = thread::scope(|s| {
        let workers = [&mut first, &mut second].map(|store| {
            s.spawn(move || {
                start.wait();
                store.claim(0, 10).unwrap()
            })
        });
        workers.map(|w| w.join().unwrap())
    });
    assert_ne!(a.is_some(), b.is_some());
    let claim = a.or(b).unwrap();
    assert_eq!(claim.job, original);
    let mut wrong = claim.clone();
    wrong.generation += 1;
    assert!(!second.finish(&wrong, 1, Outcome::Failed).unwrap());
    wrong = claim.clone();
    wrong.expires_at_ms += 1;
    assert!(!second.finish(&wrong, 1, Outcome::Failed).unwrap());
    assert!(!second.finish(&claim, 10, Outcome::Succeeded).unwrap());
    let retry = first.claim(10, 10).unwrap().unwrap();
    assert_eq!(retry.generation, 2);
    assert!(!second.finish(&claim, 11, Outcome::Succeeded).unwrap());
    assert!(second.finish(&retry, 19, Outcome::Failed).unwrap());
    assert!(!first.finish(&retry, 19, Outcome::Succeeded).unwrap());
    assert!(!first.submit(&duplicate).unwrap());
    assert_eq!(first.status(original.id()).unwrap(), Some(Status::Failed));
    assert!(first.claim(20, 1).unwrap().is_none());
}

#[test]
fn unrelated_or_unknown_files_are_not_repurposed() {
    let dir = tempfile::tempdir().unwrap();
    for (name, sql) in [
        ("other", "CREATE TABLE items(id INTEGER PRIMARY KEY)"),
        ("version", "PRAGMA user_version=2"),
        ("identity", "PRAGMA application_id=7"),
        ("changed", "DROP INDEX jobs_ready"),
    ] {
        let path = dir.path().join(name);
        if matches!(name, "version" | "changed") {
            drop(SqliteStore::open(&path).unwrap());
        }
        Connection::open(&path).unwrap().execute_batch(sql).unwrap();
        let before = fs::read(&path).unwrap();
        assert!(matches!(
            SqliteStore::open(&path),
            Err(Error::IncompatibleDatabase)
        ));
        assert_eq!(fs::read(path).unwrap(), before);
    }
    assert!(SqliteStore::open(":memory:").is_err());
    assert!(SqliteStore::open("file::memory:?cache=shared").is_err());
    assert!(SqliteStore::open("").is_err());
}

#[test]
fn invalid_records_and_overflow_cannot_be_claimed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("jobs.db");
    let mut store = SqliteStore::open(&path).unwrap();
    let original = job("item", 0);
    store.submit(&original).unwrap();
    let db = Connection::open(path).unwrap();
    db.execute("UPDATE jobs SET payload=zeroblob(65537)", [])
        .unwrap();
    assert!(store.status(original.id()).is_err());
    assert!(store.claim(1, 5).is_err());
    db.execute("UPDATE jobs SET payload=?1", [original.payload()])
        .unwrap();
    assert_eq!(
        store.status(original.id()).unwrap(),
        Some(Status::Pending { available_at_ms: 0 })
    );
    let claim = store.claim(1, 5).unwrap().unwrap();
    db.execute("UPDATE jobs SET payload=zeroblob(65537)", [])
        .unwrap();
    let result = store.finish(&claim, 2, Outcome::Succeeded);
    assert!(matches!(result, Err(Error::InvalidRecord)), "{result:?}");
    assert!(matches!(
        store.status(original.id()),
        Err(Error::InvalidRecord)
    ));
    db.execute("UPDATE jobs SET payload=?1", [original.payload()])
        .unwrap();
    assert_eq!(
        store.status(original.id()).unwrap(),
        Some(Status::Claimed {
            generation: 1,
            expires_at_ms: 6
        })
    );
    db.execute("UPDATE jobs SET generation=?1", [i64::MAX])
        .unwrap();
    assert!(store.claim(6, 5).is_err());
    assert_eq!(
        store.status(original.id()).unwrap(),
        Some(Status::Claimed {
            generation: i64::MAX,
            expires_at_ms: 6
        })
    );
}
struct Worker(Child);

impl Worker {
    fn start(dir: &Path, role: &str) -> Self {
        let child = Command::new(env::current_exe().unwrap())
            .args(["--exact", "worker_restart", "--nocapture"])
            .current_dir(dir)
            .env("YETLET_SQLITE_TEST_WORKER", role)
            .spawn()
            .unwrap();
        eprintln!("Started {role} process {}", child.id());
        Self(child)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn worker_restart() {
    // Deterministic application clock. Only the watchdogs use real elapsed time.
    let interrupted = job("interrupted", 0);
    let delayed = job("delayed", 40);
    let old = Claim {
        job: interrupted.clone(),
        generation: 1,
        expires_at_ms: 30,
    };
    let active = Some(Status::Claimed {
        generation: 1,
        expires_at_ms: 30,
    });
    let pending = Some(Status::Pending {
        available_at_ms: 40,
    });
    if let Ok(role) = env::var("YETLET_SQLITE_TEST_WORKER") {
        let mut db = SqliteStore::open("jobs.db").unwrap();
        if role == "first" {
            assert_eq!(db.claim(10, 20).unwrap(), Some(old));
            // The committed lease signals the parent. Never settle this delivery.
            thread::sleep(Duration::from_secs(20));
            panic!("worker was not stopped");
        }
        assert_eq!(role, "replacement");
        assert_eq!(db.status(interrupted.id()).unwrap(), active);
        assert_eq!(db.status(delayed.id()).unwrap(), pending);
        assert!(db.claim(29, 20).unwrap().is_none());
        let next = db.claim(30, 20).unwrap().unwrap();
        assert_eq!(next.job, interrupted);
        assert_eq!(next.job.decode::<u64>().unwrap(), 42);
        assert_eq!(next.generation, 2);
        assert!(!db.finish(&old, 31, Outcome::Failed).unwrap());
        assert!(db.finish(&next, 31, Outcome::Succeeded).unwrap());
        assert!(db.claim(39, 20).unwrap().is_none());
        let due = db.claim(40, 20).unwrap().unwrap();
        assert_eq!(due.job, delayed);
        assert!(db.finish(&due, 41, Outcome::Succeeded).unwrap());
        eprintln!(
            "Reclaimed interrupted at 30 generation 2, refused old claim, delivered delayed at 40"
        );
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("jobs.db");
    let mut db = SqliteStore::open(&path).unwrap();
    assert!(db.submit(&delayed).unwrap());
    assert!(db.submit(&interrupted).unwrap());
    let mut first = Worker::start(dir.path(), "first");
    let start = Instant::now();
    while db.status(interrupted.id()).unwrap() != active {
        assert!(first.0.try_wait().unwrap().is_none());
        assert!(start.elapsed() < Duration::from_secs(10), "claim timeout");
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(db.status(delayed.id()).unwrap(), pending);
    // A concurrent writer can proceed while the application holds a claim.
    assert!(!db.submit(&interrupted).unwrap());
    first.0.kill().unwrap();
    let stopped = first.0.wait().unwrap();
    assert!(!stopped.success());
    eprintln!("Stopped first worker after generation 1: {stopped}");
    drop(db);
    let mut replacement = Worker::start(dir.path(), "replacement");
    let start = Instant::now();
    loop {
        if let Some(exit) = replacement.0.try_wait().unwrap() {
            assert!(exit.success());
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "recovery timeout"
        );
        thread::sleep(Duration::from_millis(10));
    }
    let mut reopened = SqliteStore::open(&path).unwrap();
    for id in [interrupted.id(), delayed.id()] {
        assert_eq!(reopened.status(id).unwrap(), Some(Status::Succeeded));
    }
    assert!(reopened.claim(60, 10).unwrap().is_none());
    drop(reopened);
    dir.close().unwrap();
    assert!(!path.exists());
    eprintln!(
        "Original IDs succeeded after reopen, both workers reaped and temporary database removed"
    );
}
