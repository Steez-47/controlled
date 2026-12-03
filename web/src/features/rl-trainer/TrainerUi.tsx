// Small presentational pieces shared by the trainer drills.

import { WandSparkles } from 'lucide-react';
import type { ReactNode } from 'react';
import { cx } from '../../components/ui';
import type { TuningSuggestion } from './types';

export function Card({ title, right, children, className }: { title?: ReactNode; right?: ReactNode; children: ReactNode; className?: string }) {
  return (
    <section className={cx('rounded-lg border border-line bg-panel', className)}>
      {(title || right) && (
        <header className="flex items-center justify-between gap-2 border-b border-line px-3 py-2">
          {title && <h3 className="label">{title}</h3>}
          {right}
        </header>
      )}
      <div className="p-3">{children}</div>
    </section>
  );
}

export type Tone = 'neutral' | 'good' | 'warn' | 'bad' | 'info';

const TONE: Record<Tone, string> = {
  neutral: 'text-ink',
  good: 'text-out',
  warn: 'text-rl',
  bad: 'text-dodge',
  info: 'text-raw',
};

export function Metric({ label, value, unit, tone = 'neutral', hint }: { label: string; value: ReactNode; unit?: string; tone?: Tone; hint?: string }) {
  return (
    <div className="min-w-0 rounded-md border border-line bg-panel-2 px-2.5 py-2" title={hint}>
      <div className="truncate text-[10px] tracking-wider text-ink-3 uppercase">{label}</div>
      <div className={cx('num mt-0.5 truncate text-[16px] leading-tight font-semibold', TONE[tone])}>
        {value}
        {unit && <span className="ml-0.5 text-[11px] font-normal text-ink-3">{unit}</span>}
      </div>
    </div>
  );
}

export function Pill({ children, tone = 'neutral', className }: { children: ReactNode; tone?: Tone; className?: string }) {
  return (
    <span
      className={cx(
        'num inline-flex items-center gap-1 rounded-full border px-2 py-[1px] text-[10px] font-semibold tracking-wider uppercase',
        tone === 'good' && 'border-out/40 bg-out/10 text-out',
        tone === 'warn' && 'border-rl/40 bg-rl/10 text-rl',
        tone === 'bad' && 'border-dodge/40 bg-dodge/10 text-dodge',
        tone === 'info' && 'border-raw/40 bg-raw/10 text-raw',
        tone === 'neutral' && 'border-line-2 bg-panel-3 text-ink-2',
        className,
      )}
    >
      {children}
    </span>
  );
}

export function SuggestionButton({ s, onApply }: { s: TuningSuggestion; onApply: (s: TuningSuggestion) => void }) {
  return (
    <button
      type="button"
      onClick={() => onApply(s)}
      title={s.detail}
      className="group flex w-full items-start gap-2 rounded-md border border-out/30 bg-out/[0.06] px-2.5 py-2 text-left transition-colors hover:border-out/60 hover:bg-out/[0.12]"
    >
      <WandSparkles size={14} className="mt-0.5 shrink-0 text-out" />
      <span className="min-w-0">
        <span className="block text-[12px] font-semibold text-ink group-hover:text-out">{s.label}</span>
        <span className="block text-[11px] leading-snug text-ink-3">{s.detail}</span>
      </span>
    </button>
  );
}

export const fmt = (v: number, d = 1) => (Number.isFinite(v) ? v.toFixed(d) : '—');
