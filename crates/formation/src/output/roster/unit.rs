//! Output rendering for `unit add` and `unit retire` results.

use formation_core::app::roster::{UnitAddition, UnitRetirement};
use std::io::{self, Write};
use std::process::ExitCode;

use crate::output::Mode;
use crate::output::common::text::display_line;
use crate::output::common::{json, stdout_result};

pub(super) fn added_output(added: &UnitAddition, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(added));
    }
    stdout_result(write_added(&mut io::stdout().lock(), added))
}

pub(super) fn retired_output(retired: &UnitRetirement, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(retired));
    }
    stdout_result(write_retired(&mut io::stdout().lock(), retired))
}

fn write_added(out: &mut impl Write, added: &UnitAddition) -> io::Result<()> {
    writeln!(
        out,
        "unit          {} ({}, {}, rev {})",
        added.unit.escape_debug(),
        added.kind,
        added.outcome.as_str(),
        added.revision
    )?;
    writeln!(out, "group         {}", added.group.escape_debug())?;
    writeln!(out, "parent        {}", added.parent.escape_debug())?;
    if let Some(repo) = added.repo.as_deref() {
        writeln!(out, "repo          {}", repo.escape_debug())?;
    }
    writeln!(out, "provider      {}", added.provider.escape_debug())?;
    if let Some(mode) = added.mode.as_deref() {
        writeln!(out, "mode          {mode}")?;
    }
    writeln!(
        out,
        "commander     {} ({})",
        added.commander.escape_debug(),
        added.commander_rank
    )?;
    if let Some(initial) = added.initial_squad.as_deref() {
        writeln!(out, "initial squad {}", initial.escape_debug())?;
    }
    if !added.scopes.is_empty() {
        writeln!(
            out,
            "scope         {}",
            display_line(&added.scopes.join(", "))
        )?;
    }
    if let Some(worktree) = added.worktree.as_deref() {
        writeln!(out, "worktree      {}", worktree.escape_debug())?;
    }
    if let Some(reason) = added.reason.as_deref() {
        writeln!(out, "reason        {}", reason.escape_debug())?;
    }
    if let Some(exit) = added.exit_condition.as_deref() {
        writeln!(out, "exit          {}", exit.escape_debug())?;
    }
    if let Some(via) = added.via.as_deref() {
        writeln!(out, "via           {}", via.escape_debug())?;
    }
    if added.temporary {
        writeln!(out, "temporary     yes (exceptional help)")?;
    }
    writeln!(out, "seats added   {}", added.seats_added)?;
    for seat in &added.seats {
        write!(
            out,
            "  - {} ({}, {}, reports to {}",
            seat.seat.escape_debug(),
            seat.rank,
            seat.start,
            seat.reports_to.escape_debug()
        )?;
        if let Some(action) = seat.action.as_deref() {
            writeln!(out, "; {})", display_line(action))?;
        } else {
            writeln!(out, ")")?;
        }
    }
    if !added.privates.is_empty() {
        writeln!(out, "privates ({}, no seat):", added.privates.len())?;
        for helper in &added.privates {
            writeln!(
                out,
                "  - {} ({}, reports to {}, {})",
                helper.id.escape_debug(),
                helper.provider.escape_debug(),
                helper.reports_to.escape_debug(),
                helper.status
            )?;
        }
    }
    writeln!(out, "authority     grants no authority or routes")?;
    Ok(())
}

fn write_retired(out: &mut impl Write, retired: &UnitRetirement) -> io::Result<()> {
    writeln!(
        out,
        "retired       {} ({}, rev {})",
        retired.unit.escape_debug(),
        retired.kind,
        retired.revision
    )?;
    writeln!(out, "group         {}", retired.group.escape_debug())?;
    writeln!(out, "retired units {}", retired.retired_units.join(", "))?;
    writeln!(out, "retired seats {}", retired.retired_seats.join(", "))?;
    if !retired.reconciled_privates.is_empty() {
        writeln!(
            out,
            "privates      reconciled {}",
            retired.reconciled_privates.join(", ")
        )?;
    }
    writeln!(out, "retired by    {}", retired.retired_by.escape_debug())?;
    writeln!(out, "retired at    {}", retired.retired_at)?;
    if let Some(reason) = retired.reason.as_deref() {
        writeln!(out, "reason        {}", reason.escape_debug())?;
    }
    writeln!(out, "pickup owner  {}", retired.pickup.owner.escape_debug())?;
    writeln!(
        out,
        "claims        {}",
        retired.pickup.claims.escape_debug()
    )?;
    writeln!(out, "evidence      {}", retired.pickup.evidence.join(", "))?;
    writeln!(
        out,
        "worktree      {}",
        retired.pickup.worktree.escape_debug()
    )?;
    writeln!(
        out,
        "helpers       {}",
        retired.pickup.helper_results.escape_debug()
    )?;
    writeln!(out, "sessions      {} released", retired.sessions_released)?;
    writeln!(out, "artifacts     original authors preserved")?;
    Ok(())
}

pub(super) fn mode_output(state: &formation_core::app::roster::ModeState, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(state));
    }
    let mut out = io::stdout().lock();
    stdout_result(json::to_writer_pretty(&mut out, state).and_then(|()| writeln!(out)))
}

pub(super) fn company_output(
    change: &formation_core::app::roster::CompanyChange,
    mode: Mode,
) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(change));
    }
    stdout_result(writeln!(
        io::stdout().lock(),
        "group {} revision {}\naffected {}\npending pickup {:?}",
        change.group,
        change.revision,
        change.affected.join(", "),
        change.pending
    ))
}
