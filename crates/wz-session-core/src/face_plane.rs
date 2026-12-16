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
//! A program's listeners lie in the plane's rows, as many as its listener type holds
//! ([`PlaneWatcher::Rows`]), each written in its row where it stays ([`PlaneWatcher`]); the
//! sinks of the session's own parts lie beside them, each in an entry of its size
//! ([`MAX_WATCHERS`]). So a plane placed where the session opened ([`FacePlane::place_in`]) is
//! watched and told its faces with nothing allocated. A watch past the rows or the entries, or past
//! its rank's share of the rows ([`WatchQuotas`]), is refused.
//!
//! [`PlaneWatcher::Rows`]: crate::face_plane::PlaneWatcher::Rows
//! [`MAX_WATCHERS`]: crate::face_plane::MAX_WATCHERS
//! [`Untold`]: crate::face_plane::Untold
//! [`PlaneWatcher`]: crate::face_plane::PlaneWatcher
//! [`WatchQuotas`]: crate::face_plane::WatchQuotas
//! [`FacePlane::came`]: crate::face_plane::FacePlane::came
//! [`FacePlane::went`]: crate::face_plane::FacePlane::went
//! [`FacePlane::place_in`]: crate::face_plane::FacePlane::place_in

use alloc::sync::Arc;
use core::cell::{Cell, UnsafeCell};
use core::mem::MaybeUninit;
use core::ptr::{addr_of_mut, NonNull};

use crate::bounded::{Arena, CapacityFull, LendRefused};
use crate::face::{FaceEventKind, FaceLinkRow, FaceRowSink, LinkTexts, NumberedRow};
use crate::face_table::PeerFacts;
use crate::limit_binding::Quota;
use crate::member_row::MemberTold;
use crate::placed::Placed;
use crate::plane_lock::{LockFamily, Pending, Queued};

/// The sinks a plane holds at once, and the rows of a listener type that keeps one for each
/// connectivity listener the session holds, of transports and of links: the most a program that
/// declares a watch for each of its listeners asks for.
pub const MAX_WATCHERS: usize = crate::caps::MAX_TRANSPORT_EVENTS_LISTENERS
    .saturating_add(crate::caps::MAX_LINK_EVENTS_LISTENERS);

/// How many rows a plane holds, as the arrays its rows lie in ([`RowCount`]).
pub trait PlaneRows {
    /// The plane's rows of `T`, one for each row.
    type Of<T: Send + Sync>: AsRef<[T]> + AsMut<[T]> + Send + Sync;

    /// Every row of `T` at `value`.
    fn filled<T: Copy + Send + Sync>(value: T) -> Self::Of<T>;
}

/// A plane of `N` rows.
pub struct RowCount<const N: usize>;

impl<const N: usize> PlaneRows for RowCount<N> {
    type Of<T: Send + Sync> = [T; N];

    fn filled<T: Copy + Send + Sync>(value: T) -> [T; N] {
        [value; N]
    }
}

/// Where a watcher is told a change among the watchers told it: an arrival is told to the ranks
/// in order and a departure in the reverse, so a watcher of the faces hears a face come before a
/// watcher of the links hears its link, and hears it go after, which is the order zenoh-pico tells
/// a transport and its links in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchRank {
    /// A watcher of the faces themselves.
    Faces,
    /// A watcher of every row as it is told.
    Rows,
    /// A watcher of the faces' links.
    Links,
}

impl WatchRank {
    /// The ranks an arrival is told to, in order.
    const ARRIVAL: [Self; 3] = [Self::Faces, Self::Rows, Self::Links];
    /// The ranks a departure is told to, in order.
    const DEPARTURE: [Self; 3] = [Self::Links, Self::Rows, Self::Faces];
}

/// The most watchers of each rank a plane holds, within its rows: of the faces and of the links as
/// a session's limits state them, each within the build's share of the rows
/// (`MAX_TRANSPORT_EVENTS_LISTENERS`, `MAX_LINK_EVENTS_LISTENERS`), so a rank its limits leave
/// unbounded leaves the other its share; of the rows, as many as the rows left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WatchQuotas {
    faces: Quota,
    links: Quota,
}

impl WatchQuotas {
    /// Each rank at the build's share of the rows.
    pub const BUILD: Self = Self::new(Quota::UNBOUNDED, Quota::UNBOUNDED);

    /// At most `faces` watchers of the faces and `links` of the links, each within the build's
    /// share.
    pub const fn new(faces: Quota, links: Quota) -> Self {
        Self {
            faces: faces.tighter(Quota::at_most(crate::caps::MAX_TRANSPORT_EVENTS_LISTENERS)),
            links: links.tighter(Quota::at_most(crate::caps::MAX_LINK_EVENTS_LISTENERS)),
        }
    }

    /// A session's, as its `limits` state them: its `MAX_TRANSPORT_EVENTS_LISTENERS` watchers of
    /// the faces and its `MAX_LINK_EVENTS_LISTENERS` of the links.
    pub const fn of_limits(limits: &crate::limits::SessionLimits) -> Self {
        Self::new(
            limits.max_transport_events_listeners(),
            limits.max_link_events_listeners(),
        )
    }

    /// The most watchers of `rank`.
    const fn of(self, rank: WatchRank) -> Quota {
        match rank {
            WatchRank::Faces => self.faces,
            WatchRank::Rows => Quota::UNBOUNDED,
            WatchRank::Links => self.links,
        }
    }
}

/// A program's listener of the faces as a plane holds it: the one type its engine's callbacks name,
/// written in a row of the plane where it stays and ended there ([`FacePlane::watch`]). It is told
/// each change from where the plane hands them out, with no lock of the plane held, while its row
/// counts the call, so a listener stopped meanwhile is ended only once the last call that reached
/// it returns. The sinks of the session's own parts are no listener: the plane keeps them apart, in
/// entries of their own size ([`FacePlane::watch_sink`]).
pub trait PlaneWatcher: Send + Sync + Sized + 'static {
    /// What a watcher is made of, handed to the plane by value and written into its row there.
    type Making;

    /// The rows a plane of the watcher holds: one for each watcher of each rank the watcher type
    /// takes, so each rank keeps its share.
    type Rows: PlaneRows;

    /// What every listener of one plane shares, kept by the plane once rather than in each row:
    /// for a program's listener, the engine its links are reached through, the same for each.
    type Shared: Copy + Send + Sync;

    /// What a plane shares before a listener was written.
    const UNSHARED: Self::Shared;

    /// What the listener `making` makes shares with the others of its plane, which the plane
    /// keeps as it writes the listener.
    fn shared(making: &Self::Making) -> Self::Shared;

    /// The rank the watcher `making` makes is told at.
    fn rank(making: &Self::Making) -> WatchRank;

    /// Write the watcher `making` makes at `at`.
    ///
    /// # Safety
    /// `at` is valid for writes of a watcher and aligned for it, holds none, and the watcher is
    /// not moved from it until it is dropped there.
    unsafe fn write_in(at: NonNull<Self>, making: Self::Making);

    /// Tell the watcher, with what its plane shares, that the face of `row` came or went, as
    /// `kind` says.
    fn tell(&self, shared: &Self::Shared, kind: FaceEventKind, row: &NumberedRow);

    /// Tell the watcher, with what its plane shares, a row of the faces as a history reads them
    /// ([`FacePlane::watch_held`]): nothing, for a watcher that reads no history.
    fn tell_announced(&self, shared: &Self::Shared, row: &FaceLinkRow, texts: &LinkTexts) {
        let _ = (shared, row, texts);
    }

    /// Let go of what the watcher calls, once it is taken off the plane, with no lock of the
    /// plane's held, before its row is ended: nothing, for a watcher whose drop lets go of it.
    fn leave(&self) {}
}

/// The listener type of a plane no program listens on: none is ever made, so the plane holds the
/// sinks alone, in no row.
pub enum NoListener {}

impl PlaneWatcher for NoListener {
    type Making = Self;
    type Rows = RowCount<0>;
    type Shared = ();

    const UNSHARED: () = ();

    fn shared(making: &Self) {
        match *making {}
    }

    fn rank(making: &Self) -> WatchRank {
        match *making {}
    }

    unsafe fn write_in(_: NonNull<Self>, making: Self) {
        match making {}
    }

    fn tell(&self, _: &(), _: FaceEventKind, _: &NumberedRow) {
        match *self {}
    }
}

/// Where a row of the plane stands with the watcher written in it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Standing {
    /// No watcher: the row's storage holds none.
    Free,
    /// A watcher the plane tells, of the row's rank, stopped by the row's id.
    Told,
    /// Taken off the plane, being let go of by the thread that took it.
    Leaving,
    /// Let go of: ended where it lies as the last call that reaches it returns.
    Left,
    /// Being ended, with no lock held, by the thread that found it left and called by none.
    Ending,
}

/// A row of the plane's listeners: its id and rank, where it stands, the number of the first
/// change its listener is owed, and the calls of its listener made with no lock held that have not
/// returned. The listener itself lies in the plane's storage of the row.
// The id and the rank are fields beside the standing, not data of its told arm, so the row packs
// into three words, where the arm's padding made it four.
#[derive(Clone, Copy)]
struct Row {
    id: u64,
    /// The number of changes taken out as the watcher was written ([`FacePlane::begin_history`]):
    /// it is owed each change numbered at it and past, and none before.
    since: u64,
    calls: u32,
    standing: Standing,
    rank: WatchRank,
}

impl Row {
    const FREE: Self = Self {
        id: 0,
        since: 0,
        calls: 0,
        standing: Standing::Free,
        rank: WatchRank::Faces,
    };

    /// Whether the row holds a watcher of `rank` the plane tells.
    fn tells(&self, rank: WatchRank) -> bool {
        self.standing == Standing::Told && self.rank == rank
    }
}

/// A sink of the session's own parts as the plane keeps it, beside the id that stops it.
type SinkEntry = Option<(u64, FaceRowSink)>;

/// The listeners' rows, the sinks' entries, the most listeners of each rank, and the id the last
/// watcher of either was given (`0` before the first).
struct WatchRows<R: PlaneRows, S> {
    last: u64,
    quotas: WatchQuotas,
    /// What the listeners share, as the last one written left it.
    shared: S,
    rows: R::Of<Row>,
    sinks: [SinkEntry; MAX_WATCHERS],
}

/// A watcher taken off the plane, to be let go of with no lock of the plane held.
enum Taken {
    /// The listener of the row at this index, marked leaving.
    Row(usize),
    /// A sink, whose drop lets it go.
    Sink(FaceRowSink),
}

/// A watch the plane refused: what the watcher was to be made of, handed back for the caller to
/// let go of with no lock of the plane held.
pub type WatchRefused<W> = CapacityFull<<W as PlaneWatcher>::Making>;

/// A watcher written in its row: its id, its row and the row's storage.
struct Admitted<'a, W: PlaneWatcher> {
    id: u64,
    at: usize,
    kept: &'a Kept<W>,
    shared: W::Shared,
}

/// The storage of the watcher of one row: written as the row is taken, read by the calls the row
/// counts, and ended where it lies, each under the plane's lock or while the row counts the reader
/// or marks it ending.
struct Kept<W>(UnsafeCell<MaybeUninit<W>>);

// SAFETY: a row's watcher is written and ended only by one thread, as its row says, and otherwise
// reached only through `&` while its row counts the reader; the watcher is `Sync` itself.
unsafe impl<W: Send + Sync> Sync for Kept<W> {}

impl<W> Kept<W> {
    /// Where the watcher lies.
    fn at(&self) -> *mut W {
        self.0.get().cast::<W>()
    }
}

/// Why a row is let go of ([`FacePlane::let_go`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum LetGo {
    /// A call of the watcher made with no lock held returned.
    Returned,
    /// The watcher, taken off the plane, let go of what it calls.
    Left,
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

/// The watchers of the session's faces, the program's listeners in rows of the listener type `W`
/// its engine names and the sinks of its own parts in entries beside them, and the order their
/// changes are held untold in, each under a lock of the engine's ([`LockFamily`]).
pub struct FacePlane<K: LockFamily, W: PlaneWatcher = NoListener> {
    watchers: K::Lock<WatchRows<W::Rows, W::Shared>>,
    /// The watcher of each row, by the row's index.
    kept: <W::Rows as PlaneRows>::Of<Kept<W>>,
    /// The order of the faces' changes, and whether one is owed, which every delivery reads with
    /// no lock taken: it looks for a change on each of its passes and almost never finds one.
    order: Queued<K, Order>,
}

/// A call of the watcher of a row of a plane, made with no lock of the plane held: the row counts
/// it, so the watcher stands until it is dropped, which ends the watcher if it was let go of
/// meanwhile.
pub struct Called<'p, K: LockFamily, W: PlaneWatcher> {
    plane: &'p FacePlane<K, W>,
    at: usize,
    kept: &'p Kept<W>,
    /// What the plane's listeners share, read with the row.
    shared: W::Shared,
}

impl<K: LockFamily, W: PlaneWatcher> Called<'_, K, W> {
    /// Tell the watcher, with what its plane shares, that the face of `row` came or went
    /// ([`PlaneWatcher::tell`]).
    pub fn tell(&self, kind: FaceEventKind, row: &NumberedRow) {
        W::tell(self, &self.shared, kind, row);
    }

    /// Tell the watcher, with what its plane shares, a row of the faces as a history reads them
    /// ([`PlaneWatcher::tell_announced`]).
    pub fn tell_announced(&self, row: &FaceLinkRow, texts: &LinkTexts) {
        W::tell_announced(self, &self.shared, row, texts);
    }
}

impl<K: LockFamily, W: PlaneWatcher> core::ops::Deref for Called<'_, K, W> {
    type Target = W;

    fn deref(&self) -> &W {
        // SAFETY: the row counts this call, so its watcher is whole and is not ended until the
        // call is dropped.
        unsafe { &*self.kept.at() }
    }
}

impl<K: LockFamily, W: PlaneWatcher> Drop for Called<'_, K, W> {
    fn drop(&mut self) {
        self.plane.let_go(self.at, LetGo::Returned);
    }
}

impl<K: LockFamily, W: PlaneWatcher> FacePlane<K, W> {
    /// A plane made in `at` with its locks, watched by none and owing nothing, holding of each rank
    /// as many watchers as `quotas` admits.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The plane is not moved from `at` until it is dropped there.
    pub unsafe fn init_at(at: NonNull<Self>, quotas: WatchQuotas) {
        let at = at.as_ptr();
        // SAFETY: `at` is valid for writes of a `Self` that stays there (the caller's contract),
        // so each field is too, and each is written once; the rows' storage holds no watcher, which
        // any bytes are.
        unsafe {
            K::init_at(
                NonNull::new_unchecked(addr_of_mut!((*at).watchers)),
                |watchers| {
                    watchers.write(WatchRows {
                        last: 0,
                        quotas,
                        shared: W::UNSHARED,
                        rows: <W::Rows as PlaneRows>::filled(Row::FREE),
                        sinks: [const { None }; MAX_WATCHERS],
                    })
                },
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
    pub fn place_in(arena: &mut Arena, quotas: WatchQuotas) -> Result<Placed<Self>, LendRefused> {
        // SAFETY: `place_with` hands a place aligned for a plane and valid for writes of one,
        // where it stays, and `init_at` leaves a whole plane there.
        unsafe {
            arena.place_with(|at: *mut Self| Self::init_at(NonNull::new_unchecked(at), quotas))
        }
    }

    /// Write the watcher `making` makes in a free row, under the id that stops it, one past the
    /// last watcher's, owed the changes taken out from now on and counting `calls` of it: its id,
    /// its row and the row's storage. Refused, with `making` handed back to be let go of by the
    /// caller with no lock of the plane held and no id taken, when every row is held or its rank's
    /// quota is.
    // The number of changes taken out is read under the watchers' lock, so a change taken out
    // after it is told to the watcher and none before is.
    fn admit(&self, making: W::Making, calls: u32) -> Result<Admitted<'_, W>, WatchRefused<W>> {
        let rank = W::rank(&making);
        K::with(&self.watchers, |watchers| {
            let held = watchers
                .rows
                .as_ref()
                .iter()
                .filter(|row| row.tells(rank))
                .count();
            let free = watchers
                .rows
                .as_ref()
                .iter()
                .position(|row| row.standing == Standing::Free)
                .filter(|_| watchers.quotas.of(rank).admits(held.saturating_add(1)));
            let Some((at, kept)) =
                free.and_then(|at| self.kept.as_ref().get(at).map(|kept| (at, kept)))
            else {
                return Err(CapacityFull(making));
            };
            let since = self.order.with(|order| order.taken);
            let id = watchers.last.wrapping_add(1);
            watchers.shared = W::shared(&making);
            // SAFETY: a free row's storage holds no watcher, and nothing reaches it while the lock
            // is held; it stays where it is as long as the plane.
            unsafe { W::write_in(NonNull::new_unchecked(kept.at()), making) };
            if let Some(row) = watchers.rows.as_mut().get_mut(at) {
                *row = Row {
                    id,
                    since,
                    calls,
                    standing: Standing::Told,
                    rank,
                };
            }
            watchers.last = id;
            Ok(Admitted {
                id,
                at,
                kept,
                shared: watchers.shared,
            })
        })
    }

    /// Tell the watcher `making` makes each change of a face taken out from now on, under the id
    /// that stops it: from 1, one past the last watcher's. Refused, with `making` handed back to
    /// be let go of by the caller with no lock of the plane held and no id taken, when the plane
    /// holds a watcher in every row or as many of its rank as its quota admits.
    pub fn watch(&self, making: W::Making) -> Result<u64, WatchRefused<W>> {
        self.admit(making, 0).map(|admitted| admitted.id)
    }

    /// Tell `sink`, a sink of the session's own parts, each change of a face handed out from now
    /// on, under the id that stops it, one past the last watcher's. Refused, with `sink` handed
    /// back to be let go of by the caller with no lock of the plane held and no id taken, when the
    /// plane holds [`MAX_WATCHERS`] sinks.
    pub fn watch_sink(&self, sink: FaceRowSink) -> Result<u64, CapacityFull<FaceRowSink>> {
        K::with(&self.watchers, |watchers| {
            let id = watchers.last.wrapping_add(1);
            let Some(entry) = watchers.sinks.iter_mut().find(|entry| entry.is_none()) else {
                return Err(CapacityFull(sink));
            };
            *entry = Some((id, sink));
            watchers.last = id;
            Ok(id)
        })
    }

    /// [`Self::watch`], with a call of the watcher counted in its row for the caller to tell it
    /// its history through ([`PlaneWatcher::tell_announced`]): the watcher stands until the call
    /// is dropped, whoever stops it meanwhile. The caller begins the history first
    /// ([`Self::begin_history`]), so the watcher is owed exactly the changes the history did not
    /// read.
    pub fn watch_held(
        &self,
        making: W::Making,
    ) -> Result<(u64, Called<'_, K, W>), WatchRefused<W>> {
        self.admit(making, 1).map(|admitted| {
            (
                admitted.id,
                Called {
                    plane: self,
                    at: admitted.at,
                    kept: admitted.kept,
                    shared: admitted.shared,
                },
            )
        })
    }

    /// The watcher `id` among those the plane tells, or the newest of them for `None`, taken off
    /// the plane: a listener's row marked leaving, a sink out of its entry; `None` when it names
    /// none. A close takes the newest first, so a watcher declared after another is let go of while
    /// that one still watches.
    fn take(&self, id: Option<u64>) -> Option<Taken> {
        let wanted = |of: u64| id.is_none_or(|want| want == of);
        K::with(&self.watchers, |watchers| {
            let row = watchers
                .rows
                .as_ref()
                .iter()
                .enumerate()
                .filter(|(_, row)| row.standing == Standing::Told && wanted(row.id))
                .max_by_key(|(_, row)| row.id)
                .map(|(at, row)| (row.id, at));
            let sink = watchers
                .sinks
                .iter()
                .enumerate()
                .filter_map(|(at, entry)| entry.as_ref().map(|(of, _)| (*of, at)))
                .filter(|(of, _)| wanted(*of))
                .max_by_key(|(of, _)| *of);
            let row_is_newest = match (row, sink) {
                (Some((of, _)), Some((newer, _))) => newer < of,
                (row, _) => row.is_some(),
            };
            if row_is_newest {
                let (_, at) = row?;
                watchers.rows.as_mut().get_mut(at)?.standing = Standing::Leaving;
                Some(Taken::Row(at))
            } else {
                let (_, at) = sink?;
                let (_, sink) = watchers.sinks.get_mut(at)?.take()?;
                Some(Taken::Sink(sink))
            }
        })
    }

    /// Let go of `taken`, with no lock of the plane held: a sink as it drops; a listener's row,
    /// which [`Self::take`] marked leaving, by what it calls and then the listener itself, at once
    /// when no call reaches it or as the last returns.
    fn leave(&self, taken: Taken) {
        let at = match taken {
            Taken::Row(at) => at,
            Taken::Sink(sink) => {
                drop(sink);
                return;
            }
        };
        if let Some(kept) = self.kept.as_ref().get(at) {
            // SAFETY: a leaving row's watcher is ended only once this marks it left below.
            unsafe { &*kept.at() }.leave();
        }
        self.let_go(at, LetGo::Left);
    }

    /// The row at `at` let go of as `why` says: a call of its watcher returned, or its watcher,
    /// taken off the plane, let go of what it calls and is marked left. The last of the two, once
    /// no call reaches the watcher, ends it where it lies with no lock held and frees the row.
    // Out of line: a call's return and a stop end a watcher by this one body.
    #[inline(never)]
    fn let_go(&self, at: usize, why: LetGo) {
        let ends = K::with(&self.watchers, |watchers| {
            let Some(row) = watchers.rows.as_mut().get_mut(at) else {
                return false;
            };
            match why {
                LetGo::Returned => row.calls = row.calls.saturating_sub(1),
                LetGo::Left => row.standing = Standing::Left,
            }
            let ends = row.calls == 0 && row.standing == Standing::Left;
            if ends {
                row.standing = Standing::Ending;
            }
            ends
        });
        if !ends {
            return;
        }
        if let Some(kept) = self.kept.as_ref().get(at) {
            // SAFETY: the row was the watcher's, which no call reaches now and none can reach
            // again while the row is marked ending, which this thread alone frees.
            unsafe { core::ptr::drop_in_place(kept.at()) };
        }
        K::with(&self.watchers, |watchers| {
            if let Some(row) = watchers.rows.as_mut().get_mut(at) {
                *row = Row::FREE;
            }
        });
    }

    /// Stop watcher `id`: `true` when one was registered under it. What it calls is let go of
    /// here, with no lock of the plane held, and the watcher is ended as the last call that reaches
    /// it returns.
    pub fn unwatch(&self, id: u64) -> bool {
        let Some(taken) = self.take(Some(id)) else {
            return false;
        };
        self.leave(taken);
        true
    }

    /// Close the plane with its session: every watcher is stopped, as zenoh's close takes its
    /// listeners of transports and links out before it closes a transport
    /// (`zenoh/src/api/session.rs` @
    /// `std::mem::take(&mut state.transport_events_listeners)`) and zenoh-pico's clears them
    /// before its transport goes (`vendor/zenoh-pico/src/session/utils.c` @
    /// `_z_connectivity_transport_listener_intmap_clear(&zn->_connectivity_transport_event_listeners);`),
    /// so no face the close ends is told. Each watcher is taken off alone and let go of with no lock
    /// of the plane held, so a watcher whose end reaches back into the plane finds it free; the
    /// caller holds none of its own (`Session::close`, before its session's lock). A plane
    /// dropped unclosed is closed as it drops.
    // Never inlined: the session's close and the plane's drop share the one body.
    #[inline(never)]
    pub fn close(&self) {
        while let Some(taken) = self.take(None) {
            self.leave(taken);
        }
    }

    /// Whether anything watches, which is whether a face's change is worth holding.
    pub fn watched(&self) -> bool {
        K::with(&self.watchers, |watchers| {
            watchers
                .rows
                .as_ref()
                .iter()
                .any(|row| row.standing == Standing::Told)
                || watchers.sinks.iter().any(Option::is_some)
        })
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

    /// Tell each watcher owed the change `row` is of (one written before the change was taken
    /// out), that the face of `row` came or went, as `kind` says, by the change's number: the
    /// ranks in the order the change's kind tells them in ([`WatchRank`]), each rank's listeners in
    /// the order of their rows and the sinks, which are of the rows, after that rank's listeners in
    /// the order of their entries. Each watcher is reached under the lock alone and called with no
    /// lock held, a listener's row counting the call and a sink a count of its own, so a watcher
    /// that stops a watcher, its own or a later one, finds the plane free, the watchers after it
    /// are still told, and one stopped is ended as the call returns.
    pub fn tell(&self, kind: FaceEventKind, row: &NumberedRow) {
        let last = K::with(&self.watchers, |watchers| watchers.last);
        let ranks = if kind.is_arrival() {
            WatchRank::ARRIVAL
        } else {
            WatchRank::DEPARTURE
        };
        for rank in ranks {
            let mut at = 0;
            while let Some(called) = self.next_watcher(rank, row.at, &mut at) {
                called.tell(kind, row);
            }
            if rank == WatchRank::Rows {
                let mut after = 0;
                while let Some((id, sink)) = self.sink_after(after, last) {
                    sink.tell(kind, row);
                    after = id;
                }
            }
        }
    }

    /// A count of the sink with the least id past `after` and not past `last`, with its id: the
    /// sinks are told in the order they came, whatever entry each was given, and one that came
    /// during the hand-out is not told the change. The count is taken under the lock and let go of
    /// by the caller with none held, so a sink stopped while it is told ends as that count drops.
    fn sink_after(&self, after: u64, last: u64) -> Option<(u64, FaceRowSink)> {
        K::with(&self.watchers, |watchers| {
            watchers
                .sinks
                .iter()
                .flatten()
                .filter(|(id, _)| *id > after && *id <= last)
                .min_by_key(|(id, _)| *id)
                .map(|(id, sink)| (*id, sink.clone()))
        })
    }

    /// The watcher of `rank` owed change `change` of the first row from `at` on that holds one,
    /// counted as called in its row, with `at` moved past its row; `None` past the last row. The
    /// lock is let go of before this returns, so the call made with the watcher does not hold it.
    fn next_watcher(
        &self,
        rank: WatchRank,
        change: u64,
        at: &mut usize,
    ) -> Option<Called<'_, K, W>> {
        K::with(&self.watchers, |watchers| {
            while let Some((row, kept)) = watchers
                .rows
                .as_mut()
                .get_mut(*at)
                .zip(self.kept.as_ref().get(*at))
            {
                let here = *at;
                *at = here.saturating_add(1);
                if row.tells(rank) && row.since <= change {
                    row.calls = row.calls.saturating_add(1);
                    return Some(Called {
                        plane: self,
                        at: here,
                        kept,
                        shared: watchers.shared,
                    });
                }
            }
            None
        })
    }
}

impl<K: LockFamily, W: PlaneWatcher> Drop for FacePlane<K, W> {
    fn drop(&mut self) {
        self.close();
    }
}

/// The hand-out of a plane's changes, claimed by one caller at a time and let go of as it drops,
/// so a watcher that unwinds lets it go too.
struct Telling<'a, K: LockFamily, W: PlaneWatcher>(&'a FacePlane<K, W>);

impl<'a, K: LockFamily, W: PlaneWatcher> Telling<'a, K, W> {
    /// The hand-out of `plane`, `None` while another caller holds it.
    fn claim(plane: &'a FacePlane<K, W>) -> Option<Self> {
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

impl<K: LockFamily, W: PlaneWatcher> Drop for Telling<'_, K, W> {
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

impl<K: LockFamily, W: PlaneWatcher> FaceReports for FacePlane<K, W> {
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
        // SAFETY: the box's place is valid for writes of the plane, which stays there.
        crate::plane_lock::boxed_at(|at| unsafe { FacePlane::init_at(at, WatchQuotas::BUILD) })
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
        plane.watch_sink(counting(&told)).unwrap();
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
            .watch_sink(shared_sink(move |kind, told| {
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
            .watch_sink(shared_sink(move |_, told| {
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
        let first = plane.watch_sink(counting(&first_told)).unwrap();
        let second = plane.watch_sink(counting(&second_told)).unwrap();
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
        plane.watch_sink(counting(&told)).unwrap();
        let back = ReachesBack {
            plane: &*plane,
            read: Arc::clone(&read),
        };
        plane
            .watch_sink(shared_sink(move |_, _| {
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
        plane.watch_sink(counting(&told)).unwrap();
        plane.watch_sink(counting(&told)).unwrap();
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
    /// stopped watcher's place, or by a row written without the number of changes taken out
    /// (`Row::since`), which tells the watcher that came the change it came during.
    #[test]
    fn a_watcher_stopped_or_added_during_a_hand_out_leaves_the_others_told_once() {
        let plane = Arc::<FacePlane<StdLocks>>::from(plane::<StdLocks>());
        let told = Arc::new(Mutex::new(Vec::new()));
        let second = Arc::new(AtomicU64::new(0));
        let (into, by, stop) = (Arc::clone(&told), Arc::clone(&plane), Arc::clone(&second));
        plane
            .watch_sink(shared_sink(move |_, _| {
                into.lock().unwrap().push(1);
                by.unwatch(stop.load(Ordering::Relaxed));
                let into = Arc::clone(&into);
                assert!(by
                    .watch_sink(shared_sink(move |_, _| into.lock().unwrap().push(4)))
                    .is_ok());
            }))
            .unwrap();
        let into = Arc::clone(&told);
        let id = plane
            .watch_sink(shared_sink(move |_, _| into.lock().unwrap().push(2)))
            .unwrap();
        second.store(id, Ordering::Relaxed);
        let into = Arc::clone(&told);
        plane
            .watch_sink(shared_sink(move |_, _| into.lock().unwrap().push(3)))
            .unwrap();
        let (kind, change) = plane
            .take_next(|| Some((FaceEventKind::Up, numbered(1))))
            .unwrap();
        plane.tell(kind, &change);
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
            assert_eq!(plane.watch_sink(counting(&told)).ok(), Some(id as u64));
        }
        let Err(CapacityFull(refused)) = plane.watch_sink(counting(&told)) else {
            panic!("a watch past the bound is refused");
        };
        drop(refused);
        assert!(plane.unwatch(1));
        assert_eq!(
            plane.watch_sink(counting(&told)).ok(),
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
        let plane = FacePlane::<StdLocks>::place_in(&mut arena, WatchQuotas::BUILD).unwrap();
        assert!(!plane.watched() && !plane.owed());
        let told = Arc::default();
        plane.watch_sink(counting(&told)).unwrap();
        plane.tell(FaceEventKind::Up, &numbered(1));
        assert_eq!(told.load(Ordering::Relaxed), 1);
        assert!(FacePlane::<StdLocks>::place_in(&mut arena, WatchQuotas::BUILD).is_err());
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
        plane.watch_sink(counting(&told)).unwrap();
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
        let id = plane.watch_sink(sink).unwrap();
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

    /// A watcher of a rank of its own, told what each change is as it is told it.
    struct Ranked {
        rank: WatchRank,
        told: Arc<Mutex<Vec<(WatchRank, FaceEventKind)>>>,
        ended: Arc<AtomicUsize>,
    }

    impl Drop for Ranked {
        fn drop(&mut self) {
            self.ended.fetch_add(1, Ordering::Relaxed);
        }
    }

    impl PlaneWatcher for Ranked {
        type Making = Self;
        type Rows = RowCount<MAX_WATCHERS>;
        type Shared = ();

        const UNSHARED: () = ();

        fn shared(_: &Self) {}

        fn rank(making: &Self) -> WatchRank {
            making.rank
        }

        unsafe fn write_in(at: NonNull<Self>, making: Self) {
            // SAFETY: the caller's.
            unsafe { at.as_ptr().write(making) };
        }

        fn tell(&self, _: &(), kind: FaceEventKind, _: &NumberedRow) {
            self.told.lock().unwrap().push((self.rank, kind));
        }
    }

    /// A listener that shares `share` with the others of its plane, writing what it is told the
    /// plane shares into `told`.
    struct Sharing {
        share: u32,
        told: Arc<Mutex<Vec<u32>>>,
    }

    impl PlaneWatcher for Sharing {
        type Making = Self;
        type Rows = RowCount<2>;
        type Shared = u32;

        const UNSHARED: u32 = 0;

        fn shared(making: &Self) -> u32 {
            making.share
        }

        fn rank(_: &Self) -> WatchRank {
            WatchRank::Rows
        }

        unsafe fn write_in(at: NonNull<Self>, making: Self) {
            // SAFETY: the caller's.
            unsafe { at.as_ptr().write(making) };
        }

        fn tell(&self, shared: &u32, _: FaceEventKind, _: &NumberedRow) {
            self.told.lock().unwrap().push(*shared);
        }

        fn tell_announced(&self, shared: &u32, _: &FaceLinkRow, _: &LinkTexts) {
            self.told.lock().unwrap().push(*shared);
        }
    }

    /// What a plane's listeners share is kept once, by the plane, as the last listener written
    /// left it, and each listener is told with it, on a change and on its history alike. Turned
    /// red by a call that hands the listener what the plane shared before any was written
    /// (`W::UNSHARED` in `Called`), or by a plane that does not keep what a listener shares
    /// (`watchers.shared` in `FacePlane::admit`).
    #[test]
    fn each_listener_is_told_what_its_plane_shares() {
        let told = Arc::<Mutex<Vec<u32>>>::default();
        // SAFETY: the box's place is valid for writes of the plane, which stays there.
        let plane: alloc::boxed::Box<FacePlane<StdLocks, Sharing>> =
            crate::plane_lock::boxed_at(|at| unsafe { FacePlane::init_at(at, WatchQuotas::BUILD) });
        let making = |share| Sharing {
            share,
            told: Arc::clone(&told),
        };
        assert!(plane.watch(making(7)).is_ok());
        let change = numbered(1);
        let (_, called) = plane.watch_held(making(7)).ok().unwrap();
        called.tell_announced(&change.row, &change.texts);
        drop(called);
        plane.tell(FaceEventKind::Up, &change);
        assert_eq!(*told.lock().unwrap(), [7, 7, 7]);
    }

    /// A plane of ranked watchers made in a box of its own, holding as many of each rank as
    /// `quotas` admits.
    fn ranked_plane(quotas: WatchQuotas) -> alloc::boxed::Box<FacePlane<StdLocks, Ranked>> {
        // SAFETY: the box's place is valid for writes of the plane, which stays there.
        crate::plane_lock::boxed_at(|at| unsafe { FacePlane::init_at(at, quotas) })
    }

    /// A watcher of `rank` telling into `told`, counting its end in `ended`.
    fn ranked(
        rank: WatchRank,
        told: &Arc<Mutex<Vec<(WatchRank, FaceEventKind)>>>,
        ended: &Arc<AtomicUsize>,
    ) -> Ranked {
        Ranked {
            rank,
            told: Arc::clone(told),
            ended: Arc::clone(ended),
        }
    }

    /// An arrival is told to the watchers of the faces, then of the rows, then of the links, and a
    /// departure in the reverse, whichever order the watchers came in: a face before its links as
    /// it comes and after them as it goes. Turned red by a walk of the rows that ignores the rank
    /// (`WatchRank::ARRIVAL` / `DEPARTURE` in `FacePlane::tell`), which tells them as they lie.
    #[test]
    fn an_arrival_is_told_by_rank_and_a_departure_in_the_reverse() {
        let plane = ranked_plane(WatchQuotas::BUILD);
        let (told, ended) = (Arc::default(), Arc::default());
        for rank in [WatchRank::Links, WatchRank::Rows, WatchRank::Faces] {
            assert!(plane.watch(ranked(rank, &told, &ended)).is_ok());
        }
        plane.tell(FaceEventKind::Up, &numbered(1));
        plane.tell(FaceEventKind::Down, &numbered(1));
        assert_eq!(
            *told.lock().unwrap(),
            [
                (WatchRank::Faces, FaceEventKind::Up),
                (WatchRank::Rows, FaceEventKind::Up),
                (WatchRank::Links, FaceEventKind::Up),
                (WatchRank::Links, FaceEventKind::Down),
                (WatchRank::Rows, FaceEventKind::Down),
                (WatchRank::Faces, FaceEventKind::Down),
            ]
        );
    }

    /// A rank's watchers are held to its quota, the watcher past it handed back whole, while the
    /// other ranks still take rows; a stop frees its rank's share. Turned red by an admission that
    /// counts the rows and not the rank's (`WatchQuotas::of` in `FacePlane::admit`).
    #[test]
    fn a_rank_is_held_to_its_quota_and_a_stop_frees_its_share() {
        let plane = ranked_plane(WatchQuotas::new(Quota::at_most(1), Quota::at_most(0)));
        let (told, ended) = (Arc::default(), Arc::default());
        let first = plane
            .watch(ranked(WatchRank::Faces, &told, &ended))
            .unwrap();
        let Err(CapacityFull(refused)) = plane.watch(ranked(WatchRank::Faces, &told, &ended))
        else {
            panic!("a second watcher of the faces is past the quota");
        };
        assert_eq!(refused.rank, WatchRank::Faces, "handed back whole");
        drop(refused);
        assert!(
            plane
                .watch(ranked(WatchRank::Links, &told, &ended))
                .is_err(),
            "a quota of none admits none"
        );
        assert!(
            plane.watch(ranked(WatchRank::Rows, &told, &ended)).is_ok(),
            "the rows' watchers have a share of their own"
        );
        assert!(plane.unwatch(first));
        assert!(plane.watch(ranked(WatchRank::Faces, &told, &ended)).is_ok());
    }

    /// A rank its session's limits leave unbounded is held to the build's share of the rows, so the
    /// other rank keeps its own. Turned red by quotas that take a session's unbounded limit as it
    /// is (`tighter` in `WatchQuotas::new`).
    #[test]
    fn a_rank_left_unbounded_is_held_to_the_builds_share() {
        let quotas = WatchQuotas::new(Quota::UNBOUNDED, Quota::at_most(usize::MAX));
        assert_eq!(
            quotas.of(WatchRank::Faces),
            Quota::at_most(crate::caps::MAX_TRANSPORT_EVENTS_LISTENERS)
        );
        assert_eq!(
            quotas.of(WatchRank::Links),
            Quota::at_most(crate::caps::MAX_LINK_EVENTS_LISTENERS)
        );
        assert_eq!(quotas.of(WatchRank::Rows), Quota::UNBOUNDED);
    }

    /// Every mix of watchers the session held while its listeners kept a table of their own beside
    /// the plane's sinks is admitted: up to the build's listeners of the faces and of the links,
    /// beside as many sinks as the plane held, whichever came first; one past a full share is
    /// refused. Turned red by sinks written in the listeners' rows, where the two crowd each other
    /// out (`watch_sink` taking a row of `rows` rather than an entry of `sinks`).
    #[test]
    fn every_mix_within_the_ranks_shares_is_admitted() {
        let (told, ended) = (Arc::default(), Arc::default());
        let faces_share = crate::caps::MAX_TRANSPORT_EVENTS_LISTENERS;
        let links_share = crate::caps::MAX_LINK_EVENTS_LISTENERS;
        let sink = || shared_sink(|_, _| {});
        for faces in 0..=faces_share {
            for links in 0..=links_share {
                for sinks_first in [true, false] {
                    let plane = ranked_plane(WatchQuotas::BUILD);
                    let sinks = || {
                        for _ in 0..MAX_WATCHERS {
                            assert!(plane.watch_sink(sink()).is_ok(), "a sink within its share");
                        }
                    };
                    if sinks_first {
                        sinks();
                    }
                    for (rank, count) in [(WatchRank::Faces, faces), (WatchRank::Links, links)] {
                        for _ in 0..count {
                            assert!(
                                plane.watch(ranked(rank, &told, &ended)).is_ok(),
                                "{rank:?} within its share, beside {faces} of the faces and \
                                 {links} of the links, the sinks first: {sinks_first}"
                            );
                        }
                    }
                    if !sinks_first {
                        sinks();
                    }
                    assert!(plane.watch_sink(sink()).is_err(), "a sink past the share");
                    let full = [
                        (WatchRank::Faces, faces == faces_share),
                        (WatchRank::Links, links == links_share),
                    ];
                    for (rank, at_share) in full {
                        if at_share {
                            assert!(
                                plane.watch(ranked(rank, &told, &ended)).is_err(),
                                "{rank:?} past its share is refused"
                            );
                        }
                    }
                }
            }
        }
    }

    /// A watcher stopped while a call of it is under way is let go of at once and ended only as
    /// that call returns, its row freed then for the next watcher. The CONTROL is the watcher
    /// standing through the stop. Turned red by a stop that ends the watcher while a call is
    /// counted (`row.calls == 0` in `FacePlane::let_go`).
    #[test]
    fn a_watcher_stopped_during_a_call_is_ended_as_the_call_returns() {
        let plane = ranked_plane(WatchQuotas::new(Quota::at_most(1), Quota::UNBOUNDED));
        let (told, ended) = (Arc::default(), Arc::default());
        plane.begin_history();
        let (id, called) = plane
            .watch_held(ranked(WatchRank::Faces, &told, &ended))
            .ok()
            .unwrap();
        assert!(plane.unwatch(id));
        assert_eq!(
            ended.load(Ordering::Relaxed),
            0,
            "CONTROL: the call holds it"
        );
        assert_eq!(called.rank, WatchRank::Faces, "and it reads whole");
        assert!(
            plane.watch(ranked(WatchRank::Faces, &told, &ended)).is_ok(),
            "its rank's share is free once it is stopped"
        );
        drop(called);
        assert_eq!(
            ended.load(Ordering::Relaxed),
            1,
            "ended as the call returned"
        );
        plane.end_history();
    }

    /// A watcher written while a history holds the hand-out is owed every change not taken out
    /// yet, and none taken out before it. Turned red by a row written without the number of
    /// changes taken out (`order.taken` in `FacePlane::admit`).
    #[test]
    fn a_watcher_is_owed_the_changes_taken_out_after_it() {
        let plane = ranked_plane(WatchQuotas::BUILD);
        let (told, ended) = (Arc::default(), Arc::default());
        let (kind, first) = plane
            .take_next(|| Some((FaceEventKind::Up, numbered(1))))
            .unwrap();
        assert_eq!(plane.begin_history(), 1);
        plane
            .watch(ranked(WatchRank::Faces, &told, &ended))
            .ok()
            .unwrap();
        plane.tell(kind, &first);
        assert!(told.lock().unwrap().is_empty(), "the history held it");
        plane.end_history();
        let second = NumberedRow::new(1, row(1), LinkTexts::none());
        plane.tell(FaceEventKind::Down, &second);
        assert_eq!(
            *told.lock().unwrap(),
            [(WatchRank::Faces, FaceEventKind::Down)]
        );
    }
}
