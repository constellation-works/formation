#![allow(clippy::unwrap_used, reason = "test failures should panic")]

use crate::command::common::contract::{
    CliVersion, GlobalOptions, ResolvedTarget, TargetErrorRender, TargetInput, resolve_target_pure,
};
use crate::output::Mode;

fn input(
    room_flag: Option<&str>,
    room_pos: Option<&str>,
    require_explicit: bool,
    legacy_mail_conflict: bool,
    mode: Mode,
) -> TargetInput {
    TargetInput {
        room_flag: room_flag.map(str::to_owned),
        room_pos: room_pos.map(str::to_owned),
        require_explicit,
        command_name: "test",
        legacy_mail_conflict,
        uses_env_default: true,
        mode,
    }
}

#[test]
fn pure_selector_resolution_rejects_conflicts_and_emits_v2_warnings() {
    let v1_group = GlobalOptions {
        cli_version: CliVersion::V1,
        group: Some("g-1".to_owned()),
    };
    let v2_none = GlobalOptions {
        cli_version: CliVersion::V2,
        group: None,
    };
    let v1_none = GlobalOptions::default();

    // Conflicting CLI selectors reject regardless of CLI version.
    let err = resolve_target_pure(
        &v1_group,
        &input(Some("g-2"), None, false, false, Mode::Json),
        false,
        false,
    )
    .unwrap_err();
    assert_eq!(err.code, "group_selector_conflict");
    assert_eq!(err.render, TargetErrorRender::ContractUsage);

    let err = resolve_target_pure(
        &v1_group,
        &input(None, Some("g-2"), false, false, Mode::Json),
        false,
        false,
    )
    .unwrap_err();
    assert_eq!(err.code, "group_selector_conflict");

    // Legacy mail --room + ROOM preserves mail's JSON code in non-human mode and clap form
    // in human mode.
    let err = resolve_target_pure(
        &v1_none,
        &input(Some("a"), Some("a"), false, true, Mode::Json),
        false,
        false,
    )
    .unwrap_err();
    assert_eq!(err.code, "room_selector_conflict");
    assert_eq!(err.render, TargetErrorRender::LegacyMailJsonConflict);

    let err = resolve_target_pure(
        &v1_none,
        &input(Some("a"), Some("a"), false, true, Mode::Human),
        false,
        false,
    )
    .unwrap_err();
    assert_eq!(err.render, TargetErrorRender::LegacyClapRoomConflict);

    // Explicit target required (roster apply): --group satisfies it, none refuses.
    assert_eq!(
        resolve_target_pure(
            &v1_group,
            &input(None, None, true, false, Mode::Json),
            true,
            true,
        )
        .unwrap(),
        ResolvedTarget {
            explicit: Some("g-1".to_owned()),
            warning: None,
        }
    );
    let err = resolve_target_pure(
        &v1_none,
        &input(None, None, true, false, Mode::Json),
        false,
        false,
    )
    .unwrap_err();
    assert_eq!(err.code, "group_selector_required");

    // Conflicting env vars refuse when no CLI selector overrides them, and do not conflict when
    // an explicit CLI selector overrides them.
    let err = resolve_target_pure(
        &v2_none,
        &input(None, None, false, false, Mode::Json),
        true,
        false,
    )
    .unwrap_err();
    assert_eq!(err.code, "group_selector_conflict");

    // Under v1, legacy --room / ROOM / FORMATION_ROOM emit no deprecation warnings.
    for (flag, pos, legacy_env) in [
        (Some("g-1"), None, false),
        (None, Some("g-1"), false),
        (None, None, true),
    ] {
        let resolved = resolve_target_pure(
            &v1_none,
            &input(flag, pos, false, false, Mode::Json),
            false,
            legacy_env,
        )
        .unwrap();
        assert_eq!(resolved.warning, None);
    }

    // Under v2, legacy --room / ROOM / FORMATION_ROOM emit warnings naming their replacements.
    for (flag, pos, legacy_env, expected_old, expected_new) in [
        (Some("g-1"), None, false, "--room", "--group"),
        (None, Some("g-1"), false, "ROOM", "--group"),
        (None, None, true, "FORMATION_ROOM", "FORMATION_GROUP"),
    ] {
        let resolved = resolve_target_pure(
            &v2_none,
            &input(flag, pos, false, false, Mode::Json),
            false,
            legacy_env,
        )
        .unwrap();
        let warning = resolved.warning.unwrap();
        assert!(warning.contains(expected_old), "{warning}");
        assert!(warning.contains(expected_new), "{warning}");
    }
}
