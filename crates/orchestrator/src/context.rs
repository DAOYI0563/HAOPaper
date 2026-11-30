use crate::budget::estimate_text;
use haopaper_domain::{Applicability, Project, ProjectSnapshot, Record, ResearchRun, ResearchTask};
use serde_json::{Map, Value, json};
use std::cmp::Reverse;

pub(crate) struct CompactedContext {
    pub value: Value,
    pub omitted: usize,
    pub digested: usize,
    pub estimated_tokens: usize,
}

/// Build the project material sent to the chat model.
///
/// The full record history is unbounded. Keep the material that is most useful
/// for the current research state and preserve every source/evidence reference
/// of the records that survive; long prose and arrays are truncated only after
/// the record itself has been selected. Records that cannot fit receive a small
/// structured digest so the model still knows what exists and can ask for it.
pub(crate) fn compact_snapshot(
    snapshot: &ProjectSnapshot,
    token_budget: usize,
) -> CompactedContext {
    let token_budget = token_budget.max(512);
    let digest_budget = (token_budget / 6).max(64);
    let record_budget = token_budget.saturating_sub(digest_budget);
    let mut context = json!({
        "project": project_context(&snapshot.project),
        "run": run_context(&snapshot.run),
        "tasks": snapshot.tasks.iter().map(task_context).collect::<Vec<_>>(),
        "records": [],
    });
    let base_tokens = estimate_value(&context);
    let mut used = base_tokens.saturating_add(64);
    let current_revision = snapshot.run.research_revision;

    let mut candidates = snapshot
        .records
        .iter()
        .enumerate()
        .filter(|(_, record)| {
            record.body.get("deleted").and_then(Value::as_bool) != Some(true)
        })
        .collect::<Vec<_>>();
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
    let mut digests = Vec::new();
    let mut digest_used = 0usize;
    let mut omitted = 0usize;
    let mut digested = 0usize;
    for (_, record) in candidates {
        let compacted = compact_record(record);
        let tokens = estimate_value(&compacted).saturating_add(16);
        if used.saturating_add(tokens) <= record_budget {
            used = used.saturating_add(tokens);
            records.push(compacted);
            continue;
        }
        let digest = compact_digest(record);
        let tokens = estimate_value(&digest).saturating_add(16);
        if digests.len() < 24 && digest_used.saturating_add(tokens) <= digest_budget {
            digest_used = digest_used.saturating_add(tokens);
            digests.push(digest);
            digested += 1;
        } else {
            omitted += 1;
        }
    }
    context["records"] = Value::Array(records);
    if !digests.is_empty() {
        context["context_digest"] = Value::Array(digests);
    }
    if omitted > 0 || digested > 0 {
        context["context_compaction"] = compaction_note(omitted, digested, token_budget);
    }

    // The per-record estimate is not the serialized array size. Trim digests
    // first (they are summaries of lower-priority records), then the full
    // records from the lowest-priority tail.
    while estimate_value(&context) > token_budget {
        let removed_digest = context
            .get_mut("context_digest")
            .and_then(Value::as_array_mut)
            .and_then(|items| items.pop())
            .is_some();
        if removed_digest {
            digested = digested.saturating_sub(1);
            omitted += 1;
            if context["context_digest"]
                .as_array()
                .is_some_and(Vec::is_empty)
            {
                if let Some(object) = context.as_object_mut() {
                    object.remove("context_digest");
                }
            }
            continue;
        }
        let Some(records) = context["records"].as_array_mut() else {
            break;
        };
        if records.pop().is_none() {
            break;
        }
        omitted += 1;
    }

    let estimated_tokens = estimate_value(&context);
    if omitted > 0 || digested > 0 {
        context["context_compaction"] = compaction_note(omitted, digested, token_budget);
        if let Some(note) = context.get_mut("context_compaction") {
            note["estimated_tokens"] = json!(estimated_tokens);
        }
    } else if let Some(object) = context.as_object_mut() {
        object.remove("context_compaction");
    }
    CompactedContext {
        value: context,
        omitted,
        digested,
        estimated_tokens,
    }
}

/// Query-aware retrieval over the entire history. Selected records and their local
/// reference closure are complete; an oversized bundle is omitted rather than
/// silently truncating the passage that answers the question. `token_budget` is
/// the caller's remaining allocation (not the model's total context limit).
pub(crate) fn retrieve_snapshot(
    snapshot: &ProjectSnapshot,
    query: &str,
    token_budget: usize,
) -> CompactedContext {
    use std::collections::{BTreeMap, BTreeSet};
    let terms = query_terms(query);
    let index = snapshot
        .records
        .iter()
        .enumerate()
        .map(|(i, record)| ((record.id.clone(), record.revision), i))
        .collect::<BTreeMap<_, _>>();
    let mut ranked = snapshot
        .records
        .iter()
        .enumerate()
        .filter(|(_, record)| {
            record.body.get("deleted").and_then(Value::as_bool) != Some(true)
        })
        .map(|(i, record)| {
            let text = format!(
                "{} {} {} {}",
                record.id, record.title, record.kind, record.body
            )
            .to_lowercase();
            let score = terms
                .iter()
                .filter(|term| text.contains(term.as_str()))
                .count();
            (i, score)
        })
        .collect::<Vec<_>>();
    ranked.sort_by_key(|(i, score)| {
        let record = &snapshot.records[*i];
        (
            Reverse(*score),
            record.research_revision != snapshot.run.research_revision,
            record.applicability != Applicability::Current,
            record_rank(&record.kind),
            Reverse(record.created_at.clone()),
            *i,
        )
    });
    let mut context = json!({
        "project": project_context(&snapshot.project),
        "run": run_context(&snapshot.run),
        "tasks": snapshot.tasks.iter().map(task_context).collect::<Vec<_>>(),
        "records": [],
        "context_retrieval": {
            "total_records": snapshot.records.len(), "selected_records": 0,
            "omitted_records": snapshot.records.len(), "oversized_bundles": 0,
            "token_budget": token_budget, "complete_records": true,
            "unresolved_refs": [],
            "policy": "query relevance, then current state; complete records and transitive local references; omitted records remain in local history"
        }
    });
    // State can itself exceed the allocation. Drop bulky state before sacrificing
    // the queried historical evidence, while making the omission explicit.
    for key in ["tasks", "project", "run"] {
        if estimate_value(&context) <= token_budget / 2 {
            break;
        }
        context.as_object_mut().unwrap().remove(key);
        context["context_retrieval"]["state_omitted"] = json!(true);
    }
    let mut selected = BTreeSet::new();
    let mut oversized = 0usize;
    for (root, _) in ranked {
        if selected.contains(&root) {
            continue;
        }
        let mut bundle = BTreeSet::new();
        let mut pending = vec![root];
        let mut unresolved = BTreeSet::new();
        while let Some(i) = pending.pop() {
            if !bundle.insert(i) {
                continue;
            }
            let record = &snapshot.records[i];
            let mut refs = record
                .source_refs
                .iter()
                .map(|r| (r.id.clone(), r.revision))
                .collect::<Vec<_>>();
            collect_record_refs(&record.body, &mut refs);
            for reference in refs {
                if let Some(i) = index.get(&reference) {
                    pending.push(*i);
                } else {
                    unresolved.insert(reference);
                }
            }
        }
        let mut candidate = context.clone();
        let mut next = selected.clone();
        next.extend(bundle);
        candidate["records"] = json!(
            next.iter()
                .map(|i| full_record(&snapshot.records[*i]))
                .collect::<Vec<_>>()
        );
        candidate["context_retrieval"]["selected_records"] = json!(next.len());
        candidate["context_retrieval"]["omitted_records"] =
            json!(snapshot.records.len() - next.len());
        // Merge unresolved stable references, including references to artifacts or
        // external objects not present in the record index.
        let mut missing = context["context_retrieval"]["unresolved_refs"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        for (id, revision) in unresolved {
            let reference = json!({"id": id, "revision": revision});
            if !missing.contains(&reference) {
                missing.push(reference);
            }
        }
        candidate["context_retrieval"]["unresolved_refs"] = json!(missing);
        // Reserve enough digits for the final oversized counter.
        candidate["context_retrieval"]["oversized_bundles"] = json!(snapshot.records.len());
        if estimate_value(&candidate) <= token_budget {
            selected = next;
            context = candidate;
        } else {
            oversized += 1;
        }
    }
    context["context_retrieval"]["oversized_bundles"] = json!(oversized);
    let omitted = snapshot.records.len() - selected.len();
    // Even zero/tiny budgets are honored. Metadata cannot fit in those budgets;
    // Rust-side omission counters still expose the loss to the caller.
    if estimate_value(&context) > token_budget {
        context = json!({"omitted_records": snapshot.records.len()});
    }
    if estimate_value(&context) > token_budget {
        context = json!(0);
    }
    let estimated_tokens = if token_budget == 0 {
        0
    } else {
        estimate_value(&context)
    };
    let actual_omitted = if context.get("records").is_some() {
        omitted
    } else {
        snapshot.records.len()
    };
    CompactedContext {
        value: context,
        omitted: actual_omitted,
        digested: 0,
        estimated_tokens,
    }
}

fn full_record(record: &Record) -> Value {
    let mut value = compact_record(record);
    value["body"] = record.body.clone();
    value
}

fn collect_record_refs(value: &Value, refs: &mut Vec<(String, u32)>) {
    match value {
        Value::Object(object) => {
            if let (Some(id), Some(revision)) = (
                object.get("id").and_then(Value::as_str),
                object.get("revision").and_then(Value::as_u64),
            ) {
                if let Ok(revision) = u32::try_from(revision) {
                    refs.push((id.into(), revision));
                }
            }
            for value in object.values() {
                collect_record_refs(value, refs);
            }
        }
        Value::Array(values) => {
            for value in values {
                collect_record_refs(value, refs);
            }
        }
        _ => {}
    }
}

fn query_terms(query: &str) -> Vec<String> {
    let lower = query.to_lowercase();
    let mut terms = lower
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .filter(|term| term.chars().count() > 1)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    // CJK queries have no spaces: overlapping pairs allow matching a phrase
    // embedded in a longer natural-language question.
    let chars = lower.chars().collect::<Vec<_>>();
    for pair in chars.windows(2) {
        if pair.iter().all(|c| ('\u{3400}'..='\u{9fff}').contains(c)) {
            terms.push(pair.iter().collect());
        }
    }
    terms.sort();
    terms.dedup();
    terms
}

fn compaction_note(omitted: usize, digested: usize, token_budget: usize) -> Value {
    json!({
        "omitted_records": omitted,
        "digested_records": digested,
        "token_budget": token_budget,
        "policy": "优先保留当前修订、阶段门、理论/辩论/仿真结论与证据引用；完整记录之后是结构化摘要，最后才省略。长文本、深层对象和长数组已截断。所有被省略或摘要的记录仍保存在本地项目中。"
    })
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
        "candidate_idea"
        | "research_limitation"
        | "reading_note"
        | "annotation"
        | "idea_selection"
        | "idea_debate"
        | "novelty_review" => 2,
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

fn compact_digest(record: &Record) -> Value {
    json!({
        "ref": {"id": record.id, "revision": record.revision},
        "kind": record.kind,
        "title": record.title,
        "research_revision": record.research_revision,
        "evidence_kind": record.evidence_kind,
        "applicability": record.applicability,
        "source_refs": record.source_refs,
        "digest": compact_value_with(&record.body, 0, 320, 3, 3),
    })
}

fn compact_value_with(
    value: &Value,
    depth: usize,
    max_string: usize,
    max_array: usize,
    max_depth: usize,
) -> Value {
    if depth > max_depth {
        return Value::String("[嵌套内容已省略]".into());
    }
    match value {
        Value::String(text) => {
            if text.chars().count() > max_string {
                Value::String(format!(
                    "{}…",
                    text.chars().take(max_string).collect::<String>()
                ))
            } else {
                Value::String(text.clone())
            }
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .take(max_array)
                .map(|item| compact_value_with(item, depth + 1, max_string, max_array, max_depth))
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
                    compacted.insert(
                        key.clone(),
                        compact_value_with(value, depth + 1, max_string, max_array, max_depth),
                    );
                }
            }
            Value::Object(compacted)
        }
        other => other.clone(),
    }
}

fn compact_value(value: &Value, depth: usize) -> Value {
    compact_value_with(value, depth, 1_600, 8, 5)
}

pub(crate) fn policy_budget(limit: usize, content: &str) -> Option<usize> {
    let value: Value = serde_json::from_str(content).ok()?;
    if let Some(budget) = value.get("budget_tokens").and_then(Value::as_u64) {
        let budget = usize::try_from(budget).ok()?;
        if (1_024..=limit).contains(&budget) {
            return Some(budget);
        }
    }
    if let Some(ratio) = value.get("ratio").and_then(Value::as_f64) {
        if (0.05..=0.8).contains(&ratio) {
            let budget = ((limit as f64) * ratio) as usize;
            if budget >= 1_024 && budget <= limit {
                return Some(budget);
            }
        }
    }
    None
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
            branches: vec![],
            pivot_decisions: vec![],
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
            branch_id: None,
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
    fn retrieval_finds_old_record_and_expands_complete_reference() {
        let source = record(
            "source_paper",
            1,
            "2020-01-01",
            json!({"full_text": "evidence".repeat(400)}),
        );
        let mut old = record(
            "old_derivation",
            1,
            "2020-01-02",
            json!({
                "proof": format!("{} needle_boundary_condition", "x".repeat(8_000)),
                "work_ref": {"id": source.id, "revision": source.revision}
            }),
        );
        old.applicability = Applicability::Superseded;
        let current = record("stage_gate", 2, "2026-01-01", json!({"status": "current"}));
        let original = old.body.clone();
        let result = retrieve_snapshot(
            &snapshot(vec![current, old, source]),
            "needle_boundary_condition",
            8_000,
        );
        let records = result.value["records"].as_array().unwrap();
        let found = records
            .iter()
            .find(|r| r["kind"] == "old_derivation")
            .unwrap();
        assert_eq!(found["body"], original);
        assert!(records.iter().any(|r| r["kind"] == "source_paper"));
        assert_eq!(found["ref"]["revision"], 1);
        assert_eq!(result.estimated_tokens, estimate_value(&result.value));
        assert!(result.estimated_tokens <= 8_000);
    }

    #[test]
    fn retrieval_omits_oversized_bundle_without_partial_prose() {
        let huge = record(
            "old_proof",
            1,
            "2020",
            json!({"proof": "queryterm ".repeat(10_000)}),
        );
        let result = retrieve_snapshot(&snapshot(vec![huge]), "queryterm", 600);
        assert!(result.value["records"].as_array().unwrap().is_empty());
        assert_eq!(result.value["context_retrieval"]["omitted_records"], 1);
        assert_eq!(result.value["context_retrieval"]["oversized_bundles"], 1);
        assert!(estimate_value(&result.value) <= 600);
        for budget in [0, 1, 2, 10, 40, 100] {
            let result = retrieve_snapshot(&snapshot(vec![]), "", budget);
            assert!(result.estimated_tokens <= budget);
        }
    }

    #[test]
    fn retrieval_prefers_queried_old_record_under_competition() {
        let old = record(
            "prior_work",
            1,
            "2020",
            json!({"text": "archivedlemma".repeat(50)}),
        );
        let current = record(
            "stage_gate",
            2,
            "2026",
            json!({"text": "unrelated ".repeat(100)}),
        );
        let result = retrieve_snapshot(&snapshot(vec![current, old]), "archivedlemma", 800);
        let records = result.value["records"].as_array().unwrap();
        assert!(records.iter().any(|r| r["kind"] == "prior_work"));
        assert!(result.estimated_tokens <= 800);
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
        assert!(compacted.omitted + compacted.digested > 0);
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
    fn context_policy_accepts_budget_or_ratio() {
        assert_eq!(
            super::policy_budget(10_000, r#"{"budget_tokens":6000}"#),
            Some(6000)
        );
        assert_eq!(super::policy_budget(10_000, r#"{"ratio":0.5}"#), Some(5000));
        assert_eq!(super::policy_budget(10_000, r#"{"ratio":2}"#), None);
        assert_eq!(super::policy_budget(10_000, "not json"), None);
    }

    #[test]
    fn local_owner_identifiers_are_not_sent_to_the_model() {
        let compacted = compact_snapshot(&snapshot(vec![]), 10_000);
        assert!(compacted.value["run"].get("owner_id").is_none());
        assert!(compacted.value["project"].get("active_run_id").is_none());
        assert!(compacted.value["project"].get("id").is_none());
    }

    #[test]
    fn digest_is_compact_and_reference_preserving() {
        let old = record(
            "prior_work",
            2,
            "2026-01-01T00:00:00Z",
            json!({"summary": "x".repeat(5_000)}),
        );
        let digest = compact_digest(&old);
        assert_eq!(digest["source_refs"][0]["id"], "prior_work-source");
        assert!(
            digest["digest"]["summary"]
                .as_str()
                .unwrap()
                .chars()
                .count()
                <= 321
        );
        assert!(estimate_value(&digest) < estimate_value(&compact_record(&old)));
    }

    #[test]
    fn many_records_produce_digests_within_budget() {
        let records = (0..30)
            .map(|index| {
                record(
                    "prior_work",
                    2,
                    &format!("2026-01-{index:02}T00:00:00Z"),
                    json!({"summary": "x".repeat(80)}),
                )
            })
            .collect::<Vec<_>>();
        let compacted = compact_snapshot(&snapshot(records), 1_200);
        assert!(
            compacted.digested > 0,
            "digested={} omitted={} value={}",
            compacted.digested,
            compacted.omitted,
            compacted.value
        );
        assert!(
            !compacted.value["context_digest"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert!(compacted.estimated_tokens <= 1_200);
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
