//! Roster command output: wire shape and human view.

mod seat;

use formation_core::app::roster::Outcome;
use std::process::ExitCode;

use super::Mode;

pub(crate) fn result(result: Result<Outcome, formation_core::Error>, mode: Mode) -> ExitCode {
    match result {
        Ok(Outcome::Ranks(ranks)) => super::rank::ranks_output(ranks, mode),
        Ok(Outcome::Rank(rank)) => super::rank::rank_output(rank, mode),
        Ok(Outcome::SeatListed(listing)) => seat::seat_list_output(&listing, mode),
        Ok(Outcome::SeatShown(detail)) => seat::seat_detail_output(&detail, mode),
        Ok(Outcome::SeatMutated(mutation)) => seat::seat_mutation_output(&mutation, mode),
        Ok(Outcome::SeatRetired(retirement)) => seat::seat_retirement_output(&retirement, mode),
        Err(error) => super::common::error::refusal(&error, mode),
    }
}
