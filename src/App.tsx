import React, { useState, useEffect, useCallback, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { Titlebar } from './components/Titlebar';
import { Sidebar } from './components/Sidebar';
import { DashboardTab } from './components/DashboardTab';
import { VersionsTab } from './components/VersionsTab';
import { ModsTab } from './components/ModsTab';
import { ScreenshotsTab } from './components/ScreenshotsTab';
import { ConsoleTab } from './components/ConsoleTab';
import { SettingsTab } from './components/SettingsTab';
import {
  ActionResult,
  InstalledVersion,
  LauncherSettings,
  LogEntry,
  LogEvent,
  MojangVersion,
  ProgressEvent,
  SystemInfo,
  TabId,
  ThemeId,
  LoaderId,
} from './types';
import { diagnoseCrash } from './crash';
import { STEVE_FALLBACK_URI } from './steve';

const TAB_LABELS: Record<TabId, string> = {
  dashboard: 'Ana Sayfa',
  versions: 'Sürümler',
  mods: 'Modlar',
  screenshots: 'Ekran Görüntüleri',
  console: 'Canlı Konsol',
  settings: 'Ayarlar',
};

const DEFAULT_SETTINGS: LauncherSettings = {
  gameDirectory: '',
  gamePath: '',
  resolutionWidth: 1280,
  resolutionHeight: 720,
  fullscreen: false,
  javaPath: '',
  ram: 4096,
  lastUsername: '',
  lastVersion: '1.20.4',
  aikarFlags: false,
  theme: 'purple',
  lastLoader: 'vanilla',
};

export const App: React.FC = () => {
  const [activeTab, setActiveTab] = useState<TabId>('dashboard');
  const [settings, setSettings] = useState<LauncherSettings>(DEFAULT_SETTINGS);
  const [totalMemMb, setTotalMemMb] = useState<number>(8192);
  const [installedVersions, setInstalledVersions] = useState<InstalledVersion[]>([]);
  const [mojangVersions, setMojangVersions] = useState<MojangVersion[]>([]);
  const [username, setUsername] = useState<string>('');
  const [selectedVersion, setSelectedVersion] = useState<string>('1.20.4');
  const [launchState, setLaunchState] = useState<'idle' | 'preparing' | 'running'>('idle');
  const [progressPercent, setProgressPercent] = useState<number>(0);
  const [progressMessage, setProgressMessage] = useState<string>('');
  const [progressStage, setProgressStage] = useState<ProgressEvent['type'] | null>(null);
  const [loader, setLoader] = useState<LoaderId>('vanilla');
  const [problem, setProblem] = useState<string | null>(null);
  const recentLines = useRef<string[]>([]);
  const [headUrl, setHeadUrl] = useState(STEVE_FALLBACK_URI);

  // Kullanıcı adı değişince kafa simgesini yenile
  useEffect(() => {
    let stale = false;
    const timer = setTimeout(() => {
      invoke<string>('set_player_icon', { username })
        .then((url) => !stale && setHeadUrl(url))
        .catch(() => !stale && setHeadUrl(STEVE_FALLBACK_URI));
    }, 500);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  }, [username]);
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const logIdRef = useRef(1);

  useEffect(() => {
    const theme = settings.theme === 'green' ? 'green' : 'purple';
    document.documentElement.setAttribute('data-theme', theme);
  }, [settings.theme]);

  const appendLog = useCallback((type: LogEvent['type'], text: string) => {
    if (!text) return;
    recentLines.current = [...recentLines.current.slice(-300), text];
    const now = new Date().toLocaleTimeString('tr-TR');
    setLogs((prev) => {
      const next = [...prev, { id: logIdRef.current++, type, text, timestamp: now }];
      return next.length > 600 ? next.slice(next.length - 600) : next;
    });
  }, []);

  const refreshInstalledVersions = useCallback(async (customDir?: string) => {
    try {
      const list = await invoke<InstalledVersion[]>('get_installed_versions', {
        customDir: customDir || null,
      });
      setInstalledVersions(list);
    } catch {
      // ignore
    }
  }, []);

  useEffect(() => {
    (async () => {
      try {
        const info = await invoke<SystemInfo>('get_system_info');
        setTotalMemMb(info.totalMemMb);
        setSettings(info.settings);
        setInstalledVersions(info.installedVersions);
        setUsername(info.settings.lastUsername || '');
        setLoader(info.settings.lastLoader || 'vanilla');
        setSelectedVersion(
          info.settings.lastVersion ||
            info.installedVersions[0]?.id ||
            '1.20.4'
        );
        appendLog(
          'system',
          `LxClient hazır. Sistem RAM: ${(info.totalMemMb / 1024).toFixed(1)} GB | Yüklü Profiller: ${info.installedVersions.length}`
        );
      } catch (err) {
        appendLog('error', `Sistem bilgisi alınamadı: ${String(err)}`);
      }

      try {
        const mojang = await invoke<MojangVersion[]>('get_mojang_versions');
        setMojangVersions(mojang);
      } catch (err) {
        appendLog('warn', `Mojang sürüm listesi çekilemedi: ${String(err)}`);
      }
    })();
  }, [appendLog]);

  useEffect(() => {
    const unlisteners: Promise<() => void>[] = [];

    unlisteners.push(
      listen<LogEvent>('launcher-log', (e) => {
        appendLog(e.payload.type, e.payload.text);
      })
    );

    unlisteners.push(
      listen<ProgressEvent>('launcher-progress', (e) => {
        const { task, total, message, type } = e.payload;
        setProgressStage(type);
        const pct = total > 0 ? Math.min(100, Math.round((task / total) * 100)) : 0;
        setProgressPercent(pct);
        if (message) setProgressMessage(message);
      })
    );

    unlisteners.push(
      listen<string>('launcher-download-status', (e) => {
        if (e.payload) setProgressMessage(e.payload);
      })
    );

    unlisteners.push(
      listen('launcher-started', () => {
        setLaunchState('running');
        setProgressPercent(100);
        setProgressStage('launch');
        setProgressMessage('Minecraft açık');
        appendLog('system', 'Minecraft süreci başlatıldı.');
        refreshInstalledVersions();
      })
    );

    unlisteners.push(
      listen<number>('launcher-close', (e) => {
        setLaunchState('idle');
        setProgressPercent(0);
        setProgressMessage('');
        setProgressStage(null);
        if (e.payload !== 0) setProblem(diagnoseCrash(recentLines.current, e.payload));
        appendLog('system', `Minecraft kapandı (Çıkış kodu: ${e.payload}).`);
        refreshInstalledVersions();
      })
    );

    unlisteners.push(
      listen<string>('launcher-error', (e) => {
        setLaunchState('idle');
        setProgressPercent(0);
        setProgressMessage('');
        setProgressStage(null);
        setProblem(e.payload);
        appendLog('error', `Hata: ${e.payload}`);
      })
    );

    unlisteners.push(
      listen<string>('game-directory-changed', (e) => {
        refreshInstalledVersions(e.payload);
      })
    );

    return () => {
      unlisteners.forEach((p) => p.then((fn) => fn()).catch(() => {}));
    };
  }, [appendLog, refreshInstalledVersions]);

  // Seçim = Minecraft sürümü + loader
  const select = (version: string, nextLoader: LoaderId) => {
    setSelectedVersion(version);
    setLoader(nextLoader);
    setProblem(null);
    const updated = { ...settings, lastVersion: version, lastLoader: nextLoader };
    setSettings(updated);
    invoke('save_settings', { newSettings: updated }).catch(() => {});
  };

  const toSelection = (id: string): [string, LoaderId] => {
    const profile = installedVersions.find((v) => v.id === id);
    if (!profile || profile.kind === 'vanilla' || profile.kind === 'custom') return [id, 'vanilla'];
    return [profile.inheritsFrom || id, profile.kind];
  };

  const selectedProfileId =
    installedVersions.find((v) => v.kind === loader && v.inheritsFrom === selectedVersion)?.id ??
    selectedVersion;

  const launch = async (targetVersion: string, targetLoader: LoaderId) => {
    if (launchState !== 'idle') return;
    const cleanUser = username.trim() || 'Oyuncu';
    if (!username.trim()) setUsername(cleanUser);

    const updated = {
      ...settings,
      lastUsername: cleanUser,
      lastVersion: targetVersion,
      lastLoader: targetLoader,
    };
    setSelectedVersion(targetVersion);
    setLoader(targetLoader);
    setSettings(updated);
    setProblem(null);
    recentLines.current = [];
    setLaunchState('preparing');
    setProgressPercent(0);
    setProgressStage(null);
    setProgressMessage('Hazırlanıyor...');

    const reset = () => {
      setLaunchState('idle');
      setProgressPercent(0);
      setProgressStage(null);
      setProgressMessage('');
    };

    try {
      await invoke('save_settings', { newSettings: updated });
      const res = await invoke<ActionResult>('launch_game', {
        config: {
          username: cleanUser,
          version: targetVersion,
          loader: targetLoader,
          memoryMax: updated.ram,
          gameDirectory: updated.gamePath,
          resolutionWidth: updated.resolutionWidth,
          resolutionHeight: updated.resolutionHeight,
          fullscreen: updated.fullscreen,
          javaPath: updated.javaPath,
          aikarFlags: updated.aikarFlags,
        },
      });
      if (!res.success) reset();
      refreshInstalledVersions();
    } catch (err) {
      reset();
      setProblem(String(err));
      appendLog('error', `Başlatma hatası: ${String(err)}`);
    }
  };

  const handleStop = () => {
    invoke('stop_game').catch((err) => appendLog('error', String(err)));
  };

  const handleOpenFolder = async (folderType: string) => {
    const res = await invoke<ActionResult>('open_special_folder', { folderType });
    if (!res.success && res.error) {
      appendLog('error', res.error);
    }
  };

  const handleSaveSettings = async (updated: LauncherSettings) => {
    setSettings(updated);
    const res = await invoke<ActionResult>('save_settings', { newSettings: updated });
    if (res.success) {
      appendLog('system', `Ayarlar kaydedildi. Oyun dizini: ${updated.gamePath}`);
      await refreshInstalledVersions(updated.gamePath);
    } else if (res.error) {
      appendLog('error', res.error);
    }
  };

  const handleResetSettings = async () => {
    try {
      const defaults = await invoke<LauncherSettings>('reset_settings');
      setSettings(defaults);
      appendLog('system', 'Ayarlar varsayılana sıfırlandı.');
      await refreshInstalledVersions(defaults.gamePath);
    } catch (err) {
      appendLog('error', `Sıfırlama hatası: ${String(err)}`);
    }
  };

  const handleUsernameChange = (name: string) => {
    setUsername(name);
    const updated = { ...settings, lastUsername: name };
    setSettings(updated);
    invoke('save_settings', { newSettings: updated }).catch(() => {});
  };

  const handleInstantThemeChange = async (theme: ThemeId) => {
    const updated: LauncherSettings = { ...settings, theme };
    setSettings(updated);
    document.documentElement.setAttribute('data-theme', theme);
    await invoke<ActionResult>('save_settings', { newSettings: updated }).catch(() => {});
  };

  return (
    <div
      style={{ backgroundColor: 'var(--bg-base)' }}
      className="h-screen w-screen flex flex-col text-zinc-100 overflow-hidden"
    >
      <Titlebar activeTab={activeTab} activeTabLabel={TAB_LABELS[activeTab]} headUrl={headUrl} />

      <div className="flex-1 flex min-h-0">
        <Sidebar
          activeTab={activeTab}
          onSelectTab={setActiveTab}
          username={username}
          onUsernameChange={handleUsernameChange}
          headUrl={headUrl}
          launchState={launchState}
          disabled={launchState !== 'idle'}
        />

        <main className="flex-1 min-w-0 overflow-y-auto p-5">
          <div key={activeTab} className="h-full lx-page-enter">
            {activeTab === 'dashboard' && (
              <DashboardTab
                username={username}
                selectedVersion={selectedVersion}
                loader={loader}
                installedVersions={installedVersions}
                mojangVersions={mojangVersions}
                settings={settings}
                launchState={launchState}
                progressPercent={progressPercent}
                progressMessage={progressMessage}
                progressStage={progressStage}
                problem={problem}
                onDismissProblem={() => setProblem(null)}
                onSelect={select}
                onSelectProfile={(id) => select(...toSelection(id))}
                onPlay={() => launch(selectedVersion, loader)}
                onPlayProfile={(id) => launch(...toSelection(id))}
                onStop={handleStop}
                onOpenFolder={handleOpenFolder}
                onNavigate={setActiveTab}
              />
            )}

            {activeTab === 'versions' && (
              <VersionsTab
                installedVersions={installedVersions}
                mojangVersions={mojangVersions}
                selectedVersion={selectedProfileId}
                onSelectVersion={(id) => select(...toSelection(id))}
                onLaunchVersion={(id) => {
                  setActiveTab('dashboard');
                  launch(...toSelection(id));
                }}
                launchState={launchState}
              />
            )}

            {activeTab === 'mods' && (
              <ModsTab onOpenFolder={handleOpenFolder} />
            )}

            {activeTab === 'screenshots' && (
              <ScreenshotsTab onOpenFolder={handleOpenFolder} />
            )}

            {activeTab === 'console' && (
              <ConsoleTab
                logs={logs}
                onClear={() => setLogs([])}
              />
            )}

            {activeTab === 'settings' && (
              <SettingsTab
                settings={settings}
                totalMemMb={totalMemMb}
                username={username}
                onUsernameChange={handleUsernameChange}
                onSave={handleSaveSettings}
                onReset={handleResetSettings}
                onInstantThemeChange={handleInstantThemeChange}
              />
            )}
          </div>
        </main>
      </div>
    </div>
  );
};

export default App;
