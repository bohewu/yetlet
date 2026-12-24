use super::*;
use axum::{
    extract::Request,
    middleware::{Next, from_fn},
};
use opentelemetry::trace::{SpanId, SpanKind};
use opentelemetry_sdk::{
    error::OTelSdkResult,
    trace::{SpanData, SpanExporter},
};
use reqwest::Client;
use std::sync::{
    OnceLock,
    mpsc::{SyncSender, sync_channel},
};
use tokio::{sync::Notify, time::timeout};
use yetlet::logging::{LogSink, WriteOutcome};

#[tokio::test]
async fn loopback_work_health_metrics_and_drain() {
    let worker_up = Arc::new(AtomicBool::new(true));
    let sample = Sample {
        worker_up: worker_up.clone(),
        metrics: Metrics::new().unwrap(),
    };
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let worker = worker_routes({
        let entered = entered.clone();
        let release = release.clone();
        move || {
            let release = release.clone();
            entered.notify_one();
            async move { release.notified().await }
        }
    });
    let (bound, addresses) = oneshot::channel();
    let (stop, stopping) = oneshot::channel();
    let server = serve(worker, sample, async move |app, probe, worker| {
        bound.send((app, probe, worker)).unwrap();
        stopping.await.map_err(io::Error::other)
    });
    let requests = async {
        let (app, probe, worker) = addresses.await.unwrap();
        assert_ne!(worker, app);
        assert_ne!(worker, probe);
        assert!(worker.ip().is_loopback());
        assert_ne!(app, probe);
        assert!(app.ip().is_loopback() && probe.ip().is_loopback());
        let client = Client::builder()
            .no_proxy()
            .pool_max_idle_per_host(0)
            .build()
            .unwrap();
        let get = async |address: SocketAddr, path: &str| {
            client
                .get(format!("http://{address}{path}"))
                .send()
                .await
                .unwrap()
                .status()
        };
        let scrape = async || {
            let response = client
                .get(format!("http://{probe}/metrics"))
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()["cache-control"], "no-store");
            assert_eq!(
                response.headers()["content-type"],
                "text/plain; version=0.0.4; charset=utf-8"
            );
            let body = response.text().await.unwrap();
            assert!(body.len() <= 4096 && !body.contains("private_input"));
            body
        };

        for path in ["/health/live", "/health/ready", "/metrics"] {
            assert_eq!(get(app, path).await, StatusCode::NOT_FOUND);
            assert_eq!(get(worker, path).await, StatusCode::NOT_FOUND);
        }
        assert_eq!(get(probe, "/work").await, StatusCode::NOT_FOUND);
        assert_eq!(get(worker, "/work").await, StatusCode::NOT_FOUND);
        assert_eq!(get(app, "/execute").await, StatusCode::NOT_FOUND);
        assert_eq!(get(probe, "/execute").await, StatusCode::NOT_FOUND);
        assert_eq!(get(probe, "/health/ready").await, StatusCode::OK);
        assert!(scrape().await.contains("sample_work_active 0\n"));

        worker_up.store(false, Ordering::Relaxed);
        assert_eq!(
            get(app, "/work?key=private_input").await,
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(
            get(probe, "/health/ready").await,
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(get(probe, "/health/live").await, StatusCode::OK);
        worker_up.store(true, Ordering::Relaxed);
        assert_eq!(get(probe, "/health/ready").await, StatusCode::OK);
        release.notify_one();
        assert_eq!(get(app, "/work").await, StatusCode::OK);
        entered.notified().await;
        let body = scrape().await;
        assert!(body.contains("sample_work_total{outcome=\"ok\"} 1\n"));
        assert!(body.contains("sample_work_total{outcome=\"unavailable\"} 1\n"));
        assert!(body.contains("sample_work_duration_seconds_count 1\n"));
        assert!(body.contains("sample_work_active 0\n"));

        let mut held = pin!(get(app, "/work"));
        tokio::select! {
            result = &mut held => panic!("work completed before release: {result}"),
            () = async {
                entered.notified().await;
                assert_eq!(get(app, "/work").await, StatusCode::TOO_MANY_REQUESTS);
                assert_eq!(get(probe, "/health/ready").await, StatusCode::OK);
                stop.send(()).unwrap();
                while get(probe, "/health/ready").await == StatusCode::OK {
                    tokio::task::yield_now().await;
                }
                assert_eq!(get(probe, "/health/ready").await, StatusCode::SERVICE_UNAVAILABLE);
                assert_eq!(get(probe, "/health/live").await, StatusCode::OK);
                let body = scrape().await;
                assert!(body.contains("sample_work_total{outcome=\"busy\"} 1\n"));
                assert!(body.contains("sample_work_active 1\n"));
            } => {}
        }
        release.notify_one();
        assert_eq!(held.await, StatusCode::OK);
        [app, probe, worker]
    };
    let (result, addresses) = timeout(Duration::from_secs(10), async {
        tokio::join!(server, requests)
    })
    .await
    .expect("loopback run timed out");
    result.unwrap();
    for address in addresses {
        let _listener = TcpListener::bind(address).await.unwrap();
    }
}

#[tokio::test]
async fn signal_error_still_closes_all_listeners() {
    let sample = Sample {
        worker_up: Arc::new(AtomicBool::new(true)),
        metrics: Metrics::new().unwrap(),
    };
    let mut addresses = None;
    let server = serve(
        worker_routes(|| async {}),
        sample,
        async |app, probe, worker| {
            addresses = Some([app, probe, worker]);
            Err(io::Error::other("signal unavailable"))
        },
    );
    let error = timeout(Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(error.to_string(), "signal unavailable");
    for address in addresses.unwrap() {
        let _listener = TcpListener::bind(address).await.unwrap();
    }
}

#[derive(Debug)]
struct Spans(SyncSender<SpanData>);

impl SpanExporter for Spans {
    async fn export(&self, batch: Vec<SpanData>) -> OTelSdkResult {
        for span in batch {
            self.0.try_send(span).unwrap();
        }
        Ok(())
    }
}

struct Logs(SyncSender<String>);

impl LogSink for Logs {
    fn write(&mut self, line: &[u8], _: Duration) -> WriteOutcome {
        self.0
            .try_send(String::from_utf8(line.to_vec()).unwrap())
            .unwrap();
        WriteOutcome::Delivered
    }
}

#[tokio::test]
async fn public_restart_and_trusted_worker_correlate_logs_over_http() {
    const REMOTE: &str = "00-0123456789abcdef0123456789abcdef-1234567890abcdef-01";
    let (spans, captured) = sync_channel(3);
    let provider = traces::provider()
        .with_simple_exporter(Spans(spans))
        .build();
    let (logs, records) = sync_channel(5);
    let (mut owner, layer, _) = Logging::prepare(
        LogIdentity::new("sample", "local", "test").unwrap(),
        RecordLimits::default(),
        LOG_POLICY,
        vec![SinkSpec::custom("test", LOG_LIMITS, Logs(logs))],
    )
    .unwrap();
    assert!(matches!(owner.start_within(BUDGET), Poll::Ready(Ok(()))));
    let guard = tracing::subscriber::set_default(traces::subscriber(&provider, layer));

    let wire = Arc::new(OnceLock::new());
    let received = wire.clone();
    let worker = worker_routes(|| async {}).layer(from_fn(move |req: Request, next: Next| {
        let received = received.clone();
        async move {
            assert_eq!(req.uri(), "/execute");
            let headers = req.headers();
            for key in ["tracestate", "baggage", "x-private"] {
                assert!(!headers.contains_key(key));
            }
            assert_eq!(headers.get_all("traceparent").iter().count(), 1);
            received.set(headers["traceparent"].clone()).unwrap();
            next.run(req).await
        }
    }));
    let sample = Sample {
        worker_up: Arc::new(AtomicBool::new(true)),
        metrics: Metrics::new().unwrap(),
    };
    let mut addresses = None;
    let run = serve(worker, sample, async |app, probe, worker| {
        addresses = Some([app, probe, worker]);
        let client = Client::builder().no_proxy().build().unwrap();
        let response = client
            .get(format!("http://{app}/work?q=private_input"))
            .header("traceparent", REMOTE)
            .header("tracestate", "vendor=private_input")
            .header("baggage", "secret=private_input")
            .header("x-private", "private_input")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(!response.headers().contains_key("traceparent"));
        assert!(response.text().await.unwrap().is_empty());
        Ok(())
    });
    timeout(Duration::from_secs(5), run).await.unwrap().unwrap();
    drop(guard);
    traces::finish(provider).unwrap();
    assert!(matches!(
        owner.shutdown_within(BUDGET),
        ReleaseCompletion::Released(Ok(()))
    ));
    for address in addresses.unwrap() {
        let _listener = TcpListener::bind(address).await.unwrap();
    }

    let spans = captured.try_iter().collect::<Vec<_>>();
    let [worker, client, front] = spans.as_slice() else {
        panic!("expected three spans")
    };
    let trace = front.span_context.trace_id();
    assert_ne!(trace.to_string(), &REMOTE[3..35]);
    let mut parent = SpanId::INVALID;
    let mut ids = std::collections::HashSet::new();
    for (span, name, kind) in [
        (front, "front", SpanKind::Server),
        (client, "send", SpanKind::Client),
        (worker, "worker", SpanKind::Server),
    ] {
        assert_eq!(span.name, name);
        assert_eq!(span.span_kind, kind);
        assert_eq!(span.span_context.trace_id(), trace);
        assert!(ids.insert(span.span_context.span_id()));
        assert_eq!(span.parent_span_id, parent);
        assert_eq!(span.parent_span_is_remote, name == "worker");
        assert!(span.events.is_empty() && span.links.is_empty());
        assert!(
            span.attributes
                .iter()
                .all(|kv| matches!(kv.key.as_str(), "trace_id" | "span_id"))
        );
        parent = span.span_context.span_id();
    }
    assert_eq!(
        wire.get().unwrap(),
        &format!("00-{trace}-{}-01", client.span_context.span_id())
    );
    let lines = records.try_iter().collect::<Vec<_>>();
    assert!(
        lines
            .iter()
            .all(|line| !line.contains("private_input") && !line.contains(&REMOTE[3..35]))
    );
    for (event, span) in [
        ("worker", worker),
        ("work", front),
        #[cfg(feature = "otlp")]
        ("send", client),
    ] {
        let record = lines
            .iter()
            .find(|line| line.contains(&format!(r#""event":"{event}""#)))
            .unwrap();
        assert!(record.contains(&format!(r#""trace_id":"{trace}""#)));
        assert!(record.contains(&format!(r#""span_id":"{}""#, span.span_context.span_id())));
    }
}
