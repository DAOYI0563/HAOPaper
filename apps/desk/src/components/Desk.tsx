import React, { useCallback, useEffect, useMemo, useState } from 'react';
import {
  AlertTriangle,
  ArrowLeft,
  ArrowUpRight,
  Check,
  CheckCircle2,
  ChevronRight,
  Clock3,
  Loader2,
  MessageSquare,
  Pause,
  Play,
  RefreshCw,
  Send,
  Settings,
  ShieldQuestion,
} from 'lucide-react';
import type {
  Page,
  PivotDecision,
  ProjectSnapshot,
  ResearchBranch,
  ResearchRecord,
  ResearchTask,
  Stage,
} from '../lib/types';
import { RUN_MODE_SHORT } from '../lib/types';
import {
  isDesktop,
  rpc,
  subscribeUpdates,
  type CommandReceipt,
} from '../api';
import {
  failedTasks,
  formatWhen,
  humanError,
  phaseViews,
  plainRunStatus,
  recordCategoryTone,
  recordLabel,
  recordSummary,
  runningTasks,
  selectionStillValid,
  defaultSelection,
  STAGE_LABELS,
  type ViewSelection,
} from '../model';
import { Shelf } from './Shelf';
import { Viewer } from './Viewer';
import { Wordmark } from './Wordmark';

interface DeskProps {
  projectId: string;
  onBack: () => void;
  onSettings: () => void;
  startupNotice?: string | null;
}

interface RepairQueue {
  failures: ResearchRecord[];
  source_pdfs: unknown[];
}

type Notice = { text: string; tone: 'ok' | 'warn' };

interface TimelineEvent {
  key: string;
  at: string;
  kind: 'stage' | 'record' | 'error';
  title: string;
  detail: string;
  recordId?: string;
  category?: string;
  task?: ResearchTask;
}

function pivotLabel(kind: string): string {
  const labels: Record<string, string> = {
    export_complete: '是否现在整理成果',
    export: '是否现在整理成果',
    merge: '是否合并研究路线',
    pivot: '是否调整研究方向',
    scope: '是否接受研究范围变化',
    skip_document: '有一篇论文解析不合格，要不要跳过它继续',
    provisional_direction: '辩论没有形成通过方向，先按这个暂定方向推进？',
  };
  return labels[kind] ?? '是否继续这一步';
}

function chatExcerpt(text: string): string {
  const clean = text
    .replace(/\[([^\]]+)\]\([^)]+\)/g, '$1')
    .replace(/[#>*_`]/g, ' ')
    .replace(/\$+/g, '')
    .replace(/\\[a-zA-Z]+/g, '')
    .replace(/\s+/g, ' ')
    .trim();
  return clean.length > 180 ? `${clean.slice(0, 180)}…` : clean;
}

function taskDescription(task: ResearchTask): string {
  if (task.reason) return humanError(task.reason);
  const labels: Record<string, string> = {
    parse_paper: '正在解析论文',
    literature_search: '正在检索文献',
    theory_review: '正在检查理论',
    simulation_shard: '正在跑仿真',
    chat: '正在回复',
    propose_directions: '正在整理研究方向',
  };
  return labels[task.kind] ?? '正在推进';
}

/// The stage to re-run for a stalled pilot branch. New gates record the
/// intended next stage; older revision-limit blocks stopped at execution, so
/// restart implementation to regenerate code from a repaired design.
function branchRetryStage(branch: ResearchBranch, snapshot: ProjectSnapshot): Stage {
  const gates = snapshot.records
    .filter((record) => record.kind === 'stage_gate' && record.branch_id === branch.id)
    .sort((a, b) => b.created_at.localeCompare(a.created_at));
  const gate = gates[0];
  const next = gate?.body?.next as Stage | undefined;
  if (next) return next;
  const failed = snapshot.tasks
    .filter((task) => task.branch_id === branch.id && task.status === 'FAILED')
    .sort((a, b) => b.updated_at.localeCompare(a.updated_at))[0];
  if (failed) return failed.stage;
  const stage = gate?.body?.stage as Stage | undefined;
  if (stage) {
    if (
      gate?.body?.pilot_stop === 'revision_limit' &&
      (stage === 'SIMULATION_EXECUTION' || stage === 'SIMULATION_REVIEW')
    ) {
      return 'SIMULATION_IMPLEMENTATION';
    }
    return stage;
  }
  const start = (branch.execution as { start_stage?: Stage } | null)?.start_stage;
  return start ?? 'THEORY_FORMULATION';
}

export function Desk({ projectId, onBack, onSettings, startupNotice }: DeskProps) {
  const [snapshot, setSnapshot] = useState<ProjectSnapshot | null>(null);
  const [failures, setFailures] = useState<ResearchRecord[]>([]);
  const [loading, setLoading] = useState(true);
  const [pageError, setPageError] = useState<string | null>(null);
  const [controlBusy, setControlBusy] = useState(false);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [selection, setSelection] = useState<ViewSelection>(null);
  const [gateBusy, setGateBusy] = useState<string | null>(null);
  const [chat, setChat] = useState('');
  const [sending, setSending] = useState(false);
  const [candidateChoices, setCandidateChoices] = useState<ResearchRecord[]>([]);

  const notify = useCallback((text: string, tone: 'ok' | 'warn' = 'ok') => {
    setNotice({ text, tone });
  }, []);

  useEffect(() => {
    if (!notice) return;
    const timer = window.setTimeout(() => setNotice(null), 5000);
    return () => window.clearTimeout(timer);
  }, [notice]);

  useEffect(() => {
    if (startupNotice) setNotice({ text: startupNotice, tone: 'warn' });
  }, [startupNotice]);

  const load = useCallback(
    async (initial = false) => {
      if (initial) setLoading(true);
      try {
        const [next, queue] = await Promise.all([
          rpc<ProjectSnapshot>('project', { project_id: projectId }),
          rpc<RepairQueue>('literature_repair_queue', { project_id: projectId }).catch(
            () => ({ failures: [], source_pdfs: [] }),
          ),
        ]);
        setSnapshot(next);
        setFailures(Array.isArray(queue?.failures) ? queue.failures : []);
        setPageError(null);
      } catch (reason) {
        setPageError(humanError(reason));
      } finally {
        if (initial) setLoading(false);
      }
    },
    [projectId],
  );

  useEffect(() => {
    void load(true);
  }, [load]);

  useEffect(() => {
    let active = true;
    let stop: (() => void) | null = null;
    let timer: number | null = null;
    const schedule = () => {
      if (!active) return;
      if (timer) window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        void load(false);
      }, 400);
    };
    void subscribeUpdates(schedule).then((unlisten) => {
      if (active) stop = unlisten;
      else unlisten();
    });
    if (!isDesktop()) {
      const poll = window.setInterval(() => void load(false), 3500);
      return () => {
        active = false;
        stop?.();
        window.clearInterval(poll);
        if (timer) window.clearTimeout(timer);
      };
    }
    return () => {
      active = false;
      stop?.();
      if (timer) window.clearTimeout(timer);
    };
  }, [load]);

  useEffect(() => {
    if (!snapshot) return;
    setSelection((current) =>
      current && selectionStillValid(snapshot, current) ? current : defaultSelection(snapshot),
    );
  }, [snapshot]);

  const phases = useMemo(() => phaseViews(snapshot), [snapshot]);
  const run = snapshot?.run ?? null;
  const pendingPivots = useMemo(
    () => (snapshot?.pivot_decisions ?? []).filter((decision) => decision.status === 'pending'),
    [snapshot],
  );
  const evidenceForReview = useMemo(
    () =>
      (snapshot?.records ?? [])
        .filter(
          (record) =>
            ['evidence_claim', 'prior_work_reading'].includes(record.kind) &&
            (record.applicability === 'needs_review' ||
              ['pending', 'needs_review', 'failed'].includes(String(record.body?.review_state ?? ''))),
        )
        .slice(0, 3),
    [snapshot],
  );
  const activeTasks = useMemo(() => runningTasks(snapshot), [snapshot]);
  const brokenTasks = useMemo(() => failedTasks(snapshot), [snapshot]);
  const pendingScopeProposals = useMemo(() => {
    const records = snapshot?.records ?? [];
    const decided = new Set(
      records
        .filter((record) => record.kind === 'scope_change_decision')
        .map((record) => String(record.body?.proposal_ref?.id ?? '')),
    );
    const latest = new Map<string, ResearchRecord>();
    for (const record of records) {
      if (record.kind !== 'scope_change_proposal') continue;
      const current = latest.get(record.id);
      if (!current || record.revision > current.revision) latest.set(record.id, record);
    }
    return [...latest.values()]
      .filter(
        (record) =>
          record.body?.state === 'awaiting_user_decision' && !decided.has(record.id),
      )
      .slice(0, 3);
  }, [snapshot]);
  const debateSettled = Boolean(
    snapshot &&
      !snapshot.tasks.some(
        (task) =>
          task.stage === 'MODEL_DEBATE' &&
          ['QUEUED', 'DISPATCHING', 'RUNNING'].includes(task.status),
      ),
  );
  const preSelectionStage = Boolean(
    snapshot &&
      [
        'PROJECT_INTAKE',
        'PAPER_INGESTION',
        'EVIDENCE_MAPPING',
        'RESEARCH_LANDSCAPE',
        'PROBLEM_DISCOVERY',
        'IDEA_GENERATION',
        'LITERATURE_VERIFICATION',
        'NOVELTY_REVIEW',
        'MODEL_DEBATE',
      ].includes(snapshot.run.stage),
  );
  const overrideEligible = Boolean(
    snapshot &&
      debateSettled &&
      (preSelectionStage ||
        // 暂定方向继续推进后，仍然给你换一个候选的入口。
        pendingPivots.some((decision) => decision.kind === 'provisional_direction') ||
        ['BLOCKED', 'PAUSED', 'FAILED'].includes(snapshot.run.status)),
  );
  useEffect(() => {
    if (!snapshot || !overrideEligible) {
      setCandidateChoices([]);
      return;
    }
    const revision = snapshot.project.revision;
    let active = true;
    Promise.all([
      rpc<Page<ResearchRecord>>('records', {
        project_id: projectId,
        kind: 'candidate_idea',
        query: '',
        offset: 0,
        limit: 30,
      }),
      rpc<Page<ResearchRecord>>('records', {
        project_id: projectId,
        kind: 'debate',
        query: '',
        offset: 0,
        limit: 50,
      }),
    ])
      .then(([ideas, debates]) => {
        if (!active) return;
        const latest = new Map<string, ResearchRecord>();
        for (const record of ideas.items ?? []) {
          if (record.research_revision !== revision || record.applicability !== 'current')
            continue;
          const current = latest.get(record.id);
          if (!current || record.revision > current.revision) latest.set(record.id, record);
        }
        const latestRound = Math.max(
          0,
          ...(debates.items ?? []).map((record) => record.research_revision),
        );
        const round = (debates.items ?? []).filter(
          (record) => record.research_revision === latestRound,
        );
        const survived = round.some(
          (record) =>
            record.body?.formal === true &&
            record.body?.judgment?.verdict === 'survived' &&
            record.body?.judgment?.conforms_to_user_scope === true,
        );
        setCandidateChoices(round.length && !survived ? [...latest.values()].slice(0, 3) : []);
      })
      .catch(() => {
        if (active) setCandidateChoices([]);
      });
    return () => {
      active = false;
    };
    // 只在辩论停下后按事件刷新候选，避免随轮询反复拉取。
  }, [projectId, overrideEligible, snapshot?.project.revision, snapshot?.last_event]);
  const unknownTasks = useMemo(
    () => (snapshot?.tasks ?? []).filter((task) => task.status === 'UNKNOWN').slice(0, 3),
    [snapshot],
  );
  const externalUnknownTasks = useMemo(
    () =>
      unknownTasks.filter(
        (task) =>
          task.stage === 'SIMULATION_EXECUTION' || task.kind === 'browser_action',
      ),
    [unknownTasks],
  );
  const modelUnknownTasks = useMemo(
    () =>
      unknownTasks.filter(
        (task) =>
          task.stage !== 'SIMULATION_EXECUTION' && task.kind !== 'browser_action',
      ),
    [unknownTasks],
  );
  const retryableBranches = useMemo(() => {
    if (!snapshot) return [];
    return snapshot.branches.filter((branch) => {
      if (!branch.pilot || branch.pilot.completed_at) return false;
      const tasks = snapshot.tasks.filter((task) => task.branch_id === branch.id);
      const busy = tasks.some((task) =>
        ['QUEUED', 'DISPATCHING', 'RUNNING', 'UNKNOWN', 'CANCEL_REQUESTED'].includes(
          task.status,
        ),
      );
      if (busy) return false;
      const latest = [...tasks].sort((a, b) => b.updated_at.localeCompare(a.updated_at))[0];
      return branch.status === 'blocked' || latest?.status === 'FAILED';
    });
  }, [snapshot]);

  const events = useMemo<TimelineEvent[]>(() => {
    if (!snapshot) return [];
    const latestByStage = new Map<string, ResearchTask>();
    for (const task of snapshot.tasks) {
      const current = latestByStage.get(task.stage);
      if (!current || task.updated_at > current.updated_at) latestByStage.set(task.stage, task);
    }
    const stageEvents: TimelineEvent[] = snapshot.stage_progress
      .filter((item) => ['completed', 'reused'].includes(item.status))
      .map((item) => ({
        key: `stage-${item.stage}`,
        at: latestByStage.get(item.stage)?.updated_at ?? snapshot.run.updated_at,
        kind: 'stage',
        title:
          item.status === 'reused'
            ? `${STAGE_LABELS[item.stage]}沿用之前的结果`
            : `${STAGE_LABELS[item.stage]}完成`,
        detail:
          item.status === 'reused'
            ? '之前的结果仍然有效，没有重复计算。'
            : '结果已经保存，可以继续往下走。',
      }));
    const recordEvents: TimelineEvent[] = snapshot.records.map((record) => ({
      key: `record-${record.id}-${record.revision}`,
      at: record.created_at,
      kind: 'record',
      title: record.title,
      detail: recordSummary(record),
      recordId: record.id,
      category: recordCategoryTone(record.kind),
    }));
    const errorEvents: TimelineEvent[] = snapshot.tasks
      .filter((task) => ['FAILED', 'UNKNOWN'].includes(task.status))
      .map((task) => ({
        key: `task-${task.id}`,
        at: task.updated_at,
        kind: 'error',
        title: `${STAGE_LABELS[task.stage]}卡住了`,
        detail: task.reason ? humanError(task.reason) : '这一步没有完成，可以继续后再试。',
        task,
      }));
    return [...stageEvents, ...recordEvents, ...errorEvents]
      .sort((a, b) => {
        const first = new Date(a.at).getTime();
        const second = new Date(b.at).getTime();
        return (Number.isFinite(second) ? second : 0) - (Number.isFinite(first) ? first : 0);
      })
      .slice(0, 50);
  }, [snapshot]);

  const control = async (action: 'pause' | 'resume' | 'start' | 'cancel') => {
    if (!snapshot) return;
    setControlBusy(true);
    try {
      const receipt = await rpc<CommandReceipt>('control_run', {
        project_id: projectId,
        action,
      });
      notify(receipt?.message || '研究状态已更新。');
      await load(false);
    } catch (reason) {
      notify(humanError(reason), 'warn');
    } finally {
      setControlBusy(false);
    }
  };

  const resolvePivot = async (decision: PivotDecision, approve: boolean) => {
    setGateBusy(decision.id);
    try {
      await rpc('resolve_pivot', {
        project_id: projectId,
        decision_id: decision.id,
        approve,
        reason: approve ? '研究者在研究台确认继续' : '研究者暂缓这一步',
      });
      notify(approve ? '已确认，继续往下走。' : '已暂缓，研究不会越过这一步。');
      await load(false);
    } catch (reason) {
      notify(humanError(reason), 'warn');
    } finally {
      setGateBusy(null);
    }
  };

  const resolveScope = async (record: ResearchRecord, accept: boolean) => {
    setGateBusy(record.id);
    try {
      await rpc('resolve_scope_change', {
        project_id: projectId,
        proposal: { id: record.id, revision: record.revision },
        accept,
        reason: accept
          ? '研究者在研究台接受这次研究范围调整'
          : '保持原始研究目标与边界，拒绝范围扩大，继续按当前条件推进',
      });
      notify(accept ? '已接受新的研究范围。' : '已保持原范围，继续推进。');
      await load(false);
    } catch (reason) {
      notify(humanError(reason), 'warn');
    } finally {
      setGateBusy(null);
    }
  };

  const promoteCandidate = async (record: ResearchRecord) => {
    setGateBusy(`promote-${record.id}`);
    try {
      const branch = await rpc<{ id: string }>('create_candidate_pilot', {
        project_id: projectId,
        candidate_ref: { id: record.id, revision: record.revision },
        max_revision_rounds: 3,
        max_experiment_shards: 2,
      });
      await rpc('start_branch', {
        project_id: projectId,
        branch_id: branch.id,
        stage: 'THEORY_FORMULATION',
        evidence_refs: [],
      });
      notify('已按你选的方向开一条试验路线，从理论构建继续；证据不足会原样保留。');
      await load(false);
    } catch (reason) {
      notify(humanError(reason), 'warn');
    } finally {
      setGateBusy(null);
    }
  };

  const acknowledgeUnknown = async () => {    setGateBusy('unknown');
    try {
      const receipt = await rpc<CommandReceipt>('acknowledge_research_unknown', {
        project_id: projectId,
      });
      notify(receipt?.message || '已确认在途任务，继续时会重新执行。');
      await load(false);
    } catch (reason) {
      notify(humanError(reason), 'warn');
    } finally {
      setGateBusy(null);
    }
  };

  const reconcileExternalUnknown = async (task: ResearchTask) => {
    setGateBusy(`ext-${task.id}`);
    try {
      const receipt = await rpc<CommandReceipt>('reconcile_external_unknown', {
        project_id: projectId,
        task_id: task.id,
        confirmed: true,
      });
      notify(receipt?.message || '已核对远端证据，这条外部任务回执已确认，继续时重新执行。');
      await load(false);
    } catch (reason) {
      notify(humanError(reason), 'warn');
    } finally {
      setGateBusy(null);
    }
  };

  const retryBranch = async (branch: ResearchBranch) => {
    if (!snapshot) return;
    const stage = branchRetryStage(branch, snapshot);
    setGateBusy(`retry-${branch.id}`);
    try {
      await rpc('recheck_branch', {
        project_id: projectId,
        branch_id: branch.id,
        stage,
        reason: `研究者要求重新运行卡住的这一步（${STAGE_LABELS[stage]}）；保留已有结果，从这一步继续`,
      });
      notify(`已重新排队「${STAGE_LABELS[stage]}」，已有结果会保留。`);
      await load(false);
    } catch (reason) {
      notify(humanError(reason), 'warn');
    } finally {
      setGateBusy(null);
    }
  };

  const reviewEvidence = async (record: ResearchRecord, status: 'accurate' | 'conditions_missing') => {
    setGateBusy(record.id);
    try {
      const result = await rpc<{ invalidated_count?: number }>('review_evidence', {
        project_id: projectId,
        reference: { id: record.id, revision: record.revision },
        status,
        note:
          status === 'accurate'
            ? '研究者在研究台确认这条证据可用'
            : '研究者标记：这条证据的来源或条件需要补充',
      });
      notify(
        status === 'accurate'
          ? '已确认这条证据。'
          : `已标记需要补充${
              result?.invalidated_count ? `，${result.invalidated_count} 条下游结论会重新检查` : ''
            }。`,
      );
      await load(false);
    } catch (reason) {
      notify(humanError(reason), 'warn');
    } finally {
      setGateBusy(null);
    }
  };

  const send = async () => {
    if (!chat.trim() || !snapshot || sending) return;
    setSending(true);
    const content = chat.trim();
    try {
      await rpc<CommandReceipt>('send_message', {
        project_id: projectId,
        content,
        stage: snapshot.run.stage,
        attachments: [],
      });
      setChat('');
      await load(false);
    } catch (reason) {
      notify(humanError(reason), 'warn');
    } finally {
      setSending(false);
    }
  };

  const openRecord = (id: string) => setSelection({ type: 'record', id });
  const openPackage = () => setSelection({ type: 'package' });

  const selectedKey = useMemo(() => {
    if (!selection) return null;
    if (selection.type === 'artifact') return `artifact-${selection.id}`;
    if (selection.type === 'record') {
      const record = snapshot?.records.find((item) => item.id === selection.id);
      if (!record) return null;
      if (record.kind === 'prior_work') return `work-${record.id}`;
      return `document-${record.id}`;
    }
    return null;
  }, [selection, snapshot]);

  if (loading && !snapshot) {
    return (
      <div className="desk-shell">
        <DeskTopbar onBack={onBack} onSettings={onSettings} />
        <div className="desk-loading">
          <Loader2 size={22} className="spin" aria-hidden="true" />
          <p>正在打开研究台…</p>
        </div>
      </div>
    );
  }

  if (!snapshot) {
    return (
      <div className="desk-shell">
        <DeskTopbar onBack={onBack} onSettings={onSettings} />
        <div className="desk-error">
          <AlertTriangle size={23} aria-hidden="true" />
          <h1>没有打开这项研究</h1>
          <p>{pageError || '请返回研究档案，再试一次。'}</p>
          <div className="desk-error-actions">
            <button type="button" className="button button-primary" onClick={() => void load(true)}>
              <RefreshCw size={15} aria-hidden="true" />
              再试一次
            </button>
            <button type="button" className="button button-quiet" onClick={onBack}>
              返回档案
            </button>
          </div>
        </div>
      </div>
    );
  }

  const currentPhase = phases.find((phase) => phase.stages.includes(snapshot.run.stage)) ?? phases[0];
  const canResume = ['PAUSED', 'BLOCKED', 'FAILED'].includes(snapshot.run.status);
  const canPause = ['RUNNING', 'QUEUED'].includes(snapshot.run.status);

  return (
    <div className="desk-shell">
      <DeskTopbar onBack={onBack} onSettings={onSettings} />
      <header className="project-bar">
        <div className="project-ident">
          <h1>{snapshot.project.title}</h1>
          <p>
            <span className={`status-dot ${snapshot.run.status === 'RUNNING' ? 'is-live' : ''}`} aria-hidden="true" />
            {currentPhase.label} · {STAGE_LABELS[snapshot.run.stage]} · {plainRunStatus(snapshot.run)}
            <span className="run-mode-badge">{RUN_MODE_SHORT[snapshot.project.run_mode ?? 'fast']}</span>
            {snapshot.run.iteration_count > 1 ? ` · 第 ${snapshot.run.iteration_count} 轮` : ''}
          </p>
        </div>
        <div className="project-actions">
          {canPause ? (
            <button
              type="button"
              className="button button-quiet"
              disabled={controlBusy}
              onClick={() => void control('pause')}
            >
              {controlBusy ? <Loader2 size={15} className="spin" aria-hidden="true" /> : <Pause size={15} aria-hidden="true" />}
              暂停
            </button>
          ) : canResume ? (
            <button
              type="button"
              className="button button-primary"
              disabled={controlBusy}
              onClick={() => void control('resume')}
            >
              {controlBusy ? <Loader2 size={15} className="spin" aria-hidden="true" /> : <Play size={15} aria-hidden="true" />}
              继续研究
            </button>
          ) : (
            <span className="quiet-state">{plainRunStatus(snapshot.run)}</span>
          )}
          <button type="button" className="button button-quiet" onClick={openPackage}>
            <ArrowUpRight size={15} aria-hidden="true" />
            成果
          </button>
        </div>
      </header>

      <nav className="phase-rail" aria-label="研究进度">
        <ol>
          {phases.map((phase, index) => {
            const isCurrent = phase.id === currentPhase.id;
            return (
              <li
                key={phase.id}
                className={`phase-step is-${phase.state}${isCurrent ? ' is-current' : ''}`}
                aria-current={isCurrent ? 'step' : undefined}
              >
                <span className="phase-marker" aria-hidden="true">
                  {phase.state === 'done' ? <Check size={12} /> : <span>{index + 1}</span>}
                </span>
                <span className="phase-text">
                  <span className="phase-label">{phase.label}</span>
                  <span className="phase-count">
                    {phase.completed}/{phase.total}
                    {isCurrent ? ' · 进行中' : ''}
                  </span>
                </span>
              </li>
            );
          })}
        </ol>
      </nav>

      {pageError ? (
        <div className="desk-inline-error" role="alert">
          <AlertTriangle size={15} aria-hidden="true" />
          <span>{pageError}</span>
          <button type="button" className="text-button" onClick={() => void load(false)}>
            重新读取
          </button>
        </div>
      ) : null}

      <main className="desk-grid">
        <Shelf
          projectId={projectId}
          snapshot={snapshot}
          failures={failures}
          selectedKey={selectedKey}
          onSelect={(item) => {
            if (item.artifact) setSelection({ type: 'artifact', id: item.artifact.id });
            else if (item.record) setSelection({ type: 'record', id: item.record.id });
            else if (item.document) setSelection({ type: 'record', id: item.document.id });
          }}
          onRefresh={() => load(false)}
          onNotify={notify}
        />

        <section className="timeline-pane" aria-label="研究进展">
          <div className="timeline-head">
            <div>
              <h2>研究进展</h2>
              <p>{snapshot.run.status === 'RUNNING' ? '研究台正在推进，你可以随时插话。' : '按时间倒序，最近发生的事情在最上面。'}</p>
            </div>
            <span className="timeline-count">{events.length} 条</span>
          </div>

          <div className="timeline-scroll">
            {pendingPivots.length || evidenceForReview.length || pendingScopeProposals.length || unknownTasks.length || candidateChoices.length || retryableBranches.length ? (
              <section className="decision-stack" aria-label="需要你决定">
                <div className="decision-heading">
                  <ShieldQuestion size={16} aria-hidden="true" />
                  <span>需要你决定</span>
                </div>
                {retryableBranches.map((branch) => {
                  const stage = branchRetryStage(branch, snapshot);
                  const pilot = branch.pilot!;
                  return (
                    <article className="decision-card" key={branch.id}>
                      <div className="decision-copy">
                        <p className="decision-kind">这条试验路线卡住了</p>
                        <p>{branch.title}</p>
                        <span className="decision-sub">
                          修订已用 {pilot.revision_rounds}/{pilot.max_revision_rounds} 轮
                          {pilot.code_revision_rounds
                            ? `，代码修订 ${pilot.code_revision_rounds}/${pilot.max_revision_rounds} 轮`
                            : ''}
                          。可以只重跑「{STAGE_LABELS[stage]}」，已有结果会保留。
                        </span>
                      </div>
                      <div className="decision-actions">
                        <button
                          type="button"
                          className="button button-primary button-small"
                          disabled={gateBusy === `retry-${branch.id}`}
                          onClick={() => void retryBranch(branch)}
                        >
                          {gateBusy === `retry-${branch.id}` ? (
                            <Loader2 size={14} className="spin" aria-hidden="true" />
                          ) : (
                            <Play size={14} aria-hidden="true" />
                          )}
                          重新运行这一步
                        </button>
                      </div>
                    </article>
                  );
                })}
                {pendingPivots.map((decision) => (
                  <article className="decision-card" key={decision.id}>
                    <div className="decision-copy">
                      <p className="decision-kind">{pivotLabel(decision.kind)}</p>
                      <p>{decision.reason}</p>
                    </div>
                    <div className="decision-actions">
                      <button
                        type="button"
                        className="button button-quiet button-small"
                        disabled={gateBusy === decision.id}
                        onClick={() => void resolvePivot(decision, false)}
                      >
                        暂缓
                      </button>
                      <button
                        type="button"
                        className="button button-primary button-small"
                        disabled={gateBusy === decision.id}
                        onClick={() => void resolvePivot(decision, true)}
                      >
                        {gateBusy === decision.id ? (
                          <Loader2 size={14} className="spin" aria-hidden="true" />
                        ) : (
                          <Check size={14} aria-hidden="true" />
                        )}
                        同意继续
                      </button>
                    </div>
                  </article>
                ))}
                {evidenceForReview.map((record) => (
                  <article className="decision-card" key={record.id}>
                    <div className="decision-copy">
                      <p className="decision-kind">这条证据能不能用</p>
                      <p>{record.title}</p>
                      <span className="decision-sub">{recordSummary(record)}</span>
                    </div>
                    <div className="decision-actions">
                      <button
                        type="button"
                        className="button button-quiet button-small"
                        disabled={gateBusy === record.id}
                        onClick={() => void reviewEvidence(record, 'conditions_missing')}
                      >
                        有问题
                      </button>
                      <button
                        type="button"
                        className="button button-primary button-small"
                        disabled={gateBusy === record.id}
                        onClick={() => void reviewEvidence(record, 'accurate')}
                      >
                        确认可用
                      </button>
                    </div>
                  </article>
                ))}
                {externalUnknownTasks.map((task) => (
                  <article className="decision-card" key={`ext-${task.id}`}>
                    <div className="decision-copy">
                      <p className="decision-kind">远端任务回执未取得，要不要核对</p>
                      <p>
                        {STAGE_LABELS[task.stage]}这一步在远端执行时，应用退出没有拿到终态回执。
                      </p>
                      <span className="decision-sub">
                        远端证据需要你亲自核对（仿真作业、浏览器动作等）。确认无恢复结果后点下面按钮，这条外部任务会标记为已核对，继续时重新执行这一步；不确认则保持阻塞。
                      </span>
                    </div>
                    <div className="decision-actions">
                      <button
                        type="button"
                        className="button button-primary button-small"
                        disabled={gateBusy === `ext-${task.id}`}
                        onClick={() => void reconcileExternalUnknown(task)}
                      >
                        {gateBusy === `ext-${task.id}` ? (
                          <Loader2 size={14} className="spin" aria-hidden="true" />
                        ) : (
                          <Check size={14} aria-hidden="true" />
                        )}
                        核对回执并继续
                      </button>
                    </div>
                  </article>
                ))}
                {modelUnknownTasks.map((task) => (
                  <article className="decision-card" key={`unknown-${task.id}`}>
                    <div className="decision-copy">
                      <p className="decision-kind">上一步结果未知，要不要继续</p>
                      <p>{STAGE_LABELS[task.stage]}这一步上次退出时没有拿到回执。</p>
                      <span className="decision-sub">
                        {task.reason ? humanError(task.reason) : '继续时会重新执行这一步。'}
                      </span>
                    </div>
                    <div className="decision-actions">
                      <button
                        type="button"
                        className="button button-primary button-small"
                        disabled={gateBusy === 'unknown'}
                        onClick={() => void acknowledgeUnknown()}
                      >
                        {gateBusy === 'unknown' ? (
                          <Loader2 size={14} className="spin" aria-hidden="true" />
                        ) : (
                          <Check size={14} aria-hidden="true" />
                        )}
                        确认并继续
                      </button>
                    </div>
                  </article>
                ))}
                {pendingScopeProposals.map((record) => (
                  <article className="decision-card" key={record.id}>
                    <div className="decision-copy">
                      <p className="decision-kind">研究范围有变化，要不要接受</p>
                      <p>{record.title}</p>
                      <span className="decision-sub">
                        {String(record.body?.reason ?? '研究过程发现需要调整范围。').slice(0, 200)}
                      </span>
                    </div>
                    <div className="decision-actions">
                      <button
                        type="button"
                        className="button button-quiet button-small"
                        disabled={gateBusy === record.id}
                        onClick={() => void resolveScope(record, false)}
                      >
                        保持原范围
                      </button>
                      {/* 接受新范围需要先修订研究条件；提案未携带具体新目标时不能接受。 */}
                      {typeof record.body?.proposed_brief === 'string' ? (
                        <button
                          type="button"
                          className="button button-primary button-small"
                          disabled={gateBusy === record.id}
                          onClick={() => void resolveScope(record, true)}
                        >
                          {gateBusy === record.id ? (
                            <Loader2 size={14} className="spin" aria-hidden="true" />
                          ) : (
                            <Check size={14} aria-hidden="true" />
                          )}
                          接受新范围
                        </button>
                      ) : null}
                    </div>
                  </article>
                ))}
                {candidateChoices.map((record) => (
                  <article className="decision-card" key={`promote-${record.id}`}>
                    <div className="decision-copy">
                      <p className="decision-kind">辩论没有形成可行方向，仍然按这个方向推进？</p>
                      <p>{record.title}</p>
                      <span className="decision-sub">
                        会记作你的选择，从理论构建继续做；辩论里的「证据不足」保持原样。
                      </span>
                    </div>
                    <div className="decision-actions">
                      <button
                        type="button"
                        className="button button-primary button-small"
                        disabled={gateBusy === `promote-${record.id}`}
                        onClick={() => void promoteCandidate(record)}
                      >
                        {gateBusy === `promote-${record.id}` ? (
                          <Loader2 size={14} className="spin" aria-hidden="true" />
                        ) : (
                          <Play size={14} aria-hidden="true" />
                        )}
                        仍然按这个方向推进
                      </button>
                    </div>
                  </article>
                ))}
              </section>
            ) : null}

            {activeTasks.length ? (
              <div className="live-strip" role="status">
                <Loader2 size={15} className="spin" aria-hidden="true" />
                <span>{taskDescription(activeTasks[0])}</span>
                {activeTasks.length > 1 ? <small>另有 {activeTasks.length - 1} 项在排队</small> : null}
              </div>
            ) : null}

            <ol className="timeline-list">
              {events.map((event) =>
                event.kind === 'record' && event.recordId ? (
                  <li key={event.key} className="timeline-item is-record">
                    <span className={`timeline-dot is-${event.category ?? 'neutral'}`} aria-hidden="true" />
                    <button
                      type="button"
                      className={`timeline-row${selection?.type === 'record' && selection.id === event.recordId ? ' is-selected' : ''}`}
                      onClick={() => openRecord(event.recordId!)}
                    >
                      <span className="timeline-time">{formatWhen(event.at)}</span>
                      <span className="timeline-copy">
                        <span className="timeline-meta">{recordLabel(snapshot.records.find((item) => item.id === event.recordId)?.kind ?? '')}</span>
                        <strong>{event.title}</strong>
                        {event.detail ? <small>{event.detail}</small> : null}
                      </span>
                      <ChevronRight size={16} className="timeline-arrow" aria-hidden="true" />
                    </button>
                  </li>
                ) : event.kind === 'error' ? (
                  <li key={event.key} className="timeline-item is-error">
                    <span className="timeline-dot is-error" aria-hidden="true" />
                    <div className="timeline-error">
                      <span className="timeline-time">{formatWhen(event.at)}</span>
                      <strong>{event.title}</strong>
                      <p>{event.detail}</p>
                      {/模型|设置/.test(String(event.task?.reason ?? '')) ? (
                        <button type="button" className="text-button" onClick={onSettings}>
                          <Settings size={13} aria-hidden="true" />
                          去设置模型
                        </button>
                      ) : canResume ? (
                        <button
                          type="button"
                          className="text-button"
                          disabled={controlBusy}
                          onClick={() => void control('resume')}
                        >
                          <Play size={13} aria-hidden="true" />
                          继续研究
                        </button>
                      ) : null}
                    </div>
                  </li>
                ) : (
                  <li key={event.key} className="timeline-item is-stage">
                    <span className="timeline-dot" aria-hidden="true">
                      <CheckCircle2 size={11} />
                    </span>
                    <div className="timeline-stage">
                      <span className="timeline-time">{formatWhen(event.at)}</span>
                      <span>{event.title}</span>
                    </div>
                  </li>
                ),
              )}
            </ol>

            {!events.length ? (
              <div className="timeline-empty">
                <Clock3 size={19} aria-hidden="true" />
                <p>还没有进展。开始研究后，阅读、方向、理论和仿真记录会依次出现在这里。</p>
              </div>
            ) : null}
          </div>

          <div className="assistant-dock">
            <div className="assistant-head">
              <span>
                <MessageSquare size={14} aria-hidden="true" />
                研究助手
              </span>
              <span className="assistant-hint">{snapshot.run.status === 'RUNNING' ? '可随时插话' : '会先保存问题'}</span>
            </div>
            {snapshot.messages.length ? (
              <div className="assistant-messages">
                {snapshot.messages.slice(-2).map((message) => (
                  <div
                    key={message.id}
                    className={`assistant-message is-${message.role === 'assistant' ? 'assistant' : 'user'}`}
                  >
                    <span>{message.role === 'assistant' ? '研究台' : '你'}</span>
                    <p>{chatExcerpt(message.content)}</p>
                  </div>
                ))}
              </div>
            ) : (
              <p className="assistant-empty">可以问它当前进展、某项证据是否可靠，或让它继续推进。</p>
            )}
            <form
              className="assistant-form"
              onSubmit={(event) => {
                event.preventDefault();
                void send();
              }}
            >
              <label className="sr-only" htmlFor="assistant-input">
                和研究助手说话
              </label>
              <textarea
                id="assistant-input"
                rows={1}
                value={chat}
                onChange={(event) => setChat(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === 'Enter' && !event.shiftKey) {
                    event.preventDefault();
                    void send();
                  }
                }}
                placeholder="问进展、查证据，或让研究台接着做…"
              />
              <button
                type="submit"
                className="button button-primary send-button"
                disabled={sending || !chat.trim()}
                aria-label="发送消息"
              >
                {sending ? <Loader2 size={15} className="spin" aria-hidden="true" /> : <Send size={15} aria-hidden="true" />}
                <span>发送</span>
              </button>
            </form>
          </div>
        </section>

        <Viewer
          snapshot={snapshot}
          selection={selection}
          onSelectRecord={openRecord}
          onSelectPackage={openPackage}
          onRefresh={() => load(false)}
          onNotify={notify}
        />
      </main>

      {notice ? (
        <div className={`toast is-${notice.tone}`} role="status">
          {notice.tone === 'warn' ? <AlertTriangle size={15} aria-hidden="true" /> : <Check size={15} aria-hidden="true" />}
          <span>{notice.text}</span>
          <button type="button" aria-label="关闭提示" onClick={() => setNotice(null)}>
            ×
          </button>
        </div>
      ) : null}
    </div>
  );
}

function DeskTopbar({ onBack, onSettings }: { onBack: () => void; onSettings: () => void }) {
  return (
    <header className="plain-topbar desk-topbar">
      <div className="topbar-actions topbar-actions-left">
        <button type="button" className="text-button back-button" onClick={onBack}>
          <ArrowLeft size={15} aria-hidden="true" />
          研究档案
        </button>
        <span className="topbar-divider" aria-hidden="true" />
        <Wordmark subtle />
      </div>
      <div className="topbar-actions">
        <span className="topbar-note">本地工作区</span>
        <button type="button" className="icon-button" onClick={onSettings} aria-label="打开设置">
          <Settings size={17} aria-hidden="true" />
        </button>
      </div>
    </header>
  );
}
