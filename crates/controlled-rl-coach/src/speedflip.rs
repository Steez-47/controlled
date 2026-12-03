use crate::{SpeedflipReport, StickSample};
use controlled_math::RocketLeagueConfig;

const MIN_DIAGONAL_AXIS: f64 = 0.10;
const JUMP_PAIR_WINDOW_MS: u64 = 1_250;
const CANCEL_WINDOW_MS: u64 = 250;
const CANCEL_Y_THRESHOLD: f64 = -0.75;
const IDEAL_CANCEL_MS: f64 = 55.0;
const IDEAL_FLIP_MIN_DEG: f64 = 25.0;
const IDEAL_FLIP_MAX_DEG: f64 = 35.0;
const TARGET_FLIP_DEG: f64 = 30.0;

struct Attempt {
    flip_ms: u64,
    first_jump_to_flip_ms: u64,
    signed_angle_deg: f64,
    dodge_magnitude: f64,
    cancel: Option<Cancel>,
}

struct Cancel {
    elapsed_ms: u64,
    verticality_deg: f64,
}

/// Analyzes the latest forward-diagonal jump pair with the default 0.65 dodge
/// deadzone. Accepts a chronological slice or borrowed ring buffer.
pub fn analyze_speedflip<'a>(
    samples: impl IntoIterator<Item = &'a StickSample>,
) -> SpeedflipReport {
    analyze_speedflip_with_dodge_deadzone(samples, RocketLeagueConfig::default().dodge_deadzone)
}

/// Analyzes processed stick output at jump edges using the configured Rocket
/// League dodge deadzone. A pair requires a release between presses and a
/// second press within 1,250 ms of the first. A pressed first sample counts as
/// an edge. Include pre-jump samples when analyzing a rolling capture.
///
/// Cancel timing uses the first observed sample at or below -0.75 Y within
/// 250 ms of the flip, ending at the next jump edge if one occurs sooner.
/// A diagonal below the dodge threshold is reported as a missed dodge.
pub fn analyze_speedflip_with_dodge_deadzone<'a>(
    samples: impl IntoIterator<Item = &'a StickSample>,
    dodge_deadzone: f64,
) -> SpeedflipReport {
    let dodge_deadzone = if dodge_deadzone.is_finite() {
        dodge_deadzone.clamp(0.0, 1.0)
    } else {
        RocketLeagueConfig::default().dodge_deadzone
    };
    let mut last_timestamp = 0;
    let mut jump_held = false;
    let mut first_jump_ms: Option<u64> = None;
    let mut latest_attempt: Option<Attempt> = None;
    let mut awaiting_cancel = false;
    let mut recent_rotation = [0.0; 3];

    for sample in samples {
        if sample.timestamp_ms < last_timestamp {
            continue;
        }
        let timestamp_ms = sample.timestamp_ms;
        last_timestamp = timestamp_ms;

        let jump_edge = sample.jump_pressed && !jump_held;
        jump_held = sample.jump_pressed;
        let valid_axes = sample.out_x.is_finite() && sample.out_y.is_finite();

        if jump_edge {
            awaiting_cancel = false;
            let Some(first_ms) = first_jump_ms
                .take()
                .filter(|&first| timestamp_ms - first <= JUMP_PAIR_WINDOW_MS)
            else {
                first_jump_ms = Some(timestamp_ms);
                continue;
            };

            if valid_axes
                && sample.out_y >= MIN_DIAGONAL_AXIS
                && sample.out_x.abs() >= MIN_DIAGONAL_AXIS
            {
                let angle_deg = sample.out_x.atan2(sample.out_y).to_degrees();
                let magnitude = sample.out_x.abs().max(sample.out_y);
                awaiting_cancel = magnitude >= dodge_deadzone;
                recent_rotation.rotate_left(1);
                recent_rotation[2] = if awaiting_cancel && angle_error(angle_deg) > 0.0 {
                    angle_deg - angle_deg.signum() * TARGET_FLIP_DEG
                } else {
                    0.0
                };
                latest_attempt = Some(Attempt {
                    flip_ms: timestamp_ms,
                    first_jump_to_flip_ms: timestamp_ms - first_ms,
                    signed_angle_deg: angle_deg,
                    dodge_magnitude: magnitude,
                    cancel: None,
                });
            }
        } else if let Some(attempt) = latest_attempt.as_mut().filter(|_| awaiting_cancel) {
            let elapsed_ms = timestamp_ms - attempt.flip_ms;
            if elapsed_ms > CANCEL_WINDOW_MS {
                awaiting_cancel = false;
            } else if valid_axes && sample.out_y <= CANCEL_Y_THRESHOLD {
                attempt.cancel = Some(Cancel {
                    elapsed_ms,
                    verticality_deg: sample.out_x.abs().atan2(-sample.out_y).to_degrees(),
                });
                awaiting_cancel = false;
            }
        }
    }

    let Some(attempt) = latest_attempt else {
        return SpeedflipReport {
            attempt_detected: false,
            flip_angle_deg: 0.0,
            cancel_time_ms: -1.0,
            cancel_verticality_deg: -1.0,
            first_jump_to_flip_ms: 0.0,
            score: 0,
            grade: "D".into(),
            recommendations: vec![
                "Press jump twice with a release between presses. On the second press, aim forward and to one side.".into(),
            ],
        };
    };

    report_attempt(attempt, dodge_deadzone, recent_rotation)
}

fn angle_error(angle_deg: f64) -> f64 {
    let angle_deg = angle_deg.abs();
    (angle_deg - angle_deg.clamp(IDEAL_FLIP_MIN_DEG, IDEAL_FLIP_MAX_DEG)).abs()
}

fn report_attempt(
    attempt: Attempt,
    dodge_deadzone: f64,
    recent_rotation: [f64; 3],
) -> SpeedflipReport {
    let flip_angle_deg = attempt.signed_angle_deg.abs();
    let attempt_detected = attempt.dodge_magnitude >= dodge_deadzone;
    let mut recommendations = Vec::new();

    if !attempt_detected {
        let suggested_deadzone = (attempt.dodge_magnitude - 0.05).max(0.05);
        recommendations.push(format!(
            "The second jump reached {:.2} on its strongest axis, below dodge_deadzone {:.2}. Push farther before pressing jump or try a dodge_deadzone of {:.2}.",
            attempt.dodge_magnitude, dodge_deadzone, suggested_deadzone
        ));
    }

    let error = angle_error(attempt.signed_angle_deg);
    if error > 0.0 {
        recommendations.push(if flip_angle_deg < IDEAL_FLIP_MIN_DEG {
            "Aim farther to the side on the second jump to reach 25°–35° off forward.".into()
        } else {
            "Aim closer to forward on the second jump to reach 25°–35° off forward.".into()
        });
    }

    if recent_rotation.iter().all(|&offset| offset > 0.0)
        || recent_rotation.iter().all(|&offset| offset < 0.0)
    {
        let adjustment = (recent_rotation.iter().sum::<f64>() / 3.0).clamp(-15.0, 15.0);
        recommendations.push(format!(
            "The last three flips skewed in the same rotation direction. Try adjusting rotation_deg by {adjustment:+.1}° and recheck your diagonal and straight-down cancel."
        ));
    }

    let mut score = 0;
    let mut cancel_time_ms = -1.0;
    let mut cancel_verticality_deg = -1.0;
    if let Some(cancel) = attempt.cancel {
        cancel_time_ms = cancel.elapsed_ms as f64;
        cancel_verticality_deg = cancel.verticality_deg;
        let late_ms = (cancel_time_ms - IDEAL_CANCEL_MS).max(0.0);
        let vertical_error = (cancel_verticality_deg - 5.0).max(0.0);
        score = (100.0 - 2.0 * error - 0.8 * late_ms - 1.5 * vertical_error)
            .clamp(0.0, 100.0)
            .round() as u8;
        if late_ms > 0.0 {
            recommendations.push(
                "Pull down immediately after the second jump. If your stick reaches full output late, lower outer_deadzone slightly or try the aggressive response curve.".into(),
            );
        }
        if vertical_error > 0.0 {
            recommendations.push(
                "Pull straight down on the cancel. If sideways output persists during straight pulls, try a small axial_deadzone with the hybrid inner shape.".into(),
            );
        }
    } else if attempt_detected {
        recommendations.push(
            "Pull straight down immediately after the second jump until the processed Y axis reaches -0.75. If full downward travel falls short, lower outer_deadzone or calibrate the stick.".into(),
        );
    }

    let grade = match score {
        95..=100 => "S",
        85..=94 => "A",
        70..=84 => "B",
        60..=69 => "C",
        _ => "D",
    };
    SpeedflipReport {
        attempt_detected,
        flip_angle_deg,
        cancel_time_ms,
        cancel_verticality_deg,
        first_jump_to_flip_ms: attempt.first_jump_to_flip_ms as f64,
        score,
        grade: grade.into(),
        recommendations,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    fn sample(timestamp_ms: u64, out_x: f64, out_y: f64, jump_pressed: bool) -> StickSample {
        StickSample {
            timestamp_ms,
            out_x,
            out_y,
            jump_pressed,
            ..StickSample::default()
        }
    }

    fn trajectory(start: u64, angle_deg: f64, cancel_ms: u64, cancel_x: f64) -> [StickSample; 7] {
        let angle = angle_deg.to_radians();
        [
            sample(start, 0.0, 0.0, false),
            sample(start + 10, 0.0, 0.0, true),
            sample(start + 30, 0.0, 0.0, true),
            sample(start + 40, 0.0, 0.0, false),
            sample(start + 100, angle.sin(), angle.cos(), true),
            sample(start + 115, 0.0, -0.4, false),
            sample(start + 100 + cancel_ms, cancel_x, -0.75, false),
        ]
    }

    #[test]
    fn detects_s_tier_speedflip_in_a_ring_buffer() {
        let ring = VecDeque::from(trajectory(0, 30.0, 45, 0.0));
        let report = analyze_speedflip(&ring);
        assert!(report.attempt_detected);
        assert_eq!(report.first_jump_to_flip_ms, 90.0);
        assert!((report.flip_angle_deg - 30.0).abs() < 1e-12);
        assert_eq!(report.cancel_time_ms, 45.0);
        assert_eq!(report.cancel_verticality_deg, 0.0);
        assert_eq!(report.score, 100);
        assert_eq!(report.grade, "S");
        assert!(report.recommendations.is_empty());
    }

    #[test]
    fn penalizes_late_and_off_vertical_cancels() {
        let late = analyze_speedflip(&trajectory(0, -30.0, 85, 0.0));
        assert_eq!(late.cancel_time_ms, 85.0);
        assert_eq!(late.grade, "B");
        assert!(late
            .recommendations
            .iter()
            .any(|tip| tip.contains("outer_deadzone")));

        let off_vertical = analyze_speedflip(&trajectory(0, -30.0, 55, -0.2));
        assert!(
            (off_vertical.cancel_verticality_deg - (0.2_f64 / 0.75).atan().to_degrees()).abs()
                < 1e-12
        );
        assert!(off_vertical.score < 100);
        assert!(off_vertical
            .recommendations
            .iter()
            .any(|tip| tip.contains("axial_deadzone")));
    }

    #[test]
    fn penalizes_off_angle_and_recommends_signed_rotation_for_repeated_skew() {
        for (angle, correction) in [(48.0, "+15.0°"), (-48.0, "-15.0°")] {
            let one = analyze_speedflip(&trajectory(0, angle, 45, 0.0));
            assert!(one.attempt_detected);
            assert_eq!(one.score, 74);
            assert!(one
                .recommendations
                .iter()
                .all(|tip| !tip.contains("rotation_deg")));

            let samples: Vec<_> = (0..3)
                .flat_map(|i| trajectory(i * 1_000, angle, 45, 0.0))
                .collect();
            let repeated = analyze_speedflip(&samples);
            assert!(repeated
                .recommendations
                .iter()
                .any(|tip| { tip.contains("rotation_deg") && tip.contains(correction) }));
        }
    }

    #[test]
    fn a_held_button_is_one_jump_and_late_pulls_do_not_cancel() {
        let held = [sample(0, 0.5, 0.8, true), sample(50, 0.5, 0.8, true)];
        assert!(!analyze_speedflip(&held).attempt_detected);

        let missing_cancel = analyze_speedflip(&trajectory(0, 30.0, 251, 0.0));
        assert!(missing_cancel.attempt_detected);
        assert_eq!(missing_cancel.cancel_time_ms, -1.0);
        assert_eq!(missing_cancel.cancel_verticality_deg, -1.0);
        assert_eq!(missing_cancel.grade, "D");
    }

    #[test]
    fn reports_an_under_threshold_second_press() {
        let report = analyze_speedflip_with_dodge_deadzone(&trajectory(0, 30.0, 40, 0.0), 0.90);
        assert!(!report.attempt_detected);
        assert_eq!(report.score, 0);
        assert!(report
            .recommendations
            .iter()
            .any(|tip| tip.contains("dodge_deadzone")));
    }
}
