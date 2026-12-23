use std::{
    error::Error,
    future::poll_fn,
    io,
    net::SocketAddr,
    pin::pin,
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{Router, extract::State, http::StatusCode, routing::get};
use tokio::{
    net::TcpListener,
    sync::{Semaphore, oneshot},
};
use yetlet::{
    HostGroup,
    composition::StartStatus,
    health::{Admission, HealthRun, Readiness},
    web::{App, WebHandle, WebHost},
};

const LOOPBACK: &str = "127.0.0.1:0";

fn application<F>(work: impl Fn() -> F + Clone + Send + Sync + 'static) -> WebHost
where
    F: Future<Output = ()> + Send + 'static,
{
    let slot = Arc::new(Semaphore::new(1));
    App::new()
        .get("/work", move || async move {
            let Ok(_permit) = slot.try_acquire() else {
                return StatusCode::TOO_MANY_REQUESTS;
            };
            work().await;
            StatusCode::OK
        })
        .into_host()
        .with_address(LOOPBACK)
}

async fn ready(State((app, health)): State<(WebHandle, HealthRun)>) -> StatusCode {
    let admission = if app.is_admitting() {
        Admission::Open
    } else {
        Admission::Closed
    };
    if health
        .evaluate(admission, &[], Instant::now())
        .is_ok_and(|report| report.readiness == Readiness::Ready)
    {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    }
}

async fn serve(
    app: WebHost,
    until: impl AsyncFnOnce(SocketAddr, SocketAddr) -> io::Result<()>,
) -> Result<(), Box<dyn Error>> {
    let handle = app.handle();
    let mut hosts = HostGroup::new().with_host(app).build()?;
    let listener = TcpListener::bind(LOOPBACK).await?;
    let probe_addr = listener.local_addr()?;
    let routes = Router::new()
        .route("/ready", get(ready))
        .with_state((handle.clone(), HealthRun::new(&[])?));

    // A probe in the application group would stop admitting at the same time.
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
            tokio::select! {
                result = &mut drive => result,
                received = until(address, probe_addr) => {
                    signal = received;
                    stop.request_shutdown();
                    drive.await
                }
            }
        } else {
            // Finish rolling back a failed start.
            drive.await
        };
        let _ = close_probe.send(());
        result.map_err(|error| io::Error::other(error.to_string()))?;
        signal
    };
    let (app_result, probe_result) = tokio::join!(application, async { probe.await });
    app_result?;
    Ok(probe_result?)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let app = application(|| async {
        println!("Work admitted for 15 seconds");
        tokio::time::sleep(Duration::from_secs(15)).await;
    });
    serve(app, async |app, probe| {
        println!("Application http://{app}/work");
        println!("Private probe http://{probe}/ready");
        println!("Press Ctrl+C to drain");
        tokio::signal::ctrl_c().await
    })
    .await
}

#[cfg(test)]
mod tests;
