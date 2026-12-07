import React, { useCallback, useEffect, useRef, useState } from 'react';
import { AlertTriangle } from 'lucide-react';
import type { Project, RunMode, WorkspaceSnapshot } from './lib/types';
import { checkDefaultModel, isModelConfigured, rpc, type DefaultModelAlert, type Settings } from './api';
import { ConfigCard } from './components/ConfigCard';
import { Desk } from './components/Desk';
import { Home, type PendingFile } from './components/Home';
import { Wordmark } from './components/Wordmark';
import { humanError } from './model';

type Screen = 'loading' | 'onboarding' | 'home' | 'desk' | 'settings' | 'error';
type ReturnScreen = 'home' | 'desk';

function wantsFirstRun(): boolean {
  if (typeof window === 'undefined') return false;
  const query = new URLSearchParams(window.location.search);
  return query.get('first-run') === '1' || query.get('onboarding') === '1';
}

function deepLinkedProject(): string | null {
  if (typeof window === 'undefined') return null;
  return new URLSearchParams(window.location.search).get('project');
}

function titleFromBrief(brief: string): string {
  const clean = brief.replace(/\s+/g, ' ').trim();
  const first = clean.split(/[。！？!?\n]/)[0]?.trim() || clean;
  return (first || '新的研究').slice(0, 80);
}

export function App() {
  const [screen, setScreen] = useState<Screen>('loading');
  const [settings, setSettings] = useState<Settings | null>(null);
  const [workspace, setWorkspace] = useState<WorkspaceSnapshot | null>(null);
  const [projectId, setProjectId] = useState<string | null>(null);
  const [returnScreen, setReturnScreen] = useState<ReturnScreen>('home');
  const [homeLoading, setHomeLoading] = useState(false);
  const [creating, setCreating] = useState(false);
  const [homeError, setHomeError] = useState<string | null>(null);
  const [bootError, setBootError] = useState<string | null>(null);
  const [startupNotice, setStartupNotice] = useState<string | null>(null);
  const [modelAlert, setModelAlert] = useState<DefaultModelAlert | null>(null);
  const [modelAlertDismissed, setModelAlertDismissed] = useState(false);
  const modelCheckRef = useRef(false);

  const fetchWorkspace = useCallback(async () => {
    const next = await rpc<WorkspaceSnapshot>('workspace');
    setWorkspace(next);
    return next;
  }, []);

  const boot = useCallback(async () => {
    setScreen('loading');
    setBootError(null);
    try {
      const [nextSettings, nextWorkspace] = await Promise.all([
        rpc<Settings>('read_settings'),
        rpc<WorkspaceSnapshot>('workspace'),
      ]);
      setSettings(nextSettings);
      setWorkspace(nextWorkspace);
      if (wantsFirstRun() || !isModelConfigured(nextSettings)) {
        setScreen('onboarding');
        return;
      }
      const requested = deepLinkedProject();
      const project =
        requested && nextWorkspace.projects.find((item) => item.id === requested && !item.archived);
      if (project) {
        setProjectId(project.id);
        setScreen('desk');
      } else {
        setScreen('home');
      }
    } catch (reason) {
      setBootError(humanError(reason));
      setScreen('error');
    }
  }, []);

  useEffect(() => {
    void boot();
  }, [boot]);

  // 首屏加载后，在后台自检默认模型是否真的可用；每次启动最多跑一次，不阻塞研究。
  useEffect(() => {
    if (modelCheckRef.current) return;
    if (!settings) return;
    if (screen !== 'home' && screen !== 'desk') return;
    if (!isModelConfigured(settings)) return;
    modelCheckRef.current = true;
    void checkDefaultModel(settings).then((alert) => {
      if (alert) {
        setModelAlert(alert);
        setModelAlertDismissed(false);
      }
    });
  }, [settings, screen]);

  const openHome = useCallback(async () => {
    setScreen('home');
    setProjectId(null);
    setStartupNotice(null);
    if (typeof window !== 'undefined') {
      const url = new URL(window.location.href);
      url.searchParams.delete('project');
      url.searchParams.delete('first-run');
      url.searchParams.delete('onboarding');
      window.history.replaceState(null, '', url);
    }
    setHomeLoading(true);
    try {
      await fetchWorkspace();
    } catch (reason) {
      setHomeError(humanError(reason));
    } finally {
      setHomeLoading(false);
    }
  }, [fetchWorkspace]);

  const openProject = useCallback((id: string) => {
    setStartupNotice(null);
    setProjectId(id);
    setScreen('desk');
    if (typeof window !== 'undefined') {
      const url = new URL(window.location.href);
      url.searchParams.set('project', id);
      window.history.replaceState(null, '', url);
    }
  }, []);

  const openSettings = (from: ReturnScreen) => {
    setReturnScreen(from);
    setStartupNotice(null);
    setScreen('settings');
  };

  const rememberSettings = (next: Settings) => {
    setSettings(next);
  };

  const closeSettings = () => {
    setScreen(returnScreen === 'desk' && projectId ? 'desk' : 'home');
  };

  const startResearch = async (brief: string, files: PendingFile[], mode: RunMode) => {
    setCreating(true);
    setHomeError(null);
    let created: Project | null = null;
    const warnings: string[] = [];
    try {
      created = await rpc<Project>('create_project', {
        title: titleFromBrief(brief),
        brief,
        run_mode: mode,
      });
    } catch (reason) {
      setHomeError(humanError(reason));
      setCreating(false);
      return;
    }

    const pdfs = files.filter((file) => file.kind === 'pdf').map((file) => file.path);
    const markdowns = files.filter((file) => file.kind === 'markdown').map((file) => file.path);
    try {
      if (pdfs.length) {
        await rpc('import_papers', { project_id: created.id, paths: pdfs });
      }
      if (markdowns.length) {
        await rpc('import_markdown', {
          project_id: created.id,
          paths: markdowns,
          source_pdf_id: null,
        });
      }
    } catch (reason) {
      warnings.push(`材料没有全部加入：${humanError(reason)}`);
    }

    try {
      await rpc('control_run', { project_id: created.id, action: 'resume' });
    } catch (reason) {
      warnings.push(`研究没有马上启动：${humanError(reason)}`);
    }

    try {
      await fetchWorkspace();
    } catch {
      // The desk will retry on its own.
    }
    setCreating(false);
    setStartupNotice(warnings.length ? warnings.join(' ') : null);
    setProjectId(created.id);
    setScreen('desk');
    if (typeof window !== 'undefined') {
      const url = new URL(window.location.href);
      url.searchParams.set('project', created.id);
      window.history.replaceState(null, '', url);
    }
  };

  const handleFirstConfig = async (next: Settings) => {
    setSettings(next);
    setModelAlert(null);
    setModelAlertDismissed(false);
    try {
      await fetchWorkspace();
    } catch {
      // Home can still show locally known projects.
    }
    setScreen('home');
    setHomeError(null);
  };

  const handleSettingsSaved = async (next: Settings) => {
    setSettings(next);
    setModelAlert(null);
    setModelAlertDismissed(false);
    if (returnScreen === 'desk' && projectId) {
      setScreen('desk');
    } else {
      await openHome();
    }
  };

  if (screen === 'loading') {
    return (
      <div className="boot-screen">
        <Wordmark />
        <div className="boot-mark" aria-hidden="true">
          <span />
          <span />
          <span />
        </div>
        <p>正在打开研究台…</p>
      </div>
    );
  }

  if (screen === 'error') {
    return (
      <div className="fatal-screen">
        <Wordmark />
        <div>
          <h1>研究台没有打开</h1>
          <p>{bootError || '本地工作区暂时没有响应。'}</p>
          <button type="button" className="button button-primary" onClick={() => void boot()}>
            再试一次
          </button>
        </div>
      </div>
    );
  }

  if (screen === 'onboarding') {
    return (
      <ConfigCard
        firstRun
        initial={wantsFirstRun() ? null : settings}
        onSaved={(next) => void handleFirstConfig(next)}
      />
    );
  }

  if (screen === 'settings') {
    return (
      <ConfigCard
        firstRun={false}
        initial={settings}
        onSaved={(next) => void handleSettingsSaved(next)}
        onPersisted={rememberSettings}
        onClose={closeSettings}
      />
    );
  }

  const modelBanner =
    modelAlert && !modelAlertDismissed ? (
      <div className="model-alert" role="status">
        <AlertTriangle size={16} aria-hidden="true" />
        <span>
          默认模型 {modelAlert.name} 现在不可用（{modelAlert.reason}）
        </span>
        <button
          type="button"
          className="button button-quiet button-small"
          onClick={() => openSettings(screen === 'desk' ? 'desk' : 'home')}
        >
          重新选择模型
        </button>
        <button
          type="button"
          className="model-alert-close"
          aria-label="关闭提示"
          onClick={() => setModelAlertDismissed(true)}
        >
          ×
        </button>
      </div>
    ) : null;

  if (screen === 'desk' && projectId) {
    return (
      <>
        {modelBanner}
        <Desk
          key={projectId}
          projectId={projectId}
          startupNotice={startupNotice}
          onBack={() => void openHome()}
          onSettings={() => openSettings('desk')}
        />
      </>
    );
  }

  return (
    <>
      {modelBanner}
      <Home
        workspace={workspace}
        loading={homeLoading}
        creating={creating}
        error={homeError}
        defaultMode={settings?.run_mode_for_new_project ?? 'fast'}
        onStart={startResearch}
        onOpenProject={openProject}
        onSettings={() => openSettings('home')}
        onRetry={() => void openHome()}
      />
    </>
  );
}

export default App;
