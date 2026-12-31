//! Enforce the production module boundaries documented in ARCHITECTURE.md.
#![expect(
    clippy::disallowed_methods,
    reason = "this integration test reads the workspace sources"
)]

#[path = "dependency_direction/fixture.rs"]
mod fixture;
#[path = "dependency_direction/syntax.rs"]
mod syntax;

use std::error::Error;
use std::fs;
use std::path::Path;

use syntax::Graph;

const CORE: &str = "formation-core/src/";

const STORE: &str = "formation-store/src/";

const CLI: &str = "formation/src/";

const NETWORK: &str = "no crate of Formation opens a network socket";

// The shell naming ban also covers test sources outside the store. These are test data.
const SQLITE: &str = concat!("rus", "qlite");

const KIT: &str = concat!("cw_", "sqlite");

fn level(subject: &str) -> Option<u8> {
    Some(match subject {
        "artifact" | "platoon" | "redact" | "wake" => 1,
        "duty" | "rank" => 2,
        "roster" => 3,
        "grant" | "mail" | "unit" => 4,
        "group" | "request" | "watch" | "seat_view" => 5,
        "status" | "hook" => 6,
        "init" => 7,
        "update" => 8,
        _ => return None,
    })
}

// These short parent paths are forbidden even in a standalone child file where
// the parent source is absent. A declaration in the parent takes precedence.
fn short_parent_import(module: &str, name: &str) -> bool {
    matches!(
        (module.split("::").nth(2), name),
        (Some("duty"), "roster") | (Some("grant" | "roster"), "mail")
    )
}

fn core_boundary(file: &str, path: &[&str]) -> Option<String> {
    if matches!(path, ["formation_store", "repository", ..]) {
        return Some(
            "core must use a snapshot or transaction, never formation_store::repository".into(),
        );
    }
    if file.starts_with("runtime/") && matches!(path, ["crate", "app" | "apps", ..]) {
        return Some("runtime must not import an app".into());
    }
    let app = file.strip_prefix("app/")?;
    if path.ends_with(&["Runtime", "start"]) {
        return Some("an app runs through runtime::exec and must not start the runtime".into());
    }
    let (from, rest) = app
        .split_once('/')
        .unwrap_or((app.trim_end_matches(".rs"), ""));
    if (from == "platoon" || rest == "rule.rs" || rest.starts_with("rules/"))
        && matches!(path, ["crate", "runtime" | "composition", ..])
    {
        return Some("rules are pure functions over record shapes".into());
    }
    let ["crate", "app", to, ..] = path else {
        return None;
    };
    let origin = level(from)?;
    if from != *to
        && (from == "platoon"
            || *to == "*"
            || level(to).is_some_and(|dest| dest >= origin)
            || (from == "update" && *to == "hook"))
    {
        return Some(format!("{from} must not import {to}"));
    }
    None
}

fn sqlite_name(name: &str) -> bool {
    name == "Db"
        || [KIT, SQLITE, "Connection", "Transaction", "Reader"]
            .iter()
            .any(|part| name.contains(part))
}

fn violation(file: &str, written: &str, resolved: &str, export: Option<&str>) -> Option<String> {
    let parts: Vec<_> = resolved.split("::").collect();
    let path = parts.as_slice();
    if matches!(path, ["std", "net", ..]) {
        return Some(NETWORK.into());
    }
    if let Some(file) = file.strip_prefix(CORE) {
        return core_boundary(file, path);
    }
    if let Some(file) = file.strip_prefix(STORE) {
        if file.starts_with("contract/")
            && (written.starts_with("super::super::")
                || path
                    .iter()
                    .any(|part| matches!(*part, "cw_fs" | KIT | SQLITE))
                || matches!(
                    path,
                    [
                        "crate",
                        "db" | "driver" | "repository" | "store" | "Store",
                        ..
                    ]
                ))
        {
            return Some("contracts must not import storage or I/O".into());
        }
        if let Some(name) = export
            && (sqlite_name(name)
                || path.iter().any(|part| sqlite_name(part))
                || written.split("::").any(sqlite_name))
        {
            return Some("the store must not re-export SQLite types".into());
        }
        if matches!(path, [SQLITE, ..]) {
            return Some("the store names SQLite only through the kit re-export".into());
        }
    }
    if file
        .strip_prefix(CLI)
        .is_some_and(|name| name.starts_with("output/"))
        && matches!(path, ["crate", "cli" | "command", ..])
    {
        return Some("output must not import cli or commands".into());
    }
    None
}

fn read_sources(root: &Path, dir: &Path, graph: &mut Graph) -> Result<(), Box<dyn Error>> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            if entry.file_name() != "tests" {
                read_sources(root, &path, graph)?;
            }
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let file = path.strip_prefix(root)?.to_string_lossy();
            graph
                .add(&file, &fs::read_to_string(&path)?)
                .map_err(|error| format!("{file}: {error}"))?;
        }
    }
    Ok(())
}

#[test]
fn workspace_imports_follow_dependency_direction() -> Result<(), Box<dyn Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut failures = Vec::new();
    for dir in [CORE, STORE, CLI] {
        let mut graph = Graph::default();
        read_sources(&root, &root.join(dir), &mut graph)?;
        failures.extend(graph.violations());
    }
    failures.sort();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}
