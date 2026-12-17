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
//! each row's plan prepared (`PreparedPuts`, with a heap and the Push codec), written by the take
//! that found the plan standing and forgotten by every hold that writes the words; a session whose
//! puts go to its groups alone keeps there the put its take named for them. Where every send of the
//! session is made under one lock, they are kept as plain values under it ([`HeldPuts`]).

use crate::atomic::{AtomicU32, Ordering};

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
/// these alone. As the places whose prepared put was made or is kept (`PreparedPuts`), the slots a
/// read may read and the ones a forget clears.
// Written by the session lock's holder alone; atomic so that a set a put reads with nothing taken
// is read whole, and so that the words beside it stay `Sync`.
struct Places([AtomicU32; PLACE_WORDS]);

impl Places {
    /// No place.
    const fn new() -> Self {
        Self([const { AtomicU32::new(0) }; PLACE_WORDS])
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

    /// No place left in the set. By the set's one writer.
    fn clear(&self) {
        for word in &self.0 {
            word.store(0, Ordering::Relaxed);
        }
    }

    /// Each place in the set, in order, the set left empty. By the set's one writer.
    fn drain(&self, mut each: impl FnMut(usize)) {
        let mut base = 0usize;
        for word in &self.0 {
            let mut left = word.load(Ordering::Relaxed);
            if left != 0 {
                word.store(0, Ordering::Relaxed);
            }
            while left != 0 {
                each(base.wrapping_add(left.trailing_zeros() as usize));
                // The lowest bit set, cleared.
                left &= left.wrapping_sub(1);
            }
            base = base.wrapping_add(32);
        }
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

/// [`publish_rows`] over any rows, each at the place `place` reads of it: the rows' places written,
/// and the places `written` names that no row stands at now cleared, `written` left naming the
/// places written now. A row past the table is written nowhere.
fn lay_words<R>(
    words: &[AtomicU32; FILTER_ROWS],
    written: &Places,
    rows: impl IntoIterator<Item = R>,
    place: impl Fn(&R) -> usize,
    mut write: impl FnMut(R) -> u32,
) {
    let mut now = [0u32; PLACE_WORDS];
    for row in rows {
        let at = place(&row);
        let (bits, bit) = place_bit(at);
        let (Some(word), Some(bits)) = (words.get(at), now.get_mut(bits)) else {
            continue;
        };
        let value = write(row);
        word.store(value, Ordering::Release);
        if value != 0 {
            *bits |= bit;
        }
    }
    let mut base = 0usize;
    for (was, now) in written.0.iter().zip(now) {
        let mut gone = was.load(Ordering::Relaxed) & !now;
        was.store(now, Ordering::Relaxed);
        while gone != 0 {
            let at = base.wrapping_add(gone.trailing_zeros() as usize);
            // The lowest bit set, cleared.
            gone &= gone.wrapping_sub(1);
            if let Some(word) = words.get(at) {
                word.store(0, Ordering::Release);
            }
        }
        base = base.wrapping_add(32);
    }
}

/// The word of the place `at` alone, `word` (`0` where no row stands there now), stored with
/// release as [`lay_words`] stores each, and `written` left naming the place where it is not `0`:
/// the other places' words left as they were.
fn lay_word(words: &[AtomicU32; FILTER_ROWS], written: &Places, at: usize, word: u32) {
    let Some(slot) = words.get(at) else {
        return;
    };
    slot.store(word, Ordering::Release);
    written.set(at, word != 0, Ordering::Relaxed);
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
    written: Places,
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
            written: Places::new(),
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
        publish_rows(&self.words, &self.written, rows, |filter, row| {
            verdict_word(filter, row, read(row))
        });
    }

    /// Write the word of the row at place `at` alone, `row` the one that stands there now, as
    /// [`Self::publish`] writes each, and no word where none stands: what a write that moved that
    /// row's verdict alone publishes, the other rows' words left as they were.
    pub fn publish_at<'r, Key: KeyBacking + 'r>(
        &self,
        at: usize,
        row: Option<FilterRow<'r, Key>>,
        read: impl FnOnce(&WriteFilterRow<Key>) -> RowVerdict,
    ) {
        let word = row.map_or(0, |(filter, row)| verdict_word(filter, row, read(row)));
        lay_word(&self.words, &self.written, at, word);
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
        let plain = word & NODE == 0 && !(local && word & WANTED_HERE != 0);
        Some(if plain {
            PutWay::Goes
        } else {
            PutWay::NotPlain
        })
    }
}

/// The word of write filter `filter`'s row `row` as `verdict` judges it: the one shape of the word
/// a put reads ([`FilterVerdicts::way`]).
fn verdict_word<Key: KeyBacking>(
    filter: WriteFilterHandle,
    row: &WriteFilterRow<Key>,
    verdict: RowVerdict,
) -> u32 {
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
    if row.node().is_some() {
        word |= NODE;
    }
    word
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
        written: Places,
    }

    /// The word of the plain way write filter `filter`'s row `row` keeps: `0` for none.
    fn plain_word<Key: KeyBacking>(filter: WriteFilterHandle, row: &WriteFilterRow<Key>) -> u32 {
        row.plain()
            .and_then(|way| way_word(&way.params))
            .map_or(0, |word| generation_of(filter) | word)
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
                written: Places::new(),
            }
        }

        /// Write the plain way of every row of `rows`, and none where a row keeps none or was let
        /// go of, as [`FilterVerdicts::publish`] writes.
        pub fn publish<'r, Key: KeyBacking + 'r>(
            &self,
            rows: impl IntoIterator<Item = FilterRow<'r, Key>>,
        ) {
            publish_rows(&self.words, &self.written, rows, |filter, row| {
                plain_word(filter, row)
            });
        }

        /// Write the plain way of the row at place `at` alone, `row` the one that stands there
        /// now, as [`FilterVerdicts::publish_at`] writes its verdict.
        pub fn publish_at<'r, Key: KeyBacking + 'r>(
            &self,
            at: usize,
            row: Option<FilterRow<'r, Key>>,
        ) {
            let word = row.map_or(0, |(filter, row)| plain_word(filter, row));
            lay_word(&self.words, &self.written, at, word);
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
mod held;
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub use held::HeldPuts;
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub use prepared::{PreparedGroupPut, PreparedPut, PreparedPuts};

#[cfg(all(feature = "alloc", feature = "codec-push"))]
mod prepared {
    use crate::atomic::{fence, AtomicPtr, AtomicUsize};
    use core::cell::UnsafeCell;
    use core::mem::MaybeUninit;
    use core::ptr::{addr_of_mut, NonNull};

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
        /// The put of the filter's key `text`, named by the declaration `head` was written for:
        /// `None` for a head that names no declaration.
        #[inline(always)]
        pub(super) fn of(
            text: &'k str,
            head: PutHead,
            params: PlainPutParams,
            reached: FaceSlots<WORDS>,
        ) -> Option<Self> {
            Some(Self {
                key: NamedKey::by_head(text, &head)?,
                head,
                params,
                reached,
            })
        }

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
    ///
    /// A slot is made the first time a put is kept in it, not with the puts: a session's open
    /// makes the two sets of places alone, a few words, where the slots are a session's whole
    /// table of rows.
    pub struct PreparedPuts<const WORDS: usize> {
        /// The places whose slot was made: a read reads a slot only where its place is here, read
        /// with acquire, after the slot was written whole.
        made: Places,
        /// The places whose slot keeps a put: the slots a forget clears, and those alone.
        kept: Places,
        slots: [UnsafeCell<MaybeUninit<Slot<WORDS>>>; FILTER_ROWS],
    }

    // SAFETY: a slot's cell is written as a whole once, by the session lock's holder, the one
    // writer, before its place is put in `made` with release (`PreparedPuts::make`); every read
    // of it follows an acquire read of that place (`PreparedPuts::made`), and every later write
    // of it is made through its atomics. So no slot is read while it is written but through them.
    unsafe impl<const WORDS: usize> Sync for PreparedPuts<WORDS> {}

    impl<const WORDS: usize> Default for PreparedPuts<WORDS> {
        fn default() -> Self {
            Self::new()
        }
    }

    impl<const WORDS: usize> PreparedPuts<WORDS> {
        /// No put kept.
        pub const fn new() -> Self {
            Self {
                made: Places::new(),
                kept: Places::new(),
                slots: [const { UnsafeCell::new(MaybeUninit::uninit()) }; FILTER_ROWS],
            }
        }

        /// Make the puts at `at`, none kept: its sets of places, and no slot, whatever the
        /// memory held, so a session made where another was reads none of that one's puts.
        ///
        /// # Safety
        /// `at` is valid for writes of a `Self` and aligned for it, and nothing reads the puts
        /// there while they are made.
        pub unsafe fn init_at(at: NonNull<Self>) {
            // SAFETY: the caller's contract; the slots are left as they lie, which their type
            // allows.
            unsafe {
                addr_of_mut!((*at.as_ptr()).made).write(Places::new());
                addr_of_mut!((*at.as_ptr()).kept).write(Places::new());
            }
        }

        /// The slot at place `at`, where one was made.
        fn made(&self, at: usize) -> Option<&Slot<WORDS>> {
            let cell = self.slots.get(at)?;
            if !self.made.contains(at, Ordering::Acquire) {
                return None;
            }
            // SAFETY: the place is in `made`, read with acquire, so the slot was written whole
            // before it (`Self::make`) and is written since through its atomics alone.
            Some(unsafe { (*cell.get()).assume_init_ref() })
        }

        /// The slot at place `at`, made first where none was. By the lock's holder.
        fn make(&self, at: usize) -> Option<&Slot<WORDS>> {
            let cell = self.slots.get(at)?;
            if !self.made.contains(at, Ordering::Relaxed) {
                // SAFETY: no read reads the slot until its place is in `made` (`Self::made`), and
                // the lock's holder, the one writer, holds no reference to it: it was never made.
                unsafe { cell.get().write(MaybeUninit::new(Slot::new())) };
                self.made.set(at, true, Ordering::Release);
            }
            // SAFETY: made above or before, as `Self::made` reads it.
            Some(unsafe { (*cell.get()).assume_init_ref() })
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
            let place = filter.place();
            let Some(slot) = self.make(place) else {
                return;
            };
            let way = way_word(&params);
            self.kept.set(place, way.is_some(), Ordering::Relaxed);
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
            let place = filter.place();
            let Some(slot) = self.make(place) else {
                return;
            };
            let way = way_word(&params);
            self.kept.set(place, way.is_some(), Ordering::Relaxed);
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
        ///
        /// The slots that keep a put alone are walked (`kept`), so a forget costs the puts kept,
        /// as the verdicts' walk costs the rows that stand, and not the table's bound.
        pub fn forget_all(&self) {
            self.kept.drain(|at| {
                if let Some(slot) = self.made(at) {
                    slot.write(|slot| slot.filter.store(0, Ordering::Relaxed));
                }
            });
        }

        /// Forget the put kept at place `at`, where one is: what a write that moved that row's
        /// verdict, way or node alone forgets, under the session's lock as [`Self::forget_all`].
        pub fn forget(&self, at: usize) {
            if !self.kept.contains(at, Ordering::Relaxed) {
                return;
            }
            self.kept.set(at, false, Ordering::Relaxed);
            if let Some(slot) = self.made(at) {
                slot.write(|slot| slot.filter.store(0, Ordering::Relaxed));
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
            let slot = self.made(filter.place())?;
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
            PreparedPut::of(text, head, params, FaceSlots::of_words(as_of, every, faces))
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
            let slot = self.made(filter.place())?;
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
            Some(PreparedGroupPut::of(
                key,
                (group & !GROUP_KEPT) as crate::wire_id::ExprId,
                params,
            ))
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
        /// The put of the filter's key `key`, named by `mapping_id` and sent from `params`.
        pub(super) fn of(
            key: &'k str,
            mapping_id: crate::wire_id::ExprId,
            params: PlainPutParams,
        ) -> Self {
            Self {
                key,
                mapping_id,
                params,
            }
        }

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

        /// Puts made again where they lay read none of what was kept there, though the slot's
        /// words still name the row; a put kept after it is read through its own row's handle
        /// alone, a handle of the row let go of reading none. Turned red by a read that does not
        /// ask whether its slot was made (`PreparedPuts::made`), or puts made again with the
        /// places their slots were made at (`PreparedPuts::init_at`).
        #[test]
        fn puts_made_again_where_they_lay_read_none_of_what_was_kept() {
            let mut lay = MaybeUninit::<PreparedPuts<WORDS>>::uninit();
            let at = NonNull::new(lay.as_mut_ptr()).expect("a place");
            let key = "demo/made-again";
            let (row, later) = (handle(3), handle(4));
            // SAFETY: `at` is a place of a `PreparedPuts`, which nothing reads while it is made.
            unsafe { PreparedPuts::init_at(at) };
            {
                // SAFETY: made just above, and not made again while this lives.
                let puts = unsafe { at.as_ref() };
                puts.keep(row, key, head(7), params(None), &reached(1, &[0]));
                // SAFETY: `key` outlives every read.
                assert!(unsafe { puts.read(row) }.is_some(), "CONTROL: kept");
            }
            // SAFETY: as above; no reference to the puts lives across it.
            unsafe { PreparedPuts::init_at(at) };
            // SAFETY: made just above.
            let puts = unsafe { at.as_ref() };
            // SAFETY: `key` outlives every read.
            let read = |filter| unsafe { puts.read(filter) };
            // SAFETY: as above.
            let groups = |filter| unsafe { puts.read_group(filter) };
            assert!(read(row).is_none(), "the earlier puts' put is not read");
            assert!(groups(row).is_none(), "nor as a put of the groups");
            puts.keep(later, key, head(9), params(None), &reached(2, &[1]));
            assert_eq!(read(later).map(|put| put.head()), Some(head(9)));
            assert!(read(row).is_none(), "the row let go of reads none");
        }

        /// A forget clears the slots that keep a put and touches no other: a slot never made is
        /// left as its bytes lay, and the slot forgotten reads none and is no longer kept. Turned
        /// red by a forget that walks the table's bound (`PreparedPuts::forget_all` over every
        /// slot), which writes the words of a slot never made.
        #[test]
        fn a_forget_clears_the_kept_slots_and_touches_no_other() {
            let mut lay = MaybeUninit::<PreparedPuts<WORDS>>::uninit();
            // SAFETY: the bytes of the place, written whole, as a slot never made is to be left.
            unsafe {
                lay.as_mut_ptr()
                    .cast::<u8>()
                    .write_bytes(0xA5, core::mem::size_of::<PreparedPuts<WORDS>>());
            }
            let at = NonNull::new(lay.as_mut_ptr()).expect("a place");
            // SAFETY: `at` is a place of a `PreparedPuts`, which nothing reads while it is made.
            unsafe { PreparedPuts::init_at(at) };
            // SAFETY: made just above.
            let puts = unsafe { at.as_ref() };
            let row = handle(3);
            let place = row.place();
            puts.keep(row, "demo/forget", head(7), params(None), &reached(1, &[0]));
            assert!(
                puts.kept.contains(place, Ordering::Relaxed),
                "CONTROL: kept"
            );
            puts.forget_all();
            // SAFETY: the key is a literal.
            assert!(unsafe { puts.read(row) }.is_none(), "forgotten");
            assert!(!puts.kept.contains(place, Ordering::Relaxed), "none kept");
            for other in (0..3).filter(|at| *at != place) {
                let cell = puts.slots.get(other).expect("a place of the table");
                // SAFETY: the slot's bytes were written above and never made since, so nothing
                // writes them while they are read.
                let bytes = unsafe {
                    core::slice::from_raw_parts(
                        cell.get().cast::<u8>(),
                        core::mem::size_of::<Slot<WORDS>>(),
                    )
                };
                assert!(
                    bytes.iter().all(|byte| *byte == 0xA5),
                    "slot {other} untouched"
                );
            }
        }

        /// A reader on another thread that reads a row's put while the lock's holder keeps a second
        /// put and forgets it reads one write's head and faces together, or none, never a head of
        /// one with the faces of the other, under the memory model: each word it reads may be of
        /// either write where the orders let it. The words read are many, so the schedules and the
        /// stores each read may take are more than a bounded search makes: they are sampled, from a
        /// fixed seed, so every run of the test searches the same ones. The CONTROL is that both a
        /// whole put and none were read among them. Turned red by a read that does not check the
        /// count around its words (`PreparedPuts::read`), or a write that moves no count, or one
        /// whose odd count is not ordered ahead of its words (`Slot::write`).
        #[cfg(feature = "model")]
        #[test]
        fn a_put_read_while_it_is_kept_again_is_of_one_write_or_none() {
            use std::sync::atomic::AtomicUsize as Seen;
            use std::sync::Arc;
            use wz_host_sync::model::{check_with, Sampled, Search};

            const KEY: &str = "demo/torn";
            const RUNS: usize = 2_000;
            let seen = Arc::new([Seen::new(0), Seen::new(0)]);
            let counted = Arc::clone(&seen);
            let search = Search {
                bounded: false,
                sampled: Some(Sampled {
                    seed: 0x7072_6570_6172_6564,
                    runs: RUNS,
                    depth: 3,
                }),
                ..Search::default()
            };
            let runs = check_with(search, move || {
                let puts = Arc::new(PreparedPuts::<WORDS>::new());
                let row = handle(1);
                // Shared, as a thread's body holds few bytes.
                let writes = Arc::new([(7, reached(1u64 << 40, &[1])), (9, reached(3, &[64 + 2]))]);
                let [first, second] = &*writes;
                puts.keep(row, KEY, head(first.0), params(None), &first.1);
                let reader = {
                    let (puts, seen) = (Arc::clone(&puts), Arc::clone(&counted));
                    let writes = Arc::clone(&writes);
                    wz_host_sync::spawn_fn(move || {
                        // SAFETY: `KEY` is static.
                        let read = unsafe { puts.read(row) }.map(|put| {
                            let (id, faces) = (put.head().id(), *put.reached());
                            assert!(
                                writes.contains(&(id, faces)),
                                "a head and faces of two writes: head {id}, mark {}",
                                faces.as_of()
                            );
                        });
                        seen[usize::from(read.is_some())].fetch_add(1, Ordering::Relaxed);
                    })
                    .expect("a thread of the model")
                };
                puts.keep(row, KEY, head(second.0), params(None), &second.1);
                puts.forget_all();
                reader.join();
            });
            assert_eq!(runs, RUNS, "the sampled runs alone");
            let [none, whole] = &*seen;
            assert!(
                whole.load(Ordering::Relaxed) > 0,
                "CONTROL: a whole put was read"
            );
            assert!(
                none.load(Ordering::Relaxed) > 0,
                "CONTROL: a read found none"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// A row's word laid alone is stored at its place and named written, so the next walk clears
    /// it where no row stands there; a word of `0` clears its place and names it written no more,
    /// so the next walk leaves it to whoever writes it; a place past the table is written nowhere,
    /// and every other place stands. Turned red by `lay_word` leaving `written` as it was, or
    /// writing a place beside its own.
    #[test]
    fn a_rows_word_laid_alone_touches_its_own_place_alone() {
        let words: [AtomicU32; FILTER_ROWS] = [const { AtomicU32::new(0) }; FILTER_ROWS];
        let written = Places::new();
        let last = FILTER_ROWS - 1;
        let walk = |rows: &[(usize, u32)]| {
            lay_words(
                &words,
                &written,
                rows.iter().copied(),
                |&(place, _)| place,
                |(_, value)| value,
            );
        };
        lay_word(&words, &written, 0, 10);
        lay_word(&words, &written, FILTER_ROWS, 50);
        assert_eq!(words[0].load(Ordering::Acquire), 10, "the row's own place");
        for (at, word) in words.iter().enumerate().skip(1) {
            assert_eq!(word.load(Ordering::Acquire), 0, "the place {at} stands");
        }
        if last > 0 {
            walk(&[(0, 11), (last, 30)]);
            lay_word(&words, &written, last, 0);
            assert_eq!(words[last].load(Ordering::Acquire), 0, "a word of 0 clears");
            assert_eq!(
                words[0].load(Ordering::Acquire),
                11,
                "another row's word stands"
            );
            // Not named written any more, so not the next walk's to clear.
            words[last].store(7, Ordering::Relaxed);
        }
        walk(&[]);
        assert_eq!(
            words[0].load(Ordering::Acquire),
            0,
            "a walk clears a place laid alone where no row stands"
        );
        if last > 0 {
            assert_eq!(
                words[last].load(Ordering::Acquire),
                7,
                "a place cleared alone"
            );
        }
    }
}
