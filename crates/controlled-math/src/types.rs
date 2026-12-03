//! Configuration types shared with the frontend (see `docs/CONTRACT.md` §3).
//!
//! Every struct uses `#[serde(default)]` so partially-specified JSON (e.g. from
//! an older frontend build or a hand-written file) deserializes to sane values.

use serde::{Deserialize, Serialize};

/// Shape of the inner deadzone (Stage 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum InnerShape {
    None,
    #[default]
    Circle,
    Cross,
    Square,
    Diamond,
    Ellipse,
    Superellipse,
    Hybrid,
}

/// How inputs outside the inner deadzone are rescaled to `[0, 1]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DeadzoneRescale {
    /// Smoothly remap `[d_in, d_out] -> [0, 1]` so output begins at 0.
    #[default]
    Scaled,
    /// Zero inside `d_in`, keep raw linear slope (`v / d_out`) outside.
    Clipped,
}

/// How the response curve is applied to 2D stick coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CurveMode {
    /// Axial when `inner_shape == cross`, radial otherwise.
    #[default]
    Auto,
    /// Always apply curve to vector magnitude.
    Radial,
    /// Always apply curve independently per X/Y axis.
    Axial,
}

/// Shape of the outer boundary (Stage 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OuterShape {
    #[default]
    Circle,
    Square,
    Cross,
    Diamond,
    Superellipse,
    Octagon,
}

/// Circle-to-square mapping algorithm used when `outer_shape == square`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SquareAlgorithm {
    RadialStretch,
    #[default]
    FernandezGuasti,
    EllipticalGrid,
}

/// Shape of the anti-deadzone (Stage 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AntiDeadzoneShape {
    Circle,
    #[default]
    Cross,
    Square,
    Diamond,
}

/// Response curve (Stage 3, and triggers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ResponseCurve {
    #[default]
    Linear,
    Aggressive,
    Relaxed,
    Wide,
    ExtraWide,
    Power,
    CustomSpline,
}

/// Virtual button fired while the outer ring is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OuterRingBinding {
    #[default]
    None,
    BtnL3,
    BtnR3,
    BtnSouth,
    BtnEast,
    BtnWest,
    BtnNorth,
    BtnLb,
    BtnRb,
}

/// A control point of the custom response spline, both axes in `[0, 1]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct SplinePoint {
    pub x: f64,
    pub y: f64,
}

impl SplinePoint {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// Hardware calibration (Stage 1).
///
/// JSON uses `scale_pos_x` etc. (the contract schema); `cal_pos_x` etc. are
/// accepted as aliases on input.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CalibrationConfig {
    pub center_x: f64,
    pub center_y: f64,
    #[serde(alias = "cal_pos_x")]
    pub scale_pos_x: f64,
    #[serde(alias = "cal_neg_x")]
    pub scale_neg_x: f64,
    #[serde(alias = "cal_pos_y")]
    pub scale_pos_y: f64,
    #[serde(alias = "cal_neg_y")]
    pub scale_neg_y: f64,
}

impl Default for CalibrationConfig {
    fn default() -> Self {
        Self {
            center_x: 0.0,
            center_y: 0.0,
            scale_pos_x: 1.0,
            scale_neg_x: 1.0,
            scale_pos_y: 1.0,
            scale_neg_y: 1.0,
        }
    }
}

/// Outer ring ("edge binding") configuration (Stage 7).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OuterRingConfig {
    pub enabled: bool,
    pub radius: f64,
    pub invert: bool,
    pub binding: OuterRingBinding,
}

impl Default for OuterRingConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            radius: 0.9,
            invert: false,
            binding: OuterRingBinding::None,
        }
    }
}

/// Full per-stick configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StickConfig {
    pub inner_shape: InnerShape,
    pub inner_deadzone: f64,
    pub inner_deadzone_y: Option<f64>,
    pub inner_exponent: f64,
    pub deadzone_rescale: DeadzoneRescale,
    pub axial_deadzone: f64,
    pub cardinal_snap_deg: f64,
    pub diagonal_snap_deg: f64,
    pub outer_deadzone: f64,
    pub outer_shape: OuterShape,
    pub outer_exponent: f64,
    pub squareness: f64,
    pub square_algorithm: SquareAlgorithm,
    pub anti_deadzone: f64,
    pub anti_deadzone_shape: AntiDeadzoneShape,
    pub anti_deadzone_buffer: f64,
    pub response_curve: ResponseCurve,
    pub curve_mode: CurveMode,
    pub curve_exponent: f64,
    pub spline_points: Vec<SplinePoint>,
    pub horizontal_scale: f64,
    pub vertical_scale: f64,
    pub rotation_deg: f64,
    pub invert_x: bool,
    pub invert_y: bool,
    pub swap_axes: bool,
    pub calibration: CalibrationConfig,
    pub outer_ring: OuterRingConfig,
}

pub fn default_spline_points() -> Vec<SplinePoint> {
    vec![
        SplinePoint::new(0.0, 0.0),
        SplinePoint::new(0.25, 0.25),
        SplinePoint::new(0.5, 0.5),
        SplinePoint::new(0.75, 0.75),
        SplinePoint::new(1.0, 1.0),
    ]
}

impl Default for StickConfig {
    fn default() -> Self {
        Self {
            inner_shape: InnerShape::Circle,
            inner_deadzone: 0.05,
            inner_deadzone_y: None,
            inner_exponent: 2.0,
            deadzone_rescale: DeadzoneRescale::Scaled,
            axial_deadzone: 0.0,
            cardinal_snap_deg: 0.0,
            diagonal_snap_deg: 0.0,
            outer_deadzone: 0.96,
            outer_shape: OuterShape::Circle,
            outer_exponent: 4.0,
            squareness: 1.0,
            square_algorithm: SquareAlgorithm::FernandezGuasti,
            anti_deadzone: 0.0,
            anti_deadzone_shape: AntiDeadzoneShape::Cross,
            anti_deadzone_buffer: 0.0,
            response_curve: ResponseCurve::Linear,
            curve_mode: CurveMode::Auto,
            curve_exponent: 1.0,
            spline_points: default_spline_points(),
            horizontal_scale: 1.0,
            vertical_scale: 1.0,
            rotation_deg: 0.0,
            invert_x: false,
            invert_y: false,
            swap_axes: false,
            calibration: CalibrationConfig::default(),
            outer_ring: OuterRingConfig::default(),
        }
    }
}

/// L2 / R2 trigger configuration.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TriggerConfig {
    pub inner_deadzone: f64,
    pub outer_deadzone: f64,
    pub response_curve: ResponseCurve,
    pub curve_exponent: f64,
    pub hair_trigger_enabled: bool,
    pub hair_trigger_threshold: f64,
}

impl Default for TriggerConfig {
    fn default() -> Self {
        Self {
            inner_deadzone: 0.03,
            outer_deadzone: 0.95,
            response_curve: ResponseCurve::Linear,
            curve_exponent: 1.0,
            hair_trigger_enabled: false,
            hair_trigger_threshold: 0.35,
        }
    }
}

/// Rocket League in-game controller settings used by the simulator.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RocketLeagueConfig {
    pub controller_deadzone: f64,
    pub dodge_deadzone: f64,
    pub steering_sensitivity: f64,
    pub aerial_sensitivity: f64,
}

impl Default for RocketLeagueConfig {
    fn default() -> Self {
        Self {
            controller_deadzone: 0.05,
            dodge_deadzone: 0.65,
            steering_sensitivity: 1.3,
            aerial_sensitivity: 1.3,
        }
    }
}

/// A complete controller profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub description: String,
    pub left_stick: StickConfig,
    pub right_stick: StickConfig,
    pub left_trigger: TriggerConfig,
    pub right_trigger: TriggerConfig,
    pub rocket_league: RocketLeagueConfig,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            id: "default".into(),
            name: "Default".into(),
            description: String::new(),
            left_stick: StickConfig::default(),
            right_stick: StickConfig::default(),
            left_trigger: TriggerConfig::default(),
            right_trigger: TriggerConfig::default(),
            rocket_league: RocketLeagueConfig::default(),
        }
    }
}

/// A 2D point / vector in math coordinates (`+x` right, `+y` up).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct Vec2 {
    pub x: f64,
    pub y: f64,
}

impl Vec2 {
    pub const ZERO: Vec2 = Vec2 { x: 0.0, y: 0.0 };

    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn len(self) -> f64 {
        self.x.hypot(self.y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contract_example_profile_deserializes() {
        let json = r#"{
          "id": "rl-pro-square",
          "name": "RL Pro Square (Steam Clone)",
          "description": "x",
          "left_stick": {
            "inner_shape": "circle", "inner_deadzone": 0.05, "inner_deadzone_y": null,
            "axial_deadzone": 0.0, "outer_deadzone": 0.96, "outer_shape": "square",
            "squareness": 1.0, "square_algorithm": "fernandez_guasti",
            "anti_deadzone": 0.0, "anti_deadzone_shape": "cross", "anti_deadzone_buffer": 0.0,
            "response_curve": "extra_wide", "curve_exponent": 1.0,
            "spline_points": [{ "x": 0.0, "y": 0.0 }, { "x": 1.0, "y": 1.0 }],
            "horizontal_scale": 1.0, "vertical_scale": 1.0, "rotation_deg": 0.0,
            "invert_x": false, "invert_y": false, "swap_axes": false,
            "calibration": { "center_x": 0.0, "center_y": 0.0, "scale_pos_x": 1.0,
              "scale_neg_x": 1.0, "scale_pos_y": 1.0, "scale_neg_y": 1.0 },
            "outer_ring": { "enabled": true, "radius": 0.9, "invert": false, "binding": "btn_l3" }
          },
          "left_trigger": { "inner_deadzone": 0.03, "outer_deadzone": 0.95,
            "response_curve": "linear", "curve_exponent": 1.0,
            "hair_trigger_enabled": false, "hair_trigger_threshold": 0.35 },
          "rocket_league": { "controller_deadzone": 0.05, "dodge_deadzone": 0.65,
            "steering_sensitivity": 1.3, "aerial_sensitivity": 1.3 }
        }"#;
        let p: Profile = serde_json::from_str(json).unwrap();
        assert_eq!(p.left_stick.outer_shape, OuterShape::Square);
        assert_eq!(p.left_stick.response_curve, ResponseCurve::ExtraWide);
        assert_eq!(p.left_stick.outer_ring.binding, OuterRingBinding::BtnL3);
        // Missing right_stick falls back to defaults.
        assert_eq!(p.right_stick, StickConfig::default());
        let back = serde_json::to_value(&p).unwrap();
        assert_eq!(back["left_stick"]["square_algorithm"], "fernandez_guasti");
        assert_eq!(back["left_stick"]["calibration"]["scale_pos_x"], 1.0);
        assert!(back["left_stick"]["inner_deadzone_y"].is_null());
    }

    #[test]
    fn calibration_accepts_cal_aliases() {
        let c: CalibrationConfig =
            serde_json::from_str(r#"{"cal_pos_x": 0.8, "cal_neg_y": 0.9}"#).unwrap();
        assert_eq!(c.scale_pos_x, 0.8);
        assert_eq!(c.scale_neg_y, 0.9);
        assert_eq!(c.scale_neg_x, 1.0);
    }
}
