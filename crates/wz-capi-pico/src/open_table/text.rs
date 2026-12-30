// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A table told as text for a person: what it states, and what it leaves for the library that opens it
//! to say.
//!
//! The text goes by the one list of the parts, as the reader and the writer do, so a part they gain is
//! told with no word of it here. What this library does not know it tells by its number and its length
//! and refuses nothing for: the text is read of a table another library wrote.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::{self, Write};

use super::frame::{
    own_digest, Cell, Field, Kind, Part, Row, Rows, Stated, Table, ASKS_TRANSPORT, ASKS_VALUES,
    BOUND, NO_TABLE,
};
use super::write::{secret_of, Secret};
use crate::config_policy::PolicyStatements;
use crate::result::{ZResult, Z_ERR_SYSTEM_OUT_OF_MEMORY};
use wz_session_core::bounded::{heap_rows, push_heap_text};
use wz_session_core::endpoint::ShownEndpoint;

/// The text being written. A heap with no room is the one thing a write of it fails for.
struct Text(String);

impl Write for Text {
    fn write_str(&mut self, piece: &str) -> fmt::Result {
        push_heap_text(&mut self.0, piece).map_err(|_| fmt::Error)
    }
}

/// Writes into the text what is quoted there, each character as a quotation holds it, so that none
/// ends a line or the quotation.
struct Escaped<'a>(&'a mut Text);

impl Write for Escaped<'_> {
    fn write_str(&mut self, piece: &str) -> fmt::Result {
        write!(self.0, "{}", piece.escape_debug())
    }
}

/// The most bytes of a field shown byte by byte: a zid, an address or a row of one peer's slot.
const SHOWN_BYTES: usize = 32;

/// The text of the table `bytes` are, which may lie at any address: `Z_EINVAL` for bytes that are no
/// table and `ZEXT_ERR_UNSUPPORTED` for one of a later layout, as the reader refuses them.
pub(crate) fn text_of(bytes: &[u8]) -> Result<String, ZResult> {
    // A table is read where it lies, at a multiple of 4.
    let (words, left) = bytes.as_chunks::<4>();
    if !left.is_empty() {
        return Err(NO_TABLE);
    }
    let mut lain: Vec<u32> = heap_rows(words.len()).map_err(|_| Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
    lain.extend(words.iter().map(|word| u32::from_ne_bytes(*word)));
    // SAFETY: words are bytes, borrowed as long.
    let bytes = unsafe {
        core::slice::from_raw_parts(lain.as_ptr().cast::<u8>(), core::mem::size_of_val(&*lain))
    };
    let table = Table::of(bytes)?;
    // Whole before any of it is told, so what a write fails for is the heap alone.
    for part in table.parts() {
        if let Stated::Rows(_, rows) = part? {
            whole(rows)?;
        }
    }
    let mut out = Text(String::new());
    tell(&table, bytes.len(), &mut out).map_err(|_| Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
    Ok(out.0)
}

/// Every row of `rows`, and of the rows within them, is one.
fn whole(mut rows: Rows<'_>) -> Result<(), ZResult> {
    while let Some(row) = rows.next_told() {
        for (_, cell) in row?.0.told() {
            if let Cell::Rows(within) = cell {
                whole(within)?;
            }
        }
    }
    Ok(())
}

/// `table`, of `len` bytes, told in lines.
fn tell(table: &Table<'_>, len: usize, out: &mut Text) -> fmt::Result {
    let revision = table.revision;
    write!(
        out,
        "open table: revision {revision}, {len} bytes, made by sha256:"
    )?;
    hex(table.digest, out)?;
    out.write_str(if *table.digest == own_digest() {
        ", this library's build\n"
    } else {
        ", another build\n"
    })?;
    for (flag, says) in [
        (BOUND, "opened by the build that made it alone\n"),
        (ASKS_TRANSPORT, "asks for a transport of the program's\n"),
        (ASKS_VALUES, "asks for values of the device's\n"),
    ] {
        if table.flags & flag != 0 {
            out.write_str(says)?;
        }
    }
    // What the table's own profile, policies and limits come to in this library, which is what the ones
    // it leaves unsaid take their values from.
    let mut statements = PolicyStatements::default();
    let mut names_a_profile = false;
    for part in table.parts().filter_map(Result::ok) {
        let (part, mut rows) = match part {
            Stated::Rows(part, rows) => (part, rows),
            Stated::Unknown {
                number,
                len,
                refused,
            } => {
                let then = if refused {
                    "which refuses the table"
                } else {
                    "which passes it over"
                };
                writeln!(
                    out,
                    "states the part numbered {number}, {len} bytes, unknown to this library, {then}"
                )?;
                continue;
            }
        };
        while let Some(Ok((row, past))) = rows.next_told() {
            names_a_profile |= part == Part::Profile;
            write!(out, "states {}: ", part.says())?;
            tell_row(&row, Some(part), out)?;
            if past != 0 {
                write!(
                    out,
                    ", and {past} bytes unknown to this library, which refuses the table"
                )?;
            }
            if matches!(part, Part::Profile | Part::Policies | Part::Limits)
                && statements.state_row(part, &row).is_err()
            {
                out.write_str(", not in this library, which refuses the table")?;
            }
            out.write_str("\n")?;
        }
    }
    if !names_a_profile {
        out.write_str("leaves the profile unsaid: none here\n")?;
    }
    statements.each_value(|part, id, value| {
        if says(table, part, id) {
            return Ok(());
        }
        writeln!(
            out,
            "leaves {} unsaid: id = \"{id}\", {value} here",
            part.says()
        )
    })
}

/// Whether a row of `part` names `id`, whatever a later library wrote after the name.
fn says(table: &Table<'_>, part: Part, id: &str) -> bool {
    let of_part = |stated| match stated {
        Ok(Stated::Rows(held, rows)) if held == part => Some(rows),
        _ => None,
    };
    table.parts().filter_map(of_part).any(|mut rows| {
        core::iter::from_fn(|| rows.next_told()?.ok()).any(|(row, _)| row.text(0) == id)
    })
}

/// The fields of `row`, one of `part`'s or, for none, one within a row.
fn tell_row(row: &Row<'_>, part: Option<Part>, out: &mut Text) -> fmt::Result {
    let key = (part == Some(Part::Keys)).then(|| row.word(0));
    for (at, (field, cell)) in row.told().enumerate() {
        if at != 0 {
            out.write_str(", ")?;
        }
        write!(out, "{} = ", field.name)?;
        tell_cell(field, cell, key, out)?;
    }
    Ok(())
}

/// What `field` holds, `key` the key whose value it is a part of.
fn tell_cell(field: &Field, cell: Cell<'_>, key: Option<u32>, out: &mut Text) -> fmt::Result {
    match cell {
        Cell::Unsaid => out.write_str("unsaid"),
        Cell::Text(text) if matches!(field.kind, Kind::Filled) => {
            // A key past a config's is refused by the reader and may be anything's: hidden whole.
            let secret = match key.map(u8::try_from) {
                Some(Err(_)) => Secret::Whole,
                Some(Ok(key)) => secret_of(Some(key), text),
                None => secret_of(None, text),
            };
            match secret {
                Secret::None => write!(out, "{text:?}"),
                Secret::Within => {
                    out.write_str("\"")?;
                    write!(Escaped(out), "{}", ShownEndpoint(text))?;
                    out.write_str("\"")
                }
                Secret::Whole => write!(out, "<{} bytes>", text.len()),
            }
        }
        Cell::Text(text) => write!(out, "{text:?}"),
        // The number of a key, as zenoh-pico's config.h writes it.
        Cell::Word(word) if key == Some(word) && field.name == "key" => write!(out, "{word:#04x}"),
        Cell::Word(word) => write!(out, "{word}"),
        Cell::Long(long) => write!(out, "{long}"),
        Cell::Raw(raw) if raw.len() <= SHOWN_BYTES => hex(raw, out),
        Cell::Raw(raw) => write!(out, "<{} bytes>", raw.len()),
        Cell::Rows(mut rows) => {
            out.write_str("[")?;
            let mut before = "";
            while let Some(Ok((row, _))) = rows.next_told() {
                write!(out, "{before}{{ ")?;
                tell_row(&row, None, out)?;
                out.write_str(" }")?;
                before = ", ";
            }
            out.write_str("]")
        }
    }
}

/// `bytes` in hexadecimal digits.
fn hex(bytes: &[u8], out: &mut Text) -> fmt::Result {
    bytes.iter().try_for_each(|byte| write!(out, "{byte:02x}"))
}
