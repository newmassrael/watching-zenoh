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
//! clears only the places the walk before it wrote that no row stands at now (`RowWords`), as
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

use core::ptr::{addr_of_mut, NonNull};

use crate::atomic::{AtomicU32, Ordering};

use crate::bounded::{room, rows_of, KeyBacking, ZeroEmpty};
use crate::caps;
use crate::locality::Locality;
use crate::placed::PlacedRef;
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

/// How many filters have their words and marks among the fields a session's open writes: every one
/// in a build of few, and the first of a build of many, whose others' lie apart
/// ([`FarWords`], `FilterRows`), where a filter past the first ones takes their pages and an open
/// takes none. Whole words of marks, so that a mark's word is on one side.
const NEAR_ROWS: usize = if HAS_FAR { 64 } else { FILTER_ROWS };
/// How many have theirs apart.
const FAR_ROWS: usize = FILTER_ROWS - NEAR_ROWS;
/// The most filters a build of few has.
const FEW_ROWS: usize = 256;
/// Whether the build has any filter whose words lie apart: one of more filters than a few, each
/// limit that gives a filter its row counted.
const HAS_FAR: bool =
    caps::MAX_PUBLISHERS + caps::MAX_QUERIERS + caps::MAX_MATCHING_LISTENERS > FEW_ROWS;
const _: () = assert!(
    HAS_FAR == (FILTER_ROWS > FEW_ROWS),
    "the limits counted are not the ones the filters' rows are of"
);

/// The words of a set of the filters' places, a bit a place: of the near ones, and of the far.
const NEAR_SET: usize = NEAR_ROWS.div_ceil(32);
const FAR_SET: usize = FAR_ROWS.div_ceil(32);
const PLACE_WORDS: usize = NEAR_SET + FAR_SET;

/// The word that says whether a far place is named, which a build of no far row has none of.
const PAST: usize = if HAS_FAR { 1 } else { 0 };

/// The word of place `at` in a set of places, and its bit there.
fn place_bit(at: usize) -> (usize, u32) {
    (at.wrapping_shr(5), 1u32.wrapping_shl((at & 31) as u32))
}

/// Word `at` of a run of words, the first of which are `near` and the others what `far` answers,
/// asked by the word's place past the near ones.
#[inline(always)]
fn word_in<'a>(
    near: &'a [AtomicU32],
    far: impl FnOnce(usize) -> Option<&'a AtomicU32>,
    at: usize,
) -> Option<&'a AtomicU32> {
    match near.get(at) {
        None if HAS_FAR => far(at.wrapping_sub(near.len())),
        word => word,
    }
}

/// Whether `past` says a far place is named: where none is, no far word is read either, as the
/// first read of one would take a page of a block no far filter was declared in.
#[inline(always)]
fn names_past(past: &[AtomicU32; PAST]) -> bool {
    past.first()
        .is_some_and(|past| past.load(Ordering::Relaxed) != 0)
}

/// Say in `past` whether a far place is named. By the set's one writer.
fn say_past(past: &[AtomicU32; PAST], named: bool) {
    if let Some(past) = past.first() {
        set_mark_word(past, u32::from(named));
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

/// A word for each write filter, at the filter's place, and the set of the places a walk left a word
/// other than `0` at ([`Self::lay`]), the ones the next walk clears where no row stands any more:
/// every other place holds `0`, as it did when the words were made, so a walk writes the rows that
/// stand and these alone. The first rows' lie here and the others' in what `F` reaches
/// ([`NEAR_ROWS`]). Laid out as declared (`repr(C)`), the places before the words, so the first rows'
/// words lie by the places that name them, and what reaches the others last.
// Written by the session lock's holder alone; atomic so that a set a put reads with nothing taken
// is read whole, and so that the words beside it stay `Sync`.
#[repr(C)]
struct RowWords<F> {
    written: [AtomicU32; NEAR_SET],
    past: [AtomicU32; PAST],
    words: [AtomicU32; NEAR_ROWS],
    far: F,
}

/// The words, and the places written, of the filters past the first ones (`NEAR_ROWS`): of
/// a session's verdicts ([`FilterVerdicts`]), or of its plain ways (`FilterWays`).
#[repr(C)]
pub struct FarWords {
    written: [AtomicU32; FAR_SET],
    words: [AtomicU32; FAR_ROWS],
}

// SAFETY: atomic words alone, each valid at zero, where no place is named; nothing of them is given
// back.
unsafe impl ZeroEmpty for FarWords {}

impl FarWords {
    /// No word written.
    pub const fn new() -> Self {
        Self {
            written: [const { AtomicU32::new(0) }; FAR_SET],
            words: [const { AtomicU32::new(0) }; FAR_ROWS],
        }
    }
}

/// Where the words of the filters past the first ones (`NEAR_ROWS`) lie, each asked by its place
/// past the near ones: [`FarWords`], or a session's rows of its filters (`FilterRows`).
pub trait FarPlaces {
    /// The word of the filter `past` places past the first ones, `None` past the filters.
    fn word(&self, past: usize) -> Option<&AtomicU32>;

    /// Word `past` of the far places written.
    fn written(&self, past: usize) -> Option<&AtomicU32>;
}

impl FarPlaces for FarWords {
    #[inline(always)]
    fn word(&self, past: usize) -> Option<&AtomicU32> {
        self.words.get(past)
    }

    fn written(&self, past: usize) -> Option<&AtomicU32> {
        self.written.get(past)
    }
}

impl<T: FarPlaces> FarPlaces for PlacedRef<T> {
    #[inline(always)]
    fn word(&self, past: usize) -> Option<&AtomicU32> {
        T::word(self, past)
    }

    fn written(&self, past: usize) -> Option<&AtomicU32> {
        T::written(self, past)
    }
}

impl Default for FarWords {
    fn default() -> Self {
        Self::new()
    }
}

impl RowWords<FarWords> {
    /// No word written, the far ones held here.
    const fn new() -> Self {
        Self {
            written: [const { AtomicU32::new(0) }; NEAR_SET],
            past: [const { AtomicU32::new(0) }; PAST],
            words: [const { AtomicU32::new(0) }; NEAR_ROWS],
            far: FarWords::new(),
        }
    }
}

impl<F: FarPlaces> RowWords<F> {
    /// The word at place `at`, `None` past the filters.
    #[inline(always)]
    fn word(&self, at: usize) -> Option<&AtomicU32> {
        word_in(&self.words, |past| self.far.word(past), at)
    }

    /// Word `on` of the places written.
    fn set(&self, on: usize) -> Option<&AtomicU32> {
        word_in(rows_of(&self.written), |past| self.far.written(past), on)
    }

    /// The word of each row of `rows` at its place, which `place` reads of it, a later one than the
    /// row before it, `write` making the word of the row, and `0` at each place that holds none, a
    /// row `write` makes `0` of among them, whose word is stored nowhere it was not before:
    /// each word stored with release, so a reader that reads a word with acquire reads what was
    /// written before it. The places are those of the rows that stand and those written before,
    /// and the places written now are named. A row past the table is written nowhere.
    // The rows' order lets each word of the places be settled as the walk leaves it, so the walk's
    // frame holds one word of them and not one for each 32 rows of the build's bound.
    fn lay<R>(
        &self,
        rows: impl IntoIterator<Item = R>,
        place: impl Fn(&R) -> usize,
        mut write: impl FnMut(R) -> u32,
    ) {
        let (mut on, mut now, mut past) = (0usize, 0u32, false);
        let near = rows_of(&self.words);
        for row in rows {
            let at = place(&row);
            let (of, bit) = place_bit(at);
            let Some(word) = word_in(near, |past| self.far.word(past), at) else {
                continue;
            };
            let value = write(row);
            if value == 0 {
                continue;
            }
            debug_assert!(on <= of, "the rows come in the order of their places");
            while on < of {
                past |= self.keep(on, now);
                (on, now) = (on.wrapping_add(1), 0);
            }
            word.store(value, Ordering::Release);
            now |= bit;
        }
        // The far places are walked where a row stands past the near ones, or a walk before named
        // one there.
        let most = if HAS_FAR && on < NEAR_SET && !names_past(&self.past) {
            room::<NEAR_SET>()
        } else {
            room::<PLACE_WORDS>()
        };
        while on < most {
            past |= self.keep(on, now);
            (on, now) = (on.wrapping_add(1), 0);
        }
        say_past(&self.past, past);
    }

    /// Leave of the words the places written name in their word `on` those at the places `now` names,
    /// the rest cleared, and that word naming `now`: whether a far place is named there.
    fn keep(&self, on: usize, now: u32) -> bool {
        let Some(was) = self.set(on) else {
            return false;
        };
        let gone = set_mark_word(was, now) & !now;
        if gone != 0 {
            self.let_go(on, gone);
        }
        HAS_FAR && on >= NEAR_SET && now != 0
    }

    /// Clear the words at the places `gone` names, one bit at least, in word `on` of them.
    // Out of line: each walk settles a word of the places where it leaves one and at its end.
    #[cold]
    #[inline(never)]
    fn let_go(&self, on: usize, mut gone: u32) {
        while gone != 0 {
            let at = on
                .wrapping_mul(32)
                .wrapping_add(gone.trailing_zeros() as usize);
            // The lowest bit set, cleared.
            gone &= gone.wrapping_sub(1);
            if let Some(word) = word_in(rows_of(&self.words), |past| self.far.word(past), at) {
                word.store(0, Ordering::Release);
            }
        }
    }

    /// Clear every word written, with nothing stored where none was.
    fn clear(&self) {
        self.lay([], |&at: &usize| at, |_| 0);
    }

    /// Whether no word is written.
    fn names_none(&self) -> bool {
        self.written
            .iter()
            .all(|word| word.load(Ordering::Relaxed) == 0)
            && !names_past(&self.past)
    }

    /// The word of each filter of `rows`, the filters' rows in slot order, at the filter's place
    /// ([`Self::lay`]).
    fn publish<'r, Key: KeyBacking + 'r>(
        &self,
        rows: impl IntoIterator<Item = FilterRow<'r, Key>>,
        mut write: impl FnMut(WriteFilterHandle, &WriteFilterRow<Key>) -> u32,
    ) {
        self.lay(
            rows,
            |(filter, _)| filter.place(),
            |(filter, row)| write(filter, row),
        );
    }

    /// The word kept for `filter`, when it was written for that row and holds the bit `kept`.
    fn of(&self, filter: WriteFilterHandle, kept: u32) -> Option<u32> {
        let word = self.word(filter.place())?.load(Ordering::Acquire);
        (word & kept != 0 && word & GENERATION == generation_of(filter)).then_some(word)
    }

    /// [`Self::of`] for every reader but a put's own ([`FilterVerdicts::way`]), which keeps it in
    /// line: one body for them.
    #[inline(never)]
    fn of_apart(&self, filter: WriteFilterHandle, kept: u32) -> Option<u32> {
        self.of(filter, kept)
    }
}

impl<F> RowWords<F> {
    /// Lie at `at` over the far words `far`, no word written.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self`, aligned for it and all zero.
    unsafe fn lie_over(at: *mut Self, far: F) {
        // SAFETY: the caller's contract; every other field is words, which name nothing at zero.
        unsafe { addr_of_mut!((*at).far).write(far) };
    }
}

/// Whether each write filter of a session holds what it filters back, a word a row. See the
/// module. No verdict is written at zero, so the block a session's open takes zeroed holds none
/// and the open writes none (`crate::bounded::left_empty`), but for what reaches the words of the
/// filters past the first ones where `F` says they lie apart ([`Self::lie_over`]).
#[repr(transparent)]
pub struct FilterVerdicts<F = FarWords>(RowWords<F>);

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
        Self(RowWords::new())
    }
}

impl<F: FarPlaces> FilterVerdicts<F> {
    /// Lie at `at` with no verdict written, the words past the first filters' in `far`.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self`, aligned for it and all zero.
    pub unsafe fn lie_over(at: NonNull<Self>, far: F) {
        // SAFETY: the caller's contract, the words being all of the verdicts.
        unsafe { RowWords::lie_over(addr_of_mut!((*at.as_ptr()).0), far) };
    }

    /// Whether a walk ([`Self::publish`]) writes the word of `filter`: always where a verdict was
    /// `asked` for, and else where the filter is one of the first (`NEAR_ROWS`) or has its word.
    /// The words of the others lie on pages of their own, which the walk of a hold's let-go takes for
    /// no filter whose verdict nobody read yet: the first that asks for it has it judged.
    #[inline]
    pub fn writes(&self, filter: WriteFilterHandle, asked: bool) -> bool {
        asked
            || !HAS_FAR
            || filter.place() < NEAR_ROWS
            || (names_past(&self.0.past) && self.0.of_apart(filter, PUBLISHED).is_some())
    }

    /// Write the word of every row of `rows` this writes (`asked`, [`Self::writes`]), the filters'
    /// rows in slot order (`SessionTables::kept_write_filter_rows`), `read` reading what the rest of
    /// the session says of the row, handed the verdict the row's word was last written with (`None`
    /// where none was), and no word where a row was let go of. `each` is handed every row, whether
    /// or not its word is written. Under the session's lock, before
    /// it is let go of, so a reader that finds the session held by a later holder reads at least
    /// what this wrote.
    pub fn publish<'r, Key: KeyBacking + 'r>(
        &self,
        rows: impl IntoIterator<Item = FilterRow<'r, Key>>,
        asked: bool,
        mut each: impl FnMut(&WriteFilterRow<Key>),
        mut read: impl FnMut(&WriteFilterRow<Key>, Option<RowVerdict>) -> RowVerdict,
    ) {
        self.0.publish(rows, |filter, row| {
            each(row);
            if !self.writes(filter, asked) {
                return 0;
            }
            let before = self.0.of_apart(filter, PUBLISHED).map(verdict_of);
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
        self.0.clear();
    }

    /// Whether no row's word is written: nothing [`Self::clear`] would clear. Read under the
    /// session's lock, as its one writer reads it.
    pub fn names_none(&self) -> bool {
        self.0.names_none()
    }

    /// Whether the write filter `filter` holds what it filters back, as last written: `None`
    /// where nothing was written for that row.
    pub fn holds_back(&self, filter: WriteFilterHandle) -> Option<bool> {
        self.0
            .of_apart(filter, PUBLISHED)
            .map(|word| word & HOLDS_BACK != 0)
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
        let word = self.0.of(filter, PUBLISHED)?;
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
    #[repr(transparent)]
    pub struct FilterWays<F = FarWords>(RowWords<F>);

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
            Self(RowWords::new())
        }
    }

    impl<F: FarPlaces> FilterWays<F> {
        /// Lie at `at` with no way written, as [`FilterVerdicts::lie_over`].
        ///
        /// # Safety
        /// As for [`FilterVerdicts::lie_over`].
        pub unsafe fn lie_over(at: NonNull<Self>, far: F) {
            // SAFETY: the caller's contract, the words being all of the ways.
            unsafe { RowWords::lie_over(addr_of_mut!((*at.as_ptr()).0), far) };
        }

        /// Write the plain way of every row of `rows` whose filter `writes` answers for
        /// ([`FilterVerdicts::writes`]), and none where a row keeps none or was let go of, as
        /// [`FilterVerdicts::publish`] writes.
        pub fn publish<'r, Key: KeyBacking + 'r>(
            &self,
            rows: impl IntoIterator<Item = FilterRow<'r, Key>>,
            writes: impl Fn(WriteFilterHandle) -> bool,
        ) {
            self.0.publish(rows, |filter, row| {
                if !writes(filter) {
                    return 0;
                }
                row.plain_params()
                    .and_then(|params| way_word(&params))
                    .map_or(0, |word| generation_of(filter) | word)
            });
        }

        /// Clear every way written, as [`FilterVerdicts::clear`] clears the verdicts.
        pub fn clear(&self) {
            self.0.clear();
        }

        /// The plain way the write filter `filter` keeps, as last written: `None` where it keeps
        /// none, or nothing was written for that row.
        pub fn plain_way(&self, filter: WriteFilterHandle) -> Option<PlainPutParams> {
            way_of(self.0.of(filter, KEPT)?)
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
pub use held::{FarVerdicts, FarWays, FilterRows, HeldPuts, Kept, PutPlaces, PutSlots};
#[cfg(test)]
mod tests {
    use super::*;

    /// The word at place `at`.
    fn word_at<F: FarPlaces>(words: &RowWords<F>, at: usize) -> u32 {
        let word = words.word(at).expect("a filter's place");
        word.load(Ordering::Acquire)
    }

    /// Word `on` of the places written.
    fn set_of(words: &RowWords<FarWords>, on: usize) -> u32 {
        let set = words.set(on).expect("a word of the places");
        set.load(Ordering::Relaxed)
    }

    /// Verdicts whose far words lie apart write the first filters' here and the others' there, read
    /// each back, and write nothing apart while only the first filters stand; making them writes
    /// the handle alone, over bytes that are zero. The CONTROL is a build of few filters, all of
    /// whose words lie here. Turned red by a word of a filter past the first ones written among the
    /// first (`word_in`), or by a far place no walk clears.
    #[test]
    fn the_filters_past_the_first_have_their_words_apart() {
        let far = FarWords::new();
        // SAFETY: the far words stand in this frame past every read of them, and nothing borrows
        // them mutably.
        let apart = unsafe { PlacedRef::of_place(NonNull::from(&far)) };
        let mut words = core::mem::MaybeUninit::<RowWords<PlacedRef<FarWords>>>::zeroed();
        // SAFETY: the place is this frame's and zero, and holds a whole value once its handle is
        // written.
        let words = unsafe {
            RowWords::lie_over(words.as_mut_ptr(), apart);
            words.assume_init_ref()
        };
        let lay = |rows: &[usize]| words.lay(rows.iter().copied(), |&at| at, |_| 9);
        let far_words = || {
            let of = |words: &[AtomicU32]| {
                let set = |word: &&AtomicU32| word.load(Ordering::Relaxed) != 0;
                words.iter().filter(set).count()
            };
            (of(&far.written), of(&far.words))
        };
        lay(&[0, NEAR_ROWS - 1]);
        assert_eq!((word_at(words, 0), word_at(words, NEAR_ROWS - 1)), (9, 9));
        assert_eq!(far_words(), (0, 0), "the first filters write nothing apart");
        if FAR_ROWS == 0 {
            assert_eq!(NEAR_ROWS, FILTER_ROWS);
            return;
        }
        let last = FILTER_ROWS - 1;
        lay(&[0, NEAR_ROWS, last]);
        assert_eq!((word_at(words, NEAR_ROWS), word_at(words, last)), (9, 9));
        assert_eq!(word_at(words, NEAR_ROWS - 1), 0, "the place left");
        assert_eq!(far_words().1, 2);
        assert!(!words.names_none());
        lay(&[0]);
        assert_eq!(far_words(), (0, 0), "the far places left are cleared");
        assert!(!names_past(&words.past));
        assert_eq!(word_at(words, 0), 9, "CONTROL: the row that stands");
    }

    /// A walk of no rows and a clear store no word of a set that holds no place, and store the one
    /// word that changes of a set that holds one. Turned red by `set_mark_word` storing a word as
    /// it reads it, which took a page of a session's image at its open.
    #[test]
    fn a_set_of_no_place_is_cleared_with_no_store() {
        let words = RowWords::new();
        let lay = |rows: &[(usize, u32)]| {
            mark_stores::of(|| {
                words.lay(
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
        assert_eq!(mark_stores::of(|| words.clear()), 0);
        lay(&[(0, 5)]);
        assert_eq!(mark_stores::of(|| words.clear()), 1);
        assert_eq!(set_of(&words, 0), 0);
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
        let words = RowWords::new();
        let lay = |rows: &[usize]| {
            words.lay(rows.iter().copied(), |&at| at, |at| at as u32 + 1);
        };
        lay(&[0, STEP, 2 * STEP, 3 * STEP]);
        lay(&[0, 2 * STEP]);
        for at in [0, STEP, 2 * STEP, 3 * STEP] {
            let stands = at == 0 || at == 2 * STEP;
            let want = if stands { at as u32 + 1 } else { 0 };
            assert_eq!(word_at(&words, at), want, "place {at}");
            assert_eq!(
                set_of(&words, at / STEP),
                u32::from(stands),
                "the word that names place {at}"
            );
        }
    }

    /// Clearing the verdicts leaves no word of a row and no place named, and stores no set word
    /// where none was written: `names_none` says before each whether any was. The CONTROL is the
    /// verdict read back before. Turned red by a clear that leaves a word (`RowWords::keep`), one that
    /// writes a set that names no place, or a `names_none` that reads the first places alone.
    #[test]
    fn cleared_verdicts_name_no_row() {
        let verdicts = FilterVerdicts::new();
        assert!(verdicts.names_none());
        assert_eq!(mark_stores::of(|| verdicts.clear()), 0, "none was written");
        let at = FILTER_ROWS - 1;
        let laid = |at: usize| word_at(&verdicts.0, at);
        verdicts.0.lay([at], |&at| at, |_| PUBLISHED | HOLDS_BACK);
        assert_eq!(laid(at), PUBLISHED | HOLDS_BACK, "CONTROL");
        assert!(!verdicts.names_none(), "the last place is named");
        // The set's word, and in a build of far rows the one that says a far place is named.
        assert_eq!(mark_stores::of(|| verdicts.clear()), 1 + PAST);
        assert_eq!(laid(at), 0);
        assert!(verdicts.names_none());
    }

    /// Each row's word is stored at the row's place, a row past the table is written nowhere, and
    /// `write` makes the word of each placed row once; the next walk clears the places the one
    /// before it wrote that no row stands at now, and touches no place neither walk wrote. Turned
    /// red by a walk that leaves a place it wrote before as it was, writes a row at another row's
    /// place, makes a word for a row it does not store, or writes every place of the bound.
    #[test]
    fn each_rows_word_is_laid_at_its_place_and_a_place_left_is_cleared() {
        let words = RowWords::new();
        let last = FILTER_ROWS - 1;
        let lay = |rows: &[(usize, u32)]| {
            let mut made = 0;
            words.lay(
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
        for at in 0..FILTER_ROWS {
            let want = match at {
                0 => 10,
                at if at == last => 30,
                _ => 0,
            };
            assert_eq!(word_at(&words, at), want, "the word at place {at}");
        }
        assert_eq!(made, first.len() - 1, "a word made for each placed row");

        if last > 1 {
            // A place no walk wrote is not the walk's to clear.
            let unwritten = 1;
            let place = words.word(unwritten).expect("a filter's place");
            place.store(7, Ordering::Relaxed);
            assert_eq!(lay(&[(last, 31)]), 1, "a word made for the one row");
            assert_eq!(word_at(&words, 0), 0, "the place left is cleared");
            assert_eq!(word_at(&words, last), 31, "the row that stands");
            assert_eq!(
                word_at(&words, unwritten),
                7,
                "a place neither walk wrote is untouched"
            );
        }
    }
}
