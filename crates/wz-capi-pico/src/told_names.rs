// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The names of a setting the library was handed and does not read, told to its log: as many lines
//! as they take, each whole in a message of it.

use core::fmt::{self, Write};
use core::ops::Range;

use wz_session_core::caps::LOG_MESSAGE_BYTES;

/// Writes the name of the `nth` of them.
pub(crate) type NameOf<'n> = &'n dyn Fn(usize, &mut dyn Write) -> fmt::Result;

/// One line: what the names are, and some of them.
struct Line<'n> {
    before: &'n str,
    names: Range<usize>,
    name: NameOf<'n>,
}

impl fmt::Display for Line<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.before)?;
        for nth in self.names.clone() {
            if nth != self.names.start {
                f.write_str(", ")?;
            }
            (self.name)(nth, f)?;
        }
        Ok(())
    }
}

/// How many bytes are written into it.
struct Width(usize);

impl Write for Width {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.0 = self.0.saturating_add(text.len());
        Ok(())
    }
}

/// Tell the log, as a warning, that the `count` names `name` writes are what `before` says, in as
/// many lines as they take: nothing where there are none. A name too long for a line of its own is
/// cut where the log cuts a message.
// Only an open that has something to tell comes here.
#[cold]
#[inline(never)]
pub(crate) fn tell(before: &str, count: usize, name: NameOf<'_>) {
    let mut from = 0;
    while from < count {
        let line = line_from(before, from..count, name);
        from = line.names.end;
        wz_session_core::diag_warn!("{line}");
    }
}

/// The line of the first of `names`, with as many after it as a message of the log holds.
fn line_from<'n>(before: &'n str, names: Range<usize>, name: NameOf<'n>) -> Line<'n> {
    let line = |to| Line {
        before,
        names: names.start..to,
        name,
    };
    let mut to = names.start.saturating_add(1);
    while to < names.end && width(&line(to.saturating_add(1))) <= LOG_MESSAGE_BYTES {
        to = to.saturating_add(1);
    }
    line(to)
}

/// The bytes `line` takes.
fn width(line: &Line<'_>) -> usize {
    let mut width = Width(0);
    // Counting refuses nothing.
    let _ = write!(width, "{line}");
    width.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every name is in one line, whole, in order, no line is past a message of the log, and each
    /// line is as full as it can be. Turned red by a line that does not count what stands before
    /// the names, by one name left out where a line ends, or by a line of each name.
    #[test]
    fn names_past_one_message_are_told_in_the_next() {
        const BEFORE: &str = "a document states what is not read: ";
        const NAMES: usize = 60;
        let name = |nth: usize, out: &mut dyn Write| write!(out, "transport/member-{nth:02}");
        let mut lines = Vec::new();
        let mut from = 0;
        while from < NAMES {
            let line = line_from(BEFORE, from..NAMES, &name);
            from = line.names.end;
            lines.push(line.to_string());
        }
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
        let name = |nth: usize, out: &mut dyn Write| match nth {
            0 => out.write_str(&long),
            _ => out.write_str("after"),
        };
        assert_eq!(line_from("not read: ", 0..2, &name).names, 0..1);
        assert_eq!(
            line_from("not read: ", 1..2, &name).to_string(),
            "not read: after"
        );
    }
}
