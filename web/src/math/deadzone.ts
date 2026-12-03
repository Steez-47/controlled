// Exact TypeScript mirror of the `controlled-math` Rust crate.
// Every stage below follows docs/CONTRACT.md §2 verbatim — keep them in lock-step.

import type {
  DodgeType,
  RawInput,
  ResponseCurve,
  RlResult,
  RocketLeagueSettings,
  StickConfig,
  StickTelemetry,
  TelemetryFrame,
  TriggerConfig,
  Profile,
  Vec2,
} from './types';

export * from './types';

export const SQRT_2 = Math.SQRT2;

export const clamp = (v: number, lo: number, hi: number): number => (v < lo ? lo : v > hi ? hi : v);
/** Rust `f32::signum` semantics for finite non-zero; 0 maps to 0 (callers only use it when |v| > threshold). */
export const sign = (v: number): number => (v > 0 ? 1 : v < 0 ? -1 : 0);
export const lerp = (a: number, b: number, t: number): number => a + (b - a) * t;
const finite = (v: number): number => (Number.isFinite(v) ? v : 0);

// ───────────────────────────── Stage 1 ─────────────────────────────

/** Stage 1: hardware calibration, per-side outer scale, rotation and axis transforms. */
export function calibrate(raw: Vec2, cfg: StickConfig): Vec2 {
  const c = cfg.calibration;
  let x = raw.x - c.center_x;
  let y = raw.y - c.center_y;

  const sx = x >= 0 ? c.scale_pos_x : c.scale_neg_x;
  const sy = y >= 0 ? c.scale_pos_y : c.scale_neg_y;
  x = Math.abs(sx) < 1e-6 ? x : x / sx;
  y = Math.abs(sy) < 1e-6 ? y : y / sy;

  if (cfg.rotation_deg !== 0) {
    const rad = (cfg.rotation_deg * Math.PI) / 180;
    const cos = Math.cos(rad);
    const sin = Math.sin(rad);
    const nx = x * cos - y * sin;
    const ny = x * sin + y * cos;
    x = nx;
    y = ny;
  }

  if (cfg.swap_axes) [x, y] = [y, x];
  if (cfg.invert_x) x = -x;
  if (cfg.invert_y) y = -y;
  return { x, y };
}

// ───────────────────────────── Stage 2 ─────────────────────────────

export interface DeadzoneParams {
  dIn: number;
  dInY: number;
  dOut: number;
  axial: number;
}

export function deadzoneParams(cfg: StickConfig): DeadzoneParams {
  const dIn = clamp(finite(cfg.inner_deadzone), 0, 0.95);
  const dInY =
    cfg.inner_deadzone_y !== null && Number.isFinite(cfg.inner_deadzone_y) ? clamp(cfg.inner_deadzone_y, 0, 0.95) : dIn;
  const dOut = clamp(cfg.outer_deadzone, dIn + 0.01, 1.5);
  const axial = clamp(cfg.axial_deadzone, 0, 0.5);
  return { dIn, dInY, dOut, axial };
}

function rescaleMag(val: number, dIn: number, dOut: number, mode: StickConfig['deadzone_rescale'] = 'scaled'): number {
  if (mode === 'clipped') return clamp(val / Math.max(1e-6, dOut), 0, 1);
  return clamp((val - dIn) / Math.max(1e-6, dOut - dIn), 0, 1);
}

function circleDeadzone(x: number, y: number, dIn: number, dOut: number, mode: StickConfig['deadzone_rescale']): Vec2 {
  const r = Math.hypot(x, y);
  if (r <= dIn || r < 1e-12) return { x: 0, y: 0 };
  const rs = rescaleMag(r, dIn, dOut, mode);
  return { x: (x / r) * rs, y: (y / r) * rs };
}

function axisDeadzone(v: number, dIn: number, dOut: number, mode: StickConfig['deadzone_rescale']): number {
  const a = Math.abs(v);
  if (a <= dIn) return 0;
  return sign(v) * rescaleMag(a, dIn, dOut, mode);
}

function lpInnerDeadzone(x: number, y: number, dx: number, dy: number, p: number, dOut: number, mode: StickConfig['deadzone_rescale']): Vec2 {
  const r = Math.hypot(x, y);
  if (r < 1e-12) return { x: 0, y: 0 };
  const sx = Math.max(0, dx);
  const sy = Math.max(0, dy);
  if (sx < 1e-12 && sy < 1e-12) {
    const rs = clamp(r / Math.max(1e-6, dOut), 0, 1);
    return { x: (x / r) * rs, y: (y / r) * rs };
  }
  const nx = sx > 1e-12 ? Math.abs(x) / sx : Math.abs(x) > 1e-12 ? Infinity : 0;
  const ny = sy > 1e-12 ? Math.abs(y) / sy : Math.abs(y) > 1e-12 ? Infinity : 0;
  const e = !Number.isFinite(nx) || !Number.isFinite(ny) ? Infinity : Math.pow(Math.pow(nx, p) + Math.pow(ny, p), 1 / p);
  if (e <= 1) return { x: 0, y: 0 };
  const rIn = !Number.isFinite(e) ? 0 : Math.max(0, Math.min(dOut - 1e-6, r / e));
  const rs = rescaleMag(r, rIn, dOut, mode);
  return { x: (x / r) * rs, y: (y / r) * rs };
}

/** Optional angular snapping around 0/90/180/270° cardinals and 45/135/225/315° diagonals. */
export function applyAngleSnap(p: Vec2, cardinalDeg: number, diagonalDeg: number): Vec2 {
  let c = clamp(finite(cardinalDeg), 0, 20);
  let d = clamp(finite(diagonalDeg), 0, 20);
  if (c <= 0 && d <= 0) return p;
  const r = Math.hypot(p.x, p.y);
  if (r < 1e-12) return { x: 0, y: 0 };
  const deg = (((Math.atan2(p.y, p.x) * 180) / Math.PI) % 360 + 360) % 360;
  const quad = Math.floor(deg / 90);
  const u = deg - quad * 90;
  if (c + d > 44) {
    const s = 44 / (c + d);
    c *= s;
    d *= s;
  }
  let uOut: number;
  if (u <= 45) {
    if (u <= c) uOut = 0;
    else if (u >= 45 - d) uOut = 45;
    else uOut = (45 * (u - c)) / (45 - d - c);
  } else if (u <= 45 + d) {
    uOut = 45;
  } else if (u >= 90 - c) {
    uOut = 90;
  } else {
    uOut = 45 + (45 * (u - (45 + d))) / (45 - d - c);
  }
  const rad = ((quad * 90 + uOut) * Math.PI) / 180;
  const co = Math.cos(rad);
  const si = Math.sin(rad);
  return {
    x: Math.abs(co) < 1e-12 ? 0 : r * co,
    y: Math.abs(si) < 1e-12 ? 0 : r * si,
  };
}

/** Stage 2: inner & outer deadzone (plus optional angular snapping). */
export function applyDeadzone(p: Vec2, cfg: StickConfig): Vec2 {
  const { dIn, dInY, dOut, axial } = deadzoneParams(cfg);
  const mode = cfg.deadzone_rescale ?? 'scaled';
  const { x, y } = p;
  let out: Vec2;
  switch (cfg.inner_shape) {
    case 'none':
      out = { x: x / dOut, y: y / dOut };
      break;
    case 'circle':
      out = circleDeadzone(x, y, dIn, dOut, mode);
      break;
    case 'cross':
      out = { x: axisDeadzone(x, dIn, dOut, mode), y: axisDeadzone(y, dInY, dOut, mode) };
      break;
    case 'square': {
      const m = Math.max(Math.abs(x), Math.abs(y));
      if (m <= dIn || m < 1e-12) out = { x: 0, y: 0 };
      else {
        const ms = rescaleMag(m, dIn, dOut, mode);
        out = { x: (x / m) * ms, y: (y / m) * ms };
      }
      break;
    }
    case 'diamond': {
      const m = Math.abs(x) + Math.abs(y);
      if (m <= dIn || m < 1e-12) out = { x: 0, y: 0 };
      else {
        const r = Math.hypot(x, y);
        const rIn = Math.min(dOut - 1e-6, (r * dIn) / m);
        const rs = rescaleMag(r, rIn, dOut, mode);
        out = { x: (x / r) * rs, y: (y / r) * rs };
      }
      break;
    }
    case 'ellipse':
      out = lpInnerDeadzone(x, y, dIn, dInY, 2.0, dOut, mode);
      break;
    case 'superellipse': {
      const exp = clamp(finite(cfg.inner_exponent ?? 2), 0.5, 8.0);
      out = lpInnerDeadzone(x, y, dIn, dInY, exp, dOut, mode);
      break;
    }
    case 'hybrid': {
      const u = circleDeadzone(x, y, dIn, dOut, mode);
      const snap = (v: number) => (Math.abs(v) <= axial ? 0 : (sign(v) * (Math.abs(v) - axial)) / (1 - axial));
      out = axial > 0 ? { x: snap(u.x), y: snap(u.y) } : u;
      break;
    }
    default:
      out = circleDeadzone(x, y, dIn, dOut, mode);
  }
  return applyAngleSnap(out, cfg.cardinal_snap_deg ?? 0, cfg.diagonal_snap_deg ?? 0);
}

// ───────────────────────────── Stage 3 ─────────────────────────────

const KNOT_EPS = 1e-6;

/**
 * Prepare spline knots exactly like `controlled-math::MonotoneSpline::new`:
 * drop non-finite points, clamp to [0,1], stable-sort by x, add implicit
 * (0,0) / (1,1) endpoints only when missing, then dedupe x (last value wins).
 */
export function splineKnots(points: Vec2[]): Vec2[] {
  const pts = points
    .filter((p) => Number.isFinite(p.x) && Number.isFinite(p.y))
    .map((p) => ({ x: clamp(p.x, 0, 1), y: clamp(p.y, 0, 1) }))
    .sort((a, b) => a.x - b.x);
  if (!pts.length || pts[0].x > KNOT_EPS) pts.unshift({ x: 0, y: 0 });
  if (pts[pts.length - 1].x < 1 - KNOT_EPS) pts.push({ x: 1, y: 1 });
  const knots: Vec2[] = [];
  for (const p of pts) {
    const last = knots[knots.length - 1];
    if (last && Math.abs(p.x - last.x) <= KNOT_EPS) last.y = p.y;
    else knots.push({ ...p });
  }
  return knots;
}

/** Fritsch–Carlson tangents for a monotone cubic Hermite interpolant. */
export function fritschCarlsonTangents(knots: Vec2[]): number[] {
  const n = knots.length;
  const m = new Array<number>(n).fill(0);
  if (n < 2) return m;
  const delta: number[] = [];
  for (let k = 0; k < n - 1; k++) {
    delta.push((knots[k + 1].y - knots[k].y) / (knots[k + 1].x - knots[k].x));
  }
  m[0] = delta[0];
  m[n - 1] = delta[n - 2];
  for (let k = 1; k < n - 1; k++) {
    m[k] = delta[k - 1] * delta[k] <= 0 ? 0 : (delta[k - 1] + delta[k]) / 2;
  }
  for (let k = 0; k < n - 1; k++) {
    if (delta[k] === 0) {
      m[k] = 0;
      m[k + 1] = 0;
      continue;
    }
    // Tangents pointing against the secant violate monotonicity.
    if (m[k] / delta[k] < 0) m[k] = 0;
    if (m[k + 1] / delta[k] < 0) m[k + 1] = 0;
    const a = m[k] / delta[k];
    const b = m[k + 1] / delta[k];
    const s = a * a + b * b;
    if (s > 9) {
      const tau = 3 / Math.sqrt(s);
      m[k] = tau * a * delta[k];
      m[k + 1] = tau * b * delta[k];
    }
  }
  return m;
}

/** A compiled monotone spline evaluator (knots & tangents computed once). */
export function compileSpline(points: Vec2[]): (t: number) => number {
  const knots = splineKnots(points);
  const m = fritschCarlsonTangents(knots);
  return (tIn: number) => {
    if (!Number.isFinite(tIn)) return 0;
    const t = clamp(tIn, 0, 1);
    const exact = knots.find((q) => q.x === t);
    if (exact) return clamp(exact.y, 0, 1);
    let k = 0;
    while (k < knots.length - 2 && t > knots[k + 1].x) k++;
    const p0 = knots[k];
    const p1 = knots[k + 1];
    const h = p1.x - p0.x;
    const s = clamp((t - p0.x) / h, 0, 1);
    const s2 = s * s;
    const s3 = s2 * s;
    const h00 = 2 * s3 - 3 * s2 + 1;
    const h10 = s3 - 2 * s2 + s;
    const h01 = -2 * s3 + 3 * s2;
    const h11 = s3 - s2;
    return clamp(h00 * p0.y + h10 * h * m[k] + h01 * p1.y + h11 * h * m[k + 1], 0, 1);
  };
}

export function evalSpline(points: Vec2[], t: number): number {
  return compileSpline(points)(t);
}

/** Build the response curve f: [0,1] → [0,1]. */
export function curveFn(curve: ResponseCurve, exponent: number, spline?: Vec2[]): (t: number) => number {
  switch (curve) {
    case 'linear':
      return (t) => t;
    case 'aggressive':
      return (t) => Math.pow(t, 0.65);
    case 'relaxed':
      return (t) => Math.pow(t, 1.5);
    case 'wide':
      return (t) => Math.pow(t, 2.0);
    case 'extra_wide':
      return (t) => Math.pow(t, 2.75);
    case 'power': {
      const e = clamp(exponent, 0.2, 4.0);
      return (t) => Math.pow(t, e);
    }
    case 'custom_spline':
      return spline && spline.length ? compileSpline(spline) : (t) => t;
    default:
      return (t) => t;
  }
}

export function applyCurve(curve: ResponseCurve, exponent: number, t: number, spline?: Vec2[]): number {
  return curveFn(curve, exponent, spline)(t);
}

/** Stage 3: response curve (radial or per-axis). */
export function applyResponseCurve(p: Vec2, cfg: StickConfig, f = stickCurveFn(cfg)): Vec2 {
  const mode = cfg.curve_mode ?? 'auto';
  const useAxial = mode === 'axial' || (mode === 'auto' && cfg.inner_shape === 'cross');
  if (useAxial) {
    return {
      x: sign(p.x) * f(Math.min(Math.abs(p.x), 1)),
      y: sign(p.y) * f(Math.min(Math.abs(p.y), 1)),
    };
  }
  const r = Math.hypot(p.x, p.y);
  if (r <= 0) return { x: 0, y: 0 };
  const k = f(Math.min(r, 1)) / r;
  return { x: p.x * k, y: p.y * k };
}

export function stickCurveFn(cfg: StickConfig): (t: number) => number {
  return curveFn(cfg.response_curve, cfg.curve_exponent, cfg.spline_points);
}

// ───────────────────────────── Stage 4 ─────────────────────────────

function clampToDisk(x: number, y: number): Vec2 {
  const r = Math.hypot(x, y);
  return r > 1 ? { x: x / r, y: y / r } : { x, y };
}

export function radialStretch(x: number, y: number, s: number): Vec2 {
  const r = Math.hypot(x, y);
  if (r <= 1e-6) return { x, y };
  const m = Math.max(Math.abs(x), Math.abs(y)) / r;
  const stretch = 1 + s * (1 / m - 1);
  return { x: clamp(x * stretch, -1, 1), y: clamp(y * stretch, -1, 1) };
}

export function fernandezGuasti(x: number, y: number, s: number): Vec2 {
  const { x: u, y: v } = clampToDisk(x, y);
  const r2 = u * u + v * v;
  if (r2 > 1e-9 && s > 1e-6) {
    const disc = Math.max(0, 1 - (4 * s * s * u * u * v * v) / r2);
    const k = Math.sqrt(2 / (1 + Math.sqrt(disc)));
    return { x: clamp(u * k, -1, 1), y: clamp(v * k, -1, 1) };
  }
  return { x: u, y: v };
}

export function ellipticalGrid(x: number, y: number, s: number): Vec2 {
  const { x: u, y: v } = clampToDisk(x, y);
  const u2 = u * u;
  const v2 = v * v;
  const t = 2 * SQRT_2;
  const sx = 0.5 * Math.sqrt(Math.max(0, 2 + u2 - v2 + t * u)) - 0.5 * Math.sqrt(Math.max(0, 2 + u2 - v2 - t * u));
  const sy = 0.5 * Math.sqrt(Math.max(0, 2 - u2 + v2 + t * v)) - 0.5 * Math.sqrt(Math.max(0, 2 - u2 + v2 - t * v));
  return { x: clamp(lerp(u, sx, s), -1, 1), y: clamp(lerp(v, sy, s), -1, 1) };
}

export function outerSuperellipse(x: number, y: number, p: number): Vec2 {
  const { x: u, y: v } = clampToDisk(x, y);
  const r = Math.hypot(u, v);
  if (r <= 1e-12) return { x: 0, y: 0 };
  const exp = clamp(finite(p), 1, 12);
  const lp = Math.pow(Math.pow(Math.abs(u), exp) + Math.pow(Math.abs(v), exp), 1 / exp);
  if (lp <= 1e-12) return { x: u, y: v };
  const scale = r / lp;
  return { x: clamp(u * scale, -1, 1), y: clamp(v * scale, -1, 1) };
}

export function outerOctagon(x: number, y: number): Vec2 {
  const { x: u, y: v } = clampToDisk(x, y);
  const r = Math.hypot(u, v);
  if (r <= 1e-12) return { x: 0, y: 0 };
  const q = Math.PI / 4;
  const h = Math.PI / 8;
  const theta = (((Math.atan2(v, u) % q) + q) % q) - h;
  const gateR = Math.cos(h) / Math.max(1e-6, Math.cos(theta));
  return { x: clamp(u * gateR, -1, 1), y: clamp(v * gateR, -1, 1) };
}

/** Stage 4: outer boundary shape. */
export function applyOuterShape(p: Vec2, cfg: StickConfig): Vec2 {
  const s = clamp(cfg.squareness, 0, 1);
  switch (cfg.outer_shape) {
    case 'circle':
      return clampToDisk(p.x, p.y);
    case 'cross':
      return { x: clamp(p.x, -1, 1), y: clamp(p.y, -1, 1) };
    case 'square':
      switch (cfg.square_algorithm) {
        case 'radial_stretch':
          return radialStretch(p.x, p.y, s);
        case 'elliptical_grid':
          return ellipticalGrid(p.x, p.y, s);
        case 'fernandez_guasti':
        default:
          return fernandezGuasti(p.x, p.y, s);
      }
    case 'diamond':
      return outerSuperellipse(p.x, p.y, 1.0);
    case 'superellipse':
      return outerSuperellipse(p.x, p.y, cfg.outer_exponent ?? 4.0);
    case 'octagon':
      return outerOctagon(p.x, p.y);
    default:
      return clampToDisk(p.x, p.y);
  }
}

// ───────────────────────────── Stage 5 ─────────────────────────────

/** Stage 5: anti-deadzone with buffer. */
export function applyAntiDeadzone(p: Vec2, cfg: StickConfig): Vec2 {
  const adz = clamp(cfg.anti_deadzone, 0, 0.5);
  const buf = clamp(cfg.anti_deadzone_buffer, 0, 0.2);
  if (!(adz > 0)) return p;
  if (cfg.anti_deadzone_shape === 'circle') {
    const r = Math.hypot(p.x, p.y);
    if (r <= buf || r < 1e-12) return { x: 0, y: 0 };
    const t = (r - buf) / (1 - buf);
    const rNew = adz + t * (1 - adz);
    return { x: (p.x / r) * rNew, y: (p.y / r) * rNew };
  }
  if (cfg.anti_deadzone_shape === 'square') {
    const m = Math.max(Math.abs(p.x), Math.abs(p.y));
    if (m <= buf || m < 1e-12) return { x: 0, y: 0 };
    const t = (m - buf) / (1 - buf);
    const mNew = adz + t * (1 - adz);
    return { x: (p.x / m) * mNew, y: (p.y / m) * mNew };
  }
  if (cfg.anti_deadzone_shape === 'diamond') {
    const m = Math.abs(p.x) + Math.abs(p.y);
    if (m <= buf || m < 1e-12) return { x: 0, y: 0 };
    const t = clamp((m - buf) / (1 - buf), 0, 1);
    const mNew = adz + t * (1 - adz);
    return { x: (p.x / m) * mNew, y: (p.y / m) * mNew };
  }
  const axis = (v: number) => {
    const a = Math.abs(v);
    if (a <= buf) return 0;
    return sign(v) * (adz + ((a - buf) / (1 - buf)) * (1 - adz));
  };
  return { x: axis(p.x), y: axis(p.y) };
}

// ───────────────────────────── Stage 6 ─────────────────────────────

export function applyScale(p: Vec2, cfg: StickConfig): Vec2 {
  return {
    x: clamp(p.x * cfg.horizontal_scale, -1, 1),
    y: clamp(p.y * cfg.vertical_scale, -1, 1),
  };
}

// ───────────────────────────── Stage 7 ─────────────────────────────

export function outerRingActive(calibratedRadius: number, cfg: StickConfig): boolean {
  const ring = cfg.outer_ring;
  if (!ring.enabled) return false;
  return ring.invert ? calibratedRadius < ring.radius : calibratedRadius >= ring.radius;
}

// ───────────────────────────── Full pipeline ─────────────────────────────

export interface StickStages {
  raw: Vec2;
  calibrated: Vec2;
  calibrated_radius: number;
  deadzoned: Vec2;
  curved: Vec2;
  shaped: Vec2;
  anti_deadzoned: Vec2;
  output: Vec2;
  outer_ring_active: boolean;
}

/** Run the full 7-stage pipeline, returning every intermediate stage. */
export function processStickStages(raw: Vec2, cfg: StickConfig, f = stickCurveFn(cfg)): StickStages {
  const calibrated = calibrate(raw, cfg);
  const calibrated_radius = Math.hypot(calibrated.x, calibrated.y);
  const deadzoned = applyDeadzone(calibrated, cfg);
  const curved = applyResponseCurve(deadzoned, cfg, f);
  const shaped = applyOuterShape(curved, cfg);
  const anti_deadzoned = applyAntiDeadzone(shaped, cfg);
  const scaled = applyScale(anti_deadzoned, cfg);
  const output = { x: finite(scaled.x), y: finite(scaled.y) };
  return {
    raw,
    calibrated,
    calibrated_radius,
    deadzoned,
    curved,
    shaped,
    anti_deadzoned,
    output,
    outer_ring_active: outerRingActive(calibrated_radius, cfg),
  };
}

export function processStick(raw: Vec2, cfg: StickConfig): Vec2 {
  return processStickStages(raw, cfg).output;
}

/** Build a fast mapper (spline compiled once) — used by the warped-grid renderer. */
export function stickMapper(cfg: StickConfig): (x: number, y: number) => Vec2 {
  const f = stickCurveFn(cfg);
  return (x, y) => processStickStages({ x, y }, cfg, f).output;
}

// ───────────────────────────── Triggers ─────────────────────────────

export function processTrigger(raw: number, cfg: TriggerConfig): number {
  const t = clamp(finite(raw), 0, 1);
  const inner = Number.isFinite(cfg.inner_deadzone) ? clamp(cfg.inner_deadzone, 0, 1) : 0;
  const outer = Number.isFinite(cfg.outer_deadzone) ? cfg.outer_deadzone : 1;
  if (t <= inner) return 0;
  const u = clamp((t - inner) / Math.max(0.01, outer - inner), 0, 1);
  // TriggerConfig carries no spline points; custom_spline degrades to linear.
  let out = applyCurve(cfg.response_curve, cfg.curve_exponent, u);
  if (cfg.hair_trigger_enabled && u >= cfg.hair_trigger_threshold) out = 1;
  return clamp(out, 0, 1);
}

// ───────────────────────────── Rocket League simulator ─────────────────────────────

const rlAxis = (v: number, dz: number): number =>
  Math.abs(v) <= dz ? 0 : (sign(v) * (Math.abs(v) - dz)) / (1 - dz);

/**
 * Classify a dodge direction into 8 equal 45° sectors (cardinals centred on the
 * axes, ±22.5°) using the angle of the virtual output vector. +y = forward.
 */
export function classifyDodge(ox: number, oy: number, willDodge: boolean): DodgeType {
  if (!willDodge) return 'double_jump';
  const deg = (Math.atan2(oy, ox) * 180) / Math.PI; // 0 = right, 90 = forward
  const a = (deg + 360) % 360;
  const sector = Math.floor(((a + 22.5) % 360) / 45);
  const map: DodgeType[] = [
    'right_flip',
    'diagonal_front_right',
    'front_flip',
    'diagonal_front_left',
    'left_flip',
    'diagonal_back_left',
    'back_flip',
    'diagonal_back_right',
  ];
  return map[sector];
}

export function simulateRocketLeague(outIn: Vec2, rl: RocketLeagueSettings): RlResult {
  const out = { x: clamp(finite(outIn.x), -1, 1), y: clamp(finite(outIn.y), -1, 1) };
  const dz = Number.isFinite(rl.controller_deadzone) ? clamp(rl.controller_deadzone, 0, 0.99) : 0;
  const rx = rlAxis(out.x, dz);
  const ry = rlAxis(out.y, dz);
  const steer = clamp(rx * rl.steering_sensitivity, -1, 1);
  const aerial_yaw = clamp(rx * rl.aerial_sensitivity, -1, 1);
  const aerial_pitch = clamp(ry * rl.aerial_sensitivity, -1, 1);
  const dodge_magnitude = Math.max(Math.abs(out.x), Math.abs(out.y));
  const will_dodge = dodge_magnitude > 0 && dodge_magnitude >= rl.dodge_deadzone;
  const dodge_type = classifyDodge(out.x, out.y, will_dodge);
  const diagonal_saturation =
    aerial_yaw !== 0 && aerial_pitch !== 0 ? Math.min(Math.abs(aerial_yaw), Math.abs(aerial_pitch)) : 0;
  return { steer, aerial_yaw, aerial_pitch, will_dodge, dodge_type, diagonal_saturation };
}

// ───────────────────────────── Telemetry frame (local mirror) ─────────────────────────────

export function stickTelemetry(raw: Vec2, cfg: StickConfig, rl: RocketLeagueSettings): StickTelemetry {
  const st = processStickStages(raw, cfg);
  return {
    raw,
    calibrated: st.calibrated,
    output: st.output,
    outer_ring_active: st.outer_ring_active,
    rl: simulateRocketLeague(st.output, rl),
  };
}

/** Compute a full telemetry frame locally — byte-compatible with the daemon's frame. */
export function computeFrame(input: RawInput, profile: Profile, deviceId = 'local'): TelemetryFrame {
  return {
    type: 'telemetry',
    timestamp_ms: Date.now(),
    device_id: deviceId,
    poll_rate_hz: 0,
    latency_us: 0,
    left_stick: stickTelemetry({ x: input.left_x, y: input.left_y }, profile.left_stick, profile.rocket_league),
    right_stick: stickTelemetry({ x: input.right_x, y: input.right_y }, profile.right_stick, profile.rocket_league),
    left_trigger: { raw: input.left_trigger, output: processTrigger(input.left_trigger, profile.left_trigger) },
    right_trigger: { raw: input.right_trigger, output: processTrigger(input.right_trigger, profile.right_trigger) },
  };
}

export const DODGE_LABELS: Record<DodgeType, string> = {
  double_jump: 'DOUBLE JUMP',
  front_flip: 'FRONT FLIP',
  back_flip: 'BACK FLIP',
  left_flip: 'LEFT FLIP',
  right_flip: 'RIGHT FLIP',
  diagonal_front_left: 'DIAGONAL FRONT LEFT',
  diagonal_front_right: 'DIAGONAL FRONT RIGHT',
  diagonal_back_left: 'DIAGONAL BACK LEFT',
  diagonal_back_right: 'DIAGONAL BACK RIGHT',
};
