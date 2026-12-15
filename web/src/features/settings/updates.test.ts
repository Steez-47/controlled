import { describe, expect, it } from 'vitest';
import { day, nextCheck, updatePreferences } from './Updates';

describe('update schedule', () => {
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

describe('update preferences', () => {
  const read = (values: Record<string, string>) =>
    updatePreferences({ getItem: (key) => values[key] ?? null });

  it('defaults to manual stable updates', () => {
    expect(read({})).toEqual({ automatic: false, nightly: false });
  });

  it('keeps existing nightly opt-ins until changed', () => {
    expect(read({ 'controlled.nightly': 'on' })).toEqual({ automatic: true, nightly: true });
    expect(read({
      'controlled.nightly': 'on',
      'controlled.updates.channel': 'stable',
      'controlled.updates': 'off',
    })).toEqual({ automatic: false, nightly: false });
  });
});
