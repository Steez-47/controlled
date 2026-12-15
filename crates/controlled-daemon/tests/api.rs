//! Integration tests for the REST API and WebSocket telemetry.

use std::path::PathBuf;
use std::time::Duration;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use axum::Router;
use controlled_daemon::{build_router, AppState, Host};
use controlled_driver::EngineConfig;
use futures_util::{SinkExt, StreamExt};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

fn temp_root(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("api-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn setup(name: &str) -> (AppState, Router) {
    let state = AppState::new(temp_root(name), EngineConfig { virtual_output: false, ..EngineConfig::default() })
        .expect("state");
    let app = build_router(state.clone(), None);
    (state, app)
}

async fn call(app: &Router, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    let body = match body {
        Some(v) => {
            req = req.header(header::CONTENT_TYPE, "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let v = serde_json::from_slice(&bytes).unwrap_or(Value::String(String::from_utf8_lossy(&bytes).into()));
    (status, v)
}

#[tokio::test]
async fn health() {
    let (state, app) = setup("health");
    let (st, v) = call(&app, Method::GET, "/api/health", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["status"], "ok");
    assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(v["os"], std::env::consts::OS);
    state.shutdown().await;
}

#[tokio::test]
async fn driver_status_and_virtual_toggle() {
    let (state, app) = setup("driver");
    let (st, v) = call(&app, Method::GET, "/api/driver/status", None).await;
    assert_eq!(st, StatusCode::OK);
    for k in [
        "platform",
        "uinput_available",
        "uinput_writable",
        "evdev_readable",
        "virtual_device_active",
        "virtual_device_name",
        "active_device_id",
        "exclusive_grab",
        "warnings",
        "setup_command",
    ] {
        assert!(v.get(k).is_some(), "missing {k}");
    }
    assert_eq!(v["virtual_device_name"], "Controlled Virtual Gamepad");
    assert_eq!(v["active_device_id"], "simulator");
    assert_eq!(v["virtual_device_active"], false);

    let (st, v) = call(&app, Method::POST, "/api/driver/virtual", Some(json!({ "enabled": false }))).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["virtual_device_active"], false);
    state.shutdown().await;
}

#[tokio::test]
async fn devices_and_select() {
    let (state, app) = setup("devices");
    let (st, v) = call(&app, Method::GET, "/api/devices", None).await;
    assert_eq!(st, StatusCode::OK);
    let devs = v["devices"].as_array().unwrap();
    let sim = devs.iter().find(|d| d["id"] == "simulator").expect("simulator listed");
    assert_eq!(sim["is_simulator"], true);
    assert_eq!(sim["name"], "Virtual Test Controller (Simulator)");
    for k in ["id", "name", "path", "vendor_id", "product_id", "is_simulator", "grabbed", "connected"] {
        assert!(sim.get(k).is_some(), "device.{k}");
    }

    let (st, v) = call(
        &app,
        Method::POST,
        "/api/devices/select",
        Some(json!({ "device_id": "simulator", "exclusive_grab": false })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["active_device_id"], "simulator");

    let (st, v) = call(
        &app,
        Method::POST,
        "/api/devices/select",
        Some(json!({ "device_id": "ffff:ffff:event999", "exclusive_grab": true })),
    )
    .await;
    assert!(st == StatusCode::NOT_FOUND || st == StatusCode::FORBIDDEN, "{st}");
    assert!(v["error"].is_string());
    state.shutdown().await;
}

#[tokio::test]
async fn profiles_crud_and_activate() {
    let (state, app) = setup("crud");
    let (st, v) = call(&app, Method::GET, "/api/profiles", None).await;
    assert_eq!(st, StatusCode::OK);
    let ids: Vec<&str> = v["profiles"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        [
            "steam-square",
            "smooth-squircle",
            "precision-circle",
            "axial-cross",
            "octagonal-gate",
            "diamond-l1",
            "anti-drift-relaxed",
            "ingame-deadzone-cancel",
            "aerial-precision",
            "diagonal-lock",
            "fast-flick-aggressive",
            "drift-rescue-ellipse"
        ]
    );
    assert_eq!(v["active_profile_id"], "steam-square");

    let (st, v) = call(&app, Method::GET, "/api/profiles/octagonal-gate", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["name"], "Octagonal 8-Way Gate");
    let (st, _) = call(&app, Method::GET, "/api/profiles/missing", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // Create (id derived from name).
    let mut p = v.clone();
    p["id"] = json!("");
    p["name"] = json!("My Custom");
    let (st, created) = call(&app, Method::POST, "/api/profiles", Some(p)).await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(created["id"], "my-custom");

    // Invalid id rejected.
    let mut bad = created.clone();
    bad["id"] = json!("../etc");
    let (st, _) = call(&app, Method::POST, "/api/profiles", Some(bad)).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Activate, then update → live-applied to the engine.
    let (st, v) = call(&app, Method::POST, "/api/profiles/my-custom/activate", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["active_profile_id"], "my-custom");
    assert_eq!(state.engine().profile().id, "my-custom");

    let mut upd = created.clone();
    upd["left_stick"]["inner_deadzone"] = json!(0.2);
    let (st, v) = call(&app, Method::PUT, "/api/profiles/my-custom", Some(upd)).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["left_stick"]["inner_deadzone"], 0.2);
    assert_eq!(state.engine().profile().left_stick.inner_deadzone, 0.2);

    // Persisted to disk.
    let file = state.store().root().join("profiles/my-custom.json");
    let on_disk: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    assert_eq!(on_disk["left_stick"]["inner_deadzone"], 0.2);

    // Delete active → falls back to the first preset.
    let (st, v) = call(&app, Method::DELETE, "/api/profiles/my-custom", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["active_profile_id"], "steam-square");
    assert_eq!(state.engine().profile().id, "steam-square");
    let (st, _) = call(&app, Method::DELETE, "/api/profiles/my-custom", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = call(&app, Method::POST, "/api/profiles/nope/activate", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    state.shutdown().await;
}

#[tokio::test]
async fn vdf_import_export() {
    let (state, app) = setup("vdf");
    let (st, v) = call(&app, Method::GET, "/api/profiles/axial-cross/export/vdf", None).await;
    assert_eq!(st, StatusCode::OK);
    let text = v["vdf_text"].as_str().unwrap().to_string();
    assert!(text.contains("\"controller_mappings\""));
    assert!(text.contains("\"deadzone_inner_radius\""));
    assert!(text.contains("\"output_antideadzone_value\""));

    let (st, imported) =
        call(&app, Method::POST, "/api/profiles/import/vdf", Some(json!({ "vdf_text": text, "name": "Imported Steam Config" })))
            .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(imported["id"], "imported-steam-config");
    assert_eq!(imported["name"], "Imported Steam Config");
    assert_eq!(imported["left_stick"]["anti_deadzone_shape"], "cross");
    assert!((imported["left_stick"]["anti_deadzone"].as_f64().unwrap() - 0.05).abs() < 1e-4);

    // Saved and listed; a second import gets a unique id.
    let (_, list) = call(&app, Method::GET, "/api/profiles", None).await;
    assert!(list["profiles"].as_array().unwrap().iter().any(|p| p["id"] == "imported-steam-config"));
    let raw = r#""controller_mappings" { "group" { "id" "0" "mode" "joystick_move" "settings" { "deadzone_inner_radius" "3276" } } }"#;
    let (st, second) = call(&app, Method::POST, "/api/profiles/import/vdf", Some(json!({ "vdf_text": raw, "name": "Imported Steam Config" }))).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(second["id"], "imported-steam-config-2");
    assert!((second["left_stick"]["inner_deadzone"].as_f64().unwrap() - 0.1).abs() < 1e-3);

    let (st, v) = call(&app, Method::POST, "/api/profiles/import/vdf", Some(json!({ "vdf_text": "\"a\" {" }))).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v["error"].as_str().unwrap().contains("VDF"));
    let (st, _) = call(&app, Method::GET, "/api/profiles/missing/export/vdf", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    state.shutdown().await;
}

#[tokio::test]
async fn simulator_input_reaches_telemetry() {
    let (state, app) = setup("sim");
    let (st, v) = call(
        &app,
        Method::POST,
        "/api/simulator/input",
        Some(json!({ "left_x": 0.0, "left_y": 1.0, "right_x": 0.0, "right_y": 0.0, "left_trigger": 0.0, "right_trigger": 1.0 })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["simulator_active"], true);

    let mut rx = state.engine().telemetry();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        tokio::time::timeout(Duration::from_secs(1), rx.changed()).await.unwrap().unwrap();
        let f = rx.borrow().clone();
        if f.left_stick.raw.y == 1.0 {
            assert!(f.left_stick.output.y > 0.99);
            assert!(f.right_trigger.output > 0.99);
            break;
        }
        assert!(tokio::time::Instant::now() < deadline);
    }
    state.shutdown().await;
}

#[tokio::test]
async fn unknown_api_and_cors() {
    let (state, app) = setup("misc");
    let (st, v) = call(&app, Method::GET, "/api/nope", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert!(v["error"].is_string());

    let req = Request::builder()
        .method(Method::OPTIONS)
        .uri("/api/profiles")
        .header(header::ORIGIN, "http://localhost:5173")
        .header(header::ACCESS_CONTROL_REQUEST_METHOD, "PUT")
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).unwrap(), "http://localhost:5173");

    let req = Request::builder()
        .method(Method::GET)
        .uri("/api/health")
        .header(header::ORIGIN, "https://evil.example")
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert!(resp.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).is_none());
    state.shutdown().await;
}

#[tokio::test]
async fn websocket_telemetry_and_client_messages() {
    let (state, app) = setup("ws");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws/telemetry")).await.unwrap();
    use tokio_tungstenite::tungstenite::Message;

    ws.send(Message::text(
        json!({ "type": "set_simulator_input", "left_x": 0.8, "left_y": 0.8, "right_x": 0.0, "right_y": 0.0, "left_trigger": 0.0, "right_trigger": 0.0 })
            .to_string(),
    ))
    .await
    .unwrap();

    let mut frames = 0;
    let started = tokio::time::Instant::now();
    let mut saw_input = false;
    while frames < 30 {
        let msg = tokio::time::timeout(Duration::from_secs(2), ws.next()).await.unwrap().unwrap().unwrap();
        let Message::Text(t) = msg else { continue };
        let v: Value = serde_json::from_str(&t).unwrap();
        assert_eq!(v["type"], "telemetry");
        assert_eq!(v["device_id"], "simulator");
        for k in ["timestamp_ms", "poll_rate_hz", "latency_us", "left_stick", "right_stick", "left_trigger", "right_trigger"] {
            assert!(v.get(k).is_some(), "frame.{k}");
        }
        if v["left_stick"]["raw"]["x"] == 0.8 {
            saw_input = true;
            assert_eq!(v["left_stick"]["rl"]["dodge_type"], "diagonal_front_right");
        }
        frames += 1;
    }
    assert!(saw_input, "simulator input never showed up in telemetry");
    // ~60 Hz: 30 frames should take roughly half a second (allow slack).
    let secs = started.elapsed().as_secs_f64();
    assert!(secs > 0.3 && secs < 2.0, "30 frames took {secs}s");

    // update_active_profile live-applies to the engine.
    let mut p = state.engine().profile();
    p.left_stick.invert_x = true;
    ws.send(Message::text(json!({ "type": "update_active_profile", "profile": p }).to_string())).await.unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while !state.engine().profile().left_stick.invert_x {
        assert!(tokio::time::Instant::now() < deadline, "profile not applied");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // Invalid messages get an error reply (skip interleaved telemetry frames).
    ws.send(Message::text(r#"{"type":"bogus"}"#)).await.unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(2), ws.next()).await.unwrap().unwrap().unwrap();
        if let Message::Text(t) = msg {
            let v: Value = serde_json::from_str(&t).unwrap();
            if v["type"] == "error" {
                break;
            }
        }
        assert!(tokio::time::Instant::now() < deadline, "no error reply");
    }
    // Debounced persistence writes the tuned profile to disk.
    tokio::time::sleep(Duration::from_millis(600)).await;
    let file = state.store().root().join(format!("profiles/{}.json", p.id));
    let on_disk: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    assert_eq!(on_disk["left_stick"]["invert_x"], true);

    state.shutdown().await;
    // Shutdown closes the socket.
    let closed = tokio::time::timeout(Duration::from_secs(2), async {
        while let Some(Ok(m)) = ws.next().await {
            if m.is_close() {
                return true;
            }
        }
        true
    })
    .await
    .unwrap_or(false);
    assert!(closed);
}

#[tokio::test]
async fn websocket_rejects_foreign_origin() {
    let (state, app) = setup("ws-origin");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let mut req = format!("ws://{addr}/ws/telemetry").into_client_request().unwrap();
    req.headers_mut().insert("Origin", "https://evil.example".parse().unwrap());
    assert!(tokio_tungstenite::connect_async(req).await.is_err());
    state.shutdown().await;
}

#[tokio::test]
async fn settings_persist_and_toggle_autostart_and_proton_hook() {
    let root = temp_root("settings");
    let steam = root.join("steam");
    let proton = steam.join("steamapps/common/Proton Test");
    std::fs::create_dir_all(&proton).unwrap();
    std::fs::write(proton.join("proton"), "").unwrap();
    std::fs::write(proton.join("toolmanifest.vdf"), "").unwrap();
    let host = || Host { autostart_dir: root.join("autostart"), steam_roots: vec![(steam.clone(), false)], steam_pid: |_| None };
    let cfg = EngineConfig { virtual_output: false, ..EngineConfig::default() };
    let state = AppState::with_host(root.join("config"), cfg.clone(), host()).expect("state");
    let app = build_router(state.clone(), None);

    let (st, v) = call(&app, Method::GET, "/api/settings", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["launch_at_login"], false);
    assert_eq!(v["start_in_background"], false);
    assert_eq!(v["disable_steam_input"], true);
    assert_eq!(v["steam"]["proton"][0]["installed"], false);

    let on = json!({ "launch_at_login": true, "start_in_background": true, "disable_steam_input": true });
    let (st, v) = call(&app, Method::PUT, "/api/settings", Some(on)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["launch_at_login"], true);
    assert_eq!(v["steam"]["proton"][0]["installed"], true);
    assert!(root.join("autostart/controlled.desktop").is_file());
    state.shutdown().await;

    // A restart keeps them; turning things off removes what was written.
    let state = AppState::with_host(root.join("config"), cfg, host()).expect("state");
    let app = build_router(state.clone(), None);
    let (_, v) = call(&app, Method::GET, "/api/settings", None).await;
    assert_eq!(v["start_in_background"], true);
    let off = json!({ "launch_at_login": false, "disable_steam_input": false });
    let (_, v) = call(&app, Method::PUT, "/api/settings", Some(off)).await;
    assert_eq!(v["launch_at_login"], false);
    assert_eq!(v["start_in_background"], true, "untouched keys stay");
    assert!(!proton.join("user_settings.py").exists());

    let (st, _) = call(&app, Method::PUT, "/api/settings", Some(json!({ "nonsense": true }))).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    let (st, _) = call(&app, Method::POST, "/api/steam-input/restart", None).await;
    assert!(st.is_client_error(), "a body-less cross-site POST is refused");
    state.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn anti_drift_settings_apply_and_persist() {
    let (state, app) = setup("anti-drift");
    let (st, v) = call(&app, Method::GET, "/api/anti-drift", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["config"]["left"]["level"], "off");
    assert_eq!(v["presets"].as_array().unwrap().len(), 5);

    let mut left = v["presets"][3].clone();
    left["rest_radius"] = json!(7.0);
    let (st, v) = call(&app, Method::PUT, "/api/anti-drift", Some(json!({ "left": left }))).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["config"]["left"]["level"], "strong");
    assert_eq!(v["config"]["left"]["rest_radius"], 0.5, "clamped");
    assert_eq!(v["config"]["right"]["level"], "off");
    assert_eq!(state.engine().anti_drift().left.rest_radius, 0.5);

    // No physical controller is selected in tests.
    let (st, _) = call(&app, Method::POST, "/api/anti-drift/measure", Some(json!({ "seconds": 2 }))).await;
    assert_eq!(st, StatusCode::CONFLICT);
    state.shutdown().await;

    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("api-anti-drift-{}", std::process::id()));
    let reopened = AppState::new(root, EngineConfig { virtual_output: false, ..EngineConfig::default() }).unwrap();
    assert_eq!(reopened.engine().anti_drift().left.rest_radius, 0.5);
    reopened.shutdown().await;
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn application_routes_follow_process_priority_and_restore_manual_profile() {
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    async fn wait_for(state: &AppState, id: &str) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
        while state.engine().profile().id != id {
            assert!(tokio::time::Instant::now() < deadline, "expected active profile {id}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(state.store().active_id(), id);
    }

    let (state, app) = setup("routing");
    let rocket = format!("RocketLeague-{}.exe", std::process::id());
    let track = format!("Trackmania-{}.exe", std::process::id());
    let rules = json!([
        {"process": rocket, "profile": "axial-cross"},
        {"process": track, "profile": "aerial-precision"}
    ]);
    let (status, body) = call(&app, Method::PUT, "/api/settings", Some(json!({"routes": rules}))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["routes"], rules);
    let (status, _) = call(&app, Method::PUT, "/api/settings", Some(json!({
        "routes": [{"process": "bad", "profile": "missing"}]
    }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let mut lower = Command::new("sleep").arg0(track).arg("30").spawn().unwrap();
    wait_for(&state, "aerial-precision").await;
    let mut higher = Command::new("sleep").arg0(rocket).arg("30").spawn().unwrap();
    wait_for(&state, "axial-cross").await;
    let root = state.store().root().to_owned();
    let mut late_edit = state.store().get("aerial-precision").unwrap().clone();
    late_edit.name = "Late edit".into();
    controlled_daemon::ws::apply_client_message(&state, &json!({
        "type": "update_active_profile", "only_if_active": true, "profile": late_edit
    }).to_string()).unwrap();
    assert_eq!(state.engine().profile().id, "axial-cross");
    let persisted = controlled_daemon::store::ProfileStore::open(root).unwrap();
    assert_eq!(persisted.get("aerial-precision").unwrap().name, "Late edit");
    assert_eq!(persisted.active_id(), "steam-square");
    assert_eq!(serde_json::to_value(persisted.routes()).unwrap(), rules);
    higher.kill().unwrap();
    higher.wait().unwrap();
    wait_for(&state, "aerial-precision").await;
    lower.kill().unwrap();
    lower.wait().unwrap();
    wait_for(&state, "steam-square").await;
    state.store().delete("axial-cross").unwrap();
    assert_eq!(state.store().routes().len(), 1);
    state.shutdown().await;
}
