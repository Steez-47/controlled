import { describe, expect, it } from 'vitest';
import type { SteamInputReport } from '../../api/daemonClient';
import { steamNotes } from './SettingsPanel';

const report = (over: Partial<SteamInputReport> = {}): SteamInputReport => ({
  steam_found: true,
  steam_running: true,
  flatpak: false,
  proton: [{ name: 'Proton - Experimental', installed: true }],
  games: [],
  pending: 0,
  running_games: [],
  errors: [],
  ...over,
});

describe('steamNotes', () => {
  it('is all clear when hooked and written', () => {
    expect(steamNotes(true, report()).every((n) => n.tone === 'ok')).toBe(true);
  });

  it('asks to relaunch a game that still holds the physical pad', () => {
    const notes = steamNotes(true, report({ running_games: [{ app_id: '2225070', name: 'Trackmania', physical_nodes: ['/dev/hidraw7'] }] }));
    expect(notes.find((n) => n.tone === 'error')?.text).toMatch(/Trackmania.*launch it again/);
  });

  it('explains pending settings while Steam runs', () => {
    expect(steamNotes(true, report({ pending: 3 })).some((n) => /3 per-game.*when Steam next closes/.test(n.text))).toBe(true);
    expect(steamNotes(false, report({ pending: 1 }))).toEqual([{ tone: 'pending', text: expect.stringMatching(/restored/) }]);
  });
});
