//! # controlled-math
//!
//! Pure, I/O-free math engine for **Controlled**: the 7-stage stick pipeline
//! (calibration → deadzone → response curve → outer shape → anti-deadzone →
//! scaling → outer ring), trigger processing, the Rocket League simulator,
//! Steam Input `.vdf` import/export and the built-in presets.
//!
//! All formulas follow `docs/CONTRACT.md` §2 exactly.

pub mod curve;
pub mod presets;
pub mod rocket_league;
pub mod stick;
pub mod trigger;
pub mod types;
pub mod vdf;

pub use curve::{apply_curve, CurveFn, MonotoneSpline};
pub use presets::{builtin_preset, builtin_presets};
pub use rocket_league::{classify_dodge, simulate_rocket_league, DodgeType, RocketLeagueOutput};
pub use stick::{process_stick, StickOutput, StickProcessor};
pub use trigger::{process_trigger, TriggerProcessor};
pub use types::*;
pub use vdf::{export_vdf, import_vdf, VdfError};

/// Pre-built processors for an entire profile (curves/splines built once).
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileProcessor {
    pub profile: Profile,
    pub left_stick: StickProcessor,
    pub right_stick: StickProcessor,
    pub left_trigger: TriggerProcessor,
    pub right_trigger: TriggerProcessor,
}

impl ProfileProcessor {
    pub fn new(profile: Profile) -> Self {
        Self {
            left_stick: StickProcessor::new(profile.left_stick.clone()),
            right_stick: StickProcessor::new(profile.right_stick.clone()),
            left_trigger: TriggerProcessor::new(profile.left_trigger),
            right_trigger: TriggerProcessor::new(profile.right_trigger),
            profile,
        }
    }
}
