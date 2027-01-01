// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The values one device brings to the open of a table that names them (`zext_open_value_t`).
//!
//! A text of a table says `${device:NAME}` where the device's own text stands: anywhere in the value of
//! a config's key, and in a locator the table names a link or a group by, which is written as the key's
//! value writes it. The text is filled as the config is stated again, before anything reads it, so what
//! reads it is what reads any config, and a filled value is judged as one written there. A `$` that
//! begins no such name is a `$`.

use alloc::vec::Vec;
use core::cell::Cell;
use core::ffi::{c_char, CStr};
use core::fmt::{self, Write};
use core::marker::PhantomData;

use wz_session_core::bounded::push_heap_row;
use wz_session_core::locator_grammar::split_once_byte;

use crate::result::{ZResult, Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY};

/// What a name begins with, and the byte that ends it.
const OPEN: &str = "${device:";
const CLOSE: u8 = b'}';

/// The most bytes of a name.
const NAME_MAX: usize = 64;

/// One value a device brings, as C lays it out (`zext/session.h`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct zext_open_value_t {
    /// The name the table's texts call it by, NUL-terminated.
    pub name: *const c_char,
    /// Its bytes, UTF-8 with no NUL among them.
    pub data: *const c_char,
    /// How many.
    pub len: usize,
}

/// A piece of a table's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Piece<'t> {
    /// Text that stands as it is.
    Text(&'t str),
    /// The name of a value of the device.
    Named(&'t str),
}

/// Whether `name` is one a value may bear.
fn is_name(name: &str) -> bool {
    (1..=NAME_MAX).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

/// Where `what` first stands in `text`, byte by byte: a table's texts are short, and the searcher
/// `core` has for a text within a text is larger than what reads them.
#[inline(never)]
pub(super) fn place_of(text: &str, what: &str) -> Option<usize> {
    text.as_bytes()
        .windows(what.len())
        .position(|at| at == what.as_bytes())
}

/// The pieces of `text`, in order: `Err` for a name that no `}` ends or that is none, the last then.
fn pieces(text: &str) -> impl Iterator<Item = Result<Piece<'_>, ()>> + Clone {
    let mut left = text;
    core::iter::from_fn(move || {
        if left.is_empty() {
            return None;
        }
        let Some(after) = left.strip_prefix(OPEN) else {
            let (piece, rest) = left.split_at(place_of(left, OPEN).unwrap_or(left.len()));
            left = rest;
            return Some(Ok(Piece::Text(piece)));
        };
        let named = split_once_byte(after, CLOSE).filter(|(name, _)| is_name(name));
        let Some((name, rest)) = named else {
            left = "";
            return Some(Err(()));
        };
        left = rest;
        Some(Ok(Piece::Named(name)))
    })
}

/// Whether `text` names a value of the device's, or begins to.
#[cfg(feature = "open-table-tool")]
pub(crate) fn names_a_value(text: &str) -> bool {
    place_of(text, OPEN).is_some()
}

/// Whether `text` is one the device fills: it names a value of the device's, and no name in it is
/// none. What reads a config judges the text once it is filled, where the table is opened.
#[cfg(feature = "open-table-tool")]
pub(crate) fn is_the_devices_to_fill(text: &str) -> bool {
    let pieces = pieces(text);
    names_a_value(text) && pieces.clone().all(|piece| piece.is_ok())
}

/// Whether `text` is a value of the device's and nothing beside it.
#[cfg(feature = "open-table-tool")]
pub(crate) fn is_a_value(text: &str) -> bool {
    let mut pieces = pieces(text);
    matches!(pieces.next(), Some(Ok(Piece::Named(_)))) && pieces.next().is_none()
}

/// A text on the heap. A heap with no room is the one thing a write of it fails for.
#[cfg(any(
    test,
    feature = "key-wire-forms",
    feature = "link-settings",
    feature = "session-groups",
    feature = "open-table-tool"
))]
#[derive(Default)]
pub(super) struct HeapText(pub(super) alloc::string::String);

#[cfg(any(
    test,
    feature = "key-wire-forms",
    feature = "link-settings",
    feature = "session-groups",
    feature = "open-table-tool"
))]
impl Write for HeapText {
    fn write_str(&mut self, piece: &str) -> fmt::Result {
        wz_session_core::bounded::push_heap_text(&mut self.0, piece).map_err(|_| fmt::Error)
    }
}

/// Where a text is filled to be judged alone.
struct Nowhere;

impl Write for Nowhere {
    fn write_str(&mut self, _: &str) -> fmt::Result {
        Ok(())
    }
}

/// `Z_ERR_CONFIG_INVALID_VALUE`, and `why` in the log. What it says of a value is its name alone.
#[cold]
#[inline(never)]
fn refused(why: core::fmt::Arguments<'_>) -> ZResult {
    wz_session_core::diag_error!("the open table's device values are refused: {why}");
    Z_ERR_CONFIG_INVALID_VALUE
}

/// One value, and whether a text of the table named it.
struct Value<'v> {
    name: &'v str,
    text: &'v str,
    named: Cell<bool>,
}

/// The values a device brings to one open.
pub(crate) struct Values<'v> {
    rows: Vec<Value<'v>>,
    /// The program's memory, lent for the call.
    lent: PhantomData<&'v [zext_open_value_t]>,
}

impl<'v> Values<'v> {
    /// No value.
    pub(crate) const fn none() -> Self {
        Self {
            rows: Vec::new(),
            lent: PhantomData,
        }
    }

    /// The `count` values `rows` lays out: `Z_ERR_NULL` for a null array of some and for a value with
    /// no name or no data, and `Z_ERR_CONFIG_INVALID_VALUE` for a name that is none or brought twice,
    /// and for a value that is not UTF-8 or holds a NUL.
    ///
    /// # Safety
    /// With a `count` above 0, `rows` is null or points to `count` readable values, each `name` null or
    /// a NUL-terminated string and each `data` null or readable for its `len`, all of them unchanged
    /// for `'v`.
    pub(crate) unsafe fn of(rows: *const zext_open_value_t, count: usize) -> Result<Self, ZResult> {
        let mut values = Self::none();
        if count == 0 {
            return Ok(values);
        }
        if rows.is_null() {
            return Err(Z_ERR_NULL);
        }
        // SAFETY: the caller's.
        for row in unsafe { core::slice::from_raw_parts(rows, count) } {
            if row.name.is_null() || row.data.is_null() {
                return Err(Z_ERR_NULL);
            }
            // SAFETY: the caller's: a NUL-terminated string for `'v`.
            let name: &'v CStr = unsafe { CStr::from_ptr(row.name) };
            let Some(name) = name.to_str().ok().filter(|name| is_name(name)) else {
                return Err(refused(format_args!("a name that is none")));
            };
            // SAFETY: the caller's: `len` readable bytes for `'v`.
            let data: &'v [u8] =
                unsafe { core::slice::from_raw_parts(row.data.cast::<u8>(), row.len) };
            let text = core::str::from_utf8(data)
                .ok()
                .filter(|text| !text.as_bytes().contains(&0));
            let Some(text) = text else {
                return Err(refused(format_args!("{name} is no text")));
            };
            if values.rows.iter().any(|held| held.name == name) {
                return Err(refused(format_args!("{name} is brought twice")));
            }
            let value = Value {
                name,
                text,
                named: Cell::new(false),
            };
            push_heap_row(&mut values.rows, value).map_err(|_| Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
        }
        Ok(values)
    }

    /// The text of the value called `name`, which the table named.
    fn text(&self, name: &str) -> Option<&'v str> {
        let value = self.rows.iter().find(|value| value.name == name)?;
        value.named.set(true);
        Some(value.text)
    }

    /// `text` written to `out` with a value's text where it names one: `Z_ERR_CONFIG_INVALID_VALUE`
    /// for a name that is none and for one the device did not bring, and
    /// `Z_ERR_SYSTEM_OUT_OF_MEMORY` where `out` takes no more.
    // Out of line: a text is filled to be judged, to be kept and into a config's own.
    #[inline(never)]
    pub(crate) fn fill(&self, text: &str, out: &mut dyn Write) -> Result<(), ZResult> {
        for piece in pieces(text) {
            let piece = match piece {
                Ok(Piece::Text(text)) => text,
                Ok(Piece::Named(name)) => match self.text(name) {
                    Some(text) => text,
                    None => return Err(refused(format_args!("{name} is not brought"))),
                },
                Err(()) => return Err(refused(format_args!("a text of it names none"))),
            };
            out.write_str(piece)
                .map_err(|fmt::Error| Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
        }
        Ok(())
    }

    /// Whether `text` is one these values fill, as [`Self::fill`] answers.
    pub(crate) fn judge(&self, text: &str) -> Result<(), ZResult> {
        self.fill(text, &mut Nowhere)
    }

    /// `text` with the device's values in their places, itself where it names none: a locator a
    /// table names a link or a group by.
    #[cfg(any(
        test,
        feature = "key-wire-forms",
        feature = "link-settings",
        feature = "session-groups"
    ))]
    #[inline(never)]
    pub(crate) fn filled<'t>(&self, text: &'t str) -> Result<alloc::borrow::Cow<'t, str>, ZResult> {
        use alloc::borrow::Cow;
        if place_of(text, OPEN).is_none() {
            return Ok(Cow::Borrowed(text));
        }
        let mut made = HeapText::default();
        self.fill(text, &mut made)?;
        Ok(Cow::Owned(made.0))
    }

    /// Every value brought was named by the table: `Z_ERR_CONFIG_INVALID_VALUE` for one that was not,
    /// a name one of the two misspells.
    pub(crate) fn all_named(&self) -> Result<(), ZResult> {
        match self.rows.iter().find(|value| !value.named.get()) {
            Some(value) => {
                let name = value.name;
                Err(refused(format_args!("the table names no {name}")))
            }
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::borrow::Cow;
    use alloc::string::ToString;

    /// The values `rows` lays out, each a name and its text.
    fn brought<'v>(rows: &'v [zext_open_value_t]) -> Result<Values<'v>, ZResult> {
        // SAFETY: the rows are of [`row`], whose texts are static.
        unsafe { Values::of(rows.as_ptr(), rows.len()) }
    }

    fn row(name: &'static CStr, text: &'static str) -> zext_open_value_t {
        zext_open_value_t {
            name: name.as_ptr(),
            data: text.as_ptr().cast(),
            len: text.len(),
        }
    }

    /// A text's values stand where it names them, at either end, beside one another and twice, and
    /// what begins no name stands as it is. Turned red by a name read past its `}` and by a text after
    /// the last name left out.
    #[test]
    fn a_text_is_filled_where_it_names_a_value() {
        let rows = [row(c"host", "192.0.2.7"), row(c"port-1", "7447")];
        let values = brought(&rows).expect("two values");
        for (text, filled) in [
            ("tcp/${device:host}:${device:port-1}", "tcp/192.0.2.7:7447"),
            ("${device:host}${device:host}", "192.0.2.7192.0.2.7"),
            ("$${device:port-1}}", "$7447}"),
            ("${host} $ ${", "${host} $ ${"),
            ("", ""),
        ] {
            assert_eq!(values.filled(text).expect(text), filled);
        }
        assert!(matches!(values.filled("plain"), Ok(Cow::Borrowed("plain"))));
        assert_eq!(values.all_named(), Ok(()));
    }

    /// A name no value was brought for, a name that is none, and a value no text named are refused.
    /// Turned red by a name passed over as text.
    #[test]
    fn a_name_with_no_value_and_a_value_with_no_name_are_refused() {
        let rows = [row(c"host", "192.0.2.7")];
        let values = brought(&rows).expect("one value");
        assert_eq!(values.all_named(), Err(Z_ERR_CONFIG_INVALID_VALUE));
        let long = alloc::format!("${{device:{}}}", "a".repeat(NAME_MAX + 1));
        for text in [
            "${device:port}",
            "${device:}",
            "${device:host",
            "${device:a b}",
            long.as_str(),
        ] {
            assert_eq!(
                values.filled(text).map(|filled| filled.to_string()),
                Err(Z_ERR_CONFIG_INVALID_VALUE),
                "{text}"
            );
        }
    }

    /// The array a program hands is refused for a pointer it left null, a name that is none or stands
    /// twice, and a value that is no text of a config. Turned red by any of the checks taken away.
    #[test]
    fn a_value_that_is_none_is_refused_before_a_text_is_filled() {
        let none = |rows: &[zext_open_value_t]| brought(rows).map(|_| ()).expect_err("refused");
        let mut unnamed = row(c"a", "b");
        unnamed.name = core::ptr::null();
        let mut empty = row(c"a", "b");
        empty.data = core::ptr::null();
        assert_eq!(none(&[unnamed]), Z_ERR_NULL);
        assert_eq!(none(&[empty]), Z_ERR_NULL);
        for rows in [
            [row(c"a", "b"), row(c"a", "c")],
            [row(c"a", "b"), row(c"", "c")],
            [row(c"a", "b"), row(c"c", "d\0")],
        ] {
            assert_eq!(none(&rows), Z_ERR_CONFIG_INVALID_VALUE);
        }
        // SAFETY: a null array is refused before it is read.
        let null = unsafe { Values::of(core::ptr::null(), 1) };
        assert_eq!(null.map(|_| ()), Err(Z_ERR_NULL));
    }
}
