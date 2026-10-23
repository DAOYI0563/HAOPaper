use super::*;

impl Engine {
    pub(super) async fn theory_stage(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let selection = self.stage_one(task, "selected_topic")?;
        let primary: ObjectRef = serde_json::from_value(selection.body["primary"].clone())?;
        let idea = self.store.record(&task.project_id, &primary)?;
        let policy = self.policy_prompt("theory_prompt")?;
        let prompt = policy
            .as_ref()
            .map(|policy| policy.content.as_str())
            .unwrap_or(include_str!("../../../../resources/prompts/theory.txt"));
        let reply:ScienceReply<TheoryPackage>=self.science_json(task,attempt,None,prompt,
            json!({"context":self.science_context(task,&["research_context","research_landscape"] )?,"selected":compact_record(&selection),"idea":compact_record(&idea),"revision_reason":self.store.run(&task.run_id)?.reason,"novelty_reviews":self.store.stage_records(&task.project_id,"novelty_review",task.research_revision)?.iter().filter(|r|r.body["idea_ref"]==json!(primary)).map(compact_record).collect::<Vec<_>>()}),&BTreeSet::new(),usage).await?;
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
        if !reply.value.conforms_to_user_scope {
            let proposal=self.science_record(task,attempt,"scope_change_proposal","理论修订涉及用户边界",json!({"original_brief":self.store.brief_at_revision(&task.project_id,task.research_revision)?,"proposed_changes":reply.value.revision_instructions,"reason":reply.value.issues,"restart_stage":Stage::TheoryFormulation,"state":"awaiting_user_decision"}),EvidenceKind::Inference,vec![reference(&review)])?;
            self.store.insert_record(&proposal)?;
            bail!("理论修订需要改变用户明确目标或限制，已保存变更建议，等待用户决定");
        }
        let needs_revision = reply.value.required_revision
            || !reply.value.dimension_consistent
            || !reply.value.notation_consistent
            || !reply.value.assumptions_consistent
            || !reply.value.executable
            || !reply.value.exploratory_ready
            || reply
                .value
                .claim_reviews
                .iter()
                .any(|r| matches!(r.proof_status, ProofStatus::Disproved));
        if needs_revision {
            let reuse = BTreeSet::from(
                [
                    "research_context",
                    "document_set",
                    "document_review",
                    "evidence_claim",
                    "evidence_chunk",
                    "research_landscape",
                    "problem_map",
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
        let gate = vec![reference(&updated), reference(&review)];
        self.finish_science_stage(
            task,
            attempt,
            vec![updated],
            Stage::ExperimentDesign,
            "模型可执行且基本一致性经独立审查，证明状态与探索性仿真准入分别记录",
            gate,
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
        let reply:ScienceReply<ExperimentDesign>=self.science_json(task,attempt,Some("experiment"),
            "为每个重要理论主张设计实验。区分 exploration 与 validation；未完成证明保留义务，数值吻合不升级证明。明确支持、反驳、不可判定情形、公平对比、随机种子、Monte Carlo、参数扫描、消融、敏感性、边界和压力测试。关键 baseline 未复现时保留对比位置和待验证主张。输出 {\"theory_ref\":{id,revision},\"purpose\":\"exploration|validation\",\"experiments\":[{\"id\":字符串,\"claim_ids\":[字符串],\"name\":字符串,\"purpose\":\"exploration|validation\",\"metric\":字符串,\"unit\":字符串,\"parameters\":对象,\"seeds\":[非负整数],\"baseline_refs\":[{id,revision}],\"support_condition\":字符串,\"falsifier\":字符串,\"inconclusive_condition\":字符串,\"tests\":[字符串]}],\"comparison_conditions\":[字符串],\"missing_baselines\":[字符串],\"unresolved_proofs\":[字符串]}。",
            json!({"context":self.science_context(task,&["research_context"] )?,"theory":compact_record(&theory),"available_compute_targets":self.store.settings()?.compute_targets}),&BTreeSet::new(),usage).await?;
        if reply.value.theory_ref != reference(&theory) {
            bail!("实验设计绑定了错误的理论版本");
        }
        reply.value.validate(&package)?;
        let mut refs = self.validate_model_refs(task, &reply.value)?;
        refs.push(reply.trace);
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
