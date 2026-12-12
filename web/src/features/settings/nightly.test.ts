import { describe, expect, it } from 'vitest';
import { day, nextCheck } from './Nightly';

describe('nightly schedule', () => {
  it('checks immediately on first use or after a missed check', () => {
    expect(nextCheck(0, Date.now())).toBe(0);
    expect(nextCheck(day, day * 3)).toBe(0);
  });

  it('preserves the remaining delay across launches', () => {
    expect(nextCheck(day, day + 500)).toBe(day - 500);
    expect(nextCheck(day, day * 2)).toBe(0);
  });

  it('recovers from a backwards clock adjustment', () => {
    expect(nextCheck(day + 1000, day)).toBe(0);
  });
});
