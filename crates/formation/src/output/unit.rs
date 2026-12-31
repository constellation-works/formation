//! Unit command output: wire shape and human view.

mod catalog;
mod deployed;
mod manage;

use formation_core::app::unit::Outcome;
use std::io::{self, Write};
use std::process::ExitCode;

use super::Mode;

/// Keep the definition payload intact while callers migrate off bare `unit list`.
pub(crate) fn legacy_unit_list(
    outcome: Result<Outcome, formation_core::Error>,
    mode: Mode,
) -> ExitCode {
    let code = result(outcome, mode);
    if code == ExitCode::SUCCESS {
        let _ = writeln!(
            io::stderr().lock(),
            "warning: only after this warning ships in a published release can the general \
             separately approve a unit list default cutover. Use unit kinds for definitions \
             or unit list --deployed for group instances."
        );
    }
    code
}

pub(crate) fn result(result: Result<Outcome, formation_core::Error>, mode: Mode) -> ExitCode {
    match result {
        Ok(Outcome::Units(units)) => catalog::units_output(units, mode),
        Ok(Outcome::Unit(unit)) => catalog::unit_output(unit, mode),
        Ok(Outcome::DeployedUnits(listing)) => deployed::deployed_units_output(&listing, mode),
        Ok(Outcome::DeployedUnit(unit)) => deployed::deployed_unit_output(&unit, mode),
        Ok(Outcome::Company(change)) => manage::company_output(&change, mode),
        Ok(Outcome::UnitHandedOff(handoff)) => manage::handoff_output(&handoff, mode),
        Ok(Outcome::UnitUpdated(state)) => manage::mode_output(&state, mode),
        Ok(Outcome::UnitAdded(added)) => manage::added_output(&added, mode),
        Ok(Outcome::UnitRetired(retired)) => manage::retired_output(&retired, mode),
        Err(error) => super::common::error::refusal(&error, mode),
    }
}
