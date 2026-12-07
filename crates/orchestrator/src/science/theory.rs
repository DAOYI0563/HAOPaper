use super::*;

fn pilot_topic(records: Vec<Record>, branch_id: &str, candidate: &ObjectRef) -> Result<Record> {
    records
        .into_iter()
        .find(|record| {
            record.branch_id.as_deref() == Some(branch_id)
                && record.applicability == Applicability::Current
                && record.body["selection_kind"] == "user_candidate_pilot"
                && record.body["primary"] == json!(candidate)
        })
        .context("候选试验缺少与冻结候选一致的选题记录")
}

/// Only offer explicitly inherited exploratory protocols; never expose validation results.
fn pilot_reference_protocol(record: &Record) -> Option<Value> {
    if record.kind != "simulation_result" || record.applicability != Applicability::Current {
        return None;
    }
    let manifest: SimulationManifest =
        serde_json::from_value(record.body["manifest"].clone()).ok()?;
    if manifest.purpose != "exploration" || manifest.validate().is_err() {
        return None;
    }
    let cells = manifest.shards.iter().filter(|shard| !["unit_tests", "smoke"].contains(&shard.experiment_id.as_str()))
        .map(|shard| json!({"experiment_id":shard.experiment_id,"seed":shard.seed,"parameters":shard.parameters,"baseline":shard.baseline}))
        .collect::<Vec<_>>();
    if cells.is_empty() {
        return None;
    }
    Some(
        json!({"result_ref":reference(record),"purpose":"exploration","metrics":manifest.metrics,"seeds":manifest.seeds,"cells":cells}),
    )
}

/// Theory-revision feedback for a branch. The main line reads run.reason, but a
/// branch revision never rewrites the shared run, so its latest review is used.
fn theory_revision_context(task: &ResearchTask, run_reason: Option<String>, reviews: &[Record]) -> Value {
    let Some(review) = reviews.last().filter(|_| task.branch_id.is_some()) else {
        return json!(run_reason);
    };
    json!({
        "review_ref": reference(review),
        "reviewer_issues": review.body["review"]["issues"],
        "required_changes": review.body["review"]["revision_instructions"],
        "scope_reminder": "保持在用户原始研究简报范围内：不得扩展用户明确目标、输出或限制，不能自行放宽用户约束。",
    })
}

#[derive(Debug, PartialEq, Eq)]
enum TheoryGate {
    Proceed,
    Revise,
    /// The revision budget is spent; go to exploratory simulation with the
    /// reviewed proof status instead of looping or stalling.
    ProceedAtLimit,
}

fn theory_gate(review: &TheoryReview, rounds_used: u32, max_rounds: u32) -> TheoryGate {
    let disproved = review
        .claim_reviews
        .iter()
        .any(|r| matches!(r.proof_status, ProofStatus::Disproved));
    let needs_revision = review.required_revision
        || !review.dimension_consistent
        || !review.notation_consistent
        || !review.assumptions_consistent
        || !review.executable
        || !review.exploratory_ready
        || disproved;
    if !needs_revision {
        TheoryGate::Proceed
    } else if !disproved && rounds_used >= max_rounds {
        // A falsified or counterexampled theory is never waved through.
        TheoryGate::ProceedAtLimit
    } else {
        TheoryGate::Revise
    }
}

impl Engine {
    fn theory_rounds_used(&self, task: &ResearchTask) -> Result<u32> {
        let packages = self.store.latest_records(&task.project_id, "theory_package")?;
        Ok(packages
            .iter()
            .filter(|record| {
                record.run_id.as_deref() == Some(task.run_id.as_str())
                    && record.branch_id.as_deref() == task.branch_id.as_deref()
            })
            .count()
            .saturating_sub(1) as u32)
    }

    fn theory_round_limit(&self, task: &ResearchTask) -> Result<u32> {
        let base = self.run_caps(task)?.theory_revision_rounds;
        Ok(if let Some(id) = task.branch_id.as_deref() {
            self.store
                .branch(&task.project_id, id)?
                .pilot
                .map(|pilot| pilot.max_revision_rounds)
                .unwrap_or(base)
        } else {
            base
        })
    }

    pub(super) async fn theory_stage(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let pilot = task
            .branch_id
            .as_deref()
            .map(|id| self.store.branch(&task.project_id, id))
            .transpose()?
            .and_then(|branch| branch.pilot);
        let selection = if let Some(pilot) = &pilot {
            let selection = pilot_topic(
                self.store.stage_records_for_branch(
                    &task.project_id,
                    "selected_topic",
                    task.research_revision,
                    task.branch_id.as_deref(),
                )?,
                task.branch_id.as_deref().context("候选试验缺少分支")?,
                &pilot.candidate_ref,
            )?;
            self.store
                .validate_evidence_usage(&task.project_id, &[reference(&selection)])?;
            selection
        } else {
            self.stage_one(task, "selected_topic")?
        };
        let primary: ObjectRef = serde_json::from_value(selection.body["primary"].clone())?;
        let idea = self.store.record(&task.project_id, &primary)?;
        let policy = self.policy_prompt("theory_prompt")?;
        let prompt = policy
            .as_ref()
            .map(|policy| policy.content.as_str())
            .unwrap_or(include_str!("../../../../resources/prompts/theory.txt"));
        let run_reason = self.store.run(&task.run_id)?.reason;
        let reviews = if task.branch_id.is_some() {
            self.store.stage_records_for_branch(
                &task.project_id,
                "theory_review",
                task.research_revision,
                task.branch_id.as_deref(),
            )?
        } else {
            vec![]
        };
        let revision_reason = theory_revision_context(task, run_reason, &reviews);
        let reply:ScienceReply<TheoryPackage>=self.science_json(task,attempt,None,prompt,
            json!({"context":self.science_context(task,&["research_context","research_landscape"] )?,"selected":compact_record(&selection),"idea":compact_record(&idea),"revision_reason":revision_reason,"novelty_reviews":self.store.stage_records_for_branch(&task.project_id, "novelty_review", task.research_revision, task.branch_id.as_deref())?.iter().filter(|r|r.body["idea_ref"]==json!(primary)).map(compact_record).collect::<Vec<_>>()}),&BTreeSet::new(),usage).await?;
        let mut package = reply.value;
        package.validate()?;
        if package.idea_ref != primary {
            bail!("理论包没有绑定主选题的实际版本");
        }
        let generator_status = package
            .claims
            .iter()
            .map(|c| json!({"claim_id":c.id,"proposed_status":c.proof_status}))
            .collect::<Vec<_>>();
        for claim in &mut package.claims {
            if matches!(claim.proof_status, ProofStatus::Proved) {
                claim.proof_status = ProofStatus::ProofPending;
                claim
                    .proof_obligations
                    .push("待独立理论审查者核对完整证明".into());
            }
        }
        let mut refs = self.validate_model_refs(task, &package)?;
        refs.extend([reference(&selection), reply.trace.clone()]);
        let files = self.write_theory_files(task, attempt, &package)?;
        refs.extend(files.values().cloned());
        let mut body = serde_json::to_value(&package)?;
        body["generator_model"] = json!(reply.identity);
        body["policy_id"] = json!(policy.as_ref().map(|policy| policy.id.clone()));
        body["proposed_proof_statuses"] = json!(generator_status);
        body["files"] = json!(files);
        body["review_state"] = json!("unreviewed");
        let record = self.science_record(
            task,
            attempt,
            "theory_package",
            "理论模型与推导初稿",
            body,
            EvidenceKind::Theoretical,
            refs,
        )?;
        let gate = vec![reference(&record)];
        self.finish_science_stage(
            task,
            attempt,
            vec![record],
            Stage::TheoryVerification,
            "理论包包含变量、假设、推导、算法及待证明事项，证明完成状态等待独立审查",
            gate,
            &reply.identity,
            usage,
        )
    }

    pub(super) async fn theory_review_stage(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let theory = self.stage_one(task, "theory_package")?;
        let package: TheoryPackage = serde_json::from_value(theory.body.clone())?;
        package.validate()?;
        let generator = theory.body["generator_model"]
            .as_str()
            .context("理论初稿缺少实际生成模型身份")?;
        let reply:ScienceReply<TheoryReview>=self.science_json(task,attempt,Some("reviewer"),
            "独立审查理论包。逐步核对维度、符号、假设、变形、极限/边界、反例与证明。判定当前可执行模型是否足以进行探索性仿真；证明未闭合本身不阻止探索。数值支持不能改成数学证明。没有形式化工具时说明是模型审查，不生成机器验证证书。输出 {\"conforms_to_user_scope\":bool,\"dimension_consistent\":bool,\"notation_consistent\":bool,\"assumptions_consistent\":bool,\"executable\":bool,\"exploratory_ready\":bool,\"claim_reviews\":[{\"claim_id\":字符串,\"proof_status\":\"proof_pending|partially_proved|proved|disproved|not_applicable\",\"explanation\":字符串,\"missing_steps\":[字符串]}],\"issues\":[字符串],\"required_revision\":bool,\"revision_instructions\":[字符串]}。每个 claim 恰好审查一次。proved 要求完整证明且 missing_steps 为空。用户明确约束有冲突时 conforms_to_user_scope=false，不能自行放宽。",
            json!({"user_brief":self.store.brief_at_revision(&task.project_id,task.research_revision)?,"context":self.science_context(task,&["research_context"] )?,"theory":compact_record(&theory)}),&BTreeSet::from([generator.to_owned()]),usage).await?;
        let mut seen = BTreeSet::new();
        for review in &reply.value.claim_reviews {
            let claim = package
                .claims
                .iter()
                .find(|c| c.id == review.claim_id)
                .context("审查了不属于当前理论的主张")?;
            if !seen.insert(review.claim_id.clone()) {
                bail!("理论审查重复了同一主张");
            }
            if matches!(review.proof_status, ProofStatus::Proved)
                && (claim.proof.trim().is_empty() || !review.missing_steps.is_empty())
            {
                bail!("证明有缺口，不能接受 proved 标签");
            }
        }
        if seen.len() != package.claims.len() {
            bail!("理论审查没有覆盖全部主张");
        }
        let review=self.science_record(task,attempt,"theory_review","独立理论复核",json!({"theory_ref":reference(&theory),"review":reply.value,"reviewer_model":reply.identity,"method":"independent_model_and_schema_checks","machine_verified":false}),EvidenceKind::Inference,vec![reference(&theory),reply.trace.clone()])?;
        self.store.insert_record(&review)?;
        let rounds_used = self.theory_rounds_used(task)?;
        let max_rounds = self.theory_round_limit(task)?;
        let gate = theory_gate(&reply.value, rounds_used, max_rounds);
        let scope_declined = self.scope_declined(task)?;
        let scope_conflict = !reply.value.conforms_to_user_scope && !scope_declined;
        let at_limit = rounds_used >= max_rounds && gate != TheoryGate::Revise;
        if scope_conflict && !at_limit {
            let proposal=self.science_record(task,attempt,"scope_change_proposal","理论修订涉及用户边界",json!({"original_brief":self.store.brief_at_revision(&task.project_id,task.research_revision)?,"proposed_changes":reply.value.revision_instructions,"reason":reply.value.issues,"restart_stage":Stage::TheoryFormulation,"state":"awaiting_user_decision"}),EvidenceKind::Inference,vec![reference(&review)])?;
            self.store.insert_record(&proposal)?;
            bail!("理论修订需要改变用户明确目标或限制，已保存变更建议，等待用户决定");
        }
        if gate == TheoryGate::Revise {
            let reuse = BTreeSet::from(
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
            let reason = format!(
                "理论复核要求修订：{}；{}",
                reply.value.issues.join("；"),
                reply.value.revision_instructions.join("；")
            );
            self.store.revise_route(
                task,
                attempt,
                Stage::TheoryFormulation,
                &reason,
                &[reference(&review), reference(&theory)],
                &reuse,
                usage.clone(),
            )?;
            return Ok(());
        }
        let mut verified = package;
        for claim in &mut verified.claims {
            let review = reply
                .value
                .claim_reviews
                .iter()
                .find(|r| r.claim_id == claim.id)
                .unwrap();
            claim.proof_status = review.proof_status;
            claim.proof_obligations = review.missing_steps.clone();
            if matches!(
                claim.proof_status,
                ProofStatus::ProofPending | ProofStatus::PartiallyProved
            ) && claim.proof_obligations.is_empty()
            {
                claim.proof_obligations.push(review.explanation.clone());
            }
        }
        verified.validate()?;
        let files = self.write_theory_files(task, attempt, &verified)?;
        let mut updated = theory.clone();
        updated.revision += 1;
        updated.attempt_id = Some(attempt.id.clone());
        updated.created_at = now();
        updated.title = "经独立审查的理论与探索性仿真模型".into();
        updated.body = serde_json::to_value(&verified)?;
        updated.body["generator_model"] = json!(generator);
        updated.body["reviewer_model"] = json!(reply.identity);
        updated.body["review_state"] = json!("reviewed");
        updated.body["files"] = json!(files);
        updated.body["review_ref"] = json!(reference(&review));
        updated.body["machine_verified"] = json!(false);
        updated.source_refs = vec![reference(&theory), reference(&review)];
        updated.source_refs.extend(files.values().cloned());
        let pending = verified
            .claims
            .iter()
            .filter(|claim| {
                matches!(
                    claim.proof_status,
                    ProofStatus::ProofPending | ProofStatus::PartiallyProved
                )
            })
            .map(|claim| {
                json!({"claim_id":claim.id,"proof_status":claim.proof_status,"proof_obligations":claim.proof_obligations})
            })
            .collect::<Vec<_>>();
        let override_gate = gate == TheoryGate::ProceedAtLimit
            || (at_limit && scope_conflict);
        let proof_summary = if !pending.is_empty() {
            "理论：部分证明（仿真检验中）"
        } else if override_gate {
            "理论：审查仍有未决事项（仿真检验中）"
        } else {
            ""
        };
        let disclosure = (!proof_summary.is_empty()).then(|| {
            json!({
                "theory_ref": reference(&updated),
                "review_ref": reference(&review),
                "decision": if override_gate {"passed_to_simulation_after_revision_limit"} else {"passed_to_simulation_with_pending_proof"},
                "revision_rounds": rounds_used,
                "max_revision_rounds": max_rounds,
                "summary": proof_summary,
                "claims": pending,
                "review_issues": reply.value.issues,
                "scope_conflict": scope_conflict,
                "machine_verified": false,
                "note": format!("理论经 {rounds_used} 轮修订后仍有未闭合证明，按有界理论门转入探索性仿真检验；仿真结果不能升级证明状态，这不是数学证明。"),
            })
        });
        if let Some(disclosure) = &disclosure {
            updated.body["proof_disclosure"] = disclosure.clone();
        }
        let mut records = vec![updated];
        let mut gate_refs = vec![reference(&records[0]), reference(&review)];
        let mut stage_summary =
            "模型可执行且基本一致性经独立审查，证明状态与探索性仿真准入分别记录".to_string();
        if let Some(disclosure) = disclosure {
            let record = self.science_record(
                task,
                attempt,
                "theory_proof_disclosure",
                "理论证明状态披露",
                disclosure,
                EvidenceKind::Inference,
                vec![reference(&theory), reference(&review)],
            )?;
            gate_refs.push(reference(&record));
            records.push(record);
            stage_summary = if override_gate {
                format!("理论修订达到 {max_rounds} 轮上限，保留复核的证明状态，转入探索性仿真设计并披露未完成证明")
            } else {
                "独立审查认可探索性仿真，未闭合证明已明确披露".into()
            };
        }
        self.finish_science_stage(
            task,
            attempt,
            records,
            Stage::ExperimentDesign,
            &stage_summary,
            gate_refs,
            &reply.identity,
            usage,
        )
    }

    pub(super) async fn experiment_stage(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let theory = self.stage_one(task, "theory_package")?;
        let package: TheoryPackage = serde_json::from_value(theory.body.clone())?;
        if theory.body["review_state"] != "reviewed" {
            bail!("理论尚未通过独立审查");
        }
        let pilot_branch = task
            .branch_id
            .as_deref()
            .map(|id| self.store.branch(&task.project_id, id))
            .transpose()?;
        let pilot = pilot_branch
            .as_ref()
            .and_then(|branch| branch.pilot.clone());
        let parent_protocol = if let Some(branch) = pilot_branch
            .as_ref()
            .filter(|branch| branch.pilot.is_some())
        {
            let parent = self.store.branch(
                &task.project_id,
                branch.parent_id.as_deref().context("候选试验缺少父分支")?,
            )?;
            self.store
                .stage_records_for_branch(
                    &task.project_id,
                    "simulation_result",
                    task.research_revision,
                    task.branch_id.as_deref(),
                )?
                .into_iter()
                .rev()
                .filter(|record| {
                    (record.branch_id.as_deref() == Some(parent.id.as_str())
                        || (parent.parent_id.is_none() && record.branch_id.is_none()))
                        && record.research_revision == task.research_revision
                        && self
                            .store
                            .validate_evidence_usage(&task.project_id, &[reference(record)])
                            .is_ok()
                })
                .find_map(|record| {
                    pilot_reference_protocol(&record).map(|value| (reference(&record), value))
                })
        } else {
            None
        };
        let reply:ScienceReply<ExperimentDesign>=self.science_json_checked(task,attempt,Some("experiment"),
            "为每个重要理论主张设计实验。区分 exploration 与 validation；未完成证明保留义务，数值吻合不升级证明。候选试验必须使用 exploration，且各实验的种子数之和不能超过给定分片上限；优先设计能区分核心机制的低成本实验。若提供父分支探索合同，应在科学上可比时沿用实验 ID、指标定义、条件、参数与种子；无法匹配时明确说明，不能声称公平对照。明确支持、反驳、不可判定情形、公平对比、随机种子、Monte Carlo、参数扫描、消融、敏感性、边界和压力测试。关键 baseline 未复现时保留对比位置和待验证主张。parameters 是直接传给仿真程序执行的配置，只允许数字、布尔值、无空格的英文标识符及其数组/嵌套对象；容差、步长、迭代上限等数值参数必须写成 JSON 数字（如 1e-6），不得写“相邻迭代相对变化 < 1e-6”这类说明文字或公式；文字说明放进 tests、comparison_conditions 或 support_condition。输出 {\"theory_ref\":{id,revision},\"purpose\":\"exploration|validation\",\"experiments\":[{\"id\":字符串,\"claim_ids\":[字符串],\"name\":字符串,\"purpose\":\"exploration|validation\",\"metric\":字符串,\"unit\":字符串,\"parameters\":对象,\"seeds\":[非负整数],\"baseline_refs\":[{id,revision}],\"support_condition\":字符串,\"falsifier\":字符串,\"inconclusive_condition\":字符串,\"tests\":[字符串]}],\"comparison_conditions\":[字符串],\"missing_baselines\":[字符串],\"unresolved_proofs\":[字符串]}。",
            json!({"context":self.science_context(task,&["research_context"] )?,"theory":compact_record(&theory),"available_compute_targets":self.store.settings()?.compute_targets,"candidate_pilot":pilot,"parent_exploration_protocol":parent_protocol.as_ref().map(|(_,value)|value)}),&BTreeSet::new(),usage,|design:&ExperimentDesign| {
                if design.theory_ref != reference(&theory) { bail!("实验设计绑定了错误的理论版本"); }
                design.validate(&package)?;
                if let Some(pilot) = &pilot {
                    let shard_count: usize = design.experiments.iter().map(|experiment| experiment.seeds.len()).sum();
                    if design.purpose != "exploration" || design.experiments.iter().any(|experiment| experiment.purpose != "exploration") || shard_count > pilot.max_experiment_shards as usize {
                        bail!("候选试验必须为探索性实验，且实验分片数不能超过设定上限");
                    }
                }
                Ok(())
            }).await?;
        let mut refs = self.validate_model_refs(task, &reply.value)?;
        refs.push(reply.trace);
        if let Some((reference, _)) = parent_protocol {
            refs.push(reference);
        }
        let artifact = self.store.write_artifact(
            &task.project_id,
            Some(&task.run_id),
            task.research_revision,
            "experiment_contract",
            "experiment_claim_map.yaml",
            "application/yaml",
            &serde_json::to_vec_pretty(&reply.value)?,
            Some(&attempt.id),
        )?;
        refs.push(ObjectRef {
            id: artifact.id,
            revision: artifact.revision,
        });
        let record = self.science_record(
            task,
            attempt,
            "experiment_claim_map",
            "主张—实验与解释规则",
            reply.value,
            EvidenceKind::Hypothesis,
            refs,
        )?;
        let gate = vec![reference(&record)];
        self.finish_science_stage(
            task,
            attempt,
            vec![record],
            Stage::SimulationDesign,
            "全部理论主张已映射到明确实验条件、指标与反驳规则",
            gate,
            &reply.identity,
            usage,
        )
    }

    fn write_theory_files(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        package: &TheoryPackage,
    ) -> Result<BTreeMap<String, ObjectRef>> {
        let claims = |kind: &str| {
            package
                .claims
                .iter()
                .filter(|c| c.kind == kind)
                .map(|c| {
                    format!(
                        "## {}\n\n{}\n\n证明状态：{:?}\n\n{}\n",
                        c.id, c.statement, c.proof_status, c.derivation
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        let list = |values: &[String]| {
            values
                .iter()
                .map(|v| format!("- {v}"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let mut files=BTreeMap::from([
            ("problem_definition.md",package.problem_definition.clone()),("system_model.md",package.system_model.clone()),
            ("assumptions.yaml",serde_json::to_string_pretty(&package.assumptions)?),("notation.yaml",serde_json::to_string_pretty(&package.notation)?),
            ("mathematical_derivation.md",package.mathematical_derivation.clone()),("theorems.md",format!("{}\n{}",claims("theorem"),claims("proposition"))),
            ("lemmas.md",claims("lemma")),("algorithm.md",package.algorithm.clone()),("complexity.md",package.complexity.clone()),
            ("boundary_conditions.md",list(&package.boundary_conditions)),("counterexamples.md",list(&package.counterexamples)),("rival_explanations.md",list(&package.rival_explanations)),
            ("literature_comparison.md",package.literature_comparison.iter().map(|c|format!("## {} / {}\n\n模型：{}\n\n假设：{}\n\n机制：{}\n\n差异：{}\n\n证据范围：{}\n",c.work_ref.id,c.work_ref.revision,c.model,c.assumptions,c.mechanism,c.difference,c.evidence_scope)).collect::<Vec<_>>().join("\n")),
        ]);
        files.insert(
            "proofs.md",
            package
                .claims
                .iter()
                .map(|c| format!("## {}\n\n状态：{:?}\n\n{}\n", c.id, c.proof_status, c.proof))
                .collect::<Vec<_>>()
                .join("\n"),
        );
        files.insert(
            "proof_obligations.md",
            package
                .claims
                .iter()
                .map(|c| format!("## {}\n\n{}\n", c.id, list(&c.proof_obligations)))
                .collect::<Vec<_>>()
                .join("\n"),
        );
        let mut refs = BTreeMap::new();
        for (name, content) in files {
            let a = self.store.write_artifact(
                &task.project_id,
                Some(&task.run_id),
                task.research_revision,
                "theory_file",
                name,
                if name.ends_with(".yaml") {
                    "application/yaml"
                } else {
                    "text/markdown"
                },
                content.as_bytes(),
                Some(&attempt.id),
            )?;
            refs.insert(
                name.into(),
                ObjectRef {
                    id: a.id,
                    revision: a.revision,
                },
            );
        }
        Ok(refs)
    }
}

#[cfg(test)]
mod candidate_pilot_tests {
    use super::*;

    #[test]
    fn pilot_protocol_excludes_validation_and_unrelated_runtime_details() {
        let run = new_id();
        let manifest = json!({"contract_version":CONTRACT_VERSION,"id":new_id(),"project_id":new_id(),"run_id":run,
            "attempt_id":new_id(),"research_revision":1,"theory_ref":{"id":new_id(),"revision":1},
            "experiment_ref":{"id":new_id(),"revision":1},"code_ref":{"id":new_id(),"revision":1},"git_commit":null,
            "purpose":"exploration","proof_obligation_refs":[],"language":"python","target_id":"fixture","runtime_profile_id":"fixture",
            "runtime_version":"3","executable":"python","uv_executable":null,"environment_directory":"private-path",
            "environment_setup_revision":1,"dependencies":[],"dependency_snapshot":"frozen","required_toolboxes":[],
            "entrypoint":"main.py","test_entrypoint":"test.py","parameter_space":{},"seeds":[42],"baseline_implementations":[],
            "shards":[{"id":new_id(),"seed":42,"parameters":{"n":10},"experiment_id":"paired","baseline":null}],
            "metrics":[{"name":"loss","unit":"ratio","definition":"paired loss","direction":"minimize"}],
            "cpu":1,"memory_mb":128,"gpu_devices":[],"expected_outputs":[],"operation_timeout_seconds":10,
            "heartbeat_seconds":1,"result_schema":1,"owner":{"run_id":run,"instance_id":new_id(),"generation":1}});
        let mut record = Record {
            id: new_id(),
            project_id: "p".into(),
            run_id: None,
            branch_id: None,
            revision: 1,
            research_revision: 1,
            kind: "simulation_result".into(),
            title: "reference".into(),
            body: json!({"manifest":manifest,"shards":[]}),
            evidence_kind: EvidenceKind::Simulation,
            applicability: Applicability::Current,
            source_refs: vec![],
            attempt_id: None,
            created_at: now(),
        };
        let protocol = pilot_reference_protocol(&record).unwrap();
        assert_eq!(protocol["cells"][0]["experiment_id"], "paired");
        assert!(!protocol.to_string().contains("private-path"));
        record.body["manifest"]["purpose"] = json!("validation");
        assert!(pilot_reference_protocol(&record).is_none());
    }

    #[test]
    fn chooses_the_pilot_selection_not_a_later_inherited_topic() {
        let candidate = ObjectRef {
            id: "candidate".into(),
            revision: 1,
        };
        let own = Record {
            id: "own".into(),
            project_id: "p".into(),
            run_id: None,
            branch_id: Some("pilot".into()),
            revision: 1,
            research_revision: 1,
            kind: "selected_topic".into(),
            title: "pilot".into(),
            body: json!({"selection_kind":"user_candidate_pilot","primary":candidate}),
            evidence_kind: EvidenceKind::Hypothesis,
            applicability: Applicability::Current,
            source_refs: vec![],
            attempt_id: None,
            created_at: "2020".into(),
        };
        let other = Record {
            id: "parent".into(),
            branch_id: None,
            body: json!({"primary":{"id":"different","revision":1}}),
            created_at: "2099".into(),
            ..own.clone()
        };
        assert_eq!(
            pilot_topic(vec![own.clone(), other], "pilot", &candidate)
                .unwrap()
                .id,
            "own"
        );
        assert!(
            pilot_topic(
                vec![own],
                "pilot",
                &ObjectRef {
                    id: "other".into(),
                    revision: 1
                }
            )
            .is_err()
        );
    }
}

#[cfg(test)]
mod theory_gate_tests {
    use super::*;

    fn review(required_revision: bool, status: ProofStatus) -> TheoryReview {
        TheoryReview {
            conforms_to_user_scope: true,
            dimension_consistent: true,
            notation_consistent: true,
            assumptions_consistent: true,
            executable: true,
            exploratory_ready: true,
            claim_reviews: vec![ClaimReview {
                claim_id: "c1".into(),
                proof_status: status,
                explanation: "reviewed".into(),
                missing_steps: if matches!(
                    status,
                    ProofStatus::ProofPending | ProofStatus::PartiallyProved
                ) {
                    vec!["missing step".into()]
                } else {
                    vec![]
                },
            }],
            issues: vec![],
            required_revision,
            revision_instructions: vec![],
        }
    }

    fn task(branch: Option<&str>) -> ResearchTask {
        ResearchTask {
            id: new_id(),
            project_id: new_id(),
            run_id: new_id(),
            branch_id: branch.map(str::to_owned),
            research_revision: 1,
            stage: Stage::TheoryVerification,
            kind: "stage".into(),
            status: TaskStatus::Running,
            input: json!({}),
            dependencies: vec![],
            created_at: now(),
            updated_at: now(),
            reason: None,
            attempt_id: None,
        }
    }

    #[test]
    fn gate_proceeds_after_the_limit_and_never_on_disproof() {
        let pending = review(true, ProofStatus::ProofPending);
        assert_eq!(theory_gate(&pending, 2, 3), TheoryGate::Revise);
        assert_eq!(theory_gate(&pending, 3, 3), TheoryGate::ProceedAtLimit);
        // A falsified theory is never passed through on the round budget.
        let disproof = review(true, ProofStatus::Disproved);
        assert_eq!(theory_gate(&disproof, 3, 3), TheoryGate::Revise);
        // A clean review proceeds without spending the override.
        assert_eq!(
            theory_gate(&review(false, ProofStatus::PartiallyProved), 0, 3),
            TheoryGate::Proceed
        );
    }

    #[test]
    fn branch_revision_context_carries_latest_review_and_scope_reminder() {
        let review = Record {
            id: new_id(),
            project_id: new_id(),
            run_id: None,
            branch_id: Some(new_id()),
            revision: 1,
            research_revision: 1,
            kind: "theory_review".into(),
            title: "review".into(),
            body: json!({"review":{"issues":["notation unclear"],"revision_instructions":["unify symbols"]}}),
            evidence_kind: EvidenceKind::Inference,
            applicability: Applicability::Current,
            source_refs: vec![],
            attempt_id: None,
            created_at: now(),
        };
        let context = theory_revision_context(
            &task(Some("branch")),
            Some("main run reason".into()),
            std::slice::from_ref(&review),
        );
        assert_eq!(context["review_ref"], json!(reference(&review)));
        assert_eq!(context["reviewer_issues"][0], "notation unclear");
        assert_eq!(context["required_changes"][0], "unify symbols");
        assert!(context["scope_reminder"]
            .as_str()
            .is_some_and(|value| value.contains("用户原始研究简报")));
        let main = theory_revision_context(&task(None), Some("main run reason".into()), &[review]);
        assert_eq!(main, json!("main run reason"));
    }

    #[test]
    fn fast_mode_limits_theory_revision_rounds_to_one_and_proceeds() {
        use haopaper_storage::{CredentialStore, Store};
        use std::sync::Arc;

        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(dir.path().join("workspace")).unwrap());
        let engine = Engine::new(
            Arc::clone(&store),
            Arc::new(CredentialStore::new(dir.path().join("credentials")).unwrap()),
        )
        .unwrap();
        let fast: Project = serde_json::from_value(
            store
                .create_project_with_mode(&new_id(), "fast", "brief", RunMode::Fast)
                .unwrap(),
        )
        .unwrap();
        let full: Project = serde_json::from_value(
            store
                .create_project_with_mode(&new_id(), "full", "brief", RunMode::Full)
                .unwrap(),
        )
        .unwrap();
        let mut t_fast = task(None);
        t_fast.project_id = fast.id;
        let mut t_full = task(None);
        t_full.project_id = full.id;
        assert_eq!(engine.theory_round_limit(&t_fast).unwrap(), 1);
        assert_eq!(engine.theory_round_limit(&t_full).unwrap(), 3);
        let soft = review(true, ProofStatus::ProofPending);
        assert_eq!(
            theory_gate(&soft, 1, engine.theory_round_limit(&t_fast).unwrap()),
            TheoryGate::ProceedAtLimit
        );
        assert_eq!(
            theory_gate(&soft, 1, engine.theory_round_limit(&t_full).unwrap()),
            TheoryGate::Revise
        );
    }
}
