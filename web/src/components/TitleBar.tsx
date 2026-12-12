import { getCurrentWindow } from '@tauri-apps/api/window';
import { Copy, Minus, Power, Square, X } from 'lucide-react';
import { useEffect, useState } from 'react';
import { Toggle } from './ui';

const key = 'controlled.minimizeOnClose';

export function ClosePreference() {
  const [enabled, setEnabled] = useState(() => localStorage.getItem(key) === 'on');
  return (
    <div>
      <Toggle label="Minimize to the taskbar when I close the window" checked={enabled} onChange={(on) => {
        localStorage.setItem(key, on ? 'on' : 'off');
        setEnabled(on);
      }} />
      <p className="text-[11.5px] text-ink-3">Keep profiles running in the background. Use Quit in the title bar to exit.</p>
    </div>
  );
}

export function TitleBar() {
  const [maximized, setMaximized] = useState(false);
  useEffect(() => {
    const win = getCurrentWindow();
    const refresh = () => void win.isMaximized().then(setMaximized);
    refresh();
    const resize = win.onResized(refresh);
    const close = win.onCloseRequested(async (event) => {
      if (localStorage.getItem(key) === 'on') {
        event.preventDefault();
        await win.minimize();
      }
    });
    return () => {
      void resize.then((off) => off());
      void close.then((off) => off());
    };
  }, []);

  const button = 'grid h-full w-11 place-items-center hover:bg-panel-3 hover:text-ink';
  const toggle = maximized ? 'Restore' : 'Maximize';
  return (
    <div data-titlebar className="flex h-9 items-center border-b border-line bg-panel text-xs text-ink-2 select-none">
      <div data-tauri-drag-region className="flex h-full flex-1 items-center gap-2 px-3 font-medium">
        <img className="pointer-events-none size-4" src="/icon.svg" alt="" />
        Controlled
      </div>
      <button className="mr-2 flex items-center gap-1.5 rounded px-2 py-1 text-ink-3 hover:bg-panel-3 hover:text-ink"
        onClick={() => void getCurrentWindow().destroy()}><Power size={12} /> Quit</button>
      <button className={button} aria-label="Minimize" title="Minimize" onClick={() => void getCurrentWindow().minimize()}><Minus size={15} /></button>
      <button className={button} aria-label={toggle} title={toggle} onClick={() => void getCurrentWindow().toggleMaximize()}>
        {maximized ? <Copy size={13} /> : <Square size={13} />}
      </button>
      <button className="grid h-full w-11 place-items-center hover:bg-red-600 hover:text-white" aria-label="Close" title="Close"
        onClick={() => void getCurrentWindow().close()}><X size={16} /></button>
    </div>
  );
}
