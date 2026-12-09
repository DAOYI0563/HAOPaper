export const CONTRACT_VERSION = 1;

export type StudioId =
  | 'overview'
  | 'literature'
  | 'ideation'
  | 'lab'
  | 'evidence'
  | 'settings';

export type Stage =
  | 'PROJECT_INTAKE'
  | 'PAPER_INGESTION'
  | 'EVIDENCE_MAPPING'
  | 'RESEARCH_LANDSCAPE'
  | 'PROBLEM_DISCOVERY'
  | 'IDEA_GENERATION'
  | 'LITERATURE_VERIFICATION'
  | 'NOVELTY_REVIEW'
  | 'MODEL_DEBATE'
  | 'IDEA_SELECTION'
  | 'THEORY_FORMULATION'
  | 'THEORY_VERIFICATION'
  | 'EXPERIMENT_DESIGN'
  | 'SIMULATION_DESIGN'
  | 'SIMULATION_IMPLEMENTATION'
  | 'SIMULATION_EXECUTION'
  | 'SIMULATION_REVIEW'
  | 'RESEARCH_ITERATION'
  | 'HARDWARE_MAPPING'
  | 'HARDWARE_PLAN'
  | 'HARDWARE_DRY_RUN'
  | 'HARDWARE_EXECUTION'
  | 'HARDWARE_REVIEW'
  | 'FINAL_VALIDATION'
  | 'RESEARCH_PACKAGE'
  | 'CLOSED';

export const SIMULATION_STAGES: Stage[] = [
  'PROJECT_INTAKE',
  'PAPER_INGESTION',
  'EVIDENCE_MAPPING',
  'RESEARCH_LANDSCAPE',
  'PROBLEM_DISCOVERY',
  'IDEA_GENERATION',
  'LITERATURE_VERIFICATION',
  'NOVELTY_REVIEW',
  'MODEL_DEBATE',
  'IDEA_SELECTION',
  'THEORY_FORMULATION',
  'THEORY_VERIFICATION',
  'EXPERIMENT_DESIGN',
  'SIMULATION_DESIGN',
  'SIMULATION_IMPLEMENTATION',
  'SIMULATION_EXECUTION',
  'SIMULATION_REVIEW',
  'RESEARCH_ITERATION',
  'FINAL_VALIDATION',
  'RESEARCH_PACKAGE',
  'CLOSED',
];

export const STAGE_LABELS: Record<Stage, string> = {
  PROJECT_INTAKE: '研究理解',
  PAPER_INGESTION: '论文解析',
  EVIDENCE_MAPPING: '证据整理',
  RESEARCH_LANDSCAPE: '领域地图',
  PROBLEM_DISCOVERY: '问题发现',
  IDEA_GENERATION: '候选探索',
  LITERATURE_VERIFICATION: '文献核查',
  NOVELTY_REVIEW: '创新审查',
  MODEL_DEBATE: '多模型辩论',
  IDEA_SELECTION: '主选题',
  THEORY_FORMULATION: '理论构建',
  THEORY_VERIFICATION: '理论复核',
  EXPERIMENT_DESIGN: '实验设计',
  SIMULATION_DESIGN: '仿真设计',
  SIMULATION_IMPLEMENTATION: '代码与基线',
  SIMULATION_EXECUTION: '仿真运行',
  SIMULATION_REVIEW: '结果复核',
  RESEARCH_ITERATION: '科研迭代',
  HARDWARE_MAPPING: '设备映射',
  HARDWARE_PLAN: '硬件方案',
  HARDWARE_DRY_RUN: '硬件模拟',
  HARDWARE_EXECUTION: '硬件执行',
  HARDWARE_REVIEW: '实测复核',
  FINAL_VALIDATION: '最终复核',
  RESEARCH_PACKAGE: '科研资料',
  CLOSED: '已收尾',
};

export interface MeridianPhase {
  id: string;
  label: string;
  studio: StudioId;
  stages: Stage[];
}

export const MERIDIAN_PHASES: MeridianPhase[] = [
  {
    id: 'intake',
    label: '问题界定',
    studio: 'overview',
    stages: ['PROJECT_INTAKE'],
  },
  {
    id: 'literature',
    label: '文献精读',
    studio: 'literature',
    stages: ['PAPER_INGESTION', 'EVIDENCE_MAPPING', 'RESEARCH_LANDSCAPE'],
  },
  {
    id: 'ideation',
    label: '选题决策',
    studio: 'ideation',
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
    id: 'theory',
    label: '理论证明',
    studio: 'lab',
    stages: ['THEORY_FORMULATION', 'THEORY_VERIFICATION', 'EXPERIMENT_DESIGN'],
  },
  {
    id: 'simulation',
    label: '仿真迭代',
    studio: 'lab',
    stages: [
      'SIMULATION_DESIGN',
      'SIMULATION_IMPLEMENTATION',
      'SIMULATION_EXECUTION',
      'SIMULATION_REVIEW',
      'RESEARCH_ITERATION',
    ],
  },
  {
    id: 'export',
    label: '审计导出',
    studio: 'evidence',
    stages: ['FINAL_VALIDATION', 'RESEARCH_PACKAGE', 'CLOSED'],
  },
];

export type RunStatus =
  | 'QUEUED'
  | 'RUNNING'
  | 'PAUSED'
  | 'BLOCKED'
  | 'FAILED'
  | 'CANCEL_REQUESTED'
  | 'CANCELLED'
  | 'CLOSED';

export const RUN_STATUS_LABELS: Record<RunStatus, string> = {
  QUEUED: '排队中',
  RUNNING: '运行中',
  PAUSED: '已暂停',
  BLOCKED: '待处理',
  FAILED: '执行失败',
  CANCEL_REQUESTED: '正在取消',
  CANCELLED: '已取消',
  CLOSED: '已收尾',
};

export type RunControl = 'start' | 'pause' | 'resume' | 'cancel';

export type TaskStatus =
  | 'QUEUED'
  | 'DISPATCHING'
  | 'RUNNING'
  | 'SUCCEEDED'
  | 'FAILED'
  | 'UNKNOWN'
  | 'CANCEL_REQUESTED'
  | 'CANCELLED'
  | 'SUPERSEDED';

export const TASK_STATUS_LABELS: Record<TaskStatus, string> = {
  QUEUED: '排队中',
  DISPATCHING: '派发中',
  RUNNING: '执行中',
  SUCCEEDED: '已完成',
  FAILED: '失败',
  UNKNOWN: '结果待核对',
  CANCEL_REQUESTED: '正在取消',
  CANCELLED: '已取消',
  SUPERSEDED: '已替代',
};

export type StageProgressStatus =
  | 'not_started'
  | 'queued'
  | 'running'
  | 'reused'
  | 'awaiting_review'
  | 'blocked'
  | 'paused'
  | 'failed'
  | 'cancel_requested'
  | 'cancelled'
  | 'completed';

export const STAGE_PROGRESS_LABELS: Record<StageProgressStatus, string> = {
  not_started: '未开始',
  queued: '排队中',
  running: '执行中',
  reused: '已沿用',
  awaiting_review: '待复核',
  blocked: '待处理',
  paused: '已暂停',
  failed: '失败',
  cancel_requested: '正在取消',
  cancelled: '已取消',
  completed: '已完成',
};

export interface ObjectRef {
  id: string;
  revision: number;
}

export interface Usage {
  model_calls: number;
  input_tokens: number;
  output_tokens: number;
  remote_jobs: number;
  compute_seconds: number;
}

export type RunMode = 'fast' | 'full';

/** 唯一的名称词表。 */
export const RUN_MODE_LABELS: Record<RunMode, string> = {
  fast: '快速',
  full: '完整',
};

export const RUN_MODE_TIMES: Record<RunMode, string> = {
  fast: '约 1 小时',
  full: '更严谨，3–4 小时',
};

export const RUN_MODE_NOTE = '快速更少检索与辩论轮次；完整多轮辩论、理论修订与文献复查。';

/** 项目条上只用短名。 */
export const RUN_MODE_SHORT: Record<RunMode, string> = {
  fast: `${RUN_MODE_LABELS.fast}模式`,
  full: `${RUN_MODE_LABELS.full}模式`,
};

export const RUN_MODE_ASK_KEY = 'haopaper.desk.ask_run_mode';

export interface Project {
  id: string;
  title: string;
  brief: string;
  revision: number;
  created_at: string;
  updated_at: string;
  archived: boolean;
  active_run_id: string;
  /** Old projects predate the field; the backend defaults them to fast. */
  run_mode?: RunMode;
}

export interface ResearchRun {
  id: string;
  project_id: string;
  research_revision: number;
  stage: Stage;
  status: RunStatus;
  reason?: string | null;
  outcome?: string | null;
  iteration_count: number;
  created_at: string;
  updated_at: string;
  owner_id: string;
  owner_generation: number;
  handed_off: boolean;
  recovery_pending?: boolean;
  usage: Usage;
}

export interface StageProgress {
  stage: Stage;
  status: StageProgressStatus;
}

export type BranchStatus = 'proposed' | 'active' | 'merged' | 'pruned' | 'blocked' | 'archived';

export const BRANCH_STATUS_LABELS: Record<BranchStatus, string> = {
  proposed: '提议',
  active: '进行中',
  merged: '已合并',
  pruned: '已剪枝',
  blocked: '受阻',
  archived: '已归档',
};

export interface CandidatePilot {
  candidate_ref: ObjectRef;
  max_revision_rounds: number;
  revision_rounds: number;
  code_revision_rounds?: number;
  max_experiment_shards: number;
  completed_at?: string | null;
}

export interface ResearchBranch {
  id: string;
  project_id: string;
  run_id: string;
  parent_id?: string | null;
  title: string;
  hypothesis: string;
  falsifier: string;
  status: BranchStatus;
  research_revision: number;
  score?: number | null;
  metric?: string | null;
  dev_metric?: number | null;
  test_metric?: number | null;
  trunk_metric?: number | null;
  merge_margin?: number | null;
  held_out_ref?: ObjectRef | null;
  test_locked_at?: string | null;
  evidence_refs: ObjectRef[];
  execution?: unknown;
  evaluation?: unknown;
  pilot?: CandidatePilot | null;
  merge_reason?: string | null;
  prune_reason?: string | null;
  created_at: string;
  updated_at: string;
}

export interface PivotDecision {
  id: string;
  project_id: string;
  kind: string;
  target_id?: string | null;
  choice: string;
  reason: string;
  status: string;
  actor: string;
  created_at: string;
  decided_at?: string | null;
}

export type EvidenceKind =
  | 'literature'
  | 'theoretical'
  | 'simulation'
  | 'measurement'
  | 'inference'
  | 'hypothesis'
  | 'user_statement';

export type Applicability = 'current' | 'needs_review' | 'superseded';

export interface ResearchRecord {
  id: string;
  project_id: string;
  run_id?: string | null;
  branch_id?: string | null;
  revision: number;
  research_revision: number;
  kind: string;
  title: string;
  body: Record<string, any>;
  evidence_kind: EvidenceKind;
  applicability: Applicability;
  source_refs: ObjectRef[];
  attempt_id?: string | null;
  created_at: string;
}

export interface ResearchTask {
  id: string;
  project_id: string;
  run_id: string;
  branch_id?: string | null;
  research_revision: number;
  stage: Stage;
  kind: string;
  status: TaskStatus;
  input: Record<string, any>;
  dependencies: string[];
  created_at: string;
  updated_at: string;
  reason?: string | null;
  attempt_id?: string | null;
}

export interface ChatMessage {
  id: string;
  project_id: string;
  run_id?: string | null;
  role: 'user' | 'assistant' | string;
  content: string;
  stage?: Stage | null;
  attachments: ObjectRef[];
  command_id?: string | null;
  task_id?: string | null;
  state: string;
  created_at: string;
}

export interface Artifact {
  id: string;
  project_id: string;
  run_id?: string | null;
  branch_id?: string | null;
  revision: number;
  research_revision: number;
  relative_path: string;
  original_name: string;
  media_type: string;
  size: number;
  kind: string;
  attempt_id?: string | null;
  source?: string | null;
  created_at: string;
}

export interface PaperMeta {
  paper_id: string;
  tags: string[];
  favorite: boolean;
  is_read: boolean;
}

export interface Annotation {
  id: string;
  paper_id: string;
  page: number;
  rect: [number, number, number, number];
  quote: string;
  text: string;
  color: string;
  created_at: string;
  deleted?: boolean;
}

export interface Page<T> {
  items: T[];
  total: number;
  offset: number;
  limit: number;
}

export interface WorkspaceSnapshot {
  contract_version: number;
  projects: Project[];
  runs: ResearchRun[];
  active_projects: number;
  max_active_projects: number;
  last_event: number;
  data_directory: string;
  instance_id: string;
}

export interface ProjectSnapshot {
  project: Project;
  run: ResearchRun;
  stage_progress: StageProgress[];
  branches: ResearchBranch[];
  pivot_decisions: PivotDecision[];
  tasks: ResearchTask[];
  records: ResearchRecord[];
  artifacts: Artifact[];
  messages: ChatMessage[];
  record_counts: Record<string, number>;
  last_event: number;
}

export interface ProjectActions {
  project_id?: string;
  research_revision?: number;
  stage?: Stage;
  stage_label: string;
  status_label: string;
  reason?: string | null;
  next_action: string;
  repair_count: number;
  primary_page: string;
  tasks: Array<{
    id: string;
    kind: string;
    status: TaskStatus;
    reason?: string | null;
    branch_id?: string | null;
    page: string;
  }>;
  decisions: Array<{
    id: string;
    kind: string;
    reason: string;
    page: string;
  }>;
  audit_findings: Array<{
    severity: string;
    check: string;
    message: string;
    remediation?: string;
  }>;
  usage: Usage;
}

export interface CommandReceipt {
  request_id: string;
  state: string;
  message: string;
  object_id?: string | null;
}

/* Paper Hub */
export interface HubEnvironment {
  paper_search_cli?: string | null;
  sciverse_ready: boolean;
  ego_browser_path?: string | null;
  las_portal_url: string;
}

export interface VendorHint {
  name: string;
  las_tile: string;
  hint: string;
}

export interface HubPaper {
  id: string;
  title: string;
  authors: string[];
  year?: number | null;
  journal: string;
  doi?: string | null;
  pmid?: string | null;
  arxiv_id?: string | null;
  doc_id?: string | null;
  unique_id?: string | null;
  url: string;
  pdf_url?: string | null;
  abstract_text: string;
  snippet?: string | null;
  offset?: number | null;
  page_no?: number | null;
  citation_count?: number | null;
  source: string;
  is_content_accessible: boolean;
  vendor?: VendorHint | null;
}

export interface HubSearchResponse {
  mode: string;
  engine: string;
  total: number;
  papers: HubPaper[];
  note?: string | null;
}

export interface JournalMetric {
  journal: string;
  status: string;
  impact_factor?: string | null;
  impact_factor_5y?: string | null;
  jcr_quartile?: string | null;
  jci?: string | null;
  cas_upgraded?: string | null;
  cas_top?: string | null;
  cas_zone?: string | null;
  esi?: string | null;
}

export interface HubReadResponse {
  mode: string;
  title: string;
  doc_id?: string | null;
  text: string;
  offset: number;
  next_offset?: number | null;
  more: boolean;
  landing_url: string;
  las_url: string;
  vendor?: VendorHint | null;
  note: string;
}

/* Settings & Infrastructure */
export type ModelProtocol = 'openai_chat_completions' | 'openai_responses' | 'anthropic_messages';

export interface ModelDefinition {
  id: string;
  identity: string;
  aliases: string[];
  capabilities: string[];
  capability_checks: Record<string, any>;
  context_limit?: number | null;
  parameters: Record<string, any>;
}

export interface ModelProvider {
  id: string;
  name: string;
  revision: number;
  enabled: boolean;
  protocol: ModelProtocol;
  base_url: string;
  endpoint?: string | null;
  credential_ref?: string | null;
  auth_header?: string | null;
  extra_headers: Record<string, string>;
  secret_headers: Record<string, string>;
  models: ModelDefinition[];
  models_endpoint?: string | null;
  anthropic_version?: string | null;
}

export interface ModelRef {
  provider_id: string;
  model: string;
}

export interface ModelRoute {
  id: string;
  revision: number;
  project_id?: string | null;
  stage?: Stage | null;
  role?: string | null;
  primary: ModelRef;
  fallbacks: ModelRef[];
  required_capabilities: string[];
  system_prompt: string;
  parameters: Record<string, any>;
}

export interface ServiceConfig {
  id: string;
  kind: string;
  name: string;
  base_url: string;
  credential_ref?: string | null;
  enabled: boolean;
  options: Record<string, any>;
}

export interface JudgmentProvider {
  id: string;
  name: string;
  preset: string;
  revision: number;
  enabled: boolean;
  protocol: string;
  base_url: string;
  endpoint?: string | null;
  model: string;
  credential_ref?: string | null;
  auth_header?: string | null;
  auth_scheme: string;
  extra_headers: Record<string, string>;
  secret_headers: Record<string, string>;
  provider_options: Record<string, any>;
  models_endpoint?: string | null;
  models_format: string;
  literature_ranking: boolean;
  evidence_prescreen: boolean;
}

export interface RuntimeProfile {
  id: string;
  language: string;
  executable: string;
  uv_executable?: string | null;
  environment_directory?: string | null;
  revision: number;
  version?: string | null;
  uv_version?: string | null;
  checked_at?: string | null;
  ready: boolean;
  required_toolboxes: string[];
  reason?: string | null;
}

export interface ComputeTarget {
  id: string;
  name: string;
  host: string;
  port: number;
  user: string;
  auth_method: string;
  credential_ref?: string | null;
  known_host_key?: string | null;
  work_directory: string;
  scratch_directory?: string | null;
  backend: string;
  jump_target?: string | null;
  max_jobs: number;
  cpus_per_job: number;
  memory_mb: number;
  gpu_devices: string[];
  runtime_profiles: RuntimeProfile[];
}

export interface ProxyConfig {
  enabled: boolean;
  host: string;
  port: number;
}

export interface BrowserConfig {
  enabled?: boolean;
  allowed_origins?: string[];
  [key: string]: any;
}

export interface Settings {
  revision: number;
  max_active_projects: number;
  max_model_requests: number;
  max_remote_jobs: number;
  theme: 'light' | 'dark' | 'system' | string;
  backup_directory?: string | null;
  automatic_backup: boolean;
  git_mode: string;
  browser: BrowserConfig;
  proxy: ProxyConfig;
  providers: ModelProvider[];
  routes: ModelRoute[];
  services: ServiceConfig[];
  judgment_providers: JudgmentProvider[];
  compute_targets: ComputeTarget[];
  default_compute_target?: string | null;
  default_language: string;
  /** New projects take this when the caller does not choose; Rust defaults it. */
  run_mode_for_new_project?: RunMode;
}

export interface BackupJob {
  id: string;
  state: string;
  stage?: Stage | null;
  snapshot_at?: string | null;
  created_at: string;
  copied_bytes: number;
  total_bytes: number;
  directory?: string | null;
  destination?: string | null;
  gaps: string[];
  error?: string | null;
}

export interface RecoveryState {
  pending: boolean;
  handoff?: boolean;
  imported_at: string;
  gaps: string[];
}

export interface PolicyVariant {
  id: string;
  kind: string;
  name: string;
  content: string;
  baseline?: string | null;
  status: string;
  metrics: Record<string, any>;
  notes: string;
  promoted_at?: string | null;
  updated_at: string;
}

export interface BrowserStatus {
  installed: boolean;
  automation_ready: boolean;
  reason?: string | null;
  default_browser?: string | null;
  host_version?: string | null;
  native_host_connected: boolean;
}
