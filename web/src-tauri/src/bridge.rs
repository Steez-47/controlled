//! Older daemons only allow HTTP(S) loopback origins. Give the bundled
//! webview a fixed-upstream, loopback-only adapter for those installations.
//! Never load a remote daemon's HTML into a privileged webview.
use std::{io, net::SocketAddr};

use axum::{
    body::Body,
    extract::{Request, State},
    http::{header, HeaderValue, StatusCode},
    response::Response,
    routing::any,
    Router,
};
use hyper::{client::conn::http1, upgrade};
use hyper_util::rt::TokioIo;
use tokio::net::{TcpListener, TcpStream};

const ORIGIN: &str = "tauri://localhost";

pub async fn start(upstream: SocketAddr) -> io::Result<SocketAddr> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let addr = listener.local_addr()?;
    let router = Router::new()
        .route("/api/{*path}", any(forward))
        .route("/ws/telemetry", any(forward))
        .with_state(upstream);
    tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, router).await {
            eprintln!("Controlled desktop connection stopped: {e}");
        }
    });
    Ok(addr)
}

async fn forward(
    State(upstream): State<SocketAddr>,
    mut request: Request,
) -> Result<Response, StatusCode> {
    if request
        .headers()
        .get(header::ORIGIN)
        .map(HeaderValue::as_bytes)
        != Some(ORIGIN.as_bytes())
    {
        return Err(StatusCode::FORBIDDEN);
    }
    let stream = TcpStream::connect(upstream)
        .await
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    let (mut client, connection) = http1::handshake(TokioIo::new(stream))
        .await
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    tokio::spawn(connection.with_upgrades());
    let host = upstream.to_string();
    request
        .headers_mut()
        .insert(header::HOST, host.parse().unwrap());
    request
        .headers_mut()
        .insert(header::ORIGIN, format!("http://{host}").parse().unwrap());
    let downstream = upgrade::on(&mut request);
    let mut response = client
        .send_request(request)
        .await
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    if response.status() == StatusCode::SWITCHING_PROTOCOLS {
        let upstream = upgrade::on(&mut response);
        tokio::spawn(async move {
            if let Ok((a, b)) = tokio::try_join!(downstream, upstream) {
                let _ =
                    tokio::io::copy_bidirectional(&mut TokioIo::new(a), &mut TokioIo::new(b)).await;
            }
        });
    }
    response.headers_mut().insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static(ORIGIN),
    );
    Ok(response.map(Body::new))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::get;

    #[tokio::test]
    async fn forwards_only_desktop_origin_to_legacy_daemon() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let upstream = listener.local_addr().unwrap();
        let api = Router::new().route(
            "/api/health",
            get(move |request: Request| async move {
                assert_eq!(
                    request.headers()[header::ORIGIN],
                    format!("http://{upstream}")
                );
                StatusCode::OK
            }),
        );
        tokio::spawn(async move { axum::serve(listener, api).await.unwrap() });
        let address = start(upstream).await.unwrap();
        let stream = TcpStream::connect(address).await.unwrap();
        let (mut client, connection) = http1::handshake(TokioIo::new(stream)).await.unwrap();
        tokio::spawn(connection);
        for (origin, status) in [
            ("https://example.org", StatusCode::FORBIDDEN),
            (ORIGIN, StatusCode::OK),
        ] {
            let request = axum::http::Request::builder()
                .uri("/api/health")
                .header(header::ORIGIN, origin)
                .body(Body::empty())
                .unwrap();
            let result = client.send_request(request).await.unwrap();
            assert_eq!(result.status(), status);
            if status == StatusCode::OK {
                assert_eq!(
                    result.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
                    ORIGIN
                );
            }
        }
    }
}
