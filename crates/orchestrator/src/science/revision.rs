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
                let config = self
                    .store
                    .settings()?
                    .services
                    .into_iter()
                    .find(|s| s.kind == "mineru" && s.enabled)
                    .context("新论文影响分析需要配置 MinerU")?;
                let language = config
                    .options
                    .get("language")
                    .and_then(Value::as_str)
                    .unwrap_or("en")
                    .to_owned();
                children.push(self.science_child(task,"parse_paper",Stage::PaperIngestion,json!({"artifact_id":source.id,"model":"compare","language":language,"service_config":config})));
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
        let input = json!({"previous_user_brief":previous.brief,"current_user_brief":revision.brief,"change_reason":revision.reason,"changed_objects":revision.changed_objects,"records":latest.values().map(|r|{let mut v=compact_record(r);v["dependencies"]=json!(r.source_refs);v}).collect::<Vec<_>>(),"new_sources":new_sources,"new_documents":documents.iter().filter(|d|new_sources.iter().any(|s|d.body["source_pdf"]==s.id)).map(|d|json!({"ref":reference(d),"markdown":d.body["markdown"],"quality":d.body["quality"]})).collect::<Vec<_>>()});
        let reply:ScienceReply<RevisionImpact>=self.science_json(task,attempt,Some("reviewer"),
            "分析用户新材料或研究条件变更对历史结果的影响。对输入列出的每个 records.ref 必须恰好给出一个决策：reuse（有具体理由可沿用）、review（需要复核）、recompute（必须重新计算或推导）。新增论文需要结合当前主张、假设和 baseline 判断相关性，不能因旧依赖图未引用新论文就说无影响。目标来自用户本次明确修改，不需要再次确认；旧结果执行事实不能改成失败。输出 {\"decisions\":[{\"record_ref\":{id,revision},\"action\":\"reuse|review|recompute\",\"reason\":字符串}],\"restart_stage\":有效阶段枚举,\"explanation\":字符串,\"new_material_relevance\":字符串,\"missing_information\":[字符串]}。restart_stage 必须是需要复核的最早受影响阶段；新文献尚未解析时从 PAPER_INGESTION 开始。无法确认关联时 review，不能过度复用。",
            input,&BTreeSet::new(),usage).await?;
        let mut impact = reply.value;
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
        let covered = impact
            .decisions
            .iter()
            .map(|d| d.record_ref.clone())
            .collect::<BTreeSet<_>>();
        let expected = latest.values().map(reference).collect::<BTreeSet<_>>();
        if covered != expected || impact.decisions.len() != expected.len() {
            bail!("影响分析没有逐项覆盖历史结果");
        }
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
