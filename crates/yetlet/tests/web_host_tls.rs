#![cfg(not(target_arch = "wasm32"))]

use std::{
    convert::Infallible,
    future::poll_fn,
    io,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Extension, Router,
    extract::{ConnectInfo, Request},
    http::{
        HeaderMap, Method, StatusCode,
        header::{CONNECTION, HOST, STRICT_TRANSPORT_SECURITY, UPGRADE},
    },
    middleware::{Next, from_fn},
    response::{Response, Sse, sse::Event},
    routing::get,
};
use futures::{StreamExt, channel::mpsc};
use rcgen::{BasicConstraints, Certificate, CertificateParams, CertifiedIssuer, IsCa, KeyPair};
use rustls::{
    AlertDescription, ClientConfig, HandshakeKind, NamedGroup, RootCertStore,
    crypto::{CryptoProvider, ring},
    pki_types::ServerName,
};
use tokio::{
    io::{
        AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt,
        BufReader,
    },
    net::TcpStream,
    sync::{Notify, mpsc as tokio_mpsc},
    time::{sleep, timeout},
};
use tokio_rustls::{TlsConnector, client::TlsStream};
use yetlet::{
    HostGroup,
    composition::{HostBuildError, HostOperation, StartStatus},
    web::{
        App, HttpProbe, HttpsProbe, WebDriver, WebHandle, WebHost, WebTls, WebTlsBuilder,
        WebTlsConnectionInfo, WebTlsSniIdentity, WebTlsSniPolicy,
        middleware::{Hsts, with_hsts},
    },
};

const LIMIT: Duration = Duration::from_secs(5);
const NAME: &str = "localhost";
const NAME_A: &str = "a.example.test";
const NAME_B: &str = "b.example.test";

fn authority() -> CertifiedIssuer<'static, KeyPair> {
    let mut params = CertificateParams::default();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    CertifiedIssuer::self_signed(params, KeyPair::generate().unwrap()).unwrap()
}

fn leaf(ca: &CertifiedIssuer<'_, KeyPair>) -> (Certificate, String) {
    leaf_for(ca, NAME)
}

fn leaf_for(ca: &CertifiedIssuer<'_, KeyPair>, name: &str) -> (Certificate, String) {
    leaf_for_names(ca, &[name])
}

fn leaf_for_names(ca: &CertifiedIssuer<'_, KeyPair>, names: &[&str]) -> (Certificate, String) {
    let key = KeyPair::generate().unwrap();
    let cert = CertificateParams::new(names.iter().map(|s| s.to_string()).collect::<Vec<_>>())
        .unwrap()
        .signed_by(&key, ca)
        .unwrap();
    (cert, key.serialize_pem())
}

// Exercise the same rotation paths with classical-only and hybrid builds.
fn rotation_builder() -> WebTlsBuilder {
    let builder = WebTls::builder();
    #[cfg(feature = "web-tls-post-quantum")]
    let builder = builder.with_post_quantum_key_exchange();
    builder
}

#[cfg(feature = "web-tls-post-quantum")]
const ROTATION_GROUP: NamedGroup = NamedGroup::X25519MLKEM768;
#[cfg(not(feature = "web-tls-post-quantum"))]
const ROTATION_GROUP: NamedGroup = NamedGroup::X25519;

fn client(ca: &CertifiedIssuer<'_, KeyPair>) -> TlsConnector {
    client_with_provider(ca, true, &[], ring::default_provider())
}

fn configured_client(
    ca: &CertifiedIssuer<'_, KeyPair>,
    enable_sni: bool,
    alpn_protocols: &[&[u8]],
) -> TlsConnector {
    #[cfg(not(feature = "web-tls-post-quantum"))]
    let provider = ring::default_provider();
    #[cfg(feature = "web-tls-post-quantum")]
    let provider = {
        use rustls::crypto::aws_lc_rs::{self, kx_group};
        let mut provider = aws_lc_rs::default_provider();
        provider.kx_groups = vec![kx_group::X25519MLKEM768, kx_group::X25519];
        provider
    };
    client_with_provider(ca, enable_sni, alpn_protocols, provider)
}

fn client_with_provider(
    ca: &CertifiedIssuer<'_, KeyPair>,
    enable_sni: bool,
    alpn_protocols: &[&[u8]],
    provider: CryptoProvider,
) -> TlsConnector {
    let mut roots = RootCertStore::empty();
    roots.add(ca.der().clone()).unwrap();
    let mut config = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.enable_sni = enable_sni;
    config.alpn_protocols = alpn_protocols.iter().map(|p| p.to_vec()).collect();
    TlsConnector::from(Arc::new(config))
}

async fn connect(
    client: &TlsConnector,
    addr: SocketAddr,
    name: &'static str,
) -> io::Result<TlsStream<TcpStream>> {
    client
        .connect(
            ServerName::try_from(name).unwrap(),
            TcpStream::connect(addr).await?,
        )
        .await
}

fn assert_leaf(stream: &TlsStream<TcpStream>, expected: &Certificate) {
    let session = stream.get_ref().1;
    assert_eq!(session.handshake_kind(), Some(HandshakeKind::Full));
    assert_eq!(session.peer_certificates().unwrap()[0], *expected.der());
}

fn assert_group(stream: &TlsStream<TcpStream>, expected: NamedGroup) {
    let session = stream.get_ref().1;
    assert_eq!(
        session.protocol_version(),
        Some(rustls::ProtocolVersion::TLSv1_3)
    );
    assert_eq!(
        session.negotiated_key_exchange_group().unwrap().name(),
        expected
    );
}

// HTTP/1.0 provides a close-delimited SSE body, so each line read below comes
// directly from the one original HTTP response on its verified TLS stream.
async fn request(stream: &mut (impl AsyncWrite + Unpin), path: &str, host: &str) {
    stream
        .write_all(format!("GET {path} HTTP/1.0\r\nHost: {host}\r\n\r\n").as_bytes())
        .await
        .unwrap();
}

async fn line(reader: &mut (impl AsyncBufRead + Unpin)) -> String {
    let mut line = String::new();
    assert!(
        reader.read_line(&mut line).await.unwrap() > 0,
        "unexpected end of response"
    );
    line.trim_end_matches(['\r', '\n']).to_owned()
}

async fn headers(reader: &mut (impl AsyncBufRead + Unpin)) -> Vec<String> {
    let status = line(reader).await;
    assert!(
        status.starts_with("HTTP/1.0 200") || status.starts_with("HTTP/1.1 200"),
        "{status}"
    );
    let mut headers = Vec::new();
    loop {
        let header = line(reader).await;
        if header.is_empty() {
            return headers;
        }
        headers.push(header.to_ascii_lowercase());
    }
}

fn assert_released(handle: &WebHandle) {
    assert!(!handle.is_admitting() && !handle.is_ready());
    let _rebound = std::net::TcpListener::bind(handle.local_addr().unwrap()).unwrap();
}

fn describe_connection(peer: SocketAddr, tls: Option<&WebTlsConnectionInfo>) -> String {
    let name = tls.map_or("http", |info| info.server_name().unwrap_or("no-sni"));
    format!("{peer} {name}")
}

async fn assert_connection(
    stream: impl AsyncRead + AsyncWrite + Unpin,
    peer: SocketAddr,
    name: &str,
) {
    let mut response = BufReader::new(stream);
    let expected = format!("{peer} {name}");
    for host in [NAME, "other.example.test"] {
        response
            .get_mut()
            .write_all(
                format!(
                    "GET / HTTP/1.1\r\nHost: {host}\r\nForwarded: for=\"203.0.113.9:12345\";proto=https\r\nX-Forwarded-Proto: https\r\n\r\n"
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        let response_headers = headers(&mut response).await;
        assert!(response_headers.contains(&format!("x-raw-metadata: {expected}")));
        let mut hsts = response_headers
            .iter()
            .filter(|header| header.starts_with("strict-transport-security:"));
        if name != "http" {
            assert_eq!(
                hsts.next().map(String::as_str),
                Some("strict-transport-security: max-age=3600; includesubdomains")
            );
        }
        assert!(hsts.next().is_none());
        let mut body = vec![0; expected.len()];
        response.read_exact(&mut body).await.unwrap();
        assert_eq!(body, expected.as_bytes());
    }
}

#[test]
fn plaintext_probe_on_https_is_rejected_before_binding() {
    let (leaf, key) = leaf(&authority());
    let tls = WebTls::fixed(leaf.pem().as_bytes(), key.as_bytes()).unwrap();
    let host = App::new()
        .into_host()
        .with_tls(tls)
        .with_http_probe(HttpProbe::new(Method::GET, "/", StatusCode::OK));
    let handle = host.handle();
    let built = HostGroup::new().with_host(host).build();
    assert!(matches!(built, Err(HostBuildError::InvalidHost(_))));
    assert!(handle.local_addr().is_none());
}

#[test]
fn https_connection_limits_reject_invalid_values() {
    let (leaf, key) = leaf(&authority());
    for (maximum, deadline) in [
        (0, Duration::from_secs(1)),
        (usize::MAX, Duration::from_secs(1)),
        (1, Duration::ZERO),
        (1, Duration::MAX),
    ] {
        let tls = WebTls::fixed(leaf.pem().as_bytes(), key.as_bytes()).unwrap();
        let result = tls.with_connection_limits(maximum, deadline);
        assert_eq!(result.err().unwrap().kind(), io::ErrorKind::InvalidInput);
    }
}

#[tokio::test]
async fn https_connection_limit_covers_handshakes_idle_requests_and_upgrades() {
    let ca = authority();
    let (leaf, key) = leaf(&ca);
    let tls = WebTls::fixed(leaf.pem().as_bytes(), key.as_bytes())
        .unwrap()
        .with_connection_limits(1, Duration::from_secs(1))
        .unwrap();
    let (upgrades, mut upgrades_rx) = tokio_mpsc::unbounded_channel();
    let router = Router::new().route("/", get(|| async { "ready" })).route(
        "/upgrade",
        get(move |mut request: Request| async move {
            assert!(upgrades.send(hyper::upgrade::on(&mut request)).is_ok());
            (
                StatusCode::SWITCHING_PROTOCOLS,
                [(CONNECTION, "upgrade"), (UPGRADE, "test-protocol")],
            )
        }),
    );
    let host = WebHost::new(router)
        .with_address("127.0.0.1:0")
        .with_tls(tls);
    let handle = host.handle();
    let mut group = HostGroup::new().with_host(host).build().unwrap();
    let stop = group.shutdown_handle();
    let short = Duration::from_millis(35);

    timeout(LIMIT, async {
        assert_eq!(poll_fn(|cx| group.poll_start(cx)).await, StartStatus::Running);
        let address = handle.local_addr().unwrap();
        let client = client(&ca);
        let exchange = async {
            // An ordinary TCP connection occupies the slot until its TLS handshake
            // terminates. A verified HTTPS client can proceed once it closes.
            let tcp = TcpStream::connect(address).await.unwrap();
            let mut first = std::pin::pin!(connect(&client, address, NAME));
            assert!(timeout(short, first.as_mut()).await.is_err());
            drop(tcp);
            let mut idle = first.await.unwrap();
            let mut next = std::pin::pin!(connect(&client, address, NAME));
            assert!(timeout(short, next.as_mut()).await.is_err());
            let mut unused = [0];
            match idle.read(&mut unused).await {
                Ok(0) => {}
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {}
                result => panic!("expected HTTP/1 header deadline to close idle TLS: {result:?}"),
            }

            // A successful upgrade transfers the socket, including its permit.
            let mut upgraded_client = BufReader::new(next.await.unwrap());
            upgraded_client
                .get_mut()
                .write_all(b"GET /upgrade HTTP/1.1\r\nHost: localhost\r\nConnection: upgrade\r\nUpgrade: test-protocol\r\n\r\n")
                .await
                .unwrap();
            assert!(line(&mut upgraded_client).await.starts_with("HTTP/1.1 101"));
            while !line(&mut upgraded_client).await.is_empty() {}
            let upgraded = upgrades_rx.recv().await.unwrap().await.unwrap();
            let mut healthy = std::pin::pin!(connect(&client, address, NAME));
            assert!(timeout(short, healthy.as_mut()).await.is_err());
            drop(upgraded);
            let mut healthy = BufReader::new(healthy.await.unwrap());
            request(healthy.get_mut(), "/", NAME).await;
            headers(&mut healthy).await;
            let mut body = Vec::new();
            healthy.read_to_end(&mut body).await.unwrap();
            assert_eq!(body, b"ready");
            stop.request_shutdown();
        };
        let (result, ()) = tokio::join!(group.run_async(), exchange);
        result.unwrap();
    })
    .await
    .unwrap();
    assert_released(&handle);
}

#[test]
fn https_probe_requires_valid_configuration_and_a_tls_host_before_binding() {
    let pem = authority().pem();
    let probe = |name, trust| HttpsProbe::new(Method::GET, "/ready", StatusCode::OK, name, trust);
    for (name, trust) in [
        ("127.0.0.1", pem.as_bytes()),
        ("localhost.", pem.as_bytes()),
        ("localhost:8443", pem.as_bytes()),
        ("localhost\r\nHost: wrong.test", pem.as_bytes()),
        (NAME, b"".as_slice()),
        (
            NAME,
            b"-----BEGIN CERTIFICATE-----\nAA==\n-----END CERTIFICATE-----\n".as_slice(),
        ),
    ] {
        assert_eq!(
            probe(name, trust).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }
    let host = App::new()
        .into_host()
        .with_https_probe(probe(NAME, pem.as_bytes()).unwrap());
    let handle = host.handle();
    assert!(matches!(
        HostGroup::new().with_host(host).build(),
        Err(HostBuildError::InvalidHost(_))
    ));
    assert!(handle.local_addr().is_none());
}

#[tokio::test]
async fn https_probe_checks_the_bound_sni_site_before_opening_admission() {
    for driver in [WebDriver::CallerRuntime, WebDriver::OwnedThread] {
        let ca = authority();
        let (a, a_key) = leaf_for(&ca, NAME_A);
        let (b, b_key) = leaf_for(&ca, NAME_B);
        let tls = WebTls::fixed_sni(&[
            WebTlsSniIdentity::new(NAME_A, a.pem().as_bytes(), a_key.as_bytes()),
            WebTlsSniIdentity::new(NAME_B, b.pem().as_bytes(), b_key.as_bytes()),
        ])
        .unwrap();
        let (seen, mut entered) = tokio_mpsc::channel(1);
        let release = Arc::new(Notify::new());
        let host = WebHost::new(
            Router::new()
                .route("/", get(|| async { StatusCode::OK }))
                .route(
                    "/ready",
                    get({
                        let release = release.clone();
                        move |Extension(info): Extension<WebTlsConnectionInfo>,
                              headers: HeaderMap| {
                            let seen = seen.clone();
                            let release = release.clone();
                            async move {
                                assert_eq!(info.server_name(), Some(NAME_A));
                                let authority = headers[HOST].to_str().unwrap().to_owned();
                                seen.send(authority).await.unwrap();
                                release.notified().await;
                                StatusCode::NO_CONTENT
                            }
                        }
                    }),
                ),
        )
        .with_address("0.0.0.0:0")
        .with_driver(driver)
        .with_tls(tls)
        .with_https_probe(
            HttpsProbe::new(
                Method::GET,
                "/ready?check=startup",
                StatusCode::NO_CONTENT,
                "A.EXAMPLE.TEST",
                ca.pem().as_bytes(),
            )
            .unwrap(),
        );
        let handle = host.handle();
        let mut hosts = HostGroup::new().with_host(host).build().unwrap();
        let shutdown = hosts.shutdown_handle();
        let exercise = async {
            let authority = entered.recv().await.unwrap();
            assert!(!handle.is_ready() && !handle.is_admitting());
            let port = handle.local_addr().unwrap().port();
            assert_eq!(authority, format!("{NAME_A}:{port}"));
            let endpoint = SocketAddr::from(([127, 0, 0, 1], port));
            let client = configured_client(&ca, true, &[b"http/1.1"]);
            for (sni, host, path) in [
                (NAME_A, NAME_A, "/"),
                (NAME_A, NAME_A, "/ready?check=other"),
                (NAME_A, NAME_B, "/ready?check=startup"),
                (NAME_B, NAME_A, "/ready?check=startup"),
            ] {
                let mut stream = connect(&client, endpoint, sni).await.unwrap();
                stream
                    .write_all(format!("GET {path} HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n\r\n").as_bytes())
                    .await
                    .unwrap();
                let status = line(&mut BufReader::new(stream)).await;
                assert!(
                    status.starts_with("HTTP/1.1 503 "),
                    "{sni} {host} {path}: {status}"
                );
            }
            release.notify_one();
            while !handle.is_admitting() {
                sleep(Duration::from_millis(1)).await;
            }
            assert!(handle.is_ready());
            let mut stream = connect(&client, endpoint, NAME_A).await.unwrap();
            request(&mut stream, "/", NAME_A).await;
            headers(&mut BufReader::new(stream)).await;
            shutdown.request_shutdown();
        };
        let (result, ()) = timeout(LIMIT, async { tokio::join!(hosts.run_async(), exercise) })
            .await
            .unwrap();
        result.unwrap();
        assert_released(&handle);
    }
}

#[tokio::test]
async fn https_probe_failures_roll_back_without_opening_admission() {
    let trusted = authority();
    let other = authority();
    let (cert, key) = leaf(&trusted);
    for (name, ca, path, expected_kind) in [
        (NAME, &other, "/ready", io::ErrorKind::InvalidData),
        (NAME_B, &trusted, "/ready", io::ErrorKind::InvalidData),
        (NAME, &trusted, "/ready", io::ErrorKind::Other),
        (NAME, &trusted, "/slow", io::ErrorKind::TimedOut),
    ] {
        let router = Router::new()
            .route("/ready", get(|| async { StatusCode::SERVICE_UNAVAILABLE }))
            .route(
                "/slow",
                get(|| async {
                    sleep(Duration::from_millis(600)).await;
                    StatusCode::NO_CONTENT
                }),
            );
        let probe = HttpsProbe::new(
            Method::GET,
            path,
            StatusCode::NO_CONTENT,
            name,
            ca.pem().as_bytes(),
        )
        .unwrap();
        let probe = if path == "/slow" {
            probe.with_timeout(Duration::from_millis(250))
        } else {
            probe
        };
        let host = WebHost::new(router)
            .with_address("127.0.0.1:0")
            .with_tls(WebTls::fixed(cert.pem().as_bytes(), key.as_bytes()).unwrap())
            .with_https_probe(probe);
        let handle = host.handle();
        let mut hosts = HostGroup::new().with_host(host).build().unwrap();
        let error = timeout(LIMIT, hosts.run_async())
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(error.operation, HostOperation::Readiness);
        assert_eq!(error.error().kind(), expected_kind);
        if expected_kind == io::ErrorKind::InvalidData {
            assert!(matches!(
                error
                    .error()
                    .io_error()
                    .get_ref()
                    .and_then(|source| source.downcast_ref::<rustls::Error>()),
                Some(rustls::Error::InvalidCertificate(_))
            ));
        }
        assert_released(&handle);
    }
}

#[tokio::test]
async fn one_group_serves_plain_http_and_fixed_verified_https() {
    async fn peer(
        ConnectInfo(peer): ConnectInfo<SocketAddr>,
        tls: Option<Extension<WebTlsConnectionInfo>>,
    ) -> String {
        describe_connection(peer, tls.as_ref().map(|Extension(info)| info))
    }

    async fn raw_metadata(request: Request, next: Next) -> Response {
        let extensions = request.extensions();
        let peer = extensions.get::<ConnectInfo<SocketAddr>>().unwrap().0;
        let description = describe_connection(peer, extensions.get::<WebTlsConnectionInfo>());
        let mut response = next.run(request).await;
        let headers = response.headers_mut();
        headers.insert("x-raw-metadata", description.parse().unwrap());
        headers.append(STRICT_TRANSPORT_SECURITY, "max-age=1".parse().unwrap());
        headers.append(STRICT_TRANSPORT_SECURITY, "max-age=2".parse().unwrap());
        response
    }

    let host = || {
        let router = App::new()
            .get("/", peer)
            .route_layer(from_fn(raw_metadata))
            .into_router();
        WebHost::new(with_hsts(router, Hsts::new(3600).with_subdomains()))
    };

    let ca = authority();
    let (fixed, key) = leaf(&ca);
    let tls = WebTls::fixed(fixed.pem().as_bytes(), key.as_bytes()).unwrap();
    let plain = host().with_name("plain").with_address("127.0.0.1:0");
    let secure = host()
        .with_tls(tls)
        .with_driver(WebDriver::OwnedThread)
        .with_name("secure")
        .with_address("127.0.0.1:0");
    let http = plain.handle();
    let https = secure.handle();
    let mut hosts = HostGroup::new()
        .with_host(plain)
        .with_host(secure)
        .build()
        .unwrap();
    let stop = hosts.shutdown_handle();
    timeout(LIMIT, async {
        assert_eq!(
            poll_fn(|cx| hosts.poll_start(cx)).await,
            StartStatus::Running
        );
        let exchange = async {
            let plain = TcpStream::connect(http.local_addr().unwrap())
                .await
                .unwrap();
            let plain_peer = plain.local_addr().unwrap();
            assert_connection(plain, plain_peer, "http").await;
            let endpoint = https.local_addr().unwrap();
            let client = configured_client(&ca, true, &[b"http/1.1"]);
            assert!(connect(&client, endpoint, "wrong.invalid").await.is_err());
            let secure = connect(&client, endpoint, NAME).await.unwrap();
            assert_leaf(&secure, &fixed);
            assert_group(&secure, NamedGroup::X25519);
            assert_eq!(
                secure.get_ref().1.alpn_protocol(),
                cfg!(feature = "web-http2").then_some(b"http/1.1".as_slice())
            );
            let secure_peer = secure.get_ref().0.local_addr().unwrap();
            assert_connection(secure, secure_peer, NAME).await;

            let unnamed = connect(&configured_client(&ca, false, &[]), endpoint, NAME)
                .await
                .unwrap();
            assert_leaf(&unnamed, &fixed);
            assert_eq!(unnamed.get_ref().1.alpn_protocol(), None);
            let peer = unnamed.get_ref().0.local_addr().unwrap();
            assert_connection(unnamed, peer, "no-sni").await;
            stop.request_shutdown();
        };
        let (result, ()) = tokio::join!(hosts.run_async(), exchange);
        result.unwrap();
    })
    .await
    .unwrap();
    assert_released(&http);
    assert_released(&https);
}

#[tokio::test]
async fn rotation_preserves_the_open_sse_response_and_drains_on_shutdown() {
    let ca = authority();
    let (first, first_key) = leaf(&ca);
    let (second, second_key) = leaf(&ca);
    assert_ne!(first.der(), second.der());
    let (tls, reload) = rotation_builder()
        .reloadable(first.pem().as_bytes(), first_key.as_bytes())
        .unwrap();

    let (events, receiver) = mpsc::unbounded::<&'static str>();
    let receiver = Arc::new(Mutex::new(Some(receiver)));
    let router =
        Router::new().route(
            "/events",
            get(move || {
                let events = receiver.lock().unwrap().take().expect("one SSE request");
                async move {
                    Sse::new(events.map(|text| Ok::<_, Infallible>(Event::default().data(text))))
                }
            }),
        );
    let web = WebHost::new(router)
        .with_tls(tls)
        .with_driver(WebDriver::CallerRuntime)
        .with_address("127.0.0.1:0");
    let handle = web.handle();
    let mut hosts = HostGroup::new().with_host(web).build().unwrap();
    let stop = hosts.shutdown_handle();

    timeout(LIMIT, async {
        assert_eq!(
            poll_fn(|cx| hosts.poll_start(cx)).await,
            StartStatus::Running
        );
        let exchange = async {
            let addr = handle.local_addr().unwrap();
            let client = client(&ca);
            // Leave a TCP peer connected without starting TLS. It must not
            // block other handshakes or remain owned after shutdown.
            let mut stalled = TcpStream::connect(addr).await.unwrap();
            let mut stream = connect(&client, addr, NAME).await.unwrap();
            assert_leaf(&stream, &first);
            assert_group(&stream, NamedGroup::X25519);
            request(&mut stream, "/events", NAME).await;
            let mut sse = BufReader::new(stream);
            events.unbounded_send("before").unwrap();
            assert!(
                headers(&mut sse)
                    .await
                    .iter()
                    .any(|h| h == "content-type: text/event-stream")
            );
            assert_eq!(line(&mut sse).await, "data: before");
            assert_eq!(line(&mut sse).await, "");

            assert!(
                reload
                    .reload(second.pem().as_bytes(), first_key.as_bytes())
                    .is_err()
            );
            // A new client has no session to resume when checking the failed swap.
            let fresh_client = self::client(&ca);
            let retained = connect(&fresh_client, addr, NAME).await.unwrap();
            assert_leaf(&retained, &first);
            drop(retained);
            reload
                .reload(second.pem().as_bytes(), second_key.as_bytes())
                .unwrap();
            let dual_protocol = configured_client(&ca, true, &[b"http/1.1", b"h2"]);
            let fresh = connect(&dual_protocol, addr, NAME).await.unwrap();
            assert_leaf(&fresh, &second);
            assert_group(&fresh, ROTATION_GROUP);
            assert_eq!(
                fresh.get_ref().1.alpn_protocol(),
                cfg!(feature = "web-http2").then_some(b"h2".as_slice())
            );
            drop(fresh);

            events.unbounded_send("after").unwrap();
            assert_eq!(line(&mut sse).await, "data: after");
            assert_eq!(line(&mut sse).await, "");
            stop.request_shutdown();
            while handle.is_admitting() {
                tokio::task::yield_now().await;
            }
            assert_eq!(stalled.read(&mut [0; 1]).await.unwrap(), 0);
            events.unbounded_send("draining").unwrap();
            drop(events);
            assert_eq!(line(&mut sse).await, "data: draining");
            assert_eq!(line(&mut sse).await, "");
        };
        let (result, ()) = tokio::join!(hosts.run_async(), exchange);
        result.unwrap();
    })
    .await
    .unwrap();
    assert_released(&handle);
}

#[test]
fn sni_rejects_invalid_identity_maps() {
    let ca = authority();
    let (a, key_a) = leaf_for(&ca, NAME_A);
    let (_, key_b) = leaf_for(&ca, NAME_B);
    let pem_a = a.pem();
    let entry = WebTlsSniIdentity::new(NAME_A, pem_a.as_bytes(), key_a.as_bytes());
    assert!(WebTls::fixed_sni(&[entry]).is_ok());
    assert!(WebTls::fixed_sni(&[]).is_err());

    let uppercase = WebTlsSniIdentity::new("A.Example.Test", pem_a.as_bytes(), key_a.as_bytes());
    assert!(WebTls::fixed_sni(&[entry, uppercase]).is_err());
    for name in [NAME_B, "a.example.test.", "*.example.test", "127.0.0.1"] {
        let entry = WebTlsSniIdentity::new(name, pem_a.as_bytes(), key_a.as_bytes());
        assert!(WebTls::fixed_sni(&[entry]).is_err(), "accepted {name}");
    }

    let mismatched = WebTlsSniIdentity::new(NAME_A, pem_a.as_bytes(), key_b.as_bytes());
    assert!(WebTls::fixed_sni(&[mismatched]).is_err());
}

#[test]
fn sni_policies_validate_the_whole_table_and_default_before_publication() {
    let ca = authority();
    let (a, key) = leaf_for(&ca, NAME_A);
    let (_, other) = leaf_for(&ca, NAME_B);
    let pem = a.pem();
    let policy =
        |name| WebTlsSniPolicy::new(WebTlsSniIdentity::new(name, pem.as_bytes(), key.as_bytes()));
    let valid = policy(NAME_A);
    assert!(WebTls::fixed_sni_policies(&[valid], Some("A.Example.Test")).is_ok());
    let (tls, reload) = WebTls::reloadable_sni_policies(&[valid], None).unwrap();
    let reject = |entries: &[WebTlsSniPolicy<'_>], default: Option<&str>| {
        let error = WebTls::fixed_sni_policies(entries, default).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(
            reload.reload(entries, default).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    };
    reject(&[], None);
    reject(&[valid, policy("A.Example.Test")], None);
    for name in [NAME_B, "a.example.test.", "*.example.test", "127.0.0.1", ""] {
        reject(&[policy(name)], None);
        reject(&[valid], Some(name));
    }
    for (chain, key) in [
        (pem.as_bytes(), other.as_bytes()),
        (b"", key.as_bytes()),
        (pem.as_bytes(), b""),
    ] {
        reject(
            &[WebTlsSniPolicy::new(WebTlsSniIdentity::new(
                NAME_A, chain, key,
            ))],
            None,
        );
    }
    drop(tls);
    assert_eq!(
        reload.reload(&[valid], None).unwrap_err().kind(),
        io::ErrorKind::NotConnected
    );
}

#[tokio::test]
async fn sni_policies_negotiate_by_name_and_rotate_with_the_default_during_sse() {
    const ALIAS: &str = "alias.example.test";
    let ca = authority();
    // Even the unmapped name passes ordinary certificate verification on A.
    let (a, key_a) = leaf_for_names(&ca, &[NAME_A, ALIAS]);
    let (next, key_next) = leaf_for_names(&ca, &[NAME_A, ALIAS, NAME_B]);
    let (b, key_b) = leaf_for(&ca, NAME_B);
    let (pem_a, pem_next, pem_b) = (a.pem(), next.pem(), b.pem());
    let [first, replacement] = [(&pem_a, &key_a), (&pem_next, &key_next)].map(|(pem, key)| {
        let policy = WebTlsSniPolicy::new(WebTlsSniIdentity::new(
            NAME_A,
            pem.as_bytes(),
            key.as_bytes(),
        ));
        #[cfg(feature = "web-tls-post-quantum")]
        let policy = policy.with_post_quantum_key_exchange();
        policy
    });
    let classical = WebTlsSniPolicy::new(WebTlsSniIdentity::new(
        NAME_B,
        pem_b.as_bytes(),
        key_b.as_bytes(),
    ));
    let (tls, reload) = WebTls::reloadable_sni_policies(&[first, classical], None).unwrap();
    let (events, receiver) = mpsc::unbounded::<&'static str>();
    let receiver = Arc::new(Mutex::new(Some(receiver)));
    let router = Router::new()
        .route(
            "/",
            get(
                |Extension(info): Extension<WebTlsConnectionInfo>| async move {
                    info.server_name().unwrap_or("no-sni").to_owned()
                },
            ),
        )
        .route(
            "/events",
            get(move || {
                let events = receiver.lock().unwrap().take().expect("one SSE request");
                async move {
                    Sse::new(events.map(|text| Ok::<_, Infallible>(Event::default().data(text))))
                }
            }),
        );
    let host = WebHost::new(router)
        .with_tls(tls)
        .with_address("127.0.0.1:0");
    let handle = host.handle();
    let mut hosts = HostGroup::new().with_host(host).build().unwrap();
    let stop = hosts.shutdown_handle();
    timeout(LIMIT, async {
        assert_eq!(
            poll_fn(|cx| hosts.poll_start(cx)).await,
            StartStatus::Running
        );
        let exchange = async {
            let addr = handle.local_addr().unwrap();
            let capable = configured_client(&ca, true, &[b"http/1.1"]);
            let unnamed = configured_client(&ca, false, &[b"http/1.1"]);
            assert!(connect(&capable, addr, ALIAS).await.is_err());
            assert!(connect(&unnamed, addr, NAME_A).await.is_err());
            let mut stream = connect(&capable, addr, "A.Example.Test").await.unwrap();
            assert_leaf(&stream, &a);
            assert_group(&stream, ROTATION_GROUP);
            let site_b = connect(&capable, addr, NAME_B).await.unwrap();
            assert_leaf(&site_b, &b);
            assert_group(&site_b, NamedGroup::X25519);
            let ring_only = connect(&client(&ca), addr, NAME_A).await.unwrap();
            assert_leaf(&ring_only, &a);
            assert_group(&ring_only, NamedGroup::X25519);

            request(&mut stream, "/events", NAME_A).await;
            let mut sse = BufReader::new(stream);
            events.unbounded_send("before").unwrap();
            headers(&mut sse).await;
            assert_eq!(line(&mut sse).await, "data: before");
            assert!(line(&mut sse).await.is_empty());

            reload
                .reload(&[replacement, classical], Some("A.Example.Test"))
                .unwrap();
            let fresh = configured_client(&ca, true, &[b"http/1.1", b"h2"]);
            let rotated = connect(&fresh, addr, NAME_A).await.unwrap();
            assert_leaf(&rotated, &next);
            assert_group(&rotated, ROTATION_GROUP);
            assert_eq!(
                rotated.get_ref().1.alpn_protocol(),
                cfg!(feature = "web-http2").then_some(b"h2".as_slice())
            );
            #[cfg(feature = "web-http2")]
            {
                let (mut sender, driver) = h2::client::handshake(rotated).await.unwrap();
                let fetch = async {
                    let req = axum::http::Request::get(format!("https://{NAME_A}/"))
                        .body(())
                        .unwrap();
                    let (response, _) = sender.send_request(req, true).unwrap();
                    let response = response.await.unwrap();
                    assert_eq!(response.status(), StatusCode::OK);
                    assert_eq!(response.version(), axum::http::Version::HTTP_2);
                    let mut stream = response.into_body();
                    let mut body = Vec::new();
                    while let Some(chunk) = stream.data().await {
                        body.extend_from_slice(&chunk.unwrap());
                    }
                    assert_eq!(body, NAME_A.as_bytes());
                };
                tokio::select! {
                    result = driver => panic!("HTTP/2 closed before response: {result:?}"),
                    () = fetch => {}
                }
            }

            // An invalid second key must not publish the first entry or clear the default.
            let invalid = WebTlsSniPolicy::new(WebTlsSniIdentity::new(
                NAME_B,
                pem_b.as_bytes(),
                key_a.as_bytes(),
            ));
            assert!(reload.reload(&[first, invalid], None).is_err());
            for (connector, name, expected) in [
                (&capable, ALIAS, ALIAS),
                (&unnamed, NAME_A, "no-sni"),
                (&capable, NAME_A, NAME_A),
            ] {
                let mut stream = connect(connector, addr, name).await.unwrap();
                assert_leaf(&stream, &next);
                assert_group(&stream, ROTATION_GROUP);
                assert_eq!(
                    stream.get_ref().1.alpn_protocol(),
                    cfg!(feature = "web-http2").then_some(b"http/1.1".as_slice())
                );
                stream
                    .write_all(
                        format!("GET / HTTP/1.1\r\nHost: {name}\r\nConnection: close\r\n\r\n")
                            .as_bytes(),
                    )
                    .await
                    .unwrap();
                let mut response = String::new();
                stream.read_to_string(&mut response).await.unwrap();
                assert!(response.starts_with("HTTP/1.1 200 OK"));
                assert_eq!(response.split_once("\r\n\r\n").unwrap().1, expected);
            }
            let retained = connect(&fresh, addr, NAME_B).await.unwrap();
            assert_leaf(&retained, &b);
            assert_group(&retained, NamedGroup::X25519);
            #[cfg(feature = "web-tls-post-quantum")]
            {
                use rustls::crypto::aws_lc_rs::{self, kx_group};
                let mut provider = aws_lc_rs::default_provider();
                provider.kx_groups = vec![kx_group::X25519MLKEM768];
                let hybrid_only = client_with_provider(&ca, true, &[], provider);
                // The default covers B too, but negotiation failure on B cannot retry A.
                assert!(connect(&hybrid_only, addr, NAME_B).await.is_err());
                assert_group(
                    &connect(&hybrid_only, addr, ALIAS).await.unwrap(),
                    ROTATION_GROUP,
                );
            }
            reload.reload(&[replacement], None).unwrap();
            assert!(connect(&capable, addr, NAME_B).await.is_err());
            assert_leaf(sse.get_ref(), &a);
            events.unbounded_send("after").unwrap();
            assert_eq!(line(&mut sse).await, "data: after");
            stop.request_shutdown();
            drop(events);
        };
        let (result, ()) = tokio::join!(hosts.run_async(), exchange);
        result.unwrap();
    })
    .await
    .unwrap();
    assert_released(&handle);
}

#[tokio::test]
async fn sni_rotation_changes_one_identity_and_keeps_open_sse() {
    let ca = authority();
    let (a_first, a_first_key) = leaf_for(&ca, NAME_A);
    let (a_next, a_next_key) = leaf_for(&ca, NAME_A);
    let (b, b_key) = leaf_for(&ca, NAME_B);
    let first_pem = a_first.pem();
    let next_pem = a_next.pem();
    let b_pem = b.pem();
    let original_a = WebTlsSniIdentity::new(NAME_A, first_pem.as_bytes(), a_first_key.as_bytes());
    let changed_a = WebTlsSniIdentity::new(NAME_A, next_pem.as_bytes(), a_next_key.as_bytes());
    let original_b = WebTlsSniIdentity::new(NAME_B, b_pem.as_bytes(), b_key.as_bytes());
    let (tls, reload) = rotation_builder()
        .reloadable_sni(&[original_a, original_b])
        .unwrap();

    let (events, receiver) = mpsc::unbounded::<&'static str>();
    let receiver = Arc::new(Mutex::new(Some(receiver)));
    let router =
        Router::new().route("/", get(|| async { "ok" })).route(
            "/events",
            get(move || {
                let events = receiver.lock().unwrap().take().expect("one SSE request");
                async move {
                    Sse::new(events.map(|text| Ok::<_, Infallible>(Event::default().data(text))))
                }
            }),
        );
    let web = WebHost::new(router)
        .with_tls(tls)
        .with_driver(WebDriver::OwnedThread)
        .with_address("127.0.0.1:0");
    let handle = web.handle();
    let mut hosts = HostGroup::new().with_host(web).build().unwrap();
    let stop = hosts.shutdown_handle();

    timeout(LIMIT, async {
        assert_eq!(
            poll_fn(|cx| hosts.poll_start(cx)).await,
            StartStatus::Running
        );
        let exchange = async {
            let addr = handle.local_addr().unwrap();
            let client = configured_client(&ca, true, &[]);
            let no_sni = configured_client(&ca, false, &[]);
            for (connector, name) in [(&client, "unknown.example.test"), (&no_sni, NAME_A)] {
                let error = connect(connector, addr, name).await.unwrap_err();
                let cause = error
                    .get_ref()
                    .and_then(|source| source.downcast_ref::<rustls::Error>());
                assert_eq!(
                    cause,
                    Some(&rustls::Error::AlertReceived(
                        AlertDescription::AccessDenied
                    ))
                );
            }

            let mut a = connect(&client, addr, "A.Example.Test").await.unwrap();
            assert_leaf(&a, &a_first);
            assert_group(&a, ROTATION_GROUP);
            let mut existing_b = connect(&client, addr, NAME_B).await.unwrap();
            assert_leaf(&existing_b, &b);
            request(&mut a, "/events", NAME_A).await;
            let mut sse = BufReader::new(a);
            events.unbounded_send("before").unwrap();
            headers(&mut sse).await;
            assert_eq!(line(&mut sse).await, "data: before");
            assert!(line(&mut sse).await.is_empty());

            let wrong_name =
                WebTlsSniIdentity::new(NAME_B, next_pem.as_bytes(), a_next_key.as_bytes());
            assert!(reload.reload(&[changed_a, wrong_name]).is_err());
            let fresh_client = self::client(&ca);
            assert_leaf(
                &connect(&fresh_client, addr, NAME_A).await.unwrap(),
                &a_first,
            );
            assert_leaf(&connect(&fresh_client, addr, NAME_B).await.unwrap(), &b);

            reload.reload(&[changed_a, original_b]).unwrap();
            let replacement = connect(&client, addr, NAME_A).await.unwrap();
            assert_leaf(&replacement, &a_next);
            assert_group(&replacement, ROTATION_GROUP);
            assert_leaf(&connect(&client, addr, NAME_B).await.unwrap(), &b);
            request(&mut existing_b, "/", NAME_B).await;
            let mut response_b = BufReader::new(existing_b);
            headers(&mut response_b).await;
            let mut body = String::new();
            response_b.read_to_string(&mut body).await.unwrap();
            assert_eq!(body, "ok");

            assert_leaf(sse.get_ref(), &a_first);
            events.unbounded_send("after").unwrap();
            assert_eq!(line(&mut sse).await, "data: after");
            assert!(line(&mut sse).await.is_empty());

            // A valid map can remove a name without affecting the admitted response.
            reload.reload(&[changed_a]).unwrap();
            assert!(connect(&client, addr, NAME_B).await.is_err());
            stop.request_shutdown();
            drop(events);
        };
        let (result, ()) = tokio::join!(hosts.run_async(), exchange);
        result.unwrap();
    })
    .await
    .unwrap();
    assert_released(&handle);
}

#[cfg(feature = "web-http2")]
#[tokio::test]
async fn https_negotiates_h2_and_http11_and_keeps_h2_serving_across_sni_reload() {
    async fn h2_get(sender: &mut h2::client::SendRequest<axum::body::Bytes>) {
        poll_fn(|cx| sender.poll_ready(cx)).await.unwrap();
        let request = axum::http::Request::get(format!("https://{NAME_A}/"))
            .version(axum::http::Version::HTTP_2)
            .body(())
            .unwrap();
        let (response, _) = sender.send_request(request, true).unwrap();
        let response = response.await.unwrap();
        assert_eq!(response.version(), axum::http::Version::HTTP_2);
        assert!(!sender.is_extended_connect_protocol_enabled());
        assert_eq!(response.status(), StatusCode::OK);
        let mut stream = response.into_body();
        let mut body = Vec::new();
        while let Some(chunk) = stream.data().await {
            body.extend_from_slice(&chunk.unwrap());
        }
        assert_eq!(body, b"ok");
    }

    let ca = authority();
    let (a, key_a) = leaf_for(&ca, NAME_A);
    let (b, key_b) = leaf_for(&ca, NAME_B);
    let (next, key_next) = leaf_for(&ca, NAME_A);
    let (pem_a, pem_b, pem_next) = (a.pem(), b.pem(), next.pem());
    let site_a = WebTlsSniIdentity::new(NAME_A, pem_a.as_bytes(), key_a.as_bytes());
    let site_b = WebTlsSniIdentity::new(NAME_B, pem_b.as_bytes(), key_b.as_bytes());
    let next_a = WebTlsSniIdentity::new(NAME_A, pem_next.as_bytes(), key_next.as_bytes());
    let (tls, reload) = rotation_builder()
        .reloadable_sni(&[site_a, site_b])
        .unwrap();
    let host = App::new()
        .get("/", || async { "ok" })
        .into_host()
        .with_tls(tls)
        .with_address("127.0.0.1:0");
    let handle = host.handle();
    let mut hosts = HostGroup::new().with_host(host).build().unwrap();
    let stop = hosts.shutdown_handle();

    timeout(LIMIT, async {
        assert_eq!(
            poll_fn(|cx| hosts.poll_start(cx)).await,
            StartStatus::Running
        );
        let exchange = async {
            let addr = handle.local_addr().unwrap();
            // Put HTTP/1.1 first in the offer to verify the server's preference.
            let dual_protocol = configured_client(&ca, true, &[b"http/1.1", b"h2"]);
            let first = connect(&dual_protocol, addr, NAME_A).await.unwrap();
            assert_leaf(&first, &a);
            assert_group(&first, ROTATION_GROUP);
            assert_eq!(first.get_ref().1.alpn_protocol(), Some(b"h2".as_slice()));
            let (mut sender, driver) = h2::client::handshake(first).await.unwrap();
            let requests = async {
                h2_get(&mut sender).await;

                let http11 = configured_client(&ca, true, &[b"http/1.1"]);
                let mut other = connect(&http11, addr, NAME_B).await.unwrap();
                assert_leaf(&other, &b);
                assert_group(&other, ROTATION_GROUP);
                assert_eq!(
                    other.get_ref().1.alpn_protocol(),
                    Some(b"http/1.1".as_slice())
                );
                other
                    .write_all(
                        format!("GET / HTTP/1.1\r\nHost: {NAME_B}\r\nConnection: close\r\n\r\n")
                            .as_bytes(),
                    )
                    .await
                    .unwrap();
                let mut response = String::new();
                other.read_to_string(&mut response).await.unwrap();
                let (headers, body) = response.split_once("\r\n\r\n").unwrap();
                assert_eq!(headers.lines().next(), Some("HTTP/1.1 200 OK"));
                assert_eq!(body, "ok");

                reload.reload(&[next_a, site_b]).unwrap();
                let fresh_client = configured_client(&ca, true, &[b"http/1.1", b"h2"]);
                let fresh = connect(&fresh_client, addr, NAME_A).await.unwrap();
                assert_leaf(&fresh, &next);
                assert_group(&fresh, ROTATION_GROUP);
                assert_eq!(fresh.get_ref().1.alpn_protocol(), Some(b"h2".as_slice()));
                h2_get(&mut sender).await;
                stop.request_shutdown();
            };
            // The server drains the live HTTP/2 connection while its client sender is held.
            let (result, ()) = tokio::join!(driver, requests);
            result.unwrap();
        };
        let (result, ()) = tokio::join!(hosts.run_async(), exchange);
        result.unwrap();
    })
    .await
    .unwrap();
    assert_released(&handle);
}
