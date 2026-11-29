//! Status output in text and JSON.

use formation_core::app::status::View;
use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::Mode;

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
    let stdout = io::stdout();
    let terminal = stdout.is_terminal();
    let width = if terminal {
        terminal_size::terminal_size()
            .map(|(columns, _)| usize::from(columns.0))
            .filter(|columns| *columns > 0)
            .unwrap_or(120)
    } else {
        120
    };
    let color = terminal && std::env::var_os("NO_COLOR").is_none();
    match render(&mut stdout.lock(), &view, width, full, color) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(error) => super::failure(&error),
    }
}

fn render(
    out: &mut impl Write,
    view: &View,
    width: usize,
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
    width: usize,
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
    let now = OffsetDateTime::now_utc().date();
    let times: Vec<_> = view
        .recent
        .iter()
        .map(|message| short_time(message.sent.as_deref(), now))
        .collect();
    let time_width = times.iter().map(|time| time.len()).max().unwrap_or(0);
    let receipt_width = view
        .recent
        .iter()
        .map(|message| format!("  #{}", message.receipt).len())
        .max()
        .unwrap_or(0);
    let seat_width =
        max_seat_width.min(width.saturating_sub(10 + time_width + 7 + receipt_width + 1) / 2);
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
        let prefix_width = UnicodeWidthStr::width(prefix.as_str());
        let shown_prefix = if prefix_width + receipt.len() >= width {
            take_width(&prefix, width.saturating_sub(receipt.len()))
        } else if color {
            format!(
                "{label}\x1b[2m{time:time_width$}\x1b[0m  {} → {}  ",
                colored(&sender, &message.sender),
                colored(&recipient, &message.recipient)
            )
        } else {
            prefix
        };
        let prefix_width = if prefix_width + receipt.len() >= width {
            width.saturating_sub(receipt.len())
        } else {
            prefix_width
        };
        let available = width.saturating_sub(prefix_width + receipt.len());
        let body = message
            .body
            .chars()
            .map(|character| {
                if character == '\n' {
                    character
                } else if character.is_control() {
                    ' '
                } else {
                    character
                }
            })
            .collect::<String>();
        if full {
            let body_width = width.saturating_sub(prefix_width).max(1);
            let lines = wrap(&body, body_width);
            for (line_index, line) in lines.iter().enumerate() {
                if line_index == 0 {
                    write!(out, "{shown_prefix}{line}")?;
                } else {
                    write!(out, "\n{}{line}", " ".repeat(prefix_width))?;
                }
            }
            if lines.last().is_some_and(|line| {
                UnicodeWidthStr::width(line.as_str()) + prefix_width + receipt.len() > width
            }) {
                write!(out, "\n{}", " ".repeat(prefix_width))?;
            }
            writeln!(out, "{receipt}")?;
        } else {
            let first = body.split('\n').next().unwrap_or("");
            let truncated = UnicodeWidthStr::width(first) > available || body.contains('\n');
            let body = if truncated && available == 0 {
                String::new()
            } else if truncated {
                format!("{}…", take_width(first, available.saturating_sub(1)))
            } else {
                first.to_owned()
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

fn short_time(sent: Option<&str>, today: time::Date) -> String {
    let Some(time) = sent.and_then(|text| OffsetDateTime::parse(text, &Rfc3339).ok()) else {
        return "unknown".into();
    };
    let time = time.to_offset(time::UtcOffset::UTC);
    if time.date() == today {
        format!("{:02}:{:02}", time.hour(), time.minute())
    } else {
        format!(
            "{:02}-{:02} {:02}:{:02}",
            u8::from(time.month()),
            time.day(),
            time.hour(),
            time.minute()
        )
    }
}

fn take_width(text: &str, width: usize) -> String {
    let mut used = 0;
    text.chars()
        .take_while(|character| {
            used += UnicodeWidthChar::width(*character).unwrap_or(0);
            used <= width
        })
        .collect()
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut result = Vec::new();
    for line in text.split('\n') {
        let mut rest = line;
        while UnicodeWidthStr::width(rest) > width {
            let part = take_width(rest, width);
            if part.is_empty() {
                break;
            }
            rest = &rest[part.len()..];
            result.push(part);
        }
        result.push(rest.to_owned());
    }
    result
}

#[cfg(test)]
mod tests;
