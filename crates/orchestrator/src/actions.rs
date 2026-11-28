use super::*;

impl Engine {
    pub(crate) fn project_actions(&self, project: &str) -> Result<Value> {
        let archive = self.store.export_snapshot(project)?;
        let run = &archive.run;
        let tasks=archive.tasks.iter().filter(|t|t.research_revision==run.research_revision && matches!(t.status,TaskStatus::Unknown|TaskStatus::Failed|TaskStatus::Running|TaskStatus::Dispatching)).map(|t|json!({"id":t.id,"kind":t.kind,"status":t.status,"reason":t.reason,"branch_id":t.branch_id,"page":"simulation"})).collect::<Vec<_>>();
        let decisions = archive
            .pivot_decisions
            .iter()
            .filter(|d| d.status == "pending")
            .map(|d| json!({"id":d.id,"kind":d.kind,"reason":d.reason,"page":"branches"}))
            .collect::<Vec<_>>();
        let mut latest = std::collections::BTreeMap::<String, &Record>::new();
        for record in &archive.records {
            if latest
                .get(&record.id)
                .is_none_or(|old| old.revision < record.revision)
            {
                latest.insert(record.id.clone(), record);
            }
        }
        let audit = latest
            .values()
            .filter(|r| {
                r.kind == "integrity_report" && r.research_revision == run.research_revision
            })
            .max_by_key(|r| r.created_at.clone());
        let findings = audit
            .and_then(|r| r.body["findings"].as_array())
            .cloned()
            .unwrap_or_default();
        let mut usage = Usage::default();
        for attempt in &archive.attempts {
            usage.add(&attempt.usage);
        }
        let repair = self.store.literature_repair_queue(project)?;
        Ok(
            json!({"project_id":project,"research_revision":run.research_revision,"stage":run.stage,"stage_label":run.stage.label(),"status_label":run.status.label(),"reason":run.reason,"tasks":tasks,"decisions":decisions,"audit_findings":findings,"audit_ref":audit.map(|r|ObjectRef{id:r.id.clone(),revision:r.revision}),"repair_count":repair["failures"].as_array().map(Vec::len).unwrap_or(0),"usage":usage,"next_action":format!("继续后检查「{}」输入与阶段门，执行待运行任务；外部结果未知的任务先核对回执。",run.stage.label())}),
        )
    }
}
