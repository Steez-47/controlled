import { describe, expect, it } from 'vitest';
import {
  applyAntiDeadzone,
  applyDeadzone,
  applyOuterShape,
  applyResponseCurve,
  calibrate,
  classifyDodge,
  compileSpline,
  computeFrame,
  curveFn,
  ellipticalGrid,
  fernandezGuasti,
  fritschCarlsonTangents,
  processStick,
  processStickStages,
  processTrigger,
  radialStretch,
  simulateRocketLeague,
  splineKnots,
  type StickConfig,
} from './deadzone';
import { PRESETS, defaultRocketLeague, defaultStick, defaultTrigger, normalizeProfile } from './presets';
import { exportVdf, importVdf, parseVdf, stringifyVdf, vdfFindAll, vdfGetStr, VdfParseError } from './vdf';

const S = Math.SQRT1_2;
const stick = (o: Partial<StickConfig> = {}) => defaultStick(o);
const close = (a: number, b: number, d = 6) => expect(a).toBeCloseTo(b, d);

describe('Stage 1 — calibration & rotation', () => {
  it('subtracts center drift and applies per-side scale', () => {
    const c = stick({
      calibration: { center_x: 0.1, center_y: -0.05, scale_pos_x: 0.8, scale_neg_x: 0.9, scale_pos_y: 1, scale_neg_y: 0.5 },
    });
    const p = calibrate({ x: 0.5, y: -0.3 }, c);
    close(p.x, 0.4 / 0.8);
    close(p.y, -0.25 / 0.5);
    const q = calibrate({ x: -0.8, y: 0.45 }, c);
    close(q.x, -0.9 / 0.9);
    close(q.y, 0.5);
  });
  it('rotates counter-clockwise in degrees', () => {
    const p = calibrate({ x: 1, y: 0 }, stick({ rotation_deg: 90 }));
    close(p.x, 0);
    close(p.y, 1);
  });
  it('swaps then inverts axes', () => {
    const p = calibrate({ x: 0.2, y: 0.7 }, stick({ swap_axes: true, invert_x: true }));
    close(p.x, -0.7);
    close(p.y, 0.2);
  });
});

describe('Stage 2 — inner/outer deadzone shapes', () => {
  it('none scales by 1/d_out preserving direction', () => {
    const p = applyDeadzone({ x: 0.3, y: 0.4 }, stick({ inner_shape: 'none', outer_deadzone: 0.5 }));
    close(p.x, 0.6);
    close(p.y, 0.8);
  });
  it('circle zeroes inside radius and rescales outside', () => {
    const c = stick({ inner_shape: 'circle', inner_deadzone: 0.2, outer_deadzone: 1 });
    expect(applyDeadzone({ x: 0.1, y: 0.1 }, c)).toEqual({ x: 0, y: 0 });
    const p = applyDeadzone({ x: 0.6, y: 0 }, c);
    close(p.x, 0.5);
    const q = applyDeadzone({ x: 0, y: 1.2 }, c);
    close(q.y, 1); // clamped
  });
  it('cross handles axes independently with separate Y deadzone', () => {
    const c = stick({ inner_shape: 'cross', inner_deadzone: 0.1, inner_deadzone_y: 0.3, outer_deadzone: 1 });
    const p = applyDeadzone({ x: 0.2, y: 0.25 }, c);
    close(p.x, 0.1 / 0.9);
    expect(p.y).toBe(0);
    const q = applyDeadzone({ x: -0.05, y: -0.65 }, c);
    expect(q.x).toBe(0);
    close(q.y, -0.5);
  });
  it('square uses Chebyshev distance', () => {
    const c = stick({ inner_shape: 'square', inner_deadzone: 0.2, outer_deadzone: 1 });
    expect(applyDeadzone({ x: 0.19, y: -0.19 }, c)).toEqual({ x: 0, y: 0 });
    const p = applyDeadzone({ x: 0.6, y: 0.3 }, c);
    close(p.x, 0.5);
    close(p.y, 0.25);
  });
  it('hybrid applies radial then axial snap', () => {
    const c = stick({ inner_shape: 'hybrid', inner_deadzone: 0, outer_deadzone: 1, axial_deadzone: 0.1 });
    const p = applyDeadzone({ x: 0.05, y: 0.8 }, c);
    expect(p.x).toBe(0);
    close(p.y, 0.7 / 0.9);
  });
  it('clamps outer deadzone above inner deadzone', () => {
    const c = stick({ inner_shape: 'circle', inner_deadzone: 0.5, outer_deadzone: 0.2 });
    const p = applyDeadzone({ x: 0.505, y: 0 }, c);
    close(p.x, 0.5); // d_out = 0.51
  });
});

describe('Stage 3 — response curves & Fritsch–Carlson spline', () => {
  it('named curves follow the contract exponents', () => {
    close(curveFn('aggressive', 1)(0.5), Math.pow(0.5, 0.65));
    close(curveFn('relaxed', 1)(0.5), Math.pow(0.5, 1.5));
    close(curveFn('wide', 1)(0.5), 0.25);
    close(curveFn('extra_wide', 1)(0.5), Math.pow(0.5, 2.75));
    close(curveFn('power', 10)(0.5), Math.pow(0.5, 4)); // exponent clamped to 4
    close(curveFn('power', 0.01)(0.5), Math.pow(0.5, 0.2));
  });
  it('adds missing implicit endpoints, sorts and dedupes knots (last wins)', () => {
    const k = splineKnots([
      { x: 0.7, y: 0.9 },
      { x: 0.3, y: 0.1 },
      { x: 0.3, y: 0.2 },
      { x: 1, y: 0.5 },
    ]);
    expect(k.map((p) => p.x)).toEqual([0, 0.3, 0.7, 1]);
    expect(k[1]).toEqual({ x: 0.3, y: 0.2 });
    expect(k[k.length - 1]).toEqual({ x: 1, y: 0.5 }); // explicit endpoint kept
    const e = splineKnots([]);
    expect(e).toEqual([
      { x: 0, y: 0 },
      { x: 1, y: 1 },
    ]);
    expect(compileSpline([{ x: Number.NaN, y: 0.5 }])(Number.NaN)).toBe(0);
  });
  it('interpolates the knots exactly', () => {
    const pts = [
      { x: 0.2, y: 0.05 },
      { x: 0.5, y: 0.3 },
      { x: 0.8, y: 0.85 },
    ];
    const f = compileSpline(pts);
    for (const p of pts) close(f(p.x), p.y);
    close(f(0), 0);
    close(f(1), 1);
  });
  it('is monotone non-decreasing even for harsh step-like data', () => {
    const pts = [
      { x: 0.1, y: 0.0 },
      { x: 0.15, y: 0.6 },
      { x: 0.2, y: 0.6 },
      { x: 0.25, y: 0.95 },
      { x: 0.9, y: 0.96 },
    ];
    const f = compileSpline(pts);
    let prev = -1;
    for (let i = 0; i <= 2000; i++) {
      const y = f(i / 2000);
      expect(y).toBeGreaterThanOrEqual(prev - 1e-12);
      expect(y).toBeGreaterThanOrEqual(0);
      expect(y).toBeLessThanOrEqual(1);
      prev = y;
    }
  });
  it('flat segments get zero tangents', () => {
    const k = splineKnots([
      { x: 0.3, y: 0.5 },
      { x: 0.6, y: 0.5 },
    ]);
    const m = fritschCarlsonTangents(k);
    expect(m[1]).toBe(0);
    expect(m[2]).toBe(0);
  });
  it('a linear spline reproduces identity', () => {
    const f = compileSpline(defaultStick().spline_points);
    for (const t of [0, 0.1, 0.33, 0.5, 0.77, 1]) close(f(t), t);
  });
  it('cross inner shape applies curve per axis; others radially', () => {
    const cross = applyResponseCurve({ x: 0.5, y: -0.5 }, stick({ inner_shape: 'cross', response_curve: 'wide' }));
    close(cross.x, 0.25);
    close(cross.y, -0.25);
    const radial = applyResponseCurve({ x: 0.3, y: 0.4 }, stick({ response_curve: 'wide' }));
    close(Math.hypot(radial.x, radial.y), 0.25);
    close(radial.y / radial.x, 0.4 / 0.3);
  });
});

describe('Stage 4 — circle → square mappings', () => {
  it('FG-squircle maps the 45° unit-circle point to the exact corner', () => {
    const p = fernandezGuasti(S, S, 1);
    close(p.x, 1);
    close(p.y, 1);
  });
  it('FG-squircle leaves cardinals untouched', () => {
    const p = fernandezGuasti(1, 0, 1);
    close(p.x, 1);
    close(p.y, 0);
    const q = fernandezGuasti(0, -0.6, 1);
    close(q.y, -0.6);
  });
  it('FG-squircle with s=0 is identity (on disk) and clamps outside disk', () => {
    const p = fernandezGuasti(0.3, 0.4, 0);
    close(p.x, 0.3);
    close(p.y, 0.4);
    const q = fernandezGuasti(2, 0, 0);
    close(q.x, 1);
  });
  it('FG-squircle is smooth & monotone along the unit circle (no kinks)', () => {
    let prevMax = 0;
    let prevD = Number.NaN;
    const N = 720;
    for (let i = 0; i <= N / 8; i++) {
      const a = (i / N) * 2 * Math.PI; // 0..45°
      const p = fernandezGuasti(Math.cos(a), Math.sin(a), 1);
      const cheb = Math.max(Math.abs(p.x), Math.abs(p.y));
      close(cheb, 1, 6); // lands on the square boundary
      expect(p.y).toBeGreaterThanOrEqual(prevMax - 1e-12);
      prevMax = p.y;
      if (i > 0) {
        const d = p.y;
        if (!Number.isNaN(prevD)) expect(Math.abs(d - prevD)).toBeLessThan(0.02);
        prevD = d;
      }
    }
  });
  it('radial stretch hits corners and respects squareness', () => {
    const p = radialStretch(S, S, 1);
    close(p.x, 1);
    close(p.y, 1);
    const h = radialStretch(S, S, 0.5);
    close(h.x, S * (1 + 0.5 * (Math.SQRT2 - 1)));
    const z = radialStretch(0, 0, 1);
    expect(z).toEqual({ x: 0, y: 0 });
  });
  it('elliptical grid maps circle to square', () => {
    const p = ellipticalGrid(S, S, 1);
    close(p.x, 1, 5);
    close(p.y, 1, 5);
    const c = ellipticalGrid(1, 0, 1);
    close(c.x, 1, 6);
    const h = ellipticalGrid(S, S, 0);
    close(h.x, S);
  });
  it('outer shapes circle & cross clamp correctly', () => {
    const c = applyOuterShape({ x: 1, y: 1 }, stick({ outer_shape: 'circle' }));
    close(Math.hypot(c.x, c.y), 1);
    const x = applyOuterShape({ x: 1.4, y: -1.2 }, stick({ outer_shape: 'cross' }));
    expect(x).toEqual({ x: 1, y: -1 });
  });
});

describe('Stage 5 — anti-deadzone', () => {
  it('cross anti-deadzone exactly cancels Rocket League cross deadzone', () => {
    const rlDz = 0.05;
    const c = stick({ anti_deadzone: rlDz, anti_deadzone_shape: 'cross' });
    for (const v of [0.01, 0.1, 0.37, 0.8, 1]) {
      const p = applyAntiDeadzone({ x: v, y: -v / 2 }, c);
      const rl = simulateRocketLeague(p, defaultRocketLeague({ controller_deadzone: rlDz, steering_sensitivity: 1, aerial_sensitivity: 1 }));
      close(rl.steer, v);
      close(rl.aerial_pitch, -v / 2);
    }
  });
  it('circle anti-deadzone lifts radius and preserves direction', () => {
    const c = stick({ anti_deadzone: 0.2, anti_deadzone_shape: 'circle' });
    const p = applyAntiDeadzone({ x: 0.3, y: 0.4 }, c);
    close(Math.hypot(p.x, p.y), 0.2 + 0.5 * 0.8);
    close(p.y / p.x, 4 / 3);
    expect(applyAntiDeadzone({ x: 0, y: 0 }, c)).toEqual({ x: 0, y: 0 });
  });
  it('buffer keeps the small region at zero', () => {
    const c = stick({ anti_deadzone: 0.1, anti_deadzone_buffer: 0.05, anti_deadzone_shape: 'cross' });
    expect(applyAntiDeadzone({ x: 0.04, y: 0.05 }, c)).toEqual({ x: 0, y: 0 });
    const p = applyAntiDeadzone({ x: 1, y: 0 }, c);
    close(p.x, 1);
  });
  it('is a no-op when anti_deadzone is 0', () => {
    expect(applyAntiDeadzone({ x: 0.3, y: 0.1 }, stick())).toEqual({ x: 0.3, y: 0.1 });
  });
});

describe('Full pipeline', () => {
  it('contract example: diagonal through the pro square preset saturates both axes', () => {
    const cfg = PRESETS[0].left_stick;
    const out = processStick({ x: S, y: S }, cfg);
    close(out.x, 1, 6);
    close(out.y, 1, 6);
  });
  it('scales & clamps axes and exposes outer ring', () => {
    const cfg = stick({ horizontal_scale: 2, vertical_scale: 0.5, outer_ring: { enabled: true, radius: 0.9, invert: false, binding: 'btn_l3' } });
    const st = processStickStages({ x: 0.5, y: 0.95 }, cfg);
    expect(st.output.x).toBeLessThanOrEqual(1);
    expect(st.output.y).toBeLessThanOrEqual(0.5);
    expect(st.outer_ring_active).toBe(true);
    const inv = processStickStages({ x: 0.1, y: 0 }, { ...cfg, outer_ring: { ...cfg.outer_ring, invert: true } });
    expect(inv.outer_ring_active).toBe(true);
    const off = processStickStages({ x: 1, y: 0 }, stick());
    expect(off.outer_ring_active).toBe(false);
  });
  it('never emits NaN or out-of-range values for any preset', () => {
    for (const p of PRESETS) {
      for (let i = 0; i < 400; i++) {
        const a = Math.random() * 2 * Math.PI;
        const r = Math.random() * 1.3;
        const o = processStick({ x: r * Math.cos(a), y: r * Math.sin(a) }, p.left_stick);
        expect(Number.isFinite(o.x) && Number.isFinite(o.y)).toBe(true);
        expect(Math.abs(o.x)).toBeLessThanOrEqual(1);
        expect(Math.abs(o.y)).toBeLessThanOrEqual(1);
      }
      expect(processStick({ x: 0, y: 0 }, p.left_stick)).toEqual({ x: 0, y: 0 });
    }
  });
});

describe('Triggers', () => {
  it('inner/outer deadzone & curve', () => {
    const t = defaultTrigger({ inner_deadzone: 0.1, outer_deadzone: 0.9, response_curve: 'wide' });
    expect(processTrigger(0.05, t)).toBe(0);
    close(processTrigger(0.5, t), 0.25);
    expect(processTrigger(0.95, t)).toBe(1);
  });
  it('hair trigger snaps to full', () => {
    const t = defaultTrigger({ inner_deadzone: 0, outer_deadzone: 1, hair_trigger_enabled: true, hair_trigger_threshold: 0.3 });
    close(processTrigger(0.29, t), 0.29);
    expect(processTrigger(0.3, t)).toBe(1);
  });
});

describe('Rocket League simulator', () => {
  const rl = defaultRocketLeague({ controller_deadzone: 0.05, dodge_deadzone: 0.65, steering_sensitivity: 1.3, aerial_sensitivity: 1.3 });
  it('applies native cross deadzone and sensitivity', () => {
    const r = simulateRocketLeague({ x: 0.04, y: 0.5 }, rl);
    expect(r.steer).toBe(0);
    close(r.aerial_pitch, ((0.5 - 0.05) / 0.95) * 1.3);
    expect(r.diagonal_saturation).toBe(0);
  });
  it('double jump inside the square dodge threshold', () => {
    const r = simulateRocketLeague({ x: 0.6, y: 0.6 }, rl);
    expect(r.will_dodge).toBe(false);
    expect(r.dodge_type).toBe('double_jump');
  });
  it('dodge threshold is Chebyshev (square) aligned', () => {
    const r = simulateRocketLeague({ x: 0.0, y: 0.65 }, rl);
    expect(r.will_dodge).toBe(true);
    expect(r.dodge_type).toBe('front_flip');
    // Radius 0.66 on the diagonal is NOT enough: max-axis is 0.467
    const d = simulateRocketLeague({ x: 0.66 * S, y: 0.66 * S }, rl);
    expect(d.will_dodge).toBe(false);
  });
  it('classifies all eight directions', () => {
    expect(classifyDodge(0, 1, true)).toBe('front_flip');
    expect(classifyDodge(0, -1, true)).toBe('back_flip');
    expect(classifyDodge(-1, 0, true)).toBe('left_flip');
    expect(classifyDodge(1, 0, true)).toBe('right_flip');
    expect(classifyDodge(1, 1, true)).toBe('diagonal_front_right');
    expect(classifyDodge(-1, 1, true)).toBe('diagonal_front_left');
    expect(classifyDodge(-1, -1, true)).toBe('diagonal_back_left');
    expect(classifyDodge(1, -1, true)).toBe('diagonal_back_right');
    expect(classifyDodge(1, 0.3, true)).toBe('right_flip'); // < 22.5°
    expect(classifyDodge(1, 0.5, true)).toBe('diagonal_front_right'); // > 22.5°
  });
  it('full-square diagonal yields saturated diagonal speedflip', () => {
    const r = simulateRocketLeague({ x: 1, y: 1 }, rl);
    expect(r.dodge_type).toBe('diagonal_front_right');
    close(r.diagonal_saturation, 1);
  });
  it('computeFrame produces a daemon-shaped telemetry frame', () => {
    const f = computeFrame(
      { left_x: S, left_y: S, right_x: 0, right_y: 0, left_trigger: 0.5, right_trigger: 0 },
      PRESETS[0],
    );
    expect(f.type).toBe('telemetry');
    close(f.left_stick.output.x, 1, 5);
    expect(f.left_stick.rl.dodge_type).toBe('diagonal_front_right');
    expect(f.right_stick.output).toEqual({ x: 0, y: 0 });
    expect(f.left_trigger.output).toBeGreaterThan(0);
  });
});

describe('Steam VDF', () => {
  const sample = `
// Steam Input config
"controller_mappings"
{
	"version"		"3"
	"title"		"My \\"RL\\" Config"
	"group"
	{
		"id"		"7"
		"mode"		"joystick_move"
		"settings"
		{
			"deadzone_inner_radius"		"3277"
			"deadzone_outer_radius"		"31129"
			"deadzone_shape"		"0"
			"curve_exponent"		"1"
			"anti_deadzone"		"1638"
			"sensitivity_horiz_scale"		"120"
			"edge_binding_radius"		"29490"
			"output_joystick"		"0"
		}
	}
	"group" { "id" "8" "mode" "joystick_move" "settings" { "deadzone_inner_radius" "0.1" "output_joystick" "1" } }
	"group" { "id" "9" "mode" "trigger" "settings" { "deadzone_inner_radius" "0.07" } }
	"preset"
	{
		"group_source_bindings"
		{
			"7"		"left_joystick active"
			"8"		"right_joystick active"
			"9"		"left_trigger active"
		}
	}
}`;
  it('parses nested KeyValues with escapes, comments and duplicate keys', () => {
    const root = parseVdf(sample);
    const cm = vdfFindAll(root, 'controller_mappings')[0];
    expect(vdfGetStr(cm, 'title')).toBe('My "RL" Config');
    expect(vdfFindAll(root, 'group')).toHaveLength(3);
  });
  it('rejects malformed input', () => {
    expect(() => parseVdf('"a" { "b" "c"')).toThrow(VdfParseError);
    expect(() => parseVdf('"a" "b" }')).toThrow(VdfParseError);
    expect(() => parseVdf('"a')).toThrow(VdfParseError);
  });
  it('maps Steam settings to a profile', () => {
    const { profile } = importVdf(sample);
    const l = profile.left_stick;
    close(l.inner_deadzone, 0.1, 3);
    close(l.outer_deadzone, 0.95, 3);
    expect(l.inner_shape).toBe('cross');
    expect(l.response_curve).toBe('aggressive');
    close(l.anti_deadzone, 0.05, 3);
    close(l.horizontal_scale, 1.2);
    expect(l.outer_ring.enabled).toBe(true);
    close(l.outer_ring.radius, 0.9, 3);
    close(profile.right_stick.inner_deadzone, 0.1);
    close(profile.left_trigger.inner_deadzone, 0.07);
    expect(profile.name).toBe('My "RL" Config');
  });
  it('round-trips export → import for every preset', () => {
    for (const p of PRESETS) {
      const text = exportVdf(p);
      const { profile } = importVdf(text, p.name);
      for (const key of ['left_stick', 'right_stick'] as const) {
        const a = p[key];
        const b = profile[key];
        expect(b.inner_shape).toBe(a.inner_shape);
        expect(b.outer_shape).toBe(a.outer_shape);
        expect(b.square_algorithm).toBe(a.square_algorithm);
        expect(b.response_curve).toBe(a.response_curve);
        close(b.inner_deadzone, a.inner_deadzone, 3);
        close(b.outer_deadzone, a.outer_deadzone, 3);
        close(b.squareness, a.squareness, 4);
        close(b.anti_deadzone, a.anti_deadzone, 3);
        expect(b.outer_ring).toEqual(a.outer_ring);
      }
      expect(profile.left_trigger.hair_trigger_enabled).toBe(p.left_trigger.hair_trigger_enabled);
      close(profile.rocket_league.dodge_deadzone, p.rocket_league.dodge_deadzone);
    }
  });
  it('stringify → parse is lossless', () => {
    const root = parseVdf(sample);
    expect(parseVdf(stringifyVdf(root))).toEqual(root);
  });
});

describe('Schema normalisation', () => {
  it('fills missing fields and rejects bad enums', () => {
    const p = normalizeProfile({ id: 'x', name: 'X', left_stick: { inner_shape: 'triangle', inner_deadzone: 0.2 } });
    expect(p.left_stick.inner_shape).toBe('circle');
    expect(p.left_stick.inner_deadzone).toBe(0.2);
    expect(p.right_trigger.outer_deadzone).toBe(0.95);
    expect(p.left_stick.inner_deadzone_y).toBeNull();
  });
  it('presets are valid & unique', () => {
    expect(PRESETS).toHaveLength(12);
    expect(new Set(PRESETS.map((p) => p.id)).size).toBe(12);
    for (const p of PRESETS) expect(normalizeProfile(p)).toEqual(p);
  });

  it('supports extended inner/outer shapes, clipped rescale, angle snap, and square/diamond anti-DZ', () => {
    const diam = defaultStick({ inner_shape: 'diamond', inner_deadzone: 0.2, outer_deadzone: 1 });
    expect(processStick({ x: 0.09, y: 0.09 }, diam)).toEqual({ x: 0, y: 0 });
    expect(Math.hypot(processStick({ x: 0.12, y: 0.12 }, diam).x, processStick({ x: 0.12, y: 0.12 }, diam).y)).toBeGreaterThan(0);

    const ell = defaultStick({ inner_shape: 'ellipse', inner_deadzone: 0.1, inner_deadzone_y: 0.3, outer_deadzone: 1 });
    expect(processStick({ x: 0, y: 0.25 }, ell)).toEqual({ x: 0, y: 0 });
    expect(processStick({ x: 0.2, y: 0 }, ell).x).toBeGreaterThan(0);

    const star = defaultStick({ inner_shape: 'superellipse', inner_deadzone: 0.2, inner_exponent: 0.5, outer_deadzone: 1 });
    expect(Math.hypot(processStick({ x: 0.08, y: 0.08 }, star).x, processStick({ x: 0.08, y: 0.08 }, star).y)).toBeGreaterThan(0);

    const clipped = defaultStick({ inner_shape: 'circle', inner_deadzone: 0.2, outer_deadzone: 1, deadzone_rescale: 'clipped' });
    expect(processStick({ x: 0.5, y: 0 }, clipped).x).toBeCloseTo(0.5, 6);

    const snapped = defaultStick({ inner_shape: 'circle', inner_deadzone: 0, outer_deadzone: 1, cardinal_snap_deg: 8 });
    const sn = processStick({ x: 0.996, y: 0.087 }, snapped);
    expect(sn.y).toBe(0);
    expect(sn.x).toBeCloseTo(Math.hypot(0.996, 0.087), 5);

    const oct = defaultStick({ inner_shape: 'circle', inner_deadzone: 0, outer_deadzone: 1, outer_shape: 'octagon' });
    const mid = (22.5 * Math.PI) / 180;
    const oMid = processStick({ x: Math.cos(mid), y: Math.sin(mid) }, oct);
    expect(Math.hypot(oMid.x, oMid.y)).toBeCloseTo(Math.cos(mid), 5);

    const sqAdz = defaultStick({ inner_deadzone: 0, outer_deadzone: 1, anti_deadzone: 0.2, anti_deadzone_shape: 'square' });
    expect(processStick({ x: 0.01, y: 0.01 }, sqAdz).x).toBeGreaterThan(0.2);
  });
  it('anti-deadzone stage runs after squaring (pipeline order)', () => {
    const cfg = stick({ outer_shape: 'square', anti_deadzone: 0.1, anti_deadzone_shape: 'cross', inner_deadzone: 0 });
    const st = processStickStages({ x: 0.5, y: 0 }, cfg);
    close(st.output.x, 0.1 + ((0.5 / 0.96) * 0.9));
  });
});
