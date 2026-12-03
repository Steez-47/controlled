// Interactive response-curve editor with a live stick-magnitude probe.
// Custom spline: drag points · double-click to add · right-click to remove.

import { useEffect, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react';
import { curveFn, processStickStages, splineKnots } from '../math/deadzone';
import type { ResponseCurve, StickConfig, Vec2 } from '../math/types';
import type { StickId, Studio } from '../hooks/useControllerStudio';
import { cx, Slider } from './ui';

const SIZE = 300;
const PAD = 26;
const PLOT = SIZE - PAD * 2;
const px = (x: number) => PAD + x * PLOT;
const py = (y: number) => PAD + (1 - y) * PLOT;

export const CURVE_LABELS: Record<ResponseCurve, string> = {
  linear: 'Linear',
  aggressive: 'Aggressive',
  relaxed: 'Relaxed',
  wide: 'Wide',
  extra_wide: 'Extra Wide',
  power: 'Power',
  custom_spline: 'Custom Spline',
};

function curvePath(f: (t: number) => number, n = 160) {
  let d = '';
  for (let i = 0; i <= n; i++) {
    const t = i / n;
    d += `${i ? 'L' : 'M'}${px(t).toFixed(2)},${py(f(t)).toFixed(2)}`;
  }
  return d;
}

export function CurvePills({ value, onChange, includeSpline = true }: { value: ResponseCurve; onChange: (c: ResponseCurve) => void; includeSpline?: boolean }) {
  const curves = (Object.keys(CURVE_LABELS) as ResponseCurve[]).filter((c) => includeSpline || c !== 'custom_spline');
  return (
    <div className="flex flex-wrap gap-1">
      {curves.map((c) => (
        <button
          key={c}
          type="button"
          onClick={() => onChange(c)}
          aria-pressed={value === c}
          className={cx(
            'rounded-full border px-2.5 py-[3px] text-[11px] font-medium transition-colors',
            value === c ? 'border-out bg-out/15 text-out' : 'border-line text-ink-2 hover:border-line-2 hover:text-ink',
          )}
        >
          {CURVE_LABELS[c]}
        </button>
      ))}
    </div>
  );
}

const isIdentity = (pts: Vec2[]) => pts.every((p) => Math.abs(p.x - p.y) < 1e-3);

export function CurveEditor({ studio, stick }: { studio: Studio; stick: StickId }) {
  const cfg: StickConfig = stick === 'left' ? studio.profile.left_stick : studio.profile.right_stick;
  const f = useMemo(() => curveFn(cfg.response_curve, cfg.curve_exponent, cfg.spline_points), [cfg.response_curve, cfg.curve_exponent, cfg.spline_points]);
  const knots = useMemo(() => splineKnots(cfg.spline_points), [cfg.spline_points]);
  const isSpline = cfg.response_curve === 'custom_spline';
  const svgRef = useRef<SVGSVGElement>(null);
  const dotRef = useRef<SVGCircleElement>(null);
  const guideRef = useRef<SVGPathElement>(null);
  const [drag, setDrag] = useState<number | null>(null);
  const [hover, setHover] = useState<number | null>(null);
  const cfgRef = useRef(cfg);
  cfgRef.current = cfg;
  const fRef = useRef(f);
  fRef.current = f;

  // Live magnitude probe (rAF, no React re-render)
  useEffect(() => {
    let raf = 0;
    const loop = () => {
      raf = requestAnimationFrame(loop);
      const live = studio.liveRef.current;
      const raw = stick === 'left' ? live.frame.left_stick.raw : live.frame.right_stick.raw;
      const c = cfgRef.current;
      const st = processStickStages(raw, c, fRef.current);
      const t = c.inner_shape === 'cross' ? Math.min(1, Math.max(Math.abs(st.deadzoned.x), Math.abs(st.deadzoned.y))) : Math.min(1, Math.hypot(st.deadzoned.x, st.deadzoned.y));
      const y = fRef.current(t);
      dotRef.current?.setAttribute('cx', px(t).toFixed(2));
      dotRef.current?.setAttribute('cy', py(y).toFixed(2));
      guideRef.current?.setAttribute('d', `M${px(t)},${py(0)}V${py(y)}H${px(0)}`);
    };
    raf = requestAnimationFrame(loop);
    return () => cancelAnimationFrame(raf);
  }, [studio.liveRef, stick]);

  const setCurve = (c: ResponseCurve) => {
    studio.updateStick(stick, (s) => {
      if (c === 'custom_spline' && s.response_curve !== 'custom_spline' && isIdentity(s.spline_points)) {
        const g = curveFn(s.response_curve, s.curve_exponent);
        s.spline_points = [0, 0.2, 0.4, 0.6, 0.8, 1].map((x) => ({ x, y: Number(g(x).toFixed(4)) }));
      }
      s.response_curve = c;
    });
  };

  const toPlot = (e: { clientX: number; clientY: number }): Vec2 => {
    const r = svgRef.current!.getBoundingClientRect();
    const sx = ((e.clientX - r.left) / r.width) * SIZE;
    const sy = ((e.clientY - r.top) / r.height) * SIZE;
    return { x: Math.min(1, Math.max(0, (sx - PAD) / PLOT)), y: Math.min(1, Math.max(0, 1 - (sy - PAD) / PLOT)) };
  };

  const writeKnots = (k: Vec2[]) => studio.updateStick(stick, { spline_points: k.map((p) => ({ x: Number(p.x.toFixed(4)), y: Number(p.y.toFixed(4)) })) });

  const movePoint = (i: number, p: Vec2) => {
    const k = knots.map((q) => ({ ...q }));
    if (i <= 0 || i >= k.length - 1) return;
    k[i] = {
      x: Math.min(k[i + 1].x - 0.02, Math.max(k[i - 1].x + 0.02, p.x)),
      y: Math.min(k[i + 1].y, Math.max(k[i - 1].y, p.y)),
    };
    writeKnots(k);
  };

  const addPoint = (p: Vec2) => {
    const k = knots.map((q) => ({ ...q }));
    let i = k.findIndex((q) => q.x > p.x);
    if (i <= 0) return;
    if (p.x - k[i - 1].x < 0.03 || k[i].x - p.x < 0.03) return;
    k.splice(i, 0, { x: p.x, y: Math.min(k[i].y, Math.max(k[i - 1].y, p.y)) });
    writeKnots(k);
  };

  const removePoint = (i: number) => {
    if (i <= 0 || i >= knots.length - 1) return;
    writeKnots(knots.filter((_, j) => j !== i));
  };

  const gridLines = Array.from({ length: 11 }, (_, i) => i / 10);

  return (
    <div className="space-y-3">
      <CurvePills value={cfg.response_curve} onChange={setCurve} />
      <div className="relative rounded-lg border border-line bg-obsidian">
        <svg
          ref={svgRef}
          viewBox={`0 0 ${SIZE} ${SIZE}`}
          className={cx('block w-full select-none', isSpline && 'cursor-copy')}
          onDoubleClick={(e) => isSpline && addPoint(toPlot(e))}
          onPointerMove={(e: ReactPointerEvent<SVGSVGElement>) => drag !== null && movePoint(drag, toPlot(e))}
          onPointerUp={() => setDrag(null)}
          onPointerLeave={() => setHover(null)}
          role="img"
          aria-label="Response curve: input magnitude versus output"
        >
          {gridLines.map((v) => (
            <g key={v} stroke={v === 0 || v === 1 ? '#2a3442' : v === 0.5 ? '#1f2833' : '#141a23'} strokeWidth={1}>
              <line x1={px(v)} y1={py(0)} x2={px(v)} y2={py(1)} />
              <line x1={px(0)} y1={py(v)} x2={px(1)} y2={py(v)} />
            </g>
          ))}
          <line x1={px(0)} y1={py(0)} x2={px(1)} y2={py(1)} stroke="#3a4657" strokeDasharray="3 4" />
          {[0, 0.5, 1].map((v) => (
            <g key={v} className="num" fontSize={8.5} fill="#5b687c">
              <text x={px(v)} y={SIZE - 9} textAnchor="middle">
                {v}
              </text>
              <text x={PAD - 6} y={py(v) + 3} textAnchor="end">
                {v}
              </text>
            </g>
          ))}
          <text x={px(1)} y={SIZE - 9} textAnchor="end" fontSize={8} fill="#5b687c" letterSpacing={1.2} dx={-14}>
            INPUT
          </text>
          <text x={PAD + 4} y={PAD - 8} fontSize={8} fill="#5b687c" letterSpacing={1.2}>
            OUTPUT
          </text>

          <path d={curvePath(f)} fill="none" stroke="var(--color-out)" strokeWidth={2} strokeLinejoin="round" />
          <path ref={guideRef} fill="none" stroke="var(--color-raw)" strokeOpacity={0.35} strokeDasharray="2 3" />
          <circle ref={dotRef} r={5} fill="var(--color-raw)" stroke="#07090d" strokeWidth={2} cx={px(0)} cy={py(0)} />

          {isSpline &&
            knots.map((k, i) => {
              const fixed = i === 0 || i === knots.length - 1;
              return (
                <g key={i}>
                  <circle
                    cx={px(k.x)}
                    cy={py(k.y)}
                    r={12}
                    fill="transparent"
                    className={fixed ? '' : 'cursor-grab'}
                    onPointerDown={(e) => {
                      if (fixed || e.button !== 0) return;
                      e.stopPropagation();
                      (e.currentTarget.ownerSVGElement as SVGSVGElement).setPointerCapture(e.pointerId);
                      setDrag(i);
                    }}
                    onPointerEnter={() => setHover(i)}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      removePoint(i);
                    }}
                    onDoubleClick={(e) => e.stopPropagation()}
                  />
                  <circle
                    cx={px(k.x)}
                    cy={py(k.y)}
                    r={drag === i || hover === i ? 6 : 4.5}
                    fill={fixed ? '#2a3442' : '#07090d'}
                    stroke={fixed ? '#5b687c' : 'var(--color-out)'}
                    strokeWidth={2}
                    pointerEvents="none"
                  />
                  {(drag === i || hover === i) && !fixed && (
                    <text x={px(k.x) + 9} y={py(k.y) - 9} fontSize={9} fill="#d5dde8" className="num" pointerEvents="none">
                      {k.x.toFixed(2)}, {k.y.toFixed(2)}
                    </text>
                  )}
                </g>
              );
            })}
        </svg>
        {isSpline && (
          <div className="pointer-events-none absolute right-2 bottom-7 text-right text-[10px] leading-tight text-ink-3">
            drag · dbl-click add · right-click remove
            <br />
            Fritsch–Carlson monotone
          </div>
        )}
      </div>
      {cfg.response_curve === 'power' && (
        <Slider
          label="Power exponent"
          value={cfg.curve_exponent}
          min={0.2}
          max={4}
          step={0.01}
          onChange={(v) => studio.updateStick(stick, { curve_exponent: v })}
          format={(v) => `t^${v.toFixed(2)}`}
          onReset={() => studio.updateStick(stick, { curve_exponent: 1 })}
        />
      )}
      {isSpline && (
        <div className="flex gap-2">
          <button
            type="button"
            className="text-[11px] text-ink-3 hover:text-ink"
            onClick={() => writeKnots([0, 0.25, 0.5, 0.75, 1].map((x) => ({ x, y: x })))}
          >
            Reset spline to linear
          </button>
          <span className="num ml-auto text-[11px] text-ink-3">{knots.length} knots</span>
        </div>
      )}
    </div>
  );
}

/** Compact read-only curve thumbnail (used for triggers). */
export function CurveThumb({ curve, exponent, className }: { curve: ResponseCurve; exponent: number; className?: string }) {
  const f = curveFn(curve, exponent);
  let d = '';
  for (let i = 0; i <= 40; i++) d += `${i ? 'L' : 'M'}${(i / 40) * 40},${40 - f(i / 40) * 40}`;
  return (
    <svg viewBox="-2 -2 44 44" className={className} aria-hidden>
      <rect x={0} y={0} width={40} height={40} fill="none" stroke="#1d2531" />
      <path d="M0,40L40,0" stroke="#2a3442" strokeDasharray="2 2" />
      <path d={d} fill="none" stroke="var(--color-out)" strokeWidth={1.75} />
    </svg>
  );
}
