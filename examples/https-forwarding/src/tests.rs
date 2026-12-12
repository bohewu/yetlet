use super::*;
use axum::http::Uri;
use futures_util::stream;
use std::{
    convert::Infallible,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Instant,
};
use tokio::time::{sleep, timeout};

fn request(address: SocketAddr, host: &str) -> reqwest::RequestBuilder {
    Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(15))
        .build()
        .unwrap()
        .get(format!("http://{address}/"))
        .header(HOST, host)
}

#[tokio::test]
async fn only_configured_hosts_select_origins() {
    let ca = authority().unwrap();
    let a = upstream(
        &ca,
        ORIGIN_A,
        App::new().get("/", |uri: Uri, headers: HeaderMap| async move {
            assert_eq!(uri, "/");
            assert!(!headers.contains_key("x-forwarded-host"));
            assert!(
                headers[HOST]
                    .to_str()
                    .unwrap()
                    .starts_with("one.origin.test:")
            );
            "from A\n"
        }),
    )
    .unwrap();
    let b = upstream(&ca, ORIGIN_B, App::new().get("/", || async { "from B\n" })).unwrap();
    serve(&ca, a, b, DEADLINE, async |address| {
        for (host, bytes) in [("a.test", "from A\n"), ("b.test", "from B\n")] {
            let response = request(address, host)
                .query(&[("target", "https://other.test/")])
                .header("x-forwarded-host", "other.test")
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.bytes().await.unwrap(), bytes);
        }
        let unknown = request(address, "other.test").send().await.unwrap();
        assert_eq!(unknown.status(), StatusCode::MISDIRECTED_REQUEST);
        Ok(())
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn rejects_untrusted_issuer_and_wrong_name_independently() {
    let ca = authority().unwrap();
    let origin = || App::new().get("/", || async { "unexpected success" });
    let a = upstream(&authority().unwrap(), ORIGIN_A, origin()).unwrap();
    let b = upstream(&ca, "wrong.origin.test", origin()).unwrap();
    serve(&ca, a, b, DEADLINE, async |address| {
        for (host, reason) in [("a.test", "untrusted issuer"), ("b.test", "wrong name")] {
            let response = request(address, host).send().await.unwrap();
            assert_eq!(response.status(), StatusCode::BAD_GATEWAY, "{reason}");
            println!("{reason} -> {}", response.status());
        }
        Ok(())
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn paused_reader_stops_upstream_progress_until_reads_resume() {
    const CHUNKS: usize = 4096;
    const BLOCK: &[u8] = &[42; 16 * 1024];
    let produced = Arc::new(AtomicUsize::new(0));
    let progress = produced.clone();
    let app = App::new().get("/", move || {
        let progress = progress.clone();
        async move {
            // No timers or producer-side throttle. Count actual body polls.
            Body::from_stream(stream::iter((0..CHUNKS).map(move |_| {
                progress.fetch_add(1, Ordering::SeqCst);
                Ok::<_, Infallible>(BLOCK)
            })))
        }
    });
    let ca = authority().unwrap();
    let a = upstream(&ca, ORIGIN_A, app).unwrap();
    let b = upstream(&ca, ORIGIN_B, App::new()).unwrap();
    serve(&ca, a, b, DEADLINE, async |address| {
        let mut response = request(address, "a.test").send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let mut received = response.chunk().await.unwrap().unwrap().len();

        // Let the HTTP and kernel buffers fill while the client stops reading.
        let paused = timeout(Duration::from_secs(3), async {
            loop {
                let before = produced.load(Ordering::SeqCst);
                sleep(Duration::from_millis(200)).await;
                if produced.load(Ordering::SeqCst) == before {
                    break before;
                }
            }
        })
        .await
        .expect("upstream never paused");
        assert!((1..CHUNKS).contains(&paused), "produced {paused} chunks");
        while let Some(chunk) = response.chunk().await.unwrap() {
            received += chunk.len();
        }
        assert_eq!(produced.load(Ordering::SeqCst), CHUNKS);
        assert_eq!(received, CHUNKS * BLOCK.len());
        println!("paused at {paused}/{CHUNKS} chunks for 200 ms, resumed to {received} bytes");
        Ok(())
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn stalled_origin_times_out_before_headers() {
    let entered = Arc::new(AtomicUsize::new(0));
    let calls = entered.clone();
    let app = App::new().get("/", move || {
        calls.fetch_add(1, Ordering::SeqCst);
        async {
            sleep(Duration::from_secs(4)).await;
            "late"
        }
    });
    let ca = authority().unwrap();
    let a = upstream(&ca, ORIGIN_A, app).unwrap();
    let b = upstream(&ca, ORIGIN_B, App::new()).unwrap();
    let deadline = Duration::from_millis(300);
    serve(&ca, a, b, deadline, async |address| {
        let start = Instant::now();
        let response = timeout(Duration::from_secs(2), request(address, "a.test").send())
            .await
            .expect("gateway did not enforce its deadline")
            .unwrap();
        let elapsed = start.elapsed();
        assert_eq!(entered.load(Ordering::SeqCst), 1);
        assert_eq!(response.status(), StatusCode::GATEWAY_TIMEOUT);
        assert!(elapsed >= deadline);
        println!("stalled origin -> {} after {elapsed:?}", response.status());
        Ok(())
    })
    .await
    .unwrap();
}
