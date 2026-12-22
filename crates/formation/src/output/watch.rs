//! Watch command output: wire shape and JSON write.

use cw_cli::{Cell, Column, Sink, Table};
use formation_core::app::watch::Outcome as WatchOutcome;
use formation_core::app::watch::check;
use formation_core::app::watch::reader;
use formation_core::app::watch::set::{Entry, Outcome as SetOutcome, Participant, Reader};
use serde_json::{Value, json};
use std::io::{self, Write};
use std::process::ExitCode;

use super::common::time::{short_time, today};
use super::common::{Mode, terminal};

/// Select the rendering of a listed watch set.
pub(crate) enum SetListFormat {
    Human,
    Json,
}

pub(crate) fn payload(out: WatchOutcome) -> Value {
    json!({
        "items": out.items
            .into_iter()
            .map(|item| json!({
                "probe": item.probe,
                "fingerprint": item.fingerprint,
                "text": item.text,
            }))
            .collect::<Vec<_>>(),
        "failed": out.failed
            .into_iter()
            .map(|failure| json!({
                "probe": failure.probe,
                "error": failure.error,
            }))
            .collect::<Vec<_>>(),
        "remaining": out.remaining,
        "expired": out.expired,
    })
}

pub(crate) fn exited(out: &reader::Outcome) -> ExitCode {
    write(&json!({"room": out.room, "state": "exited"}))
}

pub(crate) fn checked(out: &check::Outcome) -> ExitCode {
    if out.items.is_empty() {
        let _ = writeln!(
            io::stderr().lock(),
            "No items: the command printed nothing."
        );
    }
    let mut value = json!({
        "items": out
            .items
            .iter()
            .map(|item| json!({"fingerprint": item.fingerprint, "text": item.text}))
            .collect::<Vec<_>>(),
    });
    if let Some(warning) = &out.warning {
        value["warning"] = json!(warning);
    }
    write(&value)
}

pub(crate) fn write(value: &Value) -> ExitCode {
    super::common::json::write_json(value)
}

/// Render a watch set result: a mutation's JSON line, the room list, or a refusal.
pub(crate) fn set_result(
    result: Result<SetOutcome, formation_core::Error>,
    format: SetListFormat,
) -> ExitCode {
    match result {
        Ok(SetOutcome::Listed { reader, watches }) => list(&reader, &watches, format),
        Ok(out) => write(&set_payload(&out)),
        Err(error) => super::mail::failure(
            &error,
            super::common::mode::resolve(matches!(format, SetListFormat::Json)),
        ),
    }
}

fn set_payload(out: &SetOutcome) -> Value {
    match out {
        SetOutcome::Added {
            name,
            to,
            replaced,
            every,
            command,
            cwd,
        } => json!({
            "name": name,
            "to": to,
            "replaced": replaced,
            "every_seconds": every,
            "state": "on",
            "command": command,
            "cwd": cwd,
        }),
        SetOutcome::Removed {
            name,
            to,
            forgotten,
        } => json!({"name": name, "to": to, "removed": true, "forgotten": forgotten}),
        SetOutcome::State {
            name,
            to,
            state,
            changed,
        } => json!({"name": name, "to": to, "state": state.as_str(), "changed": changed}),
        SetOutcome::Listed { reader, watches } => list_payload(reader, watches),
        SetOutcome::Stopped { room } => json!({"room": room, "state": "stopped"}),
    }
}

fn list_payload(reader: &Reader, watches: &[Entry]) -> Value {
    let state = match (reader.stopped, &reader.active) {
        (true, _) => "stopped",
        (false, Some(_)) => "live",
        (false, None) => "none",
    };
    json!({
        "reader": {
            "state": state,
            "active": reader.active.as_ref().map(participant_payload),
            "standbys": reader.standbys.iter().map(participant_payload).collect::<Vec<_>>(),
            "since": reader.since,
        },
        "watches": watches
            .iter()
            .map(|watch| json!({
                "name": watch.name,
                "to": watch.to,
                "command": watch.command,
                "cwd": watch.cwd,
                "every_seconds": watch.every,
                "state": watch.state.as_str(),
                "added_by": watch.added_by,
                "added_at": watch.added_at,
                "last_read": watch.last_read,
                "last_result": watch.last_result,
                "sent": watch.sent,
            }))
            .collect::<Vec<_>>(),
    })
}

fn participant_payload(participant: &Participant) -> Value {
    json!({"seat": participant.seat, "pid": participant.pid, "last_beat": participant.last_beat})
}

fn list(reader: &Reader, watches: &[Entry], format: SetListFormat) -> ExitCode {
    if watches.is_empty() {
        let _ = writeln!(io::stderr().lock(), "No watches in this group.");
    }
    if matches!(format, SetListFormat::Json) {
        return super::common::json::write_json(&list_payload(reader, watches));
    }
    let mut sink = Sink::stdio(terminal::decide(Mode::Human));
    let mut reader_text = Vec::new();
    if let Err(error) = write_reader(&mut reader_text, reader) {
        return super::common::error::failure(&error);
    }
    let mut written = sink.emit_text(&(), |_| String::from_utf8_lossy(&reader_text).into_owned());
    if written.is_ok() && !watches.is_empty() {
        written = sink.emit(&(), |_| watch_table(watches));
    }
    terminal::finish(sink, written)
}

/// One row per watch. A narrow terminal loses `ADDED BY`, then `SENT`, then `EVERY (s)`; `--json`
/// carries all three.
fn watch_table(watches: &[Entry]) -> Table {
    let mut table = Table::new([
        Column::new("NAME"),
        Column::new("TO"),
        Column::new("EVERY (s)").right().optional(3),
        Column::new("STATE"),
        Column::new("LAST READ"),
        Column::new("RESULT"),
        Column::new("SENT").right().optional(2),
        Column::new("ADDED BY").optional(1),
    ]);
    let date = today();
    for watch in watches {
        table.push([
            Cell::new(&watch.name),
            Cell::new(&watch.to),
            Cell::new(watch.every.to_string()),
            Cell::new(watch.state.as_str()),
            Cell::from(short_time(watch.last_read.as_deref(), date)),
            Cell::from(watch.last_result.clone()),
            Cell::new(watch.sent.to_string()),
            Cell::new(&watch.added_by),
        ]);
    }
    table
}

fn write_reader(out: &mut impl Write, reader: &Reader) -> io::Result<()> {
    if let Some(active) = &reader.active {
        write_participant(out, "reader: ", active)?;
    } else {
        let state = if reader.stopped { "stopped" } else { "none" };
        write!(out, "reader: {state}")?;
        if let Some(since) = &reader.since {
            write!(
                out,
                " since {}",
                short_time(Some(since), today()).unwrap_or_else(|| "-".into())
            )?;
        }
    }
    for standby in &reader.standbys {
        write_participant(out, "; standby: ", standby)?;
    }
    writeln!(out)
}

fn write_participant(
    out: &mut impl Write,
    label: &str,
    participant: &Participant,
) -> io::Result<()> {
    write!(out, "{label}{}, pid {}", participant.seat, participant.pid)?;
    if let Some(beat) = &participant.last_beat {
        write!(
            out,
            ", last beat {}",
            short_time(Some(beat), today()).unwrap_or_else(|| "-".into())
        )?;
    }
    Ok(())
}
