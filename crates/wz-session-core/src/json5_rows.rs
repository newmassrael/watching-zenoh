// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The walk a document's reader makes of the objects and lists it knows, over the grammar of
//! [`crate::json5_lex`] and with no tree: into an object or a list, from one member or element to
//! the next, and the one reader of a list of rows ([`read_rows`]), whose rows differ in nothing but
//! the members they may state.
//!
//! The reader of a door that answers one code for every value it does not take is built on it, so
//! a refusal says only whether it was the document's or the heap's ([`Refused`]). A list of rows is read by one body from a table of the members
//! ([`RowMember`]): what a member's value means is its row's taker's.

use alloc::string::String;
#[cfg(feature = "row-name-lists")]
use alloc::vec::Vec;

#[cfg(feature = "row-name-lists")]
use crate::bounded::push_heap_row;
use crate::json5::number_as_u64;
use crate::json5_lex::{Json5Error, Json5Str, Lexer};
use crate::text_out::HeapText;

/// Why a reading ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// A value of the document the reader does not take.
    Value,
    /// The heap has no room for what the document states, which may be one the reader takes.
    NoRoom,
}

impl From<Json5Error> for Refused {
    fn from(error: Json5Error) -> Self {
        match error.is_no_room() {
            true => Self::NoRoom,
            false => Self::Value,
        }
    }
}

/// The first reading of a member: a second one is refused.
pub fn first(seen: &mut bool) -> Result<(), Refused> {
    if core::mem::replace(seen, true) {
        Err(Refused::Value)
    } else {
        Ok(())
    }
}

/// Into an object whose `{` is next, or [`Refused`] for a value that is not an object.
pub fn open_object(lex: &mut Lexer<'_>) -> Result<(), Refused> {
    if lex.peek() != Some(b'{') {
        return Err(Refused::Value);
    }
    lex.bump();
    Ok(())
}

/// Past a member's value: its `,`, or the object's `}`, which the next [`Lexer::next_member`]
/// reads.
pub fn after_member(lex: &mut Lexer<'_>) -> Result<(), Refused> {
    after(lex, b'}')
}

/// Into a list whose `[` is next, when `depth` admits one more level, or [`Refused`].
pub fn open_list(lex: &mut Lexer<'_>, depth: usize) -> Result<(), Refused> {
    if depth == 0 || lex.peek() != Some(b'[') {
        return Err(Refused::Value);
    }
    lex.bump();
    Ok(())
}

/// Whether an open list has another element, `false` past its `]`.
pub fn next_element(lex: &mut Lexer<'_>) -> Result<bool, Refused> {
    lex.next_token()?;
    match lex.peek() {
        Some(b']') => {
            lex.bump();
            Ok(false)
        }
        None => Err(Refused::Value),
        _ => Ok(true),
    }
}

/// Past an element's value: its `,`, or the list's `]`, which the next [`next_element`] reads.
pub fn after_element(lex: &mut Lexer<'_>) -> Result<(), Refused> {
    after(lex, b']')
}

fn after(lex: &mut Lexer<'_>, close: u8) -> Result<(), Refused> {
    lex.next_token()?;
    match lex.peek() {
        Some(b',') => {
            lex.bump();
            Ok(())
        }
        Some(byte) if byte == close => Ok(()),
        _ => Err(Refused::Value),
    }
}

/// The string next, its escapes resolved, or [`Refused`] for a value that is none.
pub fn read_text(lex: &mut Lexer<'_>) -> Result<String, Refused> {
    decoded(string_next(lex)?)
}

/// `text` with its escapes resolved.
pub fn decoded(text: Json5Str<'_>) -> Result<String, Refused> {
    let mut out = HeapText::new();
    text.decode_into(&mut out)?;
    out.finish().map_err(|_| Refused::NoRoom)
}

/// The string next as the document writes it, or [`Refused`] for a value that is none.
fn string_next<'t>(lex: &mut Lexer<'t>) -> Result<Json5Str<'t>, Refused> {
    if !lex.at_string() {
        return Err(Refused::Value);
    }
    Ok(lex.string()?)
}

/// The whole number next, or [`Refused`] for a value that is none.
pub fn read_whole(lex: &mut Lexer<'_>) -> Result<u64, Refused> {
    if let Some(whole) = lex.digits() {
        return Ok(whole);
    }
    if !lex.at_number() {
        return Err(Refused::Value);
    }
    number_as_u64(lex.number()?).ok_or(Refused::Value)
}

/// What a member of a row holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowValue {
    /// A string ([`Row::text`]).
    Text,
    /// A whole number ([`Row::whole`]).
    Whole,
    /// A list of whole numbers below this one, which is 64 at most, each once: a bit for each
    /// ([`Row::whole`]).
    Set(u8),
    /// A list of strings, each once ([`Row::names`]).
    #[cfg(feature = "row-name-lists")]
    Names,
}

/// A member a row may state, by its name and what it holds.
#[derive(Debug, Clone, Copy)]
pub struct RowMember {
    /// The member's name.
    pub name: &'static str,
    /// What it holds.
    pub value: RowValue,
}

/// The most members a row of any list has.
pub const ROW_MEMBERS: usize = 5;

/// A member's value as it was read.
#[derive(Debug)]
enum Read<'t> {
    Text(Json5Str<'t>),
    Whole(u64),
    #[cfg(feature = "row-name-lists")]
    Names(Vec<String>),
}

/// A row as it was read: the value of each member its list's table names, by the member's place
/// in the table. Each read takes the value, so it answers once.
#[derive(Debug, Default)]
pub struct Row<'t> {
    values: [Option<Read<'t>>; ROW_MEMBERS],
    end: usize,
}

impl<'t> Row<'t> {
    /// The string the member at `place` stated, `None` for one it did not, or the refusal of a
    /// heap with no room for it.
    pub fn text(&mut self, place: usize) -> Result<Option<String>, Refused> {
        self.written(place).map(decoded).transpose()
    }

    /// The string the member at `place` stated, as the document writes it.
    pub fn written(&mut self, place: usize) -> Option<Json5Str<'t>> {
        match self.values.get_mut(place)?.take()? {
            Read::Text(text) => Some(text),
            _ => None,
        }
    }

    /// Where the row ends, past its `}`, in bytes of the document.
    pub fn end(&self) -> usize {
        self.end
    }

    /// The whole number, or the set's bits, the member at `place` stated.
    pub fn whole(&mut self, place: usize) -> Option<u64> {
        match self.values.get_mut(place)?.take()? {
            Read::Whole(whole) => Some(whole),
            _ => None,
        }
    }

    /// The strings the member at `place` stated, in their order.
    #[cfg(feature = "row-name-lists")]
    pub fn names(&mut self, place: usize) -> Option<Vec<String>> {
        match self.values.get_mut(place)?.take()? {
            Read::Names(names) => Some(names),
            _ => None,
        }
    }
}

/// The list of rows next, each an object of the members `members` names ([`ROW_MEMBERS`] at most),
/// lent to `take` in the list's order. A member the table does not name, one stated twice, a
/// value that is not what the table says, a row `take` refuses and a list nested deeper than
/// `depth` are refused; a member left out is `take`'s to judge.
pub fn read_rows<'t>(
    lex: &mut Lexer<'t>,
    depth: usize,
    members: &[RowMember],
    take: &mut dyn FnMut(&mut Row<'t>) -> Result<(), Refused>,
) -> Result<(), Refused> {
    open_list(lex, depth)?;
    read_more_rows(lex, depth, members, take)
}

/// [`read_rows`] of the rows left in an open list, `lex` between two of them.
#[inline(never)]
pub fn read_more_rows<'t>(
    lex: &mut Lexer<'t>,
    depth: usize,
    members: &[RowMember],
    take: &mut dyn FnMut(&mut Row<'t>) -> Result<(), Refused>,
) -> Result<(), Refused> {
    let mut last = Written::NONE;
    let mut row = Row::default();
    while next_element(lex)? {
        // The list, each row and a row's set: three levels.
        if depth < 2 {
            return Err(Refused::Value);
        }
        last.read(lex, depth, members, &mut row)?;
        take(&mut row)?;
        after_element(lex)?;
    }
    Ok(())
}

/// The value next, as `value` says it is.
fn read_value<'t>(lex: &mut Lexer<'t>, depth: usize, value: RowValue) -> Result<Read<'t>, Refused> {
    Ok(match value {
        RowValue::Text => Read::Text(string_next(lex)?),
        RowValue::Whole => Read::Whole(read_whole(lex)?),
        RowValue::Set(below) => Read::Whole(read_set(lex, depth.saturating_sub(2), below)?),
        #[cfg(feature = "row-name-lists")]
        RowValue::Names => Read::Names(read_names(lex, depth.saturating_sub(2))?),
    })
}

/// What a row is written with around its values: the rows of a list are most often written alike,
/// and one that is has its names, its punctuation and its spaces known by their bytes.
struct Written<'t> {
    /// The text before each value, from the row's `{` or the value before it to where the value
    /// begins.
    before: [&'t str; ROW_MEMBERS],
    /// The place in the table of the member each value is of.
    places: [u8; ROW_MEMBERS],
    values: usize,
    /// The text from the last value past the row's `}`; `None` until a row was read whole.
    end: Option<&'t str>,
}

impl<'t> Written<'t> {
    /// Of no row.
    const NONE: Self = Self {
        before: [""; ROW_MEMBERS],
        places: [0; ROW_MEMBERS],
        values: 0,
        end: None,
    };

    /// The row next, into `row`: as far as it is written as the last one was, what lies around its
    /// values stepped over by its bytes, and from the first text that differs token by token, kept
    /// for the row after it.
    ///
    /// The two answer alike. A text before a value begins where a value ended, at its own last
    /// byte, and holds whole tokens; the trivia that may follow it is stepped over in both; and
    /// between two values the reader knows nothing but which members were stated, the same ones as
    /// in the last row as far as the two are alike.
    fn read(
        &mut self,
        lex: &mut Lexer<'t>,
        depth: usize,
        members: &[RowMember],
        row: &mut Row<'t>,
    ) -> Result<(), Refused> {
        for value in &mut row.values {
            *value = None;
        }
        let mut at = 0;
        while let Some(place) = self.next_place(lex, at, members, row)? {
            let place = usize::from(place);
            let value = members.get(place).ok_or(Refused::Value)?.value;
            *row.values.get_mut(place).ok_or(Refused::Value)? =
                Some(read_value(lex, depth, value)?);
            at = at.saturating_add(1);
        }
        row.end = lex.pos();
        Ok(())
    }

    /// The place in the table of the member whose value is the one at `at` of `row`, the reader
    /// left where the value begins, or `None` past the row's `}`.
    #[inline(always)]
    fn next_place(
        &mut self,
        lex: &mut Lexer<'t>,
        at: usize,
        members: &[RowMember],
        row: &Row<'t>,
    ) -> Result<Option<u8>, Refused> {
        if at < self.values {
            if let (Some(before), Some(place)) = (self.before.get(at), self.places.get(at)) {
                if lex.passes(before) {
                    lex.next_token()?;
                    return Ok(Some(*place));
                }
            }
        } else if self.end.is_some_and(|end| lex.passes(end)) {
            return Ok(None);
        }
        self.read_name(lex, at, members, row)
    }

    /// [`Self::next_place`] token by token, the text read kept as the last row's from here on.
    // Out of line: its frame lies beside the values' reading and the row's taker, not under them.
    #[inline(never)]
    fn read_name(
        &mut self,
        lex: &mut Lexer<'t>,
        at: usize,
        members: &[RowMember],
        row: &Row<'t>,
    ) -> Result<Option<u8>, Refused> {
        let from = lex.clone();
        if at == 0 {
            open_object(lex)?;
        } else {
            after_member(lex)?;
        }
        let name = lex.next_member()?;
        let text = lex.since(&from);
        (self.values, self.end) = (at, None);
        let Some(name) = name else {
            self.end = Some(text);
            return Ok(None);
        };
        let (place, _) = (0u8..)
            .zip(members)
            .find(|(_, member)| name.eq_str(member.name))
            .ok_or(Refused::Value)?;
        // Each member once, so there are no more values than places.
        if !matches!(row.values.get(usize::from(place)), Some(None)) {
            return Err(Refused::Value);
        }
        if let (Some(before), Some(of)) = (self.before.get_mut(at), self.places.get_mut(at)) {
            (*before, *of) = (text, place);
        }
        self.values = at.saturating_add(1);
        Ok(Some(place))
    }
}

/// The list of strings next, each once, in the list's order.
#[cfg(feature = "row-name-lists")]
fn read_names(lex: &mut Lexer<'_>, depth: usize) -> Result<Vec<String>, Refused> {
    open_list(lex, depth)?;
    let mut names: Vec<String> = Vec::new();
    while next_element(lex)? {
        let name = read_text(lex)?;
        if names.contains(&name) {
            return Err(Refused::Value);
        }
        push_heap_row(&mut names, name).map_err(|_| Refused::NoRoom)?;
        after_element(lex)?;
    }
    Ok(names)
}

/// The list of whole numbers below `below` next, each once, as a bit for each.
fn read_set(lex: &mut Lexer<'_>, depth: usize, below: u8) -> Result<u64, Refused> {
    open_list(lex, depth)?;
    let mut set = 0u64;
    while next_element(lex)? {
        let bit = u32::try_from(read_whole(lex)?)
            .ok()
            .filter(|number| *number < u32::from(below))
            .and_then(|number| 1u64.checked_shl(number))
            .ok_or(Refused::Value)?;
        if set & bit != 0 {
            return Err(Refused::Value);
        }
        set |= bit;
        after_element(lex)?;
    }
    Ok(set)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    const NAME: usize = 0;
    const COUNT: usize = 1;
    const SLOTS: usize = 2;
    const MEMBERS: [RowMember; 3] = [
        RowMember {
            name: "name",
            value: RowValue::Text,
        },
        RowMember {
            name: "count",
            value: RowValue::Whole,
        },
        RowMember {
            name: "slots",
            value: RowValue::Set(8),
        },
    ];

    type Taken = (Option<String>, Option<u64>, Option<u64>);

    /// The rows of `text`, and what is left of it unread.
    fn rows(text: &str, depth: usize) -> Result<(Vec<Taken>, &str), Refused> {
        let mut lex = Lexer::new(text);
        let mut taken = Vec::new();
        read_rows(&mut lex, depth, &MEMBERS, &mut |row| {
            taken.push((row.text(NAME)?, row.whole(COUNT), row.whole(SLOTS)));
            Ok(())
        })?;
        Ok((taken, text.get(lex.pos()..).unwrap_or_default()))
    }

    /// Each member lands in its own place whatever order the row states it in, one left out is
    /// told apart from one stated empty, and the reader is left past the list. Turned red by a
    /// value put at another member's place, or a list whose end is not read.
    #[test]
    fn a_row_hands_each_member_by_its_place_in_the_table() {
        let text =
            r#"[{slots: [7, 0], "na\u006de": "a", count: 3,}, {name: '', slots: []}, {},] rest"#;
        let (taken, rest) = rows(text, 3).expect("the rows");
        assert_eq!(
            taken,
            [
                (Some(String::from("a")), Some(3), Some(0b1000_0001)),
                (Some(String::new()), None, Some(0)),
                (None, None, None),
            ]
        );
        assert_eq!(rest, " rest");
        assert_eq!(rows("[]", 1), Ok((Vec::new(), "")));
    }

    /// The members of an object are walked alike whether its tokens touch or lie apart by any of
    /// the whitespace and both comments, and the reader is left past the object. Turned red by a
    /// walk that steps over trivia in one of the gaps alone, or that takes one of the bytes that
    /// begin some for a token's.
    #[test]
    fn a_member_is_walked_whatever_lies_between_its_tokens() {
        for gap in [
            "",
            " ",
            "\t",
            "\r",
            "\n",
            "// x\n",
            "/* x */",
            " /*,*/ //:\n\t",
        ] {
            for comma in ["", ","] {
                let text = ["{", "a", ":", "1", ",", "'b'", ":", "2", comma, "}", "rest"].join(gap);
                let mut lex = Lexer::new(&text);
                open_object(&mut lex).expect("the object");
                for (named, value) in [("a", 1), ("b", 2)] {
                    let name = lex.next_member().expect(&text).expect("a member");
                    assert!(name.eq_str(named), "{text}");
                    assert_eq!(read_whole(&mut lex), Ok(value), "{text}");
                    after_member(&mut lex).expect(&text);
                }
                assert_eq!(lex.next_member(), Ok(None), "{text}");
                lex.skip_trivia().expect(&text);
                assert_eq!(text.get(lex.pos()..), Some("rest"), "{text}");
            }
        }
        for fault in [
            "{a 1}",
            "{a /: 1}",
            "{a: 1 2}",
            "{a: 1 / }",
            "{a /* : 1}",
            "{a",
        ] {
            let mut lex = Lexer::new(fault);
            open_object(&mut lex).expect("the object");
            let walked = lex
                .next_member()
                .map_err(Refused::from)
                .and_then(|_| read_whole(&mut lex))
                .and_then(|_| after_member(&mut lex));
            assert_eq!(walked, Err(Refused::Value), "{fault}");
        }
    }

    /// Each fault of a list of rows is refused. The CONTROL is the same row without it. Turned
    /// red by the check each text is named for.
    #[test]
    fn a_list_of_rows_refuses_each_fault() {
        assert!(rows("[{name: 'a', count: 1, slots: [1]}]", 3).is_ok());
        for (fault, text) in [
            ("no list", "{name: 'a'}"),
            ("no object", "['a']"),
            ("an unknown member", "[{named: 'a'}]"),
            ("a member stated twice", "[{name: 'a', name: 'a'}]"),
            ("a number for a string", "[{name: 1}]"),
            ("a string for a number", "[{count: '1'}]"),
            ("a number that is not whole", "[{count: 1.5}]"),
            ("a number below zero", "[{count: -1}]"),
            ("a number for a set", "[{slots: 1}]"),
            ("a string in a set", "[{slots: ['1']}]"),
            ("a number past the set", "[{slots: [8]}]"),
            ("a number twice in the set", "[{slots: [1, 1]}]"),
            ("members with nothing between", "[{name: 'a' count: 1}]"),
            ("rows with nothing between", "[{} {}]"),
            ("a row with no end", "[{name: 'a'"),
            ("a list with no end", "[{name: 'a'}"),
        ] {
            assert_eq!(rows(text, 3), Err(Refused::Value), "{fault}");
        }
    }

    /// A list nests as deep as it is let and no deeper: the list, a row, a row's set. Turned red
    /// by a level let in uncounted.
    #[test]
    fn a_list_of_rows_is_held_to_its_depth() {
        assert_eq!(rows("[]", 0), Err(Refused::Value));
        assert_eq!(rows("[{}]", 1), Err(Refused::Value));
        assert!(rows("[{name: 'a'}]", 2).is_ok());
        assert_eq!(rows("[{slots: []}]", 2), Err(Refused::Value));
        assert!(rows("[{slots: []}]", 3).is_ok());
    }

    /// Rows of every shape a list may hold: alike, their spaces apart, their members in another
    /// order or fewer, a name or a value written with an escape, a comment, and faults of a value.
    const SHAPES: [&str; 18] = [
        r#"{name: 'a', count: 1}"#,
        r#"{name: 'bc', count: 23}"#,
        r#"{name:  'a', count: 1}"#,
        r#"{name: 'a',  count: 1}"#,
        r#"{name: 'a', count:  1}"#,
        r#"{name: 'a', count: 1 }"#,
        r#"{name: 'a', count: 1,}"#,
        r#"{count: 1, name: 'a'}"#,
        r#"{name: 'a'}"#,
        r#"{}"#,
        r#"{"n\u0061me": 'a', count: 1}"#,
        r#"{name: 'a\u0062', count: 1}"#,
        r#"{name: /*x*/'a', count: 1}"#,
        r#"{name: /*x*/ 'a', count: 0x1}"#,
        r#"{name: 'a', count: 1, slots: [1, 2]}"#,
        r#"{name: 'a', count: 1, slots: [1, 2], count: 1}"#,
        r#"{name: 'a', count: '1'}"#,
        r#"{name: 'a', count: 1.5}"#,
    ];

    /// The rows of a list read one after another are the rows read each alone, whichever way each
    /// is written, and a list with a row refused alone is refused: every three of [`SHAPES`] in
    /// every order. Turned red by a row read as the one before it is written where it is written
    /// another way, by a member kept from the row before, and by a fault stepped over.
    #[test]
    fn a_row_reads_alike_whatever_the_row_before_it() {
        let alone = |row: &str| rows(&["[", row, "]"].concat(), 3).map(|(taken, _)| taken);
        for first in SHAPES {
            for second in SHAPES {
                for third in SHAPES {
                    let text = ["[", first, ", ", second, ",\n", third, "]!"].concat();
                    let each = [first, second, third]
                        .into_iter()
                        .map(alone)
                        .collect::<Result<Vec<_>, _>>()
                        .map(|taken| (taken.concat(), "!"));
                    assert_eq!(rows(&text, 3), each, "{text}");
                }
            }
        }
    }

    /// A list cut short anywhere is refused, the row it is cut in written as the one before it or
    /// not. The CONTROL is the whole list. Turned red by a row that ends in the text of the last.
    #[test]
    fn a_list_cut_short_is_refused_wherever_it_ends() {
        let text = "[{name: 'a', count: 1}, {name: 'b', count: 2}, {name: 'c', count: 3}]";
        assert_eq!(rows(text, 3).map(|(taken, _)| taken.len()), Ok(3));
        for (end, _) in text.char_indices() {
            let cut = text.get(..end).expect("a character's");
            assert_eq!(rows(cut, 3), Err(Refused::Value), "{cut}");
        }
    }

    /// The reader steps over what a row has around its values by its bytes as far as it is what the
    /// last row had, and only that far: a row alike to its end, the last of a list too, one whose
    /// spaces, order of names or name's writing differ up to where it does. Turned red by a text
    /// never stepped over, by one stepped over in a row written another way, or by a value read
    /// where the trivia before it goes on.
    #[test]
    fn only_a_row_written_as_the_last_is_read_by_its_bytes() {
        const PLAIN: &str = "{name: 'a', count: 1}";
        const ESCAPED: &str = r#"{"n\u0061me": 'a', count: 1}"#;
        let read = |last: &'static str| {
            let mut written = Written::NONE;
            let mut row = Row::default();
            written
                .read(&mut Lexer::new(last), 3, &MEMBERS, &mut row)
                .expect("the last row");
            (written, row)
        };
        // The names stepped over, and whether the end was.
        for (last, text, names, end) in [
            (PLAIN, "{name: 'bcd', count: 45}, {", 2, true),
            (PLAIN, "{name: \"it's\", count: 6}]", 2, true),
            (PLAIN, "{name:  'a', count: 1}", 2, true),
            (PLAIN, "{name: 'a', count: /**/1}", 2, true),
            (PLAIN, "{name: 'a' , count: 1}", 1, false),
            (PLAIN, "{name: 'a', count: 1 }", 2, false),
            (PLAIN, "{name: 'a'}", 1, false),
            (PLAIN, "{count: 1, name: 'a'}", 0, false),
            (PLAIN, ESCAPED, 0, false),
            (ESCAPED, r#"{"n\u0061me": 'b', count: 2}"#, 2, true),
            (ESCAPED, PLAIN, 0, false),
            ("{}", "{}", 0, true),
            ("{}", PLAIN, 0, false),
        ] {
            // A text of its own, so what is kept of the last row is told from what is read of it.
            let own = String::from(text);
            let (mut written, mut row) = read(last);
            let mut lex = Lexer::new(&own);
            written
                .read(&mut lex, 3, &MEMBERS, &mut row)
                .expect("the row");
            let of_last = |kept: &str| last.as_bytes().as_ptr_range().contains(&kept.as_ptr());
            let kept = written.before.iter().take(written.values);
            assert_eq!(
                (
                    kept.filter(|before| of_last(before)).count(),
                    written.end.is_some_and(of_last)
                ),
                (names, end),
                "{text} after {last}"
            );
            let whole = text.find('}').map(|at| at + 1);
            assert_eq!((Some(row.end()), Some(lex.pos())), (whole, whole), "{text}");
        }
        for fault in ["{name: 'a', count: 1", "{name: 'a', count: 1.5}"] {
            let (mut written, mut row) = read(PLAIN);
            assert_eq!(
                written.read(&mut Lexer::new(fault), 3, &MEMBERS, &mut row),
                Err(Refused::Value),
                "{fault}"
            );
        }
    }

    /// What the taker refuses ends the read, and the rows after it are not handed. Turned red by a
    /// reader that drops the taker's answer.
    #[test]
    fn a_row_the_taker_refuses_ends_the_read() {
        let mut handed = 0;
        let read = read_rows(
            &mut Lexer::new("[{count: 1}, {count: 2}, {count: 3}]"),
            2,
            &MEMBERS,
            &mut |row| {
                handed += 1;
                match row.whole(COUNT) {
                    Some(2) => Err(Refused::Value),
                    _ => Ok(()),
                }
            },
        );
        assert_eq!((read, handed), (Err(Refused::Value), 2));
    }

    /// A member read as what it does not hold answers nothing, and one past the table's neither.
    #[test]
    fn a_member_answers_only_as_what_it_holds() {
        let mut asked = Vec::new();
        read_rows(
            &mut Lexer::new("[{name: 'a', count: 1}]"),
            2,
            &MEMBERS,
            &mut |row| {
                asked.push((row.whole(NAME), row.text(COUNT)?, row.whole(ROW_MEMBERS)));
                Ok(())
            },
        )
        .expect("the row");
        assert_eq!(asked, [(None, None, None)]);
    }

    /// A list of strings lands in its place in the list's order, a list stated empty is told apart
    /// from one left out, and a list of a string twice, of a number or nested past the depth is
    /// refused. Turned red by a list read in another order, a duplicate let through, or a level
    /// let in uncounted.
    #[cfg(feature = "row-name-lists")]
    #[test]
    fn a_list_of_strings_is_read_in_its_order_each_once() {
        const NAMES: [RowMember; 2] = [
            RowMember {
                name: "name",
                value: RowValue::Text,
            },
            RowMember {
                name: "of",
                value: RowValue::Names,
            },
        ];
        let read = |text: &str, depth: usize| {
            let mut taken = Vec::new();
            read_rows(&mut Lexer::new(text), depth, &NAMES, &mut |row| {
                taken.push((row.text(0)?, row.names(1)));
                Ok(())
            })
            .map(|()| taken)
        };
        let names = |of: &[&str]| Some(of.iter().map(|name| String::from(*name)).collect());
        assert_eq!(
            read("[{of: ['b', \"a\"], name: 'x'}, {of: []}, {}]", 3),
            Ok(alloc::vec![
                (Some(String::from("x")), names(&["b", "a"])),
                (None, names(&[])),
                (None, None),
            ])
        );
        for (fault, text) in [
            ("a string twice", "[{of: ['a', 'a']}]"),
            ("a number in the list", "[{of: [1]}]"),
            ("a string for a list", "[{of: 'a'}]"),
            ("a list in the list", "[{of: [['a']]}]"),
        ] {
            assert_eq!(read(text, 3), Err(Refused::Value), "{fault}");
        }
        assert_eq!(read("[{of: []}]", 2), Err(Refused::Value), "past the depth");
        let (mut as_text, mut as_whole) = (None, None);
        let mut rows = 0;
        read_rows(
            &mut Lexer::new("[{of: ['a']}, {of: ['a']}]"),
            3,
            &NAMES,
            &mut |row| {
                rows += 1;
                if rows == 1 {
                    as_text = row.text(1)?;
                } else {
                    as_whole = row.whole(1);
                }
                Ok(())
            },
        )
        .expect("the rows");
        assert_eq!(
            (as_text, as_whole),
            (None, None),
            "a list answers only as a list"
        );
    }

    /// The two reads beside the rows, and the mark of a member read: each takes its value and
    /// refuses the other's.
    #[test]
    fn a_text_a_number_and_a_mark_are_read_as_what_they_are() {
        assert_eq!(
            read_text(&mut Lexer::new("'a\\u0062'")),
            Ok(String::from("ab"))
        );
        assert_eq!(read_text(&mut Lexer::new("1")), Err(Refused::Value));
        assert_eq!(read_whole(&mut Lexer::new("65536")), Ok(65_536));
        assert_eq!(read_whole(&mut Lexer::new("'1'")), Err(Refused::Value));
        let mut seen = false;
        assert_eq!(first(&mut seen), Ok(()));
        assert_eq!(first(&mut seen), Err(Refused::Value));
    }
}
