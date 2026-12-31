// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The faces of the session, as the program's watchers of them are told: each face that comes up
//! or goes is held untold in the place it holds ([`Untold`], [`FacePlane::came`],
//! [`FacePlane::went`]), and handed out where the session hands out its callbacks, with no lock
//! held, so a watcher that reaches back into the session (one that lists the transports) finds it
//! free.
//!
//! A place holds at most its arrival and its departure untold. The plane keeps the order the
//! changes were held in as a queue of the seats that hold them ([`Seat`]), one entry for each
//! change, and the owner of the places takes out the change of the seat at its front
//! ([`FacePlane::next_seat`]), so the watchers are told the changes in the order the owner made
//! them, each numbered as it is taken out ([`FacePlane::take_next`]). A place is not given to
//! another face, nor dialled again, until its departure is told, so an arrival is held only in a
//! place that holds nothing untold and a third change is never held: every change of every face
//! is told, once and in order, and nothing is lost past a bound or reconciled after.
//!
//! A change is held only while something watches: the face the open brought up is not announced
//! to a watcher that came after it, which reads the faces that stand for its history, as
//! zenoh-pico's listener does.
//!
//! The watchers lie in the plane: the sinks of the session's own parts, as many as the build
//! holds ([`MAX_WATCHERS`]), and beside them the listeners its program declares, which the ABI
//! keeps in rows of a type of its own ([`FaceListeners`]). So a plane placed where the session
//! opened ([`FacePlane::place_in`]) is watched and told its faces with nothing allocated. A watch
//! past either's bound is refused.
//!
//! [`MAX_WATCHERS`]: crate::face_plane::MAX_WATCHERS
//! [`FaceListeners`]: crate::face_plane::FaceListeners
//! [`Untold`]: crate::face_plane::Untold
//! [`FacePlane::came`]: crate::face_plane::FacePlane::came
//! [`FacePlane::went`]: crate::face_plane::FacePlane::went
//! [`FacePlane::take_next`]: crate::face_plane::FacePlane::take_next
//! [`FacePlane::next_seat`]: crate::face_plane::FacePlane::next_seat
//! [`Seat`]: crate::face_plane::Seat
//! [`FacePlane::place_in`]: crate::face_plane::FacePlane::place_in

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::Cell;
use core::mem::{ManuallyDrop, MaybeUninit};
use core::ptr::{addr_of_mut, NonNull};

use crate::bounded::{Arena, CapacityFull, LendRefused, ZeroEmpty, ZeroOption};
use crate::face::{FaceEventKind, FaceRowSink, NumberedRow};
use crate::face_table::PeerFacts;
use crate::limits::SessionLimits;
use crate::member_row::MemberTold;
use crate::placed::Placed;
use crate::plane_lock::{LockFamily, Pending, Queued};

/// The watchers a plane holds at once: one for each connectivity listener the session holds, of
/// transports and of links, which is the most a program that declares a watch for each of its
/// listeners asks for. A watch past them is refused.
pub const MAX_WATCHERS: usize = list_rows(core::marker::PhantomData::<WatcherSinks>);

/// The watchers' sinks, each beside the id that stops it.
type WatcherSinks = heapless::Vec<
    (u64, FaceRowSink),
    { crate::caps::MAX_TRANSPORT_EVENTS_LISTENERS + crate::caps::MAX_LINK_EVENTS_LISTENERS },
>;

/// The rows a heapless list holds, read off its type.
const fn list_rows<T, const N: usize>(_: core::marker::PhantomData<heapless::Vec<T, N>>) -> usize {
    N
}

/// A program's listeners of the faces, kept in the session's plane where it was placed: the one
/// type an engine's callbacks name, whose rows, their bounds and each listener's end are its own.
/// The plane tells them each change its hand-out takes, asks whether any listens, and closes them
/// with itself; a listener is written and stopped through the type ([`FacePlane::listeners`]).
pub trait FaceListeners: Send + Sync + Sized + 'static {
    /// Make the listeners in `at`, none listening, holding as many as `limits` admit.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The listeners are not moved from `at` until they are dropped there.
    unsafe fn init_at(at: NonNull<Self>, limits: &SessionLimits);

    /// Whether any listens.
    fn listening(&self) -> bool;

    /// Tell the listeners owed the change `row` is of that its face came or went, as `kind` says,
    /// with no lock of the plane held. One hand-out tells at a time ([`FacePlane::hand_out`]).
    fn tell(&self, kind: FaceEventKind, row: &NumberedRow);

    /// Stop every listener and let go of what it calls, with no lock of the plane held.
    fn close(&self);
}

/// The listeners of an engine whose program declares none: the plane holds its sinks alone.
impl FaceListeners for () {
    unsafe fn init_at(_: NonNull<Self>, _: &SessionLimits) {}

    fn listening(&self) -> bool {
        false
    }

    fn tell(&self, _: FaceEventKind, _: &NumberedRow) {}

    fn close(&self) {}
}

/// The sinks, each under the id that stops it, in the order of their ids.
struct Watchers {
    /// The id the last watcher was given, `0` before the first.
    last: u64,
    /// Let go of by the plane's close alone ([`FacePlane::close`]), which the plane's drop runs
    /// too: one body lets a sink go, with no lock held.
    sinks: ManuallyDrop<WatcherSinks>,
}

/// What one place of the faces (a face's place in the face table, a member's row of a group)
/// holds untold: at most its arrival and its departure, the arrival held first. The departure
/// holds what the place's face went as (`T`), which the place no longer holds once another face
/// takes it; an arrival is of the face the place holds, or, when its departure is untold too, of
/// the face that departure is of.
///
/// A place that holds nothing untold is all zero bytes.
pub struct Untold<T> {
    came: bool,
    went: ZeroOption<T>,
}

// SAFETY: `false` says no arrival is held, and a `ZeroOption` of zero bytes holds no departure.
unsafe impl<T> ZeroEmpty for Untold<T> {}

/// What a place was last announced as to the watchers ([`Untold::announced`]): the state a
/// history of the faces reads, which every change told after it is a change of.
#[derive(Debug, PartialEq, Eq)]
pub enum Announced<'a, T> {
    /// No face of the place stands as announced.
    Absent,
    /// The place's face stands as announced as the one its untold departure is of.
    As(&'a T),
    /// The place holds nothing untold: as announced, its face stands when it stands now, as it
    /// stands.
    AsItStands,
}

/// A change a place held untold, as its owner takes it out to hand it out.
#[derive(Debug, PartialEq, Eq)]
pub enum UntoldChange<T> {
    /// The place's face came: the face its departure, untold too and after it, is of, or `None`
    /// for the face the place holds now.
    Came(Option<T>),
    /// The place's face went, as it went.
    Went(T),
}

impl<T> Untold<T> {
    /// A place that holds nothing untold.
    pub const fn new() -> Self {
        Self {
            came: false,
            went: ZeroOption::NONE,
        }
    }

    /// Whether the place holds nothing untold.
    pub fn is_empty(&self) -> bool {
        !self.came && self.went.is_none()
    }

    /// Whether the place holds a departure untold, which its owner keeps the place for.
    pub fn owes_departure(&self) -> bool {
        self.went.is_some()
    }

    /// Hold the arrival, in a place that holds nothing untold: the owner of the places gives a
    /// place to no face, and dials no face again, while its departure is untold. So an arrival held
    /// is before the departure beside it.
    fn came(&mut self) {
        debug_assert!(
            self.is_empty(),
            "an arrival is held only in a place that holds nothing untold, not beside its departure"
        );
        self.came = true;
    }

    /// Hold the departure of the face that went as `of`, in a place that holds no departure
    /// untold: a face goes once before its place takes another.
    fn went(&mut self, of: T) {
        debug_assert!(self.went.is_none(), "a place holds one departure untold");
        self.went.put(of);
    }

    /// What the place was last announced as, read from what it holds untold and nothing else: a
    /// place whose departure is untold was announced standing as the face that departure is of
    /// (its arrival was taken, or it would be untold too); one whose arrival is untold was not
    /// announced standing; one that holds nothing was announced as it stands.
    pub fn announced(&self) -> Announced<'_, T> {
        match (self.came, self.went.as_ref()) {
            (true, _) => Announced::Absent,
            (false, Some(of)) => Announced::As(of),
            (false, None) => Announced::AsItStands,
        }
    }

    /// The first change the place holds untold, taken out.
    pub fn take_first(&mut self) -> Option<UntoldChange<T>>
    where
        T: Clone,
    {
        if core::mem::take(&mut self.came) {
            return Some(UntoldChange::Came(self.went.as_ref().cloned()));
        }
        self.went.take().map(UntoldChange::Went)
    }
}

impl<T> Default for Untold<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// How many changes of one cell of the faces (a face's place, a joined link's own place, a
/// member's row of a group) are held untold at once at most: its arrival and its departure. A cell
/// takes an arrival only while it holds nothing untold, and is given to no other face or member
/// while its departure is untold ([`Untold`]), so a third change of one cell is never held, and a
/// queue of this many seats for each cell its owner keeps is never full.
pub const SEATS_PER_CELL: usize = 2;

/// A cell of the faces, as its owner numbers it: what the plane's queue names a change held untold
/// by, the owner taking the change out of the cell the seat names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seat(u32);

impl Seat {
    /// The cell the owner numbers `number`.
    pub const fn new(number: u32) -> Self {
        Self(number)
    }

    /// The number of the cell.
    pub const fn number(self) -> u32 {
        self.0
    }
}

/// The cells a plane's queue of seats lies in, lent where the plane is made: [`SEATS_PER_CELL`]
/// for each cell its owner keeps.
pub struct SeatCells {
    at: NonNull<MaybeUninit<Seat>>,
    len: usize,
}

impl SeatCells {
    /// No cell: the queue of a plane that holds no change until it is given room
    /// ([`FacePlane::room_for`]).
    pub const fn none() -> Self {
        Self {
            at: NonNull::dangling(),
            len: 0,
        }
    }

    /// The cells of `cells`.
    ///
    /// # Safety
    /// `cells` is valid for reads and writes of its length, is reached by nothing but the plane it
    /// is lent to, and is neither moved nor let go of until that plane is dropped.
    pub unsafe fn lent(cells: NonNull<[MaybeUninit<Seat>]>) -> Self {
        Self {
            at: cells.cast(),
            len: cells.len(),
        }
    }
}

/// The most seats a plane's queue holds: past it a growth is refused, so the ring's sums stay in a
/// word.
pub const MOST_SEATS: usize = 1 << 31;

/// [`MOST_SEATS`] as the queue counts.
const MOST_SEATS_HELD: u32 = 1 << 31;

/// The order's flags and its count of the histories being read, in one word: the flags in its top
/// bits, the count below them. Beside the ring's three counts it fills the word the pointer's
/// alignment leaves, so the order is its counts and no padding.
#[derive(Clone, Copy)]
struct Marks(u32);

impl Marks {
    /// A change may be held untold since the owner of the places last found none.
    const OWED: u32 = 1 << 31;
    /// A hand-out tells the watchers now: the one authority that takes the changes out
    /// ([`FacePlane::hand_out`]).
    const TELLING: u32 = 1 << 30;
    /// The ring's cells are the heap's, which the order lets go of; lent ones are the owner's.
    const OF_HEAP: u32 = 1 << 29;
    /// The bits of the count of the histories being read ([`FacePlane::begin_history`]); a count
    /// at its most stays there, as the count of a word did at the word's.
    const HISTORIES: u32 = Self::OF_HEAP - 1;

    fn has(self, mark: u32) -> bool {
        self.0 & mark != 0
    }

    fn set(&mut self, mark: u32, on: bool) {
        if on {
            self.0 |= mark;
        } else {
            self.0 &= !mark;
        }
    }

    fn histories(self) -> u32 {
        self.0 & Self::HISTORIES
    }

    fn begin_history(&mut self) {
        if self.histories() < Self::HISTORIES {
            // Below the count's most, so it stays in the count's bits.
            self.0 = self.0.wrapping_add(1);
        }
    }

    fn end_history(&mut self) {
        if self.histories() > 0 {
            // Above zero in the count's bits, so the marks above them are not touched.
            self.0 = self.0.wrapping_sub(1);
        }
    }
}

/// The hand-out of the session's faces' changes: the seats of the changes held untold in the
/// order they were held, the first at the front, round a ring of cells lent to the plane or, once
/// the owner's cells grew past them, of the heap; whether a change is owed and whether one is being
/// told; and how many were taken out.
struct Order {
    cells: NonNull<MaybeUninit<Seat>>,
    len: u32,
    front: u32,
    held: u32,
    marks: Marks,
    /// How many changes were taken out: the number the next one is told by. One no row tells counts
    /// too, so a change's number is its place in the order they were held.
    taken: u64,
}

// SAFETY: the cells are the order's alone, lent to it or taken of the heap by it, and are reached
// only through it, under the plane's lock.
unsafe impl Send for Order {}

impl Order {
    /// An order owing nothing, its ring in `cells`, of at most [`MOST_SEATS`] of them.
    fn new(cells: SeatCells) -> Self {
        Self {
            cells: cells.at,
            len: u32::try_from(cells.len).map_or(MOST_SEATS_HELD, |len| len.min(MOST_SEATS_HELD)),
            front: 0,
            held: 0,
            marks: Marks(0),
            taken: 0,
        }
    }

    /// Hold a change of the cell `seat` names; the watchers are then owed it.
    // Out of line: every arrival and departure of a face, a link or a member holds its change
    // here, and the ring's push and the mark are one body for all of them rather than one in each.
    #[inline(never)]
    fn hold(&mut self, seat: Seat) {
        self.push(seat);
        self.marks.set(Marks::OWED, true);
    }

    /// Hold `seat` last. The ring holds a seat for each change of each cell, two at most a cell
    /// ([`SEATS_PER_CELL`]), so it is never full: no change is refused or dropped here.
    fn push(&mut self, seat: Seat) {
        debug_assert!(
            self.held < self.len,
            "the queue is never full: two seats a cell bound the changes held"
        );
        let at = self.ahead(self.held);
        // SAFETY: `at` is below the length of the cells, valid for writes of it.
        unsafe {
            self.cells
                .as_ptr()
                .add(at as usize)
                .write(MaybeUninit::new(seat))
        };
        // Below the length before, so it does not wrap.
        self.held = self.held.wrapping_add(1);
    }

    /// The cell `seats` past the front, round the ring: `seats` is at most the length.
    fn ahead(&self, seats: u32) -> u32 {
        // The front is below the length and `seats` at most it, and the length is at most
        // `MOST_SEATS`, so the sum does not wrap, and is below twice the length.
        let at = self.front.wrapping_add(seats);
        if at >= self.len {
            at.wrapping_sub(self.len)
        } else {
            at
        }
    }

    /// The seat at the front, taken out.
    fn pop(&mut self) -> Option<Seat> {
        if self.held == 0 {
            return None;
        }
        // SAFETY: the front cell holds the first seat held, which `push` wrote.
        let seat = unsafe {
            self.cells
                .as_ptr()
                .add(self.front as usize)
                .read()
                .assume_init()
        };
        // Above zero, so it does not wrap.
        self.held = self.held.wrapping_sub(1);
        // An empty ring begins at its first cell again: a queue that is told as it is held stays in
        // the first pages of its cells, however many changes pass through it.
        self.front = if self.held == 0 { 0 } else { self.ahead(1) };
        self.taken = self.taken.wrapping_add(1);
        Some(seat)
    }

    /// Room for the changes of `cells` more cells of the owner's: cells of the heap as many as the
    /// ring's and theirs, the seats held moved there in their order, and the cells it held let go
    /// of where they are the heap's. `false`, the ring as it was, where the heap refuses them or
    /// they would pass [`MOST_SEATS`].
    fn room_for(&mut self, cells: usize) -> bool {
        let Some(len) = cells
            .checked_mul(SEATS_PER_CELL)
            .and_then(|seats| seats.checked_add(self.len as usize))
            .filter(|len| *len <= MOST_SEATS)
            .and_then(|len| u32::try_from(len).ok())
        else {
            return false;
        };
        let mut moved: Vec<MaybeUninit<Seat>> = Vec::new();
        if moved.try_reserve_exact(len as usize).is_err() {
            return false;
        }
        for at in 0..self.held {
            // SAFETY: each held seat lies in a cell `push` wrote, below the length.
            moved.push(unsafe { self.cells.as_ptr().add(self.ahead(at) as usize).read() });
        }
        moved.resize(len as usize, MaybeUninit::uninit());
        let moved = NonNull::from(Box::leak(moved.into_boxed_slice()));
        self.let_go();
        self.cells = moved.cast();
        self.len = len;
        self.front = 0;
        self.marks.set(Marks::OF_HEAP, true);
        true
    }

    /// Let go of the ring's cells where they are the heap's; lent ones are the owner's.
    fn let_go(&mut self) {
        if self.marks.has(Marks::OF_HEAP) {
            self.marks.set(Marks::OF_HEAP, false);
            let cells = core::ptr::slice_from_raw_parts_mut(self.cells.as_ptr(), self.len as usize);
            // SAFETY: cells of the heap are the box `room_for` leaked, of this length, and the mark
            // is taken off as they are let go of, so they are let go of once.
            drop(unsafe { Box::from_raw(cells) });
        }
    }
}

// The cells of the heap go with the order, as its lock lets it go, so the plane's drop takes no
// lock: one a fault left poisoned is let go of as any other.
impl Drop for Order {
    fn drop(&mut self) {
        self.let_go();
    }
}

impl Pending for Order {
    fn is_pending(&self) -> bool {
        self.marks.has(Marks::OWED)
    }
}

/// The watchers of the session's faces, the sinks of its own parts and the listeners `L` of its
/// program, and the order the faces' changes are held untold in, the sinks and the order each
/// under a lock of the engine's ([`LockFamily`]).
pub struct FacePlane<K: LockFamily, L: FaceListeners = ()> {
    watchers: K::Lock<Watchers>,
    listeners: L,
    /// The order of the faces' changes, and whether one is owed, which every delivery reads with
    /// no lock taken: it looks for a change on each of its passes and almost never finds one.
    order: Queued<K, Order>,
}

impl<K: LockFamily, L: FaceListeners> FacePlane<K, L> {
    /// A plane made in `at` with its locks, watched by none and owing nothing, its listeners
    /// bounded as `limits` say, the seats of the changes it holds kept in `seats`.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The plane is not moved from `at` until it is dropped there.
    pub unsafe fn init_at(at: NonNull<Self>, limits: &SessionLimits, seats: SeatCells) {
        let at = at.as_ptr();
        // SAFETY: `at` is valid for writes of a `Self` that stays there (the caller's contract),
        // so each field is too, and each is written once.
        unsafe {
            K::init_at(
                NonNull::new_unchecked(addr_of_mut!((*at).watchers)),
                |watchers| watchers.write(Self::no_watcher()),
            );
            L::init_at(
                NonNull::new_unchecked(addr_of_mut!((*at).listeners)),
                limits,
            );
            Queued::init_at(NonNull::new_unchecked(addr_of_mut!((*at).order)), |order| {
                order.write(Order::new(seats))
            });
        }
    }

    /// A plane as [`Self::init_at`] makes it, built in the next span of `arena`, where it lies
    /// for as long as the owner handed back. Refused, as the arena refuses the span, past what is
    /// left.
    pub fn place_in(
        arena: &mut Arena,
        limits: &SessionLimits,
        seats: SeatCells,
    ) -> Result<Placed<Self>, LendRefused> {
        // SAFETY: `place_with` hands a place aligned for a plane and valid for writes of one,
        // where it stays, and `init_at` leaves a whole plane there.
        unsafe {
            arena.place_with(|at: *mut Self| {
                Self::init_at(NonNull::new_unchecked(at), limits, seats)
            })
        }
    }

    /// The watchers of a plane no one watches yet.
    fn no_watcher() -> Watchers {
        Watchers {
            last: 0,
            sinks: ManuallyDrop::new(heapless::Vec::new()),
        }
    }

    /// The program's listeners, which a declare writes and an undeclare stops.
    pub fn listeners(&self) -> &L {
        &self.listeners
    }

    /// Tell `sink` each change of a face from now on, under the id that stops it: from 1, one
    /// past the last watcher's. Refused, with `sink` handed back to be let go of by the caller
    /// with no lock of the plane held and no id taken, when the plane holds [`MAX_WATCHERS`].
    pub fn watch(&self, sink: FaceRowSink) -> Result<u64, CapacityFull<FaceRowSink>> {
        K::with(&self.watchers, |watchers| {
            let id = watchers.last.wrapping_add(1);
            watchers
                .sinks
                .push((id, sink))
                .map_err(|(_, sink)| CapacityFull(sink))?;
            watchers.last = id;
            Ok(id)
        })
    }

    /// Stop watcher `id`: `true` when one was registered under it. Its sink is let go of with no
    /// lock of the plane held, as a close lets go of each.
    pub fn unwatch(&self, id: u64) -> bool {
        let stopped = K::with(&self.watchers, |watchers| {
            let at = watchers.sinks.iter().position(|(held, _)| *held == id)?;
            Some(watchers.sinks.remove(at))
        });
        stopped.is_some()
    }

    /// Close the plane with its session: every watcher is stopped, as zenoh's close takes its
    /// listeners of transports and links out before it closes a transport
    /// (`zenoh/src/api/session.rs` @
    /// `std::mem::take(&mut state.transport_events_listeners)`) and zenoh-pico's clears them
    /// before its transport goes (`vendor/zenoh-pico/src/session/utils.c` @
    /// `_z_connectivity_transport_listener_intmap_clear(&zn->_connectivity_transport_event_listeners);`),
    /// so no face the close ends is told. Each sink is taken out alone and let go of with no lock
    /// of the plane held, so a sink whose end reaches back into the plane finds it free; the
    /// caller holds none of its own (`Session::close`, before its session's lock). A plane
    /// dropped unclosed is closed as it drops.
    // Never inlined: the session's close and the plane's drop share the one body.
    #[inline(never)]
    pub fn close(&self) {
        self.listeners.close();
        while let Some((_, sink)) = K::with(&self.watchers, |watchers| watchers.sinks.pop()) {
            drop(sink);
        }
    }

    /// Whether anything watches, which is whether a face's change is worth holding.
    pub fn watched(&self) -> bool {
        self.listeners.listening() || K::with(&self.watchers, |watchers| !watchers.sinks.is_empty())
    }

    /// Hold untold in `place`, the cell `seat` names, that its face came, after every change held
    /// before it. Called under the lock the owner of the places changes them under, which the
    /// hand-out takes them out under, so the queue's order is the order the owner made them in.
    pub fn came<T>(&self, place: &mut Untold<T>, seat: Seat) {
        self.order.with(|order| {
            place.came();
            order.hold(seat);
        });
    }

    /// Hold untold in `place`, the cell `seat` names, that its face went, as `of`; called as
    /// [`Self::came`] is.
    pub fn went<T>(&self, place: &mut Untold<T>, of: T, seat: Seat) {
        self.order.with(|order| {
            place.went(of);
            order.hold(seat);
        });
    }

    /// The seat of the first change held untold, taken out of the queue: the owner takes the first
    /// change of the cell it names, which is that change, as a cell's changes are held in its
    /// order. Called under the owner's lock, by the `take` of [`Self::take_next`].
    pub fn next_seat(&self) -> Option<Seat> {
        self.order.with(|order| order.pop())
    }

    /// Room in the queue for the changes of `cells` more cells of the owner's, which grew past
    /// the cells it was made for: [`SEATS_PER_CELL`] seats each, taken of the heap as the cells
    /// grow, so a change held is never refused for room. `false`, nothing taken, where the heap
    /// refuses them; the owner then makes none of those cells.
    pub fn room_for(&self, cells: usize) -> bool {
        self.order.with(|order| order.room_for(cells))
    }

    /// Whether a change may be held untold since the owner of the places last found none, read
    /// with no lock taken: what a pass that hands out nothing asks, and the only thing it asks.
    pub fn owed(&self) -> bool {
        self.order.is_pending()
    }

    /// Take out, under the owner's lock, the next change the owner's `take` finds (the first a
    /// place holds, its row handed with its ends written), numbered here by the count of the changes
    /// taken before it, for the hand-out to tell after the lock.
    /// While a history is read ([`Self::begin_history`]) nothing is taken and the plane stays
    /// owing, so the state a history reads is the one the changes taken so far announced; the
    /// history's end hands out what is owed. A change taken counts in what a history starts after
    /// ([`Self::begin_history`]); when `take` finds none the plane owes nothing until the next
    /// change, which is held under the same lock.
    pub fn take_next(
        &self,
        take: impl FnOnce() -> Option<(FaceEventKind, NumberedRow)>,
    ) -> Option<(FaceEventKind, NumberedRow)> {
        if self.paused() {
            return None;
        }
        let mut change = take();
        self.order.with(|order| match &mut change {
            Some((_, told)) => {
                told.at = order.taken.wrapping_sub(1);
            }
            None => order.marks.set(Marks::OWED, false),
        });
        change
    }

    /// The number the next change held is told by, read under the owner's lock: every change held
    /// by now, told or not, has one below it, so a watcher owed the changes from it on hears of
    /// what changes after this call and of nothing before it.
    pub fn next_held(&self) -> u64 {
        self.order
            .with(|order| order.taken.wrapping_add(u64::from(order.held)))
    }

    /// Whether a history is being read, which the hand-out waits for.
    fn paused(&self) -> bool {
        self.order.with(|order| order.marks.histories() > 0)
    }

    /// Begin a history of the faces, under the owner's lock, in the span that registers the
    /// listener it is read for: the changes numbered below the answer were taken out, so the
    /// history is the state they announced ([`Untold::announced`]), and the listener is to be told
    /// each change numbered at or past it. Until [`Self::end_history`] the hand-out takes nothing, so
    /// that state holds while the history is read with no lock held; the faces go on changing,
    /// and their changes are held in their places meanwhile.
    pub fn begin_history(&self) -> u64 {
        self.order.with(|order| {
            order.marks.begin_history();
            order.taken
        })
    }

    /// End a history begun with [`Self::begin_history`]; the caller hands out what is owed after,
    /// as a step does.
    pub fn end_history(&self) {
        self.order.with(|order| order.marks.end_history());
    }

    /// Hand out the changes the owner of the places takes out with `take` (through
    /// [`Self::take_next`], under the owner's lock), telling each to the watchers in the order
    /// taken: whether any was told. The plane's hand-out is one at a time, so the watchers hear
    /// the changes in the order they were taken whichever thread delivers: a call that finds a
    /// hand-out under way tells nothing and leaves what is owed to it, and the hand-out under way
    /// looks again once it lets go, so a change held while it told is not left owed with no
    /// hand-out to tell it. While a history is read it hands nothing out and leaves what is owed
    /// to the history's end.
    pub fn hand_out(&self, take: impl FnMut() -> Option<(FaceEventKind, NumberedRow)>) -> bool {
        self.hand_out_while(|| true, take)
    }

    /// [`Self::hand_out`] of the changes numbered below `bar` alone, an answer of
    /// [`Self::next_held`]: what an engine that tells the changes in one order with what else it
    /// hands its program tells at the mark it kept of them there, the later ones left to theirs.
    pub fn hand_out_before(
        &self,
        bar: u64,
        take: impl FnMut() -> Option<(FaceEventKind, NumberedRow)>,
    ) -> bool {
        self.hand_out_while(|| self.order.with(|order| order.taken) < bar, take)
    }

    /// The one hand-out, of the changes until `goes_on` says no more.
    #[inline(always)]
    fn hand_out_while(
        &self,
        goes_on: impl Fn() -> bool,
        mut take: impl FnMut() -> Option<(FaceEventKind, NumberedRow)>,
    ) -> bool {
        let mut handed = false;
        while goes_on() && self.owed() && !self.paused() {
            let Some(_telling) = Telling::claim(self) else {
                return handed;
            };
            while goes_on() {
                let Some((kind, told)) = take() else {
                    break;
                };
                self.tell(kind, &told);
                handed = true;
            }
        }
        handed
    }

    /// Tell each watcher that stood when the change was taken out, in the order they came, that
    /// the face of `row` came or went, as `kind` says, by the change's number. Each watcher is
    /// taken out of the lock alone and called with no lock held, so a sink that stops a watcher,
    /// its own or a later one, finds the plane free, and the watchers after it are still told; the
    /// list is not copied for the change. The program's listeners are told after the sinks, in the
    /// order of their own.
    pub fn tell(&self, kind: FaceEventKind, row: &NumberedRow) {
        let last = K::with(&self.watchers, |watchers| watchers.last);
        let mut after = 0;
        while let Some((id, sink)) = self.sink_after(after, last) {
            sink.tell(kind, row);
            after = id;
        }
        self.listeners.tell(kind, row);
    }

    /// The first watcher whose id is past `after` and not past `last`, with its id.
    fn sink_after(&self, after: u64, last: u64) -> Option<(u64, FaceRowSink)> {
        K::with(&self.watchers, |watchers| {
            watchers
                .sinks
                .iter()
                .find(|(id, _)| *id > after && *id <= last)
                .map(|(id, sink)| (*id, sink.clone()))
        })
    }
}

impl<K: LockFamily, L: FaceListeners> Drop for FacePlane<K, L> {
    fn drop(&mut self) {
        self.close();
    }
}

/// The hand-out of a plane's changes, claimed by one caller at a time and let go of as it drops,
/// so a watcher that unwinds lets it go too.
struct Telling<'a, K: LockFamily, L: FaceListeners>(&'a FacePlane<K, L>);

impl<'a, K: LockFamily, L: FaceListeners> Telling<'a, K, L> {
    /// The hand-out of `plane`, `None` while another caller holds it.
    fn claim(plane: &'a FacePlane<K, L>) -> Option<Self> {
        let claimed = plane.order.with(|order| {
            let free = !order.marks.has(Marks::TELLING);
            order.marks.set(Marks::TELLING, true);
            free
        });
        // Made only when claimed: a guard made and dropped for a refused claim would let go of the
        // hand-out its holder still tells under.
        if claimed {
            Some(Self(plane))
        } else {
            None
        }
    }
}

impl<K: LockFamily, L: FaceListeners> Drop for Telling<'_, K, L> {
    fn drop(&mut self) {
        self.0
            .order
            .with(|order| order.marks.set(Marks::TELLING, false));
    }
}

/// Where a session holds its faces' changes untold: a [`FacePlane`], or `()` for an engine whose
/// build watches no face, which holds nothing and for which no row is read.
pub trait FaceReports {
    /// Whether anything can watch: `false` for a report that is never read, so no row is read
    /// for it.
    const WATCHES: bool;

    /// Whether anything watches now.
    fn watched(&self) -> bool;

    /// Hold untold in `place`, the cell `seat` names, that its face came.
    fn came<T>(&self, place: &mut Untold<T>, seat: Seat);

    /// Hold untold in `place`, the cell `seat` names, that its face went, as `of`.
    fn went<T>(&self, place: &mut Untold<T>, of: T, seat: Seat);

    /// Room for the changes of `cells` more cells ([`FacePlane::room_for`]).
    fn room_for(&self, cells: usize) -> bool;
}

impl FaceReports for () {
    const WATCHES: bool = false;

    #[inline]
    fn watched(&self) -> bool {
        false
    }

    #[inline]
    fn came<T>(&self, _place: &mut Untold<T>, _seat: Seat) {}

    #[inline]
    fn went<T>(&self, _place: &mut Untold<T>, _of: T, _seat: Seat) {}

    /// Nothing is held, so nothing wants room.
    #[inline]
    fn room_for(&self, _cells: usize) -> bool {
        true
    }
}

impl<K: LockFamily, L: FaceListeners> FaceReports for FacePlane<K, L> {
    const WATCHES: bool = true;

    fn watched(&self) -> bool {
        FacePlane::watched(self)
    }

    fn came<T>(&self, place: &mut Untold<T>, seat: Seat) {
        FacePlane::came(self, place, seat);
    }

    fn went<T>(&self, place: &mut Untold<T>, of: T, seat: Seat) {
        FacePlane::went(self, place, of, seat);
    }

    fn room_for(&self, cells: usize) -> bool {
        FacePlane::room_for(self, cells)
    }
}

impl<T: FaceReports> FaceReports for Arc<T> {
    const WATCHES: bool = T::WATCHES;

    fn watched(&self) -> bool {
        T::watched(self)
    }

    fn came<U>(&self, place: &mut Untold<U>, seat: Seat) {
        T::came(self, place, seat);
    }

    fn went<U>(&self, place: &mut Untold<U>, of: U, seat: Seat) {
        T::went(self, place, of, seat);
    }

    fn room_for(&self, cells: usize) -> bool {
        T::room_for(self, cells)
    }
}

/// The owner of a plane placed in a session's arena, which the session's state holds.
impl<T: FaceReports> FaceReports for crate::placed::Placed<T> {
    const WATCHES: bool = T::WATCHES;

    fn watched(&self) -> bool {
        T::watched(self)
    }

    fn came<U>(&self, place: &mut Untold<U>, seat: Seat) {
        T::came(self, place, seat);
    }

    fn went<U>(&self, place: &mut Untold<U>, of: U, seat: Seat) {
        T::went(self, place, of, seat);
    }

    fn room_for(&self, cells: usize) -> bool {
        T::room_for(self, cells)
    }
}

/// The changes of a member of a group the session's watchers of its faces are still to be told,
/// kept in the member's row of the group's member table: what the member said of itself as it
/// came, kept from its arrival until its departure is told, and its arrival and departure untold
/// ([`Untold`]). The row is given to no other member while it keeps the facts
/// ([`MemberTold::holds`]), as a face's place whose departure is untold is given to no face, so
/// the table is the one record of a member for every reader. Written through the table held
/// shared, so in cells.
///
/// [`MemberTold::holds`]: crate::member_row::MemberTold::holds
pub struct MemberChanges {
    facts: Cell<Option<PeerFacts>>,
    untold: Cell<Untold<()>>,
}

impl MemberTold for MemberChanges {
    const EMPTY: Self = Self {
        facts: Cell::new(None),
        untold: Cell::new(Untold::new()),
    };

    fn holds(&self) -> bool {
        self.facts.get().is_some()
    }
}

impl MemberChanges {
    /// The member that came, `facts`, its arrival held untold by `reports` as a change of the
    /// cell `seat` names, the row's. The row was given to it free: a row that keeps a member is
    /// given to none.
    pub fn came(&self, facts: PeerFacts, reports: &impl FaceReports, seat: Seat) {
        self.facts.set(Some(facts));
        let mut untold = Untold::new();
        reports.came(&mut untold, seat);
        self.untold.set(untold);
    }

    /// The member the row keeps went, its departure held untold by `reports` as a change of the
    /// cell `seat` names; a row that keeps none, or one whose departure is untold already, is left
    /// as it is, so a member goes once.
    pub fn went(&self, reports: &impl FaceReports, seat: Seat) {
        if self.facts.get().is_none() {
            return;
        }
        self.with_untold(|untold| {
            if !untold.owes_departure() {
                reports.went(untold, (), seat);
            }
        });
    }

    /// What `read` makes of the changes the row holds untold, which it leaves as they are to stay.
    fn with_untold<X>(&self, read: impl FnOnce(&mut Untold<()>) -> X) -> X {
        let mut untold = self.untold.take();
        let answer = read(&mut untold);
        self.untold.set(untold);
        answer
    }

    /// Whether the row holds a change untold.
    pub fn holds_untold(&self) -> bool {
        self.with_untold(|untold| !untold.is_empty())
    }

    /// Take the first change the row holds untold, with the facts of its member: a member that
    /// went lets the row go once nothing of it is untold.
    pub fn take_first(&self) -> Option<(UntoldChange<()>, PeerFacts)> {
        let facts = self.facts.get()?;
        let change = self.with_untold(Untold::take_first)?;
        if matches!(change, UntoldChange::Went(())) {
            self.facts.set(None);
        }
        Some((change, facts))
    }

    /// The member as the changes taken out of the row announced it ([`Untold::announced`]): one
    /// whose arrival is untold is none yet; one that went whose departure alone is untold still
    /// is.
    pub fn announced(&self) -> Option<PeerFacts> {
        if self.with_untold(|untold| matches!(untold.announced(), Announced::Absent)) {
            return None;
        }
        self.facts.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::face::{FaceLinkRow, LentEnd, LinkTexts, RowEnds};
    use alloc::vec::Vec;
    // The host's mutex: a plane shared behind an `Arc` is reached from any thread, as an engine's is.
    use crate::plane_lock::StdLocks;
    use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::Mutex;

    /// A plane made in a box of its own.
    fn plane<K: LockFamily>() -> alloc::boxed::Box<FacePlane<K>> {
        plane_of()
    }

    /// The cells a test's plane holds changes of at most.
    const CELLS: usize = 4;

    /// [`plane`], holding the listeners `L`, with room on the heap for [`CELLS`] cells.
    fn plane_of<K: LockFamily, L: FaceListeners>() -> alloc::boxed::Box<FacePlane<K, L>> {
        // SAFETY: the box's place is valid for writes of the plane, which stays there.
        let plane = crate::plane_lock::boxed_at(|at| unsafe {
            FacePlane::init_at(at, &SessionLimits::BUILD, SeatCells::none())
        });
        assert!(
            plane.room_for(CELLS),
            "the heap has room for a test's cells"
        );
        plane
    }

    /// A plane whose queue lies in `cells`, which outlive it.
    fn plane_in(cells: &mut [MaybeUninit<Seat>]) -> alloc::boxed::Box<FacePlane<StdLocks>> {
        // SAFETY: the box's place is valid for writes of the plane, which stays there; the cells
        // are the caller's, reached through the plane alone, and outlive it.
        crate::plane_lock::boxed_at(|at| unsafe {
            FacePlane::init_at(
                at,
                &SessionLimits::BUILD,
                SeatCells::lent(NonNull::from(cells)),
            )
        })
    }

    /// The cell of the place at `at` of a test's places.
    fn seat(at: usize) -> Seat {
        Seat::new(u32::try_from(at).unwrap())
    }

    /// A program's listeners that count what the plane asks of them.
    #[derive(Default)]
    struct CountedListeners {
        listening: core::sync::atomic::AtomicBool,
        told: Mutex<Vec<(FaceEventKind, u64)>>,
        closes: AtomicUsize,
    }

    impl FaceListeners for CountedListeners {
        unsafe fn init_at(at: NonNull<Self>, _: &SessionLimits) {
            // SAFETY: `at` is valid for writes of the listeners (the caller's contract).
            unsafe { at.as_ptr().write(Self::default()) };
        }

        fn listening(&self) -> bool {
            self.listening.load(Ordering::Relaxed)
        }

        fn tell(&self, kind: FaceEventKind, row: &NumberedRow) {
            self.told.lock().unwrap().push((kind, row.at));
        }

        fn close(&self) {
            self.listening.store(false, Ordering::Relaxed);
            self.closes.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// The plane watches while its program's listeners listen, tells them each change by its
    /// number with no sink beside them, and closes them with itself. CONTROL: a plane whose
    /// listeners listen to nothing is not watched. Turned red by a plane that reads its sinks alone
    /// for whether it is watched, tells the sinks alone, or leaves the listeners at its close.
    #[test]
    fn a_programs_listeners_are_told_and_closed_with_the_plane() {
        let plane = plane_of::<StdLocks, CountedListeners>();
        assert!(!plane.watched(), "CONTROL: nothing listens");
        plane.listeners().listening.store(true, Ordering::Relaxed);
        assert!(plane.watched(), "a listener alone makes the plane watched");
        let mut told = numbered(1);
        told.at = 7;
        plane.tell(FaceEventKind::Down, &told);
        assert_eq!(
            *plane.listeners().told.lock().unwrap(),
            [(FaceEventKind::Down, 7)]
        );
        plane.close();
        assert_eq!(plane.listeners().closes.load(Ordering::Relaxed), 1);
        assert!(!plane.watched(), "the close stopped the listeners");
    }

    fn member(zid: u8) -> PeerFacts {
        PeerFacts {
            zid: crate::session_zid::SessionZid::from([zid; 16]),
            addr: core::net::SocketAddr::from(([239, 0, 0, 1], 7447)),
            whatami: crate::WhatAmI::Peer,
        }
    }

    /// A member's row keeps its facts from its arrival until its departure is told, and is free
    /// after: the arrival untold announces no member, the arrival told announces it standing, the
    /// departure untold still announces it, and a departure told lets the row go. A row that keeps
    /// no member is told no departure, and a member goes once. Turned red by a row let go of before
    /// its departure is told, or one kept after it (`MemberChanges::take_first`), or a second
    /// departure held (`MemberChanges::went`).
    #[test]
    fn a_members_row_keeps_its_facts_until_its_departure_is_told() {
        let plane = plane::<StdLocks>();
        let row = MemberChanges::EMPTY;
        row.went(&*plane, seat(0));
        assert!(
            !row.holds() && !row.holds_untold(),
            "no member, no departure"
        );
        assert_eq!(plane.next_seat(), None, "and no seat held for it");
        row.came(member(1), &*plane, seat(0));
        assert!(row.holds() && row.holds_untold());
        assert_eq!(row.announced(), None, "an arrival untold announces nothing");
        assert_eq!(
            row.take_first(),
            Some((UntoldChange::Came(None), member(1)))
        );
        assert_eq!(row.announced(), Some(member(1)));
        row.went(&*plane, seat(0));
        row.went(&*plane, seat(0));
        assert!(row.holds(), "a departure untold keeps the row");
        let seats = core::iter::from_fn(|| plane.next_seat()).count();
        assert_eq!(
            seats, 2,
            "a seat for the arrival and one for the one departure"
        );
        assert_eq!(row.announced(), Some(member(1)));
        assert_eq!(row.take_first(), Some((UntoldChange::Went(()), member(1))));
        assert!(!row.holds() && row.take_first().is_none() && row.announced().is_none());
    }

    /// A member that came and went before either was told is told both, in the order they came,
    /// the arrival of the member its departure is of, and its row is let go of after the second.
    /// Turned red by a row let go of once its arrival is told (`MemberChanges::take_first`).
    #[test]
    fn a_member_that_came_and_went_untold_is_told_both_in_order() {
        let plane = plane::<StdLocks>();
        let row = MemberChanges::EMPTY;
        row.came(member(2), &*plane, seat(0));
        row.went(&*plane, seat(0));
        assert_eq!(
            row.take_first(),
            Some((UntoldChange::Came(Some(())), member(2))),
            "the arrival is first"
        );
        assert!(
            row.holds() && row.holds_untold(),
            "the departure is still untold"
        );
        assert_eq!(row.take_first(), Some((UntoldChange::Went(()), member(2))));
        assert!(!row.holds() && !row.holds_untold());
    }

    fn row(zid: u8) -> FaceLinkRow {
        FaceLinkRow {
            cause: crate::link::LinkCause::UNSTATED,
            zid: [zid; 16],
            whatami: 0,
            is_qos: false,
            is_multicast: false,
            is_shm: false,
            link: 0,
            links: 1,
            ends: RowEnds::Lent {
                kind: crate::link::LinkKind::Tcp,
                src: LentEnd::Ip(core::net::SocketAddr::from(([127, 0, 0, 1], 1))),
                dst: LentEnd::Ip(core::net::SocketAddr::from(([127, 0, 0, 1], 2))),
            },
            kind: None,
            mtu: 0,
            group: None,
            closed_whole: false,
            said: crate::face::SaidAt::NONE,
        }
    }

    /// The row of `zid` told as the first change.
    fn numbered(zid: u8) -> NumberedRow {
        NumberedRow::new(0, row(zid), LinkTexts::none())
    }

    /// A watcher in a box of its own, told through `tell`.
    fn shared_sink(
        tell: impl Fn(FaceEventKind, &NumberedRow) + Send + Sync + 'static,
    ) -> FaceRowSink {
        FaceRowSink::of_arc(Arc::new(tell))
    }

    /// A sink that counts the rows it is told.
    fn counting(told: &Arc<AtomicUsize>) -> FaceRowSink {
        let count = Arc::clone(told);
        shared_sink(move |_, _| {
            count.fetch_add(1, Ordering::Relaxed);
        })
    }

    /// The places a test holds, each a face's of the zid it is named by, each the cell of its
    /// index: the owner's take, which takes the first change of the cell at the front of the
    /// plane's queue, as an engine's hand-out does.
    fn take_next<K: LockFamily>(
        plane: &FacePlane<K>,
        places: &mut [(u8, Untold<u8>)],
    ) -> Option<(FaceEventKind, u8)> {
        let at = usize::try_from(plane.next_seat()?.number()).ok()?;
        let (zid, place) = places.get_mut(at)?;
        Some(match place.take_first()? {
            UntoldChange::Came(of) => (FaceEventKind::Up, of.unwrap_or(*zid)),
            UntoldChange::Went(of) => (FaceEventKind::Down, of),
        })
    }

    /// A place holds its arrival and its departure untold, and tells them in the order they were
    /// held, the arrival of the face its departure is of; once told, the place holds nothing and
    /// takes the next face's arrival. Turned red by a place that tells its changes out of their
    /// order, or an arrival of another face than the one that went.
    #[test]
    fn a_place_tells_its_arrival_and_departure_in_order_and_of_the_face_they_were() {
        let plane = plane::<StdLocks>();
        let mut place = Untold::<u8>::new();
        assert!(place.is_empty());
        plane.came(&mut place, seat(0));
        plane.went(&mut place, 1_u8, seat(0));
        assert!(place.owes_departure());
        assert_eq!(place.take_first(), Some(UntoldChange::Came(Some(1))));
        assert_eq!(place.take_first(), Some(UntoldChange::Went(1)));
        assert!(place.take_first().is_none() && place.is_empty());

        plane.came(&mut place, seat(0));
        assert!(!place.is_empty(), "the next face's arrival is held");
        assert_eq!(
            place.take_first(),
            Some(UntoldChange::Came(None)),
            "the face that holds the place now came"
        );
    }

    /// A place never holds a third change: an arrival beside a departure untold is a fault of the
    /// owner of the places, which gives the place to no face and dials none again until that
    /// departure is told. Turned red by a place that takes the arrival (and so merges or loses a
    /// change).
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "not beside its departure")]
    fn an_arrival_beside_a_departure_untold_is_a_fault() {
        let plane = plane::<StdLocks>();
        let mut place = Untold::<u8>::new();
        plane.came(&mut place, seat(0));
        plane.went(&mut place, 1_u8, seat(0));
        plane.came(&mut place, seat(0));
    }

    /// A place holds one departure untold: a second is a fault of the owner of the places, as a
    /// third change is. Turned red by a place that takes the second departure.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "one departure untold")]
    fn a_second_departure_untold_is_a_fault() {
        let plane = plane::<StdLocks>();
        let mut place = Untold::<u8>::new();
        plane.went(&mut place, 1_u8, seat(0));
        plane.went(&mut place, 2_u8, seat(0));
    }

    /// Every change several places hold is taken out once, in the order the places' changes were
    /// held, whichever place holds each: a place's departure held after another place's change is
    /// told after it. Turned red by a take that tells a place's changes together (its departure
    /// passing a change of another place held before it), or by a change told twice or not at all.
    #[test]
    fn every_change_is_told_once_in_the_order_it_was_held() {
        let plane = plane::<StdLocks>();
        let mut places = [
            (1_u8, Untold::new()),
            (2_u8, Untold::new()),
            (3_u8, Untold::new()),
        ];
        plane.came(&mut places[1].1, seat(1));
        plane.came(&mut places[0].1, seat(0));
        plane.went(&mut places[1].1, 2, seat(1));
        plane.went(&mut places[0].1, 1, seat(0));
        plane.went(&mut places[2].1, 3, seat(2));
        let told: Vec<_> = core::iter::from_fn(|| take_next(&plane, &mut places)).collect();
        assert_eq!(
            told,
            [
                (FaceEventKind::Up, 2),
                (FaceEventKind::Up, 1),
                (FaceEventKind::Down, 2),
                (FaceEventKind::Down, 1),
                (FaceEventKind::Down, 3),
            ]
        );
        assert!(places.iter().all(|(_, place)| place.is_empty()));
    }

    /// A queue of two seats a cell holds every change its cells can hold at once, filled to its
    /// last seat, and tells them in the order held. CONTROL: the queue is lent no seat past two a
    /// cell. Turned red by a queue that takes a seat of a cell for more than one of its changes
    /// (the fill comes short) or that loses its order as its seats wrap.
    #[test]
    fn a_queue_of_two_seats_a_cell_holds_each_cells_arrival_and_departure() {
        let mut cells = [MaybeUninit::<Seat>::uninit(); SEATS_PER_CELL * 3];
        assert_eq!(SEATS_PER_CELL, 2, "CONTROL: two seats for each cell");
        let plane = plane_in(&mut cells);
        let mut places = [
            (1_u8, Untold::new()),
            (2_u8, Untold::new()),
            (3_u8, Untold::new()),
        ];
        for at in [2, 0, 1] {
            plane.came(&mut places[at].1, seat(at));
        }
        for at in [0, 2, 1] {
            let zid = places[at].0;
            plane.went(&mut places[at].1, zid, seat(at));
        }
        let told: Vec<_> = core::iter::from_fn(|| take_next(&plane, &mut places)).collect();
        assert_eq!(
            told,
            [
                (FaceEventKind::Up, 3),
                (FaceEventKind::Up, 1),
                (FaceEventKind::Up, 2),
                (FaceEventKind::Down, 1),
                (FaceEventKind::Down, 3),
                (FaceEventKind::Down, 2),
            ]
        );
        // The seats wrap: each cell's next face is held again in the seats just let go of.
        plane.came(&mut places[1].1, seat(1));
        plane.came(&mut places[0].1, seat(0));
        assert_eq!(
            core::iter::from_fn(|| take_next(&plane, &mut places)).collect::<Vec<_>>(),
            [(FaceEventKind::Up, 2), (FaceEventKind::Up, 1)]
        );
        drop(plane);
    }

    /// A change past two seats a cell finds the queue full, which the bound makes a fault of the
    /// owner of the places and not a case to answer: one cell lent two seats takes a change of a
    /// second cell beside its own two. Turned red by a queue that takes a change past its seats.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "the queue is never full")]
    fn a_change_past_two_seats_a_cell_is_a_fault() {
        let mut cells = [MaybeUninit::<Seat>::uninit(); SEATS_PER_CELL];
        // SAFETY: the cells outlive the queue, which alone reaches them. The queue is driven
        // with no plane's lock held, so its fault unwinds through no lock.
        let mut queue = Order::new(unsafe { SeatCells::lent(NonNull::from(&mut cells[..])) });
        queue.push(seat(0));
        queue.push(seat(0));
        queue.push(seat(1));
    }

    /// The queue grows by two seats for each cell its owner adds, the seats it holds moved into
    /// the cells of the heap in their order, though they wrapped in the lent ones; the heap's cells
    /// go with the plane. Turned red by a growth that moves the seats from the front of the lent
    /// cells rather than from the queue's front (the order comes back rotated), or that leaves the
    /// queue as long as it was (the change after it is a fault).
    #[test]
    fn a_queue_grown_for_more_cells_keeps_its_order() {
        let mut cells = [MaybeUninit::<Seat>::uninit(); SEATS_PER_CELL];
        let plane = plane_in(&mut cells);
        let mut places = [
            (1_u8, Untold::new()),
            (2_u8, Untold::new()),
            (3_u8, Untold::new()),
            (4_u8, Untold::new()),
        ];
        plane.came(&mut places[0].1, seat(0));
        plane.came(&mut places[1].1, seat(1));
        assert_eq!(take_next(&plane, &mut places), Some((FaceEventKind::Up, 1)));
        plane.came(&mut places[2].1, seat(2));
        assert!(plane.room_for(1), "the heap has room for one cell more");
        plane.came(&mut places[3].1, seat(3));
        let told: Vec<_> = core::iter::from_fn(|| take_next(&plane, &mut places)).collect();
        assert_eq!(
            told,
            [
                (FaceEventKind::Up, 2),
                (FaceEventKind::Up, 3),
                (FaceEventKind::Up, 4),
            ]
        );
        drop(plane);
    }

    /// The order is its pointer, the ring's three counts, the word of its marks and its count of
    /// the changes taken, and no word of padding: four words of 64 bits at most on a target of
    /// either width, as the order of the stamps took. Turned red by a mark given a byte of its own
    /// beside the counts, a ring kept in a type of its own (each pads to a word more), or a count
    /// beside them that nothing reads.
    #[test]
    fn an_order_takes_its_counts_and_no_padding() {
        assert!(
            core::mem::size_of::<Order>() <= 4 * core::mem::size_of::<u64>(),
            "the order is {} bytes",
            core::mem::size_of::<Order>()
        );
    }

    /// The marks and the count of histories share a word apart: a mark set or taken off leaves
    /// the count, and a count at its most or at zero stays there and leaves the marks. Turned red
    /// by a count that carries into a mark or borrows from one.
    #[test]
    fn the_marks_and_the_count_of_histories_keep_apart() {
        let mut marks = Marks(0);
        marks.set(Marks::OWED, true);
        marks.set(Marks::OF_HEAP, true);
        marks.end_history();
        assert_eq!(marks.histories(), 0, "a count at zero stays there");
        assert!(marks.has(Marks::OWED) && marks.has(Marks::OF_HEAP));
        assert!(!marks.has(Marks::TELLING));
        marks.begin_history();
        marks.begin_history();
        marks.set(Marks::TELLING, true);
        marks.set(Marks::OWED, false);
        assert_eq!(marks.histories(), 2, "the marks leave the count");
        assert!(!marks.has(Marks::OWED) && marks.has(Marks::TELLING));
        let mut most = Marks(Marks::HISTORIES | Marks::TELLING);
        most.begin_history();
        assert_eq!(
            most.histories(),
            Marks::HISTORIES,
            "a count at its most stays there"
        );
        assert!(most.has(Marks::TELLING) && !most.has(Marks::OF_HEAP));
        most.end_history();
        assert_eq!(most.histories(), Marks::HISTORIES - 1);
    }

    /// The changes a test's places hold, taken out as an engine's hand-out takes them: the plane
    /// settled when none is left.
    type HeldPlaces = Arc<Mutex<[(u8, Untold<u8>); 2]>>;

    fn take_from<'a>(
        plane: &'a FacePlane<StdLocks>,
        places: &'a HeldPlaces,
    ) -> impl FnMut() -> Option<(FaceEventKind, NumberedRow)> + 'a {
        move || {
            plane.take_next(|| {
                take_next(plane, &mut *places.lock().unwrap())
                    .map(|(kind, zid)| (kind, NumberedRow::new(0, row(zid), LinkTexts::none())))
            })
        }
    }

    /// A hand-out up to a bar tells the changes numbered below it and leaves the later ones owed,
    /// which their own bar tells. Turned red by a hand-out that takes every change held
    /// (`FacePlane::hand_out_before` reading no bar: both are told at the first).
    #[test]
    fn a_hand_out_before_a_bar_leaves_the_changes_past_it_owed() {
        let plane = Arc::<FacePlane<StdLocks>>::from(plane::<StdLocks>());
        let places: HeldPlaces = Arc::new(Mutex::new([(1, Untold::new()), (2, Untold::new())]));
        let told = Arc::new(AtomicUsize::new(0));
        plane.watch(counting(&told)).unwrap();
        plane.came(&mut places.lock().unwrap()[0].1, seat(0));
        let first = plane.next_held();
        plane.came(&mut places.lock().unwrap()[1].1, seat(1));
        assert!(plane.hand_out_before(first, take_from(&plane, &places)));
        assert_eq!(told.load(Ordering::Relaxed), 1);
        assert!(plane.owed(), "the second is owed still");
        assert!(!plane.hand_out_before(first, take_from(&plane, &places)));
        let second = plane.next_held();
        assert!(plane.hand_out_before(second, take_from(&plane, &places)));
        assert_eq!(told.load(Ordering::Relaxed), 2);
    }

    /// A place reads as the changes taken out of it announced it, from what it holds untold
    /// alone. Turned red by a place read as its face stands (an arrival untold read as standing,
    /// which a history then tells and the hand-out tells again) or as gone while its departure is
    /// untold (a departure then told of a face the history never showed).
    #[test]
    fn a_place_reads_as_the_changes_taken_out_of_it_announced_it() {
        let plane = plane::<StdLocks>();
        let mut place = Untold::<u8>::new();
        assert_eq!(place.announced(), Announced::AsItStands);
        plane.came(&mut place, seat(0));
        assert_eq!(
            place.announced(),
            Announced::Absent,
            "an arrival untold was not announced"
        );
        plane.went(&mut place, 1, seat(0));
        assert_eq!(
            place.announced(),
            Announced::Absent,
            "nor a face that came and went untold"
        );
        assert!(place.take_first().is_some());
        assert_eq!(
            place.announced(),
            Announced::As(&1),
            "its arrival taken out, its departure untold"
        );
        assert!(place.take_first().is_some());
        assert_eq!(place.announced(), Announced::AsItStands);
    }

    /// A history begun holds the hand-out until it ends and starts after the changes taken out
    /// by then; a change held meanwhile stays owed and is told once the history ended. Turned
    /// red by a take that does not wait for the history (the second change told while it is
    /// read, so a history reading the places would see it taken), or by a count of the changes
    /// taken that does not move with a take.
    #[test]
    fn a_history_holds_the_hand_out_and_starts_after_what_was_taken() {
        let plane = Arc::<FacePlane<StdLocks>>::from(plane::<StdLocks>());
        let places: HeldPlaces = Arc::new(Mutex::new([(1, Untold::new()), (2, Untold::new())]));
        let told = Arc::new(AtomicUsize::new(0));
        plane.watch(counting(&told)).unwrap();
        plane.came(&mut places.lock().unwrap()[0].1, seat(0));
        assert!(plane.hand_out(take_from(&plane, &places)));
        assert_eq!(plane.begin_history(), 1, "after the one change taken");
        assert_eq!(plane.next_held(), 1, "nothing is held untold");
        plane.came(&mut places.lock().unwrap()[1].1, seat(1));
        assert_eq!(plane.next_held(), 2, "past the change held");
        assert!(
            !plane.hand_out(take_from(&plane, &places)),
            "nothing is handed out while a history is read"
        );
        assert!(plane.owed(), "the change stays owed");
        assert_eq!(
            places.lock().unwrap()[1].1.announced(),
            Announced::Absent,
            "and is not announced"
        );
        plane.end_history();
        assert!(plane.hand_out(take_from(&plane, &places)));
        assert_eq!(told.load(Ordering::Relaxed), 2);
        assert_eq!(plane.begin_history(), 2);
        plane.end_history();
    }

    /// A change is told by its place in the order the changes were held, one before it that no row
    /// tells counted: the number read before it was held ([`FacePlane::next_held`]) is its own.
    /// Turned red by a count of the changes told alone, by which a watcher owed the changes from a
    /// number on misses as many as were passed over.
    #[test]
    fn a_change_passed_over_counts_in_the_numbers_of_those_after_it() {
        let plane = plane::<StdLocks>();
        let mut places = [(1_u8, Untold::new()), (2_u8, Untold::new())];
        plane.came(&mut places[0].1, seat(0));
        places[0].1 = Untold::new();
        let next = plane.next_held();
        plane.came(&mut places[1].1, seat(1));
        let (kind, told) = plane
            .take_next(|| {
                assert!(take_next(&plane, &mut places).is_none(), "passed over");
                take_next(&plane, &mut places)
                    .map(|(kind, zid)| (kind, NumberedRow::new(0, row(zid), LinkTexts::none())))
            })
            .expect("the change after it");
        assert_eq!((kind, told.at), (FaceEventKind::Up, next));
    }

    /// A hand-out asked while one is under way (another thread's delivery, here a watcher's own
    /// call) tells nothing, and the one under way tells the change held meanwhile after the one it
    /// was telling, so the watchers hear every change once, in the order taken, each by its
    /// number. Turned red by a hand-out that does not claim the plane (the inner call tells the
    /// second change inside the first's call), by one that lets go without looking again (the
    /// second change is left owed), or by a row told with another number than its change's.
    #[test]
    fn one_hand_out_tells_at_a_time_and_tells_what_was_held_meanwhile() {
        let plane = Arc::<FacePlane<StdLocks>>::from(plane::<StdLocks>());
        let places: HeldPlaces = Arc::new(Mutex::new([(1, Untold::new()), (2, Untold::new())]));
        let told = Arc::new(Mutex::new(Vec::new()));
        let beside = Arc::new(Mutex::new(None));
        let (by, at, into, inner) = (
            Arc::clone(&plane),
            Arc::clone(&places),
            Arc::clone(&told),
            Arc::clone(&beside),
        );
        plane
            .watch(shared_sink(move |kind, told| {
                into.lock().unwrap().push((kind, told.row.zid[0], told.at));
                if told.row.zid[0] == 1 {
                    by.came(&mut at.lock().unwrap()[1].1, seat(1));
                    *inner.lock().unwrap() = Some(by.hand_out(take_from(&by, &at)));
                }
            }))
            .unwrap();
        plane.came(&mut places.lock().unwrap()[0].1, seat(0));
        assert!(plane.hand_out(take_from(&plane, &places)));
        assert_eq!(
            *beside.lock().unwrap(),
            Some(false),
            "a hand-out beside the one under way tells nothing"
        );
        assert_eq!(
            *told.lock().unwrap(),
            [(FaceEventKind::Up, 1, 0), (FaceEventKind::Up, 2, 1)],
            "each change told by its number"
        );
        assert!(!plane.owed(), "nothing is left owed");
        assert!(!plane.hand_out(take_from(&plane, &places)));
    }

    /// A claim refused while another hand-out tells leaves that hand-out its holder's: a second
    /// call beside it is refused too, and the holder tells the change held meanwhile after its
    /// own. The CONTROL is the first call beside it, refused as ever. Turned red by a refused claim
    /// that lets go of the holder's hand-out (the second call then tells inside the first's
    /// change, out of the order taken).
    #[test]
    fn a_refused_claim_leaves_the_hand_out_with_its_holder() {
        let plane = Arc::<FacePlane<StdLocks>>::from(plane::<StdLocks>());
        let places: HeldPlaces = Arc::new(Mutex::new([(1, Untold::new()), (2, Untold::new())]));
        let told = Arc::new(Mutex::new(Vec::new()));
        let beside = Arc::new(Mutex::new(Vec::new()));
        let (by, at, into, inner) = (
            Arc::clone(&plane),
            Arc::clone(&places),
            Arc::clone(&told),
            Arc::clone(&beside),
        );
        plane
            .watch(shared_sink(move |_, told| {
                into.lock().unwrap().push(told.row.zid[0]);
                if told.row.zid[0] == 1 {
                    by.came(&mut at.lock().unwrap()[1].1, seat(1));
                    for _ in 0..2 {
                        let handed = by.hand_out(take_from(&by, &at));
                        inner.lock().unwrap().push(handed);
                    }
                }
            }))
            .unwrap();
        plane.came(&mut places.lock().unwrap()[0].1, seat(0));
        assert!(plane.hand_out(take_from(&plane, &places)));
        assert!(
            !beside.lock().unwrap()[0],
            "CONTROL: the first call beside the hand-out is refused"
        );
        assert_eq!(
            *beside.lock().unwrap(),
            [false, false],
            "and so is the second: the refusal left the claim with its holder"
        );
        assert_eq!(
            *told.lock().unwrap(),
            [1, 2],
            "each change after the one before"
        );
    }

    /// Watchers are numbered from 1, each stopped by its own id once; the plane is watched while
    /// one is left, and only that one is told.
    #[test]
    fn a_watcher_is_stopped_by_its_id_once() {
        let plane = plane::<StdLocks>();
        assert!(!plane.watched());
        let (first_told, second_told) = (Arc::default(), Arc::default());
        let first = plane.watch(counting(&first_told)).unwrap();
        let second = plane.watch(counting(&second_told)).unwrap();
        assert_eq!((first, second), (1, 2));
        assert!(plane.unwatch(first));
        assert!(!plane.unwatch(first), "a stopped watcher is stopped once");
        assert!(plane.watched());
        plane.tell(FaceEventKind::Up, &numbered(1));
        assert_eq!(
            (
                first_told.load(Ordering::Relaxed),
                second_told.load(Ordering::Relaxed)
            ),
            (0, 1),
            "only the watcher left is told"
        );
        assert!(plane.unwatch(second));
        assert!(!plane.watched());
    }

    /// The close stops every watcher and lets go of its sink with no lock of the plane held, so a
    /// face the close ends is told to none and a sink whose end reaches back into the plane finds
    /// it free. CONTROL: both watchers stood and held their sinks. Turned red by a close that
    /// leaves a watcher or a sink held, and, by a test that never ends, by one that lets a sink go
    /// under the plane's lock.
    #[test]
    fn the_close_stops_every_watcher_and_lets_go_of_their_sinks_with_no_lock_held() {
        /// What a sink's end reads of the plane: whether anything still watches it.
        struct ReachesBack {
            plane: *const FacePlane<StdLocks>,
            read: Arc<Mutex<Vec<bool>>>,
        }
        // SAFETY: the plane outlives every sink of this test, each let go of in its close, on the
        // test's own thread.
        unsafe impl Send for ReachesBack {}
        // SAFETY: as above; the pointer is only read.
        unsafe impl Sync for ReachesBack {}
        impl Drop for ReachesBack {
            fn drop(&mut self) {
                // SAFETY: the plane is alive while its close lets go of this sink.
                let watched = unsafe { &*self.plane }.watched();
                self.read.lock().unwrap().push(watched);
            }
        }

        let plane = plane::<StdLocks>();
        let told = Arc::default();
        let read = Arc::default();
        plane.watch(counting(&told)).unwrap();
        let back = ReachesBack {
            plane: &*plane,
            read: Arc::clone(&read),
        };
        plane
            .watch(shared_sink(move |_, _| {
                let _held = &back;
            }))
            .unwrap();
        assert!(plane.watched(), "CONTROL: watched");
        assert_eq!(
            Arc::strong_count(&told),
            2,
            "CONTROL: the counting sink holds the count"
        );
        plane.close();
        assert!(!plane.watched());
        assert_eq!(Arc::strong_count(&told), 1, "the close let go of the sinks");
        assert_eq!(
            *read.lock().unwrap(),
            [true],
            "the last watcher's end read the plane, the first still watching, with no lock held"
        );
        plane.tell(FaceEventKind::Up, &numbered(1));
        assert_eq!(told.load(Ordering::Relaxed), 0, "no watcher is told");
    }

    /// A stopped watcher's sink is let go of with no lock of the plane held, so a sink whose end
    /// reaches back into the plane finds it free, and finds the watcher already stopped. The lock
    /// is taken without waiting, so a sink let go of under it fails here rather than wait on
    /// itself. Turned red by a watcher taken out and dropped inside the lock ([`FacePlane::unwatch`]).
    #[test]
    fn a_stopped_watchers_sink_is_let_go_of_with_no_lock_held() {
        /// The host's mutex, which nothing here waits for: a lock taken twice is a fault.
        enum NeverWaited {}
        impl LockFamily for NeverWaited {
            type Lock<T> = Mutex<T>;

            unsafe fn init_at<T>(
                place: NonNull<Mutex<T>>,
                make: impl FnOnce(&mut core::mem::MaybeUninit<T>) -> &mut T,
            ) {
                // SAFETY: `place` is valid for writes of the lock (the caller's contract).
                unsafe {
                    place
                        .as_ptr()
                        .write(Mutex::new(crate::plane_lock::made_value(make)))
                }
            }

            fn with<T, R>(lock: &Mutex<T>, f: impl FnOnce(&mut T) -> R) -> R {
                f(&mut lock.try_lock().expect("no lock is taken inside itself"))
            }
        }

        /// Reads, as it ends, whether anything still watches the plane.
        struct ReachesBack {
            plane: std::sync::Weak<FacePlane<NeverWaited>>,
            read: Arc<Mutex<Vec<bool>>>,
        }
        impl Drop for ReachesBack {
            fn drop(&mut self) {
                let plane = self.plane.upgrade().expect("the plane outlives its sinks");
                self.read.lock().unwrap().push(plane.watched());
            }
        }

        let plane = Arc::<FacePlane<NeverWaited>>::from(plane::<NeverWaited>());
        let read = Arc::default();
        let back = ReachesBack {
            plane: Arc::downgrade(&plane),
            read: Arc::clone(&read),
        };
        let id = plane
            .watch(shared_sink(move |_, _| {
                let _held = &back;
            }))
            .unwrap();
        assert!(plane.watched(), "CONTROL: watched");
        assert!(plane.unwatch(id));
        assert_eq!(*read.lock().unwrap(), [false], "its end read the plane");
    }

    /// A plane dropped unclosed lets go of each sink it holds as it drops, by its close: the sinks
    /// are no field's own to drop. CONTROL: both sinks held the count while the plane stood.
    /// Turned red by a drop that leaves the sinks held (the plane's `Drop`).
    #[test]
    fn a_plane_dropped_unclosed_lets_go_of_its_sinks() {
        let plane = plane::<StdLocks>();
        let told = Arc::default();
        plane.watch(counting(&told)).unwrap();
        plane.watch(counting(&told)).unwrap();
        assert_eq!(
            Arc::strong_count(&told),
            3,
            "CONTROL: each sink holds the count"
        );
        drop(plane);
        assert_eq!(Arc::strong_count(&told), 1, "the drop let go of the sinks");
    }

    /// The host's mutex, counting each time a lock of the family is taken.
    enum CountedLocks {}

    static TAKEN: AtomicUsize = AtomicUsize::new(0);

    impl LockFamily for CountedLocks {
        type Lock<T> = Mutex<T>;

        unsafe fn init_at<T>(
            place: NonNull<Mutex<T>>,
            make: impl FnOnce(&mut core::mem::MaybeUninit<T>) -> &mut T,
        ) {
            // SAFETY: `place` is valid for writes of the lock (the caller's contract).
            unsafe {
                place
                    .as_ptr()
                    .write(Mutex::new(crate::plane_lock::made_value(make)))
            }
        }

        fn with<T, R>(lock: &Mutex<T>, f: impl FnOnce(&mut T) -> R) -> R {
            TAKEN.fetch_add(1, Ordering::Relaxed);
            f(&mut lock.lock().unwrap())
        }
    }

    /// Every delivery asks the plane whether a change is owed, and almost always finds none: that
    /// is answered with no lock taken, a change held is owed until the owner of the places finds
    /// none, and the plane owes nothing after. Turned red by a word that takes the order's lock,
    /// or by a change held that leaves the plane owing nothing.
    #[test]
    fn nothing_owed_is_answered_with_no_lock_taken() {
        let plane = plane::<CountedLocks>();
        let before = TAKEN.load(Ordering::Relaxed);
        assert!(!plane.owed());
        assert_eq!(
            TAKEN.load(Ordering::Relaxed),
            before,
            "no lock for no change"
        );
        let mut place = Untold::<u8>::new();
        plane.came(&mut place, seat(0));
        assert!(plane.owed(), "a change held is owed");
        assert!(place.take_first().is_some());
        assert!(plane.take_next(|| None).is_none());
        let after = TAKEN.load(Ordering::Relaxed);
        assert!(!plane.owed());
        assert_eq!(TAKEN.load(Ordering::Relaxed), after);
    }

    /// A watcher that stops the next one while it is told a change leaves the one after that told,
    /// and a watcher that comes while a change is handed out is not told that change. Turned red by
    /// a walk over the watchers by their place in the list, which skips the one that moved into the
    /// stopped watcher's place, or by one that reads the watchers anew past the change's last.
    #[test]
    fn a_watcher_stopped_or_added_during_a_hand_out_leaves_the_others_told_once() {
        let plane = Arc::<FacePlane<StdLocks>>::from(plane::<StdLocks>());
        let told = Arc::new(Mutex::new(Vec::new()));
        let second = Arc::new(AtomicU64::new(0));
        let (into, by, stop) = (Arc::clone(&told), Arc::clone(&plane), Arc::clone(&second));
        plane
            .watch(shared_sink(move |_, _| {
                into.lock().unwrap().push(1);
                by.unwatch(stop.load(Ordering::Relaxed));
                let into = Arc::clone(&into);
                assert!(by
                    .watch(shared_sink(move |_, _| into.lock().unwrap().push(4)))
                    .is_ok());
            }))
            .unwrap();
        let into = Arc::clone(&told);
        let id = plane
            .watch(shared_sink(move |_, _| into.lock().unwrap().push(2)))
            .unwrap();
        second.store(id, Ordering::Relaxed);
        let into = Arc::clone(&told);
        plane
            .watch(shared_sink(move |_, _| into.lock().unwrap().push(3)))
            .unwrap();
        plane.tell(FaceEventKind::Up, &numbered(1));
        assert_eq!(*told.lock().unwrap(), [1, 3]);
    }

    /// A watch past the plane's watchers is refused with its sink handed back and no id taken, so
    /// the watch after a stop is given the id one past the last one given. Turned red by a table
    /// that grows past its bound, or by a refused watch that took an id.
    #[test]
    fn a_watch_past_the_bound_is_refused_and_its_sink_handed_back() {
        let plane = plane::<StdLocks>();
        let told = Arc::default();
        for id in 1..=MAX_WATCHERS {
            assert_eq!(plane.watch(counting(&told)).ok(), Some(id as u64));
        }
        let Err(CapacityFull(refused)) = plane.watch(counting(&told)) else {
            panic!("a watch past the bound is refused");
        };
        drop(refused);
        assert!(plane.unwatch(1));
        assert_eq!(
            plane.watch(counting(&told)).ok(),
            Some(MAX_WATCHERS as u64 + 1)
        );
        plane.tell(FaceEventKind::Up, &numbered(1));
        assert_eq!(told.load(Ordering::Relaxed), MAX_WATCHERS);
    }

    /// One block of an arena's memory, aligned as an arena's spans start.
    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    struct Block {
        _bytes: [u8; crate::bounded::ARENA_ALIGN],
    }

    /// A plane placed in an arena is built where it lies, and is watched and told there; an arena
    /// with no span left for it refuses it. Turned red by a placed plane whose order is read before
    /// it was written (a plane that owes a change as made).
    #[test]
    fn a_plane_placed_in_an_arena_is_watched_where_it_lies() {
        let blocks =
            core::mem::size_of::<FacePlane<StdLocks>>().div_ceil(crate::bounded::ARENA_ALIGN);
        let mut memory = alloc::vec![
            Block {
                _bytes: [0; crate::bounded::ARENA_ALIGN],
            };
            blocks
        ];
        let bytes = core::mem::size_of_val(memory.as_slice());
        // SAFETY: the blocks are aligned to `ARENA_ALIGN`, hold `bytes` bytes and outlive the
        // arena and the plane placed in it, which nothing else uses.
        let mut arena = unsafe {
            Arena::over(
                core::ptr::NonNull::new(memory.as_mut_ptr())
                    .unwrap()
                    .cast::<u8>(),
                bytes,
            )
        };
        let plane =
            FacePlane::<StdLocks>::place_in(&mut arena, &SessionLimits::BUILD, SeatCells::none())
                .unwrap();
        assert!(!plane.watched() && !plane.owed());
        let told = Arc::default();
        plane.watch(counting(&told)).unwrap();
        plane.tell(FaceEventKind::Up, &numbered(1));
        assert_eq!(told.load(Ordering::Relaxed), 1);
        assert!(FacePlane::<StdLocks>::place_in(
            &mut arena,
            &SessionLimits::BUILD,
            SeatCells::none()
        )
        .is_err());
        drop(plane);
        drop(memory);
    }

    /// A change held through `()` is never watched and holds nothing; through a plane it is held
    /// in its place and owed, whether the plane is held by itself or shared.
    #[test]
    fn a_report_reaches_a_plane_and_nothing_reaches_unit() {
        let watches = [
            <() as FaceReports>::WATCHES,
            <Arc<FacePlane<StdLocks>> as FaceReports>::WATCHES,
        ];
        assert_eq!(watches, [false, true]);
        assert!(!FaceReports::watched(&()));
        let mut place = Untold::<u8>::new();
        FaceReports::came(&(), &mut place, seat(0));
        assert!(place.is_empty(), "nothing is held for nobody");
        let plane = Arc::<FacePlane<StdLocks>>::from(plane::<StdLocks>());
        let told = Arc::new(AtomicUsize::new(0));
        plane.watch(counting(&told)).unwrap();
        assert!(FaceReports::watched(&plane));
        FaceReports::went(&plane, &mut place, 3, seat(0));
        assert!(plane.owed());
        assert_eq!(place.take_first(), Some(UntoldChange::Went(3)));
    }

    /// A watcher counted by its maker's functions is told through the copy the plane takes out of
    /// its lock, which is let go of after the row, and the plane's own count goes with the watch.
    /// Turned red by a copy that takes no count, or a sink dropped without letting its count go.
    #[test]
    fn a_counted_watcher_is_told_through_its_counts_and_let_go_with_the_watch() {
        /// A watcher with its own counts, and the rows it was told.
        struct Watcher {
            counts: AtomicUsize,
            told: AtomicUsize,
        }
        /// # Safety
        /// `raw` is a `Watcher` that outlives the call.
        unsafe fn tell(raw: *const core::ffi::c_void, _: FaceEventKind, _: &NumberedRow) {
            // SAFETY: the caller's.
            unsafe { &*raw.cast::<Watcher>() }
                .told
                .fetch_add(1, Ordering::Relaxed);
        }
        /// # Safety
        /// As `tell`.
        unsafe fn retain(raw: *const core::ffi::c_void) {
            // SAFETY: the caller's.
            unsafe { &*raw.cast::<Watcher>() }
                .counts
                .fetch_add(1, Ordering::Relaxed);
        }
        /// # Safety
        /// As `tell`.
        unsafe fn release(raw: *mut core::ffi::c_void) {
            // SAFETY: the caller's.
            unsafe { &*raw.cast::<Watcher>() }
                .counts
                .fetch_sub(1, Ordering::Relaxed);
        }
        let watcher = Watcher {
            counts: AtomicUsize::new(1),
            told: AtomicUsize::new(0),
        };
        // SAFETY: the watcher is atomics alone and outlives the plane, made after it and so
        // dropped before it; the sink is its one count.
        let sink = unsafe {
            FaceRowSink::counted(
                core::ptr::NonNull::from(&watcher).cast(),
                tell,
                retain,
                release,
            )
        };
        let plane = plane::<StdLocks>();
        let id = plane.watch(sink).unwrap();
        plane.tell(FaceEventKind::Up, &numbered(1));
        assert_eq!(watcher.told.load(Ordering::Relaxed), 1);
        assert_eq!(
            watcher.counts.load(Ordering::Relaxed),
            1,
            "the copy told the row was let go of"
        );
        assert!(plane.unwatch(id));
        assert_eq!(
            watcher.counts.load(Ordering::Relaxed),
            0,
            "the watch's count went with it"
        );
    }
}
