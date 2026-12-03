// Circularity test store — tracks the max calibrated radius per angular bin
// while the user rotates the stick around its gate.

import type { StickId } from './useControllerStudio';

export const CIRC_BINS = 72; // 5° per bin

interface CircState {
  active: boolean;
  bins: Float32Array;
}

const state: Record<StickId, CircState> = {
  left: { active: false, bins: new Float32Array(CIRC_BINS) },
  right: { active: false, bins: new Float32Array(CIRC_BINS) },
};

export const circularity = {
  get(stick: StickId) {
    return state[stick];
  },
  start(stick: StickId) {
    state[stick].bins.fill(0);
    state[stick].active = true;
  },
  stop(stick: StickId) {
    state[stick].active = false;
  },
  reset(stick: StickId) {
    state[stick].bins.fill(0);
  },
  sample(stick: StickId, x: number, y: number) {
    const s = state[stick];
    if (!s.active) return;
    const r = Math.hypot(x, y);
    if (r < 0.5) return;
    const a = (Math.atan2(y, x) + 2 * Math.PI) % (2 * Math.PI);
    const i = Math.min(CIRC_BINS - 1, Math.floor((a / (2 * Math.PI)) * CIRC_BINS));
    if (r > s.bins[i]) s.bins[i] = r;
  },
  /** Coverage (0..1), mean |r−1| and max |r−1| over filled bins. */
  stats(stick: StickId) {
    const b = state[stick].bins;
    let n = 0;
    let sum = 0;
    let max = 0;
    for (let i = 0; i < b.length; i++) {
      if (b[i] <= 0) continue;
      n++;
      const e = Math.abs(b[i] - 1);
      sum += e;
      if (e > max) max = e;
    }
    return { coverage: n / b.length, avgError: n ? sum / n : 0, maxError: max, active: state[stick].active };
  },
};
