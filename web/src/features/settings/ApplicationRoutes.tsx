import { ArrowUp, Plus, Route, Trash2 } from 'lucide-react';
import { useState } from 'react';
import type { ApplicationRoute } from '../../api/daemonClient';
import { Button } from '../../components/ui';
import type { Profile } from '../../math/types';
import { Card } from '../game-setup/GameSetupPanel';

export function ApplicationRoutes({ routes, profiles, busy, save }: {
  routes: ApplicationRoute[];
  profiles: Profile[];
  busy: boolean;
  save: (routes: ApplicationRoute[]) => void;
}) {
  const [process, setProcess] = useState('');
  const [selected, setSelected] = useState('');
  const name = process.trim();
  const duplicate = routes.some((r) => r.process.toLowerCase() === name.toLowerCase());
  const profile = profiles.find((p) => p.id === selected)?.id ?? profiles[0]?.id;
  const field = 'h-8 min-w-0 rounded-md border border-line bg-panel-2 px-2 text-xs focus:border-out';
  const options = profiles.map((p) => <option key={p.id} value={p.id}>{p.name}</option>);

  return (
    <Card title="Application routing" icon={<Route size={15} className="text-out" />}>
      <p className="text-xs leading-relaxed text-ink-2">
        The first running application in this list wins. Controlled restores your previous profile when all listed apps exit.
        Use executable names such as RocketLeague.exe or Trackmania.exe.
      </p>
      {routes.map((rule, i) => (
        <div key={rule.process} className="flex items-center gap-2">
          <span className="min-w-0 flex-1 truncate font-mono text-xs" title={rule.process}>{rule.process}</span>
          <select className={field + ' flex-1'} value={rule.profile} disabled={busy} aria-label={rule.process + ' profile'}
            onChange={(e) => save(routes.map((r, j) => i === j ? { ...r, profile: e.target.value } : r))}>{options}</select>
          <Button disabled={busy || !i} title={'Move ' + rule.process + ' up'} onClick={() => {
            const next = [...routes];
            [next[i - 1], next[i]] = [next[i], next[i - 1]];
            save(next);
          }}><ArrowUp size={14} /></Button>
          <Button disabled={busy} title={'Remove ' + rule.process} onClick={() => save(routes.filter((_, j) => j !== i))}>
            <Trash2 size={14} />
          </Button>
        </div>
      ))}
      <form className="flex items-center gap-2" onSubmit={(e) => {
        e.preventDefault();
        if (!name || duplicate || !profile || busy) return;
        save([...routes, { process: name, profile }]);
        setProcess('');
      }}>
        <input className={field + ' flex-1'} aria-label="Application executable" placeholder="RocketLeague.exe" value={process}
          onChange={(e) => setProcess(e.target.value)} />
        <select className={field + ' flex-1'} aria-label="Profile for new application" value={profile}
          onChange={(e) => setSelected(e.target.value)}>{options}</select>
        <Button type="submit" variant="outline" disabled={busy || !name || duplicate || !profile}><Plus size={14} /> Add</Button>
      </form>
      {duplicate && <p className="text-xs text-rl">This application already has a profile above.</p>}
    </Card>
  );
}
