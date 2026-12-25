// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An operation's plan: what it decided to tell the faces under the session's lock, owned by the
//! plan, and written to each face after that lock, under the face's own send place, one face at
//! a time (`docs/design/one-session-core.md`, 3.8.1). No lock is held across a face's write
//! but that face's own, so a face whose link has no room keeps no other face, and no other
//! operation's decision, waiting.
//!
//! A plan lies in a slot of the session's room ([`PlanRoom`]), reserved at the open and sized by
//! the session's `PLAN_SLOTS`: the operations that write at once, which the program's threads
//! that call the session at once fill. Its entries are the operation's own message and the
//! changes it tells the groups, one owned change each, its key texts copied into the slot's text,
//! so nothing the session's lock guards is borrowed past it. The faces its legs go to are a column
//! of the face table ([`FaceLegs`]): each face's row holds, for each slot, the write ticket the decision took of the face and which of the plan's
//! entries the face is told. A face's writers write in the order of their tickets, so a face is
//! told in the order of the decisions; a writer of several faces writes whichever of them is at
//! its turn and comes back to the others, waiting on the session's one wait object between
//! ([`PlanRoom::wait_moved`]), which every ticket's advance and every slot let go of rings.
//!
//! A build of one thread has no one to wait behind a face's write and decides and sends under the
//! one hold, as the one-lock form does: this module is the form's where a read task beside the
//! program's calls steps the faces (`wz_plans`).

use crate::atomic::{AtomicU64, AtomicUsize, Ordering};
use core::cell::{Cell, UnsafeCell};
use core::mem::MaybeUninit;
use core::ptr::{addr_of_mut, NonNull};

use wz_platform::os::{self, Condvar, Mutex};
use wz_session_core::caps;
use wz_session_core::session_tables::DeclaredRow;

#[cfg(feature = "group")]
use super::replay::Kept;
use super::table_rows::{EngineTable, UnmadeRows};

/// The entries one plan holds at most, as many as a face's word has bits for: an operation's own
/// message to the faces and its changes' to the groups (an undeclaration's retraction and those of
/// the key expressions it held last are the most of them).
pub(super) const PLAN_ENTRIES: usize = 15;

// A face's word of a slot keeps the plan's entries told it as bits, and the room its free slots
// one bit each: the room holds the build's `PLAN_SLOTS`, of which the session's own value takes
// the first (`PlanRoom::init_at`).
const _: () = assert!(PLAN_ENTRIES < ENTRY_BITS as usize);
const _: () = assert!(caps::PLAN_SLOTS >= 1 && caps::PLAN_SLOTS <= 64);

/// The bits of a face's word of a slot that name the entries it is told, the highest of them
/// set in every leg ([`LEG`]).
const ENTRY_BITS: u32 = 16;
/// The bit of a face's word of a slot set while the slot's plan has a leg to the face, whether or
/// not an entry is left to tell it: a leg holds its ticket until its writer passes the turn on.
const LEG: u16 = 1 << (ENTRY_BITS - 1);
/// The bits past them that name the face's link the decision found up.
const LINK_BITS: u32 = 16;

/// Where a text copied into a plan lies in its text.
#[cfg(feature = "group")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Span {
    at: u32,
    len: u32,
}

#[cfg(feature = "group")]
impl Span {
    /// The last `len` bytes of this text: a rest of a key after a declaration, read where the
    /// key was copied rather than copied again.
    pub(super) fn tail(self, len: usize) -> Option<Self> {
        let len = u32::try_from(len).ok()?;
        Some(Self {
            at: self.at.checked_add(self.len.checked_sub(len)?)?,
            len,
        })
    }
}

/// The bytes of a slot's plan: the changes its entries tell the groups and the texts they name, each
/// read only up to what its holder wrote ([`HeldPlan`]), so any bytes are a value of it. No byte in
/// a build with no group, whose plans tell the operation's own message alone.
pub(super) struct Plan {
    #[cfg(feature = "group")]
    entries: [MaybeUninit<Kept>; PLAN_ENTRIES],
    /// The key of an entity and the rest of it after a declaration copied apart, whatever the
    /// session's longest key.
    #[cfg(feature = "group")]
    text: [MaybeUninit<u8>; 2 * caps::MAX_KEYEXPR_BYTES],
}

/// What an operation decided to tell the faces, owned: its entries and the texts they name.
/// Only its slot's holder writes it, under the session's lock, and reads it as it writes the legs.
///
/// How far its bytes are written lies in the hold and not beside them, and so does which entry is the
/// operation's own message, which borrows nothing of the session's state (a keep-alive, a lease's
/// message) and is written as its caller made it, its link's forms resolved at the write. So an
/// operation that tells no group a change, as a declaration of a session with no group, touches no
/// page of the slot.
pub(super) struct HeldPlan {
    /// The slot's bytes, this plan's alone from the take of the slot until its hold drops.
    // A pointer and not the hold's borrow: a `&mut HeldPlan` is lent to the decision for less than the
    // room's life, which a lifetime of its own here would refuse it.
    #[cfg(feature = "group")]
    bytes: NonNull<Plan>,
    /// How many entries it holds.
    len: usize,
    /// The entries that are the operation's own message, one bit each, which the slot holds nothing
    /// of.
    #[cfg(feature = "group")]
    own: u16,
    /// How much of the text was.
    #[cfg(feature = "group")]
    text_len: usize,
    /// The declaration the operation fails whole where a write refuses it (`Draft::fails_whole`).
    whole: Option<DeclaredRow>,
}

impl HeldPlan {
    /// An empty plan over the slot at `place`, whose bytes it leaves as they are.
    ///
    /// # Safety
    /// The slot is the caller's alone, and stays so and in its place, for as long as the plan is
    /// used.
    unsafe fn over(place: &PlanPlace) -> Self {
        #[cfg(not(feature = "group"))]
        let _ = place;
        Self {
            // SAFETY: a cell's pointer is not null.
            #[cfg(feature = "group")]
            bytes: unsafe { NonNull::new_unchecked(place.get()) }.cast(),
            len: 0,
            #[cfg(feature = "group")]
            own: 0,
            #[cfg(feature = "group")]
            text_len: 0,
            whole: None,
        }
    }

    /// The slot's bytes, read.
    #[cfg(feature = "group")]
    fn bytes(&self) -> &Plan {
        // SAFETY: the slot is this plan's alone (`Self::over`), borrowed as the plan is, and any
        // bytes are a value of it.
        unsafe { self.bytes.as_ref() }
    }

    /// The slot's bytes, to write.
    #[cfg(feature = "group")]
    fn bytes_mut(&mut self) -> &mut Plan {
        // SAFETY: as in `Self::bytes`, the plan borrowed alone.
        unsafe { self.bytes.as_mut() }
    }

    /// Whether the plan tells no face anything: a leg names an entry (`Draft::leg`), so a plan of
    /// none has no leg.
    pub(super) fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The declaration the operation fails whole where a write refuses it (`Draft::fails_whole`).
    pub(super) fn whole(&self) -> Option<DeclaredRow> {
        self.whole
    }

    /// Copy `text` into the plan: where it lies, or `None` with nothing copied where the plan has
    /// no room left for it.
    #[cfg(feature = "group")]
    pub(super) fn copy(&mut self, text: &str) -> Option<Span> {
        let at = self.text_len;
        let end = at.checked_add(text.len())?;
        let room = self.bytes_mut().text.get_mut(at..end)?;
        for (place, byte) in room.iter_mut().zip(text.bytes()) {
            place.write(byte);
        }
        let span = Span {
            at: u32::try_from(at).ok()?,
            len: u32::try_from(text.len()).ok()?,
        };
        self.text_len = end;
        Some(span)
    }

    /// The text copied at `span`.
    #[cfg(feature = "group")]
    pub(super) fn text(&self, span: Span) -> &str {
        let at = span.at as usize;
        let end = at.saturating_add(span.len as usize).min(self.text_len);
        let bytes = self.bytes().text.get(at..end).unwrap_or(&[]);
        // SAFETY: the bytes up to `text_len` were written by `copy`, and every span is a whole
        // copy of a `str` or a tail of one at a char boundary (`Span::tail` of a rest the key
        // ends with), so they are initialized UTF-8; `MaybeUninit<u8>` is laid out as `u8`.
        unsafe { core::str::from_utf8_unchecked(&*(core::ptr::from_ref(bytes) as *const [u8])) }
    }

    /// Put the operation's own message last in the plan: its index, or `None` where the plan holds
    /// every entry it can.
    fn push_own(&mut self) -> Option<usize> {
        let index = self.len;
        if index >= PLAN_ENTRIES {
            return None;
        }
        self.len = index.saturating_add(1);
        #[cfg(feature = "group")]
        {
            self.own |= 1 << index;
        }
        Some(index)
    }

    /// Whether the entry at `index` is the operation's own message.
    #[cfg(all(feature = "group", feature = "queryable"))]
    pub(super) fn is_own(&self, index: usize) -> bool {
        self.own & (1 << index) != 0
    }

    /// Put `told` last in the plan: its index, or `None` where the plan holds every entry it can.
    #[cfg(feature = "group")]
    fn push(&mut self, told: Kept) -> Option<usize> {
        let index = self.len;
        self.bytes_mut().entries.get_mut(index)?.write(told);
        self.len = index.saturating_add(1);
        Some(index)
    }

    /// The change the entry at `index` tells the groups: `None` for the operation's own message, and
    /// where the plan holds no entry there.
    #[cfg(feature = "group")]
    pub(super) fn entry(&self, index: usize) -> Option<&Kept> {
        let entry = self
            .bytes()
            .entries
            .get(index)
            .filter(|_| index < self.len && self.own & (1 << index) == 0)?;
        // SAFETY: every entry before `len` but the operation's own was written by `push`.
        Some(unsafe { entry.assume_init_ref() })
    }
}

/// A face's legs of the plans: the column of the face table the decisions write and the writers
/// read. Written under the session's lock by a decision, or under the face's send place by its
/// writer; the turn is read with neither, by a writer that waits for it.
pub(super) struct FaceLegs {
    /// The ticket the next decision with a leg to the face takes.
    next: AtomicU64,
    /// The ticket whose writer writes the face now.
    turn: AtomicU64,
    /// For each slot: its ticket, the link it was decided on and the entries the face is told,
    /// none while the slot's plan has no leg to the face.
    owed: [AtomicU64; caps::PLAN_SLOTS],
    /// One bit for each slot whose leg stepped out of the face's order for want of room
    /// ([`Self::step_aside`]): its turn passed on, written at no turn.
    aside: AtomicU64,
}

/// One face's leg of a plan, as its word holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Leg {
    /// The ticket of the face the decision took.
    pub(super) ticket: u32,
    /// The generation of the face's link the decision found, as the face's gate holds it, its low
    /// bits: a leg found at its write on another link is the replay's of that link
    /// (`Session::write_leg`).
    link: u16,
    /// The plan's entries the face is told, one bit each.
    pub(super) entries: u16,
}

impl Leg {
    /// The leg a word holds; `None` for a word of no leg.
    fn of(word: u64) -> Option<Self> {
        let bits = word as u16;
        (bits & LEG != 0).then_some(Self {
            ticket: (word >> (ENTRY_BITS + LINK_BITS)) as u32,
            link: (word >> ENTRY_BITS) as u16,
            entries: bits & !LEG,
        })
    }

    /// The leg of an answer decided with no plan (`Session::answer_after_take`): its one entry,
    /// the operation's own message, on the link of generation `link`, and no ticket, as an answer
    /// takes no turn of its face.
    #[cfg(feature = "queryable")]
    pub(super) const fn own_on(link: u16) -> Self {
        Self {
            ticket: 0,
            link,
            entries: 1,
        }
    }

    /// Whether it was decided on the link of generation `link`, as the face's gate holds it now.
    pub(super) fn is_on(self, link: u16) -> bool {
        self.link == link
    }

    /// The word that holds it.
    fn word(self) -> u64 {
        (u64::from(self.ticket) << (ENTRY_BITS + LINK_BITS))
            | (u64::from(self.link) << ENTRY_BITS)
            | u64::from(self.entries | LEG)
    }
}

impl FaceLegs {
    /// No leg, every ticket written.
    ///
    /// # Safety
    /// `at` is valid for writes of a `FaceLegs`.
    pub(super) unsafe fn init_at(at: *mut Self) {
        // SAFETY: the caller's; each field is written once.
        unsafe {
            addr_of_mut!((*at).next).write(AtomicU64::new(0));
            addr_of_mut!((*at).turn).write(AtomicU64::new(0));
            addr_of_mut!((*at).owed).write([const { AtomicU64::new(0) }; caps::PLAN_SLOTS]);
            addr_of_mut!((*at).aside).write(AtomicU64::new(0));
        }
    }

    /// Tell the face the entry `entry` of the plan of slot `slot`, under the session's lock: the
    /// first entry the plan tells it takes the face's next ticket and `link`, the generation of
    /// the link it has now.
    fn mark(&self, slot: usize, entry: usize, link: u16) {
        let Some(owed) = self.owed.get(slot) else {
            return;
        };
        let leg = match Leg::of(owed.load(Ordering::Relaxed)) {
            Some(mut leg) => {
                leg.entries |= 1 << entry;
                leg
            }
            None => {
                let ticket = self.next.load(Ordering::Relaxed);
                self.next.store(ticket.wrapping_add(1), Ordering::Relaxed);
                Leg {
                    ticket: ticket as u32,
                    link,
                    entries: 1 << entry,
                }
            }
        };
        owed.store(leg.word(), Ordering::Release);
    }

    /// The leg of slot `slot` to the face, while its plan has one.
    pub(super) fn leg(&self, slot: usize) -> Option<Leg> {
        Leg::of(self.owed.get(slot)?.load(Ordering::Acquire))
    }

    /// Whether the leg `leg` is at its turn: every writer before it has written the face.
    pub(super) fn at_turn(&self, leg: Leg) -> bool {
        self.turn.load(Ordering::SeqCst) as u32 == leg.ticket
    }

    /// The leg of slot `slot` was written but for `entries`, which its link had no room for: the
    /// leg keeps those and steps out of the face's order, its turn passed on at once, and its
    /// writer writes the rest whenever the link has room, at no turn. A leg that kept its turn
    /// while its writer waits for room would keep every later decision's leg to the face waiting
    /// behind that wait, the reader's own among them, and the reader on one side of a link pair
    /// is what makes the room the writer on the other side waits for. What this gives up is the
    /// order of the rest against legs decided after it on other threads, whose operations ran at
    /// once with it: the writer's own thread decides nothing more until the rest is written.
    /// Under the face's send place, by the leg's writer: a decision writes only a slot it holds.
    pub(super) fn step_aside(&self, slot: usize, entries: u16) {
        let Some(owed) = self.owed.get(slot) else {
            return;
        };
        if let Some(mut leg) = Leg::of(owed.load(Ordering::Acquire)) {
            leg.entries &= entries;
            owed.store(leg.word(), Ordering::Release);
        }
        let bit = slot_bit(slot);
        if self.aside.fetch_or(bit, Ordering::AcqRel) & bit == 0 {
            self.pass_turn();
        }
    }

    /// Whether the leg of slot `slot` stepped out of the face's order ([`Self::step_aside`]):
    /// written at no turn. Read by the slot's own writer, the one thread that writes its bit.
    pub(super) fn is_aside(&self, slot: usize) -> bool {
        self.aside.load(Ordering::Acquire) & slot_bit(slot) != 0
    }

    /// The leg of slot `slot` is written: the face's next ticket is at its turn, unless the leg
    /// had passed its turn on already as it stepped aside. Under the face's send place.
    pub(super) fn written(&self, slot: usize) {
        if let Some(owed) = self.owed.get(slot) {
            owed.store(0, Ordering::Release);
        }
        let bit = slot_bit(slot);
        if self.aside.fetch_and(!bit, Ordering::AcqRel) & bit == 0 {
            self.pass_turn();
        }
    }

    /// The face's next ticket is at its turn. Under the face's send place.
    fn pass_turn(&self) {
        let turn = self.turn.load(Ordering::Relaxed);
        self.turn.store(turn.wrapping_add(1), Ordering::SeqCst);
    }
}

/// The bit of slot `slot` in a word of one bit per slot, none past the word.
fn slot_bit(slot: usize) -> u64 {
    u32::try_from(slot)
        .ok()
        .and_then(|slot| 1u64.checked_shl(slot))
        .unwrap_or(0)
}

/// A plan's slot an operation holds, given back to the room as it drops.
pub(super) struct PlanSlot<'r> {
    room: &'r PlanRoom,
    slot: usize,
    /// Over the slot's place, which is this hold's alone while it lives.
    plan: HeldPlan,
    /// Whether a write refused the plan's declaration that fails whole (`HeldPlan::whole`), noted by
    /// the slot's holder as it writes the legs and read by it once they are written.
    refused_whole: Cell<bool>,
}

impl PlanSlot<'_> {
    /// Which slot it is: the column of the face table its legs are written in.
    pub(super) fn at(&self) -> usize {
        self.slot
    }

    /// The plan, to write under the session's lock as the operation decides.
    pub(super) fn plan_mut(&mut self) -> &mut HeldPlan {
        &mut self.plan
    }

    /// A write refused the plan's declaration that fails whole (`HeldPlan::whole`).
    pub(super) fn note_refused_whole(&self) {
        self.refused_whole.set(true);
    }

    /// Whether a write refused the plan's declaration that fails whole, once the legs are written.
    pub(super) fn refused_whole(&self) -> bool {
        self.refused_whole.get()
    }

    /// The plan, as its legs are written.
    pub(super) fn plan(&self) -> &HeldPlan {
        &self.plan
    }
}

impl Drop for PlanSlot<'_> {
    fn drop(&mut self) {
        self.room.give_back(self.slot);
    }
}

/// What an operation that finds every slot taken does, as its congestion control says: waits for
/// one, with no bound or for at most its own bound, and is refused and counted past it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OnFull {
    /// Wait for a slot, with no bound or for at most this many milliseconds.
    Block(Option<u64>),
}

/// The place of a slot's plan.
pub(super) type PlanPlace = UnsafeCell<MaybeUninit<Plan>>;
/// The places of a room's plans, which the engine's open hands the room's maker.
pub(super) type PlanRows = UnmadeRows<PlanPlace, { caps::PLAN_SLOTS }>;
/// The table of a room's plans, whose rows bound the slots a session states.
type PlanTable = EngineTable<PlanPlace, { caps::PLAN_SLOTS }>;

/// The session's plans, one slot each, and the one wait object of the session's writers: what a
/// writer whose face's turn has not come, or an operation that found no slot free, waits on.
pub(super) struct PlanRoom {
    /// Each written and read by its slot's holder alone, as it puts what it tells there
    /// ([`HeldPlan`]), so a slot whose operations told no face anything holds no page.
    plans: PlanTable,
    /// One bit for each slot of the session's own value, set while it is free.
    free: AtomicU64,
    /// How often a ticket advanced or a slot came free while a writer waited, under its lock: a
    /// waiter waits for it to move past what it read.
    moves: Mutex<u64>,
    moved: Condvar,
    /// How many wait now: an advance with none waiting takes no lock.
    waiting: AtomicUsize,
    /// The operations refused for want of a slot.
    refused: AtomicU64,
}

// SAFETY: a plan is written only by the holder of its slot under the session's lock, and read by
// that holder or under that lock (`PlanSlot`); every other field is an atomic or a kernel's lock.
unsafe impl Sync for PlanRoom {}
// SAFETY: as `Sync`: what the room holds is plain data, atomics and the kernel's lock.
unsafe impl Send for PlanRoom {}

impl PlanRoom {
    /// A room of `slots` free slots, at most the build's, over `places`, made in `at` with its lock
    /// and wait object where they stay.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The room is not moved from `at` until it is dropped there.
    pub(super) unsafe fn init_at(at: NonNull<Self>, places: PlanRows, slots: usize) {
        let at = at.as_ptr();
        let slots = slots.clamp(1, PlanTable::ROWS);
        let free = (0..slots).fold(0u64, |free, slot| free | (1 << slot));
        // SAFETY: `at` is valid for writes of a `Self` that stays there (the caller's contract),
        // so each field is too, and each is written once; a slot's place counts as held with its
        // plan left unwritten, a value of it.
        unsafe {
            let plans = addr_of_mut!((*at).plans);
            plans.write(places.table());
            for _ in 0..slots {
                let place = (*plans).push_in_place(|_| {});
                debug_assert!(place.is_some(), "a place for each slot");
            }
            addr_of_mut!((*at).free).write(AtomicU64::new(free));
            os::mutex_in(NonNull::new_unchecked(addr_of_mut!((*at).moves)), |moves| {
                moves.write(0)
            });
            os::condvar_in(NonNull::new_unchecked(addr_of_mut!((*at).moved)));
            addr_of_mut!((*at).waiting).write(AtomicUsize::new(0));
            addr_of_mut!((*at).refused).write(AtomicU64::new(0));
        }
    }

    /// A free slot, its plan empty: at once where one is free, else as `on_full` says, waiting
    /// on the session's wait object with nothing held. `now_ms` reads the clock a bounded wait
    /// counts on. `None` for an operation refused, which is counted.
    pub(super) fn take(&self, on_full: OnFull, now_ms: impl Fn() -> u64) -> Option<PlanSlot<'_>> {
        let taken = match on_full {
            OnFull::Block(bound) => {
                let until = bound.map(|ms| now_ms().saturating_add(ms));
                self.wait_moved(
                    || self.try_take(),
                    || until.map(|until| until.saturating_sub(now_ms())),
                )
            }
        };
        let Some((slot, place)) = taken.and_then(|slot| Some((slot, self.plans.get(slot)?))) else {
            self.refused.fetch_add(1, Ordering::Relaxed);
            return None;
        };
        Some(PlanSlot {
            room: self,
            slot,
            // SAFETY: the slot is this take's alone until its hold drops, the plan with it.
            plan: unsafe { HeldPlan::over(place) },
            refused_whole: Cell::new(false),
        })
    }

    /// A free slot, taken, or `None` where every slot is taken.
    fn try_take(&self) -> Option<usize> {
        let mut free = self.free.load(Ordering::Acquire);
        loop {
            if free == 0 {
                return None;
            }
            let slot = free.trailing_zeros() as usize;
            match self.free.compare_exchange_weak(
                free,
                free & !(1 << slot),
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Some(slot),
                Err(now) => free = now,
            }
        }
    }

    /// Give slot `slot` back, and ring whoever waits.
    fn give_back(&self, slot: usize) {
        self.free.fetch_or(1 << slot, Ordering::SeqCst);
        self.ring();
    }

    /// How many operations were refused for want of a slot.
    #[cfg(all(test, feature = "std"))]
    pub(super) fn refused(&self) -> u64 {
        self.refused.load(Ordering::Relaxed)
    }

    /// A ticket advanced or a slot came free: wake whoever waits on the room. Called after the
    /// change it tells of is stored; with no one waiting it takes no lock.
    pub(super) fn ring(&self) {
        if self.waiting.load(Ordering::SeqCst) == 0 {
            return;
        }
        self.ring_waiting();
    }

    /// Wake the writers and operations that wait on the room ([`Self::ring`]).
    // Out of line: each place a ticket advances or a slot comes free inlined the lock and the
    // wake, where only the read of whether one waits is the common path.
    #[inline(never)]
    fn ring_waiting(&self) {
        let mut moves = self.moves.lock();
        *moves = moves.wrapping_add(1);
        drop(moves);
        self.moved.notify_all();
    }

    /// `ready`'s answer once it has one, asked again each time the room is rung, with nothing of
    /// the session held: what a writer waits on for its faces' turns and an operation for a free
    /// slot. `left_ms` bounds the wait, `None` for none; at its bound the answer is `None`.
    pub(super) fn wait_moved<T>(
        &self,
        mut ready: impl FnMut() -> Option<T>,
        left_ms: impl Fn() -> Option<u64>,
    ) -> Option<T> {
        if let Some(found) = ready() {
            return Some(found);
        }
        self.waiting.fetch_add(1, Ordering::SeqCst);
        let found = loop {
            // Read before `ready` is asked again: a ring after the ask moves it past this.
            let seen = *self.moves.lock();
            if let Some(found) = ready() {
                break Some(found);
            }
            let mut moves = self.moves.lock();
            let mut out_of_time = false;
            while *moves == seen {
                match left_ms() {
                    None => moves = self.moved.wait(moves),
                    Some(0) => {
                        out_of_time = true;
                        break;
                    }
                    Some(ms) => moves = self.moved.wait_timeout_ms(moves, ms).0,
                }
            }
            drop(moves);
            if out_of_time {
                break ready();
            }
        };
        self.waiting.fetch_sub(1, Ordering::SeqCst);
        found
    }
}

wz_session_core::thin_fn! {
    /// Where the face table keeps each face's legs ([`FaceLegs`]), by its place: the legs of the
    /// face at place `at` and the generation of its link as its gate holds it now, the bits a leg
    /// keeps ([`Leg::is_on`]), while the table has a row there.
    pub(super) struct LegsOf<'a>: Fn(at: usize) -> Option<(&'a FaceLegs, u16)>;
}

/// What an operation's decision writes its legs into ([`super::replay`]'s tells): the plan of the
/// slot it holds and the column of the face table its legs go to.
pub(super) struct Draft<'a> {
    plan: &'a mut HeldPlan,
    slot: usize,
    /// The legs of each face, by its place in the face table.
    faces: LegsOf<'a, 'a>,
}

impl<'a> Draft<'a> {
    /// A decision into `slot`'s plan, the faces' legs found by `faces`.
    pub(super) fn new(slot: &'a mut PlanSlot<'_>, faces: LegsOf<'a, 'a>) -> Self {
        let at = slot.at();
        Self {
            plan: slot.plan_mut(),
            slot: at,
            faces,
        }
    }

    /// Put the operation's own message in the plan, which its caller hands the plan's write: its
    /// entry's index, or `None` where the plan has no room for it, which tells it to no face now.
    pub(super) fn own(&mut self) -> Option<usize> {
        self.plan.push_own()
    }

    /// Put a change in the plan, `told` writing it with the texts it copies: its entry's index, or
    /// `None` where the plan has no room for it, which tells it to no group now.
    #[cfg(feature = "group")]
    pub(super) fn change(
        &mut self,
        told: impl FnOnce(&mut HeldPlan) -> Option<Kept>,
    ) -> Option<usize> {
        let text_len = self.plan.text_len;
        let entry = told(self.plan).and_then(|told| self.plan.push(told));
        if entry.is_none() {
            // What the message copied before it found no room goes with it.
            self.plan.text_len = text_len;
        }
        entry
    }

    /// Mark `row` as the declaration the operation fails whole where a write refuses it: a
    /// client's, whose one link is every destination it has. The holder reads the refusal once the
    /// legs are written (`PlanSlot::refused_whole`).
    pub(super) fn fails_whole(&mut self, row: DeclaredRow) {
        self.plan.whole = Some(row);
    }

    /// Tell the face at place `at` of the face table the entry `entry`. A place with no row tells
    /// nothing.
    pub(super) fn leg(&mut self, at: usize, entry: usize) {
        if let Some((legs, link)) = self.faces.call(at) {
            legs.mark(self.slot, entry, link);
        }
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    extern crate std;

    use std::boxed::Box;
    use std::time::{Duration, Instant};

    use super::*;

    /// A room of `slots` slots, made where it stays.
    fn room(slots: usize) -> Box<PlanRoom> {
        let mut place = Box::<PlanRoom>::new_uninit();
        // SAFETY: the box's place is aligned for a room, holds none and does not move.
        unsafe {
            PlanRoom::init_at(
                NonNull::from(&mut *place).cast(),
                UnmadeRows::for_a_test(0xa5),
                slots,
            )
        };
        // SAFETY: written whole above.
        unsafe { place.assume_init() }
    }

    /// The face legs of a test, made where they stay.
    fn legs() -> Box<FaceLegs> {
        let mut place = Box::<FaceLegs>::new_uninit();
        // SAFETY: the box's place is aligned and valid for writes of the legs.
        unsafe { FaceLegs::init_at(place.as_mut_ptr()) };
        // SAFETY: written whole above.
        unsafe { place.assume_init() }
    }

    /// A room made over other bytes writes none of its plans, nor does a take, whose plan is empty
    /// whatever its slot holds, nor the operation's own message put in it: a slot's bytes are written
    /// by the first change its plan copies, and no other's with them. Turned red by a making, a take
    /// or an own message that writes a slot, by a plan whose words are read off its slot, or by a
    /// word of the room left unwritten.
    #[test]
    fn a_room_writes_a_slot_as_a_change_is_put_in_its_plan_and_not_before() {
        const OTHER: u8 = 0xa5;
        let mut place = Box::<PlanRoom>::new_uninit();
        // SAFETY: the box's place is valid for writes of its size.
        unsafe { place.as_mut_ptr().write_bytes(OTHER, 1) };
        // SAFETY: the box's place is aligned for a room, holds none and does not move.
        unsafe {
            PlanRoom::init_at(
                NonNull::from(&mut *place).cast(),
                UnmadeRows::for_a_test(OTHER),
                caps::PLAN_SLOTS,
            )
        };
        // SAFETY: every field is written but the plans, which a room holds unwritten.
        let room = unsafe { place.assume_init() };
        // A room that holds its plans itself was handed no place of them to leave as it was.
        #[cfg(not(wz_rows_apart))]
        for plan in room.plans.iter() {
            // SAFETY: the plan's place, which no hold is on, is valid for writes of its size.
            unsafe { plan.get().write_bytes(OTHER, 1) };
        }
        let untouched = |slot: usize| {
            let plan = room.plans[slot].get().cast::<u8>();
            (0..core::mem::size_of::<Plan>()).all(|at| {
                // SAFETY: inside the slot's place, whose every byte was written above and which no
                // hold is on while it is read.
                unsafe { plan.add(at).read() == OTHER }
            })
        };
        assert!((0..caps::PLAN_SLOTS).all(untouched), "the making wrote one");
        assert_eq!(room.refused(), 0);
        let mut slot = room
            .take(OnFull::Block(Some(0)), || 0)
            .expect("CONTROL: a free slot");
        assert_eq!(slot.at(), 0, "the first slot first");
        assert_eq!((slot.plan().len, slot.plan().whole()), (0, None));
        #[cfg(feature = "group")]
        assert_eq!(slot.plan().text_len, 0);
        assert!((0..caps::PLAN_SLOTS).all(untouched), "the take wrote one");
        let own = Draft::new(&mut slot, LegsOf::over(&(), |_, _| None)).own();
        assert_eq!((own, slot.plan().len), (Some(0), 1));
        assert!(
            (0..caps::PLAN_SLOTS).all(untouched),
            "the own message wrote"
        );
        #[cfg(feature = "group")]
        {
            #[cfg(feature = "queryable")]
            assert!(slot.plan().is_own(0));
            assert!(slot.plan().entry(0).is_none(), "no change of the groups");
            let change = Draft::new(&mut slot, LegsOf::over(&(), |_, _| None))
                .change(|_| Some(Kept::KeyexprGone(3)));
            assert_eq!(change, Some(1));
            assert!(matches!(slot.plan().entry(1), Some(Kept::KeyexprGone(3))));
            assert!(!untouched(0), "CONTROL: a slot written is told apart");
            assert!(
                (1..caps::PLAN_SLOTS).all(untouched),
                "another's was written"
            );
        }
        drop(slot);
    }

    /// A text copied into a plan reads back whole and by its tail, and one past the plan's room is
    /// not copied and takes none of it. Turned red by a copy that writes past the text it was
    /// given room for, or a tail measured from the front.
    #[cfg(feature = "group")]
    #[test]
    fn a_plans_text_reads_back_and_refuses_what_has_no_room() {
        let room = room(1);
        let mut slot = room
            .take(OnFull::Block(Some(0)), || 0)
            .expect("CONTROL: a free slot");
        let plan = slot.plan_mut();
        let span = plan.copy("home/kitchen").expect("room for a key");
        assert_eq!(plan.text(span), "home/kitchen");
        assert_eq!(plan.text(span.tail(7).unwrap()), "kitchen");
        assert_eq!(span.tail(13), None, "longer than the text");
        let long = "x".repeat(plan.bytes().text.len());
        assert_eq!(plan.copy(&long), None, "past the room left");
        assert_eq!(
            plan.text(span),
            "home/kitchen",
            "the refused copy took nothing"
        );
    }

    /// The first entry a decision tells a face takes the face's next ticket and the link it has,
    /// later entries join that leg, and each slot's leg is the face's in the order of its decision:
    /// the second is at its turn only once the first is written. Turned red by a second entry that
    /// takes a ticket of its own, a written leg that does not pass the turn on, or a leg that keeps
    /// another link than the one it was decided on.
    #[test]
    fn a_faces_legs_are_at_their_turn_in_the_order_of_their_decisions() {
        let face = legs();
        face.mark(0, 0, 0);
        face.mark(0, 2, 0);
        face.mark(1, 1, 3);
        let first = face.leg(0).expect("slot 0 has a leg");
        let second = face.leg(1).expect("slot 1 has a leg");
        assert_eq!(first.entries, 0b101, "both entries in one leg");
        assert_eq!((first.ticket, second.ticket), (0, 1));
        assert!(
            face.at_turn(first),
            "CONTROL: the first decision is at its turn"
        );
        assert!(!face.at_turn(second), "the second waits for the first");
        face.written(0);
        assert_eq!(face.leg(0), None);
        assert!(face.at_turn(second));
        assert!(second.is_on(3), "CONTROL: the link it was decided on");
        assert!(!second.is_on(4), "a leg decided on another link");
    }

    /// A leg written but for the entries its link had no room for keeps those and steps aside: the
    /// next decision's leg is at its turn at once, and the leg aside passes no turn on when its
    /// rest is written, nor twice when it steps aside again. The CONTROL is the next decision
    /// waiting while the first is at its turn. Turned red by `step_aside` keeping the written
    /// entries or keeping the turn, which leaves every later leg to the face waiting behind a
    /// writer's wait for room, or by a turn passed twice for one leg, which lets a later leg
    /// overtake one still at its turn.
    #[test]
    fn a_leg_left_for_room_steps_aside_and_passes_its_turn_on() {
        let face = legs();
        face.mark(0, 0, 0);
        face.mark(0, 1, 0);
        face.mark(0, 2, 0);
        face.mark(1, 0, 0);
        face.mark(2, 0, 0);
        let (first, next, last) = (
            face.leg(0).expect("slot 0 has a leg"),
            face.leg(1).expect("slot 1 has a leg"),
            face.leg(2).expect("slot 2 has a leg"),
        );
        assert!(face.at_turn(first));
        assert!(!face.at_turn(next), "CONTROL: the next decision waits");
        assert!(!face.is_aside(0));
        face.step_aside(0, 0b110);
        let left = face.leg(0).expect("the leg stands");
        assert_eq!(left.entries, 0b110, "the rest is kept");
        assert!(face.is_aside(0), "out of the face's order");
        assert!(face.at_turn(next), "the next decision is at its turn");
        face.step_aside(0, 0b100);
        assert!(face.at_turn(next), "a second step aside passes nothing on");
        face.written(0);
        assert!(!face.is_aside(0) && face.leg(0).is_none());
        assert!(
            face.at_turn(next),
            "the rest written aside passes no turn on"
        );
        face.written(1);
        assert!(face.at_turn(last), "the next writer passes its turn on");
    }

    /// The declaration a plan fails whole is the one its own decision marked: a slot taken again
    /// marks none and has noted no refusal, so an operation never takes back a declaration of the
    /// one before it. The CONTROL is the mark and the refusal read back in the slot that made them.
    /// Turned red by a plan whose mark outlives its operation (`HeldPlan::over`), or a slot whose
    /// refusal note does (`PlanRoom::take`).
    #[test]
    fn a_plans_declaration_that_fails_whole_is_its_own_decisions() {
        let row = DeclaredRow {
            table: wz_session_core::session_tables::DeclaredTable::Subscribers,
            row: core::num::NonZeroU32::MIN,
        };
        let room = room(1);
        let mut slot = room
            .take(OnFull::Block(Some(0)), || 0)
            .expect("CONTROL: a free slot");
        assert_eq!(slot.plan().whole(), None, "a fresh plan marks nothing");
        Draft::new(&mut slot, LegsOf::over(&(), |_, _| None)).fails_whole(row);
        slot.note_refused_whole();
        assert_eq!(
            slot.plan().whole(),
            Some(row),
            "CONTROL: the decision's mark"
        );
        assert!(slot.refused_whole(), "CONTROL: the write's note");
        drop(slot);
        let again = room
            .take(OnFull::Block(Some(0)), || 0)
            .expect("the slot given back");
        assert_eq!(again.plan().whole(), None, "the next operation's plan");
        assert!(!again.refused_whole(), "and no refusal noted for it");
    }

    /// With every slot taken, an operation that blocks with no time left is refused at once and
    /// counted, one with a bound is refused at it, and one with none waits until a slot comes free.
    /// Turned red by a refusal that is not counted, a blocked take that misses the ring of a slot
    /// given back, or a bound that is not kept.
    #[test]
    fn a_full_room_refuses_past_its_bound_and_holds_a_block_until_a_slot_is_free() {
        let room = room(1);
        let held = room
            .take(OnFull::Block(Some(0)), || 0)
            .expect("CONTROL: the one slot");
        assert!(
            room.take(OnFull::Block(Some(0)), || 0).is_none(),
            "every slot taken"
        );
        assert_eq!(room.refused(), 1);
        let started = Instant::now();
        let clock = || started.elapsed().as_millis() as u64;
        assert!(
            room.take(OnFull::Block(Some(30)), clock).is_none(),
            "refused at its bound"
        );
        assert!(started.elapsed() >= Duration::from_millis(30));
        assert_eq!(room.refused(), 2);
        std::thread::scope(|scope| {
            let waiter = scope.spawn(|| {
                let started = Instant::now();
                let slot = room.take(OnFull::Block(None), || 0).map(|slot| slot.at());
                (slot, started.elapsed())
            });
            std::thread::sleep(Duration::from_millis(30));
            drop(held);
            let (slot, took) = waiter.join().expect("the blocked take");
            assert_eq!(slot, Some(0), "the slot given back");
            assert!(
                took < Duration::from_secs(30),
                "woken by the give back ({took:?})"
            );
        });
        assert_eq!(room.refused(), 2, "a take that waited is not refused");
    }
}
