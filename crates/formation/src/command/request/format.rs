//! The output form a request verb asks the output layer for.

/// How a verb prints its result.
#[derive(Clone, Copy)]
pub(super) enum Format {
    /// One JSON document, chosen by `--json`.
    Json,
    /// The text form the output layer picks for a terminal or a pipe.
    Text,
}
