import { describe, expect, it } from 'vitest';
import { processStick, stickMapper } from '../../math/deadzone';
import { defaultStick, normalizeProfile } from '../../math/presets';
import {
  computeGainField,
  deadzoneArea,
  diagonalReach,
  diffField,
  frobeniusNorm,
  gainColor,
  numericJacobian,
  sampleGainForStick,
  spectralNorm,
  stickGeometry,
  staticCompare,
} from './heatmapMath';
import { findProPreset, PRO_PRESETS, presetCopy, presetProfile, searchPresets } from './proPresetLibrary';

const grid = (n: number) => {
  const pts: { x: number; y: number }[] = [];
  for (let j = 0; j < n; j++) for (let i = 0; i < n; i++) pts.push({ x: -1 + (2 * i) / (n - 1), y: -1 + (2 * j) / (n - 1) });
  return pts;
};

describe('universal deadzone preset library', () => {
  it('contains 17 presets with unique ids', () => {
    expect(PRO_PRESETS).toHaveLength(17);
    expect(new Set(PRO_PRESETS.map((p) => p.id)).size).toBe(17);
    for (const p of PRO_PRESETS) {
      expect(p.profile.id).toBe(p.id);
      expect(p.tags.length).toBeGreaterThan(0);
      expect(p.rationale.length).toBeGreaterThan(0);
    }
  });

  it('every preset is schema-valid (round-trips normalizeProfile unchanged)', () => {
    for (const p of PRO_PRESETS) {
      expect(normalizeProfile(JSON.parse(JSON.stringify(p.profile)))).toEqual(p.profile);
    }
  });

  it.each(PRO_PRESETS.map((p) => [p.name, p] as const))('%s produces finite outputs bounded in [-1, 1]', (_name, p) => {
    for (const stick of [p.profile.left_stick, p.profile.right_stick]) {
      for (const raw of [...grid(21), { x: 0, y: 0 }, { x: 1.2, y: -1.3 }]) {
        const o = processStick(raw, stick);
        expect(Number.isFinite(o.x) && Number.isFinite(o.y)).toBe(true);
        expect(Math.abs(o.x)).toBeLessThanOrEqual(1);
        expect(Math.abs(o.y)).toBeLessThanOrEqual(1);
      }
    }
  });

  it('includes the new deadzone shapes (diamond, ellipse, superellipse, octagon, clipped)', () => {
    expect(findProPreset('preset-diamond-l1')!.profile.left_stick.inner_shape).toBe('diamond');
    expect(findProPreset('preset-ellipse-asymmetric')!.profile.left_stick.inner_shape).toBe('ellipse');
    expect(findProPreset('preset-superellipse-star')!.profile.left_stick.inner_shape).toBe('superellipse');
    expect(findProPreset('preset-octagonal-gate')!.profile.left_stick.outer_shape).toBe('octagon');
    expect(findProPreset('preset-clipped-raw-slope')!.profile.left_stick.deadzone_rescale).toBe('clipped');
  });

  it('copies get fresh ids and are deep clones', () => {
    const base = findProPreset('preset-pure-circle')!;
    const c = presetCopy(base);
    expect(c.id).not.toBe(base.id);
    expect(c.name).toMatch(/\(copy\)$/);
    const applied = presetProfile(base);
    applied.left_stick.inner_deadzone = 0.5;
    expect(base.profile.left_stick.inner_deadzone).toBe(0.05);
  });

  it('search and tag filters narrow results', () => {
    expect(searchPresets(PRO_PRESETS, '', [])).toHaveLength(PRO_PRESETS.length);
    expect(searchPresets(PRO_PRESETS, 'speedflip', []).map((p) => p.id)).toEqual(['preset-diagonal-lock']);
    expect(searchPresets(PRO_PRESETS, 'octagon', []).map((p) => p.id)).toContain('preset-octagonal-gate');
    const sq = searchPresets(PRO_PRESETS, '', ['Squircle']);
    expect(sq.length).toBeGreaterThan(0);
    expect(sq.every((p) => p.tags.includes('Squircle'))).toBe(true);
    expect(searchPresets(PRO_PRESETS, 'zzzz-nope', [])).toHaveLength(0);
  });
});

describe('Jacobian / heatmap math', () => {
  const linearCircle = defaultStick({ inner_shape: 'circle', inner_deadzone: 0, outer_deadzone: 1, outer_shape: 'circle', response_curve: 'linear' });

  it('norms of the identity are 1', () => {
    const I = { a: 1, b: 0, c: 0, d: 1 };
    expect(spectralNorm(I)).toBeCloseTo(1, 12);
    expect(frobeniusNorm(I)).toBeCloseTo(1, 12);
    expect(spectralNorm({ a: 2, b: 0, c: 0, d: 0.5 })).toBeCloseTo(2, 12);
  });

  it('returns 0.0 gain inside the inner deadzone', () => {
    const cfg = defaultStick({ inner_shape: 'circle', inner_deadzone: 0.1 });
    for (const [x, y] of [[0, 0], [0.03, 0.02], [-0.05, 0.04]]) {
      const s = sampleGainForStick(cfg, x, y);
      expect(s.gain).toBe(0);
      expect(s.out).toEqual({ x: 0, y: 0 });
    }
    const cross = defaultStick({ inner_shape: 'cross', inner_deadzone: 0.08 });
    expect(sampleGainForStick(cross, 0.02, -0.03).gain).toBe(0);
  });

  it('returns ~1.0 gain everywhere for a linear circle', () => {
    for (const [x, y] of [[0.3, 0.2], [-0.5, 0.1], [0.1, -0.7], [0.45, 0.45]]) {
      expect(sampleGainForStick(linearCircle, x, y, 'spectral').gain).toBeCloseTo(1, 4);
      expect(sampleGainForStick(linearCircle, x, y, 'frobenius').gain).toBeCloseTo(1, 4);
      expect(sampleGainForStick(linearCircle, x, y).reach).toBeCloseTo(1, 6);
    }
  });

  it('flags the clamped region past the outer deadzone as saturated', () => {
    const cfg = defaultStick({ inner_shape: 'circle', inner_deadzone: 0.05, outer_deadzone: 0.8, outer_shape: 'circle' });
    expect(sampleGainForStick(cfg, 0.9, 0).saturated).toBe(true);
    expect(sampleGainForStick(cfg, 0.4, 0).saturated).toBe(false);
  });

  it('square gate shows diagonal reach > 1', () => {
    const sq = findProPreset('preset-steam-square')!.profile.left_stick;
    expect(diagonalReach(sq)).toBeGreaterThan(1.3);
    expect(diagonalReach(linearCircle)).toBeCloseTo(1, 6);
  });

  it('gain field is NaN outside the disk and finite inside', () => {
    const f = computeGainField(linearCircle, 32, 'jacobian');
    expect(Number.isNaN(f.values[0])).toBe(true);
    const mid = 16 * 32 + 20;
    expect(f.values[mid]).toBeCloseTo(1, 3);
    expect(f.maxValue).toBeGreaterThan(0.9);
  });

  it('gain colours distinguish deadzone, linear and saturated', () => {
    expect(gainColor(0)).not.toEqual(gainColor(1));
    expect(gainColor(1, true)).not.toEqual(gainColor(1));
    expect(gainColor(1)).toEqual([52, 211, 153]);
  });

  it('numeric Jacobian matches the analytic scale of a radial deadzone', () => {
    const cfg = defaultStick({ inner_shape: 'circle', inner_deadzone: 0.1, outer_deadzone: 0.9, outer_shape: 'circle' });
    const j = numericJacobian(stickMapper(cfg), 0.5, 0);
    expect(j.a).toBeCloseTo(1 / 0.8, 3);
    expect(j.d).toBeCloseTo((0.4 / 0.8) / 0.5, 3);
  });
});

describe('difference vector field', () => {
  it('is exactly 0 when comparing a profile to itself', () => {
    for (const p of PRO_PRESETS) {
      const f = diffField(p.profile.left_stick, structuredClone(p.profile.left_stick), 17);
      expect(f.maxMag).toBe(0);
      expect(f.meanMag).toBe(0);
      expect(f.vectors.every((v) => v.dx === 0 && v.dy === 0)).toBe(true);
    }
    const s = staticCompare(PRO_PRESETS[0].profile, PRO_PRESETS[0].profile);
    expect(s.maxDelta).toBe(0);
    expect(s.diagA).toBe(s.diagB);
  });

  it('larger inner deadzone increases deadzone area', () => {
    const small = defaultStick({ inner_shape: 'circle', inner_deadzone: 0.05 });
    const large = defaultStick({ inner_shape: 'circle', inner_deadzone: 0.25 });
    expect(deadzoneArea(large)).toBeGreaterThan(deadzoneArea(small));
  });

  it('detects diagonal divergence between circle and square gates', () => {
    const circle = findProPreset('preset-pure-circle')!.profile.left_stick;
    const square = findProPreset('preset-steam-square')!.profile.left_stick;
    const f = diffField(circle, square, 17);
    expect(f.maxMag).toBeGreaterThan(0.2);
    expect(Math.abs(Math.abs(f.maxAt.x) - Math.abs(f.maxAt.y))).toBeLessThan(0.3);
  });

  it('builds stick geometry with a deadzone contour inside the inner radius', () => {
    const g = stickGeometry(defaultStick({ inner_shape: 'circle', inner_deadzone: 0.1 }));
    expect(g.gate.length).toBe(180);
    for (const p of g.deadzone) expect(Math.hypot(p.x, p.y)).toBeCloseTo(0.1, 4);
  });
});
