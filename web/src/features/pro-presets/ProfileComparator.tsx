// Side-by-side A/B comparator: two synchronized stick canvases driven by the same
// input, an Output_B − Output_A difference vector field, and a numeric delta table.

import { Gauge, Hand, Orbit, Radio, Ruler } from 'lucide-react';
import { useEffect, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react';
import { stickMapper } from '../../math/deadzone';
import type { Profile, Vec2 } from '../../math/types';
import { cx, Segmented } from '../../components/ui';
import { clampToUnitDisk, PALETTE, prepareCanvas, rgba, useSquareSize, viewTransform } from './canvasKit';
import { diffColor, diffField, liveCompare, staticCompare, stickGeometry, type StickGeometry } from './heatmapMath';

export type InputMode = 'live' | 'drag' | 'sweep';

const EXTENT = 1.12;

function useStickDrag(extent: number, onDrag: (p: Vec2) => void) {
  const dragging = useRef(false);
  const toStick = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const t = viewTransform(rect.width, extent);
    return clampToUnitDisk(t.toStick(e.clientX - rect.left, e.clientY - rect.top));
  };
  return {
    onPointerDown: (e: ReactPointerEvent<HTMLCanvasElement>) => {
      dragging.current = true;
      e.currentTarget.setPointerCapture(e.pointerId);
      onDrag(toStick(e));
    },
    onPointerMove: (e: ReactPointerEvent<HTMLCanvasElement>) => {
      if (dragging.current) onDrag(toStick(e));
    },
    onPointerUp: (e: ReactPointerEvent<HTMLCanvasElement>) => {
      dragging.current = false;
      if (e.currentTarget.hasPointerCapture(e.pointerId)) e.currentTarget.releasePointerCapture(e.pointerId);
    },
  };
}

function drawBackdrop(ctx: CanvasRenderingContext2D, size: number, extent: number) {
  const { X, Y, k } = viewTransform(size, extent);
  const c = size / 2;
  ctx.clearRect(0, 0, size, size);
  const bg = ctx.createRadialGradient(c, c, 0, c, c, c * 1.15);
  bg.addColorStop(0, '#0d131b');
  bg.addColorStop(1, '#07090d');
  ctx.fillStyle = bg;
  ctx.fillRect(0, 0, size, size);
  ctx.lineWidth = 1;
  for (let i = -10; i <= 10; i++) {
    const v = i / 10;
    ctx.strokeStyle = i % 5 === 0 ? PALETTE.axis : PALETTE.grid;
    ctx.beginPath();
    ctx.moveTo(X(v), Y(-extent));
    ctx.lineTo(X(v), Y(extent));
    ctx.moveTo(X(-extent), Y(v));
    ctx.lineTo(X(extent), Y(v));
    ctx.stroke();
  }
  ctx.strokeStyle = PALETTE.gate;
  ctx.beginPath();
  ctx.arc(X(0), Y(0), k, 0, Math.PI * 2);
  ctx.stroke();
  ctx.setLineDash([3, 4]);
  ctx.strokeRect(X(-1), Y(1), 2 * k, 2 * k);
  ctx.setLineDash([]);
}

function polyline(ctx: CanvasRenderingContext2D, pts: Vec2[], X: (v: number) => number, Y: (v: number) => number, close = false) {
  ctx.beginPath();
  pts.forEach((p, i) => (i ? ctx.lineTo(X(p.x), Y(p.y)) : ctx.moveTo(X(p.x), Y(p.y))));
  if (close) ctx.closePath();
}

interface StickPaneProps {
  title: string;
  badge: string;
  accent: string;
  profile: Profile;
  geometry: StickGeometry;
  raw: Vec2;
  trail: Vec2[];
  onDrag: (p: Vec2) => void;
}

function StickPane({ title, badge, accent, profile, geometry, raw, trail, onDrag }: StickPaneProps) {
  const wrap = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const size = useSquareSize(wrap);
  const map = useMemo(() => stickMapper(profile.left_stick), [profile.left_stick]);
  const drag = useStickDrag(EXTENT, onDrag);
  const out = map(raw.x, raw.y);

  useEffect(() => {
    const cv = canvas.current;
    if (!cv) return;
    const ctx = prepareCanvas(cv, size);
    if (!ctx) return;
    const { X, Y } = viewTransform(size, EXTENT);
    drawBackdrop(ctx, size, EXTENT);

    // Zero-output deadzone region (raw space)
    polyline(ctx, geometry.deadzone, X, Y, true);
    ctx.fillStyle = 'rgba(148,163,184,0.14)';
    ctx.fill();
    ctx.strokeStyle = 'rgba(148,163,184,0.48)';
    ctx.stroke();

    // Warped grid (output space)
    ctx.strokeStyle = rgba(accent, 0.18);
    ctx.lineWidth = 1;
    for (const line of geometry.warped) {
      polyline(ctx, line, X, Y);
      ctx.stroke();
    }
    // Effective output gate
    ctx.strokeStyle = rgba(accent, 0.85);
    ctx.lineWidth = 1.6;
    polyline(ctx, geometry.gate, X, Y, true);
    ctx.stroke();

    // Trail (output)
    trail.forEach((p, i) => {
      const o = map(p.x, p.y);
      ctx.fillStyle = rgba(accent, ((i + 1) / trail.length) * 0.45);
      ctx.beginPath();
      ctx.arc(X(o.x), Y(o.y), 1.6, 0, Math.PI * 2);
      ctx.fill();
    });

    // Raw → output link
    ctx.strokeStyle = 'rgba(213,221,232,0.35)';
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(X(raw.x), Y(raw.y));
    ctx.lineTo(X(out.x), Y(out.y));
    ctx.stroke();
    // Raw reticle
    ctx.strokeStyle = PALETTE.raw;
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    ctx.arc(X(raw.x), Y(raw.y), 5, 0, Math.PI * 2);
    ctx.stroke();
    // Output dot
    ctx.shadowColor = accent;
    ctx.shadowBlur = 10;
    ctx.fillStyle = accent;
    ctx.beginPath();
    ctx.arc(X(out.x), Y(out.y), 4.5, 0, Math.PI * 2);
    ctx.fill();
    ctx.shadowBlur = 0;
  }, [size, geometry, raw, trail, map, out.x, out.y, accent]);

  const deg = Math.hypot(out.x, out.y) > 0.001 ? `${(((Math.atan2(out.y, out.x) * 180) / Math.PI + 360) % 360).toFixed(1)}°` : '—';

  return (
    <div className="flex min-w-0 flex-col gap-2">
      <div className="flex items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-2">
          <span className="rounded px-1.5 py-[1px] text-[10px] font-bold text-obsidian" style={{ background: accent }}>
            {badge}
          </span>
          <span className="truncate text-[12px] font-medium text-ink" title={profile.name}>
            {title}
          </span>
        </div>
        <span className="num shrink-0 text-[10px] text-ink-3">
          {profile.left_stick.inner_shape} → {profile.left_stick.outer_shape}
        </span>
      </div>
      <div ref={wrap} className="aspect-square w-full overflow-hidden rounded-lg border border-line">
        <canvas ref={canvas} className="block cursor-crosshair touch-none" {...drag} aria-label={`${title} stick visualizer`} />
      </div>
      <div className="grid grid-cols-3 gap-1 text-[10px]">
        <Readout label="out x" value={out.x.toFixed(3)} />
        <Readout label="out y" value={out.y.toFixed(3)} />
        <Readout label="|out|" value={Math.hypot(out.x, out.y).toFixed(3)} />
      </div>
      <div className="num rounded-md border border-line bg-panel-2 px-2 py-1 text-center text-[10px] text-ink-3">
        Angle {deg} · Curve {profile.left_stick.response_curve}
      </div>
    </div>
  );
}

function Readout({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-baseline justify-between rounded border border-line bg-panel-2 px-1.5 py-[3px]">
      <span className="text-ink-3">{label}</span>
      <span className="num text-ink">{value}</span>
    </div>
  );
}

function DiffFieldCanvas({ a, b, raw, onDrag }: { a: Profile; b: Profile; raw: Vec2; onDrag: (p: Vec2) => void }) {
  const wrap = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const size = useSquareSize(wrap);
  const [auto, setAuto] = useState(true);
  const field = useMemo(() => diffField(a.left_stick, b.left_stick, 17), [a.left_stick, b.left_stick]);
  const live = liveCompare(a, b, raw);
  const drag = useStickDrag(EXTENT, onDrag);
  const spacing = 2 / 16;
  const scale = auto ? (field.maxMag > 1e-6 ? Math.min(12, (spacing * 0.95) / field.maxMag) : 1) : 1;

  useEffect(() => {
    const cv = canvas.current;
    if (!cv) return;
    const ctx = prepareCanvas(cv, size);
    if (!ctx) return;
    const { X, Y } = viewTransform(size, EXTENT);
    drawBackdrop(ctx, size, EXTENT);
    ctx.strokeStyle = 'rgba(148,163,184,0.10)';
    ctx.setLineDash([2, 5]);
    ctx.beginPath();
    ctx.moveTo(X(-1), Y(-1));
    ctx.lineTo(X(1), Y(1));
    ctx.moveTo(X(-1), Y(1));
    ctx.lineTo(X(1), Y(-1));
    ctx.stroke();
    ctx.setLineDash([]);

    const arrow = (x: number, y: number, dx: number, dy: number, color: string, width: number) => {
      const x0 = X(x);
      const y0 = Y(y);
      const x1 = X(x + dx * scale);
      const y1 = Y(y + dy * scale);
      const len = Math.hypot(x1 - x0, y1 - y0);
      if (len < 1.2) {
        ctx.fillStyle = color;
        ctx.beginPath();
        ctx.arc(x0, y0, 1.3, 0, Math.PI * 2);
        ctx.fill();
        return;
      }
      ctx.strokeStyle = color;
      ctx.fillStyle = color;
      ctx.lineWidth = width;
      ctx.beginPath();
      ctx.moveTo(x0, y0);
      ctx.lineTo(x1, y1);
      ctx.stroke();
      const head = Math.min(6, Math.max(3, len * 0.35));
      const ang = Math.atan2(y1 - y0, x1 - x0);
      ctx.beginPath();
      ctx.moveTo(x1, y1);
      ctx.lineTo(x1 - head * Math.cos(ang - 0.45), y1 - head * Math.sin(ang - 0.45));
      ctx.lineTo(x1 - head * Math.cos(ang + 0.45), y1 - head * Math.sin(ang + 0.45));
      ctx.closePath();
      ctx.fill();
    };

    for (const v of field.vectors) arrow(v.x, v.y, v.dx, v.dy, diffColor(v.mag), 1.25);

    ctx.strokeStyle = PALETTE.raw;
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    ctx.arc(X(raw.x), Y(raw.y), 5, 0, Math.PI * 2);
    ctx.stroke();
    ctx.shadowColor = '#ffffff';
    ctx.shadowBlur = 8;
    arrow(raw.x, raw.y, live.delta.x, live.delta.y, '#f8fafc', 2);
    ctx.shadowBlur = 0;
  }, [size, field, raw, live.delta.x, live.delta.y, scale]);

  return (
    <div className="flex min-w-0 flex-col gap-2">
      <div className="flex items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-2">
          <span className="rounded bg-rl px-1.5 py-[1px] text-[10px] font-bold text-obsidian">B − A</span>
          <span className="truncate text-[12px] font-medium text-ink">Difference vector field</span>
        </div>
        <button
          type="button"
          onClick={() => setAuto((v) => !v)}
          className="num shrink-0 rounded border border-line px-1.5 py-[1px] text-[10px] text-ink-2 hover:border-line-2 hover:text-ink"
          title="Toggle between auto-scaled arrows and true 1:1 displacement"
        >
          {auto ? `auto ×${scale.toFixed(1)}` : 'true 1:1'}
        </button>
      </div>
      <div ref={wrap} className="aspect-square w-full overflow-hidden rounded-lg border border-line">
        <canvas ref={canvas} className="block cursor-crosshair touch-none" {...drag} aria-label="Difference vector field" />
      </div>
      <div className="grid grid-cols-3 gap-1 text-[10px]">
        <Readout label="Δx" value={live.delta.x.toFixed(3)} />
        <Readout label="Δy" value={live.delta.y.toFixed(3)} />
        <Readout label="|Δ|" value={Math.hypot(live.delta.x, live.delta.y).toFixed(3)} />
      </div>
      <div className="flex items-center gap-2 rounded-md border border-line bg-panel-2 px-2 py-1 text-[10px] text-ink-3">
        <span>|Δ|</span>
        <span
          className="h-[6px] flex-1 rounded-full"
          style={{ background: `linear-gradient(to right, ${diffColor(0)}, ${diffColor(0.04)}, ${diffColor(0.12)}, ${diffColor(0.3)})` }}
        />
        <span className="num">0 · .12 · .30+</span>
      </div>
    </div>
  );
}

const f3 = (v: number) => v.toFixed(3);
const sgn = (v: number, d = 3) => `${v > 0 ? '+' : v < 0 ? '−' : '±'}${Math.abs(v).toFixed(d)}`;
const pc = (v: number) => `${(v * 100).toFixed(1)}%`;

function DeltaTable({ a, b, raw }: { a: Profile; b: Profile; raw: Vec2 }) {
  const st = useMemo(() => staticCompare(a, b), [a, b]);
  const live = liveCompare(a, b, raw);
  const magA = Math.hypot(live.outA.x, live.outA.y);
  const magB = Math.hypot(live.outB.x, live.outB.y);
  const rows: { label: string; a: string; b: string; d: string; hot?: boolean }[] = [
    { label: 'Diagonal 45° reach', a: f3(st.diagA), b: f3(st.diagB), d: sgn(st.diagB - st.diagA), hot: Math.abs(st.diagB - st.diagA) > 0.05 },
    { label: 'Cardinal 0° reach', a: f3(st.cardinalA), b: f3(st.cardinalB), d: sgn(st.cardinalB - st.cardinalA) },
    { label: 'Deadzone area (% of disk)', a: pc(st.deadzoneAreaA), b: pc(st.deadzoneAreaB), d: `${sgn((st.deadzoneAreaB - st.deadzoneAreaA) * 100, 1)} pt` },
    { label: 'Live output X', a: f3(live.outA.x), b: f3(live.outB.x), d: sgn(live.delta.x), hot: Math.abs(live.delta.x) > 0.1 },
    { label: 'Live output Y', a: f3(live.outA.y), b: f3(live.outB.y), d: sgn(live.delta.y), hot: Math.abs(live.delta.y) > 0.1 },
    { label: 'Live output magnitude', a: f3(magA), b: f3(magB), d: sgn(magB - magA), hot: Math.abs(magB - magA) > 0.1 },
  ];
  return (
    <div className="overflow-hidden rounded-lg border border-line">
      <table className="w-full text-[11px]">
        <thead className="bg-panel-2 text-ink-3">
          <tr>
            <th className="px-2.5 py-1.5 text-left font-semibold tracking-wider uppercase">Metric</th>
            <th className="px-2.5 py-1.5 text-right font-semibold text-out">A</th>
            <th className="px-2.5 py-1.5 text-right font-semibold text-ring">B</th>
            <th className="px-2.5 py-1.5 text-right font-semibold">Δ (B−A)</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((r) => (
            <tr key={r.label} className="border-t border-line">
              <td className="px-2.5 py-1 text-ink-2">{r.label}</td>
              <td className="num px-2.5 py-1 text-right text-ink">{r.a}</td>
              <td className="num px-2.5 py-1 text-right text-ink">{r.b}</td>
              <td className={cx('num px-2.5 py-1 text-right', r.hot ? 'text-rl' : 'text-ink-3')}>{r.d}</td>
            </tr>
          ))}
          <tr className="border-t border-line bg-panel-2/60">
            <td className="px-2.5 py-1 text-ink-2">Max |ΔOutput| (41×41)</td>
            <td colSpan={2} className="num px-2.5 py-1 text-right text-ink-3">
              at ({st.maxDeltaAt.x.toFixed(2)}, {st.maxDeltaAt.y.toFixed(2)}) · mean {f3(st.meanDelta)}
            </td>
            <td className={cx('num px-2.5 py-1 text-right font-semibold', st.maxDelta > 0.12 ? 'text-dodge' : st.maxDelta > 0.04 ? 'text-rl' : 'text-ink-3')}>
              {f3(st.maxDelta)}
            </td>
          </tr>
        </tbody>
      </table>
    </div>
  );
}

export interface ProfileComparatorProps {
  a: Profile;
  b: Profile;
  raw: Vec2;
  trail: Vec2[];
  inputMode: InputMode;
  onInputModeChange: (m: InputMode) => void;
  onDrag: (p: Vec2) => void;
}

export function ProfileComparator({ a, b, raw, trail, inputMode, onInputModeChange, onDrag }: ProfileComparatorProps) {
  const geoA = useMemo(() => stickGeometry(a.left_stick), [a.left_stick]);
  const geoB = useMemo(() => stickGeometry(b.left_stick), [b.left_stick]);
  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2 text-[11px] text-ink-3">
          <Ruler size={13} className="text-ink-2" />
          <span>
            Same input drives all three views. Drag any canvas to probe a point; <span className="text-raw">cyan</span> = raw stick.
          </span>
        </div>
        <div className="w-[260px]">
          <Segmented<InputMode>
            size="sm"
            value={inputMode}
            onChange={onInputModeChange}
            accent="raw"
            options={[
              { value: 'live', label: <span className="inline-flex items-center gap-1"><Radio size={11} /> Live</span>, hint: 'Follow the live left stick' },
              { value: 'drag', label: <span className="inline-flex items-center gap-1"><Hand size={11} /> Drag</span>, hint: 'Probe with the mouse' },
              { value: 'sweep', label: <span className="inline-flex items-center gap-1"><Orbit size={11} /> Sweep</span>, hint: 'Animated 360° sweep demo' },
            ]}
          />
        </div>
      </div>
      <div className="grid grid-cols-1 gap-4 md:grid-cols-3">
        <StickPane title={a.name} badge="A · ACTIVE" accent={PALETTE.out} profile={a} geometry={geoA} raw={raw} trail={trail} onDrag={onDrag} />
        <StickPane title={b.name} badge="B · COMPARE" accent={PALETTE.b} profile={b} geometry={geoB} raw={raw} trail={trail} onDrag={onDrag} />
        <DiffFieldCanvas a={a} b={b} raw={raw} onDrag={onDrag} />
      </div>
      <div className="flex items-center gap-2 text-[11px] text-ink-3">
        <Gauge size={13} className="text-ink-2" />
        <span>Live numerical deltas at raw ({raw.x.toFixed(2)}, {raw.y.toFixed(2)})</span>
      </div>
      <DeltaTable a={a} b={b} raw={raw} />
    </div>
  );
}
