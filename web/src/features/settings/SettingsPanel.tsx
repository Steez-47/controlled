// App settings: how Controlled starts, and turning Steam Input off.

import { AlertTriangle, CheckCircle2, Clock, Loader2, Music, Power, RotateCcw, ShieldCheck } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import { daemon, type SettingsChange, type SettingsView, type SteamInputReport } from '../../api/daemonClient';
import { Button, cx, Kbd, Toggle } from '../../components/ui';
import type { Studio } from '../../hooks/useControllerStudio';
import { ClosePreference } from '../../components/TitleBar';
import { ApplicationRoutes } from './ApplicationRoutes';
import { Card } from '../game-setup/GameSetupPanel';

const errorText = (e: unknown) => {
  const message = e instanceof Error ? e.message : String(e);
  try {
    return (JSON.parse(message) as { error?: string }).error ?? message;
  } catch {
    return message;
  }
};

export type SteamNote = { tone: 'ok' | 'pending' | 'error'; text: string };

/** What the user still has to do, if anything, for the Steam Input setting. */
export function steamNotes(enabled: boolean, r: SteamInputReport): SteamNote[] {
  if (!r.steam_found) return [{ tone: 'pending', text: 'No Steam installation found.' }];
  const notes: SteamNote[] = r.errors.map((text) => ({ tone: 'error', text }));
  if (enabled) {
    const hooked = r.proton.filter((p) => p.installed).length;
    notes.push(
      r.proton.length === 0
        ? { tone: 'pending', text: 'No Proton install found yet.' }
        : hooked === r.proton.length
          ? { tone: 'ok', text: `Proton games see only the virtual pad (${r.proton.map((p) => p.name).join(', ')}).` }
          : { tone: 'error', text: `Controller hook missing in ${r.proton.length - hooked} Proton install(s).` },
    );
    for (const g of r.running_games) {
      notes.push(
        g.physical_nodes.length
          ? { tone: 'error', text: `${g.name} still has your physical controller open. Quit it and launch it again.` }
          : { tone: 'ok', text: `${g.name} is running and does not touch your physical controller.` },
      );
    }
  }
  if (r.pending > 0) {
    notes.push({
      tone: 'pending',
      text: `${r.pending} per-game Steam Input setting(s) will be ${enabled ? 'switched off' : 'restored'} ${r.steam_running ? 'when Steam next closes' : 'in a few seconds'}.`,
    });
  } else if (enabled) {
    notes.push({ tone: 'ok', text: 'Steam Input is disabled for every game.' });
  }
  return notes;
}

const NOTE_STYLE = {
  ok: { icon: CheckCircle2, color: 'text-out' },
  pending: { icon: Clock, color: 'text-rl' },
  error: { icon: AlertTriangle, color: 'text-dodge' },
} as const;

export function SettingsPanel({ studio }: { studio: Studio }) {
  const [view, setView] = useState<SettingsView | null>(null);
  const [busy, setBusy] = useState(false);
  const [confirmRestart, setConfirmRestart] = useState(false);
  const { connected, notify } = studio;

  const refresh = useCallback(async () => {
    try {
      setView(await daemon.getSettings());
    } catch (e) {
      console.warn('settings refresh failed', e);
    }
  }, []);

  useEffect(() => {
    if (!connected) return;
    void refresh();
    const t = window.setInterval(() => void refresh(), 4000);
    return () => window.clearInterval(t);
  }, [connected, refresh]);

  const run = async (request: () => Promise<SettingsView>, done?: string) => {
    setBusy(true);
    try {
      setView(await request());
      if (done) notify(done, 'success');
    } catch (e) {
      notify(errorText(e), 'error');
      void refresh();
    } finally {
      setBusy(false);
    }
  };
  const change = (c: SettingsChange) => void run(() => daemon.updateSettings(c));

  if (!connected || !view) {
    return (
      <div className="mx-auto flex max-w-3xl items-center gap-2 rounded-lg border border-line bg-panel p-6 text-[13px] text-ink-2">
        {connected || studio.connection === 'connecting' ? (
          <>
            <Loader2 size={15} className="animate-spin text-ink-3" /> Loading settings…
          </>
        ) : (
          'Settings need the daemon. Start Controlled and this page fills in.'
        )}
      </div>
    );
  }

  const steam = view.steam;
  const canRestart = view.disable_steam_input && steam.steam_running && steam.pending > 0 && !steam.flatpak;
  const gameRunning = steam.running_games[0]?.name;

  return (
    <div className="mx-auto max-w-3xl space-y-4">
      <Card title="Startup and window" icon={<Power size={13} className="text-out" />}>
        <div>
          <Toggle
            label="Start Controlled when I log in"
            checked={view.launch_at_login}
            disabled={busy || !view.autostart_supported}
            onChange={(v) => change({ launch_at_login: v })}
          />
          <p className="text-[11.5px] text-ink-3">Adds an entry to your desktop’s autostart list.</p>
        </div>
        <div>
          <Toggle
            label={window.controlledDesktop ? "Start quietly at login" : "Open quietly in the background"}
            checked={view.start_in_background}
            disabled={busy}
            onChange={(v) => change({ start_in_background: v })}
          />
          <p className="text-[11.5px] text-ink-3">Keep the studio hidden at startup. Click the app icon to open it.</p>
        </div>
        {window.controlledDesktop && <ClosePreference />}
      </Card>

      {view.routes && <ApplicationRoutes routes={view.routes} profiles={studio.profiles} busy={busy} save={(routes) => change({ routes })} />}

      <Card title="Steam Input" icon={<ShieldCheck size={13} className="text-out" />}>
        <div>
          <Toggle label="Turn off Steam Input in games" checked={view.disable_steam_input} disabled={busy} onChange={(v) => change({ disable_steam_input: v })} />
          <p className="text-[11.5px] leading-relaxed text-ink-3">
            Disables Steam Input for every game and hides your physical controller from Proton while Controlled is running, so each press arrives once.
          </p>
        </div>
        <ul className="space-y-1.5" aria-live="polite">
          {steamNotes(view.disable_steam_input, steam).map((n) => {
            const { icon: Icon, color } = NOTE_STYLE[n.tone];
            return (
              <li key={n.text} className="flex gap-2 text-[12px] text-ink-2">
                <Icon size={14} className={cx('mt-0.5 shrink-0', color)} />
                <span className="min-w-0 break-words">{n.text}</span>
              </li>
            );
          })}
        </ul>
        {canRestart && (
          <div className="flex flex-wrap items-center gap-2">
            {confirmRestart ? (
              <>
                <span className="text-[12px] text-rl">Steam will exit (downloads pause), then restart.</span>
                <Button
                  variant="solid"
                  disabled={busy}
                  onClick={() => {
                    setConfirmRestart(false);
                    void run(daemon.restartSteamForInput, 'Steam Input settings written; Steam is restarting');
                  }}
                >
                  <RotateCcw size={13} /> Restart now
                </Button>
                <Button variant="ghost" onClick={() => setConfirmRestart(false)}>
                  Cancel
                </Button>
              </>
            ) : (
              <>
                <Button variant="outline" disabled={busy || !!gameRunning} onClick={() => setConfirmRestart(true)}>
                  {busy ? <Loader2 size={13} className="animate-spin" /> : <RotateCcw size={13} />} Restart Steam to apply now
                </Button>
                {gameRunning && <span className="text-[11.5px] text-ink-3">Close {gameRunning} first.</span>}
              </>
            )}
          </div>
        )}
        {steam.games.length > 0 && (
          <div className="grid grid-cols-1 gap-x-4 gap-y-1 border-t border-line pt-3 text-[11.5px] sm:grid-cols-2">
            {steam.games.map((g) => (
              <div key={g.app_id} className="flex items-baseline justify-between gap-2">
                <span className="truncate text-ink-2">{g.name}</span>
                <span className={g.steam_input_off ? 'text-out' : 'text-ink-3'}>{g.steam_input_off ? 'Steam Input off' : 'Steam Input on'}</span>
              </div>
            ))}
          </div>
        )}
      </Card>

      <Card title="Media controls" icon={<Music size={13} className="text-raw" />}>
        <p className="text-[12px] leading-relaxed text-ink-2">
          Steam’s PS-button shortcuts keep working. Hold <Kbd>PS</Kbd> and push the left stick up or down for volume, left or right to change track, or click it to
          play and pause.
        </p>
        <p className="text-[11.5px] leading-relaxed text-ink-3">
          While Steam Input is turned off here, games get no stick or button input as long as <Kbd>PS</Kbd> is held, so shortcuts run once and never steer your car.
          Triggers keep working.
        </p>
      </Card>
    </div>
  );
}
