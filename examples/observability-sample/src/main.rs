mod metrics;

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

use axum::{Router, extract::State, http::StatusCode, routing::get};
use tokio::{
    net::TcpListener,
    sync::{Semaphore, oneshot},
};
use tracing_subscriber::{filter::LevelFilter, prelude::*};
use yetlet::{
    HostGroup,
    composition::{ReleaseCompletion, StartStatus},
    health::{Admission, DependencySpec, HealthRun, Readiness, Verdict},
    logging::{FieldPolicy, LogIdentity, Logging, RecordLimits, SinkLimits, SinkSpec},
    web::{App, WebHandle, WebHost},
};

use metrics::Metrics;

const LOOPBACK: &str = "127.0.0.1:0";
const BUDGET: Duration = Duration::from_secs(1);

#[derive(Clone)]
struct Sample {
    worker_up: Arc<AtomicBool>,
    metrics: Metrics,
}

impl Sample {
    fn application<F>(&self, work: impl Fn() -> F + Clone + Send + Sync + 'static) -> WebHost
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let slot = Arc::new(Semaphore::new(1));
        let sample = self.clone();
        App::new()
            .get("/work", move || async move {
                let metrics = &sample.metrics;
                if !sample.worker_up.load(Ordering::Relaxed) {
                    return metrics.response("unavailable", StatusCode::SERVICE_UNAVAILABLE);
                }
                let Ok(_permit) = slot.try_acquire() else {
                    return metrics.response("busy", StatusCode::TOO_MANY_REQUESTS);
                };
                let _active = metrics.begin();
                let start = Instant::now();
                work().await;
                metrics.completed(start.elapsed().as_secs_f64());
                metrics.response("ok", StatusCode::OK)
            })
            .into_host()
            .with_address(LOOPBACK)
    }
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
    app: WebHost,
    sample: Sample,
    until: impl AsyncFnOnce(SocketAddr, SocketAddr) -> io::Result<()>,
) -> Result<(), Box<dyn Error>> {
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

    // Keep probes available until the workload group finishes draining or rolling back.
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
                received = until(address, probe_addr) => {
                    signal = received;
                    stop.request_shutdown();
                    tracing::info!(target: "sample", event = "draining");
                    drive.await
                }
            }
        } else {
            drive.await
        };
        let _ = close_probe.send(());
        result.map_err(|_| io::Error::other("workload failed"))?;
        signal
    };
    let (app_result, probe_result) = tokio::join!(application, async { probe.await });
    app_result?;
    Ok(probe_result?)
}

async fn run(worker_up: bool) -> Result<(), Box<dyn Error>> {
    let sample = Sample {
        worker_up: Arc::new(AtomicBool::new(worker_up)),
        metrics: Metrics::new()?,
    };
    let app = sample.application(|| tokio::time::sleep(Duration::from_secs(5)));
    serve(app, sample, async |app, probe| {
        eprintln!("Application http://{app}/work");
        eprintln!("Private http://{probe} (/health/live, /health/ready, /metrics)");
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
    let policy = FieldPolicy {
        targets: &["sample"],
        events: &["started", "work", "draining", "metrics_update_failed"],
        fields: &["outcome"],
    };
    let stdout = SinkSpec::stdout(
        "stdout",
        SinkLimits {
            records: 64,
            bytes: 64 * 1024,
            operation_budget: BUDGET,
        },
    );
    let (mut owner, layer, status) =
        Logging::prepare(identity, RecordLimits::default(), policy, vec![stdout])?;
    // Both listeners run on this thread. Only this application scope captures events.
    let subscriber = tracing_subscriber::registry().with(layer.with_filter(LevelFilter::INFO));
    let _guard = tracing::subscriber::set_default(subscriber);
    let result = match owner.start_within(BUDGET) {
        Poll::Ready(Ok(())) => run(worker_up).await,
        Poll::Ready(Err(_)) | Poll::Pending => Err("logging unavailable".into()),
    };
    match owner.shutdown_within(BUDGET) {
        ReleaseCompletion::Released(Ok(())) => {
            let sink = status.sinks()[0];
            if sink.rejected > 0 || sink.failed > 0 || sink.discarded > 0 {
                eprintln!("Some best-effort log records were lost");
            }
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
