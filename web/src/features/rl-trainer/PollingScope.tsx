// Polling-rate & processing-latency oscilloscope (last 120 frames).

import { Activity, Pause, Play } from 'lucide-react';
import { useRef, useState } from 'react';
import { Button } from '../../components/ui';
import { C, MONO, label, rgba } from './canvasKit';
import { useAnimationFrame, useHiDpiCanvas, useLatest } from './hooks';
import { HZ_TIERS, detectHzTier, mean, percentile } from './stats';
import { Card, Metric, Pill, fmt, type Tone } from './TrainerUi';

interface Props {
  pollRateHz: number;
  latencyUs: number;
}

const FRAMES = 120;

interface ScopeStats {
  avgHz: number;
  minHz: number;
  maxHz: number;
  jitterHz: number;
  minUs: number;
  avgUs: number;
  p99Us: number;
  tier: number;
}

function computeStats(hz: Float64Array, us: Float64Array, n: number): ScopeStats {
  const H = Array.from(hz.subarray(0, n)).filter((v) => v > 0);
  const U = Array.from(us.subarray(0, n)).filter((v) => v > 0);
  const avgHz = mean(H);
  const sd = H.length ? Math.sqrt(mean(H.map((v) => (v - avgHz) ** 2))) : 0;
  return {
    avgHz,
    minHz: H.length ? Math.min(...H) : 0,
    maxHz: H.length ? Math.max(...H) : 0,
    jitterHz: sd,
    minUs: U.length ? Math.min(...U) : 0,
    avgUs: mean(U),
    p99Us: percentile(U, 99),
    tier: detectHzTier(avgHz),
  };
}

const tierTone = (t: number): Tone => (t >= 1000 ? 'good' : t >= 500 ? 'info' : t >= 250 ? 'warn' : t > 0 ? 'bad' : 'neutral');

export function PollingScope({ pollRateHz, latencyUs }: Props) {
  const [paused, setPaused] = useState(false);
  const [stats, setStats] = useState<ScopeStats>(() => computeStats(new Float64Array(0), new Float64Array(0), 0));
  const { wrapRef, canvasRef, begin } = useHiDpiCanvas(0.36, 280);
  const live = useLatest({ pollRateHz, latencyUs, paused });

  // Ring buffers, stored oldest → newest via a write head.
  const hz = useRef(new Float64Array(FRAMES));
  const us = useRef(new Float64Array(FRAMES));
  const head = useRef(0);
  const count = useRef(0);
  const lastStats = useRef(0);

  useAnimationFrame((now) => {
    const L = live.current;
    if (!L.paused) {
      hz.current[head.current] = Number.isFinite(L.pollRateHz) ? Math.max(0, L.pollRateHz) : 0;
      us.current[head.current] = Number.isFinite(L.latencyUs) ? Math.max(0, L.latencyUs) : 0;
      head.current = (head.current + 1) % FRAMES;
      count.current = Math.min(FRAMES, count.current + 1);
    }
    if (now - lastStats.current > 200) {
      lastStats.current = now;
      setStats(computeStats(hz.current, us.current, count.current));
    }
    draw();
  });

  function draw() {
    const f = begin();
    if (!f) return;
    const { ctx, w, h } = f;
    ctx.fillStyle = '#080b10';
    ctx.fillRect(0, 0, w, h);
    const padL = 46;
    const padR = 52;
    const padT = 12;
    const padB = 20;
    const gw = w - padL - padR;
    const gh = h - padT - padB;
    const n = count.current;

    // Ordered copies (oldest → newest)
    const H: number[] = [];
    const U: number[] = [];
    for (let i = 0; i < n; i++) {
      const k = (head.current - n + i + FRAMES) % FRAMES;
      H.push(hz.current[k]);
      U.push(us.current[k]);
    }
    const maxHzSeen = H.length ? Math.max(...H) : 0;
    const tier = detectHzTier(mean(H.filter((v) => v > 0)));
    const hzMax = Math.max(150, (tier || maxHzSeen) * 1.3, maxHzSeen * 1.1);
    const usMax = Math.max(50, percentile(U.filter((v) => v > 0), 99) * 1.4, 1);

    // Grid
    ctx.lineWidth = 1;
    ctx.font = `500 9px ${MONO}`;
    for (let g = 0; g <= 4; g++) {
      const y = padT + (gh * g) / 4;
      ctx.strokeStyle = g === 4 ? C.axis : C.grid;
      ctx.beginPath();
      ctx.moveTo(padL, y);
      ctx.lineTo(padL + gw, y);
      ctx.stroke();
      label(ctx, `${Math.round(hzMax * (1 - g / 4))}`, padL - 6, y, rgba(C.raw, 0.75), 9, 'right');
      label(ctx, `${Math.round(usMax * (1 - g / 4))}`, padL + gw + 6, y, rgba(C.rl, 0.75), 9, 'left');
    }
    for (let v = 0; v <= FRAMES; v += 20) {
      const x = padL + (gw * v) / FRAMES;
      ctx.strokeStyle = C.grid;
      ctx.beginPath();
      ctx.moveTo(x, padT);
      ctx.lineTo(x, padT + gh);
      ctx.stroke();
    }
    label(ctx, 'Hz', padL - 6, h - 8, C.raw, 9, 'right');
    label(ctx, 'µs', padL + gw + 6, h - 8, C.rl, 9, 'left');
    label(ctx, `−${FRAMES} frames`, padL, h - 8, C.ink3, 9, 'left');
    label(ctx, 'now', padL + gw, h - 8, C.ink3, 9, 'right');

    // Tier reference line
    if (tier) {
      const y = padT + gh * (1 - tier / hzMax);
      ctx.setLineDash([3, 5]);
      ctx.strokeStyle = rgba(C.raw, 0.35);
      ctx.beginPath();
      ctx.moveTo(padL, y);
      ctx.lineTo(padL + gw, y);
      ctx.stroke();
      ctx.setLineDash([]);
      label(ctx, `${tier} Hz tier`, padL + 6, y - 7, rgba(C.raw, 0.6), 9, 'left');
    }

    // Traces, right-aligned so the newest frame sits at "now"
    const xAt = (i: number) => padL + gw * ((FRAMES - n + i) / (FRAMES - 1));
    const trace = (vals: number[], max: number, col: string, fill: boolean) => {
      if (vals.length < 2) return;
      ctx.beginPath();
      vals.forEach((v, i) => {
        const x = xAt(i);
        const y = padT + gh * (1 - Math.min(1, v / max));
        if (i) ctx.lineTo(x, y);
        else ctx.moveTo(x, y);
      });
      if (fill) {
        ctx.save();
        ctx.lineTo(xAt(vals.length - 1), padT + gh);
        ctx.lineTo(xAt(0), padT + gh);
        ctx.closePath();
        const g = ctx.createLinearGradient(0, padT, 0, padT + gh);
        g.addColorStop(0, rgba(col, 0.22));
        g.addColorStop(1, rgba(col, 0));
        ctx.fillStyle = g;
        ctx.fill();
        ctx.restore();
        ctx.beginPath();
        vals.forEach((v, i) => {
          const y = padT + gh * (1 - Math.min(1, v / max));
          if (i) ctx.lineTo(xAt(i), y);
          else ctx.moveTo(xAt(i), y);
        });
      }
      ctx.strokeStyle = col;
      ctx.lineWidth = 1.75;
      ctx.lineJoin = 'round';
      ctx.stroke();
    };
    trace(H, hzMax, C.raw, true);
    trace(U, usMax, C.rl, false);

    if (!maxHzSeen) label(ctx, 'NO TELEMETRY — connect a controller or start the daemon', padL + gw / 2, padT + gh / 2, C.ink3, 11);
  }

  const tierLabel = stats.tier ? `${stats.tier >= 1000 ? `${stats.tier / 1000}k` : stats.tier} Hz` : 'idle';

  return (
    <div className="grid gap-3 lg:grid-cols-[minmax(0,1fr)_340px]">
      <Card
        title={
          <span className="flex items-center gap-1.5">
            <Activity size={12} /> Oscilloscope
          </span>
        }
        right={
          <div className="flex items-center gap-2">
            <span className="flex items-center gap-1 text-[11px] text-raw">
              <span className="inline-block h-[2px] w-3 bg-raw" /> poll Hz
            </span>
            <span className="flex items-center gap-1 text-[11px] text-rl">
              <span className="inline-block h-[2px] w-3 bg-rl" /> latency µs
            </span>
            <Button variant="outline" onClick={() => setPaused((p) => !p)} title={paused ? 'Resume' : 'Pause'}>
              {paused ? <Play size={13} /> : <Pause size={13} />}
            </Button>
          </div>
        }
      >
        <div ref={wrapRef} className="overflow-hidden rounded-md border border-line">
          <canvas ref={canvasRef} aria-label="Polling rate and latency over the last 120 frames" />
        </div>
        <div className="mt-2.5 flex flex-wrap gap-1.5">
          {HZ_TIERS.map((t) => (
            <Pill key={t} tone={t === stats.tier ? tierTone(t) : 'neutral'} className={t === stats.tier ? '' : 'opacity-50'}>
              {t >= 1000 ? `${t / 1000}k` : t}
            </Pill>
          ))}
        </div>
      </Card>

      <div className="flex min-w-0 flex-col gap-3">
        <Card title="Detected tier">
          <div className="flex items-center gap-3">
            <div className="num shrink-0 rounded-lg border-2 px-3 py-2 text-[22px] font-bold whitespace-nowrap" style={{ borderColor: stats.tier ? C.raw : C.line2, color: stats.tier ? C.raw : C.ink3 }}>
              {tierLabel}
            </div>
            <div className="text-[12px] leading-snug text-ink-3">
              {stats.tier >= 1000
                ? 'Excellent — sub-millisecond input reports.'
                : stats.tier >= 500
                  ? 'Good. Overclocking to 1 kHz can shave ~1 ms.'
                  : stats.tier
                    ? 'Low polling rate — consider wired USB or an overclock.'
                    : 'Waiting for telemetry…'}
            </div>
          </div>
        </Card>
        <Card title="Polling">
          <div className="grid grid-cols-2 gap-2">
            <Metric label="Avg rate" value={fmt(stats.avgHz, 0)} unit="Hz" tone="info" />
            <Metric label="Interval" value={stats.avgHz ? fmt(1e6 / stats.avgHz, 0) : '—'} unit={stats.avgHz ? 'µs' : undefined} />
            <Metric label="Min / max" value={`${fmt(stats.minHz, 0)} / ${fmt(stats.maxHz, 0)}`} unit="Hz" />
            <Metric label="Rate jitter" value={fmt(stats.jitterHz, 1)} unit="Hz σ" tone={stats.avgHz && stats.jitterHz / stats.avgHz > 0.1 ? 'warn' : 'neutral'} />
          </div>
        </Card>
        <Card title="Processing latency">
          <div className="grid grid-cols-3 gap-2">
            <Metric label="Min" value={fmt(stats.minUs, 0)} unit="µs" />
            <Metric label="Avg" value={fmt(stats.avgUs, 0)} unit="µs" tone="warn" />
            <Metric label="p99" value={fmt(stats.p99Us, 0)} unit="µs" tone={stats.p99Us > 1000 ? 'bad' : stats.p99Us > 250 ? 'warn' : 'good'} />
          </div>
        </Card>
      </div>
    </div>
  );
}
