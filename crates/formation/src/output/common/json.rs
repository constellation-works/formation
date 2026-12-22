//! Shared JSON stdout serialization for Formation commands.

use serde::Serialize;
use serde_json::Value;
use serde_json::ser::{Formatter, Serializer};
use std::io::{self, Write};
use std::process::ExitCode;

use super::stdout_result;
use super::text::invisible;

/// The compact formatter, but for string text.
struct Escaping;

impl Formatter for Escaping {
    fn write_string_fragment<W: ?Sized + Write>(
        &mut self,
        writer: &mut W,
        fragment: &str,
    ) -> io::Result<()> {
        write_escaped(writer, fragment)
    }
}

/// `text`, part of a JSON document, with DEL, C1 and the characters [`invisible`] names written
/// as `\u` escapes. Valid JSON holds them only inside strings, so the document stays valid.
fn write_escaped<W: ?Sized + Write>(writer: &mut W, text: &str) -> io::Result<()> {
    let mut start = 0;
    for (index, character) in text.char_indices() {
        if character == '\u{7f}'
            || ('\u{80}'..='\u{9f}').contains(&character)
            || invisible(character)
        {
            writer.write_all(&text.as_bytes()[start..index])?;
            write!(writer, "\\u{:04x}", u32::from(character))?;
            start = index + character.len_utf8();
        }
    }
    writer.write_all(&text.as_bytes()[start..])
}

pub(crate) fn write_json(value: &Value) -> ExitCode {
    let mut out = io::stdout().lock();
    stdout_result(to_writer(&mut out, value).and_then(|()| writeln!(out)))
}

/// `value` as compact JSON, with DEL, C1 and the characters [`invisible`] names written as
/// `\u` escapes. The decoded value is unchanged; a terminal shown the raw JSON cannot act on
/// them. JSON already escapes the C0 controls.
pub(crate) fn to_writer<W: Write, T: Serialize + ?Sized>(writer: W, value: &T) -> io::Result<()> {
    let mut serializer = Serializer::with_formatter(writer, Escaping);
    value.serialize(&mut serializer).map_err(io::Error::from)
}

/// `value` as indented JSON for a person to read, escaped as in [`to_writer`].
pub(in crate::output) fn to_writer_pretty<W: Write, T: Serialize + ?Sized>(
    writer: &mut W,
    value: &T,
) -> io::Result<()> {
    write_escaped(writer, &serde_json::to_string_pretty(value)?)
}
