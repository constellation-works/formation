//! `formation update` output: the report as JSON, or a few lines a person can scan.

use formation_core::app::update::{Action, Owner, Report};
use std::io::{self, Write};
use std::process::ExitCode;

use super::Mode;

pub(crate) fn write(result: Result<Report, formation_core::Error>, mode: Mode) -> ExitCode {
    match result {
        Ok(report) if mode == Mode::Json => {
            super::common::json::write_json(&serde_json::json!(report))
        }
        Ok(report) => human(&report),
        Err(error) if error.kind() == formation_core::Kind::Usage && mode == Mode::Human => {
            super::common::error::plain_usage_error(&error)
        }
        Err(error) if error.kind() == formation_core::Kind::Usage => {
            super::common::error::usage_error(&error)
        }
        Err(error) if mode == Mode::Human => super::common::error::plain_error(&error),
        Err(error) => super::common::error::error(&error),
    }
}

fn human(report: &Report) -> ExitCode {
    let mut out = io::stdout().lock();
    let raw = report.binary.to_string_lossy();
    let binary = cw_cli::escape(&raw);
    let owner = match report.owner {
        Owner::Npm => "npm package",
        Owner::Release => "release binary",
        Owner::Unrecognized => "not a published release",
        Owner::Unchecked => "not checked",
    };
    let action = match report.action {
        Action::Current => format!("already at {}", report.current),
        Action::WouldReplace => format!(
            "{} -> {}: would download, verify and replace",
            report.current, report.target
        ),
        Action::TargetUnverified => format!(
            "{} -> {}: target availability unverified",
            report.current, report.target
        ),
        Action::WouldNpmInstall => format!(
            "{} -> {}: would run `{}`",
            report.current,
            report.target,
            report.command.as_deref().unwrap_or_default()
        ),
        Action::Replaced => format!(
            "{} -> {}: replaced with the verified release",
            report.current, report.target
        ),
        Action::NpmInstalled => format!(
            "{} -> {}: installed through npm",
            report.current, report.target
        ),
        Action::Report => format!(
            "{} -> {}: left to you: `{}`",
            report.current,
            report.target,
            report.command.as_deref().unwrap_or_default()
        ),
    };
    let result = (|| -> io::Result<()> {
        writeln!(out, "formation: {action}")?;
        writeln!(out, "binary: {binary} ({owner})")?;
        if let Some(init) = &report.init {
            let changed = init.get("changed").and_then(serde_json::Value::as_bool);
            let providers = init.get("providers").and_then(serde_json::Value::as_array);
            let skipped = providers.is_some_and(|providers| {
                providers
                    .iter()
                    .any(|provider| provider["status"] == "skipped")
            });
            let state = if skipped {
                "convergence results"
            } else if changed == Some(true) {
                "skill and hooks refreshed"
            } else {
                "skill and hooks already current"
            };
            writeln!(out, "init: {state}")?;
            if skipped && let Some(providers) = providers {
                for provider in providers {
                    let name = provider["provider"].as_str().unwrap_or("unknown");
                    match provider["status"].as_str() {
                        Some("skipped") => {
                            let reason = provider["reason"].as_str().unwrap_or("not selected");
                            writeln!(
                                out,
                                "  {}: skipped, {}",
                                cw_cli::escape(name),
                                cw_cli::escape(reason)
                            )?;
                        }
                        Some("installed") => {
                            let changed = provider["items"].as_array().is_some_and(|items| {
                                items.iter().any(|item| {
                                    matches!(
                                        item["status"].as_str(),
                                        Some("created" | "updated" | "removed")
                                    )
                                })
                            });
                            let state = if changed {
                                "refreshed"
                            } else {
                                "already current"
                            };
                            writeln!(out, "  {}: {state}", cw_cli::escape(name))?;
                        }
                        _ => {}
                    }
                }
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
