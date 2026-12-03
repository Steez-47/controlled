// 2D sensitivity heatmap: local gain ‖J(x, y)‖ of the stick transform, or the
// diagonal reach / saturation map, with a hover inspector.

import { Crosshair, Flame } from 'lucide-react';
import { useEffect, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react';
import { stickMapper } from '../../math/deadzone';
import type { Profile, Vec2 } from '../../math/types';
import { Segmented } from '../../components/ui';
import { PALETTE, prepareCanvas, useSquareSize, viewTransform } from './canvasKit';
import {
  computeGainField,
  DEADZONE_RGB,
  GAIN_SCALE_MAX,
  gainColor,
  gainGradientCss,
  sampleGain,
  SATURATED_RGB,
  type GainNorm,
  type GainSample,
  type HeatmapMode,
} from './heatmapMath';

const EXTENT = 1.06;
const RES = 132;

export interface SensitivityHeatmapProps {
  a: Profile;
  b: Profile;
  raw: Vec2;
}

type Target = 'A' | 'B';

function renderField(cfgKey: Profile['left_stick'], mode: HeatmapMode, norm: GainNorm): HTMLCanvasElement | null {
  if (typeof document === 'undefined') return null;
  const field = computeGainField(cfgKey, RES, mode, norm);
  const off = document.createElement('canvas');
  off.width = RES;
  off.height = RES;
  const ctx = off.getContext('2d');
  if (!ctx) return null;
  const img = ctx.createImageData(RES, RES);
  for (let k = 0; k < field.values.length; k++) {
    const v = field.values[k];
    const o = k * 4;
    if (Number.isNaN(v)) {
      img.data[o + 3] = 0;
      continue;
    }
    const [r, g, b] = gainColor(v, field.saturated[k] === 1);
    img.data[o] = r;
    img.data[o + 1] = g;
    img.data[o + 2] = b;
    img.data[o + 3] = 255;
  }
  ctx.putImageData(img, 0, 0);
  return off;
}

export function SensitivityHeatmap({ a, b, raw }: SensitivityHeatmapProps) {
  const [target, setTarget] = useState<Target>('A');
  const [mode, setMode] = useState<HeatmapMode>('jacobian');
  const [norm, setNorm] = useState<GainNorm>('spectral');
  const [hover, setHover] = useState<GainSample | null>(null);
  const wrap = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const size = useSquareSize(wrap, 320);
  const profile = target === 'A' ? a : b;
  const cfg = profile.left_stick;
  const map = useMemo(() => stickMapper(cfg), [cfg]);
  const image = useMemo(() => renderField(cfg, mode, norm), [cfg, mode, norm]);
  const probe = hover ?? sampleGain(map, raw.x, raw.y, norm);

  useEffect(() => {
    const cv = canvas.current;
    if (!cv) return;
    const ctx = prepareCanvas(cv, size);
    if (!ctx) return;
    const { X, Y, k } = viewTransform(size, EXTENT);
    ctx.clearRect(0, 0, size, size);
    ctx.fillStyle = '#07090d';
    ctx.fillRect(0, 0, size, size);
    if (image) {
      ctx.save();
      ctx.beginPath();
      ctx.arc(X(0), Y(0), k, 0, Math.PI * 2);
      ctx.clip();
      ctx.imageSmoothingEnabled = true;
      ctx.imageSmoothingQuality = 'high';
      ctx.drawImage(image, X(-1), Y(1), 2 * k, 2 * k);
      ctx.restore();
    }
    // Guides
    ctx.strokeStyle = 'rgba(7,9,13,0.55)';
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(X(-1), Y(0));
    ctx.lineTo(X(1), Y(0));
    ctx.moveTo(X(0), Y(-1));
    ctx.lineTo(X(0), Y(1));
    ctx.stroke();
    if (mode === 'diagonal') {
      ctx.setLineDash([3, 4]);
      ctx.strokeStyle = 'rgba(248,250,252,0.35)';
      ctx.beginPath();
      const d = Math.SQRT1_2;
      ctx.moveTo(X(-d), Y(-d));
      ctx.lineTo(X(d), Y(d));
      ctx.moveTo(X(-d), Y(d));
      ctx.lineTo(X(d), Y(-d));
      ctx.stroke();
      ctx.setLineDash([]);
    }
    ctx.strokeStyle = PALETTE.gate;
    ctx.beginPath();
    ctx.arc(X(0), Y(0), k, 0, Math.PI * 2);
    ctx.stroke();
    // Live stick
    ctx.strokeStyle = PALETTE.raw;
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    ctx.arc(X(raw.x), Y(raw.y), 5, 0, Math.PI * 2);
    ctx.stroke();
    // Hover crosshair
    if (hover) {
      ctx.strokeStyle = '#f8fafc';
      ctx.lineWidth = 1;
      const hx = X(hover.raw.x);
      const hy = Y(hover.raw.y);
      ctx.beginPath();
      ctx.moveTo(hx - 8, hy);
      ctx.lineTo(hx + 8, hy);
      ctx.moveTo(hx, hy - 8);
      ctx.lineTo(hx, hy + 8);
      ctx.stroke();
    }
  }, [size, image, raw.x, raw.y, hover, mode]);

  const onMove = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const p = viewTransform(rect.width, EXTENT).toStick(e.clientX - rect.left, e.clientY - rect.top);
    if (Math.hypot(p.x, p.y) > 1) {
      setHover(null);
      return;
    }
    setHover(sampleGain(map, p.x, p.y, norm));
  };

  const value = mode === 'jacobian' ? probe.gain : probe.reach;
  const zone = probe.saturated ? 'Saturated (clamped)' : value <= 1e-4 ? 'Deadzone' : value < 0.95 ? 'Damped' : value <= 1.1 ? 'Linear' : value < 1.5 ? 'Boosted' : 'Accelerated';
  const swatch = gainColor(value, probe.saturated);

  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center gap-2">
        <div className="w-[150px]">
          <Segmented<Target>
            size="sm"
            value={target}
            onChange={setTarget}
            accent={target === 'A' ? 'out' : 'ring'}
            options={[
              { value: 'A', label: 'A · Active' },
              { value: 'B', label: 'B · Compare' },
            ]}
          />
        </div>
        <div className="w-[260px]">
          <Segmented<HeatmapMode>
            size="sm"
            value={mode}
            onChange={setMode}
            accent="rl"
            options={[
              { value: 'jacobian', label: 'Jacobian ‖J‖', hint: 'Local sensitivity: how much output moves per unit of stick travel' },
              { value: 'diagonal', label: 'Diagonal gain / saturation', hint: '|out| / |raw| reach ratio with clamped regions highlighted' },
            ]}
          />
        </div>
        {mode === 'jacobian' && (
          <div className="w-[170px]">
            <Segmented<GainNorm>
              size="sm"
              value={norm}
              onChange={setNorm}
              accent="raw"
              options={[
                { value: 'spectral', label: 'Spectral', hint: 'Largest singular value of J' },
                { value: 'frobenius', label: 'Frobenius', hint: '‖J‖_F / √2 (RMS stretch)' },
              ]}
            />
          </div>
        )}
      </div>

      <div className="grid grid-cols-1 gap-4 md:grid-cols-[minmax(0,1fr)_240px]">
        <div ref={wrap} className="aspect-square w-full max-w-[520px] overflow-hidden rounded-lg border border-line">
          <canvas
            ref={canvas}
            className="block cursor-crosshair touch-none"
            onPointerMove={onMove}
            onPointerLeave={() => setHover(null)}
            aria-label="Sensitivity heatmap"
          />
        </div>

        <div className="space-y-3">
          <div className="rounded-lg border border-line bg-panel-2 p-3">
            <div className="mb-2 flex items-center gap-1.5">
              <Crosshair size={12} className="text-ink-2" />
              <span className="label">{hover ? 'Cursor inspector' : 'Live stick'}</span>
            </div>
            <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-[11px]">
              <dt className="text-ink-3">raw</dt>
              <dd className="num text-right text-raw">
                ({probe.raw.x.toFixed(3)}, {probe.raw.y.toFixed(3)})
              </dd>
              <dt className="text-ink-3">output</dt>
              <dd className="num text-right text-out">
                ({probe.out.x.toFixed(3)}, {probe.out.y.toFixed(3)})
              </dd>
              <dt className="text-ink-3">‖J‖ gain</dt>
              <dd className="num text-right text-ink">×{probe.gain.toFixed(3)}</dd>
              <dt className="text-ink-3">radial gain</dt>
              <dd className="num text-right text-ink">×{probe.radialGain.toFixed(3)}</dd>
              <dt className="text-ink-3">reach |o|/|r|</dt>
              <dd className="num text-right text-ink">×{probe.reach.toFixed(3)}</dd>
            </dl>
            <div className="mt-2 flex items-center gap-2 rounded-md border border-line bg-panel px-2 py-1 text-[11px]">
              <span className="h-[10px] w-[10px] rounded-sm" style={{ background: `rgb(${swatch.map(Math.round).join(',')})` }} />
              <span className="text-ink">{zone}</span>
            </div>
          </div>

          <div className="rounded-lg border border-line bg-panel-2 p-3">
            <div className="mb-2 flex items-center gap-1.5">
              <Flame size={12} className="text-ink-2" />
              <span className="label">{mode === 'jacobian' ? 'Local gain ‖J‖' : 'Reach multiplier'}</span>
            </div>
            <div className="relative h-[10px] rounded-full" style={{ background: gainGradientCss() }} />
            <div className="relative mt-1 h-[28px] text-[10px] text-ink-3">
              {[
                { g: 0, t: '0.0', s: 'Deadzone' },
                { g: 1, t: '1.0', s: 'Linear' },
                { g: 1.5, t: '1.5+', s: 'Accel' },
              ].map((m) => (
                <span
                  key={m.t}
                  className="absolute flex -translate-x-1/2 flex-col items-center leading-tight first:translate-x-0 first:items-start"
                  style={{ left: `${(m.g / GAIN_SCALE_MAX) * 100}%` }}
                >
                  <span className="num text-ink-2">{m.t}</span>
                  <span>{m.s}</span>
                </span>
              ))}
            </div>
            <div className="mt-2 flex flex-wrap gap-x-3 gap-y-1 text-[10px] text-ink-3">
              <span className="inline-flex items-center gap-1">
                <span className="h-[9px] w-[9px] rounded-sm" style={{ background: `rgb(${DEADZONE_RGB.join(',')})`, outline: '1px solid #2a3442' }} />
                Deadzone (0)
              </span>
              <span className="inline-flex items-center gap-1">
                <span className="h-[9px] w-[9px] rounded-sm" style={{ background: `rgb(${SATURATED_RGB.join(',')})` }} />
                Saturated / clamped
              </span>
            </div>
            <p className="mt-2 text-[10.5px] leading-snug text-ink-3">
              {mode === 'jacobian'
                ? 'How far the output moves per unit of stick travel at each point. Above 1.0 the config is amplifying your thumb; violet means pushing outward changes nothing.'
                : 'How far the output reaches relative to the raw stick radius. Square gates hit ~1.41 on the diagonals (dashed); violet shows where the output is pinned to the gate.'}
            </p>
          </div>
        </div>
      </div>
    </div>
  );
}
