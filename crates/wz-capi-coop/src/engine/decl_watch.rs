// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The declaration watch: what the peers of the session's links declare and retract, told to the
//! program ([`wz_capi_port::decl_watch`]).
//!
//! The application layer's observers of what a peer declares are installed once for each kind of
//! entity some watch is of. While a link's frame is dispatched, under the session's lock, they hold
//! each event for the watches it reaches, named as the events of the link's peer
//! ([`DeclWatches::hear_link`]); a group's dispatch names no link, and its events are held for no
//! one, as the port says.
//!
//! Where the links are read by a task or a listener, an event is held in the session's round of
//! deliveries as a record of its own, with a call of each watch it reaches. The key of a
//! declaration lies where the round reads it, in the block of the session's key arena the
//! declaration's row keeps, of which the record holds a count. The round hands the event to the
//! watch's sink with every other record, in order, outside the lock (decision D8). Where the read
//! steps its one link itself and hands each record out as it is read, the event is copied, its key
//! with it, into a room of the watches' own, and the delivery that follows the record hands it to
//! each watch it reaches a row at a time: the row is pinned under the lock and its sink called
//! after it (`DeclWatches::next_call`).
//!
//! A watch's row lies in a table fixed when the session opens, a row for each watch its
//! `MAX_DECL_WATCHES` admits, its sink in a cell each call owed it holds a count of, so the row is
//! not taken by another watch while a call of the last one is owed. An event with no room is
//! counted for each watch it would reach and told as the loss of that many ahead of the watch's
//! next event ([`DeclWatchEvent::Lost`]). A watch is told what the peers hold when it is declared,
//! and no live event until then, which its catch-up, read off the peers' tables as they stand then,
//! holds. A round of threads takes the catch-up whole once it has the room
//! ([`DeclWatches::owes`]), so a watch declared from inside a callback, while the round is handed
//! out, is told it by the next round; a round of one thread holds the records of one message, so
//! it is told its catch-up a declaration a round, the links read no further until it is whole. A
//! read that steps its one link itself walks the catch-up a declaration at a time once the room is
//! handed out, before the link is read again.

use alloc::sync::Arc;

#[allow(unused_imports)]
use crate::prelude::*;

use core::ptr::{addr_of_mut, NonNull};
use wz_capi_port::Refusal as Declined;
use wz_capi_port::{
    DeclPhase, DeclPlane, DeclWatchEvent, DeclWatchId, DeclWatchKey, DeclWatchSink,
};
use wz_platform::os::{self, Mutex};
use wz_session_core::bounded::{LendRefused, Storage};
use wz_session_core::caps;
use wz_session_core::decl_sink::{BoxedDeclSink, DeclSink, DeclView, UndeclSink};
use wz_session_core::declare::MatchingReport;
use wz_session_core::key_arena::KeyRef;
use wz_session_core::limit_binding::Quota;
use wz_session_core::limits::SessionLimits;
#[cfg(wz_round)]
use wz_session_core::placed::PlacedRef;
#[cfg(wz_round)]
use wz_session_core::round::Owing;
use wz_session_core::round::{DeclEvent, DeclEventKind};
#[cfg(wz_round)]
use wz_session_core::row_callback::ThreadForm;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::slot_observer::{ObserverSinks, SlotObserverOf};

use super::lock;
use super::registry::FaceRow;
use super::KeyStore;
#[cfg(wz_round)]
use crate::form::CoopForm;
#[cfg(wz_round)]
use crate::round::Round;

/// Whether a watch is told its catch-up in parts: a round of one thread is handed out after each
/// message and holds the records of one alone, so it takes a catch-up a declaration a round.
#[cfg(wz_round)]
const IN_PARTS: bool = !<CoopForm as ThreadForm>::OTHER_THREADS;

/// The watch events the dispatch of one message makes at most: the one declaration or retraction
/// a `Declare` applies, which its table tells its observers once, and the end of the peer's
/// initial declarations, told after the dispatch of the message that ends them.
#[cfg(not(wz_round))]
const MESSAGE_EVENTS: usize = 2;

/// How many events the room holds until the delivery after the dispatch hands them out: those of
/// one message, so the dispatch of a lent record, which is one message, never finds it full.
#[cfg(not(wz_round))]
const HEARD_EVENTS: usize = MESSAGE_EVENTS;

// A declaration or a retraction and the end of the initial declarations: one of each a message.
#[cfg(not(wz_round))]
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
            plane == watch.plane && watched(&watch.key).admits(keyexpr)
        }
        DeclEventKind::Synced => true,
        DeclEventKind::Lost => false,
    }
}

/// The key `key` a watch holds, in the port's words.
fn watched(key: &Option<RowKey>) -> DeclWatchKey<'_> {
    DeclWatchKey {
        keyexpr: key.as_ref().map(|held| &*held.0),
    }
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
#[cfg(any(test, wz_round))]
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
#[derive(Default)]
struct Slot {
    sink: Option<DeclWatchSink>,
    gone: bool,
}

/// Where a watch's sink lies for the calls the round owes it, each of which holds a count of the
/// cell: one cell for each row, made when the session opens, so a call allocates nothing.
struct Cell {
    slot: Mutex<Slot>,
}

impl Cell {
    /// The cell of a row that holds no watch, its lock made where it stays.
    fn empty() -> Arc<Self> {
        let cell = Arc::<Self>::new_uninit();
        let at = Arc::as_ptr(&cell).cast_mut().cast::<Self>();
        // SAFETY: the count was just made and is the only one, so nothing else reaches the cell's
        // place, which is valid for writes of a cell and stays where it is until the cell is
        // dropped there; the slot is its one field, written once here.
        unsafe {
            os::mutex_in(NonNull::new_unchecked(addr_of_mut!((*at).slot)), |slot| {
                slot.write(Slot::default())
            });
            cell.assume_init()
        }
    }
}

/// A call of a watch's sink, which a record of the round owes where the links are read by a task
/// or a listener: a count of the cell of the watch's row, which keeps the row from another watch
/// until the call ends. Begun under the session's lock as an event reaches the watch, made with no
/// lock held.
#[must_use = "a call is ended, or its row is never let go of"]
pub(crate) struct WatchCall {
    cell: Arc<Cell>,
}

impl WatchCall {
    /// A call of the watch whose sink lies in `cell`.
    fn begun(cell: &Arc<Cell>) -> Self {
        Self {
            cell: Arc::clone(cell),
        }
    }

    /// Whether `other` is a call of the same watch.
    #[cfg(wz_round)]
    pub(crate) fn same_row(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.cell, &other.cell)
    }

    /// Hand `event` to the watch's sink, taken out of its cell for the call and put back after
    /// it, or let go of here when the watch went during the call (an undeclare from inside it, or
    /// the session's close). A watch undeclared before is handed nothing. No lock is held while
    /// the sink runs, so it may reach back into the session.
    pub(crate) fn hand(&self, event: DeclEvent<'_>) {
        let taken = {
            let mut slot = lock(&self.cell.slot);
            if slot.gone {
                None
            } else {
                slot.sink.take()
            }
        };
        let Some(sink) = taken else {
            return;
        };
        sink.call(port_event(event));
        let gone = {
            let mut slot = lock(&self.cell.slot);
            if slot.gone {
                Some(sink)
            } else {
                slot.sink = Some(sink);
                None
            }
        };
        drop(gone);
    }

    /// End the call: the count of the cell goes with it. No row of the session's tables waits on
    /// it, so the session's walk of them is never owed one (`false`).
    pub(crate) fn end(self) -> bool {
        drop(self.cell);
        false
    }
}

/// The key a watch is narrowed to, as the session's store of keys keeps it: a block of the
/// session's key arena, or of its key budget where the tables take their memory on use. The row
/// holds a count of it, not its bytes, so a watch costs the session's keys what any key does and
/// its row stays a few words. Let go of under the session's lock, as every key of the store is:
/// a watch leaves its row at its undeclare and at the close, both under it.
#[cfg(not(wz_on_use))]
type WatchKeyText = KeyRef;
/// See the form whose tables take their memory at the open.
#[cfg(wz_on_use)]
type WatchKeyText = wz_session_core::on_use::HeapKey;

/// A watch's key as its row holds it.
struct RowKey(WatchKeyText);

// SAFETY: the key's block and its count lie in the session's store of keys, which only a holder of
// the session's lock touches. A row's key is made, read and let go of only by a holder of that lock
// (`DeclWatches::add`, the observers a frame's dispatch tells, the catch-up and the deliveries after
// it, `DeclWatches::undeclare` and `DeclWatches::close`) and is never cloned, so the table moved to,
// or shared with, another thread never has two threads touch the key at once.
unsafe impl Send for RowKey {}
// SAFETY: as `Send`.
unsafe impl Sync for RowKey {}

/// `text` kept in the session's store of keys, `None` when the store has no room for it.
fn kept_key(keys: &KeyStore, text: &str) -> Option<RowKey> {
    #[cfg(not(wz_on_use))]
    {
        keys.key(text).ok().map(RowKey)
    }
    #[cfg(wz_on_use)]
    {
        wz_session_core::bounded::KeyMaker::key(keys, text)
            .ok()
            .map(RowKey)
    }
}

/// One watch: the kind of entity it is of, the key it is narrowed to, what it lost, and whether it
/// is still owed what the peers held when it was declared.
struct Watch {
    id: DeclWatchId,
    plane: DeclPlane,
    /// The key a declaration must intersect to be told, `None` for every key.
    key: Option<RowKey>,
    /// The events the round had no room for since the watch was last told, told ahead of its next.
    lost: u64,
    /// Owed what the peers hold, told before any live event, which it is not told meanwhile.
    catching_up: bool,
    /// How many of the declarations its catch-up reads off the peers' tables, in the order they
    /// hand them, it was already told: what a catch-up told in parts goes on from.
    told: usize,
}

/// A row of the table: the watch it holds, if any, and the cell its sink lies in.
struct Row {
    watch: Option<Watch>,
    cell: Arc<Cell>,
}

impl Row {
    /// Whether a new watch may take the row: it holds none, and no call of the last one is owed,
    /// whose count of the cell would be the only other. Counts are taken under the table's lock
    /// alone, so one read as none stays none.
    fn is_free(&self) -> bool {
        self.watch.is_none() && Arc::strong_count(&self.cell) == 1
    }
}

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
    #[cfg(all(test, not(any(feature = "query", feature = "queryable"))))]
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
    /// A row for each watch the build holds at most, of which the session's limit admits the
    /// first `most`.
    rows: [Row; caps::MAX_DECL_WATCHES],
    most: usize,
    observers: PlaneObservers,
    next_id: DeclWatchId,
    /// The link being dispatched, while one is; none while a group's frame is.
    hearing: Option<Hearing>,
    /// What the dispatch of the last record held for the watches, until the delivery after it
    /// hands it out.
    #[cfg(not(wz_round))]
    room: Room,
    /// A caller hands the watches' calls out now (`DeclWatches::tell`).
    #[cfg(not(wz_round))]
    telling: bool,
}

impl Table {
    /// A table of no watch, `most` of whose rows hold one (all of them when `most` is more).
    fn holding(most: usize) -> Self {
        let rows: [Row; caps::MAX_DECL_WATCHES] = core::array::from_fn(|_| Row {
            watch: None,
            cell: Cell::empty(),
        });
        Self {
            most: most.min(rows.len()),
            rows,
            observers: PlaneObservers::default(),
            next_id: 0,
            hearing: None,
            #[cfg(not(wz_round))]
            room: Room::empty(),
            #[cfg(not(wz_round))]
            telling: false,
        }
    }

    /// The watches the table holds.
    fn watches(&self) -> impl Iterator<Item = &Watch> + '_ {
        self.rows.iter().filter_map(|row| row.watch.as_ref())
    }
}

/// What the observers and the engine reach: the table, and the round the events are held in where
/// the links are read by a task or a listener.
struct Shared {
    table: Mutex<Table>,
    /// The longest key a watch is taken on, the session's `MAX_KEYEXPR_BYTES` as its limits hold
    /// it: a key no row of the session holds is refused before the table is locked.
    longest_key: Quota,
    #[cfg(wz_round)]
    round: PlacedRef<Round>,
}

/// The session's declaration watches. The session's state holds it, so a link's dispatch is handed
/// it, and the engine holds it, so its deliveries do: a clone is the same watches.
#[derive(Clone)]
pub(super) struct DeclWatches {
    shared: Arc<Shared>,
}

/// The hand-out of the watches' calls, claimed by one caller ([`DeclWatches::tell`]) and let go
/// of as it drops, so a sink that unwinds lets it go too.
#[cfg(not(wz_round))]
pub(super) struct Telling<'a>(&'a DeclWatches);

#[cfg(not(wz_round))]
impl Drop for Telling<'_> {
    fn drop(&mut self) {
        lock(&self.0.shared.table).telling = false;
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

/// What the peer of `tables` holds of `plane` now on a key `key` admits, each declaration handed
/// to `each` with its id, its key and the block of the session's key arena its row keeps the key
/// in. Tokens hold none, as the port says.
fn held_of(
    plane: DeclPlane,
    key: DeclWatchKey<'_>,
    tables: &FaceRow,
    mut each: impl FnMut(u64, &str, Option<&KeyRef>),
) {
    match plane {
        DeclPlane::Subscribers => {
            for (declared, keyexpr, held) in tables.peer.remote_subscribers.iter_declared_held() {
                if key.admits(keyexpr) {
                    each(declared, keyexpr, held);
                }
            }
        }
        #[cfg(any(feature = "query", feature = "queryable"))]
        DeclPlane::Queryables => {
            for (declared, keyexpr, held) in tables.peer.remote_queryables.iter_declared_held() {
                if key.admits(keyexpr) {
                    each(declared, keyexpr, held);
                }
            }
        }
        // Refused before it is told anything ([`hears`]).
        #[cfg(not(any(feature = "query", feature = "queryable")))]
        DeclPlane::Queryables => {}
        DeclPlane::Tokens => {}
    }
}

/// How many declarations of `plane` on a key `key` admits the peer of `tables` holds now.
#[cfg(wz_round)]
fn held(plane: DeclPlane, key: DeclWatchKey<'_>, tables: &FaceRow) -> usize {
    let mut count: usize = 0;
    held_of(plane, key, tables, |_, _, _| {
        count = count.saturating_add(1)
    });
    count
}

/// Tell `watch`, whose sink lies in `cell`, the events it lost, as a record of `round` of its own.
/// Still owed when the round has no room for it.
///
/// # Safety
/// The caller holds the session's lock.
#[cfg(wz_round)]
unsafe fn tell_lost(round: &Round, watch: &mut Watch, cell: &Arc<Cell>) {
    if watch.lost == 0 {
        return;
    }
    // SAFETY: the caller's contract.
    if unsafe { round.offer_decl_watch(WatchCall::begun(cell), lost(watch.lost), None) } {
        watch.lost = 0;
    }
}

/// Hold in `round`, for `watch` whose sink lies in `cell`, the declarations of its kind the peers
/// of `faces` hold now past the ones it was told, `most` of them at most, each named as its face's
/// peer: whether none is left. One the round takes no record of is counted as lost.
///
/// # Safety
/// The caller holds the session's lock.
#[cfg(wz_round)]
unsafe fn tell_held<'f, I>(
    round: &Round,
    watch: &mut Watch,
    cell: &Arc<Cell>,
    faces: &impl Fn() -> I,
    most: usize,
) -> bool
where
    I: Iterator<Item = (&'f FaceRow, Option<SessionZid>)>,
{
    let from = watch.told;
    let mut at: usize = 0;
    let Watch {
        plane,
        key,
        lost,
        told,
        ..
    } = watch;
    for (tables, peer) in faces() {
        held_of(*plane, watched(key), tables, |id, keyexpr, held| {
            let this = at;
            at = at.saturating_add(1);
            if this < from || this.saturating_sub(from) >= most {
                return;
            }
            let event = DeclEvent {
                kind: DeclEventKind::Initial,
                id,
                keyexpr,
                peer: peer.as_deref(),
            };
            // SAFETY: the caller's contract.
            if !unsafe { round.offer_decl_watch(WatchCall::begun(cell), event, held) } {
                *lost = lost.saturating_add(1);
            }
            *told = told.saturating_add(1);
        });
    }
    *told >= at
}

/// Tell `round` whether a watch of `table` is still owed its catch-up, in a round that takes it in
/// parts ([`IN_PARTS`]): while one is, no link is read, so nothing a link brings overtakes it.
#[cfg(wz_round)]
fn owe_catch_up(round: &Round, table: &Table) {
    if IN_PARTS {
        round.owe(
            Owing::CatchUp,
            table.watches().any(|watch| watch.catching_up),
        );
    }
}

/// Hold `event` of `plane`, whose key lies in `held` when its row keeps it in the session's key
/// arena, in `round` for every watch of `table` it reaches, each told its losses first: one record
/// the watches join one after the other. A watch still owed its catch-up is told none of it.
///
/// # Safety
/// The caller holds the session's lock.
#[cfg(wz_round)]
unsafe fn offer(
    round: &Round,
    table: &mut Table,
    event: DeclEvent<'_>,
    plane: DeclPlane,
    held: Option<&KeyRef>,
) {
    let reached =
        |watch: &Watch| !watch.catching_up && reaches(event.kind, plane, event.keyexpr, watch);
    for Row { watch, cell } in &mut table.rows {
        if let Some(watch) = watch.as_mut().filter(|watch| reached(watch)) {
            // SAFETY: the caller's contract.
            unsafe { tell_lost(round, watch, cell) };
        }
    }
    for Row { watch, cell } in &mut table.rows {
        if let Some(watch) = watch.as_mut().filter(|watch| reached(watch)) {
            // SAFETY: the caller's contract.
            if !unsafe { round.offer_decl_watch(WatchCall::begun(cell), event, held) } {
                watch.lost = watch.lost.saturating_add(1);
            }
        }
    }
}

/// Hold `kind` of `plane`, the declaration `id` on `keyexpr`, for the watches it reaches, as an
/// event of the link being dispatched; a group's is held for no one.
///
/// # Safety
/// The caller holds the session's lock: the observers are told as a frame is dispatched.
#[cfg(wz_round)]
unsafe fn heard(
    shared: &Shared,
    kind: DeclEventKind,
    plane: DeclPlane,
    id: u64,
    keyexpr: &str,
    held: Option<&KeyRef>,
) {
    let mut table = lock(&shared.table);
    let Some(Hearing { peer }) = table.hearing else {
        return;
    };
    let event = DeclEvent {
        kind,
        id,
        keyexpr,
        peer: peer.as_deref(),
    };
    // SAFETY: the caller's contract.
    unsafe { offer(&shared.round, &mut table, event, plane, held) };
}

/// One event as a watch is handed it, its key copied out of what the session holds, so it is
/// handed with no lock held.
#[cfg(not(wz_round))]
#[derive(Clone)]
pub(super) struct Told {
    kind: DeclEventKind,
    id: u64,
    peer: Option<SessionZid>,
    key: [u8; caps::MAX_KEYEXPR_BYTES],
    len: usize,
}

#[cfg(not(wz_round))]
impl Default for Told {
    /// No event yet: where a delivery copies each event it hands.
    fn default() -> Self {
        Self {
            kind: DeclEventKind::Lost,
            id: 0,
            peer: None,
            key: [0; caps::MAX_KEYEXPR_BYTES],
            len: 0,
        }
    }
}

#[cfg(not(wz_round))]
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
        let bytes = keyexpr.as_bytes();
        let Some(key) = self.key.get_mut(..bytes.len()) else {
            return false;
        };
        key.copy_from_slice(bytes);
        self.kind = kind;
        self.id = id;
        self.peer = peer;
        self.len = bytes.len();
        true
    }

    /// The loss of `count` events, which names no declaration and no peer.
    fn set_lost(&mut self, count: u64) {
        self.kind = DeclEventKind::Lost;
        self.id = count;
        self.peer = None;
        self.len = 0;
    }

    /// The event, borrowed for the call.
    pub(super) fn event(&self) -> DeclEvent<'_> {
        DeclEvent {
            kind: self.kind,
            id: self.id,
            // Copied whole from a `&str`, so it reads back whole.
            keyexpr: self
                .key
                .get(..self.len)
                .and_then(|bytes| core::str::from_utf8(bytes).ok())
                .unwrap_or_default(),
            peer: self.peer.as_deref(),
        }
    }
}

/// An event the dispatch held for the watches of `plane`.
#[cfg(not(wz_round))]
struct Heard {
    plane: DeclPlane,
    told: Told,
}

/// The events the dispatch of one record held, in the order it held them, and the row the first
/// is handed to next.
#[cfg(not(wz_round))]
struct Room {
    heard: [Heard; HEARD_EVENTS],
    len: usize,
    row: usize,
}

#[cfg(not(wz_round))]
impl Room {
    /// A room that holds no event.
    fn empty() -> Self {
        Self {
            heard: core::array::from_fn(|_| Heard {
                plane: DeclPlane::Subscribers,
                told: Told::default(),
            }),
            len: 0,
            row: 0,
        }
    }

    /// Hold `kind` of `plane`, the declaration `id` on `keyexpr` from `peer`, after what the
    /// room holds: whether it took it, which it does not when full or for a key past its bytes.
    fn hold(
        &mut self,
        plane: DeclPlane,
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
        slot.plane = plane;
        self.len = self.len.saturating_add(1);
        true
    }

    /// The event handed out now, while the room holds one.
    fn first(&self) -> Option<&Heard> {
        self.heard.get(..self.len)?.first()
    }

    /// The first event was handed to every row it reaches: the next is handed from the first row.
    fn handed(&mut self) {
        if let Some(held) = self.heard.get_mut(..self.len) {
            held.rotate_left(1);
        }
        self.len = self.len.saturating_sub(1);
        self.row = 0;
    }

    /// Let go of every event the room holds.
    fn clear(&mut self) {
        self.len = 0;
        self.row = 0;
    }
}

/// Copy into `told`, as its face's peer's, the declaration of `plane` at `at` in the order the
/// peers of `faces` hand theirs: whether its key fits, `None` past the last one.
#[cfg(not(wz_round))]
fn nth_held<'f, I>(
    plane: DeclPlane,
    key: DeclWatchKey<'_>,
    faces: &impl Fn() -> I,
    at: usize,
    told: &mut Told,
) -> Option<bool>
where
    I: Iterator<Item = (&'f FaceRow, Option<SessionZid>)>,
{
    let mut seen: usize = 0;
    let mut found = None;
    for (tables, peer) in faces() {
        held_of(plane, key, tables, |id, keyexpr, _| {
            if found.is_none() && seen == at {
                found = Some(told.set(DeclEventKind::Initial, id, keyexpr, peer));
            }
            seen = seen.saturating_add(1);
        });
        if found.is_some() {
            break;
        }
    }
    found
}

/// Hold `kind` of `plane`, the declaration `id` on `keyexpr`, as an event of the link being
/// dispatched for the delivery after the record to hand to the watches it reaches; a group's is
/// held for no one. One the room has no place for is counted as lost for each watch it reaches.
/// A watch still owed its catch-up is reached by none.
#[cfg(not(wz_round))]
fn heard(shared: &Shared, kind: DeclEventKind, plane: DeclPlane, id: u64, keyexpr: &str) {
    let mut table = lock(&shared.table);
    let Some(Hearing { peer }) = table.hearing else {
        return;
    };
    let reached = |watch: &Watch| !watch.catching_up && reaches(kind, plane, keyexpr, watch);
    let Table { rows, room, .. } = &mut *table;
    if !rows
        .iter()
        .filter_map(|row| row.watch.as_ref())
        .any(reached)
    {
        return;
    }
    if room.hold(plane, kind, id, keyexpr, peer) {
        return;
    }
    for watch in rows.iter_mut().filter_map(|row| row.watch.as_mut()) {
        if reached(watch) {
            watch.lost = watch.lost.saturating_add(1);
        }
    }
}

impl DeclWatches {
    /// No watch, and room for as many watches as the session's `MAX_DECL_WATCHES` admits under the
    /// build's, their events held in `round`, the session's round of deliveries.
    #[cfg(wz_round)]
    pub(super) fn under(
        limits: &SessionLimits,
        round: &PlacedRef<Round>,
    ) -> Result<Self, LendRefused> {
        let watches = rows_under::<{ caps::MAX_DECL_WATCHES }>(limits.max_decl_watches())?;
        Ok(Self::holding(watches, limits.max_keyexpr_bytes(), round))
    }

    /// No watch, and room for as many watches as the session's `MAX_DECL_WATCHES` admits under the
    /// build's.
    #[cfg(not(wz_round))]
    pub(super) fn under(limits: &SessionLimits) -> Result<Self, LendRefused> {
        let watches = rows_under::<{ caps::MAX_DECL_WATCHES }>(limits.max_decl_watches())?;
        Ok(Self::holding(watches, limits.max_keyexpr_bytes()))
    }

    /// No watch, and room for `watches` of them, at most the build's, on keys of `longest_key` bytes
    /// at most, their events held in `round` where the links are read by a task or a listener. The
    /// table's lock is made where it stays (`os::mutex_in`): a kernel's lock may point at itself,
    /// so it is never made in a frame and moved.
    fn holding(
        watches: usize,
        longest_key: Quota,
        #[cfg(wz_round)] round: &PlacedRef<Round>,
    ) -> Self {
        let shared = Arc::<Shared>::new_uninit();
        let at = Arc::as_ptr(&shared).cast_mut().cast::<Shared>();
        // SAFETY: the count was just made and is the only one, so nothing else reaches the place,
        // which is valid for writes of the shared table and stays where it is until it is dropped
        // there; each field is written once.
        let shared = unsafe {
            os::mutex_in(NonNull::new_unchecked(addr_of_mut!((*at).table)), |table| {
                table.write(Table::holding(watches))
            });
            addr_of_mut!((*at).longest_key).write(longest_key);
            #[cfg(wz_round)]
            addr_of_mut!((*at).round).write(*round);
            shared.assume_init()
        };
        Self { shared }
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
    /// observer. Whatever binding `K` they have, too, as long as its observers are the watches'
    /// own ([`WatchObserver`]).
    pub(super) fn add<
        K: ObserverSinks<Declared = WatchObserver, Undeclared = WatchObserver>,
        P: Storage,
        M: MatchingReport,
    >(
        &self,
        app: &mut SlotObserverOf<K, P, M>,
        plane: DeclPlane,
        key: DeclWatchKey<'_>,
        keys: &KeyStore,
        sink: DeclWatchSink,
    ) -> Result<DeclWatchId, (Declined, DeclWatchSink)> {
        if key.keyexpr.is_some() && plane == DeclPlane::Tokens {
            return Err((Declined::NotBuilt, sink));
        }
        if key
            .keyexpr
            .is_some_and(|keyexpr| !self.shared.longest_key.admits(keyexpr.len()))
        {
            return Err((Declined::KeyTooLong, sink));
        }
        let mut table = lock(&self.shared.table);
        let Table {
            rows,
            most,
            observers,
            next_id,
            ..
        } = &mut *table;
        let Some(free) = rows.iter_mut().take(*most).find(|row| row.is_free()) else {
            return Err((Declined::TableFull, sink));
        };
        let Some(id) = next_id.checked_add(1) else {
            return Err((Declined::NoEntityId, sink));
        };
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
            match install(app, plane, &self.shared) {
                Ok(installed) => *observers = Some(installed),
                Err(refused) => return Err((refused, sink)),
            }
        }
        *next_id = id;
        *lock(&free.cell.slot) = Slot {
            sink: Some(sink),
            gone: false,
        };
        free.watch = Some(Watch {
            id,
            plane,
            key,
            lost: 0,
            catching_up: true,
            told: 0,
        });
        Ok(id)
    }

    /// Whether a watch is owed what the round had no room for when it came: its catch-up, or the
    /// events it lost; and, where the read hands each record out as it is read, what the dispatch
    /// of the last record held. What a delivery asks once it has emptied the round.
    pub(super) fn owes(&self) -> bool {
        let table = lock(&self.shared.table);
        #[cfg(not(wz_round))]
        if table.room.len != 0 {
            return true;
        }
        // Read into a value before the guard goes: the walk's iterator borrows the table, and a
        // tail expression's temporaries outlive the guard.
        let owed = table
            .watches()
            .any(|watch| watch.catching_up || watch.lost != 0);
        drop(table);
        owed
    }

    /// Claim the hand-out of the watches' calls, which one caller makes at a time: a sink is out of
    /// its cell for its call, so a second caller would hand it nothing (`WatchCall::hand`), and two
    /// callers would tell one watch its events out of order. `None` while another caller holds it,
    /// whether on another thread or below on this one's stack inside a sink: that caller hands out
    /// what is owed, and looks again once it lets the claim go.
    #[cfg(not(wz_round))]
    pub(super) fn tell(&self) -> Option<Telling<'_>> {
        let mut table = lock(&self.shared.table);
        (!core::mem::replace(&mut table.telling, true)).then(|| Telling(self))
    }

    /// The next call a watch is owed, its event copied into `told` for the caller to hand with no
    /// lock held: first what the dispatch of the last record held, to each watch it reaches in the
    /// order the rows lie; then the losses, which came after all of it, as the room took no event
    /// once it was full and a key the session holds never passes its bytes; then, to each watch
    /// still owed its catch-up, the next declaration of its kind the peers of `faces` hold, in the
    /// order their tables hand them, each named as its face's peer. `None` once nothing is owed.
    ///
    /// The room is handed out before any catch-up goes on, and a watch owed one is reached by none
    /// of it: what the room holds is in the tables the catch-up reads already. The read reads no
    /// record until nothing is owed, so the tables a catch-up is read off a declaration at a time
    /// hold still between its calls.
    #[cfg(not(wz_round))]
    pub(super) fn next_call<'f, I>(
        &self,
        faces: impl Fn() -> I,
        told: &mut Told,
    ) -> Option<WatchCall>
    where
        I: Iterator<Item = (&'f FaceRow, Option<SessionZid>)>,
    {
        let mut table = lock(&self.shared.table);
        let Table { rows, room, .. } = &mut *table;
        while let Some(heard) = room.first() {
            let (kind, plane, keyexpr) = (heard.told.kind, heard.plane, heard.told.event().keyexpr);
            let reached = rows
                .iter()
                .enumerate()
                .skip(room.row)
                .find(|(_, row)| {
                    row.watch.as_ref().is_some_and(|watch| {
                        !watch.catching_up && reaches(kind, plane, keyexpr, watch)
                    })
                })
                .map(|(at, row)| (at, &row.cell));
            let Some((at, cell)) = reached else {
                room.handed();
                continue;
            };
            told.clone_from(&heard.told);
            room.row = at.saturating_add(1);
            return Some(WatchCall::begun(cell));
        }
        for Row { watch, cell } in rows.iter_mut() {
            if let Some(watch) = watch.as_mut().filter(|watch| watch.lost != 0) {
                told.set_lost(watch.lost);
                watch.lost = 0;
                return Some(WatchCall::begun(cell));
            }
        }
        for Row { watch, cell } in rows.iter_mut() {
            let Some(watch) = watch.as_mut().filter(|watch| watch.catching_up) else {
                continue;
            };
            while let Some(fits) =
                nth_held(watch.plane, watched(&watch.key), &faces, watch.told, told)
            {
                watch.told = watch.told.saturating_add(1);
                if fits {
                    return Some(WatchCall::begun(cell));
                }
                // Told as a loss by the next call.
                watch.lost = watch.lost.saturating_add(1);
            }
            watch.catching_up = false;
            watch.told = 0;
        }
        None
    }

    /// Hold in the round what the watches are owed and it now has room for: to each watch still
    /// owed its catch-up, the declarations of its kind the peers of `faces` hold now, each named as
    /// its face's peer, ahead of any live event, and to each watch the events it lost. A round of
    /// threads takes a catch-up all at once: one it has not the room for waits for a round that
    /// has, and one larger than a whole round is told as the loss of that many declarations. A round
    /// of one thread holds the records of one message ([`IN_PARTS`]), so it takes a catch-up a
    /// declaration a round, in the order the peers' tables hand them, and the links are read no
    /// further until every catch-up is told ([`Owing::CatchUp`]). `faces` is read twice, once
    /// to count and once to hold.
    ///
    /// # Safety
    /// The caller holds the session's lock.
    #[cfg(wz_round)]
    pub(super) unsafe fn tell_owed<'f, I>(&self, faces: impl Fn() -> I)
    where
        I: Iterator<Item = (&'f FaceRow, Option<SessionZid>)>,
    {
        let round = &self.shared.round;
        let mut table = lock(&self.shared.table);
        // A round of one thread takes one declaration of the catch-ups a round, its one key
        // (`RecordForm::KEYS`), each part a record.
        let mut part_left = IN_PARTS;
        for Row { watch, cell } in &mut table.rows {
            let Some(watch) = watch.as_mut() else {
                continue;
            };
            if watch.catching_up {
                let count = faces()
                    .map(|(tables, _)| held(watch.plane, watched(&watch.key), tables))
                    .fold(0usize, usize::saturating_add);
                let left = count.saturating_sub(watch.told);
                let records = left.saturating_add(usize::from(watch.lost != 0));
                let keyed = IN_PARTS && left != 0;
                let whole = !keyed || (part_left && left == 1);
                // SAFETY: the caller's contract.
                if whole && unsafe { round.has_room_for(records, records) } {
                    part_left &= !keyed;
                    watch.catching_up = false;
                    // SAFETY: the caller's contract.
                    unsafe { tell_lost(round, watch, cell) };
                    // SAFETY: the caller's contract.
                    unsafe { tell_held(round, watch, cell, &faces, usize::MAX) };
                    watch.told = 0;
                    continue;
                }
                if IN_PARTS {
                    // SAFETY: the caller's contract.
                    if part_left && unsafe { round.has_room_for(1, 1) } {
                        part_left = false;
                        // SAFETY: the caller's contract.
                        if unsafe { tell_held(round, watch, cell, &faces, 1) } {
                            watch.catching_up = false;
                            watch.told = 0;
                        }
                    }
                    continue;
                }
                if !round.is_idle() {
                    continue;
                }
                // An empty round with no room for it never has room for it.
                watch.catching_up = false;
                watch.lost = watch
                    .lost
                    .saturating_add(u64::try_from(count).unwrap_or(u64::MAX));
            }
            // SAFETY: the caller's contract.
            unsafe { tell_lost(round, watch, cell) };
        }
        owe_catch_up(round, &table);
    }

    /// Stop watch `id`: nothing more is told it, and the observers of its kind leave `app` with
    /// the last watch of that kind. Its sink, for the caller to let go of with no lock held, or
    /// `Some(None)` when the sink is out for a call, which the calling thread lets go of as the
    /// call returns ([`WatchCall::hand`]); `None` when no watch is declared under `id`.
    pub(super) fn undeclare<
        K: ObserverSinks<Declared = WatchObserver, Undeclared = WatchObserver>,
        P: Storage,
        M: MatchingReport,
    >(
        &self,
        app: &mut SlotObserverOf<K, P, M>,
        id: DeclWatchId,
    ) -> Option<Option<DeclWatchSink>> {
        let mut table = lock(&self.shared.table);
        let row = table
            .rows
            .iter_mut()
            .find(|row| row.watch.as_ref().is_some_and(|watch| watch.id == id))?;
        let watch = row.watch.take()?;
        let sink = {
            let mut slot = lock(&row.cell.slot);
            slot.gone = true;
            slot.sink.take()
        };
        if !table.watches().any(|held| held.plane == watch.plane) {
            if let Some(observers) = table.observers.of(watch.plane).take() {
                uninstall(app, observers);
            }
        }
        #[cfg(wz_round)]
        owe_catch_up(&self.shared.round, &table);
        drop(table);
        Some(sink)
    }

    /// The session is closed: every watch goes, and a call of one the round still owes is handed
    /// nothing. The sinks, for the caller to let go of with no lock held; one out for a call is
    /// let go of by the thread that called it. The observers stay in the closed session's
    /// application layer, which dispatches nothing more.
    pub(super) fn close(&self) -> impl Iterator<Item = DeclWatchSink> {
        let mut table = lock(&self.shared.table);
        table.hearing = None;
        #[cfg(not(wz_round))]
        table.room.clear();
        let sinks: [Option<DeclWatchSink>; caps::MAX_DECL_WATCHES] = core::array::from_fn(|at| {
            let row = table.rows.get_mut(at)?;
            row.watch.take()?;
            let mut slot = lock(&row.cell.slot);
            slot.gone = true;
            slot.sink.take()
        });
        #[cfg(wz_round)]
        owe_catch_up(&self.shared.round, &table);
        drop(table);
        sinks.into_iter().flatten()
    }

    /// The frame dispatched from now on is a link's, whose peer's zid `peer` reads: what its
    /// observers are told is held as that peer's events, until [`Self::heard_all`]. Read only when
    /// a watch is declared.
    pub(super) fn hear_link(&self, peer: impl FnOnce() -> Option<SessionZid>) {
        let mut table = lock(&self.shared.table);
        let watched = table.watches().next().is_some();
        table.hearing = watched.then(|| Hearing { peer: named(peer) });
    }

    /// The frame dispatched last is over: what the observers are told until the next link's is a
    /// group's, held for no one.
    pub(super) fn heard_all(&self) {
        lock(&self.shared.table).hearing = None;
    }

    /// The face whose frame was just dispatched told that its peer ended its initial
    /// declarations.
    ///
    /// # Safety
    /// The caller holds the session's lock.
    #[cfg(all(feature = "declarations-synced-event", wz_round))]
    pub(super) unsafe fn heard_synced(&self) {
        // SAFETY: the caller's contract.
        unsafe {
            heard(
                &self.shared,
                DeclEventKind::Synced,
                DeclPlane::Subscribers,
                0,
                "",
                None,
            )
        };
    }

    /// The face whose frame was just dispatched told that its peer ended its initial
    /// declarations.
    #[cfg(all(feature = "declarations-synced-event", not(wz_round)))]
    pub(super) fn heard_synced(&self) {
        heard(
            &self.shared,
            DeclEventKind::Synced,
            DeclPlane::Subscribers,
            0,
            "",
        );
    }
}

/// The observer the application layer tells what a peer declares and retracts of one plane, which
/// holds it for the watches: the plane and the watches, held in the row of the
/// observer list it is installed in, so installing a pair of them for a watch allocates nothing.
pub(super) struct WatchObserver {
    plane: DeclPlane,
    shared: Arc<Shared>,
}

// The arena's plan lays the observer lists out for the heap profile's boxed observers
// (`crate::arena`), so this observer takes no more room in a row, nor a stricter alignment.
const _: () = assert!(
    core::mem::size_of::<WatchObserver>() <= core::mem::size_of::<BoxedDeclSink>()
        && core::mem::align_of::<WatchObserver>() <= core::mem::align_of::<BoxedDeclSink>()
);

impl DeclSink for WatchObserver {
    fn on_declared(&mut self, decl: &dyn DeclView) {
        #[cfg(not(wz_round))]
        heard(
            &self.shared,
            DeclEventKind::Declared,
            self.plane,
            decl.id(),
            decl.keyexpr(),
        );
        #[cfg(wz_round)]
        // SAFETY: the application layer tells its observers as a frame is dispatched, under the
        // session's lock.
        unsafe {
            heard(
                &self.shared,
                DeclEventKind::Declared,
                self.plane,
                decl.id(),
                decl.keyexpr(),
                decl.keyexpr_held(),
            )
        };
    }
}

impl UndeclSink for WatchObserver {
    // A retraction of a subscriber or a queryable names the key its declaration was made on, which
    // a keyed watch is judged by and the event carries.
    fn on_undeclared_of(&mut self, undecl: &dyn DeclView) {
        #[cfg(not(wz_round))]
        heard(
            &self.shared,
            DeclEventKind::Undeclared,
            self.plane,
            undecl.id(),
            undecl.keyexpr(),
        );
        #[cfg(wz_round)]
        // SAFETY: as `on_declared`.
        unsafe {
            heard(
                &self.shared,
                DeclEventKind::Undeclared,
                self.plane,
                undecl.id(),
                undecl.keyexpr(),
                undecl.keyexpr_held(),
            )
        };
    }

    // A token's retraction, of which the liveliness plane keeps no table: no key.
    fn on_undeclared(&mut self, id: u64) {
        #[cfg(not(wz_round))]
        heard(&self.shared, DeclEventKind::Undeclared, self.plane, id, "");
        #[cfg(wz_round)]
        // SAFETY: as `on_declared`.
        unsafe {
            heard(
                &self.shared,
                DeclEventKind::Undeclared,
                self.plane,
                id,
                "",
                None,
            )
        };
    }
}

/// The observer that holds what a peer declares and retracts of `plane` for the watches.
fn observer(plane: DeclPlane, shared: &Arc<Shared>) -> WatchObserver {
    WatchObserver {
        plane,
        shared: Arc::clone(shared),
    }
}

/// Install in `app` the two observers of `plane`, both or neither.
fn install<
    K: ObserverSinks<Declared = WatchObserver, Undeclared = WatchObserver>,
    P: Storage,
    M: MatchingReport,
>(
    app: &mut SlotObserverOf<K, P, M>,
    plane: DeclPlane,
    shared: &Arc<Shared>,
) -> Result<Observers, Declined> {
    let declared = observer(plane, shared);
    let undeclared = observer(plane, shared);
    let (declared, undeclared) = match plane {
        DeclPlane::Subscribers => {
            let tables = &mut app.remote_subscribers;
            let declared = tables
                .on_subscriber_declared_sink(declared)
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
                .on_queryable_declared_sink(declared)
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
                .on_token_declared_sink(declared)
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
    K: ObserverSinks<Declared = WatchObserver, Undeclared = WatchObserver>,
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

#[cfg(test)]
mod tests {
    use super::*;
    /// A store of keys for the watches' keys, of the form the build's tables take: a key arena of
    /// its own where they take their memory at the open, and a budget's handle with room for a
    /// watch's key where they take it on use.
    #[cfg(not(wz_on_use))]
    fn keys() -> KeyStore {
        let bytes = wz_session_core::key_arena::KeySpace::span_bytes(256).expect("a small arena");
        crate::arena::leaked_arena(bytes)
            .lend_keys(256, SessionLimits::defaults().max_keyexpr_bytes_held())
            .expect("the arena holds the key arena")
    }

    /// See the form whose tables take their memory at the open.
    #[cfg(wz_on_use)]
    fn keys() -> KeyStore {
        let budget = alloc::boxed::Box::leak(alloc::boxed::Box::new(
            wz_session_core::on_use::KeyBudget::new(
                256,
                SessionLimits::defaults().max_keyexpr_bytes_held(),
            ),
        ));
        // SAFETY: the budget is leaked: it neither moves nor is let go of while any key lives.
        unsafe { budget.keys() }
    }
    #[cfg(any(feature = "query", feature = "queryable", not(wz_round)))]
    use wz_session_core::decl_sink::BorrowedDecl;

    use super::super::registry::CoopSinks;

    /// The application's tables as this engine binds them, in the heap profile's storage: its
    /// observers are the watches' own ([`WatchObserver`]), as the registry's are.
    type SlotObserver = SlotObserverOf<CoopSinks>;

    #[cfg(any(feature = "query", feature = "queryable", not(wz_round)))]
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

    /// As many watches as the build holds, their events held in a round of `events` records.
    #[cfg(wz_round)]
    fn over(events: usize) -> (DeclWatches, PlacedRef<Round>) {
        let round = crate::round::leaked(events);
        (
            DeclWatches::holding(caps::MAX_DECL_WATCHES, longest(), &round),
            round,
        )
    }

    /// No watch, and room for `rows` of them, at most the build's.
    #[cfg(wz_round)]
    fn watches_of(rows: usize) -> DeclWatches {
        DeclWatches::holding(rows, longest(), &crate::round::leaked(2))
    }

    /// No watch, and room for `rows` of them, at most the build's.
    #[cfg(not(wz_round))]
    fn watches_of(rows: usize) -> DeclWatches {
        DeclWatches::holding(rows, longest())
    }

    /// The watches the session's `limits` admit.
    #[cfg(wz_round)]
    fn under(limits: &SessionLimits) -> Result<DeclWatches, LendRefused> {
        DeclWatches::under(limits, &crate::round::leaked(1))
    }

    /// The watches the session's `limits` admit.
    #[cfg(not(wz_round))]
    fn under(limits: &SessionLimits) -> Result<DeclWatches, LendRefused> {
        DeclWatches::under(limits)
    }

    /// Hand out every call the watches are owed now, as the delivery after a record does: how
    /// many calls were made.
    #[cfg(not(wz_round))]
    fn hand_all(watches: &DeclWatches) -> usize {
        let mut told = Told::default();
        let mut calls: usize = 0;
        while let Some(call) = watches.next_call(no_faces, &mut told) {
            call.hand(told.event());
            call.end();
            calls = calls.saturating_add(1);
        }
        calls
    }

    /// No face: a session whose link is not up yet.
    fn no_faces() -> core::iter::Empty<(&'static FaceRow, Option<SessionZid>)> {
        core::iter::empty()
    }

    /// Watch `plane` through `sink` in a table with room for it, caught up on no face.
    fn added<
        K: ObserverSinks<Declared = WatchObserver, Undeclared = WatchObserver>,
        P: Storage,
        M: MatchingReport,
    >(
        watches: &DeclWatches,
        app: &mut SlotObserverOf<K, P, M>,
        plane: DeclPlane,
        sink: DeclWatchSink,
    ) -> DeclWatchId {
        added_on(watches, app, plane, DeclWatchKey::default(), sink)
    }

    /// Watch `plane` on `key` through `sink` in a table with room for it, caught up on no face.
    fn added_on<
        K: ObserverSinks<Declared = WatchObserver, Undeclared = WatchObserver>,
        P: Storage,
        M: MatchingReport,
    >(
        watches: &DeclWatches,
        app: &mut SlotObserverOf<K, P, M>,
        plane: DeclPlane,
        key: DeclWatchKey<'_>,
        sink: DeclWatchSink,
    ) -> DeclWatchId {
        let id = match watches.add(app, plane, key, &keys(), sink) {
            Ok(id) => id,
            Err((refused, _)) => panic!("a table with room refused the watch: {refused:?}"),
        };
        #[cfg(wz_round)]
        // SAFETY: the test is the session's one thread, as a holder of its lock is.
        unsafe {
            watches.tell_owed(no_faces)
        };
        #[cfg(not(wz_round))]
        hand_all(watches);
        id
    }

    /// Seal the round and hand it out: whether it held anything.
    #[cfg(wz_round)]
    fn hand(round: &Round) -> bool {
        // SAFETY: the test is the session's one thread, as a holder of its lock is.
        unsafe { round.seal() };
        round.deliver()
    }

    /// The declaration `id` of `plane` on `keyexpr`, told as an observer is told it.
    #[cfg(any(feature = "query", feature = "queryable", not(wz_round)))]
    fn declared(watches: &DeclWatches, plane: DeclPlane, id: u64, keyexpr: &str) {
        observer(plane, &watches.shared).on_declared(&BorrowedDecl {
            id,
            keyexpr,
            held: None,
        });
    }

    /// The undeclaration of `id` of a subscriber, told as an observer is told it.
    fn undeclared(watches: &DeclWatches, id: u64) {
        observer(DeclPlane::Subscribers, &watches.shared).on_undeclared(id);
    }

    /// The undeclaration of the subscriber `id` declared on `keyexpr`, told as the peer's table
    /// of subscribers tells it.
    #[cfg(any(feature = "query", feature = "queryable", not(wz_round)))]
    fn retracted(watches: &DeclWatches, id: u64, keyexpr: &str) {
        observer(DeclPlane::Subscribers, &watches.shared).on_undeclared_of(&BorrowedDecl {
            id,
            keyexpr,
            held: None,
        });
    }

    /// The events a keyed watch and a watch of every key beside it are told of a declaration and
    /// its retraction on `keyexpr`, printed.
    #[cfg(any(feature = "query", feature = "queryable", not(wz_round)))]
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

    /// A watch narrowed to a key is told a declaration and its retraction on a key that intersects
    /// its own, the retraction judged by the key the peer's table names, and none of another key;
    /// a watch of every key beside it is told both. Turned red by a key not judged, or a
    /// retraction told with no key.
    #[cfg(not(wz_round))]
    #[test]
    fn a_keyed_watch_is_told_only_what_intersects_its_key_for_the_read() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        let (keyed, keyed_log) = recording();
        let (every, every_log) = recording();
        let narrowed = DeclWatchKey {
            keyexpr: Some("demo/k/*"),
        };
        added_on(&watches, &mut app, DeclPlane::Subscribers, narrowed, keyed);
        added(&watches, &mut app, DeclPlane::Subscribers, every);
        for (id, keyexpr) in [(1, "demo/k/a"), (2, "other/a")] {
            watches.hear_link(|| None);
            declared(&watches, DeclPlane::Subscribers, id, keyexpr);
            retracted(&watches, id, keyexpr);
            watches.heard_all();
            hand_all(&watches);
        }
        assert_eq!(*lock(&keyed_log), told_of(1, "demo/k/a"));
        let every_told: Vec<String> = told_of(1, "demo/k/a")
            .into_iter()
            .chain(told_of(2, "other/a"))
            .collect();
        assert_eq!(*lock(&every_log), every_told);
    }

    /// The round's twin of the test above.
    #[cfg(all(wz_round, any(feature = "query", feature = "queryable")))]
    #[test]
    fn a_keyed_watch_is_told_only_what_intersects_its_key() {
        let (watches, round) = over(4);
        let mut app = SlotObserver::new();
        let (keyed, keyed_log) = recording();
        let (every, every_log) = recording();
        let narrowed = DeclWatchKey {
            keyexpr: Some("demo/k/*"),
        };
        added_on(&watches, &mut app, DeclPlane::Subscribers, narrowed, keyed);
        added(&watches, &mut app, DeclPlane::Subscribers, every);
        for (id, keyexpr) in [(1, "demo/k/a"), (2, "other/a")] {
            watches.hear_link(|| None);
            declared(&watches, DeclPlane::Subscribers, id, keyexpr);
            retracted(&watches, id, keyexpr);
            watches.heard_all();
            assert!(hand(&round));
        }
        assert_eq!(*lock(&keyed_log), told_of(1, "demo/k/a"));
        let every_told: Vec<String> = told_of(1, "demo/k/a")
            .into_iter()
            .chain(told_of(2, "other/a"))
            .collect();
        assert_eq!(*lock(&every_log), every_told);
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

    /// An event a link's frame told is held for each watch of its kind and for none of another
    /// kind, named as the link's peer where the build names peers; one a group's frame told is
    /// held for no one.
    #[cfg(any(feature = "query", feature = "queryable"))]
    #[cfg(wz_round)]
    #[test]
    fn a_links_event_reaches_the_watches_of_its_kind_and_a_groups_none() {
        let (watches, round) = over(4);
        let mut app = SlotObserver::new();
        let (queryables, heard) = recording();
        let (subscribers, unheard) = recording();
        added(&watches, &mut app, DeclPlane::Queryables, queryables);
        added(&watches, &mut app, DeclPlane::Subscribers, subscribers);

        watches.hear_link(|| SessionZid::new(&PEER).ok());
        declared(&watches, DeclPlane::Queryables, 4, "demo/q");
        watches.heard_all();
        assert!(hand(&round), "the event is a record of the round");
        let expected_peer = if cfg!(feature = "remote-declaration-watch") {
            Some(&PEER[..])
        } else {
            None
        };
        assert_eq!(
            *lock(&heard),
            [printed(DeclWatchEvent::Declared {
                id: 4,
                keyexpr: "demo/q",
                peer: expected_peer,
                phase: DeclPhase::Live,
            })]
        );
        assert!(
            lock(&unheard).is_empty(),
            "a subscriber watch hears no queryable"
        );

        declared(&watches, DeclPlane::Queryables, 5, "demo/q2");
        assert!(!hand(&round), "a group's event is held for no one");
        assert_eq!(lock(&heard).len(), 1);
    }

    /// A link's frame reads no peer while no watch is declared, and what it tells is held for no
    /// one.
    #[cfg(wz_round)]
    #[test]
    fn a_frame_no_watch_hears_reads_no_peer_and_holds_nothing() {
        let (watches, round) = over(2);
        watches.hear_link(|| panic!("no watch, so no peer is read"));
        undeclared(&watches, 1);
        watches.heard_all();
        assert!(!hand(&round));
        assert!(!watches.owes());
    }

    /// One event a frame told takes one record of the round, which every watch it reaches joins.
    #[cfg(wz_round)]
    #[test]
    fn one_record_holds_an_event_for_every_watch_it_reaches() {
        let (watches, round) = over(2);
        let mut app = SlotObserver::new();
        let (first, first_log) = recording();
        let (second, second_log) = recording();
        added(&watches, &mut app, DeclPlane::Subscribers, first);
        added(&watches, &mut app, DeclPlane::Subscribers, second);
        watches.hear_link(|| None);
        undeclared(&watches, 3);
        watches.heard_all();
        // SAFETY: the test is the session's one thread, as a holder of its lock is.
        unsafe {
            assert!(round.has_room_for(1, 0), "one record of two is taken");
            assert!(!round.has_room_for(2, 0), "and only one");
        }
        assert!(hand(&round));
        let told = [printed(DeclWatchEvent::Undeclared {
            id: 3,
            keyexpr: "",
            peer: None,
        })];
        assert_eq!(*lock(&first_log), told);
        assert_eq!(*lock(&second_log), told);
    }

    /// An event the round has no room for is told as a loss ahead of the watch's next event, and a
    /// loss no event follows is told by the next round that has room for it.
    #[cfg(wz_round)]
    #[test]
    fn an_event_with_no_room_is_told_as_a_loss_by_the_next_round() {
        let (watches, round) = over(2);
        let mut app = SlotObserver::new();
        let (sink, log) = recording();
        added(&watches, &mut app, DeclPlane::Subscribers, sink);
        watches.hear_link(|| None);
        for id in [1, 2, 3] {
            undeclared(&watches, id);
        }
        watches.heard_all();
        assert!(watches.owes(), "the third found no room");
        assert!(hand(&round));
        watches.hear_link(|| None);
        undeclared(&watches, 4);
        watches.heard_all();
        assert!(hand(&round));
        let undeclared_as = |id| {
            printed(DeclWatchEvent::Undeclared {
                id,
                keyexpr: "",
                peer: None,
            })
        };
        assert_eq!(
            *lock(&log),
            [
                undeclared_as(1),
                undeclared_as(2),
                printed(DeclWatchEvent::Lost { count: 1 }),
                undeclared_as(4),
            ]
        );
        assert!(!watches.owes());

        let (watches, round) = over(1);
        let mut app = SlotObserver::new();
        let (sink, log) = recording();
        added(&watches, &mut app, DeclPlane::Subscribers, sink);
        watches.hear_link(|| None);
        undeclared(&watches, 1);
        undeclared(&watches, 2);
        watches.heard_all();
        assert!(hand(&round));
        assert!(watches.owes());
        // SAFETY: the test is the session's one thread, as a holder of its lock is.
        unsafe { watches.tell_owed(no_faces) };
        assert!(hand(&round));
        assert_eq!(
            *lock(&log),
            [undeclared_as(1), printed(DeclWatchEvent::Lost { count: 1 })]
        );
        assert!(!watches.owes());
    }

    /// A watch declared while the round is handed out (from inside a callback) is declared, owed
    /// its catch-up, which the next round that has room for it holds; until then it is told no live
    /// event, which the catch-up, read off the peers' tables then, holds.
    #[cfg(wz_round)]
    #[test]
    fn a_watch_declared_while_the_round_is_handed_out_is_caught_up_by_the_next() {
        let (watches, round) = over(4);
        let mut app = SlotObserver::new();
        let (first, first_log) = recording();
        added(&watches, &mut app, DeclPlane::Subscribers, first);
        watches.hear_link(|| None);
        undeclared(&watches, 1);
        watches.heard_all();
        // SAFETY: the test is the session's one thread, as a holder of its lock is.
        unsafe { round.seal() };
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
            "a round handed out refuses no watch"
        );
        // SAFETY: as above.
        unsafe { watches.tell_owed(no_faces) };
        assert!(watches.owes(), "the sealed round took no catch-up");
        assert!(round.deliver());

        watches.hear_link(|| None);
        undeclared(&watches, 4);
        // SAFETY: as above.
        unsafe { watches.tell_owed(no_faces) };
        assert!(!watches.owes(), "the next round took the catch-up");
        undeclared(&watches, 5);
        watches.heard_all();
        assert!(hand(&round));
        let undeclared_as = |id| {
            printed(DeclWatchEvent::Undeclared {
                id,
                keyexpr: "",
                peer: None,
            })
        };
        assert_eq!(
            *lock(&first_log),
            [undeclared_as(1), undeclared_as(4), undeclared_as(5)]
        );
        assert_eq!(
            *lock(&late_log),
            [undeclared_as(5)],
            "told no live event before its catch-up"
        );
    }

    /// An undeclared watch is handed nothing the round still holds for it, the observers of its
    /// kind leave with the last watch of that kind, and a second undeclare finds none.
    #[cfg(wz_round)]
    #[test]
    fn an_undeclared_watch_is_handed_nothing_and_takes_its_observers_with_it() {
        let (watches, round) = over(2);
        let mut app = SlotObserver::new();
        let (sink, log) = recording();
        let id = added(&watches, &mut app, DeclPlane::Subscribers, sink);
        assert_eq!(app.remote_subscribers.on_decl_len(), 1);
        let (second, _) = recording();
        let other = added(&watches, &mut app, DeclPlane::Subscribers, second);
        assert_eq!(
            app.remote_subscribers.on_decl_len(),
            1,
            "one pair of observers for every watch of the kind"
        );
        assert!(matches!(watches.undeclare(&mut app, other), Some(Some(_))));
        assert_eq!(
            app.remote_subscribers.on_decl_len(),
            1,
            "the other watch of the kind keeps them"
        );
        watches.hear_link(|| None);
        undeclared(&watches, 9);
        watches.heard_all();

        assert!(matches!(watches.undeclare(&mut app, id), Some(Some(_))));
        assert!(hand(&round), "the round held the event");
        assert!(lock(&log).is_empty(), "and handed it to no one");
        assert_eq!(Arc::strong_count(&log), 1, "the sink was let go of");
        assert_eq!(app.remote_subscribers.on_decl_len(), 0);
        assert_eq!(app.remote_subscribers.on_undecl_len(), 0);
        assert!(watches.undeclare(&mut app, id).is_none());
    }

    /// A close hands back every sink, and the round hands nothing it still held to them.
    #[cfg(wz_round)]
    #[test]
    fn a_close_gives_back_every_sink_and_hands_nothing_more() {
        let (watches, round) = over(2);
        let mut app = SlotObserver::new();
        let (sink, log) = recording();
        added(&watches, &mut app, DeclPlane::Subscribers, sink);
        watches.hear_link(|| None);
        undeclared(&watches, 2);
        assert_eq!(watches.close().count(), 1);
        undeclared(&watches, 3);
        assert!(
            hand(&round),
            "the round held the event told before the close"
        );
        assert!(lock(&log).is_empty());
        assert_eq!(
            Arc::strong_count(&log),
            1,
            "the table holds the sink no more"
        );
    }

    /// A sink is out of its cell for its call: a watch undeclared then hands the undeclare no
    /// sink, and the call lets go of the sink as it returns, since the watch went.
    #[test]
    fn a_watch_undeclared_during_its_call_leaves_its_sink_with_the_caller() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        let (sink, log) = recording();
        let id = added(&watches, &mut app, DeclPlane::Subscribers, sink);
        let cell = {
            let table = lock(&watches.shared.table);
            let row = table
                .rows
                .iter()
                .find(|row| row.watch.is_some())
                .expect("the watch's row");
            Arc::clone(&row.cell)
        };
        let out = lock(&cell.slot)
            .sink
            .take()
            .expect("the sink is in its cell");
        assert!(
            matches!(watches.undeclare(&mut app, id), Some(None)),
            "the watch is found, its sink out for a call"
        );
        lock(&cell.slot).sink = Some(out);

        // A call that finds its watch gone hands nothing; one whose watch goes during the call
        // lets go of the sink as it returns.
        let call = WatchCall::begun(&cell);
        call.hand(lost(1));
        assert!(lock(&log).is_empty(), "a gone watch is handed nothing");
        assert!(!call.end());

        let inner = Arc::clone(&cell);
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
        };
        let call = WatchCall::begun(&cell);
        call.hand(lost(2));
        assert_eq!(
            *lock(&went_log),
            [true],
            "the sink was out of its cell for the call"
        );
        assert!(lock(&cell.slot).sink.is_none(), "the caller let go of it");
        assert!(!call.end());
        assert_eq!(
            Arc::strong_count(&cell),
            2,
            "the row and the test hold the cell; the sink and the calls let it go"
        );
    }

    /// A row a call of its undeclared watch is still owed on is not taken by another watch until
    /// the round has made the call.
    #[cfg(wz_round)]
    #[test]
    fn a_row_is_not_taken_while_a_call_of_its_last_watch_is_owed() {
        let round = crate::round::leaked(2);
        let watches = DeclWatches::holding(1, longest(), &round);
        let mut app = SlotObserver::new();
        let (first, _first_log) = recording();
        let id = added(&watches, &mut app, DeclPlane::Subscribers, first);
        watches.hear_link(|| None);
        undeclared(&watches, 1);
        watches.heard_all();
        assert!(watches.undeclare(&mut app, id).is_some());
        let (second, second_log) = recording();
        let Err((refused, handed_back)) = watches.add(
            &mut app,
            DeclPlane::Subscribers,
            DeclWatchKey::default(),
            &keys(),
            second,
        ) else {
            panic!("the one row's cell is held by the call the round owes");
        };
        assert_eq!(refused, Declined::TableFull);
        assert!(hand(&round));
        assert!(
            watches
                .add(
                    &mut app,
                    DeclPlane::Subscribers,
                    DeclWatchKey::default(),
                    &keys(),
                    handed_back
                )
                .is_ok(),
            "the call ended, so the row is free"
        );
        assert!(lock(&second_log).is_empty());
    }

    /// The watches keep no key's bytes of their own: a row is a few words and the count of the
    /// block its key lies in, which the session's store of keys holds, and the key of an event
    /// lies in the round. Turned red by a row that copies a key into itself.
    #[test]
    fn a_watch_row_holds_no_key() {
        assert!(
            core::mem::size_of::<Row>()
                <= 6 * core::mem::size_of::<u64>() + core::mem::size_of::<Option<RowKey>>()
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
            let table = lock(&watches.shared.table);
            assert!(table.observers.is_empty());
            assert_eq!(table.watches().count(), 0, "no row is taken");
        }
        let (sink, _log) = recording();
        added(&watches, &mut app, DeclPlane::Subscribers, sink);
        assert_eq!(app.remote_subscribers.on_decl_len(), 1);
    }

    /// A watch past the rows the session's limit admits is refused with its sink handed back,
    /// nothing installed for it, and the row an undeclared watch leaves takes the next one.
    #[test]
    fn a_watch_past_the_sessions_limit_is_refused_until_a_row_comes_back() {
        let watches = watches_of(1);
        let mut app = SlotObserver::new();
        let (first, _first_log) = recording();
        let id = added(&watches, &mut app, DeclPlane::Subscribers, first);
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
        assert!(watches.undeclare(&mut app, id).is_some());
        let (third, _third_log) = recording();
        added(&watches, &mut app, DeclPlane::Subscribers, third);
        assert_eq!(lock(&watches.shared.table).watches().count(), 1);
    }

    /// A watch past the last id is refused, and installs nothing.
    ///
    /// # Control
    ///
    /// An `add` that wraps `next_id` to zero, or installs the observers before it reads the id,
    /// reds the assertions.
    #[test]
    fn a_watch_past_the_last_id_is_refused_and_installs_nothing() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        lock(&watches.shared.table).next_id = DeclWatchId::MAX;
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
            lock(&watches.shared.table).watches().count(),
            0,
            "no row taken"
        );
    }

    /// The session's limit sets the rows a table admits, under the build's.
    #[test]
    fn the_sessions_limit_sets_the_rows_under_the_builds() {
        let mut limits = SessionLimits::defaults();
        limits
            .select_max_decl_watches(Quota::at_most(1))
            .expect("one watch is within every build's domain");
        let lowered = under(&limits).expect("limits under the build's");
        assert_eq!(lock(&lowered.shared.table).most, 1);
        let defaults = SessionLimits::defaults();
        let built = under(&defaults).expect("the build's own");
        let within =
            |value: Quota, ceiling: usize| value.most().map_or(ceiling, |most| most.min(ceiling));
        assert_eq!(
            lock(&built.shared.table).most,
            within(defaults.max_decl_watches(), caps::MAX_DECL_WATCHES)
        );
    }

    /// One caller hands the watches' calls out at a time: a second finds the hand-out taken until
    /// the first lets it go. The CONTROL is the first claim, made on a hand-out no one holds.
    /// Turned red by a claim that does not mark the table, or a let-go that leaves it marked.
    #[cfg(not(wz_round))]
    #[test]
    fn one_caller_hands_the_watches_calls_out_at_a_time() {
        let watches = watches_of(1);
        let first = watches.tell();
        assert!(first.is_some(), "CONTROL: a hand-out no one holds is taken");
        assert!(watches.tell().is_none(), "a second caller finds it taken");
        drop(first);
        assert!(watches.tell().is_some(), "taken again once let go of");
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
    #[cfg(not(wz_round))]
    #[test]
    fn a_links_event_is_copied_and_handed_to_each_watch_it_reaches_after_the_record() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        let (first, first_log) = recording();
        let (second, second_log) = recording();
        added(&watches, &mut app, DeclPlane::Subscribers, first);
        added(&watches, &mut app, DeclPlane::Subscribers, second);
        assert!(!watches.owes(), "caught up on no face");

        watches.hear_link(|| SessionZid::new(&PEER).ok());
        let key = String::from("demo/s");
        declared(&watches, DeclPlane::Subscribers, 4, &key);
        watches.heard_all();
        drop(key);
        assert!(watches.owes(), "held for the delivery after the record");
        assert_eq!(hand_all(&watches), 2, "one call for each watch");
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

        declared(&watches, DeclPlane::Subscribers, 5, "demo/g");
        assert!(!watches.owes(), "a group's event is held for no one");
        assert_eq!(hand_all(&watches), 0);
    }

    /// A link's frame reads no peer while no watch is declared, and what it tells is held for no
    /// one.
    #[cfg(not(wz_round))]
    #[test]
    fn a_frame_no_watch_hears_reads_no_peer_and_holds_nothing_for_the_read() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        watches.hear_link(|| panic!("no watch, so no peer is read"));
        undeclared(&watches, 1);
        watches.heard_all();
        assert!(!watches.owes());
        assert_eq!(hand_all(&watches), 0);
    }

    /// An event past the room is counted as lost for each watch it reaches, and the loss is told
    /// after the events the room took, ahead of anything the next record brings.
    ///
    /// # Control
    ///
    /// A room that took one event more than `HEARD_EVENTS`, or a loss told ahead of the events it
    /// came after, changes the order the log holds.
    #[cfg(not(wz_round))]
    #[test]
    fn an_event_past_the_room_is_told_as_a_loss_after_what_it_took() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        let (sink, log) = recording();
        added(&watches, &mut app, DeclPlane::Subscribers, sink);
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
            undeclared(&watches, id);
        }
        watches.heard_all();
        assert_eq!(hand_all(&watches), HEARD_EVENTS.saturating_add(1));
        watches.hear_link(|| None);
        undeclared(&watches, 99);
        watches.heard_all();
        assert_eq!(hand_all(&watches), 1);
        let mut expected: Vec<String> = (1..past).map(undeclared_as).collect();
        expected.push(printed(DeclWatchEvent::Lost { count: 1 }));
        expected.push(undeclared_as(99));
        assert_eq!(*lock(&log), expected);
        assert!(!watches.owes());
    }

    /// A key past the bytes the room copies is counted as lost, not cut.
    #[cfg(not(wz_round))]
    #[test]
    fn a_key_past_the_rooms_bytes_is_told_as_a_loss() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        let (sink, log) = recording();
        added(&watches, &mut app, DeclPlane::Subscribers, sink);
        watches.hear_link(|| None);
        let long = "k".repeat(caps::MAX_KEYEXPR_BYTES.saturating_add(1));
        declared(&watches, DeclPlane::Subscribers, 1, &long);
        watches.heard_all();
        assert_eq!(hand_all(&watches), 1);
        assert_eq!(*lock(&log), [printed(DeclWatchEvent::Lost { count: 1 })]);
    }

    /// A watch declared while the room is handed out (from inside a call) is told none of what it
    /// holds, which the catch-up it is owed reads off the peers' tables, and the next record's
    /// events once it is caught up.
    #[cfg(not(wz_round))]
    #[test]
    fn a_watch_declared_while_the_room_is_handed_out_is_told_none_of_it() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        let (first, first_log) = recording();
        added(&watches, &mut app, DeclPlane::Subscribers, first);
        watches.hear_link(|| None);
        undeclared(&watches, 1);
        undeclared(&watches, 2);
        watches.heard_all();
        let mut told = Told::default();
        let call = watches
            .next_call(no_faces, &mut told)
            .expect("the first event");
        call.hand(told.event());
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
        assert_eq!(
            hand_all(&watches),
            1,
            "the second event, to the first watch"
        );
        assert!(!watches.owes(), "the late watch is caught up on no face");

        watches.hear_link(|| None);
        undeclared(&watches, 3);
        watches.heard_all();
        assert_eq!(hand_all(&watches), 2);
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
    #[cfg(not(wz_round))]
    #[test]
    fn an_undeclared_watch_and_a_close_are_handed_nothing_of_the_room() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        let (sink, log) = recording();
        let id = added(&watches, &mut app, DeclPlane::Subscribers, sink);
        watches.hear_link(|| None);
        undeclared(&watches, 9);
        watches.heard_all();
        assert!(matches!(watches.undeclare(&mut app, id), Some(Some(_))));
        assert_eq!(hand_all(&watches), 0);
        assert!(lock(&log).is_empty());
        assert_eq!(Arc::strong_count(&log), 1, "the sink was let go of");
        assert!(!watches.owes());

        let (sink, log) = recording();
        added(&watches, &mut app, DeclPlane::Subscribers, sink);
        watches.hear_link(|| None);
        undeclared(&watches, 3);
        assert_eq!(watches.close().count(), 1);
        assert!(!watches.owes(), "the close let go of what the room held");
        assert_eq!(hand_all(&watches), 0);
        assert!(lock(&log).is_empty());
    }
}
