//! Controller hardware database: known USB/Bluetooth VID:PID pairs, model
//! classification, capability flags and profile → lightbar colour helpers.

use crate::report::LedFeedback;
use serde::{Deserialize, Serialize};

/// Sony Interactive Entertainment.
pub const VID_SONY: u16 = 0x054C;
/// Microsoft.
pub const VID_MICROSOFT: u16 = 0x045E;
/// Nintendo.
pub const VID_NINTENDO: u16 = 0x057E;
/// Valve.
pub const VID_VALVE: u16 = 0x28DE;

/// Classified controller hardware.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ControllerModel {
    /// Sony DualSense (PS5).
    DualSense,
    /// Sony DualSense Edge.
    DualSenseEdge,
    /// Sony DualShock 4, first revision (CUH-ZCT1).
    DualShock4V1,
    /// Sony DualShock 4, second revision (CUH-ZCT2).
    DualShock4V2,
    /// Microsoft Xbox 360 (wired or wireless receiver).
    Xbox360,
    /// Microsoft Xbox One family.
    XboxOne,
    /// Microsoft Xbox Series X|S.
    XboxSeries,
    /// Nintendo Switch Pro Controller.
    SwitchPro,
    /// Valve Steam Controller (wired or wireless dongle).
    SteamController,
    /// Anything else: treated as a generic HID gamepad.
    #[default]
    GenericHid,
}

/// Wire protocol family used to decode a model's raw reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HidProtocol {
    /// DualSense / DualSense Edge reports (`0x01` USB, `0x31` BT).
    DualSense,
    /// DualShock 4 reports (`0x01` USB, `0x11` BT).
    DualShock4,
    /// Switch Pro standard full report (`0x30`).
    SwitchPro,
    /// Xbox (XInput / GIP) — not exposed via hidraw in a parseable form; use evdev.
    Xbox,
    /// Valve Steam Controller proprietary reports.
    SteamController,
    /// Unknown HID gamepad — use evdev with deadzones stripped.
    Generic,
}

/// What a controller can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    /// Has a 6-axis IMU.
    pub gyro: bool,
    /// Has an RGB lightbar.
    pub lightbar: bool,
    /// Has player indicator LEDs addressable by this crate.
    pub player_leds: bool,
    /// Has rumble motors.
    pub rumble: bool,
    /// Has a touchpad.
    pub touchpad: bool,
    /// Has adaptive (force-feedback) triggers.
    pub adaptive_triggers: bool,
    /// Has analog L2/R2 triggers.
    pub analog_triggers: bool,
    /// Native stick resolution in bits per axis.
    pub stick_bits: u8,
}

/// One entry in the hardware database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownDevice {
    /// USB vendor id.
    pub vendor_id: u16,
    /// USB product id.
    pub product_id: u16,
    /// Classified model.
    pub model: ControllerModel,
    /// Human-readable name.
    pub name: &'static str,
}

const fn kd(vendor_id: u16, product_id: u16, model: ControllerModel, name: &'static str) -> KnownDevice {
    KnownDevice { vendor_id, product_id, model, name }
}

/// Known VID:PID registry.
pub const KNOWN_DEVICES: &[KnownDevice] = &[
    kd(VID_SONY, 0x0CE6, ControllerModel::DualSense, "Sony DualSense Wireless Controller"),
    kd(VID_SONY, 0x0DF2, ControllerModel::DualSenseEdge, "Sony DualSense Edge Wireless Controller"),
    kd(VID_SONY, 0x05C4, ControllerModel::DualShock4V1, "Sony DualShock 4 (CUH-ZCT1)"),
    kd(VID_SONY, 0x09CC, ControllerModel::DualShock4V2, "Sony DualShock 4 (CUH-ZCT2)"),
    kd(VID_MICROSOFT, 0x028E, ControllerModel::Xbox360, "Microsoft Xbox 360 Controller"),
    kd(VID_MICROSOFT, 0x0719, ControllerModel::Xbox360, "Microsoft Xbox 360 Wireless Receiver"),
    kd(VID_MICROSOFT, 0x02D1, ControllerModel::XboxOne, "Microsoft Xbox One Controller"),
    kd(VID_MICROSOFT, 0x02DD, ControllerModel::XboxOne, "Microsoft Xbox One Controller (2015)"),
    kd(VID_MICROSOFT, 0x02EA, ControllerModel::XboxOne, "Microsoft Xbox One S Controller"),
    kd(VID_MICROSOFT, 0x02FD, ControllerModel::XboxOne, "Microsoft Xbox One S Controller (Bluetooth)"),
    kd(VID_MICROSOFT, 0x0B12, ControllerModel::XboxSeries, "Microsoft Xbox Series X|S Controller"),
    kd(VID_MICROSOFT, 0x0B13, ControllerModel::XboxSeries, "Microsoft Xbox Series X|S Controller (Bluetooth)"),
    kd(VID_NINTENDO, 0x2009, ControllerModel::SwitchPro, "Nintendo Switch Pro Controller"),
    kd(VID_VALVE, 0x1102, ControllerModel::SteamController, "Valve Steam Controller (wired)"),
    kd(VID_VALVE, 0x1142, ControllerModel::SteamController, "Valve Steam Controller (wireless dongle)"),
];

impl ControllerModel {
    /// Classifies a VID:PID pair, falling back to [`ControllerModel::GenericHid`].
    pub fn from_vid_pid(vendor_id: u16, product_id: u16) -> Self {
        Self::lookup(vendor_id, product_id).map_or(Self::GenericHid, |d| d.model)
    }

    /// Looks up the database entry for a VID:PID pair.
    pub fn lookup(vendor_id: u16, product_id: u16) -> Option<&'static KnownDevice> {
        KNOWN_DEVICES
            .iter()
            .find(|d| d.vendor_id == vendor_id && d.product_id == product_id)
    }

    /// Short display name.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::DualSense => "DualSense",
            Self::DualSenseEdge => "DualSense Edge",
            Self::DualShock4V1 => "DualShock 4 (v1)",
            Self::DualShock4V2 => "DualShock 4 (v2)",
            Self::Xbox360 => "Xbox 360",
            Self::XboxOne => "Xbox One",
            Self::XboxSeries => "Xbox Series X|S",
            Self::SwitchPro => "Switch Pro Controller",
            Self::SteamController => "Steam Controller",
            Self::GenericHid => "Generic HID Gamepad",
        }
    }

    /// Protocol family used to decode raw reports.
    pub fn protocol(self) -> HidProtocol {
        match self {
            Self::DualSense | Self::DualSenseEdge => HidProtocol::DualSense,
            Self::DualShock4V1 | Self::DualShock4V2 => HidProtocol::DualShock4,
            Self::SwitchPro => HidProtocol::SwitchPro,
            Self::Xbox360 | Self::XboxOne | Self::XboxSeries => HidProtocol::Xbox,
            Self::SteamController => HidProtocol::SteamController,
            Self::GenericHid => HidProtocol::Generic,
        }
    }

    /// True when [`crate::parse_report`] can decode this model's raw reports.
    pub fn has_raw_parser(self) -> bool {
        matches!(
            self.protocol(),
            HidProtocol::DualSense | HidProtocol::DualShock4 | HidProtocol::SwitchPro
        )
    }

    /// Hardware capabilities.
    pub fn capabilities(self) -> Capabilities {
        let none = Capabilities {
            gyro: false,
            lightbar: false,
            player_leds: false,
            rumble: false,
            touchpad: false,
            adaptive_triggers: false,
            analog_triggers: false,
            stick_bits: 8,
        };
        match self {
            Self::DualSense | Self::DualSenseEdge => Capabilities {
                gyro: true,
                lightbar: true,
                player_leds: true,
                rumble: true,
                touchpad: true,
                adaptive_triggers: true,
                analog_triggers: true,
                stick_bits: 8,
            },
            Self::DualShock4V1 | Self::DualShock4V2 => Capabilities {
                gyro: true,
                lightbar: true,
                rumble: true,
                touchpad: true,
                analog_triggers: true,
                ..none
            },
            Self::Xbox360 | Self::XboxOne | Self::XboxSeries => Capabilities {
                rumble: true,
                analog_triggers: true,
                stick_bits: 16,
                ..none
            },
            Self::SwitchPro => Capabilities { gyro: true, rumble: true, stick_bits: 12, ..none },
            Self::SteamController => Capabilities {
                gyro: true,
                rumble: true,
                touchpad: true,
                analog_triggers: true,
                stick_bits: 16,
                ..none
            },
            Self::GenericHid => none,
        }
    }
}

/// Named lightbar colour presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LightbarPreset {
    /// Radial / circle deadzone — cyan.
    Circle,
    /// Axial / cross deadzone (Rocket League native) — orange.
    Cross,
    /// Chebyshev square / Steam square outer — violet.
    Square,
    /// Radial inner + axial snap — green.
    Hybrid,
    /// No deadzone (raw) — white.
    Raw,
    /// Speedflip-tuned profile — red.
    Speedflip,
    /// Anti-drift profile — amber.
    AntiDrift,
}

impl LightbarPreset {
    /// RGB value of the preset.
    pub const fn rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Circle => (0, 180, 255),
            Self::Cross => (255, 110, 0),
            Self::Square => (170, 0, 255),
            Self::Hybrid => (0, 255, 120),
            Self::Raw => (255, 255, 255),
            Self::Speedflip => (255, 0, 40),
            Self::AntiDrift => (255, 190, 0),
        }
    }

    /// LED state (player LEDs off).
    pub const fn led(self) -> LedFeedback {
        let (r, g, b) = self.rgb();
        LedFeedback::rgb(r, g, b)
    }
}

fn lerp_u8(a: u8, b: u8, t: f64) -> u8 {
    (a as f64 + (b as f64 - a as f64) * t.clamp(0.0, 1.0)).round() as u8
}

/// Lightbar colour for a deadzone configuration, using the contract's enum
/// strings (`inner_shape`: `none|circle|cross|square|hybrid`, `outer_shape`:
/// `circle|square|cross`).
///
/// A square outer boundary blends the inner-shape colour toward violet by
/// `squareness`, so a "Steam square" profile glows violet and a partial
/// squircle sits in between.
pub fn led_for_shape(inner_shape: &str, outer_shape: &str, squareness: f64) -> LedFeedback {
    let base = match inner_shape {
        "none" => LightbarPreset::Raw,
        "cross" => LightbarPreset::Cross,
        "square" => LightbarPreset::Square,
        "hybrid" => LightbarPreset::Hybrid,
        _ => LightbarPreset::Circle,
    };
    let (r, g, b) = base.rgb();
    if outer_shape == "square" && base != LightbarPreset::Square {
        let (sr, sg, sb) = LightbarPreset::Square.rgb();
        let t = if squareness.is_finite() { squareness } else { 0.0 };
        LedFeedback::rgb(lerp_u8(r, sr, t), lerp_u8(g, sg, t), lerp_u8(b, sb, t))
    } else {
        LedFeedback::rgb(r, g, b)
    }
}

/// Lightbar colour for a profile id. Built-in presets get fixed colours; any
/// other id gets a stable, saturated colour derived from an FNV-1a hash.
pub fn led_for_profile_id(profile_id: &str) -> LedFeedback {
    match profile_id {
        "rl-pro-square" => LightbarPreset::Square.led(),
        "rl-smooth-squircle" => LedFeedback::rgb(85, 90, 255),
        "rl-native-cross" => LightbarPreset::Cross.led(),
        "rl-speedflip" => LightbarPreset::Speedflip.led(),
        "rl-anti-drift" => LightbarPreset::AntiDrift.led(),
        _ => {
            let mut h: u32 = 0x811C_9DC5;
            for b in profile_id.bytes() {
                h ^= b as u32;
                h = h.wrapping_mul(0x0100_0193);
            }
            let (r, g, b) = hsv_to_rgb((h % 360) as f64, 1.0, 1.0);
            LedFeedback::rgb(r, g, b)
        }
    }
}

fn hsv_to_rgb(h: f64, s: f64, v: f64) -> (u8, u8, u8) {
    let c = v * s;
    let hp = (h % 360.0) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r1, g1, b1) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    let to = |f: f64| ((f + m) * 255.0).round() as u8;
    (to(r1), to(g1), to(b1))
}

/// DualSense player-indicator bitmask for player `1..=5` (Linux
/// `hid-playstation` pattern: centre, two outer-inner, three, four, all five).
/// `0` or out-of-range returns `0` (all off).
pub fn player_leds_for_index(player: u8) -> u8 {
    match player {
        1 => 0b00100,
        2 => 0b01010,
        3 => 0b10101,
        4 => 0b11011,
        5 => 0b11111,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_all_required_ids() {
        use ControllerModel::*;
        let cases = [
            (0x054C, 0x0CE6, DualSense),
            (0x054C, 0x0DF2, DualSenseEdge),
            (0x054C, 0x05C4, DualShock4V1),
            (0x054C, 0x09CC, DualShock4V2),
            (0x045E, 0x028E, Xbox360),
            (0x045E, 0x02EA, XboxOne),
            (0x045E, 0x02FD, XboxOne),
            (0x045E, 0x0B12, XboxSeries),
            (0x045E, 0x0B13, XboxSeries),
            (0x057E, 0x2009, SwitchPro),
            (0x28DE, 0x1102, SteamController),
            (0x28DE, 0x1142, SteamController),
            (0x1234, 0x5678, GenericHid),
            (0x054C, 0x0000, GenericHid),
        ];
        for (v, p, m) in cases {
            assert_eq!(ControllerModel::from_vid_pid(v, p), m, "{v:04X}:{p:04X}");
        }
    }

    #[test]
    fn registry_has_no_duplicates() {
        for (i, a) in KNOWN_DEVICES.iter().enumerate() {
            for b in &KNOWN_DEVICES[i + 1..] {
                assert!(!(a.vendor_id == b.vendor_id && a.product_id == b.product_id));
            }
        }
    }

    #[test]
    fn protocols_and_capabilities() {
        assert!(ControllerModel::DualSenseEdge.has_raw_parser());
        assert!(ControllerModel::SwitchPro.has_raw_parser());
        assert!(!ControllerModel::XboxSeries.has_raw_parser());
        assert!(ControllerModel::DualSense.capabilities().adaptive_triggers);
        assert!(!ControllerModel::DualShock4V2.capabilities().player_leds);
        assert_eq!(ControllerModel::SwitchPro.capabilities().stick_bits, 12);
        assert_eq!(ControllerModel::GenericHid.protocol(), HidProtocol::Generic);
    }

    #[test]
    fn shape_colors() {
        assert_eq!(led_for_shape("cross", "circle", 0.0), LightbarPreset::Cross.led());
        assert_eq!(led_for_shape("circle", "circle", 1.0), LightbarPreset::Circle.led());
        // Full square outer → violet regardless of inner shape.
        assert_eq!(led_for_shape("circle", "square", 1.0), LightbarPreset::Square.led());
        // Half squircle sits between cyan and violet.
        let mid = led_for_shape("circle", "square", 0.5);
        assert_eq!(mid, LedFeedback::rgb(85, 90, 255));
        assert_eq!(led_for_shape("none", "circle", 0.0), LightbarPreset::Raw.led());
        assert_eq!(led_for_shape("circle", "square", f64::NAN), LightbarPreset::Circle.led());
    }

    #[test]
    fn profile_colors_are_stable() {
        assert_eq!(led_for_profile_id("rl-pro-square"), LightbarPreset::Square.led());
        let a = led_for_profile_id("my-custom-profile");
        assert_eq!(a, led_for_profile_id("my-custom-profile"));
        // Fully saturated: one channel at 255, one at 0.
        let ch = [a.r, a.g, a.b];
        assert!(ch.contains(&255) && ch.contains(&0), "{ch:?}");
    }

    #[test]
    fn player_led_patterns() {
        assert_eq!(player_leds_for_index(1), 0x04);
        assert_eq!(player_leds_for_index(2), 0x0A);
        assert_eq!(player_leds_for_index(3), 0x15);
        assert_eq!(player_leds_for_index(4), 0x1B);
        assert_eq!(player_leds_for_index(5), 0x1F);
        assert_eq!(player_leds_for_index(0), 0);
        assert_eq!(player_leds_for_index(9), 0);
    }
}
