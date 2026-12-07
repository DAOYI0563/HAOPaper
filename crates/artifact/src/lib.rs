use anyhow::{Context, Result, bail};
use haopaper_domain::{IntegrityReport, ObjectRef, Record, ResearchArchive, TheoryPackage};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs,
    path::{Component, Path},
};

pub const ARTIFACT_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManifestFile {
    pub path: String,
    pub sha256: String,
    pub size: u64,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManifestRecord {
    pub id: String,
    pub revision: u32,
    pub kind: String,
    #[serde(default)]
    pub branch_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClaimIndex {
    pub id: String,
    pub source_record: ObjectRef,
    pub kind: String,
    pub proof_status: String,
    pub experiment_refs: Vec<ObjectRef>,
    pub evidence_refs: Vec<ObjectRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactManifest {
    pub schema_version: u32,
    pub artifact_id: String,
    pub project_id: String,
    pub run_id: String,
    pub research_revision: u32,
    pub created_at: String,
    pub files: Vec<ManifestFile>,
    pub records: Vec<ManifestRecord>,
    pub claims: Vec<ClaimIndex>,
    pub integrity_report: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationFinding {
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationReport {
    pub passed: bool,
    pub files_checked: usize,
    pub findings: Vec<ValidationFinding>,
}

impl ValidationReport {
    fn push(&mut self, path: impl Into<String>, message: impl Into<String>) {
        self.passed = false;
        self.findings.push(ValidationFinding {
            path: path.into(),
            message: message.into(),
        });
    }
}

/// Export a deterministic, machine-readable artifact from a frozen archive.
///
/// The existing HTML/Markdown report remains the human-facing deliverable.
/// This artifact is the canonical evidence graph: stable paths, content hashes,
/// record references, claim index and an embedded integrity report.
pub fn export(archive: &ResearchArchive, destination: &Path) -> Result<ArtifactManifest> {
    if destination.exists()
        && fs::read_dir(destination)
            .with_context(|| format!("无法读取 {}", destination.display()))?
            .next()
            .is_some()
    {
        bail!("artifact 目录已存在且非空，不覆盖已发布的成果");
    }
    fs::create_dir_all(destination)?;
    let mut integrity = haopaper_integrity::audit(archive);
    // Artifact exports must be reproducible; use the frozen snapshot time.
    integrity.created_at = archive.snapshot_at.clone();
    let mut files = Vec::new();
    let pub_assets = haopaper_domain::publication_assets::build_publication_assets(archive);
    write_file(
        destination,
        "PAPER.md",
        render_paper(archive, &integrity, &pub_assets).as_bytes(),
        "index",
        &mut files,
    )?;
    write_file(
        destination,
        "logic/claims.md",
        render_claims(archive).as_bytes(),
        "claims",
        &mut files,
    )?;
    write_file(
        destination,
        "logic/experiments.md",
        render_experiments(archive).as_bytes(),
        "experiments",
        &mut files,
    )?;
    write_file(
        destination,
        "logic/related_work.md",
        render_related_work(archive).as_bytes(),
        "related_work",
        &mut files,
    )?;
    let (bibtex, _) = haopaper_domain::workflow_export::render_bibtex(archive);
    write_file(
        destination,
        "references.bib",
        bibtex.as_bytes(),
        "bibtex",
        &mut files,
    )?;
    write_file(
        destination,
        "tables/metrics_summary.csv",
        pub_assets.metrics_summary_csv.as_bytes(),
        "table",
        &mut files,
    )?;
    write_file(
        destination,
        "tables/raw_shards.csv",
        pub_assets.raw_shards_csv.as_bytes(),
        "table",
        &mut files,
    )?;
    write_file(
        destination,
        "scripts/replot_figures.py",
        pub_assets.replot_script_py.as_bytes(),
        "script",
        &mut files,
    )?;
    for fig in &pub_assets.figures {
        write_file(
            destination,
            &fig.filename,
            fig.svg.as_bytes(),
            "figure",
            &mut files,
        )?;
    }
    write_file(
        destination,
        "logic/assumptions.md",
        render_assumptions(archive).as_bytes(),
        "assumptions",
        &mut files,
    )?;
    write_file(
        destination,
        "trace/exploration_tree.json",
        serde_json::to_vec(&render_trace(archive))?.as_slice(),
        "trace",
        &mut files,
    )?;
    write_file(
        destination,
        "evidence/receipts.json",
        serde_json::to_vec_pretty(&render_receipts(archive))?.as_slice(),
        "receipts",
        &mut files,
    )?;
    write_file(
        destination,
        "src/README.md",
        render_sources(archive).as_bytes(),
        "sources",
        &mut files,
    )?;
    write_file(
        destination,
        "integrity_report.json",
        serde_json::to_vec_pretty(&integrity)?.as_slice(),
        "integrity",
        &mut files,
    )?;
    files.sort_by(|a, b| a.path.cmp(&b.path));

    let manifest = ArtifactManifest {
        schema_version: ARTIFACT_SCHEMA_VERSION,
        artifact_id: format!(
            "artifact-{}-r{}",
            archive.project.id, archive.run.research_revision
        ),
        project_id: archive.project.id.clone(),
        run_id: archive.run.id.clone(),
        research_revision: archive.run.research_revision,
        created_at: archive.snapshot_at.clone(),
        files,
        records: archive
            .records
            .iter()
            .map(|record| ManifestRecord {
                id: record.id.clone(),
                revision: record.revision,
                kind: record.kind.clone(),
                branch_id: record.branch_id.clone(),
            })
            .collect(),
        claims: claim_index(archive),
        integrity_report: "integrity_report.json".into(),
    };
    fs::write(
        destination.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    Ok(manifest)
}

pub fn load(path: &Path) -> Result<ArtifactManifest> {
    let manifest_path = if path.is_dir() {
        path.join("manifest.json")
    } else {
        path.to_path_buf()
    };
    let bytes = fs::read(&manifest_path)
        .with_context(|| format!("无法读取 {}", manifest_path.display()))?;
    let manifest: ArtifactManifest = serde_json::from_slice(&bytes)
        .with_context(|| format!("manifest 无效：{}", manifest_path.display()))?;
    Ok(manifest)
}

/// Validate paths, sizes and hashes. Does not mutate the artifact.
pub fn validate(path: &Path) -> Result<ValidationReport> {
    let root = if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent()
            .context("manifest 路径没有父目录")?
            .to_path_buf()
    };
    let manifest = load(path)?;
    let mut report = ValidationReport {
        passed: true,
        files_checked: 0,
        findings: Vec::new(),
    };
    if manifest.schema_version != ARTIFACT_SCHEMA_VERSION {
        report.push(
            "manifest.json",
            format!("不支持的 schema_version {}", manifest.schema_version),
        );
    }
    if manifest.artifact_id.trim().is_empty()
        || manifest.project_id.trim().is_empty()
        || manifest.run_id.trim().is_empty()
    {
        report.push("manifest.json", "artifact/project/run id 不能为空");
    }
    let mut seen = BTreeSet::new();
    for file in &manifest.files {
        if !seen.insert(file.path.clone()) {
            report.push(&file.path, "manifest 中路径重复");
            continue;
        }
        if !safe_relative(&file.path) {
            report.push(&file.path, "路径不是安全的相对路径");
            continue;
        }
        let full = root.join(&file.path);
        let metadata = match fs::metadata(&full) {
            Ok(metadata) => metadata,
            Err(_) => {
                report.push(&file.path, "文件不存在");
                continue;
            }
        };
        if !metadata.is_file() {
            report.push(&file.path, "不是普通文件");
            continue;
        }
        report.files_checked += 1;
        if metadata.len() != file.size {
            report.push(
                &file.path,
                format!(
                    "大小不匹配：manifest {}，实际 {}",
                    file.size,
                    metadata.len()
                ),
            );
        }
        let actual = hash_file(&full)?;
        if actual != file.sha256 {
            report.push(&file.path, "sha256 不匹配");
        }
    }
    for required in ["PAPER.md", "integrity_report.json", "manifest.json"] {
        if !root.join(required).is_file() {
            report.push(required, "缺少必需文件");
        }
    }
    if root.join(&manifest.integrity_report).is_file() {
        match fs::read(root.join(&manifest.integrity_report))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<IntegrityReport>(&bytes).ok())
        {
            Some(integrity) if !integrity.passed => {
                report.push(
                    &manifest.integrity_report,
                    "完整性报告未通过（存在 Critical）",
                );
            }
            Some(_) => {}
            None => report.push(&manifest.integrity_report, "完整性报告无法解析"),
        }
    } else {
        report.push(&manifest.integrity_report, "完整性报告不存在");
    }
    Ok(report)
}

fn write_file(
    root: &Path,
    relative: &str,
    bytes: &[u8],
    kind: &str,
    files: &mut Vec<ManifestFile>,
) -> Result<()> {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, bytes)?;
    files.push(ManifestFile {
        path: relative.into(),
        sha256: hash_bytes(bytes),
        size: bytes.len() as u64,
        kind: kind.into(),
    });
    Ok(())
}

fn hash_file(path: &Path) -> Result<String> {
    Ok(hash_bytes(&fs::read(path)?))
}

fn hash_bytes(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn safe_relative(value: &str) -> bool {
    let path = Path::new(value);
    !value.trim().is_empty()
        && !path.is_absolute()
        && path.components().all(|component| {
            !matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
}

fn render_paper(
    archive: &ResearchArchive,
    integrity: &IntegrityReport,
    pub_assets: &haopaper_domain::publication_assets::PublicationAssets,
) -> String {
    let counts = if integrity.counts.is_empty() {
        "无发现".to_owned()
    } else {
        integrity
            .counts
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let figure_links = if pub_assets.figures.is_empty() {
        "- 尚未生成实验统计矢量图（完成仿真分片运行后自动生成）\n".to_owned()
    } else {
        pub_assets
            .figures
            .iter()
            .map(|f| format!("- [{}]({}) — {}\n", f.title, f.filename, f.caption))
            .collect::<String>()
    };
    format!(
        "# {}\n\n> Artifact schema v{schema} · revision {revision} · {stage}\n\n## 研究范围\n\n{brief}\n\n## 当前状态\n\n- run status: `{status}`\n- research revision: {revision}\n- outcome: {outcome}\n\n## 索引\n\n- [claims](logic/claims.md)\n- [experiments](logic/experiments.md)\n- [related work](logic/related_work.md)\n- [bibtex references](references.bib)\n- [metrics summary CSV](tables/metrics_summary.csv)\n- [raw shards CSV](tables/raw_shards.csv)\n- [reproducible replot script](scripts/replot_figures.py)\n- [assumptions](logic/assumptions.md)\n- [exploration trace](trace/exploration_tree.json)\n- [receipts](evidence/receipts.json)\n- [sources](src/README.md)\n- [integrity report]({integrity_file})\n\n## 论文级矢量图（自动确定性生成）\n\n{figure_links}\n## 完整性\n\n- passed: `{passed}`\n- {counts}\n",
        archive.project.title,
        schema = ARTIFACT_SCHEMA_VERSION,
        revision = archive.run.research_revision,
        stage = archive.run.stage.label(),
        brief = archive.project.brief,
        status = archive.run.status.label(),
        outcome = archive.run.outcome.as_deref().unwrap_or("进行中"),
        integrity_file = "integrity_report.json",
        passed = integrity.passed,
    )
}

fn render_claims(archive: &ResearchArchive) -> String {
    let mut output =
        "# Claims\n\n| ID | Kind | Status | Statement | Source record |\n| --- | --- | --- | --- | --- |\n"
            .to_owned();
    for record in &archive.records {
        if record.kind == "theory_package"
            && let Ok(package) = serde_json::from_value::<TheoryPackage>(record.body.clone())
        {
            for claim in package.claims {
                output.push_str(&format!(
                    "| {} | {} | {} | {} | {} r{} |\n",
                    escape(&claim.id),
                    escape(&claim.kind),
                    escape(&format!("{:?}", claim.proof_status)),
                    escape(&claim.statement),
                    escape(&record.id),
                    record.revision
                ));
            }
        }
        if record.kind == "evidence_claim" {
            let statement = record
                .body
                .get("quote")
                .and_then(Value::as_str)
                .unwrap_or(&record.title);
            output.push_str(&format!(
                "| {} | evidence | located | {} | {} r{} |\n",
                escape(&record.id),
                escape(statement),
                escape(&record.id),
                record.revision
            ));
        }
        if matches!(record.kind.as_str(), "annotation" | "reading_note")
            && record.applicability != haopaper_domain::Applicability::Superseded
            && record.body.get("deleted").and_then(Value::as_bool) != Some(true)
        {
            let statement = record
                .body
                .get("takeaway")
                .or_else(|| record.body.get("text"))
                .or_else(|| record.body.get("quote"))
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&record.title);
            output.push_str(&format!(
                "| {} | {} | user_note | {} | {} r{} |\n",
                escape(&record.id),
                escape(&record.kind),
                escape(statement),
                escape(&record.id),
                record.revision
            ));
        }
    }
    output
}

fn render_experiments(archive: &ResearchArchive) -> String {
    let mut output =
        "# Experiments\n\n| ID | Kind | Manifest / refs | Status |\n| --- | --- | --- | --- |\n"
            .to_owned();
    for record in &archive.records {
        if record.kind != "simulation_result" {
            continue;
        }
        let shards = record
            .body
            .get("shards")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|value| serde_json::from_value::<ObjectRef>(value.clone()).ok())
                    .map(|reference| format!("{} r{}", reference.id, reference.revision))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        output.push_str(&format!(
            "| {} | simulation_result | {} | {} |\n",
            escape(&record.id),
            escape(&shards),
            escape(
                record
                    .body
                    .get("review_state")
                    .and_then(Value::as_str)
                    .unwrap_or("unreviewed")
            )
        ));
    }
    output
}

fn render_related_work(archive: &ResearchArchive) -> String {
    let mut output =
        "# Related Work\n\n| Title | Source | Identity | Record |\n| --- | --- | --- | --- |\n"
            .to_owned();
    for record in &archive.records {
        if record.kind != "prior_work" {
            continue;
        }
        output.push_str(&format!(
            "| {} | {} | {} | {} r{} |\n",
            escape(
                record
                    .body
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or(&record.title)
            ),
            escape(
                record
                    .body
                    .get("source_id")
                    .or_else(|| record.body.get("doi"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
            ),
            escape(
                if record
                    .body
                    .get("identity_verified")
                    .and_then(Value::as_bool)
                    == Some(true)
                {
                    "verified"
                } else {
                    "unverified"
                }
            ),
            escape(&record.id),
            record.revision
        ));
    }
    output
}

fn render_assumptions(archive: &ResearchArchive) -> String {
    let mut output =
        "# Assumptions\n\n| ID | Statement | Justification | Record |\n| --- | --- | --- | --- |\n"
            .to_owned();
    for record in &archive.records {
        if record.kind != "theory_package" {
            continue;
        }
        if let Ok(package) = serde_json::from_value::<TheoryPackage>(record.body.clone()) {
            for assumption in package.assumptions {
                output.push_str(&format!(
                    "| {} | {} | {} | {} r{} |\n",
                    escape(&assumption.id),
                    escape(&assumption.statement),
                    escape(&assumption.justification),
                    escape(&record.id),
                    record.revision
                ));
            }
        }
    }
    output
}

fn render_trace(archive: &ResearchArchive) -> Value {
    json!({
        "branches": archive.branches,
        "records": archive
            .records
            .iter()
            .map(|record| {
                json!({
                    "id": record.id,
                    "revision": record.revision,
                    "kind": record.kind,
                    "title": record.title,
                    "research_revision": record.research_revision,
                    "created_at": record.created_at,
                    "source_refs": record.source_refs,
                })
            })
            .collect::<Vec<_>>(),
    })
}

fn render_receipts(archive: &ResearchArchive) -> Vec<Value> {
    archive
        .records
        .iter()
        .filter(|record| record.kind == "simulation_shard")
        .map(|record| {
            json!({
                "record": reference(record),
                "manifest_id": record.body.get("manifest_id"),
                "receipt": record.body.get("receipt"),
                "result": record.body.get("result"),
            })
        })
        .collect()
}

fn render_sources(archive: &ResearchArchive) -> String {
    let mut output = "# Sources\n\nArtifact v1 does not copy binary source files; paths are recorded here and in the manifest.\n\n| ID | Name | Relative path | Kind |\n| --- | --- | --- | --- |\n".to_owned();
    for artifact in &archive.artifacts {
        output.push_str(&format!(
            "| {} r{} | {} | {} | {} |\n",
            escape(&artifact.id),
            artifact.revision,
            escape(&artifact.original_name),
            escape(&artifact.relative_path),
            escape(&artifact.kind)
        ));
    }
    output
}

fn claim_index(archive: &ResearchArchive) -> Vec<ClaimIndex> {
    let mut claims = Vec::new();
    for record in &archive.records {
        if record.kind == "theory_package"
            && let Ok(package) = serde_json::from_value::<TheoryPackage>(record.body.clone())
        {
            for claim in package.claims {
                claims.push(ClaimIndex {
                    id: claim.id,
                    source_record: reference(record),
                    kind: claim.kind,
                    proof_status: format!("{:?}", claim.proof_status),
                    experiment_refs: vec![],
                    evidence_refs: claim.evidence_refs,
                });
            }
        }
    }
    claims.sort_by(|a, b| a.id.cmp(&b.id));
    claims
}

fn reference(record: &Record) -> ObjectRef {
    ObjectRef {
        id: record.id.clone(),
        revision: record.revision,
    }
}

fn escape(value: &str) -> String {
    value.replace('|', "\\|").replace('\n', " ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use haopaper_domain::{
        Applicability, EvidenceKind, Project, ResearchRun, RunMode, RunStatus, Stage, Usage,
    };

    fn archive() -> ResearchArchive {
        ResearchArchive {
            format_version: 1,
            snapshot_id: "snapshot".into(),
            snapshot_at: "2026-01-01T00:00:00Z".into(),
            project: Project {
                id: "project".into(),
                title: "Artifact Test".into(),
                brief: "A small research brief.".into(),
                revision: 1,
                created_at: "2026-01-01T00:00:00Z".into(),
                updated_at: "2026-01-01T00:00:00Z".into(),
                archived: false,
                active_run_id: "run".into(),
                run_mode: RunMode::default(),
            },
            run: ResearchRun {
                id: "run".into(),
                project_id: "project".into(),
                research_revision: 2,
                stage: Stage::ResearchPackage,
                status: RunStatus::Paused,
                reason: None,
                outcome: Some("completed".into()),
                iteration_count: 1,
                created_at: "2026-01-01T00:00:00Z".into(),
                updated_at: "2026-01-01T00:00:00Z".into(),
                owner_id: "owner".into(),
                owner_generation: 1,
                handed_off: false,
                recovery_pending: false,
                usage: Usage::default(),
            },
            records: vec![Record {
                id: "prior-1".into(),
                project_id: "project".into(),
                run_id: Some("run".into()),
                branch_id: None,
                revision: 1,
                research_revision: 2,
                kind: "prior_work".into(),
                title: "Paper".into(),
                body: json!({"identity_verified": true, "title": "Paper", "source_id": "doi:1"}),
                evidence_kind: EvidenceKind::Literature,
                applicability: Applicability::Current,
                source_refs: vec![],
                attempt_id: None,
                created_at: "2026-01-01T00:00:00Z".into(),
            }],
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

    #[test]
    fn export_and_validate() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = export(&archive(), dir.path()).unwrap();
        assert_eq!(manifest.schema_version, 1);
        assert_eq!(manifest.artifact_id, "artifact-project-r2");
        assert!(dir.path().join("PAPER.md").is_file());
        assert!(dir.path().join("manifest.json").is_file());
        assert!(dir.path().join("integrity_report.json").is_file());
        let report = validate(dir.path()).unwrap();
        assert!(report.passed, "{:?}", report.findings);
        assert!(report.files_checked >= 8);
    }

    #[test]
    fn tampering_is_detected() {
        let dir = tempfile::tempdir().unwrap();
        export(&archive(), dir.path()).unwrap();
        fs::write(dir.path().join("PAPER.md"), "tampered").unwrap();
        let report = validate(dir.path()).unwrap();
        assert!(!report.passed);
        assert!(
            report
                .findings
                .iter()
                .any(|finding| finding.path == "PAPER.md")
        );
    }

    #[test]
    fn missing_file_is_detected() {
        let dir = tempfile::tempdir().unwrap();
        export(&archive(), dir.path()).unwrap();
        fs::remove_file(dir.path().join("logic/claims.md")).unwrap();
        let report = validate(dir.path()).unwrap();
        assert!(!report.passed);
        assert!(
            report
                .findings
                .iter()
                .any(|finding| finding.path == "logic/claims.md")
        );
    }

    #[test]
    fn export_is_deterministic() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let a = export(&archive(), first.path()).unwrap();
        let b = export(&archive(), second.path()).unwrap();
        assert_eq!(a.artifact_id, b.artifact_id);
        assert_eq!(a.created_at, b.created_at);
        assert_eq!(a.files, b.files);
    }
}
