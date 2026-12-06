import React, { useEffect, useMemo, useState } from 'react';
import {
  ArrowUpRight,
  BookOpen,
  Check,
  ChevronRight,
  FileCode2,
  FileText,
  Loader2,
  Package,
  ScrollText,
  TriangleAlert,
} from 'lucide-react';
import { RichText } from '../lib/components/RichText';
import type {
  Artifact,
  ProjectSnapshot,
  ResearchRecord,
} from '../lib/types';
import { invokeNative, rpc, type CommandReceipt } from '../api';
import {
  prettyFileName,
  formatBytes,
  formatWhen,
  humanError,
  proofState,
  recordLabel,
  recordSummary,
  type ViewSelection,
} from '../model';

interface ViewerProps {
  snapshot: ProjectSnapshot;
  selection: ViewSelection;
  onSelectRecord: (id: string) => void;
  onSelectPackage: () => void;
  onRefresh: () => Promise<void>;
  onNotify: (message: string, tone?: 'ok' | 'warn') => void;
}

interface Selected {
  artifact?: Artifact;
  record?: ResearchRecord;
}

const PACKAGE_KINDS = new Set([
  'research_package',
  'research_artifact',
  'export_report',
  'paper_draft',
]);

function titleFor(selected: Selected, selection: ViewSelection): string {
  if (selected.record) return selected.record.title;
  if (selected.artifact) return prettyFileName(selected.artifact.original_name);
  if (selection?.type === 'package') return '成果打包';
  return '查看';
}

function metaFor(selected: Selected): string {
  if (selected.record) {
    return [recordLabel(selected.record.kind), `更新于 ${formatWhen(selected.record.created_at)}`]
      .filter(Boolean)
      .join(' · ');
  }
  if (selected.artifact) {
    return [
      'PDF',
      formatBytes(selected.artifact.size),
      `加入于 ${formatWhen(selected.artifact.created_at)}`,
    ]
      .filter(Boolean)
      .join(' · ');
  }
  return '研究产出';
}

export function Viewer({
  snapshot,
  selection,
  onSelectRecord,
  onSelectPackage,
  onRefresh,
  onNotify,
}: ViewerProps) {
  const [busy, setBusy] = useState<string | null>(null);

  const selected = useMemo<Selected>(() => {
    if (!selection) return {};
    if (selection.type === 'artifact') {
      return { artifact: snapshot.artifacts.find((item) => item.id === selection.id) };
    }
    if (selection.type === 'record') {
      return { record: snapshot.records.find((item) => item.id === selection.id) };
    }
    return {};
  }, [selection, snapshot]);

  const documentForArtifact = useMemo(() => {
    if (!selected.artifact) return undefined;
    return snapshot.records.find(
      (record) =>
        record.kind === 'canonical_document' &&
        (record.body?.source_pdf === selected.artifact?.id ||
          record.body?.source_pdf_id === selected.artifact?.id ||
          record.body?.artifact_id === selected.artifact?.id),
    );
  }, [snapshot.records, selected.artifact]);

  const [fullDocument, setFullDocument] = useState<ResearchRecord | null>(null);
  useEffect(() => {
    setFullDocument(null);
    const summary = documentForArtifact;
    if (!selected.artifact || !summary || typeof summary.body?.markdown === 'string') return;
    let cancelled = false;
    void rpc<ResearchRecord>('record', {
      project_id: snapshot.project.id,
      reference: { id: summary.id, revision: summary.revision },
    })
      .then((record) => {
        if (!cancelled) setFullDocument(record);
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [selected.artifact, documentForArtifact, snapshot.project.id]);

  const parseArtifact = async (artifact: Artifact) => {
    setBusy(`parse-${artifact.id}`);
    try {
      const receipt = await rpc<CommandReceipt>('parse_paper', {
        project_id: snapshot.project.id,
        artifact_id: artifact.id,
        model: '',
        language: '',
      });
      onNotify(receipt?.message || '已开始解析这篇论文。');
      await onRefresh();
    } catch (reason) {
      onNotify(humanError(reason), 'warn');
    } finally {
      setBusy(null);
    }
  };

  const navLabel =
    selection?.type === 'package' ? '成果打包' : selected.record ? recordLabel(selected.record.kind) : '查看';

  return (
    <aside className="viewer" aria-label="查看器">
      <div className="viewer-bar">
        <span className="viewer-bar-label">查看</span>
        <span className="viewer-bar-context">{navLabel}</span>
        <button type="button" className="text-button viewer-package-link" onClick={onSelectPackage}>
          <Package size={14} aria-hidden="true" />
          成果
        </button>
      </div>
      <div className="viewer-scroll">
        {selection?.type === 'package' ? (
          <PackageView
            snapshot={snapshot}
            onOpenRecord={onSelectRecord}
            onNotify={onNotify}
            onRefresh={onRefresh}
            focusRecord={selected.record}
          />
        ) : selected.record ? (
          <RecordView
            record={selected.record}
            snapshot={snapshot}
            onSelectRecord={onSelectRecord}
            onNotify={onNotify}
            onRefresh={onRefresh}
          />
        ) : selected.artifact ? (
          <ArtifactView
            artifact={selected.artifact}
            document={fullDocument ?? documentForArtifact}
            busy={busy === `parse-${selected.artifact.id}`}
            onParse={() => void parseArtifact(selected.artifact!)}
            onSelectRecord={onSelectRecord}
          />
        ) : (
          <div className="viewer-empty">
            <BookOpen size={22} aria-hidden="true" />
            <h2>挑一件事物来读</h2>
            <p>从左边书架选一篇论文，或在时间线上点开一项进展。</p>
          </div>
        )}
      </div>
    </aside>
  );
}

function ArtifactView({
  artifact,
  document,
  busy,
  onParse,
  onSelectRecord,
}: {
  artifact: Artifact;
  document?: ResearchRecord;
  busy: boolean;
  onParse: () => void;
  onSelectRecord: (id: string) => void;
}) {
  const markdown = typeof document?.body?.markdown === 'string' ? document.body.markdown : '';
  return (
    <article className="viewer-article">
      <header className="viewer-titleblock">
        <p className="viewer-kind">
          <FileText size={14} aria-hidden="true" />
          论文
        </p>
        <h1>{document ? document.title.replace(/\s*[（(]OXR 解析全文[）)]\s*$/, '') : prettyFileName(artifact.original_name)}</h1>
        <p className="viewer-meta">
          {[artifact.source, formatBytes(artifact.size), document ? '已解析全文' : '等待解析']
            .filter(Boolean)
            .join(' · ')}
        </p>
      </header>

      {markdown ? (
        <RichText
          content={markdown}
          className="viewer-prose"
          onOpenCitation={(reference) => onSelectRecord(reference.id)}
        />
      ) : (
        <div className="viewer-placeholder">
          <ScrollText size={24} aria-hidden="true" />
          <h2>这篇论文还没有可读的全文</h2>
          <p>让研究台解析 PDF，之后就能在这里读带公式的全文。</p>
          <button type="button" className="button button-primary" onClick={onParse} disabled={busy}>
            {busy ? <Loader2 size={15} className="spin" aria-hidden="true" /> : <ScrollText size={15} aria-hidden="true" />}
            {busy ? '正在提交…' : '开始解析'}
          </button>
        </div>
      )}
    </article>
  );
}

function RecordView({
  record,
  snapshot,
  onSelectRecord,
  onNotify,
  onRefresh,
}: {
  record: ResearchRecord;
  snapshot: ProjectSnapshot;
  onSelectRecord: (id: string) => void;
  onNotify: (message: string, tone?: 'ok' | 'warn') => void;
  onRefresh: () => Promise<void>;
}) {
  if (record.kind === 'prior_work') {
    return <LiteratureCard record={record} />;
  }
  if (record.kind === 'candidate_idea') {
    return <DirectionCard record={record} />;
  }
  if (record.kind === 'theory_package') {
    return <TheoryView record={record} snapshot={snapshot} onSelectRecord={onSelectRecord} />;
  }
  if (record.kind === 'simulation_result') {
    return <ResultView record={record} />;
  }
  if (record.kind === 'integrity_report') {
    return <AuditView record={record} />;
  }
  if (PACKAGE_KINDS.has(record.kind)) {
    return (
      <PackageView
        snapshot={snapshot}
        focusRecord={record}
        onOpenRecord={onSelectRecord}
        onNotify={onNotify}
        onRefresh={onRefresh}
      />
    );
  }
  return <GenericRecord record={record} onSelectRecord={onSelectRecord} />;
}

function ViewerTitle({
  kind,
  title,
  meta,
  icon,
}: {
  kind: string;
  title: string;
  meta?: string;
  icon: React.ReactNode;
}) {
  return (
    <header className="viewer-titleblock">
      <p className="viewer-kind">
        {icon}
        {kind}
      </p>
      <h1>{title}</h1>
      {meta ? <p className="viewer-meta">{meta}</p> : null}
    </header>
  );
}

function LiteratureCard({ record }: { record: ResearchRecord }) {
  const body = record.body ?? {};
  const authors = Array.isArray(body.authors) ? body.authors.join(', ') : '';
  const facts: Array<[string, string]> = [
    ['核心问题', String(body.problem ?? '')],
    ['方法取舍', String(body.method_tradeoff ?? '')],
    ['局限', String(body.limitations ?? '')],
    ['最强基线', String(body.baseline ?? '')],
    ['可借鉴', String(body.takeaway ?? '')],
  ];
  return (
    <article className="viewer-article">
      <ViewerTitle
        kind="文献卡片"
        title={String(body.title ?? record.title)}
        meta={[authors, body.year, body.journal].filter(Boolean).join(' · ')}
        icon={<BookOpen size={14} aria-hidden="true" />}
      />
      {body.summary ? <p className="viewer-lede">{String(body.summary)}</p> : null}
      <dl className="fact-list">
        {facts
          .filter(([, value]) => value)
          .map(([label, value]) => (
            <div className="fact-row" key={label}>
              <dt>{label}</dt>
              <dd>{value}</dd>
            </div>
          ))}
        {body.doi ? (
          <div className="fact-row">
            <dt>DOI</dt>
            <dd className="mono">{String(body.doi)}</dd>
          </div>
        ) : null}
      </dl>
    </article>
  );
}

function DirectionCard({ record }: { record: ResearchRecord }) {
  const idea = record.body?.idea ?? {};
  const assessment = record.body?.assessment ?? {};
  const evidence = assessment.evidence_basis ?? {};
  const list = (value: unknown): string[] =>
    Array.isArray(value) ? value.filter((item): item is string => typeof item === 'string') : [];
  return (
    <article className="viewer-article">
      <ViewerTitle
        kind="研究方向"
        title={record.title}
        meta={[assessment.recommendation_tier, idea.estimated_cycle].filter(Boolean).join(' · ')}
        icon={<ChevronRight size={14} aria-hidden="true" />}
      />
      {idea.research_question ? <p className="viewer-lede">{String(idea.research_question)}</p> : null}

      <section className="score-section" aria-labelledby="direction-scores">
        <h2 id="direction-scores">值不值得做</h2>
        <dl className="score-list">
          <div>
            <dt>新颖性</dt>
            <dd>
              <strong>{assessment.novelty_score ?? '—'}</strong>
              <span>/ 10</span>
            </dd>
            <p>{assessment.novelty_rationale || '还没有给出判断理由。'}</p>
          </div>
          <div>
            <dt>可行性</dt>
            <dd>
              <strong>{assessment.difficulty_level ?? '—'}</strong>
              <span>难度 {assessment.difficulty_score ?? '—'} / 10</span>
            </dd>
            <p>{assessment.feasibility_summary || '还没有给出可行性判断。'}</p>
          </div>
          <div>
            <dt>证据基础</dt>
            <dd>
              <strong>{list(evidence.established_evidence).length + list(evidence.reasonable_inference).length}</strong>
              <span>条支撑</span>
            </dd>
            <p>
              {list(evidence.unverified_assumptions).length
                ? `${list(evidence.unverified_assumptions).length} 个前提还需要验证。`
                : '没有列出未验证前提。'}
            </p>
          </div>
        </dl>
      </section>

      {idea.new_mechanism ? (
        <section className="view-section">
          <h2>新机制</h2>
          <p>{String(idea.new_mechanism)}</p>
        </section>
      ) : null}
      {idea.expected_contribution ? (
        <section className="view-section">
          <h2>预期贡献</h2>
          <p>{String(idea.expected_contribution)}</p>
        </section>
      ) : null}
      {idea.strongest_baseline ? (
        <section className="view-section">
          <h2>最强对照</h2>
          <p>{String(idea.strongest_baseline)}</p>
        </section>
      ) : null}

      <section className="view-section">
        <h2>证据从哪来</h2>
        <div className="evidence-columns">
          <div>
            <h3>已有证据</h3>
            {list(evidence.established_evidence).length ? (
              <ul>
                {list(evidence.established_evidence).map((item) => (
                  <li key={item}>{item}</li>
                ))}
              </ul>
            ) : (
              <p className="muted">暂未整理。</p>
            )}
          </div>
          <div>
            <h3>合理推断</h3>
            {list(evidence.reasonable_inference).length ? (
              <ul>
                {list(evidence.reasonable_inference).map((item) => (
                  <li key={item}>{item}</li>
                ))}
              </ul>
            ) : (
              <p className="muted">暂未整理。</p>
            )}
          </div>
          <div>
            <h3>待验证</h3>
            {list(evidence.unverified_assumptions).length ? (
              <ul>
                {list(evidence.unverified_assumptions).map((item) => (
                  <li key={item}>{item}</li>
                ))}
              </ul>
            ) : (
              <p className="muted">暂未列出。</p>
            )}
          </div>
        </div>
      </section>

      {idea.falsifier ? (
        <section className="view-section stop-section">
          <h2>什么情况下应该放弃</h2>
          <p>{String(idea.falsifier)}</p>
        </section>
      ) : null}
    </article>
  );
}

function TheoryView({
  record,
  snapshot,
  onSelectRecord,
}: {
  record: ResearchRecord;
  snapshot: ProjectSnapshot;
  onSelectRecord: (id: string) => void;
}) {
  const obligations = snapshot.records.filter((item) => item.kind === 'proof_obligation');
  const pending = obligations.filter((item) => proofState(item.body?.status).tone === 'warn').length;
  const markdown = typeof record.body?.markdown === 'string' ? record.body.markdown : '';
  return (
    <article className="viewer-article">
      <ViewerTitle
        kind="理论"
        title={record.title}
        meta={[record.body?.summary ? '含推导与证明状态' : '', formatWhen(record.created_at)]
          .filter(Boolean)
          .join(' · ')}
        icon={<ScrollText size={14} aria-hidden="true" />}
      />
      {pending ? (
        <div className="honest-banner">
          <TriangleAlert size={15} aria-hidden="true" />
          <span>还有 {pending} 步证明没有完成。这里如实保留“待补证”，不会把未完成的推导算作结论。</span>
        </div>
      ) : obligations.length ? (
        <div className="honest-banner is-ok">
          <Check size={15} aria-hidden="true" />
          <span>所有证明步骤都已完成。</span>
        </div>
      ) : null}
      {record.body?.summary ? <p className="viewer-lede">{record.body.summary}</p> : null}
      {markdown ? <RichText content={markdown} className="viewer-prose" /> : null}
      {obligations.length ? (
        <section className="view-section">
          <h2>证明进度</h2>
          <ul className="proof-list">
            {obligations.map((item) => {
              const state = proofState(item.body?.status);
              return (
                <li key={item.id}>
                  <button type="button" onClick={() => onSelectRecord(item.id)}>
                    <span className={`proof-state is-${state.tone}`}>{state.label}</span>
                    <span>
                      <strong>{item.title}</strong>
                      <small>{item.body?.summary || recordSummary(item)}</small>
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>
        </section>
      ) : null}
    </article>
  );
}

function ResultView({ record }: { record: ResearchRecord }) {
  const body = record.body ?? {};
  const series = Array.isArray(body.series) ? body.series : [];
  const conditions: string[] = [];
  for (const item of series) {
    if (!item || !Array.isArray(item.points)) continue;
    for (const point of item.points) {
      const label = String(point.x ?? '');
      if (!conditions.includes(label)) conditions.push(label);
    }
  }
  return (
    <article className="viewer-article">
      <ViewerTitle
        kind="仿真结果"
        title={record.title}
        meta={[body.metric, body.lower_is_better ? '数值越低越好' : '', formatWhen(record.created_at)]
          .filter(Boolean)
          .join(' · ')}
        icon={<FileCode2 size={14} aria-hidden="true" />}
      />
      {body.summary ? <p className="viewer-lede">{body.summary}</p> : null}
      {series.length ? (
        <section className="view-section">
          <h2>结果对照</h2>
          <div className="table-wrap">
            <table className="result-table">
              <caption className="sr-only">按条件对照的仿真结果</caption>
              <thead>
                <tr>
                  <th scope="col">条件</th>
                  {series.map((item: any, index: number) => (
                    <th scope="col" key={`${item.name}-${index}`}>
                      {String(item.name ?? `方法 ${index + 1}`)}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {conditions.map((condition) => (
                  <tr key={condition}>
                    <th scope="row">{condition}</th>
                    {series.map((item: any) => {
                      const point = (item.points ?? []).find((candidate: any) => String(candidate.x) === condition);
                      return (
                        <td key={`${condition}-${item.name}`}>
                          {point ? (
                            <>
                              <span className="table-number">{Number(point.mean).toFixed(1)}</span>
                              {Number.isFinite(Number(point.ci)) ? (
                                <small className="table-ci">± {Number(point.ci).toFixed(2)}</small>
                              ) : null}
                            </>
                          ) : (
                            '—'
                          )}
                        </td>
                      );
                    })}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>
      ) : (
        <p className="muted">这次结果没有附带可展开的对照数据。</p>
      )}
    </article>
  );
}

function AuditView({ record }: { record: ResearchRecord }) {
  const findings = Array.isArray(record.body?.findings) ? record.body.findings : [];
  const passed = record.body?.passed === true;
  return (
    <article className="viewer-article">
      <ViewerTitle
        kind="成果检查"
        title={record.title}
        meta={`更新于 ${formatWhen(record.created_at)}`}
        icon={<Check size={14} aria-hidden="true" />}
      />
      <div className={`honest-banner${passed ? ' is-ok' : ''}`}>
        {passed ? <Check size={15} aria-hidden="true" /> : <TriangleAlert size={15} aria-hidden="true" />}
        <span>{passed ? '检查全部通过，可以整理成果。' : '检查还有未完成项。导出会如实标注，不会假装完成。'}</span>
      </div>
      {findings.length ? (
        <ul className="finding-list">
          {findings.map((finding: any, index: number) => (
            <li key={`${finding.check}-${index}`}>
              <span className={`finding-severity is-${finding.severity || 'minor'}`}>
                {finding.severity === 'critical' ? '阻断' : finding.severity === 'major' ? '重要' : '提示'}
              </span>
              <div>
                <strong>{finding.message || finding.check}</strong>
                {finding.remediation ? <p>{finding.remediation}</p> : null}
              </div>
            </li>
          ))}
        </ul>
      ) : (
        <p className="muted">没有发现需要处理的问题。</p>
      )}
    </article>
  );
}

function GenericRecord({
  record,
  onSelectRecord,
}: {
  record: ResearchRecord;
  onSelectRecord: (id: string) => void;
}) {
  const markdown =
    typeof record.body?.markdown === 'string'
      ? record.body.markdown
      : typeof record.body?.summary === 'string'
        ? record.body.summary
        : '';
  return (
    <article className="viewer-article">
      <ViewerTitle
        kind={recordLabel(record.kind)}
        title={record.title}
        meta={`更新于 ${formatWhen(record.created_at)}`}
        icon={<FileText size={14} aria-hidden="true" />}
      />
      {markdown ? (
        <RichText
          content={markdown}
          className="viewer-prose"
          onOpenCitation={(reference) => onSelectRecord(reference.id)}
        />
      ) : (
        <p className="viewer-lede">{recordSummary(record)}</p>
      )}
      {record.body?.summary && markdown !== record.body.summary ? (
        <p className="viewer-note">{String(record.body.summary)}</p>
      ) : null}
    </article>
  );
}

function PackageView({
  snapshot,
  focusRecord,
  onOpenRecord,
  onNotify,
  onRefresh,
}: {
  snapshot: ProjectSnapshot;
  focusRecord?: ResearchRecord;
  onOpenRecord: (id: string) => void;
  onNotify: (message: string, tone?: 'ok' | 'warn') => void;
  onRefresh: () => Promise<void>;
}) {
  const [busy, setBusy] = useState<string | null>(null);
  const packages = snapshot.records
    .filter((record) => PACKAGE_KINDS.has(record.kind))
    .sort((a, b) => b.created_at.localeCompare(a.created_at));

  const openPackage = async (record: ResearchRecord) => {
    const isHtml = record.kind === 'research_package' || record.kind === 'export_report';
    setBusy(`open-${record.id}`);
    try {
      await invokeNative(isHtml ? 'open_export' : 'open_research_artifact', {
        projectId: snapshot.project.id,
        reference: { id: record.id, revision: record.revision },
      });
    } catch (reason) {
      onNotify(humanError(reason), 'warn');
    } finally {
      setBusy(null);
    }
  };

  const exportFormal = async () => {
    setBusy('export');
    try {
      const receipt = await rpc<CommandReceipt & { message?: string }>('export_project', {
        project_id: snapshot.project.id,
        destination: null,
      });
      onNotify(receipt?.message || '正在整理正式资料包。');
      await onRefresh();
    } catch (reason) {
      onNotify(humanError(reason), 'warn');
    } finally {
      setBusy(null);
    }
  };

  const exportBibtex = async () => {
    setBusy('bibtex');
    try {
      const result = await rpc<{ filename?: string }>('workflow_export', {
        project_id: snapshot.project.id,
        kind: 'bibtex',
        write_file: true,
      });
      if (result?.filename) {
        await invokeNative('open_workflow_export', {
          projectId: snapshot.project.id,
          filename: result.filename,
        });
      }
      onNotify('参考文献 BibTeX 已写好。');
    } catch (reason) {
      onNotify(humanError(reason), 'warn');
    } finally {
      setBusy(null);
    }
  };

  return (
    <article className="viewer-article">
      <ViewerTitle
        kind="成果打包"
        title={focusRecord?.title ?? '把这次研究交出去'}
        meta="正式资料包会带上证据、限制和当前完成程度"
        icon={<Package size={14} aria-hidden="true" />}
      />
      <p className="viewer-lede">
        导出的材料包括可编辑的 Markdown、离线网页、图表数据和参考文献。仿真阶段不会写成实测，
        未完成的证明也会如实标出。
      </p>

      <section className="package-actions">
        <button
          type="button"
          className="button button-primary"
          disabled={Boolean(busy)}
          onClick={() => void exportFormal()}
        >
          {busy === 'export' ? <Loader2 size={15} className="spin" aria-hidden="true" /> : <Package size={15} aria-hidden="true" />}
          导出正式资料包
        </button>
        <button type="button" className="button button-quiet" disabled={Boolean(busy)} onClick={() => void exportBibtex()}>
          {busy === 'bibtex' ? <Loader2 size={15} className="spin" aria-hidden="true" /> : <FileCode2 size={15} aria-hidden="true" />}
          导出 BibTeX
        </button>
      </section>

      <section className="view-section">
        <h2>已经整理好的</h2>
        {packages.length ? (
          <ul className="package-list">
            {packages.map((record) => (
              <li key={record.id}>
                <button type="button" onClick={() => onOpenRecord(record.id)}>
                  <span>
                    <strong>{record.title}</strong>
                    <small>
                      {recordLabel(record.kind)} · {formatWhen(record.created_at)}
                    </small>
                  </span>
                  <ChevronRight size={15} aria-hidden="true" />
                </button>
                <button
                  type="button"
                  className="text-button"
                  disabled={busy === `open-${record.id}`}
                  onClick={() => void openPackage(record)}
                >
                  {busy === `open-${record.id}` ? (
                    <Loader2 size={13} className="spin" aria-hidden="true" />
                  ) : (
                    <ArrowUpRight size={13} aria-hidden="true" />
                  )}
                  打开
                </button>
              </li>
            ))}
          </ul>
        ) : (
          <p className="muted">还没有生成资料包。上面的按钮会开始整理。</p>
        )}
      </section>
    </article>
  );
}
