// Shared React hooks for the trainer canvases & input sampling.

import { useCallback, useEffect, useLayoutEffect, useRef } from 'react';

export function useLatest<T>(value: T) {
  const ref = useRef(value);
  ref.current = value;
  return ref;
}

/** Runs `cb(now, dtMs)` every animation frame while mounted. */
export function useAnimationFrame(cb: (now: number, dt: number) => void) {
  const cbRef = useLatest(cb);
  useEffect(() => {
    let id = 0;
    let last = performance.now();
    const tick = (now: number) => {
      const dt = now - last;
      last = now;
      cbRef.current(now, dt);
      id = requestAnimationFrame(tick);
    };
    id = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(id);
  }, [cbRef]);
}

export interface CanvasFrame {
  ctx: CanvasRenderingContext2D;
  w: number;
  h: number;
}

/**
 * High-DPI canvas sized to its wrapper's width. `aspect` = height / width; `maxHeight` caps the CSS height.
 * Call `begin()` inside the draw loop to get a DPR-scaled context in CSS pixels.
 */
export function useHiDpiCanvas(aspect: number, maxHeight?: number) {
  const wrapRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const size = useRef({ w: 0, h: 0, dpr: 1 });

  useLayoutEffect(() => {
    const wrap = wrapRef.current;
    const canvas = canvasRef.current;
    if (!wrap || !canvas) return;
    const apply = () => {
      const w = Math.max(1, Math.floor(wrap.clientWidth));
      const h = Math.max(1, Math.floor(Math.min(w * aspect, maxHeight ?? Infinity)));
      const dpr = Math.min(3, window.devicePixelRatio || 1);
      if (size.current.w === w && size.current.h === h && size.current.dpr === dpr) return;
      canvas.width = Math.round(w * dpr);
      canvas.height = Math.round(h * dpr);
      canvas.style.width = `${w}px`;
      canvas.style.height = `${h}px`;
      size.current = { w, h, dpr };
    };
    apply();
    const ro = new ResizeObserver(apply);
    ro.observe(wrap);
    return () => ro.disconnect();
  }, [aspect, maxHeight]);

  const begin = useCallback((): CanvasFrame | null => {
    const c = canvasRef.current;
    const { w, h, dpr } = size.current;
    if (!c || w < 2) return null;
    const ctx = c.getContext('2d');
    if (!ctx) return null;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);
    return { ctx, w, h };
  }, []);

  return { wrapRef, canvasRef, begin };
}

export interface ButtonState {
  jump: boolean;
  boost: boolean;
  gamepad: string | null;
}

const isTyping = (t: EventTarget | null) =>
  t instanceof HTMLElement && (t.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(t.tagName));

/**
 * Jump / boost from keyboard (Space = Jump, Shift = Boost) merged with the first connected Gamepad
 * (button 0 = A/✕ = Jump, button 1 = B/○ = Boost — Rocket League defaults). Read via the returned getter.
 */
export function useTrainerButtons() {
  const keys = useRef({ jump: false, boost: false });
  useEffect(() => {
    const set = (e: KeyboardEvent, down: boolean) => {
      if (isTyping(e.target)) return;
      if (e.code === 'Space') {
        keys.current.jump = down;
        e.preventDefault();
      } else if (e.key === 'Shift') keys.current.boost = down;
    };
    const kd = (e: KeyboardEvent) => set(e, true);
    const ku = (e: KeyboardEvent) => set(e, false);
    const blur = () => (keys.current = { jump: false, boost: false });
    window.addEventListener('keydown', kd);
    window.addEventListener('keyup', ku);
    window.addEventListener('blur', blur);
    return () => {
      window.removeEventListener('keydown', kd);
      window.removeEventListener('keyup', ku);
      window.removeEventListener('blur', blur);
    };
  }, []);

  return useCallback((): ButtonState => {
    let { jump, boost } = keys.current;
    let gamepad: string | null = null;
    const pads = typeof navigator !== 'undefined' && navigator.getGamepads ? navigator.getGamepads() : [];
    for (const p of pads) {
      if (!p || !p.connected) continue;
      gamepad = p.id;
      jump ||= !!p.buttons[0]?.pressed;
      boost ||= !!p.buttons[1]?.pressed;
      break;
    }
    return { jump, boost, gamepad };
  }, []);
}
