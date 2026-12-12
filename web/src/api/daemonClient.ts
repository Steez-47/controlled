// REST + WebSocket client for the Controlled daemon (docs/CONTRACT.md §4).
// All paths are relative (`/api`, `/ws`) so they work behind the Vite dev
// proxy and when the daemon serves the built UI itself. Override the origin
// with `?daemon=http://host:port` or localStorage `controlled.daemon`.

import { normalizeProfile } from '../math/presets';
import type { Profile, RawInput, TelemetryFrame } from '../math/types';

export interface Health {
  status: string;
  version: string;
  os: string;
}

export interface DriverStatus {
  platform: string;
  uinput_available: boolean;
  uinput_writable: boolean;
  evdev_readable: boolean;
  virtual_device_active: boolean;
  virtual_device_name: string;
  active_device_id: string;
  exclusive_grab: boolean;
  warnings: string[];
  setup_command: string;
  /** Scheduling class of the real-time engine thread, e.g. `SCHED_RR 10 (rtkit)`. */
  engine_scheduling?: string;
}

export type CheckLevel = 'ok' | 'info' | 'warn' | 'error';

export interface GameCheck {
  id: string;
  level: CheckLevel;
  title: string;
  detail: string;
}

export interface SteamAccount {
  account_id: string;
  localconfig: string;
  has_game: boolean;
  last_played: number | null;
  launch_options: string;
  launch_options_ok: boolean;
  /** Per-game Steam Input: 0 disabled, 1 default, 2 forced on. */
  steam_input: number | null;
  steam_input_label: string;
}

export interface GameSetupReport {
  supported: boolean;
  app_id: string;
  game: string;
  launch_options: string;
  hidden_devices: { vendor_id: number; product_id: number; name: string }[];
  /** Every Proton install hides the physical pad by itself; no launch options needed. */
  proton_hook: boolean;
  steam: { root: string; running: boolean; flatpak: boolean; accounts: SteamAccount[] } | null;
  game_running: {
    pids: number[];
    env_ok: boolean;
    except: string | null;
    ignore: string | null;
    physical_handles: { pid: number; process: string; node: string; device: string }[];
  } | null;
  steam_virtual_pads: string[];
  checks: GameCheck[];
  ok: boolean;
  can_apply: boolean;
}

export interface GameSetupApplyResult {
  status: string;
  result: { updated: string[]; backups: string[]; launch_options: string; steam_restarted: boolean };
  report: GameSetupReport;
}

export interface SteamInputReport {
  steam_found: boolean;
  steam_running: boolean;
  flatpak: boolean;
  /** Each Proton install and whether it carries the controller hook. */
  proton: { name: string; installed: boolean }[];
  games: { app_id: string; name: string; steam_input_off: boolean }[];
  /** Per-game settings still to be written (or restored) once Steam closes. */
  pending: number;
  running_games: { app_id: string; name: string; physical_nodes: string[] }[];
  errors: string[];
}

export interface ApplicationRoute {
  process: string;
  profile: string;
}

export interface SettingsView {
  routes?: ApplicationRoute[] | null;
  launch_at_login: boolean;
  autostart_supported: boolean;
  start_in_background: boolean;
  disable_steam_input: boolean;
  steam: SteamInputReport;
}

export type SettingsChange = Partial<Pick<SettingsView, 'routes' | 'launch_at_login' | 'start_in_background' | 'disable_steam_input'>>;

export type DriftLevel = 'off' | 'light' | 'medium' | 'strong' | 'maximum' | 'custom';

/** Stick drift mitigation for one stick; distances are in stick units (1 = full). */
export interface AntiDriftStick {
  level: DriftLevel;
  auto_center: boolean;
  max_correction: number;
  spike_filter_ms: number;
  smoothing_ms: number;
  jitter_band: number;
  hold_threshold: number;
  rest_radius: number;
  center_x: number;
  center_y: number;
}

export interface AntiDrift {
  left: AntiDriftStick;
  right: AntiDriftStick;
}

export interface AntiDriftView {
  config: AntiDrift;
  presets: AntiDriftStick[];
}

export interface DriftMeasurement {
  center: { x: number; y: number };
  offset: number;
  jitter: number;
  reach: number;
  recommended: AntiDriftStick;
}

export interface Device {
  id: string;
  name: string;
  path: string;
  vendor_id: number;
  product_id: number;
  is_simulator: boolean;
  grabbed: boolean;
  connected: boolean;
}

export interface ProfilesResponse {
  profiles: Profile[];
  active_profile_id: string;
}

export type ConnectionState = 'connecting' | 'connected' | 'offline';

export type ClientMessage =
  | ({ type: 'set_simulator_input' } & RawInput)
  | { type: 'update_active_profile'; profile: Profile; only_if_active?: boolean };

export class DaemonError extends Error {
  constructor(
    message: string,
    public status: number,
  ) {
    super(message);
  }
}

declare global {
  interface Window {
    controlledDesktop?: { origin: string; version: string; updates: boolean };
  }
}

function resolveOrigin(): string {
  try {
    if (window.controlledDesktop) return window.controlledDesktop.origin;
    const q = new URLSearchParams(window.location.search).get('daemon');
    if (q) {
      localStorage.setItem('controlled.daemon', q);
      return q.replace(/\/+$/, '');
    }
    const stored = localStorage.getItem('controlled.daemon');
    if (stored) return stored.replace(/\/+$/, '');
  } catch {
    /* storage unavailable */
  }
  return '';
}

export class DaemonClient {
  readonly origin: string;
  private ws: WebSocket | null = null;
  private state: ConnectionState = 'connecting';
  private stopped = true;
  private retryTimer: number | undefined;
  private backoff = 1000;
  private routeListeners = new Set<() => void>();
  private frameListeners = new Set<(f: TelemetryFrame) => void>();
  private stateListeners = new Set<(s: ConnectionState, health: Health | null) => void>();
  health: Health | null = null;

  constructor(origin = resolveOrigin()) {
    this.origin = origin;
  }

  // ───────────── REST ─────────────

  private async req<T>(method: string, path: string, body?: unknown, timeoutMs = 4000): Promise<T> {
    const ctrl = new AbortController();
    const t = window.setTimeout(() => ctrl.abort(), timeoutMs);
    try {
      const res = await fetch(`${this.origin}${path}`, {
        method,
        headers: body !== undefined ? { 'Content-Type': 'application/json' } : undefined,
        body: body !== undefined ? JSON.stringify(body) : undefined,
        signal: ctrl.signal,
      });
      const text = await res.text();
      if (!res.ok) throw new DaemonError(text || res.statusText, res.status);
      if (!text) return undefined as T;
      try {
        return JSON.parse(text) as T;
      } catch {
        throw new DaemonError('Daemon returned non-JSON response', res.status);
      }
    } finally {
      window.clearTimeout(t);
    }
  }

  getHealth = () => this.req<Health>('GET', '/api/health', undefined, 1500);
  getDriverStatus = () => this.req<DriverStatus>('GET', '/api/driver/status');
  getDevices = async () => (await this.req<{ devices: Device[] }>('GET', '/api/devices')).devices ?? [];
  selectDevice = (device_id: string, exclusive_grab: boolean) =>
    this.req<DriverStatus>('POST', '/api/devices/select', { device_id, exclusive_grab });
  setVirtual = (enabled: boolean) => this.req<unknown>('POST', '/api/driver/virtual', { enabled });
  postSimulatorInput = (input: RawInput) => this.req<unknown>('POST', '/api/simulator/input', input);
  getGameSetup = () => this.req<GameSetupReport>('GET', '/api/game-setup', undefined, 8000);
  /** Steam must be closed unless `restart_steam` (exits Steam, writes, restarts it). */
  applyGameSetup = (restart_steam: boolean, disable_steam_input = true) =>
    this.req<GameSetupApplyResult>('POST', '/api/game-setup/apply', { restart_steam, disable_steam_input }, 70000);

  getSettings = () => this.req<SettingsView>('GET', '/api/settings', undefined, 10000);
  updateSettings = (change: SettingsChange) => this.req<SettingsView>('PUT', '/api/settings', change, 15000);
  /** Exits Steam, writes the per-game settings and starts it again. */
  restartSteamForInput = () => this.req<SettingsView>('POST', '/api/steam-input/restart', { confirm: true }, 70000);

  getAntiDrift = () => this.req<AntiDriftView>('GET', '/api/anti-drift');
  setAntiDrift = (config: AntiDrift) => this.req<AntiDriftView>('PUT', '/api/anti-drift', config);
  measureDrift = (seconds: number) =>
    this.req<{ left: DriftMeasurement | null; right: DriftMeasurement | null }>('POST', '/api/anti-drift/measure', { seconds }, (seconds + 8) * 1000);

  async getProfiles(): Promise<ProfilesResponse> {
    const r = await this.req<ProfilesResponse>('GET', '/api/profiles');
    return {
      profiles: (r.profiles ?? []).map((p) => normalizeProfile(p)),
      active_profile_id: r.active_profile_id,
    };
  }
  getProfile = async (id: string) => normalizeProfile(await this.req<Profile>('GET', `/api/profiles/${encodeURIComponent(id)}`));
  createProfile = async (p: Profile) => normalizeProfile((await this.req<Profile>('POST', '/api/profiles', p)) ?? p);
  updateProfile = async (p: Profile) =>
    normalizeProfile((await this.req<Profile>('PUT', `/api/profiles/${encodeURIComponent(p.id)}`, p)) ?? p);
  deleteProfile = (id: string) => this.req<unknown>('DELETE', `/api/profiles/${encodeURIComponent(id)}`);
  activateProfile = (id: string) => this.req<unknown>('POST', `/api/profiles/${encodeURIComponent(id)}/activate`);
  importVdf = async (vdf_text: string, name: string) =>
    normalizeProfile(await this.req<Profile>('POST', '/api/profiles/import/vdf', { vdf_text, name }));
  exportVdf = async (id: string) =>
    (await this.req<{ vdf_text: string }>('GET', `/api/profiles/${encodeURIComponent(id)}/export/vdf`)).vdf_text;

  // ───────────── WebSocket ─────────────

  get connectionState() {
    return this.state;
  }

  onRoute(fn: () => void) {
    this.routeListeners.add(fn);
    return () => this.routeListeners.delete(fn);
  }

  onFrame(fn: (f: TelemetryFrame) => void) {
    this.frameListeners.add(fn);
    return () => this.frameListeners.delete(fn);
  }

  onState(fn: (s: ConnectionState, health: Health | null) => void) {
    this.stateListeners.add(fn);
    return () => this.stateListeners.delete(fn);
  }

  private setState(s: ConnectionState) {
    if (s === this.state) return;
    this.state = s;
    this.stateListeners.forEach((fn) => fn(s, this.health));
  }

  /** Start the connect / reconnect loop. Probes /api/health before opening the socket. */
  start() {
    if (!this.stopped) return;
    this.stopped = false;
    void this.attempt();
  }

  stop() {
    this.stopped = true;
    window.clearTimeout(this.retryTimer);
    this.ws?.close();
    this.ws = null;
    this.setState('offline');
  }

  /** Force an immediate reconnect attempt (e.g. user pressed "Retry"). */
  retryNow() {
    if (this.stopped || this.state === 'connected') return;
    window.clearTimeout(this.retryTimer);
    this.backoff = 1000;
    this.setState('connecting');
    void this.attempt();
  }

  private scheduleRetry() {
    if (this.stopped) return;
    window.clearTimeout(this.retryTimer);
    this.retryTimer = window.setTimeout(() => void this.attempt(), this.backoff);
    this.backoff = Math.min(this.backoff * 1.6, 8000);
  }

  private wsUrl() {
    if (this.origin) return `${this.origin.replace(/^http/, 'ws')}/ws/telemetry`;
    const proto = window.location.protocol === 'https:' ? 'wss' : 'ws';
    return `${proto}://${window.location.host}/ws/telemetry`;
  }

  private async attempt() {
    if (this.stopped) return;
    try {
      const h = await this.getHealth();
      if (!h || h.status !== 'ok') throw new Error('unhealthy');
      this.health = h;
    } catch {
      this.health = null;
      this.setState('offline');
      this.scheduleRetry();
      return;
    }
    if (this.stopped) return;
    let ws: WebSocket;
    try {
      ws = new WebSocket(this.wsUrl());
    } catch {
      this.setState('offline');
      this.scheduleRetry();
      return;
    }
    this.ws = ws;
    ws.onopen = () => {
      this.backoff = 1000;
      this.setState('connected');
    };
    ws.onmessage = (ev) => {
      if (typeof ev.data !== 'string') return;
      let msg: unknown;
      try {
        msg = JSON.parse(ev.data);
      } catch {
        return;
      }
      if (!msg || typeof msg !== 'object' || !('type' in msg)) return;
      if (msg.type === 'profile_routed') this.routeListeners.forEach((fn) => fn());
      if (msg.type === 'telemetry') {
        const f = msg as TelemetryFrame;
        this.frameListeners.forEach((fn) => fn(f));
      }
    };
    ws.onclose = () => {
      if (this.ws === ws) this.ws = null;
      this.setState('offline');
      this.scheduleRetry();
    };
    ws.onerror = () => ws.close();
  }

  /** Send a client message over the telemetry socket. Returns false if not connected. */
  send(msg: ClientMessage): boolean {
    if (!this.ws || this.ws.readyState !== WebSocket.OPEN) return false;
    this.ws.send(JSON.stringify(msg));
    return true;
  }
}

export const daemon = new DaemonClient();
