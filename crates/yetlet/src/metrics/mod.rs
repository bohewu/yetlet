//! Passive, application-owned native metrics. Declare finite, public
//! classifications and record values in label order. Never declare secrets,
//! request data or unbounded identifiers. Each registry represents one run.
//! The application owns collection scheduling, access control and freshness.

mod schema;
pub use schema::{LabelDomain, MetricFamily, MetricKind, MetricsLimits};

use prometheus::{Encoder, HistogramOpts, IntCounter, IntGauge, Opts, Registry, TextEncoder};
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::sync::{Arc, Mutex, TryLockError};

const MAX: u64 = (1 << 53) - 1;
type Key = [usize; schema::LABELS];

/// Failures omit supplied metadata, label values, samples and backend details.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MetricsError {
    /// Invalid or ambiguous family definition.
    InvalidSchema,
    /// Configured or hard schema limit exceeded.
    LimitExceeded,
    /// No declared family with this name and kind.
    UnknownFamily,
    /// Wrong arity, oversized or undeclared value.
    InvalidLabels,
    /// A gauge delta requires a prior set.
    Uninitialized,
    /// A histogram sample is negative or nonfinite.
    InvalidSample,
    /// An integer would leave the exact range or a sum would become nonfinite.
    Overflow,
    /// Registration, backend access or text encoding failed.
    Backend,
    /// A previous panic left this registry unusable.
    Poisoned,
    /// A scrape is already in progress.
    Busy,
    /// The complete response would exceed the configured limit.
    ResponseTooLarge,
}

impl std::fmt::Display for MetricsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "metrics error: {self:?}")
    }
}

impl std::error::Error for MetricsError {}

/// Independent, shared owner. Clones and typed handles share one run.
#[derive(Clone)]
pub struct MetricsRegistry(Arc<Owner>);

struct Owner {
    limits: MetricsLimits,
    state: Mutex<State>,
    scrape: Mutex<()>,
}

struct State {
    backend: Registry,
    families: Vec<Family>,
}

struct Family {
    descriptor: MetricFamily,
    series: BTreeMap<Key, Series>,
}

enum Series {
    Counter(IntCounter),
    Gauge(IntGauge),
    Histogram(prometheus::Histogram),
}

impl Series {
    fn new(family: &MetricFamily, values: &[&str]) -> Result<Self, MetricsError> {
        let labels = family
            .labels
            .iter()
            .zip(values)
            .map(|(label, value)| (label.name.clone(), (*value).to_owned()))
            .collect();
        match &family.kind {
            MetricKind::Counter => {
                IntCounter::with_opts(Opts::new(&family.name, &family.help).const_labels(labels))
                    .map(Self::Counter)
            }
            MetricKind::Gauge => {
                IntGauge::with_opts(Opts::new(&family.name, &family.help).const_labels(labels))
                    .map(Self::Gauge)
            }
            MetricKind::Histogram(bounds) => prometheus::Histogram::with_opts(
                HistogramOpts::new(&family.name, &family.help)
                    .const_labels(labels)
                    .buckets(bounds.clone()),
            )
            .map(Self::Histogram),
        }
        .map_err(|_| MetricsError::Backend)
    }

    fn register(&self, registry: &Registry) -> Result<(), MetricsError> {
        registry
            .register(match self {
                Self::Counter(c) => Box::new(c.clone()),
                Self::Gauge(g) => Box::new(g.clone()),
                Self::Histogram(h) => Box::new(h.clone()),
            })
            .map_err(|_| MetricsError::Backend)
    }
}

impl MetricsRegistry {
    /// Check the entire schema before creating collectors. Unlabelled counters
    /// and histograms start empty. All other series await a successful update.
    pub fn new(
        limits: MetricsLimits,
        mut families: Vec<MetricFamily>,
    ) -> Result<Self, MetricsError> {
        limits.validate(&mut families)?;
        let backend = Registry::new();
        let mut entries = Vec::with_capacity(families.len());
        for descriptor in &families {
            let mut series = BTreeMap::new();
            if descriptor.labels.is_empty() && !matches!(descriptor.kind, MetricKind::Gauge) {
                let scalar = Series::new(descriptor, &[])?;
                scalar.register(&backend)?;
                series.insert(Key::default(), scalar);
            }
            // Retain only validated lengths, never caller-supplied excess capacity.
            entries.push(Family {
                descriptor: descriptor.clone(),
                series,
            });
        }
        Ok(Self(Arc::new(Owner {
            limits,
            state: Mutex::new(State {
                backend,
                families: entries,
            }),
            scrape: Mutex::new(()),
        })))
    }

    fn lookup(&self, name: &str, kind: fn(&MetricKind) -> bool) -> Result<Handle, MetricsError> {
        if name.len() > self.0.limits.max_string_bytes {
            return Err(MetricsError::UnknownFamily);
        }
        let state = self.0.state.lock().map_err(|_| MetricsError::Poisoned)?;
        let index = state
            .families
            .iter()
            .position(|family| family.descriptor.name == name && kind(&family.descriptor.kind))
            .ok_or(MetricsError::UnknownFamily)?;
        Ok(Handle {
            registry: self.clone(),
            index,
        })
    }

    /// Select a declared counter.
    pub fn counter(&self, name: &str) -> Result<Counter, MetricsError> {
        self.lookup(name, |k| matches!(k, MetricKind::Counter))
            .map(Counter)
    }

    /// Select a declared gauge.
    pub fn gauge(&self, name: &str) -> Result<Gauge, MetricsError> {
        self.lookup(name, |k| matches!(k, MetricKind::Gauge))
            .map(Gauge)
    }

    /// Select a declared histogram.
    pub fn histogram(&self, name: &str) -> Result<Histogram, MetricsError> {
        self.lookup(name, |k| matches!(k, MetricKind::Histogram(_)))
            .map(Histogram)
    }

    /// Capture a coherent snapshot and return complete Prometheus text.
    /// A competing scrape receives [MetricsError::Busy]. Recording can
    /// continue during encoding. The caller owns the returned bytes.
    pub fn scrape(&self) -> Result<Vec<u8>, MetricsError> {
        let mut output = Output {
            bytes: Vec::new(),
            limit: self.0.limits.max_response_bytes,
        };
        self.encode(&mut output)?;
        Ok(output.bytes)
    }

    fn encode(&self, output: &mut impl Write) -> Result<(), MetricsError> {
        let _admission = self.0.scrape.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => MetricsError::Busy,
            TryLockError::Poisoned(_) => MetricsError::Poisoned,
        })?;
        let snapshot = self
            .0
            .state
            .lock()
            .map_err(|_| MetricsError::Poisoned)?
            .backend
            .gather();
        TextEncoder::new()
            .encode(&snapshot, output)
            .map_err(|error| match error {
                prometheus::Error::Io(e) if e.kind() == io::ErrorKind::FileTooLarge => {
                    MetricsError::ResponseTooLarge
                }
                _ => MetricsError::Backend,
            })
    }
}

struct Output {
    bytes: Vec<u8>,
    limit: usize,
}

impl Write for Output {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() > self.limit - self.bytes.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        if self.bytes.len() + buf.len() > self.bytes.capacity() {
            let growth = self
                .bytes
                .len()
                .max(256)
                .max(buf.len())
                .min(self.limit - self.bytes.len());
            self.bytes.reserve_exact(growth);
        }
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Clone)]
struct Handle {
    registry: MetricsRegistry,
    index: usize,
}

impl Handle {
    // Only internal checked operations run under the owner lock. Creating
    // operations validate their first sample before requesting a collector.
    fn access<T>(
        &self,
        values: &[&str],
        create: bool,
        operation: impl FnOnce(Option<&Series>) -> Result<T, MetricsError>,
    ) -> Result<T, MetricsError> {
        let owner = &self.registry.0;
        let mut state = owner.state.lock().map_err(|_| MetricsError::Poisoned)?;
        let State { backend, families } = &mut *state;
        let family = &mut families[self.index];
        let labels = &family.descriptor.labels;
        if values.len() != labels.len()
            || values
                .iter()
                .any(|v| v.len() > owner.limits.max_string_bytes)
        {
            return Err(MetricsError::InvalidLabels);
        }
        // One domain index per label. No string concatenation or full-domain scan.
        let mut key = Key::default();
        for (i, (domain, value)) in labels.iter().zip(values).enumerate() {
            key[i] = domain
                .values
                .binary_search_by(|v| v.as_str().cmp(value))
                .map_err(|_| MetricsError::InvalidLabels)?;
        }
        let existing = family.series.get(&key);
        if existing.is_some() || !create {
            return operation(existing);
        }
        let scalar = Series::new(&family.descriptor, values)?;
        let result = operation(Some(&scalar))?;
        scalar.register(backend)?;
        family.series.insert(key, scalar);
        Ok(result)
    }
}

/// Cumulative counter up to 2^53 − 1.
#[derive(Clone)]
pub struct Counter(Handle);

impl Counter {
    /// Increment by one.
    pub fn inc(&self, values: &[&str]) -> Result<(), MetricsError> {
        self.add(values, 1)
    }

    /// Add a nonnegative delta. Zero initializes a declared tuple.
    pub fn add(&self, values: &[&str], delta: u64) -> Result<(), MetricsError> {
        if delta > MAX {
            return Err(MetricsError::Overflow);
        }
        self.0.access(values, true, |series| {
            let Some(Series::Counter(c)) = series else {
                return Err(MetricsError::Backend);
            };
            if c.get() > MAX - delta {
                return Err(MetricsError::Overflow);
            }
            c.inc_by(delta);
            Ok(())
        })
    }

    /// Read without creating an absent series.
    pub fn get(&self, values: &[&str]) -> Result<Option<u64>, MetricsError> {
        self.0.access(values, false, |series| match series {
            Some(Series::Counter(c)) => Ok(Some(c.get())),
            None => Ok(None),
            _ => Err(MetricsError::Backend),
        })
    }
}

/// Signed integer gauge with magnitude up to 2^53 − 1.
#[derive(Clone)]
pub struct Gauge(Handle);

impl Gauge {
    /// Initialize or replace the current value.
    pub fn set(&self, values: &[&str], value: i64) -> Result<(), MetricsError> {
        if value.unsigned_abs() > MAX {
            return Err(MetricsError::Overflow);
        }
        self.0.access(values, true, |series| {
            let Some(Series::Gauge(g)) = series else {
                return Err(MetricsError::Backend);
            };
            g.set(value);
            Ok(())
        })
    }

    /// Apply a signed delta to a previously initialized gauge.
    pub fn add(&self, values: &[&str], delta: i64) -> Result<(), MetricsError> {
        self.0.access(values, false, |series| {
            let Some(Series::Gauge(g)) = series else {
                return Err(MetricsError::Uninitialized);
            };
            let next = g
                .get()
                .checked_add(delta)
                .filter(|n| n.unsigned_abs() <= MAX)
                .ok_or(MetricsError::Overflow)?;
            g.set(next);
            Ok(())
        })
    }

    /// Read without creating an absent series.
    pub fn get(&self, values: &[&str]) -> Result<Option<i64>, MetricsError> {
        self.0.access(values, false, |series| match series {
            Some(Series::Gauge(g)) => Ok(Some(g.get())),
            None => Ok(None),
            _ => Err(MetricsError::Backend),
        })
    }
}

/// Cumulative classic histogram with a finite sum and exact bounded count.
#[derive(Clone)]
pub struct Histogram(Handle);

impl Histogram {
    /// Record one finite nonnegative sample. Floating-point sums round normally.
    pub fn observe(&self, values: &[&str], value: f64) -> Result<(), MetricsError> {
        if !value.is_finite() || value < 0. {
            return Err(MetricsError::InvalidSample);
        }
        self.0.access(values, true, |series| {
            let Some(Series::Histogram(h)) = series else {
                return Err(MetricsError::Backend);
            };
            Self::check_capacity(h.get_sample_count(), h.get_sample_sum(), value)?;
            h.observe(value);
            Ok(())
        })
    }

    fn check_capacity(count: u64, sum: f64, value: f64) -> Result<(), MetricsError> {
        if count >= MAX || !(sum + value).is_finite() {
            return Err(MetricsError::Overflow);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
