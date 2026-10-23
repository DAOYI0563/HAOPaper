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
        },
        formal: true,
    }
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
