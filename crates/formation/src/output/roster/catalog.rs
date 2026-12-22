//! Output rendering for platoon plans and rank/unit catalog definitions.

use cw_cli::{Cell, Column, Sink, Table};
use formation_core::app::roster::{ExpandedPlan, RankDefinition, UnitDefinition};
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

pub(super) fn ranks_output(ranks: &[RankDefinition], mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!({ "ranks": ranks }));
    }
    let mut sink = Sink::stdio(terminal::decide(mode));
    let written = sink.emit(&(), |_| ranks_table(ranks));
    terminal::finish(sink, written)
}

pub(super) fn rank_output(rank: &RankDefinition, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(rank));
    }
    stdout_result(write_rank_detail(&mut io::stdout().lock(), rank))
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

fn ranks_table(ranks: &[RankDefinition]) -> Table {
    let mut table = Table::new([
        Column::new("RANK"),
        Column::new("SHORT"),
        Column::new("ECHELON"),
        Column::new("UNIT"),
        Column::new("SEAT"),
        Column::new("REPORTS TO").optional(1),
        Column::new("SUMMARY").optional(2).truncatable(),
    ]);
    for rank in ranks {
        let echelon = rank.echelon.map_or_else(
            || {
                if rank.advisory {
                    "advisory".to_owned()
                } else {
                    "-".to_owned()
                }
            },
            |level| level.to_string(),
        );
        let seat = if rank.human_operator {
            "human"
        } else if rank.has_seat {
            "seat"
        } else {
            "no seat"
        };
        let reports_to = if rank.reports_to.is_empty() {
            "-".to_owned()
        } else {
            rank.reports_to.join(", ")
        };
        table.push([
            Cell::new(rank.name),
            Cell::new(rank.short_form.unwrap_or("-")),
            Cell::new(echelon),
            Cell::new(rank.commands_unit.unwrap_or("-")),
            Cell::new(seat),
            Cell::new(reports_to),
            Cell::new(rank.summary),
        ]);
    }
    table
}

fn write_rank_detail(out: &mut impl Write, rank: &RankDefinition) -> io::Result<()> {
    writeln!(out, "rank          {}", rank.name)?;
    writeln!(out, "short form    {}", rank.short_form.unwrap_or("none"))?;
    let echelon = rank.echelon.map_or_else(
        || {
            if rank.advisory {
                "advisory (no operational echelon)".to_owned()
            } else {
                "none".to_owned()
            }
        },
        |level| level.to_string(),
    );
    writeln!(out, "echelon       {echelon}")?;
    writeln!(
        out,
        "unit          {}",
        rank.commands_unit.unwrap_or("none")
    )?;
    let seat = if rank.human_operator {
        "human operator (no agent seat)"
    } else if rank.has_seat {
        "agent seat"
    } else {
        "subagent helper (no seat)"
    };
    writeln!(out, "seat          {seat}")?;
    writeln!(
        out,
        "advisory      {}",
        if rank.advisory { "yes" } else { "no" }
    )?;
    let reports_to = if rank.reports_to.is_empty() {
        "none".to_owned()
    } else {
        rank.reports_to.join(", ")
    };
    writeln!(out, "reports to    {reports_to}")?;
    let mut limits = Vec::new();
    if let Some(max) = rank.max_per_group {
        limits.push(format!("at most {max} per group"));
    }
    if let Some(max) = rank.max_privates {
        limits.push(format!("at most {max} concurrent privates"));
    }
    if rank.counts_toward_squad_limit {
        limits.push("counts toward squad limit of 3".to_owned());
    }
    if rank.inherits_platoon_provider {
        limits.push("bound to platoon provider family".to_owned());
    }
    if !limits.is_empty() {
        writeln!(out, "limits        {}", limits.join("; "))?;
    }
    writeln!(out, "model policy  {}", rank.model_policy)?;
    writeln!(
        out,
        "authority     grants no authority or routes (checked grants apply)"
    )?;
    writeln!(out, "summary       {}", rank.summary)?;
    writeln!(out, "duties:")?;
    for duty in rank.duties {
        writeln!(out, "  - {duty}")?;
    }
    let commands = if rank.eligible_commands.is_empty() {
        "none".to_owned()
    } else {
        rank.eligible_commands.join(", ")
    };
    writeln!(out, "commands      {commands}")?;
    Ok(())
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
