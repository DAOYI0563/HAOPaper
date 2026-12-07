use haopaper_domain::*;
use haopaper_integrity::audit;
use serde_json::json;

fn project() -> Project {
    Project {
        id: "project".into(),
        title: "Fixture".into(),
        brief: "brief".into(),
        revision: 1,
        created_at: "2026-01-01T00:00:00Z".into(),
        updated_at: "2026-01-01T00:00:00Z".into(),
        archived: false,
        active_run_id: "run".into(),
        run_mode: RunMode::default(),
    }
}

fn run() -> ResearchRun {
    ResearchRun {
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
    }
}

fn record(kind: &str, body: serde_json::Value) -> Record {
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
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: None,
        created_at: "2026-01-01T00:00:00Z".into(),
    }
}

fn archive(records: Vec<Record>, artifacts: Vec<Artifact>) -> ResearchArchive {
    ResearchArchive {
        format_version: 1,
        snapshot_id: "snapshot".into(),
        snapshot_at: "2026-01-01T00:00:00Z".into(),
        project: project(),
        run: run(),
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

fn assert_check(archive: ResearchArchive, check: &str) {
    let report = audit(&archive);
    assert!(
        !report.passed,
        "{check} should be critical: {:?}",
        report.findings
    );
    assert!(
        report.findings.iter().any(|finding| finding.check == check),
        "missing {check}: {:?}",
        report.findings
    );
}

#[test]
fn missing_reference() {
    let mut record = record("evidence_claim", json!({"quote": "quote"}));
    record.source_refs.push(ObjectRef {
        id: "missing".into(),
        revision: 1,
    });
    assert_check(archive(vec![record], vec![]), "reference_integrity");
}

#[test]
fn proved_without_closed_obligations() {
    let theory = record(
        "theory_package",
        json!({
            "idea_ref": {"id": "idea", "revision": 1},
            "problem_definition": "p", "system_model": "s",
            "notation": [{"symbol": "x", "definition": "d", "unit": "u", "domain": "r"}],
            "assumptions": [{"id": "a1", "statement": "s", "justification": "j", "provisional": false, "evidence_refs": []}],
            "mathematical_derivation": "d",
            "claims": [{"id": "c1", "kind": "theorem", "statement": "s", "assumptions": ["a1"], "derivation": "d", "proof_status": "proved", "proof": "proof", "proof_obligations": ["open"], "falsifier": "f", "evidence_refs": []}],
            "algorithm": "a", "complexity": "c", "boundary_conditions": [], "counterexamples": [],
            "rival_explanations": [], "literature_comparison": [], "executable_model": "e",
            "review_state": "reviewed", "review_ref": {"id": "review", "revision": 1}
        }),
    );
    assert_check(archive(vec![theory], vec![]), "theory_proof");
}

#[test]
fn unverified_citation() {
    assert_check(
        archive(
            vec![record(
                "prior_work",
                json!({"identity_verified": false, "title": "Paper", "source_id": "doi:1"}),
            )],
            vec![],
        ),
        "citation_identity",
    );
}

#[test]
fn empty_simulation_result() {
    assert_check(
        archive(
            vec![record("simulation_result", json!({"shards": []}))],
            vec![],
        ),
        "simulation_receipt",
    );
}

#[test]
fn unknown_task() {
    let mut value = archive(vec![], vec![]);
    value.tasks.push(ResearchTask {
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
        attempt_id: None,
    });
    assert_check(value, "task_state");
}

#[test]
fn absolute_artifact_path() {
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
    assert_check(archive(vec![], vec![artifact]), "artifact_path");
}

#[test]
fn broken_artifact_manifest() {
    assert_check(
        archive(
            vec![record(
                "research_artifact",
                json!({"validation": {"passed": false}, "manifest": {"files": [], "integrity_report": ""}}),
            )],
            vec![],
        ),
        "artifact_manifest",
    );
}

#[test]
fn secret_leakage() {
    assert_check(
        archive(
            vec![record("model_trace", json!({"api_key": "sk-live"}))],
            vec![],
        ),
        "secret_leakage",
    );
}

/// A research package must say which run mode produced it, so a fast result is
/// never read as a fully verified one. Like the other package gaps this is a
/// Major finding: visible in the report, not a hard block.
#[test]
fn package_without_run_mode() {
    let missing = audit(&archive(
        vec![record(
            "research_package",
            json!({"directory": "export/one", "missing_artifacts": []}),
        )],
        vec![],
    ));
    assert!(
        missing
            .findings
            .iter()
            .any(|finding| finding.check == "package_gap"
                && finding.message.contains("运行模式")),
        "{:?}",
        missing.findings
    );
    let stated = audit(&archive(
        vec![record(
            "research_package",
            json!({"directory":"export/one","missing_artifacts":[],"run_mode":"fast"}),
        )],
        vec![],
    ));
    assert!(
        !stated
            .findings
            .iter()
            .any(|finding| finding.check == "package_gap"),
        "{:?}",
        stated.findings
    );
}

#[test]
fn audit_does_not_mutate_archive() {
    let fixture = archive(
        vec![record(
            "prior_work",
            json!({"identity_verified": true, "title": "Paper", "source_id": "doi:1"}),
        )],
        vec![],
    );
    let before = serde_json::to_value(&fixture).unwrap();
    let _ = audit(&fixture);
    let after = serde_json::to_value(&fixture).unwrap();
    assert_eq!(before, after);
}
