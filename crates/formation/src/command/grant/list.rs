//! `formation grant list` argument mapping.

use clap::{Args, ValueEnum};
use formation_core::Env;
use formation_core::app::grant::{self, GrantOrigin, GroupBy, ListQuery};
use std::process::ExitCode;

use crate::output;

/// List group grants, their history or effective authority.
#[derive(Args)]
#[command(after_help = "\
Without a view option, lists every active grant and withhold recorded in the group. `--relayed`
keeps those a seat recorded for the general, which are that seat's report of the general's words.
Active lists omit entries for retired seats.
Use `--history` alone to include revoked and replaced entries and see who removed them.
With `--seat` alone, lists what that seat settles now and where each line came from. The
colonel settles in `all`.
With `--by` or a filter (`--class`, `--workspace`, `--rank`, `--origin`), lists what each seat
in the applied roster settles or has withheld, grouped by the `--by` axis (default `class`).
A line's WORKSPACE is the workspace its grant was entered for, so a grant for `all` reads `all`;
`--json` also gives `applies_in`, the workspace the seat settles it in. `--workspace` shows one
winner per seat and class, the line `grant check` selects for that workspace: seat before rank,
then workspace before `all`, then room, house file, catalog. A seat's `all` grant still beats a
rank withhold entered for the workspace, and keeps `all` as its WORKSPACE. `--origin` filters
the winners. A filter without `--by` groups by class. Grouping by class also lists classes nobody
settles, with their default holder, unless another filter narrows the view.

Examples:
  formation grant list
  formation grant list --history
  formation grant list --relayed
  formation grant list --seat 0-colonel --json
  formation grant list --class land
  formation grant list --by class
  formation grant list --by workspace --origin room
  formation grant list --by rank --workspace site --json")]
pub(super) struct List {
    /// Show effective authority for one seat in the applied roster.
    #[arg(long, value_name = "SEAT")]
    seat: Option<String>,
    /// Group by.
    #[arg(long, value_enum, value_name = "AXIS")]
    by: Option<By>,
    /// Only this authority class.
    #[arg(long, value_name = "CLASS")]
    class: Option<String>,
    /// Only the winners `grant check` selects for this workspace.
    #[arg(long, value_name = "WORKSPACE")]
    workspace: Option<String>,
    /// Only seats of this rank.
    #[arg(long, value_name = "RANK")]
    rank: Option<String>,
    /// Only this layer.
    #[arg(long, value_enum, value_name = "ORIGIN")]
    origin: Option<Origin>,
    /// Only entries a seat recorded for the general.
    #[arg(long, conflicts_with_all = ["seat", "by", "class", "workspace", "rank", "origin"])]
    relayed: bool,
    /// Show who entered and removed grants and withholds.
    #[arg(
        long,
        conflicts_with_all = ["seat", "by", "class", "workspace", "rank", "origin", "relayed"]
    )]
    history: bool,
    /// Print JSON, whatever $FORMATION_FORMAT says.
    #[arg(long)]
    pub(super) json: bool,
}

/// The axis a grouped view follows.
#[derive(Clone, Copy, ValueEnum)]
enum By {
    Class,
    Workspace,
    Seat,
    Rank,
    Origin,
}

impl From<By> for GroupBy {
    fn from(by: By) -> Self {
        match by {
            By::Class => Self::Class,
            By::Workspace => Self::Workspace,
            By::Seat => Self::Seat,
            By::Rank => Self::Rank,
            By::Origin => Self::Origin,
        }
    }
}

/// The layer a line came from.
#[derive(Clone, Copy, ValueEnum)]
enum Origin {
    Catalog,
    Room,
    #[value(name = "house_file")]
    HouseFile,
}

impl From<Origin> for GrantOrigin {
    fn from(origin: Origin) -> Self {
        match origin {
            Origin::Catalog => Self::Catalog,
            Origin::Room => Self::Room,
            Origin::HouseFile => Self::HouseFile,
        }
    }
}

pub(super) fn run(env: &Env, args: List, mode: output::Mode) -> ExitCode {
    let query = ListQuery {
        seat: args.seat,
        by: args.by.map(GroupBy::from),
        class: args.class,
        workspace: args.workspace,
        rank: args.rank,
        origin: args.origin.map(GrantOrigin::from),
        relayed: args.relayed,
        history: args.history,
    };
    grant::exec(env, grant::Command::List { query }, |result| match result {
        Ok(grant::Outcome::RoomList(grants)) => output::grant_group_list(&grants, mode),
        Ok(grant::Outcome::SeatList(effective)) => output::grant_seat_list(&effective, mode),
        Ok(grant::Outcome::AuthorityList(list)) => output::grant_authority_list(&list, mode),
        Ok(out) => output::grant_write(&out, mode),
        Err(error) => output::refusal(&error, mode),
    })
}
