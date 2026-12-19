//! One envelope as a person reads it in full: a header line, then its body wrapped under it.
//!
//! `mail inbox`, `mail show` and `mail log --full` print the same form, so a body is always read
//! under the line that names it. A table cannot hold a multi-line body, which is why none of them
//! uses one.

use formation_core::app::mail::{LogMessage, Message};
use time::Date;

use crate::output::common::text::wrap;
use crate::output::common::time::short_time;

/// The columns a body is indented by.
pub(super) const INDENT: &str = "  ";

/// What a header line and body say about one envelope.
pub(super) struct Envelope<'a> {
    pub(super) receipt: i64,
    pub(super) id: &'a str,
    pub(super) sent: Option<&'a str>,
    pub(super) sender: &'a str,
    pub(super) recipient: &'a str,
    /// The watch that produced the envelope, which then stands as its sender.
    pub(super) watch: Option<&'a str>,
    /// Whether the admiral sent it from a terminal.
    pub(super) terminal: bool,
    pub(super) state: &'static str,
    pub(super) delivered: Option<&'a str>,
    pub(super) reply_to: Option<i64>,
    pub(super) request_id: Option<&'a str>,
    pub(super) body: &'a str,
}

impl<'a> Envelope<'a> {
    /// An inbox envelope, which names no recipient and no state of its own: it is addressed to
    /// `seat` and is `delivered` once a hook has handed it over.
    pub(super) fn inbox(message: &'a Message, seat: &'a str) -> Self {
        Self {
            receipt: message.receipt,
            id: &message.id,
            sent: message.sent.as_deref(),
            sender: &message.sender,
            recipient: seat,
            watch: message.watch_name.as_deref(),
            terminal: message.terminal,
            state: if message.delivered.is_some() {
                "delivered"
            } else {
                "stored"
            },
            delivered: message.delivered.as_deref(),
            reply_to: message.reply_to,
            request_id: message.request_id.as_deref(),
            body: &message.body,
        }
    }

    /// `#72  00:52  0-chief → 0-advisor  delivered 03:30  re #67  id chief-wake`: the order of a
    /// `mail log` row, with the reply and then the id last.
    fn header(&self, today: Date) -> String {
        let sender = match self.watch {
            Some(name) => format!("watch {name}"),
            None if self.terminal => format!("{} (terminal)", self.sender),
            None => self.sender.to_owned(),
        };
        let state = match (self.state, short_time(self.delivered, today)) {
            ("delivered", Some(at)) => format!("delivered {at}"),
            (state, _) => state.to_owned(),
        };
        let mut parts = vec![
            format!("#{}", self.receipt),
            short_time(self.sent, today).unwrap_or_else(|| "-".to_owned()),
            format!("{sender} → {}", self.recipient),
            state,
        ];
        match (self.reply_to, self.request_id) {
            (Some(receipt), _) => parts.push(format!("re #{receipt}")),
            (None, Some(request)) => parts.push(format!("re {request}")),
            (None, None) => {}
        }
        parts.push(format!("id {}", self.id));
        parts.join("  ")
    }
}

impl<'a> From<&'a LogMessage> for Envelope<'a> {
    fn from(message: &'a LogMessage) -> Self {
        Self {
            receipt: message.receipt,
            id: &message.id,
            sent: message.sent.as_deref(),
            sender: &message.sender,
            recipient: &message.recipient,
            watch: message.watch_name.as_deref(),
            terminal: message.terminal,
            state: message.state.as_str(),
            delivered: message.delivered.as_deref(),
            reply_to: message.reply_to,
            request_id: message.request_id.as_deref(),
            body: &message.body,
        }
    }
}

/// Each envelope as its header line and body, a blank line between envelopes, or nothing when
/// there is none.
///
/// A body is wrapped at word boundaries to `width`, less its indent, and printed whole when no
/// width is known. A blank line of a body carries no indent, so no line ends in a space.
pub(super) fn text<'a>(
    envelopes: impl IntoIterator<Item = Envelope<'a>>,
    today: Date,
    width: Option<usize>,
) -> String {
    let body_width = width.map(|width| width.saturating_sub(INDENT.len()));
    let mut text = String::new();
    for (index, envelope) in envelopes.into_iter().enumerate() {
        if index > 0 {
            text.push('\n');
        }
        text.push_str(&envelope.header(today));
        text.push('\n');
        let body = envelope.body.trim_end_matches('\n');
        if body.is_empty() {
            continue;
        }
        for line in wrap(body, body_width) {
            if !line.is_empty() {
                text.push_str(INDENT);
                text.push_str(&line);
            }
            text.push('\n');
        }
    }
    text
}
