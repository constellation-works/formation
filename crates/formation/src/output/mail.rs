//! Mail command output: wire shapes and human views.

mod envelope;
#[cfg(test)]
mod tests;

use cw_cli::{Cell, Column, Sink, Table};
use formation_core::app::mail::{
    LogMessage, Message, Outcome, Reach, ScribeStatus, SeatMailbox, SentMessage, Thread,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::io::{self, Write};
use std::process::ExitCode;
use time::Date;

use super::common::Mode;
use super::common::terminal;
use super::common::text::{display, wrap};
use super::common::time::{short_time, today};
use envelope::Envelope;

const SESSIONLESS_JOIN_NOTICE: &str = "note: joined without a host session (no \
    CLAUDE_CODE_SESSION_ID, CODEX_THREAD_ID, or ANTIGRAVITY_CONVERSATION_ID); hooks will not \
    auto-deliver mail — join from a host chat or read mail with `formation mail inbox`.";

#[derive(Serialize)]
struct ThreadView<'a> {
    latest: Option<&'a str>,
    seats: &'a [String],
    count: usize,
    state: &'static str,
    first_line: &'a str,
    messages: &'a [LogMessage],
}

/// Keep a failed lookup's warning inside its single error diagnostic.
pub(crate) fn unnamed_join(
    outcome: Result<Outcome, formation_core::Error>,
    mode: Mode,
) -> ExitCode {
    const WARNING: &str = "warning: unnamed mail join is deprecated.";
    const COMMAND: &str = "formation mail join <seat> --group <group>";
    match outcome {
        Ok(joined) => {
            let _ = writeln!(io::stderr().lock(), "{WARNING} Use {COMMAND}.");
            result(Ok(joined), mode)
        }
        Err(error) => {
            let message = super::common::error::message(&error);
            let diagnostic = if message.contains(COMMAND) {
                format!("{message}. {WARNING}")
            } else {
                format!("{message}. {WARNING} Use {COMMAND}.")
            };
            super::common::error::input_failure(error.code(), &diagnostic, mode)
        }
    }
}

/// Render one mail result in the resolved mode.
pub(crate) fn result(result: Result<Outcome, formation_core::Error>, mode: Mode) -> ExitCode {
    if mode == Mode::Human
        && let Ok(Outcome::Joined {
            session_bound: false,
            ..
        }) = &result
    {
        let _ = writeln!(io::stderr().lock(), "{SESSIONLESS_JOIN_NOTICE}");
    }
    match result {
        Ok(Outcome::SentHistory { messages, total }) => sent_history(&messages, total, mode),
        Ok(Outcome::Threads {
            threads,
            total,
            full,
        }) => thread_history(&threads, total, full, mode),
        Ok(Outcome::Log { messages, full }) if mode == Mode::Human => {
            log_history(&messages, full, mode)
        }
        Ok(Outcome::Seats(seats)) if mode == Mode::Human => seats_view(&seats, mode),
        Ok(Outcome::Inbox { seat, messages }) if mode == Mode::Human => {
            inbox_view(&seat, &messages, mode)
        }
        Ok(Outcome::Show { thread, .. }) if mode == Mode::Human => show_view(&thread, mode),
        Ok(out) if mode == Mode::Human => human(&out),
        Ok(out) => super::common::json::write_json(&payload(&out)),
        Err(error) => failure(&error, mode),
    }
}

/// Render a mail failure on stderr: one plain line for a person, one JSON object otherwise.
pub(crate) fn failure(error: &formation_core::Error, mode: Mode) -> ExitCode {
    if mode == Mode::Human {
        super::common::error::plain_error(&super::common::error::message(error))
    } else {
        super::common::error::error(error)
    }
}

fn payload(out: &Outcome) -> Value {
    match out {
        Outcome::Joined {
            group,
            seat,
            generation,
            replaced_session,
            scribe,
            ..
        } => json!({
            "group": group,
            "seat": seat,
            "generation": generation,
            "rebound": replaced_session.is_some(),
            "replaced_session": replaced_session,
            "scribe": scribe,
        }),
        Outcome::Left { group, seat } => json!({"group": group, "seat": seat}),
        Outcome::Seats(seats) => json!({"seats": seats}),
        Outcome::Sent {
            id,
            receipt,
            held,
            recipient,
            seen,
        } => json!({
            "id": id,
            "receipt": receipt,
            "held": held,
            "recipient_state": recipient,
            "recipient_seen": seen,
        }),
        Outcome::Inbox { messages, .. } => json!({"messages": messages}),
        Outcome::SentHistory { messages, total } => sent_history_payload(messages, *total),
        Outcome::Log { messages, .. } => json!({"messages": messages}),
        Outcome::Threads { .. } => unreachable!("rendered with thread history"),
        Outcome::Show { selected, thread } => {
            json!({"message": thread[*selected], "thread": thread})
        }
        Outcome::Ack(receipts) => json!({
            "acknowledged": match receipts.as_slice() {
                [receipt] => Some(receipt),
                _ => None,
            },
            "receipts": receipts,
        }),
    }
}

fn human(out: &Outcome) -> ExitCode {
    let mut stdout = io::stdout().lock();
    super::common::stdout_result(write_human(&mut stdout, out))
}

fn write_human(out: &mut impl Write, outcome: &Outcome) -> io::Result<()> {
    match outcome {
        Outcome::Joined {
            group,
            seat,
            replaced_session,
            scribe,
            ..
        } => {
            match replaced_session {
                Some(session) => write!(
                    out,
                    "Rebound seat {seat} in group {group} (replaced session {session})"
                )?,
                None => write!(out, "Joined group {group} as {seat}")?,
            }
            let message = match scribe {
                ScribeStatus::NotLinked => "No Scribe link",
                ScribeStatus::NoSession => "No session to join Scribe",
                ScribeStatus::Unchanged => "Scribe unchanged",
                ScribeStatus::Joined => "Joined Scribe",
                ScribeStatus::Unavailable => "Scribe unavailable",
                ScribeStatus::Unconfirmed => "Scribe did not confirm membership",
            };
            writeln!(out, ". {message}.")
        }
        Outcome::Left { group, seat } => writeln!(out, "Left seat {seat} in group {group}"),
        Outcome::Seats(_) => unreachable!("rendered with the seat table"),
        Outcome::Sent {
            id,
            receipt,
            recipient,
            seen,
            ..
        } => writeln!(
            out,
            "Stored {id} as receipt {receipt}{}",
            match recipient {
                Some(Reach::Listening) => "; the recipient is listening".to_owned(),
                Some(Reach::Working) =>
                    "; the recipient is working and reads it when its turn ends".to_owned(),
                Some(Reach::Away) => match short_time(seen.as_deref(), today()) {
                    Some(at) => format!("; the recipient is away since {at} and must be woken"),
                    None => "; the recipient is away and must be woken".to_owned(),
                },
                None => String::new(),
            },
        ),
        Outcome::Inbox { .. } => unreachable!("rendered with envelopes"),
        Outcome::SentHistory { .. } => unreachable!("rendered with sent history"),
        Outcome::Log { .. } => unreachable!("rendered with log history"),
        Outcome::Threads { .. } => unreachable!("rendered with thread history"),
        Outcome::Show { .. } => unreachable!("rendered with envelopes"),
        Outcome::Ack(receipts) => writeln!(
            out,
            "Acknowledged receipt{} {}",
            if receipts.len() == 1 { "" } else { "s" },
            receipts
                .iter()
                .map(i64::to_string)
                .collect::<Vec<_>>()
                .join(", "),
        ),
    }
}

fn thread_history(threads: &[Thread], total: usize, full: bool, mode: Mode) -> ExitCode {
    let views: Vec<_> = threads
        .iter()
        .map(|thread| {
            let latest = &thread.messages[thread.messages.len() - 1];
            ThreadView {
                latest: latest.sent.as_deref(),
                seats: &thread.seats,
                count: thread.messages.len(),
                state: latest.state.as_str(),
                first_line: first_line(&thread.messages[0]),
                messages: &thread.messages,
            }
        })
        .collect();
    // Hazard: this branch decides every output of `mail log --threads`. Two docs restate
    // that contract and go stale when it changes: `docs/design/mail-log/2_design.md` and
    // `plugin/skills/formation/references/mail.md`. The four outputs are: piped (automatic,
    // stdout not a terminal) with a nonempty result, the threads JSON document; piped with an
    // empty result, a notice on stderr, empty stdout and exit 0; explicit JSON (`--json` or
    // `FORMATION_FORMAT=json`), the document even when empty; and human (a terminal or
    // `FORMATION_FORMAT=human`), the table. Change this branch and those two docs in one
    // delivery. Name the mode each sentence applies to, for example "in automatic piped mode,
    // an empty result leaves stdout empty", and never state a JSON or table promise without
    // that qualifier. `messages` holds only the envelopes the caller can see; say so where it
    // is claimed.
    if views.is_empty() {
        let _ = writeln!(
            io::stderr().lock(),
            "No matching mail threads in this group."
        );
        if mode == Mode::Piped {
            return ExitCode::SUCCESS;
        }
    }
    let truncated = views.len() < total;
    // Only a person gets the table. Nonempty piped output is the JSON document.
    if mode != Mode::Human {
        return super::common::json::write_json(&json!({
            "threads": views, "total": total, "truncated": truncated,
        }));
    }
    let mut sink = Sink::stdio(terminal::decide(mode));
    let today = today();
    let mut written = sink.emit(&views, |views| thread_table(views, today));
    if written.is_ok() && full {
        written = write_bodies(&mut sink, views.iter().flat_map(|thread| thread.messages));
    }
    if written.is_ok() && truncated {
        sink.notice(&format!("Showing {} of {total} mail threads.", views.len()));
    }
    terminal::finish(sink, written)
}

/// The flat log for a person: the kit's table, or with `full` each envelope as the header line
/// of `mail inbox` and its whole body, which a table has no row for.
fn log_history(messages: &[LogMessage], full: bool, mode: Mode) -> ExitCode {
    if full {
        return envelope_view(messages.iter().map(Envelope::from), mode);
    }
    let mut sink = Sink::stdio(terminal::decide(mode));
    let today = today();
    let written = sink.emit(messages, |messages| log_table(messages, today));
    terminal::finish(sink, written)
}

/// `mail inbox`: each unacknowledged envelope as a header line and its wrapped body.
fn inbox_view(seat: &str, messages: &[Message], mode: Mode) -> ExitCode {
    let mut sink = Sink::stdio(terminal::decide(mode));
    if messages.is_empty() {
        sink.notice("No unacknowledged mail.");
    }
    let envelopes = messages
        .iter()
        .map(|message| Envelope::inbox(message, seat));
    emit_envelopes(sink, envelopes)
}

/// `mail show`: the thread's envelopes in receipt order, each as a header line and its body.
fn show_view(thread: &[LogMessage], mode: Mode) -> ExitCode {
    envelope_view(thread.iter().map(Envelope::from), mode)
}

fn envelope_view<'a>(envelopes: impl Iterator<Item = Envelope<'a>>, mode: Mode) -> ExitCode {
    emit_envelopes(Sink::stdio(terminal::decide(mode)), envelopes)
}

fn emit_envelopes<'a>(mut sink: Sink, envelopes: impl Iterator<Item = Envelope<'a>>) -> ExitCode {
    let text = envelope::text(envelopes, today(), sink.terminal().width());
    let written = if text.is_empty() {
        Ok(())
    } else {
        sink.emit_text(&(), |()| text)
    };
    terminal::finish(sink, written)
}

/// `mail who`: one row per joined seat.
fn seats_view(seats: &[SeatMailbox], mode: Mode) -> ExitCode {
    let mut sink = Sink::stdio(terminal::decide(mode));
    if seats.is_empty() {
        sink.notice("No joined seats.");
    }
    let today = today();
    let written = sink.emit(seats, |seats| seat_table(seats, today));
    terminal::finish(sink, written)
}

/// Names first, then the seat's state and last activity, then the counts right-aligned.
fn seat_table(seats: &[SeatMailbox], today: Date) -> Table {
    let mut table = Table::new([
        Column::new("SEAT"),
        Column::new("STATE"),
        Column::new("SEEN"),
        Column::new("UNDELIVERED").right(),
        Column::new("UNACKNOWLEDGED").right(),
    ]);
    for seat in seats {
        table.push([
            Cell::new(seat.status.name.as_str()),
            Cell::from(seat.recipient_state.map(Reach::as_str)),
            Cell::from(short_time(seat.status.seen.as_deref(), today)),
            Cell::new(seat.status.undelivered.to_string()),
            Cell::new(seat.status.unacknowledged.to_string()),
        ]);
    }
    table
}

/// One row per envelope. `FIRST LINE` is the one column cut to fit; the receipt leads, because
/// `mail show` takes it. `RE` is left out when no envelope links to a receipt or a request, and a
/// narrow terminal loses `RE` and then `STATE`, which `mail show` prints.
fn log_table(messages: &[LogMessage], today: Date) -> Table {
    let mut table = Table::new([
        Column::new("RECEIPT").right(),
        Column::new("TIME"),
        Column::new("FROM"),
        Column::new("TO"),
        Column::new("STATE").optional(2),
        Column::new("RE").right().optional(1),
        Column::new("FIRST LINE").truncatable(),
    ]);
    for message in messages {
        table.push([
            Cell::new(message.receipt.to_string()),
            Cell::from(short_time(message.sent.as_deref(), today)),
            Cell::new(match &message.watch_name {
                Some(name) => format!("watch {name}"),
                None => message.sender.clone(),
            }),
            Cell::new(message.recipient.as_str()),
            Cell::new(message.state.as_str()),
            Cell::from(
                message
                    .reply_to
                    .map(|receipt| receipt.to_string())
                    .or_else(|| message.request_id.clone()),
            ),
            Cell::new(display(first_line(message)).into_owned()),
        ]);
    }
    table
}

/// One row per thread, led by the receipt of its first envelope, which `mail show` takes. A narrow
/// terminal loses `STATE`, which `mail show` prints.
fn thread_table(threads: &[ThreadView<'_>], today: Date) -> Table {
    let mut table = Table::new([
        Column::new("RECEIPT").right(),
        Column::new("TIME"),
        Column::new("SEATS"),
        Column::new("COUNT").right(),
        Column::new("STATE").optional(1),
        Column::new("FIRST LINE").truncatable(),
    ]);
    for thread in threads {
        table.push([
            Cell::from(
                thread
                    .messages
                    .first()
                    .map(|message| message.receipt.to_string()),
            ),
            Cell::from(short_time(thread.latest, today)),
            Cell::new(thread.seats.join(", ")),
            Cell::new(thread.count.to_string()),
            Cell::new(thread.state),
            Cell::new(display(thread.first_line).into_owned()),
        ]);
    }
    table
}

fn first_line(message: &LogMessage) -> &str {
    message.body.lines().next().unwrap_or("")
}

/// Each whole body after the table, under its receipt and indented like an envelope body, so
/// no body line can pass for a receipt line. Wrapped at word boundaries to the terminal's width
/// less the indent, and kept whole when no width is known. A blank line carries no indent.
fn write_bodies<'a>(
    sink: &mut Sink,
    messages: impl Iterator<Item = &'a LogMessage>,
) -> cw_cli::Result<()> {
    let width = sink
        .terminal()
        .width()
        .map(|width| width.saturating_sub(envelope::INDENT.len()));
    let mut text = String::new();
    for message in messages {
        text.push_str(&format!("\nReceipt {}:\n", message.receipt));
        for line in wrap(&message.body, width) {
            if !line.is_empty() {
                text.push_str(envelope::INDENT);
                text.push_str(&line);
            }
            text.push('\n');
        }
    }
    if text.is_empty() {
        return Ok(());
    }
    sink.emit_text(&(), |()| text)
}

fn sent_history(messages: &[SentMessage], total: i64, mode: Mode) -> ExitCode {
    if messages.is_empty() {
        let _ = writeln!(io::stderr().lock(), "No sent mail for this seat.");
    }
    match mode {
        Mode::Json => super::common::json::write_json(&sent_history_payload(messages, total)),
        Mode::Human => {
            let mut sink = Sink::stdio(terminal::decide(mode));
            let today = today();
            let written = sink.emit(messages, |messages| sent_table(messages, today));
            if written.is_ok() && is_truncated(messages.len(), total) {
                sink.notice(&format!(
                    "Showing {} of {total} sent messages.",
                    messages.len()
                ));
            }
            terminal::finish(sink, written)
        }
        Mode::Piped => {
            let mut stdout = io::stdout().lock();
            let result = write_sent_rows(&mut stdout, messages);
            if result.is_ok() && is_truncated(messages.len(), total) {
                let _ = writeln!(
                    io::stderr().lock(),
                    "Showing {} of {total} sent messages.",
                    messages.len(),
                );
            }
            super::common::stdout_result(result)
        }
    }
}

fn sent_history_payload(messages: &[SentMessage], total: i64) -> Value {
    json!({
        "messages": messages,
        "total": total,
        "truncated": is_truncated(messages.len(), total),
    })
}

fn is_truncated(count: usize, total: i64) -> bool {
    i64::try_from(count).is_ok_and(|count| count < total)
}

/// `mail sent` for a person, in the order of a `mail log` row; it keeps `ID`, because a sender
/// reads this list to find the key of a send it may retry. Only a narrow terminal loses it, and
/// `mail show` and `--json` carry it.
fn sent_table(messages: &[SentMessage], today: Date) -> Table {
    let mut table = Table::new([
        Column::new("RECEIPT").right(),
        Column::new("TIME"),
        Column::new("TO"),
        Column::new("STATE"),
        Column::new("ID").optional(1),
    ]);
    for message in messages {
        table.push([
            Cell::new(message.receipt.to_string()),
            Cell::from(short_time(message.sent.as_deref(), today)),
            Cell::new(message.recipient.as_str()),
            Cell::new(message.state.as_str()),
            Cell::new(message.id.as_str()),
        ]);
    }
    table
}

/// The piped form of `mail sent`: tab-separated rows, which scripts parse.
fn write_sent_rows(out: &mut impl Write, messages: &[SentMessage]) -> io::Result<()> {
    for message in messages {
        writeln!(
            out,
            "{}\t{}\t{}\t{}\t{}",
            message.receipt,
            message.id,
            message.recipient,
            message.sent.as_deref().unwrap_or("-"),
            message.state.as_str(),
        )?;
    }
    Ok(())
}
