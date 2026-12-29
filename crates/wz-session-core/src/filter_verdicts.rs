// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The write filters' verdicts, where a put that finds its session held reads them with nothing of
//! the session taken, as zenoh-pico's put reads its filter's state before it tries its transmit
//! lock (`vendor/zenoh-pico/include/zenoh-pico/net/filtering.h` @
//! `return ctx->state == WRITE_FILTER_ACTIVE;`).
//!
//! A word a row ([`FilterVerdicts`]), written only under the session's lock by the one walk over
//! the filters' rows ([`FilterVerdicts::publish`]), which the session runs before it lets the
//! lock go whenever what a verdict is read off moved: the peers' declarations, the session's own
//! entities, the filters themselves. A walk costs the rows that stand, not the table's bound: it
//! clears only the places the walk before it wrote that no row stands at now (`Places`), as
//! zenoh-pico's walk of its filters costs the filters it holds
//! (`vendor/zenoh-pico/src/net/filtering.c` @
//! `for (_z_write_filter_registration_t *registration = session->_write_filters; registration != NULL;`). Beside the verdict the word keeps what makes a plain put of
//! the row not plain on this session, so a put reads its whole way in the one word, before it
//! takes anything ([`FilterVerdicts::way`]).
//! Each word names the generation of the row it was written for, so a word read through a handle
//! of a row since let go of answers nothing.
//!
//! Beside them, where a dropped put is handed to the next holder of the session, the plain way
//! each row keeps (`FilterWays`, with a heap): what a put that brings nothing of its own is sent
//! by. And where a put is sent with nothing of the session taken once its plan stands, the put
//! each row's plan prepared (`HeldPuts`, with a heap and the Push codec), written by the take
//! that found the plan standing and forgotten by every hold that writes the words, kept as plain
//! values under the one lock every keep and read of them takes; a session whose puts go to its
//! groups alone keeps there the put its take named for them.

use crate::atomic::{AtomicU32, Ordering};

use crate::bounded::{KeyBacking, ZeroEmpty};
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
/// The row keeps no plain way: a write that brings nothing of its own is sent the general way.
const NO_WAY: u32 = 1 << 3;
/// The row's plain way admits the session's own subscribers.
const WAY_LOCAL: u32 = 1 << 4;
/// One of the session's own subscribers wants what the row's key carries: a plain put that may
/// reach the session is the general publish's, which hands it there.
const WANTED_HERE: u32 = 1 << 5;
/// The filter holds back a write that may reach the session's own entities alone.
const SHUT_OWN: u32 = 1 << 6;
/// The filter holds back a write that may reach the peers alone.
const SHUT_PEERS: u32 = 1 << 7;

/// What a hold reads of a write filter's row off the rest of the session
/// ([`FilterVerdicts::publish`]); the row's own facts the walk reads itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowVerdict {
    /// The filter holds what it filters back on this session, by the reach its row keeps.
    pub holds_back: bool,
    /// One of the session's own subscribers wants what the row's key carries.
    pub wanted_here: bool,
    /// By the session's own entities, the filter holds a write back: what a write that states its
    /// own reach is judged by beside [`Self::shut_peers`], whatever reach the row keeps.
    pub shut_own: bool,
    /// By the peers' declarations, the filter holds a write back.
    pub shut_peers: bool,
}

/// What a put through a write filter brings of its own ([`FilterVerdicts::way`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PutBrings {
    /// Its options, which state where it may go: it is the general publish's whatever the row
    /// keeps.
    Options(Locality),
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

/// The verdict a row's `word` was written with ([`FilterVerdicts::publish`]).
fn verdict_of(word: u32) -> RowVerdict {
    RowVerdict {
        holds_back: word & HOLDS_BACK != 0,
        wanted_here: word & WANTED_HERE != 0,
        shut_own: word & SHUT_OWN != 0,
        shut_peers: word & SHUT_PEERS != 0,
    }
}

/// The generation half of `filter`'s word.
fn generation_of(filter: WriteFilterHandle) -> u32 {
    filter.to_bits().get() & GENERATION
}

/// The words of a set of the filters' places, a bit a place.
const PLACE_WORDS: usize = FILTER_ROWS.div_ceil(32);

/// The word of place `at` in a set of places, and its bit there.
fn place_bit(at: usize) -> (usize, u32) {
    (at.wrapping_shr(5), 1u32.wrapping_shl((at & 31) as u32))
}

/// A set of the filters' places, a bit a place. As the places a walk left a word other than `0`
/// at ([`publish_rows`]), the ones the next walk clears where no row stands any more: every other
/// place holds `0`, as it did when the words were made, so a walk writes the rows that stand and
/// these alone. As the places whose prepared put is kept (`HeldPuts`), the slots a read may
/// read and the ones a forget clears.
// Written by the session lock's holder alone; atomic so that a set a put reads with nothing taken
// is read whole, and so that the words beside it stay `Sync`.
struct Places([AtomicU32; PLACE_WORDS]);

impl Places {
    /// No place.
    const fn new() -> Self {
        Self([const { AtomicU32::new(0) }; PLACE_WORDS])
    }
}

#[cfg(all(feature = "alloc", feature = "codec-push"))]
impl Places {
    /// Whether place `at` is in the set, its word read with `order`.
    fn contains(&self, at: usize, order: Ordering) -> bool {
        let (word, bit) = place_bit(at);
        self.0
            .get(word)
            .is_some_and(|word| word.load(order) & bit != 0)
    }

    /// Put place `at` in the set or take it out, as `member` says, its word stored with `order`.
    /// By the set's one writer.
    fn set(&self, at: usize, member: bool, order: Ordering) {
        let (word, bit) = place_bit(at);
        if let Some(word) = self.0.get(word) {
            let was = word.load(Ordering::Relaxed);
            word.store(if member { was | bit } else { was & !bit }, order);
        }
    }

    /// No place left in the set. By the set's one writer.
    fn clear(&self) {
        for word in &self.0 {
            set_mark_word(word, 0);
        }
    }
}

/// Make the word `word` of a set of places `now`, stored only where that changes it, and answer
/// what it was. By the set's one writer. The first let-go of a session clears sets that hold
/// nothing: a store there would take the page such a set lies on, to say what it reads already.
fn set_mark_word(word: &AtomicU32, now: u32) -> u32 {
    let was = word.load(Ordering::Relaxed);
    if was != now {
        word.store(now, Ordering::Relaxed);
        #[cfg(test)]
        mark_stores::one();
    }
    was
}

/// How many words of sets of places were stored on this thread by a clear or a walk
/// ([`set_mark_word`]), which a test reads.
#[cfg(test)]
mod mark_stores {
    std::thread_local! {
        static MADE: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
    }

    /// One more.
    pub(super) fn one() {
        MADE.with(|made| made.set(made.get().wrapping_add(1)));
    }

    /// How many `path` makes.
    pub(super) fn of(path: impl FnOnce()) -> usize {
        let before = MADE.with(core::cell::Cell::get);
        path();
        MADE.with(core::cell::Cell::get).wrapping_sub(before)
    }
}

/// The word of each row of `rows` at its place, `write` making it of the row's handle and the
/// row, and `0` at each place that holds none: each word stored with release, so a reader that
/// reads a word with acquire reads what was written before it. The places are those of the rows
/// that stand and those `written` names, which it is left naming the places written now.
fn publish_rows<'r, Key: KeyBacking + 'r>(
    words: &[AtomicU32; FILTER_ROWS],
    written: &Places,
    rows: impl IntoIterator<Item = FilterRow<'r, Key>>,
    mut write: impl FnMut(WriteFilterHandle, &WriteFilterRow<Key>) -> u32,
) {
    lay_words(
        words,
        written,
        rows,
        |(filter, _)| filter.place(),
        |(filter, row)| write(filter, row),
    );
}

/// [`publish_rows`] over any rows, each at the place `place` reads of it, a later one than the row
/// before it: the rows' places written, and the places `written` names that no row stands at now
/// cleared, `written` left naming the places written now. A row past the table is written nowhere.
// The rows' order lets each word of `written` be settled as the walk leaves it, so the walk's frame
// holds one word of the places and not one for each 32 rows of the build's bound.
fn lay_words<R>(
    words: &[AtomicU32; FILTER_ROWS],
    written: &Places,
    rows: impl IntoIterator<Item = R>,
    place: impl Fn(&R) -> usize,
    mut write: impl FnMut(R) -> u32,
) {
    let (mut on, mut now) = (0usize, 0u32);
    for row in rows {
        let at = place(&row);
        let (of, bit) = place_bit(at);
        let Some(word) = words.get(at) else {
            continue;
        };
        debug_assert!(on <= of, "the rows come in the order of their places");
        while on < of {
            keep_word(words, written, on, now);
            (on, now) = (on.wrapping_add(1), 0);
        }
        let value = write(row);
        word.store(value, Ordering::Release);
        if value != 0 {
            now |= bit;
        }
    }
    keep_words(words, written, on, now);
}

/// Leave of the words `written` names in its word `on` those at the places `now` names, the rest
/// cleared, and that word naming `now`.
fn keep_word(words: &[AtomicU32; FILTER_ROWS], written: &Places, on: usize, now: u32) {
    let Some(was) = written.0.get(on) else {
        return;
    };
    let mut gone = set_mark_word(was, now) & !now;
    while gone != 0 {
        let at = on
            .wrapping_mul(32)
            .wrapping_add(gone.trailing_zeros() as usize);
        // The lowest bit set, cleared.
        gone &= gone.wrapping_sub(1);
        if let Some(word) = words.get(at) {
            word.store(0, Ordering::Release);
        }
    }
}

/// [`keep_word`] of the word `on` and of every one after it, which name no place now: of `0` and
/// `0`, every word cleared.
fn keep_words(words: &[AtomicU32; FILTER_ROWS], written: &Places, on: usize, mut now: u32) {
    for on in on..PLACE_WORDS {
        keep_word(words, written, on, now);
        now = 0;
    }
}

/// The word `words` keeps for `filter`, when it was written for that row.
fn word_of(words: &[AtomicU32; FILTER_ROWS], filter: WriteFilterHandle, kept: u32) -> Option<u32> {
    let word = words.get(filter.place())?.load(Ordering::Acquire);
    (word & kept != 0 && word & GENERATION == generation_of(filter)).then_some(word)
}

/// Whether each write filter of a session holds what it filters back, a word a row. See the
/// module. No verdict is written at zero, so the block a session's open takes zeroed holds none
/// and the open writes none (`crate::bounded::left_empty`). Laid out as declared (`repr(C)`), the
/// places before the words, so the first rows' words lie by the places that name them.
#[repr(C)]
pub struct FilterVerdicts {
    written: Places,
    words: [AtomicU32; FILTER_ROWS],
}

// SAFETY: atomic words alone, each valid at zero, where no place is named and no word is a row's
// (`PUBLISHED`); nothing of them is given back.
unsafe impl ZeroEmpty for FilterVerdicts {}

impl Default for FilterVerdicts {
    fn default() -> Self {
        Self::new()
    }
}

impl FilterVerdicts {
    /// No verdict written.
    pub const fn new() -> Self {
        Self {
            written: Places::new(),
            words: [const { AtomicU32::new(0) }; FILTER_ROWS],
        }
    }

    /// Write the word of every row of `rows`, the filters' rows in slot order
    /// (`SessionTables::kept_write_filter_rows`), `read` reading what the rest of the session
    /// says of the row, handed the verdict the row's word was last written with (`None` where
    /// none was), and no word where a row was let go of. Under the session's lock, before
    /// it is let go of, so a reader that finds the session held by a later holder reads at least
    /// what this wrote.
    pub fn publish<'r, Key: KeyBacking + 'r>(
        &self,
        rows: impl IntoIterator<Item = FilterRow<'r, Key>>,
        mut read: impl FnMut(&WriteFilterRow<Key>, Option<RowVerdict>) -> RowVerdict,
    ) {
        publish_rows(&self.words, &self.written, rows, |filter, row| {
            let before = word_of(&self.words, filter, PUBLISHED).map(verdict_of);
            let verdict = read(row, before);
            let mut word = generation_of(filter) | PUBLISHED | way_bits(row);
            if verdict.holds_back {
                word |= HOLDS_BACK;
            }
            if verdict.wanted_here {
                word |= WANTED_HERE;
            }
            if verdict.shut_own {
                word |= SHUT_OWN;
            }
            if verdict.shut_peers {
                word |= SHUT_PEERS;
            }
            word
        });
    }

    /// Clear the word of every row written, as [`Self::publish`] of no row does, with nothing of
    /// the session read: what a session that keeps no write filter leaves. Nothing is stored where
    /// none was written.
    pub fn clear(&self) {
        keep_words(&self.words, &self.written, 0, 0);
    }

    /// Whether no row's word is written: nothing [`Self::clear`] would clear. Read under the
    /// session's lock, as its one writer reads it.
    pub fn names_none(&self) -> bool {
        self.written
            .0
            .iter()
            .all(|word| word.load(Ordering::Relaxed) == 0)
    }

    /// Whether the write filter `filter` holds what it filters back, as last written: `None`
    /// where nothing was written for that row.
    pub fn holds_back(&self, filter: WriteFilterHandle) -> Option<bool> {
        word_of(&self.words, filter, PUBLISHED).map(|word| word & HOLDS_BACK != 0)
    }

    /// How a put through the write filter `filter` that `brings` what it says goes, as last
    /// written: held back, not plain on this session (a bare put of a row that keeps no way, a
    /// plain put a subscriber of the session wants), or as it came. `None` where nothing was written for that row.
    ///
    /// A put that states where it may go is held back by that reach, whatever reach the row keeps
    /// (the word's two halves, [`RowVerdict::shut_own`] and [`RowVerdict::shut_peers`]): its
    /// entity's reach may change between the read that made the put and this one, and the put is
    /// then judged wholly by the reach it was made with. A bare put goes by the row's way, which
    /// was worked out from the row's reach, and is judged by it.
    pub fn way(&self, filter: WriteFilterHandle, brings: PutBrings) -> Option<PutWay> {
        let word = word_of(&self.words, filter, PUBLISHED)?;
        let local = match brings {
            PutBrings::Options(destination) | PutBrings::Facts(destination) => {
                if shut_for(word, destination) {
                    return Some(PutWay::HeldBack);
                }
                if matches!(brings, PutBrings::Options(_)) {
                    return Some(PutWay::Goes);
                }
                destination.allows_local()
            }
            PutBrings::Nothing if word & HOLDS_BACK != 0 => return Some(PutWay::HeldBack),
            PutBrings::Nothing if word & NO_WAY != 0 => return Some(PutWay::NotPlain),
            PutBrings::Nothing => word & WAY_LOCAL != 0,
        };
        Some(if local && word & WANTED_HERE != 0 {
            PutWay::NotPlain
        } else {
            PutWay::Goes
        })
    }
}

/// Whether the filter whose word is `word` holds back a write that may go where `destination`
/// says: open where one half the destination admits is open. In a build whose rows keep no
/// column for the peers ([`crate::session_tables::WRITE_FILTERS_KEEP_PEERS`]) every filter counts
/// the peers, as its row does.
fn shut_for(word: u32, destination: Locality) -> bool {
    let own = destination.allows_local() && word & SHUT_OWN == 0;
    let peers = (!crate::session_tables::WRITE_FILTERS_KEEP_PEERS || destination.allows_remote())
        && word & SHUT_PEERS == 0;
    !(own || peers)
}

/// The bits of a row's word its plain way sets: none kept, or whether the one kept admits the
/// session's own subscribers.
fn way_bits<Key: KeyBacking>(row: &WriteFilterRow<Key>) -> u32 {
    #[cfg(feature = "alloc")]
    {
        match row.plain_params() {
            Some(params) if params.destination.allows_local() => WAY_LOCAL,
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
                | if params.send.reliable { RELIABLE } else { 0 }
                | if params.send.express { EXPRESS } else { 0 }
                | u32::from(params.send.priority.wire_byte()).wrapping_shl(PRIORITY_AT)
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
            send: crate::publish_options::SendAs {
                reliable: word & RELIABLE != 0,
                express: word & EXPRESS != 0,
                priority: Priority::from_wire((word.wrapping_shr(PRIORITY_AT) & 0b111) as u8),
            },
        })
    }

    /// The plain way each write filter of a session keeps ([`WriteFilterRow::plain`]), a word a
    /// row, written as [`FilterVerdicts`] is: what a put that brings nothing of its own and found
    /// the session held is handed to the session's next holder by.
    #[repr(C)]
    pub struct FilterWays {
        written: Places,
        words: [AtomicU32; FILTER_ROWS],
    }

    // SAFETY: as `FilterVerdicts`': a word of zero states no way.
    unsafe impl ZeroEmpty for FilterWays {}

    impl Default for FilterWays {
        fn default() -> Self {
            Self::new()
        }
    }

    impl FilterWays {
        /// No way written.
        pub const fn new() -> Self {
            Self {
                written: Places::new(),
                words: [const { AtomicU32::new(0) }; FILTER_ROWS],
            }
        }

        /// Write the plain way of every row of `rows`, and none where a row keeps none or was let
        /// go of, as [`FilterVerdicts::publish`] writes.
        pub fn publish<'r, Key: KeyBacking + 'r>(
            &self,
            rows: impl IntoIterator<Item = FilterRow<'r, Key>>,
        ) {
            publish_rows(&self.words, &self.written, rows, |filter, row| {
                row.plain_params()
                    .and_then(|params| way_word(&params))
                    .map_or(0, |word| generation_of(filter) | word)
            });
        }

        /// Clear every way written, as [`FilterVerdicts::clear`] clears the verdicts.
        pub fn clear(&self) {
            super::keep_words(&self.words, &self.written, 0, 0);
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
                                send: crate::publish_options::SendAs {
                                    reliable,
                                    express,
                                    priority,
                                },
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
                send: crate::publish_options::SendAs {
                    reliable: true,
                    express: false,
                    priority: Priority::Data,
                },
            };
            assert_eq!(way_word(&reserved), None);
        }
    }
}

#[cfg(all(feature = "alloc", feature = "codec-push"))]
mod held;
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub use held::{HeldPuts, Kept, PutPlaces, PutSlots};
#[cfg(test)]
mod tests {
    use super::*;

    /// A walk of no rows and a clear store no word of a set that holds no place, and store the one
    /// word that changes of a set that holds one. Turned red by `set_mark_word` storing a word as
    /// it reads it, which took a page of a session's image at its open.
    #[test]
    fn a_set_of_no_place_is_cleared_with_no_store() {
        let words: [AtomicU32; FILTER_ROWS] = [const { AtomicU32::new(0) }; FILTER_ROWS];
        let written = Places::new();
        let lay = |rows: &[(usize, u32)]| {
            mark_stores::of(|| {
                lay_words(
                    &words,
                    &written,
                    rows.iter().copied(),
                    |&(place, _)| place,
                    |(_, value)| value,
                );
            })
        };
        assert_eq!(lay(&[]), 0, "no place, none before");
        assert_eq!(lay(&[(0, 5)]), 1, "CONTROL: a place put in is stored");
        assert_eq!(lay(&[(0, 6)]), 0, "the set stands");
        assert_eq!(lay(&[]), 1, "the place is taken out");
        #[cfg(all(feature = "alloc", feature = "codec-push"))]
        {
            assert_eq!(mark_stores::of(|| written.clear()), 0);
            lay(&[(0, 5)]);
            assert_eq!(mark_stores::of(|| written.clear()), 1);
            assert_eq!(written.0[0].load(Ordering::Relaxed), 0);
        }
    }

    /// The walk settles each word of the places as it leaves it: a row left out of a word between two
    /// that rows stand in has its word cleared and its place unnamed, and so has one of a word past the
    /// last row's. The CONTROL is the rows that stand, whose words and places are as written. Turned
    /// red by a walk that skips a word no row stands in, or stops at the last row's.
    #[test]
    fn a_place_left_in_a_word_no_row_stands_in_is_cleared() {
        const STEP: usize = 32;
        // A build of fewer filters has no word between two others.
        if FILTER_ROWS <= 3 * STEP {
            return;
        }
        let words: [AtomicU32; FILTER_ROWS] = [const { AtomicU32::new(0) }; FILTER_ROWS];
        let written = Places::new();
        let lay = |rows: &[usize]| {
            lay_words(
                &words,
                &written,
                rows.iter().copied(),
                |&at| at,
                |at| at as u32 + 1,
            );
        };
        lay(&[0, STEP, 2 * STEP, 3 * STEP]);
        lay(&[0, 2 * STEP]);
        for at in [0, STEP, 2 * STEP, 3 * STEP] {
            let stands = at == 0 || at == 2 * STEP;
            let want = if stands { at as u32 + 1 } else { 0 };
            assert_eq!(words[at].load(Ordering::Relaxed), want, "place {at}");
            assert_eq!(
                written.0[at / STEP].load(Ordering::Relaxed),
                u32::from(stands),
                "the word that names place {at}"
            );
        }
    }

    /// Clearing the verdicts leaves no word of a row and no place named, and stores no set word
    /// where none was written: `names_none` says before each whether any was. The CONTROL is the
    /// verdict read back before. Turned red by a clear that leaves a word (`keep_words`), one that
    /// writes a set that names no place, or a `names_none` that reads the first places alone.
    #[test]
    fn cleared_verdicts_name_no_row() {
        let verdicts = FilterVerdicts::new();
        assert!(verdicts.names_none());
        assert_eq!(mark_stores::of(|| verdicts.clear()), 0, "none was written");
        let at = FILTER_ROWS - 1;
        lay_words(
            &verdicts.words,
            &verdicts.written,
            [at],
            |&at| at,
            |_| PUBLISHED | HOLDS_BACK,
        );
        assert_eq!(
            verdicts.words[at].load(Ordering::Relaxed),
            PUBLISHED | HOLDS_BACK,
            "CONTROL"
        );
        assert!(!verdicts.names_none(), "the last place is named");
        assert_eq!(mark_stores::of(|| verdicts.clear()), 1);
        assert_eq!(verdicts.words[at].load(Ordering::Relaxed), 0);
        assert!(verdicts.names_none());
    }

    /// Each row's word is stored at the row's place, a row past the table is written nowhere, and
    /// `write` makes the word of each placed row once; the next walk clears the places the one
    /// before it wrote that no row stands at now, and touches no place neither walk wrote. Turned
    /// red by a walk that leaves a place it wrote before as it was, writes a row at another row's
    /// place, makes a word for a row it does not store, or writes every place of the bound.
    #[test]
    fn each_rows_word_is_laid_at_its_place_and_a_place_left_is_cleared() {
        let words: [AtomicU32; FILTER_ROWS] = [const { AtomicU32::new(0) }; FILTER_ROWS];
        let written = Places::new();
        let last = FILTER_ROWS - 1;
        let lay = |rows: &[(usize, u32)]| {
            let mut made = 0;
            lay_words(
                &words,
                &written,
                rows.iter().copied(),
                |&(place, _)| place,
                |(_, value)| {
                    made += 1;
                    value
                },
            );
            made
        };
        let first: &[(usize, u32)] = if last > 0 {
            &[(0, 10), (last, 30), (FILTER_ROWS, 40)]
        } else {
            &[(0, 10), (FILTER_ROWS, 40)]
        };
        let made = lay(first);
        for (at, word) in words.iter().enumerate() {
            let want = match at {
                0 => 10,
                at if at == last => 30,
                _ => 0,
            };
            assert_eq!(word.load(Ordering::Acquire), want, "the word at place {at}");
        }
        assert_eq!(made, first.len() - 1, "a word made for each placed row");

        if last > 1 {
            // A place no walk wrote is not the walk's to clear.
            let unwritten = 1;
            words[unwritten].store(7, Ordering::Relaxed);
            assert_eq!(lay(&[(last, 31)]), 1, "a word made for the one row");
            assert_eq!(
                words[0].load(Ordering::Acquire),
                0,
                "the place left is cleared"
            );
            assert_eq!(
                words[last].load(Ordering::Acquire),
                31,
                "the row that stands"
            );
            assert_eq!(
                words[unwritten].load(Ordering::Acquire),
                7,
                "a place neither walk wrote is untouched"
            );
        }
    }
}
