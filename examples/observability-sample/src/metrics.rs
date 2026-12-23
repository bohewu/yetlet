use axum::{
    http::{
        StatusCode,
        header::{CACHE_CONTROL, CONTENT_TYPE},
    },
    response::{IntoResponse, Response},
};
use yetlet::metrics::{
    Counter, Gauge, Histogram, LabelDomain, MetricFamily, MetricKind, MetricsError, MetricsLimits,
    MetricsRegistry,
};

#[derive(Clone)]
pub struct Metrics {
    registry: MetricsRegistry,
    outcomes: Counter,
    active: Gauge,
    duration: Histogram,
}

impl Metrics {
    pub fn new() -> Result<Self, MetricsError> {
        let registry = MetricsRegistry::new(
            MetricsLimits {
                max_response_bytes: 4096,
                ..MetricsLimits::default()
            },
            vec![
                MetricFamily {
                    name: "sample_work_total".into(),
                    help: "Work responses by outcome".into(),
                    unit: "count".into(),
                    kind: MetricKind::Counter,
                    labels: vec![LabelDomain {
                        name: "outcome".into(),
                        values: vec!["ok".into(), "busy".into(), "unavailable".into()],
                    }],
                },
                MetricFamily {
                    name: "sample_work_active".into(),
                    help: "Active work".into(),
                    unit: "count".into(),
                    kind: MetricKind::Gauge,
                    labels: vec![],
                },
                MetricFamily {
                    name: "sample_work_duration_seconds".into(),
                    help: "Time spent on completed work".into(),
                    unit: "seconds".into(),
                    kind: MetricKind::Histogram(vec![0.1, 1.0, 5.0, 10.0]),
                    labels: vec![],
                },
            ],
        )?;
        let active = registry.gauge("sample_work_active")?;
        active.set(&[], 0)?;
        Ok(Self {
            active,
            outcomes: registry.counter("sample_work_total")?,
            duration: registry.histogram("sample_work_duration_seconds")?,
            registry,
        })
    }

    pub fn begin(&self) -> Option<Active<'_>> {
        record(self.active.add(&[], 1)).map(|()| Active(&self.active))
    }

    pub fn completed(&self, seconds: f64) {
        record(self.duration.observe(&[], seconds));
    }

    pub fn response(
        &self,
        root: &tracing::Span,
        outcome: &'static str,
        status: StatusCode,
    ) -> StatusCode {
        record(self.outcomes.inc(&[outcome]));
        tracing::info!(target: "sample", parent: root.id(), event = "work", outcome);
        status
    }

    pub fn scrape(&self) -> Response {
        let response = match self.registry.scrape() {
            Ok(text) => (
                [(CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8")],
                text,
            )
                .into_response(),
            Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "metrics unavailable").into_response(),
        };
        ([(CACHE_CONTROL, "no-store")], response).into_response()
    }
}

// Recording gaps never change the work result.
fn record(result: Result<(), MetricsError>) -> Option<()> {
    result
        .inspect_err(|_| tracing::warn!(target: "sample", event = "metrics_update_failed"))
        .ok()
}

// Pair only successful increments, including when a request is cancelled.
pub struct Active<'a>(&'a Gauge);

impl Drop for Active<'_> {
    fn drop(&mut self) {
        record(self.0.add(&[], -1));
    }
}
