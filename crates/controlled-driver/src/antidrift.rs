//! Software stick-drift mitigation: a stateful, time-based filter that runs on
//! the raw stick position *before* the profile pipeline.
//!
//! It is a property of the worn controller rather than of a game profile, so it
//! is configured once per physical stick and survives profile switches.
//!
//! Stages, in order (each is off when its parameter is zero):
//!
//! 1. **Spike filter** — a sudden jump must persist before it is believed.
//! 2. **Re-centring** — the rest position is remapped to zero, keeping full
//!    range. With `auto_center` it is re-learned whenever the stick sits still.
//! 3. **Smoothing** — low-pass for small wiggles; large moves pass untouched.
//! 4. **Hold** — the output only moves once the input moved far enough.
//! 5. **Rest lock** — output is pinned to centre until the stick is really
//!    pushed, with hysteresis so noise at the edge cannot flicker it.

use std::time::{Duration, Instant};

use controlled_math::Vec2;
use serde::{Deserialize, Serialize};

/// A jump larger than this between samples is a spike candidate.
const SPIKE_JUMP: f64 = 0.18;
/// After a jump is confirmed, the rest of the movement passes unfiltered.
const SPIKE_PASS: Duration = Duration::from_millis(40);
/// How long the stick must sit still before its position is learned as centre.
const LEARN_AFTER: Duration = Duration::from_millis(750);
/// Time constant for moving the learned centre.
const LEARN_TAU: f64 = 0.2;
/// How long the stick must stay near centre before the rest lock re-engages.
const SLEEP_AFTER: Duration = Duration::from_millis(100);
/// Rest lock re-engages below this fraction of the wake radius.
const SLEEP_RATIO: f64 = 0.8;
/// Positions beyond this radius are never held back by the hold stage.
const FULL_DEFLECTION: f64 = 0.97;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriftLevel {
    #[default]
    Off,
    Light,
    Medium,
    Strong,
    Maximum,
    Custom,
}

/// Anti-drift settings for one stick. Distances are in stick units (`1.0` = full).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AntiDriftStick {
    /// Which preset the values came from (display only).
    pub level: DriftLevel,
    pub auto_center: bool,
    /// Largest offset auto re-centring may absorb.
    pub max_correction: f64,
    /// A sudden jump is ignored unless it lasts this long.
    pub spike_filter_ms: f64,
    /// Low-pass time constant for small wiggles.
    pub smoothing_ms: f64,
    /// Wiggles up to this size are smoothed; 1.5 times this passes untouched.
    pub jitter_band: f64,
    pub hold_threshold: f64,
    /// The stick must pass this radius to wake from rest.
    pub rest_radius: f64,
    /// Measured rest position from the drift test (`0, 0` = none).
    pub center_x: f64,
    pub center_y: f64,
}

impl AntiDriftStick {
    pub fn preset(level: DriftLevel) -> Self {
        let make = |max_correction, spike_filter_ms, smoothing_ms, jitter_band, hold_threshold, rest_radius| Self {
            level,
            auto_center: true,
            max_correction,
            spike_filter_ms,
            smoothing_ms,
            jitter_band,
            hold_threshold,
            rest_radius,
            center_x: 0.0,
            center_y: 0.0,
        };
        match level {
            DriftLevel::Off => Self::default(),
            DriftLevel::Light => make(0.06, 0.0, 18.0, 0.03, 0.007, 0.0),
            DriftLevel::Medium => make(0.09, 0.0, 24.0, 0.05, 0.013, 0.10),
            DriftLevel::Strong => make(0.13, 9.0, 35.0, 0.08, 0.015, 0.16),
            DriftLevel::Maximum => make(0.20, 12.0, 70.0, 0.12, 0.03, 0.24),
            DriftLevel::Custom => Self { level, ..Self::preset(DriftLevel::Medium) },
        }
    }

    pub fn sanitized(mut self) -> Self {
        let c = |v: f64, max: f64| if v.is_finite() { v.clamp(0.0, max) } else { 0.0 };
        let s = |v: f64| if v.is_finite() { v.clamp(-0.5, 0.5) } else { 0.0 };
        self.max_correction = c(self.max_correction, 0.35);
        self.spike_filter_ms = c(self.spike_filter_ms, 30.0);
        self.smoothing_ms = c(self.smoothing_ms, 150.0);
        self.jitter_band = c(self.jitter_band, 0.25);
        self.hold_threshold = c(self.hold_threshold, 0.08);
        self.rest_radius = c(self.rest_radius, 0.5);
        self.center_x = s(self.center_x);
        self.center_y = s(self.center_y);
        self
    }

    pub fn is_active(&self) -> bool {
        (self.auto_center && self.max_correction > 0.0)
            || self.spike_filter_ms > 0.0
            || (self.smoothing_ms > 0.0 && self.jitter_band > 0.0)
            || self.hold_threshold > 0.0
            || self.rest_radius > 0.0
            || self.center_x != 0.0
            || self.center_y != 0.0
    }
}

/// Anti-drift settings for both sticks.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AntiDriftConfig {
    pub left: AntiDriftStick,
    pub right: AntiDriftStick,
}

impl AntiDriftConfig {
    pub fn sanitized(self) -> Self {
        Self { left: self.left.sanitized(), right: self.right.sanitized() }
    }

    /// For input sources other than the controller that was measured.
    pub fn without_measured_center(mut self) -> Self {
        for stick in [&mut self.left, &mut self.right] {
            (stick.center_x, stick.center_y) = (0.0, 0.0);
        }
        self
    }
}

fn dist(a: Vec2, b: Vec2) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

/// Remap one axis so `from` lands on `to` while `-1` and `1` stay put.
fn remap(v: f64, from: f64, to: f64) -> f64 {
    let (end, span) = if v >= from { (1.0, 1.0 - from) } else { (-1.0, -1.0 - from) };
    if span.abs() < 1e-6 {
        return v;
    }
    (to + (v - from) / span * (end - to)).clamp(-1.0, 1.0)
}

/// Count consecutive changes in one direction, ignoring repeated engine
/// ticks between reports. A sustained turn should not trail the slow filter.
#[derive(Debug, Clone, Default)]
struct Motion {
    last: f64,
    previous_delta: f64,
    steps: u8,
    idle: f64,
}

impl Motion {
    fn tracking(&mut self, input: f64, dt: f64) -> bool {
        self.idle += dt;
        if self.idle > 0.016 {
            self.steps = 0;
        }
        let delta = input - self.last;
        if delta.abs() >= 0.0005 {
            // Require similar steps so a noisy rebound after a flick doesn't
            // look like a ramp. Quantized sticks often alternate 1 and 2 counts.
            let consistent = delta * self.previous_delta > 0.0
                && delta.abs() <= 2.1 * self.previous_delta.abs()
                && self.previous_delta.abs() <= 2.1 * delta.abs();
            self.steps = if consistent { self.steps.saturating_add(1) } else { 1 };
            self.previous_delta = delta;
            self.last = input;
            self.idle = 0.0;
        }
        self.steps >= 4
    }
}

/// Filter state for one stick.
#[derive(Debug, Clone, Default)]
pub struct DriftFilter {
    last: Option<Instant>,
    accepted: Vec2,
    jump_since: Option<Instant>,
    pass_until: Option<Instant>,
    /// Learned rest position in raw coordinates.
    learned: Option<Vec2>,
    anchor: Vec2,
    still_since: Option<Instant>,
    average: Vec2,
    motion: [Motion; 2],
    smoothed: Vec2,
    held: Vec2,
    awake: bool,
    quiet_since: Option<Instant>,
}

impl DriftFilter {
    /// Feed the current raw position. Call this every engine tick, also without
    /// new input, because every stage is time based.
    ///
    /// `target` is the position the rest point should end up at: the profile's
    /// calibration centre, which the next stage subtracts again.
    pub fn update(&mut self, cfg: &AntiDriftStick, raw: Vec2, target: Vec2, now: Instant) -> Vec2 {
        if !cfg.is_active() {
            *self = Self::default();
            return raw;
        }
        let Some(last) = self.last.replace(now) else {
            self.accepted = raw;
            self.anchor = raw;
            self.smoothed = target;
            self.held = target;
            return self.run(cfg, raw, target, now, 0.001);
        };
        let dt = now.saturating_duration_since(last).as_secs_f64().min(0.1);
        self.run(cfg, raw, target, now, dt)
    }

    fn run(&mut self, cfg: &AntiDriftStick, raw: Vec2, target: Vec2, now: Instant, dt: f64) -> Vec2 {
        let p = self.despike(cfg, raw, now);
        let home = if cfg.center_x != 0.0 || cfg.center_y != 0.0 {
            Vec2::new(cfg.center_x, cfg.center_y)
        } else {
            target
        };
        let center = self.recentre(cfg, p, home, now, dt);
        let p = Vec2::new(remap(p.x, center.x, target.x), remap(p.y, center.y, target.y));
        let tracking = if cfg.smoothing_ms > 0.0 && cfg.jitter_band > 0.0 {
            [self.motion[0].tracking(p.x, dt), self.motion[1].tracking(p.y, dt)]
        } else {
            [false; 2]
        };
        let p = self.smooth(cfg, p, dt, tracking);
        let p = self.hold(cfg, p, target, tracking);
        self.rest_lock(cfg, p, target, now)
    }

    fn despike(&mut self, cfg: &AntiDriftStick, raw: Vec2, now: Instant) -> Vec2 {
        let confirm = Duration::from_secs_f64(cfg.spike_filter_ms / 1000.0);
        let passing = self.pass_until.is_some_and(|t| now < t);
        if confirm.is_zero() || passing || dist(raw, self.accepted) <= SPIKE_JUMP {
            self.accepted = raw;
            self.jump_since = None;
        } else if now.saturating_duration_since(*self.jump_since.get_or_insert(now)) >= confirm {
            self.accepted = raw;
            self.jump_since = None;
            self.pass_until = Some(now + SPIKE_PASS);
        }
        self.accepted
    }

    fn recentre(&mut self, cfg: &AntiDriftStick, p: Vec2, home: Vec2, now: Instant, dt: f64) -> Vec2 {
        if !cfg.auto_center || cfg.max_correction <= 0.0 {
            self.learned = None;
            return home;
        }
        let mut center = self.learned.unwrap_or(home);
        // Settings may have changed since the centre was learned.
        if dist(center, home) > cfg.max_correction {
            center = home;
        }
        let tolerance = cfg.jitter_band.max(0.03);
        if dist(p, self.anchor) > tolerance || dist(p, home) > cfg.max_correction {
            self.anchor = p;
            self.average = p;
            self.still_since = None;
        } else {
            let since = *self.still_since.get_or_insert(now);
            let a = 1.0 - (-dt / LEARN_TAU).exp();
            self.average.x += (p.x - self.average.x) * a;
            self.average.y += (p.y - self.average.y) * a;
            if now.saturating_duration_since(since) >= LEARN_AFTER && dist(center, self.average) > 1e-4 {
                center.x += (self.average.x - center.x) * a;
                center.y += (self.average.y - center.y) * a;
            }
        }
        self.learned = Some(center);
        center
    }

    fn smooth(&mut self, cfg: &AntiDriftStick, p: Vec2, dt: f64, tracking: [bool; 2]) -> Vec2 {
        let band = cfg.jitter_band;
        if cfg.smoothing_ms <= 0.0 || band <= 0.0 || p == self.smoothed {
            self.smoothed = p;
            return p;
        }
        // Keep vertical noise or movement from unlocking horizontal steering.
        // Blend to direct tracking over half a band.
        let slow = 1.0 - (-dt * 1000.0 / cfg.smoothing_ms).exp();
        let axis = |prev: f64, input: f64, moving: bool| {
            let gap = (input - prev).abs();
            if moving || gap >= 1.5 * band || gap < 1e-6 || input.abs() >= 1.0 {
                return input;
            }
            let follow = ((gap - band) / (0.5 * band)).max(0.0);
            prev + (input - prev) * (slow + (1.0 - slow) * follow)
        };
        self.smoothed = Vec2::new(axis(self.smoothed.x, p.x, tracking[0]), axis(self.smoothed.y, p.y, tracking[1]));
        self.smoothed
    }

    fn hold(&mut self, cfg: &AntiDriftStick, p: Vec2, target: Vec2, tracking: [bool; 2]) -> Vec2 {
        let h = cfg.hold_threshold;
        let axis = |held: f64, v: f64, center: f64, moving: bool| {
            if moving || h <= 0.0 || (v - held).abs() > 2.0 * h || (v - center).abs() <= h || v.abs() >= FULL_DEFLECTION {
                v
            } else {
                // Move only the excess past the hold band so crossing the
                // threshold does not cause a full threshold-sized jump.
                held.clamp(v - h, v + h)
            }
        };
        self.held =
            Vec2::new(axis(self.held.x, p.x, target.x, tracking[0]), axis(self.held.y, p.y, target.y, tracking[1]));
        self.held
    }

    fn rest_lock(&mut self, cfg: &AntiDriftStick, p: Vec2, target: Vec2, now: Instant) -> Vec2 {
        if cfg.rest_radius <= 0.0 {
            return p;
        }
        let r = dist(p, target);
        if !self.awake {
            self.awake = r >= cfg.rest_radius;
            self.quiet_since = None;
        } else if r >= cfg.rest_radius * SLEEP_RATIO {
            self.quiet_since = None;
        } else if now.saturating_duration_since(*self.quiet_since.get_or_insert(now)) >= SLEEP_AFTER {
            self.awake = false;
        }
        if self.awake {
            p
        } else {
            target
        }
    }
}

// ---------------------------------------------------------------------------
// Drift test
// ---------------------------------------------------------------------------

/// Beyond this the stick is being pushed, not resting.
const PUSHED: f64 = 0.4;
/// Samples ignored after a push while the stick springs back.
const SETTLE: Duration = Duration::from_millis(200);
/// Least resting time needed for a usable result.
const MIN_RESTING: usize = 150;

/// What the drift test found for one stick.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DriftMeasurement {
    /// Average rest position.
    pub center: Vec2,
    /// Distance of that average from true centre.
    pub offset: f64,
    /// How far resting samples stray from the average (99th percentile).
    pub jitter: f64,
    /// Furthest the resting stick read from true centre (99th percentile):
    /// the plain deadzone that would be needed without any filtering.
    pub reach: f64,
    /// Settings tuned to these numbers.
    pub recommended: AntiDriftStick,
}

fn percentile(mut values: Vec<f64>, q: f64) -> f64 {
    values.sort_by(f64::total_cmp);
    values.get(((values.len().saturating_sub(1)) as f64 * q).round() as usize).copied().unwrap_or(0.0)
}

/// Analyse timestamped raw positions (time since the test began). `None` when
/// the stick was not released for long enough.
pub fn analyze_drift(samples: &[(Duration, Vec2)]) -> Option<DriftMeasurement> {
    let mut pushed_at = None;
    let resting: Vec<Vec2> = samples
        .iter()
        .filter(|(t, p)| {
            if p.len() >= PUSHED {
                pushed_at = Some(*t);
                return false;
            }
            pushed_at.is_none_or(|at| t.saturating_sub(at) >= SETTLE)
        })
        .map(|&(_, p)| p)
        .collect();
    if resting.len() < MIN_RESTING {
        return None;
    }
    let n = resting.len() as f64;
    let center = Vec2::new(resting.iter().map(|p| p.x).sum::<f64>() / n, resting.iter().map(|p| p.y).sum::<f64>() / n);
    let offset = center.len();
    let jitter = percentile(resting.iter().map(|&p| dist(p, center)).collect(), 0.99);
    let reach = percentile(resting.iter().map(|p| p.len()).collect(), 0.99);
    let spikes = resting.windows(2).any(|w| dist(w[0], w[1]) > SPIKE_JUMP);
    // An 8-bit stick reads about 0.4 % off centre even when perfect.
    let correct = offset > 0.012;
    let recommended = AntiDriftStick {
        level: DriftLevel::Custom,
        auto_center: true,
        max_correction: (offset + jitter).clamp(0.06, 0.2),
        spike_filter_ms: if spikes { 12.0 } else { 0.0 },
        smoothing_ms: match jitter {
            j if j < 0.01 => 8.0,
            j if j < 0.03 => 20.0,
            j if j < 0.06 => 40.0,
            _ => 70.0,
        },
        jitter_band: (jitter * 1.5).clamp(0.03, 0.15),
        hold_threshold: (jitter * 0.4).clamp(0.005, 0.03),
        rest_radius: (jitter * 1.5 + 0.04).clamp(0.06, 0.35),
        center_x: if correct { center.x } else { 0.0 },
        center_y: if correct { center.y } else { 0.0 },
    }
    .sanitized();
    Some(DriftMeasurement { center, offset, jitter, reach, recommended })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZERO: Vec2 = Vec2::ZERO;

    /// Run `input(ms)` through a filter at 1 kHz and collect the outputs.
    fn run(cfg: AntiDriftStick, ms: u64, input: impl Fn(u64) -> Vec2) -> Vec<Vec2> {
        let mut f = DriftFilter::default();
        let start = Instant::now();
        (0..ms).map(|t| f.update(&cfg, input(t), ZERO, start + Duration::from_millis(t))).collect()
    }

    fn only(f: impl FnOnce(&mut AntiDriftStick)) -> AntiDriftStick {
        let mut c = AntiDriftStick::default();
        f(&mut c);
        c
    }

    /// Deterministic noise in `[-1, 1]`, a new value every 4 ms report.
    fn noise(t: u64) -> f64 {
        let n = (t / 4).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40;
        n as f64 / (1u64 << 23) as f64 - 1.0
    }

    #[test]
    fn random_noise_does_not_pull_a_long_hold_off_target() {
        let cfg = AntiDriftStick::preset(DriftLevel::Light);
        for period in [1, 4, 8] {
            let mut seed = 127357u32;
            let mut noise = || {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                seed as f64 / u32::MAX as f64 * 2.0 - 1.0
            };
            let mut filter = DriftFilter::default();
            let start = Instant::now();
            let mut input = ZERO;
            let mut squared_error = 0.0;
            for t in 0..60200 {
                if t % period == 0 {
                    input = Vec2::new(0.30 + 0.025 * noise(), 0.02 * noise());
                }
                let out = filter.update(&cfg, input, ZERO, start + Duration::from_millis(t));
                if t >= 200 {
                    squared_error += (out.x - 0.30).powi(2);
                }
            }
            let rms = (squared_error / 60000.0).sqrt();
            assert!(rms < if period == 1 { 0.0035 } else { 0.005 }, "{period} ms reports: {rms}");
        }
    }

    #[test]
    fn vertical_movement_cannot_unlock_horizontal_steering() {
        let cfg = AntiDriftStick::preset(DriftLevel::Light);
        let out = run(cfg, 100, |t| {
            if t < 50 { Vec2::new(0.3, 0.0) } else { Vec2::new(0.305, 1.0) }
        });
        assert_eq!(out[99], Vec2::new(0.3, 1.0));
    }

    #[test]
    fn gradual_steering_tracks_each_report_after_four_changes() {
        let cfg = AntiDriftStick::preset(DriftLevel::Light);
        for period in [1, 4, 8] {
            let x = |t: u64| 0.30 + (t.saturating_sub(50) / period) as f64 * 0.004;
            let out = run(cfg, 120, |t| Vec2::new(x(t), 0.0));
            for t in 50 + 4 * period..120 {
                assert!((out[t as usize].x - x(t)).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn light_stabilizes_partial_steering_and_tracks_corrections() {
        let cfg = AntiDriftStick::preset(DriftLevel::Light);
        for period in [1, 4, 8] {
            let out = run(cfg, 1200, |t| {
                let t = t / period * 4;
                Vec2::new(0.30 + 0.025 * noise(t), 0.02 * noise(t + 333))
            });
            let held = &out[200..];
            let min = held.iter().map(|p| p.x).fold(1.0, f64::min);
            let max = held.iter().map(|p| p.x).fold(-1.0, f64::max);
            let mean = held.iter().map(|p| p.x).sum::<f64>() / held.len() as f64;
            assert!((mean - 0.30).abs() < 0.01);
            assert!(max - min < 0.005, "{period} ms reports: {min}..{max}");
        }
        let out = run(cfg, 150, |t| {
            Vec2::new(
                match t {
                    0..=99 => 0.30,
                    100..=119 => 0.35,
                    120..=129 => -0.30,
                    _ => 0.0,
                },
                0.0,
            )
        });
        assert!((out[104].x - 0.35).abs() < 0.01);
        assert_eq!(out[120].x, -0.30);
        assert_eq!(out[130], ZERO);
    }

    #[test]
    fn off_is_a_pass_through() {
        let out = run(AntiDriftStick::default(), 50, |t| Vec2::new(noise(t), noise(t + 7)));
        assert!(out.iter().enumerate().all(|(t, p)| *p == Vec2::new(noise(t as u64), noise(t as u64 + 7))));
    }

    #[test]
    fn every_level_silences_a_jittery_drifting_stick_it_is_rated_for() {
        for (level, drift, jitter) in
            [(DriftLevel::Medium, 0.05, 0.025), (DriftLevel::Strong, 0.09, 0.04), (DriftLevel::Maximum, 0.14, 0.07)]
        {
            let out = run(AntiDriftStick::preset(level), 3000, |t| {
                Vec2::new(drift + jitter * noise(t), jitter * noise(t + 1001))
            });
            let worst = out.iter().map(|p| p.len()).fold(0.0, f64::max);
            assert_eq!(worst, 0.0, "{level:?} leaked {worst}");
        }
    }

    #[test]
    fn full_pushes_still_reach_the_edge_on_every_level() {
        for level in [DriftLevel::Light, DriftLevel::Medium, DriftLevel::Strong, DriftLevel::Maximum] {
            // Learn an offset first, then push each way.
            let out = run(AntiDriftStick::preset(level), 3000, |t| match t {
                0..=1999 => Vec2::new(0.05, -0.04),
                2000..=2499 => Vec2::new(1.0, 0.0),
                _ => Vec2::new(-1.0, 0.0),
            });
            let (right, left) = (out[2030], out[2999]);
            assert!(right.x > 0.999, "{level:?} {right:?}");
            assert!(left.x < -0.999, "{level:?} {left:?}");
        }
    }

    #[test]
    fn spike_filter_drops_blips_and_delays_real_moves_only_briefly() {
        let cfg = only(|c| c.spike_filter_ms = 6.0);
        let out = run(cfg, 100, |t| if (20..24).contains(&t) { Vec2::new(0.8, 0.0) } else { ZERO });
        assert!(out.iter().all(|p| *p == ZERO));
        // A real flick is held back once for the confirm time, then follows.
        let out = run(cfg, 60, |t| Vec2::new(if t < 10 { 0.0 } else { (0.4 + (t - 10) as f64 * 0.04).min(1.0) }, 0.0));
        assert_eq!(out[15].x, 0.0);
        assert!(out[16].x > 0.6);
        assert_eq!(out[59].x, 1.0);
    }

    #[test]
    fn auto_center_learns_a_still_offset_but_not_a_push() {
        let cfg = only(|c| {
            c.auto_center = true;
            c.max_correction = 0.1;
        });
        let out = run(cfg, 2500, |_| Vec2::new(0.07, -0.03));
        assert!(out[500].x > 0.06, "learns only after the stick has been still");
        assert!(out[2499].len() < 0.002, "{:?}", out[2499]);
        let out = run(cfg, 2500, |_| Vec2::new(0.3, 0.0));
        assert_eq!(out[2499].x, 0.3);
    }

    #[test]
    fn measured_center_maps_to_the_profile_calibration_center() {
        let cfg = only(|c| c.center_x = 0.1);
        let target = Vec2::new(0.02, 0.0);
        let mut f = DriftFilter::default();
        let p = f.update(&cfg, Vec2::new(0.1, 0.0), target, Instant::now());
        assert!(dist(p, target) < 1e-12, "{p:?}");
    }

    #[test]
    fn smoothing_calms_wiggle_without_lagging_large_moves() {
        let cfg = only(|c| {
            c.smoothing_ms = 35.0;
            c.jitter_band = 0.08;
        });
        let out = run(cfg, 1000, |t| Vec2::new(0.5 + 0.03 * noise(t), 0.0));
        let spread = out[500..].iter().map(|p| (p.x - 0.5).abs()).fold(0.0, f64::max);
        assert!(spread < 0.015, "{spread}");
        let out = run(cfg, 20, |t| if t < 10 { ZERO } else { Vec2::new(1.0, 0.0) });
        assert_eq!(out[10].x, 1.0);
    }

    #[test]
    fn hold_freezes_small_changes() {
        let cfg = only(|c| c.hold_threshold = 0.02);
        let out = run(cfg, 400, |t| Vec2::new(0.5 + 0.009 * noise(t), 0.0));
        assert!(out.iter().all(|p| *p == out[0]));
    }

    #[test]
    fn rest_lock_wakes_on_a_push_passes_fine_input_then_sleeps() {
        let cfg = only(|c| c.rest_radius = 0.2);
        let x = |t| match t {
            0..=99 => 0.15,
            100..=199 => 0.5,
            200..=249 => 0.05,
            250..=299 => -0.5,
            _ => 0.05,
        };
        let out = run(cfg, 600, |t| Vec2::new(x(t), 0.0));
        assert_eq!(out[99].x, 0.0, "asleep");
        assert_eq!(out[100].x, 0.5, "wakes at once");
        assert_eq!(out[220].x, 0.05, "fine input passes while crossing centre");
        assert_eq!(out[599].x, 0.0, "asleep again");
    }

    #[test]
    fn drift_test_ignores_flicks_and_tunes_to_the_noise() {
        let samples: Vec<_> = (0..2000u64)
            .map(|i| {
                let t = Duration::from_millis(i * 4);
                let p = if (500..600).contains(&i) {
                    Vec2::new(1.0, 0.0)
                } else {
                    Vec2::new(0.08 + 0.03 * noise(i * 4), 0.03 * noise(i * 4 + 999))
                };
                (t, p)
            })
            .collect();
        let m = analyze_drift(&samples).unwrap();
        assert!((m.center.x - 0.08).abs() < 0.01 && m.center.y.abs() < 0.01, "{m:?}");
        assert!(m.jitter > 0.02 && m.jitter < 0.05 && m.reach < 0.13, "{m:?}");
        // The recommendation actually silences the stick it was measured on.
        let out = run(m.recommended, 8000, |t| samples[(t / 4) as usize].1);
        assert!(out[..2000].iter().all(|p| *p == ZERO));
        assert!(out[2100].x > 0.95);
        assert!(analyze_drift(&vec![(Duration::ZERO, Vec2::new(0.9, 0.0)); 500]).is_none());
    }

    #[test]
    fn config_is_sanitized_and_tolerates_missing_fields() {
        let c: AntiDriftConfig = serde_json::from_str(r#"{"left":{"rest_radius":9.0}}"#).unwrap();
        assert_eq!(c.sanitized().left.rest_radius, 0.5);
        assert_eq!(c.right, AntiDriftStick::default());
        assert!(!c.right.is_active());
        for l in [DriftLevel::Light, DriftLevel::Medium, DriftLevel::Strong, DriftLevel::Maximum] {
            let p = AntiDriftStick::preset(l);
            assert_eq!(p.sanitized(), p);
        }
    }
}
