//! Output rendering for platoon plans and unit definitions.

use cw_cli::{Cell, Column, Sink, Table};
use formation_core::app::roster::{ExpandedPlan, UnitDefinition};
use std::io::{self, Write};
use std::process::ExitCode;

use crate::output::Mode;
use crate::output::common::{json, stdout_result, terminal};

pub(super) fn plan_output(plan: &ExpandedPlan, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(plan));
    }
    stdout_result(writeln!(
        io::stdout().lock(),
        "{} agent seats, {} human general, {} privates (routes granted: {})",
        plan.agent_seats,
        plan.human_general,
        plan.privates,
        plan.routes_granted
    ))
}

pub(super) fn units_output(units: &[UnitDefinition], mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!({ "units": units }));
    }
    let mut sink = Sink::stdio(terminal::decide(mode));
    let written = sink.emit(&(), |_| units_table(units));
    terminal::finish(sink, written)
}

pub(super) fn unit_output(unit: &UnitDefinition, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(unit));
    }
    stdout_result(write_unit_detail(&mut io::stdout().lock(), unit))
}

fn units_table(units: &[UnitDefinition]) -> Table {
    let mut table = Table::new([
        Column::new("UNIT"),
        Column::new("ECHELON"),
        Column::new("COMMANDER"),
        Column::new("PARENTS"),
        Column::new("CHILDREN").optional(1),
        Column::new("MIX PROVIDERS").optional(2),
        Column::new("SCOPE").truncatable(),
    ]);
    for unit in units {
        let parents = if unit.allowed_parents.is_empty() {
            "-".to_owned()
        } else {
            unit.allowed_parents.join(", ")
        };
        let children = if unit.child_units.is_empty() {
            "-".to_owned()
        } else {
            unit.child_units.join(", ")
        };
        table.push([
            Cell::new(unit.name),
            Cell::new(unit.echelon.to_string()),
            Cell::new(unit.commander),
            Cell::new(parents),
            Cell::new(children),
            Cell::new(if unit.may_mix_providers { "yes" } else { "no" }),
            Cell::new(unit.scope),
        ]);
    }
    table
}

fn write_unit_detail(out: &mut impl Write, unit: &UnitDefinition) -> io::Result<()> {
    writeln!(out, "unit          {}", unit.name)?;
    writeln!(out, "echelon       {}", unit.echelon)?;
    writeln!(out, "commander     {}", unit.commander)?;
    writeln!(
        out,
        "optional      {}",
        if unit.optional { "yes" } else { "no" }
    )?;
    writeln!(
        out,
        "reserved id   {}",
        if unit.reserved_id { "yes" } else { "no" }
    )?;
    let parents = if unit.allowed_parents.is_empty() {
        "none".to_owned()
    } else {
        unit.allowed_parents.join(", ")
    };
    writeln!(out, "parents       {parents}")?;
    let children = if unit.child_units.is_empty() {
        "none".to_owned()
    } else {
        unit.child_units.join(", ")
    };
    writeln!(out, "children      {children}")?;
    if !unit.modes.is_empty() {
        writeln!(out, "modes         {}", unit.modes.join(", "))?;
    }
    let mut limits = Vec::new();
    if let Some(max) = unit.max_per_group {
        limits.push(format!("{max} per group"));
    }
    if let (Some(min), Some(max)) = (unit.min_platoons, unit.max_platoons) {
        limits.push(format!("{min} to {max} platoons"));
    }
    if let Some(max_members) = unit.max_members {
        limits.push(format!("up to {max_members} members including commander"));
    }
    if let Some(max_privates) = unit.max_privates {
        limits.push(format!("up to {max_privates} concurrent privates"));
    }
    if !limits.is_empty() {
        writeln!(out, "limits        {}", limits.join("; "))?;
    }
    writeln!(
        out,
        "mix providers {}",
        if unit.may_mix_providers { "yes" } else { "no" }
    )?;
    writeln!(
        out,
        "unique repo   {}",
        if unit.unique_repo { "yes" } else { "no" }
    )?;
    writeln!(out, "model policy  {}", unit.model_policy)?;
    writeln!(out, "routes        offline definitions grant no routes")?;
    writeln!(out, "scope         {}", unit.scope)?;
    if !unit.notes.is_empty() {
        writeln!(out, "notes:")?;
        for note in unit.notes {
            writeln!(out, "  - {note}")?;
        }
    }
    Ok(())
}
