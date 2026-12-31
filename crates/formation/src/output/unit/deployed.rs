//! Output rendering for deployed unit instances.

use cw_cli::{Cell, Column, Sink, Table};
use formation_core::app::roster::{DeployedUnit, DeployedUnitListing};
use std::io::{self, Write};
use std::process::ExitCode;

use crate::output::Mode;
use crate::output::common::text::display_line;
use crate::output::common::{json, stdout_result, terminal};

pub(super) fn deployed_units_output(listing: &DeployedUnitListing, mode: Mode) -> ExitCode {
    if listing.units.is_empty() {
        let mut stderr = io::stderr().lock();
        let _ = writeln!(
            stderr,
            "No deployed units found in group {}.",
            display_line(&listing.group)
        );
    }
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(listing));
    }
    if listing.units.is_empty() {
        return ExitCode::SUCCESS;
    }
    let mut sink = Sink::stdio(terminal::decide(mode));
    let written = sink.emit(&(), |_| deployed_units_table(&listing.units));
    terminal::finish(sink, written)
}

pub(super) fn deployed_unit_output(unit: &DeployedUnit, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(unit));
    }
    stdout_result(write_deployed_unit_detail(&mut io::stdout().lock(), unit))
}

/// Human status for a deployed unit: `retired` when the unit itself is
/// retired, otherwise the owning group's lifecycle status. JSON output
/// keeps `status` as the group status for compatibility.
fn deployed_unit_status(unit: &DeployedUnit) -> &'static str {
    if unit.retired_at.is_some() {
        "retired"
    } else {
        unit.status.as_str()
    }
}

fn deployed_units_table(units: &[DeployedUnit]) -> Table {
    let mut table = Table::new([
        Column::new("UNIT"),
        Column::new("COMMANDER"),
        Column::new("RANK"),
        Column::new("PARENT").optional(1),
        Column::new("REPO").optional(2),
        Column::new("MEMBERS").right(),
        Column::new("STATUS"),
    ]);
    for unit in units {
        table.push([
            Cell::new(display_line(&unit.id)),
            Cell::new(display_line(unit.commander.as_deref().unwrap_or("-"))),
            Cell::new(display_line(unit.commander_role.as_deref().unwrap_or("-"))),
            Cell::new(display_line(unit.parent.as_deref().unwrap_or("-"))),
            Cell::new(display_line(unit.repo.as_deref().unwrap_or("-"))),
            Cell::new(unit.member_count.to_string()),
            Cell::new(deployed_unit_status(unit)),
        ]);
    }
    table
}

fn write_deployed_unit_detail(out: &mut impl Write, unit: &DeployedUnit) -> io::Result<()> {
    writeln!(out, "unit          {}", display_line(&unit.id))?;
    writeln!(out, "group         {}", display_line(&unit.group))?;
    writeln!(out, "source        {}", unit.source.as_str())?;
    writeln!(out, "status        {}", deployed_unit_status(unit))?;
    writeln!(out, "derived from  {}", unit.derived_from)?;
    writeln!(
        out,
        "commander     {}",
        display_line(unit.commander.as_deref().unwrap_or("none"))
    )?;
    writeln!(
        out,
        "rank          {}",
        display_line(unit.commander_role.as_deref().unwrap_or("none"))
    )?;
    writeln!(
        out,
        "parent        {}",
        display_line(unit.parent.as_deref().unwrap_or("none"))
    )?;
    if let Some(repo) = unit.repo.as_deref() {
        writeln!(out, "repo          {}", display_line(repo))?;
    }
    if let Some(selector) = unit.selector.as_deref() {
        writeln!(out, "selector      {}", display_line(selector))?;
    }
    if let Some(base) = unit.base.as_deref() {
        writeln!(out, "base          {}", display_line(base))?;
    }
    if let Some(kind) = unit.kind.as_deref() {
        writeln!(out, "kind          {}", display_line(kind))?;
    }
    if let Some(provider) = unit.provider.as_deref() {
        writeln!(out, "provider      {}", display_line(provider))?;
    }
    if let Some(mode) = unit.mode.as_deref() {
        writeln!(out, "mode          {}", display_line(mode))?;
    }
    if let Some(retired_at) = unit.retired_at.as_deref() {
        writeln!(out, "retired at    {}", display_line(retired_at))?;
    }
    if !unit.scopes.is_empty() {
        writeln!(
            out,
            "scope         {}",
            display_line(&unit.scopes.join(", "))
        )?;
    }
    if let Some(worktree) = unit.worktree.as_deref() {
        writeln!(out, "worktree      {}", display_line(worktree))?;
    }
    if let Some(reason) = unit.reason.as_deref() {
        writeln!(out, "reason        {}", display_line(reason))?;
    }
    if let Some(exit) = unit.exit_condition.as_deref() {
        writeln!(out, "exit          {}", display_line(exit))?;
    }
    if let Some(via) = unit.via.as_deref() {
        writeln!(out, "via           {}", display_line(via))?;
    }
    if unit.temporary {
        writeln!(out, "temporary     yes")?;
    }
    writeln!(out, "authority     grants no authority or routes")?;
    writeln!(out, "members ({}):", unit.member_count)?;
    for member in &unit.members {
        // A generation records a home-group join; `held` is present only
        // when a mailbox row exists, the legacy-room join evidence.
        let state = if member.retired_at.is_some() {
            "retired"
        } else if member.held == Some(true) {
            "held"
        } else if member.seen.is_some() {
            "seen"
        } else if member.generation.is_some() || member.held.is_some() {
            "never seen"
        } else {
            "not joined"
        };
        writeln!(
            out,
            "  - {} ({}, {state})",
            display_line(&member.name),
            display_line(&member.role)
        )?;
    }
    if !unit.privates.is_empty() {
        writeln!(out, "privates ({}, no seat):", unit.privates.len())?;
        for helper in &unit.privates {
            writeln!(
                out,
                "  - {} ({}, reports to {}, {})",
                display_line(&helper.id),
                display_line(&helper.provider),
                display_line(&helper.reports_to),
                display_line(&helper.status)
            )?;
        }
    }
    if let Some(pickup) = &unit.pickup {
        writeln!(out, "pickup owner  {}", display_line(&pickup.owner))?;
        writeln!(out, "claims        {}", display_line(&pickup.claims))?;
        writeln!(
            out,
            "evidence      {}",
            display_line(&pickup.evidence.join(", "))
        )?;
        writeln!(out, "worktree      {}", display_line(&pickup.worktree))?;
        writeln!(
            out,
            "helpers       {}",
            display_line(&pickup.helper_results)
        )?;
    }
    Ok(())
}
