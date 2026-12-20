//! Mask credentials in durable duty and mode descriptions before serialization.

use crate::Env;

const MASK: &str = "[REDACTED]";

fn identifier(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '_' | '-')
}

fn credential(word: &str) -> bool {
    [
        "ghp_",
        "gho_",
        "ghs_",
        "ghu_",
        "ghr_",
        "github_pat_",
        "sk-",
        "xoxb-",
        "xoxp-",
        "AKIA",
    ]
    .iter()
    .any(|prefix| {
        word.strip_prefix(prefix)
            .is_some_and(|tail| tail.len() >= 8)
    })
}

/// Only descriptive fields pass through this boundary. Structured IDs retain exact equality.
pub(crate) fn persisted(env: &Env, text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    let mut bearer = false;
    while !rest.is_empty() {
        let offset = text.len() - rest.len();
        let boundary = !text[..offset].ends_with(identifier);
        if boundary
            && let Some(value) = env.redactions.iter().find(|value| {
                rest.strip_prefix(value.as_str())
                    .is_some_and(|tail| !tail.starts_with(identifier))
            })
        {
            output.push_str(MASK);
            rest = &rest[value.len()..];
            bearer = false;
            continue;
        }
        if rest.starts_with("-----BEGIN ")
            && let Some((header, _)) = rest.split_once("-----\n")
            && header.ends_with("PRIVATE KEY")
        {
            let end = format!("-----END {}-----", &header[11..]);
            rest = rest.split_once(&end).map_or("", |(_, tail)| tail);
            output.push_str(MASK);
            continue;
        }
        let length = rest
            .find(|ch: char| !(identifier(ch) || bearer && ".~+/=".contains(ch)))
            .unwrap_or(rest.len());
        if length == 0 {
            let Some(ch) = rest.chars().next() else { break };
            output.push(ch);
            rest = &rest[ch.len_utf8()..];
            bearer &= matches!(ch, ' ' | '\t');
            continue;
        }
        let (word, tail) = rest.split_at(length);
        let mask = bearer || credential(word);
        output.push_str(if mask { MASK } else { word });
        bearer = word.eq_ignore_ascii_case("bearer") && tail.starts_with([' ', '\t']);
        rest = tail;
    }
    output
}
