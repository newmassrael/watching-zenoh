// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's one table set (L3): every declaration the session makes and every get it waits
//! on, each in exactly one row of one table (`docs/c-abi-l3-tables.md`, `docs/c-abi-architecture.md`
//! P1, P3, P10, P11).
//!
//! # The tables
//!
//! Each table is a [`SlotMap`] of the session's storage policy, bounded by the build's `caps` and,
//! below that, by the value of its limit the session's open resolved ([`TableRows`]): the key
//! expressions the session declares, its subscribers, queryables, liveliness tokens and liveliness
//! subscribers, its publishers' and queriers' write filters with the Interests they hold open, its
//! matching listeners and its pending gets. A row is named by its table's [`Handle`]; the numbers
//! the wire carries (entity ids, key expression ids, request ids) are minted here, once.
//!
//! # Keys
//!
//! A row keeps its key as the policy keeps one (the session's key arena on the region policy). An
//! entity that names a key expression declaration of the session's holds that declaration's row
//! ([`KeyForm::prefix`]) instead of a copy of its id and suffix: its wire form is read off both
//! ([`SessionTables::wire_of`]), and the declaration is retracted when its last holder goes. Each
//! write filter that asks the peers opens an Interest of its own, as zenoh-pico's
//! `_z_write_filter_create` adds one for every filter, and keeps it in its own row: the filter is
//! the Interest's one holder, so no table of Interests stands beside it. A matching listener is a
//! callback of a filter, as zenoh-pico's is of its entity's: one declared on a key brings a filter
//! of its own.
//!
//! # Refusals
//!
//! A declaration is refused, as a [`RegisterError`], in this order and with nothing taken: its
//! table is at its bound, then its key is not kept (too long, or no room in the key arena), then
//! the entity ids are spent. A refused declaration hands its callback back ([`Refused`]) so the
//! caller drops it where it holds no lock.
//!
//! # Callbacks
//!
//! A row owns its callback, of the type the build's [`RowCallbacks`] names. A call of it pins the
//! row's latch (`begin_*`, [`RowCallback`]); a row undeclared while a call of it runs leaves every
//! lookup at once and is let go of by the call that ends last (`release_*`), after it (P11).
//!
//! # What a peer declared
//!
//! The faces' own tables (`peer_tables`) keep what each peer declared; these tables ask them
//! through [`PeerDeclarations`] when a write filter or a matching listener is judged.
//!
//! [`SlotMap`]: crate::slot_map::SlotMap
//! [`TableRows`]: crate::session_tables::TableRows
//! [`Handle`]: crate::slot_map::Handle
//! [`KeyForm::prefix`]: crate::session_tables::KeyForm::prefix
//! [`SessionTables::wire_of`]: crate::session_tables::SessionTables::wire_of
//! [`RegisterError`]: crate::registry_error::RegisterError
//! [`Refused`]: crate::session_tables::Refused
//! [`RowCallbacks`]: crate::session_tables::RowCallbacks
//! [`RowCallback`]: crate::row_callback::RowCallback
//! [`PeerDeclarations`]: crate::session_tables::PeerDeclarations

use core::cell::Cell;
use core::fmt;
// Chosen by what the target has and not by the profile, since the module is built on every core:
// one with no compare-and-swap (`thumbv6m`) takes `portable-atomic`'s, which the crate depends on
// for every core with no 64-bit atomic, and so for that one.
#[cfg(target_has_atomic = "32")]
use core::sync::atomic::AtomicU32;
#[cfg(not(target_has_atomic = "32"))]
use portable_atomic::AtomicU32;

use crate::bounded::{
    ByteBacking, CapacityFull, Described, KeyBacking, KeyLength, KeyMaker, KeyUnkept, Profile,
    Region, RegionLines, RowCount, RowCounts, SeqPlace, Storage, ZeroEmpty,
};
use crate::caps;
use crate::declare_form::RetractionKey;
use crate::key_gate::{ClassId, KeyGate};
use crate::keyexpr_match::{keyexpr_intersects, KeyFacts};
use crate::link_restriction::{FaceLink, RowLinks};
use crate::locality::Locality;
use crate::named_key::{NamedKey, Prefix};
use crate::pubsub::{
    admit_from_peer, any_local_match, fire_into_marked, fire_into_memoized, past_matcher_depth,
    row_reaches, scan_subscribers, Admission, HeardFrom, MatchMemo, PeerOf, RowRef, SubscriberRows,
    SubscriberRowsView,
};
#[cfg(all(
    feature = "alloc",
    feature = "declare-queryable",
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
use crate::query::answer_queryable_interest;
#[cfg(feature = "storage-profile")]
use crate::query::any_local_queryable;
use crate::query::{fire_queryables, QueryableRef, QueryableRows};
use crate::registry_error::RegisterError;
use crate::row_callback::{CallLatch, Listener, ListenerKind, RowCallback};
use crate::session_zid::SessionZid;
use crate::sink::RowAccess;
use crate::slot_map::{
    Handle, RawHandle, RawRemoval, RawSlots, Removal, SlotMap, SlotRows, Slots, SlotsLend,
    SlotsMut, SlotsRef, Vacant,
};
use crate::wire_id::{EntityId, ExprId, InterestId, RequestId, SNAPSHOT_INTERESTS};
use crate::wire_key::MappedId;

/// The markers that keep one table's handles from being taken by another.
pub mod kind {
    /// A key expression the session declares.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Keyexpr {}
    /// A subscriber of the session's.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Subscriber {}
    /// A queryable of the session's.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Queryable {}
    /// A liveliness token of the session's.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Token {}
    /// A liveliness subscriber of the session's.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum LivelinessSubscriber {}
    /// A write filter of a publisher or a querier.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum WriteFilter {}
    /// A matching listener.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum MatchingListener {}
    /// A get the session waits on.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum PendingGet {}
}

/// A key expression declaration's row.
pub type KeyexprHandle = Handle<kind::Keyexpr>;
/// A subscriber's row.
pub type SubscriberHandle = Handle<kind::Subscriber>;
/// A queryable's row.
pub type QueryableHandle = Handle<kind::Queryable>;
/// A liveliness token's row.
pub type TokenHandle = Handle<kind::Token>;
/// A liveliness subscriber's row.
pub type LivelinessSubscriberHandle = Handle<kind::LivelinessSubscriber>;
/// A write filter's row.
pub type WriteFilterHandle = Handle<kind::WriteFilter>;
/// A matching listener's row.
pub type MatchingListenerHandle = Handle<kind::MatchingListener>;
/// A pending get's row.
pub type PendingGetHandle = Handle<kind::PendingGet>;

/// The tables of the declarations a session tells its peers, each named apart from its rows'
/// type: what a walk of them in one order reads through [`SessionTables::slots_of`], and what a
/// row of any of them is named by as data ([`DeclaredRow`]). Its value is the code a row's word
/// names its table by ([`DeclaredRow::to_bits`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum DeclaredTable {
    /// The key expression declarations.
    Keyexprs = 0,
    /// The subscribers.
    Subscribers = 1,
    /// The write filters, each told as the Interest it holds open; one that holds none has
    /// nothing to tell.
    Interests = 2,
    /// The queryables.
    Queryables = 3,
    /// The liveliness tokens.
    Tokens = 4,
    /// The liveliness subscribers.
    LivelinessSubscribers = 5,
}

impl DeclaredTable {
    /// The table whose code is `code` (its value), or `None` for a code no table has.
    fn of_code(code: u64) -> Option<Self> {
        Some(match code {
            0 => Self::Keyexprs,
            1 => Self::Subscribers,
            2 => Self::Interests,
            3 => Self::Queryables,
            4 => Self::Tokens,
            5 => Self::LivelinessSubscribers,
            _ => return None,
        })
    }

    /// The kind of row of the one table of entities this table names, read as data by the one
    /// declaration and the one undeclaration of every kind; `None` for a table that holds no
    /// entity (the key expressions, the write filters).
    pub const fn listener(self) -> Option<ListenerKind> {
        match self {
            Self::Subscribers => Some(ListenerKind::Samples),
            Self::LivelinessSubscribers => Some(ListenerKind::Tokens),
            Self::Tokens => Some(ListenerKind::Token),
            Self::Queryables => Some(ListenerKind::Queries),
            Self::Keyexprs | Self::Interests => None,
        }
    }

    /// The table a row of the one table of entities of `kind` is named by: the inverse of
    /// [`Self::listener`].
    pub const fn of_listener(kind: ListenerKind) -> Self {
        match kind {
            ListenerKind::Samples => Self::Subscribers,
            ListenerKind::Tokens => Self::LivelinessSubscribers,
            ListenerKind::Token => Self::Tokens,
            ListenerKind::Queries => Self::Queryables,
        }
    }
}

/// A kind of row kept in one of the tables of declarations ([`DeclaredTable`]).
pub trait DeclaredKind {
    /// The table its rows are kept in.
    const TABLE: DeclaredTable;
}

impl DeclaredKind for kind::Keyexpr {
    const TABLE: DeclaredTable = DeclaredTable::Keyexprs;
}

impl DeclaredKind for kind::Subscriber {
    const TABLE: DeclaredTable = DeclaredTable::Subscribers;
}

// A filter's row is its Interest's, so the filters' table is the one the Interests are told from.
impl DeclaredKind for kind::WriteFilter {
    const TABLE: DeclaredTable = DeclaredTable::Interests;
}

impl DeclaredKind for kind::Queryable {
    const TABLE: DeclaredTable = DeclaredTable::Queryables;
}

impl DeclaredKind for kind::Token {
    const TABLE: DeclaredTable = DeclaredTable::Tokens;
}

impl DeclaredKind for kind::LivelinessSubscriber {
    const TABLE: DeclaredTable = DeclaredTable::LivelinessSubscribers;
}

/// A row of one of the tables of declarations, named as data: its table and the bits of its
/// handle ([`Handle::to_bits`]). One value for every kind, so a caller that tells a peer of a
/// declaration of any kind is one body that reads the kind, not one body for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeclaredRow {
    /// The table the row is kept in.
    pub table: DeclaredTable,
    /// The bits of the row's handle.
    pub row: core::num::NonZeroU32,
}

impl DeclaredRow {
    /// The row `handle` names.
    pub fn of<K: DeclaredKind>(handle: Handle<K>) -> Self {
        Self {
            table: K::TABLE,
            row: handle.to_bits(),
        }
    }

    /// The row as one word, for an object outside the tables to keep: its table's code in the
    /// high half, its handle's bits in the low half. Two tables number their rows apart, so a
    /// handle's bits alone may name a row of each; the table's code tells them apart. Never zero.
    pub fn to_bits(self) -> u64 {
        (u64::from(self.table as u8) << 32) | u64::from(self.row.get())
    }

    /// The row a word of [`Self::to_bits`] names; `None` for a word whose table's code no table
    /// has, or whose handle's half is zero, neither of which a row writes.
    pub fn from_bits(bits: u64) -> Option<Self> {
        let table = DeclaredTable::of_code(bits >> 32)?;
        // The low half is the handle's bits.
        let row = core::num::NonZeroU32::new(bits as u32)?;
        Some(Self { table, row })
    }

    /// The handle of the row, when it is a row of the table whose kind is `K`: `None` for a row
    /// of another table, whatever its handle's bits. Whether the row still stands is the table's
    /// to say, by the handle's generation.
    pub fn handle<K: DeclaredKind>(self) -> Option<Handle<K>> {
        if self.table != K::TABLE {
            return None;
        }
        Handle::from_bits(self.row)
    }
}

/// A face of the session, as its engine names it: the link a get was asked on.
pub type FaceId = u64;

/// The build's bound of the write filters: a publisher's and a querier's each, and the one each
/// matching listener declared on a key judges through.
pub const FILTER_ROWS: usize = caps::MAX_PUBLISHERS
    .saturating_add(caps::MAX_QUERIERS)
    .saturating_add(caps::MAX_MATCHING_LISTENERS);

/// The build's bound of the one table of entities: a subscriber's rows each and, where the build
/// keeps them, a liveliness subscriber's each (`liveliness-subscriber`), a token's each
/// (`liveliness-token`) and a queryable's each (`query-queryable`), every row of any kind a row of
/// the one table, as zenoh-pico keeps both subscriber kinds as one subscription row
/// (`vendor/zenoh-pico/src/session/subscription.c` @
/// `_z_subscription_rc_t _z_register_subscription(_z_session_t *zn, _z_subscriber_kind_t kind`).
pub const SUBSCRIBER_ROWS: usize = caps::MAX_SUBSCRIPTIONS
    .saturating_add(if LIVELINESS_ROWS_BUILT {
        caps::MAX_LIVELINESS_SUBSCRIPTIONS
    } else {
        0
    })
    .saturating_add(if TOKEN_ROWS_BUILT {
        caps::MAX_LOCAL_TOKENS
    } else {
        0
    })
    .saturating_add(if QUERYABLE_ROWS_BUILT {
        caps::MAX_QUERYABLES.saturating_add(caps::MAX_HISTORY_QUERYABLES)
    } else {
        0
    });

/// Whether the build lays a liveliness subscriber's rows out in the subscribers' one table.
const LIVELINESS_ROWS_BUILT: bool = cfg!(any(test, feature = "liveliness-subscriber"));

/// Whether the build lays the session's own tokens' rows out in the one table of entities.
const TOKEN_ROWS_BUILT: bool = cfg!(any(test, feature = "liveliness-token"));

/// Whether the build lays the session's own queryables' rows out in the one table of entities.
const QUERYABLE_ROWS_BUILT: bool = cfg!(any(test, feature = "query-queryable"));

/// The build's bound of the pending gets: a query's each and, where the build asks for liveliness
/// snapshots (`liveliness-get`), a snapshot's each, every get of either kind a row of the one
/// table.
pub const PENDING_GET_ROWS: usize =
    caps::MAX_PENDING_QUERIES.saturating_add(if cfg!(feature = "liveliness-get") {
        caps::MAX_PENDING_LIVELINESS_GETS
    } else {
        0
    });

/// What a pending get is, which bounds how many of it the gets' table holds at once
/// ([`TableRows::pending_queries`], [`TableRows::pending_snapshots`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GetKind {
    /// A query.
    Query,
    /// A liveliness snapshot: none in a build that asks for none (`liveliness-get`).
    Snapshot,
}

/// What a write filter or a matching listener counts: the subscribers, or the queryables, complete
/// ones alone where the querier's target requires them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plane {
    /// The subscribers: a publisher's filter and its listeners.
    Subscribers,
    /// The queryables: a querier's filter and its listeners.
    Queryables {
        /// Whether only a complete queryable whose key includes the querier's counts.
        complete_required: bool,
    },
}

impl Plane {
    /// The kind of the Interest that asks about this plane.
    pub fn interest_kind(self) -> InterestKind {
        match self {
            Self::Subscribers => InterestKind::Subscribers,
            Self::Queryables { .. } => InterestKind::Queryables,
        }
    }
}

/// What an Interest asks a peer about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterestKind {
    /// Its subscribers.
    Subscribers,
    /// Its queryables.
    Queryables,
}

/// The callbacks the rows own, one type for each kind of row that has one, chosen once for a
/// build: a C function, its context and its drop, or a shared Rust closure.
pub trait RowCallbacks {
    /// A subscriber's.
    type Subscriber: RowCallback;
    /// A queryable's.
    type Queryable: RowCallback;
    /// A liveliness subscriber's.
    type LivelinessSubscriber: RowCallback;
    /// A matching listener's.
    type Matching: RowCallback;
    /// A pending get's: what each of its replies is handed to, and its end.
    type Reply: RowCallback;
    /// Whether the tables keep queryables at all: [`Present`], or [`Absent`] for a session that
    /// answers no query, whose one table of entities is lent no queryable's row and refuses one.
    type QueryablePresence: Presence;
    /// Whether the tables keep liveliness tokens and liveliness subscribers at all.
    type LivelinessPresence: Presence;
    /// Whether the tables keep write filters, the Interests they hold and their matching
    /// listeners at all.
    type FilterPresence: Presence;
    /// Whether the tables keep pending gets at all.
    type GetPresence: Presence;
    /// The column of a pending get's row naming the faces its legs are owed a Final by
    /// ([`crate::get_legs::OwedLegs`], a bit for each place of the engine's face table): of no
    /// word for tables that hold no get's legs.
    type GetLegs: crate::get_legs::LegColumn;
}

/// Whether a kind of row has a table in a session's tables. A build that keeps none of a kind
/// names it [`Absent`]: the table is a value of no size and nothing to drop, every read of it finds
/// nothing and every declaration on it is refused, each answered where the compiler sees it, so
/// the code that would walk, lend or drop the table is not in the build.
pub trait Presence: sealed::Presence {
    /// The table of a kind whose table is `T`.
    type Table<T>;

    /// The table of no rows, as `T`'s `Default` makes it where the kind is kept.
    fn empty<T: Default>() -> Self::Table<T>;

    /// The table made at `at`, where it stays: by `make`, handed the place, where the kind is
    /// kept, and of no bytes otherwise. What a table that holds a lock is made by.
    ///
    /// # Safety
    /// `at` is valid for writes of a table and aligned for it, and `make` writes a whole `T` at
    /// the place it is handed.
    unsafe fn init_at<T>(
        at: core::ptr::NonNull<Self::Table<T>>,
        make: impl FnOnce(core::ptr::NonNull<T>),
    );

    /// The table, to read, where the kind is kept.
    fn get<T>(table: &Self::Table<T>) -> Option<&T>;

    /// The table, to write, where the kind is kept.
    fn get_mut<T>(table: &mut Self::Table<T>) -> Option<&mut T>;

    /// Whether the kind is kept.
    const KEPT: bool;

    /// A value of the kind as a variant of an enum holds it: `T` where the kind is kept, and
    /// [`Unkept`] where it is not, a type of no value and no size, so the variant takes no room in
    /// the enum and every arm that reads it is left out of the build.
    type Record<T>;

    /// `value` as a variant holds it, where the kind is kept; `None` where it is not.
    fn record<T>(value: T) -> Option<Self::Record<T>>;

    /// The value `record` holds.
    fn read<T>(record: &Self::Record<T>) -> &T;

    /// The value `record` holds, taken out of it.
    fn take<T>(record: Self::Record<T>) -> T;

    /// The callback of a row of a kind that calls nothing (the session's own token): `()` where
    /// the kind is kept, and a type of no value where it is not, so a row's variant of it takes no
    /// room ([`Listener::Token`]).
    type Uncalled: RowCallback + fmt::Debug;

    /// That callback, where the kind is kept; `None` where it is not, which refuses the row.
    fn uncalled() -> Option<Self::Uncalled>;
}

/// A value of a kind a build keeps none of ([`Presence::Record`]): none is ever made, and it
/// takes no room.
pub enum Unkept<T> {
    /// Never made: its first field has no value.
    #[doc(hidden)]
    Never(
        core::convert::Infallible,
        core::marker::PhantomData<fn() -> T>,
    ),
}

impl<T> Unkept<T> {
    /// Anything at all, as a value that cannot be is read.
    fn absurd<R>(&self) -> R {
        match self {
            Self::Never(never, _) => match *never {},
        }
    }
}

mod sealed {
    /// The two answers to whether a kind is kept, and no other: what lets tables of the region
    /// policy, and their rows, state that they are empty at all zero bytes whichever a build
    /// gives, a kept table being its own table and an absent one no bytes.
    pub trait Presence {}

    impl Presence for super::Present {}
    impl Presence for super::Absent {}
}

/// A kind the tables keep: its table is the table itself.
#[derive(Debug)]
pub enum Present {}

impl Presence for Present {
    type Table<T> = T;

    fn empty<T: Default>() -> T {
        T::default()
    }

    unsafe fn init_at<T>(at: core::ptr::NonNull<T>, make: impl FnOnce(core::ptr::NonNull<T>)) {
        make(at);
    }

    fn get<T>(table: &T) -> Option<&T> {
        Some(table)
    }

    fn get_mut<T>(table: &mut T) -> Option<&mut T> {
        Some(table)
    }

    const KEPT: bool = true;

    type Record<T> = T;

    fn record<T>(value: T) -> Option<T> {
        Some(value)
    }

    fn read<T>(record: &T) -> &T {
        record
    }

    fn take<T>(record: T) -> T {
        record
    }

    type Uncalled = ();

    fn uncalled() -> Option<()> {
        Some(())
    }
}

/// A kind the tables keep none of: its table is [`AbsentTable`].
#[derive(Debug)]
pub enum Absent {}

/// The table of a kind the tables keep none of: no row, no byte and nothing to drop.
pub struct AbsentTable<T>(core::marker::PhantomData<fn() -> T>);

impl<T> AbsentTable<T> {
    /// The table of a kind kept by none: what a path that needs a table of the kind is handed
    /// where the tables keep none, so it finds no row in it.
    pub const fn new() -> Self {
        Self(core::marker::PhantomData)
    }
}

impl<T> Default for AbsentTable<T> {
    fn default() -> Self {
        Self::new()
    }
}

// SAFETY: an absent table is a `PhantomData`, no bytes.
unsafe impl<T> ZeroEmpty for AbsentTable<T> {}

impl<T> fmt::Debug for AbsentTable<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AbsentTable")
    }
}

impl Presence for Absent {
    type Table<T> = AbsentTable<T>;

    fn empty<T: Default>() -> AbsentTable<T> {
        AbsentTable::new()
    }

    unsafe fn init_at<T>(
        at: core::ptr::NonNull<AbsentTable<T>>,
        _make: impl FnOnce(core::ptr::NonNull<T>),
    ) {
        // SAFETY: `at` is valid for writes of the table (the caller's contract).
        unsafe { at.as_ptr().write(AbsentTable::new()) }
    }

    fn get<T>(_table: &AbsentTable<T>) -> Option<&T> {
        None
    }

    fn get_mut<T>(_table: &mut AbsentTable<T>) -> Option<&mut T> {
        None
    }

    const KEPT: bool = false;

    type Record<T> = Unkept<T>;

    fn record<T>(_value: T) -> Option<Unkept<T>> {
        None
    }

    fn read<T>(record: &Unkept<T>) -> &T {
        record.absurd()
    }

    fn take<T>(record: Unkept<T>) -> T {
        record.absurd()
    }

    type Uncalled = core::convert::Infallible;

    fn uncalled() -> Option<core::convert::Infallible> {
        None
    }
}

/// What the faces' tables answer about what their peers declared.
pub trait PeerDeclarations {
    /// Whether any face's peer declared an entity `plane` counts on a key that reaches `key`.
    fn declares(&self, plane: Plane, key: &str) -> bool;

    /// [`Self::declares`] of the faces whose peer is the node `node` names alone, compared as
    /// [`crate::peer_target::names_node`] compares a node: what a write filter addressed to one
    /// node counts (`SessionTables::address_write_filter`). `false` where no face's peer is
    /// that node, or where the faces' peers said nothing of who they are.
    fn declares_at(&self, plane: Plane, key: &str, node: &[u8]) -> bool;

    /// A count that moves whenever any face's peer tables change: an answer of [`Self::declares`]
    /// taken while this read the same still holds.
    fn written(&self) -> u64;
}

/// A session with no peer: nothing is declared, and nothing ever changes.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoPeers;

impl PeerDeclarations for NoPeers {
    fn declares(&self, _plane: Plane, _key: &str) -> bool {
        false
    }

    fn declares_at(&self, _plane: Plane, _key: &str, _node: &[u8]) -> bool {
        false
    }

    fn written(&self) -> u64 {
        0
    }
}

/// How an entity's declaration names its key on the wire.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyForm {
    /// The session's key expression declaration the key starts with, named by its id and the rest
    /// of the key. One that names no live declaration, or one the key does not start with, is not
    /// used: the key goes on the wire whole.
    pub prefix: Option<KeyexprHandle>,
    /// The declaration of the entity's own key, when the declaring ABI states one: the row holds
    /// it while it stands, as zenoh-pico's subscription keeps its own declared key. One that names
    /// no live declaration is not held.
    pub own: Option<OwnDeclaration>,
    /// What the retraction names beside the id.
    pub retraction: Retraction,
}

impl KeyForm {
    /// This form, its row holding `own`, the declaration of the entity's own key, as well.
    pub fn owning(self, own: Option<OwnDeclaration>) -> Self {
        Self { own, ..self }
    }

    /// The declaration whose hold the declaring caller hands the row ([`OwnDeclaration::handed`]),
    /// `None` when it hands none.
    fn handed(&self) -> Option<KeyexprHandle> {
        self.own.filter(|own| own.handed).map(|own| own.handle)
    }
}

/// The declaration of an entity's own key as its declaring caller states it ([`KeyForm::own`]),
/// and whose hold of it the entity's row keeps.
///
/// A caller that took a hold of the declaration for the entity hands it to the row: the row then
/// takes none of its own and the caller gives none back, so the declaration is held once from the
/// caller's take to the row's removal, as zenoh-pico's entity keeps the declared key its
/// declaration made. A declaration refused hands nothing: the caller keeps its hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnDeclaration {
    /// The declaration.
    pub handle: KeyexprHandle,
    /// Whether the caller hands the row the hold it took of it, which the row keeps as its own.
    pub handed: bool,
}

impl OwnDeclaration {
    /// `handle`, of which the row takes a hold of its own.
    pub const fn held(handle: KeyexprHandle) -> Self {
        Self {
            handle,
            handed: false,
        }
    }

    /// `handle`, of which the caller hands the row the hold it took.
    pub const fn handed(handle: KeyexprHandle) -> Self {
        Self {
            handle,
            handed: true,
        }
    }
}

/// What an entity's retraction names beside its id: the one record of it, read off the entity's
/// row ([`SessionTables::retraction_of`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Retraction {
    /// Nothing: the id alone.
    #[default]
    ById,
    /// The key, named as the entity's announcement names it ([`SessionTables::wire_of`]), read
    /// when the retraction is: the declaration its row holds while that stands, the whole key
    /// otherwise.
    AsAnnounced,
    /// The key, named as the declaring ABI states it: a declaration of the entity's own key that
    /// need not be the one its announcement names, and the rest of the key past it.
    Named(RetractionKey),
}

/// An entity's key, as its row keeps it.
#[derive(Debug)]
pub struct EntityKey<Key> {
    key: Key,
    prefix: Option<KeyexprHandle>,
    /// The declaration of the entity's own key, which the row holds as it holds `prefix`: the one
    /// the form states, or else the one a named retraction names, which the entity's retraction
    /// names after every other holder may have let it go.
    named: Option<KeyexprHandle>,
    retraction: Retraction,
    /// Whether the key passed the wire's pre-emit gate when the row was made: judged once there,
    /// so the key is not walked again at each link it is announced or replayed on
    /// (`NamedKey::check_outbound`). A build without the gate keeps no judgement.
    #[cfg(all(feature = "outbound-key-canon", feature = "storage-profile"))]
    proven: bool,
}

impl<Key: KeyBacking> EntityKey<Key> {
    /// The key.
    pub fn as_str(&self) -> &str {
        self.key.as_str()
    }

    /// The declaration the key is named by on the wire, if any.
    pub fn prefix(&self) -> Option<KeyexprHandle> {
        self.prefix
    }

    /// What the retraction names beside the id, as the declaration stated it.
    pub fn retraction(&self) -> Retraction {
        self.retraction
    }
}

impl<Key: KeyBacking> EntityKey<Key> {
    /// The key as the row keeps it ([`RowKey`]), lent with the declaration of the entity's own
    /// key when the row holds one, else the one the key is named by.
    pub fn lent(&self) -> RowKey {
        RowKey::of(self.key.as_str(), self.named.or(self.prefix))
    }
}

impl<Key> EntityKey<Key> {
    /// The declaration of the entity's own key the row holds, `None` when it holds none: what a
    /// program asking for the entity's key is lent beside the key's text.
    pub fn named(&self) -> Option<KeyexprHandle> {
        self.named
    }

    /// The declarations the row holds, each once: the one the key is named by, and the one of the
    /// entity's own key when that is another.
    pub fn holds(&self) -> HeldKeyexprs {
        (
            self.prefix,
            self.named.filter(|&named| Some(named) != self.prefix),
        )
    }
}

/// An entity's key as the wire carries it: a key expression declaration's id, `0` for none, and
/// what follows the declared prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WireForm<'a> {
    /// The declaration's id, `0` when the key goes whole.
    pub mapping: ExprId,
    /// The rest of the key.
    pub suffix: &'a str,
}

/// The count of a key expression declaration's holders ([`KeyexprRow::holds`]): a declaration
/// whose count is at its `MAX` takes no further holder.
pub type KeyexprHolds = u16;

/// A key expression the session declares. `Len` is the integer its key's length is kept in
/// ([`Storage::KeyLen`]).
#[derive(Debug)]
pub struct KeyexprRow<Key, Len = caps::KeyLen> {
    key: Key,
    head: KeyexprHead<Len>,
    /// The links the declaration is told to (`link-sets`): every link for one declared on none.
    /// A declaration on a set is a declaration of its own, apart from one of the same key on
    /// another set or on none ([`SessionTables::declare_keyexpr_on`]).
    links: RowLinks,
}

impl<Key, Len: crate::bounded::KeyLength> KeyexprRow<Key, Len> {
    /// The id the wire names it by.
    pub fn id(&self) -> ExprId {
        self.head.id()
    }

    /// Its holders: the declarations of the program and the entities that name it.
    pub fn holds(&self) -> KeyexprHolds {
        self.head.holds()
    }

    /// What a holder reads and counts at the row's own address ([`KeyexprHead`]).
    pub fn head(&self) -> &KeyexprHead<Len> {
        &self.head
    }

    /// The links the declaration is told to: every link for one declared on none.
    pub fn links(&self) -> RowLinks {
        self.links
    }
}

impl<Key: KeyBacking, Len> KeyexprRow<Key, Len> {
    /// The key.
    pub fn key(&self) -> &str {
        self.key.as_str()
    }
}

/// The part of a key expression declaration's row a holder reaches by the row's address, with no
/// lock of the session: the declaration's id, the length of its key, its count of holders and the
/// tables the row lies in. The address stays the row's while the row stands on every policy:
/// a table placed in a region or lent at the open keeps its rows where they are, and a growable
/// one keeps them in chunks that are only ever added (`Chunked`).
///
/// The count is the declaration's one count: the table's own declarations and entities take and
/// give back holds of it under the session's lock, and a holder that keeps the row's address takes
/// and gives back its own at its count ([`KeyexprCount`]), by the row it holds. The last hold is let go of only by the table
/// ([`SessionTables::undeclare_keyexpr`]), which removes the row and has the declaration retracted.
///
/// A holder names the row by its address, so the count's word carries only what tells the row's
/// declarations apart: the generation of the row's slot, which moves each time a row leaves it.
/// A hold kept past a retraction that took the declaration whatever held it is then told from the
/// declaration that took the row next, up to the bound the generation has: a stale hold given back
/// after the slot was taken again a multiple of 65536 times reads as the new one's. The generation
/// is not held at its last value to close that: a slot that stopped being taken would leave a
/// bounded table one row short for good, a refusal every later declaration would meet, against a
/// stale holder outliving that many declarations of one row, which only a program that retracts a
/// key it still holds can make.
#[derive(Debug)]
pub struct KeyexprHead<Len = caps::KeyLen> {
    /// The count of the declaration's holders, the one part of the head a holder that is not the
    /// table touches: the same type whatever `Len` is, so a holder names it alone.
    count: KeyexprCount,
    /// The id the wire names the declaration by.
    id: ExprId,
    /// The length of the declared key, in bytes, in the integer of the table's policy
    /// ([`Storage::KeyLen`]).
    key_len: Len,
    /// The address of the tables the row lies in.
    table: usize,
}

impl<Len: crate::bounded::KeyLength> KeyexprHead<Len> {
    /// The head of a declaration of `id` on a key of `key_len` bytes in the tables at `table`. It
    /// is held by none until the table takes its first hold at the generation of the row it was
    /// put in ([`KeyexprCount::first_hold`]): a hold kept of the row's last declaration takes and
    /// gives back nothing in between.
    fn new(id: ExprId, key_len: Len, table: usize) -> Self {
        Self {
            count: KeyexprCount(AtomicU32::new(0)),
            id,
            key_len,
            table,
        }
    }

    /// The id the wire names the declaration by.
    pub fn id(&self) -> ExprId {
        self.id
    }

    /// Its holders now.
    pub fn holds(&self) -> KeyexprHolds {
        self.count.holds()
    }

    /// How many bytes of a key the declaration covers: the length of its own key, which every key
    /// named by it begins with.
    pub fn key_len(&self) -> usize {
        self.key_len.get()
    }

    /// The count of the declaration's holders, where a holder takes and gives back its hold.
    pub fn count(&self) -> &KeyexprCount {
        &self.count
    }
}

/// A declaration's count of holders at its row's address ([`KeyexprHead`]): the generation of
/// the row's slot in the upper half of one word of the machine's atomic width and the count in
/// the lower, so a hold taken or given back here is of the declaration its holder took it of.
#[derive(Debug)]
pub struct KeyexprCount(AtomicU32);

/// Why a declaration's row took no more hold at its address ([`KeyexprCount::retain`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowHoldRefused {
    /// The count holds as many holders as it can.
    Full,
    /// The row holds no declaration at the generation asked: its last holder let go of it, or a
    /// retraction took it whatever held it, whatever took the row's place since.
    Released,
}

impl KeyexprCount {
    /// The table's first hold of the declaration it put in `row`, at `row`'s generation.
    fn first_hold(&self, row: KeyexprHandle) {
        self.0.store(
            Self::word(Self::generation_of(row), 1),
            core::sync::atomic::Ordering::Release,
        );
    }

    /// No holder of the declaration in `row` from here on, whatever held it: a holder at the
    /// address takes no more hold of it and gives its own back to the table, which finds the row
    /// gone.
    fn retract(&self, row: KeyexprHandle) {
        self.0.store(
            Self::word(Self::generation_of(row), 0),
            core::sync::atomic::Ordering::Release,
        );
    }

    /// The count's word of `holds` holders at `generation`.
    fn word(generation: u16, holds: KeyexprHolds) -> u32 {
        (u32::from(generation) << 16) | u32::from(holds)
    }

    /// The generation `row` was taken at.
    fn generation_of(row: KeyexprHandle) -> u16 {
        (row.to_bits().get() >> 16) as u16
    }

    /// The generation in `word`.
    fn generation_in(word: u32) -> u16 {
        (word >> 16) as u16
    }

    /// The count of holders in `word`.
    fn holds_of(word: u32) -> KeyexprHolds {
        (word & 0xffff) as KeyexprHolds
    }

    /// Its holders now.
    pub fn holds(&self) -> KeyexprHolds {
        Self::holds_of(self.0.load(core::sync::atomic::Ordering::Relaxed))
    }

    /// One more hold of the declaration in `row`, for a holder that already holds one: refused,
    /// taking none, when the count holds as many as it can, and when the row holds no declaration
    /// at `row`'s generation (its last holder let go of it, or a retraction took it, whatever
    /// took the row's place since).
    pub fn retain(&self, row: KeyexprHandle) -> Result<(), RowHoldRefused> {
        let generation = Self::generation_of(row);
        let mut now = self.0.load(core::sync::atomic::Ordering::Relaxed);
        loop {
            let holds = Self::holds_of(now);
            if Self::generation_in(now) != generation || holds == 0 {
                return Err(RowHoldRefused::Released);
            }
            if holds == KeyexprHolds::MAX {
                return Err(RowHoldRefused::Full);
            }
            // Under the bound, so the count does not carry into the generation.
            match self.0.compare_exchange_weak(
                now,
                now.wrapping_add(1),
                core::sync::atomic::Ordering::AcqRel,
                core::sync::atomic::Ordering::Relaxed,
            ) {
                Ok(_) => return Ok(()),
                Err(seen) => now = seen,
            }
        }
    }

    /// Let go of one hold of the declaration in `row` when it is not the last: `false`, taking
    /// nothing, when it is the last, or the row holds no declaration at `row`'s generation. The
    /// last is let go of by the table, under the session's lock
    /// ([`SessionTables::undeclare_keyexpr`]), which removes the row: a count that reached none
    /// here would leave a row no one removes.
    pub fn release_shared(&self, row: KeyexprHandle) -> bool {
        let generation = Self::generation_of(row);
        let mut now = self.0.load(core::sync::atomic::Ordering::Relaxed);
        loop {
            if Self::generation_in(now) != generation || Self::holds_of(now) <= 1 {
                return false;
            }
            match self.0.compare_exchange_weak(
                now,
                now.wrapping_sub(1),
                core::sync::atomic::Ordering::AcqRel,
                core::sync::atomic::Ordering::Relaxed,
            ) {
                Ok(_) => return true,
                Err(seen) => now = seen,
            }
        }
    }

    /// Let go of one hold, for the table that holds the row: `true` when it was the last, and the
    /// row is to go. A count of none, which a row the table still holds never has, lets go of
    /// nothing.
    fn release(&self) -> bool {
        let mut now = self.0.load(core::sync::atomic::Ordering::Relaxed);
        loop {
            let holds = Self::holds_of(now);
            if holds == 0 {
                return false;
            }
            match self.0.compare_exchange_weak(
                now,
                now.wrapping_sub(1),
                core::sync::atomic::Ordering::AcqRel,
                core::sync::atomic::Ordering::Relaxed,
            ) {
                Ok(_) => return holds == 1,
                Err(seen) => now = seen,
            }
        }
    }
}

/// How many words of an entity's row the ABI that declared it keeps ([`KeyLoan`]): the four of the
/// loan of the entity's key the ABI hands out a pointer to, and the two of the address of the
/// session's engine, which no column of the row holds (the row is of the tables, not of an engine,
/// and an engine reached as a trait object is named by two words). The row the words lie in is
/// their address's in the one table of entities ([`SessionTables::entity_of_key_loan`]), so they
/// do not name it; what else the loan names is read from the row's own columns where they lie: the
/// key's text, and the declaration it is lent with ([`EntityKey`]'s).
pub const KEY_LOAN_WORDS: usize = 6;

/// What the ABI that declared an entity keeps of it in the entity's row, written once by that ABI
/// as the entity is declared and read by it where it lies while the row stands: the loan of the
/// entity's key a door hands out a pointer to, and what the loan names its session and its
/// declaration by. The core neither reads nor writes these words, but zeroes them when the row is
/// put; they stand at one address while the row does, since a row of the slot map never moves.
#[repr(transparent)]
pub struct KeyLoan(core::cell::UnsafeCell<[usize; KEY_LOAN_WORDS]>);

impl KeyLoan {
    /// No loan written yet: every word zero. What an engine that keeps its entities' records apart
    /// from these tables puts in each record of a kind with a key a door lends.
    pub const fn zero() -> Self {
        Self(core::cell::UnsafeCell::new([0; KEY_LOAN_WORDS]))
    }

    /// The words, where they lie.
    pub fn words(&self) -> core::ptr::NonNull<[usize; KEY_LOAN_WORDS]> {
        // SAFETY: an `UnsafeCell`'s pointer is never null.
        unsafe { core::ptr::NonNull::new_unchecked(self.0.get()) }
    }
}

impl core::fmt::Debug for KeyLoan {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // The words are the ABI's, written through their pointer: nothing of them is read here.
        f.write_str("KeyLoan")
    }
}

/// How many words a write filter's row keeps of its entity's facts for the ABI that declared it
/// ([`FilterFacts`]).
pub const FILTER_FACTS_WORDS: usize = 1;

/// The facts of a write filter's entity its declaring ABI keeps in the filter's row, as plain
/// words: what each write of the entity is sent with (a publisher's QoS and the encoding it was
/// declared with), written once as the entity is declared and read where they lie while the row
/// stands, so the ABI keeps no record of the entity of its own. The core neither reads nor writes
/// them, but zeroes them when the row is put; they hold nothing to let go of.
#[repr(transparent)]
pub struct FilterFacts(core::cell::UnsafeCell<[usize; FILTER_FACTS_WORDS]>);

impl FilterFacts {
    /// No fact written yet: every word zero.
    pub const fn zero() -> Self {
        Self(core::cell::UnsafeCell::new([0; FILTER_FACTS_WORDS]))
    }

    /// The words, where they lie.
    pub fn words(&self) -> core::ptr::NonNull<[usize; FILTER_FACTS_WORDS]> {
        // SAFETY: an `UnsafeCell`'s pointer is never null.
        unsafe { core::ptr::NonNull::new_unchecked(self.0.get()) }
    }
}

impl core::fmt::Debug for FilterFacts {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // The words are the ABI's, written through their pointer: nothing of them is read here.
        f.write_str("FilterFacts")
    }
}

/// A row of the one table of entities: a subscriber of the session's, a liveliness subscriber, a
/// liveliness token or a queryable, its kind its callback's variant ([`Listener`]). A liveliness
/// subscriber's entity id is its Interest's.
#[derive(Debug)]
pub struct SubscriberRow<Key, Cb> {
    id: EntityId,
    key: EntityKey<Key>,
    /// What [`KeyFacts`] reads of the key, read once at the declaration so that a sample or a
    /// query matched against it does not scan the key again.
    facts: KeyFacts,
    origin: Locality,
    /// A queryable's: whether it answers for its whole key.
    complete: bool,
    /// A liveliness subscriber's: whether it asked for the tokens alive when it was declared. A
    /// queryable's: whether it answers for a history cache, which the rows kept for caches count.
    history: bool,
    /// Set by the responder's `Declare(DeclFinal)` that ends a liveliness subscriber's history. A
    /// cell, so the mark is set through a shared row, which a row whose calls read it in place is
    /// only ever reached by.
    history_complete: Cell<bool>,
    /// What the ABI that declared the entity keeps of it ([`KeyLoan`]).
    loan: KeyLoan,
    /// The links its entity hears, answers and is told through ([`RowLinks::admits`]): every link
    /// unless the entity was declared on a set (`link-sets`).
    links: RowLinks,
    callback: Cb,
}

impl<Key, Cb> SubscriberRow<Key, Cb> {
    /// Its entity id.
    pub fn id(&self) -> EntityId {
        self.id
    }

    /// The links its entity hears, answers and is told through.
    pub fn links(&self) -> RowLinks {
        self.links
    }

    /// Its key.
    pub fn key(&self) -> &EntityKey<Key> {
        &self.key
    }

    /// The origins of the samples it hears, or of the queries it answers.
    pub fn origin(&self) -> Locality {
        self.origin
    }

    /// Whether it answers for its whole key: a queryable's that said so, no other kind's.
    pub fn complete(&self) -> bool {
        self.complete
    }

    /// Its callback.
    pub fn callback(&self) -> &Cb {
        &self.callback
    }

    /// Its callback, the row let go of.
    pub fn into_callback(self) -> Cb {
        self.callback
    }
}

impl<Key, S, L, T, Q> SubscriberRow<Key, Listener<S, L, T, Q>> {
    /// The row read as a liveliness subscriber's; `None` for a subscriber's.
    pub fn liveliness(&self) -> Option<LivelinessSubscriberRow<'_, Key, L>> {
        let callback = self.callback.tokens()?;
        Some(LivelinessSubscriberRow {
            id: self.id,
            key: &self.key,
            history: self.history,
            history_complete: &self.history_complete,
            links: self.links,
            callback,
        })
    }
}

/// A liveliness subscriber of the session's, read off its row of the subscribers' one table
/// ([`SubscriberRow::liveliness`]): its entity id is its Interest's.
#[derive(Debug)]
pub struct LivelinessSubscriberRow<'a, Key, Cb> {
    id: EntityId,
    key: &'a EntityKey<Key>,
    history: bool,
    history_complete: &'a Cell<bool>,
    links: RowLinks,
    callback: &'a Cb,
}

impl<'a, Key, Cb> LivelinessSubscriberRow<'a, Key, Cb> {
    /// Its entity id, which its Interest carries.
    pub fn id(&self) -> EntityId {
        self.id
    }

    /// Its key.
    pub fn key(&self) -> &'a EntityKey<Key> {
        self.key
    }

    /// Whether it asked for the tokens alive when it was declared.
    pub fn history(&self) -> bool {
        self.history
    }

    /// The links its Interest is asked on and its tokens are heard through.
    pub fn links(&self) -> RowLinks {
        self.links
    }

    /// Whether it asked for the tokens alive when it was declared and the responder has ended
    /// that history.
    pub fn history_complete(&self) -> bool {
        self.history && self.history_complete.get()
    }

    /// Its callback.
    pub fn callback(&self) -> &'a Cb {
        self.callback
    }
}

/// The Interest a write filter holds open, kept in the filter's row: the filter is its one holder,
/// as zenoh-pico's filter context keeps its Interest's id, so the Interest's key and kind are the
/// filter's own and the row keeps only what the Interest adds to them.
#[derive(Clone, Copy, Debug)]
struct HeldInterest {
    id: EntityId,
    mapping_id: ExprId,
    aggregate: bool,
    /// Where in the filter's key the rest of the key the Interest names lies, as a start and a
    /// length, so the row keeps no copy of it; `None` for no rest.
    suffix: Option<(u16, u16)>,
}

/// What names a write filter on the wire, kept in its row ([`FilterNumber`] at its declaration):
/// the id a filter spent is the one the session's groups are asked by, so its row keeps it until
/// the filter goes, whether or not the peers were asked an Interest by it.
#[derive(Clone, Copy, Debug)]
enum FilterName {
    /// The Interest it asks the peers, numbered by the id it spent.
    Asks(HeldInterest),
    /// No Interest, and the id it spent all the same.
    Spent(EntityId),
    /// No Interest and no id.
    Quiet,
}

impl FilterName {
    /// The id the filter spent, `None` for one that spent none.
    fn spent(self) -> Option<EntityId> {
        match self {
            Self::Asks(held) => Some(held.id),
            Self::Spent(id) => Some(id),
            Self::Quiet => None,
        }
    }
}

/// The Interest a write filter holds open, read off its row ([`WriteFilterRow::interest`]): what
/// a link is asked, borrowed from the row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilterInterest<'a> {
    /// The id the Interest carries.
    pub id: EntityId,
    /// What it asks about: what the filter counts.
    pub kind: InterestKind,
    /// The key it asks about: the filter's.
    pub key: &'a str,
    /// The key expression declaration it names its key by, `0` for none.
    pub mapping_id: ExprId,
    /// Whether it asks the peer for aggregated answers.
    pub aggregate: bool,
    /// The rest of the key it names after its declaration: the whole key when it names none.
    pub suffix: Option<&'a str>,
}

/// How an Interest names its key on the wire: a key expression declaration of the session and the
/// rest of the key after it, or the whole key with `mapping_id` `0`, and whether it asks the peer
/// for aggregated answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InterestName<'a> {
    /// The declaration, `0` for none.
    pub mapping_id: ExprId,
    /// What follows the declaration's key; the whole key when `mapping_id` is `0`.
    pub suffix: Option<&'a str>,
    /// Ask the peer to answer aggregated.
    pub aggregate: bool,
}

impl<'a> InterestName<'a> {
    /// `key` whole, by no declaration, not aggregated: how a matching listener asks.
    pub fn whole(key: &'a str) -> Self {
        Self {
            mapping_id: 0,
            suffix: Some(key),
            aggregate: false,
        }
    }
}

/// How the row of a write filter on `key` keeps the `name` of its Interest: its declaration, whether it aggregates, and
/// where in `key` its rest lies, read there rather than copied. A rest is the tail of the key it
/// names, so it is found at the end of `key`, else anywhere in it; one found nowhere is named as
/// `key` whole by no declaration, the same key. `None` for a key too long to be told by a range.
// Inlined into its one caller, the write filter's admission: out of line it adds a call and a
// frame of its own to the bytes it was inlined as there.
#[inline(always)]
fn kept_name(key: &str, name: InterestName<'_>) -> Option<KeptName> {
    let range = |at: usize, len: usize| Some((u16::try_from(at).ok()?, u16::try_from(len).ok()?));
    let kept = |mapping_id, suffix| KeptName {
        mapping_id,
        aggregate: name.aggregate,
        suffix,
    };
    let Some(rest) = name.suffix else {
        return Some(kept(name.mapping_id, None));
    };
    // Searched as bytes: a text search brings the pattern searcher and the panic formatting of a
    // text slice into every image that holds an Interest. A rest is whole UTF-8, so the place it
    // starts at is a character boundary of `key`.
    let (bytes, wanted) = (key.as_bytes(), rest.as_bytes());
    let tail = key
        .len()
        .checked_sub(rest.len())
        .filter(|_| bytes.ends_with(wanted));
    let inside =
        || (0..key.len()).find(|&at| bytes.get(at..).is_some_and(|from| from.starts_with(wanted)));
    match tail.or_else(inside) {
        Some(at) => Some(kept(name.mapping_id, Some(range(at, rest.len())?))),
        None => Some(kept(0, Some(range(0, key.len())?))),
    }
}

/// An [`InterestName`] as the row of its write filter keeps it ([`kept_name`]).
struct KeptName {
    mapping_id: ExprId,
    aggregate: bool,
    /// Where in the key the rest lies, as a start and a length; `None` for no rest.
    suffix: Option<(u16, u16)>,
}

/// A publisher's or a querier's write filter: whether a put or a get is sent at all.
#[derive(Debug)]
pub struct WriteFilterRow<Key: KeyBacking> {
    plane: Plane,
    /// What names it on the wire: the Interest it holds, or the id it spent asking the peers
    /// nothing, or nothing.
    named: FilterName,
    key: Key,
    /// The declaration the entity's key is named by, which the row holds as an entity's row holds
    /// its own ([`EntityKey::named`]), so the entity keeps no hold of its key; `None` for none.
    own: Option<KeyexprHandle>,
    count_local: bool,
    /// Who it is declared for: an entity, or a matching listener declared on a key, which owns it,
    /// counts apart from the publishers' and the queriers' bounds, and takes it with it.
    owner: FilterOwner,
    /// How many matching listeners are declared on it: its status is read for them alone.
    listeners: u16,
    /// The words its entity's ABI keeps the loan of the entity's key in ([`KeyLoan`]): zero until
    /// that ABI writes them, and at one address while the row stands.
    loan: KeyLoan,
    /// The facts its entity's ABI keeps of the entity ([`FilterFacts`]).
    facts: FilterFacts,
    /// The schema of the encoding its entity was declared with, kept as given where the session
    /// keeps its keys, with the row and let go of with it: bytes no one reads as text. `None`
    /// for an entity declared with none; an empty schema is kept as no bytes.
    schema: Option<<Key as KeyBacking>::Bytes>,
    /// Whether it matched when it was last read for its listeners (zenoh-pico's
    /// `ctx->state != WRITE_FILTER_ACTIVE`): each listener told otherwise is owed the change.
    matching: Cell<bool>,
    /// What the peers answered, with the count of [`PeerDeclarations::written`] it was read at.
    verdict: Cell<Option<(u64, bool)>>,
    /// The links a write of its entity that states no set of its own is sent on (a publisher's
    /// set, `entity-link-restriction`): every link until its entity's ABI limits it
    /// ([`SessionTables::limit_write_filter_links`]).
    links: Cell<RowLinks>,
    /// The one node every write of its entity is addressed to (a publisher declared for one
    /// node), whose face's peer alone its answer and its listeners count
    /// ([`SessionTables::address_write_filter`]); `None` for every node.
    #[cfg(feature = "publish-statements")]
    node: Cell<Option<SessionZid>>,
    /// How a write of the filter's entity that brings nothing of its own is sent the plain way,
    /// stated by that entity ([`SessionTables::keep_write_filter_plain`]); `None` sends it the
    /// general way.
    #[cfg(feature = "alloc")]
    plain: Cell<Option<PlainWay>>,
    /// The sender's epoch at which the plain way was found written from its head on every link
    /// ([`Self::keep_plan`]): a put at the same epoch is written from it with nothing asked again.
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    planned: Cell<Option<u64>>,
}

/// Who a write filter is declared for. A build that keeps no matching listener declared on a key
/// (`key-matching-listener`) has the entity alone, so a filter's row keeps no column for it and
/// no bound or undeclaration of such a listener's filter is linked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FilterOwner {
    /// A publisher or a querier.
    Entity,
    /// A matching listener declared on a key, with no entity's filter to judge through: one that
    /// counts what the peers declare (`peers`), or the session's own entities alone, which asks
    /// the peers nothing.
    #[cfg(feature = "key-matching-listener")]
    KeyListener { peers: bool },
}

impl FilterOwner {
    /// Whether a filter of `self`'s and one of `other`'s are held to the same bound: an entity's
    /// to the entities', every key listener's to the key listeners', whatever it counts.
    fn bound_with(self, other: Self) -> bool {
        match (self, other) {
            (Self::Entity, Self::Entity) => true,
            #[cfg(feature = "key-matching-listener")]
            (Self::KeyListener { .. }, Self::KeyListener { .. }) => true,
            #[cfg(feature = "key-matching-listener")]
            _ => false,
        }
    }
}

/// What numbers a write filter on the wire, as its admission takes an id for it or none.
#[derive(Clone, Copy)]
enum FilterNumber<'a> {
    /// The Interest it asks the peers, named so and numbered by the id the filter takes.
    Asks(InterestName<'a>),
    /// No Interest, and an id spent all the same, as zenoh-pico's `_z_add_interest` takes one
    /// before it decides whether to send: an entity's filter, which the session's groups are
    /// asked for their members' declarations by.
    Spends,
    /// No Interest and no id: nothing names the filter on the wire.
    Quiet,
}

/// How a write of a write filter's entity that brings nothing of its own is sent the plain way:
/// the facts it is sent from and the head they write. The declaration that names the entity's key
/// is not kept here: the entity names it on every write (its wire key), and the row holds it
/// (`WriteFilterRow::own`).
#[cfg(feature = "alloc")]
#[derive(Clone, Copy, Debug)]
pub struct PlainWay {
    /// The facts the Put is sent from.
    pub params: crate::publish_options::PlainPutParams,
    /// The Put's bytes up to its payload's length, written once here for the declaration that
    /// names the entity's key and the QoS: `None` for a key no declaration names by an id.
    #[cfg(feature = "codec-push")]
    pub head: Option<crate::lent_push::PutHead>,
}

/// A plain put of a write filter's way as its plan holds it ([`WriteFilterRow::planned_put`]):
/// the filter's key named by the head's declaration alone, the head and the facts it is sent from.
/// Made by the row alone, from a plan it checked, so no holder pairs a key with a head of its own.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
#[derive(Clone, Copy, Debug)]
pub struct PlannedPut<'r> {
    key: crate::named_key::NamedKey<'r>,
    head: crate::lent_push::PutHead,
    params: crate::publish_options::PlainPutParams,
}

#[cfg(all(feature = "alloc", feature = "codec-push"))]
impl<'r> PlannedPut<'r> {
    /// The filter's key, named by the declaration the head was written for, on the text the
    /// sender gave ([`WriteFilterRow::planned_put`]).
    pub fn key(&self) -> crate::named_key::NamedKey<'r> {
        self.key
    }

    /// The Put's head.
    pub fn head(&self) -> crate::lent_push::PutHead {
        self.head
    }

    /// The facts the Put is sent from.
    pub fn params(&self) -> crate::publish_options::PlainPutParams {
        self.params
    }
}

/// A key expression declaration as its holder names it: the id the wire names it by, `0` for
/// none, and the row of the session's tables the holder found it at, `None` for a holder that
/// knows only the id. A row is read in place while it still holds the id
/// ([`SessionTables::keyexpr_at`]), so a holder that kept one never searches the declarations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyexprRef {
    /// The id the wire names the declaration by.
    pub id: ExprId,
    /// The row the holder found it at.
    pub row: Option<KeyexprHandle>,
}

impl KeyexprRef {
    /// The declaration `id` names, at no row known.
    pub const fn by_id(id: ExprId) -> Self {
        Self { id, row: None }
    }
}

impl<Key: KeyBacking> WriteFilterRow<Key> {
    /// What it counts.
    pub fn plane(&self) -> Plane {
        self.plane
    }

    /// The Interest it holds, `None` when it asks the peers nothing.
    pub fn interest(&self) -> Option<FilterInterest<'_>> {
        let FilterName::Asks(held) = self.named else {
            return None;
        };
        let key = self.key.as_str();
        Some(FilterInterest {
            id: held.id,
            kind: self.plane.interest_kind(),
            key,
            mapping_id: held.mapping_id,
            aggregate: held.aggregate,
            suffix: held.suffix.and_then(|(at, len)| {
                let at = usize::from(at);
                key.get(at..at.checked_add(usize::from(len))?)
            }),
        })
    }

    /// The key it filters on.
    pub fn key(&self) -> &str {
        self.key.as_str()
    }

    /// The key it filters on as its row lends it, with the declaration the row holds that the key
    /// is named by ([`RowKey`]): what a program asking for the entity's key is lent.
    pub fn lent_key(&self) -> RowKey {
        self.row_key()
    }

    /// The words its entity's ABI keeps the loan of the entity's key in ([`KeyLoan`]), where
    /// they lie: zero until that ABI writes them, and at this address while the row stands.
    pub fn key_loan(&self) -> core::ptr::NonNull<[usize; KEY_LOAN_WORDS]> {
        self.loan.words()
    }

    /// The words its entity's ABI keeps the entity's facts in ([`FilterFacts`]), where they lie.
    pub fn facts(&self) -> core::ptr::NonNull<[usize; FILTER_FACTS_WORDS]> {
        self.facts.words()
    }

    /// The schema of the encoding its entity was declared with, its bytes as given; `None` for
    /// an entity declared with none.
    pub fn schema(&self) -> Option<&[u8]> {
        self.schema.as_ref().map(ByteBacking::as_bytes)
    }

    /// The declaration the row holds that its key is named by, `None` when it holds none: what a
    /// program asking for the entity's key is lent beside the key's text.
    pub fn own(&self) -> Option<KeyexprHandle> {
        self.own
    }

    /// The id the filter of an entity spent, by which the session's groups are asked for their
    /// members' declarations on its plane and key; `None` for a filter that spent none, and for
    /// a matching listener's own filter, which asks no group.
    pub fn group_ask_id(&self) -> Option<EntityId> {
        match self.owner {
            FilterOwner::Entity => self.named.spent(),
            #[cfg(feature = "key-matching-listener")]
            FilterOwner::KeyListener { .. } => None,
        }
    }

    /// The links a write of its entity that states no set of its own is sent on: every link for an
    /// entity its ABI limited to none.
    pub fn links(&self) -> RowLinks {
        self.links.get()
    }

    /// The one node every write of its entity is addressed to, `None` for every node: always
    /// `None` in a build without `publish-statements`, where no filter is addressed.
    pub fn node(&self) -> Option<SessionZid> {
        #[cfg(feature = "publish-statements")]
        {
            self.node.get()
        }
        #[cfg(not(feature = "publish-statements"))]
        {
            None
        }
    }

    /// How a write that brings nothing of its own is sent the plain way, when its entity said.
    #[cfg(feature = "alloc")]
    pub fn plain(&self) -> Option<PlainWay> {
        self.plain.get()
    }

    /// Whether the session's own entities count.
    pub fn count_local(&self) -> bool {
        self.count_local
    }

    /// Whether it matched when it was last read for its listeners.
    pub fn matching(&self) -> bool {
        self.matching.get()
    }

    /// The put of the plain way on `key` as planned at `epoch`, while the plan stands there:
    /// `None` for a row planned at another epoch or never, which the sender plans again, and for a
    /// put on a key other than the row's, whose way the plan says nothing of. Its key is named on
    /// `key`, the text the sender holds itself, so a send made once the tables are let go of names
    /// the key as the plan does.
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    pub fn planned_put<'k>(&self, epoch: u64, key: &'k str) -> Option<PlannedPut<'k>> {
        if self.planned.get() != Some(epoch) {
            return None;
        }
        // By its place first: a publisher puts on the text its row lent it at its declaration,
        // so its bytes are compared only for a key the caller holds elsewhere.
        let own = self.key.as_str();
        let same = core::ptr::eq(key, own) || key == own;
        if !same {
            return None;
        }
        let way = self.plain.get()?;
        let head = way.head?;
        Some(PlannedPut {
            key: crate::named_key::NamedKey::by_head(key, &head)?,
            head,
            params: way.params,
        })
    }

    /// Plan the plain way at the sender's `epoch`, `named` being the key a put of the way was
    /// sent on as the session names it: kept when that is the filter's key named by the way's
    /// head's declaration alone, and dropped when it is the filter's key named otherwise. A put on
    /// another key says nothing of the way, so a plan standing for the filter's key stands on.
    /// The sender answers for the rest its epoch stands for (its links, and what the filter's
    /// answer and the put's way are read from). Whether the plan was kept.
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    pub fn keep_plan(&self, epoch: u64, named: crate::named_key::NamedKey<'_>) -> bool {
        if named.text() != self.key.as_str() {
            return false;
        }
        let holds = self
            .plain
            .get()
            .and_then(|way| way.head)
            .is_some_and(|head| head.names(named.wire()));
        self.planned.set(holds.then_some(epoch));
        holds
    }
}

/// A matching listener: a callback of a write filter, told when what the filter counts starts or
/// stops matching, and gone with it ([`SessionTables::undeclare_write_filter`]). One declared on a
/// key owns the filter it is declared on, which goes with it.
#[derive(Debug)]
pub struct MatchingRow<Cb> {
    filter: WriteFilterHandle,
    /// Whether it was declared on a key, and owns its filter: never in a build that keeps no such
    /// listener (`key-matching-listener`), whose rows keep no column for it.
    #[cfg(feature = "key-matching-listener")]
    owns_filter: bool,
    /// The status its callback was last handed: one apart from its filter's is owed to it
    /// ([`SessionTables::take_owed_matching`]), so a change and the change back before the first
    /// was handed owe it nothing.
    told: Cell<bool>,
    callback: Cb,
}

impl<Cb> MatchingRow<Cb> {
    /// A listener of `filter`, which does not own it, told nothing yet.
    fn on(filter: WriteFilterHandle, callback: Cb) -> Self {
        Self {
            filter,
            #[cfg(feature = "key-matching-listener")]
            owns_filter: false,
            told: Cell::new(false),
            callback,
        }
    }

    /// The write filter it is declared on.
    pub fn filter(&self) -> WriteFilterHandle {
        self.filter
    }

    /// Whether it was declared on a key, and owns its filter.
    pub fn owns_filter(&self) -> bool {
        #[cfg(feature = "key-matching-listener")]
        {
            self.owns_filter
        }
        #[cfg(not(feature = "key-matching-listener"))]
        {
            false
        }
    }

    /// Its callback.
    pub fn callback(&self) -> &Cb {
        &self.callback
    }

    /// Its callback, the row let go of.
    pub fn into_callback(self) -> Cb {
        self.callback
    }
}

/// A get the session waits on: the key its replies must intersect, how they are consolidated
/// over every leg, how many legs still owe their Final, when it ends unanswered, and whether it
/// ended. The request id its legs carry is its handle's ([`request_of`]), so the row keeps none.
#[derive(Debug)]
pub struct PendingGetRow<Key, Cb, L> {
    /// `None` for a get that takes a reply on any key (pico's `_anyke`).
    gate: Option<Key>,
    /// One mode for the get, whatever leg a reply comes by, as zenoh keeps the reception mode in
    /// the query's state.
    mode: crate::query_mode::ConsolidationMode,
    /// The legs that owe a Final, a group's member each, and the asker's own while it issues them.
    legs: u16,
    /// The faces those legs are owed by.
    owed: L,
    /// `u64::MAX` for a get that waits with no deadline.
    deadline: u64,
    end: GetEnd,
    /// How the get's caller is told that its deadline ended it: a byte of the room the deadline's
    /// alignment leaves beside the row's other small columns.
    told: crate::reply_sink::DeadlineTold,
    /// Which bound it counts against, where the table holds more than one kind.
    #[cfg(feature = "liveliness-get")]
    kind: GetKind,
    /// The replies it holds back, a chain of the rows of the tables' hold: a column of the gets'
    /// table, so a get let go of names the rows it hands back.
    #[cfg(feature = "storage-profile")]
    held: crate::reply_hold::HeldChain,
    callback: Cb,
}

/// Whether a pending get still takes replies. An ended get takes none, and its row stays until
/// the caller has handed out what it held and its end, and retires it
/// ([`SessionTables::retire_get`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GetEnd {
    /// Its legs still owe Finals, and its deadline has not passed.
    Standing,
    /// Every leg's Final came, or no leg is left to send one.
    Answered,
    /// Its deadline passed first: its callback is owed a timeout after what it held.
    TimedOut,
}

impl<Key: KeyBacking, Cb, L: crate::get_legs::LegColumn> PendingGetRow<Key, Cb, L> {
    /// Whether it is a query's, answered by Responses; a liveliness snapshot's is answered by
    /// tokens.
    pub fn is_query(&self) -> bool {
        self.is_of(GetKind::Query)
    }

    /// Whether it is a get of `kind`: a Response answers a query's row, an alive token a
    /// snapshot's. A build with no liveliness get begins queries alone.
    pub fn is_of(&self, kind: GetKind) -> bool {
        #[cfg(feature = "liveliness-get")]
        {
            self.kind == kind
        }
        #[cfg(not(feature = "liveliness-get"))]
        {
            kind == GetKind::Query
        }
    }

    /// The key a reply must intersect, `None` when any key is taken.
    pub fn gate(&self) -> Option<&str> {
        self.gate.as_ref().map(KeyBacking::as_str)
    }

    /// Whether `reply` is one of this get's to hand its callback: an Err always, a Put or a Del
    /// on a key the gate intersects.
    pub fn admits(&self, reply: &crate::reply_sink::ReplyRef<'_>) -> bool {
        crate::reply_acceptance::admits_reply(self.gate(), reply)
    }

    /// How its replies are consolidated.
    pub fn mode(&self) -> crate::query_mode::ConsolidationMode {
        self.mode
    }

    /// How many legs still owe their Final.
    pub fn legs(&self) -> u16 {
        self.legs
    }

    /// The faces its legs are owed a Final by.
    pub fn owed(&self) -> &L {
        &self.owed
    }

    /// When it ends unanswered, in the driver's clock; `u64::MAX` for never.
    pub fn deadline(&self) -> u64 {
        self.deadline
    }

    /// Whether it still takes replies, or how it ended.
    pub fn end(&self) -> GetEnd {
        self.end
    }

    /// How its caller is told that its deadline ended it.
    pub fn deadline_told(&self) -> crate::reply_sink::DeadlineTold {
        self.told
    }

    /// Its callback.
    pub fn callback(&self) -> &Cb {
        &self.callback
    }

    /// Its callback, the row let go of.
    pub fn into_callback(self) -> Cb {
        self.callback
    }
}

/// The key expression declarations' table.
pub type Keyexprs<P> = SlotMap<
    kind::Keyexpr,
    KeyexprRow<<P as Storage>::Key, <P as Storage>::KeyLen>,
    { caps::MAX_DECLARED_KEYEXPRS },
    P,
>;
/// The callback of a row of the subscribers' one table of a build's tables: a subscriber's or a
/// liveliness subscriber's, the kind its variant.
pub type SubscriberCallback<F> = Listener<
    <F as RowCallbacks>::Subscriber,
    <F as RowCallbacks>::LivelinessSubscriber,
    <<F as RowCallbacks>::LivelinessPresence as Presence>::Uncalled,
    <F as RowCallbacks>::Queryable,
>;
/// A row of the subscribers' one table of a build's tables.
pub type Subscriber<F, P> = SubscriberRow<<P as Storage>::Key, SubscriberCallback<F>>;
/// The subscribers' one table: the subscribers and the liveliness subscribers.
pub type Subscribers<F, P> = SlotMap<kind::Subscriber, Subscriber<F, P>, SUBSCRIBER_ROWS, P>;
/// The write filters' table where the tables keep one.
pub type WriteFiltersKept<F, P> =
    <<F as RowCallbacks>::FilterPresence as Presence>::Table<WriteFilters<P>>;
/// The matching listeners' table where the tables keep write filters.
pub type MatchingListenersKept<F, P> =
    <<F as RowCallbacks>::FilterPresence as Presence>::Table<MatchingListeners<F, P>>;
/// The pending gets' table where the tables keep one.
pub type PendingGetsKept<F, P> =
    <<F as RowCallbacks>::GetPresence as Presence>::Table<PendingGets<F, P>>;
/// The session's own liveliness tokens: the rows of the one table of entities whose callback is a
/// token's ([`Listener::Token`]), read as a table of their own, each named by a handle of its kind,
/// as the liveliness subscribers are ([`LivelinessSubscribers`]). A view of the tables, of their
/// layout, so it reads the one table through the rows the set lends it.
#[repr(transparent)]
pub struct OwnTokens<F: RowCallbacks, P: Storage>(SessionTables<F, P>);

impl<F: RowCallbacks, P: Storage> OwnTokens<F, P> {
    /// The tokens of `tables`.
    fn of(tables: &SessionTables<F, P>) -> &Self {
        // SAFETY: `Self` is `repr(transparent)` over the tables, so the two share one layout.
        unsafe { &*core::ptr::from_ref(tables).cast::<Self>() }
    }

    /// The token `handle` names, while it stands.
    pub fn get(&self, handle: TokenHandle) -> Option<&Subscriber<F, P>> {
        self.0
            .subscriber(handle.tag())
            .filter(|row| row.callback.kind() == ListenerKind::Token)
    }

    /// Every token standing, in the table's order.
    pub fn iter(&self) -> impl Iterator<Item = (TokenHandle, &Subscriber<F, P>)> + '_ {
        self.0
            .subscribers()
            .iter()
            .filter(|(_, row)| row.callback.kind() == ListenerKind::Token)
            .map(|(handle, row)| (handle.tag(), row))
    }

    /// Whether the table still holds the row `handle` names in a slot.
    pub fn holds_slot(&self, handle: TokenHandle) -> bool {
        self.0.subscribers().holds_slot(handle.tag())
    }
}

/// The session's own queryables: the rows of the one table of entities whose callback is a
/// queryable's ([`Listener::Queries`]), read as a table of their own, each named by a handle of its
/// kind, as the tokens are ([`OwnTokens`]). What a query is asked through and a querier's matching
/// reads, a view of the tables, so the queryables keep no table, row type or walk of their own.
#[repr(transparent)]
pub struct OwnQueryables<F: RowCallbacks, P: Storage>(SessionTables<F, P>);

impl<F: RowCallbacks, P: Storage> OwnQueryables<F, P> {
    /// Whether the one table holds queryables' rows at all: where it does not, every walk of them
    /// is left out of the build.
    const KEPT: bool = SessionTables::<F, P>::QUERYABLE_ROWS;

    /// The queryables of `tables`.
    fn of(tables: &SessionTables<F, P>) -> &Self {
        // SAFETY: `Self` is `repr(transparent)` over the tables, so the two share one layout.
        unsafe { &*core::ptr::from_ref(tables).cast::<Self>() }
    }

    /// The queryable `handle` names, while it stands.
    pub fn get(&self, handle: QueryableHandle) -> Option<&Subscriber<F, P>> {
        if !Self::KEPT {
            return None;
        }
        self.0
            .subscriber(handle.tag())
            .filter(|row| row.callback.queries().is_some())
    }

    /// Every queryable standing, in the table's order.
    pub fn iter(&self) -> impl Iterator<Item = (QueryableHandle, &Subscriber<F, P>)> + '_ {
        self.0
            .subscribers()
            .iter()
            .filter(|(_, row)| Self::KEPT && row.callback.queries().is_some())
            .map(|(handle, row)| (handle.tag(), row))
    }

    /// Whether the table still holds the row `handle` names in a slot, live or retired while a
    /// call of it runs ([`SlotsRef::holds_slot`]).
    pub fn holds_slot(&self, handle: QueryableHandle) -> bool {
        self.0.subscribers().holds_slot(handle.tag())
    }
}

/// The session's own queryables lent to be asked ([`SessionTables::queries_mut`]): the one table of
/// entities lent for one operation, apart from the key expressions a peer's query is resolved
/// through.
pub struct OwnQueriesMut<'a, F: RowCallbacks, P: Storage>(SubscribersMut<'a, F, P>);

/// The liveliness subscribers: the rows of the subscribers' one table whose callback is a
/// liveliness subscriber's ([`Listener::Tokens`]), read as a table of their own, each named by a
/// handle of its kind. A view of the tables, of their layout, so a fan of a peer's tokens is handed
/// it where it was handed a table, and no second table, row type or walk of them is kept.
#[repr(transparent)]
pub struct LivelinessSubscribers<F: RowCallbacks, P: Storage>(SessionTables<F, P>);

impl<F: RowCallbacks, P: Storage> LivelinessSubscribers<F, P> {
    /// The liveliness subscribers of `tables`.
    fn of(tables: &SessionTables<F, P>) -> &Self {
        // SAFETY: `Self` is `repr(transparent)` over the tables, so the two share one layout.
        unsafe { &*core::ptr::from_ref(tables).cast::<Self>() }
    }

    /// The liveliness subscriber `handle` names, while it stands.
    pub fn get(
        &self,
        handle: LivelinessSubscriberHandle,
    ) -> Option<LivelinessSubscriberRow<'_, P::Key, F::LivelinessSubscriber>> {
        self.0.subscriber(handle.tag())?.liveliness()
    }

    /// Every liveliness subscriber standing, in the table's order.
    pub fn iter(
        &self,
    ) -> impl Iterator<
        Item = (
            LivelinessSubscriberHandle,
            LivelinessSubscriberRow<'_, P::Key, F::LivelinessSubscriber>,
        ),
    > + '_ {
        liveliness_rows::<F, P>(self.0.subscribers())
    }

    /// Whether the table still holds the row `handle` names in a slot, live or retired while a
    /// call of it runs ([`SlotsRef::holds_slot`]).
    pub fn holds_slot(&self, handle: LivelinessSubscriberHandle) -> bool {
        self.0.subscribers().holds_slot(handle.tag())
    }
}

/// The liveliness subscribers lent to be told ([`SessionTables::liveliness_mut`]): the one table of
/// entities lent for one operation, apart from the key expressions a peer's token is resolved
/// through.
pub struct LivelinessSubscribersMut<'a, F: RowCallbacks, P: Storage>(SubscribersMut<'a, F, P>);

/// A liveliness subscriber of the one table of entities, read: its handle and its row.
type LivelinessFound<'a, F, P> = (
    LivelinessSubscriberHandle,
    LivelinessSubscriberRow<'a, <P as Storage>::Key, <F as RowCallbacks>::LivelinessSubscriber>,
);

/// Every liveliness subscriber of the one table of entities `rows`, in the table's order.
fn liveliness_rows<'a, F: RowCallbacks, P: Storage>(
    rows: SubscribersRef<'a, F, P>,
) -> impl Iterator<Item = LivelinessFound<'a, F, P>> + 'a {
    rows.iter()
        .filter_map(|(handle, row)| Some((handle.tag(), row.liveliness()?)))
}

/// The liveliness subscriber of `rows` whose Interest is `interest_id`.
fn liveliness_row_of<'a, F: RowCallbacks, P: Storage>(
    rows: SubscribersRef<'a, F, P>,
    interest_id: u64,
) -> Option<LivelinessFound<'a, F, P>> {
    liveliness_rows::<F, P>(rows).find(|(_, row)| u64::from(row.id) == interest_id)
}

/// The write filters' table.
pub type WriteFilters<P> =
    SlotMap<kind::WriteFilter, WriteFilterRow<<P as Storage>::Key>, FILTER_ROWS, P>;
/// A matching listener's row of a build's tables.
pub type Matching<F> = MatchingRow<<F as RowCallbacks>::Matching>;
/// The matching listeners' table.
pub type MatchingListeners<F, P> =
    SlotMap<kind::MatchingListener, Matching<F>, { caps::MAX_MATCHING_LISTENERS }, P>;
/// A pending get's row of a build's tables.
pub type PendingGet<F, P> =
    PendingGetRow<<P as Storage>::Key, <F as RowCallbacks>::Reply, <F as RowCallbacks>::GetLegs>;
/// The pending gets' table.
pub type PendingGets<F, P> = SlotMap<kind::PendingGet, PendingGet<F, P>, PENDING_GET_ROWS, P>;

/// The key expression declarations lent for one operation, to read.
pub type KeyexprsRef<'a, P> =
    SlotsRef<'a, kind::Keyexpr, KeyexprRow<<P as Storage>::Key, <P as Storage>::KeyLen>>;
/// The key expression declarations lent for one operation, to change.
pub type KeyexprsMut<'a, P> =
    SlotsMut<'a, kind::Keyexpr, KeyexprRow<<P as Storage>::Key, <P as Storage>::KeyLen>>;
/// The one table of entities lent for one operation, to read.
pub type SubscribersRef<'a, F, P> = SlotsRef<'a, kind::Subscriber, Subscriber<F, P>>;
/// The one table of entities lent for one operation, to change.
pub type SubscribersMut<'a, F, P> = SlotsMut<'a, kind::Subscriber, Subscriber<F, P>>;
/// The write filters lent for one operation, to read.
pub type WriteFiltersRef<'a, P> =
    SlotsRef<'a, kind::WriteFilter, WriteFilterRow<<P as Storage>::Key>>;
/// The write filters lent for one operation, to change.
pub type WriteFiltersMut<'a, P> =
    SlotsMut<'a, kind::WriteFilter, WriteFilterRow<<P as Storage>::Key>>;
/// The matching listeners lent for one operation, to read.
pub type MatchingListenersRef<'a, F> = SlotsRef<'a, kind::MatchingListener, Matching<F>>;
/// The matching listeners lent for one operation, to change.
pub type MatchingListenersMut<'a, F> = SlotsMut<'a, kind::MatchingListener, Matching<F>>;
/// The pending gets lent for one operation, to read.
pub type PendingGetsRef<'a, F, P> = SlotsRef<'a, kind::PendingGet, PendingGet<F, P>>;
/// The pending gets lent for one operation, to change.
pub type PendingGetsMut<'a, F, P> = SlotsMut<'a, kind::PendingGet, PendingGet<F, P>>;

/// The queryables of a session's history caches ([`SessionTables::history_queryables`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HistoryQueryables {
    /// The rows the session's open kept for them (`MAX_HISTORY_QUERYABLES`).
    pub reserved: usize,
    /// How many of those rows the caches take now, at most `reserved`.
    pub share: usize,
    /// The caches' queryables declared, those past the share among them.
    pub declared: usize,
}

/// A share of the rows kept for history caches past those the session's open kept
/// ([`SessionTables::share_history_queryables`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShareRefused {
    /// The rows the open kept, the most a share may be.
    pub reserved: usize,
}

/// How many rows each table holds: the values of the limits the session's open resolved, each
/// under the build's bound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableRows {
    /// `MAX_DECLARED_KEYEXPRS`.
    pub keyexprs: usize,
    /// `MAX_SUBSCRIPTIONS`.
    pub subscribers: usize,
    /// `MAX_QUERYABLES`.
    pub queryables: usize,
    /// `MAX_HISTORY_QUERYABLES`: the queryables' rows kept for history caches beside
    /// [`Self::queryables`].
    pub history_queryables: usize,
    /// `MAX_LOCAL_TOKENS`.
    pub tokens: usize,
    /// `MAX_LIVELINESS_SUBSCRIPTIONS`.
    pub liveliness_subscribers: usize,
    /// `MAX_PUBLISHERS`: the publishers' write filters.
    pub publishers: usize,
    /// `MAX_QUERIERS`: the queriers' write filters.
    pub queriers: usize,
    /// `MAX_MATCHING_LISTENERS`.
    pub matching_listeners: usize,
    /// The matching listeners declared on a key, each with a write filter of its own:
    /// `MAX_MATCHING_LISTENERS` where the engine keeps such listeners, none where it does not.
    pub key_listeners: usize,
    /// `MAX_PENDING_QUERIES`: the queries the gets' table holds at once.
    pub pending_queries: usize,
    /// `MAX_PENDING_LIVELINESS_GETS`: the liveliness snapshots the gets' table holds at once,
    /// none where the build asks for none.
    pub pending_snapshots: usize,
    /// `MAX_PENDING_REPLIES`: the replies the consolidating gets hold back, of all of them.
    pub held_replies: usize,
}

impl TableRows {
    /// The write filters' one table: a publisher's and a querier's each, and a key listener's.
    pub const fn write_filters(&self) -> usize {
        self.publishers
            .saturating_add(self.queriers)
            .saturating_add(self.key_listeners)
    }

    /// The one table of entities: a subscriber's row each and, where the build lays them out, a
    /// liveliness subscriber's each, a token's each and a queryable's each, under
    /// [`SUBSCRIBER_ROWS`].
    pub const fn entity_rows(&self) -> usize {
        let live = if LIVELINESS_ROWS_BUILT {
            self.liveliness_subscribers
        } else {
            0
        };
        let tokens = if TOKEN_ROWS_BUILT { self.tokens } else { 0 };
        let queryables = if QUERYABLE_ROWS_BUILT {
            self.queryable_rows()
        } else {
            0
        };
        self.subscribers
            .saturating_add(live)
            .saturating_add(tokens)
            .saturating_add(queryables)
    }

    /// The queryables' rows of the one table of entities: an application's each and those kept
    /// for history caches.
    pub const fn queryable_rows(&self) -> usize {
        self.queryables.saturating_add(self.history_queryables)
    }

    /// The gets' one table: a query's row each and a snapshot's, under [`PENDING_GET_ROWS`].
    pub const fn pending_gets(&self) -> usize {
        self.pending_queries.saturating_add(self.pending_snapshots)
    }
}

/// The most write filters of each owner the tables hold, in the one table lent for all: a
/// publisher's are held to `MAX_PUBLISHERS`, a querier's to `MAX_QUERIERS` and a key listener's
/// to the key listeners' rows.
// Each bound is kept inverted, as `slot_map`'s limit is, so tables of all zero bytes are bound by
// nothing but each table's own rows until the session's open holds them to its limits.
#[derive(Clone, Copy, Debug)]
struct PlaneBounds {
    inverted_publishers: usize,
    inverted_queriers: usize,
    #[cfg(feature = "key-matching-listener")]
    inverted_listeners: usize,
}

impl PlaneBounds {
    /// No bound but the table's own.
    const UNBOUND: Self = Self {
        inverted_publishers: 0,
        inverted_queriers: 0,
        #[cfg(feature = "key-matching-listener")]
        inverted_listeners: 0,
    };

    /// The bounds `rows` gives.
    fn of(rows: &TableRows) -> Self {
        Self {
            inverted_publishers: !rows.publishers,
            inverted_queriers: !rows.queriers,
            #[cfg(feature = "key-matching-listener")]
            inverted_listeners: !rows.key_listeners,
        }
    }

    /// The bound of a filter of `plane`'s kind declared for `owner`.
    fn of_filter(self, plane: Plane, owner: FilterOwner) -> usize {
        match (owner, plane) {
            #[cfg(feature = "key-matching-listener")]
            (FilterOwner::KeyListener { .. }, _) => !self.inverted_listeners,
            (FilterOwner::Entity, Plane::Subscribers) => !self.inverted_publishers,
            (FilterOwner::Entity, Plane::Queryables { .. }) => !self.inverted_queriers,
        }
    }
}

/// The most gets of each kind the tables hold, in the one table of them: a query's are held to
/// `MAX_PENDING_QUERIES`, a snapshot's to `MAX_PENDING_LIVELINESS_GETS`. A build that asks for no
/// snapshot keeps queries alone, which the table's own rows bound.
// Kept inverted, as the planes' bounds are, so tables of all zero bytes are bound by nothing but
// the table's own rows until the session's open holds them to its limits.
#[cfg(feature = "liveliness-get")]
#[derive(Clone, Copy, Debug)]
struct GetBounds {
    inverted_queries: usize,
    inverted_snapshots: usize,
}

#[cfg(feature = "liveliness-get")]
impl GetBounds {
    /// No bound but the table's own.
    const UNBOUND: Self = Self {
        inverted_queries: 0,
        inverted_snapshots: 0,
    };

    /// The bounds `rows` gives.
    fn of(rows: &TableRows) -> Self {
        Self {
            inverted_queries: !rows.pending_queries,
            inverted_snapshots: !rows.pending_snapshots,
        }
    }

    /// The bound of a get of `kind`.
    fn of_kind(self, kind: GetKind) -> usize {
        match kind {
            GetKind::Query => !self.inverted_queries,
            GetKind::Snapshot => !self.inverted_snapshots,
        }
    }
}

/// The most rows of each kind the one table of entities holds: a subscriber's are held to
/// `MAX_SUBSCRIPTIONS`, a liveliness subscriber's to `MAX_LIVELINESS_SUBSCRIPTIONS`, a token's to
/// `MAX_LOCAL_TOKENS` and an application's queryable to `MAX_QUERYABLES`, with the rows kept for
/// history caches (`MAX_HISTORY_QUERYABLES`) and the share of them the caches take now.
// Kept inverted, as the gets' bounds are, so tables of all zero bytes are bound by nothing but the
// table's own rows and, on a policy that enforces it, each kind's build bound, until the session's
// open holds them to its limits.
#[derive(Clone, Copy, Debug)]
struct SubscriberBounds {
    inverted_samples: usize,
    inverted_tokens: usize,
    inverted_own: usize,
    inverted_queries: usize,
    inverted_history: usize,
    inverted_share: usize,
}

impl SubscriberBounds {
    /// No bound but the table's own.
    const UNBOUND: Self = Self {
        inverted_samples: 0,
        inverted_tokens: 0,
        inverted_own: 0,
        inverted_queries: 0,
        inverted_history: 0,
        inverted_share: 0,
    };

    /// The bounds `rows` gives.
    fn of(rows: &TableRows) -> Self {
        Self {
            inverted_samples: !rows.subscribers,
            inverted_tokens: !rows.liveliness_subscribers,
            inverted_own: !rows.tokens,
            inverted_queries: !rows.queryables,
            inverted_history: !rows.history_queryables,
            // The caches take every row the open kept for them until the session states less.
            inverted_share: !rows.history_queryables,
        }
    }

    /// The rows the open kept for history caches, and the share of them the caches take now.
    const fn history(self) -> (usize, usize) {
        (!self.inverted_history, !self.inverted_share)
    }

    /// The bound of the rows of `kind`, and that kind's build bound.
    fn of_kind(self, kind: ListenerKind) -> (usize, usize) {
        match kind {
            ListenerKind::Samples => (!self.inverted_samples, caps::MAX_SUBSCRIPTIONS),
            ListenerKind::Tokens => (!self.inverted_tokens, caps::MAX_LIVELINESS_SUBSCRIPTIONS),
            ListenerKind::Token => (!self.inverted_own, caps::MAX_LOCAL_TOKENS),
            ListenerKind::Queries => (!self.inverted_queries, caps::MAX_QUERYABLES),
        }
    }
}

/// The entity ids a session's tables handed out, counted, so tables of all zero bytes have handed
/// out none and hand out 1 first, and every id is spent once `EntityId::MAX` of them were.
#[derive(Clone, Copy, Debug, Default)]
struct EntityIds {
    given: EntityId,
}

impl EntityIds {
    /// The id the next declaration takes, `None` once every one has been handed out.
    const fn next(self) -> Option<EntityId> {
        self.given.checked_add(1)
    }

    /// The next id, now handed out.
    fn take(&mut self) -> Option<EntityId> {
        let id = self.next()?;
        self.given = id;
        Some(id)
    }

    /// Give back `id`, the last handed out, as one never handed out: what a declaration refused
    /// after it was numbered does, so its refusal spends no id.
    fn give_back(&mut self, id: EntityId) {
        debug_assert_eq!(id, self.given, "the last id handed out is given back");
        self.given = id.saturating_sub(1);
    }

    /// Ids handed out from `next` on, or none with `None`. No session hands out 0, so ids from 0
    /// are ids from 1.
    const fn from_next(next: Option<EntityId>) -> Self {
        Self {
            given: match next {
                Some(next) => next.saturating_sub(1),
                None => EntityId::MAX,
            },
        }
    }
}

/// A declaration made: its row, and the id the wire names it by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Declared<K> {
    /// Its row.
    pub handle: Handle<K>,
    /// Its entity id.
    pub id: EntityId,
    /// Its key as the row keeps it, read where the row was put.
    pub key: RowKey,
}

impl<K> Declared<K> {
    /// The same declaration, its row named as a row of the kind `J`: a row of the one table of
    /// entities named by the handle of its own kind.
    fn retag<J>(self) -> Declared<J> {
        Declared {
            handle: self.handle.tag(),
            id: self.id,
            key: self.key,
        }
    }
}

impl<K: DeclaredKind> Declared<K> {
    /// The same declaration, its row named by its table ([`DeclaredRow`]).
    fn entity(self) -> DeclaredEntity {
        DeclaredEntity {
            row: DeclaredRow::of(self.handle),
            id: self.id,
            key: self.key,
        }
    }
}

/// An entity of any kind declared ([`SessionTables::declare_entity`]): its row, named by its
/// table, and the id the wire names it by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeclaredEntity {
    /// Its row.
    pub row: DeclaredRow,
    /// Its entity id.
    pub id: EntityId,
    /// Its key as the row keeps it, read where the row was put.
    pub key: RowKey,
}

/// An entity's key as its row keeps it: where its text lies, and the declaration the row holds
/// that the key is lent with, the one of the entity's own key or else the one the key is named by.
/// Read off the row where it is put (`Declared::key`), so a declaration lends its key with no
/// second look at the row. The text stays where it is while the row stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowKey {
    start: *const u8,
    len: usize,
    /// The declaration the key is lent with, `None` for none.
    pub held: Option<KeyexprHandle>,
}

impl RowKey {
    /// `text`, as a row keeps it, lent with `held`.
    pub fn of(text: &str, held: Option<KeyexprHandle>) -> Self {
        Self {
            start: text.as_ptr(),
            len: text.len(),
            held,
        }
    }

    /// The key's text.
    ///
    /// # Safety
    /// The row this was read off stands, so its text is where it was read.
    pub unsafe fn text<'a>(&self) -> &'a str {
        // SAFETY: the caller's: the row stands, and keeps at `start` the `len` bytes of the
        // `str` this was made of.
        unsafe { core::str::from_utf8_unchecked(core::slice::from_raw_parts(self.start, self.len)) }
    }
}

/// A key expression declared, or found declared already and held once more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyexprDeclared {
    /// Its row.
    pub handle: KeyexprHandle,
    /// The id the wire names it by.
    pub id: ExprId,
    /// Whether it is new, and so to be declared on every link.
    pub new: bool,
    /// The address of the row's count of holders, read where the hold was taken, so a holder
    /// names its row with no second look at the table ([`Self::count`]).
    count: usize,
}

impl KeyexprDeclared {
    /// The count of holders of the row the hold was taken in, where it lies.
    ///
    /// # Safety
    /// The row stands (a hold of it is not given back) and the tables keep their rows in place
    /// (a region, a lent span, or the growable policy's chunks), so the count is where it was read.
    pub unsafe fn count<'a>(&self) -> &'a KeyexprCount {
        // SAFETY: the caller's: the address is of the count of a row that still stands where it
        // was when the hold was taken.
        unsafe { &*(self.count as *const KeyexprCount) }
    }
}

/// A declaration refused: why, the callback it was handed, for the caller to drop, and the holds
/// it took and could not give back where they lie, for the caller to let go of through the
/// session.
pub struct Refused<C> {
    /// Why.
    pub why: RegisterError,
    /// The callback the declaration was handed.
    pub callback: C,
    /// Each hold the refused declaration took of a declaration its key names that was that
    /// declaration's last as it was given back: every other holder let go of it meanwhile, which a
    /// holder outside the session's lock may, and only the table lets go of a declaration's last
    /// hold. The caller lets it go as a holder's last hold goes, through the session, which
    /// retracts the declaration ([`SessionTables::undeclare_keyexpr`] and the retraction on the
    /// wire), so a refusal leaves no declaration held by no one. None otherwise.
    pub kept: HeldKeyexprs,
}

impl<C> Refused<C> {
    /// A refusal for `why` that hands back `callback` and kept no hold.
    pub const fn new(why: RegisterError, callback: C) -> Self {
        Self {
            why,
            callback,
            kept: (None, None),
        }
    }

    /// The same refusal, with what the caller drops made into `U` by `into`.
    fn taking<U>(self, into: impl FnOnce(C) -> U) -> Refused<U> {
        Refused {
            why: self.why,
            callback: into(self.callback),
            kept: self.kept,
        }
    }
}

impl<C> fmt::Debug for Refused<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Refused").field("why", &self.why).finish()
    }
}

/// An entity undeclared. `R` is the facts its retraction is told by, for a kind whose
/// undeclaration reads them off the row it removes ([`Retracting`]); nothing for the others.
pub struct Undeclared<T, R = ()> {
    /// The id its retraction names.
    pub id: EntityId,
    /// What the caller drops where it holds no lock: the callback of a kind that has one, the row
    /// let go of around it, or the row of a kind that has none; `None` while a call of its
    /// callback runs, whose last unpin hands the row back.
    pub taken: Option<T>,
    /// The key expression declaration the entity's key was named by, when the entity held it
    /// last, retracted with it: its id goes on the wire after the entity's retraction.
    pub keyexpr: Option<ExprId>,
    /// The declaration of its own key ([`KeyForm::own`]), when that was another and the entity
    /// held it last: retracted as [`Self::keyexpr`] is, after it.
    pub named: Option<ExprId>,
    /// The facts its retraction is told by, read off its row while the declarations the row held
    /// still stood.
    pub retraction: R,
}

/// An entity undeclared whose retraction is read off the row it removes ([`Retracting`]), with
/// the key `K` the retraction holds past the row: handed for every kind, whether its retraction
/// names its key or its id alone; `None` only where the place its slot names held no row.
pub type RetractedUndeclared<T, K> = Undeclared<T, Option<Retracting<K>>>;

impl<T, R> Undeclared<T, R> {
    /// The same undeclaration, with what the caller drops made into `U` by `into`.
    fn taking<U>(self, into: impl FnOnce(T) -> U) -> Undeclared<U, R> {
        Undeclared {
            id: self.id,
            taken: self.taken.map(into),
            keyexpr: self.keyexpr,
            named: self.named,
            retraction: self.retraction,
        }
    }
}

/// What the caller drops, where it holds no lock, of a row of any table of entities undeclared
/// through [`SessionTables::undeclare_row`]: the callback of a kind that has one; a token has
/// none. The kind is the variant, so one undeclaration serves every kind.
pub enum TakenRow<F: RowCallbacks> {
    /// A subscriber's callback.
    Subscriber(F::Subscriber),
    /// A queryable's callback.
    Queryable(F::Queryable),
    /// A liveliness token, which calls nothing.
    Token,
    /// A liveliness subscriber's callback.
    LivelinessSubscriber(F::LivelinessSubscriber),
    /// A write filter, which calls nothing: only its refused declaration hands it back, a filter
    /// standing being undeclared by [`SessionTables::unwatch`].
    WriteFilter,
}

impl<F: RowCallbacks> TakenRow<F> {
    /// What the caller drops of a row of the subscribers' one table, of the kind its callback is.
    /// Out of line: every undeclaration and every end of the session hands a callback through it,
    /// and each carried the move of every kind's callback.
    #[inline(never)]
    fn of_listener(callback: SubscriberCallback<F>) -> Self {
        match callback {
            Listener::Samples(callback) => Self::Subscriber(callback),
            Listener::Tokens(callback) => Self::LivelinessSubscriber(callback),
            Listener::Token(_) => Self::Token,
            Listener::Queries(callback) => Self::Queryable(callback),
        }
    }
}

/// An entity the tables are asked to declare ([`SessionTables::declare_entity`]): its kind the
/// variant, and what its row keeps beside its key the variant's fields, so a declaration of any
/// kind is one call.
pub enum EntityAsk<'a, F: RowCallbacks> {
    /// A subscriber taking what `origin` admits.
    Subscriber {
        /// The origin of the traffic it takes.
        origin: Locality,
        /// Its callback.
        callback: F::Subscriber,
    },
    /// A queryable answering what `origin` admits, `complete` or not, a history cache's with
    /// `history`.
    Queryable {
        /// The origin of the queries it answers.
        origin: Locality,
        /// Whether it answers the whole of its key.
        complete: bool,
        /// Whether it answers for a history cache, which takes a row the open kept for caches
        /// while the session's share of them has one ([`SessionTables::share_history_queryables`]).
        history: bool,
        /// Its callback.
        callback: F::Queryable,
    },
    /// A liveliness token, which calls nothing.
    Token,
    /// A liveliness subscriber, asking for the tokens alive now with `history`.
    LivelinessSubscriber {
        /// Whether it is handed the tokens alive when it is declared.
        history: bool,
        /// Its callback.
        callback: F::LivelinessSubscriber,
    },
    /// The write filter of a publisher or a querier, counting what `plane` does, the session's
    /// own entities too with `count_local`, holding an Interest named as `ask` says, or none for
    /// one that asks the peers nothing ([`SessionTables::declare_write_filter_as`]). Its row is in
    /// the Interests' table and holds the declaration its key is named by, the form's `prefix`;
    /// it is retracted as its Interest's end, so the form's `own` and `retraction` name nothing
    /// of it. It calls nothing.
    WriteFilter {
        /// What it counts.
        plane: Plane,
        /// Whether the session's own entities count.
        count_local: bool,
        /// How its Interest is named, `None` for none.
        ask: Option<InterestName<'a>>,
        /// The schema of the encoding its entity is declared with, kept in its row as given;
        /// `None` for none.
        schema: Option<&'a [u8]>,
    },
}

/// What a peer is told of a declared entity, read off its row ([`SessionTables::declaration_of`]):
/// its id, its key as the row keeps it, the origin of the traffic it takes, and what it is
/// declared as. One value for every kind that is declared to a peer, so the one body that tells
/// it reads the kind as data.
pub struct EntityDeclaration<'a, Key> {
    /// The entity's id.
    pub id: EntityId,
    /// Its key, as its row keeps it.
    pub key: &'a EntityKey<Key>,
    /// The origin of the traffic it takes: a token takes none of its own, so any.
    pub origin: Locality,
    /// What it is declared as.
    pub what: crate::declare_form::GroupDeclaration,
}

/// The facts of an entity its retraction is told by, read off its row as the row went and handed
/// by value, so the retraction is told once the row and the declarations it held went: its kind,
/// the origin of what it took, its key, the form that key was named by on the wire, and
/// what its retraction names beside its id ([`RetractionKey`]), none for an entity retracted by its
/// id alone. The key is the row's own, moved out of the row the undeclaration took; a row a call
/// of which runs stays in its slot until that call ends, and this holds its key once more. It is
/// one of the session's keys, let go of where the tables are held.
#[derive(Debug)]
pub struct Retracting<Key> {
    kind: ListenerKind,
    origin: Locality,
    wire: RetractionKey,
    names: Option<RetractionKey>,
    key: Key,
}

impl<Key: KeyBacking> Retracting<Key> {
    /// The entity's kind.
    pub fn kind(&self) -> ListenerKind {
        self.kind
    }

    /// The origin of the traffic it took, or answered.
    pub fn origin(&self) -> Locality {
        self.origin
    }

    /// Its key, whole, whatever its retraction names.
    pub fn key(&self) -> &str {
        text(&self.key)
    }

    /// The declaration its key was named by on the wire as its row went, `0` for a key sent
    /// whole.
    pub fn alias(&self) -> ExprId {
        self.wire.mapping_id
    }

    /// The form its key was named by on the wire as its row went: the declaration's id and the
    /// rest of the key past it, or `0` and the whole key. A group dialect that names every
    /// retraction by its key reads it, an entity retracted by its id alone included.
    pub fn wire_form(&self) -> WireForm<'_> {
        let (mapping, suffix) = self.wire.names(text(&self.key));
        WireForm { mapping, suffix }
    }

    /// What its retraction names beside its id, `None` for an entity retracted by its id alone (a
    /// liveliness subscriber's retraction is its Interest's Final).
    pub fn retraction_key(&self) -> Option<RetractionKey> {
        self.names
    }

    /// The declaration's id and the rest of the key past it, or `0` and the whole key
    /// ([`RetractionKey::names`]); `None` for an entity retracted by its id alone.
    pub fn names(&self) -> Option<(ExprId, &str)> {
        Some(self.names?.names(text(&self.key)))
    }
}

/// A write filter or a matching listener declared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Watching<K> {
    /// Its row.
    pub handle: Handle<K>,
    /// The Interest it opened, to send; `None` for a write filter that asks the peers nothing.
    pub interest: Option<OpenedInterest>,
}

/// An Interest a declaration opened, to send: the row of the write filter that holds it, which the
/// sender reads it from, and its id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenedInterest {
    /// The row of the write filter that holds it.
    pub handle: WriteFilterHandle,
    /// The id it carries.
    pub id: EntityId,
}

/// A write filter undeclared ([`SessionTables::undeclare_write_filter`]). Its row is dropped where
/// it lay: it owns no program callback, and its key is one of the key arena's, which is let go of
/// under the lock the tables are held by, so nothing of it is handed to the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilterUnwatched {
    /// The id of the Interest it held last, whose Final goes on the wire.
    pub interest_final: Option<EntityId>,
    /// The id it spent, which the session's groups were asked by: its Interest's where it held
    /// one; `None` for a filter nothing named on the wire.
    pub spent: Option<EntityId>,
    /// The declaration the row held that the entity's key is named by ([`WriteFilterRow::own`]),
    /// `None` for none: the row's hold of it is the caller's from here on, given back as any
    /// holder's is ([`SessionTables::undeclare_keyexpr`]), so a key's last hold is let go of, and
    /// its retraction sent, by one body whoever held it.
    pub held: Option<KeyexprHandle>,
}

/// A matching listener undeclared.
pub struct Unwatched<R> {
    /// The row, for the caller to drop where it holds no lock; `None` while a call of its
    /// callback runs, whose last unpin hands it back.
    pub row: Option<R>,
    /// The matching listener that went; `None` where a write filter went, none being left on it.
    pub listener: Option<MatchingListenerHandle>,
    /// The id of the Interest it held last, whose Final goes on the wire.
    pub interest_final: Option<EntityId>,
    /// The id the filter that went spent, which the session's groups were asked by
    /// ([`FilterUnwatched::spent`]); `None` where no filter went or it spent none.
    pub spent: Option<EntityId>,
    /// The declaration the row held that the entity's key is named by ([`WriteFilterRow::own`]),
    /// `None` for none: the row's hold of it is the caller's from here on, given back as any
    /// holder's is ([`SessionTables::undeclare_keyexpr`]), so a key's last hold is let go of, and
    /// its retraction sent, by one body whoever held it.
    pub held: Option<KeyexprHandle>,
}

/// A row whose going may end a write filter's Interest ([`SessionTables::unwatch`]): the filter
/// itself, or a matching listener, which takes with it the filter it owns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchedRow {
    /// A write filter, with the listeners declared on it.
    Filter(WriteFilterHandle),
    /// A matching listener.
    Listener(MatchingListenerHandle),
}

/// What ending one leg of a get left of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegEnded {
    /// Other legs still owe their Final: how many.
    Owed(u16),
    /// That was the last leg: the get ended answered ([`GetEnd::Answered`]).
    Over,
}

/// What the tables made of a reply handed to a pending get (`SessionTables::admit_reply`).
#[derive(Debug)]
pub enum ReplyAdmitted<C> {
    /// Let through to the get's callback: the call begun on its row, made once the tables are
    /// let go, or `None` where the row begins none.
    Passed(Option<C>),
    /// Held back by the get's consolidation, for its end.
    Held,
    /// Not handed on: no standing get of the handle, a key its gate does not take, or a reply
    /// older than what its key holds.
    Dropped,
}

/// The request id the get `handle` names carries on every leg: the handle's word, never zero. A
/// row held again is taken at another generation, so the id of the get it held before names no
/// get; an id is held again only once its row's generation wraps.
pub fn request_of(handle: PendingGetHandle) -> RequestId {
    handle.to_bits().get()
}

/// The get whose legs carry `request`, read off the id with no look at the tables: [`request_of`]
/// read back, `None` for an id no handle makes. Whether that get stands, and is a query's, is its
/// row's to say (`SessionTables::admit_reply`, [`SessionTables::pending_get`]).
pub fn get_of_request(request: RequestId) -> Option<PendingGetHandle> {
    PendingGetHandle::from_bits(core::num::NonZeroU32::new(request)?)
}

/// The low bits of a liveliness snapshot's Interest id that carry its get's slot, counted from one
/// as a handle counts it: as many as the gets' table's bound needs ([`PENDING_GET_ROWS`]).
pub const SNAPSHOT_SLOT_BITS: u32 = usize::BITS - PENDING_GET_ROWS.leading_zeros();

/// The bits above [`SNAPSHOT_SLOT_BITS`] that carry the low bits of the get's generation: the
/// whole of a handle's sixteen where they fit below the snapshots' bit, as many as do where not.
pub const SNAPSHOT_GENERATION_BITS: u32 = {
    let room = InterestId::BITS - 1 - SNAPSHOT_SLOT_BITS;
    if room < u16::BITS {
        room
    } else {
        u16::BITS
    }
};

const SNAPSHOT_SLOT_MASK: InterestId = (1 << SNAPSHOT_SLOT_BITS) - 1;
const SNAPSHOT_GENERATION_MASK: InterestId = (1 << SNAPSHOT_GENERATION_BITS) - 1;

// A slot the table holds, and at least one generation bit, fit below the snapshots' bit.
const _: () = assert!(SNAPSHOT_SLOT_BITS <= u16::BITS && SNAPSHOT_GENERATION_BITS > 0);

/// The generation bits of `handle` a snapshot's id carries.
fn snapshot_generation_bits(handle: PendingGetHandle) -> InterestId {
    (handle.to_bits().get() >> u16::BITS) & SNAPSHOT_GENERATION_MASK
}

/// The Interest id the liveliness snapshot of the get `handle` names is asked under: the
/// snapshots' bit, the generation's low bits, the slot. One id for each slot and generation, so
/// no two pending gets share one; [`SessionTables::snapshot_get`] reads it back.
pub fn snapshot_interest_of(handle: PendingGetHandle) -> InterestId {
    let slot = handle.to_bits().get() & InterestId::from(u16::MAX);
    crate::wire_id::snapshot_interest_id(
        (snapshot_generation_bits(handle) << SNAPSHOT_SLOT_BITS) | (slot & SNAPSHOT_SLOT_MASK),
    )
}

/// Why an Interest id names no pending snapshot ([`SessionTables::snapshot_get`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotPending {
    /// An id of the snapshots' range whose get is no longer pending: a late answer, dropped.
    Stale,
    /// An id below that range, which names no snapshot.
    NotOurs,
}

/// What a get is begun with ([`SessionTables::begin_get`]): each field a column of the row it
/// begins, read off the get by its caller. The callback is handed apart, since a refused get hands
/// it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingGetAsk<'k> {
    /// What the get is, which bounds how many of it the table holds.
    pub kind: GetKind,
    /// The replies the get accepts.
    pub accept: crate::reply_acceptance::ReplyAcceptance<'k>,
    /// How its replies are consolidated over every leg.
    pub mode: crate::query_mode::ConsolidationMode,
    /// The legs that each owe it a Final.
    pub legs: u16,
    /// When it ends unanswered, `u64::MAX` for never.
    pub deadline: u64,
    /// How its caller is told of that end.
    pub told: crate::reply_sink::DeadlineTold,
}

/// A get begun: its row and the request id its query carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetBegun {
    /// Its row.
    pub handle: PendingGetHandle,
    /// The request id.
    pub request: RequestId,
}

/// The session's one table set. See the module.
pub struct SessionTables<F: RowCallbacks, P: Storage = Profile> {
    keys: P::Keys,
    /// The entity ids handed out.
    next_entity: EntityIds,
    /// The next key expression id to try: 0 is tried as 1, so tables of all zero bytes mint 1
    /// first.
    next_expr: ExprId,
    /// Moves after every subscriber declared or undeclared, and when the key gate is replaced
    /// ([`crate::pubsub::LocalSubscribers::epoch`]).
    subscriber_epoch: u64,
    /// Moves after every row of the one table of entities or of the write filters declared or
    /// undeclared ([`Self::declared_epoch`]).
    declared_epoch: u64,
    /// Which subscribers the keys delivered lately reached, valid at one `subscriber_epoch`: the
    /// subscriber table's receive match cache, over these rows' places.
    memo: MatchMemo<P>,
    /// What decides which keys a peer's message may be on, asked before any subscriber is looked
    /// up ([`Self::set_key_gate`]).
    key_gate: KeyGate<'static>,
    /// Whether a peer's subscriber Interest is answered without a row of it kept (the session's
    /// `interest-future` policy off, [`Self::keep_interests`]): `false`, keeping them, for tables
    /// told nothing, as their zero bytes are.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    drops_interests: bool,
    keyexprs: Keyexprs<P>,
    /// The one table of entities: the subscribers, the liveliness subscribers, the tokens and the
    /// queryables, one table of rows of any of those kinds.
    subscribers: Subscribers<F, P>,
    /// What holds each kind of row of the table of entities to its own bound.
    subscriber_bounds: SubscriberBounds,
    write_filters: WriteFiltersKept<F, P>,
    /// What holds a plane's write filters to its own bound in the table the two planes share.
    plane_bounds: PlaneBounds,
    matching: MatchingListenersKept<F, P>,
    pending_gets: PendingGetsKept<F, P>,
    /// What holds each kind of get to its own bound in the table they share.
    #[cfg(feature = "liveliness-get")]
    get_bounds: GetBounds,
    /// At or before the earliest deadline of a standing get, past by one so that zero is none and
    /// the tables' zero bytes hold no deadline: lowered as gets begin, left where it is as they stop
    /// standing, and worked out again by the walk that finds it passed with no get expired
    /// ([`Self::next_expired_get`]), so a driver's wait reads it with no walk
    /// ([`Self::next_get_deadline`]).
    get_due: u64,
    /// How many gets their answer or their deadline ended and that are not retired yet: what a
    /// delivery that hands out their ends reads with no walk ([`Self::owes_ended_get`]).
    ended_gets: u16,
    /// How many snapshot answers named a get no longer pending ([`Self::snapshot_get`]).
    stale_answers: u16,
    /// What the consolidating gets hold back (`admit_reply`).
    #[cfg(feature = "storage-profile")]
    held: crate::reply_hold::HeldReplies<P>,
    /// The one handle to the rows of every table, on a policy whose set lends its tables their
    /// rows ([`Storage::ROWS_LENT_BY_SET`]), which the walk of the tables' description writes: of
    /// the provenance of the block they lie in, so a row read in place by a call made after the
    /// tables are let go is reached through no reference to them. Nothing elsewhere.
    rows: P::Lend<SessionRows<F, P>>,
}

/// The session's own tokens are the rows of its tokens' table, where the tables keep one: what a
/// peer's liveliness Interest is answered from, with no second table of them.
#[cfg(feature = "liveliness-token")]
impl<F: RowCallbacks, P: Storage> crate::declare::local_token::HeldTokens for SessionTables<F, P> {
    // A token is told to a face its links admit.
    fn each_token(&self, to: FaceLink, each: &mut dyn FnMut(u64, &str)) {
        for (_, row) in self.tokens().iter() {
            if row.links.admits(to) {
                each(u64::from(row.id), text(&row.key.key));
            }
        }
    }
}

/// The text of a key a row keeps.
fn text<Key: KeyBacking>(key: &Key) -> &str {
    key.as_str()
}

/// Whether an entity that hears `origin` hears what came from the session itself (`local`) or
/// from a peer.
fn admits(origin: Locality, local: bool) -> bool {
    if local {
        origin.allows_local()
    } else {
        origin.allows_remote()
    }
}

/// Whether a queryable on `queryable`, `complete` or not, answers a query on `key`: by
/// intersection, or, where only complete ones count, complete and including the key.
fn answers(queryable: &str, complete: bool, key: &str, complete_required: bool) -> bool {
    if complete_required {
        complete && includes(queryable, key)
    } else {
        keyexpr_intersects(queryable, key)
    }
}

#[cfg(feature = "keyexpr-includes")]
fn includes(superset: &str, subset: &str) -> bool {
    crate::keyexpr_match::keyexpr_includes(superset, subset)
}

/// Without the inclusion matcher a key includes only itself: never an inclusion that is not one.
#[cfg(not(feature = "keyexpr-includes"))]
fn includes(superset: &str, subset: &str) -> bool {
    superset == subset
}

/// A key a table refused to keep, as the declaration's refusal.
/// What a write filter is put as ([`SessionTables::put_filter`]): what it counts, the key it is
/// on, whether the session's own entities count, and the schema of its entity's encoding.
struct FilterAsk<'a> {
    plane: Plane,
    key: &'a str,
    count_local: bool,
    schema: Option<&'a [u8]>,
}

fn unkept(why: KeyUnkept) -> RegisterError {
    match why {
        KeyUnkept::TooLong => RegisterError::KeyexprTooLong,
        KeyUnkept::NoRoom => RegisterError::TableFull,
    }
}

/// What the row of a declaration says of its key: what the one insert of every kind reads off the
/// row it wrote ([`EntityPlace::put`]), a write filter's as an entity's.
trait KeyedRow {
    /// The key as the row keeps it, lent with its declaration ([`EntityKey::lent`]).
    fn row_key(&self) -> RowKey;
}

/// What a declared entity's row says of its declaration.
trait Entity: KeyedRow {
    fn entity_id(&self) -> EntityId;
    /// Retire what the row calls ([`RowCallback::retire`]): `true` when no call of it runs.
    fn retire(&self) -> bool;
    /// Whether the row, retired, has no call left running ([`RowCallback::drained`]).
    fn drained(&self) -> bool;
}

/// A write filter's key is lent with the one declaration its row holds, the one it is named by.
impl<Key: KeyBacking> KeyedRow for WriteFilterRow<Key> {
    fn row_key(&self) -> RowKey {
        RowKey::of(self.key.as_str(), self.own)
    }
}

impl<Key: KeyBacking, Cb: RowCallback> Entity for SubscriberRow<Key, Cb> {
    fn entity_id(&self) -> EntityId {
        self.id
    }
    fn retire(&self) -> bool {
        self.callback.retire()
    }
    fn drained(&self) -> bool {
        self.callback.drained()
    }
}

impl<Key: KeyBacking, Cb: RowCallback> KeyedRow for SubscriberRow<Key, Cb> {
    fn row_key(&self) -> RowKey {
        self.key.lent()
    }
}

/// A row whose undeclaration reads its retraction off it ([`Retracting`]): what it was keyed by,
/// and what the caller drops and the key the retraction holds once the row leaves the tables.
trait RetractedEntity: Entity {
    /// The key's backing.
    type Key: KeyBacking;
    /// What the caller drops where it holds no lock.
    type Callback;
    /// The key as the row keeps it.
    fn entity_key(&self) -> &EntityKey<Self::Key>;
    /// Its kind.
    fn entity_kind(&self) -> ListenerKind;
    /// The origin of the traffic it took, or answered.
    fn entity_origin(&self) -> Locality;
    /// Its callback and its key, the row let go of: the key for the retraction to name once the
    /// row went from the tables.
    fn into_parts(self) -> (Self::Callback, Self::Key);
    /// Whether its retraction names its key: a liveliness subscriber's is its Interest's Final,
    /// which names none.
    fn retracted_by_key(&self) -> bool;
}

impl<Key: KeyBacking, S, L, T, Q> RetractedEntity for SubscriberRow<Key, Listener<S, L, T, Q>>
where
    Listener<S, L, T, Q>: RowCallback,
{
    type Key = Key;
    type Callback = Listener<S, L, T, Q>;
    fn entity_key(&self) -> &EntityKey<Key> {
        &self.key
    }
    fn entity_kind(&self) -> ListenerKind {
        self.callback.kind()
    }
    fn entity_origin(&self) -> Locality {
        self.origin
    }
    fn into_parts(self) -> (Listener<S, L, T, Q>, Key) {
        (self.callback, self.key.key)
    }
    fn retracted_by_key(&self) -> bool {
        self.callback.tokens().is_none()
    }
}

/// The declarations a row holds, each once: the one its key is named by, and the one of the
/// entity's own key when that is another ([`EntityKey::holds`]).
pub type HeldKeyexprs = (Option<KeyexprHandle>, Option<KeyexprHandle>);

/// Take one hold of the declaration `handle` names off it: its id when that was the last, and the
/// declaration is gone.
// Out of line: each undeclaration inlined the release of its prefix's hold.
#[inline(never)]
fn release_keyexpr<P: Storage>(
    keyexprs: KeyexprsMut<'_, P>,
    handle: KeyexprHandle,
) -> Option<ExprId> {
    let entry = keyexprs.into_entry(handle)?;
    let row = entry.get()?;
    if !row.head.count.release() {
        return None;
    }
    let id = row.id();
    let _ = entry.discard();
    Some(id)
}

/// A declaration found with its row: the handle the table knows it by and the row it reads.
type FoundKeyexpr<'a, P> = Option<(
    KeyexprHandle,
    &'a KeyexprRow<<P as Storage>::Key, <P as Storage>::KeyLen>,
)>;

/// The declaration the wire names by `id` and its row: the one search of the declarations by id,
/// which every lookup that knows only the id reads.
#[inline(never)]
fn keyexpr_row_by_id<P: Storage>(keyexprs: KeyexprsRef<'_, P>, id: ExprId) -> FoundKeyexpr<'_, P> {
    keyexprs.iter().find(|(_, row)| row.id() == id)
}

/// What the undeclaration of an entity reads off its row before the row goes, apart from the
/// row's type: its id, the declarations it holds, whether it leaves its slot now, and the facts
/// its retraction is told by ([`Retracting`]), with the row's key held once more for a row a call
/// keeps in its slot.
struct RowRead<Key> {
    id: EntityId,
    holds: HeldKeyexprs,
    /// No call of the row runs, retired now: it leaves its slot at once.
    idle: bool,
    kind: ListenerKind,
    origin: Locality,
    wire: RetractionKey,
    names: Option<RetractionKey>,
    kept: Option<Key>,
}

/// Read off `row` what its undeclaration needs once the row went ([`RowRead`]), retiring what it
/// calls ([`Entity::retire`]). The retraction is read here, before the row's holds are let go of:
/// a declaration the row held last still names the key now.
fn read_row<P: Storage, R: RetractedEntity<Key = P::Key>>(
    keyexprs: KeyexprsRef<'_, P>,
    row: &R,
) -> RowRead<P::Key> {
    let idle = row.retire();
    let key = row.entity_key();
    let (wire, names) = retraction_names::<P>(keyexprs, key);
    RowRead {
        id: row.entity_id(),
        holds: key.holds(),
        idle,
        kind: row.entity_kind(),
        origin: row.entity_origin(),
        wire,
        names: names.filter(|_| row.retracted_by_key()),
        kept: (!idle).then(|| key.key.clone()),
    }
}

/// What [`undeclare_slot`] did to a row's slot and to the declarations the row held.
struct SlotUndeclared {
    /// The place of the row, whose slot is free again, for the caller to take the row out of
    /// once; `None` while a call of the row runs, which keeps it in its slot, retired.
    freed: Option<core::ptr::NonNull<u8>>,
    /// The id of the declaration the key was named by, when the row held it last.
    keyexpr: Option<ExprId>,
    /// The id of the declaration of the entity's own key, when the row held it last.
    named: Option<ExprId>,
}

/// Remove the entity row `handle` names from the table whose slots are `slots`, and its holds of
/// the declarations `holds` names: `None`, nothing removed, when it names no live row or a call of
/// it runs (`idle` false) and its pins are at their count's end.
// Out of line and of no row type: the one body of every kind's undeclaration, which each kind
// reaches by its row's read and its row's taking alone.
#[inline(never)]
fn undeclare_slot<P: Storage>(
    mut slots: RawSlots<'_>,
    mut keyexprs: KeyexprsMut<'_, P>,
    handle: RawHandle,
    idle: bool,
    (prefix, named): HeldKeyexprs,
) -> Option<SlotUndeclared> {
    // A row a call of which runs is kept, retired, for the call that ends last to let go of
    // (`release_*`).
    if !(idle || slots.pin(handle)) {
        return None;
    }
    let freed = match slots.remove(handle)? {
        RawRemoval::Freed(place) => Some(place),
        RawRemoval::AfterCalls => None,
    };
    Some(SlotUndeclared {
        freed,
        keyexpr: prefix.and_then(|prefix| release_keyexpr::<P>(keyexprs.reborrow(), prefix)),
        named: named.and_then(|named| release_keyexpr::<P>(keyexprs.reborrow(), named)),
    })
}

/// Remove the entity `handle` names from `table`, and its holds of the declarations it names
/// ([`undeclare_slot`]), with what its retraction names read off the row ([`Retracting`]). The
/// row's key goes to the retraction: moved out of a row that leaves its slot now, held once more
/// for one a call of which runs, which keeps its key in its slot until that call ends.
fn undeclare_retracted<'a, K: 'a, R, P>(
    mut table: SlotsMut<'a, K, R>,
    keyexprs: KeyexprsMut<'_, P>,
    handle: Handle<K>,
) -> Option<RetractedUndeclared<R::Callback, P::Key>>
where
    R: RetractedEntity<Key = P::Key>,
    P: Storage,
{
    let read = read_row::<P, _>(keyexprs.read(), table.get(handle)?);
    let gone = undeclare_slot::<P>(table.raw(), keyexprs, handle.erase(), read.idle, read.holds)?;
    let row = gone.freed.and_then(|place| {
        // SAFETY: the place of the row whose slot was just freed, which no take reached since;
        // the row is taken out once, leaving the `None` a free slot's row holds.
        unsafe { place.cast::<Option<R>>().as_ptr().replace(None) }
    });
    let (taken, key) = row.map(R::into_parts).unzip();
    let retraction = read.kept.or(key).map(|key| Retracting {
        kind: read.kind,
        origin: read.origin,
        wire: read.wire,
        names: read.names,
        key,
    });
    Some(Undeclared {
        id: read.id,
        taken,
        keyexpr: gone.keyexpr,
        named: gone.named,
        retraction,
    })
}

/// `key` as the wire carries it, by the declarations of `keyexprs` ([`SessionTables::wire_of`]).
// Out of line: each writer of a declaration and of its retraction inlined the lookup of its
// prefix and the cut of its suffix.
#[inline(never)]
fn wire_form<'k, P: Storage>(
    keyexprs: KeyexprsRef<'_, P>,
    key: &'k EntityKey<P::Key>,
) -> WireForm<'k> {
    wire_form_under::<P>(keyexprs, text(&key.key), key.prefix)
}

/// `whole` as the wire carries it, named by the declaration `prefix` of `keyexprs`, whose key
/// starts `whole`, while that declaration stands, and whole otherwise.
fn wire_form_under<'k, P: Storage>(
    keyexprs: KeyexprsRef<'_, P>,
    whole: &'k str,
    prefix: Option<KeyexprHandle>,
) -> WireForm<'k> {
    let literal = WireForm {
        mapping: 0,
        suffix: whole,
    };
    let Some(row) = prefix.and_then(|prefix| keyexprs.get(prefix)) else {
        return literal;
    };
    match whole.get(text(&row.key).len()..) {
        Some(suffix) => WireForm {
            mapping: row.id(),
            suffix,
        },
        None => literal,
    }
}

/// The form the key of the entity whose key is `key` is named by on the wire (a declaration
/// and the rest past it, or the whole key), and what its retraction names beside its id, by the declarations of `keyexprs`
/// ([`SessionTables::retraction_of`]).
fn retraction_names<P: Storage>(
    keyexprs: KeyexprsRef<'_, P>,
    key: &EntityKey<P::Key>,
) -> (RetractionKey, Option<RetractionKey>) {
    let form = wire_form::<P>(keyexprs, key);
    let names = match key.retraction {
        Retraction::ById => None,
        Retraction::AsAnnounced => Some(RetractionKey::declared(form.mapping, form.suffix)),
        // The declaration as the row holds it: its id while it stands, the whole key once it was
        // retracted whatever held it.
        Retraction::Named(named) => {
            let (mapping, rest) = named.names(text(&key.key));
            Some(match key.named.and_then(|held| keyexprs.get(held)) {
                Some(row) if mapping == row.id() => RetractionKey::declared(row.id(), rest),
                _ => RetractionKey::literal(),
            })
        }
    };
    (RetractionKey::declared(form.mapping, form.suffix), names)
}

/// Take out of `table` the next row at or after `cursor` that was removed while a call of it ran
/// and whose last call has ended since: its row, for the caller to drop where no lock is held. The
/// row's latch is the one mark that it waits ([`Entity::drained`]), so the rows that wait are
/// found by this walk and no list of them is kept beside the table.
fn release_drained<'a, K: 'a, R: Entity>(
    table: SlotsMut<'a, K, R>,
    cursor: &mut usize,
) -> Option<R> {
    release_drained_by(table, cursor, R::drained)
}

/// [`release_drained`] for a table whose rows are not declared entities (the pending gets),
/// `drained` reading the row's latch.
fn release_drained_by<'a, K: 'a, R>(
    mut table: SlotsMut<'a, K, R>,
    cursor: &mut usize,
    drained: impl Fn(&R) -> bool,
) -> Option<R> {
    let handle = loop {
        let (handle, row) = table.next_retired_from(cursor)?;
        if drained(row) {
            break handle;
        }
    };
    table.release(handle)
}

/// What a declaration reads and moves besides its own table.
struct Declaring<'a, P: Storage> {
    keys: &'a P::Keys,
    keyexprs: KeyexprsRef<'a, P>,
    /// The ids the row is numbered from; none for a row nothing names on the wire, numbered `0`,
    /// which no session hands out, so it spends none of the bounded ids.
    next_entity: Option<&'a mut EntityIds>,
}

impl<'a, P: Storage> Declaring<'a, P> {
    /// Admit an entity on `text` into `table`, as `form` asks: a slot of the table taken for its
    /// row, its key kept, the declarations the key names found and an id left for it; the first
    /// refusal met when one fails, with nothing kept. Nothing is held or numbered here, so a place
    /// dropped unput gives back nothing: [`EntityPlace::put`] numbers the row and takes its holds.
    fn admit<K, R, const N: usize>(
        self,
        table: &'a mut SlotMap<K, R, N, P>,
        lend: SlotsLend<R, N, P>,
        text: &str,
        form: KeyForm,
    ) -> Result<EntityPlace<'a, K, R, P>, RegisterError> {
        self.admit_if(true, table, lend, text, form)
    }

    /// [`Self::admit`] into a table that holds rows of several kinds, where the entity's kind has
    /// room under its own bound only when `room`.
    fn admit_if<K, R, const N: usize>(
        self,
        room: bool,
        table: &'a mut SlotMap<K, R, N, P>,
        lend: SlotsLend<R, N, P>,
        text: &str,
        form: KeyForm,
    ) -> Result<EntityPlace<'a, K, R, P>, RegisterError> {
        let Self {
            keys,
            keyexprs,
            next_entity,
        } = self;
        let admitted = admit_key::<P>(
            keys,
            keyexprs,
            next_entity.as_deref(),
            room && !table.is_full(),
            text,
            form,
        )?;
        // A table that has no slot after all (a growable one that could not grow) refuses as a
        // full one; the key is let go of here, and nothing was held or numbered.
        let vacant = table
            .lend_for_insert(lend)
            .into_vacant()
            .ok_or(RegisterError::TableFull)?;
        Ok(EntityPlace {
            vacant,
            ids: next_entity,
            key: admitted.key,
            holds: admitted.holds,
        })
    }
}

/// A declaration a row is to hold, found once at the row's admission: its handle and the count of
/// holders at its row's address, which the row's put takes the row's hold of.
#[derive(Clone, Copy)]
struct FoundDeclaration<'a> {
    handle: KeyexprHandle,
    count: &'a KeyexprCount,
}

impl FoundDeclaration<'_> {
    /// Give back a hold taken of the declaration: `None` where it is given back where it lies, the
    /// declaration's handle where it was its last, which a holder never gives back where it lies
    /// ([`KeyexprCount::release_shared`]): kept, for the caller to let go of through the table.
    fn give_back(self) -> Option<KeyexprHandle> {
        (!self.count.release_shared(self.handle)).then_some(self.handle)
    }
}

/// An entity's key as its admission kept it ([`admit_key`]), and the declarations it names whose
/// holds the row is to take: none of one the caller handed the row its hold of, and each once.
struct KeyAdmitted<'a, Key> {
    key: EntityKey<Key>,
    holds: [Option<FoundDeclaration<'a>>; 2],
}

/// `text` kept as a row keeps it, named on the wire as `form` asks where it can be, the
/// declarations it names found once each, into a table with room for its row (`room`) and with an
/// id left where the row is numbered (`next_entity`): the first refusal met when there is none,
/// with nothing kept. A declaration no longer declared is not held, and a retraction that named it
/// names the key whole.
// Out of line: one body admits every kind of entity, so each kind a build links adds only the
// insert of its own row (`EntityPlace::put`), not another copy of the key's admission.
#[inline(never)]
fn admit_key<'a, P: Storage>(
    keys: &P::Keys,
    keyexprs: KeyexprsRef<'a, P>,
    next_entity: Option<&EntityIds>,
    room: bool,
    text: &str,
    form: KeyForm,
) -> Result<KeyAdmitted<'a, P::Key>, RegisterError> {
    if !room {
        return Err(RegisterError::TableFull);
    }
    let found = |handle: KeyexprHandle, row: &'a KeyexprRow<P::Key, P::KeyLen>| FoundDeclaration {
        handle,
        count: &row.head.count,
    };
    let prefix = form.prefix.and_then(|prefix| {
        keyexprs
            .get(prefix)
            .filter(|row| text.starts_with(KeyBacking::as_str(&row.key)))
            .map(|row| found(prefix, row))
    });
    // The declaration of the entity's own key: the one the form states, at its handle, or else
    // the one a named retraction names, found by its id once, here, and held by handle from here
    // on.
    let named = form
        .own
        .and_then(|own| Some(found(own.handle, keyexprs.get(own.handle)?)))
        .or_else(|| match form.retraction {
            Retraction::Named(named) if named.mapping_id != 0 => {
                keyexpr_row_by_id::<P>(keyexprs, named.mapping_id)
                    .map(|(handle, row)| found(handle, row))
            }
            _ => None,
        });
    let key = KeyMaker::shared(keys, text).map_err(unkept)?;
    if next_entity.is_some_and(|ids| ids.next().is_none()) {
        return Err(RegisterError::IdsExhausted);
    }
    // A key the gate refuses is kept unproven, and each send of it judges it and refuses it as
    // before.
    #[cfg(all(feature = "outbound-key-canon", feature = "storage-profile"))]
    let proven = crate::keyexpr_canon::check_outbound_keyexpr_pico_safe(text).is_ok();
    // The hold the caller handed is counted already, and the row takes none of its own of it; a
    // declaration that is both the key's prefix and its own is held once.
    let handed = form.handed();
    let unhanded =
        |held: Option<FoundDeclaration<'a>>| held.filter(|held| Some(held.handle) != handed);
    let named_apart =
        named.filter(|named| prefix.map(|prefix| prefix.handle) != Some(named.handle));
    Ok(KeyAdmitted {
        key: EntityKey {
            key,
            prefix: prefix.map(|prefix| prefix.handle),
            named: named.map(|named| named.handle),
            retraction: form.retraction,
            #[cfg(all(feature = "outbound-key-canon", feature = "storage-profile"))]
            proven,
        },
        holds: [unhanded(prefix), unhanded(named_apart)],
    })
}

/// A hold of each of `wanted`, taken in turn: the row's once it is put. Refused where a count holds
/// as many holders as it can, as a row that named the declaration holding nothing would name one
/// its last counted holder's going retracts, with the hold taken before it given back; the refusal
/// names that hold where it was the declaration's last ([`FoundDeclaration::give_back`]), for the
/// caller to let go of through the session ([`Refused::kept`]). A declaration retracted since it
/// was found takes no hold, as one that went is held by nothing.
fn take_holds(wanted: [Option<FoundDeclaration<'_>>; 2]) -> Result<(), HeldKeyexprs> {
    let [first, second] = wanted;
    let first = match first.map(|found| (found, found.count.retain(found.handle))) {
        Some((found, Ok(()))) => Some(found),
        Some((_, Err(RowHoldRefused::Full))) => return Err((None, None)),
        Some((_, Err(RowHoldRefused::Released))) | None => None,
    };
    match second.map(|found| found.count.retain(found.handle)) {
        Some(Err(RowHoldRefused::Full)) => Err((first.and_then(FoundDeclaration::give_back), None)),
        Some(Ok(()) | Err(RowHoldRefused::Released)) | None => Ok(()),
    }
}

/// The id an entity is numbered by, taken from `ids` where its row spends one (`0` where it does
/// not), and a hold of each of `holds` ([`take_holds`]): what a put does before its row is
/// written, whatever the row. Refused for want of an id with nothing held, and for a full count
/// with the id given back and what the refusal kept ([`Refused::kept`]).
// Out of line: it is the same for every kind of row, so each kind a build links adds only the write
// of its own row (`EntityPlace::put`), not another copy of the numbering and the holds.
#[inline(never)]
fn number_and_hold(
    mut ids: Option<&mut EntityIds>,
    holds: [Option<FoundDeclaration<'_>>; 2],
) -> Result<EntityId, (RegisterError, HeldKeyexprs)> {
    let id = match ids.as_deref_mut() {
        // Found left by the admission, under the same borrow of the ids.
        Some(ids) => ids
            .take()
            .ok_or((RegisterError::IdsExhausted, (None, None)))?,
        None => 0,
    };
    if let Err(kept) = take_holds(holds) {
        if let Some(ids) = ids {
            ids.give_back(id);
        }
        return Err((RegisterError::KeyexprHoldsFull, kept));
    }
    Ok(id)
}

/// An entity admitted to its table ([`Declaring::admit`]): its key, the slot its row is written
/// in, the ids it is numbered from, and the declarations the key names, which its put holds.
/// Dropped unput, the slot is free again and the key let go of, and nothing was held or numbered.
struct EntityPlace<'a, K, R, P: Storage> {
    vacant: Vacant<'a, K, R>,
    ids: Option<&'a mut EntityIds>,
    key: EntityKey<P::Key>,
    holds: [Option<FoundDeclaration<'a>>; 2],
}

impl<K, R: KeyedRow, P: Storage> EntityPlace<'_, K, R, P> {
    /// Write the row `make` builds of the entity's id, its key and `carried`, what the caller
    /// handed it (its callback), in the slot taken for it: numbered, then holding the declarations
    /// its key names, each held once, here. Refused, with `carried` handed back, the id given back
    /// and nothing held but what [`Refused::kept`] names, where a count is full ([`take_holds`]).
    fn put<X>(
        self,
        carried: X,
        make: impl FnOnce(EntityId, EntityKey<P::Key>, X) -> R,
    ) -> Result<Declared<K>, Refused<X>> {
        let Self {
            vacant,
            ids,
            key,
            holds,
        } = self;
        let id = match number_and_hold(ids, holds) {
            Ok(id) => id,
            Err((why, kept)) => {
                return Err(Refused {
                    why,
                    callback: carried,
                    kept,
                })
            }
        };
        let (handle, row) = vacant.insert(make(id, key, carried));
        Ok(Declared {
            handle,
            id,
            key: row.row_key(),
        })
    }
}

/// What a row of the one table of entities keeps beside its key and its callback: its kind, which
/// the admission reads the kind's bound by, and the fields each kind reads: the origins a
/// subscriber hears or a queryable answers, whether a queryable answers for its whole key, whether
/// a liveliness subscriber asked for the tokens alive.
#[derive(Clone, Copy)]
struct RowFacts {
    kind: ListenerKind,
    origin: Locality,
    complete: bool,
    history: bool,
    /// The links the entity is limited to, every one for an entity that states no set.
    links: RowLinks,
}

impl RowFacts {
    /// A row of `kind` that reads none of them but its origin, on every link.
    const fn of_origin(kind: ListenerKind, origin: Locality) -> Self {
        Self {
            kind,
            origin,
            complete: false,
            history: false,
            links: RowLinks::ANY,
        }
    }
}

/// An entity admitted to the one table of entities ([`SessionTables::admit_subscriber`] and its
/// kin): its row is written, holding its callback, by [`Self::put`]. Dropped unput, nothing was
/// declared.
pub struct SubscriberPlace<'a, F: RowCallbacks, P: Storage> {
    place: EntityPlace<'a, kind::Subscriber, Subscriber<F, P>, P>,
    facts: RowFacts,
    epoch: &'a mut u64,
    declared: &'a mut u64,
}

impl<F: RowCallbacks, P: Storage> SubscriberPlace<'_, F, P> {
    /// Write the subscriber's row, calling `callback`, in the slot it was admitted to: it hears
    /// from here on. What it is declared as; refused, with `callback` handed back, as
    /// `EntityPlace::put` refuses.
    pub fn put(
        self,
        callback: F::Subscriber,
    ) -> Result<Declared<kind::Subscriber>, Refused<F::Subscriber>> {
        self.put_listener(callback, Listener::Samples)
    }

    /// Write the row of the kind the place was admitted as, its callback `carried` made into the
    /// row's by `into`, in the slot it was admitted to: the one write of every kind's row, so the
    /// table's insert is one body. A subscriber's moves the epoch a sample's match cache is read
    /// under; no other kind's row is reached by a sample. A refusal hands `carried` back.
    fn put_listener<X>(
        self,
        carried: X,
        into: impl FnOnce(X) -> SubscriberCallback<F>,
    ) -> Result<Declared<kind::Subscriber>, Refused<X>> {
        let RowFacts {
            kind,
            origin,
            complete,
            history,
            links,
        } = self.facts;
        let declared = self.place.put(carried, |id, key, carried| {
            let callback = into(carried);
            debug_assert_eq!(callback.kind(), kind, "admitted as another kind");
            SubscriberRow {
                facts: KeyFacts::of(key.as_str()),
                id,
                key,
                origin,
                complete,
                history,
                history_complete: Cell::new(false),
                loan: KeyLoan::zero(),
                links,
                callback,
            }
        })?;
        if kind == ListenerKind::Samples {
            *self.epoch = self.epoch.wrapping_add(1);
        }
        *self.declared = self.declared.wrapping_add(1);
        Ok(declared)
    }

    /// Write the row `callback` is the callback of, as [`Self::put_listener`] does, named by the
    /// table of its kind ([`DeclaredTable::of_listener`]): what the one declaration of every kind
    /// of the one table answers ([`SessionTables::declare_entity`]).
    fn put_entity(
        self,
        callback: SubscriberCallback<F>,
    ) -> Result<DeclaredEntity, Refused<SubscriberCallback<F>>> {
        let table = DeclaredTable::of_listener(self.facts.kind);
        let declared = self.put_listener(callback, |callback| callback)?;
        Ok(DeclaredEntity {
            row: DeclaredRow {
                table,
                row: declared.handle.to_bits(),
            },
            id: declared.id,
            key: declared.key,
        })
    }
}

impl<F: RowCallbacks, P: Storage> SessionTables<F, P> {
    /// Tables of no rows, each holding at most the build's bound. On the lent and the region
    /// policies tables made so are lent no rows and refuse every declaration; the arena or the
    /// region a session holds lends its tables theirs by a walk of their description
    /// ([`SessionTables::places`]).
    pub fn new() -> Self {
        Self::of(
            Default::default(),
            MatchMemo::new(
                <crate::limits::MatchMemoSlots as crate::limit_binding::LimitSpec>::DEFAULT,
            ),
        )
    }

    /// Tables of no rows, each holding at most the build's bound, their keys kept in `keys` and the
    /// subscribers' receive match cache `memo`.
    fn of(keys: P::Keys, memo: MatchMemo<P>) -> Self {
        Self {
            keys,
            next_entity: EntityIds::default(),
            next_expr: 1,
            subscriber_epoch: 0,
            declared_epoch: 0,
            memo,
            key_gate: KeyGate::of_build(),
            #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
            drops_interests: false,
            keyexprs: SlotMap::new(),
            subscribers: SlotMap::new(),
            subscriber_bounds: SubscriberBounds::UNBOUND,
            write_filters: <F::FilterPresence as Presence>::empty::<WriteFilters<P>>(),
            plane_bounds: PlaneBounds::UNBOUND,
            matching: <F::FilterPresence as Presence>::empty::<MatchingListeners<F, P>>(),
            pending_gets: <F::GetPresence as Presence>::empty::<PendingGets<F, P>>(),
            #[cfg(feature = "liveliness-get")]
            get_bounds: GetBounds::UNBOUND,
            get_due: 0,
            ended_gets: 0,
            stale_answers: 0,
            #[cfg(feature = "storage-profile")]
            held: crate::reply_hold::HeldReplies::default(),
            rows: Default::default(),
        }
    }

    /// Size the subscribers' receive match cache to the `MATCH_MEMO_SLOTS` the session's open
    /// resolved, `0` leaving it out, as [`crate::pubsub::SubscriberTable::limit_memo_to`] does: the
    /// keys it remembered are forgotten, and a table of the fixed policy keeps the build's
    /// `MATCH_MEMO_FIXED_SLOTS`.
    pub fn limit_memo_to(&mut self, slots: usize) {
        if !P::ENFORCES_CAPACITY {
            self.memo = MatchMemo::new(slots);
        }
    }

    /// How many distinct keys the subscribers' receive match cache remembers at once.
    pub fn memo_slot_count(&self) -> usize {
        self.memo.slot_count()
    }

    /// Replace the gate that decides which keys a message from a peer may be on, which starts as
    /// what the build's `key-set` policy states, as
    /// [`crate::pubsub::SubscriberTable::set_key_gate`] does: a closed image hands it the gate over
    /// its generated table. The counts of the gate it replaces are not carried over. The rows hold
    /// no entity of the image's, so a key of the set reaches the rows its pattern meets.
    pub fn set_key_gate(&mut self, gate: KeyGate<'static>) {
        self.key_gate = gate;
        // An answer a peer's side keeps for a key holds what the gate it replaces admitted.
        self.subscriber_epoch = self.subscriber_epoch.wrapping_add(1);
    }

    /// How many messages from a peer the key gate dropped, by reason: all zero for an open gate.
    pub const fn key_gate_refused(&self) -> crate::key_gate::Refused {
        self.key_gate.refused()
    }

    /// Admit a local declaration of an entity of `kind` on `key` by the key gate, before anything of
    /// it is recorded or told: a closed gate admits a key of the set on which the image declares an
    /// entity of that kind, and counts each refusal by its reason; an open gate admits every key.
    pub fn admit_declared(
        &mut self,
        key: &str,
        kind: crate::key_gate::EntityKind,
    ) -> Result<(), crate::key_gate::Refusal> {
        self.key_gate.admit_declared(key, kind).map(drop)
    }

    /// Whether the subscribers' one table holds a liveliness subscriber's rows: where the tables
    /// keep liveliness subscribers and the build lays their rows out.
    const LIVELINESS_ROWS: bool =
        <F::LivelinessPresence as Presence>::KEPT && LIVELINESS_ROWS_BUILT;

    /// Whether the one table of entities holds the session's own tokens' rows: where the tables
    /// keep tokens and the build lays their rows out.
    const TOKEN_ROWS: bool = <F::LivelinessPresence as Presence>::KEPT && TOKEN_ROWS_BUILT;

    /// Whether the one table of entities holds the session's own queryables' rows: where the
    /// tables keep queryables and the build lays their rows out.
    const QUERYABLE_ROWS: bool = <F::QueryablePresence as Presence>::KEPT && QUERYABLE_ROWS_BUILT;

    /// Whether the one table of entities holds rows of a kind besides the subscribers'.
    const OTHER_ROWS: bool = Self::LIVELINESS_ROWS || Self::TOKEN_ROWS || Self::QUERYABLE_ROWS;

    /// The rows of the one table of entities `rows` gives: a subscriber's each and, where the
    /// tables keep them, a liveliness subscriber's each, a token's each and a queryable's each.
    const fn subscriber_rows(rows: &TableRows) -> usize {
        let live = if Self::LIVELINESS_ROWS {
            rows.liveliness_subscribers
        } else {
            0
        };
        let tokens = if Self::TOKEN_ROWS { rows.tokens } else { 0 };
        let queryables = if Self::QUERYABLE_ROWS {
            rows.queryable_rows()
        } else {
            0
        };
        rows.subscribers
            .saturating_add(live)
            .saturating_add(tokens)
            .saturating_add(queryables)
    }

    /// The counts the lines of these tables' description are lent for `rows` ([`Self::places`]):
    /// [`TableRows::counts`], and the one table of entities lent the rows of the kinds these
    /// tables keep alone, none for a kind the build lays out that they keep none of.
    pub const fn row_counts(rows: &TableRows) -> RowCounts {
        rows.counts()
            .with(RowCount::EntityRows, Self::subscriber_rows(rows))
    }

    /// Whether the one table of entities holds rows of `kind` at all: a subscriber's always, each
    /// other kind's where the tables keep it and the build lays its rows out. Read where a kind is
    /// named as data, so a build that keeps none of a kind leaves every path of it out.
    const fn keeps(kind: ListenerKind) -> bool {
        match kind {
            ListenerKind::Samples => true,
            ListenerKind::Tokens => Self::LIVELINESS_ROWS,
            ListenerKind::Token => Self::TOKEN_ROWS,
            ListenerKind::Queries => Self::QUERYABLE_ROWS,
        }
    }

    /// Whether a row of `kind` is under its own bound in the one table of entities: the rows of
    /// its kind it holds are fewer than the bound the session's open gave, and, on a policy that
    /// enforces one, than the kind's build bound. Tables that keep no row of a kind besides the
    /// subscribers' hold subscribers alone, under the table's own rows.
    fn subscriber_kind_has_room(&self, kind: ListenerKind, cache: bool) -> bool {
        if !Self::keeps(kind) {
            return false;
        }
        if !Self::OTHER_ROWS {
            return true;
        }
        let (bound, built) = self.subscriber_bounds.of_kind(kind);
        let bound = if P::ENFORCES_CAPACITY {
            bound.min(built)
        } else {
            bound
        };
        if kind == ListenerKind::Queries {
            return self.queryables_have_room(bound, cache);
        }
        let held = self
            .subscribers()
            .iter()
            .filter(|(_, row)| row.callback.kind() == kind)
            .count();
        held < bound
    }

    /// Whether a queryable, a history cache's with `cache`, has a row: a cache's takes one of the
    /// share of rows kept for caches while one is free there; past it, and for an application's,
    /// the queryables of the common rows, `MAX_QUERYABLES` (`bound`), are an application's and
    /// every cache's past the share. The rows the open kept for caches are never an application's,
    /// so a lowered share leaves those it no longer covers idle rather than lend them to it.
    fn queryables_have_room(&self, bound: usize, cache: bool) -> bool {
        let (_, share) = self.subscriber_bounds.history();
        let (caches, applications) = self.queryables_held();
        if cache && caches < share {
            return true;
        }
        applications.saturating_add(caches.saturating_sub(share)) < bound
    }

    /// The queryables the one table of entities holds: the history caches', and the
    /// applications'.
    fn queryables_held(&self) -> (usize, usize) {
        self.subscribers()
            .iter()
            .filter(|(_, row)| row.callback.kind() == ListenerKind::Queries)
            .fold(
                (0, 0),
                |(caches, applications): (usize, usize), (_, row)| {
                    if row.history {
                        (caches.saturating_add(1), applications)
                    } else {
                        (caches, applications.saturating_add(1))
                    }
                },
            )
    }

    /// The rows the session's open kept for the queryables of history caches, the share of them
    /// the caches take now and the caches' queryables declared.
    pub fn history_queryables(&self) -> HistoryQueryables {
        let (reserved, share) = self.subscriber_bounds.history();
        HistoryQueryables {
            reserved,
            share,
            declared: self.queryables_held().0,
        }
    }

    /// State the share of the rows kept for history caches the caches take from now on: at most
    /// the rows the open kept, refused past them with nothing changed. A lower share keeps the
    /// caches already declared; the next cache past it takes a row of `MAX_QUERYABLES`, as an
    /// application's does, or is refused where none is free.
    pub fn share_history_queryables(&mut self, share: usize) -> Result<(), ShareRefused> {
        let (reserved, _) = self.subscriber_bounds.history();
        if share > reserved {
            return Err(ShareRefused { reserved });
        }
        self.subscriber_bounds.inverted_share = !share;
        Ok(())
    }

    /// The subscriber `handle` names, a subscriber's row alone.
    fn sample_row(&self, handle: SubscriberHandle) -> Option<&Subscriber<F, P>> {
        self.subscriber(handle)
            .filter(|row| row.callback.samples().is_some())
    }

    /// Undeclare the row of the subscribers' one table `handle` names, of either kind, its
    /// callback handed back: [`Self::undeclare_subscriber`] and its liveliness kin.
    fn undeclare_listener(
        &mut self,
        handle: SubscriberHandle,
    ) -> Option<RetractedUndeclared<SubscriberCallback<F>, P::Key>> {
        // The answer is handed back as it was made, so it is built once, in the caller's place.
        let (entities, keyexprs) = self.entities_and_keyexprs();
        let undeclared = undeclare_retracted::<_, _, P>(entities, keyexprs, handle);
        if undeclared.is_some() {
            self.subscriber_epoch = self.subscriber_epoch.wrapping_add(1);
            self.declared_epoch = self.declared_epoch.wrapping_add(1);
        }
        undeclared
    }

    /// Keep a row of each subscriber Interest a peer asks, for its FUTURE half and its AGGREGATE
    /// form, or answer it by subscription and keep nothing of it, as zenoh-pico's multicast answer
    /// does, as `keeps` says: the session's `interest-future` policy, told by the session's
    /// creator before a peer asks one. Tables told nothing keep them.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    pub fn keep_interests(&mut self, keeps: bool) {
        self.drops_interests = !keeps;
    }

    /// Hold each table to the rows `rows` gives it, under the build's bound.
    pub fn limit_to(&mut self, rows: &TableRows) {
        self.plane_bounds = PlaneBounds::of(rows);
        #[cfg(feature = "liveliness-get")]
        {
            self.get_bounds = GetBounds::of(rows);
        }
        self.keyexprs.limit_to(rows.keyexprs);
        self.subscriber_bounds = SubscriberBounds::of(rows);
        self.subscribers.limit_to(Self::subscriber_rows(rows));
        if let Some(table) =
            <F::FilterPresence as Presence>::get_mut::<WriteFilters<P>>(&mut self.write_filters)
        {
            table.limit_to(rows.write_filters());
        }
        if let Some(table) =
            <F::FilterPresence as Presence>::get_mut::<MatchingListeners<F, P>>(&mut self.matching)
        {
            table.limit_to(rows.matching_listeners);
        }
        if let Some(table) =
            <F::GetPresence as Presence>::get_mut::<PendingGets<F, P>>(&mut self.pending_gets)
        {
            table.limit_to(rows.pending_gets());
        }
    }

    // ---- key expressions -------------------------------------------------------------------

    /// Declare `key`, or hold the declaration of it the session made already once more.
    pub fn declare_keyexpr(&mut self, key: &str) -> Result<KeyexprDeclared, RegisterError> {
        self.declare_keyexpr_where(key, false, |_| true)
    }

    /// Declare `key` under an id `usable` admits: with `apart` a declaration of its own whatever
    /// the session holds, otherwise the declaration of it the session made already, held once more,
    /// when there is one. Refused with [`RegisterError::IdsExhausted`] when no id is left that is
    /// neither declared nor refused by `usable` (an id a dictionary of shared key ids names).
    // Out of line: the engine's key expression declaration measured smaller with it apart.
    #[inline(never)]
    pub fn declare_keyexpr_where(
        &mut self,
        key: &str,
        apart: bool,
        usable: impl Fn(ExprId) -> bool,
    ) -> Result<KeyexprDeclared, RegisterError> {
        self.declare_keyexpr_on(key, RowLinks::ANY, apart, usable)
    }

    /// [`Self::declare_keyexpr_where`] told to the links of `links` alone: the declaration the
    /// session made already of `key` on the same links is held once more, and a declaration of the
    /// key on other links, or on none, is not taken for it. So a declaration on a set is never
    /// taken for one on every link, which would name the key by an id the links outside the set
    /// were never told.
    #[inline(never)]
    pub fn declare_keyexpr_on(
        &mut self,
        key: &str,
        links: RowLinks,
        apart: bool,
        usable: impl Fn(ExprId) -> bool,
    ) -> Result<KeyexprDeclared, RegisterError> {
        // The row's count is read once, by the hold taken of it: a row stands with a holder, since
        // a holder at its address never lets go of the last hold (`KeyexprCount::release_shared`)
        // and a retraction removes the row it emptied, and a count that holds none even so takes no
        // hold, so the key is declared apart.
        let found = if apart {
            None
        } else {
            self.keyexprs()
                .iter()
                .find(|(_, row)| text(&row.key) == key && row.links == links)
                .map(|(handle, row)| (handle, row, row.head.count.retain(handle)))
        };
        match found {
            Some((handle, row, Ok(()))) => {
                return Ok(KeyexprDeclared {
                    handle,
                    id: row.id(),
                    new: false,
                    count: core::ptr::from_ref(&row.head.count) as usize,
                })
            }
            Some((_, _, Err(RowHoldRefused::Full))) => return Err(RegisterError::TableFull),
            Some((_, _, Err(RowHoldRefused::Released))) | None => {}
        }
        if self.keyexprs.is_full() {
            return Err(RegisterError::TableFull);
        }
        // A key longer than its row can state is refused as one longer than a row keeps.
        let key_len =
            <P::KeyLen as KeyLength>::of(key.len()).ok_or(RegisterError::KeyexprTooLong)?;
        let table = self.address();
        let kept = KeyMaker::shared(&self.keys, key).map_err(unkept)?;
        let id = self.mint_expr(usable).ok_or(RegisterError::IdsExhausted)?;
        // The first hold is taken on the row where it is put, with no second look at the table.
        let (handle, row) = self
            .keyexprs_for_insert()
            .into_insert_with_row(
                KeyexprRow {
                    key: kept,
                    head: KeyexprHead::new(id, key_len, table),
                    links,
                },
                core::convert::identity,
            )
            .map_err(|_| RegisterError::TableFull)?;
        row.head.count.first_hold(handle);
        Ok(KeyexprDeclared {
            handle,
            id,
            new: true,
            count: core::ptr::from_ref(&row.head.count) as usize,
        })
    }

    /// Let go of one hold of the declaration `handle` names: its id when that was the last, for
    /// its retraction to go on the wire.
    pub fn undeclare_keyexpr(&mut self, handle: KeyexprHandle) -> Option<ExprId> {
        release_keyexpr::<P>(self.keyexprs_mut(), handle)
    }

    /// Take one more hold of the declaration `handle` names, for a holder of it that is copied,
    /// with nothing on the wire: `false`, changing nothing, when it names no row now or the row
    /// holds as many as its count holds.
    pub fn retain_keyexpr(&self, handle: KeyexprHandle) -> bool {
        self.keyexpr(handle)
            .is_some_and(|row| row.head.count.retain(handle).is_ok())
    }

    /// Whether `head` is of a row of these tables: the address its row names as its tables'
    /// ([`KeyexprHead`]), which a row of another session's tables does not name.
    pub fn is_own_row(&self, head: &KeyexprHead<P::KeyLen>) -> bool {
        head.table == self.address()
    }

    /// The address of these tables, which each row of a declaration names as its tables'.
    fn address(&self) -> usize {
        self as *const Self as usize
    }

    /// Retract the declaration `handle` names whatever holds it: its id, for its retraction to go
    /// on the wire. An entity that named its key by it names it whole from here on
    /// ([`Self::wire_of`]).
    pub fn retract_keyexpr(&mut self, handle: KeyexprHandle) -> Option<ExprId> {
        let entry = self.keyexprs_mut().into_entry(handle)?;
        let row = entry.get()?;
        let id = row.id();
        // Its count goes to none first: a holder at the row's address takes no more hold of it and
        // gives its own back to the table, which finds the row gone.
        row.head.count.retract(handle);
        let _ = entry.discard();
        Some(id)
    }

    /// Retract every declaration's count at the session's close, each row left where it lies: a
    /// holder that copies its hold from here on takes none ([`RowHoldRefused::Released`] at the
    /// row's address), and one that gives its own back finds no count to take it from, so a hold
    /// kept past the close is judged by its row's word alone, with no reach of the session. The
    /// rows are not removed: a holder past the close still reads its count where it was.
    pub fn close_keyexpr_counts(&self) {
        for (handle, row) in self.keyexprs().iter() {
            row.head.count.retract(handle);
        }
    }

    /// The declaration `declared` names: its row while that row still holds its id, and the
    /// declaration the id names otherwise ([`Self::keyexpr_by_id`]), as for a holder that knows no
    /// row. Ids are minted apart from every declared one, so either way finds the same row. `None`
    /// for the id `0`, which names no declaration.
    pub fn keyexpr_at(&self, declared: KeyexprRef) -> Option<KeyexprHandle> {
        self.keyexpr_row_at(declared).map(|(handle, _)| handle)
    }

    /// [`Self::keyexpr_at`] with the row it found: the one lookup of a declaration a holder names,
    /// which a reader of the row's key reads it in, with no second look at the handle.
    #[inline(never)]
    fn keyexpr_row_at(&self, declared: KeyexprRef) -> FoundKeyexpr<'_, P> {
        if declared.id == 0 {
            return None;
        }
        let kept = declared.row.and_then(|row| {
            let kept = self.keyexpr(row)?;
            (kept.id() == declared.id).then_some((row, kept))
        });
        kept.or_else(|| keyexpr_row_by_id::<P>(self.keyexprs(), declared.id))
    }

    /// The declaration in row `row` when it declares the first bytes of `key`: its id and how many
    /// bytes of `key` it covers. `None` for a row that went and for one that declares another key,
    /// so a holder that names a row of another session's tables, or one whose generation moved on,
    /// names `key` whole. Wire names concatenate, so a row whose key is a prefix of `key` names
    /// `key` with its id and the rest, whoever holds it.
    pub fn declared_prefix(&self, row: KeyexprHandle, key: &str) -> Option<(ExprId, usize)> {
        let kept = self.keyexpr(row)?;
        let declared = kept.key();
        key.starts_with(declared)
            .then_some((kept.id(), declared.len()))
    }

    /// The declaration of an entity's own key its holder names (`own`, at the row it names), as
    /// the entity's form states it ([`KeyForm::owning`]): `handed` when the holder hands the
    /// entity's row the hold it took of it. `None` for the id `0` and for a declaration no longer
    /// standing.
    pub fn own_at(&self, own: KeyexprRef, handed: bool) -> Option<OwnDeclaration> {
        self.keyexpr_at(own)
            .map(|handle| OwnDeclaration { handle, handed })
    }

    /// The declaration the wire names by `id`: a search of the declarations, which a holder that
    /// keeps the row it found ([`Self::keyexpr_at`]) does not make.
    pub fn keyexpr_by_id(&self, id: ExprId) -> Option<KeyexprHandle> {
        keyexpr_row_by_id::<P>(self.keyexprs(), id).map(|(handle, _)| handle)
    }

    /// The form of an entity's key whose wire names the declaration `mapping_id` (`0` for none):
    /// named by that declaration while it stands, which the entity's row then holds, and retracted
    /// naming what `retraction` says beside the id.
    pub fn key_form(&self, mapping_id: ExprId, retraction: Retraction) -> KeyForm {
        self.key_form_at(KeyexprRef::by_id(mapping_id), retraction)
    }

    /// [`Self::key_form`] of a key whose declaration its holder names with its row.
    pub fn key_form_at(&self, declared: KeyexprRef, retraction: Retraction) -> KeyForm {
        KeyForm {
            prefix: self.keyexpr_at(declared),
            own: None,
            retraction,
        }
    }

    /// The next key expression id: from 1, past any still declared and any `usable` refuses;
    /// `None` when every id is one or the other.
    fn mint_expr(&mut self, usable: impl Fn(ExprId) -> bool) -> Option<ExprId> {
        for _ in 0..=usize::from(ExprId::MAX) {
            let id = self.next_expr.max(1);
            self.next_expr = id.wrapping_add(1);
            if usable(id) && !self.keyexprs().iter().any(|(_, row)| row.id() == id) {
                return Some(id);
            }
        }
        None
    }

    // ---- entity ids ------------------------------------------------------------------------

    /// The next entity id, for an entity the session numbers and keeps no row of here (a
    /// publisher, a querier, a get's Interest); `None` once every one has been handed out.
    // Out of line, as the engine's own taking of an id is: measured smaller apart.
    #[inline(never)]
    pub fn take_entity_id(&mut self) -> Option<EntityId> {
        self.next_entity.take()
    }

    /// The entity id the next declaration takes, `None` once every one has been handed out.
    pub fn next_entity_id(&self) -> Option<EntityId> {
        self.next_entity.next()
    }

    /// Hand out entity ids from `next` on, or none with `None`: for a host that carries a
    /// session's numbering over, and for a test that reaches the end of the space. No id is 0, so
    /// ids from 0 are ids from 1.
    pub fn entity_ids_from(&mut self, next: Option<EntityId>) {
        self.next_entity = EntityIds::from_next(next);
    }

    /// Mint key expression ids from `next` on, past the last to 1 as every mint goes on: for a
    /// test that reaches the wrap of the space without spending it.
    pub fn expr_ids_from(&mut self, next: ExprId) {
        self.next_expr = next;
    }

    /// `key` as the wire carries it: by the declaration its form names where it still stands,
    /// whole otherwise.
    pub fn wire_of<'k>(&self, key: &'k EntityKey<P::Key>) -> WireForm<'k> {
        wire_form::<P>(self.keyexprs(), key)
    }

    /// The key the write filter `row` filters on as the wire carries it: named by the declaration
    /// the row holds (`WriteFilterRow::own`) while that stands, and whole otherwise, as
    /// [`Self::wire_of`] names an entity's key.
    pub fn filter_wire_of<'k>(&self, row: &'k WriteFilterRow<P::Key>) -> WireForm<'k> {
        wire_form_under::<P>(self.keyexprs(), text(&row.key), row.own)
    }

    /// What the retraction of the entity whose key is `key` names beside its id, read against
    /// that key ([`RetractionKey::names`]): `None` for the id alone, and for a key retracted as
    /// it is announced, the declaration its row holds while that stands, the whole key otherwise.
    pub fn retraction_of(&self, key: &EntityKey<P::Key>) -> Option<RetractionKey> {
        retraction_names::<P>(self.keyexprs(), key).1
    }

    /// The key `key` names as the session sends it: its whole text, named on the wire by the
    /// declaration its row holds while that declaration stands, and whole otherwise
    /// ([`Self::wire_of`]). `None` for an empty key, which no row keeps.
    pub fn named<'k>(&self, key: &'k EntityKey<P::Key>) -> Option<NamedKey<'k>> {
        let whole = text(&key.key);
        let declared = key
            .prefix
            .and_then(|prefix| self.keyexpr(prefix))
            .and_then(|row| Some(Prefix::of(MappedId::new(row.id())?, text(&row.key))));
        let named = NamedKey::under_or_whole(whole, declared)?;
        #[cfg(all(feature = "outbound-key-canon", feature = "storage-profile"))]
        if key.proven {
            return Some(named.proven());
        }
        Some(named)
    }

    /// `key`, which the program names by the declaration the wire calls `id` (`0` for none), as
    /// the session sends it: named by that declaration while it stands and begins the key, and
    /// whole otherwise. `None` for an empty key.
    pub fn named_by<'k>(&self, key: &'k str, id: ExprId) -> Option<NamedKey<'k>> {
        self.named_at(key, KeyexprRef::by_id(id))
    }

    /// [`Self::named_by`] for a holder that names the declaration with its row: read there while
    /// that row still holds the id ([`Self::keyexpr_at`]).
    pub fn named_at<'k>(&self, key: &'k str, declared: KeyexprRef) -> Option<NamedKey<'k>> {
        let prefix = MappedId::new(declared.id).and_then(|mapped| {
            let (_, row) = self.keyexpr_row_at(declared)?;
            Some(Prefix::of(mapped, text(&row.key)))
        });
        NamedKey::under_or_whole(key, prefix)
    }

    // ---- entities --------------------------------------------------------------------------

    /// Admit a subscriber on `key`, hearing what `origin` admits, as `form` asks: its slot taken,
    /// its key kept and its id minted, or the first refusal met, with nothing kept and nothing of
    /// the caller's moved. Its row is written by [`SubscriberPlace::put`], which takes its
    /// callback, so a caller keeps the callback in its own place until the row is sure.
    pub fn admit_subscriber(
        &mut self,
        key: &str,
        origin: Locality,
        form: KeyForm,
    ) -> Result<SubscriberPlace<'_, F, P>, RegisterError> {
        self.admit_listener(
            key,
            form,
            RowFacts::of_origin(ListenerKind::Samples, origin),
        )
    }

    /// Admit an entity of the kind `facts` names on `key` to the one table of entities, as `form`
    /// asks, under its kind's own bound: the one admission of every kind, its row then written by
    /// [`SubscriberPlace::put_listener`] with `facts`.
    // Out of line: measured smaller apart from the engine's caller, as the declaration was, and
    // every kind's declaration is this one call.
    #[inline(never)]
    fn admit_listener(
        &mut self,
        key: &str,
        form: KeyForm,
        facts: RowFacts,
    ) -> Result<SubscriberPlace<'_, F, P>, RegisterError> {
        let room = self.subscriber_kind_has_room(facts.kind, facts.history);
        let (keyexprs, entities) = (self.keyexprs_lend(), self.subscribers_lend());
        let place = Declaring {
            keys: &self.keys,
            keyexprs: self.keyexprs.lend_ref(keyexprs),
            next_entity: Some(&mut self.next_entity),
        }
        .admit_if(room, &mut self.subscribers, entities, key, form)?;
        Ok(SubscriberPlace {
            place,
            facts,
            epoch: &mut self.subscriber_epoch,
            declared: &mut self.declared_epoch,
        })
    }

    /// Declare a subscriber on `key`, hearing what `origin` admits, its callback handed by value:
    /// [`Self::admit_subscriber`] and [`SubscriberPlace::put`], the callback back with a refusal.
    pub fn declare_subscriber(
        &mut self,
        key: &str,
        origin: Locality,
        form: KeyForm,
        callback: F::Subscriber,
    ) -> Result<Declared<kind::Subscriber>, Refused<F::Subscriber>> {
        match self.admit_subscriber(key, origin, form) {
            Ok(place) => place.put(callback),
            Err(why) => Err(Refused::new(why, callback)),
        }
    }

    /// Declare the entity `ask` names on `key`, of whichever kind it is: one answer for every
    /// kind, its row named by its table. Every kind of the one table of entities is the same
    /// declaration, its kind data: the ask read once into the row's facts and its callback, one
    /// admission under the kind's bound (`admit_listener`) and one write of the row
    /// (`SubscriberPlace::put_entity`), where zenoh-pico repeats one flow per kind
    /// (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_register_subscriber` and its kin). A
    /// refusal hands back what the caller drops ([`TakenRow`]), the callback it was handed among
    /// it. A write filter is numbered by its Interest's id, or, when it asks nothing, by an id it
    /// spends all the same, as zenoh-pico's `_z_add_interest` takes one before it decides whether
    /// to send.
    pub fn declare_entity(
        &mut self,
        key: &str,
        form: KeyForm,
        ask: EntityAsk<'_, F>,
    ) -> Result<DeclaredEntity, Refused<TakenRow<F>>> {
        self.declare_entity_on(key, form, ask, RowLinks::ANY)
    }

    /// [`Self::declare_entity`] of an entity limited to `links`: its row hears, answers and is
    /// told only through the faces whose link `links` admits. A write filter's row keeps `links`
    /// as the set its entity writes on ([`Self::limit_write_filter_links`]) and its Interest is
    /// told through those faces alone ([`Self::links_of`]); it counts every face whatever
    /// `links` says.
    pub fn declare_entity_on(
        &mut self,
        key: &str,
        form: KeyForm,
        ask: EntityAsk<'_, F>,
        links: RowLinks,
    ) -> Result<DeclaredEntity, Refused<TakenRow<F>>> {
        let (facts, callback) = match ask {
            EntityAsk::Subscriber { origin, callback } => (
                RowFacts::of_origin(ListenerKind::Samples, origin),
                Listener::Samples(callback),
            ),
            EntityAsk::Queryable {
                origin,
                complete,
                history,
                callback,
            } => (
                RowFacts {
                    kind: ListenerKind::Queries,
                    origin,
                    complete,
                    history,
                    links: RowLinks::ANY,
                },
                Listener::Queries(callback),
            ),
            // Tables that keep no token have no room for one.
            EntityAsk::Token => match <F::LivelinessPresence as Presence>::uncalled() {
                Some(uncalled) => (
                    RowFacts::of_origin(ListenerKind::Token, Locality::Any),
                    Listener::Token(uncalled),
                ),
                None => return Err(Refused::new(RegisterError::TableFull, TakenRow::Token)),
            },
            EntityAsk::LivelinessSubscriber { history, callback } => (
                RowFacts {
                    kind: ListenerKind::Tokens,
                    origin: Locality::Any,
                    complete: false,
                    history,
                    links: RowLinks::ANY,
                },
                Listener::Tokens(callback),
            ),
            EntityAsk::WriteFilter {
                plane,
                count_local,
                ask,
                schema,
            } => {
                let filter = FilterAsk {
                    plane,
                    key,
                    count_local,
                    schema,
                };
                return self
                    .put_filter(
                        filter,
                        ask.map_or(FilterNumber::Spends, FilterNumber::Asks),
                        // A filter's own declaration is the one its key is named by, its hold the
                        // caller's where the caller hands that one.
                        form.prefix.map(|prefix| OwnDeclaration {
                            handle: prefix,
                            handed: form.handed() == Some(prefix),
                        }),
                        FilterOwner::Entity,
                        links,
                    )
                    .map(Declared::entity)
                    .map_err(|why| Refused::new(why, TakenRow::WriteFilter));
            }
        };
        let facts = RowFacts { links, ..facts };
        match self.admit_listener(key, form, facts) {
            Ok(place) => place
                .put_entity(callback)
                .map_err(|refused| refused.taking(TakenRow::of_listener)),
            Err(why) => Err(Refused::new(why, TakenRow::of_listener(callback))),
        }
    }

    /// Undeclare the subscriber `handle` names, its callback handed back. The row leaves every
    /// lookup now and no call of it begins. When a call of its callback runs
    /// ([`Self::begin_entity`]) nothing is handed back here: the call that ends last lets the
    /// row go ([`Self::release_entity`]), so the undeclaring caller returns only once
    /// `subscribers().holds_slot(handle)` is false, after the last call has returned and the row,
    /// with its callback, was dropped (P11). The same holds for every kind with a callback. What
    /// its retraction names is read off the row it removes ([`Retracting`]), with the row's key,
    /// which the retraction holds past the row whether the row left its slot or a call keeps it
    /// there.
    pub fn undeclare_subscriber(
        &mut self,
        handle: SubscriberHandle,
    ) -> Option<RetractedUndeclared<F::Subscriber, P::Key>> {
        // A handle of a liveliness subscriber's row undeclares nothing here.
        self.sample_row(handle)?;
        let undeclared = self.undeclare_listener(handle)?;
        Some(Undeclared {
            id: undeclared.id,
            taken: undeclared.taken.and_then(Listener::into_samples),
            keyexpr: undeclared.keyexpr,
            named: undeclared.named,
            retraction: undeclared.retraction,
        })
    }

    /// Declare a queryable on `key`, answering what `origin` admits, `complete` or not.
    pub fn declare_queryable(
        &mut self,
        key: &str,
        origin: Locality,
        complete: bool,
        form: KeyForm,
        callback: F::Queryable,
    ) -> Result<Declared<kind::Queryable>, Refused<F::Queryable>> {
        // Tables that keep no queryable have no room for one.
        let facts = RowFacts {
            kind: ListenerKind::Queries,
            origin,
            complete,
            history: false,
            links: RowLinks::ANY,
        };
        match self.admit_listener(key, form, facts) {
            Ok(place) => place
                .put_listener(callback, Listener::Queries)
                .map(Declared::retag),
            Err(why) => Err(Refused::new(why, callback)),
        }
    }

    /// Undeclare the queryable `handle` names, its callback handed back, as a subscriber is
    /// ([`Self::undeclare_subscriber`]): what its retraction names is read off the row it removes,
    /// with the row's key.
    pub fn undeclare_queryable(
        &mut self,
        handle: QueryableHandle,
    ) -> Option<RetractedUndeclared<F::Queryable, P::Key>> {
        // A handle of a row of another kind undeclares nothing here.
        self.queryables().get(handle)?;
        let undeclared = self.undeclare_listener(handle.tag())?;
        Some(Undeclared {
            id: undeclared.id,
            taken: undeclared.taken.and_then(Listener::into_queries),
            keyexpr: undeclared.keyexpr,
            named: undeclared.named,
            retraction: undeclared.retraction,
        })
    }

    /// Declare a liveliness token on `key`. A token calls nothing, so its refusal hands back
    /// nothing but what it kept ([`Refused::kept`]).
    pub fn declare_token(
        &mut self,
        key: &str,
        form: KeyForm,
    ) -> Result<Declared<kind::Token>, Refused<()>> {
        // Tables that keep no token have no room for one.
        let Some(uncalled) = <F::LivelinessPresence as Presence>::uncalled() else {
            return Err(Refused::new(RegisterError::TableFull, ()));
        };
        let facts = RowFacts::of_origin(ListenerKind::Token, Locality::Any);
        match self.admit_listener(key, form, facts) {
            Ok(place) => place
                .put_listener((), |()| Listener::Token(uncalled))
                .map(Declared::retag),
            Err(why) => Err(Refused::new(why, ())),
        }
    }

    /// Undeclare the liveliness token `handle` names, as a subscriber is
    /// ([`Self::undeclare_subscriber`]): what its retraction names is read off the row it removes,
    /// with the row's key. A token has no callback, so no call keeps its row, and nothing else of
    /// the row is handed back.
    pub fn undeclare_token(
        &mut self,
        handle: TokenHandle,
    ) -> Option<RetractedUndeclared<(), P::Key>> {
        // A handle of a row of another kind undeclares nothing here.
        self.tokens().get(handle)?;
        Some(self.undeclare_listener(handle.tag())?.taking(|_| ()))
    }

    /// Declare a liveliness subscriber on `key`, asking for the tokens alive now with `history`.
    pub fn declare_liveliness_subscriber(
        &mut self,
        key: &str,
        history: bool,
        form: KeyForm,
        callback: F::LivelinessSubscriber,
    ) -> Result<Declared<kind::LivelinessSubscriber>, Refused<F::LivelinessSubscriber>> {
        // Tables that keep no liveliness subscriber have no room for one.
        let facts = RowFacts {
            kind: ListenerKind::Tokens,
            origin: Locality::Any,
            complete: false,
            history,
            links: RowLinks::ANY,
        };
        match self.admit_listener(key, form, facts) {
            Ok(place) => place
                .put_listener(callback, Listener::Tokens)
                .map(Declared::retag),
            Err(why) => Err(Refused::new(why, callback)),
        }
    }

    /// Undeclare the liveliness subscriber `handle` names, its callback handed back: its id is its
    /// Interest's, whose Final goes on the wire.
    pub fn undeclare_liveliness_subscriber(
        &mut self,
        handle: LivelinessSubscriberHandle,
    ) -> Option<Undeclared<F::LivelinessSubscriber>> {
        // A handle of a subscriber's row undeclares nothing here.
        self.liveliness_subscribers().get(handle)?;
        // Its retraction is its Interest's Final, which names no key: what its row's key would
        // name is let go of here, with the key.
        let undeclared = self.undeclare_listener(handle.tag())?;
        Some(Undeclared {
            id: undeclared.id,
            taken: undeclared.taken.and_then(Listener::into_tokens),
            keyexpr: undeclared.keyexpr,
            named: undeclared.named,
            retraction: (),
        })
    }

    /// The id of the entity `row` names and the declarations its row holds, the one its key is
    /// named by and the one of its own key ([`EntityKey::holds`]): read before it is undeclared,
    /// for a caller that tells the peers of a row of any kind by one body. `None` for a row that
    /// stands no more, a row of a table the tables do not keep, and a row of a table that holds
    /// no entity (the key expressions, the write filters).
    pub fn entity_of(&self, row: DeclaredRow) -> Option<(EntityId, HeldKeyexprs)> {
        let found = self.entity_row(row)?;
        Some((found.id, found.key.holds()))
    }

    /// The links the entity `row` names is limited to, which it is told through and retracted
    /// from: a key expression's declaration's own (`Self::declare_keyexpr_on`); a write filter's
    /// set (`Self::limit_write_filter_links`), which its Interest is told through; every link for
    /// a row that stands no more.
    pub fn links_of(&self, row: DeclaredRow) -> RowLinks {
        match row.table {
            DeclaredTable::Keyexprs => KeyexprHandle::from_bits(row.row)
                .and_then(|handle| self.keyexpr(handle))
                .map_or(RowLinks::ANY, |found| found.links),
            DeclaredTable::Interests => row
                .handle::<kind::WriteFilter>()
                .and_then(|handle| self.kept_write_filter(handle))
                .map_or(RowLinks::ANY, WriteFilterRow::links),
            _ => self
                .entity_row(row)
                .map_or(RowLinks::ANY, |found| found.links),
        }
    }

    /// The key of the entity `row` names, as its row keeps it ([`RowKey`]), lent with the
    /// declaration the row holds that the key is lent with ([`EntityKey::lent`]): read where the
    /// row holds it, for an ABI that names the entity by its row and keeps no copy of either.
    /// `None` as [`Self::entity_of`] answers none.
    pub fn entity_key(&self, row: DeclaredRow) -> Option<RowKey> {
        Some(self.entity_row(row)?.key.lent())
    }

    /// The words the ABI that declared the entity `row` names keeps in its row ([`KeyLoan`]),
    /// where they lie: zero until that ABI writes them, and at this address while the row stands.
    /// `None` as [`Self::entity_of`] answers none.
    pub fn entity_key_loan(
        &self,
        row: DeclaredRow,
    ) -> Option<core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>> {
        Some(self.entity_row(row)?.loan.words())
    }

    /// The entity whose row's own words ([`KeyLoan`]) lie at `words`, read back from their address:
    /// the row is the one the one table of entities keeps at the place over that address (the
    /// table's base and stride, or its chunk's, [`SlotsRef::handle_over`]), named as its declaration
    /// named it, by its kind's table. `None` for words of no standing row, and for an address in a
    /// row that is not its words'.
    pub fn entity_of_key_loan(
        &self,
        words: core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>,
    ) -> Option<DeclaredRow> {
        self.entity_over(words).map(|(handle, found)| DeclaredRow {
            table: DeclaredTable::of_listener(found.callback.kind()),
            row: handle.to_bits(),
        })
    }

    /// The key of the row whose own words ([`KeyLoan`]) lie at `words`, an entity's or a write
    /// filter's, read where the row keeps it: one lookup of each table, the row found by the
    /// words' address read for its key as it is found. `None` for words of no standing row.
    pub fn key_of_loan(
        &self,
        words: core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>,
    ) -> Option<RowKey> {
        match self.entity_over(words) {
            Some((_, found)) => Some(found.key.lent()),
            None => self.filter_over(words).map(|(_, found)| found.lent_key()),
        }
    }

    /// The row of the one table of entities whose own words lie at `words`, with its handle.
    fn entity_over(
        &self,
        words: core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>,
    ) -> Option<(SubscriberHandle, &Subscriber<F, P>)> {
        let handle = self
            .subscribers()
            .handle_over(words.as_ptr().cast_const().cast())?;
        let found = self.subscriber(handle)?;
        (found.loan.words() == words).then_some((handle, found))
    }

    /// The write filter's row whose own words lie at `words`, with its handle, where the tables
    /// keep write filters.
    fn filter_over(
        &self,
        words: core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>,
    ) -> Option<(WriteFilterHandle, &WriteFilterRow<P::Key>)> {
        let filters = self.kept_write_filters()?;
        let handle = filters.handle_over(words.as_ptr().cast_const().cast())?;
        let found = filters.get(handle)?;
        (found.loan.words() == words).then_some((handle, found))
    }

    /// The write filter whose row's own words ([`KeyLoan`]) lie at `words`, read back from their
    /// address as [`Self::entity_of_key_loan`] reads an entity's, in the write filters' table:
    /// the loan of the key of a publisher or a querier, whose row is its filter's. `None` for
    /// words of no standing filter's row, an address in a row that is not its words', and tables
    /// that keep no write filter.
    pub fn filter_of_key_loan(
        &self,
        words: core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>,
    ) -> Option<WriteFilterHandle> {
        self.filter_over(words).map(|(handle, _)| handle)
    }

    /// The row of the one table of entities `row` names, of the kind its table's name says, read
    /// by one lookup whichever kind it is: `None` for a row that stands no more, a row of another
    /// kind, and a table that holds no entity (the key expressions, the write filters).
    // Out of line: each reader of an entity by its row inlined the kind check and the lookup.
    #[inline(never)]
    fn entity_row(&self, row: DeclaredRow) -> Option<&Subscriber<F, P>> {
        let kind = row.table.listener()?;
        // A kind the tables keep no row of names none, read before the table is.
        if !Self::keeps(kind) {
            return None;
        }
        self.subscriber(SubscriberHandle::from_bits(row.row)?)
            .filter(|found| found.callback.kind() == kind)
    }

    /// Undeclare the entity `row` names, of whichever kind its table keeps, as that kind's own
    /// undeclaration does ([`Self::undeclare_subscriber`] and its kin): one answer for every kind,
    /// what the caller drops a [`TakenRow`]. A liveliness subscriber's retraction is its
    /// Interest's Final, which names no key, so its answer names none. `None` where that kind's
    /// undeclaration answers none, and for a row of a table that holds no entity. Out of line: an
    /// entity's undeclaration and the session's end each take a row through it, and each carried
    /// the answer's making again, field by field.
    #[inline(never)]
    pub fn undeclare_row(
        &mut self,
        row: DeclaredRow,
    ) -> Option<RetractedUndeclared<TakenRow<F>, P::Key>> {
        // One table holds every kind of entity: the row's callback says which it is, whichever
        // of their names its word gives, so a walk of the table's slots undeclares every row it
        // finds. A liveliness subscriber's row reads no retraction of its key off itself
        // (`RetractedEntity::retracted_by_key`).
        row.table.listener()?;
        let handle = SubscriberHandle::from_bits(row.row)?;
        Some(
            self.undeclare_listener(handle)?
                .taking(TakenRow::of_listener),
        )
    }

    /// What a peer is told of the entity `row` names, read off its row: a subscriber's, a
    /// queryable's (with its completeness) or a token's declaration. `None` for a row that stands
    /// no more, a table the tables do not keep, and a row told otherwise or not at all (a
    /// liveliness subscriber is told as its Interest; a key expression and a write filter are not
    /// entities).
    pub fn declaration_of(&self, row: DeclaredRow) -> Option<EntityDeclaration<'_, P::Key>> {
        use crate::declare_form::GroupDeclaration;
        let found = self.entity_row(row)?;
        // A token's row keeps the origin it was declared with, any.
        let what = match found.callback.kind() {
            ListenerKind::Samples => GroupDeclaration::Subscriber,
            ListenerKind::Queries => GroupDeclaration::Queryable {
                complete: found.complete,
            },
            ListenerKind::Token => GroupDeclaration::Token,
            ListenerKind::Tokens => return None,
        };
        Some(EntityDeclaration {
            id: found.id,
            key: &found.key,
            origin: found.origin,
            what,
        })
    }

    /// Whether the table of `row` still holds it in a slot, live or retired while a call of it
    /// runs ([`SlotsRef::holds_slot`]): the wait of an undeclaration of any kind, read through the
    /// slots of its table alone.
    pub fn holds_row(&self, row: DeclaredRow) -> bool {
        self.slots_of(row.table).holds(row.row)
    }

    // ---- write filters, the Interests they hold, and matching listeners --------------------

    /// Declare the write filter of a publisher or a querier on `key`, its Interest naming `key`
    /// whole ([`InterestName::whole`]).
    pub fn declare_write_filter(
        &mut self,
        plane: Plane,
        key: &str,
        count_local: bool,
    ) -> Result<Watching<kind::WriteFilter>, RegisterError> {
        self.declare_write_filter_as(
            plane,
            key,
            count_local,
            Some(InterestName::whole(key)),
            None,
        )
    }

    /// Whether a write filter of `plane` declared for `owner` finds room under its own bound in
    /// `filters`, the table they all share: the filters of its owner it holds are fewer than the
    /// bound. An entity's are counted by their plane's kind, a key listener's all together.
    fn plane_has_room(
        &self,
        filters: WriteFiltersRef<'_, P>,
        plane: Plane,
        owner: FilterOwner,
    ) -> bool {
        let kind = plane.interest_kind();
        let held = filters
            .iter()
            .filter(|(_, row)| {
                row.owner.bound_with(owner)
                    && (owner != FilterOwner::Entity || row.plane.interest_kind() == kind)
            })
            .count();
        held < self.plane_bounds.of_filter(plane, owner)
    }

    /// Declare the write filter of a publisher or a querier on `key`, holding an Interest named as
    /// `ask` says, or none for a filter that asks the peers nothing, and `own`, the declaration the
    /// entity's key is named by, until it is undeclared. One no longer declared is not held; one
    /// whose count holds as many holders as it can refuses the filter
    /// ([`RegisterError::KeyexprHoldsFull`]), keeping nothing, unless the caller hands the row the
    /// hold it took ([`OwnDeclaration::handed`]), which the count holds already: the row then takes
    /// none of its own, and a refusal leaves the hold with the caller.
    pub fn declare_write_filter_as(
        &mut self,
        plane: Plane,
        key: &str,
        count_local: bool,
        ask: Option<InterestName<'_>>,
        own: Option<OwnDeclaration>,
    ) -> Result<Watching<kind::WriteFilter>, RegisterError> {
        self.declare_filter(plane, key, count_local, ask, own, FilterOwner::Entity)
    }

    /// [`Self::declare_write_filter_as`] for `owner`: an entity, or the matching listener declared
    /// on a key.
    fn declare_filter(
        &mut self,
        plane: Plane,
        key: &str,
        count_local: bool,
        ask: Option<InterestName<'_>>,
        own: Option<OwnDeclaration>,
        owner: FilterOwner,
    ) -> Result<Watching<kind::WriteFilter>, RegisterError> {
        let asks = ask.is_some();
        let number = ask.map_or(FilterNumber::Quiet, FilterNumber::Asks);
        let ask = FilterAsk {
            plane,
            key,
            count_local,
            schema: None,
        };
        self.put_filter(ask, number, own, owner, RowLinks::ANY)
            .map(|declared| Watching {
                handle: declared.handle,
                interest: asks.then_some(OpenedInterest {
                    handle: declared.handle,
                    id: declared.id,
                }),
            })
    }

    /// Put the write filter of `plane` on `key` for `owner` as every entity is put: admitted by
    /// the one admission ([`Declaring::admit`]), which keeps its key, finds room for a hold of
    /// `own`, the declaration its key is named by, and takes its id, and written by the one insert
    /// ([`EntityPlace::put`]), which takes no hold of `own` when the caller hands the row the one
    /// it took ([`OwnDeclaration::handed`]). The id is its Interest's when it asks one (`number`), one Interest
    /// for each filter, as zenoh-pico adds one for each write filter whatever is open on the same
    /// key already; one that asks none takes an id only where it is numbered all the same
    /// ([`FilterNumber`]). Refused, keeping nothing and spending no id, when the table or its
    /// owner's bound has no room, or the name of its Interest, its key, its declaration or
    /// `schema`, the schema of its entity's encoding, cannot be kept.
    fn put_filter(
        &mut self,
        ask: FilterAsk<'_>,
        number: FilterNumber<'_>,
        own: Option<OwnDeclaration>,
        owner: FilterOwner,
        links: RowLinks,
    ) -> Result<Declared<kind::WriteFilter>, RegisterError> {
        let FilterAsk {
            plane,
            key,
            count_local,
            schema,
        } = ask;
        // Tables that keep no write filter have no room for one, nor has an owner at its own
        // bound, whatever room the table they share has left.
        match (self.write_filters_table(), self.kept_write_filters()) {
            (Some(table), Some(filters))
                if !table.is_full() && self.plane_has_room(filters, plane, owner) => {}
            _ => return Err(RegisterError::TableFull),
        }
        // A filter that asks nothing spends an id all the same unless it is quiet, and its row
        // keeps it.
        let spends = !matches!(number, FilterNumber::Quiet);
        // The Interest's name is read off the key before the admission, which takes the id last.
        let name = match number {
            FilterNumber::Asks(name) => {
                Some(kept_name(key, name).ok_or(RegisterError::KeyexprTooLong)?)
            }
            FilterNumber::Spends | FilterNumber::Quiet => None,
        };
        // The schema is kept where the keys are before the admission, which then cannot take back
        // what it took; a refused admission lets it go with the closure that would have kept it.
        let schema = schema
            .map(|bytes| KeyMaker::bytes(&self.keys, bytes))
            .transpose()
            .map_err(unkept)?;
        let (keyexprs, filters_lend) = (self.keyexprs_lend(), self.write_filters_lend());
        let filters =
            <F::FilterPresence as Presence>::get_mut::<WriteFilters<P>>(&mut self.write_filters)
                .ok_or(RegisterError::TableFull)?;
        // A filter's retraction is its Interest's Final, which names no key, and its row holds
        // the one declaration its key is named by: the caller's own hold of it where the caller
        // hands it.
        let form = KeyForm {
            prefix: own.map(|own| own.handle),
            own: own.filter(|own| own.handed),
            retraction: Retraction::ById,
        };
        let place = Declaring {
            keys: &self.keys,
            keyexprs: self.keyexprs.lend_ref(keyexprs),
            next_entity: spends.then_some(&mut self.next_entity),
        }
        .admit(filters, filters_lend, key, form)?;
        let declared = place.put((), |id, key, ()| WriteFilterRow {
            plane,
            named: match name {
                Some(name) => FilterName::Asks(HeldInterest {
                    id,
                    mapping_id: name.mapping_id,
                    aggregate: name.aggregate,
                    suffix: name.suffix,
                }),
                None if spends => FilterName::Spent(id),
                None => FilterName::Quiet,
            },
            key: key.key,
            own: key.prefix,
            count_local,
            owner,
            listeners: 0,
            loan: KeyLoan::zero(),
            facts: FilterFacts::zero(),
            schema,
            matching: Cell::new(false),
            verdict: Cell::new(None),
            links: Cell::new(links),
            #[cfg(feature = "publish-statements")]
            node: Cell::new(None),
            #[cfg(feature = "alloc")]
            plain: Cell::new(None),
            #[cfg(all(feature = "alloc", feature = "codec-push"))]
            planned: Cell::new(None),
        });
        // A filter's row holds one declaration at most, the one its key is named by (its own is
        // that one, or none), so its refusal took no hold before the one refused and keeps none.
        let declared = declared.map_err(|refused| {
            debug_assert_eq!(refused.kept, (None, None), "a filter holds one declaration");
            refused.why
        })?;
        self.declared_epoch = self.declared_epoch.wrapping_add(1);
        Ok(declared)
    }

    /// Undeclare the write filter `handle` names, and every matching listener declared on it:
    /// `each` is handed each listener's handle and its removal, the row when no call of it runs,
    /// else [`Removal::AfterCalls`], when the call that ends last lets it go
    /// ([`Self::release_matching_listener`]). The row's hold of the declaration its key is named
    /// by goes to the caller ([`FilterUnwatched::held`]); the row itself is dropped where it lies.
    pub fn undeclare_write_filter(
        &mut self,
        handle: WriteFilterHandle,
        mut each: impl FnMut(MatchingListenerHandle, Removal<Matching<F>>),
    ) -> Option<FilterUnwatched> {
        self.kept_write_filter(handle)?;
        let mut cursor = 0usize;
        while let Some((listener, owned)) = self
            .kept_matching()
            .and_then(|matching| matching.next_from(&mut cursor))
            .map(|(listener, row)| (listener, row.filter == handle))
        {
            if owned {
                if let Some(removal) = self.retire_matching_listener(listener) {
                    each(listener, removal);
                }
            }
        }
        self.discard_write_filter(handle)
    }

    /// Undeclare the write filter `handle` names, of whose listeners none is left: its row
    /// dropped where it lies, and the row's hold of the declaration its key is named by handed to
    /// the caller ([`FilterUnwatched::held`]).
    fn discard_write_filter(&mut self, handle: WriteFilterHandle) -> Option<FilterUnwatched> {
        let (interest_final, spent, own) = {
            let row = self.kept_write_filter(handle)?;
            let interest_final = match row.named {
                FilterName::Asks(held) => Some(held.id),
                FilterName::Spent(_) | FilterName::Quiet => None,
            };
            (interest_final, row.named.spent(), row.own)
        };
        // Its key is the arena's and its drop no program's, so it goes where it lies, with no copy
        // of the row moved out to be dropped by the caller under the same lock.
        self.kept_write_filters_mut()?.discard(handle)?;
        self.declared_epoch = self.declared_epoch.wrapping_add(1);
        Some(FilterUnwatched {
            interest_final,
            spent,
            held: own,
        })
    }

    /// [`Self::undeclare_write_filter`] handing no caller the listeners it lets go of: one body
    /// for every caller that takes none, where each passed a closure of its own and so held a
    /// copy of the walk over the listeners.
    #[inline(never)]
    pub fn undeclare_write_filter_quietly(
        &mut self,
        handle: WriteFilterHandle,
    ) -> Option<FilterUnwatched> {
        self.undeclare_write_filter(handle, |_, _| {})
    }

    /// Declare a matching listener on the write filter `filter`, whose kind, key and Interest it
    /// reads and with which it goes: it asks the peers nothing of its own, as zenoh-pico's
    /// listener is a callback of its entity's filter
    /// (`vendor/zenoh-pico/src/net/filtering.c` @ `_z_write_filter_ctx_add_callback`). It starts
    /// as not matching: the first [`Self::next_matching_change`] tells it otherwise where it
    /// matches. Refused with [`RegisterError::OwnerGone`] when `filter` names no filter, the
    /// callback handed back.
    pub fn declare_matching_listener(
        &mut self,
        filter: WriteFilterHandle,
        callback: F::Matching,
    ) -> Result<MatchingListenerHandle, Refused<F::Matching>> {
        if self
            .kept_write_filters()
            .and_then(|filters| filters.get(filter))
            .is_none()
        {
            return Err(Refused::new(RegisterError::OwnerGone, callback));
        }
        self.attach_listener(MatchingRow::on(filter, callback))
    }

    /// Put `row` in the matching listeners' table, counted on its filter's row.
    fn attach_listener(
        &mut self,
        row: Matching<F>,
    ) -> Result<MatchingListenerHandle, Refused<F::Matching>> {
        let filter = row.filter;
        let handle = self.insert_matching_listener(row)?;
        if let Some(row) = self.kept_write_filter_mut(filter) {
            row.listeners = row.listeners.saturating_add(1);
        }
        Ok(handle)
    }

    /// Declare a matching listener of what `plane` counts on `key`, with no entity's write filter:
    /// it owns a filter of its own, whose Interest names `key` whole ([`InterestName::whole`]),
    /// whatever is open on the same key and kind, and starts as not matching, as one on a filter
    /// does. Refused, the callback handed back and nothing held, when its table or the key
    /// listeners' filters have no room, the key arena none for its key, or no id is left for its
    /// Interest. Only a build that keeps such listeners has it (`key-matching-listener`).
    #[cfg(feature = "key-matching-listener")]
    pub fn declare_matching_listener_on(
        &mut self,
        plane: Plane,
        key: &str,
        count_local: bool,
        callback: F::Matching,
    ) -> Result<Watching<kind::MatchingListener>, Refused<F::Matching>> {
        self.declare_key_listener(plane, key, count_local, true, callback)
    }

    /// Declare a matching listener of what `plane` counts on `key` among the session's own
    /// entities alone, whatever their origin ([`Self::local_matches`]), with `count_local`, and of
    /// nothing without it: it owns a filter of its own that holds no Interest and counts no peer's
    /// declaration, as zenoh's status of an entity
    /// that sends to its own session alone reads that session's subscribers and queryables
    /// (`zenoh/src/api/session.rs` @ `fn matching_status_local(`). It starts as not matching, as
    /// [`Self::declare_matching_listener_on`]'s does, and is refused as that one is, but for an id,
    /// which it takes none of.
    #[cfg(feature = "key-matching-listener")]
    pub fn declare_local_matching_listener_on(
        &mut self,
        plane: Plane,
        key: &str,
        count_local: bool,
        callback: F::Matching,
    ) -> Result<Watching<kind::MatchingListener>, Refused<F::Matching>> {
        self.declare_key_listener(plane, key, count_local, false, callback)
    }

    /// The body of both listeners on a key: one that counts the peers (`peers`) asks them by an
    /// Interest of its own; one that does not asks nothing.
    #[cfg(feature = "key-matching-listener")]
    fn declare_key_listener(
        &mut self,
        plane: Plane,
        key: &str,
        count_local: bool,
        peers: bool,
        callback: F::Matching,
    ) -> Result<Watching<kind::MatchingListener>, Refused<F::Matching>> {
        if !self
            .matching_table()
            .is_some_and(|matching| !matching.is_full())
        {
            return Err(Refused::new(RegisterError::TableFull, callback));
        }
        let filter = match self.declare_filter(
            plane,
            key,
            count_local,
            peers.then(|| InterestName::whole(key)),
            None,
            FilterOwner::KeyListener { peers },
        ) {
            Ok(filter) => filter,
            Err(why) => return Err(Refused::new(why, callback)),
        };
        match self.attach_listener(MatchingRow {
            owns_filter: true,
            ..MatchingRow::on(filter.handle, callback)
        }) {
            Ok(handle) => Ok(Watching {
                handle,
                interest: filter.interest,
            }),
            Err(refused) => {
                let _ = self.discard_write_filter(filter.handle);
                Err(refused)
            }
        }
    }

    /// Put `row` in the matching listeners' table.
    fn insert_matching_listener(
        &mut self,
        row: Matching<F>,
    ) -> Result<MatchingListenerHandle, Refused<F::Matching>> {
        // Tables that keep write filters keep their listeners.
        let lend = self.matching_lend();
        let Some(matching) =
            <F::FilterPresence as Presence>::get_mut::<MatchingListeners<F, P>>(&mut self.matching)
        else {
            return Err(Refused::new(RegisterError::TableFull, row.callback));
        };
        matching
            .lend_for_insert(lend)
            .insert(row)
            .map_err(|CapacityFull(row)| Refused::new(RegisterError::TableFull, row.callback))
    }

    /// The write filter whose Interest ends when `what` goes, read while it stands: the filter
    /// named, or the one a listener declared on a key owns. `None` for a listener on an entity's
    /// filter, which ends none, and for a row that stands no more.
    pub fn ending_filter(&self, what: WatchedRow) -> Option<WriteFilterHandle> {
        match what {
            // A filter a listener is declared on stands while the unwatch takes the listener.
            WatchedRow::Filter(handle) => (self.kept_write_filter(handle).is_some()
                && self.listener_on(handle).is_none())
            .then_some(handle),
            WatchedRow::Listener(handle) => {
                let row = self.kept_matching_listener(handle)?;
                row.owns_filter().then_some(row.filter)
            }
        }
    }

    /// Undeclare the write filter or the matching listener `what` names, as its own undeclaration
    /// does ([`Self::undeclare_write_filter`], [`Self::undeclare_matching_listener`]): one answer
    /// for both, so one body ends either. A filter's unwatch takes the listeners declared on it
    /// first, one a call, each handed back as its own unwatch hands it, so its callback is let go
    /// of by the caller, and the filter once none is left, which hands back no row of its own, its
    /// row dropped where it lies; a listener's filter holds no declaration of its key.
    pub fn unwatch(&mut self, what: WatchedRow) -> Option<Unwatched<Matching<F>>> {
        let listener = match what {
            WatchedRow::Listener(handle) => handle,
            WatchedRow::Filter(handle) => match self.listener_on(handle) {
                Some(listener) => listener,
                None => {
                    return self.discard_write_filter(handle).map(|gone| Unwatched {
                        row: None,
                        listener: None,
                        interest_final: gone.interest_final,
                        spent: gone.spent,
                        held: gone.held,
                    });
                }
            },
        };
        self.undeclare_matching_listener(listener)
    }

    /// A matching listener declared on the write filter `filter`, the first its table holds;
    /// none for a filter whose row counts none, or that the tables do not hold.
    fn listener_on(&self, filter: WriteFilterHandle) -> Option<MatchingListenerHandle> {
        if self.kept_write_filter(filter)?.listeners == 0 {
            return None;
        }
        self.kept_matching()?
            .iter()
            .find(|(_, row)| row.filter == filter)
            .map(|(handle, _)| handle)
    }

    /// Undeclare the matching listener `handle` names: its row when no call of it runs, else none,
    /// when the call that ends last lets it go ([`Self::release_matching_listener`]). An entity's
    /// filter stays; the filter one declared on a key owns goes with it, and the id of its
    /// Interest is handed back, whose Final goes on the wire.
    pub fn undeclare_matching_listener(
        &mut self,
        handle: MatchingListenerHandle,
    ) -> Option<Unwatched<Matching<F>>> {
        let (filter, owns_filter) = {
            let row = self.kept_matching_listener(handle)?;
            (row.filter, row.owns_filter())
        };
        let removal = self.retire_matching_listener(handle)?;
        // The filter it owns counts no other listener.
        let gone = if owns_filter {
            self.discard_write_filter(filter)
        } else {
            None
        };
        // A filter declared on a key holds no declaration of it.
        Some(Unwatched {
            row: removal.taken(),
            listener: Some(handle),
            interest_final: gone.and_then(|gone| gone.interest_final),
            spent: gone.and_then(|gone| gone.spent),
            held: None,
        })
    }

    /// Retire the matching listener `handle` names: it leaves every lookup and no call of it
    /// begins, and its filter counts it no more.
    fn retire_matching_listener(
        &mut self,
        handle: MatchingListenerHandle,
    ) -> Option<Removal<Matching<F>>> {
        let mut entry = self.kept_matching_mut()?.into_entry(handle)?;
        let filter = entry.get()?.filter;
        if !(entry.get()?.callback.retire() || entry.pin()) {
            return None;
        }
        let removal = entry.remove()?;
        if let Some(row) = self.kept_write_filter_mut(filter) {
            row.listeners = row.listeners.saturating_sub(1);
        }
        Some(removal)
    }

    /// A count that moves after every row of the one table of entities or of the write filters is
    /// declared or undeclared: an answer read off the session's own entities, or off which filters
    /// it holds, holds for as long as this reads what it read when the answer was taken, as one
    /// read off the peers holds for [`PeerDeclarations::written`].
    pub fn declared_epoch(&self) -> u64 {
        self.declared_epoch
    }

    /// Whether the session's own entities of `plane` that hear what the session itself sends
    /// reach `key`.
    // Out of line: a write filter's answer and the matching listeners' walk both read it, and each
    // would carry a copy of the walks over the subscribers and the queryables.
    #[inline(never)]
    pub fn local_declares(&self, plane: Plane, key: &str) -> bool {
        match plane {
            Plane::Subscribers => self.subscribers().iter().any(|(_, row)| {
                row.callback.samples().is_some()
                    && row.origin.allows_local()
                    && keyexpr_intersects(text(&row.key.key), key)
            }),
            // Tables that keep no queryable walk none.
            Plane::Queryables { complete_required } => {
                Self::QUERYABLE_ROWS
                    && self.queryables().iter().any(|(_, row)| {
                        row.origin.allows_local()
                            && answers(text(&row.key.key), row.complete, key, complete_required)
                    })
            }
        }
    }

    /// Whether the session's own entities of `plane` reach `key`, whatever their origin, as
    /// zenoh's matching status counts its own session's (`zenoh/src/api/session.rs` @
    /// `fn matching_status_local(`): a subscriber whose key meets `key`, a queryable as
    /// [`answers`] reads it. [`Self::local_declares`] counts only those that hear what the
    /// session itself sends, which is what a write reads to know whether it is delivered.
    #[cfg(feature = "key-matching-listener")]
    pub fn local_matches(&self, plane: Plane, key: &str) -> bool {
        match plane {
            Plane::Subscribers => self.subscribers().iter().any(|(_, row)| {
                row.callback.samples().is_some() && keyexpr_intersects(text(&row.key.key), key)
            }),
            // Tables that keep no queryable walk none.
            Plane::Queryables { complete_required } => {
                Self::QUERYABLE_ROWS
                    && self.queryables().iter().any(|(_, row)| {
                        answers(text(&row.key.key), row.complete, key, complete_required)
                    })
            }
        }
    }

    /// Whether what `plane` counts on `key` is declared: by a peer, or with `count_local` by
    /// the session itself.
    pub fn matches(
        &self,
        plane: Plane,
        key: &str,
        count_local: bool,
        peers: &impl PeerDeclarations,
    ) -> bool {
        (count_local && self.local_declares(plane, key)) || peers.declares(plane, key)
    }

    /// Whether the write filter `handle` names lets a put or a get through: what the peers
    /// answered is kept until their tables change ([`PeerDeclarations::written`]).
    pub fn write_filter_open(
        &self,
        handle: WriteFilterHandle,
        peers: &impl PeerDeclarations,
    ) -> Option<bool> {
        let row = self.kept_write_filter(handle)?;
        Some(self.write_filter_row_open(row, peers))
    }

    /// [`Self::write_filter_open`] of a filter whose row the caller holds already: a write that
    /// reads the row for its plain way too looks it up once, and the read of its listeners' verdict
    /// is this answer too ([`Self::next_matching_change`]), as zenoh-pico's listeners read
    /// their filter's state
    /// (`vendor/zenoh-pico/src/net/filtering.c` @ `_z_write_filter_ctx_update_state`).
    // Not held out of line: in line at each reader the peers' reads keep the face table's type,
    // where out of line they go through its trait object and the build keeps the table's vtable.
    pub fn write_filter_row_open(
        &self,
        row: &WriteFilterRow<P::Key>,
        peers: &impl PeerDeclarations,
    ) -> bool {
        let key = text(&row.key);
        let node = row.node();
        // A write addressed to one node reaches none of the session's own subscribers.
        if node.is_none() && row.count_local && self.local_declares(row.plane, key) {
            return true;
        }
        let written = peers.written();
        match row.verdict.get() {
            Some((at, verdict)) if at == written => verdict,
            _ => {
                let verdict = match &node {
                    Some(node) => peers.declares_at(row.plane, key, node.as_slice()),
                    None => peers.declares(row.plane, key),
                };
                row.verdict.set(Some((written, verdict)));
                verdict
            }
        }
    }

    /// Let go of one hold of the declaration in `row` when it is not the last: `false`, taking
    /// nothing, when it is the last, or the row holds no declaration at `row`'s generation. The
    /// last is let go of by the table, under the session's lock
    /// ([`SessionTables::undeclare_keyexpr`]), which removes the row: a count that reached none
    /// here would leave a row no one removes.
    pub fn release_shared(&self, row: KeyexprHandle) -> bool {
        let generation = Self::generation_of(row);
        let mut now = self.0.load(core::sync::atomic::Ordering::Relaxed);
        loop {
            if Self::generation_in(now) != generation || Self::holds_of(now) <= 1 {
                return false;
            }
            match self.0.compare_exchange_weak(
                now,
                now.wrapping_sub(1),
                core::sync::atomic::Ordering::AcqRel,
                core::sync::atomic::Ordering::Relaxed,
            ) {
                Ok(_) => return true,
                Err(seen) => now = seen,
            }
        }
    }

    /// Let go of one hold, for the table that holds the row: `true` when it was the last, and the
    /// row is to go. A count of none, which a row the table still holds never has, lets go of
    /// nothing.
    fn release(&self) -> bool {
        let mut now = self.0.load(core::sync::atomic::Ordering::Relaxed);
        loop {
            let holds = Self::holds_of(now);
            if holds == 0 {
                return false;
            }
            match self.0.compare_exchange_weak(
                now,
                now.wrapping_sub(1),
                core::sync::atomic::Ordering::AcqRel,
                core::sync::atomic::Ordering::Relaxed,
            ) {
                Ok(_) => return holds == 1,
                Err(seen) => now = seen,
            }
        }
    }
}

/// How many words of an entity's row the ABI that declared it keeps ([`KeyLoan`]): the four of the
/// loan of the entity's key the ABI hands out a pointer to, and the two of the address of the
/// session's engine, which no column of the row holds (the row is of the tables, not of an engine,
/// and an engine reached as a trait object is named by two words). The row the words lie in is
/// their address's in the one table of entities ([`SessionTables::entity_of_key_loan`]), so they
/// do not name it; what else the loan names is read from the row's own columns where they lie: the
/// key's text, and the declaration it is lent with ([`EntityKey`]'s).
pub const KEY_LOAN_WORDS: usize = 6;

/// What the ABI that declared an entity keeps of it in the entity's row, written once by that ABI
/// as the entity is declared and read by it where it lies while the row stands: the loan of the
/// entity's key a door hands out a pointer to, and what the loan names its session and its
/// declaration by. The core neither reads nor writes these words, but zeroes them when the row is
/// put; they stand at one address while the row does, since a row of the slot map never moves.
#[repr(transparent)]
pub struct KeyLoan(core::cell::UnsafeCell<[usize; KEY_LOAN_WORDS]>);

impl KeyLoan {
    /// No loan written yet: every word zero. What an engine that keeps its entities' records apart
    /// from these tables puts in each record of a kind with a key a door lends.
    pub const fn zero() -> Self {
        Self(core::cell::UnsafeCell::new([0; KEY_LOAN_WORDS]))
    }

    /// The words, where they lie.
    pub fn words(&self) -> core::ptr::NonNull<[usize; KEY_LOAN_WORDS]> {
        // SAFETY: an `UnsafeCell`'s pointer is never null.
        unsafe { core::ptr::NonNull::new_unchecked(self.0.get()) }
    }
}

impl core::fmt::Debug for KeyLoan {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // The words are the ABI's, written through their pointer: nothing of them is read here.
        f.write_str("KeyLoan")
    }
}

/// How many words a write filter's row keeps of its entity's facts for the ABI that declared it
/// ([`FilterFacts`]).
pub const FILTER_FACTS_WORDS: usize = 1;

/// The facts of a write filter's entity its declaring ABI keeps in the filter's row, as plain
/// words: what each write of the entity is sent with (a publisher's QoS and the encoding it was
/// declared with), written once as the entity is declared and read where they lie while the row
/// stands, so the ABI keeps no record of the entity of its own. The core neither reads nor writes
/// them, but zeroes them when the row is put; they hold nothing to let go of.
#[repr(transparent)]
pub struct FilterFacts(core::cell::UnsafeCell<[usize; FILTER_FACTS_WORDS]>);

impl FilterFacts {
    /// No fact written yet: every word zero.
    pub const fn zero() -> Self {
        Self(core::cell::UnsafeCell::new([0; FILTER_FACTS_WORDS]))
    }

    /// The words, where they lie.
    pub fn words(&self) -> core::ptr::NonNull<[usize; FILTER_FACTS_WORDS]> {
        // SAFETY: an `UnsafeCell`'s pointer is never null.
        unsafe { core::ptr::NonNull::new_unchecked(self.0.get()) }
    }
}

impl core::fmt::Debug for FilterFacts {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // The words are the ABI's, written through their pointer: nothing of them is read here.
        f.write_str("FilterFacts")
    }
}

/// A row of the one table of entities: a subscriber of the session's, a liveliness subscriber, a
/// liveliness token or a queryable, its kind its callback's variant ([`Listener`]). A liveliness
/// subscriber's entity id is its Interest's.
#[derive(Debug)]
pub struct SubscriberRow<Key, Cb> {
    id: EntityId,
    key: EntityKey<Key>,
    /// What [`KeyFacts`] reads of the key, read once at the declaration so that a sample or a
    /// query matched against it does not scan the key again.
    facts: KeyFacts,
    origin: Locality,
    /// A queryable's: whether it answers for its whole key.
    complete: bool,
    /// A liveliness subscriber's: whether it asked for the tokens alive when it was declared. A
    /// queryable's: whether it answers for a history cache, which the rows kept for caches count.
    history: bool,
    /// Set by the responder's `Declare(DeclFinal)` that ends a liveliness subscriber's history. A
    /// cell, so the mark is set through a shared row, which a row whose calls read it in place is
    /// only ever reached by.
    history_complete: Cell<bool>,
    /// What the ABI that declared the entity keeps of it ([`KeyLoan`]).
    loan: KeyLoan,
    /// The links its entity hears, answers and is told through ([`RowLinks::admits`]): every link
    /// unless the entity was declared on a set (`link-sets`).
    links: RowLinks,
    callback: Cb,
}

impl<Key, Cb> SubscriberRow<Key, Cb> {
    /// Its entity id.
    pub fn id(&self) -> EntityId {
        self.id
    }

    /// The links its entity hears, answers and is told through.
    pub fn links(&self) -> RowLinks {
        self.links
    }

    /// Its key.
    pub fn key(&self) -> &EntityKey<Key> {
        &self.key
    }

    /// The origins of the samples it hears, or of the queries it answers.
    pub fn origin(&self) -> Locality {
        self.origin
    }

    /// Whether it answers for its whole key: a queryable's that said so, no other kind's.
    pub fn complete(&self) -> bool {
        self.complete
    }

    /// Its callback.
    pub fn callback(&self) -> &Cb {
        &self.callback
    }

    /// Its callback, the row let go of.
    pub fn into_callback(self) -> Cb {
        self.callback
    }
}

impl<Key, S, L, T, Q> SubscriberRow<Key, Listener<S, L, T, Q>> {
    /// The row read as a liveliness subscriber's; `None` for a subscriber's.
    pub fn liveliness(&self) -> Option<LivelinessSubscriberRow<'_, Key, L>> {
        let callback = self.callback.tokens()?;
        Some(LivelinessSubscriberRow {
            id: self.id,
            key: &self.key,
            history: self.history,
            history_complete: &self.history_complete,
            links: self.links,
            callback,
        })
    }
}

/// A liveliness subscriber of the session's, read off its row of the subscribers' one table
/// ([`SubscriberRow::liveliness`]): its entity id is its Interest's.
#[derive(Debug)]
pub struct LivelinessSubscriberRow<'a, Key, Cb> {
    id: EntityId,
    key: &'a EntityKey<Key>,
    history: bool,
    history_complete: &'a Cell<bool>,
    links: RowLinks,
    callback: &'a Cb,
}

impl<'a, Key, Cb> LivelinessSubscriberRow<'a, Key, Cb> {
    /// Its entity id, which its Interest carries.
    pub fn id(&self) -> EntityId {
        self.id
    }

    /// Its key.
    pub fn key(&self) -> &'a EntityKey<Key> {
        self.key
    }

    /// Whether it asked for the tokens alive when it was declared.
    pub fn history(&self) -> bool {
        self.history
    }

    /// The links its Interest is asked on and its tokens are heard through.
    pub fn links(&self) -> RowLinks {
        self.links
    }

    /// Whether it asked for the tokens alive when it was declared and the responder has ended
    /// that history.
    pub fn history_complete(&self) -> bool {
        self.history && self.history_complete.get()
    }

    /// Its callback.
    pub fn callback(&self) -> &'a Cb {
        self.callback
    }
}

/// The Interest a write filter holds open, kept in the filter's row: the filter is its one holder,
/// as zenoh-pico's filter context keeps its Interest's id, so the Interest's key and kind are the
/// filter's own and the row keeps only what the Interest adds to them.
#[derive(Clone, Copy, Debug)]
struct HeldInterest {
    id: EntityId,
    mapping_id: ExprId,
    aggregate: bool,
    /// Where in the filter's key the rest of the key the Interest names lies, as a start and a
    /// length, so the row keeps no copy of it; `None` for no rest.
    suffix: Option<(u16, u16)>,
}

/// What names a write filter on the wire, kept in its row ([`FilterNumber`] at its declaration):
/// the id a filter spent is the one the session's groups are asked by, so its row keeps it until
/// the filter goes, whether or not the peers were asked an Interest by it.
#[derive(Clone, Copy, Debug)]
enum FilterName {
    /// The Interest it asks the peers, numbered by the id it spent.
    Asks(HeldInterest),
    /// No Interest, and the id it spent all the same.
    Spent(EntityId),
    /// No Interest and no id.
    Quiet,
}

impl FilterName {
    /// The id the filter spent, `None` for one that spent none.
    fn spent(self) -> Option<EntityId> {
        match self {
            Self::Asks(held) => Some(held.id),
            Self::Spent(id) => Some(id),
            Self::Quiet => None,
        }
    }
}

/// The Interest a write filter holds open, read off its row ([`WriteFilterRow::interest`]): what
/// a link is asked, borrowed from the row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilterInterest<'a> {
    /// The id the Interest carries.
    pub id: EntityId,
    /// What it asks about: what the filter counts.
    pub kind: InterestKind,
    /// The key it asks about: the filter's.
    pub key: &'a str,
    /// The key expression declaration it names its key by, `0` for none.
    pub mapping_id: ExprId,
    /// Whether it asks the peer for aggregated answers.
    pub aggregate: bool,
    /// The rest of the key it names after its declaration: the whole key when it names none.
    pub suffix: Option<&'a str>,
}

/// How an Interest names its key on the wire: a key expression declaration of the session and the
/// rest of the key after it, or the whole key with `mapping_id` `0`, and whether it asks the peer
/// for aggregated answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InterestName<'a> {
    /// The declaration, `0` for none.
    pub mapping_id: ExprId,
    /// What follows the declaration's key; the whole key when `mapping_id` is `0`.
    pub suffix: Option<&'a str>,
    /// Ask the peer to answer aggregated.
    pub aggregate: bool,
}

impl<'a> InterestName<'a> {
    /// `key` whole, by no declaration, not aggregated: how a matching listener asks.
    pub fn whole(key: &'a str) -> Self {
        Self {
            mapping_id: 0,
            suffix: Some(key),
            aggregate: false,
        }
    }
}

/// How the row of a write filter on `key` keeps the `name` of its Interest: its declaration, whether it aggregates, and
/// where in `key` its rest lies, read there rather than copied. A rest is the tail of the key it
/// names, so it is found at the end of `key`, else anywhere in it; one found nowhere is named as
/// `key` whole by no declaration, the same key. `None` for a key too long to be told by a range.
// Inlined into its one caller, the write filter's admission: out of line it adds a call and a
// frame of its own to the bytes it was inlined as there.
#[inline(always)]
fn kept_name(key: &str, name: InterestName<'_>) -> Option<KeptName> {
    let range = |at: usize, len: usize| Some((u16::try_from(at).ok()?, u16::try_from(len).ok()?));
    let kept = |mapping_id, suffix| KeptName {
        mapping_id,
        aggregate: name.aggregate,
        suffix,
    };
    let Some(rest) = name.suffix else {
        return Some(kept(name.mapping_id, None));
    };
    // Searched as bytes: a text search brings the pattern searcher and the panic formatting of a
    // text slice into every image that holds an Interest. A rest is whole UTF-8, so the place it
    // starts at is a character boundary of `key`.
    let (bytes, wanted) = (key.as_bytes(), rest.as_bytes());
    let tail = key
        .len()
        .checked_sub(rest.len())
        .filter(|_| bytes.ends_with(wanted));
    let inside =
        || (0..key.len()).find(|&at| bytes.get(at..).is_some_and(|from| from.starts_with(wanted)));
    match tail.or_else(inside) {
        Some(at) => Some(kept(name.mapping_id, Some(range(at, rest.len())?))),
        None => Some(kept(0, Some(range(0, key.len())?))),
    }
}

/// An [`InterestName`] as the row of its write filter keeps it ([`kept_name`]).
struct KeptName {
    mapping_id: ExprId,
    aggregate: bool,
    /// Where in the key the rest lies, as a start and a length; `None` for no rest.
    suffix: Option<(u16, u16)>,
}

/// A publisher's or a querier's write filter: whether a put or a get is sent at all.
#[derive(Debug)]
pub struct WriteFilterRow<Key: KeyBacking> {
    plane: Plane,
    /// What names it on the wire: the Interest it holds, or the id it spent asking the peers
    /// nothing, or nothing.
    named: FilterName,
    key: Key,
    /// The declaration the entity's key is named by, which the row holds as an entity's row holds
    /// its own ([`EntityKey::named`]), so the entity keeps no hold of its key; `None` for none.
    own: Option<KeyexprHandle>,
    count_local: bool,
    /// Who it is declared for: an entity, or a matching listener declared on a key, which owns it,
    /// counts apart from the publishers' and the queriers' bounds, and takes it with it.
    owner: FilterOwner,
    /// How many matching listeners are declared on it: its status is read for them alone.
    listeners: u16,
    /// The words its entity's ABI keeps the loan of the entity's key in ([`KeyLoan`]): zero until
    /// that ABI writes them, and at one address while the row stands.
    loan: KeyLoan,
    /// The facts its entity's ABI keeps of the entity ([`FilterFacts`]).
    facts: FilterFacts,
    /// The schema of the encoding its entity was declared with, kept as given where the session
    /// keeps its keys, with the row and let go of with it: bytes no one reads as text. `None`
    /// for an entity declared with none; an empty schema is kept as no bytes.
    schema: Option<<Key as KeyBacking>::Bytes>,
    /// Whether it matched when it was last read for its listeners (zenoh-pico's
    /// `ctx->state != WRITE_FILTER_ACTIVE`): each listener told otherwise is owed the change.
    matching: Cell<bool>,
    /// What the peers answered, with the count of [`PeerDeclarations::written`] it was read at.
    verdict: Cell<Option<(u64, bool)>>,
    /// The links a write of its entity that states no set of its own is sent on (a publisher's
    /// set, `entity-link-restriction`): every link until its entity's ABI limits it
    /// ([`SessionTables::limit_write_filter_links`]).
    links: Cell<RowLinks>,
    /// The one node every write of its entity is addressed to (a publisher declared for one
    /// node), whose face's peer alone its answer and its listeners count
    /// ([`SessionTables::address_write_filter`]); `None` for every node.
    #[cfg(feature = "publish-statements")]
    node: Cell<Option<SessionZid>>,
    /// How a write of the filter's entity that brings nothing of its own is sent the plain way,
    /// stated by that entity ([`SessionTables::keep_write_filter_plain`]); `None` sends it the
    /// general way.
    #[cfg(feature = "alloc")]
    plain: Cell<Option<PlainWay>>,
    /// The sender's epoch at which the plain way was found written from its head on every link
    /// ([`Self::keep_plan`]): a put at the same epoch is written from it with nothing asked again.
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    planned: Cell<Option<u64>>,
}

/// Who a write filter is declared for. A build that keeps no matching listener declared on a key
/// (`key-matching-listener`) has the entity alone, so a filter's row keeps no column for it and
/// no bound or undeclaration of such a listener's filter is linked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FilterOwner {
    /// A publisher or a querier.
    Entity,
    /// A matching listener declared on a key, with no entity's filter to judge through: one that
    /// counts what the peers declare (`peers`), or the session's own entities alone, which asks
    /// the peers nothing.
    #[cfg(feature = "key-matching-listener")]
    KeyListener { peers: bool },
}

impl FilterOwner {
    /// Whether a filter of `self`'s and one of `other`'s are held to the same bound: an entity's
    /// to the entities', every key listener's to the key listeners', whatever it counts.
    fn bound_with(self, other: Self) -> bool {
        match (self, other) {
            (Self::Entity, Self::Entity) => true,
            #[cfg(feature = "key-matching-listener")]
            (Self::KeyListener { .. }, Self::KeyListener { .. }) => true,
            #[cfg(feature = "key-matching-listener")]
            _ => false,
        }
    }
}

/// What numbers a write filter on the wire, as its admission takes an id for it or none.
#[derive(Clone, Copy)]
enum FilterNumber<'a> {
    /// The Interest it asks the peers, named so and numbered by the id the filter takes.
    Asks(InterestName<'a>),
    /// No Interest, and an id spent all the same, as zenoh-pico's `_z_add_interest` takes one
    /// before it decides whether to send: an entity's filter, which the session's groups are
    /// asked for their members' declarations by.
    Spends,
    /// No Interest and no id: nothing names the filter on the wire.
    Quiet,
}

/// How a write of a write filter's entity that brings nothing of its own is sent the plain way:
/// the facts it is sent from and the head they write. The declaration that names the entity's key
/// is not kept here: the entity names it on every write (its wire key), and the row holds it
/// (`WriteFilterRow::own`).
#[cfg(feature = "alloc")]
#[derive(Clone, Copy, Debug)]
pub struct PlainWay {
    /// The facts the Put is sent from.
    pub params: crate::publish_options::PlainPutParams,
    /// The Put's bytes up to its payload's length, written once here for the declaration that
    /// names the entity's key and the QoS: `None` for a key no declaration names by an id.
    #[cfg(feature = "codec-push")]
    pub head: Option<crate::lent_push::PutHead>,
}

/// A plain put of a write filter's way as its plan holds it ([`WriteFilterRow::planned_put`]):
/// the filter's key named by the head's declaration alone, the head and the facts it is sent from.
/// Made by the row alone, from a plan it checked, so no holder pairs a key with a head of its own.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
#[derive(Clone, Copy, Debug)]
pub struct PlannedPut<'r> {
    key: crate::named_key::NamedKey<'r>,
    head: crate::lent_push::PutHead,
    params: crate::publish_options::PlainPutParams,
}

#[cfg(all(feature = "alloc", feature = "codec-push"))]
impl<'r> PlannedPut<'r> {
    /// The filter's key, named by the declaration the head was written for, on the text the
    /// sender gave ([`WriteFilterRow::planned_put`]).
    pub fn key(&self) -> crate::named_key::NamedKey<'r> {
        self.key
    }

    /// The Put's head.
    pub fn head(&self) -> crate::lent_push::PutHead {
        self.head
    }

    /// The facts the Put is sent from.
    pub fn params(&self) -> crate::publish_options::PlainPutParams {
        self.params
    }
}

/// A key expression declaration as its holder names it: the id the wire names it by, `0` for
/// none, and the row of the session's tables the holder found it at, `None` for a holder that
/// knows only the id. A row is read in place while it still holds the id
/// ([`SessionTables::keyexpr_at`]), so a holder that kept one never searches the declarations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyexprRef {
    /// The id the wire names the declaration by.
    pub id: ExprId,
    /// The row the holder found it at.
    pub row: Option<KeyexprHandle>,
}

impl KeyexprRef {
    /// The declaration `id` names, at no row known.
    pub const fn by_id(id: ExprId) -> Self {
        Self { id, row: None }
    }
}

impl<Key: KeyBacking> WriteFilterRow<Key> {
    /// What it counts.
    pub fn plane(&self) -> Plane {
        self.plane
    }

    /// The Interest it holds, `None` when it asks the peers nothing.
    pub fn interest(&self) -> Option<FilterInterest<'_>> {
        let FilterName::Asks(held) = self.named else {
            return None;
        };
        let key = self.key.as_str();
        Some(FilterInterest {
            id: held.id,
            kind: self.plane.interest_kind(),
            key,
            mapping_id: held.mapping_id,
            aggregate: held.aggregate,
            suffix: held.suffix.and_then(|(at, len)| {
                let at = usize::from(at);
                key.get(at..at.checked_add(usize::from(len))?)
            }),
        })
    }

    /// The key it filters on.
    pub fn key(&self) -> &str {
        self.key.as_str()
    }

    /// The key it filters on as its row lends it, with the declaration the row holds that the key
    /// is named by ([`RowKey`]): what a program asking for the entity's key is lent.
    pub fn lent_key(&self) -> RowKey {
        self.row_key()
    }

    /// The words its entity's ABI keeps the loan of the entity's key in ([`KeyLoan`]), where
    /// they lie: zero until that ABI writes them, and at this address while the row stands.
    pub fn key_loan(&self) -> core::ptr::NonNull<[usize; KEY_LOAN_WORDS]> {
        self.loan.words()
    }

    /// The words its entity's ABI keeps the entity's facts in ([`FilterFacts`]), where they lie.
    pub fn facts(&self) -> core::ptr::NonNull<[usize; FILTER_FACTS_WORDS]> {
        self.facts.words()
    }

    /// The schema of the encoding its entity was declared with, its bytes as given; `None` for
    /// an entity declared with none.
    pub fn schema(&self) -> Option<&[u8]> {
        self.schema.as_ref().map(ByteBacking::as_bytes)
    }

    /// The declaration the row holds that its key is named by, `None` when it holds none: what a
    /// program asking for the entity's key is lent beside the key's text.
    pub fn own(&self) -> Option<KeyexprHandle> {
        self.own
    }

    /// The id the filter of an entity spent, by which the session's groups are asked for their
    /// members' declarations on its plane and key; `None` for a filter that spent none, and for
    /// a matching listener's own filter, which asks no group.
    pub fn group_ask_id(&self) -> Option<EntityId> {
        match self.owner {
            FilterOwner::Entity => self.named.spent(),
            #[cfg(feature = "key-matching-listener")]
            FilterOwner::KeyListener { .. } => None,
        }
    }

    /// The links a write of its entity that states no set of its own is sent on: every link for an
    /// entity its ABI limited to none.
    pub fn links(&self) -> RowLinks {
        self.links.get()
    }

    /// The one node every write of its entity is addressed to, `None` for every node: always
    /// `None` in a build without `publish-statements`, where no filter is addressed.
    pub fn node(&self) -> Option<SessionZid> {
        #[cfg(feature = "publish-statements")]
        {
            self.node.get()
        }
        #[cfg(not(feature = "publish-statements"))]
        {
            None
        }
    }

    /// How a write that brings nothing of its own is sent the plain way, when its entity said.
    #[cfg(feature = "alloc")]
    pub fn plain(&self) -> Option<PlainWay> {
        self.plain.get()
    }

    /// Whether the session's own entities count.
    pub fn count_local(&self) -> bool {
        self.count_local
    }

    /// Whether it matched when it was last read for its listeners.
    pub fn matching(&self) -> bool {
        self.matching.get()
    }

    /// The put of the plain way on `key` as planned at `epoch`, while the plan stands there:
    /// `None` for a row planned at another epoch or never, which the sender plans again, and for a
    /// put on a key other than the row's, whose way the plan says nothing of. Its key is named on
    /// `key`, the text the sender holds itself, so a send made once the tables are let go of names
    /// the key as the plan does.
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    pub fn planned_put<'k>(&self, epoch: u64, key: &'k str) -> Option<PlannedPut<'k>> {
        if self.planned.get() != Some(epoch) {
            return None;
        }
        // By its place first: a publisher puts on the text its row lent it at its declaration,
        // so its bytes are compared only for a key the caller holds elsewhere.
        let own = self.key.as_str();
        let same = core::ptr::eq(key, own) || key == own;
        if !same {
            return None;
        }
        let way = self.plain.get()?;
        let head = way.head?;
        Some(PlannedPut {
            key: crate::named_key::NamedKey::by_head(key, &head)?,
            head,
            params: way.params,
        })
    }

    /// Plan the plain way at the sender's `epoch`, `named` being the key a put of the way was
    /// sent on as the session names it: kept when that is the filter's key named by the way's
    /// head's declaration alone, and dropped when it is the filter's key named otherwise. A put on
    /// another key says nothing of the way, so a plan standing for the filter's key stands on.
    /// The sender answers for the rest its epoch stands for (its links, and what the filter's
    /// answer and the put's way are read from). Whether the plan was kept.
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    pub fn keep_plan(&self, epoch: u64, named: crate::named_key::NamedKey<'_>) -> bool {
        if named.text() != self.key.as_str() {
            return false;
        }
        let holds = self
            .plain
            .get()
            .and_then(|way| way.head)
            .is_some_and(|head| head.names(named.wire()));
        self.planned.set(holds.then_some(epoch));
        holds
    }
}

/// A matching listener: a callback of a write filter, told when what the filter counts starts or
/// stops matching, and gone with it ([`SessionTables::undeclare_write_filter`]). One declared on a
/// key owns the filter it is declared on, which goes with it.
#[derive(Debug)]
pub struct MatchingRow<Cb> {
    filter: WriteFilterHandle,
    /// Whether it was declared on a key, and owns its filter: never in a build that keeps no such
    /// listener (`key-matching-listener`), whose rows keep no column for it.
    #[cfg(feature = "key-matching-listener")]
    owns_filter: bool,
    /// The status its callback was last handed: one apart from its filter's is owed to it
    /// ([`SessionTables::take_owed_matching`]), so a change and the change back before the first
    /// was handed owe it nothing.
    told: Cell<bool>,
    callback: Cb,
}

impl<Cb> MatchingRow<Cb> {
    /// A listener of `filter`, which does not own it, told nothing yet.
    fn on(filter: WriteFilterHandle, callback: Cb) -> Self {
        Self {
            filter,
            #[cfg(feature = "key-matching-listener")]
            owns_filter: false,
            told: Cell::new(false),
            callback,
        }
    }

    /// The write filter it is declared on.
    pub fn filter(&self) -> WriteFilterHandle {
        self.filter
    }

    /// Whether it was declared on a key, and owns its filter.
    pub fn owns_filter(&self) -> bool {
        #[cfg(feature = "key-matching-listener")]
        {
            self.owns_filter
        }
        #[cfg(not(feature = "key-matching-listener"))]
        {
            false
        }
    }

    /// Its callback.
    pub fn callback(&self) -> &Cb {
        &self.callback
    }

    /// Its callback, the row let go of.
    pub fn into_callback(self) -> Cb {
        self.callback
    }
}

/// A get the session waits on: the key its replies must intersect, how they are consolidated
/// over every leg, how many legs still owe their Final, when it ends unanswered, and whether it
/// ended. The request id its legs carry is its handle's ([`request_of`]), so the row keeps none.
#[derive(Debug)]
pub struct PendingGetRow<Key, Cb, L> {
    /// `None` for a get that takes a reply on any key (pico's `_anyke`).
    gate: Option<Key>,
    /// One mode for the get, whatever leg a reply comes by, as zenoh keeps the reception mode in
    /// the query's state.
    mode: crate::query_mode::ConsolidationMode,
    /// The legs that owe a Final, a group's member each, and the asker's own while it issues them.
    legs: u16,
    /// The faces those legs are owed by.
    owed: L,
    /// `u64::MAX` for a get that waits with no deadline.
    deadline: u64,
    end: GetEnd,
    /// How the get's caller is told that its deadline ended it: a byte of the room the deadline's
    /// alignment leaves beside the row's other small columns.
    told: crate::reply_sink::DeadlineTold,
    /// Which bound it counts against, where the table holds more than one kind.
    #[cfg(feature = "liveliness-get")]
    kind: GetKind,
    /// The replies it holds back, a chain of the rows of the tables' hold: a column of the gets'
    /// table, so a get let go of names the rows it hands back.
    #[cfg(feature = "storage-profile")]
    held: crate::reply_hold::HeldChain,
    callback: Cb,
}

/// Whether a pending get still takes replies. An ended get takes none, and its row stays until
/// the caller has handed out what it held and its end, and retires it
/// ([`SessionTables::retire_get`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GetEnd {
    /// Its legs still owe Finals, and its deadline has not passed.
    Standing,
    /// Every leg's Final came, or no leg is left to send one.
    Answered,
    /// Its deadline passed first: its callback is owed a timeout after what it held.
    TimedOut,
}

impl<Key: KeyBacking, Cb, L: crate::get_legs::LegColumn> PendingGetRow<Key, Cb, L> {
    /// Whether it is a query's, answered by Responses; a liveliness snapshot's is answered by
    /// tokens.
    pub fn is_query(&self) -> bool {
        self.is_of(GetKind::Query)
    }

    /// Whether it is a get of `kind`: a Response answers a query's row, an alive token a
    /// snapshot's. A build with no liveliness get begins queries alone.
    pub fn is_of(&self, kind: GetKind) -> bool {
        #[cfg(feature = "liveliness-get")]
        {
            self.kind == kind
        }
        #[cfg(not(feature = "liveliness-get"))]
        {
            kind == GetKind::Query
        }
    }

    /// The key a reply must intersect, `None` when any key is taken.
    pub fn gate(&self) -> Option<&str> {
        self.gate.as_ref().map(KeyBacking::as_str)
    }

    /// Whether `reply` is one of this get's to hand its callback: an Err always, a Put or a Del
    /// on a key the gate intersects.
    pub fn admits(&self, reply: &crate::reply_sink::ReplyRef<'_>) -> bool {
        crate::reply_acceptance::admits_reply(self.gate(), reply)
    }

    /// How its replies are consolidated.
    pub fn mode(&self) -> crate::query_mode::ConsolidationMode {
        self.mode
    }

    /// How many legs still owe their Final.
    pub fn legs(&self) -> u16 {
        self.legs
    }

    /// The faces its legs are owed a Final by.
    pub fn owed(&self) -> &L {
        &self.owed
    }

    /// When it ends unanswered, in the driver's clock; `u64::MAX` for never.
    pub fn deadline(&self) -> u64 {
        self.deadline
    }

    /// Whether it still takes replies, or how it ended.
    pub fn end(&self) -> GetEnd {
        self.end
    }

    /// How its caller is told that its deadline ended it.
    pub fn deadline_told(&self) -> crate::reply_sink::DeadlineTold {
        self.told
    }

    /// Its callback.
    pub fn callback(&self) -> &Cb {
        &self.callback
    }

    /// Its callback, the row let go of.
    pub fn into_callback(self) -> Cb {
        self.callback
    }
}

/// The key expression declarations' table.
pub type Keyexprs<P> = SlotMap<
    kind::Keyexpr,
    KeyexprRow<<P as Storage>::Key, <P as Storage>::KeyLen>,
    { caps::MAX_DECLARED_KEYEXPRS },
    P,
>;
/// The callback of a row of the subscribers' one table of a build's tables: a subscriber's or a
/// liveliness subscriber's, the kind its variant.
pub type SubscriberCallback<F> = Listener<
    <F as RowCallbacks>::Subscriber,
    <F as RowCallbacks>::LivelinessSubscriber,
    <<F as RowCallbacks>::LivelinessPresence as Presence>::Uncalled,
    <F as RowCallbacks>::Queryable,
>;
/// A row of the subscribers' one table of a build's tables.
pub type Subscriber<F, P> = SubscriberRow<<P as Storage>::Key, SubscriberCallback<F>>;
/// The subscribers' one table: the subscribers and the liveliness subscribers.
pub type Subscribers<F, P> = SlotMap<kind::Subscriber, Subscriber<F, P>, SUBSCRIBER_ROWS, P>;
/// The write filters' table where the tables keep one.
pub type WriteFiltersKept<F, P> =
    <<F as RowCallbacks>::FilterPresence as Presence>::Table<WriteFilters<P>>;
/// The matching listeners' table where the tables keep write filters.
pub type MatchingListenersKept<F, P> =
    <<F as RowCallbacks>::FilterPresence as Presence>::Table<MatchingListeners<F, P>>;
/// The pending gets' table where the tables keep one.
pub type PendingGetsKept<F, P> =
    <<F as RowCallbacks>::GetPresence as Presence>::Table<PendingGets<F, P>>;
/// The session's own liveliness tokens: the rows of the one table of entities whose callback is a
/// token's ([`Listener::Token`]), read as a table of their own, each named by a handle of its kind,
/// as the liveliness subscribers are ([`LivelinessSubscribers`]). A view of the tables, of their
/// layout, so it reads the one table through the rows the set lends it.
#[repr(transparent)]
pub struct OwnTokens<F: RowCallbacks, P: Storage>(SessionTables<F, P>);

impl<F: RowCallbacks, P: Storage> OwnTokens<F, P> {
    /// The tokens of `tables`.
    fn of(tables: &SessionTables<F, P>) -> &Self {
        // SAFETY: `Self` is `repr(transparent)` over the tables, so the two share one layout.
        unsafe { &*core::ptr::from_ref(tables).cast::<Self>() }
    }

    /// The token `handle` names, while it stands.
    pub fn get(&self, handle: TokenHandle) -> Option<&Subscriber<F, P>> {
        self.0
            .subscriber(handle.tag())
            .filter(|row| row.callback.kind() == ListenerKind::Token)
    }

    /// Every token standing, in the table's order.
    pub fn iter(&self) -> impl Iterator<Item = (TokenHandle, &Subscriber<F, P>)> + '_ {
        self.0
            .subscribers()
            .iter()
            .filter(|(_, row)| row.callback.kind() == ListenerKind::Token)
            .map(|(handle, row)| (handle.tag(), row))
    }

    /// Whether the table still holds the row `handle` names in a slot.
    pub fn holds_slot(&self, handle: TokenHandle) -> bool {
        self.0.subscribers().holds_slot(handle.tag())
    }
}

/// The session's own queryables: the rows of the one table of entities whose callback is a
/// queryable's ([`Listener::Queries`]), read as a table of their own, each named by a handle of its
/// kind, as the tokens are ([`OwnTokens`]). What a query is asked through and a querier's matching
/// reads, a view of the tables, so the queryables keep no table, row type or walk of their own.
#[repr(transparent)]
pub struct OwnQueryables<F: RowCallbacks, P: Storage>(SessionTables<F, P>);

impl<F: RowCallbacks, P: Storage> OwnQueryables<F, P> {
    /// Whether the one table holds queryables' rows at all: where it does not, every walk of them
    /// is left out of the build.
    const KEPT: bool = SessionTables::<F, P>::QUERYABLE_ROWS;

    /// The queryables of `tables`.
    fn of(tables: &SessionTables<F, P>) -> &Self {
        // SAFETY: `Self` is `repr(transparent)` over the tables, so the two share one layout.
        unsafe { &*core::ptr::from_ref(tables).cast::<Self>() }
    }

    /// The queryable `handle` names, while it stands.
    pub fn get(&self, handle: QueryableHandle) -> Option<&Subscriber<F, P>> {
        if !Self::KEPT {
            return None;
        }
        self.0
            .subscriber(handle.tag())
            .filter(|row| row.callback.queries().is_some())
    }

    /// Every queryable standing, in the table's order.
    pub fn iter(&self) -> impl Iterator<Item = (QueryableHandle, &Subscriber<F, P>)> + '_ {
        self.0
            .subscribers()
            .iter()
            .filter(|(_, row)| Self::KEPT && row.callback.queries().is_some())
            .map(|(handle, row)| (handle.tag(), row))
    }

    /// Whether the table still holds the row `handle` names in a slot, live or retired while a
    /// call of it runs ([`SlotsRef::holds_slot`]).
    pub fn holds_slot(&self, handle: QueryableHandle) -> bool {
        self.0.subscribers().holds_slot(handle.tag())
    }
}

/// The session's own queryables lent to be asked ([`SessionTables::queries_mut`]): the one table of
/// entities lent for one operation, apart from the key expressions a peer's query is resolved
/// through.
pub struct OwnQueriesMut<'a, F: RowCallbacks, P: Storage>(SubscribersMut<'a, F, P>);

/// The liveliness subscribers: the rows of the subscribers' one table whose callback is a
/// liveliness subscriber's ([`Listener::Tokens`]), read as a table of their own, each named by a
/// handle of its kind. A view of the tables, of their layout, so a fan of a peer's tokens is handed
/// it where it was handed a table, and no second table, row type or walk of them is kept.
#[repr(transparent)]
pub struct LivelinessSubscribers<F: RowCallbacks, P: Storage>(SessionTables<F, P>);

impl<F: RowCallbacks, P: Storage> LivelinessSubscribers<F, P> {
    /// The liveliness subscribers of `tables`.
    fn of(tables: &SessionTables<F, P>) -> &Self {
        // SAFETY: `Self` is `repr(transparent)` over the tables, so the two share one layout.
        unsafe { &*core::ptr::from_ref(tables).cast::<Self>() }
    }

    /// The liveliness subscriber `handle` names, while it stands.
    pub fn get(
        &self,
        handle: LivelinessSubscriberHandle,
    ) -> Option<LivelinessSubscriberRow<'_, P::Key, F::LivelinessSubscriber>> {
        self.0.subscriber(handle.tag())?.liveliness()
    }

    /// Every liveliness subscriber standing, in the table's order.
    pub fn iter(
        &self,
    ) -> impl Iterator<
        Item = (
            LivelinessSubscriberHandle,
            LivelinessSubscriberRow<'_, P::Key, F::LivelinessSubscriber>,
        ),
    > + '_ {
        liveliness_rows::<F, P>(self.0.subscribers())
    }

    /// Whether the table still holds the row `handle` names in a slot, live or retired while a
    /// call of it runs ([`SlotsRef::holds_slot`]).
    pub fn holds_slot(&self, handle: LivelinessSubscriberHandle) -> bool {
        self.0.subscribers().holds_slot(handle.tag())
    }
}

/// The liveliness subscribers lent to be told ([`SessionTables::liveliness_mut`]): the one table of
/// entities lent for one operation, apart from the key expressions a peer's token is resolved
/// through.
pub struct LivelinessSubscribersMut<'a, F: RowCallbacks, P: Storage>(SubscribersMut<'a, F, P>);

/// A liveliness subscriber of the one table of entities, read: its handle and its row.
type LivelinessFound<'a, F, P> = (
    LivelinessSubscriberHandle,
    LivelinessSubscriberRow<'a, <P as Storage>::Key, <F as RowCallbacks>::LivelinessSubscriber>,
);

/// Every liveliness subscriber of the one table of entities `rows`, in the table's order.
fn liveliness_rows<'a, F: RowCallbacks, P: Storage>(
    rows: SubscribersRef<'a, F, P>,
) -> impl Iterator<Item = LivelinessFound<'a, F, P>> + 'a {
    rows.iter()
        .filter_map(|(handle, row)| Some((handle.tag(), row.liveliness()?)))
}

/// The liveliness subscriber of `rows` whose Interest is `interest_id`.
fn liveliness_row_of<'a, F: RowCallbacks, P: Storage>(
    rows: SubscribersRef<'a, F, P>,
    interest_id: u64,
) -> Option<LivelinessFound<'a, F, P>> {
    liveliness_rows::<F, P>(rows).find(|(_, row)| u64::from(row.id) == interest_id)
}

/// The write filters' table.
pub type WriteFilters<P> =
    SlotMap<kind::WriteFilter, WriteFilterRow<<P as Storage>::Key>, FILTER_ROWS, P>;
/// A matching listener's row of a build's tables.
pub type Matching<F> = MatchingRow<<F as RowCallbacks>::Matching>;
/// The matching listeners' table.
pub type MatchingListeners<F, P> =
    SlotMap<kind::MatchingListener, Matching<F>, { caps::MAX_MATCHING_LISTENERS }, P>;
/// A pending get's row of a build's tables.
pub type PendingGet<F, P> =
    PendingGetRow<<P as Storage>::Key, <F as RowCallbacks>::Reply, <F as RowCallbacks>::GetLegs>;
/// The pending gets' table.
pub type PendingGets<F, P> = SlotMap<kind::PendingGet, PendingGet<F, P>, PENDING_GET_ROWS, P>;

/// The key expression declarations lent for one operation, to read.
pub type KeyexprsRef<'a, P> =
    SlotsRef<'a, kind::Keyexpr, KeyexprRow<<P as Storage>::Key, <P as Storage>::KeyLen>>;
/// The key expression declarations lent for one operation, to change.
pub type KeyexprsMut<'a, P> =
    SlotsMut<'a, kind::Keyexpr, KeyexprRow<<P as Storage>::Key, <P as Storage>::KeyLen>>;
/// The one table of entities lent for one operation, to read.
pub type SubscribersRef<'a, F, P> = SlotsRef<'a, kind::Subscriber, Subscriber<F, P>>;
/// The one table of entities lent for one operation, to change.
pub type SubscribersMut<'a, F, P> = SlotsMut<'a, kind::Subscriber, Subscriber<F, P>>;
/// The write filters lent for one operation, to read.
pub type WriteFiltersRef<'a, P> =
    SlotsRef<'a, kind::WriteFilter, WriteFilterRow<<P as Storage>::Key>>;
/// The write filters lent for one operation, to change.
pub type WriteFiltersMut<'a, P> =
    SlotsMut<'a, kind::WriteFilter, WriteFilterRow<<P as Storage>::Key>>;
/// The matching listeners lent for one operation, to read.
pub type MatchingListenersRef<'a, F> = SlotsRef<'a, kind::MatchingListener, Matching<F>>;
/// The matching listeners lent for one operation, to change.
pub type MatchingListenersMut<'a, F> = SlotsMut<'a, kind::MatchingListener, Matching<F>>;
/// The pending gets lent for one operation, to read.
pub type PendingGetsRef<'a, F, P> = SlotsRef<'a, kind::PendingGet, PendingGet<F, P>>;
/// The pending gets lent for one operation, to change.
pub type PendingGetsMut<'a, F, P> = SlotsMut<'a, kind::PendingGet, PendingGet<F, P>>;

/// The queryables of a session's history caches ([`SessionTables::history_queryables`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HistoryQueryables {
    /// The rows the session's open kept for them (`MAX_HISTORY_QUERYABLES`).
    pub reserved: usize,
    /// How many of those rows the caches take now, at most `reserved`.
    pub share: usize,
    /// The caches' queryables declared, those past the share among them.
    pub declared: usize,
}

/// A share of the rows kept for history caches past those the session's open kept
/// ([`SessionTables::share_history_queryables`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShareRefused {
    /// The rows the open kept, the most a share may be.
    pub reserved: usize,
}

/// How many rows each table holds: the values of the limits the session's open resolved, each
/// under the build's bound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableRows {
    /// `MAX_DECLARED_KEYEXPRS`.
    pub keyexprs: usize,
    /// `MAX_SUBSCRIPTIONS`.
    pub subscribers: usize,
    /// `MAX_QUERYABLES`.
    pub queryables: usize,
    /// `MAX_HISTORY_QUERYABLES`: the queryables' rows kept for history caches beside
    /// [`Self::queryables`].
    pub history_queryables: usize,
    /// `MAX_LOCAL_TOKENS`.
    pub tokens: usize,
    /// `MAX_LIVELINESS_SUBSCRIPTIONS`.
    pub liveliness_subscribers: usize,
    /// `MAX_PUBLISHERS`: the publishers' write filters.
    pub publishers: usize,
    /// `MAX_QUERIERS`: the queriers' write filters.
    pub queriers: usize,
    /// `MAX_MATCHING_LISTENERS`.
    pub matching_listeners: usize,
    /// The matching listeners declared on a key, each with a write filter of its own:
    /// `MAX_MATCHING_LISTENERS` where the engine keeps such listeners, none where it does not.
    pub key_listeners: usize,
    /// `MAX_PENDING_QUERIES`: the queries the gets' table holds at once.
    pub pending_queries: usize,
    /// `MAX_PENDING_LIVELINESS_GETS`: the liveliness snapshots the gets' table holds at once,
    /// none where the build asks for none.
    pub pending_snapshots: usize,
    /// `MAX_PENDING_REPLIES`: the replies the consolidating gets hold back, of all of them.
    pub held_replies: usize,
}

impl TableRows {
    /// The write filters' one table: a publisher's and a querier's each, and a key listener's.
    pub const fn write_filters(&self) -> usize {
        self.publishers
            .saturating_add(self.queriers)
            .saturating_add(self.key_listeners)
    }

    /// The one table of entities: a subscriber's row each and, where the build lays them out, a
    /// liveliness subscriber's each, a token's each and a queryable's each, under
    /// [`SUBSCRIBER_ROWS`].
    pub const fn entity_rows(&self) -> usize {
        let live = if LIVELINESS_ROWS_BUILT {
            self.liveliness_subscribers
        } else {
            0
        };
        let tokens = if TOKEN_ROWS_BUILT { self.tokens } else { 0 };
        let queryables = if QUERYABLE_ROWS_BUILT {
            self.queryable_rows()
        } else {
            0
        };
        self.subscribers
            .saturating_add(live)
            .saturating_add(tokens)
            .saturating_add(queryables)
    }

    /// The queryables' rows of the one table of entities: an application's each and those kept
    /// for history caches.
    pub const fn queryable_rows(&self) -> usize {
        self.queryables.saturating_add(self.history_queryables)
    }

    /// The gets' one table: a query's row each and a snapshot's, under [`PENDING_GET_ROWS`].
    pub const fn pending_gets(&self) -> usize {
        self.pending_queries.saturating_add(self.pending_snapshots)
    }
}

/// The most write filters of each owner the tables hold, in the one table lent for all: a
/// publisher's are held to `MAX_PUBLISHERS`, a querier's to `MAX_QUERIERS` and a key listener's
/// to the key listeners' rows.
// Each bound is kept inverted, as `slot_map`'s limit is, so tables of all zero bytes are bound by
// nothing but each table's own rows until the session's open holds them to its limits.
#[derive(Clone, Copy, Debug)]
struct PlaneBounds {
    inverted_publishers: usize,
    inverted_queriers: usize,
    #[cfg(feature = "key-matching-listener")]
    inverted_listeners: usize,
}

impl PlaneBounds {
    /// No bound but the table's own.
    const UNBOUND: Self = Self {
        inverted_publishers: 0,
        inverted_queriers: 0,
        #[cfg(feature = "key-matching-listener")]
        inverted_listeners: 0,
    };

    /// The bounds `rows` gives.
    fn of(rows: &TableRows) -> Self {
        Self {
            inverted_publishers: !rows.publishers,
            inverted_queriers: !rows.queriers,
            #[cfg(feature = "key-matching-listener")]
            inverted_listeners: !rows.key_listeners,
        }
    }

    /// The bound of a filter of `plane`'s kind declared for `owner`.
    fn of_filter(self, plane: Plane, owner: FilterOwner) -> usize {
        match (owner, plane) {
            #[cfg(feature = "key-matching-listener")]
            (FilterOwner::KeyListener { .. }, _) => !self.inverted_listeners,
            (FilterOwner::Entity, Plane::Subscribers) => !self.inverted_publishers,
            (FilterOwner::Entity, Plane::Queryables { .. }) => !self.inverted_queriers,
        }
    }
}

/// The most gets of each kind the tables hold, in the one table of them: a query's are held to
/// `MAX_PENDING_QUERIES`, a snapshot's to `MAX_PENDING_LIVELINESS_GETS`. A build that asks for no
/// snapshot keeps queries alone, which the table's own rows bound.
// Kept inverted, as the planes' bounds are, so tables of all zero bytes are bound by nothing but
// the table's own rows until the session's open holds them to its limits.
#[cfg(feature = "liveliness-get")]
#[derive(Clone, Copy, Debug)]
struct GetBounds {
    inverted_queries: usize,
    inverted_snapshots: usize,
}

#[cfg(feature = "liveliness-get")]
impl GetBounds {
    /// No bound but the table's own.
    const UNBOUND: Self = Self {
        inverted_queries: 0,
        inverted_snapshots: 0,
    };

    /// The bounds `rows` gives.
    fn of(rows: &TableRows) -> Self {
        Self {
            inverted_queries: !rows.pending_queries,
            inverted_snapshots: !rows.pending_snapshots,
        }
    }

    /// The bound of a get of `kind`.
    fn of_kind(self, kind: GetKind) -> usize {
        match kind {
            GetKind::Query => !self.inverted_queries,
            GetKind::Snapshot => !self.inverted_snapshots,
        }
    }
}

/// The most rows of each kind the one table of entities holds: a subscriber's are held to
/// `MAX_SUBSCRIPTIONS`, a liveliness subscriber's to `MAX_LIVELINESS_SUBSCRIPTIONS`, a token's to
/// `MAX_LOCAL_TOKENS` and an application's queryable to `MAX_QUERYABLES`, with the rows kept for
/// history caches (`MAX_HISTORY_QUERYABLES`) and the share of them the caches take now.
// Kept inverted, as the gets' bounds are, so tables of all zero bytes are bound by nothing but the
// table's own rows and, on a policy that enforces it, each kind's build bound, until the session's
// open holds them to its limits.
#[derive(Clone, Copy, Debug)]
struct SubscriberBounds {
    inverted_samples: usize,
    inverted_tokens: usize,
    inverted_own: usize,
    inverted_queries: usize,
    inverted_history: usize,
    inverted_share: usize,
}

impl SubscriberBounds {
    /// No bound but the table's own.
    const UNBOUND: Self = Self {
        inverted_samples: 0,
        inverted_tokens: 0,
        inverted_own: 0,
        inverted_queries: 0,
        inverted_history: 0,
        inverted_share: 0,
    };

    /// The bounds `rows` gives.
    fn of(rows: &TableRows) -> Self {
        Self {
            inverted_samples: !rows.subscribers,
            inverted_tokens: !rows.liveliness_subscribers,
            inverted_own: !rows.tokens,
            inverted_queries: !rows.queryables,
            inverted_history: !rows.history_queryables,
            // The caches take every row the open kept for them until the session states less.
            inverted_share: !rows.history_queryables,
        }
    }

    /// The rows the open kept for history caches, and the share of them the caches take now.
    const fn history(self) -> (usize, usize) {
        (!self.inverted_history, !self.inverted_share)
    }

    /// The bound of the rows of `kind`, and that kind's build bound.
    fn of_kind(self, kind: ListenerKind) -> (usize, usize) {
        match kind {
            ListenerKind::Samples => (!self.inverted_samples, caps::MAX_SUBSCRIPTIONS),
            ListenerKind::Tokens => (!self.inverted_tokens, caps::MAX_LIVELINESS_SUBSCRIPTIONS),
            ListenerKind::Token => (!self.inverted_own, caps::MAX_LOCAL_TOKENS),
            ListenerKind::Queries => (!self.inverted_queries, caps::MAX_QUERYABLES),
        }
    }
}

/// The entity ids a session's tables handed out, counted, so tables of all zero bytes have handed
/// out none and hand out 1 first, and every id is spent once `EntityId::MAX` of them were.
#[derive(Clone, Copy, Debug, Default)]
struct EntityIds {
    given: EntityId,
}

impl EntityIds {
    /// The id the next declaration takes, `None` once every one has been handed out.
    const fn next(self) -> Option<EntityId> {
        self.given.checked_add(1)
    }

    /// The next id, now handed out.
    fn take(&mut self) -> Option<EntityId> {
        let id = self.next()?;
        self.given = id;
        Some(id)
    }

    /// Give back `id`, the last handed out, as one never handed out: what a declaration refused
    /// after it was numbered does, so its refusal spends no id.
    fn give_back(&mut self, id: EntityId) {
        debug_assert_eq!(id, self.given, "the last id handed out is given back");
        self.given = id.saturating_sub(1);
    }

    /// Ids handed out from `next` on, or none with `None`. No session hands out 0, so ids from 0
    /// are ids from 1.
    const fn from_next(next: Option<EntityId>) -> Self {
        Self {
            given: match next {
                Some(next) => next.saturating_sub(1),
                None => EntityId::MAX,
            },
        }
    }
}

/// A declaration made: its row, and the id the wire names it by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Declared<K> {
    /// Its row.
    pub handle: Handle<K>,
    /// Its entity id.
    pub id: EntityId,
    /// Its key as the row keeps it, read where the row was put.
    pub key: RowKey,
}

impl<K> Declared<K> {
    /// The same declaration, its row named as a row of the kind `J`: a row of the one table of
    /// entities named by the handle of its own kind.
    fn retag<J>(self) -> Declared<J> {
        Declared {
            handle: self.handle.tag(),
            id: self.id,
            key: self.key,
        }
    }
}

impl<K: DeclaredKind> Declared<K> {
    /// The same declaration, its row named by its table ([`DeclaredRow`]).
    fn entity(self) -> DeclaredEntity {
        DeclaredEntity {
            row: DeclaredRow::of(self.handle),
            id: self.id,
            key: self.key,
        }
    }
}

/// An entity of any kind declared ([`SessionTables::declare_entity`]): its row, named by its
/// table, and the id the wire names it by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeclaredEntity {
    /// Its row.
    pub row: DeclaredRow,
    /// Its entity id.
    pub id: EntityId,
    /// Its key as the row keeps it, read where the row was put.
    pub key: RowKey,
}

/// An entity's key as its row keeps it: where its text lies, and the declaration the row holds
/// that the key is lent with, the one of the entity's own key or else the one the key is named by.
/// Read off the row where it is put (`Declared::key`), so a declaration lends its key with no
/// second look at the row. The text stays where it is while the row stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowKey {
    start: *const u8,
    len: usize,
    /// The declaration the key is lent with, `None` for none.
    pub held: Option<KeyexprHandle>,
}

impl RowKey {
    /// `text`, as a row keeps it, lent with `held`.
    pub fn of(text: &str, held: Option<KeyexprHandle>) -> Self {
        Self {
            start: text.as_ptr(),
            len: text.len(),
            held,
        }
    }

    /// The key's text.
    ///
    /// # Safety
    /// The row this was read off stands, so its text is where it was read.
    pub unsafe fn text<'a>(&self) -> &'a str {
        // SAFETY: the caller's: the row stands, and keeps at `start` the `len` bytes of the
        // `str` this was made of.
        unsafe { core::str::from_utf8_unchecked(core::slice::from_raw_parts(self.start, self.len)) }
    }
}

/// A key expression declared, or found declared already and held once more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyexprDeclared {
    /// Its row.
    pub handle: KeyexprHandle,
    /// The id the wire names it by.
    pub id: ExprId,
    /// Whether it is new, and so to be declared on every link.
    pub new: bool,
    /// The address of the row's count of holders, read where the hold was taken, so a holder
    /// names its row with no second look at the table ([`Self::count`]).
    count: usize,
}

impl KeyexprDeclared {
    /// The count of holders of the row the hold was taken in, where it lies.
    ///
    /// # Safety
    /// The row stands (a hold of it is not given back) and the tables keep their rows in place
    /// (a region, a lent span, or the growable policy's chunks), so the count is where it was read.
    pub unsafe fn count<'a>(&self) -> &'a KeyexprCount {
        // SAFETY: the caller's: the address is of the count of a row that still stands where it
        // was when the hold was taken.
        unsafe { &*(self.count as *const KeyexprCount) }
    }
}

/// A declaration refused: why, the callback it was handed, for the caller to drop, and the holds
/// it took and could not give back where they lie, for the caller to let go of through the
/// session.
pub struct Refused<C> {
    /// Why.
    pub why: RegisterError,
    /// The callback the declaration was handed.
    pub callback: C,
    /// Each hold the refused declaration took of a declaration its key names that was that
    /// declaration's last as it was given back: every other holder let go of it meanwhile, which a
    /// holder outside the session's lock may, and only the table lets go of a declaration's last
    /// hold. The caller lets it go as a holder's last hold goes, through the session, which
    /// retracts the declaration ([`SessionTables::undeclare_keyexpr`] and the retraction on the
    /// wire), so a refusal leaves no declaration held by no one. None otherwise.
    pub kept: HeldKeyexprs,
}

impl<C> Refused<C> {
    /// A refusal for `why` that hands back `callback` and kept no hold.
    pub const fn new(why: RegisterError, callback: C) -> Self {
        Self {
            why,
            callback,
            kept: (None, None),
        }
    }

    /// The same refusal, with what the caller drops made into `U` by `into`.
    fn taking<U>(self, into: impl FnOnce(C) -> U) -> Refused<U> {
        Refused {
            why: self.why,
            callback: into(self.callback),
            kept: self.kept,
        }
    }
}

impl<C> fmt::Debug for Refused<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Refused").field("why", &self.why).finish()
    }
}

/// An entity undeclared. `R` is the facts its retraction is told by, for a kind whose
/// undeclaration reads them off the row it removes ([`Retracting`]); nothing for the others.
pub struct Undeclared<T, R = ()> {
    /// The id its retraction names.
    pub id: EntityId,
    /// What the caller drops where it holds no lock: the callback of a kind that has one, the row
    /// let go of around it, or the row of a kind that has none; `None` while a call of its
    /// callback runs, whose last unpin hands the row back.
    pub taken: Option<T>,
    /// The key expression declaration the entity's key was named by, when the entity held it
    /// last, retracted with it: its id goes on the wire after the entity's retraction.
    pub keyexpr: Option<ExprId>,
    /// The declaration of its own key ([`KeyForm::own`]), when that was another and the entity
    /// held it last: retracted as [`Self::keyexpr`] is, after it.
    pub named: Option<ExprId>,
    /// The facts its retraction is told by, read off its row while the declarations the row held
    /// still stood.
    pub retraction: R,
}

/// An entity undeclared whose retraction is read off the row it removes ([`Retracting`]), with
/// the key `K` the retraction holds past the row: handed for every kind, whether its retraction
/// names its key or its id alone; `None` only where the place its slot names held no row.
pub type RetractedUndeclared<T, K> = Undeclared<T, Option<Retracting<K>>>;

impl<T, R> Undeclared<T, R> {
    /// The same undeclaration, with what the caller drops made into `U` by `into`.
    fn taking<U>(self, into: impl FnOnce(T) -> U) -> Undeclared<U, R> {
        Undeclared {
            id: self.id,
            taken: self.taken.map(into),
            keyexpr: self.keyexpr,
            named: self.named,
            retraction: self.retraction,
        }
    }
}

/// What the caller drops, where it holds no lock, of a row of any table of entities undeclared
/// through [`SessionTables::undeclare_row`]: the callback of a kind that has one; a token has
/// none. The kind is the variant, so one undeclaration serves every kind.
pub enum TakenRow<F: RowCallbacks> {
    /// A subscriber's callback.
    Subscriber(F::Subscriber),
    /// A queryable's callback.
    Queryable(F::Queryable),
    /// A liveliness token, which calls nothing.
    Token,
    /// A liveliness subscriber's callback.
    LivelinessSubscriber(F::LivelinessSubscriber),
    /// A write filter, which calls nothing: only its refused declaration hands it back, a filter
    /// standing being undeclared by [`SessionTables::unwatch`].
    WriteFilter,
}

impl<F: RowCallbacks> TakenRow<F> {
    /// What the caller drops of a row of the subscribers' one table, of the kind its callback is.
    /// Out of line: every undeclaration and every end of the session hands a callback through it,
    /// and each carried the move of every kind's callback.
    #[inline(never)]
    fn of_listener(callback: SubscriberCallback<F>) -> Self {
        match callback {
            Listener::Samples(callback) => Self::Subscriber(callback),
            Listener::Tokens(callback) => Self::LivelinessSubscriber(callback),
            Listener::Token(_) => Self::Token,
            Listener::Queries(callback) => Self::Queryable(callback),
        }
    }
}

/// An entity the tables are asked to declare ([`SessionTables::declare_entity`]): its kind the
/// variant, and what its row keeps beside its key the variant's fields, so a declaration of any
/// kind is one call.
pub enum EntityAsk<'a, F: RowCallbacks> {
    /// A subscriber taking what `origin` admits.
    Subscriber {
        /// The origin of the traffic it takes.
        origin: Locality,
        /// Its callback.
        callback: F::Subscriber,
    },
    /// A queryable answering what `origin` admits, `complete` or not, a history cache's with
    /// `history`.
    Queryable {
        /// The origin of the queries it answers.
        origin: Locality,
        /// Whether it answers the whole of its key.
        complete: bool,
        /// Whether it answers for a history cache, which takes a row the open kept for caches
        /// while the session's share of them has one ([`SessionTables::share_history_queryables`]).
        history: bool,
        /// Its callback.
        callback: F::Queryable,
    },
    /// A liveliness token, which calls nothing.
    Token,
    /// A liveliness subscriber, asking for the tokens alive now with `history`.
    LivelinessSubscriber {
        /// Whether it is handed the tokens alive when it is declared.
        history: bool,
        /// Its callback.
        callback: F::LivelinessSubscriber,
    },
    /// The write filter of a publisher or a querier, counting what `plane` does, the session's
    /// own entities too with `count_local`, holding an Interest named as `ask` says, or none for
    /// one that asks the peers nothing ([`SessionTables::declare_write_filter_as`]). Its row is in
    /// the Interests' table and holds the declaration its key is named by, the form's `prefix`;
    /// it is retracted as its Interest's end, so the form's `own` and `retraction` name nothing
    /// of it. It calls nothing.
    WriteFilter {
        /// What it counts.
        plane: Plane,
        /// Whether the session's own entities count.
        count_local: bool,
        /// How its Interest is named, `None` for none.
        ask: Option<InterestName<'a>>,
        /// The schema of the encoding its entity is declared with, kept in its row as given;
        /// `None` for none.
        schema: Option<&'a [u8]>,
    },
}

/// What a peer is told of a declared entity, read off its row ([`SessionTables::declaration_of`]):
/// its id, its key as the row keeps it, the origin of the traffic it takes, and what it is
/// declared as. One value for every kind that is declared to a peer, so the one body that tells
/// it reads the kind as data.
pub struct EntityDeclaration<'a, Key> {
    /// The entity's id.
    pub id: EntityId,
    /// Its key, as its row keeps it.
    pub key: &'a EntityKey<Key>,
    /// The origin of the traffic it takes: a token takes none of its own, so any.
    pub origin: Locality,
    /// What it is declared as.
    pub what: crate::declare_form::GroupDeclaration,
}

/// The facts of an entity its retraction is told by, read off its row as the row went and handed
/// by value, so the retraction is told once the row and the declarations it held went: its kind,
/// the origin of what it took, its key, the form that key was named by on the wire, and
/// what its retraction names beside its id ([`RetractionKey`]), none for an entity retracted by its
/// id alone. The key is the row's own, moved out of the row the undeclaration took; a row a call
/// of which runs stays in its slot until that call ends, and this holds its key once more. It is
/// one of the session's keys, let go of where the tables are held.
#[derive(Debug)]
pub struct Retracting<Key> {
    kind: ListenerKind,
    origin: Locality,
    wire: RetractionKey,
    names: Option<RetractionKey>,
    key: Key,
}

impl<Key: KeyBacking> Retracting<Key> {
    /// The entity's kind.
    pub fn kind(&self) -> ListenerKind {
        self.kind
    }

    /// The origin of the traffic it took, or answered.
    pub fn origin(&self) -> Locality {
        self.origin
    }

    /// Its key, whole, whatever its retraction names.
    pub fn key(&self) -> &str {
        text(&self.key)
    }

    /// The declaration its key was named by on the wire as its row went, `0` for a key sent
    /// whole.
    pub fn alias(&self) -> ExprId {
        self.wire.mapping_id
    }

    /// The form its key was named by on the wire as its row went: the declaration's id and the
    /// rest of the key past it, or `0` and the whole key. A group dialect that names every
    /// retraction by its key reads it, an entity retracted by its id alone included.
    pub fn wire_form(&self) -> WireForm<'_> {
        let (mapping, suffix) = self.wire.names(text(&self.key));
        WireForm { mapping, suffix }
    }

    /// What its retraction names beside its id, `None` for an entity retracted by its id alone (a
    /// liveliness subscriber's retraction is its Interest's Final).
    pub fn retraction_key(&self) -> Option<RetractionKey> {
        self.names
    }

    /// The declaration's id and the rest of the key past it, or `0` and the whole key
    /// ([`RetractionKey::names`]); `None` for an entity retracted by its id alone.
    pub fn names(&self) -> Option<(ExprId, &str)> {
        Some(self.names?.names(text(&self.key)))
    }
}

/// A write filter or a matching listener declared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Watching<K> {
    /// Its row.
    pub handle: Handle<K>,
    /// The Interest it opened, to send; `None` for a write filter that asks the peers nothing.
    pub interest: Option<OpenedInterest>,
}

/// An Interest a declaration opened, to send: the row of the write filter that holds it, which the
/// sender reads it from, and its id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenedInterest {
    /// The row of the write filter that holds it.
    pub handle: WriteFilterHandle,
    /// The id it carries.
    pub id: EntityId,
}

/// A write filter undeclared ([`SessionTables::undeclare_write_filter`]). Its row is dropped where
/// it lay: it owns no program callback, and its key is one of the key arena's, which is let go of
/// under the lock the tables are held by, so nothing of it is handed to the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilterUnwatched {
    /// The id of the Interest it held last, whose Final goes on the wire.
    pub interest_final: Option<EntityId>,
    /// The id it spent, which the session's groups were asked by: its Interest's where it held
    /// one; `None` for a filter nothing named on the wire.
    pub spent: Option<EntityId>,
    /// The declaration the row held that the entity's key is named by ([`WriteFilterRow::own`]),
    /// `None` for none: the row's hold of it is the caller's from here on, given back as any
    /// holder's is ([`SessionTables::undeclare_keyexpr`]), so a key's last hold is let go of, and
    /// its retraction sent, by one body whoever held it.
    pub held: Option<KeyexprHandle>,
}

/// A matching listener undeclared.
pub struct Unwatched<R> {
    /// The row, for the caller to drop where it holds no lock; `None` while a call of its
    /// callback runs, whose last unpin hands it back.
    pub row: Option<R>,
    /// The matching listener that went; `None` where a write filter went, none being left on it.
    pub listener: Option<MatchingListenerHandle>,
    /// The id of the Interest it held last, whose Final goes on the wire.
    pub interest_final: Option<EntityId>,
    /// The id the filter that went spent, which the session's groups were asked by
    /// ([`FilterUnwatched::spent`]); `None` where no filter went or it spent none.
    pub spent: Option<EntityId>,
    /// The declaration the row held that the entity's key is named by ([`WriteFilterRow::own`]),
    /// `None` for none: the row's hold of it is the caller's from here on, given back as any
    /// holder's is ([`SessionTables::undeclare_keyexpr`]), so a key's last hold is let go of, and
    /// its retraction sent, by one body whoever held it.
    pub held: Option<KeyexprHandle>,
}

/// A row whose going may end a write filter's Interest ([`SessionTables::unwatch`]): the filter
/// itself, or a matching listener, which takes with it the filter it owns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchedRow {
    /// A write filter, with the listeners declared on it.
    Filter(WriteFilterHandle),
    /// A matching listener.
    Listener(MatchingListenerHandle),
}

/// What ending one leg of a get left of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegEnded {
    /// Other legs still owe their Final: how many.
    Owed(u16),
    /// That was the last leg: the get ended answered ([`GetEnd::Answered`]).
    Over,
}

/// What the tables made of a reply handed to a pending get (`SessionTables::admit_reply`).
#[derive(Debug)]
pub enum ReplyAdmitted<C> {
    /// Let through to the get's callback: the call begun on its row, made once the tables are
    /// let go, or `None` where the row begins none.
    Passed(Option<C>),
    /// Held back by the get's consolidation, for its end.
    Held,
    /// Not handed on: no standing get of the handle, a key its gate does not take, or a reply
    /// older than what its key holds.
    Dropped,
}

/// The request id the get `handle` names carries on every leg: the handle's word, never zero. A
/// row held again is taken at another generation, so the id of the get it held before names no
/// get; an id is held again only once its row's generation wraps.
pub fn request_of(handle: PendingGetHandle) -> RequestId {
    handle.to_bits().get()
}

/// The get whose legs carry `request`, read off the id with no look at the tables: [`request_of`]
/// read back, `None` for an id no handle makes. Whether that get stands, and is a query's, is its
/// row's to say (`SessionTables::admit_reply`, [`SessionTables::pending_get`]).
pub fn get_of_request(request: RequestId) -> Option<PendingGetHandle> {
    PendingGetHandle::from_bits(core::num::NonZeroU32::new(request)?)
}

/// The low bits of a liveliness snapshot's Interest id that carry its get's slot, counted from one
/// as a handle counts it: as many as the gets' table's bound needs ([`PENDING_GET_ROWS`]).
pub const SNAPSHOT_SLOT_BITS: u32 = usize::BITS - PENDING_GET_ROWS.leading_zeros();

/// The bits above [`SNAPSHOT_SLOT_BITS`] that carry the low bits of the get's generation: the
/// whole of a handle's sixteen where they fit below the snapshots' bit, as many as do where not.
pub const SNAPSHOT_GENERATION_BITS: u32 = {
    let room = InterestId::BITS - 1 - SNAPSHOT_SLOT_BITS;
    if room < u16::BITS {
        room
    } else {
        u16::BITS
    }
};

const SNAPSHOT_SLOT_MASK: InterestId = (1 << SNAPSHOT_SLOT_BITS) - 1;
const SNAPSHOT_GENERATION_MASK: InterestId = (1 << SNAPSHOT_GENERATION_BITS) - 1;

// A slot the table holds, and at least one generation bit, fit below the snapshots' bit.
const _: () = assert!(SNAPSHOT_SLOT_BITS <= u16::BITS && SNAPSHOT_GENERATION_BITS > 0);

/// The generation bits of `handle` a snapshot's id carries.
fn snapshot_generation_bits(handle: PendingGetHandle) -> InterestId {
    (handle.to_bits().get() >> u16::BITS) & SNAPSHOT_GENERATION_MASK
}

/// The Interest id the liveliness snapshot of the get `handle` names is asked under: the
/// snapshots' bit, the generation's low bits, the slot. One id for each slot and generation, so
/// no two pending gets share one; [`SessionTables::snapshot_get`] reads it back.
pub fn snapshot_interest_of(handle: PendingGetHandle) -> InterestId {
    let slot = handle.to_bits().get() & InterestId::from(u16::MAX);
    crate::wire_id::snapshot_interest_id(
        (snapshot_generation_bits(handle) << SNAPSHOT_SLOT_BITS) | (slot & SNAPSHOT_SLOT_MASK),
    )
}

/// Why an Interest id names no pending snapshot ([`SessionTables::snapshot_get`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotPending {
    /// An id of the snapshots' range whose get is no longer pending: a late answer, dropped.
    Stale,
    /// An id below that range, which names no snapshot.
    NotOurs,
}

/// What a get is begun with ([`SessionTables::begin_get`]): each field a column of the row it
/// begins, read off the get by its caller. The callback is handed apart, since a refused get hands
/// it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingGetAsk<'k> {
    /// What the get is, which bounds how many of it the table holds.
    pub kind: GetKind,
    /// The replies the get accepts.
    pub accept: crate::reply_acceptance::ReplyAcceptance<'k>,
    /// How its replies are consolidated over every leg.
    pub mode: crate::query_mode::ConsolidationMode,
    /// The legs that each owe it a Final.
    pub legs: u16,
    /// When it ends unanswered, `u64::MAX` for never.
    pub deadline: u64,
    /// How its caller is told of that end.
    pub told: crate::reply_sink::DeadlineTold,
}

/// A get begun: its row and the request id its query carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetBegun {
    /// Its row.
    pub handle: PendingGetHandle,
    /// The request id.
    pub request: RequestId,
}

/// The session's one table set. See the module.
pub struct SessionTables<F: RowCallbacks, P: Storage = Profile> {
    keys: P::Keys,
    /// The entity ids handed out.
    next_entity: EntityIds,
    /// The next key expression id to try: 0 is tried as 1, so tables of all zero bytes mint 1
    /// first.
    next_expr: ExprId,
    /// Moves after every subscriber declared or undeclared, and when the key gate is replaced
    /// ([`crate::pubsub::LocalSubscribers::epoch`]).
    subscriber_epoch: u64,
    /// Moves after every row of the one table of entities or of the write filters declared or
    /// undeclared ([`Self::declared_epoch`]).
    declared_epoch: u64,
    /// Which subscribers the keys delivered lately reached, valid at one `subscriber_epoch`: the
    /// subscriber table's receive match cache, over these rows' places.
    memo: MatchMemo<P>,
    /// What decides which keys a peer's message may be on, asked before any subscriber is looked
    /// up ([`Self::set_key_gate`]).
    key_gate: KeyGate<'static>,
    /// Whether a peer's subscriber Interest is answered without a row of it kept (the session's
    /// `interest-future` policy off, [`Self::keep_interests`]): `false`, keeping them, for tables
    /// told nothing, as their zero bytes are.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    drops_interests: bool,
    keyexprs: Keyexprs<P>,
    /// The one table of entities: the subscribers, the liveliness subscribers, the tokens and the
    /// queryables, one table of rows of any of those kinds.
    subscribers: Subscribers<F, P>,
    /// What holds each kind of row of the table of entities to its own bound.
    subscriber_bounds: SubscriberBounds,
    write_filters: WriteFiltersKept<F, P>,
    /// What holds a plane's write filters to its own bound in the table the two planes share.
    plane_bounds: PlaneBounds,
    matching: MatchingListenersKept<F, P>,
    pending_gets: PendingGetsKept<F, P>,
    /// What holds each kind of get to its own bound in the table they share.
    #[cfg(feature = "liveliness-get")]
    get_bounds: GetBounds,
    /// At or before the earliest deadline of a standing get, past by one so that zero is none and
    /// the tables' zero bytes hold no deadline: lowered as gets begin, left where it is as they stop
    /// standing, and worked out again by the walk that finds it passed with no get expired
    /// ([`Self::next_expired_get`]), so a driver's wait reads it with no walk
    /// ([`Self::next_get_deadline`]).
    get_due: u64,
    /// How many gets their answer or their deadline ended and that are not retired yet: what a
    /// delivery that hands out their ends reads with no walk ([`Self::owes_ended_get`]).
    ended_gets: u16,
    /// How many snapshot answers named a get no longer pending ([`Self::snapshot_get`]).
    stale_answers: u16,
    /// What the consolidating gets hold back (`admit_reply`).
    #[cfg(feature = "storage-profile")]
    held: crate::reply_hold::HeldReplies<P>,
    /// The one handle to the rows of every table, on a policy whose set lends its tables their
    /// rows ([`Storage::ROWS_LENT_BY_SET`]), which the walk of the tables' description writes: of
    /// the provenance of the block they lie in, so a row read in place by a call made after the
    /// tables are let go is reached through no reference to them. Nothing elsewhere.
    rows: P::Lend<SessionRows<F, P>>,
}

/// The session's own tokens are the rows of its tokens' table, where the tables keep one: what a
/// peer's liveliness Interest is answered from, with no second table of them.
#[cfg(feature = "liveliness-token")]
impl<F: RowCallbacks, P: Storage> crate::declare::local_token::HeldTokens for SessionTables<F, P> {
    // A token is told to a face its links admit.
    fn each_token(&self, to: FaceLink, each: &mut dyn FnMut(u64, &str)) {
        for (_, row) in self.tokens().iter() {
            if row.links.admits(to) {
                each(u64::from(row.id), text(&row.key.key));
            }
        }
    }
}

/// The text of a key a row keeps.
fn text<Key: KeyBacking>(key: &Key) -> &str {
    key.as_str()
}

/// Whether an entity that hears `origin` hears what came from the session itself (`local`) or
/// from a peer.
fn admits(origin: Locality, local: bool) -> bool {
    if local {
        origin.allows_local()
    } else {
        origin.allows_remote()
    }
}

/// Whether a queryable on `queryable`, `complete` or not, answers a query on `key`: by
/// intersection, or, where only complete ones count, complete and including the key.
fn answers(queryable: &str, complete: bool, key: &str, complete_required: bool) -> bool {
    if complete_required {
        complete && includes(queryable, key)
    } else {
        keyexpr_intersects(queryable, key)
    }
}

#[cfg(feature = "keyexpr-includes")]
fn includes(superset: &str, subset: &str) -> bool {
    crate::keyexpr_match::keyexpr_includes(superset, subset)
}

/// Without the inclusion matcher a key includes only itself: never an inclusion that is not one.
#[cfg(not(feature = "keyexpr-includes"))]
fn includes(superset: &str, subset: &str) -> bool {
    superset == subset
}

/// A key a table refused to keep, as the declaration's refusal.
/// What a write filter is put as ([`SessionTables::put_filter`]): what it counts, the key it is
/// on, whether the session's own entities count, and the schema of its entity's encoding.
struct FilterAsk<'a> {
    plane: Plane,
    key: &'a str,
    count_local: bool,
    schema: Option<&'a [u8]>,
}

fn unkept(why: KeyUnkept) -> RegisterError {
    match why {
        KeyUnkept::TooLong => RegisterError::KeyexprTooLong,
        KeyUnkept::NoRoom => RegisterError::TableFull,
    }
}

/// What the row of a declaration says of its key: what the one insert of every kind reads off the
/// row it wrote ([`EntityPlace::put`]), a write filter's as an entity's.
trait KeyedRow {
    /// The key as the row keeps it, lent with its declaration ([`EntityKey::lent`]).
    fn row_key(&self) -> RowKey;
}

/// What a declared entity's row says of its declaration.
trait Entity: KeyedRow {
    fn entity_id(&self) -> EntityId;
    /// Retire what the row calls ([`RowCallback::retire`]): `true` when no call of it runs.
    fn retire(&self) -> bool;
    /// Whether the row, retired, has no call left running ([`RowCallback::drained`]).
    fn drained(&self) -> bool;
}

/// A write filter's key is lent with the one declaration its row holds, the one it is named by.
impl<Key: KeyBacking> KeyedRow for WriteFilterRow<Key> {
    fn row_key(&self) -> RowKey {
        RowKey::of(self.key.as_str(), self.own)
    }
}

impl<Key: KeyBacking, Cb: RowCallback> Entity for SubscriberRow<Key, Cb> {
    fn entity_id(&self) -> EntityId {
        self.id
    }
    fn retire(&self) -> bool {
        self.callback.retire()
    }
    fn drained(&self) -> bool {
        self.callback.drained()
    }
}

impl<Key: KeyBacking, Cb: RowCallback> KeyedRow for SubscriberRow<Key, Cb> {
    fn row_key(&self) -> RowKey {
        self.key.lent()
    }
}

/// A row whose undeclaration reads its retraction off it ([`Retracting`]): what it was keyed by,
/// and what the caller drops and the key the retraction holds once the row leaves the tables.
trait RetractedEntity: Entity {
    /// The key's backing.
    type Key: KeyBacking;
    /// What the caller drops where it holds no lock.
    type Callback;
    /// The key as the row keeps it.
    fn entity_key(&self) -> &EntityKey<Self::Key>;
    /// Its kind.
    fn entity_kind(&self) -> ListenerKind;
    /// The origin of the traffic it took, or answered.
    fn entity_origin(&self) -> Locality;
    /// Its callback and its key, the row let go of: the key for the retraction to name once the
    /// row went from the tables.
    fn into_parts(self) -> (Self::Callback, Self::Key);
    /// Whether its retraction names its key: a liveliness subscriber's is its Interest's Final,
    /// which names none.
    fn retracted_by_key(&self) -> bool;
}

impl<Key: KeyBacking, S, L, T, Q> RetractedEntity for SubscriberRow<Key, Listener<S, L, T, Q>>
where
    Listener<S, L, T, Q>: RowCallback,
{
    type Key = Key;
    type Callback = Listener<S, L, T, Q>;
    fn entity_key(&self) -> &EntityKey<Key> {
        &self.key
    }
    fn entity_kind(&self) -> ListenerKind {
        self.callback.kind()
    }
    fn entity_origin(&self) -> Locality {
        self.origin
    }
    fn into_parts(self) -> (Listener<S, L, T, Q>, Key) {
        (self.callback, self.key.key)
    }
    fn retracted_by_key(&self) -> bool {
        self.callback.tokens().is_none()
    }
}

/// The declarations a row holds, each once: the one its key is named by, and the one of the
/// entity's own key when that is another ([`EntityKey::holds`]).
pub type HeldKeyexprs = (Option<KeyexprHandle>, Option<KeyexprHandle>);

/// Take one hold of the declaration `handle` names off it: its id when that was the last, and the
/// declaration is gone.
// Out of line: each undeclaration inlined the release of its prefix's hold.
#[inline(never)]
fn release_keyexpr<P: Storage>(
    keyexprs: KeyexprsMut<'_, P>,
    handle: KeyexprHandle,
) -> Option<ExprId> {
    let entry = keyexprs.into_entry(handle)?;
    let row = entry.get()?;
    if !row.head.count.release() {
        return None;
    }
    let id = row.id();
    let _ = entry.discard();
    Some(id)
}

/// A declaration found with its row: the handle the table knows it by and the row it reads.
type FoundKeyexpr<'a, P> = Option<(
    KeyexprHandle,
    &'a KeyexprRow<<P as Storage>::Key, <P as Storage>::KeyLen>,
)>;

/// The declaration the wire names by `id` and its row: the one search of the declarations by id,
/// which every lookup that knows only the id reads.
#[inline(never)]
fn keyexpr_row_by_id<P: Storage>(keyexprs: KeyexprsRef<'_, P>, id: ExprId) -> FoundKeyexpr<'_, P> {
    keyexprs.iter().find(|(_, row)| row.id() == id)
}

/// What the undeclaration of an entity reads off its row before the row goes, apart from the
/// row's type: its id, the declarations it holds, whether it leaves its slot now, and the facts
/// its retraction is told by ([`Retracting`]), with the row's key held once more for a row a call
/// keeps in its slot.
struct RowRead<Key> {
    id: EntityId,
    holds: HeldKeyexprs,
    /// No call of the row runs, retired now: it leaves its slot at once.
    idle: bool,
    kind: ListenerKind,
    origin: Locality,
    wire: RetractionKey,
    names: Option<RetractionKey>,
    kept: Option<Key>,
}

/// Read off `row` what its undeclaration needs once the row went ([`RowRead`]), retiring what it
/// calls ([`Entity::retire`]). The retraction is read here, before the row's holds are let go of:
/// a declaration the row held last still names the key now.
fn read_row<P: Storage, R: RetractedEntity<Key = P::Key>>(
    keyexprs: KeyexprsRef<'_, P>,
    row: &R,
) -> RowRead<P::Key> {
    let idle = row.retire();
    let key = row.entity_key();
    let (wire, names) = retraction_names::<P>(keyexprs, key);
    RowRead {
        id: row.entity_id(),
        holds: key.holds(),
        idle,
        kind: row.entity_kind(),
        origin: row.entity_origin(),
        wire,
        names: names.filter(|_| row.retracted_by_key()),
        kept: (!idle).then(|| key.key.clone()),
    }
}

/// What [`undeclare_slot`] did to a row's slot and to the declarations the row held.
struct SlotUndeclared {
    /// The place of the row, whose slot is free again, for the caller to take the row out of
    /// once; `None` while a call of the row runs, which keeps it in its slot, retired.
    freed: Option<core::ptr::NonNull<u8>>,
    /// The id of the declaration the key was named by, when the row held it last.
    keyexpr: Option<ExprId>,
    /// The id of the declaration of the entity's own key, when the row held it last.
    named: Option<ExprId>,
}

/// Remove the entity row `handle` names from the table whose slots are `slots`, and its holds of
/// the declarations `holds` names: `None`, nothing removed, when it names no live row or a call of
/// it runs (`idle` false) and its pins are at their count's end.
// Out of line and of no row type: the one body of every kind's undeclaration, which each kind
// reaches by its row's read and its row's taking alone.
#[inline(never)]
fn undeclare_slot<P: Storage>(
    mut slots: RawSlots<'_>,
    mut keyexprs: KeyexprsMut<'_, P>,
    handle: RawHandle,
    idle: bool,
    (prefix, named): HeldKeyexprs,
) -> Option<SlotUndeclared> {
    // A row a call of which runs is kept, retired, for the call that ends last to let go of
    // (`release_*`).
    if !(idle || slots.pin(handle)) {
        return None;
    }
    let freed = match slots.remove(handle)? {
        RawRemoval::Freed(place) => Some(place),
        RawRemoval::AfterCalls => None,
    };
    Some(SlotUndeclared {
        freed,
        keyexpr: prefix.and_then(|prefix| release_keyexpr::<P>(keyexprs.reborrow(), prefix)),
        named: named.and_then(|named| release_keyexpr::<P>(keyexprs.reborrow(), named)),
    })
}

/// Remove the entity `handle` names from `table`, and its holds of the declarations it names
/// ([`undeclare_slot`]), with what its retraction names read off the row ([`Retracting`]). The
/// row's key goes to the retraction: moved out of a row that leaves its slot now, held once more
/// for one a call of which runs, which keeps its key in its slot until that call ends.
fn undeclare_retracted<'a, K: 'a, R, P>(
    mut table: SlotsMut<'a, K, R>,
    keyexprs: KeyexprsMut<'_, P>,
    handle: Handle<K>,
) -> Option<RetractedUndeclared<R::Callback, P::Key>>
where
    R: RetractedEntity<Key = P::Key>,
    P: Storage,
{
    let read = read_row::<P, _>(keyexprs.read(), table.get(handle)?);
    let gone = undeclare_slot::<P>(table.raw(), keyexprs, handle.erase(), read.idle, read.holds)?;
    let row = gone.freed.and_then(|place| {
        // SAFETY: the place of the row whose slot was just freed, which no take reached since;
        // the row is taken out once, leaving the `None` a free slot's row holds.
        unsafe { place.cast::<Option<R>>().as_ptr().replace(None) }
    });
    let (taken, key) = row.map(R::into_parts).unzip();
    let retraction = read.kept.or(key).map(|key| Retracting {
        kind: read.kind,
        origin: read.origin,
        wire: read.wire,
        names: read.names,
        key,
    });
    Some(Undeclared {
        id: read.id,
        taken,
        keyexpr: gone.keyexpr,
        named: gone.named,
        retraction,
    })
}

/// `key` as the wire carries it, by the declarations of `keyexprs` ([`SessionTables::wire_of`]).
// Out of line: each writer of a declaration and of its retraction inlined the lookup of its
// prefix and the cut of its suffix.
#[inline(never)]
fn wire_form<'k, P: Storage>(
    keyexprs: KeyexprsRef<'_, P>,
    key: &'k EntityKey<P::Key>,
) -> WireForm<'k> {
    wire_form_under::<P>(keyexprs, text(&key.key), key.prefix)
}

/// `whole` as the wire carries it, named by the declaration `prefix` of `keyexprs`, whose key
/// starts `whole`, while that declaration stands, and whole otherwise.
fn wire_form_under<'k, P: Storage>(
    keyexprs: KeyexprsRef<'_, P>,
    whole: &'k str,
    prefix: Option<KeyexprHandle>,
) -> WireForm<'k> {
    let literal = WireForm {
        mapping: 0,
        suffix: whole,
    };
    let Some(row) = prefix.and_then(|prefix| keyexprs.get(prefix)) else {
        return literal;
    };
    match whole.get(text(&row.key).len()..) {
        Some(suffix) => WireForm {
            mapping: row.id(),
            suffix,
        },
        None => literal,
    }
}

/// The form the key of the entity whose key is `key` is named by on the wire (a declaration
/// and the rest past it, or the whole key), and what its retraction names beside its id, by the declarations of `keyexprs`
/// ([`SessionTables::retraction_of`]).
fn retraction_names<P: Storage>(
    keyexprs: KeyexprsRef<'_, P>,
    key: &EntityKey<P::Key>,
) -> (RetractionKey, Option<RetractionKey>) {
    let form = wire_form::<P>(keyexprs, key);
    let names = match key.retraction {
        Retraction::ById => None,
        Retraction::AsAnnounced => Some(RetractionKey::declared(form.mapping, form.suffix)),
        // The declaration as the row holds it: its id while it stands, the whole key once it was
        // retracted whatever held it.
        Retraction::Named(named) => {
            let (mapping, rest) = named.names(text(&key.key));
            Some(match key.named.and_then(|held| keyexprs.get(held)) {
                Some(row) if mapping == row.id() => RetractionKey::declared(row.id(), rest),
                _ => RetractionKey::literal(),
            })
        }
    };
    (RetractionKey::declared(form.mapping, form.suffix), names)
}

/// Take out of `table` the next row at or after `cursor` that was removed while a call of it ran
/// and whose last call has ended since: its row, for the caller to drop where no lock is held. The
/// row's latch is the one mark that it waits ([`Entity::drained`]), so the rows that wait are
/// found by this walk and no list of them is kept beside the table.
fn release_drained<'a, K: 'a, R: Entity>(
    table: SlotsMut<'a, K, R>,
    cursor: &mut usize,
) -> Option<R> {
    release_drained_by(table, cursor, R::drained)
}

/// [`release_drained`] for a table whose rows are not declared entities (the pending gets),
/// `drained` reading the row's latch.
fn release_drained_by<'a, K: 'a, R>(
    mut table: SlotsMut<'a, K, R>,
    cursor: &mut usize,
    drained: impl Fn(&R) -> bool,
) -> Option<R> {
    let handle = loop {
        let (handle, row) = table.next_retired_from(cursor)?;
        if drained(row) {
            break handle;
        }
    };
    table.release(handle)
}

/// What a declaration reads and moves besides its own table.
struct Declaring<'a, P: Storage> {
    keys: &'a P::Keys,
    keyexprs: KeyexprsRef<'a, P>,
    /// The ids the row is numbered from; none for a row nothing names on the wire, numbered `0`,
    /// which no session hands out, so it spends none of the bounded ids.
    next_entity: Option<&'a mut EntityIds>,
}

impl<'a, P: Storage> Declaring<'a, P> {
    /// Admit an entity on `text` into `table`, as `form` asks: a slot of the table taken for its
    /// row, its key kept, the declarations the key names found and an id left for it; the first
    /// refusal met when one fails, with nothing kept. Nothing is held or numbered here, so a place
    /// dropped unput gives back nothing: [`EntityPlace::put`] numbers the row and takes its holds.
    fn admit<K, R, const N: usize>(
        self,
        table: &'a mut SlotMap<K, R, N, P>,
        lend: SlotsLend<R, N, P>,
        text: &str,
        form: KeyForm,
    ) -> Result<EntityPlace<'a, K, R, P>, RegisterError> {
        self.admit_if(true, table, lend, text, form)
    }

    /// [`Self::admit`] into a table that holds rows of several kinds, where the entity's kind has
    /// room under its own bound only when `room`.
    fn admit_if<K, R, const N: usize>(
        self,
        room: bool,
        table: &'a mut SlotMap<K, R, N, P>,
        lend: SlotsLend<R, N, P>,
        text: &str,
        form: KeyForm,
    ) -> Result<EntityPlace<'a, K, R, P>, RegisterError> {
        let Self {
            keys,
            keyexprs,
            next_entity,
        } = self;
        let admitted = admit_key::<P>(
            keys,
            keyexprs,
            next_entity.as_deref(),
            room && !table.is_full(),
            text,
            form,
        )?;
        // A table that has no slot after all (a growable one that could not grow) refuses as a
        // full one; the key is let go of here, and nothing was held or numbered.
        let vacant = table
            .lend_for_insert(lend)
            .into_vacant()
            .ok_or(RegisterError::TableFull)?;
        Ok(EntityPlace {
            vacant,
            ids: next_entity,
            key: admitted.key,
            holds: admitted.holds,
        })
    }
}

/// A declaration a row is to hold, found once at the row's admission: its handle and the count of
/// holders at its row's address, which the row's put takes the row's hold of.
#[derive(Clone, Copy)]
struct FoundDeclaration<'a> {
    handle: KeyexprHandle,
    count: &'a KeyexprCount,
}

impl FoundDeclaration<'_> {
    /// Give back a hold taken of the declaration: `None` where it is given back where it lies, the
    /// declaration's handle where it was its last, which a holder never gives back where it lies
    /// ([`KeyexprCount::release_shared`]): kept, for the caller to let go of through the table.
    fn give_back(self) -> Option<KeyexprHandle> {
        (!self.count.release_shared(self.handle)).then_some(self.handle)
    }
}

/// An entity's key as its admission kept it ([`admit_key`]), and the declarations it names whose
/// holds the row is to take: none of one the caller handed the row its hold of, and each once.
struct KeyAdmitted<'a, Key> {
    key: EntityKey<Key>,
    holds: [Option<FoundDeclaration<'a>>; 2],
}

/// `text` kept as a row keeps it, named on the wire as `form` asks where it can be, the
/// declarations it names found once each, into a table with room for its row (`room`) and with an
/// id left where the row is numbered (`next_entity`): the first refusal met when there is none,
/// with nothing kept. A declaration no longer declared is not held, and a retraction that named it
/// names the key whole.
// Out of line: one body admits every kind of entity, so each kind a build links adds only the
// insert of its own row (`EntityPlace::put`), not another copy of the key's admission.
#[inline(never)]
fn admit_key<'a, P: Storage>(
    keys: &P::Keys,
    keyexprs: KeyexprsRef<'a, P>,
    next_entity: Option<&EntityIds>,
    room: bool,
    text: &str,
    form: KeyForm,
) -> Result<KeyAdmitted<'a, P::Key>, RegisterError> {
    if !room {
        return Err(RegisterError::TableFull);
    }
    let found = |handle: KeyexprHandle, row: &'a KeyexprRow<P::Key, P::KeyLen>| FoundDeclaration {
        handle,
        count: &row.head.count,
    };
    let prefix = form.prefix.and_then(|prefix| {
        keyexprs
            .get(prefix)
            .filter(|row| text.starts_with(KeyBacking::as_str(&row.key)))
            .map(|row| found(prefix, row))
    });
    // The declaration of the entity's own key: the one the form states, at its handle, or else
    // the one a named retraction names, found by its id once, here, and held by handle from here
    // on.
    let named = form
        .own
        .and_then(|own| Some(found(own.handle, keyexprs.get(own.handle)?)))
        .or_else(|| match form.retraction {
            Retraction::Named(named) if named.mapping_id != 0 => {
                keyexpr_row_by_id::<P>(keyexprs, named.mapping_id)
                    .map(|(handle, row)| found(handle, row))
            }
            _ => None,
        });
    let key = KeyMaker::shared(keys, text).map_err(unkept)?;
    if next_entity.is_some_and(|ids| ids.next().is_none()) {
        return Err(RegisterError::IdsExhausted);
    }
    // A key the gate refuses is kept unproven, and each send of it judges it and refuses it as
    // before.
    #[cfg(all(feature = "outbound-key-canon", feature = "storage-profile"))]
    let proven = crate::keyexpr_canon::check_outbound_keyexpr_pico_safe(text).is_ok();
    // The hold the caller handed is counted already, and the row takes none of its own of it; a
    // declaration that is both the key's prefix and its own is held once.
    let handed = form.handed();
    let unhanded =
        |held: Option<FoundDeclaration<'a>>| held.filter(|held| Some(held.handle) != handed);
    let named_apart =
        named.filter(|named| prefix.map(|prefix| prefix.handle) != Some(named.handle));
    Ok(KeyAdmitted {
        key: EntityKey {
            key,
            prefix: prefix.map(|prefix| prefix.handle),
            named: named.map(|named| named.handle),
            retraction: form.retraction,
            #[cfg(all(feature = "outbound-key-canon", feature = "storage-profile"))]
            proven,
        },
        holds: [unhanded(prefix), unhanded(named_apart)],
    })
}

/// A hold of each of `wanted`, taken in turn: the row's once it is put. Refused where a count holds
/// as many holders as it can, as a row that named the declaration holding nothing would name one
/// its last counted holder's going retracts, with the hold taken before it given back; the refusal
/// names that hold where it was the declaration's last ([`FoundDeclaration::give_back`]), for the
/// caller to let go of through the session ([`Refused::kept`]). A declaration retracted since it
/// was found takes no hold, as one that went is held by nothing.
fn take_holds(wanted: [Option<FoundDeclaration<'_>>; 2]) -> Result<(), HeldKeyexprs> {
    let [first, second] = wanted;
    let first = match first.map(|found| (found, found.count.retain(found.handle))) {
        Some((found, Ok(()))) => Some(found),
        Some((_, Err(RowHoldRefused::Full))) => return Err((None, None)),
        Some((_, Err(RowHoldRefused::Released))) | None => None,
    };
    match second.map(|found| found.count.retain(found.handle)) {
        Some(Err(RowHoldRefused::Full)) => Err((first.and_then(FoundDeclaration::give_back), None)),
        Some(Ok(()) | Err(RowHoldRefused::Released)) | None => Ok(()),
    }
}

/// The id an entity is numbered by, taken from `ids` where its row spends one (`0` where it does
/// not), and a hold of each of `holds` ([`take_holds`]): what a put does before its row is
/// written, whatever the row. Refused for want of an id with nothing held, and for a full count
/// with the id given back and what the refusal kept ([`Refused::kept`]).
// Out of line: it is the same for every kind of row, so each kind a build links adds only the write
// of its own row (`EntityPlace::put`), not another copy of the numbering and the holds.
#[inline(never)]
fn number_and_hold(
    mut ids: Option<&mut EntityIds>,
    holds: [Option<FoundDeclaration<'_>>; 2],
) -> Result<EntityId, (RegisterError, HeldKeyexprs)> {
    let id = match ids.as_deref_mut() {
        // Found left by the admission, under the same borrow of the ids.
        Some(ids) => ids
            .take()
            .ok_or((RegisterError::IdsExhausted, (None, None)))?,
        None => 0,
    };
    if let Err(kept) = take_holds(holds) {
        if let Some(ids) = ids {
            ids.give_back(id);
        }
        return Err((RegisterError::KeyexprHoldsFull, kept));
    }
    Ok(id)
}

/// An entity admitted to its table ([`Declaring::admit`]): its key, the slot its row is written
/// in, the ids it is numbered from, and the declarations the key names, which its put holds.
/// Dropped unput, the slot is free again and the key let go of, and nothing was held or numbered.
struct EntityPlace<'a, K, R, P: Storage> {
    vacant: Vacant<'a, K, R>,
    ids: Option<&'a mut EntityIds>,
    key: EntityKey<P::Key>,
    holds: [Option<FoundDeclaration<'a>>; 2],
}

impl<K, R: KeyedRow, P: Storage> EntityPlace<'_, K, R, P> {
    /// Write the row `make` builds of the entity's id, its key and `carried`, what the caller
    /// handed it (its callback), in the slot taken for it: numbered, then holding the declarations
    /// its key names, each held once, here. Refused, with `carried` handed back, the id given back
    /// and nothing held but what [`Refused::kept`] names, where a count is full ([`take_holds`]).
    fn put<X>(
        self,
        carried: X,
        make: impl FnOnce(EntityId, EntityKey<P::Key>, X) -> R,
    ) -> Result<Declared<K>, Refused<X>> {
        let Self {
            vacant,
            ids,
            key,
            holds,
        } = self;
        let id = match number_and_hold(ids, holds) {
            Ok(id) => id,
            Err((why, kept)) => {
                return Err(Refused {
                    why,
                    callback: carried,
                    kept,
                })
            }
        };
        let (handle, row) = vacant.insert(make(id, key, carried));
        Ok(Declared {
            handle,
            id,
            key: row.row_key(),
        })
    }
}

/// What a row of the one table of entities keeps beside its key and its callback: its kind, which
/// the admission reads the kind's bound by, and the fields each kind reads: the origins a
/// subscriber hears or a queryable answers, whether a queryable answers for its whole key, whether
/// a liveliness subscriber asked for the tokens alive.
#[derive(Clone, Copy)]
struct RowFacts {
    kind: ListenerKind,
    origin: Locality,
    complete: bool,
    history: bool,
    /// The links the entity is limited to, every one for an entity that states no set.
    links: RowLinks,
}

impl RowFacts {
    /// A row of `kind` that reads none of them but its origin, on every link.
    const fn of_origin(kind: ListenerKind, origin: Locality) -> Self {
        Self {
            kind,
            origin,
            complete: false,
            history: false,
            links: RowLinks::ANY,
        }
    }
}

/// An entity admitted to the one table of entities ([`SessionTables::admit_subscriber`] and its
/// kin): its row is written, holding its callback, by [`Self::put`]. Dropped unput, nothing was
/// declared.
pub struct SubscriberPlace<'a, F: RowCallbacks, P: Storage> {
    place: EntityPlace<'a, kind::Subscriber, Subscriber<F, P>, P>,
    facts: RowFacts,
    epoch: &'a mut u64,
    declared: &'a mut u64,
}

impl<F: RowCallbacks, P: Storage> SubscriberPlace<'_, F, P> {
    /// Write the subscriber's row, calling `callback`, in the slot it was admitted to: it hears
    /// from here on. What it is declared as; refused, with `callback` handed back, as
    /// `EntityPlace::put` refuses.
    pub fn put(
        self,
        callback: F::Subscriber,
    ) -> Result<Declared<kind::Subscriber>, Refused<F::Subscriber>> {
        self.put_listener(callback, Listener::Samples)
    }

    /// Write the row of the kind the place was admitted as, its callback `carried` made into the
    /// row's by `into`, in the slot it was admitted to: the one write of every kind's row, so the
    /// table's insert is one body. A subscriber's moves the epoch a sample's match cache is read
    /// under; no other kind's row is reached by a sample. A refusal hands `carried` back.
    fn put_listener<X>(
        self,
        carried: X,
        into: impl FnOnce(X) -> SubscriberCallback<F>,
    ) -> Result<Declared<kind::Subscriber>, Refused<X>> {
        let RowFacts {
            kind,
            origin,
            complete,
            history,
            links,
        } = self.facts;
        let declared = self.place.put(carried, |id, key, carried| {
            let callback = into(carried);
            debug_assert_eq!(callback.kind(), kind, "admitted as another kind");
            SubscriberRow {
                facts: KeyFacts::of(key.as_str()),
                id,
                key,
                origin,
                complete,
                history,
                history_complete: Cell::new(false),
                loan: KeyLoan::zero(),
                links,
                callback,
            }
        })?;
        if kind == ListenerKind::Samples {
            *self.epoch = self.epoch.wrapping_add(1);
        }
        *self.declared = self.declared.wrapping_add(1);
        Ok(declared)
    }

    /// Write the row `callback` is the callback of, as [`Self::put_listener`] does, named by the
    /// table of its kind ([`DeclaredTable::of_listener`]): what the one declaration of every kind
    /// of the one table answers ([`SessionTables::declare_entity`]).
    fn put_entity(
        self,
        callback: SubscriberCallback<F>,
    ) -> Result<DeclaredEntity, Refused<SubscriberCallback<F>>> {
        let table = DeclaredTable::of_listener(self.facts.kind);
        let declared = self.put_listener(callback, |callback| callback)?;
        Ok(DeclaredEntity {
            row: DeclaredRow {
                table,
                row: declared.handle.to_bits(),
            },
            id: declared.id,
            key: declared.key,
        })
    }
}

impl<F: RowCallbacks, P: Storage> SessionTables<F, P> {
    /// Tables of no rows, each holding at most the build's bound. On the lent and the region
    /// policies tables made so are lent no rows and refuse every declaration; the arena or the
    /// region a session holds lends its tables theirs by a walk of their description
    /// ([`SessionTables::places`]).
    pub fn new() -> Self {
        Self::of(
            Default::default(),
            MatchMemo::new(
                <crate::limits::MatchMemoSlots as crate::limit_binding::LimitSpec>::DEFAULT,
            ),
        )
    }

    /// Tables of no rows, each holding at most the build's bound, their keys kept in `keys` and the
    /// subscribers' receive match cache `memo`.
    fn of(keys: P::Keys, memo: MatchMemo<P>) -> Self {
        Self {
            keys,
            next_entity: EntityIds::default(),
            next_expr: 1,
            subscriber_epoch: 0,
            declared_epoch: 0,
            memo,
            key_gate: KeyGate::of_build(),
            #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
            drops_interests: false,
            keyexprs: SlotMap::new(),
            subscribers: SlotMap::new(),
            subscriber_bounds: SubscriberBounds::UNBOUND,
            write_filters: <F::FilterPresence as Presence>::empty::<WriteFilters<P>>(),
            plane_bounds: PlaneBounds::UNBOUND,
            matching: <F::FilterPresence as Presence>::empty::<MatchingListeners<F, P>>(),
            pending_gets: <F::GetPresence as Presence>::empty::<PendingGets<F, P>>(),
            #[cfg(feature = "liveliness-get")]
            get_bounds: GetBounds::UNBOUND,
            get_due: 0,
            ended_gets: 0,
            stale_answers: 0,
            #[cfg(feature = "storage-profile")]
            held: crate::reply_hold::HeldReplies::default(),
            rows: Default::default(),
        }
    }

    /// Size the subscribers' receive match cache to the `MATCH_MEMO_SLOTS` the session's open
    /// resolved, `0` leaving it out, as [`crate::pubsub::SubscriberTable::limit_memo_to`] does: the
    /// keys it remembered are forgotten, and a table of the fixed policy keeps the build's
    /// `MATCH_MEMO_FIXED_SLOTS`.
    pub fn limit_memo_to(&mut self, slots: usize) {
        if !P::ENFORCES_CAPACITY {
            self.memo = MatchMemo::new(slots);
        }
    }

    /// How many distinct keys the subscribers' receive match cache remembers at once.
    pub fn memo_slot_count(&self) -> usize {
        self.memo.slot_count()
    }

    /// Replace the gate that decides which keys a message from a peer may be on, which starts as
    /// what the build's `key-set` policy states, as
    /// [`crate::pubsub::SubscriberTable::set_key_gate`] does: a closed image hands it the gate over
    /// its generated table. The counts of the gate it replaces are not carried over. The rows hold
    /// no entity of the image's, so a key of the set reaches the rows its pattern meets.
    pub fn set_key_gate(&mut self, gate: KeyGate<'static>) {
        self.key_gate = gate;
        // An answer a peer's side keeps for a key holds what the gate it replaces admitted.
        self.subscriber_epoch = self.subscriber_epoch.wrapping_add(1);
    }

    /// How many messages from a peer the key gate dropped, by reason: all zero for an open gate.
    pub const fn key_gate_refused(&self) -> crate::key_gate::Refused {
        self.key_gate.refused()
    }

    /// Admit a local declaration of an entity of `kind` on `key` by the key gate, before anything of
    /// it is recorded or told: a closed gate admits a key of the set on which the image declares an
    /// entity of that kind, and counts each refusal by its reason; an open gate admits every key.
    pub fn admit_declared(
        &mut self,
        key: &str,
        kind: crate::key_gate::EntityKind,
    ) -> Result<(), crate::key_gate::Refusal> {
        self.key_gate.admit_declared(key, kind).map(drop)
    }

    /// Whether the subscribers' one table holds a liveliness subscriber's rows: where the tables
    /// keep liveliness subscribers and the build lays their rows out.
    const LIVELINESS_ROWS: bool =
        <F::LivelinessPresence as Presence>::KEPT && LIVELINESS_ROWS_BUILT;

    /// Whether the one table of entities holds the session's own tokens' rows: where the tables
    /// keep tokens and the build lays their rows out.
    const TOKEN_ROWS: bool = <F::LivelinessPresence as Presence>::KEPT && TOKEN_ROWS_BUILT;

    /// Whether the one table of entities holds the session's own queryables' rows: where the
    /// tables keep queryables and the build lays their rows out.
    const QUERYABLE_ROWS: bool = <F::QueryablePresence as Presence>::KEPT && QUERYABLE_ROWS_BUILT;

    /// Whether the one table of entities holds rows of a kind besides the subscribers'.
    const OTHER_ROWS: bool = Self::LIVELINESS_ROWS || Self::TOKEN_ROWS || Self::QUERYABLE_ROWS;

    /// The rows of the one table of entities `rows` gives: a subscriber's each and, where the
    /// tables keep them, a liveliness subscriber's each, a token's each and a queryable's each.
    const fn subscriber_rows(rows: &TableRows) -> usize {
        let live = if Self::LIVELINESS_ROWS {
            rows.liveliness_subscribers
        } else {
            0
        };
        let tokens = if Self::TOKEN_ROWS { rows.tokens } else { 0 };
        let queryables = if Self::QUERYABLE_ROWS {
            rows.queryable_rows()
        } else {
            0
        };
        rows.subscribers
            .saturating_add(live)
            .saturating_add(tokens)
            .saturating_add(queryables)
    }

    /// The counts the lines of these tables' description are lent for `rows` ([`Self::places`]):
    /// [`TableRows::counts`], and the one table of entities lent the rows of the kinds these
    /// tables keep alone, none for a kind the build lays out that they keep none of.
    pub const fn row_counts(rows: &TableRows) -> RowCounts {
        rows.counts()
            .with(RowCount::EntityRows, Self::subscriber_rows(rows))
    }

    /// Whether the one table of entities holds rows of `kind` at all: a subscriber's always, each
    /// other kind's where the tables keep it and the build lays its rows out. Read where a kind is
    /// named as data, so a build that keeps none of a kind leaves every path of it out.
    const fn keeps(kind: ListenerKind) -> bool {
        match kind {
            ListenerKind::Samples => true,
            ListenerKind::Tokens => Self::LIVELINESS_ROWS,
            ListenerKind::Token => Self::TOKEN_ROWS,
            ListenerKind::Queries => Self::QUERYABLE_ROWS,
        }
    }

    /// Whether a row of `kind` is under its own bound in the one table of entities: the rows of
    /// its kind it holds are fewer than the bound the session's open gave, and, on a policy that
    /// enforces one, than the kind's build bound. Tables that keep no row of a kind besides the
    /// subscribers' hold subscribers alone, under the table's own rows.
    fn subscriber_kind_has_room(&self, kind: ListenerKind, cache: bool) -> bool {
        if !Self::keeps(kind) {
            return false;
        }
        if !Self::OTHER_ROWS {
            return true;
        }
        let (bound, built) = self.subscriber_bounds.of_kind(kind);
        let bound = if P::ENFORCES_CAPACITY {
            bound.min(built)
        } else {
            bound
        };
        if kind == ListenerKind::Queries {
            return self.queryables_have_room(bound, cache);
        }
        let held = self
            .subscribers()
            .iter()
            .filter(|(_, row)| row.callback.kind() == kind)
            .count();
        held < bound
    }

    /// Whether a queryable, a history cache's with `cache`, has a row: a cache's takes one of the
    /// share of rows kept for caches while one is free there; past it, and for an application's,
    /// the queryables of the common rows, `MAX_QUERYABLES` (`bound`), are an application's and
    /// every cache's past the share. The rows the open kept for caches are never an application's,
    /// so a lowered share leaves those it no longer covers idle rather than lend them to it.
    fn queryables_have_room(&self, bound: usize, cache: bool) -> bool {
        let (_, share) = self.subscriber_bounds.history();
        let (caches, applications) = self.queryables_held();
        if cache && caches < share {
            return true;
        }
        applications.saturating_add(caches.saturating_sub(share)) < bound
    }

    /// The queryables the one table of entities holds: the history caches', and the
    /// applications'.
    fn queryables_held(&self) -> (usize, usize) {
        self.subscribers()
            .iter()
            .filter(|(_, row)| row.callback.kind() == ListenerKind::Queries)
            .fold(
                (0, 0),
                |(caches, applications): (usize, usize), (_, row)| {
                    if row.history {
                        (caches.saturating_add(1), applications)
                    } else {
                        (caches, applications.saturating_add(1))
                    }
                },
            )
    }

    /// The rows the session's open kept for the queryables of history caches, the share of them
    /// the caches take now and the caches' queryables declared.
    pub fn history_queryables(&self) -> HistoryQueryables {
        let (reserved, share) = self.subscriber_bounds.history();
        HistoryQueryables {
            reserved,
            share,
            declared: self.queryables_held().0,
        }
    }

    /// State the share of the rows kept for history caches the caches take from now on: at most
    /// the rows the open kept, refused past them with nothing changed. A lower share keeps the
    /// caches already declared; the next cache past it takes a row of `MAX_QUERYABLES`, as an
    /// application's does, or is refused where none is free.
    pub fn share_history_queryables(&mut self, share: usize) -> Result<(), ShareRefused> {
        let (reserved, _) = self.subscriber_bounds.history();
        if share > reserved {
            return Err(ShareRefused { reserved });
        }
        self.subscriber_bounds.inverted_share = !share;
        Ok(())
    }

    /// The subscriber `handle` names, a subscriber's row alone.
    fn sample_row(&self, handle: SubscriberHandle) -> Option<&Subscriber<F, P>> {
        self.subscriber(handle)
            .filter(|row| row.callback.samples().is_some())
    }

    /// Undeclare the row of the subscribers' one table `handle` names, of either kind, its
    /// callback handed back: [`Self::undeclare_subscriber`] and its liveliness kin.
    fn undeclare_listener(
        &mut self,
        handle: SubscriberHandle,
    ) -> Option<RetractedUndeclared<SubscriberCallback<F>, P::Key>> {
        // The answer is handed back as it was made, so it is built once, in the caller's place.
        let (entities, keyexprs) = self.entities_and_keyexprs();
        let undeclared = undeclare_retracted::<_, _, P>(entities, keyexprs, handle);
        if undeclared.is_some() {
            self.subscriber_epoch = self.subscriber_epoch.wrapping_add(1);
            self.declared_epoch = self.declared_epoch.wrapping_add(1);
        }
        undeclared
    }

    /// Keep a row of each subscriber Interest a peer asks, for its FUTURE half and its AGGREGATE
    /// form, or answer it by subscription and keep nothing of it, as zenoh-pico's multicast answer
    /// does, as `keeps` says: the session's `interest-future` policy, told by the session's
    /// creator before a peer asks one. Tables told nothing keep them.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    pub fn keep_interests(&mut self, keeps: bool) {
        self.drops_interests = !keeps;
    }

    /// Hold each table to the rows `rows` gives it, under the build's bound.
    pub fn limit_to(&mut self, rows: &TableRows) {
        self.plane_bounds = PlaneBounds::of(rows);
        #[cfg(feature = "liveliness-get")]
        {
            self.get_bounds = GetBounds::of(rows);
        }
        self.keyexprs.limit_to(rows.keyexprs);
        self.subscriber_bounds = SubscriberBounds::of(rows);
        self.subscribers.limit_to(Self::subscriber_rows(rows));
        if let Some(table) =
            <F::FilterPresence as Presence>::get_mut::<WriteFilters<P>>(&mut self.write_filters)
        {
            table.limit_to(rows.write_filters());
        }
        if let Some(table) =
            <F::FilterPresence as Presence>::get_mut::<MatchingListeners<F, P>>(&mut self.matching)
        {
            table.limit_to(rows.matching_listeners);
        }
        if let Some(table) =
            <F::GetPresence as Presence>::get_mut::<PendingGets<F, P>>(&mut self.pending_gets)
        {
            table.limit_to(rows.pending_gets());
        }
    }

    // ---- key expressions -------------------------------------------------------------------

    /// Declare `key`, or hold the declaration of it the session made already once more.
    pub fn declare_keyexpr(&mut self, key: &str) -> Result<KeyexprDeclared, RegisterError> {
        self.declare_keyexpr_where(key, false, |_| true)
    }

    /// Declare `key` under an id `usable` admits: with `apart` a declaration of its own whatever
    /// the session holds, otherwise the declaration of it the session made already, held once more,
    /// when there is one. Refused with [`RegisterError::IdsExhausted`] when no id is left that is
    /// neither declared nor refused by `usable` (an id a dictionary of shared key ids names).
    // Out of line: the engine's key expression declaration measured smaller with it apart.
    #[inline(never)]
    pub fn declare_keyexpr_where(
        &mut self,
        key: &str,
        apart: bool,
        usable: impl Fn(ExprId) -> bool,
    ) -> Result<KeyexprDeclared, RegisterError> {
        self.declare_keyexpr_on(key, RowLinks::ANY, apart, usable)
    }

    /// [`Self::declare_keyexpr_where`] told to the links of `links` alone: the declaration the
    /// session made already of `key` on the same links is held once more, and a declaration of the
    /// key on other links, or on none, is not taken for it. So a declaration on a set is never
    /// taken for one on every link, which would name the key by an id the links outside the set
    /// were never told.
    #[inline(never)]
    pub fn declare_keyexpr_on(
        &mut self,
        key: &str,
        links: RowLinks,
        apart: bool,
        usable: impl Fn(ExprId) -> bool,
    ) -> Result<KeyexprDeclared, RegisterError> {
        // The row's count is read once, by the hold taken of it: a row stands with a holder, since
        // a holder at its address never lets go of the last hold (`KeyexprCount::release_shared`)
        // and a retraction removes the row it emptied, and a count that holds none even so takes no
        // hold, so the key is declared apart.
        let found = if apart {
            None
        } else {
            self.keyexprs()
                .iter()
                .find(|(_, row)| text(&row.key) == key && row.links == links)
                .map(|(handle, row)| (handle, row, row.head.count.retain(handle)))
        };
        match found {
            Some((handle, row, Ok(()))) => {
                return Ok(KeyexprDeclared {
                    handle,
                    id: row.id(),
                    new: false,
                    count: core::ptr::from_ref(&row.head.count) as usize,
                })
            }
            Some((_, _, Err(RowHoldRefused::Full))) => return Err(RegisterError::TableFull),
            Some((_, _, Err(RowHoldRefused::Released))) | None => {}
        }
        if self.keyexprs.is_full() {
            return Err(RegisterError::TableFull);
        }
        // A key longer than its row can state is refused as one longer than a row keeps.
        let key_len =
            <P::KeyLen as KeyLength>::of(key.len()).ok_or(RegisterError::KeyexprTooLong)?;
        let table = self.address();
        let kept = KeyMaker::shared(&self.keys, key).map_err(unkept)?;
        let id = self.mint_expr(usable).ok_or(RegisterError::IdsExhausted)?;
        // The first hold is taken on the row where it is put, with no second look at the table.
        let (handle, row) = self
            .keyexprs_for_insert()
            .into_insert_with_row(
                KeyexprRow {
                    key: kept,
                    head: KeyexprHead::new(id, key_len, table),
                    links,
                },
                core::convert::identity,
            )
            .map_err(|_| RegisterError::TableFull)?;
        row.head.count.first_hold(handle);
        Ok(KeyexprDeclared {
            handle,
            id,
            new: true,
            count: core::ptr::from_ref(&row.head.count) as usize,
        })
    }

    /// Let go of one hold of the declaration `handle` names: its id when that was the last, for
    /// its retraction to go on the wire.
    pub fn undeclare_keyexpr(&mut self, handle: KeyexprHandle) -> Option<ExprId> {
        release_keyexpr::<P>(self.keyexprs_mut(), handle)
    }

    /// Take one more hold of the declaration `handle` names, for a holder of it that is copied,
    /// with nothing on the wire: `false`, changing nothing, when it names no row now or the row
    /// holds as many as its count holds.
    pub fn retain_keyexpr(&self, handle: KeyexprHandle) -> bool {
        self.keyexpr(handle)
            .is_some_and(|row| row.head.count.retain(handle).is_ok())
    }

    /// Whether `head` is of a row of these tables: the address its row names as its tables'
    /// ([`KeyexprHead`]), which a row of another session's tables does not name.
    pub fn is_own_row(&self, head: &KeyexprHead<P::KeyLen>) -> bool {
        head.table == self.address()
    }

    /// The address of these tables, which each row of a declaration names as its tables'.
    fn address(&self) -> usize {
        self as *const Self as usize
    }

    /// Retract the declaration `handle` names whatever holds it: its id, for its retraction to go
    /// on the wire. An entity that named its key by it names it whole from here on
    /// ([`Self::wire_of`]).
    pub fn retract_keyexpr(&mut self, handle: KeyexprHandle) -> Option<ExprId> {
        let entry = self.keyexprs_mut().into_entry(handle)?;
        let row = entry.get()?;
        let id = row.id();
        // Its count goes to none first: a holder at the row's address takes no more hold of it and
        // gives its own back to the table, which finds the row gone.
        row.head.count.retract(handle);
        let _ = entry.discard();
        Some(id)
    }

    /// Retract every declaration's count at the session's close, each row left where it lies: a
    /// holder that copies its hold from here on takes none ([`RowHoldRefused::Released`] at the
    /// row's address), and one that gives its own back finds no count to take it from, so a hold
    /// kept past the close is judged by its row's word alone, with no reach of the session. The
    /// rows are not removed: a holder past the close still reads its count where it was.
    pub fn close_keyexpr_counts(&self) {
        for (handle, row) in self.keyexprs().iter() {
            row.head.count.retract(handle);
        }
    }

    /// The declaration `declared` names: its row while that row still holds its id, and the
    /// declaration the id names otherwise ([`Self::keyexpr_by_id`]), as for a holder that knows no
    /// row. Ids are minted apart from every declared one, so either way finds the same row. `None`
    /// for the id `0`, which names no declaration.
    pub fn keyexpr_at(&self, declared: KeyexprRef) -> Option<KeyexprHandle> {
        self.keyexpr_row_at(declared).map(|(handle, _)| handle)
    }

    /// [`Self::keyexpr_at`] with the row it found: the one lookup of a declaration a holder names,
    /// which a reader of the row's key reads it in, with no second look at the handle.
    #[inline(never)]
    fn keyexpr_row_at(&self, declared: KeyexprRef) -> FoundKeyexpr<'_, P> {
        if declared.id == 0 {
            return None;
        }
        let kept = declared.row.and_then(|row| {
            let kept = self.keyexpr(row)?;
            (kept.id() == declared.id).then_some((row, kept))
        });
        kept.or_else(|| keyexpr_row_by_id::<P>(self.keyexprs(), declared.id))
    }

    /// The declaration in row `row` when it declares the first bytes of `key`: its id and how many
    /// bytes of `key` it covers. `None` for a row that went and for one that declares another key,
    /// so a holder that names a row of another session's tables, or one whose generation moved on,
    /// names `key` whole. Wire names concatenate, so a row whose key is a prefix of `key` names
    /// `key` with its id and the rest, whoever holds it.
    pub fn declared_prefix(&self, row: KeyexprHandle, key: &str) -> Option<(ExprId, usize)> {
        let kept = self.keyexpr(row)?;
        let declared = kept.key();
        key.starts_with(declared)
            .then_some((kept.id(), declared.len()))
    }

    /// The declaration of an entity's own key its holder names (`own`, at the row it names), as
    /// the entity's form states it ([`KeyForm::owning`]): `handed` when the holder hands the
    /// entity's row the hold it took of it. `None` for the id `0` and for a declaration no longer
    /// standing.
    pub fn own_at(&self, own: KeyexprRef, handed: bool) -> Option<OwnDeclaration> {
        self.keyexpr_at(own)
            .map(|handle| OwnDeclaration { handle, handed })
    }

    /// The declaration the wire names by `id`: a search of the declarations, which a holder that
    /// keeps the row it found ([`Self::keyexpr_at`]) does not make.
    pub fn keyexpr_by_id(&self, id: ExprId) -> Option<KeyexprHandle> {
        keyexpr_row_by_id::<P>(self.keyexprs(), id).map(|(handle, _)| handle)
    }

    /// The form of an entity's key whose wire names the declaration `mapping_id` (`0` for none):
    /// named by that declaration while it stands, which the entity's row then holds, and retracted
    /// naming what `retraction` says beside the id.
    pub fn key_form(&self, mapping_id: ExprId, retraction: Retraction) -> KeyForm {
        self.key_form_at(KeyexprRef::by_id(mapping_id), retraction)
    }

    /// [`Self::key_form`] of a key whose declaration its holder names with its row.
    pub fn key_form_at(&self, declared: KeyexprRef, retraction: Retraction) -> KeyForm {
        KeyForm {
            prefix: self.keyexpr_at(declared),
            own: None,
            retraction,
        }
    }

    /// The next key expression id: from 1, past any still declared and any `usable` refuses;
    /// `None` when every id is one or the other.
    fn mint_expr(&mut self, usable: impl Fn(ExprId) -> bool) -> Option<ExprId> {
        for _ in 0..=usize::from(ExprId::MAX) {
            let id = self.next_expr.max(1);
            self.next_expr = id.wrapping_add(1);
            if usable(id) && !self.keyexprs().iter().any(|(_, row)| row.id() == id) {
                return Some(id);
            }
        }
        None
    }

    // ---- entity ids ------------------------------------------------------------------------

    /// The next entity id, for an entity the session numbers and keeps no row of here (a
    /// publisher, a querier, a get's Interest); `None` once every one has been handed out.
    // Out of line, as the engine's own taking of an id is: measured smaller apart.
    #[inline(never)]
    pub fn take_entity_id(&mut self) -> Option<EntityId> {
        self.next_entity.take()
    }

    /// The entity id the next declaration takes, `None` once every one has been handed out.
    pub fn next_entity_id(&self) -> Option<EntityId> {
        self.next_entity.next()
    }

    /// Hand out entity ids from `next` on, or none with `None`: for a host that carries a
    /// session's numbering over, and for a test that reaches the end of the space. No id is 0, so
    /// ids from 0 are ids from 1.
    pub fn entity_ids_from(&mut self, next: Option<EntityId>) {
        self.next_entity = EntityIds::from_next(next);
    }

    /// Mint key expression ids from `next` on, past the last to 1 as every mint goes on: for a
    /// test that reaches the wrap of the space without spending it.
    pub fn expr_ids_from(&mut self, next: ExprId) {
        self.next_expr = next;
    }

    /// `key` as the wire carries it: by the declaration its form names where it still stands,
    /// whole otherwise.
    pub fn wire_of<'k>(&self, key: &'k EntityKey<P::Key>) -> WireForm<'k> {
        wire_form::<P>(self.keyexprs(), key)
    }

    /// The key the write filter `row` filters on as the wire carries it: named by the declaration
    /// the row holds (`WriteFilterRow::own`) while that stands, and whole otherwise, as
    /// [`Self::wire_of`] names an entity's key.
    pub fn filter_wire_of<'k>(&self, row: &'k WriteFilterRow<P::Key>) -> WireForm<'k> {
        wire_form_under::<P>(self.keyexprs(), text(&row.key), row.own)
    }

    /// What the retraction of the entity whose key is `key` names beside its id, read against
    /// that key ([`RetractionKey::names`]): `None` for the id alone, and for a key retracted as
    /// it is announced, the declaration its row holds while that stands, the whole key otherwise.
    pub fn retraction_of(&self, key: &EntityKey<P::Key>) -> Option<RetractionKey> {
        retraction_names::<P>(self.keyexprs(), key).1
    }

    /// The key `key` names as the session sends it: its whole text, named on the wire by the
    /// declaration its row holds while that declaration stands, and whole otherwise
    /// ([`Self::wire_of`]). `None` for an empty key, which no row keeps.
    pub fn named<'k>(&self, key: &'k EntityKey<P::Key>) -> Option<NamedKey<'k>> {
        let whole = text(&key.key);
        let declared = key
            .prefix
            .and_then(|prefix| self.keyexpr(prefix))
            .and_then(|row| Some(Prefix::of(MappedId::new(row.id())?, text(&row.key))));
        let named = NamedKey::under_or_whole(whole, declared)?;
        #[cfg(all(feature = "outbound-key-canon", feature = "storage-profile"))]
        if key.proven {
            return Some(named.proven());
        }
        Some(named)
    }

    /// `key`, which the program names by the declaration the wire calls `id` (`0` for none), as
    /// the session sends it: named by that declaration while it stands and begins the key, and
    /// whole otherwise. `None` for an empty key.
    pub fn named_by<'k>(&self, key: &'k str, id: ExprId) -> Option<NamedKey<'k>> {
        self.named_at(key, KeyexprRef::by_id(id))
    }

    /// [`Self::named_by`] for a holder that names the declaration with its row: read there while
    /// that row still holds the id ([`Self::keyexpr_at`]).
    pub fn named_at<'k>(&self, key: &'k str, declared: KeyexprRef) -> Option<NamedKey<'k>> {
        let prefix = MappedId::new(declared.id).and_then(|mapped| {
            let (_, row) = self.keyexpr_row_at(declared)?;
            Some(Prefix::of(mapped, text(&row.key)))
        });
        NamedKey::under_or_whole(key, prefix)
    }

    // ---- entities --------------------------------------------------------------------------

    /// Admit a subscriber on `key`, hearing what `origin` admits, as `form` asks: its slot taken,
    /// its key kept and its id minted, or the first refusal met, with nothing kept and nothing of
    /// the caller's moved. Its row is written by [`SubscriberPlace::put`], which takes its
    /// callback, so a caller keeps the callback in its own place until the row is sure.
    pub fn admit_subscriber(
        &mut self,
        key: &str,
        origin: Locality,
        form: KeyForm,
    ) -> Result<SubscriberPlace<'_, F, P>, RegisterError> {
        self.admit_listener(
            key,
            form,
            RowFacts::of_origin(ListenerKind::Samples, origin),
        )
    }

    /// Admit an entity of the kind `facts` names on `key` to the one table of entities, as `form`
    /// asks, under its kind's own bound: the one admission of every kind, its row then written by
    /// [`SubscriberPlace::put_listener`] with `facts`.
    // Out of line: measured smaller apart from the engine's caller, as the declaration was, and
    // every kind's declaration is this one call.
    #[inline(never)]
    fn admit_listener(
        &mut self,
        key: &str,
        form: KeyForm,
        facts: RowFacts,
    ) -> Result<SubscriberPlace<'_, F, P>, RegisterError> {
        let room = self.subscriber_kind_has_room(facts.kind, facts.history);
        let (keyexprs, entities) = (self.keyexprs_lend(), self.subscribers_lend());
        let place = Declaring {
            keys: &self.keys,
            keyexprs: self.keyexprs.lend_ref(keyexprs),
            next_entity: Some(&mut self.next_entity),
        }
        .admit_if(room, &mut self.subscribers, entities, key, form)?;
        Ok(SubscriberPlace {
            place,
            facts,
            epoch: &mut self.subscriber_epoch,
            declared: &mut self.declared_epoch,
        })
    }

    /// Declare a subscriber on `key`, hearing what `origin` admits, its callback handed by value:
    /// [`Self::admit_subscriber`] and [`SubscriberPlace::put`], the callback back with a refusal.
    pub fn declare_subscriber(
        &mut self,
        key: &str,
        origin: Locality,
        form: KeyForm,
        callback: F::Subscriber,
    ) -> Result<Declared<kind::Subscriber>, Refused<F::Subscriber>> {
        match self.admit_subscriber(key, origin, form) {
            Ok(place) => place.put(callback),
            Err(why) => Err(Refused::new(why, callback)),
        }
    }

    /// Declare the entity `ask` names on `key`, of whichever kind it is: one answer for every
    /// kind, its row named by its table. Every kind of the one table of entities is the same
    /// declaration, its kind data: the ask read once into the row's facts and its callback, one
    /// admission under the kind's bound (`admit_listener`) and one write of the row
    /// (`SubscriberPlace::put_entity`), where zenoh-pico repeats one flow per kind
    /// (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_register_subscriber` and its kin). A
    /// refusal hands back what the caller drops ([`TakenRow`]), the callback it was handed among
    /// it. A write filter is numbered by its Interest's id, or, when it asks nothing, by an id it
    /// spends all the same, as zenoh-pico's `_z_add_interest` takes one before it decides whether
    /// to send.
    pub fn declare_entity(
        &mut self,
        key: &str,
        form: KeyForm,
        ask: EntityAsk<'_, F>,
    ) -> Result<DeclaredEntity, Refused<TakenRow<F>>> {
        self.declare_entity_on(key, form, ask, RowLinks::ANY)
    }

    /// [`Self::declare_entity`] of an entity limited to `links`: its row hears, answers and is
    /// told only through the faces whose link `links` admits. A write filter's row keeps `links`
    /// as the set its entity writes on ([`Self::limit_write_filter_links`]) and its Interest is
    /// told through those faces alone ([`Self::links_of`]); it counts every face whatever
    /// `links` says.
    pub fn declare_entity_on(
        &mut self,
        key: &str,
        form: KeyForm,
        ask: EntityAsk<'_, F>,
        links: RowLinks,
    ) -> Result<DeclaredEntity, Refused<TakenRow<F>>> {
        let (facts, callback) = match ask {
            EntityAsk::Subscriber { origin, callback } => (
                RowFacts::of_origin(ListenerKind::Samples, origin),
                Listener::Samples(callback),
            ),
            EntityAsk::Queryable {
                origin,
                complete,
                history,
                callback,
            } => (
                RowFacts {
                    kind: ListenerKind::Queries,
                    origin,
                    complete,
                    history,
                    links: RowLinks::ANY,
                },
                Listener::Queries(callback),
            ),
            // Tables that keep no token have no room for one.
            EntityAsk::Token => match <F::LivelinessPresence as Presence>::uncalled() {
                Some(uncalled) => (
                    RowFacts::of_origin(ListenerKind::Token, Locality::Any),
                    Listener::Token(uncalled),
                ),
                None => return Err(Refused::new(RegisterError::TableFull, TakenRow::Token)),
            },
            EntityAsk::LivelinessSubscriber { history, callback } => (
                RowFacts {
                    kind: ListenerKind::Tokens,
                    origin: Locality::Any,
                    complete: false,
                    history,
                    links: RowLinks::ANY,
                },
                Listener::Tokens(callback),
            ),
            EntityAsk::WriteFilter {
                plane,
                count_local,
                ask,
                schema,
            } => {
                let filter = FilterAsk {
                    plane,
                    key,
                    count_local,
                    schema,
                };
                return self
                    .put_filter(
                        filter,
                        ask.map_or(FilterNumber::Spends, FilterNumber::Asks),
                        // A filter's own declaration is the one its key is named by, its hold the
                        // caller's where the caller hands that one.
                        form.prefix.map(|prefix| OwnDeclaration {
                            handle: prefix,
                            handed: form.handed() == Some(prefix),
                        }),
                        FilterOwner::Entity,
                        links,
                    )
                    .map(Declared::entity)
                    .map_err(|why| Refused::new(why, TakenRow::WriteFilter));
            }
        };
        let facts = RowFacts { links, ..facts };
        match self.admit_listener(key, form, facts) {
            Ok(place) => place
                .put_entity(callback)
                .map_err(|refused| refused.taking(TakenRow::of_listener)),
            Err(why) => Err(Refused::new(why, TakenRow::of_listener(callback))),
        }
    }

    /// Undeclare the subscriber `handle` names, its callback handed back. The row leaves every
    /// lookup now and no call of it begins. When a call of its callback runs
    /// ([`Self::begin_entity`]) nothing is handed back here: the call that ends last lets the
    /// row go ([`Self::release_entity`]), so the undeclaring caller returns only once
    /// `subscribers().holds_slot(handle)` is false, after the last call has returned and the row,
    /// with its callback, was dropped (P11). The same holds for every kind with a callback. What
    /// its retraction names is read off the row it removes ([`Retracting`]), with the row's key,
    /// which the retraction holds past the row whether the row left its slot or a call keeps it
    /// there.
    pub fn undeclare_subscriber(
        &mut self,
        handle: SubscriberHandle,
    ) -> Option<RetractedUndeclared<F::Subscriber, P::Key>> {
        // A handle of a liveliness subscriber's row undeclares nothing here.
        self.sample_row(handle)?;
        let undeclared = self.undeclare_listener(handle)?;
        Some(Undeclared {
            id: undeclared.id,
            taken: undeclared.taken.and_then(Listener::into_samples),
            keyexpr: undeclared.keyexpr,
            named: undeclared.named,
            retraction: undeclared.retraction,
        })
    }

    /// Declare a queryable on `key`, answering what `origin` admits, `complete` or not.
    pub fn declare_queryable(
        &mut self,
        key: &str,
        origin: Locality,
        complete: bool,
        form: KeyForm,
        callback: F::Queryable,
    ) -> Result<Declared<kind::Queryable>, Refused<F::Queryable>> {
        // Tables that keep no queryable have no room for one.
        let facts = RowFacts {
            kind: ListenerKind::Queries,
            origin,
            complete,
            history: false,
            links: RowLinks::ANY,
        };
        match self.admit_listener(key, form, facts) {
            Ok(place) => place
                .put_listener(callback, Listener::Queries)
                .map(Declared::retag),
            Err(why) => Err(Refused::new(why, callback)),
        }
    }

    /// Undeclare the queryable `handle` names, its callback handed back, as a subscriber is
    /// ([`Self::undeclare_subscriber`]): what its retraction names is read off the row it removes,
    /// with the row's key.
    pub fn undeclare_queryable(
        &mut self,
        handle: QueryableHandle,
    ) -> Option<RetractedUndeclared<F::Queryable, P::Key>> {
        // A handle of a row of another kind undeclares nothing here.
        self.queryables().get(handle)?;
        let undeclared = self.undeclare_listener(handle.tag())?;
        Some(Undeclared {
            id: undeclared.id,
            taken: undeclared.taken.and_then(Listener::into_queries),
            keyexpr: undeclared.keyexpr,
            named: undeclared.named,
            retraction: undeclared.retraction,
        })
    }

    /// Declare a liveliness token on `key`. A token calls nothing, so its refusal hands back
    /// nothing but what it kept ([`Refused::kept`]).
    pub fn declare_token(
        &mut self,
        key: &str,
        form: KeyForm,
    ) -> Result<Declared<kind::Token>, Refused<()>> {
        // Tables that keep no token have no room for one.
        let Some(uncalled) = <F::LivelinessPresence as Presence>::uncalled() else {
            return Err(Refused::new(RegisterError::TableFull, ()));
        };
        let facts = RowFacts::of_origin(ListenerKind::Token, Locality::Any);
        match self.admit_listener(key, form, facts) {
            Ok(place) => place
                .put_listener((), |()| Listener::Token(uncalled))
                .map(Declared::retag),
            Err(why) => Err(Refused::new(why, ())),
        }
    }

    /// Undeclare the liveliness token `handle` names, as a subscriber is
    /// ([`Self::undeclare_subscriber`]): what its retraction names is read off the row it removes,
    /// with the row's key. A token has no callback, so no call keeps its row, and nothing else of
    /// the row is handed back.
    pub fn undeclare_token(
        &mut self,
        handle: TokenHandle,
    ) -> Option<RetractedUndeclared<(), P::Key>> {
        // A handle of a row of another kind undeclares nothing here.
        self.tokens().get(handle)?;
        Some(self.undeclare_listener(handle.tag())?.taking(|_| ()))
    }

    /// Declare a liveliness subscriber on `key`, asking for the tokens alive now with `history`.
    pub fn declare_liveliness_subscriber(
        &mut self,
        key: &str,
        history: bool,
        form: KeyForm,
        callback: F::LivelinessSubscriber,
    ) -> Result<Declared<kind::LivelinessSubscriber>, Refused<F::LivelinessSubscriber>> {
        // Tables that keep no liveliness subscriber have no room for one.
        let facts = RowFacts {
            kind: ListenerKind::Tokens,
            origin: Locality::Any,
            complete: false,
            history,
            links: RowLinks::ANY,
        };
        match self.admit_listener(key, form, facts) {
            Ok(place) => place
                .put_listener(callback, Listener::Tokens)
                .map(Declared::retag),
            Err(why) => Err(Refused::new(why, callback)),
        }
    }

    /// Undeclare the liveliness subscriber `handle` names, its callback handed back: its id is its
    /// Interest's, whose Final goes on the wire.
    pub fn undeclare_liveliness_subscriber(
        &mut self,
        handle: LivelinessSubscriberHandle,
    ) -> Option<Undeclared<F::LivelinessSubscriber>> {
        // A handle of a subscriber's row undeclares nothing here.
        self.liveliness_subscribers().get(handle)?;
        // Its retraction is its Interest's Final, which names no key: what its row's key would
        // name is let go of here, with the key.
        let undeclared = self.undeclare_listener(handle.tag())?;
        Some(Undeclared {
            id: undeclared.id,
            taken: undeclared.taken.and_then(Listener::into_tokens),
            keyexpr: undeclared.keyexpr,
            named: undeclared.named,
            retraction: (),
        })
    }

    /// The id of the entity `row` names and the declarations its row holds, the one its key is
    /// named by and the one of its own key ([`EntityKey::holds`]): read before it is undeclared,
    /// for a caller that tells the peers of a row of any kind by one body. `None` for a row that
    /// stands no more, a row of a table the tables do not keep, and a row of a table that holds
    /// no entity (the key expressions, the write filters).
    pub fn entity_of(&self, row: DeclaredRow) -> Option<(EntityId, HeldKeyexprs)> {
        let found = self.entity_row(row)?;
        Some((found.id, found.key.holds()))
    }

    /// The links the entity `row` names is limited to, which it is told through and retracted
    /// from: a key expression's declaration's own (`Self::declare_keyexpr_on`); a write filter's
    /// set (`Self::limit_write_filter_links`), which its Interest is told through; every link for
    /// a row that stands no more.
    pub fn links_of(&self, row: DeclaredRow) -> RowLinks {
        match row.table {
            DeclaredTable::Keyexprs => KeyexprHandle::from_bits(row.row)
                .and_then(|handle| self.keyexpr(handle))
                .map_or(RowLinks::ANY, |found| found.links),
            DeclaredTable::Interests => row
                .handle::<kind::WriteFilter>()
                .and_then(|handle| self.kept_write_filter(handle))
                .map_or(RowLinks::ANY, WriteFilterRow::links),
            _ => self
                .entity_row(row)
                .map_or(RowLinks::ANY, |found| found.links),
        }
    }

    /// The key of the entity `row` names, as its row keeps it ([`RowKey`]), lent with the
    /// declaration the row holds that the key is lent with ([`EntityKey::lent`]): read where the
    /// row holds it, for an ABI that names the entity by its row and keeps no copy of either.
    /// `None` as [`Self::entity_of`] answers none.
    pub fn entity_key(&self, row: DeclaredRow) -> Option<RowKey> {
        Some(self.entity_row(row)?.key.lent())
    }

    /// The words the ABI that declared the entity `row` names keeps in its row ([`KeyLoan`]),
    /// where they lie: zero until that ABI writes them, and at this address while the row stands.
    /// `None` as [`Self::entity_of`] answers none.
    pub fn entity_key_loan(
        &self,
        row: DeclaredRow,
    ) -> Option<core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>> {
        Some(self.entity_row(row)?.loan.words())
    }

    /// The entity whose row's own words ([`KeyLoan`]) lie at `words`, read back from their address:
    /// the row is the one the one table of entities keeps at the place over that address (the
    /// table's base and stride, or its chunk's, [`SlotsRef::handle_over`]), named as its declaration
    /// named it, by its kind's table. `None` for words of no standing row, and for an address in a
    /// row that is not its words'.
    pub fn entity_of_key_loan(
        &self,
        words: core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>,
    ) -> Option<DeclaredRow> {
        self.entity_over(words).map(|(handle, found)| DeclaredRow {
            table: DeclaredTable::of_listener(found.callback.kind()),
            row: handle.to_bits(),
        })
    }

    /// The key of the row whose own words ([`KeyLoan`]) lie at `words`, an entity's or a write
    /// filter's, read where the row keeps it: one lookup of each table, the row found by the
    /// words' address read for its key as it is found. `None` for words of no standing row.
    pub fn key_of_loan(
        &self,
        words: core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>,
    ) -> Option<RowKey> {
        match self.entity_over(words) {
            Some((_, found)) => Some(found.key.lent()),
            None => self.filter_over(words).map(|(_, found)| found.lent_key()),
        }
    }

    /// The row of the one table of entities whose own words lie at `words`, with its handle.
    fn entity_over(
        &self,
        words: core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>,
    ) -> Option<(SubscriberHandle, &Subscriber<F, P>)> {
        let handle = self
            .subscribers()
            .handle_over(words.as_ptr().cast_const().cast())?;
        let found = self.subscriber(handle)?;
        (found.loan.words() == words).then_some((handle, found))
    }

    /// The write filter's row whose own words lie at `words`, with its handle, where the tables
    /// keep write filters.
    fn filter_over(
        &self,
        words: core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>,
    ) -> Option<(WriteFilterHandle, &WriteFilterRow<P::Key>)> {
        let filters = self.kept_write_filters()?;
        let handle = filters.handle_over(words.as_ptr().cast_const().cast())?;
        let found = filters.get(handle)?;
        (found.loan.words() == words).then_some((handle, found))
    }

    /// The write filter whose row's own words ([`KeyLoan`]) lie at `words`, read back from their
    /// address as [`Self::entity_of_key_loan`] reads an entity's, in the write filters' table:
    /// the loan of the key of a publisher or a querier, whose row is its filter's. `None` for
    /// words of no standing filter's row, an address in a row that is not its words', and tables
    /// that keep no write filter.
    pub fn filter_of_key_loan(
        &self,
        words: core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>,
    ) -> Option<WriteFilterHandle> {
        self.filter_over(words).map(|(handle, _)| handle)
    }

    /// The row of the one table of entities `row` names, of the kind its table's name says, read
    /// by one lookup whichever kind it is: `None` for a row that stands no more, a row of another
    /// kind, and a table that holds no entity (the key expressions, the write filters).
    // Out of line: each reader of an entity by its row inlined the kind check and the lookup.
    #[inline(never)]
    fn entity_row(&self, row: DeclaredRow) -> Option<&Subscriber<F, P>> {
        let kind = row.table.listener()?;
        // A kind the tables keep no row of names none, read before the table is.
        if !Self::keeps(kind) {
            return None;
        }
        self.subscriber(SubscriberHandle::from_bits(row.row)?)
            .filter(|found| found.callback.kind() == kind)
    }

    /// Undeclare the entity `row` names, of whichever kind its table keeps, as that kind's own
    /// undeclaration does ([`Self::undeclare_subscriber`] and its kin): one answer for every kind,
    /// what the caller drops a [`TakenRow`]. A liveliness subscriber's retraction is its
    /// Interest's Final, which names no key, so its answer names none. `None` where that kind's
    /// undeclaration answers none, and for a row of a table that holds no entity. Out of line: an
    /// entity's undeclaration and the session's end each take a row through it, and each carried
    /// the answer's making again, field by field.
    #[inline(never)]
    pub fn undeclare_row(
        &mut self,
        row: DeclaredRow,
    ) -> Option<RetractedUndeclared<TakenRow<F>, P::Key>> {
        // One table holds every kind of entity: the row's callback says which it is, whichever
        // of their names its word gives, so a walk of the table's slots undeclares every row it
        // finds. A liveliness subscriber's row reads no retraction of its key off itself
        // (`RetractedEntity::retracted_by_key`).
        row.table.listener()?;
        let handle = SubscriberHandle::from_bits(row.row)?;
        Some(
            self.undeclare_listener(handle)?
                .taking(TakenRow::of_listener),
        )
    }

    /// What a peer is told of the entity `row` names, read off its row: a subscriber's, a
    /// queryable's (with its completeness) or a token's declaration. `None` for a row that stands
    /// no more, a table the tables do not keep, and a row told otherwise or not at all (a
    /// liveliness subscriber is told as its Interest; a key expression and a write filter are not
    /// entities).
    pub fn declaration_of(&self, row: DeclaredRow) -> Option<EntityDeclaration<'_, P::Key>> {
        use crate::declare_form::GroupDeclaration;
        let found = self.entity_row(row)?;
        // A token's row keeps the origin it was declared with, any.
        let what = match found.callback.kind() {
            ListenerKind::Samples => GroupDeclaration::Subscriber,
            ListenerKind::Queries => GroupDeclaration::Queryable {
                complete: found.complete,
            },
            ListenerKind::Token => GroupDeclaration::Token,
            ListenerKind::Tokens => return None,
        };
        Some(EntityDeclaration {
            id: found.id,
            key: &found.key,
            origin: found.origin,
            what,
        })
    }

    /// Whether the table of `row` still holds it in a slot, live or retired while a call of it
    /// runs ([`SlotsRef::holds_slot`]): the wait of an undeclaration of any kind, read through the
    /// slots of its table alone.
    pub fn holds_row(&self, row: DeclaredRow) -> bool {
        self.slots_of(row.table).holds(row.row)
    }

    // ---- write filters, the Interests they hold, and matching listeners --------------------

    /// Declare the write filter of a publisher or a querier on `key`, its Interest naming `key`
    /// whole ([`InterestName::whole`]).
    pub fn declare_write_filter(
        &mut self,
        plane: Plane,
        key: &str,
        count_local: bool,
    ) -> Result<Watching<kind::WriteFilter>, RegisterError> {
        self.declare_write_filter_as(
            plane,
            key,
            count_local,
            Some(InterestName::whole(key)),
            None,
        )
    }

    /// Whether a write filter of `plane` declared for `owner` finds room under its own bound in
    /// `filters`, the table they all share: the filters of its owner it holds are fewer than the
    /// bound. An entity's are counted by their plane's kind, a key listener's all together.
    fn plane_has_room(
        &self,
        filters: WriteFiltersRef<'_, P>,
        plane: Plane,
        owner: FilterOwner,
    ) -> bool {
        let kind = plane.interest_kind();
        let held = filters
            .iter()
            .filter(|(_, row)| {
                row.owner.bound_with(owner)
                    && (owner != FilterOwner::Entity || row.plane.interest_kind() == kind)
            })
            .count();
        held < self.plane_bounds.of_filter(plane, owner)
    }

    /// Declare the write filter of a publisher or a querier on `key`, holding an Interest named as
    /// `ask` says, or none for a filter that asks the peers nothing, and `own`, the declaration the
    /// entity's key is named by, until it is undeclared. One no longer declared is not held; one
    /// whose count holds as many holders as it can refuses the filter
    /// ([`RegisterError::KeyexprHoldsFull`]), keeping nothing, unless the caller hands the row the
    /// hold it took ([`OwnDeclaration::handed`]), which the count holds already: the row then takes
    /// none of its own, and a refusal leaves the hold with the caller.
    pub fn declare_write_filter_as(
        &mut self,
        plane: Plane,
        key: &str,
        count_local: bool,
        ask: Option<InterestName<'_>>,
        own: Option<OwnDeclaration>,
    ) -> Result<Watching<kind::WriteFilter>, RegisterError> {
        self.declare_filter(plane, key, count_local, ask, own, FilterOwner::Entity)
    }

    /// [`Self::declare_write_filter_as`] for `owner`: an entity, or the matching listener declared
    /// on a key.
    fn declare_filter(
        &mut self,
        plane: Plane,
        key: &str,
        count_local: bool,
        ask: Option<InterestName<'_>>,
        own: Option<OwnDeclaration>,
        owner: FilterOwner,
    ) -> Result<Watching<kind::WriteFilter>, RegisterError> {
        let asks = ask.is_some();
        let number = ask.map_or(FilterNumber::Quiet, FilterNumber::Asks);
        let ask = FilterAsk {
            plane,
            key,
            count_local,
            schema: None,
        };
        self.put_filter(ask, number, own, owner, RowLinks::ANY)
            .map(|declared| Watching {
                handle: declared.handle,
                interest: asks.then_some(OpenedInterest {
                    handle: declared.handle,
                    id: declared.id,
                }),
            })
    }

    /// Put the write filter of `plane` on `key` for `owner` as every entity is put: admitted by
    /// the one admission ([`Declaring::admit`]), which keeps its key, finds room for a hold of
    /// `own`, the declaration its key is named by, and takes its id, and written by the one insert
    /// ([`EntityPlace::put`]), which takes no hold of `own` when the caller hands the row the one
    /// it took ([`OwnDeclaration::handed`]). The id is its Interest's when it asks one (`number`), one Interest
    /// for each filter, as zenoh-pico adds one for each write filter whatever is open on the same
    /// key already; one that asks none takes an id only where it is numbered all the same
    /// ([`FilterNumber`]). Refused, keeping nothing and spending no id, when the table or its
    /// owner's bound has no room, or the name of its Interest, its key, its declaration or
    /// `schema`, the schema of its entity's encoding, cannot be kept.
    fn put_filter(
        &mut self,
        ask: FilterAsk<'_>,
        number: FilterNumber<'_>,
        own: Option<OwnDeclaration>,
        owner: FilterOwner,
        links: RowLinks,
    ) -> Result<Declared<kind::WriteFilter>, RegisterError> {
        let FilterAsk {
            plane,
            key,
            count_local,
            schema,
        } = ask;
        // Tables that keep no write filter have no room for one, nor has an owner at its own
        // bound, whatever room the table they share has left.
        match (self.write_filters_table(), self.kept_write_filters()) {
            (Some(table), Some(filters))
                if !table.is_full() && self.plane_has_room(filters, plane, owner) => {}
            _ => return Err(RegisterError::TableFull),
        }
        // A filter that asks nothing spends an id all the same unless it is quiet, and its row
        // keeps it.
        let spends = !matches!(number, FilterNumber::Quiet);
        // The Interest's name is read off the key before the admission, which takes the id last.
        let name = match number {
            FilterNumber::Asks(name) => {
                Some(kept_name(key, name).ok_or(RegisterError::KeyexprTooLong)?)
            }
            FilterNumber::Spends | FilterNumber::Quiet => None,
        };
        // The schema is kept where the keys are before the admission, which then cannot take back
        // what it took; a refused admission lets it go with the closure that would have kept it.
        let schema = schema
            .map(|bytes| KeyMaker::bytes(&self.keys, bytes))
            .transpose()
            .map_err(unkept)?;
        let (keyexprs, filters_lend) = (self.keyexprs_lend(), self.write_filters_lend());
        let filters =
            <F::FilterPresence as Presence>::get_mut::<WriteFilters<P>>(&mut self.write_filters)
                .ok_or(RegisterError::TableFull)?;
        // A filter's retraction is its Interest's Final, which names no key, and its row holds
        // the one declaration its key is named by: the caller's own hold of it where the caller
        // hands it.
        let form = KeyForm {
            prefix: own.map(|own| own.handle),
            own: own.filter(|own| own.handed),
            retraction: Retraction::ById,
        };
        let place = Declaring {
            keys: &self.keys,
            keyexprs: self.keyexprs.lend_ref(keyexprs),
            next_entity: spends.then_some(&mut self.next_entity),
        }
        .admit(filters, filters_lend, key, form)?;
        let declared = place.put((), |id, key, ()| WriteFilterRow {
            plane,
            named: match name {
                Some(name) => FilterName::Asks(HeldInterest {
                    id,
                    mapping_id: name.mapping_id,
                    aggregate: name.aggregate,
                    suffix: name.suffix,
                }),
                None if spends => FilterName::Spent(id),
                None => FilterName::Quiet,
            },
            key: key.key,
            own: key.prefix,
            count_local,
            owner,
            listeners: 0,
            loan: KeyLoan::zero(),
            facts: FilterFacts::zero(),
            schema,
            matching: Cell::new(false),
            verdict: Cell::new(None),
            links: Cell::new(links),
            #[cfg(feature = "publish-statements")]
            node: Cell::new(None),
            #[cfg(feature = "alloc")]
            plain: Cell::new(None),
            #[cfg(all(feature = "alloc", feature = "codec-push"))]
            planned: Cell::new(None),
        });
        // A filter's row holds one declaration at most, the one its key is named by (its own is
        // that one, or none), so its refusal took no hold before the one refused and keeps none.
        let declared = declared.map_err(|refused| {
            debug_assert_eq!(refused.kept, (None, None), "a filter holds one declaration");
            refused.why
        })?;
        self.declared_epoch = self.declared_epoch.wrapping_add(1);
        Ok(declared)
    }

    /// Undeclare the write filter `handle` names, and every matching listener declared on it:
    /// `each` is handed each listener's handle and its removal, the row when no call of it runs,
    /// else [`Removal::AfterCalls`], when the call that ends last lets it go
    /// ([`Self::release_matching_listener`]). The row's hold of the declaration its key is named
    /// by goes to the caller ([`FilterUnwatched::held`]); the row itself is dropped where it lies.
    pub fn undeclare_write_filter(
        &mut self,
        handle: WriteFilterHandle,
        mut each: impl FnMut(MatchingListenerHandle, Removal<Matching<F>>),
    ) -> Option<FilterUnwatched> {
        self.kept_write_filter(handle)?;
        let mut cursor = 0usize;
        while let Some((listener, owned)) = self
            .kept_matching()
            .and_then(|matching| matching.next_from(&mut cursor))
            .map(|(listener, row)| (listener, row.filter == handle))
        {
            if owned {
                if let Some(removal) = self.retire_matching_listener(listener) {
                    each(listener, removal);
                }
            }
        }
        self.discard_write_filter(handle)
    }

    /// Undeclare the write filter `handle` names, of whose listeners none is left: its row
    /// dropped where it lies, and the row's hold of the declaration its key is named by handed to
    /// the caller ([`FilterUnwatched::held`]).
    fn discard_write_filter(&mut self, handle: WriteFilterHandle) -> Option<FilterUnwatched> {
        let (interest_final, spent, own) = {
            let row = self.kept_write_filter(handle)?;
            let interest_final = match row.named {
                FilterName::Asks(held) => Some(held.id),
                FilterName::Spent(_) | FilterName::Quiet => None,
            };
            (interest_final, row.named.spent(), row.own)
        };
        // Its key is the arena's and its drop no program's, so it goes where it lies, with no copy
        // of the row moved out to be dropped by the caller under the same lock.
        self.kept_write_filters_mut()?.discard(handle)?;
        self.declared_epoch = self.declared_epoch.wrapping_add(1);
        Some(FilterUnwatched {
            interest_final,
            spent,
            held: own,
        })
    }

    /// [`Self::undeclare_write_filter`] handing no caller the listeners it lets go of: one body
    /// for every caller that takes none, where each passed a closure of its own and so held a
    /// copy of the walk over the listeners.
    #[inline(never)]
    pub fn undeclare_write_filter_quietly(
        &mut self,
        handle: WriteFilterHandle,
    ) -> Option<FilterUnwatched> {
        self.undeclare_write_filter(handle, |_, _| {})
    }

    /// Declare a matching listener on the write filter `filter`, whose kind, key and Interest it
    /// reads and with which it goes: it asks the peers nothing of its own, as zenoh-pico's
    /// listener is a callback of its entity's filter
    /// (`vendor/zenoh-pico/src/net/filtering.c` @ `_z_write_filter_ctx_add_callback`). It starts
    /// as not matching: the first [`Self::next_matching_change`] tells it otherwise where it
    /// matches. Refused with [`RegisterError::OwnerGone`] when `filter` names no filter, the
    /// callback handed back.
    pub fn declare_matching_listener(
        &mut self,
        filter: WriteFilterHandle,
        callback: F::Matching,
    ) -> Result<MatchingListenerHandle, Refused<F::Matching>> {
        if self
            .kept_write_filters()
            .and_then(|filters| filters.get(filter))
            .is_none()
        {
            return Err(Refused::new(RegisterError::OwnerGone, callback));
        }
        self.attach_listener(MatchingRow::on(filter, callback))
    }

    /// Put `row` in the matching listeners' table, counted on its filter's row.
    fn attach_listener(
        &mut self,
        row: Matching<F>,
    ) -> Result<MatchingListenerHandle, Refused<F::Matching>> {
        let filter = row.filter;
        let handle = self.insert_matching_listener(row)?;
        if let Some(row) = self.kept_write_filter_mut(filter) {
            row.listeners = row.listeners.saturating_add(1);
        }
        Ok(handle)
    }

    /// Declare a matching listener of what `plane` counts on `key`, with no entity's write filter:
    /// it owns a filter of its own, whose Interest names `key` whole ([`InterestName::whole`]),
    /// whatever is open on the same key and kind, and starts as not matching, as one on a filter
    /// does. Refused, the callback handed back and nothing held, when its table or the key
    /// listeners' filters have no room, the key arena none for its key, or no id is left for its
    /// Interest. Only a build that keeps such listeners has it (`key-matching-listener`).
    #[cfg(feature = "key-matching-listener")]
    pub fn declare_matching_listener_on(
        &mut self,
        plane: Plane,
        key: &str,
        count_local: bool,
        callback: F::Matching,
    ) -> Result<Watching<kind::MatchingListener>, Refused<F::Matching>> {
        self.declare_key_listener(plane, key, count_local, true, callback)
    }

    /// Declare a matching listener of what `plane` counts on `key` among the session's own
    /// entities alone, whatever their origin ([`Self::local_matches`]), with `count_local`, and of
    /// nothing without it: it owns a filter of its own that holds no Interest and counts no peer's
    /// declaration, as zenoh's status of an entity
    /// that sends to its own session alone reads that session's subscribers and queryables
    /// (`zenoh/src/api/session.rs` @ `fn matching_status_local(`). It starts as not matching, as
    /// [`Self::declare_matching_listener_on`]'s does, and is refused as that one is, but for an id,
    /// which it takes none of.
    #[cfg(feature = "key-matching-listener")]
    pub fn declare_local_matching_listener_on(
        &mut self,
        plane: Plane,
        key: &str,
        count_local: bool,
        callback: F::Matching,
    ) -> Result<Watching<kind::MatchingListener>, Refused<F::Matching>> {
        self.declare_key_listener(plane, key, count_local, false, callback)
    }

    /// The body of both listeners on a key: one that counts the peers (`peers`) asks them by an
    /// Interest of its own; one that does not asks nothing.
    #[cfg(feature = "key-matching-listener")]
    fn declare_key_listener(
        &mut self,
        plane: Plane,
        key: &str,
        count_local: bool,
        peers: bool,
        callback: F::Matching,
    ) -> Result<Watching<kind::MatchingListener>, Refused<F::Matching>> {
        if !self
            .matching_table()
            .is_some_and(|matching| !matching.is_full())
        {
            return Err(Refused::new(RegisterError::TableFull, callback));
        }
        let filter = match self.declare_filter(
            plane,
            key,
            count_local,
            peers.then(|| InterestName::whole(key)),
            None,
            FilterOwner::KeyListener { peers },
        ) {
            Ok(filter) => filter,
            Err(why) => return Err(Refused::new(why, callback)),
        };
        match self.attach_listener(MatchingRow {
            owns_filter: true,
            ..MatchingRow::on(filter.handle, callback)
        }) {
            Ok(handle) => Ok(Watching {
                handle,
                interest: filter.interest,
            }),
            Err(refused) => {
                let _ = self.discard_write_filter(filter.handle);
                Err(refused)
            }
        }
    }

    /// Put `row` in the matching listeners' table.
    fn insert_matching_listener(
        &mut self,
        row: Matching<F>,
    ) -> Result<MatchingListenerHandle, Refused<F::Matching>> {
        // Tables that keep write filters keep their listeners.
        let lend = self.matching_lend();
        let Some(matching) =
            <F::FilterPresence as Presence>::get_mut::<MatchingListeners<F, P>>(&mut self.matching)
        else {
            return Err(Refused::new(RegisterError::TableFull, row.callback));
        };
        matching
            .lend_for_insert(lend)
            .insert(row)
            .map_err(|CapacityFull(row)| Refused::new(RegisterError::TableFull, row.callback))
    }

    /// The write filter whose Interest ends when `what` goes, read while it stands: the filter
    /// named, or the one a listener declared on a key owns. `None` for a listener on an entity's
    /// filter, which ends none, and for a row that stands no more.
    pub fn ending_filter(&self, what: WatchedRow) -> Option<WriteFilterHandle> {
        match what {
            // A filter a listener is declared on stands while the unwatch takes the listener.
            WatchedRow::Filter(handle) => (self.kept_write_filter(handle).is_some()
                && self.listener_on(handle).is_none())
            .then_some(handle),
            WatchedRow::Listener(handle) => {
                let row = self.kept_matching_listener(handle)?;
                row.owns_filter().then_some(row.filter)
            }
        }
    }

    /// Undeclare the write filter or the matching listener `what` names, as its own undeclaration
    /// does ([`Self::undeclare_write_filter`], [`Self::undeclare_matching_listener`]): one answer
    /// for both, so one body ends either. A filter's unwatch takes the listeners declared on it
    /// first, one a call, each handed back as its own unwatch hands it, so its callback is let go
    /// of by the caller, and the filter once none is left, which hands back no row of its own, its
    /// row dropped where it lies; a listener's filter holds no declaration of its key.
    pub fn unwatch(&mut self, what: WatchedRow) -> Option<Unwatched<Matching<F>>> {
        let listener = match what {
            WatchedRow::Listener(handle) => handle,
            WatchedRow::Filter(handle) => match self.listener_on(handle) {
                Some(listener) => listener,
                None => {
                    return self.discard_write_filter(handle).map(|gone| Unwatched {
                        row: None,
                        listener: None,
                        interest_final: gone.interest_final,
                        spent: gone.spent,
                        held: gone.held,
                    });
                }
            },
        };
        self.undeclare_matching_listener(listener)
    }

    /// A matching listener declared on the write filter `filter`, the first its table holds;
    /// none for a filter whose row counts none, or that the tables do not hold.
    fn listener_on(&self, filter: WriteFilterHandle) -> Option<MatchingListenerHandle> {
        if self.kept_write_filter(filter)?.listeners == 0 {
            return None;
        }
        self.kept_matching()?
            .iter()
            .find(|(_, row)| row.filter == filter)
            .map(|(handle, _)| handle)
    }

    /// Undeclare the matching listener `handle` names: its row when no call of it runs, else none,
    /// when the call that ends last lets it go ([`Self::release_matching_listener`]). An entity's
    /// filter stays; the filter one declared on a key owns goes with it, and the id of its
    /// Interest is handed back, whose Final goes on the wire.
    pub fn undeclare_matching_listener(
        &mut self,
        handle: MatchingListenerHandle,
    ) -> Option<Unwatched<Matching<F>>> {
        let (filter, owns_filter) = {
            let row = self.kept_matching_listener(handle)?;
            (row.filter, row.owns_filter())
        };
        let removal = self.retire_matching_listener(handle)?;
        // The filter it owns counts no other listener.
        let gone = if owns_filter {
            self.discard_write_filter(filter)
        } else {
            None
        };
        // A filter declared on a key holds no declaration of it.
        Some(Unwatched {
            row: removal.taken(),
            listener: Some(handle),
            interest_final: gone.and_then(|gone| gone.interest_final),
            spent: gone.and_then(|gone| gone.spent),
            held: None,
        })
    }

    /// Retire the matching listener `handle` names: it leaves every lookup and no call of it
    /// begins, and its filter counts it no more.
    fn retire_matching_listener(
        &mut self,
        handle: MatchingListenerHandle,
    ) -> Option<Removal<Matching<F>>> {
        let mut entry = self.kept_matching_mut()?.into_entry(handle)?;
        let filter = entry.get()?.filter;
        if !(entry.get()?.callback.retire() || entry.pin()) {
            return None;
        }
        let removal = entry.remove()?;
        if let Some(row) = self.kept_write_filter_mut(filter) {
            row.listeners = row.listeners.saturating_sub(1);
        }
        Some(removal)
    }

    /// A count that moves after every row of the one table of entities or of the write filters is
    /// declared or undeclared: an answer read off the session's own entities, or off which filters
    /// it holds, holds for as long as this reads what it read when the answer was taken, as one
    /// read off the peers holds for [`PeerDeclarations::written`].
    pub fn declared_epoch(&self) -> u64 {
        self.declared_epoch
    }

    /// Whether the session's own entities of `plane` that hear what the session itself sends
    /// reach `key`.
    // Out of line: a write filter's answer and the matching listeners' walk both read it, and each
    // would carry a copy of the walks over the subscribers and the queryables.
    #[inline(never)]
    pub fn local_declares(&self, plane: Plane, key: &str) -> bool {
        match plane {
            Plane::Subscribers => self.subscribers().iter().any(|(_, row)| {
                row.callback.samples().is_some()
                    && row.origin.allows_local()
                    && keyexpr_intersects(text(&row.key.key), key)
            }),
            // Tables that keep no queryable walk none.
            Plane::Queryables { complete_required } => {
                Self::QUERYABLE_ROWS
                    && self.queryables().iter().any(|(_, row)| {
                        row.origin.allows_local()
                            && answers(text(&row.key.key), row.complete, key, complete_required)
                    })
            }
        }
    }

    /// Whether the session's own entities of `plane` reach `key`, whatever their origin, as
    /// zenoh's matching status counts its own session's (`zenoh/src/api/session.rs` @
    /// `fn matching_status_local(`): a subscriber whose key meets `key`, a queryable as
    /// [`answers`] reads it. [`Self::local_declares`] counts only those that hear what the
    /// session itself sends, which is what a write reads to know whether it is delivered.
    #[cfg(feature = "key-matching-listener")]
    pub fn local_matches(&self, plane: Plane, key: &str) -> bool {
        match plane {
            Plane::Subscribers => self.subscribers().iter().any(|(_, row)| {
                row.callback.samples().is_some() && keyexpr_intersects(text(&row.key.key), key)
            }),
            // Tables that keep no queryable walk none.
            Plane::Queryables { complete_required } => {
                Self::QUERYABLE_ROWS
                    && self.queryables().iter().any(|(_, row)| {
                        answers(text(&row.key.key), row.complete, key, complete_required)
                    })
            }
        }
    }

    /// Whether what `plane` counts on `key` is declared: by a peer, or with `count_local` by
    /// the session itself.
    pub fn matches(
        &self,
        plane: Plane,
        key: &str,
        count_local: bool,
        peers: &impl PeerDeclarations,
    ) -> bool {
        (count_local && self.local_declares(plane, key)) || peers.declares(plane, key)
    }

    /// Whether the write filter `handle` names lets a put or a get through: what the peers
    /// answered is kept until their tables change ([`PeerDeclarations::written`]).
    pub fn write_filter_open(
        &self,
        handle: WriteFilterHandle,
        peers: &impl PeerDeclarations,
    ) -> Option<bool> {
        let row = self.kept_write_filter(handle)?;
        Some(self.write_filter_row_open(row, peers))
    }

    /// [`Self::write_filter_open`] of a filter whose row the caller holds already: a write that
    /// reads the row for its plain way too looks it up once, and the read of its listeners' verdict
    /// is this answer too ([`Self::next_matching_change`]), as zenoh-pico's listeners read
    /// their filter's state
    /// (`vendor/zenoh-pico/src/net/filtering.c` @ `_z_write_filter_ctx_update_state`).
    // Not held out of line: in line at each reader the peers' reads keep the face table's type,
    // where out of line they go through its trait object and the build keeps the table's vtable.
    pub fn write_filter_row_open(
        &self,
        row: &WriteFilterRow<P::Key>,
        peers: &impl PeerDeclarations,
    ) -> bool {
        let key = text(&row.key);
        let node = row.node();
        // A write addressed to one node reaches none of the session's own subscribers.
        let entity_local = |tables: &Self| {
            node.is_none() && row.count_local && tables.local_declares(row.plane, key)
        };
        // A listener on a key reads what zenoh's matching status reads: the session's own
        // entities whatever their origin, and the peers' only where it counts them.
        #[cfg(feature = "key-matching-listener")]
        let (local, asks_peers) = match row.owner {
            FilterOwner::KeyListener { peers: counted } => (
                row.count_local && self.local_matches(row.plane, key),
                counted,
            ),
            FilterOwner::Entity => (entity_local(self), true),
        };
        #[cfg(not(feature = "key-matching-listener"))]
        let (local, asks_peers) = (entity_local(self), true);
        if local {
            return true;
        }
        if !asks_peers {
            return false;
        }
        let written = peers.written();
        match row.verdict.get() {
            Some((at, verdict)) if at == written => verdict,
            _ => {
                let verdict = match &node {
                    Some(node) => peers.declares_at(row.plane, key, node.as_slice()),
                    None => peers.declares(row.plane, key),
                };
                row.verdict.set(Some((written, verdict)));
                verdict
            }
        }
    }

    /// Limit every write of write filter `filter`'s entity that states no set of its own to
    /// `links` (a publisher's set): stated once, when the entity is declared, before any of its
    /// writes. Whether the tables hold the filter; one they do not keeps nothing.
    pub fn limit_write_filter_links(&self, filter: WriteFilterHandle, links: RowLinks) -> bool {
        let Some(row) = self
            .kept_write_filters()
            .and_then(|filters| filters.get(filter))
        else {
            return false;
        };
        row.links.set(links);
        true
    }

    /// Address every write of write filter `filter`'s entity to the node `node` names alone (a
    /// publisher declared for one node): stated once, when the entity is declared, before any of
    /// its writes. From then on the filter's answer and its listeners count what that node's face
    /// declared alone, and the filter keeps no plain way, which writes to every face
    /// (`Self::keep_write_filter_plain`, with a heap). Whether the tables hold the filter; one
    /// they do not keeps nothing.
    #[cfg(feature = "publish-statements")]
    pub fn address_write_filter(&self, filter: WriteFilterHandle, node: SessionZid) -> bool {
        let Some(row) = self
            .kept_write_filters()
            .and_then(|filters| filters.get(filter))
        else {
            return false;
        };
        row.node.set(Some(node));
        // An answer kept for every node is not the one node's.
        row.verdict.set(None);
        #[cfg(feature = "alloc")]
        row.plain.set(None);
        #[cfg(all(feature = "alloc", feature = "codec-push"))]
        row.planned.set(None);
        true
    }

    /// Keep how a write of write filter `filter`'s entity that brings nothing of its own is sent
    /// the plain way, `None` for the general way: the facts it is sent from, and the head they
    /// write for the declaration naming its key, which only its id is read of. A filter the tables
    /// do not hold keeps nothing.
    #[cfg(feature = "alloc")]
    pub fn keep_write_filter_plain(
        &self,
        filter: WriteFilterHandle,
        plain: Option<(crate::publish_options::PlainPutParams, KeyexprRef)>,
    ) {
        let Some(row) = self
            .kept_write_filters()
            .and_then(|filters| filters.get(filter))
        else {
            return;
        };
        // A way stated again is planned again.
        #[cfg(feature = "codec-push")]
        row.planned.set(None);
        // A write addressed to one node is never sent the plain way, which writes to every face.
        let plain = plain.filter(|_| row.node().is_none());
        row.plain.set(plain.map(|(params, key)| {
            // A build with no Push codec writes no head, and reads nothing of the declaration.
            #[cfg(not(feature = "codec-push"))]
            let _ = key;
            PlainWay {
                params,
                #[cfg(feature = "codec-push")]
                head: crate::lent_push::PutHead::new(
                    key.id,
                    params.qos.unwrap_or(crate::sample::QosLevel::DEFAULT),
                ),
            }
        }));
    }

    /// The callback of the matching listener `handle` names, for a caller that takes what it calls
    /// out of the row under the tables' lock, calls it with none held and puts it back; `None`
    /// once the listener is undeclared, so a callback put back after its row went is let go of by
    /// the caller instead of landing in the row that took the slot since.
    pub fn matching_listener_callback_mut(
        &mut self,
        handle: MatchingListenerHandle,
    ) -> Option<&mut F::Matching> {
        self.kept_matching_listener_mut(handle)
            .map(|row| &mut row.callback)
    }

    /// The next write filter at or after `cursor` that has a listener and whose status changed,
    /// with its new status, now recorded as the one its listeners are owed: a filter is read once
    /// however many listeners it has, as zenoh-pico's filter updates its state once and calls each
    /// of its callbacks (`vendor/zenoh-pico/src/net/filtering.c` @
    /// `_z_write_filter_ctx_update_state`).
    pub fn next_matching_change(
        &self,
        cursor: &mut usize,
        peers: &impl PeerDeclarations,
    ) -> Option<(WriteFilterHandle, bool)> {
        let filters = self.kept_write_filters()?;
        while let Some((handle, row)) = filters.next_from(cursor) {
            if row.listeners == 0 {
                continue;
            }
            let now = self.write_filter_row_open(row, peers);
            if now != row.matching.get() {
                row.matching.set(now);
                return Some((handle, now));
            }
        }
        None
    }

    /// The first matching listener at or after `cursor` whose callback is owed its filter's status
    /// (the one [`Self::next_matching_change`] recorded, not handed to the callback yet) and of
    /// whose callback `take` hands something: what it handed, with the listener and the status,
    /// now recorded as handed. A listener `take` hands nothing of (its callback is out for a call)
    /// stays owed, for a later walk to find.
    pub fn take_owed_matching<T>(
        &mut self,
        cursor: &mut usize,
        mut take: impl FnMut(&mut F::Matching) -> Option<T>,
    ) -> Option<(MatchingListenerHandle, bool, T)> {
        let (filters_lend, matching_lend) = (self.write_filters_lend(), self.matching_lend());
        let filters = <F::FilterPresence as Presence>::get::<WriteFilters<P>>(&self.write_filters)?
            .lend_ref(filters_lend);
        let mut matching = <F::FilterPresence as Presence>::get_mut::<MatchingListeners<F, P>>(
            &mut self.matching,
        )?
        .lend(matching_lend);
        loop {
            let (handle, owed) = {
                let (handle, row) = matching.next_from(cursor)?;
                let now = filters
                    .get(row.filter)
                    .is_some_and(|filter| filter.matching.get());
                (handle, (row.told.get() != now).then_some(now))
            };
            let Some(verdict) = owed else {
                continue;
            };
            let Some(row) = matching.get_mut(handle) else {
                continue;
            };
            if let Some(taken) = take(&mut row.callback) {
                row.told.set(verdict);
                return Some((handle, verdict, taken));
            }
        }
    }

    // ---- pending gets ----------------------------------------------------------------------

    /// Whether a get of `kind` finds a row now: the table has one free, and the gets of its kind
    /// it holds are fewer than their bound. What a caller reads before it makes the get's
    /// callback, so a get refused for want of a row makes none.
    pub fn has_room_for_get(&self, kind: GetKind) -> bool {
        // Tables that keep no pending get have no room for one.
        self.kept_pending_gets().is_some_and(|gets| {
            self.pending_gets_table()
                .is_some_and(|table| !table.is_full())
                && self.kind_has_room(gets, kind)
        })
    }

    /// Whether a get of `kind` is under its own bound in `gets`, the table every kind shares.
    #[cfg(feature = "liveliness-get")]
    fn kind_has_room(&self, gets: PendingGetsRef<'_, F, P>, kind: GetKind) -> bool {
        let held = gets.iter().filter(|(_, row)| row.kind == kind).count();
        held < self.get_bounds.of_kind(kind)
    }

    /// A build that asks for no snapshot holds queries alone, under the table's own rows.
    #[cfg(not(feature = "liveliness-get"))]
    fn kind_has_room(&self, _gets: PendingGetsRef<'_, F, P>, kind: GetKind) -> bool {
        kind == GetKind::Query
    }

    /// Begin the get `ask` names, holding `callback`: of its `kind`, its replies passing its
    /// `accept`, consolidated by its `mode` over every leg, owed a Final by each of its `legs`,
    /// ending unanswered at its `deadline`, which its caller is told of as its `told` says: its
    /// row and the request id every leg's query carries. A caller that issues the legs one at a
    /// time begins it with one, its own, which it ends once it has issued them
    /// ([`Self::add_legs`]).
    ///
    /// Refused in the order the other declarations are, so a refused get keeps no row and no
    /// key: table room for its kind ([`Self::has_room_for_get`]), then the gate's
    /// key (`KeyexprTooLong` past what a row holds, `TableFull` when the key arena has no room),
    /// and the callback is handed back.
    pub fn begin_get(
        &mut self,
        ask: PendingGetAsk<'_>,
        callback: F::Reply,
    ) -> Result<GetBegun, Refused<F::Reply>> {
        let PendingGetAsk {
            kind,
            accept,
            mode,
            legs,
            deadline,
            told,
        } = ask;
        if !self.has_room_for_get(kind) {
            return Err(Refused::new(RegisterError::TableFull, callback));
        }
        let gate = match accept {
            crate::reply_acceptance::ReplyAcceptance::Any => None,
            crate::reply_acceptance::ReplyAcceptance::Matching(key) => {
                match KeyMaker::shared(&self.keys, key) {
                    Ok(key) => Some(key),
                    Err(why) => return Err(Refused::new(unkept(why), callback)),
                }
            }
        };
        let row = PendingGetRow {
            gate,
            mode,
            legs,
            owed: Default::default(),
            deadline,
            end: GetEnd::Standing,
            told,
            #[cfg(feature = "liveliness-get")]
            kind,
            #[cfg(feature = "storage-profile")]
            held: crate::reply_hold::HeldChain::default(),
            callback,
        };
        let lend = self.pending_gets_lend();
        let Some(gets) =
            <F::GetPresence as Presence>::get_mut::<PendingGets<F, P>>(&mut self.pending_gets)
        else {
            return Err(Refused::new(RegisterError::TableFull, row.callback));
        };
        match gets.lend_for_insert(lend).insert(row) {
            Ok(handle) => {
                self.lower_get_due(deadline);
                Ok(GetBegun {
                    handle,
                    request: request_of(handle),
                })
            }
            Err(CapacityFull(row)) => Err(Refused::new(RegisterError::TableFull, row.callback)),
        }
    }

    /// The query whose legs carry `request`: what a peer's Response is handed to, whatever face
    /// it came by, as zenoh-pico finds a reply's query among the session's by its id alone
    /// (`vendor/zenoh-pico/src/session/query.c` @
    /// `_z_pending_query_t *_z_unsafe_get_pending_query_by_id(_z_session_t *zn, const _z_zint_t id) {`).
    /// A liveliness snapshot's row is answered by tokens and its Final, never by a Response, so an
    /// id that names one names no query.
    pub fn pending_query(&self, request: RequestId) -> Option<PendingGetHandle> {
        let (handle, row) = self.pending_get(request)?;
        row.is_query().then_some(handle)
    }

    /// The get whose legs carry `request`: one look at the row the id names, its generation
    /// compared, so an id of a get retired since names no later get of the same row.
    pub fn pending_get(&self, request: RequestId) -> Option<(PendingGetHandle, &PendingGet<F, P>)> {
        let handle = get_of_request(request)?;
        let row = self.kept_pending_get(handle)?;
        Some((handle, row))
    }

    /// `legs` more legs of the standing get `handle` names, each owing its Final: whether the get
    /// stands and they were counted. An ended or retired get takes none, and a get counts at most
    /// `u16::MAX` at once. None more is the look a caller makes before it hands one of the get's
    /// legs the count it holds itself: one body for both, at one look at the row.
    pub fn add_legs(&mut self, handle: PendingGetHandle, legs: u16) -> bool {
        let Some(row) = self.kept_pending_get_mut(handle) else {
            return false;
        };
        if row.end != GetEnd::Standing {
            return false;
        }
        let Some(legs) = row.legs.checked_add(legs) else {
            return false;
        };
        row.legs = legs;
        true
    }

    #[cfg(feature = "storage-profile")]
    /// Hand `reply`, an answer of the kind `answers` names (a Response a query's, an alive token a
    /// snapshot's) that came from the face at place `at`, to the get `handle` names, with the
    /// tables held: refused unless the get is of that kind, stands, that face still owes it a Final
    /// (a reply after its face's Final, or from a face it never asked, is no answer of it) and its
    /// gate admits the reply; then its mode's consolidation holds it back,
    /// drops it as stale, or lets it through, with a call of the get's callback begun for the
    /// caller to make once the tables are let go, as a subscriber's call is begun. An Err and every
    /// reply of a get that does not consolidate are let through; one `Latest` has no room to hold
    /// is let through at once and counted ([`Self::held_refused`]). The rule is
    /// [`crate::reply_hold::consolidate`]'s, the one every consolidating get applies, over every
    /// leg of the get.
    ///
    /// The row is looked at once, for its kind, its standing, its gate, its mode and the call: it
    /// is read where the gets' table keeps it, beside the replies held back, so the hold of a reply
    /// does not end the look. The kind is the caller's to name: a Response's id may name any row
    /// of the table, a snapshot's row among them, which takes no Response, as
    /// [`Self::pending_query`] reads it; a token is handed to the snapshot its leg names.
    pub fn admit_reply(
        &mut self,
        handle: PendingGetHandle,
        answers: GetKind,
        at: usize,
        reply: &crate::reply_sink::ReplyRef<'_>,
    ) -> ReplyAdmitted<<F::Reply as RowCallback>::Call> {
        use crate::get_legs::LegColumn;
        const {
            assert!(row_may_lie_in::<F::Reply, P>(), "a callback whose calls read its row in place, on another thread, needs its row out of every &mut of the tables: in the arena, on the lent policy");
        }
        let (lend, held) = (self.pending_gets_lend(), self.held_lend());
        let Some(row) =
            <F::GetPresence as Presence>::get_mut::<PendingGets<F, P>>(&mut self.pending_gets)
                .and_then(|gets| gets.get_mut_in(lend, handle))
        else {
            return ReplyAdmitted::Dropped;
        };
        if !row.is_of(answers)
            || row.end != GetEnd::Standing
            || !row.owed.owes(at)
            || !row.admits(reply)
        {
            return ReplyAdmitted::Dropped;
        }
        let consolidated = crate::reply_hold::consolidate(
            row.mode,
            &mut self.held.lend(held).of(&mut row.held),
            reply,
            &mut |_| {},
        );
        match consolidated {
            crate::reply_hold::Consolidated::Forwarded
            | crate::reply_hold::Consolidated::Refused(_) => {
                ReplyAdmitted::Passed(row.callback.begin())
            }
            crate::reply_hold::Consolidated::Held => ReplyAdmitted::Held,
            crate::reply_hold::Consolidated::Stale => ReplyAdmitted::Dropped,
        }
    }

    /// Begin a call of the get `handle` names, the tables held, whether or not it still stands:
    /// what the call is made with once they are let go, `None` when no live row is named. What an
    /// ended get held and its timeout are handed to its callback by such calls before it is
    /// retired. See [`Self::begin_entity`].
    pub fn begin_reply(&self, handle: PendingGetHandle) -> Option<<F::Reply as RowCallback>::Call> {
        const {
            assert!(row_may_lie_in::<F::Reply, P>(), "a callback whose calls read its row in place, on another thread, needs its row out of every &mut of the tables: in the arena, on the lent policy");
        }
        self.kept_pending_get(handle)?.callback.begin()
    }

    /// Let go of the get `handle` named, retired while a call of it ran, once that call ended
    /// last: its row, to drop where no lock is held.
    pub fn release_get(&mut self, handle: PendingGetHandle) -> Option<PendingGet<F, P>> {
        self.kept_pending_gets_mut()?.release(handle)
    }

    /// [`Self::release_entity_over`] for the pending gets: the get whose row lies over `at`,
    /// retired while a call of it ran, once that call, its last, ended with no cancellation
    /// waiting for it.
    pub fn release_get_over(&mut self, at: core::ptr::NonNull<u8>) -> Option<PendingGet<F, P>> {
        self.kept_pending_gets_mut()?
            .release_over(at.as_ptr().cast_const())
    }

    /// [`Self::release_drained_row`] for the pending gets: a get retired while a call of
    /// it ran, whose last call has ended since, where that call ended with no handle of the get
    /// (a reply a round of deliveries held).
    pub fn release_drained_get(&mut self, cursor: &mut usize) -> Option<PendingGet<F, P>> {
        release_drained_by(self.kept_pending_gets_mut()?, cursor, |row| {
            row.callback.drained()
        })
    }

    /// The next get at or after `cursor` still in the table, standing or ended, whose callback
    /// `picks` names: what a caller that ends every get of one asker (a cancellation) or of the
    /// session (its close) retires. A walk from cursor `0` to `None` finds each such get once,
    /// and a get retired on the way is not found again.
    pub fn next_get_of(
        &self,
        cursor: &mut usize,
        picks: impl Fn(&F::Reply) -> bool,
    ) -> Option<PendingGetHandle> {
        loop {
            let (handle, row) = self.kept_pending_gets()?.next_from(cursor)?;
            if picks(&row.callback) {
                return Some(handle);
            }
        }
    }

    /// Retire the next get at or after `cursor` whose callback `picks` names, standing or ended,
    /// `mark` run on its callback first, under the same hold, so that no call of it made after
    /// reads it unmarked (a cancellation's mark): its handle and how its row left
    /// ([`Self::retire_get`]), for a caller that ends every get of one asker (a cancellation) or
    /// of the session (its close), letting go of the session between two. A walk from cursor `0`
    /// to `None` retires each such get once and ends: the cursor moves past every get it reads,
    /// so a get is never read twice, whatever its retirement answered.
    pub fn retire_next_get_of(
        &mut self,
        cursor: &mut usize,
        picks: impl Fn(&F::Reply) -> bool,
        mark: impl Fn(&F::Reply),
    ) -> Option<(PendingGetHandle, Removal<PendingGet<F, P>>)> {
        loop {
            let handle = self.next_get_of(cursor, &picks)?;
            if let Some(removal) = self.cancel_get(handle, &mark) {
                return Some((handle, removal));
            }
        }
    }

    /// Retire the get `handle` names, standing or ended, `mark` run on its callback first, under
    /// the same hold, so that no call of it made after reads it unmarked (a cancellation's mark):
    /// how its row left ([`Self::retire_get`]). `None` for a handle that names no live get, as
    /// one whose get ended and whose row a later get took names none: the one body a cancellation
    /// of one get and a walk that ends many share.
    pub fn cancel_get(
        &mut self,
        handle: PendingGetHandle,
        mark: impl FnOnce(&F::Reply),
    ) -> Option<Removal<PendingGet<F, P>>> {
        if let Some(row) = self.kept_pending_get(handle) {
            mark(&row.callback);
        }
        self.retire_get(handle)
    }

    /// One leg of the standing get `handle` names has its Final, or will have none (its face is
    /// gone): what is left of the get. The last leg ends it answered; an ended get has no leg.
    pub fn end_leg(&mut self, handle: PendingGetHandle) -> Option<LegEnded> {
        self.end_legs(handle, 1)
    }

    /// [`Self::end_leg`] of `legs` legs at once: a group's members' Finals that its loss ends.
    // Out of line: each end of a get's leg, by its answer, its timeout, its face or its group's
    // loss, inlined it.
    #[inline(never)]
    fn end_legs(&mut self, handle: PendingGetHandle, legs: u16) -> Option<LegEnded> {
        let row = self.kept_pending_get_mut(handle)?;
        if row.end != GetEnd::Standing {
            return None;
        }
        row.legs = row.legs.saturating_sub(legs);
        if row.legs > 0 {
            return Some(LegEnded::Owed(row.legs));
        }
        row.end = GetEnd::Answered;
        self.ended_gets = self.ended_gets.saturating_add(1);
        Some(LegEnded::Over)
    }

    /// A leg of the standing get `handle` names is asked of the face at place `at` of the
    /// engine's face table, owing what `leg` says: its bit set in the get's row and its Finals
    /// counted, less the asker's own leg where `takes_asker` (the get's last leg takes the
    /// asker's count, so the asker ends nothing once it is held). Whether it was held: an ended or
    /// retired get, a face asked already, a place past the row's column, or a count past
    /// `u16::MAX` holds none and changes nothing.
    pub fn owe_leg(
        &mut self,
        handle: PendingGetHandle,
        at: usize,
        leg: crate::get_legs::LegOwes,
        takes_asker: bool,
    ) -> bool {
        use crate::get_legs::LegColumn;
        let Some(row) = self.kept_pending_get_mut(handle) else {
            return false;
        };
        if row.end != GetEnd::Standing {
            return false;
        }
        let mut owed = row.owed;
        let Some(finals) = owed.owe(at, leg) else {
            return false;
        };
        let Some(legs) = row
            .legs
            .checked_add(finals.saturating_sub(u16::from(takes_asker)))
        else {
            return false;
        };
        row.legs = legs;
        row.owed = owed;
        true
    }

    /// The leg [`Self::owe_leg`] held on the face at place `at` for the get `handle` names
    /// went out to nobody: what it owed is taken back, which may end the get answered, as a leg
    /// whose Final came would. What is left of the get, `None` for one that no longer stands or
    /// holds no leg on that face.
    pub fn unsent_leg(&mut self, handle: PendingGetHandle, at: usize) -> Option<LegEnded> {
        use crate::get_legs::LegColumn;
        let row = self.kept_pending_get_mut(handle)?;
        if row.end != GetEnd::Standing {
            return None;
        }
        match row.owed.take(at) {
            0 => None,
            owed => self.end_legs(handle, owed),
        }
    }

    /// A Final of the get `handle` names came from the face at place `at`: one of its legs ends
    /// when that face owes it one ([`crate::get_legs::LegColumn::answer`]), a group's member taking
    /// one from its group's count. What is left of the get, `None` for a stray Final: of a face the
    /// get was not asked of, or that owes it nothing more, or of a get no longer standing.
    pub fn answer_leg(&mut self, handle: PendingGetHandle, at: usize) -> Option<LegEnded> {
        use crate::get_legs::LegColumn;
        let row = self.kept_pending_get_mut(handle)?;
        if row.end != GetEnd::Standing || !row.owed.answer(at) {
            return None;
        }
        self.end_legs(handle, 1)
    }

    /// The face at place `at` lost its link and sends no Final now: each standing get it owes
    /// ends what it owed ([`crate::get_legs::LegColumn::take`]: a link's one leg, a group's own
    /// count), the last ending a get answered, and no get keeps its bit, standing or ended.
    pub fn lose_face_legs(&mut self, at: usize) {
        use crate::get_legs::LegColumn;
        let mut cursor = 0;
        while let Some((handle, _)) = self
            .kept_pending_gets()
            .and_then(|gets| gets.next_from(&mut cursor))
        {
            let Some(row) = self.kept_pending_get_mut(handle) else {
                continue;
            };
            let owed = row.owed.take(at);
            if owed > 0 && row.end == GetEnd::Standing {
                let _ = self.end_legs(handle, owed);
            }
        }
    }

    /// The face at place `at` left the session, its loss having ended its legs: no get keeps its
    /// bit, so the face that takes the place next is owed nothing of them.
    pub fn forget_face_legs(&mut self, at: usize) {
        use crate::get_legs::LegColumn;
        if let Some(gets) = self.kept_pending_gets_mut() {
            for (_, row) in gets.into_iter_mut() {
                let _ = row.owed.take(at);
            }
        }
    }

    /// The pending liveliness snapshot the Interest id `id` names ([`snapshot_interest_of`]):
    /// its slot read from the low bits, and the generation bits above them compared with the
    /// generation of the get that slot holds. [`NotPending::Stale`] for an id of the snapshots'
    /// range that names no snapshot pending now (its get retired, or its slot held by a later get
    /// or a query), [`NotPending::NotOurs`] for an id below that range, which no snapshot of the
    /// session is asked under.
    // Out of line: each reader of a snapshot's answer, its declaration, its Final and its lent
    // answer, inlined the lookup.
    #[inline(never)]
    pub fn snapshot_get(&self, id: InterestId) -> Result<PendingGetHandle, NotPending> {
        if id & SNAPSHOT_INTERESTS == 0 {
            return Err(NotPending::NotOurs);
        }
        let slot = (id & SNAPSHOT_SLOT_MASK) as usize;
        let generation = (id >> SNAPSHOT_SLOT_BITS) & SNAPSHOT_GENERATION_MASK;
        let place = slot.checked_sub(1).ok_or(NotPending::Stale)?;
        let mut cursor = place;
        let (handle, row) = self
            .kept_pending_gets()
            .and_then(|gets| gets.next_from(&mut cursor))
            .ok_or(NotPending::Stale)?;
        let named = handle.place() == place
            && snapshot_generation_bits(handle) == generation
            && row.is_of(GetKind::Snapshot);
        named.then_some(handle).ok_or(NotPending::Stale)
    }

    /// An answer named a snapshot no longer pending ([`NotPending::Stale`]) and was dropped.
    pub fn count_stale_answer(&mut self) {
        self.stale_answers = self.stale_answers.saturating_add(1);
    }

    /// How many answers named a snapshot no longer pending, and were dropped.
    pub fn stale_answers(&self) -> u16 {
        self.stale_answers
    }

    /// The standing get `handle` names timed out, whatever its legs still owe: it takes no reply
    /// from here on, and its callback is owed a timeout after what it held. Whether it stood.
    pub fn time_out_get(&mut self, handle: PendingGetHandle) -> bool {
        let Some(row) = self.kept_pending_get_mut(handle) else {
            return false;
        };
        if row.end != GetEnd::Standing {
            return false;
        }
        row.end = GetEnd::TimedOut;
        self.ended_gets = self.ended_gets.saturating_add(1);
        true
    }

    /// What the get `handle` names is handed for the deadline that ended it, after what it held and
    /// before its end: zenoh's timeout reply for a get told by reply, none for one told silently
    /// ([`crate::reply_sink::DeadlineTold`]), nor for a get its deadline did not end or a handle
    /// that names no get.
    pub fn timeout_reply_of(
        &self,
        handle: PendingGetHandle,
    ) -> Option<crate::reply_sink::ReplyRef<'static>> {
        let row = self.kept_pending_get(handle)?;
        if row.end != GetEnd::TimedOut {
            return None;
        }
        row.told.reply(request_of(handle))
    }

    /// Whether a get ended by its answer or its deadline is still to be handed out and retired:
    /// what a delivery reads before it walks the gets for it ([`Self::next_ended_get`]).
    pub fn owes_ended_get(&self) -> bool {
        self.ended_gets != 0
    }

    /// The next get at or after `cursor` that ended, and how: what the caller hands out (what it
    /// held, then its timeout) before it retires it. A walk from cursor `0` to `None` finds every
    /// such get, each once.
    pub fn next_ended_get(&self, cursor: &mut usize) -> Option<(PendingGetHandle, GetEnd)> {
        loop {
            let (handle, row) = self.kept_pending_gets()?.next_from(cursor)?;
            if row.end != GetEnd::Standing {
                return Some((handle, row.end));
            }
        }
    }

    /// Retire the get `handle` names, ended or not (its end handed out, or its asker cancelled it,
    /// or the session is closed): no call of its callback begins after this, and what it still
    /// holds back goes with it. Its row is handed back at once when no call runs, else the call
    /// that ends last lets it go ([`Self::release_get`]). `None` only when `handle` names no
    /// live get: a get's slot is pinned by nothing but this retirement (no `&mut` of the gets'
    /// table leaves these tables), and a retired get is found by no lookup, so its slot holds no
    /// pin when the one a running call needs is taken here, and that pin is never refused.
    pub fn retire_get(&mut self, handle: PendingGetHandle) -> Option<Removal<PendingGet<F, P>>> {
        let mut entry = self.kept_pending_gets_mut()?.into_entry(handle)?;
        let row = entry.get()?;
        let stood = row.end == GetEnd::Standing;
        // The row may stay pinned for a call that runs on; nothing reads its chain after this.
        #[cfg(feature = "storage-profile")]
        let mut held = row.held;
        if !(row.callback.retire() || entry.pin()) {
            return None;
        }
        let removed = entry.remove();
        if !stood {
            self.ended_gets = self.ended_gets.saturating_sub(1);
        }
        #[cfg(feature = "storage-profile")]
        {
            let lend = self.held_lend();
            self.held.lend(lend).let_go(&mut held);
        }
        removed
    }

    #[cfg(feature = "storage-profile")]
    /// Copy the next reply the get `handle` names held back into `room`, its parts alone, for its
    /// caller to hand to the get's callback once the tables are let go, the row it lay in freed:
    /// what a consolidating get delivers at its end, before [`Self::retire_get`] lets go of what is
    /// left. Whether one was copied.
    pub fn take_held_into(
        &mut self,
        handle: PendingGetHandle,
        room: &mut crate::reply_hold::HeldReply<P>,
    ) -> bool {
        let (lend, held) = (self.pending_gets_lend(), self.held_lend());
        let Some(row) =
            <F::GetPresence as Presence>::get_mut::<PendingGets<F, P>>(&mut self.pending_gets)
                .and_then(|gets| gets.get_mut_in(lend, handle))
        else {
            return false;
        };
        self.held.lend(held).take_into(&mut row.held, room)
    }

    /// How many replies the consolidating gets could not hold back, for want of room.
    #[cfg(feature = "storage-profile")]
    pub fn held_refused(&self) -> u32 {
        self.held.refused()
    }

    /// The next standing get at or after `cursor` whose deadline is at or before `now`. The walk's
    /// miss, past the last row, settles the gets' due time ([`Self::settle_get_due`]), so a walk
    /// from cursor `0` to `None` leaves it the next standing get's.
    pub fn next_expired_get(&mut self, now: u64, cursor: &mut usize) -> Option<PendingGetHandle> {
        loop {
            let next = self
                .kept_pending_gets()
                .and_then(|gets| gets.next_from(cursor))
                .map(|(handle, row)| (handle, row.end == GetEnd::Standing && row.deadline <= now));
            match next {
                Some((handle, true)) => return Some(handle),
                Some(_) => {}
                None => {
                    self.settle_get_due(now);
                    return None;
                }
            }
        }
    }

    /// At or before the nearest deadline of a standing get: what a driver's wait is cut short to.
    /// Read with no walk of the gets. A get that stopped standing leaves it where it was, so it may
    /// name a deadline no get has now; the wake it makes walks the gets ([`Self::next_expired_get`])
    /// and finds the next one.
    pub fn next_get_deadline(&self) -> Option<u64> {
        self.get_due.checked_sub(1)
    }

    /// A standing get due at `deadline` began: the gets' due time is that, if earlier.
    fn lower_get_due(&mut self, deadline: u64) {
        // A deadline of `u64::MAX` is none, and so is its count past by one.
        let due = deadline.wrapping_add(1);
        if due != 0 && (self.get_due == 0 || due < self.get_due) {
            self.get_due = due;
        }
    }

    /// The gets' due time has passed by `now` with none of them expired: it named a get that
    /// stopped standing since, so it is worked out again from the standing ones. Nothing while it
    /// is still ahead, as a lower bound it is then still a true one.
    fn settle_get_due(&mut self, now: u64) {
        if !self.next_get_deadline().is_some_and(|due| due <= now) {
            return;
        }
        self.get_due = 0;
        let Some(gets) = self.kept_pending_gets() else {
            return;
        };
        let earliest = gets
            .iter()
            .filter(|(_, row)| row.end == GetEnd::Standing)
            .map(|(_, row)| row.deadline)
            .min();
        if let Some(earliest) = earliest {
            self.lower_get_due(earliest);
        }
    }

    // ---- delivery --------------------------------------------------------------------------

    /// The subscribers a sample on `key` reaches, from the session itself when `local`.
    pub fn subscribers_for<'a>(
        &'a self,
        key: &'a str,
        local: bool,
    ) -> impl Iterator<Item = (SubscriberHandle, &'a Subscriber<F, P>)> + 'a {
        self.subscribers().iter().filter(move |(_, row)| {
            row.callback.samples().is_some()
                && admits(row.origin, local)
                && keyexpr_intersects(text(&row.key.key), key)
        })
    }

    /// The queryables a query on `key` reaches, from the session itself when `local`. Which of
    /// them a query's target asks is the driver's to choose from what each row says.
    pub fn queryables_for<'a>(
        &'a self,
        key: &'a str,
        local: bool,
    ) -> impl Iterator<Item = (QueryableHandle, &'a Subscriber<F, P>)> + 'a {
        self.queryables().iter().filter(move |(_, row)| {
            admits(row.origin, local) && keyexpr_intersects(text(&row.key.key), key)
        })
    }

    /// The liveliness subscribers a token on `key` reaches.
    pub fn liveliness_subscribers_for<'a>(
        &'a self,
        key: &'a str,
    ) -> impl Iterator<
        Item = (
            LivelinessSubscriberHandle,
            LivelinessSubscriberRow<'a, P::Key, F::LivelinessSubscriber>,
        ),
    > + 'a {
        self.liveliness_subscribers()
            .iter()
            .filter(move |(_, row)| keyexpr_intersects(text(&row.key.key), key))
    }

    /// The session's tokens on keys that reach `key`: what answers a peer's liveliness Interest
    /// or get.
    pub fn tokens_for<'a>(
        &'a self,
        key: &'a str,
    ) -> impl Iterator<Item = (TokenHandle, &'a Subscriber<F, P>)> + 'a {
        self.tokens()
            .iter()
            .filter(move |(_, row)| keyexpr_intersects(text(&row.key.key), key))
    }

    /// Every row `fan` reaches from its place on, each with a call begun on its row, in one hold
    /// of the tables: the calls pushed to `calls` in the table's order, each of its row's kind. A
    /// message's fan reaches the subscribers, matched by the rule every walk of them keeps
    /// (`row_reaches`), a peer's message put to the key gate once, at the walk's first pin, by the
    /// rule [`crate::pubsub::LocalSubscribers::deliver_from_peer`] keeps; a peer token's fan ([`PinnedFanOut::token`]) reaches the liveliness
    /// subscribers, by the rule every token fan keeps (`token_reaches`). One walk of the one table
    /// serves both, as zenoh-pico's one trigger of its subscriptions takes the kind as data
    /// (`vendor/zenoh-pico/src/session/subscription.c` @
    /// `z_result_t _z_trigger_subscriptions_impl(_z_session_t *zn, _z_subscriber_kind_t sub_kind`).
    /// Whether the walk reached the table's end; `false` only when `calls` had no room for a row
    /// reached, where `fan` is left so that the next pin begins with that row. The calls are what
    /// the message or the token is handed to once the tables are let go: a row declared after this
    /// pin is not among them, and a row undeclared after it keeps its slot until its call here has
    /// ended. End each call with [`RowCallback::end`]; when it was the last call of a row
    /// undeclared meanwhile, let the row go with [`Self::release_drained_row`].
    pub fn pin_subscribers(
        &mut self,
        fan: &mut PinnedFanOut<'_>,
        calls: &mut impl crate::bounded::PinRoom<<SubscriberCallback<F> as RowCallback>::Call>,
    ) -> bool {
        const {
            assert!(row_may_lie_in::<SubscriberCallback<F>, P>(), "a callback whose calls read its row in place, on another thread, needs its row out of every &mut of the tables: in the arena, on the lent policy");
        }
        if !self.fan_admitted(fan) {
            return true;
        }
        let mut cursor = fan.next;
        loop {
            let place = cursor;
            let Some((_, row)) = self.subscribers().next_from(&mut cursor) else {
                fan.next = cursor;
                return true;
            };
            if !fan_reaches(fan, row) {
                continue;
            }
            if calls.room_left() == 0 {
                fan.next = place;
                return false;
            }
            if let Some(call) = row.callback.begin() {
                let kept = calls.put(call).is_ok();
                debug_assert!(kept, "room for the call was found before it began");
            }
        }
    }

    /// Put a peer's message `fan` walks to the key gate, once, at its walk's first pin, by the
    /// rule [`crate::pubsub::LocalSubscribers::deliver_from_peer`] keeps: whether the message may
    /// reach a row. A refused one, or one deeper than the matcher's bound, reaches none.
    fn fan_admitted(&mut self, fan: &mut PinnedFanOut<'_>) -> bool {
        if fan.ungated {
            fan.ungated = false;
            if matches!(
                admit_from_peer(&mut self.key_gate, fan.key, fan.class),
                Admission::Refused
            ) {
                fan.reaches_none = true;
            }
        }
        !fan.reaches_none
    }

    /// Every queryable `query` reaches from its place on, in one hold of the tables, each row's
    /// callback handed to `begin`, which begins a call on it and answers the call, or none for a
    /// row it passes: the calls put in `calls` (any room a pin takes, `bounded::PinRoom`) in the
    /// table's order, matched by the rule every
    /// fan-out of a peer's query keeps. The one pinned walk a sample's and a token's take
    /// ([`Self::pin_subscribers`]), as zenoh-pico takes the queryables a query reaches under its
    /// lock and calls each after it (`vendor/zenoh-pico/src/session/queryable.c` @
    /// `_Z_SET_IF_OK(ret, __unsafe_z_get_session_queryables_by_key(zn, key, is_remote, _Z_RC_IN_VAL(qle_infos)));`):
    /// a row declared after this pin is not among the calls, and a row undeclared after it keeps
    /// its slot until its call here has ended. Whether the walk reached the table's end; `false`
    /// only when `calls` had no room for a row reached, where `query` is left so that the next
    /// pin begins with that row.
    #[cfg(all(feature = "codec-request", feature = "storage-profile"))]
    pub fn pin_queryables<C>(
        &self,
        query: &mut crate::query::pinned::PinnedQuery<'_>,
        calls: &mut impl crate::bounded::PinRoom<C>,
        mut begin: impl FnMut(&F::Queryable) -> Option<C>,
    ) -> bool {
        const {
            assert!(row_may_lie_in::<SubscriberCallback<F>, P>(), "a callback whose calls read its row in place, on another thread, needs its row out of every &mut of the tables: in the arena, on the lent policy");
        }
        if !Self::QUERYABLE_ROWS {
            return true;
        }
        let mut cursor = query.reached_from();
        loop {
            let place = cursor;
            let Some((_, row)) = self.subscribers().next_from(&mut cursor) else {
                query.resume_at(cursor);
                return true;
            };
            let Some(callback) = row.callback.queries() else {
                continue;
            };
            let found = QueryableRef {
                #[cfg(all(
                    feature = "alloc",
                    feature = "declare-queryable",
                    any(feature = "liveliness-token", feature = "declare-subscriber")
                ))]
                id: u64::from(row.id),
                pattern: text(&row.key.key),
                facts: row.facts,
                origin: row.origin,
                links: row.links,
                complete: row.complete,
            };
            if !query.reaches(found) {
                continue;
            }
            if calls.room_left() == 0 {
                query.resume_at(place);
                return false;
            }
            if let Some(call) = begin(callback) {
                let kept = calls.put(call).is_ok();
                debug_assert!(kept, "room for the call was found before it began");
            }
        }
    }

    /// The next row of `table` at or after `cursor` that was undeclared while a call of it ran and
    /// whose last call has ended since, taken out of its table: what the caller drops where no lock
    /// is held, its kind the variant. One walk over a table named as data, so a caller that lets
    /// go of every kind's rows writes one walk. A walk from cursor `0` to `None` finds every such
    /// row, each once, so a caller whose calls end with no lock held keeps no list of the rows that
    /// wait: the call that ended last leaves its mark in the row's latch alone
    /// ([`RowCallback::drained`]). `None` for a table whose rows hold no callback (the key
    /// expressions, the tokens, the write filters) and for one the tables do not keep.
    pub fn release_drained_row(
        &mut self,
        table: DeclaredTable,
        cursor: &mut usize,
    ) -> Option<TakenRow<F>> {
        // One table holds every kind of entity with a callback: its walk lets go of a row of any
        // of them, whichever of their names the word gives.
        let Some(ListenerKind::Samples | ListenerKind::Tokens | ListenerKind::Queries) =
            table.listener()
        else {
            return None;
        };
        Some(TakenRow::of_listener(
            release_drained(self.subscribers_mut(), cursor)?.into_callback(),
        ))
    }

    /// Begin a call of the entity `row` names, of whichever kind its table keeps, with the tables
    /// held: what the call is made with once they are let go, its kind the variant. `None` for a
    /// row that stands no more or is retired, a row of another kind than its table's name says, a
    /// table that holds no entity, and the session's own token, on which no call begins. End it
    /// with [`RowCallback::end`]; when that says it was the last call of a row undeclared
    /// meanwhile, let the row go with [`Self::release_entity`]. One body for every kind, whose
    /// callers name the row as data; a caller whose word's table is known where it is compiled
    /// carries that kind's begin alone ([`Listener::begin_of`]). A callback whose call reads the row where it lies is held only
    /// by a table of the lent policy, whose rows lie in the arena (`row_may_lie_in`).
    pub fn begin_entity(
        &self,
        row: DeclaredRow,
    ) -> Option<<SubscriberCallback<F> as RowCallback>::Call> {
        const {
            assert!(row_may_lie_in::<SubscriberCallback<F>, P>(), "a callback whose calls read its row in place, on another thread, needs its row out of every &mut of the tables: in the arena, on the lent policy");
        }
        let kind = row.table.listener()?;
        self.entity_row(row)?.callback.begin_of(kind)
    }

    /// Say, with the tables held and before the entity `row` names is undeclared, that its
    /// undeclaration waits for the calls of it that run ([`RowCallback::join`]): the latch it
    /// waits on, after which the row is its to let go of ([`Self::release_entity`]). `None` for a
    /// row that stands no more, a table that holds no entity, and a callback no join waits on.
    // Out of line: an undeclaration on a live session, one on a session a step ended and the
    // close each inlined the row's lookup.
    #[inline(never)]
    pub fn join_entity(&self, row: DeclaredRow) -> Option<&CallLatch> {
        self.entity_row(row)?.callback.join()
    }

    /// Let go of the entity `row` names, undeclared while a call of it ran, once an undeclaration
    /// that joined it ([`Self::join_entity`]) reads no call of it running: its callback, to drop
    /// where no lock is held. `None` for a row no slot holds retired, and a table that holds no
    /// entity.
    pub fn release_entity(&mut self, row: DeclaredRow) -> Option<TakenRow<F>> {
        row.table.listener()?;
        Some(TakenRow::of_listener(
            self.subscribers_mut()
                .release(SubscriberHandle::from_bits(row.row)?)?
                .into_callback(),
        ))
    }

    /// Let go of the entity whose row lies over `at`, undeclared while a call of it ran with no
    /// undeclaration waiting, once that call, its last, ended ([`crate::row_callback::Finish::Last`]):
    /// its callback, to drop where no lock is held. The row is found by where it lies, the one
    /// thing a call keeps of it, so no walk of the table looks for it. `None` for an address no
    /// retired row of the one table of entities covers.
    pub fn release_entity_over(&mut self, at: core::ptr::NonNull<u8>) -> Option<TakenRow<F>> {
        Some(TakenRow::of_listener(
            self.subscribers_mut()
                .release_over(at.as_ptr().cast_const())?
                .into_callback(),
        ))
    }

    /// Begin a call of the matching listener `handle` names, with the tables held: what the call is made
    /// with once they are let go, `None` when no live row is named. See [`Self::begin_entity`].
    pub fn begin_matching_listener(
        &self,
        handle: MatchingListenerHandle,
    ) -> Option<<F::Matching as RowCallback>::Call> {
        const {
            assert!(row_may_lie_in::<F::Matching, P>(), "a callback whose calls read its row in place, on another thread, needs its row out of every &mut of the tables: in the arena, on the lent policy");
        }
        self.kept_matching_listener(handle)?.callback.begin()
    }

    /// Let go of the matching listener `handle` named, undeclared while a call of it ran, once that call
    /// ended last: its row, to drop where no lock is held.
    pub fn release_matching_listener(
        &mut self,
        handle: MatchingListenerHandle,
    ) -> Option<Matching<F>> {
        self.kept_matching_mut()?.release(handle)
    }

    // ---- the tables, to read ---------------------------------------------------------------

    /// What the tables' set lends the table of the key expression declarations: its rows in the
    /// set's [`SessionRows`] on the lent and the region policies, nothing where the table keeps
    /// them itself.
    fn keyexprs_lend(
        &self,
    ) -> SlotsLend<KeyexprRow<P::Key, P::KeyLen>, { caps::MAX_DECLARED_KEYEXPRS }, P> {
        P::lend_field::<
            SessionRows<F, P>,
            SlotRows<KeyexprRow<P::Key, P::KeyLen>, { caps::MAX_DECLARED_KEYEXPRS }>,
        >(
            self.rows,
            core::mem::offset_of!(SessionRows<F, P>, keyexprs),
        )
    }

    /// What the tables' set lends the one table of entities ([`Self::keyexprs_lend`]).
    fn subscribers_lend(&self) -> SlotsLend<Subscriber<F, P>, SUBSCRIBER_ROWS, P> {
        P::lend_field::<SessionRows<F, P>, SlotRows<Subscriber<F, P>, SUBSCRIBER_ROWS>>(
            self.rows,
            core::mem::offset_of!(SessionRows<F, P>, subscribers),
        )
    }

    /// What the tables' set lends the write filters' table ([`Self::keyexprs_lend`]).
    fn write_filters_lend(&self) -> SlotsLend<WriteFilterRow<P::Key>, FILTER_ROWS, P> {
        P::lend_field::<SessionRows<F, P>, SlotRows<WriteFilterRow<P::Key>, FILTER_ROWS>>(
            self.rows,
            core::mem::offset_of!(SessionRows<F, P>, write_filters),
        )
    }

    /// What the tables' set lends the matching listeners' table ([`Self::keyexprs_lend`]).
    fn matching_lend(&self) -> SlotsLend<Matching<F>, { caps::MAX_MATCHING_LISTENERS }, P> {
        P::lend_field::<SessionRows<F, P>, SlotRows<Matching<F>, { caps::MAX_MATCHING_LISTENERS }>>(
            self.rows,
            core::mem::offset_of!(SessionRows<F, P>, matching),
        )
    }

    /// Keep the keys of every row the tables make from here on in `keys` ([`Storage::Keys`]): the
    /// session's key arena, on the lent and the region policies. Tables of no key arena keep no
    /// key, so a declaration that needs one is refused until they are handed one; a key a row holds
    /// already stays in the arena it was made in.
    pub fn keep_keys_in(&mut self, keys: P::Keys) {
        self.keys = keys;
    }

    /// What the set lends its held replies their rows by.
    #[cfg(feature = "storage-profile")]
    fn held_lend(&self) -> crate::reply_hold::HeldLend<P> {
        P::lend_field(self.rows, core::mem::offset_of!(SessionRows<F, P>, held))
    }

    /// What the tables' set lends the pending gets' table ([`Self::keyexprs_lend`]).
    fn pending_gets_lend(&self) -> SlotsLend<PendingGet<F, P>, PENDING_GET_ROWS, P> {
        P::lend_field::<SessionRows<F, P>, SlotRows<PendingGet<F, P>, PENDING_GET_ROWS>>(
            self.rows,
            core::mem::offset_of!(SessionRows<F, P>, pending_gets),
        )
    }

    /// The key expression declarations.
    pub fn keyexprs(&self) -> KeyexprsRef<'_, P> {
        self.keyexprs.lend_ref(self.keyexprs_lend())
    }

    /// The key expression declaration `handle` names, read in one call ([`SlotMap::get_in`]).
    pub fn keyexpr(&self, handle: KeyexprHandle) -> Option<&KeyexprRow<P::Key, P::KeyLen>> {
        self.keyexprs.get_in(self.keyexprs_lend(), handle)
    }

    /// The key expression declarations, to change.
    fn keyexprs_mut(&mut self) -> KeyexprsMut<'_, P> {
        let lend = self.keyexprs_lend();
        self.keyexprs.lend(lend)
    }

    /// The key expression declarations, to insert into: a slot added first when none is free.
    fn keyexprs_for_insert(&mut self) -> KeyexprsMut<'_, P> {
        let lend = self.keyexprs_lend();
        self.keyexprs.lend_for_insert(lend)
    }

    /// The one table of entities and the key expression declarations, both to change: what an
    /// undeclaration takes its row out of and lets go of its key's holds in.
    fn entities_and_keyexprs(&mut self) -> (SubscribersMut<'_, F, P>, KeyexprsMut<'_, P>) {
        let (entities, keyexprs) = (self.subscribers_lend(), self.keyexprs_lend());
        (
            self.subscribers.lend(entities),
            self.keyexprs.lend(keyexprs),
        )
    }

    /// The subscribers.
    pub fn subscribers(&self) -> SubscribersRef<'_, F, P> {
        self.subscribers.lend_ref(self.subscribers_lend())
    }

    /// The row of the one table of entities `handle` names, read in one call
    /// ([`SlotMap::get_in`]).
    pub fn subscriber(&self, handle: SubscriberHandle) -> Option<&Subscriber<F, P>> {
        self.subscribers.get_in(self.subscribers_lend(), handle)
    }

    /// The subscribers, to change.
    fn subscribers_mut(&mut self) -> SubscribersMut<'_, F, P> {
        let lend = self.subscribers_lend();
        self.subscribers.lend(lend)
    }

    /// The session's own queryables: the rows of the one table of entities of their kind, none
    /// where the tables keep no queryable ([`RowCallbacks::QueryablePresence`]).
    pub fn queryables(&self) -> &OwnQueryables<F, P> {
        OwnQueryables::of(self)
    }

    /// The queryables to ask, with the key expressions the session declared beside them as its
    /// own id space: a peer's query names its key through the one while the other is asked, so
    /// the two are borrowed apart.
    #[cfg(feature = "storage-profile")]
    pub fn queries_mut(
        &mut self,
    ) -> (
        crate::wireexpr_resolve::OwnSpace<'_, P>,
        OwnQueriesMut<'_, F, P>,
    ) {
        let (entities, keyexprs) = (self.subscribers_lend(), self.keyexprs_lend());
        (
            crate::wireexpr_resolve::OwnSpace::of_keyexprs(self.keyexprs.lend_ref(keyexprs)),
            OwnQueriesMut(self.subscribers.lend(entities)),
        )
    }

    /// The liveliness subscribers to tell, with the key expressions the session declared beside
    /// them as its own id space: a peer's token names its key through the one while the other is
    /// told, so the two are borrowed apart.
    #[cfg(feature = "storage-profile")]
    pub fn liveliness_mut(
        &mut self,
    ) -> (
        crate::wireexpr_resolve::OwnSpace<'_, P>,
        LivelinessSubscribersMut<'_, F, P>,
    ) {
        let (entities, keyexprs) = (self.subscribers_lend(), self.keyexprs_lend());
        (
            crate::wireexpr_resolve::OwnSpace::of_keyexprs(self.keyexprs.lend_ref(keyexprs)),
            LivelinessSubscribersMut(self.subscribers.lend(entities)),
        )
    }

    /// The session's own liveliness tokens: the rows of the one table of entities of their kind,
    /// none where the tables keep no token.
    pub fn tokens(&self) -> &OwnTokens<F, P> {
        OwnTokens::of(self)
    }

    /// The liveliness subscribers: the rows of the subscribers' one table of their kind, none
    /// where the tables keep no liveliness subscriber.
    pub fn liveliness_subscribers(&self) -> &LivelinessSubscribers<F, P> {
        LivelinessSubscribers::of(self)
    }

    /// The slots of the table of declarations `table`, apart from its rows ([`Slots`]): none
    /// where the tables keep no table of the kind.
    pub fn slots_of(&self, table: DeclaredTable) -> Slots<'_> {
        match table {
            DeclaredTable::Keyexprs => self.keyexprs().slots(),
            // One table holds every kind of entity, so each names its slots.
            DeclaredTable::Subscribers
            | DeclaredTable::LivelinessSubscribers
            | DeclaredTable::Tokens
            | DeclaredTable::Queryables => self.subscribers().slots(),
            DeclaredTable::Interests => {
                self.kept_write_filters().map_or(Slots::NONE, |t| t.slots())
            }
        }
    }

    /// The key expressions' table itself, apart from its rows: its bound and whether it took the
    /// memory of its rows. Its rows are read through [`Self::keyexprs`].
    pub fn keyexprs_table(&self) -> &Keyexprs<P> {
        &self.keyexprs
    }

    /// The one table of entities itself, apart from its rows: its bound and whether it took the
    /// memory of its rows. Its rows are read through [`Self::subscribers`].
    pub fn subscribers_table(&self) -> &Subscribers<F, P> {
        &self.subscribers
    }

    /// The write filters' table itself, apart from its rows, where the tables keep one: what its
    /// room is read off.
    fn write_filters_table(&self) -> Option<&WriteFilters<P>> {
        <F::FilterPresence as Presence>::get::<WriteFilters<P>>(&self.write_filters)
    }

    /// The write filters' table, where the tables keep one.
    pub fn kept_write_filters(&self) -> Option<WriteFiltersRef<'_, P>> {
        let lend = self.write_filters_lend();
        Some(self.write_filters_table()?.lend_ref(lend))
    }

    /// The write filters' table, to write, where the tables keep one.
    pub fn kept_write_filters_mut(&mut self) -> Option<WriteFiltersMut<'_, P>> {
        let lend = self.write_filters_lend();
        Some(
            <F::FilterPresence as Presence>::get_mut::<WriteFilters<P>>(&mut self.write_filters)?
                .lend(lend),
        )
    }

    /// The matching listeners' table itself, apart from its rows, where the tables keep one.
    fn matching_table(&self) -> Option<&MatchingListeners<F, P>> {
        <F::FilterPresence as Presence>::get::<MatchingListeners<F, P>>(&self.matching)
    }

    /// The matching listeners' table, where the tables keep one.
    pub fn kept_matching(&self) -> Option<MatchingListenersRef<'_, F>> {
        let lend = self.matching_lend();
        Some(self.matching_table()?.lend_ref(lend))
    }

    /// The matching listeners' table, to write, where the tables keep one.
    pub fn kept_matching_mut(&mut self) -> Option<MatchingListenersMut<'_, F>> {
        let lend = self.matching_lend();
        Some(
            <F::FilterPresence as Presence>::get_mut::<MatchingListeners<F, P>>(
                &mut self.matching,
            )?
            .lend(lend),
        )
    }

    /// The pending gets' table itself, apart from its rows, where the tables keep one.
    fn pending_gets_table(&self) -> Option<&PendingGets<F, P>> {
        <F::GetPresence as Presence>::get::<PendingGets<F, P>>(&self.pending_gets)
    }

    /// The pending gets' table, where the tables keep one.
    pub fn kept_pending_gets(&self) -> Option<PendingGetsRef<'_, F, P>> {
        let lend = self.pending_gets_lend();
        Some(self.pending_gets_table()?.lend_ref(lend))
    }

    /// The pending gets' table, to write, where the tables keep one.
    fn kept_pending_gets_mut(&mut self) -> Option<PendingGetsMut<'_, F, P>> {
        let lend = self.pending_gets_lend();
        Some(
            <F::GetPresence as Presence>::get_mut::<PendingGets<F, P>>(&mut self.pending_gets)?
                .lend(lend),
        )
    }

    /// The write filter `handle` names, where the tables keep them, read in one call
    /// ([`SlotMap::get_in`]).
    pub fn kept_write_filter(&self, handle: WriteFilterHandle) -> Option<&WriteFilterRow<P::Key>> {
        self.write_filters_table()?
            .get_in(self.write_filters_lend(), handle)
    }

    /// The write filter `handle` names, to change, where the tables keep them
    /// ([`SlotMap::get_mut_in`]).
    fn kept_write_filter_mut(
        &mut self,
        handle: WriteFilterHandle,
    ) -> Option<&mut WriteFilterRow<P::Key>> {
        let lend = self.write_filters_lend();
        <F::FilterPresence as Presence>::get_mut::<WriteFilters<P>>(&mut self.write_filters)?
            .get_mut_in(lend, handle)
    }

    /// The matching listener `handle` names, where the tables keep them, read in one call
    /// ([`SlotMap::get_in`]).
    pub fn kept_matching_listener(&self, handle: MatchingListenerHandle) -> Option<&Matching<F>> {
        self.matching_table()?.get_in(self.matching_lend(), handle)
    }

    /// The matching listener `handle` names, to change, where the tables keep them
    /// ([`SlotMap::get_mut_in`]).
    fn kept_matching_listener_mut(
        &mut self,
        handle: MatchingListenerHandle,
    ) -> Option<&mut Matching<F>> {
        let lend = self.matching_lend();
        <F::FilterPresence as Presence>::get_mut::<MatchingListeners<F, P>>(&mut self.matching)?
            .get_mut_in(lend, handle)
    }

    /// The pending get `handle` names, where the tables keep them, read in one call
    /// ([`SlotMap::get_in`]).
    pub fn kept_pending_get(&self, handle: PendingGetHandle) -> Option<&PendingGet<F, P>> {
        self.pending_gets_table()?
            .get_in(self.pending_gets_lend(), handle)
    }

    /// The pending get `handle` names, to change, where the tables keep them
    /// ([`SlotMap::get_mut_in`]).
    fn kept_pending_get_mut(&mut self, handle: PendingGetHandle) -> Option<&mut PendingGet<F, P>> {
        let lend = self.pending_gets_lend();
        <F::GetPresence as Presence>::get_mut::<PendingGets<F, P>>(&mut self.pending_gets)?
            .get_mut_in(lend, handle)
    }
}

impl<F: RowCallbacks<FilterPresence = Present>, P: Storage> SessionTables<F, P> {
    /// The write filters, on tables whose callbacks keep them.
    pub fn write_filters(&self) -> WriteFiltersRef<'_, P> {
        let lend = self.write_filters_lend();
        self.write_filters.lend_ref(lend)
    }

    /// The write filter `handle` names, read in one call ([`SlotMap::get_in`]).
    pub fn write_filter(&self, handle: WriteFilterHandle) -> Option<&WriteFilterRow<P::Key>> {
        self.write_filters.get_in(self.write_filters_lend(), handle)
    }

    /// The matching listeners, on tables whose callbacks keep write filters.
    pub fn matching_listeners(&self) -> MatchingListenersRef<'_, F> {
        let lend = self.matching_lend();
        self.matching.lend_ref(lend)
    }

    /// The matching listener `handle` names, read in one call ([`SlotMap::get_in`]).
    pub fn matching_listener(&self, handle: MatchingListenerHandle) -> Option<&Matching<F>> {
        self.matching.get_in(self.matching_lend(), handle)
    }
}

impl<F: RowCallbacks<GetPresence = Present>, P: Storage> SessionTables<F, P> {
    /// The pending gets, on tables whose callbacks keep them.
    pub fn pending_gets(&self) -> PendingGetsRef<'_, F, P> {
        let lend = self.pending_gets_lend();
        self.pending_gets.lend_ref(lend)
    }
}

impl<F: RowCallbacks, P: Storage> Default for SessionTables<F, P> {
    fn default() -> Self {
        Self::new()
    }
}

// The rows a set lends its tables lie apart from every table, so no table's own drop reaches
// them: the set drops them, where they lie, as it goes.
impl<F: RowCallbacks, P: Storage> Drop for SessionTables<F, P> {
    fn drop(&mut self) {
        if !P::ROWS_LENT_BY_SET {
            return;
        }
        let (keyexprs, entities) = (self.keyexprs_lend(), self.subscribers_lend());
        let (filters, matching, gets) = (
            self.write_filters_lend(),
            self.matching_lend(),
            self.pending_gets_lend(),
        );
        // SAFETY: each lend is the one the set lends its table, and the tables are reached by
        // nothing after their set's drop.
        unsafe {
            self.keyexprs.drop_lent_rows(keyexprs);
            self.subscribers.drop_lent_rows(entities);
            if let Some(table) =
                <F::FilterPresence as Presence>::get_mut::<WriteFilters<P>>(&mut self.write_filters)
            {
                table.drop_lent_rows(filters);
            }
            if let Some(table) = <F::FilterPresence as Presence>::get_mut::<MatchingListeners<F, P>>(
                &mut self.matching,
            ) {
                table.drop_lent_rows(matching);
            }
            if let Some(table) =
                <F::GetPresence as Presence>::get_mut::<PendingGets<F, P>>(&mut self.pending_gets)
            {
                table.drop_lent_rows(gets);
            }
        }
        #[cfg(feature = "storage-profile")]
        {
            let held = self.held_lend();
            // SAFETY: as above, for the held replies' rows.
            unsafe { self.held.drop_lent_rows(held) };
        }
    }
}

impl<F: RowCallbacks, P: Storage> fmt::Debug for SessionTables<F, P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionTables")
            .field("keyexprs", &self.keyexprs)
            .field("subscribers", &self.subscribers)
            .field(
                "write_filters",
                &<F::FilterPresence as Presence>::get::<WriteFilters<P>>(&self.write_filters),
            )
            .field(
                "matching",
                &<F::FilterPresence as Presence>::get::<MatchingListeners<F, P>>(&self.matching),
            )
            .field(
                "pending_gets",
                &<F::GetPresence as Presence>::get::<PendingGets<F, P>>(&self.pending_gets),
            )
            .finish()
    }
}

#[cfg(feature = "alloc")]
impl<F: RowCallbacks> SessionTables<F, crate::bounded::OnUse> {
    /// The tables of a session, each of at most the rows `rows` gives it, under the build's bound,
    /// none of them holding memory until its first row, their keys counted against the session's
    /// key budget (`keys`): what an open that takes its memory on use makes, from the limits it
    /// resolved. Nothing is taken, so nothing is refused here: a declaration past a table's count,
    /// or one the allocator or the budget has no room for, is refused when it is made.
    pub fn counted(keys: crate::on_use::BudgetKeys, rows: &TableRows) -> Self {
        // SAFETY: the on-use tables are `ZeroEmpty`: all zero bytes are tables of no rows.
        let mut tables: Self = unsafe { core::mem::zeroed() };
        tables.count_to(keys, rows);
        tables
    }

    /// Count tables of all zero bytes where they lie, as [`Self::counted`] makes them: each table
    /// held to the rows `rows` gives it, their keys counted against `keys`. What an open whose
    /// image is taken zero writes, the build's bound being every count's zero.
    pub fn count_to(&mut self, keys: crate::on_use::BudgetKeys, rows: &TableRows) {
        self.keys = keys;
        // The memory a table of fixed size keeps (`memo_slots`): the build's
        // `MATCH_MEMO_FIXED_SLOTS`, none unless the image asks for them.
        self.memo.make_slots(0);
        self.key_gate = KeyGate::of_build();
        self.keyexprs.count_to(rows.keyexprs);
        self.subscribers.count_to(Self::subscriber_rows(rows));
        self.subscriber_bounds = SubscriberBounds::of(rows);
        if let Some(filters) = <F::FilterPresence as Presence>::get_mut::<
            WriteFilters<crate::bounded::OnUse>,
        >(&mut self.write_filters)
        {
            filters.count_to(rows.write_filters());
        }
        self.plane_bounds = PlaneBounds::of(rows);
        if let Some(matching) = <F::FilterPresence as Presence>::get_mut::<
            MatchingListeners<F, crate::bounded::OnUse>,
        >(&mut self.matching)
        {
            matching.count_to(rows.matching_listeners);
        }
        if let Some(gets) = <F::GetPresence as Presence>::get_mut::<
            PendingGets<F, crate::bounded::OnUse>,
        >(&mut self.pending_gets)
        {
            gets.count_to(rows.pending_gets());
        }
        #[cfg(feature = "liveliness-get")]
        {
            self.get_bounds = GetBounds::of(rows);
        }
        self.held.count_to(rows.held_replies);
    }
}

// SAFETY: of a policy whose sequences are empty at all zero bytes (`ZeroSeqs`) and whose key handle
// is `ZeroEmpty` (the region's `LentKeys`, whose zero is no arena; the on-use `BudgetKeys`, whose
// zero is no budget): the ids are counts of ids handed out, a zero expression id is minted as 1,
// the request id and the epoch are counts, the gets' due time of zero is none; the key gate of zero
// is the open one; the match memory and the held replies are `ZeroEmpty` of such a policy; every
// table is a `SlotMap` of it (`ZeroEmpty`) or, absent, no bytes (`Presence` is sealed to the two);
// the plane bounds, the subscribers' bounds and the gets' bounds of zero are none. Nothing drops a
// value, every sequence holding none.
unsafe impl<F: RowCallbacks, P: crate::bounded::ZeroSeqs> ZeroEmpty for SessionTables<F, P> where
    P::Keys: ZeroEmpty
{
}

/// The lines a description holds for one [`SessionTables`], at most: the set's handle, where its
/// policy's sets lend by one, two for each of its five tables, one for its held replies; and its
/// one key arena handle.
pub const SESSION_TABLE_LINES: usize = 12;

/// The rows of a [`SessionTables`]: each table's [`SlotRows`] at the build's bound of it, none of a
/// kind the build keeps none of, what names, as a type, the rows the set's handle lends the tables
/// ([`Storage::Lend`]).
pub struct SessionRows<F: RowCallbacks, P: Storage = Region> {
    keyexprs: SlotRows<
        KeyexprRow<<P as Storage>::Key, <P as Storage>::KeyLen>,
        { caps::MAX_DECLARED_KEYEXPRS },
    >,
    subscribers: SlotRows<Subscriber<F, P>, SUBSCRIBER_ROWS>,
    write_filters: <F::FilterPresence as Presence>::Table<
        SlotRows<WriteFilterRow<<P as Storage>::Key>, FILTER_ROWS>,
    >,
    matching: <F::FilterPresence as Presence>::Table<
        SlotRows<Matching<F>, { caps::MAX_MATCHING_LISTENERS }>,
    >,
    pending_gets: <F::GetPresence as Presence>::Table<SlotRows<PendingGet<F, P>, PENDING_GET_ROWS>>,
    #[cfg(feature = "storage-profile")]
    held: [core::mem::MaybeUninit<crate::reply_hold::HeldReply<P>>; caps::MAX_PENDING_REPLIES],
}

// SAFETY: each table's rows are `SlotRows` (`ZeroEmpty`) or, of a kind not kept, no bytes
// (`Presence` is sealed to the two); the held replies' rows are `MaybeUninit`.
unsafe impl<F: RowCallbacks, P: Storage> ZeroEmpty for SessionRows<F, P> {}

/// The two lines of a table's columns, each lent the rows `count` states.
const fn counted(columns: [SeqPlace; 2], count: RowCount) -> [SeqPlace; 2] {
    let [meta, rows] = columns;
    [meta.counted(count), rows.counted(count)]
}

impl TableRows {
    /// The counts the lines of the tables' description are lent ([`SessionTables::places`]) but
    /// the one table of entities', whose rows are of the kinds the tables keep
    /// ([`SessionTables::row_counts`]).
    pub const fn counts(&self) -> RowCounts {
        RowCounts::NONE
            .with(RowCount::Keyexprs, self.keyexprs)
            .with(RowCount::Subscribers, self.subscribers)
            .with(RowCount::WriteFilters, self.write_filters())
            .with(RowCount::MatchingListeners, self.matching_listeners)
            .with(RowCount::PendingGets, self.pending_gets())
            .with(RowCount::HeldReplies, self.held_replies)
    }
}

impl<F: RowCallbacks, P: Described> SessionTables<F, P> {
    /// The description of tables at `at`: the set's handle where its policy's sets lend by one, a
    /// line for each column of each table the build keeps and one for the held replies, each lent
    /// the count of [`TableRows`] that holds it, and the tables' handle to the key arena: what a
    /// plan walks to lend a session its tables ([`lend_region`](crate::key_arena::lend_region)),
    /// and a region's open at the build's bounds
    /// ([`write_laid_out`](crate::bounded::write_laid_out)).
    pub const fn places(at: usize) -> RegionLines<SESSION_TABLE_LINES> {
        // The one table of entities is lent the rows of every kind the tables keep, and a
        // subscriber's alone where they keep no other kind.
        let subscriber_rows = if Self::OTHER_ROWS {
            RowCount::EntityRows
        } else {
            RowCount::Subscribers
        };
        let mut lines = RegionLines::EMPTY
            .keys_at(at.wrapping_add(core::mem::offset_of!(Self, keys)))
            .set_handle::<P>(at.wrapping_add(core::mem::offset_of!(Self, rows)));
        lines = lines
            .seqs(&counted(
                <Keyexprs<P>>::places(at.wrapping_add(core::mem::offset_of!(Self, keyexprs))),
                RowCount::Keyexprs,
            ))
            .seqs(&counted(
                <Subscribers<F, P>>::places(
                    at.wrapping_add(core::mem::offset_of!(Self, subscribers)),
                ),
                subscriber_rows,
            ));
        if <F::FilterPresence as Presence>::KEPT {
            lines = lines
                .seqs(&counted(
                    <WriteFilters<P>>::places(
                        at.wrapping_add(core::mem::offset_of!(Self, write_filters)),
                    ),
                    RowCount::WriteFilters,
                ))
                .seqs(&counted(
                    <MatchingListeners<F, P>>::places(
                        at.wrapping_add(core::mem::offset_of!(Self, matching)),
                    ),
                    RowCount::MatchingListeners,
                ));
        }
        if <F::GetPresence as Presence>::KEPT {
            lines = lines.seqs(&counted(
                <PendingGets<F, P>>::places(
                    at.wrapping_add(core::mem::offset_of!(Self, pending_gets)),
                ),
                RowCount::PendingGets,
            ));
        }
        #[cfg(feature = "storage-profile")]
        {
            lines = lines.seq(
                crate::reply_hold::HeldReplies::<P>::place(
                    at.wrapping_add(core::mem::offset_of!(Self, held)),
                )
                .counted(RowCount::HeldReplies),
            );
        }
        lines
    }
}

/// Whether a row whose callback is `Cb` may lie in a table of policy `P`: a callback whose calls
/// read its row where it lies ([`RowCallback::READS_ROW_IN_PLACE`]) is read on another thread while
/// the tables are held, so its row lies only where no `&mut` of the tables, nor of what holds them,
/// reaches it: behind the pointer a table keeps where its policy keeps every row apart from the
/// table and never moves one ([`Storage::ROWS_STAY_APART`]), whenever it took the memory (P3, P11).
const fn row_may_lie_in<Cb: RowCallback, P: Storage>() -> bool {
    !Cb::READS_ROW_IN_PLACE || P::ROWS_STAY_APART
}

/// A row whose calls read it where it lies ([`RowCallback::READS_ROW_IN_PLACE`]) is read by them
/// on other threads while the tables are held, so the dispatch reaches it only by a shared
/// reference; a row the tables call while held is handed exclusively.
// The walks of the samples pass a liveliness subscriber's row by: a sample reaches subscribers
// alone. Whether a row is handed shared is the row's, so a row of either kind whose calls read it
// in place is never reached by an exclusive reference.
impl<'a, Key: KeyBacking, S: RowCallback, L: RowCallback, T: RowCallback, Q: RowCallback>
    SubscriberRowsView
    for SlotsRef<'a, kind::Subscriber, SubscriberRow<Key, Listener<S, L, T, Q>>>
{
    fn any_row<F: FnMut(RowRef<'_>) -> bool>(&self, mut f: F) -> bool {
        self.iter().any(|(_, row)| {
            row.callback.samples().is_some()
                && f(RowRef {
                    pattern: text(&row.key.key),
                    facts: row.facts,
                    origin: row.origin,
                    links: row.links,
                })
        })
    }
}

impl<'a, Key: KeyBacking, S: RowCallback, L: RowCallback, T: RowCallback, Q: RowCallback>
    SubscriberRowsView
    for SlotsMut<'a, kind::Subscriber, SubscriberRow<Key, Listener<S, L, T, Q>>>
{
    fn any_row<F: FnMut(RowRef<'_>) -> bool>(&self, f: F) -> bool {
        self.read().any_row(f)
    }
}

impl<'a, Key: KeyBacking, S: RowCallback, L: RowCallback, T: RowCallback, Q: RowCallback>
    SubscriberRows for SlotsMut<'a, kind::Subscriber, SubscriberRow<Key, Listener<S, L, T, Q>>>
{
    type Sink = S;
    type RowId = SubscriberHandle;

    fn each_row_mut<F: FnMut(usize, RowRef<'_>, SubscriberHandle, RowAccess<'_, S>)>(
        &mut self,
        mut f: F,
    ) {
        if <Listener<S, L, T, Q> as RowCallback>::READS_ROW_IN_PLACE {
            for (place, handle, row) in self.read().live_handles() {
                if let Some(callback) = row.callback.samples() {
                    let found = RowRef {
                        pattern: text(&row.key.key),
                        facts: row.facts,
                        origin: row.origin,
                        links: row.links,
                    };
                    f(place, found, handle, RowAccess::InPlace(callback));
                }
            }
        } else {
            // The row's fields are borrowed apart: its key to read, its callback to change.
            for (place, handle, row) in self.live_handles_mut() {
                let found = RowRef {
                    pattern: text(&row.key.key),
                    facts: row.facts,
                    origin: row.origin,
                    links: row.links,
                };
                if let Some(callback) = row.callback.samples_mut() {
                    f(place, found, handle, RowAccess::Held(callback));
                }
            }
        }
    }

    fn sink_at(&mut self, position: usize) -> Option<(SubscriberHandle, RowAccess<'_, S>)> {
        if <Listener<S, L, T, Q> as RowCallback>::READS_ROW_IN_PLACE {
            let (handle, row) = self.read().live_handle_at(position)?;
            Some((handle, RowAccess::InPlace(row.callback.samples()?)))
        } else {
            let (handle, row) = self.live_handle_at_mut(position)?;
            Some((handle, RowAccess::Held(row.callback.samples_mut()?)))
        }
    }
}

impl<F: RowCallbacks, P: Storage> crate::pubsub::LocalSubscribers for SessionTables<F, P> {
    type Sink = F::Subscriber;
    type RowId = SubscriberHandle;
    type OwnPolicy = P;

    // The table set holds the key expressions the session declared: a peer's `M=0` key is read
    // from them where they lie.
    #[cfg(feature = "storage-profile")]
    fn own_space(&self) -> Option<crate::wireexpr_resolve::OwnSpace<'_, P>> {
        Some(crate::wireexpr_resolve::OwnSpace::of_keyexprs(
            self.keyexprs(),
        ))
    }

    fn epoch(&self) -> u64 {
        self.subscriber_epoch
    }

    fn next_subscription_id(&self) -> u64 {
        self.next_entity
            .next()
            .map_or(u64::from(u32::MAX).saturating_add(1), u64::from)
    }

    /// A row is told to a face its links admit.
    fn for_each_subscription(&self, to: FaceLink, f: &mut dyn FnMut(u64, &str, Locality)) {
        for (_, row) in self.subscribers().iter() {
            if row.callback.samples().is_some() && row.links.admits(to) {
                f(u64::from(row.id), text(&row.key.key), row.origin);
            }
        }
    }

    fn any_subscription(
        &self,
        to: FaceLink,
        f: &mut dyn FnMut(u64, &str, Locality) -> bool,
    ) -> bool {
        self.subscribers().iter().any(|(_, row)| {
            row.callback.samples().is_some()
                && row.links.admits(to)
                && f(u64::from(row.id), text(&row.key.key), row.origin)
        })
    }

    fn pattern_of(&self, id: u64) -> Option<&str> {
        self.subscribers()
            .iter()
            .find(|(_, row)| row.callback.samples().is_some() && u64::from(row.id) == id)
            .map(|(_, row)| text(&row.key.key))
    }

    fn next_entity_id(&self) -> Option<u32> {
        self.next_entity.next()
    }

    fn consume_entity_id(&mut self) {
        let _ = self.take_entity_id();
    }

    fn has_local_matching(&self, key: &str) -> bool {
        any_local_match(&self.subscribers(), key)
    }

    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    fn keeps_interests(&self) -> bool {
        !self.drops_interests
    }

    #[cfg(feature = "shared-application-half")]
    fn has_local_matching_any_origin(&self, key: &str) -> bool {
        crate::pubsub::any_local_match_any_origin(&self.subscribers(), key)
    }

    fn fire_matching<D: FnMut(Self::RowId, RowAccess<'_, Self::Sink>)>(
        &mut self,
        key: &str,
        local: bool,
        repeats_previous: bool,
        deliver: D,
    ) -> usize {
        let lend = self.subscribers_lend();
        fire_into_memoized(
            &mut self.subscribers.lend(lend),
            &mut self.memo,
            self.subscriber_epoch,
            key,
            HeardFrom::remote_through(!local, FaceLink::UNNAMED),
            repeats_previous,
            deliver,
        )
    }

    /// A key of a closed set is matched by its pattern like any other: the rows hold no entity of
    /// the image's to select by.
    fn deliver_from_peer<D: FnMut(Self::RowId, RowAccess<'_, Self::Sink>)>(
        &mut self,
        key: &str,
        class: Option<ClassId>,
        how: crate::pubsub::PeerDelivery,
        deliver: D,
    ) -> usize {
        if matches!(
            admit_from_peer(&mut self.key_gate, key, class),
            Admission::Refused
        ) {
            return 0;
        }
        let heard = HeardFrom::Peer(how.face);
        if how.no_allocation && !P::ENFORCES_CAPACITY {
            return scan_subscribers(&mut self.subscribers_mut(), key, heard, deliver, |_| {})
                .unwrap_or(0);
        }
        let lend = self.subscribers_lend();
        fire_into_memoized(
            &mut self.subscribers.lend(lend),
            &mut self.memo,
            self.subscriber_epoch,
            key,
            heard,
            how.repeats_previous,
            deliver,
        )
    }

    #[inline]
    fn deliver_from_peer_marked<D: FnMut(Self::RowId, RowAccess<'_, Self::Sink>)>(
        &mut self,
        key: &str,
        class: Option<ClassId>,
        face: FaceLink,
        mark: &mut crate::match_set::MatchEntry,
        deliver: D,
    ) -> usize {
        let lend = self.subscribers_lend();
        fire_into_marked(
            &mut self.subscribers.lend(lend),
            mark,
            self.subscriber_epoch,
            key,
            &mut self.key_gate,
            PeerOf { class, face },
            deliver,
        )
    }

    #[cfg(feature = "alloc")]
    fn end_plain_frame<X: crate::sink::SampleDelivery<Self::Sink, Self::RowId>>(
        &mut self,
        cx: &mut X,
    ) {
        if <SubscriberCallback<F> as RowCallback>::READS_ROW_IN_PLACE {
            for (handle, row) in self.subscribers().iter() {
                if let Some(callback) = row.callback.samples() {
                    cx.end_plain_frame(handle, RowAccess::InPlace(callback));
                }
            }
        } else {
            for (handle, row) in self.subscribers_mut().into_iter_mut() {
                if let Some(callback) = row.callback.samples_mut() {
                    cx.end_plain_frame(handle, RowAccess::Held(callback));
                }
            }
        }
    }
}

/// A walk of the rows of the subscribers' one table a message or a peer token reaches
/// ([`SessionTables::pin_subscribers`]): the key, read once, the kind of row it reaches and what
/// that kind's rule reads, and the place the next row is looked for from. Held by whoever delivers
/// the message or the token, beside the key, across the calls it makes with the tables let go, so
/// the tables keep nothing of a delivery under way.
pub struct PinnedFanOut<'k> {
    key: &'k str,
    /// The kind of row the walk reaches, and what its rule reads.
    reach: FanReach,
    /// The row of the image's allowance the session found for the peer the message came from.
    class: Option<ClassId>,
    /// A peer's message the key gate has not been asked of yet: asked at the first pin, so that a
    /// refusal is counted once for the message and not once for each row.
    ungated: bool,
    /// Deeper than the matcher's bound, or refused by the key gate: the message reaches no row.
    reaches_none: bool,
    /// The link of the face a peer's message or token came over, which a row hears it through
    /// only when its links admit it ([`RowLinks::admits`]); unnamed until it is said
    /// ([`Self::through`]).
    face: FaceLink,
    /// The place the next row is looked for from: the one after the row pinned last.
    next: usize,
}

/// The calls of the rows one message or one peer token reaches, pinned in one hold of the tables
/// ([`SessionTables::pin_subscribers`]), in the table's order: room for a call on every row of
/// one kind the table can hold, so one pin takes them all.
///
/// A fixed array the delivery holds in its own frame while it makes the calls with the tables let
/// go of, so it takes no heap; its cost is stack: [`PINNED_ROWS`] calls and a length. A call is a
/// row's address where the build keeps no liveliness subscriber (100 subscribers, 808 bytes on a
/// 64-bit target), and that address and its kind where it keeps them. A callback that puts on its
/// own session from inside the call holds a second one in a frame above the first, as a put holds
/// the calls the round captured for it.
pub type PinnedSubscribers<F> =
    crate::bounded::PinnedCalls<<SubscriberCallback<F> as RowCallback>::Call, PINNED_ROWS>;

/// The most rows of one kind the subscribers' one table holds: what one pin takes at once
/// ([`PinnedSubscribers`]).
pub const PINNED_ROWS: usize =
    if LIVELINESS_ROWS_BUILT && caps::MAX_LIVELINESS_SUBSCRIPTIONS > caps::MAX_SUBSCRIPTIONS {
        caps::MAX_LIVELINESS_SUBSCRIPTIONS
    } else {
        caps::MAX_SUBSCRIPTIONS
    };

/// Whether a peer token on `key` reaches the liveliness subscriber `row`: a row whose pattern
/// intersects the key, and, of a historical token, only one that asked for history. Whether the
/// row is a liveliness subscriber's is its callback's to say.
fn token_reaches<Key: KeyBacking, Cb>(
    row: &SubscriberRow<Key, Cb>,
    key: &str,
    historical: bool,
) -> bool {
    (!historical || row.history) && keyexpr_intersects(text(&row.key.key), key)
}

/// The kind of row a [`PinnedFanOut`] reaches: the subscribers, for a message, or the liveliness
/// subscribers, for a peer token.
#[derive(Clone, Copy, Debug)]
enum FanReach {
    /// A message: `remote` when it is a peer's, not the session's own, which reads which origins
    /// of the rows admit it, and what [`KeyFacts`] read of its key, which the rows' patterns are
    /// matched with. A token's rule reads no facts, so its fan reads none of its key.
    Samples { remote: bool, facts: KeyFacts },
    /// A peer token, `historical` when it answers a CURRENT interest, which reaches only the rows
    /// that asked for history.
    Tokens { historical: bool },
}

/// Whether `fan` reaches `row`: a row of the fan's kind, matched by the rule every walk of that
/// kind keeps (`row_reaches` for a message, `token_reaches` for a peer token).
fn fan_reaches<Key: KeyBacking, S, L, T, Q>(
    fan: &PinnedFanOut<'_>,
    row: &SubscriberRow<Key, Listener<S, L, T, Q>>,
) -> bool {
    match fan.reach {
        FanReach::Samples { remote, facts } => {
            row.callback.samples().is_some()
                && row_reaches(
                    &RowRef {
                        pattern: text(&row.key.key),
                        facts: row.facts,
                        origin: row.origin,
                        links: row.links,
                    },
                    fan.key,
                    facts,
                    HeardFrom::remote_through(remote, fan.face),
                )
        }
        FanReach::Tokens { historical } => {
            row.callback.tokens().is_some()
                && row.links.admits(fan.face)
                && token_reaches(row, fan.key, historical)
        }
    }
}

impl<'k> PinnedFanOut<'k> {
    /// The walk of the subscribers a peer's message on `key` reaches, from the table's first row:
    /// `class` is the row of the image's allowance the session found for the peer, which the key
    /// gate is asked with.
    pub fn new(key: &'k str, class: Option<ClassId>) -> Self {
        Self::from_origin(key, true, class)
    }

    /// The walk of the subscribers a message the session itself published on `key` reaches, from
    /// the table's first row: the rows whose origin admits the session's own messages. The
    /// application's own message is not put to the key gate.
    pub fn local(key: &'k str) -> Self {
        Self::from_origin(key, false, None)
    }

    /// The walk of the liveliness subscribers a peer token on `key` reaches, from the table's first
    /// row, `historical` when it answers a CURRENT interest. A token is put to no key gate.
    pub fn token(key: &'k str, historical: bool) -> Self {
        Self {
            key,
            reach: FanReach::Tokens { historical },
            class: None,
            ungated: false,
            reaches_none: false,
            face: FaceLink::UNNAMED,
            next: 0,
        }
    }

    /// This walk, of a message or a token that came over the face of `face`: a row whose links
    /// do not admit that face is not reached. A message of the session's own is heard by no
    /// face, and is reached whatever this says.
    pub fn through(self, face: FaceLink) -> Self {
        Self { face, ..self }
    }

    fn from_origin(key: &'k str, remote: bool, class: Option<ClassId>) -> Self {
        let facts = KeyFacts::of(key);
        Self {
            key,
            reach: FanReach::Samples { remote, facts },
            class,
            ungated: remote,
            reaches_none: past_matcher_depth(key, facts),
            face: FaceLink::UNNAMED,
            next: 0,
        }
    }
}

/// The queryable facts of `row`, as a query is matched against them.
fn queryable_ref<Key: KeyBacking, Cb>(row: &SubscriberRow<Key, Cb>) -> QueryableRef<'_> {
    QueryableRef {
        #[cfg(all(
            feature = "alloc",
            feature = "declare-queryable",
            any(feature = "liveliness-token", feature = "declare-subscriber")
        ))]
        id: u64::from(row.id),
        pattern: text(&row.key.key),
        facts: row.facts,
        origin: row.origin,
        links: row.links,
        complete: row.complete,
    }
}

/// Hand `f` each queryable of the one table of entities `rows` with its handle and its callback,
/// in the table's order: the one body of [`QueryableRows::each_row_mut`] for both of the
/// queryables' views. A row whose calls read it where it lies is handed shared, one only the
/// tables' holder reaches exclusively. A row of another kind is passed by.
fn each_queryable<F: RowCallbacks, P: Storage, G>(rows: &mut SubscribersMut<'_, F, P>, mut f: G)
where
    G: FnMut(QueryableRef<'_>, QueryableHandle, RowAccess<'_, F::Queryable>),
{
    if !SessionTables::<F, P>::QUERYABLE_ROWS {
        return;
    }
    if <SubscriberCallback<F> as RowCallback>::READS_ROW_IN_PLACE {
        for (_, handle, row) in rows.read().live_handles() {
            let Some(callback) = row.callback.queries() else {
                continue;
            };
            f(
                queryable_ref(row),
                handle.tag(),
                RowAccess::InPlace(callback),
            );
        }
    } else {
        // The row's fields are borrowed apart: its key to read, its callback to change.
        for (_, handle, row) in rows.live_handles_mut() {
            let found = QueryableRef {
                #[cfg(all(
                    feature = "alloc",
                    feature = "declare-queryable",
                    any(feature = "liveliness-token", feature = "declare-subscriber")
                ))]
                id: u64::from(row.id),
                pattern: text(&row.key.key),
                facts: row.facts,
                origin: row.origin,
                links: row.links,
                complete: row.complete,
            };
            if let Some(callback) = row.callback.queries_mut() {
                f(found, handle.tag(), RowAccess::Held(callback));
            }
        }
    }
}

/// Whether `f` holds for any queryable of `rows`, asked in the table's order until it does.
#[cfg(feature = "storage-profile")]
fn any_queryable<F: RowCallbacks, P: Storage, G: FnMut(QueryableRef<'_>) -> bool>(
    rows: SubscribersRef<'_, F, P>,
    mut f: G,
) -> bool {
    SessionTables::<F, P>::QUERYABLE_ROWS
        && rows
            .iter()
            .any(|(_, row)| row.callback.queries().is_some() && f(queryable_ref(row)))
}

impl<F: RowCallbacks, P: Storage> QueryableRows for OwnQueryables<F, P> {
    type Sink = F::Queryable;
    type RowId = QueryableHandle;

    fn each_row_mut<G: FnMut(QueryableRef<'_>, QueryableHandle, RowAccess<'_, F::Queryable>)>(
        &mut self,
        f: G,
    ) {
        each_queryable::<F, P, _>(&mut self.0.subscribers_mut(), f);
    }

    #[cfg(feature = "storage-profile")]
    fn any_row<G: FnMut(QueryableRef<'_>) -> bool>(&self, f: G) -> bool {
        any_queryable::<F, P, _>(self.0.subscribers(), f)
    }
}

impl<F: RowCallbacks, P: Storage> QueryableRows for OwnQueriesMut<'_, F, P> {
    type Sink = F::Queryable;
    type RowId = QueryableHandle;

    fn each_row_mut<G: FnMut(QueryableRef<'_>, QueryableHandle, RowAccess<'_, F::Queryable>)>(
        &mut self,
        f: G,
    ) {
        each_queryable::<F, P, _>(&mut self.0, f);
    }

    #[cfg(feature = "storage-profile")]
    fn any_row<G: FnMut(QueryableRef<'_>) -> bool>(&self, f: G) -> bool {
        any_queryable::<F, P, _>(self.0.read(), f)
    }
}

/// The liveliness subscribers of tables that keep none: a peer's token reaches none of them, and is
/// kept as one no subscriber hears is. What a caller that keeps no liveliness subscriber's table
/// hands a token's plane.
impl<T: crate::declare::liveliness_subscriber::LocalLivelinessSubscribers>
    crate::declare::liveliness_subscriber::LocalLivelinessSubscribers for AbsentTable<T>
{
    type Sink = T::Sink;
    type RowId = T::RowId;

    fn fire_matching<A, D>(
        &mut self,
        _keyexpr: &str,
        _historical: bool,
        _admits: A,
        _deliver: D,
    ) -> usize
    where
        A: FnMut(RowLinks) -> bool,
        D: FnMut(Self::RowId, RowAccess<'_, Self::Sink>),
    {
        0
    }

    fn pattern_of(&self, _interest_id: u64) -> Option<&str> {
        None
    }

    fn row_of(&mut self, _interest_id: u64) -> Option<(Self::RowId, RowAccess<'_, Self::Sink>)> {
        None
    }

    fn mark_history_complete(&mut self, _interest_id: u64) {}
}

/// The queryables are asked as a view of the one table of entities (`SessionTables::queryables`),
/// each body the one the lent view's is, over the rows of the queryables' kind.
impl<F: RowCallbacks, P: Storage> crate::query::LocalQueryables for OwnQueryables<F, P> {
    type Sink = F::Queryable;
    type RowId = QueryableHandle;

    #[cfg(feature = "storage-profile")]
    fn has_local_queryable(&self, query_keyexpr: &str, require_complete: bool) -> bool {
        any_local_queryable(self, query_keyexpr, require_complete)
    }

    #[cfg(all(feature = "storage-profile", feature = "shared-application-half"))]
    fn has_local_queryable_any_origin(&self, query_keyexpr: &str, require_complete: bool) -> bool {
        crate::query::any_local_queryable_any_origin(self, query_keyexpr, require_complete)
    }

    #[cfg(all(
        feature = "alloc",
        feature = "declare-queryable",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    ))]
    fn answer_queryable_interest<S: crate::response_sink::DeclareReplySink + ?Sized>(
        &self,
        interest_id: u64,
        pattern: Option<&str>,
        aggregate: bool,
        to: FaceLink,
        sink: &S,
    ) -> usize {
        answer_queryable_interest(self, interest_id, pattern, aggregate, to, sink)
    }

    fn fire_matching_queryables<D: FnMut(QueryableHandle, RowAccess<'_, Self::Sink>)>(
        &mut self,
        keyexpr: &str,
        keyexpr_facts: KeyFacts,
        heard: HeardFrom,
        target: Option<crate::query_mode::QueryTarget>,
        deliver: D,
    ) -> usize {
        fire_queryables(self, keyexpr, keyexpr_facts, heard, target, deliver)
    }
}

/// The queryables lent to be asked, apart from the key expressions a peer's query is resolved
/// through (`SessionTables::queries_mut`).
impl<F: RowCallbacks, P: Storage> crate::query::LocalQueryables for OwnQueriesMut<'_, F, P> {
    type Sink = F::Queryable;
    type RowId = QueryableHandle;

    #[cfg(feature = "storage-profile")]
    fn has_local_queryable(&self, query_keyexpr: &str, require_complete: bool) -> bool {
        any_local_queryable(self, query_keyexpr, require_complete)
    }

    #[cfg(all(feature = "storage-profile", feature = "shared-application-half"))]
    fn has_local_queryable_any_origin(&self, query_keyexpr: &str, require_complete: bool) -> bool {
        crate::query::any_local_queryable_any_origin(self, query_keyexpr, require_complete)
    }

    #[cfg(all(
        feature = "alloc",
        feature = "declare-queryable",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    ))]
    fn answer_queryable_interest<S: crate::response_sink::DeclareReplySink + ?Sized>(
        &self,
        interest_id: u64,
        pattern: Option<&str>,
        aggregate: bool,
        to: FaceLink,
        sink: &S,
    ) -> usize {
        answer_queryable_interest(self, interest_id, pattern, aggregate, to, sink)
    }

    fn fire_matching_queryables<D: FnMut(QueryableHandle, RowAccess<'_, Self::Sink>)>(
        &mut self,
        keyexpr: &str,
        keyexpr_facts: KeyFacts,
        heard: HeardFrom,
        target: Option<crate::query_mode::QueryTarget>,
        deliver: D,
    ) -> usize {
        fire_queryables(self, keyexpr, keyexpr_facts, heard, target, deliver)
    }
}

impl<'a, F: RowCallbacks, P: Storage> LivelinessSubscribersMut<'a, F, P> {
    /// The subscriber whose Interest is `interest_id`, to tell one sample, for all the lend lends:
    /// [`LocalLivelinessSubscribers::row_of`].
    ///
    /// [`LocalLivelinessSubscribers::row_of`]: crate::declare::liveliness_subscriber::LocalLivelinessSubscribers::row_of
    fn into_row_of(
        self,
        interest_id: u64,
    ) -> Option<(
        LivelinessSubscriberHandle,
        RowAccess<'a, F::LivelinessSubscriber>,
    )> {
        let (handle, _) = liveliness_row_of::<F, P>(self.0.read(), interest_id)?;
        if <SubscriberCallback<F> as RowCallback>::READS_ROW_IN_PLACE {
            let row = self.0.into_read().get(handle.tag())?;
            Some((handle, RowAccess::InPlace(row.callback.tokens()?)))
        } else {
            let row = self.0.into_mut(handle.tag())?;
            Some((handle, RowAccess::Held(row.callback.tokens_mut()?)))
        }
    }
}

/// As the subscribers' rows: a row whose calls read it where it lies is handed shared, one only
/// the tables' holder reaches exclusively. A row is found by its entity id, which is its
/// Interest's; a subscriber's row is passed by.
impl<F: RowCallbacks, P: Storage> crate::declare::liveliness_subscriber::LocalLivelinessSubscribers
    for LivelinessSubscribersMut<'_, F, P>
{
    type Sink = F::LivelinessSubscriber;
    type RowId = LivelinessSubscriberHandle;

    fn fire_matching<A, D>(
        &mut self,
        keyexpr: &str,
        historical: bool,
        mut admits: A,
        mut deliver: D,
    ) -> usize
    where
        A: FnMut(RowLinks) -> bool,
        D: FnMut(LivelinessSubscriberHandle, RowAccess<'_, F::LivelinessSubscriber>),
    {
        let mut fired: usize = 0;
        if <SubscriberCallback<F> as RowCallback>::READS_ROW_IN_PLACE {
            for (_, handle, row) in self.0.read().live_handles() {
                let Some(callback) = row.callback.tokens() else {
                    continue;
                };
                if token_reaches(row, keyexpr, historical) && admits(row.links) {
                    deliver(handle.tag(), RowAccess::InPlace(callback));
                    fired = fired.saturating_add(1);
                }
            }
        } else {
            for (_, handle, row) in self.0.live_handles_mut() {
                if !(token_reaches(&*row, keyexpr, historical) && admits(row.links)) {
                    continue;
                }
                if let Some(callback) = row.callback.tokens_mut() {
                    deliver(handle.tag(), RowAccess::Held(callback));
                    fired = fired.saturating_add(1);
                }
            }
        }
        fired
    }

    fn pattern_of(&self, interest_id: u64) -> Option<&str> {
        liveliness_row_of::<F, P>(self.0.read(), interest_id).map(|(_, row)| text(&row.key.key))
    }

    fn links_of(&self, interest_id: u64) -> RowLinks {
        liveliness_row_of::<F, P>(self.0.read(), interest_id)
            .map_or(RowLinks::ANY, |(_, row)| row.links)
    }

    fn row_of(
        &mut self,
        interest_id: u64,
    ) -> Option<(
        LivelinessSubscriberHandle,
        RowAccess<'_, F::LivelinessSubscriber>,
    )> {
        LivelinessSubscribersMut::<F, P>(self.0.reborrow()).into_row_of(interest_id)
    }

    fn mark_history_complete(&mut self, interest_id: u64) {
        if let Some((_, row)) = liveliness_row_of::<F, P>(self.0.read(), interest_id) {
            row.history_complete.set(true);
        }
    }
}

/// The liveliness subscribers as a view of the tables (`SessionTables::liveliness_subscribers`):
/// each body the lent view's, the one table lent for the call.
impl<F: RowCallbacks, P: Storage> crate::declare::liveliness_subscriber::LocalLivelinessSubscribers
    for LivelinessSubscribers<F, P>
{
    type Sink = F::LivelinessSubscriber;
    type RowId = LivelinessSubscriberHandle;

    fn fire_matching<A, D>(
        &mut self,
        keyexpr: &str,
        historical: bool,
        admits: A,
        deliver: D,
    ) -> usize
    where
        A: FnMut(RowLinks) -> bool,
        D: FnMut(LivelinessSubscriberHandle, RowAccess<'_, F::LivelinessSubscriber>),
    {
        crate::declare::liveliness_subscriber::LocalLivelinessSubscribers::fire_matching(
            &mut LivelinessSubscribersMut::<F, P>(self.0.subscribers_mut()),
            keyexpr,
            historical,
            admits,
            deliver,
        )
    }

    fn pattern_of(&self, interest_id: u64) -> Option<&str> {
        liveliness_row_of::<F, P>(self.0.subscribers(), interest_id)
            .map(|(_, row)| text(&row.key.key))
    }

    fn links_of(&self, interest_id: u64) -> RowLinks {
        liveliness_row_of::<F, P>(self.0.subscribers(), interest_id)
            .map_or(RowLinks::ANY, |(_, row)| row.links)
    }

    fn row_of(
        &mut self,
        interest_id: u64,
    ) -> Option<(
        LivelinessSubscriberHandle,
        RowAccess<'_, F::LivelinessSubscriber>,
    )> {
        LivelinessSubscribersMut::<F, P>(self.0.subscribers_mut()).into_row_of(interest_id)
    }

    fn mark_history_complete(&mut self, interest_id: u64) {
        if let Some((_, row)) = liveliness_row_of::<F, P>(self.0.subscribers(), interest_id) {
            row.history_complete.set(true);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
