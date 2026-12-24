use std::{
    io,
    process::ExitCode,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use yetlet_production_starter::{config, observability::Metrics, store::Store, web};

fn shutdown_signal(
    readiness: Arc<AtomicBool>,
    store: Store,
) -> io::Result<impl Future<Output = ()>> {
    // Register before bind so an early terminal interrupt is handled too.
    #[cfg(unix)]
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    #[cfg(unix)]
    let mut interrupt = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?;
    #[cfg(windows)]
    let mut interrupt = tokio::signal::windows::ctrl_c()?;
    #[cfg(windows)]
    let mut ctrl_break = tokio::signal::windows::ctrl_break()?;
    Ok(async move {
        #[cfg(unix)]
        tokio::select! { _ = terminate.recv() => {}, _ = interrupt.recv() => {} }
        #[cfg(windows)]
        tokio::select! { _ = interrupt.recv() => {}, _ = ctrl_break.recv() => {} }
        #[cfg(not(any(unix, windows)))]
        std::future::pending::<()>().await;
        readiness.store(false, Ordering::SeqCst);
        store.close();
        tracing::info!(event = "shutdown_requested");
    })
}

async fn run() -> Result<(), &'static str> {
    let settings = config::load().map_err(|_| "configuration_invalid")?;
    #[cfg(not(feature = "sdk-logging"))]
    {
        tracing_subscriber::fmt()
            .json()
            .with_target(false)
            .with_max_level(settings.logging.level.filter())
            .try_init()
            .map_err(|_| "logging_unavailable")?;
        serve(settings).await
    }
    #[cfg(feature = "sdk-logging")]
    {
        use std::{
            task::Poll,
            time::{Duration, SystemTime},
        };
        use tracing_subscriber::prelude::*;
        use yetlet::{
            composition::ReleaseCompletion,
            logging::{FieldPolicy, LogIdentity, Logging, RecordLimits, SinkLimits, SinkSpec},
        };

        const BUDGET: Duration = Duration::from_secs(1);
        let started = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(|_| "logging_unavailable")?;
        let run = format!("{}-{}", std::process::id(), started.as_nanos());
        let identity = LogIdentity::new(env!("CARGO_PKG_NAME"), "local", &run)
            .map_err(|_| "logging_unavailable")?;
        let policy = FieldPolicy {
            targets: &[
                "yetlet_production_starter",
                "yetlet_production_starter::web",
                "yetlet_production_starter::store",
            ],
            events: &[
                "started",
                "shutdown_requested",
                "shutdown_incomplete",
                "stopped",
                "http_request",
                "http_admission_rejected",
                "readiness_checked",
                #[cfg(feature = "sdk-metrics")]
                "metrics_update_failed",
                "sql_finished",
            ],
            fields: &[
                "request_id",
                "method",
                "status",
                "duration_ms",
                "reason",
                "ready",
                "outcome",
            ],
        };
        let stdout = SinkSpec::stdout(
            "stdout",
            SinkLimits {
                records: 1024,
                bytes: 1 << 20,
                operation_budget: BUDGET,
            },
        );
        let (mut owner, layer, _status) =
            Logging::prepare(identity, RecordLimits::default(), policy, vec![stdout])
                .map_err(|_| "logging_unavailable")?;
        tracing_subscriber::registry()
            .with(layer.with_filter(settings.logging.level.filter()))
            .try_init()
            .map_err(|_| "logging_unavailable")?;

        // Retain the same owner through partial startup and early service errors.
        let result = match owner.start_within(BUDGET) {
            Poll::Ready(Ok(())) => serve(settings).await,
            Poll::Ready(Err(_)) | Poll::Pending => Err("logging_unavailable"),
        };
        match owner.shutdown_within(BUDGET) {
            ReleaseCompletion::Released(Ok(())) => result,
            ReleaseCompletion::Released(Err(_)) => Err("logging_shutdown_failed"),
            ReleaseCompletion::Pending => {
                // A blocked stdout write cannot be cancelled. Terminate uncleanly
                // with the owner still held instead of claiming a completed flush.
                eprintln!("starter failed: logging_shutdown_incomplete");
                std::process::exit(1);
            }
        }
    }
}

async fn serve(settings: config::Settings) -> Result<(), &'static str> {
    let address = settings.address().map_err(|_| "configuration_invalid")?;
    let mut store = Store::open(settings.database_path()).map_err(|_| "database_unavailable")?;
    if settings.metrics.enabled {
        let metrics = Metrics::new().map_err(|_| "metrics_unavailable")?;
        store = store.with_metrics(Arc::new(metrics));
    }
    let readiness = Arc::new(AtomicBool::new(false));
    let shutdown =
        shutdown_signal(readiness.clone(), store.clone()).map_err(|_| "signals_unavailable")?;
    let (shutdown_started, shutdown_received) = tokio::sync::oneshot::channel();
    let shutdown = async move {
        shutdown.await;
        let _ = shutdown_started.send(());
    };
    let router = web::app(store.clone(), settings.service.api_token, readiness.clone())?;
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .map_err(|_| "listener_unavailable")?;
    readiness.store(true, Ordering::SeqCst);
    tracing::info!(event = "started", address = %address);
    let server = async {
        let result = axum::serve(listener, router)
            .with_graceful_shutdown(shutdown)
            .await;
        readiness.store(false, Ordering::SeqCst);
        store.drain().await;
        result.map_err(|_| "server_unavailable")
    };
    tokio::pin!(server);
    tokio::select! {
        result = &mut server => result?,
        _ = shutdown_received => {
            if let Ok(result) = tokio::time::timeout(
                std::time::Duration::from_secs(10), &mut server,
            ).await {
                result?;
            } else {
                // Tokio cannot cancel started blocking SQL. Do not report a
                // clean stop or let Runtime::drop wait without a bound.
                tracing::error!(event = "shutdown_incomplete");
                std::process::exit(1);
            }
        }
    }
    tracing::info!(event = "stopped");
    Ok(())
}
#[tokio::main]
async fn main() -> ExitCode {
    #[cfg(feature = "intake-configuration")]
    {
        let mut args = std::env::args_os().skip(1);
        if let Some(verb) = args.next() {
            if verb == "intake" {
                let args: Result<Vec<_>, _> = args.map(|arg| arg.into_string()).collect();
                let result = args
                    .map_err(|_| "invalid intake command".to_owned())
                    .and_then(|args| {
                        let settings =
                            config::load().map_err(|_| "configuration_invalid".to_owned())?;
                        yetlet_production_starter::intake_configuration::command(
                            &settings.database_path(),
                            &args,
                        )
                        .map_err(|error| error.to_string())
                    });
                return match result {
                    Ok(output) => {
                        use std::io::Write;
                        if writeln!(io::stdout().lock(), "{output}").is_ok() {
                            ExitCode::SUCCESS
                        } else {
                            eprintln!(
                                "starter intake: output unavailable; inspect show and audit before retry"
                            );
                            ExitCode::FAILURE
                        }
                    }
                    Err(error) => {
                        eprintln!("starter intake: {error}");
                        ExitCode::FAILURE
                    }
                };
            }
            eprintln!("starter failed: invalid command");
            return ExitCode::FAILURE;
        }
    }
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(category) => {
            eprintln!("starter failed: {category}");
            ExitCode::FAILURE
        }
    }
}
