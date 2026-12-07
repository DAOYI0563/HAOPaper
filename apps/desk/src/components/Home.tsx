import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowRight,
  ArrowUpRight,
  FilePlus2,
  FileText,
  Loader2,
  Settings,
  Upload,
  X,
} from 'lucide-react';
import {
  invokeNative,
  isDesktop,
  localGet,
  localSet,
  subscribeFileDrop,
} from '../api';
import type { WorkspaceSnapshot } from '../lib/types';
import {
  RUN_MODE_ASK_KEY,
  RUN_MODE_LABELS,
  RUN_MODE_NOTE,
  RUN_MODE_SHORT,
  RUN_MODE_TIMES,
  type RunMode,
} from '../lib/types';
import {
  activeRun,
  formatWhen,
  PHASES,
  plainRunStatus,
  projectPhaseLabel,
} from '../model';
import { Wordmark } from './Wordmark';

interface PendingFile {
  path: string;
  name: string;
  kind: 'pdf' | 'markdown';
}

interface HomeProps {
  workspace: WorkspaceSnapshot | null;
  loading: boolean;
  creating: boolean;
  error: string | null;
  initialBrief?: string;
  /** 设置里的默认模式；开始页用它初始化。 */
  defaultMode: RunMode;
  onStart: (brief: string, files: PendingFile[], mode: RunMode) => Promise<void>;
  onOpenProject: (projectId: string) => void;
  onSettings: () => void;
  onRetry: () => void;
}

function fileKind(path: string): PendingFile['kind'] | null {
  if (/\.pdf$/i.test(path)) return 'pdf';
  if (/\.(md|markdown)$/i.test(path)) return 'markdown';
  return null;
}

function fileName(path: string): string {
  return path.split(/[\\/]/).pop() || path;
}

export function Home({
  workspace,
  loading,
  creating,
  error,
  initialBrief = '',
  defaultMode,
  onStart,
  onOpenProject,
  onSettings,
  onRetry,
}: HomeProps) {
  const [brief, setBrief] = useState(initialBrief);
  const [runMode, setRunMode] = useState<RunMode>(defaultMode);
  // 复选框状态纯本地：只决定这张表单要不要再问，不进入设置。
  const [askBeforeNewRun, setAskBeforeNewRun] = useState<boolean>(
    () => localGet(RUN_MODE_ASK_KEY) !== '0',
  );
  useEffect(() => setRunMode(defaultMode), [defaultMode]);
  const toggleAsk = (ask: boolean) => {
    setAskBeforeNewRun(ask);
    localSet(RUN_MODE_ASK_KEY, ask ? '1' : '0');
  };
  const [files, setFiles] = useState<PendingFile[]>([]);
  const [dragActive, setDragActive] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [localError, setLocalError] = useState<string | null>(null);
  const textarea = useRef<HTMLTextAreaElement>(null);

  const projects = useMemo(
    () =>
      (workspace?.projects ?? [])
        .filter((project) => !project.archived)
        .slice()
        .sort((a, b) => b.updated_at.localeCompare(a.updated_at)),
    [workspace],
  );

  const addPaths = (paths: string[]) => {
    const next = paths
      .map((path) => {
        const kind = fileKind(path);
        return kind ? { path, name: fileName(path), kind } : null;
      })
      .filter((item): item is PendingFile => Boolean(item));
    if (!next.length) {
      setNotice('这里只接收 PDF 和 Markdown 文件。');
      return;
    }
    setFiles((current) => {
      const known = new Set(current.map((file) => file.path));
      return [...current, ...next.filter((file) => !known.has(file.path))];
    });
    setNotice(null);
  };

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | null = null;
    void subscribeFileDrop((paths) => {
      if (!active) return;
      addPaths(paths);
    }).then((stop) => {
      if (active) unlisten = stop;
    });
    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  const pick = async (kind: PendingFile['kind']) => {
    if (!isDesktop()) {
      setNotice('浏览器预览里无法选择本地文件，桌面端可以直接拖入或用按钮选择。');
      return;
    }
    try {
      const paths = await invokeNative<string[]>(
        kind === 'pdf' ? 'pick_papers' : 'pick_markdown',
        { directory: false },
      );
      if (paths?.length) addPaths(paths);
    } catch (reason: any) {
      setLocalError(reason?.message || '没有打开文件选择器，请再试一次。');
    }
  };

  const submit = async (event?: React.FormEvent) => {
    event?.preventDefault();
    if (!brief.trim() || creating) return;
    setLocalError(null);
    try {
      await onStart(brief.trim(), files, runMode);
    } catch {
      // The app-level error banner already explains what happened.
    }
  };

  return (
    <div className="home-shell">
      <header className="plain-topbar home-topbar">
        <Wordmark />
        <div className="topbar-actions">
          <span className="topbar-note">本地工作区</span>
          <button type="button" className="button button-quiet button-small" onClick={onSettings}>
            <Settings size={15} aria-hidden="true" />
            设置
          </button>
        </div>
      </header>

      <main className="home-main">
        <section className="home-intro" aria-labelledby="home-title">
          <div>
            <h1 id="home-title">
              <span className="title-line">把问题放上来，</span>
              <br />
              <span className="title-line is-accent">研究从今天推进。</span>
            </h1>
            <p className="home-lede">
              HAOPaper 会先读材料、找方向、推理论、跑仿真，再把能交出去的东西整理好。
              你只需要在关键处做决定。
            </p>
          </div>
          <ol className="phase-legend" aria-label="研究会经过的五个阶段">
            {PHASES.map((phase, index) => (
              <li key={phase.id}>
                <span className="phase-legend-index" aria-hidden="true">
                  {String(index + 1).padStart(2, '0')}
                </span>
                <span>
                  <strong>{phase.label}</strong>
                  <small>{phase.note}</small>
                </span>
              </li>
            ))}
          </ol>
        </section>

        <section className="composer" aria-labelledby="composer-title">
          <form onSubmit={submit}>
            <div className="composer-heading">
              <h2 id="composer-title">你想研究什么？</h2>
              <span>可以只写一个模糊的想法</span>
            </div>
            <label className="sr-only" htmlFor="research-brief">
              研究问题或目标
            </label>
            <textarea
              id="research-brief"
              ref={textarea}
              value={brief}
              onChange={(event) => setBrief(event.target.value)}
              onKeyDown={(event) => {
                if ((event.metaKey || event.ctrlKey) && event.key === 'Enter') {
                  event.preventDefault();
                  void submit();
                }
              }}
              rows={7}
              placeholder="例如：在未知强度的脉冲噪声下，如何让稀疏信号恢复不再依赖手工调参？我希望方法能证明收敛，并在公开基线上做仿真对照。"
            />

            <div className="run-mode-picker">
              {askBeforeNewRun ? (
                <>
                  <span className="run-mode-label" id="run-mode-label">
                    本次运行模式
                  </span>
                  <div className="segmented" role="radiogroup" aria-labelledby="run-mode-label">
                    {(['fast', 'full'] as RunMode[]).map((mode) => (
                      <button
                        key={mode}
                        type="button"
                        role="radio"
                        className={runMode === mode ? 'is-selected' : ''}
                        aria-checked={runMode === mode}
                        onClick={() => setRunMode(mode)}
                      >
                        {RUN_MODE_LABELS[mode]}（{RUN_MODE_TIMES[mode]}）
                      </button>
                    ))}
                  </div>
                  <small>{RUN_MODE_NOTE}</small>
                  <label className="run-mode-ask">
                    <input
                      type="checkbox"
                      checked={askBeforeNewRun}
                      onChange={(event) => toggleAsk(event.target.checked)}
                    />
                    每次开始研究前确认运行模式
                  </label>
                </>
              ) : (
                <small>
                  按{RUN_MODE_SHORT[defaultMode]}开始 ·{' '}
                  <button type="button" className="text-button" onClick={onSettings}>
                    改默认
                  </button>{' '}
                  <label className="run-mode-ask">
                    <input
                      type="checkbox"
                      checked={askBeforeNewRun}
                      onChange={(event) => toggleAsk(event.target.checked)}
                    />
                    改回每次都问
                  </label>
                </small>
              )}
            </div>

            <div
              className={`drop-zone${dragActive ? ' is-dragging' : ''}`}
              onDragEnter={(event) => {
                event.preventDefault();
                setDragActive(true);
              }}
              onDragOver={(event) => {
                event.preventDefault();
                setDragActive(true);
              }}
              onDragLeave={(event) => {
                if (!event.currentTarget.contains(event.relatedTarget as Node)) setDragActive(false);
              }}
              onDrop={(event) => {
                event.preventDefault();
                setDragActive(false);
                if (!isDesktop()) setNotice('浏览器预览里不能导入本地文件；桌面端可以直接拖入。');
              }}
            >
              <div className="drop-copy">
                {files.length ? <FileText size={18} aria-hidden="true" /> : <Upload size={18} aria-hidden="true" />}
                <span>
                  {files.length
                    ? `已放入 ${files.length} 份材料`
                    : '拖入论文 PDF 或 Markdown，也可以直接开始'}
                </span>
              </div>
              <div className="drop-actions">
                <button type="button" className="text-button" onClick={() => void pick('pdf')}>
                  <FilePlus2 size={14} aria-hidden="true" />
                  添加 PDF
                </button>
                <span aria-hidden="true">/</span>
                <button type="button" className="text-button" onClick={() => void pick('markdown')}>
                  添加 Markdown
                </button>
              </div>
            </div>

            {files.length ? (
              <ul className="pending-files" aria-label="待加入研究的材料">
                {files.map((file) => (
                  <li key={file.path}>
                    <FileText size={13} aria-hidden="true" />
                    <span title={file.path}>{file.name}</span>
                    <button
                      type="button"
                      aria-label={`移除 ${file.name}`}
                      onClick={() =>
                        setFiles((current) => current.filter((item) => item.path !== file.path))
                      }
                    >
                      <X size={12} aria-hidden="true" />
                    </button>
                  </li>
                ))}
              </ul>
            ) : null}

            {localError || error ? (
              <div className="inline-alert error home-error" role="alert">
                <span>{localError || error}</span>
                {error && !localError ? (
                  <button type="button" className="text-button" onClick={onRetry}>
                    重试
                  </button>
                ) : null}
              </div>
            ) : null}
            {notice ? (
              <div className="inline-status home-notice" role="status">
                <span>{notice}</span>
                <button type="button" className="text-button" onClick={() => setNotice(null)}>
                  知道了
                </button>
              </div>
            ) : null}

            <div className="composer-footer">
              <span className="composer-hint">Ctrl / ⌘ + Enter 也可以开始</span>
              <button
                type="submit"
                className="button button-primary button-large"
                disabled={creating || !brief.trim()}
              >
                {creating ? (
                  <>
                    <Loader2 size={17} className="spin" aria-hidden="true" />
                    正在建立研究…
                  </>
                ) : (
                  <>
                    开始研究
                    <ArrowRight size={17} aria-hidden="true" />
                  </>
                )}
              </button>
            </div>
          </form>
        </section>

        <section className="archive" aria-labelledby="archive-title">
          <header className="archive-head">
            <div>
              <h2 id="archive-title">研究档案</h2>
              <p>{projects.length ? `${projects.length} 项研究 · 都在这台电脑上` : '你的研究会留在这里'}</p>
            </div>
            {loading ? <Loader2 size={16} className="spin" aria-hidden="true" /> : null}
          </header>

          {projects.length ? (
            <div className="project-list">
              {projects.map((project) => {
                const run = activeRun(workspace, project.id);
                const status = plainRunStatus(run);
                const active = run?.status === 'RUNNING' || run?.status === 'QUEUED';
                return (
                  <button
                    key={project.id}
                    type="button"
                    className="project-row"
                    onClick={() => onOpenProject(project.id)}
                  >
                    <span className="project-row-main">
                      <span className="project-row-title">{project.title}</span>
                      <span className="project-row-meta">
                        <span className={`status-dot ${active ? 'is-live' : ''}`} aria-hidden="true" />
                        {projectPhaseLabel(run)} · {status}
                      </span>
                    </span>
                    <span className="project-row-date">{formatWhen(project.updated_at)}</span>
                    <ArrowUpRight size={17} className="project-row-arrow" aria-hidden="true" />
                  </button>
                );
              })}
            </div>
          ) : (
            <div className="archive-empty">
              <FileText size={20} aria-hidden="true" />
              <p>还没有研究。写下第一个问题，从上面开始。</p>
            </div>
          )}
        </section>
      </main>
    </div>
  );
}

export type { PendingFile };
