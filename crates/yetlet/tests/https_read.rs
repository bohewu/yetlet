#![cfg(all(feature = "https-read", not(target_arch = "wasm32")))]

use std::{net::SocketAddrV6, sync::Arc, time::Duration};

use hyper::http::HeaderValue;
use rustls::{RootCertStore, ServerConfig, pki_types::PrivatePkcs8KeyDer};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    time::{sleep, timeout},
};
use tokio_rustls::{TlsAcceptor, server::TlsStream};
use yetlet::https_read::{Client, Error, Response};

const PATH: &str = "/apps/test.App_1/status";
static AUTH: HeaderValue = HeaderValue::from_static("Bearer synthetic");
const WAIT: Duration = Duration::from_secs(5);

struct Peer {
    listener: TcpListener,
    tls: TlsAcceptor,
    roots: RootCertStore,
}

impl Peer {
    async fn new(san: &str) -> Self {
        let cert = rcgen::generate_simple_self_signed(vec![san.to_owned()]).unwrap();
        let mut roots = RootCertStore::empty();
        roots.add(cert.cert.der().clone()).unwrap();
        let tls =
            ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(
                    vec![cert.cert.der().clone()],
                    PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der()).into(),
                )
                .unwrap();
        Self {
            listener: TcpListener::bind("127.0.0.1:0").await.unwrap(),
            tls: TlsAcceptor::from(Arc::new(tls)),
            roots,
        }
    }

    fn client(&self) -> Client {
        Client::new(self.listener.local_addr().unwrap(), self.roots.clone()).unwrap()
    }

    async fn request(&self) -> TlsStream<TcpStream> {
        let stream = self
            .tls
            .accept(self.listener.accept().await.unwrap().0)
            .await
            .unwrap();
        let mut stream = BufReader::new(stream);
        let mut line = String::new();
        stream.read_line(&mut line).await.unwrap();
        assert_eq!(line, format!("GET {PATH} HTTP/1.1\r\n"));
        let mut headers = Vec::new();
        loop {
            line.clear();
            assert_ne!(stream.read_line(&mut line).await.unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            headers.push(line.trim_end().to_owned());
        }
        headers.sort();
        assert_eq!(
            headers,
            [
                "accept: application/json".to_owned(),
                "authorization: Bearer synthetic".to_owned(),
                format!("host: {}", self.listener.local_addr().unwrap()),
            ]
        );
        assert!(stream.buffer().is_empty());
        stream.into_inner()
    }

    async fn reply(
        &self,
        client: &Client,
        raw: &[u8],
        budget: Duration,
        limit: usize,
    ) -> (Response, TlsStream<TcpStream>) {
        let (result, stream) = tokio::join!(
            client.get(PATH, &AUTH, budget, limit),
            timeout(WAIT, async {
                let mut stream = self.request().await;
                stream.write_all(raw).await.unwrap();
                stream.flush().await.unwrap();
                stream
            })
        );
        (result.unwrap(), stream.unwrap())
    }
}

#[tokio::test]
async fn rejects_invalid_configuration_and_requests_before_connecting() {
    let peer = Peer::new("127.0.0.1").await;
    for addr in [
        "127.0.0.1:0",
        "192.0.2.1:443",
        "[2001:db8::1]:443",
        "[::ffff:127.0.0.1]:443",
        "[::1%1]:443",
    ] {
        assert!(matches!(
            Client::new(addr.parse().unwrap(), peer.roots.clone()),
            Err(Error::InvalidInput)
        ));
    }
    let flow = SocketAddrV6::new(std::net::Ipv6Addr::LOCALHOST, 443, 1, 0);
    assert!(matches!(
        Client::new(flow.into(), peer.roots.clone()),
        Err(Error::InvalidInput)
    ));
    for addr in ["10.0.0.1:443", "[::1]:443", "[fd00::1]:443"] {
        Client::new(addr.parse().unwrap(), peer.roots.clone()).unwrap();
    }
    assert!(matches!(
        Client::new(peer.listener.local_addr().unwrap(), RootCertStore::empty()),
        Err(Error::InvalidInput)
    ));
    let client = peer.client();
    for path in [
        "",
        "/",
        "relative",
        "//other",
        "https://other/x",
        "/a/",
        "/a//b",
        "/./a",
        "/a/..",
        "/%2f",
        "/a?b",
        "/a#b",
        "/u@host",
        "/a\\b",
        "/é",
    ] {
        assert_eq!(
            client.get(path, &AUTH, WAIT, 1).await.err(),
            Some(Error::InvalidInput)
        );
    }
    for (auth, duration, limit) in [
        (HeaderValue::from_static(""), WAIT, 1),
        (AUTH.clone(), Duration::ZERO, 1),
        (AUTH.clone(), Duration::MAX, 1),
        (AUTH.clone(), WAIT, 0),
    ] {
        assert_eq!(
            client.get(PATH, &auth, duration, limit).await.err(),
            Some(Error::InvalidInput)
        );
    }
    assert!(
        timeout(Duration::from_millis(20), peer.listener.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn rejects_wrong_root_or_ip_before_authorization() {
    let unrelated = Peer::new("127.0.0.1").await;
    for san in ["127.0.0.1", "127.0.0.2"] {
        let peer = Peer::new(san).await;
        let roots = if san == "127.0.0.1" {
            &unrelated.roots
        } else {
            &peer.roots
        };
        let client = Client::new(peer.listener.local_addr().unwrap(), roots.clone()).unwrap();
        let (result, handshake) = tokio::join!(
            client.get(PATH, &AUTH, WAIT, 1),
            timeout(WAIT, async {
                peer.tls
                    .accept(peer.listener.accept().await.unwrap().0)
                    .await
            })
        );
        assert_eq!(result.err(), Some(Error::Tls));
        assert!(handshake.unwrap().is_err());
    }
}

#[tokio::test]
async fn returns_redirect_and_denials_before_body_validation() {
    let peer = Peer::new("127.0.0.1").await;
    let client = peer.client();
    for status in [302, 401, 403] {
        let raw = format!(
            "HTTP/1.1 {status} Response\r\nLocation: /other\r\nContent-Type: a\r\nContent-Type: b\r\nContent-Length: 999999\r\n\r\n"
        );
        // Keep the socket open with no body until the caller sees the head.
        let (response, _stream) = peer.reply(&client, raw.as_bytes(), WAIT, 1).await;
        assert_eq!(response.status(), status);
        assert_eq!(response.headers()["location"], "/other");
        assert_eq!(
            response
                .headers()
                .get_all("content-type")
                .iter()
                .collect::<Vec<_>>(),
            ["a", "b"]
        );
        drop(response);
    }
}

#[tokio::test]
async fn exact_stream_limit_overflow_and_truncation() {
    let peer = Peer::new("127.0.0.1").await;
    let client = peer.client();
    let raw =
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n{}\r\n1\r\n \r\n0\r\n\r\n";
    for (limit, expected) in [(3, Ok(b"{} ".to_vec())), (2, Err(Error::TooLarge))] {
        let (response, _stream) = peer.reply(&client, raw, WAIT, limit).await;
        assert_eq!(response.body().await, expected);
    }
    let (response, mut stream) = peer
        .reply(
            &client,
            b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\n{}",
            WAIT,
            4,
        )
        .await;
    stream.shutdown().await.unwrap();
    assert_eq!(response.body().await, Err(Error::Body));
}

#[tokio::test]
async fn failed_exchange_is_not_retried() {
    let peer = Peer::new("127.0.0.1").await;
    let client = peer.client();
    let (result, closed) = tokio::join!(
        client.get(PATH, &AUTH, WAIT, 1),
        timeout(WAIT, async { drop(peer.request().await) })
    );
    closed.unwrap();
    assert_eq!(result.err(), Some(Error::Unreachable));
    assert!(
        timeout(Duration::from_millis(20), peer.listener.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn one_deadline_for_delayed_headers_and_body() {
    let peer = Peer::new("127.0.0.1").await;
    let client = peer.client();
    let (result, server) = tokio::join!(
        async {
            let response = client
                .get(PATH, &AUTH, Duration::from_millis(900), 1)
                .await
                .unwrap();
            assert_eq!(response.status(), 401);
            response.body().await
        },
        timeout(WAIT, async {
            let mut stream = peer.request().await;
            sleep(Duration::from_millis(550)).await;
            stream
                .write_all(b"HTTP/1.1 401 Denied\r\nContent-Length: 1\r\n\r\n")
                .await
                .unwrap();
            stream.flush().await.unwrap();
            sleep(Duration::from_millis(550)).await;
            let _ = stream.write_all(b"x").await;
        })
    );
    server.unwrap();
    assert_eq!(result, Err(Error::Timeout));
}

#[tokio::test]
async fn caller_delay_counts_even_for_a_ready_body() {
    let peer = Peer::new("127.0.0.1").await;
    let budget = Duration::from_millis(500);
    let (response, _stream) = peer
        .reply(
            &peer.client(),
            b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\nx",
            budget,
            1,
        )
        .await;
    sleep(budget).await;
    assert_eq!(response.body().await, Err(Error::Timeout));
}
