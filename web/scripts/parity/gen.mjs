// Deterministic random case generator for TS↔Rust parity.
let seed = 0x9e3779b9;
const rnd = () => ((seed = (seed * 1664525 + 1013904223) >>> 0) / 4294967296);
const pick = (a) => a[Math.floor(rnd() * a.length)];
const r = (lo, hi, d = 4) => Number((lo + rnd() * (hi - lo)).toFixed(d));
const inner = ['none', 'circle', 'cross', 'square', 'hybrid'];
const outer = ['circle', 'square', 'cross'];
const algos = ['radial_stretch', 'fernandez_guasti', 'elliptical_grid'];
const curves = ['linear', 'aggressive', 'relaxed', 'wide', 'extra_wide', 'power', 'custom_spline'];
const bindings = ['none', 'btn_l3', 'btn_south'];
function stickCfg(i) {
  const pts = [];
  const n = Math.floor(rnd() * 5);
  for (let k = 0; k < n; k++) pts.push({ x: r(0, 1), y: r(0, 1) });
  if (rnd() < 0.3) pts.push({ x: 0, y: 0 }, { x: 1, y: 1 });
  return {
    inner_shape: inner[i % inner.length],
    inner_deadzone: r(0, 0.4),
    inner_deadzone_y: rnd() < 0.4 ? r(0, 0.4) : null,
    axial_deadzone: r(0, 0.3),
    outer_deadzone: r(0.6, 1.3),
    outer_shape: outer[Math.floor(i / 5) % 3],
    squareness: r(0, 1),
    square_algorithm: algos[Math.floor(i / 15) % 3],
    anti_deadzone: rnd() < 0.5 ? 0 : r(0, 0.4),
    anti_deadzone_shape: pick(['circle', 'cross']),
    anti_deadzone_buffer: rnd() < 0.5 ? 0 : r(0, 0.15),
    response_curve: pick(curves),
    curve_exponent: r(0.1, 4.5),
    spline_points: pts,
    horizontal_scale: rnd() < 0.6 ? 1 : r(0.5, 1.5),
    vertical_scale: rnd() < 0.6 ? 1 : r(0.5, 1.5),
    rotation_deg: rnd() < 0.6 ? 0 : r(-45, 45, 2),
    invert_x: rnd() < 0.2, invert_y: rnd() < 0.2, swap_axes: rnd() < 0.2,
    calibration: rnd() < 0.5
      ? { center_x: 0, center_y: 0, scale_pos_x: 1, scale_neg_x: 1, scale_pos_y: 1, scale_neg_y: 1 }
      : { center_x: r(-0.1, 0.1), center_y: r(-0.1, 0.1), scale_pos_x: r(0.8, 1.1), scale_neg_x: r(0.8, 1.1), scale_pos_y: r(0.8, 1.1), scale_neg_y: r(0.8, 1.1) },
    outer_ring: { enabled: rnd() < 0.5, radius: r(0.5, 1), invert: rnd() < 0.3, binding: pick(bindings) },
  };
}
const rl = () => ({ controller_deadzone: r(0, 0.2), dodge_deadzone: r(0.3, 0.9), steering_sensitivity: r(0.5, 3), aerial_sensitivity: r(0.5, 3) });
const raws = (n) => {
  const out = [[0, 0], [Math.SQRT1_2, Math.SQRT1_2], [1, 0], [0, -1], [-0.3, 0.02]];
  while (out.length < n) {
    const a = rnd() * 2 * Math.PI, m = rnd() * 1.15;
    out.push([Number((m * Math.cos(a)).toFixed(5)), Number((m * Math.sin(a)).toFixed(5))]);
  }
  return out;
};
const sticks = Array.from({ length: 90 }, (_, i) => ({ cfg: stickCfg(i), rl: rl(), raws: raws(14) }));
const triggers = Array.from({ length: 24 }, () => ({
  cfg: { inner_deadzone: r(0, 0.3), outer_deadzone: r(0.4, 1), response_curve: pick(curves), curve_exponent: r(0.1, 4.5), hair_trigger_enabled: rnd() < 0.4, hair_trigger_threshold: r(0, 1) },
  raws: [0, 0.05, 0.2, 0.37, 0.5, 0.73, 0.9, 1],
}));
process.stdout.write(JSON.stringify({ sticks, triggers }));
