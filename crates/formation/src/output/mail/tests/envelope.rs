use time::{Date, Month};

use crate::output::mail::envelope::{Envelope, text};

fn envelope(body: &str) -> Envelope<'_> {
    Envelope {
        receipt: 72,
        id: "chief-wake",
        sent: Some("2026-11-28T00:52:26Z"),
        sender: "0-chief",
        recipient: "0-advisor",
        watch: None,
        terminal: false,
        state: "stored",
        delivered: None,
        reply_to: None,
        request_id: None,
        body,
    }
}

fn today() -> Result<Date, time::error::ComponentRange> {
    Date::from_calendar_date(2026, Month::November, 28)
}

#[test]
fn header_runs_receipt_time_seats_state_then_id() -> Result<(), time::error::ComponentRange> {
    assert_eq!(
        text([envelope("hi")], today()?, None),
        "#72  00:52  0-chief → 0-advisor  stored  id chief-wake\n  hi\n"
    );
    Ok(())
}

#[test]
fn header_names_delivery_time_reply_watch_and_terminal() -> Result<(), time::error::ComponentRange>
{
    let mut delivered = envelope("");
    delivered.state = "delivered";
    delivered.delivered = Some("2026-11-27T03:30:53Z");
    delivered.reply_to = Some(67);
    assert_eq!(
        text([delivered], today()?, None),
        "#72  00:52  0-chief → 0-advisor  delivered 11-27 03:30  re #67  id chief-wake\n"
    );
    let mut watched = envelope("");
    watched.watch = Some("attention");
    watched.request_id = Some("req-1");
    watched.sent = None;
    assert_eq!(
        text([watched], today()?, None),
        "#72  -  watch attention → 0-advisor  stored  re req-1  id chief-wake\n"
    );
    let mut admiral = envelope("");
    admiral.sender = "admiral";
    admiral.terminal = true;
    assert_eq!(
        text([admiral], today()?, None),
        "#72  00:52  admiral (terminal) → 0-advisor  stored  id chief-wake\n"
    );
    Ok(())
}

#[test]
fn body_wraps_at_words_with_its_indent_on_every_line() -> Result<(), time::error::ComponentRange> {
    let body = "one two three four\n\nfive";
    let wrapped = text([envelope(body)], today()?, Some(13));
    let lines: Vec<&str> = wrapped.lines().skip(1).collect();
    assert_eq!(lines, ["  one two", "  three four", "", "  five"]);
    assert!(wrapped.lines().all(|line| !line.ends_with(' ')));
    Ok(())
}

#[test]
fn body_is_whole_without_a_width_and_envelopes_are_separated()
-> Result<(), time::error::ComponentRange> {
    let long = "word ".repeat(50);
    let long = long.trim_end();
    let both = text([envelope(long), envelope("next\n")], today()?, None);
    let lines: Vec<&str> = both.lines().collect();
    assert_eq!(lines[1], format!("  {long}"));
    assert_eq!(lines[2], "");
    assert!(lines[3].starts_with("#72  "));
    assert_eq!(lines[4], "  next");
    assert_eq!(lines.len(), 5);
    Ok(())
}

#[test]
fn no_envelope_is_no_text() -> Result<(), time::error::ComponentRange> {
    assert_eq!(text(Vec::<Envelope<'_>>::new(), today()?, Some(80)), "");
    Ok(())
}

#[test]
fn body_controls_are_escaped_before_wrapping() -> Result<(), time::error::ComponentRange> {
    // The escape is six columns, so `ab` and it cannot share an eight-column body.
    assert_eq!(
        text([envelope("ab\u{1b}c")], today()?, Some(10)),
        "#72  00:52  0-chief → 0-advisor  stored  id chief-wake\n  ab\\u{1b}\n  c\n"
    );
    Ok(())
}
