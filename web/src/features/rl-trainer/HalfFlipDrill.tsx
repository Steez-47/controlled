// Half-flip (vertical) / tornado-stall (horizontal) cardinal precision drill.

import { Check, MoveHorizontal, MoveVertical, RotateCcw, X } from 'lucide-react';
import { useMemo, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react';
import { Button, Segmented, cx } from '../../components/ui';
import { deadzoneParams, stickMapper } from '../../math/deadzone';
import type { Profile, StickConfig, Vec2 } from '../../math/types';
import { C, dot, drawPlaneBase, label, makePlane, rgba, trail, type Plane } from './canvasKit';
import { DRILL, DrillTracker, axialSuggestion, readAxis, suggestAxialDeadzone, type DrillAttempt, type DrillMode } from './drillMath';
import { useAnimationFrame, useHiDpiCanvas, useLatest } from './hooks';
import { Card, Metric, Pill, SuggestionButton, fmt, type Tone } from './TrainerUi';

interface Props {
  profile: Profile;
  liveLeftRaw: Vec2;
  liveLeftOutput: Vec2;
  onApplyStickPatch: (patch: Partial<StickConfig>) => void;
}

const RAD = Math.PI / 180;
const GAUGE_RANGE = 20; // ± degrees shown on the dial
const GAUGE_MAG = 3; // visual magnification

/** Approximate raw-space half-width of the band that zeroes the orthogonal axis for this stick. */
function snapBand(stick: StickConfig, mode: DrillMode): number {
  const { dIn, dInY, dOut, axial } = deadzoneParams(stick);
  if (stick.inner_shape === 'cross') return mode === 'halfflip' ? dIn : dInY;
  if (stick.inner_shape === 'hybrid') return axial * (dOut - dIn);
  return 0;
}

const toneFor = (absDeg: number): Tone => (absDeg <= 2 ? 'good' : absDeg <= 6 ? 'warn' : 'bad');

export function HalfFlipDrill({ profile, liveLeftRaw, liveLeftOutput, onApplyStickPatch }: Props) {
  const [mode, setMode] = useState<DrillMode>('halfflip');
  const [attempts, setAttempts] = useState<DrillAttempt[]>([]);
  const [streak, setStreak] = useState({ cur: 0, best: 0 });
  const [readout, setReadout] = useState({ rawDev: 0, outDev: 0, outBleed: 0, engaged: false });
  const stickCv = useHiDpiCanvas(1, 400);
  const gaugeCv = useHiDpiCanvas(0.72, 220);

  const mapper = useMemo(() => stickMapper(profile.left_stick), [profile.left_stick]);
  const suggested = useMemo(() => suggestAxialDeadzone(attempts, profile.left_stick), [attempts, profile.left_stick]);
  const live = useLatest({ liveLeftRaw, liveLeftOutput, mapper, mode, band: snapBand(profile.left_stick, mode), suggested });

  const tracker = useRef(new DrillTracker(mode));
  const drag = useRef<{ active: boolean; raw: Vec2 }>({ active: false, raw: { x: 0, y: 0 } });
  const rawTrail = useRef<Vec2[]>([]);
  const plane = useRef<Plane | null>(null);
  const lastReadout = useRef(0);

  const switchMode = (m: DrillMode) => {
    setMode(m);
    tracker.current.reset(m);
    setAttempts([]);
    setStreak({ cur: 0, best: 0 });
  };

  useAnimationFrame((now) => {
    const L = live.current;
    const d = drag.current;
    const raw = d.active ? d.raw : L.liveLeftRaw;
    const out = d.active ? L.mapper(raw.x, raw.y) : L.liveLeftOutput;
    const t = rawTrail.current;
    t.push(raw);
    if (t.length > 40) t.shift();

    const a = tracker.current.push(now, raw, out);
    if (a) {
      setAttempts((h) => [...h.slice(-29), a]);
      setStreak((s) => {
        const cur = a.passed ? s.cur + 1 : 0;
        return { cur, best: Math.max(s.best, cur) };
      });
    }
    const r = readAxis(raw, L.mode);
    const o = readAxis(out, L.mode);
    if (now - lastReadout.current > 80) {
      lastReadout.current = now;
      setReadout({ rawDev: r.deviation_deg, outDev: o.deviation_deg, outBleed: o.ortho, engaged: tracker.current.active });
    }
    drawStick(raw, out, L.mode, L.band, L.suggested);
    drawGauge(r.primary > 0.3 ? r.deviation_deg : 0, o.primary > 0.3 ? o.deviation_deg : 0, L.mode, tracker.current.active);
  });

  function drawStick(raw: Vec2, out: Vec2, m: DrillMode, band: number, sugg: number | null) {
    const f = stickCv.begin();
    if (!f) return;
    const { ctx, w, h } = f;
    const p = makePlane(w, h);
    plane.current = p;
    drawPlaneBase(ctx, w, h, p);
    const vertical = m === 'halfflip';

    ctx.save();
    ctx.beginPath();
    ctx.arc(p.cx, p.cy, p.k * 1.0, 0, Math.PI * 2);
    ctx.clip();
    // Engage zone (primary ≥ engage threshold)
    ctx.fillStyle = rgba(C.ring, 0.06);
    const e = DRILL.engage;
    if (vertical) {
      ctx.fillRect(p.X(-1), p.Y(-e), 2 * p.k, (1 - e) * p.k);
      ctx.fillRect(p.X(-1), p.Y(1), 2 * p.k, (1 - e) * p.k);
    } else {
      ctx.fillRect(p.X(e), p.Y(1), (1 - e) * p.k, 2 * p.k);
      ctx.fillRect(p.X(-1), p.Y(1), (1 - e) * p.k, 2 * p.k);
    }
    // Current axial / cross snap band along the target axis
    const strip = (half: number) =>
      vertical ? ctx.fillRect(p.X(-half), p.Y(1), 2 * half * p.k, 2 * p.k) : ctx.fillRect(p.X(-1), p.Y(half), 2 * p.k, 2 * half * p.k);
    if (band > 0) {
      ctx.fillStyle = rgba(C.rl, 0.16);
      strip(band);
      // Orthogonal band (cross / hybrid act on both axes)
      ctx.fillStyle = rgba(C.rl, 0.06);
      if (vertical) ctx.fillRect(p.X(-1), p.Y(band), 2 * p.k, 2 * band * p.k);
      else ctx.fillRect(p.X(-band), p.Y(1), 2 * band * p.k, 2 * p.k);
    }
    ctx.restore();

    if (sugg !== null) {
      const { dIn, dOut } = deadzoneParams({ ...profile.left_stick, inner_shape: 'hybrid' });
      const half = sugg * (dOut - dIn);
      ctx.setLineDash([4, 4]);
      ctx.strokeStyle = rgba(C.out, 0.75);
      ctx.lineWidth = 1;
      ctx.beginPath();
      for (const s of [-half, half]) {
        if (vertical) {
          ctx.moveTo(p.X(s), p.Y(-1.05));
          ctx.lineTo(p.X(s), p.Y(1.05));
        } else {
          ctx.moveTo(p.X(-1.05), p.Y(s));
          ctx.lineTo(p.X(1.05), p.Y(s));
        }
      }
      ctx.stroke();
      ctx.setLineDash([]);
    }

    // Target axis
    ctx.strokeStyle = rgba(C.ring, 0.85);
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    if (vertical) {
      ctx.moveTo(p.X(0), p.Y(-1.1));
      ctx.lineTo(p.X(0), p.Y(1.1));
    } else {
      ctx.moveTo(p.X(-1.1), p.Y(0));
      ctx.lineTo(p.X(1.1), p.Y(0));
    }
    ctx.stroke();
    const fs = Math.max(9, p.size * 0.022);
    if (vertical) {
      label(ctx, 'HALF-FLIP ↓', p.X(0), p.Y(-1.08), rgba(C.ring, 0.95), fs);
    } else {
      label(ctx, '← STALL', p.X(-0.86), p.Y(0.08), rgba(C.ring, 0.95), fs);
      label(ctx, 'STALL →', p.X(0.86), p.Y(0.08), rgba(C.ring, 0.95), fs);
    }

    trail(ctx, p, rawTrail.current, C.raw, 2);
    dot(ctx, p.X(raw.x), p.Y(raw.y), 6, C.raw, 12);
    dot(ctx, p.X(out.x), p.Y(out.y), 4.5, C.out, 12);
    label(ctx, 'RAW', 12, 16, C.raw, 10, 'left');
    label(ctx, 'OUTPUT', 48, 16, C.out, 10, 'left');
    if (band > 0) label(ctx, `SNAP ±${band.toFixed(3)}`, w - 10, 16, C.rl, 10, 'right');
    if (sugg !== null) label(ctx, `SUGGESTED ${sugg.toFixed(2)}`, w - 10, 30, C.out, 10, 'right');
  }

  function drawGauge(rawDev: number, outDev: number, m: DrillMode, engaged: boolean) {
    const f = gaugeCv.begin();
    if (!f) return;
    const { ctx, w, h } = f;
    ctx.fillStyle = '#0a0e14';
    ctx.fillRect(0, 0, w, h);
    const vertical = m === 'halfflip';
    // Reference direction in canvas angles: down (π/2) for half-flip, right (0) for stall.
    const ref = vertical ? Math.PI / 2 : 0;
    const cx = vertical ? w / 2 : w * 0.18;
    const cy = vertical ? h * 0.14 : h / 2;
    const R = vertical ? Math.min(w * 0.42, h * 0.75) : Math.min(w * 0.72, h * 0.44);
    // + deviation = +x (right) for half-flip → canvas angle decreases; = +y (up) for stall → canvas angle decreases.
    const ang = (dev: number) => ref - Math.max(-GAUGE_RANGE, Math.min(GAUGE_RANGE, dev)) * GAUGE_MAG * RAD;

    const band = (lo: number, hi: number, col: string) => {
      ctx.beginPath();
      ctx.arc(cx, cy, R, ang(hi), ang(lo));
      ctx.arc(cx, cy, R * 0.8, ang(lo), ang(hi), true);
      ctx.closePath();
      ctx.fillStyle = col;
      ctx.fill();
    };
    band(-GAUGE_RANGE, GAUGE_RANGE, rgba(C.dodge, 0.16));
    band(-6, 6, rgba(C.rl, 0.22));
    band(-2, 2, rgba(C.out, 0.45));
    ctx.strokeStyle = C.line2;
    ctx.lineWidth = 1;
    for (let d = -GAUGE_RANGE; d <= GAUGE_RANGE; d += 5) {
      const a = ang(d);
      const r0 = d % 10 === 0 ? R * 0.72 : R * 0.76;
      ctx.beginPath();
      ctx.moveTo(cx + Math.cos(a) * r0, cy + Math.sin(a) * r0);
      ctx.lineTo(cx + Math.cos(a) * R * 0.8, cy + Math.sin(a) * R * 0.8);
      ctx.stroke();
      if (d % 10 === 0) label(ctx, `${d > 0 ? '+' : ''}${d}°`, cx + Math.cos(a) * R * 0.62, cy + Math.sin(a) * R * 0.62, C.ink3, 9);
    }
    const needle = (dev: number, col: string, len: number, width: number) => {
      const a = ang(dev);
      ctx.save();
      ctx.shadowColor = col;
      ctx.shadowBlur = 8;
      ctx.strokeStyle = col;
      ctx.lineWidth = width;
      ctx.lineCap = 'round';
      ctx.beginPath();
      ctx.moveTo(cx, cy);
      ctx.lineTo(cx + Math.cos(a) * len, cy + Math.sin(a) * len);
      ctx.stroke();
      ctx.restore();
    };
    needle(rawDev, C.raw, R * 1.02, 2);
    needle(outDev, C.out, R * 0.9, 3);
    dot(ctx, cx, cy, 4, C.ink2);
    label(ctx, engaged ? 'HOLDING' : 'IDLE', w - 10, h - 12, engaged ? C.out : C.ink3, 10, 'right');
    label(ctx, `${vertical ? 'VERTICAL' : 'HORIZONTAL'} ×${GAUGE_MAG}`, 10, h - 12, C.ink3, 9, 'left');
  }

  // Mouse-drag practice
  const toStick = (e: ReactPointerEvent<HTMLCanvasElement>): Vec2 => {
    const p = plane.current;
    if (!p) return { x: 0, y: 0 };
    const r = e.currentTarget.getBoundingClientRect();
    const v = p.inv(e.clientX - r.left, e.clientY - r.top);
    const m = Math.hypot(v.x, v.y);
    return m > 1 ? { x: v.x / m, y: v.y / m } : v;
  };

  const suggestion = useMemo(() => axialSuggestion(attempts, profile.left_stick), [attempts, profile.left_stick]);
  const passRate = attempts.length ? attempts.filter((a) => a.passed).length / attempts.length : 0;
  const recent = attempts.slice(-12);

  return (
    <div className="grid gap-3 lg:grid-cols-[minmax(0,1fr)_340px]">
      <Card
        title="Cardinal precision"
        right={
          <div className="flex items-center gap-2">
            <Segmented
              size="sm"
              value={mode}
              onChange={switchMode}
              options={[
                { value: 'halfflip', label: <span className="flex items-center gap-1"><MoveVertical size={12} /> Half-Flip</span> },
                { value: 'stall', label: <span className="flex items-center gap-1"><MoveHorizontal size={12} /> Tornado Stall</span> },
              ]}
            />
            <Button variant="outline" onClick={() => switchMode(mode)} title="Reset drill">
              <RotateCcw size={13} />
            </Button>
          </div>
        }
      >
        <div className="grid gap-3 sm:grid-cols-[minmax(0,1fr)_minmax(0,0.62fr)]">
          <div ref={stickCv.wrapRef} className="flex justify-center">
            <canvas
              ref={stickCv.canvasRef}
              className="cursor-crosshair touch-none rounded-md select-none"
              onPointerDown={(e) => {
                e.currentTarget.setPointerCapture(e.pointerId);
                drag.current = { active: true, raw: toStick(e) };
              }}
              onPointerMove={(e) => drag.current.active && (drag.current.raw = toStick(e))}
              onPointerUp={() => (drag.current = { active: false, raw: { x: 0, y: 0 } })}
              onPointerCancel={() => (drag.current = { active: false, raw: { x: 0, y: 0 } })}
              aria-label="Stick plane. Drag to practise."
            />
          </div>
          <div className="flex flex-col gap-2">
            <div ref={gaugeCv.wrapRef} className="overflow-hidden rounded-md border border-line">
              <canvas ref={gaugeCv.canvasRef} aria-label="Axis alignment gauge" />
            </div>
            <div className="grid grid-cols-2 gap-2">
              <Metric label="Raw deviation" value={fmt(readout.rawDev)} unit="°" tone={toneFor(Math.abs(readout.rawDev))} />
              <Metric label="Output deviation" value={fmt(readout.outDev)} unit="°" tone={toneFor(Math.abs(readout.outDev))} />
              <Metric
                label="Output bleed"
                value={fmt(readout.outBleed * 100)}
                unit="%"
                tone={readout.outBleed <= DRILL.passBleed ? 'good' : 'bad'}
                hint="Orthogonal output component — anything above 2% tilts the dodge."
              />
              <Metric label="Streak" value={streak.cur} tone={streak.cur >= 5 ? 'good' : 'neutral'} hint={`Best ${streak.best}`} />
            </div>
          </div>
        </div>
        <p className="mt-2.5 text-[11px] leading-relaxed text-ink-3">
          {mode === 'halfflip'
            ? 'Pull the stick straight back (down) past the purple engage line, hold, release. Any sideways output tilts the backflip and ruins the half-flip.'
            : 'Push the stick fully left or right (air-roll + yaw for the tornado stall), hold, release. Vertical bleed pitches the car out of the stall.'}{' '}
          Drag the canvas to practise without a controller.
        </p>
      </Card>

      <div className="flex min-w-0 flex-col gap-3">
        <Card title="Results" right={<Pill tone={streak.best >= 5 ? 'good' : 'neutral'}>best streak {streak.best}</Pill>}>
          <div className="mb-3 grid grid-cols-3 gap-2">
            <Metric label="Attempts" value={attempts.length} />
            <Metric label="Pass rate" value={fmt(passRate * 100, 0)} unit="%" tone={passRate >= 0.8 ? 'good' : passRate >= 0.5 ? 'warn' : 'neutral'} />
            <Metric label="Streak" value={streak.cur} />
          </div>
          {recent.length ? (
            <ol className="space-y-1">
              {[...recent].reverse().map((a) => (
                <li key={a.id} className="num flex items-center gap-2 rounded border border-line bg-panel-2 px-2 py-1 text-[11px]">
                  {a.passed ? <Check size={13} className="text-out" /> : <X size={13} className="text-dodge" />}
                  <span className={cx('w-12', a.passed ? 'text-out' : 'text-dodge')}>{a.passed ? 'PASS' : 'FAIL'}</span>
                  <span className="text-ink-3">bleed {(a.max_output_bleed * 100).toFixed(1)}%</span>
                  <span className="text-ink-3">dev {a.mean_raw_deviation_deg.toFixed(1)}°</span>
                  <span className="ml-auto text-ink-3">{a.hold_ms.toFixed(0)}ms</span>
                </li>
              ))}
            </ol>
          ) : (
            <p className="text-[12px] text-ink-3">Hold a clean {mode === 'halfflip' ? 'back' : 'side'} pull to log an attempt.</p>
          )}
        </Card>
        <Card title="Axial snap">
          <div className="mb-2 flex items-center justify-between text-[12px] text-ink-2">
            <span>Current</span>
            <span className="num text-ink">
              {profile.left_stick.inner_shape} · axial {profile.left_stick.axial_deadzone.toFixed(2)}
            </span>
          </div>
          {suggestion ? (
            <SuggestionButton s={suggestion} onApply={(s) => onApplyStickPatch(s.patch)} />
          ) : (
            <p className="text-[12px] text-ink-3">
              {attempts.length ? 'Your current snap already matches the measured bleed.' : 'Log a few attempts to size a suggested axial snap.'}
            </p>
          )}
        </Card>
      </div>
    </div>
  );
}
