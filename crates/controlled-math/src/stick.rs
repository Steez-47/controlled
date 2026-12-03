//! The 7-stage stick processing pipeline (contract §2, Stages 1–7).

use std::f64::consts::{FRAC_PI_4, FRAC_PI_8, SQRT_2};

use serde::{Deserialize, Serialize};

use crate::curve::CurveFn;
use crate::types::{
    AntiDeadzoneShape, CurveMode, DeadzoneRescale, InnerShape, OuterShape, SquareAlgorithm, StickConfig, Vec2,
};

const EPS: f64 = 1e-12;

/// Result of running a raw stick sample through the pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct StickOutput {
    /// Raw input as received.
    pub raw: Vec2,
    /// After Stage 1 (calibration, rotation, axis transforms).
    pub calibrated: Vec2,
    /// Final output in `[-1, 1]²`.
    pub output: Vec2,
    /// `hypot(calibrated)` used for the outer ring check.
    pub calibrated_radius: f64,
    /// Stage 7 result.
    pub outer_ring_active: bool,
}

#[inline]
fn sign(v: f64) -> f64 {
    if v < 0.0 {
        -1.0
    } else {
        1.0
    }
}

#[inline]
fn finite_or(v: f64, d: f64) -> f64 {
    if v.is_finite() {
        v
    } else {
        d
    }
}

#[inline]
fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

#[inline]
fn safe_div_scale(v: f64, s: f64) -> f64 {
    let s = finite_or(s, 1.0);
    if s.abs() < 1e-6 {
        v
    } else {
        v / s
    }
}

/// Stage 1: hardware calibration, rotation and axis transforms.
pub fn stage1_calibrate(cfg: &StickConfig, raw: Vec2) -> Vec2 {
    let c = &cfg.calibration;
    let mut x = finite_or(raw.x, 0.0) - finite_or(c.center_x, 0.0);
    let mut y = finite_or(raw.y, 0.0) - finite_or(c.center_y, 0.0);

    x = safe_div_scale(x, if x >= 0.0 { c.scale_pos_x } else { c.scale_neg_x });
    y = safe_div_scale(y, if y >= 0.0 { c.scale_pos_y } else { c.scale_neg_y });

    let deg = finite_or(cfg.rotation_deg, 0.0);
    if deg != 0.0 {
        let rad = deg.to_radians();
        let (s, co) = rad.sin_cos();
        (x, y) = (x * co - y * s, x * s + y * co);
    }

    if cfg.swap_axes {
        std::mem::swap(&mut x, &mut y);
    }
    if cfg.invert_x {
        x = -x;
    }
    if cfg.invert_y {
        y = -y;
    }
    Vec2::new(x, y)
}

/// Effective clamped deadzone parameters for Stage 2.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeadzoneParams {
    pub d_in: f64,
    pub d_in_y: f64,
    pub d_out: f64,
}

impl DeadzoneParams {
    pub fn from_config(cfg: &StickConfig) -> Self {
        let d_in = finite_or(cfg.inner_deadzone, 0.0).clamp(0.0, 0.95);
        let d_in_y = cfg
            .inner_deadzone_y
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(0.0, 0.95))
            .unwrap_or(d_in);
        let d_out = finite_or(cfg.outer_deadzone, 1.0).clamp(d_in + 0.01, 1.5);
        Self { d_in, d_in_y, d_out }
    }
}

fn rescale_mag(val: f64, d_in: f64, d_out: f64, mode: DeadzoneRescale) -> f64 {
    match mode {
        DeadzoneRescale::Scaled => {
            let span = (d_out - d_in).max(1e-6);
            ((val - d_in) / span).clamp(0.0, 1.0)
        }
        DeadzoneRescale::Clipped => (val / d_out.max(1e-6)).clamp(0.0, 1.0),
    }
}

fn circle_deadzone(x: f64, y: f64, d_in: f64, d_out: f64, mode: DeadzoneRescale) -> (f64, f64) {
    let r = x.hypot(y);
    if r <= d_in || r < EPS {
        return (0.0, 0.0);
    }
    let r_scaled = rescale_mag(r, d_in, d_out, mode);
    (x / r * r_scaled, y / r * r_scaled)
}

fn axial(v: f64, d_in: f64, d_out: f64, mode: DeadzoneRescale) -> f64 {
    if v.abs() > d_in {
        sign(v) * rescale_mag(v.abs(), d_in, d_out, mode)
    } else {
        0.0
    }
}

fn lp_inner_deadzone(x: f64, y: f64, dx: f64, dy: f64, p: f64, d_out: f64, mode: DeadzoneRescale) -> (f64, f64) {
    let r = x.hypot(y);
    if r < EPS {
        return (0.0, 0.0);
    }
    let dx = dx.max(0.0);
    let dy = dy.max(0.0);
    if dx < EPS && dy < EPS {
        let r_scaled = (r / d_out.max(1e-6)).clamp(0.0, 1.0);
        return (x / r * r_scaled, y / r * r_scaled);
    }
    // Compute directional inner boundary radius along (x, y).
    let nx = if dx > EPS { x.abs() / dx } else if x.abs() > EPS { f64::INFINITY } else { 0.0 };
    let ny = if dy > EPS { y.abs() / dy } else if y.abs() > EPS { f64::INFINITY } else { 0.0 };
    let e = if nx.is_infinite() || ny.is_infinite() {
        f64::INFINITY
    } else {
        (nx.powf(p) + ny.powf(p)).powf(1.0 / p)
    };
    if e <= 1.0 {
        return (0.0, 0.0);
    }
    let r_in = if e.is_infinite() { 0.0 } else { (r / e).min(d_out - 1e-6).max(0.0) };
    let r_scaled = rescale_mag(r, r_in, d_out, mode);
    (x / r * r_scaled, y / r * r_scaled)
}

/// Apply optional angular deadzones around cardinal (0/90/180/270°) and diagonal (45/135/225/315°) axes.
pub fn apply_angle_snap(p: Vec2, cardinal_deg: f64, diagonal_deg: f64) -> Vec2 {
    let c = finite_or(cardinal_deg, 0.0).clamp(0.0, 20.0);
    let d = finite_or(diagonal_deg, 0.0).clamp(0.0, 20.0);
    if c <= 0.0 && d <= 0.0 {
        return p;
    }
    let r = p.len();
    if r < EPS {
        return Vec2::ZERO;
    }
    let deg = p.y.atan2(p.x).to_degrees().rem_euclid(360.0);
    let quad = (deg / 90.0).floor();
    let u = deg - quad * 90.0;
    let max_sum = 44.0;
    let (c, d) = if c + d > max_sum {
        let s = max_sum / (c + d);
        (c * s, d * s)
    } else {
        (c, d)
    };
    let u_out = if u <= 45.0 {
        if u <= c {
            0.0
        } else if u >= 45.0 - d {
            45.0
        } else {
            45.0 * (u - c) / (45.0 - d - c)
        }
    } else if u <= 45.0 + d {
        45.0
    } else if u >= 90.0 - c {
        90.0
    } else {
        45.0 + 45.0 * (u - (45.0 + d)) / (45.0 - d - c)
    };
    let rad = (quad * 90.0 + u_out).to_radians();
    let (s, co) = rad.sin_cos();
    let x = if co.abs() < 1e-12 { 0.0 } else { r * co };
    let y = if s.abs() < 1e-12 { 0.0 } else { r * s };
    Vec2::new(x, y).zero_signs()
}

/// Stage 2: inner & outer deadzone (plus optional angular snapping).
pub fn stage2_deadzone(cfg: &StickConfig, p: Vec2) -> Vec2 {
    let DeadzoneParams { d_in, d_in_y, d_out } = DeadzoneParams::from_config(cfg);
    let mode = cfg.deadzone_rescale;
    let (x, y) = (p.x, p.y);
    let (x, y) = match cfg.inner_shape {
        InnerShape::None => (x / d_out, y / d_out),
        InnerShape::Circle => circle_deadzone(x, y, d_in, d_out, mode),
        InnerShape::Cross => (axial(x, d_in, d_out, mode), axial(y, d_in_y, d_out, mode)),
        InnerShape::Square => {
            let m = x.abs().max(y.abs());
            if m <= d_in || m < EPS {
                (0.0, 0.0)
            } else {
                let m_scaled = rescale_mag(m, d_in, d_out, mode);
                (x / m * m_scaled, y / m * m_scaled)
            }
        }
        InnerShape::Diamond => {
            let m = x.abs() + y.abs();
            if m <= d_in || m < EPS {
                (0.0, 0.0)
            } else {
                let r = x.hypot(y);
                let r_in = (r * d_in / m).min(d_out - 1e-6);
                let r_scaled = rescale_mag(r, r_in, d_out, mode);
                (x / r * r_scaled, y / r * r_scaled)
            }
        }
        InnerShape::Ellipse => lp_inner_deadzone(x, y, d_in, d_in_y, 2.0, d_out, mode),
        InnerShape::Superellipse => {
            let exp = finite_or(cfg.inner_exponent, 2.0).clamp(0.5, 8.0);
            lp_inner_deadzone(x, y, d_in, d_in_y, exp, d_out, mode)
        }
        InnerShape::Hybrid => {
            let (ux, uy) = circle_deadzone(x, y, d_in, d_out, mode);
            let a = finite_or(cfg.axial_deadzone, 0.0).clamp(0.0, 0.5);
            let snap = |u: f64| {
                if u.abs() <= a {
                    0.0
                } else {
                    sign(u) * (u.abs() - a) / (1.0 - a)
                }
            };
            if a > 0.0 {
                (snap(ux), snap(uy))
            } else {
                (ux, uy)
            }
        }
    };
    apply_angle_snap(Vec2::new(x, y), cfg.cardinal_snap_deg, cfg.diagonal_snap_deg)
}

/// Stage 3: response curve.
pub fn stage3_curve(cfg: &StickConfig, curve: &CurveFn, p: Vec2) -> Vec2 {
    let use_axial = match cfg.curve_mode {
        CurveMode::Auto => cfg.inner_shape == InnerShape::Cross,
        CurveMode::Axial => true,
        CurveMode::Radial => false,
    };
    if use_axial {
        Vec2::new(sign(p.x) * curve.eval(p.x.abs()), sign(p.y) * curve.eval(p.y.abs()))
            .zero_signs()
    } else {
        let r = p.len();
        if r > EPS {
            let k = curve.eval(r.min(1.0)) / r;
            Vec2::new(p.x * k, p.y * k)
        } else {
            Vec2::ZERO
        }
    }
}

trait ZeroSigns {
    fn zero_signs(self) -> Self;
}

impl ZeroSigns for Vec2 {
    /// Normalize `-0.0` to `0.0` for clean JSON.
    fn zero_signs(self) -> Self {
        Vec2::new(self.x + 0.0, self.y + 0.0)
    }
}

fn clamp_unit_disk(x: f64, y: f64) -> (f64, f64) {
    let r = x.hypot(y);
    if r > 1.0 {
        (x / r, y / r)
    } else {
        (x, y)
    }
}

/// Radial stretch circle→square (Steam Input / Durazno style).
pub fn square_radial_stretch(x: f64, y: f64, s: f64) -> (f64, f64) {
    let r = x.hypot(y);
    if r > 1e-6 {
        let m = x.abs().max(y.abs()) / r;
        let stretch = 1.0 + s * (1.0 / m - 1.0);
        ((x * stretch).clamp(-1.0, 1.0), (y * stretch).clamp(-1.0, 1.0))
    } else {
        (x, y)
    }
}

/// Fernández-Guasti squircle disc→square mapping with squareness `s`.
///
/// `disc = 1 - 4s²u²v²/r²` is evaluated in the algebraically identical but
/// cancellation-free form `(1 - r²) + ((u² - v²)² + 4u²v²(1 - s²)) / r²` so
/// the exact corner `(1/√2, 1/√2)` maps to `(1, 1)` without √ε round-off.
pub fn square_fernandez_guasti(x: f64, y: f64, s: f64) -> (f64, f64) {
    let r_in = x.hypot(y);
    let (u, v) = clamp_unit_disk(x, y);
    let r2 = u * u + v * v;
    if r2 > 1e-9 && s > 1e-6 {
        let (u2, v2) = (u * u, v * v);
        // On (or clamped onto) the rim, 1 - r² is exactly zero.
        let one_minus_r2 = if r_in >= 1.0 { 0.0 } else { (1.0 - r2).max(0.0) };
        let diff = u2 - v2;
        let disc = (one_minus_r2 + (diff * diff + 4.0 * u2 * v2 * (1.0 - s * s)) / r2).max(0.0);
        let k = (2.0 / (1.0 + disc.sqrt())).sqrt();
        ((u * k).clamp(-1.0, 1.0), (v * k).clamp(-1.0, 1.0))
    } else {
        (u, v)
    }
}

/// Elliptical grid disc→square mapping, blended by squareness `s`.
pub fn square_elliptical_grid(x: f64, y: f64, s: f64) -> (f64, f64) {
    let (u, v) = clamp_unit_disk(x, y);
    let (u2, v2) = (u * u, v * v);
    let t = 2.0 * SQRT_2;
    let sx = 0.5 * (2.0 + u2 - v2 + t * u).max(0.0).sqrt() - 0.5 * (2.0 + u2 - v2 - t * u).max(0.0).sqrt();
    let sy = 0.5 * (2.0 - u2 + v2 + t * v).max(0.0).sqrt() - 0.5 * (2.0 - u2 + v2 - t * v).max(0.0).sqrt();
    (lerp(u, sx, s).clamp(-1.0, 1.0), lerp(v, sy, s).clamp(-1.0, 1.0))
}

/// Map unit disk radially onto the unit `L_p` superellipse boundary `|x|^p + |y|^p = 1`.
pub fn outer_superellipse(x: f64, y: f64, p: f64) -> (f64, f64) {
    let (u, v) = clamp_unit_disk(x, y);
    let r = u.hypot(v);
    if r <= EPS {
        return (0.0, 0.0);
    }
    let exp = finite_or(p, 4.0).clamp(1.0, 12.0);
    let lp = (u.abs().powf(exp) + v.abs().powf(exp)).powf(1.0 / exp);
    if lp <= EPS {
        return (u, v);
    }
    let scale = r / lp;
    ((u * scale).clamp(-1.0, 1.0), (v * scale).clamp(-1.0, 1.0))
}

/// Map unit disk onto a regular 8-way octagonal gate with notches at all 45° multiples.
pub fn outer_octagon(x: f64, y: f64) -> (f64, f64) {
    let (u, v) = clamp_unit_disk(x, y);
    let r = u.hypot(v);
    if r <= EPS {
        return (0.0, 0.0);
    }
    let theta = v.atan2(u).rem_euclid(FRAC_PI_4) - FRAC_PI_8;
    let gate_r = FRAC_PI_8.cos() / theta.cos().max(1e-6);
    ((u * gate_r).clamp(-1.0, 1.0), (v * gate_r).clamp(-1.0, 1.0))
}

/// Stage 4: outer boundary shape.
pub fn stage4_outer(cfg: &StickConfig, p: Vec2) -> Vec2 {
    let s = finite_or(cfg.squareness, 0.0).clamp(0.0, 1.0);
    let (x, y) = (p.x, p.y);
    let (x, y) = match cfg.outer_shape {
        OuterShape::Circle => clamp_unit_disk(x, y),
        OuterShape::Cross => (x.clamp(-1.0, 1.0), y.clamp(-1.0, 1.0)),
        OuterShape::Square => match cfg.square_algorithm {
            SquareAlgorithm::RadialStretch => square_radial_stretch(x, y, s),
            SquareAlgorithm::FernandezGuasti => square_fernandez_guasti(x, y, s),
            SquareAlgorithm::EllipticalGrid => square_elliptical_grid(x, y, s),
        },
        OuterShape::Diamond => outer_superellipse(x, y, 1.0),
        OuterShape::Superellipse => outer_superellipse(x, y, cfg.outer_exponent),
        OuterShape::Octagon => outer_octagon(x, y),
    };
    Vec2::new(x, y)
}

/// Stage 5: anti-deadzone with buffer.
pub fn stage5_anti_deadzone(cfg: &StickConfig, p: Vec2) -> Vec2 {
    let adz = finite_or(cfg.anti_deadzone, 0.0).clamp(0.0, 0.5);
    let buf = finite_or(cfg.anti_deadzone_buffer, 0.0).clamp(0.0, 0.2);
    if adz <= 0.0 {
        return p;
    }
    match cfg.anti_deadzone_shape {
        AntiDeadzoneShape::Circle => {
            let r = p.len();
            if r <= buf || r < EPS {
                Vec2::ZERO
            } else {
                let t = (r - buf) / (1.0 - buf);
                let r_new = adz + t * (1.0 - adz);
                Vec2::new(p.x / r * r_new, p.y / r * r_new)
            }
        }
        AntiDeadzoneShape::Cross => {
            let f = |v: f64| {
                if v.abs() <= buf || v.abs() < EPS {
                    0.0
                } else {
                    sign(v) * (adz + ((v.abs() - buf) / (1.0 - buf)) * (1.0 - adz))
                }
            };
            Vec2::new(f(p.x), f(p.y))
        }
        AntiDeadzoneShape::Square => {
            let m = p.x.abs().max(p.y.abs());
            if m <= buf || m < EPS {
                Vec2::ZERO
            } else {
                let t = (m - buf) / (1.0 - buf);
                let m_new = adz + t * (1.0 - adz);
                Vec2::new(p.x / m * m_new, p.y / m * m_new)
            }
        }
        AntiDeadzoneShape::Diamond => {
            let m = p.x.abs() + p.y.abs();
            if m <= buf || m < EPS {
                Vec2::ZERO
            } else {
                let t = ((m - buf) / (1.0 - buf)).clamp(0.0, 1.0);
                let m_new = adz + t * (1.0 - adz);
                Vec2::new(p.x / m * m_new, p.y / m * m_new)
            }
        }
    }
}

/// Stage 6: axis scaling & final clamp.
pub fn stage6_scale(cfg: &StickConfig, p: Vec2) -> Vec2 {
    Vec2::new(
        (p.x * finite_or(cfg.horizontal_scale, 1.0)).clamp(-1.0, 1.0),
        (p.y * finite_or(cfg.vertical_scale, 1.0)).clamp(-1.0, 1.0),
    )
    .zero_signs()
}

/// Stage 7: outer ring activation.
pub fn stage7_outer_ring(cfg: &StickConfig, calibrated_radius: f64) -> bool {
    let ring = &cfg.outer_ring;
    if !ring.enabled {
        return false;
    }
    if ring.invert {
        calibrated_radius < ring.radius
    } else {
        calibrated_radius >= ring.radius
    }
}

/// A stick processor with its response curve pre-built (cheap per-sample).
#[derive(Debug, Clone, PartialEq)]
pub struct StickProcessor {
    cfg: StickConfig,
    curve: CurveFn,
}

impl StickProcessor {
    pub fn new(cfg: StickConfig) -> Self {
        let curve = CurveFn::new(cfg.response_curve, cfg.curve_exponent, &cfg.spline_points);
        Self { cfg, curve }
    }

    pub fn config(&self) -> &StickConfig {
        &self.cfg
    }

    pub fn process(&self, raw: Vec2) -> StickOutput {
        let cfg = &self.cfg;
        let calibrated = stage1_calibrate(cfg, raw);
        let calibrated_radius = calibrated.len();
        let p = stage2_deadzone(cfg, calibrated);
        let p = stage3_curve(cfg, &self.curve, p);
        let p = stage4_outer(cfg, p);
        let p = stage5_anti_deadzone(cfg, p);
        let output = stage6_scale(cfg, p);
        let outer_ring_active = stage7_outer_ring(cfg, calibrated_radius);
        StickOutput {
            raw,
            calibrated,
            output,
            calibrated_radius,
            outer_ring_active,
        }
    }
}

/// One-shot stick processing (builds the curve each call; prefer
/// [`StickProcessor`] in hot loops).
pub fn process_stick(cfg: &StickConfig, raw: Vec2) -> StickOutput {
    StickProcessor::new(cfg.clone()).process(raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::*;

    const TOL: f64 = 1e-9;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    fn assert_vec(v: Vec2, x: f64, y: f64) {
        assert!(close(v.x, x) && close(v.y, y), "expected ({x}, {y}), got ({}, {})", v.x, v.y);
    }

    /// A config that disables every stage except the one under test.
    fn bare() -> StickConfig {
        StickConfig {
            inner_shape: InnerShape::Circle,
            inner_deadzone: 0.0,
            outer_deadzone: 1.0,
            outer_shape: OuterShape::Circle,
            squareness: 0.0,
            anti_deadzone: 0.0,
            response_curve: ResponseCurve::Linear,
            ..StickConfig::default()
        }
    }

    // ---------- Stage 1 ----------

    #[test]
    fn calibration_center_and_per_side_scale() {
        let mut c = bare();
        c.calibration.center_x = 0.1;
        c.calibration.center_y = -0.05;
        c.calibration.scale_pos_x = 0.8;
        c.calibration.scale_neg_x = 0.9;
        c.calibration.scale_pos_y = 0.5;
        c.calibration.scale_neg_y = 0.75;
        assert_vec(stage1_calibrate(&c, Vec2::new(0.9, 0.45)), 1.0, 1.0);
        assert_vec(stage1_calibrate(&c, Vec2::new(-0.8, -0.8)), -1.0, -1.0);
        assert_vec(stage1_calibrate(&c, Vec2::new(0.1, -0.05)), 0.0, 0.0);
    }

    #[test]
    fn rotation_is_counter_clockwise() {
        let mut c = bare();
        c.rotation_deg = 90.0;
        assert_vec(stage1_calibrate(&c, Vec2::new(1.0, 0.0)), 0.0, 1.0);
        c.rotation_deg = -45.0;
        let v = stage1_calibrate(&c, Vec2::new(0.0, 1.0));
        assert_vec(v, std::f64::consts::FRAC_1_SQRT_2, std::f64::consts::FRAC_1_SQRT_2);
    }

    #[test]
    fn swap_then_invert() {
        let mut c = bare();
        c.swap_axes = true;
        c.invert_x = true;
        assert_vec(stage1_calibrate(&c, Vec2::new(0.2, 0.7)), -0.7, 0.2);
        c.swap_axes = false;
        c.invert_x = false;
        c.invert_y = true;
        assert_vec(stage1_calibrate(&c, Vec2::new(0.2, 0.7)), 0.2, -0.7);
    }

    // ---------- Stage 2 ----------

    #[test]
    fn deadzone_none_scales_by_outer() {
        let mut c = bare();
        c.inner_shape = InnerShape::None;
        c.inner_deadzone = 0.3; // ignored by `none` except to bound d_out
        c.outer_deadzone = 0.8;
        assert_vec(stage2_deadzone(&c, Vec2::new(0.4, 0.0)), 0.5, 0.0);
        assert_vec(stage2_deadzone(&c, Vec2::new(0.01, 0.0)), 0.0125, 0.0);
    }

    #[test]
    fn deadzone_circle() {
        let mut c = bare();
        c.inner_deadzone = 0.2;
        c.outer_deadzone = 0.9;
        assert_vec(stage2_deadzone(&c, Vec2::new(0.1, 0.1)), 0.0, 0.0); // r≈0.141 < 0.2
        assert_vec(stage2_deadzone(&c, Vec2::new(0.55, 0.0)), 0.5, 0.0);
        assert_vec(stage2_deadzone(&c, Vec2::new(0.0, -0.95)), 0.0, -1.0);
        // Direction is preserved on diagonals.
        let v = stage2_deadzone(&c, Vec2::new(0.4, 0.4));
        assert!(close(v.x, v.y));
        let r = 0.4f64.hypot(0.4);
        assert!(close(v.len(), (r - 0.2) / 0.7));
    }

    #[test]
    fn deadzone_cross_with_separate_y() {
        let mut c = bare();
        c.inner_shape = InnerShape::Cross;
        c.inner_deadzone = 0.1;
        c.inner_deadzone_y = Some(0.3);
        c.outer_deadzone = 1.0;
        // x is past its deadzone, y is inside the larger y deadzone.
        let v = stage2_deadzone(&c, Vec2::new(0.55, 0.25));
        assert_vec(v, 0.5, 0.0);
        let v = stage2_deadzone(&c, Vec2::new(-0.05, -0.65));
        assert_vec(v, 0.0, -0.5);
        // Pure cardinal pushes are unaffected by the other axis' deadzone.
        assert_vec(stage2_deadzone(&c, Vec2::new(1.0, 0.0)), 1.0, 0.0);
    }

    #[test]
    fn deadzone_square_chebyshev() {
        let mut c = bare();
        c.inner_shape = InnerShape::Square;
        c.inner_deadzone = 0.2;
        c.outer_deadzone = 1.0;
        // (0.15, 0.15): r = 0.21 > 0.2 but Chebyshev max = 0.15 ≤ 0.2 → dead.
        assert_vec(stage2_deadzone(&c, Vec2::new(0.15, 0.15)), 0.0, 0.0);
        let v = stage2_deadzone(&c, Vec2::new(0.6, 0.3));
        // m = 0.6 → m_scaled = 0.5; (0.6/0.6*0.5, 0.3/0.6*0.5)
        assert_vec(v, 0.5, 0.25);
    }

    #[test]
    fn deadzone_hybrid_axial_snap() {
        let mut c = bare();
        c.inner_shape = InnerShape::Hybrid;
        c.inner_deadzone = 0.1;
        c.outer_deadzone = 1.0;
        c.axial_deadzone = 0.2;
        // Mostly-right push with slight y: y snaps to zero.
        let v = stage2_deadzone(&c, Vec2::new(0.9, 0.1));
        assert!(v.y == 0.0);
        assert!(v.x > 0.0);
        // Radial inner dead centre still dead.
        assert_vec(stage2_deadzone(&c, Vec2::new(0.05, 0.05)), 0.0, 0.0);
        // Full right → circle gives 1.0 → axial snap keeps 1.0.
        assert_vec(stage2_deadzone(&c, Vec2::new(1.0, 0.0)), 1.0, 0.0);
        // Formula check.
        let (ux, uy) = circle_deadzone(0.6, 0.5, 0.1, 1.0, DeadzoneRescale::Scaled);
        let v = stage2_deadzone(&c, Vec2::new(0.6, 0.5));
        assert_vec(v, (ux - 0.2) / 0.8, (uy - 0.2) / 0.8);
    }

    #[test]
    fn deadzone_diamond_ellipse_superellipse_and_clipped() {
        // Diamond L1: (0.12, 0.12) has |x|+|y| = 0.24 > 0.2, while (0.09, 0.09) -> 0.18 <= 0.2.
        let mut c = bare();
        c.inner_shape = InnerShape::Diamond;
        c.inner_deadzone = 0.2;
        assert_vec(stage2_deadzone(&c, Vec2::new(0.09, 0.09)), 0.0, 0.0);
        assert!(stage2_deadzone(&c, Vec2::new(0.12, 0.12)).len() > 0.0);

        // Ellipse: X deadzone 0.1, Y deadzone 0.3
        c.inner_shape = InnerShape::Ellipse;
        c.inner_deadzone = 0.1;
        c.inner_deadzone_y = Some(0.3);
        assert_vec(stage2_deadzone(&c, Vec2::new(0.0, 0.25)), 0.0, 0.0);
        assert!(stage2_deadzone(&c, Vec2::new(0.2, 0.0)).x > 0.0);

        // Superellipse p=0.5 (star) is smaller on diagonals than circle
        c.inner_shape = InnerShape::Superellipse;
        c.inner_deadzone = 0.2;
        c.inner_deadzone_y = None;
        c.inner_exponent = 0.5;
        assert!(stage2_deadzone(&c, Vec2::new(0.08, 0.08)).len() > 0.0);

        // Clipped rescale keeps raw slope outside deadzone
        let mut clip = bare();
        clip.inner_shape = InnerShape::Circle;
        clip.inner_deadzone = 0.2;
        clip.outer_deadzone = 1.0;
        clip.deadzone_rescale = DeadzoneRescale::Clipped;
        assert_vec(stage2_deadzone(&clip, Vec2::new(0.5, 0.0)), 0.5, 0.0);
    }

    #[test]
    fn angle_snap_cardinal_and_diagonal() {
        let p = Vec2::new(0.996, 0.087); // ~5° off +X
        let snapped = apply_angle_snap(p, 8.0, 0.0);
        assert!(snapped.y == 0.0 && close(snapped.x, p.len()));
        let diag = Vec2::new(0.75, 0.66); // ~41.3°
        let dsnap = apply_angle_snap(diag, 0.0, 6.0);
        assert!(close(dsnap.x, dsnap.y) && close(dsnap.len(), diag.len()));
    }

    #[test]
    fn outer_diamond_superellipse_and_octagon() {
        let d = std::f64::consts::FRAC_1_SQRT_2;
        let (dx, dy) = outer_superellipse(d, d, 1.0);
        assert!(close(dx.abs() + dy.abs(), 1.0));
        let (sx, sy) = outer_superellipse(d, d, 4.0);
        assert!(sx > d && sx < 1.0 && close(sx, sy));
        let (ox, oy) = outer_octagon(d, d);
        assert!(close(ox, d) && close(oy, d));
        let mid = 22.5f64.to_radians();
        let (mx, my) = outer_octagon(mid.cos(), mid.sin());
        assert!(close(mx.hypot(my), (22.5f64.to_radians()).cos()));
    }

    #[test]
    fn deadzone_param_clamping() {
        let mut c = bare();
        c.inner_deadzone = 2.0;
        c.outer_deadzone = 0.1;
        let p = DeadzoneParams::from_config(&c);
        assert!(close(p.d_in, 0.95));
        assert!(close(p.d_out, 0.96));
        assert!(close(p.d_in_y, 0.95));
    }

    // ---------- Stage 3 ----------

    #[test]
    fn curve_radial_vs_per_axis() {
        let mut c = bare();
        c.response_curve = ResponseCurve::Wide;
        let curve = CurveFn::new(c.response_curve, 1.0, &[]);
        // Radial: direction preserved, magnitude r².
        let v = stage3_curve(&c, &curve, Vec2::new(0.3, 0.4));
        assert!(close(v.len(), 0.25));
        assert!(close(v.x / v.y, 0.75));
        // Per-axis when inner shape is cross.
        c.inner_shape = InnerShape::Cross;
        let v = stage3_curve(&c, &curve, Vec2::new(-0.5, 0.4));
        assert_vec(v, -0.25, 0.16);
    }

    #[test]
    fn curve_radial_caps_magnitude_at_one() {
        let c = StickConfig { inner_shape: InnerShape::None, ..bare() };
        let curve = CurveFn::new(ResponseCurve::Linear, 1.0, &[]);
        let v = stage3_curve(&c, &curve, Vec2::new(1.0, 1.0));
        assert!(close(v.len(), 1.0));
    }

    // ---------- Stage 4 ----------

    #[test]
    fn outer_circle_and_cross() {
        let mut c = bare();
        let d = std::f64::consts::FRAC_1_SQRT_2;
        assert_vec(stage4_outer(&c, Vec2::new(1.0, 1.0)), d, d);
        assert_vec(stage4_outer(&c, Vec2::new(0.3, 0.3)), 0.3, 0.3);
        c.outer_shape = OuterShape::Cross;
        assert_vec(stage4_outer(&c, Vec2::new(1.4, -0.3)), 1.0, -0.3);
    }

    #[test]
    fn fg_squircle_exact_corners() {
        let d = std::f64::consts::FRAC_1_SQRT_2;
        let (x, y) = square_fernandez_guasti(d, d, 1.0);
        assert!((x - 1.0).abs() < TOL && (y - 1.0).abs() < TOL, "({x}, {y})");
        let (x, y) = square_fernandez_guasti(-d, d, 1.0);
        assert!((x + 1.0).abs() < TOL && (y - 1.0).abs() < TOL);
        let (x, y) = square_fernandez_guasti(-d, -d, 1.0);
        assert!((x + 1.0).abs() < TOL && (y + 1.0).abs() < TOL);
        // Out-of-disk input is clamped first, so (1, 1) also maps to the corner.
        let (x, y) = square_fernandez_guasti(1.0, 1.0, 1.0);
        assert!((x - 1.0).abs() < TOL && (y - 1.0).abs() < TOL);
    }

    #[test]
    fn fg_squircle_preserves_cardinals_and_unit_disk_maps_to_square_boundary() {
        for &(u, v) in &[(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)] {
            let (x, y) = square_fernandez_guasti(u, v, 1.0);
            assert!((x - u).abs() < TOL && (y - v).abs() < TOL);
        }
        // Every point on the unit circle maps onto the unit square boundary.
        for i in 0..360 {
            let a = (i as f64).to_radians();
            let (x, y) = square_fernandez_guasti(a.cos(), a.sin(), 1.0);
            let m = x.abs().max(y.abs());
            assert!((m - 1.0).abs() < 1e-6, "angle {i}: max={m}");
        }
    }

    #[test]
    fn fg_squircle_smooth_near_center() {
        // Near the centre the mapping is ~identity (k → 1), no discontinuity.
        for &(u, v) in &[(0.01, 0.01), (0.001, -0.002), (0.02, 0.0)] {
            let (x, y) = square_fernandez_guasti(u, v, 1.0);
            assert!((x - u).abs() < 1e-3 * u.abs().max(v.abs()) + 1e-12);
            assert!((y - v).abs() < 1e-3 * u.abs().max(v.abs()) + 1e-12);
        }
        assert_eq!(square_fernandez_guasti(0.0, 0.0, 1.0), (0.0, 0.0));
        // Radial monotonicity along the diagonal, and no jumps away from the
        // rim corner (where the √ in the contract formula is steep by design).
        let mut prev = 0.0;
        for i in 1..=1000 {
            let t = i as f64 / 1000.0 * std::f64::consts::FRAC_1_SQRT_2;
            let (x, _) = square_fernandez_guasti(t, t, 1.0);
            assert!(x > prev, "non-monotone at {t}");
            if i <= 950 {
                assert!(x - prev < 0.01, "jump at {t}");
            }
            prev = x;
        }
        assert!((prev - 1.0).abs() < 1e-9);
    }

    #[test]
    fn fg_stable_form_matches_contract_formula() {
        // Away from the corner the stable rewrite equals the literal formula.
        for &(u, v, s) in &[(0.3, 0.2, 1.0), (0.5, -0.6, 0.7), (-0.1, 0.05, 0.3), (0.9, 0.1, 1.0)] {
            let r2: f64 = u * u + v * v;
            let disc = (1.0 - (4.0 * s * s * u * u * v * v) / r2).max(0.0);
            let k = (2.0 / (1.0 + disc.sqrt())).sqrt();
            let (x, y) = square_fernandez_guasti(u, v, s);
            assert!((x - u * k).abs() < 1e-12 && (y - v * k).abs() < 1e-12);
        }
    }

    #[test]
    fn fg_squareness_zero_is_identity_and_partial_is_between() {
        let d = std::f64::consts::FRAC_1_SQRT_2;
        assert_eq!(square_fernandez_guasti(d * 0.5, d * 0.5, 0.0), (d * 0.5, d * 0.5));
        let (x, _) = square_fernandez_guasti(d, d, 0.5);
        assert!(x > d && x < 1.0);
    }

    #[test]
    fn radial_stretch_corners_and_identity() {
        let d = std::f64::consts::FRAC_1_SQRT_2;
        let (x, y) = square_radial_stretch(d, d, 1.0);
        assert!(close(x, 1.0) && close(y, 1.0));
        let (x, y) = square_radial_stretch(0.5, 0.0, 1.0);
        assert!(close(x, 0.5) && close(y, 0.0));
        let (x, y) = square_radial_stretch(0.3, 0.2, 0.0);
        assert!(close(x, 0.3) && close(y, 0.2));
        // Half squareness on the diagonal: stretch = 1 + 0.5*(√2 - 1).
        let (x, _) = square_radial_stretch(0.5, 0.5, 0.5);
        assert!(close(x, 0.5 * (1.0 + 0.5 * (SQRT_2 - 1.0))));
        assert_eq!(square_radial_stretch(0.0, 0.0, 1.0), (0.0, 0.0));
    }

    #[test]
    fn elliptical_grid_corners_cardinals_center() {
        let d = std::f64::consts::FRAC_1_SQRT_2;
        let (x, y) = square_elliptical_grid(d, d, 1.0);
        assert!((x - 1.0).abs() < 1e-6 && (y - 1.0).abs() < 1e-6, "({x},{y})");
        let (x, y) = square_elliptical_grid(1.0, 0.0, 1.0);
        assert!(close(x, 1.0) && close(y, 0.0));
        let (x, y) = square_elliptical_grid(0.0, 0.0, 1.0);
        assert!(close(x, 0.0) && close(y, 0.0));
        let (x, y) = square_elliptical_grid(-d, d, 1.0);
        assert!((x + 1.0).abs() < 1e-6 && (y - 1.0).abs() < 1e-6);
        // s = 0 is identity.
        let (x, y) = square_elliptical_grid(0.3, -0.4, 0.0);
        assert!(close(x, 0.3) && close(y, -0.4));
        // Unit circle maps onto the square boundary.
        for i in 0..360 {
            let a = (i as f64).to_radians();
            let (x, y) = square_elliptical_grid(a.cos(), a.sin(), 1.0);
            assert!((x.abs().max(y.abs()) - 1.0).abs() < 1e-6, "angle {i}");
        }
    }

    // ---------- Stage 5 ----------

    #[test]
    fn anti_deadzone_cross() {
        let mut c = bare();
        c.anti_deadzone = 0.2;
        c.anti_deadzone_shape = AntiDeadzoneShape::Cross;
        c.anti_deadzone_buffer = 0.0;
        // Tiny x jumps straight past the game's deadzone; y=0 stays 0.
        let v = stage5_anti_deadzone(&c, Vec2::new(0.01, 0.0));
        assert_vec(v, 0.2 + 0.01 * 0.8, 0.0);
        assert_vec(stage5_anti_deadzone(&c, Vec2::new(-1.0, 1.0)), -1.0, 1.0);
        // With a buffer, small values are suppressed.
        c.anti_deadzone_buffer = 0.05;
        assert_vec(stage5_anti_deadzone(&c, Vec2::new(0.04, -0.5)), 0.0, -(0.2 + (0.45 / 0.95) * 0.8));
    }

    #[test]
    fn anti_deadzone_circle() {
        let mut c = bare();
        c.anti_deadzone = 0.25;
        c.anti_deadzone_shape = AntiDeadzoneShape::Circle;
        c.anti_deadzone_buffer = 0.1;
        assert_vec(stage5_anti_deadzone(&c, Vec2::new(0.05, 0.05)), 0.0, 0.0);
        let v = stage5_anti_deadzone(&c, Vec2::new(0.3, 0.4)); // r=0.5
        let r_new = 0.25 + ((0.5 - 0.1) / 0.9) * 0.75;
        assert!(close(v.len(), r_new));
        assert!(close(v.x / v.y, 0.75));
        // Zero anti-deadzone is a no-op.
        c.anti_deadzone = 0.0;
        assert_vec(stage5_anti_deadzone(&c, Vec2::new(0.05, 0.05)), 0.05, 0.05);
    }

    // ---------- Stage 6 / 7 ----------

    #[test]
    fn scaling_and_clamp() {
        let mut c = bare();
        c.horizontal_scale = 1.5;
        c.vertical_scale = 0.5;
        assert_vec(stage6_scale(&c, Vec2::new(0.8, 0.8)), 1.0, 0.4);
    }

    #[test]
    fn outer_ring() {
        let mut c = bare();
        c.outer_ring.radius = 0.9;
        assert!(!stage7_outer_ring(&c, 1.0));
        c.outer_ring.enabled = true;
        assert!(stage7_outer_ring(&c, 0.95));
        assert!(stage7_outer_ring(&c, 0.9));
        assert!(!stage7_outer_ring(&c, 0.5));
        c.outer_ring.invert = true;
        assert!(stage7_outer_ring(&c, 0.5));
        assert!(!stage7_outer_ring(&c, 0.95));
    }

    // ---------- Full pipeline ----------

    #[test]
    fn full_pipeline_center_is_zero_for_all_shapes() {
        for inner in [InnerShape::None, InnerShape::Circle, InnerShape::Cross, InnerShape::Square, InnerShape::Hybrid] {
            for outer in [OuterShape::Circle, OuterShape::Square, OuterShape::Cross] {
                for alg in [SquareAlgorithm::RadialStretch, SquareAlgorithm::FernandezGuasti, SquareAlgorithm::EllipticalGrid] {
                    let c = StickConfig {
                        inner_shape: inner,
                        outer_shape: outer,
                        square_algorithm: alg,
                        anti_deadzone: 0.2,
                        ..StickConfig::default()
                    };
                    let out = process_stick(&c, Vec2::ZERO);
                    assert_eq!(out.output, Vec2::ZERO, "{inner:?}/{outer:?}/{alg:?}");
                }
            }
        }
    }

    #[test]
    fn full_pipeline_output_is_always_bounded() {
        let c = StickConfig {
            inner_shape: InnerShape::None,
            outer_deadzone: 0.5,
            outer_shape: OuterShape::Square,
            square_algorithm: SquareAlgorithm::RadialStretch,
            anti_deadzone: 0.5,
            horizontal_scale: 3.0,
            vertical_scale: 3.0,
            ..StickConfig::default()
        };
        for i in -20..=20 {
            for j in -20..=20 {
                let out = process_stick(&c, Vec2::new(i as f64 / 10.0, j as f64 / 10.0));
                assert!(out.output.x.abs() <= 1.0 && out.output.y.abs() <= 1.0);
                assert!(out.output.x.is_finite() && out.output.y.is_finite());
            }
        }
        let out = process_stick(&c, Vec2::new(f64::NAN, f64::INFINITY));
        assert!(out.output.x.is_finite() && out.output.y.is_finite());
    }

    #[test]
    fn full_pipeline_square_outer_diagonal_reaches_corner() {
        // The headline Steam-clone behaviour: full diagonal deflection → (1, 1).
        let c = StickConfig {
            inner_shape: InnerShape::Circle,
            inner_deadzone: 0.05,
            outer_deadzone: 0.96,
            outer_shape: OuterShape::Square,
            squareness: 1.0,
            square_algorithm: SquareAlgorithm::FernandezGuasti,
            ..StickConfig::default()
        };
        let d = std::f64::consts::FRAC_1_SQRT_2;
        let out = process_stick(&c, Vec2::new(d, d));
        assert!(close(out.output.x, 1.0) && close(out.output.y, 1.0), "{:?}", out.output);
        assert!(close(out.calibrated_radius, 1.0));
    }

    #[test]
    fn contract_telemetry_example_shape() {
        // Contract example: raw (0.5, 0.5) on a circle-outer default → (≈0.71·k, …) diagonal.
        let c = StickConfig { inner_deadzone: 0.0, outer_deadzone: 1.0, ..StickConfig::default() };
        let out = process_stick(&c, Vec2::new(0.5, 0.5));
        assert!(close(out.output.x, 0.5) && close(out.output.y, 0.5));
        assert_eq!(out.raw, Vec2::new(0.5, 0.5));
    }
}
