// Curated universal deadzone & controller preset library (zero game-specific branding).

import { PRESETS, defaultRocketLeague, defaultStick, defaultTrigger } from '../../math/presets';
import type { Profile, StickConfig } from '../../math/types';

export type PresetTag =
  | 'Square Gate'
  | 'Squircle'
  | 'Circle'
  | 'Cross'
  | 'Diamond'
  | 'Octagon'
  | 'Superellipse'
  | 'Angular Snap'
  | 'Anti-Deadzone'
  | 'Anti-Drift'
  | 'Custom Curve'
  | 'Precision';

export const PRESET_TAGS: PresetTag[] = [
  'Square Gate',
  'Squircle',
  'Circle',
  'Cross',
  'Diamond',
  'Octagon',
  'Superellipse',
  'Angular Snap',
  'Anti-Deadzone',
  'Anti-Drift',
  'Custom Curve',
  'Precision',
];

export interface ProPreset {
  id: string;
  name: string;
  tags: PresetTag[];
  summary: string;
  rationale: string[];
  profile: Profile;
}

const secondaryStick = (overrides: Partial<StickConfig> = {}): StickConfig =>
  defaultStick({
    inner_shape: 'circle',
    inner_deadzone: 0.08,
    outer_deadzone: 0.95,
    outer_shape: 'circle',
    squareness: 0,
    response_curve: 'linear',
    ...overrides,
  });

function preset(meta: Omit<ProPreset, 'profile'>, body: Omit<Profile, 'id' | 'name' | 'description' | 'rocket_league'>): ProPreset {
  return {
    ...meta,
    profile: { id: meta.id, name: meta.name, description: meta.summary, ...body, rocket_league: defaultRocketLeague() },
  };
}

/** A library entry backed by a daemon built-in preset (numbers stay in one place). */
function fromBuiltin(builtinId: string, meta: Omit<ProPreset, 'profile'>): ProPreset {
  const b = PRESETS.find((p) => p.id === builtinId);
  if (!b) throw new Error(`unknown built-in preset ${builtinId}`);
  return { ...meta, profile: { ...structuredClone(b), id: meta.id, name: meta.name, description: meta.summary } };
}

export const PRO_PRESETS: ProPreset[] = [
  preset(
    {
      id: 'preset-steam-square',
      name: 'Steam Square (Radial Stretch)',
      tags: ['Square Gate', 'Precision'],
      summary: 'Classic Steam Input square outer mapping at 100% with a crisp 5% radial inner deadzone.',
      rationale: [
        'Radial-stretch square scales circular stick gates outward so 45° diagonals reach full (1.0, 1.0).',
        '5% circular inner deadzone prevents idle drift while keeping uniform sensitivity in every direction.',
      ],
    },
    {
      left_stick: defaultStick({
        inner_shape: 'circle',
        inner_deadzone: 0.05,
        outer_deadzone: 0.96,
        outer_shape: 'square',
        squareness: 1,
        square_algorithm: 'radial_stretch',
      }),
      right_stick: secondaryStick(),
      left_trigger: defaultTrigger(),
      right_trigger: defaultTrigger(),
    },
  ),
  preset(
    {
      id: 'preset-fg-squircle',
      name: 'Smooth FG-Squircle',
      tags: ['Squircle', 'Square Gate', 'Precision'],
      summary: 'C∞ Fernández-Guasti squircle: circular precision near center, seamless square corners at full tilt.',
      rationale: [
        'Avoids the sharp diagonal pinching of linear radial stretch by smoothly curving circles into squares.',
        'Ideal all-rounder when you want full corner output without twitchy mid-range diagonal sensitivity.',
      ],
    },
    {
      left_stick: defaultStick({
        inner_shape: 'circle',
        inner_deadzone: 0.05,
        outer_deadzone: 0.95,
        outer_shape: 'square',
        squareness: 1,
        square_algorithm: 'fernandez_guasti',
      }),
      right_stick: secondaryStick(),
      left_trigger: defaultTrigger(),
      right_trigger: defaultTrigger(),
    },
  ),
  preset(
    {
      id: 'preset-pure-circle',
      name: 'Pure 1:1 Radial Circle',
      tags: ['Circle', 'Precision'],
      summary: 'Reference circular inner deadzone and circular outer gate with zero angular or diagonal distortion.',
      rationale: [
        'Preserves exact physical thumbstick angle and proportional radial magnitude from 5% to 96%.',
        'Use as a baseline in the A/B comparator to inspect how other shapes warp the coordinate plane.',
      ],
    },
    {
      left_stick: defaultStick({
        inner_shape: 'circle',
        inner_deadzone: 0.05,
        outer_deadzone: 0.96,
        outer_shape: 'circle',
        squareness: 0,
      }),
      right_stick: secondaryStick(),
      left_trigger: defaultTrigger(),
      right_trigger: defaultTrigger(),
    },
  ),
  preset(
    {
      id: 'preset-cardinal-cross',
      name: 'Cardinal Cross (Independent X/Y)',
      tags: ['Cross', 'Precision'],
      summary: 'Axial cross inner deadzone with independent X/Y thresholds for clean horizontal and vertical holds.',
      rationale: [
        'Filters each axis independently so minor thumb wobble does not bleed onto the perpendicular axis.',
        'Slightly tighter horizontal (5%) than vertical (7%) threshold for crisp steering/strafe control.',
      ],
    },
    {
      left_stick: defaultStick({
        inner_shape: 'cross',
        inner_deadzone: 0.05,
        inner_deadzone_y: 0.07,
        outer_deadzone: 0.96,
        outer_shape: 'circle',
        squareness: 0,
      }),
      right_stick: secondaryStick(),
      left_trigger: defaultTrigger(),
      right_trigger: defaultTrigger(),
    },
  ),
  preset(
    {
      id: 'preset-octagonal-gate',
      name: 'Octagonal 8-Way Gate',
      tags: ['Octagon', 'Angular Snap'],
      summary: '8-sided octagonal outer boundary with subtle ±4° cardinal and diagonal snap wedges.',
      rationale: [
        'Emulates a classic 8-way notched arcade/GameCube gate in software.',
        'Subtle ±4° cardinal and diagonal snap wedges make holding pure 8-way directions effortless.',
      ],
    },
    {
      left_stick: defaultStick({
        inner_shape: 'circle',
        inner_deadzone: 0.06,
        cardinal_snap_deg: 4.0,
        diagonal_snap_deg: 4.0,
        outer_deadzone: 0.95,
        outer_shape: 'octagon',
      }),
      right_stick: secondaryStick(),
      left_trigger: defaultTrigger(),
      right_trigger: defaultTrigger(),
    },
  ),
  preset(
    {
      id: 'preset-diamond-l1',
      name: 'Manhattan Diamond (L1)',
      tags: ['Diamond', 'Superellipse'],
      summary: 'Diamond L1 inner deadzone paired with a smooth p=4 superellipse outer gate.',
      rationale: [
        'Diamond inner deadzone keeps diagonal micro-movements tighter than pure horizontal/vertical motion.',
        'p=4 superellipse outer gate gives a balanced rounded-square perimeter without full corner clipping.',
      ],
    },
    {
      left_stick: defaultStick({
        inner_shape: 'diamond',
        inner_deadzone: 0.08,
        outer_deadzone: 0.96,
        outer_shape: 'superellipse',
        outer_exponent: 4.0,
      }),
      right_stick: secondaryStick(),
      left_trigger: defaultTrigger(),
      right_trigger: defaultTrigger(),
    },
  ),
  preset(
    {
      id: 'preset-superellipse-star',
      name: 'Superellipse Star (p=0.65) + Rounded Box',
      tags: ['Superellipse', 'Precision'],
      summary: 'Concave 4-point star inner deadzone (p=0.65) that stays ultra-responsive on diagonals.',
      rationale: [
        'Sub-1.0 Lamé exponent pulls the inner deadzone inward along the 45° diagonals while guarding cardinal drift.',
        'Paired with a p=6.0 superellipse outer gate for high diagonal reach with smooth edge transitions.',
      ],
    },
    {
      left_stick: defaultStick({
        inner_shape: 'superellipse',
        inner_deadzone: 0.1,
        inner_exponent: 0.65,
        outer_deadzone: 0.96,
        outer_shape: 'superellipse',
        outer_exponent: 6.0,
      }),
      right_stick: secondaryStick(),
      left_trigger: defaultTrigger(),
      right_trigger: defaultTrigger(),
    },
  ),
  preset(
    {
      id: 'preset-ellipse-asymmetric',
      name: 'Asymmetric Ellipse Deadzone',
      tags: ['Circle', 'Precision'],
      summary: 'Smooth elliptical inner deadzone (4% horizontal, 10% vertical) with elliptical grid square outer.',
      rationale: [
        'Gives ultra-responsive left/right micro-adjustments while filtering vertical thumb resting pressure.',
        'Unlike a Cross deadzone, the smooth ellipse boundary introduces zero axis-locking discontinuities.',
      ],
    },
    {
      left_stick: defaultStick({
        inner_shape: 'ellipse',
        inner_deadzone: 0.04,
        inner_deadzone_y: 0.1,
        outer_deadzone: 0.96,
        outer_shape: 'square',
        squareness: 0.75,
        square_algorithm: 'elliptical_grid',
      }),
      right_stick: secondaryStick(),
      left_trigger: defaultTrigger(),
      right_trigger: defaultTrigger(),
    },
  ),
  preset(
    {
      id: 'preset-hybrid-snap',
      name: 'Hybrid Radial + Cardinal Snap',
      tags: ['Angular Snap', 'Squircle'],
      summary: 'Radial inner center + 4% axial band + ±6° cardinal snap for rock-steady straight-line inputs.',
      rationale: [
        'Combines radial center smoothness with clean axis locking along 0°/90°/180°/270°.',
        'FG-squircle outer boundary preserves full corner saturation.',
      ],
    },
    {
      left_stick: defaultStick({
        inner_shape: 'hybrid',
        inner_deadzone: 0.05,
        axial_deadzone: 0.04,
        cardinal_snap_deg: 6.0,
        outer_deadzone: 0.96,
        outer_shape: 'square',
        squareness: 1.0,
        square_algorithm: 'fernandez_guasti',
      }),
      right_stick: secondaryStick(),
      left_trigger: defaultTrigger(),
      right_trigger: defaultTrigger(),
    },
  ),
  preset(
    {
      id: 'preset-anti-deadzone-cancel',
      name: 'Zero-Play Anti-Deadzone (12%)',
      tags: ['Anti-Deadzone', 'Cross'],
      summary: 'Cancels stubborn 12% in-game axial deadzones with a 1.5% anti-jitter buffer.',
      rationale: [
        'Cross anti-deadzone boosts any movement past the 1.5% buffer directly to 12% output.',
        'Restores immediate micro-responsiveness in games with hardcoded non-configurable deadzones.',
      ],
    },
    {
      left_stick: defaultStick({
        inner_shape: 'circle',
        inner_deadzone: 0.02,
        outer_deadzone: 0.97,
        outer_shape: 'circle',
        squareness: 0,
        anti_deadzone: 0.12,
        anti_deadzone_shape: 'cross',
        anti_deadzone_buffer: 0.015,
      }),
      right_stick: secondaryStick(),
      left_trigger: defaultTrigger(),
      right_trigger: defaultTrigger(),
    },
  ),
  preset(
    {
      id: 'preset-clipped-raw-slope',
      name: 'Clipped Raw Slope (No Rescale)',
      tags: ['Circle', 'Precision'],
      summary: 'Zeroes drift inside 8% without compressing the sensitivity slope outside the deadzone.',
      rationale: [
        'Clipped rescale mode preserves exact 1:1 hardware displacement outside the deadzone boundary.',
        'Preferred by players who want zero sensitivity shift when adjusting their inner deadzone.',
      ],
    },
    {
      left_stick: defaultStick({
        inner_shape: 'circle',
        inner_deadzone: 0.08,
        deadzone_rescale: 'clipped',
        outer_deadzone: 1.0,
        outer_shape: 'circle',
        squareness: 0,
      }),
      right_stick: secondaryStick(),
      left_trigger: defaultTrigger(),
      right_trigger: defaultTrigger(),
    },
  ),
  preset(
    {
      id: 'preset-anti-drift-scurve',
      name: 'Anti-Drift Custom S-Curve',
      tags: ['Anti-Drift', 'Custom Curve', 'Squircle'],
      summary: '11% inner deadzone for worn sticks + custom Fritsch-Carlson S-curve for fine micro-aim.',
      rationale: [
        'Generous 11% inner deadzone eliminates stick drift on aged potentiometers.',
        'Monotone S-curve gives ultra-fine low-end precision while still accelerating smoothly to 100% at the rim.',
      ],
    },
    {
      left_stick: defaultStick({
        inner_shape: 'circle',
        inner_deadzone: 0.11,
        outer_deadzone: 0.94,
        outer_shape: 'square',
        squareness: 0.85,
        square_algorithm: 'fernandez_guasti',
        response_curve: 'custom_spline',
        spline_points: [
          { x: 0, y: 0 },
          { x: 0.25, y: 0.12 },
          { x: 0.55, y: 0.38 },
          { x: 0.8, y: 0.78 },
          { x: 1, y: 1 },
        ],
      }),
      right_stick: secondaryStick({ inner_deadzone: 0.11 }),
      left_trigger: defaultTrigger({ inner_deadzone: 0.05 }),
      right_trigger: defaultTrigger({ inner_deadzone: 0.05 }),
    },
  ),
  fromBuiltin('ingame-deadzone-cancel', {
    id: 'preset-ingame-deadzone-cancel',
    name: 'In-Game Deadzone Canceller (Cross 5%)',
    tags: ['Anti-Deadzone', 'Square Gate', 'Precision'],
    summary: "3% radial deadzone + 5% cross anti-deadzone that cancels the game's own axial deadzone.",
    rationale: [
      "Games that apply their own per-axis (cross) deadzone swallow the first 5% of each axis; a matching cross anti-deadzone pre-compensates, so tiny steering and air-roll inputs register.",
      'Set the in-game controller deadzone to 0.05 to match; the Rocket League simulator overlay shows the result.',
    ],
  }),
  fromBuiltin('aerial-precision', {
    id: 'preset-aerial-precision',
    name: 'Aerial Precision (Relaxed Squircle)',
    tags: ['Squircle', 'Precision'],
    summary: 'Relaxed radial curve for fine air corrections with a 70% squircle rim.',
    rationale: [
      'A pow-1.5 curve halves sensitivity around 30% deflection, giving more stick travel for small pitch/yaw corrections.',
      'The 70% FG-squircle rim still pushes full diagonals past a circle (~0.76 per axis) for fast rotations.',
    ],
  }),
  fromBuiltin('diagonal-lock', {
    id: 'preset-diagonal-lock',
    name: 'Diagonal Lock (Speedflip / Wavedash)',
    tags: ['Angular Snap', 'Square Gate'],
    summary: '7° diagonal + 3° cardinal snap wedges so near-diagonals land on exact 45°.',
    rationale: [
      'Diagonal flips and flip cancels need a consistent 45° input; a 7° snap wedge absorbs thumb wobble.',
      'Radial-stretch square rim reaches full (1, 1) on the snapped diagonal.',
    ],
  }),
  fromBuiltin('fast-flick-aggressive', {
    id: 'preset-fast-flick-aggressive',
    name: 'Fast Response (Aggressive Curve)',
    tags: ['Squircle', 'Cross'],
    summary: 'pow-0.65 curve ramps up quickly out of a 4% cross deadzone.',
    rationale: [
      'Aggressive curves reach high output with less thumb travel: good for flicks, dribble corrections and quick turns.',
      'Cross inner deadzone keeps pure forward/back and left/right clean at the centre.',
    ],
  }),
  fromBuiltin('drift-rescue-ellipse', {
    id: 'preset-drift-rescue-ellipse',
    name: 'Vertical Drift Rescue (Ellipse)',
    tags: ['Anti-Drift', 'Anti-Deadzone'],
    summary: 'Elliptical 10% × 16% deadzone for sticks that drift forward/back.',
    rationale: [
      'Worn sticks often drift mostly on one axis; an ellipse hides vertical drift without killing horizontal precision.',
      'Circular anti-deadzone and buffer make inputs just outside the drift zone register immediately.',
    ],
  }),
];

export function findProPreset(id: string): ProPreset | undefined {
  return PRO_PRESETS.find((p) => p.id === id);
}

export function presetProfile(p: ProPreset): Profile {
  return structuredClone(p.profile);
}

export function presetCopy(p: ProPreset): Profile {
  const copy = structuredClone(p.profile);
  copy.id = `${p.id}-copy-${Math.random().toString(36).slice(2, 6)}`;
  copy.name = `${p.name} (copy)`;
  return copy;
}

export function searchPresets(presets: ProPreset[], query: string, tags: PresetTag[]): ProPreset[] {
  const q = query.trim().toLowerCase();
  return presets.filter((p) => {
    if (tags.length && !tags.every((t) => p.tags.includes(t))) return false;
    if (!q) return true;
    const hay = [
      p.name,
      p.summary,
      ...p.tags,
      ...p.rationale,
      p.profile.left_stick.inner_shape,
      p.profile.left_stick.outer_shape,
      p.profile.left_stick.response_curve,
    ]
      .join(' ')
      .toLowerCase();
    return hay.includes(q);
  });
}

export function presetBadges(p: Profile): { label: string; value: string }[] {
  const s = p.left_stick;
  const shapeParam =
    s.outer_shape === 'square'
      ? `${Math.round(s.squareness * 100)}%`
      : s.outer_shape === 'superellipse'
        ? `p=${(s.outer_exponent ?? 4).toFixed(1)}`
        : s.cardinal_snap_deg > 0
          ? `±${s.cardinal_snap_deg.toFixed(0)}°`
          : s.response_curve;
  return [
    { label: 'Inner', value: `${s.inner_shape} ${Math.round(s.inner_deadzone * 100)}%` },
    { label: 'Outer', value: s.outer_shape },
    { label: 'Tune', value: shapeParam },
    { label: 'Anti-DZ', value: s.anti_deadzone > 0 ? `${Math.round(s.anti_deadzone * 100)}%` : 'off' },
  ];
}
