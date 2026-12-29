//! Read the local app server's hook listing without exposing its diagnostic text.

use formation_core::Env;
use formation_core::app::mail::codex::{self, Trust};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::Command;

pub(crate) fn check(env: &Env, observed: bool, paths: &[(&str, OsString)]) {
    if let Some(cwd) = codex::workspace(env, observed) {
        let trust = list(cwd, paths).unwrap_or(Trust::Unknown);
        crate::output::hook_trust(trust);
    }
}

fn list(cwd: &Path, paths: &[(&str, OsString)]) -> Option<Trust> {
    let (_, path) = paths.iter().find(|(key, _)| *key == "PATH")?;
    for executable in std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(format!("codex{}", std::env::consts::EXE_SUFFIX)))
        .filter(|file| file.is_file())
    {
        let mut command = Command::new(executable);
        command
            .arg("app-server")
            .env_clear()
            .envs(paths.iter().map(|(key, value)| (*key, value)));
        let cwd = cwd.to_owned();
        // A candidate that started decides the result, even when it fails;
        // only one that could not start falls through to the next entry.
        if let Some(trust) = super::probe::exchange(command, move |mut input, output| {
            let mut reader = BufReader::new(output);
            let client = json!({"name":"formation-hook-check","version":"1"});
            let init = json!({"id":1,"method":"initialize","params":{"clientInfo":client}});
            writeln!(input, "{init}").ok()?;
            reply(&mut reader, 1)?["userAgent"].as_str()?;
            writeln!(input, "{}", json!({"method":"initialized"})).ok()?;
            let query = json!({"id":2,"method":"hooks/list","params":{"cwds":[cwd.to_str()?]}});
            writeln!(input, "{query}").ok()?;
            codex::assess(&reply(&mut reader, 2)?, &cwd)
        }) {
            return trust;
        }
    }
    None
}

fn reply(reader: &mut impl BufRead, id: u8) -> Option<Value> {
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        if !line.ends_with('\n') {
            return None;
        }
        let mut message: Value = serde_json::from_str(&line).ok()?;
        if message["id"] == id && message.get("method").is_none() {
            if message.get("error").is_some() {
                return None;
            }
            return Some(message.get_mut("result")?.take());
        }
    }
}
