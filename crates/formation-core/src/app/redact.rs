//! Apply the shared durability redactor with the secret values captured at composition.

use formation_store::contract::redaction::RedactedText;

use crate::Env;

/// Only descriptive fields pass through this boundary. Structured IDs retain exact equality.
pub(crate) fn persisted(env: &Env, text: &str) -> String {
    RedactedText::new(text, &env.redactions).into_string()
}
