use std::net::SocketAddr;
use yetlet::web::prelude::*;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mode = args.next();
    if args.next().is_some() {
        return Err("Expected at most one mode".into());
    }
    #[cfg(feature = "openapi")]
    if mode.as_deref() == Some("--export-openapi") {
        println!("{}", yetlet_rest_api::openapi().to_pretty_json()?);
        return Ok(());
    }
    let listen =
        std::env::var("YETLET_REST_LISTEN").unwrap_or_else(|_| "127.0.0.1:3001".to_owned());
    let address: SocketAddr = listen.parse()?;
    let app = match mode.as_deref() {
        None => yetlet_rest_api::app(),
        #[cfg(feature = "swagger-ui")]
        Some("--keycloak") => yetlet_rest_api::keycloak::app(address).await?,
        Some(_) => return Err("Unknown mode or required feature disabled".into()),
    };
    if address.port() == 0 {
        // Native listener ownership exposes the OS-selected port.
        let listener = tokio::net::TcpListener::bind(address).await?;
        let actual = listener.local_addr()?;
        println!("Yetlet REST sample on http://{actual}");
        axum::serve(listener, app).await?;
    } else {
        println!("Yetlet REST sample on http://{address}");
        App::from_router(app).serve_on(address).await?;
    }
    Ok(())
}
