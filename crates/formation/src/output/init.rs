//! `formation init` output: the report as JSON, or a summary a person can scan.

use formation_core::app::init::{HookProvider, Item, ProviderStatus, Report, Status};
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use super::Mode;

pub(crate) fn write(result: Result<Report, formation_core::Error>, mode: Mode) -> ExitCode {
    match result {
        Ok(report) if mode == Mode::Json => {
            super::common::json::write_json(&serde_json::json!(report))
        }
        Ok(report) => human(&report),
        Err(error) if mode == Mode::Human => super::common::error::plain_error(&error),
        Err(error) => super::common::error::error(&error),
    }
}

fn human(report: &Report) -> ExitCode {
    let mut out = io::stdout().lock();
    let result = (|| -> io::Result<()> {
        writeln!(out, "home: {}", counts(&report.home))?;
        items(&mut out, &report.home, None)?;
        for provider in &report.providers {
            let name = provider_name(provider.provider);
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
                    provider.reason.as_deref().unwrap_or("not selected")
                )?,
            }
        }
        if !report.next.is_empty() {
            writeln!(out, "next:")?;
            for step in &report.next {
                writeln!(out, "  {step}")?;
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(error) => super::common::failure(&error),
    }
}

/// The items a person needs to see: everything preserved or removed, and anything outside the
/// skill directory that was written. `counts` totals the rest.
fn items(out: &mut impl Write, items: &[Item], skill: Option<&Path>) -> io::Result<()> {
    let shown = |item: &&Item| match item.status {
        Status::Preserved | Status::Removed => true,
        Status::Unchanged => false,
        Status::Created | Status::Updated => {
            skill.is_none_or(|skill| !item.path.starts_with(skill))
        }
    };
    for item in items.iter().filter(shown) {
        let raw = item.path.to_string_lossy();
        let path = cw_cli::escape(&raw);
        match &item.detail {
            Some(detail) => writeln!(out, "  {:<9}  {path} ({detail})", status_name(item.status))?,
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
        Status::Preserved => "preserved",
    }
}

fn provider_name(provider: HookProvider) -> &'static str {
    match provider {
        HookProvider::Claude => "claude",
        HookProvider::Codex => "codex",
        HookProvider::Antigravity => "antigravity",
    }
}
