//! Installation and removal output: the report as JSON, or a summary a person can scan.

use formation_core::app::init::uninstall::Report as UninstallReport;
use formation_core::app::init::{ExecutableStatus, Item, ProviderStatus, Report, Status};
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use super::Mode;
use super::common::text::display_line;

pub(crate) fn write(result: Result<Report, formation_core::Error>, mode: Mode) -> ExitCode {
    match result {
        Ok(report) if mode == Mode::Json => {
            super::common::json::write_json(&serde_json::json!(report))
        }
        Ok(report) => human(&report),
        Err(error) => super::common::error::refusal(&error, mode),
    }
}

pub(crate) fn uninstall(
    result: Result<UninstallReport, formation_core::Error>,
    mode: Mode,
) -> ExitCode {
    let report = match result {
        Ok(report) => report,
        Err(error) => return super::common::error::refusal(&error, mode),
    };
    if mode == Mode::Json {
        return super::common::json::write_json(&serde_json::json!(report));
    }
    let mut out = io::stdout().lock();
    let result = (|| -> io::Result<()> {
        if report.preview {
            writeln!(out, "Preview only. No changes made.")?;
        }
        items(&mut out, &report.items, None)?;
        for step in &report.next {
            writeln!(out, "{step}")?;
        }
        Ok(())
    })();
    super::common::stdout_result(result)
}

fn human(report: &Report) -> ExitCode {
    let mut out = io::stdout().lock();
    let result = (|| -> io::Result<()> {
        writeln!(out, "home: {}", counts(&report.home))?;
        items(&mut out, &report.home, None)?;
        for provider in &report.providers {
            let name = provider.provider.as_str();
            match provider.status {
                ProviderStatus::Installed => {
                    writeln!(out, "{name}: installed, {}", counts(&provider.items))?;
                    if let Some(skill) = &provider.skill {
                        let raw = skill.to_string_lossy();
                        writeln!(out, "  {:<9}  {}", "skill", cw_cli::escape(&raw))?;
                    }
                    items(&mut out, &provider.items, provider.skill.as_deref())?;
                }
                ProviderStatus::Skipped => writeln!(
                    out,
                    "{name}: skipped, {}",
                    display_line(provider.reason.as_deref().unwrap_or("not selected"))
                )?,
            }
        }
        if let Some(exec) = &report.hook_executable {
            let candidate = exec
                .candidate
                .as_deref()
                .map(|path| cw_cli::escape(&path.to_string_lossy()).into_owned())
                .unwrap_or_default();
            match exec.status {
                ExecutableStatus::Missing => writeln!(
                    out,
                    "warning: no trusted `formation` candidate found on PATH (unverified); hooks exit silently without delivering mail until clients can find it"
                )?,
                ExecutableStatus::UntrustedPath => writeln!(
                    out,
                    "warning: an untrusted PATH entry precedes `formation` candidate {candidate} (unverified); the client's unfiltered lookup may shadow it"
                )?,
                ExecutableStatus::ShellOnly => writeln!(
                    out,
                    "warning: filtered PATH scan found `formation` candidate {candidate} in a shell-only directory (unverified); desktop apps launched outside your shell may not inherit it"
                )?,
                ExecutableStatus::Candidate => writeln!(
                    out,
                    "note: filtered PATH scan found `formation` candidate {candidate} (not executed; client launcher lookup and desktop PATH are unverified)"
                )?,
            }
        }
        if !report.next.is_empty() {
            writeln!(out, "next:")?;
            for step in &report.next {
                writeln!(out, "  {}", display_line(step))?;
            }
        }
        Ok(())
    })();
    super::common::stdout_result(result)
}

/// The items a person needs to see: everything preserved or removed, and anything outside the
/// skill directory that was written. `counts` totals the rest.
fn items(out: &mut impl Write, items: &[Item], skill: Option<&Path>) -> io::Result<()> {
    let shown = |item: &&Item| match item.status {
        Status::Preserved | Status::Removed | Status::WouldRemove | Status::WouldUpdate => true,
        Status::Unchanged => false,
        Status::Created | Status::Updated => {
            skill.is_none_or(|skill| !item.path.starts_with(skill))
        }
    };
    for item in items.iter().filter(shown) {
        let raw = item.path.to_string_lossy();
        let path = cw_cli::escape(&raw);
        match &item.detail {
            Some(detail) => writeln!(
                out,
                "  {:<9}  {path} ({})",
                status_name(item.status),
                display_line(detail)
            )?,
            None => writeln!(out, "  {:<9}  {path}", status_name(item.status))?,
        }
    }
    Ok(())
}

fn counts(items: &[Item]) -> String {
    let order = [
        Status::Created,
        Status::Updated,
        Status::Removed,
        Status::Preserved,
        Status::Unchanged,
    ];
    let parts: Vec<String> = order
        .iter()
        .filter_map(|status| {
            let count = items.iter().filter(|item| item.status == *status).count();
            (count > 0).then(|| format!("{count} {}", status_name(*status)))
        })
        .collect();
    if parts.is_empty() {
        String::from("nothing to do")
    } else {
        parts.join(", ")
    }
}

fn status_name(status: Status) -> &'static str {
    match status {
        Status::Created => "created",
        Status::Updated => "updated",
        Status::Unchanged => "unchanged",
        Status::Removed => "removed",
        Status::WouldRemove => "would remove",
        Status::WouldUpdate => "would update",
        Status::Preserved => "preserved",
    }
}
