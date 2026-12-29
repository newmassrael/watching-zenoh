// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The put each write filter's plan prepared ([`HeldPuts`]): kept by a take, one at a time under
//! the session's lock, and read by a put with no lock, as a copy it knows to be whole by one word
//! the take writes on either side of its slot, beside a mark of the places that keep one, which a
//! hold of the session's lock clears.

use core::mem::{size_of, MaybeUninit};
use core::ptr::{slice_from_raw_parts_mut, NonNull};

use super::*;
use crate::atomic::{fence, AtomicPtr, AtomicUsize};
use crate::handed::FaceSlots;
use crate::lent_push::{KeptHead, PutHead};
use crate::named_key::NamedKey;
use crate::publish_options::SendAs;
use crate::qos::{CongestionControl, Priority};
use crate::sample::QosLevel;
use crate::wire_id::ExprId;
use crate::wire_key::MappedId;

/// One row's put, as the take that kept it read it ([`HeldPuts::read`]): how it rides, and either
/// the head it is written from and the faces it goes to, or what the session's groups are told its
/// key by. A copy, which the next keep does not write over, of the words its slot keeps: each part
/// is made of them where it is asked, so a head is laid once, whole, where its put is written from.
/// The faces it goes to are read beside it, as they are walked where they lie and these are not.
#[derive(Clone, Copy)]
pub struct Kept {
    /// The text of the row's key, where the session's key arena keeps it.
    key: NonNull<str>,
    /// How the put rides, [`TO_GROUPS`] set where it goes to the session's groups.
    rides: Rides,
    /// The head's bytes, none for a put of the groups.
    head: u64,
    /// The declaration the key is named by.
    id: ExprId,
}

impl Kept {
    /// The text of the filter's key.
    ///
    /// # Safety
    /// The row the put was kept for stands for `'k`: its text lies in the session's key arena,
    /// unmoved while the row stands. A put of the row's own entity holds this, as the entity's
    /// owner, the one that lets the row go, cannot while its put runs.
    #[inline(always)]
    pub unsafe fn text<'k>(&self) -> &'k str {
        // SAFETY: the caller's contract.
        unsafe { self.key.as_ref() }
    }

    /// The filter's key, named by the declaration the head was written for: `None` for a put of
    /// the groups, and for a head that names no declaration.
    ///
    /// # Safety
    /// As for [`Self::text`].
    #[inline(always)]
    pub unsafe fn named<'k>(&self) -> Option<NamedKey<'k>> {
        // SAFETY: the caller's contract.
        NamedKey::by_id(unsafe { self.text() }, MappedId::new(self.head()?.0.id())?)
    }

    /// The Put's head, as a link judged it, `None` for a put of the groups.
    #[inline(always)]
    pub fn head(&self) -> Option<KeptHead> {
        if self.rides.has(TO_GROUPS) {
            return None;
        }
        let len = (self.rides.0 >> HEAD_LEN_AT) as u8 & 0xf;
        Some(KeptHead(PutHead::of_words(
            self.head,
            len,
            self.id,
            self.rides.qos(),
        )))
    }

    /// The declaration the groups are told the key by, `0` for the literal key, and the QoS byte
    /// the put states, if any: `None` for a put of the faces.
    #[inline(always)]
    pub fn of_groups(&self) -> Option<(ExprId, Option<QosLevel>)> {
        let states = self.rides.has(HAS_QOS);
        self.rides
            .has(TO_GROUPS)
            .then(|| (self.id, states.then(|| self.rides.qos())))
    }

    /// How the Put rides.
    #[inline(always)]
    pub fn send(&self) -> SendAs {
        self.rides.send()
    }

    /// Whether the Put is reliable, and its congestion control, the default's where it states no
    /// QoS byte: what decides whether it may be dropped on a link with no room.
    #[inline(always)]
    pub fn rides(&self) -> (bool, CongestionControl) {
        (self.rides.has(RELIABLE), self.rides.qos().congestion())
    }
}

/// The words a value of 64 bits lies in on this target.
const WIDE: usize = size_of::<u64>() / size_of::<usize>();

/// A value of 64 bits as the target's own words: one load where a word holds it.
#[repr(transparent)]
struct Wide([AtomicUsize; WIDE]);

impl Wide {
    #[inline(always)]
    fn load(&self) -> u64 {
        let mut value = 0u64;
        for word in self.0.iter().rev() {
            // A word as wide as the value is the whole of it, and its shift is by no bit.
            value =
                value.checked_shl(usize::BITS).unwrap_or(0) | word.load(Ordering::Relaxed) as u64;
        }
        value
    }

    fn store(&self, value: u64) {
        let mut left = value;
        for word in &self.0 {
            word.store(left as usize, Ordering::Relaxed);
            left = left.checked_shr(usize::BITS).unwrap_or(0);
        }
    }
}

/// Where [`Rides`] keeps the length of a head past the QoS byte: the head is of at most eight
/// bytes.
const HEAD_LEN_AT: u32 = 8;
/// Where it keeps the priority.
const PRIORITY_AT: u32 = 12;
const RELIABLE: u32 = 1 << 15;
const EXPRESS: u32 = 1 << 16;
/// The put states a QoS byte of its own.
const HAS_QOS: u32 = 1 << 17;
/// The put goes to the session's groups.
const TO_GROUPS: u32 = 1 << 18;
/// The put goes to every face ([`FaceSlots::is_every`]).
const EVERY: u32 = 1 << 19;
/// The put is of an entity whose writes each carry more than a payload after the key, and is kept
/// with [`TO_GROUPS`] turned: a read of a put that brings none finds one of the other kind, which
/// its session never sends, by the one test it makes for any put.
const BODIED: u32 = 1 << 20;

/// The facts of a kept put that take less than a word each, in one word of its slot: its QoS byte
/// in the low bits, and above it what the constants beside this name.
#[derive(Clone, Copy)]
struct Rides(u32);

impl Rides {
    fn of(send: SendAs, qos: QosLevel) -> Self {
        let when = |set: bool, bit: u32| if set { bit } else { 0 };
        Self(
            u32::from(qos.raw)
                | u32::from(send.priority.wire_byte()) << PRIORITY_AT
                | when(send.reliable, RELIABLE)
                | when(send.express, EXPRESS),
        )
    }

    #[inline(always)]
    const fn has(self, bit: u32) -> bool {
        self.0 & bit != 0
    }

    #[inline(always)]
    fn qos(self) -> QosLevel {
        QosLevel::from_raw(self.0 as u8)
    }

    #[inline(always)]
    fn send(self) -> SendAs {
        SendAs {
            reliable: self.has(RELIABLE),
            express: self.has(EXPRESS),
            priority: Priority::from_wire((self.0 >> PRIORITY_AT) as u8 & 7),
        }
    }
}

/// Where one row's put is kept: words alone, each stored and loaded whole, so a read made beside a
/// keep reads words of two puts at worst, which it then finds out ([`HeldPuts::read`]).
#[repr(C)]
pub struct Slot<const WORDS: usize> {
    key: AtomicPtr<u8>,
    key_len: AtomicUsize,
    /// The head's bytes, none for a put of the groups.
    head: Wide,
    as_of: Wide,
    filter: AtomicU32,
    rides: AtomicU32,
    /// The declaration the key is named by.
    id: AtomicU32,
    /// The words of `reached` that hold a place.
    used: AtomicU32,
    reached: [Wide; WORDS],
}

/// What is said of the filters' places beside their slots, `SET` words of a bit a place each: of the
/// first filters in the puts ([`HeldPuts`]), of the others where the slots lie ([`PutPlaces`]).
#[repr(C)]
struct Marks<const SET: usize> {
    /// The places whose slot keeps a put. A place is marked once its slot was written.
    kept: [AtomicU32; SET],
    /// The places whose key the links name by no one id ([`HeldPuts::name_apart`]), read and
    /// written under the session's lock alone.
    apart: [AtomicU32; SET],
}

impl<const SET: usize> Marks<SET> {
    /// No place marked.
    const fn new() -> Self {
        Self {
            kept: [const { AtomicU32::new(0) }; SET],
            apart: [const { AtomicU32::new(0) }; SET],
        }
    }

    /// Mark no place, a word that marks none stored nowhere.
    fn clear(&self) {
        for word in self.kept.iter().chain(&self.apart) {
            set_mark_word(word, 0);
        }
    }
}

/// The put each write filter's plan prepared, a slot a row, `WORDS` the words of a set of the
/// session's faces. A take keeps one under the session's lock, and a put reads one under none: the
/// one word `turn` is odd while a slot is written and moves with every keep, so a read that finds
/// it odd, or moved once it has its copy, has no copy, and its put is a take's. A hold of the
/// session's lock that moves what a plan stands on forgets every one ([`Self::forget_all`]): a
/// read sees the mark, which is cleared, and a read that saw it before is of a put sent as one
/// taken before the hold was.
///
/// A slot is written the first time a put is kept in it, and at zero no mark is set and the word is
/// even, so the block a session's open takes zeroed holds puts of which none is kept and the open
/// writes none of them (`crate::bounded::left_empty`). The slots lie in the puts ([`PutSlots`]), or
/// where `S` reaches them ([`Self::lie_over`]): apart ([`FilterRows`]), they are no hole among the
/// fields an open writes. The marks of the filters past the first ones ([`NEAR_ROWS`]) lie with
/// them. Laid out
/// as declared (`repr(C)`), the marks and the word first, so slots that lie here are not touched
/// until a put is kept.
#[repr(C)]
pub struct HeldPuts<const WORDS: usize, S = PutSlots<WORDS>> {
    marks: Marks<NEAR_SET>,
    /// Odd while a slot is written, and two more after each keep.
    turn: AtomicU32,
    /// Whether a mark of either set was put in past the first filters' since the last forget.
    past: [AtomicU32; PAST],
    slots: S,
}

/// The slots of a session's prepared puts, one for each row of the write filters, none read before
/// its place is marked ([`HeldPuts`]), after the marks of the filters past the first ones.
#[repr(C)]
pub struct PutSlots<const WORDS: usize> {
    marks: Marks<FAR_SET>,
    slots: [MaybeUninit<Slot<WORDS>>; FILTER_ROWS],
}

// SAFETY: at zero no place is marked; a slot's type allows any bytes, and none is read before a
// keep wrote it.
unsafe impl<const WORDS: usize> ZeroEmpty for PutSlots<WORDS> {}

impl<const WORDS: usize> PutSlots<WORDS> {
    /// No place marked and no slot written.
    const fn new() -> Self {
        // Zero and not left as they lie: the model checker reads what a word holds before the
        // first store of it.
        Self {
            marks: Marks::new(),
            slots: [const { MaybeUninit::zeroed() }; FILTER_ROWS],
        }
    }
}

/// Where the slots of prepared puts lie ([`HeldPuts`]), and the marks of the filters past the first
/// ones: in the puts, or apart, where a session's block has them among its late rows.
pub trait PutPlaces<const WORDS: usize> {
    /// The slot of the filter at place `at`, `None` past the filters.
    fn slot(&self, at: usize) -> Option<&MaybeUninit<Slot<WORDS>>>;

    /// Word `past` of the far places whose slot keeps a put.
    fn kept(&self, past: usize) -> Option<&AtomicU32>;

    /// Word `past` of the far places named apart.
    fn apart(&self, past: usize) -> Option<&AtomicU32>;
}

impl<const WORDS: usize> PutPlaces<WORDS> for PutSlots<WORDS> {
    #[inline(always)]
    fn slot(&self, at: usize) -> Option<&MaybeUninit<Slot<WORDS>>> {
        self.slots.get(at)
    }

    #[inline(always)]
    fn kept(&self, past: usize) -> Option<&AtomicU32> {
        self.marks.kept.get(past)
    }

    fn apart(&self, past: usize) -> Option<&AtomicU32> {
        self.marks.apart.get(past)
    }
}

/// How many filters a word of a set of places names.
const NAMED: usize = u32::BITS as usize;

/// The value `at` places before the last of `rows`, `None` past them.
#[inline(always)]
fn from_the_end<T>(rows: &[T], at: usize) -> Option<&T> {
    rows.get(rows.len().wrapping_sub(1).wrapping_sub(at))
}

/// The words of [`NAMED`] filters past the first ones: each one's plain way, and its verdict.
#[repr(C)]
struct FarRun {
    ways: [AtomicU32; NAMED],
    verdicts: [AtomicU32; NAMED],
}

/// A word of each set of the far places, of the same [`NAMED`] filters in every set.
#[repr(C)]
struct FarSets {
    apart: AtomicU32,
    kept: AtomicU32,
    ways: AtomicU32,
    verdicts: AtomicU32,
}

/// The slots of [`NAMED`] filters past the first ones, and the words of the [`NAMED`] after them.
#[repr(C)]
struct FarGroup<const WORDS: usize> {
    next: FarRun,
    slots: [MaybeUninit<Slot<WORDS>>; NAMED],
}

/// What a session keeps of its write filters apart from the fields its open writes: the slots of
/// their prepared puts ([`HeldPuts`]), and of the filters past the first ones ([`NEAR_ROWS`]) the
/// verdicts, the plain ways and the sets of their places. Laid out as declared (`repr(C)`) and
/// taken from its end, before the rows an open writes: the first filters' slots, then the words
/// and the slots of the next [`NAMED`], and so on, each filter's beside those of the filter before
/// it. So what `n` filters keep lies in the last bytes, about as many as they take, and a filter
/// past the first ones takes no page of its own for a word. The sets, which a walk reads whole,
/// lie together, past the words of the first [`NAMED`] far filters.
#[repr(C)]
pub struct FilterRows<const WORDS: usize> {
    groups: [FarGroup<WORDS>; FAR_SET],
    sets: [FarSets; FAR_SET],
    first: [FarRun; PAST],
    near: [MaybeUninit<Slot<WORDS>>; NEAR_ROWS],
}

// SAFETY: words alone, each valid at zero, where no place is named or marked, and slots, whose type
// allows any bytes and none of which is read before a keep wrote it; nothing of them is given back.
unsafe impl<const WORDS: usize> ZeroEmpty for FilterRows<WORDS> {}

impl<const WORDS: usize> FilterRows<WORDS> {
    /// The bytes at the end of the rows the first filter's slot takes.
    pub const FIRST_BYTES: usize = {
        let others = NEAR_ROWS.saturating_sub(1);
        let at = core::mem::offset_of!(Self, near)
            .saturating_add(others.saturating_mul(size_of::<Slot<WORDS>>()));
        size_of::<Self>().saturating_sub(at)
    };

    /// The words of the far filters named by word `on` of a far set.
    #[inline(always)]
    fn run(&self, on: usize) -> Option<&FarRun> {
        match on.checked_sub(1) {
            None => self.first.first(),
            Some(before) => from_the_end(&self.groups, before).map(|group| &group.next),
        }
    }

    /// Word `on` of each far set.
    #[inline(always)]
    fn set(&self, on: usize) -> Option<&FarSets> {
        from_the_end(&self.sets, on)
    }
}

/// Which word of a far set names the filter `past` places past the first ones, and its bit there.
#[inline(always)]
fn far_place(past: usize) -> (usize, usize) {
    (past / NAMED, past % NAMED)
}

impl<const WORDS: usize> PutPlaces<WORDS> for PlacedRef<FilterRows<WORDS>> {
    #[inline(always)]
    fn slot(&self, at: usize) -> Option<&MaybeUninit<Slot<WORDS>>> {
        match from_the_end(&self.near, at) {
            None if HAS_FAR => {
                let (on, at) = far_place(at.wrapping_sub(NEAR_ROWS));
                from_the_end(&from_the_end(&self.groups, on)?.slots, at)
            }
            slot => slot,
        }
    }

    #[inline(always)]
    fn kept(&self, past: usize) -> Option<&AtomicU32> {
        Some(&self.set(past)?.kept)
    }

    fn apart(&self, past: usize) -> Option<&AtomicU32> {
        Some(&self.set(past)?.apart)
    }
}

/// The verdicts of the filters past the first ones where a session's rows of its filters keep them
/// ([`FilterRows`]).
#[repr(transparent)]
pub struct FarVerdicts<const WORDS: usize>(pub PlacedRef<FilterRows<WORDS>>);

impl<const WORDS: usize> FarPlaces for FarVerdicts<WORDS> {
    #[inline(always)]
    fn word(&self, past: usize) -> Option<&AtomicU32> {
        let (on, at) = far_place(past);
        self.0.run(on)?.verdicts.get(at)
    }

    fn written(&self, past: usize) -> Option<&AtomicU32> {
        Some(&self.0.set(past)?.verdicts)
    }
}

/// The plain ways of the filters past the first ones, as [`FarVerdicts`] their verdicts.
#[repr(transparent)]
pub struct FarWays<const WORDS: usize>(pub PlacedRef<FilterRows<WORDS>>);

impl<const WORDS: usize> FarPlaces for FarWays<WORDS> {
    #[inline(always)]
    fn word(&self, past: usize) -> Option<&AtomicU32> {
        let (on, at) = far_place(past);
        self.0.run(on)?.ways.get(at)
    }

    fn written(&self, past: usize) -> Option<&AtomicU32> {
        Some(&self.0.set(past)?.ways)
    }
}

// SAFETY: at zero no mark is set, so no slot is read, and the word is even, which is no keep under
// way; the slots are empty there too, and nothing of the puts is given back.
unsafe impl<const WORDS: usize> ZeroEmpty for HeldPuts<WORDS> {}

impl<const WORDS: usize> Default for HeldPuts<WORDS> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const WORDS: usize> HeldPuts<WORDS> {
    /// No put kept, over slots of its own.
    pub const fn new() -> Self {
        Self {
            marks: Marks::new(),
            turn: AtomicU32::new(0),
            past: [const { AtomicU32::new(0) }; PAST],
            slots: PutSlots::new(),
        }
    }
}

impl<const WORDS: usize, S> HeldPuts<WORDS, S> {
    /// Lie at `at` with no put kept, over `slots`, which no other puts are kept in.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self`, aligned for it and all zero.
    pub unsafe fn lie_over(at: NonNull<Self>, slots: S) {
        // SAFETY: the caller's contract; every other field is words, which say at zero that no put
        // is kept and none is being kept.
        unsafe { addr_of_mut!((*at.as_ptr()).slots).write(slots) };
    }
}

impl<const WORDS: usize, S: PutPlaces<WORDS>> HeldPuts<WORDS, S> {
    /// Word `on` of the places whose slot keeps a put.
    #[inline(always)]
    fn kept_word(&self, on: usize) -> Option<&AtomicU32> {
        word_in(&self.marks.kept, |past| self.slots.kept(past), on)
    }

    /// Whether the slot at place `at` keeps a put, its mark read with `order`.
    #[inline(always)]
    fn keeps(&self, at: usize, order: Ordering) -> bool {
        let (on, bit) = place_bit(at);
        self.kept_word(on)
            .is_some_and(|word| word.load(order) & bit != 0)
    }

    /// Word `on` of the places named apart.
    fn apart_word(&self, on: usize) -> Option<&AtomicU32> {
        word_in(&self.marks.apart, |past| self.slots.apart(past), on)
    }

    /// Put place `bit` of `word`, word `on` of its set, in the set, stored with `order`. Under the
    /// session's lock.
    fn mark(&self, word: Option<&AtomicU32>, on: usize, bit: u32, order: Ordering) {
        let Some(word) = word else {
            return;
        };
        if HAS_FAR && on >= NEAR_SET {
            say_past(&self.past, true);
        }
        word.store(word.load(Ordering::Relaxed) | bit, order);
    }

    /// The slot of the row at `at` of the filters, `None` past them.
    #[inline(always)]
    fn slot(&self, at: usize) -> Option<&MaybeUninit<Slot<WORDS>>> {
        self.slots.slot(at)
    }

    /// # Safety
    /// As for [`Self::keep`].
    unsafe fn put(
        &self,
        filter: WriteFilterHandle,
        key: &str,
        rides: Rides,
        id: ExprId,
        head: u64,
        reached: &FaceSlots<WORDS>,
    ) {
        let at = filter.place();
        let Some(slot) = self.slot(at) else {
            return;
        };
        // SAFETY: the slot lies in the puts, aligned and theirs. It is words that are stored to
        // whole and read here by nobody, so what lay there before is not a value anything reads.
        let slot = unsafe { &*slot.as_ptr() };
        // One keep at a time is the caller's contract, so the word is this keep's to move.
        let turn = self.turn.load(Ordering::Relaxed);
        self.turn.store(turn.wrapping_add(1), Ordering::Relaxed);
        // A read that loads a word stored below finds the turn moved.
        fence(Ordering::Release);
        slot.key.store(key.as_ptr().cast_mut(), Ordering::Relaxed);
        slot.key_len.store(key.len(), Ordering::Relaxed);
        slot.head.store(head);
        slot.as_of.store(reached.as_of());
        slot.filter.store(filter.to_bits().get(), Ordering::Relaxed);
        let every = if reached.is_every() { EVERY } else { 0 };
        slot.rides.store(rides.0 | every, Ordering::Relaxed);
        slot.id.store(u32::from(id), Ordering::Relaxed);
        let held = reached.held();
        slot.used.store(held.len() as u32, Ordering::Relaxed);
        // Every word, past the ones the set uses too: a read beside a later keep may take that
        // keep's count of them, and loads no word that was never stored.
        for (at, word) in slot.reached.iter().enumerate() {
            word.store(held.get(at).copied().unwrap_or(0));
        }
        let (on, bit) = place_bit(at);
        self.mark(self.kept_word(on), on, bit, Ordering::Release);
        self.turn.store(turn.wrapping_add(2), Ordering::Release);
    }

    /// Keep the bare put of write filter `filter`: on `key`, the text of the filter's key in
    /// the session's key arena, written from `head` and sent as `send` says, to the faces
    /// `reached` the take that sends it found. `bodied` where the filter's entity sends no write of
    /// a payload alone (`PlainWay::bodied`).
    ///
    /// # Safety
    /// The caller holds the session's lock, which every other keep of these puts and
    /// [`Self::forget_all`] is made under: two keeps at once would leave a slot of two puts that a
    /// read takes for one.
    pub unsafe fn keep(
        &self,
        filter: WriteFilterHandle,
        key: &str,
        head: KeptHead,
        send: SendAs,
        bodied: bool,
        reached: &FaceSlots<WORDS>,
    ) {
        let (bytes, len) = head.0.words();
        let carries = if bodied { BODIED | TO_GROUPS } else { 0 };
        let rides = Rides::of(send, head.0.qos()).0 | u32::from(len) << HEAD_LEN_AT;
        let rides = Rides(rides | carries);
        // SAFETY: the caller's contract.
        unsafe { self.put(filter, key, rides, head.0.id(), bytes, reached) };
    }

    /// Keep the put of write filter `filter` on a session whose puts go to its groups alone: on
    /// `key`, the text of the filter's key in the session's key arena, named for the groups by the
    /// declaration `mapping_id` (`0` for the literal key), with the QoS byte `qos` it states and
    /// sent as `send` says, as a take found it sent to every group.
    ///
    /// # Safety
    /// As for [`Self::keep`].
    pub unsafe fn keep_group(
        &self,
        filter: WriteFilterHandle,
        key: &str,
        mapping_id: ExprId,
        qos: Option<QosLevel>,
        send: SendAs,
        bodied: bool,
    ) {
        let rides = Rides::of(send, qos.unwrap_or(QosLevel::DEFAULT));
        let stated = if qos.is_some() { HAS_QOS } else { 0 };
        let goes = if bodied { BODIED } else { TO_GROUPS };
        let rides = Rides(rides.0 | goes | stated);
        // SAFETY: the caller's contract.
        unsafe { self.put(filter, key, rides, mapping_id, 0, &FaceSlots::none(0)) };
    }

    /// Forget every put kept, and every key said to be named apart ([`Self::name_apart`]): what a
    /// plan stands on, a row's way or its node, or a verdict moved. Under the session's lock, before
    /// it is let go of.
    pub fn forget_all(&self) {
        self.marks.clear();
        if names_past(&self.past) {
            // A build of few filters has no such word, so the walk ends where the words do.
            let sets = (0..).map_while(|on| self.slots.kept(on).zip(self.slots.apart(on)));
            for (kept, apart) in sets {
                set_mark_word(kept, 0);
                set_mark_word(apart, 0);
            }
            say_past(&self.past, false);
        }
    }

    /// Say that the links the puts of the row `filter` names go to name its key by no one id, so no
    /// put of it is kept until every one is forgotten: how a link names a key stands for as long as
    /// the link does, so the next put need not ask each of them again. Not for a link that was not
    /// asked, or owes its peer the key's declaration, which the next put finds otherwise. Under the
    /// session's lock.
    pub fn name_apart(&self, filter: WriteFilterHandle) {
        let (on, bit) = place_bit(filter.place());
        self.mark(self.apart_word(on), on, bit, Ordering::Relaxed);
    }

    /// Whether the key of the row `filter` names is said to be named apart
    /// ([`Self::name_apart`]). Under the session's lock.
    pub fn named_apart(&self, filter: WriteFilterHandle) -> bool {
        let (on, bit) = place_bit(filter.place());
        self.apart_word(on)
            .is_some_and(|word| word.load(Ordering::Relaxed) & bit != 0)
    }

    /// Whether a put may be kept for the row `filter` names: a row whose place is not marked keeps
    /// none, and a read of one that is ([`Self::read`]) finds it gone where a forget cleared the
    /// mark since. What lets a put no plan stands for take no lock to learn so.
    #[inline(always)]
    pub fn marked(&self, filter: WriteFilterHandle) -> bool {
        self.keeps(filter.place(), Ordering::Relaxed)
    }

    /// A copy of the put kept for the row `filter` names and of the faces the take that kept it
    /// reached, none for a put of the groups, read with no lock: `None` where none is
    /// kept for that row, one was forgotten since, or a take keeps one now, whichever row's. Its
    /// words alone are loaded, so a put is copied out of its slot once, into what its caller makes
    /// of it. `brings_body` says the caller's write carries a body: one that does not finds, for an
    /// entity whose writes all do ([`Self::keep`]'s `bodied`), a put of the kind its session does
    /// not send, so its caller sends it by a take.
    #[inline(always)]
    pub fn read(
        &self,
        filter: WriteFilterHandle,
        brings_body: bool,
    ) -> Option<(Kept, FaceSlots<WORDS>)> {
        let turn = self.turn.load(Ordering::Acquire);
        let at = filter.place();
        if turn & 1 != 0 || !self.keeps(at, Ordering::Acquire) {
            return None;
        }
        // SAFETY: the place was marked with release after every word of its slot was stored, and
        // read marked with acquire, so each word loaded below was stored once at least.
        let slot = unsafe { self.slot(at)?.assume_init_ref() };
        let key = slot.key.load(Ordering::Relaxed);
        let key_len = slot.key_len.load(Ordering::Relaxed);
        let head = slot.head.load();
        let as_of = slot.as_of.load();
        let row = slot.filter.load(Ordering::Relaxed);
        let rides = Rides(slot.rides.load(Ordering::Relaxed));
        let id = slot.id.load(Ordering::Relaxed) as ExprId;
        let used = slot.used.load(Ordering::Relaxed);
        let reached = FaceSlots::read(as_of, used, rides.has(EVERY), |at| {
            slot.reached.get(at).map_or(0, Wide::load)
        });
        // The words were loaded before the word is asked again: where it stands, no keep wrote one
        // of them since it was first read, and they are one put's.
        fence(Ordering::Acquire);
        if self.turn.load(Ordering::Relaxed) != turn || row != filter.to_bits().get() {
            return None;
        }
        let turned = if brings_body && rides.has(BODIED) {
            TO_GROUPS
        } else {
            0
        };
        let text = slice_from_raw_parts_mut(key, key_len) as *mut str;
        let kept = Kept {
            // SAFETY: a keep stored the words loaded above, the address of a `str` as the key's.
            key: unsafe { NonNull::new_unchecked(text) },
            rides: Rides(rides.0 ^ turned),
            head,
            id,
        };
        Some((kept, reached))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::num::NonZeroU32;

    const WORDS: usize = 2;

    /// The handle of the row at the first place, taken at `generation`.
    fn handle(generation: u32) -> WriteFilterHandle {
        WriteFilterHandle::from_bits(
            NonZeroU32::new(generation.wrapping_shl(16) | 1).expect("an index of one"),
        )
        .expect("a handle's word")
    }

    const SEND: SendAs = SendAs {
        reliable: true,
        express: false,
        priority: Priority::Data,
    };

    fn head(id: ExprId) -> KeptHead {
        KeptHead(
            crate::lent_push::PutHead::new(id, QosLevel::DEFAULT)
                .expect("a head of a declared key"),
        )
    }

    /// The faces a take read at the mark `as_of` reached: the places `at`.
    fn reached(as_of: u64, at: &[usize]) -> FaceSlots<WORDS> {
        let mut set = FaceSlots::none(as_of);
        for place in at {
            set.insert(*place);
        }
        set
    }

    /// A kept put is read back through its row's handle as the take kept it, its key named by the
    /// head's declaration; a handle of the slot's other generation reads none, nor does any after
    /// every put was forgotten, until a take keeps one again. Turned red by a read that does not
    /// compare the row's handle (`HeldPuts::read`) or a forget that leaves a mark.
    #[test]
    fn a_held_put_is_read_through_its_own_handle_until_forgotten() {
        let puts = HeldPuts::<WORDS>::new();
        let row = handle(3);
        let key = "demo/held";
        let read = |filter| puts.read(filter, false);
        // SAFETY: `key` outlives every read.
        let named = |put: &Kept| unsafe { put.named() }.expect("a put of the faces");
        // SAFETY: one thread keeps, one put at a time.
        let keep = |id, at: &[usize]| unsafe {
            puts.keep(row, key, head(id), SEND, false, &reached(5, at));
        };
        assert!(read(row).is_none(), "nothing kept yet");

        keep(7, &[0, 64 + 3]);
        let (put, to) = read(row).expect("the put kept");
        assert_eq!(named(&put).text(), key);
        assert_eq!(named(&put).wire().id(), 7, "named by the head");
        assert_eq!((put.head(), put.send()), (Some(head(7)), SEND));
        assert!(to == reached(5, &[0, 64 + 3]));
        assert!(
            read(handle(4)).is_none(),
            "a later row at the same place reads none"
        );

        puts.forget_all();
        assert!(read(row).is_none(), "forgotten");
        keep(9, &[1]);
        let (again, to) = read(row).expect("CONTROL: kept again");
        assert_eq!(again.head(), Some(head(9)));
        assert!(to == reached(5, &[1]), "the later take's");
    }

    /// A put of the groups is none of the faces and the other way round, and either is forgotten
    /// with every other. Turned red by a kept put that answers as the other form
    /// (`Kept::named`, `Kept::of_groups`).
    #[test]
    fn a_held_group_put_is_read_as_the_groups_alone_until_forgotten() {
        let puts = HeldPuts::<WORDS>::new();
        let row = handle(2);
        let key = "demo/group/held";
        // SAFETY: `key` outlives every read.
        let faces = |filter| unsafe { puts.read(filter, false)?.0.named() };
        let groups = |filter| puts.read(filter, false)?.0.of_groups();
        // SAFETY: one thread keeps, one put at a time.
        unsafe { puts.keep_group(row, key, 9, None, SEND, false) };
        assert_eq!(groups(row), Some((9, None)), "the put of the groups kept");
        let (put, _) = puts.read(row, false).expect("the same put");
        // SAFETY: as above.
        assert_eq!((unsafe { put.text() }, put.send()), (key, SEND));
        assert!(faces(row).is_none(), "no put of the faces");
        assert!(
            groups(handle(3)).is_none(),
            "a later row at the same place reads none"
        );
        // SAFETY: as above.
        unsafe { puts.keep(row, key, head(7), SEND, false, &reached(3, &[0])) };
        assert!(groups(row).is_none(), "none of the groups");
        assert!(
            faces(row).is_some(),
            "CONTROL: the put of the faces is read"
        );
        // SAFETY: as above.
        unsafe { puts.keep_group(row, key, 0, Some(QosLevel::DEFAULT), SEND, false) };
        assert_eq!(groups(row), Some((0, Some(QosLevel::DEFAULT))));
        puts.forget_all();
        assert!(groups(row).is_none(), "forgotten");
    }

    /// A put kept for an entity whose writes each carry a body is read by a write that brings one,
    /// and by one that brings none as a put of the kind its session does not send; one kept for any
    /// other is read alike by both. Turned red by a read that hands such a put to a write of a
    /// payload alone, or hides it from one that brings a body (`HeldPuts::read`).
    #[test]
    fn a_held_put_of_writes_that_carry_a_body_is_read_by_one_that_brings_it() {
        let puts = HeldPuts::<WORDS>::new();
        let row = handle(2);
        let key = "demo/held/bodied";
        let kinds = |brings| {
            let (put, _) = puts.read(row, brings).expect("a put is kept");
            (put.head().is_some(), put.of_groups().is_some())
        };
        for bodied in [false, true] {
            // SAFETY: one thread keeps, one put at a time, on a key that outlives every read.
            unsafe { puts.keep(row, key, head(7), SEND, bodied, &reached(3, &[0])) };
            assert_eq!(kinds(true), (true, false), "of the faces: {bodied}");
            assert_eq!(kinds(false), (!bodied, bodied), "of the faces: {bodied}");
            // SAFETY: as above.
            unsafe { puts.keep_group(row, key, 9, None, SEND, bodied) };
            assert_eq!(kinds(true), (false, true), "of the groups: {bodied}");
            assert_eq!(kinds(false), (bodied, !bodied), "of the groups: {bodied}");
        }
    }

    /// The mark a put reads with no lock says whether a put may be kept at a row's place: none
    /// before a keep, one from the keep until every put is forgotten. It names the place alone, so
    /// a later row at the same place is marked, and the read of its put reads none for it.
    /// Turned red by a mark a keep leaves unset or a forget leaves set (`HeldPuts::marked`).
    #[test]
    fn a_held_put_is_marked_from_its_keep_until_it_is_forgotten() {
        let puts = HeldPuts::<WORDS>::new();
        let row = handle(3);
        assert!(!puts.marked(row), "nothing kept yet");
        // SAFETY: one thread keeps, one put at a time.
        unsafe { puts.keep(row, "demo/marked", head(7), SEND, false, &reached(1, &[0])) };
        assert!(puts.marked(row), "kept");
        assert!(
            puts.marked(handle(4)),
            "the place's mark, whichever row stands there"
        );
        assert!(
            puts.read(handle(4), false).is_none(),
            "which the read tells apart"
        );
        puts.forget_all();
        assert!(!puts.marked(row), "forgotten");
    }

    /// A key said to be named apart is until every put is forgotten, and no other row's is; it marks
    /// no put as kept. Turned red by a forget that leaves it said (`HeldPuts::forget_all`), which
    /// would keep no put of the row again.
    #[test]
    fn a_key_named_apart_is_until_every_put_is_forgotten() {
        let puts = HeldPuts::<WORDS>::new();
        let row = handle(3);
        let other = NonZeroU32::new(3 << 16 | 2)
            .and_then(WriteFilterHandle::from_bits)
            .expect("an index of two");
        assert!(!puts.named_apart(row), "nothing said yet");
        puts.name_apart(row);
        assert!(puts.named_apart(row) && !puts.named_apart(other));
        assert!(!puts.marked(row), "no put is kept by it");
        puts.forget_all();
        assert!(!puts.named_apart(row), "forgotten");
    }

    /// A slot of a set of one word is seven words, no more than its parts and no padding, on a
    /// target of 64-bit words: a session reserves one for each filter it may declare, whether or
    /// not a put is ever kept there. Turned red by a fact given a word of its own that the slot's
    /// one word of facts has room for (`Rides`).
    #[cfg(target_pointer_width = "64")]
    #[test]
    fn a_slot_of_one_word_of_faces_is_seven_words() {
        assert_eq!(size_of::<Slot<1>>(), 56);
        assert_eq!(size_of::<Slot<2>>(), 56 + 8, "a word a word");
    }

    type Apart = HeldPuts<WORDS, PlacedRef<FilterRows<WORDS>>>;

    /// The rows of a session's filters as its block has them, zero.
    fn rows() -> std::boxed::Box<FilterRows<WORDS>> {
        let rows = std::boxed::Box::<FilterRows<WORDS>>::new_zeroed();
        // SAFETY: rows of zero bytes keep nothing (`ZeroEmpty`).
        unsafe { rows.assume_init() }
    }

    /// Puts at `at`, which is zero, over `slots`.
    ///
    /// # Safety
    /// `slots` are read through the puts for no longer than they stand, and not borrowed mutably
    /// meanwhile.
    unsafe fn over<'a>(at: &'a mut MaybeUninit<Apart>, slots: &'a FilterRows<WORDS>) -> &'a Apart {
        // SAFETY: the caller's; the place is whole once its handle is written.
        unsafe {
            let slots = PlacedRef::of_place(NonNull::from(slots));
            Apart::lie_over(NonNull::from(&mut *at).cast(), slots);
            at.assume_init_ref()
        }
    }

    /// Puts over slots that lie apart are kept there and read back as those over their own are, and
    /// take no byte for them but the handle they are reached by; the first row's slot is the last.
    /// Turned red by a keep or a read of slots other than the ones the puts were made over
    /// (`HeldPuts::lie_over`), or by slots that lie apart from their start (`PutPlaces`).
    #[test]
    fn puts_over_slots_apart_are_kept_there() {
        let slots = rows();
        let mut puts = MaybeUninit::zeroed();
        // SAFETY: the slots stand in this frame past every read of them, and nothing borrows them
        // mutably.
        let puts = unsafe { over(&mut puts, &slots) };
        let row = handle(3);
        assert!(!puts.marked(row));
        // SAFETY: one thread keeps, one put at a time, and the key outlives every read.
        unsafe { puts.keep(row, "demo/apart", head(7), SEND, false, &reached(1, &[0])) };
        let (kept, _) = puts.read(row, false).expect("the put kept is read");
        // SAFETY: the key is a constant.
        assert_eq!(unsafe { kept.text() }, "demo/apart");
        // SAFETY: the keep above wrote the slot of its row whole.
        let slot = unsafe { slots.near[NEAR_ROWS - 1 - row.place()].assume_init_ref() };
        assert_eq!(slot.key_len.load(Ordering::Relaxed), "demo/apart".len());
        let own = size_of::<HeldPuts<WORDS>>() - size_of::<PutSlots<WORDS>>();
        assert!(size_of::<Apart>() <= own + 2 * size_of::<usize>());
    }

    /// The puts of filters past the first ones are marked with the slots: a keep of the last
    /// filter's marks no place here, its put is read back and forgotten with every other, and a key
    /// named apart there is so until then. Turned red by a forget that leaves the far marks
    /// (`HeldPuts::forget_all`), or by a far place marked among the first ones (`word_in`).
    #[test]
    fn a_put_of_a_filter_past_the_first_ones_is_marked_with_the_slots() {
        let slots = rows();
        let mut puts = MaybeUninit::zeroed();
        // SAFETY: as in the test above.
        let puts = unsafe { over(&mut puts, &slots) };
        let bits = 3 << 16 | u32::try_from(FILTER_ROWS).expect("a place of 16 bits");
        let last = WriteFilterHandle::from_bits(NonZeroU32::new(bits).expect("a generation"))
            .expect("a handle's word");
        assert_eq!(last.place(), FILTER_ROWS - 1);
        let near = |set: &[AtomicU32]| set.iter().any(|word| word.load(Ordering::Relaxed) != 0);
        for _ in 0..2 {
            // SAFETY: one thread keeps, one put at a time, and the key outlives every read.
            unsafe { puts.keep(last, "demo/last", head(7), SEND, false, &reached(1, &[0])) };
            puts.name_apart(last);
            assert!(puts.read(last, false).is_some(), "the put kept is read");
            assert!(puts.named_apart(last));
            assert_eq!(near(&puts.marks.kept), FAR_ROWS == 0);
            assert_eq!(near(&puts.marks.apart), FAR_ROWS == 0);
            puts.forget_all();
            assert!(!puts.marked(last) && !puts.named_apart(last), "forgotten");
            assert!(puts.read(last, false).is_none());
        }
    }

    /// What a filter keeps apart is its own and lies beside what the filter before it keeps: every
    /// filter's slot, verdict and way are bytes no other's are, and the slots, the words and the
    /// sets of as many filters as a build of a few held lie in two pages past the first slot, which
    /// lies with the rows an open writes. Turned red by two filters handed one place
    /// (`FilterRows::run`, `PutPlaces::slot`), or by words that lie past every slot, which took
    /// two pages more of a session of 96 publishers.
    #[test]
    fn what_the_first_filters_keep_apart_lies_together_at_the_end() {
        const PAGE: usize = 4096;
        const FEW: usize = 96;
        type Rows = FilterRows<1>;
        let rows = std::boxed::Box::<Rows>::new_zeroed();
        // SAFETY: rows of zero bytes keep nothing, and stand in this frame past every read.
        let (rows, held) = unsafe {
            let rows = rows.assume_init();
            let held = PlacedRef::of_place(NonNull::from(&*rows));
            (rows, held)
        };
        let end = core::ptr::from_ref(&*rows) as usize + size_of::<Rows>();
        let (verdicts, ways) = (FarVerdicts(held), FarWays(held));
        let mut taken = std::vec::Vec::new();
        let mut lowest = [end; 2];
        for at in 0..FILTER_ROWS {
            let slot = PutPlaces::slot(&held, at).expect("a slot for each filter");
            let mut own = std::vec![(core::ptr::from_ref(slot) as usize, size_of::<Slot<1>>())];
            if let Some(past) = at.checked_sub(NEAR_ROWS) {
                let set = past / NAMED;
                let words = [
                    verdicts.word(past),
                    ways.word(past),
                    verdicts.written(set),
                    ways.written(set),
                    held.kept(set),
                    held.apart(set),
                ];
                let of_it = if past % NAMED == 0 { 6 } else { 2 };
                for word in &words[..of_it] {
                    let word = word.expect("a word for each far filter");
                    own.push((core::ptr::from_ref(word) as usize, size_of::<AtomicU32>()));
                }
            }
            if at < FEW {
                let words = own.iter().skip(1).map(|&(from, _)| from);
                lowest[0] = lowest[0].min(own[0].0);
                lowest[1] = words.fold(lowest[1], usize::min);
            }
            taken.extend(own);
        }
        taken.sort_unstable();
        for of in taken.windows(2) {
            assert!(of[0].0 + of[0].1 <= of[1].0, "{of:?}: one place for two");
        }
        // The first slot lies on the page of the rows past these.
        let first = end - Rows::FIRST_BYTES;
        assert_eq!(
            first,
            core::ptr::from_ref(&rows.near[NEAR_ROWS - 1]) as usize
        );
        assert!(lowest[0].min(lowest[1]) >= first - 2 * PAGE, "the slots");
        if HAS_FAR {
            assert!(lowest[1] >= first - PAGE, "the words of the far ones");
        }
    }

    /// Puts at a place of zero bytes, written by nothing, hold none and keep one as those made do,
    /// and verdicts there hold no row's. Turned red by a mark or a word that reads as kept at zero
    /// (`HeldPuts::keeps`, `RowWords::of`).
    #[test]
    fn puts_and_verdicts_at_zero_bytes_hold_none() {
        let puts = MaybeUninit::<HeldPuts<WORDS>>::zeroed();
        // SAFETY: a value of zero bytes is a valid one of no put (`ZeroEmpty`).
        let puts = unsafe { puts.assume_init_ref() };
        let row = handle(3);
        let read = || puts.read(row, false).is_some();
        assert!(!puts.marked(row));
        assert!(!read());
        // SAFETY: one thread keeps, one put at a time, and the key outlives every read.
        unsafe { puts.keep(row, "demo/zero", head(7), SEND, false, &reached(1, &[0])) };
        assert!(read(), "CONTROL: a put kept there is read");

        let verdicts = MaybeUninit::<FilterVerdicts>::zeroed();
        // SAFETY: as above, for the verdicts.
        let verdicts = unsafe { verdicts.assume_init_ref() };
        assert!(verdicts.0.of(row, PUBLISHED).is_none());
        assert!(verdicts.names_none());
    }

    /// The marks lie before the slots, and the slots end the puts. Turned red by the compiler's
    /// order of the fields, which laid the marks after the slots.
    #[test]
    fn the_marks_lie_before_the_slots() {
        type Puts = HeldPuts<WORDS>;
        let slots = core::mem::offset_of!(Puts, slots);
        assert!(core::mem::offset_of!(Puts, marks) < slots);
        assert!(core::mem::offset_of!(Puts, turn) < slots);
        let end = slots + size_of::<PutSlots<WORDS>>();
        assert!(size_of::<Puts>() - end < core::mem::align_of::<Puts>());
    }

    /// Every fact of a kept put comes back as it was kept, whatever word it lies in: each
    /// priority, each flag beside each value of the other, a QoS byte of every bit, and a set of
    /// every face. Turned red by two facts laid over one another in the slot's word of facts
    /// (`Rides`).
    #[test]
    fn each_fact_of_a_kept_put_comes_back_as_it_was_kept() {
        let puts = HeldPuts::<WORDS>::new();
        let row = handle(1);
        let mut every = reached(u64::MAX, &[64 * WORDS]);
        every.insert(1);
        for priority in 0..Priority::NUM as u8 {
            for flags in 0..4u8 {
                let send = SendAs {
                    reliable: flags & 1 != 0,
                    express: flags & 2 != 0,
                    priority: Priority::from_wire(priority),
                };
                for raw in [0u8, 0x1a, 0xff] {
                    let qos = QosLevel::from_raw(raw);
                    let headed = KeptHead(PutHead::new(ExprId::MAX, qos).expect("a declared id"));
                    // SAFETY: one thread keeps, one put at a time.
                    unsafe { puts.keep(row, "demo/facts", headed, send, false, &every) };
                    let (put, to) = puts.read(row, false).expect("the put kept");
                    assert_eq!((put.head(), put.send()), (Some(headed), send));
                    // The byte the head is written with, the default's where none rides it.
                    let written = headed.0.qos().congestion();
                    assert_eq!(put.rides(), (send.reliable, written));
                    assert!(to == every, "a set of every face");
                    assert_eq!(put.of_groups(), None);
                    // SAFETY: as above.
                    unsafe {
                        puts.keep_group(row, "demo/facts", ExprId::MAX, Some(qos), send, false)
                    };
                    let (put, to) = puts.read(row, false).expect("the put kept");
                    assert_eq!(
                        (put.of_groups(), put.send()),
                        (Some((ExprId::MAX, Some(qos))), send)
                    );
                    assert_eq!(put.rides(), (send.reliable, qos.congestion()));
                    assert!(to.is_empty() && put.head().is_none());
                }
            }
        }
    }

    /// A put read while a take keeps one, whichever row's, has no copy, and one read after has the
    /// take's. Turned red by a read that does not ask whether a slot is being written
    /// (`HeldPuts::read`), or a keep that leaves the word odd.
    #[test]
    fn a_put_read_while_one_is_kept_is_none() {
        let puts = HeldPuts::<WORDS>::new();
        let row = handle(3);
        // SAFETY: one thread keeps, one put at a time.
        unsafe { puts.keep(row, "demo/turn", head(7), SEND, false, &reached(1, &[0])) };
        assert!(puts.read(row, false).is_some(), "CONTROL: a put is kept");
        let turn = puts.turn.load(Ordering::Relaxed);
        puts.turn.store(turn.wrapping_add(1), Ordering::Relaxed);
        assert!(puts.read(row, false).is_none(), "a keep is under way");
        assert!(
            puts.marked(row),
            "CONTROL: its place is marked all the while"
        );
        puts.turn.store(turn.wrapping_add(2), Ordering::Relaxed);
        assert!(puts.read(row, false).is_some(), "the keep ended");
    }

    /// A put read beside a keep of the same row is one of the two puts whole or none, in every
    /// schedule and every store each load may take that the model checker searches, and both puts
    /// and none are met. Turned red by a read that asks the word once (`HeldPuts::read`), one with
    /// no fence before it asks again, or a keep with none after it makes the word odd
    /// (`HeldPuts::put`).
    #[cfg(feature = "model")]
    #[test]
    fn a_put_read_beside_a_keep_is_one_put_whole_or_none() {
        use std::sync::atomic::{AtomicUsize as Met, Ordering as Order};
        use std::sync::Arc;
        use wz_host_sync::{model, spawn_fn};

        const KEYS: [&str; 2] = ["demo/first", "demo/second/longer"];
        /// Put `at` of the two, no word of which is the other's.
        fn keep(puts: &HeldPuts<1>, at: usize) {
            let mut faces = FaceSlots::none(at as u64 + 1);
            faces.insert(at);
            let send = SendAs {
                reliable: at == 0,
                express: at != 0,
                priority: Priority::Data,
            };
            // SAFETY: the test keeps one put at a time.
            unsafe {
                puts.keep(
                    handle(3),
                    KEYS[at],
                    head(at as ExprId + 7),
                    send,
                    false,
                    &faces,
                )
            };
        }
        let met: Arc<[Met; 3]> = Arc::new(core::array::from_fn(|_| Met::new(0)));
        let counted = Arc::clone(&met);
        model::check(move || {
            let puts = Arc::new(HeldPuts::<1>::new());
            keep(&puts, 0);
            let keeper = {
                let puts = Arc::clone(&puts);
                spawn_fn(move || keep(&puts, 1)).expect("a thread of the model")
            };
            let read = puts.read(handle(3), false);
            keeper.join();
            let Some((put, to)) = read else {
                counted[2].fetch_add(1, Order::Relaxed);
                return;
            };
            let at = usize::from(!put.send().reliable);
            assert!(
                put.head() == Some(head(at as ExprId + 7))
                    && put.send().express == (at != 0)
                    && to.as_of() == at as u64 + 1
                    && to.only() == Some(at)
                    && core::ptr::eq(put.key.as_ptr(), KEYS[at]),
                "a read of two puts at once"
            );
            counted[at].fetch_add(1, Order::Relaxed);
        });
        for (at, what) in ["the put before", "the put after", "none"]
            .iter()
            .enumerate()
        {
            assert!(met[at].load(Order::Relaxed) > 0, "CONTROL: {what} was read");
        }
    }

    /// A put that starts once a peer's subscriber was heard goes to that peer's face, however the
    /// hold that hears it falls beside another put's take and keep, in every schedule the model
    /// checker searches: a put reads what is kept or, where nothing is, takes the session, reads
    /// the peers and keeps the faces it found, as the hold that hears a subscriber writes the
    /// peers' tables and forgets every put kept before it lets go. A put that starts before may go
    /// without it or with it, and both are met, as is one read as it was kept. Turned red by a
    /// hold that forgets nothing, or one that forgets before it writes with the session let go of
    /// between.
    #[cfg(feature = "model")]
    #[test]
    fn a_put_after_a_subscriber_was_heard_reaches_its_face_whatever_was_kept() {
        use std::sync::atomic::{AtomicUsize as Met, Ordering as Order};
        use std::sync::Arc;
        use wz_host_sync::{model, spawn_fn, Mutex};

        const OLD: usize = 0;
        const LATE: usize = 1;
        /// One put, made as a door makes one: whether it reached the face of the peer that
        /// subscribed late, and whether it was sent as it was kept.
        fn put(puts: &HeldPuts<1>, session: &Mutex<bool>) -> (bool, bool) {
            if let Some((_, reached)) = puts.read(handle(3), false) {
                return (reached.contains(LATE), true);
            }
            let subscribed = session.lock();
            let mut faces = FaceSlots::none(1);
            faces.insert(OLD);
            if *subscribed {
                faces.insert(LATE);
            }
            // SAFETY: the session's lock is held, as every keep and forget of the test holds it.
            unsafe { puts.keep(handle(3), "demo/late", head(7), SEND, false, &faces) };
            (*subscribed, false)
        }
        let met: Arc<[Met; 3]> = Arc::new(core::array::from_fn(|_| Met::new(0)));
        let counted = Arc::clone(&met);
        model::check(move || {
            let puts = Arc::new(HeldPuts::<1>::new());
            let session = Arc::new(Mutex::new(false));
            assert_eq!(put(&puts, &session), (false, false), "none is kept yet");
            let hears = {
                let (puts, session) = (Arc::clone(&puts), Arc::clone(&session));
                spawn_fn(move || {
                    let mut subscribed = session.lock();
                    *subscribed = true;
                    puts.forget_all();
                })
                .expect("a thread of the model")
            };
            let (reached, kept) = put(&puts, &session);
            hears.join();
            counted[usize::from(reached)].fetch_add(1, Order::Relaxed);
            counted[2].fetch_add(usize::from(kept), Order::Relaxed);
            assert!(
                put(&puts, &session).0,
                "a put after the subscriber was heard"
            );
        });
        for (at, what) in ["a put without it", "a put with it", "a kept put"]
            .iter()
            .enumerate()
        {
            assert!(met[at].load(Order::Relaxed) > 0, "CONTROL: {what} was met");
        }
    }
}
