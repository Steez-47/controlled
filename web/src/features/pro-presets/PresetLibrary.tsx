// Searchable, tag-filterable browser for the curated pro preset library.

import { Check, ChevronDown, Copy, GitCompare, Search, Upload, X } from 'lucide-react';
import { memo, useMemo, useState } from 'react';
import { cx } from '../../components/ui';
import { PRESET_TAGS, presetBadges, searchPresets, type PresetTag, type ProPreset } from './proPresetLibrary';

export interface PresetLibraryProps {
  presets: ProPreset[];
  compareId: string;
  activeId: string;
  onCompare: (p: ProPreset) => void;
  onApply: (p: ProPreset) => void;
  onSaveCopy: (p: ProPreset) => void;
}

export const PresetLibrary = memo(function PresetLibrary({ presets, compareId, activeId, onCompare, onApply, onSaveCopy }: PresetLibraryProps) {
  const [query, setQuery] = useState('');
  const [tags, setTags] = useState<PresetTag[]>([]);
  const [open, setOpen] = useState<string | null>(null);
  const [flash, setFlash] = useState<{ id: string; what: 'applied' | 'saved' } | null>(null);
  const shown = useMemo(() => searchPresets(presets, query, tags), [presets, query, tags]);
  const usedTags = useMemo(() => PRESET_TAGS.filter((t) => presets.some((p) => p.tags.includes(t))), [presets]);

  const toggleTag = (t: PresetTag) => setTags((cur) => (cur.includes(t) ? cur.filter((x) => x !== t) : [...cur, t]));
  const pulse = (id: string, what: 'applied' | 'saved') => {
    setFlash({ id, what });
    window.setTimeout(() => setFlash((f) => (f && f.id === id && f.what === what ? null : f)), 1400);
  };

  return (
    <div className="flex min-h-0 flex-col gap-3">
      <div className="relative">
        <Search size={13} className="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-ink-3" />
        <input
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Search presets, shapes, curves…"
          className="h-[30px] w-full rounded-md border border-line bg-panel-2 pr-7 pl-8 text-[12px] text-ink outline-none placeholder:text-ink-3 focus:border-line-2"
          aria-label="Search presets"
        />
        {query && (
          <button type="button" onClick={() => setQuery('')} className="absolute top-1/2 right-2 -translate-y-1/2 text-ink-3 hover:text-ink" aria-label="Clear search">
            <X size={13} />
          </button>
        )}
      </div>

      <div className="flex flex-wrap gap-1.5">
        {usedTags.map((t) => {
          const on = tags.includes(t);
          return (
            <button
              key={t}
              type="button"
              onClick={() => toggleTag(t)}
              aria-pressed={on}
              className={cx(
                'rounded-full border px-2 py-[2px] text-[10.5px] font-medium transition-colors',
                on ? 'border-rl/60 bg-rl/15 text-rl' : 'border-line text-ink-2 hover:border-line-2 hover:text-ink',
              )}
            >
              {t}
            </button>
          );
        })}
        {tags.length > 0 && (
          <button type="button" onClick={() => setTags([])} className="px-1 text-[10.5px] text-ink-3 hover:text-ink">
            clear
          </button>
        )}
      </div>

      <div className="label">
        {shown.length} / {presets.length} presets
      </div>

      <ul className="scroll-thin -mr-1 flex min-h-0 flex-col gap-2 overflow-y-auto pr-1">
        {shown.map((p) => {
          const comparing = p.id === compareId;
          const isActive = p.id === activeId;
          const expanded = open === p.id;
          return (
            <li
              key={p.id}
              className={cx(
                'rounded-lg border bg-panel-2 p-3 transition-colors',
                comparing ? 'border-ring/60 shadow-[0_0_0_1px_rgb(192_132_252/0.25)]' : 'border-line hover:border-line-2',
              )}
            >
              <div className="flex items-start justify-between gap-2">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <h4 className="truncate text-[12.5px] font-semibold text-ink">{p.name}</h4>
                    {isActive && <span className="rounded bg-out/15 px-1 text-[9px] font-bold tracking-wider text-out">ACTIVE</span>}
                    {comparing && <span className="rounded bg-ring/15 px-1 text-[9px] font-bold tracking-wider text-ring">B</span>}
                  </div>
                  <p className="mt-0.5 text-[11px] leading-snug text-ink-2">{p.summary}</p>
                </div>
                <button
                  type="button"
                  onClick={() => setOpen(expanded ? null : p.id)}
                  className="shrink-0 rounded p-0.5 text-ink-3 hover:bg-panel-3 hover:text-ink"
                  aria-expanded={expanded}
                  aria-label="Show rationale"
                >
                  <ChevronDown size={14} className={cx('transition-transform', expanded && 'rotate-180')} />
                </button>
              </div>

              <div className="mt-2 flex flex-wrap gap-1">
                {p.tags.map((t) => (
                  <span key={t} className="rounded-sm bg-panel-3 px-1.5 py-[1px] text-[9.5px] text-ink-3">
                    {t}
                  </span>
                ))}
              </div>

              <div className="mt-2 grid grid-cols-4 gap-1">
                {presetBadges(p.profile).map((b) => (
                  <div key={b.label} className="rounded border border-line bg-panel px-1.5 py-1" title={`${b.label}: ${b.value}`}>
                    <div className="text-[8.5px] font-semibold tracking-[0.12em] text-ink-3 uppercase">{b.label}</div>
                    <div className="num truncate text-[10.5px] text-ink">{b.value}</div>
                  </div>
                ))}
              </div>

              {expanded && (
                <ul className="mt-2 space-y-1 border-l border-line-2 pl-2.5 text-[11px] leading-snug text-ink-2">
                  {p.rationale.map((r, i) => (
                    <li key={i}>{r}</li>
                  ))}
                </ul>
              )}

              <div className="mt-2.5 flex flex-wrap gap-1.5">
                <button
                  type="button"
                  onClick={() => onCompare(p)}
                  className={cx(
                    'inline-flex h-[26px] items-center gap-1 rounded-md border px-2 text-[11px] font-medium transition-colors',
                    comparing ? 'border-ring/60 bg-ring/15 text-ring' : 'border-line text-ink-2 hover:border-line-2 hover:bg-panel-3 hover:text-ink',
                  )}
                >
                  <GitCompare size={12} /> {comparing ? 'Comparing' : 'Compare vs Active'}
                </button>
                <button
                  type="button"
                  onClick={() => {
                    onApply(p);
                    pulse(p.id, 'applied');
                  }}
                  className="inline-flex h-[26px] items-center gap-1 rounded-md bg-out px-2 text-[11px] font-semibold text-obsidian hover:brightness-110"
                >
                  {flash?.id === p.id && flash.what === 'applied' ? <Check size={12} /> : <Upload size={12} />} Apply Profile
                </button>
                <button
                  type="button"
                  onClick={() => {
                    onSaveCopy(p);
                    pulse(p.id, 'saved');
                  }}
                  className="inline-flex h-[26px] items-center gap-1 rounded-md px-2 text-[11px] font-medium text-ink-2 hover:bg-panel-3 hover:text-ink"
                >
                  {flash?.id === p.id && flash.what === 'saved' ? <Check size={12} /> : <Copy size={12} />} Save Copy
                </button>
              </div>
            </li>
          );
        })}
        {shown.length === 0 && <li className="rounded-lg border border-dashed border-line p-4 text-center text-[11px] text-ink-3">No presets match.</li>}
      </ul>
    </div>
  );
});
