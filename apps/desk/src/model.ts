import type {
  Artifact,
  ProjectSnapshot,
  ResearchRecord,
  ResearchRun,
  ResearchTask,
  Stage,
  WorkspaceSnapshot,
} from './lib/types';
import {
  RUN_STATUS_LABELS,
  STAGE_LABELS,
  STAGE_PROGRESS_LABELS,
} from './lib/types';

export { RUN_STATUS_LABELS, STAGE_LABELS, STAGE_PROGRESS_LABELS };

export interface PhaseDef {
  id: string;
  label: string;
  note: string;
  stages: Stage[];
}

/** The whole research lifecycle, in the five beats a researcher actually thinks in. */
export const PHASES: PhaseDef[] = [
  {
    id: 'read',
    label: '读文献',
    note: '把材料读懂，收拢证据',
    stages: ['PROJECT_INTAKE', 'PAPER_INGESTION', 'EVIDENCE_MAPPING', 'RESEARCH_LANDSCAPE'],
  },
  {
    id: 'find',
    label: '找方向',
    note: '找问题，比较方向，定下主线',
    stages: [
      'PROBLEM_DISCOVERY',
      'IDEA_GENERATION',
      'LITERATURE_VERIFICATION',
      'NOVELTY_REVIEW',
      'MODEL_DEBATE',
      'IDEA_SELECTION',
    ],
  },
  {
    id: 'reason',
    label: '推理论',
    note: '把想法写成可检验的理论',
    stages: ['THEORY_FORMULATION', 'THEORY_VERIFICATION', 'EXPERIMENT_DESIGN'],
  },
  {
    id: 'run',
    label: '跑仿真',
    note: '实现、运行、复核、迭代',
    stages: [
      'SIMULATION_DESIGN',
      'SIMULATION_IMPLEMENTATION',
      'SIMULATION_EXECUTION',
      'SIMULATION_REVIEW',
      'RESEARCH_ITERATION',
    ],
  },
  {
    id: 'pack',
    label: '打包成果',
    note: '完整检查，整理可交付材料',
    stages: ['FINAL_VALIDATION', 'RESEARCH_PACKAGE', 'CLOSED'],
  },
];

export type PhaseState = 'done' | 'active' | 'todo';

export interface PhaseView extends PhaseDef {
  state: PhaseState;
  completed: number;
  total: number;
}

export function phaseIndexForStage(stage?: Stage | null): number {
  if (!stage) return 0;
  const found = PHASES.findIndex((phase) => phase.stages.includes(stage));
  return found < 0 ? 0 : found;
}

export function phaseViews(snapshot: ProjectSnapshot | null): PhaseView[] {
  if (!snapshot) {
    return PHASES.map((phase) => ({
      ...phase,
      state: 'todo',
      completed: 0,
      total: phase.stages.length,
    }));
  }
  const progress = new Map(snapshot.stage_progress.map((item) => [item.stage, item.status]));
  const current = phaseIndexForStage(snapshot.run.stage);
  return PHASES.map((phase, index) => {
    const completed = phase.stages.filter((stage) =>
      ['completed', 'reused'].includes(progress.get(stage) ?? ''),
    ).length;
    const started = phase.stages.some((stage) =>
      ['running', 'queued', 'paused', 'blocked', 'failed', 'awaiting_review', 'cancel_requested'].includes(
        progress.get(stage) ?? '',
      ),
    );
    const state: PhaseState =
      completed === phase.stages.length
        ? 'done'
        : index === current || started
          ? 'active'
          : 'todo';
    return { ...phase, state, completed, total: phase.stages.length };
  });
}

export function plainRunStatus(run?: ResearchRun | null): string {
  if (!run) return '尚未开始';
  return RUN_STATUS_LABELS[run.status] ?? '状态未知';
}

export function projectPhaseLabel(run?: ResearchRun | null): string {
  if (!run) return '准备中';
  if (run.status === 'CLOSED') return '已完成';
  return PHASES[phaseIndexForStage(run.stage)]?.label ?? '准备中';
}

export function activeRun(workspace: WorkspaceSnapshot | null, projectId: string): ResearchRun | null {
  if (!workspace) return null;
  return workspace.runs.find((run) => run.project_id === projectId) ?? null;
}

export function formatWhen(iso?: string | null): string {
  if (!iso) return '';
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return '';
  const now = new Date();
  const hhmm = new Intl.DateTimeFormat('zh-CN', {
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  }).format(date);
  if (date.toDateString() === now.toDateString()) return `今天 ${hhmm}`;
  return `${date.getMonth() + 1}月${date.getDate()}日 ${hhmm}`;
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '';
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function fileStem(name: string): string {
  return name.replace(/\.(pdf|md|markdown)$/i, '');
}

export function prettyFileName(name: string): string {
  return fileStem(name).replace(/_+/g, ' ').replace(/\s+/g, ' ').trim();
}

const RECORD_LABELS: Record<string, string> = {
  prior_work: '文献',
  prior_work_reading: '全文核查',
  canonical_document: '论文全文',
  reading_note: '阅读笔记',
  evidence_claim: '证据',
  evidence_chunk: '证据片段',
  evidence_review: '证据核查',
  research_limitation: '待解问题',
  candidate_idea: '研究方向',
  theory_package: '理论',
  proof_obligation: '证明步骤',
  simulation_result: '仿真结果',
  integrity_report: '成果检查',
  research_package: '研究资料包',
  research_artifact: '研究材料',
  export_report: '成果报告',
  paper_draft: '论文草稿',
  stage_gate: '阶段记录',
  bottleneck: '瓶颈',
};

export function recordLabel(kind: string): string {
  return RECORD_LABELS[kind] ?? '研究记录';
}

export function recordSummary(record: ResearchRecord): string {
  const body = record.body ?? {};
  const candidates = [
    body.summary,
    body.takeaway,
    body.abstract_text,
    body.note,
    body.bottleneck,
    body.statement,
    body.markdown,
    body.idea?.research_question,
    body.idea?.new_mechanism,
    body.finding,
    body.message,
  ];
  const text = candidates.find((value) => typeof value === 'string' && value.trim());
  if (typeof text === 'string') {
    return text
      .replace(/```[\s\S]*?```/g, ' ')
      .replace(/[#>*_`$]/g, ' ')
      .replace(/\s+/g, ' ')
      .trim()
      .slice(0, 150);
  }
  if (record.kind === 'integrity_report') {
    return body.passed === true ? '检查通过，可以整理成果。' : '还有几件事需要补齐。';
  }
  if (record.kind === 'proof_obligation') {
    return body.status === 'proved' ? '这一步已经证明。' : '这一步还没有证明完。';
  }
  return '已保存到研究档案。';
}

export function proofState(status: unknown): { label: string; tone: 'ok' | 'warn' | 'muted' } {
  const value = String(status ?? '').toLowerCase();
  if (['proved', 'complete', 'completed', 'passed'].includes(value)) {
    return { label: '已证明', tone: 'ok' };
  }
  if (['proof_pending', 'pending', 'open'].includes(value)) {
    return { label: '待补证', tone: 'warn' };
  }
  if (['failed', 'rejected'].includes(value)) {
    return { label: '未通过', tone: 'warn' };
  }
  return { label: value ? '已记录' : '未标注', tone: 'muted' };
}

export type ViewSelection =
  | { type: 'record'; id: string }
  | { type: 'artifact'; id: string }
  | { type: 'package' }
  | null;

export function defaultSelection(snapshot: ProjectSnapshot | null): ViewSelection {
  if (!snapshot) return null;
  for (const kind of [
    'research_package',
    'simulation_result',
    'theory_package',
    'candidate_idea',
    'integrity_report',
    'canonical_document',
    'prior_work',
  ]) {
    const record = snapshot.records
      .filter((item) => item.kind === kind)
      .sort((a, b) => b.created_at.localeCompare(a.created_at))[0];
    if (record) return { type: 'record', id: record.id };
  }
  const artifact = snapshot.artifacts.find((item) => item.kind === 'source_pdf');
  if (artifact) return { type: 'artifact', id: artifact.id };
  return { type: 'package' };
}

export function selectionStillValid(
  snapshot: ProjectSnapshot,
  selection: ViewSelection,
): boolean {
  if (!selection) return false;
  if (selection.type === 'package') return true;
  if (selection.type === 'artifact') {
    return snapshot.artifacts.some((artifact) => artifact.id === selection.id);
  }
  return snapshot.records.some((record) => record.id === selection.id);
}

export interface PaperItem {
  key: string;
  title: string;
  subtitle: string;
  artifact?: Artifact;
  record?: ResearchRecord;
  document?: ResearchRecord;
  status: 'parsed' | 'pending' | 'parsing' | 'failed' | 'note';
  statusLabel: string;
  at: string;
}

export function papersFor(snapshot: ProjectSnapshot | null): PaperItem[] {
  if (!snapshot) return [];
  const documents = snapshot.records.filter((record) => record.kind === 'canonical_document');
  const sourceRecords = snapshot.records.filter((record) => record.kind === 'source_paper');
  const works = snapshot.records
    .filter((record) => record.kind === 'prior_work')
    .sort((a, b) => b.created_at.localeCompare(a.created_at));
  const pdfs: PaperItem[] = snapshot.artifacts
    .filter((artifact) => artifact.kind === 'source_pdf')
    .map((artifact) => {
      const document = documents.find(
        (record) =>
          record.body?.source_pdf === artifact.id ||
          record.body?.source_pdf_id === artifact.id ||
          record.body?.artifact_id === artifact.id,
      );
      const source = sourceRecords.find((record) => record.body?.artifact_id === artifact.id);
      const parse = String(source?.body?.parse_state ?? '').toLowerCase();
      const failed = parse === 'failed' || parse === 'error';
      const parsing = ['parsing', 'running', 'queued', 'pending'].includes(parse) && !document;
      const status: PaperItem['status'] = document
        ? 'parsed'
        : failed
          ? 'failed'
          : parsing
            ? 'parsing'
            : 'pending';
      const statusLabel = document
        ? '已解析'
        : parse === 'pending'
          ? '等待解析'
          : failed
            ? '解析失败'
            : parsing
              ? '正在解析'
              : '未解析';
      return {
        key: `artifact-${artifact.id}`,
        title: prettyFileName(artifact.original_name),
        subtitle: [artifact.source, formatBytes(artifact.size)].filter(Boolean).join(' · '),
        artifact,
        document,
        status,
        statusLabel,
        at: artifact.created_at,
      };
    })
    .sort((a, b) => b.at.localeCompare(a.at));
  const pdfIds = new Set(pdfs.map((paper) => paper.artifact?.id));
  const orphanDocs: PaperItem[] = documents
    .filter((document) => !pdfIds.has(String(document.body?.source_pdf ?? document.body?.source_pdf_id ?? '')))
    .map((document) => ({
      key: `document-${document.id}`,
      title: document.title.replace(/\s*[（(]OXR 解析全文[）)]\s*$/, ''),
      subtitle: '论文全文',
      document,
      status: 'parsed',
      statusLabel: '已解析',
      at: document.created_at,
    }));
  const workItems: PaperItem[] = works.map((record) => ({
    key: `work-${record.id}`,
    title: String(record.body?.title ?? record.title),
    subtitle: [record.body?.journal, record.body?.year].filter(Boolean).join(' · '),
    record,
    status: 'note',
    statusLabel: '文献卡片',
    at: record.created_at,
  }));
  return [...pdfs, ...orphanDocs, ...workItems];
}

export function runningTasks(snapshot: ProjectSnapshot | null): ResearchTask[] {
  if (!snapshot) return [];
  return snapshot.tasks.filter((task) => ['RUNNING', 'DISPATCHING', 'QUEUED'].includes(task.status));
}

export function failedTasks(snapshot: ProjectSnapshot | null): ResearchTask[] {
  if (!snapshot) return [];
  return snapshot.tasks.filter((task) => ['FAILED', 'UNKNOWN'].includes(task.status));
}

export function humanError(error: unknown): string {
  const raw =
    error instanceof Error
      ? error.message
      : typeof error === 'string'
        ? error
        : String((error as any)?.message ?? error ?? '');
  if (/请先在设置.*模型配置|尚未配置.*模型|model_not_configured/i.test(raw)) {
    return '还没有可用的模型。打开右上角设置，连上模型后就能继续。';
  }
  if (/论文解析|OXR|MinerU|pdf/i.test(raw) && /失败|error/i.test(raw)) {
    return '论文解析没有完成。可以检查解析服务，或重试这篇论文。';
  }
  if (/not found|不存在/i.test(raw)) return '没有找到这项内容，它可能已经被更新。';
  if (/网络|timeout|timed out|连接|connection/i.test(raw)) {
    return '连接没有成功。检查网络或服务地址后再试一次。';
  }
  return raw.trim() || '这次操作没有完成，请再试一次。';
}

export function recordCategoryTone(kind: string): string {
  if (['candidate_idea', 'theory_package', 'simulation_result'].includes(kind)) return 'research';
  if (['integrity_report', 'research_package', 'research_artifact', 'export_report'].includes(kind)) {
    return 'archive';
  }
  if (['prior_work', 'canonical_document', 'reading_note', 'evidence_claim'].includes(kind)) {
    return 'paper';
  }
  return 'neutral';
}
