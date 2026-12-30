//! Merge Formation's hook groups into a provider's hook document (`{"hooks": {event: [group]}}`),
//! keeping every other key, event and group as it is.

use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Hook groups by event.
pub(super) type Groups = BTreeMap<String, Vec<Value>>;

/// The merged document and what `init` owns in it now.
#[derive(Debug, PartialEq)]
pub(super) struct Merged {
    /// The document to write.
    pub(super) document: Value,
    /// The groups to record as owned, by event.
    pub(super) owned: Groups,
    /// Events left alone because the user edited or removed Formation's groups there.
    pub(super) preserved: Vec<String>,
}

/// Read the `hooks` object of an embedded plugin hook file.
pub(super) fn embedded(text: &str) -> Option<Groups> {
    let document: Value = serde_json::from_str(text).ok()?;
    let hooks = document.get("hooks")?.as_object()?;
    hooks
        .iter()
        .map(|(event, groups)| Some((event.clone(), groups.as_array()?.clone())))
        .collect()
}

/// Merge `wanted` into `document`, replacing the groups `init` added before (`previous`).
///
/// For each event: when every previous group is still present, they are replaced in place by
/// the wanted ones; when the wanted groups are all present already, nothing changes; when the
/// user removed or edited a previous group, the event is preserved. Groups of an event the
/// payload no longer ships are removed when still present as written.
///
/// # Errors
/// The reason the document cannot be merged: it or its `hooks` is not an object, or an event
/// is not an array.
pub(super) fn merge(
    mut document: Value,
    wanted: &Groups,
    previous: &Groups,
) -> Result<Merged, &'static str> {
    let root = document
        .as_object_mut()
        .ok_or("the hook configuration is not a JSON object")?;
    if wanted.is_empty() && !root.contains_key("hooks") {
        return Ok(Merged {
            document,
            owned: Groups::new(),
            preserved: previous.keys().cloned().collect(),
        });
    }
    let hooks = root
        .entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or("its \"hooks\" value is not an object")?;
    let mut owned = Groups::new();
    let mut preserved = Vec::new();
    for (event, groups) in wanted {
        let before = previous.get(event).map_or(&[][..], Vec::as_slice);
        let list = hooks
            .entry(event.clone())
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()
            .ok_or("a hook event is not an array")?;
        if groups.iter().all(|group| list.contains(group))
            && before.iter().all(|group| groups.contains(group))
        {
            if !before.is_empty() {
                owned.insert(event.clone(), before.to_vec());
            }
            continue;
        }
        if !before.iter().all(|group| list.contains(group)) {
            preserved.push(event.clone());
            owned.insert(event.clone(), before.to_vec());
            continue;
        }
        let at = before
            .iter()
            .filter_map(|group| list.iter().position(|item| item == group))
            .min()
            .unwrap_or(list.len());
        list.retain(|item| !before.contains(item));
        let at = at.min(list.len());
        let inserted: Vec<_> = groups
            .iter()
            .filter(|group| !list.contains(group))
            .cloned()
            .collect();
        for (offset, group) in inserted.iter().cloned().enumerate() {
            list.insert(at + offset, group);
        }
        if !inserted.is_empty() {
            owned.insert(event.clone(), inserted);
        }
    }
    for (event, before) in previous {
        if wanted.contains_key(event) {
            continue;
        }
        let Some(list) = hooks.get_mut(event).and_then(Value::as_array_mut) else {
            preserved.push(event.clone());
            continue;
        };
        // Each receipt entry accounts for one occurrence, even if a user added a copy.
        let original = list.len();
        for group in before {
            if let Some(index) = list.iter().position(|item| item == group) {
                list.remove(index);
            } else if !preserved.contains(event) {
                preserved.push(event.clone());
            }
        }
        if list.is_empty() && original > 0 {
            hooks.remove(event);
        }
    }
    Ok(Merged {
        document,
        owned,
        preserved,
    })
}
