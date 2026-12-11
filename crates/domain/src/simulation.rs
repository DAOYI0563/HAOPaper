use crate::{AppError, AppResult, ObjectRef, RuntimeProfile};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobOwner {
    pub run_id: String,
    pub instance_id: String,
    pub generation: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeFile {
    pub path: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimulationCode {
    pub language: String,
    pub entrypoint: String,
    pub files: Vec<CodeFile>,
    pub dependencies: Vec<String>,
    pub required_toolboxes: Vec<String>,
    pub test_entrypoint: String,
    pub baseline_implementations: Vec<BaselineImplementation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BaselineImplementation {
    pub id: String,
    pub paper_ref: ObjectRef,
    pub source_kind: String,
    pub source_url: Option<String>,
    pub upstream_version: Option<String>,
    pub implementation_path: String,
    pub entry_symbol: Option<String>,
    pub local_changes: Vec<String>,
    pub reimplementation_basis: Vec<String>,
    pub missing_materials: Vec<String>,
    pub execution_state: String,
    pub reproduction_state: String,
    pub comparison_conditions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimulationPlan {
    pub theory_ref: ObjectRef,
    pub experiment_ref: ObjectRef,
    pub purpose: String,
    pub language: String,
    pub target_id: String,
    pub runtime_profile_id: String,
    pub parameter_space: Value,
    pub seeds: Vec<u64>,
    pub experiments: Vec<String>,
    pub metrics: Vec<MetricDefinition>,
    pub expected_outputs: Vec<String>,
    pub dependencies: Vec<String>,
    pub required_toolboxes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricDefinition {
    pub name: String,
    pub unit: String,
    pub definition: String,
    pub direction: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimulationManifest {
    pub contract_version: u32,
    pub id: String,
    pub project_id: String,
    pub run_id: String,
    pub attempt_id: String,
    pub research_revision: u32,
    pub theory_ref: ObjectRef,
    pub experiment_ref: ObjectRef,
    pub code_ref: ObjectRef,
    pub git_commit: Option<String>,
    pub purpose: String,
    pub proof_obligation_refs: Vec<String>,
    pub language: String,
    pub target_id: String,
    pub runtime_profile_id: String,
    pub runtime_version: String,
    pub executable: String,
    pub uv_executable: Option<String>,
    pub environment_directory: String,
    pub environment_setup_revision: u32,
    pub dependencies: Vec<String>,
    pub dependency_snapshot: String,
    pub required_toolboxes: Vec<String>,
    pub entrypoint: String,
    pub test_entrypoint: String,
    pub parameter_space: Value,
    pub seeds: Vec<u64>,
    pub baseline_implementations: Vec<BaselineImplementation>,
    pub shards: Vec<SimulationShard>,
    pub metrics: Vec<MetricDefinition>,
    pub cpu: u32,
    pub memory_mb: u64,
    pub gpu_devices: Vec<String>,
    pub expected_outputs: Vec<String>,
    pub operation_timeout_seconds: u64,
    pub heartbeat_seconds: u64,
    pub result_schema: u32,
    pub owner: JobOwner,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimulationShard {
    pub id: String,
    pub seed: u64,
    pub parameters: Value,
    pub experiment_id: String,
    pub baseline: Option<String>,
}

impl SimulationCode {
    pub fn validate(&mut self) -> AppResult<()> {
        if !["python", "matlab"].contains(&self.language.as_str()) {
            return Err(AppError::new(
                "invalid_language",
                "仿真仅支持 Python 或 MATLAB",
            ));
        }
        let mut paths = BTreeSet::new();
        for file in &self.files {
            relative_path(&file.path).map_err(|error| {
                AppError::new(
                    "invalid_code_file",
                    format!("代码文件路径 {:?} 无效：{}", file.path, error.message),
                )
            })?;
            if !paths.insert(&file.path) || file.content.trim().is_empty() {
                return Err(AppError::new("invalid_code_file", "代码文件重复或内容为空"));
            }
        }
        if !paths.contains(&self.entrypoint) || !paths.contains(&self.test_entrypoint) {
            return Err(AppError::new(
                "missing_entrypoint",
                "仿真入口或测试入口文件不存在",
            ));
        }
        for baseline in &mut self.baseline_implementations {
            // Accept the common "path::symbol" form: split it into the code file
            // path (still validated as a real relative file in the bundle) and
            // record the symbol in entry_symbol. A bare "path" keeps None.
            let (file_path, entry_symbol) = match baseline.implementation_path.split_once("::") {
                Some((file, sym)) => (file.to_string(), Some(sym.to_string())),
                None => (baseline.implementation_path.clone(), None),
            };
            baseline.entry_symbol = entry_symbol;
            if let Some(sym) = &baseline.entry_symbol {
                if sym.is_empty() {
                    return Err(AppError::new(
                        "missing_baseline",
                        format!(
                            "基线 {:?} 的实现路径 {:?} 无效：entry_symbol 不能为空",
                            baseline.id, baseline.implementation_path
                        ),
                    ));
                }
            }
            relative_path(&file_path).map_err(|error| {
                AppError::new(
                    "missing_baseline",
                    format!(
                        "基线 {:?} 的实现路径 {:?} 无效：{}；implementation_path 必须是代码文件路径（可选 ::entry_symbol）",
                        baseline.id, baseline.implementation_path, error.message
                    ),
                )
            })?;
            if !paths.contains(&file_path) {
                return Err(AppError::new(
                    "missing_baseline",
                    format!(
                        "基线 {:?} 的实现文件 {:?}（来自路径 {:?}）不在代码包内",
                        baseline.id, file_path, baseline.implementation_path
                    ),
                ));
            }
            if !["author_code", "paper_reimplementation", "third_party"]
                .contains(&baseline.source_kind.as_str())
            {
                return Err(AppError::new(
                    "invalid_baseline_source",
                    "基线实现来源未明确",
                ));
            }
            if baseline.source_kind == "paper_reimplementation"
                && baseline.reimplementation_basis.is_empty()
            {
                return Err(AppError::new(
                    "missing_reimplementation_basis",
                    "论文重实现缺少公式或算法依据",
                ));
            }
        }
        Ok(())
    }
}

impl SimulationManifest {
    pub fn validate(&self) -> AppResult<()> {
        for id in [&self.id, &self.project_id, &self.run_id, &self.attempt_id] {
            stable_id(id)?;
        }
        if self.contract_version != crate::CONTRACT_VERSION || self.result_schema != 1 {
            return Err(AppError::new(
                "unsupported_manifest",
                "不支持的仿真合同版本",
            ));
        }
        if self.owner.run_id != self.run_id || self.owner.generation == 0 {
            return Err(AppError::new("invalid_owner", "作业控制权与运行身份不一致"));
        }
        if !["python", "matlab"].contains(&self.language.as_str())
            || !["exploration", "validation"].contains(&self.purpose.as_str())
        {
            return Err(AppError::new("invalid_manifest", "仿真语言或目的无效"));
        }
        if self.cpu == 0 || self.memory_mb == 0 || self.shards.is_empty() || self.seeds.is_empty() {
            return Err(AppError::new(
                "invalid_resources",
                "仿真资源、分片或随机种子缺失",
            ));
        }
        if self.executable.trim().is_empty()
            || self.runtime_version.trim().is_empty()
            || self.dependency_snapshot.trim().is_empty()
        {
            return Err(AppError::new(
                "unverified_environment",
                "运行环境与依赖快照尚未核实",
            ));
        }
        relative_path(&self.entrypoint)?;
        relative_path(&self.test_entrypoint)?;
        for file in &self.expected_outputs {
            relative_path(file)?;
        }
        let mut shards = BTreeSet::new();
        for shard in &self.shards {
            stable_id(&shard.id)?;
            if !shards.insert(&shard.id) {
                return Err(AppError::new("duplicate_shard", "分片标识重复"));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Submitted,
    Queued,
    Running,
    Succeeded,
    Failed,
    CancelRequested,
    Cancelled,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobReceipt {
    pub contract_version: u32,
    pub manifest_id: String,
    pub run_id: String,
    pub attempt_id: String,
    pub shard_id: String,
    pub owner: JobOwner,
    pub backend: String,
    pub scheduler_id: Option<String>,
    pub state: JobStatus,
    pub supervisor_pid: Option<u32>,
    pub process_pid: Option<u32>,
    pub process_start: Option<String>,
    pub boot_id: String,
    pub submitted_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub heartbeat_at: String,
    pub exit_code: Option<i32>,
    pub elapsed_seconds: f64,
    pub error: Option<String>,
    pub output_directory: String,
    pub artifacts: Vec<OutputFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutputFile {
    pub path: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShardResult {
    pub schema_version: u32,
    pub run_id: String,
    pub attempt_id: String,
    pub shard_id: String,
    pub seed: u64,
    pub parameters: Value,
    pub metrics: Vec<MetricResult>,
    pub files: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricResult {
    pub name: String,
    pub unit: String,
    pub value: Option<f64>,
    pub standard_error: Option<f64>,
    pub sample_count: Option<u64>,
    pub method: String,
    pub conditions: Value,
}

impl ShardResult {
    pub fn validate(
        &self,
        manifest: &SimulationManifest,
        shard: &SimulationShard,
    ) -> AppResult<()> {
        if self.schema_version != manifest.result_schema
            || self.run_id != manifest.run_id
            || self.attempt_id != manifest.attempt_id
            || self.shard_id != shard.id
            || self.seed != shard.seed
            || self.parameters != shard.parameters
        {
            return Err(AppError::new(
                "result_identity_mismatch",
                "结果身份、随机种子或输入条件与冻结配置不一致",
            ));
        }
        if self.metrics.is_empty() {
            return Err(AppError::new("empty_metrics", "结果没有指标记录"));
        }
        let missing = manifest
            .metrics
            .iter()
            .filter(|definition| {
                !self
                    .metrics
                    .iter()
                    .any(|metric| metric.name == definition.name)
            })
            .map(|definition| definition.name.as_str())
            .collect::<Vec<_>>();
        if !missing.is_empty() {
            return Err(AppError::new(
                "missing_metrics",
                format!(
                    "结果缺少冻结指标：{}。每个分片都必须保留完整指标结构，未取得的数值用 null 表示",
                    missing.join("、")
                ),
            ));
        }
        let mut issues = Vec::new();
        for metric in &self.metrics {
            let definition = manifest
                .metrics
                .iter()
                .find(|m| m.name == metric.name)
                .ok_or_else(|| AppError::new("unknown_metric", "结果包含未冻结的指标"))?;
            if definition.unit != metric.unit {
                issues.push(format!(
                    "{} unit 必须为 {:?}（实际为 {:?}）",
                    metric.name, definition.unit, metric.unit
                ));
            }
            if metric.value.is_some_and(|x| !x.is_finite()) {
                issues.push(format!("{} value 非有限数值", metric.name));
            }
            if metric
                .standard_error
                .is_some_and(|x| !x.is_finite() || x < 0.0)
            {
                issues.push(format!("{} standard_error 无效", metric.name));
            }
        }
        if !issues.is_empty() {
            let shown = issues.iter().take(5).cloned().collect::<Vec<_>>().join("；");
            let suffix = if issues.len() > 5 {
                format!("（共 {} 项）", issues.len())
            } else {
                String::new()
            };
            return Err(AppError::new(
                "invalid_metric",
                format!("指标单位或数值无效：{shown}{suffix}"),
            ));
        }
        for path in &self.files {
            relative_path(path)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComputeHealth {
    pub target_id: String,
    pub os: String,
    pub architecture: String,
    pub account: String,
    pub home: String,
    pub cpu_count: u32,
    pub memory_available_mb: Option<u64>,
    pub disk_available_mb: Option<u64>,
    pub gpu_status: String,
    pub scheduler_available: bool,
    pub runtimes: BTreeMap<String, String>,
    #[serde(default)]
    pub runtime_profiles: Vec<RuntimeProfile>,
    pub checked_at: String,
}

pub fn stable_id(id: &str) -> AppResult<()> {
    uuid::Uuid::parse_str(id)
        .map(|_| ())
        .map_err(|_| AppError::new("invalid_id", "任务身份必须为稳定 UUID"))
}
pub fn relative_path(path: &str) -> AppResult<()> {
    if path.is_empty()
        || path.starts_with('/')
        || path.contains('\\')
        || path.contains(':')
        || path
            .split('/')
            .any(|p| p == ".." || p == "." || p.is_empty())
        || path.chars().any(char::is_control)
    {
        return Err(AppError::new(
            "invalid_relative_path",
            "文件路径必须位于任务目录内",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn metric_unit_mismatch_names_metric_and_frozen_unit() {
        let run_id = crate::new_id();
        let attempt_id = crate::new_id();
        let shard_id = crate::new_id();
        let manifest = SimulationManifest {
            contract_version: crate::CONTRACT_VERSION,
            id: crate::new_id(),
            project_id: crate::new_id(),
            run_id: run_id.clone(),
            attempt_id: attempt_id.clone(),
            research_revision: 1,
            theory_ref: ObjectRef { id: crate::new_id(), revision: 1 },
            experiment_ref: ObjectRef { id: crate::new_id(), revision: 1 },
            code_ref: ObjectRef { id: crate::new_id(), revision: 1 },
            git_commit: None,
            purpose: "exploration".into(),
            proof_obligation_refs: vec![],
            language: "python".into(),
            target_id: "t".into(),
            runtime_profile_id: "p".into(),
            runtime_version: "3.13".into(),
            executable: "python".into(),
            uv_executable: None,
            environment_directory: "/env".into(),
            environment_setup_revision: 1,
            dependencies: vec![],
            dependency_snapshot: "ok".into(),
            required_toolboxes: vec![],
            entrypoint: "main.py".into(),
            test_entrypoint: "test_model.py".into(),
            parameter_space: json!({}),
            seeds: vec![1],
            baseline_implementations: vec![],
            shards: vec![SimulationShard {
                id: shard_id.clone(),
                seed: 1,
                parameters: json!({}),
                experiment_id: "smoke".into(),
                baseline: None,
            }],
            metrics: vec![MetricDefinition {
                name: "awgn_ber_at_ref".into(),
                unit: "dimensionless".into(),
                definition: "BER".into(),
                direction: "minimize".into(),
            }],
            cpu: 1,
            memory_mb: 128,
            gpu_devices: vec![],
            expected_outputs: vec![],
            operation_timeout_seconds: 10,
            heartbeat_seconds: 1,
            result_schema: 1,
            owner: JobOwner { run_id: run_id.clone(), instance_id: crate::new_id(), generation: 1 },
        };
        let result = ShardResult {
            schema_version: 1,
            run_id,
            attempt_id,
            shard_id,
            seed: 1,
            parameters: json!({}),
            metrics: vec![MetricResult {
                name: "awgn_ber_at_ref".into(),
                unit: "dB".into(),
                value: Some(0.0037),
                standard_error: None,
                sample_count: Some(100),
                method: "primary".into(),
                conditions: json!({"split": "smoke"}),
            }],
            files: vec![],
            notes: vec![],
        };
        let err = result.validate(&manifest, &manifest.shards[0]).unwrap_err();
        assert!(err.message.contains("awgn_ber_at_ref"), "{}", err.message);
        assert!(err.message.contains("dimensionless"), "{}", err.message);
        assert!(err.message.contains("dB"), "{}", err.message);
    }
}
