import React, { useEffect, useMemo, useState } from 'react';
import { createPortal } from 'react-dom';
import { Search, Check, X } from 'lucide-react';
import { InstalledVersion, LoaderId, MojangVersion } from '../types';

const NAMES: Record<LoaderId, string> = {
  vanilla: '',
  fabric: 'Fabric',
  forge: 'Forge',
  neoforge: 'NeoForge',
  quilt: 'Quilt',
  custom: '',
};

interface Props {
  selected: string;
  loader: LoaderId;
  mojangVersions: MojangVersion[];
  installedVersions: InstalledVersion[];
  onPick: (version: string, loader: LoaderId) => void;
  onClose: () => void;
}

export const VersionPicker: React.FC<Props> = ({
  selected,
  loader,
  mojangVersions,
  installedVersions,
  onPick,
  onClose,
}) => {
  const [query, setQuery] = useState('');
  const [snapshots, setSnapshots] = useState(false);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && onClose();
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose]);

  const options = useMemo(() => {
    const list: { version: string; loader: LoaderId; label: string; installed: boolean }[] = [];
    const seen = new Set<string>();
    const add = (version: string, l: LoaderId, label: string, installed: boolean) => {
      const key = `${l}:${version}`;
      if (seen.has(key)) return;
      seen.add(key);
      list.push({ version, loader: l, label, installed });
    };
    const has = (v: string, l: LoaderId) =>
      installedVersions.some((p) =>
        l === 'vanilla' ? p.id === v : p.kind === l && p.inheritsFrom === v
      );

    // Kurulu ama Mojang listesinde olmayan profiller (NeoForge, OptiFine, başka launcher'dan kalanlar)
    const official = new Set(mojangVersions.map((v) => v.id));
    for (const p of installedVersions) {
      if (official.has(p.id)) continue;
      if (!p.inheritsFrom || p.kind === 'vanilla' || p.kind === 'custom') {
        add(p.id, 'vanilla', p.id, true);
      } else {
        add(p.inheritsFrom, p.kind, `${NAMES[p.kind]} ${p.inheritsFrom}`, true);
      }
    }

    for (const v of mojangVersions) {
      const release = v.type === 'release';
      if (!release && !snapshots) continue;
      add(v.id, 'vanilla', v.id, has(v.id, 'vanilla'));
      const [major, minor = 0, patch = 0] = v.id.split('.').map((n) => parseInt(n, 10));
      const modern = !release || major > 1 || minor >= 14;
      const forge = release && (major > 1 || minor > 12 || (minor === 12 && patch >= 2));
      if (modern) add(v.id, 'fabric', `Fabric ${v.id}`, has(v.id, 'fabric'));
      if (forge) add(v.id, 'forge', `Forge ${v.id}`, has(v.id, 'forge'));
    }

    const words = query.trim().toLowerCase().split(/\s+/);
    return list.filter((o) => words.every((w) => o.label.toLowerCase().includes(w)));
  }, [mojangVersions, installedVersions, query, snapshots]);

  return createPortal(
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-6 lx-modal-backdrop"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        style={{ backgroundColor: 'var(--bg-surface)', borderColor: 'var(--border-accent)' }}
        className="w-full max-w-md max-h-[75vh] flex flex-col rounded-2xl border shadow-2xl lx-modal-panel"
      >
        <div className="p-4 flex items-center gap-3 border-b border-white/[0.07]">
          <div className="relative flex-1">
            <Search className="w-4 h-4 text-zinc-500 absolute left-3 top-1/2 -translate-y-1/2" />
            <input
              autoFocus
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Sürüm ara (ör. forge 1.20)"
              className="w-full h-10 pl-9 pr-3 rounded-xl lx-input text-sm"
            />
          </div>
          <label className="flex items-center gap-2 text-xs text-zinc-300 cursor-pointer">
            <input
              type="checkbox"
              checked={snapshots}
              onChange={(e) => setSnapshots(e.target.checked)}
              className="accent-[var(--accent)]"
            />
            Snapshot
          </label>
          <button onClick={onClose} aria-label="Kapat" className="text-zinc-400 hover:text-white cursor-pointer">
            <X className="w-5 h-5" />
          </button>
        </div>

        <div className="p-3 overflow-y-auto flex flex-col gap-1">
          {options.map((o) => {
            const active = o.version === selected && o.loader === loader;
            return (
              <button
                key={`${o.loader}:${o.version}`}
                onClick={() => onPick(o.version, o.loader)}
                className={`h-10 shrink-0 px-3.5 rounded-xl text-sm font-medium flex items-center gap-2 cursor-pointer ${
                  active ? 'lx-accent-badge' : 'text-zinc-200 hover:bg-white/[0.06]'
                }`}
              >
                <span className="truncate">{o.label}</span>
                {o.installed && <span className="ml-auto text-[11px] text-emerald-400">Kurulu</span>}
                {active && <Check className={`w-3.5 h-3.5 ${o.installed ? '' : 'ml-auto'}`} />}
              </button>
            );
          })}
          {options.length === 0 && <p className="p-2 text-sm text-zinc-500">Sürüm bulunamadı.</p>}
        </div>
      </div>
    </div>,
    document.body
  );
};
