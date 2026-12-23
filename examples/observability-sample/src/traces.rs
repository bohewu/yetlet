use std::{io, time::Instant};

use opentelemetry::trace::TracerProvider;
use opentelemetry_sdk::{
    Resource,
    trace::{Sampler, SdkTracerProvider, SpanLimits, TracerProviderBuilder},
};
use tracing::{Span, Subscriber, field::Empty, info_span};
use tracing_subscriber::{filter::filter_fn, prelude::*};
use yetlet::{
    distributed_tracing::{InboundPolicy, apply_inbound, span_ids},
    logging::LoggingLayer,
};

use super::BUDGET;

pub fn provider() -> TracerProviderBuilder {
    SdkTracerProvider::builder()
        .with_resource(
            Resource::builder_empty()
                .with_service_name(env!("CARGO_PKG_NAME"))
                .build(),
        )
        .with_sampler(Sampler::AlwaysOn)
        .with_span_limits(SpanLimits {
            max_attributes_per_span: 2, // Only the fixed-width local IDs.
            max_events_per_span: 0,
            max_links_per_span: 0,
            max_attributes_per_event: 0,
            max_attributes_per_link: 0,
        })
}

pub fn subscriber(
    provider: &SdkTracerProvider,
    logs: LoggingLayer,
) -> impl Subscriber + Send + Sync {
    let bridge = tracing_opentelemetry::layer()
        .with_tracer(provider.tracer("sample"))
        .with_location(false)
        .with_threads(false)
        .with_target(false)
        .with_tracked_inactivity(false)
        .with_error_fields_to_exceptions(false)
        .with_error_events_to_status(false)
        .with_error_events_to_exceptions(false)
        .with_error_records_to_exceptions(false)
        .with_filter(filter_fn(|m| m.is_span() && m.target() == "sample"));
    tracing_subscriber::registry()
        .with(bridge)
        .with(logs.with_filter(filter_fn(|m| {
            m.target() == "sample" && *m.level() <= tracing::Level::INFO
        })))
}

pub fn server<'a>(
    name: &'static str,
    policy: InboundPolicy,
    values: impl Iterator<Item = &'a [u8]>,
) -> Span {
    let span = info_span!(target: "sample", parent: None, "server", otel.name = name,
        otel.kind = "server", trace_id = Empty, span_id = Empty);
    let Ok(ids) = apply_inbound(&span, policy, values).and_then(|_| span_ids(&span)) else {
        return Span::none();
    };
    span.record("trace_id", ids.trace_id.to_string());
    span.record("span_id", ids.span_id.to_string());
    span
}

pub fn finish(provider: SdkTracerProvider) -> io::Result<()> {
    let start = Instant::now();
    let flush = provider.force_flush();
    let shutdown = provider.shutdown_with_timeout(BUDGET.saturating_sub(start.elapsed()));
    flush.map_err(|_| io::Error::other("trace flush failed"))?;
    shutdown.map_err(|_| io::Error::other("trace shutdown failed"))
}
