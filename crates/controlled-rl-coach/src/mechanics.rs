use crate::{percentile_index, HalfFlipStallReport, StickSample};

const MIN_DRILL_RADIUS: f64 = 0.50;

/// Measures the backward inputs in a half-flip drill using processed output.
/// Forward inputs, including the cancel, are excluded.
pub fn analyze_half_flip(samples: &[StickSample]) -> HalfFlipStallReport {
    analyze_cardinal(samples, |sample| (-sample.out_y, sample.out_x.abs()))
}

/// Measures cardinal accuracy in the lateral input window of a stall drill.
/// Pass the stick samples for the stall input itself. Both left and right are
/// valid, and vertical output is counted as off-axis bleed.
pub fn analyze_stall(samples: &[StickSample]) -> HalfFlipStallReport {
    analyze_cardinal(samples, |sample| (sample.out_x.abs(), sample.out_y.abs()))
}

fn analyze_cardinal(
    samples: &[StickSample],
    axes: impl Fn(&StickSample) -> (f64, f64),
) -> HalfFlipStallReport {
    let mut total_deviation = 0.0;
    let mut total_bleed = 0.0;
    let mut off_axis_values = Vec::new();

    for sample in samples {
        let (intended_axis, off_axis) = axes(sample);
        if !intended_axis.is_finite() || !off_axis.is_finite() || intended_axis < 0.0 {
            continue;
        }
        let radius = intended_axis.hypot(off_axis);
        if radius < MIN_DRILL_RADIUS {
            continue;
        }

        total_deviation += off_axis.atan2(intended_axis).to_degrees();
        total_bleed += off_axis / radius;
        off_axis_values.push(off_axis);
    }

    let count = off_axis_values.len();
    if count == 0 {
        return HalfFlipStallReport::default();
    }
    let cardinal_deviation_deg = total_deviation / count as f64;
    let accidental_bleed_ratio = total_bleed / count as f64;
    off_axis_values.sort_unstable_by(f64::total_cmp);
    HalfFlipStallReport {
        cardinal_deviation_deg,
        accidental_bleed_ratio,
        suggested_axial_deadzone: off_axis_values[percentile_index(count, 95)].min(0.5),
        score: (100.0 - 2.5 * (cardinal_deviation_deg - 3.0).max(0.0))
            .clamp(0.0, 100.0)
            .round() as u8,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(out_x: f64, out_y: f64) -> StickSample {
        StickSample {
            out_x,
            out_y,
            ..StickSample::default()
        }
    }

    #[test]
    fn compares_clean_and_bleeding_half_flips() {
        let clean = analyze_half_flip(&[output(0.0, -1.0), output(0.01, 0.9), output(0.0, 0.0)]);
        assert_eq!(clean.score, 100);
        assert_eq!(clean.cardinal_deviation_deg, 0.0);
        assert_eq!(clean.accidental_bleed_ratio, 0.0);
        assert_eq!(clean.suggested_axial_deadzone, 0.0);

        let bleed = analyze_half_flip(&[output(0.22, -0.95), output(-0.25, -0.95)]);
        assert!(bleed.cardinal_deviation_deg > 13.0);
        assert!(bleed.accidental_bleed_ratio > 0.22);
        assert_eq!(bleed.suggested_axial_deadzone, 0.25);
        assert!(bleed.score < clean.score);
    }

    #[test]
    fn checks_stall_accuracy_in_both_directions() {
        let clean = analyze_stall(&[output(1.0, 0.0), output(-1.0, 0.0)]);
        let bleed = analyze_stall(&[output(0.8, 0.2), output(-0.8, -0.2)]);
        assert_eq!(clean.score, 100);
        assert!((bleed.cardinal_deviation_deg - 0.25_f64.atan().to_degrees()).abs() < 1e-9);
        assert_eq!(bleed.suggested_axial_deadzone, 0.2);
        assert!(bleed.score < clean.score);
        assert_eq!(analyze_stall(&[output(0.0, -1.0)]).score, 0);
    }
}
