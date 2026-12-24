//! Pure validation, line-contract parsing, and formatting rules for `formation watch`.

use std::collections::HashSet;
use std::time::Duration;

use super::{Error, refused};

/// Default interval between probe polls in seconds.
pub const DEFAULT_EVERY_SECONDS: u64 = 120;

/// Minimum allowed interval between probe polls in seconds.
pub const MIN_EVERY_SECONDS: u64 = 10;

/// Default blocking wait timeout in seconds.
pub const DEFAULT_WAIT_TIMEOUT_SECONDS: u64 = 300;

/// Maximum wall-clock runtime for a single probe execution in seconds.
pub const PROBE_TIMEOUT_SECONDS: u64 = 60;

/// Maximum items handed over per report or per mailed envelope.
pub(super) const MAX_BATCH_ITEMS: usize = 20;

/// Consecutive successful complete reads omitting a fingerprint before forgetting it.
pub(super) const FORGET_AFTER_ABSENT_READS: u32 = 2;

/// The stored result of a read that returned nothing usable.
pub(super) const READ_FAILED: &str = "read failed";

const PARTIAL_READ: &str = "partial";

const MAX_PROBE_NAME_LEN: usize = 32;

const MAX_COMMAND_BYTES: usize = 8192;

const MAX_FINGERPRINT_CHARS: usize = 200;

const MAX_TEXT_CHARS: usize = 400;

const PARTIAL_READ_PREFIX: &str = "!formation-watch-partial ";

#[derive(Clone, Debug)]
pub(super) struct ProbeSpec {
    pub(super) name: String,
    pub(super) command: String,
}

#[derive(Clone, Debug)]
pub(super) struct ParsedLine {
    pub(super) fingerprint: String,
    pub(super) text: String,
}

pub(super) struct ProbeRead {
    pub(super) items: Vec<ParsedLine>,
    pub(super) warning: Option<String>,
}

pub(super) fn parse_probes(raw: &[String]) -> Result<Vec<ProbeSpec>, Error> {
    if raw.is_empty() {
        return Err(refused(
            "probe_required",
            "at least one --probe <name>=<command> is required",
        ));
    }

    let mut seen = HashSet::with_capacity(raw.len());
    let mut specs = Vec::with_capacity(raw.len());

    for entry in raw {
        let Some((name, command)) = entry.split_once('=') else {
            return Err(refused(
                "invalid_probe",
                format!("invalid probe `{entry}`: expected <name>=<command>"),
            ));
        };
        probe_name(name)?;
        if !seen.insert(name) {
            return Err(refused(
                "duplicate_probe",
                format!("duplicate probe name `{name}`"),
            ));
        }
        if command.trim().is_empty() {
            return Err(refused(
                "invalid_probe",
                format!("probe `{name}` command must not be empty"),
            ));
        }
        specs.push(ProbeSpec {
            name: name.to_owned(),
            command: command.to_owned(),
        });
    }

    Ok(specs)
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_PROBE_NAME_LEN
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

pub(super) fn watch_name(name: &str) -> Result<(), Error> {
    if valid_name(name) {
        Ok(())
    } else {
        Err(refused(
            "invalid_watch_name",
            format!(
                "invalid watch name `{name}` (use 1-32 lowercase ASCII letters, digits or hyphens)"
            ),
        ))
    }
}

pub(super) fn probe_name(name: &str) -> Result<(), Error> {
    if valid_name(name) {
        Ok(())
    } else {
        Err(refused(
            "invalid_probe_name",
            format!(
                "invalid probe name `{name}` (use 1-32 lowercase ASCII letters, digits or hyphens)"
            ),
        ))
    }
}

pub(super) fn every(interval: Duration) -> Result<(), Error> {
    if interval < Duration::from_secs(MIN_EVERY_SECONDS) {
        return Err(refused(
            "invalid_interval",
            format!("--every must be at least {MIN_EVERY_SECONDS} seconds"),
        ));
    }
    Ok(())
}

/// The command a watch stores: one word is shell text as written, several words are one command
/// line with each word quoted, so `-- ./probe "two words"` keeps its arguments apart.
pub(super) fn watch_command(words: &[String]) -> Result<String, Error> {
    let text = match words {
        [single] => single.clone(),
        _ => words
            .iter()
            .map(|word| shell_quote(word))
            .collect::<Vec<_>>()
            .join(" "),
    };
    if text.trim().is_empty() {
        return Err(refused(
            "invalid_command",
            "watch command must not be empty; pass it after `--`",
        ));
    }
    if text.len() > MAX_COMMAND_BYTES {
        return Err(refused(
            "invalid_command",
            format!("watch command must be at most {MAX_COMMAND_BYTES} bytes"),
        ));
    }
    Ok(text)
}

fn shell_quote(word: &str) -> String {
    let plain = !word.is_empty()
        && word.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(
                    byte,
                    b'_' | b'-' | b'.' | b'/' | b':' | b'=' | b'@' | b'%' | b'+' | b','
                )
        });
    if plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// The working directory a watch is stored with: absolute and valid UTF-8.
pub(super) fn watch_cwd(cwd: Option<&std::path::Path>) -> Result<&str, Error> {
    match cwd {
        Some(path) if path.is_absolute() => path.to_str().ok_or_else(|| {
            refused(
                "invalid_cwd",
                "the working directory is not valid UTF-8; run from another directory",
            )
        }),
        _ => Err(refused(
            "invalid_cwd",
            "cannot read the working directory; run from an existing directory",
        )),
    }
}

pub(super) fn seat_name(name: &str) -> Result<(), Error> {
    if formation_store::contract::bounded_identifier(name) {
        Ok(())
    } else {
        Err(refused(
            "invalid_identifier",
            "invalid identifier (use 1-96 letters, digits, hyphens or underscores)",
        ))
    }
}

pub(super) fn parse_output(stdout: &[u8]) -> Result<ProbeRead, String> {
    let text =
        std::str::from_utf8(stdout).map_err(|_| "probe stdout is not valid UTF-8".to_owned())?;
    let mut lines = text.lines().enumerate().peekable();
    let partial = lines
        .peek()
        .and_then(|(_, line)| line.strip_prefix(PARTIAL_READ_PREFIX))
        .filter(|message| !message.contains('\t'));
    let warning = if let Some(message) = partial {
        let message = message.trim();
        if message.is_empty() {
            return Err("partial probe read needs a warning".to_owned());
        }
        let warning = Some(first_line(message));
        lines.next();
        warning
    } else {
        None
    };
    let mut seen = HashSet::new();
    let mut items = Vec::new();

    for (index, line) in lines {
        let line_no = index + 1;
        let Some((fingerprint, raw_text)) = line.split_once('\t') else {
            return Err(format!("line {line_no}: expected <fingerprint><TAB><text>"));
        };
        let fingerprint_len = fingerprint.chars().count();
        if fingerprint_len == 0 || fingerprint_len > MAX_FINGERPRINT_CHARS {
            return Err(format!(
                "line {line_no}: fingerprint must be 1 to {MAX_FINGERPRINT_CHARS} characters"
            ));
        }
        if seen.insert(fingerprint.to_owned()) {
            items.push(ParsedLine {
                fingerprint: fingerprint.to_owned(),
                text: truncate_chars(raw_text, MAX_TEXT_CHARS),
            });
        }
    }

    if warning.is_some() && items.is_empty() {
        return Err("partial probe read returned no items".to_owned());
    }
    Ok(ProbeRead { items, warning })
}

/// The stored result of a read that returned `count` items.
pub(super) fn read_result(count: usize, partial: bool) -> String {
    let unit = if count == 1 { "item" } else { "items" };
    let state = if partial { PARTIAL_READ } else { "ok" };
    format!("{state}, {count} {unit}")
}

/// Whether a stored result is a failed or a partial read.
pub(super) fn was_incomplete(result: &str) -> bool {
    result == READ_FAILED || result.starts_with(PARTIAL_READ)
}

pub(super) fn first_line(text: &str) -> String {
    let line = text
        .lines()
        .find(|candidate| !candidate.trim().is_empty())
        .unwrap_or("probe failed")
        .trim_end_matches('\r');
    truncate_chars(line, MAX_TEXT_CHARS)
}

pub(super) fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let keep = max_chars.saturating_sub(1);
    let prefix: String = chars.by_ref().take(keep).collect();
    match chars.next() {
        None => prefix,
        Some(last) => match chars.next() {
            None => {
                let mut full = prefix;
                full.push(last);
                full
            }
            Some(_) => {
                let mut cut = prefix;
                cut.push('…');
                cut
            }
        },
    }
}

pub(super) fn mail_line(probe: &str, text: &str) -> String {
    format!("{probe} | {text}")
}

pub(super) fn failed_mail_line(probe: &str, error: &str) -> String {
    format!("{probe} | read failed: {error}")
}
