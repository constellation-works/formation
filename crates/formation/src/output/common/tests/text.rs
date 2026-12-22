use crate::output::common::text::{display, take_width, wrap};

#[test]
fn width_preserves_unicode() {
    assert_eq!(take_width("a界bc", 3), "a界");
    assert_eq!(take_width("界", 1), "");
}

#[test]
fn wrap_breaks_at_spaces() {
    assert_eq!(
        wrap("one two three four", Some(9)),
        ["one two", "three", "four"]
    );
    assert_eq!(wrap("one\n\ntwo", Some(9)), ["one", "", "two"]);
}

#[test]
fn wrap_breaks_a_long_word_inside_itself() {
    assert_eq!(wrap("a界bc\nlast", Some(3)), ["a界", "bc", "las", "t"]);
    assert_eq!(wrap("界界", Some(1)), ["界", "界"]);
}

#[test]
fn wrap_without_a_width_keeps_each_line_whole() {
    let long = "word ".repeat(100);
    assert_eq!(wrap(&format!("{long}\nend"), None), [long.as_str(), "end"]);
}

#[test]
fn display_writes_controls_as_visible_escapes() {
    assert_eq!(
        display("a\u{1b}[31m\u{1b}]0;t\u{7}\rb\u{7f}\u{9b}2J\u{85}"),
        "a\\u{1b}[31m\\u{1b}]0;t\\u{7}\\rb\\u{7f}\\u{9b}2J\\u{85}"
    );
    // Separators a terminal does not count as a line, and marks that reorder later text.
    assert_eq!(
        display("a\u{2028}b\u{2029}c\u{202e}d\u{2066}e\u{200f}f\u{61c}g"),
        "a\\u{2028}b\\u{2029}c\\u{202e}d\\u{2066}e\\u{200f}f\\u{61c}g"
    );
}

#[test]
fn display_keeps_newlines_tabs_and_ordinary_text() {
    let text = "one\ttwo\n\nthree 界 \u{200d}";
    assert!(matches!(display(text), std::borrow::Cow::Borrowed(shown) if shown == text));
}

#[test]
fn wrap_counts_the_escape_a_reader_sees() {
    // `\u{1b}` is six columns, so it needs a line of its own at width 6, ahead of `x`.
    assert_eq!(wrap("\u{1b} x", Some(6)), ["\\u{1b}", "x"]);
    assert_eq!(wrap("\u{1b}x", Some(6)), ["\\u{1b}", "x"]);
    assert_eq!(wrap("a\rb", None), ["a\\rb"]);
}
