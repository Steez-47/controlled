//! Rocket League stick mechanics analysis and controller diagnostics.
//!
//! The stick axes follow Controlled's convention: positive X is right and
//! positive Y is forward.

pub mod circularity;
pub mod mechanics;
pub mod polling;
pub mod speedflip;
pub mod types;

pub use circularity::analyze_circularity;
pub use mechanics::{analyze_half_flip, analyze_stall};
pub use polling::analyze_polling;
pub use speedflip::{analyze_speedflip, analyze_speedflip_with_dodge_deadzone};
pub use types::{
    CalibrationRecommendation, CircularityReport, HalfFlipStallReport, PollingStatsReport,
    SpeedflipReport, StickSample,
};

/// Zero-based nearest rank for a nonempty sample of at most 100th percentile.
fn percentile_index(len: usize, percentile: usize) -> usize {
    // Split before multiplying to avoid overflowing even for large captures.
    (len / 100) * percentile + ((len % 100) * percentile).div_ceil(100) - 1
}
