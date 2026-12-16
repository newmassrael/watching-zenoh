// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The faces of the session, as the program's watchers of them are told: each face that comes up
//! or goes is held untold in the place it holds ([`Untold`]), stamped with the session's order
//! of its faces' changes ([`FacePlane::came`], [`FacePlane::went`]), and handed out where the
//! session hands out its callbacks, with no lock held, so a watcher that reaches back into the
//! session (one that lists the transports) finds it free.
//!
//! A place holds at most its arrival and its departure untold. The owner of the places hands out
//! the change of the lowest stamp first, so the watchers are told the changes in the order the
//! face table made them. A place is not given to another face, nor dialled again, until its
//! departure is told, so an arrival is held only in a place that holds nothing untold and a third
//! change is never held: every change of every face is told, once and in order, and nothing is
//! lost past a bound or reconciled after.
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
//! [`FacePlane::place_in`]: crate::face_plane::FacePlane::place_in

use alloc::sync::Arc;
use core::cell::Cell;
use core::mem::ManuallyDrop;
use core::ptr::{addr_of_mut, NonNull};

use crate::bounded::{Arena, CapacityFull, LendRefused};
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
/// holds untold: at most its arrival and its departure, each stamped with the session's order of
/// its faces' changes. The departure holds what the place's face went as (`T`), which the place
/// no longer holds once another face takes it; an arrival is of the face the place holds, or, when
/// its departure is untold too, of the face that departure is of.
#[derive(Clone, Copy)]
pub struct Untold<T> {
    came: Option<u64>,
    went: Option<(u64, T)>,
}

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
            came: None,
            went: None,
        }
    }

    /// Whether the place holds nothing untold.
    pub fn is_empty(&self) -> bool {
        self.came.is_none() && self.went.is_none()
    }

    /// Whether the place holds a departure untold, which its owner keeps the place for.
    pub fn owes_departure(&self) -> bool {
        self.went.is_some()
    }

    /// The stamp of the first change the place holds untold: its arrival, held only in an empty
    /// place and so before the departure beside it, or its departure.
    pub fn first(&self) -> Option<u64> {
        self.came.or_else(|| self.went.as_ref().map(|(at, _)| *at))
    }

    /// Hold the arrival stamped `at`, in a place that holds nothing untold: the owner of the
    /// places gives a place to no face, and dials no face again, while its departure is untold.
    fn came(&mut self, at: u64) {
        debug_assert!(
            self.is_empty(),
            "an arrival is held only in a place that holds nothing untold, not beside its departure"
        );
        self.came = Some(at);
    }

    /// Hold the departure stamped `at` of the face that went as `of`, in a place that holds no
    /// departure untold: a face goes once before its place takes another.
    fn went(&mut self, at: u64, of: T) {
        debug_assert!(self.went.is_none(), "a place holds one departure untold");
        self.went = Some((at, of));
    }

    /// What the place was last announced as, read from what it holds untold and nothing else: a
    /// place whose departure is untold was announced standing as the face that departure is of
    /// (its arrival was taken, or it would be untold too); one whose arrival is untold was not
    /// announced standing; one that holds nothing was announced as it stands.
    pub fn announced(&self) -> Announced<'_, T> {
        match (&self.came, &self.went) {
            (Some(_), _) => Announced::Absent,
            (None, Some((_, of))) => Announced::As(of),
            (None, None) => Announced::AsItStands,
        }
    }

    /// The first change the place holds untold, taken out.
    pub fn take_first(&mut self) -> Option<UntoldChange<T>>
    where
        T: Clone,
    {
        if self.came.take().is_some() {
            return Some(UntoldChange::Came(
                self.went.as_ref().map(|(_, of)| of.clone()),
            ));
        }
        self.went.take().map(|(_, of)| UntoldChange::Went(of))
    }
}

impl<T> Default for Untold<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// The session's order of its faces' changes: the stamp the next change is given, and whether a
/// change may be held untold since the owner of the places last found none.
struct Order {
    next: u64,
    owed: bool,
    /// Whether a hand-out tells the watchers now: the one authority that takes the changes out
    /// ([`FacePlane::hand_out`]).
    telling: bool,
    /// How many faces that came were refused while the places that would have taken them held
    /// departures untold ([`FacePlane::refused_for_untold`]).
    refused_held: u64,
    /// How many changes were taken out to be told: those stamped below it, a prefix of the
    /// stamps, as the hand-out takes the lowest first.
    taken: u64,
    /// How many histories are being read ([`FacePlane::begin_history`]): while any is, nothing is
    /// taken out.
    histories: u32,
}

impl Order {
    /// The stamp of a change held now; a change is then owed to the watchers.
    fn stamp(&mut self) -> u64 {
        let at = self.next;
        self.next = self.next.wrapping_add(1);
        self.owed = true;
        at
    }
}

impl Pending for Order {
    fn is_pending(&self) -> bool {
        self.owed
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
    /// bounded as `limits` say.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The plane is not moved from `at` until it is dropped there.
    pub unsafe fn init_at(at: NonNull<Self>, limits: &SessionLimits) {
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
                order.write(Order {
                    next: 0,
                    owed: false,
                    telling: false,
                    refused_held: 0,
                    taken: 0,
                    histories: 0,
                })
            });
        }
    }

    /// A plane as [`Self::init_at`] makes it, built in the next span of `arena`, where it lies
    /// for as long as the owner handed back. Refused, as the arena refuses the span, past what is
    /// left.
    pub fn place_in(
        arena: &mut Arena,
        limits: &SessionLimits,
    ) -> Result<Placed<Self>, LendRefused> {
        // SAFETY: `place_with` hands a place aligned for a plane and valid for writes of one,
        // where it stays, and `init_at` leaves a whole plane there.
        unsafe {
            arena.place_with(|at: *mut Self| Self::init_at(NonNull::new_unchecked(at), limits))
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

    /// Stop watcher `id`: `true` when one was registered under it.
    pub fn unwatch(&self, id: u64) -> bool {
        K::with(&self.watchers, |watchers| {
            let before = watchers.sinks.len();
            watchers.sinks.retain(|(held, _)| *held != id);
            watchers.sinks.len() != before
        })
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

    /// Hold untold in `place` that its face came, stamped next in the session's order. Called
    /// under the lock the owner of the places changes them under, so the stamps are the order
    /// the face table made the changes in.
    pub fn came<T>(&self, place: &mut Untold<T>) {
        self.order.with(|order| place.came(order.stamp()));
    }

    /// Hold untold in `place` that its face went, as `of`, stamped next in the session's order;
    /// called as [`Self::came`] is.
    pub fn went<T>(&self, place: &mut Untold<T>, of: T) {
        self.order.with(|order| place.went(order.stamp(), of));
    }

    /// Whether a change may be held untold since the owner of the places last found none, read
    /// with no lock taken: what a pass that hands out nothing asks, and the only thing it asks.
    pub fn owed(&self) -> bool {
        self.order.is_pending()
    }

    /// A face that came was refused for want of a place, and without the places held for
    /// departures untold there was one: counted apart from a refusal of a table its standing
    /// faces fill, so what a slow watcher costs reads here. A place whose departure is untold is
    /// given to no face, and no place is kept in reserve for one beside the bound.
    pub fn refused_for_untold(&self) {
        self.order
            .with(|order| order.refused_held = order.refused_held.saturating_add(1));
    }

    /// How many faces were refused for the places departures untold held
    /// ([`Self::refused_for_untold`]).
    pub fn refusals_held(&self) -> u64 {
        self.order.with(|order| order.refused_held)
    }

    /// Take out, under the owner's lock, the next change the owner's `take` finds (the change of
    /// the lowest stamp the places hold, its row numbered by its stamp and handed with the texts it
    /// names), for the hand-out to tell after the lock.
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
        let change = take();
        self.order.with(|order| match &change {
            Some((_, told)) => order.taken = told.at.wrapping_add(1),
            None => order.owed = false,
        });
        change
    }

    /// Whether a history is being read, which the hand-out waits for.
    fn paused(&self) -> bool {
        self.order.with(|order| order.histories > 0)
    }

    /// Begin a history of the faces, under the owner's lock, in the span that registers the
    /// listener it is read for: the changes stamped below the answer were taken out, so the
    /// history is the state they announced ([`Untold::announced`]), and the listener is to be told
    /// each change stamped at or past it. Until [`Self::end_history`] the hand-out takes nothing, so
    /// that state holds while the history is read with no lock held; the faces go on changing,
    /// and their changes are held in their places meanwhile.
    pub fn begin_history(&self) -> u64 {
        self.order.with(|order| {
            order.histories = order.histories.saturating_add(1);
            order.taken
        })
    }

    /// End a history begun with [`Self::begin_history`]; the caller hands out what is owed after,
    /// as a step does.
    pub fn end_history(&self) {
        self.order
            .with(|order| order.histories = order.histories.saturating_sub(1));
    }

    /// Hand out the changes the owner of the places takes out with `take` (through
    /// [`Self::take_next`], under the owner's lock), telling each to the watchers in the order
    /// taken: whether any was told. The plane's hand-out is one at a time, so the watchers hear
    /// the changes in the order they were stamped whichever thread delivers: a call that finds a
    /// hand-out under way tells nothing and leaves what is owed to it, and the hand-out under way
    /// looks again once it lets go, so a change held while it told is not left owed with no
    /// hand-out to tell it. While a history is read it hands nothing out and leaves what is owed
    /// to the history's end.
    pub fn hand_out(&self, mut take: impl FnMut() -> Option<(FaceEventKind, NumberedRow)>) -> bool {
        let mut handed = false;
        while self.owed() && !self.paused() {
            let Some(_telling) = Telling::claim(self) else {
                return handed;
            };
            while let Some((kind, told)) = take() {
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
        let claimed = plane
            .order
            .with(|order| !core::mem::replace(&mut order.telling, true));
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
        self.0.order.with(|order| order.telling = false);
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

    /// Hold untold in `place` that its face came.
    fn came<T>(&self, place: &mut Untold<T>);

    /// Hold untold in `place` that its face went, as `of`.
    fn went<T>(&self, place: &mut Untold<T>, of: T);

    /// Count a face refused for the places departures untold held
    /// ([`FacePlane::refused_for_untold`]).
    fn refused_for_untold(&self);
}

impl FaceReports for () {
    const WATCHES: bool = false;

    #[inline]
    fn watched(&self) -> bool {
        false
    }

    #[inline]
    fn came<T>(&self, _place: &mut Untold<T>) {}

    #[inline]
    fn went<T>(&self, _place: &mut Untold<T>, _of: T) {}

    #[inline]
    fn refused_for_untold(&self) {}
}

impl<K: LockFamily, L: FaceListeners> FaceReports for FacePlane<K, L> {
    const WATCHES: bool = true;

    fn watched(&self) -> bool {
        FacePlane::watched(self)
    }

    fn came<T>(&self, place: &mut Untold<T>) {
        FacePlane::came(self, place);
    }

    fn went<T>(&self, place: &mut Untold<T>, of: T) {
        FacePlane::went(self, place, of);
    }

    fn refused_for_untold(&self) {
        FacePlane::refused_for_untold(self);
    }
}

impl<T: FaceReports> FaceReports for Arc<T> {
    const WATCHES: bool = T::WATCHES;

    fn watched(&self) -> bool {
        T::watched(self)
    }

    fn came<U>(&self, place: &mut Untold<U>) {
        T::came(self, place);
    }

    fn went<U>(&self, place: &mut Untold<U>, of: U) {
        T::went(self, place, of);
    }

    fn refused_for_untold(&self) {
        T::refused_for_untold(self);
    }
}

/// The owner of a plane placed in a session's arena, which the session's state holds.
impl<T: FaceReports> FaceReports for crate::placed::Placed<T> {
    const WATCHES: bool = T::WATCHES;

    fn watched(&self) -> bool {
        T::watched(self)
    }

    fn came<U>(&self, place: &mut Untold<U>) {
        T::came(self, place);
    }

    fn went<U>(&self, place: &mut Untold<U>, of: U) {
        T::went(self, place, of);
    }

    fn refused_for_untold(&self) {
        T::refused_for_untold(self);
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
    /// The member that came, `facts`, its arrival held untold, stamped by `reports`. The row
    /// was given to it free: a row that keeps a member is given to none.
    pub fn came(&self, facts: PeerFacts, reports: &impl FaceReports) {
        self.facts.set(Some(facts));
        let mut untold = Untold::new();
        reports.came(&mut untold);
        self.untold.set(untold);
    }

    /// The member the row keeps went, its departure held untold, stamped by `reports`; a row that
    /// keeps none, or one whose departure is untold already, is left as it is, so a member goes
    /// once.
    pub fn went(&self, reports: &impl FaceReports) {
        let mut untold = self.untold.get();
        if self.facts.get().is_none() || untold.owes_departure() {
            return;
        }
        reports.went(&mut untold, ());
        self.untold.set(untold);
    }

    /// The stamp of the first change the row holds untold.
    pub fn first(&self) -> Option<u64> {
        self.untold.get().first()
    }

    /// Take the first change the row holds untold, with the facts of its member: a member that
    /// went lets the row go once nothing of it is untold.
    pub fn take_first(&self) -> Option<(UntoldChange<()>, PeerFacts)> {
        let facts = self.facts.get()?;
        let mut untold = self.untold.get();
        let change = untold.take_first()?;
        self.untold.set(untold);
        if matches!(change, UntoldChange::Went(())) {
            self.facts.set(None);
        }
        Some((change, facts))
    }

    /// The member as the changes taken out of the row announced it ([`Untold::announced`]): one
    /// whose arrival is untold is none yet; one that went whose departure alone is untold still
    /// is.
    pub fn announced(&self) -> Option<PeerFacts> {
        match self.untold.get().announced() {
            Announced::Absent => None,
            _ => self.facts.get(),
        }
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

    /// [`plane`], holding the listeners `L`.
    fn plane_of<K: LockFamily, L: FaceListeners>() -> alloc::boxed::Box<FacePlane<K, L>> {
        // SAFETY: the box's place is valid for writes of the plane, which stays there.
        crate::plane_lock::boxed_at(|at| unsafe { FacePlane::init_at(at, &SessionLimits::BUILD) })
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
        row.went(&*plane);
        assert!(
            !row.holds() && row.first().is_none(),
            "no member, no departure"
        );
        row.came(member(1), &*plane);
        assert!(row.holds() && row.first().is_some());
        assert_eq!(row.announced(), None, "an arrival untold announces nothing");
        assert_eq!(
            row.take_first(),
            Some((UntoldChange::Came(None), member(1)))
        );
        assert_eq!(row.announced(), Some(member(1)));
        row.went(&*plane);
        row.went(&*plane);
        assert!(row.holds(), "a departure untold keeps the row");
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
        row.came(member(2), &*plane);
        let came = row.first();
        row.went(&*plane);
        assert_eq!(row.first(), came, "the arrival is first");
        assert_eq!(
            row.take_first(),
            Some((UntoldChange::Came(Some(())), member(2)))
        );
        assert!(row.holds());
        assert!(row
            .first()
            .is_some_and(|went| came.is_some_and(|came| came < went)));
        assert_eq!(row.take_first(), Some((UntoldChange::Went(()), member(2))));
        assert!(!row.holds());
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

    /// The places a test holds, each a face's of the zid it is named by: the owner's walk, which
    /// takes out the change of the lowest stamp, as an engine's hand-out does.
    fn take_next(places: &mut [(u8, Untold<u8>)]) -> Option<(FaceEventKind, u8)> {
        take_stamped(places).map(|(_, kind, zid)| (kind, zid))
    }

    /// [`take_next`]'s change with its stamp, as an engine hands it to the plane.
    fn take_stamped(places: &mut [(u8, Untold<u8>)]) -> Option<(u64, FaceEventKind, u8)> {
        let (zid, place) = places
            .iter_mut()
            .filter(|(_, place)| place.first().is_some())
            .min_by_key(|(_, place)| place.first())?;
        let at = place.first()?;
        Some(match place.take_first()? {
            UntoldChange::Came(of) => (at, FaceEventKind::Up, of.unwrap_or(*zid)),
            UntoldChange::Went(of) => (at, FaceEventKind::Down, of),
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
        assert!(place.is_empty() && place.first().is_none());
        plane.came(&mut place);
        plane.went(&mut place, 1_u8);
        assert!(place.owes_departure());
        assert_eq!(place.take_first(), Some(UntoldChange::Came(Some(1))));
        assert_eq!(place.take_first(), Some(UntoldChange::Went(1)));
        assert!(place.take_first().is_none() && place.is_empty());

        plane.came(&mut place);
        assert_eq!(place.first(), Some(2), "stamped after the first face's two");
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
        plane.came(&mut place);
        plane.went(&mut place, 1_u8);
        plane.came(&mut place);
    }

    /// A place holds one departure untold: a second is a fault of the owner of the places, as a
    /// third change is. Turned red by a place that takes the second departure.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "one departure untold")]
    fn a_second_departure_untold_is_a_fault() {
        let plane = plane::<StdLocks>();
        let mut place = Untold::<u8>::new();
        plane.went(&mut place, 1_u8);
        plane.went(&mut place, 2_u8);
    }

    /// Changes of several places are taken out in the order they were held, whichever place holds
    /// them, so the watchers are told them in the order the face table made them. Turned red by a
    /// plane that stamps each place apart (every place's first change `0`), which tells by place.
    #[test]
    fn the_changes_of_several_places_are_told_in_the_order_they_were_held() {
        let plane = plane::<StdLocks>();
        let mut places = [(1_u8, Untold::new()), (2_u8, Untold::new())];
        plane.came(&mut places[1].1);
        plane.came(&mut places[0].1);
        plane.went(&mut places[1].1, 2);
        plane.went(&mut places[0].1, 1);
        let mut told = Vec::new();
        while let Some(change) = take_next(&mut places) {
            told.push(change);
        }
        assert_eq!(
            told,
            [
                (FaceEventKind::Up, 2),
                (FaceEventKind::Up, 1),
                (FaceEventKind::Down, 2),
                (FaceEventKind::Down, 1),
            ]
        );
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
                take_stamped(&mut *places.lock().unwrap()).map(|(at, kind, zid)| {
                    (kind, NumberedRow::new(at, row(zid), LinkTexts::none()))
                })
            })
        }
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
        plane.came(&mut place);
        assert_eq!(
            place.announced(),
            Announced::Absent,
            "an arrival untold was not announced"
        );
        plane.went(&mut place, 1);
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
        plane.came(&mut places.lock().unwrap()[0].1);
        assert!(plane.hand_out(take_from(&plane, &places)));
        assert_eq!(plane.begin_history(), 1, "after the one change taken");
        plane.came(&mut places.lock().unwrap()[1].1);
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

    /// A hand-out asked while one is under way (another thread's delivery, here a watcher's own
    /// call) tells nothing, and the one under way tells the change held meanwhile after the one it
    /// was telling, so the watchers hear every change once, in the order stamped, each by its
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
                    by.came(&mut at.lock().unwrap()[1].1);
                    *inner.lock().unwrap() = Some(by.hand_out(take_from(&by, &at)));
                }
            }))
            .unwrap();
        plane.came(&mut places.lock().unwrap()[0].1);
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
    /// change, out of the order stamped).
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
                    by.came(&mut at.lock().unwrap()[1].1);
                    for _ in 0..2 {
                        let handed = by.hand_out(take_from(&by, &at));
                        inner.lock().unwrap().push(handed);
                    }
                }
            }))
            .unwrap();
        plane.came(&mut places.lock().unwrap()[0].1);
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

    /// A face refused for the places departures untold held is counted by the plane, from none.
    /// Turned red by a plane that counts no such refusal, or one made with a count.
    #[test]
    fn a_face_refused_for_untold_departures_is_counted() {
        let plane = plane::<StdLocks>();
        assert_eq!(plane.refusals_held(), 0, "a plane is made with none");
        plane.refused_for_untold();
        plane.refused_for_untold();
        assert_eq!(plane.refusals_held(), 2);
        assert!(!plane.owed(), "a refusal is no change of a face");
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
        plane.came(&mut place);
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
        let plane = FacePlane::<StdLocks>::place_in(&mut arena, &SessionLimits::BUILD).unwrap();
        assert!(!plane.watched() && !plane.owed());
        let told = Arc::default();
        plane.watch(counting(&told)).unwrap();
        plane.tell(FaceEventKind::Up, &numbered(1));
        assert_eq!(told.load(Ordering::Relaxed), 1);
        assert!(FacePlane::<StdLocks>::place_in(&mut arena, &SessionLimits::BUILD).is_err());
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
        FaceReports::came(&(), &mut place);
        assert!(place.is_empty(), "nothing is held for nobody");
        let plane = Arc::<FacePlane<StdLocks>>::from(plane::<StdLocks>());
        let told = Arc::new(AtomicUsize::new(0));
        plane.watch(counting(&told)).unwrap();
        assert!(FaceReports::watched(&plane));
        FaceReports::went(&plane, &mut place, 3);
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
