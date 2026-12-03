//! `controlled-daemon` binary (also serves the embedded Deadzone Studio UI).

use std::process::Command;
use std::time::Duration;

use anyhow::Context;
use controlled_daemon::settings::LaunchFlags;
use controlled_daemon::{build_router, shutdown_signal, AppState, DaemonConfig, Settings};
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

fn open_browser(url: &str) {
    #[cfg(target_os = "linux")]
    {
        let _ = Command::new("xdg-open").arg(url).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(url).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("cmd").args(["/C", "start", "", url]).spawn();
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();

    let mut flags = LaunchFlags::parse(std::env::args().skip(1));
    flags.open |= matches!(std::env::var("CONTROLLED_OPEN").ok().as_deref(), Some("1") | Some("true"));

    let cfg = DaemonConfig::from_env();
    let settings = Settings::load(&cfg.config_root);
    info!("controlled-daemon v{} on {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS);
    info!("profiles: {}", cfg.config_root.join("profiles").display());

    // Bind early so double-clicking the desktop app while already running simply opens the UI tab.
    let listener = match tokio::net::TcpListener::bind(cfg.bind).await {
        Ok(l) => l,
        Err(e) if (flags.open || flags.background) && e.kind() == std::io::ErrorKind::AddrInUse => {
            let url = format!("http://{}", cfg.bind);
            info!("daemon already running on {url}");
            if flags.opens_window(settings, true) {
                open_browser(&url);
            }
            return Ok(());
        }
        Err(e) => return Err(e).with_context(|| format!("binding {}", cfg.bind)),
    };
    let addr = listener.local_addr()?;
    let url = format!("http://{addr}");

    let state = AppState::new(cfg.config_root.clone(), cfg.engine.clone()).context("opening profile store")?;
    let status = state.engine().status();
    for w in &status.warnings {
        warn!("{w}");
    }

    // Only override embedded bundle if explicitly requested via CONTROLLED_WEB_DIR.
    let disk_dist = std::env::var("CONTROLLED_WEB_DIR").ok().map(std::path::PathBuf::from).filter(|p| p.join("index.html").is_file());
    let app = build_router(state.clone(), disk_dist);
    info!("listening on {url}");

    state.spawn_steam_sync();

    if flags.opens_window(settings, false) {
        open_browser(&url);
    }

    let signal_state = state.clone();
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            shutdown_signal().await;
            signal_state.begin_shutdown();
            info!("shutting down...");
        })
        .await?;

    if tokio::time::timeout(Duration::from_secs(3), state.shutdown()).await.is_err() {
        warn!("engine did not stop within 3s");
    }
    info!("bye");
    Ok(())
}
