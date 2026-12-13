//! Status output in text and JSON.

use formation_core::app::status::View;
use std::io::{self, Write};
use std::process::ExitCode;
use unicode_width::UnicodeWidthStr;

use super::Mode;
use super::common::terminal;
use super::common::text::{take_width, wrap};
use super::common::time::{short_time, today};

pub(crate) fn write(
    result: Result<View, formation_core::Error>,
    mode: Mode,
    full: bool,
) -> ExitCode {
    let view = match result {
        Ok(view) => view,
        Err(error) => return super::mail_failure(&error, mode),
    };
    if mode == Mode::Json {
        return super::common::json::write_json(&serde_json::json!(view));
    }
    // No width (a pipe) means nothing is cut (STD-01 §R15).
    let terminal = terminal::decide(mode);
    let stdout = io::stdout();
    super::common::stdout_result(render(
        &mut stdout.lock(),
        &view,
        terminal.width(),
        full,
        terminal.color(),
    ))
}

fn render(
    out: &mut impl Write,
    view: &View,
    width: Option<usize>,
    full: bool,
    color: bool,
) -> io::Result<()> {
    let roster = &view.roster;
    write!(out, "room {}, {}", roster.room, roster.status.as_str())?;
    if roster.roster_applied {
        write!(
            out,
            ", roster applied {}",
            roster.applied_at.as_deref().unwrap_or("unknown")
        )?;
    }
    writeln!(out)?;
    if roster.roster_applied {
        let held = roster
            .seats
            .iter()
            .filter(|seat| {
                seat.live
                    .as_ref()
                    .is_some_and(|seat| seat.held == Some(true))
            })
            .count();
        let missing = roster
            .seats
            .iter()
            .filter(|seat| seat.live.is_none())
            .map(|seat| seat.name.as_str())
            .collect::<Vec<_>>();
        let extra = roster
            .not_on_roster
            .iter()
            .map(|seat| seat.name.as_str())
            .collect::<Vec<_>>();
        write!(out, "seats     {} of {} held", held, roster.seats.len())?;
        if !missing.is_empty() {
            write!(out, "; not joined: {}", missing.join(", "))?;
        }
        if !extra.is_empty() {
            write!(out, "; not on the roster: {}", extra.join(", "))?;
        }
        writeln!(out)?;
    } else {
        let joined = roster
            .not_on_roster
            .iter()
            .map(|seat| seat.name.as_str())
            .collect::<Vec<_>>();
        writeln!(
            out,
            "seats     {} joined: {}",
            joined.len(),
            joined.join(", ")
        )?;
    }
    for summary in &view.procedures {
        if summary.start.revision.is_some() || summary.close.revision.is_some() {
            writeln!(out, "{}     {}", summary.seat, summary.description())?;
        }
    }
    if let Some(handoff) = &view.handoff {
        writeln!(
            out,
            "incomplete close to {} ({})",
            handoff.owner, handoff.reason
        )?;
        for item in &handoff.unresolved_items {
            writeln!(
                out,
                "{} {} {} ({}), next {}",
                item.seat,
                item.workspace.as_deref().unwrap_or("seat"),
                item.step_id,
                item.status,
                item.next_action
            )?;
        }
    }
    writeln!(
        out,
        "inbox     {} waiting on {}",
        view.inbox.len(),
        view.caller
    )?;
    let total: usize = view.requests.values().sum();
    if total > 0 {
        let holders = view
            .requests
            .iter()
            .map(|(name, count)| format!("{count} with {name}"))
            .collect::<Vec<_>>();
        writeln!(out, "requests  {total} open: {}", holders.join(", "))?;
    }
    let state = if view.reader.active.is_some() {
        "live"
    } else if view.reader.stopped {
        "stopped"
    } else {
        "not live"
    };
    writeln!(out, "watches   reader {}, {} on", state, view.watches_on)?;
    render_recent(out, view, width, full, color)?;
    Ok(())
}

fn render_recent(
    out: &mut impl Write,
    view: &View,
    width: Option<usize>,
    full: bool,
    color: bool,
) -> io::Result<()> {
    let max_seat_width = view
        .recent
        .iter()
        .flat_map(|message| [&message.sender, &message.recipient])
        .map(|name| UnicodeWidthStr::width(name.as_str()))
        .max()
        .unwrap_or(0);
    let today = today();
    let times: Vec<_> = view
        .recent
        .iter()
        .map(|message| {
            short_time(message.sent.as_deref(), today).unwrap_or_else(|| "unknown".into())
        })
        .collect();
    let time_width = times.iter().map(|time| time.len()).max().unwrap_or(0);
    let receipt_width = view
        .recent
        .iter()
        .map(|message| format!("  #{}", message.receipt).len())
        .max()
        .unwrap_or(0);
    let seat_width = width.map_or(max_seat_width, |width| {
        max_seat_width.min(width.saturating_sub(10 + time_width + 7 + receipt_width + 1) / 2)
    });
    for (index, (message, time)) in view.recent.iter().zip(times).enumerate() {
        let label = if index == 0 {
            "recent    "
        } else {
            "          "
        };
        let sender = padded(&take_width(&message.sender, seat_width), seat_width);
        let recipient = padded(&take_width(&message.recipient, seat_width), seat_width);
        let prefix = format!("{label}{time:time_width$}  {sender} → {recipient}  ");
        let receipt = format!("  #{}", message.receipt);
        let natural = UnicodeWidthStr::width(prefix.as_str());
        let (shown_prefix, prefix_width) =
            if let Some(width) = width.filter(|width| natural + receipt.len() >= *width) {
                let fitted = width.saturating_sub(receipt.len());
                (take_width(&prefix, fitted), fitted)
            } else if color {
                let shown = format!(
                    "{label}\x1b[2m{time:time_width$}\x1b[0m  {} → {}  ",
                    colored(&sender, &message.sender),
                    colored(&recipient, &message.recipient)
                );
                (shown, natural)
            } else {
                (prefix, natural)
            };
        let body = message
            .body
            .chars()
            .map(|character| {
                if character == '\n' || !character.is_control() {
                    character
                } else {
                    ' '
                }
            })
            .collect::<String>();
        if full {
            let body_width = width.map(|width| width.saturating_sub(prefix_width).max(1));
            let lines = wrap(&body, body_width);
            for (line_index, line) in lines.iter().enumerate() {
                if line_index == 0 {
                    write!(out, "{shown_prefix}{line}")?;
                } else {
                    write!(out, "\n{}{line}", " ".repeat(prefix_width))?;
                }
            }
            let receipt_overflows = width.is_some_and(|width| {
                lines.last().is_some_and(|line| {
                    UnicodeWidthStr::width(line.as_str()) + prefix_width + receipt.len() > width
                })
            });
            if receipt_overflows {
                write!(out, "\n{}", " ".repeat(prefix_width))?;
            }
            writeln!(out, "{receipt}")?;
        } else {
            let first = body.split('\n').next().unwrap_or("");
            let more = body.contains('\n');
            let body = match width {
                Some(width) => {
                    let available = width.saturating_sub(prefix_width + receipt.len());
                    if UnicodeWidthStr::width(first) <= available && !more {
                        first.to_owned()
                    } else if available == 0 {
                        String::new()
                    } else {
                        format!("{}…", take_width(first, available.saturating_sub(1)))
                    }
                }
                // With no width the first line is never cut; a marker still says more follows.
                None if more => format!("{first}…"),
                None => first.to_owned(),
            };
            writeln!(out, "{shown_prefix}{body}{receipt}")?;
        }
    }
    Ok(())
}

fn padded(name: &str, width: usize) -> String {
    format!(
        "{name}{}",
        " ".repeat(width.saturating_sub(UnicodeWidthStr::width(name)))
    )
}

fn colored(text: &str, name: &str) -> String {
    let hash = name.bytes().fold(0usize, |hash, byte| {
        hash.wrapping_mul(31).wrapping_add(usize::from(byte))
    });
    let color = [31, 32, 33, 34, 35, 36][hash % 6];
    format!("\x1b[{color}m{text}\x1b[0m")
}
