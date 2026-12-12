//! # controlled-daemon
//!
//! Local HTTP + WebSocket API (see `docs/CONTRACT.md` §4) around the
//! real-time [`controlled_driver::Engine`], with JSON profile persistence and
//! static hosting of the built frontend (`web/dist`).

pub mod api;
pub mod drift;
pub mod game_setup;
mod routing;
pub mod settings;
pub mod steam_input;
pub mod store;
pub mod vdf_text;
pub mod ws;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::http::{header, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Router;
use controlled_driver::{AntiDriftConfig, Engine, EngineConfig};
use controlled_math::Profile;
use rust_embed::RustEmbed;
use tokio::sync::watch;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::services::{ServeDir, ServeFile};
use tracing::{info, warn};

#[derive(RustEmbed)]
#[folder = "../../web/dist"]
struct EmbeddedWeb;

async fn serve_embedded(uri: Uri) -> Response {
    let raw = uri.path().trim_start_matches('/');
    let path = if raw.is_empty() { "index.html" } else { raw };
    let file = EmbeddedWeb::get(path).or_else(|| EmbeddedWeb::get("index.html"));
    match file {
        Some(content) => {
            let mime = mime_guess::from_path(if EmbeddedWeb::get(path).is_some() { path } else { "index.html" })
                .first_or_octet_stream();
            (
                StatusCode::OK,
                [(header::CONTENT_TYPE, HeaderValue::from_str(mime.as_ref()).unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream")))],
                content.data,
            )
                .into_response()
        }
        None => api::no_frontend().await.into_response(),
    }
}

pub use store::ProfileStore;

pub use settings::Settings;

use crate::game_setup::PhysicalPad;
use crate::steam_input::SteamInput;

pub const DEFAULT_PORT: u16 = 47321;

/// How often the Steam Input setting is re-applied (new games, new Proton
/// versions, Steam having been closed).
const STEAM_SYNC_INTERVAL: Duration = Duration::from_secs(5);

/// The parts of the host the settings write to. Tests point these elsewhere.
pub struct Host {
    pub autostart_dir: PathBuf,
    pub steam_roots: Vec<(PathBuf, bool)>,
    pub steam_pid: fn(bool) -> Option<u32>,
}

impl Host {
    pub fn system() -> Self {
        Self {
            autostart_dir: settings::default_autostart_dir(),
            steam_roots: game_setup::steam_roots(),
            steam_pid: game_setup::steam_pid,
        }
    }
}

/// A partial update from `PUT /api/settings`.
#[derive(Debug, Default, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsChange {
    pub routes: Option<Vec<controlled_watcher::Rule>>,
    pub launch_at_login: Option<bool>,
    pub start_in_background: Option<bool>,
    pub disable_steam_input: Option<bool>,
}

/// Daemon configuration (from environment by default).
#[derive(Debug, Clone)]
pub struct DaemonConfig {
    pub bind: SocketAddr,
    /// Config root holding `profiles/` and `state.json`.
    pub config_root: PathBuf,
    /// Directory of the built frontend (served with SPA fallback if present).
    pub web_dist: Option<PathBuf>,
    pub engine: EngineConfig,
}

impl DaemonConfig {
    /// Read `CONTROLLED_PORT`, `CONTROLLED_HOST`, `CONTROLLED_CONFIG_DIR`,
    /// `CONTROLLED_WEB_DIR` and `CONTROLLED_VIRTUAL` (`0` disables output on start).
    pub fn from_env() -> Self {
        let port = std::env::var("CONTROLLED_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(DEFAULT_PORT);
        let host: IpAddr = std::env::var("CONTROLLED_HOST")
            .ok()
            .and_then(|h| h.parse().ok())
            .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
        let virtual_output = !matches!(
            std::env::var("CONTROLLED_VIRTUAL").ok().as_deref(),
            Some("0") | Some("false") | Some("off")
        );
        let auto_select_physical = !matches!(
            std::env::var("CONTROLLED_AUTO_SELECT").ok().as_deref(),
            Some("0") | Some("false") | Some("off")
        );
        Self {
            bind: SocketAddr::new(host, port),
            config_root: ProfileStore::default_root(),
            web_dist: find_web_dist(),
            engine: EngineConfig { virtual_output, auto_select_physical, ..EngineConfig::default() },
        }
    }
}

/// Locate `web/dist`: `$CONTROLLED_WEB_DIR`, `./web/dist`, next to the
/// executable, or the workspace this binary was built from.
pub fn find_web_dist() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(d) = std::env::var("CONTROLLED_WEB_DIR") {
        candidates.push(PathBuf::from(d));
    }
    candidates.push(PathBuf::from("web/dist"));
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("web/dist"));
            candidates.push(dir.join("../../web/dist"));
        }
    }
    candidates.push(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/dist")));
    candidates.into_iter().find(|p| p.join("index.html").is_file())
}

struct Inner {
    engine: Engine,
    store: Mutex<ProfileStore>,
    route_tx: watch::Sender<()>,
    /// Debounced persistence of live-tuned profiles (WS `update_active_profile`).
    persist_tx: watch::Sender<Option<Profile>>,
    shutdown_rx: watch::Receiver<bool>,
    shutdown_tx: watch::Sender<bool>,
    config_root: PathBuf,
    settings: Mutex<Settings>,
    autostart_dir: PathBuf,
    steam_input: SteamInput,
}

/// Shared application state (cheap to clone).
#[derive(Clone)]
pub struct AppState {
    inner: Arc<Inner>,
}

impl AppState {
    /// Open the profile store and start the engine with the active profile.
    /// Must be called inside a Tokio runtime.
    pub fn new(config_root: PathBuf, engine_cfg: EngineConfig) -> std::io::Result<Self> {
        Self::with_host(config_root, engine_cfg, Host::system())
    }

    pub fn with_host(config_root: PathBuf, engine_cfg: EngineConfig, host: Host) -> std::io::Result<Self> {
        let store = ProfileStore::open(&config_root)?;
        let settings = Settings::load(&config_root);
        let steam_input = SteamInput::new(host.steam_roots, &config_root, host.steam_pid);
        let engine = Engine::start(store.active(), engine_cfg);
        engine.set_shortcut_guard(settings.disable_steam_input);
        engine.set_anti_drift(drift::load(&config_root));
        let (persist_tx, persist_rx) = watch::channel(None);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let state = Self {
            inner: Arc::new(Inner {
                engine,
                store: Mutex::new(store),
                route_tx: watch::channel(()).0,
                persist_tx,
                shutdown_rx,
                shutdown_tx,
                config_root,
                settings: Mutex::new(settings),
                autostart_dir: host.autostart_dir,
                steam_input,
            }),
        };
        state.spawn_persister(persist_rx);
        #[cfg(target_os = "linux")]
        state.spawn_routing();
        Ok(state)
    }

    pub fn engine(&self) -> &Engine {
        &self.inner.engine
    }

    pub fn settings(&self) -> Settings {
        *self.inner.settings.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn launch_at_login(&self) -> bool {
        settings::autostart_enabled(&self.inner.autostart_dir)
    }

    pub fn steam_input(&self) -> &SteamInput {
        &self.inner.steam_input
    }

    /// Connected physical controllers, one entry per vendor/product.
    pub fn physical_pads(&self) -> Vec<PhysicalPad> {
        let mut pads: Vec<PhysicalPad> = self
            .engine()
            .devices()
            .into_iter()
            .filter(|d| !d.is_simulator && d.vendor_id != 0)
            .map(|d| PhysicalPad { vendor_id: d.vendor_id, product_id: d.product_id, name: d.name })
            .collect();
        pads.sort();
        pads.dedup_by(|a, b| a.vendor_id == b.vendor_id && a.product_id == b.product_id);
        pads
    }

    /// Persist and apply stick drift mitigation. Blocking.
    pub fn change_anti_drift(&self, config: AntiDriftConfig) -> std::io::Result<()> {
        let config = config.sanitized();
        // Serialises concurrent writers so disk and engine cannot disagree.
        let _guard = self.inner.settings.lock().unwrap_or_else(|e| e.into_inner());
        drift::save(&self.inner.config_root, &config)?;
        self.engine().set_anti_drift(config);
        Ok(())
    }

    /// Persist and apply a settings change. Blocking.
    pub fn change_settings(&self, change: SettingsChange) -> std::io::Result<()> {
        if let Some(routes) = change.routes {
            self.store().set_routes(routes)?;
        }
        if let Some(on) = change.launch_at_login {
            settings::set_autostart(&self.inner.autostart_dir, &settings::current_exe()?, on)?;
        }
        let next = {
            let mut current = self.inner.settings.lock().unwrap_or_else(|e| e.into_inner());
            let mut next = *current;
            next.start_in_background = change.start_in_background.unwrap_or(next.start_in_background);
            next.disable_steam_input = change.disable_steam_input.unwrap_or(next.disable_steam_input);
            next.save(&self.inner.config_root)?;
            *current = next;
            next
        };
        if change.disable_steam_input.is_some() {
            self.engine().set_shortcut_guard(next.disable_steam_input);
            self.sync_steam_input();
        }
        Ok(())
    }

    /// Apply the Steam Input setting to the system. Blocking.
    pub fn sync_steam_input(&self) -> Vec<String> {
        self.inner.steam_input.sync(self.settings().disable_steam_input, &self.physical_pads())
    }

    /// Keep the Steam Input setting applied until shutdown. Only the real
    /// daemon calls this, so tests never touch the host's Steam install.
    pub fn spawn_steam_sync(&self) {
        let state = self.clone();
        let mut shutdown = self.shutdown_signal();
        tokio::spawn(async move {
            let mut last_errors = Vec::new();
            loop {
                let s = state.clone();
                let errors = tokio::task::spawn_blocking(move || s.sync_steam_input()).await.unwrap_or_default();
                if errors != last_errors {
                    for e in &errors {
                        warn!("Steam Input setting: {e}");
                    }
                    last_errors = errors;
                }
                tokio::select! {
                    _ = tokio::time::sleep(STEAM_SYNC_INTERVAL) => {}
                    _ = shutdown.wait_for(|stop| *stop) => break,
                }
            }
        });
    }

    pub fn store(&self) -> MutexGuard<'_, ProfileStore> {
        self.inner.store.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Queue a profile for debounced saving.
    pub fn persist_later(&self, p: Profile) {
        self.inner.persist_tx.send_replace(Some(p));
    }

    fn spawn_persister(&self, mut rx: watch::Receiver<Option<Profile>>) {
        let weak = Arc::downgrade(&self.inner);
        tokio::spawn(async move {
            while rx.changed().await.is_ok() {
                tokio::time::sleep(Duration::from_millis(300)).await;
                let Some(p) = rx.borrow_and_update().clone() else { continue };
                let Some(inner) = weak.upgrade() else { break };
                let mut store = inner.store.lock().unwrap_or_else(|e| e.into_inner());
                if let Err(e) = store.save(p) {
                    warn!("failed to persist live-tuned profile: {e}");
                }
            }
        });
    }

    /// Flush pending saves (called on shutdown).
    pub fn flush(&self) {
        if let Some(p) = self.inner.persist_tx.borrow().clone() {
            if let Err(e) = self.store().save(p) {
                warn!("failed to persist profile on shutdown: {e}");
            }
        }
    }

    pub fn shutdown_signal(&self) -> watch::Receiver<bool> {
        self.inner.shutdown_rx.clone()
    }

    /// Signal WebSocket sessions to close (lets the HTTP server drain).
    pub fn begin_shutdown(&self) {
        self.inner.shutdown_tx.send_replace(true);
    }

    /// Stop WebSocket sessions, flush profiles, release the grab and destroy the virtual device.
    pub async fn shutdown(&self) {
        self.begin_shutdown();
        self.flush();
        self.inner.engine.shutdown().await;
    }
}

/// Only allow browser origins on this machine (the Vite dev server or the
/// daemon itself); arbitrary websites must not drive the local daemon.
pub fn is_local_origin(origin: &[u8]) -> bool {
    if origin == b"tauri://localhost" {
        return true;
    }
    let Ok(s) = std::str::from_utf8(origin) else { return false };
    let rest = s.strip_prefix("http://").or_else(|| s.strip_prefix("https://"));
    let Some(rest) = rest else { return false };
    let host = rest.split('/').next().unwrap_or("");
    let host = if host.starts_with('[') {
        host.split(']').next().map(|h| format!("{h}]")).unwrap_or_default()
    } else {
        host.split(':').next().unwrap_or("").to_string()
    };
    matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]") || host.ends_with(".localhost")
}

fn cors() -> CorsLayer {
    CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(|origin: &HeaderValue, _| is_local_origin(origin.as_bytes())))
        .allow_methods([Method::GET, Method::POST, Method::PUT, Method::DELETE, Method::OPTIONS])
        .allow_headers([axum::http::header::CONTENT_TYPE])
        .max_age(Duration::from_secs(3600))
}

/// Build the full router: REST API, WebSocket telemetry, static frontend (disk override or embedded).
pub fn build_router(state: AppState, web_dist: Option<PathBuf>) -> Router {
    let mut app = api::routes().merge(ws::routes()).with_state(state).layer(cors());
    match web_dist {
        Some(dist) => {
            info!("serving frontend from {}", dist.display());
            let index = dist.join("index.html");
            app = app.fallback_service(ServeDir::new(dist).fallback(ServeFile::new(index)));
        }
        None => {
            info!("serving embedded frontend bundle");
            app = app.fallback(serve_embedded);
        }
    }
    app
}

/// Resolve on SIGINT / SIGTERM.
pub async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => info!("SIGINT received"),
        _ = term => info!("SIGTERM received"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_origins() {
        assert!(is_local_origin(b"tauri://localhost"));
        assert!(!is_local_origin(b"tauri://localhost.invalid"));
        assert!(is_local_origin(b"http://localhost:5173"));
        assert!(is_local_origin(b"http://127.0.0.1:47321"));
        assert!(is_local_origin(b"http://[::1]:5173"));
        assert!(is_local_origin(b"http://app.localhost"));
        assert!(!is_local_origin(b"https://evil.example"));
        assert!(!is_local_origin(b"http://localhost.evil.example"));
        assert!(!is_local_origin(b"null"));
    }
}
