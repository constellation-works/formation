//! Output rendering for `unit add` and `unit retire` results.

use formation_core::app::unit::{
    CommandHandoff, CompanyChange, ModeState, UnitAddition, UnitRetirement,
};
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
        display_line(&added.unit),
        added.kind,
        added.outcome.as_str(),
        added.revision
    )?;
    writeln!(out, "group         {}", display_line(&added.group))?;
    writeln!(out, "parent        {}", display_line(&added.parent))?;
    if let Some(repo) = added.repo.as_deref() {
        writeln!(out, "repo          {}", display_line(repo))?;
    }
    writeln!(out, "provider      {}", display_line(&added.provider))?;
    if let Some(mode) = added.mode.as_deref() {
        writeln!(out, "mode          {}", display_line(mode))?;
    }
    writeln!(
        out,
        "commander     {} ({})",
        display_line(&added.commander),
        added.commander_rank
    )?;
    if let Some(initial) = added.initial_squad.as_deref() {
        writeln!(out, "initial squad {}", display_line(initial))?;
    }
    if !added.scopes.is_empty() {
        writeln!(
            out,
            "scope         {}",
            display_line(&added.scopes.join(", "))
        )?;
    }
    if let Some(worktree) = added.worktree.as_deref() {
        writeln!(out, "worktree      {}", display_line(worktree))?;
    }
    if let Some(reason) = added.reason.as_deref() {
        writeln!(out, "reason        {}", display_line(reason))?;
    }
    if let Some(exit) = added.exit_condition.as_deref() {
        writeln!(out, "exit          {}", display_line(exit))?;
    }
    if let Some(via) = added.via.as_deref() {
        writeln!(out, "via           {}", display_line(via))?;
    }
    if added.temporary {
        writeln!(out, "temporary     yes (exceptional help)")?;
    }
    writeln!(out, "seats added   {}", added.seats_added)?;
    for seat in &added.seats {
        write!(
            out,
            "  - {} ({}, {}, reports to {}",
            display_line(&seat.seat),
            seat.rank,
            seat.start,
            display_line(&seat.reports_to)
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
                display_line(&helper.id),
                display_line(&helper.provider),
                display_line(&helper.reports_to),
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
        display_line(&retired.unit),
        retired.kind,
        retired.revision
    )?;
    writeln!(out, "group         {}", display_line(&retired.group))?;
    writeln!(
        out,
        "retired units {}",
        display_line(&retired.retired_units.join(", "))
    )?;
    writeln!(
        out,
        "retired seats {}",
        display_line(&retired.retired_seats.join(", "))
    )?;
    if !retired.reconciled_privates.is_empty() {
        writeln!(
            out,
            "privates      reconciled {}",
            display_line(&retired.reconciled_privates.join(", "))
        )?;
    }
    writeln!(out, "retired by    {}", display_line(&retired.retired_by))?;
    writeln!(out, "retired at    {}", retired.retired_at)?;
    if let Some(reason) = retired.reason.as_deref() {
        writeln!(out, "reason        {}", display_line(reason))?;
    }
    writeln!(out, "pickup owner  {}", display_line(&retired.pickup.owner))?;
    writeln!(
        out,
        "claims        {}",
        display_line(&retired.pickup.claims)
    )?;
    writeln!(
        out,
        "evidence      {}",
        display_line(&retired.pickup.evidence.join(", "))
    )?;
    writeln!(
        out,
        "worktree      {}",
        display_line(&retired.pickup.worktree)
    )?;
    writeln!(
        out,
        "helpers       {}",
        display_line(&retired.pickup.helper_results)
    )?;
    writeln!(out, "sessions      {} released", retired.sessions_released)?;
    writeln!(out, "artifacts     original authors preserved")?;
    Ok(())
}

pub(super) fn mode_output(state: &ModeState, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(state));
    }
    let mut out = io::stdout().lock();
    stdout_result(json::to_writer_pretty(&mut out, state).and_then(|()| writeln!(out)))
}

pub(super) fn handoff_output(handoff: &CommandHandoff, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(handoff));
    }
    stdout_result(write_handoff(&mut io::stdout().lock(), handoff))
}

fn write_handoff(out: &mut impl Write, handoff: &CommandHandoff) -> io::Result<()> {
    writeln!(
        out,
        "unit          {} (rev {})",
        display_line(&handoff.unit),
        handoff.revision
    )?;
    writeln!(out, "group         {}", display_line(&handoff.group))?;
    writeln!(
        out,
        "command       {} -> {} (generation {})",
        display_line(&handoff.from),
        display_line(&handoff.to),
        handoff.generation
    )?;
    writeln!(out, "by            {}", display_line(&handoff.actor))?;
    writeln!(out, "at            {}", handoff.at)?;
    writeln!(out, "reason        {}", display_line(&handoff.reason))?;
    if !handoff.watches_transferred.is_empty() {
        writeln!(
            out,
            "watches       {}",
            display_line(&handoff.watches_transferred.join(", "))
        )?;
    }
    if !handoff.reports_reparented.is_empty() {
        writeln!(
            out,
            "reparented    {}",
            display_line(&handoff.reports_reparented.join(", "))
        )?;
    }
    Ok(())
}

pub(super) fn company_output(change: &CompanyChange, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(change));
    }
    stdout_result(writeln!(
        io::stdout().lock(),
        "group {} revision {}\naffected {}\npending pickup {:?}",
        change.group,
        change.revision,
        display_line(&change.affected.join(", ")),
        change.pending
    ))
}
