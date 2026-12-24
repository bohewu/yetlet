use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use yetlet::metrics::{
    Counter, Gauge, Histogram, LabelDomain, MetricFamily, MetricKind, MetricsError, MetricsLimits,
    MetricsRegistry,
};

impl Family {
    fn descriptor(&self, kind: MetricKind, labels: Vec<LabelDomain>) -> MetricFamily {
        let unit = match kind {
            MetricKind::Histogram(_) => "seconds",
            _ => "count",
        };
        MetricFamily {
            name: self.name.into(),
            help: self.help.into(),
            unit: unit.into(),
            kind,
            labels,
        }
    }
}

fn domain(name: &str, values: &[&str]) -> LabelDomain {
    LabelDomain {
        name: name.into(),
        values: values.iter().map(|s| String::from(*s)).collect(),
    }
}

pub struct Metrics {
    registry: MetricsRegistry,
    http_requests: Counter,
    http_duration: Histogram,
    http_active: Gauge,
    http_rejections: Counter,
    sql_admission: Counter,
    sql_wait: Histogram,
    sql_active: Gauge,
    sql_operations: Counter,
    readiness: Gauge,
    readiness_checks: Counter,
    warned: Arc<AtomicBool>,
}

impl Metrics {
    /// Each instance owns an isolated registry; construction is explicitly opt-in.
    pub fn new() -> Result<Self, MetricsError> {
        use MetricKind::{Counter, Gauge, Histogram};
        let method = domain(
            "method",
            &[
                "GET", "POST", "PATCH", "PUT", "DELETE", "HEAD", "OPTIONS", "OTHER",
            ],
        );
        let status = LabelDomain {
            name: "status".into(),
            values: (100..=999).map(|code| code.to_string()).collect(),
        };
        let registry = MetricsRegistry::new(
            MetricsLimits::default(),
            vec![
                HTTP_REQUESTS.descriptor(Counter, vec![method.clone(), status]),
                HTTP_DURATION.descriptor(Histogram(DURATION_BUCKETS.to_vec()), vec![method]),
                HTTP_ACTIVE.descriptor(Gauge, vec![]),
                HTTP_REJECTIONS.descriptor(
                    Counter,
                    vec![domain("reason", &["capacity", "shutdown", "deadline"])],
                ),
                SQL_ADMISSION.descriptor(
                    Counter,
                    vec![domain("outcome", &["acquired", "closed", "saturated"])],
                ),
                SQL_WAIT.descriptor(Histogram(WAIT_BUCKETS.to_vec()), vec![]),
                SQL_ACTIVE.descriptor(Gauge, vec![]),
                SQL_OPERATIONS.descriptor(
                    Counter,
                    vec![domain(
                        "outcome",
                        &[
                            "ok",
                            "not_found",
                            "conflict",
                            "unavailable",
                            "invalid_schema",
                            "internal",
                        ],
                    )],
                ),
                READINESS.descriptor(Gauge, vec![]),
                READINESS_CHECKS
                    .descriptor(Counter, vec![domain("outcome", &["ready", "not_ready"])]),
            ],
        )?;
        let initial = |family: &Family, value| {
            let gauge = registry.gauge(family.name)?;
            gauge.set(&[], value)?;
            Ok::<_, MetricsError>(gauge)
        };
        Ok(Self {
            http_requests: registry.counter(HTTP_REQUESTS.name)?,
            http_duration: registry.histogram(HTTP_DURATION.name)?,
            http_active: initial(&HTTP_ACTIVE, 0)?,
            http_rejections: registry.counter(HTTP_REJECTIONS.name)?,
            sql_admission: registry.counter(SQL_ADMISSION.name)?,
            sql_wait: registry.histogram(SQL_WAIT.name)?,
            sql_active: initial(&SQL_ACTIVE, 0)?,
            sql_operations: registry.counter(SQL_OPERATIONS.name)?,
            readiness: initial(&READINESS, -1)?,
            readiness_checks: registry.counter(READINESS_CHECKS.name)?,
            registry,
            warned: Arc::default(),
        })
    }

    fn start(&self, gauge: &Gauge) -> Option<Active> {
        recorded(&self.warned, gauge.add(&[], 1)).then(|| Active {
            gauge: gauge.clone(),
            warned: self.warned.clone(),
        })
    }
    pub(crate) fn start_http(&self) -> Option<Active> {
        self.start(&self.http_active)
    }
    pub(crate) fn start_sql(&self) -> Option<Active> {
        self.start(&self.sql_active)
    }
    pub(crate) fn reject(&self, reason: &str) {
        recorded(&self.warned, self.http_rejections.inc(&[reason]));
    }
    pub(crate) fn response(&self, method: &str, status: &str, seconds: f64) {
        recorded(&self.warned, self.http_requests.inc(&[method, status]));
        recorded(&self.warned, self.http_duration.observe(&[method], seconds));
    }
    pub(crate) fn admission(&self, outcome: &str) {
        recorded(&self.warned, self.sql_admission.inc(&[outcome]));
        recorded(&self.warned, self.sql_wait.observe(&[], 0.0));
    }
    pub(crate) fn finished(&self, outcome: &str) {
        recorded(&self.warned, self.sql_operations.inc(&[outcome]));
    }
    pub(crate) fn probe(&self, ready: bool) {
        recorded(&self.warned, self.readiness.set(&[], i64::from(ready)));
        recorded(
            &self.warned,
            self.readiness_checks
                .inc(&[if ready { "ready" } else { "not_ready" }]),
        );
    }
    pub fn encode(&self) -> Result<Vec<u8>, MetricsError> {
        self.registry.scrape()
    }
}

// Warn once per registry without disclosing a rejected label or changing the response.
fn recorded(warned: &AtomicBool, result: Result<(), MetricsError>) -> bool {
    if result.is_err() && !warned.swap(true, Ordering::Relaxed) {
        tracing::warn!(target: "yetlet_production_starter", event = "metrics_update_failed");
    }
    result.is_ok()
}

pub(crate) struct Active {
    gauge: Gauge,
    warned: Arc<AtomicBool>,
}

impl Drop for Active {
    fn drop(&mut self) {
        recorded(&self.warned, self.gauge.add(&[], -1));
    }
}

#[test]
fn accepted_classes_and_rejected_updates_do_not_alias() {
    let metrics = Metrics::new().unwrap();
    for method in [
        "GET", "POST", "PATCH", "PUT", "DELETE", "HEAD", "OPTIONS", "OTHER",
    ] {
        for code in ["100", "999"] {
            metrics.response(method, code, 0.0);
            assert_eq!(metrics.http_requests.get(&[method, code]).unwrap(), Some(1));
        }
    }
    assert!(!metrics.warned.load(Ordering::Relaxed));
    metrics.reject("private-reason");
    assert!(metrics.warned.load(Ordering::Relaxed));
    assert!(
        !String::from_utf8(metrics.encode().unwrap())
            .unwrap()
            .contains("private-reason")
    );
    let limit = (1_i64 << 53) - 1;
    metrics.http_active.set(&[], limit).unwrap();
    assert!(metrics.start_http().is_none());
    assert_eq!(metrics.http_active.get(&[]).unwrap(), Some(limit));
}
