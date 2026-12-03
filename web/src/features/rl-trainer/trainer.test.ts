import { describe, expect, it } from 'vitest';
import { defaultStick } from '../../math/presets';
import type { Vec2 } from '../../math/types';
import {
  analyzeCircularity,
  addReachSample,
  CAPTURE_BINS,
  sectorIndex,
  circularityError,
  createReachCapture,
  demoStickData,
  restStats,
  sectorAngle,
  sectorRadii,
  SECTOR_COUNT,
} from './circularityMath';
import { DrillTracker, readAxis, suggestAxialDeadzone, type DrillAttempt } from './drillMath';
import {
  analyzeSpeedflip,
  gradeForScore,
  simulateSpeedflip,
  SpeedflipDetector,
  suggestSpeedflipTuning,
  type SimulatedSpeedflipParams,
} from './speedflipAnalyzer';
import { detectHzTier, percentile } from './stats';

const perfect: SimulatedSpeedflipParams = { side: 'left', angleDeg: 30, jumpToFlipMs: 80, cancelMs: 40, cancelDeviationDeg: 0 };

describe('speedflipAnalyzer', () => {
  it('grades a perfect speedflip as S-tier', () => {
    const r = analyzeSpeedflip(simulateSpeedflip(perfect), 'left');
    expect(r.attempt_detected).toBe(true);
    expect(r.side).toBe('left');
    expect(r.flip_angle_deg).toBeCloseTo(30, 3);
    expect(r.cancel_detected).toBe(true);
    expect(r.cancel_time_ms).toBeCloseTo(40, 0);
    expect(r.cancel_verticality_deg).toBeCloseTo(0, 3);
    expect(r.first_jump_to_flip_ms).toBeCloseTo(80, 0);
    expect(r.boost_held).toBe(true);
    expect(r.score).toBe(100);
    expect(r.grade).toBe('S');
    expect(r.trace.length).toBeGreaterThan(10);
  });

  it('works for right-side flips too', () => {
    const r = analyzeSpeedflip(simulateSpeedflip({ ...perfect, side: 'right', angleDeg: 28 }), 'right');
    expect(r.side).toBe('right');
    expect(r.flip_x).toBeGreaterThan(0);
    expect(r.grade).toBe('S');
  });

  it('penalises a slow cancel', () => {
    const r = analyzeSpeedflip(simulateSpeedflip({ ...perfect, cancelMs: 150 }), 'left');
    expect(r.cancel_time_ms).toBeCloseTo(150, 0);
    expect(r.score).toBeLessThan(70);
    expect(r.score).toBeGreaterThan(60);
    expect(r.grade).toBe('C');
    expect(r.recommendations.some((s) => /cancel took/i.test(s))).toBe(true);
    // A merely late (80 ms) cancel costs a grade, not the attempt.
    const late = analyzeSpeedflip(simulateSpeedflip({ ...perfect, cancelMs: 80 }), 'left');
    expect(late.grade).toBe('A');
    expect(late.score).toBeLessThan(r.score + 30);
  });

  it('reports a missing cancel', () => {
    const r = analyzeSpeedflip(simulateSpeedflip({ ...perfect, cancelMs: 600 }), 'left');
    expect(r.cancel_detected).toBe(false);
    expect(r.recommendations.some((s) => /no flip cancel/i.test(s))).toBe(true);
    expect(r.score).toBeLessThanOrEqual(45);
  });

  it('penalises the wrong flip angle and suggests a rotation offset', () => {
    const samples = simulateSpeedflip({ ...perfect, angleDeg: 60 });
    const r = analyzeSpeedflip(samples, 'left');
    expect(r.flip_angle_deg).toBeCloseTo(60, 3);
    expect(r.grade).not.toBe('S');
    expect(r.score).toBeLessThanOrEqual(65);
    expect(r.recommendations.some((s) => /too wide/i.test(s))).toBe(true);

    const sugg = suggestSpeedflipTuning([r], defaultStick(), 'left');
    const rot = sugg.find((s) => s.id === 'rotation');
    expect(rot?.patch.rotation_deg).toBe(-30); // CW narrows a left flip
    expect(rot?.label).toBe('Apply -30° Rotation Offset');
  });

  it('suggests a positive rotation for a narrow left flip and squircle for a circular gate', () => {
    const r = analyzeSpeedflip(simulateSpeedflip({ ...perfect, angleDeg: 26 }), 'left');
    const r2 = analyzeSpeedflip(simulateSpeedflip({ ...perfect, angleDeg: 22 }), 'left');
    const sugg = suggestSpeedflipTuning([r, r2], defaultStick(), 'left');
    expect(sugg.find((s) => s.id === 'rotation')?.patch.rotation_deg).toBe(6);
    expect(sugg.find((s) => s.id === 'squircle')?.patch).toMatchObject({ outer_shape: 'square', square_algorithm: 'fernandez_guasti' });
  });

  it('measures cancel verticality and suggests an axial snap', () => {
    const r = analyzeSpeedflip(simulateSpeedflip({ ...perfect, cancelDeviationDeg: 14 }), 'left');
    expect(r.cancel_verticality_deg).toBeCloseTo(14, 3);
    expect(r.score).toBeLessThan(100);
    const axial = suggestSpeedflipTuning([r], defaultStick(), 'left').find((s) => s.id === 'axial');
    expect(axial?.patch.inner_shape).toBe('hybrid');
    expect(axial?.patch.axial_deadzone).toBeGreaterThan(0.1);
  });

  it('treats a weak second jump as a double jump', () => {
    const samples = simulateSpeedflip(perfect).map((s) => ({ ...s, x: s.x * 0.3, y: s.y * 0.3 }));
    const r = analyzeSpeedflip(samples, 'left');
    expect(r.side).toBeNull();
    expect(r.recommendations[0]).toMatch(/double jump/);
  });

  it('streaming detector emits exactly one report per attempt', () => {
    const det = new SpeedflipDetector('left');
    const a = simulateSpeedflip(perfect);
    const b = simulateSpeedflip({ ...perfect, side: 'left', cancelMs: 90, startT: a[a.length - 1].t + 500 });
    const reports = [...a, ...b].map((s) => det.push(s)).filter((r) => r !== null);
    expect(reports).toHaveLength(2);
    expect(reports[0]!.grade).toBe('S');
    expect(reports[1]!.cancel_time_ms).toBeCloseTo(90, 0);
  });

  it('maps scores to grades', () => {
    expect([95, 85, 70, 55, 10].map(gradeForScore)).toEqual(['S', 'A', 'B', 'C', 'D']);
  });
});

function ellipseCapture(center: Vec2, px: number, nx: number, py: number, ny: number, n = 1440) {
  const cap = createReachCapture();
  for (let i = 0; i < n; i++) {
    const a = (i / n) * 2 * Math.PI;
    const c = Math.cos(a);
    const s = Math.sin(a);
    addReachSample(cap, { x: center.x + c * (c >= 0 ? px : nx), y: center.y + s * (s >= 0 ? py : ny) });
  }
  return cap;
}

describe('circularityMath', () => {
  it('perfect unit circle → 0% error, full coverage, neutral calibration', () => {
    const cap = createReachCapture();
    for (let i = 0; i < SECTOR_COUNT; i++) addReachSample(cap, { x: Math.cos(sectorAngle(i)), y: Math.sin(sectorAngle(i)) });
    // Exact axis extremes too.
    for (const p of [{ x: 1, y: 0 }, { x: -1, y: 0 }, { x: 0, y: 1 }, { x: 0, y: -1 }]) addReachSample(cap, p);
    const rep = analyzeCircularity(cap, restStats([{ x: 0, y: 0 }]));
    expect(rep.avg_error_pct).toBeCloseTo(0, 6);
    expect(rep.max_error_pct).toBeCloseTo(0, 6);
    expect(rep.coverage_pct).toBe(100);
    const c = rep.recommended_calibration;
    expect(c.center_x).toBeCloseTo(0, 6);
    expect(c.scale_pos_x).toBeCloseTo(1, 6);
    expect(c.scale_neg_y).toBeCloseTo(1, 6);
    expect(c.recommended_outer_deadzone).toBeCloseTo(0.98, 6);
  });

  it('squashed, off-center oval → accurate per-side scales and deadzone suggestion', () => {
    const center = { x: 0.04, y: -0.03 };
    const cap = ellipseCapture(center, 0.85, 0.95, 1.0, 0.9);
    const rest: Vec2[] = [];
    for (let i = 0; i < 400; i++) {
      const a = (i / 400) * 2 * Math.PI;
      rest.push({ x: center.x + 0.02 * Math.cos(a), y: center.y + 0.02 * Math.sin(a) });
    }
    const rs = restStats(rest)!;
    expect(rs.center_x).toBeCloseTo(0.04, 6);
    expect(rs.center_y).toBeCloseTo(-0.03, 6);
    expect(rs.jitter_radius).toBeCloseTo(0.02, 6);

    const rep = analyzeCircularity(cap, rs);
    expect(rep.avg_error_pct).toBeGreaterThan(3); // raw gate is clearly non-circular
    expect(rep.max_error_pct).toBeGreaterThan(9);
    expect(rep.rest_drift).toBeCloseTo(0.05, 6);

    const c = rep.recommended_calibration;
    expect(c.center_x).toBeCloseTo(0.04, 4);
    expect(c.center_y).toBeCloseTo(-0.03, 4);
    expect(c.scale_pos_x).toBeCloseTo(0.85, 3);
    expect(c.scale_neg_x).toBeCloseTo(0.95, 3);
    expect(c.scale_pos_y).toBeCloseTo(1.0, 3);
    expect(c.scale_neg_y).toBeCloseTo(0.9, 3);
    // Calibration makes it round again.
    expect(rep.calibrated_avg_error_pct).toBeLessThan(0.5);
    // Jitter 0.02 / min scale 0.85 * 1.5 + 0.015 ≈ 0.0503 → 0.055 (ceil to 0.005).
    expect(c.recommended_inner_deadzone).toBeCloseTo(0.055, 6);
    expect(c.recommended_outer_deadzone).toBeGreaterThanOrEqual(0.97);
    expect(c.recommended_outer_deadzone).toBeLessThanOrEqual(0.98);
  });

  it('under-reaching gate lowers the recommended outer deadzone; empty capture is neutral', () => {
    const cap = ellipseCapture({ x: 0, y: 0 }, 1, 1, 1, 1);
    // Dent the whole 45°–50° sector so that diagonal under-reaches after calibration.
    for (let d = 45; d < 50; d++) {
      const a = ((d + 0.5) * Math.PI) / 180;
      const dent = { x: Math.cos(a) * 0.86, y: Math.sin(a) * 0.86 };
      cap.points[sectorIndex(dent.x, dent.y, CAPTURE_BINS)] = dent;
    }
    const cal = analyzeCircularity(cap, null).recommended_calibration;
    expect(cal.recommended_inner_deadzone).toBe(0.05);
    expect(cal.recommended_outer_deadzone).toBeLessThan(0.98);

    const empty = analyzeCircularity(createReachCapture(), null);
    expect(empty.coverage_pct).toBe(0);
    expect(empty.recommended_calibration.scale_pos_x).toBe(1);
  });

  it('error helper and demo data behave', () => {
    const e = circularityError([1.1, 0.9, 0, 0]);
    expect(e.avg_error_pct).toBeCloseTo(10, 6);
    expect(e.coverage_pct).toBe(50);
    const demo = demoStickData();
    const rep = analyzeCircularity(demo.capture, restStats(demo.rest));
    expect(rep.coverage_pct).toBe(100);
    expect(rep.calibrated_avg_error_pct).toBeLessThan(rep.avg_error_pct);
    expect(sectorRadii(demo.capture).length).toBe(SECTOR_COUNT);
  });
});

describe('half-flip / stall drill', () => {
  it('reads axis deviation and bleed', () => {
    const r = readAxis({ x: 0.1, y: -0.99 }, 'halfflip');
    expect(r.deviation_deg).toBeCloseTo(Math.atan2(0.1, 0.99) * (180 / Math.PI), 6);
    expect(r.bleed_ratio).toBeCloseTo(0.1 / 0.99, 6);
    expect(r.engaged).toBe(true);
    expect(readAxis({ x: -0.95, y: 0.05 }, 'stall').engaged).toBe(true);
  });

  it('tracks pass / fail attempts and sizes the axial snap', () => {
    const tr = new DrillTracker('halfflip');
    const run = (t0: number, bleed: number) => {
      let res: DrillAttempt | null = null;
      for (let t = 0; t <= 300; t += 10) {
        const v = t < 250 ? { x: bleed, y: -1 } : { x: 0, y: 0 };
        res = tr.push(t0 + t, v, v) ?? res;
      }
      return res;
    };
    const pass = run(0, 0)!;
    const fail = run(1000, 0.08)!;
    expect(pass.passed).toBe(true);
    expect(fail.passed).toBe(false);
    expect(fail.p95_raw_ortho).toBeCloseTo(0.08, 6);
    const axial = suggestAxialDeadzone([fail], defaultStick())!;
    expect(axial).toBeGreaterThanOrEqual(0.09);
    expect(axial).toBeLessThanOrEqual(0.12);
  });
});

describe('stats', () => {
  it('percentile & Hz tiers', () => {
    expect(percentile([1, 2, 3, 4, 5], 50)).toBe(3);
    expect(percentile([], 99)).toBe(0);
    expect(detectHzTier(990)).toBe(1000);
    expect(detectHzTier(240)).toBe(250);
    expect(detectHzTier(10)).toBe(0);
  });
});
