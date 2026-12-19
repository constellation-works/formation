//! Text a person reads in full: cut to a width, or wrapped at word boundaries.

use std::borrow::Cow;
use std::fmt::Write as _;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// `text` as a person's terminal may show it: every control character except a line break or a
/// tab is written as a visible escape (`\r`, else `\u{1b}`), so seat-written text cannot move
/// the cursor, recolour the screen, retitle the window, break a line the terminal does not
/// count, or reorder what follows.
///
/// Escaped: C0 other than newline and tab, DEL, C1, the line and paragraph separators and the
/// bidirectional marks ([`invisible`]). Escape before measuring or wrapping, so a width counts
/// the escape a reader sees. Borrows when there is nothing to escape. Stored records never pass
/// through here.
pub(in crate::output) fn display(text: &str) -> Cow<'_, str> {
    let needs = |character: char| {
        (character.is_control() && !matches!(character, '\n' | '\t')) || invisible(character)
    };
    if !text.chars().any(needs) {
        return Cow::Borrowed(text);
    }
    let mut shown = String::with_capacity(text.len() + 8);
    for character in text.chars() {
        match character {
            '\r' => shown.push_str("\\r"),
            other if needs(other) => {
                let _ = write!(shown, "\\u{{{:x}}}", u32::from(other));
            }
            other => shown.push(other),
        }
    }
    Cow::Owned(shown)
}

/// `text` through [`display`] for a one-line field: a line break and a tab are written as
/// `\n` and `\t` too, so the text cannot start a row of its own.
pub(in crate::output) fn display_line(text: &str) -> Cow<'_, str> {
    if !text.contains(['\n', '\t']) {
        return display(text);
    }
    Cow::Owned(display(text).replace('\t', "\\t").replace('\n', "\\n"))
}

/// A line or paragraph separator, or a mark that changes the direction of the text after it.
pub(in crate::output) fn invisible(character: char) -> bool {
    matches!(
        character,
        '\u{2028}'
            | '\u{2029}'
            | '\u{061c}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}'
    )
}

/// The longest start of `text` that fits `width` display columns.
pub(in crate::output) fn take_width(text: &str, width: usize) -> String {
    let mut used = 0;
    text.chars()
        .take_while(|character| {
            used += UnicodeWidthChar::width(*character).unwrap_or(0);
            used <= width
        })
        .collect()
}

/// `text`, shown through [`display`], as lines no wider than `width`, broken at spaces, one or
/// more per line of `text`.
///
/// A word wider than `width` is broken inside itself. With no width each line of `text` is kept
/// whole. Spaces at a break are dropped.
pub(in crate::output) fn wrap(text: &str, width: Option<usize>) -> Vec<String> {
    let text = display(text);
    let text = text.as_ref();
    let Some(width) = width.map(|width| width.max(1)) else {
        return text.split('\n').map(str::to_owned).collect();
    };
    let mut lines = Vec::new();
    for line in text.split('\n') {
        let start = lines.len();
        let mut current = String::new();
        for word in line.split(' ') {
            let joined = if current.is_empty() {
                word.to_owned()
            } else {
                format!("{current} {word}")
            };
            if UnicodeWidthStr::width(joined.as_str()) <= width {
                current = joined;
                continue;
            }
            if !current.is_empty() {
                lines.push(current.trim_end().to_owned());
            }
            current = break_word(word, width, &mut lines);
        }
        if !current.is_empty() || lines.len() == start {
            lines.push(current.trim_end().to_owned());
        }
    }
    lines
}

/// Push the full-width pieces of `word` onto `lines` and return the piece that is left.
fn break_word(word: &str, width: usize, lines: &mut Vec<String>) -> String {
    let mut rest = word;
    while UnicodeWidthStr::width(rest) > width {
        let mut piece = take_width(rest, width);
        if piece.is_empty() {
            // A character wider than the line still goes somewhere.
            piece = rest.chars().take(1).collect();
        }
        rest = &rest[piece.len()..];
        lines.push(piece);
    }
    rest.to_owned()
}
