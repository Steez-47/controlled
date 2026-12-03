use crate::{percentile_index, PollingStatsReport};

const POLLING_TIERS_HZ: [u32; 7] = [125, 250, 500, 1000, 2000, 4000, 8000];

/// Measures polling from hardware report timestamps in microseconds.
///
/// Duplicate and regressing timestamps are skipped when computing intervals.
/// The sample count includes every input timestamp. Jitter is the population
/// standard deviation, and interval percentiles use the nearest rank.
pub fn analyze_polling(timestamps_us: &[u64]) -> PollingStatsReport {
    let mut report = PollingStatsReport {
        sample_count: timestamps_us.len(),
        ..PollingStatsReport::default()
    };
    let Some((&first, remaining)) = timestamps_us.split_first() else {
        return report;
    };

    let mut previous = first;
    let mut intervals = Vec::with_capacity(remaining.len());
    let mut mean = 0.0;
    let mut squared_deviations = 0.0;
    for &timestamp in remaining {
        if timestamp <= previous {
            continue;
        }
        let interval = timestamp - previous;
        intervals.push(interval);
        previous = timestamp;

        let interval_us = interval as f64;
        let delta = interval_us - mean;
        mean += delta / intervals.len() as f64;
        squared_deviations += delta * (interval_us - mean);
    }

    let count = intervals.len();
    if count == 0 {
        return report;
    }

    intervals.sort_unstable();
    report.avg_hz = 1_000_000.0 / mean;
    report.min_interval_us = intervals[0];
    report.p50_interval_us = intervals[percentile_index(count, 50)];
    report.p95_interval_us = intervals[percentile_index(count, 95)];
    report.p99_interval_us = intervals[percentile_index(count, 99)];
    report.max_interval_us = intervals[count - 1];
    report.jitter_us = (squared_deviations / count as f64).sqrt();
    report.detected_tier_hz = POLLING_TIERS_HZ
        .into_iter()
        .min_by(|&a, &b| {
            (f64::from(a) - report.avg_hz)
                .abs()
                .total_cmp(&(f64::from(b) - report.avg_hz).abs())
        })
        .expect("hardware polling tiers are nonempty");
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_usb_bluetooth_and_high_frequency_tiers() {
        for tier in POLLING_TIERS_HZ {
            let interval = 1_000_000 / u64::from(tier);
            let timestamps: Vec<_> = (0..101).map(|i| i * interval + 42).collect();
            let report = analyze_polling(&timestamps);
            assert_eq!(
                report,
                PollingStatsReport {
                    sample_count: 101,
                    avg_hz: f64::from(tier),
                    min_interval_us: interval,
                    p50_interval_us: interval,
                    p95_interval_us: interval,
                    p99_interval_us: interval,
                    max_interval_us: interval,
                    jitter_us: 0.0,
                    detected_tier_hz: tier,
                }
            );
        }
    }

    #[test]
    fn measures_distribution_and_skips_invalid_intervals() {
        let report = analyze_polling(&[1_000, 1_000, 900, 1_900, 2_900, 4_000, 5_000]);
        assert_eq!(report.sample_count, 7);
        assert_eq!(report.avg_hz, 1000.0);
        assert_eq!(report.min_interval_us, 900);
        assert_eq!(report.p50_interval_us, 1000);
        assert_eq!(report.p95_interval_us, 1100);
        assert_eq!(report.p99_interval_us, 1100);
        assert_eq!(report.max_interval_us, 1100);
        assert!((report.jitter_us - 5000.0_f64.sqrt()).abs() < 1e-9);
    }

    #[test]
    fn returns_zero_statistics_when_no_intervals_can_be_measured() {
        assert_eq!(analyze_polling(&[]), PollingStatsReport::default());
        assert_eq!(
            analyze_polling(&[10, 10, 9]),
            PollingStatsReport {
                sample_count: 3,
                ..PollingStatsReport::default()
            }
        );
    }
}
