use crate::{Applicability, Record, ResearchArchive};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Collapse append-only record revisions down to the latest revision per record ID,
/// preserving creation order and dropping deleted annotations or superseded rows.
pub fn latest_active_records<'a>(archive: &'a ResearchArchive, kind: &str) -> Vec<&'a Record> {
    let mut best: BTreeMap<&str, &'a Record> = BTreeMap::new();
    for record in &archive.records {
        if record.kind != kind {
            continue;
        }
        best.entry(record.id.as_str())
            .and_modify(|cur| {
                if record.revision >= cur.revision {
                    *cur = record;
                }
            })
            .or_insert(record);
    }
    let mut items: Vec<&'a Record> = best
        .into_values()
        .filter(|r| {
            r.applicability != Applicability::Superseded
                && r.body.get("deleted").and_then(Value::as_bool) != Some(true)
        })
        .collect();
    items.sort_by(|a, b| a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)));
    items
}

fn str_field<'a>(value: &'a Value, keys: &[&str]) -> &'a str {
    for key in keys {
        if let Some(s) = value.get(*key).and_then(Value::as_str) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return trimmed;
            }
        }
    }
    ""
}

fn year_field(value: &Value) -> String {
    match value.get("year") {
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(s)) => s.trim().to_owned(),
        _ => String::new(),
    }
}

fn authors_list(value: &Value) -> Vec<String> {
    match value.get("authors") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|v| {
                v.as_str()
                    .map(str::trim)
                    .or_else(|| v.get("name").and_then(Value::as_str).map(str::trim))
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            })
            .collect(),
        Some(Value::String(s)) => s
            .split([',', ';', '，', '；'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

fn escape_bib(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('{', "\\{")
        .replace('}', "\\}")
        .replace('&', "\\&")
        .replace('%', "\\%")
        .replace('#', "\\#")
        .replace('_', "\\_")
        .replace(['\r', '\n'], " ")
        .trim()
        .to_owned()
}

fn escape_md_cell(value: &str) -> String {
    value
        .replace('|', "\\|")
        .replace('\r', "")
        .replace('\n', " ")
        .trim()
        .to_owned()
}

fn ascii_slug(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn make_citekey(
    authors: &[String],
    year: &str,
    title: &str,
    used: &mut BTreeSet<String>,
) -> String {
    let surname = authors
        .first()
        .and_then(|a| {
            let trimmed = a.trim();
            if let Some((last, _)) = trimmed.split_once(',') {
                Some(ascii_slug(last))
            } else {
                trimmed.split_whitespace().last().map(ascii_slug)
            }
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "ref".into());
    let yr = if year.chars().all(|c| c.is_ascii_digit()) && year.len() == 4 {
        year.to_owned()
    } else {
        "nd".into()
    };
    let word = title
        .split(|c: char| !c.is_ascii_alphanumeric())
        .map(ascii_slug)
        .find(|w| {
            w.len() >= 3
                && !matches!(
                    w.as_str(),
                    "the" | "and" | "for" | "with" | "from" | "via" | "using" | "towards" | "toward"
                )
        })
        .unwrap_or_else(|| "paper".into());
    let base = format!("{surname}{yr}{word}");
    if used.insert(base.clone()) {
        return base;
    }
    for suffix in 'b'..='z' {
        let candidate = format!("{base}{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base}{n}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}

/// Deterministic BibTeX generator from verified `prior_work` records.
/// Only emits fields actually present in the stored record; never fabricates metadata.
pub fn render_bibtex(archive: &ResearchArchive) -> (String, usize) {
    let papers = latest_active_records(archive, "prior_work");
    let mut used_keys = BTreeSet::new();
    let mut out = String::new();
    let mut count = 0usize;

    let mut seen_titles = BTreeSet::new();
    let mut seen_dois = BTreeSet::new();
    for record in papers {
        let title = str_field(&record.body, &["title"]);
        let title = if title.is_empty() {
            record.title.trim()
        } else {
            title
        };
        if title.is_empty() {
            continue;
        }
        seen_titles.insert(ascii_slug(title));
        let authors = authors_list(&record.body);
        let year = year_field(&record.body);
        let journal = str_field(&record.body, &["journal", "venue"]);
        let doi_raw = str_field(&record.body, &["doi"]);
        let doi = doi_raw
            .trim()
            .trim_start_matches("https://doi.org/")
            .trim_start_matches("http://doi.org/")
            .trim_start_matches("doi:")
            .trim_start_matches("DOI:")
            .trim();
        if !doi.is_empty() {
            seen_dois.insert(doi.to_ascii_lowercase());
        }
        let arxiv = str_field(&record.body, &["arxiv_id"]);
        let url = str_field(&record.body, &["url"]);
        let entry_type = if !journal.is_empty() {
            "article"
        } else {
            "misc"
        };
        let key = make_citekey(&authors, &year, title, &mut used_keys);
        out.push_str(&format!("@{entry_type}{{{key},\n"));
        out.push_str(&format!("  title = {{{{{}}}}},\n", escape_bib(title)));
        if !authors.is_empty() {
            let joined = authors
                .iter()
                .map(|a| escape_bib(a))
                .collect::<Vec<_>>()
                .join(" and ");
            out.push_str(&format!("  author = {{{joined}}},\n"));
        }
        if !journal.is_empty() {
            out.push_str(&format!("  journal = {{{}}},\n", escape_bib(journal)));
        }
        if !year.is_empty() {
            out.push_str(&format!("  year = {{{}}},\n", escape_bib(&year)));
        }
        if !doi.is_empty() {
            out.push_str(&format!("  doi = {{{}}},\n", escape_bib(doi)));
        }
        if !arxiv.is_empty() {
            out.push_str(&format!(
                "  eprint = {{{}}},\n  archivePrefix = {{arXiv}},\n",
                escape_bib(arxiv)
            ));
        }
        if !url.is_empty() {
            out.push_str(&format!("  url = {{{}}},\n", escape_bib(url)));
        }
        out.push_str("}\n\n");
        count += 1;
    }

    // Fallback for PDF/Markdown-only projects: synthesize honest BibTeX entries from
    // parsed `canonical_document` records that do not already have a `prior_work` entry.
    for doc in latest_active_records(archive, "canonical_document") {
        let excerpt = doc
            .body
            .get("quality")
            .and_then(|q| q.get("first_excerpt"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let inferred_title = excerpt
            .lines()
            .find_map(|line| {
                let t = line.trim().trim_start_matches('#').trim();
                (t.len() >= 12 && !t.to_ascii_lowercase().starts_with("doi:")).then_some(t)
            })
            .unwrap_or_else(|| {
                doc.title
                    .split(" · ")
                    .next()
                    .unwrap_or(doc.title.as_str())
                    .trim()
            });
        let title_slug = ascii_slug(inferred_title);
        if inferred_title.is_empty() || (!title_slug.is_empty() && seen_titles.contains(&title_slug)) {
            continue;
        }
        let doi = excerpt
            .split_whitespace()
            .find_map(|tok| {
                let clean = tok
                    .trim_matches(|c: char| matches!(c, '(' | ')' | ',' | ';' | '.' | '[' | ']'))
                    .trim_start_matches("https://doi.org/")
                    .trim_start_matches("http://doi.org/")
                    .trim_start_matches("doi:")
                    .trim_start_matches("DOI:");
                (clean.starts_with("10.") && clean.contains('/') && clean.len() >= 8)
                    .then(|| clean.to_owned())
            })
            .unwrap_or_default();
        if !doi.is_empty() && seen_dois.contains(&doi.to_ascii_lowercase()) {
            continue;
        }
        let year = excerpt
            .split(|c: char| !c.is_ascii_digit())
            .find(|w| w.len() == 4 && (w.starts_with("19") || w.starts_with("20")))
            .unwrap_or("")
            .to_owned();
        if !title_slug.is_empty() {
            seen_titles.insert(title_slug);
        }
        if !doi.is_empty() {
            seen_dois.insert(doi.to_ascii_lowercase());
        }
        let key = make_citekey(&[], &year, inferred_title, &mut used_keys);
        out.push_str(&format!("@misc{{{key},\n"));
        out.push_str(&format!("  title = {{{{{}}}}},\n", escape_bib(inferred_title)));
        if !year.is_empty() {
            out.push_str(&format!("  year = {{{}}},\n", escape_bib(&year)));
        }
        if !doi.is_empty() {
            out.push_str(&format!("  doi = {{{}}},\n", escape_bib(&doi)));
        }
        out.push_str("  note = {Parsed from imported project document; verify metadata before final submission},\n");
        out.push_str("}\n\n");
        count += 1;
    }

    if count == 0 {
        out.push_str("% 当前项目尚未入库带元数据的文献（prior_work 或已解析全文）。\n% 请在「文献工坊」检索或导入论文后重新导出。\n");
    }
    (out, count)
}

fn decision_label(code: &str) -> &'static str {
    match code {
        "keep" => "保留精读",
        "baseline" => "核心基线",
        "maybe" => "待定",
        "skip" => "排除",
        _ => "未筛选",
    }
}

/// Elicit / Systematic-Review style Literature Synthesis Matrix in Markdown.
pub fn render_literature_matrix(archive: &ResearchArchive) -> (String, usize) {
    let papers = latest_active_records(archive, "prior_work");
    let mut out = format!(
        "# 文献横向对比矩阵 · {}\n\n> 项目修订 {} · 纳入联网文献 {} 篇 · 本地 PDF {} 篇\n\n",
        archive.project.title,
        archive.run.research_revision,
        papers.len(),
        archive
            .artifacts
            .iter()
            .filter(|a| a.kind == "source_pdf")
            .count()
    );

    if papers.is_empty() {
        out.push_str("当前尚未保存文献矩阵条目。请在「文献与 PDF」中搜论文并点击「加入文献库」，再补充核心问题、方法取舍、局限与最强基线。\n");
        return (out, 0);
    }

    out.push_str("| 文献 | 年份 / 期刊 | 筛选状态 | 核心问题 | 方法与取舍 | 关键假设与局限 | 最强基线 / 指标 | 核心结论 |\n");
    out.push_str("| --- | --- | --- | --- | --- | --- | --- | --- |\n");
    for record in &papers {
        let b = &record.body;
        let m = b.get("matrix").unwrap_or(&Value::Null);
        let title = str_field(b, &["title"]);
        let title = if title.is_empty() {
            record.title.as_str()
        } else {
            title
        };
        let year = year_field(b);
        let journal = str_field(b, &["journal", "venue"]);
        let metrics = str_field(b, &["metrics_badge"]);
        let mut venue_parts = Vec::new();
        if !year.is_empty() {
            venue_parts.push(year);
        }
        if !journal.is_empty() {
            venue_parts.push(journal.to_owned());
        }
        if !metrics.is_empty() {
            venue_parts.push(metrics.to_owned());
        }
        let doi = str_field(b, &["doi"]);
        let title_cell = if !doi.is_empty() {
            format!("{} (`{}`)", escape_md_cell(title), escape_md_cell(doi))
        } else {
            escape_md_cell(title)
        };
        let decision = decision_label(str_field(m, &["decision"]));
        let problem = escape_md_cell(str_field(m, &["problem"]));
        let method = escape_md_cell(str_field(m, &["method"]));
        let limitation = escape_md_cell(str_field(m, &["limitation", "assumption"]));
        let baseline = escape_md_cell(str_field(m, &["baseline"]));
        let takeaway = escape_md_cell(str_field(m, &["takeaway"]));

        out.push_str(&format!(
            "| {title_cell} | {} | {decision} | {problem} | {method} | {limitation} | {baseline} | {takeaway} |\n",
            escape_md_cell(&venue_parts.join(" · "))
        ));
    }
    (out, papers.len())
}

/// Consolidated reading notes & local PDF annotations with exact page/DOI locators.
pub fn render_reading_notes(archive: &ResearchArchive) -> (String, usize) {
    let annotations = latest_active_records(archive, "annotation");
    let notes = latest_active_records(archive, "reading_note");
    let artifact_names: BTreeMap<&str, &str> = archive
        .artifacts
        .iter()
        .map(|a| (a.id.as_str(), a.original_name.as_str()))
        .collect();

    let total = annotations.len() + notes.len();
    let mut out = format!(
        "# 精读批注与原文摘录 · {}\n\n> PDF 批注 {} 条 · 在线精读笔记 {} 条\n\n",
        archive.project.title,
        annotations.len(),
        notes.len()
    );

    if total == 0 {
        out.push_str("暂无 PDF 批注或在线精读笔记。在内置 PDF 阅读器划选高亮/批注，或在线精读弹窗保存笔记后，会按原文页码自动汇总于此。\n");
        return (out, 0);
    }

    if !annotations.is_empty() {
        out.push_str("## 本地 PDF 划选与批注\n\n");
        let mut by_paper: BTreeMap<&str, Vec<&Record>> = BTreeMap::new();
        for ann in &annotations {
            let pid = str_field(&ann.body, &["paper_id"]);
            by_paper.entry(pid).or_default().push(ann);
        }
        for (pid, mut list) in by_paper {
            list.sort_by_key(|r| r.body.get("page").and_then(Value::as_u64).unwrap_or(0));
            let name = artifact_names.get(pid).copied().unwrap_or(pid);
            out.push_str(&format!("### {name}\n\n"));
            for ann in list {
                let page = ann.body.get("page").and_then(Value::as_u64).unwrap_or(0);
                let quote = str_field(&ann.body, &["quote"]);
                let text = str_field(&ann.body, &["text"]);
                out.push_str(&format!("- **第 {page} 页**\n"));
                if !quote.is_empty() {
                    out.push_str(&format!("  > {}\n", quote.replace('\n', "\n  > ")));
                }
                if !text.is_empty() {
                    out.push_str(&format!("  - 批注：{text}\n"));
                }
            }
            out.push('\n');
        }
    }

    if !notes.is_empty() {
        out.push_str("## 在线精读与结构化笔记\n\n");
        for note in &notes {
            let tag = str_field(&note.body, &["tag"]);
            let paper_title = str_field(&note.body, &["paper_title"]);
            let doi = str_field(&note.body, &["doi"]);
            let quote = str_field(&note.body, &["quote"]);
            let takeaway = str_field(&note.body, &["takeaway", "text"]);
            let header = if tag.is_empty() {
                note.title.clone()
            } else {
                format!("[{tag}] {}", note.title)
            };
            out.push_str(&format!("### {header}\n\n"));
            if !paper_title.is_empty() || !doi.is_empty() {
                out.push_str(&format!(
                    "- 来源：{paper_title}{}\n",
                    if doi.is_empty() {
                        String::new()
                    } else {
                        format!(" (`DOI: {doi}`)")
                    }
                ));
            }
            if !quote.is_empty() {
                out.push_str(&format!("> {}\n\n", quote.replace('\n', "\n> ")));
            }
            if !takeaway.is_empty() {
                out.push_str(&format!("{takeaway}\n\n"));
            }
        }
    }

    (out, total)
}

fn idea_status_label(code: &str) -> &'static str {
    match code {
        "testing" => "最小诊断中",
        "kept" => "保留主线",
        "dropped" => "已证伪/放弃",
        _ => "草稿",
    }
}

/// Complete human-readable research dossier combining brief, literature matrix,
/// bottlenecks, hypothesis/diagnostic cards, reading notes, and verified BibTeX.
pub fn render_research_dossier(archive: &ResearchArchive) -> (String, usize) {
    let limitations = latest_active_records(archive, "research_limitation");
    let ideas = latest_active_records(archive, "candidate_idea");
    let (matrix_md, paper_count) = render_literature_matrix(archive);
    let (notes_md, note_count) = render_reading_notes(archive);
    let (bibtex, bib_count) = render_bibtex(archive);

    let mut out = format!(
        "# 科研工作简报 · {}\n\n> 项目修订 {} · 文献 {} 篇 · 批注笔记 {} 条 · 研究瓶颈 {} 条 · 假设卡 {} 个\n\n## 1. 研究问题与约束\n\n{}\n\n",
        archive.project.title,
        archive.run.research_revision,
        paper_count,
        note_count,
        limitations.len(),
        ideas.len(),
        archive.project.brief.trim()
    );

    out.push_str("## 2. 研究瓶颈与挑战假设\n\n");
    if limitations.is_empty() {
        out.push_str("暂未记录研究瓶颈。\n\n");
    } else {
        for lim in &limitations {
            let bottleneck = str_field(&lim.body, &["bottleneck", "summary", "text"]);
            let methods = str_field(&lim.body, &["affected_methods"]);
            let evidence = str_field(&lim.body, &["evidence_quote"]);
            out.push_str(&format!("### {}\n\n", lim.title));
            if !bottleneck.is_empty() {
                out.push_str(&format!("- 瓶颈描述：{bottleneck}\n"));
            }
            if !methods.is_empty() {
                out.push_str(&format!("- 涉及方法：{methods}\n"));
            }
            if !evidence.is_empty() {
                out.push_str(&format!("- 原文依据：> {evidence}\n"));
            }
            out.push('\n');
        }
    }

    out.push_str("## 3. 选题假设与最小诊断计划\n\n");
    if ideas.is_empty() {
        out.push_str("暂未创建选题假设卡。\n\n");
    } else {
        for rec in &ideas {
            let idea = rec.body.get("idea").unwrap_or(&rec.body);
            let status = idea_status_label(str_field(&rec.body, &["status"]));
            let question = str_field(idea, &["research_question"]);
            let assumption = str_field(idea, &["challenged_assumption"]);
            let mechanism = str_field(idea, &["new_mechanism"]);
            let baseline = str_field(idea, &["strongest_baseline"]);
            let pilot = str_field(idea, &["minimum_pilot"]);
            let continue_sig = str_field(idea, &["continue_signal"]);
            let falsifier = str_field(idea, &["falsifier"]);
            let contrib = str_field(idea, &["expected_contribution"]);
            let assessment = rec.body.get("assessment");
            out.push_str(&format!("### {} [`{status}`]\n\n", rec.title));
            if let Some(a) = assessment.filter(|v| v.is_object()) {
                let nov = a["novelty_score"].as_u64();
                let diff = a["difficulty_score"].as_u64();
                let tier = str_field(a, &["recommendation_tier"]);
                let nov_lvl = str_field(a, &["novelty_level"]);
                let diff_lvl = str_field(a, &["difficulty_level"]);
                let cycle = str_field(&a["difficulty_breakdown"], &["estimated_cycle"]);
                let mut summary_bits = Vec::new();
                if !tier.is_empty() {
                    summary_bits.push(format!("推荐档位：**{tier}**"));
                }
                if let Some(n) = nov {
                    summary_bits.push(format!("创新性：**{n}/10** ({nov_lvl})"));
                }
                if let Some(d) = diff {
                    summary_bits.push(format!("难度：**{d}/10** ({diff_lvl})"));
                }
                if !cycle.is_empty() {
                    summary_bits.push(format!("预计周期：{cycle}"));
                }
                if !summary_bits.is_empty() {
                    out.push_str(&format!("> {}\n\n", summary_bits.join(" · ")));
                }
                let nov_why = str_field(a, &["novelty_rationale"]);
                if !nov_why.is_empty() {
                    out.push_str(&format!("- **创新性评估**：{nov_why}\n"));
                }
                let risks = str_field(&a["difficulty_breakdown"], &["main_risks"]);
                if !risks.is_empty() {
                    out.push_str(&format!("- **主要难度与风险**：{risks}\n"));
                }
                let feas = str_field(a, &["feasibility_summary"]);
                if !feas.is_empty() {
                    out.push_str(&format!("- **思路合理性**：{feas}\n"));
                }
            }
            if !question.is_empty() {
                out.push_str(&format!("- **研究问题**：{question}\n"));
            }
            if !assumption.is_empty() {
                out.push_str(&format!("- **挑战的旧假设**：{assumption}\n"));
            }
            if !mechanism.is_empty() {
                out.push_str(&format!("- **核心新机制**：{mechanism}\n"));
            }
            if !contrib.is_empty() {
                out.push_str(&format!("- **可验证贡献**：{contrib}\n"));
            }
            if !baseline.is_empty() {
                out.push_str(&format!("- **最强可比基线**：{baseline}\n"));
            }
            if !pilot.is_empty() {
                out.push_str(&format!("- **最小诊断实验**：{pilot}\n"));
            }
            if !continue_sig.is_empty() {
                out.push_str(&format!("- **继续信号**：{continue_sig}\n"));
            }
            if !falsifier.is_empty() {
                out.push_str(&format!("- **放弃 / 证伪信号**：{falsifier}\n"));
            }
            if let Some(eb) = assessment.and_then(|a| a.get("evidence_basis")) {
                for (key, label) in [
                    ("established_evidence", "已有证据"),
                    ("reasonable_inference", "合理推测"),
                    ("unverified_assumptions", "待验证假设"),
                ] {
                    if let Some(items) = eb.get(key).and_then(Value::as_array) {
                        let joined: Vec<&str> = items.iter().filter_map(Value::as_str).filter(|s| !s.trim().is_empty()).collect();
                        if !joined.is_empty() {
                            out.push_str(&format!("- **【{label}】**：{}\n", joined.join("；")));
                        }
                    }
                }
            }
            out.push('\n');
        }
    }

    out.push_str("---\n\n");
    out.push_str(&matrix_md);
    out.push_str("\n---\n\n");
    out.push_str(&notes_md);
    out.push_str("\n---\n\n## BibTeX 参考文献\n\n```bibtex\n");
    out.push_str(&bibtex);
    out.push_str("```\n");

    let total_items = paper_count + note_count + limitations.len() + ideas.len() + bib_count;
    (out, total_items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Artifact, EvidenceKind, Project, ResearchRun, RunStatus, Stage, now,
    };
    use serde_json::json;

    fn sample_archive(records: Vec<Record>) -> ResearchArchive {
        ResearchArchive {
            format_version: 1,
            snapshot_id: "snap-1".into(),
            snapshot_at: now(),
            project: Project {
                id: "p1".into(),
                title: "稀疏信号恢复".into(),
                brief: "在强脉冲噪声下提升恢复精度".into(),
                revision: 1,
                active_run_id: "r1".into(),
                run_mode: crate::RunMode::default(),
                archived: false,
                created_at: now(),
                updated_at: now(),
            },
            run: ResearchRun {
                id: "r1".into(),
                project_id: "p1".into(),
                research_revision: 1,
                stage: Stage::PaperIngestion,
                status: RunStatus::Paused,
                reason: None,
                outcome: None,
                iteration_count: 0,
                created_at: now(),
                updated_at: now(),
                owner_id: "local".into(),
                owner_generation: 1,
                handed_off: false,
                recovery_pending: false,
                usage: crate::Usage::default(),
            },
            revisions: vec![],
            branches: vec![],
            pivot_decisions: vec![],
            tasks: vec![],
            attempts: vec![],
            records,
            artifacts: vec![Artifact {
                id: "pdf-1".into(),
                project_id: "p1".into(),
                run_id: Some("r1".into()),
                branch_id: None,
                revision: 1,
                research_revision: 1,
                kind: "source_pdf".into(),
                original_name: "attention_2017.pdf".into(),
                media_type: "application/pdf".into(),
                relative_path: "research/p1/papers/attention.pdf".into(),
                size: 1024,
                attempt_id: None,
                source: None,
                created_at: now(),
            }],
            messages: vec![],
            checkpoints: vec![],
        }
    }

    fn mk_rec(id: &str, rev: u32, kind: &str, title: &str, body: Value) -> Record {
        Record {
            id: id.into(),
            project_id: "p1".into(),
            run_id: Some("r1".into()),
            branch_id: None,
            revision: rev,
            research_revision: 1,
            kind: kind.into(),
            title: title.into(),
            body,
            evidence_kind: EvidenceKind::Literature,
            applicability: Applicability::Current,
            source_refs: vec![],
            attempt_id: None,
            created_at: format!("2026-01-0{rev}T00:00:00Z"),
        }
    }

    #[test]
    fn bibtex_escapes_and_deduplicates_citekeys_and_uses_latest_revision() {
        let mut w2 = mk_rec(
            "w2",
            1,
            "prior_work",
            "Attention for 100% Sparse",
            json!({"title":"Attention for 100% Sparse","authors":["Vaswani, A."],"year":2017,"url":"https://example.org"}),
        );
        w2.created_at = "2026-01-03T00:00:00Z".into();
        let archive = sample_archive(vec![
            mk_rec(
                "w1",
                1,
                "prior_work",
                "Old title",
                json!({"title":"Old title","authors":["Ashish Vaswani"],"year":2017,"doi":"10.1/a"}),
            ),
            mk_rec(
                "w1",
                2,
                "prior_work",
                "Attention & Is All You Need",
                json!({"title":"Attention & Is All You Need","authors":["Ashish Vaswani","Noam Shazeer"],"year":2017,"journal":"NeurIPS","doi":"10.1/a","arxiv_id":"1706.03762"}),
            ),
            w2,
        ]);
        let (bib, count) = render_bibtex(&archive);
        assert_eq!(count, 2);
        assert!(bib.contains("@article{vaswani2017attention,"));
        assert!(bib.contains("@misc{vaswani2017attentionb,"));
        assert!(bib.contains("Attention \\& Is All You Need"));
        assert!(bib.contains("100\\% Sparse"));
        assert!(bib.contains("eprint = {1706.03762}"));
        assert!(!bib.contains("Old title"));
    }

    #[test]
    fn reading_notes_skips_deleted_annotations_and_keeps_active_quotes() {
        let mut del = mk_rec(
            "a2",
            2,
            "annotation",
            "deleted",
            json!({"paper_id":"pdf-1","page":2,"quote":"gone","deleted":true}),
        );
        del.applicability = Applicability::Superseded;
        let archive = sample_archive(vec![
            mk_rec(
                "a1",
                1,
                "annotation",
                "p1",
                json!({"paper_id":"pdf-1","page":3,"quote":"self-attention scales quadratically","text":"瓶颈在于长序列显存","deleted":false}),
            ),
            mk_rec(
                "a2",
                1,
                "annotation",
                "old",
                json!({"paper_id":"pdf-1","page":2,"quote":"gone","deleted":false}),
            ),
            del,
            mk_rec(
                "n1",
                1,
                "reading_note",
                "核心局限",
                json!({"paper_title":"Paper B","doi":"10.1/b","tag":"局限/瓶颈","quote":"assumes Gaussian noise","takeaway":"脉冲噪声下失效"}),
            ),
        ]);
        let (md, count) = render_reading_notes(&archive);
        assert_eq!(count, 2);
        assert!(md.contains("attention_2017.pdf"));
        assert!(md.contains("self-attention scales quadratically"));
        assert!(!md.contains("gone"));
        assert!(md.contains("[局限/瓶颈] 核心局限"));
    }

    #[test]
    fn bibtex_falls_back_to_canonical_documents_without_duplicating_prior_work() {
        let archive = sample_archive(vec![mk_rec(
            "doc-1",
            1,
            "canonical_document",
            "paper.pdf · OXR 解析结果",
            json!({
                "quality": {
                    "first_excerpt": "# Uniform Asymptotics for Robust Location Estimates\n2004, Vol. 32\nDOI: 10.1214/009053604000000544"
                }
            }),
        )]);
        let (bib, count) = render_bibtex(&archive);
        assert_eq!(count, 1);
        assert!(bib.contains("@misc{"));
        assert!(bib.contains("Uniform Asymptotics for Robust Location Estimates"));
        assert!(bib.contains("10.1214/009053604000000544"));
        assert!(bib.contains("year = {2004}"));
    }
}
