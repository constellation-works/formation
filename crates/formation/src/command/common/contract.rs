//! CLI contract version selection and centralized `--group` / `--room` resolution.

use clap::ValueEnum;
use formation_core::Env;
use std::process::ExitCode;

use crate::output::{self, Mode};

/// Public CLI contract version selected by `--cli-version`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub(crate) enum CliVersion {
    #[value(name = "1")]
    #[default]
    V1,
    #[value(name = "2")]
    V2,
}

/// Global contract and target inputs parsed at the root CLI.
#[derive(Clone, Debug, Default)]
pub(crate) struct GlobalOptions {
    pub(crate) cli_version: CliVersion,
    pub(crate) group: Option<String>,
}

/// How a contextual command handles room/group selector resolution.
pub(crate) struct TargetInput {
    pub(crate) room_flag: Option<String>,
    pub(crate) room_pos: Option<String>,
    pub(crate) require_explicit: bool,
    pub(crate) command_name: &'static str,
    pub(crate) legacy_mail_conflict: bool,
    pub(crate) uses_env_default: bool,
    pub(crate) mode: Mode,
}

/// Resolved explicit selector and any STD-01 R35 deprecation warning to write to stderr.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ResolvedTarget {
    pub(crate) explicit: Option<String>,
    pub(crate) warning: Option<&'static str>,
}

/// Selector conflict or missing required selector detected before store or stdin access.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TargetError {
    pub(crate) code: &'static str,
    pub(crate) message: String,
    pub(crate) render: TargetErrorRender,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TargetErrorRender {
    ContractUsage,
    LegacyClapRoomConflict,
    LegacyMailJsonConflict,
}

/// Pure selector conflict check and deprecation warning resolution.
pub(crate) fn resolve_target_pure(
    global: &GlobalOptions,
    input: &TargetInput,
    has_conflicting_env: bool,
    uses_legacy_room_env: bool,
) -> Result<ResolvedTarget, TargetError> {
    if global.group.is_some() && input.room_flag.is_some() {
        return Err(TargetError {
            code: "group_selector_conflict",
            message: "--room cannot be used with --group; choose one group selector".to_owned(),
            render: TargetErrorRender::ContractUsage,
        });
    }
    if global.group.is_some() && input.room_pos.is_some() {
        return Err(TargetError {
            code: "group_selector_conflict",
            message: "ROOM cannot be used with --group; choose one group selector".to_owned(),
            render: TargetErrorRender::ContractUsage,
        });
    }
    if input.room_flag.is_some() && input.room_pos.is_some() {
        if input.legacy_mail_conflict && input.mode != Mode::Human {
            return Err(TargetError {
                code: "room_selector_conflict",
                message: "ROOM cannot be used with --room; choose one room selector".to_owned(),
                render: TargetErrorRender::LegacyMailJsonConflict,
            });
        }
        return Err(TargetError {
            code: "room_selector_conflict",
            message: "ROOM cannot be used with --room".to_owned(),
            render: TargetErrorRender::LegacyClapRoomConflict,
        });
    }
    if input.require_explicit
        && global.group.is_none()
        && input.room_flag.is_none()
        && input.room_pos.is_none()
    {
        return Err(TargetError {
            code: "group_selector_required",
            message: format!(
                "one of --group, --room, or ROOM is required for {}",
                input.command_name
            ),
            render: TargetErrorRender::ContractUsage,
        });
    }
    if let Some(group) = &global.group {
        return Ok(ResolvedTarget {
            explicit: Some(group.clone()),
            warning: None,
        });
    }
    if let Some(room) = &input.room_flag {
        return Ok(ResolvedTarget {
            explicit: Some(room.clone()),
            warning: (global.cli_version == CliVersion::V2)
                .then_some("--room is deprecated under --cli-version 2; use --group instead"),
        });
    }
    if let Some(room) = &input.room_pos {
        return Ok(ResolvedTarget {
            explicit: Some(room.clone()),
            warning: (global.cli_version == CliVersion::V2).then_some(
                "positional ROOM is deprecated under --cli-version 2; use --group instead",
            ),
        });
    }
    if input.uses_env_default && has_conflicting_env {
        return Err(TargetError {
            code: "group_selector_conflict",
            message: "FORMATION_GROUP cannot be used with FORMATION_ROOM; set one or pass --group"
                .to_owned(),
            render: TargetErrorRender::ContractUsage,
        });
    }
    let warning =
        (global.cli_version == CliVersion::V2 && input.uses_env_default && uses_legacy_room_env)
            .then_some(
                "FORMATION_ROOM is deprecated under --cli-version 2; use FORMATION_GROUP instead",
            );
    Ok(ResolvedTarget {
        explicit: None,
        warning,
    })
}

/// Validate target selectors, emit any v2 deprecation warning to stderr, and return the explicit
/// CLI group/room if one was supplied.
pub(crate) fn resolve_target(
    env: &Env,
    global: &GlobalOptions,
    input: TargetInput,
) -> Result<Option<String>, ExitCode> {
    match resolve_target_pure(
        global,
        &input,
        env.has_conflicting_group_env(),
        env.uses_legacy_room_env(),
    ) {
        Ok(resolved) => {
            if let Some(warning) = resolved.warning {
                output::warning(&warning);
            }
            Ok(resolved.explicit)
        }
        Err(error) => Err(match error.render {
            TargetErrorRender::ContractUsage => {
                output::contract_usage_error(error.code, &error.message, input.mode)
            }
            TargetErrorRender::LegacyMailJsonConflict => output::mail_room_conflict(),
            TargetErrorRender::LegacyClapRoomConflict => {
                let _ = clap::Error::raw(
                    clap::error::ErrorKind::ArgumentConflict,
                    "ROOM cannot be used with --room\n",
                )
                .print();
                ExitCode::from(2)
            }
        }),
    }
}

/// Refuse a legacy v1 action invoked under `--cli-version 2` before reading stdin or opening state.
pub(crate) fn reject_unsupported_v2(command_name: &str, legacy_kind: &str, mode: Mode) -> ExitCode {
    let message = format!(
        "{command_name} is not supported under --cli-version 2; \
         omit --cli-version 2 (or pass --cli-version 1) for the legacy {legacy_kind} command"
    );
    output::contract_usage_error("unsupported_cli_version_action", &message, mode)
}

/// Refuse an explicit `--group` on a command that does not target a group.
pub(crate) fn reject_group_for_command(command_name: &str, mode: Mode) -> ExitCode {
    let message = format!("--group cannot be used with {command_name}");
    output::contract_usage_error("group_not_supported", &message, mode)
}
