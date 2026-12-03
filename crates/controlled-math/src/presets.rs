//! Built-in universal deadzone presets.

use crate::types::*;

pub const PRESET_IDS: [&str; 12] = [
    "steam-square",
    "smooth-squircle",
    "precision-circle",
    "axial-cross",
    "octagonal-gate",
    "diamond-l1",
    "anti-drift-relaxed",
    "ingame-deadzone-cancel",
    "aerial-precision",
    "diagonal-lock",
    "fast-flick-aggressive",
    "drift-rescue-ellipse",
];

fn secondary_stick() -> StickConfig {
    StickConfig {
        inner_shape: InnerShape::Circle,
        inner_deadzone: 0.08,
        outer_deadzone: 0.95,
        outer_shape: OuterShape::Circle,
        squareness: 0.0,
        response_curve: ResponseCurve::Linear,
        ..StickConfig::default()
    }
}

/// Steam Input Square outer mapping with a clean radial inner deadzone.
pub fn steam_square() -> Profile {
    Profile {
        id: "steam-square".into(),
        name: "Steam Square (Radial Stretch)".into(),
        description: "Steam Input square outer boundary with a low circular inner deadzone and full (1, 1) diagonal reach.".into(),
        left_stick: StickConfig {
            inner_shape: InnerShape::Circle,
            inner_deadzone: 0.05,
            outer_deadzone: 0.96,
            outer_shape: OuterShape::Square,
            squareness: 1.0,
            square_algorithm: SquareAlgorithm::RadialStretch,
            anti_deadzone: 0.0,
            response_curve: ResponseCurve::Linear,
            ..StickConfig::default()
        },
        right_stick: secondary_stick(),
        left_trigger: TriggerConfig::default(),
        right_trigger: TriggerConfig::default(),
        rocket_league: RocketLeagueConfig::default(),
    }
}

/// Smooth C^∞ Fernández-Guasti squircle: circular precision near center, full corners at the rim.
pub fn smooth_squircle() -> Profile {
    Profile {
        id: "smooth-squircle".into(),
        name: "Smooth Squircle (FG-Squircle)".into(),
        description: "Smooth Fernandez-Guasti squircle mapping: circular feel near center, full square diagonals at the rim.".into(),
        left_stick: StickConfig {
            inner_shape: InnerShape::Circle,
            inner_deadzone: 0.06,
            outer_deadzone: 0.95,
            outer_shape: OuterShape::Square,
            squareness: 1.0,
            square_algorithm: SquareAlgorithm::FernandezGuasti,
            response_curve: ResponseCurve::Linear,
            ..StickConfig::default()
        },
        right_stick: secondary_stick(),
        left_trigger: TriggerConfig::default(),
        right_trigger: TriggerConfig::default(),
        rocket_league: RocketLeagueConfig::default(),
    }
}

/// Pure radial circle deadzone and circular outer gate with zero distortion.
pub fn precision_circle() -> Profile {
    Profile {
        id: "precision-circle".into(),
        name: "Precision Circle (1:1 Radial)".into(),
        description: "Uniform circular inner deadzone and circular outer boundary for true 1:1 angular fidelity.".into(),
        left_stick: StickConfig {
            inner_shape: InnerShape::Circle,
            inner_deadzone: 0.05,
            outer_deadzone: 0.96,
            outer_shape: OuterShape::Circle,
            squareness: 0.0,
            response_curve: ResponseCurve::Linear,
            ..StickConfig::default()
        },
        right_stick: secondary_stick(),
        left_trigger: TriggerConfig::default(),
        right_trigger: TriggerConfig::default(),
        rocket_league: RocketLeagueConfig::default(),
    }
}

/// Independent axial cross inner deadzone + cross anti-deadzone.
pub fn axial_cross() -> Profile {
    Profile {
        id: "axial-cross".into(),
        name: "Cardinal Cross + Anti-Deadzone".into(),
        description: "Independent X/Y axial inner deadzone with cross anti-deadzone to cancel game-engine axial deadzones.".into(),
        left_stick: StickConfig {
            inner_shape: InnerShape::Cross,
            inner_deadzone: 0.05,
            outer_deadzone: 0.97,
            outer_shape: OuterShape::Circle,
            squareness: 0.0,
            anti_deadzone: 0.05,
            anti_deadzone_shape: AntiDeadzoneShape::Cross,
            anti_deadzone_buffer: 0.0,
            response_curve: ResponseCurve::Linear,
            ..StickConfig::default()
        },
        right_stick: secondary_stick(),
        left_trigger: TriggerConfig::default(),
        right_trigger: TriggerConfig::default(),
        rocket_league: RocketLeagueConfig::default(),
    }
}

/// Octagonal 8-way notched outer gate with gentle cardinal and diagonal angle snapping.
pub fn octagonal_gate() -> Profile {
    Profile {
        id: "octagonal-gate".into(),
        name: "Octagonal 8-Way Gate".into(),
        description: "Classic 8-sided octagonal outer gate with subtle cardinal and diagonal angular snap wedges.".into(),
        left_stick: StickConfig {
            inner_shape: InnerShape::Circle,
            inner_deadzone: 0.06,
            cardinal_snap_deg: 4.0,
            diagonal_snap_deg: 4.0,
            outer_deadzone: 0.95,
            outer_shape: OuterShape::Octagon,
            response_curve: ResponseCurve::Linear,
            ..StickConfig::default()
        },
        right_stick: secondary_stick(),
        left_trigger: TriggerConfig::default(),
        right_trigger: TriggerConfig::default(),
        rocket_league: RocketLeagueConfig::default(),
    }
}

/// Manhattan L1 diamond inner deadzone with superellipse outer gate.
pub fn diamond_l1() -> Profile {
    Profile {
        id: "diamond-l1".into(),
        name: "Diamond Inner + Superellipse".into(),
        description: "Manhattan L1 diamond inner deadzone paired with a smooth p=4 superellipse outer boundary.".into(),
        left_stick: StickConfig {
            inner_shape: InnerShape::Diamond,
            inner_deadzone: 0.08,
            outer_deadzone: 0.96,
            outer_shape: OuterShape::Superellipse,
            outer_exponent: 4.0,
            response_curve: ResponseCurve::Linear,
            ..StickConfig::default()
        },
        right_stick: secondary_stick(),
        left_trigger: TriggerConfig::default(),
        right_trigger: TriggerConfig::default(),
        rocket_league: RocketLeagueConfig::default(),
    }
}

/// Larger inner deadzone + relaxed curve for worn/drifting sticks.
pub fn anti_drift_relaxed() -> Profile {
    Profile {
        id: "anti-drift-relaxed".into(),
        name: "Anti-Drift Precision (Relaxed)".into(),
        description: "Larger radial inner deadzone for drifting sticks paired with a relaxed response curve for fine control.".into(),
        left_stick: StickConfig {
            inner_shape: InnerShape::Circle,
            inner_deadzone: 0.12,
            outer_deadzone: 0.94,
            outer_shape: OuterShape::Square,
            squareness: 0.85,
            square_algorithm: SquareAlgorithm::FernandezGuasti,
            anti_deadzone: 0.04,
            anti_deadzone_shape: AntiDeadzoneShape::Circle,
            anti_deadzone_buffer: 0.02,
            response_curve: ResponseCurve::Relaxed,
            ..StickConfig::default()
        },
        right_stick: StickConfig { inner_deadzone: 0.12, ..secondary_stick() },
        left_trigger: TriggerConfig { inner_deadzone: 0.06, ..TriggerConfig::default() },
        right_trigger: TriggerConfig { inner_deadzone: 0.06, ..TriggerConfig::default() },
        rocket_league: RocketLeagueConfig::default(),
    }
}

/// Cancels a game's own 5% axial (cross) deadzone so the first millimetre of travel already counts.
pub fn ingame_deadzone_cancel() -> Profile {
    Profile {
        id: "ingame-deadzone-cancel".into(),
        name: "In-Game Deadzone Canceller (Cross 5%)".into(),
        description: "Tiny radial deadzone plus a 5% cross anti-deadzone that cancels the game's own axial deadzone, so steering and air roll respond from the first millimetre. Pair with an in-game controller deadzone of 0.05.".into(),
        left_stick: StickConfig {
            inner_shape: InnerShape::Circle,
            inner_deadzone: 0.03,
            outer_deadzone: 0.95,
            outer_shape: OuterShape::Square,
            squareness: 1.0,
            square_algorithm: SquareAlgorithm::RadialStretch,
            anti_deadzone: 0.05,
            anti_deadzone_shape: AntiDeadzoneShape::Cross,
            anti_deadzone_buffer: 0.0,
            response_curve: ResponseCurve::Linear,
            ..StickConfig::default()
        },
        right_stick: secondary_stick(),
        left_trigger: TriggerConfig { inner_deadzone: 0.02, ..TriggerConfig::default() },
        right_trigger: TriggerConfig { inner_deadzone: 0.02, ..TriggerConfig::default() },
        rocket_league: RocketLeagueConfig::default(),
    }
}

/// Soft centre for fine aerial corrections, squircle rim for full diagonal reach.
pub fn aerial_precision() -> Profile {
    Profile {
        id: "aerial-precision".into(),
        name: "Aerial Precision (Relaxed Squircle)".into(),
        description: "Relaxed radial curve gives finer control over small pitch/yaw corrections in the air, while a 70% squircle rim pushes full diagonals past a plain circle (about 0.76 per axis instead of 0.71) for fast rotations.".into(),
        left_stick: StickConfig {
            inner_shape: InnerShape::Circle,
            inner_deadzone: 0.04,
            outer_deadzone: 0.94,
            outer_shape: OuterShape::Square,
            squareness: 0.7,
            square_algorithm: SquareAlgorithm::FernandezGuasti,
            anti_deadzone: 0.02,
            anti_deadzone_shape: AntiDeadzoneShape::Circle,
            response_curve: ResponseCurve::Relaxed,
            curve_mode: CurveMode::Radial,
            ..StickConfig::default()
        },
        right_stick: secondary_stick(),
        left_trigger: TriggerConfig::default(),
        right_trigger: TriggerConfig::default(),
        rocket_league: RocketLeagueConfig::default(),
    }
}

/// Snaps near-diagonal input to exact 45° for consistent diagonal flips and cancels.
pub fn diagonal_lock() -> Profile {
    Profile {
        id: "diagonal-lock".into(),
        name: "Diagonal Lock (Speedflip / Wavedash)".into(),
        description: "Hybrid inner deadzone with 7° diagonal and 3° cardinal snap wedges: near-diagonal input lands on exact 45° for repeatable diagonal flips, flip cancels and wavedashes. Square rim reaches full (1, 1).".into(),
        left_stick: StickConfig {
            inner_shape: InnerShape::Hybrid,
            inner_deadzone: 0.05,
            axial_deadzone: 0.02,
            cardinal_snap_deg: 3.0,
            diagonal_snap_deg: 7.0,
            outer_deadzone: 0.95,
            outer_shape: OuterShape::Square,
            squareness: 1.0,
            square_algorithm: SquareAlgorithm::RadialStretch,
            response_curve: ResponseCurve::Linear,
            ..StickConfig::default()
        },
        right_stick: secondary_stick(),
        left_trigger: TriggerConfig::default(),
        right_trigger: TriggerConfig::default(),
        rocket_league: RocketLeagueConfig::default(),
    }
}

/// Fast ramp out of the centre for flicks, dribble corrections and quick turns.
pub fn fast_flick_aggressive() -> Profile {
    Profile {
        id: "fast-flick-aggressive".into(),
        name: "Fast Response (Aggressive Curve)".into(),
        description: "Aggressive response curve ramps up quickly out of a small cross deadzone, for snappy flicks, dribble corrections and fast ground turns. Squircle rim keeps diagonals at full strength.".into(),
        left_stick: StickConfig {
            inner_shape: InnerShape::Cross,
            inner_deadzone: 0.04,
            outer_deadzone: 0.93,
            outer_shape: OuterShape::Square,
            squareness: 1.0,
            square_algorithm: SquareAlgorithm::FernandezGuasti,
            response_curve: ResponseCurve::Aggressive,
            ..StickConfig::default()
        },
        right_stick: secondary_stick(),
        left_trigger: TriggerConfig::default(),
        right_trigger: TriggerConfig::default(),
        rocket_league: RocketLeagueConfig::default(),
    }
}

/// Elliptical deadzone for pads that drift mostly on one axis (common on worn DualSense sticks).
pub fn drift_rescue_ellipse() -> Profile {
    Profile {
        id: "drift-rescue-ellipse".into(),
        name: "Vertical Drift Rescue (Ellipse)".into(),
        description: "Elliptical inner deadzone (10% horizontal, 16% vertical) for sticks that drift mostly forward/back, with a circular anti-deadzone so small inputs still register outside the drift zone.".into(),
        left_stick: StickConfig {
            inner_shape: InnerShape::Ellipse,
            inner_deadzone: 0.10,
            inner_deadzone_y: Some(0.16),
            outer_deadzone: 0.94,
            outer_shape: OuterShape::Square,
            squareness: 0.85,
            square_algorithm: SquareAlgorithm::FernandezGuasti,
            anti_deadzone: 0.03,
            anti_deadzone_shape: AntiDeadzoneShape::Circle,
            anti_deadzone_buffer: 0.02,
            response_curve: ResponseCurve::Linear,
            ..StickConfig::default()
        },
        right_stick: StickConfig { inner_deadzone: 0.12, ..secondary_stick() },
        left_trigger: TriggerConfig { inner_deadzone: 0.05, ..TriggerConfig::default() },
        right_trigger: TriggerConfig { inner_deadzone: 0.05, ..TriggerConfig::default() },
        rocket_league: RocketLeagueConfig::default(),
    }
}

// Legacy aliases kept for internal crate tests.
pub fn rl_pro_square() -> Profile {
    steam_square()
}
pub fn rl_smooth_squircle() -> Profile {
    smooth_squircle()
}
pub fn rl_native_cross() -> Profile {
    axial_cross()
}
pub fn rl_speedflip() -> Profile {
    octagonal_gate()
}
pub fn rl_anti_drift() -> Profile {
    anti_drift_relaxed()
}

/// All built-in presets in display order.
pub fn builtin_presets() -> Vec<Profile> {
    vec![
        steam_square(),
        smooth_squircle(),
        precision_circle(),
        axial_cross(),
        octagonal_gate(),
        diamond_l1(),
        anti_drift_relaxed(),
        ingame_deadzone_cancel(),
        aerial_precision(),
        diagonal_lock(),
        fast_flick_aggressive(),
        drift_rescue_ellipse(),
    ]
}

/// Look up a built-in preset by id.
pub fn builtin_preset(id: &str) -> Option<Profile> {
    builtin_presets().into_iter().find(|p| p.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process_stick;

    #[test]
    fn ids_and_names() {
        let p = builtin_presets();
        let ids: Vec<_> = p.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, PRESET_IDS);
        assert!(builtin_preset("steam-square").is_some());
        assert!(builtin_preset("octagonal-gate").is_some());
        assert!(builtin_preset("nope").is_none());
    }

    #[test]
    fn square_presets_reach_full_diagonal() {
        let d = std::f64::consts::FRAC_1_SQRT_2;
        for id in ["steam-square", "smooth-squircle"] {
            let p = builtin_preset(id).unwrap();
            let out = process_stick(&p.left_stick, crate::Vec2::new(d, d)).output;
            assert!(out.x > 0.99 && out.y > 0.99, "{id}: {out:?}");
        }
    }

    #[test]
    fn rl_presets_behave_as_described() {
        let d = std::f64::consts::FRAC_1_SQRT_2;
        // Canceller: just outside the 3% radial deadzone the output already clears a 5% cross deadzone.
        let p = builtin_preset("ingame-deadzone-cancel").unwrap();
        let out = process_stick(&p.left_stick, crate::Vec2::new(0.06, 0.0)).output;
        assert!(out.x >= 0.05, "{out:?}");
        // Diagonal lock: 40° snaps to 45°.
        let p = builtin_preset("diagonal-lock").unwrap();
        let a = 40f64.to_radians();
        let out = process_stick(&p.left_stick, crate::Vec2::new(0.9 * a.cos(), 0.9 * a.sin())).output;
        assert!((out.y.atan2(out.x).to_degrees() - 45.0).abs() < 0.5, "{out:?}");
        // Drift rescue: 12% vertical drift is swallowed, 12% horizontal is not.
        let p = builtin_preset("drift-rescue-ellipse").unwrap();
        assert_eq!(process_stick(&p.left_stick, crate::Vec2::new(0.0, 0.12)).output, crate::Vec2::new(0.0, 0.0));
        assert!(process_stick(&p.left_stick, crate::Vec2::new(0.12, 0.0)).output.x > 0.0);
        // Aerial precision: softer than linear near the centre, full diagonal at the rim.
        let p = builtin_preset("aerial-precision").unwrap();
        assert!(process_stick(&p.left_stick, crate::Vec2::new(0.3, 0.0)).output.x < 0.3);
        let out = process_stick(&p.left_stick, crate::Vec2::new(d, d)).output;
        assert!(out.x > 0.75 && out.y > 0.75, "{out:?}");
        // Fast response: stronger than linear near the centre.
        let p = builtin_preset("fast-flick-aggressive").unwrap();
        assert!(process_stick(&p.left_stick, crate::Vec2::new(0.3, 0.0)).output.x > 0.3);
    }

    #[test]
    fn presets_round_trip_json() {
        for p in builtin_presets() {
            let json = serde_json::to_string(&p).unwrap();
            let back: Profile = serde_json::from_str(&json).unwrap();
            assert_eq!(back, p);
        }
    }
}
