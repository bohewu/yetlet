#![cfg(all(feature = "jobs-schedule", not(target_arch = "wasm32")))]

use yetlet::jobs::{
    Claim, Job, JobId, JobStore, Outcome, Status,
    schedule::{Daily, MAX_DAYS_PER_TICK, Missed, Overlap, TickError},
};

const JAN_1: i64 = 1_767_258_000_000; // 2026-01-01 09:00 UTC
const DAY: i64 = 86_400_000;

fn billing(missed: Missed, overlap: Overlap) -> Daily {
    Daily::new("billing", "Etc/UTC", 9, 0, missed, overlap).unwrap()
}

// No workers run during these policy decisions. Every accepted job stays pending.
#[derive(Default)]
struct Pending {
    jobs: Vec<Job>,
    lose_reply_at: Option<i64>,
}

impl JobStore for Pending {
    type Error = ();
    fn submit(&mut self, job: &Job) -> Result<bool, ()> {
        if self.jobs.iter().any(|j| j.id() == job.id()) {
            return Ok(false);
        }
        self.jobs.push(job.clone());
        if self.lose_reply_at == Some(job.available_at_ms()) {
            return Err(());
        }
        Ok(true)
    }
    fn status(&mut self, id: &JobId) -> Result<Option<Status>, ()> {
        Ok(self
            .jobs
            .iter()
            .find(|job| job.id() == id)
            .map(|job| Status::Pending {
                available_at_ms: job.available_at_ms(),
            }))
    }
    fn claim(&mut self, _: i64, _: i64) -> Result<Option<Claim>, ()> {
        unreachable!()
    }
    fn finish(&mut self, _: &Claim, _: i64, _: Outcome) -> Result<bool, ()> {
        unreachable!()
    }
}

#[test]
fn new_york_skips_the_spring_gap_and_uses_only_the_earlier_fold() {
    let at = |key, hour| {
        Daily::new(
            key,
            "America/New_York",
            hour,
            30,
            Missed::CatchUp,
            Overlap::Allow,
        )
        .unwrap()
    };
    let mut store = Pending::default();
    let spring = at("spring", 2);
    let mut cp = spring.checkpoint("2026-03-08", None).unwrap();
    // March 8 has no 02:30. March 9 at 02:30 EDT is 06:30 UTC.
    let next = 1_773_037_800_000;
    let tick = spring
        .tick(&mut store, &mut cp, next, "report", &1)
        .unwrap();
    assert_eq!((tick.advanced, tick.skipped, tick.submitted), (2, 1, 1));
    assert_eq!(store.jobs.len(), 1);
    assert_eq!(store.jobs[0].available_at_ms(), next);

    let fall = at("fall", 1);
    let mut cp = fall.checkpoint("2026-11-01", None).unwrap();
    let first = 1_793_511_000_000; // 05:30 UTC, followed by 06:30 UTC at the same wall time
    for (now, count) in [(first - 1, 0), (first, 1), (first + 3_600_000, 0)] {
        let tick = fall.tick(&mut store, &mut cp, now, "report", &2).unwrap();
        assert_eq!(tick.submitted, count);
    }
    assert_eq!(store.jobs.len(), 2);
    assert_eq!(store.jobs[1].id().as_str(), "fall.1793511000000");
    assert_eq!(store.jobs[1].available_at_ms(), first);
    assert_eq!(cp.next_date(), "2026-11-02");
}

#[test]
fn midnight_fold_is_due_even_while_the_local_date_has_rolled_back() {
    let daily = Daily::new(
        "midnight",
        "America/Goose_Bay",
        0,
        0,
        Missed::Skip {
            grace_ms: 1_200_000,
        },
        Overlap::Allow,
    )
    .unwrap();
    let mut store = Pending::default();
    let mut cp = daily.checkpoint("2009-11-01", None).unwrap();
    // At 03:10 UTC it is October 31 again, ten minutes after the first midnight.
    let first = 1_257_044_400_000;
    let tick = daily
        .tick(&mut store, &mut cp, first + 600_000, "report", &1)
        .unwrap();
    assert_eq!(tick.submitted, 1);
    assert_eq!(store.jobs[0].available_at_ms(), first);
    let second = daily
        .tick(&mut store, &mut cp, first + 3_600_000, "report", &1)
        .unwrap();
    assert_eq!(second.submitted, 0);
    assert_eq!(store.jobs.len(), 1);
    assert_eq!(cp.next_date(), "2009-11-02");
}

#[test]
fn catch_up_is_bounded_and_allow_keeps_pending_slots_in_order() {
    let daily = billing(Missed::CatchUp, Overlap::Allow);
    let mut store = Pending::default();
    let mut cp = daily.checkpoint("2026-01-01", None).unwrap();
    assert_eq!(MAX_DAYS_PER_TICK, 32);
    let now = JAN_1 + 32 * DAY;
    for expected in [32, 1, 0] {
        let tick = daily
            .tick(&mut store, &mut cp, now, "invoice", &42)
            .unwrap();
        assert_eq!((tick.advanced, tick.submitted), (expected, expected));
    }
    assert_eq!(store.jobs.len(), 33);
    for (i, job) in store.jobs.iter().enumerate() {
        let due = JAN_1 + i as i64 * DAY;
        assert_eq!(job.available_at_ms(), due);
        assert_eq!(job.id().as_str(), format!("billing.{due}"));
    }
}

#[test]
fn grace_includes_its_boundary_and_pending_or_missing_prior_work_blocks_overlap() {
    let daily = billing(Missed::Skip { grace_ms: 500 }, Overlap::SkipWhileActive);
    let mut store = Pending::default();
    let mut cp = daily.checkpoint("2026-01-01", None).unwrap();
    let first = daily
        .tick(&mut store, &mut cp, JAN_1 + 501, "invoice", &1)
        .unwrap();
    assert_eq!((first.submitted, first.skipped), (0, 1));
    let second = daily
        .tick(&mut store, &mut cp, JAN_1 + DAY + 500, "invoice", &2)
        .unwrap();
    assert_eq!(second.submitted, 1);
    let third = daily
        .tick(&mut store, &mut cp, JAN_1 + 2 * DAY, "invoice", &3)
        .unwrap();
    assert_eq!((third.submitted, third.skipped), (0, 1));
    assert_eq!(store.jobs.len(), 1);
    let saved = cp.next_date();
    let mut restored = daily
        .checkpoint(&saved, cp.last_id().map(JobId::as_str))
        .unwrap();
    let result = daily.tick(
        &mut Pending::default(),
        &mut restored,
        JAN_1 + 3 * DAY,
        "invoice",
        &4,
    );
    assert!(matches!(result, Err(TickError::MissingPrevious)));
    assert_eq!(restored.next_date(), saved);
    assert_eq!(restored.last_id(), Some(store.jobs[0].id()));
}

#[test]
fn unacknowledged_submission_leaves_failed_day_next_and_preserves_payload_on_retry() {
    let daily = billing(Missed::CatchUp, Overlap::Allow);
    let now = JAN_1 + DAY;
    let mut store = Pending {
        lose_reply_at: Some(now),
        ..Pending::default()
    };
    let mut cp = daily.checkpoint("2026-01-01", None).unwrap();
    assert!(matches!(
        daily.tick(&mut store, &mut cp, now, "invoice", &42),
        Err(TickError::Store(()))
    ));
    assert_eq!(cp.next_date(), "2026-01-02");
    assert_eq!(cp.last_id(), Some(store.jobs[0].id()));
    let retry = daily
        .tick(&mut store, &mut cp, now, "invoice", &99)
        .unwrap();
    assert_eq!((retry.existing, retry.submitted), (1, 0));
    assert_eq!(store.jobs.len(), 2);
    assert_eq!(store.jobs[1].decode::<u32>().unwrap(), 42);
    assert_eq!(cp.last_id(), Some(store.jobs[1].id()));
    assert_eq!(cp.next_date(), "2026-01-03");
}

#[cfg(feature = "jobs-sqlite")]
#[test]
fn sqlite_restart_replays_late_occurrence_before_checking_overlap() {
    use std::{env, fs, path::PathBuf, process::Command};
    use yetlet::jobs::sqlite::SqliteStore;

    const CHILD: &str = "YETLET_TEST_SCHEDULE_FIRST_TICK";
    let daily = billing(Missed::Skip { grace_ms: 0 }, Overlap::SkipWhileActive);
    let original = JobId::new("billing.1767258000000").unwrap();
    if let Some(root) = env::var_os(CHILD) {
        let dir = PathBuf::from(root);
        let mut store = SqliteStore::open(dir.join("jobs.db")).unwrap();
        let mut cp = daily.checkpoint("2026-01-01", None).unwrap();
        // Persist progress before submission. Stop without saving the new checkpoint.
        let saved = (cp.next_date(), cp.last_id().map(JobId::as_str));
        fs::write(
            dir.join("checkpoint.json"),
            serde_json::to_vec(&saved).unwrap(),
        )
        .unwrap();
        let tick = daily
            .tick(&mut store, &mut cp, JAN_1, "invoice", &42)
            .unwrap();
        assert_eq!(tick.submitted, 1);
        assert_eq!(cp.last_id(), Some(&original));
        let claim = store.claim(JAN_1, 1000).unwrap().unwrap();
        assert_eq!(claim.job.id(), &original);
        assert_eq!(claim.generation, 1);
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "sqlite_restart_replays_late_occurrence_before_checking_overlap",
        ])
        .env(CHILD, dir.path())
        .spawn()
        .unwrap();
    let exit = child.wait().unwrap();
    assert!(exit.success());
    eprintln!(
        "First scheduler PID {} exited after generation 1. Reopening in PID {}",
        child.id(),
        std::process::id()
    );
    let path = dir.path().join("jobs.db");
    let mut store = SqliteStore::open(&path).unwrap();
    let active = Some(Status::Claimed {
        generation: 1,
        expires_at_ms: JAN_1 + 1000,
    });
    assert_eq!(store.status(&original).unwrap(), active);
    let (date, last): (String, Option<String>) =
        serde_json::from_slice(&fs::read(dir.path().join("checkpoint.json")).unwrap()).unwrap();
    let mut cp = daily.checkpoint(&date, last.as_deref()).unwrap();

    // January 1 is late but already admitted. Its expired claim still blocks January 2.
    let replay = daily
        .tick(&mut store, &mut cp, JAN_1 + DAY, "invoice", &99)
        .unwrap();
    assert_eq!(
        (replay.existing, replay.skipped, replay.submitted),
        (1, 1, 0)
    );
    assert_eq!(cp.last_id(), Some(&original));
    assert_eq!(cp.next_date(), "2026-01-03");
    assert_eq!(store.status(&original).unwrap(), active);
    let retry = store.claim(JAN_1 + DAY, 1000).unwrap().unwrap();
    assert_eq!(retry.job.id(), &original);
    assert_eq!(retry.job.decode::<u32>().unwrap(), 42);
    assert_eq!(retry.generation, 2);
    assert!(
        store
            .finish(&retry, JAN_1 + DAY + 1, Outcome::Succeeded)
            .unwrap()
    );
    assert!(store.claim(JAN_1 + DAY + 2, 1000).unwrap().is_none());

    let later = daily
        .tick(&mut store, &mut cp, JAN_1 + 2 * DAY, "invoice", &43)
        .unwrap();
    assert_eq!(later.submitted, 1);
    let next = JobId::new("billing.1767430800000").unwrap();
    assert_eq!(cp.last_id(), Some(&next));
    assert_eq!(
        store.status(&next).unwrap(),
        Some(Status::Pending {
            available_at_ms: JAN_1 + 2 * DAY
        })
    );
    assert_eq!(store.status(&original).unwrap(), Some(Status::Succeeded));
    drop(store);
    dir.close().unwrap();
    assert!(!path.exists());
}

#[cfg(feature = "jobs-sqlite")]
#[test]
fn replay_does_not_backfill_a_skipped_day_before_a_later_active_job() {
    use yetlet::jobs::sqlite::SqliteStore;

    let dir = tempfile::tempdir().unwrap();
    let mut store = SqliteStore::open(dir.path().join("jobs.db")).unwrap();
    let daily = billing(Missed::CatchUp, Overlap::SkipWhileActive);
    let mut cp = daily.checkpoint("2026-01-01", None).unwrap();
    daily
        .tick(&mut store, &mut cp, JAN_1, "invoice", &1)
        .unwrap();
    let first = cp.last_id().unwrap().clone();
    let saved = cp.next_date();
    // Day 2 was skipped. Day 1 finished before day 3 was admitted in the same tick.
    // The application stopped before saving that tick's progress.
    let claim = store.claim(JAN_1 + 2 * DAY, 1000).unwrap().unwrap();
    assert!(
        store
            .finish(&claim, JAN_1 + 2 * DAY + 1, Outcome::Succeeded)
            .unwrap()
    );
    let third = Job::new("billing.1767430800000", "invoice", JAN_1 + 2 * DAY, &3).unwrap();
    assert!(store.submit(&third).unwrap());

    let mut restored = daily.checkpoint(&saved, Some(first.as_str())).unwrap();
    let replay = daily
        .tick(
            &mut store,
            &mut restored,
            JAN_1 + 2 * DAY + 2,
            "invoice",
            &2,
        )
        .unwrap();
    assert_eq!(replay.submitted, 0);
    assert_eq!((replay.existing, replay.skipped), (1, 1));
    assert_eq!(restored.next_date(), "2026-01-04");
    assert_eq!(restored.last_id(), Some(third.id()));
    assert_eq!(store.status(&first).unwrap(), Some(Status::Succeeded));
    assert_eq!(
        store
            .status(&JobId::new("billing.1767344400000").unwrap())
            .unwrap(),
        None
    );
    assert_eq!(
        store.status(third.id()).unwrap(),
        Some(Status::Pending {
            available_at_ms: JAN_1 + 2 * DAY
        })
    );
}
