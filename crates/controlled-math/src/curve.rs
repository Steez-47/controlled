//! Response curves (contract Stage 3) including a monotone Fritsch-Carlson
//! cubic Hermite spline for `custom_spline`.

use crate::types::{ResponseCurve, SplinePoint};

/// Monotone cubic Hermite spline (Fritsch-Carlson, 1980).
///
/// Knots are the user points (clamped to `[0, 1]`, sorted by `x`, deduplicated)
/// plus implicit endpoints `(0, 0)` and `(1, 1)` when not already present.
/// If the knot `y` values are monotone, the interpolant is guaranteed monotone.
#[derive(Debug, Clone, PartialEq)]
pub struct MonotoneSpline {
    xs: Vec<f64>,
    ys: Vec<f64>,
    ms: Vec<f64>,
}

const KNOT_EPS: f64 = 1e-6;

impl MonotoneSpline {
    pub fn new(points: &[SplinePoint]) -> Self {
        let mut pts: Vec<(f64, f64)> = points
            .iter()
            .filter(|p| p.x.is_finite() && p.y.is_finite())
            .map(|p| (p.x.clamp(0.0, 1.0), p.y.clamp(0.0, 1.0)))
            .collect();
        pts.sort_by(|a, b| a.0.total_cmp(&b.0));

        // Implicit endpoints.
        if pts.first().is_none_or(|p| p.0 > KNOT_EPS) {
            pts.insert(0, (0.0, 0.0));
        }
        if pts.last().is_none_or(|p| p.0 < 1.0 - KNOT_EPS) {
            pts.push((1.0, 1.0));
        }

        // Deduplicate x (keep the last value given for a duplicated x).
        let mut xs: Vec<f64> = Vec::with_capacity(pts.len());
        let mut ys: Vec<f64> = Vec::with_capacity(pts.len());
        for (x, y) in pts {
            if let Some(&lx) = xs.last() {
                if (x - lx).abs() <= KNOT_EPS {
                    *ys.last_mut().unwrap() = y;
                    continue;
                }
            }
            xs.push(x);
            ys.push(y);
        }

        let n = xs.len();
        // n >= 2 is guaranteed by the implicit endpoints.
        let deltas: Vec<f64> = (0..n - 1)
            .map(|k| (ys[k + 1] - ys[k]) / (xs[k + 1] - xs[k]))
            .collect();

        let mut ms = vec![0.0; n];
        ms[0] = deltas[0];
        ms[n - 1] = deltas[n - 2];
        for k in 1..n - 1 {
            let (d0, d1) = (deltas[k - 1], deltas[k]);
            ms[k] = if d0 * d1 <= 0.0 { 0.0 } else { (d0 + d1) * 0.5 };
        }

        // Fritsch-Carlson monotonicity constraint.
        for k in 0..n - 1 {
            let d = deltas[k];
            if d == 0.0 {
                ms[k] = 0.0;
                ms[k + 1] = 0.0;
                continue;
            }
            let a = ms[k] / d;
            let b = ms[k + 1] / d;
            // Tangents pointing against the secant violate monotonicity.
            if a < 0.0 {
                ms[k] = 0.0;
            }
            if b < 0.0 {
                ms[k + 1] = 0.0;
            }
            let (a, b) = (ms[k] / d, ms[k + 1] / d);
            let s = a * a + b * b;
            if s > 9.0 {
                let tau = 3.0 / s.sqrt();
                ms[k] = tau * a * d;
                ms[k + 1] = tau * b * d;
            }
        }

        Self { xs, ys, ms }
    }

    pub fn knots(&self) -> impl Iterator<Item = (f64, f64)> + '_ {
        self.xs.iter().copied().zip(self.ys.iter().copied())
    }

    /// Evaluate at `t` (clamped to `[0, 1]`); result clamped to `[0, 1]`.
    pub fn eval(&self, t: f64) -> f64 {
        if !t.is_finite() {
            return 0.0;
        }
        let t = t.clamp(0.0, 1.0);
        let n = self.xs.len();
        // Find segment k such that xs[k] <= t <= xs[k+1].
        let k = match self.xs.binary_search_by(|x| x.total_cmp(&t)) {
            Ok(i) => return self.ys[i].clamp(0.0, 1.0),
            Err(i) => i.saturating_sub(1).min(n - 2),
        };
        let (x0, x1) = (self.xs[k], self.xs[k + 1]);
        let h = x1 - x0;
        let s = ((t - x0) / h).clamp(0.0, 1.0);
        let s2 = s * s;
        let s3 = s2 * s;
        let h00 = 2.0 * s3 - 3.0 * s2 + 1.0;
        let h10 = s3 - 2.0 * s2 + s;
        let h01 = -2.0 * s3 + 3.0 * s2;
        let h11 = s3 - s2;
        let y = h00 * self.ys[k] + h10 * h * self.ms[k] + h01 * self.ys[k + 1] + h11 * h * self.ms[k + 1];
        y.clamp(0.0, 1.0)
    }
}

/// A response curve ready for repeated evaluation (spline pre-built).
#[derive(Debug, Clone, PartialEq)]
pub enum CurveFn {
    Pow(f64),
    Spline(MonotoneSpline),
}

impl CurveFn {
    pub fn new(curve: ResponseCurve, curve_exponent: f64, spline_points: &[SplinePoint]) -> Self {
        match curve {
            ResponseCurve::Linear => CurveFn::Pow(1.0),
            ResponseCurve::Aggressive => CurveFn::Pow(0.65),
            ResponseCurve::Relaxed => CurveFn::Pow(1.5),
            ResponseCurve::Wide => CurveFn::Pow(2.0),
            ResponseCurve::ExtraWide => CurveFn::Pow(2.75),
            ResponseCurve::Power => {
                let e = if curve_exponent.is_finite() { curve_exponent } else { 1.0 };
                CurveFn::Pow(e.clamp(0.2, 4.0))
            }
            ResponseCurve::CustomSpline => CurveFn::Spline(MonotoneSpline::new(spline_points)),
        }
    }

    /// `f(t)` for `t ∈ [0, 1]`.
    pub fn eval(&self, t: f64) -> f64 {
        let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
        match self {
            CurveFn::Pow(e) if *e == 1.0 => t,
            CurveFn::Pow(e) => t.powf(*e),
            CurveFn::Spline(s) => s.eval(t),
        }
    }
}

/// Convenience one-shot evaluation of a response curve.
pub fn apply_curve(curve: ResponseCurve, curve_exponent: f64, spline_points: &[SplinePoint], t: f64) -> f64 {
    CurveFn::new(curve, curve_exponent, spline_points).eval(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn preset_curves_match_contract_exponents() {
        let t = 0.5;
        assert!(close(apply_curve(ResponseCurve::Linear, 1.0, &[], t), 0.5));
        assert!(close(apply_curve(ResponseCurve::Aggressive, 1.0, &[], t), 0.5f64.powf(0.65)));
        assert!(close(apply_curve(ResponseCurve::Relaxed, 1.0, &[], t), 0.5f64.powf(1.5)));
        assert!(close(apply_curve(ResponseCurve::Wide, 1.0, &[], t), 0.25));
        assert!(close(apply_curve(ResponseCurve::ExtraWide, 1.0, &[], t), 0.5f64.powf(2.75)));
        assert!(close(apply_curve(ResponseCurve::Power, 3.0, &[], t), 0.125));
        // Power exponent clamps to [0.2, 4.0].
        assert!(close(apply_curve(ResponseCurve::Power, 10.0, &[], t), 0.5f64.powf(4.0)));
        assert!(close(apply_curve(ResponseCurve::Power, 0.01, &[], t), 0.5f64.powf(0.2)));
    }

    #[test]
    fn curves_fix_endpoints() {
        for c in [
            ResponseCurve::Linear,
            ResponseCurve::Aggressive,
            ResponseCurve::Relaxed,
            ResponseCurve::Wide,
            ResponseCurve::ExtraWide,
            ResponseCurve::Power,
            ResponseCurve::CustomSpline,
        ] {
            assert!(close(apply_curve(c, 2.0, &[], 0.0), 0.0), "{c:?}");
            assert!(close(apply_curve(c, 2.0, &[], 1.0), 1.0), "{c:?}");
        }
    }

    #[test]
    fn spline_identity_points_is_linear() {
        let s = MonotoneSpline::new(&crate::types::default_spline_points());
        for i in 0..=100 {
            let t = i as f64 / 100.0;
            assert!((s.eval(t) - t).abs() < 1e-9, "t={t} got {}", s.eval(t));
        }
    }

    #[test]
    fn spline_interpolates_knots_and_adds_implicit_endpoints() {
        let pts = [SplinePoint::new(0.3, 0.1), SplinePoint::new(0.7, 0.8)];
        let s = MonotoneSpline::new(&pts);
        let knots: Vec<_> = s.knots().collect();
        assert_eq!(knots.len(), 4);
        assert!(close(s.eval(0.0), 0.0));
        assert!(close(s.eval(0.3), 0.1));
        assert!(close(s.eval(0.7), 0.8));
        assert!(close(s.eval(1.0), 1.0));
    }

    #[test]
    fn spline_unsorted_and_duplicate_points() {
        let pts = [
            SplinePoint::new(0.8, 0.9),
            SplinePoint::new(0.2, 0.05),
            SplinePoint::new(0.2, 0.1),
            SplinePoint::new(0.5, 0.4),
        ];
        let s = MonotoneSpline::new(&pts);
        assert!(close(s.eval(0.2), 0.1));
        assert!(close(s.eval(0.5), 0.4));
        assert!(close(s.eval(0.8), 0.9));
    }

    #[test]
    fn fritsch_carlson_is_monotone_on_steep_data() {
        // Data with an abrupt jump: a naive Catmull-Rom/natural spline overshoots here.
        let pts = [
            SplinePoint::new(0.1, 0.0),
            SplinePoint::new(0.2, 0.0),
            SplinePoint::new(0.3, 0.02),
            SplinePoint::new(0.35, 0.9),
            SplinePoint::new(0.6, 0.92),
            SplinePoint::new(0.9, 0.95),
        ];
        let s = MonotoneSpline::new(&pts);
        let mut prev = -1.0;
        for i in 0..=10_000 {
            let t = i as f64 / 10_000.0;
            let y = s.eval(t);
            assert!(y >= prev - 1e-12, "non-monotone at t={t}: {y} < {prev}");
            assert!((0.0..=1.0).contains(&y));
            prev = y;
        }
        // Flat segment stays exactly flat (no undershoot below 0).
        assert!(close(s.eval(0.15), 0.0));
    }

    #[test]
    fn spline_handles_empty_and_garbage() {
        let s = MonotoneSpline::new(&[]);
        assert!(close(s.eval(0.42), 0.42));
        let s = MonotoneSpline::new(&[SplinePoint::new(f64::NAN, 0.5), SplinePoint::new(2.0, -1.0)]);
        // (2,-1) clamps to (1,0) — it replaces the implicit (1,1) endpoint.
        assert!(close(s.eval(1.0), 0.0));
        assert!(s.eval(f64::NAN) == 0.0);
    }
}
