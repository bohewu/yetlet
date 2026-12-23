use serde_json::{Map, Value, json};
use std::{
    fmt,
    io::{self, Write},
    sync::Arc,
};
use tracing::{
    Metadata,
    field::{Field, Visit},
};

/// Configuration failures contain no application data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureError {
    InvalidIdentity,
    InvalidLimits,
    InvalidPolicy,
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "logging capture configuration: {self:?}")
    }
}

impl std::error::Error for CaptureError {}

fn identifier(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.len() <= max
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
}

/// Application-supplied labels, each a nonempty ASCII identifier of at most 256 bytes.
pub struct LogIdentity {
    application: String,
    instance: String,
    run: String,
}

impl LogIdentity {
    pub fn new(application: &str, instance: &str, run: &str) -> Result<Self, CaptureError> {
        if ![application, instance, run]
            .iter()
            .all(|s| identifier(s, 256))
        {
            return Err(CaptureError::InvalidIdentity);
        }
        Ok(Self {
            application: application.into(),
            instance: instance.into(),
            run: run.into(),
        })
    }
}

/// Per-layer ceilings. All must be nonzero. The record budget includes the newline.
#[derive(Debug, Clone, Copy)]
pub struct RecordLimits {
    /// Distinct approved fields, including optional correlation IDs (up to 128).
    pub max_fields: usize,
    /// UTF-8 bytes per string attribute or correlation ID (up to 4096).
    pub max_field_bytes: usize,
    /// Bytes per identity, target, event or field name (up to 256).
    pub max_metadata_bytes: usize,
    /// Encoded bytes including the envelope (up to 1 MiB).
    pub max_record_bytes: usize,
    /// Retained span contexts (up to 4096).
    pub max_spans: usize,
    /// Number of contiguous approved ancestors to visit, nearest first (up to 64).
    pub max_depth: usize,
}

impl Default for RecordLimits {
    fn default() -> Self {
        Self {
            max_fields: 32,
            max_field_bytes: 1024,
            max_metadata_bytes: 128,
            max_record_bytes: 16384,
            max_spans: 1024,
            max_depth: 16,
        }
    }
}

/// Exact, case-sensitive allowlists, up to 256 entries each. Select only safe
/// scalar attributes. Never opt in request payloads, credentials or secrets.
/// Include request_id (identifier or u64), trace_id (32 lowercase hex digits)
/// and span_id (16 lowercase hex digits) explicitly to capture correlation.
/// Distributed IDs must be nonzero.
#[derive(Clone, Copy)]
pub struct FieldPolicy {
    /// Static tracing targets, shared by events and spans.
    pub targets: &'static [&'static str],
    /// Allowed values for the event string field or, if absent, static callsite name.
    pub events: &'static [&'static str],
    pub fields: &'static [&'static str],
}

const RESERVED: &[&str] = &[
    "version",
    "application",
    "instance",
    "run",
    "timestamp_unix_ms",
    "severity",
    "component",
    "attributes",
];

pub(super) struct Config {
    pub identity: LogIdentity,
    pub limits: RecordLimits,
    pub policy: FieldPolicy,
}

impl Config {
    pub fn validate(&self) -> Result<(), CaptureError> {
        let limits = self.limits;
        if !(1..=128).contains(&limits.max_fields)
            || !(1..=4096).contains(&limits.max_field_bytes)
            || !(1..=256).contains(&limits.max_metadata_bytes)
            || !(1..=1_048_576).contains(&limits.max_record_bytes)
            || !(1..=4096).contains(&limits.max_spans)
            || !(1..=64).contains(&limits.max_depth)
        {
            return Err(CaptureError::InvalidLimits);
        }
        let id = &self.identity;
        if [&id.application, &id.instance, &id.run]
            .iter()
            .any(|s| s.len() > limits.max_metadata_bytes)
        {
            return Err(CaptureError::InvalidIdentity);
        }
        let policy = self.policy;
        if policy.targets.is_empty()
            || policy.events.is_empty()
            || [policy.targets, policy.events, policy.fields]
                .iter()
                .any(|list| {
                    list.len() > 256
                        || list
                            .iter()
                            .any(|s| !identifier(s, limits.max_metadata_bytes))
                })
            || policy
                .fields
                .iter()
                .any(|name| RESERVED.contains(name) || matches!(*name, "event" | "message"))
        {
            return Err(CaptureError::InvalidPolicy);
        }
        // Reject budgets that cannot fit even a minimal current-era envelope.
        let target = policy.targets.iter().min_by_key(|s| s.len()).unwrap();
        let event = policy.events.iter().min_by_key(|s| s.len()).unwrap();
        self.encode(target, event, "INFO", 1_000_000_000_000, Map::new())
            .map_err(|_| CaptureError::InvalidLimits)?;
        Ok(())
    }

    pub fn encode(
        &self,
        target: &str,
        event: &str,
        severity: &str,
        timestamp: u64,
        mut fields: Map<String, Value>,
    ) -> Result<Arc<[u8]>, Rejection> {
        let mut record = json!({
            "version": 1, "application": self.identity.application, "instance": self.identity.instance,
            "run": self.identity.run, "timestamp_unix_ms": timestamp, "severity": severity,
            "component": target, "event": event,
        });
        for key in ["request_id", "trace_id", "span_id"] {
            if let Some(value) = fields.remove(key) {
                record[key] = value;
            }
        }
        record["attributes"] = Value::Object(fields);
        let mut line = Line {
            bytes: Vec::new(),
            limit: self.limits.max_record_bytes,
        };
        serde_json::to_writer(&mut line, &record).map_err(|_| Rejection::Oversized)?;
        line.write_all(b"\n").map_err(|_| Rejection::Oversized)?;
        Ok(line.bytes.into())
    }
}

struct Line {
    bytes: Vec<u8>,
    limit: usize,
}

impl Write for Line {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() > self.limit - self.bytes.len() {
            return Err(io::ErrorKind::WriteZero.into());
        }
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(super) enum Rejection {
    Invalid,
    Oversized,
}

pub(super) type Fields = Map<String, Value>;

pub(super) struct Selected<'a> {
    config: &'a Config,
    event: Option<&'static str>,
    pub fields: Fields,
    rejected: Option<Rejection>,
}

impl<'a> Selected<'a> {
    pub fn new(config: &'a Config) -> Self {
        Self {
            config,
            event: None,
            fields: Map::new(),
            rejected: None,
        }
    }

    pub fn event_name(&self, meta: &Metadata<'_>) -> Result<&'static str, Rejection> {
        if let Some(reason) = self.rejected {
            return Err(reason);
        }
        if let Some(name) = self.event {
            return Ok(name);
        }
        self.config
            .policy
            .events
            .contains(&meta.name())
            .then_some(meta.name())
            .ok_or(Rejection::Invalid)
    }

    pub fn span_fields(self) -> Result<Fields, Rejection> {
        if self.event.is_some() {
            return Err(Rejection::Invalid);
        }
        self.rejected.map_or(Ok(self.fields), Err)
    }

    fn field(&mut self, field: &Field, value: impl FnOnce() -> Result<Value, Rejection>) {
        let name = field.name();
        if self.rejected.is_some() {
            return;
        }
        if RESERVED.contains(&name) || name == "event" {
            self.rejected = Some(Rejection::Invalid);
            return;
        }
        if !self.config.policy.fields.contains(&name) {
            return;
        }
        let value = match value() {
            Ok(value) => value,
            Err(reason) => {
                self.rejected = Some(reason);
                return;
            }
        };
        let valid = match name {
            "trace_id" | "span_id" => value.as_str().is_some_and(|s| {
                s.len() == if name == "trace_id" { 32 } else { 16 }
                    && s.bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                    && s.bytes().any(|b| b != b'0')
            }),
            "request_id" => {
                value.is_u64()
                    || value
                        .as_str()
                        .is_some_and(|s| identifier(s, self.config.limits.max_field_bytes))
            }
            _ => true,
        };
        if !valid || self.fields.contains_key(name) {
            self.rejected = Some(Rejection::Invalid);
        } else if self.fields.len() == self.config.limits.max_fields {
            self.rejected = Some(Rejection::Oversized);
        } else {
            self.fields.insert(name.into(), value);
        }
    }
}

impl Visit for Selected<'_> {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "event" {
            if value.len() > self.config.limits.max_metadata_bytes {
                self.rejected = Some(Rejection::Oversized);
            } else if self.event.is_some() || self.rejected.is_some() {
                self.rejected.get_or_insert(Rejection::Invalid);
            } else {
                self.event = self
                    .config
                    .policy
                    .events
                    .iter()
                    .copied()
                    .find(|name| *name == value);
                if self.event.is_none() {
                    self.rejected = Some(Rejection::Invalid);
                }
            }
        } else {
            let max = self.config.limits.max_field_bytes;
            self.field(field, || {
                if value.len() > max {
                    Err(Rejection::Oversized)
                } else {
                    Ok(value.into())
                }
            });
        }
    }

    fn record_debug(&mut self, field: &Field, _: &dyn fmt::Debug) {
        self.field(field, || Err(Rejection::Invalid));
    }
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.field(field, || Ok(value.into()));
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.field(field, || Ok(value.into()));
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.field(field, || Ok(value.into()));
    }
    fn record_i128(&mut self, field: &Field, value: i128) {
        self.field(field, || {
            serde_json::Number::from_i128(value)
                .map(Value::Number)
                .ok_or(Rejection::Invalid)
        });
    }
    fn record_u128(&mut self, field: &Field, value: u128) {
        self.field(field, || {
            serde_json::Number::from_u128(value)
                .map(Value::Number)
                .ok_or(Rejection::Invalid)
        });
    }
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.field(field, || {
            serde_json::Number::from_f64(value)
                .map(Value::Number)
                .ok_or(Rejection::Invalid)
        });
    }
}
