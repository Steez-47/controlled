#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
mod bridge;

use std::{
    io,
    net::{Ipv4Addr, SocketAddr},
    time::Duration,
};

use controlled_daemon::{build_router, settings::LaunchFlags, AppState, DaemonConfig, Settings};
use tauri::{async_runtime, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_updater::UpdaterExt;
use tokio::{net::TcpListener, sync::Mutex};

// Bind before opening the engine. A running systemd daemon keeps ownership of
// the pad, and closing the desktop must never tear down that service.
async fn start_engine(config: DaemonConfig) -> io::Result<(SocketAddr, Option<AppState>)> {
    let listener = match TcpListener::bind(config.bind).await {
        Ok(listener) => listener,
        Err(err) if err.kind() == io::ErrorKind::AddrInUse => {
            #[cfg(target_os = "linux")]
            let address = bridge::start(config.bind).await?;
            #[cfg(not(target_os = "linux"))]
            let address = config.bind;
            return Ok((address, None));
        }
        Err(err) => return Err(err),
    };
    let address = listener.local_addr()?;
    let state = AppState::new(config.config_root, config.engine)?;
    state.spawn_steam_sync();
    let router = build_router(state.clone(), None);
    let mut stop = state.shutdown_signal();
    async_runtime::spawn(async move {
        let serve = axum::serve(listener, router).with_graceful_shutdown(async move {
            let _ = stop.wait_for(|shutdown| *shutdown).await;
        });
        if let Err(e) = serve.await {
            eprintln!("Controlled daemon stopped: {e}");
        }
    });
    Ok((address, Some(state)))
}

fn supports_updates(app: &tauri::AppHandle) -> bool {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    return app.env().appimage.is_some();
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    false
}

const NIGHTLY_FEED: &str =
    "https://github.com/Steez-47/controlled/releases/download/nightly/latest.json";

fn expected_asset(version: &str, nightly: bool) -> String {
    let tag = if nightly {
        "nightly".to_owned()
    } else {
        format!("v{version}")
    };
    format!(
        "https://github.com/Steez-47/controlled/releases/download/{tag}/Controlled-x86_64.AppImage"
    )
}

// Only the channel crosses IPC. The stable feed and trusted key live in tauri.conf.json.
// Keep the staged version across webview reloads until the next process starts.
#[tauri::command]
async fn install_update(
    app: tauri::AppHandle,
    staged: tauri::State<'_, Mutex<Option<String>>>,
    nightly: bool,
) -> Result<Option<String>, String> {
    if !supports_updates(&app) {
        return Err("Updates require the Linux x86_64 AppImage.".into());
    }
    let mut version = staged.lock().await;
    if version.is_none() {
        let mut builder = app.updater_builder().timeout(Duration::from_secs(30));
        if nightly {
            builder = builder
                .endpoints(vec![tauri::Url::parse(NIGHTLY_FEED).unwrap()])
                .map_err(|e| e.to_string())?;
        }
        let updater = builder.build().map_err(|e| e.to_string())?;
        if let Some(mut update) = updater.check().await.map_err(|e| e.to_string())? {
            if update.download_url.as_str() != expected_asset(&update.version, nightly)
                || (!nightly && update.version.contains('-'))
            {
                return Err("Unexpected GitHub release for this update channel.".into());
            }
            update.timeout = Some(Duration::from_secs(600));
            // Tauri checks the signature and signed version before replacing the AppImage.
            update
                .download_and_install(|_, _| {}, || {})
                .await
                .map_err(|e| e.to_string())?;
            *version = Some(update.version);
        }
    }
    Ok(version.clone())
}

fn main() -> tauri::Result<()> {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            let flags = LaunchFlags::parse(args.into_iter().skip(1));
            if !flags.background && !flags.autostart {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.unminimize();
                    let _ = window.set_focus();
                }
            }
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(Mutex::new(None::<String>))
        .invoke_handler(tauri::generate_handler![install_update])
        .setup(|app| {
            let mut config = DaemonConfig::from_env();
            config.bind.set_ip(Ipv4Addr::LOCALHOST.into());
            let settings = Settings::load(&config.config_root);
            let flags = LaunchFlags::parse(std::env::args().skip(1));
            let (address, engine) = async_runtime::block_on(start_engine(config))?;
            let visible = !(flags.background || flags.autostart && settings.start_in_background);
            app.manage(engine);
            let version = &app.package_info().version;
            let updates = supports_updates(app.handle());
            WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title("Controlled")
                .decorations(false)
                .inner_size(1360., 880.)
                .min_inner_size(880., 620.)
                .visible(visible)
                .initialization_script(format!(
                    "window.controlledDesktop = {{origin:'http://{address}', version:'{version}', updates:{updates}}};"
                ))
                .build()?;
            Ok(())
        })
        .build(tauri::generate_context!())?
        .run(|app, event| {
            if let RunEvent::Exit = event {
                if let Some(state) = app.state::<Option<AppState>>().inner() {
                    async_runtime::block_on(state.shutdown());
                }
            }
        });
    Ok(())
}
