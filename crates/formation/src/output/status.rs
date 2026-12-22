//! Status output in text and JSON.

use formation_core::app::status::{GroupView, Outcome, View};
use std::io::{self, Write};
use std::process::ExitCode;
use unicode_width::UnicodeWidthStr;

use super::Mode;
use super::common::terminal;
use super::common::text::{display, display_line, take_width, wrap};
use super::common::time::{short_time, today};

pub(crate) fn write(
    result: Result<Outcome, formation_core::Error>,
    mode: Mode,
    full: bool,
) -> ExitCode {
    let view = match result {
        Ok(Outcome::Room(view)) => view,
        Ok(Outcome::Group(view)) => return group(&view, mode, full),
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

fn group(view: &GroupView, mode: Mode, full: bool) -> ExitCode {
    if mode == Mode::Json {
        return super::common::json::write_json(&serde_json::json!(view));
    }
    let terminal = terminal::decide(mode);
    super::common::stdout_result(render_group(
        &mut io::stdout().lock(),
        view,
        terminal.width(),
        full,
    ))
}

fn render_group(
    out: &mut impl Write,
    view: &GroupView,
    width: Option<usize>,
    full: bool,
) -> io::Result<()> {
    let mut line = |value: &str| {
        let display = display_line(value);
        if let Some(width) = width {
            writeln!(out, "{}", take_width(&display, width))
        } else {
            writeln!(out, "{display}")
        }
    };
    line(&format!(
        "group {} | {} | revision {}",
        view.group,
        view.lifecycle.as_str(),
        view.revision
    ))?;
    for platoon in &view.platoons {
        let current = platoon.mode.map_or("unknown", |mode| mode.as_str());
        let requested = platoon
            .requested_mode
            .map_or(String::new(), |next| format!(" → {}", next.as_str()));
        let pending = platoon
            .seats
            .iter()
            .filter(|seat| {
                (seat.pickup != "online" && seat.pickup != "retired") || seat.replacement_pending
            })
            .count();
        let parent = platoon.reports_to.as_deref().unwrap_or("unassigned");
        line(&format!(
            "{}  {current}{requested}  {parent}  {pending} pickup gaps",
            platoon.id
        ))?;
        for seat in platoon.seats.iter().filter(|seat| seat.replacement_pending) {
            line(&format!(
                "  {} replacement pending ({})",
                seat.seat, seat.pickup
            ))?;
        }
    }
    let count = |total: Option<usize>| {
        total.map_or_else(|| "unavailable".to_owned(), |value| value.to_string())
    };
    line(&format!(
        "inbox {}  requests {}  watches {}",
        count(view.inbox.as_ref().map(Vec::len)),
        count(
            view.requests
                .as_ref()
                .map(|counts| counts.values().map(|(total, _)| total).sum())
        ),
        count(view.watches_on),
    ))?;
    if let Some(follow_ups) = &view.missed_follow_ups {
        for item in follow_ups {
            line(&format!(
                "follow up  {}  {}  {}s",
                item.request, item.holder, item.idle_seconds
            ))?;
        }
    }
    if let Some(reader) = &view.reader {
        let state = if reader.active.is_some() {
            "live"
        } else if reader.stopped {
            "stopped"
        } else {
            "idle"
        };
        line(&format!("reader {state}"))?;
    }
    if let Some(messages) = &view.recent {
        for message in messages {
            let first = message.body.lines().next().unwrap_or("");
            line(&format!(
                "recent  #{}  {} → {}  {first}",
                message.receipt, message.sender, message.recipient
            ))?;
            if full {
                for continuation in message.body.lines().skip(1) {
                    line(&format!("        {continuation}"))?;
                }
            }
        }
    }
    for gap in &view.gaps {
        line(&format!("gap  {gap}"))?;
    }
    if full {
        for change in &view.changes {
            let reason = change.reason.as_deref().unwrap_or("");
            line(&format!(
                "change {}  {}  {reason}",
                change.revision, change.kind
            ))?;
            for evidence in &change.evidence_refs {
                line(&format!("        evidence {evidence}"))?;
            }
        }
    }
    Ok(())
}

fn render(
    out: &mut impl Write,
    view: &View,
    width: Option<usize>,
    full: bool,
    color: bool,
) -> io::Result<()> {
    let roster = &view.roster;
    write!(
        out,
        "group {} (legacy), {}",
        display_line(&roster.room),
        roster.status.as_str()
    )?;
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
        let body = display(&message.body);
        if full {
            let body_width = width.map(|width| width.saturating_sub(prefix_width).max(1));
            let lines = wrap(body.as_ref(), body_width);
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
