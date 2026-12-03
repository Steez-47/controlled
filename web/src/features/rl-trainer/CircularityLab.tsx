// 360° stick circularity & resting-drift lab with one-click calibration.

import { CircleDot, Orbit, Pause, RotateCcw, Sparkles, Timer } from 'lucide-react';
import { useMemo, useRef, useState } from 'react';
import { Button, cx } from '../../components/ui';
import type { Profile, Vec2 } from '../../math/types';
import { C, dot, label, makePlane, rgba, wedge } from './canvasKit';
import {
  SECTOR_COUNT,
  addReachSample,
  analyzeCircularity,
  createReachCapture,
  demoStickData,
  restStats,
  sectorAngle,
  toCalibration,
  type RestStats,
} from './circularityMath';
import { useAnimationFrame, useHiDpiCanvas, useLatest } from './hooks';
import { Card, Metric, Pill, fmt, type Tone } from './TrainerUi';
import type { CalibrationConfig } from './types';

interface Props {
  profile: Profile;
  liveLeftRaw: Vec2;
  onApplyCalibration: (cal: CalibrationConfig, suggestedInnerDz?: number, suggestedOuterDz?: number) => void;
}

type RestPhase = { kind: 'idle' } | { kind: 'countdown'; until: number } | { kind: 'manual' };

const REST_MS = 3000;
const EXTENT = 1.22;
const SECTOR = (Math.PI * 2) / SECTOR_COUNT;

export function CircularityLab({ profile, liveLeftRaw, onApplyCalibration }: Props) {
  const [sweeping, setSweeping] = useState(false);
  const [restPhase, setRestPhase] = useState<RestPhase>({ kind: 'idle' });
  const [rest, setRest] = useState<RestStats | null>(null);
  const [version, setVersion] = useState(0);
  const [countdown, setCountdown] = useState(0);
  const [applied, setApplied] = useState(false);
  const { wrapRef, canvasRef, begin } = useHiDpiCanvas(1, 480);

  const capture = useRef(createReachCapture());
  const restSamples = useRef<Vec2[]>([]);
  const dirty = useRef(false);
  const lastBump = useRef(0);

  const report = useMemo(
    () => analyzeCircularity(capture.current, rest),
    // `capture` is a mutable ref; `version` is bumped whenever it changes.
    [version, rest],
  );
  const live = useLatest({ liveLeftRaw, sweeping, restPhase, report });

  const finishRest = () => {
    setRest(restStats(restSamples.current));
    setRestPhase({ kind: 'idle' });
    setApplied(false);
  };

  useAnimationFrame((now) => {
    const L = live.current;
    const raw = L.liveLeftRaw;
    const ph = L.restPhase;
    if (ph.kind !== 'idle') {
      restSamples.current.push({ x: raw.x, y: raw.y });
      if (ph.kind === 'countdown') {
        const left = Math.max(0, ph.until - now);
        setCountdown(Math.ceil(left / 1000));
        if (left <= 0) finishRest();
      }
    }
    if (L.sweeping && addReachSample(capture.current, raw)) dirty.current = true;
    if (dirty.current && now - lastBump.current > 100) {
      dirty.current = false;
      lastBump.current = now;
      setVersion((v) => v + 1);
      setApplied(false);
    }
    draw(raw, L.report, L.sweeping);
  });

  function draw(raw: Vec2, rep: typeof report, active: boolean) {
    const f = begin();
    if (!f) return;
    const { ctx, w, h } = f;
    const p = makePlane(w, h, EXTENT);
    const bg = ctx.createRadialGradient(p.cx, p.cy, 0, p.cx, p.cy, p.size * 0.6);
    bg.addColorStop(0, '#0d131b');
    bg.addColorStop(1, '#07090d');
    ctx.fillStyle = bg;
    ctx.fillRect(0, 0, w, h);

    // Polar grid: rings + 30° spokes
    ctx.lineWidth = 1;
    for (const r of [0.25, 0.5, 0.75, 1.1]) {
      ctx.strokeStyle = C.grid;
      ctx.beginPath();
      ctx.arc(p.cx, p.cy, r * p.k, 0, Math.PI * 2);
      ctx.stroke();
    }
    for (let a = 0; a < 360; a += 30) {
      const t = (a * Math.PI) / 180;
      ctx.strokeStyle = a % 90 === 0 ? C.axis : C.grid;
      ctx.beginPath();
      ctx.moveTo(p.X(0), p.Y(0));
      ctx.lineTo(p.X(Math.cos(t) * 1.15), p.Y(Math.sin(t) * 1.15));
      ctx.stroke();
    }

    // Per-sector error wedges between the ideal circle and measured reach
    const radii = rep.sector_max_radii;
    for (let i = 0; i < SECTOR_COUNT; i++) {
      const r = radii[i];
      if (r <= 0) continue;
      const a0 = i * SECTOR;
      const a1 = a0 + SECTOR;
      const err = Math.min(1, Math.abs(r - 1) / 0.12);
      wedge(ctx, p, a0, a1, Math.min(r, 1), Math.max(r, 1));
      ctx.fillStyle = rgba(r < 1 ? C.rl : C.raw, 0.25 + 0.6 * err);
      ctx.fill();
    }

    // Ideal unit circle
    ctx.strokeStyle = rgba(C.ink, 0.55);
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    ctx.arc(p.cx, p.cy, p.k, 0, Math.PI * 2);
    ctx.stroke();

    const polyline = (rs: number[], color: string, dash: number[] = [], width = 1.5) => {
      ctx.setLineDash(dash);
      ctx.strokeStyle = color;
      ctx.lineWidth = width;
      ctx.beginPath();
      let pen = false;
      for (let k = 0; k <= SECTOR_COUNT; k++) {
        const i = k % SECTOR_COUNT;
        const r = rs[i];
        if (r <= 0) {
          pen = false;
          continue;
        }
        const a = sectorAngle(i);
        const x = p.X(Math.cos(a) * r);
        const y = p.Y(Math.sin(a) * r);
        if (pen) ctx.lineTo(x, y);
        else ctx.moveTo(x, y);
        pen = true;
      }
      ctx.stroke();
      ctx.setLineDash([]);
    };
    polyline(radii, rgba('#ffffff', 0.8));
    if (rep.coverage_pct > 0) polyline(rep.calibrated_radii, rgba(C.out, 0.9), [5, 4], 1.25);

    // Coverage ring
    for (let i = 0; i < SECTOR_COUNT; i++) {
      ctx.strokeStyle = radii[i] > 0 ? rgba(C.ring, 0.85) : rgba(C.line2, 0.8);
      ctx.lineWidth = 3;
      ctx.beginPath();
      ctx.arc(p.cx, p.cy, 1.17 * p.k, -(i + 1) * SECTOR + 0.01, -i * SECTOR - 0.01);
      ctx.stroke();
    }

    // Rest center + jitter (centered plot ⇒ origin is the rest center); live dot relative to it
    const cx = rep.rest_center_x;
    const cy = rep.rest_center_y;
    if (rest) {
      ctx.strokeStyle = rgba(C.dodge, 0.9);
      ctx.lineWidth = 1.25;
      ctx.beginPath();
      ctx.arc(p.X(0), p.Y(0), Math.max(2, rep.rest_jitter_radius * p.k), 0, Math.PI * 2);
      ctx.stroke();
      // Where (0,0) sits relative to the resting center = the drift vector
      ctx.strokeStyle = rgba(C.dodge, 0.6);
      ctx.beginPath();
      ctx.moveTo(p.X(0), p.Y(0));
      ctx.lineTo(p.X(-cx), p.Y(-cy));
      ctx.stroke();
      dot(ctx, p.X(-cx), p.Y(-cy), 2.5, C.dodge);
    }
    dot(ctx, p.X(raw.x - cx), p.Y(raw.y - cy), 5.5, C.raw, 12);

    // Rest-cloud inset (×10)
    if (restSamples.current.length) {
      const S = Math.min(96, p.size * 0.2);
      const ix = w - S - 10;
      const iy = h - S - 10;
      ctx.fillStyle = 'rgba(12,16,22,0.92)';
      ctx.strokeStyle = C.line2;
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.roundRect(ix, iy, S, S, 6);
      ctx.fill();
      ctx.stroke();
      const zoom = (S / 2 / 0.1) * 0.9; // ±0.1 stick units
      const ox = ix + S / 2;
      const oy = iy + S / 2;
      ctx.strokeStyle = C.axis;
      ctx.beginPath();
      ctx.moveTo(ix + 4, oy);
      ctx.lineTo(ix + S - 4, oy);
      ctx.moveTo(ox, iy + 4);
      ctx.lineTo(ox, iy + S - 4);
      ctx.stroke();
      ctx.fillStyle = rgba(C.dodge, 0.55);
      const pts = restSamples.current;
      for (let i = Math.max(0, pts.length - 400); i < pts.length; i++) {
        const q = pts[i];
        ctx.fillRect(ox + Math.max(-0.1, Math.min(0.1, q.x)) * zoom - 1, oy - Math.max(-0.1, Math.min(0.1, q.y)) * zoom - 1, 2, 2);
      }
      if (rest) dot(ctx, ox + rest.center_x * zoom, oy - rest.center_y * zoom, 3, '#ffffff');
      label(ctx, 'REST ×10', ix + S / 2, iy + 9, C.ink3, 8);
    }

    label(ctx, active ? '● SWEEPING — rotate the stick slowly around the gate' : '', 12, 16, C.ring, 10, 'left');
    label(ctx, 'under-reach', 12, h - 30, C.rl, 10, 'left');
    label(ctx, 'over-reach', 12, h - 16, C.raw, 10, 'left');
  }

  const startCountdown = () => {
    restSamples.current = [];
    setRestPhase({ kind: 'countdown', until: performance.now() + REST_MS });
    setCountdown(3);
  };
  const toggleManual = () => {
    if (restPhase.kind === 'manual') finishRest();
    else {
      restSamples.current = [];
      setRestPhase({ kind: 'manual' });
    }
  };
  const resetAll = () => {
    capture.current = createReachCapture();
    restSamples.current = [];
    setRest(null);
    setSweeping(false);
    setRestPhase({ kind: 'idle' });
    setVersion((v) => v + 1);
    setApplied(false);
  };
  const loadDemo = () => {
    const d = demoStickData();
    capture.current = d.capture;
    restSamples.current = d.rest;
    setRest(restStats(d.rest));
    setSweeping(false);
    setVersion((v) => v + 1);
    setApplied(false);
  };

  const rec = report.recommended_calibration;
  const canApply = report.coverage_pct >= 50 || rest !== null;
  const errTone = (v: number): Tone => (v <= 2 ? 'good' : v <= 5 ? 'warn' : 'bad');
  const cur = profile.left_stick;
  const capturingRest = restPhase.kind !== 'idle';

  return (
    <div className="grid gap-3 lg:grid-cols-[minmax(0,1fr)_340px]">
      <Card
        title="72-sector polar reach"
        right={
          <div className="flex items-center gap-2">
            <Button variant="ghost" onClick={loadDemo} title="Load a synthetic worn stick">
              <Sparkles size={13} /> Demo stick
            </Button>
            <Button variant="outline" onClick={resetAll} title="Clear all captured data">
              <RotateCcw size={13} />
            </Button>
          </div>
        }
      >
        <div ref={wrapRef} className="flex justify-center">
          <canvas ref={canvasRef} className="rounded-md" aria-label="Polar plot of stick reach per 5° sector vs the ideal unit circle" />
        </div>
        <div className="mt-2.5 flex flex-wrap items-center gap-3 text-[11px] text-ink-3">
          <span className="flex items-center gap-1.5">
            <span className="inline-block h-[2px] w-4 bg-white/80" /> measured
          </span>
          <span className="flex items-center gap-1.5">
            <span className="inline-block h-0 w-4 border-t border-dashed border-out" /> after recommended calibration
          </span>
          <span className="flex items-center gap-1.5">
            <span className="inline-block h-2 w-2 rounded-full border border-dodge" /> rest jitter (99th pct)
          </span>
        </div>
      </Card>

      <div className="flex min-w-0 flex-col gap-3">
        <Card title="1 · Resting drift" right={rest && <Pill tone={rest.jitter_radius < 0.02 ? 'good' : 'warn'}>{rest.samples} samples</Pill>}>
          <p className="mb-2 text-[12px] text-ink-3">Let go of the stick completely, then capture.</p>
          <div className="flex gap-2">
            <Button variant="outline" onClick={startCountdown} disabled={capturingRest} className="flex-1">
              <Timer size={13} /> {restPhase.kind === 'countdown' ? `Capturing… ${countdown}` : 'Capture 3 s'}
            </Button>
            <Button variant={restPhase.kind === 'manual' ? 'solid' : 'outline'} onClick={toggleManual} disabled={restPhase.kind === 'countdown'} className="flex-1">
              {restPhase.kind === 'manual' ? <Pause size={13} /> : <CircleDot size={13} />}
              {restPhase.kind === 'manual' ? 'Stop' : 'Manual'}
            </Button>
          </div>
          {rest && (
            <div className="mt-2 grid grid-cols-2 gap-2">
              <Metric label="Rest center" value={`${fmt(rest.center_x, 3)}, ${fmt(rest.center_y, 3)}`} />
              <Metric label="Rest drift" value={fmt(report.rest_drift * 100, 1)} unit="%" tone={report.rest_drift < 0.02 ? 'good' : report.rest_drift < 0.05 ? 'warn' : 'bad'} hint={`Jitter radius ${fmt(rest.jitter_radius, 4)}`} />
            </div>
          )}
        </Card>

        <Card title="2 · 360° sweep" right={<Pill tone={report.coverage_pct >= 95 ? 'good' : report.coverage_pct >= 50 ? 'warn' : 'neutral'}>{fmt(report.coverage_pct, 0)}% covered</Pill>}>
          <Button variant={sweeping ? 'solid' : 'outline'} onClick={() => setSweeping((s) => !s)} className="mb-2 w-full">
            {sweeping ? <Pause size={13} /> : <Orbit size={13} />}
            {sweeping ? 'Stop sweep' : 'Start sweep — roll the stick around the edge'}
          </Button>
          <div className="grid grid-cols-2 gap-2">
            <Metric label="Avg circularity error" value={fmt(report.avg_error_pct)} unit="%" tone={report.coverage_pct ? errTone(report.avg_error_pct) : 'neutral'} />
            <Metric label="Max error" value={fmt(report.max_error_pct)} unit="%" tone={report.coverage_pct ? errTone(report.max_error_pct / 2) : 'neutral'} />
            <Metric label="Coverage" value={fmt(report.coverage_pct, 0)} unit="%" />
            <Metric label="After calibration" value={fmt(report.calibrated_avg_error_pct)} unit="%" tone={report.coverage_pct ? errTone(report.calibrated_avg_error_pct) : 'neutral'} />
          </div>
        </Card>

        <Card title="3 · Recommendation">
          <table className="num mb-3 w-full text-[11px]">
            <thead>
              <tr className="text-ink-3">
                <th className="py-0.5 text-left font-normal" />
                <th className="py-0.5 text-right font-normal">current</th>
                <th className="py-0.5 text-right font-normal">optimal</th>
              </tr>
            </thead>
            <tbody>
              {(
                [
                  ['center x', cur.calibration.center_x, rec.center_x],
                  ['center y', cur.calibration.center_y, rec.center_y],
                  ['scale +x', cur.calibration.scale_pos_x, rec.scale_pos_x],
                  ['scale −x', cur.calibration.scale_neg_x, rec.scale_neg_x],
                  ['scale +y', cur.calibration.scale_pos_y, rec.scale_pos_y],
                  ['scale −y', cur.calibration.scale_neg_y, rec.scale_neg_y],
                  ['inner dz', cur.inner_deadzone, rec.recommended_inner_deadzone],
                  ['outer dz', cur.outer_deadzone, rec.recommended_outer_deadzone],
                ] as const
              ).map(([k, a, b]) => (
                <tr key={k} className="border-t border-line">
                  <td className="py-0.5 text-ink-2">{k}</td>
                  <td className="py-0.5 text-right text-ink-3">{a.toFixed(3)}</td>
                  <td className={cx('py-0.5 text-right', Math.abs(a - b) > 0.0005 ? 'text-out' : 'text-ink-2')}>{b.toFixed(3)}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <button
            type="button"
            disabled={!canApply}
            onClick={() => {
              onApplyCalibration(toCalibration(rec), rec.recommended_inner_deadzone, rec.recommended_outer_deadzone);
              setApplied(true);
            }}
            className={cx(
              'flex w-full items-center justify-center gap-2 rounded-md px-3 py-2.5 text-[13px] font-semibold transition',
              'bg-out text-obsidian shadow-[0_0_24px_-6px_var(--color-out)] hover:brightness-110',
              'disabled:cursor-not-allowed disabled:opacity-40 disabled:shadow-none',
            )}
          >
            <Sparkles size={15} />
            {applied ? 'Applied ✓' : 'Apply Optimal Calibration & Inner/Outer Deadzone'}
          </button>
          {!canApply && <p className="mt-1.5 text-[11px] text-ink-3">Capture resting drift or sweep at least 50% of the gate first.</p>}
        </Card>
      </div>
    </div>
  );
}
