use crate::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandEnvelope {
    pub version: u32,
    pub request_id: String,
    pub command: Command,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum Command {
    Workspace,
    Project {
        project_id: String,
    },
    ProjectActions {
        project_id: String,
    },
    BranchTree {
        project_id: String,
    },
    PivotRequests {
        project_id: String,
    },
    RequestPivot {
        project_id: String,
        kind: String,
        target_id: Option<String>,
        reason: String,
    },
    ResolvePivot {
        project_id: String,
        decision_id: String,
        approve: bool,
        reason: String,
    },
    CreateBranch {
        project_id: String,
        parent_id: Option<String>,
        title: String,
        hypothesis: String,
        falsifier: String,
    },
    CreateCandidatePilot {
        project_id: String,
        candidate_ref: ObjectRef,
        max_revision_rounds: u32,
        max_experiment_shards: u32,
    },
    CheckCandidateNovelty {
        project_id: String,
        candidate_ref: ObjectRef,
    },
    ActivateBranch {
        project_id: String,
        branch_id: String,
    },
    StartBranch {
        project_id: String,
        branch_id: String,
        stage: Stage,
        evidence_refs: Vec<ObjectRef>,
    },
    BindBranchEvaluation {
        project_id: String,
        branch_id: String,
        metric: String,
        held_out_ref: ObjectRef,
        trunk_ref: ObjectRef,
        merge_margin: f64,
    },
    CompareCandidatePilot {
        project_id: String,
        branch_id: String,
        metric: String,
        candidate_result: ObjectRef,
        baseline_result: ObjectRef,
        minimum_difference: f64,
    },
    EvolveCandidatePilot {
        project_id: String,
        branch_id: String,
        feedback_ref: ObjectRef,
    },
    PruneBranch {
        project_id: String,
        branch_id: String,
        reason: String,
    },
    MergeBranch {
        project_id: String,
        branch_id: String,
        reason: String,
    },
    AssignBranch {
        project_id: String,
        branch_id: String,
        references: Vec<ObjectRef>,
    },
    RecordBranchEvaluation {
        project_id: String,
        branch_id: String,
        metric: Option<String>,
        score: Option<f64>,
        dev_metric: Option<f64>,
        test_metric: Option<f64>,
        trunk_metric: Option<f64>,
        merge_margin: Option<f64>,
        held_out_ref: Option<ObjectRef>,
    },
    CreateProject {
        title: String,
        brief: String,
        /// `None` takes `Settings::run_mode_for_new_project`; the composer sends
        /// an explicit choice to override it. No second default literal.
        #[serde(default)]
        run_mode: Option<RunMode>,
    },
    ArchiveProject {
        project_id: String,
        archived: bool,
    },
    ControlRun {
        project_id: String,
        action: RunControl,
    },
    AcknowledgeResearchUnknown {
        project_id: String,
    },
    /// Explicitly close an external-effect task whose receipt was never
    /// collected (e.g. a remote simulation job that died with the desktop
    /// session). Unlike AcknowledgeResearchUnknown this may mark an
    /// external task Failed, because the user has inspected the remote
    /// evidence and confirmed there is nothing to recover.
    ReconcileExternalUnknown {
        project_id: String,
        task_id: String,
        confirmed: bool,
    },
    SendMessage {
        project_id: String,
        content: String,
        stage: Option<Stage>,
        attachments: Vec<ObjectRef>,
    },
    ReviseBrief {
        project_id: String,
        brief: String,
        reason: String,
    },
    RecheckStage {
        project_id: String,
        stage: Stage,
        reason: String,
    },
    RecheckBranch {
        project_id: String,
        branch_id: String,
        stage: Stage,
        reason: String,
    },
    ResolveScopeChange {
        project_id: String,
        proposal: ObjectRef,
        accept: bool,
        reason: String,
    },
    Records {
        project_id: String,
        kind: Option<String>,
        query: String,
        offset: u32,
        limit: u32,
    },
    Record {
        project_id: String,
        reference: ObjectRef,
    },
    PaperMetaSet {
        project_id: String,
        paper_id: String,
        tags: Vec<String>,
        favorite: bool,
        is_read: bool,
    },
    PaperMetaList {
        project_id: String,
    },
    TagRename {
        project_id: String,
        from: String,
        to: String,
    },
    AnnotationAdd {
        project_id: String,
        paper_id: String,
        page: u32,
        rect: [f32; 4],
        quote: String,
        text: String,
        color: String,
    },
    AnnotationList {
        project_id: String,
        paper_id: String,
    },
    AnnotationDelete {
        project_id: String,
        annotation_id: String,
    },
    SaveWorkflowCard {
        project_id: String,
        kind: String,
        #[serde(default)]
        record_id: Option<String>,
        title: String,
        body: Value,
        #[serde(default)]
        source_refs: Vec<ObjectRef>,
    },
    WorkflowExport {
        project_id: String,
        kind: String,
        #[serde(default)]
        write_file: bool,
    },
    TranslateText {
        project_id: Option<String>,
        text: String,
        target: String,
    },
    ProxyTest {
        host: String,
        port: u16,
    },
    Messages {
        project_id: String,
        offset: u32,
        limit: u32,
    },
    ReadSettings,
    BrowserStatus,
    SetupBrowser,
    BrowserAction {
        project_id: String,
        scope_id: Option<String>,
        action: BrowserAction,
    },
    BrowserActions {
        project_id: String,
    },
    BrowserActionDetail {
        project_id: String,
        action_id: String,
    },
    Backups {
        project_id: String,
    },
    BackupProject {
        project_id: String,
        destination: Option<String>,
        handoff: bool,
    },
    ControlBackup {
        backup_id: String,
        action: String,
    },
    ExportBackup {
        backup_id: String,
        destination: String,
    },
    RestoreProject {
        path: String,
    },
    RecoveryState {
        project_id: String,
    },
    ImportRecoverySettings {
        project_id: String,
    },
    ActivateRecovery {
        project_id: String,
        source_stopped: bool,
    },
    ExportProject {
        project_id: String,
        destination: Option<String>,
    },
    TestCompute {
        target_id: String,
    },
    ProbeHostKey {
        target_id: String,
    },
    SearchPapers {
        project_id: String,
        query: String,
        sources: Vec<String>,
    },
    ParsePaper {
        project_id: String,
        artifact_id: String,
        #[serde(default)]
        model: String,
        #[serde(default)]
        language: String,
    },
    ImportMarkdown {
        project_id: String,
        paths: Vec<String>,
        #[serde(default)]
        source_pdf_id: Option<String>,
    },
    TestOxrService {
        #[serde(default)]
        base_url: Option<String>,
    },
    ProposeDirections {
        project_id: String,
        #[serde(default)]
        document_ids: Vec<String>,
        #[serde(default)]
        focus: Option<String>,
        #[serde(default)]
        count: Option<u32>,
    },
    Policies,
    CreatePolicyDraft {
        kind: String,
        name: String,
        content: String,
        baseline: Option<String>,
    },
    StartPolicyEvaluation {
        policy_id: String,
        baseline_id: Option<String>,
        model: ModelRef,
    },
    PolicyEvaluationStatus {
        policy_id: String,
    },
    RecoveryPreflight {
        project_id: String,
    },
    EvaluatePolicy {
        policy_id: String,
        metrics: Value,
    },
    ImportPolicyEvaluation {
        policy_id: String,
        path: String,
    },
    PromotePolicy {
        policy_id: String,
        reason: String,
    },
    RollbackPolicy {
        policy_id: String,
        reason: String,
    },
    SaveSettings {
        settings: Settings,
    },
    SaveSecret {
        reference: String,
        secret: String,
    },
    SecretStatus {
        reference: String,
    },
    TestModel {
        model: ModelRef,
    },
    TestJudgment {
        provider_id: String,
    },
    DiscoverJudgmentModels {
        provider_id: String,
    },
    RankLiterature {
        project_id: String,
        references: Vec<ObjectRef>,
    },
    ProbeModel {
        model: ModelRef,
        capability: String,
    },
    DiscoverModels {
        provider_id: String,
    },
    SyncModels {
        provider_id: String,
    },
    ImportPapers {
        project_id: String,
        paths: Vec<String>,
    },
    LiteratureRepairQueue {
        project_id: String,
    },
    ReviewEvidence {
        project_id: String,
        reference: ObjectRef,
        status: String,
        note: String,
    },
    RetryLiterature {
        project_id: String,
        reference: ObjectRef,
        action: String,
        replacement_source: Option<ObjectRef>,
    },
    AcquirePaper {
        project_id: String,
        reference: ObjectRef,
    },
    ReadArtifact {
        project_id: String,
        artifact_id: String,
    },
    Events {
        after: i64,
        project_id: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandReceipt {
    pub request_id: String,
    pub state: String,
    pub message: String,
    pub object_id: Option<String>,
}
