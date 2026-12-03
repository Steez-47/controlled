// Rocket League / Steam / Proton setup: make the game see exactly one controller.

import {
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  CircleDashed,
  EyeOff,
  Gamepad2,
  Info,
  Loader2,
  MonitorPlay,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  Wand2,
  XCircle,
} from 'lucide-react';
import { useState, type ReactNode } from 'react';
import type { CheckLevel, GameSetupReport } from '../../api/daemonClient';
import { Button, CopyBlock, cx } from '../../components/ui';
import type { Studio } from '../../hooks/useControllerStudio';

const hex4 = (n: number) => n.toString(16).padStart(4, '0');

const LEVEL_STYLE: Record<CheckLevel, { icon: typeof CheckCircle2; color: string }> = {
  ok: { icon: CheckCircle2, color: 'text-out' },
  info: { icon: Info, color: 'text-raw' },
  warn: { icon: AlertTriangle, color: 'text-rl' },
  error: { icon: XCircle, color: 'text-dodge' },
};

type Verdict = { tone: 'ok' | 'warn' | 'error' | 'idle'; title: string; sub: string };

/** One-line summary of what the game will see. */
export function gameSetupVerdict(r: GameSetupReport | null): Verdict {
  if (!r) return { tone: 'idle', title: 'Checking Rocket League setup…', sub: 'Waiting for the daemon.' };
  const running = r.game_running;
  if (running) {
    const dup = !running.env_ok || running.physical_handles.length > 0;
    return dup
      ? { tone: 'error', title: `${r.game} is running with a duplicate controller`, sub: 'Start/Options on the raw pad opens a split-screen player. Close the game, apply the fix, relaunch.' }
      : { tone: 'ok', title: `${r.game} is running and sees only the virtual pad`, sub: 'Deadzones apply to every input; no split-screen ghost player.' };
  }
  const launchBad = r.checks.some((c) => c.id === 'launch' && c.level === 'error');
  if (launchBad)
    return { tone: 'error', title: `${r.game} will see two controllers`, sub: 'Proton exposes your physical pad through /dev/hidraw even with exclusive grab. One click fixes it.' };
  if (!r.ok) return { tone: 'warn', title: 'Almost ready', sub: 'See the items marked below.' };
  return { tone: 'ok', title: `${r.game} will only see Controlled Virtual Gamepad`, sub: 'Launch it from Steam as usual.' };
}

export function Card({ title, icon, right, children, className }: { title: string; icon?: ReactNode; right?: ReactNode; children: ReactNode; className?: string }) {
  return (
    <section className={cx('rounded-lg border border-line bg-panel', className)}>
      <header className="flex items-center gap-2 border-b border-line px-4 py-2.5">
        {icon}
        <h2 className="label">{title}</h2>
        <div className="ml-auto">{right}</div>
      </header>
      <div className="space-y-3 p-4">{children}</div>
    </section>
  );
}

/** What the game enumerates, as a row of chips. */
function SeenBy({ r }: { r: GameSetupReport }) {
  const running = r.game_running;
  const launchOk = r.steam?.accounts.some((a) => a.has_game && a.launch_options_ok) ?? false;
  const hidden = running ? running.env_ok && running.physical_handles.length === 0 : launchOk || r.proton_hook;
  const physical = r.hidden_devices.filter((d) => !(d.vendor_id === 0x045e && d.product_id === 0x028e));
  const chips: { label: string; sub: string; visible: boolean; good: boolean }[] = [
    { label: 'Controlled Virtual Gamepad', sub: '045e:028e · processed', visible: true, good: true },
    ...(physical.length
      ? physical.map((d) => ({ label: d.name || 'Physical controller', sub: `${hex4(d.vendor_id)}:${hex4(d.product_id)} · raw`, visible: !hidden, good: hidden }))
      : [{ label: 'Physical controller', sub: 'raw (hidraw)', visible: !hidden, good: hidden }]),
    { label: 'Steam Input pad', sub: '28de:11ff · raw', visible: !hidden && (r.steam_virtual_pads.length > 0 || !running), good: hidden },
  ];
  return (
    <div className="flex flex-wrap items-center gap-2">
      {chips.map((c, i) => (
        <div
          key={i}
          className={cx(
            'flex items-center gap-2 rounded-md border px-2.5 py-1.5',
            c.good ? (c.visible ? 'border-out/50 bg-out/10' : 'border-line bg-panel-2 opacity-70') : 'border-dodge/50 bg-dodge/10',
          )}
        >
          {c.visible ? <Gamepad2 size={14} className={c.good ? 'text-out' : 'text-dodge'} /> : <EyeOff size={14} className="text-ink-3" />}
          <div className="leading-tight">
            <div className={cx('text-[12px] font-medium', c.visible ? 'text-ink' : 'text-ink-3 line-through')}>{c.label}</div>
            <div className="num text-[10px] text-ink-3">{c.visible ? c.sub : 'hidden from game'}</div>
          </div>
        </div>
      ))}
      <ArrowRight size={14} className="text-ink-3" />
      <div className="flex items-center gap-2 rounded-md border border-line-2 bg-panel-2 px-2.5 py-1.5">
        <MonitorPlay size={14} className="text-rl" />
        <div className="leading-tight">
          <div className="text-[12px] font-medium text-ink">{r.game}</div>
          <div className="num text-[10px] text-ink-3">{running ? `running · pid ${running.pids[0]}` : 'not running'}</div>
        </div>
      </div>
    </div>
  );
}

export function GameSetupPanel({ studio }: { studio: Studio }) {
  const r = studio.gameSetup;
  const [confirmRestart, setConfirmRestart] = useState(false);
  const verdict = gameSetupVerdict(r);
  const rl = studio.profile.rocket_league;

  if (studio.connection === 'connecting') {
    return (
      <div className="mx-auto flex max-w-3xl items-center gap-2 rounded-lg border border-line bg-panel p-6 text-[13px] text-ink-2">
        <Loader2 size={15} className="animate-spin text-ink-3" /> Connecting to the daemon…
      </div>
    );
  }
  if (!studio.connected) {
    return (
      <div className="mx-auto max-w-3xl rounded-lg border border-line bg-panel p-6 text-[13px] leading-relaxed text-ink-2">
        <h2 className="mb-2 text-[15px] font-semibold text-ink">Rocket League setup needs the daemon</h2>
        <p className="mb-3">Start the daemon so it can check Steam, Proton and the running game:</p>
        <CopyBlock text="cargo run --release -p controlled-daemon" />
      </div>
    );
  }

  const steamRunning = r?.steam?.running ?? false;
  const accounts = r?.steam?.accounts.filter((a) => a.has_game) ?? [];
  const toneBorder = { ok: 'border-out/50', warn: 'border-rl/50', error: 'border-dodge/60', idle: 'border-line' }[verdict.tone];
  const toneBg = { ok: 'bg-out/8', warn: 'bg-rl/8', error: 'bg-dodge/8', idle: 'bg-panel' }[verdict.tone];
  const ToneIcon = { ok: ShieldCheck, warn: AlertTriangle, error: XCircle, idle: CircleDashed }[verdict.tone];
  const toneColor = { ok: 'text-out', warn: 'text-rl', error: 'text-dodge', idle: 'text-ink-3' }[verdict.tone];

  const apply = async (restart: boolean) => {
    setConfirmRestart(false);
    await studio.applyGameSetup(restart);
  };

  return (
    <div className="mx-auto max-w-6xl space-y-4">
      {/* Verdict */}
      <div className={cx('rounded-lg border p-4', toneBorder, toneBg)}>
        <div className="flex items-start gap-3">
          <ToneIcon size={22} className={cx('mt-0.5 shrink-0', toneColor)} />
          <div className="min-w-0 flex-1">
            <h1 className="text-[15px] font-semibold text-ink">{verdict.title}</h1>
            <p className="mt-0.5 text-[12.5px] text-ink-2">{verdict.sub}</p>
          </div>
          <Button variant="outline" onClick={() => void studio.refreshGameSetup()} title="Re-check now">
            <RefreshCw size={12} /> Re-check
          </Button>
        </div>
        {r && (
          <div className="mt-3">
            <SeenBy r={r} />
          </div>
        )}
      </div>

      {r && (
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-[minmax(0,1.25fr)_minmax(0,1fr)]">
          <div className="space-y-4">
            {/* Fix */}
            <Card title="One-click fix" icon={<Wand2 size={13} className="text-out" />}>
              <p className="text-[12.5px] leading-relaxed text-ink-2">
                Writes launch options that let the game see <span className="text-ink">only</span> the virtual pad (works with Steam Input on or off), sets
                Steam Input for {r.game} to <span className="text-ink">Disabled</span>, and keeps a backup of each <span className="num">localconfig.vdf</span>.
                Steam rewrites that file on exit, so it must be closed while we write.
              </p>
              {!r.supported ? (
                <p className="text-[12px] text-ink-3">Steam/Proton integration is Linux-only.</p>
              ) : !r.can_apply ? (
                <p className="text-[12px] text-rl">No Steam installation was found. Use the launch options below with your launcher.</p>
              ) : (
                <div className="flex flex-wrap items-center gap-2">
                  {!steamRunning ? (
                    <Button variant="solid" disabled={studio.gameSetupBusy || !!r.game_running} onClick={() => void apply(false)}>
                      {studio.gameSetupBusy ? <Loader2 size={13} className="animate-spin" /> : <Wand2 size={13} />} Apply to Steam
                    </Button>
                  ) : confirmRestart ? (
                    <>
                      <span className="text-[12px] text-rl">Steam will exit (downloads pause), then restart.</span>
                      <Button variant="solid" disabled={studio.gameSetupBusy} onClick={() => void apply(true)}>
                        {studio.gameSetupBusy ? <Loader2 size={13} className="animate-spin" /> : <RotateCcw size={13} />} Exit Steam & apply
                      </Button>
                      <Button variant="ghost" onClick={() => setConfirmRestart(false)}>
                        Cancel
                      </Button>
                    </>
                  ) : (
                    <Button variant="solid" disabled={studio.gameSetupBusy || !!r.game_running} onClick={() => setConfirmRestart(true)}>
                      <RotateCcw size={13} /> Restart Steam & apply
                    </Button>
                  )}
                  {r.game_running && <span className="text-[11.5px] text-ink-3">Close {r.game} first.</span>}
                  {steamRunning && !confirmRestart && !r.game_running && <span className="text-[11.5px] text-ink-3">Steam is running.</span>}
                </div>
              )}
              <div>
                <div className="label mb-1.5">Or paste manually · Steam → {r.game} → Properties → Launch options</div>
                <CopyBlock text={r.launch_options} wrap />
                <p className="mt-1.5 text-[11px] text-ink-3">
                  Then Properties → Controller → <span className="text-ink-2">Disable Steam Input</span>. Keep any options you already had after the variables
                  (e.g. <span className="num">… gamemoderun %command%</span>).
                </p>
              </div>
            </Card>

            {/* Checks */}
            <Card title="Checks" icon={<ShieldCheck size={13} className="text-ink-3" />}>
              <ul className="space-y-2">
                {r.checks.map((c, i) => {
                  const { icon: Icon, color } = LEVEL_STYLE[c.level];
                  return (
                    <li key={i} className="flex gap-2.5">
                      <Icon size={15} className={cx('mt-0.5 shrink-0', color)} />
                      <div className="min-w-0">
                        <div className="text-[12.5px] font-medium text-ink">{c.title}</div>
                        {c.detail && <div className={cx('mt-0.5 break-words text-ink-3', c.detail.includes('%command%') ? 'num text-[10.5px]' : 'text-[11.5px] leading-relaxed')}>{c.detail}</div>}
                      </div>
                    </li>
                  );
                })}
              </ul>
            </Card>
          </div>

          <div className="space-y-4">
            {/* Steam accounts */}
            <Card title="Steam accounts" icon={<Gamepad2 size={13} className="text-ink-3" />} right={r.steam && <span className="num text-[10.5px] text-ink-3">{steamRunning ? 'Steam running' : 'Steam closed'}</span>}>
              {accounts.length === 0 ? (
                <p className="text-[12px] text-ink-3">{r.steam ? `No account has launched ${r.game} yet.` : 'Steam not found.'}</p>
              ) : (
                <div className="space-y-2">
                  {accounts.map((a) => (
                    <div key={a.account_id} className="rounded-md border border-line bg-panel-2 p-2.5">
                      <div className="flex items-center gap-2">
                        <span className="num text-[12px] text-ink">#{a.account_id}</span>
                        {a.last_played && <span className="text-[10.5px] text-ink-3">played {new Date(a.last_played * 1000).toLocaleDateString()}</span>}
                      </div>
                      <div className="mt-1.5 grid grid-cols-2 gap-x-3 gap-y-1 text-[11.5px]">
                        <span className="text-ink-3">Hide-duplicates options</span>
                        <span className={a.launch_options_ok ? 'text-out' : 'text-dodge'}>{a.launch_options_ok ? 'set' : 'missing'}</span>
                        <span className="text-ink-3">Steam Input</span>
                        <span className={a.steam_input === 0 ? 'text-out' : 'text-rl'}>{a.steam_input_label}</span>
                      </div>
                      {a.launch_options && <div className="num mt-1.5 truncate text-[10.5px] text-ink-3" title={a.launch_options}>{a.launch_options}</div>}
                    </div>
                  ))}
                </div>
              )}
            </Card>

            {/* Match in-game settings */}
            <Card title="Match these in-game" icon={<MonitorPlay size={13} className="text-rl" />}>
              <p className="text-[11.5px] text-ink-3">
                {r.game} → Settings → Controls. The studio's simulator and the presets assume these values for “{studio.profile.name}”.
              </p>
              <div className="grid grid-cols-2 gap-2">
                {[
                  ['Controller deadzone', rl.controller_deadzone.toFixed(2)],
                  ['Dodge deadzone', rl.dodge_deadzone.toFixed(2)],
                  ['Steering sensitivity', rl.steering_sensitivity.toFixed(2)],
                  ['Aerial sensitivity', rl.aerial_sensitivity.toFixed(2)],
                ].map(([k, v]) => (
                  <div key={k} className="rounded-md border border-line bg-panel-2 px-2.5 py-1.5">
                    <div className="label !text-[9px]">{k}</div>
                    <div className="num text-[13px] text-ink">{v}</div>
                  </div>
                ))}
              </div>
            </Card>

            {/* Why */}
            <Card title="Why this happens" icon={<Info size={13} className="text-raw" />}>
              <ul className="list-disc space-y-1.5 pl-4 text-[11.5px] leading-relaxed text-ink-2">
                <li>
                  Exclusive grab (<span className="num">EVIOCGRAB</span>) hides only the evdev node. Proton also opens PlayStation pads through{' '}
                  <span className="num">/dev/hidraw</span>, so the raw pad reappears as a second controller.
                </li>
                <li>With Steam Input on, Steam adds its own virtual pad built from the raw controller, and the per-game “Disable Steam Input” toggle can end up back on “Use default settings”.</li>
                <li>
                  The launch options use <span className="num">SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT</span>, which Proton's winebus and SDL honour, so the game enumerates only{' '}
                  <span className="num">045e:028e</span> and it is always player 1.
                </li>
              </ul>
            </Card>
          </div>
        </div>
      )}
    </div>
  );
}
