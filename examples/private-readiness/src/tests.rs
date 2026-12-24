use super::*;
use reqwest::Client;
use tokio::{sync::Notify, time::timeout};

#[tokio::test]
async fn private_probe_tracks_admission_through_overload_and_drain() {
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let app = application({
        let entered = entered.clone();
        let release = release.clone();
        move || {
            let release = release.clone();
            entered.notify_one();
            async move { release.notified().await }
        }
    });
    let handle = app.handle();
    let startup = State((handle.clone(), HealthRun::new(&[]).unwrap()));
    assert_eq!(ready(startup).await, StatusCode::SERVICE_UNAVAILABLE);
    let (bound, addresses) = oneshot::channel();
    let (stop, stopping) = oneshot::channel();
    let server = serve(app, async move |app, probe| {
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
            let status = client
                .get(format!("http://{address}{path}"))
                .send()
                .await
                .unwrap()
                .status();
            println!("GET {address}{path} -> {status}");
            status
        };
        assert_eq!(get(app, "/ready").await, StatusCode::NOT_FOUND);
        assert_eq!(get(probe, "/work").await, StatusCode::NOT_FOUND);
        release.notify_one();
        assert_eq!(get(app, "/work").await, StatusCode::OK);
        entered.notified().await;
        assert_eq!(get(probe, "/ready").await, StatusCode::OK);

        let mut held = pin!(get(app, "/work"));
        tokio::select! {
            result = &mut held => panic!("work completed before release: {result}"),
            () = async {
                entered.notified().await;
                assert_eq!(get(app, "/work").await, StatusCode::TOO_MANY_REQUESTS);
                assert_eq!(get(probe, "/ready").await, StatusCode::OK);
                stop.send(()).unwrap();
                while handle.is_admitting() {
                    tokio::task::yield_now().await;
                }
                assert_eq!(get(probe, "/ready").await, StatusCode::SERVICE_UNAVAILABLE);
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
        println!("Rebound {address}");
    }
}
