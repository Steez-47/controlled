//! Platform-agnostic driver types.

use std::time::{Duration, SystemTime};

use controlled_math::{OuterRingBinding, StickOutput, Vec2};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Name of the virtual output device. Discovery skips devices with this name
/// to avoid capturing our own output (feedback loop).
pub const VIRTUAL_DEVICE_NAME: &str = "Controlled Virtual Gamepad";

/// Id of the always-available built-in simulator device.
pub const SIMULATOR_DEVICE_ID: &str = "simulator";
/// Display name of the simulator device.
pub const SIMULATOR_DEVICE_NAME: &str = "Virtual Test Controller (Simulator)";

#[cfg(target_os = "linux")]
pub const SETUP_COMMAND: &str = "sudo ./scripts/install-linux-udev.sh";
#[cfg(target_os = "windows")]
pub const SETUP_COMMAND: &str = "powershell -ExecutionPolicy Bypass -File .\\scripts\\install-windows-drivers.ps1";
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub const SETUP_COMMAND: &str = "";

/// The host platform name as reported by the API (`"linux"`, `"windows"`, ...).
pub fn platform_name() -> &'static str {
    std::env::consts::OS
}

#[derive(Debug, Error)]
pub enum DriverError {
    #[error("device not found: {0}")]
    DeviceNotFound(String),
    #[error("permission denied: {0}")]
    PermissionDenied(String),
    #[error("device disconnected: {0}")]
    Disconnected(String),
    #[error("not supported on this platform: {0}")]
    Unsupported(String),
    #[error("engine is not running")]
    EngineStopped,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Other(String),
}

impl DriverError {
    pub fn from_io(context: &str, e: std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::PermissionDenied => DriverError::PermissionDenied(format!("{context}: {e}")),
            std::io::ErrorKind::NotFound => DriverError::DeviceNotFound(format!("{context}: {e}")),
            _ => DriverError::Other(format!("{context}: {e}")),
        }
    }
}

/// A selectable input device (`GET /api/devices`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub path: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub is_simulator: bool,
    pub grabbed: bool,
    pub connected: bool,
}

impl DeviceInfo {
    pub fn simulator() -> Self {
        Self {
            id: SIMULATOR_DEVICE_ID.into(),
            name: SIMULATOR_DEVICE_NAME.into(),
            path: "builtin://simulator".into(),
            vendor_id: 0,
            product_id: 0,
            is_simulator: true,
            grabbed: false,
            connected: true,
        }
    }
}

/// Driver / permission health (`GET /api/driver/status`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// Windows only: ViGEmBus reachable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vigembus_available: Option<bool>,
    /// Windows only: HidHide control device present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidhide_available: Option<bool>,
    /// Scheduling the real-time engine thread obtained (e.g. `SCHED_RR 10 (rtkit)`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_scheduling: Option<String>,
}

impl Default for DriverStatus {
    fn default() -> Self {
        Self {
            platform: platform_name().into(),
            uinput_available: false,
            uinput_writable: false,
            evdev_readable: false,
            virtual_device_active: false,
            virtual_device_name: VIRTUAL_DEVICE_NAME.into(),
            active_device_id: SIMULATOR_DEVICE_ID.into(),
            exclusive_grab: false,
            warnings: Vec::new(),
            setup_command: SETUP_COMMAND.into(),
            vigembus_available: None,
            hidhide_available: None,
            engine_scheduling: None,
        }
    }
}

/// Digital buttons of an Xbox-360-style pad.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GamepadButtons {
    pub south: bool,
    pub east: bool,
    pub north: bool,
    pub west: bool,
    pub lb: bool,
    pub rb: bool,
    pub select: bool,
    pub start: bool,
    pub mode: bool,
    pub l3: bool,
    pub r3: bool,
    pub dpad_up: bool,
    pub dpad_down: bool,
    pub dpad_left: bool,
    pub dpad_right: bool,
}

impl GamepadButtons {
    /// Press the button an outer ring is bound to.
    pub fn press_binding(&mut self, b: OuterRingBinding) {
        match b {
            OuterRingBinding::None => {}
            OuterRingBinding::BtnL3 => self.l3 = true,
            OuterRingBinding::BtnR3 => self.r3 = true,
            OuterRingBinding::BtnSouth => self.south = true,
            OuterRingBinding::BtnEast => self.east = true,
            OuterRingBinding::BtnWest => self.west = true,
            OuterRingBinding::BtnNorth => self.north = true,
            OuterRingBinding::BtnLb => self.lb = true,
            OuterRingBinding::BtnRb => self.rb = true,
        }
    }

    /// D-pad as a hat in math convention: `(x, y)` with `+y` = up.
    pub fn dpad_hat(&self) -> (i32, i32) {
        (
            self.dpad_right as i32 - self.dpad_left as i32,
            self.dpad_up as i32 - self.dpad_down as i32,
        )
    }
}

/// Normalized physical input. Sticks in `[-1, 1]` with **`+y` = up** (math
/// coordinates — Linux evdev Y is already inverted at the boundary).
/// Triggers in `[0, 1]`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RawGamepadState {
    pub left_x: f64,
    pub left_y: f64,
    pub right_x: f64,
    pub right_y: f64,
    pub left_trigger: f64,
    pub right_trigger: f64,
    pub buttons: GamepadButtons,
}

/// Fully processed output ready for the virtual pad.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct ProcessedGamepadState {
    pub left: StickOutput,
    pub right: StickOutput,
    pub left_trigger_raw: f64,
    pub right_trigger_raw: f64,
    pub left_trigger: f64,
    pub right_trigger: f64,
    /// Physical buttons with outer-ring bindings OR'd in.
    pub buttons: GamepadButtons,
}

impl ProcessedGamepadState {
    pub fn left_output(&self) -> Vec2 {
        self.left.output
    }
    pub fn right_output(&self) -> Vec2 {
        self.right.output
    }
}

/// Result of draining a physical device.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PollResult {
    pub changed: bool,
    /// Kernel timestamp of the newest event processed (for latency).
    pub last_event: Option<SystemTime>,
    /// Complete input reports (`SYN_REPORT` frames) drained, for the input-rate meter.
    pub reports: u32,
}

/// A virtual gamepad output (uinput on Linux, ViGEmBus on Windows).
pub trait VirtualGamepadBackend: Send {
    fn name(&self) -> &str;
    fn emit(&mut self, state: &ProcessedGamepadState) -> Result<(), DriverError>;
}

/// A captured physical controller.
pub trait PhysicalInputBackend: Send {
    fn info(&self) -> DeviceInfo;
    /// Drain all pending events into `state` without blocking.
    fn poll(&mut self, state: &mut RawGamepadState) -> Result<PollResult, DriverError>;
    /// Block up to `timeout` for input to become available. Returns `true` if
    /// input is ready. The default implementation just sleeps.
    fn wait(&mut self, timeout: Duration) -> bool {
        std::thread::sleep(timeout);
        false
    }
    fn set_grab(&mut self, grab: bool) -> Result<(), DriverError>;
    fn is_grabbed(&self) -> bool;
}

/// Convert a math-space axis value in `[-1, 1]` to a signed 16-bit axis.
pub fn axis_to_i16(v: f64) -> i16 {
    let v = if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 };
    if v < 0.0 {
        (v * 32768.0).round().max(-32768.0) as i16
    } else {
        (v * 32767.0).round().min(32767.0) as i16
    }
}

/// Convert a trigger value in `[0, 1]` to `0..=max`.
pub fn trigger_to_range(v: f64, max: i32) -> i32 {
    let v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
    (v * max as f64).round() as i32
}

/// Normalize a raw absolute axis value with the given range to `[-1, 1]`.
pub fn normalize_axis(value: i32, min: i32, max: i32) -> f64 {
    if max <= min {
        return 0.0;
    }
    let span = (max as f64) - (min as f64);
    (((value as f64 - min as f64) / span) * 2.0 - 1.0).clamp(-1.0, 1.0)
}

/// Normalize a raw trigger value with the given range to `[0, 1]`.
pub fn normalize_trigger(value: i32, min: i32, max: i32) -> f64 {
    if max <= min {
        return 0.0;
    }
    ((value as f64 - min as f64) / ((max as f64) - (min as f64))).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_conversion_extremes() {
        assert_eq!(axis_to_i16(1.0), 32767);
        assert_eq!(axis_to_i16(-1.0), -32768);
        assert_eq!(axis_to_i16(0.0), 0);
        assert_eq!(axis_to_i16(2.0), 32767);
        assert_eq!(axis_to_i16(f64::NAN), 0);
        assert_eq!(axis_to_i16(0.5), 16384);
    }

    #[test]
    fn normalization() {
        assert_eq!(normalize_axis(-32768, -32768, 32767), -1.0);
        assert_eq!(normalize_axis(32767, -32768, 32767), 1.0);
        assert!(normalize_axis(0, -32768, 32767).abs() < 1e-4);
        // DualSense style 0..255
        assert_eq!(normalize_axis(0, 0, 255), -1.0);
        assert_eq!(normalize_axis(255, 0, 255), 1.0);
        assert_eq!(normalize_trigger(255, 0, 255), 1.0);
        assert_eq!(normalize_trigger(0, 0, 1023), 0.0);
        assert_eq!(normalize_axis(5, 3, 3), 0.0);
        assert_eq!(trigger_to_range(1.0, 255), 255);
        assert_eq!(trigger_to_range(0.5, 255), 128);
    }

    #[test]
    fn outer_ring_binding_press() {
        let mut b = GamepadButtons::default();
        b.press_binding(OuterRingBinding::BtnL3);
        b.press_binding(OuterRingBinding::BtnRb);
        assert!(b.l3 && b.rb && !b.south);
        b.press_binding(OuterRingBinding::None);
        assert_eq!(b, GamepadButtons { l3: true, rb: true, ..Default::default() });
    }

    #[test]
    fn dpad_hat_math_convention() {
        let b = GamepadButtons { dpad_up: true, dpad_left: true, ..Default::default() };
        assert_eq!(b.dpad_hat(), (-1, 1));
    }

    #[test]
    fn status_serializes_contract_fields() {
        let v = serde_json::to_value(DriverStatus::default()).unwrap();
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
        assert!(v.get("vigembus_available").is_none());
        assert_eq!(v["virtual_device_name"], VIRTUAL_DEVICE_NAME);
    }
}
