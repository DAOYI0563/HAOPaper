import React, { useMemo, useState } from 'react';
import {
  ArrowLeft,
  Download,
  ExternalLink,
  FilePlus2,
  FileText,
  Loader2,
  Plus,
  RefreshCw,
  Search,
  Upload,
} from 'lucide-react';
import type {
  HubSearchResponse,
  ProjectSnapshot,
  ResearchRecord,
} from '../lib/types';
import {
  invokeNative,
  isDesktop,
  rpc,
  resolveErrorMessage,
  subscribeFileDrop,
  type CommandReceipt,
} from '../api';
import {
  humanError,
  papersFor,
  type PaperItem,
} from '../model';
import { Modal } from './Modal';

export interface ShelfProps {
  projectId: string;
  snapshot: ProjectSnapshot;
  failures: ResearchRecord[];
  selectedKey: string | null;
  onSelect: (item: PaperItem) => void;
  onRefresh: () => Promise<void>;
  onNotify: (message: string, tone?: 'ok' | 'warn') => void;
}

interface PendingFile {
  path: string;
  name: string;
  kind: 'pdf' | 'markdown';
}

export function Shelf({
  projectId,
  snapshot,
  failures,
  selectedKey,
  onSelect,
  onRefresh,
  onNotify,
}: ShelfProps) {
  const papers = useMemo(() => papersFor(snapshot), [snapshot]);
  const [busy, setBusy] = useState<string | null>(null);
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchQuery, setSearchQuery] = useState('');
  const [searchBusy, setSearchBusy] = useState(false);
  const [searchResult, setSearchResult] = useState<HubSearchResponse | null>(null);
  const [searchError, setSearchError] = useState<string | null>(null);
  const [downloading, setDownloading] = useState<string | null>(null);
  const [institutional, setInstitutional] = useState<{
    title: string;
    landing: string;
    las: string;
  } | null>(null);

  const addPaths = async (paths: string[]) => {
    const pdfs = paths.filter((path) => /\.pdf$/i.test(path));
    const markdowns = paths.filter((path) => /\.(md|markdown)$/i.test(path));
    if (!pdfs.length && !markdowns.length) {
      onNotify('这里只接收 PDF 和 Markdown 文件。', 'warn');
      return;
    }
    setBusy('import');
    try {
      if (pdfs.length) {
        await rpc<CommandReceipt>('import_papers', { project_id: projectId, paths: pdfs });
      }
      if (markdowns.length) {
        await rpc<CommandReceipt>('import_markdown', {
          project_id: projectId,
          paths: markdowns,
          source_pdf_id: null,
        });
      }
      await onRefresh();
      onNotify(`已加入 ${pdfs.length + markdowns.length} 份材料。`);
    } catch (reason) {
      onNotify(humanError(reason), 'warn');
    } finally {
      setBusy(null);
    }
  };

  const pick = async (kind: 'pdf' | 'markdown') => {
    if (!isDesktop()) {
      onNotify('选择本地文件要在桌面应用里操作。', 'warn');
      return;
    }
    setBusy(kind);
    try {
      const paths = await invokeNative<string[]>(
        kind === 'pdf' ? 'pick_papers' : 'pick_markdown',
        { directory: false },
      );
      if (paths?.length) await addPaths(paths);
    } catch (reason) {
      onNotify(humanError(reason), 'warn');
    } finally {
      setBusy(null);
    }
  };

  React.useEffect(() => {
    let active = true;
    let unlisten: (() => void) | null = null;
    void subscribeFileDrop((paths) => {
      if (active) void addPaths(paths);
    }).then((stop) => {
      if (active) unlisten = stop;
    });
    return () => {
      active = false;
      unlisten?.();
    };
  }, [projectId]);

  const retryFailure = async (record: ResearchRecord) => {
    setBusy(record.id);
    try {
      await rpc('retry_literature', {
        project_id: projectId,
        reference: { id: record.id, revision: record.revision },
        action: 'parse',
        replacement_source: null,
      });
      await onRefresh();
      onNotify('已重新排入这篇论文的获取与核查。');
    } catch (reason) {
      onNotify(humanError(reason), 'warn');
    } finally {
      setBusy(null);
    }
  };

  const search = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!searchQuery.trim()) return;
    setSearchBusy(true);
    setSearchError(null);
    setInstitutional(null);
    try {
      const result = await invokeNative<HubSearchResponse>('paper_hub_search', {
        request: {
          query: searchQuery.trim(),
          mode: 'search',
          source: 'auto',
          year: '',
          limit: 8,
        },
      });
      setSearchResult(result);
    } catch (reason) {
      setSearchError(humanError(reason));
    } finally {
      setSearchBusy(false);
    }
  };

  const download = async (paper: NonNullable<HubSearchResponse>['papers'][number]) => {
    setDownloading(paper.id);
    setInstitutional(null);
    try {
      const result = await invokeNative<Record<string, any>>('paper_hub_download', {
        projectId,
        request: {
          title: paper.title,
          authors: paper.authors,
          year: paper.year ?? null,
          doi: paper.doi ?? null,
          paper_id: paper.id,
          arxiv_id: paper.arxiv_id ?? null,
          source: paper.source,
          pdf_url: paper.pdf_url ?? null,
          url: paper.url || null,
        },
      });
      if (result?.status === 'needs_institutional') {
        setInstitutional({
          title: paper.title,
          landing: String(result.landing_url ?? paper.url),
          las: String(result.las_url ?? ''),
        });
      } else {
        onNotify(`已下载并加入书架：${result?.filename || paper.title}`);
        await onRefresh();
      }
    } catch (reason) {
      onNotify(humanError(reason), 'warn');
    } finally {
      setDownloading(null);
    }
  };

  const openInstitutional = async (url: string) => {
    try {
      await invokeNative('paper_hub_open_url', { url, preferEgo: true });
    } catch (reason) {
      onNotify(humanError(reason), 'warn');
    }
  };

  return (
    <>
      <aside className="shelf" aria-label="书架">
        <div className="shelf-head">
          <h2>书架</h2>
          <span>{papers.length}</span>
        </div>
        <div className="shelf-scroll">
          {papers.length ? (
            <section aria-label="论文与文献">
              <h3>论文与文献</h3>
              <div className="paper-list">
                {papers.map((paper) => (
                  <button
                    key={paper.key}
                    type="button"
                    className={`paper-item${selectedKey === paper.key ? ' is-active' : ''}`}
                    onClick={() => onSelect(paper)}
                  >
                    <span className={`paper-dot is-${paper.status}`} aria-hidden="true" />
                    <span className="paper-copy">
                      <span className="paper-title">{paper.title}</span>
                      <span className="paper-meta">
                        {paper.subtitle || '材料'} · {paper.statusLabel}
                      </span>
                    </span>
                  </button>
                ))}
              </div>
            </section>
          ) : (
            <div className="shelf-empty">
              <FileText size={18} aria-hidden="true" />
              <p>书架还是空的。加入 PDF 或 Markdown，让研究台先读起来。</p>
            </div>
          )}

          {failures.length ? (
            <section className="shelf-failures" aria-label="需要修复的文献">
              <h3>需要修复</h3>
              {failures.map((failure) => (
                <div className="failure-item" key={failure.id}>
                  <span className="failure-mark" aria-hidden="true" />
                  <div>
                    <strong>{failure.title || '一篇文献'}</strong>
                    <p>{String(failure.body?.state ?? failure.body?.error ?? '全文没有取到。')}</p>
                    <button
                      type="button"
                      className="text-button"
                      disabled={busy === failure.id}
                      onClick={() => void retryFailure(failure)}
                    >
                      {busy === failure.id ? (
                        <Loader2 size={13} className="spin" aria-hidden="true" />
                      ) : (
                        <RefreshCw size={13} aria-hidden="true" />
                      )}
                      重试
                    </button>
                  </div>
                </div>
              ))}
            </section>
          ) : null}
        </div>

        <div className="shelf-actions">
          <div className="shelf-add">
            <button
              type="button"
              className="button button-shelf"
              disabled={busy === 'import' || busy === 'pdf'}
              onClick={() => void pick('pdf')}
            >
              {busy === 'pdf' ? <Loader2 size={14} className="spin" /> : <Plus size={14} />}
              添加 PDF
            </button>
            <button
              type="button"
              className="button button-shelf"
              disabled={busy === 'import' || busy === 'markdown'}
              onClick={() => void pick('markdown')}
            >
              {busy === 'markdown' ? <Loader2 size={14} className="spin" /> : <FilePlus2 size={14} />}
              添加 MD
            </button>
          </div>
          <button type="button" className="button button-shelf-search" onClick={() => setSearchOpen(true)}>
            <Search size={14} aria-hidden="true" />
            联网找文献
          </button>
        </div>
      </aside>

      {searchOpen ? (
        <Modal
          title="联网找文献"
          subtitle="搜到的论文可以直接下载到当前研究的书架。"
          onClose={() => setSearchOpen(false)}
          wide
        >
          <form className="search-form" onSubmit={search}>
            <label className="field">
              <span>搜索词</span>
              <span className="search-field">
                <Search size={16} aria-hidden="true" />
                <input
                  autoFocus
                  value={searchQuery}
                  onChange={(event) => setSearchQuery(event.target.value)}
                  placeholder="标题、作者、关键词或 DOI"
                  spellCheck={false}
                />
              </span>
            </label>
            <button type="submit" className="button button-primary" disabled={searchBusy || !searchQuery.trim()}>
              {searchBusy ? <Loader2 size={15} className="spin" aria-hidden="true" /> : <Search size={15} aria-hidden="true" />}
              搜索
            </button>
          </form>

          {searchError ? (
            <div className="inline-alert error" role="alert">
              <span>{searchError}</span>
            </div>
          ) : null}

          {searchResult ? (
            <div className="search-results">
              <div className="search-results-head">
                <span>{searchResult.engine || '文献检索'}</span>
                <span>{searchResult.total} 条结果</span>
              </div>
              {searchResult.papers.length ? (
                searchResult.papers.map((paper) => (
                  <article className="search-result" key={paper.id}>
                    <div className="search-result-main">
                      <h3>{paper.title}</h3>
                      <p className="search-result-meta">
                        {[paper.authors.slice(0, 3).join(', '), paper.year, paper.journal]
                          .filter(Boolean)
                          .join(' · ')}
                      </p>
                      {paper.abstract_text ? <p className="search-result-abstract">{paper.abstract_text}</p> : null}
                    </div>
                    <div className="search-result-action">
                      <span className="source-chip">{paper.source || '文献'}</span>
                      <button
                        type="button"
                        className="button button-quiet button-small"
                        disabled={downloading === paper.id}
                        onClick={() => void download(paper)}
                      >
                        {downloading === paper.id ? (
                          <Loader2 size={14} className="spin" aria-hidden="true" />
                        ) : (
                          <Download size={14} aria-hidden="true" />
                        )}
                        下载
                      </button>
                    </div>
                  </article>
                ))
              ) : (
                <div className="modal-empty">没有找到结果，换一个更具体的关键词试试。</div>
              )}
              {searchResult.note ? <p className="search-note">{searchResult.note}</p> : null}
            </div>
          ) : null}

          {institutional ? (
            <div className="institutional-card" role="status">
              <div>
                <strong>这篇论文需要机构授权</strong>
                <p>{institutional.title}</p>
              </div>
              <div className="institutional-actions">
                {institutional.las ? (
                  <button
                    type="button"
                    className="button button-primary button-small"
                    onClick={() => void openInstitutional(institutional.las)}
                  >
                    <ExternalLink size={14} aria-hidden="true" />
                    打开机构获取
                  </button>
                ) : null}
                <button
                  type="button"
                  className="button button-quiet button-small"
                  onClick={() => void openInstitutional(institutional.landing)}
                >
                  原始页面
                </button>
              </div>
            </div>
          ) : null}

          <p className="search-footnote">
            <Upload size={13} aria-hidden="true" />
            下载后的 PDF 会自动出现在书架，并等待解析。
          </p>
        </Modal>
      ) : null}
    </>
  );
}
