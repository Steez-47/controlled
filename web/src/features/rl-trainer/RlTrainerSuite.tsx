// Stick diagnostics suite: 360° circularity & drift calibration lab + polling scope.

import { Activity, Orbit } from 'lucide-react';
import { useState, type JSX, type ReactNode } from 'react';
import { cx } from '../../components/ui';
import { CircularityLab } from './CircularityLab';
import { PollingScope } from './PollingScope';
import { detectHzTier } from './stats';
import type { RlTrainerSuiteProps } from './types';

type Tab = 'circularity' | 'polling';

const TABS: { id: Tab; label: string; icon: ReactNode; blurb: string }[] = [
  { id: 'circularity', label: 'Circularity & Drift Lab', icon: <Orbit size={14} />, blurb: '360° physical reach, resting drift & auto-calibration' },
  { id: 'polling', label: 'Polling & Latency Scope', icon: <Activity size={14} />, blurb: 'Controller polling Hz tier & processing latency' },
];

function MiniBar({ label, value, color }: { label: string; value: number; color: string }) {
  const v = Math.max(0, Math.min(1, value));
  return (
    <div className="flex items-center gap-1.5" title={`${label} ${(v * 100).toFixed(0)}%`}>
      <span className="text-[10px] text-ink-3">{label}</span>
      <span className="relative h-[6px] w-[46px] overflow-hidden rounded-full bg-panel-3">
        <span className="absolute inset-y-0 left-0 rounded-full" style={{ width: `${v * 100}%`, background: color }} />
      </span>
    </div>
  );
}

export function RlTrainerSuite(props: RlTrainerSuiteProps): JSX.Element {
  const { profile, liveLeftRaw, liveLeftOutput, liveRightRaw, liveTriggers, pollRateHz, latencyUs, onApplyCalibration } = props;
  const [tab, setTab] = useState<Tab>('circularity');
  const tier = detectHzTier(pollRateHz);
  const v = (p: { x: number; y: number }) => `${p.x >= 0 ? ' ' : ''}${p.x.toFixed(2)}, ${p.y >= 0 ? ' ' : ''}${p.y.toFixed(2)}`;

  return (
    <div className="flex min-h-0 flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        <nav className="flex flex-wrap gap-1 rounded-lg border border-line bg-panel p-1" role="tablist" aria-label="Stick diagnostics">
          {TABS.map((t) => {
            const active = t.id === tab;
            return (
              <button
                key={t.id}
                type="button"
                role="tab"
                aria-selected={active}
                title={t.blurb}
                onClick={() => setTab(t.id)}
                className={cx(
                  'flex items-center gap-1.5 rounded-md px-3 py-1.5 text-[12px] font-medium transition-colors',
                  active ? 'bg-panel-3 text-ink shadow-[inset_0_-2px_0_var(--color-out)]' : 'text-ink-2 hover:bg-panel-2 hover:text-ink',
                )}
              >
                <span className={active ? 'text-out' : 'text-ink-3'}>{t.icon}</span>
                {t.label}
              </button>
            );
          })}
        </nav>
        <div className="num ml-auto flex flex-wrap items-center gap-x-3 gap-y-1 rounded-lg border border-line bg-panel px-3 py-1.5 text-[11px]">
          <span className="text-ink-3">
            L <span className="text-raw">{v(liveLeftRaw)}</span> → <span className="text-out">{v(liveLeftOutput)}</span>
          </span>
          <span className="text-ink-3">
            R <span className="text-raw">{v(liveRightRaw)}</span>
          </span>
          <MiniBar label="L2" value={liveTriggers.left} color="var(--color-ring)" />
          <MiniBar label="R2" value={liveTriggers.right} color="var(--color-rl)" />
          <span className={tier ? 'text-raw' : 'text-ink-3'}>{tier ? `${tier} Hz` : 'no input'}</span>
        </div>
      </div>

      <div role="tabpanel">
        {tab === 'circularity' && <CircularityLab profile={profile} liveLeftRaw={liveLeftRaw} onApplyCalibration={onApplyCalibration} />}
        {tab === 'polling' && <PollingScope pollRateHz={pollRateHz} latencyUs={latencyUs} />}
      </div>
    </div>
  );
}
