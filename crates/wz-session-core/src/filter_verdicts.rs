// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The write filters' verdicts, where a put that finds its session held reads them with nothing of
//! the session taken, as zenoh-pico's put reads its filter's state before it tries its transmit
//! lock (`vendor/zenoh-pico/include/zenoh-pico/net/filtering.h` @
//! `return ctx->state == WRITE_FILTER_ACTIVE;`).
//!
//! A word a row ([`FilterVerdicts`]), written only under the session's lock by the one walk over
//! the filters' table ([`FilterVerdicts::publish`]), which the session runs before it lets the
//! lock go whenever what a verdict is read off moved: the peers' declarations, the session's own
//! entities, the filters themselves. Beside the verdict the word keeps what makes a plain put of
//! the row not plain on this session, so a put reads its whole way in the one word, before it
//! takes anything ([`FilterVerdicts::way`]).
//! Each word names the generation of the row it was written for, so a word read through a handle
//! of a row since let go of answers nothing.
//!
//! Beside them, where a dropped put is handed to the next holder of the session, the plain way
//! each row keeps (`FilterWays`, with a heap): what a put that brings nothing of its own is sent
//! by.

#[cfg(target_has_atomic = "32")]
use core::sync::atomic::AtomicU32;
use core::sync::atomic::Ordering;
#[cfg(not(target_has_atomic = "32"))]
use portable_atomic::AtomicU32;

use crate::bounded::KeyBacking;
use crate::locality::Locality;
use crate::session_tables::{WriteFilterHandle, WriteFilterRow, FILTER_ROWS};

/// A write filter's row and its handle, whatever the policy keeps its key in.
type FilterRow<'a, Key> = (WriteFilterHandle, &'a WriteFilterRow<Key>);

/// The high half of a word: the generation of the row it was written for, as a handle's word
/// keeps it ([`crate::slot_map::Handle::to_bits`]).
const GENERATION: u32 = 0xFFFF_0000;
/// A verdict was written for the row.
const PUBLISHED: u32 = 1;
/// The row's filter holds what it filters back.
const HOLDS_BACK: u32 = 1 << 1;
/// Every write of the row's entity is addressed to one node, which the plain way, written to every
/// face, never reaches alone.
const NODE: u32 = 1 << 2;
/// The row keeps no plain way: a write that brings nothing of its own is sent the general way.
const NO_WAY: u32 = 1 << 3;
/// The row's plain way admits the session's own subscribers.
const WAY_LOCAL: u32 = 1 << 4;
/// One of the session's own subscribers wants what the row's key carries: a plain put that may
/// reach the session is the general publish's, which hands it there.
const WANTED_HERE: u32 = 1 << 5;

/// What a hold reads of a write filter's row off the rest of the session
/// ([`FilterVerdicts::publish`]); the row's own facts the walk reads itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowVerdict {
    /// The filter holds what it filters back on this session.
    pub holds_back: bool,
    /// One of the session's own subscribers wants what the row's key carries.
    pub wanted_here: bool,
}

/// What a put through a write filter brings of its own ([`FilterVerdicts::way`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PutBrings {
    /// Its options: it is the general publish's whatever the row keeps.
    Options,
    /// The facts of a plain put, of which the way reads the destination.
    Facts(Locality),
    /// Nothing: a plain put sent by the way its row keeps.
    Nothing,
}

/// A put through a write filter as the filter's word answers it ([`FilterVerdicts::way`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PutWay {
    /// The filter holds it back: nothing is sent.
    HeldBack,
    /// It is not plain on this session: the general publish sends it.
    NotPlain,
    /// It goes as it came.
    Goes,
}

/// The generation half of `filter`'s word.
fn generation_of(filter: WriteFilterHandle) -> u32 {
    filter.to_bits().get() & GENERATION
}

/// The word of each row of `rows`, the table's rows in slot order, at its place, `write`
/// making it of the row's handle and the row, and `0` at each place that holds none: one walk,
/// each word stored with release, so a reader that reads a word with acquire reads what was
/// written before it.
// One pass over the places and one store a place, whose word is the row's where the next row
// stands there and `0` where none does: the rows come in slot order, so the next of them is the
// only one that can stand at the place the pass is at. The walk is what every hold that moved a
// verdict's inputs runs, so it carries one store and one loop, not one for each kind of place.
fn publish_rows<'r, Key: KeyBacking + 'r>(
    words: &[AtomicU32; FILTER_ROWS],
    rows: impl IntoIterator<Item = FilterRow<'r, Key>>,
    mut write: impl FnMut(WriteFilterHandle, &WriteFilterRow<Key>) -> u32,
) {
    lay_words(
        words,
        rows,
        |(filter, _)| filter.place(),
        |(filter, row)| write(filter, row),
    );
}

/// [`publish_rows`] over any rows, each at the place `place` reads of it.
// The row the pass waits for is an `Option` of the walk's own, which only the walk fills: a
// look-ahead adaptor's `next_if` asserts its slot is empty after the rows' iterator ran, which the
// compiler cannot prove, and the assertion's panic stayed in every hold's release.
fn lay_words<R>(
    words: &[AtomicU32; FILTER_ROWS],
    rows: impl IntoIterator<Item = R>,
    place: impl Fn(&R) -> usize,
    mut write: impl FnMut(R) -> u32,
) {
    let mut rows = rows.into_iter();
    let mut next = rows.next();
    for (at, word) in words.iter().enumerate() {
        let value = match next.take_if(|row| place(row) == at) {
            Some(row) => {
                next = rows.next();
                write(row)
            }
            None => 0,
        };
        word.store(value, Ordering::Release);
    }
}

/// The word `words` keeps for `filter`, when it was written for that row.
fn word_of(words: &[AtomicU32; FILTER_ROWS], filter: WriteFilterHandle, kept: u32) -> Option<u32> {
    let word = words.get(filter.place())?.load(Ordering::Acquire);
    (word & kept != 0 && word & GENERATION == generation_of(filter)).then_some(word)
}

/// Whether each write filter of a session holds what it filters back, a word a row. See the
/// module.
pub struct FilterVerdicts {
    words: [AtomicU32; FILTER_ROWS],
}

impl Default for FilterVerdicts {
    fn default() -> Self {
        Self::new()
    }
}

impl FilterVerdicts {
    /// No verdict written.
    pub const fn new() -> Self {
        Self {
            words: [const { AtomicU32::new(0) }; FILTER_ROWS],
        }
    }

    /// Write the word of every row of `rows`, the filters' rows in slot order
    /// (`SessionTables::kept_write_filter_rows`), `read` reading what the rest of the session
    /// says of the row, and no word where a row was let go of. Under the session's lock, before
    /// it is let go of, so a reader that finds the session held by a later holder reads at least
    /// what this wrote.
    pub fn publish<'r, Key: KeyBacking + 'r>(
        &self,
        rows: impl IntoIterator<Item = FilterRow<'r, Key>>,
        mut read: impl FnMut(&WriteFilterRow<Key>) -> RowVerdict,
    ) {
        publish_rows(&self.words, rows, |filter, row| {
            let verdict = read(row);
            let mut word = generation_of(filter) | PUBLISHED | way_bits(row);
            if verdict.holds_back {
                word |= HOLDS_BACK;
            }
            if verdict.wanted_here {
                word |= WANTED_HERE;
            }
            if row.node().is_some() {
                word |= NODE;
            }
            word
        });
    }

    /// Whether the write filter `filter` holds what it filters back, as last written: `None`
    /// where nothing was written for that row.
    pub fn holds_back(&self, filter: WriteFilterHandle) -> Option<bool> {
        word_of(&self.words, filter, PUBLISHED).map(|word| word & HOLDS_BACK != 0)
    }

    /// How a put through the write filter `filter` that `brings` what it says goes, as last
    /// written: held back, not plain on this session (a plain put of a row addressed to one node,
    /// a bare put of a row that keeps no way, a plain put a subscriber of the session wants), or
    /// as it came. `None` where nothing was written for that row.
    pub fn way(&self, filter: WriteFilterHandle, brings: PutBrings) -> Option<PutWay> {
        let word = word_of(&self.words, filter, PUBLISHED)?;
        if word & HOLDS_BACK != 0 {
            return Some(PutWay::HeldBack);
        }
        let local = match brings {
            PutBrings::Options => return Some(PutWay::Goes),
            PutBrings::Facts(destination) => destination.allows_local(),
            PutBrings::Nothing if word & NO_WAY != 0 => return Some(PutWay::NotPlain),
            PutBrings::Nothing => word & WAY_LOCAL != 0,
        };
        let plain = word & NODE == 0 && !(local && word & WANTED_HERE != 0);
        Some(if plain {
            PutWay::Goes
        } else {
            PutWay::NotPlain
        })
    }
}

/// The bits of a row's word its plain way sets: none kept, or whether the one kept admits the
/// session's own subscribers.
fn way_bits<Key: KeyBacking>(row: &WriteFilterRow<Key>) -> u32 {
    #[cfg(feature = "alloc")]
    {
        match row.plain() {
            Some(way) if way.params.destination.allows_local() => WAY_LOCAL,
            Some(_) => 0,
            None => NO_WAY,
        }
    }
    // A build without a heap keeps no plain way.
    #[cfg(not(feature = "alloc"))]
    {
        let _ = row;
        NO_WAY
    }
}

#[cfg(feature = "alloc")]
pub use ways::FilterWays;

#[cfg(feature = "alloc")]
mod ways {
    use super::*;
    use crate::publish_options::PlainPutParams;
    use crate::qos::Priority;
    use crate::sample::QosLevel;

    /// The row keeps a plain way, which the low bits hold.
    const KEPT: u32 = 1 << 15;
    /// The bits of the QoS byte a plain way may carry: priority, congestion and express, and the
    /// block-first bit (`QosLevel`); a byte with a bit past them is kept as no way.
    const QOS: u32 = 0x3F;
    const QOS_SET: u32 = 1 << 6;
    const RELIABLE: u32 = 1 << 7;
    const EXPRESS: u32 = 1 << 8;
    const PRIORITY_AT: u32 = 9;
    const DESTINATION_AT: u32 = 12;

    /// The low half of a word that keeps `params`; `None` for a QoS byte it cannot hold.
    fn way_word(params: &PlainPutParams) -> Option<u32> {
        let qos = match params.qos {
            Some(qos) if u32::from(qos.raw) & !QOS != 0 => return None,
            Some(qos) => u32::from(qos.raw) | QOS_SET,
            None => 0,
        };
        let destination = match params.destination {
            Locality::Any => 0u32,
            Locality::SessionLocal => 1,
            Locality::Remote => 2,
        };
        Some(
            KEPT | qos
                | if params.reliable { RELIABLE } else { 0 }
                | if params.express { EXPRESS } else { 0 }
                | u32::from(params.priority.wire_byte()).wrapping_shl(PRIORITY_AT)
                | destination.wrapping_shl(DESTINATION_AT),
        )
    }

    /// The plain way a word of [`way_word`] keeps.
    fn way_of(word: u32) -> Option<PlainPutParams> {
        let destination = match word.wrapping_shr(DESTINATION_AT) & 0b11 {
            0 => Locality::Any,
            1 => Locality::SessionLocal,
            2 => Locality::Remote,
            _ => return None,
        };
        Some(PlainPutParams {
            destination,
            qos: (word & QOS_SET != 0).then(|| QosLevel::from_raw((word & QOS) as u8)),
            reliable: word & RELIABLE != 0,
            express: word & EXPRESS != 0,
            priority: Priority::from_wire((word.wrapping_shr(PRIORITY_AT) & 0b111) as u8),
        })
    }

    /// The plain way each write filter of a session keeps ([`WriteFilterRow::plain`]), a word a
    /// row, written as [`FilterVerdicts`] is: what a put that brings nothing of its own and found
    /// the session held is handed to the session's next holder by.
    pub struct FilterWays {
        words: [AtomicU32; FILTER_ROWS],
    }

    impl Default for FilterWays {
        fn default() -> Self {
            Self::new()
        }
    }

    impl FilterWays {
        /// No way written.
        pub const fn new() -> Self {
            Self {
                words: [const { AtomicU32::new(0) }; FILTER_ROWS],
            }
        }

        /// Write the plain way of every row of `rows`, and none where a row keeps none or was let
        /// go of, as [`FilterVerdicts::publish`] writes.
        pub fn publish<'r, Key: KeyBacking + 'r>(
            &self,
            rows: impl IntoIterator<Item = FilterRow<'r, Key>>,
        ) {
            publish_rows(&self.words, rows, |filter, row| {
                row.plain()
                    .and_then(|way| way_word(&way.params))
                    .map_or(0, |word| generation_of(filter) | word)
            });
        }

        /// The plain way the write filter `filter` keeps, as last written: `None` where it keeps
        /// none, or nothing was written for that row.
        pub fn plain_way(&self, filter: WriteFilterHandle) -> Option<PlainPutParams> {
            way_of(word_of(&self.words, filter, KEPT)?)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Every fact of a plain way is read back as it was written, and a QoS byte with a bit
        /// past the ones a plain way carries is kept as no way. Turned red by a field packed over
        /// another, or a byte cut down to the bits the word holds.
        #[test]
        fn a_plain_ways_facts_are_read_back_as_written() {
            for destination in [Locality::Any, Locality::SessionLocal, Locality::Remote] {
                for qos in [
                    None,
                    Some(QosLevel::from_raw(0x3D)),
                    Some(QosLevel::DEFAULT),
                ] {
                    for (reliable, express) in [(true, false), (false, true)] {
                        for priority in [Priority::Control, Priority::Data, Priority::Background] {
                            let params = PlainPutParams {
                                destination,
                                qos,
                                reliable,
                                express,
                                priority,
                            };
                            let word = way_word(&params).expect("a way the word holds");
                            assert_eq!(way_of(word), Some(params));
                        }
                    }
                }
            }
            let reserved = PlainPutParams {
                destination: Locality::Any,
                qos: Some(QosLevel::from_raw(0x45)),
                reliable: true,
                express: false,
                priority: Priority::Data,
            };
            assert_eq!(way_word(&reserved), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each row's word is stored at the row's place and every other place is cleared, a row past
    /// the table is written nowhere, and `write` makes the word of each placed row once. Turned red
    /// by a walk that leaves a place no row stands at as it was, writes a row at another row's
    /// place, or makes a word for a row it does not store.
    #[test]
    fn each_rows_word_is_laid_at_its_place_and_every_other_place_cleared() {
        let words: [AtomicU32; FILTER_ROWS] = [const { AtomicU32::new(7) }; FILTER_ROWS];
        let last = FILTER_ROWS - 1;
        let rows = [(0, 10)]
            .into_iter()
            .chain((last > 0).then_some((last, 30)))
            .chain([(FILTER_ROWS, 40)]);
        let mut made = 0;
        lay_words(
            &words,
            rows,
            |&(place, _)| place,
            |(_, value)| {
                made += 1;
                value
            },
        );
        for (at, word) in words.iter().enumerate() {
            let word = word.load(Ordering::Acquire);
            let want = match at {
                0 => 10,
                at if at == last => 30,
                _ => 0,
            };
            assert_eq!(word, want, "the word at place {at}");
        }
        assert_eq!(
            made,
            if last > 0 { 2 } else { 1 },
            "a word made for each placed row"
        );
    }
}
