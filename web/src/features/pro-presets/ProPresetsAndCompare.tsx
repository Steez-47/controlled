// Track E: Pro preset library + A/B comparator + sensitivity heatmap.

import { Activity, GitCompare, Library } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState, type JSX, type ReactNode } from 'react';
import type { Profile, Vec2 } from '../../math/types';
import { PresetLibrary } from './PresetLibrary';
import { ProfileComparator, type InputMode } from './ProfileComparator';
import { SensitivityHeatmap } from './SensitivityHeatmap';
import { findProPreset, PRO_PRESETS, presetCopy, presetProfile, type ProPreset } from './proPresetLibrary';

export interface ProPresetsAndCompareProps {
  activeProfile: Profile;
  liveLeftRaw: Vec2;
  onApplyProfile: (profile: Profile) => void;
  onCloneToLibrary: (profile: Profile) => void;
}

const DEFAULT_COMPARE_ID = 'preset-fg-squircle';
const TRAIL_LEN = 36;

function Panel({ icon, title, right, children, className }: { icon: ReactNode; title: string; right?: ReactNode; children: ReactNode; className?: string }) {
  return (
    <section className={`rounded-xl border border-line bg-panel ${className ?? ''}`}>
      <header className="flex items-center justify-between gap-2 border-b border-line px-4 py-2.5">
        <div className="flex items-center gap-2">
          <span className="text-ink-2">{icon}</span>
          <h3 className="label">{title}</h3>
        </div>
        {right}
      </header>
      <div className="p-4">{children}</div>
    </section>
  );
}

export function ProPresetsAndCompare({ activeProfile, liveLeftRaw, onApplyProfile, onCloneToLibrary }: ProPresetsAndCompareProps): JSX.Element {
  const [compareId, setCompareId] = useState(DEFAULT_COMPARE_ID);
  const [mode, setMode] = useState<InputMode>('live');
  const [probe, setProbe] = useState<Vec2>({ x: 0.6, y: 0.6 });
  const [sweep, setSweep] = useState<Vec2>({ x: 0, y: 0 });
  const comparatorRef = useRef<HTMLDivElement>(null);
  const trailRef = useRef<Vec2[]>([]);

  const compare = findProPreset(compareId) ?? PRO_PRESETS[0];
  const profileB = compare.profile;

  // Animated 360° sweep demo
  useEffect(() => {
    if (mode !== 'sweep' || typeof requestAnimationFrame === 'undefined') return;
    let raf = 0;
    const t0 = performance.now();
    const tick = (now: number) => {
      const t = (now - t0) / 1000;
      const ang = t * 1.25;
      const r = 0.62 + 0.38 * Math.abs(Math.sin(t * 0.45));
      setSweep({ x: r * Math.cos(ang), y: r * Math.sin(ang) });
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [mode]);

  const raw = mode === 'live' ? liveLeftRaw : mode === 'drag' ? probe : sweep;

  // Shared raw-input trail (each pane maps it through its own transform).
  const trail = useMemo(() => {
    const t = trailRef.current;
    const last = t[t.length - 1];
    if (!last || Math.abs(last.x - raw.x) > 1e-4 || Math.abs(last.y - raw.y) > 1e-4) {
      t.push({ x: raw.x, y: raw.y });
      if (t.length > TRAIL_LEN) t.splice(0, t.length - TRAIL_LEN);
    }
    return t.slice();
  }, [raw.x, raw.y]);

  const onDrag = useCallback((p: Vec2) => {
    setMode('drag');
    setProbe(p);
  }, []);

  const onCompare = useCallback((p: ProPreset) => {
    setCompareId(p.id);
    comparatorRef.current?.scrollIntoView?.({ behavior: 'smooth', block: 'start' });
  }, []);
  const onApply = useCallback((p: ProPreset) => onApplyProfile(presetProfile(p)), [onApplyProfile]);
  const onSaveCopy = useCallback((p: ProPreset) => onCloneToLibrary(presetCopy(p)), [onCloneToLibrary]);

  return (
    <div className="grid grid-cols-1 gap-4 p-4 xl:grid-cols-[400px_minmax(0,1fr)]">
      <Panel
        icon={<Library size={14} />}
        title="Deadzone preset library"
        className="flex flex-col xl:sticky xl:top-4 xl:max-h-[calc(100vh-2rem)] [&>div]:flex [&>div]:min-h-0 [&>div]:flex-1 [&>div]:flex-col"
      >
        <PresetLibrary
          presets={PRO_PRESETS}
          compareId={compare.id}
          activeId={activeProfile.id}
          onCompare={onCompare}
          onApply={onApply}
          onSaveCopy={onSaveCopy}
        />
      </Panel>

      <div className="flex min-w-0 flex-col gap-4">
        <div ref={comparatorRef} className="scroll-mt-4">
          <Panel
            icon={<GitCompare size={14} />}
            title="A/B profile comparator"
            right={
              <span className="truncate text-[11px] text-ink-3">
                <span className="text-out">{activeProfile.name}</span> vs <span className="text-ring">{profileB.name}</span>
              </span>
            }
          >
            <ProfileComparator a={activeProfile} b={profileB} raw={raw} trail={trail} inputMode={mode} onInputModeChange={setMode} onDrag={onDrag} />
          </Panel>
        </div>

        <Panel icon={<Activity size={14} />} title="Sensitivity & Jacobian gain heatmap">
          <SensitivityHeatmap a={activeProfile} b={profileB} raw={raw} />
        </Panel>
      </div>
    </div>
  );
}
