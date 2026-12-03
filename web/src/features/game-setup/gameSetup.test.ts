import { describe, expect, it } from 'vitest';
import type { GameSetupReport } from '../../api/daemonClient';
import { gameSetupVerdict } from './GameSetupPanel';

const base = (over: Partial<GameSetupReport> = {}): GameSetupReport => ({
  supported: true,
  app_id: '252950',
  game: 'Rocket League',
  launch_options: 'SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT=0x045e/0x028e %command%',
  hidden_devices: [{ vendor_id: 0x054c, product_id: 0x0ce6, name: 'DualSense' }],
  proton_hook: false,
  steam: { root: '/s', running: false, flatpak: false, accounts: [] },
  game_running: null,
  steam_virtual_pads: [],
  checks: [],
  ok: true,
  can_apply: true,
  ...over,
});

describe('gameSetupVerdict', () => {
  it('is idle without a report', () => {
    expect(gameSetupVerdict(null).tone).toBe('idle');
  });

  it('flags missing launch options as two controllers', () => {
    const v = gameSetupVerdict(base({ ok: false, checks: [{ id: 'launch', level: 'error', title: 't', detail: '' }] }));
    expect(v.tone).toBe('error');
    expect(v.title).toMatch(/two controllers/);
  });

  it('a running game holding the raw pad is a duplicate even with good env', () => {
    const running = { pids: [1], env_ok: true, except: '0x045e/0x028e', ignore: null, physical_handles: [{ pid: 1, process: 'winedevice.exe', node: '/dev/hidraw10', device: 'DualSense' }] };
    expect(gameSetupVerdict(base({ game_running: running })).tone).toBe('error');
    expect(gameSetupVerdict(base({ game_running: { ...running, physical_handles: [] } })).tone).toBe('ok');
    expect(gameSetupVerdict(base({ game_running: { ...running, env_ok: false, physical_handles: [] } })).tone).toBe('error');
  });

  it('warnings only → almost ready', () => {
    expect(gameSetupVerdict(base({ ok: false, checks: [{ id: 'grab', level: 'warn', title: 't', detail: '' }] })).tone).toBe('warn');
  });
});
