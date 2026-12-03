import { describe, expect, it } from 'vitest';
import vectorsJson from '../../../docs/parity-vectors.json';
import { processStickStages, processTrigger, simulateRocketLeague } from './deadzone';
import type { RlResult, RocketLeagueSettings, StickConfig, TriggerConfig } from './types';

interface ParityVector {
  name: string;
  stick_config: StickConfig;
  rl_config: RocketLeagueSettings;
  raw_x: number;
  raw_y: number;
  expected_calibrated_x: number;
  expected_calibrated_y: number;
  expected_out_x: number;
  expected_out_y: number;
  expected_outer_ring: boolean;
  expected_rl: RlResult;
  trigger_config: TriggerConfig;
  raw_trigger: number;
  expected_trigger_out: number;
}

const vectors = vectorsJson as unknown as ParityVector[];

describe('docs/parity-vectors.json (140 Rust <-> TypeScript golden vectors)', () => {
  it('loads at least 100 golden vectors', () => {
    expect(vectors.length).toBeGreaterThanOrEqual(100);
  });

  it('matches Rust controlled-math across all stick, RL, and trigger vectors within 1e-7', () => {
    const EPS = 1e-7;
    for (const v of vectors) {
      const stick = processStickStages({ x: v.raw_x, y: v.raw_y }, v.stick_config);
      expect(Math.abs(stick.calibrated.x - v.expected_calibrated_x), `${v.name} cal.x`).toBeLessThanOrEqual(EPS);
      expect(Math.abs(stick.calibrated.y - v.expected_calibrated_y), `${v.name} cal.y`).toBeLessThanOrEqual(EPS);
      expect(Math.abs(stick.output.x - v.expected_out_x), `${v.name} out.x`).toBeLessThanOrEqual(EPS);
      expect(Math.abs(stick.output.y - v.expected_out_y), `${v.name} out.y`).toBeLessThanOrEqual(EPS);
      expect(stick.outer_ring_active, `${v.name} outer_ring`).toBe(v.expected_outer_ring);

      const rl = simulateRocketLeague(stick.output, v.rl_config);
      expect(Math.abs(rl.steer - v.expected_rl.steer), `${v.name} rl.steer`).toBeLessThanOrEqual(EPS);
      expect(Math.abs(rl.aerial_yaw - v.expected_rl.aerial_yaw), `${v.name} rl.yaw`).toBeLessThanOrEqual(EPS);
      expect(Math.abs(rl.aerial_pitch - v.expected_rl.aerial_pitch), `${v.name} rl.pitch`).toBeLessThanOrEqual(EPS);
      expect(rl.will_dodge, `${v.name} rl.will_dodge`).toBe(v.expected_rl.will_dodge);
      expect(rl.dodge_type, `${v.name} rl.dodge_type`).toBe(v.expected_rl.dodge_type);
      expect(Math.abs(rl.diagonal_saturation - v.expected_rl.diagonal_saturation), `${v.name} rl.diag_sat`).toBeLessThanOrEqual(EPS);

      const trig = processTrigger(v.raw_trigger, v.trigger_config);
      expect(Math.abs(trig - v.expected_trigger_out), `${v.name} trigger`).toBeLessThanOrEqual(EPS);
    }
  });
});
