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
//! face table made them; a third change of one place before a hand-out finds its place holding an
//! arrival and a departure, and the arrival and departure of one face that no watcher was told
//! coalesce: the place is told its last state, and no watcher hears of the face that came and went
//! between two hand-outs. Nothing is lost past a bound and nothing is reconciled after: the state
//! a watcher is told is always the face table's.
//!
//! A change is held only while something watches: the face the open brought up is not announced
//! to a watcher that came after it, which reads the faces that stand for its history, as
//! zenoh-pico's listener does.
//!
//! The watchers lie in the plane, as many as the build holds ([`MAX_WATCHERS`]), so a plane
//! placed where the session opened ([`FacePlane::place_in`]) is watched and told its faces with
//! nothing allocated. A watch past the watchers' bound is refused.
//!
//! [`MAX_WATCHERS`]: crate::face_plane::MAX_WATCHERS
//! [`Untold`]: crate::face_plane::Untold
//! [`FacePlane::came`]: crate::face_plane::FacePlane::came
//! [`FacePlane::went`]: crate::face_plane::FacePlane::went
//! [`FacePlane::place_in`]: crate::face_plane::FacePlane::place_in

use alloc::sync::Arc;
use core::ptr::{addr_of_mut, NonNull};

use crate::bounded::{Arena, CapacityFull, LendRefused};
use crate::face::{FaceEventKind, FaceLinkRow, FaceRowSink};
use crate::placed::Placed;
use crate::plane_lock::{LockFamily, Pending, Queued};

/// The watchers a plane holds at once: one for each connectivity listener the session holds, of
/// transports and of links, which is the most a program that declares a watch for each of its
/// listeners asks for. A watch past them is refused.
pub const MAX_WATCHERS: usize =
    crate::caps::MAX_TRANSPORT_EVENTS_LISTENERS + crate::caps::MAX_LINK_EVENTS_LISTENERS;

/// The watchers, each under the id that stops it, in the order of their ids.
struct Watchers {
    /// The id the last watcher was given, `0` before the first.
    last: u64,
    sinks: heapless::Vec<(u64, FaceRowSink), MAX_WATCHERS>,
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

    /// The stamp of the first change the place holds untold.
    pub fn first(&self) -> Option<u64> {
        match (self.came, &self.went) {
            (Some(came), Some((went, _))) => Some(came.min(*went)),
            (Some(came), None) => Some(came),
            (None, Some((went, _))) => Some(*went),
            (None, None) => None,
        }
    }

    /// Hold the arrival stamped `at`: whether it coalesced an arrival and a departure of one face
    /// that were both untold. The same change again is held once.
    fn came(&mut self, at: u64) -> bool {
        match (self.came, &self.went) {
            (Some(came), Some((went, _))) if came < *went => {
                self.went = None;
                self.came = Some(at);
                true
            }
            (Some(_), _) => false,
            (None, _) => {
                self.came = Some(at);
                false
            }
        }
    }

    /// Hold the departure stamped `at` of the face that went as `of`: whether it coalesced an
    /// arrival and a departure of one face that were both untold. The same change again is held
    /// once.
    fn went(&mut self, at: u64, of: T) -> bool {
        match (self.came, &self.went) {
            (Some(came), Some((went, _))) if *went < came => {
                self.came = None;
                true
            }
            (_, Some(_)) => false,
            (_, None) => {
                self.went = Some((at, of));
                false
            }
        }
    }

    /// The first change the place holds untold, taken out.
    pub fn take_first(&mut self) -> Option<UntoldChange<T>>
    where
        T: Clone,
    {
        let came_first = match (self.came, &self.went) {
            (Some(came), Some((went, _))) => came < *went,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => return None,
        };
        if came_first {
            self.came = None;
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

/// The session's order of its faces' changes: the stamp the next change is given, whether a
/// change may be held untold since the owner of the places last found none, and how many
/// arrivals and departures of one face coalesced untold.
struct Order {
    next: u64,
    owed: bool,
    coalesced: usize,
    /// Whether a hand-out tells the watchers now: the one authority that takes the changes out
    /// ([`FacePlane::hand_out`]).
    telling: bool,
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

/// The watchers of the session's faces and the order their changes are held untold in, each
/// under a lock of the engine's ([`LockFamily`]).
pub struct FacePlane<K: LockFamily> {
    watchers: K::Lock<Watchers>,
    /// The order of the faces' changes, and whether one is owed, which every delivery reads with
    /// no lock taken: it looks for a change on each of its passes and almost never finds one.
    order: Queued<K, Order>,
}

impl<K: LockFamily> FacePlane<K> {
    /// A plane made in `at` with its locks, watched by none and owing nothing.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The plane is not moved from `at` until it is dropped there.
    pub unsafe fn init_at(at: NonNull<Self>) {
        let at = at.as_ptr();
        // SAFETY: `at` is valid for writes of a `Self` that stays there (the caller's contract),
        // so each field is too, and each is written once.
        unsafe {
            K::init_at(
                NonNull::new_unchecked(addr_of_mut!((*at).watchers)),
                |watchers| watchers.write(Self::no_watcher()),
            );
            Queued::init_at(NonNull::new_unchecked(addr_of_mut!((*at).order)), |order| {
                order.write(Order {
                    next: 0,
                    owed: false,
                    coalesced: 0,
                    telling: false,
                })
            });
        }
    }

    /// A plane as [`Self::init_at`] makes it, built in the next span of `arena`, where it lies
    /// for as long as the owner handed back. Refused, as the arena refuses the span, past what is
    /// left.
    pub fn place_in(arena: &mut Arena) -> Result<Placed<Self>, LendRefused> {
        // SAFETY: `place_with` hands a place aligned for a plane and valid for writes of one,
        // where it stays, and `init_at` leaves a whole plane there.
        unsafe { arena.place_with(|at: *mut Self| Self::init_at(NonNull::new_unchecked(at))) }
    }

    /// The watchers of a plane no one watches yet.
    fn no_watcher() -> Watchers {
        Watchers {
            last: 0,
            sinks: heapless::Vec::new(),
        }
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

    /// Whether anything watches, which is whether a face's change is worth holding.
    pub fn watched(&self) -> bool {
        K::with(&self.watchers, |watchers| !watchers.sinks.is_empty())
    }

    /// Hold untold in `place` that its face came, stamped next in the session's order. Called
    /// under the lock the owner of the places changes them under, so the stamps are the order
    /// the face table made the changes in.
    pub fn came<T>(&self, place: &mut Untold<T>) {
        self.order.with(|order| {
            let at = order.stamp();
            if place.came(at) {
                order.coalesced = order.coalesced.wrapping_add(1);
            }
        });
    }

    /// Hold untold in `place` that its face went, as `of`, stamped next in the session's order;
    /// called as [`Self::came`] is.
    pub fn went<T>(&self, place: &mut Untold<T>, of: T) {
        self.order.with(|order| {
            let at = order.stamp();
            if place.went(at, of) {
                order.coalesced = order.coalesced.wrapping_add(1);
            }
        });
    }

    /// Whether a change may be held untold since the owner of the places last found none, read
    /// with no lock taken: what a pass that hands out nothing asks, and the only thing it asks.
    pub fn owed(&self) -> bool {
        self.order.is_pending()
    }

    /// The owner of the places found none holding a change, under the lock it holds them by,
    /// which every change is held under: the plane owes nothing until the next change.
    pub fn settled(&self) {
        self.order.with(|order| order.owed = false);
    }

    /// How many times an arrival and a departure of one face, both untold, coalesced: a face that
    /// came and went between two hand-outs, told to no watcher. Zero while a hand-out follows
    /// every step that changes a face, one place changing at most twice in a step.
    pub fn coalesced(&self) -> usize {
        self.order.with(|order| order.coalesced)
    }

    /// Hand out the changes the owner of the places takes out with `take` (the change of the
    /// lowest stamp, under the owner's lock, and the plane settled when it finds none), telling
    /// each to the watchers in the order taken: whether any was told. The plane's hand-out is one
    /// at a time, so the watchers hear the changes in the order they were stamped whichever thread
    /// delivers: a call that finds a hand-out under way tells nothing and leaves what is owed to
    /// it, and the hand-out under way looks again once it lets go, so a change held while it told
    /// is not left owed with no hand-out to tell it.
    pub fn hand_out(&self, mut take: impl FnMut() -> Option<(FaceEventKind, FaceLinkRow)>) -> bool {
        let mut handed = false;
        while self.owed() {
            let Some(_telling) = Telling::claim(self) else {
                return handed;
            };
            while let Some((kind, row)) = take() {
                self.tell(kind, &row);
                handed = true;
            }
        }
        handed
    }

    /// Tell each watcher that stood when the change was taken out, in the order they came, that
    /// the face of `row` came or went, as `kind` says. Each watcher is taken out of the lock
    /// alone and called with no lock held, so a sink that stops a watcher, its own or a later one,
    /// finds the plane free, and the watchers after it are still told; the list is not copied for
    /// the change.
    pub fn tell(&self, kind: FaceEventKind, row: &FaceLinkRow) {
        let last = K::with(&self.watchers, |watchers| watchers.last);
        let mut after = 0;
        while let Some((id, sink)) = self.sink_after(after, last) {
            sink.tell(kind, row);
            after = id;
        }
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

/// The hand-out of a plane's changes, claimed by one caller at a time and let go of as it drops,
/// so a watcher that unwinds lets it go too.
struct Telling<'a, K: LockFamily>(&'a FacePlane<K>);

impl<'a, K: LockFamily> Telling<'a, K> {
    /// The hand-out of `plane`, `None` while another caller holds it.
    fn claim(plane: &'a FacePlane<K>) -> Option<Self> {
        let claimed = plane
            .order
            .with(|order| !core::mem::replace(&mut order.telling, true));
        claimed.then_some(Self(plane))
    }
}

impl<K: LockFamily> Drop for Telling<'_, K> {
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
}

impl<K: LockFamily> FaceReports for FacePlane<K> {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::face::{LentEnd, RowEnds};
    use alloc::vec::Vec;
    // The host's mutex: a plane shared behind an `Arc` is reached from any thread, as an engine's is.
    use crate::plane_lock::StdLocks;
    use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::Mutex;

    /// A plane made in a box of its own.
    fn plane<K: LockFamily>() -> alloc::boxed::Box<FacePlane<K>> {
        // SAFETY: the box's place is valid for writes of the plane, which stays there.
        crate::plane_lock::boxed_at(|at| unsafe { FacePlane::init_at(at) })
    }

    fn row(zid: u8) -> FaceLinkRow {
        FaceLinkRow {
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
            group_endpoint: None,
        }
    }

    /// A watcher in a box of its own, told through `tell`.
    fn shared_sink(
        tell: impl Fn(FaceEventKind, &FaceLinkRow) + Send + Sync + 'static,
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
        let (zid, place) = places
            .iter_mut()
            .filter(|(_, place)| place.first().is_some())
            .min_by_key(|(_, place)| place.first())?;
        Some(match place.take_first()? {
            UntoldChange::Came(of) => (FaceEventKind::Up, of.unwrap_or(*zid)),
            UntoldChange::Went(of) => (FaceEventKind::Down, of),
        })
    }

    /// A place holds its arrival and its departure untold, and tells them in the order they were
    /// held; the departure tells the face it went as, which the place's next face does not change.
    /// Turned red by a place that tells its arrival of the face that holds it after its departure
    /// (the arrival of `2` read where `1` came), or its changes out of their order.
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

        plane.went(&mut place, 1_u8);
        plane.came(&mut place);
        assert_eq!(place.take_first(), Some(UntoldChange::Went(1)));
        assert_eq!(
            place.take_first(),
            Some(UntoldChange::Came(None)),
            "the face that holds the place now came"
        );
        assert_eq!(plane.coalesced(), 0, "two changes a place coalesce nothing");
    }

    /// A third change of a place before a hand-out coalesces the arrival and the departure of one
    /// face, both untold, and the place tells its last state: a face that came and went between
    /// two hand-outs is told to no watcher, and the face told came before it was told left is
    /// told left. Each coalesced pair is counted once. Turned red by a coalescing that drops the
    /// other pair (an arrival told of a face that went, or a departure of a face never told came),
    /// or that counts nothing.
    #[test]
    fn a_third_change_coalesces_the_untold_pair_and_tells_the_last_state() {
        let plane = plane::<StdLocks>();
        // Came, went, came: the first face's pair coalesces; the second face came.
        let mut place = Untold::<u8>::new();
        plane.came(&mut place);
        plane.went(&mut place, 1_u8);
        plane.came(&mut place);
        assert_eq!(plane.coalesced(), 1);
        assert_eq!(place.take_first(), Some(UntoldChange::Came(None)));
        assert!(place.is_empty());

        // Went, came, went: the second face's pair coalesces; the first face went.
        let mut place = Untold::<u8>::new();
        plane.went(&mut place, 1_u8);
        plane.came(&mut place);
        plane.went(&mut place, 2_u8);
        assert_eq!(plane.coalesced(), 2);
        assert_eq!(place.take_first(), Some(UntoldChange::Went(1)));
        assert!(place.is_empty(), "the face of 2 is told nothing");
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
    ) -> impl FnMut() -> Option<(FaceEventKind, FaceLinkRow)> + 'a {
        move || {
            let change = take_next(&mut *places.lock().unwrap());
            if change.is_none() {
                plane.settled();
            }
            change.map(|(kind, zid)| (kind, row(zid)))
        }
    }

    /// A hand-out asked while one is under way (another thread's delivery, here a watcher's own
    /// call) tells nothing, and the one under way tells the change held meanwhile after the one it
    /// was telling, so the watchers hear every change once, in the order stamped. Turned red by a
    /// hand-out that does not claim the plane (the inner call tells the second change inside the
    /// first's call), or by one that lets go without looking again (the second change is left
    /// owed).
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
            .watch(shared_sink(move |kind, row| {
                into.lock().unwrap().push((kind, row.zid[0]));
                if row.zid[0] == 1 {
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
            [(FaceEventKind::Up, 1), (FaceEventKind::Up, 2)]
        );
        assert!(!plane.owed(), "nothing is left owed");
        assert!(!plane.hand_out(take_from(&plane, &places)));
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
        plane.tell(FaceEventKind::Up, &row(1));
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
        plane.settled();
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
        plane.tell(FaceEventKind::Up, &row(1));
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
        plane.tell(FaceEventKind::Up, &row(1));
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
        let plane = FacePlane::<StdLocks>::place_in(&mut arena).unwrap();
        assert!(!plane.watched() && !plane.owed());
        let told = Arc::default();
        plane.watch(counting(&told)).unwrap();
        plane.tell(FaceEventKind::Up, &row(1));
        assert_eq!(told.load(Ordering::Relaxed), 1);
        assert!(FacePlane::<StdLocks>::place_in(&mut arena).is_err());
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
        unsafe fn tell(raw: *const core::ffi::c_void, _: FaceEventKind, _: &FaceLinkRow) {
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
        plane.tell(FaceEventKind::Up, &row(1));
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
