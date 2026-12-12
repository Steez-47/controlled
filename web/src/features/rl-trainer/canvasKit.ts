// Canvas drawing primitives shared by the trainer visualizers (palette matches components/StickVisualizer).

import type { Vec2 } from '../../math/types';
import type { SpeedflipGrade } from './speedflipAnalyzer';

export const C = {
  raw: '#53dfc5',
  out: '#ad95ff',
  rl: '#ffc16b',
  dodge: '#fb7185',
  ring: '#ed96ee',
  gate: '#3a4657',
  line2: '#41414f',
  grid: '#151c26',
  axis: '#222c39',
  ink: '#f3f2f8',
  ink2: '#b9b8c8',
  ink3: '#9291a5',
} as const;

export const GRADE_COLOR: Record<SpeedflipGrade, string> = { S: C.out, A: C.raw, B: C.ring, C: C.rl, D: C.dodge };

export const MONO = "'JetBrains Mono', ui-monospace, monospace";

export const rgba = (hex: string, a: number) => {
  const n = parseInt(hex.slice(1), 16);
  return `rgba(${(n >> 16) & 255},${(n >> 8) & 255},${n & 255},${a})`;
};

/** Square stick plane centered in a w×h canvas. `extent` = half-width in stick units. */
export interface Plane {
  cx: number;
  cy: number;
  k: number;
  size: number;
  X: (x: number) => number;
  Y: (y: number) => number;
  /** Canvas pixel → stick units. */
  inv: (px: number, py: number) => Vec2;
}

export function makePlane(w: number, h: number, extent = 1.14): Plane {
  const size = Math.min(w, h);
  const cx = w / 2;
  const cy = h / 2;
  const k = size / 2 / extent;
  return {
    cx,
    cy,
    k,
    size,
    X: (x) => cx + x * k,
    Y: (y) => cy - y * k,
    inv: (px, py) => ({ x: (px - cx) / k, y: (cy - py) / k }),
  };
}

/** Background, reference grid and unit circle. */
export function drawPlaneBase(ctx: CanvasRenderingContext2D, w: number, h: number, p: Plane, extent = 1.14) {
  const bg = ctx.createRadialGradient(p.cx, p.cy, 0, p.cx, p.cy, Math.max(w, h) * 0.6);
  bg.addColorStop(0, '#0d131b');
  bg.addColorStop(1, '#101014');
  ctx.fillStyle = bg;
  ctx.fillRect(0, 0, w, h);
  ctx.lineWidth = 1;
  for (let i = -10; i <= 10; i++) {
    const v = i / 10;
    ctx.strokeStyle = i === 0 ? C.axis : i % 5 === 0 ? '#1b2330' : C.grid;
    ctx.beginPath();
    ctx.moveTo(p.X(v), p.Y(-extent));
    ctx.lineTo(p.X(v), p.Y(extent));
    ctx.moveTo(p.X(-extent), p.Y(v));
    ctx.lineTo(p.X(extent), p.Y(v));
    ctx.stroke();
  }
  ctx.strokeStyle = C.gate;
  ctx.lineWidth = 1.25;
  ctx.beginPath();
  ctx.arc(p.cx, p.cy, p.k, 0, Math.PI * 2);
  ctx.stroke();
}

/** Filled wedge between math-space angles a0 → a1 (radians, CCW from +x) and radii r0 → r1. */
export function wedge(ctx: CanvasRenderingContext2D, p: Plane, a0: number, a1: number, r0: number, r1: number) {
  ctx.beginPath();
  // Canvas y is flipped, so math CCW = canvas CW → negate angles.
  ctx.arc(p.cx, p.cy, r1 * p.k, -a0, -a1, true);
  ctx.arc(p.cx, p.cy, r0 * p.k, -a1, -a0, false);
  ctx.closePath();
}

export function dot(ctx: CanvasRenderingContext2D, x: number, y: number, r: number, color: string, glow = 0) {
  ctx.save();
  if (glow) {
    ctx.shadowColor = color;
    ctx.shadowBlur = glow;
  }
  ctx.fillStyle = color;
  ctx.beginPath();
  ctx.arc(x, y, r, 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();
}

/** Fading polyline trail (oldest → newest). */
export function trail(ctx: CanvasRenderingContext2D, p: Plane, pts: Vec2[], color: string, width = 2) {
  if (pts.length < 2) return;
  ctx.lineCap = 'round';
  ctx.lineWidth = width;
  for (let i = 1; i < pts.length; i++) {
    ctx.strokeStyle = rgba(color, (i / pts.length) * 0.85);
    ctx.beginPath();
    ctx.moveTo(p.X(pts[i - 1].x), p.Y(pts[i - 1].y));
    ctx.lineTo(p.X(pts[i].x), p.Y(pts[i].y));
    ctx.stroke();
  }
}

export function label(ctx: CanvasRenderingContext2D, text: string, x: number, y: number, color: string, px = 10, align: CanvasTextAlign = 'center') {
  ctx.font = `600 ${px}px ${MONO}`;
  ctx.textAlign = align;
  ctx.textBaseline = 'middle';
  ctx.fillStyle = color;
  ctx.fillText(text, x, y);
}
