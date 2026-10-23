use haopaper_domain::*;
use haopaper_storage::Store;
use serde_json::json;

fn project(store: &Store, title: &str) -> Project {
    serde_json::from_value(
        store
            .create_project(&new_id(), title, "保留原始研究描述")
            .unwrap(),
    )
    .unwrap()
}
fn backup(store: &Store, project: &Project) -> BackupJob {
    let queued: BackupJob = serde_json::from_value(
        store
            .request_backup(&new_id(), &project.id, None, false)
            .unwrap(),
    )
    .unwrap();
    assert!(store.process_backup().unwrap());
    store
        .backups(&project.id)
        .unwrap()
        .into_iter()
        .find(|b| b.id == queued.id)
        .unwrap()
}

#[test]
fn incremental_materials_survive_source_removal_and_portable_restore() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let a = project(&store, "需要恢复的项目");
    let other = project(&store, "不能进入迁移包的项目");
    let note = store.project_directory(&a.id).unwrap().join("notes.txt");
    std::fs::write(&note, "first").unwrap();
    let export = tempfile::tempdir().unwrap();
    let snapshot = new_id();
    std::fs::write(
        export.path().join("index.html"),
        "<h1>offline research</h1>",
    )
    .unwrap();
    std::fs::write(
        export.path().join("index.json"),
        serde_json::to_vec(&json!({"project_id":a.id,"snapshot_id":snapshot})).unwrap(),
    )
    .unwrap();
    let report = Record {
        id: new_id(),
        project_id: a.id.clone(),
        run_id: Some(a.active_run_id.clone()),
        branch_id: None,
        revision: 1,
        research_revision: 1,
        kind: "research_package".into(),
        title: "External report".into(),
        body: json!({"directory":export.path(),"snapshot_id":snapshot}),
        evidence_kind: EvidenceKind::Inference,
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: None,
        created_at: now(),
    };
    store.insert_record(&report).unwrap();
    let first = store
        .write_artifact(
            &a.id,
            Some(&a.active_run_id),
            1,
            "raw_data",
            "first.csv",
            "text/csv",
            b"seed,value\n7,0.25\n",
            None,
        )
        .unwrap();
    let baseline = backup(&store, &a);
    assert_eq!(baseline.state, "completed");
    let read_manifest = |job: &BackupJob| -> BackupManifest {
        serde_json::from_slice(
            &std::fs::read(
                std::path::Path::new(job.directory.as_ref().unwrap()).join("manifest.json"),
            )
            .unwrap(),
        )
        .unwrap()
    };
    let original_work = read_manifest(&baseline)
        .files
        .into_iter()
        .find(|f| f.path == "notes.txt")
        .unwrap();
    let object = root
        .path()
        .join("backups")
        .join(&a.id)
        .join("objects")
        .join(&first.id)
        .join("r1");
    let modified = std::fs::metadata(&object).unwrap().modified().unwrap();
    let second = store
        .write_artifact(
            &a.id,
            Some(&a.active_run_id),
            1,
            "raw_data",
            "second.csv",
            "text/csv",
            b"seed,value\n8,-0.125\n",
            None,
        )
        .unwrap();
    let incremental = backup(&store, &a);
    assert_eq!(incremental.state, "completed");
    assert_eq!(
        read_manifest(&incremental)
            .files
            .iter()
            .find(|f| f.path == "notes.txt")
            .unwrap()
            .stored_path,
        original_work.stored_path
    );
    std::fs::write(&note, "later").unwrap();
    let changed = backup(&store, &a);
    assert_ne!(
        read_manifest(&changed)
            .files
            .iter()
            .find(|f| f.path == "notes.txt")
            .unwrap()
            .stored_path,
        original_work.stored_path
    );
    assert_eq!(
        std::fs::metadata(&object).unwrap().modified().unwrap(),
        modified,
        "old immutable material must not be recopied"
    );
    std::fs::remove_file(store.artifact_path(&a.id, &first.id).unwrap()).unwrap();
    let portable = root.path().join("research.haopaper");
    store.export_backup(&incremental.id, &portable).unwrap();
    let target = tempfile::tempdir().unwrap();
    let restored = Store::open(target.path()).unwrap();
    restored.restore_project(&new_id(), &portable).unwrap();
    assert_eq!(
        std::fs::read_to_string(restored.project_directory(&a.id).unwrap().join("notes.txt"))
            .unwrap(),
        "first",
        "restoring an earlier point must retain the earlier mutable-file version"
    );
    export.close().unwrap();
    assert!(
        restored
            .export_directory(
                &a.id,
                &ObjectRef {
                    id: report.id,
                    revision: 1
                }
            )
            .unwrap()
            .join("index.html")
            .is_file()
    );
    assert!(restored.project(&other.id).is_err());
    assert_eq!(
        restored.project(&a.id).unwrap().active_run_id,
        a.active_run_id
    );
    assert_eq!(
        std::fs::read(restored.artifact_path(&a.id, &first.id).unwrap()).unwrap(),
        b"seed,value\n7,0.25\n"
    );
    assert_eq!(
        std::fs::read(restored.artifact_path(&a.id, &second.id).unwrap()).unwrap(),
        b"seed,value\n8,-0.125\n"
    );
    assert!(restored.run(&a.active_run_id).unwrap().handed_off);
    assert_eq!(
        restored.run(&a.active_run_id).unwrap().status,
        RunStatus::Paused
    );
    assert!(restored.claim_task().unwrap().is_none());
    assert!(restored.restore_project(&new_id(), &portable).is_err());
    assert!(restored.recovery_state(&a.id).unwrap().unwrap().pending);
}

#[test]
fn missing_materials_and_unavailable_target_never_publish_complete_backup() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let p = project(&store, "缺项备份");
    let artifact = store
        .write_artifact(
            &p.id,
            None,
            1,
            "data",
            "result.json",
            "application/json",
            b"{}",
            None,
        )
        .unwrap();
    let good = backup(&store, &p);
    assert_eq!(good.state, "completed");
    // A new target must establish its own baseline; the first target remains intact.
    let external = tempfile::tempdir().unwrap();
    let mut settings = store.settings().unwrap();
    settings.backup_directory = Some(external.path().to_string_lossy().into());
    store.save_settings(&new_id(), settings).unwrap();
    std::fs::remove_file(store.artifact_path(&p.id, &artifact.id).unwrap()).unwrap();
    let missing = backup(&store, &p);
    assert_eq!(missing.state, "incomplete");
    assert!(!missing.gaps.is_empty());
    assert!(
        std::path::Path::new(&good.directory.unwrap())
            .join("manifest.json")
            .is_file()
    );
    let unavailable = root.path().join("unmounted-disk").join("backups");
    let waiting: BackupJob = serde_json::from_value(
        store
            .request_backup(
                &new_id(),
                &p.id,
                Some(unavailable.to_string_lossy().into()),
                false,
            )
            .unwrap(),
    )
    .unwrap();
    store.process_backup().unwrap();
    let jobs = store.backups(&p.id).unwrap();
    let job = jobs.iter().find(|j| j.id == waiting.id).unwrap();
    assert_eq!(job.state, "waiting");
    assert!(job.error.is_some());
    assert!(!unavailable.exists());
    store
        .control_backup(&new_id(), &waiting.id, "cancel")
        .unwrap();
    assert!(!store.process_backup().unwrap());
}

#[test]
fn restoration_keeps_unknown_attempt_identity_and_usage_without_dispatch() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let p = project(&store, "在途恢复");
    store
        .control_run(&new_id(), &p.id, RunControl::Start)
        .unwrap();
    let run = store.admit_projects(1).unwrap().remove(0);
    store.ensure_stage_task(&run, json!({})).unwrap();
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    store
        .set_external_receipt(
            &attempt.id,
            &json!({"service":"mineru","jobs":[{"batch_id":"original-batch"}]}),
        )
        .unwrap();
    store
        .fail_task(
            &task.id,
            &attempt.id,
            "test interruption",
            true,
            Usage {
                model_calls: 3,
                input_tokens: 120,
                output_tokens: 40,
                remote_jobs: 0,
                compute_seconds: 0.0,
            },
        )
        .unwrap();
    let point = backup(&store, &p);
    assert_eq!(point.state, "incomplete");
    let target = tempfile::tempdir().unwrap();
    let restored = Store::open(target.path()).unwrap();
    restored
        .restore_project(&new_id(), std::path::Path::new(&point.directory.unwrap()))
        .unwrap();
    let restored_attempt = restored.attempt(&attempt.id).unwrap();
    assert_eq!(restored_attempt.status, TaskStatus::Unknown);
    assert_eq!(restored_attempt.task_id, task.id);
    assert_eq!(restored_attempt.usage.model_calls, 3);
    assert_eq!(
        restored.run(&p.active_run_id).unwrap().usage.input_tokens,
        120
    );
    assert!(
        restored_attempt
            .external_id
            .unwrap()
            .contains("original-batch")
    );
    assert!(restored.claim_parse_recovery().unwrap().is_none());
    assert!(restored.admit_projects(2).unwrap().is_empty());
    restored
        .finish_recovery(
            &new_id(),
            &p.id,
            &json!({"fixture":"storage activation only"}),
        )
        .unwrap();
    let recovered = restored.run(&p.active_run_id).unwrap();
    assert_eq!(recovered.owner_id, restored.instance_id);
    assert_eq!(recovered.owner_generation, 2);
    assert_eq!(recovered.usage.model_calls, 3);
    assert_eq!(recovered.status, RunStatus::Blocked);
}
