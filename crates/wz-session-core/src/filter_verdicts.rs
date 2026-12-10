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
//! by. And where a put is sent with nothing of the session taken once its plan stands, the put
//! each row's plan prepared (`PreparedPuts`, with a heap and the Push codec), written by the take
//! that found the plan standing and forgotten by every hold that writes the words; a session whose
//! puts go to its groups alone keeps there the put its take named for them.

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
    pub(super) fn way_word(params: &PlainPutParams) -> Option<u32> {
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
    pub(super) fn way_of(word: u32) -> Option<PlainPutParams> {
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

#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub use prepared::{PreparedGroupPut, PreparedPut, PreparedPuts};

#[cfg(all(feature = "alloc", feature = "codec-push"))]
mod prepared {
    use core::sync::atomic::{fence, AtomicPtr, AtomicUsize};

    use super::ways::{way_of, way_word};
    use super::*;
    use crate::handed::FaceSlots;
    use crate::lent_push::PutHead;
    use crate::named_key::NamedKey;
    use crate::publish_options::PlainPutParams;

    /// One row's prepared put, written by one writer at a time, under the session's lock, and read
    /// by any put with nothing taken. `seq` is odd while a write is under way and moves by two
    /// with each write, so a read that finds it even and unmoved across its reads of the other
    /// words read them all of one write. `WORDS` is the words of a set of the session's faces.
    struct Slot<const WORDS: usize> {
        seq: AtomicU32,
        /// The word of the handle of the row the put was kept for
        /// ([`crate::slot_map::Handle::to_bits`]), zero for none.
        filter: AtomicU32,
        /// The facts the put is sent from, as a plain way's word keeps them.
        way: AtomicU32,
        /// The Put's head ([`PutHead::to_words`]).
        head: [AtomicU32; 3],
        /// The faces the take that kept it reached (`FaceSlots`): its mark, its low half first,
        /// whether it stands for every face, and its words, each its low half first.
        as_of: [AtomicU32; 2],
        every: AtomicU32,
        faces: [[AtomicU32; 2]; WORDS],
        /// The text of the row's key, where the session's key arena keeps it.
        key: AtomicPtr<u8>,
        key_len: AtomicUsize,
        /// Zero for a put of the faces, written from the head; for a put of the groups,
        /// [`GROUP_KEPT`] and the declaration the key is named by, the head's words unread.
        group: AtomicU32,
    }

    /// The mark of a slot that keeps a put of the groups ([`PreparedPuts::keep_group`]).
    const GROUP_KEPT: u32 = 1 << 31;

    /// `word` as the two words a slot keeps it in, its low half first.
    fn halves(word: u64) -> [u32; 2] {
        [word as u32, word.wrapping_shr(32) as u32]
    }

    /// The word a slot keeps in `halves`, read.
    fn whole(halves: &[AtomicU32; 2]) -> u64 {
        let [low, high] = halves;
        u64::from(low.load(Ordering::Relaxed))
            | u64::from(high.load(Ordering::Relaxed)).wrapping_shl(32)
    }

    impl<const WORDS: usize> Slot<WORDS> {
        /// No put kept.
        const fn new() -> Self {
            Self {
                seq: AtomicU32::new(0),
                filter: AtomicU32::new(0),
                way: AtomicU32::new(0),
                head: [const { AtomicU32::new(0) }; 3],
                as_of: [const { AtomicU32::new(0) }; 2],
                every: AtomicU32::new(0),
                faces: [const { [const { AtomicU32::new(0) }; 2] }; WORDS],
                key: AtomicPtr::new(core::ptr::null_mut()),
                key_len: AtomicUsize::new(0),
                group: AtomicU32::new(0),
            }
        }

        /// Write the slot as `write` does, as one write a read sees whole or not at all: the odd
        /// count is ordered ahead of every word `write` stores, and each of them ahead of the
        /// even count after it.
        fn write(&self, write: impl FnOnce(&Self)) {
            let seq = self.seq.load(Ordering::Relaxed);
            self.seq.store(seq.wrapping_add(1), Ordering::Relaxed);
            fence(Ordering::Release);
            write(self);
            self.seq.store(seq.wrapping_add(2), Ordering::Release);
        }
    }

    /// A plain put of a write filter's way as the take that found its plan standing prepared it
    /// ([`PreparedPuts::read`]): its key named by the head's declaration alone, as the plan
    /// names it, the head, the facts it is sent from, and the faces that take reached, which the
    /// put goes to.
    #[derive(Clone, Copy)]
    pub struct PreparedPut<'k, const WORDS: usize> {
        key: NamedKey<'k>,
        head: PutHead,
        params: PlainPutParams,
        reached: FaceSlots<WORDS>,
    }

    impl<'k, const WORDS: usize> PreparedPut<'k, WORDS> {
        /// The filter's key, named by the declaration the head was written for.
        pub fn key(&self) -> NamedKey<'k> {
            self.key
        }

        /// The Put's head.
        pub fn head(&self) -> PutHead {
            self.head
        }

        /// The facts the Put is sent from.
        pub fn params(&self) -> PlainPutParams {
            self.params
        }

        /// The faces the take that kept it reached.
        pub fn reached(&self) -> &FaceSlots<WORDS> {
            &self.reached
        }
    }

    /// The put each write filter's plan prepared, a slot a row: kept by the take that found the
    /// plan standing ([`Self::keep`]) and read by the puts after it with nothing of the session
    /// taken ([`Self::read`]), until a hold that writes the verdicts forgets every one
    /// ([`Self::forget_all`]).
    pub struct PreparedPuts<const WORDS: usize> {
        slots: [Slot<WORDS>; FILTER_ROWS],
    }

    impl<const WORDS: usize> Default for PreparedPuts<WORDS> {
        fn default() -> Self {
            Self::new()
        }
    }

    impl<const WORDS: usize> PreparedPuts<WORDS> {
        /// No put kept.
        pub const fn new() -> Self {
            Self {
                slots: [const { Slot::new() }; FILTER_ROWS],
            }
        }

        /// Keep the put of write filter `filter`'s plan: on `key`, the text of the filter's key
        /// in the session's key arena, written from `head` and sent from `params`, as the take
        /// that found the plan standing reached the faces `reached`, which it goes to. Under the
        /// session's lock. Facts a plain way's word cannot hold are kept as no put.
        pub fn keep(
            &self,
            filter: WriteFilterHandle,
            key: &str,
            head: PutHead,
            params: PlainPutParams,
            reached: &FaceSlots<WORDS>,
        ) {
            let Some(slot) = self.slots.get(filter.place()) else {
                return;
            };
            let way = way_word(&params);
            slot.write(|slot| {
                let Some(way) = way else {
                    slot.filter.store(0, Ordering::Relaxed);
                    return;
                };
                slot.filter.store(filter.to_bits().get(), Ordering::Relaxed);
                slot.way.store(way, Ordering::Relaxed);
                for (at, word) in slot.head.iter().zip(head.to_words()) {
                    at.store(word, Ordering::Relaxed);
                }
                let as_of = reached.as_of();
                for (at, half) in slot.as_of.iter().zip(halves(as_of)) {
                    at.store(half, Ordering::Relaxed);
                }
                slot.every
                    .store(u32::from(reached.is_every()), Ordering::Relaxed);
                for (at, word) in slot.faces.iter().zip(reached.to_words()) {
                    for (half_at, half) in at.iter().zip(halves(word)) {
                        half_at.store(half, Ordering::Relaxed);
                    }
                }
                slot.key.store(key.as_ptr().cast_mut(), Ordering::Relaxed);
                slot.key_len.store(key.len(), Ordering::Relaxed);
                slot.group.store(0, Ordering::Relaxed);
            });
        }

        /// Keep the put of write filter `filter` on a session whose puts go to its groups alone:
        /// on `key`, the text of the filter's key in the session's key arena, named for the
        /// groups by the declaration `mapping_id` (`0` for the literal key) and sent from
        /// `params`, as a take found it sent to every group. Under the session's lock. Facts a
        /// plain way's word cannot hold are kept as no put.
        pub fn keep_group(
            &self,
            filter: WriteFilterHandle,
            key: &str,
            mapping_id: crate::wire_id::ExprId,
            params: PlainPutParams,
        ) {
            let Some(slot) = self.slots.get(filter.place()) else {
                return;
            };
            let way = way_word(&params);
            slot.write(|slot| {
                let Some(way) = way else {
                    slot.filter.store(0, Ordering::Relaxed);
                    return;
                };
                slot.filter.store(filter.to_bits().get(), Ordering::Relaxed);
                slot.way.store(way, Ordering::Relaxed);
                slot.key.store(key.as_ptr().cast_mut(), Ordering::Relaxed);
                slot.key_len.store(key.len(), Ordering::Relaxed);
                slot.group
                    .store(GROUP_KEPT | u32::from(mapping_id), Ordering::Relaxed);
            });
        }

        /// Forget every put kept: what a plan stands on, a row's way or its node, or a verdict
        /// moved. Under the session's lock, before it is let go of, so a put that finds the
        /// session held by a later holder reads none of what this hold moved.
        pub fn forget_all(&self) {
            for slot in &self.slots {
                // The lock's holder is the one writer, and reads its own last write.
                if slot.filter.load(Ordering::Relaxed) != 0 {
                    slot.write(|slot| slot.filter.store(0, Ordering::Relaxed));
                }
            }
        }

        /// The put kept for the row `filter` names, read with nothing of the session taken:
        /// `None` where none is kept for that row, one was forgotten since, or a write of the
        /// slot is under way.
        ///
        /// # Safety
        /// The row `filter` names stands for `'k`: the text its put was kept on lies in the
        /// session's key arena, unmoved while the row stands. A put of the row's own entity holds
        /// this, as the entity's owner, the one that lets the row go, cannot while its put runs.
        pub unsafe fn read<'k>(&self, filter: WriteFilterHandle) -> Option<PreparedPut<'k, WORDS>> {
            let slot = self.slots.get(filter.place())?;
            let seq = slot.seq.load(Ordering::Acquire);
            if seq & 1 != 0 {
                return None;
            }
            let kept = slot.filter.load(Ordering::Relaxed);
            let way = slot.way.load(Ordering::Relaxed);
            let [h0, h1, h2] = &slot.head;
            let head = [
                h0.load(Ordering::Relaxed),
                h1.load(Ordering::Relaxed),
                h2.load(Ordering::Relaxed),
            ];
            let as_of = whole(&slot.as_of);
            let every = slot.every.load(Ordering::Relaxed) != 0;
            let mut faces = [0u64; WORDS];
            for (word, at) in faces.iter_mut().zip(&slot.faces) {
                *word = whole(at);
            }
            let key = slot.key.load(Ordering::Relaxed);
            let key_len = slot.key_len.load(Ordering::Relaxed);
            let group = slot.group.load(Ordering::Relaxed);
            fence(Ordering::Acquire);
            if slot.seq.load(Ordering::Relaxed) != seq
                || kept != filter.to_bits().get()
                || group != 0
            {
                return None;
            }
            let params = way_of(way)?;
            let head = PutHead::from_words(head)?;
            // SAFETY: the words are of one write, which kept the text of the row `filter` names,
            // a `&str` and so UTF-8, and the caller's contract keeps it where it lay for `'k`.
            let text: &'k str = unsafe {
                core::str::from_utf8_unchecked(core::slice::from_raw_parts(key, key_len))
            };
            Some(PreparedPut {
                key: NamedKey::by_head(text, &head)?,
                head,
                params,
                reached: FaceSlots::of_words(as_of, every, faces),
            })
        }

        /// The put of the groups kept for the row `filter` names ([`Self::keep_group`]), read
        /// with nothing of the session taken: `None` where none is kept for that row, the one kept
        /// is a put of the faces, one was forgotten since, or a write of the slot is under way.
        ///
        /// # Safety
        /// As for [`Self::read`].
        pub unsafe fn read_group<'k>(
            &self,
            filter: WriteFilterHandle,
        ) -> Option<PreparedGroupPut<'k>> {
            let slot = self.slots.get(filter.place())?;
            let seq = slot.seq.load(Ordering::Acquire);
            if seq & 1 != 0 {
                return None;
            }
            let kept = slot.filter.load(Ordering::Relaxed);
            let way = slot.way.load(Ordering::Relaxed);
            let key = slot.key.load(Ordering::Relaxed);
            let key_len = slot.key_len.load(Ordering::Relaxed);
            let group = slot.group.load(Ordering::Relaxed);
            fence(Ordering::Acquire);
            if slot.seq.load(Ordering::Relaxed) != seq
                || kept != filter.to_bits().get()
                || group & GROUP_KEPT == 0
            {
                return None;
            }
            let params = way_of(way)?;
            // SAFETY: as in `Self::read`: one write's words, the text of the row `filter` names.
            let key: &'k str = unsafe {
                core::str::from_utf8_unchecked(core::slice::from_raw_parts(key, key_len))
            };
            Some(PreparedGroupPut {
                key,
                mapping_id: (group & !GROUP_KEPT) as crate::wire_id::ExprId,
                params,
            })
        }
    }

    /// A plain put of a write filter's way on a session whose puts go to its groups alone, as the
    /// take that sent it to every group named it ([`PreparedPuts::read_group`]): the filter's key,
    /// the declaration the groups are told it by, and the facts it is sent from.
    #[derive(Clone, Copy, Debug)]
    pub struct PreparedGroupPut<'k> {
        key: &'k str,
        mapping_id: crate::wire_id::ExprId,
        params: PlainPutParams,
    }

    impl<'k> PreparedGroupPut<'k> {
        /// The text of the filter's key.
        pub fn key(&self) -> &'k str {
            self.key
        }

        /// The declaration the key is named by, `0` for the literal key.
        pub fn mapping_id(&self) -> crate::wire_id::ExprId {
            self.mapping_id
        }

        /// The facts the Put is sent from.
        pub fn params(&self) -> PlainPutParams {
            self.params
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::qos::Priority;
        use crate::sample::QosLevel;
        use core::num::NonZeroU32;

        /// The handle of the row at the first place, taken at `generation`.
        fn handle(generation: u32) -> WriteFilterHandle {
            WriteFilterHandle::from_bits(
                NonZeroU32::new(generation.wrapping_shl(16) | 1).expect("an index of one"),
            )
            .expect("a handle's word")
        }

        fn params(qos: Option<QosLevel>) -> PlainPutParams {
            PlainPutParams {
                destination: Locality::Remote,
                qos,
                reliable: true,
                express: false,
                priority: Priority::Data,
            }
        }

        fn head(id: crate::wire_id::ExprId) -> PutHead {
            PutHead::new(id, QosLevel::DEFAULT).expect("a head of a declared key")
        }

        /// The words of a set of faces in these tests: two, so a place of the second is kept too.
        const WORDS: usize = 2;

        /// The faces a take read at the mark `as_of` reached: the places `at`.
        fn reached(as_of: u64, at: &[usize]) -> FaceSlots<WORDS> {
            let mut set = FaceSlots::none(as_of);
            for place in at {
                set.insert(*place);
            }
            set
        }

        /// A head is read back from its words as it was written, and words no head writes are
        /// no head. Turned red by a field packed over another (`PutHead::to_words`).
        #[test]
        fn a_heads_words_are_read_back_as_the_head() {
            for id in [1, 7, 0x1234, u16::MAX] {
                let written = head(id);
                assert_eq!(PutHead::from_words(written.to_words()), Some(written));
            }
            let [low, high, _] = head(7).to_words();
            assert_eq!(
                PutHead::from_words([low, high, 0x0007_0009]),
                None,
                "a length past the room"
            );
            assert_eq!(
                PutHead::from_words([low, high, 0x0000_0003]),
                None,
                "the literal key's declaration"
            );
        }

        /// A kept put is read back through its row's handle as the take kept it: its key's text
        /// named by the head's declaration, the head, the facts and the faces the take reached,
        /// their mark and their places of either word. A handle of the slot's other generation
        /// reads none, nor does any after every put was forgotten, until a take keeps one again;
        /// facts a way's word cannot hold are kept as none. Turned red by a read that does not
        /// compare the row's handle, a forget that leaves a slot, or a field read back from
        /// another's word.
        #[test]
        fn a_kept_put_is_read_through_its_own_handle_until_forgotten() {
            let puts = PreparedPuts::<WORDS>::new();
            let row = handle(3);
            let key = "demo/prepared";
            // SAFETY: `key` outlives every read.
            let read = |filter| unsafe { puts.read(filter) };
            assert!(read(row).is_none(), "nothing kept yet");

            let faces = reached((5u64 << 32) | 9, &[0, 64 + 3]);
            puts.keep(row, key, head(7), params(None), &faces);
            let put = read(row).expect("the put kept");
            assert_eq!(put.key().text(), key);
            assert!(put.head().names(put.key().wire()), "named by the head");
            assert_eq!(put.head(), head(7));
            assert_eq!(put.params(), params(None));
            assert!(
                *put.reached() == faces,
                "both halves of the mark, both words"
            );
            assert!(put.reached().names(67, 1) && !put.reached().names(1, 1));
            assert!(
                read(handle(4)).is_none(),
                "a later row at the same place reads none"
            );

            puts.forget_all();
            assert!(read(row).is_none(), "forgotten");
            puts.keep(
                row,
                key,
                head(9),
                params(Some(QosLevel::DEFAULT)),
                &reached(11, &[1]),
            );
            let again = read(row).expect("CONTROL: kept again");
            assert_eq!(again.head(), head(9));
            assert!(
                *again.reached() == reached(11, &[1]),
                "the later take's faces"
            );

            puts.keep(
                row,
                key,
                head(7),
                params(Some(QosLevel::from_raw(0x45))),
                &reached(12, &[0]),
            );
            assert!(read(row).is_none(), "a way the word cannot hold is no put");
        }

        /// A put of the groups is read back through its row's handle as the take kept it: the
        /// key's text, the declaration it is named by and the facts. It is no put of the faces,
        /// a put of the faces kept after it is none of the groups, and it is forgotten with every
        /// other. Turned red by a read of either form that does not tell the forms apart
        /// (`PreparedPuts::read`, `PreparedPuts::read_group`), a keep of the faces that leaves a
        /// group's mark, or a declaration read back from another word.
        #[test]
        fn a_kept_group_put_is_read_as_the_groups_alone_until_forgotten() {
            let puts = PreparedPuts::<WORDS>::new();
            let row = handle(2);
            let key = "demo/group/prepared";
            // SAFETY: `key` outlives every read.
            let faces = |filter| unsafe { puts.read(filter) };
            // SAFETY: as above.
            let groups = |filter| unsafe { puts.read_group(filter) };
            assert!(groups(row).is_none(), "nothing kept yet");

            puts.keep_group(row, key, 9, params(None));
            let put = groups(row).expect("the put of the groups kept");
            assert_eq!(
                (put.key(), put.mapping_id(), put.params()),
                (key, 9, params(None))
            );
            assert!(
                faces(row).is_none(),
                "a put of the groups is no put of the faces"
            );
            assert!(
                groups(handle(3)).is_none(),
                "a later row at the same place reads none"
            );
            puts.keep_group(row, key, 0, params(Some(QosLevel::DEFAULT)));
            assert_eq!(
                groups(row).map(|put| put.mapping_id()),
                Some(0),
                "the literal key"
            );

            puts.keep(row, key, head(7), params(None), &reached(3, &[0]));
            assert!(
                groups(row).is_none(),
                "a put of the faces is none of the groups"
            );
            assert!(
                faces(row).is_some(),
                "CONTROL: the put of the faces is read"
            );

            puts.keep_group(row, key, 9, params(None));
            puts.forget_all();
            assert!(groups(row).is_none(), "forgotten");
            puts.keep_group(row, key, 9, params(Some(QosLevel::from_raw(0x45))));
            assert!(
                groups(row).is_none(),
                "a way the word cannot hold is no put"
            );
        }

        /// A reader on another thread that reads a row's put while the lock's holder keeps two
        /// puts by turns and forgets them reads one write's head and faces together, or none,
        /// never a head of one with the faces of the other. Turned red by a read that does not
        /// check the count around its words (`PreparedPuts::read`), or a write that moves no
        /// count (`Slot::write`).
        #[test]
        fn a_put_read_while_it_is_kept_again_is_of_one_write_or_none() {
            use std::sync::atomic::AtomicBool;
            let puts = PreparedPuts::<WORDS>::new();
            let row = handle(1);
            let key = "demo/torn";
            let done = AtomicBool::new(false);
            let (first, second) = ((7, reached(1u64 << 40, &[1])), (9, reached(3, &[64 + 2])));
            puts.keep(row, key, head(first.0), params(None), &first.1);
            std::thread::scope(|scope| {
                let reader = scope.spawn(|| {
                    let mut read = 0u32;
                    while !done.load(Ordering::Acquire) {
                        // SAFETY: `key` outlives the scope.
                        if let Some(put) = unsafe { puts.read(row) } {
                            let id = put.head().id();
                            let faces = *put.reached();
                            assert!(
                                (id, faces) == first || (id, faces) == second,
                                "a head and faces of two writes: head {id}, mark {}",
                                faces.as_of()
                            );
                            read += 1;
                        }
                    }
                    read
                });
                for turn in 0..20_000u32 {
                    let (id, faces) = if turn % 2 == 0 { second } else { first };
                    puts.keep(row, key, head(id), params(None), &faces);
                    if turn % 7 == 0 {
                        puts.forget_all();
                    }
                }
                done.store(true, Ordering::Release);
                let read = reader.join().expect("every read was of one write");
                assert!(read > 0, "CONTROL: the reader read a put");
            });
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
