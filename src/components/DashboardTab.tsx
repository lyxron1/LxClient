import React, { useState } from 'react';
import {
  Play,
  Square,
  Loader2,
  ChevronDown,
  FolderOpen,
  Package,
  Image as ImageIcon,
  Terminal,
  AlertTriangle,
  X,
  Box,
  Check,
} from 'lucide-react';
import { InstalledVersion, LauncherSettings, LoaderId, MojangVersion, ProgressEvent, TabId } from '../types';
import { HeroScene } from './HeroScene';
import { VersionPicker } from './VersionPicker';

interface DashboardTabProps {
  username: string;
  selectedVersion: string;
  loader: LoaderId;
  installedVersions: InstalledVersion[];
  mojangVersions: MojangVersion[];
  settings: LauncherSettings;
  launchState: 'idle' | 'preparing' | 'running';
  progressPercent: number;
  progressMessage: string;
  progressStage: ProgressEvent['type'] | null;
  problem: string | null;
  onDismissProblem: () => void;
  onSelect: (version: string, loader: LoaderId) => void;
  onSelectProfile: (id: string) => void;
  onPlay: () => void;
  onPlayProfile: (id: string) => void;
  onStop: () => void;
  onOpenFolder: (folderType: string) => void;
  onNavigate: (tab: TabId) => void;
}

const LOADER_NAMES: Record<LoaderId, string> = {
  vanilla: 'Vanilla',
  fabric: 'Fabric',
  forge: 'Forge',
  neoforge: 'NeoForge',
  quilt: 'Quilt',
  custom: 'Özel',
};

const LOADER_COLORS: Record<LoaderId, string> = {
  vanilla: 'text-emerald-300 bg-emerald-500/15',
  fabric: 'text-amber-200 bg-amber-500/15',
  forge: 'text-orange-300 bg-orange-500/15',
  neoforge: 'text-rose-300 bg-rose-500/15',
  quilt: 'text-fuchsia-300 bg-fuchsia-500/15',
  custom: 'text-sky-300 bg-sky-500/15',
};

const STAGES: { id: ProgressEvent['type']; label: string }[] = [
  { id: 'loader', label: 'Loader' },
  { id: 'java', label: 'Java' },
  { id: 'classes', label: 'Oyun dosyaları' },
  { id: 'assets', label: 'Ses ve doku' },
  { id: 'launch', label: 'Açılış' },
];

export const DashboardTab: React.FC<DashboardTabProps> = (props) => {
  const { selectedVersion, loader, installedVersions, launchState, settings } = props;
  const [pickerOpen, setPickerOpen] = useState(false);
  const busy = launchState !== 'idle';

  const isInstalled =
    loader === 'vanilla'
      ? installedVersions.some((v) => v.id === selectedVersion)
      : installedVersions.some((v) => v.kind === loader && v.inheritsFrom === selectedVersion);

  const stageIndex = STAGES.findIndex((s) => s.id === props.progressStage);

  const shortcuts = [
    { label: 'Modlar', icon: Package, action: () => props.onNavigate('mods') },
    { label: 'Ekran görüntüleri', icon: ImageIcon, action: () => props.onNavigate('screenshots') },
    { label: 'Oyun klasörü', icon: FolderOpen, action: () => props.onOpenFolder('root') },
    { label: 'Konsol', icon: Terminal, action: () => props.onNavigate('console') },
  ];

  return (
    <div className="space-y-4 pb-4">
      <section
        style={{ borderColor: 'var(--border-subtle)', background: 'linear-gradient(180deg, var(--bg-card-hover), var(--bg-card))' }}
        className="relative rounded-2xl border overflow-hidden lx-stagger-1"
      >
        <div className="relative h-[290px]">
          <HeroScene />
          <div className="absolute inset-0 bg-gradient-to-r from-black/70 via-black/30 to-transparent" />
          <div className="relative h-full flex flex-col justify-end p-6 gap-3">
            <p className="text-sm text-zinc-300">
              Hoş geldin, <span className="lx-accent-text font-semibold">{props.username.trim() || 'Oyuncu'}</span>
            </p>
            <button
              type="button"
              disabled={busy}
              onClick={() => setPickerOpen(true)}
              className="self-start flex items-center gap-3 text-left cursor-pointer disabled:cursor-default group"
            >
              <span className="text-5xl font-black tracking-tight text-white drop-shadow-lg">
                {loader === 'vanilla' ? 'Minecraft' : LOADER_NAMES[loader]} {selectedVersion}
              </span>
              {!busy && <ChevronDown className="w-7 h-7 text-zinc-300 group-hover:text-white" />}
            </button>
            <span className="text-xs text-zinc-300 flex items-center gap-1.5">
              {isInstalled ? (
                <>
                  <Check className="w-3.5 h-3.5 text-emerald-400" /> Kurulu
                </>
              ) : (
                'İlk oynayışta otomatik kurulur'
              )}
            </span>
          </div>
        </div>

        <div
          style={{ backgroundColor: 'var(--bg-surface)', borderColor: 'var(--border-card)' }}
          className="border-t p-4 flex items-center gap-4"
        >
          {busy ? (
            <button
              type="button"
              onClick={props.onStop}
              className="h-14 w-52 shrink-0 rounded-xl bg-rose-600 hover:bg-rose-500 text-white text-base font-black flex items-center justify-center gap-2.5 cursor-pointer"
            >
              <Square className="w-4 h-4 fill-current" />
              {launchState === 'running' ? 'DURDUR' : 'İPTAL ET'}
            </button>
          ) : (
            <button
              type="button"
              onClick={props.onPlay}
              className="h-14 w-52 shrink-0 rounded-xl lx-btn-primary text-lg font-black tracking-wide flex items-center justify-center gap-2.5 cursor-pointer"
            >
              <Play className="w-5 h-5 fill-current" /> OYNA
            </button>
          )}

          {launchState === 'preparing' ? (
            <div className="flex-1 min-w-0 space-y-1.5" aria-live="polite">
              <div className="flex items-center justify-between gap-3 text-xs">
                <span className="flex items-center gap-2 min-w-0 text-zinc-200">
                  <Loader2 className="w-3.5 h-3.5 animate-spin lx-accent-text shrink-0" />
                  <span className="truncate">{props.progressMessage}</span>
                </span>
                <span className="lx-accent-text font-bold">%{props.progressPercent}</span>
              </div>
              <div className="h-2 rounded-full bg-white/[0.08] overflow-hidden">
                <div className="h-full lx-progress-fill" style={{ width: `${props.progressPercent}%` }} />
              </div>
              <div className="flex gap-4 text-[11px]">
                {STAGES.filter((s) => s.id !== 'loader' || loader !== 'vanilla').map((s) => {
                  const i = STAGES.indexOf(s);
                  return (
                    <span
                      key={s.id}
                      className={i === stageIndex ? 'lx-accent-text font-semibold' : i < stageIndex ? 'text-zinc-300' : 'text-zinc-600'}
                    >
                      {s.label}
                    </span>
                  );
                })}
              </div>
            </div>
          ) : (
            <button
              type="button"
              onClick={() => props.onNavigate('settings')}
              className="flex-1 min-w-0 flex justify-end gap-6 text-xs text-zinc-500 hover:text-zinc-300 cursor-pointer"
              title="Ayarları aç"
            >
              {launchState === 'running' && <span className="mr-auto text-emerald-400 font-semibold">Oyun açık</span>}
              <span>
                RAM <b className="block text-sm text-zinc-200">{(settings.ram / 1024).toFixed(1)} GB</b>
              </span>
              <span>
                Ekran
                <b className="block text-sm text-zinc-200">
                  {settings.fullscreen ? 'Tam ekran' : `${settings.resolutionWidth}×${settings.resolutionHeight}`}
                </b>
              </span>
              <span>
                Java <b className="block text-sm text-zinc-200">{settings.javaPath ? 'Özel' : 'Otomatik'}</b>
              </span>
            </button>
          )}
        </div>
      </section>

      {props.problem && (
        <div role="alert" className="rounded-2xl border border-rose-500/35 bg-rose-500/10 p-4 flex items-start gap-3 lx-fade-in">
          <AlertTriangle className="w-5 h-5 text-rose-300 shrink-0 mt-0.5" />
          <div className="min-w-0 flex-1">
            <p className="text-sm font-semibold text-rose-100">Bir sorun oluştu</p>
            <p className="text-xs text-rose-200/80 mt-0.5 break-words select-text">{props.problem}</p>
          </div>
          <button onClick={() => props.onNavigate('console')} className="text-xs font-semibold text-rose-100 hover:underline cursor-pointer shrink-0">
            Konsolu aç
          </button>
          <button onClick={props.onDismissProblem} aria-label="Kapat" className="text-rose-200 hover:text-white cursor-pointer">
            <X className="w-4 h-4" />
          </button>
        </div>
      )}

      <section className="lx-stagger-2">
        <h2 className="text-sm font-semibold text-zinc-100 mb-2">Profillerin</h2>
        {installedVersions.length === 0 ? (
          <p className="rounded-2xl lx-card p-5 text-xs text-zinc-400">
            Henüz kurulu profil yok. Yukarıdan sürümü seçip OYNA'ya bas, gerisi otomatik.
          </p>
        ) : (
          <div className="grid grid-cols-2 xl:grid-cols-3 gap-3">
            {installedVersions.map((p) => (
              <div key={p.id} className="rounded-2xl lx-card lx-card-interactive p-3 flex items-center gap-3">
                <button
                  onClick={() => props.onSelectProfile(p.id)}
                  disabled={busy}
                  className="flex items-center gap-3 min-w-0 flex-1 text-left cursor-pointer"
                >
                  <span className={`w-11 h-11 rounded-xl flex items-center justify-center shrink-0 ${LOADER_COLORS[p.kind]}`}>
                    <Box className="w-5 h-5" />
                  </span>
                  <span className="min-w-0">
                    <span className="block text-sm font-semibold text-zinc-100 truncate">{p.inheritsFrom || p.id}</span>
                    <span className="block text-[11px] text-zinc-400">{LOADER_NAMES[p.kind]}</span>
                  </span>
                </button>
                <button
                  disabled={busy}
                  onClick={() => props.onPlayProfile(p.id)}
                  aria-label={`${p.id} oyna`}
                  className="w-9 h-9 rounded-xl lx-btn-primary flex items-center justify-center shrink-0 cursor-pointer disabled:opacity-40"
                >
                  <Play className="w-4 h-4 fill-current" />
                </button>
              </div>
            ))}
          </div>
        )}
      </section>

      <div className="grid grid-cols-4 gap-3 lx-stagger-3">
        {shortcuts.map(({ label, icon: Icon, action }) => (
          <button
            key={label}
            onClick={action}
            className="rounded-2xl lx-card lx-card-interactive p-3.5 flex items-center justify-center gap-2.5 text-xs font-medium text-zinc-200 cursor-pointer"
          >
            <Icon className="w-4 h-4 lx-accent-text" />
            {label}
          </button>
        ))}
      </div>

      {pickerOpen && (
        <VersionPicker
          selected={selectedVersion}
          loader={loader}
          mojangVersions={props.mojangVersions}
          installedVersions={installedVersions}
          onClose={() => setPickerOpen(false)}
          onPick={(version, picked) => {
            setPickerOpen(false);
            props.onSelect(version, picked);
          }}
        />
      )}
    </div>
  );
};
