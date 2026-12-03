//! Ready-to-use Rocket League Action Layer & Dual-Stage Trigger templates.

use controlled_math::{
    presets::{rl_smooth_squircle, rl_speedflip},
    AntiDeadzoneShape, InnerShape, OuterRingBinding, OuterRingConfig, OuterShape, Profile,
    ResponseCurve, RocketLeagueConfig, SquareAlgorithm, StickConfig, TriggerConfig,
};

use crate::types::{
    ActionLayer, ActionLayerSet, ButtonRemap, DualStageTriggerConfig, LayerTrigger, VirtualButton,
};

/// Template 1: "Ground Dribble Cross -> Hold Air Roll -> Full Aerial FG-Squircle".
///
/// - **Base (Ground)**: Cross inner deadzone + circle outer + relaxed curve for crisp
///   micro-steering and dribble ball carries.
/// - **Hold LB (Air Roll)**: Smoothly blends over 90ms into a full `FernandezGuasti`
///   squircle with cross anti-deadzone for maximum-speed diagonal aerial spins and flips.
/// - **Hold West (Powerslide)**: Blends over 50ms into an aggressive turn curve for tight drifts.
pub fn rl_ground_to_aerial_layer_set() -> ActionLayerSet {
    let base_profile = Profile {
        id: "rl-ground-dribble-to-aerial".into(),
        name: "Ground Dribble Cross -> Hold Air Roll -> Full Aerial FG-Squircle".into(),
        description: "Cross ground precision that smoothly transitions into full Fernandez-Guasti aerial squircle while holding Air Roll (LB).".into(),
        left_stick: StickConfig {
            inner_shape: InnerShape::Cross,
            inner_deadzone: 0.06,
            inner_deadzone_y: Some(0.08),
            outer_deadzone: 0.96,
            outer_shape: OuterShape::Circle,
            squareness: 0.0,
            response_curve: ResponseCurve::Relaxed,
            ..StickConfig::default()
        },
        right_stick: StickConfig {
            inner_shape: InnerShape::Circle,
            inner_deadzone: 0.08,
            outer_deadzone: 0.95,
            outer_shape: OuterShape::Circle,
            ..StickConfig::default()
        },
        left_trigger: TriggerConfig::default(),
        right_trigger: TriggerConfig::default(),
        rocket_league: RocketLeagueConfig {
            controller_deadzone: 0.05,
            dodge_deadzone: 0.65,
            steering_sensitivity: 1.25,
            aerial_sensitivity: 1.35,
        },
    };

    let aerial_layer = ActionLayer {
        id: "rl-aerial-fg-squircle".into(),
        name: "Full Aerial FG-Squircle (Hold Air Roll)".into(),
        trigger: LayerTrigger::HoldButton(VirtualButton::Lb),
        priority: 10,
        blend_ms: 90,
        left_stick_override: Some(StickConfig {
            inner_shape: InnerShape::Circle,
            inner_deadzone: 0.05,
            outer_deadzone: 0.95,
            outer_shape: OuterShape::Square,
            squareness: 1.0,
            square_algorithm: SquareAlgorithm::FernandezGuasti,
            anti_deadzone: 0.05,
            anti_deadzone_shape: AntiDeadzoneShape::Cross,
            response_curve: ResponseCurve::Linear,
            ..StickConfig::default()
        }),
        right_stick_override: None,
        button_remaps: vec![],
        dual_stage_left: None,
        dual_stage_right: None,
    };

    let powerslide_layer = ActionLayer {
        id: "rl-powerslide-aggressive".into(),
        name: "Powerslide Flick Turn (Hold West)".into(),
        trigger: LayerTrigger::HoldButton(VirtualButton::West),
        priority: 5,
        blend_ms: 50,
        left_stick_override: Some(StickConfig {
            inner_shape: InnerShape::Circle,
            inner_deadzone: 0.05,
            outer_deadzone: 0.94,
            outer_shape: OuterShape::Square,
            squareness: 0.85,
            square_algorithm: SquareAlgorithm::FernandezGuasti,
            response_curve: ResponseCurve::Aggressive,
            ..StickConfig::default()
        }),
        right_stick_override: None,
        button_remaps: vec![],
        dual_stage_left: None,
        dual_stage_right: None,
    };

    ActionLayerSet { base_profile, layers: vec![aerial_layer, powerslide_layer] }
}

/// Template 2: "Dual-Stage R2 Throttle + Full-Pull Boost".
///
/// Classic Steam Controller dual-stage setup for Rocket League:
/// - **Soft R2 pull** (`0.18..0.88`): analog throttle drives smoothly without wasting boost.
/// - **Full R2 pull** (`>= 0.88`): engages Boost (`VirtualButton::East`) alongside full throttle,
///   with a 45ms hip-fire window so slamming R2 triggers boost cleanly.
/// - **Dual-Stage L2**: soft pull = brake/reverse, full pull (`>= 0.90`) engages Powerslide (`West`).
pub fn rl_dual_stage_throttle_boost_layer_set() -> ActionLayerSet {
    let mut base_profile = rl_smooth_squircle();
    base_profile.id = "rl-dual-stage-r2-boost".into();
    base_profile.name = "Dual-Stage R2 Throttle + Full-Pull Boost".into();
    base_profile.description =
        "Soft R2 pull controls analog drive; full R2 pull past 88% engages Boost automatically."
            .into();

    let dual_stage_r2 = ActionLayer {
        id: "dual-stage-r2-boost".into(),
        name: "Dual-Stage R2 Throttle + Full-Pull Boost".into(),
        trigger: LayerTrigger::TriggerThreshold { is_right: true, threshold: 0.05 },
        priority: 10,
        blend_ms: 0,
        left_stick_override: None,
        right_stick_override: None,
        button_remaps: vec![],
        dual_stage_left: None,
        dual_stage_right: Some(DualStageTriggerConfig {
            soft_pull_threshold: 0.18,
            full_pull_threshold: 0.88,
            soft_pull_binding: None,
            full_pull_binding: Some(VirtualButton::East),
            hip_fire_window_ms: 45,
        }),
    };

    let dual_stage_l2 = ActionLayer {
        id: "dual-stage-l2-powerslide".into(),
        name: "Dual-Stage L2 Brake + Full-Pull Powerslide".into(),
        trigger: LayerTrigger::TriggerThreshold { is_right: false, threshold: 0.05 },
        priority: 8,
        blend_ms: 0,
        left_stick_override: None,
        right_stick_override: None,
        button_remaps: vec![],
        dual_stage_left: Some(DualStageTriggerConfig {
            soft_pull_threshold: 0.20,
            full_pull_threshold: 0.90,
            soft_pull_binding: None,
            full_pull_binding: Some(VirtualButton::West),
            hip_fire_window_ms: 50,
        }),
        dual_stage_right: None,
    };

    ActionLayerSet { base_profile, layers: vec![dual_stage_r2, dual_stage_l2] }
}

/// Template 3: "Outer Ring Full-Stick Boost + Toggle Precision Camera".
///
/// - **Left Stick Outer Ring (`>= 0.92`)**: switches left stick to full RadialStretch square
///   for guaranteed corner saturation and emits `East` (boost).
/// - **Toggle R3**: toggles a dampened, wide-curve right stick for smooth field awareness checks.
/// - **Chord (LB + RB)**: remaps `South` to rapid 15Hz turbo jump/stall test binding.
pub fn rl_speedflip_outer_ring_boost_layer_set() -> ActionLayerSet {
    let mut base_profile = rl_speedflip();
    base_profile.id = "rl-outer-ring-and-camera".into();
    base_profile.name = "Outer Ring Full-Stick Boost + Toggle Precision Camera".into();
    base_profile.description =
        "Outer ring edge boost + full radial square saturation, plus R3 toggled precision camera."
            .into();
    base_profile.left_stick.outer_ring = OuterRingConfig {
        enabled: true,
        radius: 0.92,
        invert: false,
        binding: OuterRingBinding::BtnEast,
    };

    let outer_ring_layer = ActionLayer {
        id: "outer-ring-max-corner".into(),
        name: "Outer Ring Corner Saturation".into(),
        trigger: LayerTrigger::OuterRing { is_right_stick: false },
        priority: 10,
        blend_ms: 40,
        left_stick_override: Some(StickConfig {
            inner_shape: InnerShape::Circle,
            inner_deadzone: 0.05,
            outer_deadzone: 0.95,
            outer_shape: OuterShape::Square,
            squareness: 1.0,
            square_algorithm: SquareAlgorithm::RadialStretch,
            outer_ring: OuterRingConfig {
                enabled: true,
                radius: 0.92,
                invert: false,
                binding: OuterRingBinding::BtnEast,
            },
            ..StickConfig::default()
        }),
        right_stick_override: None,
        button_remaps: vec![],
        dual_stage_left: None,
        dual_stage_right: None,
    };

    let precision_camera = ActionLayer {
        id: "toggle-precision-camera".into(),
        name: "Toggle Precision Camera (R3)".into(),
        trigger: LayerTrigger::ToggleButton(VirtualButton::R3),
        priority: 6,
        blend_ms: 100,
        left_stick_override: None,
        right_stick_override: Some(StickConfig {
            inner_shape: InnerShape::Circle,
            inner_deadzone: 0.08,
            outer_deadzone: 0.95,
            outer_shape: OuterShape::Circle,
            response_curve: ResponseCurve::Wide,
            horizontal_scale: 0.65,
            vertical_scale: 0.65,
            ..StickConfig::default()
        }),
        button_remaps: vec![],
        dual_stage_left: None,
        dual_stage_right: None,
    };

    let chord_utility = ActionLayer {
        id: "chord-quick-reset".into(),
        name: "LB+RB Freeplay Quick-Tap".into(),
        trigger: LayerTrigger::Chord(vec![VirtualButton::Lb, VirtualButton::Rb]),
        priority: 12,
        blend_ms: 0,
        left_stick_override: None,
        right_stick_override: None,
        button_remaps: vec![ButtonRemap::with_turbo(
            VirtualButton::North,
            VirtualButton::Select,
            12.0,
        )],
        dual_stage_left: None,
        dual_stage_right: None,
    };

    ActionLayerSet {
        base_profile,
        layers: vec![outer_ring_layer, precision_camera, chord_utility],
    }
}

/// All built-in Rocket League action layer templates.
pub fn builtin_layer_presets() -> Vec<ActionLayerSet> {
    vec![
        rl_ground_to_aerial_layer_set(),
        rl_dual_stage_throttle_boost_layer_set(),
        rl_speedflip_outer_ring_boost_layer_set(),
    ]
}

/// Look up a built-in action layer template by its base profile ID.
pub fn builtin_layer_preset(id: &str) -> Option<ActionLayerSet> {
    builtin_layer_presets().into_iter().find(|s| s.base_profile.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DualStageStatus, LayerEngine, RawControllerInput};

    #[test]
    fn ground_to_aerial_preset_blends_to_full_diagonal_on_air_roll() {
        let set = rl_ground_to_aerial_layer_set();
        let mut engine = LayerEngine::new(set);
        let d = std::f64::consts::FRAC_1_SQRT_2;

        // Ground dribble mode: diagonal is circular/relaxed (< 0.75)
        let ground = engine.evaluate(&RawControllerInput::new().with_left_stick(d, d), 16.0);
        assert!(ground.left_stick.output.x < 0.75);

        // Hold Air Roll (LB) past 90ms blend -> full FG-Squircle corner (1.0, 1.0)
        let aerial = engine.evaluate(
            &RawControllerInput::new().with_left_stick(d, d).with_button(VirtualButton::Lb),
            120.0,
        );
        assert!(aerial.left_stick.output.x > 0.99 && aerial.left_stick.output.y > 0.99);
        assert!(aerial.rl.diagonal_saturation > 0.99);
    }

    #[test]
    fn dual_stage_r2_preset_soft_drives_and_full_boosts() {
        let set = rl_dual_stage_throttle_boost_layer_set();
        let mut engine = LayerEngine::new(set);

        // Soft pull at 0.55: tick 1 crosses threshold, then 50ms held (> 45ms hip-fire window)
        // -> throttle active, SoftPull reached, no boost yet.
        let _ = engine.evaluate(&RawControllerInput::new().with_triggers(0.0, 0.55), 10.0);
        let _ = engine.evaluate(&RawControllerInput::new().with_triggers(0.0, 0.55), 25.0);
        let soft = engine.evaluate(&RawControllerInput::new().with_triggers(0.0, 0.55), 25.0);
        assert!(soft.right_trigger > 0.5);
        assert_eq!(soft.right_trigger_stage, DualStageStatus::SoftPull);
        assert!(!soft.buttons.contains(&VirtualButton::East));

        // Full pull at 0.95 -> throttle maxed AND boost (East) engaged!
        let full = engine.evaluate(&RawControllerInput::new().with_triggers(0.0, 0.95), 10.0);
        assert!(full.right_trigger >= 0.99);
        assert_eq!(full.right_trigger_stage, DualStageStatus::SoftAndFull);
        assert!(full.buttons.contains(&VirtualButton::East));
    }

    #[test]
    fn presets_round_trip_json() {
        let all = builtin_layer_presets();
        assert_eq!(all.len(), 3);
        for preset in all {
            let json = serde_json::to_string(&preset).unwrap();
            let decoded: ActionLayerSet = serde_json::from_str(&json).unwrap();
            assert_eq!(decoded, preset);
            assert!(builtin_layer_preset(&preset.base_profile.id).is_some());
        }
    }
}
