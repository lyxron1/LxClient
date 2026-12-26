import React, { useState, useRef } from 'react';
import { Home, Layers, Package, Image, Terminal, Settings, ArrowLeftRight } from 'lucide-react';
import { TabId } from '../types';

interface SidebarProps {
  activeTab: TabId;
  onSelectTab: (tab: TabId) => void;
  username: string;
  headUrl: string;
  onUsernameChange: (name: string) => void;
  launchState: 'idle' | 'preparing' | 'running';
  disabled: boolean;
}

const NAV_ITEMS: { id: TabId; label: string; icon: React.ComponentType<{ className?: string }> }[] = [
  { id: 'dashboard', label: 'Ana Sayfa', icon: Home },
  { id: 'versions', label: 'Sürümler', icon: Layers },
  { id: 'mods', label: 'Modlar', icon: Package },
  { id: 'screenshots', label: 'Ekran Görüntüleri', icon: Image },
  { id: 'console', label: 'Canlı Konsol', icon: Terminal },
  { id: 'settings', label: 'Ayarlar', icon: Settings },
];

export const Sidebar: React.FC<SidebarProps> = ({
  activeTab,
  onSelectTab,
  username,
  headUrl,
  onUsernameChange,
  launchState,
  disabled,
}) => {
  const [editingUser, setEditingUser] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);

  const statusColor =
    launchState === 'running'
      ? 'bg-emerald-400'
      : launchState === 'preparing'
      ? 'bg-amber-400 animate-pulse'
      : 'bg-emerald-500';

  const statusLabel =
    launchState === 'running'
      ? 'Oyun Açık'
      : launchState === 'preparing'
      ? 'Başlatılıyor'
      : 'Çevrimdışı / Hazır';

  const handleToggleEdit = () => {
    if (disabled) return;
    setEditingUser(true);
    setTimeout(() => inputRef.current?.focus(), 40);
  };

  return (
    <aside
      style={{
        backgroundColor: 'var(--bg-surface)',
        backgroundImage: 'var(--sidebar-ambient)',
        borderRight: '1px solid var(--border-card)',
      }}
      className="w-60 shrink-0 flex flex-col justify-between p-3.5 select-none"
    >
      {/* Top: Brand Header & Navigation */}
      <div>
        <div className="flex items-center gap-3 px-2 py-2 mb-5">
          <img src={headUrl} alt="" className="w-10 h-10 rounded-xl shrink-0 [image-rendering:pixelated]" />
          <div className="min-w-0">
            <div className="flex items-center gap-2">
              <span className="text-base font-bold tracking-tight text-white">LxClient</span>
              <span className="text-[10px] font-semibold px-1.5 py-0.5 rounded-md lx-accent-badge">
                v2.0
              </span>
            </div>
            <p className="text-[11px] text-zinc-500 truncate">Minecraft Launcher</p>
          </div>
        </div>

        {/* Navigation Menu */}
        <nav className="space-y-1">
          {NAV_ITEMS.map((item) => {
            const Icon = item.icon;
            const isActive = activeTab === item.id;
            return (
              <button
                key={item.id}
                onClick={() => onSelectTab(item.id)}
                className={`group w-full flex items-center gap-3 px-3 py-2.5 rounded-xl text-sm font-medium lx-nav-item cursor-pointer ${
                  isActive
                    ? 'lx-nav-active'
                    : 'text-zinc-400 hover:text-zinc-100 hover:bg-white/[0.04] border border-transparent'
                }`}
              >
                <Icon
                  className={`w-4 h-4 transition-transform duration-150 group-hover:scale-110 ${
                    isActive ? 'lx-accent-text' : 'text-zinc-500 group-hover:text-zinc-300'
                  }`}
                />
                <span>{item.label}</span>
                {item.id === 'console' && launchState !== 'idle' && (
                  <span className="ml-auto w-2 h-2 rounded-full bg-emerald-400 animate-pulse" />
                )}
              </button>
            );
          })}
        </nav>
      </div>

      {/* Bottom: Player Profile Card */}
      <div className="mt-4 p-3 rounded-2xl lx-card space-y-2.5">
        <div className="flex items-center gap-3">
          <div className="relative shrink-0">
            <img
              src={headUrl}
              alt="Skin"
              className="w-10 h-10 rounded-xl bg-zinc-900 border border-white/10 object-cover"
            />
            <span
              style={{ borderColor: 'var(--bg-card)' }}
              className={`absolute -bottom-0.5 -right-0.5 w-3 h-3 rounded-full border-2 ${statusColor}`}
            />
          </div>
          <div className="min-w-0 flex-1">
            <div className="text-[11px] font-medium text-emerald-400/90 truncate">
              {statusLabel}
            </div>
            <p className="text-xs font-semibold text-zinc-100 truncate">
              {username.trim() || 'Oyuncu'}
            </p>
          </div>
        </div>

        {editingUser ? (
          <input
            ref={inputRef}
            type="text"
            value={username}
            disabled={disabled}
            onBlur={() => setEditingUser(false)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' || e.key === 'Escape') setEditingUser(false);
            }}
            onChange={(e) => onUsernameChange(e.target.value)}
            placeholder="Kullanıcı adı..."
            maxLength={16}
            className="w-full px-2.5 py-1.5 text-xs rounded-lg lx-input text-zinc-100 placeholder-zinc-600"
          />
        ) : (
          <button
            type="button"
            disabled={disabled}
            onClick={handleToggleEdit}
            className="w-full py-1.5 px-2.5 rounded-lg bg-white/[0.04] hover:bg-white/[0.08] border border-white/[0.07] text-[11px] font-medium text-zinc-300 flex items-center justify-center gap-1.5 transition-colors disabled:opacity-50 cursor-pointer"
          >
            <ArrowLeftRight className="w-3 h-3 text-zinc-400" />
            <span>Profil Değiştir</span>
          </button>
        )}
      </div>
    </aside>
  );
};
