// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The keys a link's peer named by an id alone in the Pushes read last, each with the one subscriber's
//! row it reached (`docs/design/one-message-paths.md`, R1): what lets an engine's read that takes no
//! lock of the session hand the Pushes of a peer whose keys take turns, where each would else have its
//! key read again with the session held.
//!
//! What a name stands on is its holder's to ask: the peer's naming, and that the rows did not move, all
//! of them standing on the same one.

use crate::wire_id::ExprId;

/// How many names are kept. An id has one place, by its low bits, and a peer gives its keys ids that
/// follow each other, so as many keys as this take turns with no name put out.
const NAMES: usize = 16;

/// The bytes the names' texts share: as many as a place of one byte tells apart. The longest text a
/// kept Push has room for fits twice at least; of more keys so long that take turns, each is read with
/// the session held as one never kept is.
const TEXT_BYTES: usize = 1 << u8::BITS;

/// A key by its id: the place of its row in the list the rows are told to, and where its text lies.
#[derive(Clone, Copy)]
struct Name {
    /// `0`, which names no key, where the place holds none.
    id: ExprId,
    row: u8,
    at: u8,
    len: u8,
}

impl Name {
    const NONE: Self = Self {
        id: 0,
        row: 0,
        at: 0,
        len: 0,
    };

    /// The bytes its text lies in.
    #[inline(always)]
    fn span(&self) -> core::ops::Range<usize> {
        let at = usize::from(self.at);
        at..at.wrapping_add(usize::from(self.len))
    }
}

/// The names a link's read keeps.
pub struct KeptNames {
    names: [Name; NAMES],
    /// The texts, written in turn from the start to the end and over again.
    text: [u8; TEXT_BYTES],
    /// Where the next text is written.
    next: u8,
    /// Whether any is kept: what a record that is no Push asks before it forgets them.
    any: bool,
}

impl Default for KeptNames {
    fn default() -> Self {
        Self::new()
    }
}

impl KeptNames {
    /// None kept.
    #[inline(always)]
    pub const fn new() -> Self {
        Self {
            names: [Name::NONE; NAMES],
            text: [0; TEXT_BYTES],
            next: 0,
            any: false,
        }
    }

    /// Forget every name.
    #[inline]
    pub fn forget(&mut self) {
        if self.any {
            // Asked behind each record that is no Push, of names a Push alone keeps.
            core::hint::cold_path();
            self.any = false;
            self.names = [Name::NONE; NAMES];
        }
    }

    /// The key `id` names and the place of its row, where that is kept.
    #[inline(always)]
    pub fn of(&self, id: ExprId) -> Option<(&str, usize)> {
        let name = self.names.get(usize::from(id) % NAMES)?;
        if id == 0 || name.id != id {
            return None;
        }
        let text = self.text.get(name.span())?;
        // SAFETY: the bytes of one `str`, as [`Self::keep`] wrote them: a text written over any of
        // them since put this name out.
        let text = unsafe { core::str::from_utf8_unchecked(text) };
        Some((text, usize::from(name.row)))
    }

    /// Keep that `id` names `key`, heard by the row alone whose place `row` answers, in the place of the
    /// name whose id has the same low bits and of those whose text lies where this one's is written.
    /// Nothing is kept of a key or a place more than a byte tells.
    pub fn keep(&mut self, id: ExprId, key: &str, row: impl FnOnce() -> Option<usize>) {
        let Ok(len) = u8::try_from(key.len()) else {
            return;
        };
        if id == 0 || len == 0 {
            return;
        }
        let Some(row) = row().and_then(|row| u8::try_from(row).ok()) else {
            return;
        };
        let held = usize::from(len);
        let next = usize::from(self.next);
        let at = if held <= TEXT_BYTES.saturating_sub(next) {
            next
        } else {
            0
        };
        let end = at.wrapping_add(held);
        let Some(room) = self.text.get_mut(at..end) else {
            return;
        };
        for name in &mut self.names {
            let span = name.span();
            if span.start < end && at < span.end {
                *name = Name::NONE;
            }
        }
        room.copy_from_slice(key.as_bytes());
        // The room's end is its start again.
        self.next = end as u8;
        if let Some(name) = self.names.get_mut(usize::from(id) % NAMES) {
            *name = Name {
                id,
                row,
                at: at as u8,
                len,
            };
            self.any = true;
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::format;
    use std::string::String;

    /// Each name kept is read back with its own text and row, as many as there are places, and one of an
    /// id that shares a place puts out the one there alone. Red on an id read as the one that shares its
    /// place, on a place shared by two ids that follow each other, and on a name of no id.
    #[test]
    fn a_name_is_read_back_until_one_takes_its_place() {
        let mut names = KeptNames::new();
        assert_eq!(names.of(0), None);
        let key = |id: u16| format!("key/{id}");
        let ids = 5..5 + NAMES as u16;
        for id in ids.clone() {
            names.keep(id, &key(id), || Some(usize::from(id) + 1));
        }
        for id in ids.clone() {
            assert_eq!(names.of(id), Some((&*key(id), usize::from(id) + 1)));
        }
        let one_more = ids.end;
        assert_eq!(names.of(one_more), None);
        names.keep(one_more, "more", || Some(0));
        assert_eq!(names.of(one_more), Some(("more", 0)));
        assert_eq!(names.of(ids.start), None, "its place was taken");
        for id in ids.skip(1) {
            assert_eq!(names.of(id), Some((&*key(id), usize::from(id) + 1)));
        }
        names.keep(0, "none", || Some(1));
        assert_eq!(names.of(0), None);
        names.forget();
        assert_eq!(names.of(one_more), None);
    }

    /// Texts longer than the room has left are written from its start again, and put out the names whose
    /// text they are written over and no other. Red on a name read off another's text, and on a text
    /// written past the room's end.
    #[test]
    fn a_text_written_over_puts_its_name_out() {
        let mut names = KeptNames::new();
        let key = |id: u16| String::from(char::from(b'a' + id as u8)).repeat(80);
        // Three fill 240 of the 256 bytes, and the fourth is written over the first alone.
        for id in 1..=4 {
            names.keep(id, &key(id), || Some(7));
        }
        assert_eq!(names.of(1), None);
        for id in 2..=4 {
            assert_eq!(names.of(id), Some((&*key(id), 7)));
        }
        // One that ends where the room does is followed by one at its start.
        let mut names = KeptNames::new();
        let half = "h".repeat(TEXT_BYTES / 2);
        for id in 1..=3 {
            names.keep(id, &half, || Some(1));
        }
        assert_eq!(names.of(1), None);
        assert_eq!(names.of(2), Some((&*half, 1)));
        assert_eq!(names.of(3), Some((&*half, 1)));
    }

    /// A key and a place a byte does not tell are not kept, nor a key of no text, and leave the names kept
    /// as they were. Red on a length or a place cut to a byte.
    #[test]
    fn what_a_byte_does_not_tell_is_not_kept() {
        let mut names = KeptNames::new();
        names.keep(1, "one", || Some(255));
        names.keep(2, "two", || Some(256));
        names.keep(3, &"l".repeat(TEXT_BYTES), || Some(1));
        names.keep(4, "", || Some(1));
        names.keep(5, "five", || None);
        assert_eq!(names.of(1), Some(("one", 255)));
        for id in 2..=5 {
            assert_eq!(names.of(id), None);
        }
    }
}
