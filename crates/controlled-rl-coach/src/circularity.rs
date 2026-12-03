use crate::{percentile_index, CalibrationRecommendation, CircularityReport, StickSample};

const SECTOR_COUNT: usize = 72;
const SECTOR_WIDTH_DEG: f64 = 5.0;
const REST_RADIUS: f64 = 0.20;
const MIN_CALIBRATION_RIM_RADIUS: f64 = 0.50;
const INNER_DEADZONE_MARGIN: f64 = 0.005;

/// Benchmarks raw stick axes using a stationary capture and a full rim sweep.
///
/// Samples within 0.20 of the origin are treated as resting samples. Each
/// remaining sample contributes to the maximum radius in its 5° sector. Error
/// is the absolute deviation from unit radius, averaged over observed sectors.
/// Unobserved sectors are zero in the output so coverage can be inspected.
pub fn analyze_circularity(samples: &[StickSample]) -> CircularityReport {
    let mut rest = Vec::new();
    let mut sweep = Vec::new();
    let mut sector_max_radii = [0.0; SECTOR_COUNT];
    let mut sum_x = 0.0;
    let mut sum_y = 0.0;
    for sample in samples {
        let (x, y) = (sample.raw_x, sample.raw_y);
        if !x.is_finite() || !y.is_finite() {
            continue;
        }
        let radius = x.hypot(y);
        if radius <= REST_RADIUS {
            sum_x += x;
            sum_y += y;
            rest.push((x, y));
        } else {
            sweep.push((x, y));
            record_sector(&mut sector_max_radii, x, y, radius);
        }
    }
    let rest_count = rest.len().max(1) as f64;
    let (center_x, center_y) = (sum_x / rest_count, sum_y / rest_count);

    let mut total_error = 0.0;
    let mut max_error: f64 = 0.0;
    let mut observed_sectors = 0;
    for radius in sector_max_radii.into_iter().filter(|radius| *radius > 0.0) {
        let error = (radius - 1.0).abs();
        total_error += error;
        max_error = max_error.max(error);
        observed_sectors += 1;
    }

    let [scale_pos_x, scale_neg_x, scale_pos_y, scale_neg_y] =
        side_scales(&sweep, center_x, center_y);
    let calibrate = |x: f64, y: f64| {
        let x = x - center_x;
        let y = y - center_y;
        (
            x / if x >= 0.0 { scale_pos_x } else { scale_neg_x },
            y / if y >= 0.0 { scale_pos_y } else { scale_neg_y },
        )
    };

    let (rest_jitter_radius, recommended_inner_deadzone) = if rest.is_empty() {
        (0.0, 0.05)
    } else {
        let mut raw_jitter = Vec::with_capacity(rest.len());
        let mut calibrated_jitter = Vec::with_capacity(rest.len());
        for (x, y) in rest {
            raw_jitter.push((x - center_x).hypot(y - center_y));
            let (x, y) = calibrate(x, y);
            calibrated_jitter.push(x.hypot(y));
        }
        (
            percentile(&mut raw_jitter, 99),
            (percentile(&mut calibrated_jitter, 99) + INNER_DEADZONE_MARGIN).min(0.95),
        )
    };

    let mut calibrated_sectors = [0.0; SECTOR_COUNT];
    for (x, y) in sweep {
        if (x - center_x).hypot(y - center_y) >= MIN_CALIBRATION_RIM_RADIUS {
            let (x, y) = calibrate(x, y);
            record_sector(&mut calibrated_sectors, x, y, x.hypot(y));
        }
    }
    let mut calibrated_radii: Vec<_> = calibrated_sectors
        .into_iter()
        .filter(|radius| *radius > 0.0)
        .collect();
    let recommended_outer_deadzone = if calibrated_radii.is_empty() {
        1.0
    } else {
        // Use the lower sweep percentiles to reach full output in weak sectors
        // without letting a single missed sector dictate the outer deadzone.
        percentile(&mut calibrated_radii, 10).clamp(recommended_inner_deadzone + 0.01, 1.0)
    };

    CircularityReport {
        avg_error_pct: 100.0 * total_error / f64::from(observed_sectors.max(1)),
        max_error_pct: 100.0 * max_error,
        sector_max_radii: sector_max_radii.to_vec(),
        rest_center_x: center_x,
        rest_center_y: center_y,
        rest_jitter_radius,
        recommended_calibration: CalibrationRecommendation {
            center_x,
            center_y,
            scale_pos_x,
            scale_neg_x,
            scale_pos_y,
            scale_neg_y,
            recommended_inner_deadzone,
            recommended_outer_deadzone,
        },
    }
}

fn record_sector(sectors: &mut [f64; SECTOR_COUNT], x: f64, y: f64, radius: f64) {
    let angle = y.atan2(x).to_degrees().rem_euclid(360.0);
    // rem_euclid can round to 360° just below the +X axis.
    let sector = ((angle / SECTOR_WIDTH_DEG) as usize).min(SECTOR_COUNT - 1);
    sectors[sector] = sectors[sector].max(radius);
}

fn side_scales(sweep: &[(f64, f64)], center_x: f64, center_y: f64) -> [f64; 4] {
    let mut scales = [0.0_f64; 4];
    let cardinal_slope = 15.0_f64.to_radians().tan();
    for &(x, y) in sweep {
        let (x, y) = (x - center_x, y - center_y);
        if x.hypot(y) < MIN_CALIBRATION_RIM_RADIUS {
            continue;
        }
        if y.abs() <= x.abs() * cardinal_slope {
            let index = usize::from(x < 0.0);
            scales[index] = scales[index].max(x.abs());
        }
        if x.abs() <= y.abs() * cardinal_slope {
            let index = 2 + usize::from(y < 0.0);
            scales[index] = scales[index].max(y.abs());
        }
    }
    // Keep neutral scaling for sides with no measurement near the cardinal.
    scales.map(|scale| if scale > 0.0 { scale } else { 1.0 })
}

fn percentile(values: &mut [f64], rank: usize) -> f64 {
    values.sort_unstable_by(f64::total_cmp);
    values[percentile_index(values.len(), rank)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use controlled_math::{process_stick, CalibrationConfig, StickConfig, Vec2};

    fn raw(raw_x: f64, raw_y: f64) -> StickSample {
        StickSample {
            raw_x,
            raw_y,
            ..StickSample::default()
        }
    }

    fn approximately(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
    }

    #[test]
    fn finds_worn_oval_and_corrects_asymmetric_travel() {
        let (cx, cy) = (0.025, -0.035);
        let mut samples = vec![raw(cx, cy); 100];
        samples.extend((0..720).map(|step| {
            let angle = (f64::from(step) / 2.0).to_radians();
            let (sin, cos) = angle.sin_cos();
            raw(
                cx + cos * if cos >= 0.0 { 0.9 } else { 0.8 },
                cy + sin * if sin >= 0.0 { 0.7 } else { 0.6 },
            )
        }));

        let report = analyze_circularity(&samples);
        assert_eq!(report.sector_max_radii.len(), 72);
        assert!(report.sector_max_radii.iter().all(|&radius| radius > 0.0));
        assert!(report.avg_error_pct > 15.0);
        assert!(report.max_error_pct > 30.0);
        let recommended = report.recommended_calibration;
        approximately(recommended.center_x, cx);
        approximately(recommended.center_y, cy);
        approximately(recommended.scale_pos_x, 0.9);
        approximately(recommended.scale_neg_x, 0.8);
        approximately(recommended.scale_pos_y, 0.7);
        approximately(recommended.scale_neg_y, 0.6);
        approximately(recommended.recommended_outer_deadzone, 1.0);

        let config = StickConfig {
            calibration: CalibrationConfig::from(recommended),
            inner_deadzone: recommended.recommended_inner_deadzone,
            outer_deadzone: recommended.recommended_outer_deadzone,
            ..StickConfig::default()
        };
        let calibrated = process_stick(&config, Vec2::new(cx, cy - 0.6)).calibrated;
        approximately(calibrated.x, 0.0);
        approximately(calibrated.y, -1.0);
    }

    #[test]
    fn measures_resting_drift_and_uses_p99_to_size_the_deadzone() {
        let (cx, cy) = (0.08, -0.045);
        let mut samples: Vec<_> = (0..200)
            .map(|step| {
                let angle = (f64::from(step) * 1.8).to_radians();
                raw(cx + 0.009 * angle.cos(), cy + 0.009 * angle.sin())
            })
            .collect();
        samples.extend([raw(cx - 0.08, cy), raw(cx + 0.08, cy)]);
        let report = analyze_circularity(&samples);
        approximately(report.rest_center_x, cx);
        approximately(report.rest_center_y, cy);
        approximately(report.rest_jitter_radius, 0.009);
        approximately(
            report.recommended_calibration.recommended_inner_deadzone,
            0.014,
        );
        assert_eq!(
            report.recommended_calibration.recommended_outer_deadzone,
            1.0
        );
        assert_eq!(report.sector_max_radii, vec![0.0; 72]);
    }

    #[test]
    fn serialized_recommendation_can_be_loaded_as_calibration_config() {
        let recommended = CalibrationRecommendation {
            center_x: -0.04,
            center_y: 0.02,
            scale_pos_x: 0.91,
            scale_neg_x: 0.88,
            scale_pos_y: 0.92,
            scale_neg_y: 0.87,
            recommended_inner_deadzone: 0.05,
            recommended_outer_deadzone: 0.98,
        };
        let json = serde_json::to_value(recommended).unwrap();
        let imported: CalibrationConfig = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(imported, CalibrationConfig::from(recommended));
        assert_eq!(
            serde_json::from_value::<CalibrationRecommendation>(json).unwrap(),
            recommended
        );
    }

    #[test]
    fn averages_absolute_error_over_sector_maxima() {
        let report = analyze_circularity(&[
            raw(0.5, 0.0),
            raw(0.75, 0.0),
            raw(1.0, 0.75),
            raw(f64::NAN, 1.0),
        ]);
        approximately(report.avg_error_pct, 25.0);
        approximately(report.max_error_pct, 25.0);
        approximately(report.sector_max_radii[0], 0.75);
        approximately(report.sector_max_radii[7], 1.25);
        approximately(report.recommended_calibration.scale_neg_x, 1.0);

        let unit_circle: Vec<_> = (0..72)
            .map(|sector| {
                let angle = (f64::from(sector) * 5.0 + 2.5).to_radians();
                raw(angle.cos(), angle.sin())
            })
            .collect();
        let ideal = analyze_circularity(&unit_circle);
        approximately(ideal.avg_error_pct, 0.0);
        approximately(ideal.max_error_pct, 0.0);
        assert!(ideal
            .sector_max_radii
            .iter()
            .all(|&radius| (radius - 1.0).abs() < 1e-9));
    }
}
