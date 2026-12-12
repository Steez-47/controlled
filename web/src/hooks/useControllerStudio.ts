// Central studio state: connection, profiles, live input & telemetry.
//
// Three input paths feed one pipeline:
//   1. Daemon live hardware — 60 Hz `/ws/telemetry` frames (authoritative output).
//   2. Canvas drag / snap / sweep simulator — local overrides, mirrored to the
//      daemon via `set_simulator_input` so the real uinput pad moves too.
//   3. Browser Gamepad API — used whenever the daemon isn't streaming.
// High-rate data lives in a ref (read by canvases in rAF); React state gets a
// throttled snapshot for text readouts.

import { useCallback, useEffect, useMemo, useRef, useState, type MutableRefObject } from 'react';
import { daemon, DaemonError, type ConnectionState, type Device, type DriverStatus, type GameSetupReport, type Health } from '../api/daemonClient';
import { computeFrame } from '../math/deadzone';
import { circularity } from './circularity';
import { PRESETS, newProfileId, normalizeProfile } from '../math/presets';
import type { Profile, RawInput, RocketLeagueSettings, StickConfig, TelemetryFrame, TriggerConfig, Vec2 } from '../math/types';
import { exportVdf as exportVdfLocal, importVdf as importVdfLocal } from '../math/vdf';

export type StickId = 'left' | 'right';
export type TriggerId = 'left' | 'right';
export type InputSource = 'daemon' | 'gamepad' | 'simulator' | 'idle';

export interface Overrides {
  left: Vec2 | null;
  right: Vec2 | null;
  left_trigger: number | null;
  right_trigger: number | null;
}

export interface LiveState {
  raw: RawInput;
  frame: TelemetryFrame;
  source: InputSource;
  /** Max |daemon output − TS mirror output| over both sticks (null when not comparable). */
  mirrorDelta: number | null;
  daemonFrameAt: number;
  daemonFps: number;
  gamepadName: string | null;
}

export interface Toast {
  id: number;
  kind: 'info' | 'success' | 'error';
  text: string;
}

const ZERO_INPUT: RawInput = { left_x: 0, left_y: 0, right_x: 0, right_y: 0, left_trigger: 0, right_trigger: 0 };
const LS_KEY = 'controlled.profiles.v1';
const FRESH_MS = 600;

function loadLocal(): { profiles: Profile[]; active: string } {
  try {
    const raw = localStorage.getItem(LS_KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as { profiles?: unknown[]; active?: string };
      const profiles = (parsed.profiles ?? []).map((p) => normalizeProfile(p));
      if (profiles.length) return { profiles, active: parsed.active ?? profiles[0].id };
    }
  } catch {
    /* ignore */
  }
  return { profiles: structuredClone(PRESETS), active: PRESETS[0].id };
}

function saveLocal(profiles: Profile[], active: string) {
  try {
    localStorage.setItem(LS_KEY, JSON.stringify({ profiles, active }));
  } catch {
    /* ignore */
  }
}

const stickKey = (s: StickId): 'left_stick' | 'right_stick' => (s === 'left' ? 'left_stick' : 'right_stick');
const triggerKey = (t: TriggerId): 'left_trigger' | 'right_trigger' => (t === 'left' ? 'left_trigger' : 'right_trigger');

function readGamepad(index: number | null): { input: RawInput; name: string } | null {
  if (typeof navigator === 'undefined' || !navigator.getGamepads) return null;
  const pads = navigator.getGamepads();
  const gp = (index !== null ? pads[index] : null) ?? pads.find((p) => p && p.connected) ?? null;
  if (!gp) return null;
  const ax = (i: number) => (gp.axes.length > i ? gp.axes[i] : 0);
  const btn = (i: number) => (gp.buttons.length > i ? gp.buttons[i].value : 0);
  return {
    name: gp.id,
    // Browser +y is down; math space is +y up.
    input: {
      left_x: ax(0),
      left_y: -ax(1),
      right_x: ax(2),
      right_y: -ax(3),
      left_trigger: btn(6),
      right_trigger: btn(7),
    },
  };
}

function outputDelta(a: TelemetryFrame, b: TelemetryFrame): number {
  return Math.max(
    Math.abs(a.left_stick.output.x - b.left_stick.output.x),
    Math.abs(a.left_stick.output.y - b.left_stick.output.y),
    Math.abs(a.right_stick.output.x - b.right_stick.output.x),
    Math.abs(a.right_stick.output.y - b.right_stick.output.y),
  );
}

/** Pull `error` out of a daemon `{ "error": "..." }` body. */
function parseError(body: string): string {
  try {
    const v = JSON.parse(body) as { error?: string };
    if (v && typeof v.error === 'string') return v.error;
  } catch {
    /* plain text */
  }
  return body;
}

export function useControllerStudio() {
  // ───────────── connection ─────────────
  const [connection, setConnection] = useState<ConnectionState>('connecting');
  const [health, setHealth] = useState<Health | null>(null);
  const [driver, setDriver] = useState<DriverStatus | null>(null);
  const [devices, setDevices] = useState<Device[]>([]);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const connected = connection === 'connected';

  const notify = useCallback((text: string, kind: Toast['kind'] = 'info') => {
    const id = Date.now() + Math.random();
    setToasts((t) => [...t.slice(-3), { id, kind, text }]);
    window.setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), kind === 'error' ? 6000 : 3200);
  }, []);

  // ───────────── profiles ─────────────
  const initial = useMemo(loadLocal, []);
  const [profiles, setProfiles] = useState<Profile[]>(initial.profiles);
  const [profile, setProfile] = useState<Profile>(
    () => structuredClone(initial.profiles.find((p) => p.id === initial.active) ?? initial.profiles[0]),
  );
  const [dirty, setDirty] = useState(false);
  const profileRef = useRef(profile);
  profileRef.current = profile;

  // ───────────── live input ─────────────
  const overridesRef = useRef<Overrides>({ left: null, right: null, left_trigger: null, right_trigger: null });
  const daemonFrameRef = useRef<TelemetryFrame | null>(null);
  const [gamepadIndex, setGamepadIndex] = useState<number | null>(null);
  const gamepadIndexRef = useRef<number | null>(null);
  gamepadIndexRef.current = gamepadIndex;
  const [gamepads, setGamepads] = useState<{ index: number; id: string }[]>([]);
  const [useGamepad, setUseGamepad] = useState(true);
  const useGamepadRef = useRef(useGamepad);
  useGamepadRef.current = useGamepad;

  const liveRef = useRef<LiveState>({
    raw: ZERO_INPUT,
    frame: computeFrame(ZERO_INPUT, profile),
    source: 'idle',
    mirrorDelta: null,
    daemonFrameAt: 0,
    daemonFps: 0,
    gamepadName: null,
  });
  const [snapshot, setSnapshot] = useState<LiveState>(liveRef.current);

  // Daemon connection lifecycle
  useEffect(() => {
    const offState = daemon.onState((s, h) => {
      setConnection(s);
      setHealth(h);
    });
    let frames = 0;
    let fpsWindow = performance.now();
    const offFrame = daemon.onFrame((f) => {
      daemonFrameRef.current = f;
      const now = performance.now();
      liveRef.current.daemonFrameAt = now;
      frames++;
      if (now - fpsWindow >= 1000) {
        liveRef.current.daemonFps = (frames * 1000) / (now - fpsWindow);
        frames = 0;
        fpsWindow = now;
      }
    });
    daemon.start();
    return () => {
      offState();
      offFrame();
      daemon.stop();
    };
  }, []);

  const refreshDriver = useCallback(async () => {
    try {
      const [st, devs] = await Promise.all([daemon.getDriverStatus(), daemon.getDevices()]);
      setDriver(st);
      setDevices(devs);
    } catch (e) {
      console.warn('driver refresh failed', e);
    }
  }, []);

  // ───────────── game setup (duplicate-controller checks) ─────────────
  const [gameSetup, setGameSetup] = useState<GameSetupReport | null>(null);
  const [gameSetupBusy, setGameSetupBusy] = useState(false);
  const refreshGameSetup = useCallback(async () => {
    try {
      setGameSetup(await daemon.getGameSetup());
    } catch (e) {
      console.warn('game setup refresh failed', e);
    }
  }, []);
  const applyGameSetup = useCallback(
    async (restartSteam: boolean) => {
      setGameSetupBusy(true);
      try {
        const r = await daemon.applyGameSetup(restartSteam);
        setGameSetup(r.report);
        notify(
          r.result.steam_restarted
            ? `Launch options written for ${r.result.updated.length} Steam account(s); Steam is restarting`
            : `Launch options written for ${r.result.updated.length} Steam account(s). Start Steam and launch the game.`,
          'success',
        );
        return true;
      } catch (e) {
        const msg = e instanceof DaemonError ? parseError(e.message) : (e as Error).message;
        notify(msg, 'error');
        void refreshGameSetup();
        return false;
      } finally {
        setGameSetupBusy(false);
      }
    },
    [notify, refreshGameSetup],
  );
  useEffect(() => {
    if (!connected) {
      setGameSetup(null);
      return;
    }
    void refreshGameSetup();
    const t = window.setInterval(() => void refreshGameSetup(), 6000);
    return () => window.clearInterval(t);
  }, [connected, refreshGameSetup]);

  // On connect: pull driver + profiles from daemon.
  useEffect(() => {
    if (!connected) {
      setDriver(null);
      setDevices([]);
      return;
    }
    let cancelled = false;
    let revision = 0;
    const loadProfiles = async () => {
      const request = ++revision;
      try {
        let { profiles: remote, active_profile_id } = await daemon.getProfiles();
        if (!remote.length) {
          for (const p of PRESETS) await daemon.createProfile(p).catch(() => undefined);
          ({ profiles: remote, active_profile_id } = await daemon.getProfiles());
        }
        if (cancelled || request !== revision || !remote.length) return;
        setProfiles(remote);
        const active = remote.find((p) => p.id === active_profile_id) ?? remote[0];
        setProfile(structuredClone(active));
        setDirty(false);
      } catch (e) {
        notify(`Could not load daemon profiles: ${(e as Error).message}`, 'error');
      }
    };
    void refreshDriver();
    void loadProfiles();
    const offRoute = daemon.onRoute(() => void loadProfiles());
    const t = window.setInterval(() => void refreshDriver(), 5000);
    return () => {
      cancelled = true;
      offRoute();
      window.clearInterval(t);
    };
  }, [connected, refreshDriver, notify]);

  // Gamepad discovery
  useEffect(() => {
    const scan = () => {
      const pads = navigator.getGamepads ? Array.from(navigator.getGamepads()) : [];
      setGamepads(pads.filter((p): p is Gamepad => !!p && p.connected).map((p) => ({ index: p.index, id: p.id })));
    };
    scan();
    window.addEventListener('gamepadconnected', scan);
    window.addEventListener('gamepaddisconnected', scan);
    const t = window.setInterval(scan, 2000);
    return () => {
      window.removeEventListener('gamepadconnected', scan);
      window.removeEventListener('gamepaddisconnected', scan);
      window.clearInterval(t);
    };
  }, []);

  // Main 60+ FPS loop: merge sources, compute local mirror, push sim input upstream.
  const lastSentRef = useRef<string>('');
  useEffect(() => {
    let raf = 0;
    let lastSnap = 0;
    const tick = (now: number) => {
      raf = requestAnimationFrame(tick);
      const live = liveRef.current;
      const ov = overridesRef.current;
      const hasOverride = ov.left !== null || ov.right !== null || ov.left_trigger !== null || ov.right_trigger !== null;
      const df = daemonFrameRef.current;
      const daemonFresh = daemon.connectionState === 'connected' && !!df && now - live.daemonFrameAt < FRESH_MS;

      let base: RawInput = ZERO_INPUT;
      let source: InputSource = 'idle';
      live.gamepadName = null;
      if (daemonFresh && df) {
        base = {
          left_x: df.left_stick.raw.x,
          left_y: df.left_stick.raw.y,
          right_x: df.right_stick.raw.x,
          right_y: df.right_stick.raw.y,
          left_trigger: df.left_trigger.raw,
          right_trigger: df.right_trigger.raw,
        };
        source = 'daemon';
      } else if (useGamepadRef.current) {
        const gp = readGamepad(gamepadIndexRef.current);
        if (gp) {
          base = gp.input;
          source = 'gamepad';
          live.gamepadName = gp.name;
        }
      }

      const raw: RawInput = {
        left_x: ov.left ? ov.left.x : base.left_x,
        left_y: ov.left ? ov.left.y : base.left_y,
        right_x: ov.right ? ov.right.x : base.right_x,
        right_y: ov.right ? ov.right.y : base.right_y,
        left_trigger: ov.left_trigger ?? base.left_trigger,
        right_trigger: ov.right_trigger ?? base.right_trigger,
      };
      if (hasOverride) source = 'simulator';

      const p = profileRef.current;
      const local = computeFrame(raw, p, source === 'daemon' && df ? df.device_id : source);
      if (source === 'daemon' && df) {
        live.frame = df;
        // Compare like with like: the daemon's pipeline saw the drift-filtered sticks.
        const l = df.left_stick.filtered ?? df.left_stick.raw;
        const r = df.right_stick.filtered ?? df.right_stick.raw;
        live.mirrorDelta = outputDelta(df, computeFrame({ ...raw, left_x: l.x, left_y: l.y, right_x: r.x, right_y: r.y }, p));
      } else {
        if (daemonFresh && df) {
          local.poll_rate_hz = df.poll_rate_hz;
          local.latency_us = df.latency_us;
        }
        live.frame = local;
        live.mirrorDelta = null;
      }
      live.raw = raw;
      live.source = source;
      circularity.sample('left', live.frame.left_stick.calibrated.x, live.frame.left_stick.calibrated.y);
      circularity.sample('right', live.frame.right_stick.calibrated.x, live.frame.right_stick.calibrated.y);

      // Mirror simulator input to daemon so the virtual uinput pad follows the drag.
      if (daemon.connectionState === 'connected') {
        const key = hasOverride ? JSON.stringify(raw) : 'idle';
        if (key !== lastSentRef.current) {
          const payload = hasOverride ? raw : ZERO_INPUT;
          if (daemon.send({ type: 'set_simulator_input', ...payload })) lastSentRef.current = key;
        }
      }

      if (now - lastSnap > 66) {
        lastSnap = now;
        setSnapshot({ ...live });
      }
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, []);

  // ───────────── simulator controls ─────────────
  const setStickOverride = useCallback((stick: StickId, v: Vec2 | null) => {
    overridesRef.current[stick] = v;
  }, []);
  const setTriggerOverride = useCallback((t: TriggerId, v: number | null) => {
    overridesRef.current[t === 'left' ? 'left_trigger' : 'right_trigger'] = v;
  }, []);
  const clearOverrides = useCallback(() => {
    overridesRef.current = { left: null, right: null, left_trigger: null, right_trigger: null };
  }, []);

  // ───────────── live profile push (WS, throttled) ─────────────
  const pushTimer = useRef<number | undefined>(undefined);
  const pendingPush = useRef<Profile | null>(null);
  const pushLive = useCallback((p: Profile) => {
    if (daemon.connectionState !== 'connected') return;
    pendingPush.current = p;
    if (pushTimer.current !== undefined) return;
    pushTimer.current = window.setTimeout(() => {
      pushTimer.current = undefined;
      if (pendingPush.current) daemon.send({ type: 'update_active_profile', profile: pendingPush.current, only_if_active: true });
      pendingPush.current = null;
    }, 30);
  }, []);

  const updateProfile = useCallback(
    (fn: (draft: Profile) => void) => {
      setProfile((prev) => {
        const next = structuredClone(prev);
        fn(next);
        pushLive(next);
        return next;
      });
      setDirty(true);
    },
    [pushLive],
  );

  const updateStick = useCallback(
    (stick: StickId, patch: Partial<StickConfig> | ((s: StickConfig) => void)) =>
      updateProfile((d) => {
        const s = d[stickKey(stick)];
        if (typeof patch === 'function') patch(s);
        else Object.assign(s, patch);
      }),
    [updateProfile],
  );
  const updateTrigger = useCallback(
    (t: TriggerId, patch: Partial<TriggerConfig>) => updateProfile((d) => Object.assign(d[triggerKey(t)], patch)),
    [updateProfile],
  );
  const updateRL = useCallback(
    (patch: Partial<RocketLeagueSettings>) => updateProfile((d) => Object.assign(d.rocket_league, patch)),
    [updateProfile],
  );

  const persistList = useCallback(
    (list: Profile[], activeId: string) => {
      setProfiles(list);
      if (!connected) saveLocal(list, activeId);
    },
    [connected],
  );

  const selectProfile = useCallback(
    async (id: string) => {
      const p = profiles.find((x) => x.id === id);
      if (!p) return;
      if (dirty && !window.confirm('Discard unsaved changes to the current profile?')) return;
      setProfile(structuredClone(p));
      setDirty(false);
      if (connected) {
        try {
          await daemon.activateProfile(id);
        } catch (e) {
          notify(`Activate failed: ${(e as Error).message}`, 'error');
        }
      } else saveLocal(profiles, id);
    },
    [profiles, dirty, connected, notify],
  );

  const saveProfile = useCallback(async () => {
    const p = profileRef.current;
    const exists = profiles.some((x) => x.id === p.id);
    try {
      let saved = p;
      if (connected) {
        saved = exists ? await daemon.updateProfile(p) : await daemon.createProfile(p);
        if (!exists) await daemon.activateProfile(saved.id).catch(() => undefined);
      }
      const list = exists ? profiles.map((x) => (x.id === saved.id ? saved : x)) : [...profiles, saved];
      persistList(list, saved.id);
      setProfile(structuredClone(saved));
      setDirty(false);
      notify(`Saved “${saved.name}”${connected ? ' to daemon' : ' locally'}`, 'success');
    } catch (e) {
      notify(`Save failed: ${(e as Error).message}`, 'error');
    }
  }, [profiles, connected, persistList, notify]);

  const addProfile = useCallback(
    async (p: Profile, message: string) => {
      let saved = p;
      try {
        if (connected) {
          saved = await daemon.createProfile(p);
          await daemon.activateProfile(saved.id).catch(() => undefined);
        }
      } catch (e) {
        notify(`Create failed: ${(e as Error).message}`, 'error');
        return;
      }
      const list = [...profiles.filter((x) => x.id !== saved.id), saved];
      persistList(list, saved.id);
      setProfile(structuredClone(saved));
      setDirty(false);
      pushLive(saved);
      notify(message, 'success');
    },
    [profiles, connected, persistList, pushLive, notify],
  );

  const newProfile = useCallback(() => {
    const base = structuredClone(PRESETS[0]);
    void addProfile({ ...base, id: newProfileId(), name: 'New Profile', description: '' }, 'Created new profile');
  }, [addProfile]);

  const duplicateProfile = useCallback(() => {
    const p = structuredClone(profileRef.current);
    void addProfile({ ...p, id: newProfileId(), name: `${p.name} (copy)` }, `Duplicated “${p.name}”`);
  }, [addProfile]);

  const deleteProfile = useCallback(async () => {
    const p = profileRef.current;
    if (profiles.length <= 1) {
      notify('Cannot delete the last profile', 'error');
      return;
    }
    if (!window.confirm(`Delete profile “${p.name}”?`)) return;
    try {
      if (connected && profiles.some((x) => x.id === p.id)) await daemon.deleteProfile(p.id);
    } catch (e) {
      notify(`Delete failed: ${(e as Error).message}`, 'error');
      return;
    }
    const list = profiles.filter((x) => x.id !== p.id);
    const next = list[0];
    persistList(list, next.id);
    setProfile(structuredClone(next));
    setDirty(false);
    if (connected) await daemon.activateProfile(next.id).catch(() => undefined);
    notify(`Deleted “${p.name}”`, 'info');
  }, [profiles, connected, persistList, notify]);

  const importProfileJson = useCallback(
    (data: unknown) => {
      const p = normalizeProfile(data);
      if (profiles.some((x) => x.id === p.id)) p.id = newProfileId();
      void addProfile(p, `Imported “${p.name}”`);
    },
    [profiles, addProfile],
  );

  const importProfile = useCallback(
    (p: Profile) => {
      const copy = structuredClone(p);
      if (profiles.some((x) => x.id === copy.id)) copy.id = newProfileId();
      void addProfile(copy, `Imported “${copy.name}”`);
    },
    [profiles, addProfile],
  );

  const parseVdf = useCallback(
    async (text: string, name: string): Promise<{ profile: Profile; notes: string[]; via: 'daemon' | 'local' }> => {
      if (connected) {
        try {
          const profile = await daemon.importVdf(text, name);
          return { profile, notes: ['Parsed by daemon (controlled-math)'], via: 'daemon' };
        } catch (e) {
          console.warn('daemon vdf import failed, falling back', e);
        }
      }
      const r = importVdfLocal(text, name);
      return { ...r, via: 'local' };
    },
    [connected],
  );

  const exportVdf = useCallback(async (): Promise<{ text: string; via: 'daemon' | 'local' }> => {
    const p = profileRef.current;
    if (connected && !dirty && profiles.some((x) => x.id === p.id)) {
      try {
        return { text: await daemon.exportVdf(p.id), via: 'daemon' };
      } catch (e) {
        console.warn('daemon vdf export failed, falling back', e);
      }
    }
    return { text: exportVdfLocal(p), via: 'local' };
  }, [connected, dirty, profiles]);

  const revertProfile = useCallback(() => {
    const p = profiles.find((x) => x.id === profileRef.current.id);
    if (p) {
      setProfile(structuredClone(p));
      pushLive(p);
      setDirty(false);
    }
  }, [profiles, pushLive]);

  // ───────────── driver actions ─────────────
  const selectDevice = useCallback(
    async (deviceId: string, exclusive: boolean) => {
      try {
        const st = await daemon.selectDevice(deviceId, exclusive);
        if (st && typeof st === 'object' && 'platform' in st) setDriver(st);
        await refreshDriver();
      } catch (e) {
        notify(`Device select failed: ${(e as Error).message}`, 'error');
      }
    },
    [refreshDriver, notify],
  );

  const setVirtual = useCallback(
    async (enabled: boolean) => {
      try {
        await daemon.setVirtual(enabled);
        await refreshDriver();
        notify(`Virtual controller ${enabled ? 'enabled' : 'disabled'}`, 'info');
      } catch (e) {
        notify(`Virtual toggle failed: ${(e as Error).message}`, 'error');
      }
    },
    [refreshDriver, notify],
  );

  return {
    // connection
    connection,
    connected,
    health,
    driver,
    devices,
    refreshDriver,
    gameSetup,
    gameSetupBusy,
    refreshGameSetup,
    applyGameSetup,
    selectDevice,
    setVirtual,
    retry: () => daemon.retryNow(),
    // profiles
    profiles,
    profile,
    dirty,
    selectProfile,
    updateProfile,
    updateStick,
    updateTrigger,
    updateRL,
    saveProfile,
    revertProfile,
    newProfile,
    duplicateProfile,
    deleteProfile,
    importProfileJson,
    importProfile,
    parseVdf,
    exportVdf,
    // live
    liveRef,
    snapshot,
    setStickOverride,
    setTriggerOverride,
    clearOverrides,
    gamepads,
    gamepadIndex,
    setGamepadIndex,
    useGamepad,
    setUseGamepad,
    // ui
    toasts,
    notify,
  };
}

export type Studio = ReturnType<typeof useControllerStudio>;
export type LiveRef = MutableRefObject<LiveState>;
