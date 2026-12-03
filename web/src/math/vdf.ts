// Client-side Steam Input `.vdf` (Valve KeyValues) parser & exporter.
// Used offline; when the daemon is connected the UI prefers
// `POST /api/profiles/import/vdf` and `GET /api/profiles/:id/export/vdf`.

import { clamp } from './deadzone';
import { defaultStick, defaultTrigger, defaultRocketLeague, newProfileId, normalizeProfile } from './presets';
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
  type ResponseCurve,
  type StickConfig,
  type TriggerConfig,
} from './types';

// ───────────────────────────── KeyValues AST ─────────────────────────────

export type VdfValue = string | VdfEntry[];
export interface VdfEntry {
  key: string;
  value: VdfValue;
}

export class VdfParseError extends Error {
  constructor(
    message: string,
    public line: number,
  ) {
    super(`${message} (line ${line})`);
  }
}

interface Token {
  kind: 'str' | 'open' | 'close';
  text: string;
  line: number;
}

function tokenize(src: string): Token[] {
  const out: Token[] = [];
  let i = 0;
  let line = 1;
  const n = src.length;
  while (i < n) {
    const c = src[i];
    if (c === '\n') {
      line++;
      i++;
    } else if (c === ' ' || c === '\t' || c === '\r' || c === '﻿') {
      i++;
    } else if (c === '/' && src[i + 1] === '/') {
      while (i < n && src[i] !== '\n') i++;
    } else if (c === '{') {
      out.push({ kind: 'open', text: '{', line });
      i++;
    } else if (c === '}') {
      out.push({ kind: 'close', text: '}', line });
      i++;
    } else if (c === '[') {
      // Conditional like [$WIN32] — ignored.
      while (i < n && src[i] !== ']' && src[i] !== '\n') i++;
      i++;
    } else if (c === '"') {
      const start = line;
      i++;
      let s = '';
      while (i < n && src[i] !== '"') {
        if (src[i] === '\\' && i + 1 < n) {
          const e = src[i + 1];
          s += e === 'n' ? '\n' : e === 't' ? '\t' : e === 'r' ? '\r' : e;
          i += 2;
          continue;
        }
        if (src[i] === '\n') line++;
        s += src[i++];
      }
      if (i >= n) throw new VdfParseError('Unterminated string', start);
      i++;
      out.push({ kind: 'str', text: s, line: start });
    } else {
      let s = '';
      while (i < n && !/[\s{}"]/.test(src[i])) s += src[i++];
      out.push({ kind: 'str', text: s, line });
    }
  }
  return out;
}

/** Parse KeyValues text into an ordered entry list (duplicate keys preserved). */
export function parseVdf(src: string): VdfEntry[] {
  const toks = tokenize(src);
  let p = 0;
  const parseBlock = (depth: number): VdfEntry[] => {
    const entries: VdfEntry[] = [];
    while (p < toks.length) {
      const t = toks[p];
      if (t.kind === 'close') {
        if (depth === 0) throw new VdfParseError('Unexpected "}"', t.line);
        p++;
        return entries;
      }
      if (t.kind === 'open') throw new VdfParseError('Unexpected "{" without key', t.line);
      p++;
      const v = toks[p];
      if (!v) throw new VdfParseError(`Missing value for key "${t.text}"`, t.line);
      if (v.kind === 'open') {
        p++;
        entries.push({ key: t.text, value: parseBlock(depth + 1) });
      } else if (v.kind === 'str') {
        p++;
        entries.push({ key: t.text, value: v.text });
      } else {
        throw new VdfParseError(`Unexpected "}" after key "${t.text}"`, v.line);
      }
    }
    if (depth > 0) throw new VdfParseError('Unclosed "{" block', toks[toks.length - 1]?.line ?? 1);
    return entries;
  };
  return parseBlock(0);
}

const esc = (s: string) => s.replace(/\\/g, '\\\\').replace(/"/g, '\\"').replace(/\n/g, '\\n');

export function stringifyVdf(entries: VdfEntry[], indent = 0): string {
  const pad = '\t'.repeat(indent);
  let out = '';
  for (const e of entries) {
    if (typeof e.value === 'string') out += `${pad}"${esc(e.key)}"\t\t"${esc(e.value)}"\n`;
    else out += `${pad}"${esc(e.key)}"\n${pad}{\n${stringifyVdf(e.value, indent + 1)}${pad}}\n`;
  }
  return out;
}

const ci = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();
export function vdfGet(entries: VdfEntry[], key: string): VdfValue | undefined {
  return entries.find((e) => ci(e.key, key))?.value;
}
export function vdfGetStr(entries: VdfEntry[], key: string): string | undefined {
  const v = vdfGet(entries, key);
  return typeof v === 'string' ? v : undefined;
}
export function vdfGetBlock(entries: VdfEntry[], key: string): VdfEntry[] | undefined {
  const v = vdfGet(entries, key);
  return Array.isArray(v) ? v : undefined;
}
/** Recursively collect every block value stored under `key`. */
export function vdfFindAll(entries: VdfEntry[], key: string): VdfEntry[][] {
  const out: VdfEntry[][] = [];
  for (const e of entries) {
    if (Array.isArray(e.value)) {
      if (ci(e.key, key)) out.push(e.value);
      out.push(...vdfFindAll(e.value, key));
    }
  }
  return out;
}

// ───────────────────────────── Steam Input mapping ─────────────────────────────
//
// Steam stores stick radii as 0..32767 integers. Values ≤ 1.5 are treated as
// already-normalised floats so hand-written configs work too.
//   deadzone_shape: 0 = cross, 1 = circle, 2 = square, 3 = hybrid (+ controlled_* names)
//   curve_exponent: 0 linear, 1 aggressive, 2 relaxed, 3 wide, 4 extra wide, 5 custom/power
// Conventions match controlled-math/src/vdf.rs so files round-trip between both.
//   sensitivity_*_scale: percent (100 = 1.0)

const STEAM_MAX = 32767;
const STEAM_CURVES: ResponseCurve[] = ['linear', 'aggressive', 'relaxed', 'wide', 'extra_wide', 'power'];
const STEAM_SHAPES = ['cross', 'circle', 'square', 'hybrid'] as const;

const toNum = (s: string | undefined): number | undefined => {
  if (s === undefined || s.trim() === '') return undefined;
  const n = Number(s);
  return Number.isFinite(n) ? n : undefined;
};
const radius = (s: string | undefined): number | undefined => {
  const n = toNum(s);
  if (n === undefined) return undefined;
  return Math.abs(n) > 1.5 ? n / STEAM_MAX : n;
};
const pct = (s: string | undefined): number | undefined => {
  const n = toNum(s);
  if (n === undefined) return undefined;
  return Math.abs(n) > 4 ? n / 100 : n;
};
const flag = (s: string | undefined): boolean | undefined => {
  if (s === undefined) return undefined;
  const v = s.toLowerCase();
  if (v === '1' || v === 'true' || v === 'yes' || v === 'on') return true;
  if (v === '0' || v === 'false' || v === 'no' || v === 'off') return false;
  return undefined;
};

/** Curve parsing identical to controlled-math `parse_curve`. */
function parseCurve(g: (k: string) => string | undefined, cfg: { response_curve: ResponseCurve; curve_exponent: number }) {
  const named = enumOf(g('controlled_response_curve')?.toLowerCase(), RESPONSE_CURVES);
  if (named) {
    cfg.response_curve = named;
    const e = toNum(g('controlled_curve_exponent'));
    if (e !== undefined) cfg.curve_exponent = e;
    return;
  }
  const idx = toNum(g('curve_exponent'));
  if (idx !== undefined) {
    if (Number.isInteger(idx) && idx >= 0 && idx <= 5) cfg.response_curve = STEAM_CURVES[idx];
    else {
      cfg.response_curve = 'power';
      cfg.curve_exponent = idx;
    }
  }
  const custom = toNum(g('custom_curve_exponent'));
  if (custom !== undefined && (cfg.response_curve === 'power' || idx === undefined)) {
    cfg.response_curve = 'power';
    cfg.curve_exponent = custom > 10 ? custom / 100 : custom;
  }
}
function enumOf<T extends string>(s: string | undefined, allowed: readonly T[]): T | undefined {
  return s !== undefined && (allowed as readonly string[]).includes(s) ? (s as T) : undefined;
}
const r4 = (n: number) => Math.round(n * 10000) / 10000;

export interface VdfStickGroup {
  id: string;
  mode: string;
  source?: string;
  settings: VdfEntry[];
}

function collectGroups(root: VdfEntry[]): VdfStickGroup[] {
  const groups = vdfFindAll(root, 'group');
  const sources = new Map<string, string>();
  for (const gsb of vdfFindAll(root, 'group_source_bindings')) {
    for (const e of gsb) if (typeof e.value === 'string') sources.set(e.key, e.value.split(/\s+/)[0]);
  }
  return groups.map((g) => {
    const id = vdfGetStr(g, 'id') ?? '';
    return {
      id,
      mode: vdfGetStr(g, 'mode') ?? '',
      source: sources.get(id),
      settings: vdfGetBlock(g, 'settings') ?? [],
    };
  });
}

export function stickFromVdfSettings(s: VdfEntry[], base: StickConfig): StickConfig {
  const g = (k: string) => vdfGetStr(s, k);
  const cfg = structuredClone(base);
  const set = <K extends keyof StickConfig>(k: K, v: StickConfig[K] | undefined) => {
    if (v !== undefined) cfg[k] = v;
  };

  set('inner_deadzone', radius(g('deadzone_inner_radius')));
  set('outer_deadzone', radius(g('deadzone_outer_radius')));
  const shapeRaw = (g('deadzone_shape') ?? '').toLowerCase();
  const shapeIdx = toNum(shapeRaw);
  if (shapeIdx !== undefined && STEAM_SHAPES[shapeIdx]) set('inner_shape', STEAM_SHAPES[shapeIdx]);
  else if (shapeRaw === 'axial') set('inner_shape', 'cross');
  else if (shapeRaw === 'radial') set('inner_shape', 'circle');
  else set('inner_shape', enumOf(shapeRaw, INNER_SHAPES));
  set('inner_shape', enumOf(g('controlled_inner_shape'), INNER_SHAPES));
  const dzy = g('controlled_inner_deadzone_y');
  if (dzy !== undefined) cfg.inner_deadzone_y = dzy === '' || dzy === 'null' ? null : (radius(dzy) ?? null);
  set('axial_deadzone', radius(g('controlled_axial_deadzone')));
  const innerExp = toNum(g('controlled_inner_exponent'));
  if (innerExp !== undefined) cfg.inner_exponent = clamp(innerExp, 0.5, 8);
  set('deadzone_rescale', enumOf(g('controlled_deadzone_rescale'), DEADZONE_RESCALES));
  const cSnap = toNum(g('controlled_cardinal_snap_deg'));
  if (cSnap !== undefined) cfg.cardinal_snap_deg = clamp(cSnap, 0, 20);
  const dSnap = toNum(g('controlled_diagonal_snap_deg'));
  if (dSnap !== undefined) cfg.diagonal_snap_deg = clamp(dSnap, 0, 20);

  set('anti_deadzone', radius(g('output_antideadzone_value') ?? g('anti_deadzone')));
  set('anti_deadzone_buffer', radius(g('antideadzone_buffer') ?? g('anti_deadzone_buffer')));
  set('anti_deadzone_shape', enumOf(g('controlled_anti_deadzone_shape'), ANTI_DEADZONE_SHAPES));

  parseCurve(g, cfg);
  set('curve_mode', enumOf(g('controlled_curve_mode'), CURVE_MODES));
  const spline = g('controlled_spline_points');
  if (spline) {
    const pts = spline
      .split(/[;\s]+/)
      .filter(Boolean)
      .map((pair) => pair.split(',').map(Number))
      .filter((a) => a.length === 2 && a.every(Number.isFinite))
      .map(([x, y]) => ({ x, y }));
    if (pts.length) cfg.spline_points = pts;
  }

  set('horizontal_scale', pct(g('horizontal_scale') ?? g('sensitivity_horiz_scale')));
  set('vertical_scale', pct(g('vertical_scale') ?? g('sensitivity_vert_scale')));
  set('rotation_deg', toNum(g('rotation') ?? g('rotation_deg')));
  set('invert_x', flag(g('invert_x') ?? g('invert_horizontal')));
  set('invert_y', flag(g('invert_y') ?? g('invert_vertical')));
  set('swap_axes', flag(g('swap_axes') ?? g('controlled_swap_axes')));

  const squareOutput = flag(g('output_square_range') ?? g('square_output') ?? g('output_square'));
  if (squareOutput !== undefined) set('outer_shape', squareOutput ? 'square' : 'circle');
  set('outer_shape', enumOf(g('controlled_outer_shape'), OUTER_SHAPES));
  const outerExp = toNum(g('controlled_outer_exponent'));
  if (outerExp !== undefined) cfg.outer_exponent = clamp(outerExp, 1, 12);
  set('squareness', pct(g('controlled_squareness')));
  set('square_algorithm', enumOf(g('controlled_square_algorithm'), SQUARE_ALGORITHMS));

  const edge = radius(g('edge_binding_radius'));
  if (edge !== undefined) {
    cfg.outer_ring.enabled = true;
    cfg.outer_ring.radius = edge;
  }
  const edgeInv = flag(g('edge_binding_invert'));
  if (edgeInv !== undefined) cfg.outer_ring.invert = edgeInv;
  const binding = enumOf(g('controlled_outer_ring_binding'), OUTER_RING_BINDINGS);
  if (binding) cfg.outer_ring.binding = binding;
  const ringEn = flag(g('controlled_outer_ring_enabled'));
  if (ringEn !== undefined) cfg.outer_ring.enabled = ringEn;

  const cal = cfg.calibration;
  cal.center_x = toNum(g('controlled_center_x')) ?? cal.center_x;
  cal.center_y = toNum(g('controlled_center_y')) ?? cal.center_y;
  cal.scale_pos_x = toNum(g('controlled_scale_pos_x')) ?? cal.scale_pos_x;
  cal.scale_neg_x = toNum(g('controlled_scale_neg_x')) ?? cal.scale_neg_x;
  cal.scale_pos_y = toNum(g('controlled_scale_pos_y')) ?? cal.scale_pos_y;
  cal.scale_neg_y = toNum(g('controlled_scale_neg_y')) ?? cal.scale_neg_y;

  cfg.inner_deadzone = clamp(cfg.inner_deadzone, 0, 0.95);
  cfg.outer_deadzone = clamp(cfg.outer_deadzone, 0.01, 1.5);
  return cfg;
}

function triggerFromVdfSettings(s: VdfEntry[], base: TriggerConfig): TriggerConfig {
  const g = (k: string) => vdfGetStr(s, k);
  const cfg = { ...base };
  cfg.inner_deadzone = radius(g('deadzone_inner_radius')) ?? radius(g('trigger_deadzone_inner')) ?? cfg.inner_deadzone;
  cfg.outer_deadzone = radius(g('deadzone_outer_radius')) ?? radius(g('trigger_deadzone_outer')) ?? cfg.outer_deadzone;
  parseCurve(g, cfg);
  const hair = radius(g('adaptive_threshold') ?? g('hair_trigger_threshold'));
  if (hair !== undefined) cfg.hair_trigger_threshold = hair;
  cfg.hair_trigger_enabled = flag(g('hair_trigger')) ?? flag(g('controlled_hair_trigger')) ?? cfg.hair_trigger_enabled;
  return cfg;
}

export interface VdfImportResult {
  profile: Profile;
  /** Human-readable notes about what was (and wasn't) recognised. */
  notes: string[];
}

const isRight = (g: VdfStickGroup) =>
  (g.source ?? '').includes('right') || vdfGetStr(g.settings, 'output_joystick') === '1';
const isTriggerMode = (m: string) => m === 'trigger';
const isStickMode = (m: string) => m === 'joystick_move' || m === 'joystick_camera' || m === 'joystick_mouse';

/** Parse a Steam Input `.vdf` file into a Controlled profile. */
export function importVdf(text: string, name = 'Imported Steam Config'): VdfImportResult {
  const root = parseVdf(text);
  const notes: string[] = [];
  const groups = collectGroups(root);
  const title = vdfFindAll(root, 'controller_mappings')[0];
  const vdfTitle = title ? vdfGetStr(title, 'title') : undefined;

  const profile = normalizeProfile({ id: newProfileId('steam'), name: vdfTitle && name === 'Imported Steam Config' ? vdfTitle : name });
  profile.description = 'Imported from Steam Input .vdf';

  const sticks = groups.filter((g) => isStickMode(g.mode));
  const leftG = sticks.find((g) => (g.source ?? '').includes('left')) ?? sticks.find((g) => !isRight(g));
  const rightG = sticks.find((g) => g !== leftG && isRight(g)) ?? sticks.find((g) => g !== leftG);
  if (leftG) {
    profile.left_stick = stickFromVdfSettings(leftG.settings, defaultStick());
    notes.push(`Left stick ← group ${leftG.id || '?'} (${leftG.mode}${leftG.source ? `, ${leftG.source}` : ''})`);
  } else notes.push('No left-stick joystick group found — defaults kept.');
  if (rightG) {
    profile.right_stick = stickFromVdfSettings(rightG.settings, profile.right_stick);
    notes.push(`Right stick ← group ${rightG.id || '?'} (${rightG.mode}${rightG.source ? `, ${rightG.source}` : ''})`);
  }

  const triggers = groups.filter((g) => isTriggerMode(g.mode));
  const lt = triggers.find((g) => (g.source ?? '').includes('left')) ?? triggers[0];
  const rt = triggers.find((g) => (g.source ?? '').includes('right')) ?? triggers.find((g) => g !== lt);
  if (lt) profile.left_trigger = triggerFromVdfSettings(lt.settings, defaultTrigger());
  if (rt) profile.right_trigger = triggerFromVdfSettings(rt.settings, defaultTrigger());
  if (triggers.length) notes.push(`Triggers ← ${triggers.length} trigger group(s)`);

  const rlBlock = vdfFindAll(root, 'controlled_rocket_league')[0];
  if (rlBlock) {
    const rl = defaultRocketLeague();
    profile.rocket_league = {
      controller_deadzone: toNum(vdfGetStr(rlBlock, 'controller_deadzone')) ?? rl.controller_deadzone,
      dodge_deadzone: toNum(vdfGetStr(rlBlock, 'dodge_deadzone')) ?? rl.dodge_deadzone,
      steering_sensitivity: toNum(vdfGetStr(rlBlock, 'steering_sensitivity')) ?? rl.steering_sensitivity,
      aerial_sensitivity: toNum(vdfGetStr(rlBlock, 'aerial_sensitivity')) ?? rl.aerial_sensitivity,
    };
    notes.push('Rocket League sim settings restored from controlled_rocket_league block.');
  }
  if (!groups.length) notes.push('No "group" blocks found — is this a Steam Input controller config?');
  return { profile, notes };
}

function stickSettings(c: StickConfig, outputJoystick: 0 | 1): VdfEntry[] {
  const kv = (key: string, v: string | number | boolean): VdfEntry => ({
    key,
    value: typeof v === 'boolean' ? (v ? '1' : '0') : String(v),
  });
  const steamShape = c.inner_shape === 'cross' ? 0 : c.inner_shape === 'square' ? 2 : c.inner_shape === 'hybrid' ? 3 : 1;
  const steamCurve = Math.max(0, STEAM_CURVES.indexOf(c.response_curve === 'custom_spline' ? 'power' : c.response_curve));
  const s: VdfEntry[] = [
    kv('output_joystick', outputJoystick),
    kv('deadzone_inner_radius', Math.round(clamp(c.inner_deadzone, 0, 1.5) * STEAM_MAX)),
    kv('deadzone_outer_radius', Math.round(clamp(c.outer_deadzone, 0, 1.5) * STEAM_MAX)),
    kv('deadzone_shape', steamShape),
    kv('curve_exponent', steamCurve),
    kv('custom_curve_exponent', r4(c.curve_exponent)),
    kv('anti_deadzone', Math.round(c.anti_deadzone * STEAM_MAX)),
    kv('anti_deadzone_buffer', Math.round(c.anti_deadzone_buffer * STEAM_MAX)),
    kv('sensitivity_horiz_scale', Math.round(c.horizontal_scale * 100)),
    kv('sensitivity_vert_scale', Math.round(c.vertical_scale * 100)),
    kv('rotation', r4(c.rotation_deg)),
    kv('invert_x', c.invert_x),
    kv('invert_y', c.invert_y),
    kv('swap_axes', c.swap_axes),
    kv('output_square_range', c.outer_shape === 'square'),
  ];
  if (c.outer_ring.enabled) {
    s.push(kv('edge_binding_radius', Math.round(c.outer_ring.radius * STEAM_MAX)));
    s.push(kv('edge_binding_invert', c.outer_ring.invert));
  }
  s.push(
    kv('controlled_inner_shape', c.inner_shape),
    kv('controlled_inner_deadzone_y', c.inner_deadzone_y === null ? 'null' : r4(c.inner_deadzone_y)),
    kv('controlled_axial_deadzone', r4(c.axial_deadzone)),
    kv('controlled_inner_exponent', r4(c.inner_exponent)),
    kv('controlled_deadzone_rescale', c.deadzone_rescale),
    kv('controlled_cardinal_snap_deg', r4(c.cardinal_snap_deg)),
    kv('controlled_diagonal_snap_deg', r4(c.diagonal_snap_deg)),
    kv('controlled_outer_shape', c.outer_shape),
    kv('controlled_outer_exponent', r4(c.outer_exponent)),
    kv('controlled_squareness', r4(c.squareness)),
    kv('controlled_square_algorithm', c.square_algorithm),
    kv('controlled_anti_deadzone_shape', c.anti_deadzone_shape),
    kv('controlled_response_curve', c.response_curve),
    kv('controlled_curve_mode', c.curve_mode),
    kv('controlled_curve_exponent', r4(c.curve_exponent)),
    kv('controlled_spline_points', c.spline_points.map((p) => `${r4(p.x)},${r4(p.y)}`).join(';')),
    kv('controlled_outer_ring_enabled', c.outer_ring.enabled),
    kv('controlled_outer_ring_binding', c.outer_ring.binding),
    kv('controlled_center_x', r4(c.calibration.center_x)),
    kv('controlled_center_y', r4(c.calibration.center_y)),
    kv('controlled_scale_pos_x', r4(c.calibration.scale_pos_x)),
    kv('controlled_scale_neg_x', r4(c.calibration.scale_neg_x)),
    kv('controlled_scale_pos_y', r4(c.calibration.scale_pos_y)),
    kv('controlled_scale_neg_y', r4(c.calibration.scale_neg_y)),
  );
  return s;
}

function triggerSettings(t: TriggerConfig): VdfEntry[] {
  const steamCurve = Math.max(0, STEAM_CURVES.indexOf(t.response_curve === 'custom_spline' ? 'linear' : t.response_curve));
  return [
    { key: 'deadzone_inner_radius', value: String(Math.round(t.inner_deadzone * STEAM_MAX)) },
    { key: 'deadzone_outer_radius', value: String(Math.round(t.outer_deadzone * STEAM_MAX)) },
    { key: 'curve_exponent', value: String(steamCurve) },
    { key: 'custom_curve_exponent', value: String(r4(t.curve_exponent)) },
    { key: 'hair_trigger', value: t.hair_trigger_enabled ? '1' : '0' },
    { key: 'hair_trigger_threshold', value: String(Math.round(t.hair_trigger_threshold * STEAM_MAX)) },
    { key: 'controlled_response_curve', value: t.response_curve },
    { key: 'controlled_curve_exponent', value: String(r4(t.curve_exponent)) },
  ];
}

/** Export a profile as a Steam Input–style controller_mappings `.vdf`. */
export function exportVdf(p: Profile): string {
  const group = (id: number, mode: string, settings: VdfEntry[]): VdfEntry => ({
    key: 'group',
    value: [
      { key: 'id', value: String(id) },
      { key: 'mode', value: mode },
      { key: 'settings', value: settings },
    ],
  });
  const root: VdfEntry[] = [
    {
      key: 'controller_mappings',
      value: [
        { key: 'version', value: '3' },
        { key: 'revision', value: '1' },
        { key: 'title', value: p.name },
        { key: 'description', value: p.description },
        { key: 'creator', value: 'Controlled Deadzone Studio' },
        { key: 'controller_type', value: 'controller_xboxone' },
        group(0, 'joystick_move', stickSettings(p.left_stick, 0)),
        group(1, 'joystick_move', stickSettings(p.right_stick, 1)),
        group(2, 'trigger', triggerSettings(p.left_trigger)),
        group(3, 'trigger', triggerSettings(p.right_trigger)),
        {
          key: 'preset',
          value: [
            { key: 'id', value: '0' },
            { key: 'name', value: 'Default' },
            {
              key: 'group_source_bindings',
              value: [
                { key: '0', value: 'left_joystick active' },
                { key: '1', value: 'right_joystick active' },
                { key: '2', value: 'left_trigger active' },
                { key: '3', value: 'right_trigger active' },
              ],
            },
          ],
        },
        {
          key: 'controlled_rocket_league',
          value: [
            { key: 'controller_deadzone', value: String(r4(p.rocket_league.controller_deadzone)) },
            { key: 'dodge_deadzone', value: String(r4(p.rocket_league.dodge_deadzone)) },
            { key: 'steering_sensitivity', value: String(r4(p.rocket_league.steering_sensitivity)) },
            { key: 'aerial_sensitivity', value: String(r4(p.rocket_league.aerial_sensitivity)) },
          ],
        },
      ],
    },
  ];
  return stringifyVdf(root);
}
