//! REST endpoints (contract §4 "REST Endpoints").

use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use controlled_driver::{
    analyze_drift, AntiDriftConfig, AntiDriftStick, DriftLevel, DriverError, SimulatorInput, SIMULATOR_DEVICE_ID,
};
use controlled_math::{export_vdf, import_vdf, Profile};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::game_setup::{self, ApplyError, ApplyRequest, EngineFacts};
use crate::store::valid_id;
use crate::{AppState, SettingsChange};

/// JSON error response: `{ "error": "..." }`.
#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub message: String,
}

impl ApiError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self { status, message: message.into() }
    }
    fn not_found(what: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, what)
    }
    fn bad_request(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, msg)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.message }))).into_response()
    }
}

impl From<std::io::Error> for ApiError {
    fn from(e: std::io::Error) -> Self {
        let status = match e.kind() {
            std::io::ErrorKind::NotFound => StatusCode::NOT_FOUND,
            std::io::ErrorKind::InvalidInput => StatusCode::BAD_REQUEST,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self::new(status, e.to_string())
    }
}

impl From<DriverError> for ApiError {
    fn from(e: DriverError) -> Self {
        let status = match &e {
            DriverError::DeviceNotFound(_) => StatusCode::NOT_FOUND,
            DriverError::PermissionDenied(_) => StatusCode::FORBIDDEN,
            DriverError::Unsupported(_) => StatusCode::NOT_IMPLEMENTED,
            DriverError::Disconnected(_) => StatusCode::GONE,
            DriverError::EngineStopped => StatusCode::SERVICE_UNAVAILABLE,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self::new(status, e.to_string())
    }
}

type ApiResult<T> = Result<T, ApiError>;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/driver/status", get(driver_status))
        .route("/api/driver/virtual", post(driver_virtual))
        .route("/api/devices", get(devices))
        .route("/api/devices/select", post(select_device))
        .route("/api/simulator/input", post(simulator_input))
        .route("/api/profiles", get(list_profiles).post(create_profile))
        .route("/api/profiles/import/vdf", post(import_vdf_route))
        .route("/api/profiles/{id}", get(get_profile).put(update_profile).delete(delete_profile))
        .route("/api/profiles/{id}/activate", post(activate_profile))
        .route("/api/profiles/{id}/export/vdf", get(export_vdf_route))
        .route("/api/hid/devices", get(hid_devices))
        .route("/api/layers/presets", get(layer_presets))
        .route("/api/game-setup", get(game_setup_report))
        .route("/api/game-setup/apply", post(game_setup_apply))
        .route("/api/settings", get(get_settings).put(put_settings))
        .route("/api/anti-drift", get(get_anti_drift).put(put_anti_drift))
        .route("/api/anti-drift/measure", post(measure_anti_drift))
        .route("/api/steam-input/restart", post(steam_input_restart))
        .route("/api/{*rest}", axum::routing::any(api_not_found))
}

async fn api_not_found() -> ApiError {
    ApiError::not_found("unknown API endpoint")
}

/// Fallback when `web/dist` has not been built.
pub async fn no_frontend() -> impl IntoResponse {
    (
        StatusCode::NOT_FOUND,
        "Controlled daemon is running, but the frontend is not built (web/dist missing). \
         Build it with `npm run build` in web/, or use the Vite dev server.",
    )
}

async fn health() -> Json<Value> {
    Json(json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
    }))
}

async fn driver_status(State(s): State<AppState>) -> Json<Value> {
    Json(serde_json::to_value(s.engine().status()).unwrap_or_default())
}

#[derive(Deserialize)]
struct VirtualBody {
    enabled: bool,
}

/// Always returns the resulting driver status; a failure to create the
/// virtual pad shows up as `virtual_device_active: false` plus a warning.
async fn driver_virtual(State(s): State<AppState>, Json(body): Json<VirtualBody>) -> ApiResult<Json<Value>> {
    let status = match s.engine().set_virtual_output(body.enabled).await {
        Ok(st) => st,
        Err(DriverError::EngineStopped) => return Err(DriverError::EngineStopped.into()),
        Err(_) => s.engine().status(),
    };
    Ok(Json(serde_json::to_value(status).unwrap_or_default()))
}

async fn devices(State(s): State<AppState>) -> Json<Value> {
    let engine = s.engine().clone();
    let devices = tokio::task::spawn_blocking(move || engine.devices()).await.unwrap_or_default();
    Json(json!({ "devices": devices }))
}

#[derive(Deserialize)]
struct SelectBody {
    device_id: String,
    #[serde(default)]
    exclusive_grab: bool,
}

async fn select_device(State(s): State<AppState>, Json(body): Json<SelectBody>) -> ApiResult<Json<Value>> {
    let status = s.engine().select_device(&body.device_id, body.exclusive_grab).await?;
    Ok(Json(serde_json::to_value(status).unwrap_or_default()))
}

async fn simulator_input(State(s): State<AppState>, Json(input): Json<SimulatorInput>) -> Json<Value> {
    s.engine().set_simulator_input(input);
    let active = s.engine().runtime().active_device_id == SIMULATOR_DEVICE_ID;
    Json(json!({ "status": "ok", "simulator_active": active, "input": s.engine().simulator_input() }))
}

async fn list_profiles(State(s): State<AppState>) -> Json<Value> {
    let store = s.store();
    Json(json!({ "profiles": store.list(), "active_profile_id": store.active_id() }))
}

async fn get_profile(State(s): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Profile>> {
    s.store().get(&id).cloned().map(Json).ok_or_else(|| ApiError::not_found(format!("profile '{id}' not found")))
}

/// Save a profile; live-apply it if it is the active one.
fn save_and_apply(s: &AppState, profile: Profile) -> ApiResult<Profile> {
    let mut store = s.store();
    let saved = store.save(profile)?;
    if store.active_id() == saved.id {
        s.engine().set_profile(saved.clone());
    }
    Ok(saved)
}

async fn create_profile(State(s): State<AppState>, Json(mut p): Json<Profile>) -> ApiResult<(StatusCode, Json<Profile>)> {
    if p.name.trim().is_empty() {
        p.name = "Untitled Profile".into();
    }
    if p.id.trim().is_empty() {
        p.id = s.store().unique_id(&p.name);
    }
    if !valid_id(&p.id) {
        return Err(ApiError::bad_request(format!(
            "invalid profile id '{}': use lowercase letters, digits, '-' or '_'",
            p.id
        )));
    }
    let saved = save_and_apply(&s, p)?;
    Ok((StatusCode::CREATED, Json(saved)))
}

async fn update_profile(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(mut p): Json<Profile>,
) -> ApiResult<Json<Profile>> {
    if !valid_id(&id) {
        return Err(ApiError::bad_request(format!("invalid profile id '{id}'")));
    }
    p.id = id;
    Ok(Json(save_and_apply(&s, p)?))
}

async fn delete_profile(State(s): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let mut store = s.store();
    let was_active = store.active_id() == id;
    if !store.delete(&id)? {
        return Err(ApiError::not_found(format!("profile '{id}' not found")));
    }
    if was_active {
        s.engine().set_profile(store.active());
    }
    Ok(Json(json!({ "status": "ok", "deleted": id, "active_profile_id": store.active_id() })))
}

async fn activate_profile(State(s): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let mut store = s.store();
    let p = store.set_active(&id)?;
    s.engine().set_profile(p.clone());
    Ok(Json(json!({ "status": "ok", "active_profile_id": id, "profile": p })))
}

#[derive(Deserialize)]
struct ImportBody {
    vdf_text: String,
    #[serde(default)]
    name: Option<String>,
}

/// Parse a Steam `.vdf`, save it as a new profile and return it.
async fn import_vdf_route(State(s): State<AppState>, Json(body): Json<ImportBody>) -> ApiResult<Json<Profile>> {
    let name = body.name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| "Imported Steam Config".into());
    let mut p = import_vdf(&body.vdf_text, &name)
        .map_err(|e| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, format!("invalid VDF: {e}")))?;
    let mut store = s.store();
    p.id = store.unique_id(&name);
    Ok(Json(store.save(p)?))
}

async fn export_vdf_route(State(s): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let store = s.store();
    let p = store.get(&id).ok_or_else(|| ApiError::not_found(format!("profile '{id}' not found")))?;
    Ok(Json(json!({ "vdf_text": export_vdf(p) })))
}

async fn hid_devices() -> ApiResult<Json<Value>> {
    let devices = tokio::task::spawn_blocking(controlled_hid::enumerate_hidraw_controllers)
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;
    Ok(Json(json!({ "devices": devices })))
}

async fn layer_presets() -> Json<Value> {
    let presets = controlled_layers::builtin_layer_presets();
    Json(json!({ "presets": presets }))
}

/// What the engine knows about controllers, for the game-setup checks.
fn engine_facts(s: &AppState) -> EngineFacts {
    let status = s.engine().status();
    let physical = s.physical_pads();
    EngineFacts {
        proton_hook: s.settings().disable_steam_input && s.steam_input().hooked(&physical),
        physical,
        virtual_active: status.virtual_device_active,
        grabbed: status.exclusive_grab,
        active_is_physical: status.active_device_id != SIMULATOR_DEVICE_ID,
    }
}

/// Rocket League / Steam / Proton duplicate-controller diagnostics.
async fn game_setup_report(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    let report = tokio::task::spawn_blocking(move || game_setup::report(&engine_facts(&s)))
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(serde_json::to_value(report).unwrap_or_default()))
}

/// Write the hide-duplicates launch options (and disable Steam Input) into Steam's config.
async fn game_setup_apply(State(s): State<AppState>, body: Option<Json<ApplyRequest>>) -> ApiResult<Json<Value>> {
    let req = body.map(|Json(b)| b).unwrap_or(ApplyRequest { restart_steam: false, disable_steam_input: true });
    let st = s.clone();
    let (result, report) = tokio::task::spawn_blocking(move || {
        let facts = engine_facts(&st);
        let result = game_setup::apply(&facts, &req);
        (result, game_setup::report(&facts))
    })
    .await
    .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    match result {
        Ok(r) => Ok(Json(json!({ "status": "ok", "result": r, "report": report }))),
        Err(e) => {
            let status = match e {
                ApplyError::SteamRunning | ApplyError::GameRunning(_) => StatusCode::CONFLICT,
                ApplyError::NotFound(_) => StatusCode::NOT_FOUND,
                ApplyError::Failed(_) => StatusCode::INTERNAL_SERVER_ERROR,
            };
            Err(ApiError::new(status, e.to_string()))
        }
    }
}

impl From<ApplyError> for ApiError {
    fn from(e: ApplyError) -> Self {
        let status = match e {
            ApplyError::SteamRunning | ApplyError::GameRunning(_) => StatusCode::CONFLICT,
            ApplyError::NotFound(_) => StatusCode::NOT_FOUND,
            ApplyError::Failed(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self::new(status, e.to_string())
    }
}

/// Run blocking filesystem / process work off the async runtime.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> ApiResult<T> {
    tokio::task::spawn_blocking(f).await.map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

fn settings_view(s: &AppState) -> Value {
    let settings = s.settings();
    json!({
        "routes": cfg!(target_os = "linux").then(|| s.store().routes().to_vec()),
        "launch_at_login": s.launch_at_login(),
        "autostart_supported": cfg!(target_os = "linux"),
        "start_in_background": settings.start_in_background,
        "disable_steam_input": settings.disable_steam_input,
        "steam": s.steam_input().report(settings.disable_steam_input, &s.physical_pads()),
    })
}

async fn get_settings(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(blocking(move || settings_view(&s)).await?))
}

/// Change any subset of the settings and apply them straight away.
async fn put_settings(State(s): State<AppState>, Json(change): Json<SettingsChange>) -> ApiResult<Json<Value>> {
    let view = blocking(move || s.change_settings(change).map(|()| settings_view(&s))).await??;
    Ok(Json(view))
}

fn anti_drift_view(s: &AppState) -> Value {
    use DriftLevel::*;
    let presets = [Off, Light, Medium, Strong, Maximum].map(AntiDriftStick::preset);
    json!({
        "config": s.engine().anti_drift(),
        "presets": presets,
    })
}

async fn get_anti_drift(State(s): State<AppState>) -> Json<Value> {
    Json(anti_drift_view(&s))
}

async fn put_anti_drift(State(s): State<AppState>, Json(config): Json<AntiDriftConfig>) -> ApiResult<Json<Value>> {
    let view = blocking(move || s.change_anti_drift(config).map(|()| anti_drift_view(&s))).await??;
    Ok(Json(view))
}

#[derive(Deserialize)]
struct MeasureBody {
    seconds: f64,
}

/// Watch the physical sticks for a few seconds and report how they drift.
async fn measure_anti_drift(State(s): State<AppState>, Json(body): Json<MeasureBody>) -> ApiResult<Json<Value>> {
    let runtime = s.engine().runtime();
    if runtime.active_device_id == SIMULATOR_DEVICE_ID || !runtime.active_device_connected {
        return Err(ApiError::new(StatusCode::CONFLICT, "Connect a physical controller to run the drift test."));
    }
    let length = Duration::from_secs_f64(if body.seconds.is_finite() { body.seconds.clamp(2.0, 20.0) } else { 8.0 });
    let mut telemetry = s.engine().telemetry();
    let start = Instant::now();
    let (mut left, mut right) = (Vec::new(), Vec::new());
    while start.elapsed() < length {
        if tokio::time::timeout(Duration::from_secs(1), telemetry.changed()).await.is_err() {
            break;
        }
        let frame = telemetry.borrow_and_update();
        left.push((start.elapsed(), frame.left_stick.raw));
        right.push((start.elapsed(), frame.right_stick.raw));
    }
    Ok(Json(json!({ "left": analyze_drift(&left), "right": analyze_drift(&right) })))
}

#[derive(Deserialize)]
struct RestartBody {
    /// A JSON body is required so other websites cannot send this request.
    confirm: bool,
}

/// Exit Steam, write the per-game settings, start Steam again.
async fn steam_input_restart(State(s): State<AppState>, Json(body): Json<RestartBody>) -> ApiResult<Json<Value>> {
    if !body.confirm {
        return Err(ApiError::bad_request("confirm must be true"));
    }
    let view = blocking(move || {
        let enabled = s.settings().disable_steam_input;
        s.steam_input().restart_and_apply(enabled, &s.physical_pads()).map(|()| settings_view(&s))
    })
    .await??;
    Ok(Json(view))
}
