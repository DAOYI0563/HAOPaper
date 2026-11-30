use super::*;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
struct DirectionProposalOutput {
    #[serde(default)]
    overview_summary: String,
    directions: Vec<ProposedDirection>,
}

#[derive(Debug, Clone, Deserialize)]
struct ProposedDirection {
    title: String,
    #[serde(default)]
    research_question: String,
    #[serde(default)]
    challenged_assumption: String,
    #[serde(default)]
    new_mechanism: String,
    #[serde(default)]
    expected_contribution: String,
    #[serde(default)]
    strongest_baseline: String,
    #[serde(default)]
    minimum_pilot: String,
    #[serde(default)]
    continue_signal: String,
    #[serde(default)]
    falsifier: String,
    #[serde(default)]
    source_papers: Vec<String>,
    #[serde(default = "default_score_6")]
    novelty_score: u8,
    #[serde(default)]
    novelty_level: String,
    #[serde(default)]
    novelty_rationale: String,
    #[serde(default = "default_score_6")]
    difficulty_score: u8,
    #[serde(default)]
    difficulty_level: String,
    #[serde(default = "default_sub_3")]
    theory_difficulty: u8,
    #[serde(default = "default_sub_3")]
    engineering_difficulty: u8,
    #[serde(default = "default_sub_3")]
    data_compute_difficulty: u8,
    #[serde(default)]
    estimated_cycle: String,
    #[serde(default)]
    main_risks: String,
    #[serde(default)]
    feasibility_summary: String,
    #[serde(default)]
    recommendation_tier: String,
    #[serde(default)]
    established_evidence: Vec<String>,
    #[serde(default)]
    reasonable_inference: Vec<String>,
    #[serde(default)]
    unverified_assumptions: Vec<String>,
}

fn default_score_6() -> u8 {
    6
}
fn default_sub_3() -> u8 {
    3
}

pub(crate) fn normalize_novelty_level(score: u8, raw: &str) -> String {
    let trimmed = raw.trim();
    if !trimmed.is_empty() {
        return trimmed.to_owned();
    }
    match score {
        8..=10 => "高",
        6..=7 => "中高",
        4..=5 => "中",
        _ => "增量",
    }
    .to_owned()
}

pub(crate) fn normalize_difficulty_level(score: u8, raw: &str) -> String {
    let trimmed = raw.trim();
    if !trimmed.is_empty() {
        return trimmed.to_owned();
    }
    match score {
        9..=10 => "极高",
        7..=8 => "高",
        4..=6 => "中",
        _ => "低",
    }
    .to_owned()
}

pub(crate) fn normalize_tier(novelty: u8, difficulty: u8, raw: &str) -> String {
    let trimmed = raw.trim();
    if !trimmed.is_empty() {
        return trimmed.to_owned();
    }
    if novelty >= 7 && difficulty <= 6 {
        "强烈推荐（高性价比）".into()
    } else if novelty >= 8 && difficulty >= 7 {
        "高创新冲刺".into()
    } else if difficulty <= 5 {
        "稳妥保底".into()
    } else {
        "高风险探索".into()
    }
}

/// Extract a compact, high-signal digest of a `canonical_document` for direction synthesis:
/// title, structure headings, formula samples, intro/abstract, and conclusion/limitations sections.
pub(crate) fn build_canonical_digest(record: &Record, max_markdown_chars: usize) -> Value {
    let markdown = record.body["markdown"].as_str().unwrap_or("");
    let headings: Vec<&str> = markdown
        .lines()
        .filter(|l| l.trim_start().starts_with('#'))
        .take(24)
        .collect();
    let formula_samples: Vec<String> = record.body["blocks"]
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .filter(|b| b["kind"].as_str() == Some("equation"))
                .filter_map(|b| b["text"].as_str())
                .map(|t| truncate_str(t.trim(), 240))
                .take(8)
                .collect()
        })
        .unwrap_or_default();
    let table_samples: Vec<String> = record.body["blocks"]
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .filter(|b| b["kind"].as_str() == Some("table"))
                .filter_map(|b| b["text"].as_str())
                .map(|t| truncate_str(t.trim(), 320))
                .take(3)
                .collect()
        })
        .unwrap_or_default();

    let intro_budget = (max_markdown_chars * 55) / 100;
    let tail_budget = max_markdown_chars.saturating_sub(intro_budget);
    let intro = truncate_str(markdown, intro_budget);
    let discussion = extract_conclusion_and_limits(markdown, tail_budget);

    json!({
        "ref": reference(record),
        "title": record.title,
        "source_engine": record.body["model"].as_str().unwrap_or("oxr"),
        "quality": {
            "headings": record.body["quality"]["headings"],
            "formulas": record.body["quality"]["formulas"],
            "tables": record.body["quality"]["tables"],
        },
        "headings": headings,
        "formula_samples": formula_samples,
        "table_samples": table_samples,
        "intro_excerpt": intro,
        "conclusion_and_limitations_excerpt": discussion,
    })
}

fn extract_conclusion_and_limits(markdown: &str, max_chars: usize) -> String {
    if max_chars == 0 || markdown.is_empty() {
        return String::new();
    }
    let mut sections: Vec<(String, String)> = Vec::new();
    let mut current_head = String::new();
    let mut current_body = String::new();
    for line in markdown.lines() {
        if line.trim_start().starts_with('#') {
            if !current_body.trim().is_empty() {
                sections.push((
                    std::mem::take(&mut current_head),
                    std::mem::take(&mut current_body),
                ));
            }
            current_head = line.trim().to_owned();
        } else {
            current_body.push_str(line);
            current_body.push('\n');
        }
    }
    if !current_body.trim().is_empty() {
        sections.push((current_head, current_body));
    }

    let keywords = [
        "conclusion",
        "discussion",
        "limitation",
        "future",
        "summary",
        "open problem",
        "experiment",
        "result",
        "结论",
        "讨论",
        "局限",
        "不足",
        "展望",
        "实验",
    ];
    let mut picked = String::new();
    for (head, body) in &sections {
        let lower = head.to_lowercase();
        if lower.contains("reference") || lower.contains("参考文献") || lower.contains("acknowledg")
        {
            continue;
        }
        if keywords.iter().any(|kw| lower.contains(kw)) {
            let chunk = format!("{head}\n{}", body.trim());
            if picked.chars().count() + chunk.chars().count() + 2 <= max_chars {
                if !picked.is_empty() {
                    picked.push_str("\n\n");
                }
                picked.push_str(&chunk);
            } else {
                let rem = max_chars.saturating_sub(picked.chars().count() + 2);
                if rem > 120 {
                    if !picked.is_empty() {
                        picked.push_str("\n\n");
                    }
                    picked.push_str(&truncate_str(&chunk, rem));
                }
                break;
            }
        }
    }
    if !picked.is_empty() {
        return picked;
    }
    // Fallback: take the last non-reference section or tail excerpt before References.
    let without_refs = markdown
        .split("\n# REFERENCES")
        .next()
        .or_else(|| markdown.split("\n# References").next())
        .unwrap_or(markdown);
    let total = without_refs.chars().count();
    let skip = total.saturating_sub(max_chars);
    without_refs.chars().skip(skip).collect()
}

fn truncate_str(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(limit).collect();
    out.push('…');
    out
}

const DIRECTIONS_INSTRUCTIONS: &str = r#"请基于已解析论文的原文细节（标题、公式、表格、假设与结论局限）、项目背景及已有研究瓶颈，从第一性原理出发，提出 4—5 个差异明显、可直接作为科研选题参考的具体研究方向，并对每一个方向做严格的「创新性」与「难度」量化评估。

要求：
1. 必须覆盖不同风险收益档位（例如：稳妥保底 / 强烈推荐（高性价比） / 高创新冲刺 / 高风险探索），不要给出换汤不换药的同质化变体。
2. 禁止虚空造概念或空喊"引入大模型/注意力机制"；每个方向必须指出它针对哪篇已解析论文的哪条具体假设、公式结构或边界失效点，并写清核心新机制、最强可比基线、低成本最小诊断实验，以及明确的继续信号与放弃/证伪信号。
3. 评分标准：
   - novelty_score (1-10 整数)：在最接近已有工作下评估真实新颖性（1-3 工程微调，4-5 局部增量，6-7 明确机制改进，8-10 范式或核心数学机制突破）。
   - difficulty_score (1-10 整数，10 最难)：综合理论推导、工程实现与实验/数据门槛；同步给出 theory_difficulty / engineering_difficulty / data_compute_difficulty（均为 1-5 整数）与预计周期 estimated_cycle（如 "2-4周"、"1-2个月"、"3-6个月"）。
4. 严格区分证据层次，每个方向必须分别列出：
   - established_evidence（【已有证据】：直接来自输入已解析论文/笔记的事实）
   - reasonable_inference（【合理推测】：基于原理与公式的合理推演）
   - unverified_assumptions（【待验证假设】：需通过最小诊断或查重验证的前提）

只输出单个 JSON 对象，结构如下：
{
  "overview_summary": "一句话概括本次已解析文献的核心共性瓶颈与方向布局",
  "directions": [
    {
      "title": "方向标题（具体且有辨识度）",
      "research_question": "一句话科学问题",
      "challenged_assumption": "挑战的旧假设（标明源自哪篇论文的什么前提）",
      "new_mechanism": "核心新机制（具体数学/算法改动，非简单换模型）",
      "expected_contribution": "可验证的理论或工程实际贡献",
      "strongest_baseline": "最强可比基线（含已读论文与强对比方法）",
      "minimum_pilot": "低成本最小诊断实验方案",
      "continue_signal": "继续信号（量化达标现象）",
      "falsifier": "放弃/证伪信号（出现何种负结果即转向）",
      "source_papers": ["引用的已解析论文标题"],
      "novelty_score": 8,
      "novelty_level": "高",
      "novelty_rationale": "在最接近工作下的新颖性拆解（含可能重合点与剩余新增价值）",
      "difficulty_score": 6,
      "difficulty_level": "中",
      "theory_difficulty": 4,
      "engineering_difficulty": 3,
      "data_compute_difficulty": 2,
      "estimated_cycle": "1-2个月",
      "main_risks": "主要技术卡点与失败风险",
      "feasibility_summary": "思路合理性判断",
      "recommendation_tier": "强烈推荐（高性价比）",
      "established_evidence": ["来自原文的具体事实"],
      "reasonable_inference": ["基于原理的推演"],
      "unverified_assumptions": ["尚待实验或查重验证的前提"]
    }
  ]
}"#;

impl Engine {
    pub(crate) async fn propose_directions(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let archive = self.store.export_snapshot(&task.project_id)?;
        let requested_ids: BTreeSet<String> = task.input["document_ids"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let requested_count = task.input["count"]
            .as_u64()
            .unwrap_or(4)
            .clamp(3, 6);
        let focus = task.input["focus"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        let mut canonical_docs: Vec<&Record> = archive
            .records
            .iter()
            .filter(|r| {
                r.kind == "canonical_document"
                    && r.applicability == Applicability::Current
                    && (requested_ids.is_empty() || requested_ids.contains(&r.id))
            })
            .collect();
        canonical_docs.reverse();
        canonical_docs.truncate(8);

        let limitations: Vec<Value> = archive
            .records
            .iter()
            .filter(|r| {
                r.kind == "research_limitation"
                    && r.applicability == Applicability::Current
                    && r.body.get("deleted").and_then(Value::as_bool) != Some(true)
            })
            .rev()
            .take(10)
            .map(|r| {
                json!({
                    "ref": reference(r),
                    "title": r.title,
                    "bottleneck": r.body.get("bottleneck").or_else(|| r.body.get("summary")),
                    "affected_methods": r.body.get("affected_methods"),
                })
            })
            .collect();

        let prior_works: Vec<Value> = archive
            .records
            .iter()
            .filter(|r| {
                r.kind == "prior_work"
                    && r.applicability == Applicability::Current
                    && r.body.get("deleted").and_then(Value::as_bool) != Some(true)
            })
            .rev()
            .take(12)
            .map(|r| {
                json!({
                    "ref": reference(r),
                    "title": r.title,
                    "year": r.body.get("year"),
                    "journal": r.body.get("journal"),
                    "matrix": r.body.get("matrix"),
                })
            })
            .collect();

        let reading_notes: Vec<Value> = archive
            .records
            .iter()
            .filter(|r| {
                r.kind == "reading_note"
                    && r.applicability == Applicability::Current
                    && r.body.get("deleted").and_then(Value::as_bool) != Some(true)
            })
            .rev()
            .take(10)
            .map(|r| {
                json!({
                    "ref": reference(r),
                    "title": r.title,
                    "note": r.body.get("note").or_else(|| r.body.get("text")),
                    "quote": r.body.get("quote"),
                })
            })
            .collect();

        if canonical_docs.is_empty() && prior_works.is_empty() && reading_notes.is_empty() {
            bail!("项目里还没有已解析全文或文献记录，请先用 OXR 解析 PDF 或导入 Markdown 全文");
        }

        // Budget per parsed document so total prompt stays crisp & comfortably inside model limits.
        let per_doc_chars = if canonical_docs.is_empty() {
            0
        } else {
            (18_000 / canonical_docs.len()).clamp(2_200, 5_500)
        };
        let doc_digests: Vec<Value> = canonical_docs
            .iter()
            .map(|doc| build_canonical_digest(doc, per_doc_chars))
            .collect();
        let doc_refs: Vec<ObjectRef> = canonical_docs.iter().map(|d| reference(d)).collect();

        let existing_titles: Vec<&str> = archive
            .records
            .iter()
            .filter(|r| r.kind == "candidate_idea" && r.applicability == Applicability::Current)
            .map(|r| r.title.as_str())
            .take(20)
            .collect();

        let prompt_instructions = match &focus {
            Some(f) => format!(
                "{DIRECTIONS_INSTRUCTIONS}\n\n本次目标生成 {requested_count} 个研究方向；用户额外聚焦要求：{f}。"
            ),
            None => format!(
                "{DIRECTIONS_INSTRUCTIONS}\n\n本次目标生成 {requested_count} 个差异明显的研究方向供用户参考和选择。"
            ),
        };

        let input = json!({
            "project": {
                "title": archive.project.title,
                "brief": archive.project.brief,
            },
            "parsed_papers": doc_digests,
            "prior_work_matrix": prior_works,
            "reading_notes": reading_notes,
            "recorded_limitations": limitations,
            "existing_direction_titles_to_avoid_duplicating": existing_titles,
        });

        let reply: ScienceReply<DirectionProposalOutput> = self
            .science_json_checked(
                task,
                attempt,
                Some("proposer"),
                &prompt_instructions,
                input,
                &BTreeSet::new(),
                usage,
                |out: &DirectionProposalOutput| {
                    if out.directions.len() < 2 {
                        bail!("至少需要给出 2 个差异化的具体研究方向");
                    }
                    for dir in &out.directions {
                        if dir.title.trim().is_empty() || dir.new_mechanism.trim().is_empty() {
                            bail!("每个研究方向必须包含非空的 title 与 new_mechanism");
                        }
                    }
                    Ok(())
                },
            )
            .await?;

        let batch_id = new_id();
        let mut records = Vec::new();
        for dir in reply.value.directions {
            let novelty = dir.novelty_score.clamp(1, 10);
            let difficulty = dir.difficulty_score.clamp(1, 10);
            let theory_d = dir.theory_difficulty.clamp(1, 5);
            let eng_d = dir.engineering_difficulty.clamp(1, 5);
            let data_d = dir.data_compute_difficulty.clamp(1, 5);
            let novelty_level = normalize_novelty_level(novelty, &dir.novelty_level);
            let difficulty_level = normalize_difficulty_level(difficulty, &dir.difficulty_level);
            let tier = normalize_tier(novelty, difficulty, &dir.recommendation_tier);

            let mut refs = doc_refs.clone();
            refs.push(reply.trace.clone());

            let title = dir.title.trim().to_owned();
            let body = json!({
                "status": "draft",
                "novelty_status": "assessed_from_parsed_papers",
                "generated_by": "post_parse_directions",
                "batch_id": batch_id,
                "batch_summary": reply.value.overview_summary,
                "model": reply.identity,
                "idea": {
                    "title": title,
                    "research_question": dir.research_question.trim(),
                    "challenged_assumption": dir.challenged_assumption.trim(),
                    "new_mechanism": dir.new_mechanism.trim(),
                    "expected_contribution": dir.expected_contribution.trim(),
                    "strongest_baseline": dir.strongest_baseline.trim(),
                    "minimum_pilot": dir.minimum_pilot.trim(),
                    "continue_signal": dir.continue_signal.trim(),
                    "falsifier": dir.falsifier.trim(),
                    "source_papers": dir.source_papers,
                },
                "assessment": {
                    "novelty_score": novelty,
                    "novelty_level": novelty_level,
                    "novelty_rationale": dir.novelty_rationale.trim(),
                    "difficulty_score": difficulty,
                    "difficulty_level": difficulty_level,
                    "difficulty_breakdown": {
                        "theory_difficulty": theory_d,
                        "engineering_difficulty": eng_d,
                        "data_compute_difficulty": data_d,
                        "estimated_cycle": dir.estimated_cycle.trim(),
                        "main_risks": dir.main_risks.trim(),
                    },
                    "feasibility_summary": dir.feasibility_summary.trim(),
                    "recommendation_tier": tier,
                    "evidence_basis": {
                        "established_evidence": dir.established_evidence,
                        "reasonable_inference": dir.reasonable_inference,
                        "unverified_assumptions": dir.unverified_assumptions,
                    }
                }
            });

            records.push(self.science_record(
                task,
                attempt,
                "candidate_idea",
                &title,
                body,
                EvidenceKind::Hypothesis,
                refs,
            )?);
        }

        let count = records.len();
        self.store.complete_task(
            &task.id,
            &attempt.id,
            json!({
                "batch_id": batch_id,
                "count": count,
                "overview_summary": reply.value.overview_summary,
                "source_documents": doc_refs.len(),
            }),
            records,
            vec![],
            None,
            usage.clone(),
        )?;
        let _ = self.updates.send(json!({
            "type": "directions_proposed",
            "project_id": task.project_id,
            "count": count,
        }));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_digest_extracts_headings_formulas_and_conclusion_limits() {
        let filler = "Detailed derivation of classical filter banks. ".repeat(200);
        let markdown = format!(
            "# Variational Mode Decomposition\n\nAbstract: Concurrent adaptive mode extraction.\n\n# I. Introduction\n\n{filler}\n\n# V. Conclusion and Limitations\n\nVMD requires knowing the mode count K beforehand and degrades under impulsive non-Gaussian noise.\n\n# References\n\n[1] Huang 1998.\n"
        );
        let rec = Record {
            id: "doc-1".into(),
            project_id: "p1".into(),
            run_id: Some("r1".into()),
            branch_id: None,
            revision: 1,
            research_revision: 1,
            kind: "canonical_document".into(),
            title: "VMD · Markdown 全文".into(),
            body: json!({
                "model": "local_markdown",
                "markdown": markdown,
                "blocks": [
                    {"id": "p1-b1", "page": 1, "kind": "equation", "text": "$$ u_k(t) = A_k(t) \\cos(\\phi_k(t)) $$"},
                    {"id": "p1-b2", "page": 1, "kind": "table", "text": "| Method | SNR |\n|---|---|\n| VMD | 21 dB |"}
                ],
                "quality": {"headings": 4, "formulas": 1, "tables": 1}
            }),
            evidence_kind: EvidenceKind::Literature,
            applicability: Applicability::Current,
            source_refs: vec![],
            attempt_id: None,
            created_at: now(),
        };
        let digest = build_canonical_digest(&rec, 2_400);
        assert_eq!(digest["formula_samples"].as_array().unwrap().len(), 1);
        assert_eq!(digest["table_samples"].as_array().unwrap().len(), 1);
        let disc = digest["conclusion_and_limitations_excerpt"]
            .as_str()
            .unwrap();
        assert!(disc.contains("requires knowing the mode count K"));
        assert!(!disc.contains("Huang 1998"));
    }

    #[test]
    fn normalizers_derive_consistent_chinese_labels_and_tiers() {
        assert_eq!(normalize_novelty_level(9, ""), "高");
        assert_eq!(normalize_novelty_level(6, ""), "中高");
        assert_eq!(normalize_difficulty_level(9, ""), "极高");
        assert_eq!(normalize_difficulty_level(3, ""), "低");
        assert_eq!(normalize_tier(8, 5, ""), "强烈推荐（高性价比）");
        assert_eq!(normalize_tier(9, 8, ""), "高创新冲刺");
        assert_eq!(normalize_tier(5, 4, ""), "稳妥保底");
    }
}
