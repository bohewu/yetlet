#![cfg(all(
    feature = "health",
    feature = "management",
    not(target_arch = "wasm32")
))]

// Application fixture with a controlled pair of monotonic and UTC clocks.
// All readings fall in the first minute of this run's UTC epoch.
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::sync::Semaphore;
use yetlet::health::{
    Admission, DependencySpec, Freshness, HealthError, HealthRun, Outcome, Readiness, Sample,
    Unavailable, Unsupported, Verdict,
};
use yetlet::management::v1::{
    Collection, Coverage, Health, Identity, Item, Observation, Scope, UnavailableReason,
    UnsupportedReason,
};

const SERVED_MS: u64 = 1100;
const ENCODE_US: u64 = 500;

fn utc(ms: u64) -> String {
    format!("2030-01-01T00:00:{:02}.{:03}Z", ms / 1000, ms % 1000)
}

fn queue_item(outcome: Outcome, sampled_at: Option<&str>, ttl_ms: u64) -> Item {
    let unavailable = |reason| {
        Item::health(
            "queue",
            Observation::unavailable("worker", reason).unwrap(),
            None,
        )
        .unwrap()
    };
    match outcome {
        Outcome::Observed {
            verdict,
            freshness: Freshness::Fresh { age_ms } | Freshness::Stale { age_ms },
        } => {
            let observation = age_ms
                .checked_add(ENCODE_US.div_ceil(1000))
                .and_then(|age| Observation::observed("worker", sampled_at?, age, ttl_ms).ok());
            let Some(observation) = observation else {
                return unavailable(UnavailableReason::ClockUnknown);
            };
            let health = match verdict {
                Verdict::Healthy => Health::Healthy,
                Verdict::Degraded => Health::Degraded,
                Verdict::Unhealthy => Health::Unhealthy,
                Verdict::Unknown => Health::Unknown,
            };
            Item::health("queue", observation, Some(health)).unwrap()
        }
        Outcome::Missing => unavailable(UnavailableReason::SampleMissing),
        Outcome::Observed {
            freshness: Freshness::Unknown,
            ..
        }
        | Outcome::Unavailable(Unavailable::ClockUnknown) => {
            unavailable(UnavailableReason::ClockUnknown)
        }
        Outcome::Unavailable(
            Unavailable::Timeout | Unavailable::Capacity | Unavailable::SourceUnavailable,
        ) => unavailable(UnavailableReason::SourceUnavailable),
        Outcome::Unsupported(reason) => {
            let reason = match reason {
                Unsupported::NotApplicable => UnsupportedReason::NotApplicable,
                Unsupported::NotInstrumented => UnsupportedReason::NotInstrumented,
            };
            Item::health(
                "queue",
                Observation::unsupported("worker", reason).unwrap(),
                None,
            )
            .unwrap()
        }
    }
}

enum Inventory {
    Complete,
    QueueOnly,
    Unavailable,
}

struct App {
    identity: Identity,
    run: HealthRun,
    epoch: Instant,
    sample: Option<Sample>,
    sampled_at: Option<String>,
    admission: Option<(Admission, u64)>,
    inventory: Inventory,
}

impl App {
    fn new(id: &str) -> Self {
        Self {
            identity: Identity::new("app", "group", "node", id).unwrap(),
            run: HealthRun::new(&[DependencySpec::required("queue", 100)]).unwrap(),
            epoch: Instant::now(),
            sample: None,
            sampled_at: None,
            admission: None,
            inventory: Inventory::Complete,
        }
    }

    // An application check of available worker slots. Only the classification
    // can leave the app. Unknown means the reading was inconclusive.
    fn observe(&mut self, ms: u64, slots: Option<usize>) {
        let verdict = match slots {
            Some(0) => Verdict::Unhealthy,
            Some(1) => Verdict::Degraded,
            Some(_) => Verdict::Healthy,
            None => Verdict::Unknown,
        };
        self.sample = Some(
            self.run
                .observed("queue", verdict, self.epoch + Duration::from_millis(ms))
                .unwrap(),
        );
        self.sampled_at = Some(utc(ms));
    }

    fn observe_gate(&mut self, ms: u64, gate: &Semaphore) {
        let admission = if gate.is_closed() {
            Admission::Closed
        } else {
            Admission::Open
        };
        self.admission = Some((admission, ms));
    }

    // Project only previously recorded samples. The caller supplies the grant.
    fn read(&self, scope: Scope, limit: usize, encoding_us: u64) -> Option<Value> {
        let age = |at| SERVED_MS - at + ENCODE_US.div_ceil(1000);
        let absent =
            || Observation::unavailable("roster", UnavailableReason::SourceUnavailable).unwrap();
        // The app's independent inventory at 1070 ms contains queue and self.
        // A partial scan established only queue. A failed scan established neither.
        let (coverage, membership) = match self.inventory {
            Inventory::Complete => (
                Coverage::Complete,
                Observation::observed("roster", utc(1070), age(1070), 500).unwrap(),
            ),
            Inventory::QueueOnly => (Coverage::SourcePartial, absent()),
            Inventory::Unavailable => (Coverage::Unavailable, absent()),
        };
        let mut items = vec![];
        if scope.allows("queue") && !matches!(self.inventory, Inventory::Unavailable) {
            let now = self.epoch + Duration::from_millis(SERVED_MS);
            let report = match self
                .run
                .evaluate(Admission::Unknown, self.sample.as_slice(), now)
            {
                Err(HealthError::ForeignRun) => {
                    self.run.evaluate(Admission::Unknown, &[], now).unwrap()
                }
                result => result.unwrap(),
            };
            let dependency = &report.dependencies[0];
            items.push(queue_item(
                dependency.outcome,
                self.sampled_at.as_deref(),
                dependency.ttl_ms,
            ));
        }
        if scope.allows("self") && matches!(self.inventory, Inventory::Complete) {
            // The application rates its gate independently of queue health.
            let (gate, health) = match self.admission {
                Some((admission, at)) if at <= SERVED_MS => {
                    let health = match admission {
                        Admission::Open => Health::Healthy,
                        Admission::Closed => Health::Degraded,
                        Admission::Unknown => Health::Unknown,
                    };
                    (
                        Observation::observed("admission", utc(at), age(at), 80).unwrap(),
                        Some(health),
                    )
                }
                other => {
                    let reason = if other.is_none() {
                        UnavailableReason::SampleMissing
                    } else {
                        UnavailableReason::ClockUnknown
                    };
                    (Observation::unavailable("admission", reason).unwrap(), None)
                }
            };
            items.push(Item::health("self", gate, health).unwrap());
        }
        let reply = Collection::new(
            self.identity.clone(),
            utc(SERVED_MS),
            scope,
            coverage,
            membership,
            items,
        )
        .unwrap()
        .with_limit(limit);
        let bytes = serde_json::to_vec(&reply).unwrap();
        // The fixture clock advances by encoding_us during serialization.
        if encoding_us > ENCODE_US || bytes.len() > 262_144 {
            return None;
        }
        Some(serde_json::from_slice(&bytes).unwrap())
    }
}

#[test]
fn sampled_dependency_and_gate_keep_independent_timing_and_verdicts() {
    let mut app = App::new("run-1");
    let queue = Scope::assigned(["queue"]).unwrap();
    for (slots, name) in [
        (Some(29), "healthy"),
        (Some(1), "degraded"),
        (Some(0), "unhealthy"),
        (None, "unknown"),
    ] {
        app.observe(1010, slots);
        let reply = app.read(queue.clone(), 2, 500).unwrap();
        assert_eq!(
            reply["items"],
            json!([{"resource_id":"queue","health":name,
            "observation":{"source":"worker","status":"observed","sampled_at":utc(1010),"age_ms":91,"ttl_ms":100}}])
        );
    }

    app.observe(1000, Some(29));
    let report = app
        .run
        .evaluate(
            Admission::Open,
            app.sample.as_slice(),
            app.epoch + Duration::from_millis(SERVED_MS),
        )
        .unwrap();
    assert_eq!(report.readiness, Readiness::NotReady);
    let gate = Semaphore::new(1);
    gate.close();
    app.observe_gate(1050, &gate);
    let grant = Scope::assigned(["queue", "self"]).unwrap();
    let reply = app.read(grant.clone(), 2, 500).unwrap();
    assert_eq!(
        reply,
        json!({
            "version":1,
            "identity":{"application_id":"app","group_id":"group","instance_id":"node","run_id":"run-1"},
            "served_at":utc(1100),
            "scope":{"mode":"assigned","resource_ids":["queue","self"]},
            "coverage":"complete",
            "observation":{"source":"roster","status":"observed","sampled_at":utc(1070),"age_ms":31,"ttl_ms":500},
            "items":[
                {"resource_id":"queue","health":"healthy","observation":{"source":"worker","status":"observed","sampled_at":utc(1000),"age_ms":101,"ttl_ms":100}},
                {"resource_id":"self","health":"degraded","observation":{"source":"admission","status":"observed","sampled_at":utc(1050),"age_ms":51,"ttl_ms":80}}
            ]
        })
    );
    assert!(app.read(grant, 2, 501).is_none());
}

#[test]
fn unavailable_unsupported_and_discarded_samples_have_no_value() {
    let mut app = App::new("run-2");
    let assert_reason = |app: &App, status, reason| {
        let reply = app
            .read(Scope::assigned(["queue"]).unwrap(), 1, 500)
            .unwrap();
        assert_eq!(reply["coverage"], "complete");
        assert_eq!(reply["identity"]["run_id"], "run-2");
        assert_eq!(
            reply["items"],
            json!([{"resource_id":"queue","observation":{"source":"worker","status":status,"reason":reason}}])
        );
    };
    assert_reason(&app, "unavailable", "sample_missing");
    let mut old = App::new("run-1");
    old.observe(1090, Some(4));
    app.sample = old.sample;
    app.sampled_at = old.sampled_at;
    assert_reason(&app, "unavailable", "sample_missing");
    app.observe(1101, Some(4));
    assert_reason(&app, "unavailable", "clock_unknown");
    app.observe(1090, Some(4));
    app.sampled_at = None;
    assert_reason(&app, "unavailable", "clock_unknown");
    for (cause, reason) in [
        (Unavailable::Timeout, "source_unavailable"),
        (Unavailable::Capacity, "source_unavailable"),
        (Unavailable::SourceUnavailable, "source_unavailable"),
        (Unavailable::ClockUnknown, "clock_unknown"),
    ] {
        app.sample = Some(app.run.unavailable("queue", cause).unwrap());
        assert_reason(&app, "unavailable", reason);
    }
    for (cause, reason) in [
        (Unsupported::NotApplicable, "not_applicable"),
        (Unsupported::NotInstrumented, "not_instrumented"),
    ] {
        app.sample = Some(app.run.unsupported("queue", cause).unwrap());
        assert_reason(&app, "unsupported", reason);
    }
    for age_ms in [(1_u64 << 53) - 1, u64::MAX] {
        let outcome = Outcome::Observed {
            verdict: Verdict::Healthy,
            freshness: Freshness::Stale { age_ms },
        };
        let item = serde_json::to_value(queue_item(outcome, Some(&utc(1000)), 100)).unwrap();
        assert_eq!(item["observation"]["reason"], "clock_unknown");
        assert!(item.get("health").is_none());
    }
}

#[test]
fn authorization_and_inventory_precede_counting_and_truncation() {
    let mut app = App::new("run-3");
    app.observe(1050, Some(4));
    app.observe_gate(1060, &Semaphore::new(1));
    let gate_only = app
        .read(Scope::assigned(["self"]).unwrap(), 1, 500)
        .unwrap();
    assert_eq!(gate_only["coverage"], "complete");
    assert_eq!(gate_only["items"][0]["resource_id"], "self");
    assert_eq!(gate_only["items"][0]["health"], "healthy");
    let both = Scope::assigned(["self", "queue"]).unwrap();
    let limited = app.read(both.clone(), 1, 500).unwrap();
    assert_eq!(limited["coverage"], "partial");
    assert_eq!(limited["reason"], "limit_reached");
    assert_eq!(limited["items"][0]["resource_id"], "queue");
    app.inventory = Inventory::QueueOnly;
    let partial = app.read(both.clone(), 2, 500).unwrap();
    assert_eq!(partial["coverage"], "partial");
    assert_eq!(partial["reason"], "source_partial");
    assert_eq!(partial["items"], limited["items"]);
    app.inventory = Inventory::Unavailable;
    let absent = app.read(both, 2, 500).unwrap();
    assert_eq!(absent["coverage"], "unavailable");
    assert_eq!(absent["reason"], "source_unavailable");
    assert_eq!(absent["items"], json!([]));
}
