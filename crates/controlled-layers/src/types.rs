//! Data types for Action Layers, Mode Shifts, Button Remapping, and Dual-Stage Triggers.

use std::collections::BTreeSet;

use controlled_math::{
    OuterRingBinding, Profile, RocketLeagueOutput, StickConfig, StickOutput, Vec2,
};
use serde::{Deserialize, Serialize};

/// Canonical virtual gamepad buttons (Xbox / PlayStation layout-neutral naming).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VirtualButton {
    South,
    East,
    West,
    North,
    Lb,
    Rb,
    Select,
    Start,
    Mode,
    L3,
    R3,
    DpadUp,
    DpadDown,
    DpadLeft,
    DpadRight,
}

impl VirtualButton {
    /// All virtual buttons in canonical order.
    pub const ALL: [VirtualButton; 15] = [
        VirtualButton::South,
        VirtualButton::East,
        VirtualButton::West,
        VirtualButton::North,
        VirtualButton::Lb,
        VirtualButton::Rb,
        VirtualButton::Select,
        VirtualButton::Start,
        VirtualButton::Mode,
        VirtualButton::L3,
        VirtualButton::R3,
        VirtualButton::DpadUp,
        VirtualButton::DpadDown,
        VirtualButton::DpadLeft,
        VirtualButton::DpadRight,
    ];

    /// Convert a `controlled_math::OuterRingBinding` to the corresponding virtual button.
    pub const fn from_outer_ring_binding(binding: OuterRingBinding) -> Option<Self> {
        match binding {
            OuterRingBinding::None => None,
            OuterRingBinding::BtnL3 => Some(Self::L3),
            OuterRingBinding::BtnR3 => Some(Self::R3),
            OuterRingBinding::BtnSouth => Some(Self::South),
            OuterRingBinding::BtnEast => Some(Self::East),
            OuterRingBinding::BtnWest => Some(Self::West),
            OuterRingBinding::BtnNorth => Some(Self::North),
            OuterRingBinding::BtnLb => Some(Self::Lb),
            OuterRingBinding::BtnRb => Some(Self::Rb),
        }
    }
}

/// Condition that activates an [`ActionLayer`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerTrigger {
    /// Active while the specified button is held down.
    HoldButton(VirtualButton),
    /// Toggles active/inactive on each rising press edge of the button.
    ToggleButton(VirtualButton),
    /// Active while every button in the chord is simultaneously held down.
    Chord(Vec<VirtualButton>),
    /// Active while the raw trigger meets or exceeds `threshold` (`[0.0, 1.0]`).
    TriggerThreshold { is_right: bool, threshold: f64 },
    /// Active while the chosen stick's outer ring condition is triggered.
    OuterRing { is_right_stick: bool },
}

/// Remaps a source virtual button to a target virtual button with optional turbo repeat.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ButtonRemap {
    pub from: VirtualButton,
    pub to: VirtualButton,
    /// Optional turbo repeat frequency in Hz (50% duty cycle). `None` = solid hold.
    #[serde(default)]
    pub turbo_hz: Option<f32>,
}

impl ButtonRemap {
    pub const fn new(from: VirtualButton, to: VirtualButton) -> Self {
        Self { from, to, turbo_hz: None }
    }

    pub const fn with_turbo(from: VirtualButton, to: VirtualButton, turbo_hz: f32) -> Self {
        Self { from, to, turbo_hz: Some(turbo_hz) }
    }
}

/// Steam Controller-style Dual-Stage Trigger configuration with Hip-Fire window.
///
/// Distinguishes an intentional soft pull (holding between `soft_pull_threshold`
/// and `full_pull_threshold` for at least `hip_fire_window_ms`) from a rapid full
/// pull (slamming past `full_pull_threshold` within `hip_fire_window_ms`).
///
/// - When `hip_fire_window_ms == 0`, soft pull fires immediately at `soft_pull_threshold`
///   and full pull adds `full_pull_binding` at `full_pull_threshold`.
/// - When `hip_fire_window_ms > 0`:
///   - Slow pull past soft threshold for `>= hip_fire_window_ms`: fires `soft_pull_binding`,
///     and continuing to `full_pull_threshold` fires BOTH `soft_pull_binding` and `full_pull_binding`
///     (e.g., soft R2 = drive, full R2 = drive + boost!).
///   - Rapid full pull reaching `full_pull_threshold` before `hip_fire_window_ms` elapses:
///     fires ONLY `full_pull_binding` (hip-fire exclusive) and suppresses `soft_pull_binding`
///     until the trigger is released below `soft_pull_threshold`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DualStageTriggerConfig {
    pub soft_pull_threshold: f64,
    pub full_pull_threshold: f64,
    pub soft_pull_binding: Option<VirtualButton>,
    pub full_pull_binding: Option<VirtualButton>,
    pub hip_fire_window_ms: u32,
}

impl Default for DualStageTriggerConfig {
    fn default() -> Self {
        Self {
            soft_pull_threshold: 0.25,
            full_pull_threshold: 0.90,
            soft_pull_binding: None,
            full_pull_binding: None,
            hip_fire_window_ms: 50,
        }
    }
}

/// A single Steam Input Action Layer / Mode Shift definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionLayer {
    pub id: String,
    pub name: String,
    pub trigger: LayerTrigger,
    /// Higher priority wins when multiple layers override the same resource.
    #[serde(default)]
    pub priority: u8,
    /// Smooth temporal transition duration in milliseconds (`0` = instant).
    #[serde(default)]
    pub blend_ms: u32,
    #[serde(default)]
    pub left_stick_override: Option<StickConfig>,
    #[serde(default)]
    pub right_stick_override: Option<StickConfig>,
    #[serde(default)]
    pub button_remaps: Vec<ButtonRemap>,
    #[serde(default)]
    pub dual_stage_left: Option<DualStageTriggerConfig>,
    #[serde(default)]
    pub dual_stage_right: Option<DualStageTriggerConfig>,
}

/// A base controller [`Profile`] paired with a stack of [`ActionLayer`]s.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ActionLayerSet {
    pub base_profile: Profile,
    pub layers: Vec<ActionLayer>,
}

/// Raw controller snapshot fed into [`crate::LayerEngine::evaluate`] every poll tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RawControllerInput {
    pub left_stick: Vec2,
    pub right_stick: Vec2,
    pub left_trigger: f64,
    pub right_trigger: f64,
    pub buttons: BTreeSet<VirtualButton>,
}

impl RawControllerInput {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_left_stick(mut self, x: f64, y: f64) -> Self {
        self.left_stick = Vec2::new(x, y);
        self
    }

    pub fn with_right_stick(mut self, x: f64, y: f64) -> Self {
        self.right_stick = Vec2::new(x, y);
        self
    }

    pub fn with_triggers(mut self, left: f64, right: f64) -> Self {
        self.left_trigger = left;
        self.right_trigger = right;
        self
    }

    pub fn with_button(mut self, button: VirtualButton) -> Self {
        self.buttons.insert(button);
        self
    }

    pub fn with_buttons<I: IntoIterator<Item = VirtualButton>>(mut self, buttons: I) -> Self {
        self.buttons.extend(buttons);
        self
    }
}

/// Observable state of a dual-stage trigger state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DualStageStatus {
    #[default]
    Idle,
    PendingHipFire,
    SoftPull,
    FullPull,
    SoftAndFull,
    Releasing,
}

/// Complete real-time output produced by [`crate::LayerEngine::evaluate`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct LayeredOutput {
    pub left_stick: StickOutput,
    pub right_stick: StickOutput,
    pub left_trigger: f64,
    pub right_trigger: f64,
    pub buttons: BTreeSet<VirtualButton>,
    /// IDs of all currently active layers, sorted by descending priority.
    pub active_layer_ids: Vec<String>,
    /// ID of the highest-priority active layer overriding the left stick, if any.
    pub dominant_left_layer_id: Option<String>,
    /// ID of the highest-priority active layer overriding the right stick, if any.
    pub dominant_right_layer_id: Option<String>,
    /// Total non-base blend weight currently applied to the left stick (`0.0` = 100% base, `1.0` = 100% layer).
    pub left_blend_weight: f64,
    /// Total non-base blend weight currently applied to the right stick (`0.0` = 100% base, `1.0` = 100% layer).
    pub right_blend_weight: f64,
    /// Current dual-stage state for the left trigger.
    pub left_trigger_stage: DualStageStatus,
    /// Current dual-stage state for the right trigger.
    pub right_trigger_stage: DualStageStatus,
    /// Rocket League in-game simulation evaluated on the final blended left stick output.
    pub rl: RocketLeagueOutput,
}
