//! Normalized report & feedback types shared by every parser.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Physical link the report arrived over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Transport {
    /// USB cable.
    #[default]
    Usb,
    /// Bluetooth (Classic HID).
    Bluetooth,
}

/// Digital direction pad state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DPad {
    /// Up pressed.
    pub up: bool,
    /// Down pressed.
    pub down: bool,
    /// Left pressed.
    pub left: bool,
    /// Right pressed.
    pub right: bool,
}

impl DPad {
    /// Decodes a Sony 4-bit hat value (`0` = N, clockwise to `7` = NW, `8..=15` = released).
    pub fn from_hat(hat: u8) -> Self {
        let (up, right, down, left) = match hat & 0x0F {
            0 => (true, false, false, false),
            1 => (true, true, false, false),
            2 => (false, true, false, false),
            3 => (false, true, true, false),
            4 => (false, false, true, false),
            5 => (false, false, true, true),
            6 => (false, false, false, true),
            7 => (true, false, false, true),
            _ => (false, false, false, false),
        };
        Self { up, down, left, right }
    }

    /// Encodes back into a Sony hat value (`8` = released).
    pub fn to_hat(self) -> u8 {
        match (self.up, self.right, self.down, self.left) {
            (true, false, false, false) => 0,
            (true, true, false, false) => 1,
            (false, true, false, false) => 2,
            (false, true, true, false) => 3,
            (false, false, true, false) => 4,
            (false, false, true, true) => 5,
            (false, false, false, true) => 6,
            (true, false, false, true) => 7,
            _ => 8,
        }
    }
}

/// Positional (layout-independent) button state.
///
/// Face buttons are named by position so they line up with the contract's
/// `btn_south` / `btn_east` / … bindings: PlayStation Cross = south, Nintendo
/// B = south, Nintendo A = east, etc.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HidButtons {
    /// Bottom face button (Cross / Nintendo B / Xbox A).
    pub south: bool,
    /// Right face button (Circle / Nintendo A / Xbox B).
    pub east: bool,
    /// Left face button (Square / Nintendo Y / Xbox X).
    pub west: bool,
    /// Top face button (Triangle / Nintendo X / Xbox Y).
    pub north: bool,
    /// Left shoulder (L1 / L / LB).
    pub l1: bool,
    /// Right shoulder (R1 / R / RB).
    pub r1: bool,
    /// Left trigger digital bit (L2 / ZL).
    pub l2: bool,
    /// Right trigger digital bit (R2 / ZR).
    pub r2: bool,
    /// Left stick click.
    pub l3: bool,
    /// Right stick click.
    pub r3: bool,
    /// Create / Share / Minus / Back.
    pub select: bool,
    /// Options / Plus / Start.
    pub start: bool,
    /// PS / Home / Guide.
    pub home: bool,
    /// Touchpad click (Sony).
    pub touchpad: bool,
    /// Microphone mute (DualSense).
    pub mute: bool,
    /// Capture (Switch).
    pub capture: bool,
    /// Left back paddle (DualSense Edge).
    pub paddle_left: bool,
    /// Right back paddle (DualSense Edge).
    pub paddle_right: bool,
    /// Left function button (DualSense Edge).
    pub fn_left: bool,
    /// Right function button (DualSense Edge).
    pub fn_right: bool,
    /// Direction pad.
    pub dpad: DPad,
}

impl HidButtons {
    /// True if any button (including d-pad) is held.
    pub fn any_pressed(&self) -> bool {
        *self != Self::default()
    }
}

/// One 6-axis IMU sample.
///
/// `*_raw` are the untouched little-endian sensor words; `gyro_dps` / `accel_g`
/// use the nominal (uncalibrated) datasheet sensitivity of each controller's IMU.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct ImuSample {
    /// Raw gyro `[x, y, z]`.
    pub gyro_raw: [i16; 3],
    /// Raw accelerometer `[x, y, z]`.
    pub accel_raw: [i16; 3],
    /// Angular velocity in degrees/second (nominal scale).
    pub gyro_dps: [f64; 3],
    /// Acceleration in g (nominal scale).
    pub accel_g: [f64; 3],
    /// Raw device sensor timestamp ticks, when the report carries one
    /// (DualSense: 0.333 µs ticks, DS4: 5.33 µs ticks).
    pub sensor_timestamp: Option<u32>,
}

impl ImuSample {
    pub(crate) fn from_raw(
        gyro_raw: [i16; 3],
        accel_raw: [i16; 3],
        gyro_lsb_per_dps: f64,
        accel_lsb_per_g: f64,
        sensor_timestamp: Option<u32>,
    ) -> Self {
        Self {
            gyro_raw,
            accel_raw,
            gyro_dps: gyro_raw.map(|v| v as f64 / gyro_lsb_per_dps),
            accel_g: accel_raw.map(|v| v as f64 / accel_lsb_per_g),
            sensor_timestamp,
        }
    }
}

/// A touchpad contact (Sony controllers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TouchPoint {
    /// Rolling contact id (7 bits).
    pub id: u8,
    /// X position (DualSense `0..1920`, DS4 `0..1920`).
    pub x: u16,
    /// Y position (DualSense `0..1080`, DS4 `0..942`).
    pub y: u16,
}

/// Normalized controller state produced by every parser.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct RawHidReport {
    /// Left stick X in `[-1, 1]`, `+` = right.
    pub left_x: f64,
    /// Left stick Y in `[-1, 1]`, `+` = up.
    pub left_y: f64,
    /// Right stick X in `[-1, 1]`, `+` = right.
    pub right_x: f64,
    /// Right stick Y in `[-1, 1]`, `+` = up.
    pub right_y: f64,
    /// Left analog trigger in `[0, 1]`.
    pub l2: f64,
    /// Right analog trigger in `[0, 1]`.
    pub r2: f64,
    /// Buttons.
    pub buttons: HidButtons,
    /// Battery level in percent, if reported.
    pub battery_pct: Option<u8>,
    /// Cable power / charging.
    pub charging: bool,
    /// IMU sample, if reported.
    pub imu: Option<ImuSample>,
    /// Up to two touchpad contacts (Sony controllers).
    pub touch: [Option<TouchPoint>; 2],
    /// Link the report came over.
    pub transport: Transport,
}

/// Lightbar / player-indicator state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct LedFeedback {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// Player indicator bitmask (DualSense: 5 LEDs, bits `0..=4`).
    pub player_leds: u8,
}

impl LedFeedback {
    /// Builds an LED state from an RGB triple, player LEDs off.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, player_leds: 0 }
    }

    /// Returns a copy with the given player LED mask.
    pub const fn with_player_leds(mut self, mask: u8) -> Self {
        self.player_leds = mask;
        self
    }
}

/// Rumble motor intensities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct RumbleFeedback {
    /// Large / low-frequency (left) motor.
    pub low_freq: u8,
    /// Small / high-frequency (right) motor.
    pub high_freq: u8,
}

/// Parsing / protocol error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HidError {
    /// The buffer is shorter than the report format requires.
    TooShort {
        /// Minimum required length.
        expected: usize,
        /// Actual buffer length.
        actual: usize,
    },
    /// The first byte is not the report id this parser handles.
    UnexpectedReportId {
        /// Report id the parser handles.
        expected: u8,
        /// Report id found.
        actual: u8,
    },
    /// Bluetooth CRC32 trailer does not match the payload.
    CrcMismatch {
        /// CRC stored in the report.
        stored: u32,
        /// CRC computed over the report.
        computed: u32,
    },
    /// No parser exists for this report id / length on this model.
    UnknownReport {
        /// Report id (first byte), or `0` for an empty buffer.
        report_id: u8,
        /// Buffer length.
        len: usize,
    },
    /// The model has no raw report parser (e.g. Xbox, generic HID).
    UnsupportedModel(crate::devices::ControllerModel),
}

impl fmt::Display for HidError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HidError::TooShort { expected, actual } => {
                write!(f, "HID report too short: need {expected} bytes, got {actual}")
            }
            HidError::UnexpectedReportId { expected, actual } => {
                write!(f, "unexpected HID report id 0x{actual:02X} (expected 0x{expected:02X})")
            }
            HidError::CrcMismatch { stored, computed } => write!(
                f,
                "Bluetooth CRC32 mismatch: stored 0x{stored:08X}, computed 0x{computed:08X}"
            ),
            HidError::UnknownReport { report_id, len } => {
                write!(f, "unknown HID report 0x{report_id:02X} ({len} bytes)")
            }
            HidError::UnsupportedModel(m) => write!(f, "no raw HID parser for {m:?}"),
        }
    }
}

impl std::error::Error for HidError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hat_roundtrip() {
        for h in 0..=8u8 {
            assert_eq!(DPad::from_hat(h).to_hat(), h);
        }
        assert_eq!(DPad::from_hat(0x0F), DPad::default());
        let ne = DPad::from_hat(1);
        assert!(ne.up && ne.right && !ne.down && !ne.left);
    }

    #[test]
    fn report_serializes_snake_case() {
        let r = RawHidReport { battery_pct: Some(55), ..Default::default() };
        let json = serde_json::to_string(&r).unwrap();
        assert!(json.contains("\"left_x\":0.0"));
        assert!(json.contains("\"battery_pct\":55"));
        assert!(json.contains("\"transport\":\"usb\""));
    }
}
