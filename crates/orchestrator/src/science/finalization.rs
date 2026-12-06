use super::*;
use serde::Deserialize;
use std::{path::PathBuf, sync::Arc};

impl Engine {
    pub(super) async fn final_validation_stage(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let run = self.store.run(&task.run_id)?;
        let no_direction = if task.branch_id.is_none() {
            run.outcome.as_deref() == Some("no_viable_direction")
        } else {
            let ideas = self.store.stage_records_for_branch(
                &task.project_id,
                "candidate_idea",
                task.research_revision,
                task.branch_id.as_deref(),
            )?;
            let reviews = self.store.stage_records_for_branch(
                &task.project_id,
                "novelty_review",
                task.research_revision,
                task.branch_id.as_deref(),
            )?;
            let debates = self.store.stage_records_for_branch(
                &task.project_id,
                "debate",
                task.research_revision,
                task.branch_id.as_deref(),
            )?;
            let unverified = unverified_candidates(&self.store.stage_records_for_branch(
                &task.project_id,
                "idea_exploration",
                task.research_revision,
                task.branch_id.as_deref(),
            )?);
            !ideas.is_empty()
                && ideas.iter().all(|idea| {
                    candidate_has_negative_evidence(idea, &reviews, &debates)
                        || unverified.contains(&reference(idea))
                })
        };
        let archive = self.store.export_snapshot(&task.project_id)?;
        if archive
            .tasks
            .iter()
            .any(|t| t.id != task.id && t.kind != "chat" && t.status.is_in_flight())
        {
            bail!("仍有外部执行状态未核实，不能关闭运行");
        }
        if no_direction {
            let ideas = self.store.stage_records_for_branch(
                &task.project_id,
                "candidate_idea",
                task.research_revision,
                task.branch_id.as_deref(),
            )?;
            let reviews = self.store.stage_records_for_branch(
                &task.project_id,
                "novelty_review",
                task.research_revision,
                task.branch_id.as_deref(),
            )?;
            let debates = self.store.stage_records_for_branch(
                &task.project_id,
                "debate",
                task.research_revision,
                task.branch_id.as_deref(),
            )?;
            let explorations = self.store.stage_records_for_branch(
                &task.project_id,
                "idea_exploration",
                task.research_revision,
                task.branch_id.as_deref(),
            )?;
            let unverified = unverified_candidates(&explorations);
            if ideas.is_empty() {
                bail!("没有已核查候选，不能将系统空输出记为无可行方向");
            }
            let mut unverified_count = 0;
            for idea in &ideas {
                if candidate_has_negative_evidence(idea, &reviews, &debates) {
                    continue;
                }
                if unverified.contains(&reference(idea)) {
                    // Explicitly recorded as outside the bounded verification
                    // scope: an honest unknown, not negative evidence.
                    unverified_count += 1;
                    continue;
                }
                bail!("仍有未核查或证据不足的候选，不能按全部否定收尾");
            }
            let mut refs = reviews
                .iter()
                .chain(&debates)
                .map(reference)
                .collect::<Vec<_>>();
            refs.extend(
                explorations
                    .iter()
                    .filter(|r| r.body["scope"] == "literature_verification")
                    .map(reference),
            );
            let record=self.science_record(task,attempt,"final_validation","无可行方向的证据收尾",json!({"outcome":"no_viable_direction","summary":"本轮未找到可行方向","candidate_count":ideas.len(),"unverified_count":unverified_count,"unexecuted_stages":"理论、仿真和硬件按实际记录，不标记为通过","evidence_refs":refs,"research_goal_achieved":false}),EvidenceKind::Inference,refs)?;
            let gate = vec![reference(&record)];
            return self.finish_science_stage(
                task,
                attempt,
                vec![record],
                Stage::ResearchPackage,
                "核对所有候选的实际否定依据，仅导出已取得的成果",
                gate,
                "program + prior scientific reviews",
                usage,
            );
        }
        #[derive(Deserialize, Serialize)]
        struct FinalReview {
            conditions: Vec<CompletionCondition>,
            remaining_proof_obligations: Vec<String>,
            baseline_gaps: Vec<String>,
            limitations: Vec<String>,
            summary: String,
            complete: bool,
            evidence_refs: Vec<ObjectRef>,
            next_stage: Stage,
        }
        #[derive(Deserialize, Serialize)]
        struct CompletionCondition {
            condition: String,
            satisfied: bool,
            evidence_refs: Vec<ObjectRef>,
            reason: String,
        }
        let context = self.stage_one(task, "research_context")?;
        let plan: ResearchContext = serde_json::from_value(context.body.clone())?;
        let theory = self.stage_one(task, "theory_package")?;
        let generator = theory.body["generator_model"]
            .as_str()
            .context("理论缺少生成模型身份")?;
        let reply:ScienceReply<FinalReview>=self.science_json(task,attempt,Some("reviewer"),
            "逐项审查 ResearchPlan 的原始完成条件。每个条件必须恰好有一项记录，condition 原样保留。不得缩小范围、删关键 baseline、换指标、将数值吻合称作证明。理论中的 proved 标签需要独立审查；关键对比未复现时对应条件不可满足。未闭合证明本身不阻止导出，但若理论包包含 proof_disclosure，最终 summary 必须原样保留该披露（例如“理论：部分证明（仿真检验中）”），并把未完成证明义务列入 remaining_proof_obligations，不得把未闭合证明写成已证明。输出 {\"conditions\":[{\"condition\":字符串,\"satisfied\":bool,\"evidence_refs\":[{id,revision}],\"reason\":字符串}],\"remaining_proof_obligations\":[字符串],\"baseline_gaps\":[字符串],\"limitations\":[字符串],\"summary\":中文摘要,\"complete\":bool,\"evidence_refs\":[{id,revision}],\"next_stage\":\"THEORY_FORMULATION|EXPERIMENT_DESIGN|SIMULATION_IMPLEMENTATION\"}。未满足时具体说明下一步，不能因运行时间或调用次数收尾。",
            self.science_context(task,&["research_context","theory_package","theory_review","experiment_claim_map","simulation_result","simulation_review","baseline_implementation"] )?,&BTreeSet::from([generator.into()]),usage).await?;
        let wanted = plan
            .plan
            .completion_conditions
            .iter()
            .collect::<BTreeSet<_>>();
        let got = reply
            .value
            .conditions
            .iter()
            .map(|c| &c.condition)
            .collect::<BTreeSet<_>>();
        if wanted != got || reply.value.conditions.len() != wanted.len() {
            bail!("最终复核未逐项覆盖原计划完成条件");
        }
        for c in &reply.value.conditions {
            if c.satisfied && c.evidence_refs.is_empty() {
                bail!("完成条件缺少相应证据");
            }
        }
        let mut refs = self.validate_model_refs(task, &reply.value)?;
        refs.push(reply.trace);
        let completed = reply.value.complete
            && reply.value.conditions.iter().all(|c| c.satisfied)
            && reply.value.baseline_gaps.is_empty();
        let next = reply.value.next_stage;
        let reason = reply.value.summary.clone();
        let record = self.science_record(
            task,
            attempt,
            "final_validation",
            "研究计划完成条件复核",
            reply.value,
            EvidenceKind::Inference,
            refs,
        )?;
        let mut record = record;
        if let Some(status) = theory.body["proof_disclosure"]["summary"].as_str() {
            record.body["theory_status"] = json!(status);
        }
        self.store.insert_record(&record)?;
        if !completed {
            if ![
                Stage::TheoryFormulation,
                Stage::ExperimentDesign,
                Stage::SimulationImplementation,
            ]
            .contains(&next)
            {
                bail!("最终复核给出不支持的修订阶段");
            }
            let mut reuse = BTreeSet::from(
                [
                    "research_context",
                    "document_set",
                    "document_review",
                    "evidence_claim",
                    "evidence_chunk",
                    "research_landscape",
                    "problem_map",
                    "research_limitation",
                    "candidate_idea",
                    "idea_search",
                    "prior_work",
                    "search_trace",
                    "novelty_review",
                    "debate",
                    "selected_topic",
                ]
                .map(Into::into),
            );
            if next != Stage::TheoryFormulation {
                reuse.extend(["theory_package", "theory_review"].map(Into::into));
            }
            if next == Stage::SimulationImplementation {
                reuse.extend(["experiment_claim_map", "simulation_plan"].map(Into::into));
            }
            self.store.revise_route(
                task,
                attempt,
                next,
                &reason,
                &[reference(&record)],
                &reuse,
                usage.clone(),
            )?;
            return Ok(());
        }
        if task.branch_id.is_none() {
            self.store
                .set_outcome(&task.run_id, "research_completed", &reason)?;
        }
        self.finish_science_stage(
            task,
            attempt,
            vec![],
            Stage::ResearchPackage,
            "声明范围的完成条件已逐项关联证据，局限与未证明事项按实际状态保留",
            vec![reference(&record)],
            &reply.identity,
            usage,
        )
    }

    pub(super) async fn export_project(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
        automatic: bool,
    ) -> Result<()> {
        let assets = self
            .reading_assets
            .lock()
            .map_err(|_| anyhow::anyhow!("阅读资源状态异常"))?
            .clone()
            .context("缺少离线阅读资源")?;
        let store = Arc::clone(&self.store);
        let project_id = task.project_id.clone();
        let mut archive =
            tokio::task::spawn_blocking(move || store.export_snapshot(&project_id)).await??;
        // Exclude the currently executing export task/attempt itself from the frozen snapshot;
        // every other in-flight or unknown task/attempt still triggers integrity failure.
        archive.tasks.retain(|t| t.id != task.id);
        archive.attempts.retain(|a| a.id != attempt.id);
        let destination = task.input["destination"]
            .as_str()
            .map(PathBuf::from)
            .unwrap_or(
                self.store
                    .project_directory(&task.project_id)?
                    .join("runs")
                    .join(&task.run_id)
                    .join("reports")
                    .join(&archive.snapshot_id),
            );
        let root = self.store.root.clone();
        let expected_revision = task.research_revision;
        if archive.run.research_revision != expected_revision {
            bail!("导出任务对应的修订已经改变，请重新创建快照");
        }
        let export_target = format!("revision-{}", task.research_revision);
        if self
            .store
            .approved_pivot(&task.project_id, "export_complete", Some(&export_target))?
            .is_none()
        {
            let request = format!("export-confirm-{}", task.research_revision);
            self.store.request_pivot(
                &request,
                &task.project_id,
                "export_complete",
                Some(export_target),
                "导出前需要人类确认研究范围、完整性与已知限制",
            )?;
            bail!(
                "导出需要人类确认：已创建 export_complete 决策，请打开「成果」页并点击「导出正式资料包」确认（或在专业模式「研究分支」中批准）"
            );
        }
        let integrity = haopaper_integrity::audit(&archive);
        let integrity_record = self.science_record(
            task,
            attempt,
            "integrity_report",
            "科研完整性审计",
            serde_json::to_value(&integrity)?,
            EvidenceKind::Inference,
            vec![],
        )?;
        self.store.insert_record(&integrity_record)?;
        self.store.note_event(
            &task.project_id,
            "integrity_completed",
            &integrity_record.id,
            &json!({
                "passed": integrity.passed,
                "critical": integrity.counts.get("critical").copied().unwrap_or(0),
                "major": integrity.counts.get("major").copied().unwrap_or(0),
            }),
        )?;
        if !integrity.passed {
            let critical = integrity.counts.get("critical").copied().unwrap_or(0);
            let messages = integrity
                .findings
                .iter()
                .filter(|finding| finding.severity == haopaper_domain::Severity::Critical)
                .take(3)
                .map(|finding| finding.message.as_str())
                .collect::<Vec<_>>()
                .join("；");
            return Err(anyhow::Error::new(AppError::new(
                "integrity_failed",
                format!(
                    "完整性审计未通过（{critical} 个 Critical）：{messages}；完整报告已保存为 integrity_report"
                ),
            )));
        }
        let artifact_directory = destination.with_file_name(format!(
            "{}-artifact",
            destination
                .file_name()
                .map(|name| name.to_string_lossy())
                .unwrap_or_default()
        ));
        let artifact_archive = archive.clone();
        let artifact_destination = artifact_directory.clone();
        let artifact_manifest = tokio::task::spawn_blocking(move || {
            haopaper_artifact::export(&artifact_archive, &artifact_destination)
        })
        .await??;
        let artifact_validation = haopaper_artifact::validate(&artifact_directory)?;
        if !artifact_validation.passed {
            return Err(anyhow::Error::new(AppError::new(
                "artifact_invalid",
                format!(
                    "Artifact 校验未通过：{}",
                    artifact_validation
                        .findings
                        .iter()
                        .map(|finding| format!("{}: {}", finding.path, finding.message))
                        .collect::<Vec<_>>()
                        .join("；")
                ),
            )));
        }
        let artifact_record = self.science_record(
            task,
            attempt,
            "research_artifact",
            "机器可读科研 Artifact",
            json!({
                "directory": artifact_directory,
                "manifest": artifact_manifest,
                "validation": artifact_validation,
            }),
            EvidenceKind::Inference,
            vec![],
        )?;
        self.store.insert_record(&artifact_record)?;
        let theory_status = archive
            .records
            .iter()
            .filter(|record| {
                record.kind == "theory_package"
                    && record.applicability == Applicability::Current
            })
            .max_by(|a, b| a.created_at.cmp(&b.created_at))
            .and_then(|record| record.body["proof_disclosure"]["summary"].as_str())
            .unwrap_or("理论：已独立审查，无未闭合证明披露")
            .to_string();
        let evidence_path = destination.join("data/evidence.jsonl");
        let result = tokio::task::spawn_blocking(move || {
            haopaper_report::export(&archive, &root, &destination, &assets)
        })
        .await??;
        if !evidence_path.is_file() {
            return Err(anyhow::Error::new(AppError::new(
                "package_gap",
                "导出缺少机器可读证据文件 data/evidence.jsonl",
            )));
        }
        let mut package_body = serde_json::to_value(&result)?;
        package_body["theory_status"] = json!(theory_status);
        package_body["artifact_directory"] = json!(artifact_directory);
        let record = self.science_record(
            task,
            attempt,
            "research_package",
            "离线科研资料包",
            package_body,
            EvidenceKind::Inference,
            vec![reference(&artifact_record)],
        )?;
        if automatic {
            if !result.missing_artifacts.is_empty() {
                self.store.insert_record(&record)?;
                bail!("导出包含缺失材料，已保留阶段成果但不能把完整资料包标为完成");
            }
            let gate = vec![reference(&record), reference(&artifact_record)];
            self.finish_science_stage(
                task,
                attempt,
                vec![record],
                Stage::Closed,
                "离线 HTML、Markdown 与原始材料已从同一冻结版本发布",
                gate,
                "export file and reference checks",
                usage,
            )
        } else {
            self.store.complete_task(
                &task.id,
                &attempt.id,
                json!({"directory":result.directory,"artifact_directory":artifact_directory}),
                vec![record],
                vec![],
                None,
                usage.clone(),
            )
        }
    }
}

/// Candidates deliberately left outside the bounded verification scope are
/// recorded as `not_verified`; they are an honest unknown, not negative evidence.
fn unverified_candidates(explorations: &[Record]) -> BTreeSet<ObjectRef> {
    explorations
        .iter()
        .filter(|record| record.body["scope"] == "literature_verification")
        .flat_map(|record| {
            record.body["not_verified"]
                .as_array()
                .into_iter()
                .flatten()
        })
        .filter_map(|item| serde_json::from_value::<ObjectRef>(item["ref"].clone()).ok())
        .collect()
}

/// Negative evidence keeps the checks used at closeout: a rejection needs a
/// non-empty evidence list, and a debate must be a valid formal session.
fn candidate_has_negative_evidence(idea: &Record, reviews: &[Record], debates: &[Record]) -> bool {
    let rejected = reviews.iter().any(|r| {
        r.body["idea_ref"] == json!(reference(idea))
            && r.body["status"] == "rejected"
            && !r.body["rejection_evidence"]
                .as_array()
                .is_none_or(Vec::is_empty)
    });
    let debated = debates
        .iter()
        .filter(|r| r.body["idea_ref"] == json!(reference(idea)))
        .any(|r| {
            serde_json::from_value::<DebateSession>(r.body.clone()).is_ok_and(|d| {
                d.validate().is_ok()
                    && matches!(
                        d.judgment.verdict,
                        DebateVerdict::Reject | DebateVerdict::OverlapFound
                    )
            })
        });
    rejected || debated
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(kind: &str, body: serde_json::Value) -> Record {
        Record {
            id: new_id(),
            project_id: "p".into(),
            run_id: None,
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
            created_at: now(),
        }
    }

    #[test]
    fn deferred_candidates_are_unverified_not_negative_evidence() {
        let idea = record("candidate_idea", json!({}));
        let deferred = record("candidate_idea", json!({}));
        let rejected = record(
            "novelty_review",
            json!({"idea_ref":reference(&idea),"status":"rejected","rejection_evidence":[{"id":"work","revision":1}]}),
        );
        let unsupported = record(
            "novelty_review",
            json!({"idea_ref":reference(&deferred),"status":"rejected","rejection_evidence":[]}),
        );
        let exploration = record(
            "idea_exploration",
            json!({"scope":"literature_verification","not_verified":[{"ref":reference(&deferred),"title":"deferred"}]}),
        );
        let unrelated = record(
            "idea_exploration",
            json!({"scope":"other","not_verified":[{"ref":reference(&idea),"title":"other"}]}),
        );
        let unverified = unverified_candidates(&[exploration, unrelated]);

        assert!(candidate_has_negative_evidence(
            &idea,
            std::slice::from_ref(&rejected),
            &[]
        ));
        // A rejection without evidence is not enough, and a candidate left out
        // of the verification scope is an honest unknown, not a rejection.
        assert!(!candidate_has_negative_evidence(
            &deferred,
            std::slice::from_ref(&unsupported),
            &[]
        ));
        assert!(unverified.contains(&reference(&deferred)));
        assert!(!unverified.contains(&reference(&idea)));
    }
}
