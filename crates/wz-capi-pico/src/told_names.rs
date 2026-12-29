// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The names of a setting the library was handed and does not read, told to its log: as many lines
//! as they take, each whole in a message of it.

use wz_session_core::caps::LOG_MESSAGE_BYTES;

/// The bytes a line is made in: those of a message, and those of the name that did not fit in it.
const ROOM: usize = LOG_MESSAGE_BYTES * 2;

/// What stands between two names of a line.
const APART: &str = ", ";

/// Writes the name at a place of a table of names, a piece at a time ([`Told::push`]).
pub(crate) type NameAt = fn(usize, &mut Told<'_>);

/// The line being told: what its names are, and the names. [`tell_names`] makes it.
pub(crate) struct Told<'b> {
    before: &'b str,
    /// Where a line goes once no other name fits in it.
    log: fn(&str),
    line: &'b mut [u8; ROOM],
    len: usize,
    /// Where the last whole name ends.
    whole: usize,
}

impl<'b> Told<'b> {
    /// The line of no name yet, made in `line`, whose names are what `before` says.
    fn new(before: &'b str, log: fn(&str), line: &'b mut [u8; ROOM]) -> Self {
        let mut told = Self {
            before,
            log,
            line,
            len: 0,
            whole: 0,
        };
        told.push(before);
        told.whole = told.len;
        told
    }

    /// Add `text` to the name being written. A name longer than the line's room loses the piece
    /// that passes it, as the log cuts a message too long for it.
    pub(crate) fn push(&mut self, text: &str) {
        let end = self.len.saturating_add(text.len());
        if let Some(room) = self.line.get_mut(self.len..end) {
            room.copy_from_slice(text.as_bytes());
            self.len = end;
        }
    }

    /// The name written since the last is whole: it stays in the line where the message holds it,
    /// or the line is told without it and it begins the next.
    #[inline(never)]
    pub(crate) fn end_name(&mut self) {
        let first = self.before.len();
        if self.len > LOG_MESSAGE_BYTES && self.whole > first {
            self.tell_whole();
            let from = self.whole.saturating_add(APART.len());
            let moved = self.len.saturating_sub(from);
            self.line
                .copy_within(from..from.saturating_add(moved), first);
            self.len = first.saturating_add(moved);
        }
        self.whole = self.len;
        self.push(APART);
    }

    /// Tell the names that are whole, where the line has one.
    pub(crate) fn finish(&self) {
        if self.whole > self.before.len() {
            self.tell_whole();
        }
    }

    fn tell_whole(&self) {
        (self.log)(self.text());
    }

    /// The line up to its last whole name.
    fn text(&self) -> &str {
        // Whole texts alone are written into it.
        let whole = self.line.get(..self.whole).unwrap_or_default();
        core::str::from_utf8(whole).unwrap_or_default()
    }
}

/// Tell the log, as a warning, that the names `names` writes, each ended ([`Told::end_name`]), are
/// what `before` says, in as many lines as they take. A caller asks first whether there is one: the
/// line is made on the stack of this call.
pub(crate) fn tell_names(before: &str, names: &mut dyn FnMut(&mut Told<'_>)) {
    tell_to(before, |line| wz_session_core::diag_warn!("{line}"), names);
}

// The one frame that holds a line, and only an open that has something to tell comes here.
#[cold]
#[inline(never)]
fn tell_to(before: &str, log: fn(&str), names: &mut dyn FnMut(&mut Told<'_>)) {
    let mut line = [0; ROOM];
    let mut told = Told::new(before, log, &mut line);
    names(&mut told);
    told.finish();
}

/// [`tell_names`] of those `name` writes of `places`, a bit a place: nothing where there are none.
pub(crate) fn tell(before: &str, places: u128, name: NameAt) {
    if places != 0 {
        tell_names(before, &mut |told| write_places(places, name, told));
    }
}

/// Write the name `name` writes of each of `places`.
fn write_places(places: u128, name: NameAt, told: &mut Told<'_>) {
    let mut left = places;
    while left != 0 {
        name(left.trailing_zeros() as usize, told);
        told.end_name();
        left &= left.wrapping_sub(1);
    }
}

/// The name `name` writes of `place`.
#[cfg(all(test, feature = "config-document"))]
pub(crate) fn name_of(place: usize, name: NameAt) -> String {
    let mut line = [0; ROOM];
    let mut told = Told::new("", |_| (), &mut line);
    name(place, &mut told);
    told.end_name();
    told.text().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::RefCell;

    std::thread_local! {
        static LINES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    /// The lines `places` are told in.
    fn lines(before: &str, places: u128, name: NameAt) -> Vec<String> {
        let log = |line: &str| LINES.with_borrow_mut(|lines| lines.push(line.to_string()));
        tell_to(before, log, &mut |told| write_places(places, name, told));
        LINES.take()
    }

    /// Every name is in one line, whole, in order, no line is past a message of the log, and each
    /// line is as full as it can be. Turned red by a line that does not count what stands before
    /// the names, by one name left out where a line ends, or by a line of each name.
    #[test]
    fn names_past_one_message_are_told_in_the_next() {
        const BEFORE: &str = "a document states what is not read: ";
        const NAMES: usize = 60;
        let lines = lines(BEFORE, (1 << NAMES) - 1, |nth, told| {
            told.push("transport/");
            told.push(&format!("member-{nth:02}"));
        });
        assert!(lines.len() > 1, "{lines:?}");
        let told: Vec<&str> = lines
            .iter()
            .flat_map(|line| {
                line.strip_prefix(BEFORE)
                    .expect("the line says what they are")
                    .split(", ")
            })
            .collect();
        let stated: Vec<String> = (0..NAMES)
            .map(|nth| format!("transport/member-{nth:02}"))
            .collect();
        assert_eq!(told, stated);
        let next = ", transport/member-00".len();
        for (nth, line) in lines.iter().enumerate() {
            assert!(line.len() <= LOG_MESSAGE_BYTES, "{line}");
            let last = nth + 1 == lines.len();
            assert!(last || line.len() + next > LOG_MESSAGE_BYTES, "{line}");
        }
    }

    /// A name longer than a message has a line of its own, and those after it follow. Turned red by
    /// a line that waits for a name to fit.
    #[test]
    fn a_name_no_message_holds_ends_its_line() {
        let long = "n".repeat(LOG_MESSAGE_BYTES);
        let lines = lines("not read: ", 0b11, |nth, told| match nth {
            0 => told.push(&"n".repeat(LOG_MESSAGE_BYTES)),
            _ => told.push("after"),
        });
        assert_eq!(
            lines,
            [format!("not read: {long}"), "not read: after".to_string()]
        );
    }
}
