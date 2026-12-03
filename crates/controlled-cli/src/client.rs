//! HTTP client for the Controlled daemon REST API (docs/CONTRACT.md §4).

use std::time::Duration;

use anyhow::{anyhow, Context};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const DEFAULT_URL: &str = "http://127.0.0.1:47321";

/// `GET /api/health`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Health {
    pub status: String,
    pub version: String,
    pub os: String,
}

/// `GET /api/driver/status`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DriverStatus {
    pub platform: String,
    pub uinput_available: bool,
    pub uinput_writable: bool,
    pub evdev_readable: bool,
    pub virtual_device_active: bool,
    pub virtual_device_name: String,
    pub active_device_id: String,
    pub exclusive_grab: bool,
    pub warnings: Vec<String>,
    pub setup_command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vigembus_available: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hidhide_available: Option<bool>,
    /// Scheduling class of the daemon's real-time engine thread.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine_scheduling: Option<String>,
}

/// One entry of `GET /api/devices`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub path: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub is_simulator: bool,
    pub grabbed: bool,
    pub connected: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct DevicesResponse {
    devices: Vec<Device>,
}

/// The parts of a `Profile` the CLI needs; the full JSON is kept in `raw`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProfileSummary {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(flatten)]
    pub raw: serde_json::Map<String, Value>,
}

/// `GET /api/profiles`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfilesResponse {
    pub profiles: Vec<ProfileSummary>,
    pub active_profile_id: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct VdfResponse {
    vdf_text: String,
}

/// Thin typed wrapper over the daemon API.
#[derive(Debug, Clone)]
pub struct ApiClient {
    base: String,
    http: reqwest::Client,
}

/// Normalize a user-supplied base URL (`127.0.0.1:47321` → `http://127.0.0.1:47321`).
pub fn normalize_base_url(url: &str) -> String {
    let url = url.trim().trim_end_matches('/');
    if url.contains("://") {
        url.to_string()
    } else {
        format!("http://{url}")
    }
}

/// `http://host:port` → `ws://host:port/ws/telemetry`.
pub fn telemetry_ws_url(base: &str) -> String {
    let base = normalize_base_url(base);
    let ws = if let Some(rest) = base.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = base.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        base
    };
    format!("{ws}/ws/telemetry")
}

/// Percent-encode a path segment (profile ids are `[a-z0-9_-]`, but be safe).
fn encode_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

impl ApiClient {
    pub fn new(base_url: &str) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(15))
            .user_agent(concat!("controlled-cli/", env!("CARGO_PKG_VERSION")))
            .build()
            .context("building HTTP client")?;
        Ok(Self {
            base: normalize_base_url(base_url),
            http,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }

    async fn send<T: DeserializeOwned>(
        &self,
        req: reqwest::RequestBuilder,
        what: &str,
    ) -> anyhow::Result<T> {
        let resp = req.send().await.map_err(|e| {
            if e.is_connect() || e.is_timeout() {
                anyhow!(
                    "cannot reach the Controlled daemon at {} ({e})\n\
                     hint: start it with `systemctl --user start controlled-daemon` or run `controlled-daemon`, \
                     or point CONTROLLED_URL / --url at it",
                    self.base
                )
            } else {
                anyhow!("{what}: {e}")
            }
        })?;
        let status = resp.status();
        let body = resp
            .bytes()
            .await
            .with_context(|| format!("{what}: reading response"))?;
        if !status.is_success() {
            let msg = serde_json::from_slice::<Value>(&body)
                .ok()
                .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_string))
                .unwrap_or_else(|| String::from_utf8_lossy(&body).trim().to_string());
            return Err(anyhow!("{what} failed: HTTP {status}: {msg}"));
        }
        serde_json::from_slice(&body).with_context(|| format!("{what}: unexpected response body"))
    }

    pub async fn health(&self) -> anyhow::Result<Health> {
        self.send(self.http.get(self.url("/api/health")), "GET /api/health")
            .await
    }

    pub async fn driver_status(&self) -> anyhow::Result<DriverStatus> {
        self.send(
            self.http.get(self.url("/api/driver/status")),
            "GET /api/driver/status",
        )
        .await
    }

    pub async fn devices(&self) -> anyhow::Result<Vec<Device>> {
        let r: DevicesResponse = self
            .send(self.http.get(self.url("/api/devices")), "GET /api/devices")
            .await?;
        Ok(r.devices)
    }

    pub async fn select_device(
        &self,
        device_id: &str,
        exclusive_grab: bool,
    ) -> anyhow::Result<DriverStatus> {
        let body = json!({ "device_id": device_id, "exclusive_grab": exclusive_grab });
        self.send(
            self.http.post(self.url("/api/devices/select")).json(&body),
            "POST /api/devices/select",
        )
        .await
    }

    pub async fn profiles(&self) -> anyhow::Result<ProfilesResponse> {
        self.send(
            self.http.get(self.url("/api/profiles")),
            "GET /api/profiles",
        )
        .await
    }

    pub async fn activate_profile(&self, id: &str) -> anyhow::Result<Value> {
        let path = format!("/api/profiles/{}/activate", encode_segment(id));
        self.send(
            self.http.post(self.url(&path)),
            &format!("activating profile '{id}'"),
        )
        .await
    }

    pub async fn import_vdf(
        &self,
        vdf_text: &str,
        name: Option<&str>,
    ) -> anyhow::Result<ProfileSummary> {
        let mut body = json!({ "vdf_text": vdf_text });
        if let Some(n) = name {
            body["name"] = json!(n);
        }
        self.send(
            self.http
                .post(self.url("/api/profiles/import/vdf"))
                .json(&body),
            "POST /api/profiles/import/vdf",
        )
        .await
    }

    /// Rocket League / Steam / Proton duplicate-controller report.
    pub async fn game_setup(&self) -> anyhow::Result<Value> {
        self.send(self.http.get(self.url("/api/game-setup")), "GET /api/game-setup").await
    }

    /// Write the launch options into Steam's config (may restart Steam).
    pub async fn apply_game_setup(&self, restart_steam: bool, disable_steam_input: bool) -> anyhow::Result<Value> {
        let body = json!({ "restart_steam": restart_steam, "disable_steam_input": disable_steam_input });
        self.send(
            self.http
                .post(self.url("/api/game-setup/apply"))
                .timeout(Duration::from_secs(90))
                .json(&body),
            "applying Rocket League setup",
        )
        .await
    }

    pub async fn export_vdf(&self, id: &str) -> anyhow::Result<String> {
        let path = format!("/api/profiles/{}/export/vdf", encode_segment(id));
        let r: VdfResponse = self
            .send(
                self.http.get(self.url(&path)),
                &format!("exporting profile '{id}'"),
            )
            .await?;
        Ok(r.vdf_text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(
            normalize_base_url("http://127.0.0.1:47321/"),
            "http://127.0.0.1:47321"
        );
        assert_eq!(
            normalize_base_url("localhost:9000"),
            "http://localhost:9000"
        );
        assert_eq!(
            telemetry_ws_url(DEFAULT_URL),
            "ws://127.0.0.1:47321/ws/telemetry"
        );
        assert_eq!(
            telemetry_ws_url("https://box.lan/"),
            "wss://box.lan/ws/telemetry"
        );
        assert_eq!(encode_segment("rl-pro_square"), "rl-pro_square");
        assert_eq!(encode_segment("a b/c"), "a%20b%2Fc");
    }

    #[test]
    fn parses_contract_payloads() {
        let s: DriverStatus = serde_json::from_str(
            r#"{"platform":"linux","uinput_available":true,"uinput_writable":true,"evdev_readable":true,
               "virtual_device_active":true,"virtual_device_name":"Controlled Virtual Gamepad",
               "active_device_id":"simulator","exclusive_grab":false,"warnings":[],
               "setup_command":"sudo ./scripts/install-linux-udev.sh"}"#,
        )
        .unwrap();
        assert!(s.virtual_device_active);
        assert_eq!(s.active_device_id, "simulator");

        let p: ProfilesResponse = serde_json::from_str(
            r#"{"profiles":[{"id":"rl-pro-square","name":"RL Pro Square","description":"d","left_stick":{}}],
               "active_profile_id":"rl-pro-square"}"#,
        )
        .unwrap();
        assert_eq!(p.profiles[0].id, "rl-pro-square");
        assert!(p.profiles[0].raw.contains_key("left_stick"));
    }
}
