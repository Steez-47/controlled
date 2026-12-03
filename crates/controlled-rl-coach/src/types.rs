use controlled_math::CalibrationConfig;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct StickSample {
    pub timestamp_ms: u64,
    pub raw_x: f64,
    pub raw_y: f64,
    pub out_x: f64,
    pub out_y: f64,
    pub jump_pressed: bool,
    pub boost_pressed: bool,
    pub air_roll_pressed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeedflipReport {
    pub attempt_detected: bool,
    pub flip_angle_deg: f64,
    /// The time to the first observed cancel sample, or -1.0 if none was observed.
    pub cancel_time_ms: f64,
    /// Deviation from straight down, or -1.0 if none was observed.
    pub cancel_verticality_deg: f64,
    pub first_jump_to_flip_ms: f64,
    pub score: u8,
    pub grade: String,
    pub recommendations: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct HalfFlipStallReport {
    /// Mean angular error relative to the intended cardinal.
    pub cardinal_deviation_deg: f64,
    /// Mean absolute off-axis output divided by stick radius.
    pub accidental_bleed_ratio: f64,
    /// The 95th percentile absolute off-axis output, capped at 0.5.
    pub suggested_axial_deadzone: f64,
    pub score: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CircularityReport {
    pub avg_error_pct: f64,
    pub max_error_pct: f64,
    /// Raw radii in 5° sectors, counterclockwise from +X. Empty sectors are zero.
    pub sector_max_radii: Vec<f64>,
    pub rest_center_x: f64,
    pub rest_center_y: f64,
    /// The 99th percentile distance from the measured resting center.
    pub rest_jitter_radius: f64,
    pub recommended_calibration: CalibrationRecommendation,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CalibrationRecommendation {
    pub center_x: f64,
    pub center_y: f64,
    pub scale_pos_x: f64,
    pub scale_neg_x: f64,
    pub scale_pos_y: f64,
    pub scale_neg_y: f64,
    pub recommended_inner_deadzone: f64,
    pub recommended_outer_deadzone: f64,
}

impl From<CalibrationRecommendation> for CalibrationConfig {
    fn from(recommendation: CalibrationRecommendation) -> Self {
        Self {
            center_x: recommendation.center_x,
            center_y: recommendation.center_y,
            scale_pos_x: recommendation.scale_pos_x,
            scale_neg_x: recommendation.scale_neg_x,
            scale_pos_y: recommendation.scale_pos_y,
            scale_neg_y: recommendation.scale_neg_y,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct PollingStatsReport {
    pub sample_count: usize,
    pub avg_hz: f64,
    pub min_interval_us: u64,
    pub p50_interval_us: u64,
    pub p95_interval_us: u64,
    pub p99_interval_us: u64,
    pub max_interval_us: u64,
    pub jitter_us: f64,
    pub detected_tier_hz: u32,
}
