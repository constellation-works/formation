//! Text a person reads in full: cut to a width, or wrapped at word boundaries.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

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

/// `text` as lines no wider than `width`, broken at spaces, one or more per line of `text`.
///
/// A word wider than `width` is broken inside itself. With no width each line of `text` is kept
/// whole. Spaces at a break are dropped.
pub(in crate::output) fn wrap(text: &str, width: Option<usize>) -> Vec<String> {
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
