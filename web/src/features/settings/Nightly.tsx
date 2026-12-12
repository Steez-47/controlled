import { invoke } from '@tauri-apps/api/core';
import { Moon, RefreshCw } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { Button, Toggle } from '../../components/ui';
import { Card } from '../game-setup/GameSetupPanel';

const key = 'controlled.nightly';
export const day = 86_400_000;

export function nextCheck(last: number, now: number) {
  return last > now ? 0 : Math.max(0, last + day - now);
}

export function useNightly() {
  const supported = !!window.controlledDesktop?.updates;
  const [enabled, setEnabled] = useState(() => supported && localStorage.getItem(key) === 'on');
  const [last, setLast] = useState(() => Number(localStorage.getItem(key + '.last')) || 0);
  const [ready, setReady] = useState<string | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const running = useRef(false);

  const check = useCallback(async () => {
    if (!supported || running.current || ready) return;
    running.current = true;
    setBusy(true);
    setError('');
    try {
      setReady(await invoke<string | null>('install_nightly'));
      const now = Date.now();
      setLast(now);
      localStorage.setItem(key + '.last', String(now));
    } catch (e) {
      setError(String(e));
    } finally {
      running.current = false;
      setBusy(false);
    }
  }, [supported, ready]);

  useEffect(() => {
    if (!enabled || busy || ready) return;
    const timer = window.setTimeout(check, error ? 3_600_000 : nextCheck(last, Date.now()));
    return () => window.clearTimeout(timer);
  }, [enabled, busy, ready, last, check, error]);

  function toggle(on: boolean) {
    localStorage.setItem(key, on ? 'on' : 'off');
    setEnabled(on);
    if (on) void check();
  }
  return { enabled, toggle, last, ready, error, busy, check, supported };
}

export function NightlySettings({ nightly: n }: { nightly: ReturnType<typeof useNightly> }) {
  return (
    <div className="mx-auto mb-4 max-w-3xl">
      <Card title="Nightly updates" icon={<Moon size={15} className="text-out" />}>
        <Toggle label="Automatically install nightly builds" checked={n.enabled} onChange={n.toggle} disabled={!n.supported || n.busy} />
        <p className="text-xs leading-relaxed text-ink-2">
          {n.supported
            ? 'Checks daily while Controlled is running. Private builds require GitHub CLI (gh) signed in to this repository. Preview builds may be unstable and take effect on next launch.'
            : 'Automatic updates are available in the Linux x86_64 AppImage.'}
        </p>
        <div className="flex items-center justify-between gap-3">
          <div className="text-xs text-ink-3" role="status">
            {window.controlledDesktop && <div>Controlled v{window.controlledDesktop.version}</div>}
            {n.busy ? (
              'Checking and installing any newer build…'
            ) : n.ready ? (
              <span className="text-out">v{n.ready} installed. Quit and reopen Controlled to use it.</span>
            ) : n.error ? (
              <span className="text-dodge">Update failed. {n.error}</span>
            ) : n.last > 0 && n.supported ? (
              'Last checked ' + new Date(n.last).toLocaleString()
            ) : null}
          </div>
          {n.supported && (
            <Button variant="outline" onClick={n.check} disabled={n.busy || !!n.ready}>
              <RefreshCw size={13} />
              Check &amp; install
            </Button>
          )}
        </div>
      </Card>
    </div>
  );
}
