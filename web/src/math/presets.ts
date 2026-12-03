// Default configs, built-in universal deadzone presets, and schema normalisation.

import {
  ANTI_DEADZONE_SHAPES,
  CURVE_MODES,
  DEADZONE_RESCALES,
  INNER_SHAPES,
  OUTER_RING_BINDINGS,
  OUTER_SHAPES,
  RESPONSE_CURVES,
  SQUARE_ALGORITHMS,
  type Profile,
  type RocketLeagueSettings,
  type StickConfig,
  type TriggerConfig,
  type Vec2,
} from './types';

export const LINEAR_SPLINE: Vec2[] = [
  { x: 0, y: 0 },
  { x: 0.25, y: 0.25 },
  { x: 0.5, y: 0.5 },
  { x: 0.75, y: 0.75 },
  { x: 1, y: 1 },
];

export function defaultStick(overrides: Partial<StickConfig> = {}): StickConfig {
  return {
    inner_shape: 'circle',
    inner_deadzone: 0.05,
    inner_deadzone_y: null,
    inner_exponent: 2.0,
    deadzone_rescale: 'scaled',
    axial_deadzone: 0,
    cardinal_snap_deg: 0,
    diagonal_snap_deg: 0,
    outer_deadzone: 0.96,
    outer_shape: 'circle',
    outer_exponent: 4.0,
    squareness: 1,
    square_algorithm: 'fernandez_guasti',
    anti_deadzone: 0,
    anti_deadzone_shape: 'cross',
    anti_deadzone_buffer: 0,
    response_curve: 'linear',
    curve_mode: 'auto',
    curve_exponent: 1,
    spline_points: LINEAR_SPLINE.map((p) => ({ ...p })),
    horizontal_scale: 1,
    vertical_scale: 1,
    rotation_deg: 0,
    invert_x: false,
    invert_y: false,
    swap_axes: false,
    calibration: { center_x: 0, center_y: 0, scale_pos_x: 1, scale_neg_x: 1, scale_pos_y: 1, scale_neg_y: 1 },
    outer_ring: { enabled: false, radius: 0.9, invert: false, binding: 'none' },
    ...overrides,
  };
}

export function defaultTrigger(overrides: Partial<TriggerConfig> = {}): TriggerConfig {
  return {
    inner_deadzone: 0.03,
    outer_deadzone: 0.95,
    response_curve: 'linear',
    curve_exponent: 1,
    hair_trigger_enabled: false,
    hair_trigger_threshold: 0.35,
    ...overrides,
  };
}

export function defaultRocketLeague(overrides: Partial<RocketLeagueSettings> = {}): RocketLeagueSettings {
  return {
    controller_deadzone: 0.05,
    dodge_deadzone: 0.65,
    steering_sensitivity: 1.3,
    aerial_sensitivity: 1.3,
    ...overrides,
  };
}

const rightStickDefault = () =>
  defaultStick({ inner_shape: 'circle', inner_deadzone: 0.08, outer_deadzone: 0.95, outer_shape: 'circle', squareness: 0, response_curve: 'linear' });

/** Built-in presets — field-for-field identical to `controlled-math/src/presets.rs`. */
export const PRESETS: Profile[] = [
  {
    id: 'steam-square',
    name: 'Steam Square (Radial Stretch)',
    description: 'Steam Input square outer boundary with a low circular inner deadzone and full (1, 1) diagonal reach.',
    left_stick: defaultStick({
      inner_shape: 'circle',
      inner_deadzone: 0.05,
      outer_deadzone: 0.96,
      outer_shape: 'square',
      squareness: 1,
      square_algorithm: 'radial_stretch',
      anti_deadzone: 0,
      response_curve: 'linear',
    }),
    right_stick: rightStickDefault(),
    left_trigger: defaultTrigger(),
    right_trigger: defaultTrigger(),
    rocket_league: defaultRocketLeague(),
  },
  {
    id: 'smooth-squircle',
    name: 'Smooth Squircle (FG-Squircle)',
    description: 'Smooth Fernandez-Guasti squircle mapping: circular feel near center, full square diagonals at the rim.',
    left_stick: defaultStick({
      inner_shape: 'circle',
      inner_deadzone: 0.06,
      outer_deadzone: 0.95,
      outer_shape: 'square',
      squareness: 1,
      square_algorithm: 'fernandez_guasti',
      response_curve: 'linear',
    }),
    right_stick: rightStickDefault(),
    left_trigger: defaultTrigger(),
    right_trigger: defaultTrigger(),
    rocket_league: defaultRocketLeague(),
  },
  {
    id: 'precision-circle',
    name: 'Precision Circle (1:1 Radial)',
    description: 'Uniform circular inner deadzone and circular outer boundary for true 1:1 angular fidelity.',
    left_stick: defaultStick({
      inner_shape: 'circle',
      inner_deadzone: 0.05,
      outer_deadzone: 0.96,
      outer_shape: 'circle',
      squareness: 0,
      response_curve: 'linear',
    }),
    right_stick: rightStickDefault(),
    left_trigger: defaultTrigger(),
    right_trigger: defaultTrigger(),
    rocket_league: defaultRocketLeague(),
  },
  {
    id: 'axial-cross',
    name: 'Cardinal Cross + Anti-Deadzone',
    description: 'Independent X/Y axial inner deadzone with cross anti-deadzone to cancel game-engine axial deadzones.',
    left_stick: defaultStick({
      inner_shape: 'cross',
      inner_deadzone: 0.05,
      outer_deadzone: 0.97,
      outer_shape: 'circle',
      squareness: 0,
      anti_deadzone: 0.05,
      anti_deadzone_shape: 'cross',
      anti_deadzone_buffer: 0,
      response_curve: 'linear',
    }),
    right_stick: rightStickDefault(),
    left_trigger: defaultTrigger(),
    right_trigger: defaultTrigger(),
    rocket_league: defaultRocketLeague(),
  },
  {
    id: 'octagonal-gate',
    name: 'Octagonal 8-Way Gate',
    description: 'Classic 8-sided octagonal outer gate with subtle cardinal and diagonal angular snap wedges.',
    left_stick: defaultStick({
      inner_shape: 'circle',
      inner_deadzone: 0.06,
      cardinal_snap_deg: 4.0,
      diagonal_snap_deg: 4.0,
      outer_deadzone: 0.95,
      outer_shape: 'octagon',
      response_curve: 'linear',
    }),
    right_stick: rightStickDefault(),
    left_trigger: defaultTrigger(),
    right_trigger: defaultTrigger(),
    rocket_league: defaultRocketLeague(),
  },
  {
    id: 'diamond-l1',
    name: 'Diamond Inner + Superellipse',
    description: 'Manhattan L1 diamond inner deadzone paired with a smooth p=4 superellipse outer boundary.',
    left_stick: defaultStick({
      inner_shape: 'diamond',
      inner_deadzone: 0.08,
      outer_deadzone: 0.96,
      outer_shape: 'superellipse',
      outer_exponent: 4.0,
      response_curve: 'linear',
    }),
    right_stick: rightStickDefault(),
    left_trigger: defaultTrigger(),
    right_trigger: defaultTrigger(),
    rocket_league: defaultRocketLeague(),
  },
  {
    id: 'anti-drift-relaxed',
    name: 'Anti-Drift Precision (Relaxed)',
    description: 'Larger radial inner deadzone for drifting sticks paired with a relaxed response curve for fine control.',
    left_stick: defaultStick({
      inner_shape: 'circle',
      inner_deadzone: 0.12,
      outer_deadzone: 0.94,
      outer_shape: 'square',
      squareness: 0.85,
      square_algorithm: 'fernandez_guasti',
      anti_deadzone: 0.04,
      anti_deadzone_shape: 'circle',
      anti_deadzone_buffer: 0.02,
      response_curve: 'relaxed',
    }),
    right_stick: { ...rightStickDefault(), inner_deadzone: 0.12 },
    left_trigger: defaultTrigger({ inner_deadzone: 0.06 }),
    right_trigger: defaultTrigger({ inner_deadzone: 0.06 }),
    rocket_league: defaultRocketLeague(),
  },
  {
    id: 'ingame-deadzone-cancel',
    name: 'In-Game Deadzone Canceller (Cross 5%)',
    description:
      "Tiny radial deadzone plus a 5% cross anti-deadzone that cancels the game's own axial deadzone, so steering and air roll respond from the first millimetre. Pair with an in-game controller deadzone of 0.05.",
    left_stick: defaultStick({
      inner_shape: 'circle',
      inner_deadzone: 0.03,
      outer_deadzone: 0.95,
      outer_shape: 'square',
      squareness: 1,
      square_algorithm: 'radial_stretch',
      anti_deadzone: 0.05,
      anti_deadzone_shape: 'cross',
      anti_deadzone_buffer: 0,
      response_curve: 'linear',
    }),
    right_stick: rightStickDefault(),
    left_trigger: defaultTrigger({ inner_deadzone: 0.02 }),
    right_trigger: defaultTrigger({ inner_deadzone: 0.02 }),
    rocket_league: defaultRocketLeague(),
  },
  {
    id: 'aerial-precision',
    name: 'Aerial Precision (Relaxed Squircle)',
    description:
      'Relaxed radial curve gives finer control over small pitch/yaw corrections in the air, while a 70% squircle rim pushes full diagonals past a plain circle (about 0.76 per axis instead of 0.71) for fast rotations.',
    left_stick: defaultStick({
      inner_shape: 'circle',
      inner_deadzone: 0.04,
      outer_deadzone: 0.94,
      outer_shape: 'square',
      squareness: 0.7,
      square_algorithm: 'fernandez_guasti',
      anti_deadzone: 0.02,
      anti_deadzone_shape: 'circle',
      response_curve: 'relaxed',
      curve_mode: 'radial',
    }),
    right_stick: rightStickDefault(),
    left_trigger: defaultTrigger(),
    right_trigger: defaultTrigger(),
    rocket_league: defaultRocketLeague(),
  },
  {
    id: 'diagonal-lock',
    name: 'Diagonal Lock (Speedflip / Wavedash)',
    description:
      'Hybrid inner deadzone with 7° diagonal and 3° cardinal snap wedges: near-diagonal input lands on exact 45° for repeatable diagonal flips, flip cancels and wavedashes. Square rim reaches full (1, 1).',
    left_stick: defaultStick({
      inner_shape: 'hybrid',
      inner_deadzone: 0.05,
      axial_deadzone: 0.02,
      cardinal_snap_deg: 3,
      diagonal_snap_deg: 7,
      outer_deadzone: 0.95,
      outer_shape: 'square',
      squareness: 1,
      square_algorithm: 'radial_stretch',
      response_curve: 'linear',
    }),
    right_stick: rightStickDefault(),
    left_trigger: defaultTrigger(),
    right_trigger: defaultTrigger(),
    rocket_league: defaultRocketLeague(),
  },
  {
    id: 'fast-flick-aggressive',
    name: 'Fast Response (Aggressive Curve)',
    description:
      'Aggressive response curve ramps up quickly out of a small cross deadzone, for snappy flicks, dribble corrections and fast ground turns. Squircle rim keeps diagonals at full strength.',
    left_stick: defaultStick({
      inner_shape: 'cross',
      inner_deadzone: 0.04,
      outer_deadzone: 0.93,
      outer_shape: 'square',
      squareness: 1,
      square_algorithm: 'fernandez_guasti',
      response_curve: 'aggressive',
    }),
    right_stick: rightStickDefault(),
    left_trigger: defaultTrigger(),
    right_trigger: defaultTrigger(),
    rocket_league: defaultRocketLeague(),
  },
  {
    id: 'drift-rescue-ellipse',
    name: 'Vertical Drift Rescue (Ellipse)',
    description:
      'Elliptical inner deadzone (10% horizontal, 16% vertical) for sticks that drift mostly forward/back, with a circular anti-deadzone so small inputs still register outside the drift zone.',
    left_stick: defaultStick({
      inner_shape: 'ellipse',
      inner_deadzone: 0.1,
      inner_deadzone_y: 0.16,
      outer_deadzone: 0.94,
      outer_shape: 'square',
      squareness: 0.85,
      square_algorithm: 'fernandez_guasti',
      anti_deadzone: 0.03,
      anti_deadzone_shape: 'circle',
      anti_deadzone_buffer: 0.02,
      response_curve: 'linear',
    }),
    right_stick: { ...rightStickDefault(), inner_deadzone: 0.12 },
    left_trigger: defaultTrigger({ inner_deadzone: 0.05 }),
    right_trigger: defaultTrigger({ inner_deadzone: 0.05 }),
    rocket_league: defaultRocketLeague(),
  },
];

export const PRESET_IDS = new Set(PRESETS.map((p) => p.id));

export function clonePreset(id: string): Profile | undefined {
  const p = PRESETS.find((q) => q.id === id);
  return p ? structuredClone(p) : undefined;
}

// ───────────────────────────── Normalisation ─────────────────────────────

type Loose = Record<string, unknown>;
const isObj = (v: unknown): v is Loose => typeof v === 'object' && v !== null && !Array.isArray(v);
const num = (v: unknown, d: number): number => (typeof v === 'number' && Number.isFinite(v) ? v : typeof v === 'string' && v.trim() !== '' && Number.isFinite(Number(v)) ? Number(v) : d);
const bool = (v: unknown, d: boolean): boolean => (typeof v === 'boolean' ? v : d);
const str = (v: unknown, d: string): string => (typeof v === 'string' ? v : d);
function oneOf<T extends string>(v: unknown, allowed: readonly T[], d: T): T {
  return typeof v === 'string' && (allowed as readonly string[]).includes(v) ? (v as T) : d;
}

export function normalizeStick(input: unknown, base: StickConfig = defaultStick()): StickConfig {
  const o = isObj(input) ? input : {};
  const cal = isObj(o.calibration) ? o.calibration : {};
  const ring = isObj(o.outer_ring) ? o.outer_ring : {};
  const pts = Array.isArray(o.spline_points)
    ? (o.spline_points as unknown[])
        .filter(isObj)
        .map((p) => ({ x: num(p.x, 0), y: num(p.y, 0) }))
    : base.spline_points;
  return {
    inner_shape: oneOf(o.inner_shape, INNER_SHAPES, base.inner_shape),
    inner_deadzone: num(o.inner_deadzone, base.inner_deadzone),
    inner_deadzone_y: o.inner_deadzone_y === null ? null : o.inner_deadzone_y === undefined ? base.inner_deadzone_y : num(o.inner_deadzone_y, base.inner_deadzone),
    inner_exponent: num(o.inner_exponent, base.inner_exponent),
    deadzone_rescale: oneOf(o.deadzone_rescale, DEADZONE_RESCALES, base.deadzone_rescale),
    axial_deadzone: num(o.axial_deadzone, base.axial_deadzone),
    cardinal_snap_deg: num(o.cardinal_snap_deg, base.cardinal_snap_deg),
    diagonal_snap_deg: num(o.diagonal_snap_deg, base.diagonal_snap_deg),
    outer_deadzone: num(o.outer_deadzone, base.outer_deadzone),
    outer_shape: oneOf(o.outer_shape, OUTER_SHAPES, base.outer_shape),
    outer_exponent: num(o.outer_exponent, base.outer_exponent),
    squareness: num(o.squareness, base.squareness),
    square_algorithm: oneOf(o.square_algorithm, SQUARE_ALGORITHMS, base.square_algorithm),
    anti_deadzone: num(o.anti_deadzone, base.anti_deadzone),
    anti_deadzone_shape: oneOf(o.anti_deadzone_shape, ANTI_DEADZONE_SHAPES, base.anti_deadzone_shape),
    anti_deadzone_buffer: num(o.anti_deadzone_buffer, base.anti_deadzone_buffer),
    response_curve: oneOf(o.response_curve, RESPONSE_CURVES, base.response_curve),
    curve_mode: oneOf(o.curve_mode, CURVE_MODES, base.curve_mode),
    curve_exponent: num(o.curve_exponent, base.curve_exponent),
    spline_points: pts.length ? pts : base.spline_points,
    horizontal_scale: num(o.horizontal_scale, base.horizontal_scale),
    vertical_scale: num(o.vertical_scale, base.vertical_scale),
    rotation_deg: num(o.rotation_deg, base.rotation_deg),
    invert_x: bool(o.invert_x, base.invert_x),
    invert_y: bool(o.invert_y, base.invert_y),
    swap_axes: bool(o.swap_axes, base.swap_axes),
    calibration: {
      center_x: num(cal.center_x, base.calibration.center_x),
      center_y: num(cal.center_y, base.calibration.center_y),
      scale_pos_x: num(cal.scale_pos_x, base.calibration.scale_pos_x),
      scale_neg_x: num(cal.scale_neg_x, base.calibration.scale_neg_x),
      scale_pos_y: num(cal.scale_pos_y, base.calibration.scale_pos_y),
      scale_neg_y: num(cal.scale_neg_y, base.calibration.scale_neg_y),
    },
    outer_ring: {
      enabled: bool(ring.enabled, base.outer_ring.enabled),
      radius: num(ring.radius, base.outer_ring.radius),
      invert: bool(ring.invert, base.outer_ring.invert),
      binding: oneOf(ring.binding, OUTER_RING_BINDINGS, base.outer_ring.binding),
    },
  };
}

export function normalizeTrigger(input: unknown, base: TriggerConfig = defaultTrigger()): TriggerConfig {
  const o = isObj(input) ? input : {};
  return {
    inner_deadzone: num(o.inner_deadzone, base.inner_deadzone),
    outer_deadzone: num(o.outer_deadzone, base.outer_deadzone),
    response_curve: oneOf(o.response_curve, RESPONSE_CURVES, base.response_curve),
    curve_exponent: num(o.curve_exponent, base.curve_exponent),
    hair_trigger_enabled: bool(o.hair_trigger_enabled, base.hair_trigger_enabled),
    hair_trigger_threshold: num(o.hair_trigger_threshold, base.hair_trigger_threshold),
  };
}

export function normalizeRocketLeague(input: unknown, base = defaultRocketLeague()): RocketLeagueSettings {
  const o = isObj(input) ? input : {};
  return {
    controller_deadzone: num(o.controller_deadzone, base.controller_deadzone),
    dodge_deadzone: num(o.dodge_deadzone, base.dodge_deadzone),
    steering_sensitivity: num(o.steering_sensitivity, base.steering_sensitivity),
    aerial_sensitivity: num(o.aerial_sensitivity, base.aerial_sensitivity),
  };
}

/** Coerce arbitrary JSON (imports, daemon payloads) into a fully-populated Profile. */
export function normalizeProfile(input: unknown, fallbackId = newProfileId()): Profile {
  const o = isObj(input) ? input : {};
  return {
    id: str(o.id, fallbackId) || fallbackId,
    name: str(o.name, 'Untitled Profile') || 'Untitled Profile',
    description: str(o.description, ''),
    left_stick: normalizeStick(o.left_stick),
    right_stick: normalizeStick(o.right_stick, rightStickDefault()),
    left_trigger: normalizeTrigger(o.left_trigger),
    right_trigger: normalizeTrigger(o.right_trigger),
    rocket_league: normalizeRocketLeague(o.rocket_league),
  };
}

export function newProfileId(prefix = 'profile'): string {
  const rand = Math.random().toString(36).slice(2, 8);
  return `${prefix}-${Date.now().toString(36)}-${rand}`;
}

export function slugify(name: string): string {
  const s = name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 40);
  return s || 'profile';
}
