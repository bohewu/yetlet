#![cfg(all(feature = "distributed-tracing", not(target_arch = "wasm32")))]
//! Two application-owned subscribers, real HTTP, and finite local export only.

use std::{
    collections::HashSet,
    net::SocketAddr,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

use axum::{
    Router,
    http::{HeaderMap, HeaderValue, Uri},
    routing::get,
};
use opentelemetry::{
    KeyValue,
    baggage::BaggageExt,
    trace::{SpanId, SpanKind, TraceContextExt, TracerProvider},
};
use opentelemetry_sdk::{
    Resource,
    error::{OTelSdkError, OTelSdkResult},
    trace::{Sampler, SdkTracerProvider, SpanData, SpanExporter, SpanLimits},
};
use reqwest::{Client, StatusCode, redirect};
use tokio::{net::TcpListener, sync::oneshot, task::JoinHandle, time::timeout};
use tracing::{Dispatch, Instrument, Span, dispatcher, info_span, instrument::WithSubscriber};
use tracing_opentelemetry::OpenTelemetrySpanExt;
use tracing_subscriber::{Layer, filter::filter_fn, layer::SubscriberExt};
use yetlet::distributed_tracing::{
    Destination, InboundDisposition, InboundPolicy, TraceError, apply_inbound,
    outgoing_traceparent, span_ids,
};

const BUDGET: Duration = Duration::from_secs(5);
const REMOTE: &str = "00-0123456789abcdef0123456789abcdef-1234567890abcdef-01";

#[derive(Default, Debug)]
struct Capture {
    spans: Vec<SpanData>,
    rejected: usize,
    stopped: bool,
}

#[derive(Debug)]
struct LocalExporter {
    capture: Arc<Mutex<Capture>>,
    capacity: usize,
    service: &'static str,
}

impl SpanExporter for LocalExporter {
    fn set_resource(&mut self, resource: &Resource) {
        assert_eq!(resource.len(), 1);
        assert_eq!(
            resource.get(&"service.name".into()),
            Some(self.service.into())
        );
    }

    async fn export(&self, batch: Vec<SpanData>) -> OTelSdkResult {
        let mut capture = self.capture.lock().unwrap();
        assert!(!capture.stopped);
        assert_eq!(batch.len(), 1);
        if capture.spans.len() == self.capacity {
            capture.rejected += 1;
            return Err(OTelSdkError::InternalFailure("capture full".into()));
        }
        let span = &batch[0];
        assert!(span.span_context.is_valid() && span.span_context.is_sampled());
        assert!(span.span_context.trace_state().header().is_empty());
        assert!(span.events.is_empty() && span.links.is_empty());
        assert_eq!(span.instrumentation_scope.name(), "peer");
        assert!(span.name.len() <= 12);
        assert_eq!(span.attributes, [KeyValue::new("method", "GET")]);
        capture.spans.extend(batch);
        Ok(())
    }

    fn shutdown_with_timeout(&self, budget: Duration) -> OTelSdkResult {
        assert!(!budget.is_zero() && budget <= BUDGET);
        let mut capture = self.capture.lock().unwrap();
        capture.stopped = true;
        // SimpleSpanProcessor consumes individual export errors. The fixture
        // explicitly reports earlier loss to its owner at shutdown.
        if capture.rejected != 0 {
            return Err(OTelSdkError::InternalFailure("capture loss".into()));
        }
        Ok(())
    }
}

struct Peer {
    dispatch: Dispatch,
    provider: SdkTracerProvider,
    capture: Arc<Mutex<Capture>>,
}

impl Peer {
    fn new(service: &'static str, sampler: Sampler, capacity: usize) -> Self {
        let capture = Arc::new(Mutex::new(Capture::default()));
        let provider = SdkTracerProvider::builder()
            .with_resource(Resource::builder_empty().with_service_name(service).build())
            .with_sampler(sampler)
            .with_span_limits(SpanLimits {
                max_attributes_per_span: 1,
                max_events_per_span: 0,
                max_links_per_span: 0,
                max_attributes_per_event: 0,
                max_attributes_per_link: 0,
            })
            .with_simple_exporter(LocalExporter {
                capture: capture.clone(),
                service,
                capacity,
            })
            .build();
        let layer = tracing_opentelemetry::layer()
            .with_tracer(provider.tracer("peer"))
            .with_location(false)
            .with_threads(false)
            .with_target(false)
            .with_tracked_inactivity(false)
            .with_error_fields_to_exceptions(false)
            .with_error_events_to_status(false)
            .with_error_events_to_exceptions(false)
            .with_error_records_to_exceptions(false)
            .with_filter(filter_fn(|metadata| metadata.target() == module_path!()));
        let dispatch = Dispatch::new(tracing_subscriber::registry().with(layer));
        Self {
            dispatch,
            provider,
            capture,
        }
    }

    fn finish(self, expected_loss: usize) -> Vec<SpanData> {
        drop(self.dispatch);
        let start = Instant::now();
        self.provider.force_flush().unwrap();
        let shutdown = self
            .provider
            .shutdown_with_timeout(BUDGET - start.elapsed());
        assert!(start.elapsed() < BUDGET);
        let mut capture = self.capture.lock().unwrap();
        assert!(capture.stopped);
        assert_eq!(capture.rejected, expected_loss);
        if expected_loss == 0 {
            shutdown.unwrap();
        } else {
            assert!(shutdown.unwrap_err().to_string().contains("capture loss"));
        }
        std::mem::take(&mut capture.spans)
    }
}

struct Server {
    address: SocketAddr,
    stop: oneshot::Sender<()>,
    join: JoinHandle<std::io::Result<()>>,
}

impl Server {
    async fn start(router: Router) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel();
        let join = tokio::spawn(async move {
            axum::serve(listener, router)
                .with_graceful_shutdown(async move {
                    let _ = stopped.await;
                })
                .await
        });
        Self {
            address,
            stop,
            join,
        }
    }

    async fn stop(self) {
        self.stop.send(()).unwrap();
        timeout(BUDGET, self.join).await.unwrap().unwrap().unwrap();
        drop(TcpListener::bind(self.address).await.unwrap());
    }
}

fn stale_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert("traceparent", HeaderValue::from_static(REMOTE));
    headers.insert("tracestate", HeaderValue::from_static("vendor=private"));
    headers.insert("baggage", HeaderValue::from_static("user=private"));
    headers
}

fn write_context(
    headers: &mut HeaderMap,
    span: &Span,
    target: Destination,
) -> Result<(), TraceError> {
    for key in ["traceparent", "tracestate", "baggage"] {
        headers.remove(key);
    }
    if let Some(value) = outgoing_traceparent(span, target)? {
        headers.insert("traceparent", value.parse().unwrap());
    }
    Ok(())
}

async fn get_ok(client: &Client, address: SocketAddr, path: &str, headers: HeaderMap) {
    let response = client
        .get(format!("http://{address}{path}"))
        .headers(headers)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    for key in ["traceparent", "tracestate", "baggage"] {
        assert!(!response.headers().contains_key(key));
    }
    assert_eq!(response.text().await.unwrap(), "ok");
}

fn select(span: &Span, headers: &HeaderMap, policy: InboundPolicy) -> InboundDisposition {
    let values = headers
        .get_all("traceparent")
        .iter()
        .map(HeaderValue::as_bytes);
    let disposition = apply_inbound(span, policy, values).unwrap();
    let context = span.context();
    assert!(
        context
            .span()
            .span_context()
            .trace_state()
            .header()
            .is_empty()
    );
    assert!(context.baggage().is_empty());
    disposition
}

async fn forward(client: Client, address: SocketAddr, headers: HeaderMap) -> &'static str {
    let root = info_span!(parent: None, "ingress", otel.kind = "server", method = "GET");
    assert_eq!(
        select(&root, &headers, InboundPolicy::Restart),
        InboundDisposition::Ignored
    );
    let request = root.in_scope(|| info_span!("send", otel.kind = "client", method = "GET"));
    async {
        let selected = Span::current();
        let ids = span_ids(&selected).unwrap();
        let mut carrier = stale_headers();
        carrier.append("traceparent", HeaderValue::from_static(REMOTE));
        for _ in 0..2 {
            write_context(&mut carrier, &selected, Destination::Approved).unwrap();
            assert_eq!(carrier.len(), 1);
            assert_eq!(
                carrier["traceparent"],
                format!("00-{}-{}-01", ids.trace_id, ids.span_id)
            );
        }
        get_ok(&client, address, "/trusted", carrier.clone()).await;
        carrier.extend(stale_headers());
        write_context(&mut carrier, &selected, Destination::Denied).unwrap();
        assert!(carrier.is_empty());
        get_ok(&client, address, "/missing", carrier).await;
        "ok"
    }
    .instrument(request)
    .await
}

fn receive(uri: Uri, headers: HeaderMap, wire: &OnceLock<HeaderValue>) -> &'static str {
    use InboundDisposition::*;
    use InboundPolicy::*;
    // Each route represents a fixed ingress policy in this synthetic fixture.
    let (name, policy, expected) = match uri.path() {
        "/trusted" => ("receive", ContinueTrusted, Continued),
        "/public" => ("public", Restart, Ignored),
        "/missing" => ("missing", ContinueTrusted, Missing),
        "/duplicate" => ("duplicate", ContinueTrusted, Invalid),
        "/malformed" => ("malformed", ContinueTrusted, Invalid),
        _ => unreachable!(),
    };
    let server =
        info_span!(parent: None, "server", otel.name = name, otel.kind = "server", method = "GET");
    assert_eq!(select(&server, &headers, policy), expected);
    if matches!(expected, Continued | Missing) {
        assert!(!headers.contains_key("tracestate") && !headers.contains_key("baggage"));
    }
    if expected == Continued {
        assert_eq!(headers.get_all("traceparent").iter().count(), 1);
        wire.set(headers["traceparent"].clone()).unwrap();
        return server.in_scope(|| info_span!("work", method = "GET").in_scope(|| "ok"));
    }
    "ok"
}

#[tokio::test]
async fn two_http_peers_continue_only_the_approved_client_span() {
    let client = Client::builder()
        .no_proxy()
        .redirect(redirect::Policy::none())
        .timeout(BUDGET)
        .build()
        .unwrap();
    let a = Peer::new("peer-a", Sampler::AlwaysOn, 2);
    let b = Peer::new("peer-b", Sampler::AlwaysOn, 6);
    let wire = Arc::new(OnceLock::new());
    let received = wire.clone();
    let dispatch = b.dispatch.clone();
    let downstream = Server::start(Router::new().fallback(get(
        move |uri: Uri, headers: HeaderMap| async move {
            dispatcher::with_default(&dispatch, || receive(uri, headers, &received))
        },
    )))
    .await;
    let address = downstream.address;
    let sender = client.clone();
    let dispatch = a.dispatch.clone();
    let upstream = Server::start(Router::new().route(
        "/",
        get(move |headers: HeaderMap| forward(sender, address, headers).with_subscriber(dispatch)),
    ))
    .await;

    get_ok(&client, upstream.address, "/", stale_headers()).await;
    let mut probe = stale_headers();
    probe.insert("traceparent", wire.get().unwrap().clone());
    get_ok(&client, address, "/public", probe.clone()).await;
    probe.append("TraceParent", HeaderValue::from_static(REMOTE));
    get_ok(&client, address, "/duplicate", probe.clone()).await;
    probe.insert("traceparent", HeaderValue::from_static("malformed"));
    get_ok(&client, address, "/malformed", probe).await;

    drop(client);
    upstream.stop().await;
    downstream.stop().await;
    let (sent, received) = tokio::task::spawn_blocking(move || (a.finish(0), b.finish(0)))
        .await
        .unwrap();
    let [client, root] = sent.as_slice() else {
        panic!("expected both A spans")
    };
    let [work, server, missing, public, duplicate, malformed] = received.as_slice() else {
        panic!("expected all B spans")
    };
    assert_eq!(
        [
            root.name.as_ref(),
            client.name.as_ref(),
            server.name.as_ref(),
            work.name.as_ref()
        ],
        ["ingress", "send", "receive", "work"]
    );
    assert_eq!(root.span_kind, SpanKind::Server);
    assert_eq!(client.span_kind, SpanKind::Client);
    assert_eq!(server.span_kind, SpanKind::Server);
    assert_eq!(work.span_kind, SpanKind::Internal);
    let trace = root.span_context.trace_id();
    assert_ne!(trace.to_string(), &REMOTE[3..35]);
    let mut ids = HashSet::new();
    let mut parent = SpanId::INVALID;
    for span in [root, client, server, work] {
        assert_eq!(span.span_context.trace_id(), trace);
        assert!(ids.insert(span.span_context.span_id()));
        assert_eq!(span.parent_span_id, parent);
        assert_eq!(span.parent_span_is_remote, span.name == "receive");
        parent = span.span_context.span_id();
    }
    assert_eq!(
        wire.get().unwrap(),
        &format!("00-{trace}-{}-01", client.span_context.span_id())
    );
    let mut traces = HashSet::from([trace]);
    for (span, name) in [
        (missing, "missing"),
        (public, "public"),
        (duplicate, "duplicate"),
        (malformed, "malformed"),
    ] {
        assert_eq!(span.name, name);
        assert_eq!(span.span_kind, SpanKind::Server);
        assert_eq!(span.parent_span_id, SpanId::INVALID);
        assert!(!span.parent_span_is_remote);
        assert!(traces.insert(span.span_context.trace_id()));
    }
}

#[test]
fn local_sampling_can_decline_a_sampled_remote_parent_without_losing_ids() {
    let peer = Peer::new("decline", Sampler::AlwaysOff, 1);
    dispatcher::with_default(&peer.dispatch, || {
        let span = info_span!(parent: None, "receive", otel.kind = "server", method = "GET");
        assert_eq!(
            select(&span, &stale_headers(), InboundPolicy::ContinueTrusted),
            InboundDisposition::Continued
        );
        let ids = span_ids(&span).unwrap();
        assert_eq!(ids.trace_id.to_string(), &REMOTE[3..35]);
        assert_ne!(ids.span_id.to_string(), &REMOTE[36..52]);
        assert_eq!(
            outgoing_traceparent(&span, Destination::Approved).unwrap(),
            Some(format!("00-{}-{}-00", ids.trace_id, ids.span_id))
        );
    });
    assert!(peer.finish(0).is_empty());
}

#[test]
fn span_attribute_limit_and_capture_loss_are_observable() {
    let peer = Peer::new("bounded", Sampler::AlwaysOn, 1);
    dispatcher::with_default(&peer.dispatch, || {
        for _ in 0..3 {
            info_span!(parent: None, "probe", method = "GET", extra = "fixed").in_scope(|| {});
        }
    });
    let spans = peer.finish(2);
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].dropped_attributes_count, 1);
}

#[test]
fn unavailable_instrumentation_clears_the_carrier_without_a_runtime() {
    let span = info_span!(parent: None, "unconfigured");
    let mut carrier = stale_headers();
    assert_eq!(span_ids(&span), Err(TraceError::Unavailable));
    assert_eq!(
        write_context(&mut carrier, &span, Destination::Approved),
        Err(TraceError::Unavailable)
    );
    assert!(carrier.is_empty());
}
