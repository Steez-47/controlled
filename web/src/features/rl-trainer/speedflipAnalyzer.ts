// Speedflip attempt detection, grading and tuning suggestions.
// Field names mirror Track A's `SpeedflipReport` (crates/controlled-rl-coach) so reports are interchangeable.
//
// Stick coordinates are post-processing output in math space: +x = right, +y = up (= forward in RL).

import type { StickConfig, Vec2 } from '../../math/types';
import { DEG, falloff, mean } from './stats';
import type { TuningSuggestion } from './types';

export type FlipSide = 'left' | 'right';
export type SpeedflipGrade = 'S' | 'A' | 'B' | 'C' | 'D';

export interface TrainerSample {
  /** Timestamp in milliseconds. */
  t: number;
  x: number;
  y: number;
  jump: boolean;
  boost: boolean;
}

export const SPEEDFLIP = {
  idealAngleMin: 25,
  idealAngleMax: 35,
  idealAngle: 30,
  idealCancelMs: 55,
  idealJumpToFlipMinMs: 40,
  idealJumpToFlipMaxMs: 120,
  /** Minimum stick magnitude at the second jump for RL to treat it as a dodge rather than a double jump. */
  dodgeThreshold: 0.5,
  /** Stick y at or below this counts as the flip cancel. */
  cancelThresholdY: -0.65,
  maxCancelWindowMs: 400,
  /** RL allows the second jump up to 1.25 s after the first. */
  doubleJumpWindowMs: 1250,
  /** How long after the cancel crossing we look for the deepest (most vertical) pull. */
  cancelSettleMs: 80,
} as const;

export interface TracePoint extends Vec2 {
  /** ms relative to the flip (second jump). */
  t: number;
}

export interface SpeedflipReport {
  attempt_detected: boolean;
  side: FlipSide | null;
  flip_x: number;
  flip_y: number;
  flip_magnitude: number;
  /** Degrees off straight forward toward the flip side (ideal 25–35°). */
  flip_angle_deg: number;
  cancel_detected: boolean;
  /** ms from flip to cancel (ideal < 55 ms). Equals the search window when no cancel was found. */
  cancel_time_ms: number;
  /** Deviation of the cancel pull from pure 180° down. */
  cancel_verticality_deg: number;
  first_jump_to_flip_ms: number;
  boost_held: boolean;
  score: number;
  grade: SpeedflipGrade;
  recommendations: string[];
  /** Stick path from first jump until shortly after the cancel (for trajectory rendering). */
  trace: TracePoint[];
}

export function gradeForScore(score: number): SpeedflipGrade {
  if (score >= 92) return 'S';
  if (score >= 82) return 'A';
  if (score >= 68) return 'B';
  if (score >= 50) return 'C';
  return 'D';
}

function emptyReport(reason: string): SpeedflipReport {
  return {
    attempt_detected: false,
    side: null,
    flip_x: 0,
    flip_y: 0,
    flip_magnitude: 0,
    flip_angle_deg: 0,
    cancel_detected: false,
    cancel_time_ms: 0,
    cancel_verticality_deg: 0,
    first_jump_to_flip_ms: 0,
    boost_held: false,
    score: 0,
    grade: 'D',
    recommendations: [reason],
    trace: [],
  };
}

/** Angle off straight-forward, in degrees (0 = forward, 90 = sideways, 180 = back). */
export const angleOffForward = (x: number, y: number): number => Math.atan2(Math.abs(x), y) * DEG;
/** Angle off straight-down, in degrees (0 = pure 180° pull). */
export const angleOffDown = (x: number, y: number): number => Math.atan2(Math.abs(x), -y) * DEG;

/**
 * Analyse a chronological sample window that contains (at least) one speedflip attempt.
 * The first jump rising edge starts the attempt; the next rising edge inside the double-jump window is the flip.
 */
export function analyzeSpeedflip(samples: TrainerSample[], expectedSide?: FlipSide): SpeedflipReport {
  const edges: number[] = [];
  for (let i = 0; i < samples.length; i++) {
    if (samples[i].jump && (i === 0 || !samples[i - 1].jump)) edges.push(i);
  }
  if (!edges.length) return emptyReport('No jump detected — press Jump to start a speedflip.');
  const j1 = edges[0];
  const t1 = samples[j1].t;
  const j2 = edges.find((i) => i > j1 && samples[i].t - t1 <= SPEEDFLIP.doubleJumpWindowMs);
  if (j2 === undefined) return emptyReport('Only one jump detected — press Jump again with the stick diagonal to flip.');

  const flip = samples[j2];
  const tFlip = flip.t;
  const mag = Math.hypot(flip.x, flip.y);
  const angle = angleOffForward(flip.x, flip.y);
  const side: FlipSide = flip.x < 0 ? 'left' : 'right';
  const jumpToFlip = tFlip - t1;

  // Cancel: first sample after the flip where the stick is pulled down past the threshold.
  let c = -1;
  for (let i = j2 + 1; i < samples.length; i++) {
    const s = samples[i];
    if (s.t - tFlip > SPEEDFLIP.maxCancelWindowMs) break;
    if (s.y <= SPEEDFLIP.cancelThresholdY) {
      c = i;
      break;
    }
  }
  const cancelDetected = c >= 0;
  const cancelMs = cancelDetected ? samples[c].t - tFlip : SPEEDFLIP.maxCancelWindowMs;
  let verticality = 0;
  if (cancelDetected) {
    // Deepest pull shortly after the crossing best represents the intended cancel direction.
    let best = samples[c];
    for (let i = c + 1; i < samples.length && samples[i].t - samples[c].t <= SPEEDFLIP.cancelSettleMs; i++) {
      if (samples[i].y < best.y) best = samples[i];
    }
    verticality = angleOffDown(best.x, best.y);
  }
  const boostHeld = flip.boost;

  // ── Scoring (100 max) ──
  const isDodge = mag >= SPEEDFLIP.dodgeThreshold;
  const angleErr =
    angle < SPEEDFLIP.idealAngleMin ? SPEEDFLIP.idealAngleMin - angle : angle > SPEEDFLIP.idealAngleMax ? angle - SPEEDFLIP.idealAngleMax : 0;
  const angleScore = isDodge ? 35 * falloff(angleErr, 15) : 0;
  const cancelScore = cancelDetected ? 35 * falloff(cancelMs - SPEEDFLIP.idealCancelMs, 100) : 0;
  const vertScore = cancelDetected ? 20 * falloff(verticality - 5, 20) : 0;
  const timingErr =
    jumpToFlip < SPEEDFLIP.idealJumpToFlipMinMs
      ? SPEEDFLIP.idealJumpToFlipMinMs - jumpToFlip
      : jumpToFlip > SPEEDFLIP.idealJumpToFlipMaxMs
        ? jumpToFlip - SPEEDFLIP.idealJumpToFlipMaxMs
        : 0;
  const timingScore = 10 * falloff(timingErr, 100);
  const score = Math.round(Math.max(0, Math.min(100, angleScore + cancelScore + vertScore + timingScore - (boostHeld ? 0 : 5))));

  // ── Coaching ──
  const rec: string[] = [];
  if (!isDodge) {
    rec.push(`Stick was only at ${(mag * 100).toFixed(0)}% when you jumped again — that's a double jump, not a flip. Push fully diagonal.`);
  } else if (angle < SPEEDFLIP.idealAngleMin) {
    rec.push(`Flip angle ${angle.toFixed(1)}° is too close to straight forward — aim ~30° toward the ${side} diagonal.`);
  } else if (angle > SPEEDFLIP.idealAngleMax) {
    rec.push(`Flip angle ${angle.toFixed(1)}° is too wide — tighten toward ~30° off forward.`);
  }
  if (expectedSide && isDodge && side !== expectedSide) rec.push(`You flipped ${side} but the trainer is set to ${expectedSide}.`);
  if (!cancelDetected) rec.push('No flip cancel detected — pull the stick fully down immediately after the flip.');
  else if (cancelMs > SPEEDFLIP.idealCancelMs) rec.push(`Cancel took ${cancelMs.toFixed(0)} ms — snap the stick straight down within ${SPEEDFLIP.idealCancelMs} ms of the flip.`);
  if (cancelDetected && verticality > 5) rec.push(`Cancel drifted ${verticality.toFixed(1)}° off vertical — pull straight down (180°), not diagonally.`);
  if (timingErr > 0) {
    rec.push(
      jumpToFlip > SPEEDFLIP.idealJumpToFlipMaxMs
        ? `Flip came ${jumpToFlip.toFixed(0)} ms after the first jump — flip sooner (${SPEEDFLIP.idealJumpToFlipMinMs}–${SPEEDFLIP.idealJumpToFlipMaxMs} ms).`
        : `Flip came only ${jumpToFlip.toFixed(0)} ms after the first jump — hold the first jump a touch longer.`,
    );
  }
  if (!boostHeld) rec.push('Hold boost through the whole speedflip.');
  if (!rec.length) rec.push('Textbook speedflip. Keep it consistent.');

  // Trajectory trace: first jump → cancel settle (or end of cancel window).
  const traceEnd = tFlip + (cancelDetected ? cancelMs + SPEEDFLIP.cancelSettleMs + 40 : SPEEDFLIP.maxCancelWindowMs);
  const trace: TracePoint[] = [];
  for (let i = j1; i < samples.length && samples[i].t <= traceEnd; i++) {
    trace.push({ x: samples[i].x, y: samples[i].y, t: samples[i].t - tFlip });
  }

  return {
    attempt_detected: true,
    side: isDodge ? side : null,
    flip_x: flip.x,
    flip_y: flip.y,
    flip_magnitude: mag,
    flip_angle_deg: angle,
    cancel_detected: cancelDetected,
    cancel_time_ms: cancelMs,
    cancel_verticality_deg: verticality,
    first_jump_to_flip_ms: jumpToFlip,
    boost_held: boostHeld,
    score,
    grade: gradeForScore(score),
    recommendations: rec,
    trace,
  };
}

/**
 * Streaming attempt detector. Feed it samples in order; it returns a report once an attempt completes
 * (cancel settled, cancel window expired, or the double-jump window lapsed without a flip → no report).
 */
export class SpeedflipDetector {
  private buf: TrainerSample[] = [];
  private lastJump = false;
  private armedAt: number | null = null;
  private flipAt: number | null = null;
  private cancelAt: number | null = null;
  expectedSide: FlipSide | undefined;

  constructor(expectedSide?: FlipSide) {
    this.expectedSide = expectedSide;
  }

  reset(): void {
    this.buf = [];
    this.armedAt = this.flipAt = this.cancelAt = null;
    this.lastJump = false;
  }

  get armed(): boolean {
    return this.armedAt !== null;
  }

  push(s: TrainerSample): SpeedflipReport | null {
    const rising = s.jump && !this.lastJump;
    this.lastJump = s.jump;
    this.buf.push(s);

    if (this.armedAt === null) {
      // Keep only a short pre-roll while idle.
      while (this.buf.length > 1 && s.t - this.buf[0].t > 250) this.buf.shift();
      if (rising) {
        this.armedAt = s.t;
        this.buf = [s];
      }
      return null;
    }

    if (this.flipAt === null) {
      if (rising) this.flipAt = s.t;
      else if (s.t - this.armedAt > SPEEDFLIP.doubleJumpWindowMs) {
        this.armedAt = null; // single jump — not an attempt
        this.buf = [s];
      }
      return null;
    }

    if (this.cancelAt === null && s.y <= SPEEDFLIP.cancelThresholdY) this.cancelAt = s.t;
    const settled = this.cancelAt !== null && s.t - this.cancelAt >= SPEEDFLIP.cancelSettleMs;
    const expired = s.t - this.flipAt > SPEEDFLIP.maxCancelWindowMs;
    if (!settled && !expired) return null;

    const report = analyzeSpeedflip(this.buf, this.expectedSide);
    this.armedAt = this.flipAt = this.cancelAt = null;
    this.buf = [s];
    return report.attempt_detected ? report : null;
  }
}

export interface SimulatedSpeedflipParams {
  side: FlipSide;
  angleDeg: number;
  jumpToFlipMs: number;
  cancelMs: number;
  cancelDeviationDeg: number;
  boost?: boolean;
  dtMs?: number;
  startT?: number;
}

/** Deterministic synthetic speedflip sample stream (used by tests and the "Simulate Attempt" button). */
export function simulateSpeedflip(p: SimulatedSpeedflipParams): TrainerSample[] {
  const dt = p.dtMs ?? 2;
  const t0 = p.startT ?? 0;
  const boost = p.boost ?? true;
  const sx = p.side === 'left' ? -1 : 1;
  const a = p.angleDeg / DEG;
  const diag = { x: sx * Math.sin(a), y: Math.cos(a) };
  const d = p.cancelDeviationDeg / DEG;
  // Cancel deviation goes toward the flip side (the most common real-world error).
  const down = { x: sx * Math.sin(d), y: -Math.cos(d) };
  const tJump = 100;
  const tFlip = tJump + p.jumpToFlipMs;
  const tCancel = tFlip + p.cancelMs;
  const jumpHold = Math.min(30, p.jumpToFlipMs / 2);
  const end = tCancel + 300;
  const out: TrainerSample[] = [];
  for (let t = 0; t <= end; t += dt) {
    let x = 0;
    let y = 0.15;
    if (t >= tJump && t < tFlip) {
      const k = Math.min(1, (t - tJump) / Math.max(dt, tFlip - tJump - dt));
      x = diag.x * k;
      y = 0.15 + (diag.y - 0.15) * k;
    } else if (t >= tFlip && t < tCancel) {
      x = diag.x;
      y = diag.y;
    } else if (t >= tCancel && t < tCancel + 220) {
      x = down.x;
      y = down.y;
    } else if (t >= tCancel + 220) {
      x = 0;
      y = 0;
    }
    const jump = (t >= tJump && t < tJump + jumpHold) || (t >= tFlip && t < tFlip + 30);
    out.push({ t: t0 + t, x, y, jump, boost });
  }
  return out;
}

/** Randomised but plausible attempt parameters for the demo button. */
export function randomSpeedflipParams(side: FlipSide, rand: () => number = Math.random): SimulatedSpeedflipParams {
  const r = (lo: number, hi: number) => lo + (hi - lo) * rand();
  return {
    side,
    angleDeg: r(19, 42),
    jumpToFlipMs: r(45, 150),
    cancelMs: r(28, 120),
    cancelDeviationDeg: r(0, 16),
    dtMs: 4,
  };
}

/** One-click stick patches derived from the last few attempts on the selected side. */
export function suggestSpeedflipTuning(history: SpeedflipReport[], stick: StickConfig, targetSide: FlipSide): TuningSuggestion[] {
  const recent = history
    .filter((r) => r.attempt_detected && r.side === targetSide && r.flip_magnitude >= SPEEDFLIP.dodgeThreshold)
    .slice(-5);
  if (!recent.length) return [];
  const out: TuningSuggestion[] = [];

  const meanAngle = mean(recent.map((r) => r.flip_angle_deg));
  const delta = SPEEDFLIP.idealAngle - meanAngle;
  if (Math.abs(delta) >= 3) {
    // CCW rotation widens a left flip and narrows a right flip.
    const step = Math.round(targetSide === 'left' ? delta : -delta);
    const next = Math.max(-45, Math.min(45, Math.round(stick.rotation_deg + step)));
    if (next !== stick.rotation_deg) {
      out.push({
        id: 'rotation',
        label: `Apply ${step > 0 ? '+' : ''}${step}° Rotation Offset`,
        detail: `Your last ${recent.length} ${targetSide} flips averaged ${meanAngle.toFixed(1)}° off forward. Rotating the stick ${step > 0 ? 'CCW' : 'CW'} lands the same thumb motion at ~30°. Affects all directions.`,
        patch: { rotation_deg: next },
      });
    }
  }

  const minCheb = Math.min(...recent.map((r) => Math.max(Math.abs(r.flip_x), Math.abs(r.flip_y))));
  const hasSquircle = stick.outer_shape === 'square' && stick.square_algorithm === 'fernandez_guasti' && stick.squareness >= 0.5;
  if (minCheb < 0.9 && !hasSquircle) {
    out.push({
      id: 'squircle',
      label: 'Enable Smooth FG-Squircle',
      detail: `Your diagonal only reached ${(minCheb * 100).toFixed(0)}% on its strongest axis. A Fernández-Guasti squircle saturates diagonals smoothly so the flip registers at full strength.`,
      patch: { outer_shape: 'square', square_algorithm: 'fernandez_guasti', squareness: 0.65 },
    });
  }

  const cancels = recent.filter((r) => r.cancel_detected);
  const meanVert = cancels.length ? mean(cancels.map((r) => r.cancel_verticality_deg)) : 0;
  if (meanVert > 8 && !(stick.inner_shape === 'hybrid' && stick.axial_deadzone >= 0.06)) {
    const axial = Math.max(0.06, Math.min(0.2, Math.round((Math.sin(meanVert / DEG) + 0.02) * 100) / 100));
    out.push({
      id: 'axial',
      label: `Enable Axial Snap (${axial.toFixed(2)})`,
      detail: `Cancels averaged ${meanVert.toFixed(1)}° off vertical. A hybrid radial + axial snap zeroes small sideways bleed so the cancel reads as a pure 180° pull.`,
      patch: { inner_shape: 'hybrid', axial_deadzone: axial },
    });
  }

  const meanCancel = mean(recent.map((r) => r.cancel_time_ms));
  if (meanCancel > 70 && stick.outer_deadzone > 0.9) {
    out.push({
      id: 'outer',
      label: 'Tighten Outer Deadzone to 0.90',
      detail: `Cancels averaged ${meanCancel.toFixed(0)} ms. A slightly smaller outer deadzone reaches full-down earlier in the thumb travel.`,
      patch: { outer_deadzone: 0.9 },
    });
  }
  return out;
}
