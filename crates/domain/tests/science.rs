use haopaper_domain::*;
use serde_json::json;

fn reference(id: &str) -> ObjectRef {
    ObjectRef {
        id: id.into(),
        revision: 1,
    }
}
fn turn(role: &str, phase: &str, model: &str) -> DebateTurn {
    DebateTurn {
        role: role.into(),
        phase: phase.into(),
        model_identity: model.into(),
        trace_ref: reference(phase),
        statement: DebateStatement {
            position: "position".into(),
            arguments: vec!["argument".into()],
            evidence_refs: vec![reference("evidence")],
            unresolved: vec![],
        },
    }
}
fn debate() -> DebateSession {
    DebateSession {
        idea_ref: reference("idea"),
        turns: vec![
            turn("proposer", "proposal", "a"),
            turn("lead_skeptic", "challenge", "b"),
            turn("proposer", "response", "a"),
            turn("lead_skeptic", "recheck", "b"),
        ],
        judge_model: "c".into(),
        judge_trace: reference("judge"),
        judgment: DebateJudgment {
            verdict: DebateVerdict::Survived,
            rationale: "reviewed".into(),
            evidence_refs: vec![reference("evidence")],
            unresolved: vec![],
            required_changes: vec![],
            conforms_to_user_scope: true,
            evidence_gaps: vec![],
            promising_core: String::new(),
        },
        formal: true,
    }
}

/// An `insufficient_evidence` verdict is only admissible with concrete gaps and
/// a testable core, so the debate can never dead-end without a next step.
#[test]
fn insufficient_evidence_must_carry_gaps_and_a_promising_core() {
    let mut session = debate();
    session.judgment.verdict = DebateVerdict::InsufficientEvidence;
    assert!(
        session.validate().is_err(),
        "证据不足必须给出具体缺口"
    );
    session.judgment.evidence_gaps = vec![EvidenceGap {
        gap: "缺少同预算下的对照实验".into(),
        why_it_matters: "无法判断增益来自机制还是调参".into(),
        closing_probe: "compressed sensing impulsive noise benchmark".into(),
    }];
    assert!(
        session.validate().is_err(),
        "缺口齐了但仍要写明可检验核心"
    );
    session.judgment.promising_core = "把噪声强度作为可辨识参数估计".into();
    assert!(session.validate().is_ok());
    session.judgment.evidence_gaps[0].closing_probe = "  ".into();
    assert!(
        session.validate().is_err(),
        "空白的补证办法不能算缺口"
    );
    // A real rejection keeps the old, stricter-free contract.
    let mut rejected = debate();
    rejected.judgment.verdict = DebateVerdict::Reject;
    assert!(rejected.validate().is_ok());
}

#[test]
fn three_role_names_do_not_make_three_models() {
    let mut session = debate();
    assert!(session.validate().is_ok());
    session.judge_model = "a".into();
    assert!(session.validate().is_err());
    session = debate();
    session.turns[2].model_identity = "b".into();
    assert!(
        session.validate().is_err(),
        "fallback cannot collide with the skeptic"
    );
    session = debate();
    session.turns.remove(3);
    assert!(session.validate().is_err(), "recheck is required");
}

#[test]
fn inferred_requirements_cannot_masquerade_as_user_quotes() {
    let mut context:ResearchContext=serde_json::from_value(json!({"understanding":"explore estimates","user_goals":[{"text":"robust estimate","quote":"研究稳健估计"}],"user_constraints":[],"inferences":[],"research_questions":["variance?"],"missing_information":[],"plan":{"scope":"estimate","required_evidence":["PDF"],"experiment_route":["simulation"],"completion_conditions":["reproduce"]}})).unwrap();
    assert!(context.validate("我想研究稳健估计。").is_ok());
    context.user_constraints.push(GroundedStatement {
        text: "only Gaussian noise".into(),
        quote: "必须使用高斯噪声".into(),
    });
    assert!(context.validate("我想研究稳健估计。").is_err());
}

fn theory() -> TheoryPackage {
    serde_json::from_value(json!({"idea_ref":{"id":"idea","revision":1},"problem_definition":"estimate","system_model":"X=mu+noise","notation":[{"symbol":"mu","definition":"mean","unit":"dimensionless","domain":"R"}],"assumptions":[{"id":"a1","statement":"finite variance","justification":"scope","provisional":true,"evidence_refs":[]}],"mathematical_derivation":"variance computation","claims":[{"id":"c1","kind":"proposition","statement":"variance decreases","assumptions":["a1"],"derivation":"calculation","proof_status":"proof_pending","proof":"","proof_obligations":["show independence"],"falsifier":"variance grows","evidence_refs":[]}],"algorithm":"sample mean","complexity":"O(n)","boundary_conditions":["n>1"],"counterexamples":["infinite variance"],"rival_explanations":["bias"],"literature_comparison":[],"executable_model":"mean(x)"})).unwrap()
}

#[test]
fn executable_pending_proof_is_valid_but_proved_without_a_proof_is_not() {
    let mut t = theory();
    assert!(t.validate().is_ok());
    t.claims[0].proof_status = ProofStatus::Proved;
    assert!(t.validate().is_err());
    t = theory();
    t.claims[0].assumptions.push("invented".into());
    assert!(t.validate().is_err());
}

#[test]
fn every_theory_claim_requires_a_discriminating_experiment() {
    let t = theory();
    let mut design:ExperimentDesign=serde_json::from_value(json!({"theory_ref":{"id":"theory","revision":1},"purpose":"exploration","experiments":[{"id":"e1","claim_ids":["c1"],"name":"variance test","purpose":"exploration","metric":"variance","unit":"dimensionless","parameters":{"n":[10,100]},"seeds":[1,2,3],"baseline_refs":[],"support_condition":"decreasing","falsifier":"growing","inconclusive_condition":"wide interval","tests":["boundary","sensitivity"]}],"comparison_conditions":["same samples"],"missing_baselines":[],"unresolved_proofs":["show independence"]})).unwrap();
    assert!(design.validate(&t).is_ok());
    design.experiments[0].claim_ids = vec!["not-in-theory".into()];
    assert!(design.validate(&t).is_err());
    design.experiments[0].claim_ids = vec!["c1".into()];
    design.experiments[0].seeds.clear();
    assert!(design.validate(&t).is_err());
}

#[test]
fn execution_parameters_reject_prose_but_accept_machine_values() {
    let t = theory();
    let mut design:ExperimentDesign=serde_json::from_value(json!({"theory_ref":{"id":"theory","revision":1},"purpose":"exploration","experiments":[{"id":"e1","claim_ids":["c1"],"name":"variance test","purpose":"exploration","metric":"variance","unit":"dimensionless","parameters":{"tol":1e-6,"grid":[10,100],"mode":"normalized","noise":{"sigma":0.01}},"seeds":[1,2,3],"baseline_refs":[],"support_condition":"decreasing","falsifier":"growing","inconclusive_condition":"wide interval","tests":["boundary","sensitivity"]}],"comparison_conditions":["same samples"],"missing_baselines":[],"unresolved_proofs":["show independence"]})).unwrap();
    assert!(design.validate(&t).is_ok());
    design.experiments[0].parameters = json!({"tol":"相邻迭代相对变化 < 1e-6"});
    let error = design.validate(&t).unwrap_err();
    assert_eq!(error.code, "invalid_parameters");
    assert!(error.message.contains("tol"), "{}", error.message);
    design.experiments[0].parameters = json!({"tol":null});
    assert!(design.validate(&t).is_err());
    design.experiments[0].parameters = json!({"tol":1e-6,"说明":"放错位置"});
    assert!(design.validate(&t).is_err());
}

fn simulation_manifest() -> SimulationManifest {
    serde_json::from_value(json!({
        "contract_version":1,"id":"00000000-0000-4000-8000-000000000001",
        "project_id":"00000000-0000-4000-8000-000000000002","run_id":"00000000-0000-4000-8000-000000000003",
        "attempt_id":"00000000-0000-4000-8000-000000000004","research_revision":1,
        "theory_ref":{"id":"t","revision":1},"experiment_ref":{"id":"e","revision":1},"code_ref":{"id":"c","revision":1},
        "git_commit":null,"purpose":"exploration","proof_obligation_refs":[],"language":"python",
        "target_id":"remote","runtime_profile_id":"python","runtime_version":"3.13","executable":"python3",
        "uv_executable":null,"environment_directory":"/tmp/env","environment_setup_revision":1,
        "dependencies":[],"dependency_snapshot":"none","required_toolboxes":[],"entrypoint":"run.py",
        "test_entrypoint":"test.py","parameter_space":{},"seeds":[1],"baseline_implementations":[],
        "shards":[{"id":"00000000-0000-4000-8000-000000000005","seed":1,"parameters":{},"experiment_id":"smoke","baseline":null}],
        "metrics":[{"name":"success_rate","unit":"ratio","definition":"fraction","direction":"maximize"},
                   {"name":"ci_width","unit":"ratio","definition":"width","direction":"minimize"}],
        "cpu":2,"memory_mb":512,"gpu_devices":[],"expected_outputs":[],"operation_timeout_seconds":45,
        "heartbeat_seconds":3,"result_schema":1,
        "owner":{"run_id":"00000000-0000-4000-8000-000000000003","instance_id":"instance","generation":1}
    })).unwrap()
}

#[test]
fn every_declared_metric_must_appear_in_the_shard_result() {
    let manifest = simulation_manifest();
    let shard = manifest.shards[0].clone();
    let result = |metrics: serde_json::Value| ShardResult {
        schema_version: 1,
        run_id: manifest.run_id.clone(),
        attempt_id: manifest.attempt_id.clone(),
        shard_id: shard.id.clone(),
        seed: shard.seed,
        parameters: shard.parameters.clone(),
        metrics: serde_json::from_value(metrics).unwrap(),
        files: vec![],
        notes: vec![],
    };
    let full = result(json!([
        {"name":"success_rate","unit":"ratio","value":0.5,"standard_error":0.05,"sample_count":10,"method":"main","conditions":{}},
        {"name":"ci_width","unit":"ratio","value":null,"standard_error":null,"sample_count":null,"method":"main","conditions":{}}
    ]));
    assert!(full.validate(&manifest, &shard).is_ok());
    let missing = result(json!([
        {"name":"success_rate","unit":"ratio","value":0.5,"standard_error":0.05,"sample_count":10,"method":"main","conditions":{}}
    ]));
    let error = missing.validate(&manifest, &shard).unwrap_err();
    assert_eq!(error.code, "missing_metrics");
    assert!(error.message.contains("ci_width"), "{}", error.message);
}

#[test]
fn baseline_implementation_path_must_name_a_code_file() {
    let mut code: SimulationCode = serde_json::from_value(json!({
        "language":"python","entrypoint":"run.py","test_entrypoint":"test.py",
        "files":[{"path":"run.py","content":"print(1)"},{"path":"test.py","content":"print(2)"},{"path":"haopaper_model.py","content":"def run(c):\n    return {}\n"}],
        "dependencies":[],"required_toolboxes":[],
        "baseline_implementations":[{
            "id":"omp","paper_ref":{"id":"p","revision":1},"source_kind":"paper_reimplementation",
            "source_url":null,"upstream_version":null,"implementation_path":"run.py",
            "local_changes":[],"reimplementation_basis":["fixed K steps"],"missing_materials":[],
            "execution_state":"not_run","reproduction_state":"not_checked","comparison_conditions":[]
        }]
    })).unwrap();
    assert!(code.validate().is_ok());
    assert!(code.baseline_implementations[0].entry_symbol.is_none());
    code.baseline_implementations[0].implementation_path = "run.py:omp".into();
    let error = code.validate().unwrap_err();
    assert_eq!(error.code, "missing_baseline");
    assert!(error.message.contains("run.py:omp"), "{}", error.message);
}

#[test]
fn baseline_path_symbol_form_is_accepted() {
    let mut code: SimulationCode = serde_json::from_value(json!({
        "language":"python","entrypoint":"run.py","test_entrypoint":"test.py",
        "files":[{"path":"run.py","content":"print(1)"},{"path":"test.py","content":"print(2)"},{"path":"haopaper_model.py","content":"def run(c):\n    return {}\n"}],
        "dependencies":[],"required_toolboxes":[],
        "baseline_implementations":[{
            "id":"omp","paper_ref":{"id":"p","revision":1},"source_kind":"paper_reimplementation",
            "source_url":null,"upstream_version":null,"implementation_path":"haopaper_model.py::_receiver_ber",
            "local_changes":[],"reimplementation_basis":["Volterra equalizer"],"missing_materials":[],
            "execution_state":"not_run","reproduction_state":"not_checked","comparison_conditions":[]
        }]
    })).unwrap();
    assert!(code.validate().is_ok());
    let baseline = &code.baseline_implementations[0];
    assert_eq!(baseline.implementation_path, "haopaper_model.py::_receiver_ber");
    assert_eq!(baseline.entry_symbol.as_deref(), Some("_receiver_ber"));

    // The symbol must not silently swallow an invalid path: a path with a
    // separator still has to be a real relative file in the bundle.
    code.baseline_implementations[0].implementation_path =
        "nonexistent.py::_receiver_ber".into();
    let error = code.validate().unwrap_err();
    assert_eq!(error.code, "missing_baseline");
    assert!(error.message.contains("nonexistent.py::_receiver_ber"), "{}", error.message);

    // An empty symbol ("path::") is rejected, not silently accepted.
    code.baseline_implementations[0].implementation_path = "run.py::".into();
    let error = code.validate().unwrap_err();
    assert_eq!(error.code, "missing_baseline");
    assert!(error.message.contains("entry_symbol 不能为空"), "{}", error.message);

    // A bare path with no separator still carries no entry symbol.
    code.baseline_implementations[0].implementation_path = "run.py".into();
    assert!(code.validate().is_ok());
    assert!(code.baseline_implementations[0].entry_symbol.is_none());
}

fn assert_rejected_path(code: &mut SimulationCode, path: &str) {
    code.baseline_implementations[0].implementation_path = path.into();
    let error = code.validate().unwrap_err();
    assert_eq!(error.code, "missing_baseline", "{}", error.message);
    assert!(
        error.message.contains(path),
        "error message must name the offending path, got: {}",
        error.message
    );
}

#[test]
fn baseline_path_symbol_form_rejects_invalid_file_parts() {
    let mut code: SimulationCode = serde_json::from_value(json!({
        "language":"python","entrypoint":"run.py","test_entrypoint":"test.py",
        "files":[{"path":"run.py","content":"print(1)"},{"path":"test.py","content":"print(2)"},{"path":"haopaper_model.py","content":"def run(c):\n    return {}\n"}],
        "dependencies":[],"required_toolboxes":[],
        "baseline_implementations":[{
            "id":"omp","paper_ref":{"id":"p","revision":1},"source_kind":"paper_reimplementation",
            "source_url":null,"upstream_version":null,"implementation_path":"haopaper_model.py::_receiver_ber",
            "local_changes":[],"reimplementation_basis":["Volterra equalizer"],"missing_materials":[],
            "execution_state":"not_run","reproduction_state":"not_checked","comparison_conditions":[]
        }]
    })).unwrap();
    assert!(code.validate().is_ok());

    // A parent-directory escape must be rejected even when paired with a symbol.
    assert_rejected_path(&mut code, "../x.py::f");
    // An absolute path is rejected, symbol or not.
    assert_rejected_path(&mut code, "/abs/path.py::f");
    assert_rejected_path(&mut code, "/abs/path.py");
    // An empty file part ("::sym") is rejected, not silently accepted.
    assert_rejected_path(&mut code, "::f");
}
