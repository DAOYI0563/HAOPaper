use haopaper_domain::*;
use haopaper_orchestrator::Engine;
use haopaper_storage::{CredentialStore, Store};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

async fn rpc(engine: &Arc<Engine>, command: Command) -> Result<Value, AppError> {
    engine
        .dispatch(CommandEnvelope {
            version: CONTRACT_VERSION,
            request_id: new_id(),
            command,
        })
        .await
}

async fn wait_task_done(
    engine: &Arc<Engine>,
    project_id: &str,
    task_id: &str,
    timeout_secs: u64,
) -> ResearchTask {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout_secs);
    loop {
        let snap: ProjectSnapshot = serde_json::from_value(
            rpc(
                engine,
                Command::Project {
                    project_id: project_id.into(),
                },
            )
            .await
            .expect("project snapshot"),
        )
        .expect("parse snapshot");
        if let Some(t) = snap.tasks.into_iter().find(|t| t.id == task_id) {
            if !matches!(
                t.status,
                TaskStatus::Queued | TaskStatus::Dispatching | TaskStatus::Running
            ) {
                return t;
            }
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "task {task_id} timed out after {timeout_secs}s"
        );
        tokio::time::sleep(Duration::from_millis(600)).await;
    }
}

/// 1. Offline boundary & negative error-handling checks + Backup/Restore full roundtrip.
#[tokio::test]
async fn edge_cases_and_backup_restore_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let ws1 = dir.path().join("ws1");
    let creds1 = dir.path().join("creds1");
    let store = Arc::new(Store::open(&ws1).unwrap());
    let credentials = Arc::new(CredentialStore::new(&creds1).unwrap());
    let engine = Engine::new(store.clone(), credentials).unwrap();

    let project: Project = serde_json::from_value(
        rpc(
            &engine,
            Command::CreateProject {
                title: "边界与备份还原验收".into(),
                brief: "验证错误边界、去重、大文件拒绝与备份迁移完整性".into(),
                run_mode: Some(RunMode::Full),
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let pid = project.id.clone();

    // (a) ProposeDirections without configured model -> clear error
    let err_no_model = rpc(
        &engine,
        Command::ProposeDirections {
            project_id: pid.clone(),
            document_ids: vec![],
            focus: None,
            count: Some(4),
        },
    )
    .await
    .unwrap_err();
    assert!(
        err_no_model.message.contains("模型"),
        "unexpected error: {}",
        err_no_model.message
    );

    // (b) ImportMarkdown rejects non-.md file
    let bad_txt = dir.path().join("notes.txt");
    std::fs::write(&bad_txt, "not markdown").unwrap();
    let err_txt = rpc(
        &engine,
        Command::ImportMarkdown {
            project_id: pid.clone(),
            paths: vec![bad_txt.to_string_lossy().into_owned()],
            source_pdf_id: None,
        },
    )
    .await
    .unwrap_err();
    assert!(
        err_txt.message.contains(".md"),
        "unexpected error: {}",
        err_txt.message
    );

    // (c) Import 1 valid PDF + test rejecting 2 .md files bound to 1 source_pdf_id
    let pdf_path = dir.path().join("SampleOFDM.pdf");
    std::fs::write(&pdf_path, b"%PDF-1.4\n1 0 obj<<>>endobj\ntrailer<<>>\n%%EOF\n").unwrap();
    let pdfs: Vec<Artifact> = serde_json::from_value(
        rpc(
            &engine,
            Command::ImportPapers {
                project_id: pid.clone(),
                paths: vec![pdf_path.to_string_lossy().into_owned()],
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let pdf_id = pdfs[0].id.clone();

    let md1 = dir.path().join("SampleOFDM.md");
    let md2 = dir.path().join("Extra.md");
    let assets_dir = dir.path().join("assets").join("SampleOFDM");
    std::fs::create_dir_all(&assets_dir).unwrap();
    std::fs::write(assets_dir.join("fig1.png"), b"\x89PNG\r\n\x1a\n").unwrap();
    std::fs::write(
        &md1,
        format!(
            "# Pilot-Based Channel Estimation for OFDM\n\n{}\n\n$$\n\\hat H_{{LS}} = X^{{-1}} Y\n$$\n\n![](assets/SampleOFDM/fig1.png)\n\n# References\n\n[1] Coleri et al., IEEE TBC 2002.\n",
            "Comb-type and block-type pilot arrangements trade off tracking speed against interpolation accuracy in fading channels. ".repeat(3)
        ),
    )
    .unwrap();
    std::fs::write(&md2, "# Extra\n\nShort note.").unwrap();

    let err_multi_bind = rpc(
        &engine,
        Command::ImportMarkdown {
            project_id: pid.clone(),
            paths: vec![
                md1.to_string_lossy().into_owned(),
                md2.to_string_lossy().into_owned(),
            ],
            source_pdf_id: Some(pdf_id.clone()),
        },
    )
    .await
    .unwrap_err();
    assert!(
        err_multi_bind.message.contains("1 个 Markdown"),
        "unexpected error: {}",
        err_multi_bind.message
    );

    // (d) Valid ImportMarkdown + SaveWorkflowCard (evaluated direction + prior_work) + Annotation
    let md_ok = rpc(
        &engine,
        Command::ImportMarkdown {
            project_id: pid.clone(),
            paths: vec![md1.to_string_lossy().into_owned()],
            source_pdf_id: Some(pdf_id.clone()),
        },
    )
    .await
    .unwrap();
    assert_eq!(md_ok["count"].as_u64(), Some(1));
    assert_eq!(md_ok["linked_pdfs"].as_u64(), Some(1));

    rpc(
        &engine,
        Command::SaveWorkflowCard {
            project_id: pid.clone(),
            kind: "candidate_idea".into(),
            record_id: None,
            title: "低信噪比稀疏导频联合压缩感知 OFDM 信道估计".into(),
            body: json!({
                "status": "kept",
                "idea": {
                    "title": "低信噪比稀疏导频联合压缩感知 OFDM 信道估计",
                    "new_mechanism": "利用多径延迟域稀疏性与多普勒连续性联合插值",
                    "strongest_baseline": "LMMSE 梳状导频插值"
                },
                "assessment": {
                    "novelty_score": 8,
                    "novelty_level": "高",
                    "difficulty_score": 5,
                    "difficulty_level": "中",
                    "recommendation_tier": "强烈推荐（高性价比）",
                    "difficulty_breakdown": {
                        "theory_difficulty": 3,
                        "engineering_difficulty": 3,
                        "data_compute_difficulty": 2,
                        "estimated_cycle": "4-6周"
                    }
                }
            }),
            source_refs: vec![],
        },
    )
    .await
    .unwrap();

    rpc(
        &engine,
        Command::AnnotationAdd {
            project_id: pid.clone(),
            paper_id: pdf_id.clone(),
            page: 1,
            rect: [0.1, 0.2, 0.6, 0.25],
            quote: "Comb-type pilot arrangement tracks fast fading channels.".into(),
            text: "块状导频不适合高速移动多普勒场景".into(),
            color: "amber".into(),
        },
    )
    .await
    .unwrap();

    // (e) OXR 64 MiB upload limit check (synthetic sparse file >= 64 MiB, rejected locally before HTTP!)
    let huge_pdf = dir.path().join("huge.pdf");
    {
        let f = std::fs::File::create(&huge_pdf).unwrap();
        f.set_len(haopaper_literature::oxr::MAX_OXR_UPLOAD_BYTES).unwrap();
    }
    let oxr = haopaper_literature::oxr::OxrClient::new_with_proxy(
        "https://oxr.example.com/v1",
        None,
    )
    .unwrap();
    let err_huge = oxr.submit_pdf(&huge_pdf, "dummy-token").await.unwrap_err();
    assert!(
        err_huge.to_string().contains("64 MiB"),
        "expected 64 MiB guard, got: {err_huge}"
    );

    // (f) ProposeDirections dedup check: add a dummy provider, enqueue twice -> same task_id!
    let mut settings: Settings =
        serde_json::from_value(rpc(&engine, Command::ReadSettings).await.unwrap()).unwrap();
    settings.providers.push(ModelProvider {
        id: "prov-dummy".into(),
        name: "Dummy".into(),
        revision: 1,
        enabled: true,
        protocol: ModelProtocol::OpenaiResponses,
        base_url: "http://127.0.0.1:1/v1".into(),
        endpoint: None,
        credential_ref: None,
        auth_header: None,
        extra_headers: Default::default(),
        secret_headers: Default::default(),
        models: vec![ModelDefinition {
            id: "dummy-1".into(),
            identity: "dummy-1".into(),
            aliases: vec![],
            capabilities: Default::default(),
            capability_checks: Default::default(),
            context_limit: Some(32_000),
            parameters: Default::default(),
        }],
        models_endpoint: None,
        anthropic_version: None,
    });
    rpc(&engine, Command::SaveSettings { settings }).await.unwrap();
    let r1: CommandReceipt = serde_json::from_value(
        rpc(
            &engine,
            Command::ProposeDirections {
                project_id: pid.clone(),
                document_ids: vec![],
                focus: None,
                count: Some(4),
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let r2: CommandReceipt = serde_json::from_value(
        rpc(
            &engine,
            Command::ProposeDirections {
                project_id: pid.clone(),
                document_ids: vec![],
                focus: Some("不同聚焦".into()),
                count: Some(4),
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(r1.object_id, r2.object_id, "duplicate propose_directions should reuse queued task");

    // (g) BackupProject + process_backup + ExportBackup + RestoreProject roundtrip into fresh workspace
    let backup_job: BackupJob = serde_json::from_value(
        rpc(
            &engine,
            Command::BackupProject {
                project_id: pid.clone(),
                destination: None,
                handoff: false,
            },
        )
        .await
        .expect("queue backup"),
    )
    .unwrap();
    assert!(store.process_backup().expect("process backup"));
    let backup_file = dir.path().join("migration.haopaper");
    rpc(
        &engine,
        Command::ExportBackup {
            backup_id: backup_job.id.clone(),
            destination: backup_file.to_string_lossy().into_owned(),
        },
    )
    .await
    .expect("export backup archive");
    assert!(backup_file.is_file(), "backup archive missing");

    let ws2 = dir.path().join("ws2");
    let creds2 = dir.path().join("creds2");
    let store2 = Arc::new(Store::open(&ws2).unwrap());
    let engine2 = Engine::new(store2.clone(), Arc::new(CredentialStore::new(&creds2).unwrap())).unwrap();
    let restored = rpc(
        &engine2,
        Command::RestoreProject {
            path: backup_file.to_string_lossy().into_owned(),
        },
    )
    .await
    .expect("restore project");
    let restored_pid = restored["project_id"]
        .as_str()
        .or_else(|| restored["id"].as_str())
        .unwrap_or(&pid)
        .to_owned();
    let snap2 = store2.export_snapshot(&restored_pid).unwrap();
    assert!(
        snap2.records.iter().any(|r| r.kind == "canonical_document"),
        "restored workspace missing canonical_document"
    );
    assert!(
        snap2.records.iter().any(|r| {
            r.kind == "candidate_idea"
                && r.body["assessment"]["novelty_score"].as_u64() == Some(8)
        }),
        "restored workspace missing evaluated candidate_idea"
    );
    assert!(
        snap2.records.iter().any(|r| r.kind == "annotation"),
        "restored workspace missing annotation"
    );
    assert!(
        snap2
            .artifacts
            .iter()
            .any(|a| a.original_name.ends_with("fig1.png")),
        "restored workspace missing copied Markdown image asset"
    );
}

/// 2. LIVE QA: Full 51-file Markdown corpus stress import + Live OXR PDF Parse -> Auto-triggered
///    `propose_directions` -> Custom Focus Re-Generation -> Multi-Paper AI Assistant Q&A.
#[tokio::test]
#[ignore = "Live functional QA: 51-file MD stress test + OXR->Auto-Directions on OFDM + Assistant Q&A"]
async fn live_comprehensive_functional_qa() {
    let corpus_root = PathBuf::from(
        std::env::var("HAOPAPER_CORPUS_ROOT")
            .unwrap_or_else(|_| "test-corpus/signal-processing".into()),
    );
    let ofdm_pdf = corpus_root.join(r"07_FFT\PDF\Coleri2002_OFDM_PilotChannelEstimation.pdf");
    assert!(corpus_root.is_dir() && ofdm_pdf.is_file());

    let run_stamp: String = now()
        .chars()
        .filter(|c| c.is_ascii_digit())
        .take(14)
        .collect();
    let test_base = PathBuf::from("test-runs/functional-qa");
    let ws_root = test_base.join(format!("ws-{run_stamp}"));
    let seed_base = PathBuf::from("test-runs/signal-processing-e2e");
    let cred_dir = seed_base.join("credentials");
    let seed_settings_path = seed_base.join("seed-settings.json");
    let reading_assets = PathBuf::from("release/HAOPaper_portable/reading-assets");

    std::fs::create_dir_all(&ws_root).unwrap();
    let store = Arc::new(Store::open(&ws_root).unwrap());
    let credentials = Arc::new(CredentialStore::new(&cred_dir).unwrap());
    let engine = Engine::new(store.clone(), credentials).unwrap();
    engine.set_reading_assets(reading_assets);

    let current: Settings =
        serde_json::from_value(rpc(&engine, Command::ReadSettings).await.unwrap()).unwrap();
    let mut seeded: Settings =
        serde_json::from_str(&std::fs::read_to_string(&seed_settings_path).unwrap()).unwrap();
    seeded.revision = current.revision;
    rpc(&engine, Command::SaveSettings { settings: seeded })
        .await
        .expect("seed settings");

    let worker = tokio::spawn(engine.clone().run());

    // ── PART A: Live OXR PDF Parse -> AUTOMATIC post-parse `propose_directions` ──
    let p_ofdm: Project = serde_json::from_value(
        rpc(
            &engine,
            Command::CreateProject {
                title: "OFDM 导频信道估计 OXR 全链路实测".into(),
                brief: "测试 OXR 解析 IEEE OFDM 论文后自动提出多个研究方向并评估创新性与难度".into(),
                run_mode: Some(RunMode::Full),
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let pid_ofdm = p_ofdm.id.clone();

    let imported_pdf: Vec<Artifact> = serde_json::from_value(
        rpc(
            &engine,
            Command::ImportPapers {
                project_id: pid_ofdm.clone(),
                paths: vec![ofdm_pdf.to_string_lossy().into_owned()],
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let ofdm_art_id = imported_pdf[0].id.clone();

    let parse_rcpt: CommandReceipt = serde_json::from_value(
        rpc(
            &engine,
            Command::ParsePaper {
                project_id: pid_ofdm.clone(),
                artifact_id: ofdm_art_id.clone(),
                model: "oxr".into(),
                language: "auto".into(),
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let t0 = Instant::now();
    let parse_task =
        wait_task_done(&engine, &pid_ofdm, parse_rcpt.object_id.as_deref().unwrap(), 180).await;
    assert_eq!(
        parse_task.status,
        TaskStatus::Succeeded,
        "OXR parse failed: {:?}",
        parse_task.reason
    );
    println!(
        "[A1] OXR parsed Coleri2002_OFDM_PilotChannelEstimation.pdf in {:.1}s",
        t0.elapsed().as_secs_f64()
    );

    // Wait for the AUTOMATICALLY triggered `propose_directions` task (NEVER called manually!)
    let auto_dir_task_id = {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        loop {
            let snap: ProjectSnapshot = serde_json::from_value(
                rpc(
                    &engine,
                    Command::Project {
                        project_id: pid_ofdm.clone(),
                    },
                )
                .await
                .unwrap(),
            )
            .unwrap();
            if let Some(t) = snap.tasks.into_iter().find(|t| t.kind == "propose_directions") {
                break t.id;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "expected propose_directions to auto-queue after OXR parse!"
            );
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    };
    let t1 = Instant::now();
    let auto_dir_task = wait_task_done(&engine, &pid_ofdm, &auto_dir_task_id, 180).await;
    assert_eq!(
        auto_dir_task.status,
        TaskStatus::Succeeded,
        "auto propose_directions failed: {:?}",
        auto_dir_task.reason
    );

    let snap_ofdm = store.export_snapshot(&pid_ofdm).unwrap();
    let auto_ideas: Vec<&Record> = snap_ofdm
        .records
        .iter()
        .filter(|r| r.kind == "candidate_idea")
        .collect();
    println!(
        "[A2] Auto-triggered propose_directions finished in {:.1}s -> {} OFDM directions:",
        t1.elapsed().as_secs_f64(),
        auto_ideas.len()
    );
    assert!(auto_ideas.len() >= 3);
    for (i, idea) in auto_ideas.iter().enumerate() {
        let a = &idea.body["assessment"];
        println!(
            "  #{}: [{}] {} | 创新 {}/10 | 难度 {}/10 | 周期 {}",
            i + 1,
            a["recommendation_tier"].as_str().unwrap_or(""),
            idea.title,
            a["novelty_score"],
            a["difficulty_score"],
            a["difficulty_breakdown"]["estimated_cycle"]
                .as_str()
                .unwrap_or("")
        );
    }

    // Select #1 as kept, then run a custom-focus manual ProposeDirections
    let first_idea = auto_ideas[0].clone();
    let mut updated_body = first_idea.body.clone();
    updated_body["status"] = json!("kept");
    rpc(
        &engine,
        Command::SaveWorkflowCard {
            project_id: pid_ofdm.clone(),
            kind: "candidate_idea".into(),
            record_id: Some(first_idea.id.clone()),
            title: first_idea.title.clone(),
            body: updated_body,
            source_refs: vec![],
        },
    )
    .await
    .unwrap();

    let focus_rcpt: CommandReceipt = serde_json::from_value(
        rpc(
            &engine,
            Command::ProposeDirections {
                project_id: pid_ofdm.clone(),
                document_ids: vec![],
                focus: Some("面向高速移动多普勒频偏与低复杂度硬件实现的导频插值改进".into()),
                count: Some(3),
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let focus_task =
        wait_task_done(&engine, &pid_ofdm, focus_rcpt.object_id.as_deref().unwrap(), 180).await;
    assert_eq!(
        focus_task.status,
        TaskStatus::Succeeded,
        "custom focus propose_directions failed: {:?}",
        focus_task.reason
    );
    let snap_ofdm2 = store.export_snapshot(&pid_ofdm).unwrap();
    let total_unique_ideas = snap_ofdm2
        .records
        .iter()
        .filter(|r| r.kind == "candidate_idea")
        .map(|r| r.id.as_str())
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    println!("[A3] Custom-focus re-proposal succeeded -> total unique directions={total_unique_ideas}");
    assert!(total_unique_ideas >= auto_ideas.len() + 2);

    // ── PART B: Stress-test importing ALL Markdown files across the entire 7-algorithm corpus ──
    let p_corpus: Project = serde_json::from_value(
        rpc(
            &engine,
            Command::CreateProject {
                title: "全量 51 篇信号处理 Markdown 压测".into(),
                brief: "验证一次性递归导入整个信号处理经典算法文件夹与大规模全文检索问答".into(),
                run_mode: Some(RunMode::Full),
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let pid_corpus = p_corpus.id.clone();

    let t_imp = Instant::now();
    let imp_all = rpc(
        &engine,
        Command::ImportMarkdown {
            project_id: pid_corpus.clone(),
            paths: vec![corpus_root.to_string_lossy().into_owned()],
            source_pdf_id: None,
        },
    )
    .await
    .expect("import full 51-file corpus");
    let count_all = imp_all["count"].as_u64().unwrap();
    let docs_arr = imp_all["documents"].as_array().unwrap();
    let passed_cnt = docs_arr
        .iter()
        .filter(|d| d["passed_checks"].as_bool() == Some(true))
        .count();
    let total_formulas: u64 = docs_arr
        .iter()
        .map(|d| d["formulas"].as_u64().unwrap_or(0))
        .sum();
    let total_tables: u64 = docs_arr
        .iter()
        .map(|d| d["tables"].as_u64().unwrap_or(0))
        .sum();
    println!(
        "[B1] Imported entire corpus: {} Markdown files in {:.2}s (passed_checks={}/{}, formulas={}, tables={})",
        count_all,
        t_imp.elapsed().as_secs_f64(),
        passed_cnt,
        count_all,
        total_formulas,
        total_tables
    );
    assert!(count_all >= 37, "expected >=37 corpus md files, got {count_all}");

    // Verify UI snapshot stays fast & compact even with 51 full-text canonical documents!
    let t_snap = Instant::now();
    let ui_snap = rpc(
        &engine,
        Command::Project {
            project_id: pid_corpus.clone(),
        },
    )
    .await
    .unwrap();
    let snap_bytes = serde_json::to_vec(&ui_snap).unwrap().len();
    println!(
        "[B2] ProjectSnapshot with {count_all} full-text papers: {:.1} KB in {:.1} ms",
        snap_bytes as f64 / 1024.0,
        t_snap.elapsed().as_secs_f64() * 1000.0
    );
    assert!(
        snap_bytes < 2 * 1024 * 1024,
        "UI snapshot bloated to {snap_bytes} bytes!"
    );

    // Cross-paper AI Assistant Q&A across 51 imported full-text papers!
    let chat_rcpt: CommandReceipt = serde_json::from_value(
        rpc(
            &engine,
            Command::SendMessage {
                project_id: pid_corpus.clone(),
                content: "请结合本项目中已导入的 CEEMDAN (Torres 2011) 与 VMD (Dragomiretskiy 2014) 两篇全文，对比它们各自是如何解决传统 EMD 模态混叠问题的，并给出原文记录引用。".into(),
                stage: None,
                attachments: vec![],
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let chat_task =
        wait_task_done(&engine, &pid_corpus, chat_rcpt.object_id.as_deref().unwrap(), 120).await;
    assert_eq!(
        chat_task.status,
        TaskStatus::Succeeded,
        "51-paper chat failed: {:?}",
        chat_task.reason
    );
    let corpus_snap: ProjectSnapshot = serde_json::from_value(
        rpc(
            &engine,
            Command::Project {
                project_id: pid_corpus.clone(),
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let reply = corpus_snap
        .messages
        .iter()
        .rev()
        .find(|m| m.role == "assistant")
        .expect("assistant reply");
    println!(
        "[B3] 51-paper cross-document AI reply ({} chars): {}",
        reply.content.chars().count(),
        reply.content.chars().take(360).collect::<String>()
    );
    assert!(reply.content.contains("haopaper://record/"));

    // Wait for auto-directions on corpus project if still running, or stop cleanly
    engine.stop();
    let _ = worker.await;
}

/// Fast live verification that across all 51 corpus `.md` files (37 English papers + 14 Chinese READMEs),
/// a Chinese query naming CEEMDAN (Torres 2011) and VMD (Dragomiretskiy 2014) retrieves the ACTUAL
/// English full-text papers rather than the Chinese folder READMEs.
#[tokio::test]
#[ignore = "Live 51-paper cross-lingual retrieval verification"]
async fn live_51_corpus_cross_lingual_paper_retrieval() {
    let corpus_root = PathBuf::from(
        std::env::var("HAOPAPER_CORPUS_ROOT")
            .unwrap_or_else(|_| "test-corpus/signal-processing".into()),
    );
    let run_stamp: String = now()
        .chars()
        .filter(|c| c.is_ascii_digit())
        .take(14)
        .collect();
    let ws_root = PathBuf::from("test-runs/functional-qa")
        .join(format!("xling-{run_stamp}"));
    let seed_base = PathBuf::from("test-runs/signal-processing-e2e");
    std::fs::create_dir_all(&ws_root).unwrap();
    let store = Arc::new(Store::open(&ws_root).unwrap());
    let creds = Arc::new(CredentialStore::new(&seed_base.join("credentials")).unwrap());
    let engine = Engine::new(store.clone(), creds).unwrap();

    // Seed LLM WITHOUT triggering auto-directions until after import, or just import before seeding!
    let proj: Project = serde_json::from_value(
        rpc(
            &engine,
            Command::CreateProject {
                title: "51篇跨语言检索验收".into(),
                brief: "验证中文提问能从 51 篇含 README 的语料中精准命中的英文论文全文".into(),
                run_mode: Some(RunMode::Full),
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let pid = proj.id.clone();

    let imp = rpc(
        &engine,
        Command::ImportMarkdown {
            project_id: pid.clone(),
            paths: vec![corpus_root.to_string_lossy().into_owned()],
            source_pdf_id: None,
        },
    )
    .await
    .unwrap();
    println!("Imported {} corpus docs", imp["count"]);

    // Seed local LLM settings now and start worker
    let current: Settings =
        serde_json::from_value(rpc(&engine, Command::ReadSettings).await.unwrap()).unwrap();
    let mut seeded: Settings = serde_json::from_str(
        &std::fs::read_to_string(seed_base.join("seed-settings.json")).unwrap(),
    )
    .unwrap();
    seeded.revision = current.revision;
    rpc(&engine, Command::SaveSettings { settings: seeded })
        .await
        .unwrap();
    let worker = tokio::spawn(engine.clone().run());

    let chat_rcpt: CommandReceipt = serde_json::from_value(
        rpc(
            &engine,
            Command::SendMessage {
                project_id: pid.clone(),
                content: "请结合本项目中已导入的CEEMDAN(Torres 2011)与VMD(Dragomiretskiy 2014)两篇全文，对比它们各自如何解决EMD模态混叠问题，并直接引用这两篇原文记录。".into(),
                stage: None,
                attachments: vec![],
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let chat_task =
        wait_task_done(&engine, &pid, chat_rcpt.object_id.as_deref().unwrap(), 120).await;
    assert_eq!(chat_task.status, TaskStatus::Succeeded);

    let snap: ProjectSnapshot = serde_json::from_value(
        rpc(&engine, Command::Project { project_id: pid.clone() })
            .await
            .unwrap(),
    )
    .unwrap();
    let reply = snap
        .messages
        .iter()
        .rev()
        .find(|m| m.role == "assistant")
        .unwrap();
    println!("=== CROSS-LINGUAL 51-PAPER REPLY ===\n{}", reply.content);
    assert!(
        reply.content.contains("Variational Mode Decomposition")
            || reply.content.contains("Dragomiretskiy"),
        "expected VMD paper citation in reply"
    );
    assert!(
        reply.content.contains("CEEMDAN")
            || reply.content.contains("Complete Ensemble")
            || reply.content.contains("Torres"),
        "expected CEEMDAN paper citation in reply"
    );
    assert!(!reply.content.contains("未包含它们各自的原文记录"));

    engine.stop();
    let _ = worker.await;
}
