//! L2 / R2 trigger processing (contract §2 "Trigger Processing").

use crate::curve::CurveFn;
use crate::types::TriggerConfig;

/// Trigger processor with a pre-built response curve.
#[derive(Debug, Clone, PartialEq)]
pub struct TriggerProcessor {
    cfg: TriggerConfig,
    curve: CurveFn,
}

impl TriggerProcessor {
    pub fn new(cfg: TriggerConfig) -> Self {
        // Triggers have no spline points; `custom_spline` degrades to the
        // implicit (0,0)→(1,1) spline, i.e. linear.
        let curve = CurveFn::new(cfg.response_curve, cfg.curve_exponent, &[]);
        Self { cfg, curve }
    }

    pub fn process(&self, raw: f64) -> f64 {
        let c = &self.cfg;
        let t = if raw.is_finite() { raw.clamp(0.0, 1.0) } else { 0.0 };
        let inner = if c.inner_deadzone.is_finite() { c.inner_deadzone.clamp(0.0, 1.0) } else { 0.0 };
        let outer = if c.outer_deadzone.is_finite() { c.outer_deadzone } else { 1.0 };
        if t <= inner {
            return 0.0;
        }
        let u = ((t - inner) / (outer - inner).max(0.01)).clamp(0.0, 1.0);
        if c.hair_trigger_enabled && u >= c.hair_trigger_threshold {
            return 1.0;
        }
        self.curve.eval(u)
    }
}

/// One-shot trigger processing.
pub fn process_trigger(cfg: &TriggerConfig, raw: f64) -> f64 {
    TriggerProcessor::new(*cfg).process(raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ResponseCurve;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn inner_and_outer_deadzone() {
        let c = TriggerConfig { inner_deadzone: 0.1, outer_deadzone: 0.9, ..TriggerConfig::default() };
        assert_eq!(process_trigger(&c, 0.05), 0.0);
        assert_eq!(process_trigger(&c, 0.1), 0.0);
        assert!(close(process_trigger(&c, 0.5), 0.5));
        assert!(close(process_trigger(&c, 0.95), 1.0));
        assert!(close(process_trigger(&c, 1.0), 1.0));
    }

    #[test]
    fn curve_applies_after_deadzone() {
        let c = TriggerConfig {
            inner_deadzone: 0.0,
            outer_deadzone: 1.0,
            response_curve: ResponseCurve::Wide,
            ..TriggerConfig::default()
        };
        assert!(close(process_trigger(&c, 0.5), 0.25));
    }

    #[test]
    fn hair_trigger_snaps_to_full() {
        let c = TriggerConfig {
            inner_deadzone: 0.0,
            outer_deadzone: 1.0,
            response_curve: ResponseCurve::Relaxed,
            hair_trigger_enabled: true,
            hair_trigger_threshold: 0.35,
            ..TriggerConfig::default()
        };
        assert!(close(process_trigger(&c, 0.2), 0.2f64.powf(1.5)));
        assert_eq!(process_trigger(&c, 0.35), 1.0);
        assert_eq!(process_trigger(&c, 0.6), 1.0);
        // Hair trigger still respects the inner deadzone.
        let c = TriggerConfig { inner_deadzone: 0.1, hair_trigger_threshold: 0.0, ..c };
        assert_eq!(process_trigger(&c, 0.05), 0.0);
        assert_eq!(process_trigger(&c, 0.11), 1.0);
    }

    #[test]
    fn degenerate_outer_uses_min_span() {
        let c = TriggerConfig { inner_deadzone: 0.5, outer_deadzone: 0.5, ..TriggerConfig::default() };
        assert!(close(process_trigger(&c, 0.505), 0.5));
        assert_eq!(process_trigger(&c, f64::NAN), 0.0);
    }
}
