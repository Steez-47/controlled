// Half-flip (vertical) / tornado-stall (horizontal) cardinal-axis precision drill.

import type { StickConfig, Vec2 } from '../../math/types';
import { deadzoneParams } from '../../math/deadzone';
import { DEG, percentile } from './stats';
import type { TuningSuggestion } from './types';

export type DrillMode = 'halfflip' | 'stall';

export const DRILL = {
  /** Primary-axis deflection that starts an attempt. */
  engage: 0.75,
  /** Primary-axis deflection below which the attempt ends. */
  release: 0.35,
  /** Max |orthogonal output| for a pass (RL dodge direction is continuous, so any bleed tilts the flip). */
  passBleed: 0.02,
  minHoldMs: 60,
} as const;

export interface AxisReading {
  /** Signed deviation from the target axis in degrees (sign follows the orthogonal component). */
  deviation_deg: number;
  /** |orthogonal| / |primary|. */
  bleed_ratio: number;
  primary: number;
  ortho: number;
  engaged: boolean;
}

/** Decompose a stick vector against the drill's cardinal axis (vertical for half-flip, horizontal for stall). */
export function readAxis(v: Vec2, mode: DrillMode): AxisReading {
  const primarySigned = mode === 'halfflip' ? v.y : v.x;
  const orthoSigned = mode === 'halfflip' ? v.x : v.y;
  const primary = Math.abs(primarySigned);
  const ortho = Math.abs(orthoSigned);
  // Signed by the orthogonal component (+x for half-flip, +y for stall), independent of pull direction.
  const deviation = primary + ortho < 1e-9 ? 0 : Math.atan2(orthoSigned, primary) * DEG;
  return {
    deviation_deg: deviation,
    bleed_ratio: ortho / Math.max(primary, 1e-6),
    primary,
    ortho,
    engaged: primary >= DRILL.engage && Math.abs(deviation) < 45,
  };
}

export interface DrillAttempt {
  id: number;
  passed: boolean;
  /** Worst |orthogonal output| during the hold. */
  max_output_bleed: number;
  /** Mean |deviation| (raw, degrees) during the hold. */
  mean_raw_deviation_deg: number;
  /** 95th-percentile |orthogonal raw| during the hold — sizes the axial snap. */
  p95_raw_ortho: number;
  hold_ms: number;
}

/** Streaming attempt segmentation: engage → hold → release. */
export class DrillTracker {
  private holding = false;
  private start = 0;
  private outBleed = 0;
  private rawDev: number[] = [];
  private rawOrtho: number[] = [];
  private nextId = 1;
  mode: DrillMode;

  constructor(mode: DrillMode) {
    this.mode = mode;
  }

  reset(mode = this.mode): void {
    this.mode = mode;
    this.holding = false;
    this.rawDev = [];
    this.rawOrtho = [];
  }

  get active(): boolean {
    return this.holding;
  }

  push(t: number, raw: Vec2, output: Vec2): DrillAttempt | null {
    const r = readAxis(raw, this.mode);
    const o = readAxis(output, this.mode);
    if (!this.holding) {
      if (o.engaged || r.engaged) {
        this.holding = true;
        this.start = t;
        this.outBleed = o.ortho;
        this.rawDev = [Math.abs(r.deviation_deg)];
        this.rawOrtho = [r.ortho];
      }
      return null;
    }
    if (Math.max(r.primary, o.primary) >= DRILL.release) {
      this.outBleed = Math.max(this.outBleed, o.ortho);
      this.rawDev.push(Math.abs(r.deviation_deg));
      this.rawOrtho.push(r.ortho);
      return null;
    }
    this.holding = false;
    const hold = t - this.start;
    if (hold < DRILL.minHoldMs) return null;
    return {
      id: this.nextId++,
      passed: this.outBleed <= DRILL.passBleed,
      max_output_bleed: this.outBleed,
      mean_raw_deviation_deg: this.rawDev.reduce((a, b) => a + b, 0) / this.rawDev.length,
      p95_raw_ortho: percentile(this.rawOrtho, 95),
      hold_ms: hold,
    };
  }
}

/**
 * Axial snap needed to zero the observed raw bleed. The hybrid snap acts in post-deadzone unit space,
 * so raw orthogonal travel is rescaled by the radial deadzone span first.
 */
export function suggestAxialDeadzone(attempts: DrillAttempt[], stick: StickConfig): number | null {
  const recent = attempts.slice(-8);
  if (!recent.length) return null;
  const { dIn, dOut } = deadzoneParams(stick);
  const worst = percentile(
    recent.map((a) => a.p95_raw_ortho),
    75,
  );
  const unit = worst / Math.max(0.05, dOut - dIn);
  return Math.min(0.3, Math.max(0.03, Math.ceil((unit + 0.015) * 100) / 100));
}

export function axialSuggestion(attempts: DrillAttempt[], stick: StickConfig): TuningSuggestion | null {
  const axial = suggestAxialDeadzone(attempts, stick);
  if (axial === null) return null;
  if (stick.inner_shape === 'hybrid' && Math.abs(stick.axial_deadzone - axial) < 0.005) return null;
  return {
    id: 'axial-snap',
    label: `Apply Suggested Axial Snap (${axial.toFixed(2)})`,
    detail: 'Switches the left stick to hybrid radial + axial snap so small orthogonal bleed is zeroed on cardinal pulls.',
    patch: { inner_shape: 'hybrid', axial_deadzone: axial },
  };
}
