// Shared profile schema — mirrors docs/CONTRACT.md §3 field-for-field (snake_case on the wire).

export type InnerShape = 'none' | 'circle' | 'cross' | 'square' | 'diamond' | 'ellipse' | 'superellipse' | 'hybrid';
export type DeadzoneRescale = 'scaled' | 'clipped';
export type CurveMode = 'auto' | 'radial' | 'axial';
export type OuterShape = 'circle' | 'square' | 'cross' | 'diamond' | 'superellipse' | 'octagon';
export type SquareAlgorithm = 'radial_stretch' | 'fernandez_guasti' | 'elliptical_grid';
export type AntiDeadzoneShape = 'circle' | 'cross' | 'square' | 'diamond';
export type ResponseCurve =
  | 'linear'
  | 'aggressive'
  | 'relaxed'
  | 'wide'
  | 'extra_wide'
  | 'power'
  | 'custom_spline';
export type OuterRingBinding =
  | 'none'
  | 'btn_l3'
  | 'btn_r3'
  | 'btn_south'
  | 'btn_east'
  | 'btn_west'
  | 'btn_north'
  | 'btn_lb'
  | 'btn_rb';

export const INNER_SHAPES: InnerShape[] = ['none', 'circle', 'cross', 'square', 'diamond', 'ellipse', 'superellipse', 'hybrid'];
export const DEADZONE_RESCALES: DeadzoneRescale[] = ['scaled', 'clipped'];
export const CURVE_MODES: CurveMode[] = ['auto', 'radial', 'axial'];
export const OUTER_SHAPES: OuterShape[] = ['circle', 'square', 'cross', 'diamond', 'superellipse', 'octagon'];
export const SQUARE_ALGORITHMS: SquareAlgorithm[] = ['fernandez_guasti', 'radial_stretch', 'elliptical_grid'];
export const ANTI_DEADZONE_SHAPES: AntiDeadzoneShape[] = ['cross', 'circle', 'square', 'diamond'];
export const RESPONSE_CURVES: ResponseCurve[] = [
  'linear',
  'aggressive',
  'relaxed',
  'wide',
  'extra_wide',
  'power',
  'custom_spline',
];
export const OUTER_RING_BINDINGS: OuterRingBinding[] = [
  'none',
  'btn_l3',
  'btn_r3',
  'btn_south',
  'btn_east',
  'btn_west',
  'btn_north',
  'btn_lb',
  'btn_rb',
];

export interface Vec2 {
  x: number;
  y: number;
}

export interface Calibration {
  center_x: number;
  center_y: number;
  scale_pos_x: number;
  scale_neg_x: number;
  scale_pos_y: number;
  scale_neg_y: number;
}

export interface OuterRing {
  enabled: boolean;
  radius: number;
  invert: boolean;
  binding: OuterRingBinding;
}

export interface StickConfig {
  inner_shape: InnerShape;
  inner_deadzone: number;
  inner_deadzone_y: number | null;
  inner_exponent: number;
  deadzone_rescale: DeadzoneRescale;
  axial_deadzone: number;
  cardinal_snap_deg: number;
  diagonal_snap_deg: number;
  outer_deadzone: number;
  outer_shape: OuterShape;
  outer_exponent: number;
  squareness: number;
  square_algorithm: SquareAlgorithm;
  anti_deadzone: number;
  anti_deadzone_shape: AntiDeadzoneShape;
  anti_deadzone_buffer: number;
  response_curve: ResponseCurve;
  curve_mode: CurveMode;
  curve_exponent: number;
  spline_points: Vec2[];
  horizontal_scale: number;
  vertical_scale: number;
  rotation_deg: number;
  invert_x: boolean;
  invert_y: boolean;
  swap_axes: boolean;
  calibration: Calibration;
  outer_ring: OuterRing;
}

export interface TriggerConfig {
  inner_deadzone: number;
  outer_deadzone: number;
  response_curve: ResponseCurve;
  curve_exponent: number;
  hair_trigger_enabled: boolean;
  hair_trigger_threshold: number;
}

export interface RocketLeagueSettings {
  controller_deadzone: number;
  dodge_deadzone: number;
  steering_sensitivity: number;
  aerial_sensitivity: number;
}

export interface Profile {
  id: string;
  name: string;
  description: string;
  left_stick: StickConfig;
  right_stick: StickConfig;
  left_trigger: TriggerConfig;
  right_trigger: TriggerConfig;
  rocket_league: RocketLeagueSettings;
}

export type DodgeType =
  | 'double_jump'
  | 'front_flip'
  | 'back_flip'
  | 'left_flip'
  | 'right_flip'
  | 'diagonal_front_left'
  | 'diagonal_front_right'
  | 'diagonal_back_left'
  | 'diagonal_back_right';

export interface RlResult {
  steer: number;
  aerial_yaw: number;
  aerial_pitch: number;
  will_dodge: boolean;
  dodge_type: DodgeType;
  diagonal_saturation: number;
}

/** Per-stick telemetry, identical shape to the daemon WebSocket frame. */
export interface StickTelemetry {
  raw: Vec2;
  /** Daemon frames only: `raw` after stick drift mitigation. */
  filtered?: Vec2;
  calibrated: Vec2;
  output: Vec2;
  outer_ring_active: boolean;
  rl: RlResult;
}

export interface TriggerTelemetry {
  raw: number;
  output: number;
}

export interface TelemetryFrame {
  type: 'telemetry';
  timestamp_ms: number;
  device_id: string;
  poll_rate_hz: number;
  /** Reports/s actually delivered by the physical controller (changed frames only). */
  input_rate_hz?: number;
  latency_us: number;
  left_stick: StickTelemetry;
  right_stick: StickTelemetry;
  left_trigger: TriggerTelemetry;
  right_trigger: TriggerTelemetry;
}

export interface RawInput {
  left_x: number;
  left_y: number;
  right_x: number;
  right_y: number;
  left_trigger: number;
  right_trigger: number;
}
