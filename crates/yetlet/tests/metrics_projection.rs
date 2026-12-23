#![cfg(all(
    feature = "metrics",
    feature = "management",
    not(target_arch = "wasm32")
))]

// A single-threaded provider with a controlled monotonic clock and CPU meter.
// All times fall within the first minute of the fixture's UTC epoch.
use serde_json::{Value, json, to_value};
use yetlet::management::v1::{
    Collection, Coverage, Health, Identity, Item, Metric, Observation, Scope, UnavailableReason,
    UnsupportedReason,
};
use yetlet::metrics::{MetricFamily, MetricKind, MetricsLimits, MetricsRegistry};

fn utc(ms: u64) -> String {
    format!("2030-01-01T00:00:{:02}.{:03}Z", ms / 1000, ms % 1000)
}

struct Reading {
    ms: u64,
    cpu_us: u64,
}

struct Sample {
    run: String,
    at_ms: u64,
    window_ms: u64,
    millicores: u64,
}

struct Provider {
    identity: Identity,
    metrics: MetricsRegistry,
    last: Option<Sample>,
}

impl Provider {
    fn new(run: &str) -> Self {
        let metrics = MetricsRegistry::new(
            MetricsLimits::default(),
            vec![
                MetricFamily {
                    name: "attempts_total".into(),
                    help: "Resource sampling attempts".into(),
                    unit: "count".into(),
                    kind: MetricKind::Counter,
                    labels: vec![],
                },
                MetricFamily {
                    name: "buffer_bytes".into(),
                    help: "Bytes held in worker buffers".into(),
                    unit: "bytes".into(),
                    kind: MetricKind::Gauge,
                    labels: vec![],
                },
            ],
        )
        .unwrap();
        Self {
            identity: Identity::new("app", "group", "node", run).unwrap(),
            metrics,
            last: None,
        }
    }

    // Account for non-overlapping worker buffers, excluding allocator overhead.
    fn sample(&mut self, start: Reading, end: Reading, buffers: &[&[u8]]) -> Option<()> {
        self.metrics
            .counter("attempts_total")
            .unwrap()
            .inc(&[])
            .unwrap();
        let window_ms = end.ms.checked_sub(start.ms)?;
        let millicores = end
            .cpu_us
            .checked_sub(start.cpu_us)?
            .checked_div(window_ms)?;
        let bytes = buffers.iter().map(|b| b.len()).sum::<usize>();
        self.metrics
            .gauge("buffer_bytes")
            .unwrap()
            .set(&[], bytes.try_into().ok()?)
            .ok()?;
        self.last = Some(Sample {
            run: self.identity.run_id().into(),
            at_ms: end.ms,
            window_ms,
            millicores,
        });
        Some(())
    }

    fn read(&self, scope: Scope, served_ms: u64, clock_known: bool) -> Value {
        // The controlled clock advances 500 us while serializing. Bound age
        // through the end of encoding, rounding any fractional ms up.
        let age = |ms: u64| ((served_ms - ms) * 1000 + 500_u64).div_ceil(1000);
        let membership = Observation::observed("roster", utc(1050), age(1050), 500).unwrap();
        let mut items = Vec::new();
        // The instance-wide aggregate requires a separate, explicit grant.
        if scope.allows("self") {
            let (obs, cpu, window, memory) = match self
                .last
                .as_ref()
                .filter(|s| s.run == self.identity.run_id())
            {
                None => (
                    Observation::unavailable("worker", UnavailableReason::SampleMissing).unwrap(),
                    None,
                    None,
                    None,
                ),
                Some(_) if !clock_known => (
                    Observation::unavailable("worker", UnavailableReason::ClockUnknown).unwrap(),
                    None,
                    None,
                    None,
                ),
                Some(s) => {
                    let bytes = self
                        .metrics
                        .gauge("buffer_bytes")
                        .unwrap()
                        .get(&[])
                        .unwrap()
                        .unwrap();
                    (
                        Observation::observed("worker", utc(s.at_ms), age(s.at_ms), 100).unwrap(),
                        Some(s.millicores),
                        Some(s.window_ms),
                        Some(u64::try_from(bytes).unwrap()),
                    )
                }
            };
            let unsupported =
                Observation::unsupported("worker", UnsupportedReason::NotInstrumented).unwrap();
            let missing =
                Observation::unavailable("worker", UnavailableReason::SourceUnavailable).unwrap();
            items.push(
                Item::resource("self", Metric::CpuLimitMillicores, unsupported, None, None)
                    .unwrap(),
            );
            items.push(
                Item::resource("self", Metric::CpuUsageMillicores, obs.clone(), cpu, window)
                    .unwrap(),
            );
            items.push(
                Item::resource("self", Metric::MemoryLimitBytes, missing, None, None).unwrap(),
            );
            items.push(Item::resource("self", Metric::MemoryUsedBytes, obs, memory, None).unwrap());
        }
        let reply = Collection::new(
            self.identity.clone(),
            utc(served_ms),
            scope,
            Coverage::Complete,
            membership,
            items,
        )
        .unwrap();
        let bytes = serde_json::to_vec(&reply).unwrap();
        assert!(bytes.len() <= 262_144);
        serde_json::from_slice(&bytes).unwrap()
    }
}

#[test]
fn scrapes_and_failed_measurements_do_not_refresh_resource_samples() {
    let mut app = Provider::new("run-1");
    let grant = Scope::assigned(["self"]).unwrap();
    let reading = |ms, cpu_us| Reading { ms, cpu_us };
    app.sample(
        reading(200, 3000),
        reading(1000, 203000),
        &[&[1; 1000], &[2; 24]],
    )
    .unwrap();
    let fresh = app.read(grant.clone(), 1098, true);
    assert_eq!(fresh["items"][3]["observation"]["age_ms"], 99);
    assert_eq!(fresh["items"][3]["value"], 1024);
    assert!(
        app.sample(reading(1099, 205000), reading(1099, 205000), &[])
            .is_none()
    );

    let scrape_ms = 1099;
    let text = String::from_utf8(app.metrics.scrape().unwrap()).unwrap();
    assert!(text.contains("attempts_total 2\n"));
    assert!(text.contains("buffer_bytes 1024\n"));
    let wire = app.read(grant.clone(), scrape_ms, true);
    assert_ne!(
        wire["items"][3]["observation"]["sampled_at"],
        utc(scrape_ms)
    );
    assert_eq!(wire["version"], 1);
    assert_eq!(
        wire["identity"],
        json!({"application_id":"app","group_id":"group","instance_id":"node","run_id":"run-1"})
    );
    assert_eq!(wire["served_at"], utc(1099));
    assert_eq!(wire["coverage"], "complete");
    assert_eq!(wire["observation"]["age_ms"], 50);
    let stale = json!({"source":"worker","status":"observed","sampled_at":utc(1000),"age_ms":100,"ttl_ms":100});
    assert_eq!(
        wire["items"],
        json!([
            {"resource_id":"self","metric":"cpu_limit_millicores","observation":{"source":"worker","status":"unsupported","reason":"not_instrumented"}},
            {"resource_id":"self","metric":"cpu_usage_millicores","observation":stale,"value":250,"window_ms":800},
            {"resource_id":"self","metric":"memory_limit_bytes","observation":{"source":"worker","status":"unavailable","reason":"source_unavailable"}},
            {"resource_id":"self","metric":"memory_used_bytes","observation":stale,"value":1024}
        ])
    );
    let health = Item::health(
        "self",
        Observation::observed("probe", utc(1099), 1, 100).unwrap(),
        Some(Health::Unhealthy),
    )
    .unwrap();
    assert_eq!(to_value(health).unwrap()["health"], "unhealthy");

    let unknown = app.read(grant.clone(), 1100, false);
    for i in [1, 3] {
        assert_eq!(
            unknown["items"][i]["observation"]["reason"],
            "clock_unknown"
        );
        assert!(unknown["items"][i].get("value").is_none());
        assert!(unknown["items"][i].get("window_ms").is_none());
    }
    let restricted = app.read(Scope::assigned(["worker-1"]).unwrap(), 1101, true);
    assert_eq!(restricted["items"], json!([]));
    assert_eq!(app.metrics.scrape().unwrap(), text.as_bytes());

    let mut next = Provider::new("run-2");
    next.last = app.last;
    let restarted = next.read(grant, 1102, true);
    assert_eq!(restarted["identity"]["run_id"], "run-2");
    assert_eq!(
        restarted["items"][3]["observation"]["reason"],
        "sample_missing"
    );
    assert!(restarted["items"][3].get("value").is_none());
    assert_eq!(
        next.metrics
            .counter("attempts_total")
            .unwrap()
            .get(&[])
            .unwrap(),
        Some(0)
    );
    assert_eq!(
        next.metrics
            .gauge("buffer_bytes")
            .unwrap()
            .get(&[])
            .unwrap(),
        None
    );
}

#[test]
fn projection_enforces_exact_integers_and_independent_membership_coverage() {
    let sample = Observation::observed("worker", utc(1000), 100, 100).unwrap();
    let memory = |n| {
        Item::resource(
            "self",
            Metric::MemoryUsedBytes,
            sample.clone(),
            Some(n),
            None,
        )
    };
    let max = (1_u64 << 53) - 1;
    assert!(memory(max + 1).is_err());
    let unavailable =
        Observation::unavailable("roster", UnavailableReason::SourceUnavailable).unwrap();
    let collection = |coverage, items| {
        Collection::new(
            Identity::new("app", "group", "node", "run-1").unwrap(),
            utc(1100),
            Scope::assigned(["self"]).unwrap(),
            coverage,
            unavailable.clone(),
            items,
        )
    };
    let partial =
        to_value(collection(Coverage::SourcePartial, vec![memory(max).unwrap()]).unwrap()).unwrap();
    assert_eq!(partial["coverage"], "partial");
    assert_eq!(partial["reason"], "source_partial");
    assert_eq!(partial["items"][0]["value"], max);
    assert!(collection(Coverage::Unavailable, vec![memory(max).unwrap()]).is_err());
    let absent = to_value(collection(Coverage::Unavailable, vec![]).unwrap()).unwrap();
    assert_eq!(absent["coverage"], "unavailable");
    assert_eq!(absent["items"], json!([]));
}
