use crate::output::common::text::{take_width, wrap};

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
