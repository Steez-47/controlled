//! Rocket League in-game simulator (contract §2 "Rocket League In-Game Simulator").

use serde::{Deserialize, Serialize};

use crate::types::{RocketLeagueConfig, Vec2};

/// Dodge outcome when pressing jump in the air with the given stick position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DodgeType {
    #[default]
    DoubleJump,
    FrontFlip,
    BackFlip,
    LeftFlip,
    RightFlip,
    DiagonalFrontLeft,
    DiagonalFrontRight,
    DiagonalBackLeft,
    DiagonalBackRight,
}

/// Rocket League simulation result for one stick.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct RocketLeagueOutput {
    pub steer: f64,
    pub aerial_yaw: f64,
    pub aerial_pitch: f64,
    pub will_dodge: bool,
    pub dodge_type: DodgeType,
    pub diagonal_saturation: f64,
}

fn rl_axis(v: f64, dz: f64) -> f64 {
    if v.abs() <= dz {
        0.0
    } else {
        v.signum() * (v.abs() - dz) / (1.0 - dz)
    }
}

/// Classify a dodge direction into one of 8 sectors (45° each, centred on the
/// cardinals/diagonals). `+y` (stick up) is a front flip.
pub fn classify_dodge(ox: f64, oy: f64) -> DodgeType {
    let deg = oy.atan2(ox).to_degrees(); // (-180, 180], 0 = right, 90 = up
    let sector = (((deg + 360.0 + 22.5) % 360.0) / 45.0).floor() as i32 % 8;
    match sector {
        0 => DodgeType::RightFlip,
        1 => DodgeType::DiagonalFrontRight,
        2 => DodgeType::FrontFlip,
        3 => DodgeType::DiagonalFrontLeft,
        4 => DodgeType::LeftFlip,
        5 => DodgeType::DiagonalBackLeft,
        6 => DodgeType::BackFlip,
        _ => DodgeType::DiagonalBackRight,
    }
}

/// Simulate how Rocket League interprets the processed virtual stick output.
pub fn simulate_rocket_league(cfg: &RocketLeagueConfig, out: Vec2) -> RocketLeagueOutput {
    let (ox, oy) = (
        if out.x.is_finite() { out.x.clamp(-1.0, 1.0) } else { 0.0 },
        if out.y.is_finite() { out.y.clamp(-1.0, 1.0) } else { 0.0 },
    );
    let dz = if cfg.controller_deadzone.is_finite() { cfg.controller_deadzone.clamp(0.0, 0.99) } else { 0.0 };
    let rx = rl_axis(ox, dz);
    let ry = rl_axis(oy, dz);

    let steer = (rx * cfg.steering_sensitivity).clamp(-1.0, 1.0);
    let aerial_yaw = (rx * cfg.aerial_sensitivity).clamp(-1.0, 1.0);
    let aerial_pitch = (ry * cfg.aerial_sensitivity).clamp(-1.0, 1.0);

    let dodge_magnitude = ox.abs().max(oy.abs());
    let will_dodge = dodge_magnitude > 0.0 && dodge_magnitude >= cfg.dodge_deadzone;
    let dodge_type = if will_dodge { classify_dodge(ox, oy) } else { DodgeType::DoubleJump };

    let diagonal_saturation = if aerial_yaw != 0.0 && aerial_pitch != 0.0 {
        aerial_yaw.abs().min(aerial_pitch.abs())
    } else {
        0.0
    };

    RocketLeagueOutput {
        steer: steer + 0.0,
        aerial_yaw: aerial_yaw + 0.0,
        aerial_pitch: aerial_pitch + 0.0,
        will_dodge,
        dodge_type,
        diagonal_saturation,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn native_cross_deadzone_and_sensitivity() {
        let cfg = RocketLeagueConfig::default(); // dz 0.05, sens 1.3
        let r = simulate_rocket_league(&cfg, Vec2::new(0.04, -0.03));
        assert_eq!(r.steer, 0.0);
        assert_eq!(r.aerial_pitch, 0.0);
        let r = simulate_rocket_league(&cfg, Vec2::new(0.525, 0.0));
        assert!(close(r.steer, 0.5 * 1.3));
        let r = simulate_rocket_league(&cfg, Vec2::new(-1.0, 1.0));
        assert_eq!(r.steer, -1.0);
        assert_eq!(r.aerial_pitch, 1.0);
    }

    #[test]
    fn dodge_classification_all_directions() {
        let cases = [
            ((0.0, 0.0), DodgeType::DoubleJump),
            ((0.3, 0.3), DodgeType::DoubleJump), // below 0.65 dodge deadzone
            ((0.0, 1.0), DodgeType::FrontFlip),
            ((0.0, -1.0), DodgeType::BackFlip),
            ((-1.0, 0.0), DodgeType::LeftFlip),
            ((1.0, 0.0), DodgeType::RightFlip),
            ((-0.8, 0.8), DodgeType::DiagonalFrontLeft),
            ((0.8, 0.8), DodgeType::DiagonalFrontRight),
            ((-0.8, -0.8), DodgeType::DiagonalBackLeft),
            ((0.8, -0.8), DodgeType::DiagonalBackRight),
            ((0.2, 0.9), DodgeType::FrontFlip), // within 22.5° of up
        ];
        let cfg = RocketLeagueConfig::default();
        for ((x, y), expected) in cases {
            let r = simulate_rocket_league(&cfg, Vec2::new(x, y));
            assert_eq!(r.dodge_type, expected, "({x}, {y})");
            assert_eq!(r.will_dodge, expected != DodgeType::DoubleJump);
        }
    }

    #[test]
    fn dodge_threshold_is_chebyshev() {
        let cfg = RocketLeagueConfig { dodge_deadzone: 0.65, ..RocketLeagueConfig::default() };
        // Radius 0.66 on the diagonal: each axis only 0.467 → no dodge (square threshold).
        let d = 0.66 * std::f64::consts::FRAC_1_SQRT_2;
        assert!(!simulate_rocket_league(&cfg, Vec2::new(d, d)).will_dodge);
        // One axis at the threshold → dodge.
        assert!(simulate_rocket_league(&cfg, Vec2::new(0.65, 0.1)).will_dodge);
    }

    #[test]
    fn diagonal_saturation() {
        let cfg = RocketLeagueConfig::default();
        // Square-mapped full diagonal saturates both axes.
        let r = simulate_rocket_league(&cfg, Vec2::new(1.0, 1.0));
        assert!(close(r.diagonal_saturation, 1.0));
        // Circular full diagonal (0.707) after RL deadzone & 1.3x: (0.707-0.05)/0.95*1.3 = 0.899.
        let d = std::f64::consts::FRAC_1_SQRT_2;
        let r = simulate_rocket_league(&cfg, Vec2::new(d, d));
        assert!(close(r.diagonal_saturation, ((d - 0.05) / 0.95) * 1.3));
        assert_eq!(r.dodge_type, DodgeType::DiagonalFrontRight);
        // Single-axis input → 0.
        assert_eq!(simulate_rocket_league(&cfg, Vec2::new(1.0, 0.0)).diagonal_saturation, 0.0);
    }

    #[test]
    fn serializes_snake_case() {
        let s = serde_json::to_string(&DodgeType::DiagonalFrontRight).unwrap();
        assert_eq!(s, "\"diagonal_front_right\"");
        assert_eq!(serde_json::to_string(&DodgeType::DoubleJump).unwrap(), "\"double_jump\"");
    }
}
