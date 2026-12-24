//! Explicit W3C traceparent boundaries for application-owned tracing spans.
//!
//! The application installs the OpenTelemetry layer and owns sampling, export,
//! carrier handling and trust decisions. These operations can start a span.
//! Use them outside subscriber callbacks to avoid re-entering the layer.

use opentelemetry::Context;
use opentelemetry::propagation::{Extractor, Injector, TextMapPropagator};
use opentelemetry::trace::{SpanContext, SpanId, TraceContextExt, TraceFlags, TraceId, TraceState};
use opentelemetry_sdk::propagation::TraceContextPropagator;
use tracing::Span;
use tracing_opentelemetry::{OpenTelemetrySpanExt, SetParentError};

/// Only continue a parent from a peer the application has explicitly trusted.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum InboundPolicy {
    #[default]
    Restart,
    ContinueTrusted,
}

/// Diagnostic outcome. Only `Continued` uses a remote parent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InboundDisposition {
    /// Restart policy skipped input inspection.
    Ignored,
    Missing,
    /// Includes duplicate, malformed and unsupported values.
    Invalid,
    Continued,
}

/// Application decision for this specific destination, including each redirect.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Destination {
    #[default]
    Denied,
    Approved,
}

/// Instrumentation failure, independent of the application operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TraceError {
    /// No usable local context, including disabled or filtered spans.
    Unavailable,
    /// Parent assignment was attempted after the bridge started the span.
    AlreadyStarted,
}

impl std::fmt::Display for TraceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unavailable => "local trace context unavailable",
            Self::AlreadyStarted => "span already started",
        })
    }
}

impl std::error::Error for TraceError {}

/// Correlation fields with fixed-width lowercase hexadecimal display.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpanIds {
    pub trace_id: TraceId,
    pub span_id: SpanId,
}

/// Set the parent of a fresh `parent: None` span and verify its local context.
///
/// Call before entering the span, reading its context or creating children.
/// Supply all individual raw `traceparent` values from case-insensitive lookup.
/// At most two are read. Missing or invalid input starts a clean local root.
/// On error, discard the span for correlation and propagation.
pub fn apply_inbound<'a>(
    span: &Span,
    policy: InboundPolicy,
    values: impl IntoIterator<Item = &'a [u8]>,
) -> Result<InboundDisposition, TraceError> {
    let (parent, disposition) = select_parent(policy, values);
    span.set_parent(parent).map_err(|error| match error {
        SetParentError::AlreadyStarted => TraceError::AlreadyStarted,
        SetParentError::LayerNotFound | SetParentError::SpanDisabled => TraceError::Unavailable,
    })?;
    // The layer can report success even when its per-span data was filtered.
    local_context(span)?;
    Ok(disposition)
}

/// Read only the selected local span. Unsampled spans can have valid IDs.
pub fn span_ids(span: &Span) -> Result<SpanIds, TraceError> {
    let context = local_context(span)?;
    Ok(SpanIds {
        trace_id: context.trace_id(),
        span_id: context.span_id(),
    })
}

/// Produce one canonical version-00 value, or `Ok(None)` for a denied target.
///
/// Start with a fresh carrier or clear traceparent, tracestate and baggage
/// before each attempt. Insert only an approved `Ok(Some(value))`.
pub fn outgoing_traceparent(
    span: &Span,
    destination: Destination,
) -> Result<Option<String>, TraceError> {
    if destination == Destination::Denied {
        return Ok(None);
    }
    let context = Context::new().with_remote_span_context(local_context(span)?);
    let mut header = Outgoing(None);
    TraceContextPropagator::new().inject_context(&context, &mut header);
    header.0.map(Some).ok_or(TraceError::Unavailable)
}

fn local_context(span: &Span) -> Result<SpanContext, TraceError> {
    let context = span.context();
    let active = context.span();
    let local = active.span_context();
    if !local.is_valid() || local.is_remote() {
        return Err(TraceError::Unavailable);
    }
    Ok(SpanContext::new(
        local.trace_id(),
        local.span_id(),
        local.trace_flags() & TraceFlags::SAMPLED,
        false,
        TraceState::default(),
    ))
}

fn select_parent<'a>(
    policy: InboundPolicy,
    values: impl IntoIterator<Item = &'a [u8]>,
) -> (Context, InboundDisposition) {
    use InboundDisposition::*;

    let empty = Context::new();
    if policy == InboundPolicy::Restart {
        return (empty, Ignored);
    }
    let mut values = values.into_iter();
    let Some(value) = values.next() else {
        return (empty, Missing);
    };
    if values.next().is_some() || value.len() != 55 {
        return (empty, Invalid);
    }
    // The maintained parser also accepts whitespace and other wire versions.
    if !value.starts_with(b"00-")
        || value[35] != b'-'
        || value[52] != b'-'
        || ![&value[3..35], &value[36..52], &value[53..]]
            .into_iter()
            .flatten()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return (empty, Invalid);
    }
    let Ok(header) = std::str::from_utf8(value) else {
        return (empty, Invalid);
    };
    let parent = TraceContextPropagator::new().extract_with_context(&empty, &Incoming(header));
    if parent.span().span_context().is_valid() {
        (parent, Continued)
    } else {
        (empty, Invalid)
    }
}

struct Incoming<'a>(&'a str);

impl Extractor for Incoming<'_> {
    fn get(&self, key: &str) -> Option<&str> {
        (key == "traceparent").then_some(self.0)
    }

    fn keys(&self) -> Vec<&str> {
        vec!["traceparent"]
    }
}

struct Outgoing(Option<String>);

impl Injector for Outgoing {
    fn set(&mut self, key: &str, value: String) {
        if key == "traceparent" {
            self.0 = Some(value);
        }
    }
}

#[cfg(test)]
mod tests;
