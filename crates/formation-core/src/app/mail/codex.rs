//! Local hook trust is diagnostic only. It cannot establish a seat's reach.

use formation_store::contract::{GroupSeatState, HookProvider};
use serde_json::Value;
use std::path::Path;

use crate::Env;

/// What the local Codex profile reports for Formation's two mail hooks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Trust {
    /// Both events are enabled and trusted or managed.
    Ready,
    /// At least one event needs manual review.
    Review,
    /// The listing is incomplete or could not be verified.
    Unknown,
}

pub(crate) fn observed(seat: &GroupSeatState) -> bool {
    seat.retired_at.is_none() && seat.hook_provider == Some(HookProvider::Codex)
}

/// A Codex caller can need help even before its first hook runs.
pub fn workspace(env: &Env, observed: bool) -> Option<&Path> {
    let relevant = env
        .session_source()
        .map_or(observed, |(_, provider, _)| provider == "codex");
    env.cwd.as_deref().filter(|_| relevant)
}

/// Assess all copies for this workspace. An approved duplicate cannot mask a changed hook.
pub fn assess(listing: &Value, cwd: &Path) -> Option<Trust> {
    let [entry] = listing.get("data")?.as_array()?.as_slice() else {
        return None;
    };
    if Path::new(entry.get("cwd")?.as_str()?) != cwd || !entry.get("errors")?.as_array()?.is_empty()
    {
        return None;
    }
    let mut prompt = false;
    let mut stop = false;
    for hook in entry.get("hooks")?.as_array()? {
        if hook["pluginId"] != "formation@formation-local" {
            continue;
        }
        let found = match hook["eventName"].as_str()? {
            "userPromptSubmit" => &mut prompt,
            "stop" => &mut stop,
            _ => continue,
        };
        if !hook["enabled"].as_bool()? {
            return Some(Trust::Review);
        }
        match hook["trustStatus"].as_str()? {
            "trusted" | "managed" => *found = true,
            "modified" | "untrusted" => return Some(Trust::Review),
            _ => return None,
        }
    }
    Some(if prompt && stop {
        Trust::Ready
    } else {
        Trust::Unknown
    })
}
