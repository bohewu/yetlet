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

#[cfg(feature = "otlp")]
pub fn local_otlp() -> io::Result<SdkTracerProvider> {
    use opentelemetry_otlp::{
        Protocol, RetryPolicy, SpanExporter, WithExportConfig, WithHttpConfig,
    };
    use opentelemetry_sdk::trace::{BatchConfigBuilder, BatchSpanProcessor};
    use std::time::Duration;

    // The upstream exporter merges environment headers even with an explicit endpoint.
    if std::env::var_os("OTEL_EXPORTER_OTLP_HEADERS").is_some()
        || std::env::var_os("OTEL_EXPORTER_OTLP_TRACES_HEADERS").is_some()
    {
        return Err(io::Error::other("unset OTLP headers for this local demo"));
    }
    let timeout = Duration::from_millis(400);
    let client = otlp_http::blocking::Client::builder()
        .no_proxy()
        .redirect(otlp_http::redirect::Policy::none())
        .retry(otlp_http::retry::never())
        .timeout(timeout)
        .build()
        .map_err(|_| io::Error::other("OTLP HTTP client unavailable"))?;
    let exporter = SpanExporter::builder()
        .with_http()
        .with_http_client(client)
        .with_protocol(Protocol::HttpBinary)
        .with_endpoint("http://127.0.0.1:14318/v1/traces")
        .with_timeout(timeout)
        .with_retry_policy(RetryPolicy::disabled())
        .build()
        .map_err(|_| io::Error::other("OTLP exporter unavailable"))?;
    let batch = BatchConfigBuilder::default()
        .with_max_queue_size(64)
        .with_max_export_batch_size(64)
        .with_scheduled_delay(Duration::from_secs(30))
        .build();
    Ok(provider()
        .with_span_processor(BatchSpanProcessor::new(exporter, batch))
        .build())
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
    let elapsed = start.elapsed();
    let shutdown = provider.shutdown_with_timeout(BUDGET.saturating_sub(elapsed));
    #[cfg(feature = "otlp")]
    eprintln!(
        "Trace flush_ok={} flush_us={} shutdown_ok={} shutdown_us={}",
        flush.is_ok(),
        elapsed.as_micros(),
        shutdown.is_ok(),
        (start.elapsed() - elapsed).as_micros()
    );
    flush.map_err(|_| io::Error::other("trace flush failed"))?;
    shutdown.map_err(|_| io::Error::other("trace shutdown failed"))
}
