//! WebSocket telemetry frame (contract §4 "WebSocket Telemetry").

use controlled_math::{RocketLeagueOutput, Vec2};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct StickTelemetry {
    pub raw: Vec2,
    /// What the profile pipeline received: `raw` after anti-drift filtering.
    #[serde(default)]
    pub filtered: Vec2,
    pub calibrated: Vec2,
    pub output: Vec2,
    pub outer_ring_active: bool,
    pub rl: RocketLeagueOutput,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct TriggerTelemetry {
    pub raw: f64,
    pub output: f64,
}

/// Server → client telemetry frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TelemetryFrame {
    /// Always `"telemetry"`.
    #[serde(rename = "type")]
    pub kind: String,
    pub timestamp_ms: u64,
    pub device_id: String,
    pub poll_rate_hz: f64,
    /// Input reports per second actually delivered by the physical controller
    /// (changed frames only: the kernel drops reports with no new values).
    #[serde(default)]
    pub input_rate_hz: f64,
    pub latency_us: u64,
    pub left_stick: StickTelemetry,
    pub right_stick: StickTelemetry,
    pub left_trigger: TriggerTelemetry,
    pub right_trigger: TriggerTelemetry,
}

impl TelemetryFrame {
    /// An all-zero frame used before the engine's first tick.
    pub fn idle(device_id: &str) -> Self {
        Self {
            kind: "telemetry".into(),
            timestamp_ms: 0,
            device_id: device_id.into(),
            poll_rate_hz: 0.0,
            input_rate_hz: 0.0,
            latency_us: 0,
            left_stick: StickTelemetry::default(),
            right_stick: StickTelemetry::default(),
            left_trigger: TriggerTelemetry::default(),
            right_trigger: TriggerTelemetry::default(),
        }
    }
}
