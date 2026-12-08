// Stick drift mitigation: pick a strength per stick, or measure and auto-tune.

import { Activity, Crosshair, Loader2, Wand2 } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { daemon, type AntiDrift, type AntiDriftStick, type DriftLevel, type DriftMeasurement } from '../../api/daemonClient';
import { Button, pct, Segmented, Slider, Toggle } from '../../components/ui';
import type { StickId, Studio } from '../../hooks/useControllerStudio';
import { Card } from '../game-setup/GameSetupPanel';

const TEST_SECONDS = 8;
/** Half-width of the zoomed rest-area view, in stick units. */
const ZOOM = 0.4;

const LEVELS: { value: DriftLevel; label: string; hint: string }[] = [
  { value: 'off', label: 'Off', hint: 'Raw stick, no filtering' },
  { value: 'light', label: 'Light', hint: 'Re-centring and gentle jitter smoothing' },
  { value: 'medium', label: 'Medium', hint: 'Adds spike removal and a 10% rest lock' },
  { value: 'strong', label: 'Strong', hint: 'Heavier smoothing and a 16% rest lock' },
  { value: 'maximum', label: 'Max', hint: 'Everything turned up, 24% rest lock' },
  { value: 'custom', label: 'Custom', hint: 'Your own values, or the drift test result' },
];

const SUMMARY: Record<DriftLevel, string> = {
  off: 'The stick is passed through unchanged.',
  light: 'For a small steady offset. No added deadzone and no delay on real movements.',
  medium: 'A good first try. Small nudges under 10% are ignored while the stick is at rest.',
  strong: 'For obvious drift with jitter. Pushes under 16% from rest are ignored.',
  maximum: 'For a badly worn stick. You will feel it: pushes under 24% from rest do nothing, and flicks arrive about 12 ms later.',
  custom: 'Tuned by you or by the drift test.',
};

const errorText = (e: unknown) => {
  const message = e instanceof Error ? e.message : String(e);
  try {
    return (JSON.parse(message) as { error?: string }).error ?? message;
  } catch {
    return message;
  }
};

/** Zoomed view of the rest area: what the hardware reports against what the game gets. */
function RestScope({ studio, stick, config }: { studio: Studio; stick: StickId; config: AntiDriftStick }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const canvas = ref.current;
    const ctx = canvas?.getContext('2d');
    if (!canvas || !ctx) return;
    const css = getComputedStyle(canvas);
    const color = (name: string) => css.getPropertyValue(name).trim() || '#888';
    const trail: { x: number; y: number }[] = [];
    let raf = 0;
    const draw = () => {
      raf = requestAnimationFrame(draw);
      const frame = studio.liveRef.current.frame;
      const st = stick === 'left' ? frame.left_stick : frame.right_stick;
      const size = canvas.width;
      const at = (v: number) => size / 2 + (v / ZOOM) * (size / 2);
      trail.push(st.raw);
      if (trail.length > 180) trail.shift();
      ctx.clearRect(0, 0, size, size);
      ctx.strokeStyle = color('--color-line-2');
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(size / 2, 0);
      ctx.lineTo(size / 2, size);
      ctx.moveTo(0, size / 2);
      ctx.lineTo(size, size / 2);
      ctx.stroke();
      if (config.rest_radius > 0) {
        ctx.strokeStyle = color('--color-rl');
        ctx.setLineDash([4, 4]);
        ctx.beginPath();
        ctx.arc(size / 2, size / 2, (config.rest_radius / ZOOM) * (size / 2), 0, Math.PI * 2);
        ctx.stroke();
        ctx.setLineDash([]);
      }
      ctx.fillStyle = color('--color-raw');
      ctx.globalAlpha = 0.18;
      for (const p of trail) ctx.fillRect(at(p.x) - 1.5, at(-p.y) - 1.5, 3, 3);
      ctx.globalAlpha = 1;
      const dot = (x: number, y: number, c: string, r: number) => {
        ctx.fillStyle = c;
        ctx.beginPath();
        ctx.arc(at(Math.max(-ZOOM, Math.min(ZOOM, x))), at(Math.max(-ZOOM, Math.min(ZOOM, -y))), r, 0, Math.PI * 2);
        ctx.fill();
      };
      dot(st.raw.x, st.raw.y, color('--color-raw'), 5);
      dot(st.output.x, st.output.y, color('--color-out'), 7);
    };
    raf = requestAnimationFrame(draw);
    return () => cancelAnimationFrame(raf);
  }, [studio.liveRef, stick, config.rest_radius]);

  return <canvas ref={ref} width={320} height={320} className="mx-auto w-full max-w-[260px] rounded-md border border-line bg-obsidian" aria-label={`${stick} stick rest area`} />;
}

function StickCard({
  studio,
  stick,
  config,
  presets,
  onChange,
}: {
  studio: Studio;
  stick: StickId;
  config: AntiDriftStick;
  presets: AntiDriftStick[];
  onChange: (next: AntiDriftStick) => void;
}) {
  const frame = studio.snapshot.frame;
  const st = stick === 'left' ? frame.left_stick : frame.right_stick;
  const tune = (patch: Partial<AntiDriftStick>) => onChange({ ...config, ...patch, level: 'custom' });
  const pick = (level: DriftLevel) => {
    if (level === 'custom') return onChange({ ...config, level });
    const preset = presets.find((p) => p.level === level);
    if (preset) onChange({ ...preset });
  };
  const ms = (v: number) => `${v.toFixed(0)} ms`;
  const hasCenter = config.center_x !== 0 || config.center_y !== 0;

  return (
    <Card title={`${stick} stick`} icon={<Crosshair size={14} className="text-out" />}>
      <Segmented size="sm" value={config.level} onChange={pick} options={LEVELS} />
      <p className="min-h-[34px] text-[11.5px] text-ink-3">{SUMMARY[config.level]}</p>
      <RestScope studio={studio} stick={stick} config={config} />
      <div className="num flex justify-center gap-4 text-[11px]">
        <span className="text-raw">stick {pct(Math.hypot(st.raw.x, st.raw.y))}</span>
        <span className="text-out">game {pct(Math.hypot(st.output.x, st.output.y))}</span>
      </div>
      <details className="rounded-md border border-line bg-panel-2 px-3 py-2">
        <summary className="cursor-pointer text-[12px] text-ink-2">Fine tune</summary>
        <div className="mt-3 space-y-3">
          <Slider label="Rest lock radius" value={config.rest_radius} min={0} max={0.5} step={0.005} format={pct} onChange={(v) => tune({ rest_radius: v })} hint="Output stays centred until the stick passes this. Once moving, small inputs pass again." />
          <Slider label="Jitter smoothing" value={config.smoothing_ms} min={0} max={150} step={1} format={ms} onChange={(v) => tune({ smoothing_ms: v })} hint="Averages out small wiggles. Large movements are not delayed." />
          <Slider label="Jitter size" value={config.jitter_band} min={0} max={0.25} step={0.005} format={pct} onChange={(v) => tune({ jitter_band: v })} hint="Wiggles up to this size are smoothed." />
          <Slider label="Spike filter" value={config.spike_filter_ms} min={0} max={30} step={1} format={ms} onChange={(v) => tune({ spike_filter_ms: v })} hint="A sudden jump must last this long to count. Delays flicks by the same amount." />
          <Slider label="Hold steady" value={config.hold_threshold} min={0} max={0.08} step={0.001} format={pct} onChange={(v) => tune({ hold_threshold: v })} hint="Freezes the output until the stick moves more than this." />
          <Toggle label="Auto re-centre while still" checked={config.auto_center} onChange={(v) => tune({ auto_center: v })} hint="Learns the new rest position after 0.75 s without movement." />
          <Slider label="Re-centre limit" value={config.max_correction} min={0} max={0.35} step={0.005} format={pct} disabled={!config.auto_center} onChange={(v) => tune({ max_correction: v })} hint="A small push held perfectly still within this limit is treated as drift too." />
          {hasCenter && (
            <div className="flex items-center justify-between text-[11.5px] text-ink-3">
              <span className="num">
                Measured centre {pct(config.center_x)}, {pct(config.center_y)}
              </span>
              <Button variant="outline" onClick={() => tune({ center_x: 0, center_y: 0 })}>
                Clear
              </Button>
            </div>
          )}
        </div>
      </details>
    </Card>
  );
}

type TestResult = Record<StickId, DriftMeasurement | null>;

export function DriftPanel({ studio }: { studio: Studio }) {
  const [config, setConfig] = useState<AntiDrift | null>(null);
  const [presets, setPresets] = useState<AntiDriftStick[]>([]);
  const [secondsLeft, setSecondsLeft] = useState<number | null>(null);
  const [result, setResult] = useState<TestResult | null>(null);
  const saveTimer = useRef<number | undefined>(undefined);
  const unsaved = useRef<AntiDrift | null>(null);
  const { connected, notify } = studio;

  useEffect(() => {
    if (!connected) {
      setConfig(null);
      return;
    }
    daemon
      .getAntiDrift()
      .then((v) => {
        setConfig(v.config);
        setPresets(v.presets);
      })
      .catch((e) => notify(`Could not load drift settings: ${errorText(e)}`, 'error'));
  }, [connected, notify]);

  const flush = useCallback(() => {
    window.clearTimeout(saveTimer.current);
    const next = unsaved.current;
    unsaved.current = null;
    if (next) daemon.setAntiDrift(next).catch((e) => notify(`Could not save drift settings: ${errorText(e)}`, 'error'));
  }, [notify]);
  // Leaving the tab must not drop a change still waiting to be sent.
  useEffect(() => flush, [flush]);

  const change = (next: AntiDrift) => {
    setConfig(next);
    unsaved.current = next;
    window.clearTimeout(saveTimer.current);
    saveTimer.current = window.setTimeout(flush, 80);
  };

  const runTest = async () => {
    setResult(null);
    setSecondsLeft(TEST_SECONDS);
    const timer = window.setInterval(() => setSecondsLeft((s) => (s === null ? null : Math.max(0, s - 1))), 1000);
    try {
      setResult(await daemon.measureDrift(TEST_SECONDS));
    } catch (e) {
      notify(errorText(e), 'error');
    } finally {
      window.clearInterval(timer);
      setSecondsLeft(null);
    }
  };

  if (!config) {
    return <p className="text-[12px] text-ink-3">{connected ? 'Loading…' : 'Start the Controlled daemon to configure drift mitigation.'}</p>;
  }

  const sticks: StickId[] = ['left', 'right'];
  const applyResult = (r: TestResult) => {
    change({ left: r.left?.recommended ?? config.left, right: r.right?.recommended ?? config.right });
    notify('Applied the tuned drift fix', 'success');
  };

  return (
    <div className="mx-auto max-w-[980px] space-y-4">
      <Card title="Drift test" icon={<Activity size={14} className="text-out" />}>
        <p className="text-[12px] text-ink-2">
          Press start, flick both sticks around a few times letting them spring back, then take your thumbs off. The test takes {TEST_SECONDS} seconds and builds settings from how your sticks actually rest. Run it again whenever the drift gets worse.
        </p>
        <Button variant="solid" disabled={secondsLeft !== null} onClick={() => void runTest()}>
          {secondsLeft !== null ? <Loader2 size={13} className="animate-spin" /> : <Wand2 size={13} />}
          {secondsLeft !== null ? `Measuring… ${secondsLeft}s` : 'Start drift test'}
        </Button>
        {result && (
          <div className="space-y-2">
            {sticks.map((s) => {
              const m = result[s];
              return (
                <p key={s} className="num text-[12px] text-ink-2">
                  <span className="inline-block w-[46px] capitalize">{s}</span>
                  {m ? `off centre ${pct(m.offset)} · jitter ${pct(m.jitter)} · would need a ${pct(m.reach)} plain deadzone` : 'not enough time at rest, run it again'}
                </p>
              );
            })}
            {(result.left || result.right) && (
              <Button variant="outline" onClick={() => applyResult(result)}>
                Apply tuned fix
              </Button>
            )}
          </div>
        )}
      </Card>

      <div className="grid gap-4 md:grid-cols-2">
        {sticks.map((s) => (
          <StickCard key={s} studio={studio} stick={s} config={config[s]} presets={presets} onChange={(next) => change({ ...config, [s]: next })} />
        ))}
      </div>

      <p className="text-[11.5px] text-ink-3">
        Applies to every profile, only to what the game receives through the virtual controller. Blue is what your stick reports, green is what the game gets, the dashed ring is the rest lock. Software cannot repair a worn sensor: if drift gets past Max, the stick module needs replacing.
      </p>
    </div>
  );
}
