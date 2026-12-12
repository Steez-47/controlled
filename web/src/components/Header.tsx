import {
  Activity,
  ChevronDown,
  ChevronRight,
  CircleDotDashed,
  Copy,
  Cpu,
  Download,
  Ellipsis,
  FileCode2,
  FilePlus2,
  FileUp,
  FolderOpen,
  Gamepad2,
  Layers3,
  RotateCcw,
  Save,
  Settings,
  Target,
  Trash2,
} from 'lucide-react';
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { slugify } from '../math/presets';
import type { Studio, StickId } from '../hooks/useControllerStudio';
import { cx, downloadText, pickFile } from './ui';

const workspaces = [
  { id: 'studio', label: 'Deadzone Studio', icon: CircleDotDashed },
  { id: 'drift', label: 'Stick Drift Fix', icon: Target },
  { id: 'diagnostics', label: 'Diagnostics', icon: Activity },
  { id: 'presets', label: 'Preset Library', icon: Layers3 },
  { id: 'setup', label: 'Rocket League Setup', icon: Gamepad2 },
  { id: 'settings', label: 'Settings', icon: Settings },
] as const;
export type WorkspaceMode = (typeof workspaces)[number]['id'];

export function Popover({ title, trigger, children }: { title: string; trigger: ReactNode; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const outside = (e: PointerEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false);
    };
    const escape = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setOpen(false);
        ref.current?.querySelector('button')?.focus();
      }
    };
    document.addEventListener('pointerdown', outside);
    document.addEventListener('keydown', escape);
    return () => {
      document.removeEventListener('pointerdown', outside);
      document.removeEventListener('keydown', escape);
    };
  }, [open]);
  return (
    <div className="relative" ref={ref}>
      <button type="button" title={title} aria-label={title} aria-expanded={open} className="tool-button" onClick={() => setOpen(!open)}>
        {trigger}
      </button>
      {open && (
        <div className="flyout" onClick={() => setOpen(false)}>
          {children}
        </div>
      )}
    </div>
  );
}

export function Sidebar({
  studio,
  mode,
  onMode,
  onDriver,
  setupDot,
  focus,
  updateReady,
}: {
  studio: Studio;
  mode: WorkspaceMode;
  onMode: (mode: WorkspaceMode) => void;
  onDriver: () => void;
  setupDot: string | null;
  focus: StickId;
  updateReady: boolean;
}) {
  const { driver, connected, snapshot } = studio;
  const device = studio.devices.find((d) => d.id === driver?.active_device_id);
  const input =
    snapshot.source === 'simulator' ? 'Simulator' : snapshot.gamepadName || (connected && device && !device.is_simulator ? device.name : 'Simulator');
  function item({ id, label, icon: Icon }: (typeof workspaces)[number]) {
    return (
      <button
        key={id}
        className="nav-item"
        title={label}
        aria-label={label}
        aria-current={mode === id ? 'page' : undefined}
        onClick={() => onMode(id)}
      >
        <Icon size={18} />
        <span>{label}</span>
        {id === 'setup' && setupDot && <i className="dot ml-auto" style={{ background: setupDot }} />}
        {id === 'settings' && updateReady && <i className="dot ml-auto bg-out" title="Update ready" />}
      </button>
    );
  }
  return (
    <aside className="sidebar scroll-thin">
      <div className="brand">
        <img width="38" height="38" src="/icon.svg" alt="" />
        <span>Controlled</span>
      </div>
      <nav aria-label="Workspaces">
        <div className="label">Workspace</div>
        {workspaces.slice(0, 4).map(item)}
        <div className="label">System</div>
        {item(workspaces[4])}
        <button className="nav-item" title="Driver & devices" aria-label="Driver & devices" onClick={onDriver}>
          <Cpu size={18} />
          <span>Driver &amp; Devices</span>
          {!!driver?.warnings.length && <i className="dot ml-auto bg-rl" />}
        </button>
        {item(workspaces[5])}
      </nav>
      <button className="device" onClick={onDriver} title={input + ' · Manage input devices'}>
        <img src="/controller.svg" alt="" />
        <svg className="absolute inset-x-0 top-0 w-full" viewBox="0 0 200 118" aria-hidden>
          {(['left', 'right'] as const).map((s, i) => {
            const { x, y } = snapshot.frame[s === 'left' ? 'left_stick' : 'right_stick'].raw;
            return (
              <circle
                key={s}
                cx={78 + i * 44 + x * 5}
                cy={74 - y * 5}
                r="9"
                fill={focus === s ? '#563caf' : '#292932'}
                stroke={focus === s ? '#c1adff' : '#656573'}
                strokeWidth="1.5"
              />
            );
          })}
        </svg>
        <div className="flex items-center justify-between gap-2 px-3 pb-3 text-left">
          <div className="min-w-0">
            <div className="text-[11px] text-ink-3">Input device</div>
            <div className="truncate text-[13px] font-medium">{input}</div>
          </div>
          <ChevronRight size={15} className="shrink-0 text-ink-3" />
        </div>
      </button>
      <button className="connection" onClick={onDriver} title="Connection and driver status">
        <i className={cx('dot', connected ? 'bg-raw' : studio.connection === 'connecting' ? 'bg-rl' : 'bg-ink-3')} />
        <span>{connected ? 'Daemon online' : studio.connection === 'connecting' ? 'Connecting…' : 'Local mode'}</span>
        {connected && <span className="num ml-auto text-[11px] text-ink-3">{Math.round(snapshot.frame.poll_rate_hz)} Hz</span>}
      </button>
    </aside>
  );
}

export function Header({ studio, mode, onOpenVdf }: { studio: Studio; mode: WorkspaceMode; onOpenVdf: () => void }) {
  const { profile, profiles, dirty } = studio;
  const exportJson = () => downloadText(`${slugify(profile.name)}.controlled.json`, JSON.stringify(profile, null, 2));
  const importJson = async () => {
    const text = await pickFile('.json,application/json');
    if (!text) return;
    try {
      studio.importProfileJson(JSON.parse(text));
    } catch (e) {
      studio.notify(`Invalid JSON: ${(e as Error).message}`, 'error');
    }
  };

  return (
    <header className="page-head">
      <h1>{workspaces.find((w) => w.id === mode)?.label}</h1>
      <div className="profile-picker" title={profile.description}>
        <FolderOpen size={16} className="shrink-0 text-ink-3" />
        <select value={profile.id} onChange={(e) => void studio.selectProfile(e.target.value)} aria-label="Active profile">
          {!profiles.some((p) => p.id === profile.id) && <option value={profile.id}>{profile.name} (unsaved)</option>}
          {profiles.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}
            </option>
          ))}
        </select>
        {dirty && <i className="dot bg-rl" title="Unsaved changes" />}
        <ChevronDown size={15} className="shrink-0 text-ink-3" />
      </div>
      <Popover title="Profile actions" trigger={<Ellipsis size={18} />}>
        <button onClick={studio.newProfile}>
          <FilePlus2 />
          New profile
        </button>
        <button onClick={studio.duplicateProfile}>
          <Copy />
          Duplicate profile
        </button>
        <button disabled={!dirty} onClick={studio.revertProfile}>
          <RotateCcw />
          Revert changes
        </button>
        <hr />
        <button onClick={importJson}>
          <FileUp />
          Import JSON
        </button>
        <button onClick={exportJson}>
          <Download />
          Export JSON
        </button>
        <button onClick={onOpenVdf}>
          <FileCode2 />
          Steam Input .vdf
        </button>
        <hr />
        <button className="text-dodge" onClick={studio.deleteProfile}>
          <Trash2 />
          Delete profile
        </button>
      </Popover>
      <button className="save" title="Save profile (Ctrl+S)" onClick={studio.saveProfile}>
        <Save size={16} /> Save<span> profile</span>
      </button>
    </header>
  );
}
