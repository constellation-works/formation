//! Output rendering for rank definitions.

use cw_cli::{Cell, Column, Sink, Table};
use formation_core::app::rank::{Outcome, RankDefinition};
use std::io::{self, Write};
use std::process::ExitCode;

use crate::output::Mode;
use crate::output::common::{json, stdout_result, terminal};

pub(crate) fn result(result: Result<Outcome, formation_core::Error>, mode: Mode) -> ExitCode {
    match result {
        Ok(Outcome::Ranks(ranks)) => ranks_output(ranks, mode),
        Ok(Outcome::Rank(rank)) => rank_output(rank, mode),
        Err(error) => super::common::error::refusal(&error, mode),
    }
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
