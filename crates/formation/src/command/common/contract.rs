//! Global `--group` selection.

use formation_core::Env;
use std::process::ExitCode;

use crate::output::{self, Mode};

/// Global target inputs parsed at the root CLI.
#[derive(Clone, Debug, Default)]
pub(crate) struct GlobalOptions {
    pub(crate) group: Option<String>,
}

/// Resolve the `--group` target and return `env` scoped with that group and `seat`.
///
/// Refuses `FORMATION_ROOM` unless `--group` names the group. The variable is no longer read, and
/// ignoring it would pick another group without saying so.
pub(crate) fn scope_env(
    env: Env,
    global: &GlobalOptions,
    seat: Option<String>,
    mode: Mode,
) -> Result<Env, ExitCode> {
    if global.group.is_none() && env.sets_a_room() {
        return Err(output::contract_usage_error(
            "room_setting_removed",
            "FORMATION_ROOM is no longer read; set FORMATION_GROUP or pass --group",
            mode,
        ));
    }
    Ok(env.with_mail_options(global.group.clone(), seat))
}

/// Refuse an explicit `--group` on a command that does not target a group.
pub(crate) fn reject_group_for_command(command_name: &str, mode: Mode) -> ExitCode {
    let message = format!("--group cannot be used with {command_name}");
    output::contract_usage_error("group_not_supported", &message, mode)
}
