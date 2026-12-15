import { invoke } from '@tauri-apps/api/core';
import { Download, RefreshCw } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { Button, Toggle } from '../../components/ui';
import { Card } from '../game-setup/GameSetupPanel';

const key = 'controlled.updates';
export const day = 86_400_000;

export function nextCheck(last: number, now: number) {
  return last > now ? 0 : Math.max(0, last + day - now);
}

export function updatePreferences(storage: Pick<Storage, 'getItem'>) {
  // Previous versions had one switch for automatic nightlies.
  const legacy = storage.getItem('controlled.nightly') === 'on';
  return {
    automatic: (storage.getItem(key) ?? (legacy ? 'on' : 'off')) === 'on',
    nightly: (storage.getItem(key + '.channel') ?? (legacy ? 'nightly' : 'stable')) === 'nightly',
  };
}

export function useUpdates() {
  const supported = !!window.controlledDesktop?.updates;
  const [{ automatic, nightly }, setPreferences] = useState(() => updatePreferences(localStorage));
  const lastKey = key + (nightly ? '.nightly.last' : '.stable.last');
  const [last, setLast] = useState(() => Number(localStorage.getItem(lastKey)) || 0);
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
      setReady(await invoke<string | null>('install_update', { nightly }));
      const now = Date.now();
      setLast(now);
      localStorage.setItem(lastKey, String(now));
    } catch (e) {
      setError(String(e));
    } finally {
      running.current = false;
      setBusy(false);
    }
  }, [supported, ready, nightly, lastKey]);

  useEffect(() => {
    if (!supported || !automatic || busy || ready) return;
    const timer = window.setTimeout(check, error ? 3_600_000 : nextCheck(last, Date.now()));
    return () => window.clearTimeout(timer);
  }, [supported, automatic, busy, ready, last, check, error]);

  function toggle(on: boolean) {
    localStorage.setItem(key, on ? 'on' : 'off');
    setPreferences({ automatic: on, nightly });
    if (on) void check();
  }

  function setNightly(on: boolean) {
    localStorage.setItem(key + '.channel', on ? 'nightly' : 'stable');
    setPreferences({ automatic, nightly: on });
    setError('');
    setLast(0);
  }
  return { automatic, toggle, nightly, setNightly, last, ready, error, busy, check, supported };
}

export function UpdateSettings({ updates: u }: { updates: ReturnType<typeof useUpdates> }) {
  return (
    <div className="mx-auto mb-4 max-w-3xl">
      <Card title="Updates" icon={<Download size={15} className="text-out" />}>
        {u.supported && (
          <>
            <Toggle label="Automatically install updates" checked={u.automatic} onChange={u.toggle} disabled={u.busy} />
            <Toggle label="Use nightly builds" checked={u.nightly} onChange={u.setNightly} disabled={u.busy || !!u.ready} />
          </>
        )}
        <p className="text-xs leading-relaxed text-ink-2">
          {u.supported
            ? `Downloads signed ${u.nightly ? 'nightly builds' : 'stable releases'} from GitHub. Automatic updates check daily while Controlled is running. ${u.nightly ? 'Nightlies may be unstable. Switching back waits for a newer stable release.' : 'Updates take effect on the next launch.'}`
            : 'In-app updates are available in the Linux x86_64 AppImage.'}
        </p>
        <div className="flex items-center justify-between gap-3">
          <div className="text-xs text-ink-3" role="status">
            {window.controlledDesktop && <div>Controlled v{window.controlledDesktop.version}</div>}
            {u.busy ? (
              'Checking and installing any newer build…'
            ) : u.ready ? (
              <span className="text-out">v{u.ready} installed. Quit and reopen Controlled to use it.</span>
            ) : u.error ? (
              <span className="text-dodge">Update failed. {u.error}</span>
            ) : u.last > 0 && u.supported ? (
              'No newer build found on ' + new Date(u.last).toLocaleString()
            ) : null}
          </div>
          {u.supported && (
            <Button variant="outline" onClick={u.check} disabled={u.busy || !!u.ready}>
              <RefreshCw size={13} />
              Check &amp; install
            </Button>
          )}
        </div>
      </Card>
    </div>
  );
}
