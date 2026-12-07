use super::*;

impl Engine {
    pub(super) async fn revision_impact(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let archive = self.store.export_snapshot(&task.project_id)?;
        let revision = archive
            .revisions
            .iter()
            .find(|r| r.number == task.research_revision)
            .context("修订记录缺失")?;
        let previous = archive
            .revisions
            .iter()
            .find(|r| r.number == revision.previous)
            .context("原研究条件缺失")?;
        let new_sources = self
            .store
            .source_pdfs(&task.project_id)?
            .into_iter()
            .filter(|a| a.research_revision == task.research_revision)
            .collect::<Vec<_>>();
        let documents = self
            .store
            .latest_records(&task.project_id, "canonical_document")?;
        let mut children = vec![];
        for source in &new_sources {
            if !documents.iter().any(|d| d.body["source_pdf"] == source.id) {
                let settings = self.store.settings()?;
                let (config, _, _) = self.resolve_oxr_service(&settings, None)?;
                children.push(self.science_child(
                    task,
                    "parse_paper",
                    Stage::PaperIngestion,
                    json!({
                        "artifact_id": source.id,
                        "model": "oxr",
                        "language": "auto",
                        "service_config": config
                    }),
                ));
            }
        }
        if !children.is_empty() {
            self.store
                .defer_to_children(&task.id, &attempt.id, children, usage.clone())?;
            return Ok(());
        }
        let mut latest = BTreeMap::<String, Record>::new();
        for r in archive.records.into_iter().filter(|r| {
            r.branch_id == task.branch_id
                && r.research_revision < task.research_revision
                && !matches!(
                    r.kind.as_str(),
                    "model_trace"
                        | "model_request"
                        | "reference_map"
                        | "output_repair"
                        | "stage_gate"
                        | "research_package"
                )
        }) {
            if latest
                .get(&r.id)
                .is_none_or(|old| old.revision < r.revision)
            {
                latest.insert(r.id.clone(), r);
            }
        }
        let records = latest.values().collect::<Vec<_>>();
        if self.run_mode(task)? == RunMode::Fast && !task.input["new_papers"].is_null() {
            // Fast mode never re-verifies the whole record graph on a mid-run
            // import: existing results are reused as they are and the new
            // papers enter the searches that follow. Before any evidence claim
            // exists there is nothing to follow, so the new papers must re-enter
            // ingestion and rebuild the document set instead of being dropped.
            let stage = self.store.run(&task.run_id)?.stage;
            let rebuild_documents = !new_sources.is_empty()
                && self
                    .store
                    .latest_records(&task.project_id, "evidence_claim")?
                    .is_empty();
            let impact = RevisionImpact {
                decisions: records
                    .iter()
                    .map(|r| ImpactDecision {
                        record_ref: reference(r),
                        action: if rebuild_documents && r.kind == "document_set" {
                            "review".into()
                        } else {
                            "reuse".into()
                        },
                        reason: if rebuild_documents && r.kind == "document_set" {
                            "证据尚未提取，新增论文需要重建文献范围".into()
                        } else {
                            "快速模式沿用已有结果，新增论文只用于后续检索".into()
                        },
                    })
                    .collect(),
                restart_stage: if rebuild_documents {
                    Stage::PaperIngestion
                } else if Stage::SIMULATION[..18].contains(&stage) {
                    stage
                } else {
                    Stage::ResearchIteration
                },
                explanation: if rebuild_documents {
                    "快速模式：证据尚未提取，先重新解析新增论文并更新文献范围".into()
                } else {
                    "快速模式：追加论文未触发全量影响复核，沿用既有阶段成果".into()
                },
                new_material_relevance: "新增论文将在下一轮联网核查与新颖性审查中使用".into(),
                missing_information: vec![],
            };
            return self
                .store
                .apply_revision_impact(task, attempt, &impact, usage.clone());
        }
        // A revision can cover hundreds of records; one reply per batch keeps
        // each call small and a retry cheap instead of resending everything.
        let mut replies = Vec::new();
        for batch in records.chunks(MAX_IMPACT_RECORDS_PER_CALL) {
            let expected = batch.iter().map(|r| reference(r)).collect::<BTreeSet<_>>();
            let input = json!({"previous_user_brief":previous.brief,"current_user_brief":revision.brief,"change_reason":revision.reason,"changed_objects":revision.changed_objects,"records":batch.iter().map(|r|{let mut v=compact_record(r);v["dependencies"]=json!(r.source_refs);v}).collect::<Vec<_>>(),"new_sources":new_sources,"new_documents":documents.iter().filter(|d|new_sources.iter().any(|s|d.body["source_pdf"]==s.id)).map(|d|json!({"ref":reference(d),"markdown":d.body["markdown"],"quality":d.body["quality"]})).collect::<Vec<_>>()});
            let reply:ScienceReply<RevisionImpact>=self.science_json(task,attempt,Some("reviewer"),
                "分析用户新材料或研究条件变更对历史结果的影响。对输入列出的每个 records.ref 必须恰好给出一个决策：reuse（有具体理由可沿用）、review（需要复核）、recompute（必须重新计算或推导）。新增论文需要结合当前主张、假设和 baseline 判断相关性，不能因旧依赖图未引用新论文就说无影响。目标来自用户本次明确修改，不需要再次确认；旧结果执行事实不能改成失败。输出 {\"decisions\":[{\"record_ref\":{id,revision},\"action\":\"reuse|review|recompute\",\"reason\":字符串}],\"restart_stage\":有效阶段枚举,\"explanation\":字符串,\"new_material_relevance\":字符串,\"missing_information\":[字符串]}。restart_stage 必须是需要复核的最早受影响阶段；新文献尚未解析时从 PAPER_INGESTION 开始。无法确认关联时 review，不能过度复用。",
                input,&BTreeSet::new(),usage).await?;
            let mut chunk = reply.value;
            if !Stage::SIMULATION[..18].contains(&chunk.restart_stage) {
                bail!("修订不能直接跳到收尾或硬件阶段");
            }
            chunk.decisions = normalize_impact_decisions(chunk.decisions, &expected);
            replies.push(chunk);
        }
        let mut impact = if records.is_empty() {
            empty_impact(!new_sources.is_empty())
        } else {
            merge_impact(replies)?
        };
        if !new_sources.is_empty() {
            impact.restart_stage = Stage::PaperIngestion;
            for decision in &mut impact.decisions {
                if latest
                    .get(&decision.record_ref.id)
                    .is_some_and(|r| matches!(r.kind.as_str(), "document_set" | "research_context"))
                {
                    decision.action = "review".into();
                    decision.reason = "追加文献后更新文献范围与研究上下文".into();
                }
            }
        }
        let expected = latest.values().map(reference).collect::<BTreeSet<_>>();
        // 单次模型输出偶尔漏项或带重复/未知引用；缺失项按 review 保守处理，绝不沿用未评估结果。
        impact.decisions =
            normalize_impact_decisions(std::mem::take(&mut impact.decisions), &expected);
        if !Stage::SIMULATION[..18].contains(&impact.restart_stage) {
            bail!("修订不能直接跳到收尾或硬件阶段");
        }
        if previous.brief != revision.brief && impact.restart_stage != Stage::ProjectIntake {
            // Re-understand explicit goals/constraints first. Existing unaffected artifacts
            // are reused; downstream stages use the new context and fresh Gates.
            impact.restart_stage = Stage::ProjectIntake;
        }
        if previous.brief != revision.brief {
            for decision in &mut impact.decisions {
                if latest
                    .get(&decision.record_ref.id)
                    .is_some_and(|r| r.kind == "research_context")
                {
                    decision.action = "review".into();
                    decision.reason = "用户描述改变，重新理解目标与约束".into();
                }
            }
        }
        // Changing a dependency invalidates all transitive dependents, independent
        // of the order in which the model listed its decisions.
        loop {
            let changed = impact
                .decisions
                .iter()
                .filter(|d| d.action != "reuse")
                .map(|d| d.record_ref.clone())
                .collect::<BTreeSet<_>>();
            let mut propagated = false;
            for decision in &mut impact.decisions {
                let record = latest
                    .get(&decision.record_ref.id)
                    .context("影响分析引用错误对象")?;
                if decision.action == "reuse"
                    && record.source_refs.iter().any(|r| changed.contains(r))
                {
                    decision.action = "review".into();
                    decision.reason =
                        format!("依赖结果发生变化，需复核。原建议：{}", decision.reason);
                    propagated = true;
                }
            }
            if !propagated {
                break;
            }
        }
        self.store
            .apply_revision_impact(task, attempt, &impact, usage.clone())
    }
}

/// A revision whose previous version has no records has nothing to assess;
/// restart from intake (paper ingestion when new sources arrived) without a
/// model call, matching the pre-batching single-reply behavior.
fn empty_impact(new_sources: bool) -> RevisionImpact {
    RevisionImpact {
        decisions: vec![],
        restart_stage: if new_sources {
            Stage::PaperIngestion
        } else {
            Stage::ProjectIntake
        },
        explanation: "修订前没有历史结果需要评估；按当前研究条件重新开始".into(),
        new_material_relevance: String::new(),
        missing_information: vec![],
    }
}

/// Merges per-batch replies into one impact analysis. Decisions are already
/// normalized against each batch's expected records.
fn merge_impact(batches: Vec<RevisionImpact>) -> Result<RevisionImpact> {
    let mut decisions = Vec::new();
    let mut restart_stage = None;
    let mut explanation = vec![];
    let mut new_material_relevance = vec![];
    let mut missing_information = vec![];
    for batch in batches {
        restart_stage = Some(match restart_stage {
            Some(stage) => earliest_stage(stage, batch.restart_stage),
            None => batch.restart_stage,
        });
        decisions.extend(batch.decisions);
        if !batch.explanation.trim().is_empty() {
            explanation.push(batch.explanation);
        }
        if !batch.new_material_relevance.trim().is_empty() {
            new_material_relevance.push(batch.new_material_relevance);
        }
        missing_information.extend(batch.missing_information);
    }
    Ok(RevisionImpact {
        decisions,
        restart_stage: restart_stage.context("修订影响分析没有给出任何批次")?,
        explanation: explanation.join("\n"),
        new_material_relevance: new_material_relevance.join("\n"),
        missing_information,
    })
}

/// Merged batches restart from the earliest stage any of them requires, so a
/// later batch can never shrink the re-analysis scope.
fn earliest_stage(a: Stage, b: Stage) -> Stage {
    let position = |stage| {
        Stage::SIMULATION
            .iter()
            .position(|s| *s == stage)
            .unwrap_or(Stage::SIMULATION.len())
    };
    if position(a) <= position(b) { a } else { b }
}

/// Keeps one valid decision per expected record, drops references to records the
/// analysis was not asked about, and marks records the model omitted as `review`.
/// Duplicate decisions keep the most conservative action.
fn normalize_impact_decisions(
    decisions: Vec<ImpactDecision>,
    expected: &BTreeSet<ObjectRef>,
) -> Vec<ImpactDecision> {
    let mut positions: BTreeMap<ObjectRef, usize> = BTreeMap::new();
    let mut out: Vec<ImpactDecision> = Vec::with_capacity(expected.len());
    for mut decision in decisions {
        if !expected.contains(&decision.record_ref) {
            continue;
        }
        if !["reuse", "review", "recompute"].contains(&decision.action.as_str()) {
            decision.action = "review".into();
            decision.reason = format!(
                "模型返回了未知决策类型；按保守默认标记复核。原建议：{}",
                decision.reason
            );
        }
        if decision.reason.trim().is_empty() {
            decision.action = "review".into();
            decision.reason = "模型未给出理由；按保守默认标记复核".into();
        }
        if let Some(&index) = positions.get(&decision.record_ref) {
            if conservativeness(&decision.action) > conservativeness(&out[index].action) {
                out[index] = decision;
            }
        } else {
            positions.insert(decision.record_ref.clone(), out.len());
            out.push(decision);
        }
    }
    for reference in expected {
        if !positions.contains_key(reference) {
            out.push(ImpactDecision {
                record_ref: reference.clone(),
                action: "review".into(),
                reason: "模型未逐项返回该历史结果；按保守默认标记复核，不复用".into(),
            });
        }
    }
    out
}

/// Higher means it invalidates more prior work.
fn conservativeness(action: &str) -> u8 {
    match action {
        "recompute" => 2,
        "review" => 1,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(id: &str) -> ObjectRef {
        ObjectRef {
            id: id.into(),
            revision: 1,
        }
    }

    #[test]
    fn impact_batches_merge_conservatively() {
        let batch = |stage, id: &str, action: &str| RevisionImpact {
            decisions: vec![ImpactDecision {
                record_ref: r(id),
                action: action.into(),
                reason: "ok".into(),
            }],
            restart_stage: stage,
            explanation: id.into(),
            new_material_relevance: String::new(),
            missing_information: vec![id.into()],
        };
        let merged = merge_impact(vec![
            batch(Stage::NoveltyReview, "a", "reuse"),
            batch(Stage::PaperIngestion, "b", "review"),
            batch(Stage::IdeaGeneration, "c", "recompute"),
        ])
        .unwrap();
        // The earliest batch wins, so no batch can shrink the re-analysis scope.
        assert_eq!(merged.restart_stage, Stage::PaperIngestion);
        assert_eq!(merged.decisions.len(), 3);
        assert_eq!(merged.missing_information, ["a", "b", "c"]);
        assert!(merge_impact(vec![]).is_err());
    }

    #[test]
    fn impact_decisions_are_completed_conservatively() {
        let expected: BTreeSet<ObjectRef> = [r("a"), r("b"), r("c")].into_iter().collect();
        let decisions = vec![
            ImpactDecision {
                record_ref: r("a"),
                action: "reuse".into(),
                reason: "ok".into(),
            },
            ImpactDecision {
                record_ref: r("a"),
                action: "review".into(),
                reason: "duplicate".into(),
            },
            ImpactDecision {
                record_ref: r("x"),
                action: "reuse".into(),
                reason: "not part of this analysis".into(),
            },
            ImpactDecision {
                record_ref: r("b"),
                action: "unknown".into(),
                reason: "bad action".into(),
            },
        ];
        let out = normalize_impact_decisions(decisions, &expected);
        assert_eq!(out.len(), 3);
        assert!(out
            .iter()
            .any(|d| d.record_ref == r("a") && d.action == "review"));
        assert!(out
            .iter()
            .any(|d| d.record_ref == r("b") && d.action == "review"));
        assert!(out
            .iter()
            .any(|d| d.record_ref == r("c")
                && d.action == "review"
                && d.reason.contains("未逐项返回")));
        assert!(!out.iter().any(|d| d.record_ref == r("x")));
        assert_eq!(
            out.iter().map(|d| d.record_ref.clone()).collect::<BTreeSet<_>>(),
            expected
        );
        // Duplicate decisions keep the most conservative action in either order.
        let out = normalize_impact_decisions(
            vec![
                ImpactDecision {
                    record_ref: r("a"),
                    action: "recompute".into(),
                    reason: "first".into(),
                },
                ImpactDecision {
                    record_ref: r("a"),
                    action: "reuse".into(),
                    reason: "later".into(),
                },
            ],
            &expected,
        );
        assert_eq!(out[0].action, "recompute");
    }

    #[test]
    fn revision_without_history_restarts_without_a_model_reply() {
        let impact = empty_impact(false);
        assert!(impact.decisions.is_empty());
        assert_eq!(impact.restart_stage, Stage::ProjectIntake);
        assert!(!impact.explanation.trim().is_empty());
        assert_eq!(empty_impact(true).restart_stage, Stage::PaperIngestion);
    }

    #[tokio::test]
    async fn fast_mode_mid_run_import_reuses_without_model_call() {
        use haopaper_storage::{CredentialStore, Store};
        use std::sync::Arc;

        async fn run_import(
            mode: RunMode,
            next_stage: Stage,
            with_evidence: bool,
            with_document_set: bool,
        ) -> (tempfile::TempDir, Result<()>, Arc<Store>, String) {
            let dir = tempfile::tempdir().unwrap();
            let store_arc = Arc::new(Store::open(dir.path().join("workspace")).unwrap());
            let engine = Engine::new(
                Arc::clone(&store_arc),
                Arc::new(CredentialStore::new(dir.path().join("credentials")).unwrap()),
            )
            .unwrap();
            let project: Project = serde_json::from_value(
                store_arc
                    .create_project_with_mode(&new_id(), "追加论文测试", "测试快速模式复用", mode)
                    .unwrap(),
            )
            .unwrap();
            let evidence = Record {
                id: new_id(),
                project_id: project.id.clone(),
                run_id: Some(project.active_run_id.clone()),
                branch_id: None,
                revision: 1,
                research_revision: 1,
                kind: "evidence_claim".into(),
                title: "已有证据".into(),
                body: json!({"quote": "fact"}),
                evidence_kind: EvidenceKind::Literature,
                applicability: Applicability::Current,
                source_refs: vec![],
                attempt_id: None,
                created_at: now(),
            };
            if with_evidence {
                store_arc.insert_record(&evidence).unwrap();
            }
            let mut gate_ref = reference(&evidence);
            if with_document_set {
                let document_set = Record {
                    id: new_id(),
                    project_id: project.id.clone(),
                    run_id: Some(project.active_run_id.clone()),
                    branch_id: None,
                    revision: 1,
                    research_revision: 1,
                    kind: "document_set".into(),
                    title: "本轮文献与解析范围".into(),
                    body: json!({"documents": []}),
                    evidence_kind: EvidenceKind::Literature,
                    applicability: Applicability::Current,
                    source_refs: vec![],
                    attempt_id: None,
                    created_at: now(),
                };
                gate_ref = reference(&document_set);
                store_arc.insert_record(&document_set).unwrap();
            }
            store_arc
                .control_run(&new_id(), &project.id, RunControl::Resume)
                .unwrap();
            store_arc.admit_projects(1).unwrap();
            let run = store_arc.run(&project.active_run_id).unwrap();
            store_arc.ensure_stage_task(&run, json!({})).unwrap();
            let (t0, a0) = store_arc.claim_task().unwrap().unwrap();
            store_arc
                .complete_task(
                    &t0.id,
                    &a0.id,
                    json!({}),
                    vec![],
                    vec![GateCheck {
                        name: "setup".into(),
                        passed: true,
                        reason: "ok".into(),
                        evidence: vec![gate_ref],
                        reviewer: "test".into(),
                    }],
                    Some(next_stage),
                    Usage::default(),
                )
                .unwrap();
            let pdf = dir.path().join("extra.pdf");
            std::fs::write(&pdf, b"%PDF-1.4\nfixture").unwrap();
            store_arc
                .import_papers(&new_id(), &project.id, &[pdf.to_string_lossy().into()])
                .unwrap();
            let artifact = store_arc.source_pdfs(&project.id).unwrap().pop().unwrap();
            store_arc
                .insert_record(&Record {
                    id: new_id(),
                    project_id: project.id.clone(),
                    run_id: Some(project.active_run_id.clone()),
                    branch_id: None,
                    revision: 1,
                    research_revision: 2,
                    kind: "canonical_document".into(),
                    title: "已解析追加论文".into(),
                    body: json!({"source_pdf": artifact.id, "markdown": "# Extra", "quality": "ok"}),
                    evidence_kind: EvidenceKind::Literature,
                    applicability: Applicability::Current,
                    source_refs: vec![ObjectRef {
                        id: artifact.id,
                        revision: 1,
                    }],
                    attempt_id: None,
                    created_at: now(),
                })
                .unwrap();
            let (task, attempt) = store_arc.claim_task().unwrap().unwrap();
            assert_eq!(task.kind, "revision_impact");
            let mut usage = Usage::default();
            let outcome = engine.revision_impact(&task, &attempt, &mut usage).await;
            let pid = project.id.clone();
            (dir, outcome, store_arc, pid)
        }

        let (_dir, fast_res, fast_store, fast_pid) = run_import(
            RunMode::Fast,
            Stage::TheoryFormulation,
            true,
            false,
        )
        .await;
        assert!(fast_res.is_ok(), "快速模式追加论文应直接复用：{fast_res:?}");
        let reused = fast_store.stage_records(&fast_pid, "evidence_claim", 2).unwrap();
        assert_eq!(reused.len(), 1);
        assert!(reused[0].body.get("reuse_basis").is_some());
        let project = fast_store.project(&fast_pid).unwrap();
        assert_eq!(
            fast_store.run(&project.active_run_id).unwrap().stage,
            Stage::TheoryFormulation
        );

        // Before evidence is extracted, fast mode must re-enter ingestion so the
        // new paper lands in the document set instead of being dropped.
        let (_dir3, early_res, early_store, early_pid) =
            run_import(RunMode::Fast, Stage::EvidenceMapping, false, true).await;
        assert!(early_res.is_ok(), "证据未提取时快速模式应重建文献范围：{early_res:?}");
        let early_project = early_store.project(&early_pid).unwrap();
        assert_eq!(
            early_store.run(&early_project.active_run_id).unwrap().stage,
            Stage::PaperIngestion
        );
        assert!(
            early_store
                .stage_records(&early_pid, "document_set", 2)
                .unwrap()
                .iter()
                .all(|r| r.body.get("reuse_basis").is_none()),
            "空文献范围不能被沿用"
        );

        let (_dir2, full_res, _, _) = run_import(
            RunMode::Full,
            Stage::TheoryFormulation,
            true,
            false,
        )
        .await;
        assert!(
            full_res.is_err(),
            "完整模式必须调模型复核，无模型路由时应报错"
        );
    }
}
