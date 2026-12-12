//! WebSocket telemetry (`/ws/telemetry`): server pushes ~60 Hz frames and
//! accepts `set_simulator_input` / `update_active_profile` messages.

use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use controlled_driver::SimulatorInput;
use controlled_math::Profile;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::json;
use tracing::debug;

use crate::store::valid_id;
use crate::{is_local_origin, AppState};

/// Telemetry push period (~60 Hz).
pub const FRAME_INTERVAL: Duration = Duration::from_micros(16_667);

pub fn routes() -> Router<AppState> {
    Router::new().route("/ws/telemetry", get(ws_handler))
}

/// Client → server messages.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    SetSimulatorInput(SimulatorInput),
    UpdateActiveProfile {
        profile: Box<Profile>,
        #[serde(default)]
        only_if_active: bool,
    },
}

async fn ws_handler(State(state): State<AppState>, headers: HeaderMap, ws: WebSocketUpgrade) -> Response {
    // Browsers always send Origin; reject cross-site pages. Non-browser clients may omit it.
    if let Some(origin) = headers.get(axum::http::header::ORIGIN) {
        if !is_local_origin(origin.as_bytes()) {
            return (StatusCode::FORBIDDEN, "cross-origin WebSocket rejected").into_response();
        }
    }
    ws.on_upgrade(move |socket| session(socket, state))
}

/// Apply one client message. Returns an error string to send back on failure.
pub fn apply_client_message(state: &AppState, text: &str) -> Result<(), String> {
    let msg: ClientMessage = serde_json::from_str(text).map_err(|e| format!("invalid message: {e}"))?;
    match msg {
        ClientMessage::SetSimulatorInput(input) => {
            state.engine().set_simulator_input(input);
        }
        ClientMessage::UpdateActiveProfile { profile, only_if_active } => {
            let mut profile = *profile;
            let mut store = state.store();
            if profile.id.is_empty() {
                profile.id = store.active_id().to_string();
            }
            if !valid_id(&profile.id) {
                return Err(format!("invalid profile id '{}'", profile.id));
            }
            // A queued slider edit may arrive after an automatic switch.
            if only_if_active && profile.id != store.active_id() {
                if store.contains(&profile.id) {
                    store.save(profile).map_err(|e| e.to_string())?;
                }
                return Ok(());
            }
            if !store.contains(&profile.id) {
                // New profile: save immediately so it can become active.
                store.save(profile.clone()).map_err(|e| e.to_string())?;
            }
            if profile.id != store.active_id() {
                store.set_active(&profile.id).map_err(|e| e.to_string())?;
            }

            // Live-apply immediately; persist to disk debounced (slider drags send many updates).
            state.engine().set_profile(profile.clone());
            state.persist_later(profile);
        }
    }
    Ok(())
}

async fn session(socket: WebSocket, state: AppState) {
    let (mut tx, mut rx) = socket.split();
    let mut telemetry = state.engine().telemetry();
    let mut shutdown = state.shutdown_signal();
    let mut routes = state.inner.route_tx.subscribe();
    let mut ticker = tokio::time::interval(FRAME_INTERVAL);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut last_ts = None;
    debug!("telemetry client connected");

    loop {
        tokio::select! {
            _ = ticker.tick() => {
                let frame = telemetry.borrow_and_update().clone();
                // Push at ~60 Hz while the engine is producing new frames.
                if last_ts == Some(frame.timestamp_ms) {
                    continue;
                }
                last_ts = Some(frame.timestamp_ms);
                let Ok(text) = serde_json::to_string(&frame) else { continue };
                if tx.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            incoming = rx.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        if let Err(e) = apply_client_message(&state, &text) {
                            let err = json!({ "type": "error", "message": e }).to_string();
                            if tx.send(Message::Text(err.into())).await.is_err() {
                                break;
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    Some(Ok(_)) => {}
                }
            }
            _ = routes.changed() => {
                let msg = json!({ "type": "profile_routed" }).to_string();
                if tx.send(Message::Text(msg.into())).await.is_err() {
                    break;
                }
            }
            _ = shutdown.changed() => {
                let _ = tx.send(Message::Close(None)).await;
                break;
            }
        }
    }
    debug!("telemetry client disconnected");
}
