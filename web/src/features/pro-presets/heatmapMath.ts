// Pure math for the comparator & sensitivity heatmap: numerical Jacobians,
// difference vector fields, deadzone contours, warped grids and A/B stats.

import { processStick, simulateRocketLeague, stickMapper } from '../../math/deadzone';
import type { Profile, RlResult, StickConfig, Vec2 } from '../../math/types';

export type Mapper = (x: number, y: number) => Vec2;

// ───────────────────────────── Jacobian / gain ─────────────────────────────

export interface Jacobian {
  /** ∂out_x/∂x, ∂out_x/∂y, ∂out_y/∂x, ∂out_y/∂y */
  a: number;
  b: number;
  c: number;
  d: number;
}

/** Central-difference Jacobian of the stick transform at raw (x, y). */
export function numericJacobian(map: Mapper, x: number, y: number, h = 2e-3): Jacobian {
  const px = map(x + h, y);
  const nx = map(x - h, y);
  const py = map(x, y + h);
  const ny = map(x, y - h);
  const inv = 1 / (2 * h);
  return {
    a: (px.x - nx.x) * inv,
    b: (py.x - ny.x) * inv,
    c: (px.y - nx.y) * inv,
    d: (py.y - ny.y) * inv,
  };
}

/** Largest singular value of a 2×2 matrix — the max local stretch factor. */
export function spectralNorm(j: Jacobian): number {
  const s = j.a * j.a + j.b * j.b + j.c * j.c + j.d * j.d;
  const det = j.a * j.d - j.b * j.c;
  const disc = Math.max(0, s * s - 4 * det * det);
  return Math.sqrt(Math.max(0, (s + Math.sqrt(disc)) / 2));
}

/** RMS-normalised Frobenius norm (‖J‖_F / √2) — equals 1.0 for the identity. */
export function frobeniusNorm(j: Jacobian): number {
  return Math.sqrt((j.a * j.a + j.b * j.b + j.c * j.c + j.d * j.d) / 2);
}

export type GainNorm = 'spectral' | 'frobenius';
export type HeatmapMode = 'jacobian' | 'diagonal';

export interface GainSample {
  raw: Vec2;
  out: Vec2;
  /** ‖J‖ (spectral or RMS-Frobenius). */
  gain: number;
  /** Directional derivative magnitude along the radial direction — how much pushing further still helps. */
  radialGain: number;
  /** |out| / |raw| — effective reach multiplier (diagonal-gain mode). */
  reach: number;
  /** Output is pinned against the gate: pushing further outward changes nothing. */
  saturated: boolean;
}

const SAT_RADIAL_EPS = 0.02;

export function sampleGain(map: Mapper, x: number, y: number, norm: GainNorm = 'spectral', h = 2e-3): GainSample {
  const out = map(x, y);
  const j = numericJacobian(map, x, y, h);
  const gain = norm === 'spectral' ? spectralNorm(j) : frobeniusNorm(j);
  const r = Math.hypot(x, y);
  let radialGain = gain;
  if (r > 1e-6) {
    const ux = x / r;
    const uy = y / r;
    radialGain = Math.hypot(j.a * ux + j.b * uy, j.c * ux + j.d * uy);
  }
  const outMag = Math.hypot(out.x, out.y);
  const reach = r > 1e-6 ? outMag / r : 0;
  const saturated = outMag > 0.5 && radialGain < SAT_RADIAL_EPS;
  return { raw: { x, y }, out, gain, radialGain, reach, saturated };
}

export function sampleGainForStick(cfg: StickConfig, x: number, y: number, norm: GainNorm = 'spectral'): GainSample {
  return sampleGain(stickMapper(cfg), x, y, norm);
}

export interface GainField {
  res: number;
  /** Row-major, y top-to-bottom (+1 → -1). NaN outside the unit disk. */
  values: Float32Array;
  saturated: Uint8Array;
  maxValue: number;
}

/** Sample gain (Jacobian or reach) over a res×res raster of the unit disk. */
export function computeGainField(cfg: StickConfig, res: number, mode: HeatmapMode, norm: GainNorm = 'spectral'): GainField {
  const map = stickMapper(cfg);
  const values = new Float32Array(res * res);
  const saturated = new Uint8Array(res * res);
  const h = Math.min(4e-3, 1 / res);
  let maxValue = 0;
  for (let j = 0; j < res; j++) {
    const y = 1 - ((j + 0.5) / res) * 2;
    for (let i = 0; i < res; i++) {
      const x = ((i + 0.5) / res) * 2 - 1;
      const k = j * res + i;
      if (x * x + y * y > 1) {
        values[k] = Number.NaN;
        continue;
      }
      const s = sampleGain(map, x, y, norm, h);
      const v = mode === 'jacobian' ? s.gain : s.reach;
      values[k] = v;
      saturated[k] = s.saturated ? 1 : 0;
      if (v > maxValue) maxValue = v;
    }
  }
  return { res, values, saturated, maxValue };
}

// ───────────────────────────── Colour scale ─────────────────────────────

type RGB = [number, number, number];
export const DEADZONE_RGB: RGB = [22, 27, 38];
export const SATURATED_RGB: RGB = [168, 85, 247];
const GAIN_STOPS: [number, RGB][] = [
  [0, [30, 41, 59]],
  [0.35, [30, 64, 125]],
  [0.7, [8, 145, 178]],
  [1.0, [52, 211, 153]],
  [1.5, [245, 158, 11]],
  [2.2, [244, 63, 94]],
];
export const GAIN_SCALE_MAX = 2.2;

/** Map a gain multiplier to RGB: 0 deadzone → 1.0 linear (emerald) → 1.5+ accelerated (amber → rose). */
export function gainColor(g: number, saturated = false): RGB {
  if (saturated) return SATURATED_RGB;
  if (!(g > 1e-4)) return DEADZONE_RGB;
  if (g >= GAIN_STOPS[GAIN_STOPS.length - 1][0]) return GAIN_STOPS[GAIN_STOPS.length - 1][1];
  for (let k = 0; k < GAIN_STOPS.length - 1; k++) {
    const [g0, c0] = GAIN_STOPS[k];
    const [g1, c1] = GAIN_STOPS[k + 1];
    if (g <= g1) {
      const t = (g - g0) / (g1 - g0);
      return [c0[0] + (c1[0] - c0[0]) * t, c0[1] + (c1[1] - c0[1]) * t, c0[2] + (c1[2] - c0[2]) * t];
    }
  }
  return GAIN_STOPS[GAIN_STOPS.length - 1][1];
}

export function gainGradientCss(): string {
  return `linear-gradient(to right, ${GAIN_STOPS.map(([g, c]) => `rgb(${c.join(',')}) ${((g / GAIN_SCALE_MAX) * 100).toFixed(1)}%`).join(', ')})`;
}

// ───────────────────────────── Difference vector field ─────────────────────────────

export interface DiffVector {
  x: number;
  y: number;
  dx: number;
  dy: number;
  mag: number;
}

export interface DiffField {
  vectors: DiffVector[];
  maxMag: number;
  meanMag: number;
  maxAt: Vec2;
}

/** Sample Output_B − Output_A on an n×n grid clipped to the unit disk. */
export function diffField(a: StickConfig, b: StickConfig, n = 17): DiffField {
  const ma = stickMapper(a);
  const mb = stickMapper(b);
  const vectors: DiffVector[] = [];
  let maxMag = 0;
  let sum = 0;
  let maxAt: Vec2 = { x: 0, y: 0 };
  for (let j = 0; j < n; j++) {
    const y = n === 1 ? 0 : 1 - (2 * j) / (n - 1);
    for (let i = 0; i < n; i++) {
      const x = n === 1 ? 0 : -1 + (2 * i) / (n - 1);
      if (x * x + y * y > 1 + 1e-9) continue;
      const oa = ma(x, y);
      const ob = mb(x, y);
      const dx = ob.x - oa.x;
      const dy = ob.y - oa.y;
      const mag = Math.hypot(dx, dy);
      vectors.push({ x, y, dx, dy, mag });
      sum += mag;
      if (mag > maxMag) {
        maxMag = mag;
        maxAt = { x, y };
      }
    }
  }
  return { vectors, maxMag, meanMag: vectors.length ? sum / vectors.length : 0, maxAt };
}

/** Colour for a displacement magnitude: subtle slate → amber → rose. */
export function diffColor(mag: number): string {
  const stops: [number, RGB][] = [
    [0, [71, 85, 105]],
    [0.04, [100, 116, 139]],
    [0.12, [245, 158, 11]],
    [0.3, [251, 113, 133]],
  ];
  if (mag >= stops[stops.length - 1][0]) return `rgb(${stops[stops.length - 1][1].join(',')})`;
  for (let k = 0; k < stops.length - 1; k++) {
    const [m0, c0] = stops[k];
    const [m1, c1] = stops[k + 1];
    if (mag <= m1) {
      const t = (mag - m0) / (m1 - m0);
      return `rgb(${c0.map((v, i) => Math.round(v + (c1[i] - v) * t)).join(',')})`;
    }
  }
  return `rgb(${stops[0][1].join(',')})`;
}

// ───────────────────────────── Geometry for stick panes ─────────────────────────────

export interface StickGeometry {
  /** Raw-space boundary of the region where output is exactly (0, 0). */
  deadzone: Vec2[];
  /** Raw grid lines (clipped to unit disk) mapped into output space. */
  warped: Vec2[][];
  /** Image of the raw unit circle — the effective output gate. */
  gate: Vec2[];
}

const isZero = (p: Vec2) => p.x === 0 && p.y === 0;

/** Ray-march the zero-output region: for each angle, binary search the first radius with non-zero output. */
export function deadzoneContour(map: Mapper, n = 144): Vec2[] {
  const pts: Vec2[] = [];
  for (let k = 0; k < n; k++) {
    const t = (k / n) * Math.PI * 2;
    const c = Math.cos(t);
    const s = Math.sin(t);
    let lo = 0;
    let hi = 1;
    if (!isZero(map(c * 1e-4, s * 1e-4))) {
      pts.push({ x: 0, y: 0 });
      continue;
    }
    if (isZero(map(c, s))) {
      pts.push({ x: c, y: s });
      continue;
    }
    for (let it = 0; it < 22; it++) {
      const mid = (lo + hi) / 2;
      if (isZero(map(c * mid, s * mid))) lo = mid;
      else hi = mid;
    }
    pts.push({ x: c * lo, y: s * lo });
  }
  return pts;
}

export function stickGeometry(cfg: StickConfig, lines = 9, samples = 48): StickGeometry {
  const map = stickMapper(cfg);
  const warped: Vec2[][] = [];
  for (let k = 0; k < lines; k++) {
    const v = -1 + (2 * k) / (lines - 1);
    const ext = Math.sqrt(Math.max(0, 1 - v * v));
    if (ext < 1e-6) continue;
    const vert: Vec2[] = [];
    const horiz: Vec2[] = [];
    for (let i = 0; i <= samples; i++) {
      const u = -ext + (2 * ext * i) / samples;
      vert.push(map(v, u));
      horiz.push(map(u, v));
    }
    warped.push(vert, horiz);
  }
  const gate: Vec2[] = [];
  for (let i = 0; i < 180; i++) {
    const t = (i / 180) * Math.PI * 2;
    gate.push(map(Math.cos(t), Math.sin(t)));
  }
  return { deadzone: deadzoneContour(map), warped, gate };
}

// ───────────────────────────── A/B statistics ─────────────────────────────

/** Output magnitude at full 45° (up-right) deflection — 1.0 = circle, ~1.41 = full square. */
export function diagonalReach(cfg: StickConfig): number {
  const o = processStick({ x: Math.SQRT1_2, y: Math.SQRT1_2 }, cfg);
  return Math.hypot(o.x, o.y);
}

/** Fraction (0–1) of the raw unit disk that outputs zero (deadzone coverage). */
export function deadzoneArea(cfg: StickConfig, n = 64): number {
  const map = stickMapper(cfg);
  let inside = 0;
  let dead = 0;
  for (let j = 0; j < n; j++) {
    const y = -1 + ((j + 0.5) / n) * 2;
    for (let i = 0; i < n; i++) {
      const x = -1 + ((i + 0.5) / n) * 2;
      if (x * x + y * y > 1) continue;
      inside++;
      const o = map(x, y);
      if (o.x === 0 && o.y === 0) dead++;
    }
  }
  return inside ? dead / inside : 0;
}

/** Output magnitude at full 0° cardinal deflection. */
export function cardinalReach(cfg: StickConfig): number {
  const o = processStick({ x: 1, y: 0 }, cfg);
  return Math.hypot(o.x, o.y);
}

/** Fraction (0–1) of the raw unit disk whose output triggers a dodge (legacy export). */
export function dodgeArea(profile: Profile, n = 64): number {
  const map = stickMapper(profile.left_stick);
  let inside = 0;
  let dodge = 0;
  for (let j = 0; j < n; j++) {
    const y = -1 + ((j + 0.5) / n) * 2;
    for (let i = 0; i < n; i++) {
      const x = -1 + ((i + 0.5) / n) * 2;
      if (x * x + y * y > 1) continue;
      inside++;
      if (simulateRocketLeague(map(x, y), profile.rocket_league).will_dodge) dodge++;
    }
  }
  return inside ? dodge / inside : 0;
}

export interface StaticCompare {
  diagA: number;
  diagB: number;
  cardinalA: number;
  cardinalB: number;
  deadzoneAreaA: number;
  deadzoneAreaB: number;
  dodgeAreaA: number;
  dodgeAreaB: number;
  maxDelta: number;
  meanDelta: number;
  maxDeltaAt: Vec2;
}

export function staticCompare(a: Profile, b: Profile): StaticCompare {
  const fine = diffField(a.left_stick, b.left_stick, 41);
  return {
    diagA: diagonalReach(a.left_stick),
    diagB: diagonalReach(b.left_stick),
    cardinalA: cardinalReach(a.left_stick),
    cardinalB: cardinalReach(b.left_stick),
    deadzoneAreaA: deadzoneArea(a.left_stick),
    deadzoneAreaB: deadzoneArea(b.left_stick),
    dodgeAreaA: dodgeArea(a),
    dodgeAreaB: dodgeArea(b),
    maxDelta: fine.maxMag,
    meanDelta: fine.meanMag,
    maxDeltaAt: fine.maxAt,
  };
}

export interface LiveCompare {
  outA: Vec2;
  outB: Vec2;
  rlA: RlResult;
  rlB: RlResult;
  delta: Vec2;
  yawDelta: number;
  pitchDelta: number;
}

export function liveCompare(a: Profile, b: Profile, raw: Vec2): LiveCompare {
  const outA = processStick(raw, a.left_stick);
  const outB = processStick(raw, b.left_stick);
  const rlA = simulateRocketLeague(outA, a.rocket_league);
  const rlB = simulateRocketLeague(outB, b.rocket_league);
  return {
    outA,
    outB,
    rlA,
    rlB,
    delta: { x: outB.x - outA.x, y: outB.y - outA.y },
    yawDelta: rlB.aerial_yaw - rlA.aerial_yaw,
    pitchDelta: rlB.aerial_pitch - rlA.aerial_pitch,
  };
}
