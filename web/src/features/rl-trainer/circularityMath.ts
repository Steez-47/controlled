// 360° stick circularity + resting-drift analysis and calibration recommendation.
// Field names mirror Track A's `CircularityReport` / `CalibrationRecommendation`.
//
// All inputs are RAW stick samples in [-1, 1] math space (+y up). Reach is evaluated relative to the
// measured resting center, so the drift capture and sweep can happen in any order.

import type { Calibration, Vec2 } from '../../math/types';
import { ceilTo, floorTo, mean, percentile } from './stats';

export const SECTOR_COUNT = 72; // 5° per sector
/** Capture resolution (1°) — finer than the report sectors so re-binning around an off-origin rest center leaves no gaps. */
export const CAPTURE_BINS = 360;
const TAU = Math.PI * 2;

export interface ReachCapture {
  /** Max-radius raw sample per 1° capture bin (around the raw origin). */
  points: (Vec2 | null)[];
  /** Raw axis extremes (exact per-side reach once the center is subtracted). */
  maxX: number;
  minX: number;
  maxY: number;
  minY: number;
  samples: number;
}

export function createReachCapture(): ReachCapture {
  return { points: new Array<Vec2 | null>(CAPTURE_BINS).fill(null), maxX: 0, minX: 0, maxY: 0, minY: 0, samples: 0 };
}

export function sectorIndex(x: number, y: number, count = SECTOR_COUNT): number {
  const a = (Math.atan2(y, x) + TAU) % TAU;
  return Math.min(count - 1, Math.floor((a / TAU) * count));
}

/** Angle (radians) of a sector's center. */
export const sectorAngle = (i: number, count = SECTOR_COUNT): number => ((i + 0.5) / count) * TAU;

/** Record one raw sample. Samples inside `minRadius` (resting / transit) are ignored. Returns true when something changed. */
export function addReachSample(cap: ReachCapture, p: Vec2, minRadius = 0.3): boolean {
  if (!Number.isFinite(p.x) || !Number.isFinite(p.y)) return false;
  const r = Math.hypot(p.x, p.y);
  if (r < minRadius) return false;
  cap.samples++;
  let changed = false;
  const i = sectorIndex(p.x, p.y, CAPTURE_BINS);
  const cur = cap.points[i];
  if (!cur || r > Math.hypot(cur.x, cur.y)) {
    cap.points[i] = { x: p.x, y: p.y };
    changed = true;
  }
  const { maxX, minX, maxY, minY } = cap;
  cap.maxX = Math.max(maxX, p.x);
  cap.minX = Math.min(minX, p.x);
  cap.maxY = Math.max(maxY, p.y);
  cap.minY = Math.min(minY, p.y);
  return changed || cap.maxX !== maxX || cap.minX !== minX || cap.maxY !== maxY || cap.minY !== minY;
}

/** Re-bin captured points around `center` (optionally applying per-side scales) → max radius per sector (0 = empty). */
export function sectorRadii(cap: ReachCapture, center: Vec2 = { x: 0, y: 0 }, scale?: Calibration): number[] {
  const radii = new Array<number>(SECTOR_COUNT).fill(0);
  for (const p of cap.points) {
    if (!p) continue;
    let x = p.x - center.x;
    let y = p.y - center.y;
    if (scale) {
      x /= x >= 0 ? scale.scale_pos_x : scale.scale_neg_x;
      y /= y >= 0 ? scale.scale_pos_y : scale.scale_neg_y;
    }
    const i = sectorIndex(x, y);
    const r = Math.hypot(x, y);
    if (r > radii[i]) radii[i] = r;
  }
  return radii;
}

export interface CircularityError {
  avg_error_pct: number;
  max_error_pct: number;
  coverage_pct: number;
  /** Mean signed error (negative = under-reach) over covered sectors. */
  bias_pct: number;
}

export function circularityError(radii: number[]): CircularityError {
  let n = 0;
  let sum = 0;
  let signed = 0;
  let max = 0;
  for (const r of radii) {
    if (r <= 0) continue;
    n++;
    const e = Math.abs(r - 1);
    sum += e;
    signed += r - 1;
    if (e > max) max = e;
  }
  return {
    avg_error_pct: n ? (sum / n) * 100 : 0,
    max_error_pct: max * 100,
    coverage_pct: (n / radii.length) * 100,
    bias_pct: n ? (signed / n) * 100 : 0,
  };
}

export interface RestStats {
  center_x: number;
  center_y: number;
  /** 99th-percentile distance of resting samples from the resting center. */
  jitter_radius: number;
  samples: number;
}

export function restStats(samples: Vec2[]): RestStats | null {
  const pts = samples.filter((p) => Number.isFinite(p.x) && Number.isFinite(p.y));
  if (!pts.length) return null;
  const cx = mean(pts.map((p) => p.x));
  const cy = mean(pts.map((p) => p.y));
  const d = pts.map((p) => Math.hypot(p.x - cx, p.y - cy));
  return { center_x: cx, center_y: cy, jitter_radius: percentile(d, 99), samples: pts.length };
}

export interface CalibrationRecommendation {
  center_x: number;
  center_y: number;
  scale_pos_x: number;
  scale_neg_x: number;
  scale_pos_y: number;
  scale_neg_y: number;
  recommended_inner_deadzone: number;
  recommended_outer_deadzone: number;
}

export const DEFAULT_INNER_DEADZONE = 0.05;
const MIN_AXIS_REACH = 0.4;

/** Per-side reach, drift-sized inner deadzone and residual-sized outer deadzone. */
export function recommendCalibration(cap: ReachCapture, rest: RestStats | null): CalibrationRecommendation {
  const cx = rest?.center_x ?? 0;
  const cy = rest?.center_y ?? 0;
  const reach = (v: number) => (v >= MIN_AXIS_REACH ? v : 1);
  const r4 = (v: number) => Math.round(v * 10000) / 10000;
  const cal: Calibration = {
    center_x: r4(cx),
    center_y: r4(cy),
    scale_pos_x: r4(reach(cap.maxX - cx)),
    scale_neg_x: r4(reach(cx - cap.minX)),
    scale_pos_y: r4(reach(cap.maxY - cy)),
    scale_neg_y: r4(reach(cy - cap.minY)),
  };
  const minScale = Math.min(cal.scale_pos_x, cal.scale_neg_x, cal.scale_pos_y, cal.scale_neg_y);
  const inner = rest
    ? Math.min(0.3, Math.max(0.02, ceilTo((rest.jitter_radius / minScale) * 1.5 + 0.015, 0.005)))
    : DEFAULT_INNER_DEADZONE;

  // After calibration every covered direction should reach ~1.0; the weakest one sets the outer deadzone.
  const residual = sectorRadii(cap, { x: cx, y: cy }, cal).filter((r) => r > 0);
  const weakest = residual.length ? Math.min(...residual) : 1;
  const outer = Math.min(1, Math.max(0.75, floorTo(Math.min(1, weakest) - 0.02, 0.005)));

  return {
    ...cal,
    recommended_inner_deadzone: Math.round(inner * 1000) / 1000,
    recommended_outer_deadzone: Math.round(outer * 1000) / 1000,
  };
}

export function toCalibration(rec: CalibrationRecommendation): Calibration {
  const { center_x, center_y, scale_pos_x, scale_neg_x, scale_pos_y, scale_neg_y } = rec;
  return { center_x, center_y, scale_pos_x, scale_neg_x, scale_pos_y, scale_neg_y };
}

export interface CircularityReport extends CircularityError {
  /** Raw reach per sector, measured from the resting center. */
  sector_max_radii: number[];
  /** Reach per sector after applying the recommended calibration. */
  calibrated_radii: number[];
  calibrated_avg_error_pct: number;
  rest_center_x: number;
  rest_center_y: number;
  rest_jitter_radius: number;
  /** |rest center| — how far the stick drifts from (0, 0) at rest. */
  rest_drift: number;
  recommended_calibration: CalibrationRecommendation;
}

export function analyzeCircularity(cap: ReachCapture, rest: RestStats | null): CircularityReport {
  const center = { x: rest?.center_x ?? 0, y: rest?.center_y ?? 0 };
  const radii = sectorRadii(cap, center);
  const rec = recommendCalibration(cap, rest);
  const calibrated = sectorRadii(cap, center, toCalibration(rec));
  return {
    ...circularityError(radii),
    sector_max_radii: radii,
    calibrated_radii: calibrated,
    calibrated_avg_error_pct: circularityError(calibrated).avg_error_pct,
    rest_center_x: center.x,
    rest_center_y: center.y,
    rest_jitter_radius: rest?.jitter_radius ?? 0,
    rest_drift: Math.hypot(center.x, center.y),
    recommended_calibration: rec,
  };
}

/** Synthetic worn stick: off-center, oval gate and a little resting jitter (for the "Load demo stick" button). */
export function demoStickData(): { capture: ReachCapture; rest: Vec2[] } {
  const center = { x: 0.035, y: -0.022 };
  const scale = { px: 0.91, nx: 0.97, py: 1.05, ny: 0.88 };
  const capture = createReachCapture();
  for (let i = 0; i < 720; i++) {
    const a = (i / 720) * TAU;
    const c = Math.cos(a);
    const s = Math.sin(a);
    // Slightly squarish gate wobble on top of the oval.
    const wobble = 1 + 0.025 * Math.cos(4 * a) + 0.01 * Math.sin(7 * a);
    addReachSample(capture, {
      x: center.x + c * (c >= 0 ? scale.px : scale.nx) * wobble,
      y: center.y + s * (s >= 0 ? scale.py : scale.ny) * wobble,
    });
  }
  const rest: Vec2[] = [];
  for (let i = 0; i < 180; i++) {
    const a = i * 2.399963; // golden-angle spiral → deterministic jitter cloud
    const r = 0.014 * Math.sqrt((i % 60) / 60);
    rest.push({ x: center.x + r * Math.cos(a), y: center.y + r * Math.sin(a) });
  }
  return { capture, rest };
}
