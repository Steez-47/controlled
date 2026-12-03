import { Copy, Download, FilePlus2, FileUp, RotateCcw, Save, Shield, Trash2, Cpu, FileCode2, Usb } from 'lucide-react';
import { PRESET_IDS, slugify } from '../math/presets';
import { daemon } from '../api/daemonClient';
import type { Studio } from '../hooks/useControllerStudio';
import { Button, cx, downloadText, pickFile } from './ui';

export function ConnectionBadge({ studio, onClick }: { studio: Studio; onClick: () => void }) {
  const { connection, snapshot, driver } = studio;
  const f = snapshot.frame;
  let dot = 'bg-ink-3';
  let text = 'Local Studio Mode';
  let sub = snapshot.source === 'gamepad' ? 'Browser Gamepad' : snapshot.source === 'simulator' ? 'Simulator' : 'Offline';
  if (connection === 'connected') {
    dot = 'bg-out';
    text = 'Daemon Connected';
    const hz = f.poll_rate_hz > 0 ? `${Math.round(f.poll_rate_hz)}Hz` : `${Math.round(snapshot.daemonFps)}fps`;
    sub = `${hz} • ${f.latency_us}µs`;
  } else if (connection === 'connecting') {
    dot = 'bg-rl';
    text = 'Connecting…';
    sub = daemon.origin.replace(/^https?:\/\//, '') || window.location.host;
  }
  const warn = driver && driver.warnings.length > 0;
  return (
    <button
      type="button"
      onClick={onClick}
      className="flex h-[30px] items-center gap-2 rounded-md border border-line bg-panel-2 px-2.5 text-[11.5px] hover:border-line-2"
      title="Driver & connection"
    >
      <span className={cx('h-[7px] w-[7px] rounded-full', dot, connection !== 'offline' && 'pulse-dot')} style={connection === 'connected' ? { boxShadow: '0 0 8px var(--color-out)' } : undefined} />
      <span className="font-medium text-ink">{text}</span>
      <span className="num text-ink-3">• {sub}</span>
      {warn && <span className="ml-0.5 rounded bg-rl/20 px-1 text-[10px] font-semibold text-rl">{driver.warnings.length}</span>}
    </button>
  );
}

export function Header({ studio, onOpenDriver, onOpenVdf }: { studio: Studio; onOpenDriver: () => void; onOpenVdf: () => void }) {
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
    <header className="flex h-[52px] shrink-0 items-center gap-3 border-b border-line bg-panel px-4">
      <div className="flex items-center gap-2.5 pr-2">
        <img src="/icon.svg" alt="" className="h-8 w-8" />
        <div className="leading-none">
          <div className="text-[13px] font-bold tracking-[0.2em] text-ink">CONTROLLED</div>
          <div className="mt-0.5 text-[10px] tracking-[0.12em] text-ink-3">DEADZONE STUDIO</div>
        </div>
      </div>
      <div className="h-6 w-px bg-line" />

      <div className="flex min-w-0 items-center gap-1">
        <div className="relative">
          <select
            value={profile.id}
            onChange={(e) => void studio.selectProfile(e.target.value)}
            className="h-[30px] max-w-[280px] min-w-[200px] appearance-none truncate rounded-md border border-line bg-panel-2 pr-7 pl-2.5 text-[12.5px] font-medium text-ink outline-none hover:border-line-2 focus:border-line-2"
            aria-label="Active profile"
          >
            {!profiles.some((p) => p.id === profile.id) && <option value={profile.id}>{profile.name} (unsaved)</option>}
            {profiles.map((p) => (
              <option key={p.id} value={p.id}>
                {PRESET_IDS.has(p.id) ? '★ ' : ''}
                {p.name}
              </option>
            ))}
          </select>
          <span className="pointer-events-none absolute top-1/2 right-2.5 -translate-y-1/2 text-[9px] text-ink-3">▼</span>
        </div>
        {dirty && <span className="ml-1 h-[6px] w-[6px] rounded-full bg-rl" title="Unsaved changes" />}
        <Button onClick={() => void studio.saveProfile()} variant={dirty ? 'solid' : 'ghost'} title="Save profile (Ctrl+S)">
          <Save size={13} /> Save
        </Button>
        {dirty && (
          <Button onClick={studio.revertProfile} title="Revert unsaved changes">
            <RotateCcw size={13} />
          </Button>
        )}
        <Button onClick={studio.newProfile} title="New profile">
          <FilePlus2 size={13} />
        </Button>
        <Button onClick={studio.duplicateProfile} title="Duplicate profile">
          <Copy size={13} />
        </Button>
        <Button onClick={() => void studio.deleteProfile()} variant="danger" title="Delete profile">
          <Trash2 size={13} />
        </Button>
        <div className="mx-1 h-5 w-px bg-line" />
        <Button onClick={() => void importJson()} title="Import profile JSON">
          <FileUp size={13} /> JSON
        </Button>
        <Button onClick={exportJson} title="Export profile JSON">
          <Download size={13} />
        </Button>
        <Button onClick={onOpenVdf} title="Import / export Steam Input .vdf">
          <FileCode2 size={13} /> Steam .vdf
        </Button>
      </div>

      <div className="ml-auto flex items-center gap-2">
        {studio.connected && studio.devices.length > 0 && (
          <div className="flex items-center gap-1">
            <div className="relative">
              <Usb size={12} className="pointer-events-none absolute top-1/2 left-2 -translate-y-1/2 text-out" />
              <select
                value={studio.driver?.active_device_id ?? 'simulator'}
                onChange={(e) => {
                  const id = e.target.value;
                  void studio.selectDevice(id, id !== 'simulator' ? (studio.driver?.exclusive_grab ?? true) : false);
                }}
                className="h-[30px] max-w-[230px] appearance-none truncate rounded-md border border-line bg-panel-2 pr-6 pl-7 text-[11.5px] font-medium text-ink outline-none hover:border-line-2 focus:border-line-2"
                aria-label="Active controller"
                title="Switch active controller"
              >
                {studio.devices.map((d) => (
                  <option key={d.id} value={d.id}>
                    {d.is_simulator ? 'Simulator' : d.name}
                  </option>
                ))}
              </select>
              <span className="pointer-events-none absolute top-1/2 right-2 -translate-y-1/2 text-[9px] text-ink-3">▼</span>
            </div>
            {studio.driver && studio.driver.active_device_id !== 'simulator' && (
              <button
                type="button"
                onClick={() => void studio.selectDevice(studio.driver!.active_device_id, !studio.driver!.exclusive_grab)}
                title="Exclusive Grab (EVIOCGRAB): hides physical controller from games so only Controlled Virtual Gamepad is visible"
                className={cx(
                  'flex h-[30px] items-center gap-1 rounded-md border px-2 text-[11px] font-medium transition-colors',
                  studio.driver.exclusive_grab
                    ? 'border-rl/60 bg-rl/15 text-rl'
                    : 'border-line bg-panel-2 text-ink-3 hover:border-line-2 hover:text-ink',
                )}
              >
                <Shield size={12} /> {studio.driver.exclusive_grab ? 'Grabbed' : 'Shared'}
              </button>
            )}
          </div>
        )}
        <ConnectionBadge studio={studio} onClick={onOpenDriver} />
        <Button variant="outline" onClick={onOpenDriver} title="Driver, devices & virtual output">
          <Cpu size={13} /> Driver
        </Button>
      </div>
    </header>
  );
}
