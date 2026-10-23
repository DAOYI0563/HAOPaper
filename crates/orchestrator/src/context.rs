use crate::budget::estimate_text;
use haopaper_domain::{Applicability, Project, ProjectSnapshot, Record, ResearchRun, ResearchTask};
use serde_json::{Map, Value, json};
use std::cmp::Reverse;

pub(crate) struct CompactedContext {
    pub value: Value,
    pub omitted: usize,
    pub estimated_tokens: usize,
}

/// Build the project material sent to the chat model.
///
/// The full record history is unbounded. Keep the material that is most useful
/// for the current research state and preserve every source/evidence reference
/// of the records that survive; long prose and arrays are truncated only after
/// the record itself has been selected.
pub(crate) fn compact_snapshot(
    snapshot: &ProjectSnapshot,
    token_budget: usize,
) -> CompactedContext {
    let token_budget = token_budget.max(512);
    let mut context = json!({
        "project": project_context(&snapshot.project),
        "run": run_context(&snapshot.run),
        "tasks": snapshot.tasks.iter().map(task_context).collect::<Vec<_>>(),
        "records": [],
    });
    let base_tokens = estimate_value(&context);
    let mut used = base_tokens.saturating_add(64);
    let current_revision = snapshot.run.research_revision;

    let mut candidates = snapshot.records.iter().enumerate().collect::<Vec<_>>();
    candidates.sort_by_key(|(index, record)| {
        (
            u8::from(record.research_revision != current_revision),
            u8::from(record.applicability != Applicability::Current),
            record_rank(&record.kind),
            Reverse(record.created_at.clone()),
            Reverse(*index),
        )
    });

    let mut records = Vec::new();
    let mut omitted = 0usize;
    for (_, record) in candidates {
        let compacted = compact_record(record);
        let tokens = estimate_value(&compacted).saturating_add(16);
        if used.saturating_add(tokens) <= token_budget {
            used = used.saturating_add(tokens);
            records.push(compacted);
        } else {
            omitted += 1;
        }
    }
    context["records"] = Value::Array(records);
    if omitted > 0 {
        context["context_compaction"] = json!({
            "omitted_records": omitted,
            "token_budget": token_budget,
            "estimated_tokens": used,
            "policy": "优先保留当前修订、阶段门、理论/辩论/仿真结论与证据引用；长文本、深层对象和长数组已截断。被省略的记录仍保存在本地项目中。"
        });
    }

    // The per-record estimate is not the serialized array size. Trim from the
    // lowest-priority tail if the final document still exceeds the budget.
    while estimate_value(&context) > token_budget {
        let Some(records) = context["records"].as_array_mut() else {
            break;
        };
        if records.pop().is_none() {
            break;
        }
        omitted += 1;
        let estimated = estimate_value(&context);
        if let Some(note) = context.get_mut("context_compaction") {
            note["omitted_records"] = json!(omitted);
            note["estimated_tokens"] = json!(estimated);
        }
    }

    let estimated_tokens = estimate_value(&context);
    if omitted > 0 && context.get("context_compaction").is_none() {
        context["context_compaction"] = json!({
            "omitted_records": omitted,
            "token_budget": token_budget,
            "estimated_tokens": estimated_tokens,
            "policy": "超出预算的记录未放入本次对话上下文；完整记录仍保存在本地项目中。"
        });
    }
    if let Some(note) = context.get_mut("context_compaction") {
        note["estimated_tokens"] = json!(estimated_tokens);
    }
    CompactedContext {
        value: context,
        omitted,
        estimated_tokens,
    }
}

fn project_context(project: &Project) -> Value {
    json!({
        "title": project.title,
        "brief": project.brief,
        "revision": project.revision,
    })
}

fn run_context(run: &ResearchRun) -> Value {
    json!({
        "research_revision": run.research_revision,
        "stage": run.stage,
        "status": run.status,
        "reason": run.reason,
        "outcome": run.outcome,
        "iteration_count": run.iteration_count,
    })
}

fn task_context(task: &ResearchTask) -> Value {
    json!({
        "stage": task.stage,
        "kind": task.kind,
        "status": task.status,
        "reason": task.reason,
        "research_revision": task.research_revision,
    })
}

fn record_rank(kind: &str) -> u8 {
    match kind {
        "stage_gate" => 0,
        "theory_package" | "simulation_review" => 1,
        "research_package" => 2,
        "candidate_idea" | "idea_selection" | "idea_debate" | "novelty_review" => 2,
        "experiment_claim_map" | "simulation_plan" | "simulation_code" | "simulation_result" => 3,
        "research_landscape" | "problem_map" => 4,
        "prior_work" | "source_paper" | "evidence_claim" => 5,
        "model_trace" | "search_trace" | "document_review" => 8,
        _ => 6,
    }
}

/// Keep the most recent part of a long chat message. The current user message
/// is never passed through this function.
pub(crate) fn compact_history_text(text: &str) -> String {
    const MAX_CHARS: usize = 6_000;
    if text.chars().count() <= MAX_CHARS {
        return text.to_owned();
    }
    format!(
        "{}…（历史消息过长，后续内容已省略）",
        text.chars().take(MAX_CHARS).collect::<String>()
    )
}

fn compact_record(record: &Record) -> Value {
    json!({
        "ref": {"id": record.id, "revision": record.revision},
        "kind": record.kind,
        "title": record.title,
        "research_revision": record.research_revision,
        "evidence_kind": record.evidence_kind,
        "applicability": record.applicability,
        "source_refs": record.source_refs,
        "body": compact_value(&record.body, 0),
        "created_at": record.created_at,
    })
}

fn compact_value(value: &Value, depth: usize) -> Value {
    const MAX_STRING: usize = 1_600;
    const MAX_ARRAY: usize = 8;
    const MAX_DEPTH: usize = 5;
    if depth > MAX_DEPTH {
        return Value::String("[嵌套内容已省略]".into());
    }
    match value {
        Value::String(text) => {
            if text.chars().count() > MAX_STRING {
                Value::String(format!(
                    "{}…",
                    text.chars().take(MAX_STRING).collect::<String>()
                ))
            } else {
                Value::String(text.clone())
            }
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .take(MAX_ARRAY)
                .map(|item| compact_value(item, depth + 1))
                .collect(),
        ),
        Value::Object(object) => {
            let mut compacted = Map::new();
            for (key, value) in object {
                if key == "raw" {
                    continue;
                }
                // References must stay complete so the model cannot invent a
                // version or cite a record that was never selected.
                if matches!(
                    key.as_str(),
                    "source_refs"
                        | "evidence_refs"
                        | "work_ref"
                        | "theory_ref"
                        | "idea_ref"
                        | "experiment_ref"
                        | "claim_refs"
                ) {
                    compacted.insert(key.clone(), value.clone());
                } else {
                    compacted.insert(key.clone(), compact_value(value, depth + 1));
                }
            }
            Value::Object(compacted)
        }
        other => other.clone(),
    }
}

fn estimate_value(value: &Value) -> usize {
    serde_json::to_string(value)
        .map(|text| estimate_text(&text))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use haopaper_domain::{EvidenceKind, ObjectRef, Project, ResearchRun, RunStatus, Stage, Usage};
    use serde_json::json;

    fn snapshot(records: Vec<Record>) -> ProjectSnapshot {
        ProjectSnapshot {
            project: Project {
                id: "project".into(),
                title: "测试项目".into(),
                brief: "研究一个可验证的问题。".into(),
                revision: 1,
                created_at: "2026-01-01T00:00:00Z".into(),
                updated_at: "2026-01-01T00:00:00Z".into(),
                archived: false,
                active_run_id: "run".into(),
            },
            run: ResearchRun {
                id: "run".into(),
                project_id: "project".into(),
                research_revision: 2,
                stage: Stage::TheoryFormulation,
                status: RunStatus::Paused,
                reason: None,
                outcome: None,
                iteration_count: 1,
                created_at: "2026-01-01T00:00:00Z".into(),
                updated_at: "2026-01-01T00:00:00Z".into(),
                owner_id: "owner".into(),
                owner_generation: 1,
                handed_off: false,
                recovery_pending: false,
                usage: Usage::default(),
            },
            stage_progress: vec![],
            tasks: vec![],
            records,
            artifacts: vec![],
            messages: vec![],
            record_counts: Default::default(),
            last_event: 0,
        }
    }

    fn record(kind: &str, revision: u32, created_at: &str, body: Value) -> Record {
        Record {
            id: format!("{kind}-{revision}"),
            project_id: "project".into(),
            run_id: Some("run".into()),
            revision: 1,
            research_revision: revision,
            kind: kind.into(),
            title: kind.into(),
            body,
            evidence_kind: EvidenceKind::Inference,
            applicability: Applicability::Current,
            source_refs: vec![ObjectRef {
                id: format!("{kind}-source"),
                revision: 1,
            }],
            attempt_id: None,
            created_at: created_at.into(),
        }
    }

    #[test]
    fn keeps_references_and_prefers_current_theory() {
        let old = record(
            "prior_work",
            1,
            "2026-01-01T00:00:00Z",
            json!({"summary": "x".repeat(20_000)}),
        );
        let theory = record(
            "theory_package",
            2,
            "2026-01-02T00:00:00Z",
            json!({"claims": [{"id": "c1", "proof_status": "proof_pending"}]}),
        );
        let gate = record(
            "stage_gate",
            2,
            "2026-01-03T00:00:00Z",
            json!({"passed": true}),
        );
        let compacted = compact_snapshot(&snapshot(vec![old, theory, gate]), 800);
        let records = compacted.value["records"].as_array().unwrap();
        assert!(compacted.omitted > 0);
        assert!(
            records
                .iter()
                .any(|record| record["kind"] == "theory_package")
        );
        let theory = records
            .iter()
            .find(|record| record["kind"] == "theory_package")
            .unwrap();
        assert_eq!(theory["source_refs"][0]["id"], "theory_package-source");
        assert!(
            compacted.value["context_compaction"]["omitted_records"]
                .as_u64()
                .unwrap()
                > 0
        );
        assert!(compacted.estimated_tokens <= 800);
    }

    #[test]
    fn large_budget_keeps_every_record() {
        let snapshot = snapshot(vec![
            record(
                "prior_work",
                1,
                "2026-01-01T00:00:00Z",
                json!({"summary": "a"}),
            ),
            record(
                "theory_package",
                2,
                "2026-01-02T00:00:00Z",
                json!({"claims": []}),
            ),
        ]);
        let compacted = compact_snapshot(&snapshot, 100_000);
        assert_eq!(compacted.omitted, 0);
        assert_eq!(compacted.value["records"].as_array().unwrap().len(), 2);
        assert!(compacted.value.get("context_compaction").is_none());
    }

    #[test]
    fn local_owner_identifiers_are_not_sent_to_the_model() {
        let compacted = compact_snapshot(&snapshot(vec![]), 10_000);
        assert!(compacted.value["run"].get("owner_id").is_none());
        assert!(compacted.value["project"].get("active_run_id").is_none());
        assert!(compacted.value["project"].get("id").is_none());
    }

    #[test]
    fn long_history_messages_are_bounded() {
        let text = compact_history_text(&"x".repeat(10_000));
        assert!(text.chars().count() <= 6_100);
        assert!(text.ends_with("后续内容已省略）"));
        assert_eq!(compact_history_text("short"), "short");
    }

    #[test]
    fn long_strings_and_arrays_are_bounded() {
        let value = compact_value(
            &json!({"summary": "x".repeat(10_000), "items": (0..20).collect::<Vec<_>>()}),
            0,
        );
        assert!(value["summary"].as_str().unwrap().chars().count() <= 1_601);
        assert_eq!(value["items"].as_array().unwrap().len(), 8);
    }
}
