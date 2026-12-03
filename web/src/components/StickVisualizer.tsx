// High-DPI dual-stick 2D deadzone visualizer: gate, warped coordinate grid,
// all 8 inner deadzone shapes, all 6 outer boundary shapes, angle-snap wedges,
// anti-deadzone floor overlay, outer ring, live reticles + trails, and drag-to-test input.

import { Crosshair, Grid3x3, Lock, Orbit, ShieldAlert, Unlock } from 'lucide-react';
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent, type ReactNode } from 'react';
import { deadzoneParams, processStick, stickMapper } from '../math/deadzone';
import type { StickConfig, StickTelemetry, Vec2 } from '../math/types';
import { circularity, CIRC_BINS } from '../hooks/circularity';
import type { StickId, Studio } from '../hooks/useControllerStudio';
import { cx, fx, pct } from './ui';

const C = {
  raw: '#22d3ee',
  out: '#34d399',
  adz: '#f59e0b',
  snap: '#38bdf8',
  diagSnap: '#c084fc',
  ring: '#c084fc',
  gate: '#3a4657',
  grid: '#151c26',
  axis: '#222c39',
  ink: '#8f9cb0',
};
const EXTENT = 1.14;
const TRAIL = 46;

const rgba = (hex: string, a: number) => {
  const n = parseInt(hex.slice(1), 16);
  return `rgba(${(n >> 16) & 255},${(n >> 8) & 255},${n & 255},${a})`;
};

/** Undo stage-1 calibration: calibrated space → raw space (for drawing deadzones on the raw plane). */
function inverseCalibrate(p: Vec2, cfg: StickConfig): Vec2 {
  let { x, y } = p;
  if (cfg.invert_y) y = -y;
  if (cfg.invert_x) x = -x;
  if (cfg.swap_axes) [x, y] = [y, x];
  if (cfg.rotation_deg !== 0) {
    const r = (-cfg.rotation_deg * Math.PI) / 180;
    const c = Math.cos(r);
    const s = Math.sin(r);
    [x, y] = [x * c - y * s, x * s + y * c];
  }
  const cal = cfg.calibration;
  x *= x >= 0 ? cal.scale_pos_x : cal.scale_neg_x;
  y *= y >= 0 ? cal.scale_pos_y : cal.scale_neg_y;
  return { x: x + cal.center_x, y: y + cal.center_y };
}

const circlePts = (r: number, n = 128): Vec2[] =>
  Array.from({ length: n }, (_, i) => ({ x: r * Math.cos((i / n) * 2 * Math.PI), y: r * Math.sin((i / n) * 2 * Math.PI) }));

const ellipsePts = (rx: number, ry: number, p = 2, n = 160): Vec2[] =>
  Array.from({ length: n }, (_, i) => {
    const a = (i / n) * 2 * Math.PI;
    const c = Math.cos(a);
    const s = Math.sin(a);
    const exp = 2 / Math.max(0.5, p);
    return {
      x: rx * Math.sign(c) * Math.pow(Math.abs(c), exp),
      y: ry * Math.sign(s) * Math.pow(Math.abs(s), exp),
    };
  });

const diamondPts = (r: number): Vec2[] => [
  { x: r, y: 0 },
  { x: 0, y: r },
  { x: -r, y: 0 },
  { x: 0, y: -r },
];

function rectPts(x0: number, y0: number, x1: number, y1: number, per = 24): Vec2[] {
  const out: Vec2[] = [];
  const edge = (ax: number, ay: number, bx: number, by: number) => {
    for (let i = 0; i < per; i++) out.push({ x: ax + ((bx - ax) * i) / per, y: ay + ((by - ay) * i) / per });
  };
  edge(x0, y0, x1, y0);
  edge(x1, y0, x1, y1);
  edge(x1, y1, x0, y1);
  edge(x0, y1, x0, y0);
  return out;
}

interface Layers {
  grid: boolean;
  antiDz: boolean;
}

function renderStatic(ctx: CanvasRenderingContext2D, size: number, cfg: StickConfig, layers: Layers) {
  const c = size / 2;
  const k = c / EXTENT;
  const X = (x: number) => c + x * k;
  const Y = (y: number) => c - y * k;
  const poly = (pts: Vec2[], close = true) => {
    const p = new Path2D();
    pts.forEach((q, i) => (i ? p.lineTo(X(q.x), Y(q.y)) : p.moveTo(X(q.x), Y(q.y))));
    if (close) p.closePath();
    return p;
  };
  const rawPoly = (pts: Vec2[]) => poly(pts.map((q) => inverseCalibrate(q, cfg)));

  ctx.clearRect(0, 0, size, size);
  const bg = ctx.createRadialGradient(c, c, 0, c, c, c * 1.1);
  bg.addColorStop(0, '#0d131b');
  bg.addColorStop(1, '#07090d');
  ctx.fillStyle = bg;
  ctx.fillRect(0, 0, size, size);

  // Cartesian reference grid
  ctx.lineWidth = 1;
  for (let i = -10; i <= 10; i++) {
    const v = i / 10;
    ctx.strokeStyle = i % 5 === 0 ? C.axis : C.grid;
    ctx.beginPath();
    ctx.moveTo(X(v), Y(-EXTENT));
    ctx.lineTo(X(v), Y(EXTENT));
    ctx.moveTo(X(-EXTENT), Y(v));
    ctx.lineTo(X(EXTENT), Y(v));
    ctx.stroke();
  }

  // Output square limit
  const unitSquare = new Path2D();
  unitSquare.rect(X(-1), Y(1), 2 * k, 2 * k);
  ctx.strokeStyle = 'rgba(148,163,184,0.16)';
  ctx.setLineDash([3, 5]);
  ctx.lineWidth = 1;
  ctx.stroke(unitSquare);
  ctx.setLineDash([]);

  // ── Angular snap wedges (cardinal & diagonal) ──
  const cSnap = Math.max(0, Math.min(20, cfg.cardinal_snap_deg ?? 0));
  const dSnap = Math.max(0, Math.min(20, cfg.diagonal_snap_deg ?? 0));
  if (cSnap > 0 || dSnap > 0) {
    const drawWedges = (centers: number[], halfDeg: number, color: string) => {
      if (halfDeg <= 0) return;
      ctx.save();
      const gateClip = new Path2D();
      gateClip.arc(X(0), Y(0), k, 0, Math.PI * 2);
      ctx.clip(gateClip);
      ctx.fillStyle = rgba(color, 0.11);
      ctx.strokeStyle = rgba(color, 0.32);
      ctx.lineWidth = 1;
      for (const deg of centers) {
        const a0 = ((deg - halfDeg) * Math.PI) / 180;
        const a1 = ((deg + halfDeg) * Math.PI) / 180;
        const pts: Vec2[] = [{ x: 0, y: 0 }];
        const steps = 12;
        for (let i = 0; i <= steps; i++) {
          const a = a0 + ((a1 - a0) * i) / steps;
          pts.push({ x: 1.2 * Math.cos(a), y: 1.2 * Math.sin(a) });
        }
        const path = rawPoly(pts);
        ctx.fill(path);
        ctx.stroke(path);
      }
      ctx.restore();
    };
    drawWedges([0, 90, 180, 270], cSnap, C.snap);
    drawWedges([45, 135, 225, 315], dSnap, C.diagSnap);
  }

  // ── Warped coordinate grid: raw lattice pushed through the full pipeline ──
  if (layers.grid) {
    const map = stickMapper(cfg);
    ctx.lineWidth = 1;
    const N = 10;
    const S = 48;
    const drawLine = (pts: Vec2[], alpha: number) => {
      ctx.strokeStyle = rgba(C.out, alpha);
      ctx.beginPath();
      pts.forEach((q, i) => {
        const o = map(q.x, q.y);
        if (i) ctx.lineTo(X(o.x), Y(o.y));
        else ctx.moveTo(X(o.x), Y(o.y));
      });
      ctx.stroke();
    };
    for (let i = -N + 1; i < N; i++) {
      const v = i / N;
      const h = Math.sqrt(Math.max(0, 1 - v * v));
      const vert: Vec2[] = [];
      const horz: Vec2[] = [];
      for (let j = 0; j <= S; j++) {
        const t = -h + (2 * h * j) / S;
        vert.push({ x: v, y: t });
        horz.push({ x: t, y: v });
      }
      const a = i === 0 ? 0.42 : 0.2;
      drawLine(vert, a);
      drawLine(horz, a);
    }
    for (const r of [0.25, 0.5, 0.75, 1]) {
      const pts = circlePts(r, 144);
      pts.push(pts[0]);
      drawLine(pts, r === 1 ? 0.58 : 0.3);
    }
  }

  // ── Anti-deadzone floor overlay (output space) ──
  if (layers.antiDz && cfg.anti_deadzone > 0) {
    const adz = Math.min(0.5, cfg.anti_deadzone);
    ctx.save();
    ctx.clip(unitSquare);
    ctx.strokeStyle = rgba(C.adz, 0.75);
    ctx.fillStyle = rgba(C.adz, 0.08);
    ctx.lineWidth = 1.25;
    ctx.setLineDash([4, 3]);
    if (cfg.anti_deadzone_shape === 'circle') {
      const p = poly(circlePts(adz));
      ctx.fill(p);
      ctx.stroke(p);
    } else if (cfg.anti_deadzone_shape === 'square') {
      const p = poly(rectPts(-adz, -adz, adz, adz));
      ctx.fill(p);
      ctx.stroke(p);
    } else if (cfg.anti_deadzone_shape === 'diamond') {
      const p = poly(diamondPts(adz));
      ctx.fill(p);
      ctx.stroke(p);
    } else {
      ctx.fillRect(X(-adz), Y(1), 2 * adz * k, 2 * k);
      ctx.fillRect(X(-1), Y(adz), 2 * k, 2 * adz * k);
      ctx.strokeRect(X(-adz), Y(1), 2 * adz * k, 2 * k);
      ctx.strokeRect(X(-1), Y(adz), 2 * k, 2 * adz * k);
    }
    ctx.setLineDash([]);
    ctx.restore();
  }

  // ── Physical gate & calibrated outer ring (raw space) ──
  ctx.strokeStyle = C.gate;
  ctx.lineWidth = 1.5;
  ctx.beginPath();
  ctx.arc(X(0), Y(0), k, 0, Math.PI * 2);
  ctx.stroke();
  ctx.lineWidth = 1;
  for (let d = 0; d < 360; d += 15) {
    const a = (d * Math.PI) / 180;
    const inner = d % 45 === 0 ? 0.95 : 0.975;
    ctx.strokeStyle = d % 45 === 0 ? '#4b586b' : '#2c3644';
    ctx.beginPath();
    ctx.moveTo(X(Math.cos(a) * inner), Y(Math.sin(a) * inner));
    ctx.lineTo(X(Math.cos(a)), Y(Math.sin(a)));
    ctx.stroke();
  }
  ctx.strokeStyle = rgba(C.raw, 0.4);
  ctx.setLineDash([1, 3]);
  ctx.stroke(rawPoly(circlePts(1)));
  ctx.setLineDash([]);

  // ── Inner deadzone (calibrated space → raw) ──
  const { dIn, dInY, dOut, axial } = deadzoneParams(cfg);
  const gateClip = new Path2D();
  gateClip.arc(X(0), Y(0), k * 1.0, 0, Math.PI * 2);
  ctx.save();
  ctx.clip(gateClip);
  ctx.fillStyle = 'rgba(203,213,225,0.10)';
  ctx.strokeStyle = 'rgba(226,232,240,0.68)';
  ctx.lineWidth = 1.25;
  const B = 1.6;
  const dzPaths: Path2D[] = [];
  switch (cfg.inner_shape) {
    case 'circle':
      if (dIn > 0) dzPaths.push(rawPoly(circlePts(dIn)));
      break;
    case 'square':
      if (dIn > 0) dzPaths.push(rawPoly(rectPts(-dIn, -dIn, dIn, dIn)));
      break;
    case 'diamond':
      if (dIn > 0) dzPaths.push(rawPoly(diamondPts(dIn)));
      break;
    case 'ellipse':
      if (dIn > 0 || dInY > 0) dzPaths.push(rawPoly(ellipsePts(dIn, dInY, 2)));
      break;
    case 'superellipse':
      if (dIn > 0 || dInY > 0) dzPaths.push(rawPoly(ellipsePts(dIn, dInY, cfg.inner_exponent ?? 2)));
      break;
    case 'cross':
      if (dIn > 0) dzPaths.push(rawPoly(rectPts(-dIn, -B, dIn, B)));
      if (dInY > 0) dzPaths.push(rawPoly(rectPts(-B, -dInY, B, dInY)));
      break;
    case 'hybrid': {
      if (dIn > 0) dzPaths.push(rawPoly(circlePts(dIn)));
      const w = dIn + axial * (dOut - dIn);
      if (axial > 0) {
        dzPaths.push(rawPoly(rectPts(-w, -B, w, B)));
        dzPaths.push(rawPoly(rectPts(-B, -w, B, w)));
      }
      break;
    }
    default:
      break;
  }
  for (const p of dzPaths) {
    ctx.fill(p);
    ctx.stroke(p);
  }
  ctx.restore();

  // ── Outer deadzone ──
  ctx.strokeStyle = 'rgba(226,232,240,0.5)';
  ctx.setLineDash([6, 4]);
  ctx.lineWidth = 1.25;
  const outerPts = cfg.inner_shape === 'square' || cfg.inner_shape === 'cross' ? rectPts(-dOut, -dOut, dOut, dOut) : circlePts(dOut);
  ctx.stroke(rawPoly(outerPts));
  ctx.setLineDash([]);

  // ── Outer ring binding ──
  if (cfg.outer_ring.enabled) {
    ctx.strokeStyle = rgba(C.ring, 0.75);
    ctx.lineWidth = 1.25;
    ctx.setLineDash([2, 3]);
    ctx.stroke(rawPoly(circlePts(cfg.outer_ring.radius)));
    ctx.setLineDash([]);
  }

  // Axis labels
  ctx.font = `500 ${Math.max(8, size * 0.018)}px 'JetBrains Mono', ui-monospace, monospace`;
  ctx.fillStyle = C.ink;
  ctx.globalAlpha = 0.6;
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.fillText('+Y', X(0), Y(EXTENT - 0.05));
  ctx.fillText('−Y', X(0), Y(-EXTENT + 0.05));
  ctx.fillText('−X', X(-EXTENT + 0.06), Y(0.03));
  ctx.fillText('+X', X(EXTENT - 0.06), Y(0.03));
  ctx.globalAlpha = 1;
}

export interface StickCanvasProps {
  studio: Studio;
  stick: StickId;
  layers: Layers;
  hold: boolean;
  focused?: boolean;
  onFocus?: () => void;
}

/** One stick canvas (fills its container's width, square aspect). */
export function StickCanvas({ studio, stick, layers, hold, focused, onFocus }: StickCanvasProps) {
  const wrapRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const staticRef = useRef<HTMLCanvasElement | null>(null);
  const [size, setSize] = useState(420);
  const draggingRef = useRef(false);
  const holdRef = useRef(hold);
  holdRef.current = hold;
  const profileRef = useRef(studio.profile);
  profileRef.current = studio.profile;

  const cfg = stick === 'left' ? studio.profile.left_stick : studio.profile.right_stick;
  const cfgKey = useMemo(() => JSON.stringify([cfg, layers]), [cfg, layers]);

  useLayoutEffect(() => {
    const el = wrapRef.current;
    if (!el) return;
    const measure = () => {
      const w = el.clientWidth;
      const h = el.clientHeight || w;
      setSize(Math.max(200, Math.floor(Math.min(w, h))));
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  useEffect(() => {
    const dpr = Math.min(3, window.devicePixelRatio || 1);
    const off = staticRef.current ?? document.createElement('canvas');
    staticRef.current = off;
    off.width = size * dpr;
    off.height = size * dpr;
    const ctx = off.getContext('2d');
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    renderStatic(ctx, size, cfg, layers);
  }, [cfgKey, size]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const dpr = Math.min(3, window.devicePixelRatio || 1);
    canvas.width = size * dpr;
    canvas.height = size * dpr;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    const trails: Record<'raw' | 'out', Vec2[]> = { raw: [], out: [] };
    const c = size / 2;
    const k = c / EXTENT;
    const X = (x: number) => c + x * k;
    const Y = (y: number) => c - y * k;
    let raf = 0;

    const push = (arr: Vec2[], p: Vec2) => {
      arr.push({ x: p.x, y: p.y });
      if (arr.length > TRAIL) arr.shift();
    };
    const drawTrail = (arr: Vec2[], color: string, width: number) => {
      for (let i = 1; i < arr.length; i++) {
        const a = arr[i - 1];
        const b = arr[i];
        if (a.x === b.x && a.y === b.y) continue;
        ctx.strokeStyle = rgba(color, (i / arr.length) * 0.55);
        ctx.lineWidth = width * (0.4 + (0.6 * i) / arr.length);
        ctx.beginPath();
        ctx.moveTo(X(a.x), Y(a.y));
        ctx.lineTo(X(b.x), Y(b.y));
        ctx.stroke();
      }
    };

    const draw = () => {
      raf = requestAnimationFrame(draw);
      const live = studio.liveRef.current;
      const st: StickTelemetry = stick === 'left' ? live.frame.left_stick : live.frame.right_stick;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, size, size);
      if (staticRef.current) ctx.drawImage(staticRef.current, 0, 0, size, size);

      const curCfg = stick === 'left' ? profileRef.current.left_stick : profileRef.current.right_stick;

      // Outer ring active glow
      if (curCfg.outer_ring.enabled && st.outer_ring_active) {
        ctx.save();
        ctx.shadowColor = C.ring;
        ctx.shadowBlur = 14;
        ctx.strokeStyle = C.ring;
        ctx.lineWidth = 2;
        ctx.beginPath();
        const pts = circlePts(curCfg.outer_ring.radius, 96).map((q) => inverseCalibrate(q, curCfg));
        pts.forEach((q, i) => (i ? ctx.lineTo(X(q.x), Y(q.y)) : ctx.moveTo(X(q.x), Y(q.y))));
        ctx.closePath();
        ctx.stroke();
        ctx.restore();
      }

      // Circularity test polygon
      const circ = circularity.get(stick);
      if (circ.active || circ.bins.some((b) => b > 0)) {
        ctx.strokeStyle = rgba(C.raw, 0.9);
        ctx.fillStyle = rgba(C.raw, 0.06);
        ctx.lineWidth = 1.25;
        ctx.beginPath();
        let started = false;
        for (let i = 0; i <= CIRC_BINS; i++) {
          const r = circ.bins[i % CIRC_BINS];
          if (r <= 0) {
            started = false;
            continue;
          }
          const a = (((i % CIRC_BINS) + 0.5) / CIRC_BINS) * 2 * Math.PI;
          const p = inverseCalibrate({ x: r * Math.cos(a), y: r * Math.sin(a) }, curCfg);
          if (started) ctx.lineTo(X(p.x), Y(p.y));
          else ctx.moveTo(X(p.x), Y(p.y));
          started = true;
        }
        ctx.stroke();
      }

      push(trails.raw, st.raw);
      push(trails.out, st.output);
      drawTrail(trails.raw, C.raw, 2);
      drawTrail(trails.out, C.out, 2.5);

      // Output vector
      ctx.strokeStyle = rgba(C.out, 0.45);
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(X(0), Y(0));
      ctx.lineTo(X(st.output.x), Y(st.output.y));
      ctx.stroke();

      // Raw reticle
      ctx.strokeStyle = C.raw;
      ctx.lineWidth = 1.5;
      ctx.beginPath();
      ctx.arc(X(st.raw.x), Y(st.raw.y), 7, 0, Math.PI * 2);
      ctx.stroke();
      ctx.fillStyle = C.raw;
      ctx.beginPath();
      ctx.arc(X(st.raw.x), Y(st.raw.y), 1.6, 0, Math.PI * 2);
      ctx.fill();

      // Virtual output reticle
      const ox = X(st.output.x);
      const oy = Y(st.output.y);
      ctx.save();
      ctx.shadowColor = C.out;
      ctx.shadowBlur = 12;
      ctx.fillStyle = C.out;
      ctx.beginPath();
      ctx.arc(ox, oy, 4.5, 0, Math.PI * 2);
      ctx.fill();
      ctx.restore();
      ctx.strokeStyle = rgba(C.out, 0.8);
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(ox - 11, oy);
      ctx.lineTo(ox - 7, oy);
      ctx.moveTo(ox + 7, oy);
      ctx.lineTo(ox + 11, oy);
      ctx.moveTo(ox, oy - 11);
      ctx.lineTo(ox, oy - 7);
      ctx.moveTo(ox, oy + 7);
      ctx.lineTo(ox, oy + 11);
      ctx.stroke();
    };
    raf = requestAnimationFrame(draw);
    return () => cancelAnimationFrame(raf);
  }, [size, stick, studio.liveRef]);

  const toStick = (e: ReactPointerEvent<HTMLCanvasElement>): Vec2 => {
    const rect = e.currentTarget.getBoundingClientRect();
    const s = rect.width;
    const k = s / 2 / EXTENT;
    let x = (e.clientX - rect.left - s / 2) / k;
    let y = -(e.clientY - rect.top - s / 2) / k;
    let r = Math.hypot(x, y);
    if (r > 1) {
      x /= r;
      y /= r;
      r = 1;
    }
    if (e.shiftKey && r > 0) {
      const a = Math.round(Math.atan2(y, x) / (Math.PI / 4)) * (Math.PI / 4);
      x = r * Math.cos(a);
      y = r * Math.sin(a);
      if (Math.abs(x) < 1e-9) x = 0;
      if (Math.abs(y) < 1e-9) y = 0;
    }
    return { x, y };
  };

  return (
    <div ref={wrapRef} className="relative flex aspect-square w-full items-center justify-center">
      <canvas
        ref={canvasRef}
        style={{ width: size, height: size, touchAction: 'none' }}
        className={cx('cursor-crosshair rounded-lg', focused && 'ring-1 ring-line-2')}
        aria-label={`${stick} stick visualizer — drag to simulate input, hold Shift to snap to 45°`}
        onPointerDown={(e) => {
          onFocus?.();
          e.currentTarget.setPointerCapture(e.pointerId);
          draggingRef.current = true;
          studio.setStickOverride(stick, toStick(e));
        }}
        onPointerMove={(e) => {
          if (draggingRef.current) studio.setStickOverride(stick, toStick(e));
        }}
        onPointerUp={(e) => {
          draggingRef.current = false;
          e.currentTarget.releasePointerCapture(e.pointerId);
          if (!holdRef.current) studio.setStickOverride(stick, null);
        }}
        onPointerCancel={() => {
          draggingRef.current = false;
          if (!holdRef.current) studio.setStickOverride(stick, null);
        }}
      />
      <span className="pointer-events-none absolute top-2 left-3 text-[10px] font-semibold tracking-[0.18em] text-ink-3">
        {stick === 'left' ? 'LEFT STICK' : 'RIGHT STICK'}
      </span>
    </div>
  );
}

// ───────────────────────────── Snap controls ─────────────────────────────

const SNAPS: { label: string; title: string; v: Vec2 }[] = [
  { label: '↖', title: 'Diagonal 135°', v: { x: -Math.SQRT1_2, y: Math.SQRT1_2 } },
  { label: '↑', title: 'Forward 90°', v: { x: 0, y: 1 } },
  { label: '↗', title: 'Diagonal 45°', v: { x: Math.SQRT1_2, y: Math.SQRT1_2 } },
  { label: '←', title: 'Left 180°', v: { x: -1, y: 0 } },
  { label: '→', title: 'Right 0°', v: { x: 1, y: 0 } },
  { label: '↙', title: 'Diagonal 225°', v: { x: -Math.SQRT1_2, y: -Math.SQRT1_2 } },
  { label: '↓', title: 'Back 270°', v: { x: 0, y: -1 } },
  { label: '↘', title: 'Diagonal 315°', v: { x: Math.SQRT1_2, y: -Math.SQRT1_2 } },
];

export type ViewMode = 'left' | 'right' | 'both';

export function StickVisualizer({
  studio,
  view,
  focus,
  onFocus,
}: {
  studio: Studio;
  view: ViewMode;
  focus: StickId;
  onFocus: (s: StickId) => void;
}) {
  const [layers, setLayers] = useState<Layers>({ grid: true, antiDz: true });
  const [hold, setHold] = useState(false);
  const [sweep, setSweep] = useState(false);
  const [sweepRadius, setSweepRadius] = useState(1);
  const target: StickId = view === 'both' ? focus : view;

  useEffect(() => {
    if (!sweep) return;
    let raf = 0;
    const t0 = performance.now();
    const loop = (now: number) => {
      raf = requestAnimationFrame(loop);
      const a = (((now - t0) / 3000) * 2 * Math.PI) % (2 * Math.PI);
      studio.setStickOverride(target, { x: sweepRadius * Math.cos(a), y: sweepRadius * Math.sin(a) });
    };
    raf = requestAnimationFrame(loop);
    return () => {
      cancelAnimationFrame(raf);
      studio.setStickOverride(target, null);
    };
  }, [sweep, sweepRadius, target, studio.setStickOverride]);

  const snap = (v: Vec2) => {
    setSweep(false);
    studio.setStickOverride(target, v);
  };

  return (
    <div className="flex min-h-0 flex-col">
      <div className="flex flex-wrap items-center gap-1.5 border-b border-line px-3 py-2">
        <ToolToggle active={layers.grid} onClick={() => setLayers((l) => ({ ...l, grid: !l.grid }))} title="Warped coordinate grid">
          <Grid3x3 size={13} /> Warped Grid
        </ToolToggle>
        <ToolToggle active={layers.antiDz} onClick={() => setLayers((l) => ({ ...l, antiDz: !l.antiDz }))} title="Anti-deadzone output floor overlay" color="rl">
          <ShieldAlert size={13} /> Anti-DZ Floor
        </ToolToggle>
        <ToolToggle active={hold} onClick={() => setHold((h) => !h)} title="Keep the dragged position after releasing the mouse">
          {hold ? <Lock size={13} /> : <Unlock size={13} />} Hold
        </ToolToggle>
        <div className="mx-1 h-4 w-px bg-line" />
        <div className="flex items-center gap-0.5" role="group" aria-label="Snap stick to direction">
          {SNAPS.map((s) => (
            <button
              key={s.title}
              type="button"
              title={s.title}
              onClick={() => snap(s.v)}
              className="num flex h-[24px] w-[24px] items-center justify-center rounded text-[13px] text-ink-2 hover:bg-panel-3 hover:text-ink"
            >
              {s.label}
            </button>
          ))}
          <button
            type="button"
            title="Release (return to live input)"
            onClick={() => {
              setSweep(false);
              studio.setStickOverride(target, null);
            }}
            className="flex h-[24px] items-center gap-1 rounded px-1.5 text-[11px] text-ink-2 hover:bg-panel-3 hover:text-ink"
          >
            <Crosshair size={13} /> Release
          </button>
        </div>
        <div className="mx-1 h-4 w-px bg-line" />
        <ToolToggle active={sweep} onClick={() => setSweep((s) => !s)} title="Animate a circular sweep around the gate" color="raw">
          <Orbit size={13} className={sweep ? 'animate-spin [animation-duration:3s]' : ''} /> Sweep
        </ToolToggle>
        {sweep && (
          <select
            value={sweepRadius}
            onChange={(e) => setSweepRadius(Number(e.target.value))}
            className="num rounded border border-line bg-panel-2 px-1 py-0.5 text-[11px] text-ink"
            aria-label="Sweep radius"
          >
            {[1, 0.9, 0.75, 0.5, 0.25].map((r) => (
              <option key={r} value={r}>
                r={r}
              </option>
            ))}
          </select>
        )}
        <span className="ml-auto hidden text-[11px] text-ink-3 xl:inline">drag to test · shift = 45° snap</span>
      </div>

      <div className={cx('grid min-h-0 flex-1 gap-3 p-3', view === 'both' ? 'grid-cols-2' : 'grid-cols-1')}>
        {(view === 'both' ? (['left', 'right'] as StickId[]) : [view]).map((s) => (
          <div key={s} className="mx-auto w-full" style={{ maxWidth: view === 'both' ? undefined : 'min(100%, 62vh)' }}>
            <StickCanvas studio={studio} stick={s} layers={layers} hold={hold || sweep} focused={view === 'both' && focus === s} onFocus={() => onFocus(s)} />
          </div>
        ))}
      </div>

      <Legend />
      {(view === 'both' ? (['left', 'right'] as StickId[]) : [view]).map((s) => (
        <TelemetryStrip key={s} studio={studio} stick={s} label={view === 'both'} />
      ))}
    </div>
  );
}

function ToolToggle({
  active,
  onClick,
  title,
  children,
  color = 'out',
}: {
  active: boolean;
  onClick: () => void;
  title: string;
  children: ReactNode;
  color?: 'out' | 'rl' | 'raw';
}) {
  const col = { out: 'var(--color-out)', rl: 'var(--color-rl)', raw: 'var(--color-raw)' }[color];
  return (
    <button
      type="button"
      title={title}
      aria-pressed={active}
      onClick={onClick}
      className={cx(
        'flex h-[24px] items-center gap-1 rounded border px-2 text-[11px] font-medium transition-colors',
        active ? 'bg-panel-3 text-ink' : 'border-transparent text-ink-3 hover:text-ink-2',
      )}
      style={active ? { borderColor: `color-mix(in srgb, ${col} 55%, transparent)`, color: col } : undefined}
    >
      {children}
    </button>
  );
}

function Legend() {
  const items: [string, string, string][] = [
    ['var(--color-raw)', 'Raw input', 'ring'],
    ['var(--color-out)', 'Virtual output', 'dot'],
    ['rgba(226,232,240,0.7)', 'Inner deadzone', 'square'],
    ['var(--color-rl)', 'Anti-DZ floor', 'ring'],
    ['var(--color-ring)', 'Outer ring / snap', 'ring'],
  ];
  return (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-1 px-4 pb-2 text-[11px] text-ink-3">
      {items.map(([c, l, shape]) => (
        <span key={l} className="flex items-center gap-1.5">
          <span
            className={cx(
              'inline-block h-2 w-2',
              shape === 'ring' && 'rounded-full border-[1.5px]',
              shape === 'dot' && 'rounded-full',
              shape === 'square' && 'rounded-[1px] opacity-70',
            )}
            style={shape === 'ring' ? { borderColor: c } : { background: c }}
          />
          {l}
        </span>
      ))}
    </div>
  );
}

// ───────────────────────────── Telemetry strip ─────────────────────────────

function Readout({ label, value, color, wide }: { label: string; value: string; color?: string; wide?: boolean }) {
  return (
    <div className={cx('flex flex-col gap-0.5 px-3 py-2', wide && 'min-w-[120px]')}>
      <span className="label !text-[9px]">{label}</span>
      <span className="num text-[12.5px] whitespace-pre" style={{ color: color ?? 'var(--color-ink)' }}>
        {value}
      </span>
    </div>
  );
}

export function TelemetryStrip({ studio, stick, label }: { studio: Studio; stick: StickId; label?: boolean }) {
  const st = stick === 'left' ? studio.snapshot.frame.left_stick : studio.snapshot.frame.right_stick;
  const cfg = stick === 'left' ? studio.profile.left_stick : studio.profile.right_stick;
  const rawR = Math.hypot(st.raw.x, st.raw.y);
  const outR = Math.hypot(st.output.x, st.output.y);
  const angle = ((Math.atan2(st.output.y, st.output.x) * 180) / Math.PI + 360) % 360;
  const diag = processStick({ x: Math.SQRT1_2, y: Math.SQRT1_2 }, cfg);
  const diagReach = Math.hypot(diag.x, diag.y);

  return (
    <div className="mx-3 mb-3 flex flex-wrap items-stretch divide-x divide-line overflow-hidden rounded-lg border border-line bg-panel-2">
      {label && (
        <div className="flex items-center px-3 text-[10px] font-semibold tracking-[0.16em] text-ink-3">{stick === 'left' ? 'L' : 'R'}</div>
      )}
      <Readout label="Raw x, y" value={`${fx(st.raw.x)} ${fx(st.raw.y)}`} color="var(--color-raw)" wide />
      <Readout label="Output x, y" value={`${fx(st.output.x)} ${fx(st.output.y)}`} color="var(--color-out)" wide />
      <Readout label="Angle" value={`${outR > 0.001 ? angle.toFixed(1) : '—'}°`} />
      <Readout label="Raw r" value={pct(rawR)} color="var(--color-raw)" />
      <Readout label="Out r" value={pct(outR)} color="var(--color-out)" />
      <Readout label="45° Reach" value={diagReach.toFixed(3)} />
      <div className="flex flex-1 items-center justify-end gap-2 px-3 py-2">
        <span className="num rounded bg-panel-3 px-2 py-1 text-[10.5px] font-semibold tracking-wider text-ink-2 uppercase">
          {cfg.inner_shape} → {cfg.outer_shape}
        </span>
        {cfg.outer_ring.enabled && (
          <span
            className={cx(
              'num rounded px-2 py-1 text-[10.5px] font-semibold tracking-wider',
              st.outer_ring_active ? 'bg-ring text-obsidian' : 'bg-panel-3 text-ink-3',
            )}
          >
            RING {st.outer_ring_active ? 'ON' : 'OFF'}
          </span>
        )}
      </div>
    </div>
  );
}
