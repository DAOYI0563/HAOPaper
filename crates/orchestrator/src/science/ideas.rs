use super::*;
use serde::Deserialize;

const IDEA_CONTRACT: &str = "候选字段：title、research_question、real_world_problem、importance、challenged_assumption、new_mechanism、mathematical_core、expected_theoretical_contribution、expected_engineering_contribution、why_now、novelty_hypothesis、falsifier、minimum_pilot、simulation_plan、failure_value 为字符串；hardware_plan 为字符串或 null；risks 为字符串数组；closest_prior_work、limitation_refs 和 evidence_refs 为 {id,revision} 引用数组。limitation_refs 应指向输入中实际列出的研究瓶颈，不能虚构；旧项目没有瓶颈记录时可为空。必须有具体可证伪预测，不能只替换模型、扩大参数或换数据集。未知近邻工作可暂为空，后续联网核查。";

/// Keeps only the first verification-cap candidates in literature verification,
/// ranked by first creation time and stable id so a revised candidate keeps its
/// place across revisions; the rest are returned so the caller can record them
/// as explicitly unverified.
fn split_verification_scope(mut ideas: Vec<Record>, cap: usize) -> (Vec<Record>, Vec<Record>) {
    if ideas.len() <= cap {
        return (ideas, vec![]);
    }
    ideas.sort_by(|a, b| {
        first_created(a)
            .cmp(first_created(b))
            .then_with(|| a.id.cmp(&b.id))
    });
    let deferred = ideas.split_off(cap);
    (ideas, deferred)
}

/// Revision copies carry their first creation time in the body, because their
/// `created_at` is re-stamped on every research revision.
fn first_created(record: &Record) -> &str {
    record.body["first_created_at"]
        .as_str()
        .unwrap_or(&record.created_at)
}

/// Caps the search queries one candidate may send to every literature source.
fn bound_queries(mut queries: Vec<String>, cap: usize) -> Vec<String> {
    queries.truncate(cap);
    queries
}

/// Splits the revision-wide prior-work pool evenly across the ideas that enter
/// verification, so one idea's many hits cannot starve another idea's review.
fn prior_work_budget(carried: usize) -> usize {
    MAX_PRIOR_WORK_PER_REVISION.div_ceil(carried.max(1))
}

/// A candidate is debated once any debate record exists for it, including an
/// out-of-scope one the user decided against; otherwise the stage would defer
/// to the same finished child task on every dispatch.
fn undebated<'a>(eligible: &[&'a Record], debates: &[Record]) -> Vec<&'a Record> {
    eligible
        .iter()
        .copied()
        .filter(|idea| {
            !debates
                .iter()
                .any(|s| s.body["idea_ref"] == json!(reference(idea)))
        })
        .collect()
}

fn gap_queries(session: &DebateSession) -> Vec<String> {
    session
        .judgment
        .evidence_gaps
        .iter()
        .map(|gap| gap.closing_probe.trim().to_owned())
        .filter(|probe| !probe.is_empty())
        .take(3)
        .collect()
}

/// Latest inconclusive-but-promising debate per candidate, bounded for the
/// automatic targeted evidence round. Candidates with a real rejection are
/// never re-debated.
fn evidence_round_candidates(sessions: &[Record]) -> Result<Vec<(Record, DebateSession)>> {
    let mut latest: BTreeMap<String, &Record> = BTreeMap::new();
    for record in sessions {
        let Some(id) = record.body["idea_ref"]["id"].as_str() else {
            continue;
        };
        latest.insert(id.to_owned(), record);
    }
    let mut candidates = vec![];
    for record in latest.into_values() {
        let session: DebateSession = serde_json::from_value(record.body.clone())?;
        if session.formal && session.judgment.has_promising_core() {
            candidates.push((record.clone(), session));
        }
    }
    candidates.sort_by(|a, b| {
        a.0.created_at
            .cmp(&b.0.created_at)
            .then(a.0.id.cmp(&b.0.id))
    });
    candidates.truncate(MAX_EVIDENCE_ROUND_CANDIDATES);
    Ok(candidates)
}

/// The strongest inconclusive candidate to keep as a provisional direction,
/// ranked deterministically: evidence-gap cores first, then fewest unresolved
/// objections, then a stable id. `include_revision` also lets a fast run advance
/// on a candidate the debate wants revised, instead of starting another
/// verification cycle.
struct Provisional {
    idea_ref: ObjectRef,
    promising: bool,
    session: DebateSession,
    core: String,
    status: String,
}

fn provisional_pick(sessions: &[Record], include_revision: bool) -> Result<Option<Provisional>> {
    let mut latest: BTreeMap<String, &Record> = BTreeMap::new();
    for record in sessions {
        if let Some(id) = record.body["idea_ref"]["id"].as_str() {
            latest.insert(id.to_owned(), record);
        }
    }
    let mut picks: Vec<Provisional> = vec![];
    for record in latest.into_values() {
        let session: DebateSession = serde_json::from_value(record.body.clone())?;
        if !session.formal {
            continue;
        }
        // Same predicate the automatic evidence round uses.
        let status = if session.judgment.has_promising_core() {
            let gaps = session
                .judgment
                .evidence_gaps
                .iter()
                .map(|gap| format!("{}（{}）", gap.gap, gap.closing_probe))
                .collect::<Vec<_>>()
                .join("；");
            format!("证据仍不足：{gaps}")
        } else if include_revision
            && session.judgment.verdict == DebateVerdict::RequiresRevision
            && session.judgment.conforms_to_user_scope
        {
            let changes = session.judgment.required_changes.join("；");
            format!("辩论要求修订：{changes}")
        } else {
            continue;
        };
        let core = if session.judgment.promising_core.trim().is_empty() {
            session.judgment.rationale.clone()
        } else {
            session.judgment.promising_core.clone()
        };
        picks.push(Provisional {
            idea_ref: session.idea_ref.clone(),
            promising: session.judgment.has_promising_core(),
            session,
            core,
            status,
        });
    }
    // An evidence-gap core outranks a merely revisable candidate; then the
    // fewest unresolved objections, then a stable id.
    picks.sort_by(|a, b| {
        b.promising
            .cmp(&a.promising)
            .then_with(|| {
                a.session
                    .judgment
                    .unresolved
                    .len()
                    .cmp(&b.session.judgment.unresolved.len())
            })
            .then_with(|| a.idea_ref.id.cmp(&b.idea_ref.id))
    });
    Ok(picks.into_iter().next())
}

fn gap_queries_from_value(body: &serde_json::Value, cap: usize) -> Vec<String> {
    body["queries"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str())
                .map(str::to_owned)
                .filter(|query| !query.is_empty())
                .take(cap)
                .collect()
        })
        .unwrap_or_default()
}

/// Latest debate record per candidate `idea_ref.id`, preserving chronological order
/// of their most recent verdict so re-debates supersede earlier verdicts.
fn latest_debates(sessions: &[Record]) -> Vec<Record> {
    let mut latest = BTreeMap::<String, usize>::new();
    for (idx, record) in sessions.iter().enumerate() {
        if let Some(id) = record.body["idea_ref"]["id"].as_str() {
            latest.insert(id.to_owned(), idx);
        }
    }
    let mut indices = latest.into_values().collect::<Vec<_>>();
    indices.sort_unstable();
    indices.into_iter().map(|idx| sessions[idx].clone()).collect()
}

/// True when this gap round already produced its re-debate record.
fn re_debated(sessions: &[Record], round: &Record) -> bool {
    sessions
        .iter()
        .any(|s| s.body["evidence_round_ref"] == json!(reference(round)))
}

/// The number the next gap round would get, from the rounds already recorded.
/// `None` entries (legacy rounds without a number) count as round 1.
fn next_gap_round(gap_rounds: &[&Record]) -> u32 {
    1 + gap_rounds
        .iter()
        .filter_map(|r| match r.body["round"].as_u64() {
            Some(n) => Some(n as u32),
            None => Some(1),
        })
        .max()
        .unwrap_or(0)
}

impl Engine {
    pub(super) async fn idea_stage(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let batches = self.store.stage_records_for_branch(
            &task.project_id,
            "idea_batch",
            task.research_revision,
            task.branch_id.as_deref(),
        )?;
        let focuses = [
            "挑战现有假设",
            "新数学关系或机制",
            "计算结构与效率",
            "边界条件与鲁棒性",
            "可辨识性、数据条件与评价方法",
        ];
        let children = focuses
            .iter()
            .enumerate()
            .filter(|(i, _)| !batches.iter().any(|r| r.body["batch"] == json!(i)))
            .map(|(i, focus)| {
                self.science_child(
                    task,
                    "idea_batch",
                    Stage::IdeaGeneration,
                    json!({"batch":i,"focus":focus}),
                )
            })
            .collect::<Vec<_>>();
        if !children.is_empty() {
            self.store
                .defer_to_children(&task.id, &attempt.id, children, usage.clone())?;
            return Ok(());
        }
        let raw = self.store.stage_records_for_branch(
            &task.project_id,
            "candidate_raw",
            task.research_revision,
            task.branch_id.as_deref(),
        )?;
        if raw.is_empty() {
            bail!("本批没有形成可核查候选，需要补充问题或证据；不能把空输出当作候选全部被否定");
        }
        #[derive(Deserialize)]
        struct Clusters {
            clusters: Vec<Cluster>,
            exploration_gaps: Vec<String>,
        }
        #[derive(Deserialize)]
        struct Cluster {
            representative: ObjectRef,
            members: Vec<ObjectRef>,
            reason: String,
        }
        let reply:ScienceReply<Clusters>=self.science_json(task,attempt,Some("reviewer"),
            "按机制聚类并去除重复。每个原始候选必须恰好属于一个 cluster；representative 必须也是该组成员。只合并实质相同的机制，不做没有证据的科学淘汰。以保留至少 5 个不同机制为探索目标，但合格数量据实记录，不凑数。输出 {\"clusters\":[{\"representative\":{id,revision},\"members\":[{id,revision}],\"reason\":字符串}],\"exploration_gaps\":[字符串]}。",
            json!({"context":self.science_context(task,&["research_context","problem_map"] )?,"raw_ideas":raw.iter().map(compact_record).collect::<Vec<_>>()}),&BTreeSet::new(),usage).await?;
        let known = raw.iter().map(reference).collect::<BTreeSet<_>>();
        let mut covered = BTreeSet::new();
        let mut records = vec![];
        for cluster in reply.value.clusters {
            if !cluster.members.contains(&cluster.representative)
                || cluster.reason.trim().is_empty()
            {
                bail!("候选聚类没有有效代表或依据");
            }
            for member in &cluster.members {
                if !known.contains(member) || !covered.insert(member.clone()) {
                    bail!("聚类遗漏或重复使用了候选身份");
                }
            }
            let source = self
                .store
                .record(&task.project_id, &cluster.representative)?;
            let idea: CandidateIdea = serde_json::from_value(source.body["idea"].clone())?;
            idea.validate()?;
            let mut refs = cluster.members;
            refs.push(reply.trace.clone());
            records.push(self.science_record(
                task,
                attempt,
                "candidate_idea",
                &idea.title,
                json!({"idea":idea,"cluster_reason":cluster.reason,"novelty_status":"unverified"}),
                EvidenceKind::Hypothesis,
                refs,
            )?);
        }
        if covered != known {
            bail!("聚类未覆盖全部原始候选");
        }
        let count = records.len();
        let summary=self.science_record(task,attempt,"idea_exploration","候选探索范围",json!({"raw":raw.len(),"deduplicated":count,"target_distinct":5,"pending_verification":count,"exploration_gaps":reply.value.exploration_gaps}),EvidenceKind::Inference,vec![reply.trace])?;
        let refs = vec![reference(&summary)];
        records.push(summary);
        self.finish_science_stage(
            task,
            attempt,
            records,
            Stage::LiteratureVerification,
            &format!("保留 {count} 个待核查的不同机制候选，未将其认定为已成立创新"),
            refs,
            &reply.identity,
            usage,
        )
    }

    pub(super) async fn generate_idea_batch(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        #[derive(Deserialize)]
        struct Ideas {
            ideas: Vec<CandidateIdea>,
            gaps: Vec<String>,
        }
        let limitations = self
            .store
            .stage_records_for_branch(
                &task.project_id,
                "research_limitation",
                task.research_revision,
                task.branch_id.as_deref(),
            )?
            .into_iter()
            .filter(|record| {
                record.applicability == Applicability::Current
                    && self
                        .store
                        .validate_evidence_usage(&task.project_id, &[reference(record)])
                        .is_ok()
            })
            .collect::<Vec<_>>();
        let reply:ScienceReply<Ideas>=self.science_json_checked(task,attempt,Some("proposer"),&format!("围绕指定机制视角探索约 3 个原始候选。整个首批以 8—12 个原始候选、至少 5 个不同机制为探索目标；质量不足时据实少留。输出 {{\"ideas\":[候选对象],\"gaps\":[字符串]}}。{IDEA_CONTRACT}"),
            json!({"focus":task.input["focus"],"context":self.science_context(task,&["research_context","problem_map","research_landscape","research_limitation"] )?}),&BTreeSet::new(),usage,|value:&Ideas| {
                for idea in &value.ideas {
                    idea.validate()?;
                    if !limitations.is_empty() && (idea.limitation_refs.is_empty() || idea.limitation_refs.iter().any(|r| !limitations.iter().any(|item| reference(item) == *r))) {
                        bail!("候选必须关联本次输入中的实际瓶颈记录");
                    }
                }
                Ok(())
            }).await?;
        let mut records = vec![];
        for idea in reply.value.ideas {
            idea.validate()?;
            let mut refs = self.validate_model_refs(task, &idea)?;
            refs.push(reply.trace.clone());
            records.push(self.science_record(
                task,
                attempt,
                "candidate_raw",
                &idea.title,
                json!({"idea":idea,"batch":task.input["batch"]}),
                EvidenceKind::Hypothesis,
                refs,
            )?);
        }
        let count = records.len();
        let receipt=self.science_record(task,attempt,"idea_batch","原始候选生成批次",json!({"batch":task.input["batch"],"focus":task.input["focus"],"count":count,"gaps":reply.value.gaps}),EvidenceKind::Inference,vec![reply.trace])?;
        records.push(receipt);
        self.store.complete_task(
            &task.id,
            &attempt.id,
            json!({"count":count}),
            records,
            vec![],
            None,
            usage.clone(),
        )
    }

    pub(super) async fn literature_stage(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let cap = self.run_caps(task)?.verified_ideas;
        let (ideas, deferred) = split_verification_scope(self.store.stage_records_for_branch(
            &task.project_id,
            "candidate_idea",
            task.research_revision,
            task.branch_id.as_deref(),
        )?, cap);
        let searches = self.store.stage_records_for_branch(
            &task.project_id,
            "idea_search",
            task.research_revision,
            task.branch_id.as_deref(),
        )?;
        let unverified = deferred
            .iter()
            .filter(|idea| {
                !searches
                    .iter()
                    .any(|r| r.body["idea_ref"] == json!(reference(idea)))
            })
            .collect::<Vec<_>>();
        if !unverified.is_empty()
            && !self
                .store
                .stage_records_for_branch(
                    &task.project_id,
                    "idea_exploration",
                    task.research_revision,
                    task.branch_id.as_deref(),
                )?
                .iter()
                .any(|r| r.body["scope"] == "literature_verification")
        {
            // Bounded verification keeps the run finite; the rest stay
            // explicitly unverified instead of being dropped silently.
            let record = self.science_record(
                task,
                attempt,
                "idea_exploration",
                "未纳入本轮联网核查的候选",
                json!({"scope":"literature_verification","run_mode":self.run_mode(task)?,"carried":ideas.iter().map(reference).collect::<Vec<_>>(),"not_verified":unverified.iter().map(|r|json!({"ref":reference(r),"title":r.title})).collect::<Vec<_>>(),"reason":format!("本轮进入联网核查的候选上限为 {cap} 个（{}模式）；其余候选保持未核查状态，不作为创新结论",self.run_mode(task)?.label())}),
                EvidenceKind::Inference,
                unverified.iter().map(|r| reference(r)).collect(),
            )?;
            self.store.insert_record(&record)?;
        }
        let children = ideas
            .iter()
            .filter(|idea| {
                !searches
                    .iter()
                    .any(|r| r.body["idea_ref"] == json!(reference(idea)))
            })
            .map(|idea| {
                self.science_child(
                    task,
                    "idea_search",
                    Stage::LiteratureVerification,
                    json!({"idea_ref":reference(idea)}),
                )
            })
            .collect::<Vec<_>>();
        if !children.is_empty() {
            self.store
                .defer_to_children(&task.id, &attempt.id, children, usage.clone())?;
            return Ok(());
        }
        if searches.is_empty() {
            bail!("没有完成的候选级联网核查");
        }
        self.finish_science_stage(
            task,
            attempt,
            vec![],
            Stage::NoveltyReview,
            "候选已完成联网检索，摘要、元数据与原文范围分别保留",
            searches.iter().map(reference).collect(),
            "native search services",
            usage,
        )
    }

    pub(super) async fn search_idea(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        #[derive(Deserialize)]
        struct Queries {
            queries: Vec<String>,
        }
        let idea_ref: ObjectRef = serde_json::from_value(task.input["idea_ref"].clone())?;
        let idea = self.store.record(&task.project_id, &idea_ref)?;
        let existing_plan = self
            .store
            .latest_attempt_records(&task.project_id, &attempt.id, "idea_query_plan")?
            .into_iter()
            .last();
        let (queries, query_ref) = if let Some(plan) = existing_plan {
            (
                serde_json::from_value::<Queries>(plan.body.clone())?.queries,
                reference(&plan),
            )
        } else {
            let reply:ScienceReply<Queries>=self.science_json(task,attempt,Some("literature"),
            "为候选生成多角度英文论文检索式，覆盖核心机制、研究问题、数学模型、应用场景、最近 baseline、关键假设、目标指标、同义词以及新旧术语。初批给出 3—4 条，每条使用 3—8 个核心术语，不写长句或检索平台不支持的布尔表达式。查询用于查找近邻和反驳材料。输出严格 JSON {\"queries\":[字符串]}，不要尾逗号。",
            json!({"idea":compact_record(&idea),"context":self.science_context(task,&["research_context"] )?,"revision_reason":self.store.run(&task.run_id)?.reason}),&BTreeSet::new(),usage).await?;
            if reply.value.queries.is_empty() {
                bail!("候选核查没有生成检索词");
            }
            let plan = self.science_record(
                task,
                attempt,
                "idea_query_plan",
                "候选检索式",
                json!({"queries":reply.value.queries}),
                EvidenceKind::Inference,
                vec![idea_ref.clone(), reply.trace],
            )?;
            let queries = serde_json::from_value::<Queries>(plan.body.clone())?.queries;
            let plan_ref = reference(&plan);
            self.store.insert_record(&plan)?;
            (queries, plan_ref)
        };
        let queries = bound_queries(queries, self.run_caps(task)?.queries_per_idea);
        let settings = self.execution_settings(task, attempt)?;
        let mut keys = BTreeMap::new();
        for service in &settings.services {
            if let Some(reference) = &service.credential_ref {
                if let Ok(key) = self.credentials.get(reference) {
                    keys.insert(service.kind.clone(), key);
                }
            }
        }
        let mut sources = settings
            .services
            .iter()
            .filter(|s| {
                s.enabled
                    && [
                        "crossref",
                        "openalex",
                        "sciverse",
                        "semantic_scholar",
                        "arxiv",
                        "europepmc",
                        "dblp",
                    ]
                    .contains(&s.kind.as_str())
            })
            .map(|s| s.kind.clone())
            .collect::<Vec<_>>();
        if sources.is_empty() {
            sources = vec!["crossref".into(), "arxiv".into()];
        }
        let search = haopaper_literature::search::PaperSearchService::new_with_proxy(
            settings.services,
            keys,
            settings.proxy.url().as_deref(),
        )?;
        let mut trace_map = self
            .store
            .latest_attempt_records(&task.project_id, &attempt.id, "search_trace")?
            .into_iter()
            .map(|r| {
                (
                    (
                        r.body["query"].as_str().unwrap_or("").to_owned(),
                        r.body["source"].as_str().unwrap_or("").to_owned(),
                    ),
                    r,
                )
            })
            .collect::<BTreeMap<_, _>>();
        let previous_work = self.store.stage_records_for_branch(
            &task.project_id,
            "prior_work",
            task.research_revision,
            task.branch_id.as_deref(),
        )?;
        let mut work_refs = previous_work.iter().map(reference).collect::<Vec<_>>();
        let carried = self
            .store
            .stage_records_for_branch(
                &task.project_id,
                "candidate_idea",
                task.research_revision,
                task.branch_id.as_deref(),
            )?
            .len()
            .min(self.run_caps(task)?.verified_ideas);
        let idea_traces = self
            .store
            .stage_records_for_branch(
                &task.project_id,
                "search_trace",
                task.research_revision,
                task.branch_id.as_deref(),
            )?
            .into_iter()
            .filter(|trace| trace.source_refs.iter().any(|r| r.id == idea_ref.id))
            .map(|trace| reference(&trace))
            .collect::<BTreeSet<_>>();
        let own_work = previous_work
            .iter()
            .filter(|work| work.source_refs.iter().any(|r| idea_traces.contains(r)))
            .count();
        let mut work_slots = prior_work_budget(carried)
            .saturating_sub(own_work)
            .min(MAX_PRIOR_WORK_PER_REVISION.saturating_sub(work_refs.len()));
        let mut papers = previous_work
            .iter()
            .map(|r| {
                r.body["doi"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("{}:{}", r.body["source"], r.body["source_id"]))
            })
            .collect::<BTreeSet<_>>();
        for query in &queries {
            let pending = sources
                .iter()
                .filter(|source| {
                    trace_map
                        .get(&(query.clone(), (*source).clone()))
                        .is_none_or(|r| r.body["state"] == "waiting")
                })
                .cloned()
                .collect::<Vec<_>>();
            let mut wait = 0;
            for trace in search.search(query, &pending, SEARCH_RESULTS_PER_QUERY).await {
                wait = wait.max(trace.retry_after_seconds.unwrap_or(0));
                let r = self.science_record(
                    task,
                    attempt,
                    "search_trace",
                    &format!("{} · {query}", trace.source),
                    &trace,
                    EvidenceKind::Literature,
                    vec![idea_ref.clone(), query_ref.clone()],
                )?;
                let trace_ref = reference(&r);
                self.store.insert_record(&r)?;
                trace_map.insert((query.clone(), trace.source.clone()), r);
                for paper in trace.papers {
                    let identity = paper.doi.clone().unwrap_or_else(|| {
                        format!("{}:{}", json!(paper.source), json!(paper.source_id))
                    });
                    if !papers.insert(identity) {
                        continue;
                    }
                    // The revision-wide pool is bounded; extra hits stay in
                    // the search trace without becoming prior_work records.
                    if work_slots == 0 {
                        continue;
                    }
                    work_slots -= 1;
                    let record = self.science_record(
                        task,
                        attempt,
                        "prior_work",
                        &paper.title,
                        &paper,
                        EvidenceKind::Literature,
                        vec![trace_ref.clone()],
                    )?;
                    work_refs.push(reference(&record));
                    self.store.insert_record(&record)?;
                }
            }
            if wait > 0 {
                return Err(haopaper_literature::search::ServiceWait {
                    message: "文献源限流，保存已完成检索并等待后接续".into(),
                    retry_after_seconds: wait,
                }
                .into());
            }
        }
        let successes = trace_map
            .values()
            .filter(|r| r.body["state"] == "completed")
            .count();
        if successes == 0 {
            bail!("候选全部检索请求失败，不能据此判断没有已发表工作");
        }
        let trace_refs = trace_map.values().map(reference).collect::<Vec<_>>();
        let record=self.science_record(task,attempt,"idea_search","候选联网核查",json!({"idea_ref":idea_ref,"queries":queries,"search_refs":trace_refs,"work_refs":work_refs,"successful_requests":successes,"scope":"metadata_and_available_abstracts"}),EvidenceKind::Literature,trace_refs.into_iter().chain(work_refs).collect())?;
        self.store.complete_task(
            &task.id,
            &attempt.id,
            json!({"search_complete":true}),
            vec![record],
            vec![],
            None,
            usage.clone(),
        )
    }

    /// One targeted literature round driven by the judge's concrete evidence
    /// gaps. Results stay in the same search/prior-work pool the re-debate
    /// reads; nothing here asserts that a gap was actually closed.
    pub(super) async fn gap_search_idea(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let round_ref: ObjectRef =
            serde_json::from_value(task.input["evidence_round_ref"].clone())?;
        let round = self.store.record(&task.project_id, &round_ref)?;
        if round.kind != "evidence_round" || round.body["kind"] != "debate_gap" {
            bail!("定向补证任务必须绑定辩论缺口记录");
        }
        let idea_ref: ObjectRef = serde_json::from_value(round.body["idea_ref"].clone())?;
        let queries = gap_queries_from_value(
            &round.body,
            self.run_caps(task)?.queries_per_idea,
        );
        if queries.is_empty() {
            bail!("证据缺口记录没有可用检索词");
        }
        let settings = self.execution_settings(task, attempt)?;
        let mut keys = BTreeMap::new();
        for service in &settings.services {
            if let Some(reference) = &service.credential_ref {
                if let Ok(key) = self.credentials.get(reference) {
                    keys.insert(service.kind.clone(), key);
                }
            }
        }
        let mut sources = settings
            .services
            .iter()
            .filter(|s| {
                s.enabled
                    && [
                        "crossref",
                        "openalex",
                        "sciverse",
                        "semantic_scholar",
                        "arxiv",
                        "europepmc",
                        "dblp",
                    ]
                    .contains(&s.kind.as_str())
            })
            .map(|s| s.kind.clone())
            .collect::<Vec<_>>();
        if sources.is_empty() {
            sources = vec!["crossref".into(), "arxiv".into()];
        }
        let search = haopaper_literature::search::PaperSearchService::new_with_proxy(
            settings.services,
            keys,
            settings.proxy.url().as_deref(),
        )?;
        let mut trace_map = self
            .store
            .latest_attempt_records(&task.project_id, &attempt.id, "search_trace")?
            .into_iter()
            .map(|r| {
                (
                    (
                        r.body["query"].as_str().unwrap_or("").to_owned(),
                        r.body["source"].as_str().unwrap_or("").to_owned(),
                    ),
                    r,
                )
            })
            .collect::<BTreeMap<_, _>>();
        let previous_work = self.store.stage_records_for_branch(
            &task.project_id,
            "prior_work",
            task.research_revision,
            task.branch_id.as_deref(),
        )?;
        let mut work_slots = MAX_PRIOR_WORK_PER_REVISION.saturating_sub(previous_work.len());
        let mut known_papers = previous_work
            .iter()
            .map(|r| {
                let id = r.body["doi"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("{}:{}", r.body["source"], r.body["source_id"]));
                (id, reference(r))
            })
            .collect::<BTreeMap<_, _>>();
        let mut work_refs = Vec::new();
        for query in &queries {
            let pending = sources
                .iter()
                .filter(|source| {
                    trace_map
                        .get(&(query.clone(), (*source).clone()))
                        .is_none_or(|r| r.body["state"] == "waiting")
                })
                .cloned()
                .collect::<Vec<_>>();
            let mut wait = 0;
            for trace in search.search(query, &pending, SEARCH_RESULTS_PER_QUERY).await {
                wait = wait.max(trace.retry_after_seconds.unwrap_or(0));
                let record = self.science_record(
                    task,
                    attempt,
                    "search_trace",
                    &format!("证据缺口补证 · {} · {query}", trace.source),
                    &trace,
                    EvidenceKind::Literature,
                    vec![round_ref.clone(), idea_ref.clone()],
                )?;
                let trace_ref = reference(&record);
                self.store.insert_record(&record)?;
                trace_map.insert((query.clone(), trace.source.clone()), record);
                for paper in trace.papers {
                    let identity = paper.doi.clone().unwrap_or_else(|| {
                        format!("{}:{}", json!(paper.source), json!(paper.source_id))
                    });
                    if let Some(existing) = known_papers.get(&identity) {
                        if !work_refs.contains(existing) {
                            work_refs.push(existing.clone());
                        }
                        continue;
                    }
                    if work_slots == 0 {
                        continue;
                    }
                    work_slots -= 1;
                    let work = self.science_record(
                        task,
                        attempt,
                        "prior_work",
                        &paper.title,
                        &paper,
                        EvidenceKind::Literature,
                        vec![trace_ref.clone()],
                    )?;
                    let wref = reference(&work);
                    known_papers.insert(identity, wref.clone());
                    work_refs.push(wref);
                    self.store.insert_record(&work)?;
                }
            }
            if wait > 0 {
                return Err(haopaper_literature::search::ServiceWait {
                    message: "补证检索被文献源限流，已完成的结果已保存".into(),
                    retry_after_seconds: wait,
                }
                .into());
            }
        }
        let successes = trace_map
            .values()
            .filter(|r| r.body["state"] == "completed")
            .count();
        if successes == 0 {
            bail!("证据缺口补证检索全部失败，不能据此判断文献情况");
        }
        let trace_refs = trace_map.values().map(reference).collect::<Vec<_>>();
        let mut refs = trace_refs.clone();
        refs.extend(work_refs.iter().cloned());
        let record = self.science_record(
            task,
            attempt,
            "idea_search",
            "证据缺口定向补证检索",
            json!({"idea_ref":idea_ref,"queries":queries,"search_refs":trace_refs,"work_refs":work_refs,"successful_requests":successes,"scope":"metadata_and_available_abstracts","evidence_round_ref":round_ref,"purpose":"debate_gap"}),
            EvidenceKind::Literature,
            refs,
        )?;
        self.store.complete_task(
            &task.id,
            &attempt.id,
            json!({"gap_search_complete":true}),
            vec![record],
            vec![],
            None,
            usage.clone(),
        )
    }

    pub(super) async fn novelty_stage(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let searches = self.store.stage_records_for_branch(
            &task.project_id,
            "idea_search",
            task.research_revision,
            task.branch_id.as_deref(),
        )?;
        // Candidates above the verification cap have no search receipt and
        // must not be reviewed as if they had been checked.
        let ideas = self
            .store
            .stage_records_for_branch(
                &task.project_id,
                "candidate_idea",
                task.research_revision,
                task.branch_id.as_deref(),
            )?
            .into_iter()
            .filter(|idea| {
                searches
                    .iter()
                    .any(|r| r.body["idea_ref"] == json!(reference(idea)))
            })
            .collect::<Vec<_>>();
        let reviews = self.store.stage_records_for_branch(
            &task.project_id,
            "novelty_review",
            task.research_revision,
            task.branch_id.as_deref(),
        )?;
        let children = ideas
            .iter()
            .filter(|idea| {
                !reviews
                    .iter()
                    .any(|r| r.body["idea_ref"] == json!(reference(idea)))
            })
            .map(|idea| {
                self.science_child(
                    task,
                    "idea_novelty",
                    Stage::NoveltyReview,
                    json!({"idea_ref":reference(idea)}),
                )
            })
            .collect::<Vec<_>>();
        if !children.is_empty() {
            self.store
                .defer_to_children(&task.id, &attempt.id, children, usage.clone())?;
            return Ok(());
        }
        let rejected = reviews
            .iter()
            .filter(|r| r.body["status"] == "rejected")
            .count();
        if !reviews.is_empty() && rejected == ideas.len() {
            if task.branch_id.is_none() {
                self.store.set_outcome(
                    &task.run_id,
                    "no_viable_direction",
                    "所有候选均被具体文献核查证据否定",
                )?;
            }
            return self.finish_science_stage(
                task,
                attempt,
                vec![],
                Stage::FinalValidation,
                "本轮未找到可行方向，后续未执行阶段不会被标记通过",
                reviews.iter().map(reference).collect(),
                "novelty reviewers",
                usage,
            );
        }
        self.finish_science_stage(
            task,
            attempt,
            vec![],
            Stage::ModelDebate,
            "候选新颖性、近邻差异与证据缺口已分别记录",
            reviews.iter().map(reference).collect(),
            "novelty reviewers",
            usage,
        )
    }

    pub(super) async fn review_idea_novelty(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let idea_ref: ObjectRef = serde_json::from_value(task.input["idea_ref"].clone())?;
        let idea = self.store.record(&task.project_id, &idea_ref)?;
        let search = self
            .store
            .stage_records_for_branch(
                &task.project_id,
                "idea_search",
                task.research_revision,
                task.branch_id.as_deref(),
            )?
            .into_iter()
            .rev()
            .find(|r| r.body["idea_ref"] == json!(idea_ref))
            .context("候选尚无联网检索结果")?;
        let work_refs: Vec<ObjectRef> = serde_json::from_value(search.body["work_refs"].clone())?;
        let mut works = work_refs
            .iter()
            .map(|r| self.store.latest_record(&task.project_id, &r.id))
            .collect::<Result<Vec<_>>>()?;
        if self
            .prepare_prior_sources(task, attempt, &idea, &works, usage)
            .await?
        {
            return Ok(());
        }
        works = works
            .iter()
            .map(|r| self.store.latest_record(&task.project_id, &r.id))
            .collect::<Result<Vec<_>>>()?;
        let source_states=self.store.stage_records_for_branch(&task.project_id, "prior_work_reading", task.research_revision, task.branch_id.as_deref())?.into_iter()
            .filter(|r|works.iter().any(|w|r.body["work_ref"]["id"]==w.id))
            .map(|r|json!({"title":works.iter().find(|w|r.body["work_ref"]["id"]==w.id).map(|w|w.title.clone()),"state":r.body["state"],"reason":r.body["reason"],"issues":r.body["issues"]})).collect::<Vec<_>>();
        let search_input = json!({"queries":search.body["queries"],"successful_requests":search.body["successful_requests"],"scope":search.body["scope"],"search_refs":search.body["search_refs"]});
        let reply:ScienceReply<NoveltyReview>=self.science_json_checked(task,attempt,Some("literature"),
            "比较当前候选与真实最近邻工作。输出 NoveltyReview：idea_ref，status（unverified/searching/overlap_found/adjacent/possibly_distinct/strongly_distinct_candidate/needs_debate/rejected），comparisons 数组（每项 work_ref、problem、assumptions、model、mechanism、algorithm、objective、dataset、scenario、metric、evidence_scope、overlap、difference，除 work_ref 外为字符串），search_refs，conclusion，missing_evidence 字符串数组，rejection_evidence 引用数组。work_ref 只能逐字复制 works 数组中的 ref，不可使用 context、idea 或 search 自身的 ref；无法对应真实论文的条目写入 missing_evidence。evidence_scope 必须逐字复制对应 work.body.evidence_scope（如 metadata 或 metadata_and_abstract），不得追加标点或解释，也不能将摘要或元数据标为全文。没有近邻比较或缺少关键原文时保留未核查/待补证据，不以一次搜索无结果证明创新。reject 必须有具体反驳依据，服务失败不能作为反驳。",
            json!({"context":self.science_context(task,&["research_context"] )?,"idea":compact_record(&idea),"search":search_input,"works":works.iter().map(comparison_record).collect::<Vec<_>>(),"full_text_acquisition":source_states,"allowed_comparison_sources":works.iter().map(|w|json!({"work_ref":reference(w),"evidence_scope":w.body["evidence_scope"],"title":w.title})).collect::<Vec<_>>()}),&BTreeSet::new(),usage,|value|self.check_novelty_contract(task,&idea_ref,&search,&works,value)).await?;
        let mut refs = self.validate_model_refs(task, &reply.value)?;
        refs.push(reply.trace);
        let record = self.science_record(
            task,
            attempt,
            "novelty_review",
            &format!("{} · 新颖性核查", idea.title),
            reply.value,
            EvidenceKind::Inference,
            refs,
        )?;
        self.store.complete_task(
            &task.id,
            &attempt.id,
            json!({"reviewed":true}),
            vec![record],
            vec![],
            None,
            usage.clone(),
        )
    }

    fn check_novelty_contract(
        &self,
        task: &ResearchTask,
        idea_ref: &ObjectRef,
        search: &Record,
        works: &[Record],
        value: &NoveltyReview,
    ) -> Result<()> {
        if &value.idea_ref != idea_ref {
            bail!("新颖性审查引用了不同候选版本");
        }
        value.validate()?;
        let allowed_searches: Vec<ObjectRef> =
            serde_json::from_value(search.body["search_refs"].clone())?;
        if value
            .search_refs
            .iter()
            .any(|r| !allowed_searches.contains(r))
        {
            bail!("新颖性审查没有引用该候选的实际检索回执");
        }
        for comparison in &value.comparisons {
            if let Some(current) = works.iter().find(|w| {
                w.id == comparison.work_ref.id && w.revision != comparison.work_ref.revision
            }) {
                bail!(
                    "《{}》的当前 works.ref 是对象版本 {}，本次引用的是旧版本 {}；原始检索或读取回执中的旧 work_ref 不能代表后续全文补充。请复制 works.ref 及其 evidence_scope",
                    current.title,
                    current.revision,
                    comparison.work_ref.revision
                );
            }
            let work = works
                .iter()
                .find(|w| reference(w) == comparison.work_ref)
                .context("work_ref 必须选自 works 数组的 ref；上下文、候选与检索索引不是文献，无法定位的已有工作应列为 missing_evidence")?;
            if comparison.evidence_scope
                != work.body["evidence_scope"].as_str().unwrap_or("metadata")
            {
                bail!(
                    "evidence_scope 必须逐字复制该 work.body.evidence_scope，不可追加句号或解释；不可将摘要或元数据提升为全文"
                );
            }
        }
        if value.status == NoveltyStatus::Rejected {
            let mut substantive = false;
            for evidence in &value.rejection_evidence {
                let r = self.store.record(&task.project_id, evidence)?;
                if r.kind == "prior_work"
                    || (r.kind == "evidence_claim" && r.body["quote_located"] == true)
                {
                    substantive = true;
                }
                if r.kind == "search_trace" && r.body["state"] != "completed" {
                    bail!("检索失败不能作为候选淘汰证据");
                }
            }
            if !substantive {
                bail!("候选淘汰缺少真实近邻工作或可定位原文证据");
            }
        }
        Ok(())
    }

    pub(super) async fn debate_stage(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let ideas = self.store.stage_records_for_branch(
            &task.project_id,
            "candidate_idea",
            task.research_revision,
            task.branch_id.as_deref(),
        )?;
        let novelty = self.store.stage_records_for_branch(
            &task.project_id,
            "novelty_review",
            task.research_revision,
            task.branch_id.as_deref(),
        )?;
        let all_sessions = self.store.stage_records_for_branch(
            &task.project_id,
            "debate",
            task.research_revision,
            task.branch_id.as_deref(),
        )?;
        let scope_rejected = self.scope_declined(task)?;
        // A user decision to keep the original scope excludes the out-of-
        // scope candidate from downstream selection while preserving its
        // debate and proposal records for auditability.
        let sessions = if scope_rejected {
            all_sessions
                .iter()
                .cloned()
                .filter(|record| record.body["judgment"]["conforms_to_user_scope"] != false)
                .collect::<Vec<_>>()
        } else {
            all_sessions.clone()
        };
        let eligible = ideas
            .iter()
            .filter(|idea| {
                novelty.iter().any(|n| {
                    n.body["idea_ref"] == json!(reference(idea)) && n.body["status"] != "rejected"
                })
            })
            .collect::<Vec<_>>();
        let children = undebated(&eligible, &all_sessions)
            .into_iter()
            .map(|idea| {
                self.science_child(
                    task,
                    "idea_debate",
                    Stage::ModelDebate,
                    json!({"idea_ref":reference(idea)}),
                )
            })
            .collect::<Vec<_>>();
        if !children.is_empty() {
            self.store
                .defer_to_children(&task.id, &attempt.id, children, usage.clone())?;
            return Ok(());
        }
        let latest = latest_debates(&sessions);
        let survived = latest
            .iter()
            .filter(|s| {
                s.body["formal"] == true
                    && s.body["judgment"]["verdict"] == "survived"
                    && s.body["judgment"]["conforms_to_user_scope"] == true
            })
            .count();
        if survived > 0 {
            return self.finish_science_stage(
                task,
                attempt,
                vec![],
                Stage::IdeaSelection,
                "正式三模型辩论已形成可继续研究的候选，其余意见与缺项保留",
                sessions.iter().map(reference).collect(),
                "three distinct core models",
                usage,
            );
        }
        if !latest.is_empty()
            && latest.iter().all(|s| {
                s.body["judgment"]["verdict"] == "reject"
                    || s.body["judgment"]["verdict"] == "overlap_found"
            })
        {
            if task.branch_id.is_none() {
                self.store.set_outcome(
                    &task.run_id,
                    "no_viable_direction",
                    "合格进入辩论的候选均被正式裁决否定",
                )?;
            }
            return self.finish_science_stage(
                task,
                attempt,
                vec![],
                Stage::FinalValidation,
                "本轮未找到可行方向，保存辩论与否定依据",
                sessions.iter().map(reference).collect(),
                "three distinct core models",
                usage,
            );
        }
        let caps = self.run_caps(task)?;
        // Fast mode spends no gap round and no revision cycle: it keeps the
        // testable core and moves on, disclosing the gaps.
        let fast = caps.evidence_rounds == 0;
        let evidence_round = self.store.stage_records_for_branch(
            &task.project_id,
            "evidence_round",
            task.research_revision,
            task.branch_id.as_deref(),
        )?;
        let gap_rounds = evidence_round
            .iter()
            .filter(|r| r.body["kind"] == "debate_gap")
            .collect::<Vec<_>>();
        let next_round = next_gap_round(&gap_rounds);
        if !fast && next_round <= caps.evidence_rounds {
            let mut children = vec![];
            for (_, session) in evidence_round_candidates(&sessions)? {
                if gap_rounds.iter().any(|r| {
                    r.body["round"] == json!(next_round) && r.body["idea_ref"] == json!(session.idea_ref)
                }) {
                    continue;
                }
                let record = self.science_record(
                    task,
                    attempt,
                    "evidence_round",
                    &format!("第 {next_round} 轮证据缺口定向补证 · {}", session.idea_ref.id),
                    json!({"kind":"debate_gap","round":next_round,"idea_ref":session.idea_ref,"gaps":session.judgment.evidence_gaps,"promising_core":session.judgment.promising_core,"queries":gap_queries(&session)}),
                    EvidenceKind::Inference,
                    sessions
                        .iter()
                        .filter(|r| r.body["idea_ref"] == json!(session.idea_ref))
                        .map(reference)
                        .collect(),
                )?;
                self.store.insert_record(&record)?;
                children.push(self.science_child(
                    task,
                    "idea_gap_search",
                    Stage::LiteratureVerification,
                    json!({"evidence_round_ref":reference(&record),"idea_ref":session.idea_ref}),
                ));
            }
            if !children.is_empty() {
                self.store
                    .defer_to_children(&task.id, &attempt.id, children, usage.clone())?;
                return Ok(());
            }
        } else {
            // The single round is spent: re-debate only the candidates whose gap
            // search finished, then fall through to selection or a provisional
            // direction. A second gap round never starts here.
            let children = gap_rounds
                .iter()
                .filter(|round| !re_debated(&all_sessions, round))
                .map(|round| {
                    self.science_child(
                        task,
                        "idea_debate",
                        Stage::ModelDebate,
                        json!({
                            "idea_ref": round.body["idea_ref"],
                            "evidence_round_ref": reference(round),
                        }),
                    )
                })
                .collect::<Vec<_>>();
            if !children.is_empty() {
                self.store
                    .defer_to_children(&task.id, &attempt.id, children, usage.clone())?;
                return Ok(());
            }
        }
        let reasons = latest
            .iter()
            .map(|s| s.body["judgment"].to_string())
            .collect::<Vec<_>>()
            .join("\n");
        if latest
            .iter()
            .any(|s| s.body["judgment"]["conforms_to_user_scope"] == false)
        {
            let proposal=self.science_record(task,attempt,"scope_change_proposal","候选调整涉及用户目标或限制",json!({"original_brief":self.store.brief_at_revision(&task.project_id,task.research_revision)?,"proposed_changes":reasons,"restart_stage":Stage::IdeaGeneration,"state":"awaiting_user_decision"}),EvidenceKind::Inference,sessions.iter().map(reference).collect())?;
            self.store.insert_record(&proposal)?;
            bail!("辩论提出了涉及用户目标或限制的变更，需先保存用户决定：{reasons}");
        }
        // Nothing survived and the one targeted evidence round is spent (or fast
        // mode does not loop for another round): keep the strongest testable core
        // as a provisional direction instead of dead-ending on the user.
        if next_round > caps.evidence_rounds {
            if let Some(pick) = provisional_pick(&sessions, fast)? {
                let idea = self.store.record(&task.project_id, &pick.idea_ref)?;
                let mut refs = vec![pick.idea_ref.clone()];
                refs.extend(sessions.iter().map(reference));
                refs.sort_by(|a, b| (&a.id, a.revision).cmp(&(&b.id, b.revision)));
                refs.dedup();
                let rationale = if fast {
                    format!(
                        "快速模式首轮辩论未形成通过候选，按可检验核心暂定「{}」为方向；这是暂定方向，不是已验证的创新",
                        idea.title
                    )
                } else {
                    format!(
                        "定向补证后仍无候选通过正式辩论，按可检验核心暂定「{}」为方向；这是暂定方向，不是已验证的创新",
                        idea.title
                    )
                };
                let selection = json!({
                    "primary": pick.idea_ref,
                    "backups": [],
                    "selection_kind": "provisional_after_evidence_round",
                    "status": pick.status,
                    "run_mode": self.run_mode(task)?,
                    "promising_core": pick.core,
                    "evidence_gaps": pick.session.judgment.evidence_gaps,
                    "rationale": rationale,
                    "evidence_refs": refs,
                });
                let record = self.science_record(
                    task,
                    attempt,
                    "selected_topic",
                    "证据不足下的暂定方向",
                    selection,
                    EvidenceKind::Hypothesis,
                    refs.clone(),
                )?;
                let reason = pick.status.clone();
                // 已有未处理的暂定方向时不再重复发卡。
                let pending = self
                    .store
                    .pivot_decisions(&task.project_id)?
                    .into_iter()
                    .any(|d| d.kind == "provisional_direction" && d.status == "pending");
                if !pending {
                    self.store.request_pivot(
                        &format!("provisional-{}", record.id),
                        &task.project_id,
                        "provisional_direction",
                        Some(record.id.clone()),
                        &reason,
                    )?;
                }
                return self.finish_science_stage(
                    task,
                    attempt,
                    vec![record],
                    Stage::TheoryFormulation,
                    &format!("辩论未形成通过候选，已按可检验核心暂定方向继续；{reason}"),
                    refs,
                    "three distinct core models",
                    usage,
                );
            }
        }
        for session in latest
            .iter()
            .filter(|s| s.body["judgment"]["verdict"] == "requires_revision")
        {
            let old_ref: ObjectRef = serde_json::from_value(session.body["idea_ref"].clone())?;
            let old = self.store.record(&task.project_id, &old_ref)?;
            let reply:ScienceReply<CandidateIdea>=self.science_json(task,attempt,Some("proposer"),&format!("根据正式辩论的反驳和必需变化修订候选。在用户原始目标与限制内改变方法或机制，不能修改明确要求。输出完整候选对象。{IDEA_CONTRACT}"),json!({"user_brief":self.store.brief_at_revision(&task.project_id,task.research_revision)?,"previous_idea":compact_record(&old),"debate":compact_record(session)}),&BTreeSet::new(),usage).await?;
            reply.value.validate()?;
            let first_created_at = old.body["first_created_at"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| old.created_at.clone());
            let mut revised = old.clone();
            revised.revision += 1;
            // Keep the first-created timestamp: verification scope ranks carried
            // candidates by creation time, so a revised candidate must not be
            // pushed behind the cap and left unverified.
            revised.attempt_id = Some(attempt.id.clone());
            revised.title = reply.value.title.clone();
            revised.body = json!({"idea":reply.value,"novelty_status":"unverified","revision_reason":session.body["judgment"]["required_changes"],"first_created_at":first_created_at});
            revised.source_refs = vec![old_ref, reference(session), reply.trace];
            self.store.insert_record(&revised)?;
        }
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
            ]
            .map(Into::into),
        );
        self.store.revise_route(
            task,
            attempt,
            Stage::LiteratureVerification,
            &format!("辩论要求补证或修订后重新核查：{reasons}"),
            &sessions.iter().map(reference).collect::<Vec<_>>(),
            &reuse,
            usage.clone(),
        )?;
        Ok(())
    }

    pub(super) async fn debate_idea(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let idea_ref: ObjectRef = serde_json::from_value(task.input["idea_ref"].clone())?;
        let idea = self.store.record(&task.project_id, &idea_ref)?;
        let settings: Settings = match attempt.input.get("_settings") {
            Some(s) => serde_json::from_value(s.clone())?,
            None => self.store.settings()?,
        };
        let mut identities = BTreeMap::new();
        for role in ["proposer", "lead_skeptic", "judge"] {
            let route = settings.resolve_route(&task.project_id, Stage::ModelDebate, Some(role))?;
            identities.insert(
                role.to_owned(),
                BTreeSet::from([settings.model_identity(&route.route.primary, None)?]),
            );
        }
        let primaries = identities
            .values()
            .flat_map(|s| s.iter())
            .collect::<BTreeSet<_>>();
        if primaries.len() != 3 {
            bail!("正式辩论需要为提出者、主反方和裁决者配置三个不同模型");
        }
        let novelty = self
            .store
            .stage_records_for_branch(
                &task.project_id,
                "novelty_review",
                task.research_revision,
                task.branch_id.as_deref(),
            )?
            .into_iter()
            .find(|r| r.body["idea_ref"] == json!(idea_ref))
            .context("没有当前候选版本的新颖性核查")?;
        let review: NoveltyReview = serde_json::from_value(novelty.body.clone())?;
        let evidence = review
            .comparisons
            .iter()
            .map(|c| {
                self.store
                    .record(&task.project_id, &c.work_ref)
                    .map(|r| compact_record(&r))
            })
            .collect::<Result<Vec<_>>>()?;
        // A targeted evidence round re-debates only the inconclusive candidates
        // and only with the search results that round actually produced.
        let mut gap_provenance_refs = vec![];
        let gap_evidence = if task.input["evidence_round_ref"].is_null() {
            json!(null)
        } else {
            let round_ref: ObjectRef =
                serde_json::from_value(task.input["evidence_round_ref"].clone())?;
            let round = self.store.record(&task.project_id, &round_ref)?;
            gap_provenance_refs.push(round_ref.clone());
            let searches = self.store.stage_records_for_branch(
                &task.project_id,
                "idea_search",
                task.research_revision,
                task.branch_id.as_deref(),
            )?;
            let gap_searches = searches
                .iter()
                .filter(|s| {
                    s.body["purpose"] == "debate_gap"
                        && s.body["evidence_round_ref"] == json!(round_ref)
                })
                .cloned()
                .collect::<Vec<_>>();
            let mut materials = vec![];
            let mut seen_work = BTreeSet::new();
            for search in &gap_searches {
                gap_provenance_refs.push(reference(search));
                let work_refs: Vec<ObjectRef> =
                    serde_json::from_value(search.body["work_refs"].clone())?;
                for work_ref in work_refs {
                    if !seen_work.insert(work_ref.id.clone()) {
                        continue;
                    }
                    let work = self.store.latest_record(&task.project_id, &work_ref.id)?;
                    materials.push(compact_record(&work));
                }
            }
            json!({"round":compact_record(&round),"new_source_materials":materials})
        };
        let mut turns = vec![];
        for (role, phase, instruction) in [
            (
                "proposer",
                "proposal",
                "解释机制、数学动机、已有方法不足、贡献假设与可证伪性。",
            ),
            (
                "lead_skeptic",
                "challenge",
                "从近邻工作、数学假设、实验替代解释和工程可行性攻击候选，寻找最强反例；若认为证据不足，须写明缺什么、为何关键及能检验的检索词或最小诊断。",
            ),
            (
                "proposer",
                "response",
                "逐条回应先前反驳。承认未解决问题，不能用改换目标、指标或删除强 baseline 回避反驳。",
            ),
            (
                "lead_skeptic",
                "recheck",
                "重新核对回应是否真正解决问题，保留尚未解决的关键反驳及其证据；仍有证据缺口时给出具体检索词或最小诊断。",
            ),
        ] {
            let exclude = identities
                .iter()
                .filter(|(r, _)| r.as_str() != role)
                .flat_map(|(_, s)| s.iter().cloned())
                .collect::<BTreeSet<_>>();
            let reply:ScienceReply<DebateStatement>=self.science_json(task,attempt,Some(role),&format!("{instruction} 输出 {{\"position\":字符串,\"arguments\":[字符串],\"evidence_refs\":[{{id,revision}}],\"unresolved\":[字符串]}}。"),json!({"user_brief":self.store.brief_at_revision(&task.project_id,task.research_revision)?,"idea":compact_record(&idea),"novelty":compact_record(&novelty),"source_materials":evidence,"gap_evidence":gap_evidence,"turns":turns}),&exclude,usage).await?;
            self.validate_model_refs(task, &reply.value)?;
            identities
                .entry(role.into())
                .or_default()
                .insert(reply.identity.clone());
            turns.push(DebateTurn {
                role: role.into(),
                phase: phase.into(),
                model_identity: reply.identity,
                trace_ref: reply.trace,
                statement: reply.value,
            });
        }
        let exclude = identities
            .iter()
            .filter(|(r, _)| r.as_str() != "judge")
            .flat_map(|(_, s)| s.iter().cloned())
            .collect::<BTreeSet<_>>();
        let judge:ScienceReply<DebateJudgment>=self.science_json(task,attempt,Some("judge"),
            "依据证据、反驳和回应独立裁决。输出 {\"verdict\":\"survived|requires_revision|insufficient_evidence|overlap_found|reject\",\"rationale\":字符串,\"evidence_refs\":[{id,revision}],\"unresolved\":[字符串],\"required_changes\":[字符串],\"conforms_to_user_scope\":bool,\"evidence_gaps\":[{\"gap\":字符串,\"why_it_matters\":字符串,\"closing_probe\":字符串}],\"promising_core\":字符串}。verdict 为 insufficient_evidence 时 evidence_gaps 至少一条，每条写明缺什么、为什么影响判断、以及一条检索词或最小诊断实验；promising_core 写明值得保留并推进的可检验核心。多数赞同不等于证据。重要近邻或核心机制缺证据时应保留不足状态；正常否定也是有效科研结果。",
            json!({"user_brief":self.store.brief_at_revision(&task.project_id,task.research_revision)?,"idea":compact_record(&idea),"novelty":compact_record(&novelty),"source_materials":evidence,"gap_evidence":gap_evidence,"turns":turns}),&exclude,usage).await?;
        self.validate_model_refs(task, &judge.value)?;
        let session = DebateSession {
            idea_ref: idea_ref.clone(),
            turns,
            judge_model: judge.identity,
            judge_trace: judge.trace,
            judgment: judge.value,
            formal: true,
        };
        session.validate()?;
        let mut refs = session
            .turns
            .iter()
            .map(|t| t.trace_ref.clone())
            .collect::<Vec<_>>();
        refs.extend([idea_ref, reference(&novelty), session.judge_trace.clone()]);
        refs.extend(gap_provenance_refs);
        let mut body = serde_json::to_value(&session)?;
        if !task.input["evidence_round_ref"].is_null() {
            // Marks this debate as the re-debate of one targeted gap round.
            body["evidence_round_ref"] = task.input["evidence_round_ref"].clone();
        }
        let record = self.science_record(
            task,
            attempt,
            "debate",
            &format!("{} · 正式辩论", idea.title),
            body,
            EvidenceKind::Inference,
            refs,
        )?;
        self.store.complete_task(
            &task.id,
            &attempt.id,
            json!({"formal":true}),
            vec![record],
            vec![],
            None,
            usage.clone(),
        )
    }

    pub(super) async fn selection_stage(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        #[derive(Deserialize, Serialize)]
        struct Selection {
            primary: ObjectRef,
            backups: Vec<ObjectRef>,
            rationale: String,
            evidence_refs: Vec<ObjectRef>,
        }
        let sessions = self.store.stage_records_for_branch(
            &task.project_id,
            "debate",
            task.research_revision,
            task.branch_id.as_deref(),
        )?;
        let mut eligible = BTreeSet::new();
        for record in &sessions {
            let session: DebateSession = serde_json::from_value(record.body.clone())?;
            session.validate()?;
            if session.judgment.verdict == DebateVerdict::Survived
                && session.judgment.conforms_to_user_scope
            {
                eligible.insert(session.idea_ref);
            }
        }
        let ideas = eligible
            .iter()
            .map(|r| self.store.record(&task.project_id, r))
            .collect::<Result<Vec<_>>>()?;
        if ideas.is_empty() {
            bail!("没有通过正式三模型辩论的候选，不能指定主选题");
        }
        let reply:ScienceReply<Selection>=self.science_json(task,attempt,Some("judge"),
            "从通过正式辩论的候选中选择一个主方向，并按实际情况选择 0—2 个备用方向。综合创新证据、理论、可证伪性、近邻风险、计算可行性、成本和失败价值。不得使用未通过的候选补数。输出 {\"primary\":{id,revision},\"backups\":[{id,revision}],\"rationale\":字符串,\"evidence_refs\":[{id,revision}]}。",
            json!({"context":self.science_context(task,&["research_context"] )?,"eligible_ideas":ideas.iter().map(compact_record).collect::<Vec<_>>(),"debates":sessions.iter().map(compact_record).collect::<Vec<_>>()}),&BTreeSet::new(),usage).await?;
        let selected = std::iter::once(&reply.value.primary)
            .chain(&reply.value.backups)
            .collect::<BTreeSet<_>>();
        if reply.value.backups.len() > 2
            || selected.len() != reply.value.backups.len() + 1
            || selected.iter().any(|r| !eligible.contains(*r))
        {
            bail!("选题包含重复或未通过辩论的方向");
        }
        let mut refs = self.validate_model_refs(task, &reply.value)?;
        refs.push(reply.trace);
        let record = self.science_record(
            task,
            attempt,
            "selected_topic",
            "主选题与备用方向",
            reply.value,
            EvidenceKind::Inference,
            refs,
        )?;
        let gate = vec![reference(&record)];
        self.finish_science_stage(
            task,
            attempt,
            vec![record],
            Stage::TheoryFormulation,
            "主选题来自正式辩论通过的候选，备用位置按实际数量保留",
            gate,
            &reply.identity,
            usage,
        )
    }

    pub(super) async fn evolve_candidate_pilot(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let branch_id = task.branch_id.as_deref().context("候选演化缺少分支")?;
        let branch = self.store.branch(&task.project_id, branch_id)?;
        let pilot = branch.pilot.context("当前分支不是候选试验")?;
        let previous = self.store.record(&task.project_id, &pilot.candidate_ref)?;
        let previous_idea: CandidateIdea = serde_json::from_value(previous.body["idea"].clone())?;
        let feedback_ref: ObjectRef = serde_json::from_value(task.input["feedback_ref"].clone())?;
        let feedback = self.store.record(&task.project_id, &feedback_ref)?;
        if feedback.branch_id.as_deref() != Some(branch_id)
            || feedback.research_revision != task.research_revision
            || feedback.applicability != Applicability::Current
            || !matches!(
                feedback.kind.as_str(),
                "pilot_comparison" | "simulation_review" | "failure_report"
            )
        {
            bail!("候选演化只能使用本分支当前适用的探索反馈");
        }
        self.store.validate_evidence_usage(
            &task.project_id,
            &[pilot.candidate_ref.clone(), feedback_ref.clone()],
        )?;
        let mut visible_feedback = feedback.body.clone();
        if feedback.kind == "pilot_comparison" {
            // The comparison is owned by this branch; its parent result remains in the
            // immutable source graph, not a newly inherited branch input.
            if let Some(body) = visible_feedback.as_object_mut() {
                body.remove("candidate_result");
                body.remove("baseline_result");
            }
        }
        let reply: ScienceReply<CandidateIdea> = self.science_json_checked(
            task, attempt, Some("proposer"),
            &format!("根据给出的探索反馈提出一个后续可证伪候选。解释反馈怎样影响机制，保持用户目标和实验条件；失败回执只说明执行失败，不能当成机制已被反驳。探索比较只是描述性结果，不能宣称统计显著或最终验证。必须在 evidence_refs 中引用原候选和反馈记录；候选仍需重新检索新颖性。{IDEA_CONTRACT}"),
            json!({"previous_idea":compact_record(&previous),"feedback":{"ref":feedback_ref,"kind":feedback.kind,"title":feedback.title,"body":visible_feedback},"context":self.science_context(task,&["research_context","research_limitation"])?}),
            &BTreeSet::new(), usage,
            |idea: &CandidateIdea| {
                idea.validate()?;
                if !idea.evidence_refs.contains(&pilot.candidate_ref) || !idea.evidence_refs.contains(&feedback_ref) {
                    bail!("后续候选必须同时引用原候选和实际反馈");
                }
                if !previous_idea.limitation_refs.is_empty() && idea.limitation_refs.is_empty() {
                    bail!("后续候选必须保留或明确选择其针对的研究瓶颈");
                }
                for reference in &idea.limitation_refs {
                    if self.store.record(&task.project_id, reference)?.kind != "research_limitation" {
                        bail!("后续候选的瓶颈引用必须指向实际瓶颈记录");
                    }
                }
                if idea.new_mechanism.trim() == previous_idea.new_mechanism.trim()
                    && idea.challenged_assumption.trim() == previous_idea.challenged_assumption.trim()
                    && idea.mathematical_core.trim() == previous_idea.mathematical_core.trim() {
                    bail!("后续候选没有说明假设、机制或数学核心的变化");
                }
                Ok(())
            },
        ).await?;
        let mut refs = self.validate_model_refs(task, &reply.value)?;
        refs.extend([
            pilot.candidate_ref.clone(),
            feedback_ref.clone(),
            reply.trace,
        ]);
        refs.sort();
        refs.dedup();
        let record = self.science_record(task, attempt, "candidate_idea", &reply.value.title,
            json!({"idea":reply.value,"origin":"pilot_evolution","parent_candidate_ref":pilot.candidate_ref,
                "feedback_ref":feedback_ref,"novelty_status":"unverified"}),
            EvidenceKind::Hypothesis, refs)?;
        let result_ref = reference(&record);
        self.store.complete_task(
            &task.id,
            &attempt.id,
            json!({"candidate_ref":result_ref,"novelty_status":"unverified"}),
            vec![record],
            vec![],
            None,
            usage.clone(),
        )
    }
}

#[cfg(test)]
mod contract_tests {
    use super::*;
    use haopaper_storage::{CredentialStore, Store};
    use std::sync::Arc;

    #[test]
    fn novelty_comparisons_cannot_use_context_refs_or_promote_metadata_to_full_text() {
        let root = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(root.path().join("workspace")).unwrap());
        let engine = Engine::new(
            store,
            Arc::new(CredentialStore::new(root.path().join("credentials")).unwrap()),
        )
        .unwrap();
        let idea_ref = ObjectRef {
            id: new_id(),
            revision: 1,
        };
        let trace_ref = ObjectRef {
            id: new_id(),
            revision: 1,
        };
        let work = Record {
            id: new_id(),
            project_id: new_id(),
            run_id: None,
            branch_id: None,
            revision: 1,
            research_revision: 1,
            kind: "prior_work".into(),
            title: "Unit test metadata".into(),
            body: json!({"evidence_scope":"metadata"}),
            evidence_kind: EvidenceKind::Literature,
            applicability: Applicability::Current,
            source_refs: vec![],
            attempt_id: None,
            created_at: now(),
        };
        let search = Record {
            body: json!({"search_refs":[trace_ref.clone()]}),
            ..work.clone()
        };
        let task = ResearchTask {
            id: new_id(),
            project_id: work.project_id.clone(),
            run_id: new_id(),
            branch_id: None,
            research_revision: 1,
            stage: Stage::NoveltyReview,
            kind: "idea_novelty".into(),
            status: TaskStatus::Running,
            input: json!({}),
            dependencies: vec![],
            created_at: now(),
            updated_at: now(),
            reason: None,
            attempt_id: None,
        };
        let mut comparison = json!({"work_ref":reference(&work),"evidence_scope":"metadata"});
        for field in [
            "problem",
            "assumptions",
            "model",
            "mechanism",
            "algorithm",
            "objective",
            "dataset",
            "scenario",
            "metric",
            "overlap",
            "difference",
        ] {
            comparison[field] = json!("not established in metadata");
        }
        let mut review:NoveltyReview=serde_json::from_value(json!({"idea_ref":idea_ref,"status":"adjacent","comparisons":[comparison],"search_refs":[trace_ref],"conclusion":"Full text is required before a novelty judgment.","missing_evidence":["full text"],"rejection_evidence":[]})).unwrap();
        assert!(
            engine
                .check_novelty_contract(
                    &task,
                    &idea_ref,
                    &search,
                    std::slice::from_ref(&work),
                    &review
                )
                .is_ok()
        );
        review.comparisons[0].work_ref = idea_ref.clone();
        assert!(
            engine
                .check_novelty_contract(
                    &task,
                    &idea_ref,
                    &search,
                    std::slice::from_ref(&work),
                    &review
                )
                .is_err()
        );
        review.comparisons[0].work_ref = reference(&work);
        review.comparisons[0].evidence_scope = "full_text".into();
        assert!(
            engine
                .check_novelty_contract(&task, &idea_ref, &search, &[work], &review)
                .is_err()
        );
    }

    #[test]
    fn verification_scope_and_queries_are_bounded() {
        let idea = |title: &str, created: &str| Record {
            id: new_id(),
            project_id: new_id(),
            run_id: None,
            branch_id: None,
            revision: 1,
            research_revision: 1,
            kind: "candidate_idea".into(),
            title: title.into(),
            body: json!({}),
            evidence_kind: EvidenceKind::Hypothesis,
            applicability: Applicability::Current,
            source_refs: vec![],
            attempt_id: None,
            created_at: created.into(),
        };
        let (carried, deferred) = split_verification_scope(
            (0..MAX_VERIFIED_IDEAS + 3)
                .map(|i| {
                    idea(
                        &format!("idea-{i}"),
                        &format!("2026-01-01T00:00:{:02}.000Z", i),
                    )
                })
                .collect(),
            RunCaps::FULL.verified_ideas,
        );
        // Fast mode carries fewer candidates into the same code path.
        let (fast_carried, fast_deferred) = split_verification_scope(
            (0..MAX_VERIFIED_IDEAS + 3)
                .map(|i| {
                    idea(
                        &format!("idea-{i}"),
                        &format!("2026-01-01T00:00:{:02}.000Z", i),
                    )
                })
                .collect(),
            RunCaps::FAST.verified_ideas,
        );
        assert_eq!(fast_carried.len(), RunCaps::FAST.verified_ideas);
        assert_eq!(fast_deferred.len(), MAX_VERIFIED_IDEAS + 3 - fast_carried.len());
        assert_eq!(carried.len(), MAX_VERIFIED_IDEAS);
        assert_eq!(
            deferred.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(),
            ["idea-6", "idea-7", "idea-8"]
        );
        // A revision copy re-stamps created_at, but the candidate keeps its
        // first-created rank and must not fall outside the verification cap.
        let mut revised = idea("revised", "2026-01-03T00:00:00.000Z");
        revised.body["first_created_at"] = json!("2026-01-01T00:00:02.500Z");
        let (carried, deferred) = split_verification_scope(vec![
            idea("a", "2026-01-01T00:00:00.000Z"),
            idea("b", "2026-01-01T00:00:01.000Z"),
            revised,
            idea("c", "2026-01-01T00:00:03.000Z"),
            idea("d", "2026-01-01T00:00:04.000Z"),
            idea("e", "2026-01-01T00:00:05.000Z"),
            idea("f", "2026-01-01T00:00:06.000Z"),
        ], RunCaps::FULL.verified_ideas);
        assert!(carried.iter().any(|r| r.title == "revised"));
        assert_eq!(
            deferred.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(),
            ["f"]
        );
        let (carried, deferred) = split_verification_scope(vec![
            idea("only", "2026-01-01T00:00:00.000Z"),
            idea("second", "2026-01-01T00:00:01.000Z"),
        ], RunCaps::FULL.verified_ideas);
        assert_eq!((carried.len(), deferred.len()), (2, 0));

        let queries = bound_queries((0..7).map(|i| format!("q{i}")).collect(), RunCaps::FULL.queries_per_idea);
        assert_eq!(queries.len(), MAX_QUERIES_PER_IDEA);
        assert_eq!(queries.last().map(String::as_str), Some("q3"));
        let fast_queries = bound_queries((0..7).map(|i| format!("q{i}")).collect(), RunCaps::FAST.queries_per_idea);
        assert_eq!(fast_queries.len(), 2);
        assert_eq!(fast_queries.last().map(String::as_str), Some("q1"));

        // Every carried idea gets an equal share of the shared prior-work pool.
        assert_eq!(prior_work_budget(1), MAX_PRIOR_WORK_PER_REVISION);
        assert_eq!(
            prior_work_budget(MAX_VERIFIED_IDEAS),
            MAX_PRIOR_WORK_PER_REVISION.div_ceil(MAX_VERIFIED_IDEAS)
        );
        assert!(
            prior_work_budget(MAX_VERIFIED_IDEAS) > 0
                && prior_work_budget(MAX_VERIFIED_IDEAS) * MAX_VERIFIED_IDEAS
                    >= MAX_PRIOR_WORK_PER_REVISION
        );
    }

    fn debate_record(
        idea_id: &str,
        verdict: &str,
        core: &str,
        probes: &[&str],
        unresolved: usize,
    ) -> Record {
        let gaps = probes
            .iter()
            .map(|probe| json!({"gap":format!("缺少{probe}的证据"),"why_it_matters":"影响判断","closing_probe":probe}))
            .collect::<Vec<_>>();
        Record {
            id: new_id(),
            project_id: new_id(),
            run_id: None,
            branch_id: None,
            revision: 1,
            research_revision: 1,
            kind: "debate".into(),
            title: idea_id.into(),
            body: json!({"idea_ref":{"id":idea_id,"revision":1},"turns":[],"judge_model":"j","judge_trace":{"id":"t","revision":1},"judgment":{"verdict":verdict,"rationale":"r","evidence_refs":[{"id":"e","revision":1}],"unresolved":(0..unresolved).map(|i|format!("u{i}")).collect::<Vec<_>>(),"required_changes":[],"conforms_to_user_scope":true,"evidence_gaps":gaps,"promising_core":core},"formal":true}),
            evidence_kind: EvidenceKind::Inference,
            applicability: Applicability::Current,
            source_refs: vec![],
            attempt_id: None,
            created_at: now(),
        }
    }

    /// The automatic round takes only inconclusive-with-core candidates, one per
    /// candidate, and never more than the cap.
    #[test]
    fn evidence_round_takes_only_promising_inconclusive_candidates() {
        let mut a = debate_record("gap-a", "insufficient_evidence", "核心 A", &["query a"], 1);
        a.created_at = "2026-01-01T00:00:01.000Z".into();
        let mut b = debate_record("gap-b", "insufficient_evidence", "核心 B", &["query b"], 0);
        b.created_at = "2026-01-01T00:00:02.000Z".into();
        let sessions = vec![
            a,
            b,
            debate_record("rejected", "reject", "", &[], 0),
            debate_record("empty-core", "insufficient_evidence", "   ", &[], 0),
            debate_record("no-probe", "insufficient_evidence", "核心", &["  "], 0),
        ];
        let picked = evidence_round_candidates(&sessions).unwrap();
        let ids = picked
            .iter()
            .map(|(_, s)| s.idea_ref.id.clone())
            .collect::<Vec<_>>();
        assert_eq!(ids, ["gap-a", "gap-b"]);
        assert_eq!(gap_queries(&picked[0].1), ["query a"]);
        // Over the cap, the earliest records win and the list stays bounded.
        let many = (0..MAX_EVIDENCE_ROUND_CANDIDATES + 4)
            .map(|i| {
                let mut record =
                    debate_record(&format!("idea-{i}"), "insufficient_evidence", "核心", &["q"], 0);
                record.created_at = format!("2026-01-01T00:00:{i:02}.000Z");
                record
            })
            .collect::<Vec<_>>();
        assert_eq!(
            evidence_round_candidates(&many).unwrap().len(),
            MAX_EVIDENCE_ROUND_CANDIDATES
        );
    }

    /// The round counter is what bounds the loop: it never asks for a second one.
    #[test]
    fn only_one_gap_round_is_ever_planned() {
        let mut first = debate_record("x", "insufficient_evidence", "核心", &["q"], 0);
        first.kind = "evidence_round".into();
        first.body = json!({"kind": "debate_gap", "round": 1});
        assert_eq!(next_gap_round(&[]), 1);
        assert_eq!(next_gap_round(&[&first]), 2);
        assert!(2 > RunCaps::FULL.evidence_rounds);
        assert!(2 > RunCaps::FAST.evidence_rounds);
        // A legacy round without a number still counts as the one round.
        let mut legacy = first.clone();
        legacy.body = json!({"kind": "debate_gap"});
        assert_eq!(next_gap_round(&[&legacy]), 2);
    }

    #[test]
    fn re_debate_is_recorded_once_per_gap_round() {
        let round = debate_record("x", "insufficient_evidence", "核心", &["q"], 0);
        let mut round = round;
        round.kind = "evidence_round".into();
        assert!(!re_debated(&[], &round));
        let mut debate = debate_record("x", "insufficient_evidence", "核心", &["q"], 0);
        debate.body["evidence_round_ref"] = json!(reference(&round));
        assert!(re_debated(std::slice::from_ref(&debate), &round));
        let other = Record {
            id: new_id(),
            ..round.clone()
        };
        assert!(!re_debated(std::slice::from_ref(&debate), &other));
    }

    /// After the round, the strongest testable core becomes a provisional
    /// direction instead of a dead end; a real rejection never does.
    #[test]
    fn provisional_pick_keeps_the_strongest_testable_core() {
        let sessions = vec![
            debate_record("many-unresolved", "insufficient_evidence", "核心一", &["q"], 3),
            debate_record("few-unresolved", "insufficient_evidence", "核心二", &["q"], 1),
        ];
        let pick = provisional_pick(&sessions, false).unwrap().expect("应有暂定方向");
        assert_eq!(pick.idea_ref.id, "few-unresolved");
        assert!(pick.status.starts_with("证据仍不足："));
        assert_eq!(pick.core, "核心二");
        // Full mode does not promote a merely-revisable candidate.
        let revision = vec![debate_record("rev", "requires_revision", "", &[], 0)];
        assert!(provisional_pick(&revision, false).unwrap().is_none());
        assert!(provisional_pick(&revision, true).unwrap().is_some());
        let rejected = vec![debate_record("rej", "reject", "", &[], 0)];
        assert!(provisional_pick(&rejected, true).unwrap().is_none());
    }

    #[test]
    fn comparison_material_has_only_current_work_refs() {
        let old = ObjectRef {
            id: new_id(),
            revision: 3,
        };
        let current = Record {
            id: old.id.clone(),
            project_id: new_id(),
            run_id: None,
            branch_id: None,
            revision: 4,
            research_revision: 5,
            kind: "prior_work".into(),
            title: "verified work".into(),
            body: json!({"evidence_scope":"full_text","full_text":{"work_ref":old,"document_ref":{"id":new_id(),"revision":1},"evidence":[{"ref":{"id":new_id(),"revision":1},"body":{"quote":"an exact quote"}}]}}),
            evidence_kind: EvidenceKind::Literature,
            applicability: Applicability::Current,
            source_refs: vec![],
            attempt_id: None,
            created_at: now(),
        };
        let material = super::comparison_record(&current);
        assert_eq!(material["ref"], json!({"id":current.id,"revision":4}));
        assert!(material["body"]["full_text"].get("work_ref").is_none());
        assert!(material["body"]["full_text"].get("document_ref").is_none());
        assert!(
            material["body"]["full_text"]["evidence"][0]
                .get("ref")
                .is_none()
        );
        assert_eq!(
            material["body"]["full_text"]["evidence"][0]["body"]["quote"],
            "an exact quote"
        );
    }

    #[test]
    fn out_of_scope_debate_counts_as_debated() {
        let base = Record {
            id: new_id(),
            project_id: new_id(),
            run_id: None,
            branch_id: None,
            revision: 1,
            research_revision: 1,
            kind: "candidate_idea".into(),
            title: "idea".into(),
            body: json!({}),
            evidence_kind: EvidenceKind::Inference,
            applicability: Applicability::Current,
            source_refs: vec![],
            attempt_id: None,
            created_at: now(),
        };
        let other = Record {
            id: new_id(),
            ..base.clone()
        };
        let out_of_scope = Record {
            id: new_id(),
            kind: "debate".into(),
            body: json!({"idea_ref":reference(&base),"judgment":{"verdict":"insufficient_evidence","conforms_to_user_scope":false}}),
            ..base.clone()
        };
        assert!(undebated(&[&base], std::slice::from_ref(&out_of_scope)).is_empty());
        let missing = undebated(&[&base, &other], std::slice::from_ref(&out_of_scope));
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].id, other.id);
        assert_eq!(undebated(&[&base], &[]).len(), 1);
    }

    async fn seed_debate_project(
        mode: RunMode,
    ) -> (
        tempfile::TempDir,
        Arc<Store>,
        Arc<Engine>,
        Project,
        Record,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(dir.path().join("workspace")).unwrap());
        let engine = Engine::new(
            Arc::clone(&store),
            Arc::new(CredentialStore::new(dir.path().join("credentials")).unwrap()),
        )
        .unwrap();
        let project: Project = serde_json::from_value(
            store
                .create_project_with_mode(&new_id(), "辩论补证测试", "验证自动补证与暂定方向", mode)
                .unwrap(),
        )
        .unwrap();
        let mut idea = Record {
            id: new_id(),
            project_id: project.id.clone(),
            run_id: Some(project.active_run_id.clone()),
            branch_id: None,
            revision: 1,
            research_revision: 1,
            kind: "candidate_idea".into(),
            title: "自适应尺度估计核心".into(),
            body: json!({"idea":{"title":"自适应尺度估计核心"}}),
            evidence_kind: EvidenceKind::Hypothesis,
            applicability: Applicability::Current,
            source_refs: vec![],
            attempt_id: None,
            created_at: now(),
        };
        store.insert_record(&idea).unwrap();
        let novelty = Record {
            id: new_id(),
            kind: "novelty_review".into(),
            title: "新颖性核查".into(),
            body: json!({"idea_ref":reference(&idea),"status":"needs_debate","comparisons":[],"search_refs":[{"id":"s","revision":1}],"conclusion":"缺同预算对比","missing_evidence":[],"rejection_evidence":[]}),
            evidence_kind: EvidenceKind::Inference,
            ..idea.clone()
        };
        store.insert_record(&novelty).unwrap();
        let mut debate = debate_record(
            &idea.id,
            "insufficient_evidence",
            "在未知脉冲噪声下通过单步尺度统计量消除手工阈值",
            &["impulsive noise sparse recovery adaptive scale"],
            1,
        );
        debate.project_id = project.id.clone();
        debate.run_id = Some(project.active_run_id.clone());
        store.insert_record(&debate).unwrap();
        idea.body["novelty_ref"] = json!(reference(&novelty));
        store
            .control_run(&new_id(), &project.id, RunControl::Resume)
            .unwrap();
        store.admit_projects(1).unwrap();
        let run = store.run(&project.active_run_id).unwrap();
        store.ensure_stage_task(&run, json!({})).unwrap();
        let (t0, a0) = store.claim_task().unwrap().unwrap();
        store
            .complete_task(
                &t0.id,
                &a0.id,
                json!({}),
                vec![],
                vec![GateCheck {
                    name: "setup".into(),
                    passed: true,
                    reason: "test".into(),
                    evidence: vec![reference(&debate)],
                    reviewer: "test".into(),
                }],
                Some(Stage::ModelDebate),
                Usage::default(),
            )
            .unwrap();
        let run = store.run(&project.active_run_id).unwrap();
        store.ensure_stage_task(&run, json!({})).unwrap();
        (dir, store, engine, project, idea)
    }

    #[test]
    fn judge_contract_parses_with_gaps_and_promising_core() {
        let raw = r#"{
            "verdict": "insufficient_evidence",
            "rationale": "与近邻工作相比缺少同算力与未知噪声强度的直接对照",
            "evidence_refs": [{"id": "w1", "revision": 1}],
            "unresolved": ["未知脉冲参数下是否保持无偏"],
            "required_changes": [],
            "conforms_to_user_scope": true,
            "evidence_gaps": [{
                "gap": "缺少同 SNR 下与 Huber-OMP 的对比",
                "why_it_matters": "无法确认增益是否来自阈值机制",
                "closing_probe": "Huber OMP impulsive noise sparse recovery"
            }],
            "promising_core": "使用局部中位数残差动态标定阈值"
        }"#;
        let parsed: DebateJudgment = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.verdict, DebateVerdict::InsufficientEvidence);
        assert!(parsed.has_promising_core());
        let session = DebateSession {
            idea_ref: ObjectRef {
                id: "idea-1".into(),
                revision: 1,
            },
            turns: vec![
                DebateTurn {
                    role: "proposer".into(),
                    phase: "proposal".into(),
                    model_identity: "m1".into(),
                    trace_ref: ObjectRef {
                        id: "t1".into(),
                        revision: 1,
                    },
                    statement: DebateStatement {
                        position: "p".into(),
                        arguments: vec!["a".into()],
                        evidence_refs: vec![],
                        unresolved: vec![],
                    },
                },
                DebateTurn {
                    role: "lead_skeptic".into(),
                    phase: "challenge".into(),
                    model_identity: "m2".into(),
                    trace_ref: ObjectRef {
                        id: "t2".into(),
                        revision: 1,
                    },
                    statement: DebateStatement {
                        position: "c".into(),
                        arguments: vec!["a".into()],
                        evidence_refs: vec![],
                        unresolved: vec![],
                    },
                },
                DebateTurn {
                    role: "proposer".into(),
                    phase: "response".into(),
                    model_identity: "m1".into(),
                    trace_ref: ObjectRef {
                        id: "t3".into(),
                        revision: 1,
                    },
                    statement: DebateStatement {
                        position: "r".into(),
                        arguments: vec!["a".into()],
                        evidence_refs: vec![],
                        unresolved: vec![],
                    },
                },
                DebateTurn {
                    role: "lead_skeptic".into(),
                    phase: "recheck".into(),
                    model_identity: "m2".into(),
                    trace_ref: ObjectRef {
                        id: "t4".into(),
                        revision: 1,
                    },
                    statement: DebateStatement {
                        position: "k".into(),
                        arguments: vec!["a".into()],
                        evidence_refs: vec![],
                        unresolved: vec![],
                    },
                },
            ],
            judge_model: "m3".into(),
            judge_trace: ObjectRef {
                id: "tj".into(),
                revision: 1,
            },
            judgment: parsed,
            formal: true,
        };
        assert!(session.validate().is_ok());
    }

    #[tokio::test]
    async fn debate_stage_runs_one_evidence_round_then_selects_provisional() {
        let (_dir, store, engine, project, idea) = seed_debate_project(RunMode::Full).await;
        // 1. First ModelDebate dispatch -> creates 1 evidence_round + defers idea_gap_search.
        let (task1, attempt1) = store.claim_task().unwrap().unwrap();
        assert_eq!(task1.stage, Stage::ModelDebate);
        let mut usage = Usage::default();
        engine.debate_stage(&task1, &attempt1, &mut usage).await.unwrap();
        let rounds = store
            .stage_records_for_branch(&project.id, "evidence_round", 1, None)
            .unwrap();
        assert_eq!(rounds.len(), 1, "只应创建一轮定向补证记录");
        assert_eq!(rounds[0].body["round"], 1);

        // Complete the deferred idea_gap_search child task.
        let (gap_task, gap_attempt) = store.claim_task().unwrap().unwrap();
        assert_eq!(gap_task.kind, "idea_gap_search");
        store
            .complete_task(
                &gap_task.id,
                &gap_attempt.id,
                json!({"gap_search_complete":true}),
                vec![],
                vec![],
                None,
                Usage::default(),
            )
            .unwrap();

        // 2. Second ModelDebate dispatch -> does NOT start round 2; defers targeted re-debate.
        let (task2, attempt2) = store.claim_task().unwrap().unwrap();
        assert_eq!(task2.stage, Stage::ModelDebate);
        engine.debate_stage(&task2, &attempt2, &mut usage).await.unwrap();
        assert_eq!(
            store
                .stage_records_for_branch(&project.id, "evidence_round", 1, None)
                .unwrap()
                .len(),
            1,
            "补证结束后绝不再开启第二轮补证"
        );
        let (redebate_task, redebate_attempt) = store.claim_task().unwrap().unwrap();
        assert_eq!(redebate_task.kind, "idea_debate");
        assert_eq!(
            redebate_task.input["evidence_round_ref"],
            json!(reference(&rounds[0]))
        );
        let mut redebate = debate_record(
            &idea.id,
            "insufficient_evidence",
            "在未知脉冲噪声下通过单步尺度统计量消除手工阈值",
            &["impulsive noise sparse recovery adaptive scale"],
            1,
        );
        redebate.project_id = project.id.clone();
        redebate.run_id = Some(project.active_run_id.clone());
        redebate.attempt_id = Some(redebate_attempt.id.clone());
        redebate.body["evidence_round_ref"] = json!(reference(&rounds[0]));
        store
            .complete_task(
                &redebate_task.id,
                &redebate_attempt.id,
                json!({"formal":true}),
                vec![redebate],
                vec![],
                None,
                Usage::default(),
            )
            .unwrap();

        // 3. Third ModelDebate dispatch -> still insufficient -> selects provisional direction once.
        let (task3, attempt3) = store.claim_task().unwrap().unwrap();
        assert_eq!(task3.stage, Stage::ModelDebate);
        engine.debate_stage(&task3, &attempt3, &mut usage).await.unwrap();
        assert_eq!(
            store
                .stage_records_for_branch(&project.id, "evidence_round", 1, None)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            store.run(&project.active_run_id).unwrap().stage,
            Stage::TheoryFormulation
        );
        let selected = store
            .stage_records_for_branch(&project.id, "selected_topic", 1, None)
            .unwrap();
        assert_eq!(selected.len(), 1);
        assert_eq!(
            selected[0].body["selection_kind"],
            "provisional_after_evidence_round"
        );
        assert!(
            selected[0].body["status"]
                .as_str()
                .unwrap()
                .starts_with("证据仍不足：")
        );
        let pivots = store.pivot_decisions(&project.id).unwrap();
        assert_eq!(
            pivots
                .iter()
                .filter(|d| d.kind == "provisional_direction" && d.status == "pending")
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn fast_mode_debate_stage_advances_in_one_round_with_provisional_direction() {
        let (_dir, store, engine, project, _) = seed_debate_project(RunMode::Fast).await;
        let (task, attempt) = store.claim_task().unwrap().unwrap();
        let mut usage = Usage::default();
        engine.debate_stage(&task, &attempt, &mut usage).await.unwrap();
        assert!(
            store
                .stage_records_for_branch(&project.id, "evidence_round", 1, None)
                .unwrap()
                .is_empty(),
            "快速模式只辩论一轮，不再起补证轮"
        );
        assert_eq!(
            store.run(&project.active_run_id).unwrap().stage,
            Stage::TheoryFormulation
        );
        let selected = store
            .stage_records_for_branch(&project.id, "selected_topic", 1, None)
            .unwrap();
        assert_eq!(
            selected[0].body["selection_kind"],
            "provisional_after_evidence_round"
        );
        assert_eq!(selected[0].body["run_mode"], "fast");
    }

    #[tokio::test]
    async fn debate_stage_marks_no_viable_direction_when_redebate_rejects() {
        let (_dir, store, engine, project, idea) = seed_debate_project(RunMode::Full).await;
        let (task1, attempt1) = store.claim_task().unwrap().unwrap();
        let mut usage = Usage::default();
        engine.debate_stage(&task1, &attempt1, &mut usage).await.unwrap();
        let rounds = store
            .stage_records_for_branch(&project.id, "evidence_round", 1, None)
            .unwrap();
        let (gt, ga) = store.claim_task().unwrap().unwrap();
        store
            .complete_task(&gt.id, &ga.id, json!({}), vec![], vec![], None, Usage::default())
            .unwrap();
        let (task2, attempt2) = store.claim_task().unwrap().unwrap();
        engine.debate_stage(&task2, &attempt2, &mut usage).await.unwrap();
        let (rt, ra) = store.claim_task().unwrap().unwrap();
        let mut rejected = debate_record(&idea.id, "reject", "", &[], 0);
        rejected.project_id = project.id.clone();
        rejected.run_id = Some(project.active_run_id.clone());
        rejected.attempt_id = Some(ra.id.clone());
        rejected.body["evidence_round_ref"] = json!(reference(&rounds[0]));
        store
            .complete_task(&rt.id, &ra.id, json!({}), vec![rejected], vec![], None, Usage::default())
            .unwrap();
        let (task3, attempt3) = store.claim_task().unwrap().unwrap();
        engine.debate_stage(&task3, &attempt3, &mut usage).await.unwrap();
        let run = store.run(&project.active_run_id).unwrap();
        assert_eq!(run.stage, Stage::FinalValidation);
        assert_eq!(run.outcome.as_deref(), Some("no_viable_direction"));
    }
}
