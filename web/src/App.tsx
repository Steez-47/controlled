import { AlertCircle, AlertTriangle, CheckCircle2, Info } from 'lucide-react';
import { useEffect, useState } from 'react';
import { ControlPanel, type TabId } from './components/ControlPanel';
import { DriverDrawer } from './components/DriverDrawer';
import { Header, Sidebar, type WorkspaceMode } from './components/Header';
import { StickVisualizer, type ViewMode } from './components/StickVisualizer';
import { cx } from './components/ui';
import { VdfModal } from './components/VdfModal';
import { DriftPanel } from './features/drift/DriftPanel';
import { GameSetupPanel, gameSetupVerdict } from './features/game-setup/GameSetupPanel';
import { ProPresetsAndCompare } from './features/pro-presets';
import { RlTrainerSuite } from './features/rl-trainer';
import { SettingsPanel } from './features/settings/SettingsPanel';
import { useControllerStudio, type StickId } from './hooks/useControllerStudio';
import type { Profile } from './math/types';

import { NightlySettings, useNightly } from './features/settings/Nightly';

export default function App() {
  const studio = useControllerStudio();
  // Deep-linkable initial UI state: ?mode=studio|drift|diagnostics|presets|setup|settings&view=left|right|both&tab=deadzones|curves|calibration|triggers
  const params = new URLSearchParams(window.location.search);
  const initialMode = (['studio', 'drift', 'diagnostics', 'presets', 'setup', 'settings'] as const).find((m) => m === params.get('mode')) ?? 'studio';
  const initialView = (['left', 'right', 'both'] as const).find((v) => v === params.get('view')) ?? 'left';
  const initialTab = (['deadzones', 'curves', 'calibration', 'triggers'] as const).find((t) => t === params.get('tab')) ?? 'deadzones';
  const [mode, setMode] = useState<WorkspaceMode>(initialMode);
  const [view, setView] = useState<ViewMode>(initialView);
  const [focus, setFocus] = useState<StickId>(initialView === 'right' ? 'right' : 'left');
  const [tab, setTab] = useState<TabId>(initialTab);
  const [driverOpen, setDriverOpen] = useState(false);
  const [vdfOpen, setVdfOpen] = useState(false);

  const changeView = (v: ViewMode) => {
    setView(v);
    if (v !== 'both') setFocus(v);
  };
  const changeFocus = (s: StickId) => {
    setFocus(s);
    if (view !== 'both') setView(s);
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
        e.preventDefault();
        void studio.saveProfile();
        return;
      }
      const t = e.target as HTMLElement | null;
      if (t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.tagName === 'SELECT' || t.isContentEditable)) return;
      if (mode === 'studio') {
        if (e.key === '1') changeView('left');
        if (e.key === '2') changeView('right');
        if (e.key === '3') changeView('both');
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  });

  const applyPreset = (preset: Profile) => {
    studio.updateProfile((draft) => {
      draft.left_stick = structuredClone(preset.left_stick);
      draft.right_stick = structuredClone(preset.right_stick);
      draft.left_trigger = structuredClone(preset.left_trigger);
      draft.right_trigger = structuredClone(preset.right_trigger);
    });
    studio.notify(`Applied "${preset.name}" to active profile (press Save to persist)`, 'success');
  };

  const verdict = gameSetupVerdict(studio.gameSetup);
  const setupDot =
    studio.connected && studio.gameSetup
      ? verdict.tone === 'ok'
        ? 'var(--color-out)'
        : verdict.tone === 'error'
          ? 'var(--color-dodge)'
          : 'var(--color-rl)'
      : null;
  const gameDuplicate = !!studio.gameSetup?.game_running && verdict.tone === 'error';

  const frame = studio.snapshot.frame;
  const nightly = useNightly();

  return (
    <div className="shell">
      <Sidebar
        studio={studio}
        mode={mode}
        onMode={setMode}
        onDriver={() => setDriverOpen(true)}
        setupDot={setupDot}
        focus={focus}
        updateReady={!!nightly.ready}
      />
      <div className="workspace">
        <Header studio={studio} mode={mode} onOpenVdf={() => setVdfOpen(true)} />
        {gameDuplicate && mode !== 'setup' && (
          <div className="flex shrink-0 items-center gap-2 border-b border-dodge/40 bg-dodge/10 px-4 py-1.5 text-[12px] text-dodge" role="alert">
            <AlertTriangle size={14} className="shrink-0" />
            <span className="min-w-0 flex-1 truncate">{verdict.title}: Start/Options on the raw pad opens a split-screen player.</span>
            <button
              type="button"
              onClick={() => setMode('setup')}
              className="rounded border border-dodge/50 px-2 py-0.5 font-medium hover:bg-dodge/15"
            >
              Fix it
            </button>
          </div>
        )}

        {mode === 'studio' && (
          <main className="studio">
            <StickVisualizer studio={studio} view={view} onView={changeView} focus={focus} onFocus={changeFocus} />
            <aside className="inspector surface">
              <ControlPanel studio={studio} stick={focus} onStick={changeFocus} tab={tab} onTab={setTab} />
            </aside>
          </main>
        )}

        {mode === 'drift' && (
          <main className="scroll-thin subpage" key={mode}>
            <DriftPanel studio={studio} />
          </main>
        )}

        {mode === 'diagnostics' && (
          <main className="scroll-thin subpage" key={mode}>
            <RlTrainerSuite
              profile={studio.profile}
              liveLeftRaw={frame.left_stick.raw}
              liveLeftOutput={frame.left_stick.output}
              liveRightRaw={frame.right_stick.raw}
              liveTriggers={{ left: frame.left_trigger.raw, right: frame.right_trigger.raw }}
              pollRateHz={frame.poll_rate_hz > 0 ? frame.poll_rate_hz : studio.snapshot.daemonFps}
              latencyUs={frame.latency_us}
              onApplyCalibration={(cal, suggestedInnerDz, suggestedOuterDz) => {
                studio.updateStick('left', (s) => {
                  s.calibration = { ...cal };
                  if (suggestedInnerDz !== undefined) s.inner_deadzone = suggestedInnerDz;
                  if (suggestedOuterDz !== undefined) s.outer_deadzone = suggestedOuterDz;
                });
                studio.notify('Applied optimal stick calibration & deadzone to Left Stick', 'success');
              }}
              onApplyStickPatch={(patch) => {
                studio.updateStick('left', patch);
                studio.notify('Applied calibration recommendation to Left Stick', 'success');
              }}
            />
          </main>
        )}

        {mode === 'presets' && (
          <main className="scroll-thin subpage" key={mode}>
            <ProPresetsAndCompare
              activeProfile={studio.profile}
              liveLeftRaw={frame.left_stick.raw}
              onApplyProfile={applyPreset}
              onCloneToLibrary={(cloned) => {
                studio.importProfile(cloned);
                studio.notify(`Cloned "${cloned.name}" into your profile library`, 'success');
              }}
            />
          </main>
        )}

        {mode === 'setup' && (
          <main className="scroll-thin subpage" key={mode}>
            <GameSetupPanel studio={studio} />
          </main>
        )}

        {mode === 'settings' && (
          <main className="scroll-thin subpage" key={mode}>
            <NightlySettings nightly={nightly} />
            <SettingsPanel studio={studio} />
          </main>
        )}
      </div>
      <DriverDrawer
        studio={studio}
        open={driverOpen}
        onClose={() => setDriverOpen(false)}
        onOpenSetup={() => {
          setDriverOpen(false);
          setMode('setup');
        }}
      />
      <VdfModal studio={studio} open={vdfOpen} onClose={() => setVdfOpen(false)} />

      <div className="pointer-events-none fixed right-4 bottom-4 z-[60] flex flex-col items-end gap-2" aria-live="polite">
        {studio.toasts.map((t) => (
          <div
            key={t.id}
            className={cx(
              'slide-in pointer-events-auto flex max-w-[380px] items-start gap-2 rounded-md border bg-panel-2 px-3 py-2 text-[12px] shadow-xl shadow-black/50',
              t.kind === 'error' ? 'border-dodge/50 text-dodge' : t.kind === 'success' ? 'border-out/40 text-ink' : 'border-line-2 text-ink',
            )}
          >
            {t.kind === 'error' ? (
              <AlertCircle size={14} className="mt-px shrink-0" />
            ) : t.kind === 'success' ? (
              <CheckCircle2 size={14} className="mt-px shrink-0 text-out" />
            ) : (
              <Info size={14} className="mt-px shrink-0 text-raw" />
            )}
            {t.text}
          </div>
        ))}
      </div>
    </div>
  );
}
