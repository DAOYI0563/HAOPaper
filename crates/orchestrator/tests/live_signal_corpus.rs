use haopaper_domain::*;
use haopaper_literature::{hub, sciverse};
use haopaper_orchestrator::Engine;
use haopaper_storage::{CredentialStore, Store};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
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

#[tokio::test]
#[ignore = "Live end-to-end test against HAOPAPER_CORPUS_ROOT + live PaperHub + local LLM"]
async fn live_signal_processing_full_workflow_roundtrip() {
    let corpus_root = PathBuf::from(
        std::env::var("HAOPAPER_CORPUS_ROOT")
            .unwrap_or_else(|_| "test-corpus/signal-processing".into()),
    );
    assert!(corpus_root.is_dir(), "missing corpus dir");

    let run_stamp: String = now()
        .chars()
        .filter(|c| c.is_ascii_digit())
        .take(14)
        .collect();
    let test_base = PathBuf::from("test-runs/signal-processing-e2e");
    let ws_root = test_base.join(format!("ws-{run_stamp}"));
    let cred_dir = test_base.join("credentials");
    let seed_settings_path = test_base.join("seed-settings.json");
    let reading_assets = PathBuf::from("release/HAOPaper_portable/reading-assets");

    std::fs::create_dir_all(&ws_root).unwrap();
    let store = Arc::new(Store::open(&ws_root).expect("open isolated store"));
    let credentials = Arc::new(CredentialStore::new(&cred_dir).expect("open credentials"));
    let engine = Engine::new(store.clone(), credentials.clone()).expect("create engine");
    engine.set_reading_assets(reading_assets);

    // Import the user's real configured model provider & default route (no secrets printed)
    if seed_settings_path.is_file() {
        let current: Settings =
            serde_json::from_value(rpc(&engine, Command::ReadSettings).await.unwrap()).unwrap();
        let mut seeded: Settings =
            serde_json::from_str(&std::fs::read_to_string(&seed_settings_path).unwrap())
                .expect("parse seed settings");
        seeded.revision = current.revision;
        let saved = rpc(&engine, Command::SaveSettings { settings: seeded })
            .await
            .expect("save seeded settings");
        let saved_s: Settings = serde_json::from_value(saved).unwrap();
        println!(
            "[0/6] Settings loaded: {} providers, {} routes, proxy={}",
            saved_s.providers.len(),
            saved_s.routes.len(),
            saved_s.proxy.enabled
        );
    }

    let worker = tokio::spawn(engine.clone().run());

    // ── 1. Create Project + Import 8 Real PDFs across all 7 algorithm folders ──
    let created: Project = serde_json::from_value(
        rpc(
            &engine,
            Command::CreateProject {
                title: "信号处理七大经典算法：非平稳通信与雷达信号的自适应模态分解研究".into(),
                brief: "基于 VMD、CEEMDAN、EEMD、EMD、WT、STFT、FFT 七大经典信号处理算法，系统梳理它们在强噪声、多分量混叠与非平稳无线通信/雷达场景下的核心机制、参数取舍与失效边界，并提出可证伪的自适应无先验 K 分解假设与最小诊断方案。".into(),
                run_mode: Some(RunMode::Full),
            },
        )
        .await
        .expect("create project"),
    )
    .unwrap();
    let pid = created.id.clone();
    println!("[1/6] Project created: {} ({})", created.title, pid);

    let pdf_paths = [
        corpus_root.join(r"01_VMD\PDF\Dragomiretskiy2014_VMD.pdf"),
        corpus_root.join(r"01_VMD\PDF\Rehman2019_MultivariateVMD.pdf"),
        corpus_root.join(r"02_CEEMDAN\PDF\Torres2011_CEEMDAN.pdf"),
        corpus_root.join(r"03_EEMD\PDF\WuHuang2009_EEMD.pdf"),
        corpus_root.join(r"04_EMD\PDF\Huang1998_EMD_HilbertSpectrum.pdf"),
        corpus_root.join(r"05_WT\PDF\Mallat1989_Multiresolution.pdf"),
        corpus_root.join(r"06_STFT\PDF\Leiber2022_DifferentiableSTFT.pdf"),
        corpus_root.join(r"07_FFT\PDF\AFDM2026_EvolvingOFDM.pdf"),
    ];
    for p in &pdf_paths {
        assert!(p.is_file(), "missing PDF: {}", p.display());
    }
    let imported: Vec<Artifact> = serde_json::from_value(
        rpc(
            &engine,
            Command::ImportPapers {
                project_id: pid.clone(),
                paths: pdf_paths
                    .iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect(),
            },
        )
        .await
        .expect("import 8 real PDFs"),
    )
    .unwrap();
    assert_eq!(imported.len(), 8);
    let total_mb: f64 = imported.iter().map(|a| a.size as f64).sum::<f64>() / 1048576.0;
    println!(
        "[1/6] Imported {} real PDFs ({:.2} MB total)",
        imported.len(),
        total_mb
    );

    // Tag & favorite + test TagRename
    let art_vmd = imported
        .iter()
        .find(|a| a.original_name.contains("Dragomiretskiy"))
        .unwrap()
        .id
        .clone();
    let art_ceemdan = imported
        .iter()
        .find(|a| a.original_name.contains("Torres"))
        .unwrap()
        .id
        .clone();
    let art_emd = imported
        .iter()
        .find(|a| a.original_name.contains("Huang1998"))
        .unwrap()
        .id
        .clone();
    let art_stft = imported
        .iter()
        .find(|a| a.original_name.contains("Leiber"))
        .unwrap()
        .id
        .clone();

    rpc(
        &engine,
        Command::PaperMetaSet {
            project_id: pid.clone(),
            paper_id: art_vmd.clone(),
            tags: vec!["奠基论文".into(), "VMD".into(), "时频基".into()],
            favorite: true,
            is_read: true,
        },
    )
    .await
    .expect("set meta vmd");
    rpc(
        &engine,
        Command::PaperMetaSet {
            project_id: pid.clone(),
            paper_id: art_stft.clone(),
            tags: vec!["可微时频".into(), "时频基".into()],
            favorite: true,
            is_read: true,
        },
    )
    .await
    .expect("set meta stft");
    let renamed = rpc(
        &engine,
        Command::TagRename {
            project_id: pid.clone(),
            from: "时频基".into(),
            to: "核心时频基".into(),
        },
    )
    .await
    .expect("rename tag");
    assert_eq!(renamed["renamed"].as_u64(), Some(2));
    println!("[1/6] PaperMeta & TagRename verified (renamed=2)");

    // ── 2. Live PaperHub (paper-search + SciVerse + EasyScholar + Relations + OnlineRead) ──
    let sciverse_cred = sciverse::resolve_local_credentials();
    let env_info = hub::detect_environment(sciverse_cred.is_some());
    println!(
        "[2/6] PaperHub env: cli={:?} sciverse={} ego={:?}",
        env_info.paper_search_cli, env_info.sciverse_ready, env_info.ego_browser_path
    );

    let ps_res = hub::hub_search(
        &hub::HubSearchRequest {
            query: "Variational Mode Decomposition".into(),
            mode: "search".into(),
            source: "auto".into(),
            year: String::new(),
            limit: 5,
        },
        sciverse_cred.clone(),
        None,
    )
    .await;
    match &ps_res {
        Ok(resp) => {
            println!(
                "[2/6] Live paper-search OK: engine={} count={} first={}",
                resp.engine,
                resp.papers.len(),
                resp.papers
                    .first()
                    .map(|p| p.title.as_str())
                    .unwrap_or("<empty>")
            );
            assert!(
                !resp.papers.is_empty(),
                "paper-search (auto) must return real papers!"
            );
        }
        Err(e) => panic!("[2/6] Live paper-search FAILED: {e}"),
    }

    let sv_res = hub::hub_search(
        &hub::HubSearchRequest {
            query: "mode mixing and K parameter selection in variational mode decomposition".into(),
            mode: "sciverse_semantic".into(),
            source: "papers".into(),
            year: String::new(),
            limit: 5,
        },
        sciverse_cred.clone(),
        None,
    )
    .await;
    match &sv_res {
        Ok(resp) => println!(
            "[2/6] Live SciVerse semantic OK: engine={} count={} first={}",
            resp.engine,
            resp.papers.len(),
            resp.papers
                .first()
                .map(|p| p.title.as_str())
                .unwrap_or("<empty>")
        ),
        Err(e) => println!("[2/6] Live SciVerse semantic WARN: {e}"),
    }

    let metrics_res = hub::hub_journal_metrics(
        &[
            "IEEE Transactions on Signal Processing".into(),
            "Sensors".into(),
            "Drones".into(),
        ],
        None,
    )
    .await;
    let mut tsp_badge = String::new();
    match &metrics_res {
        Ok(list) => {
            for m in list {
                println!(
                    "[2/6] Live EasyScholar: {} -> status={} IF={:?} JCR={:?} CAS={:?}",
                    m.journal, m.status, m.impact_factor, m.jcr_quartile, m.cas_upgraded
                );
                if m.journal.contains("Signal Processing") && m.status == "found" {
                    let mut parts = vec![];
                    if let Some(v) = &m.impact_factor {
                        parts.push(format!("IF {v}"));
                    }
                    if let Some(v) = &m.jcr_quartile {
                        parts.push(v.clone());
                    }
                    if let Some(v) = &m.cas_upgraded {
                        parts.push(v.clone());
                    }
                    tsp_badge = parts.join(" · ");
                }
            }
        }
        Err(e) => println!("[2/6] Live EasyScholar WARN: {e}"),
    }

    let rel_res = hub::hub_relations(
        &hub::HubRelationsRequest {
            relation: "citations".into(),
            doi: Some("10.1109/tsp.2013.2288675".into()),
            paper_id: None,
            unique_id: None,
            arxiv_id: None,
            limit: 5,
        },
        sciverse_cred.clone(),
        None,
    )
    .await;
    match &rel_res {
        Ok(list) => {
            println!(
                "[2/6] Live relations (citations) OK: {} citing papers, first={}",
                list.len(),
                list.first().map(|p| p.title.as_str()).unwrap_or("<empty>")
            );
            assert!(
                !list.is_empty(),
                "citations fallback (SciVerse/OpenAlex) must return real citing papers!"
            );
        }
        Err(e) => panic!("[2/6] Live relations FAILED: {e}"),
    }

    let read_res = hub::hub_read_online(
        &hub::HubReadRequest {
            title: "Multivariate Variational Mode Decomposition".into(),
            doc_id: None,
            doi: Some("10.1109/tsp.2019.2951223".into()),
            arxiv_id: Some("1907.04509".into()),
            url: Some("https://arxiv.org/abs/1907.04509".into()),
            offset: 0,
            limit: 8192,
        },
        sciverse_cred.clone(),
        None,
    )
    .await;
    let online_excerpt = match &read_res {
        Ok(resp) => {
            println!(
                "[2/6] Live online_read OK: mode={} chars={} more={}",
                resp.mode,
                resp.text.chars().count(),
                resp.more
            );
            resp.text.chars().take(260).collect::<String>()
        }
        Err(e) => {
            println!("[2/6] Live online_read WARN: {e}");
            String::new()
        }
    };

    // ── 3. Save Literature Synthesis Matrix + Test Dedup + Real PDF Annotations + Reading Note ──
    let landmark_papers = vec![
        (
            "Variational Mode Decomposition",
            json!({
                "title": "Variational Mode Decomposition",
                "authors": ["Konstantin Dragomiretskiy", "Dominique Zosso"],
                "year": 2014,
                "journal": "IEEE Transactions on Signal Processing",
                "doi": "10.1109/tsp.2013.2288675",
                "source": "corpus",
                "metrics_badge": if tsp_badge.is_empty() { Value::Null } else { json!(tsp_badge) },
                "matrix": {
                    "decision": "baseline",
                    "problem": "EMD 缺乏数学模型、对噪声与采样敏感且难以分离相近频率谐波",
                    "method": "非递归约束变分模型 + ADMM 交替更新各窄带模态与中心频率（广义自适应维纳滤波组）",
                    "limitation": "必须预先指定模态数 K 与带宽惩罚 alpha；K 过小混叠、过大过分解",
                    "baseline": "EMD / Synchrosqueezing · 双谐波分离与加噪重建精度",
                    "takeaway": "七大算法里数学基础最扎实的窄带分解基线，但 K/alpha 依赖人工调参"
                }
            }),
        ),
        (
            "Multivariate Variational Mode Decomposition",
            json!({
                "title": "Multivariate Variational Mode Decomposition",
                "authors": ["Naveed ur Rehman", "Hania Aftab"],
                "year": 2019,
                "journal": "IEEE Transactions on Signal Processing",
                "doi": "10.1109/tsp.2019.2951223",
                "arxiv_id": "1907.04509",
                "source": "corpus",
                "metrics_badge": if tsp_badge.is_empty() { Value::Null } else { json!(tsp_badge) },
                "matrix": {
                    "decision": "keep",
                    "problem": "多通道接收信号独立做单通道 VMD 时模态中心频率错位",
                    "method": "将 VMD 推广至多通道联合变分优化，强制跨通道共享公共中心频率对齐模态",
                    "limitation": "通道数增加导致 ADMM 计算开销线性放大，仍需预设 K 与统一 alpha",
                    "baseline": "MEMD / 独立通道 VMD · 多通道频率对齐与低 SNR 分离",
                    "takeaway": "适合 MIMO/多天线阵列信号处理，但统一带宽假设在异构信道受限"
                }
            }),
        ),
        (
            "A Complete Ensemble Empirical Mode Decomposition with Adaptive Noise",
            json!({
                "title": "A Complete Ensemble Empirical Mode Decomposition with Adaptive Noise",
                "authors": ["María E. Torres", "Marcelo A. Colominas", "Gastón Schlotthauer", "Patrick Flandrin"],
                "year": 2011,
                "journal": "IEEE International Conference on Acoustics, Speech and Signal Processing (ICASSP)",
                "doi": "10.1109/ICASSP.2011.5947265",
                "source": "corpus",
                "matrix": {
                    "decision": "baseline",
                    "problem": "EEMD 重构存在残留噪声且不同加噪实现产生不同数量 IMF",
                    "method": "逐级向唯一公共残差加入自适应白噪声模态并平均首阶 IMF，保证精确重构 x = sum(c_k) + r_K",
                    "limitation": "每级需多次 EMD 集合筛分，实时性受限，且物理意义仍需结合频带人工判别",
                    "baseline": "EEMD / EMD · 狄拉克冲击与心电信号重建误差与筛分次数",
                    "takeaway": "无需预设 K 且严格重构，但计算耗时与端点效应仍是主要瓶颈"
                }
            }),
        ),
        (
            "The Empirical Mode Decomposition and the Hilbert Spectrum for Nonlinear and Non-Stationary Time Series Analysis",
            json!({
                "title": "The Empirical Mode Decomposition and the Hilbert Spectrum for Nonlinear and Non-Stationary Time Series Analysis",
                "authors": ["Norden E. Huang", "Zheng Shen", "Steven R. Long"],
                "year": 1998,
                "journal": "Proceedings of the Royal Society A",
                "doi": "10.1098/rspa.1998.0193",
                "source": "corpus",
                "matrix": {
                    "decision": "keep",
                    "problem": "傅里叶谱分析要求系统线性且信号平稳，对非线性非平稳过程产生虚假谐波",
                    "method": "基于局部极值包络递归筛分出固有模态函数（IMF），再由希尔伯特变换给出瞬时频率谱",
                    "limitation": "存在模态混叠、端点包络发散以及缺乏封闭收敛理论分析",
                    "baseline": "FFT / 经典小波谱",
                    "takeaway": "所有数据驱动自适应分解（EEMD/CEEMDAN/VMD）的源头参照"
                }
            }),
        ),
        (
            "A Theory for Multiresolution Signal Decomposition: The Wavelet Representation",
            json!({
                "title": "A Theory for Multiresolution Signal Decomposition: The Wavelet Representation",
                "authors": ["Stephane G. Mallat"],
                "year": 1989,
                "journal": "IEEE Transactions on Pattern Analysis and Machine Intelligence",
                "doi": "10.1109/34.192463",
                "source": "corpus",
                "matrix": {
                    "decision": "keep",
                    "problem": "STFT 固定窗长无法兼顾高频瞬态时间定位与低频频率分辨",
                    "method": "多分辨率分析框架与快速正交小波金字塔滤波组（低通/高通下采样迭代）",
                    "limitation": "母小波基需预先选定，阈值去噪依赖能量集中在少量大系数的前提",
                    "baseline": "STFT / 固定滤波器组",
                    "takeaway": "二进尺度划分清晰、复杂度 O(N)，但非数据自适应"
                }
            }),
        ),
        (
            "A Differentiable Short-Time Fourier Transform with Respect to the Window Length",
            json!({
                "title": "A Differentiable Short-Time Fourier Transform with Respect to the Window Length",
                "authors": ["Maxime Leiber", "Axel Barrau", "Yosra Marnissi", "Dany Abboud"],
                "year": 2022,
                "journal": "arXiv preprint",
                "arxiv_id": "2204.06417",
                "source": "corpus",
                "matrix": {
                    "decision": "keep",
                    "problem": "经典 STFT 窗长是离散超参，依赖人工试错且受海森堡测不准固定权衡限制",
                    "method": "将窗长拆为固定支撑 N 与连续时间分辨率参数 theta，使 STFT 对窗长可微并支持反向传播联合优化",
                    "limitation": "补零增大 N 不增加真实信息量，单窗宽仍无法在同一帧同时适配极窄带与极宽带成分",
                    "baseline": "固定窗 STFT + CNN",
                    "takeaway": "启示：可以把『可微分辨率参数』思想迁移到 VMD 的带宽惩罚 alpha 上！"
                }
            }),
        ),
    ];

    let mut vmd_record_id = String::new();
    for (title, body) in landmark_papers {
        let rec: Record = serde_json::from_value(
            rpc(
                &engine,
                Command::SaveWorkflowCard {
                    project_id: pid.clone(),
                    kind: "prior_work".into(),
                    record_id: None,
                    title: title.into(),
                    body,
                    source_refs: vec![],
                },
            )
            .await
            .expect("save prior_work"),
        )
        .unwrap();
        if title == "Variational Mode Decomposition" {
            vmd_record_id = rec.id;
        }
    }

    // Test DOI deduplication & matrix preservation!
    let dedup: Record = serde_json::from_value(
        rpc(
            &engine,
            Command::SaveWorkflowCard {
                project_id: pid.clone(),
                kind: "prior_work".into(),
                record_id: None,
                title: "Variational Mode Decomposition".into(),
                body: json!({
                    "title": "Variational Mode Decomposition",
                    "doi": "https://doi.org/10.1109/TSP.2013.2288675",
                    "citation_count": 14500
                }),
                source_refs: vec![],
            },
        )
        .await
        .expect("dedup save prior_work"),
    )
    .unwrap();
    assert_eq!(dedup.id, vmd_record_id, "DOI dedup must reuse record id");
    assert_eq!(dedup.revision, 2, "DOI dedup must bump revision");
    assert_eq!(
        dedup.body["matrix"]["decision"],
        json!("baseline"),
        "matrix must survive metadata re-save"
    );
    println!("[3/6] Literature Matrix saved (6 landmark papers) & DOI deduplication verified (rev=2)");

    // Add 4 genuine PDF annotations + 1 deleted annotation
    rpc(
        &engine,
        Command::AnnotationAdd {
            project_id: pid.clone(),
            paper_id: art_vmd.clone(),
            page: 1,
            rect: [0.08, 0.18, 0.82, 0.12],
            quote: "Indeed, the proposed method is a generalization of the classic Wiener filter into adaptive, multiple bands.".into(),
            text: "核心洞察：VMD 本质是频域多带自适应维纳滤波，因此带宽惩罚 alpha 直接等价于各带噪声方差先验。".into(),
            color: "#ffe08a".into(),
        },
    )
    .await
    .expect("anno vmd");
    rpc(
        &engine,
        Command::AnnotationAdd {
            project_id: pid.clone(),
            paper_id: art_ceemdan.clone(),
            page: 1,
            rect: [0.08, 0.30, 0.80, 0.10],
            quote: "a particular noise is added at each stage of the decomposition and a unique residue is computed to obtain each mode. The resulting decomposition is complete, with a numerically negligible error.".into(),
            text: "CEEMDAN 通过唯一残差消除 EEMD 的模态数不一致和重构残余噪声，但逐级集合筛分耗时明显高于 VMD。".into(),
            color: "#b7e4b0".into(),
        },
    )
    .await
    .expect("anno ceemdan");
    rpc(
        &engine,
        Command::AnnotationAdd {
            project_id: pid.clone(),
            paper_id: art_emd.clone(),
            page: 2,
            rect: [0.10, 0.55, 0.78, 0.10],
            quote: "the Fourier spectral analysis: the system must be linear; and the data must be strictly periodic or stationary; otherwise, the resulting spectrum will make little physical sense.".into(),
            text: "FFT 与非线性/非平稳分析的分水岭：线性平稳假设一旦被打破，谐波展开失去物理意义。".into(),
            color: "#ffe08a".into(),
        },
    )
    .await
    .expect("anno emd");
    rpc(
        &engine,
        Command::AnnotationAdd {
            project_id: pid.clone(),
            paper_id: art_stft.clone(),
            page: 1,
            rect: [0.08, 0.22, 0.80, 0.12],
            quote: "making the window length a continuous parameter optimizable by gradient descent instead of an empirically tuned integer-valued hyperparameter.".into(),
            text: "启发：将离散/手工超参改为连续可微参数，可用在 VMD 的各模态独立带宽惩罚 alpha_k 上。".into(),
            color: "#ff9a9a".into(),
        },
    )
    .await
    .expect("anno stft");

    let temp_ann: Annotation = serde_json::from_value(
        rpc(
            &engine,
            Command::AnnotationAdd {
                project_id: pid.clone(),
                paper_id: art_vmd.clone(),
                page: 3,
                rect: [0.1, 0.1, 0.3, 0.1],
                quote: "DELETED_SENTINEL_QUOTE_MUST_NOT_APPEAR".into(),
                text: "误划选，测试删除过滤".into(),
                color: "#ffe08a".into(),
            },
        )
        .await
        .expect("temp anno"),
    )
    .unwrap();
    rpc(
        &engine,
        Command::AnnotationDelete {
            project_id: pid.clone(),
            annotation_id: temp_ann.id,
        },
    )
    .await
    .expect("delete temp anno");

    // Save online reading note anchored to Rehman2019
    rpc(
        &engine,
        Command::SaveWorkflowCard {
            project_id: pid.clone(),
            kind: "reading_note".into(),
            record_id: None,
            title: "MVMD 跨通道频率对齐依赖共享窄带假设".into(),
            body: json!({
                "paper_title": "Multivariate Variational Mode Decomposition",
                "doi": "10.1109/tsp.2019.2951223",
                "url": "https://arxiv.org/abs/1907.04509",
                "tag": "局限/瓶颈",
                "quote": if online_excerpt.is_empty() {
                    "MVMD extracts predefined K multivariate modulated oscillations sharing common center frequencies across channels.".to_owned()
                } else {
                    online_excerpt
                },
                "takeaway": "多通道通信接收中各支路频偏或脉冲干扰强度不同，统一带宽惩罚 alpha 会把强干扰带入干净支路。"
            }),
            source_refs: vec![],
        },
    )
    .await
    .expect("save reading_note");
    println!("[3/6] Added 4 active PDF annotations (+1 deleted sentinel) and 1 online reading note");

    // ── 4. Save Research Bottlenecks + Hypothesis & Minimal-Diagnostic Cards ──
    rpc(
        &engine,
        Command::SaveWorkflowCard {
            project_id: pid.clone(),
            kind: "research_limitation".into(),
            record_id: None,
            title: "VMD 的 K 与全局 alpha 强依赖人工先验，无法适应时变带宽与未知分量数".into(),
            body: json!({
                "bottleneck": "VMD 将所有模态绑定在同一全局带宽惩罚 alpha 下且要求预设 K：K 偏小产生模态混叠，K 偏大分裂真实分量；同时窄带载波与宽带脉冲干扰共存时统一 alpha 必然顾此失彼。",
                "affected_methods": "VMD (TSP 2014), MVMD (TSP 2019)",
                "evidence_quote": "Indeed, the proposed method is a generalization of the classic Wiener filter into adaptive, multiple bands."
            }),
            source_refs: vec![],
        },
    )
    .await
    .expect("save limitation 1");
    rpc(
        &engine,
        Command::SaveWorkflowCard {
            project_id: pid.clone(),
            kind: "research_limitation".into(),
            record_id: None,
            title: "CEEMDAN/EEMD 虽无需预设 K 但逐级集合筛分计算开销大且受端点失真困扰".into(),
            body: json!({
                "bottleneck": "CEEMDAN 需要百次级白噪声集合 EMD 才能稳定重构并抑制混叠，在宽带无线通信/雷达实时帧处理中延迟过高，且低 SNR 下高频 IMF 仍易混入噪声。",
                "affected_methods": "EMD (1998), EEMD (2009), CEEMDAN (2011)",
                "evidence_quote": "a particular noise is added at each stage of the decomposition and a unique residue is computed to obtain each mode."
            }),
            source_refs: vec![],
        },
    )
    .await
    .expect("save limitation 2");

    let idea1: Record = serde_json::from_value(
        rpc(
            &engine,
            Command::SaveWorkflowCard {
                project_id: pid.clone(),
                kind: "candidate_idea".into(),
                record_id: None,
                title: "模态级自适应带宽惩罚与残差能量自停的无先验 K 变分分解（Ada-VMD）".into(),
                body: json!({
                    "status": "draft",
                    "novelty_status": "unverified",
                    "idea": {
                        "title": "模态级自适应带宽惩罚与残差能量自停的无先验 K 变分分解（Ada-VMD）",
                        "research_question": "能否在无需预设分量数 K 且同一信号并存窄带通信载波与宽带瞬态干扰时，以接近单次 VMD 的复杂度实现精确分离？",
                        "challenged_assumption": "经典 VMD 假设分量数 K 已知且所有模态共享同一固定带宽惩罚系数 alpha",
                        "new_mechanism": "借鉴可微 STFT 的连续分辨率优化思想，为每个模态分配独立自适应带宽权重 alpha_k（按局部频谱峭度更新），结合类似 CEEMDAN 的残差正交能量比准则动态增减模态数，在 ADMM 外层 3-5 步内收敛",
                        "strongest_baseline": "Oracle-K VMD (Dragomiretskiy 2014) + Improved CEEMDAN (Colominas 2014) + Differentiable STFT (Leiber 2022)",
                        "minimum_pilot": "构造 3 组合成多分量通信信号（双近频 AM-FM + 脉冲干扰 + 未知 K in {2,3,5}），在 SNR={-5,0,10} dB 下 30 分钟对比重构 NMSE、中心频率误差与单帧运行时间",
                        "continue_signal": "未知 K 时自动定阶准确率 >= 90%，且低 SNR(-5dB)下分离精度逼近 Oracle-K VMD（差距 < 1 dB）同时耗时 < CEEMDAN 的 1/10",
                        "falsifier": "若在双近频谐波（频差 < 0.05 fs）场景下自动定阶频繁过分裂，或独立 alpha_k 导致 ADMM 迭代震荡不收敛，则放弃该机制"
                    }
                }),
                source_refs: vec![],
            },
        )
        .await
        .expect("save candidate_idea 1"),
    )
    .unwrap();

    // Transition status draft -> testing (like clicking the status chip in UI)
    let mut updated_body = idea1.body.clone();
    updated_body["status"] = json!("testing");
    let idea1_v2: Record = serde_json::from_value(
        rpc(
            &engine,
            Command::SaveWorkflowCard {
                project_id: pid.clone(),
                kind: "candidate_idea".into(),
                record_id: Some(idea1.id.clone()),
                title: idea1.title.clone(),
                body: updated_body,
                source_refs: vec![],
            },
        )
        .await
        .expect("update idea status"),
    )
    .unwrap();
    assert_eq!(idea1_v2.revision, 2);
    assert_eq!(idea1_v2.body["status"], json!("testing"));
    println!("[4/6] Saved 2 bottlenecks + 1 Hypothesis Card (updated draft -> testing)");

    // ── 5. LIVE Real-LLM Translate + LIVE AI Research Assistant Copilot ──
    let trans_res = rpc(
        &engine,
        Command::TranslateText {
            project_id: Some(pid.clone()),
            text: "Here, we propose an entirely non-recursive variational mode decomposition model, where the modes are extracted concurrently.".into(),
            target: "中文".into(),
        },
    )
    .await;
    match &trans_res {
        Ok(v) => println!(
            "[5/6] LIVE TranslateText OK: model={} route={} -> {}",
            v["model"].as_str().unwrap_or("?"),
            v["route"].as_str().unwrap_or("?"),
            v["translation"].as_str().unwrap_or("").chars().take(120).collect::<String>()
        ),
        Err(e) => println!("[5/6] LIVE TranslateText ERR: {} ({})", e.message, e.code),
    }

    // Send live Chat #1: Matrix synthesis grounded in our annotations & notes
    let receipt1: CommandReceipt = serde_json::from_value(
        rpc(
            &engine,
            Command::SendMessage {
                project_id: pid.clone(),
                content: "请基于我刚刚入库的 VMD、MVMD、CEEMDAN、EMD、WT、Differentiable STFT 文献矩阵与 4 条 PDF 批注，简洁总结这几类方法的核心取舍，并指出我记录的两个研究瓶颈之间如何互补。只引用本项目已有真实记录。".into(),
                stage: Some(Stage::PaperIngestion),
                attachments: vec![],
            },
        )
        .await
        .expect("send chat 1"),
    )
    .unwrap();
    let task1_id = receipt1.object_id.expect("chat 1 task id");
    let task1 = wait_task_done(&engine, &pid, &task1_id, 120).await;
    println!(
        "[5/6] LIVE Chat #1 finished: status={:?} reason={:?}",
        task1.status, task1.reason
    );

    // Send live Chat #2: AI Stress-Test on Hypothesis Card
    let receipt2: CommandReceipt = serde_json::from_value(
        rpc(
            &engine,
            Command::SendMessage {
                project_id: pid.clone(),
                content: "请对我项目里的选题假设卡《模态级自适应带宽惩罚与残差能量自停的无先验 K 变分分解（Ada-VMD）》做一次审稿人级压力测试：分别评估思路合理性、最近邻重合度（例如 Successive VMD / FMD / 自适应 VMD 已有工作）、以及我的最小诊断实验与放弃信号是否够尖锐，明确标出【已有证据】【合理推测】【待验证假设】。".into(),
                stage: Some(Stage::PaperIngestion),
                attachments: vec![],
            },
        )
        .await
        .expect("send chat 2"),
    )
    .unwrap();
    let task2_id = receipt2.object_id.expect("chat 2 task id");
    let task2 = wait_task_done(&engine, &pid, &task2_id, 120).await;
    println!(
        "[5/6] LIVE Chat #2 (AI Stress-Test) finished: status={:?} reason={:?}",
        task2.status, task2.reason
    );

    let snap_after_chat: ProjectSnapshot = serde_json::from_value(
        rpc(&engine, Command::Project { project_id: pid.clone() })
            .await
            .unwrap(),
    )
    .unwrap();
    for msg in snap_after_chat.messages.iter().filter(|m| m.role == "assistant") {
        println!(
            "--- ASSISTANT REPLY ({} chars) ---\n{}\n",
            msg.content.chars().count(),
            msg.content.chars().take(600).collect::<String>()
        );
    }

    // Inspect chat_retrieval record to confirm our annotations & matrix actually entered context!
    let retrievals: Page<Record> = serde_json::from_value(
        rpc(
            &engine,
            Command::Records {
                project_id: pid.clone(),
                kind: Some("chat_retrieval".into()),
                query: String::new(),
                offset: 0,
                limit: 10,
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    for r in &retrievals.items {
        println!(
            "[5/6] chat_retrieval: selected={}/{} omitted={} tokens={}",
            r.body["context_retrieval"]["selected_records"],
            r.body["context_retrieval"]["total_records"],
            r.body["context_retrieval"]["omitted_records"],
            r.body["estimated_tokens"]
        );
    }

    // ── 6. All 4 Instant Exports + Formal Export (Pivot Gate -> Integrity Audit -> Artifact + HTML) ──
    for kind in ["bibtex", "matrix", "notes", "dossier"] {
        let out = rpc(
            &engine,
            Command::WorkflowExport {
                project_id: pid.clone(),
                kind: kind.into(),
                write_file: true,
            },
        )
        .await
        .unwrap_or_else(|e| panic!("workflow_export {kind} failed: {}", e.message));
        let path = out["path"].as_str().expect("export file path");
        let content = out["content"].as_str().expect("export content");
        assert!(Path::new(path).is_file(), "exported file must exist: {path}");
        assert!(
            !content.contains("DELETED_SENTINEL_QUOTE_MUST_NOT_APPEAR"),
            "deleted annotation leaked into {kind}!"
        );
        if kind == "bibtex" {
            assert_eq!(out["count"].as_u64(), Some(6), "6 unique landmark BibTeX entries");
            assert!(content.contains("@article{dragomiretskiy2014variational,"));
            assert!(content.contains("doi = {10.1109/tsp.2013.2288675}"));
        }
        if kind == "notes" {
            assert_eq!(out["count"].as_u64(), Some(5), "4 active PDF annotations + 1 online note");
            assert!(content.contains("Dragomiretskiy2014_VMD.pdf"));
            assert!(content.contains("MVMD 跨通道频率对齐"));
        }
        if kind == "dossier" {
            assert!(content.contains("Ada-VMD"));
            assert!(content.contains("最小诊断中"));
            assert!(content.contains("```bibtex"));
        }
        println!(
            "[6/6] Instant Export [{kind}] OK: count={} chars={} -> {path}",
            out["count"],
            content.chars().count()
        );
    }

    // Formal Export #1 -> expects export_complete pivot created
    let exp1: CommandReceipt = serde_json::from_value(
        rpc(
            &engine,
            Command::ExportProject {
                project_id: pid.clone(),
                destination: None,
            },
        )
        .await
        .expect("queue formal export 1"),
    )
    .unwrap();
    let exp1_task = wait_task_done(&engine, &pid, exp1.object_id.as_deref().unwrap(), 30).await;
    println!(
        "[6/6] Formal Export #1 (before approval): status={:?} reason={:?}",
        exp1_task.status, exp1_task.reason
    );
    assert_eq!(exp1_task.status, TaskStatus::Failed);

    let snap_piv: ProjectSnapshot = serde_json::from_value(
        rpc(&engine, Command::Project { project_id: pid.clone() })
            .await
            .unwrap(),
    )
    .unwrap();
    let pivot = snap_piv
        .pivot_decisions
        .into_iter()
        .find(|p| p.kind == "export_complete" && p.status == "pending")
        .expect("pending export_complete pivot must exist");

    // Approve inline pivot -> Formal Export #2!
    rpc(
        &engine,
        Command::ResolvePivot {
            project_id: pid.clone(),
            decision_id: pivot.id,
            approve: true,
            reason: "实测确认范围并导出".into(),
        },
    )
    .await
    .expect("approve export_complete pivot");

    let exp2: CommandReceipt = serde_json::from_value(
        rpc(
            &engine,
            Command::ExportProject {
                project_id: pid.clone(),
                destination: None,
            },
        )
        .await
        .expect("queue formal export 2"),
    )
    .unwrap();
    let exp2_task = wait_task_done(&engine, &pid, exp2.object_id.as_deref().unwrap(), 60).await;
    println!(
        "[6/6] Formal Export #2 (after approval): status={:?} reason={:?}",
        exp2_task.status, exp2_task.reason
    );
    assert_eq!(
        exp2_task.status,
        TaskStatus::Succeeded,
        "Formal export must succeed! reason={:?}",
        exp2_task.reason
    );

    let snap_final: ProjectSnapshot = serde_json::from_value(
        rpc(&engine, Command::Project { project_id: pid.clone() })
            .await
            .unwrap(),
    )
    .unwrap();
    let integrity_rec = snap_final
        .records
        .iter()
        .find(|r| r.kind == "integrity_report")
        .expect("integrity_report");
    let pkg_rec = snap_final
        .records
        .iter()
        .find(|r| r.kind == "research_package")
        .expect("research_package");
    let art_rec = snap_final
        .records
        .iter()
        .find(|r| r.kind == "research_artifact")
        .expect("research_artifact");

    println!(
        "[6/6] Integrity Audit: passed={} counts={}",
        integrity_rec.body["passed"], integrity_rec.body["counts"]
    );
    let pkg_dir = pkg_rec.body["directory"].as_str().unwrap();
    let art_dir = art_rec.body["directory"].as_str().unwrap();
    println!("[6/6] Offline HTML Report dir: {pkg_dir}");
    println!("[6/6] Machine Artifact dir:    {art_dir}");
    assert_eq!(integrity_rec.body["passed"], json!(true));
    assert!(Path::new(pkg_dir).join("index.html").is_file());
    assert!(Path::new(art_dir).join("PAPER.md").is_file());
    assert!(Path::new(art_dir).join("references.bib").is_file());
    assert!(Path::new(art_dir).join("manifest.json").is_file());

    // Write run summary path so follow-up verification can inspect the real artifacts!
    std::fs::write(
        test_base.join("latest-run.json"),
        serde_json::to_vec_pretty(&json!({
            "workspace_root": ws_root,
            "project_id": pid,
            "package_dir": pkg_dir,
            "artifact_dir": art_dir,
            "exports_dir": store.project_directory(&pid).unwrap().join("exports"),
            "chat1_status": format!("{:?}", task1.status),
            "chat2_status": format!("{:?}", task2.status),
            "integrity_passed": integrity_rec.body["passed"],
            "integrity_counts": integrity_rec.body["counts"],
        }))
        .unwrap(),
    )
    .unwrap();

    engine.stop();
    let _ = worker.await;
    println!("=== LIVE SIGNAL PROCESSING E2E ROUNDTRIP COMPLETE ===");
}

/// Hermetic offline regression test pinning Bug #4 (self-running export attempt in integrity audit)
/// and Bug #5 (duplicate artifact_record insert during manual ExportProject).
#[tokio::test]
async fn manual_export_passes_integrity_audit_and_artifact_validation() {
    let dir = tempfile::tempdir().unwrap();
    let assets = dir.path().join("reading-assets");
    std::fs::create_dir_all(assets.join("fonts")).unwrap();
    for name in ["katex.min.js", "katex.min.css", "math.js", "LICENSE-katex.txt"] {
        std::fs::write(assets.join(name), b"asset").unwrap();
    }
    let store = Arc::new(Store::open(dir.path().join("ws")).unwrap());
    let credentials = Arc::new(CredentialStore::new(dir.path().join("creds")).unwrap());
    let engine = Engine::new(store, credentials).unwrap();
    engine.set_reading_assets(assets);
    let worker = tokio::spawn(engine.clone().run());

    let project: Project = serde_json::from_value(
        rpc(
            &engine,
            Command::CreateProject {
                title: "导出回归验证".into(),
                brief: "验证手动正式导出完整性审计与不重复插入 artifact_record".into(),
                run_mode: Some(RunMode::Full),
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let pid = project.id;

    // Save a verified prior_work with URL-form DOI to verify BibTeX normalization too
    rpc(
        &engine,
        Command::SaveWorkflowCard {
            project_id: pid.clone(),
            kind: "prior_work".into(),
            record_id: None,
            title: "Variational Mode Decomposition".into(),
            body: json!({
                "title": "Variational Mode Decomposition",
                "authors": ["Konstantin Dragomiretskiy", "Dominique Zosso"],
                "year": 2014,
                "journal": "IEEE TSP",
                "doi": "https://doi.org/10.1109/TSP.2013.2288675",
                "source": "crossref"
            }),
            source_refs: vec![],
        },
    )
    .await
    .unwrap();

    // First export creates pending export_complete pivot
    let r1: CommandReceipt = serde_json::from_value(
        rpc(
            &engine,
            Command::ExportProject {
                project_id: pid.clone(),
                destination: None,
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let t1 = wait_task_done(&engine, &pid, r1.object_id.as_deref().unwrap(), 20).await;
    assert_eq!(t1.status, TaskStatus::Failed);

    let snap: ProjectSnapshot = serde_json::from_value(
        rpc(&engine, Command::Project { project_id: pid.clone() })
            .await
            .unwrap(),
    )
    .unwrap();
    let piv = snap
        .pivot_decisions
        .into_iter()
        .find(|p| p.kind == "export_complete" && p.status == "pending")
        .unwrap();
    rpc(
        &engine,
        Command::ResolvePivot {
            project_id: pid.clone(),
            decision_id: piv.id,
            approve: true,
            reason: "ok".into(),
        },
    )
    .await
    .unwrap();

    // Second export must succeed cleanly with 0 Critical findings!
    let r2: CommandReceipt = serde_json::from_value(
        rpc(
            &engine,
            Command::ExportProject {
                project_id: pid.clone(),
                destination: None,
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let t2 = wait_task_done(&engine, &pid, r2.object_id.as_deref().unwrap(), 20).await;
    assert_eq!(t2.status, TaskStatus::Succeeded, "reason={:?}", t2.reason);

    let bib = rpc(
        &engine,
        Command::WorkflowExport {
            project_id: pid.clone(),
            kind: "bibtex".into(),
            write_file: false,
        },
    )
    .await
    .unwrap();
    let bib_text = bib["content"].as_str().unwrap();
    assert!(bib_text.contains("doi = {10.1109/tsp.2013.2288675}"));
    assert!(!bib_text.contains("https://doi.org/"));

    engine.stop();
    let _ = worker.await;
}

/// Hermetic offline regression test: importing local `.md` + relative `assets/` image
/// auto-links matching-stem PDFs and preserves full export/integrity compliance.
#[tokio::test]
async fn import_markdown_auto_links_pdf_and_passes_export_integrity() {
    let dir = tempfile::tempdir().unwrap();
    let assets = dir.path().join("reading-assets");
    std::fs::create_dir_all(assets.join("fonts")).unwrap();
    for name in ["katex.min.js", "katex.min.css", "math.js", "LICENSE-katex.txt"] {
        std::fs::write(assets.join(name), b"asset").unwrap();
    }
    let store = Arc::new(Store::open(&dir.path().join("ws")).unwrap());
    let creds = Arc::new(CredentialStore::new(&dir.path().join("creds")).unwrap());
    let engine = Engine::new(store.clone(), creds).unwrap();
    engine.set_reading_assets(assets);
    let worker = tokio::spawn(engine.clone().run());

    let project: Project = serde_json::from_value(
        rpc(
            &engine,
            Command::CreateProject {
                title: "Markdown 导入回归测试".into(),
                brief: "验证本地 Markdown 全文导入、同主干 PDF 自动关联与正式导出完整性".into(),
                run_mode: Some(RunMode::Full),
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let pid = project.id.clone();

    // Create a minimal valid PDF and matching Markdown + relative image asset
    let pdf_path = dir.path().join("DemoVMD.pdf");
    std::fs::write(&pdf_path, b"%PDF-1.4\n1 0 obj<<>>endobj\ntrailer<<>>\n%%EOF\n").unwrap();
    let imported_pdfs: Vec<Artifact> = serde_json::from_value(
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
    assert_eq!(imported_pdfs.len(), 1);
    let pdf_id = imported_pdfs[0].id.clone();

    let md_dir = dir.path().join("Markdown");
    let assets_dir = md_dir.join("assets").join("DemoVMD");
    std::fs::create_dir_all(&assets_dir).unwrap();
    std::fs::write(assets_dir.join("01.png"), b"\x89PNG\r\n\x1a\n").unwrap();
    let md_path = md_dir.join("DemoVMD.md");
    std::fs::write(
        &md_path,
        format!(
            "# Variational Mode Decomposition\n\n{}\n\n$$\n\\omega_k^{{n+1}} = \\frac{{\\int_0^\\infty \\omega |\\hat u_k(\\omega)|^2 d\\omega}}{{\\int_0^\\infty |\\hat u_k(\\omega)|^2 d\\omega}}\n$$\n\n| Algorithm | Mode Mixing |\n|---|---|\n| EMD | High |\n| VMD | Low |\n\n![](assets/DemoVMD/01.png)\n\n# References\n\n[1] Dragomiretskiy & Zosso, IEEE TSP 2014.\n",
            "Variational Mode Decomposition concurrently extracts narrow-band modes around adaptive center frequencies using ADMM. ".repeat(3)
        ),
    )
    .unwrap();

    let md_res = rpc(
        &engine,
        Command::ImportMarkdown {
            project_id: pid.clone(),
            paths: vec![md_dir.to_string_lossy().into_owned()],
            source_pdf_id: None,
        },
    )
    .await
    .expect("import markdown folder");
    assert_eq!(md_res["count"].as_u64(), Some(1));
    assert_eq!(md_res["linked_pdfs"].as_u64(), Some(1));
    let doc_summary = &md_res["documents"][0];
    assert_eq!(doc_summary["source_pdf"].as_str(), Some(pdf_id.as_str()));
    assert_eq!(doc_summary["formulas"].as_u64(), Some(1));
    assert_eq!(doc_summary["tables"].as_u64(), Some(1));
    assert_eq!(doc_summary["passed_checks"].as_bool(), Some(true));

    // Verify full export + integrity audit passes cleanly with imported canonical_document
    let r1: CommandReceipt = serde_json::from_value(
        rpc(
            &engine,
            Command::ExportProject {
                project_id: pid.clone(),
                destination: None,
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let t1 = wait_task_done(&engine, &pid, r1.object_id.as_deref().unwrap(), 20).await;
    assert_eq!(t1.status, TaskStatus::Failed);
    let snap: ProjectSnapshot = serde_json::from_value(
        rpc(&engine, Command::Project { project_id: pid.clone() })
            .await
            .unwrap(),
    )
    .unwrap();
    let piv = snap
        .pivot_decisions
        .into_iter()
        .find(|p| p.kind == "export_complete" && p.status == "pending")
        .unwrap();
    rpc(
        &engine,
        Command::ResolvePivot {
            project_id: pid.clone(),
            decision_id: piv.id,
            approve: true,
            reason: "ok".into(),
        },
    )
    .await
    .unwrap();

    let r2: CommandReceipt = serde_json::from_value(
        rpc(
            &engine,
            Command::ExportProject {
                project_id: pid.clone(),
                destination: None,
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let t2 = wait_task_done(&engine, &pid, r2.object_id.as_deref().unwrap(), 20).await;
    assert_eq!(t2.status, TaskStatus::Succeeded, "reason={:?}", t2.reason);

    engine.stop();
    let _ = worker.await;
}

/// Live end-to-end test against https://oxr.example.com/v1 OXR + real corpus Markdown + live LLM.
#[tokio::test]
#[ignore = "Live OXR health + real PDF parse + real Markdown import + AI assistant Q&A"]
async fn live_oxr_parse_and_markdown_import_with_signal_corpus() {
    let corpus_root = PathBuf::from(
        std::env::var("HAOPAPER_CORPUS_ROOT")
            .unwrap_or_else(|_| "test-corpus/signal-processing".into()),
    );
    let emd_pdf = corpus_root.join(r"04_EMD\PDF\Flandrin2004_EMD_FilterBank.pdf");
    let vmd_pdf = corpus_root.join(r"01_VMD\PDF\Dragomiretskiy2014_VMD.pdf");
    let vmd_md = corpus_root.join(r"01_VMD\Markdown\Dragomiretskiy2014_VMD.md");
    assert!(emd_pdf.is_file() && vmd_pdf.is_file() && vmd_md.is_file());

    let run_stamp: String = now()
        .chars()
        .filter(|c| c.is_ascii_digit())
        .take(14)
        .collect();
    let test_base = PathBuf::from("test-runs/oxr-md-e2e");
    let ws_root = test_base.join(format!("ws-{run_stamp}"));
    let seed_base = PathBuf::from("test-runs/signal-processing-e2e");
    let cred_dir = seed_base.join("credentials");
    let seed_settings_path = seed_base.join("seed-settings.json");

    std::fs::create_dir_all(&ws_root).unwrap();
    let store = Arc::new(Store::open(&ws_root).expect("open store"));
    let credentials = Arc::new(CredentialStore::new(&cred_dir).expect("open creds"));
    let engine = Engine::new(store.clone(), credentials).expect("engine");
    if seed_settings_path.is_file() {
        let current: Settings =
            serde_json::from_value(rpc(&engine, Command::ReadSettings).await.unwrap()).unwrap();
        let mut seeded: Settings =
            serde_json::from_str(&std::fs::read_to_string(&seed_settings_path).unwrap()).unwrap();
        seeded.revision = current.revision;
        let _ = rpc(&engine, Command::SaveSettings { settings: seeded })
            .await
            .expect("seed settings");
    }
    let worker = tokio::spawn(engine.clone().run());

    // 1. Live OXR health check (auto-uses Windows system proxy + local_API_KEY env var)
    let health = rpc(&engine, Command::TestOxrService { base_url: None })
        .await
        .expect("live OXR health check");
    println!("[1/4] OXR health: {health}");
    assert_eq!(health["ok"].as_bool(), Some(true));
    assert_eq!(health["health"]["api"].as_bool(), Some(true));
    assert_eq!(health["health"]["layout"].as_bool(), Some(true));
    assert_eq!(health["health"]["model_ready"].as_bool(), Some(true));

    // 2. Create project + import 2 PDFs
    let created: Project = serde_json::from_value(
        rpc(
            &engine,
            Command::CreateProject {
                title: "OXR 解析与 Markdown 导入实测".into(),
                brief: "实测自部署 OXR 解析真实 IEEE PDF 与导入已有 VMD Markdown 全文".into(),
                run_mode: Some(RunMode::Full),
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let pid = created.id.clone();

    let imported: Vec<Artifact> = serde_json::from_value(
        rpc(
            &engine,
            Command::ImportPapers {
                project_id: pid.clone(),
                paths: vec![
                    emd_pdf.to_string_lossy().into_owned(),
                    vmd_pdf.to_string_lossy().into_owned(),
                ],
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let emd_id = imported
        .iter()
        .find(|a| a.original_name.contains("Flandrin2004"))
        .unwrap()
        .id
        .clone();
    let vmd_id = imported
        .iter()
        .find(|a| a.original_name.contains("Dragomiretskiy2014"))
        .unwrap()
        .id
        .clone();

    // 3. Live OXR PDF parse on Flandrin2004_EMD_FilterBank.pdf (144.7 KB)
    let receipt: CommandReceipt = serde_json::from_value(
        rpc(
            &engine,
            Command::ParsePaper {
                project_id: pid.clone(),
                artifact_id: emd_id.clone(),
                model: "oxr".into(),
                language: "auto".into(),
            },
        )
        .await
        .expect("enqueue OXR parse"),
    )
    .unwrap();
    let parse_task = wait_task_done(&engine, &pid, receipt.object_id.as_deref().unwrap(), 180).await;
    println!(
        "[2/4] Live OXR parse finished: status={:?} reason={:?}",
        parse_task.status, parse_task.reason
    );
    assert_eq!(
        parse_task.status,
        TaskStatus::Succeeded,
        "OXR parse failed: {:?}",
        parse_task.reason
    );

    let export_snap = store.export_snapshot(&pid).unwrap();
    let oxr_doc = export_snap
        .records
        .iter()
        .find(|r| r.kind == "canonical_document" && r.body["source_pdf"].as_str() == Some(&emd_id))
        .expect("OXR canonical_document");
    assert_eq!(oxr_doc.body["model"].as_str(), Some("oxr"));
    let oxr_md = oxr_doc.body["markdown"].as_str().unwrap();
    assert!(!oxr_md.contains("data:image/"), "base64 images must be extracted to files");
    assert!(oxr_md.contains("images/fig_001.png"));
    println!(
        "[2/4] OXR canonical_document: len={} chars, headings={}, formulas={}, passed_checks={}, issues={:?}",
        oxr_md.chars().count(),
        oxr_doc.body["quality"]["headings"],
        oxr_doc.body["quality"]["formulas"],
        oxr_doc.body["quality"]["passed_automatic_checks"],
        oxr_doc.body["quality"]["issues"],
    );

    // 4. Direct import of existing Dragomiretskiy2014_VMD.md (with assets/ images)
    let md_res = rpc(
        &engine,
        Command::ImportMarkdown {
            project_id: pid.clone(),
            paths: vec![vmd_md.to_string_lossy().into_owned()],
            source_pdf_id: None,
        },
    )
    .await
    .expect("import real VMD markdown");
    println!("[3/4] Imported Dragomiretskiy2014_VMD.md: {md_res}");
    assert_eq!(md_res["count"].as_u64(), Some(1));
    assert_eq!(md_res["linked_pdfs"].as_u64(), Some(1));
    assert_eq!(md_res["documents"][0]["source_pdf"].as_str(), Some(vmd_id.as_str()));
    assert!(md_res["documents"][0]["formulas"].as_u64().unwrap() > 10);

    // 5. Live AI assistant Q&A citing the imported VMD Markdown equations (if local LLM seeded)
    if seed_settings_path.is_file() {
        let chat_receipt: CommandReceipt = serde_json::from_value(
            rpc(
                &engine,
                Command::SendMessage {
                    project_id: pid.clone(),
                    content: "请直接根据已导入的 Variational Mode Decomposition (VMD) 论文全文，说明 ADMM 算法中模态 u_k 和中心频率 omega_k 的更新思路，并引用对应记录。".into(),
                    stage: None,
                    attachments: vec![],
                },
            )
            .await
            .expect("send chat"),
        )
        .unwrap();
        let chat_task =
            wait_task_done(&engine, &pid, chat_receipt.object_id.as_deref().unwrap(), 90).await;
        println!("[4/4] Live assistant chat status: {:?}", chat_task.status);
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
            .expect("assistant reply");
        println!(
            "[4/4] Assistant reply ({} chars): {}",
            reply.content.chars().count(),
            reply.content.chars().take(400).collect::<String>()
        );
        assert!(reply.content.contains("haopaper://record/"));
    }

    engine.stop();
    let _ = worker.await;
}

/// Live end-to-end test: after importing real parsed Markdown papers (VMD + EMD),
/// HAOPaper automatically triggers `propose_directions` and evaluates each direction's
/// novelty (1-10), difficulty (1-10 + 3-axis breakdown), tier, and evidence basis,
/// then verifies dossier export + integrity audit pass cleanly.
#[tokio::test]
#[ignore = "Live post-parse multi-direction proposal with novelty & difficulty evaluation"]
async fn live_post_parse_propose_directions_with_novelty_and_difficulty() {
    let corpus_root = PathBuf::from(
        std::env::var("HAOPAPER_CORPUS_ROOT")
            .unwrap_or_else(|_| "test-corpus/signal-processing".into()),
    );
    let vmd_md = corpus_root.join(r"01_VMD\Markdown\Dragomiretskiy2014_VMD.md");
    let emd_md = corpus_root.join(r"04_EMD\Markdown\Flandrin2004_EMD_FilterBank.md");
    assert!(vmd_md.is_file(), "missing VMD md");
    let mut md_paths = vec![vmd_md.to_string_lossy().into_owned()];
    if emd_md.is_file() {
        md_paths.push(emd_md.to_string_lossy().into_owned());
    }

    let run_stamp: String = now()
        .chars()
        .filter(|c| c.is_ascii_digit())
        .take(14)
        .collect();
    let test_base = PathBuf::from("test-runs/directions-e2e");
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

    assert!(seed_settings_path.is_file(), "need seeded local LLM settings");
    let current: Settings =
        serde_json::from_value(rpc(&engine, Command::ReadSettings).await.unwrap()).unwrap();
    let mut seeded: Settings =
        serde_json::from_str(&std::fs::read_to_string(&seed_settings_path).unwrap()).unwrap();
    seeded.revision = current.revision;
    rpc(&engine, Command::SaveSettings { settings: seeded })
        .await
        .expect("seed settings");

    let worker = tokio::spawn(engine.clone().run());

    let project: Project = serde_json::from_value(
        rpc(
            &engine,
            Command::CreateProject {
                title: "模态分解研究方向自动评估实测".into(),
                brief: "基于已解析的 VMD 与 EMD 经典论文，自动提出多个具体研究方向并评估创新性与实现难度".into(),
                run_mode: Some(RunMode::Full),
            },
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let pid = project.id.clone();

    // Importing Markdown when an LLM is configured should automatically trigger `propose_directions`!
    let md_res = rpc(
        &engine,
        Command::ImportMarkdown {
            project_id: pid.clone(),
            paths: md_paths,
            source_pdf_id: None,
        },
    )
    .await
    .expect("import markdown");
    let task_id = md_res["auto_directions_task_id"]
        .as_str()
        .expect("auto_directions_task_id must be queued after import")
        .to_owned();
    println!("[1/3] Markdown imported ({} docs) -> auto-queued propose_directions task={task_id}", md_res["count"]);

    let done = wait_task_done(&engine, &pid, &task_id, 180).await;
    assert_eq!(
        done.status,
        TaskStatus::Succeeded,
        "propose_directions failed: {:?}",
        done.reason
    );

    let export_snap = store.export_snapshot(&pid).unwrap();
    let ideas: Vec<&Record> = export_snap
        .records
        .iter()
        .filter(|r| r.kind == "candidate_idea")
        .collect();
    println!("[2/3] Generated {} detailed research directions:", ideas.len());
    assert!(ideas.len() >= 3, "expected at least 3 directions, got {}", ideas.len());
    for (idx, idea) in ideas.iter().enumerate() {
        let a = &idea.body["assessment"];
        let nov = a["novelty_score"].as_u64().unwrap();
        let diff = a["difficulty_score"].as_u64().unwrap();
        let bd = &a["difficulty_breakdown"];
        let t = bd["theory_difficulty"].as_u64().unwrap();
        let e = bd["engineering_difficulty"].as_u64().unwrap();
        let c = bd["data_compute_difficulty"].as_u64().unwrap();
        assert!((1..=10).contains(&nov));
        assert!((1..=10).contains(&diff));
        assert!((1..=5).contains(&t) && (1..=5).contains(&e) && (1..=5).contains(&c));
        assert!(!idea.source_refs.is_empty());
        println!(
            "  #{}: [{}] {} | 创新 {}/10({}) | 难度 {}/10({}) [理{}/工{}/算{}] | 周期: {}",
            idx + 1,
            a["recommendation_tier"].as_str().unwrap_or(""),
            idea.title,
            nov,
            a["novelty_level"].as_str().unwrap_or(""),
            diff,
            a["difficulty_level"].as_str().unwrap_or(""),
            t,
            e,
            c,
            bd["estimated_cycle"].as_str().unwrap_or(""),
        );
    }

    // Verify dossier Markdown export includes innovation/difficulty assessments & integrity passes
    let dossier = rpc(
        &engine,
        Command::WorkflowExport {
            project_id: pid.clone(),
            kind: "dossier".into(),
            write_file: false,
        },
    )
    .await
    .unwrap();
    let dossier_md = dossier["content"].as_str().unwrap();
    assert!(dossier_md.contains("创新性："));
    assert!(dossier_md.contains("难度："));
    assert!(dossier_md.contains("【已有证据】"));

    let audit = haopaper_integrity::audit(&export_snap);
    println!(
        "[3/3] Dossier rendered ({} chars), IntegrityAudit passed={} critical={}",
        dossier_md.chars().count(),
        audit.passed,
        audit.counts.get("critical").copied().unwrap_or(0)
    );
    assert!(audit.passed, "integrity findings: {:?}", audit.findings);

    engine.stop();
    let _ = worker.await;
}
