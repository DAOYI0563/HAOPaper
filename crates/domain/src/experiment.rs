//! Deterministic descriptive statistics over persisted experiment records.
//!
//! A seed is the replication unit. Within-shard standard errors are retained as
//! provenance, never added to between-seed variance. Intervals require explicit
//! `conditions.independent_seeds = true` and either `normal_seed_means = true`
//! (Student t) or at least 30 independent seeds (asymptotic normal approximation).
//! These flags are assumptions supplied by the experiment, not verified facts.
use crate::{MetricResult, ObjectRef, Record, ShardResult, SimulationManifest};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExperimentCheck {
    pub code: String,
    pub message: String,
    pub blocking: bool,
    pub sources: Vec<ObjectRef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ExperimentAnalysis {
    pub experiments: Vec<ExperimentSummary>,
    pub checks: Vec<ExperimentCheck>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExperimentSummary {
    pub manifest_id: String,
    pub project_id: String,
    pub run_id: String,
    pub attempt_id: String,
    pub research_revision: u32,
    pub purpose: String,
    pub experiment_id: String,
    pub baseline: Option<String>,
    pub parameters: Value,
    pub expected_seeds: Vec<u64>,
    pub observed_seeds: Vec<u64>,
    pub missing_seeds: Vec<u64>,
    pub expected_shards: usize,
    pub completed_shards: usize,
    pub metrics: Vec<ExperimentMetricSummary>,
    pub sources: Vec<ObjectRef>,
    pub checks: Vec<ExperimentCheck>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExperimentMetricSummary {
    pub name: String,
    pub unit: String,
    pub direction: String,
    pub conditions: Value,
    pub method: String,
    pub seed_count: usize,
    /// Sum of reported within-shard samples, not the replication count.
    pub sample_count: Option<u64>,
    /// Equal-weight mean of unique seed estimates; never sample-weighted.
    pub mean: Option<f64>,
    pub seed_standard_error: Option<f64>,
    pub confidence_interval: Option<ExperimentInterval>,
    pub interval_unavailable_reason: Option<String>,
    pub observations: Vec<ExperimentObservation>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExperimentInterval {
    pub level: f64,
    pub lower: f64,
    pub upper: f64,
    pub method: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExperimentObservation {
    pub seed: u64,
    pub value: Option<f64>,
    pub standard_error: Option<f64>,
    pub sample_count: Option<u64>,
    pub source: ObjectRef,
}

fn reference(record: &Record) -> ObjectRef {
    ObjectRef {
        id: record.id.clone(),
        revision: record.revision,
    }
}
fn check(
    code: &str,
    message: impl Into<String>,
    blocking: bool,
    sources: Vec<ObjectRef>,
) -> ExperimentCheck {
    ExperimentCheck {
        code: code.into(),
        message: message.into(),
        blocking,
        sources,
    }
}
/// Canonical JSON text, independent of object insertion order.
pub fn experiment_parameter_key(value: &Value) -> String {
    fn ordered(value: &Value) -> Value {
        match value {
            Value::Object(map) => Value::Object(
                map.iter()
                    .map(|(k, v)| (k.clone(), ordered(v)))
                    .collect::<BTreeMap<_, _>>()
                    .into_iter()
                    .collect(),
            ),
            Value::Array(items) => Value::Array(items.iter().map(ordered).collect()),
            other => other.clone(),
        }
    }
    ordered(value).to_string()
}

/// Analyze all supplied records without I/O, random sampling, clocks or mutation.
/// Revisions of the same record are collapsed to the newest; runs, attempts,
/// baselines and parameter cells are never pooled. Duplicate shard identities
/// are rejected rather than counted twice. Callers must supply complete records.
pub fn analyze_experiments(records: &[Record]) -> ExperimentAnalysis {
    let mut analysis = ExperimentAnalysis::default();
    let mut latest = BTreeMap::<(String, String), &Record>::new();
    let mut conflicting_records = BTreeSet::new();
    for record in records {
        let key = (record.project_id.clone(), record.id.clone());
        match latest.get(&key) {
            Some(old) if old.revision > record.revision => (),
            Some(old) if old.revision == record.revision => {
                if experiment_parameter_key(&old.body) != experiment_parameter_key(&record.body) {
                    conflicting_records.insert(record.project_id.clone());
                    analysis.checks.push(check(
                        "conflicting_record",
                        "同一记录版本存在不同内容",
                        true,
                        vec![reference(record)],
                    ));
                }
                // Stable even when conflicting equal revisions arrive in another order.
                if experiment_parameter_key(&record.body) < experiment_parameter_key(&old.body) {
                    latest.insert(key, record);
                }
            }
            _ => {
                latest.insert(key, record);
            }
        }
    }
    type ManifestKey = (String, String, String, String);
    let mut manifests = BTreeMap::<ManifestKey, (SimulationManifest, Vec<ObjectRef>, bool)>::new();
    let mut results = Vec::<(&Record, Option<String>, ShardResult)>::new();
    for record in latest.values().copied() {
        let manifest_value = match record.kind.as_str() {
            "simulation_manifest" => Some(record.body.get("manifest").unwrap_or(&record.body)),
            "simulation_result" => record.body.get("manifest"),
            _ => None,
        };
        if let Some(value) = manifest_value {
            match serde_json::from_value::<SimulationManifest>(value.clone()) {
                Ok(manifest) => {
                    let key = (
                        record.project_id.clone(),
                        manifest.id.clone(),
                        manifest.run_id.clone(),
                        manifest.attempt_id.clone(),
                    );
                    let invalid_scope = manifest.project_id != record.project_id
                        || record
                            .run_id
                            .as_ref()
                            .is_some_and(|id| id != &manifest.run_id);
                    if invalid_scope {
                        analysis.checks.push(check(
                            "manifest_identity",
                            "冻结配置的项目或运行身份与来源不一致",
                            true,
                            vec![reference(record)],
                        ));
                    }
                    if let Some((previous, sources, conflict)) = manifests.get_mut(&key) {
                        sources.push(reference(record));
                        if serde_json::to_value(&*previous).ok()
                            != serde_json::to_value(&manifest).ok()
                        {
                            *conflict = true;
                            analysis.checks.push(check(
                                "conflicting_manifest",
                                "相同冻结配置身份存在不同内容",
                                true,
                                sources.clone(),
                            ));
                        }
                    } else {
                        manifests.insert(key, (manifest, vec![reference(record)], invalid_scope));
                    }
                }
                Err(error) => analysis.checks.push(check(
                    "malformed_manifest",
                    format!("冻结配置无法解析：{error}"),
                    true,
                    vec![reference(record)],
                )),
            }
        }
        if record.kind == "simulation_shard" || record.kind == "shard_result" {
            match serde_json::from_value::<ShardResult>(
                record.body.get("result").unwrap_or(&record.body).clone(),
            ) {
                Ok(result) => results.push((
                    record,
                    record
                        .body
                        .get("manifest_id")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    result,
                )),
                Err(error) => analysis.checks.push(check(
                    "malformed_shard",
                    format!("分片结果无法解析：{error}"),
                    true,
                    vec![reference(record)],
                )),
            }
        }
    }
    let mut matched = BTreeSet::new();
    for ((project_id, _, _, _), (manifest, sources, manifest_conflict)) in &mut manifests {
        sources.sort();
        sources.dedup();
        let mut cells = BTreeMap::<(String, Option<String>, String), Vec<_>>::new();
        for shard in &manifest.shards {
            cells
                .entry((
                    shard.experiment_id.clone(),
                    shard.baseline.clone(),
                    experiment_parameter_key(&shard.parameters),
                ))
                .or_default()
                .push(shard);
        }
        if manifest.shards.is_empty() {
            analysis.checks.push(check(
                "missing_shards",
                "冻结配置没有分片",
                true,
                sources.clone(),
            ));
        }
        let mut seen_ids = BTreeSet::new();
        let duplicate_ids = manifest
            .shards
            .iter()
            .any(|shard| !seen_ids.insert(&shard.id));
        for ((experiment_id, baseline, _), shards) in cells {
            let mut summary = ExperimentSummary {
                manifest_id: manifest.id.clone(),
                project_id: project_id.clone(),
                run_id: manifest.run_id.clone(),
                attempt_id: manifest.attempt_id.clone(),
                research_revision: manifest.research_revision,
                purpose: manifest.purpose.clone(),
                experiment_id,
                baseline,
                parameters: shards[0].parameters.clone(),
                expected_seeds: manifest.seeds.clone(),
                observed_seeds: vec![],
                missing_seeds: vec![],
                expected_shards: shards.len(),
                completed_shards: 0,
                metrics: vec![],
                sources: sources.clone(),
                checks: vec![],
            };
            summary.expected_seeds.sort();
            summary.expected_seeds.dedup();
            if conflicting_records.contains(project_id) {
                summary.checks.push(check(
                    "conflicting_record",
                    "项目记录存在相同版本的内容冲突，暂不计算区间",
                    true,
                    sources.clone(),
                ));
            }
            if summary.expected_seeds.is_empty() {
                summary.checks.push(check(
                    "missing_seeds",
                    "冻结配置没有声明随机种子",
                    true,
                    sources.clone(),
                ));
            }
            if summary.expected_seeds.len() != manifest.seeds.len()
                || duplicate_ids
                || *manifest_conflict
            {
                summary.checks.push(check(
                    "ambiguous_manifest",
                    "冻结配置存在重复种子、分片标识或身份冲突",
                    true,
                    sources.clone(),
                ));
            }
            let mut by_metric = BTreeMap::<String, Vec<(u64, MetricResult, ObjectRef)>>::new();
            let mut seen_seeds = BTreeSet::new();
            for shard in shards {
                if !seen_seeds.insert(shard.seed) {
                    summary.checks.push(check(
                        "duplicate_seed",
                        format!("种子 {} 在同一参数单元重复，不能视为独立重复", shard.seed),
                        true,
                        sources.clone(),
                    ));
                }
                if !summary.expected_seeds.contains(&shard.seed) {
                    summary.checks.push(check(
                        "undeclared_seed",
                        format!("分片种子 {} 未在冻结配置声明", shard.seed),
                        true,
                        sources.clone(),
                    ));
                }
                let candidates = results
                    .iter()
                    .enumerate()
                    .filter(|(_, (record, manifest_id, result))| {
                        record.project_id == *project_id
                            && result.run_id == manifest.run_id
                            && result.attempt_id == manifest.attempt_id
                            && result.shard_id == shard.id
                            && manifest_id.as_ref().is_none_or(|id| id == &manifest.id)
                    })
                    .collect::<Vec<_>>();
                for (index, _) in &candidates {
                    matched.insert(*index);
                }
                if candidates.len() != 1 {
                    summary.checks.push(check(
                        if candidates.is_empty() {
                            "incomplete_shards"
                        } else {
                            "duplicate_shard"
                        },
                        format!(
                            "分片 {} 有 {} 份结果，应为 1 份",
                            shard.id,
                            candidates.len()
                        ),
                        true,
                        candidates
                            .iter()
                            .map(|(_, (record, _, _))| reference(record))
                            .chain(sources.clone())
                            .collect(),
                    ));
                    continue;
                }
                let (_, (record, _, result)) = candidates[0];
                let source = reference(record);
                summary.sources.push(source.clone());
                if result.schema_version != manifest.result_schema
                    || result.seed != shard.seed
                    || result.parameters != shard.parameters
                    || record
                        .run_id
                        .as_ref()
                        .is_some_and(|id| id != &result.run_id)
                    || record
                        .body
                        .get("receipt")
                        .and_then(|r| r.get("state"))
                        .and_then(Value::as_str)
                        .is_some_and(|s| s != "succeeded")
                {
                    summary.checks.push(check(
                        "shard_identity",
                        format!("分片 {} 的身份、输入或成功回执不匹配", shard.id),
                        true,
                        vec![source],
                    ));
                    continue;
                }
                summary.completed_shards += 1;
                summary.observed_seeds.push(result.seed);
                let mut metric_names = BTreeSet::new();
                for metric in &result.metrics {
                    if !metric_names.insert(&metric.name) {
                        summary.checks.push(check(
                            "duplicate_metric",
                            format!("分片 {} 指标 {} 重复", shard.id, metric.name),
                            true,
                            vec![source.clone()],
                        ));
                    }
                    if !manifest
                        .metrics
                        .iter()
                        .any(|definition| definition.name == metric.name)
                    {
                        summary.checks.push(check(
                            "unknown_metric",
                            format!("指标 {} 未冻结", metric.name),
                            true,
                            vec![source.clone()],
                        ));
                    }
                    by_metric.entry(metric.name.clone()).or_default().push((
                        result.seed,
                        metric.clone(),
                        source.clone(),
                    ));
                }
                for definition in &manifest.metrics {
                    if !metric_names.contains(&definition.name) {
                        summary.checks.push(check(
                            "missing_metric",
                            format!("分片 {} 缺少指标 {}", shard.id, definition.name),
                            true,
                            vec![source.clone()],
                        ));
                    }
                }
            }
            summary.observed_seeds.sort();
            summary.observed_seeds.dedup();
            summary.missing_seeds = summary
                .expected_seeds
                .iter()
                .filter(|seed| !summary.observed_seeds.contains(seed))
                .copied()
                .collect();
            if !summary.missing_seeds.is_empty() {
                summary.checks.push(check(
                    "missing_seeds",
                    format!("缺少随机种子 {:?}", summary.missing_seeds),
                    true,
                    sources.clone(),
                ));
            }
            let mut definitions = BTreeSet::new();
            for definition in &manifest.metrics {
                if !definitions.insert(&definition.name) {
                    summary.checks.push(check(
                        "duplicate_metric_definition",
                        format!("指标定义 {} 重复", definition.name),
                        true,
                        sources.clone(),
                    ));
                }
            }
            if manifest.metrics.is_empty() {
                summary.checks.push(check(
                    "missing_metrics",
                    "冻结配置没有指标定义",
                    true,
                    sources.clone(),
                ));
            }
            for definition in &manifest.metrics {
                let values = by_metric.remove(&definition.name).unwrap_or_default();
                let metric = summarize_metric(definition, values, &mut summary.checks);
                summary.metrics.push(metric);
            }
            // A cell with missing/ambiguous evidence cannot support an interval.
            if summary.checks.iter().any(|c| c.blocking) {
                for metric in &mut summary.metrics {
                    metric.confidence_interval = None;
                    metric.interval_unavailable_reason =
                        Some("数据完整性或可比条件检查未通过".into());
                }
            }
            summary.sources.sort();
            summary.sources.dedup();
            summary.checks.sort_by(|a, b| {
                (&a.code, &a.message, &a.sources).cmp(&(&b.code, &b.message, &b.sources))
            });
            analysis.experiments.push(summary);
        }
    }
    for (index, (record, _, _)) in results.iter().enumerate() {
        if !matched.contains(&index) {
            analysis.checks.push(check(
                "orphan_shard",
                "分片没有匹配的冻结配置、运行或尝试",
                true,
                vec![reference(record)],
            ));
        }
    }
    analysis
        .checks
        .sort_by(|a, b| (&a.code, &a.message, &a.sources).cmp(&(&b.code, &b.message, &b.sources)));
    analysis.checks.dedup();
    analysis
}

fn summarize_metric(
    definition: &crate::MetricDefinition,
    mut values: Vec<(u64, MetricResult, ObjectRef)>,
    checks: &mut Vec<ExperimentCheck>,
) -> ExperimentMetricSummary {
    values.sort_by(|a, b| (a.0, &a.2).cmp(&(b.0, &b.2)));
    let sources = values.iter().map(|v| v.2.clone()).collect::<Vec<_>>();
    let first = values.first().map(|v| &v.1);
    let conditions = first.map(|m| m.conditions.clone()).unwrap_or(Value::Null);
    let method = first.map(|m| m.method.clone()).unwrap_or_default();
    let direction_valid = ["minimize", "maximize", "none"].contains(&definition.direction.as_str());
    if !direction_valid {
        checks.push(check(
            "metric_direction",
            format!(
                "指标 {} 的方向必须为 minimize / maximize / none",
                definition.name
            ),
            true,
            sources.clone(),
        ));
    }
    let units_valid = values.iter().all(|(_, m, _)| m.unit == definition.unit);
    if !units_valid {
        checks.push(check(
            "metric_units",
            format!(
                "指标 {} 与冻结单位 {} 不一致",
                definition.name, definition.unit
            ),
            true,
            sources.clone(),
        ));
    }
    let comparable = values
        .iter()
        .all(|(_, m, _)| m.conditions == conditions && m.method == method);
    if !comparable {
        checks.push(check(
            "metric_conditions",
            format!("指标 {} 的方法或比较条件不一致，未合并", definition.name),
            true,
            sources.clone(),
        ));
    }
    let conditions_present =
        conditions.as_object().is_some_and(|c| !c.is_empty()) && !method.trim().is_empty();
    if !conditions_present {
        checks.push(check(
            "missing_conditions",
            format!("指标 {} 缺少结构化条件或估计方法", definition.name),
            true,
            sources.clone(),
        ));
    }
    let finite = values.iter().all(|(_, m, _)| {
        m.value.is_some_and(f64::is_finite)
            && m.standard_error
                .is_none_or(|se| se.is_finite() && se >= 0.0)
    });
    if !finite && !values.is_empty() {
        checks.push(check(
            "nonfinite_metric",
            format!("指标 {} 有缺失或非有限值，或标准误无效", definition.name),
            true,
            sources.clone(),
        ));
    }
    let samples_present = !values.is_empty()
        && values
            .iter()
            .all(|(_, m, _)| m.sample_count.is_some_and(|n| n > 0));
    if !samples_present {
        checks.push(check(
            "missing_sample_count",
            format!("指标 {} 未报告正样本数", definition.name),
            true,
            sources.clone(),
        ));
    }
    let unique = values.iter().map(|v| v.0).collect::<BTreeSet<_>>().len() == values.len();
    let valid =
        finite && units_valid && comparable && unique && direction_valid && !values.is_empty();
    // Scale before summation to avoid overflow when all observations are finite.
    let scale = values
        .iter()
        .filter_map(|v| v.1.value)
        .fold(0.0_f64, |a, b| a.max(b.abs()));
    let n = values.len();
    let mean = valid
        .then(|| {
            if scale == 0.0 {
                0.0
            } else {
                values
                    .iter()
                    .map(|v| v.1.value.unwrap() / scale / n as f64)
                    .sum::<f64>()
                    * scale
            }
        })
        .filter(|m| m.is_finite());
    let se = mean.and_then(|_| {
        if n < 2 {
            return None;
        }
        if scale == 0.0 {
            return Some(0.0);
        }
        let normalized_mean = values
            .iter()
            .map(|v| v.1.value.unwrap() / scale / n as f64)
            .sum::<f64>();
        let variance = values
            .iter()
            .map(|v| (v.1.value.unwrap() / scale - normalized_mean).powi(2))
            .sum::<f64>()
            / (n - 1) as f64;
        let se = (variance / n as f64).sqrt() * scale;
        se.is_finite().then_some(se)
    });
    let independent = conditions.get("independent_seeds").and_then(Value::as_bool) == Some(true);
    let normal = conditions.get("normal_seed_means").and_then(Value::as_bool) == Some(true);
    let mut reason = if n < 2 {
        Some("至少需要两个独立随机种子".to_string())
    } else if !independent {
        Some("未明确声明随机种子相互独立".into())
    } else if !normal && n < 30 {
        Some("少于 30 个种子，且未声明种子估计量近似正态".into())
    } else if !samples_present || !conditions_present || !valid {
        Some("样本数、单位、数值或比较条件不支持区间".into())
    } else {
        None
    };
    let interval = if reason.is_none() {
        mean.zip(se).and_then(|(mean, se)| {
            let critical = if normal {
                student_t_975(n - 1)
            } else {
                1.959_963_984_540_054
            };
            let lower = mean - critical * se;
            let upper = mean + critical * se;
            (lower.is_finite() && upper.is_finite()).then(|| ExperimentInterval {
                level: 0.95,
                lower,
                upper,
                method: if normal {
                    "Student t, independent normal seed estimates"
                } else {
                    "asymptotic normal, >=30 independent seed estimates"
                }
                .into(),
            })
        })
    } else {
        None
    };
    if interval.is_none() && reason.is_none() {
        reason = Some("数值范围不足以稳定计算置信区间".into());
    }
    ExperimentMetricSummary {
        name: definition.name.clone(),
        unit: definition.unit.clone(),
        direction: definition.direction.clone(),
        conditions,
        method,
        seed_count: values.iter().map(|v| v.0).collect::<BTreeSet<_>>().len(),
        sample_count: if samples_present {
            values
                .iter()
                .try_fold(0_u64, |sum, v| sum.checked_add(v.1.sample_count.unwrap()))
        } else {
            None
        },
        mean,
        seed_standard_error: se,
        confidence_interval: interval,
        interval_unavailable_reason: reason,
        observations: values
            .into_iter()
            .map(|(seed, m, source)| ExperimentObservation {
                seed,
                value: m.value.filter(|v| v.is_finite()),
                standard_error: m.standard_error.filter(|v| v.is_finite() && *v >= 0.0),
                sample_count: m.sample_count,
                source,
            })
            .collect(),
    }
}

// Exact tabulated 97.5% quantiles through df=30; higher df use the df=30
// quantile, a conservative (wider) t interval rather than a normal shortcut.
fn student_t_975(df: usize) -> f64 {
    const T: [f64; 30] = [
        12.7062047364,
        4.3026527297,
        3.1824463053,
        2.7764451052,
        2.5705818356,
        2.4469118511,
        2.3646242516,
        2.3060041352,
        2.2621571629,
        2.2281388520,
        2.2009851601,
        2.1788128297,
        2.1603686565,
        2.1447866879,
        2.1314495456,
        2.1199052992,
        2.1098155778,
        2.1009220402,
        2.0930240544,
        2.0859634473,
        2.0796138447,
        2.0738730679,
        2.0686576104,
        2.0638985616,
        2.0595385528,
        2.0555294386,
        2.0518305165,
        2.0484071418,
        2.0452296421,
        2.0422724563,
    ];
    T[df.saturating_sub(1).min(29)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Applicability, EvidenceKind};
    use serde_json::json;

    fn record(id: &str, kind: &str, body: Value) -> Record {
        Record {
            id: id.into(),
            project_id: "p".into(),
            run_id: Some("run".into()),
            branch_id: None,
            revision: 1,
            research_revision: 1,
            kind: kind.into(),
            title: id.into(),
            body,
            evidence_kind: EvidenceKind::Simulation,
            applicability: Applicability::Current,
            source_refs: vec![],
            attempt_id: Some("attempt".into()),
            created_at: String::new(),
        }
    }
    fn fixture() -> Vec<Record> {
        let manifest = json!({
            "contract_version": 1, "id":"m", "project_id":"p", "run_id":"run", "attempt_id":"attempt", "research_revision":1,
            "theory_ref":{"id":"t","revision":1},"experiment_ref":{"id":"e","revision":1},"code_ref":{"id":"c","revision":1},
            "git_commit":null,"purpose":"validation","proof_obligation_refs":[],"language":"python","target_id":"local","runtime_profile_id":"r","runtime_version":"3","executable":"python","uv_executable":null,"environment_directory":"env","environment_setup_revision":1,"dependencies":[],"dependency_snapshot":"frozen","required_toolboxes":[],"entrypoint":"main.py","test_entrypoint":"test.py","parameter_space":{},"seeds":[1,2,3],"baseline_implementations":[],
            "shards":[{"id":"s1","seed":1,"parameters":{"snr":1},"experiment_id":"e","baseline":null},{"id":"s2","seed":2,"parameters":{"snr":1},"experiment_id":"e","baseline":null},{"id":"s3","seed":3,"parameters":{"snr":1},"experiment_id":"e","baseline":null}],
            "metrics":[{"name":"accuracy","unit":"ratio","definition":"mean accuracy","direction":"maximize"}],"cpu":1,"memory_mb":1,"gpu_devices":[],"expected_outputs":[],"operation_timeout_seconds":10,"heartbeat_seconds":1,"result_schema":1,"owner":{"run_id":"run","instance_id":"i","generation":1}
        });
        let mut records = vec![record("manifest", "simulation_manifest", manifest)];
        for seed in 1..=3 {
            records.push(record(&format!("r{seed}"), "simulation_shard", json!({"manifest_id":"m","result":{"schema_version":1,"run_id":"run","attempt_id":"attempt","shard_id":format!("s{seed}"),"seed":seed,"parameters":{"snr":1},"metrics":[{"name":"accuracy","unit":"ratio","value":seed as f64,"standard_error":999.0,"sample_count":100,"method":"sample_mean","conditions":{"independent_seeds":true,"normal_seed_means":true,"channel":"AWGN"}}],"files":[],"notes":[]}})));
        }
        records
    }
    fn metric(records: &[Record]) -> ExperimentMetricSummary {
        analyze_experiments(records).experiments[0].metrics[0].clone()
    }

    #[test]
    fn seed_statistics_use_student_t_without_double_counting_within_seed_se() {
        let records = fixture();
        let m = metric(&records);
        assert_eq!(m.mean, Some(2.0));
        assert!((m.seed_standard_error.unwrap() - 1.0_f64 / 3.0_f64.sqrt()).abs() < 1e-12);
        let ci = m.confidence_interval.unwrap();
        let half = 4.3026527297 / 3.0_f64.sqrt();
        assert!((ci.lower - (2.0 - half)).abs() < 1e-10);
        assert!((ci.upper - (2.0 + half)).abs() < 1e-10);
        assert_eq!(m.sample_count, Some(300));
    }
    #[test]
    fn incomplete_and_duplicate_shards_never_support_intervals() {
        let mut records = fixture();
        records.pop();
        let analysis = analyze_experiments(&records);
        assert_eq!(analysis.experiments[0].missing_seeds, vec![3]);
        assert!(
            analysis.experiments[0].metrics[0]
                .confidence_interval
                .is_none()
        );
        assert!(
            analysis.experiments[0]
                .checks
                .iter()
                .any(|c| c.code == "incomplete_shards")
        );
        let mut records = fixture();
        let mut duplicate = records[1].clone();
        duplicate.id = "duplicate".into();
        records.push(duplicate);
        let a = analyze_experiments(&records);
        assert!(
            a.experiments[0]
                .checks
                .iter()
                .any(|c| c.code == "duplicate_shard")
        );
        assert_eq!(a.experiments[0].metrics[0].seed_count, 2);
        assert!(a.experiments[0].metrics[0].confidence_interval.is_none());
    }
    #[test]
    fn missing_samples_and_unsupported_independence_do_not_invent_ci() {
        let mut records = fixture();
        records[1].body["result"]["metrics"][0]["sample_count"] = Value::Null;
        assert!(metric(&records).confidence_interval.is_none());
        assert!(
            analyze_experiments(&records).experiments[0]
                .checks
                .iter()
                .any(|c| c.code == "missing_sample_count")
        );
        let mut records = fixture();
        for r in &mut records[1..] {
            r.body["result"]["metrics"][0]["conditions"] = json!({"channel":"AWGN"});
        }
        let m = metric(&records);
        assert_eq!(m.mean, Some(2.0));
        assert!(m.confidence_interval.is_none());
    }
    #[test]
    fn unit_conditions_direction_and_missing_values_are_checked() {
        for (field, value, code) in [
            ("unit", json!("percent"), "metric_units"),
            (
                "conditions",
                json!({"channel":"fading"}),
                "metric_conditions",
            ),
            ("value", Value::Null, "nonfinite_metric"),
            ("standard_error", json!(-1), "nonfinite_metric"),
        ] {
            let mut records = fixture();
            records[1].body["result"]["metrics"][0][field] = value;
            let a = analyze_experiments(&records);
            assert!(
                a.experiments[0].checks.iter().any(|c| c.code == code),
                "{code}"
            );
            assert!(a.experiments[0].metrics[0].confidence_interval.is_none());
            assert!(a.experiments[0].metrics[0].mean.is_none());
        }
        let mut records = fixture();
        records[0].body["metrics"][0]["direction"] = json!("better");
        assert!(
            analyze_experiments(&records).experiments[0]
                .checks
                .iter()
                .any(|c| c.code == "metric_direction")
        );
    }
    #[test]
    fn order_revisions_and_embedded_manifests_do_not_double_count() {
        let mut records = fixture();
        let manifest = records[0].body.clone();
        records.push(record(
            "index",
            "simulation_result",
            json!({"manifest":manifest,"shards":[]}),
        ));
        let mut old = records[1].clone();
        old.revision = 0;
        old.body["result"]["metrics"][0]["value"] = json!(1000);
        records.push(old);
        let a = analyze_experiments(&records);
        records.reverse();
        assert_eq!(a, analyze_experiments(&records));
        assert_eq!(a.experiments.len(), 1);
        assert_eq!(a.experiments[0].metrics[0].mean, Some(2.0));
        assert_eq!(a.experiments[0].metrics[0].seed_count, 3);
    }
    #[test]
    fn attempts_parameters_and_baselines_stay_separate() {
        let mut records = fixture();
        for r in &mut records[2..] {
            r.body["result"]["attempt_id"] = json!("other");
        }
        let a = analyze_experiments(&records);
        assert_eq!(a.experiments[0].completed_shards, 1);
        assert_eq!(
            a.checks.iter().filter(|c| c.code == "orphan_shard").count(),
            2
        );
        let mut records = fixture();
        records[0].body["shards"][1]["baseline"] = json!("baseline");
        records[0].body["shards"][2]["parameters"] = json!({"snr":2});
        records[3].body["result"]["parameters"] = json!({"snr":2});
        let a = analyze_experiments(&records);
        assert_eq!(a.experiments.len(), 3);
        assert!(
            a.experiments
                .iter()
                .all(|e| e.metrics[0].confidence_interval.is_none())
        );
    }
    #[test]
    fn conflicting_record_versions_suppress_intervals_deterministically() {
        let mut records = fixture();
        let mut conflict = records[1].clone();
        conflict.body["result"]["metrics"][0]["value"] = json!(10);
        records.push(conflict);
        let forward = analyze_experiments(&records);
        records.reverse();
        assert_eq!(forward, analyze_experiments(&records));
        assert!(
            forward
                .checks
                .iter()
                .any(|c| c.code == "conflicting_record")
        );
        assert!(
            forward.experiments[0].metrics[0]
                .confidence_interval
                .is_none()
        );
    }

    #[test]
    fn small_seed_sets_need_distribution_assumptions_for_intervals() {
        let mut records = fixture();
        for r in &mut records[1..] {
            r.body["result"]["metrics"][0]["conditions"] = json!({"independent_seeds": true});
        }
        let m = metric(&records);
        assert_eq!(m.mean, Some(2.0));
        assert!(m.seed_standard_error.is_some());
        assert!(m.confidence_interval.is_none());
    }

    #[test]
    fn malformed_and_orphan_records_are_reported() {
        let records = vec![
            record("bad", "simulation_manifest", json!({})),
            fixture()[1].clone(),
        ];
        let a = analyze_experiments(&records);
        assert!(a.experiments.is_empty());
        assert!(a.checks.iter().any(|c| c.code == "malformed_manifest"));
        assert!(a.checks.iter().any(|c| c.code == "orphan_shard"));
    }
    #[test]
    fn raw_nonfinite_metrics_cannot_produce_statistics() {
        let definition = crate::MetricDefinition {
            name: "x".into(),
            unit: "ratio".into(),
            definition: "x".into(),
            direction: "minimize".into(),
        };
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut checks = Vec::new();
            let m = summarize_metric(
                &definition,
                vec![(
                    1,
                    MetricResult {
                        name: "x".into(),
                        unit: "ratio".into(),
                        value: Some(value),
                        standard_error: None,
                        sample_count: Some(10),
                        method: "mean".into(),
                        conditions: json!({"independent_seeds":true}),
                    },
                    ObjectRef {
                        id: "r".into(),
                        revision: 1,
                    },
                )],
                &mut checks,
            );
            assert!(m.mean.is_none());
            assert!(m.confidence_interval.is_none());
            assert!(checks.iter().any(|c| c.code == "nonfinite_metric"));
            assert_eq!(m.observations[0].value, None);
        }
    }
}
