// Speedflip trainer: ideal flip cone + cancel zone canvas, live/mouse/simulated input, grading & tuning.

import { History, MousePointer2, Play, Trash2 } from 'lucide-react';
import { useMemo, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react';
import { Button, Kbd, Segmented, Toggle, cx } from '../../components/ui';
import { stickMapper } from '../../math/deadzone';
import type { Profile, StickConfig, Vec2 } from '../../math/types';
import { C, GRADE_COLOR, dot, drawPlaneBase, label, makePlane, rgba, trail, wedge, type Plane } from './canvasKit';
import { useAnimationFrame, useHiDpiCanvas, useLatest, useTrainerButtons } from './hooks';
import {
  SPEEDFLIP,
  SpeedflipDetector,
  randomSpeedflipParams,
  simulateSpeedflip,
  suggestSpeedflipTuning,
  type FlipSide,
  type SpeedflipReport,
  type TrainerSample,
} from './speedflipAnalyzer';
import { mean } from './stats';
import { Card, Metric, Pill, SuggestionButton, fmt, type Tone } from './TrainerUi';

interface Props {
  profile: Profile;
  liveLeftOutput: Vec2;
  onApplyStickPatch: (patch: Partial<StickConfig>) => void;
}

interface Attempt extends SpeedflipReport {
  id: number;
  source: Source;
}

type Source = 'controller' | 'mouse' | 'sim';
const TRAIL_LEN = 36;
const RAD = Math.PI / 180;

const clampUnit = (v: Vec2): Vec2 => {
  const r = Math.hypot(v.x, v.y);
  return r > 1 ? { x: v.x / r, y: v.y / r } : v;
};

export function SpeedflipTrainer({ profile, liveLeftOutput, onApplyStickPatch }: Props) {
  const [side, setSide] = useState<FlipSide>('left');
  const [history, setHistory] = useState<Attempt[]>([]);
  const [autoBoost, setAutoBoost] = useState(true);
  const [simulating, setSimulating] = useState(false);
  const { wrapRef, canvasRef, begin } = useHiDpiCanvas(1, 460);
  const getButtons = useTrainerButtons();

  const mapper = useMemo(() => stickMapper(profile.left_stick), [profile.left_stick]);
  const live = useLatest({ liveLeftOutput, mapper, side, autoBoost, dodge: profile.rocket_league.dodge_deadzone, history });

  const detector = useRef(new SpeedflipDetector(side));
  const nextId = useRef(1);
  const trailPts = useRef<Vec2[]>([]);
  const drag = useRef({ active: false, raw: { x: 0, y: 0 } as Vec2, jumpBtn: false });
  const sim = useRef<{ samples: TrainerSample[]; start: number; i: number } | null>(null);
  const planeRef = useRef<Plane | null>(null);
  const lastSim = useRef<TrainerSample>({ t: 0, x: 0, y: 0, jump: false, boost: true });

  detector.current.expectedSide = side;

  const feed = (s: TrainerSample, source: Source) => {
    const t = trailPts.current;
    t.push({ x: s.x, y: s.y });
    if (t.length > TRAIL_LEN) t.shift();
    const report = detector.current.push(s);
    if (report) setHistory((h) => [...h.slice(-24), { ...report, id: nextId.current++, source }]);
    return s;
  };

  useAnimationFrame((now) => {
    const L = live.current;
    const btn = getButtons();
    let cur: TrainerSample;
    let source: Source = 'controller';
    const sm = sim.current;
    if (sm) {
      source = 'sim';
      const el = now - sm.start;
      while (sm.i < sm.samples.length && sm.samples[sm.i].t <= el) {
        const s = sm.samples[sm.i++];
        lastSim.current = feed({ ...s, t: sm.start + s.t }, 'sim');
      }
      cur = lastSim.current;
      if (sm.i >= sm.samples.length) {
        sim.current = null;
        setSimulating(false);
      }
    } else {
      const d = drag.current;
      if (d.active) source = 'mouse';
      const stick = d.active ? L.mapper(d.raw.x, d.raw.y) : L.liveLeftOutput;
      cur = feed(
        { t: now, x: stick.x, y: stick.y, jump: btn.jump || d.jumpBtn, boost: btn.boost || (d.active && L.autoBoost) },
        source,
      );
    }
    draw(cur, source, btn.gamepad, L.side, L.dodge, L.history[L.history.length - 1]);
  });

  function draw(cur: TrainerSample, source: Source, pad: string | null, sd: FlipSide, dodge: number, last?: Attempt) {
    const f = begin();
    if (!f) return;
    const { ctx, w, h } = f;
    const p = makePlane(w, h);
    planeRef.current = p;
    drawPlaneBase(ctx, w, h, p);
    const sx = sd === 'left' ? 1 : -1; // math angle offset direction from forward (90°)
    const fwd = 90 * RAD;

    // RL dodge threshold (square, output space)
    const dd = Math.max(0, Math.min(1, dodge));
    ctx.setLineDash([3, 4]);
    ctx.strokeStyle = rgba(C.dodge, 0.45);
    ctx.lineWidth = 1;
    ctx.strokeRect(p.X(-dd), p.Y(dd), 2 * dd * p.k, 2 * dd * p.k);
    ctx.setLineDash([]);

    // Flip cone: acceptable 20–40°, ideal 25–35°
    const coneA = (off: number) => fwd + sx * off * RAD;
    const span = (a: number, b: number) => [Math.min(coneA(a), coneA(b)), Math.max(coneA(a), coneA(b))] as const;
    let [a0, a1] = span(SPEEDFLIP.idealAngleMin - 5, SPEEDFLIP.idealAngleMax + 5);
    wedge(ctx, p, a0, a1, 0.15, 1.08);
    ctx.fillStyle = rgba(C.out, 0.06);
    ctx.fill();
    [a0, a1] = span(SPEEDFLIP.idealAngleMin, SPEEDFLIP.idealAngleMax);
    wedge(ctx, p, a0, a1, 0.15, 1.08);
    const g = ctx.createRadialGradient(p.cx, p.cy, 0.15 * p.k, p.cx, p.cy, 1.08 * p.k);
    g.addColorStop(0, rgba(C.out, 0.04));
    g.addColorStop(1, rgba(C.out, 0.32));
    ctx.fillStyle = g;
    ctx.fill();
    ctx.strokeStyle = rgba(C.out, 0.7);
    ctx.lineWidth = 1;
    ctx.stroke();
    const mid = coneA(SPEEDFLIP.idealAngle);
    ctx.setLineDash([2, 3]);
    ctx.beginPath();
    ctx.moveTo(p.X(0), p.Y(0));
    ctx.lineTo(p.X(Math.cos(mid) * 1.08), p.Y(Math.sin(mid) * 1.08));
    ctx.stroke();
    ctx.setLineDash([]);
    label(ctx, 'FLIP 25–35°', p.X(Math.cos(mid) * 0.62), p.Y(Math.sin(mid) * 0.62) - 12, rgba(C.out, 0.9), Math.max(9, p.size * 0.022));

    // Cancel target: straight down (±5° ideal, ±15° acceptable), below the cancel threshold
    const down = 270 * RAD;
    wedge(ctx, p, down - 15 * RAD, down + 15 * RAD, -SPEEDFLIP.cancelThresholdY, 1.08);
    ctx.fillStyle = rgba(C.ring, 0.07);
    ctx.fill();
    wedge(ctx, p, down - 5 * RAD, down + 5 * RAD, -SPEEDFLIP.cancelThresholdY, 1.08);
    ctx.fillStyle = rgba(C.ring, 0.3);
    ctx.fill();
    ctx.strokeStyle = rgba(C.ring, 0.75);
    ctx.stroke();
    const ty = SPEEDFLIP.cancelThresholdY;
    const tx = Math.sqrt(1 - ty * ty);
    ctx.setLineDash([4, 4]);
    ctx.strokeStyle = rgba(C.ring, 0.45);
    ctx.beginPath();
    ctx.moveTo(p.X(-tx), p.Y(ty));
    ctx.lineTo(p.X(tx), p.Y(ty));
    ctx.stroke();
    ctx.setLineDash([]);
    label(ctx, 'CANCEL ↓', p.X(0), p.Y(ty) - 10, rgba(C.ring, 0.9), Math.max(9, p.size * 0.022));
    label(ctx, 'FORWARD', p.X(0), p.Y(1.08), rgba(C.ink2, 0.6), Math.max(8, p.size * 0.019));

    // Last attempt trajectory
    if (last && last.trace.length > 1) {
      const col = GRADE_COLOR[last.grade];
      ctx.lineWidth = 2;
      ctx.strokeStyle = rgba(col, 0.75);
      ctx.lineJoin = 'round';
      ctx.beginPath();
      last.trace.forEach((q, i) => (i ? ctx.lineTo(p.X(q.x), p.Y(q.y)) : ctx.moveTo(p.X(q.x), p.Y(q.y))));
      ctx.stroke();
      dot(ctx, p.X(last.flip_x), p.Y(last.flip_y), 5, col, 10);
      label(ctx, 'F', p.X(last.flip_x) + 11, p.Y(last.flip_y) - 9, col, 10);
      if (last.cancel_detected) {
        const cq = last.trace.find((q) => q.t >= last.cancel_time_ms - 1e-6);
        if (cq) {
          dot(ctx, p.X(cq.x), p.Y(cq.y), 4.5, col, 10);
          label(ctx, `C ${last.cancel_time_ms.toFixed(0)}ms`, p.X(cq.x) + (cq.x >= 0 ? 12 : -12), p.Y(cq.y) - 12, col, 10, cq.x >= 0 ? 'left' : 'right');
        }
      }
    }

    // Live trail + reticle
    trail(ctx, p, trailPts.current, source === 'sim' ? C.ring : C.raw, 2.25);
    dot(ctx, p.X(cur.x), p.Y(cur.y), 6.5, source === 'sim' ? C.ring : C.raw, 14);
    dot(ctx, p.X(cur.x), p.Y(cur.y), 2.5, '#ffffff');

    // HUD
    const pill = (x: number, text: string, on: boolean, col: string) => {
      ctx.font = `700 10px 'JetBrains Mono', ui-monospace, monospace`;
      const tw = ctx.measureText(text).width + 14;
      ctx.fillStyle = on ? rgba(col, 0.9) : 'rgba(22,28,38,0.9)';
      ctx.strokeStyle = on ? col : '#41414f';
      ctx.beginPath();
      ctx.roundRect(x, 10, tw, 18, 9);
      ctx.fill();
      ctx.stroke();
      label(ctx, text, x + tw / 2, 19.5, on ? '#101014' : C.ink3, 10);
      return x + tw + 6;
    };
    let x = pill(10, 'JUMP', cur.jump, C.out);
    x = pill(x, 'BOOST', cur.boost, C.rl);
    if (detector.current.armed) pill(x, '● REC', true, C.dodge);
    const src = source === 'sim' ? 'SIMULATION' : source === 'mouse' ? 'MOUSE DRAG' : pad ? 'GAMEPAD + LIVE' : 'LIVE STICK';
    label(ctx, src, w - 10, 19, C.ink3, 10, 'right');
  }

  // ── Mouse-drag practice ──
  const toStick = (e: ReactPointerEvent<HTMLCanvasElement>): Vec2 => {
    const p = planeRef.current;
    const r = e.currentTarget.getBoundingClientRect();
    if (!p) return { x: 0, y: 0 };
    return clampUnit(p.inv(e.clientX - r.left, e.clientY - r.top));
  };
  const onDown = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    if (sim.current) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    if (e.button === 0) drag.current = { ...drag.current, active: true, raw: toStick(e) };
    if (e.button === 2) drag.current.jumpBtn = true;
  };
  const onMove = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    drag.current.jumpBtn = (e.buttons & 2) !== 0;
    if (drag.current.active) drag.current.raw = toStick(e);
  };
  const onUp = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    if (e.button === 0) drag.current = { ...drag.current, active: false, raw: { x: 0, y: 0 } };
    if (e.button === 2) drag.current.jumpBtn = false;
  };

  const simulate = () => {
    detector.current.reset();
    sim.current = { samples: simulateSpeedflip(randomSpeedflipParams(side)), start: performance.now() + 120, i: 0 };
    setSimulating(true);
  };

  const last = history[history.length - 1];
  const suggestions = useMemo(() => suggestSpeedflipTuning(history, profile.left_stick, side), [history, profile.left_stick, side]);
  const scores = history.map((h) => h.score);
  const sRate = history.length ? history.filter((h) => h.grade === 'S').length / history.length : 0;

  const angleTone: Tone = !last ? 'neutral' : last.flip_angle_deg >= 25 && last.flip_angle_deg <= 35 ? 'good' : Math.abs(last.flip_angle_deg - 30) < 12 ? 'warn' : 'bad';
  const cancelTone: Tone = !last ? 'neutral' : !last.cancel_detected ? 'bad' : last.cancel_time_ms <= 55 ? 'good' : last.cancel_time_ms <= 100 ? 'warn' : 'bad';
  const vertTone: Tone = !last?.cancel_detected ? 'neutral' : last.cancel_verticality_deg <= 5 ? 'good' : last.cancel_verticality_deg <= 15 ? 'warn' : 'bad';

  return (
    <div className="grid gap-3 lg:grid-cols-[minmax(0,1fr)_340px]">
      <Card
        title="Speedflip zone"
        right={
          <div className="flex items-center gap-2">
            <Segmented
              size="sm"
              value={side}
              onChange={setSide}
              options={[
                { value: 'left', label: '↖ Left' },
                { value: 'right', label: 'Right ↗' },
              ]}
            />
            <Button variant="solid" onClick={simulate} disabled={simulating} title="Play a randomized synthetic attempt through the detector">
              <Play size={13} /> Simulate Attempt
            </Button>
          </div>
        }
      >
        <div ref={wrapRef} className="flex w-full justify-center">
          <canvas
            ref={canvasRef}
            className="cursor-crosshair touch-none rounded-md select-none"
            onPointerDown={onDown}
            onPointerMove={onMove}
            onPointerUp={onUp}
            onPointerCancel={onUp}
            onContextMenu={(e) => e.preventDefault()}
            aria-label="Speedflip stick zone. Drag to move the practice stick; right-click or Space to jump."
          />
        </div>
        <div className="mt-2.5 flex flex-wrap items-center gap-x-4 gap-y-1.5 text-[11px] text-ink-3">
          <span className="flex items-center gap-1.5">
            <MousePointer2 size={12} /> Drag = stick · Right-click / <Kbd>Space</Kbd> = Jump · <Kbd>Shift</Kbd> = Boost
          </span>
          <span>Gamepad: A/✕ jump, B/○ boost</span>
          <div className="ml-auto w-[150px]">
            <Toggle label="Auto-boost (mouse)" checked={autoBoost} onChange={setAutoBoost} />
          </div>
        </div>
      </Card>

      <div className="flex min-w-0 flex-col gap-3">
        <Card title="Last attempt" right={last && <Pill tone="neutral">{last.source}</Pill>}>
          {last ? (
            <>
              <div className="mb-3 flex items-center gap-3">
                <div
                  className="num flex h-[64px] w-[64px] shrink-0 items-center justify-center rounded-lg border-2 text-[36px] font-bold"
                  style={{ color: GRADE_COLOR[last.grade], borderColor: GRADE_COLOR[last.grade], background: rgba(GRADE_COLOR[last.grade], 0.08) }}
                >
                  {last.grade}
                </div>
                <div className="min-w-0 flex-1">
                  <div className="num text-[22px] font-semibold text-ink">
                    {last.score}
                    <span className="text-[12px] font-normal text-ink-3"> / 100</span>
                  </div>
                  <div className="mt-1 h-[6px] overflow-hidden rounded-full bg-panel-3">
                    <div className="h-full rounded-full transition-all" style={{ width: `${last.score}%`, background: GRADE_COLOR[last.grade] }} />
                  </div>
                  <div className="mt-1 text-[11px] text-ink-3">
                    {last.side ? `${last.side} flip` : 'no dodge'} · {last.boost_held ? 'boost held' : 'no boost'}
                  </div>
                </div>
              </div>
              <div className="grid grid-cols-2 gap-2">
                <Metric label="Flip angle" value={fmt(last.flip_angle_deg)} unit="°" tone={angleTone} hint="Degrees off straight forward. Ideal 25–35°." />
                <Metric
                  label="Cancel time"
                  value={last.cancel_detected ? fmt(last.cancel_time_ms, 0) : '—'}
                  unit={last.cancel_detected ? 'ms' : undefined}
                  tone={cancelTone}
                  hint="Flip → stick pulled down. Ideal < 55 ms."
                />
                <Metric
                  label="Cancel verticality"
                  value={last.cancel_detected ? fmt(last.cancel_verticality_deg) : '—'}
                  unit={last.cancel_detected ? '°' : undefined}
                  tone={vertTone}
                  hint="Deviation from a pure 180° downward pull."
                />
                <Metric label="Jump → flip" value={fmt(last.first_jump_to_flip_ms, 0)} unit="ms" hint="Ideal 40–120 ms." />
              </div>
              <ul className="mt-3 space-y-1 text-[12px] leading-snug text-ink-2">
                {last.recommendations.map((r) => (
                  <li key={r} className="flex gap-1.5">
                    <span className="text-ink-3">›</span>
                    {r}
                  </li>
                ))}
              </ul>
            </>
          ) : (
            <p className="text-[12px] leading-relaxed text-ink-3">
              Jump, flip diagonally {side} into the green cone, then snap the stick straight down into the purple cancel zone. Or hit{' '}
              <span className="text-ink-2">Simulate Attempt</span> to see a graded example.
            </p>
          )}
        </Card>

        {suggestions.length > 0 && (
          <Card title="One-click tuning">
            <div className="space-y-2">
              {suggestions.map((s) => (
                <SuggestionButton key={s.id} s={s} onApply={(x) => onApplyStickPatch(x.patch)} />
              ))}
            </div>
          </Card>
        )}

        <Card
          title={
            <span className="flex items-center gap-1.5">
              <History size={12} /> History
            </span>
          }
          right={
            history.length > 0 && (
              <Button onClick={() => setHistory([])} title="Clear history" className="h-[22px] px-1.5">
                <Trash2 size={12} />
              </Button>
            )
          }
        >
          {history.length ? (
            <>
              <div className="mb-2 grid grid-cols-3 gap-2">
                <Metric label="Attempts" value={history.length} />
                <Metric label="Avg score" value={fmt(mean(scores), 0)} />
                <Metric label="S-rate" value={fmt(sRate * 100, 0)} unit="%" tone={sRate >= 0.5 ? 'good' : 'neutral'} />
              </div>
              <ol className="scroll-thin max-h-[200px] space-y-1 overflow-y-auto pr-1">
                {[...history].reverse().map((h) => (
                  <li key={h.id} className="num flex items-center gap-2 rounded border border-line bg-panel-2 px-2 py-1 text-[11px]">
                    <span className="w-4 text-center font-bold" style={{ color: GRADE_COLOR[h.grade] }}>
                      {h.grade}
                    </span>
                    <span className="w-7 text-right text-ink">{h.score}</span>
                    <span className="text-ink-3">{fmt(h.flip_angle_deg)}°</span>
                    <span className={cx('text-ink-3', h.cancel_detected && h.cancel_time_ms <= 55 && 'text-out')}>
                      {h.cancel_detected ? `${h.cancel_time_ms.toFixed(0)}ms` : 'no cancel'}
                    </span>
                    <span className="ml-auto text-ink-3">{h.side ?? '—'}</span>
                    <span className="w-8 text-right text-[10px] text-ink-3 uppercase">{h.source === 'controller' ? 'pad' : h.source}</span>
                  </li>
                ))}
              </ol>
            </>
          ) : (
            <p className="text-[12px] text-ink-3">No attempts yet.</p>
          )}
        </Card>
      </div>
    </div>
  );
}
