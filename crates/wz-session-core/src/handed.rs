// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The droppable publishes a session that holds every face under one lock owes its other faces:
//! the hand-off of a dropped publish, kept in rows of the session's region (layer L2 of
//! `docs/c-abi-architecture.md`).
//!
//! Each of zenoh's transports has a transmission queue of its own, so a message one transport's
//! full queue drops is still queued on the others. A session that holds its faces under one lock
//! drops a droppable publish that finds the lock held by a send waiting on one face, and keeps it
//! here until whoever holds the session next sends it to the faces it was not dropped on. What it
//! keeps lies in a place of the batch it advertises for each publish, its key, payload and
//! attachment together, and a row beside it for the rest of the publish's options. A publish that
//! finds no place, or is longer than one, is dropped on every face, the drop it already is.
//!
//! Where the places and the rows lie is the table's storage policy ([`LegStorage`]): room the
//! session took when it opened (`Lent`), where nothing here takes memory of the heap; or, where
//! the session's tables take their memory on use (`OnUse`), the rows taken at the first publish
//! kept and each place a buffer of its own, taken when a publish finds every place taken before
//! held, at most as many as the rows, and kept for the next once its publish is sent. A refusal of
//! the heap is a publish not kept, the drop it already is.
//!
//! The faces a publish was dropped on are the places their rooms hold in the session's table of
//! rooms ([`FaceSlots`]), with the mark of when the set was read: a face that took a place after
//! that is not one the publish was dropped on, whatever place it holds.

use alloc::vec::Vec;
use core::cell::Cell;
use core::mem::MaybeUninit;

use crate::bounded::{room, BoundedVec, CapacityFull, Lent, OnUse, SeqsGrow};
use crate::byte_cells::{zeroed_bytes, ByteBuf, CellFlag, LentByteCells};
use crate::publish_options::{PublishEncoding, PublishOptions};
use crate::qos::Priority;
use crate::sample::BoundedEncoding;

/// How many dropped publishes of each priority a session keeps for the faces they are still owed
/// to: the sizes of its transmission queues, as a message that finds its queue full is dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandedLimits {
    at_most: [usize; Priority::NUM],
}

impl HandedLimits {
    /// At most `at_most[p]` publishes of priority `p` kept at once.
    pub const fn new(at_most: [usize; Priority::NUM]) -> Self {
        Self { at_most }
    }

    /// Whether a publish of `priority` is kept beside the `held` of its priority kept already;
    /// one that is not is dropped on every face, the drop it already is.
    pub fn keeps(&self, priority: Priority, held: usize) -> bool {
        self.at_most
            .get(usize::from(priority.wire_byte()))
            .is_some_and(|most| held < *most)
    }
}

/// A set of the places of a session's table of rooms, `WORDS` words of bits, read when the
/// table's mark stood at [`Self::as_of`]: the faces a droppable publish was dropped on.
// `repr(C)`: the counts lie first, at the same offsets for every `WORDS`. Only the words up to the
// highest place inserted are written, and every walk reads them through `used`, so making a set
// writes no word and no walk is compiled against `WORDS`: only an insert asks the room, as a
// value read from memory (`bounded::room`). A set of one word is walked by the code a set of
// sixteen is: a capacity is data, not code.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct FaceSlots<const WORDS: usize> {
    as_of: u64,
    /// The words written, the first of the storage: every word past them is no place's. As wide
    /// as a half of the mark, so the two counts beside it fill one word on every target.
    used: u32,
    every: bool,
    words: [MaybeUninit<u64>; WORDS],
}

impl<const WORDS: usize> FaceSlots<WORDS> {
    /// No place, of a table whose mark stands at `as_of`, with nothing of the words written.
    pub const fn none(as_of: u64) -> Self {
        Self {
            as_of,
            used: 0,
            every: false,
            words: [const { MaybeUninit::uninit() }; WORDS],
        }
    }

    /// The set of the first `used` words `word` answers by their places, read at the mark `as_of`,
    /// of every face where `every`: one kept as words made again. No word past the room is asked.
    #[inline(always)]
    #[cfg(feature = "codec-push")]
    pub(crate) fn read(as_of: u64, used: u32, every: bool, word: impl Fn(usize) -> u64) -> Self {
        let mut set = Self::none(as_of);
        set.every = every;
        let mut at = 0usize;
        for to in set.words.iter_mut().take(used as usize) {
            to.write(word(at));
            at = at.wrapping_add(1);
        }
        set.used = at as u32;
        set
    }

    /// The words written: a walk of the set's places reads its bits there, and none past them.
    pub fn held(&self) -> &[u64] {
        // SAFETY: the first `used` words were written by `insert_bit`, which keeps `used` at most
        // the room, `WORDS`; a `MaybeUninit<u64>` has the layout of a `u64`.
        unsafe {
            core::slice::from_raw_parts(self.words.as_ptr().cast::<u64>(), self.used as usize)
        }
    }

    /// Add place `at`. A place past the set's words marks the set as every face's
    /// ([`Self::is_every`]): a publish dropped on a face the set cannot name is dropped on all.
    pub fn insert(&mut self, at: usize) {
        // SAFETY: the storage holds `room::<WORDS>()` words, `WORDS` of them, of which the first
        // `used` are written, and the set is borrowed alone.
        let named = unsafe {
            insert_bit(
                &mut self.used,
                self.words.as_mut_ptr().cast::<u64>(),
                room::<WORDS>(),
                at,
            )
        };
        if !named {
            self.every = true;
        }
    }

    /// Place `at` in the set where `named`, as [`Self::insert`] adds it, and out of it elsewhere. A
    /// set that stands for every face keeps every one.
    pub fn set(&mut self, at: usize, named: bool) {
        if named {
            self.insert(at);
            return;
        }
        if let Some((word, bit)) = bit_of(at) {
            if let Some(word) = self.held_mut().get_mut(word) {
                *word &= !bit;
            }
        }
    }

    /// [`Self::held`], to clear places in.
    fn held_mut(&mut self) -> &mut [u64] {
        // SAFETY: the first `used` words were written by `insert_bit`, which keeps `used` at most
        // the room, and the set is borrowed alone.
        unsafe {
            core::slice::from_raw_parts_mut(
                self.words.as_mut_ptr().cast::<u64>(),
                self.used as usize,
            )
        }
    }

    /// Whether the set names more than one place (`get_legs::several`). A set that stands for every
    /// face answers by those it names, as it is narrowed to none.
    #[inline(always)]
    pub fn names_several(&self) -> bool {
        crate::get_legs::several(self.held())
    }

    /// Narrow the places the set names to those `asks` keeps, or where `first` to the first of
    /// them alone, whether one was chosen so (`get_legs::narrowed`). A set that stands for every
    /// face keeps every one and chooses none.
    pub fn narrow(&mut self, first: bool, asks: impl FnMut(usize) -> bool) -> bool {
        if self.every {
            return false;
        }
        crate::get_legs::narrowed(self.held_mut(), first, asks)
    }

    /// Whether place `at` is in the set.
    pub fn contains(&self, at: usize) -> bool {
        self.every || holds_bit(self.held(), at)
    }

    /// How many places the set names.
    pub fn len(&self) -> usize {
        count_bits(self.held())
    }

    /// Whether the set names no place, nor every face.
    pub fn is_empty(&self) -> bool {
        // Read inline, no bit counted: every put asks it of the faces that had no room, which most
        // have written no word of.
        !self.every && self.held().iter().all(|word| *word == 0)
    }

    /// Whether the set names a place it has no word for, and so stands for every face.
    pub const fn is_every(&self) -> bool {
        self.every
    }

    /// The highest place the set names by its words, `None` where it names none: what a walk of
    /// its places in order stops at. A set of every face ([`Self::is_every`]) names no place past
    /// its words.
    pub fn last(&self) -> Option<usize> {
        let held = self.held();
        let (at, word) = held
            .iter()
            .enumerate()
            .rev()
            .find(|(_, word)| **word != 0)?;
        at.checked_mul(u64::BITS as usize)?
            .checked_add(word.ilog2() as usize)
    }

    /// The one place the set names, `None` where it names none, more than one or every face: what
    /// a send to one face reads in place of a walk of the set.
    pub fn only(&self) -> Option<usize> {
        if self.every {
            return None;
        }
        let mut only = None;
        for (at, word) in self.held().iter().enumerate() {
            if *word == 0 {
                continue;
            }
            if only.is_some() || !word.is_power_of_two() {
                return None;
            }
            only = at
                .checked_mul(u64::BITS as usize)?
                .checked_add(word.trailing_zeros() as usize);
        }
        only
    }

    /// The lowest place of the set at or after `from`, `None` past [`Self::last`]: the step of a
    /// walk of its places in order, which reads the words written and none past them. A set of
    /// every face ([`Self::is_every`]) is walked up to that place.
    pub fn next_from(&self, from: usize) -> Option<usize> {
        if self.every {
            return self.last().filter(|last| from <= *last).map(|_| from);
        }
        crate::get_legs::first_bit_from(self.held(), from)
    }

    /// Whether the face that took place `at` at the table's mark `since` is one of the set: its
    /// place is in the set and it held it when the set was read. The one reading of a set, which
    /// a face's own send state makes as the session's table of rooms does.
    pub fn names(&self, at: usize, since: u64) -> bool {
        since <= self.as_of && self.contains(at)
    }

    /// Whether the publish dropped on the set is owed to the face that took place `at` at the
    /// table's mark `since`: the face held its place when the set was read, as a transport that
    /// was there when the publish was made, and is not one of the set. A face that came after is
    /// owed nothing, as a transport that opened after a publish is not sent it.
    pub fn owes(&self, at: usize, since: u64) -> bool {
        since <= self.as_of && !self.contains(at)
    }

    /// The mark of the table of rooms when the set was read: a face that took its place after it
    /// is in no set read before.
    pub const fn as_of(&self) -> u64 {
        self.as_of
    }

    /// The same places, read at the table's mark `as_of`: a set kept across takes, handed to the
    /// one take that reads it as of that take.
    pub fn stamped(self, as_of: u64) -> Self {
        Self { as_of, ..self }
    }
}

/// The places of a session's faces whose link is up, kept as of the count of the changes of the
/// faces' links it was read at: what each take of a write or a get reads the faces it goes to
/// from, read off the faces again only once a change of their links moved the count. A count that
/// never moved reads no face up, as no link has come up at the open.
pub struct FacesUp<const WORDS: usize>(Cell<FaceSlots<WORDS>>);

impl<const WORDS: usize> FacesUp<WORDS> {
    /// No face up, as of the first count.
    pub const fn new() -> Self {
        Self(Cell::new(FaceSlots::none(0)))
    }

    /// The set kept, where it was read at the count `generation`; `None` once a change moved the
    /// count, and the faces are to be read again.
    pub fn kept(&self, generation: u64) -> Option<FaceSlots<WORDS>> {
        let kept = self.0.get();
        (kept.as_of() == generation).then_some(kept)
    }

    /// Keep `up`, the faces up as of the count that marks it, for the takes after.
    pub fn keep(&self, up: FaceSlots<WORDS>) {
        self.0.set(up);
    }
}

impl<const WORDS: usize> Default for FacesUp<WORDS> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const WORDS: usize> PartialEq for FaceSlots<WORDS> {
    /// The same mark and the same places: a word one set never wrote names no place, as a word of
    /// zero bits does.
    fn eq(&self, other: &Self) -> bool {
        self.as_of == other.as_of
            && self.every == other.every
            && same_bits(self.held(), other.held())
    }
}

impl<const WORDS: usize> Eq for FaceSlots<WORDS> {}

impl<const WORDS: usize> core::fmt::Debug for FaceSlots<WORDS> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("FaceSlots")
            .field("words", &self.held())
            .field("as_of", &self.as_of)
            .field("every", &self.every)
            .finish()
    }
}

/// Set the bit of place `at` in the words at `words`, a storage of `room` words of which the
/// first `*used` are written, each word from `*used` to the place's own written zero first:
/// whether the place has a word there. One body for every width, the room a value.
///
/// # Safety
/// `words` is valid for reads and writes of `room` words, the first `*used` of them written,
/// `*used` at most `room`, and nothing else reaches them for the call.
// Out of line: every set of every width inserts through this one body.
#[inline(never)]
unsafe fn insert_bit(used: &mut u32, words: *mut u64, room: usize, at: usize) -> bool {
    let Some((word, bit)) = bit_of(at).filter(|&(word, _)| word < room) else {
        return false;
    };
    while *used as usize <= word {
        // SAFETY: `*used` is at most `word`, below `room`, so the word lies in the storage.
        unsafe { words.add(*used as usize).write(0) };
        *used = used.saturating_add(1);
    }
    // SAFETY: `word` is below `*used`, a word written, and below `room`.
    unsafe { *words.add(word) |= bit };
    true
}

/// Whether the bit of place `at` is set in `words`; a place past them is not.
fn holds_bit(words: &[u64], at: usize) -> bool {
    bit_of(at).is_some_and(|(word, bit)| words.get(word).is_some_and(|held| (held & bit) != 0))
}

/// How many bits `words` set.
// Out of line: its loop over the words was a copy at each count of every width.
#[inline(never)]
fn count_bits(words: &[u64]) -> usize {
    words
        .iter()
        .map(|word| word.count_ones() as usize)
        .fold(0, usize::saturating_add)
}

/// Whether `a` and `b` set the same bits, a word past either's end read as zero bits.
fn same_bits(a: &[u64], b: &[u64]) -> bool {
    let word = |words: &[u64], at: usize| words.get(at).copied().unwrap_or(0);
    (0..a.len().max(b.len())).all(|at| word(a, at) == word(b, at))
}

/// The word of place `at` and its bit there.
fn bit_of(at: usize) -> Option<(usize, u64)> {
    let word = at.checked_shr(u64::BITS.trailing_zeros())?;
    let shift = u32::try_from(at & (u64::BITS as usize).wrapping_sub(1)).ok()?;
    Some((word, 1u64.checked_shl(shift)?))
}

/// How a kept publish names its key: by the text it was made on, or by the write filter of the
/// entity whose publish it is, whose row keeps the entity's key and its wire form, read back by the
/// holder that sends it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandedKey<'a> {
    /// The key's text, kept in the publish's place.
    Text(&'a str),
    /// The id of the write filter whose row names the key; nothing of the key is kept.
    Filter(u32),
}

impl<'a> From<&'a str> for HandedKey<'a> {
    fn from(text: &'a str) -> Self {
        Self::Text(text)
    }
}

/// One publish a session keeps for its other faces: its key (or the write filter whose row names
/// it), payload and attachment in a place of its own, of the table's storage `P`, the rest of its
/// options beside them, and the faces it was dropped on.
pub struct HandedLeg<const WORDS: usize, P: LegStorage<F> = Lent, F: CellFlag = Cell<bool>> {
    bytes: P::Place,
    key: usize,
    /// The write filter whose row names the key, `None` for a key kept as text.
    filter: Option<u32>,
    payload: usize,
    attachment: Option<usize>,
    encoding: Option<BoundedEncoding>,
    options: PublishOptions<'static>,
    dropped_on: FaceSlots<WORDS>,
}

impl<const WORDS: usize, P: LegStorage<F>, F: CellFlag> HandedLeg<WORDS, P, F> {
    /// The write filter whose row names the publish's key, `None` for a key kept as text
    /// ([`Self::keyexpr`]).
    pub fn filter(&self) -> Option<u32> {
        self.filter
    }

    /// The publish's key expression, empty for one named by its write filter ([`Self::filter`]).
    pub fn keyexpr(&self) -> &str {
        let key = P::bytes(&self.bytes).get(..self.key).unwrap_or_default();
        core::str::from_utf8(key).unwrap_or_default()
    }

    /// The publish's payload.
    pub fn payload(&self) -> &[u8] {
        let end = self.key.saturating_add(self.payload);
        P::bytes(&self.bytes).get(self.key..end).unwrap_or_default()
    }

    /// The publish's options as it was made with them: its encoding and attachment read where the
    /// leg keeps them.
    pub fn options(&self) -> PublishOptions<'_> {
        let mut options: PublishOptions<'_> = self.options.clone();
        options.encoding = self
            .encoding
            .as_ref()
            .map(|encoding| PublishEncoding::Lent(encoding.view()));
        options.attachment = self.attachment.and_then(|len| {
            let from = self.key.saturating_add(self.payload);
            P::bytes(&self.bytes).get(from..from.saturating_add(len))
        });
        options
    }

    /// The faces the publish was dropped on.
    pub fn dropped_on(&self) -> &FaceSlots<WORDS> {
        &self.dropped_on
    }

    /// The priority the publish is sent at.
    pub fn priority(&self) -> Priority {
        self.options.priority_band()
    }
}

/// Where a table of kept publishes keeps them, by the storage policy of its rows: the places each
/// publish's bytes lie in, claimed as a publish is kept and given back once it is sent. A type, so a
/// session that lends its tables at the open names no allocation, and one whose tables take their
/// memory on use names no lent table. `F` is the flag of a lent table's cells, the one form the
/// session's tables are lent in.
pub trait LegStorage<F: CellFlag = Cell<bool>>: SeqsGrow {
    /// What the table's places are taken from; by [`Default`], none.
    type Places: Default;

    /// A place one publish's bytes lie in.
    type Place;

    /// A place for a publish kept now; `None` when every place is held, or there is no memory for
    /// another, and the publish is not kept.
    fn claim(places: &mut Self::Places) -> Option<Self::Place>;

    /// `place`, its publish sent or not kept, back to `places` for the next.
    fn give_back(places: &mut Self::Places, place: Self::Place);

    /// The bytes of `place`.
    fn bytes(place: &Self::Place) -> &[u8];

    /// The bytes of `place`, to write a publish into.
    fn bytes_mut(place: &mut Self::Place) -> &mut [u8];
}

/// The places a session lent from the memory it reserved when it opened, while it lent some.
impl<F: CellFlag> LegStorage<F> for Lent {
    type Places = Option<LentByteCells<F>>;
    type Place = ByteBuf<F>;

    fn claim(places: &mut Option<LentByteCells<F>>) -> Option<ByteBuf<F>> {
        places.as_ref().and_then(LentByteCells::claim)
    }

    /// The place goes back to its table as it is dropped.
    fn give_back(_places: &mut Option<LentByteCells<F>>, _place: ByteBuf<F>) {}

    fn bytes(place: &ByteBuf<F>) -> &[u8] {
        place.as_slice()
    }

    fn bytes_mut(place: &mut ByteBuf<F>) -> &mut [u8] {
        place.as_mut_slice()
    }
}

/// The places of a table whose rows take their memory on use ([`OnUse`]): each a buffer of the
/// session's batch, taken of the heap when a publish finds every place taken before held, at most
/// as many as the table has rows, and kept once its publish is sent for the next. Unsized
/// ([`Default`]), it gives no place.
#[derive(Debug, Default)]
pub struct OwnPlaces {
    /// The bytes of each place.
    bytes: usize,
    /// The most places taken.
    count: usize,
    /// The places taken and not let go of: held by a publish, or spare.
    taken: usize,
    /// The places whose publishes were sent.
    spare: Vec<Vec<u8>>,
}

impl OwnPlaces {
    /// At most `count` places of `bytes` each, none taken.
    pub const fn sized(bytes: usize, count: usize) -> Self {
        Self {
            bytes,
            count,
            taken: 0,
            spare: Vec::new(),
        }
    }
}

// A place of the allocator's is lent no cell, so the form of the lent tables is none of its.
impl<F: CellFlag> LegStorage<F> for OnUse {
    type Places = OwnPlaces;
    type Place = Vec<u8>;

    /// A spare place, or one taken now while fewer than its count are; a place the heap has no
    /// room for is none.
    fn claim(places: &mut OwnPlaces) -> Option<Vec<u8>> {
        if let Some(place) = places.spare.pop() {
            return Some(place);
        }
        if places.taken >= places.count {
            return None;
        }
        let place = zeroed_bytes(places.bytes)?;
        places.taken = places.taken.saturating_add(1);
        Some(place)
    }

    /// Kept for the next publish; let go of, and no longer counted, where the heap has no room to
    /// list it.
    fn give_back(places: &mut OwnPlaces, place: Vec<u8>) {
        if places.spare.try_reserve(1).is_ok() {
            places.spare.push(place);
        } else {
            places.taken = places.taken.saturating_sub(1);
        }
    }

    fn bytes(place: &Vec<u8>) -> &[u8] {
        place
    }

    fn bytes_mut(place: &mut Vec<u8>) -> &mut [u8] {
        place
    }
}

/// The publishes a session keeps for its other faces, in the order they were kept: a place for
/// each, and a row for each, as many rows as places, both of the storage `P` ([`LegStorage`]). A
/// session that keeps none has neither ([`Default`]).
pub struct HandedLegs<const WORDS: usize, P: LegStorage<F> = Lent, F: CellFlag = Cell<bool>> {
    places: P::Places,
    legs: BoundedVec<HandedLeg<WORDS, P, F>, { usize::MAX }, P>,
}

impl<const WORDS: usize, P: LegStorage<F>, F: CellFlag> Default for HandedLegs<WORDS, P, F> {
    fn default() -> Self {
        Self {
            places: P::Places::default(),
            legs: BoundedVec::default(),
        }
    }
}

// SAFETY: the table's places and rows lie in memory the session reserved, used by nothing but this
// table, and its holder reaches the table only under one lock: a place is claimed and given back,
// and a row pushed and taken, by one thread at a time. A leg taken out stays with the thread that
// took it and is given back under the same lock (`HandedLegs::give_back`).
unsafe impl<const WORDS: usize, F: CellFlag> Send for HandedLegs<WORDS, Lent, F> {}

// SAFETY: the table's places and rows are allocations of its own, reached by nothing but this
// table, and its holder reaches the table only under one lock, as the lent form's; a leg keeps no
// borrow, its encoding and attachment copied into the leg (`HandedLegs::keep`).
unsafe impl<const WORDS: usize, F: CellFlag> Send for HandedLegs<WORDS, OnUse, F> {}

impl<const WORDS: usize, F: CellFlag> HandedLegs<WORDS, Lent, F> {
    /// The publishes a session keeps in `places`, one to a place, each with its row of `legs`.
    /// The places are a table of the rows' own flag: a table of another form, whose claims and
    /// releases are not of the kind the rows' holders make, is refused:
    ///
    /// ```compile_fail,E0308
    /// use core::cell::Cell;
    /// use core::sync::atomic::AtomicBool;
    /// use wz_session_core::bounded::{BoundedVec, Lent};
    /// use wz_session_core::byte_cells::LentByteCells;
    /// use wz_session_core::handed::{HandedLeg, HandedLegs};
    /// fn over_another_form(
    ///     places: LentByteCells<Cell<bool>>,
    ///     legs: BoundedVec<HandedLeg<1, Lent, AtomicBool>, { usize::MAX }, Lent>,
    /// ) -> HandedLegs<1, Lent, AtomicBool> {
    ///     HandedLegs::over(places, legs)
    /// }
    /// ```
    ///
    /// where a table of the rows' own flag is taken:
    ///
    /// ```
    /// use core::sync::atomic::AtomicBool;
    /// use wz_session_core::bounded::{BoundedVec, Lent};
    /// use wz_session_core::byte_cells::LentByteCells;
    /// use wz_session_core::handed::{HandedLeg, HandedLegs};
    /// fn over_its_form(
    ///     places: LentByteCells<AtomicBool>,
    ///     legs: BoundedVec<HandedLeg<1, Lent, AtomicBool>, { usize::MAX }, Lent>,
    /// ) -> HandedLegs<1, Lent, AtomicBool> {
    ///     HandedLegs::over(places, legs)
    /// }
    /// let _ = over_its_form;
    /// ```
    pub fn over(
        places: LentByteCells<F>,
        legs: BoundedVec<HandedLeg<WORDS, Lent, F>, { usize::MAX }, Lent>,
    ) -> Self {
        Self {
            places: Some(places),
            legs,
        }
    }
}

impl<const WORDS: usize, F: CellFlag> HandedLegs<WORDS, OnUse, F> {
    /// At most `legs` publishes, each in a place of `place_bytes`: the rows taken at the first
    /// publish kept, all of them at once, and each place as it is first needed.
    pub const fn counted(place_bytes: usize, legs: usize) -> Self {
        Self {
            places: OwnPlaces::sized(place_bytes, legs),
            legs: BoundedVec::counted(legs),
        }
    }
}

impl<const WORDS: usize, P: LegStorage<F>, F: CellFlag> HandedLegs<WORDS, P, F> {
    /// Whether no publish is kept.
    pub fn is_empty(&self) -> bool {
        self.legs.is_empty()
    }

    /// How many kept publishes are sent at `priority`.
    pub fn held_at(&self, priority: Priority) -> usize {
        self.legs
            .iter()
            .filter(|leg| leg.priority() == priority)
            .count()
    }

    /// Keep the publish of `payload` on `keyexpr` with `options`, dropped on `dropped_on`:
    /// `false`, keeping nothing, when no place is free or none can be taken, no row can be, the
    /// publish is longer than a place, its encoding's schema is longer than a kept encoding
    /// holds, or it is addressed to a set of nodes, which it borrows for its call alone and a kept
    /// copy would not hold, so the holder that sent it would send it to every face. A place claimed
    /// for a publish not kept is given back. A key named by a write filter keeps no text
    /// ([`HandedKey::Filter`]).
    pub fn keep<'k>(
        &mut self,
        keyexpr: impl Into<HandedKey<'k>>,
        payload: &[u8],
        options: &PublishOptions<'_>,
        dropped_on: FaceSlots<WORDS>,
    ) -> bool {
        if dropped_on.is_every() || options.target_nodes().is_some() {
            return false;
        }
        let (kept, encoding, attachment) = options.lend_apart();
        let Ok(encoding) = encoding.map(BoundedEncoding::of).transpose() else {
            return false;
        };
        let Some(mut bytes) = P::claim(&mut self.places) else {
            return false;
        };
        let (key, filter) = match keyexpr.into() {
            HandedKey::Text(text) => (text.as_bytes(), None),
            HandedKey::Filter(id) => (&[][..], Some(id)),
        };
        if !write_parts(
            P::bytes_mut(&mut bytes),
            [key, payload, attachment.unwrap_or_default()],
        ) {
            P::give_back(&mut self.places, bytes);
            return false;
        }
        let leg = HandedLeg {
            bytes,
            key: key.len(),
            filter,
            payload: payload.len(),
            attachment: attachment.map(<[u8]>::len),
            encoding,
            options: kept,
            dropped_on,
        };
        match self.legs.push(leg) {
            Ok(()) => true,
            Err(CapacityFull(leg)) => {
                P::give_back(&mut self.places, leg.bytes);
                false
            }
        }
    }

    /// Keep the publish as [`Self::keep`] does, within `limits`: `false`, keeping nothing, where
    /// its priority keeps as many publishes already as `limits` allows it, as a message that
    /// finds its transmission queue full is dropped.
    pub fn keep_within<'k>(
        &mut self,
        limits: &HandedLimits,
        keyexpr: impl Into<HandedKey<'k>>,
        payload: &[u8],
        options: &PublishOptions<'_>,
        dropped_on: FaceSlots<WORDS>,
    ) -> bool {
        let priority = options.priority_band();
        limits.keeps(priority, self.held_at(priority))
            && self.keep(keyexpr, payload, options, dropped_on)
    }

    /// The first publish kept, taken out to be sent. Its taker gives it back under the same lock it
    /// took it under ([`Self::give_back`]), so that its place is free for the next.
    pub fn take_first(&mut self) -> Option<HandedLeg<WORDS, P, F>> {
        if self.legs.is_empty() {
            None
        } else {
            Some(self.legs.remove(0))
        }
    }

    /// Give back `leg`'s place: what a taker does once it has sent it.
    pub fn give_back(&mut self, leg: HandedLeg<WORDS, P, F>) {
        P::give_back(&mut self.places, leg.bytes);
    }

    /// Give back every place: what the session does before it lets go of the memory they lie in.
    pub fn clear(&mut self) {
        while let Some(leg) = self.legs.pop() {
            P::give_back(&mut self.places, leg.bytes);
        }
    }
}

/// Write `parts` one after the other at the start of `into`: `false` when they are longer.
fn write_parts(into: &mut [u8], parts: [&[u8]; 3]) -> bool {
    let mut at = 0usize;
    for part in parts {
        let Some(end) = at.checked_add(part.len()) else {
            return false;
        };
        let Some(room) = into.get_mut(at..end) else {
            return false;
        };
        room.copy_from_slice(part);
        at = end;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bounded::{Arena, ARENA_ALIGN};
    use crate::sample::QosLevel;
    use core::alloc::Layout;
    use core::ptr::NonNull;

    const WORDS: usize = 2;

    /// A set stamped at another mark names the same places as of that mark, and the set it was
    /// stamped from keeps its own. Turned red by a stamp that drops a place or keeps the old mark.
    #[test]
    fn a_stamped_set_names_its_places_as_of_the_new_mark() {
        let mut kept = FaceSlots::<WORDS>::none(3);
        kept.insert(1);
        kept.insert(70);
        let taken = kept.stamped(9);
        assert_eq!(taken.as_of(), 9);
        assert!(taken.contains(1) && taken.contains(70) && !taken.contains(2));
        assert!(taken.names(1, 9) && !taken.names(1, 10));
        assert!(!kept.names(1, 9), "the kept set reads as of its own mark");
        assert_eq!(taken.len(), 2);
    }

    /// A set that stands for every face is narrowed to none and chooses none, as it cannot name the
    /// faces it would leave out. The CONTROL is the same places in a set that names each. Turned red
    /// by a narrowing that reads the words of such a set.
    #[test]
    fn a_set_of_every_face_is_not_narrowed() {
        for past in [false, true] {
            let mut set = FaceSlots::<WORDS>::none(3);
            set.insert(1);
            set.insert(2);
            if past {
                set.insert(WORDS * 64);
            }
            assert_eq!(set.narrow(true, |at| at == 2), !past);
            assert_eq!((set.contains(1), set.contains(2)), (past, true));
        }
    }

    /// The faces up are kept for the count of the links' changes they were read at: a take under
    /// that count reads the kept set, one under a new count finds none until the set read at it is
    /// kept, and the first count holds no face up. Turned red by a set found past a change of the
    /// count, or by a set kept under another mark than its own.
    #[test]
    fn the_faces_up_are_kept_until_the_count_of_the_links_changes_moves() {
        let up = FacesUp::<WORDS>::new();
        assert!(
            up.kept(0).is_some_and(|set| set.is_empty()),
            "no face is up at the open"
        );
        assert!(up.kept(4).is_none());
        let mut read = FaceSlots::none(4);
        read.insert(3);
        up.keep(read);
        assert!(up.kept(4) == Some(read));
        assert!(up.kept(0).is_none() && up.kept(5).is_none());
        let mut moved = FaceSlots::none(5);
        moved.insert(9);
        up.keep(moved);
        assert!(up.kept(4).is_none());
        assert!(up
            .kept(5)
            .is_some_and(|set| set.contains(9) && !set.contains(3)));
    }

    /// An arena of `bytes` the test never gives back.
    fn arena(bytes: usize) -> Arena {
        let layout = Layout::from_size_align(bytes, ARENA_ALIGN).expect("a layout");
        // SAFETY: the layout is of a nonzero size.
        let base = NonNull::new(unsafe { alloc::alloc::alloc_zeroed(layout) }).expect("memory");
        // SAFETY: the memory is aligned to `ARENA_ALIGN`, `bytes` long, used by nothing else and
        // never given back.
        unsafe { Arena::over(base, bytes) }
    }

    fn table(arena: &mut Arena, places: usize, place_bytes: usize) -> HandedLegs<WORDS> {
        let cells = arena
            .lend_byte_cells(place_bytes, places)
            .expect("the arena holds the places");
        let legs = arena.lend(places).expect("the arena holds the rows");
        HandedLegs::over(cells, legs)
    }

    /// A table beside the sender of its publishes, in every schedule and every store each step may
    /// read that the model checker searches.
    #[cfg(feature = "model")]
    mod schedules {
        use super::*;
        use std::sync::atomic::{AtomicUsize as Seen, Ordering};
        use std::sync::Arc;
        use wz_host_sync::atomic::AtomicBool;
        use wz_host_sync::model::{check, scope, switch_point};

        /// A table of the atomic hold keeps each publish for a sender on another thread, which
        /// gives its place back by dropping the leg while the table keeps the next publishes: a
        /// place the sender still holds is never kept into, so the sender reads the payload that
        /// was kept for as long as it holds it. The CONTROLs are that a keep beside the sender was
        /// refused in some schedule and took a place given back in another. Turned red by a keep
        /// that claims a cell its flag marks held, or a drop that frees the place before the
        /// sender is done with it.
        #[test]
        fn a_table_never_keeps_into_a_place_its_sender_on_another_thread_holds() {
            let keeps = Arc::new([Seen::new(0), Seen::new(0)]);
            let counted = Arc::clone(&keeps);
            check(move || {
                let mut arena = arena(1 << 12);
                let cells = arena
                    .lend_byte_cells_of::<AtomicBool>(32, 2)
                    .expect("the arena holds the places");
                let legs = arena.lend(2).expect("the arena holds the rows");
                let mut handed = HandedLegs::<WORDS, Lent, AtomicBool>::over(cells, legs);
                let mut publish = |stamp: u64| {
                    handed
                        .keep(
                            "demo/a",
                            &stamp.to_le_bytes(),
                            &PublishOptions::put(),
                            FaceSlots::none(0),
                        )
                        .then(|| handed.take_first().expect("the publish just kept"))
                };
                let first = [0, 1].map(|stamp| publish(stamp).expect("both places are free"));
                scope(|threads| {
                    threads.spawn(move || {
                        for (leg, stamp) in first.into_iter().zip(0u64..) {
                            assert_eq!(leg.payload(), &stamp.to_le_bytes(), "what was kept");
                            switch_point();
                            assert_eq!(leg.payload(), &stamp.to_le_bytes(), "while it is held");
                            drop(leg);
                        }
                    });
                    for stamp in 2..4u64 {
                        let leg = publish(stamp);
                        counted[usize::from(leg.is_some())].fetch_add(1, Ordering::Relaxed);
                        if let Some(leg) = leg {
                            assert_eq!(leg.payload(), &stamp.to_le_bytes());
                        }
                    }
                });
                let again = [4, 5].map(|stamp| publish(stamp).is_some());
                assert_eq!(again, [true, true], "every place given back");
            });
            assert!(
                keeps.iter().all(|seen| seen.load(Ordering::Relaxed) > 0),
                "CONTROL: {keeps:?}"
            );
        }
    }

    /// A set of one place names it as its only one, in any word, and a set of none, of two in one
    /// word or in two, or of every face names none. Turned red by a set of two read as one, whose
    /// second face a send to the one would miss.
    #[test]
    fn a_set_names_its_only_place_and_none_where_it_holds_more() {
        let of = |places: &[usize]| {
            let mut set = FaceSlots::<WORDS>::none(0);
            for at in places {
                set.insert(*at);
            }
            set
        };
        for at in [0, 5, 63, 64, 127] {
            assert_eq!(of(&[at]).only(), Some(at));
        }
        for places in [&[][..], &[3, 4], &[3, 64], &[WORDS * 64]] {
            assert_eq!(of(places).only(), None, "{places:?}");
        }
    }

    /// A kept publish is read back as it was made, its attachment and the faces it was dropped on
    /// with it, in the order kept; one past the places, or longer than a place, is not kept; and a
    /// place given back is kept into again. Turned red by a place left claimed after its leg is
    /// given back, or parts read back out of their places.
    #[test]
    fn a_kept_publish_reads_back_whole_and_its_place_comes_back() {
        let mut arena = arena(1 << 14);
        reads_back_whole(table(&mut arena, 2, 32));
    }

    /// A publish named by its write filter keeps no key text: it reads back the filter's id, an
    /// empty key and its payload whole, and one kept by text reads back no filter. Turned red by a
    /// filter's publish that keeps the key's bytes, or a text publish that reads back a filter.
    #[test]
    fn a_publish_named_by_its_filter_keeps_the_filter_and_no_key() {
        let mut arena = arena(1 << 14);
        let mut handed = table(&mut arena, 2, 32);
        assert!(handed.keep(
            HandedKey::Filter(7),
            b"one",
            &PublishOptions::put(),
            FaceSlots::none(0)
        ));
        assert!(handed.keep("demo/b", b"two", &PublishOptions::put(), FaceSlots::none(0)));
        let first = handed.take_first().expect("the filter's publish");
        assert_eq!(first.filter(), Some(7));
        assert_eq!(first.keyexpr(), "");
        assert_eq!(first.payload(), b"one");
        handed.give_back(first);
        let second = handed.take_first().expect("the text publish");
        assert_eq!(second.filter(), None);
        assert_eq!(second.keyexpr(), "demo/b");
        handed.give_back(second);
    }

    /// A publish addressed to a set of nodes is not kept and takes no place, and the next publish
    /// still finds one. Turned red by a kept copy of a publish whose set the copy drops.
    #[cfg(feature = "publish-targets")]
    #[test]
    fn a_publish_addressed_to_a_set_of_nodes_is_not_kept() {
        let mut arena = arena(1 << 14);
        let mut handed = table(&mut arena, 1, 32);
        let ids = [[0xc1; 16], [0xc2; 16]];
        let nodes = crate::peer_target::TargetNodes::new(&ids).expect("two nodes");
        assert!(!handed.keep(
            "demo/a",
            b"one",
            &PublishOptions::put().with_target_nodes(nodes),
            FaceSlots::none(0)
        ));
        assert!(handed.is_empty());
        assert!(
            handed.keep("demo/a", b"one", &PublishOptions::put(), FaceSlots::none(0)),
            "CONTROL: the one place is still free"
        );
    }

    /// A place taken out of a set is named no more and every other place of it still is; one the set
    /// does not name, in its words or past them, leaves it as it was; and a set of every face keeps
    /// naming a place taken out. Turned red by a bit cleared at another place, or a word past the
    /// set's written ones read.
    #[test]
    fn a_place_taken_out_of_a_set_leaves_the_others() {
        let mut set = FaceSlots::<WORDS>::none(0);
        for at in [1, 3, 64] {
            set.set(at, true);
        }
        set.set(3, false);
        assert!(!set.contains(3));
        assert!(set.contains(1) && set.contains(64), "the others stay");
        set.set(2, false);
        set.set(1000, false);
        assert_eq!((set.len(), set.is_every()), (2, false), "nothing else goes");
        set.set(64, false);
        set.set(1, false);
        assert!(set.is_empty());
        let mut low = FaceSlots::<WORDS>::none(0);
        low.set(1, true);
        low.set(64, false);
        assert_eq!(low.len(), 1, "a word not written is not read");
        let mut every = FaceSlots::<WORDS>::none(0);
        every.set(1000, true);
        every.set(1, false);
        assert!(every.is_every() && every.contains(1));
    }

    /// The highest place a set names is read from its words, across words; a set that names none
    /// has none. Turned red by a bit counted from the wrong
    /// end of its word, or a word past the first not walked.
    #[test]
    fn a_sets_last_place_is_its_highest() {
        let mut set = FaceSlots::<WORDS>::none(0);
        assert_eq!(set.last(), None, "an empty set has no last place");
        set.insert(0);
        assert_eq!(set.last(), Some(0));
        set.insert(5);
        set.insert(3);
        assert_eq!(set.last(), Some(5), "the highest, not the last inserted");
        set.insert(64 + 2);
        assert_eq!(set.last(), Some(66), "a place of the second word");
        let mut low = FaceSlots::<WORDS>::none(0);
        low.insert(64 + 1);
        assert_eq!(
            low.last(),
            Some(65),
            "CONTROL: an empty first word is passed"
        );
    }

    /// A walk by steps names each place of a set once, in order and across its words, and ends
    /// past the last; a set that names none has no step. A set of every face is walked through
    /// every place up to its last. CONTROL: the places inserted out of order. Turned red by a step
    /// that answers a place before `from`, one the set does not name, or none where one is left.
    #[test]
    fn a_walk_by_steps_names_each_place_of_a_set_once() {
        fn walked<const N: usize>(set: &FaceSlots<N>) -> Vec<usize> {
            let mut places = Vec::new();
            let mut from = 0;
            while let Some(at) = set.next_from(from) {
                places.push(at);
                from = at + 1;
            }
            places
        }
        let mut set = FaceSlots::<WORDS>::none(0);
        assert_eq!(walked(&set), [0; 0], "an empty set has no step");
        for at in [66, 0, 5] {
            set.insert(at);
        }
        assert_eq!(walked(&set), [0, 5, 66]);
        assert_eq!(set.next_from(usize::MAX), None, "past every word");
        let mut every = FaceSlots::<WORDS>::none(0);
        every.insert(2);
        every.insert(WORDS * 64);
        assert!(every.is_every(), "CONTROL: a place past the words");
        assert_eq!(walked(&every), [0, 1, 2], "every place up to its last");
    }

    /// The same where the table takes its memory on use: its rows and its places its own, two of
    /// each, places of 32 bytes. Turned red by a place given back that the next publish does not
    /// find, or a place taken past the count.
    #[test]
    fn a_publish_kept_in_its_own_place_reads_back_whole_and_its_place_comes_back() {
        reads_back_whole(HandedLegs::<WORDS, OnUse>::counted(32, 2));
    }

    /// Two publishes kept in `handed`, a table of two places of 32 bytes, read back whole and in
    /// order, a third and one longer than a place refused, and a place given back kept into.
    fn reads_back_whole<P: LegStorage>(mut handed: HandedLegs<WORDS, P>) {
        let mut dropped = FaceSlots::<WORDS>::none(3);
        dropped.insert(1);
        let attached = *b"att";
        // Set apart from `with_attachment`, which a build without `pubsub-attachment` has not: the
        // table keeps what the options carry whichever setter put it there.
        let mut options = PublishOptions::put();
        options.attachment = Some(&attached);
        assert!(handed.keep("demo/a", b"one", &options, dropped));
        assert!(handed.keep("demo/b", b"two", &PublishOptions::put(), FaceSlots::none(3)));
        assert!(
            !handed.keep(
                "demo/c",
                b"three",
                &PublishOptions::put(),
                FaceSlots::none(3)
            ),
            "a third publish finds no place"
        );
        let first = handed.take_first().expect("the first kept");
        assert_eq!(first.keyexpr(), "demo/a");
        assert_eq!(first.payload(), b"one");
        assert_eq!(first.options().attachment, Some(&attached[..]));
        assert!(first.dropped_on().contains(1));
        assert!(!first.dropped_on().contains(0));
        handed.give_back(first);
        assert!(
            handed.keep(
                "demo/c",
                b"three",
                &PublishOptions::put(),
                FaceSlots::none(3)
            ),
            "the place given back is kept into"
        );
        assert!(
            !handed.keep(
                "demo/d",
                &[0; 40],
                &PublishOptions::put(),
                FaceSlots::none(3)
            ),
            "a publish longer than a place is not kept"
        );
        assert_eq!(
            handed.take_first().map(|leg| leg.payload() == b"two"),
            Some(true)
        );
    }

    /// A publish is kept below its priority's limit and not at it; a priority with no room keeps
    /// none, and the limits of the priorities are apart.
    #[test]
    fn a_publish_is_kept_below_its_prioritys_limit() {
        let mut at_most = [2; Priority::NUM];
        at_most[usize::from(Priority::Background.wire_byte())] = 0;
        let limits = HandedLimits::new(at_most);
        assert!(limits.keeps(Priority::Data, 0));
        assert!(limits.keeps(Priority::Data, 1));
        assert!(!limits.keeps(Priority::Data, 2));
        assert!(!limits.keeps(Priority::Data, 3));
        assert!(!limits.keeps(Priority::Background, 0));
        assert!(limits.keeps(Priority::RealTime, 1));
    }

    /// A publish past its priority's limit is not kept and takes no place, while a publish of
    /// another priority still is, and a place given back makes room again. Red if the limit is
    /// read off the whole table rather than the priority, or a refused publish holds a place.
    #[test]
    fn a_publish_past_its_prioritys_limit_is_not_kept() {
        let mut arena = arena(1 << 14);
        let mut handed = table(&mut arena, 3, 32);
        let mut at_most = [1; Priority::NUM];
        at_most[usize::from(Priority::Background.wire_byte())] = 0;
        let limits = HandedLimits::new(at_most);
        let put = PublishOptions::put();
        assert_eq!(put.priority_band(), Priority::Data);
        assert!(handed.keep_within(&limits, "demo/a", b"one", &put, FaceSlots::none(0)));
        assert!(
            !handed.keep_within(&limits, "demo/b", b"two", &put, FaceSlots::none(0)),
            "the priority keeps its one already"
        );
        assert_eq!(handed.held_at(Priority::Data), 1);
        let mut urgent = PublishOptions::put();
        urgent.qos = Some(QosLevel::DEFAULT.with_priority(Priority::RealTime));
        assert!(
            handed.keep_within(&limits, "demo/c", b"three", &urgent, FaceSlots::none(0)),
            "another priority has a limit of its own"
        );
        let mut idle = PublishOptions::put();
        idle.qos = Some(QosLevel::DEFAULT.with_priority(Priority::Background));
        assert!(!handed.keep_within(&limits, "demo/d", b"four", &idle, FaceSlots::none(0)));
        let first = handed.take_first().expect("the first kept");
        handed.give_back(first);
        assert!(handed.keep_within(&limits, "demo/b", b"two", &put, FaceSlots::none(0)));
    }

    /// A set names a place's face only when that face held the place when the set was read, and
    /// the publish is owed only to a face that was there then and is not named. Turned red by a set
    /// that names a face that came after it, or a publish owed to a face that came after it.
    #[test]
    fn a_set_names_only_the_faces_that_held_their_places_when_it_was_read() {
        let mut set = FaceSlots::<WORDS>::none(5);
        set.insert(3);
        assert!(set.names(3, 5), "the face that held the place then");
        assert!(set.names(3, 1));
        assert!(
            !set.names(3, 6),
            "a face that took the place after the set was read"
        );
        assert!(!set.names(4, 1), "a place the set does not hold");
        assert!(
            set.owes(4, 1),
            "a face that was there and not dropped on is owed it"
        );
        assert!(!set.owes(3, 1), "a face it was dropped on is owed nothing");
        assert!(
            !set.owes(4, 6),
            "a face that came after the set is owed nothing"
        );
        assert_eq!(set.len(), 1);
        assert!(!set.is_empty());
    }

    /// A set writes the words up to the highest place inserted, in whatever order the places
    /// come, and names those places alone; two sets of the same places and mark are equal, and a
    /// set of another mark is not. Turned red by a word left unwritten below a later place (a
    /// place read off memory never written), or a set that names a place of a word written zero.
    #[test]
    fn a_set_writes_its_words_up_to_its_highest_place_in_any_order() {
        let empty = FaceSlots::<WORDS>::none(4);
        assert!(empty.is_empty());
        assert_eq!(empty.len(), 0);
        assert!(!empty.contains(0));
        let mut set = FaceSlots::<WORDS>::none(4);
        set.insert(70);
        set.insert(3);
        assert!(set.contains(70));
        assert!(set.contains(3));
        assert!(!set.contains(4), "a place of the word written zero");
        assert!(!set.contains(71));
        assert_eq!(set.len(), 2);
        assert!(!set.is_every());
        let mut other = FaceSlots::<WORDS>::none(4);
        other.insert(3);
        assert_ne!(set, other, "CONTROL: a set of fewer places");
        other.insert(70);
        assert_eq!(set, other);
        let mut later = FaceSlots::<WORDS>::none(5);
        later.insert(3);
        later.insert(70);
        assert_ne!(set, later, "a set read at another mark");
    }

    /// A set past its words stands for every face, and a publish dropped on every face is not
    /// kept; a table of no place keeps nothing. Turned red by a place past the words dropped
    /// silently, which would send the publish to the face it was dropped on.
    #[test]
    fn a_set_past_its_words_is_every_face_and_keeps_nothing() {
        let mut set = FaceSlots::<WORDS>::none(0);
        set.insert(WORDS * 64);
        assert!(set.is_every());
        assert!(set.contains(0));
        let mut arena = arena(1 << 12);
        let mut handed = table(&mut arena, 1, 32);
        assert!(!handed.keep("demo/a", b"x", &PublishOptions::put(), set));
        let mut none = HandedLegs::<WORDS>::default();
        assert!(!none.keep("demo/a", b"x", &PublishOptions::put(), FaceSlots::none(0)));
        assert!(none.is_empty());
    }

    /// A table that takes its memory on use takes nothing when it is made, its rows at its first
    /// publish, a place for each publish that finds every place taken before held and none past its
    /// count, and keeps a place given back for the next. Turned red by rows taken when the table is
    /// made, a place taken past the count, or a place given back let go of.
    #[test]
    fn an_own_table_takes_its_rows_at_its_first_publish_and_no_place_past_its_count() {
        let mut handed = HandedLegs::<WORDS, OnUse>::counted(32, 2);
        assert!(!handed.legs.holds_rows(), "a table made takes no row");
        assert_eq!(handed.places.taken, 0, "nor any place");
        assert!(handed.keep("demo/a", b"one", &PublishOptions::put(), FaceSlots::none(0)));
        assert!(handed.legs.holds_rows(), "the first publish takes the rows");
        assert_eq!(handed.places.taken, 1, "and one place");
        assert!(handed.keep("demo/b", b"two", &PublishOptions::put(), FaceSlots::none(0)));
        assert!(
            !handed.keep(
                "demo/c",
                b"three",
                &PublishOptions::put(),
                FaceSlots::none(0)
            ),
            "a third publish finds no place"
        );
        assert_eq!(handed.places.taken, 2, "no place past the count");
        let first = handed.take_first().expect("the first kept");
        handed.give_back(first);
        assert_eq!(handed.places.spare.len(), 1, "a place given back is kept");
        assert!(handed.keep(
            "demo/c",
            b"three",
            &PublishOptions::put(),
            FaceSlots::none(0)
        ));
        assert_eq!(
            (handed.places.taken, handed.places.spare.len()),
            (2, 0),
            "the place given back is the one kept into"
        );
        handed.clear();
        assert_eq!(
            (handed.places.taken, handed.places.spare.len()),
            (2, 2),
            "clearing gives every place back"
        );
        assert!(handed.is_empty());
    }

    /// A table sized to nothing keeps nothing, and a place the heap has no room for is a publish not
    /// kept, which takes no row: the refusal is a value. Turned red by a place made by a path that
    /// ends the process when the heap refuses it, or rows taken before the place they would hold.
    #[test]
    fn a_place_the_heap_refuses_keeps_nothing_and_takes_no_row() {
        let mut none = HandedLegs::<WORDS, OnUse>::default();
        assert!(!none.keep("demo/a", b"x", &PublishOptions::put(), FaceSlots::none(0)));
        assert!(!none.legs.holds_rows() && none.places.taken == 0);
        let mut refused = HandedLegs::<WORDS, OnUse>::counted(usize::MAX, 1);
        assert!(
            !refused.keep("demo/a", b"x", &PublishOptions::put(), FaceSlots::none(0)),
            "a place the heap has no room for keeps nothing"
        );
        assert!(!refused.legs.holds_rows(), "and takes no row");
        assert_eq!(refused.places.taken, 0);
        assert!(refused.is_empty());
    }
}
