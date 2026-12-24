mod metrics;
mod traces;

use std::{
    error::Error,
    future::poll_fn,
    io,
    net::SocketAddr,
    pin::pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::Poll,
    time::{Duration, Instant, SystemTime},
};

use axum::{
    Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::get,
};
use tokio::{
    net::TcpListener,
    sync::{Semaphore, oneshot},
};
use tracing::{Instrument, Span};
use yetlet::{
    HostGroup,
    composition::{ReleaseCompletion, StartStatus},
    distributed_tracing::{Destination, InboundPolicy, outgoing_traceparent},
    health::{Admission, DependencySpec, HealthRun, Readiness, Verdict},
    logging::{FieldPolicy, LogIdentity, Logging, RecordLimits, SinkLimits, SinkSpec},
    web::{App, WebHandle, WebHost},
};

use metrics::Metrics;

const LOOPBACK: &str = "127.0.0.1:0";
const BUDGET: Duration = Duration::from_secs(1);

const LOG_POLICY: FieldPolicy = FieldPolicy {
    targets: &["sample"],
    events: &[
        "started",
        "work",
        #[cfg(feature = "otlp")]
        "send",
        "worker",
        "draining",
        "metrics_update_failed",
    ],
    fields: &["outcome", "trace_id", "span_id"],
};
const LOG_LIMITS: SinkLimits = SinkLimits {
    records: 64,
    bytes: 64 * 1024,
    operation_budget: BUDGET,
};

#[derive(Clone)]
struct Sample {
    worker_up: Arc<AtomicBool>,
    metrics: Metrics,
}

impl Sample {
    fn application(&self, worker: SocketAddr) -> Result<WebHost, reqwest::Error> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(7))
            .build()?;
        let slot = Arc::new(Semaphore::new(1));
        let sample = self.clone();
        Ok(App::new()
            .get("/work", move || async move {
                // Public ingress ignores all supplied headers, even valid parents.
                let root = traces::server("front", InboundPolicy::Restart, std::iter::empty());
                let metrics = &sample.metrics;
                let unavailable =
                    || metrics.response(&root, "unavailable", StatusCode::SERVICE_UNAVAILABLE);
                if !sample.worker_up.load(Ordering::Relaxed) {
                    return unavailable();
                }
                let Ok(_permit) = slot.try_acquire() else {
                    return metrics.response(&root, "busy", StatusCode::TOO_MANY_REQUESTS);
                };
                let _active = metrics.begin();
                let start = Instant::now();
                if !call_worker(&client, worker, &root).await {
                    return unavailable();
                }
                metrics.completed(start.elapsed().as_secs_f64());
                metrics.response(&root, "ok", StatusCode::OK)
            })
            .into_host()
            .with_address(LOOPBACK))
    }
}

async fn call_worker(client: &reqwest::Client, worker: SocketAddr, root: &Span) -> bool {
    // The only approved destination is our own bound listener. Start with clean headers.
    let mut request = client.get(format!("http://{worker}/execute"));
    let child = if root.is_disabled() {
        Span::none()
    } else {
        tracing::info_span!(target: "sample", parent: root, "send", otel.kind = "client")
    };
    if let Ok(Some(value)) = outgoing_traceparent(&child, Destination::Approved) {
        request = request.header("traceparent", value);
        #[cfg(feature = "otlp")]
        if let Ok(ids) = yetlet::distributed_tracing::span_ids(&child) {
            tracing::info!(target: "sample", parent: child.id(), event = "send",
                trace_id = ids.trace_id.to_string(), span_id = ids.span_id.to_string());
        }
    }
    request
        .send()
        .instrument(child)
        .await
        .is_ok_and(|r| r.status() == StatusCode::OK)
}

fn worker_routes<F>(work: impl Fn() -> F + Clone + Send + Sync + 'static) -> Router
where
    F: Future<Output = ()> + Send + 'static,
{
    let slot = Arc::new(Semaphore::new(1));
    Router::new().route(
        "/execute",
        get(move |headers: HeaderMap| async move {
            let Ok(_permit) = slot.try_acquire() else {
                return StatusCode::SERVICE_UNAVAILABLE;
            };
            // This demo trusts callers of its dedicated local listener. Loopback is not authentication.
            let values = headers.get_all("traceparent").iter().map(|v| v.as_bytes());
            let span = traces::server("worker", InboundPolicy::ContinueTrusted, values);
            if tokio::time::timeout(Duration::from_secs(6), work().instrument(span.clone()))
                .await
                .is_err()
            {
                return StatusCode::SERVICE_UNAVAILABLE;
            }
            tracing::info!(target: "sample", parent: span.id(), event = "worker");
            StatusCode::OK
        }),
    )
}

#[derive(Clone)]
struct Probes {
    app: WebHandle,
    sample: Sample,
    health: HealthRun,
}

async fn ready(State(probes): State<Probes>) -> StatusCode {
    // Checking this simulated worker costs one atomic read and no work permit.
    let verdict = if probes.sample.worker_up.load(Ordering::Relaxed) {
        Verdict::Healthy
    } else {
        Verdict::Unhealthy
    };
    let Ok(sample) = probes.health.observed("worker", verdict, Instant::now()) else {
        return StatusCode::SERVICE_UNAVAILABLE;
    };
    let admission = if probes.app.is_admitting() {
        Admission::Open
    } else {
        Admission::Closed
    };
    if probes
        .health
        .evaluate(admission, &[sample], Instant::now())
        .is_ok_and(|report| report.readiness == Readiness::Ready)
    {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    }
}

async fn serve(
    worker_routes: Router,
    sample: Sample,
    until: impl AsyncFnOnce(SocketAddr, SocketAddr, SocketAddr) -> io::Result<()>,
) -> Result<(), Box<dyn Error>> {
    let worker = TcpListener::bind(LOOPBACK).await?;
    let worker_addr = worker.local_addr()?;
    let app = sample.application(worker_addr)?;
    let handle = app.handle();
    let mut hosts = HostGroup::new().with_host(app).build()?;
    let listener = TcpListener::bind(LOOPBACK).await?;
    let probe_addr = listener.local_addr()?;
    let routes = Router::new()
        .route("/health/live", get(async || StatusCode::OK))
        .route("/health/ready", get(ready))
        .route(
            "/metrics",
            get(async |State(p): State<Probes>| p.sample.metrics.scrape()),
        )
        .with_state(Probes {
            app: handle.clone(),
            sample,
            health: HealthRun::new(&[DependencySpec::required("worker", 1_000)])?,
        });

    // Keep both listeners available through Web Host drain or rollback.
    let (close_worker, finished) = oneshot::channel::<()>();
    let worker = axum::serve(worker, worker_routes).with_graceful_shutdown(async {
        let _ = finished.await;
    });
    let (close_probe, drained) = oneshot::channel::<()>();
    let probe = axum::serve(listener, routes).with_graceful_shutdown(async {
        let _ = drained.await;
    });
    let application = async {
        let started = poll_fn(|cx| hosts.poll_start(cx)).await;
        let stop = hosts.shutdown_handle();
        let mut drive = pin!(hosts.run_async());
        let mut signal = Ok(());
        let result = if started == StartStatus::Running {
            let address = handle.local_addr().expect("bound Web Host");
            tracing::info!(target: "sample", event = "started");
            tokio::select! {
                result = &mut drive => result,
                received = until(address, probe_addr, worker_addr) => {
                    signal = received;
                    stop.request_shutdown();
                    tracing::info!(target: "sample", event = "draining");
                    drive.await
                }
            }
        } else {
            drive.await
        };
        let _ = close_worker.send(());
        let _ = close_probe.send(());
        result.map_err(|_| io::Error::other("workload failed"))?;
        signal
    };
    let (app_result, probe_result, worker_result) =
        tokio::join!(application, async { probe.await }, async { worker.await });
    app_result?;
    probe_result?;
    Ok(worker_result?)
}

async fn run(worker_up: bool) -> Result<(), Box<dyn Error>> {
    let sample = Sample {
        worker_up: Arc::new(AtomicBool::new(worker_up)),
        metrics: Metrics::new()?,
    };
    let worker = worker_routes(|| tokio::time::sleep(Duration::from_secs(5)));
    serve(worker, sample, async |app, probe, worker| {
        eprintln!("Application http://{app}/work");
        eprintln!("Private http://{probe} (/health/live, /health/ready, /metrics)");
        eprintln!("Worker http://{worker}/execute");
        eprintln!("Press Ctrl+C to drain");
        tokio::signal::ctrl_c().await
    })
    .await
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let worker_up = match (args.next(), args.next()) {
        (None, None) => true,
        (Some(arg), None) if arg == "--dependency-down" => false,
        _ => return Err("usage: yetlet-observability-sample [--dependency-down]".into()),
    };
    let started = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?;
    let run_id = format!("{}-{}", std::process::id(), started.as_nanos());
    let identity = LogIdentity::new(env!("CARGO_PKG_NAME"), "local", &run_id)?;
    let stdout = SinkSpec::stdout("stdout", LOG_LIMITS);
    let (mut owner, layer, status) =
        Logging::prepare(identity, RecordLimits::default(), LOG_POLICY, vec![stdout])?;
    #[cfg(not(feature = "otlp"))]
    let provider = traces::provider().build();
    #[cfg(feature = "otlp")]
    let provider = tokio::task::spawn_blocking(traces::local_otlp).await??;
    // All listeners run on this thread. Scope both layers through the last handler.
    let guard = tracing::subscriber::set_default(traces::subscriber(&provider, layer));
    let result = match owner.start_within(BUDGET) {
        Poll::Ready(Ok(())) => run(worker_up).await,
        Poll::Ready(Err(_)) | Poll::Pending => Err("logging unavailable".into()),
    };
    drop(guard);
    #[cfg(not(feature = "otlp"))]
    let trace_result = traces::finish(provider);
    #[cfg(feature = "otlp")]
    let trace_result = tokio::task::spawn_blocking(move || traces::finish(provider))
        .await
        .unwrap_or_else(|_| Err(io::Error::other("trace cleanup task failed")));
    match owner.shutdown_within(BUDGET) {
        ReleaseCompletion::Released(Ok(())) => {
            let sink = status.sinks()[0];
            if sink.rejected > 0 || sink.failed > 0 || sink.discarded > 0 {
                eprintln!("Some best-effort log records were lost");
            }
            trace_result?;
            result
        }
        ReleaseCompletion::Released(Err(_)) => Err("logging shutdown failed".into()),
        ReleaseCompletion::Pending => {
            // Native stdout writes cannot be cancelled. Retain ownership until process exit.
            eprintln!("Logging shutdown incomplete");
            std::process::exit(1)
        }
    }
}

#[cfg(test)]
mod tests;
