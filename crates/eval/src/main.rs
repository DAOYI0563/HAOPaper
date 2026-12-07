use anyhow::{Context, Result, bail};
use haopaper_domain::*;
use haopaper_integrity::audit;
use haopaper_orchestrator::Engine;
use haopaper_storage::{CredentialStore, Store};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Debug, Deserialize)]
struct TaskSpec {
    schema_version: u32,
    id: String,
    domain: String,
    title: String,
    goal: String,
    mode: String,
    time_limit_seconds: u64,
    checks: Vec<String>,
    rubric: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CheckResult {
    name: String,
    passed: bool,
    detail: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct TaskResult {
    id: String,
    title: String,
    domain: String,
    goal: String,
    status: String,
    duration_ms: u64,
    checks: Vec<CheckResult>,
    error: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct RunResult {
    schema_version: u32,
    run_id: String,
    started_at: String,
    finished_at: String,
    mode: String,
    tasks: Vec<TaskResult>,
    summary: RunSummary,
}

#[derive(Debug, Serialize, Deserialize)]
struct RunSummary {
    total: usize,
    passed: usize,
    failed: usize,
    errors: usize,
    regressions: Vec<String>,
}

#[derive(Default)]
struct Args {
    task: Option<String>,
    mode: String,
    compare: Option<PathBuf>,
    output: Option<PathBuf>,
    list: bool,
}

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("haopaper-eval: {error:#}");
        std::process::exit(1);
    }
}

async fn run() -> Result<()> {
    let args = parse_args()?;
    let root = workspace_root()?;
    let task_root = root.join("eval/tasks");
    let specs = load_tasks(&task_root)?;
    if args.list {
        for task in &specs {
            println!("{}\t{}", task.id, task.title);
        }
        return Ok(());
    }
    let selected = specs
        .into_iter()
        .filter(|task| args.task.as_deref().is_none_or(|id| task.id == id))
        .collect::<Vec<_>>();
    if selected.is_empty() {
        bail!("没有匹配的评测任务");
    }
    if args.mode != "mock" && args.mode != "live" {
        bail!("--mode 只能是 mock 或 live");
    }
    if selected.iter().any(|task| task.mode != args.mode) {
        bail!("所选任务不支持 --mode {}", args.mode);
    }

    let started_at = now();
    let run_id = new_id();
    let mut results = Vec::new();
    for spec in selected {
        let start = Instant::now();
        let outcome = tokio::time::timeout(
            Duration::from_secs(spec.time_limit_seconds.max(1)),
            execute(&spec),
        )
        .await;
        let (status, checks, error) = match outcome {
            Ok(Ok(checks)) => {
                let passed = checks.iter().all(|check| check.passed);
                (
                    if passed { "passed" } else { "failed" }.to_owned(),
                    checks,
                    None,
                )
            }
            Ok(Err(error)) => ("error".to_owned(), vec![], Some(format!("{error:#}"))),
            Err(_) => (
                "error".to_owned(),
                vec![],
                Some(format!("任务超时（{} 秒）", spec.time_limit_seconds)),
            ),
        };
        results.push(TaskResult {
            id: spec.id,
            title: spec.title,
            domain: spec.domain,
            goal: spec.goal,
            status,
            duration_ms: start.elapsed().as_millis() as u64,
            checks,
            error,
        });
    }

    let summary = summarize(&results);
    let finished_at = now();
    let run_result = RunResult {
        schema_version: 1,
        run_id: run_id.clone(),
        started_at,
        finished_at,
        mode: args.mode,
        tasks: results,
        summary,
    };
    let output = args
        .output
        .unwrap_or_else(|| root.join("eval/runs").join(&run_id));
    fs::create_dir_all(&output)?;
    fs::write(
        output.join("result.json"),
        serde_json::to_vec_pretty(&run_result)?,
    )?;
    fs::write(output.join("report.md"), render_report(&run_result))?;
    println!("{}", render_console(&run_result));
    println!("result: {}", output.join("result.json").display());

    if let Some(baseline) = args.compare {
        let regressions = compare_baseline(&baseline, &run_result)?;
        if !regressions.is_empty() {
            bail!("评测回归：{}", regressions.join("；"));
        }
    }
    if run_result.summary.failed > 0 || run_result.summary.errors > 0 {
        bail!(
            "评测未通过：{} passed, {} failed, {} errors",
            run_result.summary.passed,
            run_result.summary.failed,
            run_result.summary.errors
        );
    }
    Ok(())
}

async fn dispatch(engine: &Arc<Engine>, command: Command) -> Result<Value> {
    dispatch_with_request(engine, new_id(), command).await
}

async fn dispatch_with_request(
    engine: &Arc<Engine>,
    request_id: String,
    command: Command,
) -> Result<Value> {
    Ok(engine
        .dispatch(CommandEnvelope {
            version: CONTRACT_VERSION,
            request_id,
            command,
        })
        .await?)
}

async fn new_engine() -> Result<(Arc<Engine>, tempfile::TempDir)> {
    let directory = tempfile::tempdir()?;
    let store = Arc::new(Store::open(directory.path().join("workspace"))?);
    let credentials = Arc::new(CredentialStore::new(directory.path().join("credentials"))?);
    let engine = Engine::new(store, credentials)?;
    Ok((engine, directory))
}

async fn create_project(engine: &Arc<Engine>, title: &str, brief: &str) -> Result<String> {
    let value = dispatch(
        engine,
        Command::CreateProject {
            title: title.into(),
            brief: brief.into(),
            run_mode: Some(RunMode::Full),
        },
    )
    .await?;
    Ok(value["id"]
        .as_str()
        .context("CreateProject 没有返回项目 id")?
        .to_owned())
}

async fn execute(spec: &TaskSpec) -> Result<Vec<CheckResult>> {
    match spec.id.as_str() {
        "project-create" => project_create().await,
        "message-idempotency" => message_idempotency().await,
        "archive-guard" => archive_guard().await,
        "settings-revision-guard" => settings_revision_guard().await,
        "settings-context-limit" => settings_context_limit().await,
        "records-pagination" => records_pagination().await,
        "integrity-clean" => integrity_clean(),
        "integrity-broken" => integrity_broken(),
        "integrity-proof-gap" => integrity_proof_gap(),
        "artifact-export" => artifact_export(),
        "artifact-reproducibility" => artifact_reproducibility(),
        "run-control" => run_control().await,
        "branch-decisions" => branch_decisions().await,
        "policy-lifecycle" => policy_lifecycle().await,
        "pivot-queue" => pivot_queue().await,
        "policy-tool-gate" => policy_tool_gate().await,
        "signal-receipt" => signal_receipt(),
        "ml-heldout" => ml_heldout(),
        "trace-dead-end" => trace_dead_end(),
        other => bail!("任务 {other} 只有声明，没有实现"),
    }
}

async fn project_create() -> Result<Vec<CheckResult>> {
    let directory = tempfile::tempdir()?;
    let store = Arc::new(Store::open(directory.path().join("workspace"))?);
    let credentials = Arc::new(CredentialStore::new(directory.path().join("credentials"))?);
    let engine = Engine::new(store, credentials)?;
    let title = "评测项目 · 项目创建";
    let brief = "验证项目创建、初始消息与聊天任务的一致性。";
    let request_id = new_id();
    let envelope = CommandEnvelope {
        version: CONTRACT_VERSION,
        request_id,
        command: Command::CreateProject {
            title: title.into(),
            brief: brief.into(),
            run_mode: Some(RunMode::Full),
        },
    };
    let first = engine.dispatch(envelope.clone()).await?;
    let second = engine.dispatch(envelope).await?;
    let project_id = first["id"]
        .as_str()
        .context("CreateProject 没有返回项目 id")?
        .to_owned();
    let workspace = dispatch(&engine, Command::Workspace).await?;
    let snapshot = dispatch(
        &engine,
        Command::Project {
            project_id: project_id.clone(),
        },
    )
    .await?;
    let after_create = snapshot.clone();

    let receipt = dispatch(
        &engine,
        Command::SendMessage {
            project_id: project_id.clone(),
            content: "请总结当前进度".into(),
            stage: None,
            attachments: vec![],
        },
    )
    .await?;
    let snapshot = dispatch(
        &engine,
        Command::Project {
            project_id: project_id.clone(),
        },
    )
    .await?;

    let mut checks = Vec::new();
    checks.push(CheckResult {
        name: "project_created".into(),
        passed: first["id"] == second["id"]
            && workspace["projects"]
                .as_array()
                .is_some_and(|items| items.len() == 1)
            && after_create["project"]["title"] == title
            && after_create["project"]["brief"] == brief,
        detail: format!(
            "first_id={} second_id={} projects={}",
            first["id"], second["id"], workspace["projects"]
        ),
    });
    checks.push(CheckResult {
        name: "initial_message_saved".into(),
        passed: after_create["messages"]
            .as_array()
            .is_some_and(|items| items.len() == 1 && items[0]["content"] == brief),
        detail: format!("messages={}", after_create["messages"]),
    });
    checks.push(CheckResult {
        name: "duplicate_request_idempotent".into(),
        passed: first["id"] == second["id"]
            && workspace["projects"]
                .as_array()
                .is_some_and(|items| items.len() == 1),
        detail: "same request_id must not create a second project".into(),
    });
    checks.push(CheckResult {
        name: "chat_task_queued".into(),
        passed: receipt["state"] == "queued"
            && snapshot["tasks"].as_array().is_some_and(|items| {
                items
                    .iter()
                    .any(|task| task["kind"] == "chat" && task["status"] == "QUEUED")
            }),
        detail: format!("receipt={receipt} tasks={}", snapshot["tasks"]),
    });
    Ok(checks)
}

async fn message_idempotency() -> Result<Vec<CheckResult>> {
    let (engine, _directory) = new_engine().await?;
    let project_id = create_project(&engine, "评测项目 · 消息幂等", "验证消息幂等。").await?;
    let request_id = new_id();
    let command = Command::SendMessage {
        project_id: project_id.clone(),
        content: "同一条消息只能保存一次".into(),
        stage: None,
        attachments: vec![],
    };
    let first = dispatch_with_request(&engine, request_id.clone(), command.clone()).await?;
    let second = dispatch_with_request(&engine, request_id, command).await?;
    let snapshot = dispatch(&engine, Command::Project { project_id }).await?;
    let messages = snapshot["messages"].as_array().cloned().unwrap_or_default();
    let tasks = snapshot["tasks"].as_array().cloned().unwrap_or_default();
    Ok(vec![
        CheckResult {
            name: "same_receipt".into(),
            passed: first["object_id"] == second["object_id"]
                && first["state"] == "queued"
                && second["state"] == "queued",
            detail: format!("first={first} second={second}"),
        },
        CheckResult {
            name: "one_message".into(),
            passed: messages.len() == 2,
            detail: format!("messages={}", messages.len()),
        },
        CheckResult {
            name: "one_chat_task".into(),
            passed: tasks.iter().filter(|task| task["kind"] == "chat").count() == 1,
            detail: format!("tasks={}", tasks.len()),
        },
    ])
}

async fn archive_guard() -> Result<Vec<CheckResult>> {
    let (engine, _directory) = new_engine().await?;
    let project_id = create_project(&engine, "评测项目 · 归档保护", "验证归档保护。").await?;
    dispatch(
        &engine,
        Command::ControlRun {
            project_id: project_id.clone(),
            action: RunControl::Start,
        },
    )
    .await?;
    let blocked = dispatch(
        &engine,
        Command::ArchiveProject {
            project_id: project_id.clone(),
            archived: true,
        },
    )
    .await;
    let blocked_text = blocked
        .as_ref()
        .err()
        .map(|error| format!("{error:#}"))
        .unwrap_or_default();
    dispatch(
        &engine,
        Command::ControlRun {
            project_id: project_id.clone(),
            action: RunControl::Cancel,
        },
    )
    .await?;
    let archived = dispatch(
        &engine,
        Command::ArchiveProject {
            project_id: project_id.clone(),
            archived: true,
        },
    )
    .await?;
    Ok(vec![
        CheckResult {
            name: "archive_blocked".into(),
            passed: blocked.is_err() && blocked_text.contains("暂停或取消"),
            detail: blocked_text,
        },
        CheckResult {
            name: "cancel_allows_archive".into(),
            passed: archived["archived"] == true,
            detail: format!("{:?}", archived.get("archived")),
        },
    ])
}

async fn settings_revision_guard() -> Result<Vec<CheckResult>> {
    let (engine, _directory) = new_engine().await?;
    let current = dispatch(&engine, Command::ReadSettings).await?;
    let settings: Settings = serde_json::from_value(current)?;
    let stale_revision = settings.revision;
    let saved = dispatch(
        &engine,
        Command::SaveSettings {
            settings: settings.clone(),
        },
    )
    .await?;
    let mut stale = settings;
    stale.revision = stale_revision;
    let rejected = dispatch(&engine, Command::SaveSettings { settings: stale }).await;
    let rejected_text = rejected
        .as_ref()
        .err()
        .map(|error| format!("{error:#}"))
        .unwrap_or_default();
    Ok(vec![
        CheckResult {
            name: "settings_saved".into(),
            passed: saved["revision"].as_u64() == Some(u64::from(stale_revision + 1)),
            detail: format!("saved={saved}"),
        },
        CheckResult {
            name: "stale_revision_rejected".into(),
            passed: rejected.is_err() && rejected_text.contains("配置已被另一操作更新"),
            detail: rejected_text,
        },
    ])
}

async fn records_pagination() -> Result<Vec<CheckResult>> {
    let (engine, _directory) = new_engine().await?;
    let project_id = create_project(&engine, "评测项目 · 记录分页", "验证记录分页。").await?;
    for index in 0..5 {
        let record = Record {
            id: format!("note-{index}"),
            project_id: project_id.clone(),
            run_id: None,
            branch_id: None,
            revision: 1,
            research_revision: 1,
            kind: "note".into(),
            title: format!("note {index}"),
            body: json!({
                "text": if index == 2 { "a needle in the body" } else { "ordinary text" }
            }),
            evidence_kind: EvidenceKind::Inference,
            applicability: Applicability::Current,
            source_refs: vec![],
            attempt_id: None,
            created_at: "2026-01-01T00:00:00Z".into(),
        };
        engine.store.insert_record(&record)?;
    }
    let page = dispatch(
        &engine,
        Command::Records {
            project_id: project_id.clone(),
            kind: None,
            query: String::new(),
            offset: 1,
            limit: 2,
        },
    )
    .await?;
    let query = dispatch(
        &engine,
        Command::Records {
            project_id,
            kind: None,
            query: "needle".into(),
            offset: 0,
            limit: 10,
        },
    )
    .await?;
    Ok(vec![
        CheckResult {
            name: "page_metadata".into(),
            passed: page["total"] == 5
                && page["offset"] == 1
                && page["limit"] == 2
                && page["items"]
                    .as_array()
                    .is_some_and(|items| items.len() == 2),
            detail: format!("page={page}"),
        },
        CheckResult {
            name: "query_filter".into(),
            passed: query["total"] == 1
                && query["items"]
                    .as_array()
                    .is_some_and(|items| items.len() == 1 && items[0]["id"] == "note-2"),
            detail: format!("query={query}"),
        },
    ])
}

async fn settings_context_limit() -> Result<Vec<CheckResult>> {
    let (engine, _directory) = new_engine().await?;
    let current = dispatch(&engine, Command::ReadSettings).await?;
    let mut settings: Settings = serde_json::from_value(current)?;
    settings.providers.push(ModelProvider {
        id: "eval-provider".into(),
        name: "Eval Provider".into(),
        revision: 1,
        enabled: true,
        protocol: ModelProtocol::OpenaiChatCompletions,
        base_url: "http://127.0.0.1:9".into(),
        endpoint: None,
        credential_ref: None,
        auth_header: None,
        extra_headers: Default::default(),
        secret_headers: Default::default(),
        models: vec![ModelDefinition {
            id: "eval-model".into(),
            identity: "eval-model".into(),
            context_limit: Some(512),
            ..Default::default()
        }],
        models_endpoint: None,
        anthropic_version: None,
    });
    let rejected = dispatch(&engine, Command::SaveSettings { settings }).await;
    let text = rejected
        .as_ref()
        .err()
        .map(|error| format!("{error:#}"))
        .unwrap_or_default();
    Ok(vec![CheckResult {
        name: "context_limit_rejected".into(),
        passed: rejected.is_err() && text.contains("1024"),
        detail: text,
    }])
}

fn integrity_proof_gap() -> Result<Vec<CheckResult>> {
    let record = fixture_record(
        "theory_package",
        json!({
            "idea_ref": {"id": "idea", "revision": 1},
            "problem_definition": "p",
            "system_model": "s",
            "notation": [{"symbol": "x", "definition": "d", "unit": "u", "domain": "r"}],
            "assumptions": [{"id": "a1", "statement": "s", "justification": "j", "provisional": false, "evidence_refs": []}],
            "mathematical_derivation": "d",
            "claims": [{"id": "c1", "kind": "theorem", "statement": "s", "assumptions": ["a1"], "derivation": "d", "proof_status": "proved", "proof": "proof text", "proof_obligations": ["missing step"], "falsifier": "f", "evidence_refs": []}],
            "algorithm": "a",
            "complexity": "c",
            "boundary_conditions": [],
            "counterexamples": [],
            "rival_explanations": [],
            "literature_comparison": [],
            "executable_model": "e"
        }),
    );
    let report = audit(&fixture_archive(vec![record]));
    let finding = report
        .findings
        .iter()
        .find(|finding| finding.check == "theory_proof");
    Ok(vec![
        CheckResult {
            name: "audit_failed".into(),
            passed: !report.passed,
            detail: format!("counts={:?}", report.counts),
        },
        CheckResult {
            name: "theory_proof_finding".into(),
            passed: finding.is_some_and(|finding| {
                finding.severity == Severity::Critical && !finding.record_refs.is_empty()
            }),
            detail: format!("{finding:?}"),
        },
    ])
}

fn artifact_export() -> Result<Vec<CheckResult>> {
    let directory = tempfile::tempdir()?;
    let manifest = haopaper_artifact::export(&clean_archive(), directory.path())?;
    let validation = haopaper_artifact::validate(directory.path())?;
    let manifest_complete = manifest.files.len() >= 9
        && manifest
            .files
            .iter()
            .any(|file| file.path == "integrity_report.json")
        && manifest
            .records
            .iter()
            .any(|record| record.kind == "prior_work");
    let tampered = tempfile::tempdir()?;
    haopaper_artifact::export(&clean_archive(), tampered.path())?;
    std::fs::write(tampered.path().join("PAPER.md"), "tampered")?;
    let tamper_report = haopaper_artifact::validate(tampered.path())?;
    Ok(vec![
        CheckResult {
            name: "manifest_complete".into(),
            passed: manifest_complete,
            detail: format!(
                "files={} records={}",
                manifest.files.len(),
                manifest.records.len()
            ),
        },
        CheckResult {
            name: "validation_passed".into(),
            passed: validation.passed,
            detail: format!("{:?}", validation.findings),
        },
        CheckResult {
            name: "tamper_detected".into(),
            passed: !tamper_report.passed
                && tamper_report
                    .findings
                    .iter()
                    .any(|finding| finding.path == "PAPER.md"),
            detail: format!("{:?}", tamper_report.findings),
        },
    ])
}

async fn policy_tool_gate() -> Result<Vec<CheckResult>> {
    let (engine, _directory) = new_engine().await?;
    let draft = dispatch(
        &engine,
        Command::CreatePolicyDraft {
            kind: "tool_policy".into(),
            name: "disable-browser".into(),
            content: r#"{"disabled_tools":["browser"]}"#.into(),
            baseline: None,
        },
    )
    .await?;
    let id = draft["id"].as_str().context("策略缺少 id")?.to_owned();
    dispatch(
        &engine,
        Command::EvaluatePolicy {
            policy_id: id.clone(),
            metrics: json!({"passed": true}),
        },
    )
    .await?;
    let promoted = dispatch(
        &engine,
        Command::PromotePolicy {
            policy_id: id,
            reason: "security policy".into(),
        },
    )
    .await;
    let active = engine.store.promoted_policy("tool_policy")?;
    Ok(vec![
        CheckResult {
            name: "mock_tool_policy_promotion_blocked".into(),
            passed: promoted.is_err(),
            detail: format!("{promoted:?}"),
        },
        CheckResult {
            name: "unverified_tool_policy_not_applied".into(),
            passed: active.is_none(),
            detail: format!("{active:?}"),
        },
    ])
}

fn signal_receipt() -> Result<Vec<CheckResult>> {
    let shard = fixture_record(
        "simulation_shard",
        json!({
            "manifest_id": "signal-manifest",
            "receipt": {"state": "succeeded", "attempt_id": "signal-attempt"},
            "result": {"metrics": {"snr_db": 12.5, "ber": 0.001}}
        }),
    );
    let mut result = fixture_record(
        "simulation_result",
        json!({"shards": [{"id": shard.id, "revision": 1}], "review_state": "reviewed"}),
    );
    result.source_refs = vec![ObjectRef {
        id: shard.id.clone(),
        revision: 1,
    }];
    let mut archive = fixture_archive(vec![shard, result]);
    archive.attempts.push(TaskAttempt {
        id: "signal-attempt".into(),
        task_id: "signal-task".into(),
        project_id: "eval-project".into(),
        run_id: "eval-run".into(),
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
    let audit = audit(&archive);
    let directory = tempfile::tempdir()?;
    haopaper_artifact::export(&archive, directory.path())?;
    let receipts = std::fs::read_to_string(directory.path().join("evidence/receipts.json"))?;
    Ok(vec![
        CheckResult {
            name: "receipt_audit".into(),
            passed: audit.passed,
            detail: format!("{:?}", audit.findings),
        },
        CheckResult {
            name: "metrics_preserved".into(),
            passed: receipts.contains("snr_db") && receipts.contains("0.001"),
            detail: receipts,
        },
    ])
}

fn branch_fixture(status: BranchStatus, reason: Option<&str>) -> ResearchBranch {
    ResearchBranch {
        id: "domain-branch".into(),
        project_id: "eval-project".into(),
        run_id: "eval-run".into(),
        parent_id: Some("root".into()),
        title: "Domain branch".into(),
        hypothesis: "A measurable domain hypothesis".into(),
        falsifier: "A measurable failure".into(),
        status,
        research_revision: 1,
        score: Some(0.91),
        metric: Some("task_success".into()),
        dev_metric: Some(0.88),
        test_metric: Some(0.91),
        trunk_metric: Some(0.84),
        merge_margin: Some(0.05),
        held_out_ref: None,
        test_locked_at: Some("2026-01-01T00:00:00Z".into()),
        evidence_refs: vec![],
        execution: None,
        evaluation: None,
        pilot: None,
        merge_reason: if status == BranchStatus::Merged {
            reason.map(Into::into)
        } else {
            None
        },
        prune_reason: if status == BranchStatus::Pruned {
            reason.map(Into::into)
        } else {
            None
        },
        created_at: "2026-01-01T00:00:00Z".into(),
        updated_at: "2026-01-01T00:00:00Z".into(),
    }
}

fn ml_heldout() -> Result<Vec<CheckResult>> {
    let mut archive = fixture_archive(vec![]);
    archive.branches = vec![branch_fixture(
        BranchStatus::Merged,
        Some("held-out AUC above margin"),
    )];
    let audit = audit(&archive);
    let directory = tempfile::tempdir()?;
    haopaper_artifact::export(&archive, directory.path())?;
    let trace: Value = serde_json::from_slice(&std::fs::read(
        directory.path().join("trace/exploration_tree.json"),
    )?)?;
    let branch = trace["branches"]
        .as_array()
        .and_then(|items| items.first())
        .cloned()
        .unwrap_or(Value::Null);
    Ok(vec![
        CheckResult {
            name: "ml_branch_trace".into(),
            passed: branch["test_metric"] == 0.91
                && branch["trunk_metric"] == 0.84
                && branch["merge_margin"] == 0.05
                && branch["status"] == "merged",
            detail: format!("{branch}"),
        },
        CheckResult {
            name: "ml_evidence_valid".into(),
            passed: audit.passed && branch["merge_reason"] == "held-out AUC above margin",
            detail: format!("{:?}", audit.findings),
        },
    ])
}

fn trace_dead_end() -> Result<Vec<CheckResult>> {
    let mut archive = fixture_archive(vec![]);
    archive.branches = vec![branch_fixture(
        BranchStatus::Pruned,
        Some("negative result retained"),
    )];
    let audit = audit(&archive);
    let directory = tempfile::tempdir()?;
    haopaper_artifact::export(&archive, directory.path())?;
    let trace: Value = serde_json::from_slice(&std::fs::read(
        directory.path().join("trace/exploration_tree.json"),
    )?)?;
    let branch = trace["branches"]
        .as_array()
        .and_then(|items| items.first())
        .cloned()
        .unwrap_or(Value::Null);
    Ok(vec![
        CheckResult {
            name: "pruned_branch_trace".into(),
            passed: branch["status"] == "pruned",
            detail: format!("{branch}"),
        },
        CheckResult {
            name: "prune_reason_preserved".into(),
            passed: branch["prune_reason"] == "negative result retained" && audit.passed,
            detail: format!("{:?}", audit.findings),
        },
    ])
}

async fn pivot_queue() -> Result<Vec<CheckResult>> {
    let (engine, _directory) = new_engine().await?;
    let project_id = create_project(&engine, "评测项目 · Pivot", "验证 pivot 队列。").await?;
    let requested = dispatch(
        &engine,
        Command::RequestPivot {
            project_id: project_id.clone(),
            kind: "change_theory".into(),
            target_id: Some("theory-1".into()),
            reason: "新证据反驳了原假设".into(),
        },
    )
    .await?;
    let decision_id = requested["id"]
        .as_str()
        .context("pivot 缺少 id")?
        .to_owned();
    let approved = dispatch(
        &engine,
        Command::ResolvePivot {
            project_id: project_id.clone(),
            decision_id: decision_id.clone(),
            approve: true,
            reason: "证据充分".into(),
        },
    )
    .await?;
    let duplicate = dispatch(
        &engine,
        Command::ResolvePivot {
            project_id: project_id.clone(),
            decision_id,
            approve: true,
            reason: "重复".into(),
        },
    )
    .await;
    let rejected_request = dispatch(
        &engine,
        Command::RequestPivot {
            project_id: project_id.clone(),
            kind: "expand_scope".into(),
            target_id: None,
            reason: "扩大研究范围".into(),
        },
    )
    .await?;
    let rejected = dispatch(
        &engine,
        Command::ResolvePivot {
            project_id: project_id.clone(),
            decision_id: rejected_request["id"]
                .as_str()
                .context("pivot 缺少 id")?
                .to_owned(),
            approve: false,
            reason: "超出用户目标".into(),
        },
    )
    .await?;
    let proposal = Record {
        id: "scope-proposal".into(),
        project_id: project_id.clone(),
        run_id: None,
        branch_id: None,
        revision: 1,
        research_revision: 1,
        kind: "scope_change_proposal".into(),
        title: "Scope proposal".into(),
        body: json!({"state": "awaiting_user_decision", "proposed_changes": ["wider scope"]}),
        evidence_kind: EvidenceKind::Inference,
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: None,
        created_at: "2026-01-01T00:00:00Z".into(),
    };
    engine.store.insert_record(&proposal)?;
    let scope_request = dispatch(
        &engine,
        Command::RequestPivot {
            project_id: project_id.clone(),
            kind: "expand_scope".into(),
            target_id: Some("scope-proposal".into()),
            reason: "需要更宽的范围".into(),
        },
    )
    .await?;
    dispatch(
        &engine,
        Command::ResolvePivot {
            project_id: project_id.clone(),
            decision_id: scope_request["id"]
                .as_str()
                .context("scope pivot 缺少 id")?
                .to_owned(),
            approve: true,
            reason: "批准范围草案".into(),
        },
    )
    .await?;
    let proposals = dispatch(
        &engine,
        Command::Records {
            project_id: project_id.clone(),
            kind: Some("scope_change_proposal".into()),
            query: String::new(),
            offset: 0,
            limit: 10,
        },
    )
    .await?;
    let list = dispatch(&engine, Command::PivotRequests { project_id }).await?;
    Ok(vec![
        CheckResult {
            name: "pending_created".into(),
            passed: requested["status"] == "pending"
                && requested["actor"] == "system"
                && requested["choice"] == "pending",
            detail: format!("{requested}"),
        },
        CheckResult {
            name: "approval_resolved".into(),
            passed: approved["status"] == "approved"
                && approved["choice"] == "approve"
                && approved["actor"] == "local_user"
                && approved["decided_at"].is_string()
                && duplicate.is_err(),
            detail: format!("approved={approved} duplicate={duplicate:?}"),
        },
        CheckResult {
            name: "scope_approval_marks_proposal".into(),
            passed: proposals["items"].as_array().is_some_and(|items| {
                items.iter().any(|item| {
                    item["body"]["state"] == "approved_pending_brief"
                        && item["body"]["decision"] == "expand_scope"
                })
            }),
            detail: format!("{proposals}"),
        },
        CheckResult {
            name: "reject_locked".into(),
            passed: rejected["status"] == "rejected"
                && rejected["choice"] == "reject"
                && rejected["reason"]
                    .as_str()
                    .is_some_and(|reason| reason.contains("超出用户目标"))
                && list.as_array().is_some_and(|items| {
                    items.len() >= 2
                        && items.iter().any(|item| {
                            item["kind"] == "expand_scope"
                                && item["status"] == "rejected"
                                && item["reason"]
                                    .as_str()
                                    .is_some_and(|reason| reason.contains("超出用户目标"))
                        })
                }),
            detail: format!("rejected={rejected} list={list}"),
        },
    ])
}

async fn policy_lifecycle() -> Result<Vec<CheckResult>> {
    let (engine, _directory) = new_engine().await?;
    let first = dispatch(
        &engine,
        Command::CreatePolicyDraft {
            kind: "theory_prompt".into(),
            name: "v1".into(),
            content: "prompt v1".into(),
            baseline: Some("v0.1.0".into()),
        },
    )
    .await?;
    let first_id = first["id"].as_str().context("策略缺少 id")?.to_owned();
    let evaluated = dispatch(
        &engine,
        Command::EvaluatePolicy {
            policy_id: first_id.clone(),
            metrics: json!({"passed": true, "task_success": 0.8}),
        },
    )
    .await?;
    let promoted = dispatch(
        &engine,
        Command::PromotePolicy {
            policy_id: first_id.clone(),
            reason: "baseline improvement".into(),
        },
    )
    .await;
    let second = dispatch(
        &engine,
        Command::CreatePolicyDraft {
            kind: "theory_prompt".into(),
            name: "v2".into(),
            content: "prompt v2".into(),
            baseline: Some("v1".into()),
        },
    )
    .await?;
    let second_id = second["id"].as_str().context("策略缺少 id")?.to_owned();
    dispatch(
        &engine,
        Command::EvaluatePolicy {
            policy_id: second_id.clone(),
            metrics: json!({"passed": true, "task_success": 0.9}),
        },
    )
    .await?;
    let second_promoted = dispatch(
        &engine,
        Command::PromotePolicy {
            policy_id: second_id.clone(),
            reason: "higher task success".into(),
        },
    )
    .await;
    let promoted_lookup = engine.store.promoted_policy("theory_prompt")?;
    let imported = dispatch(
        &engine,
        Command::CreatePolicyDraft {
            kind: "context_compaction".into(),
            name: "imported".into(),
            content: "context v2".into(),
            baseline: Some("v0.1.0".into()),
        },
    )
    .await?;
    let report = tempfile::NamedTempFile::new()?;
    serde_json::to_writer(
        report.as_file(),
        &json!({
            "schema_version": 1,
            "run_id": "eval-run",
            "mode": "mock",
            "tasks": [],
            "summary": {"total": 3, "passed": 3, "failed": 0, "errors": 0, "regressions": []}
        }),
    )?;
    let imported_eval = dispatch(
        &engine,
        Command::ImportPolicyEvaluation {
            policy_id: imported["id"]
                .as_str()
                .context("导入策略缺少 id")?
                .to_owned(),
            path: report.path().to_string_lossy().into_owned(),
        },
    )
    .await?;
    let rolled_back = dispatch(
        &engine,
        Command::RollbackPolicy {
            policy_id: second_id,
            reason: "regression on citation validity".into(),
        },
    )
    .await;
    let policies = dispatch(&engine, Command::Policies).await?;
    let first_after = policies
        .as_array()
        .and_then(|items| items.iter().find(|policy| policy["id"] == first_id))
        .cloned()
        .unwrap_or(Value::Null);
    Ok(vec![
        CheckResult {
            name: "draft_evaluated".into(),
            passed: first["status"] == "draft" && evaluated["status"] == "evaluated",
            detail: format!("first={first} evaluated={evaluated}"),
        },
        CheckResult {
            name: "import_eval_result".into(),
            passed: imported_eval["status"] == "evaluated"
                && imported_eval["metrics"]["total"] == 3
                && imported_eval["metrics"]["passed"] == true,
            detail: format!("{imported_eval}"),
        },
        CheckResult {
            name: "mock_promotion_blocked".into(),
            passed: promoted.is_err()
                && second_promoted.is_err()
                && first_after["status"] == "evaluated"
                && first_after["metrics"]["verified_live"] == false,
            detail: format!(
                "first_after={first_after} first={promoted:?} second={second_promoted:?}"
            ),
        },
        CheckResult {
            name: "unpromoted_rollback_blocked".into(),
            passed: rolled_back.is_err(),
            detail: format!("{rolled_back:?}"),
        },
        CheckResult {
            name: "mock_never_enters_promoted_lookup".into(),
            passed: promoted_lookup.is_none(),
            detail: format!("{promoted_lookup:?}"),
        },
    ])
}

/// Mock evaluation data still traverses the production manifest/result validator.
fn branch_result_fixture(
    store: &Store,
    project: &Project,
    branch: Option<&str>,
    value: f64,
) -> Result<ObjectRef> {
    let attempt = new_id();
    let shard = new_id();
    let manifest = new_id();
    let owner = json!({"run_id":project.active_run_id,"instance_id":new_id(),"generation":1});
    let reference = json!({"id":new_id(),"revision":1});
    let frozen = json!({"contract_version":CONTRACT_VERSION,"id":manifest,"project_id":project.id,"run_id":project.active_run_id,"attempt_id":attempt,"research_revision":1,"theory_ref":reference,"experiment_ref":reference,"code_ref":reference,"git_commit":null,"purpose":"validation","proof_obligation_refs":[],"language":"python","target_id":"mock","runtime_profile_id":"mock","runtime_version":"3.12","executable":"python","uv_executable":null,"environment_directory":"mock","environment_setup_revision":1,"dependencies":[],"dependency_snapshot":"frozen mock fixture","required_toolboxes":[],"entrypoint":"main.py","test_entrypoint":"test.py","parameter_space":{},"seeds":[42],"baseline_implementations":[],"shards":[{"id":shard,"seed":42,"parameters":{"n":10},"experiment_id":"heldout","baseline":null}],"metrics":[{"name":"task_success","unit":"ratio","definition":"heldout task success","direction":"maximize"}],"cpu":1,"memory_mb":128,"gpu_devices":[],"expected_outputs":["result.json"],"operation_timeout_seconds":10,"heartbeat_seconds":1,"result_schema":1,"owner":owner});
    let record = Record {
        id: new_id(),
        project_id: project.id.clone(),
        run_id: Some(project.active_run_id.clone()),
        branch_id: branch.map(str::to_owned),
        revision: 1,
        research_revision: 1,
        kind: "simulation_shard".into(),
        title: "Validated mock shard".into(),
        body: json!({"manifest_id":manifest,"receipt":{"contract_version":CONTRACT_VERSION,"manifest_id":manifest,"run_id":project.active_run_id,"attempt_id":attempt,"shard_id":shard,"owner":owner,"backend":"mock","scheduler_id":null,"state":"succeeded","supervisor_pid":1,"process_pid":2,"process_start":"mock","boot_id":"mock","submitted_at":now(),"started_at":now(),"finished_at":now(),"heartbeat_at":now(),"exit_code":0,"elapsed_seconds":1.0,"error":null,"output_directory":"mock","artifacts":[]},"result":{"schema_version":1,"run_id":project.active_run_id,"attempt_id":attempt,"shard_id":shard,"seed":42,"parameters":{"n":10},"metrics":[{"name":"task_success","unit":"ratio","value":value,"standard_error":null,"sample_count":10,"method":"mean","conditions":{"split":"heldout"}}],"files":[],"notes":[]}}),
        evidence_kind: EvidenceKind::Simulation,
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: Some(attempt),
        created_at: now(),
    };
    store.insert_record(&record)?;
    let shard_ref = ObjectRef {
        id: record.id.clone(),
        revision: 1,
    };
    let summary = Record {
        id: new_id(),
        kind: "simulation_result".into(),
        body: json!({"manifest":frozen,"shards":[shard_ref]}),
        source_refs: vec![shard_ref],
        ..record
    };
    store.insert_record(&summary)?;
    Ok(ObjectRef {
        id: summary.id,
        revision: 1,
    })
}

async fn branch_decisions() -> Result<Vec<CheckResult>> {
    let (engine, _directory) = new_engine().await?;
    let project_id = create_project(&engine, "评测项目 · 分支决策", "验证分支状态机。").await?;
    let snapshot = dispatch(
        &engine,
        Command::Project {
            project_id: project_id.clone(),
        },
    )
    .await?;
    let root_id = snapshot["branches"][0]["id"]
        .as_str()
        .context("项目缺少 root branch")?
        .to_owned();
    let first = dispatch(
        &engine,
        Command::CreateBranch {
            project_id: project_id.clone(),
            parent_id: Some(root_id.clone()),
            title: "Robust loss".into(),
            hypothesis: "鲁棒损失降低尾部误差".into(),
            falsifier: "尾部误差没有下降".into(),
        },
    )
    .await?;
    let first_id = first["id"].as_str().context("分支缺少 id")?.to_owned();
    let activated = dispatch(
        &engine,
        Command::ActivateBranch {
            project_id: project_id.clone(),
            branch_id: first_id.clone(),
        },
    )
    .await?;
    let prune_request = dispatch(
        &engine,
        Command::RequestPivot {
            project_id: project_id.clone(),
            kind: "prune_branch".into(),
            target_id: Some(first_id),
            reason: "负结果：尾误差上升".into(),
        },
    )
    .await?;
    dispatch(
        &engine,
        Command::ResolvePivot {
            project_id: project_id.clone(),
            decision_id: prune_request["id"]
                .as_str()
                .context("剪枝 pivot 缺少 id")?
                .to_owned(),
            approve: true,
            reason: "确认剪枝".into(),
        },
    )
    .await?;
    let second = dispatch(
        &engine,
        Command::CreateBranch {
            project_id: project_id.clone(),
            parent_id: Some(root_id),
            title: "Held-out replication".into(),
            hypothesis: "效应在留出数据上复现".into(),
            falsifier: "效应在留出数据上消失".into(),
        },
    )
    .await?;
    let second_id = second["id"].as_str().context("分支缺少 id")?.to_owned();
    dispatch(
        &engine,
        Command::ActivateBranch {
            project_id: project_id.clone(),
            branch_id: second_id.clone(),
        },
    )
    .await?;
    for (suffix, kind, body) in [
        (
            "simulation",
            "simulation_result",
            json!({"shards": [], "review_state": "reviewed"}),
        ),
        (
            "integrity",
            "integrity_report",
            json!({"passed": true, "findings": []}),
        ),
    ] {
        engine.store.insert_record(&Record {
            id: format!("branch-{suffix}"),
            project_id: project_id.clone(),
            run_id: None,
            branch_id: Some(second_id.clone()),
            revision: 1,
            research_revision: 1,
            kind: kind.into(),
            title: kind.into(),
            body,
            evidence_kind: EvidenceKind::Inference,
            applicability: Applicability::Current,
            source_refs: vec![],
            attempt_id: None,
            created_at: "2026-01-01T00:00:00Z".into(),
        })?;
    }
    dispatch(
        &engine,
        Command::RecordBranchEvaluation {
            project_id: project_id.clone(),
            branch_id: second_id.clone(),
            metric: Some("task_success".into()),
            score: Some(0.9),
            dev_metric: Some(0.85),
            test_metric: Some(0.9),
            trunk_metric: Some(0.8),
            merge_margin: Some(0.05),
            held_out_ref: None,
        },
    )
    .await?;
    let manual_rejected = engine
        .store
        .merge_branch(
            &new_id(),
            &project_id,
            &second_id,
            "manual metrics must not merge",
        )
        .is_err();
    let project = engine.store.project(&project_id)?;
    let held_out_ref = branch_result_fixture(&engine.store, &project, Some(&second_id), 0.9)?;
    let trunk_ref = branch_result_fixture(&engine.store, &project, None, 0.8)?;
    let binding = dispatch(
        &engine,
        Command::BindBranchEvaluation {
            project_id: project_id.clone(),
            branch_id: second_id.clone(),
            metric: "task_success".into(),
            held_out_ref,
            trunk_ref,
            merge_margin: 0.05,
        },
    )
    .await?;
    let merge_request = dispatch(
        &engine,
        Command::RequestPivot {
            project_id: project_id.clone(),
            kind: "merge_branch".into(),
            target_id: Some(second_id),
            reason: "留出指标超过主线".into(),
        },
    )
    .await?;
    dispatch(
        &engine,
        Command::ResolvePivot {
            project_id: project_id.clone(),
            decision_id: merge_request["id"]
                .as_str()
                .context("合并 pivot 缺少 id")?
                .to_owned(),
            approve: true,
            reason: "确认合并".into(),
        },
    )
    .await?;
    let tree = dispatch(
        &engine,
        Command::BranchTree {
            project_id: project_id.clone(),
        },
    )
    .await?;
    let snapshot = dispatch(&engine, Command::Project { project_id }).await?;
    let decisions = dispatch(
        &engine,
        Command::PivotRequests {
            project_id: snapshot["project"]["id"]
                .as_str()
                .context("项目缺少 id")?
                .to_owned(),
        },
    )
    .await?;
    let branches = snapshot["branches"].as_array().cloned().unwrap_or_default();
    let pruned = branches
        .iter()
        .find(|branch| branch["title"] == "Robust loss")
        .cloned()
        .unwrap_or(Value::Null);
    let merged = branches
        .iter()
        .find(|branch| branch["title"] == "Held-out replication")
        .cloned()
        .unwrap_or(Value::Null);
    Ok(vec![
        CheckResult {
            name: "root_and_children".into(),
            passed: snapshot["branches"]
                .as_array()
                .is_some_and(|items| items.len() == 3)
                && tree.as_array().is_some_and(|items| items.len() == 3)
                && activated["status"] == "active",
            detail: format!("tree={tree} snapshot={}", snapshot["branches"]),
        },
        CheckResult {
            name: "prune_keeps_reason".into(),
            passed: pruned["status"] == "pruned"
                && pruned["prune_reason"]
                    .as_str()
                    .is_some_and(|reason| reason.contains("负结果：尾误差上升")),
            detail: format!("{pruned}"),
        },
        CheckResult {
            name: "manual_metrics_rejected_and_results_bound".into(),
            passed: manual_rejected
                && binding["evaluation"]["direction"] == "maximize"
                && binding["test_metric"] == 0.9
                && binding["trunk_metric"] == 0.8
                && merged["evaluation"].is_object(),
            detail: format!("manual_rejected={manual_rejected} binding={binding}"),
        },
        CheckResult {
            name: "merge_keeps_reason".into(),
            passed: merged["status"] == "merged"
                && merged["merge_reason"]
                    .as_str()
                    .is_some_and(|reason| reason.contains("留出指标超过主线")),
            detail: format!("{merged}"),
        },
        CheckResult {
            name: "decisions_persisted".into(),
            passed: snapshot["pivot_decisions"]
                .as_array()
                .is_some_and(|items| items.len() == 2)
                && decisions.as_array().is_some_and(|items| {
                    items.len() == 2
                        && items.iter().any(|item| item["kind"] == "merge_branch")
                        && items.iter().any(|item| item["kind"] == "prune_branch")
                }),
            detail: format!(
                "snapshot={} decisions={decisions}",
                snapshot["pivot_decisions"]
            ),
        },
    ])
}

fn artifact_reproducibility() -> Result<Vec<CheckResult>> {
    let first = tempfile::tempdir()?;
    let second = tempfile::tempdir()?;
    let a = haopaper_artifact::export(&clean_archive(), first.path())?;
    let b = haopaper_artifact::export(&clean_archive(), second.path())?;
    let same_hashes = a.files == b.files;
    let same_paper = std::fs::read(first.path().join("PAPER.md"))?
        == std::fs::read(second.path().join("PAPER.md"))?;
    let same_manifest = std::fs::read(first.path().join("manifest.json"))?
        == std::fs::read(second.path().join("manifest.json"))?;
    Ok(vec![
        CheckResult {
            name: "same_hashes".into(),
            passed: same_hashes,
            detail: format!(
                "first={} files second={} files",
                a.files.len(),
                b.files.len()
            ),
        },
        CheckResult {
            name: "same_paper".into(),
            passed: same_paper,
            detail: "PAPER.md bytes compared".into(),
        },
        CheckResult {
            name: "same_manifest".into(),
            passed: same_manifest,
            detail: "manifest.json bytes compared".into(),
        },
    ])
}

async fn run_control() -> Result<Vec<CheckResult>> {
    let (engine, _directory) = new_engine().await?;
    let project_id = create_project(&engine, "评测项目 · 运行控制", "验证运行状态转换。").await?;
    let initial = dispatch(
        &engine,
        Command::Project {
            project_id: project_id.clone(),
        },
    )
    .await?;
    let start = dispatch(
        &engine,
        Command::ControlRun {
            project_id: project_id.clone(),
            action: RunControl::Start,
        },
    )
    .await?;
    let queued = dispatch(
        &engine,
        Command::Project {
            project_id: project_id.clone(),
        },
    )
    .await?;
    let pause = dispatch(
        &engine,
        Command::ControlRun {
            project_id: project_id.clone(),
            action: RunControl::Pause,
        },
    )
    .await?;
    let paused = dispatch(
        &engine,
        Command::Project {
            project_id: project_id.clone(),
        },
    )
    .await?;
    let cancel = dispatch(
        &engine,
        Command::ControlRun {
            project_id: project_id.clone(),
            action: RunControl::Cancel,
        },
    )
    .await?;
    let cancelled = dispatch(&engine, Command::Project { project_id }).await?;
    Ok(vec![
        CheckResult {
            name: "start_queues".into(),
            passed: initial["run"]["status"] == "PAUSED"
                && start["state"] == "QUEUED"
                && queued["run"]["status"] == "QUEUED",
            detail: format!(
                "initial={} start={} queued={}",
                initial["run"]["status"], start["state"], queued["run"]["status"]
            ),
        },
        CheckResult {
            name: "pause_pauses".into(),
            passed: pause["state"] == "PAUSED" && paused["run"]["status"] == "PAUSED",
            detail: format!(
                "pause={} paused={}",
                pause["state"], paused["run"]["status"]
            ),
        },
        CheckResult {
            name: "cancel_cancels".into(),
            passed: cancel["state"] == "CANCELLED" && cancelled["run"]["status"] == "CANCELLED",
            detail: format!(
                "cancel={} cancelled={}",
                cancel["state"], cancelled["run"]["status"]
            ),
        },
    ])
}

fn integrity_clean() -> Result<Vec<CheckResult>> {
    let report = audit(&clean_archive());
    Ok(vec![
        CheckResult {
            name: "audit_passed".into(),
            passed: report.passed,
            detail: format!("passed={} findings={:?}", report.passed, report.findings),
        },
        CheckResult {
            name: "no_findings".into(),
            passed: report.findings.is_empty(),
            detail: format!("counts={:?}", report.counts),
        },
    ])
}

fn integrity_broken() -> Result<Vec<CheckResult>> {
    let mut record = fixture_record("evidence_claim", json!({"quote": "a quoted sentence"}));
    record.source_refs.push(ObjectRef {
        id: "does-not-exist".into(),
        revision: 1,
    });
    let report = audit(&fixture_archive(vec![record]));
    let finding = report
        .findings
        .iter()
        .find(|finding| finding.check == "reference_integrity");
    Ok(vec![
        CheckResult {
            name: "audit_failed".into(),
            passed: !report.passed,
            detail: format!("passed={} counts={:?}", report.passed, report.counts),
        },
        CheckResult {
            name: "reference_finding_present".into(),
            passed: finding.is_some_and(|finding| {
                finding.severity == Severity::Critical && !finding.record_refs.is_empty()
            }),
            detail: format!("{finding:?}"),
        },
    ])
}

fn clean_archive() -> ResearchArchive {
    fixture_archive(vec![fixture_record(
        "prior_work",
        json!({
            "identity_verified": true,
            "title": "A verified paper",
            "source_id": "doi:10.0000/eval"
        }),
    )])
}

fn fixture_archive(records: Vec<Record>) -> ResearchArchive {
    ResearchArchive {
        format_version: 1,
        snapshot_id: "eval-snapshot".into(),
        snapshot_at: "2026-01-01T00:00:00Z".into(),
        project: Project {
            id: "eval-project".into(),
            title: "Eval fixture".into(),
            brief: "A deterministic fixture.".into(),
            revision: 1,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
            archived: false,
            active_run_id: "eval-run".into(),
            run_mode: RunMode::default(),
        },
        run: ResearchRun {
            id: "eval-run".into(),
            project_id: "eval-project".into(),
            research_revision: 1,
            stage: Stage::ResearchPackage,
            status: RunStatus::Paused,
            reason: None,
            outcome: None,
            iteration_count: 0,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
            owner_id: "eval-owner".into(),
            owner_generation: 1,
            handed_off: false,
            recovery_pending: false,
            usage: Usage::default(),
        },
        records,
        branches: vec![],
        pivot_decisions: vec![],
        artifacts: vec![],
        tasks: vec![],
        attempts: vec![],
        revisions: vec![],
        messages: vec![],
        checkpoints: vec![],
    }
}

fn fixture_record(kind: &str, body: Value) -> Record {
    Record {
        id: format!("{kind}-1"),
        project_id: "eval-project".into(),
        run_id: Some("eval-run".into()),
        branch_id: None,
        revision: 1,
        research_revision: 1,
        kind: kind.into(),
        title: kind.into(),
        body,
        evidence_kind: EvidenceKind::Inference,
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: None,
        created_at: "2026-01-01T00:00:00Z".into(),
    }
}

fn summarize(tasks: &[TaskResult]) -> RunSummary {
    RunSummary {
        total: tasks.len(),
        passed: tasks.iter().filter(|task| task.status == "passed").count(),
        failed: tasks.iter().filter(|task| task.status == "failed").count(),
        errors: tasks.iter().filter(|task| task.status == "error").count(),
        regressions: vec![],
    }
}

fn compare_baseline(path: &Path, current: &RunResult) -> Result<Vec<String>> {
    let baseline: RunResult = serde_json::from_slice(
        &fs::read(path).with_context(|| format!("无法读取 baseline {}", path.display()))?,
    )
    .with_context(|| format!("baseline 不是有效的评测结果：{}", path.display()))?;
    let before = baseline
        .tasks
        .iter()
        .map(|task| (task.id.as_str(), task.status.as_str()))
        .collect::<std::collections::BTreeMap<_, _>>();
    let mut regressions = Vec::new();
    for task in &current.tasks {
        if let Some(status) = before.get(task.id.as_str())
            && *status == "passed"
            && task.status != "passed"
        {
            regressions.push(format!("{}: {} -> {}", task.id, status, task.status));
        }
    }
    Ok(regressions)
}

fn render_console(run: &RunResult) -> String {
    let mut output = format!(
        "haopaper-eval {} · {} tasks · {} passed · {} failed · {} errors\n",
        run.run_id, run.summary.total, run.summary.passed, run.summary.failed, run.summary.errors
    );
    for task in &run.tasks {
        output.push_str(&format!(
            "  {:<20} {:<7} {:>6} ms  {}\n",
            task.id, task.status, task.duration_ms, task.title
        ));
        if let Some(error) = &task.error {
            output.push_str(&format!("    error: {error}\n"));
        }
        for check in &task.checks {
            output.push_str(&format!(
                "    [{}] {}: {}\n",
                if check.passed { "ok" } else { "fail" },
                check.name,
                check.detail
            ));
        }
    }
    output
}

fn render_report(run: &RunResult) -> String {
    let mut output = format!(
        "# HAOPaper Eval Report\n\n- Run: `{}`\n- Mode: `{}`\n- Started: `{}`\n- Finished: `{}`\n- Summary: {} total, {} passed, {} failed, {} errors\n\n",
        run.run_id,
        run.mode,
        run.started_at,
        run.finished_at,
        run.summary.total,
        run.summary.passed,
        run.summary.failed,
        run.summary.errors
    );
    output.push_str("| Task | Status | Duration |\n| --- | --- | --- |\n");
    for task in &run.tasks {
        output.push_str(&format!(
            "| `{}` | {} | {} ms |\n",
            task.id, task.status, task.duration_ms
        ));
    }
    for task in &run.tasks {
        output.push_str(&format!(
            "\n## {}\n\n{}\n\n{}\n\n",
            task.id, task.title, task.goal
        ));
        if let Some(error) = &task.error {
            output.push_str(&format!("**Error**: `{error}`\n\n"));
        }
        for check in &task.checks {
            output.push_str(&format!(
                "- [{}] `{}`: {}\n",
                if check.passed { "x" } else { " " },
                check.name,
                check.detail
            ));
        }
    }
    output
}

fn load_tasks(root: &Path) -> Result<Vec<TaskSpec>> {
    let mut tasks = Vec::new();
    for entry in fs::read_dir(root).with_context(|| format!("无法读取 {}", root.display()))? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let path = entry.path().join("task.json");
        if !path.is_file() {
            continue;
        }
        let spec: TaskSpec = serde_json::from_slice(&fs::read(&path)?)
            .with_context(|| format!("无法解析 {}", path.display()))?;
        if spec.schema_version != 1 {
            bail!("{} 的 schema_version 不受支持", spec.id);
        }
        if spec.checks.is_empty() {
            bail!("{} 没有声明检查项", spec.id);
        }
        if !entry.path().join(&spec.rubric).is_file() {
            bail!("{} 缺少 rubric {}", spec.id, spec.rubric);
        }
        tasks.push(spec);
    }
    tasks.sort_by(|a, b| a.id.cmp(&b.id));
    if tasks.is_empty() {
        bail!("{} 下没有评测任务", root.display());
    }
    Ok(tasks)
}

fn parse_args() -> Result<Args> {
    let mut args = Args {
        mode: "mock".into(),
        ..Default::default()
    };
    let mut iter = std::env::args().skip(1);
    while let Some(argument) = iter.next() {
        match argument.as_str() {
            "--all" => {}
            "--list" => args.list = true,
            "--help" | "-h" => {
                println!(
                    "haopaper-eval [--task ID] [--mode mock|live] [--compare PATH] [--output DIR] [--all] [--list]"
                );
                std::process::exit(0);
            }
            "--task" => args.task = Some(iter.next().context("--task 需要任务 ID")?),
            "--mode" => args.mode = iter.next().context("--mode 需要 mock 或 live")?,
            "--compare" => {
                args.compare = Some(PathBuf::from(iter.next().context("--compare 需要路径")?))
            }
            "--output" => {
                args.output = Some(PathBuf::from(iter.next().context("--output 需要目录")?))
            }
            other if other.starts_with("--task=") => {
                args.task = Some(other["--task=".len()..].to_owned());
            }
            other if other.starts_with("--mode=") => {
                args.mode = other["--mode=".len()..].to_owned();
            }
            other if other.starts_with("--compare=") => {
                args.compare = Some(PathBuf::from(&other["--compare=".len()..]));
            }
            other if other.starts_with("--output=") => {
                args.output = Some(PathBuf::from(&other["--output=".len()..]));
            }
            other => bail!("未知参数 {other}；使用 --help 查看用法"),
        }
    }
    Ok(args)
}

fn workspace_root() -> Result<PathBuf> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    Ok(fs::canonicalize(path)?)
}
