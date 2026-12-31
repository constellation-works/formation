//! Roster and unit command output: wire shape and human view.

mod catalog;
mod deployed;
mod seat;
mod unit;

use formation_core::app::roster::Outcome;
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
        Ok(Outcome::Ranks(ranks)) => super::rank::ranks_output(ranks, mode),
        Ok(Outcome::Rank(rank)) => super::rank::rank_output(rank, mode),
        Ok(Outcome::Units(units)) => catalog::units_output(units, mode),
        Ok(Outcome::Unit(unit)) => catalog::unit_output(unit, mode),
        Ok(Outcome::DeployedUnits(listing)) => deployed::deployed_units_output(&listing, mode),
        Ok(Outcome::DeployedUnit(unit)) => deployed::deployed_unit_output(&unit, mode),
        Ok(Outcome::Company(change)) => unit::company_output(&change, mode),
        Ok(Outcome::UnitUpdated(state)) => unit::mode_output(&state, mode),
        Ok(Outcome::UnitAdded(added)) => unit::added_output(&added, mode),
        Ok(Outcome::UnitRetired(retired)) => unit::retired_output(&retired, mode),
        Ok(Outcome::SeatListed(listing)) => seat::seat_list_output(&listing, mode),
        Ok(Outcome::SeatShown(detail)) => seat::seat_detail_output(&detail, mode),
        Ok(Outcome::SeatMutated(mutation)) => seat::seat_mutation_output(&mutation, mode),
        Ok(Outcome::SeatRetired(retirement)) => seat::seat_retirement_output(&retirement, mode),
        Err(error) => super::common::error::refusal(&error, mode),
    }
}
