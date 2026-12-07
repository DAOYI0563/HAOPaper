use anyhow::{Context, Result, bail};
use haopaper_domain::*;
use pulldown_cmark::{Event, Options, Parser, Tag, html};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

pub const SECTIONS: [(&str, &str, &[&str]); 28] = [
    ("01_project_definition", "研究定义", &["research_context"]),
    (
        "02_literature_database",
        "文献库",
        &[
            "source_paper",
            "prior_work",
            "paper_download",
            "prior_work_reading",
            "canonical_document",
            "document_review",
        ],
    ),
    (
        "03_evidence_map",
        "证据地图与精读批注",
        &["evidence_claim", "evidence_chunk", "annotation", "reading_note"],
    ),
    ("04_research_landscape", "领域地图", &["research_landscape"]),
    (
        "05_problem_map",
        "研究问题与瓶颈",
        &["problem_map", "research_limitation"],
    ),
    (
        "06_candidate_ideas",
        "候选选题",
        &["candidate_idea", "candidate_raw", "idea_exploration"],
    ),
    (
        "07_literature_search_report",
        "联网检索",
        &["search_trace", "idea_search"],
    ),
    ("08_novelty_review", "新颖性核查", &["novelty_review"]),
    ("09_model_debate_report", "多模型辩论", &["debate"]),
    ("10_selected_topic", "主选题", &["selected_topic"]),
    (
        "11_theory_package",
        "理论包",
        &["theory_package", "theory_review"],
    ),
    ("12_proofs", "证明与待证明事项", &["proof_obligation"]),
    (
        "13_baseline_comparison",
        "对比方法",
        &["baseline_implementation"],
    ),
    (
        "14_experiment_claim_map",
        "主张—实验映射",
        &["experiment_claim_map"],
    ),
    ("15_simulation_code", "仿真源码", &["simulation_code"]),
    (
        "16_simulation_manifest",
        "冻结配置与环境",
        &[
            "simulation_manifest",
            "simulation_plan",
            "environment_setup",
        ],
    ),
    (
        "17_simulation_raw_results",
        "原始仿真结果",
        &["simulation_shard"],
    ),
    (
        "18_simulation_figures",
        "图件及数据来源",
        &["simulation_figure"],
    ),
    (
        "19_simulation_analysis",
        "仿真分析",
        &["simulation_review", "simulation_result"],
    ),
    ("20_hardware_mapping", "硬件映射", &[]),
    ("21_equipment_capabilities", "设备能力", &[]),
    ("22_experiment_protocol", "实测方案", &[]),
    ("23_hardware_raw_data", "实测原始数据", &[]),
    ("24_hardware_results", "实测结果", &[]),
    ("25_failure_report", "失败记录", &["failure_report"]),
    ("26_reproducibility_package", "复现入口", &[]),
    ("27_git_checkpoint_index", "阶段归档", &[]),
    (
        "28_final_research_summary",
        "成果摘要与未完成事项",
        &["final_validation", "research_summary"],
    ),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportResult {
    pub snapshot_id: String,
    pub research_revision: u32,
    pub directory: String,
    pub missing_artifacts: Vec<String>,
    pub sections: Vec<Value>,
    pub created_at: String,
    pub validation_scope: String,
    pub evidence: String,
    pub run_mode: RunMode,
}

pub fn export(
    archive: &ResearchArchive,
    workspace: &Path,
    destination: &Path,
    reading_assets: &Path,
) -> Result<ExportResult> {
    if destination.exists() {
        bail!("导出目录已存在，不覆盖已发布的成果包");
    }
    let parent = destination.parent().context("导出目录无效")?;
    fs::create_dir_all(parent)?;
    let temp = parent.join(format!(".export-{}", archive.snapshot_id));
    if temp.exists() {
        bail!("此导出快照存在未完成目录，请使用新的导出请求");
    }
    fs::create_dir(&temp)?;
    let assets = temp.join("assets");
    fs::create_dir_all(&assets)?;
    fs::write(
        assets.join("report.css"),
        include_str!("../../../resources/report/report.css"),
    )?;
    for name in [
        "katex.min.js",
        "katex.min.css",
        "math.js",
        "LICENSE-katex.txt",
    ] {
        let path = reading_assets.join(name);
        if !path.is_file() {
            bail!("安装包缺少离线公式资源 {name}");
        }
        fs::copy(path, assets.join(name))?;
    }
    copy_tree(&reading_assets.join("fonts"), &assets.join("fonts"))?;
    let mut missing = vec![];
    let mut artifact_links = BTreeMap::new();
    let mut copied_by_digest: BTreeMap<String, String> = BTreeMap::new();
    let canonical_root = fs::canonicalize(workspace)?;
    for artifact in &archive.artifacts {
        relative_path(&artifact.relative_path)?;
        let source = workspace.join(&artifact.relative_path);
        let target = temp.join("materials").join(&artifact.relative_path);
        if !source.is_file() {
            missing.push(format!("{}：{}", artifact.id, artifact.original_name));
            continue;
        }
        let real = fs::canonicalize(&source)?;
        if !real.starts_with(&canonical_root.join("research").join(&archive.project.id)) {
            bail!("成果材料越出所属项目");
        }
        if source.metadata()?.len() != artifact.size {
            missing.push(format!("{}：尺寸不一致", artifact.id));
            continue;
        }
        let digest = file_digest(&source)?;
        let link = match copied_by_digest.get(&digest) {
            Some(existing) => existing.clone(),
            None => {
                fs::create_dir_all(target.parent().context("材料路径无效")?)?;
                fs::copy(&source, &target)?;
                let link = format!("materials/{}", artifact.relative_path);
                copied_by_digest.insert(digest, link.clone());
                link
            }
        };
        artifact_links.insert(format!("{}:{}", artifact.id, artifact.revision), link);
    }
    let mut report = format!(
        "# {}\n\n研究版本：{} · 阶段：{} · 状态：{} · 运行模式：{}\n\n快照：{} · {}\n\n验证范围：**仿真阶段**。硬件验证：本版本未纳入。\n\n研究结果：{}\n\n## 用户原始研究描述\n\n{}\n\n",
        archive.project.title,
        archive.run.research_revision,
        archive.run.stage.label(),
        archive.run.status.label(),
        archive.project.run_mode.label(),
        archive.snapshot_id,
        archive.snapshot_at,
        match archive.run.outcome.as_deref() {
            Some("no_viable_direction") => "本轮未找到可行方向",
            Some("research_completed") => "本轮声明范围已通过最终复核",
            _ => "进行中的阶段成果，尚未完成全流程",
        },
        archive.project.brief
    );
    if let Some(disclosure) = archive
        .records
        .iter()
        .filter(|record| {
            record.kind == "theory_package" && record.applicability == Applicability::Current
        })
        .max_by(|a, b| a.created_at.cmp(&b.created_at))
        .and_then(|record| record.body["proof_disclosure"]["summary"].as_str())
    {
        report.push_str(&format!("**理论状态：{disclosure}**\n\n"));
    }
    if !missing.is_empty() {
        report.push_str("## 缺失材料\n\n");
        for item in &missing {
            report.push_str(&format!("- {item}\n"));
        }
        report.push('\n');
    }
    let mut sections = vec![];
    // Full evidence leaves the report body: one deterministic JSONL line per
    // record, referenced from the report and index.json instead of inlined.
    let evidence_relative = "data/evidence.jsonl";
    fs::create_dir(temp.join("data"))?;
    let mut ordered = archive.records.iter().collect::<Vec<_>>();
    ordered.sort_by(|a, b| {
        a.kind
            .cmp(&b.kind)
            .then(a.id.cmp(&b.id))
            .then(a.revision.cmp(&b.revision))
    });
    let mut evidence_lines = BTreeMap::new();
    let mut evidence_lines_out = Vec::with_capacity(ordered.len());
    let mut all_refs = BTreeMap::new();
    for (index, record) in ordered.iter().enumerate() {
        let key = format!("{}:{}", record.id, record.revision);
        let mut payload = serde_json::to_value(record)?;
        redact(&mut payload);
        evidence_lines_out.push(serde_json::to_string(&payload)?);
        evidence_lines.insert(key.clone(), index + 1);
        all_refs.insert(
            key,
            json!({
                "evidence": evidence_relative,
                "line": index + 1,
                "anchor": format!("record-{}-{}", record.id, record.revision),
                "research_revision": record.research_revision,
            }),
        );
    }
    fs::write(
        temp.join(evidence_relative),
        format!("{}\n", evidence_lines_out.join("\n")),
    )?;
    let cited = cited_references(archive);
    report.push_str(&evidence_summary(
        archive,
        &cited,
        &evidence_lines,
        &artifact_links,
    ));
    let mut html_sections = String::new();
    for (index, (folder, label, kinds)) in SECTIONS.iter().enumerate() {
        let directory = temp.join(folder);
        fs::create_dir(&directory)?;
        let records = archive
            .records
            .iter()
            .filter(|r| kinds.contains(&r.kind.as_str()))
            .collect::<Vec<_>>();
        let mut md = format!("## {:02} {label}\n\n", index + 1);
        let status = if (19..=23).contains(&index) {
            "本版本未纳入"
        } else if !records.is_empty() {
            "已产生资料，验证状态见各项记录"
        } else {
            "尚未产生独立材料"
        };
        md.push_str(&format!("{status}。\n\n"));
        if records.is_empty() && !(19..=23).contains(&index) {
            md.push_str(&format!(
                "截至阶段「{}」未产生此类材料；不表示该阶段已通过。\n\n",
                archive.run.stage.label()
            ));
        }
        for record in &records {
            let key = format!("{}:{}", record.id, record.revision);
            let anchor = format!("record-{}-{}", record.id, record.revision);
            let line = evidence_lines.get(&key).copied().unwrap_or(0);
            let mut text = format!(
                "### {}\n\n对象：{} / {} · 研究修订：{} · 证据类型：{:?} · 适用性：{:?}\n\n完整记录：[{evidence_relative}]({evidence_relative}) 第 {line} 行\n\n",
                record.title,
                record.id,
                record.revision,
                record.research_revision,
                record.evidence_kind,
                record.applicability
            );
            // Only evidence referenced by the chosen direction, the theory and
            // the final review stays in the human report; the rest is reachable
            // through data/evidence.jsonl.
            if cited.contains(&(record.id.clone(), record.revision)) {
                let mut payload = serde_json::to_value(record)?;
                redact(&mut payload);
                if record.kind == "canonical_document" {
                    text.push_str(
                        "原文解析正文、公式和图片保存在材料目录。解析质量与逐条原文核对分别追溯。\n\n",
                    );
                    render_value(&payload["body"]["quality"], &mut text, 0);
                } else if record.kind == "simulation_code" {
                    text.push_str(
                        "完整源码和基线文件保存在材料目录，运行状态与论文复现程度分别记录。\n\n",
                    );
                    render_value(
                        &record.body["code"]["baseline_implementations"],
                        &mut text,
                        0,
                    );
                } else if record.kind == "search_trace" {
                    render_value(
                        &json!({"source":record.body["source"],"query":record.body["query"],"state":record.body["state"],"error":record.body["error"]}),
                        &mut text,
                        0,
                    );
                } else if record.kind == "theory_package" {
                    if let Some(summary) = record.body["proof_disclosure"]["summary"].as_str() {
                        text.push_str(&format!("**{summary}**\n\n"));
                    }
                    if let Some(note) = record.body["proof_disclosure"]["note"].as_str() {
                        text.push_str(&format!("{note}\n\n"));
                    }
                    render_value(&payload["body"], &mut text, 0);
                } else {
                    render_value(&payload["body"], &mut text, 0);
                }
                if !record.source_refs.is_empty() {
                    text.push_str("依据与材料：\n\n");
                    for reference in &record.source_refs {
                        let reference_key = format!("{}:{}", reference.id, reference.revision);
                        if let Some(path) = artifact_links.get(&reference_key) {
                            text.push_str(&format!(
                                "- [{} / {}]({})\n",
                                reference.id,
                                reference.revision,
                                url_path(path)
                            ));
                        } else if let Some(evidence_line) = evidence_lines.get(&reference_key) {
                            text.push_str(&format!(
                                "- [{} / {}]({evidence_relative}) 第 {} 行\n",
                                reference.id, reference.revision, evidence_line
                            ));
                        } else if archive
                            .artifacts
                            .iter()
                            .any(|a| a.id == reference.id && a.revision == reference.revision)
                        {
                            text.push_str(&format!(
                                "- 材料缺失：{} / {}（见缺失材料清单）\n",
                                reference.id, reference.revision
                            ));
                        } else {
                            missing.push(format!(
                                "对象引用 {} / {} 未随快照保存",
                                reference.id, reference.revision
                            ));
                            text.push_str(&format!(
                                "- 缺少引用：{} / {}\n",
                                reference.id, reference.revision
                            ));
                        }
                    }
                    text.push('\n');
                }
                if record.kind == "evidence_claim" {
                    let pdf = record.body["paper_id"].as_str().unwrap_or("");
                    if let Some(path) = artifact_links.get(&format!("{pdf}:1")) {
                        text.push_str(&format!(
                            "[定位 PDF 第 {} 页]({}#page={})\n\n",
                            record.body["extraction"]["page"],
                            url_path(path),
                            record.body["extraction"]["page"]
                        ));
                    }
                }
            }
            html_sections.push_str(&format!(
                "<article id=\"{}\">{}</article>",
                escape(&anchor),
                render_markdown(&text)
            ));
            md.push_str(&text);
        }
        if index == 24 {
            for attempt in archive.attempts.iter().filter(|a| {
                matches!(
                    a.status,
                    TaskStatus::Failed | TaskStatus::Unknown | TaskStatus::Cancelled
                )
            }) {
                md.push_str(&format!(
                    "### 尝试 {}\n\n状态：{:?} · 研究修订 {}\n\n{}\n\n",
                    attempt.id,
                    attempt.status,
                    attempt.research_revision,
                    attempt.error.as_deref().unwrap_or("已保留原始执行记录")
                ));
            }
        }
        if index == 25 {
            md.push_str(&reproduction(archive, &artifact_links));
        }
        if index == 26 {
            md.push_str("阶段快照索引：\n\n```json\n");
            md.push_str(&serde_json::to_string_pretty(&archive.checkpoints)?);
            md.push_str("\n```\n\n");
        }
        let mut chapter = md
            .replace("](materials/", "](../materials/")
            .replace("](data/", "](../data/");
        for (section, _, _) in SECTIONS {
            chapter = chapter.replace(&format!("]({section}/"), &format!("](../{section}/"));
        }
        fs::write(directory.join("README.md"), chapter)?;
        report.push_str(&md);
        sections.push(json!({"id":folder,"title":label,"status":status,"records":records.len()}));
    }
    let pub_assets = haopaper_domain::publication_assets::build_publication_assets(archive);
    let tables_dir = temp.join("tables");
    let scripts_dir = temp.join("scripts");
    let figures_dir = temp.join("figures");
    fs::create_dir_all(&tables_dir)?;
    fs::create_dir_all(&scripts_dir)?;
    fs::create_dir_all(&figures_dir)?;
    fs::write(
        tables_dir.join("metrics_summary.csv"),
        &pub_assets.metrics_summary_csv,
    )?;
    fs::write(
        tables_dir.join("raw_shards.csv"),
        &pub_assets.raw_shards_csv,
    )?;
    fs::write(
        scripts_dir.join("replot_figures.py"),
        &pub_assets.replot_script_py,
    )?;
    let (bibtex_text, _) = haopaper_domain::workflow_export::render_bibtex(archive);
    fs::write(temp.join("references.bib"), bibtex_text)?;

    report.push_str("## 论文级统计图表与可重绘资产\n\n");
    report.push_str("- [多种子统计汇总表 (CSV)](tables/metrics_summary.csv)\n");
    report.push_str("- [原始分片观测表 (CSV)](tables/raw_shards.csv)\n");
    report.push_str("- [可复现重绘脚本 (matplotlib)](scripts/replot_figures.py)\n");
    report.push_str("- [BibTeX 参考文献库](references.bib)\n\n");
    for fig in &pub_assets.figures {
        let out_path = temp.join(&fig.filename);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&out_path, &fig.svg)?;
        report.push_str(&format!(
            "### {}\n\n![{}]({})\n\n{}\n\n",
            fig.title, fig.title, fig.filename, fig.caption
        ));
    }

    report.push_str("## 原始材料索引\n\n");
    for artifact in &archive.artifacts {
        if let Some(path) = artifact_links.get(&format!("{}:{}", artifact.id, artifact.revision)) {
            report.push_str(&format!(
                "- [{}]({}) · {} bytes · 修订 {}\n",
                artifact.original_name.replace('[', "(").replace(']', ")"),
                url_path(path),
                artifact.size,
                artifact.research_revision
            ));
        }
    }
    fs::write(temp.join("report.md"), &report)?;
    let toc = SECTIONS
        .iter()
        .enumerate()
        .map(|(i, (_, label, _))| {
            format!(
                "<a href=\"#section-{i}\">{:02} {}</a>",
                i + 1,
                escape(label)
            )
        })
        .collect::<String>();
    let body = render_markdown(&report);
    let section_nav=SECTIONS.iter().enumerate().map(|(i,(folder,label,_))|format!("<section id=\"section-{i}\"><h2>{}</h2><a href=\"{folder}/README.md\">可编辑章节</a></section>",escape(label))).collect::<String>();
    let html = format!(
        "<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'self' data:; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'none'; object-src 'none'\"><title>{}</title><link rel=\"stylesheet\" href=\"assets/report.css\"><link rel=\"stylesheet\" href=\"assets/katex.min.css\"><script src=\"assets/katex.min.js\" defer></script><script src=\"assets/math.js\" defer></script></head><body><nav><strong>HAOPaper · 科研资料</strong>{toc}</nav><main>{section_nav}{body}<details><summary>稳定对象与引用跳转</summary>{html_sections}</details></main></body></html>",
        escape(&archive.project.title)
    );
    fs::write(temp.join("index.html"), html)?;
    let index = json!({"format_version":1,"snapshot_id":archive.snapshot_id,"snapshot_at":archive.snapshot_at,"project_id":archive.project.id,"run_id":archive.run.id,"research_revision":archive.run.research_revision,"stage":archive.run.stage,"validation_scope":"simulation","outcome":archive.run.outcome,"sections":sections,"records":all_refs,"artifacts":artifact_links,"missing_artifacts":missing,"evidence":evidence_relative});
    fs::write(temp.join("index.json"), serde_json::to_vec_pretty(&index)?)?;
    for path in artifact_links.values() {
        if !temp.join(path).is_file() {
            bail!("导出后材料引用缺失：{path}");
        }
    }
    fs::OpenOptions::new()
        .write(true)
        .open(temp.join("index.html"))?
        .sync_all()?;
    fs::rename(&temp, destination)?;
    Ok(ExportResult {
        snapshot_id: archive.snapshot_id.clone(),
        research_revision: archive.run.research_revision,
        directory: destination.to_string_lossy().into(),
        missing_artifacts: missing,
        sections,
        created_at: archive.snapshot_at.clone(),
        validation_scope: "simulation".into(),
        run_mode: archive.project.run_mode,
        evidence: evidence_relative.into(),
    })
}

fn evidence_summary(
    archive: &ResearchArchive,
    cited: &BTreeSet<(String, u32)>,
    lines: &BTreeMap<String, usize>,
    links: &BTreeMap<String, String>,
) -> String {
    let mut counts = BTreeMap::new();
    for record in &archive.records {
        *counts.entry(record.kind.as_str()).or_insert(0usize) += 1;
    }
    let counts = counts
        .iter()
        .map(|(kind, count)| format!("{kind} {count}"))
        .collect::<Vec<_>>()
        .join(" · ");
    let cited_records = archive
        .records
        .iter()
        .filter(|record| cited.contains(&(record.id.clone(), record.revision)))
        .collect::<Vec<_>>();
    let cited_artifacts = archive
        .artifacts
        .iter()
        .filter(|artifact| {
            cited.contains(&(artifact.id.clone(), artifact.revision))
                && links.contains_key(&format!("{}:{}", artifact.id, artifact.revision))
        })
        .collect::<Vec<_>>();
    let mut text = format!(
        "## 证据总览\n\n记录总数：{}；主选题、理论与结论引用的证据：{} 条记录、{} 份材料。\n\n按类型：{}\n\n完整证据（JSON Lines，每行一条脱敏记录，含 source_refs 与正文）：[data/evidence.jsonl](data/evidence.jsonl)\n\n",
        archive.records.len(),
        cited_records.len(),
        cited_artifacts.len(),
        counts
    );
    if !cited_records.is_empty() {
        text.push_str(
            "### 引用证据索引\n\n| 类型 | 标题 | 记录 | 位置 |\n| --- | --- | --- | --- |\n",
        );
        for record in &cited_records {
            let key = format!("{}:{}", record.id, record.revision);
            let line = lines
                .get(&key)
                .map(|line| format!("第 {line} 行"))
                .unwrap_or_default();
            let location = if SECTIONS
                .iter()
                .any(|(_, _, kinds)| kinds.contains(&record.kind.as_str()))
            {
                format!(
                    "[记录](#record-{}-{}) · {line}",
                    record.id, record.revision
                )
            } else {
                line
            };
            text.push_str(&format!(
                "| {} | {} | {} / {} | {} |\n",
                record.kind,
                record.title.replace('|', "\\|").replace('\n', " "),
                record.id,
                record.revision,
                location
            ));
        }
        text.push('\n');
    }
    if !cited_artifacts.is_empty() {
        text.push_str("### 引用材料\n\n");
        for artifact in &cited_artifacts {
            if let Some(path) = links.get(&format!("{}:{}", artifact.id, artifact.revision)) {
                text.push_str(&format!(
                    "- [{}]({}) · {} / {}\n",
                    artifact.original_name.replace('[', "(").replace(']', ")"),
                    url_path(path),
                    artifact.id,
                    artifact.revision
                ));
            }
        }
        text.push('\n');
    }
    text
}

fn cited_references(archive: &ResearchArchive) -> BTreeSet<(String, u32)> {
    let latest_theory = archive
        .records
        .iter()
        .filter(|record| {
            record.kind == "theory_package" && record.applicability == Applicability::Current
        })
        .max_by(|a, b| a.created_at.cmp(&b.created_at));
    let mut refs = BTreeSet::new();
    for record in &archive.records {
        let include = match record.kind.as_str() {
            "selected_topic" | "final_validation" | "research_summary" => {
                record.applicability == Applicability::Current
            }
            "theory_package" => latest_theory.is_some_and(|theory| {
                theory.id == record.id && theory.revision == record.revision
            }),
            _ => false,
        };
        if !include {
            continue;
        }
        for reference in &record.source_refs {
            refs.insert((reference.id.clone(), reference.revision));
        }
        collect_references(&record.body, &mut refs);
    }
    refs
}

fn collect_references(value: &Value, refs: &mut BTreeSet<(String, u32)>) {
    match value {
        Value::Object(map) => {
            if let (Some(id), Some(revision)) = (
                map.get("id").and_then(Value::as_str),
                map.get("revision").and_then(Value::as_u64),
            ) {
                refs.insert((id.to_owned(), revision as u32));
            }
            for value in map.values() {
                collect_references(value, refs);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_references(item, refs);
            }
        }
        _ => {}
    }
}

fn file_digest(path: &Path) -> Result<String> {
    use std::io::Read;
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn reproduction(archive: &ResearchArchive, links: &BTreeMap<String, String>) -> String {
    let mut text = String::from(
        "接收方需要按冻结合同准备运行环境并绑定自己的计算目标。此资料包不包含凭据，也不会自动恢复调度权。\n\n",
    );
    for record in archive
        .records
        .iter()
        .filter(|r| r.kind == "simulation_manifest")
    {
        if let Ok(manifest) = serde_json::from_value::<SimulationManifest>(record.body.clone()) {
            text.push_str(&format!("### 仿真 {}\n\n语言：{} · 实际版本：{} · 目的：{}\n\n理论：{} / {}\n\n依赖快照：\n\n```text\n{}\n```\n\n入口：`{}`，按每个分片的原始 `config.json` 运行。\n\n",manifest.id,manifest.language,manifest.runtime_version,manifest.purpose,manifest.theory_ref.id,manifest.theory_ref.revision,manifest.dependency_snapshot,manifest.entrypoint));
            for artifact in archive.artifacts.iter().filter(|a| {
                a.attempt_id.as_deref() == Some(&manifest.attempt_id)
                    && a.original_name.ends_with("config.json")
            }) {
                if let Some(path) = links.get(&format!("{}:{}", artifact.id, artifact.revision)) {
                    text.push_str(&format!("- [分片冻结输入]({})\n", url_path(path)));
                }
            }
        }
    }
    text
}

pub fn render_markdown(markdown: &str) -> String {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_MATH;
    let events = Parser::new_ext(markdown, options).map(|event| match event {
        Event::Html(text) | Event::InlineHtml(text) => Event::Text(text),
        Event::InlineMath(text) => {
            Event::Html(format!("<span class=\"math inline\">{}</span>", escape(&text)).into())
        }
        Event::DisplayMath(text) => {
            Event::Html(format!("<div class=\"math display\">{}</div>", escape(&text)).into())
        }
        Event::Start(Tag::Link {
            link_type,
            dest_url,
            title,
            id,
        }) => {
            let safe = safe_link(&dest_url);
            Event::Start(Tag::Link {
                link_type,
                dest_url: safe.into(),
                title,
                id,
            })
        }
        Event::Start(Tag::Image {
            link_type,
            dest_url,
            title,
            id,
        }) => {
            let safe = if dest_url.contains("://") || dest_url.starts_with("data:") {
                String::new()
            } else {
                safe_link(&dest_url)
            };
            Event::Start(Tag::Image {
                link_type,
                dest_url: safe.into(),
                title,
                id,
            })
        }
        other => other,
    });
    let mut html = String::new();
    html::push_html(&mut html, events);
    html
}
fn safe_link(link: &str) -> String {
    if link.to_ascii_lowercase().starts_with("https://")
        || link.to_ascii_lowercase().starts_with("http://")
        || (!link.contains(':') && !link.starts_with("//") && !link.split('/').any(|p| p == ".."))
    {
        link.into()
    } else {
        "#".into()
    }
}
fn render_value(value: &Value, out: &mut String, depth: usize) {
    match value {
        Value::Null => out.push_str("未取得\n\n"),
        Value::String(s) => {
            out.push_str(s);
            out.push_str("\n\n");
        }
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                out.push_str(&format!("**{}**\n\n", i + 1));
                render_value(item, out, depth + 1);
            }
        }
        Value::Object(map) => {
            for (name, value) in map {
                if [
                    "raw",
                    "native",
                    "files",
                    "artifacts",
                    "assets",
                    "_settings",
                    "reuse_basis",
                ]
                .contains(&name.as_str())
                {
                    continue;
                }
                out.push_str(&format!("**{}**\n\n", name.replace('_', " ")));
                if depth < 8 {
                    render_value(value, out, depth + 1);
                } else {
                    out.push_str(&format!(
                        "```json\n{}\n```\n\n",
                        serde_json::to_string_pretty(value).unwrap_or_default()
                    ));
                }
            }
        }
        _ => out.push_str(&format!("{value}\n\n")),
    }
}
pub fn redact(value: &mut Value) {
    match value {
        Value::Object(map) => {
            let keys = map
                .keys()
                .filter(|k| secret_name(k))
                .cloned()
                .collect::<Vec<_>>();
            for key in keys {
                map.insert(key, Value::String("[需要在目标电脑重新绑定]".into()));
            }
            for child in map.values_mut() {
                redact(child);
            }
        }
        Value::Array(items) => {
            for item in items {
                redact(item)
            }
        }
        Value::String(text) => {
            if let Ok(mut url) = url::Url::parse(text) {
                if ["http", "https"].contains(&url.scheme()) {
                    let _ = url.set_username("");
                    let _ = url.set_password(None);
                    let pairs = url
                        .query_pairs()
                        .filter(|(k, _)| !is_sensitive_name(k))
                        .map(|(k, v)| (k.into_owned(), v.into_owned()))
                        .collect::<Vec<_>>();
                    url.set_query(None);
                    if !pairs.is_empty() {
                        url.query_pairs_mut().extend_pairs(pairs);
                    }
                    *text = url.into();
                }
            }
        }
        _ => {}
    }
}
fn secret_name(key: &str) -> bool {
    let k = key.to_ascii_lowercase().replace('-', "_");
    [
        "key",
        "api_key",
        "apikey",
        "secret",
        "secret_key",
        "secretkey",
        "token",
        "access_token",
        "refresh_token",
        "password",
        "authorization",
        "cookie",
        "private_key",
        "credential_ref",
        "secret_headers",
        "upload_ref",
    ]
    .contains(&k.as_str())
}
fn copy_tree(source: &Path, destination: &Path) -> Result<()> {
    for entry in walkdir::WalkDir::new(source).follow_links(false) {
        let entry = entry?;
        if entry.file_type().is_symlink() {
            bail!("阅读资源不允许符号链接");
        }
        let path = destination.join(entry.path().strip_prefix(source)?);
        if entry.file_type().is_dir() {
            fs::create_dir_all(path)?;
        } else {
            fs::copy(entry.path(), path)?;
        }
    }
    Ok(())
}
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
fn url_path(path: &str) -> String {
    path.split('/')
        .map(|s| {
            url::form_urlencoded::byte_serialize(s.as_bytes())
                .collect::<String>()
                .replace('+', "%20")
        })
        .collect::<Vec<_>>()
        .join("/")
}
