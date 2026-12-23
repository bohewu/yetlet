use super::*;
use reqwest::Client;
use tokio::{sync::Notify, time::timeout};

#[tokio::test]
async fn loopback_work_health_metrics_and_drain() {
    let worker_up = Arc::new(AtomicBool::new(true));
    let sample = Sample {
        worker_up: worker_up.clone(),
        metrics: Metrics::new().unwrap(),
    };
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let app = sample.application({
        let entered = entered.clone();
        let release = release.clone();
        move || {
            let release = release.clone();
            entered.notify_one();
            async move { release.notified().await }
        }
    });
    let handle = app.handle();
    let (bound, addresses) = oneshot::channel();
    let (stop, stopping) = oneshot::channel();
    let server = serve(app, sample, async move |app, probe| {
        bound.send((app, probe)).unwrap();
        stopping.await.map_err(io::Error::other)
    });
    let requests = async {
        let (app, probe) = addresses.await.unwrap();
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
        }
        assert_eq!(get(probe, "/work").await, StatusCode::NOT_FOUND);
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
                while handle.is_admitting() {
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
        [app, probe]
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
async fn signal_error_still_closes_both_listeners() {
    let sample = Sample {
        worker_up: Arc::new(AtomicBool::new(true)),
        metrics: Metrics::new().unwrap(),
    };
    let mut addresses = None;
    let server = serve(
        sample.application(|| async {}),
        sample,
        async |app, probe| {
            addresses = Some([app, probe]);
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
