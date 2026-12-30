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
//! follows the record hands it, where the room holds it, to each watch it reaches a row at a time, in
//! order: the call is claimed under the table's lock and the sink called where its row holds it,
//! outside the lock (decision D8; `DeclWatches::next_call`). One call is out at a time, and one word
//! ([`Marks`]) says whether one is, whether its watch went meanwhile, whether a watch is declared
//! and whether one is owed anything, so a dispatch of a session with no watch takes no lock of theirs.
//!
//! A watch's row lies in a table fixed when the session opens, a row for each watch its
//! `MAX_DECL_WATCHES` admits; a row whose watch went while a call has its sink is taken by no other
//! watch until the sink is let go of. The table is of the build's size, so it lies in the session's state in the image (`StatePlaces::decl_watches`), owned by
//! the state and reached by the engine and the observers by handles that count nothing: the open
//! takes nothing of a heap for it. An event with no room is
//! counted for each watch it would reach and told as the loss of that many ahead of the watch's
//! next event ([`DeclWatchEvent::Lost`]): one a read could not leave where its link holds it
//! (docs/design/reader-stops-for-room.md, section 9). A declaration the peer's table refused is told
//! as the loss of one, held as any event is. A watch is told what the peers hold when it is
//! declared, by a catch-up that walks the peers' tables as they stand and ends by saying how many of
//! them miss a declaration ([`CatchUp`]). A live event of what the walk
//! is still to read is told by the walk, and one of what it went past is told as it is heard
//! ([`Watch::hears`]). The end of a peer's initial declarations is one of them, which the walk reads
//! after the last declaration of the peer's face (`ReadFace::synced_for`). The read walks the
//! catch-up a declaration at a time once the room is handed out, before the link is read again
//! ([`DeclWatches::next_behind`]), so a watch declared from inside a callback is told it by a later
//! hand-out.

#[allow(unused_imports)]
use crate::prelude::*;

use core::cell::UnsafeCell;
use core::mem::MaybeUninit;
use core::ptr::{addr_of_mut, NonNull};
use core::sync::atomic::{AtomicU8, Ordering};
use wz_capi_port::EngineCallbacks;
use wz_capi_port::Refusal as Declined;
use wz_runtime_coop::faces::FacePlaces;
use wz_runtime_coop::ClockSource;
use wz_session_core::bounded::{
    left_empty, BoundedString, LendRefused, Static, Storage, ZeroOption,
};
use wz_session_core::callbacks::DeclWatchCallback;
use wz_session_core::caps;
use wz_session_core::decl_sink::{BoxedDeclSink, DeclSink, DeclView, UndeclSink};
use wz_session_core::decl_watch::heard::{HeardOwed, HeardRoom};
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
use wz_session_core::row_callback::ThreadForm;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::slot_observer::{ObserverSinks, SlotObserverOf};

use super::registry::{FaceId, FaceRow, HeldFace};
use super::KeyStore;
use crate::form::{CoopForm, LockForm, StateGuard, StateLock};

/// How many events the room holds until the delivery after the dispatch hands them out: one a call
/// has out, which it reads where the room holds it, and the one the dispatch of a message makes at
/// most, so the dispatch of a lent record, which is one message, finds room beside a call. A
/// `Declare` carries one body: a declaration, a retraction, or the final that ends the peer's
/// initial declarations. A read beside a call that finds none leaves the Declare where its link holds
/// it (`DirectSink::leaves_declare`), in a build whose threads read beside each other's calls.
const HEARD_EVENTS: usize = 2;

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
/// names, so a keyed watch is told the retraction of each declaration it was told. A declaration the
/// table refused is told as a declaration of its key would be, and one whose key was too long to be
/// read (empty) to every watch of its kind.
fn reaches(kind: DeclEventKind, plane: DeclPlane, keyexpr: &str, watch: &Watch) -> bool {
    match kind {
        DeclEventKind::Declared | DeclEventKind::Initial | DeclEventKind::Undeclared => {
            plane == watch.plane && admits(&watch.key, keyexpr)
        }
        DeclEventKind::Synced => true,
        // What the tables miss is a catch-up's to say while it is not over ([`CatchUp`]).
        DeclEventKind::Lost => {
            plane == watch.plane
                && watch.catch_up == CatchUp::Done
                && (keyexpr.is_empty() || admits(&watch.key, keyexpr))
        }
        DeclEventKind::Missed => false,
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
        DeclEventKind::Lost => DeclWatchEvent::Lost {
            count: event.id,
            initial: false,
        },
        DeclEventKind::Missed => DeclWatchEvent::Lost {
            count: event.id,
            initial: true,
        },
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

/// What the watches are and what is owed them, in one word: read with no lock by a dispatch
/// ([`DeclWatches::hear_link`]) and by the record's end ([`DeclWatches::owes`]), and written with the
/// table's lock held, but for the end of a call ([`Self::end_call`]). So a call is claimed by one
/// caller at a time, and an event held while it is out is read by its caller once it ended, in the
/// one order the word's writes have.
struct Marks(AtomicU8);

/// A watch is declared.
const WATCHED: u8 = 1;
/// The room holds an event.
const HEARD: u8 = 1 << 1;
/// A watch may be owed its catch-up, or the loss of the events the room had no place for.
const BEHIND: u8 = 1 << 2;
/// A call is out: its caller reads its sink where the row holds it, and its event where the room
/// does. Above every other mark, so taking it off the word leaves them as they are.
const CALLING: u8 = 1 << 7;
/// The read of a link stands before a Declare the room had no place for
/// ([`DeclWatches::leave_link`]): it is read on once a call ended.
const LINKS_LEFT: u8 = 1 << 5;
/// The watch of the call that is out went: its sink is let go of after the call. Of no meaning where
/// no call is out, and taken off as the next is claimed.
const LEFT: u8 = 1 << 3;
/// An undeclarer waits for the call that is out, and lets the sink go itself. As [`LEFT`].
const JOINED: u8 = 1 << 4;

impl Marks {
    /// The marks now.
    #[inline]
    fn now(&self) -> u8 {
        self.0.load(Ordering::Acquire)
    }

    /// Put `marks` on, with the table's lock held: the marks before.
    #[inline]
    fn set(&self, marks: u8) -> u8 {
        if <CoopForm as ThreadForm>::OTHER_THREADS {
            self.0.fetch_or(marks, Ordering::AcqRel)
        } else {
            let now = self.now();
            self.write(now | marks);
            now
        }
    }

    /// Take `marks` off, with the table's lock held.
    #[inline]
    fn clear(&self, marks: u8) {
        if <CoopForm as ThreadForm>::OTHER_THREADS {
            self.0.fetch_and(!marks, Ordering::AcqRel);
        } else {
            self.write(self.now() & !marks);
        }
    }

    /// The marks are `marks`: written with the table's lock held while no call is out, when nobody
    /// else writes them.
    #[inline]
    fn write(&self, marks: u8) {
        self.0.store(marks, Ordering::Release);
    }

    /// The call that is out ended, with no lock held: the marks as it ended. What was owed before
    /// it is read by its caller after it, as the marks have one order.
    #[inline]
    fn end_call(&self) -> u8 {
        if <CoopForm as ThreadForm>::OTHER_THREADS {
            self.0.fetch_sub(CALLING, Ordering::AcqRel)
        } else {
            let now = self.now();
            self.write(now.wrapping_sub(CALLING));
            now
        }
    }
}

/// Where a row holds its watch's sink: put there and taken out with the table's lock held and no
/// call of it out, read by the call that is out with no lock held. Empty while no watch has the row
/// and none that had it is still to be let go of, so a row is free by it ([`is_free`]).
struct SinkPlace<W>(UnsafeCell<Option<W>>);

// SAFETY: a sink is read by the one call that is out, and put and taken by the holder of the
// table's lock while none is, each ordered with the other by the table's lock and [`Marks`], so it
// goes from one thread to another and is never reached by two at once.
unsafe impl<W: Send> Sync for SinkPlace<W> {}

impl<W> SinkPlace<W> {
    /// Hold `sink` in the place of what the place held.
    ///
    /// # Safety
    /// The table's lock is held, and no call of the row is out.
    unsafe fn put(&self, sink: W) {
        // SAFETY: the caller's contract: nobody reads the place.
        unsafe { *self.0.get() = Some(sink) };
    }

    /// Take the sink out.
    ///
    /// # Safety
    /// As [`Self::put`].
    unsafe fn take(&self) -> Option<W> {
        // SAFETY: the caller's contract: nobody reads the place.
        unsafe { (*self.0.get()).take() }
    }

    /// The sink where it lies.
    ///
    /// # Safety
    /// The table's lock is held, or the caller's call of the row is out, for as long as it is read.
    unsafe fn lent(&self) -> Option<&W> {
        // SAFETY: the caller's contract: the place is not written meanwhile.
        unsafe { (*self.0.get()).as_ref() }
    }
}

/// What a watch that went leaves its undeclarer, or the close, to let go of with no lock held: its
/// sink, or, while a call of it runs on another thread, the row the call leaves it in.
#[must_use = "a watch that went is let go of, or its sink outlives its undeclare"]
pub(super) struct Gone<'a, W> {
    sink: Option<W>,
    /// The row of a sink a call has out, which the undeclarer waits for.
    joined: Option<Joined<'a, W>>,
}

/// The row of a watch that went while a call of it was out, for its undeclarer to wait on and let
/// the sink go of: taken by no other watch until then, as its sink lies in it.
struct Joined<'a, W> {
    watches: &'a DeclWatches<W>,
    row: usize,
    sink: &'a SinkPlace<W>,
}

impl<W> Gone<'_, W> {
    /// Let go of the watch's sink here, after the call that has it out returns when the
    /// undeclarer waits for it: `join` returns once what it is handed answers `false`, asked
    /// again as the engine is told the call returned. The undeclare returns after its
    /// sink's last call and its drop, as zenoh-pico's undeclaration waits for its closure's
    /// dropper (`_z_sync_group_wait`). The sink is handed to `drops` where one goes here.
    pub(super) fn let_go(
        self,
        join: impl FnOnce(&mut dyn FnMut() -> bool),
        drops: impl Fn(Option<W>),
    ) {
        if self.sink.is_some() {
            drops(self.sink);
        }
        if let Some(Joined { watches, row, sink }) = self.joined {
            join(&mut || watches.is_called(row));
            drops(watches.taken_after_call(sink));
        }
    }
}

/// A call of a watch's sink, which the delivery after a record owes (`DeclWatches::next_call`):
/// claimed under the table's lock, made with no lock held, and the one that is out until it ends.
#[must_use = "a call is made, or the watch is not told its event"]
pub(crate) struct WatchCall<'a, W> {
    watches: &'a DeclWatches<W>,
    sink: &'a SinkPlace<W>,
    /// The event, where the room holds it or its caller does.
    told: &'a Told,
}

impl<W: DeclWatchCallback> WatchCall<'_, W> {
    /// Hand the event to the watch's sink where its row holds it, then end the call: the sink of a
    /// watch that went during it with no one waiting (an undeclare from inside it, or a close made
    /// inside a callback) is let go of here. No lock is held while the sink runs, so it may reach
    /// back into the session. Whether an undeclarer waits for the call, which the caller tells with
    /// no lock held.
    #[must_use = "an undeclarer that waits for the call is told"]
    pub(crate) fn hand(self) -> bool {
        // SAFETY: this call is out until it ends below.
        if let Some(sink) = unsafe { self.sink.lent() } {
            sink.hand(port_event(self.told.event()));
        }
        let (watches, sink) = (self.watches, self.sink);
        // Ended here: its drop would end the call another caller claimed since.
        core::mem::forget(self);
        watches.end_call(sink)
    }
}

impl<W> Drop for WatchCall<'_, W> {
    /// A sink that unwinds ends its call too, so the next is handed out.
    fn drop(&mut self) {
        let _ = self.watches.end_call(self.sink);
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
    catch_up: CatchUp,
    /// The declaration its catch-up told last, by its face and its id ([`next_held`]): what a
    /// catch-up told in parts goes on from, [`UNREAD`] before its first.
    read: (HeldFace, u64),
}

/// How far a watch is told what the peers held as it was declared.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CatchUp {
    /// Owed what the peers hold, of which it is told a live event only behind the walk
    /// ([`Watch::hears`]).
    Reading,
    /// Told all the peers' tables hold, and owed that some miss a declaration ([`missed_by`]).
    Missing,
    /// Owed nothing.
    Done,
}

impl Watch {
    /// Whether it is owed a call past the room: its catch-up, or the loss of what found no place.
    fn is_behind(&self) -> bool {
        self.catch_up != CatchUp::Done || self.lost != 0
    }

    /// Whether an event of the declaration `id` of `face`'s peer, `SYNCED` for the end of its initial
    /// ones, is told this watch as it is heard: one its catch-up went past, or any once it is caught
    /// up. Of what lies ahead the walk tells what
    /// the peer holds when it comes there, so each is told by one of the two and never by both. A link
    /// on the place of a face that went is another face, whose peer the walk reads whole from there.
    /// Asked and moved on under the session's lock, which the peers' tables are written under.
    fn hears(&self, face: HeldFace, id: u64) -> bool {
        let (last, read) = self.read;
        self.catch_up != CatchUp::Reading || face.at() < last.at() || (face == last && id <= read)
    }
}

/// Where a catch-up stands before its first declaration: at the first place, on the face of no id.
/// An `Option` of the pair is a word wider than the pair, which has no spare value for `None`.
const UNREAD: (HeldFace, u64) = (HeldFace::new(0, FaceId::MAX), 0);

/// Where the end of a peer's initial declarations lies among what a catch-up reads of its face: after
/// every id, which the wire holds to 32 bits.
#[cfg(feature = "declarations-synced-event")]
const SYNCED: u64 = u64::MAX;

/// A row: the watch it holds, if any, and the place its sink lies in. The watch is the table's,
/// reached with its lock held ([`Held`]); the sink lies outside the lock, as a call reads it past the
/// lock, where the `&mut` of the table each hold of the lock makes would claim a sink inside it as
/// its alone.
struct Row<W> {
    watch: UnsafeCell<Option<Watch>>,
    sink: SinkPlace<W>,
}

// SAFETY: a row's watch is read and written only with its table's lock held (`Held`), so by one
// thread at a time; its sink is shared as a `SinkPlace` is.
unsafe impl<W> Sync for Row<W>
where
    SinkPlace<W>: Sync,
    Option<Watch>: Send,
{
}

/// Whether a new watch may take a row that holds `watch` and whose sink lies in `sink`: it holds
/// neither. A row whose watch went while a call was out holds its sink until that is let go of.
///
/// # Safety
/// The table's lock is held.
unsafe fn is_free<W>(watch: &Option<Watch>, sink: &SinkPlace<W>) -> bool {
    // SAFETY: the caller's contract.
    watch.is_none() && unsafe { sink.lent() }.is_none()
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
    /// The link's face, which a watch's catch-up stands before or behind ([`Watch::hears`]).
    face: HeldFace,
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
    /// Which of the room's places hold what the dispatch of the last record held for the watches,
    /// until the delivery after it hands it out.
    owed: HeardOwed,
    /// The call that is out, while one is ([`CALLING`]): the last one, once it ended.
    out: Out,
}

/// The call claimed last.
#[derive(Clone, Copy)]
struct Out {
    /// The row of its watch, by its place in the table.
    row: usize,
    /// The place of the room its event lies in, [`HEARD_EVENTS`] for one its caller holds.
    place: usize,
}

/// The place of the room the call that is out reads, by `marks` read under the lock of `table`.
#[inline]
fn read_place(table: &Table, marks: u8) -> Option<usize> {
    (marks & CALLING != 0).then_some(table.out.place)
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

    /// Make a row that holds no watch here.
    ///
    /// # Safety
    /// No row was made here, and nothing reads the place meanwhile. The place is not moved until
    /// the row is dropped in it.
    unsafe fn make(&self) {
        let row = self.0.get().cast::<Row<W>>();
        // SAFETY: the caller's contract; each field is written once, at its place in the row's.
        unsafe {
            addr_of_mut!((*row).watch).write(UnsafeCell::new(None));
            addr_of_mut!((*row).sink).write(SinkPlace(UnsafeCell::new(None)));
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
            addr_of_mut!((*at).owed).write(HeardOwed::NONE);
            addr_of_mut!((*at).out).write(Out {
                row: Self::ROWS,
                place: HEARD_EVENTS,
            });
        }
    }
}

/// The session's declaration watches: the table and the longest key a watch is taken on. Of the
/// build's size, they lie in the session's state in the image (`StatePlaces::decl_watches`),
/// made there once ([`Self::init_at`]) and never moved: the state owns them (a `Placed` owner),
/// so a link's dispatch is handed them, and the engine and the observers installed for them reach
/// them by handles that count nothing ([`PlacedRef`]), which neither outlives the owner's use. Laid
/// out as declared (`repr(C)`): what the open writes, then the rows a watch writes, and last the room
/// of the events, as long as the longest key of each, which it leaves unwritten.
#[repr(C)]
pub(super) struct DeclWatches<W> {
    table: StateLock<Table>,
    /// The link being dispatched, while one is and a watch is declared; none while a group's frame
    /// is.
    hearing: HearingPlace,
    /// The longest key a watch is taken on, the session's `MAX_KEYEXPR_BYTES` as its limits hold
    /// it: a key no row of the session holds is refused before the table is locked.
    longest_key: Quota,
    marks: Marks,
    /// A row for each watch the build holds at most, made as the first watch takes it
    /// ([`Held::made`]): its watch reached with the table's lock held, its sink outside the lock
    /// ([`Row`]).
    rows: WatchRows<W>,
    /// The events the dispatch of a record holds, which the table names ([`HeardOwed`]). Outside its
    /// lock, as a call reads its own past the lock.
    room: HeardRoom<Told, HEARD_EVENTS, { caps::MAX_DECL_WATCHES }>,
}

/// Where the link being dispatched is kept, read and written under the session's lock alone.
struct HearingPlace(UnsafeCell<Option<Hearing>>);

// SAFETY: read and written only by a holder of the session's lock (`DeclWatches::hear_link`,
// `DeclWatches::heard_all`, `DeclWatches::add`, and the observers a dispatch tells, `heard`), so by
// one thread at a time.
unsafe impl Sync for HearingPlace {}

impl<W> DeclWatches<W> {
    /// The table, its lock held until the guard drops.
    #[inline]
    fn table(&self) -> StateGuard<'_, Table> {
        <CoopForm as LockForm>::lock(&self.table)
    }

    /// The rows made, each watch read through `held`, the token of the table's lock, which is held
    /// for as long as the walk.
    fn each<'s: 't, 't>(
        &'s self,
        held: &'t Held,
    ) -> impl Iterator<Item = (&'t Option<Watch>, &'s SinkPlace<W>)> + 't {
        self.rows.iter().take(usize::from(held.made)).map(
            |row| -> (&'t Option<Watch>, &'s SinkPlace<W>) {
                // SAFETY: a row below the count was made and is let go of with the watches alone.
                let row = unsafe { row.row() };
                // SAFETY: the table's lock is held for `'t` (`Held`), and a write of a watch borrows
                // its token whole, so none is under way.
                (unsafe { &*row.watch.get() }, &row.sink)
            },
        )
    }

    /// The rows made, each watch written through `held`, the token of the table's lock, which is
    /// held for as long as the walk: borrowed whole, so the walk is the one way to any watch.
    fn each_mut<'s: 't, 't>(
        &'s self,
        held: &'t mut Held,
    ) -> impl Iterator<Item = (&'t mut Option<Watch>, &'s SinkPlace<W>)> + 't {
        self.rows.iter().take(usize::from(held.made)).map(
            |row| -> (&'t mut Option<Watch>, &'s SinkPlace<W>) {
                // SAFETY: as in `Self::each`.
                let row = unsafe { row.row() };
                // SAFETY: the table's lock is held for `'t` (`Held`), whose token the walk borrows
                // whole, and it hands each row's watch once.
                (unsafe { &mut *row.watch.get() }, &row.sink)
            },
        )
    }

    /// The row a new watch takes, of the first `most`: one made that is free ([`is_free`]), else
    /// the next, made now; `None` where each is held.
    fn free_row<'s: 't, 't>(
        &'s self,
        held: &'t mut Held,
        most: usize,
    ) -> Option<(&'t mut Option<Watch>, &'s SinkPlace<W>)> {
        let made = usize::from(held.made);
        let at = self
            .each(held)
            // SAFETY: the table's lock is held (`Held`).
            .position(|(watch, sink)| unsafe { is_free(watch, sink) })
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

    /// Hold `kind` of the declaration `id` on `keyexpr` from `peer`, for the rows `reached`, after what
    /// the room of `table`, this one's, holds: whether it took it, which it does not when full, its
    /// next place read by the call that is out counted as held, or for a key past its bytes.
    fn hold(
        &self,
        table: &mut Table,
        reached: Reached,
        kind: DeclEventKind,
        id: u64,
        keyexpr: &str,
        peer: Option<SessionZid>,
    ) -> bool {
        let read = read_place(table, self.marks.now());
        // SAFETY: the table's lock is held, and it says which place the call that is out reads.
        let took = unsafe {
            (self.room).hold(&mut table.owed, read, reached, |told| {
                told.set(kind, id, keyexpr, peer)
            })
        };
        if !took {
            return false;
        }
        self.marks.set(HEARD);
        true
    }

    /// End the call of the row whose sink lies in `sink`, which is out: whether an undeclarer waits
    /// for it. The sink of a watch that went during it with no one waiting is let go of here.
    #[inline]
    fn end_call(&self, sink: &SinkPlace<W>) -> bool {
        let ended = self.marks.end_call();
        if ended & LEFT == 0 {
            return false;
        }
        if ended & JOINED == 0 {
            drop(self.taken_after_call(sink));
        }
        ended & JOINED != 0
    }

    /// The sink of a watch that went while a call of it was out, taken out of its row after the call
    /// for the caller to let go of with no lock held: the row is another watch's to take from here.
    #[cold]
    #[inline(never)]
    fn taken_after_call(&self, sink: &SinkPlace<W>) -> Option<W> {
        let table = self.table();
        // SAFETY: the table's lock is held; the row's last call ended, and none is claimed of a row
        // with no watch.
        let taken = unsafe { sink.take() };
        drop(table);
        taken
    }

    /// Whether the call that is out is of the watch that had the row at `row`.
    fn is_called(&self, row: usize) -> bool {
        let table = self.table();
        let called = table.out.row == row && self.marks.now() & CALLING != 0;
        drop(table);
        called
    }

    /// What the watch of the row at `row`, whose sink lies in `sink` and which was just taken out of
    /// the table whose lock is held and whose last call is `out`, leaves its undeclarer: its sink, or,
    /// while a call has it out, the call to wait for when the undeclarer `joins`, and otherwise
    /// nothing, as the call lets the sink go itself.
    fn leave<'a>(
        &'a self,
        out: Out,
        row: usize,
        sink: &'a SinkPlace<W>,
        joins: bool,
    ) -> Gone<'a, W> {
        let went = if joins { LEFT | JOINED } else { LEFT };
        if out.row == row && self.marks.set(went) & CALLING != 0 {
            return Gone {
                sink: None,
                joined: joins.then_some(Joined {
                    watches: self,
                    row,
                    sink,
                }),
            };
        }
        Gone {
            // SAFETY: the table's lock is held (the caller's), under which alone a call is claimed,
            // and none of this row is out.
            sink: unsafe { sink.take() },
            joined: None,
        }
    }
}

impl<W> Drop for DeclWatches<W> {
    /// The rows made go; a place none was made in holds nothing.
    fn drop(&mut self) {
        let made = usize::from(<CoopForm as LockForm>::get_mut(&mut self.table).held.made);
        for place in self.rows.iter_mut().take(made) {
            // SAFETY: a row below the count was made in its place, and goes here alone.
            unsafe { place.0.get_mut().assume_init_drop() };
        }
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

/// A face of the session as a catch-up reads it.
pub(super) struct ReadFace<'f> {
    face: HeldFace,
    /// What its peer declared.
    tables: &'f FaceRow,
    /// The name its events are told as its peer's by.
    peer: Option<SessionZid>,
    /// The number of the last watch declared before its peer ended its initial declarations, read
    /// while they are over (`registry::Told::synced_at`).
    #[cfg(feature = "declarations-synced-event")]
    synced_at: u32,
}

#[cfg(feature = "declarations-synced-event")]
impl ReadFace<'_> {
    /// Whether `watch` is told that the peer ended its initial declarations: they are over, and it was
    /// declared before they were. The numbers the watches are given are the clock both are read by
    /// (Lamport's logical clock): each is given, and the last of them kept of the face, under the
    /// session's lock.
    fn synced_for(&self, watch: &Watch) -> bool {
        let number = watch.id & ((1 << WATCH_NUMBER_BITS) - 1);
        self.tables
            .peer
            .remote_subscribers()
            .initial_declarations_final()
            && number <= DeclWatchId::from(self.synced_at)
    }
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

/// How many of the peers of `faces` declared something of `plane` their tables do not hold, or may
/// have: at least so many declarations a watch of `plane` is not told, on keys nobody kept.
fn missed_by<'f, I>(plane: DeclPlane, faces: &impl Fn() -> I) -> u64
where
    I: Iterator<Item = ReadFace<'f>>,
{
    let mut missing = 0_u64;
    for ReadFace { tables, .. } in faces() {
        let misses = match plane {
            DeclPlane::Subscribers => tables.peer.remote_subscribers().misses(),
            #[cfg(any(feature = "query", feature = "queryable"))]
            DeclPlane::Queryables => tables.peer.remote_queryables().misses(),
            #[cfg(not(any(feature = "query", feature = "queryable")))]
            DeclPlane::Queryables => false,
            DeclPlane::Tokens => false,
        };
        missing = missing.saturating_add(u64::from(misses));
    }
    missing
}

/// One event as a watch is handed it, its key copied out of what the session holds, so it is
/// handed with no lock held.
pub(super) struct Told {
    kind: DeclEventKind,
    id: u64,
    peer: ZeroOption<SessionZid>,
    key: BoundedString<{ caps::MAX_KEYEXPR_BYTES }, Static>,
}

// The room's places lie in the session's state, which is zero until an event is written there.
wz_session_core::zero_empty!(Told {
    kind,
    id,
    peer,
    key,
});

impl Default for Told {
    /// No event yet: where a delivery copies each event it hands.
    fn default() -> Self {
        Self {
            kind: DeclEventKind::Lost,
            id: 0,
            peer: ZeroOption::NONE,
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
        self.peer.set(peer);
        fits
    }

    /// The `count` of a loss, or of what the peers' tables miss, as `kind` says, which names no
    /// declaration and no peer.
    fn set_count(&mut self, kind: DeclEventKind, count: u64) {
        self.kind = kind;
        self.id = count;
        self.peer.clear();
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

/// The rows of a table an event reached as it was heard, each at its place: no watch is asked of it
/// again as it is handed out. A watch that goes takes its row off each event the room holds
/// ([`HeardRoom::leave_row`]), so the next to take the row is handed none of them.
type Reached = [bool; Table::ROWS];

/// A declaration a catch-up found, or the end of a peer's initial ones ([`next_held`]).
struct CaughtUp {
    /// The face whose peer holds it, and its id, or `SYNCED`.
    read: (HeldFace, u64),
    /// Whether its key fits the place it was copied into.
    fits: bool,
    /// Whether the peers hold another the catch-up has not read, on whatever key.
    more: bool,
}

/// Copy into `told`, as its face's peer's, what the catch-up of `watch` tells next: on the
/// first of `faces`, in the order of their places, whose peer holds a declaration the watch is told, that
/// of the lowest id above the last one told, as the walk of a token's history reads them
/// (`registry::next_known_token`), and after the last of a face the end of its peer's initial
/// declarations, where the watch is told it (`ReadFace::synced_for`). So a declaration that comes or
/// goes between two calls moves no other past the walk or before it. `None` where none is left.
fn next_held<'f, I>(watch: &Watch, faces: &impl Fn() -> I, told: &mut Told) -> Option<CaughtUp>
where
    I: Iterator<Item = ReadFace<'f>>,
{
    let (last, read) = watch.read;
    let mut found: Option<CaughtUp> = None;
    for read_face in faces() {
        let ReadFace {
            face, tables, peer, ..
        } = read_face;
        if face.at() < last.at() {
            continue;
        }
        let after = (face == last).then_some(read);
        let mut met = |kind: DeclEventKind, id: u64, keyexpr: &str| {
            if after.is_some_and(|after| id <= after) {
                return;
            }
            let sooner = found
                .as_ref()
                .is_none_or(|found| found.read.0 == face && id < found.read.1);
            if sooner && reaches(kind, watch.plane, keyexpr, watch) {
                found = Some(CaughtUp {
                    read: (face, id),
                    fits: told.set(kind, id, keyexpr, peer),
                    more: found.is_some(),
                });
            } else if let Some(found) = found.as_mut().filter(|_| !sooner) {
                found.more = true;
            }
        };
        held_of(watch.plane, tables, |id, keyexpr| {
            met(DeclEventKind::Initial, id, keyexpr);
        });
        #[cfg(feature = "declarations-synced-event")]
        if read_face.synced_for(watch) {
            met(DeclEventKind::Synced, SYNCED, "");
        }
    }
    found
}

/// Write into `told` what `watch` is told next of what the peers of `faces` hold, while it is owed its
/// catch-up: whether there was one. A declaration whose key does not fit is counted lost and passed
/// over. Once none is left the watch is told how many of the peers' tables miss one, where any does,
/// and is caught up.
fn catches_up<'f, I>(watch: &mut Watch, faces: &impl Fn() -> I, told: &mut Told) -> bool
where
    I: Iterator<Item = ReadFace<'f>>,
{
    while watch.catch_up == CatchUp::Reading {
        let caught = next_held(watch, faces, told);
        if caught.as_ref().is_none_or(|caught| !caught.more) {
            // Read as the last is told, so a watch owed nothing more leaves no caller to come back.
            watch.catch_up = if missed_by(watch.plane, faces) == 0 {
                CatchUp::Done
            } else {
                CatchUp::Missing
            };
        }
        let Some(caught) = caught else {
            break;
        };
        watch.read = caught.read;
        if caught.fits {
            return true;
        }
        // Told as a loss by the next call.
        watch.lost = watch.lost.saturating_add(1);
    }
    if watch.catch_up == CatchUp::Missing {
        core::hint::cold_path();
        watch.catch_up = CatchUp::Done;
        // Read anew: a peer may have said since what its table missed.
        let missing = missed_by(watch.plane, faces);
        if missing != 0 {
            told.set_count(DeclEventKind::Missed, missing);
            return true;
        }
    }
    false
}

/// Hold `kind` of `plane`, the declaration `id` on `keyexpr`, as an event of the link being
/// dispatched for the delivery after the record to hand to the watches it reaches; a group's is
/// held for no one. One the room has no place for is counted as lost for each watch it reaches. A
/// declaration the peer's table refused is held as the loss of `id` events, its key told to no one.
/// A watch still owed its catch-up is reached by one of what the catch-up went past alone
/// ([`Watch::hears`]); the end of a peer's initial declarations comes after every id of its face
/// (`SYNCED`).
fn heard<W>(
    watches: &DeclWatches<W>,
    kind: DeclEventKind,
    plane: DeclPlane,
    id: u64,
    keyexpr: &str,
) {
    // SAFETY: an observer is told only by the dispatch of a frame, which holds the session's lock.
    let Some(Hearing { face, peer }) = (unsafe { *watches.hearing.0.get() }) else {
        return;
    };
    let mut table = watches.table();
    let mut reached: Reached = [false; Table::ROWS];
    for ((watch, _), reached) in watches.each(&table.held).zip(&mut reached) {
        *reached = (watch.as_ref())
            .is_some_and(|watch| watch.hears(face, id) && reaches(kind, plane, keyexpr, watch));
    }
    let told = match kind {
        DeclEventKind::Lost => "",
        _ => keyexpr,
    };
    if !reached.contains(&true) || watches.hold(&mut table, reached, kind, id, told, peer) {
        return;
    }
    for ((watch, _), reached) in watches.each_mut(&mut table.held).zip(reached) {
        if let Some(watch) = watch.as_mut().filter(|_| reached) {
            watch.lost = watch.lost.saturating_add(1);
        }
    }
    watches.marks.set(BEHIND);
}

impl<W: DeclWatchCallback> DeclWatches<W> {
    /// How many watches the session's `MAX_DECL_WATCHES` admits under the build's: the rows of
    /// its table that may hold one. Refused past the build's, before anything is made.
    pub(super) fn rows(limits: &SessionLimits) -> Result<usize, LendRefused> {
        rows_under::<{ caps::MAX_DECL_WATCHES }>(limits.max_decl_watches())
    }

    /// Make the watches at `at`: no watch, and room for `watches` of them, at most the build's, on
    /// keys of `longest_key` bytes at most. The lock is made where it stays
    /// (`LockForm::init_lock_at`): a kernel's lock may point at itself, so none is made in a frame and
    /// moved, and the table is written part by part where it lies. The room of the events is left as
    /// it lies, and the rows too.
    ///
    /// # Safety
    /// `at` is valid for writes of the watches and aligned for them, every byte of it is zero,
    /// nothing else reaches it, and they are not moved from it until they are dropped there.
    pub(super) unsafe fn init_at(at: NonNull<Self>, watches: usize, longest_key: Quota) {
        let at = at.as_ptr();
        // SAFETY: the caller's contract; the table is written whole at the place its lock hands
        // back before the lock is taken, and each field is written once.
        unsafe {
            addr_of_mut!((*at).marks).write(Marks(AtomicU8::new(0)));
            addr_of_mut!((*at).hearing).write(HearingPlace(UnsafeCell::new(None)));
            left_empty(addr_of_mut!((*at).room));
            let table = <CoopForm as LockForm>::init_lock_at(NonNull::new_unchecked(addr_of_mut!(
                (*at).table
            )));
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
    /// reference to a row of theirs, lasts as long as the test.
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
            core::mem::MaybeUninit::<Self>::zeroed(),
        ));
        let at = NonNull::from(place).cast::<Self>();
        // SAFETY: the block is the test's alone, zeroed, of the watches' layout, and never moved
        // nor given back; they are written whole before the reference is made.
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
        let mut table = self.table();
        debug_assert!(
            table.next_id == 0,
            "a watch declared before its session was seeded"
        );
        table.session = floor;
    }

    /// Whether `id` names a watch of a session its engine's row held before this one, which a
    /// close took with it, as an entity's word of one does (`StaleWord::EarlierSession`).
    pub(super) fn of_earlier_session(&self, id: DeclWatchId) -> bool {
        id >> WATCH_NUMBER_BITS < DeclWatchId::from(self.table().session)
    }

    /// A watch of `plane` on a key `key` admits told through `sink` from now on, owed first what
    /// the peers hold now ([`Self::next_behind`]): its id. The observers of `plane` are installed in
    /// `app` with the first watch of that kind. Refused, with `sink` handed back for the caller to let go of with
    /// no lock held, by [`Declined::TableFull`] when the session holds as many watches as its limit
    /// admits (a row a call of an undeclared watch still has the sink of counts as held) or the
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
        let mut table = self.table();
        let Table {
            held,
            most,
            observers,
            next_id,
            session,
            ..
        } = &mut *table;
        let Some((free, place)) = self.free_row(held, *most) else {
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
        // SAFETY: the table's lock is held, and a free row has no call out.
        unsafe { place.put(sink) };
        *free = Some(Watch {
            id,
            plane,
            key,
            lost: 0,
            // The session holds no table of its peers' tokens to catch up from (`held_of`), so a
            // watch of them hears each from here on.
            catch_up: if plane == DeclPlane::Tokens {
                CatchUp::Done
            } else {
                CatchUp::Reading
            },
            read: UNREAD,
        });
        if self.marks.now() & WATCHED == 0 {
            // SAFETY: the caller holds the session's lock (its documentation), and dispatches no
            // frame: what it says of a link is said again by the next.
            unsafe { *self.hearing.0.get() = None };
        }
        self.marks.set(WATCHED | BEHIND);
        Ok(id)
    }

    /// Whether a watch is owed a call that is this caller's to make: what the dispatch of the last
    /// record held, its catch-up, or the events the room had no place for, while no other call is out.
    /// What a delivery asks once it has handed its record out, and again after each call. One is out
    /// on another thread, or below on this one's stack inside a sink: its caller asks this once it
    /// ended, and the marks' one order lets it read what this one put there before.
    #[inline]
    pub(super) fn owes(&self) -> bool {
        let marks = self.marks.now();
        marks & (HEARD | BEHIND | LINKS_LEFT) != 0 && marks & CALLING == 0
    }

    /// Whether a watch is declared, read with no lock.
    #[cfg(wz_leaves_declares)]
    #[inline(always)]
    pub(super) fn watched(&self) -> bool {
        self.marks.now() & WATCHED != 0
    }

    /// Whether the room has a place for the one event the next Declare may make. Asked under the
    /// session's lock, which every event is held under, the answer stands until that lock is let go
    /// of: a call that ends meanwhile only frees a place.
    #[cfg(wz_leaves_declares)]
    pub(super) fn has_place(&self) -> bool {
        self.places_left(&self.table(), self.marks.now())
    }

    /// Note that a link's read left a Declare the room has no place for, its row marked first, so
    /// the caller of the call that frees one has the link read on ([`Self::take_links_left`]).
    /// `false` where a place came free since the read asked: the call that freed it may have looked
    /// for a link left before this one was noted.
    #[cfg(wz_leaves_declares)]
    pub(super) fn leave_link(&self) -> bool {
        let table = self.table();
        let marks = self.marks.set(LINKS_LEFT);
        !self.places_left(&table, marks)
    }

    /// Whether a link's read left a Declare since this was asked last.
    #[cfg(wz_leaves_declares)]
    #[inline]
    pub(super) fn take_links_left(&self) -> bool {
        if self.marks.now() & LINKS_LEFT == 0 {
            return false;
        }
        let _table = self.table();
        self.marks.clear(LINKS_LEFT);
        true
    }

    /// Whether the room takes another event, by `marks` read under the lock of `table`, this one's.
    #[cfg(wz_leaves_declares)]
    fn places_left(&self, table: &Table, marks: u8) -> bool {
        self.room.has_place(&table.owed, read_place(table, marks))
    }

    /// Claim the call of the row at `row`, whose sink lies in `sink`, on the event `told`, which lies
    /// at `place` of the room or is the caller's: the call that is out from now on. `marks` are the
    /// marks from here but for its own, read under the table's lock, which is held, with no call out.
    fn claimed<'t>(
        &'t self,
        out: &mut Out,
        marks: u8,
        at: Out,
        sink: &'t SinkPlace<W>,
        told: &'t Told,
    ) -> WatchCall<'t, W> {
        *out = at;
        self.marks.write((marks & !(LEFT | JOINED)) | CALLING);
        WatchCall {
            watches: self,
            sink,
            told,
        }
    }

    /// The next call the room owes, claimed: its first event, where the room holds it, to the next
    /// watch it reaches in the order the rows lie. `None` once the room holds none, and while
    /// another call is out, whose caller hands out what is owed after it ([`Self::owes`]).
    // Asked before every call past the room too, so an empty room is told by the marks alone.
    #[inline]
    pub(super) fn next_call(&self) -> Option<WatchCall<'_, W>> {
        if self.marks.now() & HEARD == 0 {
            return None;
        }
        self.next_heard()
    }

    /// [`Self::next_call`] where the marks say the room holds an event, read again under its lock.
    fn next_heard(&self) -> Option<WatchCall<'_, W>> {
        let mut table = self.table();
        let marks = self.marks.now();
        if marks & (HEARD | CALLING) != HEARD {
            return None;
        }
        let Table {
            held, owed, out, ..
        } = &mut *table;
        // SAFETY: the table's lock is held, and no call is out; the one claimed below says which
        // place it reads.
        let next =
            unsafe { (self.room).next(owed, || self.each(held), |(watch, _)| watch.is_some()) };
        if let Some(next) = next {
            let marks = if owed.is_empty() {
                marks & !HEARD
            } else {
                marks
            };
            let at = Out {
                row: next.at,
                place: next.place,
            };
            return Some(self.claimed(out, marks, at, next.row.1, next.told));
        }
        self.marks.clear(HEARD);
        None
    }

    /// The next call a watch is owed past the room ([`Self::next_behind`]), the peers read off `faces`, the
    /// session's table of its faces: each face beside its row, a place with no link passed over,
    /// and a link in its handshake naming no peer yet, its facts coming with it up. The supervisor
    /// holds no face of its own.
    pub(super) fn next_behind_on<'t, C, L, Abi>(
        &'t self,
        faces: &super::FaceTable<super::FaceRec<C, L, Abi>>,
        told: &'t mut Told,
    ) -> Option<WatchCall<'t, W>>
    where
        C: ClockSource + 'static,
        L: super::CoopLinks + 'static,
        Abi: EngineCallbacks,
    {
        let faces = move || {
            faces.placed().filter_map(move |(at, place)| {
                place.link.placed()?;
                let up = super::FaceRec::came_up(place).is_some();
                let peer = named(|| {
                    place
                        .facts
                        .get()
                        .filter(|_| up)
                        .and_then(|facts| facts.peer)
                });
                Some(ReadFace {
                    face: HeldFace::new(at, place.id),
                    tables: &place.row,
                    peer,
                    #[cfg(feature = "declarations-synced-event")]
                    synced_at: place.told.synced_at,
                })
            })
        };
        self.next_behind(faces, told)
    }

    /// The next call a watch is owed past the room, claimed, its event written into `told`: first the
    /// losses, which came after all the room held, as it took no event once it was full and a key the
    /// session holds never passes its bytes; then, to each watch still owed its catch-up, the next
    /// declaration of its kind the peers of `faces` hold, the
    /// faces in the order of their places and each peer's by their ids ([`next_held`]), each named as its
    /// face's peer, and the end of a peer's initial declarations after its last. `None` once none is
    /// owed one, while the room holds an event, which goes first, and while another call is out
    /// ([`Self::owes`] says which).
    ///
    /// The room is handed out before any catch-up goes on, so what it holds for a watch owed one, of
    /// what the walk went past, is told before the walk reads further. A record dispatched between two
    /// calls of a catch-up moves the peers' tables under it: one behind the walk is held for the watch,
    /// and one ahead is told by the walk, as the table holds it when the walk comes there
    /// ([`Watch::hears`]).
    pub(super) fn next_behind<'t, 'f, I>(
        &'t self,
        faces: impl Fn() -> I,
        told: &'t mut Told,
    ) -> Option<WatchCall<'t, W>>
    where
        I: Iterator<Item = ReadFace<'f>>,
    {
        let mut table = self.table();
        let marks = self.marks.now();
        if marks & (HEARD | CALLING) != 0 {
            return None;
        }
        let Table { held, out, .. } = &mut *table;
        let mut next = None;
        for (row, (watch, sink)) in self.each_mut(held).enumerate() {
            if let Some(watch) = watch.as_mut().filter(|watch| watch.lost != 0) {
                told.set_count(DeclEventKind::Lost, watch.lost);
                watch.lost = 0;
                next = Some((row, sink));
                break;
            }
        }
        if next.is_none() {
            next = self
                .each_mut(held)
                .enumerate()
                .find_map(|(row, (watch, sink))| {
                    (catches_up(watch.as_mut()?, &faces, told)).then_some((row, sink))
                });
        }
        // Read as the call is claimed, so the last a watch is owed leaves no caller to come back for
        // nothing. A key that did not fit its place was counted lost as it was read.
        let marks = if self.watches(held).any(Watch::is_behind) {
            marks
        } else {
            marks & !BEHIND
        };
        let Some((row, sink)) = next else {
            self.marks.write(marks);
            return None;
        };
        let at = Out {
            row,
            place: HEARD_EVENTS,
        };
        Some(self.claimed(out, marks, at, sink, told))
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
    ) -> Option<Gone<'_, W>> {
        let mut table = self.table();
        let out = table.out;
        let (row, (slot, sink)) = self
            .each_mut(&mut table.held)
            .enumerate()
            .find(|(_, (watch, _))| watch.as_ref().is_some_and(|watch| watch.id == id))?;
        let watch = slot.take()?;
        let gone = self.leave(out, row, sink, joins);
        // SAFETY: the table's lock is held.
        unsafe { self.room.leave_row(row) };
        if !self
            .watches(&table.held)
            .any(|held| held.plane == watch.plane)
        {
            if let Some(observers) = table.observers.of(watch.plane).take() {
                uninstall(app, observers);
            }
            if self.watches(&table.held).next().is_none() {
                self.marks.clear(WATCHED);
            }
        }
        drop(table);
        Some(gone)
    }

    /// The session is closed: every watch goes, and a call of one still owed is handed nothing.
    /// What the caller lets go of with no lock held ([`Gone`]), each as an undeclare's that `joins`
    /// or not. The observers stay in the closed session's application layer, which dispatches
    /// nothing more.
    pub(super) fn close(&self, joins: bool) -> impl Iterator<Item = Gone<'_, W>> {
        let mut table = self.table();
        table.owed.clear();
        self.marks.clear(WATCHED | HEARD | BEHIND);
        let out = table.out;
        let gone: [Option<Gone<'_, W>>; caps::MAX_DECL_WATCHES] = {
            let mut rows = self.each_mut(&mut table.held);
            core::array::from_fn(|row| {
                let (watch, sink) = rows.next()?;
                watch.take()?;
                Some(self.leave(out, row, sink, joins))
            })
        };
        drop(table);
        gone.into_iter().flatten()
    }

    /// The frame dispatched from now on is the link's of `face`, whose peer's zid `peer` reads: what
    /// its observers are told is held as that peer's events, until [`Self::heard_all`]. Read only when
    /// a watch is declared, and nothing is written of the watches where none is.
    ///
    /// # Safety
    /// The session's lock is held.
    #[inline]
    pub(super) unsafe fn hear_link(
        &self,
        face: HeldFace,
        peer: impl FnOnce() -> Option<SessionZid>,
    ) {
        if self.marks.now() & WATCHED != 0 {
            core::hint::cold_path();
            let peer = named(peer);
            // SAFETY: the caller's contract.
            unsafe { *self.hearing.0.get() = Some(Hearing { face, peer }) };
        }
    }

    /// The frame dispatched last is over: what the observers are told until the next link's is a
    /// group's, held for no one.
    ///
    /// # Safety
    /// As [`Self::hear_link`].
    #[inline]
    pub(super) unsafe fn heard_all(&self) {
        if self.marks.now() & WATCHED != 0 {
            core::hint::cold_path();
            // SAFETY: the caller's contract.
            unsafe { *self.hearing.0.get() = None };
        }
    }

    /// The face whose frame was just dispatched told that its peer ended its initial
    /// declarations: the number of the last watch declared before, for the caller to keep of the face
    /// (`registry::Told::synced_at`), which a catch-up that has not read the face yet tells it by
    /// ([`ReadFace::synced_for`]). `None` where no watch is declared: one declared later has a number
    /// past any the face kept.
    #[cfg(feature = "declarations-synced-event")]
    pub(super) fn heard_synced(&self) -> Option<u32> {
        if self.marks.now() & WATCHED == 0 {
            return None;
        }
        let kind = DeclEventKind::Synced;
        heard(self, kind, DeclPlane::Subscribers, SYNCED, "");
        // A number has [`WATCH_NUMBER_BITS`], so it fits.
        u32::try_from(self.table().next_id).ok()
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

    fn on_refused(&mut self, keyexpr: Option<&str>) {
        heard(
            &self.watches,
            DeclEventKind::Lost,
            self.plane,
            1,
            keyexpr.unwrap_or(""),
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
    use super::super::lock;
    use super::*;
    use alloc::sync::Arc;
    use core::sync::atomic::AtomicUsize;
    use wz_capi_port::DeclWatchSink;
    use wz_platform::os::Mutex;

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

    /// The print of the loss of `count` events.
    fn lost(count: u64) -> String {
        printed(DeclWatchEvent::Lost {
            count,
            initial: false,
        })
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
        let mut calls: usize = 0;
        while watches.owes() {
            let mut told = Told::default();
            let call = (watches.next_call()).or_else(|| watches.next_behind(no_faces, &mut told));
            if let Some(call) = call {
                assert!(!call.hand(), "no undeclarer waits here");
                calls = calls.saturating_add(1);
            }
        }
        calls
    }

    /// The frame dispatched from now on is a link's whose peer `peer` reads.
    fn hear(watches: &Watches, peer: impl FnOnce() -> Option<SessionZid>) {
        // SAFETY: the test's one thread is all that reaches the watches.
        unsafe { watches.hear_link(HeldFace::new(0, 1), peer) };
    }

    /// The frame of the link heard last is over.
    fn heard_out(watches: &Watches) {
        // SAFETY: as in `hear`.
        unsafe { watches.heard_all() };
    }

    /// No face: a session whose link is not up yet.
    fn no_faces() -> core::iter::Empty<ReadFace<'static>> {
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
        let made = |watches: &Watches| watches.table().held.made;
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
        let mut place = std::boxed::Box::new(MaybeUninit::<Watches>::zeroed());
        let at = NonNull::from(&mut *place).cast::<Watches>();
        // SAFETY: the box's place is zeroed and the watches' alone, which are written whole here,
        // stay in it, and are dropped below, once.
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
            hear(watches, || None);
            declared(watches, DeclPlane::Subscribers, id, keyexpr);
            retracted(watches, id, keyexpr);
            heard_out(watches);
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
        hear(watches, || None);
        declared(watches, DeclPlane::Subscribers, 1, "demo/b");
        retracted(watches, 2, "demo/a");
        heard_out(watches);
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

    /// Watches whose one watch, of subscribers, is told through `sink` and is caught up, the event
    /// `id` of each of `ids` held for it.
    fn hearing(sink: DeclWatchSink, ids: &[u64]) -> (&'static Watches, SlotObserver, DeclWatchId) {
        let watches = watches_of(1);
        let mut app = SlotObserver::new();
        let id = added(watches, &mut app, DeclPlane::Subscribers, sink);
        hear(watches, || None);
        for id in ids {
            undeclared(watches, *id);
        }
        heard_out(watches);
        (watches, app, id)
    }

    /// The print of the undeclaration of `id`, told with no key and of no peer.
    fn retraction(id: u64) -> String {
        printed(DeclWatchEvent::Undeclared {
            id,
            keyexpr: "",
            peer: None,
        })
    }

    /// One call is out at a time: until it ends no caller is handed another, of the room or past it,
    /// and an event held meanwhile is owed once it ended, to whoever asks then. The CONTROL is the
    /// first call, claimed with an event owed and none out. Turned red by a claim that leaves the
    /// word as it was, by an end that leaves the call out, or by an event held during a call and
    /// not marked.
    #[test]
    fn one_call_of_the_watches_is_out_at_a_time() {
        let (sink, log) = recording();
        let (watches, _app, _) = hearing(sink, &[1]);
        let first = watches.next_call().expect("CONTROL: owed, and none is out");
        hear(watches, || None);
        undeclared(watches, 2);
        heard_out(watches);
        assert!(!watches.owes(), "owed, and the caller's whose call is out");
        assert!(watches.next_call().is_none());
        let mut told = Told::default();
        assert!(watches.next_behind(no_faces, &mut told).is_none());
        assert!(!first.hand(), "no undeclarer waits here");
        assert!(watches.owes(), "held while the first was out");
        assert_eq!(hand_all(watches), 1);
        assert_eq!(*lock(&log), [retraction(1), retraction(2)]);
        assert!(watches.next_call().is_none(), "nothing is owed");
    }

    /// The place of the room a call reads takes no event until the call ended: the one the next
    /// message makes finds the place beside it, and one past that is told as a loss. Turned red by an
    /// event written over the one a call hands, or by a place that stays taken once its call ended.
    #[test]
    fn an_event_held_during_a_call_is_not_written_over_its_own() {
        let (sink, log) = recording();
        let (watches, _app, _) = hearing(sink, &[1]);
        let call = watches.next_call().expect("an event is held");
        hear(watches, || None);
        undeclared(watches, 2);
        undeclared(watches, 3);
        assert!(!call.hand(), "no undeclarer waits here");
        undeclared(watches, 4);
        heard_out(watches);
        assert_eq!(hand_all(watches), 3);
        assert_eq!(
            *lock(&log),
            [retraction(1), retraction(2), retraction(4), lost(1)]
        );
    }

    /// A watch that goes from inside its own call, with no one waiting, is let go of as the call
    /// returns and not before, its row no other watch's until then. Turned red by a sink taken from
    /// under its call, by one the call leaves in its row, or by a row given out while it holds one.
    #[test]
    fn a_watch_that_goes_inside_its_call_is_let_go_of_as_the_call_returns() {
        let watches = watches_of(1);
        let mut app = SlotObserver::new();
        let held = Arc::new(());
        let (kept, inside) = (Arc::clone(&held), Arc::new(Mutex::new(Vec::new())));
        let said = Arc::clone(&inside);
        let sink = DeclWatchSink::shared(move |_: DeclWatchEvent<'_>| {
            for gone in watches.close(false) {
                assert!(gone.sink.is_none() && gone.joined.is_none());
                gone.let_go(|_| unreachable!("no one waits"), drop);
            }
            let table = watches.table();
            let free = watches.each(&table.held).any(|(watch, sink)| {
                // SAFETY: the table's lock is held.
                unsafe { is_free(watch, sink) }
            });
            drop(table);
            lock(&said).push((free, Arc::strong_count(&kept)));
        });
        added(watches, &mut app, DeclPlane::Subscribers, sink);
        hear(watches, || None);
        undeclared(watches, 1);
        undeclared(watches, 2);
        heard_out(watches);
        assert_eq!(hand_all(watches), 1, "the close let go of the second");
        assert_eq!(*lock(&inside), [(false, 2)]);
        assert_eq!(Arc::strong_count(&held), 1, "let go of after the call");
        added(
            watches,
            &mut SlotObserver::new(),
            DeclPlane::Subscribers,
            recording().0,
        );
    }

    /// An undeclarer that waits for the call that is out lets the sink go itself, once the call is
    /// told ended and not before. The CONTROL is the wait asked while the call is out. Turned red by
    /// a call that lets the sink go itself while an undeclarer waits (the undeclare then returns
    /// before the drop), by one that says no one waits, or by an undeclare that waits on nothing.
    #[test]
    fn an_undeclarer_that_waits_for_a_call_lets_the_sink_go_after_it() {
        let (sink, log) = recording();
        let (watches, mut app, id) = hearing(sink, &[1]);
        let call = watches.next_call().expect("an event is held");
        let gone = watches
            .undeclare(&mut app, id, true)
            .expect("the watch is found");
        assert!(gone.sink.is_none() && gone.joined.is_some());
        let mut call = Some(call);
        gone.let_go(
            |held| {
                assert!(held(), "CONTROL: the call is out");
                let call = call.take().expect("asked once");
                assert!(call.hand(), "its caller is told an undeclarer waits");
                assert!(!held(), "the call returned");
                assert_eq!(Arc::strong_count(&log), 2, "the sink is the undeclarer's");
            },
            drop,
        );
        assert_eq!(Arc::strong_count(&log), 1, "which let it go");
        assert_eq!(*lock(&log), [retraction(1)]);
        assert!(!watches.owes());
    }

    /// The marks an undeclarer leaves on a call that ended before it say nothing of the next call:
    /// the watch that takes the row is called and kept. Turned red by a claim that keeps them.
    #[test]
    fn a_watch_gone_after_its_call_leaves_nothing_to_the_next() {
        let (sink, first) = recording();
        let (watches, mut app, id) = hearing(sink, &[1]);
        assert_eq!(hand_all(watches), 1);
        let gone = watches.undeclare(&mut app, id, true).expect("declared");
        assert!(gone.sink.is_some() && gone.joined.is_none(), "none is out");
        gone.let_go(|_| unreachable!("no call has the sink"), drop);
        assert_eq!(Arc::strong_count(&first), 1);
        let (sink, second) = recording();
        added(watches, &mut app, DeclPlane::Subscribers, sink);
        hear(watches, || None);
        undeclared(watches, 2);
        undeclared(watches, 3);
        heard_out(watches);
        assert_eq!(hand_all(watches), 2);
        assert_eq!(*lock(&second), [retraction(2), retraction(3)]);
        assert_eq!(Arc::strong_count(&second), 2, "the row holds it");
    }

    /// A sink that unwinds ends its call, and the next is handed out. Turned red by a call that ends
    /// only where it returns.
    #[cfg(feature = "std")]
    #[test]
    fn a_sink_that_unwinds_ends_its_call() {
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&calls);
        let sink = DeclWatchSink::shared(move |_: DeclWatchEvent<'_>| {
            assert!(
                seen.fetch_add(1, Ordering::SeqCst) != 0,
                "the first unwinds"
            );
        });
        let (watches, _app, _) = hearing(sink, &[1, 2]);
        let first = watches.next_call().expect("an event is held");
        let unwound = std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| first.hand()));
        assert!(unwound.is_err(), "CONTROL: the sink unwound");
        assert_eq!(hand_all(watches), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    /// A row holds whatever callback its ABI's set names a watch's: a call hands it the event where
    /// the row holds it, and the watch's going lets go of it once. Turned red by a row that holds the
    /// port's sink alone, or a call that drops the callback it was handed.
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
        let watches = DeclWatches::<Counted>::leaked(1, longest());
        let mut table = watches.table();
        let (free, place) = watches.free_row(&mut table.held, 1).expect("a free row");
        *free = Some(Watch {
            id: 1,
            plane: DeclPlane::Subscribers,
            key: None,
            lost: 3,
            catch_up: CatchUp::Done,
            read: UNREAD,
        });
        // SAFETY: the table's lock is held, and no call is out.
        unsafe {
            place.put(Counted {
                calls: Arc::clone(&calls),
                drops: Arc::clone(&drops),
            });
        }
        watches.marks.set(WATCHED | BEHIND);
        drop(table);
        let mut told = Told::default();
        let call = watches.next_behind(no_faces, &mut told);
        assert!(!call.expect("a loss is owed").hand(), "no undeclarer waits");
        assert_eq!(calls.load(Ordering::SeqCst), 1, "it was handed the loss");
        assert_eq!(drops.load(Ordering::SeqCst), 0, "held while it stands");
        for gone in watches.close(false) {
            gone.let_go(|_| unreachable!("no call has the callback"), drop);
        }
        assert_eq!(drops.load(Ordering::SeqCst), 1, "once, as the watch goes");
    }

    /// The watches keep no key's bytes of their own: a row is a few words and the count of the
    /// block its key lies in, which the session's store of keys holds, beside its sink, and
    /// the key of an event lies in the watches' room. Turned red by a row that copies a key into
    /// itself.
    #[test]
    fn a_watch_row_holds_no_key() {
        assert!(
            core::mem::size_of::<Option<Watch>>()
                <= 6 * core::mem::size_of::<u64>() + core::mem::size_of::<Option<WatchedKey>>()
        );
    }

    /// What a watch is told as it is heard while its catch-up stands at a declaration of a face: all of
    /// the faces before it, of its own what was told, and nothing of what is ahead, the peer of a link
    /// that came on the place of a face that went among it; and everything once it is caught up.
    /// Turned red by a face judged by its place alone, or an id by its face alone.
    #[test]
    fn a_watch_hears_what_its_catch_up_went_past() {
        let watch = |catch_up, read| Watch {
            id: 1,
            plane: DeclPlane::Subscribers,
            key: None,
            lost: 0,
            catch_up,
            read,
        };
        let at = HeldFace::new(1, 7);
        let walking = watch(CatchUp::Reading, (at, 5));
        for (face, id, told) in [
            (HeldFace::new(0, 9), u64::MAX, true),
            (at, 5, true),
            (at, 6, false),
            (HeldFace::new(1, 8), 1, false),
            (HeldFace::new(2, 3), 1, false),
        ] {
            assert_eq!(walking.hears(face, id), told, "{face:?} {id}");
            assert!(watch(CatchUp::Missing, (at, 5)).hears(face, id));
            assert!(watch(CatchUp::Done, (at, 5)).hears(face, id));
        }
        assert!(!watch(CatchUp::Reading, UNREAD).hears(HeldFace::new(0, 0), 0));
    }

    /// A watch of tokens, which has nothing to catch up on, hears one declared before its first call,
    /// and one on the row of a watch that went is told nothing the room held for that one. Turned red by
    /// a watch of tokens owed a catch-up, or a room that keeps the row of a watch that went.
    #[cfg(feature = "liveliness")]
    #[test]
    fn a_watch_of_tokens_hears_from_its_declaration_on() {
        let watches = watches_of(1);
        let mut app = SlotObserver::new();
        let mut declare = |id| {
            let (sink, log) = recording();
            let key = DeclWatchKey::default();
            let row = match watches.add(&mut app, DeclPlane::Tokens, key, &keys(), sink) {
                Ok(row) => row,
                Err((refused, _)) => panic!("a table with room refused the watch: {refused:?}"),
            };
            hear(watches, || None);
            declared(watches, DeclPlane::Tokens, id, "demo/token");
            heard_out(watches);
            (row, log)
        };
        let (gone, first) = declare(1);
        assert!(watches
            .undeclare(&mut SlotObserver::new(), gone, false)
            .is_some());
        let (_, second) = declare(2);
        hand_all(watches);
        assert!(lock(&first).is_empty(), "it went before its call");
        let [told, _] = told_of(2, "demo/token");
        assert_eq!(*lock(&second), [told]);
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
            let table = watches.table();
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
        assert_eq!(watches.watches(&watches.table().held).count(), 1);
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
        watches.table().next_id = (1 << WATCH_NUMBER_BITS) - 1;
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
            watches.watches(&watches.table().held).count(),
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
        assert_eq!(lowered.table().most, 1);
        let defaults = SessionLimits::defaults();
        let built = under(&defaults).expect("the build's own");
        let within =
            |value: Quota, ceiling: usize| value.most().map_or(ceiling, |most| most.min(ceiling));
        assert_eq!(
            built.table().most,
            within(defaults.max_decl_watches(), caps::MAX_DECL_WATCHES)
        );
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

        hear(watches, || SessionZid::new(&PEER).ok());
        let key = String::from("demo/s");
        declared(watches, DeclPlane::Subscribers, 4, &key);
        heard_out(watches);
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
        hear(watches, || panic!("no watch, so no peer is read"));
        undeclared(watches, 1);
        heard_out(watches);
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
        hear(watches, || None);
        for id in 1..=past {
            undeclared(watches, id);
        }
        heard_out(watches);
        assert_eq!(hand_all(watches), HEARD_EVENTS.saturating_add(1));
        hear(watches, || None);
        undeclared(watches, 99);
        heard_out(watches);
        assert_eq!(hand_all(watches), 1);
        let mut expected: Vec<String> = (1..past).map(undeclared_as).collect();
        expected.push(lost(1));
        expected.push(undeclared_as(99));
        assert_eq!(*lock(&log), expected);
        assert!(!watches.owes());
    }

    /// The last call a watch is owed past the room leaves nothing owed as it is claimed, so its
    /// caller comes back for no other; one another watch is owed still is owed after it. Turned red by
    /// a claim that leaves the watches marked behind (`DeclWatches::next_behind`), whose caller takes
    /// the session's lock again to find nothing, or by one that takes the mark off for every watch.
    #[test]
    fn the_last_call_past_the_room_leaves_nothing_owed() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        let sinks = caps::MAX_DECL_WATCHES.min(2);
        for _ in 0..sinks {
            added(watches, &mut app, DeclPlane::Subscribers, recording().0);
        }
        hear(watches, || None);
        for id in 0..=u64::try_from(HEARD_EVENTS).expect("a small count") {
            undeclared(watches, id);
        }
        heard_out(watches);
        while let Some(call) = watches.next_call() {
            assert!(!call.hand(), "no undeclarer waits here");
        }
        for left in (0..sinks).rev() {
            let mut told = Told::default();
            let call = watches.next_behind(no_faces, &mut told).expect("a loss");
            assert!(!call.hand(), "no undeclarer waits here");
            assert_eq!(
                watches.owes(),
                left != 0,
                "{left} watches owed a loss still"
            );
        }
    }

    /// A declaration the peer's table refused is told, in its place among the events, as the loss of
    /// one, and on no plane but its own; one whose key was too long to be read is told to a watch of
    /// any key. Turned red by a refusal told to a watch of another plane or of another key, or an unread
    /// key judged as one that meets none.
    #[test]
    fn a_refused_declaration_is_told_as_a_loss_to_the_watches_of_its_key() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        let (sink, log) = recording();
        let key = DeclWatchKey {
            keyexpr: Some("demo/a"),
        };
        added_on(watches, &mut app, DeclPlane::Subscribers, key, sink);
        for (plane, keyexpr, calls) in [
            (DeclPlane::Queryables, Some("demo/a"), 0),
            (DeclPlane::Subscribers, Some("demo/b"), 0),
            (DeclPlane::Subscribers, Some("demo/a"), 1),
            (DeclPlane::Subscribers, None, 1),
        ] {
            hear(watches, || None);
            observer(plane, watches.handle()).on_refused(keyexpr);
            heard_out(watches);
            assert_eq!(hand_all(watches), calls, "{plane:?} {keyexpr:?}");
        }
        assert_eq!(*lock(&log), [lost(1), lost(1)]);
    }

    /// A key past the bytes the room copies is counted as lost, not cut.
    #[test]
    fn a_key_past_the_rooms_bytes_is_told_as_a_loss() {
        let watches = watches_of(caps::MAX_DECL_WATCHES);
        let mut app = SlotObserver::new();
        let (sink, log) = recording();
        added(watches, &mut app, DeclPlane::Subscribers, sink);
        hear(watches, || None);
        let long = "k".repeat(caps::MAX_KEYEXPR_BYTES.saturating_add(1));
        declared(watches, DeclPlane::Subscribers, 1, &long);
        heard_out(watches);
        assert_eq!(hand_all(watches), 1);
        assert_eq!(*lock(&log), [lost(1)]);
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
        hear(watches, || None);
        undeclared(watches, 1);
        undeclared(watches, 2);
        heard_out(watches);
        let call = watches.next_call().expect("the first event");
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
        assert!(!call.hand(), "no undeclarer waits here");
        assert_eq!(hand_all(watches), 1, "the second event, to the first watch");
        assert!(!watches.owes(), "the late watch is caught up on no face");

        hear(watches, || None);
        undeclared(watches, 3);
        heard_out(watches);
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
        hear(watches, || None);
        undeclared(watches, 9);
        heard_out(watches);
        assert!(watches
            .undeclare(&mut app, id, false)
            .is_some_and(|gone| gone.sink.is_some()));
        assert_eq!(hand_all(watches), 0);
        assert!(lock(&log).is_empty());
        assert_eq!(Arc::strong_count(&log), 1, "the sink was let go of");
        assert!(!watches.owes());

        let (sink, log) = recording();
        added(watches, &mut app, DeclPlane::Subscribers, sink);
        hear(watches, || None);
        undeclared(watches, 3);
        assert_eq!(watches.close(false).count(), 1);
        assert!(!watches.owes(), "the close let go of what the room held");
        assert_eq!(hand_all(watches), 0);
        assert!(lock(&log).is_empty());
    }
}
