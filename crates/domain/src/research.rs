use crate::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Stage {
    ProjectIntake,
    PaperIngestion,
    EvidenceMapping,
    ResearchLandscape,
    ProblemDiscovery,
    IdeaGeneration,
    LiteratureVerification,
    NoveltyReview,
    ModelDebate,
    IdeaSelection,
    TheoryFormulation,
    TheoryVerification,
    ExperimentDesign,
    SimulationDesign,
    SimulationImplementation,
    SimulationExecution,
    SimulationReview,
    ResearchIteration,
    HardwareMapping,
    HardwarePlan,
    HardwareDryRun,
    HardwareExecution,
    HardwareReview,
    FinalValidation,
    ResearchPackage,
    Closed,
}

impl Stage {
    pub const SIMULATION: [Self; 21] = [
        Self::ProjectIntake,
        Self::PaperIngestion,
        Self::EvidenceMapping,
        Self::ResearchLandscape,
        Self::ProblemDiscovery,
        Self::IdeaGeneration,
        Self::LiteratureVerification,
        Self::NoveltyReview,
        Self::ModelDebate,
        Self::IdeaSelection,
        Self::TheoryFormulation,
        Self::TheoryVerification,
        Self::ExperimentDesign,
        Self::SimulationDesign,
        Self::SimulationImplementation,
        Self::SimulationExecution,
        Self::SimulationReview,
        Self::ResearchIteration,
        Self::FinalValidation,
        Self::ResearchPackage,
        Self::Closed,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ProjectIntake => "研究理解",
            Self::PaperIngestion => "论文解析",
            Self::EvidenceMapping => "证据整理",
            Self::ResearchLandscape => "领域地图",
            Self::ProblemDiscovery => "问题发现",
            Self::IdeaGeneration => "候选探索",
            Self::LiteratureVerification => "文献核查",
            Self::NoveltyReview => "创新审查",
            Self::ModelDebate => "多模型辩论",
            Self::IdeaSelection => "主选题",
            Self::TheoryFormulation => "理论构建",
            Self::TheoryVerification => "理论复核",
            Self::ExperimentDesign => "实验设计",
            Self::SimulationDesign => "仿真设计",
            Self::SimulationImplementation => "代码与基线",
            Self::SimulationExecution => "仿真运行",
            Self::SimulationReview => "结果复核",
            Self::ResearchIteration => "科研迭代",
            Self::HardwareMapping => "设备映射",
            Self::HardwarePlan => "硬件方案",
            Self::HardwareDryRun => "硬件模拟",
            Self::HardwareExecution => "硬件执行",
            Self::HardwareReview => "实测复核",
            Self::FinalValidation => "最终复核",
            Self::ResearchPackage => "科研资料",
            Self::Closed => "已收尾",
        }
    }

    pub fn next(self, hardware_enabled: bool) -> Option<Self> {
        if hardware_enabled {
            match self {
                Self::ResearchIteration => return Some(Self::HardwareMapping),
                Self::HardwareMapping => return Some(Self::HardwarePlan),
                Self::HardwarePlan => return Some(Self::HardwareDryRun),
                Self::HardwareDryRun => return Some(Self::HardwareExecution),
                Self::HardwareExecution => return Some(Self::HardwareReview),
                Self::HardwareReview => return Some(Self::FinalValidation),
                _ => {}
            }
        }
        Self::SIMULATION
            .iter()
            .position(|s| *s == self)
            .and_then(|i| Self::SIMULATION.get(i + 1).copied())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RunStatus {
    Queued,
    Running,
    Paused,
    Blocked,
    Failed,
    CancelRequested,
    Cancelled,
    Closed,
}

impl RunStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Queued => "排队中",
            Self::Running => "运行中",
            Self::Paused => "已暂停",
            Self::Blocked => "待处理",
            Self::Failed => "执行失败",
            Self::CancelRequested => "正在取消",
            Self::Cancelled => "已取消",
            Self::Closed => "已收尾",
        }
    }
    pub fn can_control(self, action: RunControl) -> bool {
        match action {
            RunControl::Start | RunControl::Resume => matches!(
                self,
                Self::Paused | Self::Blocked | Self::Failed | Self::Queued
            ),
            RunControl::Pause => matches!(
                self,
                Self::Running | Self::Queued | Self::Blocked | Self::Failed
            ),
            RunControl::Cancel => !matches!(self, Self::Cancelled | Self::Closed),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunControl {
    Start,
    Pause,
    Resume,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TaskStatus {
    Queued,
    Dispatching,
    Running,
    Succeeded,
    Failed,
    Unknown,
    CancelRequested,
    Cancelled,
    Superseded,
}

impl TaskStatus {
    pub fn is_in_flight(self) -> bool {
        matches!(
            self,
            Self::Dispatching | Self::Running | Self::Unknown | Self::CancelRequested
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Applicability {
    #[default]
    Current,
    NeedsReview,
    Superseded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    Literature,
    Theoretical,
    Simulation,
    Measurement,
    Inference,
    Hypothesis,
    UserStatement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProofStatus {
    ProofPending,
    PartiallyProved,
    Proved,
    Disproved,
    NotApplicable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewState {
    Unreviewed,
    NeedsEvidence,
    Passed,
    Rejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BranchStatus {
    Proposed,
    Active,
    Merged,
    Pruned,
    Blocked,
    Archived,
}

impl BranchStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Proposed => "提议",
            Self::Active => "进行中",
            Self::Merged => "已合并",
            Self::Pruned => "已剪枝",
            Self::Blocked => "受阻",
            Self::Archived => "已归档",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BranchExecutionProvenance {
    pub research_revision: u32,
    pub start_stage: Stage,
    pub inherited_refs: Vec<ObjectRef>,
    pub started_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BranchEvaluationBinding {
    pub held_out_ref: ObjectRef,
    pub trunk_ref: ObjectRef,
    pub metric: String,
    pub direction: String,
    pub unit: String,
    pub conditions: Value,
    pub seeds: Vec<u64>,
    pub held_out_shards: Vec<ObjectRef>,
    pub trunk_shards: Vec<ObjectRef>,
    pub bound_at: String,
}

/// An exploratory branch is anchored to an exact candidate and stops after review.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidatePilot {
    pub candidate_ref: ObjectRef,
    pub max_revision_rounds: u32,
    pub revision_rounds: u32,
    /// Simulation-phase repairs have their own budget so a fully spent theory
    /// budget does not block fixing the generated code.
    #[serde(default)]
    pub code_revision_rounds: u32,
    pub max_experiment_shards: u32,
    pub completed_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResearchBranch {
    pub id: String,
    pub project_id: String,
    pub run_id: String,
    pub parent_id: Option<String>,
    pub title: String,
    pub hypothesis: String,
    pub falsifier: String,
    pub status: BranchStatus,
    pub research_revision: u32,
    pub score: Option<f64>,
    pub metric: Option<String>,
    #[serde(default)]
    pub dev_metric: Option<f64>,
    #[serde(default)]
    pub test_metric: Option<f64>,
    #[serde(default)]
    pub trunk_metric: Option<f64>,
    #[serde(default)]
    pub merge_margin: Option<f64>,
    #[serde(default)]
    pub held_out_ref: Option<ObjectRef>,
    #[serde(default)]
    pub test_locked_at: Option<String>,
    #[serde(default)]
    pub evidence_refs: Vec<ObjectRef>,
    #[serde(default)]
    pub execution: Option<BranchExecutionProvenance>,
    /// None denotes legacy/manual metrics, never validated result provenance.
    #[serde(default)]
    pub evaluation: Option<BranchEvaluationBinding>,
    /// None denotes a regular branch or one created before candidate pilots existed.
    #[serde(default)]
    pub pilot: Option<CandidatePilot>,
    pub merge_reason: Option<String>,
    pub prune_reason: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PivotDecision {
    pub id: String,
    pub project_id: String,
    pub kind: String,
    pub target_id: Option<String>,
    pub choice: String,
    pub reason: String,
    pub status: String,
    pub actor: String,
    pub created_at: String,
    pub decided_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RunMode {
    #[default]
    Fast,
    Full,
}

impl RunMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Fast => "快速",
            Self::Full => "完整",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub title: String,
    pub brief: String,
    pub revision: u32,
    pub created_at: String,
    pub updated_at: String,
    pub archived: bool,
    pub active_run_id: String,
    #[serde(default)]
    pub run_mode: RunMode,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResearchRun {
    pub id: String,
    pub project_id: String,
    pub research_revision: u32,
    pub stage: Stage,
    pub status: RunStatus,
    pub reason: Option<String>,
    pub outcome: Option<String>,
    pub iteration_count: u64,
    pub created_at: String,
    pub updated_at: String,
    pub owner_id: String,
    pub owner_generation: u64,
    pub handed_off: bool,
    #[serde(default)]
    pub recovery_pending: bool,
    pub usage: Usage,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Usage {
    pub model_calls: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub remote_jobs: u64,
    pub compute_seconds: f64,
}

impl Usage {
    pub fn add(&mut self, delta: &Self) {
        self.model_calls += delta.model_calls;
        self.input_tokens += delta.input_tokens;
        self.output_tokens += delta.output_tokens;
        self.remote_jobs += delta.remote_jobs;
        self.compute_seconds += delta.compute_seconds;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResearchRevision {
    pub id: String,
    pub project_id: String,
    pub number: u32,
    pub previous: u32,
    pub source_message_id: Option<String>,
    pub reason: String,
    pub brief: String,
    pub changed_objects: Vec<ObjectRef>,
    pub affected_stages: Vec<Stage>,
    pub impact_state: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ObjectRef {
    pub id: String,
    pub revision: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    pub project_id: String,
    pub run_id: Option<String>,
    #[serde(default)]
    pub branch_id: Option<String>,
    pub revision: u32,
    pub research_revision: u32,
    pub kind: String,
    pub title: String,
    pub body: Value,
    pub evidence_kind: EvidenceKind,
    pub applicability: Applicability,
    pub source_refs: Vec<ObjectRef>,
    pub attempt_id: Option<String>,
    pub created_at: String,
}

/// 论文级元数据（kind="paper_meta"）：标签、收藏、已读状态。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaperMeta {
    pub paper_id: String,
    pub tags: Vec<String>,
    pub favorite: bool,
    pub is_read: bool,
}

/// PDF 批注（kind="annotation"）：划选高亮与文字批注。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    pub id: String,
    pub paper_id: String,
    /// 1-based 页码。
    pub page: u32,
    /// [x, y, w, h]，0–1 页相对坐标。
    pub rect: [f32; 4],
    pub quote: String,
    pub text: String,
    pub color: String,
    pub created_at: String,
    #[serde(default)]
    pub deleted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResearchTask {
    pub id: String,
    pub project_id: String,
    pub run_id: String,
    #[serde(default)]
    pub branch_id: Option<String>,
    pub research_revision: u32,
    pub stage: Stage,
    pub kind: String,
    pub status: TaskStatus,
    pub input: Value,
    pub dependencies: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
    pub reason: Option<String>,
    pub attempt_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskAttempt {
    pub id: String,
    pub task_id: String,
    pub project_id: String,
    pub run_id: String,
    pub research_revision: u32,
    pub status: TaskStatus,
    pub input: Value,
    pub output: Option<Value>,
    pub error: Option<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub external_id: Option<String>,
    pub usage: Usage,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: String,
    pub project_id: String,
    pub run_id: Option<String>,
    pub role: String,
    pub content: String,
    pub stage: Option<Stage>,
    pub attachments: Vec<ObjectRef>,
    pub command_id: Option<String>,
    pub task_id: Option<String>,
    pub state: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Artifact {
    pub id: String,
    pub project_id: String,
    pub run_id: Option<String>,
    #[serde(default)]
    pub branch_id: Option<String>,
    pub revision: u32,
    pub research_revision: u32,
    pub relative_path: String,
    pub original_name: String,
    pub media_type: String,
    pub size: u64,
    pub kind: String,
    pub attempt_id: Option<String>,
    pub source: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateCheck {
    pub name: String,
    pub passed: bool,
    pub reason: String,
    pub evidence: Vec<ObjectRef>,
    pub reviewer: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StageResult {
    pub stage: Stage,
    pub research_revision: u32,
    pub checks: Vec<GateCheck>,
    pub records: Vec<Record>,
    pub next: Stage,
    pub summary: String,
}

impl StageResult {
    pub fn validate(&self, current_revision: u32) -> AppResult<()> {
        if self.research_revision != current_revision {
            return Err(AppError::new(
                "stale_revision",
                "结果属于旧修订，保存后需要另行复核适用性",
            ));
        }
        if self.checks.is_empty() || self.checks.iter().any(|c| !c.passed) {
            return Err(AppError::new("gate_blocked", "本阶段仍有未通过的检查项"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    pub sequence: i64,
    pub project_id: Option<String>,
    pub kind: String,
    pub object_id: String,
    pub payload: Value,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub total: u64,
    pub offset: u32,
    pub limit: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceSnapshot {
    pub contract_version: u32,
    pub projects: Vec<Project>,
    pub runs: Vec<ResearchRun>,
    pub active_projects: usize,
    pub max_active_projects: usize,
    pub last_event: i64,
    pub data_directory: String,
    pub instance_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageProgressStatus {
    NotStarted,
    Queued,
    Running,
    Reused,
    AwaitingReview,
    Blocked,
    Paused,
    Failed,
    CancelRequested,
    Cancelled,
    Completed,
}

impl StageProgressStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::NotStarted => "未开始",
            Self::Queued => "排队中",
            Self::Running => "执行中",
            Self::Reused => "已沿用",
            Self::AwaitingReview => "待复核",
            Self::Blocked => "待处理",
            Self::Paused => "已暂停",
            Self::Failed => "失败",
            Self::CancelRequested => "正在取消",
            Self::Cancelled => "已取消",
            Self::Completed => "已完成",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StageProgress {
    pub stage: Stage,
    pub status: StageProgressStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectSnapshot {
    pub project: Project,
    pub run: ResearchRun,
    #[serde(default)]
    pub stage_progress: Vec<StageProgress>,
    #[serde(default)]
    pub branches: Vec<ResearchBranch>,
    #[serde(default)]
    pub pivot_decisions: Vec<PivotDecision>,
    pub tasks: Vec<ResearchTask>,
    pub records: Vec<Record>,
    pub artifacts: Vec<Artifact>,
    pub messages: Vec<ChatMessage>,
    pub record_counts: std::collections::BTreeMap<String, u64>,
    pub last_event: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResearchArchive {
    pub format_version: u32,
    pub snapshot_id: String,
    pub snapshot_at: String,
    pub project: Project,
    pub run: ResearchRun,
    pub records: Vec<Record>,
    #[serde(default)]
    pub branches: Vec<ResearchBranch>,
    #[serde(default)]
    pub pivot_decisions: Vec<PivotDecision>,
    pub artifacts: Vec<Artifact>,
    pub tasks: Vec<ResearchTask>,
    pub attempts: Vec<TaskAttempt>,
    pub revisions: Vec<ResearchRevision>,
    pub messages: Vec<ChatMessage>,
    pub checkpoints: Vec<Value>,
}
