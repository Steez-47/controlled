// Small numeric helpers shared by the trainer drills.

export const DEG = 180 / Math.PI;

/** Linear-interpolated percentile (p in [0, 100]) of an unsorted array. Returns 0 for empty input. */
export function percentile(values: ArrayLike<number>, p: number): number {
  const n = values.length;
  if (!n) return 0;
  const sorted = Array.from(values).sort((a, b) => a - b);
  const rank = (Math.min(100, Math.max(0, p)) / 100) * (n - 1);
  const lo = Math.floor(rank);
  const hi = Math.ceil(rank);
  return sorted[lo] + (sorted[hi] - sorted[lo]) * (rank - lo);
}

export function mean(values: ArrayLike<number>): number {
  const n = values.length;
  if (!n) return 0;
  let s = 0;
  for (let i = 0; i < n; i++) s += values[i];
  return s / n;
}

/** Linear 1 → 0 falloff once `err` exceeds 0, reaching 0 at `zeroAt`. */
export const falloff = (err: number, zeroAt: number): number => Math.max(0, 1 - Math.max(0, err) / zeroAt);

export const roundTo = (v: number, step: number): number => Math.round(v / step) * step;
export const ceilTo = (v: number, step: number): number => Math.ceil(v / step - 1e-9) * step;
export const floorTo = (v: number, step: number): number => Math.floor(v / step + 1e-9) * step;

/** Standard USB/BT controller polling tiers. */
export const HZ_TIERS = [125, 250, 500, 1000, 2000, 4000, 8000] as const;

/** Snap a measured polling rate to the nearest standard tier (log-space). Returns 0 when idle (< 30 Hz). */
export function detectHzTier(hz: number): number {
  if (!Number.isFinite(hz) || hz < 30) return 0;
  let best: number = HZ_TIERS[0];
  let bestD = Infinity;
  for (const t of HZ_TIERS) {
    const d = Math.abs(Math.log(hz / t));
    if (d < bestD) {
      bestD = d;
      best = t;
    }
  }
  return best;
}
