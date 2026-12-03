//! Deterministic golden parity test vector generator and verifier for
//! cross-language Rust (`controlled-math`) <-> TypeScript (`web/src/math`) parity.

use std::f64::consts::FRAC_1_SQRT_2;

use controlled_math::{
    builtin_presets, process_stick, process_trigger, simulate_rocket_league, AntiDeadzoneShape,
    CalibrationConfig, InnerShape, OuterRingBinding, OuterRingConfig, OuterShape, ResponseCurve,
    RocketLeagueConfig, RocketLeagueOutput, SplinePoint, SquareAlgorithm, StickConfig,
    TriggerConfig, Vec2,
};
use serde::{Deserialize, Serialize};

/// A single golden parity vector covering stick pipeline, Rocket League sim,
/// and trigger processing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParityVector {
    pub name: String,
    pub stick_config: StickConfig,
    pub rl_config: RocketLeagueConfig,
    pub raw_x: f64,
    pub raw_y: f64,
    pub expected_calibrated_x: f64,
    pub expected_calibrated_y: f64,
    pub expected_out_x: f64,
    pub expected_out_y: f64,
    pub expected_outer_ring: bool,
    pub expected_rl: RocketLeagueOutput,
    pub trigger_config: TriggerConfig,
    pub raw_trigger: f64,
    pub expected_trigger_out: f64,
}

fn bare_stick() -> StickConfig {
    StickConfig {
        inner_shape: InnerShape::Circle,
        inner_deadzone: 0.0,
        inner_deadzone_y: None,
        axial_deadzone: 0.0,
        outer_deadzone: 1.0,
        outer_shape: OuterShape::Circle,
        squareness: 0.0,
        square_algorithm: SquareAlgorithm::FernandezGuasti,
        anti_deadzone: 0.0,
        anti_deadzone_shape: AntiDeadzoneShape::Cross,
        anti_deadzone_buffer: 0.0,
        response_curve: ResponseCurve::Linear,
        curve_exponent: 1.0,
        spline_points: vec![
            SplinePoint::new(0.0, 0.0),
            SplinePoint::new(0.25, 0.25),
            SplinePoint::new(0.5, 0.5),
            SplinePoint::new(0.75, 0.75),
            SplinePoint::new(1.0, 1.0),
        ],
        horizontal_scale: 1.0,
        vertical_scale: 1.0,
        rotation_deg: 0.0,
        invert_x: false,
        invert_y: false,
        swap_axes: false,
        calibration: CalibrationConfig::default(),
        outer_ring: OuterRingConfig::default(),
        ..StickConfig::default()
    }
}

fn nonlinear_5pt_spline() -> Vec<SplinePoint> {
    vec![
        SplinePoint::new(0.0, 0.0),
        SplinePoint::new(0.2, 0.06),
        SplinePoint::new(0.5, 0.35),
        SplinePoint::new(0.8, 0.88),
        SplinePoint::new(1.0, 1.0),
    ]
}

fn trigger_suite() -> Vec<(TriggerConfig, f64)> {
    let base = TriggerConfig {
        inner_deadzone: 0.05,
        outer_deadzone: 0.95,
        response_curve: ResponseCurve::Linear,
        curve_exponent: 1.0,
        hair_trigger_enabled: false,
        hair_trigger_threshold: 0.35,
    };
    vec![
        (base, 0.0),
        (base, 0.04),
        (base, 0.05),
        (base, 0.50),
        (base, 0.95),
        (base, 1.0),
        (TriggerConfig { response_curve: ResponseCurve::Aggressive, ..base }, 0.35),
        (TriggerConfig { response_curve: ResponseCurve::Relaxed, ..base }, 0.55),
        (TriggerConfig { response_curve: ResponseCurve::Wide, ..base }, 0.60),
        (TriggerConfig { response_curve: ResponseCurve::ExtraWide, ..base }, 0.70),
        (TriggerConfig { response_curve: ResponseCurve::Power, curve_exponent: 0.4, ..base }, 0.40),
        (TriggerConfig { response_curve: ResponseCurve::Power, curve_exponent: 2.8, ..base }, 0.65),
        (TriggerConfig { response_curve: ResponseCurve::CustomSpline, ..base }, 0.50),
        (
            TriggerConfig {
                hair_trigger_enabled: true,
                hair_trigger_threshold: 0.35,
                response_curve: ResponseCurve::Relaxed,
                ..base
            },
            0.25,
        ),
        (
            TriggerConfig {
                hair_trigger_enabled: true,
                hair_trigger_threshold: 0.35,
                response_curve: ResponseCurve::Relaxed,
                ..base
            },
            0.40,
        ),
        (
            TriggerConfig {
                inner_deadzone: 0.15,
                outer_deadzone: 0.85,
                hair_trigger_enabled: true,
                hair_trigger_threshold: 0.50,
                ..base
            },
            0.50,
        ),
        (
            TriggerConfig {
                inner_deadzone: 0.50,
                outer_deadzone: 0.50, // degenerate -> min span 0.01
                ..base
            },
            0.505,
        ),
    ]
}

fn make_vector(
    name: impl Into<String>,
    stick_config: StickConfig,
    rl_config: RocketLeagueConfig,
    raw_x: f64,
    raw_y: f64,
    trigger_config: TriggerConfig,
    raw_trigger: f64,
) -> ParityVector {
    let stick_out = process_stick(&stick_config, Vec2::new(raw_x, raw_y));
    let expected_rl = simulate_rocket_league(&rl_config, stick_out.output);
    let expected_trigger_out = process_trigger(&trigger_config, raw_trigger);
    ParityVector {
        name: name.into(),
        stick_config,
        rl_config,
        raw_x,
        raw_y,
        expected_calibrated_x: stick_out.calibrated.x,
        expected_calibrated_y: stick_out.calibrated.y,
        expected_out_x: stick_out.output.x,
        expected_out_y: stick_out.output.y,
        expected_outer_ring: stick_out.outer_ring_active,
        expected_rl,
        trigger_config,
        raw_trigger,
        expected_trigger_out,
    }
}

/// Build the full deterministic suite of 100+ golden cross-language parity test vectors.
pub fn build_parity_vectors() -> Vec<ParityVector> {
    let triggers = trigger_suite();
    let mut vectors: Vec<ParityVector> = Vec::with_capacity(160);
    let mut trig_idx = 0usize;

    let mut push = |name: String,
                    stick_cfg: StickConfig,
                    rl_cfg: RocketLeagueConfig,
                    rx: f64,
                    ry: f64| {
        let (tcfg, tr) = triggers[trig_idx % triggers.len()];
        trig_idx += 1;
        vectors.push(make_vector(name, stick_cfg, rl_cfg, rx, ry, tcfg, tr));
    };

    let default_rl = RocketLeagueConfig::default();

    // =========================================================================
    // 1. All 5 Inner Deadzone Shapes (24 vectors)
    // =========================================================================
    {
        let cfg = StickConfig {
            inner_shape: InnerShape::None,
            inner_deadzone: 0.15,
            outer_deadzone: 0.85,
            ..bare_stick()
        };
        for (tag, rx, ry) in [
            ("origin", 0.0, 0.0),
            ("micro", 0.02, -0.01),
            ("mid", 0.425, 0.0),
            ("past_outer", 0.92, -0.45),
        ] {
            push(format!("inner_none_{tag}"), cfg.clone(), default_rl, rx, ry);
        }
    }
    {
        let cfg = StickConfig {
            inner_shape: InnerShape::Circle,
            inner_deadzone: 0.15,
            outer_deadzone: 0.90,
            ..bare_stick()
        };
        for (tag, rx, ry) in [
            ("inside", 0.08, 0.09),
            ("boundary", 0.15, 0.0),
            ("cardinal", 0.525, 0.0),
            ("diagonal", 0.45, -0.45),
            ("past_outer", -0.80, 0.65),
        ] {
            push(format!("inner_circle_{tag}"), cfg.clone(), default_rl, rx, ry);
        }
    }
    {
        // Asymmetric cross deadzone: X = 0.10, Y = 0.30
        let cfg = StickConfig {
            inner_shape: InnerShape::Cross,
            inner_deadzone: 0.10,
            inner_deadzone_y: Some(0.30),
            outer_deadzone: 0.95,
            outer_shape: OuterShape::Cross,
            ..bare_stick()
        };
        for (tag, rx, ry) in [
            ("both_dead", 0.08, -0.25),
            ("x_live_y_dead", 0.55, 0.25),
            ("x_dead_y_live", -0.09, -0.65),
            ("both_live_pos", 0.60, 0.70),
            ("both_live_neg", -0.80, -0.85),
            ("outer_clamp", 1.0, -1.0),
        ] {
            push(format!("inner_cross_asym_{tag}"), cfg.clone(), default_rl, rx, ry);
        }
    }
    {
        let cfg = StickConfig {
            inner_shape: InnerShape::Square,
            inner_deadzone: 0.20,
            outer_deadzone: 0.95,
            ..bare_stick()
        };
        for (tag, rx, ry) in [
            // r = 0.226 > 0.20, yet Chebyshev max = 0.16 <= 0.20 -> dead
            ("inside_chebyshev", 0.16, 0.16),
            ("asym_mid", 0.60, 0.30),
            ("neg_diag", -0.55, -0.55),
            ("outer_rim", 0.98, -0.40),
        ] {
            push(format!("inner_square_{tag}"), cfg.clone(), default_rl, rx, ry);
        }
    }
    {
        let cfg = StickConfig {
            inner_shape: InnerShape::Hybrid,
            inner_deadzone: 0.10,
            axial_deadzone: 0.15,
            outer_deadzone: 0.95,
            ..bare_stick()
        };
        for (tag, rx, ry) in [
            ("inside_radial", 0.05, 0.05),
            ("snap_y_zero", 0.85, 0.08),
            ("snap_x_zero", -0.09, -0.80),
            ("diag_past_axial", 0.55, 0.50),
            ("cardinal_max", 0.96, 0.0),
        ] {
            push(format!("inner_hybrid_{tag}"), cfg.clone(), default_rl, rx, ry);
        }
    }

    // =========================================================================
    // 2. All 3 Outer Shapes + All 3 Square Algorithms at s = 0.0, 0.5, 1.0 (33 vectors)
    // =========================================================================
    {
        let cfg_circle = StickConfig { outer_shape: OuterShape::Circle, ..bare_stick() };
        for (tag, rx, ry) in [
            ("inside", 0.35, -0.45),
            ("clamp_corner", 0.95, 0.95),
            ("rim_diag", -FRAC_1_SQRT_2, FRAC_1_SQRT_2),
        ] {
            push(format!("outer_circle_{tag}"), cfg_circle.clone(), default_rl, rx, ry);
        }

        let cfg_cross = StickConfig {
            inner_shape: InnerShape::Cross,
            inner_deadzone: 0.05,
            outer_deadzone: 0.90,
            outer_shape: OuterShape::Cross,
            ..bare_stick()
        };
        for (tag, rx, ry) in [
            ("mid", 0.50, -0.50),
            ("corner_sat", 0.95, 0.95),
            ("neg_corner", -0.92, -0.92),
        ] {
            push(format!("outer_cross_{tag}"), cfg_cross.clone(), default_rl, rx, ry);
        }

        let algs = [
            ("radial_stretch", SquareAlgorithm::RadialStretch),
            ("fernandez_guasti", SquareAlgorithm::FernandezGuasti),
            ("elliptical_grid", SquareAlgorithm::EllipticalGrid),
        ];
        let squareness_vals = [("s00", 0.0), ("s05", 0.5), ("s10", 1.0)];
        let pts = [
            ("cardinal", 0.80, 0.0),
            ("mid_diag", 0.45, -0.45),
            ("rim_diag", FRAC_1_SQRT_2, FRAC_1_SQRT_2),
        ];

        for (alg_name, alg) in algs {
            for (s_name, s) in squareness_vals {
                let cfg = StickConfig {
                    outer_shape: OuterShape::Square,
                    square_algorithm: alg,
                    squareness: s,
                    ..bare_stick()
                };
                for (pt_name, rx, ry) in pts {
                    push(
                        format!("outer_square_{alg_name}_{s_name}_{pt_name}"),
                        cfg.clone(),
                        default_rl,
                        rx,
                        ry,
                    );
                }
            }
        }
    }

    // =========================================================================
    // 3. All 7 Response Curves including non-linear 5-point custom_spline (24 vectors)
    // =========================================================================
    {
        let curves = [
            ("linear", ResponseCurve::Linear),
            ("aggressive", ResponseCurve::Aggressive),
            ("relaxed", ResponseCurve::Relaxed),
            ("wide", ResponseCurve::Wide),
            ("extra_wide", ResponseCurve::ExtraWide),
        ];
        for (cname, curve) in curves {
            let radial = StickConfig {
                inner_shape: InnerShape::Circle,
                inner_deadzone: 0.05,
                outer_deadzone: 0.95,
                response_curve: curve,
                ..bare_stick()
            };
            push(format!("curve_{cname}_radial"), radial, default_rl, 0.40, 0.30);

            let cross = StickConfig {
                inner_shape: InnerShape::Cross,
                inner_deadzone: 0.05,
                outer_deadzone: 0.95,
                outer_shape: OuterShape::Cross,
                response_curve: curve,
                ..bare_stick()
            };
            push(format!("curve_{cname}_cross"), cross, default_rl, -0.50, 0.25);
        }

        for (tag, exp, rx, ry) in [
            ("exp_04", 0.4, 0.30, 0.40),
            ("exp_25", 2.5, -0.45, 0.35),
            ("exp_clamped_hi", 6.0, 0.50, 0.50),
        ] {
            let cfg = StickConfig {
                response_curve: ResponseCurve::Power,
                curve_exponent: exp,
                ..bare_stick()
            };
            push(format!("curve_power_{tag}"), cfg, default_rl, rx, ry);
        }

        // Non-linear 5-point custom spline sweep
        let spline_cfg = StickConfig {
            response_curve: ResponseCurve::CustomSpline,
            spline_points: nonlinear_5pt_spline(),
            ..bare_stick()
        };
        for (tag, rx, ry) in [
            ("r010", 0.10, 0.0),
            ("r020_knot", 0.20, 0.0),
            ("r035", 0.35, 0.0),
            ("r050_knot", 0.50, 0.0),
            ("r065", 0.65, 0.0),
            ("r085", 0.85, 0.0),
            ("diag_neg", -0.42, -0.42),
            ("origin", 0.0, 0.0),
            ("full_rim", 1.0, 0.0),
        ] {
            push(format!("curve_spline5_{tag}"), spline_cfg.clone(), default_rl, rx, ry);
        }

        // Custom spline in per-axis Cross mode
        let spline_cross = StickConfig {
            inner_shape: InnerShape::Cross,
            outer_shape: OuterShape::Cross,
            response_curve: ResponseCurve::CustomSpline,
            spline_points: nonlinear_5pt_spline(),
            ..bare_stick()
        };
        push("curve_spline5_cross_per_axis".into(), spline_cross, default_rl, 0.30, -0.75);

        // Unsorted custom spline without explicit (0,0)/(1,1) endpoints
        let spline_implicit = StickConfig {
            response_curve: ResponseCurve::CustomSpline,
            spline_points: vec![
                SplinePoint::new(0.75, 0.90),
                SplinePoint::new(0.25, 0.10),
                SplinePoint::new(0.50, 0.45),
            ],
            ..bare_stick()
        };
        push("curve_spline_implicit_unsorted".into(), spline_implicit, default_rl, 0.38, 0.22);
    }

    // =========================================================================
    // 4. Anti-Deadzone (Circle & Cross) with non-zero buffer (12 vectors)
    // =========================================================================
    {
        let adz_circle = StickConfig {
            anti_deadzone: 0.18,
            anti_deadzone_shape: AntiDeadzoneShape::Circle,
            anti_deadzone_buffer: 0.06,
            ..bare_stick()
        };
        for (tag, rx, ry) in [
            ("in_buffer", 0.03, 0.04),
            ("above_buffer", 0.08, 0.06),
            ("mid", 0.30, -0.40),
            ("diag", 0.50, 0.50),
            ("full", -1.0, 0.0),
        ] {
            push(format!("adz_circle_{tag}"), adz_circle.clone(), default_rl, rx, ry);
        }

        let adz_cross = StickConfig {
            anti_deadzone: 0.15,
            anti_deadzone_shape: AntiDeadzoneShape::Cross,
            anti_deadzone_buffer: 0.05,
            ..bare_stick()
        };
        for (tag, rx, ry) in [
            ("both_in_buf", 0.04, -0.05),
            ("x_live_y_buf", 0.25, 0.04),
            ("x_buf_y_live", -0.03, -0.40),
            ("both_live", 0.35, 0.60),
            ("neg_quad", -0.55, -0.20),
            ("full_corner", 1.0, -1.0),
        ] {
            push(format!("adz_cross_{tag}"), adz_cross.clone(), default_rl, rx, ry);
        }

        let adz_zero = StickConfig {
            anti_deadzone: 0.0,
            anti_deadzone_shape: AntiDeadzoneShape::Circle,
            anti_deadzone_buffer: 0.10,
            ..bare_stick()
        };
        push("adz_zero_noop_with_buffer".into(), adz_zero, default_rl, 0.05, 0.05);
    }

    // =========================================================================
    // 5. Calibration, Rotation, Axis Transforms, Scaling, Outer Ring (18 vectors)
    // =========================================================================
    {
        let cal_cfg = StickConfig {
            calibration: CalibrationConfig {
                center_x: 0.06,
                center_y: -0.04,
                scale_pos_x: 0.90,
                scale_neg_x: 0.85,
                scale_pos_y: 0.92,
                scale_neg_y: 0.88,
            },
            ..bare_stick()
        };
        for (tag, rx, ry) in [
            ("rest_center", 0.06, -0.04),
            ("pos_quad", 0.51, 0.42),
            ("neg_quad", -0.365, -0.48),
        ] {
            push(format!("cal_asymmetric_{tag}"), cal_cfg.clone(), default_rl, rx, ry);
        }

        for (tag, deg, rx, ry) in [
            ("rot_15", 15.0, 0.80, 0.0),
            ("rot_neg30", -30.0, 0.50, 0.50),
            ("rot_90", 90.0, 0.70, -0.20),
            ("rot_180", 180.0, 0.40, 0.60),
        ] {
            let cfg = StickConfig { rotation_deg: deg, ..bare_stick() };
            push(format!("transform_{tag}"), cfg, default_rl, rx, ry);
        }

        push(
            "transform_invert_x".into(),
            StickConfig { invert_x: true, ..bare_stick() },
            default_rl,
            0.45,
            0.65,
        );
        push(
            "transform_invert_y".into(),
            StickConfig { invert_y: true, ..bare_stick() },
            default_rl,
            0.45,
            0.65,
        );
        push(
            "transform_swap_axes".into(),
            StickConfig { swap_axes: true, ..bare_stick() },
            default_rl,
            0.25,
            -0.75,
        );
        push(
            "transform_swap_and_invert_both".into(),
            StickConfig { swap_axes: true, invert_x: true, invert_y: true, ..bare_stick() },
            default_rl,
            0.30,
            -0.80,
        );

        let scale_cfg = StickConfig {
            horizontal_scale: 1.35,
            vertical_scale: 0.75,
            ..bare_stick()
        };
        for (tag, rx, ry) in [
            ("mid", 0.40, 0.60),
            ("clamp_x", 0.85, 0.20),
            ("neg_scale", -0.90, -0.80),
        ] {
            push(format!("scale_asym_{tag}"), scale_cfg.clone(), default_rl, rx, ry);
        }

        let ring_normal = StickConfig {
            outer_ring: OuterRingConfig {
                enabled: true,
                radius: 0.85,
                invert: false,
                binding: OuterRingBinding::BtnL3,
            },
            ..bare_stick()
        };
        push("outer_ring_normal_off".into(), ring_normal.clone(), default_rl, 0.50, 0.50);
        push("outer_ring_normal_on".into(), ring_normal, default_rl, 0.65, 0.65);

        let ring_inv = StickConfig {
            outer_ring: OuterRingConfig {
                enabled: true,
                radius: 0.45,
                invert: true,
                binding: OuterRingBinding::BtnRb,
            },
            ..bare_stick()
        };
        push("outer_ring_invert_on".into(), ring_inv.clone(), default_rl, 0.20, 0.20);
        push("outer_ring_invert_off".into(), ring_inv, default_rl, 0.40, 0.40);
    }

    // =========================================================================
    // 6. Rocket League Dodge Classification (all 9 zones + double jump + edge) (15 vectors)
    // =========================================================================
    {
        let stick = StickConfig {
            outer_shape: OuterShape::Cross,
            inner_shape: InnerShape::Cross,
            inner_deadzone: 0.0,
            outer_deadzone: 1.0,
            ..bare_stick()
        };
        let rl_std = RocketLeagueConfig {
            controller_deadzone: 0.05,
            dodge_deadzone: 0.65,
            steering_sensitivity: 1.3,
            aerial_sensitivity: 1.3,
        };
        for (tag, rx, ry) in [
            ("double_jump_origin", 0.0, 0.0),
            ("double_jump_sub_threshold", 0.40, 0.40),
            ("front_flip", 0.0, 0.90),
            ("back_flip", 0.0, -0.90),
            ("left_flip", -0.90, 0.0),
            ("right_flip", 0.90, 0.0),
            ("diagonal_front_left", -0.85, 0.85),
            ("diagonal_front_right", 0.85, 0.85),
            ("diagonal_back_left", -0.85, -0.85),
            ("diagonal_back_right", 0.85, -0.85),
            // 20 deg off forward (+y) -> still front_flip (< 22.5 deg)
            ("sector_front_edge_20deg", 0.90 * 20.0_f64.to_radians().sin(), 0.90 * 20.0_f64.to_radians().cos()),
            // 25 deg off forward (+y) -> diagonal_front_right (> 22.5 deg)
            ("sector_diag_edge_25deg", 0.90 * 25.0_f64.to_radians().sin(), 0.90 * 25.0_f64.to_radians().cos()),
            // Chebyshev dodge threshold: radius 0.66 on 45deg => axis 0.4667 < 0.65 => double_jump
            ("chebyshev_diag_no_dodge", 0.66 * FRAC_1_SQRT_2, 0.66 * FRAC_1_SQRT_2),
            // Same radius 0.66 on cardinal => axis 0.66 >= 0.65 => right_flip
            ("chebyshev_cardinal_dodge", 0.66, 0.0),
        ] {
            push(format!("rl_dodge_{tag}"), stick.clone(), rl_std, rx, ry);
        }

        let rl_high_sens = RocketLeagueConfig {
            controller_deadzone: 0.08,
            dodge_deadzone: 0.50,
            steering_sensitivity: 2.0,
            aerial_sensitivity: 2.0,
        };
        push("rl_high_sensitivity_saturation".into(), stick, rl_high_sens, 0.62, -0.62);
    }

    // =========================================================================
    // 7. Built-in Presets & Full Kitchen-Sink Combined Pipeline (14 vectors)
    // =========================================================================
    for preset in builtin_presets() {
        push(
            format!("preset_{}_precision", preset.id.replace('-', "_")),
            preset.left_stick.clone(),
            preset.rocket_league,
            0.32,
            0.24,
        );
        push(
            format!("preset_{}_full_diag", preset.id.replace('-', "_")),
            preset.left_stick.clone(),
            preset.rocket_league,
            FRAC_1_SQRT_2,
            FRAC_1_SQRT_2,
        );
    }

    {
        let kitchen_sink = StickConfig {
            inner_shape: InnerShape::Hybrid,
            inner_deadzone: 0.06,
            inner_deadzone_y: None,
            axial_deadzone: 0.05,
            outer_deadzone: 0.94,
            outer_shape: OuterShape::Square,
            squareness: 0.85,
            square_algorithm: SquareAlgorithm::FernandezGuasti,
            anti_deadzone: 0.08,
            anti_deadzone_shape: AntiDeadzoneShape::Cross,
            anti_deadzone_buffer: 0.02,
            response_curve: ResponseCurve::CustomSpline,
            curve_exponent: 1.0,
            spline_points: nonlinear_5pt_spline(),
            horizontal_scale: 1.05,
            vertical_scale: 0.95,
            rotation_deg: 12.0,
            invert_x: false,
            invert_y: true,
            swap_axes: true,
            calibration: CalibrationConfig {
                center_x: 0.03,
                center_y: -0.02,
                scale_pos_x: 0.95,
                scale_neg_x: 0.92,
                scale_pos_y: 0.96,
                scale_neg_y: 0.93,
            },
            outer_ring: OuterRingConfig {
                enabled: true,
                radius: 0.88,
                invert: false,
                binding: OuterRingBinding::BtnEast,
            },
            ..StickConfig::default()
        };
        let rl_ks = RocketLeagueConfig {
            controller_deadzone: 0.06,
            dodge_deadzone: 0.60,
            steering_sensitivity: 1.45,
            aerial_sensitivity: 1.55,
        };
        for (tag, rx, ry) in [
            ("near_center", 0.04, -0.03),
            ("mid_diag", 0.48, 0.36),
            ("neg_diag", -0.62, -0.58),
            ("rim_outer_ring", 0.72, -0.68),
        ] {
            push(format!("kitchen_sink_{tag}"), kitchen_sink.clone(), rl_ks, rx, ry);
        }
    }

    vectors
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::PathBuf;

    use super::*;

    const TOL: f64 = 1e-9;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < TOL
    }

    #[test]
    fn parity_generator_is_deterministic_and_comprehensive() {
        let v1 = build_parity_vectors();
        let v2 = build_parity_vectors();
        assert_eq!(v1, v2);
        assert!(v1.len() >= 100, "expected 100+ parity vectors, got {}", v1.len());

        // Unique names across all vectors.
        let names: HashSet<&str> = v1.iter().map(|v| v.name.as_str()).collect();
        assert_eq!(names.len(), v1.len(), "duplicate parity vector names detected");

        // Verify all 5 inner shapes, 3 outer shapes, 3 square algorithms, 7 curves,
        // 2 anti-deadzone shapes, and all 9 dodge types are covered.
        let inner_shapes: HashSet<InnerShape> =
            v1.iter().map(|v| v.stick_config.inner_shape).collect();
        assert!(inner_shapes.len() >= 5);

        let outer_shapes: HashSet<OuterShape> =
            v1.iter().map(|v| v.stick_config.outer_shape).collect();
        assert!(outer_shapes.len() >= 3);

        let sq_algs: HashSet<SquareAlgorithm> = v1
            .iter()
            .filter(|v| v.stick_config.outer_shape == OuterShape::Square)
            .map(|v| v.stick_config.square_algorithm)
            .collect();
        assert_eq!(sq_algs.len(), 3);

        let curves: HashSet<ResponseCurve> =
            v1.iter().map(|v| v.stick_config.response_curve).collect();
        assert_eq!(curves.len(), 7);

        let adz_shapes: HashSet<AntiDeadzoneShape> = v1
            .iter()
            .filter(|v| v.stick_config.anti_deadzone > 0.0)
            .map(|v| v.stick_config.anti_deadzone_shape)
            .collect();
        assert_eq!(adz_shapes.len(), 2);

        let dodge_types: HashSet<_> = v1.iter().map(|v| v.expected_rl.dodge_type).collect();
        assert_eq!(dodge_types.len(), 9, "expected all 9 DodgeType variants, got {dodge_types:?}");
    }

    #[test]
    fn docs_parity_vectors_json_matches_controlled_math_within_1e9() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("docs")
            .join("parity-vectors.json");

        let raw_json = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
        let vectors: Vec<ParityVector> = serde_json::from_str(&raw_json)
            .unwrap_or_else(|e| panic!("invalid JSON in {}: {e}", path.display()));

        assert!(
            vectors.len() >= 100,
            "expected at least 100 vectors in docs/parity-vectors.json, got {}",
            vectors.len()
        );

        for vec in &vectors {
            let stick = process_stick(&vec.stick_config, Vec2::new(vec.raw_x, vec.raw_y));
            assert!(
                close(stick.calibrated.x, vec.expected_calibrated_x)
                    && close(stick.calibrated.y, vec.expected_calibrated_y),
                "{}: calibrated mismatch got ({}, {}) expected ({}, {})",
                vec.name,
                stick.calibrated.x,
                stick.calibrated.y,
                vec.expected_calibrated_x,
                vec.expected_calibrated_y
            );
            assert!(
                close(stick.output.x, vec.expected_out_x)
                    && close(stick.output.y, vec.expected_out_y),
                "{}: stick output mismatch got ({}, {}) expected ({}, {})",
                vec.name,
                stick.output.x,
                stick.output.y,
                vec.expected_out_x,
                vec.expected_out_y
            );
            assert_eq!(
                stick.outer_ring_active, vec.expected_outer_ring,
                "{}: outer_ring mismatch",
                vec.name
            );

            let rl = simulate_rocket_league(&vec.rl_config, stick.output);
            assert!(
                close(rl.steer, vec.expected_rl.steer)
                    && close(rl.aerial_yaw, vec.expected_rl.aerial_yaw)
                    && close(rl.aerial_pitch, vec.expected_rl.aerial_pitch)
                    && close(rl.diagonal_saturation, vec.expected_rl.diagonal_saturation),
                "{}: RL numeric mismatch got {:?} expected {:?}",
                vec.name,
                rl,
                vec.expected_rl
            );
            assert_eq!(rl.will_dodge, vec.expected_rl.will_dodge, "{}: will_dodge", vec.name);
            assert_eq!(rl.dodge_type, vec.expected_rl.dodge_type, "{}: dodge_type", vec.name);

            let trig = process_trigger(&vec.trigger_config, vec.raw_trigger);
            assert!(
                close(trig, vec.expected_trigger_out),
                "{}: trigger mismatch got {} expected {}",
                vec.name,
                trig,
                vec.expected_trigger_out
            );
        }
    }
}
