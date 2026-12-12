// Tabbed customization panel — deadzones, curves & anti-deadzone, calibration, triggers.

import { CircleDot, Crosshair, Gauge, MousePointer2, RefreshCcw, Spline, Scan, Target, Copy } from 'lucide-react';
import { useEffect, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from 'react';
import { processStick } from '../math/deadzone';
import type {
  AntiDeadzoneShape,
  CurveMode,
  DeadzoneRescale,
  InnerShape,
  OuterRingBinding,
  OuterShape,
  ResponseCurve,
  SquareAlgorithm,
  StickConfig,
  TriggerConfig,
} from '../math/types';
import { OUTER_RING_BINDINGS } from '../math/types';
import { circularity } from '../hooks/circularity';
import type { StickId, Studio, TriggerId } from '../hooks/useControllerStudio';
import { CurveEditor, CurvePills, CurveThumb } from './CurveEditor';
import { Button, cx, pct, Section, Segmented, Select, Slider, Toggle } from './ui';

export type TabId = 'deadzones' | 'curves' | 'calibration' | 'triggers';

const TABS: { id: TabId; label: string; icon: ReactNode }[] = [
  { id: 'deadzones', label: 'Deadzones', icon: <Scan size={16} /> },
  { id: 'curves', label: 'Curves', icon: <Spline size={16} /> },
  { id: 'calibration', label: 'Calibration', icon: <Target size={16} /> },
  { id: 'triggers', label: 'Triggers', icon: <Gauge size={16} /> },
];

const INNER_OPTS: { value: InnerShape; label: string; hint: string }[] = [
  { value: 'none', label: 'None', hint: 'No inner deadzone; scale by 1/outer' },
  { value: 'circle', label: 'Circle', hint: 'Radial L2 — uniform distance in all directions' },
  { value: 'cross', label: 'Cross', hint: 'Axial — independent X & Y thresholds' },
  { value: 'square', label: 'Square', hint: 'Chebyshev L∞ — max(|x|, |y|)' },
  { value: 'diamond', label: 'Diamond', hint: 'Manhattan L1 — |x| + |y| ≤ inner' },
  { value: 'ellipse', label: 'Ellipse', hint: 'Radial ellipse with independent X & Y radii' },
  { value: 'superellipse', label: 'Superellipse', hint: 'Generalized Lp curve (star → diamond → circle → squircle → box)' },
  { value: 'hybrid', label: 'Hybrid', hint: 'Radial inner deadzone + cardinal axial snap band' },
];

const OUTER_OPTS: { value: OuterShape; label: string; hint: string }[] = [
  { value: 'circle', label: 'Circle', hint: 'True circular unit disk' },
  { value: 'square', label: 'Square', hint: 'Circle-to-square mapping for full (1, 1) corners' },
  { value: 'cross', label: 'Cross', hint: 'Independent per-axis clamping' },
  { value: 'diamond', label: 'Diamond', hint: 'Manhattan L1 boundary (|x| + |y| ≤ 1)' },
  { value: 'superellipse', label: 'Superellipse', hint: 'Tunable Lp outer gate (diamond → circle → squircle → box)' },
  { value: 'octagon', label: 'Octagon', hint: '8-way notched octagonal gate' },
];

const ALGO_OPTS: { value: SquareAlgorithm; label: string }[] = [
  { value: 'fernandez_guasti', label: 'Fernández-Guasti Squircle (smooth C∞)' },
  { value: 'radial_stretch', label: 'Radial Stretch (Steam Input)' },
  { value: 'elliptical_grid', label: 'Elliptical Grid' },
];

const ANTI_DZ_OPTS: { value: AntiDeadzoneShape; label: string }[] = [
  { value: 'cross', label: 'Cross' },
  { value: 'circle', label: 'Circle' },
  { value: 'square', label: 'Square' },
  { value: 'diamond', label: 'Diamond' },
];

const RESCALE_OPTS: { value: DeadzoneRescale; label: string; hint: string }[] = [
  { value: 'scaled', label: 'Scaled', hint: 'Remap [inner, outer] smoothly to [0, 1]' },
  { value: 'clipped', label: 'Clipped', hint: 'Zero inside inner deadzone, preserve original slope outside' },
];

const CURVE_MODE_OPTS: { value: CurveMode; label: string; hint: string }[] = [
  { value: 'auto', label: 'Auto', hint: 'Axial for Cross inner shape, radial otherwise' },
  { value: 'radial', label: 'Radial', hint: 'Apply curve to vector length' },
  { value: 'axial', label: 'Per-Axis', hint: 'Apply curve independently to X and Y' },
];

const BINDING_LABELS: Record<OuterRingBinding, string> = {
  none: 'None',
  btn_l3: 'L3 (Left stick click)',
  btn_r3: 'R3 (Right stick click)',
  btn_south: 'South (A / ✕)',
  btn_east: 'East (B / ○)',
  btn_west: 'West (X / □)',
  btn_north: 'North (Y / △)',
  btn_lb: 'LB / L1',
  btn_rb: 'RB / R1',
};

const shapePaths: Record<InnerShape | OuterShape, ReactNode> = {
  none: (
    <>
      <circle cx="12" cy="12" r="9" />
      <path d="M6 18 18 6" />
    </>
  ),
  circle: <circle cx="12" cy="12" r="9" />,
  square: <rect x="3" y="3" width="18" height="18" rx="1" />,
  diamond: <path d="M12 2 22 12 12 22 2 12Z" />,
  cross: <path d="M9 3H15V9H21V15H15V21H9V15H3V9H9Z" />,
  ellipse: <ellipse cx="12" cy="12" rx="10" ry="6.5" />,
  superellipse: <path d="M12 3C19 3 21 5 21 12S19 21 12 21 3 19 3 12 5 3 12 3Z" />,
  hybrid: (
    <>
      <circle cx="12" cy="12" r="6.5" />
      <path d="M12 2V8M12 16V22M2 12H8M16 12H22" />
    </>
  ),
  octagon: <path d="M8 3H16L21 8V16L16 21H8L3 16V8Z" />,
};

function ShapeGrid<T extends InnerShape | OuterShape>({
  options,
  value,
  onChange,
  cols = 4,
}: {
  options: { value: T; label: string; hint?: string }[];
  value: T;
  onChange: (v: T) => void;
  cols?: 3 | 4;
}) {
  return (
    <div className={cx('grid gap-2', cols === 4 ? 'grid-cols-4' : 'grid-cols-3')} role="radiogroup">
      {options.map((o) => {
        const active = o.value === value;
        return (
          <button key={o.value} type="button" role="radio" aria-checked={active} title={o.hint} onClick={() => onChange(o.value)} className="shape">
            <svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.65" strokeLinejoin="round" aria-hidden>
              {shapePaths[o.value]}
            </svg>
            {o.label}
          </button>
        );
      })}
    </div>
  );
}

export function ControlPanel({
  studio,
  stick,
  onStick,
  tab,
  onTab,
}: {
  studio: Studio;
  stick: StickId;
  onStick: (s: StickId) => void;
  tab: TabId;
  onTab: (t: TabId) => void;
}) {
  const stickTab = tab === 'deadzones' || tab === 'curves' || tab === 'calibration';
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <nav className="tuning-tabs" role="tablist">
        {TABS.map((t) => (
          <button
            key={t.id}
            type="button"
            role="tab"
            aria-selected={tab === t.id}
            onClick={() => onTab(t.id)}
            className={cx(
              'relative flex flex-1 items-center justify-center gap-1.5 px-2 py-2.5 text-[11.5px] font-medium whitespace-nowrap transition-colors',
              tab === t.id ? 'text-out' : 'text-ink-2 hover:text-ink',
            )}
          >
            {t.icon}
            <span>{t.label}</span>
            {tab === t.id && <span className="absolute inset-x-2 -bottom-px h-[2px] rounded-full bg-out" />}
          </button>
        ))}
      </nav>
      {stickTab && (
        <div className="editing">
          <span>Editing</span>
          <div className="w-[150px]">
            <Segmented
              size="sm"
              value={stick}
              onChange={onStick}
              options={[
                { value: 'left', label: 'Left Stick' },
                { value: 'right', label: 'Right Stick' },
              ]}
            />
          </div>
          <CopyStickButton studio={studio} from={stick} />
        </div>
      )}
      <div key={tab} className="scroll-thin min-h-0 flex-1 overflow-y-auto">
        {tab === 'deadzones' && <DeadzoneTab studio={studio} stick={stick} />}
        {tab === 'curves' && <CurvesTab studio={studio} stick={stick} />}
        {tab === 'calibration' && <CalibrationTab studio={studio} stick={stick} />}
        {tab === 'triggers' && <TriggersTab studio={studio} />}
      </div>
    </div>
  );
}

function CopyStickButton({ studio, from }: { studio: Studio; from: StickId }) {
  const to: StickId = from === 'left' ? 'right' : 'left';
  return (
    <button
      type="button"
      className="ml-auto flex items-center gap-1.5 text-xs text-ink-2 hover:text-out"
      title={`Copy all ${from} stick settings onto the ${to} stick`}
      onClick={() =>
        studio.updateProfile((d) => {
          const src = from === 'left' ? d.left_stick : d.right_stick;
          if (to === 'left') d.left_stick = structuredClone(src);
          else d.right_stick = structuredClone(src);
        })
      }
    >
      <Copy size={13} /> Copy to {to}
    </button>
  );
}

const useStick = (studio: Studio, stick: StickId) => {
  const cfg = stick === 'left' ? studio.profile.left_stick : studio.profile.right_stick;
  const set = (patch: Partial<StickConfig> | ((s: StickConfig) => void)) => studio.updateStick(stick, patch);
  return [cfg, set] as const;
};

// ───────────────────────────── Tab 1: Deadzones ─────────────────────────────

function DeadzoneTab({ studio, stick }: { studio: Studio; stick: StickId }) {
  const [cfg, set] = useStick(studio, stick);
  const supportsSplitY = cfg.inner_shape === 'cross' || cfg.inner_shape === 'ellipse' || cfg.inner_shape === 'superellipse';
  return (
    <>
      <Section title="Inner deadzone">
        <ShapeGrid options={INNER_OPTS} value={cfg.inner_shape} onChange={(v) => set({ inner_shape: v })} cols={4} />
        <Slider
          label={supportsSplitY ? 'Inner radius (X)' : 'Inner radius'}
          value={cfg.inner_deadzone}
          min={0}
          max={0.5}
          step={0.001}
          onChange={(v) => set({ inner_deadzone: v })}
          format={(v) => pct(v)}
          disabled={cfg.inner_shape === 'none'}
          onReset={() => set({ inner_deadzone: 0.05 })}
        />
        {supportsSplitY && (
          <>
            <Toggle
              label="Independent Y deadzone"
              checked={cfg.inner_deadzone_y !== null}
              onChange={(on) => set({ inner_deadzone_y: on ? cfg.inner_deadzone : null })}
            />
            {cfg.inner_deadzone_y !== null && (
              <Slider
                label="Inner deadzone (Y)"
                value={cfg.inner_deadzone_y}
                min={0}
                max={0.5}
                step={0.001}
                onChange={(v) => set({ inner_deadzone_y: v })}
                format={(v) => pct(v)}
              />
            )}
          </>
        )}
        {cfg.inner_shape === 'superellipse' && (
          <Slider
            label="Superellipse exponent (p)"
            value={cfg.inner_exponent}
            min={0.5}
            max={8}
            step={0.05}
            onChange={(v) => set({ inner_exponent: v })}
            format={(v) => `p=${v.toFixed(2)}`}
            hint="0.5 = 4-point star · 1.0 = diamond · 2.0 = circle · 4.0+ = squircle/box"
            onReset={() => set({ inner_exponent: 2.0 })}
          />
        )}
        {cfg.inner_shape === 'hybrid' && (
          <Slider
            label="Axial snap band"
            value={cfg.axial_deadzone}
            min={0}
            max={0.5}
            step={0.001}
            onChange={(v) => set({ axial_deadzone: v })}
            format={(v) => pct(v)}
            hint="Snaps near-cardinal inputs cleanly onto the pure X/Y axes after the radial deadzone"
          />
        )}
        <div className="flex items-center justify-between gap-1">
          <span className="text-[12px] text-ink-2">Rescale mode</span>
          <Segmented size="sm" options={RESCALE_OPTS} value={cfg.deadzone_rescale} onChange={(v) => set({ deadzone_rescale: v })} />
        </div>
      </Section>

      <Section title="Outer boundary">
        <ShapeGrid options={OUTER_OPTS} value={cfg.outer_shape} onChange={(v) => set({ outer_shape: v })} cols={3} />
        <Slider
          label="Outer radius"
          value={cfg.outer_deadzone}
          min={0.5}
          max={1.2}
          step={0.001}
          onChange={(v) => set({ outer_deadzone: v })}
          format={(v) => pct(v)}
          hint="Raw radius at which output saturates to 100%"
          onReset={() => set({ outer_deadzone: 0.96 })}
        />
        {cfg.outer_shape === 'square' && (
          <>
            <Slider
              label="Squareness"
              value={cfg.squareness}
              min={0}
              max={1}
              step={0.01}
              onChange={(v) => set({ squareness: v })}
              format={(v) => pct(v, 0)}
              onReset={() => set({ squareness: 1 })}
            />
            <Select label="Mapping algorithm" value={cfg.square_algorithm} options={ALGO_OPTS} onChange={(v) => set({ square_algorithm: v })} />
          </>
        )}
        {cfg.outer_shape === 'superellipse' && (
          <Slider
            label="Outer exponent (p)"
            value={cfg.outer_exponent}
            min={1}
            max={12}
            step={0.1}
            onChange={(v) => set({ outer_exponent: v })}
            format={(v) => `p=${v.toFixed(1)}`}
            hint="1.0 = diamond · 2.0 = circle · 4.0 = smooth squircle · 12.0 = rounded square"
            onReset={() => set({ outer_exponent: 4.0 })}
          />
        )}
        <BoundaryReadout cfg={cfg} />
      </Section>
      <Section title="Angle snapping">
        <Slider
          label="Cardinal snap"
          value={cfg.cardinal_snap_deg}
          min={0}
          max={20}
          step={0.25}
          onChange={(v) => set({ cardinal_snap_deg: v })}
          format={(v) => `±${v.toFixed(1)}°`}
          accent="raw"
          hint="Locks stick angles within ±N° of horizontal/vertical onto pure cardinal axes"
          onReset={() => set({ cardinal_snap_deg: 0 })}
        />
        <Slider
          label="Diagonal snap"
          value={cfg.diagonal_snap_deg}
          min={0}
          max={20}
          step={0.25}
          onChange={(v) => set({ diagonal_snap_deg: v })}
          format={(v) => `±${v.toFixed(1)}°`}
          accent="ring"
          hint="Locks stick angles within ±N° of true 45° diagonals"
          onReset={() => set({ diagonal_snap_deg: 0 })}
        />
      </Section>
    </>
  );
}

function BoundaryReadout({ cfg }: { cfg: StickConfig }) {
  const diag = processStick({ x: Math.SQRT1_2, y: Math.SQRT1_2 }, cfg);
  const card = processStick({ x: 1, y: 0 }, cfg);
  return (
    <div className="grid grid-cols-2 gap-1.5 text-[11px]">
      <div className="flex items-center justify-between rounded-md border border-line bg-panel-2 px-2.5 py-1.5">
        <span className="text-ink-3">45° full tilt</span>
        <span className="num text-out">
          ({diag.x.toFixed(2)}, {diag.y.toFixed(2)})
        </span>
      </div>
      <div className="flex items-center justify-between rounded-md border border-line bg-panel-2 px-2.5 py-1.5">
        <span className="text-ink-3">0° full tilt</span>
        <span className="num text-raw">
          ({card.x.toFixed(2)}, {card.y.toFixed(2)})
        </span>
      </div>
    </div>
  );
}

// ───────────────────────────── Tab 2: Curves & Anti-DZ ─────────────────────────────

function CurvesTab({ studio, stick }: { studio: Studio; stick: StickId }) {
  const [cfg, set] = useStick(studio, stick);
  return (
    <>
      <Section title="Response curve">
        <CurveEditor studio={studio} stick={stick} />
        <div className="grid grid-cols-[auto_1fr] items-center gap-3 pt-1">
          <span className="text-[12px] text-ink-2">Curve mode</span>
          <Segmented size="sm" options={CURVE_MODE_OPTS} value={cfg.curve_mode} onChange={(v) => set({ curve_mode: v })} />
        </div>
      </Section>
      <Section title="Anti-deadzone">
        <Slider
          label="Anti-deadzone"
          value={cfg.anti_deadzone}
          min={0}
          max={0.5}
          step={0.001}
          onChange={(v) => set({ anti_deadzone: v })}
          format={(v) => pct(v)}
          accent="rl"
          hint="Lifts the smallest non-zero output to this floor to cancel a game's built-in deadzone"
        />
        <div className="space-y-1.5">
          <span className="text-[12px] text-ink-2">Anti-deadzone shape</span>
          <Segmented size="sm" accent="rl" value={cfg.anti_deadzone_shape} onChange={(v) => set({ anti_deadzone_shape: v })} options={ANTI_DZ_OPTS} />
        </div>
        <Slider
          label="Buffer"
          value={cfg.anti_deadzone_buffer}
          min={0}
          max={0.2}
          step={0.001}
          onChange={(v) => set({ anti_deadzone_buffer: v })}
          format={(v) => pct(v)}
          accent="rl"
          disabled={cfg.anti_deadzone === 0}
        />
      </Section>
      <Section title="Scale, rotation & axes">
        <Slider
          label="Horizontal scale"
          value={cfg.horizontal_scale}
          min={0}
          max={2}
          step={0.01}
          onChange={(v) => set({ horizontal_scale: v })}
          format={(v) => `×${v.toFixed(2)}`}
          onReset={() => set({ horizontal_scale: 1 })}
        />
        <Slider
          label="Vertical scale"
          value={cfg.vertical_scale}
          min={0}
          max={2}
          step={0.01}
          onChange={(v) => set({ vertical_scale: v })}
          format={(v) => `×${v.toFixed(2)}`}
          onReset={() => set({ vertical_scale: 1 })}
        />
        <Slider
          label="Rotation"
          value={cfg.rotation_deg}
          min={-45}
          max={45}
          step={0.1}
          onChange={(v) => set({ rotation_deg: v })}
          format={(v) => `${v.toFixed(1)}°`}
          onReset={() => set({ rotation_deg: 0 })}
        />
        <div className="grid grid-cols-3 gap-x-4">
          <Toggle label="Invert X" checked={cfg.invert_x} onChange={(v) => set({ invert_x: v })} />
          <Toggle label="Invert Y" checked={cfg.invert_y} onChange={(v) => set({ invert_y: v })} />
          <Toggle label="Swap" checked={cfg.swap_axes} onChange={(v) => set({ swap_axes: v })} />
        </div>
      </Section>
    </>
  );
}

// ───────────────────────────── Tab 3: Calibration ─────────────────────────────

function CalibrationTab({ studio, stick }: { studio: Studio; stick: StickId }) {
  const [cfg, set] = useStick(studio, stick);
  const cal = cfg.calibration;
  const setCal = (patch: Partial<StickConfig['calibration']>) => set((s) => Object.assign(s.calibration, patch));
  const setRing = (patch: Partial<StickConfig['outer_ring']>) => set((s) => Object.assign(s.outer_ring, patch));

  const autoZero = () => {
    const live = studio.liveRef.current;
    const raw = stick === 'left' ? live.frame.left_stick.raw : live.frame.right_stick.raw;
    if (Math.hypot(raw.x, raw.y) > 0.25) {
      studio.notify('Let the stick rest at centre before auto-zeroing', 'error');
      return;
    }
    setCal({ center_x: Number(raw.x.toFixed(4)), center_y: Number(raw.y.toFixed(4)) });
    studio.notify(`Centre zeroed at (${raw.x.toFixed(3)}, ${raw.y.toFixed(3)})`, 'success');
  };

  return (
    <>
      <Section
        title="Centre drift"
        right={
          <Button variant="outline" onClick={autoZero} title="Use the current resting position as centre">
            <Crosshair size={13} /> Auto-Zero Center
          </Button>
        }
      >
        <Slider
          label="Center X"
          value={cal.center_x}
          min={-0.3}
          max={0.3}
          step={0.001}
          onChange={(v) => setCal({ center_x: v })}
          accent="raw"
          onReset={() => setCal({ center_x: 0 })}
        />
        <Slider
          label="Center Y"
          value={cal.center_y}
          min={-0.3}
          max={0.3}
          step={0.001}
          onChange={(v) => setCal({ center_y: v })}
          accent="raw"
          onReset={() => setCal({ center_y: 0 })}
        />
      </Section>
      <Section title="Circularity test">
        <CircularityTest stick={stick} />
      </Section>
      <Section
        title="Per-side outer calibration"
        right={
          <button
            type="button"
            className="text-[11px] text-ink-3 hover:text-ink"
            onClick={() => setCal({ scale_pos_x: 1, scale_neg_x: 1, scale_pos_y: 1, scale_neg_y: 1 })}
          >
            reset
          </button>
        }
      >
        <div className="grid grid-cols-2 gap-x-5 gap-y-3">
          <Slider
            label="+X (right)"
            value={cal.scale_pos_x}
            min={0.5}
            max={1.2}
            step={0.001}
            onChange={(v) => setCal({ scale_pos_x: v })}
            accent="raw"
          />
          <Slider
            label="−X (left)"
            value={cal.scale_neg_x}
            min={0.5}
            max={1.2}
            step={0.001}
            onChange={(v) => setCal({ scale_neg_x: v })}
            accent="raw"
          />
          <Slider
            label="+Y (up)"
            value={cal.scale_pos_y}
            min={0.5}
            max={1.2}
            step={0.001}
            onChange={(v) => setCal({ scale_pos_y: v })}
            accent="raw"
          />
          <Slider
            label="−Y (down)"
            value={cal.scale_neg_y}
            min={0.5}
            max={1.2}
            step={0.001}
            onChange={(v) => setCal({ scale_neg_y: v })}
            accent="raw"
          />
        </div>
        <p className="text-[11px] leading-relaxed text-ink-3">Raw reach on each side. If your stick tops out at 0.92 to the right, set +X to 0.92.</p>
      </Section>
      <Section title="Outer ring binding">
        <Toggle label="Enable outer ring" checked={cfg.outer_ring.enabled} onChange={(v) => setRing({ enabled: v })} accent="ring" />
        <Slider
          label="Ring radius"
          value={cfg.outer_ring.radius}
          min={0.3}
          max={1.0}
          step={0.005}
          onChange={(v) => setRing({ radius: v })}
          format={(v) => pct(v)}
          accent="ring"
          disabled={!cfg.outer_ring.enabled}
        />
        <Toggle
          label="Invert (active inside ring)"
          checked={cfg.outer_ring.invert}
          onChange={(v) => setRing({ invert: v })}
          accent="ring"
          disabled={!cfg.outer_ring.enabled}
        />
        <Select
          label="Virtual button"
          value={cfg.outer_ring.binding}
          options={OUTER_RING_BINDINGS.map((b) => ({ value: b, label: BINDING_LABELS[b] }))}
          onChange={(v) => setRing({ binding: v })}
        />
        <RingStatus studio={studio} stick={stick} />
      </Section>
    </>
  );
}

function RingStatus({ studio, stick }: { studio: Studio; stick: StickId }) {
  const st = stick === 'left' ? studio.snapshot.frame.left_stick : studio.snapshot.frame.right_stick;
  const cfg = stick === 'left' ? studio.profile.left_stick : studio.profile.right_stick;
  if (!cfg.outer_ring.enabled) return null;
  return (
    <div
      className={cx(
        'flex items-center justify-between rounded-md border px-3 py-2 text-[11.5px]',
        st.outer_ring_active ? 'border-ring/60 bg-ring/10 text-ring' : 'border-line text-ink-3',
      )}
    >
      <span>Ring state</span>
      <span className="num font-semibold">{st.outer_ring_active ? `ACTIVE → ${cfg.outer_ring.binding.toUpperCase()}` : 'idle'}</span>
    </div>
  );
}

function CircularityTest({ stick }: { stick: StickId }) {
  const [, force] = useState(0);
  useEffect(() => {
    const t = window.setInterval(() => force((n) => n + 1), 150);
    return () => window.clearInterval(t);
  }, []);
  const s = circularity.stats(stick);
  return (
    <div className="space-y-2.5">
      <div className="flex items-center gap-2">
        <Button
          variant={s.active ? 'solid' : 'outline'}
          onClick={() => (s.active ? circularity.stop(stick) : circularity.start(stick))}
          title="Rotate the stick slowly around the full gate several times"
        >
          <CircleDot size={13} /> {s.active ? 'Stop test' : 'Start test'}
        </Button>
        <Button variant="ghost" onClick={() => circularity.reset(stick)}>
          <RefreshCcw size={13} /> Clear
        </Button>
        <span className="ml-auto text-[11px] text-ink-3">{s.active ? 'Rotate the stick 360° along the gate…' : 'Measures gate roundness'}</span>
      </div>
      <div className="grid grid-cols-3 divide-x divide-line overflow-hidden rounded-md border border-line bg-panel-2 text-center">
        <Metric label="Coverage" value={pct(s.coverage, 0)} />
        <Metric label="Avg error" value={pct(s.avgError)} color={s.avgError > 0.08 ? 'var(--color-dodge)' : 'var(--color-out)'} />
        <Metric label="Max error" value={pct(s.maxError)} color={s.maxError > 0.12 ? 'var(--color-dodge)' : undefined} />
      </div>
    </div>
  );
}

function Metric({ label, value, color }: { label: string; value: string; color?: string }) {
  return (
    <div className="px-2 py-2">
      <div className="label !text-[9px]">{label}</div>
      <div className="num text-[13px]" style={{ color }}>
        {value}
      </div>
    </div>
  );
}

// ───────────────────────────── Tab 4: Triggers ─────────────────────────────

function TriggersTab({ studio }: { studio: Studio }) {
  return (
    <div className="grid grid-cols-1 divide-y divide-line">
      <TriggerColumn studio={studio} which="left" />
      <TriggerColumn studio={studio} which="right" />
    </div>
  );
}

function TriggerBar({ studio, which }: { studio: Studio; which: TriggerId }) {
  const rawRef = useRef<HTMLDivElement>(null);
  const outRef = useRef<HTMLDivElement>(null);
  const rawTxt = useRef<HTMLSpanElement>(null);
  const outTxt = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    let raf = 0;
    const loop = () => {
      raf = requestAnimationFrame(loop);
      const f = studio.liveRef.current.frame;
      const t = which === 'left' ? f.left_trigger : f.right_trigger;
      if (rawRef.current) rawRef.current.style.width = `${t.raw * 100}%`;
      if (outRef.current) outRef.current.style.width = `${t.output * 100}%`;
      if (rawTxt.current) rawTxt.current.textContent = (t.raw * 100).toFixed(1).padStart(5) + '%';
      if (outTxt.current) outTxt.current.textContent = (t.output * 100).toFixed(1).padStart(5) + '%';
    };
    raf = requestAnimationFrame(loop);
    return () => cancelAnimationFrame(raf);
  }, [studio.liveRef, which]);
  const cfg = which === 'left' ? studio.profile.left_trigger : studio.profile.right_trigger;

  const bar = (ref: RefObject<HTMLDivElement | null>, txt: RefObject<HTMLSpanElement | null>, color: string, label: string, marks: boolean) => (
    <div className="grid grid-cols-[44px_1fr_52px] items-center gap-2">
      <span className="label !text-[9px]">{label}</span>
      <div className="relative h-[14px] overflow-hidden rounded-sm border border-line bg-obsidian">
        <div ref={ref} className="absolute inset-y-0 left-0" style={{ background: color, width: 0, boxShadow: `0 0 10px ${color}` }} />
        {marks && (
          <>
            <div className="absolute inset-y-0 w-px bg-white/50" style={{ left: `${cfg.inner_deadzone * 100}%` }} />
            <div className="absolute inset-y-0 w-px bg-white/50" style={{ left: `${Math.min(1, cfg.outer_deadzone) * 100}%` }} />
            {cfg.hair_trigger_enabled && (
              <div
                className="absolute inset-y-0 w-px bg-dodge"
                style={{ left: `${(cfg.inner_deadzone + cfg.hair_trigger_threshold * (cfg.outer_deadzone - cfg.inner_deadzone)) * 100}%` }}
              />
            )}
          </>
        )}
      </div>
      <span ref={txt} className="num text-right text-[11px] whitespace-pre text-ink-2" />
    </div>
  );
  return (
    <div className="space-y-1.5">
      {bar(rawRef, rawTxt, 'var(--color-raw)', 'Raw', true)}
      {bar(outRef, outTxt, 'var(--color-out)', 'Output', false)}
    </div>
  );
}

function TriggerColumn({ studio, which }: { studio: Studio; which: TriggerId }) {
  const cfg: TriggerConfig = which === 'left' ? studio.profile.left_trigger : studio.profile.right_trigger;
  const set = (p: Partial<TriggerConfig>) => studio.updateTrigger(which, p);
  const [test, setTest] = useState(0);
  return (
    <Section
      title={which === 'left' ? 'L2 / LT — left trigger' : 'R2 / RT — right trigger'}
      right={
        <CurveThumb
          curve={cfg.response_curve === 'custom_spline' ? 'linear' : cfg.response_curve}
          exponent={cfg.curve_exponent}
          className="h-7 w-7"
        />
      }
    >
      <TriggerBar studio={studio} which={which} />
      <div className="flex items-center gap-2 rounded-md border border-dashed border-line px-2.5 py-1.5">
        <MousePointer2 size={12} className="text-ink-3" />
        <span className="text-[11px] text-ink-3">Test pull</span>
        <input
          type="range"
          className="slider flex-1"
          min={0}
          max={1}
          step={0.001}
          value={test}
          style={{ '--fill': `${test * 100}%`, '--accent': 'var(--color-raw)' } as CSSProperties}
          onChange={(e) => {
            const v = Number(e.target.value);
            setTest(v);
            studio.setTriggerOverride(which, v);
          }}
          onPointerUp={() => {
            setTest(0);
            studio.setTriggerOverride(which, null);
          }}
          onBlur={() => studio.setTriggerOverride(which, null)}
          aria-label="Simulate trigger pull"
        />
      </div>
      <div className="grid grid-cols-2 gap-x-5 gap-y-3">
        <Slider
          label="Inner deadzone"
          value={cfg.inner_deadzone}
          min={0}
          max={0.5}
          step={0.001}
          onChange={(v) => set({ inner_deadzone: v })}
          format={(v) => pct(v)}
        />
        <Slider
          label="Outer deadzone"
          value={cfg.outer_deadzone}
          min={0.5}
          max={1}
          step={0.001}
          onChange={(v) => set({ outer_deadzone: v })}
          format={(v) => pct(v)}
        />
      </div>
      <CurvePills value={cfg.response_curve} onChange={(c: ResponseCurve) => set({ response_curve: c })} includeSpline={false} />
      {cfg.response_curve === 'power' && (
        <Slider
          label="Power exponent"
          value={cfg.curve_exponent}
          min={0.2}
          max={4}
          step={0.01}
          onChange={(v) => set({ curve_exponent: v })}
          format={(v) => `t^${v.toFixed(2)}`}
        />
      )}
      <Toggle
        label="Hair trigger"
        checked={cfg.hair_trigger_enabled}
        onChange={(v) => set({ hair_trigger_enabled: v })}
        accent="dodge"
        hint="Snap to 100% once the normalised pull crosses the threshold"
      />
      {cfg.hair_trigger_enabled && (
        <Slider
          label="Hair threshold"
          value={cfg.hair_trigger_threshold}
          min={0.01}
          max={1}
          step={0.005}
          onChange={(v) => set({ hair_trigger_threshold: v })}
          format={(v) => pct(v, 0)}
          accent="dodge"
        />
      )}
    </Section>
  );
}
