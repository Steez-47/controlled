import { X } from 'lucide-react';
import { useEffect, useId, useState, type CSSProperties, type ReactNode } from 'react';

export const cx = (...c: (string | false | null | undefined)[]) => c.filter(Boolean).join(' ');

export const ACCENTS = {
  raw: 'var(--color-raw)',
  out: 'var(--color-out)',
  rl: 'var(--color-rl)',
  dodge: 'var(--color-dodge)',
  ring: 'var(--color-ring)',
} as const;
export type Accent = keyof typeof ACCENTS;

interface SliderProps {
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  onChange: (v: number) => void;
  format?: (v: number) => string;
  accent?: Accent;
  hint?: string;
  disabled?: boolean;
  onReset?: () => void;
}

export const pct = (v: number, d = 1) => `${(v * 100).toFixed(d)}%`;
export const fx = (v: number, d = 3) => (v >= 0 ? ' ' : '') + v.toFixed(d);

export function Slider({ label, value, min, max, step = 0.01, onChange, format, accent = 'out', hint, disabled, onReset }: SliderProps) {
  const id = useId();
  const [draft, setDraft] = useState<string | null>(null);
  const fill = ((Math.min(max, Math.max(min, value)) - min) / (max - min)) * 100;
  return (
    <div className={cx('group slider-group', disabled && 'pointer-events-none opacity-40')} title={hint}>
      <div className="flex items-baseline justify-between gap-2">
        <label htmlFor={id} className="text-[12px] text-ink-2 group-hover:text-ink">
          {label}
        </label>
        <div className="flex items-center gap-1.5">
          {onReset && (
            <button
              type="button"
              onClick={onReset}
              className="text-[10px] uppercase tracking-wider text-ink-3 opacity-0 transition group-hover:opacity-100 hover:text-ink"
            >
              reset
            </button>
          )}
          <input
            type="number"
            className="num w-[68px] rounded border border-transparent bg-transparent px-1 text-right text-[12px] text-ink outline-none hover:border-line focus:border-line-2 focus:bg-panel-3"
            value={draft ?? Number(value.toFixed(4))}
            disabled={disabled}
            onBlur={() => setDraft(null)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') e.currentTarget.blur();
            }}
            step={step}
            min={min}
            max={max}
            onChange={(e) => {
              setDraft(e.target.value);
              const v = e.target.valueAsNumber;
              if (Number.isFinite(v)) onChange(Math.max(min, Math.min(max, v)));
            }}
            aria-label={`${label} value`}
          />
          {format && <span className="num w-[52px] text-right text-[11px] text-ink-3">{format(value)}</span>}
        </div>
      </div>
      <input
        id={id}
        type="range"
        disabled={disabled}
        className="slider"
        min={min}
        max={max}
        step={step}
        value={value}
        style={{ '--fill': `${fill}%`, '--accent': ACCENTS[accent] } as CSSProperties}
        onChange={(e) => onChange(Number(e.target.value))}
      />
    </div>
  );
}

export function Toggle({
  label,
  checked,
  onChange,
  accent = 'out',
  hint,
  disabled,
}: {
  label: ReactNode;
  checked: boolean;
  onChange: (v: boolean) => void;
  accent?: Accent;
  hint?: string;
  disabled?: boolean;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      disabled={disabled}
      title={hint}
      onClick={() => onChange(!checked)}
      className="group flex w-full items-center justify-between gap-3 py-1 text-left text-[12px] text-ink-2 hover:text-ink disabled:opacity-40"
    >
      <span>{label}</span>
      <span
        className="relative h-[16px] w-[28px] shrink-0 rounded-full border transition-colors"
        style={{
          borderColor: checked ? ACCENTS[accent] : 'var(--color-line-2)',
          background: checked ? `color-mix(in srgb, ${ACCENTS[accent]} 22%, transparent)` : 'var(--color-panel-3)',
        }}
      >
        <span
          className="absolute top-[2px] h-[10px] w-[10px] rounded-full transition-all"
          style={{ left: checked ? 14 : 2, background: checked ? ACCENTS[accent] : 'var(--color-ink-3)' }}
        />
      </span>
    </button>
  );
}

export function Segmented<T extends string>({
  options,
  value,
  onChange,
  accent = 'out',
  size = 'md',
}: {
  options: { value: T; label: ReactNode; hint?: string }[];
  value: T;
  onChange: (v: T) => void;
  accent?: Accent;
  size?: 'sm' | 'md';
}) {
  return (
    <div className="segments" role="radiogroup">
      {options.map((o) => {
        const active = o.value === value;
        return (
          <button
            key={o.value}
            type="button"
            role="radio"
            aria-checked={active}
            title={o.hint}
            onClick={() => onChange(o.value)}
            className={cx(
              'flex-1 rounded-[4px] font-medium whitespace-nowrap transition-colors',
              size === 'sm' ? 'px-1.5 py-[3px] text-[11px]' : 'px-2 py-[5px] text-[12px]',
              active ? 'text-ink' : 'text-ink-2 hover:bg-panel-3 hover:text-ink',
            )}
            style={active ? { color: ACCENTS[accent] } : undefined}
          >
            {o.label}
          </button>
        );
      })}
    </div>
  );
}

export function Select<T extends string>({
  label,
  value,
  options,
  onChange,
}: {
  label?: string;
  value: T;
  options: { value: T; label: string }[];
  onChange: (v: T) => void;
}) {
  const id = useId();
  return (
    <div className="flex items-center justify-between gap-3">
      {label && (
        <label htmlFor={id} className="text-[12px] text-ink-2">
          {label}
        </label>
      )}
      <select
        id={id}
        value={value}
        onChange={(e) => onChange(e.target.value as T)}
        className="min-w-0 flex-1 rounded-md border border-line bg-panel-2 px-2 py-1 text-[12px] text-ink outline-none focus:border-line-2"
      >
        {options.map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
      </select>
    </div>
  );
}

export function Section({ title, right, children, className }: { title: string; right?: ReactNode; children: ReactNode; className?: string }) {
  return (
    <section className={cx('border-b border-line px-4 py-3.5 last:border-b-0', className)}>
      <div className="mb-2.5 flex items-center justify-between gap-2">
        <h3 className="label">{title}</h3>
        {right}
      </div>
      <div className="space-y-3">{children}</div>
    </section>
  );
}

export function Button({
  children,
  onClick,
  variant = 'ghost',
  title,
  disabled,
  className,
  type = 'button',
}: {
  children: ReactNode;
  onClick?: () => void;
  variant?: 'ghost' | 'solid' | 'outline' | 'danger';
  title?: string;
  disabled?: boolean;
  className?: string;
  type?: 'button' | 'submit';
}) {
  return (
    <button
      type={type}
      title={title}
      aria-label={typeof children === 'string' ? undefined : title}
      disabled={disabled}
      onClick={onClick}
      className={cx(
        'inline-flex items-center justify-center gap-1.5 rounded-md text-[12px] font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-40',
        'h-[28px] px-2.5',
        variant === 'ghost' && 'text-ink-2 hover:bg-panel-3 hover:text-ink',
        variant === 'outline' && 'border border-line text-ink-2 hover:border-line-2 hover:bg-panel-3 hover:text-ink',
        variant === 'solid' && 'bg-out text-obsidian hover:brightness-110',
        variant === 'danger' && 'text-ink-2 hover:bg-dodge/15 hover:text-dodge',
        className,
      )}
    >
      {children}
    </button>
  );
}

export function Modal({
  open,
  onClose,
  title,
  icon,
  children,
  width = 640,
  footer,
}: {
  open: boolean;
  onClose: () => void;
  title: string;
  icon?: ReactNode;
  children: ReactNode;
  width?: number;
  footer?: ReactNode;
}) {
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && onClose();
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onClose]);
  if (!open) return null;
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-[2px]" onMouseDown={onClose}>
      <div
        role="dialog"
        aria-modal="true"
        aria-label={title}
        className="flex max-h-[88vh] w-full flex-col overflow-hidden rounded-xl border border-line-2 bg-panel shadow-2xl shadow-black/60"
        style={{ maxWidth: width }}
        onMouseDown={(e) => e.stopPropagation()}
      >
        <header className="flex items-center gap-2 border-b border-line px-4 py-3">
          {icon}
          <h2 className="text-[13px] font-semibold tracking-wide text-ink">{title}</h2>
          <button type="button" onClick={onClose} className="ml-auto rounded p-1 text-ink-3 hover:bg-panel-3 hover:text-ink" aria-label="Close">
            <X size={15} />
          </button>
        </header>
        <div className="scroll-thin min-h-0 flex-1 overflow-y-auto">{children}</div>
        {footer && <footer className="flex items-center justify-end gap-2 border-t border-line px-4 py-2.5">{footer}</footer>}
      </div>
    </div>
  );
}

export function Kbd({ children }: { children: ReactNode }) {
  return <kbd className="num rounded border border-line-2 bg-panel-3 px-1 py-px text-[10px] text-ink-2">{children}</kbd>;
}

export function CopyBlock({ text, wrap = false }: { text: string; wrap?: boolean }) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard?.writeText(text);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      /* clipboard blocked */
    }
  };
  return (
    <div className="group relative">
      <pre
        className={cx(
          'num scroll-thin rounded-md border border-line bg-obsidian py-2 pr-16 pl-3 text-[12px] text-out',
          wrap ? 'break-all whitespace-pre-wrap' : 'overflow-x-auto',
        )}
      >
        {text}
      </pre>
      <button
        type="button"
        className={cx(
          'absolute top-1.5 right-1.5 rounded border px-1.5 py-0.5 text-[10px] transition',
          copied ? 'border-out/50 bg-out/15 text-out' : 'border-line bg-panel-2 text-ink-2 opacity-70 group-hover:opacity-100 hover:text-ink',
        )}
        onClick={() => void copy()}
      >
        {copied ? 'copied ✓' : 'copy'}
      </button>
    </div>
  );
}

export function downloadText(filename: string, text: string, mime = 'application/json') {
  const blob = new Blob([text], { type: mime });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export function pickFile(accept: string): Promise<string | null> {
  return new Promise((resolve) => {
    const input = document.createElement('input');
    input.type = 'file';
    input.accept = accept;
    input.onchange = async () => {
      const f = input.files?.[0];
      resolve(f ? await f.text() : null);
    };
    input.click();
  });
}
