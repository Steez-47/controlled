//! # controlled-layers
//!
//! Steam Input-style Action Layers, Mode Shifts, Dual-Stage Triggers with
//! hip-fire timing, button remapping with turbo, smooth temporal stick
//! blending, and deterministic cross-language parity vector generation for
//! **Controlled**.

pub mod engine;
pub mod parity;
pub mod presets;
pub mod types;

pub use engine::{LayerEngine, LayerStateMachine};
pub use parity::{build_parity_vectors, ParityVector};
pub use presets::{
    builtin_layer_preset, builtin_layer_presets, rl_dual_stage_throttle_boost_layer_set,
    rl_ground_to_aerial_layer_set, rl_speedflip_outer_ring_boost_layer_set,
};
pub use types::{
    ActionLayer, ActionLayerSet, ButtonRemap, DualStageStatus, DualStageTriggerConfig,
    LayerTrigger, LayeredOutput, RawControllerInput, VirtualButton,
};
