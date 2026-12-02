//! One Axum serving implementation for caller-runtime and owned-thread entry points.

use std::{
    future::{Future, poll_fn},
    io,
    net::SocketAddr,
};

use axum::{
    Router,
    serve::{Listener, ListenerExt},
};
use tokio::{net::TcpListener, sync::oneshot};

pub(super) async fn serve_router(
    listener: TcpListener,
    router: Router,
    shutdown: Option<oneshot::Receiver<()>>,
) -> io::Result<()> {
    serve_router_observed(listener, router, shutdown, None).await
}

pub(super) async fn serve_router_observed(
    listener: impl Listener<Addr = SocketAddr>,
    router: Router,
    shutdown: Option<oneshot::Receiver<()>>,
    initialized: Option<oneshot::Sender<()>>,
) -> io::Result<()> {
    let listener = ObservedListener {
        listener,
        initialized,
    };
    // Axum's TapIo supplies the listener's accepted address to ConnectInfo.
    let listener = listener.tap_io(|_| {});
    let server = axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    );
    match shutdown {
        Some(stop_rx) => server.with_graceful_shutdown(stopped(stop_rx)).await,
        None => server.await,
    }
}

async fn stopped(stop: oneshot::Receiver<()>) {
    let _ = stop.await;
}

#[cfg(all(feature = "web-tls", not(feature = "web-http2")))]
pub(super) async fn serve_tls_router(
    listener: super::tls::TlsListener,
    router: Router,
    stop: oneshot::Receiver<()>,
    initialized: oneshot::Sender<()>,
) -> io::Result<()> {
    use axum::{Extension, extract::ConnectInfo, serve::IncomingStream};
    use tower::{Layer, service_fn};

    use super::tls::{TlsListener, WebTlsConnectionInfo};

    let listener = ObservedListener {
        listener,
        initialized: Some(initialized),
    };
    let make_service = service_fn(
        move |incoming: IncomingStream<'_, ObservedListener<TlsListener>>| {
            let peer = ConnectInfo(*incoming.remote_addr());
            let tls = WebTlsConnectionInfo::from_stream(incoming.io());
            std::future::ready(Ok::<_, std::convert::Infallible>(
                Extension(peer).layer(Extension(tls).layer(router.clone())),
            ))
        },
    );
    axum::serve(listener, make_service)
        .with_graceful_shutdown(stopped(stop))
        .await
}

#[cfg(feature = "web-http2")]
pub(super) async fn serve_tls_router(
    listener: super::tls::TlsListener,
    router: Router,
    mut stop: oneshot::Receiver<()>,
    initialized: oneshot::Sender<()>,
) -> io::Result<()> {
    use axum::{Extension, extract::ConnectInfo};
    use hyper::server::conn::{http1, http2};
    use hyper_util::{
        rt::{TokioExecutor, TokioIo},
        service::TowerToHyperService,
    };
    use tokio::sync::watch;
    use tower::Layer;

    use super::tls::WebTlsConnectionInfo;

    let mut listener = ObservedListener {
        listener,
        initialized: Some(initialized),
    };
    let (drain, _) = watch::channel(());
    loop {
        let (stream, peer) = tokio::select! {
            biased;
            _ = &mut stop => break,
            connection = listener.accept() => connection,
        };
        let http2 = stream.get_ref().1.alpn_protocol() == Some(b"h2");
        let tls = WebTlsConnectionInfo::from_stream(&stream);
        let service = Extension(ConnectInfo(peer)).layer(Extension(tls).layer(router.clone()));
        let service = TowerToHyperService::new(service);
        let io = TokioIo::new(stream);
        let stopping = drain.subscribe();
        tokio::spawn(async move {
            if http2 {
                let connection =
                    http2::Builder::new(TokioExecutor::new()).serve_connection(io, service);
                drain_connection(connection, stopping, http2::Connection::graceful_shutdown).await;
            } else {
                let connection = http1::Builder::new()
                    .serve_connection(io, service)
                    .with_upgrades();
                drain_connection(
                    connection,
                    stopping,
                    http1::UpgradeableConnection::graceful_shutdown,
                )
                .await;
            }
        });
    }
    // Release the socket and unfinished handshakes before waiting for HTTP responses.
    drop(listener);
    let _ = drain.send(());
    drain.closed().await;
    Ok(())
}

#[cfg(feature = "web-http2")]
async fn drain_connection<C: Future>(
    connection: C,
    mut stopping: tokio::sync::watch::Receiver<()>,
    graceful_shutdown: impl FnOnce(std::pin::Pin<&mut C>),
) {
    let mut connection = std::pin::pin!(connection);
    tokio::select! {
        _ = &mut connection => {}
        _ = stopping.changed() => {
            graceful_shutdown(connection.as_mut());
            let _ = connection.await;
        }
    }
}

struct ObservedListener<L> {
    listener: L,
    initialized: Option<oneshot::Sender<()>>,
}

impl<L: Listener> Listener for ObservedListener<L> {
    type Io = L::Io;
    type Addr = L::Addr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        let initialized = &mut self.initialized;
        let accept = self.listener.accept();
        let mut accept = std::pin::pin!(accept);
        poll_fn(|cx| {
            // Delegate to the selected transport before reporting initialization.
            // The acknowledgment is sent only after real serving execution has
            // polled acceptance, never merely after constructing its future.
            let result = accept.as_mut().poll(cx);
            if let Some(initialized) = initialized.take() {
                let _ = initialized.send(());
            }
            result
        })
        .await
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        self.listener.local_addr()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::task::Poll;

    #[tokio::test]
    async fn initialization_requires_polling_the_real_serve_future() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (stop, stopping) = oneshot::channel();
        let (initialized, mut observed) = oneshot::channel();
        let mut server = Box::pin(serve_router_observed(
            listener,
            Router::new(),
            Some(stopping),
            Some(initialized),
        ));
        assert!(matches!(
            observed.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
        poll_fn(|cx| {
            assert!(server.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
        assert_eq!(observed.try_recv(), Ok(()));
        stop.send(()).unwrap();
        server.await.unwrap();
    }
}
