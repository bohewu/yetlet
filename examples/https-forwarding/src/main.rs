use std::{error::Error, future::poll_fn, io, net::SocketAddr, time::Duration};

use axum::{
    body::Body,
    extract::State,
    http::{HeaderMap, StatusCode, header::HOST},
    response::Response,
};
use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, IsCa, KeyPair};
use reqwest::{Certificate, Client, redirect::Policy};
use yetlet::{
    HostGroup,
    composition::StartStatus,
    web::{App, WebHandle, WebHost, WebTls},
};

const LOOPBACK: &str = "127.0.0.1:0";
const ORIGIN_A: &str = "one.origin.test";
const ORIGIN_B: &str = "two.origin.test";
const DEADLINE: Duration = Duration::from_secs(10);

#[derive(Clone)]
struct Gateway {
    client: Client,
    a: WebHandle,
    b: WebHandle,
}

async fn forward(
    State(gateway): State<Gateway>,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    // Only the application selects the TLS name, port and request target.
    let mut hosts = headers.get_all(HOST).iter();
    let (name, origin) = match (hosts.next().map(|v| v.as_bytes()), hosts.next()) {
        (Some(b"a.test"), None) => (ORIGIN_A, gateway.a),
        (Some(b"b.test"), None) => (ORIGIN_B, gateway.b),
        _ => return Err(StatusCode::MISDIRECTED_REQUEST),
    };
    let address = origin.local_addr().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let response = gateway
        .client
        .get(format!("https://{name}:{}/", address.port()))
        .send()
        .await
        .map_err(|error| {
            if error.is_timeout() {
                StatusCode::GATEWAY_TIMEOUT
            } else {
                StatusCode::BAD_GATEWAY
            }
        })?;

    let status = response.status();
    let mut output = Response::new(Body::from_stream(response.bytes_stream()));
    *output.status_mut() = status;
    Ok(output)
}

type Authority = CertifiedIssuer<'static, KeyPair>;

fn authority() -> Result<Authority, rcgen::Error> {
    let mut params = CertificateParams::default();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    CertifiedIssuer::self_signed(params, KeyPair::generate()?)
}

fn upstream(ca: &Authority, name: &str, app: App) -> Result<WebHost, Box<dyn Error>> {
    let key = KeyPair::generate()?;
    let leaf = CertificateParams::new(vec![name.to_owned()])?.signed_by(&key, ca)?;
    let tls = WebTls::fixed(leaf.pem().as_bytes(), key.serialize_pem().as_bytes())?;
    Ok(app.into_host().with_address(LOOPBACK).with_tls(tls))
}

async fn serve(
    ca: &Authority,
    a: WebHost,
    b: WebHost,
    deadline: Duration,
    until: impl AsyncFnOnce(SocketAddr) -> io::Result<()>,
) -> Result<(), Box<dyn Error>> {
    let loopback = LOOPBACK.parse()?;
    let client = Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(Policy::none())
        .use_rustls_tls()
        .tls_built_in_root_certs(false)
        .add_root_certificate(Certificate::from_der(ca.der())?)
        .resolve(ORIGIN_A, loopback)
        .resolve(ORIGIN_B, loopback)
        .timeout(deadline)
        .build()?;
    let gateway = App::new()
        .get("/", forward)
        .with_state(Gateway {
            client,
            a: a.handle(),
            b: b.handle(),
        })
        .into_host()
        .with_address(LOOPBACK);
    let handle = gateway.handle();
    let mut hosts = HostGroup::new()
        .with_host(a)
        .with_host(b)
        .with_host(gateway)
        .build()?;

    let stop = hosts.shutdown_handle();
    let mut result = Ok(());
    if poll_fn(|cx| hosts.poll_start(cx)).await == StartStatus::Running {
        let address = handle.local_addr().expect("bound gateway");
        tokio::select! {
            outcome = until(address) => {
                result = outcome;
                stop.request_shutdown();
            }
            outcome = hosts.run_async() => return Err(io::Error::other(
                outcome.err().map_or("unexpected shutdown".to_owned(), |e| e.to_string())
            ).into()),
        }
    }
    hosts
        .run_async()
        .await
        .map_err(|e| io::Error::other(e.to_string()))?;
    Ok(result?)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let ca = authority()?;
    let a = upstream(&ca, ORIGIN_A, App::new().get("/", || async { "from A\n" }))?;
    let b = upstream(&ca, ORIGIN_B, App::new().get("/", || async { "from B\n" }))?;
    serve(&ca, a, b, DEADLINE, async |address| {
        println!("GET http://{address}/ with Host a.test or b.test (Ctrl-C to stop)");
        tokio::signal::ctrl_c().await
    })
    .await
}

#[cfg(test)]
mod tests;
