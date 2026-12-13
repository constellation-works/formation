use crate::contract::{ProcedureEvidenceMode, ProcedureStepInput};

#[test]
fn step_revision_matches_sha256_vector() {
    let step = ProcedureStepInput {
        id: "inspect-workspace".to_owned(),
        instructions: "Inspect the workspace.".to_owned(),
        evidence: ProcedureEvidenceMode::IndependentReader,
        reader: Some("workspace-health".to_owned()),
    };

    assert_eq!(
        step.revision(),
        "sha256:3e1f43daef3d22fe297ccc0883c7dd0b87425b232a02c09ae68553fa284f12b8"
    );
}

#[test]
fn step_revision_changes_on_any_semantic_field() {
    let base = ProcedureStepInput {
        id: "inspect-workspace".to_owned(),
        instructions: "Inspect the workspace.".to_owned(),
        evidence: ProcedureEvidenceMode::IndependentReader,
        reader: Some("workspace-health".to_owned()),
    };
    let same = base.clone();
    assert_eq!(base.revision(), same.revision());
    assert!(base.revision().starts_with("sha256:"));
    assert_eq!(base.revision().len(), "sha256:".len() + 64);

    let diff_instructions = ProcedureStepInput {
        instructions: "Inspect the assigned workspace.".to_owned(),
        ..base.clone()
    };
    assert_ne!(base.revision(), diff_instructions.revision());

    let diff_reader = ProcedureStepInput {
        reader: Some("other-reader".to_owned()),
        ..base.clone()
    };
    assert_ne!(base.revision(), diff_reader.revision());

    let diff_evidence = ProcedureStepInput {
        evidence: ProcedureEvidenceMode::SelfReport,
        reader: None,
        ..base.clone()
    };
    assert_ne!(base.revision(), diff_evidence.revision());
}
