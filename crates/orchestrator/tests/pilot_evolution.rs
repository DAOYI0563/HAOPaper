use haopaper_domain::*;
use haopaper_orchestrator::Engine;
use haopaper_storage::{CredentialStore, Store};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    sync::Arc,
    time::Duration,
};

#[tokio::test]
async fn feedback_creates_a_new_unverified_candidate_with_lineage() -> anyhow::Result<()> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let address = listener.local_addr()?;
    let server = std::thread::spawn(move || -> anyhow::Result<()> {
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        let mut socket = loop {
            match listener.accept() {
                Ok((socket, _)) => break socket,
                Err(error)
                    if error.kind() == std::io::ErrorKind::WouldBlock
                        && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(10))
                }
                Err(error) => return Err(error.into()),
            }
        };
        socket.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut bytes = Vec::new();
        let mut buffer = [0u8; 8192];
        let header_end = loop {
            let count = socket.read(&mut buffer)?;
            anyhow::ensure!(count > 0, "request ended before headers");
            bytes.extend_from_slice(&buffer[..count]);
            if let Some(index) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                break index + 4;
            }
        };
        let size = String::from_utf8_lossy(&bytes[..header_end])
            .lines()
            .find_map(|line| {
                line.to_lowercase()
                    .strip_prefix("content-length:")
                    .and_then(|s| s.trim().parse::<usize>().ok())
            })
            .ok_or_else(|| anyhow::anyhow!("missing content length"))?;
        while bytes.len() < header_end + size {
            let count = socket.read(&mut buffer)?;
            anyhow::ensure!(count > 0, "incomplete request");
            bytes.extend_from_slice(&buffer[..count]);
        }
        let request: Value = serde_json::from_slice(&bytes[header_end..header_end + size])?;
        let input: Value = serde_json::from_str(
            request["messages"]
                .as_array()
                .unwrap()
                .iter()
                .find(|message| message["role"] == "user")
                .unwrap()["content"][0]["text"]
                .as_str()
                .unwrap(),
        )?;
        let original = input["previous_idea"]["ref"].clone();
        let feedback = input["feedback"]["ref"].clone();
        let candidate = json!({"title":"Revised hypothesis","research_question":"Does adaptation help?","real_world_problem":"Noise",
            "importance":"Reliability","challenged_assumption":"Static trust","new_mechanism":"Adapt trust to observed uncertainty",
            "mathematical_core":"A bounded adaptive weight","expected_theoretical_contribution":"A testable condition",
            "expected_engineering_contribution":"Improved robustness","why_now":"Available data","closest_prior_work":[],
            "limitation_refs":input["previous_idea"]["body"]["idea"]["limitation_refs"],"novelty_hypothesis":"Requires literature review","falsifier":"No gain under noise",
            "minimum_pilot":"Paired comparison","simulation_plan":"Same seeds","hardware_plan":null,
            "failure_value":"Clarify limits","risks":[],"evidence_refs":[original,feedback]});
        let body = json!({"id":"fixture","model":"fixture-model","choices":[{"index":0,"message":{"role":"assistant","content":candidate.to_string()},"finish_reason":"stop"}],"usage":{"prompt_tokens":10,"completion_tokens":10,"total_tokens":20}}).to_string();
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )?;
        Ok(())
    });

    let directory = tempfile::tempdir()?;
    let store = Arc::new(Store::open(directory.path().join("workspace"))?);
    let credentials = Arc::new(CredentialStore::new(directory.path().join("credentials"))?);
    let mut settings = store.settings()?;
    settings.providers.push(serde_json::from_value(json!({"id":"local","name":"fixture","revision":1,"enabled":true,"protocol":"openai_chat_completions","base_url":format!("http://{address}"),"endpoint":null,"credential_ref":null,"auth_header":null,"models":[{"id":"fixture-model","identity":"fixture-model","capabilities":["json_object"]}],"models_endpoint":null,"anthropic_version":null}))?);
    settings.routes.push(ModelRoute {
        id: "default".into(),
        revision: 1,
        project_id: None,
        stage: None,
        role: None,
        primary: ModelRef {
            provider_id: "local".into(),
            model: "fixture-model".into(),
        },
        fallbacks: vec![],
        required_capabilities: Default::default(),
        system_prompt: String::new(),
        parameters: Default::default(),
    });
    store.save_settings(&new_id(), settings)?;
    let project: Project =
        serde_json::from_value(store.create_project(&new_id(), "pilot", "Compare a mechanism")?)?;
    let evidence = Record {
        id: new_id(),
        project_id: project.id.clone(),
        run_id: Some(project.active_run_id.clone()),
        branch_id: None,
        revision: 1,
        research_revision: 1,
        kind: "research_limitation".into(),
        title: "Bottleneck".into(),
        body: json!({}),
        evidence_kind: EvidenceKind::Inference,
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: None,
        created_at: now(),
    };
    store.insert_record(&evidence)?;
    let evidence_ref = ObjectRef {
        id: evidence.id.clone(),
        revision: 1,
    };
    let original = Record {
        id: new_id(),
        kind: "candidate_idea".into(),
        title: "Original hypothesis".into(),
        body: json!({"idea":{"title":"Original hypothesis","research_question":"Does weighting help?","real_world_problem":"Noise","importance":"Reliability","challenged_assumption":"Static trust","new_mechanism":"Fixed weighting","mathematical_core":"Fixed weight","expected_theoretical_contribution":"Testable condition","expected_engineering_contribution":"Robustness","why_now":"Data","closest_prior_work":[],"limitation_refs":[evidence_ref],"novelty_hypothesis":"Unknown","falsifier":"No gain","minimum_pilot":"Paired run","simulation_plan":"Same seeds","hardware_plan":null,"failure_value":"Clarify failure","risks":[],"evidence_refs":[evidence_ref]}}),
        evidence_kind: EvidenceKind::Hypothesis,
        source_refs: vec![evidence_ref.clone()],
        ..evidence.clone()
    };
    store.insert_record(&original)?;
    let original_ref = ObjectRef {
        id: original.id.clone(),
        revision: 1,
    };
    let branch: ResearchBranch = serde_json::from_value(store.create_candidate_pilot(
        &new_id(),
        &project.id,
        original_ref.clone(),
        1,
        8,
    )?)?;
    store.start_branch(
        &new_id(),
        &project.id,
        &branch.id,
        Stage::TheoryFormulation,
        vec![],
    )?;
    let feedback = Record {
        id: new_id(),
        branch_id: Some(branch.id.clone()),
        kind: "failure_report".into(),
        title: "Implementation failed".into(),
        body: json!({"reason":"Fixture execution failed","scientific_rejection":false}),
        source_refs: vec![],
        ..original.clone()
    };
    store.insert_record(&feedback)?;
    let feedback_ref = ObjectRef {
        id: feedback.id.clone(),
        revision: 1,
    };
    store.enqueue_candidate_evolution(&new_id(), &project.id, &branch.id, feedback_ref.clone())?;
    let engine = Engine::new(store.clone(), credentials)?;
    let worker = tokio::spawn(engine.clone().run());
    let evolved = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let page = store
                .records(&project.id, Some("candidate_idea"), "", 0, 100)
                .unwrap();
            if let Some(record) = page
                .items
                .into_iter()
                .find(|record| record.branch_id.as_deref() == Some(branch.id.as_str()))
            {
                break record;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await?;
    assert_eq!(evolved.body["origin"], "pilot_evolution");
    assert_eq!(evolved.body["novelty_status"], "unverified");
    assert_eq!(
        evolved.body["idea"]["limitation_refs"],
        json!([evidence_ref])
    );
    assert!(evolved.source_refs.contains(&original_ref));
    assert!(evolved.source_refs.contains(&feedback_ref));
    assert_eq!(store.branches(&project.id)?.len(), 2);
    engine.stop();
    worker.await?;
    server
        .join()
        .map_err(|_| anyhow::anyhow!("mock server panicked"))??;
    Ok(())
}
