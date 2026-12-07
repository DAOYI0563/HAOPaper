use crate::{AppError, AppResult, ObjectRef, ProofStatus, ReviewState};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroundedStatement {
    pub text: String,
    pub quote: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResearchPlan {
    pub scope: String,
    pub required_evidence: Vec<String>,
    pub experiment_route: Vec<String>,
    pub completion_conditions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResearchContext {
    pub understanding: String,
    pub user_goals: Vec<GroundedStatement>,
    pub user_constraints: Vec<GroundedStatement>,
    pub inferences: Vec<serde_json::Value>,
    pub research_questions: Vec<String>,
    pub missing_information: Vec<String>,
    pub plan: ResearchPlan,
}

impl ResearchContext {
    pub fn validate(&self, brief: &str) -> AppResult<()> {
        nonempty(&self.understanding, "研究理解")?;
        nonempty(&self.plan.scope, "研究范围")?;
        if self.plan.completion_conditions.is_empty() {
            return Err(AppError::new("missing_conditions", "研究计划缺少完成条件"));
        }
        for statement in self.user_goals.iter().chain(&self.user_constraints) {
            nonempty(&statement.text, "用户要求")?;
            if statement.quote.trim().is_empty() || !brief.contains(&statement.quote) {
                return Err(AppError::new(
                    "invented_user_requirement",
                    "模型引用的用户要求无法定位到用户原话",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceCategory {
    ResearchQuestion,
    Problem,
    Method,
    SystemModel,
    Assumption,
    Dataset,
    Experiment,
    Baseline,
    Metric,
    Result,
    Limitation,
    FutureWork,
    Equation,
    Variable,
    Reference,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceDraft {
    pub category: EvidenceCategory,
    pub block_id: String,
    pub page: u32,
    pub quote: String,
    pub statement: String,
    pub confidence: Option<f64>,
    pub conditions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceClaimData {
    pub paper_id: String,
    pub document_ref: ObjectRef,
    pub extraction: EvidenceDraft,
    pub extraction_model: String,
    pub evidence_scope: String,
    pub quote_located: bool,
    pub review_state: ReviewState,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProblemMap {
    pub problems: Vec<ResearchProblem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResearchProblem {
    pub title: String,
    pub importance: String,
    pub bottleneck: String,
    pub current_methods: Vec<String>,
    pub evidence_refs: Vec<ObjectRef>,
    pub open_questions: Vec<String>,
    pub conditions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateIdea {
    pub title: String,
    pub research_question: String,
    pub real_world_problem: String,
    pub importance: String,
    pub challenged_assumption: String,
    pub new_mechanism: String,
    pub mathematical_core: String,
    pub expected_theoretical_contribution: String,
    pub expected_engineering_contribution: String,
    pub why_now: String,
    pub closest_prior_work: Vec<ObjectRef>,
    /// Exact problem/limitation records motivating this candidate, when available.
    #[serde(default)]
    pub limitation_refs: Vec<ObjectRef>,
    pub novelty_hypothesis: String,
    pub falsifier: String,
    pub minimum_pilot: String,
    pub simulation_plan: String,
    pub hardware_plan: Option<String>,
    pub failure_value: String,
    pub risks: Vec<String>,
    pub evidence_refs: Vec<ObjectRef>,
}

impl CandidateIdea {
    pub fn validate(&self) -> AppResult<()> {
        for (label, value) in [
            ("标题", &self.title),
            ("研究问题", &self.research_question),
            ("机制", &self.new_mechanism),
            ("数学核心", &self.mathematical_core),
            ("可证伪预测", &self.falsifier),
            ("最小试验", &self.minimum_pilot),
        ] {
            nonempty(value, label)?;
        }
        if self.evidence_refs.is_empty() {
            return Err(AppError::new(
                "ungrounded_idea",
                "候选必须关联文献或研究问题证据",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NoveltyStatus {
    Unverified,
    Searching,
    OverlapFound,
    Adjacent,
    PossiblyDistinct,
    StronglyDistinctCandidate,
    NeedsDebate,
    Rejected,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PriorWorkComparison {
    pub work_ref: ObjectRef,
    pub problem: String,
    pub assumptions: String,
    pub model: String,
    pub mechanism: String,
    pub algorithm: String,
    pub objective: String,
    pub dataset: String,
    pub scenario: String,
    pub metric: String,
    pub evidence_scope: String,
    pub overlap: String,
    pub difference: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoveltyReview {
    pub idea_ref: ObjectRef,
    pub status: NoveltyStatus,
    pub comparisons: Vec<PriorWorkComparison>,
    pub search_refs: Vec<ObjectRef>,
    pub conclusion: String,
    pub missing_evidence: Vec<String>,
    pub rejection_evidence: Vec<ObjectRef>,
}

impl NoveltyReview {
    pub fn validate(&self) -> AppResult<()> {
        nonempty(&self.conclusion, "新颖性核查结论")?;
        if self.search_refs.is_empty() {
            return Err(AppError::new("no_search", "新颖性核查必须绑定实际检索记录"));
        }
        if self.status == NoveltyStatus::Rejected && self.rejection_evidence.is_empty() {
            return Err(AppError::new(
                "unsupported_rejection",
                "淘汰候选需要具体反驳证据",
            ));
        }
        if matches!(
            self.status,
            NoveltyStatus::PossiblyDistinct
                | NoveltyStatus::StronglyDistinctCandidate
                | NoveltyStatus::NeedsDebate
        ) && self.comparisons.is_empty()
        {
            return Err(AppError::new(
                "no_nearest_work",
                "缺少最近邻工作比较，不能据搜索空结果推进候选",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DebateVerdict {
    Survived,
    RequiresRevision,
    InsufficientEvidence,
    OverlapFound,
    Reject,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DebateStatement {
    pub position: String,
    pub arguments: Vec<String>,
    pub evidence_refs: Vec<ObjectRef>,
    pub unresolved: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DebateTurn {
    pub role: String,
    pub phase: String,
    pub model_identity: String,
    pub trace_ref: ObjectRef,
    pub statement: DebateStatement,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceGap {
    /// What is missing, including why it blocks a firmer verdict.
    pub gap: String,
    pub why_it_matters: String,
    /// Literature query or minimal diagnostic experiment that would close it.
    pub closing_probe: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DebateJudgment {
    pub verdict: DebateVerdict,
    pub rationale: String,
    pub evidence_refs: Vec<ObjectRef>,
    pub unresolved: Vec<String>,
    pub required_changes: Vec<String>,
    pub conforms_to_user_scope: bool,
    /// Concrete gaps required whenever the verdict is `insufficient_evidence`.
    #[serde(default)]
    pub evidence_gaps: Vec<EvidenceGap>,
    /// The testable core worth keeping even when evidence is incomplete.
    #[serde(default)]
    pub promising_core: String,
}

/// A candidate the debate could not conclude but that still has a testable core
/// worth advancing. Both the automatic evidence round and the provisional
/// direction use this one predicate, so the two can never disagree.
impl DebateJudgment {
    pub fn has_promising_core(&self) -> bool {
        self.verdict == DebateVerdict::InsufficientEvidence
            && self.conforms_to_user_scope
            && !self.promising_core.trim().is_empty()
            && self
                .evidence_gaps
                .iter()
                .any(|gap| !gap.closing_probe.trim().is_empty())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DebateSession {
    pub idea_ref: ObjectRef,
    pub turns: Vec<DebateTurn>,
    pub judge_model: String,
    pub judge_trace: ObjectRef,
    pub judgment: DebateJudgment,
    pub formal: bool,
}

impl DebateSession {
    pub fn validate(&self) -> AppResult<()> {
        let mut roles: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for turn in &self.turns {
            nonempty(&turn.model_identity, "实际模型身份")?;
            roles
                .entry(&turn.role)
                .or_default()
                .insert(&turn.model_identity);
        }
        roles.entry("judge").or_default().insert(&self.judge_model);
        let proposer = roles
            .get("proposer")
            .ok_or_else(|| AppError::new("missing_role", "缺少提出者输出"))?;
        let skeptic = roles
            .get("lead_skeptic")
            .ok_or_else(|| AppError::new("missing_role", "缺少主反方输出"))?;
        let judge = roles.get("judge").unwrap();
        if !proposer.is_disjoint(skeptic)
            || !proposer.is_disjoint(judge)
            || !skeptic.is_disjoint(judge)
        {
            return Err(AppError::new(
                "model_identity_conflict",
                "正式辩论的三个核心角色使用了重复模型",
            ));
        }
        for (role, phase) in [
            ("proposer", "proposal"),
            ("lead_skeptic", "challenge"),
            ("proposer", "response"),
            ("lead_skeptic", "recheck"),
        ] {
            if !self
                .turns
                .iter()
                .any(|t| t.role == role && t.phase == phase)
            {
                return Err(AppError::new(
                    "incomplete_debate",
                    format!("辩论缺少 {role}/{phase}"),
                ));
            }
        }
        if self.judgment.evidence_refs.is_empty() {
            return Err(AppError::new("ungrounded_judgment", "裁决缺少证据依据"));
        }
        if self.judgment.verdict == DebateVerdict::InsufficientEvidence {
            if self.judgment.evidence_gaps.is_empty() {
                return Err(AppError::new(
                    "empty_evidence_gaps",
                    "证据不足的裁决必须给出具体缺口、影响和补证办法",
                ));
            }
            if self.judgment.evidence_gaps.iter().any(|gap| {
                gap.gap.trim().is_empty()
                    || gap.why_it_matters.trim().is_empty()
                    || gap.closing_probe.trim().is_empty()
            }) {
                return Err(AppError::new(
                    "incomplete_evidence_gap",
                    "每个证据缺口都必须写明缺口、影响及检索词或最小诊断",
                ));
            }
            if self.judgment.promising_core.trim().is_empty() {
                return Err(AppError::new(
                    "missing_promising_core",
                    "证据不足的裁决必须保留一个可检验的核心",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Notation {
    pub symbol: String,
    pub definition: String,
    pub unit: String,
    pub domain: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Assumption {
    pub id: String,
    pub statement: String,
    pub justification: String,
    pub provisional: bool,
    pub evidence_refs: Vec<ObjectRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TheoryClaim {
    pub id: String,
    pub kind: String,
    pub statement: String,
    pub assumptions: Vec<String>,
    pub derivation: String,
    pub proof_status: ProofStatus,
    pub proof: String,
    pub proof_obligations: Vec<String>,
    pub falsifier: String,
    pub evidence_refs: Vec<ObjectRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TheoryPackage {
    pub idea_ref: ObjectRef,
    pub problem_definition: String,
    pub system_model: String,
    pub notation: Vec<Notation>,
    pub assumptions: Vec<Assumption>,
    pub mathematical_derivation: String,
    pub claims: Vec<TheoryClaim>,
    pub algorithm: String,
    pub complexity: String,
    pub boundary_conditions: Vec<String>,
    pub counterexamples: Vec<String>,
    pub rival_explanations: Vec<String>,
    pub literature_comparison: Vec<PriorWorkComparison>,
    pub executable_model: String,
}

impl TheoryPackage {
    pub fn validate(&self) -> AppResult<()> {
        for (label, value) in [
            ("问题定义", &self.problem_definition),
            ("系统模型", &self.system_model),
            ("推导", &self.mathematical_derivation),
            ("算法", &self.algorithm),
            ("复杂度", &self.complexity),
            ("可执行模型", &self.executable_model),
        ] {
            nonempty(value, label)?;
        }
        if self.notation.is_empty() || self.assumptions.is_empty() || self.claims.is_empty() {
            return Err(AppError::new(
                "incomplete_theory",
                "理论包缺少变量、假设或主张",
            ));
        }
        let mut symbols = BTreeSet::new();
        for n in &self.notation {
            nonempty(&n.definition, "变量定义")?;
            nonempty(&n.unit, "变量单位（无量纲须明确）")?;
            if !symbols.insert(&n.symbol) {
                return Err(AppError::new("duplicate_symbol", "符号定义重复"));
            }
        }
        let assumptions = self
            .assumptions
            .iter()
            .map(|a| a.id.as_str())
            .collect::<BTreeSet<_>>();
        let mut claims = BTreeSet::new();
        for c in &self.claims {
            if !claims.insert(&c.id) {
                return Err(AppError::new("duplicate_claim", "理论主张标识重复"));
            }
            nonempty(&c.statement, "主张")?;
            nonempty(&c.falsifier, "主张的反驳条件")?;
            if c.assumptions
                .iter()
                .any(|id| !assumptions.contains(id.as_str()))
            {
                return Err(AppError::new(
                    "undefined_assumption",
                    "主张引用了未定义假设",
                ));
            }
            if matches!(c.proof_status, ProofStatus::Proved) && c.proof.trim().is_empty() {
                return Err(AppError::new("missing_proof", "已证明标签缺少证明正文"));
            }
            if matches!(
                c.proof_status,
                ProofStatus::ProofPending | ProofStatus::PartiallyProved
            ) && c.proof_obligations.is_empty()
            {
                return Err(AppError::new(
                    "missing_obligation",
                    "未闭合证明需要明确待证明事项",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TheoryReview {
    pub conforms_to_user_scope: bool,
    pub dimension_consistent: bool,
    pub notation_consistent: bool,
    pub assumptions_consistent: bool,
    pub executable: bool,
    pub exploratory_ready: bool,
    pub claim_reviews: Vec<ClaimReview>,
    pub issues: Vec<String>,
    pub required_revision: bool,
    pub revision_instructions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClaimReview {
    pub claim_id: String,
    pub proof_status: ProofStatus,
    pub explanation: String,
    pub missing_steps: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExperimentDesign {
    pub theory_ref: ObjectRef,
    pub purpose: String,
    pub experiments: Vec<ExperimentClaimMapping>,
    pub comparison_conditions: Vec<String>,
    pub missing_baselines: Vec<String>,
    pub unresolved_proofs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExperimentClaimMapping {
    pub id: String,
    pub claim_ids: Vec<String>,
    pub name: String,
    pub purpose: String,
    pub metric: String,
    pub unit: String,
    pub parameters: serde_json::Value,
    pub seeds: Vec<u64>,
    pub baseline_refs: Vec<ObjectRef>,
    pub support_condition: String,
    pub falsifier: String,
    pub inconclusive_condition: String,
    pub tests: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RevisionImpact {
    pub decisions: Vec<ImpactDecision>,
    pub restart_stage: crate::Stage,
    pub explanation: String,
    pub new_material_relevance: String,
    pub missing_information: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImpactDecision {
    pub record_ref: ObjectRef,
    pub action: String,
    pub reason: String,
}

/// Experiment parameters are passed verbatim to generated code. Values must be
/// machine-readable scalars (numbers, booleans, or single ASCII tokens) and
/// nested containers of them. Prose, formulas and comparing sentences belong in
/// the experiment's textual conditions; the code cannot parse them.
pub fn validate_execution_parameters(parameters: &serde_json::Value) -> AppResult<()> {
    let object = parameters.as_object().ok_or_else(|| {
        AppError::new("invalid_parameters", "实验参数必须是 JSON 对象")
    })?;
    for (key, value) in object {
        if !is_machine_identifier(key) {
            return Err(AppError::new(
                "invalid_parameters",
                format!("实验参数名 {key:?} 必须是英文字母、数字或下划线组成的标识符"),
            ));
        }
        validate_parameter_value(key, value)?;
    }
    Ok(())
}

pub fn is_machine_identifier(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 64
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !key.starts_with(|c: char| c.is_ascii_digit())
}

fn validate_parameter_value(path: &str, value: &serde_json::Value) -> AppResult<()> {
    let readable = |text: &str| {
        !text.is_empty()
            && text.len() <= 64
            && text
                .chars()
                .all(|c| c.is_ascii() && !c.is_whitespace() && !c.is_control())
    };
    match value {
        serde_json::Value::Number(number) if number.as_f64().is_some_and(f64::is_finite) => Ok(()),
        serde_json::Value::Bool(_) => Ok(()),
        serde_json::Value::String(text) if readable(text) => Ok(()),
        serde_json::Value::Array(items) => items
            .iter()
            .enumerate()
            .try_for_each(|(index, item)| validate_parameter_value(&format!("{path}[{index}]"), item)),
        serde_json::Value::Object(map) => {
            for (key, item) in map {
                if !is_machine_identifier(key) {
                    return Err(AppError::new(
                        "invalid_parameters",
                        format!("实验参数 {path}.{key:?} 的参数名必须是英文字母、数字或下划线"),
                    ));
                }
                validate_parameter_value(&format!("{path}.{key}"), item)?;
            }
            Ok(())
        }
        serde_json::Value::String(text) => Err(AppError::new(
            "invalid_parameters",
            format!(
                "实验参数 {path} 必须是数字、布尔值或机器可读标识符（不能包含空格、中文或说明文字）：{:?}；说明请放入 tests 或 comparison_conditions",
                truncate_parameter(text)
            ),
        )),
        serde_json::Value::Null => Err(AppError::new(
            "invalid_parameters",
            format!("实验参数 {path} 不能为 null；请给出具体值或从参数中移除"),
        )),
        serde_json::Value::Number(_) => Err(AppError::new(
            "invalid_parameters",
            format!("实验参数 {path} 不是有限数值"),
        )),
    }
}

fn truncate_parameter(text: &str) -> String {
    text.chars().take(60).collect()
}

impl ExperimentDesign {
    pub fn validate(&self, theory: &TheoryPackage) -> AppResult<()> {
        if !["exploration", "validation"].contains(&self.purpose.as_str())
            || self.experiments.is_empty()
        {
            return Err(AppError::new(
                "invalid_experiment",
                "实验目的或主张映射缺失",
            ));
        }
        let known = theory
            .claims
            .iter()
            .map(|c| c.id.as_str())
            .collect::<BTreeSet<_>>();
        let mut covered = BTreeSet::new();
        for e in &self.experiments {
            if e.claim_ids.is_empty() || e.claim_ids.iter().any(|id| !known.contains(id.as_str())) {
                return Err(AppError::new(
                    "invalid_claim_map",
                    "实验引用了不存在的理论主张",
                ));
            }
            for id in &e.claim_ids {
                covered.insert(id.as_str());
            }
            for (name, value) in [
                ("指标", &e.metric),
                ("单位", &e.unit),
                ("支持条件", &e.support_condition),
                ("反驳条件", &e.falsifier),
                ("不可判定条件", &e.inconclusive_condition),
            ] {
                nonempty(value, name)?;
            }
            if e.seeds.is_empty() {
                return Err(AppError::new("missing_seeds", "实验必须明确随机数设置"));
            }
            validate_execution_parameters(&e.parameters)?;
        }
        if covered != known {
            return Err(AppError::new(
                "incomplete_claim_map",
                "尚有重要理论主张没有对应验证实验",
            ));
        }
        Ok(())
    }
}

pub fn normalize_quote(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn nonempty(value: &str, name: &str) -> AppResult<()> {
    if value.trim().is_empty() {
        Err(AppError::new(
            "incomplete_science",
            format!("{name}不能为空"),
        ))
    } else {
        Ok(())
    }
}
