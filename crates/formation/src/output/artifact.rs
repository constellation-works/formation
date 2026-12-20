//! Artifact command output: machine-readable JSON citations and escaped human views.
//!
//! Raw file contents are never printed and restricted external references are always redacted.

use cw_cli::{Cell, Column, Sink, Table};
use formation_core::app::artifact::{
    ArtifactAdded, ArtifactDetail, ArtifactExport, ArtifactListing, ArtifactOrigin, ArtifactView,
    Outcome,
};
use std::io::{self, Write};
use std::process::ExitCode;

use super::Mode;
use super::common::text::display_line;
use super::common::{json, stdout_result, terminal};

/// Render an artifact command result or diagnostic.
pub(crate) fn result(result: Result<Outcome, formation_core::Error>, mode: Mode) -> ExitCode {
    match result {
        Ok(Outcome::Added(added)) => added_output(&added, mode),
        Ok(Outcome::Listed(listing)) => list_output(&listing, mode),
        Ok(Outcome::Exported(export)) => export_output(&export, mode),
        Ok(Outcome::Shown(detail)) => detail_output(&detail, mode),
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

fn added_output(added: &ArtifactAdded, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(added));
    }
    let mut out = io::stdout().lock();
    let result = (|| -> io::Result<()> {
        writeln!(out, "action        {}", added.action)?;
        write_view(&mut out, &added.artifact, None)
    })();
    stdout_result(result)
}

fn list_output(listing: &ArtifactListing, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(listing));
    }
    if listing.artifacts.is_empty() {
        let _ = writeln!(
            io::stderr().lock(),
            "No matching artifacts found in group {}.",
            display_line(&listing.group)
        );
        return ExitCode::SUCCESS;
    }
    let mut sink = Sink::stdio(terminal::decide(mode));
    let written = sink.emit(&(), |_| list_table(&listing.artifacts));
    terminal::finish(sink, written)
}

fn export_output(export: &ArtifactExport, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(export));
    }
    if export.references.is_empty() {
        let _ = writeln!(
            io::stderr().lock(),
            "No ready artifact references found in group {}.",
            display_line(&export.group)
        );
        return ExitCode::SUCCESS;
    }
    let mut sink = Sink::stdio(terminal::decide(mode));
    let written = sink.emit(&(), |_| export_table(export));
    terminal::finish(sink, written)
}

fn detail_output(detail: &ArtifactDetail, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(detail));
    }
    let mut out = io::stdout().lock();
    stdout_result(write_view(&mut out, &detail.artifact, Some(detail)))
}

fn list_table(artifacts: &[ArtifactView]) -> Table {
    let mut table = Table::new([
        Column::new("ID"),
        Column::new("STATUS"),
        Column::new("VISIBILITY"),
        Column::new("FILE").truncatable(),
        Column::new("ORIGIN").optional(1),
        Column::new("SIZE").optional(2),
    ]);
    for artifact in artifacts {
        table.push([
            Cell::new(display_line(&artifact.artifact_id).into_owned()),
            Cell::new(artifact.status.as_str()),
            Cell::new(artifact.visibility.as_str()),
            Cell::new(display_line(&artifact.file_name).into_owned()),
            Cell::new(format_origin_short(&artifact.attribution)),
            Cell::new(
                artifact
                    .byte_size
                    .map_or_else(|| "-".to_owned(), |size| size.to_string()),
            ),
        ]);
    }
    table
}

fn export_table(export: &ArtifactExport) -> Table {
    let mut table = Table::new([
        Column::new("GROUP"),
        Column::new("ID"),
        Column::new("VISIBILITY"),
        Column::new("FILE").truncatable(),
        Column::new("SIZE").optional(1),
        Column::new("REF").optional(2),
    ]);
    for reference in &export.references {
        table.push([
            Cell::new(display_line(&reference.group).into_owned()),
            Cell::new(display_line(&reference.artifact_id).into_owned()),
            Cell::new(reference.visibility.as_str()),
            Cell::new(display_line(&reference.file_name).into_owned()),
            Cell::new(
                reference
                    .byte_size
                    .map_or_else(|| "-".to_owned(), |size| size.to_string()),
            ),
            Cell::new(
                reference
                    .opaque_ref
                    .as_deref()
                    .map_or_else(|| "-".to_owned(), |value| display_line(value).into_owned()),
            ),
        ]);
    }
    table
}

fn write_view(
    out: &mut impl Write,
    artifact: &ArtifactView,
    detail: Option<&ArtifactDetail>,
) -> io::Result<()> {
    writeln!(out, "artifact      {}", display_line(&artifact.artifact_id))?;
    writeln!(out, "group         {}", display_line(&artifact.group))?;
    writeln!(out, "status        {}", artifact.status.as_str())?;
    if let Some(detail) = detail {
        let verified = if detail.verified {
            "yes"
        } else if detail.artifact.restricted {
            "no (external reference; recorded metadata only)"
        } else {
            "no"
        };
        writeln!(out, "verified      {verified}")?;
        if detail.successor_scope {
            writeln!(out, "scope         successor citation")?;
        }
    }
    writeln!(out, "visibility    {}", artifact.visibility.as_str())?;
    writeln!(out, "file          {}", display_line(&artifact.file_name))?;
    if artifact.original_name != artifact.file_name {
        writeln!(
            out,
            "original      {}",
            display_line(&artifact.original_name)
        )?;
    }
    writeln!(
        out,
        "origin        {}",
        format_origin_full(&artifact.attribution)
    )?;
    if let Some(opaque_ref) = artifact.opaque_ref.as_deref() {
        writeln!(out, "external ref  {}", display_line(opaque_ref))?;
    }
    if let Some(size) = artifact.byte_size {
        if artifact.restricted {
            writeln!(out, "size          {size} bytes (recorded)")?;
        } else {
            writeln!(out, "size          {size} bytes")?;
        }
    }
    if let Some(sha) = artifact.sha256.as_deref() {
        if artifact.restricted {
            writeln!(out, "sha256        {} (recorded)", display_line(sha))?;
        } else {
            writeln!(out, "sha256        {}", display_line(sha))?;
        }
    }
    if let Some(task) = artifact.task_ref.as_deref() {
        writeln!(out, "task          {}", display_line(task))?;
    }
    if let Some(revision) = artifact.group_revision {
        writeln!(out, "revision      {revision}")?;
    }
    writeln!(out, "created       {}", artifact.created_at)?;
    if let Some(published) = artifact.published_at.as_deref() {
        writeln!(out, "published     {published}")?;
    }
    if let Some(last_error) = artifact.last_error.as_deref() {
        writeln!(out, "last error    {}", display_line(last_error))?;
    }
    writeln!(out, "content       not inlined")?;
    writeln!(out, "authority     grants no authority or routes")
}

fn format_origin_short(origin: &ArtifactOrigin) -> String {
    match origin {
        ArtifactOrigin::VerifiedSeat {
            seat_id,
            occupant_generation,
            ..
        } => format!("{}#gen{occupant_generation}", display_line(seat_id)),
        ArtifactOrigin::HistoricalImport {
            source_room,
            source_seat,
            ..
        } => match source_seat.as_deref() {
            Some(seat) => format!(
                "import:{}/{}",
                display_line(source_room),
                display_line(seat)
            ),
            None => format!("import:{}", display_line(source_room)),
        },
    }
}

fn format_origin_full(origin: &ArtifactOrigin) -> String {
    match origin {
        ArtifactOrigin::VerifiedSeat {
            seat_id,
            occupant_generation,
            session_id,
        } => match session_id.as_deref() {
            Some(session) => format!(
                "{} (gen {occupant_generation}, session {})",
                display_line(seat_id),
                display_line(session)
            ),
            None => format!("{} (gen {occupant_generation})", display_line(seat_id)),
        },
        ArtifactOrigin::HistoricalImport {
            source_room,
            source_path,
            source_seat,
        } => match source_seat.as_deref() {
            Some(seat) => format!(
                "historical import from {}:{} (seat {})",
                display_line(source_room),
                display_line(source_path),
                display_line(seat)
            ),
            None => format!(
                "historical import from {}:{} (seat unknown)",
                display_line(source_room),
                display_line(source_path)
            ),
        },
    }
}
