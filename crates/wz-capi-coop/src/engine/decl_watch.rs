// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The declaration watch: what the peers of the session's links declare and retract, told to the
//! program ([`wz_session_core::decl_watch`]).
//!
//! The application layer's observers of what a peer declares are installed once for each kind of
//! entity some watch is of. While a link's frame is dispatched, under the session's lock, they hold
//! each event for the watches it reaches, named as the events of the link's peer
//! ([`DeclWatches::hear_link`]); a group's dispatch names no link, and its events are held for no
//! one, as the port says.
//!
//! The event is copied, its key with it, into a room of the watches' own, and the delivery that
//! follows the record hands it to each watch it reaches a row at a time, in order: the row is
//! pinned under the lock and its sink called after it, outside the lock (decision D8;
//! `DeclWatches::next_call`).
//!
//! A watch's row lies in a table fixed when the session opens, a row for each watch its
//! `MAX_DECL_WATCHES` admits, its sink in a cell each call owed it holds a count of, so the row is
//! not taken by another watch while a call of the last one is owed. The table is of the build's
//! size, so it lies in the session's state in the image (`StatePlaces::decl_watches`), owned by
//! the state and reached by the engine and the observers by handles that count nothing: the open
//! takes nothing of a heap for it. An event with no room is
//! counted for each watch it would reach and told as the loss of that many ahead of the watch's
//! next event ([`DeclWatchEvent::Lost`]). A watch is told what the peers hold when it is declared,
//! and no live event until then, which its catch-up, read off the peers' tables as they stand then,
//! holds. The read walks the catch-up a declaration at a time once the room is handed out, before
//! the link is read again ([`DeclWatches::owes`]), so a watch declared from inside a callback is
//! told it by a later hand-out.

#[allow(unused_imports)]
use crate::prelude::*;

use core::cell::UnsafeCell;
use core::mem::MaybeUninit;
use core::ptr::{addr_of_mut, NonNull};
use core::sync::atomic::{AtomicUsize, Ordering};
use wz_capi_port::EngineCallbacks;
use wz_capi_port::Refusal as Declined;
use wz_platform::os::{self, Mutex};
use wz_runtime_coop::faces::{FacePlaces, PeerLink};
use wz_runtime_coop::ClockSource;
use wz_session_core::bounded::{BoundedString, LendRefused, Static, Storage};
use wz_session_core::callbacks::DeclWatchCallback;
use wz_session_core::caps;
use wz_session_core::decl_sink::{BoxedDeclSink, DeclSink, DeclView, UndeclSink};
use wz_session_core::decl_watch::{
    DeclPhase, DeclPlane, DeclWatchEvent, DeclWatchId, DeclWatchKey,
};
use wz_session_core::declare::MatchingReport;
use wz_session_core::key_arena::KeyRef;
use wz_session_core::keyexpr_match::KeyFacts;
use wz_session_core::limit_binding::Quota;
use wz_session_core::limits::SessionLimits;
use wz_session_core::placed::PlacedRef;
use wz_session_core::round::{DeclEvent, DeclEventKind};
use wz_session_core::session_zid::SessionZid;
use wz_session_core::slot_observer::{ObserverSinks, SlotObserverOf};

use super::lock;
use super::registry::{FaceId, FaceRow, HeldFace};
use super::KeyStore;

/// The watch events the dispatch of one message makes at most: the one declaration or retraction
/// a `Declare` applies, which its table tells its observers once, and the end of the peer's
/// initial declarations, told after the dispatch of the message that ends them.
const MESSAGE_EVENTS: usize = 2;

/// How many events the room holds until the delivery after the dispatch hands them out: those of
/// one message, so the dispatch of a lent record, which is one message, never finds it full.
const HEARD_EVENTS: usize = MESSAGE_EVENTS;

// A declaration or a retraction and the end of the initial declarations: one of each a message.
const _: () = assert!(
    matches!(1usize.checked_add(1), Some(made) if made <= HEARD_EVENTS),
    "the room holds every event one message makes"
);

/// Whether this build hears what a peer declares of `plane`: subscribers in every build, whose
/// declarations the engine reads for its publishers' write filters, queryables with a querier or a
/// queryable (`query`, `queryable`), which read a peer's queryable declarations, and tokens with
/// the liveliness plane, which reads a peer's token declarations. A watch of a plane the build does
/// not hear is refused by name: the build holds no table of that plane to tell it from.
pub(super) const fn hears(plane: DeclPlane) -> bool {
    match plane {
        DeclPlane::Subscribers => true,
        DeclPlane::Queryables => cfg!(any(feature = "query", feature = "queryable")),
        DeclPlane::Tokens => cfg!(feature = "liveliness"),
    }
}

/// Whether `watch` is told `kind` of `plane` on `keyexpr`: a declaration or a retraction of its
/// own kind on a key its own admits, and the end of a peer's initial declarations whatever its
/// kind. A retraction is judged by the key its declaration was made on, which the peer's table
/// names, so a keyed watch is told the retraction of each declaration it was told.
fn reaches(kind: DeclEventKind, plane: DeclPlane, keyexpr: &str, watch: &Watch) -> bool {
    match kind {
        DeclEventKind::Declared | DeclEventKind::Initial | DeclEventKind::Undeclared => {
            plane == watch.plane && admits(&watch.key, keyexpr)
        }
        DeclEventKind::Synced => true,
        DeclEventKind::Lost => false,
    }
}

/// Whether a watch that holds `key` is told of `keyexpr`, as the port says
/// ([`DeclWatchKey::admits_known`]).
fn admits(key: &Option<WatchedKey>, keyexpr: &str) -> bool {
    key.as_ref().is_none_or(|held| {
        DeclWatchKey {
            keyexpr: Some(&held.text),
        }
        .admits_known(held.facts, keyexpr)
    })
}

/// The event in the port's words, borrowed for the sink's call.
fn port_event(event: DeclEvent<'_>) -> DeclWatchEvent<'_> {
    match event.kind {
        DeclEventKind::Declared => DeclWatchEvent::Declared {
            id: event.id,
            keyexpr: event.keyexpr,
            peer: event.peer,
            phase: DeclPhase::Live,
        },
        DeclEventKind::Initial => DeclWatchEvent::Declared {
            id: event.id,
            keyexpr: event.keyexpr,
            peer: event.peer,
            phase: DeclPhase::Initial,
        },
        DeclEventKind::Undeclared => DeclWatchEvent::Undeclared {
            id: event.id,
            keyexpr: event.keyexpr,
            peer: event.peer,
        },
        DeclEventKind::Synced => DeclWatchEvent::Synced { peer: event.peer },
        DeclEventKind::Lost => DeclWatchEvent::Lost { count: event.id },
    }
}

/// The loss of `count` events, which names no declaration and no peer.
#[cfg(all(test, not(feature = "c-library-form")))]
fn lost(count: u64) -> DeclEvent<'static> {
    DeclEvent {
        kind: DeclEventKind::Lost,
        id: count,
        keyexpr: "",
        peer: None,
    }
}

/// The peer an event is told as: the zid the link's handshake gave, in a build with
/// `remote-declaration-watch`, and no one without it, whose events name no peer.
pub(super) fn named(peer: impl FnOnce() -> Option<SessionZid>) -> Option<SessionZid> {
    #[cfg(feature = "remote-declaration-watch")]
    {
        peer()
    }
    #[cfg(not(feature = "remote-declaration-watch"))]
    {
        let _ = peer;
        None
    }
}

/// The sink of a watch as its row keeps it: out of the cell while a call of it runs, and gone once
/// the watch is undeclared or the session closed.
struct Slot<W> {
    sink: Option<W>,
    gone: bool,
    /// Set as the watch goes while its sink is out for a call an undeclarer waits for: the call
    /// hands the sink back to the cell as it returns, for the undeclarer to let go of ([`Gone`]).
    joined: bool,
}

impl<W> Default for Slot<W> {
    fn default() -> Self {
        Self {
            sink: None,
            gone: false,
            joined: false,
        }
    }
}

/// What a watch that went leaves its undeclarer, or the close, to let go of with no lock held: its
/// sink, or, while a call of it runs on another thread, the cell the call hands the sink back to.
#[must_use = "a watch that went is let go of, or its sink outlives its undeclare"]
pub(super) struct Gone<W> {
    sink: Option<W>,
    /// The cell of a sink out for a call the undeclarer waits for, held so the row takes no other
    /// watch until the sink is let go of.
    joined: Option<CellHold<W>>,
}

impl<W> Gone<W> {
    /// Let go of the watch's sink here, after the call that has it out returns when the
    /// undeclarer waits for it: `join` returns once what it is handed answers `false`, asked
    /// again as the engine is told the call handed the sink back. The undeclare returns after its
    /// sink's last call and its drop, as zenoh-pico's undeclaration waits for its closure's
    /// dropper (`_z_sync_group_wait`).
    pub(super) fn let_go(self, join: impl FnOnce(&mut dyn FnMut() -> bool)) {
        drop(self.sink);
        if let Some(cell) = self.joined {
            join(&mut || lock(&cell.slot).sink.is_none());
            let sink = lock(&cell.slot).sink.take();
            drop(sink);
        }
    }
}

/// Mark the watch whose sink lies in `cell` gone: its sink is taken, or, while a call has it out,
/// the call is waited for when the undeclarer `joins` (said in the cell, which the call reads as
/// it returns), and otherwise left to let the sink go itself.
fn leave<W>(cell: &Cell<W>, joins: bool) -> Gone<W> {
    let mut slot = lock(&cell.slot);
    slot.gone = true;
    let sink = slot.sink.take();
    let joined = sink.is_none() && joins;
    slot.joined = joined;
    drop(slot);
    Gone {
        sink,
        joined: joined.then(|| CellHold::of(cell)),
    }
}

/// Where a watch's sink lies for the calls owed it, and how many holds of it are out
/// ([`CellHold`]): each call owed and each undeclarer that waits for one holds it, so the row
/// takes no other watch until they let go. One cell for each row, made where it stays when the
/// session opens, so a call allocates nothing.
struct Cell<W> {
    slot: Mutex<Slot<W>>,
    held: AtomicUsize,
}

impl<W> Cell<W> {
    /// Make the cell of a row that holds no watch at `at`, its lock made where it stays.
    ///
    /// # Safety
    /// `at` is valid for writes of a cell and aligned for it, nothing else reaches it, and the
    /// cell is not moved from it until it is dropped there.
    unsafe fn init_at(at: NonNull<Self>) {
        let at = at.as_ptr();
        // SAFETY: the caller's contract; each field is written once, the lock where it stays.
        unsafe {
            os::mutex_in(NonNull::new_unchecked(addr_of_mut!((*at).slot)), |slot| {
                slot.write(Slot::default())
            });
            addr_of_mut!((*at).held).write(AtomicUsize::new(0));
        }
    }
}

/// A hold of a row's cell, let go of as it drops: what keeps the row from another watch while a
/// call of the last one, or an undeclarer that waits for it, is still out
/// ([`is_free`]). It counts nothing of the watches' memory: the cell lies in the session's
/// watches, whose owner outlives every hold, as a hold lives within one call into the engine (a
/// call handed and ended in one hand-out, a sink let go of by the undeclare or the close that took
/// it, before it returns).
struct CellHold<W> {
    cell: NonNull<Cell<W>>,
}

impl<W> CellHold<W> {
    /// A hold of `cell`: taken under the table's lock, as every hold is, so a row read as free
    /// under it stays free.
    fn of(cell: &Cell<W>) -> Self {
        cell.held.fetch_add(1, Ordering::Relaxed);
        Self {
            cell: NonNull::from(cell),
        }
    }
}

impl<W> core::ops::Deref for CellHold<W> {
    type Target = Cell<W>;

    fn deref(&self) -> &Cell<W> {
        // SAFETY: the cell lies in the session's watches, which stay where they are until their
        // owner drops them, after every hold (the type's documentation); only shared references
        // to it are made.
        unsafe { self.cell.as_ref() }
    }
}

impl<W> Drop for CellHold<W> {
    fn drop(&mut self) {
        // Released, so a row read as free after it sees what the hold did to the cell.
        self.held.fetch_sub(1, Ordering::Release);
    }
}

// SAFETY: a hold reaches the cell through shared references alone, its slot under its lock and its
// count atomically, from whichever thread the call is handed on.
unsafe impl<W: Send> Send for CellHold<W> {}
// SAFETY: as `Send`.
unsafe impl<W: Send> Sync for CellHold<W> {}

/// A call of a watch's sink, which the delivery after a record owes (`DeclWatches::next_call`): a
/// count of the cell of the watch's row, which keeps the row from another watch until the call
/// ends. Begun under the session's lock as an event reaches the watch, made with no
/// lock held.
#[must_use = "a call is ended, or its row is never let go of"]
pub(crate) struct WatchCall<W> {
    cell: CellHold<W>,
}

impl<W: DeclWatchCallback> WatchCall<W> {
    /// A call of the watch whose sink lies in `cell`.
    fn begun(cell: &Cell<W>) -> Self {
        Self {
            cell: CellHold::of(cell),
        }
    }

    /// Hand `event` to the watch's sink, taken out of its cell for the call and put back after
    /// it, or let go of here when the watch went during the call with no one waiting for it (an
    /// undeclare from inside it, or a close made inside a callback). A watch undeclared before is
    /// handed nothing. No lock is held while the sink runs, so it may reach back into the session.
    /// Whether the sink was handed back to an undeclarer that waits for the call, which the caller
    /// tells with no lock held.
    #[must_use = "an undeclarer the sink was handed back to is told"]
    pub(crate) fn hand(&self, event: DeclEvent<'_>) -> bool {
        let taken = {
            let mut slot = lock(&self.cell.slot);
            if slot.gone {
                None
            } else {
                slot.sink.take()
            }
        };
        let Some(sink) = taken else {
            return false;
        };
        sink.hand(port_event(event));
        let mut slot = lock(&self.cell.slot);
        if slot.gone && !slot.joined {
            drop(slot);
            drop(sink);
            return false;
        }
        slot.sink = Some(sink);
        slot.gone
    }

    /// End the call: the hold of the cell goes with it. No row of the session's tables waits on
    /// it, so the session's walk of them is never owed one (`false`).
    pub(crate) fn end(self) -> bool {
        drop(self);
        false
    }
}

/// The key a watch is narrowed to, as the session's store of keys keeps it: a block of the
/// session's key arena. The row holds a count of it, not its bytes, so a watch costs the session's
/// keys what any key does and its row stays a few words. Let go of under the session's lock, as
/// every key of the store is: a watch leaves its row at its undeclare and at the close, both under
/// it.
type WatchKeyText = KeyRef;

/// A watch's key as its row holds it, with what its text is, read once as the watch is declared.
struct WatchedKey {
    text: WatchKeyText,
    facts: KeyFacts,
}

// SAFETY: the key's block and its count lie in the session's store of keys, which only a holder of
// the session's lock touches. A row's key is made, read and let go of only by a holder of that lock
// (`DeclWatches::add`, the observers a frame's dispatch tells, the catch-up and the deliveries after
// it, `DeclWatches::undeclare` and `DeclWatches::close`) and is never cloned, so the table moved to,
// or shared with, another thread never has two threads touch the key at once.
unsafe impl Send for WatchedKey {}
// SAFETY: as `Send`.
unsafe impl Sync for WatchedKey {}

/// `text` kept in the session's store of keys, `None` when the store has no room for it.
fn kept_key(keys: &KeyStore, text: &str) -> Option<WatchedKey> {
    let kept = keys.key(text).ok()?;
    Some(WatchedKey {
        text: kept,
        facts: KeyFacts::of(text),
    })
}

/// One watch: the kind of entity it is of, the key it is narrowed to, what it lost, and whether it
/// is still owed what the peers held when it was declared.
struct Watch {
    id: DeclWatchId,
    plane: DeclPlane,
    /// The key a declaration must intersect to be told, `None` for every key.
    key: Option<WatchedKey>,
    /// The events the room had no place for since the watch was last told, told ahead of its next.
    lost: u64,
    /// Owed what the peers hold, told before any live event, which it is not told meanwhile.
    catching_up: bool,
    /// The declaration its catch-up told last, by its face and its id ([`next_held`]): what a
    /// catch-up told in parts goes on from, [`UNREAD`] before its first.
    read: (HeldFace, u64),
}

/// Where a catch-up stands before its first declaration: at the first place, on the face of no id.
/// An `Option` of the pair is a word wider than the pair, which has no spare value for `None`.
const UNREAD: (HeldFace, u64) = (HeldFace::new(0, FaceId::MAX), 0);

/// A row: the watch it holds, if any, and the cell its sink lies in. The watch is the table's,
/// reached with its lock held ([`Held`]); the cell lies outside the lock, as a call of the watch
/// holds it past the lock, where the `&mut` of the table each hold of the lock makes would claim
/// a cell inside it as its alone.
struct Row<W> {
    watch: UnsafeCell<Option<Watch>>,
    cell: Cell<W>,
}

// SAFETY: a row's watch is read and written only with its table's lock held (`Held`), so by one
// thread at a time; its cell is shared as a `Cell` is.
unsafe impl<W> Sync for Row<W>
where
    Cell<W>: Sync,
    Option<Watch>: Send,
{
}

/// Whether a new watch may take a row that holds `watch` and whose sink lies in `cell`: it holds
/// none, and no call of the last one is owed nor waited for, each of which holds the cell. Holds
/// are taken under the table's lock alone, so one read as none stays none.
fn is_free<W>(watch: &Option<Watch>, cell: &Cell<W>) -> bool {
    watch.is_none() && cell.held.load(Ordering::Acquire) == 0
}

/// The token of a table's lock: a field of the table alone, so a hold of the lock is the one way
/// to it, and through it to the rows' watches ([`DeclWatches::each`]).
struct Held {
    /// How many of the rows are made, from the first: a row is made as the first watch takes it, so
    /// a session no program watches writes none of them.
    made: u16,
}

// Counted in the bytes the table's flag leaves.
const _: () = assert!(Table::ROWS <= u16::MAX as usize);

/// The observers installed in the application layer for one kind of entity, by the ids that
/// remove them again.
struct Observers {
    plane: DeclPlane,
    declared: u64,
    undeclared: u64,
}

/// The observers installed for each kind of entity a watch may be of, one pair a kind.
#[derive(Default)]
struct PlaneObservers {
    subscribers: Option<Observers>,
    queryables: Option<Observers>,
    tokens: Option<Observers>,
}

impl PlaneObservers {
    /// The pair of `plane`, when installed.
    fn of(&mut self, plane: DeclPlane) -> &mut Option<Observers> {
        match plane {
            DeclPlane::Subscribers => &mut self.subscribers,
            DeclPlane::Queryables => &mut self.queryables,
            DeclPlane::Tokens => &mut self.tokens,
        }
    }

    /// Whether no kind has its pair installed.
    #[cfg(all(
        test,
        not(feature = "c-library-form"),
        not(any(feature = "query", feature = "queryable"))
    ))]
    fn is_empty(&self) -> bool {
        self.subscribers.is_none() && self.queryables.is_none() && self.tokens.is_none()
    }
}

/// The link whose frame is dispatched now, which the events its observers are told come from.
#[derive(Clone, Copy)]
struct Hearing {
    peer: Option<SessionZid>,
}

/// The watches and the observers they are told through.
struct Table {
    /// The way to the rows' watches ([`DeclWatches::each`]), of which the session's limit admits
    /// the first `most`.
    held: Held,
    most: usize,
    observers: PlaneObservers,
    /// The number the last watch was given within its session ([`WATCH_NUMBER_BITS`]).
    next_id: DeclWatchId,
    /// The floor the session's tables were seeded at, which names the session among those its
    /// engine's row held: the bits of a watch's id above its number ([`DeclWatches::seed`]).
    session: u32,
    /// The link being dispatched, while one is; none while a group's frame is.
    hearing: Option<Hearing>,
    /// What the dispatch of the last record held for the watches, until the delivery after it
    /// hands it out.
    room: Room,
    /// A caller hands the watches' calls out now (`DeclWatches::tell`).
    telling: bool,
}

/// The bits of a watch's id its number within its session takes; the session's floor lies above
/// them, so a watch of a session its engine's row held before names none of a later one's, as an
/// entity's word does (`SessionTables::entity_word`).
const WATCH_NUMBER_BITS: u32 = 30;
// A floor and a number under the two bits a port's row of a watch keeps as its tag
// (`EntityRow::of_decl_watch`).
const _: () = assert!(u32::BITS + WATCH_NUMBER_BITS <= 62);

/// The rows of a table: a place for each watch the build holds at most.
type WatchRows<W> = [WatchPlace<W>; caps::MAX_DECL_WATCHES];

/// The place of a row, which holds one once a watch took it ([`Held::made`]).
struct WatchPlace<W>(UnsafeCell<MaybeUninit<Row<W>>>);

// SAFETY: a row is written in its place once, with the table's lock held and before the count of
// the rows made reaches it, and only a row below the count is read, so no reader is beside the
// write; the row itself is shared as a `Row` is.
unsafe impl<W> Sync for WatchPlace<W> where Row<W>: Sync {}

impl<W> WatchPlace<W> {
    /// The row of the place.
    ///
    /// # Safety
    /// The row was made here ([`Self::make`]).
    unsafe fn row(&self) -> &Row<W> {
        // SAFETY: the caller's contract; the row is never written whole again.
        unsafe { (*self.0.get()).assume_init_ref() }
    }

    /// Make a row that holds no watch here, its cell's lock where it stays.
    ///
    /// # Safety
    /// No row was made here, and nothing reads the place meanwhile. The place is not moved until
    /// the row is dropped in it.
    unsafe fn make(&self) {
        let row = self.0.get().cast::<Row<W>>();
        // SAFETY: the caller's contract; each field is written once, at its place in the row's.
        unsafe {
            addr_of_mut!((*row).watch).write(UnsafeCell::new(None));
            Cell::init_at(NonNull::new_unchecked(addr_of_mut!((*row).cell)));
        }
    }
}

/// The rows an array holds, read off its type.
const fn rows_of<T, const N: usize>(_: core::marker::PhantomData<[T; N]>) -> usize {
    N
}

impl Table {
    /// The rows the table holds ([`WatchRows`]).
    const ROWS: usize = rows_of(core::marker::PhantomData::<WatchRows<()>>);

    /// Make a table of no watch at `at`, `most` of whose rows hold one (all of them when `most`
    /// is more).
    ///
    /// # Safety
    /// `at` is valid for writes of a table and aligned for it, nothing else reaches it, and the
    /// table is not moved from it until it is dropped there.
    unsafe fn init_at(at: NonNull<Self>, most: usize) {
        let at = at.as_ptr();
        // SAFETY: the caller's contract; each field is written once.
        unsafe {
            addr_of_mut!((*at).held).write(Held { made: 0 });
            addr_of_mut!((*at).most).write(most.min(Self::ROWS));
            addr_of_mut!((*at).observers).write(PlaneObservers::default());
            addr_of_mut!((*at).next_id).write(0);
            addr_of_mut!((*at).session).write(0);
            addr_of_mut!((*at).hearing).write(None);
            addr_of_mut!((*at).room).write(Room::empty());
            addr_of_mut!((*at).telling).write(false);
        }
    }
}

/// The session's declaration watches: the table and the longest key a watch is taken on. Of the
/// build's size, they lie in the session's state in the image (`StatePlaces::decl_watches`),
/// made there once ([`Self::init_at`]) and never moved: the state owns them (a `Placed` owner),
/// so a link's dispatch is handed them, and the engine and the observers installed for them reach
/// them by handles that count nothing ([`PlacedRef`]), which neither outlives the owner's use.
pub(super) struct DeclWatches<W> {
    table: Mutex<Table>,
    /// A row for each watch the build holds at most, made as the first watch takes it
    /// ([`Held::made`]): its watch reached with the table's lock held, its cell outside the lock
    /// ([`Row`]).
    rows: WatchRows<W>,
    /// The longest key a watch is taken on, the session's `MAX_KEYEXPR_BYTES` as its limits hold
    /// it: a key no row of the session holds is refused before the table is locked.
    longest_key: Quota,
}

/// The hand-out of the watches' calls, claimed by one caller ([`DeclWatches::tell`]) and let go
/// of once nothing is owed ([`Self::goes_on`]), or as it drops, so a sink that unwinds lets it go
/// too.
pub(super) struct Telling<'a, W>(&'a DeclWatches<W>);

impl<W> Telling<'_, W> {
    /// The claim, kept while a watch is owed anything still, and let go of under the lock that
    /// found nothing owed: what a caller that found the hand-out taken left owed is handed out
    /// here, or was held after the let-go and is its own to hand.
    pub(super) fn goes_on(self) -> Option<Self> {
        let watches = self.0;
        let mut table = lock(&watches.table);
        if watches.owed(&table) {
            drop(table);
            return Some(self);
        }
        table.telling = false;
        drop(table);
        // Let go of above: its drop would let go of the claim another caller made since.
        core::mem::forget(self);
        None
    }
}

impl<W> DeclWatches<W> {
    /// The rows made, each watch read through `held`, the token of the table's lock, which is held
    /// for as long as the walk.
    fn each<'s: 't, 't>(
        &'s self,
        held: &'t Held,
    ) -> impl Iterator<Item = (&'t Option<Watch>, &'s Cell<W>)> + 't {
        self.rows.iter().take(usize::from(held.made)).map(
            |row| -> (&'t Option<Watch>, &'s Cell<W>) {
                // SAFETY: a row below the count was made and is let go of with the watches alone.
                let row = unsafe { row.row() };
                // SAFETY: the table's lock is held for `'t` (`Held`), and a write of a watch borrows
                // its token whole, so none is under way.
                (unsafe { &*row.watch.get() }, &row.cell)
            },
        )
    }

    /// Whether a watch of `table`, this one's, is owed anything ([`Self::owes`]).
    fn owed(&self, table: &Table) -> bool {
        table.room.len != 0
            || self
                .watches(&table.held)
                .any(|watch| watch.catching_up || watch.lost != 0)
    }

    /// The rows made, each watch written through `held`, the token of the table's lock, which is
    /// held for as long as the walk: borrowed whole, so the walk is the one way to any watch.
    fn each_mut<'s: 't, 't>(
        &'s self,
        held: &'t mut Held,
    ) -> impl Iterator<Item = (&'t mut Option<Watch>, &'s Cell<W>)> + 't {
        self.rows.iter().take(usize::from(held.made)).map(
            |row| -> (&'t mut Option<Watch>, &'s Cell<W>) {
                // SAFETY: as in `Self::each`.
                let row = unsafe { row.row() };
                // SAFETY: the table's lock is held for `'t` (`Held`), whose token the walk borrows
                // whole, and it hands each row's watch once.
                (unsafe { &mut *row.watch.get() }, &row.cell)
            },
        )
    }

    /// The row a new watch takes, of the first `most`: one made that is free ([`is_free`]), else
    /// the next, made now; `None` where each is held.
    fn free_row<'s: 't, 't>(
        &'s self,
        held: &'t mut Held,
        most: usize,
    ) -> Option<(&'t mut Option<Watch>, &'s Cell<W>)> {
        let made = usize::from(held.made);
        let at = self
            .each(held)
            .position(|(watch, cell)| is_free(watch, cell))
            .unwrap_or(made);
        if at == made {
            let place = self.rows.get(at).filter(|_| at < most)?;
            // SAFETY: the place is past the rows made, so none was made there, and every reader
            // stops at the count, read under the lock whose token is borrowed whole here. The
            // watches stay where they are until they drop.
            unsafe { place.make() };
            // At most the table's rows, which the count holds.
            held.made = held.made.saturating_add(1);
        }
        self.each_mut(held).nth(at)
    }

    /// The watches the table holds, read through `held` ([`Self::each`]).
    fn watches<'t>(&'t self, held: &'t Held) -> impl Iterator<Item = &'t Watch> + 't {
        self.each(held).filter_map(|(watch, _)| watch.as_ref())
    }
}

impl<W> Drop for DeclWatches<W> {
    /// The rows made go; a place none was made in holds nothing.
    fn drop(&mut self) {
        let made = usize::from(lock(&self.table).held.made);
        for place in self.rows.iter_mut().take(made) {
            // SAFETY: a row below the count was made in its place, and goes here alone.
            unsafe { place.0.get_mut().assume_init_drop() };
        }
    }
}

impl<W> Drop for Telling<'_, W> {
    fn drop(&mut self) {
        lock(&self.0.table).telling = false;
    }
}

/// How many rows the session's value of a limit admits under the build's `CEILING`, the rows its
/// table is sized for. A limit past the build's is refused, as the open that lays the ABI's places
/// out refuses it.
fn rows_under<const CEILING: usize>(value: Quota) -> Result<usize, LendRefused> {
    value
        .lent_under(Quota::at_most(CEILING))
        .map_err(|_| LendRefused::OverCeiling {
            rows: value.most().unwrap_or(usize::MAX),
            ceiling: CEILING,
        })
}

/// What the peer of `tables` holds of `plane` now, each declaration handed to `each` with its id and
/// its key, in no order a caller may rely on. Tokens hold none, as the port says.
fn held_of(plane: DeclPlane, tables: &FaceRow, mut each: impl FnMut(u64, &str)) {
    match plane {
        DeclPlane::Subscribers => (tables.peer.remote_subscribers().iter_declared())
            .for_each(|(declared, keyexpr)| each(declared, keyexpr)),
        #[cfg(any(feature = "query", feature = "queryable"))]
        DeclPlane::Queryables => (tables.peer.remote_queryables().iter_declared())
            .for_each(|(declared, keyexpr)| each(declared, keyexpr)),
        // Refused before it is told anything ([`hears`]).
        #[cfg(not(any(feature = "query", feature = "queryable")))]
        DeclPlane::Queryables => {}
        DeclPlane::Tokens => {}
    }
}

/// One event as a watch is handed it, its key copied out of what the session holds, so it is
/// handed with no lock held.
pub(super) struct Told {
    kind: DeclEventKind,
    id: u64,
    peer: Option<SessionZid>,
    key: BoundedString<{ caps::MAX_KEYEXPR_BYTES }, Static>,
}

impl Default for Told {
    /// No event yet: where a delivery copies each event it hands.
    fn default() -> Self {
        Self {
            kind: DeclEventKind::Lost,
            id: 0,
            peer: None,
            key: BoundedString::new_static(),
        }
    }
}

impl Told {
    /// `kind` of the declaration `id` on `keyexpr`, from `peer`: whether its key fits, as
    /// every key the session holds does. One that does not leaves the event as it was.
    fn set(
        &mut self,
        kind: DeclEventKind,
        id: u64,
        keyexpr: &str,
        peer: Option<SessionZid>,
    ) -> bool {
        if keyexpr.len() > self.key.capacity() {
            return false;
        }
        self.key.clear();
        let fits = self.key.push_str(keyexpr).is_ok();
        self.kind = kind;
        self.id = id;
        self.peer = peer;
        fits
    }

    /// The event `heard` in the place of this one, its key's own bytes copied and no more.
    fn take_in(&mut self, heard: &Self) {
        // Its key fits, as this one's room is the same.
        let _ = self.set(heard.kind, heard.id, &heard.key, heard.peer);
    }

    /// The loss of `count` events, which names no declaration and no peer.
    fn set_lost(&mut self, count: u64) {
        self.kind = DeclEventKind::Lost;
        self.id = count;
        self.peer = None;
        self.key.clear();
    }

    /// The event, borrowed for the call.
    pub(super) fn event(&self) -> DeclEvent<'_> {
        DeclEvent {
            kind: self.kind,
            id: self.id,
            keyexpr: &self.key,
            peer: self.peer.as_deref(),
        }
    }
}

/// The rows of a table an event is still to be handed to, each at its place.
type Reached = [bool; Table::ROWS];

/// An event the dispatch held, and the rows whose watch it reached as it was heard: no watch is
/// asked of it again as it is handed out. A row's watch may have gone since, and a watch that took
/// the row is owed its catch-up while the room holds anything, by which it is told apart.
struct Heard {
    reached: Reached,
    told: Told,
}

/// The events the dispatch of one record held, in the order it held them.
struct Room {
    heard: [Heard; HEARD_EVENTS],
    len: usize,
}

impl Room {
    /// A room that holds no event.
    fn empty() -> Self {
        Self {
            heard: core::array::from_fn(|_| Heard {
                reached: [false; Table::ROWS],
                told: Told::default(),
            }),
            len: 0,
        }
    }

    /// Hold `kind` of the declaration `id` on `keyexpr` from `peer`, for the rows `reached`, after what
    /// the room holds: whether it took it, which it does not when full or for a key past its bytes.
    fn hold(
        &mut self,
        reached: Reached,
        kind: DeclEventKind,
        id: u64,
        keyexpr: &str,
        peer: Option<SessionZid>,
    ) -> bool {
        let Some(slot) = self.heard.get_mut(self.len) else {
            return false;
        };
        if !slot.told.set(kind, id, keyexpr, peer) {
            return false;
        }
        slot.reached = reached;
        self.len = self.len.saturating_add(1);
        true
    }

    /// The event handed out now, while the room holds one.
    fn first(&mut self) -> Option<&mut Heard> {
        self.heard.get_mut(..self.len)?.first_mut()
    }

    /// The first event was handed to every row it reached: the next is handed out from now on.
    fn handed(&mut self) {
        if let Some(held) = self.heard.get_mut(..self.len) {
            held.rotate_left(1);
        }
        self.len = self.len.saturating_sub(1);
    }

    /// Let go of every event the room holds.
    fn clear(&mut self) {
        self.len = 0;
    }
}

/// A declaration a catch-up found ([`next_held`]).
struct CaughtUp {
    /// The face whose peer holds it, and its id.
    read: (HeldFace, u64),
    /// Whether its key fits the place it was copied into.
    fits: bool,
    /// Whether the peers hold another the catch-up has not read, on whatever key.
    more: bool,
}

/// Copy into `told`, as its face's peer's, the declaration of `plane` a catch-up tells next: on the
/// first of `faces`, in the order of their places, whose peer holds one on a key `key` admits, that of
/// the lowest id above the last one told (`read`), as the walk of a token's history reads them
/// (`registry::next_known_token`). So a declaration that comes or goes between two calls moves no
/// other past the walk or before it. `None` where none is left.
fn next_held<'f, I>(
    plane: DeclPlane,
    key: &Option<WatchedKey>,
    faces: &impl Fn() -> I,
    (last, read): (HeldFace, u64),
    told: &mut Told,
) -> Option<CaughtUp>
where
    I: Iterator<Item = (HeldFace, &'f FaceRow, Option<SessionZid>)>,
{
    let mut found: Option<CaughtUp> = None;
    for (face, tables, peer) in faces() {
        if face.at() < last.at() {
            continue;
        }
        let after = (face == last).then_some(read);
        held_of(plane, tables, |id, keyexpr| {
            if after.is_some_and(|after| id <= after) {
                return;
            }
            let sooner = found
                .as_ref()
                .is_none_or(|found| found.read.0 == face && id < found.read.1);
            if sooner && admits(key, keyexpr) {
                found = Some(CaughtUp {
                    read: (face, id),
                    fits: told.set(DeclEventKind::Initial, id, keyexpr, peer),
                    more: found.is_some(),
                });
            } else if let Some(found) = found.as_mut().filter(|_| !sooner) {
                found.more = true;
            }
        });
    }
    found
}

/// Hold `kind` of `plane`, the declaration `id` on `keyexpr`, as an event of the link being
/// dispatched for the delivery after the record to hand to the watches it reaches; a group's is
/// held for no one. One the room has no place for is counted as lost for each watch it reaches.
/// A watch still owed its catch-up is reached by none.
fn heard<W>(
    watches: &DeclWatches<W>,
    kind: DeclEventKind,
    plane: DeclPlane,
    id: u64,
    keyexpr: &str,
) {
    let mut table = lock(&watches.table);
    let Some(Hearing { peer }) = table.hearing else {
        return;
    };
    let Table { held, room, .. } = &mut *table;
    let mut reached: Reached = [false; Table::ROWS];
    for ((watch, _), reached) in watches.each(held).zip(&mut reached) {
        *reached = (watch.as_ref())
            .is_some_and(|watch| !watch.catching_up && reaches(kind, plane, keyexpr, watch));
    }
    if !reached.contains(&true) || room.hold(reached, kind, id, keyexpr, peer) {
        return;
    }
    for ((watch, _), _) in (watches.each_mut(held).zip(reached)).filter(|(_, reached)| *reached) {
        if let Some(watch) = watch {
            watch.lost = watch.lost.saturating_add(1);
        }
    }
}

impl<W: DeclWatchCallback> DeclWatches<W> {
    /// How many watches the session's `MAX_DECL_WATCHES` admits under the build's: the rows of
    /// its table that may hold one. Refused past the build's, before anything is made.
    pub(super) fn rows(limits: &SessionLimits) -> Result<usize, LendRefused> {
        rows_under::<{ caps::MAX_DECL_WATCHES }>(limits.max_decl_watches())
    }

    /// Make the watches at `at`: no watch, and room for `watches` of them, at most the build's, on
    /// keys of `longest_key` bytes at most. Every lock is made where it stays
    /// (`os::mutex_place_in`): a kernel's lock may point at itself, so none is made in a frame and
    /// moved, and the table is written part by part where it lies.
    ///
    /// # Safety
    /// `at` is valid for writes of the watches and aligned for them, nothing else reaches it, and
    /// they are not moved from it until they are dropped there.
    pub(super) unsafe fn init_at(at: NonNull<Self>, watches: usize, longest_key: Quota) {
        let at = at.as_ptr();
        // SAFETY: the caller's contract; the table is written whole at the place its lock hands
        // back before the lock is taken, and each field is written once.
        unsafe {
            let table = os::mutex_place_in(NonNull::new_unchecked(addr_of_mut!((*at).table)));
            Table::init_at(table, watches);
            addr_of_mut!((*at).longest_key).write(longest_key);
        }
    }

    /// The watches as the observers installed for them hold them: a handle that counts nothing.
    fn handle(&self) -> PlacedRef<Self> {
        // SAFETY: the watches are made only where they stay (`Self::init_at`), reached through
        // their owner and its handles, and never by a `&mut`; an observer reads the handle only as
        // a frame of the session is dispatched, never in its drop, and is uninstalled by the
        // undeclare of the last watch of its kind or let go of with the session's application
        // tables, which the session's state holds as long as it holds the watches' owner.
        unsafe { PlacedRef::of_place(NonNull::from(self)) }
    }

    /// Watches made in a block of the test's that is never given back, so a handle of them, or a
    /// reference to a cell of theirs, lasts as long as the test.
    // Its readers are the tests below and the registry's tests of a session that keeps watches
    // beside a registry whose faces lie in spans, or with `std`, `liveliness` and `listen`.
    #[cfg(all(
        test,
        any(
            not(feature = "c-library-form"),
            wz_face_spans,
            all(feature = "std", feature = "liveliness", feature = "listen")
        )
    ))]
    pub(super) fn leaked(watches: usize, longest_key: Quota) -> &'static Self {
        let place = alloc::boxed::Box::leak(alloc::boxed::Box::new(
            core::mem::MaybeUninit::<Self>::uninit(),
        ));
        let at = NonNull::from(place).cast::<Self>();
        // SAFETY: the block is the test's alone, of the watches' layout, and never moved nor given
        // back; they are written whole before the reference is made.
        unsafe {
            Self::init_at(at, watches, longest_key);
            at.as_ref()
        }
    }

    /// Number the session's watches past those of every session its engine's row held before:
    /// `floor`, which its tables were seeded at, above each watch's number. Seeded before the
    /// session declares any.
    #[cfg(any(feature = "engine-rows", test))]
    pub(super) fn seed(&self, floor: u32) {
        let mut table = lock(&self.table);
        debug_assert!(
            table.next_id == 0,
            "a watch declared before its session was seeded"
        );
        table.session = floor;
    }

    /// Whether `id` names a watch of a session its engine's row held before this one, which a
    /// close took with it, as an entity's word of one does (`StaleWord::EarlierSession`).
    pub(super) fn of_earlier_session(&self, id: DeclWatchId) -> bool {
        id >> WATCH_NUMBER_BITS < DeclWatchId::from(lock(&self.table).session)
    }

    /// A watch of `plane` on a key `key` admits told through `sink` from now on, owed first what
    /// the peers hold now ([`Self::owes`]): its id. The observers of `plane` are installed in
    /// `app` with the first watch of that kind. Refused, with `sink` handed back for the caller to let go of with
    /// no lock held, by [`Declined::TableFull`] when the session holds as many watches as its limit
    /// admits (a row a call of an undeclared watch is still owed on counts as held) or the
    /// application layer's list of observers is at its bound, by [`Declined::NotBuilt`] for a kind
    /// the build does not hear or for a keyed watch of tokens, whose retractions name no key (the
    /// liveliness plane keeps no table of a peer's tokens), by [`Declined::KeyTooLong`] for a key
    /// past the bytes of any the session holds, by [`Declined::TableFull`] too when `keys`, the
    /// session's store of keys the watch's key is kept in, has no room for it, and by
    /// [`Declined::NoEntityId`] once every id was handed out; nothing is installed then. The
    /// caller holds the session's lock, which guards `keys`.
    ///
    /// Whatever storage `P` the application's tables have: the session's registry holds them in
    /// rows its arena lent, while the lists of observers are the build's profile's in every
    /// observer. Whatever binding `K` they have, too, as long as its observers of retractions are
    /// the watches' own ([`WatchObserver`]) and its observers of declarations are made from them.
    pub(super) fn add<
        K: ObserverSinks<Declared: From<WatchObserver<W>>, Undeclared = WatchObserver<W>>,
        P: Storage,
        M: MatchingReport,
    >(
        &self,
        app: &mut SlotObserverOf<K, P, M>,
        plane: DeclPlane,
        key: DeclWatchKey<'_>,
        keys: &KeyStore,
        sink: W,
    ) -> Result<DeclWatchId, (Declined, W)> {
        if key.keyexpr.is_some() && plane == DeclPlane::Tokens {
            return Err((Declined::NotBuilt, sink));
        }
        if key
            .keyexpr
            .is_some_and(|keyexpr| !self.longest_key.admits(keyexpr.len()))
        {
            return Err((Declined::KeyTooLong, sink));
        }
        let mut table = lock(&self.table);
        let Table {
            held,
            most,
            observers,
            next_id,
            session,
            ..
        } = &mut *table;
        let Some((free, cell)) = self.free_row(held, *most) else {
            return Err((Declined::TableFull, sink));
        };
        let Some(number) = next_id
            .checked_add(1)
            .filter(|number| number >> WATCH_NUMBER_BITS == 0)
        else {
            return Err((Declined::NoEntityId, sink));
        };
        let id = (DeclWatchId::from(*session) << WATCH_NUMBER_BITS) | number;
        // Taken before the observers are installed, so a store with no room installs nothing.
        let key = match key.keyexpr {
            None => None,
            Some(text) => match kept_key(keys, text) {
                Some(kept) => Some(kept),
                None => return Err((Declined::TableFull, sink)),
            },
        };
        let observers = observers.of(plane);
        if observers.is_none() {
            match install(app, plane, self.handle()) {
                Ok(installed) => *observers = Some(installed),
                Err(refused) => return Err((refused, sink)),
            }
        }
        *next_id = number;
        *lock(&cell.slot) = Slot {
            sink: Some(sink),
            gone: false,
            joined: false,
        };
        *free = Some(Watch {
            id,
            plane,
            key,
            lost: 0,
            catching_up: true,
            read: UNREAD,
        });
        Ok(id)
    }

    /// Whether a watch is owed anything: what the dispatch of the last record held, its catch-up,
    /// or the events the room had no place for. What a delivery asks once it has handed its record
    /// out.
    pub(super) fn owes(&self) -> bool {
        let table = lock(&self.table);
        // Read into a value before the guard goes, which a tail expression's temporaries outlive.
        let owed = self.owed(&table);
        drop(table);
        owed
    }

    /// Claim the hand-out of the watches' calls, which one caller makes at a time: a sink is out of
    /// its cell for its call, so a second caller would hand it nothing (`WatchCall::hand`), and two
    /// callers would tell one watch its events out of order. `None` where nothing is owed, and
    /// while another caller holds it, whether on another thread or below on this one's stack inside
    /// a sink: that caller hands out what is owed before it lets the claim go
    /// ([`Telling::goes_on`]).
    pub(super) fn tell(&self) -> Option<Telling<'_, W>> {
        let mut table = lock(&self.table);
        if table.telling || !self.owed(&table) {
            return None;
        }
        table.telling = true;
        drop(table);
        Some(Telling(self))
    }

    /// The next call a watch is owed ([`Self::next_call`]), the peers read off `faces`, the
    /// session's table of its faces: each face beside its row, a place with no link passed over,
    /// and a link in its handshake naming no peer yet, its facts coming with it up. The supervisor
    /// holds no face of its own.
    pub(super) fn next_call_on<C, L, Abi>(
        &self,
        faces: &super::FaceTable<super::FaceRec<C, L, Abi>>,
        told: &mut Told,
    ) -> Option<WatchCall<W>>
    where
        C: ClockSource + 'static,
        L: super::CoopLinks + 'static,
        Abi: EngineCallbacks,
    {
        let faces = move || {
            faces.placed().filter_map(move |(at, place)| {
                place.link.placed()?;
                let up = super::FaceRec::up(place).is_some();
                let peer = named(|| {
                    place
                        .facts
                        .get()
                        .filter(|_| up)
                        .and_then(|facts| facts.peer)
                });
                Some((HeldFace::new(at, place.id), &*place.row, peer))
            })
        };
        self.next_call(faces, told)
    }

    /// The next call a watch is owed, its event copied into `told` for the caller to hand with no
    /// lock held: first what the dispatch of the last record held, to each watch it reaches in the
    /// order the rows lie; then the losses, which came after all of it, as the room took no event
    /// once it was full and a key the session holds never passes its bytes; then, to each watch
    /// still owed its catch-up, the next declaration of its kind the peers of `faces` hold, the
    /// faces in the order of their places and each peer's by their ids ([`next_held`]), each named as its
    /// face's peer. `None` once nothing is owed.
    ///
    /// The room is handed out before any catch-up goes on, and a watch owed one is reached by none
    /// of it: what the room holds is in the tables the catch-up reads already. A record
    /// another thread's read dispatches between two calls of a catch-up moves the peers' tables under
    /// it: one it binds past the last id told is told by the catch-up, as the watch hears no event of
    /// it.
    pub(super) fn next_call<'f, I>(
        &self,
        faces: impl Fn() -> I,
        told: &mut Told,
    ) -> Option<WatchCall<W>>
    where
        I: Iterator<Item = (HeldFace, &'f FaceRow, Option<SessionZid>)>,
    {
        let mut table = lock(&self.table);
        let Table { held, room, .. } = &mut *table;
        while let Some(heard) = room.first() {
            let next =
                (self.each(held).zip(&mut heard.reached)).find_map(|((watch, cell), reached)| {
                    let owed = core::mem::take(reached)
                        && watch.as_ref().is_some_and(|watch| !watch.catching_up);
                    owed.then_some(cell)
                });
            if next.is_some() {
                told.take_in(&heard.told);
            }
            if !heard.reached.contains(&true) {
                room.handed();
            }
            if let Some(cell) = next {
                return Some(WatchCall::begun(cell));
            }
        }
        for (watch, cell) in self.each_mut(held) {
            if let Some(watch) = watch.as_mut().filter(|watch| watch.lost != 0) {
                told.set_lost(watch.lost);
                watch.lost = 0;
                return Some(WatchCall::begun(cell));
            }
        }
        for (watch, cell) in self.each_mut(held) {
            let Some(watch) = watch.as_mut().filter(|watch| watch.catching_up) else {
                continue;
            };
            while watch.catching_up {
                let caught = next_held(watch.plane, &watch.key, &faces, watch.read, told);
                watch.catching_up = caught.as_ref().is_some_and(|caught| caught.more);
                let Some(caught) = caught else {
                    break;
                };
                watch.read = caught.read;
                if caught.fits {
                    return Some(WatchCall::begun(cell));
                }
                // Told as a loss by the next call.
                watch.lost = watch.lost.saturating_add(1);
            }
        }
        None
    }

    /// Stop watch `id`: nothing more is told it, and the observers of its kind leave `app` with
    /// the last watch of that kind. What the caller lets go of with no lock held ([`Gone`]): its
    /// sink, or, while a call has it out, the call's end, waited for when the caller `joins`, and
    /// otherwise left to the calling thread, which lets the sink go as the call returns
    /// ([`WatchCall::hand`]). `None` when no watch is declared under `id`.
    pub(super) fn undeclare<
        K: ObserverSinks<Declared: From<WatchObserver<W>>, Undeclared = WatchObserver<W>>,
        P: Storage,
        M: MatchingReport,
    >(
        &self,
        app: &mut SlotObserverOf<K, P, M>,
        id: DeclWatchId,
        joins: bool,
    ) -> Option<Gone<W>> {
        let mut table = lock(&self.table);
        let (slot, cell) = self
            .each_mut(&mut table.held)
            .find(|(watch, _)| watch.as_ref().is_some_and(|watch| watch.id == id))?;
        let watch = slot.take()?;
        let gone = leave(cell, joins);
        if !self
            .watches(&table.held)
            .any(|held| held.plane == watch.plane)
        {
            if let Some(observers) = table.observers.of(watch.plane).take() {
                uninstall(app, observers);
            }
        }
        drop(table);
        Some(gone)
    }

    /// The session is closed: every watch goes, and a call of one still owed is handed nothing.
    /// What the caller lets go of with no lock held ([`Gone`]), each as an undeclare's that `joins`
    /// or not. The observers stay in the closed session's application layer, which dispatches
    /// nothing more.
    pub(super) fn close(&self, joins: bool) -> impl Iterator<Item = Gone<W>> {
        let mut table = lock(&self.table);
        table.hearing = None;
        table.room.clear();
        let gone: [Option<Gone<W>>; caps::MAX_DECL_WATCHES] = {
            let mut rows = self.each_mut(&mut table.held);
            core::array::from_fn(|_| {
                let (watch, cell) = rows.next()?;
                watch.take()?;
                Some(leave(cell, joins))
            })
        };
        drop(table);
        gone.into_iter().flatten()
    }

    /// The frame dispatched from now on is a link's, whose peer's zid `peer` reads: what its
    /// observers are told is held as that peer's events, until [`Self::heard_all`]. Read only when
    /// a watch is declared.
    pub(super) fn hear_link(&self, peer: impl FnOnce() -> Option<SessionZid>) {
        let mut table = lock(&self.table);
        let watched = self.watches(&table.held).next().is_some();
        table.hearing = watched.then(|| Hearing { peer: named(peer) });
    }

    /// The frame dispatched last is over: what the observers are told until the next link's is a
    /// group's, held for no one.
    pub(super) fn heard_all(&self) {
        lock(&self.table).hearing = None;
    }

    /// The face whose frame was just dispatched told that its peer ended its initial
    /// declarations.
    #[cfg(feature = "declarations-synced-event")]
    pub(super) fn heard_synced(&self) {
        heard(self, DeclEventKind::Synced, DeclPlane::Subscribers, 0, "");
    }
}

/// The observer the application layer tells what a peer declares and retracts of one plane, which
/// holds it for the watches: the plane and a handle of the watches, held in the row of the
/// observer list it is installed in, so installing a pair of them for a watch allocates nothing.
pub(super) struct WatchObserver<W> {
    plane: DeclPlane,
    watches: PlacedRef<DeclWatches<W>>,
}

// The arena's plan lays the observer lists out for the heap profile's boxed observers
// (`crate::arena`), so this observer takes no more room in a row, nor a stricter alignment.
const _: () = assert!(
    core::mem::size_of::<WatchObserver<core::convert::Infallible>>()
        <= core::mem::size_of::<BoxedDeclSink>()
        && core::mem::align_of::<WatchObserver<core::convert::Infallible>>()
            <= core::mem::align_of::<BoxedDeclSink>()
);

impl<W: DeclWatchCallback> DeclSink for WatchObserver<W> {
    type Own = ();

    fn on_declared(&mut self, decl: &dyn DeclView) {
        heard(
            &self.watches,
            DeclEventKind::Declared,
            self.plane,
            decl.id(),
            decl.keyexpr(),
        );
    }
}

impl<W: DeclWatchCallback> UndeclSink for WatchObserver<W> {
    // A retraction of a subscriber or a queryable names the key its declaration was made on, which
    // a keyed watch is judged by and the event carries.
    fn on_undeclared_of(&mut self, undecl: &dyn DeclView) {
        heard(
            &self.watches,
            DeclEventKind::Undeclared,
            self.plane,
            undecl.id(),
            undecl.keyexpr(),
        );
    }

    // A token's retraction, of which the liveliness plane keeps no table: no key.
    fn on_undeclared(&mut self, id: u64) {
        heard(&self.watches, DeclEventKind::Undeclared, self.plane, id, "");
    }
}

/// The observer that holds what a peer declares and retracts of `plane` for `watches`.
fn observer<W>(plane: DeclPlane, watches: PlacedRef<DeclWatches<W>>) -> WatchObserver<W> {
    WatchObserver { plane, watches }
}

/// Install in `app` the two observers of `plane`, both or neither.
fn install<
    W: DeclWatchCallback,
    K: ObserverSinks<Declared: From<WatchObserver<W>>, Undeclared = WatchObserver<W>>,
    P: Storage,
    M: MatchingReport,
>(
    app: &mut SlotObserverOf<K, P, M>,
    plane: DeclPlane,
    watches: PlacedRef<DeclWatches<W>>,
) -> Result<Observers, Declined> {
    let declared = observer(plane, watches);
    let undeclared = observer(plane, watches);
    let (declared, undeclared) = match plane {
        DeclPlane::Subscribers => {
            let tables = &mut app.remote_subscribers;
            let declared = tables
                .on_subscriber_declared_sink(declared.into())
                .map_err(|_| Declined::TableFull)?;
            match tables.on_subscriber_undeclared_sink(undeclared) {
                Ok(undeclared) => (declared, undeclared),
                Err(_) => {
                    tables.remove_subscriber_declared_sink(declared);
                    return Err(Declined::TableFull);
                }
            }
        }
        #[cfg(any(feature = "query", feature = "queryable"))]
        DeclPlane::Queryables => {
            let tables = &mut app.remote_queryables;
            let declared = tables
                .on_queryable_declared_sink(declared.into())
                .map_err(|_| Declined::TableFull)?;
            match tables.on_queryable_undeclared_sink(undeclared) {
                Ok(undeclared) => (declared, undeclared),
                Err(_) => {
                    tables.remove_queryable_declared_sink(declared);
                    return Err(Declined::TableFull);
                }
            }
        }
        #[cfg(not(any(feature = "query", feature = "queryable")))]
        DeclPlane::Queryables => return Err(Declined::NotBuilt),
        #[cfg(feature = "liveliness")]
        DeclPlane::Tokens => {
            let tables = &mut app.liveliness;
            let declared = tables
                .on_token_declared_sink(declared.into())
                .map_err(|_| Declined::TableFull)?;
            match tables.on_token_undeclared_sink(undeclared) {
                Ok(undeclared) => (declared, undeclared),
                Err(_) => {
                    tables.remove_token_declared_sink(declared);
                    return Err(Declined::TableFull);
                }
            }
        }
        #[cfg(not(feature = "liveliness"))]
        DeclPlane::Tokens => return Err(Declined::NotBuilt),
    };
    Ok(Observers {
        plane,
        declared,
        undeclared,
    })
}

/// Take the two observers `observers` names out of `app`.
fn uninstall<
    W: DeclWatchCallback,
    K: ObserverSinks<Declared: From<WatchObserver<W>>, Undeclared = WatchObserver<W>>,
    P: Storage,
    M: MatchingReport,
>(
    app: &mut SlotObserverOf<K, P, M>,
    observers: Observers,
) {
    match observers.plane {
        DeclPlane::Subscribers => {
            app.remote_subscribers
                .remove_subscriber_declared_sink(observers.declared);
            app.remote_subscribers
                .remove_subscriber_undeclared_sink(observers.undeclared);
        }
        #[cfg(any(feature = "query", feature = "queryable"))]
        DeclPlane::Queryables => {
            app.remote_queryables
                .remove_queryable_declared_sink(observers.declared);
            app.remote_queryables
                .remove_queryable_undeclared_sink(observers.undeclared);
        }
        #[cfg(not(any(feature = "query", feature = "queryable")))]
        DeclPlane::Queryables => {}
        #[cfg(feature = "liveliness")]
        DeclPlane::Tokens => {
            app.liveliness
                .remove_token_declared_sink(observers.declared);
            app.liveliness
                .remove_token_undeclared_sink(observers.undeclared);
        }
        #[cfg(not(feature = "liveliness"))]
        DeclPlane::Tokens => {}
    }
}

// The tests keep the application's tables in the heap profile's storage (`SlotObserverOf::new`),
// whose tables the C library's form refuses to build (`wz-session-core/heap-tables-refused`); the
// watches are generic over the tables' policy, and `src/tests/decl_watch.rs` reaches them through
// the engine's own tables.
#[cfg(all(test, not(feature = "c-library-form")))]
mod tests {
    use super::*;
    use alloc::sync::Arc;
    use wz_capi_port::DeclWatchSink;

    /// The watches of the port's sink, which every test hands.
    type Watches = DeclWatches<DeclWatchSink>;
    /// A store of keys for the watches' keys: a key arena of its own.
    fn keys() -> KeyStore {
        let bytes = wz_session_core::key_arena::KeySpace::span_bytes(256).expect("a small arena");
        crate::arena::leaked_arena(bytes)
            .lend_keys(256, SessionLimits::defaults().max_keyexpr_bytes_held())
            .expect("the arena holds the key arena")
    }

    use wz_session_core::decl_sink::BorrowedDecl;

    use super::super::registry::CoopSinks;

    /// The application's tables as this engine binds them, in the heap profile's storage: its
    /// observers are made from the watches' own ([`WatchObserver`]), as the registry's are.
    type SlotObserver = SlotObserverOf<CoopSinks<wz_capi_port::PortCallbacks>>;

    const PEER: [u8; 4] = [0xc3; 4];

    /// A sink that records each event it is told, as the port's event prints.
    fn recording() -> (DeclWatchSink, Arc<Mutex<Vec<String>>>) {
        let log = Arc::new(Mutex::new(Vec::new()));
        let into = Arc::clone(&log);
        let sink = DeclWatchSink::shared(move |event: DeclWatchEvent<'_>| {
            lock(&into).push(format!("{event:?}"));
        });
        (sink, log)
    }

    /// The print of `event`, as a recording sink keeps it.
    fn printed(event: DeclWatchEvent<'_>) -> String {
        format!("{event:?}")
    }

    /// The longest key a session of the build's own limits holds.
    fn longest() -> Quota {
        SessionLimits::defaults().max_keyexpr_bytes()
    }

    /// No watch, and room for `rows` of them, at most the build's.
    fn watches_of(rows: usize) -> &'static Watches {
        Watches::leaked(rows, longest())
    }

    /// The watches the session's `limits` admit.
    fn under(limits: &SessionLimits) -> Result<&'static Watches, LendRefused> {
        Watches::rows(limits).map(|rows| Watches::leaked(rows, limits.max_keyexpr_bytes()))
    }

    /// Hand out every call the watches are owed now, as the delivery after a record does: how
    /// many calls were made.
    fn hand_all(watches: &Watches) -> usize {
        let mut told = Told::default();
        let mut calls: usize = 0;
        while let Some(call) = watches.next_call(no_faces, &mut told) {
            assert!(!call.hand(told.event()), "no undeclarer waits here");
            call.end();
            calls = calls.saturating_add(1);
        }
        calls
    }

    /// No face: a session whose link is not up yet.
    fn no_faces() -> core::iter::Empty<(HeldFace, &'static FaceRow, Option<SessionZid>)> {
        core::iter::empty()
    }

    /// Watch `plane` through `sink` in a table with room for it, caught up on no face.
    fn added<
        K: ObserverSinks<
            Declared: From<WatchObserver<DeclWatchSink>>,
            Undeclared = WatchObserver<DeclWatchSink>,
        >,
        P: Storage,
        M: MatchingReport,
    >(
        watches: &Watches,
        app: &mut SlotObserverOf<K, P, M>,
        plane: DeclPlane,
        sink: DeclWatchSink,
    ) -> DeclWatchId {
        added_on(watches, app, plane, DeclWatchKey::default(), sink)
    }

    /// Watch `plane` on `key` through `sink` in a table with room for it, caught up on no face.
    fn added_on<
        K: ObserverSinks<
            Declared: From<WatchObserver<DeclWatchSink>>,
            Undeclared = WatchObserver<DeclWatchSink>,
        >,
        P: Storage,
        M: MatchingReport,
    >(
        watches: &Watches,
        app: &mut SlotObserverOf<K, P, M>,
        plane: DeclPlane,
        key: DeclWatchKey<'_>,
        sink: DeclWatchSink,
    ) -> DeclWatchId {
        let id = match watches.add(app, plane, key, &keys(), sink) {
            Ok(id) => id,
            Err((refused, _)) => panic!("a table with room refused the watch: {refused:?}"),
        };
        hand_all(watches);
        id
    }

    /// The declaration `id` of `plane` on `keyexpr`, told as an observer is told it.
    fn declared(watches: &Watches, plane: DeclPlane, id: u64, keyexpr: &str) {
        observer(plane, watches.handle()).on_declared(&BorrowedDecl {
            id,
            keyexpr,
            held: None,
        });
    }

    /// The undeclaration of `id` of a subscriber, told as an observer is told it.
    fn undeclared(watches: &Watches, id: u64) {
        observer(DeclPlane::Subscribers, watches.handle()).on_undeclared(id);
    }

    /// The undeclaration of the subscriber `id` declared on `keyexpr`, told as the peer's table
    /// of subscribers tells it.
    fn retracted(watches: &Watches, id: u64, keyexpr: &str) {
        observer(DeclPlane::Subscribers, watches.handle()).on_undeclared_of(&BorrowedDecl {
            id,
            keyexpr,
            held: None,
        });
    }

    /// The events a keyed watch and a watch of every key beside it are told of a declaration and
    /// its retraction on `keyexpr`, printed.
    fn told_of(id: u64, keyexpr: &str) -> [String; 2] {
        [
            printed(DeclWatchEvent::Declared {
                id,
                keyexpr,
                peer: None,
                phase: DeclPhase::Live,
            }),
            printed(DeclWatchEvent::Undeclared {
                id,
                keyexpr,
                peer: None,
            }),
        ]
    }

    /// A session's open makes no row of its watches: the first watch to take a row makes it, one
    /// after it takes a row left free before a row is made, and no more are made than the session's
    /// limit admits. Turned red by rows made with the watches, by a watch that makes a row beside a
    /// free one, or by one that makes a row past the limit.
    #[test]
    fn a_row_is_made_by_the_watch_that_first_takes_it() {
        let made = |watches: &Watches| lock(&watches.table).held.made;
        let watches = watches_of(1);
        let mut app = SlotObserver::new();
        assert_eq!(made(watches), 0, "none by the open");
        assert!(!watches.owes(), "and none read");
        let first = added(watches, &mut app, DeclPlane::Subscribers, recording().0);
        assert_eq!(made(watches), 1);
        let refused = watches.add(
            &mut app,
            DeclPlane::Subscribers,
            DeclWatchKey::default(),
            &keys(),
            recording().0,
        );
        assert!(matches!(refused, Err((Declined::TableFull, _))));
        assert_eq!(made(watches), 1, "none past the limit");
        assert!(watches.undeclare(&mut app, first, false).is_some());
        added(watches, &mut app, DeclPlane::Subscribers, recording().0);
        assert_eq!(made(watches), 1, "the row left free");
    }

    /// Watches dropped with one still standing let go of its sink with the row it holds. Turned red
    /// by rows that go without what they hold.
    #[test]
    fn watches_that_drop_let_go_of_the_rows_made() {
        let mut place = std::boxed::Box::new(MaybeUninit::<Watches>::uninit());
        let at = NonNull::from(&mut *place).cast::<Watches>();
        // SAFETY: the box's place is the watches' alone, which are written whole here, stay in it,
        // and are dropped below, once.
        let watches = unsafe {
            Watches::init_at(at, caps::MAX_DECL_WATCHES, longest());
            at.as_ref()
        };
        let mut app = SlotObserver::new();
        let (sink, log) = recording();
        added(watches, &mut app, DeclPlane::Subscribers, sink);
        assert_eq!(Arc::strong_count(&log), 2, "the row holds the sink");
        drop(app);
        // SAFETY: as above; nothing reaches the watches after it.
        unsafe { core::ptr::drop_in_place(at.as_ptr()) };
        assert_eq!(Arc::strong_count(&log), 1);
    }

    /// A watch narrowed to a key is told a declaration and its retraction on a key that intersects
    /// its own, the retraction judged by the key the peer's table names, and none of another key;
    /// a watch of every key beside it is told both. Turned red by a key not judged, or a
    /// retraction told with no key.
    #[test]
    fn a_keyed_watch_is_told_only_what_intersects_its_key_for_the_read() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        let (keyed, keyed_log) = recording();
        let (every, every_log) = recording();
        let narrowed = DeclWatchKey {
            keyexpr: Some("demo/k/*"),
        };
        added_on(watches, &mut app, DeclPlane::Subscribers, narrowed, keyed);
        added(watches, &mut app, DeclPlane::Subscribers, every);
        for (id, keyexpr) in [(1, "demo/k/a"), (2, "other/a")] {
            watches.hear_link(|| None);
            declared(watches, DeclPlane::Subscribers, id, keyexpr);
            retracted(watches, id, keyexpr);
            watches.heard_all();
            hand_all(watches);
        }
        assert_eq!(*lock(&keyed_log), told_of(1, "demo/k/a"));
        let every_told: Vec<String> = told_of(1, "demo/k/a")
            .into_iter()
            .chain(told_of(2, "other/a"))
            .collect();
        assert_eq!(*lock(&every_log), every_told);
    }

    /// An event is handed to the watches it reached as it was heard and to no other, each once, with
    /// two of them held and their watches told apart. Turned red by a room that keeps one event's rows
    /// for another's, or lets an event go before its last watch was handed it.
    #[test]
    fn each_event_of_the_room_goes_to_the_watches_it_reached() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        let mut log_of = |keyexpr| {
            let (sink, log) = recording();
            let key = DeclWatchKey { keyexpr };
            added_on(watches, &mut app, DeclPlane::Subscribers, key, sink);
            log
        };
        let (a, b, every) = (log_of(Some("demo/a")), log_of(Some("demo/b")), log_of(None));
        watches.hear_link(|| None);
        declared(watches, DeclPlane::Subscribers, 1, "demo/b");
        retracted(watches, 2, "demo/a");
        watches.heard_all();
        assert_eq!(hand_all(watches), 4, "two watches for each event");
        let [declared_b, _] = told_of(1, "demo/b");
        let [_, retracted_a] = told_of(2, "demo/a");
        assert_eq!(*lock(&b), core::slice::from_ref(&declared_b));
        assert_eq!(*lock(&a), core::slice::from_ref(&retracted_a));
        assert_eq!(*lock(&every), [declared_b, retracted_a]);
        assert!(!watches.owes());
    }

    /// A keyed watch of tokens is refused by name and a key past the session's bytes as too
    /// long, each sink handed back and nothing installed; a watch of tokens with no key is taken.
    /// Turned red by a keyed token watch taken, which no retraction could reach.
    #[cfg(feature = "liveliness")]
    #[test]
    fn a_keyed_watch_is_refused_where_no_retraction_is_keyed() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        let (sink, _) = recording();
        let keyed = DeclWatchKey {
            keyexpr: Some("demo/**"),
        };
        let Err((refused, sink)) = watches.add(&mut app, DeclPlane::Tokens, keyed, &keys(), sink)
        else {
            panic!("a keyed watch of tokens was taken");
        };
        assert_eq!(refused, Declined::NotBuilt);
        let too_long = "a".repeat(caps::MAX_KEYEXPR_BYTES + 1);
        let long = DeclWatchKey {
            keyexpr: Some(&too_long),
        };
        let Err((refused, sink)) =
            watches.add(&mut app, DeclPlane::Subscribers, long, &keys(), sink)
        else {
            panic!("a key past the session's bytes was taken");
        };
        assert_eq!(refused, Declined::KeyTooLong);
        assert!(!watches.owes(), "nothing installed");
        assert!(watches
            .add(
                &mut app,
                DeclPlane::Tokens,
                DeclWatchKey::default(),
                &keys(),
                sink
            )
            .is_ok());
    }

    /// The cell of the one watch `watches` holds.
    fn watch_cell(watches: &'static Watches) -> &'static Cell<DeclWatchSink> {
        let table = lock(&watches.table);
        let (_, cell) = watches
            .each(&table.held)
            .find(|(watch, _)| watch.is_some())
            .expect("the watch's row");
        cell
    }

    /// A sink is out of its cell for its call: a watch undeclared then hands the undeclare no
    /// sink, and the call lets go of the sink as it returns, since the watch went.
    #[test]
    fn a_watch_undeclared_during_its_call_leaves_its_sink_with_the_caller() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        let (sink, log) = recording();
        let id = added(watches, &mut app, DeclPlane::Subscribers, sink);
        let cell = watch_cell(watches);
        let out = lock(&cell.slot)
            .sink
            .take()
            .expect("the sink is in its cell");
        let gone = watches
            .undeclare(&mut app, id, false)
            .expect("the watch is found");
        assert!(
            gone.sink.is_none() && gone.joined.is_none(),
            "its sink is out for a call, which no undeclarer waits for"
        );
        lock(&cell.slot).sink = Some(out);

        // A call that finds its watch gone hands nothing; one whose watch goes during the call
        // lets go of the sink as it returns.
        let call = WatchCall::begun(cell);
        assert!(!call.hand(lost(1)), "nothing handed back");
        assert!(lock(&log).is_empty(), "a gone watch is handed nothing");
        assert!(!call.end());

        let inner = cell;
        let (went, went_log) = {
            let log = Arc::new(Mutex::new(Vec::new()));
            let into = Arc::clone(&log);
            let sink = DeclWatchSink::shared(move |_: DeclWatchEvent<'_>| {
                let mut slot = lock(&inner.slot);
                lock(&into).push(slot.sink.is_none());
                slot.gone = true;
            });
            (sink, log)
        };
        *lock(&cell.slot) = Slot {
            sink: Some(went),
            gone: false,
            joined: false,
        };
        let call = WatchCall::begun(cell);
        assert!(!call.hand(lost(2)), "no undeclarer waits for it");
        assert_eq!(
            *lock(&went_log),
            [true],
            "the sink was out of its cell for the call"
        );
        assert!(lock(&cell.slot).sink.is_none(), "the caller let go of it");
        assert!(!call.end());
        assert_eq!(
            cell.held.load(Ordering::Acquire),
            0,
            "the sink and the calls let the cell go"
        );
    }

    /// A sink out for its call when its watch goes, with an undeclarer that waits for the call, is
    /// handed back to its cell as the call returns, the caller told so, and the undeclarer lets it
    /// go after the call, itself. Turned red by a call that lets the sink go itself while an
    /// undeclarer waits (the undeclare then returns before the drop), by one that tells no one,
    /// or by an undeclare that leaves the undeclarer nothing to wait on.
    #[test]
    fn a_watch_undeclared_during_its_call_by_a_joiner_is_handed_back_to_it() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        let (sink, _log) = recording();
        let id = added(watches, &mut app, DeclPlane::Subscribers, sink);
        let cell = watch_cell(watches);
        let out = lock(&cell.slot)
            .sink
            .take()
            .expect("the sink is in its cell");
        let gone = watches
            .undeclare(&mut app, id, true)
            .expect("the watch is found");
        assert!(
            gone.sink.is_none() && gone.joined.is_some(),
            "its sink is out for a call, which the undeclarer waits for"
        );
        assert!(lock(&cell.slot).joined, "the call is told so");
        drop(gone);
        drop(out);

        // A call during which its watch goes to an undeclarer that waits.
        let inner = cell;
        let went = DeclWatchSink::shared(move |_: DeclWatchEvent<'_>| {
            let mut slot = lock(&inner.slot);
            slot.gone = true;
            slot.joined = true;
        });
        *lock(&cell.slot) = Slot {
            sink: Some(went),
            gone: false,
            joined: false,
        };
        let call = WatchCall::begun(cell);
        assert!(
            call.hand(lost(1)),
            "the caller is told the sink was handed back"
        );
        assert!(
            lock(&cell.slot).sink.is_some(),
            "handed back to its cell, not let go of by the call"
        );
        assert!(!call.end());
        let gone = Gone {
            sink: None,
            joined: Some(CellHold::of(cell)),
        };
        let mut asked = 0;
        gone.let_go(|held| {
            asked += 1;
            assert!(!held(), "the call returned");
        });
        assert_eq!(asked, 1, "the undeclarer waited for the call");
        assert!(
            lock(&cell.slot).sink.is_none(),
            "and let the sink go itself"
        );
        assert_eq!(
            cell.held.load(Ordering::Acquire),
            0,
            "the sink and the undeclarer let the cell go"
        );
    }

    /// A row holds whatever callback its ABI's set names a watch's: a call hands it the event and
    /// puts it back in its cell, and the watch's going lets go of it once. Turned red by a row
    /// that holds the port's sink alone, or a call that drops the callback it was handed.
    #[test]
    fn a_watch_row_holds_its_sets_own_callback() {
        struct Counted {
            calls: Arc<AtomicUsize>,
            drops: Arc<AtomicUsize>,
        }
        impl DeclWatchCallback for Counted {
            fn hand(&self, event: DeclWatchEvent<'_>) {
                if event.lost() == Some(3) {
                    self.calls.fetch_add(1, Ordering::SeqCst);
                }
            }
        }
        impl Drop for Counted {
            fn drop(&mut self) {
                self.drops.fetch_add(1, Ordering::SeqCst);
            }
        }
        let calls = Arc::new(AtomicUsize::new(0));
        let drops = Arc::new(AtomicUsize::new(0));
        let cell: &'static Cell<Counted> = {
            let place = alloc::boxed::Box::leak(alloc::boxed::Box::new(core::mem::MaybeUninit::<
                Cell<Counted>,
            >::uninit()));
            let at = NonNull::from(place).cast::<Cell<Counted>>();
            // SAFETY: the block is the test's alone, of a cell's layout, and never moved nor given
            // back; the cell is written whole before the reference is made.
            unsafe {
                Cell::init_at(at);
                at.as_ref()
            }
        };
        lock(&cell.slot).sink = Some(Counted {
            calls: Arc::clone(&calls),
            drops: Arc::clone(&drops),
        });
        let call = WatchCall::begun(cell);
        assert!(!call.hand(lost(3)), "no undeclarer waits for it");
        assert!(!call.end());
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "the row's callback was handed it"
        );
        assert!(lock(&cell.slot).sink.is_some(), "and put back in its cell");
        assert_eq!(
            drops.load(Ordering::SeqCst),
            0,
            "held while the watch stands"
        );
        leave(cell, false).let_go(|_| unreachable!("no call has the callback out"));
        assert_eq!(
            drops.load(Ordering::SeqCst),
            1,
            "let go of once as the watch goes"
        );
        assert_eq!(
            cell.held.load(Ordering::Acquire),
            0,
            "the call let the cell go"
        );
    }

    /// The watches keep no key's bytes of their own: a row is a few words and the count of the
    /// block its key lies in, which the session's store of keys holds, beside its sink's cell, and
    /// the key of an event lies in the watches' room. Turned red by a row that copies a key into
    /// itself.
    #[test]
    fn a_watch_row_holds_no_key() {
        assert!(
            core::mem::size_of::<Option<Watch>>()
                <= 6 * core::mem::size_of::<u64>() + core::mem::size_of::<Option<WatchedKey>>()
        );
    }

    /// Tokens are heard with the liveliness plane only, and queryables with a querier or a
    /// queryable only.
    #[test]
    fn tokens_are_heard_with_the_liveliness_plane_alone() {
        assert!(hears(DeclPlane::Subscribers));
        assert_eq!(
            hears(DeclPlane::Queryables),
            cfg!(any(feature = "query", feature = "queryable"))
        );
        assert_eq!(hears(DeclPlane::Tokens), cfg!(feature = "liveliness"));
    }

    /// A build without a querier or a queryable installs no observer of queryables: it holds no
    /// table of them, so the watch is refused by name and nothing is left installed.
    #[cfg(not(any(feature = "query", feature = "queryable")))]
    #[test]
    fn a_build_without_the_queryables_plane_refuses_their_observers() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        let (sink, log) = recording();
        assert!(matches!(
            watches.add(
                &mut app,
                DeclPlane::Queryables,
                DeclWatchKey::default(),
                &keys(),
                sink
            ),
            Err((Declined::NotBuilt, _))
        ));
        assert_eq!(Arc::strong_count(&log), 1, "the refused sink is let go of");
        {
            let table = lock(&watches.table);
            assert!(table.observers.is_empty());
            assert_eq!(watches.watches(&table.held).count(), 0, "no row is taken");
        }
        let (sink, _log) = recording();
        added(watches, &mut app, DeclPlane::Subscribers, sink);
        assert_eq!(app.remote_subscribers.on_decl_len(), 1);
    }

    /// A watch past the rows the session's limit admits is refused with its sink handed back,
    /// nothing installed for it, and the row an undeclared watch leaves takes the next one.
    #[test]
    fn a_watch_past_the_sessions_limit_is_refused_until_a_row_comes_back() {
        let watches = watches_of(1);
        let mut app = SlotObserver::new();
        let (first, _first_log) = recording();
        let id = added(watches, &mut app, DeclPlane::Subscribers, first);
        let (second, log) = recording();
        let Err((refused, handed_back)) = watches.add(
            &mut app,
            DeclPlane::Subscribers,
            DeclWatchKey::default(),
            &keys(),
            second,
        ) else {
            panic!("the session's one row is taken");
        };
        assert_eq!(refused, Declined::TableFull);
        drop(handed_back);
        assert_eq!(
            Arc::strong_count(&log),
            1,
            "the refused sink is the caller's"
        );
        assert_eq!(
            app.remote_subscribers.on_decl_len(),
            1,
            "one watch's observers"
        );
        assert!(watches.undeclare(&mut app, id, false).is_some());
        let (third, _third_log) = recording();
        added(watches, &mut app, DeclPlane::Subscribers, third);
        assert_eq!(watches.watches(&lock(&watches.table).held).count(), 1);
    }

    /// A watch past the last number of its session is refused, and installs nothing.
    ///
    /// # Control
    ///
    /// An `add` that numbers a watch into the session's bits, or installs the observers before it
    /// reads the number, reds the assertions.
    #[test]
    fn a_watch_past_the_last_id_is_refused_and_installs_nothing() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        lock(&watches.table).next_id = (1 << WATCH_NUMBER_BITS) - 1;
        let (sink, log) = recording();
        let Err((refused, handed_back)) = watches.add(
            &mut app,
            DeclPlane::Subscribers,
            DeclWatchKey::default(),
            &keys(),
            sink,
        ) else {
            panic!("every id was handed out");
        };
        assert_eq!(refused, Declined::NoEntityId);
        drop(handed_back);
        assert_eq!(
            Arc::strong_count(&log),
            1,
            "the refused sink is the caller's"
        );
        assert_eq!(
            app.remote_subscribers.on_decl_len(),
            0,
            "no observer installed"
        );
        assert_eq!(
            watches.watches(&lock(&watches.table).held).count(),
            0,
            "no row taken"
        );
    }

    /// A seeded table numbers its watches above the floor it was seeded at: a watch's id names its
    /// session, so an id of a session seeded lower is of an earlier one, and one of this session's
    /// number but another session's floor finds no watch. The highest floor still fits under a
    /// port's tag. Turned red by an `add` that leaves the session's floor out of the id, or an
    /// `of_earlier_session` that reads the number's bits.
    #[test]
    fn a_seeded_table_numbers_its_watches_above_its_sessions_floor() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        watches.seed(3);
        let (sink, _log) = recording();
        let id = added(watches, &mut app, DeclPlane::Subscribers, sink);
        assert_eq!(id, (3 << WATCH_NUMBER_BITS) | 1);
        assert!(
            !watches.of_earlier_session(id),
            "CONTROL: its own session's"
        );
        let before = (2 << WATCH_NUMBER_BITS) | 1;
        assert!(watches.of_earlier_session(before));
        assert!(watches.undeclare(&mut app, before, false).is_none());
        assert!(!watches.of_earlier_session((4 << WATCH_NUMBER_BITS) | 1));
        assert!(watches.undeclare(&mut app, id, false).is_some());
        let highest = (DeclWatchId::from(u32::MAX) << WATCH_NUMBER_BITS) | 1;
        let row = wz_capi_port::EntityRow::of_decl_watch(highest);
        assert_eq!(row.as_decl_watch(), Some(highest));
    }

    /// The session's limit sets the rows a table admits, under the build's.
    #[test]
    fn the_sessions_limit_sets_the_rows_under_the_builds() {
        let mut limits = SessionLimits::defaults();
        limits
            .select_max_decl_watches(Quota::at_most(1))
            .expect("one watch is within every build's domain");
        let lowered = under(&limits).expect("limits under the build's");
        assert_eq!(lock(&lowered.table).most, 1);
        let defaults = SessionLimits::defaults();
        let built = under(&defaults).expect("the build's own");
        let within =
            |value: Quota, ceiling: usize| value.most().map_or(ceiling, |most| most.min(ceiling));
        assert_eq!(
            lock(&built.table).most,
            within(defaults.max_decl_watches(), caps::MAX_DECL_WATCHES)
        );
    }

    /// One caller hands the watches' calls out at a time: a second finds the hand-out taken until
    /// the first lets it go, which it does once nothing is owed, an event held meanwhile handed out
    /// by it. The CONTROL is the first claim, made on a hand-out no one holds with an event owed.
    /// Turned red by a claim that does not mark the table or that is made with nothing owed, by one
    /// that goes on with nothing owed or ends with an event owed, or by a let-go that leaves the
    /// table marked.
    #[test]
    fn one_caller_hands_the_watches_calls_out_at_a_time() {
        let watches = watches_of(1);
        assert!(watches.tell().is_none(), "nothing is owed");
        let mut app = SlotObserver::new();
        let (sink, log) = recording();
        added(watches, &mut app, DeclPlane::Subscribers, sink);
        watches.hear_link(|| None);
        declared(watches, DeclPlane::Subscribers, 1, "demo/one");
        let first = watches.tell().expect("CONTROL: a hand-out no one holds");
        assert!(watches.tell().is_none(), "a second caller finds it taken");
        assert_eq!(hand_all(watches), 1);
        declared(watches, DeclPlane::Subscribers, 2, "demo/two");
        let first = first.goes_on().expect("an event was held meanwhile");
        assert!(watches.tell().is_none(), "the claim is kept");
        assert_eq!(hand_all(watches), 1);
        assert!(first.goes_on().is_none(), "nothing is owed");
        assert_eq!(lock(&log).len(), 2);
        declared(watches, DeclPlane::Subscribers, 3, "demo/three");
        let again = watches.tell();
        assert!(again.is_some(), "taken again once let go of");
        drop(again);
        assert!(watches.tell().is_some(), "a claim dropped is let go of");
    }

    /// The session's `MAX_KEYEXPR_BYTES`, lowered under the build's, refuses a watch on a key one
    /// byte past it, before anything is installed, and takes one of its length. Turned red by a
    /// watch that holds a key to the build's bound and not to the session's.
    #[test]
    fn the_sessions_key_limit_refuses_a_longer_key_under_the_builds() {
        let mut limits = SessionLimits::defaults();
        limits
            .select_max_keyexpr_bytes(Quota::at_most(8))
            .expect("eight bytes are within every build's domain");
        let watches = under(&limits).expect("limits under the build's");
        let mut app = SlotObserver::new();
        let (sink, _) = recording();
        let past = "k".repeat(9);
        let Err((refused, sink)) = watches.add(
            &mut app,
            DeclPlane::Subscribers,
            DeclWatchKey {
                keyexpr: Some(&past),
            },
            &keys(),
            sink,
        ) else {
            panic!("a key past the session's bytes was taken");
        };
        assert_eq!(refused, Declined::KeyTooLong);
        assert!(!watches.owes(), "nothing installed");
        let at = "k".repeat(8);
        assert!(watches
            .add(
                &mut app,
                DeclPlane::Subscribers,
                DeclWatchKey { keyexpr: Some(&at) },
                &keys(),
                sink
            )
            .is_ok());
    }

    /// An event a link's frame told is copied for the delivery after the record, which hands it to
    /// each watch it reaches once the session is let go of, named as the link's peer where the
    /// build names peers; one a group's frame told is held for no one.
    ///
    /// # Control
    ///
    /// The key the observer was told is let go of before the delivery: a room that kept a borrow
    /// of it, and not a copy, would not hand `demo/s`.
    #[test]
    fn a_links_event_is_copied_and_handed_to_each_watch_it_reaches_after_the_record() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        let (first, first_log) = recording();
        let (second, second_log) = recording();
        added(watches, &mut app, DeclPlane::Subscribers, first);
        added(watches, &mut app, DeclPlane::Subscribers, second);
        assert!(!watches.owes(), "caught up on no face");

        watches.hear_link(|| SessionZid::new(&PEER).ok());
        let key = String::from("demo/s");
        declared(watches, DeclPlane::Subscribers, 4, &key);
        watches.heard_all();
        drop(key);
        assert!(watches.owes(), "held for the delivery after the record");
        assert_eq!(hand_all(watches), 2, "one call for each watch");
        let expected_peer = if cfg!(feature = "remote-declaration-watch") {
            Some(&PEER[..])
        } else {
            None
        };
        let told = [printed(DeclWatchEvent::Declared {
            id: 4,
            keyexpr: "demo/s",
            peer: expected_peer,
            phase: DeclPhase::Live,
        })];
        assert_eq!(*lock(&first_log), told);
        assert_eq!(*lock(&second_log), told);
        assert!(!watches.owes());

        declared(watches, DeclPlane::Subscribers, 5, "demo/g");
        assert!(!watches.owes(), "a group's event is held for no one");
        assert_eq!(hand_all(watches), 0);
    }

    /// A link's frame reads no peer while no watch is declared, and what it tells is held for no
    /// one.
    #[test]
    fn a_frame_no_watch_hears_reads_no_peer_and_holds_nothing_for_the_read() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        watches.hear_link(|| panic!("no watch, so no peer is read"));
        undeclared(watches, 1);
        watches.heard_all();
        assert!(!watches.owes());
        assert_eq!(hand_all(watches), 0);
    }

    /// An event past the room is counted as lost for each watch it reaches, and the loss is told
    /// after the events the room took, ahead of anything the next record brings.
    ///
    /// # Control
    ///
    /// A room that took one event more than `HEARD_EVENTS`, or a loss told ahead of the events it
    /// came after, changes the order the log holds.
    #[test]
    fn an_event_past_the_room_is_told_as_a_loss_after_what_it_took() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        let (sink, log) = recording();
        added(watches, &mut app, DeclPlane::Subscribers, sink);
        let undeclared_as = |id| {
            printed(DeclWatchEvent::Undeclared {
                id,
                keyexpr: "",
                peer: None,
            })
        };
        let past = u64::try_from(HEARD_EVENTS.saturating_add(1)).expect("a small count");
        watches.hear_link(|| None);
        for id in 1..=past {
            undeclared(watches, id);
        }
        watches.heard_all();
        assert_eq!(hand_all(watches), HEARD_EVENTS.saturating_add(1));
        watches.hear_link(|| None);
        undeclared(watches, 99);
        watches.heard_all();
        assert_eq!(hand_all(watches), 1);
        let mut expected: Vec<String> = (1..past).map(undeclared_as).collect();
        expected.push(printed(DeclWatchEvent::Lost { count: 1 }));
        expected.push(undeclared_as(99));
        assert_eq!(*lock(&log), expected);
        assert!(!watches.owes());
    }

    /// A key past the bytes the room copies is counted as lost, not cut.
    #[test]
    fn a_key_past_the_rooms_bytes_is_told_as_a_loss() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        let (sink, log) = recording();
        added(watches, &mut app, DeclPlane::Subscribers, sink);
        watches.hear_link(|| None);
        let long = "k".repeat(caps::MAX_KEYEXPR_BYTES.saturating_add(1));
        declared(watches, DeclPlane::Subscribers, 1, &long);
        watches.heard_all();
        assert_eq!(hand_all(watches), 1);
        assert_eq!(*lock(&log), [printed(DeclWatchEvent::Lost { count: 1 })]);
    }

    /// A watch declared while the room is handed out (from inside a call) is told none of what it
    /// holds, which the catch-up it is owed reads off the peers' tables, and the next record's
    /// events once it is caught up.
    #[test]
    fn a_watch_declared_while_the_room_is_handed_out_is_told_none_of_it() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        let (first, first_log) = recording();
        added(watches, &mut app, DeclPlane::Subscribers, first);
        watches.hear_link(|| None);
        undeclared(watches, 1);
        undeclared(watches, 2);
        watches.heard_all();
        let mut told = Told::default();
        let call = watches
            .next_call(no_faces, &mut told)
            .expect("the first event");
        assert!(!call.hand(told.event()), "no undeclarer waits here");
        let (late, late_log) = recording();
        assert!(
            watches
                .add(
                    &mut app,
                    DeclPlane::Subscribers,
                    DeclWatchKey::default(),
                    &keys(),
                    late
                )
                .is_ok(),
            "a room handed out refuses no watch"
        );
        call.end();
        assert_eq!(hand_all(watches), 1, "the second event, to the first watch");
        assert!(!watches.owes(), "the late watch is caught up on no face");

        watches.hear_link(|| None);
        undeclared(watches, 3);
        watches.heard_all();
        assert_eq!(hand_all(watches), 2);
        let undeclared_as = |id| {
            printed(DeclWatchEvent::Undeclared {
                id,
                keyexpr: "",
                peer: None,
            })
        };
        assert_eq!(
            *lock(&first_log),
            [undeclared_as(1), undeclared_as(2), undeclared_as(3)]
        );
        assert_eq!(
            *lock(&late_log),
            [undeclared_as(3)],
            "told no live event before its catch-up"
        );
    }

    /// A watch undeclared before the delivery is handed nothing the room holds for it, and a close
    /// lets go of what the room holds.
    #[test]
    fn an_undeclared_watch_and_a_close_are_handed_nothing_of_the_room() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        let (sink, log) = recording();
        let id = added(watches, &mut app, DeclPlane::Subscribers, sink);
        watches.hear_link(|| None);
        undeclared(watches, 9);
        watches.heard_all();
        assert!(watches
            .undeclare(&mut app, id, false)
            .is_some_and(|gone| gone.sink.is_some()));
        assert_eq!(hand_all(watches), 0);
        assert!(lock(&log).is_empty());
        assert_eq!(Arc::strong_count(&log), 1, "the sink was let go of");
        assert!(!watches.owes());

        let (sink, log) = recording();
        added(watches, &mut app, DeclPlane::Subscribers, sink);
        watches.hear_link(|| None);
        undeclared(watches, 3);
        assert_eq!(watches.close(false).count(), 1);
        assert!(!watches.owes(), "the close let go of what the room held");
        assert_eq!(hand_all(watches), 0);
        assert!(lock(&log).is_empty());
    }
}
