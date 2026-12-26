// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A protobuf message whose values have been judged: what the wire carries, in
//! the order it carries it, with the exact number of bytes it comes to.
//!
//! A length-delimited value states its length before its bytes, so a writer that
//! met the values and wrote them in one pass would have to build each nested
//! message apart and copy it into the one around it, once per level. Here the
//! values are judged once, into a flat list that borrows them, and the length of
//! every message is known when its last value is judged; writing is then one walk
//! of the list, into a place whose size is known, that can refuse nothing: the
//! message's [`Plan`], which owns what the values gave and names, by number, the
//! bytes its caller lends.
//!
//! The spelling of a value on the wire is the workspace's one protobuf writer's
//! ([`wz_app_frame::proto_write`]), whose [`Count`] measures a step by the body
//! that writes it.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ops::Range;

use wz_app_frame::proto_write::{put_field, put_head, Count, Out, Wire};

/// The field number of a value that has no tag of its own: an element of a
/// packed run. No field has the number zero.
pub(crate) const UNTAGGED: u64 = 0;

/// A judged value, borrowed from the values it was given in.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Value<'v> {
    /// A value as the wire carries it.
    Wire(Wire<'v>),
    /// Bytes whose text is decoded where they are written.
    Base64(Base64<'v>),
    /// Bytes the caller lends, by their number among those lent, and how many.
    Lent { at: usize, bytes: usize },
}

impl Value<'_> {
    /// Whether this is the default of its type, which a field without presence
    /// leaves out.
    pub(crate) fn is_default(&self) -> bool {
        match self {
            Self::Wire(wire) => wire.is_default(),
            Self::Base64(text) => text.len() == 0,
            Self::Lent { bytes, .. } => *bytes == 0,
        }
    }
}

/// One step of the write.
#[derive(Clone, Copy, Debug)]
enum Step<'v> {
    /// The tag of field `number` and its value.
    Value { number: u64, value: Value<'v> },
    /// The tag of field `number` and the length of what follows: a message, a
    /// map entry or a packed run, whose own steps are the next ones.
    Open { number: u64, bytes: usize },
}

impl Step<'_> {
    fn put<O: Out + ?Sized>(&self, out: &mut O) {
        match self {
            Self::Value {
                number: UNTAGGED,
                value: Value::Wire(wire),
            } => wire.put(out),
            Self::Value {
                number,
                value: Value::Wire(wire),
            } => put_field(out, *number, wire),
            Self::Value {
                number,
                value: Value::Base64(text),
            } => {
                if put_head(out, *number, text.len()) {
                    text.put(out);
                }
            }
            // What follows is not this step's: the caller's bytes, the next steps.
            Self::Value {
                number,
                value: Value::Lent { bytes, .. },
            }
            | Self::Open { number, bytes } => {
                put_head(out, *number, *bytes);
            }
        }
    }

    /// How many bytes the step is on the wire, those it opens or names included.
    fn len(&self) -> usize {
        let mut count = Count::default();
        self.put(&mut count);
        count.0
    }
}

/// A message, map entry or packed run that is still being judged.
#[must_use = "an opened value has no length until it is closed"]
pub(crate) struct Opened {
    /// Its [`Step::Open`].
    at: usize,
    /// The bytes judged before it.
    before: usize,
}

/// The judged values of a message, in the order they are written.
#[derive(Debug, Default)]
pub(crate) struct Judged<'v> {
    steps: Vec<Step<'v>>,
    bytes: usize,
    /// How many of them the caller lends.
    lent: usize,
}

impl<'v> Judged<'v> {
    /// The bytes everything judged so far comes to. What is still open is counted
    /// without its own tag and length.
    pub(crate) fn len(&self) -> usize {
        self.bytes
    }

    /// Of [`Self::len`], the bytes that are not lent: what a [`Plan`] holds.
    pub(crate) fn own(&self) -> usize {
        self.bytes - self.lent
    }

    /// `value` as field `number`, or without a tag when that is [`UNTAGGED`].
    pub(crate) fn value(&mut self, number: u64, value: Value<'v>) {
        let step = Step::Value { number, value };
        self.bytes = self.bytes.saturating_add(step.len());
        if let Value::Lent { bytes, .. } = value {
            self.lent = self.lent.saturating_add(bytes);
        }
        self.steps.push(step);
    }

    /// Begin the length-delimited field `number`: what is judged until
    /// [`Self::close`] is its value.
    pub(crate) fn open(&mut self, number: u64) -> Opened {
        let opened = Opened {
            at: self.steps.len(),
            before: self.bytes,
        };
        self.steps.push(Step::Open { number, bytes: 0 });
        opened
    }

    /// End what `opened` began, whose length is now known.
    pub(crate) fn close(&mut self, opened: Opened) {
        let inside = self.bytes - opened.before;
        if let Some(step) = self.steps.get_mut(opened.at) {
            if let Step::Open { bytes, .. } = step {
                *bytes = inside;
            }
            self.bytes = opened.before.saturating_add(step.len());
        }
    }

    /// The place the next step takes, for [`Self::reorder`].
    pub(crate) fn here(&self) -> usize {
        self.steps.len()
    }

    /// Put the steps from `start` on in the order of `parts`, which divide them:
    /// map entries are judged in the order they are given and written in the order
    /// of their keys. Nothing is open among them, so no length moves.
    pub(crate) fn reorder(&mut self, start: usize, parts: impl Iterator<Item = Range<usize>>) {
        let given = self.steps.split_off(start);
        self.steps.reserve(given.len());
        for part in parts {
            self.steps
                .extend_from_slice(&given[part.start - start..part.end - start]);
        }
    }

    /// The message, which no longer needs the values.
    pub(crate) fn plan(&self) -> Plan {
        let mut own = Vec::with_capacity(self.own());
        let mut cuts = Vec::new();
        for step in &self.steps {
            step.put(&mut own);
            if let Step::Value {
                value: Value::Lent { at: lent, .. },
                ..
            } = *step
            {
                let at = own.len();
                cuts.push(Cut { at, lent });
            }
        }
        Plan {
            own,
            cuts,
            length: self.bytes,
        }
    }
}

/// Where lent bytes stand in a message: before the byte `at` of the plan's own.
#[derive(Clone, Copy, Debug)]
struct Cut {
    at: usize,
    lent: usize,
}

/// A message ready to be written: its length known, nothing left to refuse.
#[derive(Clone, Debug)]
pub struct Plan {
    /// Every byte of the message that is not lent, in order.
    own: Vec<u8>,
    /// Where the lent ones stand, in order.
    cuts: Vec<Cut>,
    length: usize,
}

impl Plan {
    /// How many bytes the message is.
    pub fn length(&self) -> usize {
        self.length
    }

    /// The message as the pieces it is made of, in order: the plan's own bytes and
    /// the lent ones where they stand. `lent` gives the bytes of a number, as many
    /// as the plan was made for.
    pub fn pieces<'a>(
        &'a self,
        lent: impl Fn(usize) -> &'a [u8] + 'a,
    ) -> impl Iterator<Item = &'a [u8]> + 'a {
        let last = self.cuts.last().map_or(0, |cut| cut.at);
        let mut from = 0;
        let up_to_last = self.cuts.iter().flat_map(move |cut| {
            let own = &self.own[from..cut.at];
            from = cut.at;
            [own, lent(cut.lent)]
        });
        up_to_last.chain(core::iter::once(&self.own[last..]))
    }

    /// The bytes of a message to which nothing was lent.
    pub(crate) fn into_own(self) -> Vec<u8> {
        self.own
    }
}

/// How many characters are decoded between two writes: whole groups of four.
const RUN: usize = 256;

/// A base64 text that has been judged: either alphabet (not both in one string),
/// padding optional.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Base64<'t> {
    /// The text without its padding: base64 characters, never one alone after the
    /// last whole group, and no bit set beyond the data.
    digits: &'t [u8],
}

/// What a byte is in base64 text, as bits, so that the classes of a whole text
/// are gathered without a branch per byte.
const STANDARD: u8 = 1;
const URL_SAFE: u8 = 2;
const FOREIGN: u8 = 4;

fn class(b: u8) -> u8 {
    let letter = (b | 0x20).wrapping_sub(b'a') < 26;
    let digit = b.wrapping_sub(b'0') < 10;
    let standard = (b == b'+') | (b == b'/');
    let url_safe = (b == b'-') | (b == b'_');
    (u8::from(standard) * STANDARD)
        | (u8::from(url_safe) * URL_SAFE)
        | (u8::from(!(letter | digit | standard | url_safe)) * FOREIGN)
}

/// The six bits of each base64 character, in either alphabet.
const SEXTETS: [u8; 256] = {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut sextets = [0u8; 256];
    let mut at = 0;
    while at < alphabet.len() {
        sextets[alphabet[at] as usize] = at as u8;
        at += 1;
    }
    sextets[b'-' as usize] = 62;
    sextets[b'_' as usize] = 63;
    sextets
};

fn sextet(b: u8) -> u32 {
    u32::from(SEXTETS[usize::from(b)])
}

impl<'t> Base64<'t> {
    /// Judge `text`, or say what is wrong with it.
    pub(crate) fn read(text: &'t str) -> Result<Self, String> {
        let bytes = text.as_bytes();
        let padding = bytes.iter().rev().take_while(|&&b| b == b'=').count();
        if padding > 2 {
            return Err(format!(
                "{padding} padding characters; a base64 group has at most two"
            ));
        }
        let digits = &bytes[..bytes.len() - padding];
        let classes = digits.iter().fold(0, |seen, &b| seen | class(b));
        // The characters first, so that a space or a newline is called what it is
        // and not a length that comes out wrong because of it.
        if classes & FOREIGN != 0 {
            let foreign = digits.iter().position(|&b| class(b) == FOREIGN);
            let i = foreign.unwrap_or_default();
            return Err(format!(
                "byte {:#04x} at index {i} is not a base64 character",
                digits[i]
            ));
        }
        if padding > 0 && !bytes.len().is_multiple_of(4) {
            return Err(String::from(
                "padding is present but the text is not a whole number of four-character groups",
            ));
        }
        if classes == (STANDARD | URL_SAFE) {
            return Err(String::from(
                "the standard alphabet (+ /) and the URL-safe alphabet (- _) are mixed in one \
                 string",
            ));
        }
        let beyond = match digits.len() % 4 {
            0 => 0,
            1 => {
                return Err(String::from(
                    "one character left over after the last whole group: not a valid length",
                ))
            }
            2 => 0b1111,
            _ => 0b11,
        };
        if digits.last().is_some_and(|&b| sextet(b) & beyond != 0) {
            return Err(String::from(
                "the last character carries bits beyond the data: not the canonical encoding",
            ));
        }
        Ok(Self { digits })
    }

    /// How many bytes the text is.
    pub(crate) fn len(&self) -> usize {
        self.digits.len() / 4 * 3 + self.digits.len() % 4 * 3 / 4
    }

    /// Append the bytes.
    pub(crate) fn put<O: Out + ?Sized>(&self, out: &mut O) {
        for run in self.digits.chunks(RUN) {
            let mut bytes = [0u8; RUN / 4 * 3];
            for (group, three) in run.chunks(4).zip(bytes.as_chunks_mut().0) {
                let word = match *group {
                    [a, b, c, d] => {
                        (sextet(a) << 18) | (sextet(b) << 12) | (sextet(c) << 6) | sextet(d)
                    }
                    [a, b, c] => (sextet(a) << 18) | (sextet(b) << 12) | (sextet(c) << 6),
                    [a, b] => (sextet(a) << 18) | (sextet(b) << 12),
                    _ => 0,
                };
                let [_, a, b, c] = word.to_be_bytes();
                *three = [a, b, c];
            }
            out.put_slice(&bytes[..Self { digits: run }.len()]);
        }
    }
}
