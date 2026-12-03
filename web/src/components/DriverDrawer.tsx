// Right-hand drawer: connection, physical device picker, EVIOCGRAB, uinput, setup health.

import { AlertTriangle, CheckCircle2, Cpu, Gamepad2, HardDrive, LifeBuoy, MonitorSmartphone, RefreshCw, Shield, Usb, X, XCircle } from 'lucide-react';
import { useEffect, useState } from 'react';
import type { Studio } from '../hooks/useControllerStudio';
import { Button, CopyBlock, cx, Kbd, Modal, Section, Toggle } from './ui';

const hex4 = (n: number) => n.toString(16).padStart(4, '0');

export function DriverDrawer({ studio, open, onClose, onOpenSetup }: { studio: Studio; open: boolean; onClose: () => void; onOpenSetup?: () => void }) {
  const [healthOpen, setHealthOpen] = useState(false);
  const { connected, driver, devices, health } = studio;

  useEffect(() => {
    if (!open) return;
    if (connected) void studio.refreshDriver();
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && onClose();
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, connected]);

  if (!open) return <HealthModal studio={studio} open={healthOpen} onClose={() => setHealthOpen(false)} />;

  const activeId = driver?.active_device_id ?? '';
  const grab = driver?.exclusive_grab ?? false;

  return (
    <>
      <div className="fixed inset-0 z-40 bg-black/40" onMouseDown={onClose} />
      <aside className="slide-in fixed top-0 right-0 bottom-0 z-40 flex w-[400px] max-w-full flex-col border-l border-line-2 bg-panel shadow-2xl shadow-black/60" aria-label="Driver and devices">
        <header className="flex items-center gap-2 border-b border-line px-4 py-3">
          <Cpu size={15} className="text-out" />
          <h2 className="text-[13px] font-semibold">Driver & Devices</h2>
          <button type="button" onClick={onClose} className="ml-auto rounded p-1 text-ink-3 hover:bg-panel-3 hover:text-ink" aria-label="Close">
            <X size={15} />
          </button>
        </header>
        <div className="scroll-thin min-h-0 flex-1 overflow-y-auto">
          <Section
            title="Connection"
            right={
              !connected && (
                <Button variant="outline" onClick={studio.retry}>
                  <RefreshCw size={12} /> Retry
                </Button>
              )
            }
          >
            {connected ? (
              <div className="grid grid-cols-2 gap-2 text-[12px]">
                <Info label="Daemon" value={`v${health?.version ?? '?'}`} />
                <Info label="OS" value={health?.os ?? driver?.platform ?? '?'} />
                <Info label="Engine loop" value={`${Math.round(studio.snapshot.frame.poll_rate_hz)} Hz`} />
                <Info
                  label="Controller reports"
                  value={studio.snapshot.frame.input_rate_hz ? `${Math.round(studio.snapshot.frame.input_rate_hz)} /s` : '—'}
                  title="Changed input frames per second from the physical pad. Move the stick in circles to see its real report rate."
                />
                <Info label="Latency" value={`${studio.snapshot.frame.latency_us} µs`} title="Kernel event timestamp → virtual pad write (smoothed)" />
                <Info
                  label="Scheduling"
                  value={driver?.engine_scheduling?.replace(/ \(.*\)$/, '') ?? '—'}
                  color={driver?.engine_scheduling?.startsWith('SCHED_RR') || driver?.engine_scheduling?.startsWith('SCHED_FIFO') ? 'var(--color-out)' : undefined}
                  title={driver?.engine_scheduling ?? 'Engine thread scheduling class'}
                />
                <Info label="WS frames" value={`${studio.snapshot.daemonFps.toFixed(0)} /s`} />
                <Info
                  label="TS mirror Δ"
                  value={studio.snapshot.mirrorDelta === null ? '—' : studio.snapshot.mirrorDelta.toExponential(1)}
                  color={studio.snapshot.mirrorDelta !== null && studio.snapshot.mirrorDelta > 1e-3 ? 'var(--color-dodge)' : 'var(--color-out)'}
                />
              </div>
            ) : (
              <div className="space-y-2 text-[12px] leading-relaxed text-ink-2">
                <p>
                  <span className="font-semibold text-ink">Local Studio Mode.</span> The daemon isn’t reachable at <span className="num text-ink">127.0.0.1:47321</span>, so all
                  math runs in the browser’s exact TypeScript mirror. Drag sticks on the canvas or plug in a controller (Gamepad API).
                </p>
                <p className="text-ink-3">Start the daemon to drive real hardware & the virtual pad:</p>
                <CopyBlock text="cargo run --release -p controlled-daemon" />
              </div>
            )}
          </Section>

          {connected ? (
            <>
              <Section title="Physical controller" right={<Button onClick={() => void studio.refreshDriver()} title="Rescan devices"><RefreshCw size={12} /></Button>}>
                {devices.length === 0 && <p className="text-[12px] text-ink-3">No input devices reported.</p>}
                <div className="space-y-1.5">
                  {devices.map((d) => {
                    const active = d.id === activeId;
                    return (
                      <button
                        key={d.id}
                        type="button"
                        onClick={() => void studio.selectDevice(d.id, grab && !d.is_simulator)}
                        disabled={!d.connected}
                        className={cx(
                          'flex w-full items-center gap-2.5 rounded-md border px-3 py-2 text-left transition-colors disabled:opacity-40',
                          active ? 'border-out/60 bg-out/10' : 'border-line hover:border-line-2 hover:bg-panel-2',
                        )}
                      >
                        {d.is_simulator ? <MonitorSmartphone size={15} className="text-raw" /> : <Usb size={15} className={active ? 'text-out' : 'text-ink-3'} />}
                        <div className="min-w-0 flex-1">
                          <div className="truncate text-[12.5px] font-medium text-ink">{d.name}</div>
                          <div className="num truncate text-[10.5px] text-ink-3">
                            {d.is_simulator ? 'software simulator' : `${d.path} · ${hex4(d.vendor_id)}:${hex4(d.product_id)}`}
                          </div>
                        </div>
                        {d.grabbed && <span className="rounded bg-rl/20 px-1.5 py-0.5 text-[9.5px] font-semibold tracking-wide text-rl">GRABBED</span>}
                        {active && <span className="h-[7px] w-[7px] rounded-full bg-out" />}
                      </button>
                    );
                  })}
                </div>
              </Section>
              <Section title="Output">
                <Toggle
                  label={
                    <span className="flex items-center gap-2">
                      <Shield size={13} /> Exclusive grab <span className="num text-[10.5px] text-ink-3">EVIOCGRAB</span>
                    </span>
                  }
                  checked={grab}
                  accent="rl"
                  disabled={!activeId || activeId === 'simulator'}
                  onChange={(v) => void studio.selectDevice(activeId, v)}
                  hint="Hide the physical controller from games so only the processed virtual pad is seen"
                />
                <Toggle
                  label={
                    <span className="flex items-center gap-2">
                      <Gamepad2 size={13} /> Virtual controller <span className="num text-[10.5px] text-ink-3">{driver?.platform === 'windows' ? 'ViGEmBus' : 'uinput'}</span>
                    </span>
                  }
                  checked={driver?.virtual_device_active ?? false}
                  onChange={(v) => void studio.setVirtual(v)}
                />
                {driver?.virtual_device_active && (
                  <p className="num text-[11px] text-out">● {driver.virtual_device_name}</p>
                )}
                <p className="text-[11px] leading-relaxed text-ink-3">
                  Exclusive grab hides the pad's evdev node only. Proton games can still open it through hidraw, which shows up as a second (split-screen) controller.
                </p>
                {onOpenSetup && (
                  <Button variant="outline" onClick={onOpenSetup}>
                    <Shield size={12} /> Rocket League setup {studio.gameSetup && (studio.gameSetup.ok ? '· OK' : '· needs attention')}
                  </Button>
                )}
              </Section>
              <Section title="Driver health" right={<Button variant="outline" onClick={() => setHealthOpen(true)}><LifeBuoy size={12} /> Setup guide</Button>}>
                <div className="space-y-1">
                  <Check ok={driver?.uinput_available} label="uinput module available" />
                  <Check ok={driver?.uinput_writable} label="/dev/uinput writable" />
                  <Check ok={driver?.evdev_readable} label="evdev devices readable" />
                  <Check ok={driver?.virtual_device_active} label="Virtual gamepad active" />
                </div>
                {driver && driver.warnings.length > 0 && (
                  <div className="space-y-1.5 rounded-md border border-rl/40 bg-rl/10 p-2.5">
                    {driver.warnings.map((w, i) => (
                      <div key={i} className="flex gap-2 text-[11.5px] text-rl">
                        <AlertTriangle size={13} className="mt-px shrink-0" /> {w}
                      </div>
                    ))}
                  </div>
                )}
              </Section>
            </>
          ) : (
            <Section title="Browser gamepad">
              <Toggle label="Read controllers via Gamepad API" checked={studio.useGamepad} onChange={studio.setUseGamepad} accent="raw" />
              {studio.gamepads.length === 0 ? (
                <p className="text-[12px] text-ink-3">
                  No gamepad detected. Plug one in and press any button — browsers only expose pads after input.
                </p>
              ) : (
                <div className="space-y-1.5">
                  {studio.gamepads.map((g) => {
                    const active = (studio.gamepadIndex ?? studio.gamepads[0].index) === g.index;
                    return (
                      <button
                        key={g.index}
                        type="button"
                        onClick={() => studio.setGamepadIndex(g.index)}
                        className={cx('flex w-full items-center gap-2.5 rounded-md border px-3 py-2 text-left', active ? 'border-raw/60 bg-raw/10' : 'border-line hover:bg-panel-2')}
                      >
                        <Gamepad2 size={15} className={active ? 'text-raw' : 'text-ink-3'} />
                        <span className="min-w-0 flex-1 truncate text-[12px]">{g.id}</span>
                        <span className="num text-[10.5px] text-ink-3">#{g.index}</span>
                      </button>
                    );
                  })}
                </div>
              )}
              <Button variant="outline" onClick={() => setHealthOpen(true)}>
                <LifeBuoy size={12} /> Driver setup guide
              </Button>
            </Section>
          )}
          <Section title="Shortcuts">
            <div className="grid grid-cols-2 gap-y-1.5 text-[11.5px] text-ink-3">
              <span>Save profile</span>
              <span className="text-right"><Kbd>Ctrl</Kbd> <Kbd>S</Kbd></span>
              <span>Snap drag to 45°</span>
              <span className="text-right"><Kbd>Shift</Kbd> + drag</span>
              <span>Left / Right / Both view</span>
              <span className="text-right"><Kbd>1</Kbd> <Kbd>2</Kbd> <Kbd>3</Kbd></span>
            </div>
          </Section>
        </div>
      </aside>
      <HealthModal studio={studio} open={healthOpen} onClose={() => setHealthOpen(false)} />
    </>
  );
}

function Info({ label, value, color, title }: { label: string; value: string; color?: string; title?: string }) {
  return (
    <div className="rounded-md border border-line bg-panel-2 px-2.5 py-1.5" title={title}>
      <div className="label !text-[9px]">{label}</div>
      <div className="num text-[12.5px]" style={{ color }}>
        {value}
      </div>
    </div>
  );
}

function Check({ ok, label }: { ok: boolean | undefined; label: string }) {
  return (
    <div className="flex items-center gap-2 text-[12px]">
      {ok ? <CheckCircle2 size={14} className="text-out" /> : <XCircle size={14} className="text-dodge" />}
      <span className={ok ? 'text-ink-2' : 'text-ink'}>{label}</span>
    </div>
  );
}

export function HealthModal({ studio, open, onClose }: { studio: Studio; open: boolean; onClose: () => void }) {
  const d = studio.driver;
  return (
    <Modal open={open} onClose={onClose} title="Driver Setup & Health" icon={<HardDrive size={15} className="text-out" />} width={620}>
      <div className="space-y-5 p-5 text-[12.5px] leading-relaxed text-ink-2">
        {d && d.warnings.length > 0 && (
          <div className="space-y-1.5 rounded-md border border-rl/40 bg-rl/10 p-3">
            {d.warnings.map((w, i) => (
              <div key={i} className="flex gap-2 text-rl">
                <AlertTriangle size={14} className="mt-0.5 shrink-0" /> {w}
              </div>
            ))}
          </div>
        )}
        <div>
          <h3 className="mb-1.5 font-semibold text-ink">Linux (evdev + uinput)</h3>
          <p className="mb-2">
            Installs a udev rule granting your user access to <span className="num text-ink">/dev/uinput</span> and controller event nodes, and loads the{' '}
            <span className="num text-ink">uinput</span> kernel module at boot.
          </p>
          <CopyBlock text={d?.setup_command || 'sudo ./scripts/install-linux-udev.sh'} />
          <p className="mt-2 text-ink-3">Then unplug/replug the controller (or log out and back in) and restart the daemon.</p>
        </div>
        <div>
          <h3 className="mb-1.5 font-semibold text-ink">Windows (ViGEmBus + HidHide)</h3>
          <p className="mb-2">
            The virtual Xbox 360 pad needs <span className="text-ink">ViGEmBus</span>; hiding the physical pad from games (exclusive grab) needs <span className="text-ink">HidHide</span>. Run
            from an elevated PowerShell:
          </p>
          <CopyBlock text="powershell -ExecutionPolicy Bypass -File .\scripts\install-windows-drivers.ps1" />
        </div>
        <div>
          <h3 className="mb-1.5 font-semibold text-ink">Preventing double input in games</h3>
          <ul className="list-disc space-y-1 pl-5">
            <li>Enable <span className="text-ink">Exclusive Grab (EVIOCGRAB)</span> so evdev readers ignore the raw physical node.</li>
            <li>
              Proton games also reach PlayStation pads through <span className="num text-ink">/dev/hidraw</span>, and Steam Input adds its own virtual pad. Use the{' '}
              <span className="text-ink">Rocket League Setup</span> tab to write launch options that hide both (one click, with Steam closed or restarted).
            </li>
          </ul>
        </div>
      </div>
    </Modal>
  );
}
