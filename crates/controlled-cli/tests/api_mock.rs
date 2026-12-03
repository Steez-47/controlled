//! `ApiClient` against a minimal in-process HTTP/1.1 mock of the daemon.

use std::sync::{Arc, Mutex};

use controlled_cli::client::ApiClient;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

type Log = Arc<Mutex<Vec<String>>>;

/// Serve canned responses; records "METHOD PATH BODY" for each request.
async fn mock_daemon() -> (String, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let log: Log = Arc::default();
    let log2 = log.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let log = log2.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                // Read headers, then Content-Length bytes of body.
                let (head_end, content_len) = loop {
                    let n = sock.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..pos]).to_lowercase();
                        let len = head
                            .lines()
                            .find_map(|l| {
                                l.strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                            })
                            .unwrap_or(0);
                        break (pos + 4, len);
                    }
                };
                while buf.len() < head_end + content_len {
                    let n = sock.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
                let body = String::from_utf8_lossy(&buf[head_end..]).to_string();
                let mut parts = head.split_whitespace();
                let (method, path) = (
                    parts.next().unwrap_or("").to_string(),
                    parts.next().unwrap_or("").to_string(),
                );
                log.lock()
                    .unwrap()
                    .push(format!("{method} {path} {body}").trim_end().to_string());

                let (status, json) = match (method.as_str(), path.as_str()) {
                    ("GET", "/api/health") => ("200 OK", r#"{"status":"ok","version":"0.1.0","os":"linux"}"#.to_string()),
                    ("GET", "/api/profiles") => (
                        "200 OK",
                        r#"{"profiles":[{"id":"rl-native-cross","name":"Native"},{"id":"rl-pro-square","name":"Pro"}],"active_profile_id":"rl-native-cross"}"#.to_string(),
                    ),
                    ("POST", "/api/profiles/rl-pro-square/activate") => {
                        ("200 OK", r#"{"status":"ok","active_profile_id":"rl-pro-square"}"#.to_string())
                    }
                    ("POST", "/api/profiles/import/vdf") => {
                        ("200 OK", r#"{"id":"my-steam","name":"My Steam","description":""}"#.to_string())
                    }
                    ("GET", "/api/profiles/rl-pro-square/export/vdf") => {
                        ("200 OK", r#"{"vdf_text":"\"controller_mappings\"\n{\n}\n"}"#.to_string())
                    }
                    ("POST", "/api/devices/select") => (
                        "200 OK",
                        r#"{"platform":"linux","active_device_id":"event7","exclusive_grab":true,"warnings":[]}"#.to_string(),
                    ),
                    _ => ("404 Not Found", r#"{"error":"profile 'nope' not found"}"#.to_string()),
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}",
                    json.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{addr}/"), log)
}

#[tokio::test]
async fn client_speaks_the_contract() {
    let (url, log) = mock_daemon().await;
    let api = ApiClient::new(&url).unwrap();

    assert_eq!(api.health().await.unwrap().status, "ok");
    let p = api.profiles().await.unwrap();
    assert_eq!(p.active_profile_id, "rl-native-cross");
    assert_eq!(p.profiles.len(), 2);

    api.activate_profile("rl-pro-square").await.unwrap();
    let imported = api
        .import_vdf("\"controller_mappings\" {}", Some("My Steam"))
        .await
        .unwrap();
    assert_eq!(imported.id, "my-steam");
    assert!(api
        .export_vdf("rl-pro-square")
        .await
        .unwrap()
        .starts_with("\"controller_mappings\""));
    let st = api.select_device("event7", true).await.unwrap();
    assert!(st.exclusive_grab);

    let err = api.activate_profile("nope").await.unwrap_err().to_string();
    assert!(
        err.contains("404") && err.contains("profile 'nope' not found"),
        "{err}"
    );

    let log = log.lock().unwrap().clone();
    assert!(
        log.contains(&"POST /api/profiles/rl-pro-square/activate".to_string()),
        "{log:?}"
    );
    assert!(log
        .iter()
        .any(|l| l.starts_with("POST /api/profiles/import/vdf")
            && l.contains(r#""name":"My Steam""#)));
    assert!(log.iter().any(
        |l| l.starts_with("POST /api/devices/select") && l.contains(r#""exclusive_grab":true"#)
    ));
}

#[tokio::test]
async fn unreachable_daemon_gives_hint() {
    // Bind then drop to get a port that refuses connections.
    let port = TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let api = ApiClient::new(&format!("127.0.0.1:{port}")).unwrap();
    let err = api.health().await.unwrap_err().to_string();
    assert!(err.contains("cannot reach the Controlled daemon"), "{err}");
    assert!(err.contains("systemctl --user start controlled-daemon"));
}
