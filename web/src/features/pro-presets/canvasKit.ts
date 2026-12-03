// Small shared helpers for the high-DPI square canvases in this feature.

import { useEffect, useState, type RefObject } from 'react';
import type { Vec2 } from '../../math/types';

export const PALETTE = {
  raw: '#22d3ee',
  out: '#34d399',
  b: '#c084fc',
  rl: '#f59e0b',
  dodge: '#fb7185',
  gate: '#3a4657',
  grid: '#131a24',
  axis: '#222c39',
  ink: '#8f9cb0',
  ink3: '#5b687c',
} as const;

export const rgba = (hex: string, a: number) => {
  const n = parseInt(hex.slice(1), 16);
  return `rgba(${(n >> 16) & 255},${(n >> 8) & 255},${n & 255},${a})`;
};

/** Track the CSS pixel width of a square canvas's container. */
export function useSquareSize(ref: RefObject<HTMLElement | null>, fallback = 280): number {
  const [size, setSize] = useState(fallback);
  useEffect(() => {
    const el = ref.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver((entries) => {
      const w = Math.floor(entries[0].contentRect.width);
      if (w > 0) setSize(w);
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [ref]);
  return size;
}

/** Prepare a canvas for crisp drawing at `size` CSS px; returns a context in CSS-pixel units. */
export function prepareCanvas(canvas: HTMLCanvasElement, size: number): CanvasRenderingContext2D | null {
  const dpr = typeof window !== 'undefined' ? Math.min(window.devicePixelRatio || 1, 3) : 1;
  const px = Math.round(size * dpr);
  if (canvas.width !== px || canvas.height !== px) {
    canvas.width = px;
    canvas.height = px;
  }
  canvas.style.width = `${size}px`;
  canvas.style.height = `${size}px`;
  const ctx = canvas.getContext('2d');
  if (!ctx) return null;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  return ctx;
}

/** Stick-space ↔ canvas-space transform for a square view of half-extent `extent`. */
export function viewTransform(size: number, extent: number) {
  const c = size / 2;
  const k = c / extent;
  return {
    k,
    X: (x: number) => c + x * k,
    Y: (y: number) => c - y * k,
    toStick: (px: number, py: number): Vec2 => ({ x: (px - c) / k, y: (c - py) / k }),
  };
}

export function clampToUnitDisk(p: Vec2): Vec2 {
  const r = Math.hypot(p.x, p.y);
  return r > 1 ? { x: p.x / r, y: p.y / r } : p;
}
