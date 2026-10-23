use haopaper_domain::*;
use haopaper_report::{export, redact, render_markdown};
use serde_json::json;
use std::{fs, path::Path};

fn fixture(root: &Path) -> ResearchArchive {
    let project_id = new_id();
    let run_id = new_id();
    let id = new_id();
    let path = format!("research/{project_id}/sources/paper.pdf");
    fs::create_dir_all(root.join(&path).parent().unwrap()).unwrap();
    fs::write(root.join(&path), b"%PDF-fixture").unwrap();
    let artifact = Artifact {
        id: id.clone(),
        project_id: project_id.clone(),
        run_id: Some(run_id.clone()),
        branch_id: None,
        revision: 1,
        research_revision: 1,
        relative_path: path,
        original_name: "paper.pdf".into(),
        media_type: "application/pdf".into(),
        size: 12,
        kind: "source_pdf".into(),
        attempt_id: None,
        source: None,
        created_at: now(),
    };
    let record = Record {
        id: new_id(),
        project_id: project_id.clone(),
        run_id: Some(run_id.clone()),
        branch_id: None,
        revision: 1,
        research_revision: 1,
        kind: "evidence_claim".into(),
        title: "原文证据".into(),
        body: json!({"paper_id":id,"extraction":{"page":2,"quote":"variance = 1/n","statement":"$\\sigma^2/n$"},"proof_status":"proof_pending","api_key":"never_export","token_usage":{"input_tokens":17}}),
        evidence_kind: EvidenceKind::Literature,
        applicability: Applicability::Current,
        source_refs: vec![ObjectRef { id, revision: 1 }],
        attempt_id: None,
        created_at: now(),
    };
    ResearchArchive {
        format_version: 1,
        snapshot_id: new_id(),
        snapshot_at: now(),
        project: Project {
            id: project_id.clone(),
            title: "Snapshot <script>alert(1)</script>".into(),
            brief: "我想研究样本均值。".into(),
            revision: 1,
            created_at: now(),
            updated_at: now(),
            archived: false,
            active_run_id: run_id.clone(),
        },
        run: ResearchRun {
            id: run_id,
            project_id,
            research_revision: 1,
            stage: Stage::EvidenceMapping,
            status: RunStatus::Paused,
            reason: Some("stage export".into()),
            outcome: None,
            iteration_count: 0,
            created_at: now(),
            updated_at: now(),
            owner_id: new_id(),
            owner_generation: 1,
            handed_off: false,
            recovery_pending: false,
            usage: Usage::default(),
        },
        records: vec![record],
        branches: vec![],
        pivot_decisions: vec![],
        artifacts: vec![artifact],
        tasks: vec![],
        attempts: vec![],
        revisions: vec![],
        messages: vec![],
        checkpoints: vec![],
    }
}
fn assets(root: &Path) {
    fs::create_dir_all(root.join("fonts")).unwrap();
    for name in [
        "katex.min.js",
        "katex.min.css",
        "math.js",
        "LICENSE-katex.txt",
    ] {
        fs::write(root.join(name), "fixture").unwrap();
    }
}

#[test]
fn frozen_html_markdown_and_materials_move_together() {
    let root = tempfile::tempdir().unwrap();
    let workspace = root.path().join("workspace");
    let a = fixture(&workspace);
    let reading = root.path().join("reading");
    assets(&reading);
    let output = root.path().join("export");
    let result = export(&a, &workspace, &output, &reading).unwrap();
    assert!(result.missing_artifacts.is_empty());
    assert_eq!(result.research_revision, 1);
    let moved = root.path().join("moved");
    fs::rename(output, &moved).unwrap();
    let html = fs::read_to_string(moved.join("index.html")).unwrap();
    let markdown = fs::read_to_string(moved.join("report.md")).unwrap();
    assert!(html.contains(&a.snapshot_id));
    assert!(markdown.contains(&a.snapshot_id));
    assert!(html.contains("assets/katex.min.js"));
    assert!(!html.contains("<script>alert(1)</script>"));
    assert!(html.contains("proof pending") || html.contains("proof_pending"));
    let index: serde_json::Value =
        serde_json::from_slice(&fs::read(moved.join("index.json")).unwrap()).unwrap();
    for path in index["artifacts"].as_object().unwrap().values() {
        assert!(moved.join(path.as_str().unwrap()).is_file());
    }
    let data =
        fs::read_to_string(moved.join(format!("03_evidence_map/{}-1.json", a.records[0].id)))
            .unwrap();
    assert!(!data.contains("never_export"));
    assert!(data.contains("input_tokens"));
    let chapter = fs::read_to_string(moved.join("03_evidence_map/README.md")).unwrap();
    assert!(chapter.contains("../materials/"));
    assert!(
        export(&a, &workspace, &moved, &reading).is_err(),
        "published exports must not be overwritten"
    );
}

#[test]
fn missing_artifact_is_a_visible_gap() {
    let root = tempfile::tempdir().unwrap();
    let workspace = root.path().join("workspace");
    let a = fixture(&workspace);
    fs::remove_file(workspace.join(&a.artifacts[0].relative_path)).unwrap();
    let reading = root.path().join("reading");
    assets(&reading);
    let result = export(&a, &workspace, &root.path().join("export"), &reading).unwrap();
    assert_eq!(result.missing_artifacts.len(), 1);
    assert_eq!(result.validation_scope, "simulation");
}

#[test]
fn untrusted_markdown_and_export_credentials_are_not_active() {
    let html = render_markdown(
        "<script>window.__TAURI__.core.invoke('evil')</script>\n\n[click](javascript:alert(1))\n\n![external](https://tracker.test/pixel)\n\n$\\alpha+1$",
    );
    assert!(!html.contains("<script>"));
    assert!(!html.contains("href=\"javascript:"));
    assert!(!html.contains("src=\"https://tracker"));
    assert!(html.contains("class=\"math inline\""));
    let mut data = json!({"api_key":"secret","token_usage":{"input_tokens":8},"url":"https://user:pass@example.org/v1?api_key=secret&query=paper"});
    redact(&mut data);
    assert_eq!(data["token_usage"]["input_tokens"], 8);
    assert!(!data.to_string().contains("secret"));
    assert!(!data["url"].as_str().unwrap().contains("user:pass"));
}
