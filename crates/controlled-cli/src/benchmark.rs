//! `controlled benchmark`: stream `/ws/telemetry` for N seconds and summarize
//! delivery rate, engine latency, stick reach and a circularity snapshot.

use std::f64::consts::PI;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

use anyhow::{bail, Context};
use futures_util::StreamExt;
use serde::Deserialize;
use tokio_tungstenite::tungstenite::Message;

use crate::output::Style;

/// Angular sectors for the circularity snapshot (5° each).
pub const SECTORS: usize = 72;
/// Only deflections beyond this radius count toward circularity.
pub const MIN_SECTOR_RADIUS: f64 = 0.3;

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Vec2 {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct StickFrame {
    pub raw: Vec2,
    pub output: Vec2,
}

/// The subset of the telemetry frame (contract §4) the benchmark needs.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct TelemetryFrame {
    #[serde(rename = "type")]
    pub kind: String,
    pub timestamp_ms: u64,
    pub device_id: String,
    pub poll_rate_hz: f64,
    pub latency_us: f64,
    pub left_stick: StickFrame,
    pub right_stick: StickFrame,
}

/// Per-stick reach + sector maxima.
#[derive(Debug, Clone)]
pub struct StickStats {
    pub min: Vec2,
    pub max: Vec2,
    pub max_radius: f64,
    pub raw_max_radius: f64,
    pub sector_max: [f64; SECTORS],
    seen: bool,
}

impl Default for StickStats {
    fn default() -> Self {
        Self {
            min: Vec2::default(),
            max: Vec2::default(),
            max_radius: 0.0,
            raw_max_radius: 0.0,
            sector_max: [0.0; SECTORS],
            seen: false,
        }
    }
}

impl StickStats {
    pub fn push(&mut self, s: &StickFrame) {
        let o = s.output;
        if !self.seen {
            self.min = o;
            self.max = o;
            self.seen = true;
        }
        self.min.x = self.min.x.min(o.x);
        self.min.y = self.min.y.min(o.y);
        self.max.x = self.max.x.max(o.x);
        self.max.y = self.max.y.max(o.y);
        let r = o.x.hypot(o.y);
        self.max_radius = self.max_radius.max(r);
        self.raw_max_radius = self.raw_max_radius.max(s.raw.x.hypot(s.raw.y));
        if r >= MIN_SECTOR_RADIUS {
            let idx = sector_index(o.x, o.y);
            self.sector_max[idx] = self.sector_max[idx].max(r);
        }
    }

    pub fn circularity(&self) -> Circularity {
        let covered: Vec<(usize, f64)> = self
            .sector_max
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, r)| *r >= MIN_SECTOR_RADIUS)
            .collect();
        if covered.is_empty() {
            return Circularity::default();
        }
        let n = covered.len() as f64;
        let mean = covered.iter().map(|(_, r)| r).sum::<f64>() / n;
        let avg_error_pct =
            covered.iter().map(|(_, r)| (r - mean).abs()).sum::<f64>() / n / mean * 100.0;
        let max_error_pct = covered
            .iter()
            .map(|(_, r)| (r - mean).abs())
            .fold(0.0, f64::max)
            / mean
            * 100.0;
        // Cardinal: within ±10° of an axis; diagonal: within ±10° of 45°.
        let (mut card, mut diag) = (Vec::new(), Vec::new());
        for (i, r) in &covered {
            let center = (*i as f64 + 0.5) * 360.0 / SECTORS as f64;
            let off_axis = center % 90.0;
            if off_axis <= 10.0 || off_axis >= 80.0 {
                card.push(*r);
            } else if (off_axis - 45.0).abs() <= 10.0 {
                diag.push(*r);
            }
        }
        let avg = |v: &[f64]| (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64);
        let diagonal_ratio = match (avg(&card), avg(&diag)) {
            (Some(c), Some(d)) if c > 1e-9 => Some(d / c),
            _ => None,
        };
        Circularity {
            covered_sectors: covered.len(),
            coverage_pct: n / SECTORS as f64 * 100.0,
            mean_radius: mean,
            avg_error_pct,
            max_error_pct,
            diagonal_ratio,
        }
    }
}

/// `0` = +x (right), counter-clockwise.
pub fn sector_index(x: f64, y: f64) -> usize {
    let a = y.atan2(x).rem_euclid(2.0 * PI);
    ((a / (2.0 * PI) * SECTORS as f64) as usize).min(SECTORS - 1)
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Circularity {
    pub covered_sectors: usize,
    pub coverage_pct: f64,
    pub mean_radius: f64,
    /// Mean |r − mean| / mean over covered sectors.
    pub avg_error_pct: f64,
    pub max_error_pct: f64,
    /// Diagonal / cardinal max reach: ≈1.00 circular gate, ≈1.41 full square.
    pub diagonal_ratio: Option<f64>,
}

/// Accumulates frames; time is injected for testability.
#[derive(Debug, Clone, Default)]
pub struct BenchStats {
    pub frames: usize,
    pub ignored: usize,
    first_arrival: Option<Duration>,
    last_arrival: Option<Duration>,
    intervals_us: Vec<u64>,
    latencies_us: Vec<f64>,
    poll_rates: Vec<f64>,
    pub device_ids: Vec<String>,
    pub left: StickStats,
    pub right: StickStats,
}

impl BenchStats {
    /// Feed one frame received `arrival` after the benchmark started.
    pub fn push(&mut self, frame: &TelemetryFrame, arrival: Duration) {
        if !frame.kind.is_empty() && frame.kind != "telemetry" {
            self.ignored += 1;
            return;
        }
        self.frames += 1;
        if let Some(prev) = self.last_arrival {
            self.intervals_us
                .push(arrival.saturating_sub(prev).as_micros() as u64);
        }
        self.first_arrival.get_or_insert(arrival);
        self.last_arrival = Some(arrival);
        if frame.latency_us.is_finite() && frame.latency_us >= 0.0 {
            self.latencies_us.push(frame.latency_us);
        }
        if frame.poll_rate_hz.is_finite() && frame.poll_rate_hz > 0.0 {
            self.poll_rates.push(frame.poll_rate_hz);
        }
        if !frame.device_id.is_empty() && !self.device_ids.contains(&frame.device_id) {
            self.device_ids.push(frame.device_id.clone());
        }
        self.left.push(&frame.left_stick);
        self.right.push(&frame.right_stick);
    }

    pub fn summary(&self, wall: Duration) -> BenchSummary {
        let span = match (self.first_arrival, self.last_arrival) {
            (Some(a), Some(b)) if b > a => b - a,
            _ => Duration::ZERO,
        };
        // N frames span N-1 intervals.
        let effective_hz = if span > Duration::ZERO && self.frames > 1 {
            (self.frames - 1) as f64 / span.as_secs_f64()
        } else if wall > Duration::ZERO {
            self.frames as f64 / wall.as_secs_f64()
        } else {
            0.0
        };
        let mut lat = self.latencies_us.clone();
        lat.sort_by(f64::total_cmp);
        let mut iv = self.intervals_us.clone();
        iv.sort_unstable();
        let mean_f = |v: &[f64]| (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64);
        let mean_interval =
            (!iv.is_empty()).then(|| iv.iter().sum::<u64>() as f64 / iv.len() as f64);
        let jitter_us = mean_interval.map(|m| {
            (iv.iter().map(|v| (*v as f64 - m).powi(2)).sum::<f64>() / iv.len() as f64).sqrt()
        });
        BenchSummary {
            wall,
            frames: self.frames,
            effective_hz,
            device_ids: self.device_ids.clone(),
            engine_poll_hz: mean_f(&self.poll_rates),
            latency_avg_us: mean_f(&lat),
            latency_p50_us: percentile_f(&lat, 50.0),
            latency_p95_us: percentile_f(&lat, 95.0),
            latency_max_us: lat.last().copied(),
            interval_p50_us: percentile_u(&iv, 50.0),
            interval_p95_us: percentile_u(&iv, 95.0),
            interval_max_us: iv.last().copied(),
            jitter_us,
            left: self.left.clone(),
            right: self.right.clone(),
            left_circularity: self.left.circularity(),
        }
    }
}

/// Nearest-rank percentile of a sorted slice.
fn rank(len: usize, p: f64) -> usize {
    ((p / 100.0 * len as f64).ceil() as usize).clamp(1, len) - 1
}

pub fn percentile_f(sorted: &[f64], p: f64) -> Option<f64> {
    (!sorted.is_empty()).then(|| sorted[rank(sorted.len(), p)])
}

pub fn percentile_u(sorted: &[u64], p: f64) -> Option<u64> {
    (!sorted.is_empty()).then(|| sorted[rank(sorted.len(), p)])
}

#[derive(Debug, Clone)]
pub struct BenchSummary {
    pub wall: Duration,
    pub frames: usize,
    pub effective_hz: f64,
    pub device_ids: Vec<String>,
    pub engine_poll_hz: Option<f64>,
    pub latency_avg_us: Option<f64>,
    pub latency_p50_us: Option<f64>,
    pub latency_p95_us: Option<f64>,
    pub latency_max_us: Option<f64>,
    pub interval_p50_us: Option<u64>,
    pub interval_p95_us: Option<u64>,
    pub interval_max_us: Option<u64>,
    pub jitter_us: Option<f64>,
    pub left: StickStats,
    pub right: StickStats,
    pub left_circularity: Circularity,
}

fn opt_f(v: Option<f64>, digits: usize, unit: &str) -> String {
    v.map_or_else(|| "—".to_string(), |v| format!("{v:.digits$}{unit}"))
}

fn opt_u(v: Option<u64>, unit: &str) -> String {
    v.map_or_else(|| "—".to_string(), |v| format!("{v}{unit}"))
}

impl BenchSummary {
    pub fn render(&self, st: &Style) -> String {
        let mut s = String::new();
        let _ = writeln!(
            s,
            "{}",
            st.bold(&format!(
                "Telemetry benchmark — {:.1}s",
                self.wall.as_secs_f64()
            ))
        );
        let devices = if self.device_ids.is_empty() {
            "—".to_string()
        } else {
            self.device_ids.join(", ")
        };
        let _ = writeln!(s, "  Device            {devices}");
        let _ = writeln!(s, "  Frames            {}", self.frames);
        let _ = writeln!(
            s,
            "  Effective rate    {}",
            st.bold(&format!("{:.1} Hz", self.effective_hz))
        );
        let _ = writeln!(
            s,
            "  Engine poll rate  {}",
            opt_f(self.engine_poll_hz, 1, " Hz")
        );
        let _ = writeln!(
            s,
            "  Frame interval    p50 {}  p95 {}  max {}  jitter {}",
            opt_u(self.interval_p50_us, "µs"),
            opt_u(self.interval_p95_us, "µs"),
            opt_u(self.interval_max_us, "µs"),
            opt_f(self.jitter_us, 0, "µs"),
        );
        let _ = writeln!(
            s,
            "  Engine latency    avg {}  p50 {}  p95 {}  max {}",
            opt_f(self.latency_avg_us, 1, "µs"),
            opt_f(self.latency_p50_us, 0, "µs"),
            opt_f(self.latency_p95_us, 0, "µs"),
            opt_f(self.latency_max_us, 0, "µs"),
        );
        for (label, st_) in [("Left stick ", &self.left), ("Right stick", &self.right)] {
            let _ = writeln!(
                s,
                "  {label}       x [{:+.3}, {:+.3}]  y [{:+.3}, {:+.3}]  reach {:.3} (raw {:.3})",
                st_.min.x, st_.max.x, st_.min.y, st_.max.y, st_.max_radius, st_.raw_max_radius
            );
        }
        let c = &self.left_circularity;
        if c.covered_sectors == 0 {
            let _ = writeln!(
                s,
                "  Circularity       {}",
                st.dim("no deflection seen — rotate the left stick around its gate during the benchmark")
            );
        } else {
            let shape = match c.diagonal_ratio {
                Some(r) if r >= 1.25 => "square-ish",
                Some(r) if r >= 1.08 => "squircle",
                Some(r) if r >= 0.92 => "circular",
                Some(_) => "diamond-ish",
                None => "partial sweep",
            };
            let _ = writeln!(
                s,
                "  Circularity       coverage {:.0}% ({}/{} sectors)  mean reach {:.3}  avg err {:.1}%  max err {:.1}%",
                c.coverage_pct, c.covered_sectors, SECTORS, c.mean_radius, c.avg_error_pct, c.max_error_pct
            );
            let _ = writeln!(
                s,
                "  Diagonal/cardinal {}  ({shape})",
                opt_f(c.diagonal_ratio, 3, "×")
            );
        }
        s
    }
}

/// Connect to the telemetry socket and collect frames for `seconds`.
pub async fn run(ws_url: &str, seconds: f64) -> anyhow::Result<BenchSummary> {
    let (mut ws, _) = tokio::time::timeout(Duration::from_secs(5), tokio_tungstenite::connect_async(ws_url))
        .await
        .with_context(|| format!("timed out connecting to {ws_url}"))?
        .with_context(|| {
            format!("cannot connect to {ws_url}\nhint: is controlled-daemon running? (`systemctl --user start controlled-daemon`)")
        })?;
    let start = Instant::now();
    let deadline = tokio::time::Instant::now() + Duration::from_secs_f64(seconds);
    let mut stats = BenchStats::default();
    loop {
        let msg = match tokio::time::timeout_at(deadline, ws.next()).await {
            Err(_) => break,
            Ok(None) => bail!("daemon closed the telemetry socket"),
            Ok(Some(m)) => m.context("telemetry socket error")?,
        };
        let text = match msg {
            Message::Text(t) => t.to_string(),
            Message::Binary(b) => String::from_utf8_lossy(&b).into_owned(),
            Message::Close(_) => bail!("daemon closed the telemetry socket"),
            _ => continue,
        };
        match serde_json::from_str::<TelemetryFrame>(&text) {
            Ok(f) => stats.push(&f, start.elapsed()),
            Err(_) => stats.ignored += 1,
        }
    }
    let _ = ws.close(None).await;
    let wall = start.elapsed();
    if stats.frames == 0 {
        bail!("no telemetry frames received in {seconds:.1}s");
    }
    Ok(stats.summary(wall))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(x: f64, y: f64, latency: f64) -> TelemetryFrame {
        TelemetryFrame {
            kind: "telemetry".into(),
            device_id: "simulator".into(),
            poll_rate_hz: 1000.0,
            latency_us: latency,
            left_stick: StickFrame {
                raw: Vec2 { x, y },
                output: Vec2 { x, y },
            },
            ..Default::default()
        }
    }

    #[test]
    fn parses_contract_frame() {
        let f: TelemetryFrame = serde_json::from_str(
            r#"{"type":"telemetry","timestamp_ms":1700000000000,"device_id":"simulator","poll_rate_hz":1000.0,
               "latency_us":42,"left_stick":{"raw":{"x":0.5,"y":0.5},"calibrated":{"x":0.5,"y":0.5},
               "output":{"x":0.71,"y":0.71},"outer_ring_active":false,"rl":{"steer":0.89}},
               "right_stick":{"raw":{"x":0,"y":0},"output":{"x":0,"y":0}},
               "left_trigger":{"raw":0.0,"output":0.0},"right_trigger":{"raw":0.0,"output":0.0}}"#,
        )
        .unwrap();
        assert_eq!(f.latency_us, 42.0);
        assert_eq!(f.left_stick.output, Vec2 { x: 0.71, y: 0.71 });
    }

    #[test]
    fn rate_latency_and_percentiles() {
        let mut s = BenchStats::default();
        for i in 0..61u64 {
            s.push(
                &frame(0.0, 0.0, (i % 10) as f64 * 10.0),
                Duration::from_micros(i * 16_667),
            );
        }
        s.push(
            &TelemetryFrame {
                kind: "error".into(),
                ..Default::default()
            },
            Duration::from_secs(2),
        );
        let sum = s.summary(Duration::from_secs(1));
        assert_eq!(sum.frames, 61);
        assert_eq!(s.ignored, 1);
        assert!(
            (sum.effective_hz - 60.0).abs() < 0.1,
            "{}",
            sum.effective_hz
        );
        assert_eq!(sum.interval_p50_us, Some(16_667));
        assert!(sum.jitter_us.unwrap() < 1.0);
        assert_eq!(sum.latency_max_us, Some(90.0));
        assert_eq!(sum.engine_poll_hz, Some(1000.0));
        assert_eq!(sum.device_ids, vec!["simulator"]);
        assert_eq!(percentile_u(&[1, 2, 3, 4], 50.0), Some(2));
        assert_eq!(percentile_u(&[1, 2, 3, 4], 95.0), Some(4));
        assert_eq!(percentile_f(&[], 50.0), None);
    }

    #[test]
    fn sector_indexing() {
        assert_eq!(sector_index(1.0, 0.0), 0);
        assert_eq!(sector_index(0.0, 1.0), 18);
        assert_eq!(sector_index(-1.0, 0.0), 36);
        assert_eq!(sector_index(0.0, -1.0), 54);
        assert_eq!(sector_index(1.0, -1e-9), 71);
    }

    fn sweep(shape: impl Fn(f64) -> (f64, f64)) -> Circularity {
        let mut s = StickStats::default();
        for i in 0..720 {
            let a = (i as f64 + 0.25) / 720.0 * 2.0 * PI;
            let (x, y) = shape(a);
            s.push(&StickFrame {
                raw: Vec2 { x, y },
                output: Vec2 { x, y },
            });
        }
        s.circularity()
    }

    #[test]
    fn circle_vs_square_snapshot() {
        let circle = sweep(|a| (a.cos(), a.sin()));
        assert_eq!(circle.covered_sectors, SECTORS);
        assert!(circle.avg_error_pct < 0.5);
        assert!((circle.diagonal_ratio.unwrap() - 1.0).abs() < 0.01);

        let square = sweep(|a| {
            let (c, s) = (a.cos(), a.sin());
            let m = c.abs().max(s.abs());
            (c / m, s / m)
        });
        assert!(
            square.diagonal_ratio.unwrap() > 1.3,
            "{:?}",
            square.diagonal_ratio
        );
        assert!(square.avg_error_pct > 5.0);
    }

    #[test]
    fn idle_stick_has_no_circularity_and_renders() {
        let mut s = BenchStats::default();
        s.push(&frame(0.01, 0.0, 40.0), Duration::ZERO);
        s.push(&frame(0.0, 0.01, 40.0), Duration::from_millis(16));
        let sum = s.summary(Duration::from_millis(20));
        assert_eq!(sum.left_circularity.covered_sectors, 0);
        let text = sum.render(&Style::plain());
        assert!(text.contains("no deflection seen"));
        assert!(text.contains("Effective rate"));
    }
}
