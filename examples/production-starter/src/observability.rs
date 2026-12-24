//! Optional, application-owned collection. No default registry or exporter tasks.
#[cfg(feature = "sdk-metrics")]
mod sdk;
#[cfg(feature = "sdk-metrics")]
pub(crate) use sdk::Active;
#[cfg(feature = "sdk-metrics")]
pub use sdk::Metrics;

#[cfg(not(feature = "sdk-metrics"))]
pub(crate) use direct::Active;
#[cfg(not(feature = "sdk-metrics"))]
pub use direct::Metrics;

// Keep the exported contract identical across both recorder selections.
struct Family {
    name: &'static str,
    help: &'static str,
}
const DURATION_BUCKETS: &[f64] = &[
    0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 60.0,
];
const WAIT_BUCKETS: &[f64] = &[0.0];
const HTTP_REQUESTS: Family = Family {
    name: "starter_http_requests_total",
    help: "Responses created, excluding the metrics endpoint",
};
const HTTP_DURATION: Family = Family {
    name: "starter_http_request_duration_seconds",
    help: "Time to response creation, excluding the metrics endpoint",
};
const HTTP_ACTIVE: Family = Family {
    name: "starter_http_requests_active",
    help: "Observed handler futures, including rejected requests; excludes metrics",
};
const HTTP_REJECTIONS: Family = Family {
    name: "starter_http_admission_rejections_total",
    help: "HTTP admission and response deadline failures",
};
const SQL_ADMISSION: Family = Family {
    name: "starter_sql_admission_total",
    help: "Immediate SQL permit acquisition attempts",
};
const SQL_WAIT: Family = Family {
    name: "starter_sql_admission_wait_seconds",
    help: "Permit queue wait per attempt; always zero for try-acquire, not SQLite lock or blocking-pool wait",
};
const SQL_ACTIVE: Family = Family {
    name: "starter_sql_operations_active",
    help: "Admitted SQL closures until connection close, including detached and blocking-pool queued work",
};
const SQL_OPERATIONS: Family = Family {
    name: "starter_sql_operations_total",
    help: "Finished SQL operations by bounded result; not a durable write or audit count",
};
const READINESS: Family = Family {
    name: "starter_readiness_last_probe",
    help: "Last completed readiness probe: -1 unknown, 0 not ready, 1 ready; not continuous health",
};
const READINESS_CHECKS: Family = Family {
    name: "starter_readiness_checks_total",
    help: "Completed readiness probes",
};

#[cfg(not(feature = "sdk-metrics"))]
mod direct {
    use super::*;
    use prometheus::{
        Encoder, Histogram, HistogramOpts, HistogramVec, IntCounterVec, IntGauge, Opts, Registry,
        TextEncoder,
    };

    pub struct Metrics {
        registry: Registry,
        http_requests: IntCounterVec,
        http_duration: HistogramVec,
        http_active: IntGauge,
        http_rejections: IntCounterVec,
        sql_admission: IntCounterVec,
        sql_wait: Histogram,
        sql_active: IntGauge,
        sql_operations: IntCounterVec,
        readiness: IntGauge,
        readiness_checks: IntCounterVec,
    }

    impl Metrics {
        /// Each instance owns an isolated registry; construction is explicitly opt-in.
        pub fn new() -> Result<Self, prometheus::Error> {
            let registry = Registry::new();

            let counter =
                |f: &Family, labels: &[&str]| IntCounterVec::new(Opts::new(f.name, f.help), labels);
            let gauge = |f: &Family| IntGauge::new(f.name, f.help);
            let http_requests = counter(&HTTP_REQUESTS, &["method", "status"])?;
            let http_duration = HistogramVec::new(
                HistogramOpts::new(HTTP_DURATION.name, HTTP_DURATION.help)
                    .buckets(DURATION_BUCKETS.to_vec()),
                &["method"],
            )?;
            let http_active = gauge(&HTTP_ACTIVE)?;
            let http_rejections = counter(&HTTP_REJECTIONS, &["reason"])?;
            let sql_admission = counter(&SQL_ADMISSION, &["outcome"])?;
            let sql_wait = Histogram::with_opts(
                HistogramOpts::new(SQL_WAIT.name, SQL_WAIT.help).buckets(WAIT_BUCKETS.to_vec()),
            )?;
            let sql_active = gauge(&SQL_ACTIVE)?;
            let sql_operations = counter(&SQL_OPERATIONS, &["outcome"])?;
            let readiness = gauge(&READINESS)?;
            readiness.set(-1);
            let readiness_checks = counter(&READINESS_CHECKS, &["outcome"])?;
            for collector in [
                Box::new(http_requests.clone()) as Box<dyn prometheus::core::Collector>,
                Box::new(http_duration.clone()),
                Box::new(http_active.clone()),
                Box::new(http_rejections.clone()),
                Box::new(sql_admission.clone()),
                Box::new(sql_wait.clone()),
                Box::new(sql_active.clone()),
                Box::new(sql_operations.clone()),
                Box::new(readiness.clone()),
                Box::new(readiness_checks.clone()),
            ] {
                registry.register(collector)?;
            }
            Ok(Self {
                registry,
                http_requests,
                http_duration,
                http_active,
                http_rejections,
                sql_admission,
                sql_wait,
                sql_active,
                sql_operations,
                readiness,
                readiness_checks,
            })
        }

        pub(crate) fn start_http(&self) -> Option<Active> {
            Some(Active::new(&self.http_active))
        }
        pub(crate) fn start_sql(&self) -> Option<Active> {
            Some(Active::new(&self.sql_active))
        }
        pub(crate) fn reject(&self, reason: &str) {
            self.http_rejections.with_label_values(&[reason]).inc();
        }
        pub(crate) fn response(&self, method: &str, status: &str, seconds: f64) {
            self.http_requests
                .with_label_values(&[method, status])
                .inc();
            self.http_duration
                .with_label_values(&[method])
                .observe(seconds);
        }
        pub(crate) fn admission(&self, outcome: &str) {
            self.sql_admission.with_label_values(&[outcome]).inc();
            self.sql_wait.observe(0.0);
        }
        pub(crate) fn finished(&self, outcome: &str) {
            self.sql_operations.with_label_values(&[outcome]).inc();
        }
        pub(crate) fn probe(&self, ready: bool) {
            self.readiness.set(i64::from(ready));
            self.readiness_checks
                .with_label_values(&[if ready { "ready" } else { "not_ready" }])
                .inc();
        }
        pub fn encode(&self) -> Result<Vec<u8>, prometheus::Error> {
            let mut bytes = Vec::new();
            TextEncoder::new().encode(&self.registry.gather(), &mut bytes)?;
            Ok(bytes)
        }
    }

    // RAII ties active counts to the actual future/closure lifetime, including drop.
    pub(crate) struct Active(IntGauge);
    impl Active {
        fn new(gauge: &IntGauge) -> Self {
            gauge.inc();
            Self(gauge.clone())
        }
    }
    impl Drop for Active {
        fn drop(&mut self) {
            self.0.dec();
        }
    }
}
