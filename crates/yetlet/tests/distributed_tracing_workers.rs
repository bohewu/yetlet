#![cfg(all(
    feature = "distributed-tracing",
    feature = "logging",
    feature = "request-id",
    not(target_arch = "wasm32")
))]

use axum::{
    Extension,
    body::Body,
    http::{HeaderMap, Request, StatusCode},
    response::Response,
};
use opentelemetry::trace::{TraceContextExt, TracerProvider};
use opentelemetry_sdk::trace::{Sampler, SdkTracerProvider};
use serde_json::Value;
use std::{
    sync::{Arc, Mutex, mpsc},
    task::Poll,
    time::Duration,
};
use tokio::{sync::oneshot, task, time::timeout};
use tower::ServiceExt;
use tracing::{
    Dispatch, Instrument, Span, dispatcher, field::Empty, info, info_span,
    instrument::WithSubscriber,
};
use tracing_opentelemetry::OpenTelemetrySpanExt;
use tracing_subscriber::{filter::filter_fn, prelude::*};
use yetlet::{
    composition::ReleaseCompletion,
    distributed_tracing::{
        InboundDisposition, InboundPolicy, SpanIds, TraceError, apply_inbound, span_ids,
    },
    logging::{
        FieldPolicy, LogIdentity, LogSink, Logging, RecordLimits, SinkLimits, SinkSpec,
        WriteOutcome,
    },
    request_id::{HEADER, RequestId, RequestIds},
    web::App,
};

const WAIT: Duration = Duration::from_secs(5);
const REMOTE: &str = "00-1234567890abcdef1234567890abcdef-0123456789abcdef-01";

struct Capture {
    lines: mpsc::SyncSender<Value>,
    resume: Option<mpsc::Receiver<()>>,
}

impl LogSink for Capture {
    fn write(&mut self, line: &[u8], budget: Duration) -> WriteOutcome {
        let text = std::str::from_utf8(line).unwrap();
        assert!(!text.contains("PRIVATE") && !text.contains(REMOTE));
        self.lines
            .try_send(serde_json::from_str(text).unwrap())
            .unwrap();
        // Keep the first write outside the queue lock during later admissions.
        // Delivery is best effort and rejects concurrent lock contention.
        if let Some(resume) = self.resume.take() {
            resume.recv_timeout(budget).unwrap();
        }
        WriteOutcome::Delivered
    }
}

fn record_ids(span: &Span) -> SpanIds {
    let ids = span_ids(span).unwrap();
    let cx = span.context();
    assert_eq!(ids.trace_id, cx.span().span_context().trace_id());
    assert_eq!(ids.span_id, cx.span().span_context().span_id());
    span.record("trace_id", ids.trace_id.to_string().as_str());
    span.record("span_id", ids.span_id.to_string().as_str());
    ids
}

// The one-shot handler runs the supplied future inside a real local RequestIds boundary.
async fn request(ids: RequestIds, work: impl Future<Output = ()> + Send + 'static) -> Response {
    let work = Arc::new(Mutex::new(Some(work)));
    let app = App::new().get("/", move |Extension(id): Extension<RequestId>, headers: HeaderMap| {
        let work = work.lock().unwrap().take().unwrap();
        async move {
            let root = info_span!(target: "service", parent: None, "request", request_id = id.0,
                trace_id = Empty, span_id = Empty);
            let values = headers.get_all("traceparent").iter().map(|v| v.as_bytes());
            match apply_inbound(&root, InboundPolicy::Restart, values) {
                Ok(InboundDisposition::Ignored) => {
                    record_ids(&root);
                    work.instrument(root.clone()).await;
                    info!(target: "service", parent: &root, event = "response");
                }
                Err(TraceError::Unavailable) => {
                    work.await;
                    info!(target: "service", parent: None, event = "response", request_id = id.0);
                }
                other => panic!("unexpected parent selection: {other:?}"),
            }
            StatusCode::NO_CONTENT
        }
    });
    let incoming = Request::builder()
        .header(HEADER, "PRIVATE")
        .header("traceparent", REMOTE)
        .header("baggage", "PRIVATE")
        .body(Body::empty())
        .unwrap();
    ids.global(app).oneshot(incoming).await.unwrap()
}

#[tokio::test]
async fn worker_outlives_caller_without_losing_or_leaking_correlation() {
    let (lines, records) = mpsc::sync_channel(8);
    let (resume, gate) = mpsc::channel();
    let (mut owner, logging, status) = Logging::prepare(
        LogIdentity::new("app", "local", "run").unwrap(),
        RecordLimits::default(),
        FieldPolicy {
            targets: &["service"],
            events: &["task", "response", "completed", "unavailable", "unrelated"],
            fields: &["request_id", "trace_id", "span_id"],
        },
        vec![SinkSpec::custom(
            "memory",
            SinkLimits {
                records: 8,
                bytes: 8192,
                operation_budget: WAIT,
            },
            Capture {
                lines,
                resume: Some(gate),
            },
        )],
    )
    .unwrap();
    assert_eq!(owner.start_within(WAIT), Poll::Ready(Ok(())));
    let provider = SdkTracerProvider::builder()
        .with_sampler(Sampler::AlwaysOff)
        .build();
    let bridge = tracing_opentelemetry::layer()
        .with_tracer(provider.tracer("service"))
        .with_location(false)
        .with_threads(false)
        .with_filter(filter_fn(|m| {
            m.target() == "service" && m.name() != "filtered"
        }));
    let dispatch = Dispatch::new(tracing_subscriber::registry().with(logging).with(bridge));
    let ids = RequestIds::new();
    let (started, running) = oneshot::channel();
    let (release, proceed) = mpsc::channel();
    let (join_tx, join_rx) = oneshot::channel();
    let (reply, result) = oneshot::channel();

    let first = request(ids.clone(), async move {
        let selected = Span::current();
        let captured = dispatcher::get_default(Clone::clone);
        let task = task::spawn(
            async move {
                task::yield_now().await;
                let parent = Span::current();
                let root_ids = span_ids(&parent).unwrap();
                info!(target: "service", event = "task");
                let captured = dispatcher::get_default(Clone::clone);
                task::spawn_blocking(move || {
                    assert!(Span::current().is_none());
                    dispatcher::with_default(&captured, || {
                        let worker = info_span!(target: "service", parent: &parent, "worker",
                        trace_id = Empty, span_id = Empty);
                        let worker_ids = record_ids(&worker);
                        worker.in_scope(|| {
                            started.send((root_ids, worker_ids)).unwrap();
                            proceed.recv_timeout(WAIT).unwrap();
                            assert_eq!(span_ids(&Span::current()), Ok(worker_ids));
                            info!(target: "service", event = "completed");
                            assert!(reply.send(()).is_err(), "caller still waiting");
                        });
                    });
                    assert!(Span::current().is_none());
                })
                .await
                .unwrap();
            }
            .instrument(selected)
            .with_subscriber(captured),
        );
        join_tx.send(task).unwrap();
        result.await.unwrap();
    })
    .with_subscriber(dispatch.clone());
    let mut caller = Box::pin(first);
    let (root, worker) = tokio::select! {
        _ = &mut caller => panic!("response before worker release"),
        started = timeout(WAIT, running) => started.unwrap().unwrap(),
    };
    assert_eq!(worker.trace_id, root.trace_id);
    assert_ne!(worker.span_id, root.span_id);
    let task_record = records.recv_timeout(WAIT).unwrap();
    assert!(Span::current().is_none());

    // A second root finishes while the first caller and its worker are live.
    let (send, receive) = oneshot::channel();
    let second = request(ids.clone(), async move {
        send.send(span_ids(&Span::current()).unwrap()).unwrap();
        let filtered = info_span!(target: "service", "filtered");
        let unbridged = tracing::subscriber::with_default(
            tracing_subscriber::registry(),
            || info_span!(target: "service", parent: None, "unbridged"),
        );
        for span in [filtered, unbridged, Span::none()] {
            assert_eq!(span_ids(&span), Err(TraceError::Unavailable));
            // The live parent has valid IDs. Explicitly detach these diagnostics.
            info!(target: "service", parent: None, event = "unavailable");
        }
    })
    .with_subscriber(dispatch.clone())
    .await;
    assert_eq!(second.status(), StatusCode::NO_CONTENT);
    assert_eq!(second.headers()[HEADER], "2");
    let other = receive.await.unwrap();
    assert_ne!(root.trace_id, other.trace_id);
    drop(caller);
    release.send(()).unwrap();
    timeout(WAIT, join_rx.await.unwrap())
        .await
        .unwrap()
        .unwrap();
    assert!(Span::current().is_none());
    dispatcher::with_default(&dispatch, || {
        assert!(Span::current().is_none());
        info!(target: "service", event = "unrelated");
    });
    let disabled = request(ids, async {
        assert!(Span::current().is_none());
    })
    .with_subscriber(Dispatch::none())
    .await;
    assert_eq!(disabled.status(), second.status());
    assert_eq!(disabled.headers()[HEADER], "3");

    drop(dispatch);
    provider.shutdown_with_timeout(WAIT).unwrap();
    resume.send(()).unwrap();
    assert_eq!(
        owner.shutdown_within(WAIT),
        ReleaseCompletion::Released(Ok(()))
    );
    assert_eq!(status.sinks()[0].delivered, 7);
    let check = |record: Value, event: &str, request: u64, ids: SpanIds| {
        assert_eq!(record["event"], event);
        assert_eq!(record["request_id"], request);
        assert_eq!(record["trace_id"], ids.trace_id.to_string());
        assert_eq!(record["span_id"], ids.span_id.to_string());
    };
    check(task_record, "task", 1, root);
    let uncorrelated = |event: &str| {
        let record = records.try_recv().unwrap();
        assert_eq!(record["event"], event);
        for key in ["request_id", "trace_id", "span_id"] {
            assert!(record.get(key).is_none());
        }
    };
    for _ in 0..3 {
        uncorrelated("unavailable");
    }
    check(records.try_recv().unwrap(), "response", 2, other);
    check(records.try_recv().unwrap(), "completed", 1, worker);
    uncorrelated("unrelated");
}
