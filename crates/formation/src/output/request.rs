//! Request records as structured JSON, detail text and list rows.

use cw_cli::{Cell, Column, Sink, Table};
use formation_core::Error;
use formation_core::app::request::{Listed, Outcome, Request, RequestAdvice, RequestOption};
use formation_core::app::request::{
    RequestSettlement, RequestState, decider, relay, reopen_relay, reopener,
};
use serde::Serialize;
use std::borrow::Cow;
use std::io::{self, Write};
use std::process::ExitCode;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::common::text::display_line;
use super::common::time::{short_time, today};
use super::common::{Mode, terminal};

/// Where `CHIEF` goes among the columns of `request list`: after `HOLDER`. A room with several
/// chiefs gets the column; a room with one has none.
const CHIEF_AT: usize = 3;

/// A stored decision, and the seat that relayed it when the operator did not record it himself.
#[derive(Serialize)]
struct Ruling<'a> {
    #[serde(flatten)]
    settlement: &'a RequestSettlement,
    #[serde(skip_serializing_if = "Option::is_none")]
    relayed_by: Option<&'a str>,
    /// Given only for a relayed decision: whether the relaying seat had asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    self_entered: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reopen_relayed_by: Option<&'a str>,
    /// Given only for a relayed reopen: whether the relaying seat had asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    reopen_self_entered: Option<bool>,
    #[serde(skip)]
    decider: String,
    #[serde(skip)]
    reopener: Option<String>,
}

impl<'a> Ruling<'a> {
    fn new(asker: &str, settlement: &'a RequestSettlement, operator: &str) -> Self {
        let relay = relay(asker, settlement);
        let reopen_relay = reopen_relay(asker, settlement);
        Self {
            settlement,
            relayed_by: relay.map(|relay| relay.by),
            self_entered: relay.map(|relay| relay.self_entered),
            reopen_relayed_by: reopen_relay.map(|relay| relay.by),
            reopen_self_entered: reopen_relay.map(|relay| relay.self_entered),
            decider: decider(asker, settlement),
            reopener: reopener(asker, settlement, operator),
        }
    }

    /// Whether this is the operator's answer as someone else entered it, named or not.
    fn is_reported(&self) -> bool {
        let settlement = self.settlement;
        matches!(settlement.seat.as_str(), "admiral" | "general") && !settlement.terminal
    }
}

#[derive(Serialize)]
struct Payload<'a> {
    id: &'a str,
    state: &'static str,
    holder: Option<&'a str>,
    holder_kind: Option<&'static str>,
    asker: &'a str,
    /// The chief of the asker's division, listed only in a room with several chiefs.
    #[serde(skip_serializing_if = "Option::is_none")]
    chief: Option<&'a str>,
    class: &'a str,
    workspace: &'a str,
    binds: &'a [String],
    record: &'a str,
    ask: &'a str,
    options: &'a [RequestOption],
    recommendation: &'a str,
    blocking: bool,
    #[serde(with = "time::serde::rfc3339")]
    opened_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    updated_at: OffsetDateTime,
    advice: &'a [RequestAdvice],
    settlement: Option<Ruling<'a>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    overturned: Vec<Ruling<'a>>,
}

impl<'a> Payload<'a> {
    fn new(record: &'a Request) -> Self {
        let (state, holder, holder_kind, settlement) = match &record.state {
            RequestState::Open { holder: Some(seat) } if seat == "admiral" => {
                ("open", Some("admiral"), Some("admiral"), None)
            }
            RequestState::Open { holder: Some(seat) } if seat == "general" => {
                ("open", Some("general"), Some("general"), None)
            }
            RequestState::Open { holder: Some(seat) } => {
                ("open", Some(seat.as_str()), Some("seat"), None)
            }
            RequestState::Open { holder: None } => ("open", Some("admiral"), Some("admiral"), None),
            RequestState::Settled(settlement) => ("settled", None, None, Some(settlement.as_ref())),
        };
        let operator = if holder == Some("admiral")
            || settlement.is_some_and(|entry| entry.seat == "admiral")
        {
            "admiral"
        } else {
            "general"
        };
        Self {
            id: &record.id,
            state,
            holder,
            holder_kind,
            asker: &record.asker,
            chief: None,
            class: &record.class,
            workspace: &record.workspace,
            binds: &record.binds,
            record: &record.record,
            ask: &record.ask,
            options: &record.options,
            recommendation: &record.recommendation,
            blocking: record.blocking,
            opened_at: record.opened_at,
            updated_at: record.updated_at,
            advice: &record.advice,
            settlement: settlement.map(|entry| Ruling::new(&record.asker, entry, operator)),
            overturned: record
                .overturned
                .iter()
                .map(|entry| Ruling::new(&record.asker, entry, operator))
                .collect(),
        }
    }

    fn listed(listed: &'a Listed, by_chief: bool) -> Self {
        Self {
            chief: listed.chief.as_deref().filter(|_| by_chief),
            ..Self::new(&listed.request)
        }
    }

    /// One list row, `None` where the record has no value. `by_chief` adds the `CHIEF` cell.
    fn row(&self, by_chief: bool) -> Vec<Option<String>> {
        let options = self
            .options
            .iter()
            .map(|option| format!("{}: {}", option.label, option.text))
            .collect::<Vec<_>>()
            .join(" | ");
        let recommendation = self
            .advice
            .last()
            .map_or(self.recommendation, |advice| advice.option.as_str());
        let settlement = self.settlement.as_ref().or_else(|| self.overturned.last());
        // A relayed reopen can match the list even after a new settlement.
        // Pair each reopen with the choice it overturned, so it is not read
        // as the standing choice shown beside it in CHOICE.
        let settled_by = settlement.map(|ruling| {
            let mut attribution = ruling.decider.clone();
            for entry in self.overturned.iter().rev() {
                if let Some(who) = &entry.reopener {
                    attribution.push_str(", reopened by ");
                    attribution.push_str(who);
                    attribution.push_str(" (");
                    attribution.push_str(&entry.settlement.option);
                    attribution.push(')');
                }
            }
            attribution
        });
        let limit = settlement
            .and_then(|ruling| ruling.settlement.limit.as_deref())
            .map(str::to_owned);
        let state = if self.overturned.is_empty() {
            self.state
        } else if self.settlement.is_some() {
            "settled; overturned history"
        } else {
            "overturned"
        };
        let mut row = vec![
            Some(self.id.to_owned()),
            Some(state.to_owned()),
            self.holder.map(str::to_owned),
            Some(self.class.to_owned()),
            Some(self.ask.to_owned()),
            Some(options),
            Some(recommendation.to_owned()),
            settled_by,
            settlement.map(|ruling| ruling.settlement.option.clone()),
            settlement.map(grant),
            limit,
        ];
        if by_chief {
            row.insert(CHIEF_AT, self.chief.map(str::to_owned));
        }
        for text in row.iter_mut().flatten() {
            if let Cow::Owned(shown) = display_line(text) {
                *text = shown;
            }
        }
        row
    }
}

pub(crate) fn write(result: Result<Outcome, Error>, mode: Mode) -> ExitCode {
    let json = mode == Mode::Json;
    match result {
        Ok(Outcome::Record(record)) => {
            let payload = Payload::new(&record);
            if json {
                return write_json(&payload);
            }
            super::common::stdout_result(write_detail(&mut io::stdout().lock(), &payload))
        }
        Ok(Outcome::List(records)) => {
            let payloads: Vec<_> = records.iter().map(Payload::new).collect();
            write_list(&payloads, false, json)
        }
        Ok(Outcome::Listing(listing)) => {
            let payloads: Vec<_> = listing
                .rows
                .iter()
                .map(|listed| Payload::listed(listed, listing.by_chief))
                .collect();
            write_list(&payloads, listing.by_chief, json)
        }
        Err(error) if json => super::error(&error),
        Err(error) => {
            let _ = writeln!(
                io::stderr().lock(),
                "error: {}",
                display_line(&error.to_string())
            );
            ExitCode::FAILURE
        }
    }
}

fn write_list(payloads: &[Payload<'_>], by_chief: bool, json: bool) -> ExitCode {
    if payloads.is_empty() {
        let _ = writeln!(io::stderr().lock(), "No requests match in this group.");
    }
    if json {
        return write_json(&payloads);
    }

    let (stdout, is_terminal) = super::common::stdout();
    if !is_terminal {
        return super::common::stdout_result(write_rows(&mut stdout.lock(), payloads, by_chief));
    }
    if payloads.is_empty() {
        return ExitCode::SUCCESS;
    }
    let mut sink = Sink::stdio(terminal::decide(Mode::Human));
    let written = sink.emit(&(), |_| request_table(payloads, by_chief));
    terminal::finish(sink, written)
}

fn write_json(payload: &impl Serialize) -> ExitCode {
    match serde_json::to_value(payload) {
        Ok(value) => super::common::json::write_json(&value),
        Err(error) => super::failure(&error),
    }
}

fn write_detail(out: &mut impl Write, record: &Payload<'_>) -> io::Result<()> {
    writeln!(
        out,
        "request   {}, {}{}",
        display_line(record.id),
        record.state,
        if record.blocking { ", blocking" } else { "" }
    )?;
    if let Some(holder) = record.holder {
        writeln!(out, "holder    {}", display_line(holder))?;
    }
    writeln!(out, "asker     {}", display_line(record.asker))?;
    writeln!(
        out,
        "class     {} ({})",
        display_line(record.class),
        display_line(record.workspace)
    )?;
    if record.binds.len() > 1 || matches!(record.binds, [only] if only != record.workspace) {
        writeln!(out, "binds     {}", display_line(&record.binds.join(", ")))?;
    }
    writeln!(out, "record    {}", display_line(record.record))?;
    writeln!(
        out,
        "opened    {}, updated {}",
        short_stamp(record.opened_at)?,
        short_stamp(record.updated_at)?
    )?;
    writeln!(out, "ask       {}", display_line(record.ask))?;
    for option in record.options {
        writeln!(
            out,
            "            {}  {}",
            display_line(&option.label),
            display_line(&option.text)
        )?;
    }
    writeln!(
        out,
        "advice    asker recommends {}",
        display_line(record.recommendation)
    )?;
    for advice in record.advice {
        writeln!(
            out,
            "advice    {} recommends {} at {}",
            display_line(&advice.seat),
            display_line(&advice.option),
            short_stamp(advice.at)?
        )?;
        if let Some(note) = &advice.note {
            writeln!(out, "            {}", display_line(note))?;
        }
    }
    for ruling in &record.overturned {
        write_settlement(out, "overturned", ruling)?;
    }
    if let Some(ruling) = &record.settlement {
        write_settlement(out, "settled", ruling)?;
    }
    Ok(())
}

fn write_settlement(out: &mut impl Write, label: &str, ruling: &Ruling<'_>) -> io::Result<()> {
    let settlement = ruling.settlement;
    // Detail values start after a ten-column label field. A short label like
    // `settled` pads out to that field with no extra separator, while a full
    // ten-column label like `overturned` still needs one space after it.
    let separator = if label.len() < 10 { "" } else { " " };
    writeln!(
        out,
        "{label:<10}{separator}{}, by {}{} at {} ({})",
        display_line(&settlement.option),
        display_line(&ruling.decider),
        if settlement.terminal {
            " (from a terminal)"
        } else {
            ""
        },
        short_stamp(settlement.at)?,
        if ruling.is_reported() {
            "no grant checked".to_owned()
        } else {
            format!("grant {}", display_line(&grant(ruling)))
        }
    )?;
    if let Some(source) = &settlement.source {
        writeln!(out, "source    {}", display_line(source))?;
        if let Some(entered_by) = &settlement.entered_by {
            writeln!(out, "entered   {}", display_line(entered_by))?;
        } else if !settlement.terminal {
            writeln!(out, "entered   none")?;
        }
    }
    if let Some(limit) = &settlement.limit
        && settlement.workspaces.is_empty()
    {
        writeln!(out, "limit     {}", display_line(limit))?;
    }
    for entry in &settlement.workspaces {
        writeln!(
            out,
            "authority {}: {}{}",
            display_line(&entry.workspace),
            entry
                .grant_id
                .map_or_else(|| "catalog".to_owned(), |id| format!("grant {id}")),
            entry
                .limit
                .as_deref()
                .map(|limit| format!(", limit {}", display_line(limit)))
                .unwrap_or_default()
        )?;
    }
    if let Some(note) = &settlement.note {
        writeln!(out, "note      {}", display_line(note))?;
    }
    if let Some(reopener) = &ruling.reopener {
        match settlement.reopened_at {
            Some(at) => writeln!(
                out,
                "reopened  {} at {}",
                display_line(reopener),
                short_stamp(at)?
            )?,
            None => writeln!(out, "reopened  {}", display_line(reopener))?,
        }
    }
    Ok(())
}

fn short_stamp(value: OffsetDateTime) -> io::Result<String> {
    let stamp = timestamp(value)?;
    Ok(short_time(Some(&stamp), today()).unwrap_or(stamp))
}

fn write_rows(out: &mut impl Write, records: &[Payload<'_>], by_chief: bool) -> io::Result<()> {
    for record in records {
        let row: Vec<String> = record
            .row(by_chief)
            .into_iter()
            .map(|cell| cell.unwrap_or_else(|| "-".to_owned()))
            .collect();
        writeln!(out, "{}", row.join("\t"))?;
    }
    Ok(())
}

/// `CHIEF`, when present, is never left out: it says whose chat holds the context. `ASK`,
/// `SETTLED BY` and `LIMIT` are cut to fit; `request show` and `--json` print each in full. A
/// relayed `SETTLED BY` is long, so it is cut rather than leaving `CHOICE` out with it. While
/// prose would be too narrow to read, the kit leaves out `OPTIONS`, then `RECOMMEND`, then
/// `GRANT`, then `LIMIT`; `request show` prints all of them.
fn request_table(records: &[Payload<'_>], by_chief: bool) -> Table {
    let mut columns: Vec<Column> = vec![
        Column::new("ID"),
        Column::new("STATE"),
        Column::new("HOLDER"),
        Column::new("CLASS"),
        Column::new("ASK").truncatable(),
        Column::new("OPTIONS").optional(1),
        Column::new("RECOMMEND").optional(2),
        Column::new("SETTLED BY").truncatable(),
        Column::new("CHOICE"),
        Column::new("GRANT").right().optional(3),
        Column::new("LIMIT").truncatable().optional(4),
    ];
    if by_chief {
        columns.insert(CHIEF_AT, Column::new("CHIEF"));
    }
    let mut table = Table::new(columns);
    for record in records {
        table.push(record.row(by_chief).into_iter().map(Cell::from));
    }
    table
}

fn grant(ruling: &Ruling<'_>) -> String {
    if ruling.is_reported() {
        return "none".to_owned();
    }
    let settlement = ruling.settlement;
    if settlement.terminal
        || settlement.source.is_some()
        || matches!(settlement.seat.as_str(), "admiral" | "general")
    {
        return settlement.seat.clone();
    }
    if !settlement.workspaces.is_empty() {
        return settlement
            .workspaces
            .iter()
            .map(|entry| {
                let from = entry
                    .grant_id
                    .map_or_else(|| "catalog".to_owned(), |id| id.to_string());
                format!("{}={from}", entry.workspace)
            })
            .collect::<Vec<_>>()
            .join(", ");
    }
    settlement
        .grant_id
        .map_or_else(|| "catalog".to_owned(), |id| id.to_string())
}

fn timestamp(value: OffsetDateTime) -> io::Result<String> {
    value.format(&Rfc3339).map_err(io::Error::other)
}
