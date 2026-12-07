use haopaper_domain::{
    Artifact, IntegrityFinding, IntegrityReport, ObjectRef, ProofStatus, Record, ResearchArchive,
    Severity, Stage, TaskStatus, TheoryPackage,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path},
};

/// Deterministic, model-free checks over a frozen research archive.
///
/// The auditor never mutates the archive. It answers one question: can every
/// "completed" claim be traced to an execution receipt and its source records?
pub fn audit(archive: &ResearchArchive) -> IntegrityReport {
    let mut report = IntegrityReport::new(
        &archive.project.id,
        &archive.run.id,
        archive.run.research_revision,
    );
    let records = archive
        .records
        .iter()
        .map(|record| ((record.id.clone(), record.revision), record))
        .collect::<BTreeMap<_, _>>();
    let artifacts = archive
        .artifacts
        .iter()
        .map(|artifact| ((artifact.id.clone(), artifact.revision), artifact))
        .collect::<BTreeMap<_, _>>();
    let known = records
        .keys()
        .chain(artifacts.keys())
        .cloned()
        .collect::<BTreeSet<_>>();
    let attempts = archive
        .attempts
        .iter()
        .map(|attempt| (attempt.id.clone(), attempt))
        .collect::<BTreeMap<_, _>>();

    check_duplicates(archive, &mut report);
    check_references(&records, &known, &mut report);
    check_tasks(archive, &attempts, &mut report);
    check_artifacts(&artifacts, &mut report);
    check_theory(&records, &known, archive.run.stage, &mut report);
    check_simulations(&records, &known, &attempts, &mut report);
    check_deterministic_experiment_reviews(&records, &mut report);
    check_prior_work(&records, &mut report);
    check_evidence(&records, &mut report);
    check_manual_evidence_dependencies(archive, &records, &mut report);
    check_packages(&records, &mut report);
    check_artifact_records(&records, &mut report);
    check_branches(archive, &known, &mut report);
    check_secrets(&records, &mut report);
    report.finish()
}

/// Stored facts and superseded conclusions remain auditable history. Only the
/// latest Current scientific conclusion in each branch can block this export.
fn check_manual_evidence_dependencies(
    archive: &ResearchArchive,
    records: &BTreeMap<(String, u32), &Record>,
    report: &mut IntegrityReport,
) {
    // Storage exports records in insertion order, so a later review is the
    // authoritative manual decision for this exact evidence version.
    let mut reviews = BTreeMap::<ObjectRef, &Record>::new();
    let mut latest = BTreeMap::<(String, Option<String>), u32>::new();
    for record in &archive.records {
        latest
            .entry((record.id.clone(), record.branch_id.clone()))
            .and_modify(|revision| *revision = (*revision).max(record.revision))
            .or_insert(record.revision);
        if record.kind == "evidence_review" {
            if let Ok(target) =
                serde_json::from_value::<ObjectRef>(record.body["evidence_ref"].clone())
            {
                reviews.insert(target, record);
            }
        }
    }
    for conclusion in &archive.records {
        if conclusion.applicability != haopaper_domain::Applicability::Current
            || latest.get(&(conclusion.id.clone(), conclusion.branch_id.clone()))
                != Some(&conclusion.revision)
            || !matches!(
                conclusion.kind.as_str(),
                "theory_package" | "theory_review" | "novelty_review" | "research_context"
            )
        {
            continue;
        }
        let mut pending = conclusion.source_refs.clone();
        let mut visited = BTreeSet::new();
        while let Some(source) = pending.pop() {
            if !visited.insert(source.clone()) {
                continue;
            }
            if let Some(review) = reviews.get(&source) {
                if matches!(
                    review.body["status"].as_str(),
                    Some("conditions_missing" | "parse_error" | "rejected")
                ) {
                    push(
                        report,
                        "manual_evidence_review",
                        Severity::Critical,
                        format!(
                            "当前科学结论 {} 依赖人工核查仍有问题的证据 {} revision {}",
                            conclusion.id, source.id, source.revision
                        ),
                        vec![reference(conclusion), source.clone(), reference(review)],
                        "修复证据并重新核查、重算依赖结论，或将该结论标为需要复核后再导出完整成果",
                    );
                }
            }
            if let Some(record) = records.get(&(source.id.clone(), source.revision)) {
                pending.extend(record.source_refs.iter().cloned());
            }
        }
    }
}

// Opt in through an explicit deterministic-review record. Older archives do
// not acquire new requirements merely because they predate this review gate.
fn check_deterministic_experiment_reviews(
    records: &BTreeMap<(String, u32), &Record>,
    report: &mut IntegrityReport,
) {
    for review in records
        .values()
        .filter(|record| record.kind == "simulation_review")
    {
        for source in &review.source_refs {
            let Some(deterministic) = records.get(&(source.id.clone(), source.revision)) else {
                continue;
            };
            if deterministic.kind != "deterministic_experiment_review" {
                continue;
            }
            let gate = serde_json::from_value::<haopaper_domain::GateCheck>(
                deterministic.body["gate"].clone(),
            )
            .ok();
            let analysis = serde_json::from_value::<haopaper_domain::ExperimentAnalysis>(
                deterministic.body["analysis"].clone(),
            )
            .ok();
            let passed = gate.as_ref().is_some_and(|gate| gate.passed)
                && analysis.as_ref().is_some_and(|analysis| {
                    !analysis.experiments.is_empty()
                        && !analysis
                            .checks
                            .iter()
                            .chain(
                                analysis
                                    .experiments
                                    .iter()
                                    .flat_map(|experiment| experiment.checks.iter()),
                            )
                            .any(|check| check.blocking)
                });
            if !passed {
                push(
                    report,
                    "deterministic_experiment_review",
                    Severity::Critical,
                    format!(
                        "仿真复核 {} 引用了未通过或无法解析的确定性实验检查",
                        review.id
                    ),
                    vec![reference(review), source.clone()],
                    "补齐冻结实验、种子、分片与可比较指标后重新复核；模型结论不能覆盖完整性失败",
                );
            }
        }
    }
}

fn check_duplicates(archive: &ResearchArchive, report: &mut IntegrityReport) {
    let mut seen = BTreeSet::new();
    for record in &archive.records {
        if !seen.insert((record.id.clone(), record.revision)) {
            push(
                report,
                "duplicate_record",
                Severity::Critical,
                format!("记录 {} revision {} 重复", record.id, record.revision),
                vec![reference(record)],
                "检查快照是否重复插入同一记录版本",
            );
        }
    }
    let mut seen = BTreeSet::new();
    for artifact in &archive.artifacts {
        if !seen.insert((artifact.id.clone(), artifact.revision)) {
            push(
                report,
                "duplicate_artifact",
                Severity::Critical,
                format!("材料 {} revision {} 重复", artifact.id, artifact.revision),
                vec![ObjectRef {
                    id: artifact.id.clone(),
                    revision: artifact.revision,
                }],
                "检查材料是否重复登记",
            );
        }
    }
}

fn check_references(
    records: &BTreeMap<(String, u32), &Record>,
    known: &BTreeSet<(String, u32)>,
    report: &mut IntegrityReport,
) {
    let mut reported = BTreeSet::new();
    for record in records.values() {
        for source in &record.source_refs {
            if known.contains(&(source.id.clone(), source.revision)) {
                continue;
            }
            if !reported.insert((record.id.clone(), source.id.clone(), source.revision)) {
                continue;
            }
            push(
                report,
                "reference_integrity",
                Severity::Critical,
                format!(
                    "记录 {} 引用了不存在的对象 {} revision {}",
                    record.id, source.id, source.revision
                ),
                vec![reference(record)],
                "补齐被引用对象，或改为实际存在的版本",
            );
        }
    }
}

fn check_tasks(
    archive: &ResearchArchive,
    attempts: &BTreeMap<String, &haopaper_domain::TaskAttempt>,
    report: &mut IntegrityReport,
) {
    for attempt in attempts.values() {
        if matches!(
            attempt.status,
            TaskStatus::Dispatching | TaskStatus::Running | TaskStatus::Unknown
        ) {
            push(
                report,
                "task_state",
                Severity::Critical,
                format!("执行尝试 {} 仍处于 {:?} 状态", attempt.id, attempt.status),
                vec![],
                "在导出前核对任务回执；未完成或结果未知的任务不能标为完整",
            );
        }
    }
    for task in &archive.tasks {
        if task.status == TaskStatus::Unknown {
            push(
                report,
                "task_state",
                Severity::Critical,
                format!("任务 {} 的结果未知", task.id),
                vec![],
                "先核对原任务回执，再重新执行或收尾",
            );
            continue;
        }
        if task.status != TaskStatus::Succeeded {
            continue;
        }
        let Some(attempt_id) = task.attempt_id.as_deref() else {
            push(
                report,
                "task_attempt",
                Severity::Critical,
                format!("成功任务 {} 缺少 attempt_id", task.id),
                vec![],
                "成功任务必须绑定执行尝试",
            );
            continue;
        };
        let Some(attempt) = attempts.get(attempt_id) else {
            push(
                report,
                "task_attempt",
                Severity::Critical,
                format!("成功任务 {} 引用了不存在的尝试 {}", task.id, attempt_id),
                vec![],
                "补齐执行记录或重新执行任务",
            );
            continue;
        };
        if attempt.status != TaskStatus::Succeeded {
            push(
                report,
                "task_attempt",
                Severity::Critical,
                format!(
                    "任务 {} 标为成功，但尝试 {} 的状态是 {:?}",
                    task.id, attempt.id, attempt.status
                ),
                vec![],
                "按实际尝试状态修正任务状态",
            );
        }
    }
}

fn check_artifacts(artifacts: &BTreeMap<(String, u32), &Artifact>, report: &mut IntegrityReport) {
    for artifact in artifacts.values() {
        let path = Path::new(&artifact.relative_path);
        let unsafe_path = artifact.relative_path.trim().is_empty()
            || path.is_absolute()
            || path.components().any(|component| {
                matches!(
                    component,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            });
        if unsafe_path {
            push(
                report,
                "artifact_path",
                Severity::Critical,
                format!("材料 {} 的路径不是安全的相对路径", artifact.id),
                vec![ObjectRef {
                    id: artifact.id.clone(),
                    revision: artifact.revision,
                }],
                "材料必须保存在项目目录内，并记录相对路径",
            );
        }
        if artifact.original_name.trim().is_empty() {
            push(
                report,
                "artifact_name",
                Severity::Minor,
                format!("材料 {} 缺少原始文件名", artifact.id),
                vec![],
                "保留下载或上传时的原始文件名",
            );
        }
    }
}

fn check_theory(
    records: &BTreeMap<(String, u32), &Record>,
    known: &BTreeSet<(String, u32)>,
    stage: Stage,
    report: &mut IntegrityReport,
) {
    let theory_position = stage_position(Stage::TheoryVerification);
    for record in records.values() {
        if record.kind != "theory_package" {
            continue;
        }
        let package = match serde_json::from_value::<TheoryPackage>(record.body.clone()) {
            Ok(package) => package,
            Err(error) => {
                push(
                    report,
                    "theory_contract",
                    Severity::Critical,
                    format!("理论包 {} 不符合数据合同：{error}", record.id),
                    vec![reference(record)],
                    "重新生成或修复理论包结构",
                );
                continue;
            }
        };
        if let Err(error) = package.validate() {
            push(
                report,
                "theory_contract",
                Severity::Critical,
                format!("理论包 {} 未通过结构校验：{error}", record.id),
                vec![reference(record)],
                "修正理论包中的变量、假设、证明状态或反驳条件",
            );
        }
        for claim in &package.claims {
            match claim.proof_status {
                ProofStatus::Proved if claim.proof.trim().is_empty() => {
                    push(
                        report,
                        "theory_proof",
                        Severity::Critical,
                        format!("主张 {} 标为 proved，但证明为空", claim.id),
                        vec![reference(record)],
                        "补齐证明，或把状态降为 proof_pending",
                    );
                }
                ProofStatus::Proved if !claim.proof_obligations.is_empty() => {
                    push(
                        report,
                        "theory_proof",
                        Severity::Critical,
                        format!("主张 {} 标为 proved，但仍有未完成义务", claim.id),
                        vec![reference(record)],
                        "完成或明确列出证明义务，不能同时标记为已证明",
                    );
                }
                ProofStatus::ProofPending | ProofStatus::PartiallyProved
                    if claim.proof_obligations.is_empty() =>
                {
                    push(
                        report,
                        "theory_proof",
                        Severity::Critical,
                        format!("主张 {} 未闭合，但没有证明义务", claim.id),
                        vec![reference(record)],
                        "列出具体缺失步骤",
                    );
                }
                _ => {}
            }
            for evidence in &claim.evidence_refs {
                if !known.contains(&(evidence.id.clone(), evidence.revision)) {
                    push(
                        report,
                        "theory_evidence",
                        Severity::Critical,
                        format!(
                            "主张 {} 引用了不存在的证据 {} revision {}",
                            claim.id, evidence.id, evidence.revision
                        ),
                        vec![reference(record)],
                        "补齐证据或移除无效引用",
                    );
                }
            }
        }
        let review_state = record.body["review_state"].as_str().unwrap_or("unreviewed");
        if review_state == "reviewed" {
            let review_ref = parse_ref(&record.body["review_ref"]);
            let valid = review_ref.as_ref().is_some_and(|reference| {
                known.contains(&(reference.id.clone(), reference.revision))
            });
            let references_review = review_ref.as_ref().is_some_and(|reference| {
                records
                    .get(&(reference.id.clone(), reference.revision))
                    .is_some_and(|record| record.kind == "theory_review")
            });
            if !valid || !references_review {
                push(
                    report,
                    "theory_review",
                    Severity::Critical,
                    format!("理论包 {} 标为已审查，但 review_ref 无效", record.id),
                    vec![reference(record)],
                    "绑定实际理论审查记录的 id 与 revision",
                );
            }
        } else if stage_position(stage) >= theory_position {
            push(
                report,
                "theory_review",
                Severity::Major,
                format!("理论包 {} 尚未独立审查，但研究已进入后续阶段", record.id),
                vec![reference(record)],
                "完成独立理论审查，或在导出中明确标注未审查",
            );
        }
    }
    // An incomplete proof may pass into exploratory simulation, but never
    // silently: the exported theory must disclose its reviewed status.
    let mut latest: BTreeMap<Option<String>, &Record> = BTreeMap::new();
    for record in records.values() {
        if record.kind != "theory_package"
            || record.applicability != haopaper_domain::Applicability::Current
        {
            continue;
        }
        if latest
            .get(&record.branch_id)
            .is_none_or(|current| current.created_at <= record.created_at)
        {
            latest.insert(record.branch_id.clone(), record);
        }
    }
    for (branch, record) in latest {
        let Ok(package) = serde_json::from_value::<TheoryPackage>(record.body.clone()) else {
            continue;
        };
        let pending = package.claims.iter().any(|claim| {
            matches!(
                claim.proof_status,
                ProofStatus::ProofPending | ProofStatus::PartiallyProved
            )
        });
        if !pending || record.body["review_state"] != "reviewed" {
            continue;
        }
        let progressed = records.values().any(|candidate| {
            candidate.branch_id == branch
                && candidate.created_at >= record.created_at
                && matches!(
                    candidate.kind.as_str(),
                    "experiment_claim_map"
                        | "simulation_plan"
                        | "simulation_code"
                        | "simulation_result"
                )
        });
        if progressed
            && record.body["proof_disclosure"]["summary"]
                .as_str()
                .is_none_or(str::is_empty)
        {
            push(
                report,
                "theory_proof_disclosure",
                Severity::Critical,
                format!(
                    "理论包 {} 存在未闭合证明且已进入实验或仿真，但没有明确披露",
                    record.id
                ),
                vec![reference(record)],
                "在理论包中写明“理论：部分证明（仿真检验中）”，并保留每条主张的证明状态与待证明义务",
            );
        }
    }
}

fn check_simulations(
    records: &BTreeMap<(String, u32), &Record>,
    known: &BTreeSet<(String, u32)>,
    attempts: &BTreeMap<String, &haopaper_domain::TaskAttempt>,
    report: &mut IntegrityReport,
) {
    for record in records.values() {
        if record.kind != "simulation_result" {
            continue;
        }
        let Some(shards) = record.body["shards"].as_array() else {
            push(
                report,
                "simulation_receipt",
                Severity::Critical,
                format!("仿真结果 {} 没有分片引用", record.id),
                vec![reference(record)],
                "仿真结果必须绑定实际分片和执行回执",
            );
            continue;
        };
        if shards.is_empty() {
            push(
                report,
                "simulation_receipt",
                Severity::Critical,
                format!("仿真结果 {} 的分片为空", record.id),
                vec![reference(record)],
                "至少保留一个实际执行分片",
            );
        }
        for shard in shards {
            let Some(shard_ref) = parse_ref(shard) else {
                push(
                    report,
                    "simulation_receipt",
                    Severity::Critical,
                    format!("仿真结果 {} 含无效分片引用", record.id),
                    vec![reference(record)],
                    "分片引用必须包含 id 与 revision",
                );
                continue;
            };
            if !known.contains(&(shard_ref.id.clone(), shard_ref.revision)) {
                push(
                    report,
                    "simulation_receipt",
                    Severity::Critical,
                    format!("仿真结果 {} 引用了不存在的分片 {}", record.id, shard_ref.id),
                    vec![reference(record)],
                    "补齐分片记录或重新导出",
                );
                continue;
            }
            let Some(shard_record) = records.get(&(shard_ref.id.clone(), shard_ref.revision))
            else {
                push(
                    report,
                    "simulation_receipt",
                    Severity::Critical,
                    format!("仿真结果 {} 的分片不是记录对象", record.id),
                    vec![reference(record)],
                    "分片必须是可追溯的 simulation_shard 记录",
                );
                continue;
            };
            if shard_record.kind != "simulation_shard" {
                push(
                    report,
                    "simulation_receipt",
                    Severity::Critical,
                    format!("仿真结果 {} 引用的对象不是分片记录", record.id),
                    vec![reference(shard_record)],
                    "修正分片类型",
                );
            }
            if shard_record.body["receipt"].is_null() {
                push(
                    report,
                    "simulation_receipt",
                    Severity::Critical,
                    format!("分片 {} 缺少执行回执", shard_record.id),
                    vec![reference(shard_record)],
                    "保存 JobRunner 回执和退出状态",
                );
            }
            if shard_record.body["result"].is_null() {
                push(
                    report,
                    "simulation_receipt",
                    Severity::Critical,
                    format!("分片 {} 缺少结果对象", shard_record.id),
                    vec![reference(shard_record)],
                    "保存实际结果和指标，不能用空值代替",
                );
            }
            if shard_record.body["receipt"]["state"].as_str() != Some("succeeded") {
                push(
                    report,
                    "simulation_receipt",
                    Severity::Critical,
                    format!("分片 {} 的回执状态不是 succeeded", shard_record.id),
                    vec![reference(shard_record)],
                    "只把成功执行的分片计入完整结果",
                );
            }
            if let Some(attempt_id) = shard_record.body["receipt"]["attempt_id"].as_str()
                && !attempts.contains_key(attempt_id)
            {
                push(
                    report,
                    "simulation_receipt",
                    Severity::Critical,
                    format!("分片 {} 引用了不存在的尝试 {}", shard_record.id, attempt_id),
                    vec![reference(shard_record)],
                    "补齐执行尝试或重新提交作业",
                );
            }
        }
    }
}

fn check_prior_work(records: &BTreeMap<(String, u32), &Record>, report: &mut IntegrityReport) {
    for record in records.values() {
        if record.kind != "prior_work" {
            continue;
        }
        if record.body["identity_verified"].as_bool() != Some(true) {
            let severity = if record.body["identity_verified"].as_bool() == Some(false) {
                Severity::Critical
            } else {
                Severity::Major
            };
            push(
                report,
                "citation_identity",
                severity,
                format!("文献 {} 的身份未核验", record.id),
                vec![reference(record)],
                "核对标题、来源与 DOI/标识后再作为已核验引用",
            );
        }
        if record.body["title"].as_str().is_none_or(str::is_empty)
            || record.body["source_id"].as_str().is_none_or(str::is_empty)
        {
            push(
                report,
                "citation_identity",
                Severity::Major,
                format!("文献 {} 缺少标题或来源标识", record.id),
                vec![reference(record)],
                "补齐可追溯的文献元数据",
            );
        }
    }
}

fn check_evidence(records: &BTreeMap<(String, u32), &Record>, report: &mut IntegrityReport) {
    for record in records.values() {
        if record.kind != "evidence_claim" {
            continue;
        }
        if record.source_refs.is_empty() {
            push(
                report,
                "evidence_source",
                Severity::Major,
                format!("证据 {} 没有来源引用", record.id),
                vec![reference(record)],
                "把证据绑定到原文定位、论文或执行结果",
            );
        }
        if record
            .body
            .get("quote")
            .and_then(Value::as_str)
            .is_some_and(str::is_empty)
        {
            push(
                report,
                "evidence_quote",
                Severity::Major,
                format!("证据 {} 的引文为空", record.id),
                vec![reference(record)],
                "填入可定位的原文片段，或保留未知状态",
            );
        }
    }
}

fn check_packages(records: &BTreeMap<(String, u32), &Record>, report: &mut IntegrityReport) {
    for record in records.values() {
        if record.kind != "research_package" {
            continue;
        }
        if record.body["missing_artifacts"]
            .as_array()
            .is_some_and(|items| !items.is_empty())
        {
            push(
                report,
                "package_gap",
                Severity::Major,
                format!("资料包 {} 声明了缺失材料", record.id),
                vec![reference(record)],
                "补齐材料，或在导出说明中明确验证范围",
            );
        }
        if record.body["directory"].as_str().is_none_or(str::is_empty) {
            push(
                report,
                "package_gap",
                Severity::Major,
                format!("资料包 {} 缺少目录", record.id),
                vec![reference(record)],
                "记录导出目录并校验文件清单",
            );
        }
        // The run mode bounds how much verification happened, so a package
        // without it cannot be read as a full-mode result.
        if !matches!(
            record.body["run_mode"].as_str(),
            Some("fast") | Some("full")
        ) {
            push(
                report,
                "package_gap",
                Severity::Major,
                format!("资料包 {} 未记录运行模式", record.id),
                vec![reference(record)],
                "在资料包中记录本次运行的快速或完整模式",
            );
        }
    }
}

fn check_secrets(records: &BTreeMap<(String, u32), &Record>, report: &mut IntegrityReport) {
    const SECRET_KEYS: [&str; 9] = [
        "api_key",
        "apikey",
        "authorization",
        "password",
        "secret",
        "access_token",
        "refresh_token",
        "client_secret",
        "private_key",
    ];
    for record in records.values() {
        let Some(object) = record.body.as_object() else {
            continue;
        };
        for (key, value) in object {
            if SECRET_KEYS.contains(&key.to_ascii_lowercase().as_str())
                && value
                    .as_str()
                    .is_some_and(|text| !text.trim().is_empty() && text.trim() != "***")
            {
                push(
                    report,
                    "secret_leakage",
                    Severity::Critical,
                    format!("记录 {} 的 {} 字段疑似包含明文凭据", record.id, key),
                    vec![reference(record)],
                    "移除明文凭据，改用凭据引用或脱敏占位符",
                );
            }
        }
    }
}

fn check_branches(
    archive: &ResearchArchive,
    known: &BTreeSet<(String, u32)>,
    report: &mut IntegrityReport,
) {
    for branch in &archive.branches {
        for reference in &branch.evidence_refs {
            if !known.contains(&(reference.id.clone(), reference.revision)) {
                push(
                    report,
                    "branch_evidence",
                    Severity::Critical,
                    format!(
                        "分支 {} 引用了不存在的证据 {} revision {}",
                        branch.id, reference.id, reference.revision
                    ),
                    vec![],
                    "补齐分支证据或移除无效引用",
                );
            }
        }
        if branch.status == haopaper_domain::BranchStatus::Merged
            && branch.merge_reason.as_deref().is_none_or(str::is_empty)
        {
            push(
                report,
                "branch_decision",
                Severity::Major,
                format!("已合并分支 {} 缺少合并理由", branch.id),
                vec![],
                "写入人类合并决定与理由",
            );
        }
        if branch.status == haopaper_domain::BranchStatus::Pruned
            && branch.prune_reason.as_deref().is_none_or(str::is_empty)
        {
            push(
                report,
                "branch_decision",
                Severity::Major,
                format!("已剪枝分支 {} 缺少剪枝理由", branch.id),
                vec![],
                "写入剪枝理由与失败证据",
            );
        }
    }
}

fn check_artifact_records(
    records: &BTreeMap<(String, u32), &Record>,
    report: &mut IntegrityReport,
) {
    for record in records.values() {
        if record.kind != "research_artifact" {
            continue;
        }
        if record.body["validation"]["passed"].as_bool() != Some(true) {
            push(
                report,
                "artifact_manifest",
                Severity::Critical,
                format!("Artifact {} 的 manifest 校验未通过", record.id),
                vec![reference(record)],
                "重新导出并修复缺失文件或 hash 不一致",
            );
        }
        let Some(files) = record.body["manifest"]["files"].as_array() else {
            push(
                report,
                "artifact_manifest",
                Severity::Critical,
                format!("Artifact {} 缺少 manifest 文件列表", record.id),
                vec![reference(record)],
                "重新导出 artifact",
            );
            continue;
        };
        if files.is_empty() {
            push(
                report,
                "artifact_manifest",
                Severity::Critical,
                format!("Artifact {} 的 manifest 文件列表为空", record.id),
                vec![reference(record)],
                "重新导出 artifact",
            );
        }
        for file in files {
            let path = file["path"].as_str().unwrap_or_default();
            if path.trim().is_empty()
                || Path::new(path).is_absolute()
                || Path::new(path).components().any(|component| {
                    matches!(
                        component,
                        Component::ParentDir | Component::RootDir | Component::Prefix(_)
                    )
                })
            {
                push(
                    report,
                    "artifact_manifest",
                    Severity::Critical,
                    format!("Artifact {} 含不安全文件路径", record.id),
                    vec![reference(record)],
                    "manifest 路径必须是相对路径且不得越出 artifact 目录",
                );
            }
        }
        if record.body["manifest"]["integrity_report"]
            .as_str()
            .is_none_or(str::is_empty)
        {
            push(
                report,
                "artifact_manifest",
                Severity::Critical,
                format!("Artifact {} 没有登记完整性报告", record.id),
                vec![reference(record)],
                "在 manifest 中写入 integrity_report.json",
            );
        }
    }
}

fn parse_ref(value: &Value) -> Option<ObjectRef> {
    serde_json::from_value(value.clone()).ok()
}

fn reference(record: &Record) -> ObjectRef {
    ObjectRef {
        id: record.id.clone(),
        revision: record.revision,
    }
}

fn stage_position(stage: Stage) -> usize {
    Stage::SIMULATION
        .iter()
        .position(|candidate| *candidate == stage)
        .unwrap_or(usize::MAX)
}

fn push(
    report: &mut IntegrityReport,
    check: &str,
    severity: Severity,
    message: String,
    record_refs: Vec<ObjectRef>,
    remediation: &str,
) {
    report.push(IntegrityFinding {
        check: check.into(),
        severity,
        message,
        record_refs,
        remediation: remediation.into(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use haopaper_domain::{
        EvidenceKind, Project, ResearchRun, ResearchTask, RunStatus, TaskAttempt, TaskStatus, Usage,
    };
    use serde_json::json;

    fn archive(records: Vec<Record>, artifacts: Vec<Artifact>) -> ResearchArchive {
        ResearchArchive {
            format_version: 1,
            snapshot_id: "snapshot".into(),
            snapshot_at: "2026-01-01T00:00:00Z".into(),
            project: Project {
                id: "project".into(),
                title: "Test".into(),
                brief: "brief".into(),
                revision: 1,
                created_at: "2026-01-01T00:00:00Z".into(),
                updated_at: "2026-01-01T00:00:00Z".into(),
                archived: false,
                active_run_id: "run".into(),
                run_mode: haopaper_domain::RunMode::default(),
            },
            run: ResearchRun {
                id: "run".into(),
                project_id: "project".into(),
                research_revision: 1,
                stage: Stage::ResearchPackage,
                status: RunStatus::Paused,
                reason: None,
                outcome: None,
                iteration_count: 0,
                created_at: "2026-01-01T00:00:00Z".into(),
                updated_at: "2026-01-01T00:00:00Z".into(),
                owner_id: "owner".into(),
                owner_generation: 1,
                handed_off: false,
                recovery_pending: false,
                usage: Usage::default(),
            },
            records,
            branches: vec![],
            pivot_decisions: vec![],
            artifacts,
            tasks: vec![],
            attempts: vec![],
            revisions: vec![],
            messages: vec![],
            checkpoints: vec![],
        }
    }

    fn record(kind: &str, body: Value) -> Record {
        Record {
            id: format!("{kind}-1"),
            project_id: "project".into(),
            run_id: Some("run".into()),
            branch_id: None,
            revision: 1,
            research_revision: 1,
            kind: kind.into(),
            title: kind.into(),
            body,
            evidence_kind: EvidenceKind::Inference,
            applicability: haopaper_domain::Applicability::Current,
            source_refs: vec![],
            attempt_id: None,
            created_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    fn record_id(id: &str, kind: &str, body: Value) -> Record {
        let mut record = record(kind, body);
        record.id = id.into();
        record
    }

    fn theory_body() -> Value {
        json!({
            "idea_ref": {"id": "idea", "revision": 1},
            "problem_definition": "p",
            "system_model": "s",
            "notation": [{"symbol": "x", "definition": "d", "unit": "u", "domain": "r"}],
            "assumptions": [{"id": "a1", "statement": "s", "justification": "j", "provisional": false, "evidence_refs": []}],
            "mathematical_derivation": "d",
            "claims": [{"id": "c1", "kind": "theorem", "statement": "s", "assumptions": ["a1"], "derivation": "d", "proof_status": "proof_pending", "proof": "", "proof_obligations": ["missing step"], "falsifier": "f", "evidence_refs": []}],
            "algorithm": "a",
            "complexity": "c",
            "boundary_conditions": [],
            "counterexamples": [],
            "rival_explanations": [],
            "literature_comparison": [],
            "executable_model": "e",
            "review_state": "reviewed",
            "review_ref": {"id": "review-1", "revision": 1}
        })
    }

    #[test]
    fn current_conclusions_cannot_export_transitively_rejected_evidence() {
        let evidence = record("evidence_claim", json!({"quote_located":true}));
        let mut intermediate = record("comparison", json!({}));
        let mut conclusion = record("research_context", json!({}));
        intermediate.source_refs = vec![reference(&evidence), reference(&conclusion)];
        conclusion.source_refs = vec![reference(&intermediate)];
        let review = record(
            "evidence_review",
            json!({"evidence_ref":reference(&evidence),"status":"rejected","note":"Wrong source"}),
        );
        let archive = archive(
            vec![evidence.clone(), intermediate, conclusion.clone(), review],
            vec![],
        );
        let report = audit(&archive);
        let findings = report
            .findings
            .iter()
            .filter(|f| f.check == "manual_evidence_review")
            .collect::<Vec<_>>();
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].severity, Severity::Critical);
        assert!(findings[0].record_refs.contains(&reference(&conclusion)));
        assert!(findings[0].record_refs.contains(&reference(&evidence)));
    }

    #[test]
    fn manual_review_history_and_other_evidence_versions_do_not_block_export() {
        let evidence = record("evidence_claim", json!({"quote_located":true}));
        let issue = record(
            "evidence_review",
            json!({"evidence_ref":reference(&evidence),"status":"parse_error","note":"Bad text"}),
        );
        let mut historical = record("research_context", json!({}));
        historical.source_refs = vec![reference(&evidence)];
        let current = Record {
            revision: 2,
            source_refs: vec![],
            ..historical.clone()
        };
        let pending = Record {
            id: "pending-review".into(),
            applicability: haopaper_domain::Applicability::NeedsReview,
            ..historical.clone()
        };
        let second_evidence = Record {
            revision: 2,
            ..evidence.clone()
        };
        let mut theory_review = record("theory_review", json!({}));
        theory_review.source_refs = vec![reference(&second_evidence)];
        let mut frozen = archive(
            vec![
                evidence.clone(),
                issue,
                historical,
                current,
                pending,
                second_evidence,
                theory_review,
            ],
            vec![],
        );
        assert!(
            !audit(&frozen)
                .findings
                .iter()
                .any(|f| f.check == "manual_evidence_review")
        );
        let accurate = record_id(
            "accurate-review",
            "evidence_review",
            json!({"evidence_ref":reference(&evidence),"status":"accurate","note":"Verified"}),
        );
        frozen.records.push(accurate);
        let mut current_context = record_id("new-context", "research_context", json!({}));
        current_context.source_refs = vec![reference(&evidence)];
        frozen.records.push(current_context);
        assert!(
            !audit(&frozen)
                .findings
                .iter()
                .any(|f| f.check == "manual_evidence_review")
        );
    }

    #[test]
    fn deterministic_review_failure_cannot_be_overridden_by_model_review() {
        let deterministic = record(
            "deterministic_experiment_review",
            json!({
                "gate":{"name":"statistics","passed":false,"reason":"missing seeds","evidence":[],"reviewer":"deterministic"},
                "analysis":{"experiments":[],"checks":[]}
            }),
        );
        let mut review = record("simulation_review", json!({"next_action":"complete"}));
        review.source_refs.push(reference(&deterministic));
        let records = [&deterministic, &review]
            .into_iter()
            .map(|record| ((record.id.clone(), record.revision), record))
            .collect();
        let mut report = IntegrityReport::new("p", "r", 1);
        check_deterministic_experiment_reviews(&records, &mut report);
        assert!(
            report
                .findings
                .iter()
                .any(|finding| finding.check == "deterministic_experiment_review"
                    && finding.severity == Severity::Critical)
        );
        let legacy = record("simulation_review", json!({"next_action":"complete"}));
        let records = BTreeMap::from([((legacy.id.clone(), legacy.revision), &legacy)]);
        let mut report = IntegrityReport::new("p", "r", 1);
        check_deterministic_experiment_reviews(&records, &mut report);
        assert!(report.findings.is_empty());
    }

    #[test]
    fn reviewed_theory_and_successful_receipts_pass() {
        let mut body = theory_body();
        body["proof_disclosure"] = json!({
            "summary": "理论：部分证明（仿真检验中）",
            "decision": "passed_to_simulation_with_pending_proof",
            "revision_rounds": 0
        });
        let theory = record_id("theory-1", "theory_package", body);
        let mut review = record_id("review-1", "theory_review", json!({}));
        review.source_refs = vec![ObjectRef {
            id: "theory-1".into(),
            revision: 1,
        }];
        let mut result = record_id(
            "result-1",
            "simulation_result",
            json!({"shards": [{"id": "shard-1", "revision": 1}]}),
        );
        result.source_refs = vec![ObjectRef {
            id: "shard-1".into(),
            revision: 1,
        }];
        let mut shard = record_id(
            "shard-1",
            "simulation_shard",
            json!({"manifest_id": "manifest", "receipt": {"state": "succeeded", "attempt_id": "attempt-1"}, "result": {"metrics": []}}),
        );
        shard.source_refs = vec![ObjectRef {
            id: "theory-1".into(),
            revision: 1,
        }];
        let artifact = Artifact {
            id: "artifact-1".into(),
            project_id: "project".into(),
            run_id: Some("run".into()),
            branch_id: None,
            revision: 1,
            research_revision: 1,
            relative_path: "research/project/result.json".into(),
            original_name: "result.json".into(),
            media_type: "application/json".into(),
            size: 1,
            kind: "simulation_result".into(),
            attempt_id: Some("attempt-1".into()),
            source: None,
            created_at: "2026-01-01T00:00:00Z".into(),
        };
        let mut archive = archive(vec![theory, review, result, shard], vec![artifact]);
        archive.tasks.push(ResearchTask {
            id: "task-1".into(),
            project_id: "project".into(),
            run_id: "run".into(),
            branch_id: None,
            research_revision: 1,
            stage: Stage::ResearchPackage,
            kind: "stage".into(),
            status: TaskStatus::Succeeded,
            input: json!({}),
            dependencies: vec![],
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
            reason: None,
            attempt_id: Some("attempt-1".into()),
        });
        archive.attempts.push(TaskAttempt {
            id: "attempt-1".into(),
            task_id: "task-1".into(),
            project_id: "project".into(),
            run_id: "run".into(),
            research_revision: 1,
            status: TaskStatus::Succeeded,
            input: json!({}),
            output: None,
            error: None,
            started_at: "2026-01-01T00:00:00Z".into(),
            finished_at: Some("2026-01-01T00:01:00Z".into()),
            external_id: None,
            usage: Usage::default(),
        });
        let report = audit(&archive);
        assert!(report.passed, "{:?}", report.findings);
    }

    #[test]
    fn clean_archive_passes() {
        let report = audit(&archive(
            vec![record(
                "prior_work",
                json!({"identity_verified": true, "title": "Paper", "source_id": "doi:1"}),
            )],
            vec![],
        ));
        assert!(report.passed);
        assert!(report.findings.is_empty());
    }

    #[test]
    fn missing_source_reference_is_critical() {
        let mut record = record("evidence_claim", json!({"quote": "x"}));
        record.source_refs.push(ObjectRef {
            id: "missing".into(),
            revision: 1,
        });
        let report = audit(&archive(vec![record], vec![]));
        assert!(!report.passed);
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.check == "reference_integrity")
        );
    }

    #[test]
    fn duplicate_record_is_critical() {
        let record = record(
            "prior_work",
            json!({"identity_verified": true, "title": "Paper", "source_id": "doi:1"}),
        );
        let report = audit(&archive(vec![record.clone(), record], vec![]));
        assert!(!report.passed);
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.check == "duplicate_record")
        );
    }

    #[test]
    fn unknown_task_is_critical() {
        let mut archive = archive(vec![], vec![]);
        archive.tasks.push(ResearchTask {
            id: "task".into(),
            project_id: "project".into(),
            run_id: "run".into(),
            branch_id: None,
            research_revision: 1,
            stage: Stage::SimulationExecution,
            kind: "stage".into(),
            status: TaskStatus::Unknown,
            input: json!({}),
            dependencies: vec![],
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
            reason: Some("timeout".into()),
            attempt_id: Some("attempt".into()),
        });
        let report = audit(&archive);
        assert!(!report.passed);
        assert!(report.findings.iter().any(|f| f.check == "task_state"));
    }

    #[test]
    fn proved_claim_with_obligations_is_critical() {
        let theory = record(
            "theory_package",
            json!({
                "idea_ref": {"id": "idea", "revision": 1},
                "problem_definition": "p",
                "system_model": "s",
                "notation": [{"symbol": "x", "definition": "d", "unit": "u", "domain": "r"}],
                "assumptions": [{"id": "a1", "statement": "s", "justification": "j", "provisional": false, "evidence_refs": []}],
                "mathematical_derivation": "d",
                "claims": [{"id": "c1", "kind": "theorem", "statement": "s", "assumptions": ["a1"], "derivation": "d", "proof_status": "proved", "proof": "proof", "proof_obligations": ["missing"], "falsifier": "f", "evidence_refs": []}],
                "algorithm": "a",
                "complexity": "c",
                "boundary_conditions": [],
                "counterexamples": [],
                "rival_explanations": [],
                "literature_comparison": [],
                "executable_model": "e",
                "review_state": "reviewed",
                "review_ref": {"id": "review", "revision": 1}
            }),
        );
        let report = audit(&archive(vec![theory], vec![]));
        assert!(!report.passed);
        assert!(report.findings.iter().any(|f| f.check == "theory_proof"));
        assert!(report.findings.iter().any(|f| f.check == "theory_review"));
    }

    #[test]
    fn incomplete_proof_in_simulation_requires_explicit_disclosure() {
        let review = record_id("review-1", "theory_review", json!({}));
        let experiment = record("experiment_claim_map", json!({}));
        let report = audit(&archive(
            vec![
                record("theory_package", theory_body()),
                review.clone(),
                experiment.clone(),
            ],
            vec![],
        ));
        let findings = report
            .findings
            .iter()
            .filter(|f| f.check == "theory_proof_disclosure")
            .collect::<Vec<_>>();
        assert_eq!(findings.len(), 1, "{:?}", report.findings);
        assert_eq!(findings[0].severity, Severity::Critical);

        let mut disclosed = theory_body();
        disclosed["proof_disclosure"] = json!({
            "summary": "理论：部分证明（仿真检验中）",
            "decision": "passed_to_simulation_after_revision_limit",
            "revision_rounds": 3
        });
        let report = audit(&archive(
            vec![record("theory_package", disclosed), review, experiment],
            vec![],
        ));
        assert!(!report
            .findings
            .iter()
            .any(|f| f.check == "theory_proof_disclosure"));
    }

    #[test]
    fn empty_simulation_result_is_critical() {
        let result = record("simulation_result", json!({"shards": []}));
        let report = audit(&archive(vec![result], vec![]));
        assert!(!report.passed);
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.check == "simulation_receipt")
        );
    }

    #[test]
    fn absolute_artifact_path_is_critical() {
        let artifact = Artifact {
            id: "artifact".into(),
            project_id: "project".into(),
            run_id: Some("run".into()),
            branch_id: None,
            revision: 1,
            research_revision: 1,
            relative_path: "/tmp/secret".into(),
            original_name: "x".into(),
            media_type: "text/plain".into(),
            size: 1,
            kind: "source".into(),
            attempt_id: None,
            source: None,
            created_at: "2026-01-01T00:00:00Z".into(),
        };
        let report = audit(&archive(vec![], vec![artifact]));
        assert!(!report.passed);
        assert!(report.findings.iter().any(|f| f.check == "artifact_path"));
    }

    #[test]
    fn plaintext_secret_is_critical() {
        let record = record(
            "model_trace",
            json!({"api_key": "sk-live-secret", "token_usage": {"input_tokens": 12}}),
        );
        let report = audit(&archive(vec![record], vec![]));
        assert!(!report.passed);
        assert!(report.findings.iter().any(|f| f.check == "secret_leakage"));
    }

    #[test]
    fn broken_artifact_manifest_is_critical() {
        let artifact = record(
            "research_artifact",
            json!({
                "validation": {"passed": false, "findings": [{"path": "PAPER.md", "message": "sha mismatch"}]},
                "manifest": {"files": [], "integrity_report": ""}
            }),
        );
        let report = audit(&archive(vec![artifact], vec![]));
        assert!(!report.passed);
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.check == "artifact_manifest")
        );
    }

    #[test]
    fn attempt_running_is_critical() {
        let mut archive = archive(vec![], vec![]);
        archive.attempts.push(TaskAttempt {
            id: "attempt".into(),
            task_id: "task".into(),
            project_id: "project".into(),
            run_id: "run".into(),
            research_revision: 1,
            status: TaskStatus::Running,
            input: json!({}),
            output: None,
            error: None,
            started_at: "2026-01-01T00:00:00Z".into(),
            finished_at: None,
            external_id: None,
            usage: Usage::default(),
        });
        let report = audit(&archive);
        assert!(!report.passed);
        assert!(report.findings.iter().any(|f| f.check == "task_state"));
    }
}
