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
//! A row owns its callback, of the type the build's [`RowCallbacks`] names, beside the latch its
//! calls are counted on ([`Latched`]). A call of it pins the row's latch (`begin_*`); a row
//! undeclared while a call of it runs leaves every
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
//! [`Latched`]: crate::row_callback::Latched
//! [`PeerDeclarations`]: crate::session_tables::PeerDeclarations

use core::cell::Cell;
use core::fmt;
// Chosen by what the target has and not by the profile, since the module is built on every core:
// one with no compare-and-swap (`thumbv6m`) takes `portable-atomic`'s, which the crate depends on
// for every core with no 64-bit atomic, and so for that one.
#[cfg(not(target_has_atomic = "32"))]
use crate::atomic_update::TryUpdate;
#[cfg(target_has_atomic = "32")]
use core::sync::atomic::AtomicU32;
#[cfg(not(target_has_atomic = "32"))]
use portable_atomic::AtomicU32;

use crate::bounded::KeyPlans;
use crate::bounded::{
    ByteBacking, Described, KeyBacking, KeyFound, KeyLength, KeyMaker, KeyUnkept, Profile, Region,
    RegionLines, RowCount, RowCounts, SeqPlace, Storage, ZeroEmpty,
};
use crate::caps;
use crate::declare_form::RetractionKey;
use crate::key_gate::{ClassId, KeyGate};
use crate::keyexpr_match::{keyexpr_intersects, keyexpr_intersects_text_with, KeyFacts};
use crate::link_restriction::{FaceLink, RowLinks};
use crate::locality::Locality;
use crate::named_key::{NamedKey, Prefix};
use crate::policy::{
    ConsolidationTie, DeclaredKeyAnnounce, DeclaredKeyRetire, RedeclaredKeyAnnounce, SessionPolicy,
};
use crate::policy_binding::{Bound, PolicyValue};
use crate::pubsub::{
    admit_from_peer, any_local_match, fire_into_planned, past_matcher_depth, row_hears, Admission,
    HeardFrom, RowRef, SubscriberRows, SubscriberRowsView,
};
use crate::qos::QosLevels;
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
use crate::row_callback::{
    CallLatch, EntityCallback, Latched, Listener, ListenerKind, RowCall, RowCallback, RowLatch,
};
use crate::session_zid::SessionZid;
use crate::sink::{RowAccess, RowPlace};
use crate::slot_map::{
    Handle, Removal, RowLayout, SlotMap, SlotRows, Slots, SlotsLend, SlotsMut, SlotsRef, Vacant,
};
use crate::wire_id::{EntityId, ExprId, RequestId};
use crate::wire_key::MappedId;
use row_fact::RowFact;
use told::{Quota, Telling, ToldTable};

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
    /// The matching listeners, which no peer is told of.
    MatchingListeners = 6,
    /// The declarations the subscribers an aggregate includes stand on, each told as a
    /// subscriber on its aggregate.
    #[cfg(feature = "declaration-aggregation")]
    Aggregates = 7,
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
            6 => Self::MatchingListeners,
            #[cfg(feature = "declaration-aggregation")]
            7 => Self::Aggregates,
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
            Self::MatchingListeners => Some(ListenerKind::Matching),
            #[cfg(feature = "declaration-aggregation")]
            Self::Aggregates => Some(ListenerKind::Aggregate),
            Self::Keyexprs | Self::Interests => None,
        }
    }

    /// The table a row of the one table of entities of `kind` is named by: the inverse of
    /// [`Self::listener`], read off the kind's facts ([`ListenerKind::facts`]).
    pub const fn of_listener(kind: ListenerKind) -> Self {
        kind.facts().table
    }
}

/// What a call of a kind's callback is handed ([`KindFacts::record`]): the record a hand-out
/// pins the kind's rows for, so one pin of the one table of entities takes the rows of the kinds
/// its record is handed to and no other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KindRecord {
    /// A sample: a subscriber's.
    Sample,
    /// A token's change: a liveliness subscriber's.
    Token,
    /// A query: a queryable's.
    Query,
    /// A matching verdict: a matching listener's.
    Verdict,
    /// Nothing, no call being begun on the row: the session's own token's.
    Nothing,
}

/// What a kind of entity of the one table of entities is, read as data by every body that takes
/// a row of any kind: one row of facts per kind ([`ListenerKind::facts`]), the one table the
/// declarations and the hand-outs read alike, where a body per kind would each say it again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KindFacts {
    /// The table its rows are named by ([`DeclaredRow`]).
    pub table: DeclaredTable,
    /// What a call of its callback is handed.
    pub record: KindRecord,
}

impl ListenerKind {
    /// The kind's facts ([`KindFacts`]).
    pub const fn facts(self) -> KindFacts {
        match self {
            Self::Samples => KindFacts {
                table: DeclaredTable::Subscribers,
                record: KindRecord::Sample,
            },
            Self::Tokens => KindFacts {
                table: DeclaredTable::LivelinessSubscribers,
                record: KindRecord::Token,
            },
            Self::Token => KindFacts {
                table: DeclaredTable::Tokens,
                record: KindRecord::Nothing,
            },
            Self::Queries => KindFacts {
                table: DeclaredTable::Queryables,
                record: KindRecord::Query,
            },
            Self::Matching => KindFacts {
                table: DeclaredTable::MatchingListeners,
                record: KindRecord::Verdict,
            },
            #[cfg(feature = "declaration-aggregation")]
            Self::Aggregate => KindFacts {
                table: DeclaredTable::Aggregates,
                record: KindRecord::Nothing,
            },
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

impl DeclaredKind for kind::MatchingListener {
    const TABLE: DeclaredTable = DeclaredTable::MatchingListeners;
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

    /// The row a declaration's word names ([`SessionTables::entity_word`]) at the low half of
    /// the generation it holds, which a handle names, and that whole generation; `None` for a
    /// word of no table or of an index of zero. Whether the row stands at that generation is the
    /// tables' to say ([`SessionTables::row_of_entity_word`]).
    pub fn in_word(word: u64) -> Option<(Self, u32)> {
        let table = DeclaredTable::of_code(word >> ENTITY_WORD_TABLE_SHIFT)?;
        let generation = (word >> ENTITY_WORD_GENERATION_SHIFT) as u32;
        // A handle names the low half of the generation above its index.
        let bits = (u32::from(generation as u16) << 16) | u32::from(word as u16);
        let row = core::num::NonZeroU32::new(bits)?;
        Handle::<()>::from_bits(row)?;
        Some((Self { table, row }, generation))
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

/// Where an entity's word ([`SessionTables::entity_word`]) holds its table's code: above its
/// generation, and under the two top bits a port tags the words of its own rows with.
pub const ENTITY_WORD_TABLE_SHIFT: u32 = 48;
/// Where an entity's word holds the whole generation of its row: above its 16-bit index.
const ENTITY_WORD_GENERATION_SHIFT: u32 = 16;
const _: () = assert!(ENTITY_WORD_TABLE_SHIFT + u8::BITS <= 62);

/// Why an entity's word names no row standing ([`SessionTables::row_of_entity_word`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StaleWord {
    /// The word is one of a session that held the place before this one, which has closed.
    EarlierSession,
    /// The word names no row of this session: its row went, or no row writes such a word.
    Unknown,
}

/// A face of the session, as its engine names it: the link a get was asked on.
pub type FaceId = u64;

/// The write filters' rows at the build's bound of them: a publisher's and a querier's each, and
/// the one each matching listener declared on a key judges through.
pub type FilterSlots<T> = SlotRows<
    T,
    {
        let publishers = caps::MAX_PUBLISHERS;
        let queriers = caps::MAX_QUERIERS;
        let matching = caps::MAX_MATCHING_LISTENERS;
        publishers.saturating_add(queriers).saturating_add(matching)
    },
>;

/// The build's bound of the write filters, the rows of their table ([`FilterSlots`]).
pub const FILTER_ROWS: usize = FilterSlots::<()>::ROWS;

/// The rows of the one table of entities at the build's bound of it: a subscriber's rows each
/// and, where the build keeps them, a liveliness subscriber's each (`liveliness-subscriber`), a
/// token's each (`liveliness-token`), a queryable's each (`query-queryable`) and a matching
/// listener's each, every row of any kind a row of the one table, as zenoh-pico keeps both
/// subscriber kinds as one subscription row
/// (`vendor/zenoh-pico/src/session/subscription.c` @
/// `_z_subscription_rc_t _z_register_subscription(_z_session_t *zn, _z_subscriber_kind_t kind`).
pub type SubscriberSlots<T> = SlotRows<
    T,
    {
        let subscriptions = caps::MAX_SUBSCRIPTIONS;
        let liveliness = caps::MAX_LIVELINESS_SUBSCRIPTIONS;
        let tokens = caps::MAX_LOCAL_TOKENS;
        let queryables = caps::MAX_QUERYABLES;
        let history = caps::MAX_HISTORY_QUERYABLES;
        let matching = caps::MAX_MATCHING_LISTENERS;
        subscriptions
            .saturating_add(if LIVELINESS_ROWS_BUILT { liveliness } else { 0 })
            .saturating_add(if TOKEN_ROWS_BUILT { tokens } else { 0 })
            .saturating_add(if QUERYABLE_ROWS_BUILT {
                queryables.saturating_add(history)
            } else {
                0
            })
            .saturating_add(matching)
    },
>;

/// The build's bound of the one table of entities, the rows of its table ([`SubscriberSlots`]).
pub const SUBSCRIBER_ROWS: usize = SubscriberSlots::<()>::ROWS;

/// Whether the build lays a liveliness subscriber's rows out in the subscribers' one table.
const LIVELINESS_ROWS_BUILT: bool = cfg!(any(test, feature = "liveliness-subscriber"));

/// Whether the build lays the session's own tokens' rows out in the one table of entities.
const TOKEN_ROWS_BUILT: bool = cfg!(any(test, feature = "liveliness-token"));

/// Whether the build lays the session's own queryables' rows out in the one table of entities.
const QUERYABLE_ROWS_BUILT: bool = cfg!(any(test, feature = "query-queryable"));

/// The pending gets' rows at the build's bound of them: a query's each and, where the build asks
/// for liveliness snapshots (`liveliness-get`), a snapshot's each, every get of either kind a row
/// of the one table.
pub type PendingGetSlots<T> = SlotRows<
    T,
    {
        let queries = caps::MAX_PENDING_QUERIES;
        let snapshots = caps::MAX_PENDING_LIVELINESS_GETS;
        queries.saturating_add(if cfg!(feature = "liveliness-get") {
            snapshots
        } else {
            0
        })
    },
>;

/// The build's bound of the pending gets, the rows of their table ([`PendingGetSlots`]).
pub const PENDING_GET_ROWS: usize = PendingGetSlots::<()>::ROWS;

/// What a pending get is, which bounds how many of it the gets' table holds at once
/// ([`TableRows::pending_queries`], [`TableRows::pending_snapshots`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GetKind {
    /// A query.
    Query,
    /// A liveliness snapshot: none in a build that asks for none (`liveliness-get`).
    Snapshot,
}

/// What an answer handed to a pending get is ([`SessionTables::admit_reply`]): a Response to a
/// query, with the key gate of what it came from (a face, or the session's own queryables), or an
/// alive token answering a liveliness snapshot, which no key gate reads.
#[cfg(feature = "storage-profile")]
pub enum Answering<'g> {
    /// A Response, read through the key gate of what it came from before any get's row is.
    Reply(&'g mut crate::reply::ReplyReceive),
    /// An alive token.
    Token,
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
    /// The latch each row that keeps a callback counts its calls on ([`Latched`]): the engine's
    /// thread form's where a call is made after the tables are let go, and
    /// [`crate::row_callback::NoCalls`] for callbacks the tables call only while they are held.
    type Latch: RowLatch;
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
    /// What the tables keep of each face's peer's view of the declarations, and the retractions
    /// owed ([`told::ToldState`]): of no bytes ([`told::Untold`]) where no writer reads it.
    type Told<K>: told::ToldState<K>;
    /// The column of a pending get's row keeping what its legs still owe: the count of its Finals
    /// ([`crate::get_legs::FinalCount`]), or the faces that owe them
    /// ([`crate::get_legs::OwedLegs`], a bit for each place of the engine's face table, of no word
    /// for tables that hold no get's legs).
    type GetLegs: crate::get_legs::LegColumn;
    /// Where the tables tell of each subscriber's row as it is written and before it goes, for a
    /// reader that walks a message's fan while another holds the tables
    /// ([`PinnedFanOut::pin_published`]): [`Unpublished`] for tables read by their holder alone.
    type Published<Row>: RowsPublished<Row>;
}

/// Where a session's tables tell of each subscriber's row as it is written and before it goes,
/// and of whether the key gate asks anything of a peer's message, for a reader that walks a
/// message's fan over those rows while another holds the tables
/// ([`PinnedFanOut::pin_published`]). Told by the tables' holder alone, with them held.
///
/// # Safety
/// A handle of all zero bytes, and one of `Default`, tells no one: tables of all zero bytes are
/// tables of no rows ([`ZeroEmpty`]) and are told where to publish once they are made
/// ([`SessionTables::publish_rows_to`]).
pub unsafe trait RowsPublished<Row>: Default {
    /// Whether anything is told: `false` leaves every telling out of the build.
    const TOLD: bool;

    /// The subscriber's row at `place` of the one table of entities was written at `row`, where
    /// it stays until it is withdrawn.
    fn written(&mut self, place: usize, row: core::ptr::NonNull<Row>);

    /// The subscriber's row at `place` goes: told before its slot is touched, and returning only
    /// once no reader that found it still reads it.
    fn withdrawn(&mut self, place: usize);

    /// Whether the key gate admits a peer's message without asking anything of it, as an open
    /// gate does: asking a closed one counts on it, which only the tables' holder writes.
    fn gated(&mut self, open: bool);
}

/// The tables of a session no reader walks apart from their holder: nothing is told.
#[derive(Clone, Copy, Debug, Default)]
pub struct Unpublished;

// SAFETY: of no bytes, so all zero bytes are it, and it tells no one.
unsafe impl<Row> RowsPublished<Row> for Unpublished {
    const TOLD: bool = false;

    fn written(&mut self, _: usize, _: core::ptr::NonNull<Row>) {}

    fn withdrawn(&mut self, _: usize) {}

    fn gated(&mut self, _: bool) {}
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

    /// A callback of the kind as a variant of a row's callback holds it: `T` where the kind is
    /// kept, and [`Unkept`] where it is not, as [`Self::Record`] holds a value, so the variant
    /// takes no room and no arm of it is built ([`Listener::Matching`]).
    type Called<T: RowCallback>: RowCallback;

    /// `callback` as a variant holds it, where the kind is kept; handed back where it is not,
    /// for a refusal to hand on.
    fn called<T: RowCallback>(callback: T) -> Result<Self::Called<T>, T>;

    /// The callback `called` holds.
    fn read_called<T: RowCallback>(called: &Self::Called<T>) -> &T;

    /// The callback `called` holds, taken out of it.
    fn take_called<T: RowCallback>(called: Self::Called<T>) -> T;

    /// The value `record` holds.
    fn read<T>(record: &Self::Record<T>) -> &T;

    /// The value `record` holds, to write.
    fn read_mut<T>(record: &mut Self::Record<T>) -> &mut T;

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

impl<T> Clone for Unkept<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Unkept<T> {}

impl<T> fmt::Debug for Unkept<T> {
    fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.absurd()
    }
}

// A kind a build keeps none of is a variant of a row's callback no row holds ([`Listener`]).
impl<T> RowCallback for Unkept<T> {
    const CALLED: bool = false;

    fn called(&self) -> bool {
        self.absurd()
    }

    fn retiring(&self) {
        self.absurd()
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

    type Called<T: RowCallback> = T;

    fn called<T: RowCallback>(callback: T) -> Result<T, T> {
        Ok(callback)
    }

    fn read_called<T: RowCallback>(called: &T) -> &T {
        called
    }

    fn take_called<T: RowCallback>(called: T) -> T {
        called
    }

    fn read<T>(record: &T) -> &T {
        record
    }

    fn read_mut<T>(record: &mut T) -> &mut T {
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

    type Called<T: RowCallback> = Unkept<T>;

    fn called<T: RowCallback>(callback: T) -> Result<Unkept<T>, T> {
        Err(callback)
    }

    fn read_called<T: RowCallback>(called: &Unkept<T>) -> &T {
        called.absurd()
    }

    fn take_called<T: RowCallback>(called: Unkept<T>) -> T {
        called.absurd()
    }

    fn read<T>(record: &Unkept<T>) -> &T {
        record.absurd()
    }

    fn read_mut<T>(record: &mut Unkept<T>) -> &mut T {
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

    /// [`Self::declares`] as a matching listener on a key counts the peers' entities
    /// (`SessionTables::declare_matching`): the same answer unless the session reads
    /// a matching status by another rule than the one its writes are sent by (the
    /// `querier-matching-includes` policy). A write filter of an entity asks
    /// [`Self::declares`], which is where its put or its get goes.
    fn matching_declares(&self, plane: Plane, key: &str) -> bool {
        self.declares(plane, key)
    }

    /// [`Self::declares`] for an entity's write filter, `aggregate` whether its Interest asked
    /// its peers for an aggregated answer, as a zenoh-pico client's publisher and querier ask: the
    /// same answer unless the session reads such a filter by another rule (the
    /// `aggregate-filter-match` policy). One question for either filter, so each reader of a
    /// verdict holds one read of the peers.
    fn declares_asked(&self, plane: Plane, key: &str, _aggregate: bool) -> bool {
        self.declares(plane, key)
    }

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

    /// The form an entity's write filter is written with: its key named by the declaration the
    /// entity's is, which the filter holds as its own, the entity's hold of it handed where the
    /// entity's is, and retracted by its id alone, as its Interest's Final names no key.
    fn as_filters(self) -> Self {
        Self {
            prefix: self.prefix,
            own: self
                .prefix
                .filter(|prefix| self.handed() == Some(*prefix))
                .map(OwnDeclaration::handed),
            retraction: Retraction::ById,
        }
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

    /// The declaration the key is named by where it is told as `telling` says: the one the row
    /// announces it on as it is made, and the entity's own where the row holds one when it is
    /// told again, as zenoh-pico's push to a new peer names a subscription by its own key
    /// (`vendor/zenoh-pico/src/session/interest.c` @
    /// `_z_declared_keyexpr_alias_to_wire(&_Z_RC_IN_VAL(sub)->_key, zn)`) where its declaration
    /// named the caller's (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `_z_wireexpr_t wire_expr = _z_declared_keyexpr_alias_to_wire(keyexpr, _Z_RC_IN_VAL(zn));`).
    /// The two differ only where `entity-key-declaration` announces an entity on the caller's key
    /// and declares one of its own (`own_key::OwnKeyRule::on_callers_key`).
    pub fn told_by(&self, telling: Telling) -> Option<KeyexprHandle> {
        match telling {
            Telling::AsMade => self.prefix,
            Telling::Again => self.named.or(self.prefix),
        }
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

/// Where a key expression declaration stands toward the peers: the one state of its life on the
/// wire. A declaration is made `Local` or `OnWire` as the session's `declared-key-announce`
/// says ([`SessionTables::rule`]); the first entity named on a `Local` one moves it
/// `OnWire` ([`SessionTables::tell_keyexpr`]); its last holder's going removes it, or keeps an
/// `OnWire` one `Retired` as `declared-key-retire` says, until the next declaration of its
/// key holds it `OnWire` again. Only a declaration past `Local` names a key on the wire
/// ([`KeyexprRow::told`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyexprStage {
    /// Declared in the session alone: no peer was told it, so a key it begins is sent whole.
    Local,
    /// Told to the peers, which name a key it begins by its id.
    OnWire,
    /// Told to the peers and held by no one: still declared to them, its id kept from every other
    /// key, until the session closes or the table needs its row.
    Retired,
}

/// What the session's policies, and a close it began, say of its declarations' life on the wire
/// ([`KeyexprStage`]). Each policy is held as the session's policy holds it ([`Bound`]), so one the
/// build fixes to a value is held in no byte and read as a constant, and the branches of its other
/// values are not built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct KeyexprRules {
    /// `declared-key-announce`: `at-first-entity` makes a new declaration `Local`.
    announce: Bound<DeclaredKeyAnnounce, { DeclaredKeyAnnounce::HELD }>,
    /// `declared-key-retire`: `at-close` retires a told declaration at its last holder's going.
    retire: Bound<DeclaredKeyRetire, { DeclaredKeyRetire::HELD }>,
    /// The program's close has begun undeclaring the session's entities
    /// ([`SessionTables::begin_close_undeclarations`]): a told declaration's last holder retires
    /// it whatever `declared-key-retire` says, for the close that follows takes it with the links.
    close_begun: bool,
    /// `redeclared-key-announce`: `again` tells a told declaration held once more again.
    redeclared: Bound<RedeclaredKeyAnnounce, { RedeclaredKeyAnnounce::HELD }>,
}

impl Default for KeyexprRules {
    fn default() -> Self {
        Self::UNRULED
    }
}

impl KeyexprRules {
    /// The rules of tables no open has ruled yet ([`SessionTables::rule`]): upstream's, each
    /// where the build's domain holds it, as the tables' zero bytes are.
    const UNRULED: Self = Self {
        announce: Bound::or_build_default(
            DeclaredKeyAnnounce::AtDeclare,
            DeclaredKeyAnnounce::AtDeclare as usize,
        ),
        retire: Bound::or_build_default(
            DeclaredKeyRetire::AtUndeclare,
            DeclaredKeyRetire::AtUndeclare as usize,
        ),
        close_begun: false,
        redeclared: Bound::or_build_default(
            RedeclaredKeyAnnounce::Once,
            RedeclaredKeyAnnounce::Once as usize,
        ),
    };

    /// The rules `policy` states, `begun` the close's mark. Each value is one the policy holds,
    /// so inside the build's domain.
    fn of(policy: &SessionPolicy, begun: bool) -> Self {
        Self {
            announce: Bound::inside(policy.declared_key_announce()),
            retire: Bound::inside(policy.declared_key_retire()),
            close_begun: begun,
            redeclared: Bound::inside(policy.redeclared_key_announce()),
        }
    }

    /// The stage a new declaration is made in.
    fn made(self) -> KeyexprStage {
        if self.announce.get() == DeclaredKeyAnnounce::AtFirstEntity {
            KeyexprStage::Local
        } else {
            KeyexprStage::OnWire
        }
    }

    /// Whether a told declaration's last holder retires it rather than retracting it.
    fn retires(self) -> bool {
        self.retire.get() == DeclaredKeyRetire::AtClose || self.close_begun
    }

    /// Whether a told declaration held once more is told again.
    fn again(self) -> bool {
        self.redeclared.get() == RedeclaredKeyAnnounce::Again
    }
}

/// A key expression the session declares. `Len` is the integer its key's length is kept in
/// ([`Storage::KeyLen`]).
#[derive(Debug)]
pub struct KeyexprRow<Key, Len = caps::KeyLen> {
    key: Key,
    head: KeyexprHead<Len>,
    stage: KeyexprStage,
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
        self.head.links()
    }

    /// Where the declaration stands toward the peers.
    pub fn stage(&self) -> KeyexprStage {
        self.stage
    }

    /// Whether the peers were told the declaration, so its id may name a key on the wire.
    pub fn told(&self) -> bool {
        self.stage != KeyexprStage::Local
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
/// ([`SessionTables::let_go_of_keyexpr`]), which removes the row and has the declaration retracted.
///
/// A holder names the row by its address, so the count's word carries only what tells the row's
/// declarations apart: the generation of the row's slot, which moves each time a row leaves it.
/// A hold kept past a retraction that took the declaration whatever held it is then told from
/// every declaration that takes the row after it: the slot is spent before the 16 bits the word
/// keeps name one of its generations again (`slot_map`'s `Core::next_generation`), so a stale
/// hold never reads as a later declaration's. A slot spent leaves a bounded table one row short
/// for the rest of its session, and a table all of whose slots are spent refuses every later
/// declaration as full; the slots wear evenly (its free list is first in, first out), so that
/// takes as many declarations as the table has rows, each taken 65536 times.
#[derive(Debug)]
#[repr(C)]
pub struct KeyexprHead<Len = caps::KeyLen> {
    // The head's first fields are the facts' ([`KeyexprFacts`]), in their order, so a holder reads
    // them at the count's address whatever `Len` is (the offsets are asserted below). They are
    // fields of the head and not one field of its own: a struct of them is padded to its alignment,
    // which would push the length past the word it shares with them when no links are kept.
    count: KeyexprCount,
    id: ExprId,
    links: RowLinks,
    /// The length of the declared key, in bytes, in the integer of the table's policy
    /// ([`Storage::KeyLen`]).
    key_len: Len,
    /// The address of the tables the row lies in.
    table: usize,
}

/// The facts of a declaration a holder reads at its row's address with no lock of the session: its
/// count of holders, first, which the holder takes and gives back its hold at, then the id the wire
/// names it by and the links it was told to. None of them changes while the row holds the
/// declaration, so a holder keeps the address alone and reads the rest here.
///
/// It is never made apart: it is read over the first fields of a row's head ([`KeyexprHead`]).
#[derive(Debug)]
#[repr(C)]
pub struct KeyexprFacts {
    /// The count of the declaration's holders, the one part a holder that is not the table touches.
    count: KeyexprCount,
    /// The id the wire names the declaration by.
    id: ExprId,
    /// The links the declaration is told to (`link-sets`): every link for one declared on none.
    /// A declaration on a set is a declaration of its own, apart from one of the same key on
    /// another set or on none ([`SessionTables::declare_keyexpr_on`]).
    links: RowLinks,
}

impl KeyexprFacts {
    /// The count of the declaration's holders.
    pub fn count(&self) -> &KeyexprCount {
        &self.count
    }

    /// The id the wire names the declaration by.
    pub fn id(&self) -> ExprId {
        self.id
    }

    /// The links the declaration was told to: every link for one declared on none.
    pub fn links(&self) -> RowLinks {
        self.links
    }
}

// Every field of the facts lies at the same offset in the head as in the facts, for each integer a
// policy keeps a key's length in, which is what makes the facts' read over the head sound.
const _: () = {
    use core::mem::offset_of;
    macro_rules! leads {
        ($len:ty) => {
            assert!(offset_of!(KeyexprHead<$len>, count) == offset_of!(KeyexprFacts, count));
            assert!(offset_of!(KeyexprHead<$len>, id) == offset_of!(KeyexprFacts, id));
            assert!(offset_of!(KeyexprHead<$len>, links) == offset_of!(KeyexprFacts, links));
        };
    }
    leads!(u16);
    leads!(u32);
};

impl<Len: crate::bounded::KeyLength> KeyexprHead<Len> {
    /// The head of a declaration of `id` on a key of `key_len` bytes told to `links` in the tables
    /// at `table`. It is held by none until the table takes its first hold at the generation of the
    /// row it was put in ([`KeyexprCount::first_hold`]): a hold kept of the row's last declaration
    /// takes and gives back nothing in between.
    fn new(id: ExprId, key_len: Len, links: RowLinks, table: usize) -> Self {
        Self {
            count: KeyexprCount(AtomicU32::new(0)),
            id,
            links,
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

    /// What a holder reads at the row's address ([`KeyexprFacts`]).
    pub fn facts(&self) -> &KeyexprFacts {
        // SAFETY: the count is this head's, its first field.
        unsafe { self.count.facts() }
    }

    /// The links the declaration is told to: every link for one declared on none.
    fn links(&self) -> RowLinks {
        self.links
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
    /// The facts this count heads ([`KeyexprFacts`]), read at its address.
    ///
    /// # Safety
    /// `self` is a count of a row's head, which every count is: a count is made only as the first
    /// field of a `#[repr(C)]` head ([`KeyexprHead`]), whose first fields are the facts'.
    pub unsafe fn facts(&self) -> &KeyexprFacts {
        // The facts' bytes past their last field may be the head's key length, which no one
        // writes while the row stands, so the shared read over them aliases no write.
        // SAFETY: the caller's: the count leads its head, whose first fields lie where the facts'
        // do (asserted beside `KeyexprHead::new`).
        unsafe { &*core::ptr::from_ref(self).cast::<KeyexprFacts>() }
    }

    /// How many bytes of a key the declaration covers ([`KeyexprHead::key_len`]), read at this
    /// count's address over the head it leads.
    ///
    /// # Safety
    /// As [`Self::facts`], and the head keeps its key's length as `Len` (its table's
    /// [`Storage::KeyLen`]).
    pub unsafe fn covers<Len: crate::bounded::KeyLength>(&self) -> usize {
        // The key's length is written with the head and never again while the row stands.
        // SAFETY: the caller's: the count leads a head of `Len`, at offset zero, as the facts do.
        unsafe { (*core::ptr::from_ref(self).cast::<KeyexprHead<Len>>()).key_len() }
    }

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

    /// One more hold of the declaration in `row`, for a holder that already holds one, where it
    /// holds no lock of the session: refused, taking none, when the count holds as many as such a
    /// holder may take, and when the row holds no declaration at `row`'s generation (its last
    /// holder let go of it, or a retraction took it, whatever took the row's place since). The
    /// count's last hold is left to the tables ([`Self::hold`]).
    pub fn retain(&self, row: KeyexprHandle) -> Result<(), RowHoldRefused> {
        self.take_one(row, KeyexprHolds::MAX - 1)
    }

    /// [`Self::retain`] by the tables, under the session's lock, up to the count's last hold: a
    /// row judged to have room for its hold ([`Self::has_room`]) takes it here once its
    /// declaration is past refusal, and no holder without the lock took that last hold meanwhile.
    fn hold(&self, row: KeyexprHandle) -> Result<(), RowHoldRefused> {
        self.take_one(row, KeyexprHolds::MAX)
    }

    /// Whether the tables may take one more hold of the declaration in `row` ([`Self::hold`]):
    /// `false` only where the count holds as many as it can. A row at another generation, which a
    /// hold would find released, takes none and so is refused nothing.
    fn has_room(&self, row: KeyexprHandle) -> bool {
        self.holdable(row) != Err(RowHoldRefused::Full)
    }

    /// What [`Self::hold`] of the declaration in `row` would answer now, taking nothing.
    fn holdable(&self, row: KeyexprHandle) -> Result<(), RowHoldRefused> {
        let now = self.0.load(core::sync::atomic::Ordering::Relaxed);
        if Self::generation_in(now) != Self::generation_of(row) || Self::holds_of(now) == 0 {
            Err(RowHoldRefused::Released)
        } else if Self::holds_of(now) == KeyexprHolds::MAX {
            Err(RowHoldRefused::Full)
        } else {
            Ok(())
        }
    }

    /// One more hold of the declaration in `row`, refused at `bound` holders.
    fn take_one(&self, row: KeyexprHandle, bound: KeyexprHolds) -> Result<(), RowHoldRefused> {
        let generation = Self::generation_of(row);
        let mut now = self.0.load(core::sync::atomic::Ordering::Relaxed);
        loop {
            let holds = Self::holds_of(now);
            if Self::generation_in(now) != generation || holds == 0 {
                return Err(RowHoldRefused::Released);
            }
            if holds >= bound {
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
    /// ([`SessionTables::let_go_of_keyexpr`]), which removes the row: a count that reached none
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

/// How many words of an entity's row the ABI that declared it keeps ([`KeyLoan`]): the four of
/// the loan of the entity's key it hands out a pointer to and the one that names the row of the
/// declaration the key is lent with, so a loan is read where it lies, as any key of that ABI is,
/// with no lookup of the row. The key's text and the declaration stay the row's own
/// ([`EntityKey`]'s): the words name them and hold neither. A key the program owns may take more
/// words than these; what lies past them is no part of a key.
pub const KEY_LOAN_WORDS: usize = 5;

/// The loan of an entity's key, kept in the entity's row and read by the ABI that declared it where
/// it lies while the row stands: the key a door hands out a pointer to, laid out as [`LentKey`]
/// says. The core writes it as the row is put ([`Self::lend`]), from the key the row keeps and
/// the declaration the row holds, so the ABI keeps no copy of either; the ABI writes its one word
/// of its own, the owner (the fourth word), which the core never reads. It stands at one
/// address while the row does, since a row of the slot map never moves.
#[repr(transparent)]
pub struct KeyLoan(core::cell::UnsafeCell<[usize; KEY_LOAN_WORDS]>);

/// The words of a key loan ([`KeyLoan`]), in the order a C ABI's key keeps them: the key's text,
/// the address of the count of the declaration it is lent with (`0` for none, its low bits left
/// clear for the ABI's marks; how many bytes of the key the declaration covers is read at that
/// count, [`KeyexprCount::covers`]), the owner, and the declaration's row.
#[repr(C)]
struct LentKey {
    text: *const u8,
    len: usize,
    count: usize,
    owner: usize,
    held: Option<KeyexprHandle>,
}

const _: () = assert!(
    core::mem::size_of::<LentKey>() == core::mem::size_of::<[usize; KEY_LOAN_WORDS]>()
        && core::mem::align_of::<LentKey>() <= core::mem::align_of::<[usize; KEY_LOAN_WORDS]>()
);

// Each entity's row keeps its loan in five words, of the alignment of a word: one word fewer than
// a key the program owns, 8 bytes a row on a 64-bit target and 4 on a 32-bit one.
const _: () = assert!(
    core::mem::size_of::<KeyLoan>() == 5 * core::mem::size_of::<usize>()
        && core::mem::align_of::<KeyLoan>() == core::mem::align_of::<usize>()
);

/// What a hold on a key expression declaration asks of its session ([`KeyHold`]): the session's
/// own count of the declaration's holders. A hold names its session by these two operations alone,
/// so a build whose doors reach the engine as its own type makes no table of every operation of
/// the session for it.
///
/// A hold names the declaration by its row, generation and all, not by its id: a declaration
/// retracted whatever held it leaves its id to a later one once the ids wrap, and a hold of the
/// first is then no hold of the second.
pub trait KeyHolds: Send + Sync {
    /// Let go of one hold on the declaration in row `row`; the last one retracts it. A row that
    /// went, whatever row took its slot since, is let go of by nothing.
    fn release_keyexpr(&self, row: KeyexprHandle);

    /// The declaration in row `row` when it declares the first bytes of `key`: its id and how many
    /// bytes of `key` it covers, read in the session's tables ([`SessionTables::declared_prefix`]).
    /// `None` for a row that went, one that declares another key, or a closed session: the key is
    /// then named whole. The one reading of a lent key's declaration, which names its row and no
    /// session, so a row another session's holder named is judged by what this session declares.
    fn declared_prefix(&self, row: KeyexprHandle, key: &str) -> Option<(ExprId, usize)>;
}

/// One hold on a keyexpr declaration of a session, counted by the count of holders at the head of
/// the declaration's row ([`KeyexprCount`]), the declaration's one count, whose last hold goes back
/// to the session ([`KeyHolds::release_keyexpr`]).
///
/// It is the row of the session's tables the hold was taken in, by which it is given back, and
/// the address of that row's count, where the declaration's id is read: a declaration retracted
/// whatever held it leaves its id to a later one once the ids wrap, and the row, whose generation
/// moved on, names no declaration but its own. Every ABI's object that holds a declaration keeps
/// these two words and nothing else of it.
///
/// It names no session and lets nothing go when it is dropped, so the object that keeps it names
/// its session beside it and gives it back to that session ([`Self::release`]); it is neither
/// copied nor cloned, so each hold is given back once, and one dropped unused is warned of where
/// it is made. What a session records holds its declarations in the same count itself, and takes
/// no hold.
///
/// Every engine keeps its rows in place, so a hold names the address of its row's count
/// ([`Self::taken`]): a copy takes its hold, and a holder that is not the last gives its own
/// back, at the row itself, with no lock of the session.
#[must_use = "a hold is given back to its session (`KeyHold::release`), or its declaration stays"]
#[derive(Debug, PartialEq, Eq)]
pub struct KeyHold {
    /// The row the hold was taken in; `None` for a hold that holds nothing.
    row: Option<KeyexprHandle>,
    /// The address of the row's count of holders ([`KeyexprCount`]), `0` where the engine named
    /// none or the hold holds nothing.
    head: usize,
}

impl KeyHold {
    /// The hold of no declaration: a key named whole, or a copy whose session is gone.
    pub const NONE: Self = Self { row: None, head: 0 };

    /// The hold an engine took in `row` of its tables, kept by this from here on, named by
    /// `head`, the count of the row's head, where a copy takes its hold and a holder that is not
    /// the last gives its own back.
    ///
    /// # Safety
    /// `head` is the count of the head of `row` ([`KeyexprHead::count`]), and stays at its
    /// address while the row stands and the session's tables do: the engine's table keeps its rows
    /// in place (a region, what it was lent, or the growable policy's chunks,
    /// [`Chunked`](crate::slot_map::Chunked)).
    pub unsafe fn taken(row: KeyexprHandle, head: &KeyexprCount) -> Self {
        Self {
            row: Some(row),
            head: core::ptr::from_ref(head) as usize,
        }
    }

    /// The address of the row's count ([`Self::taken`]), `0` for none: what a lent key names
    /// its declaration by.
    pub fn row_address(&self) -> usize {
        self.head
    }

    /// The row's count, reached with no lock of the session ([`Self::taken`]); `None` for a hold
    /// that names none, which holds nothing.
    ///
    /// # Safety
    /// The session this hold was taken of stands (the caller holds it), so its tables, and the
    /// row this hold counts, are where they were.
    pub unsafe fn head<'a>(&self) -> Option<&'a KeyexprCount> {
        if self.head == 0 {
            return None;
        }
        // SAFETY: a non-zero address is the head `taken` was given, which stays where it is
        // while the row stands, and the row stands while this hold counts it in tables the caller
        // keeps standing.
        Some(unsafe { &*(self.head as *const KeyexprCount) })
    }

    /// The id of the declaration held, read at its row's count ([`KeyexprFacts`]), where the row
    /// keeps it: `0` for a hold that names no count, which holds nothing.
    ///
    /// # Safety
    /// As [`Self::head`]: the session this hold was taken of stands.
    pub unsafe fn mapping_id(&self) -> ExprId {
        // SAFETY: the caller's; every count lies first in its row's facts.
        unsafe { self.head() }.map_or(0, |count| unsafe { count.facts() }.id())
    }

    /// The hold as an object of an ABI keeps it in words of its own: the row it was taken in and
    /// the address of the row's count ([`Self::row_address`]), still a hold, which nothing gives
    /// back while it is apart; [`Self::from_parts`] makes it a hold again.
    pub fn into_parts(self) -> (Option<KeyexprHandle>, usize) {
        let Self { row, head } = self;
        (row, head)
    }

    /// The hold [`Self::into_parts`] kept apart, a hold again.
    ///
    /// # Safety
    /// `row` and `head` are what `into_parts` gave for a hold that has not been made one again
    /// since, of a session that stands for the call, so a count it names lies where it was.
    pub unsafe fn from_parts(row: Option<KeyexprHandle>, head: usize) -> Self {
        Self { row, head }
    }

    /// The row the hold was taken in, `None` when it holds nothing.
    pub fn row(&self) -> Option<KeyexprHandle> {
        self.row
    }

    /// Give the hold back to `session`, the session it was taken of; the last one retracts the
    /// declaration. A hold that names where its row lies and is not the last is given back there,
    /// with no lock of the session; the last goes back to the session, whose table removes the row.
    pub fn release<H: KeyHolds + ?Sized>(self, session: &H) {
        let Some(row) = self.row else {
            return;
        };
        // SAFETY: `session` is the session this hold was taken of, standing for the call.
        if unsafe { self.head() }.is_some_and(|head| head.release_shared(row)) {
            return;
        }
        session.release_keyexpr(row);
    }

    /// Let go of a hold whose session is gone: the count it was one of went with the session, so
    /// there is nothing to give it back to.
    pub fn outlived_its_session(self) {
        let Self { row: _, head: _ } = self;
    }

    /// Let go of a hold the session's record of an entity took over: the key the entity was
    /// declared with handed it and the declaration answered `Ok`, so the record gives it back with
    /// its row, and this holder gives it back to no one.
    pub fn handed_over(self) {
        let Self { row: _, head: _ } = self;
    }
}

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

    /// Write the loan of `text`, lent with `held` (the declaration's row and the count of its
    /// holders where the row keeps it), the text alone for none: every word but the owner's, which
    /// stays as it was.
    ///
    /// # Safety
    /// No loan of the words was handed out yet and nothing else reaches them meanwhile; `text`
    /// stays where it is, and `held`'s row stands, for as long as the words are read.
    pub unsafe fn lend(&self, text: &str, held: Option<(KeyexprHandle, &KeyexprCount)>) {
        let at = self.0.get().cast::<LentKey>();
        // SAFETY: the caller's: the words are this call's alone, laid out as a `LentKey` is
        // (asserted beside it); each field is written where it lies, the owner left alone.
        unsafe {
            (*at).text = text.as_ptr();
            (*at).len = text.len();
            (*at).count = held.map_or(0, |(_, count)| core::ptr::from_ref(count) as usize);
            (*at).held = held.map(|(handle, _)| handle);
        }
    }

    /// The key the loan at `words` lends: its text where the row keeps it.
    ///
    /// # Safety
    /// `words` are a loan's ([`Self::words`]) written by [`Self::lend`], whose row stands for
    /// `'a`.
    pub unsafe fn lent_text<'a>(words: core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>) -> &'a str {
        // SAFETY: the caller's: the words are a written loan, whose text is the `str` it was
        // written of, standing with its row.
        unsafe {
            let at = words.cast::<LentKey>().as_ptr();
            core::str::from_utf8_unchecked(core::slice::from_raw_parts((*at).text, (*at).len))
        }
    }
}

impl core::fmt::Debug for KeyLoan {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // The words are read by the ABI where they lie, its owner word written through their
        // pointer: nothing of them is read here.
        f.write_str("KeyLoan")
    }
}

/// The columns a feature of this build adds to a write filter's row, or to a part of it, a bit
/// each: a reading of the row's bytes taken in one form of the build is held against a build of
/// that form alone.
pub const WRITE_FILTER_ROW_FEATURES: u16 = cfg!(any(
    feature = "carries-local-subscriber",
    feature = "carries-local-queryable"
)) as u16
    | (cfg!(feature = "filter-room") as u16) << 1
    | (cfg!(feature = "filter-listeners") as u16) << 2
    | (cfg!(feature = "publish-statements") as u16) << 3
    | (cfg!(feature = "alloc") as u16) << 4
    | (cfg!(feature = "codec-push") as u16) << 5
    | (cfg!(feature = "key-matching-listener") as u16) << 6
    | (cfg!(feature = "declaration-aggregation") as u16) << 7
    | (cfg!(feature = "link-sets") as u16) << 8
    | (cfg!(feature = "storage-profile") as u16) << 9;

/// How many words a write filter's row keeps of its entity's facts for the ABI that declared it
/// ([`FilterFacts`]).
pub const FILTER_FACTS_WORDS: usize = 1;

/// The facts of a write filter's entity its declaring ABI keeps in the filter's row, as plain
/// words, read where they lie while the row stands, so the ABI keeps no record of the entity of
/// its own: the entity's id, written as the row is put by the entity's one declaration
/// ([`SessionTables::declare`]), zero for a filter declared apart from an entity; and beside them
/// the one word of what every write of the entity is sent with ([`Self::word`]). They hold nothing
/// to let go of.
///
/// The word's layout is the core's below bit [`Self::KIND_AT`]: the entity's QoS and destination
/// ([`QosLevels`], which the row reads its plain way off), whether it was declared with an
/// encoding ([`Self::HAS_ENCODING`]) and that encoding's packed id. The bits from
/// [`Self::KIND_AT`] up are of its entity's kind: a querier's are the core's, the shape every get
/// of it asks (`FilterFacts::query_word`), and a publisher's are its declaring ABI's.
// `C`, the words first: the address of the words is the address of the facts.
#[repr(C)]
pub struct FilterFacts {
    /// Atomic so the facts are shared between the threads that write through the entity with no
    /// promise of their own; each is laid out as the `u32` the ABI reads it as.
    words: [AtomicU32; FILTER_FACTS_WORDS],
    /// Stored whole and read with no lock of the session: a write reads it before it takes any,
    /// as the row is where the entity's facts have their one home.
    word: AtomicU32,
    /// The timeout every get of a querier is asked with, written as it is declared; zero for every
    /// other entity. Its four bytes are the ones the entity's id gave back as a 32-bit word.
    #[cfg(feature = "storage-profile")]
    timeout_ms: AtomicU32,
}

// The ABI reads the words through `FilterFacts::words` as plain words.
const _: () = assert!(
    core::mem::size_of::<[AtomicU32; FILTER_FACTS_WORDS]>()
        == core::mem::size_of::<[u32; FILTER_FACTS_WORDS]>()
        && core::mem::align_of::<AtomicU32>() == core::mem::align_of::<u32>()
);

impl FilterFacts {
    /// The word's bit that says the entity was declared with an encoding, whose packed id lies at
    /// [`Self::ENCODING_AT`].
    pub const HAS_ENCODING: u32 = 1 << QosLevels::BITS;

    /// Where the word keeps the packed id of the encoding the entity was declared with.
    pub const ENCODING_AT: u32 = QosLevels::BITS + 1;

    /// How many bits the packed id takes: an encoding's id of 16 bits and its schema's mark.
    pub const ENCODING_BITS: u32 = 17;

    /// The first of the word's bits the declaring ABI keeps of its entity's kind.
    pub const KIND_AT: u32 = Self::ENCODING_AT + Self::ENCODING_BITS;

    /// No fact written yet: every word zero.
    pub const fn zero() -> Self {
        Self::of(0, 0)
    }

    /// The word of an entity that writes with `levels`, declared with the encoding of packed id
    /// `encoding` (`None` for none), the declaring ABI's bits clear: what the ABI stores
    /// ([`Self::word`]). `None` for a packed id past the [`Self::ENCODING_BITS`] the word keeps it
    /// in, which no encoding of a 16-bit id and its schema's mark is.
    pub fn word_of(levels: QosLevels, encoding: Option<u32>) -> Option<u32> {
        let encoding = match encoding {
            Some(packed_id) if packed_id >> Self::ENCODING_BITS != 0 => return None,
            Some(packed_id) => packed_id << Self::ENCODING_AT | Self::HAS_ENCODING,
            None => 0,
        };
        Some(levels.to_bits() | encoding)
    }

    /// The facts of the entity numbered `entity`, its word `word`.
    const fn of(entity: EntityId, word: u32) -> Self {
        Self {
            words: [AtomicU32::new(entity)],
            word: AtomicU32::new(word),
            #[cfg(feature = "storage-profile")]
            timeout_ms: AtomicU32::new(0),
        }
    }

    /// The QoS and the destination every write of the entity is sent with, as its word keeps them.
    pub fn levels(&self) -> QosLevels {
        QosLevels::of_bits(self.word.load(core::sync::atomic::Ordering::Relaxed))
    }

    /// The packed id of the encoding the entity was declared with, as its word keeps it; `None`
    /// for none.
    pub fn encoding(&self) -> Option<u32> {
        Self::encoding_in(self.word.load(core::sync::atomic::Ordering::Relaxed))
    }

    /// The packed id of the encoding the facts word `word` keeps; `None` for none. What an ABI that
    /// keeps the word with bits of its own above [`Self::KIND_AT`] reads it by, as they lie past
    /// the id.
    pub const fn encoding_in(word: u32) -> Option<u32> {
        if word & Self::HAS_ENCODING != 0 {
            Some(word >> Self::ENCODING_AT & ((1 << Self::ENCODING_BITS) - 1))
        } else {
            None
        }
    }

    /// The encoding the facts word `word` keeps, with the schema `schema` reads, asked only for a
    /// packed id that says it has one; `None` for none.
    #[cfg(feature = "storage-profile")]
    pub fn encoding_ref_in<'s>(
        word: u32,
        schema: &dyn Fn() -> Option<&'s [u8]>,
    ) -> Option<crate::sample::EncodingRef<'s>> {
        let packed_id = Self::encoding_in(word)?;
        // The packed id's low bit says the encoding has a schema
        // (`crate::sample::EncodingHint::packed_id`).
        let schema = if packed_id & 1 == 1 { schema() } else { None };
        Some(crate::sample::EncodingRef { packed_id, schema })
    }

    /// The options a write of kind `kind` of the entity is sent the general way with, as the word
    /// keeps them ([`Self::lay_word`]). What an engine sends a write that brings nothing of its own
    /// by where it is not plain on the node, and what a door's own options start from.
    // Out of line: every door and every engine that sends a write of the facts reads them by it.
    #[cfg(feature = "alloc")]
    #[inline(never)]
    pub fn options<'s>(
        &self,
        kind: crate::sample::SampleKind,
        schema: &dyn Fn() -> Option<&'s [u8]>,
    ) -> crate::publish_options::PublishOptions<'s> {
        let mut opts = crate::publish_options::PublishOptions::put().with_kind(kind);
        Self::lay_word(
            self.word.load(core::sync::atomic::Ordering::Relaxed),
            &mut opts,
            schema,
        );
        opts
    }

    /// Lay what the facts word `word` keeps on `opts`: its QoS and destination over theirs
    /// ([`QosLevels::apply`]) and, on a put that carries no encoding, the encoding it was declared
    /// with and that encoding's schema ([`Self::encoding_ref_in`]). A delete carries none, as
    /// zenoh-pico's `z_publisher_delete` hands its write none
    /// (`vendor/zenoh-pico/src/api/api.c` @ `&pub->_key, NULL, NULL, Z_SAMPLE_KIND_DELETE`). A build that
    /// carries no encoding in a publish (`pubsub-encoding`) lays none.
    // Out of line: the one body every ABI and every engine reads an entity's facts into options
    // by, whatever reads its schema.
    #[cfg(feature = "alloc")]
    #[inline(never)]
    pub fn lay_word<'s>(
        word: u32,
        opts: &mut crate::publish_options::PublishOptions<'s>,
        schema: &dyn Fn() -> Option<&'s [u8]>,
    ) {
        QosLevels::of_bits(word).apply(opts);
        #[cfg(feature = "pubsub-encoding")]
        if opts.kind == crate::sample::SampleKind::Put && opts.encoding.is_none() {
            if let Some(encoding) = Self::encoding_ref_in(word, schema) {
                opts.set_encoding_ref(encoding);
            }
        }
        #[cfg(not(feature = "pubsub-encoding"))]
        let _ = schema;
    }

    /// Where a querier's word keeps the target its gets name: none, all or all complete.
    #[cfg(feature = "storage-profile")]
    const TARGET_AT: u32 = Self::KIND_AT;

    /// Where a querier's word keeps the consolidation its gets name: none named, none, monotonic
    /// or latest.
    #[cfg(feature = "storage-profile")]
    const CONSOLIDATION_AT: u32 = Self::KIND_AT + 2;

    /// The querier's bit that says its gets accept replies on any key.
    #[cfg(feature = "storage-profile")]
    const ANYKE: u32 = 1 << (Self::KIND_AT + 4);

    /// The word that keeps what every get of a querier asks, as `query` states it: its QoS and
    /// destination, its target, the consolidation it names, whether it accepts replies on any key,
    /// and the packed id of the encoding it was declared with (`encoding`). `None` for an
    /// encoding whose packed id the word cannot hold. Its timeout is kept beside the word
    /// ([`Self::keep_query`]).
    #[cfg(feature = "storage-profile")]
    pub fn query_word(
        query: &crate::query_parts::QueryAsk<'_>,
        encoding: Option<u32>,
    ) -> Option<u32> {
        use crate::query_mode::{ConsolidationMode, QueryTarget};
        let encoding = match encoding {
            None => 0,
            Some(id) if id < 1 << Self::ENCODING_BITS => {
                Self::HAS_ENCODING | id << Self::ENCODING_AT
            }
            Some(_) => return None,
        };
        let qos = query.parts.qos;
        let levels = QosLevels {
            congestion_control: qos.congestion(),
            priority: qos.priority(),
            is_express: qos.is_express(),
            reliability: crate::reliability::Reliability::Reliable,
            destination: query.allowed_destination,
        };
        let target: u32 = match query.parts.target {
            None => 0,
            Some(QueryTarget::All) => 1,
            Some(QueryTarget::AllComplete) => 2,
        };
        let consolidation: u32 = match query.parts.consolidation {
            None => 0,
            Some(ConsolidationMode::None) => 1,
            Some(ConsolidationMode::Monotonic) => 2,
            Some(ConsolidationMode::Latest) => 3,
        };
        Some(
            levels.to_bits()
                | encoding
                | target << Self::TARGET_AT
                | consolidation << Self::CONSOLIDATION_AT
                | if query.parts.anyke { Self::ANYKE } else { 0 },
        )
    }

    /// Keep what every get of a querier asks: `word` ([`Self::query_word`]) and its timeout,
    /// `timeout_ms`. Written once as the querier is declared, before its handle is answered.
    #[cfg(feature = "storage-profile")]
    pub fn keep_query(&self, word: u32, timeout_ms: u32) {
        self.word.store(word, core::sync::atomic::Ordering::Relaxed);
        self.timeout_ms
            .store(timeout_ms, core::sync::atomic::Ordering::Relaxed);
    }

    /// Write into `query` what every get of the querier these facts are of asks, as
    /// [`Self::keep_query`] kept it: its QoS, destination, target, the consolidation it names,
    /// whether it accepts replies on any key and its timeout. The encoding is read apart
    /// ([`Self::encoding`]), as its schema lies in the row.
    #[cfg(feature = "storage-profile")]
    pub fn query_into(&self, query: &mut crate::query_parts::QueryAsk<'_>) {
        use crate::query_mode::{ConsolidationMode, QueryTarget};
        let word = self.word.load(core::sync::atomic::Ordering::Relaxed);
        let levels = QosLevels::of_bits(word);
        query.parts.qos = crate::sample::QosLevel::from_parts(
            levels.priority,
            levels.congestion_control,
            levels.is_express,
        );
        query.allowed_destination = levels.destination;
        query.parts.target = match word >> Self::TARGET_AT & 0b11 {
            1 => Some(QueryTarget::All),
            2 => Some(QueryTarget::AllComplete),
            _ => None,
        };
        query.parts.consolidation = match word >> Self::CONSOLIDATION_AT & 0b11 {
            1 => Some(ConsolidationMode::None),
            2 => Some(ConsolidationMode::Monotonic),
            3 => Some(ConsolidationMode::Latest),
            _ => None,
        };
        query.parts.anyke = word & Self::ANYKE != 0;
        query.parts.timeout_ms = self.timeout_ms.load(core::sync::atomic::Ordering::Relaxed);
    }

    /// Keep `levels` in the word, its other bits as they are.
    #[cfg(feature = "alloc")]
    fn keep_levels(&self, levels: QosLevels) {
        let bits = levels.to_bits();
        // The closure always answers a word, so the update cannot fail.
        let _ = self.word.try_update(
            core::sync::atomic::Ordering::Relaxed,
            core::sync::atomic::Ordering::Relaxed,
            |word| Some(word & !QosLevels::MASK | bits),
        );
    }

    /// The words, where they lie.
    pub fn words(&self) -> core::ptr::NonNull<[u32; FILTER_FACTS_WORDS]> {
        // Each atomic word is laid out as a `u32` and mutable through a shared borrow.
        core::ptr::NonNull::from(&self.words).cast()
    }

    /// The ABI's word of what every write of the entity is sent with, zero until the ABI stores
    /// it.
    pub fn word(&self) -> &AtomicU32 {
        &self.word
    }

    /// The id of the entity the facts are of, written as the entity is declared and never after;
    /// zero for a filter declared apart from an entity.
    pub fn entity(&self) -> EntityId {
        self.words[0].load(core::sync::atomic::Ordering::Relaxed)
    }

    /// The facts of the write filter's row whose loan ([`KeyLoan`]) lies at `loan`, which lie
    /// beside it in the row's words: what the ABI that holds the loan of a publisher's or a
    /// querier's key reads the entity's facts by, with no lookup of the row.
    ///
    /// # Safety
    /// `loan` is the address [`WriteFilterRow::key_loan`] answered of a row that stands for
    /// `'a`.
    pub unsafe fn beside_loan<'a>(loan: core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>) -> &'a Self {
        // SAFETY: the caller's: the loan is the first field of a standing row's `FilterWords`,
        // laid out as `C`.
        unsafe { &(*loan.cast::<FilterWords>().as_ptr()).facts }
    }
}

/// The words a write filter's row keeps for the ABI that declared its entity, the loan of the
/// entity's key first and its facts beside it: the address the ABI keeps of the loan reaches the
/// facts ([`FilterFacts::beside_loan`]), so the ABI keeps one address of the row and no copy of
/// what the row holds.
#[repr(C)]
#[derive(Debug)]
struct FilterWords {
    loan: KeyLoan,
    facts: FilterFacts,
}

impl core::fmt::Debug for FilterFacts {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // The words are the ABI's, written through their pointer: nothing of them is read here.
        f.write_str("FilterFacts")
    }
}

/// The bytes a write filter's row keeps for the ABI that declared its entity, beside the facts
/// every row keeps, where that ABI asked for some ([`SessionTables::keep_filter_room`]): what the
/// entity is changed to send with, which the program states as it runs. They lie where the session
/// keeps its keys, at one address from the ask until the row goes, zero at the ask, and the core
/// neither reads nor writes them.
#[cfg(feature = "filter-room")]
struct FilterRoom<Bytes> {
    /// The bytes' one holding.
    held: core::cell::UnsafeCell<Option<Bytes>>,
    /// Where they lie, once they were asked for.
    at: Cell<Option<core::ptr::NonNull<[u8]>>>,
}

#[cfg(feature = "filter-room")]
impl<Bytes: ByteBacking> FilterRoom<Bytes> {
    /// No bytes asked for yet.
    const fn none() -> Self {
        Self {
            held: core::cell::UnsafeCell::new(None),
            at: Cell::new(None),
        }
    }

    /// Hold `bytes` for as long as the row stands; those held already stay, and `bytes` goes.
    fn keep(&self, bytes: Bytes) -> core::ptr::NonNull<[u8]> {
        if let Some(at) = self.at.get() {
            return at;
        }
        // SAFETY: the cell is reached here alone, once (`at` is stated below), and no reference to
        // what it holds outlives this call: the ABI reads and writes the bytes by their address.
        let at = unsafe { &mut *self.held.get() }.insert(bytes).room();
        self.at.set(Some(at));
        at
    }
}

// SAFETY: the address is of the bytes the cell holds, which go wherever the row does.
#[cfg(feature = "filter-room")]
unsafe impl<Bytes: Send> Send for FilterRoom<Bytes> {}

#[cfg(feature = "filter-room")]
impl<Bytes> core::fmt::Debug for FilterRoom<Bytes> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // The bytes are the ABI's, written through their address: nothing of them is read here.
        f.write_str("FilterRoom")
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
    /// The origins of what it hears, or of the queries it answers.
    origin: RowFact<Locality>,
    /// A queryable's: whether it answers for its whole key.
    complete: RowFact<bool>,
    /// A liveliness subscriber's: whether it asked for the tokens alive when it was declared. A
    /// queryable's: whether it answers for a history cache, which the rows kept for caches count.
    history: bool,
    /// What the ABI that declared the entity keeps of it ([`KeyLoan`]).
    loan: KeyLoan,
    /// The links its entity hears, answers and is told through ([`RowLinks::admits`]): every link
    /// unless the entity was declared on a set (`link-sets`).
    links: RowLinks,
    /// Whether its entity is told to no peer: a subscriber's under an aggregate, which the
    /// aggregate's row is told for ([`EntityAsk::untold`]).
    #[cfg(feature = "declaration-aggregation")]
    untold: RowFact<bool>,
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
        self.origin.get()
    }

    /// Whether it answers for its whole key: a queryable's that said so, no other kind's.
    pub fn complete(&self) -> bool {
        self.complete.get()
    }

    /// Whether its entity is told to no peer: a subscriber's under an aggregate
    /// ([`EntityAsk::untold`]).
    #[cfg(feature = "declaration-aggregation")]
    pub fn untold(&self) -> bool {
        self.untold.get()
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

impl<Key, S, L, T, Q, M, Lt> SubscriberRow<Key, Latched<Listener<S, L, T, Q, M>, Lt>> {
    /// The row read as a liveliness subscriber's; `None` for a subscriber's.
    pub fn liveliness(&self) -> Option<LivelinessSubscriberRow<'_, Key, L>> {
        let callback = self.callback.tokens()?;
        Some(LivelinessSubscriberRow {
            id: self.id,
            key: &self.key,
            history: self.history,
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
/// the filter goes, whether or not the peers were asked an Interest by it, and with it the name
/// its Interest names its key by wherever the groups are asked by that name.
#[derive(Clone, Copy, Debug)]
enum FilterName {
    /// The Interest it asks the peers, numbered by the id it spent.
    Asks(HeldInterest),
    /// No Interest of the peers, and the name and id the session's groups are asked by.
    Names(HeldInterest),
    /// No Interest, and the id it spent all the same.
    Spent(EntityId),
    /// No Interest and no id.
    Quiet,
}

impl FilterName {
    /// The id the filter spent, `None` for one that spent none.
    fn spent(self) -> Option<EntityId> {
        match self {
            Self::Asks(held) | Self::Names(held) => Some(held.id),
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
    /// What follows the declaration's key, the whole key when `mapping_id` is `0`: text, never
    /// empty, since an empty rest is no rest and the wire writes no suffix for it.
    pub suffix: Option<crate::wire_key::KeyText<'a>>,
    /// Ask the peer to answer aggregated.
    pub aggregate: bool,
}

impl<'a> InterestName<'a> {
    /// `key` whole, by no declaration, not aggregated: how a matching listener asks.
    pub fn whole(key: &'a str) -> Self {
        Self {
            mapping_id: 0,
            suffix: crate::wire_key::KeyText::new(key),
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
    let rest = rest.as_str();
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

/// Whether a write filter's row keeps whether the peers' declarations count
/// ([`EntityAsk::WriteFilter`]'s `count_peers`): in a build that delivers to the session's own
/// entities, the one where an entity is declared for its own session alone, as zenoh-pico has a
/// destination to state only with its local switches
/// (`vendor/zenoh-pico/src/api/api.c` @ `allowed_destination = opt.allowed_destination;`). In
/// any other every filter counts the peers, and its row keeps no column for it.
pub const WRITE_FILTERS_KEEP_PEERS: bool = cfg!(any(
    feature = "carries-local-subscriber",
    feature = "carries-local-queryable"
));

/// Whether a write filter counts the session's own entities: what its declaration asked, kept
/// only where the build carries the session's own delivery to the entities of the filter's plane
/// (`carries-local-subscriber`, `carries-local-queryable`). Elsewhere nothing the session sends
/// reaches its own entities, so the flag holds no byte and reads false, and a filter's answer
/// compiles no walk over them.
#[derive(Debug, Clone, Copy)]
struct CountsOwn {
    #[cfg(any(
        feature = "carries-local-subscriber",
        feature = "carries-local-queryable"
    ))]
    asked: bool,
}

impl CountsOwn {
    /// What a filter of `plane` whose declaration `asked` for the session's own entities keeps.
    fn new(plane: Plane, asked: bool) -> Self {
        #[cfg(any(
            feature = "carries-local-subscriber",
            feature = "carries-local-queryable"
        ))]
        {
            let carried = match plane {
                Plane::Subscribers => cfg!(feature = "carries-local-subscriber"),
                Plane::Queryables { .. } => cfg!(feature = "carries-local-queryable"),
            };
            Self {
                asked: asked && carried,
            }
        }
        #[cfg(not(any(
            feature = "carries-local-subscriber",
            feature = "carries-local-queryable"
        )))]
        {
            let _ = (plane, asked);
            Self {}
        }
    }

    /// Whether the session's own entities count.
    fn get(self) -> bool {
        #[cfg(any(
            feature = "carries-local-subscriber",
            feature = "carries-local-queryable"
        ))]
        {
            self.asked
        }
        #[cfg(not(any(
            feature = "carries-local-subscriber",
            feature = "carries-local-queryable"
        )))]
        {
            false
        }
    }
}

/// What the session reads of itself to judge its write filters ([`SessionTables::judge_filter`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FilterJudging {
    /// Whether the peers' declarations judge a write at all: not where a router speaks for the
    /// session, nor where its `write-filter-scope` is `off`.
    pub judged: bool,
    /// Whether a filter of the session was left unasked, so one addressed to no node holds no
    /// write back.
    pub unasked: bool,
    /// Whether the session delivers to its own subscribers and to its own queryables.
    pub own_subscribers: bool,
    pub own_queryables: bool,
}

/// Whether a write filter lets a write through, by the reach its row keeps and by each half of a
/// reach ([`SessionTables::write_filter_row_answer`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FilterAnswer {
    /// By the reach its row keeps: [`SessionTables::write_filter_row_open`].
    pub by_row: bool,
    /// By the session's own entities.
    pub own: bool,
    /// By the peers' declarations.
    pub peers: bool,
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
    count_local: Cell<CountsOwn>,
    /// Whether the peers' declarations count: not for an entity that sends to its own session
    /// alone ([`WRITE_FILTERS_KEEP_PEERS`]).
    #[cfg(any(
        feature = "carries-local-subscriber",
        feature = "carries-local-queryable"
    ))]
    count_peers: Cell<bool>,
    /// Who it is declared for: an entity, or a matching listener declared on a key, which owns it,
    /// counts apart from the publishers' and the queriers' bounds, and takes it with it.
    owner: FilterOwner,
    /// How many matching listeners are declared on it: its status is read for them alone.
    listeners: u16,
    /// The words its entity's ABI keeps the loan of the entity's key in ([`KeyLoan`]), zero until
    /// that ABI writes them, and the facts it keeps of the entity ([`FilterFacts`]) beside them:
    /// at one address while the row stands.
    words: FilterWords,
    /// The schema of the encoding its entity was declared with, kept as given where the session
    /// keeps its keys, with the row and let go of with it: bytes no one reads as text. `None`
    /// for an entity declared with none; an empty schema is kept as no bytes.
    schema: Option<<Key as KeyBacking>::Bytes>,
    /// The bytes its entity's ABI asked for beside its facts ([`FilterRoom`]).
    #[cfg(feature = "filter-room")]
    room: FilterRoom<<Key as KeyBacking>::Bytes>,
    /// How many of the session's matching listeners are its own to declare
    /// ([`SessionTables::reserve_matching_listeners`]).
    #[cfg(feature = "filter-listeners")]
    reserved_listeners: Cell<u16>,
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
    /// Whether the filter holds none of its entity's writes back
    /// ([`SessionTables::lift_write_filter`]).
    #[cfg(feature = "alloc")]
    lifted: Cell<bool>,
    /// How a write of the filter's entity that brings nothing of its own is sent the plain way,
    /// stated by that entity ([`SessionTables::keep_write_filter_plain`]); `None` sends it the
    /// general way.
    #[cfg(feature = "alloc")]
    plain: Cell<Option<PlainWay>>,
    /// Whether the plain way was found written from its head on every link ([`Self::keep_plan`]):
    /// a put is written from it with nothing asked again until its sender forgets it
    /// ([`Self::forget_plan`]).
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    planned: Cell<bool>,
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
    /// An aggregate of the session's `aggregation/publishers`: the one Interest the publishers it
    /// includes share, whose filters ask none of their own, and whose own verdict nothing reads.
    #[cfg(feature = "declaration-aggregation")]
    Aggregate,
}

impl Quota {
    /// The bound an entity of `kind`, a history cache's queryable with `cache`, counts under.
    fn of_entity(kind: ListenerKind, cache: bool) -> Self {
        match kind {
            ListenerKind::Samples => Self::Subscribers,
            ListenerKind::Tokens => Self::LivelinessSubscribers,
            ListenerKind::Token => Self::Tokens,
            ListenerKind::Queries if cache => Self::HistoryQueryables,
            ListenerKind::Queries => Self::Queryables,
            ListenerKind::Matching => Self::MatchingListeners,
            #[cfg(feature = "declaration-aggregation")]
            ListenerKind::Aggregate => Self::Aggregates,
        }
    }

    /// The bound a write filter of `plane` declared for `owner` counts under: an entity's one for
    /// each plane's kind, every key listener's one, whatever it counts, and every aggregate's one.
    fn of_filter(plane: Plane, owner: FilterOwner) -> Self {
        match (owner, plane) {
            (FilterOwner::Entity, Plane::Subscribers) => Self::Publishers,
            (FilterOwner::Entity, Plane::Queryables { .. }) => Self::Queriers,
            #[cfg(feature = "key-matching-listener")]
            (FilterOwner::KeyListener { .. }, _) => Self::KeyListeners,
            #[cfg(feature = "declaration-aggregation")]
            (FilterOwner::Aggregate, _) => Self::AggregateFilters,
        }
    }
}

/// Whether a row finds room under a bound of `bound` rows, `held` of them standing and `kept`
/// slots kept past rows that went until their retractions are told: refused as waiting on those
/// retractions where the standing rows alone leave room, as full where they do not.
fn quota_room(held: usize, kept: usize, bound: usize) -> Result<(), RegisterError> {
    if held.saturating_add(kept) < bound {
        Ok(())
    } else if held < bound {
        Err(RegisterError::RetractionsOwed)
    } else {
        Err(RegisterError::TableFull)
    }
}

/// What numbers a write filter on the wire, as its admission takes an id for it or none.
#[derive(Clone, Copy)]
enum FilterNumber<'a> {
    /// The Interest it asks the peers, named so and numbered by the id the filter takes.
    Asks(InterestName<'a>),
    /// No Interest, and an id spent all the same, as zenoh-pico's `_z_add_interest` takes one
    /// before it decides whether to send: an entity's filter, which the session's groups are
    /// asked for their members' declarations by, by the name its Interest would name its key by
    /// where it holds one, and by none under `write-filter-scope = off`.
    Spends(Option<InterestName<'a>>),
    /// No Interest and no id: nothing names the filter on the wire.
    Quiet,
}

/// How a write of a write filter's entity that brings nothing of its own is sent the plain way:
/// the head the facts it is sent from write. The facts are not kept here: the row's facts word
/// keeps the levels they are read off ([`WriteFilterRow::plain_params`]). Nor is the declaration
/// that names the entity's key: the entity names it on every write (its wire key), and the row
/// holds it (`WriteFilterRow::own`).
#[cfg(feature = "alloc")]
#[derive(Clone, Copy, Debug)]
pub struct PlainWay {
    /// The Put's bytes up to its payload's length, written once here for the declaration that
    /// names the entity's key and the QoS: `None` for a key no declaration names by an id.
    #[cfg(feature = "codec-push")]
    pub head: Option<crate::lent_push::PutHead>,
}

#[cfg(feature = "alloc")]
impl PlainWay {
    /// The way a write of an entity on `key` is sent the plain way with `levels`, named by the
    /// declaration `named`: the one making of a way, whether the entity's declaration keeps it as
    /// its row is put ([`SessionTables::declare`]) or its entity states it again
    /// ([`SessionTables::keep_write_filter_plain`]). `None` in a build that sends no plain Put
    /// ([`QosLevels::plain_params`]). Out of line: the declaration's one body would otherwise make
    /// the way inline, beside every other kind it declares.
    #[inline(never)]
    fn of(levels: QosLevels, named: KeyexprRef, key: &str) -> Option<Self> {
        let params = levels.plain_params()?;
        // A key named by no declaration is named by its id in the build's key table on a link
        // whose peer holds the same table (`SessionLinkActions::named_by_key_table`): the head is
        // written for that id here, once, so a put planned for links that all name it so reads the
        // table no more. The key whole has no head, so a link that names it whole is sent the
        // plain Put, as without the table.
        #[cfg(all(feature = "static-key-ids", feature = "codec-push"))]
        let named = match named.id {
            0 => KeyexprRef::by_id(crate::static_key_ids::BUILT.id_of(key).unwrap_or(0)),
            _ => named,
        };
        #[cfg(not(all(feature = "static-key-ids", feature = "codec-push")))]
        let _ = key;
        // A build with no Push codec writes no head, and reads nothing of the declaration.
        #[cfg(not(feature = "codec-push"))]
        let _ = (named, params);
        Some(Self {
            #[cfg(feature = "codec-push")]
            head: crate::lent_push::PutHead::new(
                named.id,
                params.qos.unwrap_or(crate::sample::QosLevel::DEFAULT),
            ),
        })
    }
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

    /// Whether it is a publisher's or a querier's, and not a matching listener's declared on a
    /// key, which upstream has no entity for.
    pub fn is_entitys(&self) -> bool {
        match self.owner {
            FilterOwner::Entity => true,
            #[cfg(feature = "key-matching-listener")]
            FilterOwner::KeyListener { .. } => false,
            #[cfg(feature = "declaration-aggregation")]
            FilterOwner::Aggregate => false,
        }
    }

    /// Whether it may hold a write of its entity back: every filter but one whose entity lifted it
    /// (`SessionTables::lift_write_filter`).
    pub fn holds_writes(&self) -> bool {
        #[cfg(feature = "alloc")]
        {
            !self.lifted.get()
        }
        #[cfg(not(feature = "alloc"))]
        {
            true
        }
    }

    /// The Interest it holds, `None` when it asks the peers nothing.
    pub fn interest(&self) -> Option<FilterInterest<'_>> {
        let FilterName::Asks(held) = self.named else {
            return None;
        };
        Some(self.asked_by(held))
    }

    /// What the session's groups are asked by for their members' declarations on what it counts:
    /// the id it spent and the name its Interest names its key by, whether the peers are asked
    /// that Interest or not. `None` for a filter that asks no group: one under
    /// `write-filter-scope = off`, which names nothing, and one a matching listener or an
    /// aggregate owns (`Self::group_ask_id`).
    pub fn group_ask(&self) -> Option<FilterInterest<'_>> {
        let (FilterName::Asks(held) | FilterName::Names(held)) = self.named else {
            return None;
        };
        self.is_entitys().then(|| self.asked_by(held))
    }

    /// The Interest `held` names, of its key and of what it counts.
    fn asked_by(&self, held: HeldInterest) -> FilterInterest<'_> {
        let key = self.key.as_str();
        FilterInterest {
            id: held.id,
            kind: self.plane.interest_kind(),
            key,
            mapping_id: held.mapping_id,
            aggregate: held.aggregate,
            suffix: held.suffix.and_then(|(at, len)| {
                let at = usize::from(at);
                key.get(at..at.checked_add(usize::from(len))?)
            }),
        }
    }

    /// Whether its Interest asked the peers for an aggregated answer.
    fn asks_aggregated(&self) -> bool {
        matches!(
            self.named,
            FilterName::Asks(HeldInterest {
                aggregate: true,
                ..
            })
        )
    }

    /// The key it filters on.
    pub fn key(&self) -> &str {
        self.key.as_str()
    }

    /// The words its entity's ABI keeps the loan of the entity's key in ([`KeyLoan`]), where
    /// they lie: zero until that ABI writes them, and at this address while the row stands.
    pub fn key_loan(&self) -> core::ptr::NonNull<[usize; KEY_LOAN_WORDS]> {
        self.words.loan.words()
    }

    /// The words its entity's ABI keeps the entity's facts in ([`FilterFacts`]), where they lie.
    pub fn facts(&self) -> core::ptr::NonNull<[u32; FILTER_FACTS_WORDS]> {
        self.words.facts.words()
    }

    /// The facts its entity's ABI keeps of the entity ([`FilterFacts`]).
    pub fn filter_facts(&self) -> &FilterFacts {
        &self.words.facts
    }

    /// The schema of the encoding its entity was declared with, its bytes as given; `None` for
    /// an entity declared with none.
    pub fn schema(&self) -> Option<&[u8]> {
        self.schema.as_ref().map(ByteBacking::as_bytes)
    }

    /// Where the bytes its entity's ABI asked for lie ([`SessionTables::keep_filter_room`]);
    /// `None` before it asked.
    #[cfg(feature = "filter-room")]
    pub fn room(&self) -> Option<core::ptr::NonNull<[u8]>> {
        self.room.at.get()
    }

    /// How many matching listeners are reserved for it
    /// ([`SessionTables::reserve_matching_listeners`]), those declared on it among them.
    #[cfg(feature = "filter-listeners")]
    pub fn reserved_listeners(&self) -> u16 {
        self.reserved_listeners.get()
    }

    /// How many of the matching listeners reserved for it are yet to be declared.
    #[cfg(feature = "filter-listeners")]
    fn listeners_owed(&self) -> u16 {
        self.reserved_listeners().saturating_sub(self.listeners)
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
            #[cfg(feature = "declaration-aggregation")]
            FilterOwner::Aggregate => None,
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

    /// The facts a write that brings nothing of its own is sent the plain way from, when its
    /// entity said: read off the levels the row's facts word keeps ([`FilterFacts::levels`]).
    #[cfg(feature = "alloc")]
    pub fn plain_params(&self) -> Option<crate::publish_options::PlainPutParams> {
        self.plain.get()?;
        self.words.facts.levels().plain_params()
    }

    /// Whether the session's own entities count.
    pub fn count_local(&self) -> bool {
        self.count_local.get().get()
    }

    /// Whether the peers' declarations count: always in a build whose rows keep no column for it
    /// ([`WRITE_FILTERS_KEEP_PEERS`]).
    pub fn counts_peers(&self) -> bool {
        #[cfg(any(
            feature = "carries-local-subscriber",
            feature = "carries-local-queryable"
        ))]
        {
            self.count_peers.get()
        }
        #[cfg(not(any(
            feature = "carries-local-subscriber",
            feature = "carries-local-queryable"
        )))]
        {
            true
        }
    }

    /// Whether it matched when it was last read for its listeners.
    pub fn matching(&self) -> bool {
        self.matching.get()
    }

    /// The put of the plain way on `key` as planned, while the plan stands: `None` for a row
    /// whose plan was forgotten or never made, which the sender plans again, and for a put on a
    /// key other than the row's, whose way the plan says nothing of. Its key is named on `key`, the
    /// text the sender holds itself, so a send made once the tables are let go of names the key as
    /// the plan does.
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    pub fn planned_put<'k>(&self, key: &'k str) -> Option<PlannedPut<'k>> {
        if !self.planned.get() {
            return None;
        }
        // By its place first: a publisher puts on the text its row lent it at its declaration,
        // so its bytes are compared only for a key the caller holds elsewhere.
        let own = self.key.as_str();
        let same = core::ptr::eq(key, own) || key == own;
        if !same {
            return None;
        }
        let head = self.plain.get()?.head?;
        Some(PlannedPut {
            key: crate::named_key::NamedKey::by_head(key, &head)?,
            head,
            params: self.words.facts.levels().plain_params()?,
        })
    }

    /// Plan the plain way, `named` being the key a put of the way was sent on as the session
    /// names it: kept when that is the filter's key named by the way's head's declaration alone,
    /// and dropped when it is the filter's key named otherwise. A put on another key says nothing
    /// of the way, so a plan standing for the filter's key stands on. The sender answers for the
    /// rest a plan stands for (its links, and what the filter's answer and the put's way are read
    /// from), and forgets the plan as one of them moves ([`Self::forget_plan`]). Whether the plan
    /// was kept.
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    pub fn keep_plan(&self, named: crate::named_key::NamedKey<'_>) -> bool {
        if named.text() != self.key.as_str() {
            return false;
        }
        let holds = self
            .plain
            .get()
            .and_then(|way| way.head)
            .is_some_and(|head| head.names(named.wire()));
        self.planned.set(holds);
        holds
    }

    /// Forget the plan, if one stands: what it was made for moved, and the next put plans again.
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    pub fn forget_plan(&self) {
        self.planned.set(false);
    }
}

/// A matching listener: a callback of a write filter, told when what the filter counts starts or
/// stops matching, and gone with it ([`SessionTables::undeclare`]). One declared on a
/// key owns the filter it is declared on, which goes with it. A row of the one table of entities
/// ([`Listener::Matching`]) whose key is empty and whose id is none: no peer is told of it.
#[derive(Debug)]
pub struct MatchingRow<Cb> {
    filter: WriteFilterHandle,
    /// Whether it was declared on a key, and owns its filter: never in a build that keeps no such
    /// listener (`key-matching-listener`), whose rows keep no column for it.
    #[cfg(feature = "key-matching-listener")]
    owns_filter: bool,
    /// The status its callback was last handed: one apart from its filter's is owed to it
    /// (`SessionTables::owed_status`), so a change and the change back before the first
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

// A listener's row of the one table of entities calls, retires and is let go of as its callback
// says, as every other kind's row does.
impl<Cb: RowCallback> RowCallback for MatchingRow<Cb> {
    const CALLED: bool = Cb::CALLED;

    #[inline]
    fn called(&self) -> bool {
        self.callback.called()
    }

    #[inline]
    fn retiring(&self) {
        self.callback.retiring();
    }
}

/// An ended get's `until` once its end was left for another thread to take
/// ([`SessionTables::leave_ended_gets`]): past every claim's number ([`EndedGets::number`]).
const ENDED_LEFT: u64 = 1 << 32;

/// The gets one hold ended, taken under it ([`SessionTables::take_ended_gets`]) for the thread that
/// held it to hand out once the tables are let go: no other take of the ended gets picks them
/// ([`SessionTables::take_get`]), so what a get held is handed by the thread that ended it,
/// whatever gets another thread ends meanwhile. The claim's number, which each row of it keeps, over two bits that
/// say whether it holds one get or more.
#[must_use = "the gets named are handed out by no one else"]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EndedGets(core::num::NonZeroU32);

impl EndedGets {
    /// The bits of a claim's word that count its gets: none yet, one, or more than one.
    const COUNT: u32 = 3;

    /// The number the rows of the claim `word` is keep.
    const fn number(word: u32) -> u64 {
        (word >> 2) as u64
    }

    /// The claim `word` is with one get more.
    const fn with_one(word: u32) -> u32 {
        word | ((word & 1) << 1) | 1
    }
}

/// The key expression declarations' table.
pub type Keyexprs<P> = SlotMap<
    kind::Keyexpr,
    KeyexprRow<<P as Storage>::Key, <P as Storage>::KeyLen>,
    { caps::MAX_DECLARED_KEYEXPRS },
    P,
>;
/// The callback of a row of the one table of entities of a build's tables, the kind its variant.
pub type ListenerCallback<F> = Listener<
    <F as RowCallbacks>::Subscriber,
    <F as RowCallbacks>::LivelinessSubscriber,
    <<F as RowCallbacks>::LivelinessPresence as Presence>::Uncalled,
    <F as RowCallbacks>::Queryable,
    <<F as RowCallbacks>::FilterPresence as Presence>::Called<Matching<F>>,
>;
/// What a row of the one table of entities of a build's tables keeps of its entity's callback:
/// the callback, its kind the variant, and the latch its calls are counted on.
pub type SubscriberCallback<F> = Latched<ListenerCallback<F>, <F as RowCallbacks>::Latch>;
/// A row of the subscribers' one table of a build's tables.
pub type Subscriber<F, P> = SubscriberRow<<P as Storage>::Key, SubscriberCallback<F>>;
/// The subscribers' one table: the subscribers and the liveliness subscribers.
pub type Subscribers<F, P> = SlotMap<kind::Subscriber, Subscriber<F, P>, SUBSCRIBER_ROWS, P>;
/// The write filters' table where the tables keep one.
pub type WriteFiltersKept<F, P> =
    <<F as RowCallbacks>::FilterPresence as Presence>::Table<WriteFilters<P>>;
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
            .entity_rows()
            .filter(|(_, row)| row.callback.kind() == ListenerKind::Token)
            .map(|(handle, row)| (handle.tag(), row))
    }

    /// Whether the table still holds the row `handle` names in a slot.
    pub fn holds_slot(&self, handle: TokenHandle) -> bool {
        self.0.subscribers().holds_slot(handle.tag())
    }
}

/// The session's matching listeners: the rows of the one table of entities whose callback is a
/// listener's ([`Listener::Matching`]), read as a table of their own, each named by a handle of its
/// kind, as the tokens are ([`OwnTokens`]). None where the tables keep no write filter.
#[repr(transparent)]
pub struct OwnMatching<F: RowCallbacks, P: Storage>(SessionTables<F, P>);

impl<F: RowCallbacks, P: Storage> OwnMatching<F, P> {
    /// The listeners of `tables`.
    fn of(tables: &SessionTables<F, P>) -> &Self {
        // SAFETY: `Self` is `repr(transparent)` over the tables, so the two share one layout.
        unsafe { &*core::ptr::from_ref(tables).cast::<Self>() }
    }

    /// The listener `handle` names, while it stands.
    pub fn get(&self, handle: MatchingListenerHandle) -> Option<&Matching<F>> {
        listener_of::<F, P>(self.0.subscriber(handle.tag())?)
    }

    /// Every listener standing, in the table's order.
    pub fn iter(&self) -> impl Iterator<Item = (MatchingListenerHandle, &Matching<F>)> + '_ {
        self.0
            .entity_rows()
            .filter_map(|(handle, row)| Some((handle.tag(), listener_of::<F, P>(row)?)))
    }

    /// Whether the table still holds the row `handle` names in a slot, live or retired while a
    /// call of it runs.
    pub fn holds_slot(&self, handle: MatchingListenerHandle) -> bool {
        self.0.subscribers().holds_slot(handle.tag())
    }
}

/// The row of the one table of entities `handle` names, `row`, named by its kind's table as
/// its declaration named it.
fn entity_named<F: RowCallbacks, P: Storage>(
    handle: SubscriberHandle,
    row: &Subscriber<F, P>,
) -> DeclaredRow {
    DeclaredRow {
        table: DeclaredTable::of_listener(row.callback.kind()),
        row: handle.to_bits(),
    }
}

/// The matching listener `row` is, `None` for a row of another kind.
fn listener_of<F: RowCallbacks, P: Storage>(row: &Subscriber<F, P>) -> Option<&Matching<F>> {
    row.callback
        .matching()
        .map(<F::FilterPresence as Presence>::read_called)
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
            .entity_rows()
            .filter(|(_, row)| Self::KEPT && row.callback.queries().is_some())
            .map(|(handle, row)| (handle.tag(), row))
    }

    /// Whether the table still holds the row `handle` names in a slot, live or retired while a
    /// call of it runs ([`SlotsRef::holds_slot`]).
    pub fn holds_slot(&self, handle: QueryableHandle) -> bool {
        self.0.subscribers().holds_slot(handle.tag())
    }
}

/// The session's own queryables lent to be asked (`SessionTables::queries_mut`): the one table of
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
        self.0
            .entity_rows()
            .filter_map(|(handle, row)| Some((handle.tag(), row.liveliness()?)))
    }

    /// Whether the table still holds the row `handle` names in a slot, live or retired while a
    /// call of it runs ([`SlotsRef::holds_slot`]).
    pub fn holds_slot(&self, handle: LivelinessSubscriberHandle) -> bool {
        self.0.subscribers().holds_slot(handle.tag())
    }
}

/// The liveliness subscribers lent to be told (`SessionTables::liveliness_mut`): the one table of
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
// Out of line: the subscribers' lend and the tables' view each find a row by its Interest, and each
// would carry a copy of the walk.
#[inline(never)]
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
/// A pending get's row of a build's tables.
pub type PendingGet<F, P> =
    GetRow<<P as Storage>::Key, ReplyCallback<F>, <F as RowCallbacks>::GetLegs>;
/// What a pending get's row of a build's tables keeps of its callback: the callback and the latch
/// its calls are counted on.
pub type ReplyCallback<F> = Latched<<F as RowCallbacks>::Reply, <F as RowCallbacks>::Latch>;
/// The pending gets' table.
pub type PendingGets<F, P> = SlotMap<kind::PendingGet, PendingGet<F, P>, PENDING_GET_ROWS, P>;

/// The key expression declarations lent for one operation, to read.
pub type KeyexprsRef<'a, P> = SlotsRef<
    'a,
    kind::Keyexpr,
    KeyexprRow<<P as Storage>::Key, <P as Storage>::KeyLen>,
    <P as Storage>::Layout,
>;
/// The key expression declarations lent for one operation, to change.
pub type KeyexprsMut<'a, P> = SlotsMut<
    'a,
    kind::Keyexpr,
    KeyexprRow<<P as Storage>::Key, <P as Storage>::KeyLen>,
    <P as Storage>::Layout,
>;
/// The one table of entities lent for one operation, to read.
pub type SubscribersRef<'a, F, P> =
    SlotsRef<'a, kind::Subscriber, Subscriber<F, P>, <P as Storage>::Layout>;
/// The one table of entities lent for one operation, to change.
pub type SubscribersMut<'a, F, P> =
    SlotsMut<'a, kind::Subscriber, Subscriber<F, P>, <P as Storage>::Layout>;
/// The write filters lent for one operation, to read.
pub type WriteFiltersRef<'a, P> =
    SlotsRef<'a, kind::WriteFilter, WriteFilterRow<<P as Storage>::Key>, <P as Storage>::Layout>;
/// The write filters lent for one operation, to change.
pub type WriteFiltersMut<'a, P> =
    SlotsMut<'a, kind::WriteFilter, WriteFilterRow<<P as Storage>::Key>, <P as Storage>::Layout>;
/// The pending gets lent for one operation, to read.
pub type PendingGetsRef<'a, F, P> =
    SlotsRef<'a, kind::PendingGet, PendingGet<F, P>, <P as Storage>::Layout>;
/// The pending gets lent for one operation, to change.
pub type PendingGetsMut<'a, F, P> =
    SlotsMut<'a, kind::PendingGet, PendingGet<F, P>, <P as Storage>::Layout>;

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

/// How many kinds of the session's own entities its limits count one by one ([`EntityKind`]).
pub const ENTITY_KINDS: usize = 14;

/// A kind of the session's own entities, counted by a limit of its own (named on each kind): the
/// rows an engine keeps of the kind and the places an ABI may keep beside them. Not the kinds a
/// key is declared for (`key_gate`'s), which are the roles a key selection is read by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityKind {
    /// A publisher (`MAX_PUBLISHERS`).
    Publisher,
    /// A subscriber (`MAX_SUBSCRIPTIONS`).
    Subscriber,
    /// A queryable (`MAX_QUERYABLES`).
    Queryable,
    /// A liveliness token (`MAX_LOCAL_TOKENS`).
    Token,
    /// A liveliness subscriber (`MAX_LIVELINESS_SUBSCRIPTIONS`).
    LivelinessSubscriber,
    /// A querier (`MAX_QUERIERS`).
    Querier,
    /// A get the ABI holds pending until its last leg ends (`MAX_PENDING_QUERIES`).
    PendingGet,
    /// A liveliness get the ABI holds pending until its last leg ends
    /// (`MAX_PENDING_LIVELINESS_GETS`).
    PendingLivelinessGet,
    /// A matching listener of a publisher or a querier (`MAX_MATCHING_LISTENERS`).
    MatchingListener,
    /// A watch of what the peers declare and retract (`MAX_DECL_WATCHES`).
    DeclWatch,
    /// A listener told when a transport to a peer opens or closes
    /// (`MAX_TRANSPORT_EVENTS_LISTENERS`).
    TransportEventsListener,
    /// An advanced publisher (`MAX_ADVANCED_PUBLISHERS`).
    AdvancedPublisher,
    /// An advanced subscriber, owned or background (`MAX_ADVANCED_SUBSCRIBERS`).
    AdvancedSubscriber,
    /// A listener told when a link to a peer comes up or goes
    /// (`MAX_LINK_EVENTS_LISTENERS`).
    LinkEventsListener,
}

impl EntityKind {
    /// Every kind, in the order an engine lays their rows and places out.
    pub const ALL: [Self; ENTITY_KINDS] = [
        Self::Publisher,
        Self::Subscriber,
        Self::Queryable,
        Self::Token,
        Self::LivelinessSubscriber,
        Self::Querier,
        Self::PendingGet,
        Self::PendingLivelinessGet,
        Self::MatchingListener,
        Self::DeclWatch,
        Self::TransportEventsListener,
        Self::AdvancedPublisher,
        Self::AdvancedSubscriber,
        Self::LinkEventsListener,
    ];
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
    /// The build's bound of each table, which the limits of a session an open resolves are under.
    pub const BUILD: Self = Self {
        keyexprs: caps::MAX_DECLARED_KEYEXPRS,
        subscribers: caps::MAX_SUBSCRIPTIONS,
        queryables: caps::MAX_QUERYABLES,
        history_queryables: caps::MAX_HISTORY_QUERYABLES,
        tokens: caps::MAX_LOCAL_TOKENS,
        liveliness_subscribers: caps::MAX_LIVELINESS_SUBSCRIPTIONS,
        publishers: caps::MAX_PUBLISHERS,
        queriers: caps::MAX_QUERIERS,
        matching_listeners: caps::MAX_MATCHING_LISTENERS,
        key_listeners: caps::MAX_MATCHING_LISTENERS,
        pending_queries: caps::MAX_PENDING_QUERIES,
        pending_snapshots: PENDING_GET_ROWS.saturating_sub(caps::MAX_PENDING_QUERIES),
        held_replies: caps::MAX_PENDING_REPLIES,
    };

    /// No bound of any table but the rows it was lent.
    const UNBOUND: Self = Self {
        keyexprs: usize::MAX,
        subscribers: usize::MAX,
        queryables: usize::MAX,
        history_queryables: usize::MAX,
        tokens: usize::MAX,
        liveliness_subscribers: usize::MAX,
        publishers: usize::MAX,
        queriers: usize::MAX,
        matching_listeners: usize::MAX,
        key_listeners: usize::MAX,
        pending_queries: usize::MAX,
        pending_snapshots: usize::MAX,
        held_replies: usize::MAX,
    };

    /// The write filters' one table: a publisher's and a querier's each, and a key listener's.
    pub const fn write_filters(&self) -> usize {
        self.publishers
            .saturating_add(self.queriers)
            .saturating_add(self.key_listeners)
    }

    /// The one table of entities: a subscriber's row each and, where the build lays them out, a
    /// liveliness subscriber's each, a token's each and a queryable's each, and a matching
    /// listener's each, under [`SUBSCRIBER_ROWS`].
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
            .saturating_add(self.matching_listeners)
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
// Each bound is kept as what it is under the build's ([`TableRows::BUILD`]), so tables of all zero
// bytes are bound by the build's and an open whose limits are the build's writes none of them.
#[derive(Clone, Copy, Debug)]
struct PlaneBounds {
    under_publishers: usize,
    under_queriers: usize,
    #[cfg(feature = "key-matching-listener")]
    under_listeners: usize,
}

impl PlaneBounds {
    /// No bound but the table's own.
    const UNBOUND: Self = Self::of(&TableRows::UNBOUND);

    /// The bounds `rows` gives.
    const fn of(rows: &TableRows) -> Self {
        let build = TableRows::BUILD;
        Self {
            under_publishers: under(build.publishers, rows.publishers),
            under_queriers: under(build.queriers, rows.queriers),
            #[cfg(feature = "key-matching-listener")]
            under_listeners: under(build.key_listeners, rows.key_listeners),
        }
    }

    /// The bound of a filter of `plane`'s kind declared for `owner`.
    fn of_filter(self, plane: Plane, owner: FilterOwner) -> usize {
        let build = TableRows::BUILD;
        match (owner, plane) {
            #[cfg(feature = "key-matching-listener")]
            (FilterOwner::KeyListener { .. }, _) => {
                under(build.key_listeners, self.under_listeners)
            }
            (FilterOwner::Entity, Plane::Subscribers) => {
                under(build.publishers, self.under_publishers)
            }
            (FilterOwner::Entity, Plane::Queryables { .. }) => {
                under(build.queriers, self.under_queriers)
            }
            // An aggregate stands for one publisher at least, so its filters are no more than the
            // publishers' and are held to their bound.
            #[cfg(feature = "declaration-aggregation")]
            (FilterOwner::Aggregate, _) => under(build.publishers, self.under_publishers),
        }
    }
}

/// The most gets of each kind the tables hold, in the one table of them: a query's are held to
/// `MAX_PENDING_QUERIES`, a snapshot's to `MAX_PENDING_LIVELINESS_GETS`. A build that asks for no
/// snapshot keeps queries alone, which the table's own rows bound.
// Kept as what each is under the build's, as the planes' bounds are.
#[cfg(feature = "liveliness-get")]
#[derive(Clone, Copy, Debug)]
struct GetBounds {
    under_queries: usize,
    under_snapshots: usize,
}

#[cfg(feature = "liveliness-get")]
impl GetBounds {
    /// No bound but the table's own.
    const UNBOUND: Self = Self::of(&TableRows::UNBOUND);

    /// The bounds `rows` gives.
    const fn of(rows: &TableRows) -> Self {
        let build = TableRows::BUILD;
        Self {
            under_queries: under(build.pending_queries, rows.pending_queries),
            under_snapshots: under(build.pending_snapshots, rows.pending_snapshots),
        }
    }

    /// The bound of a get of `kind`.
    fn of_kind(self, kind: GetKind) -> usize {
        let build = TableRows::BUILD;
        match kind {
            GetKind::Query => under(build.pending_queries, self.under_queries),
            GetKind::Snapshot => under(build.pending_snapshots, self.under_snapshots),
        }
    }
}

/// The most rows of each kind the one table of entities holds: a subscriber's are held to
/// `MAX_SUBSCRIPTIONS`, a liveliness subscriber's to `MAX_LIVELINESS_SUBSCRIPTIONS`, a token's to
/// `MAX_LOCAL_TOKENS`, an application's queryable to `MAX_QUERYABLES`, with the rows kept for
/// history caches (`MAX_HISTORY_QUERYABLES`) and the share of them the caches take now, and a
/// matching listener's to `MAX_MATCHING_LISTENERS`.
// Kept as what each is under the build's, as the gets' bounds are: the open's rows are each kind's
// one bound, under the build's by the limit's domain.
#[derive(Clone, Copy, Debug)]
struct SubscriberBounds {
    under_samples: usize,
    under_tokens: usize,
    under_own: usize,
    under_queries: usize,
    under_history: usize,
    under_share: usize,
    under_matching: usize,
}

impl SubscriberBounds {
    /// No bound but the table's own.
    const UNBOUND: Self = Self::of(&TableRows::UNBOUND);

    /// The bounds `rows` gives.
    const fn of(rows: &TableRows) -> Self {
        let build = TableRows::BUILD;
        let history = under(build.history_queryables, rows.history_queryables);
        Self {
            under_samples: under(build.subscribers, rows.subscribers),
            under_tokens: under(build.liveliness_subscribers, rows.liveliness_subscribers),
            under_own: under(build.tokens, rows.tokens),
            under_queries: under(build.queryables, rows.queryables),
            under_history: history,
            // The caches take every row the open kept for them until the session states less.
            under_share: history,
            under_matching: under(build.matching_listeners, rows.matching_listeners),
        }
    }

    /// The rows the open kept for history caches, and the share of them the caches take now.
    const fn history(self) -> (usize, usize) {
        let build = TableRows::BUILD.history_queryables;
        (
            under(build, self.under_history),
            under(build, self.under_share),
        )
    }

    /// Hold the share of the rows kept for history caches the caches take to `share`.
    fn share(&mut self, share: usize) {
        self.under_share = under(TableRows::BUILD.history_queryables, share);
    }

    /// The bound of the rows of `kind`.
    fn of_kind(self, kind: ListenerKind) -> usize {
        let build = TableRows::BUILD;
        match kind {
            ListenerKind::Samples => under(build.subscribers, self.under_samples),
            ListenerKind::Tokens => under(build.liveliness_subscribers, self.under_tokens),
            ListenerKind::Token => under(build.tokens, self.under_own),
            ListenerKind::Queries => under(build.queryables, self.under_queries),
            ListenerKind::Matching => under(build.matching_listeners, self.under_matching),
            // An aggregate stands for one subscriber at least, so its rows are no more than the
            // subscribers' and are held to their bound.
            #[cfg(feature = "declaration-aggregation")]
            ListenerKind::Aggregate => under(build.subscribers, self.under_samples),
        }
    }
}

/// What `rows` is under `build`, and the rows of a bound that is so far under it: each undoes the
/// other, past the build's as under it, so a bound of no rows past a table's own
/// ([`TableRows::UNBOUND`]) is kept as one under it is.
const fn under(build: usize, rows: usize) -> usize {
    build.wrapping_sub(rows)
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

    /// The id a declaration takes after `ahead` more were handed out, `None` once there is none.
    const fn next_after(self, ahead: EntityId) -> Option<EntityId> {
        match self.given.checked_add(ahead) {
            Some(given) => given.checked_add(1),
            None => None,
        }
    }

    /// Hand out every id up to `id`, one [`Self::next_after`] answered under the same borrow of
    /// the ids: what a row admitted with that id left for it takes once it is written, with the
    /// ids its declaration numbered before it.
    fn spend(&mut self, id: EntityId) {
        debug_assert!(id > self.given, "an id left at admission is spent");
        self.given = id;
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
    /// The words its declaring ABI keeps the loan of its key in ([`KeyLoan`]), where they lie,
    /// read where the row was put, so a door lends the key with no second look at the row.
    pub loan: core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>,
}

impl<K> Declared<K> {
    /// The same declaration, its row named as a row of the kind `J`: a row of the one table of
    /// entities named by the handle of its own kind.
    fn retag<J>(self) -> Declared<J> {
        Declared {
            handle: self.handle.tag(),
            id: self.id,
            key: self.key,
            loan: self.loan,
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
            loan: self.loan,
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
    /// The words its declaring ABI keeps the loan of its key in ([`KeyLoan`]), where they lie,
    /// read where the row was put, so a door lends the key with no second look at the row.
    pub loan: core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>,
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

/// A declaration refused: why, and the callback it was handed, for the caller to drop. A refusal
/// takes nothing: every step that may refuse is judged before anything is held or numbered.
pub struct Refused<C> {
    /// Why.
    pub why: RegisterError,
    /// The callback the declaration was handed.
    pub callback: C,
}

impl<C> Refused<C> {
    /// A refusal for `why` that hands back `callback`.
    pub const fn new(why: RegisterError, callback: C) -> Self {
        Self { why, callback }
    }
}

impl<C> fmt::Debug for Refused<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Refused").field("why", &self.why).finish()
    }
}

/// A row of the session's declarations gone ([`SessionTables::undeclare`]), answered by value:
/// what the caller lets go of after the lock, and what is told of the going to the destinations
/// whose telling the told sets keep no mark of (the groups, and every face of a build that tells
/// each change as it is made). The retraction owed to each face the told sets mark is written as
/// the caller settles it ([`SessionTables::settle`]), after it told the others.
pub struct RowGone<T, K> {
    /// What the caller drops where it holds no lock: an entity's callback, or its row; `None` for
    /// a write filter, and while a call of the row runs, whose last unpin hands the row back.
    pub taken: Option<T>,
    /// The id the entity's retraction names; `0` for a write filter, which is no entity.
    pub id: EntityId,
    /// The links the entity was told to, which its retraction is told to.
    pub links: RowLinks,
    /// The facts the entity's retraction is told by, read off its row as it went.
    pub facts: Option<Retracting<K>>,
    /// Whether the entity's retraction is told: not for a declaration taken back whole, which no
    /// destination was told, nor for one that took the session's own traffic alone.
    pub tells: bool,
    /// The Interest of the write filter that went with the row, the row's own or the one a
    /// matching listener declared on a key owned.
    pub interest: Option<InterestEnded>,
    /// The key expression declarations the row held last, in the order their retractions go.
    pub keys: [Option<KeyexprGone>; 2],
}

/// The Interest of a write filter that went ([`RowGone::interest`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InterestEnded {
    /// The filter's row, which is gone.
    pub filter: WriteFilterHandle,
    /// The id of the Interest it held last, whose Final goes to the links.
    pub interest: Option<EntityId>,
    /// The id the groups were asked by: what an entity's filter spent; none for a filter a
    /// matching listener owns or an aggregate's, which asked no group of its own.
    pub asked_groups: Option<EntityId>,
    /// The links its Interest was told through.
    pub links: RowLinks,
}

impl<T, K> RowGone<T, K> {
    /// The going of a row that answers nothing yet: each step of [`SessionTables::undeclare`]
    /// writes what it found.
    fn nothing() -> Self {
        Self {
            taken: None,
            id: 0,
            links: RowLinks::ANY,
            facts: None,
            tells: false,
            interest: None,
            keys: [None, None],
        }
    }
}

/// Whether the session's close keeps the row of an entity of `kind` for its key under
/// `closed-entity-key` = `keep` ([`Going::Closed`]): a subscriber's, a liveliness subscriber's, a
/// token's and a queryable's, whose handles read their keys. A matching listener has no key, and an
/// aggregate's declaration no handle.
const fn kept_at_close(kind: ListenerKind) -> bool {
    matches!(
        kind,
        ListenerKind::Samples | ListenerKind::Tokens | ListenerKind::Token | ListenerKind::Queries
    )
}

/// How a row goes ([`SessionTables::undeclare`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Going<'t> {
    /// Undeclared: its retraction told to the destinations it was told to.
    Told,
    /// Told to no one: a declaration taken back whole, which no destination was told, or a row
    /// the session's close lets go of. The declarations of keys named here, moved to the wire with
    /// the row but told to no peer ([`own_key::KeyTold::rows`]), are held `Local` again first, so
    /// their going retracts nothing.
    Untold(&'t [Option<KeyexprHandle>]),
    /// The session's close where it keeps the rows a handle reads its key from
    /// (`closed-entity-key` = `keep`): told to no one, as [`Self::Untold`] naming no key. The row
    /// of a subscriber, a liveliness subscriber, a token or a queryable keeps its slot, its key,
    /// its loan and the declarations it holds, its callback alone taken
    /// ([`SessionTables::release_entity`]); the row goes at its handle's undeclaration. A
    /// matching listener's goes whole, as it has no key.
    #[cfg(feature = "carries-zenoh-session-rules")]
    Closed,
}

/// What [`SessionTables::undeclare`] made of a row that stood.
pub enum Undone<T, K> {
    /// The row went.
    Gone(RowGone<T, K>),
    /// The row is a write filter a matching listener is declared on, which goes first, as an
    /// entity's undeclaration: nothing was undeclared.
    Watched(MatchingListenerHandle),
}

/// What the caller drops, where it holds no lock, of a row of any table of entities undeclared
/// through [`SessionTables::undeclare`]: the callback of a kind that has one; a token has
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
    /// A matching listener's callback.
    Matching(F::Matching),
    /// A write filter, which calls nothing: only its refused declaration hands it back, a filter
    /// standing going with the Interest it held ([`RowGone::interest`]).
    WriteFilter,
    /// The declaration an aggregate's subscribers stand on, which calls nothing.
    #[cfg(feature = "declaration-aggregation")]
    Aggregate,
}

impl<F: RowCallbacks> TakenRow<F> {
    /// What the caller drops of a row of the subscribers' one table, of the kind its callback is.
    /// Out of line: every undeclaration and every end of the session hands a callback through it,
    /// and each carried the move of every kind's callback.
    #[inline(never)]
    fn of_listener(callback: ListenerCallback<F>) -> Self {
        match callback {
            Listener::Samples(callback) => Self::Subscriber(callback),
            Listener::Tokens(callback) => Self::LivelinessSubscriber(callback),
            Listener::Token(_) => Self::Token,
            Listener::Queries(callback) => Self::Queryable(callback),
            Listener::Matching(row) => {
                Self::Matching(<F::FilterPresence as Presence>::take_called(row).callback)
            }
            #[cfg(feature = "declaration-aggregation")]
            Listener::Aggregate => Self::Aggregate,
            // What the close left of a row it kept calls nothing, as a token.
            #[cfg(feature = "carries-zenoh-session-rules")]
            Listener::Closed => Self::Token,
        }
    }
}

/// An entity the tables are asked to declare ([`SessionTables::declare_entity`]): what its row
/// keeps beside its key, so a declaration of any kind is one call.
pub enum EntityAsk<'a, F: RowCallbacks> {
    /// An entity whose row keeps a callback, or the session's own token, which calls nothing:
    /// its facts and its callback as the door that declares it made them ([`ListenerAsk`]).
    Listener(ListenerAskOf<F>),
    /// The declaration the subscribers an aggregate includes stand on, on the aggregate, which
    /// calls nothing and hears nothing: told to the peers as a subscriber.
    #[cfg(feature = "declaration-aggregation")]
    Aggregate,
    /// The write filter of a publisher or a querier, counting what `plane` does, the session's
    /// own entities too with `count_local` and the peers' with `count_peers`, holding an Interest
    /// named as `ask` says, or none for
    /// one that asks the peers nothing ([`SessionTables::declare_write_filter_as`]). Its row is in
    /// the Interests' table and holds the declaration its key is named by, the form's `prefix`;
    /// it is retracted as its Interest's end, so the form's `own` and `retraction` name nothing
    /// of it. It calls nothing.
    WriteFilter {
        /// What it counts.
        plane: Plane,
        /// Whether the session's own entities count.
        count_local: bool,
        /// Whether the peers' declarations count: not for an entity that sends to its own
        /// session alone, whose filter zenoh-pico gives a target from no peer
        /// (`vendor/zenoh-pico/src/net/filtering.c` @
        /// `ctx->allow_remote = _z_locality_allows_remote(locality);`). A build whose rows keep
        /// no column for it counts them whatever this says ([`WRITE_FILTERS_KEEP_PEERS`]).
        count_peers: bool,
        /// How its Interest is named, `None` for none.
        ask: Option<InterestName<'a>>,
        /// The schema of the encoding its entity is declared with, kept in its row as given;
        /// `None` for none.
        schema: Option<&'a [u8]>,
    },
}

/// The ask of an entity of the build's tables whose row keeps a callback, of the callback types
/// the tables' rows keep.
pub type ListenerAskOf<F> = ListenerAsk<
    EntityCallback<
        <F as RowCallbacks>::Subscriber,
        <F as RowCallbacks>::LivelinessSubscriber,
        (),
        <F as RowCallbacks>::Queryable,
    >,
>;

impl<F: RowCallbacks> EntityAsk<'_, F> {
    /// A subscriber taking what `origin` admits.
    pub fn subscriber(origin: Locality, callback: F::Subscriber) -> Self {
        Self::Listener(ListenerAsk::subscriber(origin, callback))
    }

    /// A queryable answering what `origin` admits, the whole of its key with `complete`, a
    /// history cache's with `history`, which takes a row the open kept for caches while the
    /// session's share of them has one ([`SessionTables::share_history_queryables`]).
    pub fn queryable(
        origin: Locality,
        complete: bool,
        history: bool,
        callback: F::Queryable,
    ) -> Self {
        Self::Listener(ListenerAsk::queryable(origin, complete, history, callback))
    }

    /// The session's own liveliness token, which calls nothing.
    pub fn token() -> Self {
        Self::Listener(ListenerAsk::token(()))
    }

    /// A liveliness subscriber, handed the tokens alive when it is declared with `history`.
    pub fn liveliness_subscriber(history: bool, callback: F::LivelinessSubscriber) -> Self {
        Self::Listener(ListenerAsk::liveliness_subscriber(history, callback))
    }

    /// The ask, told to no peer where it is a subscriber's ([`ListenerAsk::untold`]). An ask of
    /// another kind is handed back as it was.
    #[cfg(feature = "declaration-aggregation")]
    pub fn untold(self) -> Self {
        match self {
            Self::Listener(ask) => Self::Listener(ask.untold()),
            other => other,
        }
    }
}

/// The ask of an entity whose row keeps a callback, or of the session's own token: the row's facts
/// and its callback `C` ([`EntityCallback`]), of one kind, made only by the constructors below.
/// It is made where the kind is known, the door that declares the entity, so a declaration of any
/// kind reads the kind as data: the facts are moved into the row as they were made, and the
/// callback is made into the row's by one call ([`Self::try_make`]).
pub struct ListenerAsk<C> {
    facts: RowFacts,
    callback: C,
}

impl<C> ListenerAsk<C> {
    /// The entity's kind.
    pub const fn kind(&self) -> ListenerKind {
        self.facts.kind
    }

    /// The origins a subscriber hears or a queryable answers; any for a token and a liveliness
    /// subscriber.
    pub const fn origin(&self) -> Locality {
        self.facts.origin
    }

    /// Whether a queryable answers for the whole of its key.
    pub const fn complete(&self) -> bool {
        self.facts.complete
    }

    /// Whether a liveliness subscriber asks for the tokens alive, or a queryable answers for a
    /// history cache.
    pub const fn history(&self) -> bool {
        self.facts.history
    }

    /// The callback the ask was made with.
    pub const fn callback(&self) -> &C {
        &self.callback
    }

    /// The callback the ask was made with, to change in place, its kind and facts as they are.
    pub fn callback_mut(&mut self) -> &mut C {
        &mut self.callback
    }

    /// The callback the ask was made with, its facts let go of.
    pub fn into_callback(self) -> C {
        self.callback
    }

    /// The ask, told to no peer where it is a subscriber's: one an aggregate includes, whose
    /// aggregate's row is told for it (`EntityAsk::Aggregate`). Its row hears by its own key as
    /// any subscriber's does. An ask of another kind is handed back as it was.
    #[cfg(feature = "declaration-aggregation")]
    pub fn untold(mut self) -> Self {
        self.make_untold();
        self
    }

    /// Make the ask told to no peer where it is a subscriber's, where it lies
    /// ([`Self::untold`]).
    #[cfg(feature = "declaration-aggregation")]
    pub fn make_untold(&mut self) {
        if self.facts.kind == ListenerKind::Samples {
            self.facts.untold = true;
        }
    }

    /// The ask with `with` beside its callback, the facts as they were: what the maker of the row's
    /// callback is handed with it where the tables write the row
    /// ([`SessionTables::declare`]), and what a refusal leaves in its place, so a value
    /// the row is made of is carried as one with the callback and never made into a row of its own.
    pub fn carrying<W>(self, with: W) -> ListenerAsk<(W, C)> {
        let Self { facts, callback } = self;
        ListenerAsk {
            facts,
            callback: (with, callback),
        }
    }
}

// The row's facts and its callback are made here, once, as the row keeps them: the declaration
// then moves one value of every kind, where an ask per kind was taken apart and made again.
impl<S, L, T, Q> ListenerAsk<EntityCallback<S, L, T, Q>> {
    /// A subscriber taking what `origin` admits.
    pub const fn subscriber(origin: Locality, callback: S) -> Self {
        Self {
            facts: RowFacts::of_origin(ListenerKind::Samples, origin),
            callback: EntityCallback::Samples(callback),
        }
    }

    /// A queryable answering what `origin` admits, the whole of its key with `complete`, a
    /// history cache's with `history` ([`EntityAsk::queryable`]).
    pub const fn queryable(origin: Locality, complete: bool, history: bool, callback: Q) -> Self {
        Self {
            facts: RowFacts {
                kind: ListenerKind::Queries,
                origin,
                complete,
                history,
                links: RowLinks::ANY,
                #[cfg(feature = "declaration-aggregation")]
                untold: false,
            },
            callback: EntityCallback::Queries(callback),
        }
    }

    /// The session's own liveliness token, which calls nothing: `token` stands for it where a
    /// build keeps tokens.
    pub const fn token(token: T) -> Self {
        Self {
            facts: RowFacts::of_origin(ListenerKind::Token, Locality::Any),
            callback: EntityCallback::Token(token),
        }
    }

    /// A liveliness subscriber, handed the tokens alive when it is declared with `history`.
    pub const fn liveliness_subscriber(history: bool, callback: L) -> Self {
        Self {
            facts: RowFacts {
                kind: ListenerKind::Tokens,
                origin: Locality::Any,
                complete: false,
                history,
                links: RowLinks::ANY,
                #[cfg(feature = "declaration-aggregation")]
                untold: false,
            },
            callback: EntityCallback::Tokens(callback),
        }
    }

    /// The ask of a queryable, marked a history cache's; an ask of another kind as it was.
    pub fn history_cache(mut self) -> Self {
        if self.facts.kind == ListenerKind::Queries {
            self.facts.history = true;
        }
        self
    }

    /// The ask with its callback made into another by its kind's maker, handed `with`, the facts
    /// as they were ([`EntityCallback::try_make`]); a maker that refuses hands back `with` and
    /// the ask whole.
    #[allow(clippy::type_complexity)]
    pub fn try_make<W, S2, L2, T2, Q2>(
        self,
        with: W,
        samples: impl FnOnce(W, S) -> Result<S2, (W, S)>,
        tokens: impl FnOnce(W, L) -> Result<L2, (W, L)>,
        token: impl FnOnce(W, T) -> Result<T2, (W, T)>,
        queries: impl FnOnce(W, Q) -> Result<Q2, (W, Q)>,
    ) -> Result<ListenerAsk<EntityCallback<S2, L2, T2, Q2>>, (W, Self)> {
        let Self { facts, callback } = self;
        match callback.try_make(with, samples, tokens, token, queries) {
            Ok(callback) => Ok(ListenerAsk { facts, callback }),
            Err((with, callback)) => Err((with, Self { facts, callback })),
        }
    }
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

/// Where a matching listener is declared ([`SessionTables::declare_matching`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchingOn<'k> {
    /// On the write filter of an entity that stands.
    Filter(WriteFilterHandle),
    /// On `key`, of what `plane` counts, with a write filter of its own: counting the session's
    /// own entities where `count_local`, and the peers' declarations by an Interest of its own
    /// where `peers`.
    Key {
        plane: Plane,
        key: &'k str,
        count_local: bool,
        peers: bool,
    },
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

/// One change of a standing get's debt, its column, at the place of a face of the engine's face
/// table (`SessionTables::settle_leg`): every transition of a get's legs is one of these.
#[derive(Clone, Copy, Debug)]
pub enum LegSettle<'m> {
    /// A leg asked of the face at `at`, owing what `leg` says; ends nothing.
    Owe {
        at: usize,
        leg: crate::get_legs::LegOwes,
    },
    /// The leg of the face at `at`, owing what `leg` said, went out to nobody and is taken back
    /// whole; ends nothing.
    Unsent {
        at: usize,
        leg: crate::get_legs::LegOwes,
    },
    /// A leg asked of each face whose bit `links` sets, one Final each; ends nothing.
    OweLinks { links: &'m [u64] },
    /// The legs of the faces whose bits `links` sets went out to nobody and are taken back, a
    /// group's whole count among them, and the get's end is read: the hold that asked or took back
    /// the get's legs is done with them.
    TakeBack { links: &'m [u64] },
    /// A Final came from the face at `at`, from `member` of a group where the engine names one.
    Final { at: usize, member: Option<&'m [u8]> },
    /// The face at `at` lost its link: what it owed is taken, standing or ended.
    Lost { at: usize },
    /// The hold that asked or took back the get's legs is done with them: its end is read.
    Whole,
}

/// What ending one leg of a get left of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegEnded {
    /// Other legs still owe their Final.
    Owed,
    /// That was the last leg: the get ended answered ([`GetFate::Answered`]).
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
    /// When it ends unanswered, `u64::MAX` for never.
    pub deadline: u64,
    /// How its caller is told of that end.
    pub told: crate::reply_sink::DeadlineTold,
}

/// A get begun: its row, and the id each leg's ask carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetBegun {
    /// Its row.
    pub handle: PendingGetHandle,
    /// What each leg carries and each answer names: a query's request id, a liveliness
    /// snapshot's Interest id.
    pub asked: u32,
}

impl GetBegun {
    /// The request id its row is found by ([`request_of`]).
    pub fn request(&self) -> RequestId {
        request_of(self.handle)
    }
}

/// A get's row reserved by [`SessionTables::reserve_get`]: its slot, taken and judged, which
/// [`Self::fill`] writes the get's callback into, once, where the row stays. Dropped unfilled, the
/// slot is free again and nothing of the get is kept.
pub struct GetSlot<'a, F: RowCallbacks, P: Storage> {
    vacant: Vacant<'a, kind::PendingGet, PendingGet<F, P>>,
    get_due: &'a mut u64,
    begun: GetBegun,
    gate: Option<P::Key>,
    mode: crate::query_mode::ConsolidationMode,
    until: u64,
    told: crate::reply_sink::DeadlineTold,
    #[cfg(feature = "liveliness-get")]
    interest: crate::wire_id::InterestId,
    #[cfg(feature = "pubsub-ts-stack")]
    arrival: Option<crate::reply_sink::ReplyArrival>,
    owner: Option<GetsOwner>,
}

impl<'a, F: RowCallbacks, P: Storage> GetSlot<'a, F, P> {
    /// What the get will be once filled: its row, and the id each leg's ask carries.
    pub fn begun(&self) -> GetBegun {
        self.begun
    }

    /// The get to be filled, its replies' stacks completed by `arrival` as each is admitted.
    #[cfg(feature = "pubsub-ts-stack")]
    pub fn arriving(self, arrival: Option<crate::reply_sink::ReplyArrival>) -> Self {
        Self { arrival, ..self }
    }

    /// The get to be filled, asked for `owner`, which an end of that owner's gets picks it by
    /// ([`GetsPicked::Owner`]).
    pub fn asked_for(self, owner: Option<GetsOwner>) -> Self {
        Self { owner, ..self }
    }

    /// The get begun, `callback` written into its row where the row stays, its replies handed with
    /// their timestamps when `expose`, and the gets' due time lowered to its deadline: what was
    /// begun, and the row as it lies.
    pub fn fill(self, callback: F::Reply, expose: bool) -> (GetBegun, &'a PendingGet<F, P>) {
        let (_, row) = self.vacant.insert(GetRow {
            gate: self.gate,
            mode: self.mode,
            owed: Default::default(),
            until: self.until,
            fate: get_row::FateCell::standing(),
            told: self.told,
            expose,
            #[cfg(feature = "liveliness-get")]
            interest: self.interest,
            #[cfg(feature = "storage-profile")]
            held: crate::reply_hold::HeldChain::default(),
            #[cfg(feature = "addressed-gets")]
            answerer: None,
            #[cfg(feature = "pubsub-ts-stack")]
            arrival: self.arrival,
            owner: self.owner,
            callback: Latched::new(callback),
        });
        lower_due(self.get_due, self.until);
        (self.begun, row)
    }
}

/// Which ids a key expression declaration of the session's own may take
/// ([`SessionTables::declare_keyexpr_on`]): any `Fn(ExprId) -> bool`, or a caller's rule of its
/// own, one type for every caller of the engine so the key step is one body whichever asks it.
pub trait KeyIdRule {
    /// Whether a declaration may take `id`.
    fn admits(&self, id: ExprId) -> bool;
}

impl<R: Fn(ExprId) -> bool> KeyIdRule for R {
    fn admits(&self, id: ExprId) -> bool {
        self(id)
    }
}

/// The session's one table set. See the module.
pub struct SessionTables<F: RowCallbacks, P: Storage = Profile> {
    /// What each face's peer was told of the declarations, and the retractions owed
    /// ([`told::ToldState`]): first, so its debts' keys go before the key arena does.
    told: F::Told<P::Key>,
    keys: P::Keys,
    /// The entity ids handed out.
    next_entity: EntityIds,
    /// The generation the one table of entities was seeded at ([`Self::seed_generations`]): a
    /// word of an entity under it names a row of a session before this one.
    generation_floor: u32,
    /// The next key expression id to try: 0 is tried as 1, so tables of all zero bytes mint 1
    /// first.
    next_expr: ExprId,
    /// What the session's policies say of its declarations' life on the wire
    /// ([`Self::rule`]).
    keyexpr_rules: KeyexprRules,
    /// What the session's policies rule of its own declarations ([`Self::rule`]).
    declare_rules: own_key::DeclareRules,
    /// `consolidation-tie` as the session's policy holds it ([`Self::rule`]): which reply of a key
    /// its gets keep of a tie. In no byte where the build's domain is one value.
    consolidation_tie: Bound<ConsolidationTie, { ConsolidationTie::HELD }>,
    /// Moves after every subscriber declared or undeclared, and when the key gate is replaced
    /// ([`crate::pubsub::LocalSubscribers::epoch`]): what a side's answer kept for a key was read
    /// at.
    subscriber_epoch: u64,
    /// Moves after every row of the one table of entities or of the write filters declared or
    /// undeclared ([`Self::declared_epoch`]).
    declared_epoch: u64,
    /// Moves after every write filter declared or undeclared ([`Self::filter_moves`]).
    filter_moves: crate::declare::remote::FilterMoves,
    /// What decides which keys a peer's message may be on, asked before any subscriber is looked
    /// up ([`Self::set_key_gate`]).
    key_gate: KeyGate<'static>,
    /// Where the subscribers' rows are told as they are written and before they go, and the key
    /// gate as it is replaced ([`Self::publish_rows_to`]): no one until the session names where.
    published: F::Published<Subscriber<F, P>>,
    /// Moves after every row of the one table of entities written or undeclared, where the build
    /// keeps delivery plans (`rx-key-plans`): what a key's plan was compiled under
    /// ([`Self::read_plan`]). At `u32::MAX` no plan is current (`plans::current`) until the
    /// holder of the faces forgets every face's plans and counts from 1 again
    /// ([`Self::turn_plans`]): the plans lie in the rows of the peers' aliases, which these tables
    /// do not reach. No byte where the build keeps no plan.
    plan_epoch: PlanCount<P>,
    /// Whether a peer's subscriber Interest is answered without a row of it kept (the session's
    /// `interest-future` policy off, [`Self::keep_interests`]): `false`, keeping them, for tables
    /// told nothing, as their zero bytes are.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    drops_interests: bool,
    keyexprs: Keyexprs<P>,
    /// The one table of entities: the subscribers, the liveliness subscribers, the tokens, the
    /// queryables and the matching listeners, one table of rows of any of those kinds.
    subscribers: Subscribers<F, P>,
    /// What holds each kind of row of the table of entities to its own bound.
    subscriber_bounds: SubscriberBounds,
    write_filters: WriteFiltersKept<F, P>,
    /// What holds a plane's write filters to its own bound in the table the two planes share.
    plane_bounds: PlaneBounds,
    pending_gets: PendingGetsKept<F, P>,
    /// What holds each kind of get to its own bound in the table they share.
    #[cfg(feature = "liveliness-get")]
    get_bounds: GetBounds,
    /// At or before the earliest deadline of a standing get, past by one so that zero is none and
    /// the tables' zero bytes hold no deadline: lowered as gets begin, left where it is as they stop
    /// standing, and worked out again by the walk that times out the gets past it
    /// ([`Self::time_out_gets`]), so a driver's wait reads it with no walk
    /// ([`Self::next_get_deadline`]).
    get_due: u64,
    /// The claim the gets that end now are of, as its word ([`EndedGets`]): what a hold that may
    /// have ended one reads with no walk ([`Self::take_ended_gets`]).
    ending: u32,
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

/// A queryable's key is held as the program declared it, which may not be in canon form, so its
/// inclusion is read on its form.
#[cfg(feature = "keyexpr-includes")]
fn includes(superset: &str, subset: &str) -> bool {
    crate::keyexpr_canon::keyexpr_includes_as_canon(superset, subset)
}

/// Without the inclusion matcher a key includes only itself: never an inclusion that is not one.
#[cfg(not(feature = "keyexpr-includes"))]
fn includes(superset: &str, subset: &str) -> bool {
    superset == subset
}

/// A key a table refused to keep, as the declaration's refusal.
/// What a write filter is put as ([`SessionTables::put_filter`]): what it counts, the key it is
/// on, whether the session's own entities and the peers' count, the schema of its entity's
/// encoding, and what its row keeps of the entity from its put: its id (`0` for none) and how a
/// write of it that brings nothing of its own is sent plain, with the declaration that names its
/// key (`None` for the general way), the way made as the row is written ([`PlainWay::of`]).
struct FilterAsk<'a> {
    plane: Plane,
    key: &'a str,
    count_local: bool,
    count_peers: bool,
    schema: Option<&'a [u8]>,
    entity: EntityId,
    #[cfg(feature = "alloc")]
    plain: Option<(QosLevels, KeyexprRef)>,
}

/// The gets' due time `get_due` lowered to `deadline`, if earlier: written where a get's row is
/// filled while its table is still borrowed (`GetSlot::fill`).
fn lower_due(get_due: &mut u64, deadline: u64) {
    // A deadline of `u64::MAX` is none, and so is its count past by one.
    let due = deadline.wrapping_add(1);
    if due != 0 && (*get_due == 0 || due < *get_due) {
        *get_due = due;
    }
}

fn unkept(why: KeyUnkept) -> RegisterError {
    match why {
        KeyUnkept::TooLong => RegisterError::KeyexprTooLong,
        KeyUnkept::NoRoom => RegisterError::TableFull,
    }
}

impl RegisterError {
    /// A key whose canon form was not kept, refused as a key: a text with no form is held as no
    /// key of any length, so it is refused as one past the bound, and a form is refused as its key
    /// is. A named conversion, not a `From`: a `?` that converts into `RegisterError` infers
    /// its source from the one conversion there is, and a second would leave it unread.
    pub fn of_canon_unkept(why: crate::bounded::CanonUnkept) -> Self {
        match why {
            crate::bounded::CanonUnkept::Refused(_) => RegisterError::KeyexprTooLong,
            crate::bounded::CanonUnkept::Unkept(why) => unkept(why),
        }
    }
}

/// What the row of a declaration says of its key: what the one insert of every kind reads off the
/// row it wrote ([`EntityPlace::put`]), a write filter's as an entity's.
trait KeyedRow {
    /// The key as the row keeps it, lent with its declaration ([`EntityKey::lent`]).
    fn row_key(&self) -> RowKey;

    /// The loan of the key ([`KeyLoan`]), where the row keeps it.
    fn loan(&self) -> &KeyLoan;
}

/// A write filter's key is lent with the one declaration its row holds, the one it is named by.
impl<Key: KeyBacking> KeyedRow for WriteFilterRow<Key> {
    fn row_key(&self) -> RowKey {
        RowKey::of(self.key.as_str(), self.own)
    }

    fn loan(&self) -> &KeyLoan {
        &self.words.loan
    }
}

impl<Key: KeyBacking, Cb> KeyedRow for SubscriberRow<Key, Cb> {
    fn row_key(&self) -> RowKey {
        self.key.lent()
    }

    fn loan(&self) -> &KeyLoan {
        &self.loan
    }
}

/// The declarations a row holds, each once: the one its key is named by, and the one of the
/// entity's own key when that is another ([`EntityKey::holds`]).
pub type HeldKeyexprs = (Option<KeyexprHandle>, Option<KeyexprHandle>);

/// A key expression declaration that went with the last hold of it, as its retraction is told:
/// its id and the links it was told to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyexprGone {
    /// The row it held, which is gone: what the faces it was told to are read by.
    pub handle: KeyexprHandle,
    /// The id its retraction names.
    pub id: ExprId,
    /// The links it was told to.
    pub links: RowLinks,
    /// Whether the peers were told it ([`KeyexprRow::told`]), so its retraction goes on the
    /// wire; one that never left the session goes with nothing sent.
    pub told: bool,
}

/// How the last hold of a declaration goes ([`SessionTables::let_go_of_keyexpr`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyGoes {
    /// As the session rules it: a told declaration its `declared-key-retire` or a begun close
    /// keeps stays, `Retired`, under its id.
    AsRuled,
    /// With its row whatever the session rules: what a declaration no link took, one the session
    /// refused, or a hold given back on a session a step ended, is let go of by.
    WithRow,
}

/// Take one hold of the declaration `handle` names off it: what its retraction is told by
/// ([`KeyexprGone`]) when that was the last, and the declaration is gone. A told declaration
/// whose last holder goes where the rules `retire` it stays, `Retired`, and nothing is told.
// Out of line: each undeclaration inlined the release of its prefix's hold.
#[inline(never)]
fn release_keyexpr<P: Storage>(
    keyexprs: KeyexprsMut<'_, P>,
    handle: KeyexprHandle,
    retires: bool,
) -> Option<KeyexprGone> {
    let mut entry = keyexprs.into_entry(handle)?;
    let row = entry.get()?;
    if !row.head.count().release() {
        return None;
    }
    let gone = KeyexprGone {
        handle,
        id: row.id(),
        links: row.links(),
        told: row.told(),
    };
    if retires && row.stage == KeyexprStage::OnWire {
        if let Some(row) = entry.get_mut() {
            row.stage = KeyexprStage::Retired;
        }
        return None;
    }
    let _ = entry.discard();
    Some(gone)
}

/// A declaration found with its row: the handle the table knows it by and the row it reads.
type FoundKeyexpr<'a, Key, Len> = Option<(KeyexprHandle, &'a KeyexprRow<Key, Len>)>;

/// The declaration the wire names by `id` and its row: the one search of the declarations by id,
/// which every lookup that knows only the id reads. Generic over the row's key and not the
/// storage, so storages that keep the same key share the one body.
#[inline(never)]
pub(crate) fn keyexpr_row_by_id<Key, Len: crate::bounded::KeyLength, Rows: RowLayout>(
    keyexprs: SlotsRef<'_, kind::Keyexpr, KeyexprRow<Key, Len>, Rows>,
    id: ExprId,
) -> FoundKeyexpr<'_, Key, Len> {
    keyexprs.iter().find(|(_, row)| row.id() == id)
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
/// starts `whole`, while that declaration stands and the peers were told it, and whole
/// otherwise.
fn wire_form_under<'k, P: Storage>(
    keyexprs: KeyexprsRef<'_, P>,
    whole: &'k str,
    prefix: Option<KeyexprHandle>,
) -> WireForm<'k> {
    let literal = WireForm {
        mapping: 0,
        suffix: whole,
    };
    let Some(row) = prefix
        .and_then(|prefix| keyexprs.get(prefix))
        .filter(|row| row.told())
    else {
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
            Some(
                match key
                    .named
                    .and_then(|held| keyexprs.get(held))
                    .filter(|row| row.told())
                {
                    Some(row) if mapping == row.id() => RetractionKey::declared(row.id(), rest),
                    _ => RetractionKey::literal(),
                },
            )
        }
    };
    (RetractionKey::declared(form.mapping, form.suffix), names)
}

/// What a declaration reads and moves besides its own table.
struct Declaring<'a, P: Storage> {
    keys: &'a P::Keys,
    /// The declarations the key names, found before ([`find_declarations`]).
    found: [Option<FoundDeclaration>; 2],
    /// The ids the row is numbered from; none for a row nothing names on the wire, numbered `0`,
    /// which no session hands out, so it spends none of the bounded ids.
    next_entity: Option<&'a mut EntityIds>,
    /// How many ids the same declaration numbers before the row, which its put spends with the
    /// row's own: its entity's, for a write filter numbered apart from its entity.
    ahead: EntityId,
}

impl<'a, P: Storage> Declaring<'a, P> {
    /// Admit an entity on `text` into `table`, as `form` asks: a slot of the table taken for its
    /// row, its key kept, room found for its holds of the declarations the key names and an id
    /// left for it; the first refusal met when one fails, with nothing kept. Nothing is held or
    /// numbered here, so a place dropped unput gives back nothing: [`EntityPlace::put`] numbers
    /// the row and takes its holds.
    fn admit<K, R, const N: usize>(
        self,
        table: &'a mut SlotMap<K, R, N, P>,
        lend: SlotsLend<R, N, P>,
        text: &str,
        form: KeyForm,
    ) -> Result<EntityPlace<'a, K, R, P>, RegisterError> {
        self.admit_if(Ok(()), table, lend, text, form)
    }

    /// [`Self::admit`] into a table that holds rows of several kinds, where the entity's kind has
    /// room under its own bound only when `room` says so, refused otherwise as `room` says.
    fn admit_if<K, R, const N: usize>(
        self,
        room: Result<(), RegisterError>,
        table: &'a mut SlotMap<K, R, N, P>,
        lend: SlotsLend<R, N, P>,
        text: &str,
        form: KeyForm,
    ) -> Result<EntityPlace<'a, K, R, P>, RegisterError> {
        let Self {
            keys,
            found,
            next_entity,
            ahead,
        } = self;
        room?;
        if table.is_full() {
            return Err(RegisterError::TableFull);
        }
        let ids = next_entity.as_deref().map(|ids| (ids, ahead));
        let admitted = admit_key::<P>(keys, found, ids, text, form)?;
        // A table that has no slot after all (a growable one that could not grow) refuses as a
        // full one; the key is let go of here, and nothing was held or numbered.
        let vacant = table.vacant_in(lend).ok_or(RegisterError::TableFull)?;
        Ok(EntityPlace {
            vacant,
            ids: next_entity,
            id: admitted.id,
            key: admitted.key,
            holds: admitted.holds,
            found: admitted.found,
        })
    }
}

/// A declaration a row is to hold, found once before the row's admission: its handle and where
/// the count of holders lies in its row, which the row's put takes the row's hold of.
#[derive(Clone, Copy)]
struct FoundDeclaration {
    handle: KeyexprHandle,
    count: core::ptr::NonNull<KeyexprCount>,
}

impl FoundDeclaration {
    /// The declaration in `handle`, its count `count`, read in its row.
    fn of(handle: KeyexprHandle, count: &KeyexprCount) -> Self {
        Self {
            handle,
            count: core::ptr::NonNull::from(count),
        }
    }

    /// The count of holders, where its row lies.
    ///
    /// # Safety
    /// The row the declaration was found in stands where it was: the tables keep their rows in
    /// place (a region, a lent span, or the growable policy's chunks), and a declaration is found
    /// and put in one take of the session's lock, in which no row is removed but a retired one the
    /// put evicts, which no declaration it put names ([`find_declarations`]).
    unsafe fn count<'c>(self) -> &'c KeyexprCount {
        // SAFETY: the caller's.
        unsafe { self.count.as_ref() }
    }
}

/// A declaration of a key judged ([`SessionTables::judge_keyexpr`]), nothing changed yet.
enum KeyJudged<P: Storage> {
    /// The session's declaration of the key, `found` and numbered `id`, held once more, revived
    /// where it was retired ([`SessionTables::hold_again`]).
    Again {
        found: FoundDeclaration,
        id: ExprId,
        revive: bool,
    },
    /// A new declaration ([`place_keyexpr`]).
    New(NewKeyexpr<P>),
}

/// A new declaration of a key as its judgement found it, its row not made yet: its key kept, its
/// length, the links it is told to, the tables it is of, the stage it is made at, the id it takes,
/// minted but not spent, and the retired declaration a full table evicts for its room. Its row is
/// made once, where it is put ([`KeyexprPlace::put`]).
struct NewKeyexpr<P: Storage> {
    key: P::Key,
    key_len: P::KeyLen,
    links: RowLinks,
    table: usize,
    stage: KeyexprStage,
    id: ExprId,
    evict: Option<KeyexprHandle>,
}

impl<P: Storage> NewKeyexpr<P> {
    /// The id the declaration takes.
    fn id(&self) -> ExprId {
        self.id
    }

    /// The declaration's own text, as its row is to keep it.
    fn key(&self) -> &str {
        KeyBacking::as_str(&self.key)
    }

    /// The retired declaration its place evicts for room, if any.
    fn evicts(&self) -> Option<KeyexprHandle> {
        self.evict
    }
}

/// A new declaration of a key with its slot taken ([`place_keyexpr`]): written by
/// [`Self::put`], which nothing refuses. Dropped unput, the slot is free again and the key let go
/// of, and its id is not spent.
struct KeyexprPlace<'a, P: Storage> {
    vacant: Vacant<'a, kind::Keyexpr, KeyexprRow<P::Key, P::KeyLen>>,
    new: NewKeyexpr<P>,
    next_expr: &'a mut ExprId,
    /// The retired declaration taken out of the full table for room: its retraction is owed.
    evicted: Option<KeyexprGone>,
}

impl<P: Storage> KeyexprPlace<'_, P> {
    /// Write the declaration's row with its first hold, its id spent: what it is declared as, and
    /// where its count lies, which an entity's row written with it names it by.
    // Out of line: the program's key, an entity's own key and a key declared on links write it.
    #[inline(never)]
    fn put(self) -> (KeyexprDeclared, FoundDeclaration) {
        let Self {
            vacant,
            new:
                NewKeyexpr {
                    key,
                    key_len,
                    links,
                    table,
                    stage,
                    id,
                    ..
                },
            next_expr,
            ..
        } = self;
        *next_expr = id.wrapping_add(1);
        let (handle, row) = vacant.insert(KeyexprRow {
            key,
            head: KeyexprHead::new(id, key_len, links, table),
            stage,
        });
        // The first hold is taken on the row where it is put, with no second look at the table.
        row.head.count().first_hold(handle);
        let declared = KeyexprDeclared {
            handle,
            id,
            new: true,
            count: core::ptr::from_ref(row.head.count()) as usize,
        };
        (declared, FoundDeclaration::of(handle, row.head.count()))
    }

    /// The retired declaration taken out of the full table for room, whose retraction is owed.
    fn evicted(&self) -> Option<KeyexprGone> {
        self.evicted
    }
}

/// The slot of `new` taken in `keyexprs` (lent `lend`), its id spent from `next_expr` once it
/// is put: the last step of a declaration's judgement, past every other refusal. A full table
/// makes room first of the retired declaration the judgement named, whose slot is free once it is
/// taken out, as no call holds a declaration's row: the one change a refusal here could leave,
/// answered with the refusal for its retraction to be owed.
fn place_keyexpr<'a, P: Storage>(
    keyexprs: &'a mut Keyexprs<P>,
    lend: SlotsLend<KeyexprRow<P::Key, P::KeyLen>, { caps::MAX_DECLARED_KEYEXPRS }, P>,
    new: NewKeyexpr<P>,
    next_expr: &'a mut ExprId,
) -> Result<KeyexprPlace<'a, P>, (RegisterError, Option<KeyexprGone>)> {
    let evicted = new.evict.and_then(|handle| {
        let entry = keyexprs.lend(lend).into_entry(handle)?;
        let row = entry.get()?;
        let gone = KeyexprGone {
            handle,
            id: row.id(),
            links: row.links(),
            told: true,
        };
        let _ = entry.discard();
        Some(gone)
    });
    match keyexprs.vacant_in(lend) {
        Some(vacant) => Ok(KeyexprPlace {
            vacant,
            new,
            next_expr,
            evicted,
        }),
        None => Err((RegisterError::TableFull, evicted)),
    }
}

/// The declarations an entity on `text` names as `form` asks, found once each: the one its key
/// is named by, where it stands and covers the start of `text`, then the one of its own key, the
/// one the form states, at its handle, or else the one a named retraction names, found by its id
/// once, here, and held by handle from here on. A declaration no longer declared is not found,
/// and a retraction that named it names the key whole. `apart` is the declaration a full table
/// evicts for room, which is found as one no longer declared.
fn find_declarations<P: Storage>(
    keyexprs: KeyexprsRef<'_, P>,
    text: &str,
    form: KeyForm,
    apart: Option<KeyexprHandle>,
) -> [Option<FoundDeclaration>; 2] {
    let found = |handle: KeyexprHandle, row: &KeyexprRow<P::Key, P::KeyLen>| {
        (Some(handle) != apart).then(|| FoundDeclaration::of(handle, row.head.count()))
    };
    let prefix = form.prefix.and_then(|prefix| {
        keyexprs
            .get(prefix)
            .filter(|row| text.starts_with(KeyBacking::as_str(&row.key)))
            .and_then(|row| found(prefix, row))
    });
    let named = form
        .own
        .and_then(|own| found(own.handle, keyexprs.get(own.handle)?))
        .or_else(|| match form.retraction {
            Retraction::Named(named) if named.mapping_id != 0 => {
                keyexpr_row_by_id(keyexprs, named.mapping_id)
                    .and_then(|(handle, row)| found(handle, row))
            }
            _ => None,
        });
    [prefix, named]
}

/// An entity's key as its admission kept it ([`admit_key`]), the id left for it (`0` for a row
/// numbered by none), and the declarations it names whose holds the row is to take: none of one
/// the caller handed the row its hold of, and each once, each with room for it.
struct KeyAdmitted<Key> {
    key: EntityKey<Key>,
    id: EntityId,
    holds: [Option<FoundDeclaration>; 2],
    /// The declarations the key names, held or not: the one it is lent with is among them.
    found: [Option<FoundDeclaration>; 2],
}

/// `text` kept as a row keeps it, named on the wire as `form` asks where it can be by the
/// declarations `found` for it ([`find_declarations`]), with room for the row's hold of each
/// and with an id left where the row is numbered (`ids`, past the ids the same declaration
/// numbers first): the first refusal met when there is none, with nothing kept.
// Out of line: one body admits every kind of entity, so each kind a build links adds only the
// insert of its own row (`EntityPlace::put`), not another copy of the key's admission.
#[inline(never)]
fn admit_key<P: Storage>(
    keys: &P::Keys,
    found: [Option<FoundDeclaration>; 2],
    ids: Option<(&EntityIds, EntityId)>,
    text: &str,
    form: KeyForm,
) -> Result<KeyAdmitted<P::Key>, RegisterError> {
    let [prefix, named] = found;
    // The holds the row takes, the prefix's first: each declaration once, and none of the one whose
    // hold the caller handed the row, which counts it already. A row that named a declaration
    // whose count is full while holding nothing would name one its last counted holder's going
    // retracts, so it is refused here, before anything is kept.
    let mut taken = [form.handed(), None];
    let holds = [prefix, named].map(|found| {
        let found = found.filter(|found| !taken.contains(&Some(found.handle)))?;
        taken[1] = Some(found.handle);
        Some(found)
    });
    if holds
        .iter()
        .flatten()
        // SAFETY: found under the same take of the lock as this admission.
        .any(|found| !unsafe { found.count() }.has_room(found.handle))
    {
        return Err(RegisterError::KeyexprHoldsFull);
    }
    let key = KeyMaker::key(keys, text).map_err(unkept)?;
    let id = match ids {
        Some((ids, ahead)) => ids.next_after(ahead).ok_or(RegisterError::IdsExhausted)?,
        None => 0,
    };
    // A key the gate refuses is kept unproven, and each send of it judges it and refuses it as
    // before.
    #[cfg(all(feature = "outbound-key-canon", feature = "storage-profile"))]
    let proven = crate::keyexpr_canon::is_outbound_pico_safe(text);
    Ok(KeyAdmitted {
        key: EntityKey {
            key,
            prefix: prefix.map(|prefix| prefix.handle),
            named: named.map(|named| named.handle),
            retraction: form.retraction,
            #[cfg(all(feature = "outbound-key-canon", feature = "storage-profile"))]
            proven,
        },
        id,
        holds,
        found,
    })
}

/// The id `id` spent from `ids` where the row spends one, and a hold of each of `holds`: what a
/// put does before its row is written, whatever the row, past every refusal. Each count was found
/// with room at the admission, under the same lock, and a holder without the lock leaves a count's
/// last hold to the tables ([`KeyexprCount::retain`]), so no hold is refused here; a declaration
/// that had gone when it was found takes none, as one that went is held by nothing.
// Out of line: it is the same for every kind of row, so each kind a build links adds only the write
// of its own row (`EntityPlace::put`), not another copy of the numbering and the holds.
#[inline(never)]
fn number_and_hold(
    ids: Option<&mut EntityIds>,
    id: EntityId,
    holds: [Option<FoundDeclaration>; 2],
) {
    if let Some(ids) = ids {
        ids.spend(id);
    }
    for found in holds.into_iter().flatten() {
        // SAFETY: found under the same take of the lock as this put.
        let held = unsafe { found.count() }.hold(found.handle);
        debug_assert_ne!(
            held,
            Err(RowHoldRefused::Full),
            "room was found at admission"
        );
    }
}

/// An entity admitted to its table ([`Declaring::admit`]): its key, the slot its row is written
/// in, the ids it is numbered from and the one left for it, and the declarations the key names,
/// which its put holds. Dropped unput, the slot is free again and the key let go of, and nothing
/// was held or numbered.
struct EntityPlace<'a, K, R, P: Storage> {
    vacant: Vacant<'a, K, R>,
    ids: Option<&'a mut EntityIds>,
    id: EntityId,
    key: EntityKey<P::Key>,
    holds: [Option<FoundDeclaration>; 2],
    /// The declarations the key names ([`KeyAdmitted::found`]), the row's loan is written with.
    found: [Option<FoundDeclaration>; 2],
}

impl<K, R: KeyedRow, P: Storage> EntityPlace<'_, K, R, P> {
    /// Name the entity's own key by `made`, the declaration of it its declaration made as it was
    /// put, whose hold the declaration hands the row, and its key by `made` too where `prefix`
    /// says the key is named by its own declaration: what an admission before the declaration
    /// stood could not name.
    fn name_made(&mut self, made: FoundDeclaration, prefix: bool) {
        self.key.named = Some(made.handle);
        self.found[1] = Some(made);
        if prefix {
            self.key.prefix = Some(made.handle);
            self.found[0] = Some(made);
        }
    }

    /// Write the row `make` builds of the entity's id, its key and `carried`, what the caller
    /// handed it (its callback), in the slot taken for it: numbered, then holding the declarations
    /// its key names, each held once, here. Nothing refuses it: its admission judged it all.
    fn put<X>(
        self,
        carried: X,
        make: impl FnOnce(EntityId, EntityKey<P::Key>, X) -> R,
    ) -> Declared<K> {
        self.write(|id, key| make(id, key, carried)).0
    }

    /// Write the row `make` builds of the entity's id and its key, numbered and holding the
    /// declarations its key names ([`number_and_hold`]): what it is declared as, and where its
    /// row lies.
    fn write(
        self,
        make: impl FnOnce(EntityId, EntityKey<P::Key>) -> R,
    ) -> (Declared<K>, core::ptr::NonNull<R>) {
        let Self {
            vacant,
            ids,
            id,
            key,
            holds,
            found,
        } = self;
        number_and_hold(ids, id, holds);
        let (handle, row) = vacant.insert(make(id, key));
        let key = row.row_key();
        // The declaration the key is lent with is the one the row names it by, held by the row;
        // one on a set names the key only on the links of its set, so the program, which may name
        // the key on any link, is lent the text alone.
        let held = found
            .into_iter()
            .flatten()
            .find(|found| key.held == Some(found.handle))
            // SAFETY: a found declaration's count is one a row's head leads, in a table of this
            // storage, and the row stands, held by the row written here.
            .filter(|found| {
                unsafe { found.count().facts() }
                    .links()
                    .admits(FaceLink::UNNAMED)
            })
            // SAFETY: as above.
            .map(|found| (found.handle, unsafe { found.count() }));
        // SAFETY: the row was written here, so no loan of it was handed out; its key stays where
        // the row keeps it, and the row holds the declaration, for as long as the row stands.
        unsafe { row.loan().lend(key.text(), held) };
        let declared = Declared {
            handle,
            id,
            key,
            loan: row.loan().words(),
        };
        (declared, core::ptr::NonNull::from(row))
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
    /// A subscriber's under an aggregate: told to no peer, the aggregate's row told for it.
    #[cfg(feature = "declaration-aggregation")]
    untold: bool,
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
            #[cfg(feature = "declaration-aggregation")]
            untold: false,
        }
    }
}

/// An entity admitted to the one table of entities ([`SessionTables::admit_subscriber`] and its
/// kin): its row is written, holding its callback, by [`Self::put`]. Dropped unput, nothing was
/// declared.
pub struct SubscriberPlace<'a, F: RowCallbacks, P: Storage> {
    place: EntityPlace<'a, kind::Subscriber, Subscriber<F, P>, P>,
    facts: RowFacts,
    /// The count of moves the delivery plans are read under ([`SessionTables::read_plan`]),
    /// where the build keeps plans: no byte where it keeps none.
    plan_epoch: HeldPlanCount<'a, P>,
    epoch: &'a mut u64,
    declared: &'a mut u64,
    published: &'a mut F::Published<Subscriber<F, P>>,
}

impl<F: RowCallbacks, P: Storage> SubscriberPlace<'_, F, P> {
    /// Write the subscriber's row, calling `callback`, in the slot it was admitted to: it hears
    /// from here on. What it is declared as.
    pub fn put(self, callback: F::Subscriber) -> Declared<kind::Subscriber> {
        self.write_listener(Listener::Samples(callback))
    }

    /// Write the row of the place's facts calling `callback`, numbered by the id its admission
    /// left for it, in the slot it was admitted to: the one write of every kind's row, so the
    /// table's insert is one body. A subscriber's moves the epoch a sample's match cache is read
    /// under; no other kind's row is reached by a sample. The place is handed whole, where its
    /// caller holds it.
    // Out of line: the row's write and the table's insert are then one body for every kind's put.
    #[inline(never)]
    fn write_listener(self, mut callback: ListenerCallback<F>) -> Declared<kind::Subscriber> {
        callback.numbered(self.place.id);
        let Self {
            place,
            facts,
            plan_epoch,
            epoch,
            declared,
            published,
        } = self;
        let RowFacts {
            kind,
            origin,
            complete,
            history,
            links,
            #[cfg(feature = "declaration-aggregation")]
            untold,
        } = facts;
        debug_assert_eq!(callback.kind(), kind, "admitted as another kind");
        let (written, row) = place.write(|id, key| SubscriberRow {
            facts: KeyFacts::of(key.as_str()),
            id,
            key,
            origin: RowFact::new(origin),
            complete: RowFact::new(complete),
            history,
            loan: KeyLoan::zero(),
            links,
            #[cfg(feature = "declaration-aggregation")]
            untold: RowFact::new(untold),
            callback: Latched::new(callback),
        });
        move_held_plans::<P>(plan_epoch);
        if kind == ListenerKind::Samples {
            *epoch = epoch.wrapping_add(1);
            if <F::Published<Subscriber<F, P>> as RowsPublished<_>>::TOLD {
                published.written(written.handle.place(), row);
            }
        }
        *declared = declared.wrapping_add(1);
        written
    }

    /// Write the row `callback` is the callback of, as [`Self::write_listener`] does, named by
    /// the table of its kind ([`DeclaredTable::of_listener`]): what the one declaration of every
    /// kind of the one table answers ([`SessionTables::declare_entity`]).
    fn put_entity(self, callback: ListenerCallback<F>) -> DeclaredEntity {
        let table = DeclaredTable::of_listener(self.facts.kind);
        let declared = self.write_listener(callback);
        DeclaredEntity {
            row: DeclaredRow {
                table,
                row: declared.handle.to_bits(),
            },
            id: declared.id,
            key: declared.key,
            loan: declared.loan,
        }
    }
}

/// The parts of the tables an entity's row is written with, borrowed apart from the declarations
/// of keys ([`SessionTables::split`]): an admission holds its row's place in them while its
/// declaration holds the place of its own key's declaration beside it.
struct EntityParts<'a, F: RowCallbacks, P: Storage> {
    keys: &'a P::Keys,
    next_entity: &'a mut EntityIds,
    subscribers: &'a mut Subscribers<F, P>,
    write_filters: &'a mut WriteFiltersKept<F, P>,
    plan_epoch: &'a mut PlanCount<P>,
    subscriber_epoch: &'a mut u64,
    declared_epoch: &'a mut u64,
    filter_moves: &'a mut crate::declare::remote::FilterMoves,
    published: &'a mut F::Published<Subscriber<F, P>>,
}

impl<'a, F: RowCallbacks, P: Storage> EntityParts<'a, F, P> {
    /// Admit an entity of the kind `facts` names on `key` to the one table of entities, as `form`
    /// asks, by the declarations `found` for it, under its kind's own bound (`room`): the one
    /// admission of every kind, its row then written by [`SubscriberPlace::write_listener`].
    fn admit_listener(
        self,
        room: Result<(), RegisterError>,
        lend: SlotsLend<Subscriber<F, P>, SUBSCRIBER_ROWS, P>,
        key: &str,
        form: KeyForm,
        found: [Option<FoundDeclaration>; 2],
        facts: RowFacts,
    ) -> Result<SubscriberPlace<'a, F, P>, RegisterError> {
        let place = Declaring {
            keys: self.keys,
            found,
            // A listener is named on no wire, so it spends none of the bounded ids.
            next_entity: (facts.kind != ListenerKind::Matching).then_some(self.next_entity),
            ahead: 0,
        }
        .admit_if(room, self.subscribers, lend, key, form)?;
        Ok(SubscriberPlace {
            place,
            facts,
            plan_epoch: <P::PlanPresence as Presence>::get_mut(self.plan_epoch)
                .and_then(<P::PlanPresence as Presence>::record),
            epoch: self.subscriber_epoch,
            declared: self.declared_epoch,
            published: self.published,
        })
    }

    /// Admit the write filter `ask` names for `owner` as every entity is admitted, by the
    /// declarations `found` for its key as `form` names it, once its table and its owner's bound
    /// were found to have room ([`SessionTables::filter_room`]): numbered as `number` says, past
    /// the `ahead` ids its declaration numbers first. Refused, keeping nothing and spending no id,
    /// when the name of its Interest, its key or `schema`, the schema of its entity's encoding,
    /// cannot be kept, or its table has no slot.
    #[allow(clippy::too_many_arguments)]
    fn admit_filter(
        self,
        ask: FilterAsk<'_>,
        number: FilterNumber<'_>,
        form: KeyForm,
        found: [Option<FoundDeclaration>; 2],
        owner: FilterOwner,
        links: RowLinks,
        lend: SlotsLend<WriteFilterRow<P::Key>, FILTER_ROWS, P>,
        ahead: EntityId,
    ) -> Result<FilterPlace<'a, P>, RegisterError> {
        let FilterAsk {
            plane,
            key,
            count_local,
            count_peers,
            schema,
            entity,
            #[cfg(feature = "alloc")]
            plain,
        } = ask;
        #[cfg(not(any(
            feature = "carries-local-subscriber",
            feature = "carries-local-queryable"
        )))]
        let _ = count_peers;
        // A filter that asks nothing spends an id all the same unless it is quiet, and its row
        // keeps it.
        let spends = !matches!(number, FilterNumber::Quiet);
        let asks = matches!(number, FilterNumber::Asks(_));
        // The Interest's name is read off the key before the admission, which takes the id last.
        let name = match number {
            FilterNumber::Asks(name) | FilterNumber::Spends(Some(name)) => {
                Some(kept_name(key, name).ok_or(RegisterError::KeyexprTooLong)?)
            }
            FilterNumber::Spends(None) | FilterNumber::Quiet => None,
        };
        // The schema is kept where the keys are before the admission; a refused admission lets it
        // go with the place.
        let schema = schema
            .map(|bytes| KeyMaker::bytes(self.keys, bytes))
            .transpose()
            .map_err(unkept)?;
        #[cfg(feature = "alloc")]
        let levels = plain.map_or(0, |(levels, _)| levels.to_bits());
        #[cfg(feature = "alloc")]
        let plain = plain.and_then(|(levels, named)| PlainWay::of(levels, named, key));
        #[cfg(not(feature = "alloc"))]
        let levels = 0;
        let filters =
            <F::FilterPresence as Presence>::get_mut::<WriteFilters<P>>(self.write_filters)
                .ok_or(RegisterError::TableFull)?;
        let place = Declaring {
            keys: self.keys,
            found,
            next_entity: spends.then_some(self.next_entity),
            ahead,
        }
        .admit(filters, lend, key, form)?;
        Ok(FilterPlace {
            place,
            plane,
            name,
            asks,
            spends,
            count_local,
            #[cfg(any(
                feature = "carries-local-subscriber",
                feature = "carries-local-queryable"
            ))]
            count_peers,
            owner,
            entity,
            schema,
            levels,
            #[cfg(feature = "alloc")]
            plain,
            links,
            declared_epoch: self.declared_epoch,
            filter_moves: self.filter_moves,
        })
    }
}

/// A write filter admitted to its table ([`EntityParts::admit_filter`]): its row is written by
/// [`Self::put`], which nothing refuses. Dropped unput, nothing was declared.
struct FilterPlace<'a, P: Storage> {
    place: EntityPlace<'a, kind::WriteFilter, WriteFilterRow<P::Key>, P>,
    plane: Plane,
    name: Option<KeptName>,
    asks: bool,
    spends: bool,
    count_local: bool,
    #[cfg(any(
        feature = "carries-local-subscriber",
        feature = "carries-local-queryable"
    ))]
    count_peers: bool,
    owner: FilterOwner,
    entity: EntityId,
    schema: Option<<P::Key as KeyBacking>::Bytes>,
    /// The bits of the levels its entity's writes are sent with, which its facts' word keeps.
    levels: u32,
    #[cfg(feature = "alloc")]
    plain: Option<PlainWay>,
    links: RowLinks,
    declared_epoch: &'a mut u64,
    filter_moves: &'a mut crate::declare::remote::FilterMoves,
}

impl<P: Storage> FilterPlace<'_, P> {
    /// Write the filter's row in the slot it was admitted to, numbered by the id left for it and
    /// holding the declaration its key is named by: what it is declared as.
    fn put(self) -> Declared<kind::WriteFilter> {
        let Self {
            place,
            plane,
            name,
            asks,
            spends,
            count_local,
            #[cfg(any(
                feature = "carries-local-subscriber",
                feature = "carries-local-queryable"
            ))]
            count_peers,
            owner,
            entity,
            schema,
            levels,
            #[cfg(feature = "alloc")]
            plain,
            links,
            declared_epoch,
            filter_moves,
        } = self;
        let declared = place.put((), |id, key, ()| WriteFilterRow {
            plane,
            named: match name.map(|name| HeldInterest {
                id,
                mapping_id: name.mapping_id,
                aggregate: name.aggregate,
                suffix: name.suffix,
            }) {
                Some(held) if asks => FilterName::Asks(held),
                Some(held) => FilterName::Names(held),
                None if spends => FilterName::Spent(id),
                None => FilterName::Quiet,
            },
            key: key.key,
            own: key.prefix,
            count_local: Cell::new(CountsOwn::new(plane, count_local)),
            #[cfg(any(
                feature = "carries-local-subscriber",
                feature = "carries-local-queryable"
            ))]
            count_peers: Cell::new(count_peers),
            owner,
            listeners: 0,
            words: FilterWords {
                loan: KeyLoan::zero(),
                facts: FilterFacts::of(entity, levels),
            },
            schema,
            #[cfg(feature = "filter-room")]
            room: FilterRoom::none(),
            #[cfg(feature = "filter-listeners")]
            reserved_listeners: Cell::new(0),
            matching: Cell::new(false),
            verdict: Cell::new(None),
            links: Cell::new(links),
            #[cfg(feature = "publish-statements")]
            node: Cell::new(None),
            #[cfg(feature = "alloc")]
            lifted: Cell::new(false),
            #[cfg(feature = "alloc")]
            plain: Cell::new(plain),
            #[cfg(all(feature = "alloc", feature = "codec-push"))]
            planned: Cell::new(false),
        });
        *declared_epoch = declared_epoch.wrapping_add(1);
        filter_moves.moved();
        declared
    }
}

impl<F: RowCallbacks, P: Storage> SessionTables<F, P> {
    /// Tables of no rows, each bound by its own rows alone until the session's open holds them to
    /// the rows its limits resolved ([`Self::limit_to`]). On the lent and the region policies
    /// tables made so are lent no rows and refuse every declaration; the arena or the region a
    /// session holds lends its tables theirs by a walk of their description
    /// ([`SessionTables::places`]).
    pub fn new() -> Self {
        Self::of(Default::default())
    }

    /// Tables of no rows, each holding at most the build's bound, their keys kept in `keys`.
    fn of(keys: P::Keys) -> Self {
        Self {
            told: Default::default(),
            keys,
            next_entity: EntityIds::default(),
            generation_floor: 0,
            next_expr: 1,
            keyexpr_rules: KeyexprRules::default(),
            declare_rules: own_key::DeclareRules::default(),
            // zenoh-pico's own where the build's domain holds it, as the tables' zero bytes are,
            // until the open rules the tables.
            consolidation_tie: Bound::or_build_default(
                ConsolidationTie::First,
                ConsolidationTie::First as usize,
            ),
            subscriber_epoch: 0,
            declared_epoch: 0,
            filter_moves: crate::declare::remote::FilterMoves::default(),
            key_gate: KeyGate::of_build(),
            published: Default::default(),
            plan_epoch: <P::PlanPresence as Presence>::empty(),
            #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
            drops_interests: false,
            keyexprs: SlotMap::new(),
            subscribers: SlotMap::new(),
            subscriber_bounds: SubscriberBounds::UNBOUND,
            write_filters: <F::FilterPresence as Presence>::empty::<WriteFilters<P>>(),
            plane_bounds: PlaneBounds::UNBOUND,
            pending_gets: <F::GetPresence as Presence>::empty::<PendingGets<F, P>>(),
            #[cfg(feature = "liveliness-get")]
            get_bounds: GetBounds::UNBOUND,
            get_due: 0,
            ending: 0,
            #[cfg(feature = "storage-profile")]
            held: crate::reply_hold::HeldReplies::default(),
            rows: Default::default(),
        }
    }

    /// Replace the gate that decides which keys a message from a peer may be on, which starts as
    /// what the build's `key-set` policy states, as
    /// [`crate::pubsub::SubscriberTable::set_key_gate`] does: a closed image hands it the gate over
    /// its generated table. The counts of the gate it replaces are not carried over. The rows hold
    /// no entity of the image's, so a key of the set reaches the rows its pattern meets.
    pub fn set_key_gate(&mut self, gate: KeyGate<'static>) {
        self.published.gated(!gate.is_closed());
        self.key_gate = gate;
        // An answer a peer's side keeps for a key holds what the gate it replaces admitted.
        self.subscriber_epoch = self.subscriber_epoch.wrapping_add(1);
    }

    // ---- delivery plans --------------------------------------------------------------------

    /// What the delivery plan `plan` of `key`, kept in the row of a peer's alias of the key, names:
    /// the rows of the one table of entities whose patterns meet the key, compiled again where the
    /// rows moved since it was compiled (`plans::current`), with the count of moves it was read
    /// under, which a walk that goes on after the tables were let go reads it again by
    /// ([`Self::pin`]). The key gate is not asked: a message is put to it as it is delivered.
    pub fn read_plan(&self, key: &str, plan: &KeyPlan) -> Option<Planned> {
        if !<P::PlanPresence as Presence>::KEPT {
            return None;
        }
        <KeyPlans as Presence>::record(plan.read(self.plan_count(), || self.compiled(key)))
    }

    /// The count of moves the delivery plans are read under: `0` where the build keeps no plan,
    /// which reads none.
    fn plan_count(&self) -> u32 {
        <P::PlanPresence as Presence>::get(&self.plan_epoch).map_or(0, |count| *count)
    }

    /// Whether the count of moves the delivery plans are read under stands at its last value, where
    /// no plan is current: the holder of the faces turns it ([`Self::turn_plans`]) before it reads
    /// a plan again. Once in `u32::MAX` moves.
    #[inline]
    pub fn plans_turn_due(&self) -> bool {
        <P::PlanPresence as Presence>::get(&self.plan_epoch).is_some_and(|count| *count == u32::MAX)
    }

    /// Count the moves the delivery plans are read under from 1 again, once `forget` has forgotten
    /// the plan in every alias's row of every face (`crate::peer_tables::PeerTables::forget_plans`),
    /// so no plan compiled before is read as compiled under a count the turn hands out again. A
    /// count short of its last value is not turned, and `forget` is not called.
    #[cold]
    #[inline(never)]
    pub fn turn_plans(&mut self, forget: impl FnOnce()) {
        if self.plans_turn_due() {
            forget();
            if let Some(count) = <P::PlanPresence as Presence>::get_mut(&mut self.plan_epoch) {
                *count = 1;
            }
        }
    }

    /// Set the count of moves the delivery plans are read under to `epoch`, as that many moves
    /// would, where the build keeps plans: a door of the tests, of this crate's and of the crates
    /// over it (`test-doors`), which reach the count's last value no other way.
    #[cfg(any(test, feature = "test-doors"))]
    #[doc(hidden)]
    pub fn plan_moves_at(&mut self, epoch: u32) {
        if let Some(count) = <P::PlanPresence as Presence>::get_mut(&mut self.plan_epoch) {
            *count = epoch;
        }
    }

    /// Tell `to` of every subscriber's row the tables hold and of their key gate, and from here on
    /// of every subscriber's row as it is written and before it goes, and of each gate that
    /// replaces this one: where a reader that does not hold the tables walks a message's fan
    /// ([`PinnedFanOut::pin_published`]). What was told before is told nothing more.
    pub fn publish_rows_to(&mut self, to: F::Published<Subscriber<F, P>>) {
        const {
            assert!(
                SubscriberCallback::<F>::READS_ROW_IN_PLACE && P::ROWS_STAY_APART,
                "a row read on another thread while the tables are held lies out of every &mut of them: handed shared alone, apart from the tables"
            );
        }
        self.published = to;
        let mut cursor = 0;
        while let Some((handle, row)) = self.next_entity(&mut cursor) {
            if row.callback.kind() == ListenerKind::Samples {
                let row = core::ptr::NonNull::from(row);
                self.published.written(handle.place(), row);
            }
        }
        self.published.gated(!self.key_gate.is_closed());
    }

    /// Whether the key gate admits a peer's message without asking anything of it, as what
    /// [`Self::publish_rows_to`] told is told.
    pub const fn key_gate_open(&self) -> bool {
        !self.key_gate.is_closed()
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

    /// Whether the one table of entities holds the matching listeners' rows: where the tables
    /// keep write filters.
    const MATCHING_ROWS: bool = <F::FilterPresence as Presence>::KEPT;

    /// Whether the one table of entities holds rows of a kind besides the subscribers'.
    const OTHER_ROWS: bool =
        Self::LIVELINESS_ROWS || Self::TOKEN_ROWS || Self::QUERYABLE_ROWS || Self::MATCHING_ROWS;

    /// The rows of the one table of entities `rows` gives: a subscriber's each and, where the
    /// tables keep them, a liveliness subscriber's each, a token's each, a queryable's each and a
    /// matching listener's each.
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
        let matching = if Self::MATCHING_ROWS {
            rows.matching_listeners
        } else {
            0
        };
        rows.subscribers
            .saturating_add(live)
            .saturating_add(tokens)
            .saturating_add(queryables)
            .saturating_add(matching)
    }

    /// The counts the lines of these tables' description are lent for `rows` ([`Self::places`]):
    /// [`TableRows::counts`], and the one table of entities lent the rows of the kinds these
    /// tables keep alone, none for a kind the build lays out that they keep none of.
    pub const fn row_counts(rows: &TableRows) -> RowCounts {
        rows.counts()
            .with(RowCount::EntityRows, Self::subscriber_rows(rows))
    }

    /// The bytes one row of the table `count` counts takes, over that table's columns: what a
    /// report of the tables' memory multiplies [`Self::row_counts`] by. `0` for a table these
    /// keep none of, and for a count of no table of theirs.
    pub const fn row_bytes(count: RowCount) -> usize {
        match count {
            RowCount::Keyexprs => <Keyexprs<P>>::ROW_BYTES,
            RowCount::EntityRows => <Subscribers<F, P>>::ROW_BYTES,
            RowCount::WriteFilters if <F::FilterPresence as Presence>::KEPT => {
                <WriteFilters<P>>::ROW_BYTES
            }
            RowCount::PendingGets if <F::GetPresence as Presence>::KEPT => {
                <PendingGets<F, P>>::ROW_BYTES
            }
            #[cfg(feature = "storage-profile")]
            RowCount::HeldReplies => core::mem::size_of::<crate::reply_hold::HeldReply<P>>(),
            _ => 0,
        }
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
            ListenerKind::Matching => Self::MATCHING_ROWS,
            #[cfg(feature = "declaration-aggregation")]
            ListenerKind::Aggregate => true,
        }
    }

    /// Whether a row of `kind`, a history cache's queryable with `cache`, finds room in the one
    /// table of entities: under its kind's own bound ([`Self::subscriber_kind_room`]), then
    /// under the table's rows ([`Self::table_room`]).
    fn entity_room(&self, kind: ListenerKind, cache: bool) -> Result<(), RegisterError> {
        self.subscriber_kind_room(kind, cache)?;
        self.table_room(ToldTable::Entities, self.subscribers.is_full())
    }

    /// Whether a row of `kind` is under its own bound in the one table of entities: the rows of
    /// its kind it holds, with the slots kept past those of its kind that went until their
    /// retractions are told, are fewer than the bound the session's open gave. Tables that keep no
    /// row of a kind besides the subscribers' hold subscribers alone, under the table's own rows.
    fn subscriber_kind_room(&self, kind: ListenerKind, cache: bool) -> Result<(), RegisterError> {
        if !Self::keeps(kind) {
            return Err(RegisterError::TableFull);
        }
        if !Self::OTHER_ROWS {
            return Ok(());
        }
        let bound = self.subscriber_bounds.of_kind(kind);
        if kind == ListenerKind::Queries {
            return self.queryables_room(bound, cache);
        }
        let (held, kept) = self.counted_under(ToldTable::Entities, Quota::of_entity(kind, cache));
        quota_room(held, kept, bound)
    }

    /// Whether a queryable, a history cache's with `cache`, has a row: a cache's takes one of the
    /// share of rows kept for caches while one is free there; past it, and for an application's,
    /// the queryables of the common rows, `MAX_QUERYABLES` (`bound`), are an application's and
    /// every cache's past the share. The rows the open kept for caches are never an application's,
    /// so a lowered share leaves those it no longer covers idle rather than lend them to it. A
    /// queryable's slot kept until its retraction is told counts as the queryable did.
    fn queryables_room(&self, bound: usize, cache: bool) -> Result<(), RegisterError> {
        let (_, share) = self.subscriber_bounds.history();
        let (caches, kept_caches) =
            self.counted_under(ToldTable::Entities, Quota::HistoryQueryables);
        let (applications, kept_applications) =
            self.counted_under(ToldTable::Entities, Quota::Queryables);
        let room = |caches: usize, applications: usize| {
            (cache && caches < share)
                || applications.saturating_add(caches.saturating_sub(share)) < bound
        };
        if room(
            caches.saturating_add(kept_caches),
            applications.saturating_add(kept_applications),
        ) {
            Ok(())
        } else if room(caches, applications) {
            Err(RegisterError::RetractionsOwed)
        } else {
            Err(RegisterError::TableFull)
        }
    }

    /// What counts under `quota` in `table`, the entities' or the write filters': the rows that
    /// stand, each under the quota its own facts name, and the slots kept past rows that went
    /// until their retractions are told. The one count every kind's bound is judged by.
    fn counted_under(&self, table: ToldTable, quota: Quota) -> (usize, usize) {
        let held = if table == ToldTable::Filters {
            self.kept_write_filter_rows()
                .filter(|(_, row)| Quota::of_filter(row.plane, row.owner) == quota)
                .count()
        } else {
            self.entity_rows()
                .filter(|(_, row)| Quota::of_entity(row.callback.kind(), row.history) == quota)
                .count()
        };
        (held, self.kept_under(table, quota))
    }

    /// The rows the session's open kept for the queryables of history caches, the share of them
    /// the caches take now and the caches' queryables declared.
    pub fn history_queryables(&self) -> HistoryQueryables {
        let (reserved, share) = self.subscriber_bounds.history();
        HistoryQueryables {
            reserved,
            share,
            declared: self
                .counted_under(ToldTable::Entities, Quota::HistoryQueryables)
                .0,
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
        self.subscriber_bounds.share(share);
        Ok(())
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
        usable: impl KeyIdRule,
    ) -> Result<KeyexprDeclared, RegisterError> {
        self.declare_keyexpr_on(key, RowLinks::ANY, apart, usable)
    }

    /// [`Self::declare_keyexpr_where`] told to the links of `links` alone: the declaration the
    /// session made already of `key` on the same links is held once more, and a declaration of the
    /// key on other links, or on none, is not taken for it. So a declaration on a set is never
    /// taken for one on every link, which would name the key by an id the links outside the set
    /// were never told. Judged whole before anything is kept ([`Self::judge_keyexpr`]).
    #[inline(never)]
    pub fn declare_keyexpr_on(
        &mut self,
        key: &str,
        links: RowLinks,
        apart: bool,
        usable: impl KeyIdRule,
    ) -> Result<KeyexprDeclared, RegisterError> {
        match self.judge_keyexpr(key, links, apart, usable, false)? {
            KeyJudged::Again { found, id, revive } => Ok(self.hold_again(found, id, revive)),
            KeyJudged::New(new) => {
                let lend = self.keyexprs_lend();
                let (_, keyexprs, next_expr) = self.split();
                Ok(place_keyexpr::<P>(keyexprs, lend, new, next_expr)
                    .map_err(|(why, _)| why)?
                    .put()
                    .0)
            }
        }
    }

    /// Judge a declaration of `key` on `links` under an id `usable` admits, as
    /// [`Self::declare_keyexpr_on`] declares it, changing nothing: the session's declaration of it
    /// on the same links, to hold once more (revived where it was retired), or a new one, its row
    /// made, its key kept and its id minted but not spent. A full table refuses it, unless
    /// `evicts` and a retired declaration the session keeps for the peers until its close can
    /// make room, which the new one's place evicts ([`place_keyexpr`]).
    fn judge_keyexpr(
        &self,
        key: &str,
        links: RowLinks,
        apart: bool,
        usable: impl KeyIdRule,
        evicts: bool,
    ) -> Result<KeyJudged<P>, RegisterError> {
        // Find, then make: the key the text is kept as already is looked up, taking no room, and
        // the declaration found by it; a key is made only once the table has room for its row, so
        // a refusal is counted where the caller is refused for it alone.
        let lookup = KeyMaker::lookup(&self.keys, key);
        let found = if apart || lookup.held_by_none() {
            None
        } else {
            self.keyexpr_rows()
                .find(|(_, row)| lookup.holds(&row.key) && row.links() == links)
        };
        if let Some((handle, row)) = found {
            let again = |revive| KeyJudged::Again {
                found: FoundDeclaration::of(handle, row.head.count()),
                id: row.id(),
                revive,
            };
            match (row.stage, row.head.count().holdable(handle)) {
                // A retired declaration of the key is the peers' still, under its id: held again,
                // it is told nothing.
                (KeyexprStage::Retired, _) => return Ok(again(true)),
                (_, Ok(())) => return Ok(again(false)),
                (_, Err(RowHoldRefused::Full)) => return Err(RegisterError::TableFull),
                // A count that holds none even so takes no hold, so the key is declared apart.
                (_, Err(RowHoldRefused::Released)) => {}
            }
        }
        let full = self.keyexprs.is_full();
        let evict = match self.table_room(ToldTable::Keyexprs, full) {
            Err(RegisterError::TableFull) if evicts => Some(
                self.keyexpr_rows()
                    .find(|(_, row)| row.stage == KeyexprStage::Retired)
                    .map(|(handle, _)| handle)
                    .ok_or(RegisterError::TableFull)?,
            ),
            room => room.map(|()| None)?,
        };
        // A key longer than its row can state is refused as one longer than a row keeps.
        let key_len =
            <P::KeyLen as KeyLength>::of(key.len()).ok_or(RegisterError::KeyexprTooLong)?;
        let kept = KeyMaker::key_found(&self.keys, lookup).map_err(unkept)?;
        let id = self.peek_expr(usable).ok_or(RegisterError::IdsExhausted)?;
        Ok(KeyJudged::New(NewKeyexpr {
            key: kept,
            key_len,
            links,
            table: self.address(),
            stage: self.keyexpr_rules.made(),
            id,
            evict,
        }))
    }

    /// Hold the declaration `found`, numbered `id`, once more, as a judgement found it
    /// ([`KeyJudged::Again`]): revived from `Retired` with its first hold where `revive`, which
    /// the peers hold still under its id, else one more hold, for which the judgement found room.
    // Out of line: the same three declarations of a key hold one again by it.
    #[inline(never)]
    fn hold_again(&mut self, found: FoundDeclaration, id: ExprId, revive: bool) -> KeyexprDeclared {
        let handle = found.handle;
        if revive {
            if let Some(row) = self.keyexpr_mut(handle) {
                row.stage = KeyexprStage::OnWire;
                row.head.count().first_hold(handle);
            }
        } else {
            // SAFETY: found under the same take of the lock as this hold.
            let held = unsafe { found.count() }.hold(handle);
            debug_assert_eq!(held, Ok(()), "room was found at the judgement");
        }
        KeyexprDeclared {
            handle,
            id,
            new: false,
            count: found.count.as_ptr() as usize,
        }
    }

    /// Let go of one hold of the declaration `handle` names, the one exit of every hold: what its
    /// retraction is told by ([`KeyexprGone`]) when that was the last and the row went, the
    /// retraction owed to the faces it was told to. A told declaration whose last hold goes
    /// [`KeyGoes::AsRuled`] where the session's `declared-key-retire` or a begun close keeps it
    /// stays, `Retired`, and nothing is answered.
    // Out of line: a holder's release, a release on a session a step ended and a key a client's
    // one link refused each inlined it, the table's lookup of its row with it.
    #[inline(never)]
    pub fn let_go_of_keyexpr(
        &mut self,
        handle: KeyexprHandle,
        goes: KeyGoes,
    ) -> Option<KeyexprGone> {
        let retires = goes == KeyGoes::AsRuled && self.keyexpr_rules.retires();
        let gone = release_keyexpr::<P>(self.keyexprs_mut(), handle, retires)?;
        self.owe_keyexpr_retraction(&gone);
        Some(gone)
    }

    /// The key expression declaration `gone` went: its retraction is owed to the faces it was
    /// told to ([`Self::owe_retraction`]).
    fn owe_keyexpr_retraction(&mut self, gone: &KeyexprGone) {
        self.owe_retraction(
            DeclaredRow::of(gone.handle),
            EntityId::from(gone.id),
            Quota::Table,
        );
    }

    /// Rule the session's declarations by its policies, `policy`, at its open, before anything is
    /// declared: their life on the wire ([`KeyexprStage`]), what each declaration of the
    /// session's own is asked and refused ([`SessionTables::declare`]), and which reply of a key
    /// its gets keep of a tie ([`Self::admit_reply`]). The tables read each policy as `policy`
    /// holds it, a copy of no other form.
    pub fn rule(&mut self, policy: &SessionPolicy) {
        self.keyexpr_rules = KeyexprRules::of(policy, self.keyexpr_rules.close_begun);
        self.declare_rules = own_key::DeclareRules::of(policy);
        self.consolidation_tie = Bound::inside(policy.consolidation_tie());
    }

    /// State whether the session's undeclarations from here on are its close's, `begun`, or,
    /// with `false`, that a close stopped and left the session open. While begun, a told
    /// declaration whose last holder goes stays `Retired` and nothing is answered to retract, as
    /// under `declared-key-retire` `at-close`: upstream's close takes the session's way to its
    /// peers before it lets go of any declaration, so no key's retraction goes
    /// (`zenoh/src/api/session.rs` @ `let primitives = zwrite!(self.0.state).primitives.take();`).
    /// A declaration kept so stays one under its id after a close that stopped.
    pub fn begin_close_undeclarations(&mut self, begun: bool) {
        self.keyexpr_rules.close_begun = begun;
    }

    /// Move the declaration `declared` names from `Local` to `OnWire`, as the first entity named
    /// on it does: its row, for the caller to tell the peers before the entity; `None` for one
    /// told already, and for none.
    // Out of line: the declaration moves two keys to the wire, and inlined each move laid out the
    // table's lookup of its row again.
    #[inline(never)]
    pub fn tell_keyexpr(&mut self, declared: KeyexprRef) -> Option<KeyexprHandle> {
        let (handle, stage) = self
            .keyexpr_row_at(declared)
            .map(|(handle, row)| (handle, row.stage))?;
        if stage != KeyexprStage::Local {
            return None;
        }
        self.keyexpr_mut(handle)?.stage = KeyexprStage::OnWire;
        Some(handle)
    }

    /// Hold the declaration in row `handle` `Local` again, as it was before
    /// [`Self::tell_keyexpr`] moved it, when no peer could be told it ([`Going::Untold`]).
    fn untell_keyexpr(&mut self, handle: KeyexprHandle) {
        if let Some(row) = self.keyexpr_mut(handle) {
            if row.stage == KeyexprStage::OnWire {
                row.stage = KeyexprStage::Local;
            }
        }
    }

    /// The key of the declaration `count` counts, read at its row with no lock of the session:
    /// the head the count leads lies in its row beside the key, which no one writes while the row
    /// stands, and a counted hold keeps the row standing where it is.
    ///
    /// # Safety
    /// `count` is the count of a row of tables of this policy `P`, and a hold counted there is
    /// not given back, nor the tables let go of, while the key is read.
    pub unsafe fn key_held<'c>(count: &KeyexprCount) -> &'c str {
        let head = core::ptr::from_ref(count).cast::<u8>();
        // SAFETY: the caller's: the count is the first field of a `repr(C)` head, the `head` of a
        // row of `P`, read as the facts are read over the head (`KeyexprCount::facts`).
        let row = unsafe {
            &*head
                .sub(core::mem::offset_of!(KeyexprRow<P::Key, P::KeyLen>, head))
                .cast::<KeyexprRow<P::Key, P::KeyLen>>()
        };
        row.key()
    }

    /// Take one more hold of the declaration `handle` names, for a holder of it that is copied,
    /// with nothing on the wire: `false`, changing nothing, when it names no row now or the row
    /// holds as many as its count holds.
    pub fn retain_keyexpr(&self, handle: KeyexprHandle) -> bool {
        self.keyexpr(handle)
            .is_some_and(|row| row.head.count().hold(handle).is_ok())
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

    /// Retract the declaration `handle` names whatever holds it: its id when the peers were told
    /// it, for its retraction to go on the wire. An entity that named its key by it names it whole from here on
    /// ([`Self::wire_of`]).
    pub fn retract_keyexpr(&mut self, handle: KeyexprHandle) -> Option<ExprId> {
        let entry = self.keyexprs_mut().into_entry(handle)?;
        let row = entry.get()?;
        let id = row.told().then_some(row.id());
        // Its count goes to none first: a holder at the row's address takes no more hold of it and
        // gives its own back to the table, which finds the row gone.
        row.head.count().retract(handle);
        let _ = entry.discard();
        if let Some(id) = id {
            self.owe_retraction(DeclaredRow::of(handle), EntityId::from(id), Quota::Table);
        }
        id
    }

    /// Retract every declaration's count at the session's close, each row left where it lies: a
    /// holder that copies its hold from here on takes none ([`RowHoldRefused::Released`] at the
    /// row's address), and one that gives its own back finds no count to take it from, so a hold
    /// kept past the close is judged by its row's word alone, with no reach of the session. The
    /// rows are not removed: a holder past the close still reads its count where it was.
    pub fn close_keyexpr_counts(&self) {
        for (handle, row) in self.keyexpr_rows() {
            row.head.count().retract(handle);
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
    fn keyexpr_row_at(&self, declared: KeyexprRef) -> FoundKeyexpr<'_, P::Key, P::KeyLen> {
        if declared.id == 0 {
            return None;
        }
        let kept = declared.row.and_then(|row| {
            let kept = self.keyexpr(row)?;
            (kept.id() == declared.id).then_some((row, kept))
        });
        kept.or_else(|| keyexpr_row_by_id(self.keyexprs(), declared.id))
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
        keyexpr_row_by_id(self.keyexprs(), id).map(|(handle, _)| handle)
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

    /// The next key expression id: from 1, past any still declared, any `usable` refuses and any
    /// of the build's table, which every node holds declared already; `None` when every id is one
    /// of those.
    fn peek_expr(&self, usable: impl KeyIdRule) -> Option<ExprId> {
        let mut next = self.next_expr;
        for _ in 0..=usize::from(ExprId::MAX) {
            let id = next.max(1);
            next = id.wrapping_add(1);
            #[cfg(feature = "static-key-ids")]
            if crate::static_key_ids::BUILT.slot_of_id(id).is_some() {
                continue;
            }
            if usable.admits(id) && keyexpr_row_by_id(self.keyexprs(), id).is_none() {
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

    /// The key `key` names as the session sends it, told as `telling` says: its whole text, named
    /// on the wire by the declaration its row names it by so ([`EntityKey::told_by`]) while that
    /// declaration stands and the peers were told it ([`KeyexprRow::told`]), and whole otherwise
    /// ([`Self::wire_of`]). `None` for an empty key, which no row keeps.
    pub fn named<'k>(&self, key: &'k EntityKey<P::Key>, telling: Telling) -> Option<NamedKey<'k>> {
        let whole = text(&key.key);
        let declared = key
            .told_by(telling)
            .and_then(|prefix| self.keyexpr(prefix))
            .filter(|row| row.told())
            .and_then(|row| Some(Prefix::of(MappedId::new(row.id())?, text(&row.key))));
        let named = NamedKey::under_or_whole(whole, declared)?;
        #[cfg(all(feature = "outbound-key-canon", feature = "storage-profile"))]
        if key.proven {
            return Some(named.proven());
        }
        Some(named)
    }

    /// `key`, which the program names by the declaration the wire calls `id` (`0` for none), as
    /// the session sends it: named by that declaration while it stands, begins the key and the
    /// peers were told it ([`KeyexprRow::told`]), and whole otherwise: the one reading of a
    /// put's, a delete's and a get's key, so a key no entity named yet goes whole. `None` for an
    /// empty key.
    pub fn named_by<'k>(&self, key: &'k str, id: ExprId) -> Option<NamedKey<'k>> {
        self.named_at(key, KeyexprRef::by_id(id))
    }

    /// Whether the declaration `declared` names may name a key on the wire: it stands and the
    /// peers were told it ([`KeyexprRow::told`]). What a put, a delete and a get ask of the
    /// declaration the program named their key by, whose key goes whole where it may not.
    pub fn names_on_wire(&self, declared: KeyexprRef) -> bool {
        self.keyexpr_row_at(declared)
            .is_some_and(|(_, row)| row.told())
    }

    /// [`Self::named_by`] for a holder that names the declaration with its row: read there while
    /// that row still holds the id ([`Self::keyexpr_at`]).
    pub fn named_at<'k>(&self, key: &'k str, declared: KeyexprRef) -> Option<NamedKey<'k>> {
        let prefix = MappedId::new(declared.id).and_then(|mapped| {
            let (_, row) = self
                .keyexpr_row_at(declared)
                .filter(|(_, row)| row.told())?;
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
    /// [`SubscriberPlace::write_listener`] with `facts`.
    // Out of line: measured smaller apart from the engine's caller, as the declaration was, and
    // every kind's declaration is this one call.
    #[inline(never)]
    fn admit_listener(
        &mut self,
        key: &str,
        form: KeyForm,
        facts: RowFacts,
    ) -> Result<SubscriberPlace<'_, F, P>, RegisterError> {
        let room = self.entity_room(facts.kind, facts.history);
        let found = self.find_declarations(key, form, None);
        let lend = self.subscribers_lend();
        self.split()
            .0
            .admit_listener(room, lend, key, form, found, facts)
    }

    /// The declarations an entity on `key` names as `form` asks, `apart` found as one no longer
    /// declared ([`find_declarations`]).
    fn find_declarations(
        &self,
        key: &str,
        form: KeyForm,
        apart: Option<KeyexprHandle>,
    ) -> [Option<FoundDeclaration>; 2] {
        find_declarations::<P>(
            self.keyexprs.lend_ref(self.keyexprs_lend()),
            key,
            form,
            apart,
        )
    }

    /// The tables apart: what an entity's row is written with, the declarations of keys, and the
    /// id the next declaration of a key is minted from, so a declaration holds its row's place
    /// beside the place of its own key's declaration ([`Self::declare`]).
    fn split(&mut self) -> (EntityParts<'_, F, P>, &mut Keyexprs<P>, &mut ExprId) {
        let Self {
            keys,
            next_entity,
            next_expr,
            subscriber_epoch,
            declared_epoch,
            filter_moves,
            published,
            plan_epoch,
            keyexprs,
            subscribers,
            write_filters,
            ..
        } = self;
        (
            EntityParts {
                keys,
                next_entity,
                subscribers,
                write_filters,
                plan_epoch,
                subscriber_epoch,
                declared_epoch,
                filter_moves,
                published,
            },
            keyexprs,
            next_expr,
        )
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
            Ok(place) => Ok(place.put(callback)),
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
            // Tables that keep no token have no room for one.
            EntityAsk::Listener(ListenerAsk { facts, callback }) => match callback
                .into_listener(|()| <F::LivelinessPresence as Presence>::uncalled().ok_or(()))
            {
                Ok(callback) => (facts, callback),
                Err(_) => return Err(Refused::new(RegisterError::TableFull, TakenRow::Token)),
            },
            #[cfg(feature = "declaration-aggregation")]
            EntityAsk::Aggregate => (
                RowFacts::of_origin(ListenerKind::Aggregate, Locality::Any),
                Listener::Aggregate,
            ),
            EntityAsk::WriteFilter {
                plane,
                count_local,
                count_peers,
                ask,
                schema,
            } => {
                let filter = FilterAsk {
                    plane,
                    key,
                    count_local,
                    count_peers,
                    schema,
                    entity: 0,
                    #[cfg(feature = "alloc")]
                    plain: None,
                };
                return self
                    .put_entity_filter(
                        filter,
                        ask.map_or(FilterNumber::Spends(None), FilterNumber::Asks),
                        form,
                        links,
                    )
                    .map_err(|why| Refused::new(why, TakenRow::WriteFilter));
            }
        };
        let facts = RowFacts { links, ..facts };
        match self.admit_listener(key, form, facts) {
            Ok(place) => Ok(place.put_entity(callback)),
            Err(why) => Err(Refused::new(why, TakenRow::of_listener(callback))),
        }
    }

    /// The write filter `filter` put as an entity's ([`EntityAsk::WriteFilter`]), numbered as
    /// `number` says, by an id it spends where it asks no Interest, its key named by the
    /// declaration `form` names, whose hold is the caller's where the caller hands that one.
    fn put_entity_filter(
        &mut self,
        filter: FilterAsk<'_>,
        number: FilterNumber<'_>,
        form: KeyForm,
        links: RowLinks,
    ) -> Result<DeclaredEntity, RegisterError> {
        self.put_filter(
            filter,
            number,
            form.prefix.map(|prefix| OwnDeclaration {
                handle: prefix,
                handed: form.handed() == Some(prefix),
            }),
            FilterOwner::Entity,
            links,
        )
        .map(Declared::entity)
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
            #[cfg(feature = "declaration-aggregation")]
            untold: false,
        };
        match self.admit_listener(key, form, facts) {
            Ok(place) => Ok(place.write_listener(Listener::Queries(callback)).retag()),
            Err(why) => Err(Refused::new(why, callback)),
        }
    }

    /// Declare a liveliness token on `key`. A token calls nothing, so its refusal hands back
    /// nothing.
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
            Ok(place) => Ok(place.write_listener(Listener::Token(uncalled)).retag()),
            Err(why) => Err(Refused::new(why, ())),
        }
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
            #[cfg(feature = "declaration-aggregation")]
            untold: false,
        };
        match self.admit_listener(key, form, facts) {
            Ok(place) => Ok(place.write_listener(Listener::Tokens(callback)).retag()),
            Err(why) => Err(Refused::new(why, callback)),
        }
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
                .map_or(RowLinks::ANY, KeyexprRow::links),
            DeclaredTable::Interests => row
                .handle::<kind::WriteFilter>()
                .and_then(|handle| self.kept_write_filter(handle))
                .map_or(RowLinks::ANY, WriteFilterRow::links),
            _ => self
                .entity_row(row)
                .map_or(RowLinks::ANY, |found| found.links),
        }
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

    /// The words of the entity whose word is `word` ([`Self::row_of_entity_word`]) in the row the
    /// session's close kept for its key ([`Going::Closed`]) and took the callback of: what a
    /// handle's accessor reads past the close, where they lie until the handle's undeclaration
    /// lets the row go ([`Self::release_closed`]). `None` for a word of no row the close kept, a
    /// standing row's among them.
    #[cfg(feature = "carries-zenoh-session-rules")]
    pub fn closed_entity_key_loan(
        &self,
        word: u64,
    ) -> Option<core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>> {
        let (_, found) = self.kept_row(word)?;
        found.callback.closed().then(|| found.loan.words())
    }

    /// Let go of the row the session's close kept for its key ([`Going::Closed`]) whose entity's
    /// word is `word`, at its handle's undeclaration: the row leaves its slot, its key let go of
    /// here, under the lock the tables are held by, and what is left of its callback handed back
    /// to drop where no lock is held. A call of it that still runs keeps it until that call ends.
    /// `None` for a word of no row the close kept.
    #[cfg(feature = "carries-zenoh-session-rules")]
    pub fn release_closed(&mut self, word: u64) -> Option<TakenRow<F>> {
        let (row, _) = self.kept_row(word)?;
        self.release_entity(row)
    }

    /// The row the session's close kept ([`Going::Closed`]) whose entity's word is `word`, at the
    /// word's whole generation, with what it keeps: retired, held in its slot, named by the table
    /// of a kind the close keeps. Its callback is taken by the close, or by the last of its calls
    /// that still ran at the close as that call ends.
    #[cfg(feature = "carries-zenoh-session-rules")]
    fn kept_row(&self, word: u64) -> Option<(DeclaredRow, &Subscriber<F, P>)> {
        let (row, generation) = DeclaredRow::in_word(word)?;
        row.table.listener().filter(|kind| kept_at_close(*kind))?;
        let handle = SubscriberHandle::from_bits(row.row)?;
        let entities = self.subscribers();
        if entities.slots().retired_generation(handle.place()) != Some(generation) {
            return None;
        }
        entities.retired(handle).map(|found| (row, found))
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
        self.entity_over(words)
            .map(|(handle, found)| entity_named::<F, P>(handle, found))
    }

    /// The first row of the one table of entities that stands, in its slots' order, named by its
    /// kind's table as its declaration named it: what a walk of every entity, the session's
    /// close, takes next. A row named by another kind's table is found by none of the lookups
    /// that read its kind, [`Self::join_entity`] among them, so no wait would join its calls.
    /// `None` once no row stands; a row retired while a call of it runs stands no more.
    pub fn first_entity(&self) -> Option<DeclaredRow> {
        self.entity_rows()
            .next()
            .map(|(handle, found)| entity_named::<F, P>(handle, found))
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
        (found.key_loan() == words).then_some((handle, found))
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

    /// Undeclare the row `row` names, of any table of the session's declarations: the one body of
    /// a row's going, an undeclaration's, the session's close's and a declaration's taken back
    /// whole ([`Going::Untold`]) alike. A key expression declaration's row is given back one hold. An
    /// entity's row leaves every lookup now and no call of it begins; a matching listener declared
    /// on a key takes the filter it owns with it. When a call of its callback runs
    /// ([`Self::begin_entity`]) no callback is handed back here: the call that ends last lets the
    /// row go ([`Self::release_entity`]), so the undeclaring caller returns only once
    /// [`Self::holds_row`] is false, after the last call has returned and the row, with its
    /// callback, was dropped (P11). A write filter's row goes once no matching listener is declared
    /// on it. Each key expression declaration let go of last owes its retraction to the faces it
    /// was told to, and so does each Interest that ended; the entity's is named as the caller
    /// settles what is answered ([`Self::settle`]). `None` for a row that stands in no slot, for
    /// a row of another kind than its table's name says, whose retraction would be told as the
    /// wrong kind's, and for a row a call runs on whose pins are at their count's end, which stands.
    // Out of line: the engine's one undeclaration and its take-back of a declaration share it.
    #[inline(never)]
    pub fn undeclare(
        &mut self,
        row: DeclaredRow,
        going: Going<'_>,
    ) -> Option<Undone<TakenRow<F>, P::Key>> {
        // The declarations of keys moved to the wire with a row told to no one are held `Local`
        // again first, so their going, which the row's may be, retracts nothing.
        let tell = match going {
            Going::Told => true,
            Going::Untold(untold) => {
                for handle in untold.iter().flatten() {
                    self.untell_keyexpr(*handle);
                }
                false
            }
            #[cfg(feature = "carries-zenoh-session-rules")]
            Going::Closed => false,
        };
        #[cfg(feature = "carries-zenoh-session-rules")]
        let keeps = going == Going::Closed;
        #[cfg(not(feature = "carries-zenoh-session-rules"))]
        let keeps = false;
        let mut gone = RowGone::nothing();
        let mut holds = (None, None);
        // The write filter that goes: the row's own, or the one a matching listener owns, which
        // holds no declaration of its key.
        let mut filter = None;
        match row.table {
            DeclaredTable::Keyexprs => holds.0 = Some(KeyexprHandle::from_bits(row.row)?),
            DeclaredTable::Interests => {
                let handle = WriteFilterHandle::from_bits(row.row)?;
                if let Some(listener) = self.listener_on(handle) {
                    return Some(Undone::Watched(listener));
                }
                holds.0 = self.kept_write_filter(handle)?.own;
                filter = Some(handle);
            }
            _ => (holds, filter) = self.end_entity(row, tell, keeps, &mut gone)?,
        }
        if let Some(filter) = filter {
            gone.interest = self.end_filter(filter);
        }
        for (held, key) in [holds.0, holds.1].into_iter().zip(&mut gone.keys) {
            if let Some(held) = held {
                *key = self.let_go_of_keyexpr(held, KeyGoes::AsRuled);
            }
        }
        Some(Undone::Gone(gone))
    }

    /// The entity's step of [`Self::undeclare`]: its row, read in one look, retired and taken out
    /// of its slot, what the caller drops and what its retraction is told by written into `gone`,
    /// and its hold of each declaration its key names ([`EntityKey::holds`]) handed to the caller,
    /// with the write filter a matching listener owns, which goes with it.
    /// The row's key goes to the retraction: moved out of a row that leaves its slot now, held once
    /// more for one a call of which runs, which keeps its key in its slot until that call ends.
    /// A row the close keeps (`keeps`, [`Going::Closed`]) is pinned once more, so it keeps its
    /// slot, its key and its holds past its calls, and hands only its callback, taken now where no
    /// call of it runs, else once the last one ended.
    fn end_entity(
        &mut self,
        row: DeclaredRow,
        tell: bool,
        keeps: bool,
        gone: &mut RowGone<TakenRow<F>, P::Key>,
    ) -> Option<(HeldKeyexprs, Option<WriteFilterHandle>)> {
        let kind = row.table.listener()?;
        let keeps = keeps && kept_at_close(kind);
        // A kind the tables keep no row of names none, read before the table is.
        if !Self::keeps(kind) {
            return None;
        }
        let handle = SubscriberHandle::from_bits(row.row)?;
        let entities = self.subscribers_lend();
        let found = self
            .subscribers
            .get_in(entities, handle)
            .filter(|found| found.callback.kind() == kind)?;
        let (id, links, origin) = (found.id, found.links, found.origin.get());
        let quota = Quota::of_entity(kind, found.history);
        let holds = found.key.holds();
        let listens = listener_of::<F, P>(found).map(|on| (on.filter, on.owns_filter()));
        // Read while the row's holds stand: a declaration it holds last still names the key now.
        let (wire, names) = retraction_names::<P>(self.keyexprs(), &found.key);
        // A reader apart from the tables reads a subscriber's row until it is told the row goes,
        // so it is told before the row is retired or leaves its slot.
        let told = (<F::Published<Subscriber<F, P>> as RowsPublished<_>>::TOLD
            && kind == ListenerKind::Samples)
            .then(|| core::ptr::NonNull::from(found));
        if told.is_some() {
            self.published.withdrawn(handle.place());
        }
        let idle = found.callback.retire();
        let kept = (!idle && !keeps).then(|| found.key.key.clone());
        let mut table = self.subscribers.lend(entities);
        // A row a call of which runs is kept, retired, for the call that ends last to let go of;
        // a row the close keeps holds one pin more, given back at its handle's undeclaration.
        if ![!idle, keeps]
            .into_iter()
            .filter(|pinned| *pinned)
            .all(|_| table.pin(handle).is_some())
        {
            // Refused, the row stands where it was read: it is told again, so no reader misses it.
            if let Some(row) = told {
                self.published.written(handle.place(), row);
            }
            return None;
        }
        #[cfg(feature = "carries-zenoh-session-rules")]
        if keeps && idle {
            gone.taken = table
                .get_mut(handle)
                .map(|row| TakenRow::of_listener(row.callback.close()));
        }
        let key = match table.remove(handle)? {
            Removal::Taken(row) => {
                gone.taken = Some(TakenRow::of_listener(row.callback.into_callback()));
                Some(row.key.key)
            }
            Removal::AfterCalls => kept,
        };
        gone.id = id;
        gone.links = links;
        // One that took the session's own traffic alone was told to no peer.
        gone.tells = tell && origin.allows_remote();
        gone.facts = key.map(|key| Retracting {
            kind,
            origin,
            wire,
            // A liveliness subscriber's retraction is its Interest's Final, which names no key.
            names: names.filter(|_| kind != ListenerKind::Tokens),
            key,
        });
        // Owed before the retractions of the declarations its key was named by, which the caller
        // lets go of after.
        self.owe_retraction(row, id, quota);
        self.subscriber_epoch = self.subscriber_epoch.wrapping_add(1);
        self.declared_epoch = self.declared_epoch.wrapping_add(1);
        move_plans::<P>(&mut self.plan_epoch);
        // A listener is counted on its filter's row.
        if let Some(row) = listens.and_then(|(filter, _)| self.kept_write_filter_mut(filter)) {
            row.listeners = row.listeners.saturating_sub(1);
        }
        let owned = listens.and_then(|(filter, owned)| owned.then_some(filter));
        // A row the close keeps holds its declarations on, as its loan names them.
        Some((if keeps { (None, None) } else { holds }, owned))
    }

    /// Settle what [`Self::undeclare`] answered of the row `row` named, once the caller told the
    /// destinations the told sets keep no mark of: the entity's retraction owed to the faces it
    /// was told to, named by the facts its row handed as it went, and what the caller lets go of
    /// after the lock handed back. The facts hold one of the session's keys, let go of here,
    /// under the lock the tables are held by.
    pub fn settle(
        &mut self,
        row: DeclaredRow,
        gone: RowGone<TakenRow<F>, P::Key>,
    ) -> Option<TakenRow<F>> {
        // A write filter's retraction, its Interest's Final, was owed as its row went.
        if Self::TOLD_KEPT && row.table != DeclaredTable::Interests {
            self.name_retraction(row, gone.facts);
        }
        gone.taken
    }

    /// End the write filter `filter`, of which no matching listener is left: its row dropped
    /// where it lies, its hold of the declaration its key is named by the caller's to let go of,
    /// and the retraction of its Interest owed.
    fn end_filter(&mut self, filter: WriteFilterHandle) -> Option<InterestEnded> {
        let (ended, quota) = {
            let row = self.kept_write_filter(filter)?;
            let interest = match row.named {
                FilterName::Asks(held) => Some(held.id),
                FilterName::Names(_) | FilterName::Spent(_) | FilterName::Quiet => None,
            };
            let ended = InterestEnded {
                filter,
                interest,
                asked_groups: row.group_ask_id(),
                links: row.links(),
            };
            (ended, Quota::of_filter(row.plane, row.owner))
        };
        // Its key is the arena's and its drop no program's, so it goes where it lies, with no copy
        // of the row moved out to be dropped by the caller under the same lock.
        self.kept_write_filters_mut()?.discard(filter)?;
        if let Some(interest) = ended.interest {
            self.owe_retraction(DeclaredRow::of(filter), interest, quota);
        }
        self.declared_epoch = self.declared_epoch.wrapping_add(1);
        self.filter_moves.moved();
        Some(ended)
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
                complete: found.complete.get(),
            },
            ListenerKind::Token => GroupDeclaration::Token,
            #[cfg(feature = "declaration-aggregation")]
            ListenerKind::Aggregate => GroupDeclaration::Subscriber,
            ListenerKind::Tokens | ListenerKind::Matching => return None,
        };
        Some(EntityDeclaration {
            id: found.id,
            key: &found.key,
            origin: found.origin.get(),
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
    /// the table they all share: the filters of its owner it holds, with the slots kept past those
    /// that went until their Interests' ends are told, are fewer than the bound. An entity's are
    /// counted by their plane's kind, a key listener's all together.
    fn plane_room(&self, plane: Plane, owner: FilterOwner) -> Result<(), RegisterError> {
        let (held, kept) = self.counted_under(ToldTable::Filters, Quota::of_filter(plane, owner));
        quota_room(held, kept, self.plane_bounds.of_filter(plane, owner))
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

    /// Declare the write filter of the aggregate `key` of the session's `aggregation/publishers`,
    /// holding the one Interest about the subscribers that every publisher the aggregate includes
    /// shares, named as `ask` says: told and ended as an entity's filter is, held to the
    /// aggregates' bound, counting nothing of the session's own and asking no group. The
    /// publishers under it declare filters that ask nothing and judge by their own keys.
    #[cfg(feature = "declaration-aggregation")]
    pub fn declare_aggregate_filter(
        &mut self,
        key: &str,
        ask: InterestName<'_>,
    ) -> Result<DeclaredEntity, RegisterError> {
        let filter = FilterAsk {
            plane: Plane::Subscribers,
            key,
            count_local: false,
            count_peers: true,
            schema: None,
            entity: 0,
            #[cfg(feature = "alloc")]
            plain: None,
        };
        self.put_filter(
            filter,
            FilterNumber::Asks(ask),
            None,
            FilterOwner::Aggregate,
            RowLinks::ANY,
        )
        .map(Declared::entity)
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
        // An entity declared here and a listener on a key count the peers: a listener that counts
        // none says so by its owner.
        let ask = FilterAsk {
            plane,
            key,
            count_local,
            count_peers: true,
            schema: None,
            entity: 0,
            #[cfg(feature = "alloc")]
            plain: None,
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
        self.filter_room(ask.plane, owner)?;
        // A filter's retraction is its Interest's Final, which names no key, and its row holds
        // the one declaration its key is named by: the caller's own hold of it where the caller
        // hands it.
        let form = KeyForm {
            prefix: own.map(|own| own.handle),
            own: own.filter(|own| own.handed),
            retraction: Retraction::ById,
        };
        let found = self.find_declarations(ask.key, form, None);
        let lend = self.write_filters_lend();
        let place = self
            .split()
            .0
            .admit_filter(ask, number, form, found, owner, links, lend, 0)?;
        Ok(place.put())
    }

    /// Whether a write filter of `plane` for `owner` finds room: tables that keep no write
    /// filter have none, nor has an owner at its own bound, whatever room the table they share has
    /// left.
    fn filter_room(&self, plane: Plane, owner: FilterOwner) -> Result<(), RegisterError> {
        let Some(full) = self.write_filters_table().map(|table| table.is_full()) else {
            return Err(RegisterError::TableFull);
        };
        self.plane_room(plane, owner)?;
        self.table_room(ToldTable::Filters, full)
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
        if self.kept_write_filter(filter).is_none() {
            return Err(Refused::new(RegisterError::OwnerGone, callback));
        }
        self.attach_listener(MatchingRow::on(filter, callback))
    }

    /// Put `row` in the one table of entities, a row of the listeners' kind under their bound,
    /// counted on its filter's row: admitted as every kind is (`admit_listener`), on an empty
    /// key and numbered by no id, as no peer is told of it.
    fn attach_listener(
        &mut self,
        row: Matching<F>,
    ) -> Result<MatchingListenerHandle, Refused<F::Matching>> {
        let filter = row.filter;
        #[cfg(feature = "filter-listeners")]
        {
            let owed = self
                .kept_write_filter(filter)
                .map_or(0, WriteFilterRow::listeners_owed);
            if let Err(why) = self.listeners_fit(filter, 1, owed.saturating_sub(1)) {
                return Err(Refused::new(why, row.callback));
            }
        }
        // Tables that keep no write filter keep no listener of one.
        let row = match <F::FilterPresence as Presence>::called(row) {
            Ok(row) => row,
            Err(row) => return Err(Refused::new(RegisterError::TableFull, row.callback)),
        };
        let facts = RowFacts::of_origin(ListenerKind::Matching, Locality::Any);
        let place = match self.admit_listener("", KeyForm::default(), facts) {
            Ok(place) => place,
            Err(why) => {
                let row = <F::FilterPresence as Presence>::take_called(row);
                return Err(Refused::new(why, row.callback));
            }
        };
        let declared = place.write_listener(Listener::Matching(row));
        if let Some(row) = self.kept_write_filter_mut(filter) {
            row.listeners = row.listeners.saturating_add(1);
        }
        Ok(declared.handle.tag())
    }

    /// Declare a matching listener `on` a write filter or a key, its callback `callback`: the one
    /// declaration of every matching listener. One on a filter reads the filter's kind, key and
    /// Interest and goes with it, asking the peers nothing of its own
    /// ([`Self::declare_matching_listener`]). One on a key owns a filter of its own, whose
    /// Interest names `key` whole ([`InterestName::whole`]) where it counts the peers, and which
    /// asks nothing and takes no id where it counts the session's own entities alone, as zenoh's
    /// status of an entity that sends to its own session alone reads that session's subscribers
    /// and queryables (`zenoh/src/api/session.rs` @ `fn matching_status_local(`). Either starts
    /// as not matching: the first [`Self::next_matching_change`] tells it otherwise where it
    /// matches. Refused, the callback handed back and nothing held, where its table or the key
    /// listeners' filters have no room, the key arena none for its key, or no id is left for its
    /// Interest; a build that keeps no filter of a listener on a key (`key-matching-listener`)
    /// has no room for one.
    pub fn declare_matching(
        &mut self,
        on: MatchingOn<'_>,
        callback: F::Matching,
    ) -> Result<Watching<kind::MatchingListener>, Refused<F::Matching>> {
        match on {
            MatchingOn::Filter(filter) => {
                self.declare_matching_listener(filter, callback)
                    .map(|handle| Watching {
                        handle,
                        interest: None,
                    })
            }
            #[cfg(feature = "key-matching-listener")]
            MatchingOn::Key {
                plane,
                key,
                count_local,
                peers,
            } => self.declare_key_listener(plane, key, count_local, peers, callback),
            #[cfg(not(feature = "key-matching-listener"))]
            MatchingOn::Key { .. } => Err(Refused::new(RegisterError::TableFull, callback)),
        }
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
        if let Err(why) = self.entity_room(ListenerKind::Matching, false) {
            return Err(Refused::new(why, callback));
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
                let _ = self.end_filter(filter.handle);
                Err(refused)
            }
        }
    }

    /// A matching listener declared on the write filter `filter`, the first the one table of
    /// entities holds; none for a filter whose row counts none, or that the tables do not hold.
    // Out of line: the walk of the listeners, apart from the undeclaration of a filter none is on.
    #[inline(never)]
    pub fn listener_on(&self, filter: WriteFilterHandle) -> Option<MatchingListenerHandle> {
        if self.kept_write_filter(filter)?.listeners == 0 {
            return None;
        }
        self.matching_listeners()
            .iter()
            .find(|(_, row)| row.filter == filter)
            .map(|(handle, _)| handle)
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
    pub fn local_declares(&self, plane: Plane, key: &str) -> bool {
        self.own_reach(plane, key, true)
    }

    /// Whether the session's own entities of `plane` reach `key`, whatever their origin, as
    /// zenoh's matching status counts its own session's (`zenoh/src/api/session.rs` @
    /// `fn matching_status_local(`): a subscriber whose key meets `key`, a queryable as
    /// `answers` reads it. [`Self::local_declares`] counts only those that hear what the
    /// session itself sends, which is what a write reads to know whether it is delivered.
    #[cfg(feature = "key-matching-listener")]
    pub fn local_matches(&self, plane: Plane, key: &str) -> bool {
        self.own_reach(plane, key, false)
    }

    /// Whether an entity of the session's own of `plane`'s kind reaches `key`: of those that
    /// hear what the session itself sends alone where `local_only`.
    // Out of line, and one scan of the one table of entities for both planes, the plane's kind
    // read off each row: a write filter's answer, the matching listeners' walk and the matching
    // status each read it, and each would carry a scan of its own for each kind.
    #[inline(never)]
    fn own_reach(&self, plane: Plane, key: &str, local_only: bool) -> bool {
        // Tables that keep no queryable walk none.
        if matches!(plane, Plane::Queryables { .. }) && !Self::QUERYABLE_ROWS {
            return false;
        }
        self.entity_rows().any(|(_, row)| {
            (!local_only || row.origin.get().allows_local())
                && match plane {
                    Plane::Subscribers => {
                        row.callback.samples().is_some()
                            && keyexpr_intersects(text(&row.key.key), key)
                    }
                    Plane::Queryables { complete_required } => {
                        row.callback.queries().is_some()
                            && answers(
                                text(&row.key.key),
                                row.complete.get(),
                                key,
                                complete_required,
                            )
                    }
                }
        })
    }

    /// Whether what `plane` counts on `key` is declared: by a peer, or with `count_local` by
    /// the session itself where the build carries its own delivery to `plane`'s entities
    /// (`CountsOwn`).
    pub fn matches(
        &self,
        plane: Plane,
        key: &str,
        count_local: bool,
        peers: &impl PeerDeclarations,
    ) -> bool {
        (CountsOwn::new(plane, count_local).get() && self.local_declares(plane, key))
            || peers.declares(plane, key)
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
            node.is_none() && row.count_local() && tables.local_declares(row.plane, key)
        };
        // A listener on a key reads what zenoh's matching status reads: the session's own
        // entities whatever their origin, and the peers' only where it counts them. An entity's
        // filter counts the peers' unless the entity sends to its own session alone.
        #[cfg(feature = "key-matching-listener")]
        let (local, asks_peers, on_key) = match row.owner {
            FilterOwner::KeyListener { peers: counted } => (
                row.count_local() && self.local_matches(row.plane, key),
                counted,
                true,
            ),
            FilterOwner::Entity => (entity_local(self), row.counts_peers(), false),
            #[cfg(feature = "declaration-aggregation")]
            FilterOwner::Aggregate => (false, true, false),
        };
        #[cfg(not(feature = "key-matching-listener"))]
        let (local, asks_peers, on_key) = (entity_local(self), row.counts_peers(), false);
        if local {
            return true;
        }
        if !asks_peers {
            return false;
        }
        Self::peers_answer(row, key, node.as_ref(), on_key, peers)
    }

    /// What the peers answer write filter `row` on `key`, addressed to `node` or to every node, by
    /// the rule of a matching status for a listener on a key (`on_key`): kept by the row until
    /// their tables change ([`PeerDeclarations::written`]).
    #[inline(always)]
    fn peers_answer(
        row: &WriteFilterRow<P::Key>,
        key: &str,
        node: Option<&SessionZid>,
        on_key: bool,
        peers: &impl PeerDeclarations,
    ) -> bool {
        let written = peers.written();
        match row.verdict.get() {
            Some((at, verdict)) if at == written => verdict,
            _ => {
                let verdict = match node {
                    Some(node) => peers.declares_at(row.plane, key, node.as_slice()),
                    // A listener on a key holds no write back, so it counts the peers by the
                    // rule of a matching status, which is not always where a write goes.
                    None if on_key => peers.matching_declares(row.plane, key),
                    None => peers.declares_asked(row.plane, key, row.asks_aggregated()),
                };
                row.verdict.set(Some((written, verdict)));
                verdict
            }
        }
    }

    /// Whether write filter `row` lets a write through by the reach its row keeps, and by each half
    /// of a reach whatever reach the row keeps: the session's own entities, where the session
    /// delivers to them (`own_delivered`) and the row is addressed to no node, and the peers. The
    /// halves are what a write that carries its own reach is judged by
    /// (`crate::filter_verdicts::FilterVerdicts::way`), so a write read before a change of its
    /// entity's reach and one read after are each judged by the reach they carry. A row that is
    /// no entity's holds no write back by a reach: both halves are its own answer. Each side is
    /// read once: the row's answer is made of the halves.
    pub fn write_filter_row_answer(
        &self,
        row: &WriteFilterRow<P::Key>,
        peers: &impl PeerDeclarations,
        own_delivered: bool,
    ) -> FilterAnswer {
        if !row.is_entitys() {
            let open = self.write_filter_row_open(row, peers);
            return FilterAnswer {
                by_row: open,
                own: open,
                peers: open,
            };
        }
        let key = text(&row.key);
        let node = row.node();
        let own = node.is_none()
            && CountsOwn::new(row.plane, own_delivered).get()
            && self.local_declares(row.plane, key);
        let peers = Self::peers_answer(row, key, node.as_ref(), false, peers);
        FilterAnswer {
            // The row's own count asks no more than the session delivers, so its half is the
            // reach's half where it asks it.
            by_row: (row.count_local() && own) || (row.counts_peers() && peers),
            own,
            peers,
        }
    }

    /// The verdict of write filter `row` as the session reads itself by `judging` and its peers by
    /// `peers`: whether it holds a write back, by the reach its row keeps and by each half of a
    /// reach ([`Self::write_filter_row_answer`]), and whether one of the session's own subscribers
    /// wants what its key carries. A filter no peer's declarations judge holds nothing back, nor
    /// does one addressed to no node while a filter of the session was left unasked.
    pub fn judge_filter(
        &self,
        row: &WriteFilterRow<P::Key>,
        judging: FilterJudging,
        peers: &impl PeerDeclarations,
    ) -> crate::filter_verdicts::RowVerdict {
        let own_delivered = match row.plane() {
            Plane::Subscribers => judging.own_subscribers,
            Plane::Queryables { .. } => judging.own_queryables,
        };
        let answer =
            (judging.judged && row.holds_writes() && (row.node().is_some() || !judging.unasked))
                .then(|| self.write_filter_row_answer(row, peers, own_delivered));
        crate::filter_verdicts::RowVerdict {
            holds_back: answer.is_some_and(|answer| !answer.by_row),
            wanted_here: judging.own_subscribers
                && crate::pubsub::LocalSubscribers::has_local_matching(self, row.key()),
            shut_own: answer.is_some_and(|answer| !answer.own),
            shut_peers: answer.is_some_and(|answer| !answer.peers),
        }
    }

    /// Change the reach of write filter `filter`'s entity (a publisher whose destination changed):
    /// from now on its answer and its listeners count the session's own entities where
    /// `count_local` says and the peers' declarations where `count_peers` says, as a filter
    /// declared with them would. The answer kept for the reach before is let go of, and so is the
    /// plain way, which was worked out from that reach. Whether the tables hold the filter; one
    /// they do not keeps nothing. The caller reads the listeners again
    /// ([`Self::next_matching_change`]) and writes the words a write reads.
    pub fn reach_write_filter(
        &self,
        filter: WriteFilterHandle,
        count_local: bool,
        count_peers: bool,
    ) -> bool {
        let Some(row) = self
            .kept_write_filters()
            .and_then(|filters| filters.get(filter))
        else {
            return false;
        };
        row.count_local.set(CountsOwn::new(row.plane, count_local));
        #[cfg(any(
            feature = "carries-local-subscriber",
            feature = "carries-local-queryable"
        ))]
        row.count_peers.set(count_peers);
        #[cfg(not(any(
            feature = "carries-local-subscriber",
            feature = "carries-local-queryable"
        )))]
        let _ = count_peers;
        #[cfg(feature = "alloc")]
        row.plain.set(None);
        #[cfg(all(feature = "alloc", feature = "codec-push"))]
        row.planned.set(false);
        true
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
        row.planned.set(false);
        true
    }

    /// Keep `bytes` zero bytes with write filter `filter`'s row for the ABI that declared its
    /// entity, taken where the session keeps its keys and given back as the row goes, and answer
    /// where they lie, at one address for as long as the row stands ([`WriteFilterRow::room`]). A
    /// row that keeps some already answers those, whatever is asked. Refused, keeping nothing, when
    /// the tables do not hold the filter ([`RegisterError::OwnerGone`]) or the session has no room
    /// for them ([`RegisterError::TableFull`]).
    #[cfg(feature = "filter-room")]
    pub fn keep_filter_room(
        &self,
        filter: WriteFilterHandle,
        bytes: usize,
    ) -> Result<core::ptr::NonNull<[u8]>, RegisterError> {
        let row = self
            .kept_write_filters()
            .and_then(|filters| filters.get(filter))
            .ok_or(RegisterError::OwnerGone)?;
        match row.room() {
            Some(at) => Ok(at),
            None => KeyMaker::room(&self.keys, bytes)
                .map(|room| row.room.keep(room))
                .map_err(unkept),
        }
    }

    /// Reserve `count` of the session's matching listeners for write filter `filter`, those
    /// declared on it already among them, in place of any reserved before: that many may be
    /// declared on it while it stands, whatever is declared on the others. One declared past them
    /// takes a place nothing is reserved of, as one on a filter with none reserved does; one that
    /// goes leaves its place to the filter again. Refused, reserving nothing, when the tables do
    /// not hold the filter ([`RegisterError::OwnerGone`]) or the listeners that stand and those
    /// reserved for the other filters leave too few under `MAX_MATCHING_LISTENERS`
    /// ([`RegisterError::TableFull`]).
    #[cfg(feature = "filter-listeners")]
    pub fn reserve_matching_listeners(
        &self,
        filter: WriteFilterHandle,
        count: u16,
    ) -> Result<(), RegisterError> {
        let row = self
            .kept_write_filter(filter)
            .ok_or(RegisterError::OwnerGone)?;
        self.listeners_fit(filter, 0, count.saturating_sub(row.listeners))?;
        row.reserved_listeners.set(count);
        Ok(())
    }

    /// Whether the bound of the matching listeners holds those that stand, `more` beside them,
    /// and those reserved and yet to be declared: `owed` for write filter `filter`, and each
    /// other filter's.
    #[cfg(feature = "filter-listeners")]
    fn listeners_fit(
        &self,
        filter: WriteFilterHandle,
        more: usize,
        owed: u16,
    ) -> Result<(), RegisterError> {
        if !Self::keeps(ListenerKind::Matching) {
            return Err(RegisterError::TableFull);
        }
        let stand = self
            .entity_rows()
            .filter(|(_, row)| row.callback.kind() == ListenerKind::Matching)
            .count();
        let others = self.kept_write_filters().map_or(0, |filters| {
            filters
                .iter()
                .filter(|(handle, _)| *handle != filter)
                .fold(0, |sum: usize, (_, row)| {
                    sum.saturating_add(usize::from(row.listeners_owed()))
                })
        });
        let needed = stand
            .saturating_add(more)
            .saturating_add(usize::from(owed))
            .saturating_add(others);
        if needed > self.subscriber_bounds.of_kind(ListenerKind::Matching) {
            return Err(RegisterError::TableFull);
        }
        Ok(())
    }

    /// Lift write filter `filter`: it holds none of its entity's writes back and sends them to
    /// every face, as zenoh's publisher writes whatever the subscribers its Interest asked for are
    /// (`zenoh/src/api/builders/publisher.rs` @ `self.publisher.session.resolve_put(`). Its answer, its
    /// listeners and its Interest are as they were. Stated once, when the entity is declared,
    /// before any of its writes. Whether the tables hold the filter.
    #[cfg(feature = "alloc")]
    pub fn lift_write_filter(&self, filter: WriteFilterHandle) -> bool {
        let row = self
            .kept_write_filters()
            .and_then(|filters| filters.get(filter));
        if let Some(row) = row {
            row.lifted.set(true);
        }
        row.is_some()
    }

    /// Keep how a write of write filter `filter`'s entity that brings nothing of its own is sent
    /// the plain way, `None` for the general way: the levels it is sent with, kept in the row's
    /// facts word, and the head they write for the declaration naming its key, which only its id
    /// is read of. A filter the tables do not hold keeps nothing.
    #[cfg(feature = "alloc")]
    pub fn keep_write_filter_plain(
        &self,
        filter: WriteFilterHandle,
        plain: Option<(QosLevels, KeyexprRef)>,
    ) {
        let Some(row) = self
            .kept_write_filters()
            .and_then(|filters| filters.get(filter))
        else {
            return;
        };
        // A way stated again is planned again.
        #[cfg(feature = "codec-push")]
        row.planned.set(false);
        // A write addressed to one node is never sent the plain way, which writes to every face.
        let plain = plain.filter(|_| row.node().is_none());
        if let Some((levels, _)) = plain {
            row.words.facts.keep_levels(levels);
        }
        row.plain
            .set(plain.and_then(|(levels, named)| PlainWay::of(levels, named, row.key.as_str())));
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
        while let Some((handle, row)) = self.next_kept_write_filter(cursor) {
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

    /// The status the matching listener `row` is owed, `None` for a row of another kind, one owed
    /// nothing, or one a call of which runs: owed is its filter's status (the one
    /// [`Self::next_matching_change`] recorded) when it is not the one it was last told. A
    /// listener whose call runs stays owed, for the walk its caller makes after that call ends to
    /// find, so two calls of one never overlap and each is told the status it is owed last.
    fn owed_status<'r>(&self, row: &'r Subscriber<F, P>) -> Option<(&'r Matching<F>, bool)> {
        let listener = listener_of::<F, P>(row)?;
        let now = self
            .kept_write_filter(listener.filter)
            .is_some_and(|filter| filter.matching.get());
        (listener.told.get() != now && !row.callback.running()).then_some((listener, now))
    }

    // ---- pending gets ----------------------------------------------------------------------

    /// Whether a get of `kind` finds a row now: the table has one free, and the gets of its kind
    /// it holds are fewer than their bound. What a caller reads before it makes the get's
    /// callback, so a get refused for want of a row makes none.
    pub fn has_room_for_get(&self, kind: GetKind) -> bool {
        // Tables that keep no pending get have no room for one.
        self.pending_gets_table()
            .is_some_and(|table| !table.is_full())
            && self.kind_has_room(kind)
    }

    /// Whether a get of `kind` is under its own bound in `gets`, the table every kind shares.
    #[cfg(feature = "liveliness-get")]
    fn kind_has_room(&self, kind: GetKind) -> bool {
        let held = self
            .kept_pending_get_rows()
            .filter(|(_, row)| row.is_of(kind))
            .count();
        held < self.get_bounds.of_kind(kind)
    }

    /// A build that asks for no snapshot holds queries alone, under the table's own rows.
    #[cfg(not(feature = "liveliness-get"))]
    fn kind_has_room(&self, kind: GetKind) -> bool {
        kind == GetKind::Query
    }

    /// Begin the get `ask` names, holding `callback`: of its `kind`, its replies passing its
    /// `accept`, consolidated by its `mode` over every leg, ending unanswered at its `deadline`,
    /// which its caller is told of as its `told` says: its row and the request id every leg's
    /// query carries. It owes nothing yet: its caller owes each leg it asks ([`Self::owe_leg`])
    /// and reads the get's end once it has asked them ([`Self::settle_get`]).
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
        match self.reserve_get(ask) {
            // The tables' own get hands nothing itself, so no timestamp is shown to it.
            Ok(slot) => Ok(slot.fill(callback, false).0),
            Err(why) => Err(Refused::new(why, callback)),
        }
    }

    /// The row of the get `ask` names, reserved: everything [`Self::begin_get`] refuses is judged
    /// here, before any callback is handed, so a refused get's callback is never moved from where
    /// its caller holds it, as zenoh-pico registers a query's record before it writes the callback
    /// into it (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `_z_pending_query_t *pq = _z_unsafe_register_pending_query(zn);`). The slot is freed again
    /// where the reservation is dropped unfilled.
    pub fn reserve_get(
        &mut self,
        ask: PendingGetAsk<'_>,
    ) -> Result<GetSlot<'_, F, P>, RegisterError> {
        let PendingGetAsk {
            kind,
            accept,
            mode,
            deadline,
            told,
        } = ask;
        if !self.has_room_for_get(kind) {
            return Err(RegisterError::TableFull);
        }
        let gate = match accept {
            crate::reply_acceptance::ReplyAcceptance::Any => None,
            crate::reply_acceptance::ReplyAcceptance::Matching(key) => {
                Some(KeyMaker::key(&self.keys, key).map_err(unkept)?)
            }
        };
        let lend = self.pending_gets_lend();
        let vacant =
            <F::GetPresence as Presence>::get_mut::<PendingGets<F, P>>(&mut self.pending_gets)
                .and_then(|gets| gets.vacant_in(lend))
                .ok_or(RegisterError::TableFull)?;
        // Taken once the row has room, so a refused get spends no id.
        #[cfg(feature = "liveliness-get")]
        let interest = match kind {
            GetKind::Query => 0,
            GetKind::Snapshot => self.next_entity.take().ok_or(RegisterError::IdsExhausted)?,
        };
        let handle = vacant.handle();
        #[cfg(feature = "liveliness-get")]
        let asked = match kind {
            GetKind::Query => request_of(handle),
            GetKind::Snapshot => interest,
        };
        #[cfg(not(feature = "liveliness-get"))]
        let asked = request_of(handle);
        Ok(GetSlot {
            vacant,
            get_due: &mut self.get_due,
            begun: GetBegun { handle, asked },
            gate,
            mode,
            until: deadline,
            told,
            #[cfg(feature = "liveliness-get")]
            interest,
            #[cfg(feature = "pubsub-ts-stack")]
            arrival: None,
            owner: None,
        })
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

    /// Whether an answer to `request` from the face at place `at` is waited for: a query whose legs
    /// carry it stands, and that face still owes it a Final. A Response or a ResponseFinal of a
    /// request that is not is dropped (`Self::admit_reply`, [`Self::answer_leg`]).
    pub fn awaits_answer(&self, request: RequestId, at: usize) -> bool {
        use crate::get_legs::LegColumn;
        self.pending_get(request).is_some_and(|(_, row)| {
            row.is_query() && row.fate() == GetFate::Standing && row.owed.owes(at)
        })
    }

    #[cfg(feature = "storage-profile")]
    /// Hand `reply`, an answer of the kind `answers` names (a Response a query's, an alive token a
    /// snapshot's) that came from the face at place `at`, to the get `handle` names, with the
    /// tables held: the one admission of an answer. Refused unless a Response is on a key the gate
    /// it came through takes (the refusal counted there, whatever get it names), the get is of
    /// that kind, stands, that face still owes it a Final (a reply after its face's Final, or from
    /// a face it never asked, is no answer of it) and its gate admits the reply; then its mode's
    /// consolidation holds it back,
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
        answers: Answering<'_>,
        at: usize,
        reply: &crate::reply_sink::ReplyRef<'_>,
    ) -> ReplyAdmitted<RowCall<PendingGet<F, P>>> {
        self.admit_reply_of(handle, answers, at, None, reply)
    }

    /// [`Self::admit_reply`] of a reply that came from `member`, the member of the group whose
    /// face is at place `at` that sent it, by the id its JOIN gave; `None` where the engine
    /// names none. A get narrowed to one node ([`Self::admit_answers_only_of`]) takes only that
    /// member's replies.
    #[cfg(all(feature = "storage-profile", feature = "addressed-gets"))]
    pub fn admit_reply_from(
        &mut self,
        handle: PendingGetHandle,
        answers: Answering<'_>,
        at: usize,
        member: Option<&[u8]>,
        reply: &crate::reply_sink::ReplyRef<'_>,
    ) -> ReplyAdmitted<RowCall<PendingGet<F, P>>> {
        self.admit_reply_of(handle, answers, at, member, reply)
    }

    #[cfg(feature = "storage-profile")]
    fn admit_reply_of(
        &mut self,
        handle: PendingGetHandle,
        answers: Answering<'_>,
        at: usize,
        member: Option<&[u8]>,
        reply: &crate::reply_sink::ReplyRef<'_>,
    ) -> ReplyAdmitted<RowCall<PendingGet<F, P>>> {
        use crate::get_legs::LegColumn;
        let answers = match answers {
            Answering::Reply(keys) => {
                if !keys.admits_key(reply) {
                    return ReplyAdmitted::Dropped;
                }
                GetKind::Query
            }
            Answering::Token => GetKind::Snapshot,
        };
        const {
            assert!(row_may_lie_in::<P>(ReplyCallback::<F>::READS_ROW_IN_PLACE), "a callback whose calls read its row in place, on another thread, needs its row out of every &mut of the tables: in the arena, on the lent policy");
        }
        let (lend, held) = (self.pending_gets_lend(), self.held_lend());
        let tie = self.consolidation_tie.get();
        let Some(row) =
            <F::GetPresence as Presence>::get_mut::<PendingGets<F, P>>(&mut self.pending_gets)
                .and_then(|gets| gets.get_mut_in(lend, handle))
        else {
            return ReplyAdmitted::Dropped;
        };
        if !row.is_of(answers)
            || row.fate() != GetFate::Standing
            || !row.owed.owes(at)
            || !row.admits(reply)
            || !row.answered_by(member)
        {
            return ReplyAdmitted::Dropped;
        }
        let consolidated = crate::reply_hold::consolidate(
            row.mode,
            tie,
            &mut self.held.lend(held).of(&mut row.held),
            reply,
            &mut |_| {},
        );
        match consolidated {
            crate::reply_hold::Consolidated::Forwarded
            | crate::reply_hold::Consolidated::Refused(_) => ReplyAdmitted::Passed(row.begin()),
            crate::reply_hold::Consolidated::Held => ReplyAdmitted::Held,
            crate::reply_hold::Consolidated::Stale => ReplyAdmitted::Dropped,
        }
    }

    /// Begin a call of the get `handle` names, the tables held, whether or not it still stands:
    /// what the call is made with once they are let go, `None` when no live row is named. What an
    /// ended get held and its timeout are handed to its callback by such calls before it is
    /// retired. See [`Self::begin_entity`].
    pub fn begin_reply(&self, handle: PendingGetHandle) -> Option<RowCall<PendingGet<F, P>>> {
        Self::begin_on(self.kept_pending_get(handle)?)
    }

    /// [`Self::begin_reply`] on the get's row `row`, found already.
    fn begin_on(row: &PendingGet<F, P>) -> Option<RowCall<PendingGet<F, P>>> {
        const {
            assert!(row_may_lie_in::<P>(ReplyCallback::<F>::READS_ROW_IN_PLACE), "a callback whose calls read its row in place, on another thread, needs its row out of every &mut of the tables: in the arena, on the lent policy");
        }
        row.begin()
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

    /// Whether the tables hold a get, standing or ended and not retired yet.
    pub fn holds_a_get(&self) -> bool {
        self.next_kept_pending_get(&mut 0).is_some()
    }

    /// Retire the get `handle` names, standing or ended (its end handed out, or its asker
    /// cancelled it, or the session is closed), `mark` run on its callback first, under the same
    /// hold, so that no call of it made after reads it unmarked (a cancellation's mark, or the end
    /// a hand-out notes): no call of its callback begins after this, and what it still holds back
    /// goes with it. How its row left: handed back at once when no call runs, else the call that
    /// ends last lets it go ([`Self::release_get`]). `None` only when `handle` names no live
    /// get, as one whose get ended and whose row a later get took names none: a get's slot is
    /// pinned by nothing but this retirement (no `&mut` of the gets' table leaves these tables),
    /// and a retired get is found by no lookup, so its slot holds no pin when the one a running
    /// call needs is taken here, and that pin is never refused. The one body a cancellation of one
    /// get, the hand-out of an ended one and a walk that ends many share.
    pub fn cancel_get(
        &mut self,
        handle: PendingGetHandle,
        mark: impl FnOnce(&ReplyCallback<F>),
    ) -> Option<Removal<PendingGet<F, P>>> {
        let mut mark = Some(mark);
        self.retire_marked(handle, &mut |callback| {
            if let Some(mark) = mark.take() {
                mark(callback);
            }
        })
    }

    /// [`Self::cancel_get`], its mark lent.
    // Out of line and over a lent mark: a cancellation, the hand-out of an ended get and a walk
    // that ends many each inlined the retirement with its own mark.
    #[inline(never)]
    fn retire_marked(
        &mut self,
        handle: PendingGetHandle,
        mark: &mut dyn FnMut(&ReplyCallback<F>),
    ) -> Option<Removal<PendingGet<F, P>>> {
        let mut entry = self.kept_pending_gets_mut()?.into_entry(handle)?;
        let row = entry.get()?;
        mark(&row.callback);
        // The row may stay pinned for a call that runs on; nothing reads its chain after this.
        #[cfg(feature = "storage-profile")]
        let mut held = row.held;
        if !(row.callback.retire() || entry.pin()) {
            return None;
        }
        let removed = entry.remove();
        #[cfg(feature = "storage-profile")]
        {
            let lend = self.held_lend();
            self.held.lend(lend).let_go(&mut held);
        }
        removed
    }

    /// The one write of a standing get's debt, its column (`crate::get_legs::LegColumn`): `settle`
    /// says which change, and what is left of the get comes back. `None` where the change changed
    /// nothing: a handle that names no live get, a get that no longer stands (a loss alone takes
    /// its bit all the same), a leg not owed or owed already, a stray Final. A leg owed or taken
    /// back reads no end ([`LegEnded::Owed`]): the hold that asked or took back its legs reads it
    /// once ([`LegSettle::Whole`]), so no leg taken back while others are still to be asked ends
    /// the get, as zenoh-pico counts a query's Finals before it sends it
    /// (`vendor/zenoh-pico/src/net/primitives.c` @ `pq->_remaining_finals = (uint32_t)remaining_finals;`).
    /// A Final, a loss and the hold's read end the get answered once its column owes nothing.
    // Out of line: every change of a get's legs, by its issue, a Final, a face's loss or a hold's
    // read, looks its row up here once.
    #[inline(never)]
    pub fn settle_leg(
        &mut self,
        handle: PendingGetHandle,
        settle: LegSettle<'_>,
    ) -> Option<LegEnded> {
        use crate::get_legs::LegColumn;
        let ending = self.ending;
        let row = self.kept_pending_get_mut(handle)?;
        let stands = row.fate() == GetFate::Standing;
        let reads_end = match settle {
            // A loss takes the face's bit whatever the get's end, so the face that takes the place
            // next is owed nothing of it.
            LegSettle::Lost { at } => row.owed.take(at) > 0 && stands,
            _ if !stands => false,
            LegSettle::Owe { at, leg } => {
                row.owed.owe(at, leg)?;
                return Some(LegEnded::Owed);
            }
            LegSettle::Unsent { at, leg } => {
                return row.owed.take_back(at, leg).then_some(LegEnded::Owed);
            }
            LegSettle::OweLinks { links } => {
                row.owed.owe_links(links);
                return Some(LegEnded::Owed);
            }
            LegSettle::TakeBack { links } => {
                row.owed.take_links(links);
                true
            }
            LegSettle::Final { at, member } => row.answered_by(member) && row.owed.answer(at),
            LegSettle::Whole => true,
        };
        if !reads_end {
            return None;
        }
        if !row.owed.is_empty() {
            return Some(LegEnded::Owed);
        }
        row.give_fate(GetFate::Answered);
        row.until = EndedGets::number(ending);
        self.ending = EndedGets::with_one(ending);
        Some(LegEnded::Over)
    }

    /// What is left of the standing get `handle` names once a change of its legs is whole (its legs
    /// asked or taken back by a hold of its issue): [`Self::settle_leg`]'s [`LegSettle::Whole`].
    pub fn settle_get(&mut self, handle: PendingGetHandle) -> Option<LegEnded> {
        self.settle_leg(handle, LegSettle::Whole)
    }

    /// A leg of the standing get `handle` names is asked of the face at place `at` of the
    /// engine's face table, owing what `leg` says: its bit set in the get's row, a group's with
    /// its members' count. Whether it was held: an ended or retired get, a face asked already, a
    /// place past the row's column or a group past its count of groups holds none and changes
    /// nothing. [`Self::settle_leg`]'s [`LegSettle::Owe`].
    pub fn owe_leg(
        &mut self,
        handle: PendingGetHandle,
        at: usize,
        leg: crate::get_legs::LegOwes,
    ) -> bool {
        self.settle_leg(handle, LegSettle::Owe { at, leg })
            .is_some()
    }

    /// The legs of the standing get `handle` names asked of every face whose bit `links` sets,
    /// one Final each, in one write: what its issue owes once the hold that begins it knows the
    /// faces it asks, before anything the hold sends can be answered. Whether the get stood.
    /// [`Self::settle_leg`]'s [`LegSettle::OweLinks`].
    pub fn owe_legs(&mut self, handle: PendingGetHandle, links: &[u64]) -> bool {
        self.settle_leg(handle, LegSettle::OweLinks { links })
            .is_some()
    }

    /// A hold of the issue of the get `handle` names is done with its legs: what the faces whose
    /// bit `links` sets owe is taken back, their legs having gone out to nobody, and the get's end
    /// is read once. What is left of the get, `None` for one that no longer stands.
    /// [`Self::settle_leg`]'s [`LegSettle::TakeBack`].
    pub fn settle_get_issue(
        &mut self,
        handle: PendingGetHandle,
        links: &[u64],
    ) -> Option<LegEnded> {
        self.settle_leg(handle, LegSettle::TakeBack { links })
    }

    /// The leg [`Self::owe_leg`] held on the face at place `at` for the get `handle` names,
    /// owing what `leg` said, went out to nobody: what it owed is taken back, a group's whole
    /// count, and nothing is ended here: the hold that took it back reads the get's end once
    /// ([`Self::settle_get`]). Whether a leg was taken: none of a get that no longer stands or
    /// owes no such leg. [`Self::settle_leg`]'s [`LegSettle::Unsent`].
    pub fn unsent_leg(
        &mut self,
        handle: PendingGetHandle,
        at: usize,
        leg: crate::get_legs::LegOwes,
    ) -> bool {
        self.settle_leg(handle, LegSettle::Unsent { at, leg })
            .is_some()
    }

    /// Take, for the get `handle` names, only the replies and the Final of the node `node`, by
    /// the member of a group each came from: a get addressed to one node and asked of a group that
    /// holds that node beside others, whose other members answer it too. The member is the one the
    /// datagram's JOIN-given id names, as a link's peer is the one its handshake named, not the
    /// responder a Response may state. Whether the get stood to be narrowed.
    #[cfg(feature = "addressed-gets")]
    pub fn admit_answers_only_of(&mut self, handle: PendingGetHandle, node: SessionZid) -> bool {
        match self.kept_pending_get_mut(handle) {
            Some(row) if row.fate() == GetFate::Standing => {
                row.answerer = Some(node);
                true
            }
            _ => false,
        }
    }

    /// A Final of the get `handle` names came from the face at place `at`: one of its legs ends
    /// when that face owes it one ([`crate::get_legs::LegColumn::answer`]), a group's member taking
    /// one from its group's count. What is left of the get, `None` for a stray Final: of a face the
    /// get was not asked of, or that owes it nothing more, or of a get no longer standing.
    /// [`Self::settle_leg`]'s [`LegSettle::Final`].
    pub fn answer_leg(&mut self, handle: PendingGetHandle, at: usize) -> Option<LegEnded> {
        self.settle_leg(handle, LegSettle::Final { at, member: None })
    }

    /// [`Self::answer_leg`] of a Final that came from `member`, the member of the group that sent
    /// it, as `Self::admit_reply_from` reads a reply's: a get narrowed to one node ends its leg on
    /// that member's Final alone, and a Final of another member is stray.
    #[cfg(feature = "addressed-gets")]
    pub fn answer_leg_from(
        &mut self,
        handle: PendingGetHandle,
        at: usize,
        member: Option<&[u8]>,
    ) -> Option<LegEnded> {
        self.settle_leg(handle, LegSettle::Final { at, member })
    }

    /// The face at place `at` lost its link and sends no Final now: each standing get it owes
    /// ends what it owed ([`crate::get_legs::LegColumn::take`]: a link's one leg, a group's own
    /// count), the last ending a get answered, and no get keeps its bit, standing or ended
    /// ([`LegSettle::Lost`]).
    pub fn lose_face_legs(&mut self, at: usize) {
        let mut cursor = 0;
        while let Some((handle, _)) = self.next_kept_pending_get(&mut cursor) {
            let _ = self.settle_leg(handle, LegSettle::Lost { at });
        }
    }

    /// The face at place `at` left the session, its loss having ended its legs: no get keeps its
    /// bit, so the face that takes the place next is owed nothing of them.
    pub fn forget_face_legs(&mut self, at: usize) {
        use crate::get_legs::LegColumn;
        let mut cursor = 0;
        while let Some((handle, _)) = self.next_kept_pending_get(&mut cursor) {
            if let Some(row) = self.kept_pending_get_mut(handle) {
                let _ = row.owed.take(at);
            }
        }
    }

    /// The Interest id the liveliness snapshot `handle` names is asked under, which every answer of
    /// a peer names ([`Self::snapshot_get`]): `None` for a get that stands no more, or a query.
    #[cfg(feature = "liveliness-get")]
    pub fn snapshot_interest(
        &self,
        handle: PendingGetHandle,
    ) -> Option<crate::wire_id::InterestId> {
        let row = self.kept_pending_get(handle)?;
        row.is_of(GetKind::Snapshot).then_some(row.interest)
    }

    /// The pending liveliness snapshot asked under the Interest id `id`: the row of a snapshot that
    /// holds it, `None` for an id no pending snapshot holds, a late answer to one retired or an
    /// answer to another Interest of the session. Ids are never handed out twice, so a late
    /// answer names no later snapshot.
    // Out of line: each reader of a snapshot's answer, its declaration, its Final and its lent
    // answer, inlined the lookup.
    #[cfg(feature = "liveliness-get")]
    #[inline(never)]
    pub fn snapshot_get(&self, id: crate::wire_id::InterestId) -> Option<PendingGetHandle> {
        self.kept_pending_get_rows()
            .find(|(_, row)| row.is_of(GetKind::Snapshot) && row.interest == id)
            .map(|(handle, _)| handle)
    }

    /// The standing get `handle` names timed out, whatever its legs still owe: it takes no reply
    /// from here on, and its callback is owed a timeout after what it held. Whether it stood.
    pub fn time_out_get(&mut self, handle: PendingGetHandle) -> bool {
        let ending = self.ending;
        let Some(row) = self.kept_pending_get_mut(handle) else {
            return false;
        };
        if row.fate() != GetFate::Standing {
            return false;
        }
        row.give_fate(GetFate::TimedOut);
        row.until = EndedGets::number(ending);
        self.ending = EndedGets::with_one(ending);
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
        self.kept_pending_get(handle)?.timeout_reply(handle)
    }

    /// Take the gets that ended since the last claim, for the caller to hand out once it lets go of
    /// the tables ([`Self::take_get`]): called by every hold that may have ended one, so a claim
    /// holds what its own hold ended. `None` where none ended. No row is read: each get that ends
    /// keeps the number of the claim it ended under, and the gets that end after this are of the next.
    // Out of line: every hold that may end a get takes its ends through this one body.
    #[inline(never)]
    pub fn take_ended_gets(&mut self) -> Option<EndedGets> {
        let claim = self.ending;
        if claim & EndedGets::COUNT == 0 {
            return None;
        }
        self.ending = (claim | EndedGets::COUNT).wrapping_add(1);
        core::num::NonZeroU32::new(claim).map(EndedGets)
    }

    /// Leave the gets that ended since the last claim to the thread that takes what was left
    /// ([`Self::take_left_gets`]), whichever it is: for a hold whose thread hands out none itself.
    /// Whether any was left.
    pub fn leave_ended_gets(&mut self) -> bool {
        let Some(EndedGets(claim)) = self.take_ended_gets() else {
            return false;
        };
        self.renumber_ended(EndedGets::number(claim.get()), ENDED_LEFT)
    }

    /// Take every get left ([`Self::leave_ended_gets`]) that no thread took yet, as
    /// [`Self::take_ended_gets`] takes those a hold ended.
    pub fn take_left_gets(&mut self) -> Option<EndedGets> {
        if self.renumber_ended(ENDED_LEFT, EndedGets::number(self.ending)) {
            // A claim of more than one: its walk reads to the table's end.
            self.ending |= EndedGets::COUNT;
        }
        self.take_ended_gets()
    }

    /// Give each ended get whose end stands as `from` says `to` in its place: whether any did.
    fn renumber_ended(&mut self, from: u64, to: u64) -> bool {
        let mut any = false;
        let mut cursor = 0;
        while let Some((handle, row)) = self.next_kept_pending_get(&mut cursor) {
            if row.fate() == GetFate::Standing || row.until != from {
                continue;
            }
            if let Some(row) = self.kept_pending_get_mut(handle) {
                row.until = to;
                any = true;
            }
        }
        any
    }

    /// Give back the replies a get taken out of the table held, lent to its caller whole
    /// ([`TakenGet::held`]), once it hands them no more: their rows are freed where they lie.
    #[cfg(feature = "storage-profile")]
    pub fn give_held_back(&mut self, lent: crate::reply_hold::HeldLentChain<P>) {
        let held = self.held_lend();
        self.held.lend(held).give_chain_back(lent);
    }

    /// How many replies the consolidating gets could not hold back, for want of room.
    #[cfg(feature = "storage-profile")]
    pub fn held_refused(&self) -> u32 {
        self.held.refused()
    }

    /// Time out every standing get whose deadline is at or before `now`, whatever its legs still
    /// owe ([`Self::time_out_get`]), and settle the gets' due time on the earliest deadline of a
    /// get that still stands, in one walk of the table. No walk while the due time is ahead of
    /// `now`: no get is due then, and as a lower bound the due time is still a true one.
    pub fn time_out_gets(&mut self, now: u64) {
        if !self.next_get_deadline().is_some_and(|due| due <= now) {
            return;
        }
        self.get_due = 0;
        let mut cursor = 0;
        while let Some((handle, row)) = self.next_kept_pending_get(&mut cursor) {
            if row.fate() != GetFate::Standing {
                continue;
            }
            let deadline = row.until;
            if deadline <= now {
                self.time_out_get(handle);
            } else {
                self.lower_get_due(deadline);
            }
        }
    }

    /// At or before the nearest deadline of a standing get: what a driver's wait is cut short to.
    /// Read with no walk of the gets. A get that stopped standing leaves it where it was, so it may
    /// name a deadline no get has now; the wake it makes walks the gets ([`Self::time_out_gets`])
    /// and finds the next one.
    pub fn next_get_deadline(&self) -> Option<u64> {
        self.get_due.checked_sub(1)
    }

    /// A standing get due at `deadline` began: the gets' due time is that, if earlier.
    fn lower_get_due(&mut self, deadline: u64) {
        lower_due(&mut self.get_due, deadline);
    }

    // ---- delivery --------------------------------------------------------------------------

    /// The subscribers a sample on `key` reaches, from the session itself when `local`.
    pub fn subscribers_for<'a>(
        &'a self,
        key: &'a str,
        local: bool,
    ) -> impl Iterator<Item = (SubscriberHandle, &'a Subscriber<F, P>)> + 'a {
        self.entity_rows().filter(move |(_, row)| {
            row.callback.samples().is_some()
                && admits(row.origin.get(), local)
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
            admits(row.origin.get(), local) && keyexpr_intersects(text(&row.key.key), key)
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

    /// Every row `reach` reaches from its place on, each with a call begun on its row's callback
    /// by `begin`, in one hold of the tables: the calls put in `calls` (any room a pin takes,
    /// `bounded::PinRoom`) in the table's order. The one pin of the one table of entities,
    /// whatever its record. A message's, a peer token's and a query's reach takes each row of a
    /// kind whose calls are handed the record ([`KindFacts::record`]) that hears it, by what the
    /// row alone decides (its locality and its links; a liveliness subscriber's asking for history;
    /// a queryable's completeness), and whose pattern meets the key: named by the key's plan where
    /// the walk read one, and matched otherwise ([`Self::walk_rows`]). A verdict's reach takes one
    /// matching listener a pin, the first owed its filter's status (`Self::owed_status`),
    /// recorded as told as it is taken. One pin of the one table serves them all, as zenoh-pico's
    /// one trigger of its subscriptions takes the kind as data
    /// (`vendor/zenoh-pico/src/session/subscription.c` @
    /// `z_result_t _z_trigger_subscriptions_impl(_z_session_t *zn, _z_subscriber_kind_t sub_kind`).
    /// `begin` answers none for a row it passes. Whether the pin reached the table's end; `false`
    /// when `calls` had no room for a row reached, where `reach` is left so that the next pin
    /// begins with that row, or when a verdict's listener was taken. The calls are what the record
    /// is handed to once the tables are let go: a row declared after this pin is not among them,
    /// and a row undeclared after it keeps its slot until its call here has ended. End each call
    /// with [`RowCall::end`]; when it was the last call of a row undeclared meanwhile, let the row
    /// go with [`Self::release_entity_over`].
    pub fn pin<C>(
        &mut self,
        mut reach: PinReach<'_, '_>,
        calls: &mut impl crate::bounded::PinRoom<C>,
        mut begin: impl FnMut(&SubscriberCallback<F>) -> Option<C>,
    ) -> bool {
        const {
            assert!(row_may_lie_in::<P>(SubscriberCallback::<F>::READS_ROW_IN_PLACE), "a callback whose calls read its row in place, on another thread, needs its row out of every &mut of the tables: in the arena, on the lent policy");
        }
        let Some(rows) = self.reach_rows(&mut reach) else {
            return true;
        };
        let mut cursor = reach.next();
        loop {
            let place = cursor;
            let Some((handle, row)) = self.next_entity(&mut cursor) else {
                reach.resume_at(cursor);
                return reach.whole();
            };
            if !reach.reaches(self, handle.place(), row, &rows) {
                continue;
            }
            if calls.room_left() == 0 {
                reach.resume_at(place);
                return false;
            }
            if let Some(call) = begin(&row.callback) {
                let kept = calls.put(call).is_ok();
                debug_assert!(kept, "room for the call was found before it began");
            }
        }
    }

    /// What `reach`'s walk reads of each row ([`Self::walk_rows`]), which the walk keeps for its
    /// next pin; `None` where it reaches no row. A peer's message is put to the key gate once, at
    /// its walk's first pin ([`Self::fan_admitted`]); a query reaches none in tables that keep no
    /// queryable, and a verdict none in tables that keep no write filter, which keep no matching
    /// listener.
    fn reach_rows(&mut self, reach: &mut PinReach<'_, '_>) -> Option<WalkRows<P::PlanPresence>> {
        match reach {
            PinReach::Fan(fan) => {
                if !self.fan_admitted(fan) {
                    return None;
                }
                Some(self.walk_rows(fan.key, &mut fan.planned))
            }
            // A query names its key by its text: its walk matches each queryable by the query's rule.
            #[cfg(all(feature = "request-query", feature = "storage-profile"))]
            PinReach::Query(_) => Self::QUERYABLE_ROWS.then_some(WalkRows::Matched),
            PinReach::Verdict { .. } => self
                .write_filters_table()
                .is_some()
                .then_some(WalkRows::Matched),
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

    /// What a walk on `key` reads of each row: where the build keeps plans and the walk read the
    /// key's plan (`read`, [`Self::read_plan`]), the rows it names ([`Self::planned`]), kept in
    /// `read` for the walk's next pin; else the key's facts, each row's pattern matched against
    /// it. A key named by its text has no plan, and its walk matches the rows.
    fn walk_rows(&self, key: &str, read: &mut Option<Planned>) -> WalkRows<P::PlanPresence> {
        if <P::PlanPresence as Presence>::KEPT {
            if let Some(held) = read.as_mut() {
                let planned = self.planned(key, *<KeyPlans as Presence>::read(held));
                if let Some(again) = <KeyPlans as Presence>::record(planned) {
                    *held = again;
                }
                if let Some(rows) = <P::PlanPresence as Presence>::record(planned.rows) {
                    return WalkRows::Named(rows);
                }
            }
        }
        WalkRows::Matched
    }

    /// The rows of the one table of entities whose patterns meet `key`: what `read`, the key's
    /// plan as it was read before ([`Self::read_plan`]), names where no row moved since, else the
    /// rows compiled now, with the count of moves they are current under.
    fn planned(&self, key: &str, read: PlanRead) -> PlanRead {
        let count = self.plan_count();
        if plans::current(read.at, count) {
            #[cfg(debug_assertions)]
            self.hold_to_walk(key, &read.rows);
            return read;
        }
        PlanRead::new(self.compiled(key), count)
    }

    /// The places of the one table of entities whose rows' patterns meet `key`, each by the rule
    /// of the record its kind is handed ([`pattern_meets`]): the plan of the key, compiled. Out of
    /// line: a plan compiled as it is read and one compiled again as a walk reads it after a move
    /// share this body and its walk of the rows.
    #[inline(never)]
    fn compiled(&self, key: &str) -> PlannedRows {
        #[cfg(test)]
        plans::COMPILES.with(|count| count.set(count.get() + 1));
        let facts = KeyFacts::of(key);
        let mut rows = PlannedRows::EMPTY;
        for (handle, row) in self.entity_rows() {
            if pattern_meets(row, key, facts) {
                let held = rows.insert(handle.place());
                debug_assert!(held, "a plan has a bit for every place of the table");
            }
        }
        rows
    }

    /// Hand a message on `key` heard as `heard` says to each subscriber that hears it and that the
    /// walk on the key reaches ([`Self::walk_rows`], `read` the key's plan as it was read), in the
    /// table's order, with the tables held: the deliveries of the tables' own receive. A peer's
    /// message, from a face of the class `peer` holds, is put to the key gate first, which counts
    /// its refusal. How many were handed it.
    fn deliver_planned<D: FnMut(SubscriberHandle, RowAccess<'_, F::Subscriber>)>(
        &mut self,
        key: &str,
        mut read: Option<Planned>,
        peer: Option<Option<ClassId>>,
        heard: HeardFrom,
        deliver: D,
    ) -> usize {
        if let Some(class) = peer {
            if matches!(
                admit_from_peer(&mut self.key_gate, key, class),
                Admission::Refused
            ) {
                return 0;
            }
        }
        let walk = self.walk_rows(key, &mut read);
        let facts = KeyFacts::of(key);
        // The rows reached are found before any is handed the message; a row of another kind is
        // handed no sample (`SubscriberRows::sink_at`).
        let mut handed_rows = PlannedRows::EMPTY;
        for (handle, row) in self.entity_rows() {
            let place = handle.place();
            if row_hears(row.origin.get(), row.links, heard) && walk.meets(place, row, key, facts) {
                let held = handed_rows.insert(place);
                debug_assert!(held, "a set of rows has a bit for every place of the table");
            }
        }
        let lend = self.subscribers_lend();
        fire_into_planned(&mut self.subscribers.lend(lend), &handed_rows, deliver)
    }

    /// [`Self::pin`] of a message's or a peer token's fan, each row's call begun by its own
    /// callback.
    pub fn pin_subscribers(
        &mut self,
        fan: &mut PinnedFanOut<'_>,
        calls: &mut impl crate::bounded::PinRoom<RowCall<SubscriberCallback<F>>>,
    ) -> bool {
        self.pin(PinReach::Fan(fan), calls, SubscriberCallback::<F>::begin)
    }

    /// Whether a sample of the session's own on `key` reaches some subscriber of these tables, by
    /// the rule a pin of its fan walks them by ([`PinnedFanOut::local`], [`Self::pin_subscribers`]),
    /// read without pinning a row: what a put asks of its own subscribers before its first leg,
    /// when the legs to its peers and the one to the session's own subscribers share what it sends.
    pub fn own_sample_reaches_any(&self, key: &str) -> bool {
        let fan = PinnedFanOut::local(key);
        !fan.reaches_none && self.entity_rows().any(|(_, row)| fan_reaches(&fan, row))
    }

    /// Hold `rows`, the rows a plan names for a message on `key`, to the rows of the one table of
    /// entities whose patterns meet the key ([`pattern_meets`]): a plan that differs is one a
    /// write of a row reached without its door.
    #[cfg(debug_assertions)]
    fn hold_to_walk(&self, key: &str, rows: &PlannedRows) {
        let facts = KeyFacts::of(key);
        for (handle, row) in self.entity_rows() {
            debug_assert_eq!(
                rows.contains(handle.place()),
                pattern_meets(row, key, facts),
                "the plan of {key:?} is what a walk finds at {}",
                handle.place()
            );
        }
    }

    /// Begin a call of the entity `row` names, of whichever kind its table keeps, with the tables
    /// held: what the call is made with once they are let go, its kind the variant. `None` for a
    /// row that stands no more or is retired, a row of another kind than its table's name says, a
    /// table that holds no entity, and the session's own token, on which no call begins. End it
    /// with [`RowCall::end`]; when that says it was the last call of a row undeclared
    /// meanwhile, let the row go with [`Self::release_entity`]. One body for every kind, whose
    /// callers name the row as data; a caller whose word's table is known where it is compiled
    /// carries that kind's begin alone ([`Latched::begin_of`]). A callback whose call reads the
    /// row where it lies is held only by a table of the lent policy, whose rows lie in the arena
    /// (`row_may_lie_in`).
    pub fn begin_entity(&self, row: DeclaredRow) -> Option<RowCall<SubscriberCallback<F>>> {
        const {
            assert!(row_may_lie_in::<P>(SubscriberCallback::<F>::READS_ROW_IN_PLACE), "a callback whose calls read its row in place, on another thread, needs its row out of every &mut of the tables: in the arena, on the lent policy");
        }
        let kind = row.table.listener()?;
        self.entity_row(row)?.callback.begin_of(kind)
    }

    /// Say, with the tables held and before the entity `row` names is undeclared, that its
    /// undeclaration waits for the calls of it that run ([`Latched::join`]): the latch it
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
        let handle = SubscriberHandle::from_bits(row.row)?;
        let mut entities = self.subscribers_mut();
        match entities.release(handle) {
            Some(row) => Some(TakenRow::of_listener(row.into_callback().into_callback())),
            // A row the close kept holds a pin past this one: its callback goes, the row stays.
            #[cfg(feature = "carries-zenoh-session-rules")]
            None => Self::close_kept(entities, handle),
            #[cfg(not(feature = "carries-zenoh-session-rules"))]
            None => None,
        }
    }

    /// Take the callback out of the row `handle` names, one the session's close kept for its key
    /// ([`Going::Closed`]) and whose last call ended: the callback, to drop where no lock is held,
    /// the row left in its slot with its key. `None` for a row a call of which still runs, which
    /// the call's end takes it from, one taken already, and a handle of no retired row.
    #[cfg(feature = "carries-zenoh-session-rules")]
    fn close_kept(
        mut entities: SubscribersMut<'_, F, P>,
        handle: SubscriberHandle,
    ) -> Option<TakenRow<F>> {
        let row = entities.retired_mut(handle)?;
        // A call reads the callback where it lies, so it is taken only once none runs.
        if row.callback.running() || row.callback.closed() {
            return None;
        }
        Some(TakenRow::of_listener(row.callback.close()))
    }

    /// Let go of the entity whose row lies over `at`, undeclared while a call of it ran with no
    /// undeclaration waiting, once that call, its last, ended ([`crate::row_callback::Finish::Last`]):
    /// its callback, to drop where no lock is held. The row is found by where it lies, the one
    /// thing a call keeps of it, so no walk of the table looks for it. `None` for an address no
    /// retired row of the one table of entities covers.
    pub fn release_entity_over(&mut self, at: core::ptr::NonNull<u8>) -> Option<TakenRow<F>> {
        let mut entities = self.subscribers_mut();
        match entities.release_over(at.as_ptr().cast_const()) {
            Some(row) => Some(TakenRow::of_listener(row.into_callback().into_callback())),
            // As in `Self::release_entity`.
            #[cfg(feature = "carries-zenoh-session-rules")]
            None => {
                let handle = entities.retired_handle_over(at.as_ptr().cast_const())?;
                Self::close_kept(entities, handle)
            }
            #[cfg(not(feature = "carries-zenoh-session-rules"))]
            None => None,
        }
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

    /// The key expression declaration `handle` names, to change, in one call
    /// ([`SlotMap::get_mut_in`]).
    fn keyexpr_mut(&mut self, handle: KeyexprHandle) -> Option<&mut KeyexprRow<P::Key, P::KeyLen>> {
        let lend = self.keyexprs_lend();
        self.keyexprs.get_mut_in(lend, handle)
    }

    /// The key expression declarations, to change.
    fn keyexprs_mut(&mut self) -> KeyexprsMut<'_, P> {
        let lend = self.keyexprs_lend();
        self.keyexprs.lend(lend)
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

    /// Every row of the one table of entities, in the table's order, each step one call
    /// ([`SlotMap::iter_in`]).
    pub fn entity_rows(&self) -> impl Iterator<Item = (SubscriberHandle, &Subscriber<F, P>)> + '_ {
        self.subscribers.iter_in(self.subscribers_lend())
    }

    /// The next row of the one table of entities at or after `cursor`, the cursor moved past it,
    /// in one call ([`SlotMap::next_from_in`]).
    fn next_entity(&self, cursor: &mut usize) -> Option<(SubscriberHandle, &Subscriber<F, P>)> {
        self.subscribers
            .next_from_in(self.subscribers_lend(), cursor)
    }

    /// Every key expression declaration, in the table's order, each step one call
    /// ([`SlotMap::iter_in`]).
    fn keyexpr_rows(
        &self,
    ) -> impl Iterator<Item = (KeyexprHandle, &KeyexprRow<P::Key, P::KeyLen>)> + '_ {
        self.keyexprs.iter_in(self.keyexprs_lend())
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
            | DeclaredTable::Queryables
            | DeclaredTable::MatchingListeners => self.subscribers().slots(),
            #[cfg(feature = "declaration-aggregation")]
            DeclaredTable::Aggregates => self.subscribers().slots(),
            DeclaredTable::Interests => {
                self.kept_write_filters().map_or(Slots::NONE, |t| t.slots())
            }
        }
    }

    /// Number the rows of the one table of entities from `floor` on: what a session opened where
    /// another closed is seeded at ([`Self::next_generation_floor`] of that one), so a word of
    /// an entity of the one before ([`Self::entity_word`]) names none of this one's rows and is
    /// told apart as one of an earlier session. Refused, `false`, once the table added a slot.
    pub fn seed_generations(&mut self, floor: u32) -> bool {
        let seeded = self.subscribers.seed_generations(floor);
        if seeded {
            self.generation_floor = floor;
        }
        seeded
    }

    /// The floor the next session opened where this one is seeds its tables at
    /// ([`Self::seed_generations`]): past every generation a row of the one table of entities
    /// was taken at. `None` once the generations are spent, and the place may serve no session
    /// more.
    pub fn next_generation_floor(&self) -> Option<u32> {
        self.subscribers.generation_high().checked_add(1)
    }

    /// The word an object outside the session names the declaration `row` by: its table's code,
    /// the whole generation its row was taken at and its place ([`ENTITY_WORD_TABLE_SHIFT`]).
    /// Never zero. `None` for a row that no longer stands.
    pub fn entity_word(&self, row: DeclaredRow) -> Option<u64> {
        let handle = Handle::<()>::from_bits(row.row)?;
        let place = handle.place();
        let generation = self.slots_of(row.table).live_generation(place)?;
        // The place is under `MAX_SLOTS`, so its index fits 16 bits.
        let index = u64::try_from(place).ok()?.checked_add(1)?;
        Some(
            (u64::from(row.table as u8) << ENTITY_WORD_TABLE_SHIFT)
                | (u64::from(generation) << ENTITY_WORD_GENERATION_SHIFT)
                | index,
        )
    }

    /// The row a declaration's word names ([`Self::entity_word`]) while it stands, at the whole
    /// generation the word holds. A word of the one table of entities that names no row standing
    /// is one of a session before this one ([`StaleWord::EarlierSession`]) when its generation is
    /// under the floor that table was seeded at; any other is one of no row
    /// ([`StaleWord::Unknown`]).
    pub fn row_of_entity_word(&self, word: u64) -> Result<DeclaredRow, StaleWord> {
        let (row, generation) = DeclaredRow::in_word(word).ok_or(StaleWord::Unknown)?;
        let place = Handle::<()>::from_bits(row.row).map(Handle::place);
        if place.and_then(|place| self.slots_of(row.table).live_generation(place))
            == Some(generation)
        {
            return Ok(row);
        }
        Err(
            if row.table.listener().is_some() && generation < self.generation_floor {
                StaleWord::EarlierSession
            } else {
                StaleWord::Unknown
            },
        )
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

    /// The matching listener `handle` names, while it stands: none where the tables keep no write
    /// filter.
    pub fn kept_matching_listener(&self, handle: MatchingListenerHandle) -> Option<&Matching<F>> {
        self.matching_listeners().get(handle)
    }

    /// The matching listeners: the rows of the one table of entities of their kind
    /// ([`OwnMatching`]), none where the tables keep no write filter.
    pub fn matching_listeners(&self) -> &OwnMatching<F, P> {
        OwnMatching::of(self)
    }

    /// The pending get `handle` names, where the tables keep them, read in one call
    /// ([`SlotMap::get_in`]).
    pub fn kept_pending_get(&self, handle: PendingGetHandle) -> Option<&PendingGet<F, P>> {
        self.pending_gets_table()?
            .get_in(self.pending_gets_lend(), handle)
    }

    /// The next write filter at or after `cursor`, the cursor moved past it, in one call
    /// ([`SlotMap::next_from_in`]): none where the tables keep no write filter.
    fn next_kept_write_filter(
        &self,
        cursor: &mut usize,
    ) -> Option<(WriteFilterHandle, &WriteFilterRow<P::Key>)> {
        self.write_filters_table()?
            .next_from_in(self.write_filters_lend(), cursor)
    }

    /// Whether a peer's declaration of `kind` on `key` meets one of the write filters these tables
    /// keep: a subscriber a publisher's filter, a queryable a querier's, each by intersection,
    /// which every rule a filter counts the peers' declarations by implies (equality, inclusion).
    /// A declaration that meets none moves no filter's verdict and none of its listeners. A token
    /// is no filter's kind, and is read as meeting them, since what reads it is not a filter.
    pub fn write_filters_meet(&self, kind: crate::declare::remote::DeclKind, key: &str) -> bool {
        use crate::declare::remote::DeclKind;
        let Some(table) = self.write_filters_table() else {
            return false;
        };
        table.any_in(self.write_filters_lend(), |row| {
            let planes = match (kind, row.plane) {
                (DeclKind::Subscriber, Plane::Subscribers)
                | (DeclKind::Queryable, Plane::Queryables { .. }) => true,
                (DeclKind::Token, _) => return true,
                _ => false,
            };
            planes && crate::keyexpr_match::keyexpr_intersects(text(&row.key), key)
        })
    }

    /// How many times the write filters were declared or undeclared: under one count a key's answer
    /// of [`Self::write_filters_meet`] stands.
    pub fn filter_moves(&self) -> crate::declare::remote::FilterMoves {
        self.filter_moves
    }

    /// Every write filter, in the table's order, each step one call: none where the tables keep
    /// no write filter.
    pub fn kept_write_filter_rows(
        &self,
    ) -> impl Iterator<Item = (WriteFilterHandle, &WriteFilterRow<P::Key>)> + '_ {
        let mut cursor = 0;
        core::iter::from_fn(move || self.next_kept_write_filter(&mut cursor))
    }

    /// The next pending get at or after `cursor`, the cursor moved past it, in one call
    /// ([`SlotMap::next_from_in`]): none where the tables keep no pending get.
    fn next_kept_pending_get(
        &self,
        cursor: &mut usize,
    ) -> Option<(PendingGetHandle, &PendingGet<F, P>)> {
        self.pending_gets_table()?
            .next_from_in(self.pending_gets_lend(), cursor)
    }

    /// Every pending get, in the table's order, each step one call: none where the tables keep
    /// no pending get.
    #[cfg(feature = "liveliness-get")]
    fn kept_pending_get_rows(
        &self,
    ) -> impl Iterator<Item = (PendingGetHandle, &PendingGet<F, P>)> + '_ {
        let mut cursor = 0;
        core::iter::from_fn(move || self.next_kept_pending_get(&mut cursor))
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
        // The debts' keys go first, while the key arena they were taken from stands.
        self.end_debts();
        if !P::ROWS_LENT_BY_SET {
            return;
        }
        let (keyexprs, entities) = (self.keyexprs_lend(), self.subscribers_lend());
        let (filters, gets) = (self.write_filters_lend(), self.pending_gets_lend());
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
        self.key_gate = KeyGate::of_build();
        self.published.gated(!self.key_gate.is_closed());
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
// zero is no budget): the ids are counts of ids handed out, the generation floor of zero is the
// first, a zero expression id is minted as 1, the declarations' rules of zero are each policy's
// first value, upstream's, or no byte where the build fixes it (`KeyexprRules`,
// `own_key::DeclareRules`),
// the request id, the epochs and the filters' moves are counts, the gets' due time of zero is none; the key gate of zero
// is the open one; the handle the rows are published to tells no one at zero (`RowsPublished`); the match memory and the held replies are `ZeroEmpty` of such a policy; every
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
    subscribers: SubscriberSlots<Subscriber<F, P>>,
    write_filters:
        <F::FilterPresence as Presence>::Table<FilterSlots<WriteFilterRow<<P as Storage>::Key>>>,
    pending_gets: <F::GetPresence as Presence>::Table<PendingGetSlots<PendingGet<F, P>>>,
    #[cfg(feature = "storage-profile")]
    held: crate::reply_hold::HeldRows<P>,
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
            lines = lines.seqs(&counted(
                <WriteFilters<P>>::places(
                    at.wrapping_add(core::mem::offset_of!(Self, write_filters)),
                ),
                RowCount::WriteFilters,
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
/// read its row where it lies ([`Latched::READS_ROW_IN_PLACE`]) is read on another thread while
/// the tables are held, so its row lies only where no `&mut` of the tables, nor of what holds them,
/// reaches it: behind the pointer a table keeps where its policy keeps every row apart from the
/// table and never moves one ([`Storage::ROWS_STAY_APART`]), whenever it took the memory (P3, P11).
const fn row_may_lie_in<P: Storage>(reads_in_place: bool) -> bool {
    !reads_in_place || P::ROWS_STAY_APART
}

/// A row whose calls read it where it lies ([`Latched::READS_ROW_IN_PLACE`]) is read by them
/// on other threads while the tables are held, so the dispatch reaches it only by a shared
/// reference; a row the tables call while held is handed exclusively.
// The walks of the samples pass a liveliness subscriber's row by: a sample reaches subscribers
// alone. Whether a row is handed shared is the row's, so a row of either kind whose calls read it
// in place is never reached by an exclusive reference.
impl<
        'a,
        Key: KeyBacking,
        S: RowCallback,
        L: RowCallback,
        T: RowCallback,
        Q: RowCallback,
        M: RowCallback,
        Lt: RowLatch,
        Rows: RowLayout,
    > SubscriberRowsView
    for SlotsRef<
        'a,
        kind::Subscriber,
        SubscriberRow<Key, Latched<Listener<S, L, T, Q, M>, Lt>>,
        Rows,
    >
{
    fn any_row<F: FnMut(RowRef<'_>) -> bool>(&self, mut f: F) -> bool {
        self.iter().any(|(_, row)| {
            row.callback.samples().is_some()
                && f(RowRef {
                    pattern: text(&row.key.key),
                    facts: row.facts,
                    origin: row.origin.get(),
                    links: row.links,
                })
        })
    }
}

impl<
        'a,
        Key: KeyBacking,
        S: RowCallback,
        L: RowCallback,
        T: RowCallback,
        Q: RowCallback,
        M: RowCallback,
        Lt: RowLatch,
        Rows: RowLayout,
    > SubscriberRowsView
    for SlotsMut<
        'a,
        kind::Subscriber,
        SubscriberRow<Key, Latched<Listener<S, L, T, Q, M>, Lt>>,
        Rows,
    >
{
    fn any_row<F: FnMut(RowRef<'_>) -> bool>(&self, f: F) -> bool {
        self.read().any_row(f)
    }
}

impl<
        'a,
        Key: KeyBacking,
        S: RowCallback,
        L: RowCallback,
        T: RowCallback,
        Q: RowCallback,
        M: RowCallback,
        Lt: RowLatch,
        Rows: RowLayout,
    > SubscriberRows
    for SlotsMut<
        'a,
        kind::Subscriber,
        SubscriberRow<Key, Latched<Listener<S, L, T, Q, M>, Lt>>,
        Rows,
    >
{
    type Sink = S;
    type RowId = SubscriberHandle;

    fn each_row_mut<F: FnMut(usize, RowRef<'_>, SubscriberHandle, RowAccess<'_, S>)>(
        &mut self,
        mut f: F,
    ) {
        if Latched::<Listener<S, L, T, Q, M>, Lt>::READS_ROW_IN_PLACE {
            for (place, handle, row) in self.read().live_handles() {
                if let Some(callback) = row.callback.samples() {
                    let found = RowRef {
                        pattern: text(&row.key.key),
                        facts: row.facts,
                        origin: row.origin.get(),
                        links: row.links,
                    };
                    f(
                        place,
                        found,
                        handle,
                        RowAccess::InPlace(callback, RowPlace::of(&row.callback)),
                    );
                }
            }
        } else {
            // The row's fields are borrowed apart: its key to read, its callback to change.
            for (place, handle, row) in self.live_handles_mut() {
                let found = RowRef {
                    pattern: text(&row.key.key),
                    facts: row.facts,
                    origin: row.origin.get(),
                    links: row.links,
                };
                if let Some(callback) = row.callback.samples_mut() {
                    f(place, found, handle, RowAccess::Held(callback));
                }
            }
        }
    }

    fn sink_at(&mut self, position: usize) -> Option<(SubscriberHandle, RowAccess<'_, S>)> {
        if Latched::<Listener<S, L, T, Q, M>, Lt>::READS_ROW_IN_PLACE {
            let (handle, row) = self.read().live_handle_at(position)?;
            Some((
                handle,
                RowAccess::InPlace(row.callback.samples()?, RowPlace::of(&row.callback)),
            ))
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
        for (_, row) in self.entity_rows() {
            if row.callback.samples().is_some() && row.links.admits(to) {
                f(u64::from(row.id), text(&row.key.key), row.origin.get());
            }
        }
    }

    fn any_subscription(
        &self,
        to: FaceLink,
        f: &mut dyn FnMut(u64, &str, Locality) -> bool,
    ) -> bool {
        self.entity_rows().any(|(_, row)| {
            row.callback.samples().is_some()
                && row.links.admits(to)
                && f(u64::from(row.id), text(&row.key.key), row.origin.get())
        })
    }

    fn pattern_of(&self, id: u64) -> Option<&str> {
        self.entity_rows()
            .find(|(_, row)| row.callback.samples().is_some() && u64::from(row.id) == id)
            .map(|(_, row)| text(&row.key.key))
    }

    fn take_entity_id(&mut self) -> Option<u32> {
        SessionTables::take_entity_id(self)
    }

    fn give_back_entity_id(&mut self, id: u32) {
        self.next_entity.give_back(id);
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
        _repeats_previous: bool,
        deliver: D,
    ) -> usize {
        let heard = HeardFrom::remote_through(!local, FaceLink::UNNAMED);
        self.deliver_planned(key, None, None, heard, deliver)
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
        self.deliver_planned(key, None, Some(class), HeardFrom::Peer(how.face), deliver)
    }

    #[inline]
    fn deliver_from_peer_planned<D: FnMut(Self::RowId, RowAccess<'_, Self::Sink>)>(
        &mut self,
        key: &str,
        class: Option<ClassId>,
        face: FaceLink,
        plan: Planned,
        deliver: D,
    ) -> usize {
        self.deliver_planned(key, Some(plan), Some(class), HeardFrom::Peer(face), deliver)
    }

    /// Tables of a build that keeps no plan read none: their walks match the rows.
    #[inline]
    fn read_plan(&self, key: &str, plan: &KeyPlan) -> Option<Planned> {
        SessionTables::read_plan(self, key, plan)
    }

    #[cfg(feature = "alloc")]
    fn end_plain_frame<X: crate::sink::SampleDelivery<Self::Sink, Self::RowId>>(
        &mut self,
        cx: &mut X,
    ) {
        if SubscriberCallback::<F>::READS_ROW_IN_PLACE {
            for (handle, row) in self.entity_rows() {
                if let Some(callback) = row.callback.samples() {
                    cx.end_plain_frame(
                        handle,
                        RowAccess::InPlace(callback, RowPlace::of(&row.callback)),
                    );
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

/// A walk of the rows of the one table of entities a message or a peer token reaches
/// ([`SessionTables::pin_subscribers`]): the key, the plan of the key once a pin read it, the kind
/// of row it reaches and what that kind's rule reads, and the place the next row is looked for
/// from. Held by whoever delivers the message or the token, beside the key, across the calls it
/// makes with the tables let go, so the tables keep nothing of a delivery under way.
pub struct PinnedFanOut<'k> {
    key: &'k str,
    /// What the walk read off its key's delivery plan, with the count of moves it was read under:
    /// what the plan in its peer's alias's row named where the build keeps plans and the peer
    /// named the key by one ([`SessionTables::read_plan`]), read again where the rows moved since
    /// ([`SessionTables::pin`]); `None` for a key the walk matches against each row.
    planned: Option<Planned>,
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
/// row's address, of whatever kind the row is (100 rows, 808 bytes on a 64-bit target): the
/// delivery reads the kind off the row. A callback that puts on its
/// own session from inside the call holds a second one in a frame above the first: the put's own
/// pin of the subscribers it reaches.
pub type PinnedSubscribers<F> = PinnedRoom<RowCall<SubscriberCallback<F>>>;

/// Room for the calls of the most rows of one kind one pin reaches in the one table of entities:
/// the subscribers a message reaches, the liveliness subscribers a token reaches, or the
/// queryables a query reaches (a query's pin, [`SessionTables::pin`], fills the same room).
pub type PinnedRoom<T> = crate::bounded::PinnedCalls<
    T,
    {
        let subscriptions = caps::MAX_SUBSCRIPTIONS;
        let liveliness = caps::MAX_LIVELINESS_SUBSCRIPTIONS;
        let queryables = caps::MAX_QUERYABLES;
        let history = caps::MAX_HISTORY_QUERYABLES;
        let mut most = subscriptions;
        if LIVELINESS_ROWS_BUILT && liveliness > most {
            most = liveliness;
        }
        let queryables = queryables.saturating_add(history);
        if QUERYABLE_ROWS_BUILT && queryables > most {
            most = queryables;
        }
        most
    },
>;

/// The most rows of one kind one pin reaches in the one table of entities, the room of a pin
/// ([`PinnedRoom`]): what one pin takes at once ([`PinnedSubscribers`]).
pub const PINNED_ROWS: usize = PinnedRoom::<()>::ROWS;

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

/// What a walk of the one table of entities reads of each row it passes ([`SessionTables::pin`]):
/// the rows a key's plan names, where the build keeps plans (`Pr`, the policy's
/// [`Storage::PlanPresence`]) and the walk read the plan, or nothing, each row's pattern matched
/// against the key by the walk's own rule. Where the build keeps no plan the first holds no value
/// and the whole is of no size, and a walk is the match of every row.
enum WalkRows<Pr: Presence> {
    /// The rows the key's plan names.
    Named(Pr::Record<PlannedRows>),
    /// No plan: each row's pattern is matched against the key.
    Matched,
}

impl<Pr: Presence> WalkRows<Pr> {
    /// Whether the walk on `key`, read as `facts`, reaches `row`, at `place` of the table, by
    /// its pattern: named by the key's plan, or matched against the key ([`pattern_meets`]).
    fn meets<Key: KeyBacking, S, L, T, Q, M, Lt>(
        &self,
        place: usize,
        row: &KindsRow<Key, S, L, T, Q, M, Lt>,
        key: &str,
        facts: KeyFacts,
    ) -> bool {
        match self {
            Self::Named(rows) => Pr::read(rows).contains(place),
            Self::Matched => pattern_meets(row, key, facts),
        }
    }
}

/// The count of moves the delivery plans of tables of the policy `P` are read under
/// ([`SessionTables::read_plan`]): a count where the policy keeps plans, and no byte where not.
type PlanCount<P> = <<P as Storage>::PlanPresence as Presence>::Table<u32>;

/// Move the count of moves the delivery plans are read under, where the policy `P` keeps plans:
/// it stops at `u32::MAX`, where no plan is current until it is turned
/// ([`SessionTables::turn_plans`]).
fn move_plans<P: Storage>(count: &mut PlanCount<P>) {
    if let Some(count) = <P::PlanPresence as Presence>::get_mut(count) {
        *count = count.saturating_add(1);
    }
}

/// The count of [`PlanCount`] lent to a place a row is written at ([`SubscriberPlace`]): a
/// reference where the policy `P` keeps plans, and none of any size where not, so a place of a
/// build that keeps no plan holds no pointer to a count of no bytes.
type HeldPlanCount<'a, P> = Option<<<P as Storage>::PlanPresence as Presence>::Record<&'a mut u32>>;

/// [`move_plans`] of a count lent to a place ([`HeldPlanCount`]).
fn move_held_plans<P: Storage>(count: HeldPlanCount<'_, P>) {
    if let Some(count) = count {
        let count = <P::PlanPresence as Presence>::take(count);
        *count = count.saturating_add(1);
    }
}

/// Whether the pattern of `row`, a row whose calls are handed a message, a token or a query, meets
/// `key`, read as `facts`: a row of any other kind meets no key. The three kinds match by one rule,
/// as a key no matcher takes (one with an empty chunk, or deeper than the matcher's bound) meets no
/// pattern of any of them. What a plan of the key holds for the row, whoever named the key and from
/// whichever face.
fn pattern_meets<Key: KeyBacking, S, L, T, Q, M, Lt>(
    row: &KindsRow<Key, S, L, T, Q, M, Lt>,
    key: &str,
    facts: KeyFacts,
) -> bool {
    matches!(
        row.callback.kind().facts().record,
        KindRecord::Sample | KindRecord::Token | KindRecord::Query
    ) && keyexpr_intersects_text_with(text(&row.key.key), row.facts, key, facts)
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

impl FanReach {
    /// Whether `row`, whose pattern meets the key, takes a record of this reach that came over the
    /// face of `face`: a row of the kind the record is handed to ([`handed`]) that hears it by
    /// what the row alone decides, its locality and its links of a message, its links and its
    /// asking for history of a token.
    fn hears<Key: KeyBacking, S, L, T, Q, M, Lt>(
        self,
        face: FaceLink,
        row: &KindsRow<Key, S, L, T, Q, M, Lt>,
    ) -> bool {
        match self {
            Self::Samples { remote, .. } => {
                handed(row, KindRecord::Sample)
                    && row_hears(
                        row.origin.get(),
                        row.links,
                        HeardFrom::remote_through(remote, face),
                    )
            }
            Self::Tokens { historical } => {
                handed(row, KindRecord::Token)
                    && row.links.admits(face)
                    && (!historical || row.history)
            }
        }
    }
}

/// A row of the one table of entities, over its kinds' callbacks and the latch of their form.
type KindsRow<Key, S, L, T, Q, M, Lt> = SubscriberRow<Key, Latched<Listener<S, L, T, Q, M>, Lt>>;

/// Whether `row` is of a kind whose calls are handed `record` ([`KindFacts::record`]). Each
/// reach asks it in the arm that names its record, not once before the walk: a record read ahead
/// of the walk is a loop invariant the walk would be compiled again for, once per record.
fn handed<Key: KeyBacking, S, L, T, Q, M, Lt>(
    row: &KindsRow<Key, S, L, T, Q, M, Lt>,
    record: KindRecord,
) -> bool {
    row.callback.kind().facts().record == record
}

/// Whether `fan` reaches `row`: a row that takes its record by what the row alone decides
/// ([`FanReach::hears`]) and whose pattern meets its key, read as the facts a message's fan holds; a
/// token's fan reads none of its key.
fn fan_reaches<Key: KeyBacking, S, L, T, Q, M, Lt>(
    fan: &PinnedFanOut<'_>,
    row: &KindsRow<Key, S, L, T, Q, M, Lt>,
) -> bool {
    fan.reach.hears(fan.face, row)
        && match fan.reach {
            FanReach::Samples { facts, .. } => {
                keyexpr_intersects_text_with(text(&row.key.key), row.facts, fan.key, facts)
            }
            FanReach::Tokens { .. } => keyexpr_intersects(text(&row.key.key), fan.key),
        }
}

/// What one pin of the one table of entities walks for ([`SessionTables::pin`]): a message's or
/// a peer token's fan, a peer's query, or the verdicts the matching listeners are owed. Each says
/// the record its rows' calls are handed ([`KindRecord`]) and the rule a row of that record
/// hears it by; a fan and a query keep the place the next row is looked for from across the pins
/// of one walk.
pub enum PinReach<'w, 'k> {
    /// A message's or a peer token's fan.
    Fan(&'w mut PinnedFanOut<'k>),
    /// A peer's query.
    #[cfg(all(feature = "request-query", feature = "storage-profile"))]
    Query(&'w mut crate::query::pinned::PinnedQuery<'k>),
    /// The verdicts the matching listeners are owed, one listener a pin, so each call is told the
    /// status its own pin found: `now`, the status the listener taken is owed, which its call is
    /// told.
    Verdict {
        /// The status the listener taken is owed.
        now: &'w mut bool,
        /// Whether this pin took a listener: the next looks for the next listener owed.
        taken: bool,
    },
}

impl PinReach<'_, '_> {
    /// The place the next row is looked for from. A verdict's walk looks from the table's first
    /// row at every pin, so a listener owed again while its call ran is found once it ended.
    fn next(&self) -> usize {
        match self {
            Self::Fan(fan) => fan.next,
            #[cfg(all(feature = "request-query", feature = "storage-profile"))]
            Self::Query(query) => query.reached_from(),
            Self::Verdict { .. } => 0,
        }
    }

    /// The walk goes on from `place`.
    fn resume_at(&mut self, place: usize) {
        match self {
            Self::Fan(fan) => fan.next = place,
            #[cfg(all(feature = "request-query", feature = "storage-profile"))]
            Self::Query(query) => query.resume_at(place),
            Self::Verdict { .. } => {}
        }
    }

    /// Whether a pin that walked to the table's end leaves nothing to pin: a verdict's that took a
    /// listener is pinned again, for the next listener owed.
    fn whole(&self) -> bool {
        !matches!(self, Self::Verdict { taken: true, .. })
    }

    /// Whether the walk reaches `row`, at `place` of the table of `tables`: a fan's a row that takes
    /// its record by what the row alone decides ([`FanReach::hears`]) and whose pattern meets the
    /// key as `rows` reads it ([`WalkRows::meets`]); a query's a queryable by the rule of every
    /// fan-out of a peer's query; a verdict's the first listener owed a status and no row after
    /// it, the status recorded as told as the listener is taken, as its call is told it.
    // Out of line: inlined, the walk's loop is compiled again for each kind of reach, its kind
    // being the same at every row.
    #[inline(never)]
    fn reaches<F: RowCallbacks, P: Storage>(
        &mut self,
        tables: &SessionTables<F, P>,
        place: usize,
        row: &Subscriber<F, P>,
        rows: &WalkRows<P::PlanPresence>,
    ) -> bool {
        match self {
            Self::Fan(fan) => match rows {
                WalkRows::Named(rows) => {
                    <P::PlanPresence as Presence>::read(rows).contains(place)
                        && fan.reach.hears(fan.face, row)
                }
                WalkRows::Matched => fan_reaches(fan, row),
            },
            #[cfg(all(feature = "request-query", feature = "storage-profile"))]
            Self::Query(query) => {
                handed(row, KindRecord::Query) && query.reaches(queryable_ref(row))
            }
            Self::Verdict { now, taken } => {
                if *taken {
                    return false;
                }
                let Some((listener, owed)) = tables.owed_status(row) else {
                    return false;
                };
                listener.told.set(owed);
                **now = owed;
                *taken = true;
                true
            }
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
            planned: None,
            reach: FanReach::Tokens { historical },
            class: None,
            ungated: false,
            reaches_none: false,
            face: FaceLink::UNNAMED,
            next: 0,
        }
    }

    /// The walk of the subscribers a peer's message on `key` reaches, as [`Self::new`], over what
    /// the key's delivery plan named as the message was read, `planned`, where the peer named a key
    /// it declared by its id alone ([`SessionTables::read_plan`]). `None` is [`Self::new`]'s walk.
    pub fn of_peer(key: &'k str, class: Option<ClassId>, planned: Option<Planned>) -> Self {
        Self {
            planned,
            ..Self::new(key, class)
        }
    }

    /// This walk, of a message or a token that came over the face of `face`: a row whose links
    /// do not admit that face is not reached. A message of the session's own is heard by no
    /// face, and is reached whatever this says.
    pub fn through(self, face: FaceLink) -> Self {
        Self { face, ..self }
    }

    /// [`SessionTables::pin_subscribers`] of a message's fan over the rows the tables told a
    /// [`RowsPublished`] of, by a reader that does not hold them: `rows` each row told and not
    /// withdrawn, with its place, in the order of their places, and `gate_open` what the tables
    /// told of their key gate. Whether the walk reached the last row, as a pin says; `None`, with
    /// nothing of the walk moved, for a fan this does not walk: a peer token's, whose rows are not
    /// told, one read off its key's plan, which the tables hold, and a peer's message not put to
    /// the gate yet where the gate asks something of it, since asking counts on the gate, which
    /// only the tables' holder writes. The caller pins those with the tables held.
    pub fn pin_published<'r, Key, S, L, T, Q, M, Lt, C>(
        &mut self,
        gate_open: bool,
        rows: impl IntoIterator<
            Item = (
                usize,
                &'r SubscriberRow<Key, Latched<Listener<S, L, T, Q, M>, Lt>>,
            ),
        >,
        calls: &mut impl crate::bounded::PinRoom<C>,
        mut begin: impl FnMut(&Latched<Listener<S, L, T, Q, M>, Lt>) -> Option<C>,
    ) -> Option<bool>
    where
        Key: KeyBacking + 'r,
        S: 'r,
        L: 'r,
        T: 'r,
        Q: 'r,
        M: 'r,
        Lt: 'r,
    {
        if !matches!(self.reach, FanReach::Samples { .. }) {
            return None;
        }
        if self.planned.is_some() {
            return None;
        }
        if self.ungated {
            if !gate_open {
                return None;
            }
            self.ungated = false;
        }
        if self.reaches_none {
            return Some(true);
        }
        for (place, row) in rows {
            if place < self.next || !fan_reaches(self, row) {
                continue;
            }
            if calls.room_left() == 0 {
                self.next = place;
                return Some(false);
            }
            if let Some(call) = begin(&row.callback) {
                let kept = calls.put(call).is_ok();
                debug_assert!(kept, "room for the call was found before it began");
            }
            self.next = place.saturating_add(1);
        }
        Some(true)
    }

    fn from_origin(key: &'k str, remote: bool, class: Option<ClassId>) -> Self {
        let facts = KeyFacts::of(key);
        Self {
            key,
            planned: None,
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
        origin: row.origin.get(),
        links: row.links,
        complete: row.complete.get(),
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
    if SubscriberCallback::<F>::READS_ROW_IN_PLACE {
        for (_, handle, row) in rows.read().live_handles() {
            let Some(callback) = row.callback.queries() else {
                continue;
            };
            f(
                queryable_ref(row),
                handle.tag(),
                RowAccess::InPlace(callback, RowPlace::of(&row.callback)),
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
                origin: row.origin.get(),
                links: row.links,
                complete: row.complete.get(),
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
        if SubscriberCallback::<F>::READS_ROW_IN_PLACE {
            let row = self.0.into_read().get(handle.tag())?;
            Some((
                handle,
                RowAccess::InPlace(row.callback.tokens()?, RowPlace::of(&row.callback)),
            ))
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
        if SubscriberCallback::<F>::READS_ROW_IN_PLACE {
            for (_, handle, row) in self.0.read().live_handles() {
                let Some(callback) = row.callback.tokens() else {
                    continue;
                };
                if token_reaches(row, keyexpr, historical) && admits(row.links) {
                    deliver(
                        handle.tag(),
                        RowAccess::InPlace(callback, RowPlace::of(&row.callback)),
                    );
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
}

#[cfg(feature = "entity-change")]
pub mod change;
mod get_end;
mod get_row;
pub mod own_key;
mod plans;
mod row_fact;

pub use get_end::{EndsGets, GetsPicked, TakenGet};
pub use get_row::{GetFate, GetRow, GetsOwner, GET_ROW_FEATURES};
pub use plans::{KeyPlan, PlanRead, Planned, PlannedRows};
pub mod told;

#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod went;
