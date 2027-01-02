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
use core::hint::cold_path;
use core::num::NonZeroU64;
// Chosen by what the target has and not by the profile, since the module is built on every core:
// one with no compare-and-swap (`thumbv6m`) takes `portable-atomic`'s, which the crate depends on
// for every core with no 64-bit atomic, and so for that one. Only a word the heap profile keeps
// is updated by a loop.
#[cfg(all(feature = "alloc", not(target_has_atomic = "32")))]
use crate::atomic_update::TryUpdate;
#[cfg(all(target_has_atomic = "32", not(feature = "model")))]
use core::sync::atomic::AtomicU32;
#[cfg(not(target_has_atomic = "32"))]
use portable_atomic::AtomicU32;
// The word the model checker searches the accesses of.
#[cfg(feature = "model")]
use crate::atomic::AtomicU32;

use crate::bounded::KeyPlans;
use crate::bounded::{
    ByteBacking, Described, KeyBacking, KeyFound, KeyLength, KeyMaker, KeyUnkept, Profile, Region,
    RegionLines, RowCount, RowCounts, SlotsLie, Storage, ZeroEmpty,
};
use crate::caps;
use crate::declare_form::RetractionKey;
use crate::declare_refusal::Retraction as Undeclared;
use crate::key_gate::{ClassId, KeyGate};
use crate::keyexpr_match::{
    keyexpr_intersects, keyexpr_intersects_asked, keyexpr_intersects_known, AskedKey, KeyFacts,
};
use crate::link_restriction::{FaceLink, RowLinks};
use crate::locality::Locality;
use crate::named_key::{NamedKey, Prefix};
use crate::policy::{
    ConsolidationTie, DeclaredKeyAnnounce, DeclaredKeyRetire, RedeclaredKeyAnnounce, SessionPolicy,
};
use crate::policy_binding::{Bound, PolicyValue};
use crate::pubsub::{
    admit_from_peer, any_local_match, fire_into_planned, row_hears, Admission, HeardFrom, RowRef,
    SubscriberRows, SubscriberRowsView,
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
    CallLatch, EntityCallback, Latched, Listener, ListenerKind, OutlivedKind, RowCall, RowCallback,
    RowLatch,
};
use crate::session_zid::SessionZid;
use crate::sink::{RowAccess, RowPlace};
use crate::slot_map::{
    Entry, Handle, Removal, RowLayout, SlotMap, SlotRows, Slots, SlotsLend, SlotsMut, SlotsRef,
    Vacant, MAX_SLOTS,
};
use crate::wire_id::{EntityId, ExprId, RequestId};
use crate::wire_key::MappedId;
use own_key::FilterAsk;
use row_fact::RowFact;
use told::{FaceMarks, Quota, RowTold, Telling, ToldAll, ToldOn, ToldTable};

/// What `$answer` answers, or the call ends with `$refusal`, made of why it was refused. The refusal
/// is said cold where it is branched to: its lines lie behind the body that runs, which a closure
/// handed the refusal cannot say of its caller's branch.
macro_rules! or_refuse {
    ($answer:expr, $why:pat => $refusal:expr) => {
        match $answer {
            Ok(answer) => answer,
            Err($why) => {
                cold_path();
                return Err($refusal);
            }
        }
    };
}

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
        let generation = word_generation(word);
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

/// The whole generation an entity's word holds of its row.
const fn word_generation(word: u64) -> u32 {
    (word >> ENTITY_WORD_GENERATION_SHIFT) as u32
}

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

/// The pending gets' rows at the build's bound of them, every get, a query or a liveliness snapshot,
/// a row of the one table.
pub type PendingGetSlots<T> = SlotRows<T, { caps::MAX_PENDING_QUERIES }>;

/// The build's bound of the pending gets, the rows of their table ([`PendingGetSlots`]).
pub const PENDING_GET_ROWS: usize = PendingGetSlots::<()>::ROWS;

/// What a pending get is: what answers it, and the id each leg's ask carries.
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
    type Told: told::ToldState;
    /// The column of a pending get's row keeping what its legs still owe: the faces that owe it a
    /// Final ([`crate::get_legs::OwedLegs`]), a bit for each place of the engine's face table, of no
    /// word for tables that hold no get's legs.
    type GetLegs: crate::get_legs::LegColumn;
    /// How many of that column's places, from the first, are links': whoever holds one of the others
    /// is asked under no narrow id ([`SessionTables::keep_requests_to`]).
    const LINK_PLACES: usize = usize::MAX;
    /// Where the tables tell of each subscriber's row as it is written and before it goes, for a
    /// reader that walks a message's fan while another holds the tables
    /// ([`PinnedFanOut::pin_published`]): [`Unpublished`] for tables read by their holder alone.
    type Published<Row>: RowsPublished<Row>;
    /// The ticks of the driver's clock in a millisecond, on tables a subscriber's column may ask gets
    /// of ([`GetsOwner::of_column`]), whose time counts from their last answer; 0 on tables with
    /// none, where every get is over at its deadline.
    const PATIENCE_TICKS: u64 = 0;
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

    /// What a row of a kind that calls nothing (the session's own token) keeps in place of a
    /// callback: `N` where the kind is kept, and a type of no value where it is not, so a row's
    /// variant of it takes no room ([`Listener::Token`]).
    type Uncalled<N: RowCallback + fmt::Debug + Default>: RowCallback + fmt::Debug;

    /// What a new row of it keeps, where the kind is kept; `None` where it is not, which refuses the
    /// row.
    fn uncalled<N: RowCallback + fmt::Debug + Default>() -> Option<Self::Uncalled<N>>;

    /// What a row of that kind keeps.
    fn uncalled_note<N: RowCallback + fmt::Debug + Default>(callback: &Self::Uncalled<N>) -> &N;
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

    type Uncalled<N: RowCallback + fmt::Debug + Default> = N;

    fn uncalled<N: RowCallback + fmt::Debug + Default>() -> Option<N> {
        Some(N::default())
    }

    fn uncalled_note<N: RowCallback + fmt::Debug + Default>(callback: &N) -> &N {
        callback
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

    type Uncalled<N: RowCallback + fmt::Debug + Default> = core::convert::Infallible;

    fn uncalled<N: RowCallback + fmt::Debug + Default>() -> Option<core::convert::Infallible> {
        None
    }

    fn uncalled_note<N: RowCallback + fmt::Debug + Default>(
        callback: &core::convert::Infallible,
    ) -> &N {
        match *callback {}
    }
}

/// What the faces' tables answer about what their peers declared.
pub trait PeerDeclarations {
    /// Whether any face's peer declared an entity `plane` counts on a key that reaches `key`.
    fn declares(&self, plane: Plane, key: &str) -> bool;

    /// [`Self::declares`] of the faces whose peer is the node `node` names alone, compared as
    /// [`crate::peer_target::names_node`] compares a node: what a write filter addressed to one
    /// node counts ([`WriteFilterRow::node`]). `false` where no face's peer is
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

    /// [`Self::declares`] for an entity's write filter, `aggregated` the faces whose peers ended their
    /// answer to its Interest, where that asked them for an aggregated answer, as a zenoh-pico
    /// client's publisher and querier ask: the same answer unless the session reads such a face by
    /// another rule (the `aggregate-filter-match` policy). Until a peer ended its answer to this
    /// filter, what it declared is no aggregate of it, whatever it answered another. One question for
    /// either filter, so each reader of a verdict holds one read of the peers.
    fn declares_asked(&self, plane: Plane, key: &str, _aggregated: Option<FaceMarks>) -> bool {
        self.declares(plane, key)
    }

    /// Whether the peer of a face that is up, that `links` admits and, with `node`, that is that node,
    /// is still to say it told all it holds, which `told_all` tells: a match of its may be on its way,
    /// so a write is not held back for want of one.
    fn untold(&self, told_all: ToldAll, links: RowLinks, node: Option<&[u8]>) -> bool;

    /// Whether a face that is up, that `links` admits and, with `node`, whose peer is that node, is
    /// on a link that states no write is held back from it
    /// (`crate::link_settings::LinkWriteFilter::Off`): a write is let through for it whatever the
    /// peers declared.
    #[cfg(feature = "link-write-filter")]
    fn unfiltered(&self, _links: RowLinks, _node: Option<&[u8]>) -> bool {
        false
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

    fn untold(&self, _told_all: ToldAll, _links: RowLinks, _node: Option<&[u8]>) -> bool {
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

    /// The declaration whose hold the declaring caller hands the row ([`OwnDeclaration::handed`])
    /// with where its row lies, `None` when it hands none.
    fn handed(&self) -> Option<(KeyexprHandle, core::ptr::NonNull<KeyexprFacts>)> {
        let own = self.own?;
        Some((own.handle, own.handed?))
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
    /// Where its row lies ([`KeyexprRow::held_at`]) when the caller hands the entity's row
    /// the hold it took of it, which the entity's row keeps as its own: the declaration is found
    /// once, by the take of that hold, and stands while it does. `None` when it hands none.
    pub handed: Option<core::ptr::NonNull<KeyexprFacts>>,
}

impl OwnDeclaration {
    /// `handle`, of which the row takes a hold of its own.
    pub const fn held(handle: KeyexprHandle) -> Self {
        Self {
            handle,
            handed: None,
        }
    }

    /// The declaration `declared` took a hold of, which the caller hands the row.
    pub const fn handed(declared: KeyexprDeclared) -> Self {
        Self {
            handle: declared.handle,
            handed: Some(declared.at),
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
    /// The key, named by the declaration of the entity's own key its row holds
    /// ([`EntityKey::named`]), which need not be the one its announcement names: whole where the
    /// row holds none, or that one no longer stands.
    Own,
}

/// An entity's key, as its row keeps it.
#[derive(Debug)]
pub struct EntityKey<Key> {
    key: Key,
    /// The declaration the key was named by as the entity was made: named while it stands and is
    /// told, held by its own holders and not by the row ([`Self::holds`]).
    prefix: Option<KeyexprHandle>,
    /// The declaration of the entity's own key, the one the row holds where it has one: the one
    /// the form states, which the entity's retraction names ([`Retraction::Own`]) after every
    /// other holder may have let it go.
    named: Option<KeyexprHandle>,
    retraction: Retraction,
    /// What [`KeyFacts`] reads of the key, read once at the declaration so that a sample or a query
    /// matched against it does not scan the key again. In the bytes the key's other fields leave, so
    /// the row has room for the faces it was told to.
    facts: KeyFacts,
    /// What its retraction names beside its id, or for one retracted by its id alone the form it was
    /// announced in, which a group is told it by, written as its row goes owing it ([`told`]): the
    /// declaration it names may go before the last face takes the retraction.
    went: WentNamed,
}

/// A retraction's names as the row that went keeps them ([`RetractionKey::words`]), in bytes the row's
/// other fields leave: of none in a build whose rows owe no retraction (`told-rows`).
#[derive(Debug)]
struct WentNamed([Cell<u16>; if cfg!(feature = "told-rows") { 2 } else { 0 }]);

impl WentNamed {
    /// Of a row that stands.
    const fn stands() -> Self {
        Self([const { Cell::new(0) }; if cfg!(feature = "told-rows") { 2 } else { 0 }])
    }

    /// The row went, its retraction naming `names`.
    #[cfg(feature = "told-rows")]
    fn set(&self, names: RetractionKey) {
        for (cell, word) in self.0.iter().zip(names.words()) {
            cell.set(word);
        }
    }

    /// What its retraction names.
    fn get(&self) -> RetractionKey {
        let mut words = [0; 2];
        for (word, cell) in words.iter_mut().zip(&self.0) {
            *word = cell.get();
        }
        RetractionKey::of_words(words)
    }
}

impl<Key: KeyBacking> EntityKey<Key> {
    /// The declaration and the rest of the key its row, which went, named it by ([`Self::went`]).
    fn went_named(&self) -> (ExprId, &str) {
        self.went.get().names(self.as_str())
    }

    /// The key.
    pub fn as_str(&self) -> &str {
        self.key.as_str()
    }

    /// The session's own token `id`, whose row keeps this key.
    #[cfg(feature = "storage-profile")]
    pub fn token(&self, id: EntityId) -> crate::declare::liveliness_subscriber::KnownToken<'_> {
        crate::declare::liveliness_subscriber::KnownToken::of_row(u64::from(id), &self.key)
    }

    /// The key to ask of others, with what its row read of it as it was declared.
    pub fn asked(&self) -> AskedKey<'_> {
        AskedKey::known(self.key.as_str(), self.facts)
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

    /// The one declaration the row holds: the entity's own key's where it has one, else the one
    /// its key is named by, as zenoh-pico's subscription holds its own declared key alone and reads
    /// the caller's only to announce it (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `_z_wireexpr_t wire_expr = _z_declared_keyexpr_alias_to_wire(keyexpr, _Z_RC_IN_VAL(zn));`).
    /// Its key's other declaration is named while it stands and held by its own holders.
    pub fn holds(&self) -> Option<KeyexprHandle> {
        self.named.or(self.prefix)
    }

    /// What its retraction names beside the id, as the declaration stated it: nothing, `wire`, the
    /// form it is announced in, or `own`, the form the declaration of the entity's own key names
    /// it in.
    fn retraction_names(
        &self,
        wire: RetractionKey,
        own: impl FnOnce() -> RetractionKey,
    ) -> Option<RetractionKey> {
        match self.retraction {
            Retraction::ById => None,
            Retraction::AsAnnounced => Some(wire),
            Retraction::Own => Some(own()),
        }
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
/// `OnWire` ([`SessionTables::tell_keyexpr`]), a write filter's under `at-first-match` only once a
/// peer declares what it names ([`SessionTables::held_back_for`]), and only to `Matched` where the
/// session tells it to the peers that do alone ([`SessionTables::tells_by_match`]); and one moved
/// for a declaration no peer is told yet is held back again until it is
/// ([`SessionTables::untell_keyexprs`]); its last holder's going removes it, or keeps a told one
/// `Retired` as `declared-key-retire` says, until the next declaration of its key holds it again
/// (`SessionTables::stage_held`). Only a declaration past `Local` names a key on the wire
/// ([`KeyDeclarationRow::told`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyexprStage {
    /// Declared in the session alone: no peer was told it, so a key it begins is sent whole.
    Local,
    /// Told to the peers, which name a key it begins by its id.
    OnWire,
    /// Told to the peers and held by no one: still declared to them, its id kept from every other
    /// key, until the session closes or the table needs its row.
    Retired,
    /// Told to the links whose peer declared what it names, and to no other: a key it begins is
    /// named by its id to a face that was told it ([`SessionTables::is_told`]) and sent whole to
    /// any other, until an entity's own declaration names it on every link.
    Matched,
}

impl KeyexprStage {
    /// Whether a declaration here was told by match where the session tells its keys so
    /// ([`SessionTables::tells_by_match`]): one the peers keep past its last holder was told as it
    /// was, to whichever links.
    fn told_by_match(self) -> bool {
        matches!(self, Self::Matched | Self::Retired)
    }
}

/// Whether a told declaration is ever kept `Retired` in this build: where `declared-key-retire`
/// may be `at-close`, or where a close's undeclarations retire the keys they let go of
/// (`close-undeclarations`). zenoh-pico keeps no such row: its last holder's going sends the key's
/// undeclaration (`vendor/zenoh-pico/src/net/primitives.c` @
/// `z_result_t _z_undeclare_resource(_z_session_t *zn, uint16_t rid) {`), so where neither holds
/// no row is retired, and neither the revival of one nor the eviction of one is linked.
pub const RETIRES: bool = cfg!(feature = "close-undeclarations")
    || DeclaredKeyRetire::DOMAIN.contains_index(DeclaredKeyRetire::AtClose as usize);

/// Whether a declaration is ever held back in this build until a peer declares what it names:
/// where `declared-key-announce` may be `at-first-match`. Where it may not, nothing reads the
/// peers' declarations for a held-back key.
pub const HOLDS_FOR_MATCH: bool =
    DeclaredKeyAnnounce::DOMAIN.contains_index(DeclaredKeyAnnounce::AtFirstMatch as usize);

/// What a declaration answers of a key that may wait for a peer's match: held in no byte, and
/// never so, in a build that holds none back ([`HOLDS_FOR_MATCH`]), so an answer handed out of line
/// is neither carried nor asked there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OfMatch([bool; HOLDS_FOR_MATCH as usize]);

impl OfMatch {
    /// `so`, where the build holds a key back at all.
    #[inline(always)]
    pub const fn new(so: bool) -> Self {
        Self([so; HOLDS_FOR_MATCH as usize])
    }

    /// Whether it is so.
    #[inline(always)]
    pub fn get(self) -> bool {
        matches!(self.0.first(), Some(true))
    }
}

/// What the session's policies, and a close it began, say of its declarations' life on the wire
/// ([`KeyexprStage`]). Each policy is held as the session's policy holds it ([`Bound`]), so one the
/// build fixes to a value is held in no byte and read as a constant, and the branches of its other
/// values are compiled out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct KeyexprRules {
    /// `declared-key-announce`: `at-first-entity` and `at-first-match` make a new declaration
    /// `Local`.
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
        if self.announce.get() == DeclaredKeyAnnounce::AtDeclare {
            KeyexprStage::OnWire
        } else {
            KeyexprStage::Local
        }
    }

    /// Whether a held-back declaration that no entity's declaration names goes on the wire once a
    /// peer declares what it names.
    fn waits_for_match(self) -> bool {
        HOLDS_FOR_MATCH && self.announce.get() == DeclaredKeyAnnounce::AtFirstMatch
    }

    /// Whether a told declaration's last holder retires it rather than retracting it.
    fn retires(self) -> bool {
        RETIRES
            && (self.retire.get() == DeclaredKeyRetire::AtClose
                || (cfg!(feature = "close-undeclarations") && self.close_begun))
    }

    /// Whether a told declaration held once more is told again.
    fn again(self) -> bool {
        self.redeclared.get() == RedeclaredKeyAnnounce::Again
    }
}

/// A key expression the session declares: its key and where it stands toward the peers. Its id,
/// links and holders are in the head its slot keeps beside it ([`KeyexprHead`]), which a holder
/// reaches with no lock of the session; the two are read together as a [`KeyexprRow`].
#[derive(Debug)]
pub struct KeyDeclarationRow<Key> {
    key: Key,
    /// Written through the shared row: a holder's pointer to the row's slot
    /// ([`KeyexprRow::held_at`]) outlives the table's borrow of it, and a `&mut` of the row would
    /// end what the pointer may reach. The session's lock orders every access.
    stage: core::cell::Cell<KeyexprStage>,
    /// Whether its id is the one the dictionary every node holds names the key by
    /// ([`KeyIdRule::own_id`]): a peer that names keys by those ids is told nothing of it.
    #[cfg(feature = "shared-key-ids")]
    in_dictionary: bool,
    /// The faces the declaration was told to, and its going while one of them is owed its retraction.
    faces: RowTold,
}

impl<Key> KeyDeclarationRow<Key> {
    /// Where the declaration stands toward the peers.
    pub fn stage(&self) -> KeyexprStage {
        self.stage.get()
    }

    /// Whether the peers were told the declaration, so its id may name a key on the wire: every one
    /// its links admit, unless it is told by match ([`Self::by_match`]).
    pub fn told(&self) -> bool {
        self.stage() != KeyexprStage::Local
    }

    /// Whether the declaration is told to the links of the peers that declared what it names alone
    /// ([`KeyexprStage::Matched`]), so a face is asked whether it was told it before its id names a
    /// key there.
    pub fn by_match(&self) -> bool {
        HOLDS_FOR_MATCH && self.stage() == KeyexprStage::Matched
    }

    /// Whether every peer that stands holds it by the dictionary: it is one the dictionary names, and
    /// each of them holds that ([`SessionTables::held_by_peers`]).
    fn held_by_all(&self, held_by_peers: bool) -> bool {
        #[cfg(feature = "shared-key-ids")]
        let held = self.in_dictionary && held_by_peers;
        #[cfg(not(feature = "shared-key-ids"))]
        let held = held_by_peers;
        held
    }

    /// Whether a link that stands may lack the declaration though it was told: it was told by match,
    /// and is none every peer holds ([`Self::held_by_all`]).
    fn told_in_part(&self, held_by_peers: bool) -> bool {
        self.by_match() && !self.held_by_all(held_by_peers)
    }
}

impl<Key: KeyBacking> KeyDeclarationRow<Key> {
    /// The key.
    pub fn key(&self) -> &str {
        self.key.as_str()
    }
}

/// A declaration's row read with the head its slot keeps beside it ([`KeyexprHead`]): what the
/// table reads of a declaration, its key and stage of the row ([`KeyDeclarationRow`], which it
/// derefs to), its id, links and holders of the head. `Len` is the integer its key's length is
/// kept in ([`Storage::KeyLen`]).
///
/// One pointer, the head's, by which the row is read back at its fixed place in the slot
/// ([`RowCell::row_by_head`](crate::slot_map::RowCell::row_by_head)), so a lookup that answers
/// one with its handle answers in two words.
pub struct KeyexprRow<'a, Key, Len = caps::KeyLen> {
    /// By the pointer of the row's slot, which reaches the whole slot: what a holder keeps
    /// ([`Self::held_at`]) and reads the row back by ([`SessionTables::row_held`]).
    head: core::ptr::NonNull<KeyexprHead<Len>>,
    row: core::marker::PhantomData<&'a KeyDeclarationRow<Key>>,
}

impl<Key, Len> Clone for KeyexprRow<'_, Key, Len> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<Key, Len> Copy for KeyexprRow<'_, Key, Len> {}

impl<'a, Key, Len> KeyexprRow<'a, Key, Len> {
    /// The live row whose slot keeps `head`, as a face of its table handed it, by a pointer that
    /// reaches the whole slot, for as long as the table is borrowed.
    fn by_head(head: core::ptr::NonNull<KeyexprHead<Len>>) -> Self {
        Self {
            head,
            row: core::marker::PhantomData,
        }
    }

    /// The row.
    pub fn row(&self) -> &'a KeyDeclarationRow<Key> {
        // SAFETY: the head of a live row's slot, handed by a face of its table by a pointer that
        // reaches the whole slot (`Self::of`), whose borrow keeps the row standing and unchanged
        // but for its stage's cell for `'a`.
        unsafe {
            crate::slot_map::RowCell::<KeyexprHead<Len>, KeyDeclarationRow<Key>>::row_by_head(
                self.head,
            )
            .unwrap_unchecked()
        }
    }
}

impl<Key, Len> core::ops::Deref for KeyexprRow<'_, Key, Len> {
    type Target = KeyDeclarationRow<Key>;

    fn deref(&self) -> &KeyDeclarationRow<Key> {
        self.row()
    }
}

impl<'a, Key, Len: crate::bounded::KeyLength> KeyexprRow<'a, Key, Len> {
    /// The live row a table's face handed with the head `head` its slot keeps
    /// ([`SlotsRef::get_headed`]), read back by the head.
    fn of(
        (handle, _, head): (
            KeyexprHandle,
            &'a KeyDeclarationRow<Key>,
            core::ptr::NonNull<KeyexprHead<Len>>,
        ),
    ) -> (KeyexprHandle, Self) {
        (handle, Self::by_head(head))
    }

    /// The row's slot by its address, as a holder keeps it: the facts it reads there, in a pointer
    /// taken of the whole slot, so the row's key is read by it too ([`SessionTables::row_held`]).
    pub fn held_at(&self) -> core::ptr::NonNull<KeyexprFacts> {
        self.head.cast()
    }

    /// What a holder reads and counts at the slot's address ([`KeyexprHead`]).
    pub fn head(&self) -> &'a KeyexprHead<Len> {
        // SAFETY: the head of the live row's slot, which the table's borrow keeps standing for
        // `'a`; its parts but the count are written only as a row is put in the slot, and the
        // count only atomically.
        unsafe { self.head.as_ref() }
    }

    /// The count of the declaration's holders ([`KeyexprHead::count`]).
    pub fn count(&self) -> &'a KeyexprCount {
        self.head().count()
    }

    /// The id the wire names it by.
    pub fn id(&self) -> ExprId {
        self.head().id()
    }

    /// Its holders: the declarations of the program and the entities that name it.
    pub fn holds(&self) -> KeyexprHolds {
        self.head().holds()
    }

    /// The links the declaration is told to: every link for one declared on none.
    pub fn links(&self) -> RowLinks {
        self.head().links()
    }

    /// The faces the declaration is told to.
    pub fn told_on(&self) -> ToldOn {
        let on = ToldOn::from(self.links());
        #[cfg(feature = "shared-key-ids")]
        let on = on.of_key(self.row().in_dictionary);
        on
    }
}

impl<'a, Key: KeyBacking, Len> KeyexprRow<'a, Key, Len> {
    /// The key, for as long as the row is read.
    pub fn key(&self) -> &'a str {
        self.row().key()
    }
}

/// A declaration's row reached by a holder at its slot's address ([`SessionTables::row_held`]),
/// with no lock of the session: its head, which stands while the tables do, and its key, which is
/// read only while the declaration is held.
pub struct KeyexprHeld<'a, Key, Len = caps::KeyLen> {
    head: core::ptr::NonNull<KeyexprHead<Len>>,
    kind: core::marker::PhantomData<(&'a KeyDeclarationRow<Key>, &'a KeyexprHead<Len>)>,
}

impl<'a, Key: KeyBacking, Len> KeyexprHeld<'a, Key, Len> {
    /// What the slot keeps for its holders ([`KeyexprHead`]): the held declaration's own, retracted
    /// or not, since its slot is freed only by its last hold, and the count written only atomically.
    pub fn head(&self) -> &'a KeyexprHead<Len> {
        // SAFETY: the head of a slot of tables that stand for `'a` (`row_held`'s contract).
        unsafe { self.head.as_ref() }
    }

    /// The key: read only while the declaration is held, which `row_held`'s caller holds it for.
    pub fn key(&self) -> &'a str {
        // SAFETY: `row_held`'s contract: the declaration is held for `'a`, so the slot holds its row,
        // which the pointer, taken of the whole slot, reaches.
        let row = unsafe {
            crate::slot_map::RowCell::<KeyexprHead<Len>, KeyDeclarationRow<Key>>::row_by_head(
                self.head,
            )
            .unwrap_unchecked()
        };
        row.key()
    }
}

/// The part of a key expression declaration a holder reaches by its slot's address, with no lock
/// of the session: the declaration's id, the length of its key, its count of holders and the tables
/// the row lies in, kept by the slot beside its row ([`SlotHead`](crate::slot_map::SlotHead)), so
/// a row put in the slot or taken out of it writes none of its bytes. The address stays the slot's
/// on every policy: a table placed in a region or lent at the open keeps its rows where they are,
/// and a growable one keeps them in chunks that are only ever added (`Chunked`).
///
/// The count is written only atomically, from the slot's making on, and the parts beside it only as
/// a declaration is put in the slot, apart from the count's bytes. A declaration is put only in a
/// slot no hold counts: a retraction that takes a declaration whatever holds it marks its count and
/// keeps its slot, row and all, out of every lookup until its last hold is given back
/// ([`SessionTables::retract_keyexpr`]), so what a holder reads at the row is its own
/// declaration's, which no one writes while it holds it.
///
/// The count is the declaration's one count: the table's own declarations and entities take and
/// give back holds of it under the session's lock, and a holder that keeps the row's address takes
/// and gives back its own at its count ([`KeyexprCount`]), by the row it holds. The last hold is
/// let go of only by the table ([`SessionTables::let_go_of_keyexpr`]), which removes the row and
/// has the declaration retracted, or frees the slot of one retracted already.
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

    /// The count at `at`, reached by its own place alone, apart from the facts beside it: what a
    /// hold reads as it gives itself back, past which its slot may be freed and a later
    /// declaration's facts written beside the count, which is written only atomically.
    ///
    /// # Safety
    /// `at` is where a declaration's facts lie ([`KeyexprRow::held_at`]), in tables that stand
    /// for `'a`.
    pub unsafe fn count_at<'a>(at: core::ptr::NonNull<KeyexprFacts>) -> &'a KeyexprCount {
        // SAFETY: the caller's; the count is an atomic word, written only atomically while its slot
        // stands.
        unsafe { &*core::ptr::addr_of!((*at.as_ptr()).count) }
    }

    /// The id the wire names the declaration by, retracted or not: one a retraction or the
    /// session's close marked names nothing on the wire ([`KeyHold::mapping_id`]).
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

impl<Len: crate::bounded::KeyLength> crate::slot_map::SlotHead for KeyexprHead<Len> {
    /// The head of a slot that held no declaration: held by none at no generation.
    fn fresh() -> Self {
        Self {
            count: KeyexprCount(AtomicU32::new(0)),
            id: 0,
            links: RowLinks::ANY,
            key_len: Len::ZERO,
            table: 0,
        }
    }
}

impl<Len: crate::bounded::KeyLength> KeyexprHead<Len> {
    /// Write the head at `head` for a declaration of `id` on a key of `key_len` bytes told to
    /// `links` in the tables at `table`, each part where it lies and the count left as it is: held
    /// by none until the table takes its first hold at the generation of the row it puts in the slot
    /// ([`KeyexprCount::first_hold`]), so a hold kept of the slot's last declaration takes and gives
    /// back nothing in between, and races no write here.
    ///
    /// # Safety
    /// `head` is the head of a slot the table took for a row ([`Vacant::head`]), whose row it has
    /// not put yet.
    unsafe fn put(
        head: core::ptr::NonNull<Self>,
        id: ExprId,
        key_len: Len,
        links: RowLinks,
        table: usize,
    ) {
        let head = head.as_ptr();
        // SAFETY: the caller's: the head of a slot that holds no row, and that no hold counts, since
        // a retracted declaration's slot is freed by its last hold alone, so its parts but the count
        // no one reads meanwhile; each is written where it lies, apart from the count's bytes.
        unsafe {
            core::ptr::addr_of_mut!((*head).id).write(id);
            core::ptr::addr_of_mut!((*head).links).write(links);
            core::ptr::addr_of_mut!((*head).key_len).write(key_len);
            core::ptr::addr_of_mut!((*head).table).write(table);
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
        // SAFETY: the facts' fields lie in this `repr(C)` head at the facts' own offsets (asserted
        // beside `new`). The facts' bytes past their last field may be the head's key length, which
        // no one writes while the row stands, so the shared read over them aliases no write.
        unsafe { &*core::ptr::from_ref(self).cast::<KeyexprFacts>() }
    }

    /// The links the declaration is told to: every link for one declared on none.
    fn links(&self) -> RowLinks {
        self.links
    }
}

/// A declaration's count of holders at its row's address ([`KeyexprHead`]), in one word of the
/// machine's atomic width: the mark of a retraction in its top bit, the low 15 bits of the
/// generation of the row's slot below it, and the count in the lower half. A hold taken or given
/// back here is of the declaration its holder took it of, and none is taken of one marked.
///
/// A counted hold meets no other declaration in its slot, which only its last hold frees; the
/// generation tells apart the handle of an earlier declaration of the slot, which a holder that
/// gave its hold back may still name, through the 32768 declarations the slot takes after it.
#[derive(Debug)]
pub struct KeyexprCount(AtomicU32);

/// Why a declaration's row took no more hold at its address ([`KeyexprCount::retain`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowHoldRefused {
    /// The count holds as many holders as it can.
    Full,
    /// The row holds no declaration at the generation asked, or one marked: its last holder let go
    /// of it, or a retraction or the session's close took it whatever held it.
    Released,
}

impl KeyexprCount {
    /// The bit of a word whose declaration a retraction or the session's close took whatever held
    /// it.
    const RETRACTED: u32 = 1 << 31;

    /// The bits of the generation a word keeps, below its mark.
    const GENERATION: u16 = 0x7fff;

    /// The table's first hold of the declaration it put in `row`, at `row`'s generation, unmarked.
    fn first_hold(&self, row: KeyexprHandle) {
        self.0.store(
            Self::word(Self::generation_of(row), 1),
            core::sync::atomic::Ordering::Release,
        );
    }

    /// Mark the declaration retracted whatever holds it, the holds counted left as they are: a
    /// holder at the address takes no more hold of it and reads no id of it, and gives its own back
    /// as before, the last to the table. Whether its slot is to stay for them: a hold is counted,
    /// or the session's close emptied the count of holders it counts no more ([`Self::close`]). A
    /// count that holds none stays so, since no holder at the address takes the first.
    fn retract(&self) -> bool {
        let was = self
            .0
            .fetch_or(Self::RETRACTED, core::sync::atomic::Ordering::AcqRel);
        Self::holds_of(was) > 0 || Self::retracted(was)
    }

    /// No holder of the declaration in `row` counted from here on, at the session's close: a
    /// holder at the address takes no more hold of it and reads no id of it, and gives its own back
    /// to the table, which finds no count to take it from, so the row stays where it lies for every
    /// holder, a later retraction's included ([`Self::retract`]).
    fn close(&self, row: KeyexprHandle) {
        self.0.store(
            Self::word(Self::generation_of(row), 0) | Self::RETRACTED,
            core::sync::atomic::Ordering::Release,
        );
    }

    /// The count's word of `holds` holders at `generation`, unmarked.
    fn word(generation: u16, holds: KeyexprHolds) -> u32 {
        (u32::from(generation & Self::GENERATION) << 16) | u32::from(holds)
    }

    /// The generation `row` was taken at, as a word keeps it.
    fn generation_of(row: KeyexprHandle) -> u16 {
        (row.to_bits().get() >> 16) as u16 & Self::GENERATION
    }

    /// The generation in `word`.
    fn generation_in(word: u32) -> u16 {
        (word >> 16) as u16 & Self::GENERATION
    }

    /// Whether `word` is marked ([`Self::retract`], [`Self::close`]).
    fn retracted(word: u32) -> bool {
        word & Self::RETRACTED != 0
    }

    /// The count of holders in `word`.
    fn holds_of(word: u32) -> KeyexprHolds {
        (word & 0xffff) as KeyexprHolds
    }

    /// Its holders now.
    pub fn holds(&self) -> KeyexprHolds {
        Self::holds_of(self.0.load(core::sync::atomic::Ordering::Relaxed))
    }

    /// Whether the declaration in `row` is named on the wire still: a holder counted at `row`'s
    /// generation, and no mark. Acquire: the parts its head was put with are written before its
    /// first hold is stored ([`Self::first_hold`]).
    fn names(&self, row: KeyexprHandle) -> bool {
        let now = self.0.load(core::sync::atomic::Ordering::Acquire);
        !Self::retracted(now)
            && Self::generation_in(now) == Self::generation_of(row)
            && Self::holds_of(now) > 0
    }

    /// One more hold of the declaration in `row`, for a holder that already holds one, where it
    /// holds no lock of the session: refused, taking none, when the count holds as many as such a
    /// holder may take, and when the row holds no declaration at `row`'s generation or one marked
    /// (its last holder let go of it, or a retraction or the session's close took it). The count's
    /// last hold is left to the tables (`Self::hold`).
    pub fn retain(&self, row: KeyexprHandle) -> Result<(), RowHoldRefused> {
        self.take_one(row, KeyexprHolds::MAX - 1)
    }

    /// [`Self::retain`] by the tables, under the session's lock, up to the count's last hold, which
    /// no holder without the lock takes.
    fn hold(&self, row: KeyexprHandle) -> Result<(), RowHoldRefused> {
        self.take_one(row, KeyexprHolds::MAX)
    }

    /// One more hold of the declaration in `row`, refused at `bound` holders.
    fn take_one(&self, row: KeyexprHandle, bound: KeyexprHolds) -> Result<(), RowHoldRefused> {
        let generation = Self::generation_of(row);
        let mut now = self.0.load(core::sync::atomic::Ordering::Relaxed);
        loop {
            let holds = Self::holds_of(now);
            if Self::generation_in(now) != generation || holds == 0 || Self::retracted(now) {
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

    /// Let go of one hold of the declaration in `row` when it is not the last, marked or not:
    /// `false`, taking nothing, when it is the last, or the row holds no declaration at `row`'s
    /// generation. The last is let go of by the table, under the session's lock
    /// ([`SessionTables::let_go_of_keyexpr`]), which removes the row, or frees the slot of one
    /// retracted: a count that reached none here would leave a row no one removes.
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
    /// row is to go, or the slot of a retracted one to be freed. A count of none, which only a row
    /// retired with no holder or one the session's close emptied has, lets go of nothing.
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
/// it lies while the row stands: the key a door hands out a pointer to, laid out as `LentKey`
/// says. The core writes it as the row is put ([`Self::lend`]), from the key the row keeps and
/// the declaration the row holds, so the ABI keeps no copy of either; the owner (the fourth word) is
/// the ABI's own, written as its declaration states it ([`Self::own`]) and never read by the core. It
/// stands at one address while the row does, since a row of the slot map never moves.
#[repr(transparent)]
pub struct KeyLoan(core::cell::UnsafeCell<[usize; KEY_LOAN_WORDS]>);

/// The words of a key loan ([`KeyLoan`]), in the order a C ABI's key keeps them: the key's text,
/// where the row of the declaration it is lent with lies ([`KeyexprRow::held_at`]; a zero word for
/// none, its low bits left clear for the ABI's marks; how many bytes of the key the declaration
/// covers is read there, [`SessionTables::row_held`]), the owner, and the declaration's row.
#[repr(C)]
struct LentKey {
    text: *const u8,
    len: usize,
    at: Option<core::ptr::NonNull<KeyexprFacts>>,
    owner: *const (),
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
    /// went, whatever row took its slot since, is let go of by nothing. What the retraction came
    /// to, as an entity's undeclaration answers it.
    fn release_keyexpr(&self, row: KeyexprHandle) -> Undeclared;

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
/// where that row lies, its count and the declaration's id read there: a declaration retracted
/// whatever held it leaves its id to a later one once the ids wrap, and the row, whose generation
/// moved on, names no declaration but its own. Every ABI's object that holds a declaration keeps
/// these two words and nothing else of it.
///
/// It names no session and lets nothing go when it is dropped, so the object that keeps it names
/// its session beside it and gives it back to that session ([`Self::release`]), or, borrowing that
/// session, keeps it on it, given back as it goes ([`Self::on`]); it is neither
/// copied nor cloned, so each hold is given back once, and one dropped unused is warned of where
/// it is made. What a session records holds its declarations in the same count itself, and takes
/// no hold.
///
/// Every engine keeps its rows in place, so a hold names where its row lies
/// ([`Self::taken`]): a copy takes its hold, and a holder that is not the last gives its own
/// back, at the row itself, with no lock of the session.
#[must_use = "a hold is given back to its session (`KeyHold::release`), or its declaration stays"]
#[derive(Debug, PartialEq, Eq)]
pub struct KeyHold {
    /// The row the hold was taken in; `None` for a hold that holds nothing.
    row: Option<KeyexprHandle>,
    /// Where the row lies ([`KeyexprRow::held_at`]), `None` where the engine named none or the
    /// hold holds nothing.
    at: Option<core::ptr::NonNull<KeyexprFacts>>,
}

// SAFETY: what a hold reaches at its pointer is its row's count, an atomic word, and the facts
// beside it, which no one writes while the row stands; the hold itself is moved whole.
unsafe impl Send for KeyHold {}
// SAFETY: as `Send`: a shared hold reads those facts and counts at that word alone.
unsafe impl Sync for KeyHold {}

impl KeyHold {
    /// The hold of no declaration: a key named whole, or a copy whose session is gone.
    pub const NONE: Self = Self {
        row: None,
        at: None,
    };

    /// The hold an engine took in `row` of its tables, kept by this from here on, named by `at`,
    /// where the row lies: a copy takes its hold there, and a holder that is not the last gives
    /// its own back there.
    ///
    /// # Safety
    /// `at` is where `row` lies ([`KeyexprRow::held_at`]), and the row stays there while it
    /// stands and the session's tables do: the engine's table keeps its rows apart from itself (a
    /// region, what it was lent, or the growable policy's pages, [`Keyexprs`]'
    /// [`ROWS_STAY_APART`](crate::slot_map::SlotMap::ROWS_STAY_APART)), so no borrow of the tables
    /// reaches the row but through where it lies.
    pub unsafe fn taken(row: KeyexprHandle, at: core::ptr::NonNull<KeyexprFacts>) -> Self {
        Self {
            row: Some(row),
            at: Some(at),
        }
    }

    /// Where the row lies ([`Self::taken`]), `None` for none: what a lent key names its
    /// declaration by.
    pub fn row_address(&self) -> Option<core::ptr::NonNull<KeyexprFacts>> {
        self.at
    }

    /// What the row keeps for its holders, its count first, reached with no lock of the session
    /// ([`Self::taken`]) for as long as the hold is borrowed; `None` for a hold that names none,
    /// which holds nothing. They are its own declaration's, retracted or not, as the slot is freed
    /// only by its last hold; its id names it on the wire only while no mark says it went
    /// ([`Self::mapping_id`]). A count read past the hold's own release is reached by its address
    /// ([`KeyexprFacts::count_at`]).
    ///
    /// # Safety
    /// The session this hold was taken of stands (the caller holds it), so its tables, and the
    /// row this hold counts, are where they were.
    pub unsafe fn head(&self) -> Option<&KeyexprFacts> {
        // SAFETY: the pointer is the one `taken` was given, to a row that stays where it is while
        // it stands, and it stands while this hold counts it in tables the caller keeps standing.
        self.at.map(|at| unsafe { at.as_ref() })
    }

    /// The id of the declaration held, read where its row keeps it with no lock of the session
    /// ([`KeyexprFacts`]): `0` for a hold that names no row, which holds nothing, and for one
    /// whose declaration went whatever held it (retracted, or its session closed), whose id names
    /// no declaration on the wire, or a later one once the ids wrap.
    ///
    /// # Safety
    /// As [`Self::head`]: the session this hold was taken of stands.
    pub unsafe fn mapping_id(&self) -> ExprId {
        let Some(row) = self.row else {
            return 0;
        };
        // SAFETY: the caller's.
        unsafe { self.head() }
            .filter(|facts| facts.count().names(row))
            .map_or(0, KeyexprFacts::id)
    }

    /// The hold as an object of an ABI keeps it in words of its own: the row it was taken in and
    /// where that row lies ([`Self::row_address`]), still a hold, which nothing gives back while
    /// it is apart; [`Self::from_parts`] makes it a hold again.
    pub fn into_parts(
        self,
    ) -> (
        Option<KeyexprHandle>,
        Option<core::ptr::NonNull<KeyexprFacts>>,
    ) {
        let Self { row, at } = self;
        (row, at)
    }

    /// The hold [`Self::into_parts`] kept apart, a hold again.
    ///
    /// # Safety
    /// `row` and `at` are what `into_parts` gave for a hold that has not been made one again
    /// since, of a session that stands for the call, so a row it names lies where it was.
    pub unsafe fn from_parts(
        row: Option<KeyexprHandle>,
        at: Option<core::ptr::NonNull<KeyexprFacts>>,
    ) -> Self {
        Self { row, at }
    }

    /// The row the hold was taken in, `None` when it holds nothing.
    pub fn row(&self) -> Option<KeyexprHandle> {
        self.row
    }

    /// Give the hold back to `session`, the session it was taken of; the last one retracts the
    /// declaration. A hold that names where its row lies and is not the last is given back there,
    /// with no lock of the session; the last goes back to the session, whose table removes the row.
    /// What a retraction it made came to ([`KeyHolds::release_keyexpr`]); a hold that made none
    /// left nothing untold.
    pub fn release<H: KeyHolds + ?Sized>(self, session: &H) -> Undeclared {
        let Some(row) = self.row else {
            return Undeclared::Retracted;
        };
        // SAFETY: `session` is the session this hold was taken of, standing for the call. The count
        // alone is read, by its place, where the hold is given back.
        let shared = self
            .at
            .is_some_and(|at| unsafe { KeyexprFacts::count_at(at) }.release_shared(row));
        if shared {
            Undeclared::Retracted
        } else {
            session.release_keyexpr(row)
        }
    }

    /// Let go of a hold whose session is gone: the count it was one of went with the session, so
    /// there is nothing to give it back to.
    pub fn outlived_its_session(self) {
        let Self { row: _, at: _ } = self;
    }

    /// This hold, given back to `session`, the session it was taken of, as it goes
    /// ([`KeyHoldOn`]).
    pub fn on<H: KeyHolds + ?Sized>(self, session: &H) -> KeyHoldOn<'_, H> {
        KeyHoldOn {
            hold: self,
            session,
        }
    }
}

/// A hold given back to its session as it goes: what a holder that keeps a borrow of the session
/// the hold was taken of keeps ([`KeyHold::on`]). A hold alone names no session, so it lets nothing
/// go when it is dropped: an ABI's object keeps it in words of its own with no borrow of its
/// session, and gives it back as that ABI's drop of a key says, pico's at the key's drop and
/// zenoh-c's at its undeclaration alone.
#[must_use = "dropped, the hold is given back at once"]
pub struct KeyHoldOn<'s, H: KeyHolds + ?Sized> {
    hold: KeyHold,
    session: &'s H,
}

impl<H: KeyHolds + ?Sized> KeyHoldOn<'_, H> {
    /// The hold, to read its declaration by ([`KeyHold::mapping_id`], [`KeyHold::row`]).
    pub fn hold(&self) -> &KeyHold {
        &self.hold
    }
}

impl<H: KeyHolds + ?Sized> Drop for KeyHoldOn<'_, H> {
    fn drop(&mut self) {
        core::mem::replace(&mut self.hold, KeyHold::NONE).release(self.session);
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

    /// Write the loan of `text`, lent with `held` (the declaration's row and where it lies,
    /// [`KeyexprRow::held_at`]), the text alone for none: every word but the owner's, which stays
    /// as it was.
    ///
    /// # Safety
    /// No loan of the words was handed out yet and nothing else reaches them meanwhile; `text`
    /// stays where it is, and `held`'s row stands, for as long as the words are read.
    pub unsafe fn lend(
        &self,
        text: &str,
        held: Option<(KeyexprHandle, core::ptr::NonNull<KeyexprFacts>)>,
    ) {
        let at = self.0.get().cast::<LentKey>();
        // SAFETY: the caller's: the words are this call's alone, laid out as a `LentKey` is
        // (asserted beside it); each field is written where it lies, the owner left alone.
        unsafe {
            (*at).text = text.as_ptr();
            (*at).len = text.len();
            (*at).at = held.map(|(_, row)| row);
            (*at).held = held.map(|(handle, _)| handle);
        }
    }

    /// Write `owner`, the declaring ABI's own word, beside what [`Self::lend`] wrote: under the take
    /// that put the row, so no reader of the session finds a loan with no owner and a close, which
    /// takes the row, writes beside no one.
    ///
    /// # Safety
    /// As [`Self::lend`]'s, for the words alone.
    pub unsafe fn own(&self, owner: *const ()) {
        // SAFETY: the caller's: the words are this call's alone, laid out as a `LentKey` is.
        unsafe { (*self.0.get().cast::<LentKey>()).owner = owner };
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

    /// The declaration the loan at `words` is lent with, where its row lies; `None` for a key lent
    /// as its text alone.
    ///
    /// # Safety
    /// As [`Self::lent_text`]'s, for `words` the ABI has written nothing over.
    pub unsafe fn lent_with<'a>(
        words: core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>,
    ) -> Option<&'a KeyexprFacts> {
        // SAFETY: the caller's: the words are a written loan, whose declaration's row stands with
        // the row that holds it.
        unsafe { (*words.cast::<LentKey>().as_ptr()).at.map(|at| at.as_ref()) }
    }
}

impl core::fmt::Debug for KeyLoan {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // The words are read by the ABI where they lie: nothing of them is read here.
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
    | (cfg!(feature = "storage-profile") as u16) << 9
    | (cfg!(wz_token_lists) as u16) << 10;

/// The bytes a write filter's row takes for its sets of faces past the word one set takes where the
/// table holds no faces besides its dial ([`told::ROW_FACES`]): the faces that answered and, where
/// the row keeps them, those told. It grows with the faces and groups the build is sized for, and
/// with no column of [`WRITE_FILTER_ROW_FEATURES`].
pub const WRITE_FILTER_ROW_FACE_BYTES: usize = (told::ROW_FACES.div_ceil(u8::BITS as usize))
    .saturating_sub((u16::BITS / u8::BITS) as usize)
    .saturating_mul(if cfg!(feature = "told-rows") { 2 } else { 1 });

/// The facts of a write filter's entity its declaring ABI keeps in the filter's row, read where
/// they lie while the row stands, so the ABI keeps no record of the entity of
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
pub struct FilterFacts {
    /// The entity's id. Atomic so the facts are shared between the threads that write through the
    /// entity with no promise of their own.
    entity: AtomicU32,
    /// Stored whole and read with no lock of the session: a write reads it before it takes any,
    /// as the row is where the entity's facts have their one home.
    word: AtomicU32,
    /// The timeout every get of a querier is asked with, written as it is declared; zero for every
    /// other entity. Its four bytes are the ones the entity's id gave back as a 32-bit word.
    #[cfg(feature = "storage-profile")]
    timeout_ms: AtomicU32,
    /// Where the bytes the entity's ABI asked for beside these lie, and how many they are
    /// ([`SessionTables::keep_filter_room`]): null until it asks. The length is stored first, so a
    /// reader that finds the address, which it loads with no lock, finds the length too.
    #[cfg(feature = "filter-room")]
    room: core::sync::atomic::AtomicPtr<u8>,
    #[cfg(feature = "filter-room")]
    room_len: core::sync::atomic::AtomicUsize,
}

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
        Self::of(0, 0, 0)
    }

    /// The word of an entity that writes with `levels`, declared with the encoding of packed id
    /// `encoding` (`None` for none), the declaring ABI's bits clear: what the ABI declares it
    /// with ([`own_key::RowAsk::WriteFilter`]). `None` for a packed id past the
    /// [`Self::ENCODING_BITS`] the word keeps it in, which no encoding of a 16-bit id and its schema's mark is.
    pub fn word_of(levels: QosLevels, encoding: Option<u32>) -> Option<u32> {
        let encoding = match encoding {
            Some(packed_id) if packed_id >> Self::ENCODING_BITS != 0 => return None,
            Some(packed_id) => packed_id << Self::ENCODING_AT | Self::HAS_ENCODING,
            None => 0,
        };
        Some(levels.to_bits() | encoding)
    }

    /// The facts of the entity numbered `entity`, its word `word`, its gets asked with the
    /// timeout `timeout_ms`, which a build without `storage-profile` keeps nowhere.
    const fn of(entity: EntityId, word: u32, timeout_ms: u32) -> Self {
        #[cfg(not(feature = "storage-profile"))]
        let _ = timeout_ms;
        Self {
            entity: AtomicU32::new(entity),
            word: AtomicU32::new(word),
            #[cfg(feature = "storage-profile")]
            timeout_ms: AtomicU32::new(timeout_ms),
            #[cfg(feature = "filter-room")]
            room: core::sync::atomic::AtomicPtr::new(core::ptr::null_mut()),
            #[cfg(feature = "filter-room")]
            room_len: core::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// Where the bytes the entity's ABI asked for lie, at one address while the row stands; `None`
    /// before it asked. Read with no lock of the session, as the word is.
    #[cfg(feature = "filter-room")]
    pub fn room(&self) -> Option<core::ptr::NonNull<[u8]>> {
        use core::sync::atomic::Ordering;
        let at = core::ptr::NonNull::new(self.room.load(Ordering::Acquire))?;
        let len = self.room_len.load(Ordering::Relaxed);
        Some(core::ptr::NonNull::slice_from_raw_parts(at, len))
    }

    /// Have [`Self::room`] answer `at`, for a row that keeps none yet.
    #[cfg(feature = "filter-room")]
    fn keep_room(&self, at: core::ptr::NonNull<[u8]>) {
        use core::sync::atomic::Ordering;
        self.room_len.store(at.len(), Ordering::Relaxed);
        self.room.store(at.cast().as_ptr(), Ordering::Release);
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
    /// keeps them ([`Self::lay_word`]): what a door's own options start from.
    // Out of line: every write of a door that sends the facts with options reads them by it.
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
    /// encoding whose packed id the word cannot hold. Its timeout is kept beside the word, as it
    /// is declared ([`own_key::RowAsk::WriteFilter`]).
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

    /// Write into `query` what every get of the querier these facts are of asks, as it was
    /// declared: its QoS, destination, target, the consolidation it names,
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

    /// The ABI's word of what every write of the entity is sent with, as it was declared and as
    /// the ABI wrote it since.
    pub fn word(&self) -> &AtomicU32 {
        &self.word
    }

    /// The id of the entity the facts are of, written as the entity is declared and never after;
    /// zero for a filter declared apart from an entity.
    pub fn entity(&self) -> EntityId {
        self.entity.load(core::sync::atomic::Ordering::Relaxed)
    }

    /// The facts of the write filter's row whose loan ([`KeyLoan`]) lies at `loan`, which lie
    /// beside it in the row's words: what the ABI that holds the loan of a publisher's or a
    /// querier's key reads the entity's facts by, with no lookup of the row.
    ///
    /// # Safety
    /// `loan` is the address [`WriteFilterRow::key_loan`] or [`FilterWords::loan`] answered, of
    /// words that stand for `'a`.
    pub unsafe fn beside_loan<'a>(loan: core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>) -> &'a Self {
        // SAFETY: the caller's: the loan is the first field of a standing `FilterWords`, laid out
        // as `C`.
        unsafe { &(*loan.cast::<FilterWords>().as_ptr()).facts }
    }
}

/// The words a write filter's row keeps for the ABI that declared its entity, the loan of the
/// entity's key first and its facts beside it: the address the ABI keeps of the loan reaches the
/// facts ([`FilterFacts::beside_loan`]), so the ABI keeps one address of the row and no copy of
/// what the row holds. An engine that keeps its write filters' records apart from a table of rows
/// keeps the same words for each filter's entity, in a place of their own that does not move while
/// the record stands, and the facts are reached beside its loan the same way.
#[repr(C)]
#[derive(Debug)]
pub struct FilterWords {
    loan: KeyLoan,
    facts: FilterFacts,
}

impl FilterWords {
    /// The zero words of a write filter, which its ABI writes once the filter is declared.
    pub const fn new() -> Self {
        Self {
            loan: KeyLoan::zero(),
            facts: FilterFacts::zero(),
        }
    }

    /// The loan, which the engine lends the filter's key in as it makes the record
    /// ([`KeyLoan::lend`]).
    pub fn key_loan(&self) -> &KeyLoan {
        &self.loan
    }

    /// The words of the loan, where they lie: at this value's own address.
    pub fn loan(&self) -> core::ptr::NonNull<[usize; KEY_LOAN_WORDS]> {
        // Taken of the whole words, not of the loan's field: the facts beside the loan are read
        // through this pointer too ([`FilterFacts::beside_loan`]), past the loan's own bytes.
        core::ptr::NonNull::from(self).cast()
    }
}

impl Default for FilterWords {
    fn default() -> Self {
        Self::new()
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
    /// What its ask stated: the origins of what it hears or of the queries it answers, a
    /// queryable's completeness, a liveliness subscriber's asking for the tokens alive or a
    /// queryable's answering for a history cache, which the rows kept for caches count, and
    /// whether a subscriber under an aggregate is told to no peer ([`EntityAsk::untold`]).
    stated: RowFacts,
    /// What the ABI that declared the entity keeps of it ([`KeyLoan`]).
    loan: KeyLoan,
    /// The links its entity hears, answers and is told through ([`RowLinks::admits`]): every link
    /// unless the entity was declared on a set (`link-sets`).
    links: RowLinks,
    callback: Cb,
    /// The faces its entity was told to, and its going while one of them is owed its retraction.
    told: RowTold,
}

impl<Key, Cb> SubscriberRow<Key, Cb> {
    /// Whether the session's close keeps the row for its key ([`Going::Closed`]), its callback
    /// taken.
    #[cfg(feature = "told-rows")]
    fn closed_for_its_key(&self) -> bool {
        #[cfg(feature = "carries-zenoh-session-rules")]
        return self.told.kept_closed();
        #[cfg(not(feature = "carries-zenoh-session-rules"))]
        false
    }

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
        self.stated.origin.get()
    }

    /// Whether it answers for its whole key: a queryable's that said so, no other kind's.
    pub fn complete(&self) -> bool {
        self.stated.complete.get()
    }

    /// Whether its entity is told to no peer: a subscriber's under an aggregate
    /// ([`EntityAsk::untold`]).
    #[cfg(feature = "declaration-aggregation")]
    pub fn untold(&self) -> bool {
        self.stated.untold.get()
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

impl<Key, S, L, T, Q, M, O: OutlivedKind, Lt>
    SubscriberRow<Key, Latched<Listener<S, L, T, Q, M, O>, Lt>>
{
    /// The row read as a liveliness subscriber's; `None` for a subscriber's.
    pub fn liveliness(&self) -> Option<LivelinessSubscriberRow<'_, Key, L>> {
        let callback = self.callback.tokens()?;
        Some(LivelinessSubscriberRow {
            id: self.id,
            key: &self.key,
            history: self.stated.history,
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

/// What names a write filter on the wire, kept in its row ([`FilterNumber`] at its declaration):
/// the id a filter spent is the one the session's groups are asked by, so its row keeps it until
/// the filter goes, whether or not the peers were asked an Interest by it. The key it names is the
/// row's, named by the declaration the row holds ([`SessionTables::filter_interest`]): its
/// Interest's key and kind are the filter's own, and the row keeps only what the Interest adds.
#[derive(Clone, Copy, Debug)]
enum FilterName {
    /// The Interest it asks the peers, numbered by the id it spent, for answers aggregated where
    /// `aggregate`.
    Asks { id: EntityId, aggregate: bool },
    /// No Interest of the peers, and the id the session's groups are asked by.
    Names(EntityId),
    /// No Interest, and the id it spent all the same.
    Spent(EntityId),
    /// No Interest and no id.
    Quiet,
}

impl FilterName {
    /// The id the filter spent, `None` for one that spent none.
    fn spent(self) -> Option<EntityId> {
        match self {
            Self::Asks { id, .. } | Self::Names(id) | Self::Spent(id) => Some(id),
            Self::Quiet => None,
        }
    }
}

/// The Interest a write filter holds open, read off its row ([`SessionTables::filter_interest`]): what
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

/// Whether this build carries the session's own delivery to its entities of either plane, without
/// which no answer of a write filter reads them ([`SessionTables::judge_filter`]) and none is worth
/// keeping.
pub const OWN_COUNTED: bool = cfg!(any(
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
    /// Whether the session holds a multicast group, none of whose members speaks for all, so a
    /// filter addressed to no node holds no write back.
    pub grouped: bool,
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

/// What a write filter's row keeps of the peers' answer to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PeersAnswer {
    /// Nothing: the peers are asked.
    Unread,
    /// No declaration of theirs lets a write through.
    Shut,
    /// One does, or several.
    Open,
    /// One does and no other: the declaration that opened the filter where it stood shut, which on
    /// going shuts it again.
    OpenByOne,
}

/// A publisher's or a querier's write filter: whether a put or a get is sent at all.
#[derive(Debug)]
pub struct WriteFilterRow<Key: KeyBacking> {
    plane: Plane,
    /// What names it on the wire: the Interest it holds, or the id it spent asking the peers
    /// nothing, or nothing.
    named: FilterName,
    key: Key,
    /// Whether a declaration on the very key met it once, by which the key is one the matchers take
    /// ([`KeyFacts::is_key`]): every other on it meets it too, with neither text read
    /// ([`Self::meets`]).
    meets_itself: Cell<bool>,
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
    /// The one holding of the bytes its entity's ABI asked for beside its facts
    /// ([`SessionTables::keep_filter_room`]): what the entity is changed to send with, which the
    /// program states as it runs. They lie where the session keeps its keys, at one address from
    /// the ask until the row goes ([`FilterFacts::room`]), zero at the ask, and the core neither
    /// reads nor writes them.
    #[cfg(feature = "filter-room")]
    room: core::cell::UnsafeCell<Option<<Key as KeyBacking>::Bytes>>,
    /// How many of the session's matching listeners are its own to declare
    /// ([`SessionTables::reserve_matching_listeners`]).
    #[cfg(feature = "filter-listeners")]
    reserved_listeners: Cell<u16>,
    /// Whether it matched when it was last read for its listeners (zenoh-pico's
    /// `ctx->state != WRITE_FILTER_ACTIVE`): each listener told otherwise is owed the change.
    matching: Cell<bool>,
    /// What the peers answered, once they were asked, and the count of
    /// [`PeerDeclarations::written`] it was read at. Two cells: a pair of them would pad the answer
    /// to a word, and the row has none to spare.
    verdict: Cell<PeersAnswer>,
    verdict_at: Cell<u64>,
    /// The links a write of its entity that states no set of its own is sent on (a publisher's
    /// set, `entity-link-restriction`): every link until its entity's ABI limits it
    /// ([`SessionTables::limit_write_filter_links`]).
    links: Cell<RowLinks>,
    /// The one node every write of its entity is addressed to (a publisher declared for one
    /// node), whose face's peer alone its answer and its listeners count, from its put on;
    /// `None` for every node.
    #[cfg(feature = "publish-statements")]
    node: Option<SessionZid>,
    /// Whether the filter holds none of its entity's writes back
    /// ([`SessionTables::lift_write_filter`]).
    #[cfg(feature = "alloc")]
    lifted: Cell<bool>,
    /// How a write of the filter's entity that brings nothing of its own is sent the plain way,
    /// stated by that entity ([`SessionTables::keep_write_filter_plain`]); `None` sends it the
    /// general way.
    #[cfg(feature = "alloc")]
    plain: Cell<Option<PlainWay>>,
    /// The id every link was found to name the filter's key by, whole ([`Self::keep_plan`]): a put
    /// of the plain way is named by it with no link asked again until its sender forgets it
    /// ([`Self::forget_plan`]).
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    planned: Cell<Option<crate::wire_key::MappedId>>,
    /// The faces its Interest was told to, and its going while one of them is owed the Interest's end.
    told: RowTold,
    /// The faces whose peer ended its answer to that Interest since their link came up.
    answered: Cell<FaceMarks>,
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

/// How many times a table's rows were counted under a quota on this thread
/// ([`SessionTables::counted_under`]), which a test of a declaration's cost reads.
#[cfg(test)]
mod quota_counts {
    std::thread_local! {
        static MADE: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
    }

    /// One more.
    pub(super) fn one() {
        MADE.with(|made| made.set(made.get().wrapping_add(1)));
    }

    /// How many `path` makes, with what it answers.
    pub(super) fn of<T>(path: impl FnOnce() -> T) -> (usize, T) {
        let before = MADE.with(core::cell::Cell::get);
        let answer = path();
        (
            MADE.with(core::cell::Cell::get).wrapping_sub(before),
            answer,
        )
    }
}

/// What numbers a write filter on the wire, as its admission takes an id for it or none.
#[derive(Clone, Copy)]
enum FilterNumber {
    /// The Interest it asks the peers, numbered by the id the filter takes, for answers aggregated
    /// where `aggregate`.
    Asks { aggregate: bool },
    /// No Interest, and an id spent all the same, as zenoh-pico's `_z_add_interest` takes one
    /// before it decides whether to send: an entity's filter, which the session's groups are
    /// asked for their members' declarations by.
    Names,
    /// No Interest and no ask of the groups, and an id spent all the same: an entity's filter
    /// under `write-filter-scope = off`.
    Spends,
    /// No Interest and no id: nothing names the filter on the wire.
    Quiet,
}

/// How a write of a write filter's entity that brings nothing of its own is sent the plain way.
/// The facts it is sent from are not kept here: the row's facts word keeps the levels they are
/// read off ([`WriteFilterRow::plain_params`]). Nor is how its key is named, which is each link's
/// to say (`WriteFilterRow::keep_plan`).
#[cfg(feature = "alloc")]
#[derive(Clone, Copy, Debug)]
pub struct PlainWay {
    /// Whether the entity's writes carry more after their key than a payload: the encoding it was
    /// declared with, or what the declaring ABI says of it. Its door hands that as the write's
    /// body, so a write that brings none is not one of the way.
    pub bodied: bool,
}

#[cfg(feature = "alloc")]
impl PlainWay {
    /// The way a write of an entity is sent the plain way: the one making of a way, whether the
    /// entity's declaration keeps it as its row is put ([`SessionTables::declare`]) or its entity
    /// states it again ([`SessionTables::keep_write_filter_plain`]). `None` in a build that sends no
    /// plain Put; one that sends them sends one of any levels ([`QosLevels::plain_params`]), so no
    /// level is read here.
    fn of(bodied: bool) -> Option<Self> {
        cfg!(feature = "codec-push").then_some(Self { bodied })
    }
}

/// A plain put of a write filter's way as its plan holds it ([`WriteFilterRow::planned_put`]):
/// the filter's key as every link names it, by an id alone, and the facts it is sent from.
/// Made by the row alone, from a plan it checked.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
#[derive(Clone, Copy, Debug)]
pub struct PlannedPut<'r> {
    key: crate::named_key::NamedKey<'r>,
    params: crate::publish_options::PlainPutParams,
}

#[cfg(all(feature = "alloc", feature = "codec-push"))]
impl<'r> PlannedPut<'r> {
    /// The filter's key as every link names it, on the text the sender gave
    /// ([`WriteFilterRow::planned_put`]).
    pub fn key(&self) -> crate::named_key::NamedKey<'r> {
        self.key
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
    /// Whether the key `key` of a peer's declaration meets the filter's: one on the filter's own key
    /// is asked once, and answered by the compare of the two texts from then on.
    fn meets(&self, key: &str) -> bool {
        let own = text(&self.key);
        let same = own == key;
        if same && self.meets_itself.get() {
            return true;
        }
        let met = keyexpr_intersects(own, key);
        if same {
            self.meets_itself.set(met);
        }
        met
    }

    /// Whether a peer's declaration on `key`, which meets the filter's, is enough for it to let a
    /// write through whatever else the peers declared: not one that counts one node's peer alone,
    /// nor one that counts a queryable by more than its key meeting the filter's (a complete one, or
    /// one whose key includes it), nor one that asked for an aggregated answer, unless on its own
    /// key.
    fn opened_by(&self, key: &str) -> bool {
        let by_meeting = match self.plane {
            Plane::Subscribers => true,
            Plane::Queryables { complete_required } => !complete_required && self.is_entitys(),
        };
        by_meeting && self.node().is_none() && (!self.asks_aggregated() || text(&self.key) == key)
    }

    /// Keep `answer` as what the peers answer while their tables' count is `written`
    /// ([`PeerDeclarations::written`]).
    fn keep_answer(&self, answer: PeersAnswer, written: u64) {
        self.verdict.set(answer);
        self.verdict_at.set(written);
    }

    /// What the row keeps of the peers' answer while their tables' count is `written`.
    fn kept_answer(&self, written: u64) -> PeersAnswer {
        if self.verdict_at.get() == written {
            self.verdict.get()
        } else {
            PeersAnswer::Unread
        }
    }

    /// A peer's declaration on `key`, which meets the filter's, moves the count of the peers'
    /// tables to `written`: it closes no filter, and opens the one it is enough for.
    fn gained(&self, key: &str, written: NonZeroU64) {
        use PeersAnswer::{Open, OpenByOne, Shut, Unread};
        let answer = match (self.kept_answer(written.get() - 1), self.opened_by(key)) {
            (Shut, true) => OpenByOne,
            (_, true) | (Open | OpenByOne, false) => Open,
            (Shut | Unread, false) => Unread,
        };
        self.keep_answer(answer, written.get());
    }

    /// A peer's declaration on `key`, which met the filter's, went, which moves the count to
    /// `written`: it opens no filter, and shuts the one it alone had opened.
    fn lost(&self, key: &str, written: NonZeroU64) {
        use PeersAnswer::{Open, OpenByOne, Shut, Unread};
        let answer = match self.kept_answer(written.get() - 1) {
            OpenByOne if !self.opened_by(key) => OpenByOne,
            OpenByOne | Shut => Shut,
            Open | Unread => Unread,
        };
        self.keep_answer(answer, written.get());
    }

    /// The count moves to `written` by a declaration whose key does not meet the filter's: what the
    /// row keeps stands.
    fn stands(&self, written: NonZeroU64) {
        if self.verdict_at.get() == written.get() - 1 {
            self.verdict_at.set(written.get());
        }
    }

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

    /// Whether it is a matching listener's declared on a key, which counts the peers by the rule of
    /// a matching status ([`PeerDeclarations::matching_declares`]) and not by where a write or a
    /// get goes.
    #[cfg(feature = "key-matching-listener")]
    pub fn is_key_listeners(&self) -> bool {
        matches!(self.owner, FilterOwner::KeyListener { .. })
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

    /// Whether it holds an Interest of the peers ([`SessionTables::filter_interest`]).
    pub fn asks_peers(&self) -> bool {
        matches!(self.named, FilterName::Asks { .. })
    }

    /// The links a face is told its Interest on: none for one that asks the peers nothing, which
    /// tells no face anything though a session's groups may be asked by its id.
    pub(crate) fn told_links(&self) -> Option<RowLinks> {
        self.asks_peers().then(|| self.links())
    }

    /// The faces whose peers ended their answer to its Interest, where that asked them for an
    /// aggregated one ([`PeerDeclarations::declares_asked`]).
    fn aggregated(&self) -> Option<FaceMarks> {
        self.asks_aggregated().then(|| self.answered.get())
    }

    /// Whether its Interest asked the peers for an aggregated answer.
    fn asks_aggregated(&self) -> bool {
        matches!(
            self.named,
            FilterName::Asks {
                aggregate: true,
                ..
            }
        )
    }

    /// The key it filters on.
    pub fn key(&self) -> &str {
        self.key.as_str()
    }

    /// The words its entity's ABI keeps the loan of the entity's key in ([`KeyLoan`]), where
    /// they lie: zero until that ABI writes them, and at this address while the row stands.
    pub fn key_loan(&self) -> core::ptr::NonNull<[usize; KEY_LOAN_WORDS]> {
        self.words.loan()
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
        self.words.facts.room()
    }

    /// Hold `bytes` for as long as the row stands, which keeps none yet.
    #[cfg(feature = "filter-room")]
    fn keep_room(&self, bytes: <Key as KeyBacking>::Bytes) -> core::ptr::NonNull<[u8]> {
        // SAFETY: the cell is reached here alone, once (the facts answer the room from here on),
        // and no reference to what it holds outlives this call: the ABI reads and writes the bytes
        // by their address.
        let at = unsafe { &mut *self.room.get() }.insert(bytes).room();
        self.words.facts.keep_room(at);
        at
    }

    /// How many matching listeners are reserved for it
    /// ([`SessionTables::reserve_matching_listeners`]), those declared on it among them.
    #[cfg(feature = "filter-listeners")]
    pub fn reserved_listeners(&self) -> u16 {
        self.reserved_listeners.get()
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
            self.node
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
        self.plain_params_by(None)
    }

    /// The facts a write that states the levels of the bits `own` ([`QosLevels::to_bits`]) is sent
    /// the plain way from: plain where the entity's writes are, and sent by those levels, or by the
    /// entity's ([`Self::plain_params`]) where it states none.
    #[cfg(feature = "alloc")]
    pub fn plain_params_by(
        &self,
        own: Option<u32>,
    ) -> Option<crate::publish_options::PlainPutParams> {
        self.plain.get()?;
        let word = || {
            self.words
                .facts
                .word()
                .load(core::sync::atomic::Ordering::Relaxed)
        };
        QosLevels::plain_params_in(own.unwrap_or_else(word))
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
        let id = self.planned.get()?;
        // By its place first: a publisher puts on the text its row lent it at its declaration,
        // so its bytes are compared only for a key the caller holds elsewhere.
        let own = self.key.as_str();
        let same = core::ptr::eq(key, own) || key == own;
        if !same {
            return None;
        }
        Some(PlannedPut {
            key: crate::named_key::NamedKey::by_id(key, id)?,
            params: self.plain_params()?,
        })
    }

    /// Plan the plain way, `named` being the key a put of the way was sent on as every link names
    /// it: kept when that is the filter's key named whole by an id, and dropped when it is the
    /// filter's key named otherwise. A put on another key says nothing
    /// of the way, so a plan standing for the filter's key stands on. The sender answers for the
    /// rest a plan stands for (its links, and what the filter's answer and the put's way are read
    /// from), and forgets the plan as one of them moves ([`Self::forget_plan`]). Whether the plan
    /// was kept.
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    pub fn keep_plan(&self, named: crate::named_key::NamedKey<'_>) -> bool {
        if named.text() != self.key.as_str() {
            return false;
        }
        // A plan is of a write of the payload alone, which an entity whose writes carry more makes
        // none of, and one sent from it goes to every face, which a write addressed to one node
        // does not.
        let plans = self.node().is_none() && self.plain.get().is_some_and(|way| !way.bodied);
        let id = match named.wire() {
            crate::wire_key::WireKey::Id(id) if plans => Some(id),
            _ => None,
        };
        self.planned.set(id);
        id.is_some()
    }

    /// Forget the plan, if one stands: what it was made for moved, and the next put plans again.
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    pub fn forget_plan(&self) {
        self.planned.set(None);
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
/// ([`SessionTables::leave_ended_gets`]), or for the end of a call of it
/// (`SessionTables::left_to_its_call`): past every claim's number ([`EndedGets::number`]).
const ENDED_LEFT: u64 = 1 << 32;

/// The gets one hold ended, taken under it ([`SessionTables::take_ended_gets`]) for the thread that
/// held it to hand out once the tables are let go: no other take of the ended gets picks them
/// ([`SessionTables::take_get`]), so what a get held is handed by the thread that ended it,
/// whatever gets another thread ends meanwhile.
#[must_use = "the gets named are handed out by no one else"]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EndedGets {
    /// The claim's number, which each row of it keeps, over two bits that say whether it holds one
    /// get or more.
    word: core::num::NonZeroU32,
    /// The get of a claim of one, so its take walks no row; `None` for a claim of more.
    one: Option<PendingGetHandle>,
}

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
    KeyDeclarationRow<<P as Storage>::Key>,
    { caps::MAX_DECLARED_KEYEXPRS },
    P,
    KeyexprHead<<P as Storage>::KeyLen>,
>;
/// The callback of a row of the one table of entities of a build's tables, the kind its variant.
pub type ListenerCallback<F> = Listener<
    <F as RowCallbacks>::Subscriber,
    <F as RowCallbacks>::LivelinessSubscriber,
    <<F as RowCallbacks>::LivelinessPresence as Presence>::Uncalled<told::NoteOf<F>>,
    <F as RowCallbacks>::Queryable,
    <<F as RowCallbacks>::FilterPresence as Presence>::Called<Matching<F>>,
    <<F as RowCallbacks>::Told as told::ToldState>::Outlived,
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

    /// The tokens standing, read with no walk of the table's rows (`KindCounts::count`).
    #[inline(always)]
    pub fn len(&self) -> usize {
        #[cfg(any(test, feature = "liveliness-token"))]
        let held = usize::from(self.0.kinds.own_tokens);
        #[cfg(not(any(test, feature = "liveliness-token")))]
        let held = 0;
        held
    }

    /// Whether the session holds no token of its own.
    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Every token standing, in the table's order: no row past the last of them is read, and none
    /// at all where none stands.
    pub fn iter(&self) -> impl Iterator<Item = (TokenHandle, &Subscriber<F, P>)> + '_ {
        self.0
            .entity_rows()
            .filter(|(_, row)| row.callback.kind() == ListenerKind::Token)
            .take(self.len())
            .map(|(handle, row)| (handle.tag(), row))
    }

    /// The next token standing at or after `cursor`, the cursor moved past it, so a walk goes on in
    /// a later hold: one that stands all along is read once ([`SessionTables::next_entity`]), and no
    /// row where none stands.
    #[inline(always)]
    pub fn next_from(&self, cursor: &mut usize) -> Option<&Subscriber<F, P>> {
        if self.is_empty() {
            return None;
        }
        while let Some((_, row)) = self.0.next_entity(cursor) {
            if row.callback.kind() == ListenerKind::Token {
                return Some(row);
            }
        }
        None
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
    KeyDeclarationRow<<P as Storage>::Key>,
    <P as Storage>::Layout,
    KeyexprHead<<P as Storage>::KeyLen>,
>;
/// The key expression declarations lent for one operation, to change.
pub type KeyexprsMut<'a, P> = SlotsMut<
    'a,
    kind::Keyexpr,
    KeyDeclarationRow<<P as Storage>::Key>,
    <P as Storage>::Layout,
    KeyexprHead<<P as Storage>::KeyLen>,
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

impl HistoryQueryables {
    /// Whether the build lays out rows for them at all: no open of one that does not keeps any. This
    /// crate's own tests place tables of more rows than their build's, so they read what those keep.
    pub const LAID_OUT: bool = TableRows::BUILD.history_queryables != 0 || cfg!(test);
}

/// A share of the rows kept for history caches past those the session's open kept, or any share
/// where it kept none ([`SessionTables::share_history_queryables`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShareRefused {
    /// The rows the open kept, the most a share may be: zero refuses every share.
    pub reserved: usize,
}

/// How many kinds of the session's own entities its limits count one by one ([`EntityKind`]).
pub const ENTITY_KINDS: usize = 13;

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
    /// A get, a query or a liveliness snapshot, the ABI holds pending until its last leg ends
    /// (`MAX_PENDING_QUERIES`).
    PendingGet,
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
    /// `MAX_PENDING_QUERIES`: the gets their table holds at once, queries and liveliness snapshots
    /// alike.
    pub pending_gets: usize,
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
        pending_gets: PENDING_GET_ROWS,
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
        pending_gets: usize::MAX,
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
}

/// The most write filters of each owner the tables hold, in the one table lent for all: a
/// publisher's are held to `MAX_PUBLISHERS`, a querier's to `MAX_QUERIERS` and a key listener's
/// to the key listeners' rows.
// Each bound is kept as what it is under the build's ([`TableRows::BUILD`]), so tables of all zero
// bytes are bound by the build's and an open whose limits are the build's writes none of them.
#[derive(Clone, Copy, Debug)]
struct PlaneBounds {
    under_publishers: u16,
    under_queriers: u16,
    #[cfg(feature = "key-matching-listener")]
    under_listeners: u16,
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
                rows_under(build.key_listeners, self.under_listeners)
            }
            (FilterOwner::Entity, Plane::Subscribers) => {
                rows_under(build.publishers, self.under_publishers)
            }
            (FilterOwner::Entity, Plane::Queryables { .. }) => {
                rows_under(build.queriers, self.under_queriers)
            }
            // An aggregate stands for one publisher at least, so its filters are no more than the
            // publishers' and are held to their bound.
            #[cfg(feature = "declaration-aggregation")]
            (FilterOwner::Aggregate, _) => rows_under(build.publishers, self.under_publishers),
        }
    }
}

/// The most rows of each kind the one table of entities holds: a subscriber's are held to
/// `MAX_SUBSCRIPTIONS`, a liveliness subscriber's to `MAX_LIVELINESS_SUBSCRIPTIONS`, a token's to
/// `MAX_LOCAL_TOKENS`, an application's queryable to `MAX_QUERYABLES`, with the rows kept for
/// history caches (`MAX_HISTORY_QUERYABLES`) and the share of them the caches take now, and a
/// matching listener's to `MAX_MATCHING_LISTENERS`.
// Kept as what each is under the build's, as the planes' bounds are: the open's rows are each kind's
// one bound, under the build's by the limit's domain.
#[derive(Clone, Copy, Debug)]
struct SubscriberBounds {
    under_samples: u16,
    under_tokens: u16,
    under_own: u16,
    under_queries: u16,
    under_history: u16,
    under_share: u16,
    under_matching: u16,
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
        // What an open kept is told from the build's rows, which says nothing of there being none.
        if !HistoryQueryables::LAID_OUT {
            return (0, 0);
        }
        let build = TableRows::BUILD.history_queryables;
        (
            rows_under(build, self.under_history),
            rows_under(build, self.under_share),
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
            ListenerKind::Samples => rows_under(build.subscribers, self.under_samples),
            ListenerKind::Tokens => rows_under(build.liveliness_subscribers, self.under_tokens),
            ListenerKind::Token => rows_under(build.tokens, self.under_own),
            ListenerKind::Queries => rows_under(build.queryables, self.under_queries),
            ListenerKind::Matching => rows_under(build.matching_listeners, self.under_matching),
            // An aggregate stands for one subscriber at least, so its rows are no more than the
            // subscribers' and are held to their bound.
            #[cfg(feature = "declaration-aggregation")]
            ListenerKind::Aggregate => rows_under(build.subscribers, self.under_samples),
        }
    }
}

/// What `rows` is under `build`, each read as no more than a table's most rows
/// ([`table_most`]): what a bound is kept as, which [`rows_under`] undoes, past the build's as
/// under it, so a bound of no rows past a table's own ([`TableRows::UNBOUND`]) is kept as one
/// under it is.
const fn under(build: usize, rows: usize) -> u16 {
    table_most(build).wrapping_sub(table_most(rows))
}

/// The rows of a bound that is `under` below `build` ([`under`]).
const fn rows_under(build: usize, under: u16) -> usize {
    table_most(build).wrapping_sub(under) as usize
}

/// `rows`, or a table's most rows where it is past them: no table holds more, so a bound past them
/// bounds as they do.
const fn table_most(rows: usize) -> u16 {
    if rows > MAX_SLOTS {
        u16::MAX
    } else {
        rows as u16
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

    /// Hand out `id`, the one [`Self::next`] answered under the same borrow of the ids: what a
    /// row admitted with that id left for it takes once it is written.
    fn spend(&mut self, id: EntityId) {
        debug_assert_eq!(self.next(), Some(id), "the id left at admission is spent");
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
            loan: self.loan,
        }
    }

    /// The same declaration, its row named as one of `table`: the table of its kind.
    fn entity_in(self, table: DeclaredTable) -> DeclaredEntity {
        DeclaredEntity {
            row: DeclaredRow {
                table,
                row: self.handle.to_bits(),
            },
            id: self.id,
            loan: self.loan,
        }
    }
}

impl<K: DeclaredKind> Declared<K> {
    /// The same declaration, its row named by its table ([`DeclaredRow`]).
    fn entity(self) -> DeclaredEntity {
        self.entity_in(K::TABLE)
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
    /// The words its declaring ABI keeps the loan of its key in ([`KeyLoan`]), where they lie,
    /// read where the row was put, so a door lends the key with no second look at the row.
    pub loan: core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>,
}

impl DeclaredEntity {
    /// Name `owner` in the loan of this entity's key ([`KeyLoan::own`]), or no one where the
    /// declaration states none (null). Called where the row was just written, under the take that
    /// wrote it.
    fn owned_by(&self, owner: *const ()) {
        if !owner.is_null() {
            // SAFETY: the words are a `KeyLoan`'s, transparent over them, of the row the caller
            // wrote under this take, so it stands and no loan of it was handed out.
            unsafe { self.loan.cast::<KeyLoan>().as_ref().own(owner) };
        }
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
    /// Whether it stood past [`KeyexprStage::Local`] as it was made or found, so that an entity
    /// named on it moves it to the wire no more: read where the hold was taken, with no second look
    /// at the row.
    pub told: bool,
    /// Whether every node holds it already, by the dictionary ([`ToldOn::held_by_all`]).
    #[cfg(feature = "shared-key-ids")]
    pub in_dictionary: bool,
    /// Where the row lies ([`KeyexprRow::held_at`]), read where the hold was taken, so a holder
    /// names its row with no second look at the table ([`KeyHold::taken`]). It reaches the row past
    /// the tables' borrow only where they keep their rows apart from themselves ([`Keyexprs`]'
    /// [`ROWS_STAY_APART`](crate::slot_map::SlotMap::ROWS_STAY_APART)); a fixed table's row lies in
    /// the tables, and the address reaches it only until they are next borrowed to change.
    pub at: core::ptr::NonNull<KeyexprFacts>,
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

/// A row of the session's declarations gone, written by [`SessionTables::undeclare`] where its
/// caller holds it: what the caller lets go of after the lock, and what is told of the going to the destinations
/// whose telling the told sets keep no mark of (the groups, and every face of a build that tells
/// each change as it is made). The retraction owed to each face the told sets mark is written as
/// the caller settles it ([`SessionTables::settle`]), after it told the others.
pub struct RowGone<T, K> {
    /// What the caller drops where it holds no lock: an entity's callback, or its row; `None` for
    /// a write filter, and while a call of the row runs, whose last unpin hands the row back.
    pub taken: Option<T>,
    /// The row whose going is told: the one undeclared, or the write filter a matching listener
    /// declared on a key owned, which went with it, the listener being told to no one.
    pub row: DeclaredRow,
    /// The id the retraction names: the entity's, or the one the write filter spent, which its
    /// Interest asked the links and the groups by; `0` for a row that has none.
    pub id: EntityId,
    /// The links the row was told to, which its retraction is told to.
    pub links: RowLinks,
    /// The facts the entity's retraction is told by, read off its row as it went.
    pub facts: Option<Retracting<K>>,
    /// Whether the links are told the retraction: for a write filter, whether it held an Interest;
    /// not for an entity's declaration taken back whole, which no destination was told, nor for an
    /// entity that took the session's own traffic alone.
    pub tells: bool,
    /// Whether the groups were asked by the id a write filter spent: an entity's filter, not one a
    /// matching listener owns or an aggregate's, which asked no group of its own.
    pub asked_groups: bool,
    /// The key expression declaration the row held last.
    pub key: Option<KeyexprGone>,
    /// The latch of a row a call of which runs, which the undeclaration that asked to join its
    /// calls waits on ([`Latched::join`]); `None` with `taken`.
    pub joined: Option<core::ptr::NonNull<CallLatch>>,
}

impl<T, K> RowGone<T, K> {
    /// The going of `row`, which answers nothing yet: each step of
    /// [`SessionTables::undeclare`] writes what it found.
    pub fn of(row: DeclaredRow) -> Self {
        Self {
            taken: None,
            row,
            id: 0,
            links: RowLinks::ANY,
            facts: None,
            tells: false,
            asked_groups: false,
            key: None,
            joined: None,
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
    /// the row but told to no peer ([`own_key::Made::told`]), are held `Local` again first, so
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
    /// standing going with the Interest it held, whose id it answers ([`RowGone::id`]).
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
            // What is left of a row held past its callback calls nothing, as a token.
            Listener::Closed(_) => Self::Token,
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
    /// as `ask` says, or none for one that asks the peers nothing ([`SessionTables::declare_write_filter_as`]). Its row is in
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
        /// Whether its Interest asks for aggregated answers, `None` for no Interest.
        ask: Option<bool>,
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
    kind: ListenerKind,
    facts: RowFacts,
    callback: C,
}

impl<C> ListenerAsk<C> {
    /// The entity's kind.
    pub const fn kind(&self) -> ListenerKind {
        self.kind
    }

    /// The origins a subscriber hears or a queryable answers; any for a token and a liveliness
    /// subscriber.
    pub fn origin(&self) -> Locality {
        self.facts.origin.get()
    }

    /// Whether a queryable answers for the whole of its key.
    pub fn complete(&self) -> bool {
        self.facts.complete.get()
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
        if self.kind == ListenerKind::Samples {
            self.facts.untold = RowFact::new(true);
        }
    }
}

// The row's facts and its callback are made here, once, as the row keeps them: the declaration
// then moves one value of every kind, where an ask per kind was taken apart and made again.
impl<S, L, T, Q> ListenerAsk<EntityCallback<S, L, T, Q>> {
    /// A subscriber taking what `origin` admits.
    pub fn subscriber(origin: Locality, callback: S) -> Self {
        Self {
            kind: ListenerKind::Samples,
            facts: RowFacts::of_origin(origin),
            callback: EntityCallback::Samples(callback),
        }
    }

    /// A queryable answering what `origin` admits, the whole of its key with `complete`, a
    /// history cache's with `history` ([`EntityAsk::queryable`]).
    pub fn queryable(origin: Locality, complete: bool, history: bool, callback: Q) -> Self {
        Self {
            kind: ListenerKind::Queries,
            facts: RowFacts::new(origin, complete, history),
            callback: EntityCallback::Queries(callback),
        }
    }

    /// The session's own liveliness token, which calls nothing: `token` stands for it where a
    /// build keeps tokens.
    pub fn token(token: T) -> Self {
        Self {
            kind: ListenerKind::Token,
            facts: RowFacts::of_origin(Locality::Any),
            callback: EntityCallback::Token(token),
        }
    }

    /// A liveliness subscriber, handed the tokens alive when it is declared with `history`.
    pub fn liveliness_subscriber(history: bool, callback: L) -> Self {
        Self {
            kind: ListenerKind::Tokens,
            facts: RowFacts::new(Locality::Any, false, history),
            callback: EntityCallback::Tokens(callback),
        }
    }

    /// The ask of a queryable, marked a history cache's; an ask of another kind as it was.
    pub fn history_cache(mut self) -> Self {
        if self.kind == ListenerKind::Queries {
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
        let Self {
            kind,
            facts,
            callback,
        } = self;
        match callback.try_make(with, samples, tokens, token, queries) {
            Ok(callback) => Ok(ListenerAsk {
                kind,
                facts,
                callback,
            }),
            Err((with, callback)) => Err((
                with,
                Self {
                    kind,
                    facts,
                    callback,
                },
            )),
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
/// by value, so the retraction is told once the row and the declarations it held went: the origin
/// of what it took, its key, the form that key was named by on the wire, and what its retraction
/// names beside its id ([`RetractionKey`]), none for an entity retracted by its
/// id alone. The key is the row's own, moved out of the row the undeclaration took; a row a call
/// of which runs stays in its slot until that call ends, and this holds its key once more. It is
/// one of the session's keys, let go of where the tables are held.
#[derive(Debug)]
pub struct Retracting<Key> {
    origin: Locality,
    complete: bool,
    wire: RetractionKey,
    names: Option<RetractionKey>,
    key: Key,
}

impl<Key: KeyBacking> Retracting<Key> {
    /// The origin of the traffic it took, or answered.
    pub fn origin(&self) -> Locality {
        self.origin
    }

    /// Whether it was a queryable that answered for the whole of its key.
    pub fn complete(&self) -> bool {
        self.complete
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
    /// The row of the write filter whose Interest it opened, to send: the sender reads the
    /// Interest from it (`WriteFilterRow::interest`). `None` for a write filter that asks the
    /// peers nothing.
    pub interest: Option<WriteFilterHandle>,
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
    /// A leg asked of each face whose bit `links` sets, one Final each; ends nothing.
    OweLinks { links: &'m [u64] },
    /// The legs of the faces whose bits `links` sets went out to nobody and are taken back, a
    /// group's with its whole count, and the get's end is read: the hold that asked or took back
    /// the get's legs is done with them. `cut` where a link they were to go to ended under the
    /// request, or did not take it: the fate that leaves the get, which goes on without that peer
    /// ([`GetFate::Lost`], [`GetFate::Unasked`]).
    TakeBack {
        links: &'m [u64],
        cut: Option<GetFate>,
    },
    /// A Final came from the face at `at`, from `member` of a group where the engine names one.
    Final { at: usize, member: Option<&'m [u8]> },
    /// The face at `at` lost its link: what it owed is taken, standing or ended, and a standing get
    /// it owed is cut short ([`GetFate::Lost`]).
    Lost { at: usize },
    /// The members the group at `at` has left owe `most` Finals: a standing get it owed more goes on
    /// without the rest, cut short as by [`Self::Lost`].
    #[cfg(feature = "session-multicast")]
    Left { at: usize, most: u16 },
    /// What the face at `at` owed is asked of another in its place: taken as a loss takes it, the
    /// get as whole as it was.
    Moved { at: usize },
}

/// What ending one leg of a get left of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegEnded {
    /// Other legs still owe their Final.
    Owed,
    /// That was the last leg: the get ended, answered ([`GetFate::Answered`]) or short of a Final
    /// ([`GetFate::cut_short`]).
    Over,
}

/// What the standing gets of one owner have of what a face was asked by them
/// ([`SessionTables::heard_of_face`]), the worse of two after the other.
#[cfg(feature = "reply-loss-marks")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FaceHeard {
    /// All of it, and each reply was handed.
    Whole,
    /// The face sent all of it, but a call of one of the gets runs or is waited for, and a reply of
    /// the face may be in it or behind it.
    BehindACall,
    /// The face owes none of them anything, but one that ended is still to be told so, with what it is
    /// short of.
    Untold,
    /// The face sent its end, but a reply of some face one of the gets asked was lost or may have been, or
    /// a face was not asked: nothing says whose that was.
    Holed,
    /// Not all of it.
    InPart,
}

/// What the tables made of a reply handed to a pending get (`SessionTables::admit_reply`).
#[derive(Debug)]
pub enum ReplyAdmitted<C> {
    /// Let through to the get's callback: the call begun on its row, made once the tables are
    /// let go, or `None` where the row begins none.
    Passed(Option<C>),
    /// Held back: by the get's consolidation for its end, or for the end of the call of it that runs.
    Held,
    /// Not handed on: no standing get of the handle, or a reply older than what its key holds.
    Dropped,
    /// Not handed on: the get stands and waits for the face, and does not ask for the reply's key, or
    /// that is a text no key matches.
    Refused,
    /// Not handed on, though its get stands and takes it: no room to wait for the call of the get
    /// that runs. The get is told at its end ([`GetFate::Short`]).
    Lost,
}

impl<C> ReplyAdmitted<C> {
    /// The call begun for the reply, where one was.
    #[inline(always)]
    pub fn call(self) -> Option<C> {
        match self {
            Self::Passed(call) => call,
            Self::Held | Self::Dropped | Self::Refused | Self::Lost => None,
        }
    }
}

/// What the tables have for an answer that is not read yet (`SessionTables::place_answer`).
#[cfg(feature = "storage-profile")]
#[derive(Debug)]
#[must_use = "what is taken stays taken until its reply is admitted or it is let go of"]
pub enum AnswerPlace<C> {
    /// It needs none: no get stands to take it.
    Unneeded,
    /// What it is handed or kept by, whatever other answers come before it is admitted.
    Taken(Reserved<C>),
    /// It has to wait for its get's running call, and there is no room for one more.
    Full,
}

/// What an answer not read yet holds of its get (`SessionTables::place_answer`).
#[cfg(feature = "storage-profile")]
#[derive(Debug)]
#[must_use = "what is taken stays taken until its reply is admitted or it is let go of"]
pub enum Reserved<C> {
    /// The place it waits in for the end of the call that runs
    /// (`SessionTables::let_go_place`).
    Place(crate::reply_hold::ReplyPlace),
    /// The call of the get's row it is handed in, begun, so none begins beside it: its holder ends it
    /// where it is not made.
    Call(C),
}

/// A reply of a get that waited for the end of a call of it, taken to be handed
/// ([`SessionTables::take_waiting`]).
#[cfg(feature = "storage-profile")]
#[must_use = "the reply lent is held by no get, and the call begun is to be ended"]
pub struct WaitingReplies<F: RowCallbacks, P: Storage> {
    /// The get.
    pub handle: PendingGetHandle,
    /// The reply that came first, to hand and then give back
    /// ([`HeldLentChain::give_back`](crate::reply_hold::HeldLentChain::give_back)).
    pub held: crate::reply_hold::HeldLentChain<P>,
    /// The call of the get's row it is handed in.
    pub call: RowCall<PendingGet<F, P>>,
}

/// The request id the get `handle` names carries on every leg: the handle's word with its
/// generation just above the row ([`crate::wire_id::request_id_of_word`]), never zero. A
/// row held again is taken at another generation, so the id of the get it held before names no
/// get; an id is held again only once its row's generation wraps.
pub fn request_of(handle: PendingGetHandle) -> RequestId {
    crate::wire_id::request_id_of_word(handle.to_bits().get())
}

/// The get whose legs carry `request`, read off the id with no look at the tables: [`request_of`]
/// read back, `None` for an id no handle makes. Whether that get stands, and is a query's, is its
/// row's to say (`SessionTables::admit_reply`, [`SessionTables::pending_get`]).
pub fn get_of_request(request: RequestId) -> Option<PendingGetHandle> {
    let word = crate::wire_id::request_word(request);
    PendingGetHandle::from_bits(core::num::NonZeroU32::new(word)?)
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

/// What completes the timestamp stack of each reply of a get as it is admitted, handed as its row is
/// filled ([`GetSlot::fill`]): of no size in a build whose messages carry no stack, so an engine
/// built without them fills the row alike beside a crate whose build turned them on here.
#[derive(Default)]
pub struct GetArrival {
    #[cfg(feature = "pubsub-ts-stack")]
    by: Option<crate::reply_sink::ReplyArrival>,
}

#[cfg(feature = "pubsub-ts-stack")]
impl From<Option<crate::reply_sink::ReplyArrival>> for GetArrival {
    fn from(by: Option<crate::reply_sink::ReplyArrival>) -> Self {
        Self { by }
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
    /// What the get is begun with, read where its caller wrote it.
    ask: &'a PendingGetAsk<'a>,
    /// The request id its legs carry in place of its handle's, 0 for the handle's.
    narrow: u16,
    /// Its place in the order gets are asked in.
    asked: u16,
    #[cfg(feature = "liveliness-get")]
    interest: crate::wire_id::InterestId,
}

impl<'a, F: RowCallbacks, P: Storage> GetSlot<'a, F, P> {
    /// What the get will be once filled: its row, and the id each leg's ask carries.
    pub fn begun(&self) -> GetBegun {
        self.begun
    }

    /// The get begun, `callback` written into its row where the row stays, its replies handed with
    /// their timestamps when `expose`, asked for `owner`, which an end of that owner's gets picks
    /// it by ([`GetsPicked::Owner`]), owing a Final of each face whose bit `links` sets, where its
    /// caller knows them by now, its replies' stacks completed by `arrival` as each is admitted,
    /// and the gets' due time lowered to its deadline: what was begun, and the row as it lies.
    /// Every column the reservation did not judge is written here, once, so the slot is never
    /// moved to be told one.
    pub fn fill(
        self,
        callback: F::Reply,
        expose: bool,
        owner: Option<GetsOwner>,
        links: &[u64],
        arrival: GetArrival,
    ) -> (GetBegun, &'a PendingGet<F, P>) {
        use crate::get_legs::LegColumn;
        let mut owed: F::GetLegs = Default::default();
        owed.owe_links(links);
        let GetArrival {
            #[cfg(feature = "pubsub-ts-stack")]
            by,
        } = arrival;
        let (_, row) = self.vacant.insert(GetRow {
            gate: self.gate,
            mode: get_row::Judged::of(self.ask.accept, self.ask.mode),
            owed,
            until: self.ask.deadline,
            fate: get_row::FateCell::standing(),
            replies: get_row::RepliesSaid::new(expose),
            beside: self.narrow,
            asked: self.asked,
            heard: 0,
            #[cfg(feature = "liveliness-get")]
            interest: self.interest,
            #[cfg(feature = "storage-profile")]
            held: crate::reply_hold::HeldChainCell::default(),
            #[cfg(feature = "addressed-gets")]
            answerer: None,
            #[cfg(feature = "pubsub-ts-stack")]
            arrival: by,
            owner,
            callback: Latched::new(callback),
        });
        lower_due(self.get_due, self.ask.deadline);
        (self.begun, row)
    }
}

/// The id a new key expression declaration takes ([`SessionTables::mint_expr`]).
struct MintedId {
    id: ExprId,
    /// Whether it is the key's own by the rule asked ([`KeyIdRule::own_id`]).
    #[cfg(feature = "shared-key-ids")]
    in_dictionary: bool,
}

/// Which ids a key expression declaration of the session's own may take
/// ([`SessionTables::mint_expr`]), asked beside the tables it is declared in: a rule that held what
/// they keep would hold them while the mint moves their count.
trait KeyIdRule<F: RowCallbacks, P: Storage> {
    /// The first id from `from` on, never 0, that a declaration may take; `None` when it may take
    /// none up to the last. One question however many ids lie refused in a row, as a dictionary's
    /// do from 1 on.
    fn next_from(&self, tables: &SessionTables<F, P>, from: ExprId) -> Option<ExprId>;

    /// The id a declaration of `key` takes where no declaration stands under it, which no
    /// declaration of another key takes: none unless the rule names one.
    fn own_id(&self, _tables: &SessionTables<F, P>, _key: &str) -> Option<ExprId> {
        None
    }
}

/// The ids a key expression declaration of a session's own may take beside the key ids its
/// deployment shares ([`SessionTables::shared_key_ids`]), any id where the session holds none: a key
/// of the dictionary the dictionary's own id for it, which names that key in this session's space
/// too, and any other key none of the dictionary's. So an id alone says whether a declaration was of
/// a key of the dictionary, which is what a link of the `shared` form sends no retraction by
/// (`LinkKeys::withholds_retraction`). In a build of groups none takes the number the session asks its
/// groups for tokens by (`SessionTables::group_ask_number`), which each ask declares and takes back.
struct OwnIds;

impl<F: RowCallbacks, P: Storage> KeyIdRule<F, P> for OwnIds {
    fn next_from(&self, tables: &SessionTables<F, P>, from: ExprId) -> Option<ExprId> {
        #[cfg(feature = "shared-key-ids")]
        let next = match tables.shared_key_ids() {
            Some(ids) => ids.next_free_id(from)?,
            None => from,
        };
        #[cfg(not(feature = "shared-key-ids"))]
        let next = from;
        // Every number past that one is of a list.
        #[cfg(feature = "session-multicast")]
        if tables
            .group_ask_number()
            .is_some_and(|asks| next >= asks.get())
        {
            return None;
        }
        #[cfg(not(any(feature = "shared-key-ids", feature = "session-multicast")))]
        let _ = tables;
        Some(next)
    }

    #[cfg(feature = "shared-key-ids")]
    fn own_id(&self, tables: &SessionTables<F, P>, key: &str) -> Option<ExprId> {
        tables.shared_key_ids().and_then(|ids| ids.id_of(key))
    }
}

#[cfg(test)]
impl<F: RowCallbacks, P: Storage, R: Fn(ExprId) -> bool> KeyIdRule<F, P> for R {
    fn next_from(&self, _tables: &SessionTables<F, P>, from: ExprId) -> Option<ExprId> {
        (from..=ExprId::MAX).find(|id| self(*id))
    }
}

/// How many rows of the kinds a session asks after with no walk of the table of entities stand in
/// it. Neither is wider than the count of the table's rows is.
#[derive(Default)]
struct KindCounts {
    /// The session's own tokens, so a session that holds none reads no row to find it so
    /// ([`OwnTokens::len`]).
    #[cfg(any(test, feature = "liveliness-token"))]
    own_tokens: u16,
    /// The liveliness subscribers, so a peer's token none can hear costs no walk of the table's rows
    /// ([`SessionTables::hears_tokens`]).
    #[cfg(any(test, feature = "liveliness-subscriber"))]
    token_hearers: u16,
}

impl KindCounts {
    /// Count a row of `kind`, in tables that hand their rows to `F`, written (`by` 1) or gone (-1),
    /// where it is of one of the kinds counted: the one write of a row and the one end of it alone
    /// do.
    #[inline(always)]
    fn count<F: RowCallbacks>(&mut self, kind: ListenerKind, by: i16) {
        #[cfg(any(test, feature = "liveliness-token"))]
        if <F::LivelinessPresence as Presence>::KEPT && kind == ListenerKind::Token {
            self.own_tokens = self.own_tokens.wrapping_add_signed(by);
        }
        #[cfg(any(test, feature = "liveliness-subscriber"))]
        if <F::LivelinessPresence as Presence>::KEPT && kind == ListenerKind::Tokens {
            self.token_hearers = self.token_hearers.wrapping_add_signed(by);
        }
        #[cfg(not(any(test, feature = "liveliness-token", feature = "liveliness-subscriber")))]
        let _ = (kind, by, core::marker::PhantomData::<F>);
    }
}

/// Whether a row of `kind`, in tables that hand their rows to `F`, is a token of the session's own,
/// which is listed among the rows that say its key as a peer's is (`crate::key_arena::postings`).
#[inline(always)]
fn lists_key<F: RowCallbacks>(kind: ListenerKind) -> bool {
    <F::LivelinessPresence as Presence>::KEPT && kind == ListenerKind::Token
}

/// The session's one table set. See the module.
pub struct SessionTables<F: RowCallbacks, P: Storage = Profile> {
    /// What is kept over every row of what each face's peer was told of the declarations, and of the
    /// retractions owed ([`told::ToldState`]).
    told: F::Told,
    keys: P::Keys,
    /// The entity ids handed out.
    next_entity: EntityIds,
    /// The generation the one table of entities was seeded at ([`Self::seed_generations`]): a
    /// word of an entity under it names a row of a session before this one.
    generation_floor: u32,
    /// The next key expression id to try: 0 is tried as 1, so tables of all zero bytes mint 1
    /// first.
    next_expr: ExprId,
    /// Whether an id from `next_expr` on may have been minted already: the count went past the last
    /// id, or was set back ([`Self::expr_ids_from`]). Until then no row holds the next one.
    exprs_reused: bool,
    /// The key ids every node of the deployment shares, where the session was opened with them
    /// ([`Self::hold_shared_key_ids`]): the session's one hold of them for its own keys and its
    /// peers', lent with its id space to whoever resolves a key.
    #[cfg(feature = "shared-key-ids")]
    shared_key_ids: crate::bounded::ZeroOption<crate::shared_key_ids::KeyIds>,
    /// Whether every peer that stands holds them ([`Self::peers_hold_shared_key_ids`]).
    #[cfg(feature = "shared-key-ids")]
    peers_hold_key_ids: OfMatch,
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
    /// Moves after every write filter undeclared, and after every subscriber or queryable while a
    /// write filter stands ([`Self::declared_epoch`]).
    declared_epoch: u64,
    /// Moves after every write filter declared or undeclared, and every key expression held back for
    /// a peer's match ([`Self::filter_moves`]).
    filter_moves: crate::declare::remote::FilterMoves,
    /// What decides which keys a peer's message may be on, asked before any subscriber is looked
    /// up and before a Response's get is ([`Self::set_key_gate`]): one for the session, whichever
    /// face the message came from.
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
    /// How many rows of the kinds read with no walk stand in the table of entities.
    kinds: KindCounts,
    /// What holds each kind of row of the table of entities to its own bound.
    subscriber_bounds: SubscriberBounds,
    write_filters: WriteFiltersKept<F, P>,
    /// What holds a plane's write filters to its own bound in the table the two planes share.
    plane_bounds: PlaneBounds,
    pending_gets: PendingGetsKept<F, P>,
    /// The place of the snapshot an Interest's id named last ([`Self::snapshot_get`]).
    #[cfg(feature = "liveliness-get")]
    snapshot_at: core::cell::Cell<u16>,
    /// At or before the earliest deadline of a standing get, past by one so that zero is none and
    /// the tables' zero bytes hold no deadline: lowered as gets begin, left where it is as they stop
    /// standing, and worked out again by the walk that times out the gets past it
    /// ([`Self::time_out_gets`]), so a driver's wait reads it with no walk
    /// ([`Self::next_get_deadline`]).
    get_due: u64,
    /// The millisecond the gets' deadlines were last read at, which an answer admitted after came at
    /// ([`Self::waits_on`]).
    read_ms: u32,
    /// How many gets were asked, which wraps.
    gets_asked: u16,
    /// The claim the gets that end now are of, as its word ([`EndedGets`]): what a hold that may
    /// have ended one reads with no walk ([`Self::take_ended_gets`]).
    ending: u32,
    /// The get that ended last, for the claim that holds it alone.
    last_ended: Option<PendingGetHandle>,
    /// The request ids its queries carry while a link of the session keeps them narrow
    /// ([`Self::keep_requests_to`]).
    requests: crate::wire_id::NarrowRequests,
    /// Those of them an answer may still come under though their query is over.
    abandoned: abandoned::Abandoned,
    /// The links that had no room for a get that waits for some ([`Self::wait_for_room`]), a bit each.
    #[cfg(feature = "reply-loss-marks")]
    unasked: <F::GetLegs as crate::get_legs::LegColumn>::Links,
    /// What the consolidating gets hold back (`admit_reply`).
    #[cfg(feature = "storage-profile")]
    held: crate::reply_hold::HeldReplies<P>,
    /// The one handle to the rows of every table, on a policy whose set lends its tables their
    /// rows ([`Storage::ROWS_LENT_BY_SET`]), which the walk of the tables' description writes: of
    /// the provenance of the block they lie in, so a row read in place by a call made after the
    /// tables are let go is reached through no reference to them. Nothing elsewhere.
    rows: P::Lend<SessionTableRows<F, P>>,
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

/// What a row of either table keeps beside its key, which the one body that writes a row takes
/// ([`SessionTables::write_row`]).
enum RowWrite<'a, F: RowCallbacks> {
    /// An entity's, in the one table of entities: its facts, its links and its callback, whose kind
    /// is the row's and is stated beside it by who knows it, so the row is written without asking the
    /// callback; and where a refusal leaves what the caller lets go of where it holds no lock.
    Listener(
        ListenerKind,
        RowFacts,
        RowLinks,
        ListenerCallback<F>,
        &'a mut Option<TakenRow<F>>,
    ),
    /// A write filter's, in the write filters' table: its ask, read where its door wrote it, and the
    /// links its entity writes on.
    Filter(&'a FilterAsk<'a>, RowLinks),
}

impl<F: RowCallbacks> RowWrite<'_, F> {
    /// Leave what a refused row's caller lets go of where it holds no lock.
    // Out of line: a row is written on the way past it.
    #[cold]
    #[inline(never)]
    fn leave(self) {
        if let Self::Listener(.., callback, left) = self {
            *left = Some(TakenRow::of_listener(callback));
        }
    }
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

/// A key a table refused to keep, as the declaration's refusal.
fn unkept(why: KeyUnkept) -> RegisterError {
    match why {
        KeyUnkept::TooLong => RegisterError::KeyexprTooLong,
        KeyUnkept::NoRoom => RegisterError::TableFull,
    }
}

/// A key expression declaration that went with the last hold of it, as its retraction is told:
/// its id and the links it was told to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyexprGone {
    /// The row it held, which is gone: what the faces it was told to are read by.
    pub handle: KeyexprHandle,
    /// The id its retraction names.
    pub id: ExprId,
    /// The faces it was told to.
    pub on: ToldOn,
    /// Whether the peers were told it ([`KeyDeclarationRow::told`]), so its retraction goes on the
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

/// A declaration found with its row: the handle the table knows it by and the row it reads.
type FoundKeyexpr<'a, Key, Len> = Option<(KeyexprHandle, KeyexprRow<'a, Key, Len>)>;

impl<'a, Key, Len: crate::bounded::KeyLength, Rows: RowLayout>
    SlotsRef<'a, kind::Keyexpr, KeyDeclarationRow<Key>, Rows, KeyexprHead<Len>>
{
    /// The live declaration `handle` names, read with its head ([`KeyexprRow`]).
    pub fn declared(&self, handle: KeyexprHandle) -> Option<KeyexprRow<'a, Key, Len>> {
        let (row, head) = self.get_headed(handle)?;
        Some(KeyexprRow::of((handle, row, head)).1)
    }

    /// Every live declaration, in slot order, each read with its head ([`KeyexprRow`]).
    pub fn declarations(
        self,
    ) -> impl Iterator<Item = (KeyexprHandle, KeyexprRow<'a, Key, Len>)> + 'a {
        self.iter_headed().map(KeyexprRow::of)
    }
}

impl<'a, Key, Len: crate::bounded::KeyLength, Rows: RowLayout>
    SlotsMut<'a, kind::Keyexpr, KeyDeclarationRow<Key>, Rows, KeyexprHead<Len>>
{
    /// [`SlotsRef::declared`], of the lend to change.
    pub fn declared(&self, handle: KeyexprHandle) -> Option<KeyexprRow<'_, Key, Len>> {
        self.read().declared(handle)
    }
}

impl<Key, Len: crate::bounded::KeyLength>
    Entry<'_, kind::Keyexpr, KeyDeclarationRow<Key>, KeyexprHead<Len>>
{
    /// The declaration the entry found, read with its head ([`KeyexprRow`]).
    pub fn declared(&self) -> Option<KeyexprRow<'_, Key, Len>> {
        self.get().map(|_| KeyexprRow::by_head(self.head()))
    }
}

/// The declaration the wire names by `id` and its row: the one search of the declarations by id,
/// which every lookup that knows only the id reads. Generic over the row's key and not the
/// storage, so storages that keep the same key share the one body.
#[inline(never)]
pub(crate) fn keyexpr_row_by_id<Key, Len: crate::bounded::KeyLength, Rows: RowLayout>(
    keyexprs: SlotsRef<'_, kind::Keyexpr, KeyDeclarationRow<Key>, Rows, KeyexprHead<Len>>,
    id: ExprId,
) -> FoundKeyexpr<'_, Key, Len> {
    #[cfg(test)]
    crate::slot_map::finds::one();
    keyexprs.declarations().find(|(_, row)| row.id() == id)
}

/// `key` as the wire carries it, by the declarations of `keyexprs` ([`SessionTables::wire_of`]).
// Out of line: each writer of a declaration and of its retraction inlined the lookup of its
// prefix and the cut of its suffix.
#[inline(never)]
fn wire_form<'k, P: Storage>(
    keyexprs: KeyexprsRef<'_, P>,
    key: &'k EntityKey<P::Key>,
) -> WireForm<'k> {
    wire_form_under(
        key.prefix
            .and_then(|prefix| keyexprs.declared(prefix))
            .filter(|row| !row.by_match()),
        text(&key.key),
    )
}

/// `whole` as the wire carries it, named by the declaration `prefix`, whose key starts `whole`,
/// where it stands and the peers were told it, and whole otherwise.
// Out of line: every form of a key named by a declaration is cut by this one body.
#[inline(never)]
fn wire_form_under<'k, Key: KeyBacking, Len: crate::bounded::KeyLength>(
    prefix: Option<KeyexprRow<'_, Key, Len>>,
    whole: &'k str,
) -> WireForm<'k> {
    let literal = WireForm {
        mapping: 0,
        suffix: whole,
    };
    let Some(row) = prefix.filter(|row| row.told()) else {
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
    let wire = retraction_key(wire_form::<P>(keyexprs, key));
    let names = key.retraction_names(wire, || {
        retraction_key(wire_form_under(
            key.named
                .and_then(|named| keyexprs.declared(named))
                .filter(|row| !row.by_match()),
            text(&key.key),
        ))
    });
    (wire, names)
}

/// `form` as a retraction names it.
fn retraction_key(form: WireForm<'_>) -> RetractionKey {
    RetractionKey::declared(form.mapping, form.suffix)
}

/// One hold of the declaration `entry` found given back: what its retraction is told by once its
/// last holder let go of it and its row went, owed to the faces `told` tells it to
/// ([`told::owe_if_told`]). A told one `retires` keeps stays, `Retired`, and
/// nothing is answered, as of one still held.
// Out of line: an entity's going and a key's release give a hold back by this one body.
#[inline(never)]
fn give_back_hold<Key, Len: crate::bounded::KeyLength>(
    handle: KeyexprHandle,
    mut entry: Entry<'_, kind::Keyexpr, KeyDeclarationRow<Key>, KeyexprHead<Len>>,
    retires: bool,
    told: &mut impl told::ToldState,
) -> Option<KeyexprGone> {
    let row = entry.declared()?;
    if !row.count().release() {
        return None;
    }
    let gone = KeyexprGone {
        handle,
        id: row.id(),
        on: row.told_on(),
        told: row.told(),
    };
    if retires && (row.stage() == KeyexprStage::OnWire || row.by_match()) {
        row.stage.set(KeyexprStage::Retired);
        return None;
    }
    told::owe_if_told(told, ToldTable::Keyexprs, handle, &mut entry, |row| {
        &row.faces
    });
    let _ = entry.discard();
    Some(gone)
}

/// A row's key as its admission kept it ([`admit_key`]), for the row to be written with.
struct AdmittedKey<Key> {
    key: Key,
    /// The declaration the key is named by ([`EntityKey::prefix`]).
    prefix: Option<KeyexprHandle>,
    /// The declaration of the entity's own key ([`EntityKey::named`]).
    named: Option<KeyexprHandle>,
    /// The id the row is numbered by, `0` for a row numbered by none.
    id: EntityId,
    /// The declaration the row lends its key with, with where it lies.
    lent: Option<(KeyexprHandle, core::ptr::NonNull<KeyexprFacts>)>,
}

/// The slot an admitted row is written in, of either table, its key, and the schema a write
/// filter's keeps ([`SessionTables::admit`]).
type AdmittedRow<'a, P> = (
    Vacant<'a, (), ()>,
    AdmittedKey<<P as Storage>::Key>,
    Option<<<P as Storage>::Key as KeyBacking>::Bytes>,
);

/// `text` kept as a row keeps it, named on the wire as `form` asks where it can be, each
/// declaration it names found once, and one whose hold `form` hands not at all, numbered from `ids` (`None` for a row nothing names on
/// the wire, which spends none of the bounded ids) and holding the one declaration its row holds
/// ([`EntityKey::holds`]): the first refusal met, with nothing kept, held or numbered. Its caller
/// took the row's slot first, so nothing refuses the row past this. A declaration no longer
/// declared is not held.
// In the frame of the one body that writes a row, which it is a step of.
#[inline(always)]
fn admit_key<P: Storage>(
    keys: &P::Keys,
    keyexprs: KeyexprsRef<'_, P>,
    ids: Option<&mut EntityIds>,
    text: &str,
    form: KeyForm,
) -> Result<AdmittedKey<P::Key>, RegisterError> {
    // One whose hold is handed was declared of this entity's key, and that hold keeps its row where
    // the caller read it.
    let handed = form.handed();
    let prefix = form.prefix.and_then(|prefix| {
        handed.filter(|(own, _)| *own == prefix).or_else(|| {
            keyexprs
                .declared(prefix)
                .filter(|row| text.starts_with(KeyBacking::as_str(&row.key)))
                .map(|row| (prefix, row.held_at()))
        })
    });
    // The declaration of the entity's own key the form states.
    let named = handed.or_else(|| {
        form.own.and_then(|own| match prefix {
            Some((handle, _)) if handle == own.handle => prefix,
            _ => Some((own.handle, keyexprs.declared(own.handle)?.held_at())),
        })
    });
    // Where the policy's keys are shared ones and the declaration of the entity's own key keeps the
    // text, the row takes that key, with no search of them.
    let own = named
        .map(|(_, at)| {
            &KeyexprRow::<P::Key, P::KeyLen>::by_head(at.cast())
                .row()
                .key
        })
        .filter(|own| own.held().is_some() && KeyBacking::as_str(*own) == text);
    let key = match own {
        Some(own) => own.clone(),
        None => or_refuse!(KeyMaker::key(keys, text), why => unkept(why)),
    };
    let id = match ids.as_ref().map(|ids| ids.next()) {
        Some(Some(next)) => next,
        Some(None) => {
            cold_path();
            return Err(RegisterError::IdsExhausted);
        }
        None => 0,
    };
    // The one hold the row takes, none where the caller handed it the hold, which counts it
    // already. A row that named a declaration whose count is full while holding nothing would name
    // one its last counted holder's going retracts, so it is refused. A declaration that had gone
    // when it was found takes none, as one that went is held by nothing.
    //
    // SAFETY: the row stands in `keyexprs`, which stays borrowed here: found in it above, or held
    // by the hold handed.
    let held = named
        .or(prefix)
        .map(|(handle, at)| (handle, at, unsafe { at.as_ref() }));
    if let Some((handle, _, facts)) = held.filter(|_| handed.is_none()) {
        if facts.count().hold(handle) == Err(RowHoldRefused::Full) {
            cold_path();
            return Err(RegisterError::KeyexprHoldsFull);
        }
    }
    if let Some(ids) = ids {
        ids.spend(id);
    }
    // One on a set names the key only on the links of its set, so the program, which may name the
    // key on any link, is lent the text alone.
    let lent = held
        .filter(|(_, _, facts)| facts.links().admits(FaceLink::UNNAMED))
        .map(|(handle, at, _)| (handle, at));
    Ok(AdmittedKey {
        key,
        prefix: prefix.map(|(handle, _)| handle),
        named: named.map(|(handle, _)| handle),
        id,
        lent,
    })
}

/// What a row of the one table of entities keeps of its ask beside its key, its links and its
/// callback: the origins a subscriber hears or a queryable answers, whether a queryable answers for
/// its whole key, whether a liveliness subscriber asked for the tokens alive.
#[derive(Debug)]
struct RowFacts {
    origin: RowFact<Locality>,
    complete: RowFact<bool>,
    history: bool,
    /// A subscriber's under an aggregate: told to no peer, the aggregate's row told for it.
    #[cfg(feature = "declaration-aggregation")]
    untold: RowFact<bool>,
}

impl RowFacts {
    /// The facts of a row that reads none of them but its origin.
    fn of_origin(origin: Locality) -> Self {
        Self::new(origin, false, false)
    }

    /// Whether its entity is told to no peer: a subscriber's under an aggregate.
    fn is_untold(&self) -> bool {
        #[cfg(feature = "declaration-aggregation")]
        return self.untold.get();
        #[cfg(not(feature = "declaration-aggregation"))]
        false
    }

    /// The facts of a row hearing or answering `origin`, `complete` and with `history`.
    fn new(origin: Locality, complete: bool, history: bool) -> Self {
        Self {
            origin: RowFact::new(origin),
            complete: RowFact::new(complete),
            history,
            #[cfg(feature = "declaration-aggregation")]
            untold: RowFact::new(false),
        }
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
            exprs_reused: false,
            #[cfg(feature = "shared-key-ids")]
            shared_key_ids: crate::bounded::ZeroOption::NONE,
            #[cfg(feature = "shared-key-ids")]
            peers_hold_key_ids: OfMatch::new(false),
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
            kinds: KindCounts::default(),
            subscriber_bounds: SubscriberBounds::UNBOUND,
            write_filters: <F::FilterPresence as Presence>::empty::<WriteFilters<P>>(),
            plane_bounds: PlaneBounds::UNBOUND,
            pending_gets: <F::GetPresence as Presence>::empty::<PendingGets<F, P>>(),
            #[cfg(feature = "liveliness-get")]
            snapshot_at: core::cell::Cell::new(0),
            get_due: 0,
            read_ms: 0,
            gets_asked: 0,
            ending: 0,
            last_ended: None,
            requests: crate::wire_id::NarrowRequests::default(),
            abandoned: Default::default(),
            #[cfg(feature = "reply-loss-marks")]
            unasked: Default::default(),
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
        // An answer a peer's side keeps for a key, and a filter's verdict, hold what the gate it
        // replaces admitted.
        self.subscriber_epoch = self.subscriber_epoch.wrapping_add(1);
        self.declared_epoch = self.declared_epoch.wrapping_add(1);
    }

    /// A row of a kind a verdict reads, as `judged` says, came, went or changed: the declared epoch
    /// moves ([`Self::declared_after`]).
    #[inline(always)]
    fn count_declared(&mut self, judged: bool) {
        self.declared_epoch = self.declared_after(judged);
    }

    /// The declared epoch once a row of a kind a verdict reads, as `judged` says, came, went or
    /// changed: past what it is where a write filter stands to be judged by it. Where none does
    /// there is no verdict to take again, and the filter declared next has none either until one is
    /// asked for.
    #[inline(always)]
    fn declared_after(&self, judged: bool) -> u64 {
        let moved = judged && !self.keeps_no_write_filter();
        self.declared_epoch.wrapping_add(u64::from(moved))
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

    /// What the subscribers' rows were last written under: another value once a row was written that a
    /// message handed before did not reach. The count the plans are read under where the build keeps
    /// one, else the last entity id handed out.
    #[cfg(feature = "group-link-once")]
    pub fn rows_written(&self) -> u32 {
        match self.plan_count() {
            0 => self.last_entity_id(),
            count => count,
        }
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

    /// Where the rows of the one table of entities lie, a row told ([`Self::publish_rows_to`]) by
    /// its place alone.
    pub fn entity_ground(&self) -> crate::slot_map::RowsGround<Subscriber<F, P>>
    where
        P: Storage<Layout = crate::slot_map::InSlot>,
    {
        self.subscribers.ground_in(self.subscribers_lend())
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

    /// The rows of `kind` the open left in the one table of entities: none for a kind the tables
    /// keep no row of.
    fn entity_bound(&self, kind: ListenerKind) -> usize {
        match Self::keeps(kind) {
            true => self.subscriber_bounds.of_kind(kind),
            false => 0,
        }
    }

    /// Whether a row counted under `quota`, of which the open left `bound`, finds room: the one
    /// reading of every kind's room, in either table. A row that counts under a quota has a slot of
    /// its table, so a bound past every slot taken has room whatever kinds took them, and no row is
    /// counted.
    #[inline(always)]
    fn room(&self, quota: Quota, bound: usize) -> Result<(), RegisterError> {
        // Whether the table is full is read apart from the take of a slot only where a slot may be
        // kept past its row, which the refusal names; the take refuses a full one either way.
        let (taken, full) = if quota.is_filter() {
            let filters = self.write_filters_table();
            (
                filters.map_or(0, |filters| filters.len()),
                Self::TOLD_KEPT && filters.is_some_and(|filters| filters.is_full()),
            )
        } else {
            (
                self.subscribers.len(),
                Self::TOLD_KEPT && self.subscribers.is_full(),
            )
        };
        if taken < bound && !full {
            return Ok(());
        }
        self.crowded_room(quota, bound, full)
    }

    /// [`Self::room`] where the slots taken reach the bound, or the table is `full`: the rows that
    /// stand under the quota are fewer than the bound, then the table has a slot. A slot kept past
    /// a row that went, until its retraction is told, counts under no quota: it holds a slot the
    /// rows of another kind may find taken, and no row its own kind may declare. Tables that keep
    /// no row of a kind besides the subscribers' hold subscribers alone, under the table's own rows.
    ///
    /// A history cache's queryable takes one of the share of rows kept for caches while one is free
    /// there; past it, and for an application's, the queryables of the common rows,
    /// `MAX_QUERYABLES` (`bound`), are an application's and every cache's past the share. The rows
    /// the open kept for caches are never an application's, so a lowered share leaves those it no
    /// longer covers idle rather than lend them to it.
    // Out of line: a table under its bounds never comes here, and the walks would lie in the middle
    // of the one body that writes every row.
    #[cold]
    #[inline(never)]
    fn crowded_room(&self, quota: Quota, bound: usize, full: bool) -> Result<(), RegisterError> {
        let filter = quota.is_filter();
        let table = match filter {
            true => ToldTable::Filters,
            false => ToldTable::Entities,
        };
        if filter || Self::OTHER_ROWS || bound == 0 {
            let queryable = Self::QUERYABLE_ROWS
                && matches!(quota, Quota::Queryables | Quota::HistoryQueryables);
            let cache = queryable && quota == Quota::HistoryQueryables;
            let caches = match queryable {
                true => self.counted_under(table, Quota::HistoryQueryables),
                false => 0,
            };
            let common = if cache { Quota::Queryables } else { quota };
            let held = self.counted_under(table, common);
            let (_, share) = self.subscriber_bounds.history();
            let fits = (cache && caches < share)
                || held.saturating_add(caches.saturating_sub(share)) < bound;
            if !fits {
                return Err(RegisterError::TableFull);
            }
        }
        self.table_room(table, full)
    }

    /// The rows that stand under `quota` in `table`, the entities' or the write filters', each under
    /// the quota its own facts name: the one count every kind's bound is judged by.
    // Out of line: a quota known where it is asked would lay the walk of the whole table there again.
    #[inline(never)]
    fn counted_under(&self, table: ToldTable, quota: Quota) -> usize {
        #[cfg(test)]
        quota_counts::one();
        if table == ToldTable::Filters {
            self.kept_write_filter_rows()
                .filter(|(_, row)| Quota::of_filter(row.plane, row.owner) == quota)
                .count()
        } else {
            self.entity_rows()
                .filter(|(_, row)| {
                    Quota::of_entity(row.callback.kind(), row.stated.history) == quota
                })
                .count()
        }
    }

    /// The rows the session's open kept for the queryables of history caches, the share of them
    /// the caches take now and the caches' queryables declared.
    pub fn history_queryables(&self) -> HistoryQueryables {
        let (reserved, share) = self.subscriber_bounds.history();
        HistoryQueryables {
            reserved,
            share,
            declared: self.counted_under(ToldTable::Entities, Quota::HistoryQueryables),
        }
    }

    /// State the share of the rows kept for history caches the caches take from now on: at most
    /// the rows the open kept, refused past them with nothing changed, and refused whatever it is
    /// where the open kept none. A lower share keeps the caches already declared; the next cache past it takes a row of `MAX_QUERYABLES`, as an
    /// application's does, or is refused where none is free.
    pub fn share_history_queryables(&mut self, share: usize) -> Result<(), ShareRefused> {
        let (reserved, _) = self.subscriber_bounds.history();
        if reserved == 0 || share > reserved {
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
            table.limit_to(rows.pending_gets);
        }
        #[cfg(feature = "storage-profile")]
        self.held.limit_to(rows.held_replies);
    }

    // ---- key expressions -------------------------------------------------------------------

    /// Declare `key`, or hold the declaration of it the session made already once more.
    pub fn declare_keyexpr(&mut self, key: &str) -> Result<KeyexprDeclared, RegisterError> {
        self.declare_keyexpr_where(key, false)
    }

    /// Hold `ids`, the key ids every node of the deployment shares: a key of theirs is declared
    /// under its id there and no other key under one of theirs, and an id that neither the peer's
    /// space nor this one holds is read in them, on every plane that resolves a key against this
    /// session's space. Told once, before the session declares a key and before a link of it
    /// carries anything; `None` for a session opened with none.
    #[cfg(feature = "shared-key-ids")]
    pub fn hold_shared_key_ids(&mut self, ids: Option<crate::shared_key_ids::KeyIds>) {
        self.shared_key_ids.set(ids);
    }

    /// The key ids every node of the deployment shares, where the session holds them
    /// ([`Self::hold_shared_key_ids`]).
    #[cfg(feature = "shared-key-ids")]
    pub fn shared_key_ids(&self) -> Option<&crate::shared_key_ids::KeyIds> {
        self.shared_key_ids.as_ref()
    }

    /// The number the session asks its groups for tokens by ([`crate::group_ask::ask_number`]), which no
    /// key it declares takes.
    #[cfg(feature = "session-multicast")]
    pub fn group_ask_number(&self) -> Option<core::num::NonZero<ExprId>> {
        #[cfg(feature = "shared-key-ids")]
        let reserves = |id| self.shared_key_ids().is_some_and(|ids| ids.reserves(id));
        #[cfg(not(feature = "shared-key-ids"))]
        let reserves = |_| false;
        crate::group_ask::ask_number(reserves)
    }

    /// Hold whether every peer that stands holds the shared key ids as well, so a declaration of a
    /// key of theirs is told to none of them and waits for no match. Read by the declaration of a
    /// key that may wait for one ([`Self::holds_for_match`]), so said before each there, and held in
    /// no byte by a build that holds none back.
    #[cfg(feature = "shared-key-ids")]
    pub fn peers_hold_shared_key_ids(&mut self, held: bool) {
        self.peers_hold_key_ids = OfMatch::new(held);
    }

    /// What [`Self::peers_hold_shared_key_ids`] last held, never so in a build with no shared ids.
    #[inline(always)]
    fn held_by_peers(&self) -> bool {
        #[cfg(feature = "shared-key-ids")]
        let held = self.peers_hold_key_ids.get();
        #[cfg(not(feature = "shared-key-ids"))]
        let held = false;
        held
    }

    /// Declare `key`: with `apart` a declaration of its own whatever the session holds, otherwise
    /// the declaration of it the session made already, held once more, when there is one. Refused
    /// with [`RegisterError::IdsExhausted`] when no id is left that is neither declared nor one the
    /// dictionary the session holds names another key by.
    // Out of line: the engine's key expression declaration measured smaller with it apart.
    #[inline(never)]
    pub fn declare_keyexpr_where(
        &mut self,
        key: &str,
        apart: bool,
    ) -> Result<KeyexprDeclared, RegisterError> {
        self.declare_keyexpr_on(key, RowLinks::ANY, apart, None)
    }

    /// [`Self::declare_keyexpr_where`] told to the links of `links` alone: the declaration the
    /// session made already of `key` on the same links is held once more, and a declaration of the
    /// key on other links, or on none, is not taken for it. So a declaration on a set is never
    /// taken for one on every link, which would name the key by an id the links outside the set
    /// were never told.
    ///
    /// Where the caller hands `evicted`, a full table makes room of a declaration the session keeps
    /// for the peers until its close, written there, whose retraction the caller tells before
    /// anything else of the declaration, refused or not; without it a full table refuses the key.
    // Out of line: the program's declaration of a key and every entity's own are this body.
    #[inline(never)]
    pub fn declare_keyexpr_on(
        &mut self,
        key: &str,
        links: RowLinks,
        apart: bool,
        evicted: Option<&mut Option<KeyexprGone>>,
    ) -> Result<KeyexprDeclared, RegisterError> {
        // Find, then insert: the key the text is kept as already is looked up, taking no room, and
        // the declaration found by it; a key is made only once the table has room for its row, so
        // a refusal is counted where the caller is refused for it alone.
        let mut lookup = KeyMaker::lookup(&self.keys, key);
        let holds_local = self.holds_local();
        let held_by_peers = self.held_by_peers();
        // The row's count is read once, by the hold taken of it: a row stands with a holder, since
        // a holder at its address never lets go of the last hold (`KeyexprCount::release_shared`)
        // and a retraction takes the row out of every lookup, and a count that holds none even so
        // takes no hold, so the key is declared apart.
        let found = if apart || lookup.held_by_none() {
            None
        } else {
            #[cfg(test)]
            crate::slot_map::finds::one();
            self.keyexpr_rows()
                .find(|(_, row)| lookup.holds(&row.key) && row.links() == links)
        };
        match found {
            // A retired declaration of the key is the peers' still, under its id: held again, it
            // is told nothing.
            Some((handle, row)) if RETIRES && row.stage() == KeyexprStage::Retired => {
                // Which links hold it is each face's to say where some may not.
                row.stage
                    .set(self.stage_held(row.held_by_all(held_by_peers)));
                row.count().first_hold(handle);
                return Ok(KeyexprDeclared {
                    handle,
                    id: row.id(),
                    new: false,
                    told: true,
                    #[cfg(feature = "shared-key-ids")]
                    in_dictionary: row.in_dictionary,
                    at: row.held_at(),
                });
            }
            Some((handle, row)) => match row.count().hold(handle) {
                Ok(()) => {
                    return Ok(KeyexprDeclared {
                        handle,
                        id: row.id(),
                        new: false,
                        told: !holds_local || row.told(),
                        #[cfg(feature = "shared-key-ids")]
                        in_dictionary: row.in_dictionary,
                        at: row.held_at(),
                    })
                }
                Err(RowHoldRefused::Full) => {
                    cold_path();
                    return Err(RegisterError::TableFull);
                }
                Err(RowHoldRefused::Released) => cold_path(),
            },
            None => {}
        }
        let room = self.table_room(ToldTable::Keyexprs, self.keyexprs.is_full());
        if let Err(why) = room {
            cold_path();
            match evicted.filter(|_| RETIRES && why == RegisterError::TableFull) {
                Some(evicted) => *evicted = self.evict_retired_keyexpr(),
                None => return Err(why),
            }
            // The row taken out, where one was, let go of its key: the text is looked up again.
            lookup = KeyMaker::lookup(&self.keys, key);
            self.table_room(ToldTable::Keyexprs, self.keyexprs.is_full())?;
        }
        // A key longer than its row can state is refused as one longer than a row keeps.
        let Some(key_len) = <P::KeyLen as KeyLength>::of(key.len()) else {
            cold_path();
            return Err(RegisterError::KeyexprTooLong);
        };
        let table = self.address();
        let kept = or_refuse!(KeyMaker::key_found(&self.keys, lookup), why => unkept(why));
        let Some(MintedId {
            id,
            #[cfg(feature = "shared-key-ids")]
            in_dictionary,
        }) = self.mint_expr(key, OwnIds)
        else {
            cold_path();
            return Err(RegisterError::IdsExhausted);
        };
        // A key no peer is to be told waits for none: it is made as one declared at once is.
        #[cfg(feature = "shared-key-ids")]
        let waits = self.holds_for_match() && !(in_dictionary && held_by_peers);
        #[cfg(not(feature = "shared-key-ids"))]
        let waits = self.holds_for_match();
        let stage = if self.holds_for_match() && !waits {
            KeyexprStage::OnWire
        } else {
            self.keyexpr_rules.made()
        };
        // The first hold is taken on the row where it is put, with no second look at the table.
        let lend = self.keyexprs_lend();
        let Some(vacant) = self.keyexprs.vacant_in(lend) else {
            cold_path();
            return Err(RegisterError::TableFull);
        };
        let head = vacant.head();
        // SAFETY: the head of the slot just taken, whose row is put next.
        unsafe { KeyexprHead::put(head, id, key_len, links, table) };
        let (handle, row) = vacant.insert(KeyDeclarationRow {
            key: kept,
            stage: core::cell::Cell::new(stage),
            #[cfg(feature = "shared-key-ids")]
            in_dictionary,
            faces: RowTold::default(),
        });
        // A peer's declaration is read against the held-back keys too
        // ([`Self::held_back_reached`]).
        if waits {
            cold_path();
            self.filter_moves.moved();
        }
        let (_, row) = KeyexprRow::of((handle, row, head));
        row.count().first_hold(handle);
        Ok(KeyexprDeclared {
            handle,
            id,
            new: true,
            told: !holds_local || row.told(),
            #[cfg(feature = "shared-key-ids")]
            in_dictionary,
            at: row.held_at(),
        })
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
        let retires = goes == KeyGoes::AsRuled && self.retires_keyexprs();
        let lend = self.keyexprs_lend();
        match self.keyexprs.lend(lend).into_entry(handle) {
            Some(entry) => give_back_hold(handle, entry, retires, &mut self.told),
            None => {
                self.give_back_retracted(handle);
                None
            }
        }
    }

    /// Give back a hold of the declaration `handle` names that a retraction took whatever held it
    /// ([`Self::retract_keyexpr`]), with nothing told, as its retraction went already: the last
    /// frees its slot and drops its row. Nothing for a handle of no retracted declaration.
    // Out of line: a holder's release and an entity's going give a retracted hold back by this one
    // body.
    #[inline(never)]
    fn give_back_retracted(&mut self, handle: KeyexprHandle) {
        let mut keyexprs = self.keyexprs_mut();
        let Some(head) = keyexprs.read().retired_head(handle) else {
            return;
        };
        // SAFETY: the head of a row of the table borrowed here, retired and held in its slot by
        // its pin; only its count, an atomic word, is reached.
        let last = unsafe { head.as_ref() }.count().release();
        if last {
            let _ = keyexprs.release(handle);
        }
    }

    /// Whether the last hold of a told declaration leaves it standing, `Retired`
    /// ([`KeyGoes::AsRuled`]).
    fn retires_keyexprs(&self) -> bool {
        RETIRES && self.keyexpr_rules.retires()
    }

    /// Rule the session's declarations by its policies, `policy`, at its open, before anything is
    /// declared: their life on the wire ([`KeyexprStage`]), what each declaration of the
    /// session's own is asked and refused ([`SessionTables::declare`]), and which reply of a key
    /// its gets keep of a tie (`Self::admit_reply`). The tables read each policy as `policy`
    /// holds it, a copy of no other form.
    pub fn rule(&mut self, policy: &SessionPolicy) {
        self.keyexpr_rules = KeyexprRules::of(policy, self.keyexpr_rules.close_begun);
        self.declare_rules = own_key::DeclareRules::of(policy);
        self.consolidation_tie = Bound::inside(policy.consolidation_tie());
    }

    /// Read what the session's links state of its write filters, `stated` the rule of each that
    /// states one, once its policies are ruled ([`Self::rule`]) and before anything is declared.
    #[cfg(feature = "link-write-filter")]
    pub fn read_link_filters(
        &mut self,
        stated: impl Iterator<Item = crate::link_settings::LinkWriteFilter>,
    ) {
        self.declare_rules.read_link_filters(stated);
    }

    /// Whether a link of the session states a rule of its own for the write filters
    /// ([`Self::read_link_filters`]): a write of a session with one is judged for each face.
    #[cfg(feature = "link-write-filter")]
    #[inline(always)]
    pub fn links_state_filters(&self) -> bool {
        self.declare_rules.links_state_filters()
    }

    /// State whether the session's undeclarations from here on are its close's, `begun`, or,
    /// with `false`, that a close stopped and left the session open. While begun, a told
    /// declaration whose last holder goes stays `Retired` and nothing is answered to retract, as
    /// under `declared-key-retire` `at-close`: upstream's close takes the session's way to its
    /// peers before it lets go of any declaration, so no key's retraction goes
    /// (`zenoh/src/api/session.rs` @ `let primitives = zwrite!(self.0.state).primitives.take();`).
    /// A declaration kept so stays one under its id after a close that stopped.
    #[cfg(feature = "close-undeclarations")]
    pub fn begin_close_undeclarations(&mut self, begun: bool) {
        self.keyexpr_rules.close_begun = begun;
    }

    /// Move the declaration in row `handle` to `OnWire`, as the first entity named on
    /// it does: that row, for the caller to tell the peers before the entity; `None` for one told
    /// to every link already, and for a row that stands no more. Read off the row whatever the session's
    /// `declared-key-announce` says: a session that tells each as it is declared holds one back
    /// too ([`Self::untell_keyexprs`]).
    // Out of line: the declaration moves two keys to the wire, and inlined each move laid out the
    // table's lookup of its row again.
    #[inline(never)]
    pub fn tell_keyexpr(&mut self, handle: KeyexprHandle) -> Option<KeyexprHandle> {
        if !self.holds_local() {
            return None;
        }
        let row = self.keyexpr(handle)?;
        if row.told() && !row.by_match() {
            return None;
        }
        row.stage.set(KeyexprStage::OnWire);
        Some(handle)
    }

    /// [`Self::tell_keyexpr`] of a declaration no entity's declaration names, told because a peer
    /// declared what it names: to the links of such peers alone where the session tells it so
    /// ([`Self::tells_by_match`]). `None` for one told already, to whichever links.
    pub fn tell_matched_keyexpr(&mut self, handle: KeyexprHandle) -> Option<KeyexprHandle> {
        if !self.tells_by_match() {
            return self.tell_keyexpr(handle);
        }
        let row = self.keyexpr(handle)?;
        if row.told() {
            return None;
        }
        row.stage.set(KeyexprStage::Matched);
        Some(handle)
    }

    /// Move the keys of `made`, a write filter's declaration, that wait for a peer
    /// ([`own_key::Made::waits`]) to the wire where one declared what `meets` the filter's key
    /// ([`Self::peers_meet`]): `made` then names those to tell, or none.
    pub fn tell_waiting(&mut self, made: &mut own_key::Made, meets: bool) {
        for key in &mut made.told {
            *key = key
                .filter(|_| meets)
                .and_then(|key| self.tell_matched_keyexpr(key));
        }
    }

    /// [`Self::tell_keyexpr`] of a declaration the program holds with no entity named on it: `None`
    /// too where the session tells one with its first entity alone.
    pub fn tell_held_keyexpr(&mut self, handle: KeyexprHandle) -> Option<KeyexprHandle> {
        match self.keyexpr_rules.made() {
            KeyexprStage::Local => None,
            _ => self.tell_keyexpr(handle),
        }
    }

    /// Whether a declaration no entity's declaration names is held back until a peer declares what
    /// it names (`declared-key-announce` `at-first-match`).
    #[inline(always)]
    pub fn holds_for_match(&self) -> bool {
        self.keyexpr_rules.waits_for_match()
    }

    /// Whether a declaration told for a peer's match is told to the links of the peers that
    /// declared what it names alone, and to each other link as its peer does: where the session's
    /// writes go to the links whose peer declared their key alone (`write-filter-scope` `link`),
    /// and the tables keep what each face was told, which says then where its id names a key.
    #[inline(always)]
    pub fn tells_by_match(&self) -> bool {
        Self::TOLD_KEPT && self.holds_for_match() && self.declare_rules.filters_by_link()
    }

    /// The stage of a declaration the peers keep, held again: told by match where the session tells
    /// it so, but for one every peer holds by the dictionary (`held`), which no link lacks.
    fn stage_held(&self, held: bool) -> KeyexprStage {
        if self.tells_by_match() && !held {
            KeyexprStage::Matched
        } else {
            KeyexprStage::OnWire
        }
    }

    /// Whether the key expression `handle` names is told by match ([`Self::tells_by_match`]) and
    /// was told so: one a face is told only where its peer declared what it names. A declaration
    /// held by no one that the peers keep is told as it was.
    pub fn told_by_match(&self, handle: KeyexprHandle) -> bool {
        self.tells_by_match()
            && self
                .keyexpr(handle)
                .is_some_and(|row| row.stage().told_by_match())
    }

    /// The first declaration at or after place `from` that waits for a peer to declare what it
    /// names ([`Self::holds_for_match`]) and whose key `reached` answers for, `from` moved past it:
    /// one held back, and one told by match, which some links may not hold
    /// ([`Self::told_by_match`]). Its caller moves it ([`Self::tell_matched_keyexpr`]) and tells it.
    pub fn held_back_for(
        &self,
        from: &mut usize,
        mut reached: impl FnMut(KeyexprHandle, &str) -> bool,
    ) -> Option<KeyexprHandle> {
        if !self.holds_for_match() {
            return None;
        }
        let by_match = self.tells_by_match();
        loop {
            let found = self
                .keyexprs
                .next_headed_from_in(self.keyexprs_lend(), from)?;
            let (handle, row) = KeyexprRow::of(found);
            if (!row.told() || by_match && row.stage().told_by_match())
                && reached(handle, row.key())
            {
                return Some(handle);
            }
        }
    }

    /// Whether a peer's declaration of `kind` on `key` reaches a held-back declaration
    /// ([`reaches_from`](crate::declare::remote::reaches_from)): a subscriber or a queryable, the
    /// two a put and a get are sent for.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn held_back_reached(
        &self,
        kind: crate::declare::remote::DeclKind,
        key: &str,
    ) -> bool {
        use crate::declare::remote::{reaches_from, DeclKind};
        matches!(kind, DeclKind::Subscriber | DeclKind::Queryable)
            && self
                .held_back_for(&mut 0, |_, held| reaches_from(key, held))
                .is_some()
    }

    /// Whether a declaration of these tables may stand [`KeyexprStage::Local`] as another entity
    /// names it: where each waits for its first entity, and where what each face was told is kept,
    /// so that one is held back for a later telling ([`Self::untell_keyexprs`]). Known as the build is
    /// made where neither can be, whose declarations then read no row for it.
    #[inline(always)]
    pub(super) fn holds_local(&self) -> bool {
        Self::TOLD_KEPT || self.keyexpr_rules.made() == KeyexprStage::Local
    }

    /// Whether the peers are told a key declared again again (`redeclared-key-announce`).
    pub fn tells_again(&self) -> bool {
        self.keyexpr_rules.again()
    }

    /// Hold the declarations in the rows `handles` back again, `Local`, or `Matched` where a link
    /// was told one by match, as they were before a
    /// declaration moved them to the wire ([`own_key::Made::told`]) that no peer was told of: one
    /// taken back ([`Going::Untold`]), and one the peers are told later, before which the next
    /// entity named on a row moves it, and tells it ahead of itself ([`Self::tell_keyexpr`]).
    pub fn untell_keyexprs(&mut self, handles: &[Option<KeyexprHandle>]) {
        for handle in handles.iter().flatten() {
            if let Some(row) = self.keyexpr(*handle) {
                if row.stage() == KeyexprStage::OnWire || row.by_match() {
                    let told = self.tells_by_match() && !row.row().faces.none();
                    row.stage.set(if told {
                        KeyexprStage::Matched
                    } else {
                        KeyexprStage::Local
                    });
                }
            }
        }
        if self.keyexpr_rules.waits_for_match() {
            self.filter_moves.moved();
        }
    }

    /// Take a `Retired` declaration out of a full table, to make room for another: what its
    /// retraction is told by, now that the peers are to forget it; `None` when none is retired,
    /// and in a build that retires none (`RETIRES`).
    pub fn evict_retired_keyexpr(&mut self) -> Option<KeyexprGone> {
        if !RETIRES {
            return None;
        }
        let handle = self
            .keyexpr_rows()
            .find(|(_, row)| row.stage() == KeyexprStage::Retired)
            .map(|(handle, _)| handle)?;
        let lend = self.keyexprs_lend();
        let mut entry = self.keyexprs.lend(lend).into_entry(handle)?;
        let row = entry.declared()?;
        let gone = KeyexprGone {
            handle,
            id: row.id(),
            on: row.told_on(),
            told: true,
        };
        told::owe_if_told(
            &mut self.told,
            ToldTable::Keyexprs,
            handle,
            &mut entry,
            |row| &row.faces,
        );
        let _ = entry.discard();
        Some(gone)
    }

    /// The row of the declaration whose slot lies at `at`, reached with no lock of the session: its
    /// key and its head are written as it is put and never again while it stands, and a counted
    /// hold keeps it standing where it is.
    ///
    /// Tables that keep their rows in themselves ([`Keyexprs`]'
    /// [`ROWS_STAY_APART`](crate::slot_map::SlotMap::ROWS_STAY_APART) false), where a borrow of the
    /// tables to change reaches every row, are refused by the compiler where this is named:
    ///
    /// ```compile_fail,E0080
    /// # use wz_session_core::session_tables::{Absent, RowCallbacks, SessionTables, Unpublished};
    /// # enum NoCalls {}
    /// # impl RowCallbacks for NoCalls {
    /// #     type Subscriber = ();
    /// #     type Queryable = ();
    /// #     type LivelinessSubscriber = ();
    /// #     type Matching = ();
    /// #     type Reply = ();
    /// #     type Latch = wz_session_core::row_callback::NoCalls;
    /// #     type QueryablePresence = Absent;
    /// #     type LivelinessPresence = Absent;
    /// #     type FilterPresence = Absent;
    /// #     type GetPresence = Absent;
    /// #     type Told = wz_session_core::session_tables::told::Untold;
    /// #     type GetLegs = wz_session_core::get_legs::OwedLegs<0, 0>;
    /// #     type Published<Row> = Unpublished;
    /// # }
    /// use wz_session_core::bounded::Static;
    /// let at = core::ptr::NonNull::dangling();
    /// // SAFETY: none is needed: the build is refused before anything runs.
    /// let _ = unsafe { SessionTables::<NoCalls, Static>::row_held(at) };
    /// ```
    ///
    /// where tables whose rows lie apart from them are not:
    ///
    /// ```no_run
    /// # use wz_session_core::session_tables::{Absent, RowCallbacks, SessionTables, Unpublished};
    /// # enum NoCalls {}
    /// # impl RowCallbacks for NoCalls {
    /// #     type Subscriber = ();
    /// #     type Queryable = ();
    /// #     type LivelinessSubscriber = ();
    /// #     type Matching = ();
    /// #     type Reply = ();
    /// #     type Latch = wz_session_core::row_callback::NoCalls;
    /// #     type QueryablePresence = Absent;
    /// #     type LivelinessPresence = Absent;
    /// #     type FilterPresence = Absent;
    /// #     type GetPresence = Absent;
    /// #     type Told = wz_session_core::session_tables::told::Untold;
    /// #     type GetLegs = wz_session_core::get_legs::OwedLegs<0, 0>;
    /// #     type Published<Row> = Unpublished;
    /// # }
    /// use wz_session_core::bounded::Region;
    /// let at = core::ptr::NonNull::dangling();
    /// // SAFETY: none is needed: the example is built and not run.
    /// let _ = unsafe { SessionTables::<NoCalls, Region>::row_held(at) };
    /// ```
    ///
    /// # Safety
    /// `at` is where a slot of tables of this policy `P` lies ([`KeyexprRow::held_at`]), and a
    /// hold counted there is not given back, nor the tables let go of, for `'c`; the row's stage,
    /// which the session's lock orders, is not read of it.
    pub unsafe fn row_held<'c>(
        at: core::ptr::NonNull<KeyexprFacts>,
    ) -> KeyexprHeld<'c, P::Key, P::KeyLen> {
        const {
            assert!(
                Keyexprs::<P>::ROWS_STAY_APART,
                "a declaration's row read at its address with no lock of the session lies out of every &mut of the tables: apart from them"
            );
        }
        KeyexprHeld {
            head: at.cast(),
            kind: core::marker::PhantomData,
        }
    }

    /// Take one more hold of the declaration `handle` names, for a holder of it that is copied,
    /// with nothing on the wire: `false`, changing nothing, when it names no row now or the row
    /// holds as many as its count holds.
    pub fn retain_keyexpr(&self, handle: KeyexprHandle) -> bool {
        self.keyexpr(handle)
            .is_some_and(|row| row.count().hold(handle).is_ok())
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
    /// ([`Self::wire_of`]). The row leaves every lookup now, and a declaration of its key takes a
    /// slot of its own; the holds counted of it stay counted, the row kept in its slot for them,
    /// which the last frees ([`Self::let_go_of_keyexpr`]), so a holder reads its own declaration's
    /// key and length where the row lies, with no lock of the session, while no later declaration
    /// is put there. One no hold counts leaves its slot now.
    pub fn retract_keyexpr(&mut self, handle: KeyexprHandle) -> Option<ExprId> {
        let lend = self.keyexprs_lend();
        let mut entry = self.keyexprs.lend(lend).into_entry(handle)?;
        let id = entry.declared().map(|row| row.told().then_some(row.id()))?;
        // The pin keeps the row in its slot once it is retired, until its last hold is given back.
        // Nothing pins a declaration's row before it goes, so its pins are never at their end here.
        if !entry.pin() {
            return None;
        }
        // Marked first: a holder at the slot's address takes no more hold of it and reads no id of
        // it, whatever it reads before the row leaves the lookups.
        let held = entry.declared().is_some_and(|row| row.count().retract());
        // One a face was told is held by one pin more, for its retraction.
        told::owe_if_told(
            &mut self.told,
            ToldTable::Keyexprs,
            handle,
            &mut entry,
            |row| &row.faces,
        );
        let _ = entry.discard();
        if !held {
            let _ = self.keyexprs_mut().release(handle);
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
            row.count().close(handle);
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

    /// The declaration the wire names by `id`: a search of the declarations, which a holder that
    /// keeps the row it found ([`Self::keyexpr_at`]) does not make.
    pub fn keyexpr_by_id(&self, id: ExprId) -> Option<KeyexprHandle> {
        keyexpr_row_by_id(self.keyexprs(), id).map(|(handle, _)| handle)
    }

    /// Hand `say` the key the peer over the link `face` was told under `number`, then those it was
    /// told under the numbers next after it: what one lost frame took with it. Up to the first
    /// `say` refuses. Whether `number` stands for a key that peer was told; nothing is handed
    /// where it does not.
    #[cfg(feature = "session-unicast")]
    #[cold]
    pub fn say_keys_from(
        &self,
        number: ExprId,
        face: told::ToldFace,
        say: &mut dyn FnMut(ExprId, &str) -> bool,
    ) -> bool {
        /// How many numbers past the one asked for are said with it: a frame of declarations holds
        /// about as many.
        const BESIDE: ExprId = 31;
        let told =
            |row: &KeyexprRow<'_, P::Key, P::KeyLen>| row.told() && face.hears(row.told_on());
        // The one asked for before the rest, which are not said where it stands for none.
        let mut stands = false;
        for asked in [true, false] {
            for (_, row) in self.keyexpr_rows() {
                let past = row.id().checked_sub(number).filter(|past| *past <= BESIDE);
                if past.is_some_and(|past| (past == 0) == asked) && told(&row) {
                    stands = true;
                    if !say(row.id(), row.key()) {
                        return true;
                    }
                }
            }
            if !stands {
                break;
            }
        }
        stands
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

    /// The id of a declaration of `key`: the one `usable` names for it while no declaration stands
    /// under that, and the next otherwise: from 1, past any still declared, any `usable` refuses and
    /// any of the build's table, which every node holds declared already; `None` when every id is one
    /// of those. The rows are searched for the next id only once ids are minted again: two keys share
    /// none before then.
    fn mint_expr(&mut self, key: &str, usable: impl KeyIdRule<F, P>) -> Option<MintedId> {
        let own = usable.own_id(self, key);
        if let Some(id) = own.filter(|id| keyexpr_row_by_id(self.keyexprs(), *id).is_none()) {
            return Some(MintedId {
                id,
                #[cfg(feature = "shared-key-ids")]
                in_dictionary: true,
            });
        }
        // Every id once, those `usable` passes at once among them.
        let mut left = usize::from(ExprId::MAX).saturating_add(1);
        while left != 0 {
            let from = self.next_expr.max(1);
            let found = usable.next_from(self, from);
            // A rule that refuses every id up to the last refuses the last.
            let id = found.unwrap_or(ExprId::MAX);
            let passed = usize::from(id.saturating_sub(from)).saturating_add(1);
            left = left.saturating_sub(passed);
            self.next_expr = id.wrapping_add(1);
            // The last id is none the count went past yet: no row holds it but where one below was
            // minted again.
            let reused = self.exprs_reused;
            self.exprs_reused = reused || self.next_expr == 0;
            #[cfg(feature = "static-key-ids")]
            if crate::static_key_ids::BUILT.slot_of_id(id).is_some() {
                continue;
            }
            let free = !reused || {
                cold_path();
                keyexpr_row_by_id(self.keyexprs(), id).is_none()
            };
            if found.is_some() && free {
                return Some(MintedId {
                    id,
                    #[cfg(feature = "shared-key-ids")]
                    in_dictionary: false,
                });
            }
            cold_path();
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

    /// The last entity id handed out, 0 before the first: each entity declared since holds a later
    /// one.
    pub fn last_entity_id(&self) -> EntityId {
        self.next_entity.given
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
        self.exprs_reused |= next < self.next_expr;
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
        wire_form_under(
            row.own.and_then(|own| self.keyexprs().declared(own)),
            text(&row.key),
        )
    }

    /// What the retraction of the entity whose key is `key` names beside its id, read against
    /// that key ([`RetractionKey::names`]): `None` for the id alone, and for a key retracted as
    /// it is announced, the declaration its row holds while that stands, the whole key otherwise.
    pub fn retraction_of(&self, key: &EntityKey<P::Key>) -> Option<RetractionKey> {
        retraction_names::<P>(self.keyexprs(), key).1
    }

    /// The key `key` names as the session sends it, told as `telling` says: its whole text, named
    /// on the wire by the declaration its row names it by so ([`EntityKey::told_by`]) while that
    /// declaration stands and the peers were told it ([`KeyDeclarationRow::told`]), and whole otherwise
    /// ([`Self::wire_of`]). `None` for an empty key, which no row keeps.
    pub fn named<'k>(&self, key: &'k EntityKey<P::Key>, telling: Telling) -> Option<NamedKey<'k>> {
        let whole = text(&key.key);
        let declared = key
            .told_by(telling)
            .and_then(|prefix| self.keyexpr(prefix))
            .filter(|row| row.told() && !row.by_match())
            .and_then(|row| Some(Prefix::of(MappedId::new(row.id())?, text(&row.row().key))));
        NamedKey::under_or_whole(whole, declared)
    }

    /// `key`, which the program names by the declaration the wire calls `id` (`0` for none), as
    /// the session sends it: named by that declaration while it stands, begins the key and the
    /// peers were told it ([`KeyDeclarationRow::told`]), and whole otherwise: the one reading of a
    /// put's, a delete's and a get's key, so a key no entity named yet goes whole. `None` for an
    /// empty key.
    pub fn named_by<'k>(&self, key: &'k str, id: ExprId) -> Option<NamedKey<'k>> {
        self.named_at(key, KeyexprRef::by_id(id))
    }

    /// Whether the declaration `declared` names may name a key on the wire: it stands and the
    /// peers were told it ([`KeyDeclarationRow::told`]); one told by match names it to the faces that
    /// were told it alone ([`Self::matched_at`]). What a put, a delete and a get ask of the
    /// declaration the program named their key by, whose key goes whole where it may not.
    pub fn names_on_wire(&self, declared: KeyexprRef) -> bool {
        self.keyexpr_row_at(declared)
            .is_some_and(|(_, row)| row.told())
    }

    /// The declaration `declared` names, where it is told by match
    /// ([`KeyDeclarationRow::by_match`]), so a face is asked whether it was told it before its id
    /// names a key there; `None` for any other.
    pub fn matched_at(&self, declared: KeyexprRef) -> Option<KeyexprHandle> {
        if !self.tells_by_match() {
            return None;
        }
        self.keyexpr_row_at(declared)
            .filter(|(_, row)| row.by_match())
            .map(|(handle, _)| handle)
    }

    /// Whether the Interest of the write filter `row` names its key to the face at `at` as its row
    /// states it: not where that is by a declaration told by match which the face was not told, whose
    /// peer is asked with the key whole, which a link that names keys by the dictionary sends by the
    /// dictionary's id all the same. The key's row is found once for all of it.
    pub fn names_filter_on(&self, row: DeclaredRow, at: usize) -> bool {
        if !self.tells_by_match() {
            return true;
        }
        row.handle::<kind::WriteFilter>()
            .and_then(|handle| self.kept_write_filter(handle))
            .and_then(|filter| self.keyexpr(filter.own?))
            .is_none_or(|own| !own.stage().told_by_match() || own.row().faces.has(at))
    }

    /// [`Self::named_by`] for a holder that names the declaration with its row: read there while
    /// that row still holds the id ([`Self::keyexpr_at`]).
    pub fn named_at<'k>(&self, key: &'k str, declared: KeyexprRef) -> Option<NamedKey<'k>> {
        let prefix = MappedId::new(declared.id).and_then(|mapped| {
            let (_, row) = self
                .keyexpr_row_at(declared)
                .filter(|(_, row)| row.told())?;
            Some(Prefix::of(mapped, text(&row.row().key)))
        });
        NamedKey::under_or_whole(key, prefix)
    }

    // ---- entities --------------------------------------------------------------------------

    /// Write the row of `what` on `key`, named as `form` asks, in the table of its kind: the one
    /// admission and the one write of every row of an entity and of a write filter. Its bound and
    /// its table's rows are read first, the rows counted only where the table's slots taken reach
    /// the bound; then its slot is taken, then its key, its id where it spends one, and its hold
    /// ([`admit_key`]), past which nothing refuses it. Refused, nothing is kept, held or numbered,
    /// and a listener's callback is left where `what` says. A subscriber's row moves the epoch a
    /// sample's match cache is read under; no other kind's is reached by a sample.
    ///
    /// A write filter's id is its Interest's when it asks one ([`FilterNumber`]), one Interest for
    /// each filter, as zenoh-pico adds one for each write filter whatever is open on the same key
    /// already; one that asks none takes an id only where it is numbered all the same.
    // Out of line, and its steps in its one frame: the slot taken and the key kept are written
    // where the row lies, and are handed across no call.
    #[inline(never)]
    fn write_row(
        &mut self,
        key: &str,
        mut form: KeyForm,
        what: RowWrite<'_, F>,
    ) -> Result<Declared<()>, RegisterError> {
        let (quota, bound, spends) = match &what {
            RowWrite::Listener(kind, stated, _, callback, _) => {
                let kind = *kind;
                debug_assert_eq!(kind, callback.kind(), "a row's kind is its callback's");
                // A listener is named on no wire, so it spends none of the bounded ids.
                let spends = kind != ListenerKind::Matching;
                let quota = Quota::of_entity(kind, stated.history);
                (quota, self.entity_bound(kind), spends)
            }
            RowWrite::Filter(ask, _) => {
                // A filter's retraction is its Interest's Final, which names no key, and its row
                // holds the one declaration its key is named by: the caller's own hold of it where
                // the caller hands it.
                form.own = form
                    .own
                    .filter(|own| own.handed.is_some() && Some(own.handle) == form.prefix);
                (
                    Quota::of_filter(ask.plane, ask.owner),
                    self.plane_bounds.of_filter(ask.plane, ask.owner),
                    !matches!(ask.number, FilterNumber::Quiet),
                )
            }
        };
        // The schema is kept where the keys are before the admission, which then cannot take back
        // what it took; a refused admission lets it go with the row that would have kept it.
        let (vacant, admitted, schema) = match self.admit(quota, bound, spends, key, form, &what) {
            Ok(admitted) => admitted,
            Err(why) => {
                cold_path();
                what.leave();
                return Err(why);
            }
        };
        let AdmittedKey { id, lent, .. } = admitted;
        match what {
            RowWrite::Listener(kind, stated, links, mut callback, _) => {
                // SAFETY: an entity's slot is one of the one table of entities.
                let vacant = unsafe { vacant.retyped::<kind::Subscriber, Subscriber<F, P>>() };
                callback.numbered(id);
                let (handle, row) = vacant.insert(SubscriberRow {
                    id,
                    key: EntityKey {
                        key: admitted.key,
                        prefix: admitted.prefix,
                        named: admitted.named,
                        retraction: form.retraction,
                        facts: KeyFacts::of(key),
                        went: WentNamed::stands(),
                    },
                    stated,
                    loan: KeyLoan::zero(),
                    links,
                    callback: Latched::new(callback),
                    told: RowTold::default(),
                });
                // SAFETY: the row was written here, so no loan of it was handed out; its key stays
                // where the row keeps it, and the row holds the declaration, for as long as the row
                // stands.
                unsafe { row.loan.lend(row.key.as_str(), lent) };
                let loan = row.loan.words();
                let row = core::ptr::NonNull::from(row);
                #[cfg(wz_token_lists)]
                if lists_key::<F>(kind) {
                    let lend = self.subscribers_lend();
                    if let Some(cells) = self.subscribers.cells_at(lend) {
                        // SAFETY: the row was written here, and nothing has changed the table since.
                        let key = unsafe { row.as_ref() }.key.key.held();
                        if let Some(key) = key {
                            // SAFETY: the row lies at its handle's place of the cells, which stand as
                            // long as the tables do, and a listed one leaves its list as it goes.
                            unsafe { key.join_own(handle.place(), cells) };
                        }
                    }
                }
                move_plans::<P>(&mut self.plan_epoch);
                if kind == ListenerKind::Samples {
                    self.subscriber_epoch = self.subscriber_epoch.wrapping_add(1);
                    if <F::Published<Subscriber<F, P>> as RowsPublished<_>>::TOLD {
                        self.published.written(handle.place(), row);
                    }
                }
                // Each count is written in its own field: a borrow of all of the tables to change
                // them would end the loan where the row lies in them, as a fixed table's does.
                self.declared_epoch = self.declared_after(kind.judges_writes());
                self.kinds.count::<F>(kind, 1);
                Ok(Declared { handle, id, loan }.retag())
            }
            RowWrite::Filter(ask, links) => {
                #[cfg(not(any(
                    feature = "carries-local-subscriber",
                    feature = "carries-local-queryable"
                )))]
                let _ = ask.count_peers;
                // SAFETY: a filter's slot is one of the write filters' table.
                let vacant =
                    unsafe { vacant.retyped::<kind::WriteFilter, WriteFilterRow<P::Key>>() };
                #[cfg(feature = "alloc")]
                let plain = ask
                    .plain
                    .then(|| PlainWay::of(FilterFacts::encoding_in(ask.word).is_some()))
                    .flatten();
                let (handle, row) = vacant.insert(WriteFilterRow {
                    plane: ask.plane,
                    named: match ask.number {
                        FilterNumber::Asks { aggregate } => FilterName::Asks { id, aggregate },
                        FilterNumber::Names => FilterName::Names(id),
                        FilterNumber::Spends => FilterName::Spent(id),
                        FilterNumber::Quiet => FilterName::Quiet,
                    },
                    key: admitted.key,
                    meets_itself: Cell::new(false),
                    own: admitted.prefix,
                    count_local: Cell::new(CountsOwn::new(ask.plane, ask.count_local)),
                    #[cfg(any(
                        feature = "carries-local-subscriber",
                        feature = "carries-local-queryable"
                    ))]
                    count_peers: Cell::new(ask.count_peers),
                    owner: ask.owner,
                    listeners: 0,
                    words: FilterWords {
                        loan: KeyLoan::zero(),
                        facts: FilterFacts::of(ask.entity, ask.word, ask.timeout_ms),
                    },
                    schema,
                    #[cfg(feature = "filter-room")]
                    room: core::cell::UnsafeCell::new(None),
                    #[cfg(feature = "filter-listeners")]
                    reserved_listeners: Cell::new(0),
                    matching: Cell::new(false),
                    verdict: Cell::new(PeersAnswer::Unread),
                    verdict_at: Cell::new(0),
                    links: Cell::new(links),
                    #[cfg(feature = "publish-statements")]
                    node: ask.node,
                    #[cfg(feature = "alloc")]
                    lifted: Cell::new(false),
                    #[cfg(feature = "alloc")]
                    plain: Cell::new(plain),
                    #[cfg(all(feature = "alloc", feature = "codec-push"))]
                    planned: Cell::new(None),
                    told: RowTold::default(),
                    answered: Cell::new(FaceMarks::NONE),
                });
                let loan = row.words.loan();
                // SAFETY: the words are a `KeyLoan`'s, transparent over them. The row was written
                // here, so no loan of it was handed out; its key stays where the row keeps it, and
                // the row holds the declaration, for as long as the row stands.
                unsafe { loan.cast::<KeyLoan>().as_ref().lend(row.key.as_str(), lent) };
                self.filter_moves.moved();
                Ok(Declared { handle, id, loan }.retag())
            }
        }
    }

    /// The slot and the key of a row counted under `quota`, of which the open left `bound`: the
    /// admission of [`Self::write_row`], its first refusal answered with nothing taken. The slot is
    /// one of the write filters' table for a filter's quota and one of the table of entities for
    /// every other.
    #[inline(always)]
    fn admit(
        &mut self,
        quota: Quota,
        bound: usize,
        spends: bool,
        key: &str,
        form: KeyForm,
        what: &RowWrite<'_, F>,
    ) -> Result<AdmittedRow<'_, P>, RegisterError> {
        let filter = quota.is_filter();
        let schema = match what {
            RowWrite::Filter(ask, ..) => or_refuse!(
                ask.schema
                    .map(|bytes| KeyMaker::bytes(&self.keys, bytes))
                    .transpose(),
                why => unkept(why)
            ),
            RowWrite::Listener(..) => None,
        };
        or_refuse!(self.room(quota, bound), why => why);
        let keyexprs = self.keyexprs_lend();
        let vacant = if filter {
            let lend = self.write_filters_lend();
            <F::FilterPresence as Presence>::get_mut::<WriteFilters<P>>(&mut self.write_filters)
                .and_then(|filters| filters.vacant_in(lend))
                // SAFETY: the caller writes it as a filter's, by the quota it asked under.
                .map(|vacant| unsafe { vacant.retyped() })
        } else {
            let lend = self.subscribers_lend();
            self.subscribers
                .vacant_in(lend)
                // SAFETY: as above, as an entity's.
                .map(|vacant| unsafe { vacant.retyped() })
        };
        let Some(vacant) = vacant else {
            cold_path();
            return Err(RegisterError::TableFull);
        };
        let ids = spends.then_some(&mut self.next_entity);
        let admitted = or_refuse!(
            admit_key::<P>(&self.keys, self.keyexprs.lend_ref(keyexprs), ids, key, form),
            why => why
        );
        Ok((vacant, admitted, schema))
    }

    /// The write filter `ask` states put on `key` ([`Self::write_row`]).
    fn put_filter(
        &mut self,
        key: &str,
        form: KeyForm,
        ask: &FilterAsk<'_>,
        links: RowLinks,
    ) -> Result<Declared<kind::WriteFilter>, RegisterError> {
        self.write_row(key, form, RowWrite::Filter(ask, links))
            .map(Declared::retag)
    }

    /// [`Self::write_row`] of a listener, what it left handed back with the refusal.
    fn put_listener(
        &mut self,
        key: &str,
        form: KeyForm,
        (stated, links): (RowFacts, RowLinks),
        callback: ListenerCallback<F>,
    ) -> Result<Declared<kind::Subscriber>, Refused<TakenRow<F>>> {
        let mut left = None;
        let row = RowWrite::Listener(callback.kind(), stated, links, callback, &mut left);
        self.write_row(key, form, row)
            .map(Declared::retag)
            .map_err(|why| Refused::new(why, left.unwrap_or(TakenRow::Token)))
    }

    /// Declare a subscriber on `key`, hearing what `origin` admits, its callback handed by value
    /// and back with a refusal.
    pub fn declare_subscriber(
        &mut self,
        key: &str,
        origin: Locality,
        form: KeyForm,
        callback: F::Subscriber,
    ) -> Result<Declared<kind::Subscriber>, Refused<TakenRow<F>>> {
        let facts = RowFacts::of_origin(origin);
        self.put_listener(
            key,
            form,
            (facts, RowLinks::ANY),
            Listener::Samples(callback),
        )
    }

    /// Declare the entity `ask` names on `key`, of whichever kind it is: one answer for every
    /// kind, its row named by its table. Every kind of the one table of entities is the same
    /// declaration, its kind data, written by the one body (`Self::write_row`), where
    /// zenoh-pico repeats one flow per kind (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `_z_register_subscriber` and its kin). A refusal hands back what the caller drops
    /// ([`TakenRow`]), the callback it was handed among it. A write filter is numbered by its
    /// Interest's id, or, when it asks nothing, by an id it spends all the same, as zenoh-pico's
    /// `_z_add_interest` takes one before it decides whether to send.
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
            EntityAsk::Listener(ListenerAsk {
                facts, callback, ..
            }) => match callback
                .into_listener(|()| <F::LivelinessPresence as Presence>::uncalled().ok_or(()))
            {
                Ok(callback) => (facts, callback),
                Err(_) => return Err(Refused::new(RegisterError::TableFull, TakenRow::Token)),
            },
            #[cfg(feature = "declaration-aggregation")]
            EntityAsk::Aggregate => (RowFacts::of_origin(Locality::Any), Listener::Aggregate),
            EntityAsk::WriteFilter {
                plane,
                count_local,
                count_peers,
                ask,
                schema,
            } => {
                let number = ask.map_or(FilterNumber::Spends, |aggregate| FilterNumber::Asks {
                    aggregate,
                });
                let filter = FilterAsk {
                    count_peers,
                    schema,
                    ..FilterAsk::counting(plane, count_local, number, FilterOwner::Entity)
                };
                return self
                    .put_filter(key, form, &filter, links)
                    .map(Declared::entity)
                    .map_err(|why| Refused::new(why, TakenRow::WriteFilter));
            }
        };
        let table = DeclaredTable::of_listener(callback.kind());
        self.put_listener(key, form, (facts, links), callback)
            .map(|declared| declared.entity_in(table))
    }

    /// Declare a queryable on `key`, answering what `origin` admits, `complete` or not.
    pub fn declare_queryable(
        &mut self,
        key: &str,
        origin: Locality,
        complete: bool,
        form: KeyForm,
        callback: F::Queryable,
    ) -> Result<Declared<kind::Queryable>, Refused<TakenRow<F>>> {
        // Tables that keep no queryable have no room for one.
        let facts = RowFacts::new(origin, complete, false);
        self.put_listener(
            key,
            form,
            (facts, RowLinks::ANY),
            Listener::Queries(callback),
        )
        .map(Declared::retag)
    }

    /// Declare a liveliness token on `key`. A token calls nothing, so its refusal hands back
    /// nothing to call.
    pub fn declare_token(
        &mut self,
        key: &str,
        form: KeyForm,
    ) -> Result<Declared<kind::Token>, Refused<TakenRow<F>>> {
        // Tables that keep no token have no room for one.
        let Some(uncalled) = <F::LivelinessPresence as Presence>::uncalled() else {
            return Err(Refused::new(RegisterError::TableFull, TakenRow::Token));
        };
        let facts = RowFacts::of_origin(Locality::Any);
        self.put_listener(key, form, (facts, RowLinks::ANY), Listener::Token(uncalled))
            .map(Declared::retag)
    }

    /// Declare a liveliness subscriber on `key`, asking for the tokens alive now with `history`.
    pub fn declare_liveliness_subscriber(
        &mut self,
        key: &str,
        history: bool,
        form: KeyForm,
        callback: F::LivelinessSubscriber,
    ) -> Result<Declared<kind::LivelinessSubscriber>, Refused<TakenRow<F>>> {
        // Tables that keep no liveliness subscriber have no room for one.
        let facts = RowFacts::new(Locality::Any, false, history);
        self.put_listener(
            key,
            form,
            (facts, RowLinks::ANY),
            Listener::Tokens(callback),
        )
        .map(Declared::retag)
    }

    /// The id of the entity `row` names and the one declaration its row holds
    /// ([`EntityKey::holds`]): read before it is undeclared,
    /// for a caller that tells the peers of a row of any kind by one body. `None` for a row that
    /// stands no more, a row of a table the tables do not keep, and a row of a table that holds
    /// no entity (the key expressions, the write filters).
    pub fn entity_of(&self, row: DeclaredRow) -> Option<(EntityId, Option<KeyexprHandle>)> {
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
                .map_or(RowLinks::ANY, |row| row.links()),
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
        let (row, _) = DeclaredRow::in_word(word)?;
        let found = self.kept_row(row, word)?;
        found.callback.closed().then(|| found.loan.words())
    }

    /// Let go of the row the session's close kept for its key ([`Going::Closed`]), `row`, whose
    /// entity's word is `word`, at its handle's undeclaration: the row leaves its slot, its key let go of
    /// here, under the lock the tables are held by, and what is left of its callback handed back
    /// to drop where no lock is held. A call of it that still runs keeps it until that call ends.
    /// `None` for a word of no row the close kept.
    #[cfg(feature = "carries-zenoh-session-rules")]
    pub fn release_closed(&mut self, row: DeclaredRow, word: u64) -> Option<TakenRow<F>> {
        self.kept_row(row, word)?.told.keep_closed(false);
        self.release_entity(row)
    }

    /// What the session's close kept ([`Going::Closed`]) of `row`, whose entity's word is `word`,
    /// at the word's whole generation: retired, held in its slot, named by the table
    /// of a kind the close keeps. Its callback is taken by the close, or by the last of its calls
    /// that still ran at the close as that call ends.
    #[cfg(feature = "carries-zenoh-session-rules")]
    fn kept_row(&self, row: DeclaredRow, word: u64) -> Option<&Subscriber<F, P>> {
        row.table.listener().filter(|kind| kept_at_close(*kind))?;
        let handle = SubscriberHandle::from_bits(row.row)?;
        let entities = self.subscribers();
        if entities.slots().retired_generation(handle.place()) != Some(word_generation(word)) {
            return None;
        }
        // One held for its retraction alone was let go of by its handle already.
        entities
            .retired(handle)
            .filter(|found| found.told.kept_closed())
    }

    /// The entity whose row's own words ([`KeyLoan`]) lie at `words`, read back from their address:
    /// the row is the one the one table of entities keeps at the place over that address (the
    /// table's base and stride, or its chunk's, [`SlotsRef::row_over`]), named as its declaration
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
    /// that read its kind, [`Self::undeclare`] among them, so no wait would join its calls.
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
        let (handle, found) = self
            .subscribers()
            .row_over(words.as_ptr().cast_const().cast())?;
        (found.loan.words() == words).then_some((handle, found))
    }

    /// The write filter's row whose own words lie at `words`, with its handle, where the tables
    /// keep write filters.
    fn filter_over(
        &self,
        words: core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>,
    ) -> Option<(WriteFilterHandle, &WriteFilterRow<P::Key>)> {
        let (handle, found) = self
            .kept_write_filters()?
            .row_over(words.as_ptr().cast_const().cast())?;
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
    ///
    /// The row is looked for once, and what the caller would look for it again by is read there:
    /// `word`, where the caller was named the row by one ([`Self::entity_word`]), whose whole
    /// generation the row's slot must be at, or the row is none; and with `joins` the latch the
    /// caller waits on where a call of the row runs ([`RowGone::joined`]), joined before the row is
    /// retired, so the call that ends last reads it.
    ///
    /// What went is written into `gone`, made of the same row ([`RowGone::of`]), so its caller
    /// tells it where it lies. A write filter a matching listener is declared on answers that
    /// listener, which goes first, as an entity's undeclaration: nothing was undeclared.
    // Out of line: the engine's one undeclaration and its take-back of a declaration share it.
    #[inline(never)]
    pub fn undeclare(
        &mut self,
        row: DeclaredRow,
        word: Option<u64>,
        going: Going<'_>,
        joins: bool,
        gone: &mut RowGone<TakenRow<F>, P::Key>,
    ) -> Option<Result<(), MatchingListenerHandle>> {
        debug_assert_eq!(gone.row, row, "what went is written of the row undeclared");
        // The declarations of keys moved to the wire with a row told to no one are held `Local`
        // again first, so their going, which the row's may be, retracts nothing.
        let tell = match going {
            Going::Told => true,
            Going::Untold(untold) => {
                self.untell_keyexprs(untold);
                false
            }
            #[cfg(feature = "carries-zenoh-session-rules")]
            Going::Closed => false,
        };
        #[cfg(feature = "carries-zenoh-session-rules")]
        let keeps = going == Going::Closed;
        #[cfg(not(feature = "carries-zenoh-session-rules"))]
        let keeps = false;
        let generation = word.map(word_generation);
        match row.table {
            DeclaredTable::Keyexprs => {
                gone.key =
                    self.let_go_of_keyexpr(KeyexprHandle::from_bits(row.row)?, KeyGoes::AsRuled);
            }
            DeclaredTable::Interests => {
                let filter = WriteFilterHandle::from_bits(row.row)?;
                return self.end_filter(filter, generation, gone);
            }
            _ => self.end_entity(row, generation, tell, keeps, joins, gone)?,
        }
        Some(Ok(()))
    }

    /// The entity's step of [`Self::undeclare`]: its row, found once, retired and taken out
    /// of its slot, and its hold of its one declaration ([`EntityKey::holds`]), found once, read for
    /// the form its retraction names and given back, with what the caller drops and what the
    /// retractions are told by written into `gone`; the write filter a matching listener owns goes
    /// with it. Its retraction is owed before the one of the declaration it held last, and is read off
    /// the row, which one pin more holds in its slot until every face it was told to took it.
    /// The row's key goes to what the caller tells: moved out of a row that leaves its slot now, held
    /// once more for one that stays, for its retraction or for a call of it that runs.
    /// A row the close keeps (`keeps`, [`Going::Closed`]) is pinned once more, so it keeps its
    /// slot, its key and its holds past its calls, and hands only its callback, taken now where no
    /// call of it runs, else once the last one ended.
    fn end_entity(
        &mut self,
        row: DeclaredRow,
        generation: Option<u32>,
        tell: bool,
        keeps: bool,
        joins: bool,
        gone: &mut RowGone<TakenRow<F>, P::Key>,
    ) -> Option<()> {
        let kind = row.table.listener()?;
        let keeps = keeps && kept_at_close(kind);
        // A kind the tables keep no row of names none, read before the table is.
        if !Self::keeps(kind) {
            return None;
        }
        let handle = SubscriberHandle::from_bits(row.row)?;
        let retires = self.retires_keyexprs();
        let (entities, keyexprs) = (self.subscribers_lend(), self.keyexprs_lend());
        let mut entry = self.subscribers.lend(entities).into_entry(handle)?;
        if generation.is_some_and(|named| named != entry.generation()) {
            return None;
        }
        let found = entry.get().filter(|found| found.callback.kind() == kind)?;
        let (id, links, origin) = (found.id, found.links, found.stated.origin.get());
        let complete = found.stated.complete.get();
        let listens = listener_of::<F, P>(found).map(|on| (on.filter, on.owns_filter()));
        // Read while the row's hold stands: a declaration it holds last still names the key now. One
        // announced on another's declaration than the one it holds is read off that one besides.
        let keyexprs = self.keyexprs.lend(keyexprs);
        let holds = found.key.holds();
        let apart = (found.key.prefix != holds).then(|| {
            let prefix = found
                .key
                .prefix
                .and_then(|prefix| keyexprs.declared(prefix));
            retraction_key(wire_form_under(prefix, text(&found.key.key)))
        });
        let held = holds.and_then(|held| Some((held, keyexprs.into_entry(held)?)));
        // A held declaration that stands no more was retracted whatever held it: the hold goes back
        // to its retired row.
        let retracted = holds.filter(|_| held.is_none());
        let own = retraction_key(wire_form_under(
            held.as_ref().and_then(|(_, held)| held.declared()),
            text(&found.key.key),
        ));
        let wire = apart.unwrap_or(own);
        let names = found.key.retraction_names(wire, || {
            // One that states no declaration of its own is named whole.
            found.key.named.map_or(RetractionKey::literal(), |_| own)
        });
        // A reader apart from the tables reads a subscriber's row until it is told the row goes,
        // so it is told before the row is retired or leaves its slot.
        let told = (<F::Published<Subscriber<F, P>> as RowsPublished<_>>::TOLD
            && kind == ListenerKind::Samples)
            .then(|| core::ptr::NonNull::from(found));
        if told.is_some() {
            self.published.withdrawn(handle.place());
        }
        let joined = joins
            .then(|| found.callback.join().map(core::ptr::NonNull::from))
            .flatten();
        let idle = found.callback.retire();
        let owes = told::owes_going(&self.told, ToldTable::Entities, handle.place());
        let kept = ((!idle || owes) && !keeps).then(|| found.key.key.clone());
        // A row a call of which runs is kept, retired, for the call that ends last to let go of;
        // a row the close keeps holds one pin more, given back at its handle's undeclaration, and
        // one a face was told another, given back once no face is owed its retraction.
        if !((idle || entry.pin()) && (!keeps || entry.pin()) && (!owes || entry.pin())) {
            // Refused, the row stands where it was read: it is told again, so no reader misses it.
            if let Some(row) = told {
                self.published.written(handle.place(), row);
            }
            return None;
        }
        // Past every refusal, so a row that stands is listed, and before its key is moved out of it.
        if lists_key::<F>(kind) {
            if let Some(key) = entry.get().and_then(|row| row.key.key.held()) {
                key.leave();
            }
        }
        // Read only where it is held: a build that holds none keeps no read of it.
        let held_on = if keeps || owes { entry.get_mut() } else { None };
        if let Some(row) = held_on {
            if idle {
                gone.taken = row.callback.close().map(TakenRow::of_listener);
            }
            #[cfg(feature = "carries-zenoh-session-rules")]
            row.told.keep_closed(keeps);
            #[cfg(feature = "told-rows")]
            if owes {
                row.key.went.set(names.unwrap_or(wire));
                told::goes_owing(
                    &mut self.told,
                    ToldTable::Entities,
                    handle.place(),
                    &row.told,
                );
            }
        }
        let key = match entry.remove()? {
            Removal::Taken(row) => {
                gone.taken = Some(TakenRow::of_listener(row.callback.into_callback()));
                Some(row.key.key)
            }
            Removal::AfterCalls => kept,
        };
        // A row that went now is joined by no one: its latch went with it.
        gone.joined = joined.filter(|_| !idle);
        gone.id = id;
        gone.links = links;
        // One that took the session's own traffic alone was told to no peer.
        gone.tells = tell && origin.allows_remote();
        gone.facts = key.map(|key| Retracting {
            origin,
            complete,
            wire,
            // A liveliness subscriber's retraction is its Interest's Final, which names no key.
            names: names.filter(|_| kind != ListenerKind::Tokens),
            key,
        });
        // A row the close keeps holds its declarations on, as its loan names them.
        gone.key = held
            .filter(|_| !keeps)
            .and_then(|(held, entry)| give_back_hold(held, entry, retires, &mut self.told));
        if let Some(retracted) = retracted.filter(|_| !keeps) {
            self.give_back_retracted(retracted);
        }
        self.subscriber_epoch = self
            .subscriber_epoch
            .wrapping_add(u64::from(kind == ListenerKind::Samples));
        self.count_declared(kind.judges_writes());
        self.kinds.count::<F>(kind, -1);
        move_plans::<P>(&mut self.plan_epoch);
        // A listener is counted on its filter's row.
        if let Some(row) = listens.and_then(|(filter, _)| self.kept_write_filter_mut(filter)) {
            row.listeners = row.listeners.saturating_sub(1);
        }
        // The write filter a matching listener owns is the one told, and holds no declaration.
        if let Some(filter) = listens.and_then(|(filter, owned)| owned.then_some(filter)) {
            let _ = self.end_filter(filter, None, gone);
        }
        Some(())
    }

    /// Whether a liveliness subscriber stands, read with no walk of the table's rows: a peer's token
    /// taken while none does is told to nobody.
    #[inline(always)]
    pub fn hears_tokens(&self) -> bool {
        #[cfg(any(test, feature = "liveliness-subscriber"))]
        let hears = self.kinds.token_hearers != 0;
        #[cfg(not(any(test, feature = "liveliness-subscriber")))]
        let hears = false;
        hears
    }

    /// Settle what [`Self::undeclare`] answered of a row, once the caller told the
    /// destinations the told sets keep no mark of: what the caller lets go of after the lock handed
    /// back. The facts hold one of the session's keys, let go of here, under the lock the tables are
    /// held by.
    pub fn settle(&mut self, gone: &mut RowGone<TakenRow<F>, P::Key>) -> Option<TakenRow<F>> {
        gone.facts = None;
        gone.taken.take()
    }

    /// The write filter's step of [`Self::undeclare`]: its row, found once, dropped where it lies,
    /// its going written into `gone` as the one told, the end of its Interest owed where it asked
    /// one, and its hold of the declaration its key is named by given back after it. A filter a
    /// matching listener is declared on stands and answers that listener. `None` where `filter`
    /// names no row of `generation`.
    fn end_filter(
        &mut self,
        filter: WriteFilterHandle,
        generation: Option<u32>,
        gone: &mut RowGone<TakenRow<F>, P::Key>,
    ) -> Option<Result<(), MatchingListenerHandle>> {
        let lend = self.write_filters_lend();
        let mut entry =
            <F::FilterPresence as Presence>::get_mut::<WriteFilters<P>>(&mut self.write_filters)?
                .lend(lend)
                .into_entry(filter)?;
        if generation.is_some_and(|named| named != entry.generation()) {
            return None;
        }
        let row = entry.get()?;
        if row.listeners != 0 {
            return self.listener_on(filter).map(Err);
        }
        gone.row = DeclaredRow::of(filter);
        gone.id = row.named.spent().unwrap_or(0);
        gone.tells = row.asks_peers();
        gone.asked_groups = row.group_ask_id().is_some();
        gone.links = row.links();
        let holds = row.own;
        // What it kept to send by goes now, whatever holds the row in its slot.
        if let Some(row) = entry.get_mut() {
            row.schema = None;
            #[cfg(feature = "filter-room")]
            {
                *row.room.get_mut() = None;
            }
        }
        told::owe_if_told(
            &mut self.told,
            ToldTable::Filters,
            filter,
            &mut entry,
            |row| &row.told,
        );
        // Its key is the arena's and its drop no program's, so it goes where it lies, with no copy
        // of the row moved out to be dropped by the caller under the same lock.
        entry.discard()?;
        self.declared_epoch = self.declared_epoch.wrapping_add(1);
        self.filter_moves.moved();
        if let Some(held) = holds {
            gone.key = self.let_go_of_keyexpr(held, KeyGoes::AsRuled);
        }
        Some(Ok(()))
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
                complete: found.stated.complete.get(),
            },
            ListenerKind::Token => GroupDeclaration::Token,
            #[cfg(feature = "declaration-aggregation")]
            ListenerKind::Aggregate => GroupDeclaration::Subscriber,
            ListenerKind::Tokens | ListenerKind::Matching => return None,
        };
        Some(EntityDeclaration {
            id: found.id,
            key: &found.key,
            origin: found.stated.origin.get(),
            what,
        })
    }

    /// Whether the table of `row` still holds it in a slot, live or retired while a call of it
    /// runs ([`SlotsRef::holds_slot`]): the wait of an undeclaration of any kind, which waits for no
    /// peer: a row its retraction alone holds is held by nothing it waits for. Named by an entity's `word` too, the row is the one of the word's
    /// whole generation ([`Self::entity_word`]), not another its handle's bits name.
    pub fn holds_row(&self, row: DeclaredRow, word: Option<u64>) -> bool {
        let slots = self.slots_of(row.table);
        slots.holds(row.row)
            && word.is_none_or(|word| {
                Handle::<()>::from_bits(row.row)
                    .map(Handle::place)
                    .and_then(|at| {
                        slots
                            .live_generation(at)
                            .or_else(|| slots.retired_generation(at))
                    })
                    == Some(word_generation(word))
            })
            && !self.held_by_debt(row)
    }

    // ---- write filters, the Interests they hold, and matching listeners --------------------

    /// Declare the write filter of a publisher or a querier on `key`, its Interest naming `key`
    /// whole and asking for no aggregated answer.
    pub fn declare_write_filter(
        &mut self,
        plane: Plane,
        key: &str,
        count_local: bool,
    ) -> Result<Watching<kind::WriteFilter>, RegisterError> {
        self.declare_write_filter_as(plane, key, count_local, Some(false), None)
    }

    /// Declare the write filter of a publisher or a querier on `key`, holding an Interest, its
    /// answers aggregated where `ask` says so, or none for a filter that asks the peers nothing,
    /// and `own`, the declaration the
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
        ask: Option<bool>,
        own: Option<OwnDeclaration>,
    ) -> Result<Watching<kind::WriteFilter>, RegisterError> {
        self.declare_filter(plane, key, count_local, ask, own, FilterOwner::Entity)
    }

    /// Declare the write filter of the aggregate `key` of the session's `aggregation/publishers`,
    /// holding the one Interest about the subscribers that every publisher the aggregate includes
    /// shares, on no declaration of a key: told and ended as an entity's filter is, held to the
    /// aggregates' bound, counting nothing of the session's own and asking no group. The
    /// publishers under it declare filters that ask nothing and judge by their own keys.
    #[cfg(feature = "declaration-aggregation")]
    pub fn declare_aggregate_filter(&mut self, key: &str) -> Result<DeclaredEntity, RegisterError> {
        let filter = FilterAsk::counting(
            Plane::Subscribers,
            false,
            FilterNumber::Asks { aggregate: false },
            FilterOwner::Aggregate,
        );
        self.put_filter(key, KeyForm::default(), &filter, RowLinks::ANY)
            .map(Declared::entity)
    }

    /// [`Self::declare_write_filter_as`] for `owner`: an entity, or the matching listener declared
    /// on a key.
    fn declare_filter(
        &mut self,
        plane: Plane,
        key: &str,
        count_local: bool,
        ask: Option<bool>,
        own: Option<OwnDeclaration>,
        owner: FilterOwner,
    ) -> Result<Watching<kind::WriteFilter>, RegisterError> {
        let asks = ask.is_some();
        let number = ask.map_or(FilterNumber::Quiet, |aggregate| FilterNumber::Asks {
            aggregate,
        });
        // An entity declared here and a listener on a key count the peers: a listener that counts
        // none says so by its owner.
        let ask = FilterAsk::counting(plane, count_local, number, owner);
        let form = KeyForm {
            prefix: own.map(|own| own.handle),
            own,
            ..KeyForm::default()
        };
        self.put_filter(key, form, &ask, RowLinks::ANY)
            .map(|declared| Watching {
                handle: declared.handle,
                interest: asks.then_some(declared.handle),
            })
    }

    /// The Interest the write filter `row` holds, `None` when it asks the peers nothing: of its
    /// key, named by the declaration the row holds as an entity's is ([`Self::wire_of`]).
    pub fn filter_interest<'t>(
        &'t self,
        row: &'t WriteFilterRow<P::Key>,
    ) -> Option<FilterInterest<'t>> {
        row.asks_peers().then(|| self.filter_ask(row)).flatten()
    }

    /// What the session's groups are asked by for their members' declarations on what the write
    /// filter `row` counts: the id it spent and its key, named as its Interest names it, whether
    /// the peers are asked that Interest or not. `None` for a filter that asks no group: one under
    /// `write-filter-scope = off`, and one a matching listener or an aggregate owns
    /// (`WriteFilterRow::group_ask_id`).
    pub fn filter_group_ask<'t>(
        &'t self,
        row: &'t WriteFilterRow<P::Key>,
    ) -> Option<FilterInterest<'t>> {
        row.is_entitys().then(|| self.filter_ask(row)).flatten()
    }

    /// The Interest of the write filter `row`'s key and of what it counts, `None` for a filter
    /// that names none.
    fn filter_ask<'t>(&'t self, row: &'t WriteFilterRow<P::Key>) -> Option<FilterInterest<'t>> {
        let (id, aggregate) = match row.named {
            FilterName::Asks { id, aggregate } => (id, aggregate),
            FilterName::Names(id) => (id, false),
            FilterName::Spent(_) | FilterName::Quiet => return None,
        };
        let key = row.key.as_str();
        let name = wire_form_under(row.own.and_then(|own| self.keyexprs().declared(own)), key);
        Some(FilterInterest {
            id,
            kind: row.plane.interest_kind(),
            key,
            mapping_id: name.mapping,
            aggregate,
            suffix: Some(name.suffix).filter(|rest| !rest.is_empty()),
        })
    }

    /// Put `row` in the one table of entities, a row of the listeners' kind under their bound,
    /// counted on its filter's row: written as every kind is (`Self::write_row`), on an empty
    /// key and numbered by no id, as no peer is told of it.
    fn attach_listener(
        &mut self,
        row: Matching<F>,
        left: &mut Option<TakenRow<F>>,
    ) -> Result<MatchingListenerHandle, RegisterError> {
        let filter = row.filter;
        #[cfg(feature = "filter-listeners")]
        if let Err(why) = self.listeners_fit(filter, None) {
            *left = Some(TakenRow::Matching(row.callback));
            return Err(why);
        }
        // Tables that keep no write filter keep no listener of one.
        let row = match <F::FilterPresence as Presence>::called(row) {
            Ok(row) => row,
            Err(row) => {
                *left = Some(TakenRow::Matching(row.callback));
                return Err(RegisterError::TableFull);
            }
        };
        let facts = RowFacts::of_origin(Locality::Any);
        let declared = self.write_row(
            "",
            KeyForm::default(),
            RowWrite::Listener(
                ListenerKind::Matching,
                facts,
                RowLinks::ANY,
                Listener::Matching(row),
                left,
            ),
        )?;
        if let Some(row) = self.kept_write_filter_mut(filter) {
            row.listeners = row.listeners.saturating_add(1);
        }
        Ok(declared.handle.tag())
    }

    /// Declare a matching listener `on` a write filter or a key, its callback `callback`: the one
    /// declaration of every matching listener. One on a filter reads the filter's kind, key and
    /// Interest and goes with it, asking the peers nothing of its own, as zenoh-pico's listener is
    /// a callback of its entity's filter (`vendor/zenoh-pico/src/net/filtering.c` @
    /// `_z_write_filter_ctx_add_callback`); refused with [`RegisterError::OwnerGone`] where it
    /// names no filter. One on a key owns a filter of its own, whose
    /// Interest names `key` whole where it counts the peers, and which
    /// asks nothing and takes no id where it counts the session's own entities alone, as zenoh's
    /// status of an entity that sends to its own session alone reads that session's subscribers
    /// and queryables (`zenoh/src/api/session.rs` @ `fn matching_status_local(`). Either starts
    /// as not matching: the first [`Self::matching_moved`] tells it otherwise where it
    /// matches. Refused, the callback written to `left` and nothing held, where its table or the
    /// key listeners' filters have no room, the key arena none for its key, or no id is left for
    /// its Interest; a build that keeps no filter of a listener on a key (`key-matching-listener`)
    /// has no room for one.
    pub fn declare_matching(
        &mut self,
        on: MatchingOn<'_>,
        callback: F::Matching,
        left: &mut Option<TakenRow<F>>,
    ) -> Result<Watching<kind::MatchingListener>, RegisterError> {
        let why = match on {
            MatchingOn::Filter(filter) if self.kept_write_filter(filter).is_some() => {
                return self
                    .attach_listener(MatchingRow::on(filter, callback), left)
                    .map(|handle| Watching {
                        handle,
                        interest: None,
                    });
            }
            MatchingOn::Filter(_) => RegisterError::OwnerGone,
            #[cfg(feature = "key-matching-listener")]
            MatchingOn::Key {
                plane,
                key,
                count_local,
                peers,
            } => {
                let kind = ListenerKind::Matching;
                let filter = self
                    .room(Quota::of_entity(kind, false), self.entity_bound(kind))
                    .and_then(|()| self.declare_matching_filter(plane, key, count_local, peers));
                match filter {
                    Ok(filter) => {
                        let row = MatchingRow {
                            owns_filter: true,
                            ..MatchingRow::on(filter.handle, callback)
                        };
                        let attached = self.attach_listener(row, left);
                        if attached.is_err() {
                            let filter = DeclaredRow::of(filter.handle);
                            let mut gone = RowGone::of(filter);
                            let _ =
                                self.undeclare(filter, None, Going::Untold(&[]), false, &mut gone);
                        }
                        return attached.map(|handle| Watching {
                            handle,
                            interest: filter.interest,
                        });
                    }
                    Err(why) => why,
                }
            }
            #[cfg(not(feature = "key-matching-listener"))]
            MatchingOn::Key { .. } => RegisterError::TableFull,
        };
        *left = Some(TakenRow::Matching(callback));
        Err(why)
    }

    /// Declare a write filter that holds no write back and counts what a matching status of
    /// `plane` on `key` reads: the session's own entities where `count_local`, the peers'
    /// declarations by an Interest of its own where `peers`. What the listeners of one entity whose
    /// own filter counts otherwise are declared on ([`MatchingOn::Filter`]), so they are one
    /// question to the peers and go together with it; a listener on a key owns one alone.
    #[cfg(feature = "key-matching-listener")]
    pub fn declare_matching_filter(
        &mut self,
        plane: Plane,
        key: &str,
        count_local: bool,
        peers: bool,
    ) -> Result<Watching<kind::WriteFilter>, RegisterError> {
        let owner = FilterOwner::KeyListener { peers };
        let ask = peers.then_some(false);
        self.declare_filter(plane, key, count_local, ask, None, owner)
    }

    /// A matching listener declared on the write filter `filter`, the first the one table of
    /// entities holds; none for a filter none is declared on.
    // Out of line: the walk of the listeners, apart from the undeclaration of a filter none is on.
    #[inline(never)]
    fn listener_on(&self, filter: WriteFilterHandle) -> Option<MatchingListenerHandle> {
        self.matching_listeners()
            .iter()
            .find(|(_, row)| row.filter == filter)
            .map(|(handle, _)| handle)
    }

    /// A count that moves after every change of a row a write filter's verdict is read off: its
    /// write filters undeclared, and while one stands the session's subscribers and
    /// queryables ([`ListenerKind::judges_writes`]). A verdict holds for as long as this reads what it read when the verdict
    /// was taken, as one read off the peers holds for [`PeerDeclarations::written`]. A filter
    /// declared moves nothing: no verdict was taken by it, and its own is the first that asks for.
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
            (!local_only || row.stated.origin.get().allows_local())
                && match plane {
                    Plane::Subscribers => {
                        row.callback.samples().is_some()
                            && keyexpr_intersects_known(text(&row.key.key), row.key.facts, key)
                    }
                    Plane::Queryables { complete_required } => {
                        row.callback.queries().is_some()
                            && answers(
                                text(&row.key.key),
                                row.stated.complete.get(),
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
    /// is this answer too ([`Self::matching_moved`]), as zenoh-pico's listeners read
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
        // A listener on a key counts the peers only where it says so; an entity's filter counts them
        // unless the entity sends to its own session alone.
        #[cfg(feature = "key-matching-listener")]
        let (asks_peers, on_key) = match row.owner {
            FilterOwner::KeyListener { peers: counted } => (counted, true),
            FilterOwner::Entity => (row.counts_peers(), false),
            #[cfg(feature = "declaration-aggregation")]
            FilterOwner::Aggregate => (true, false),
        };
        #[cfg(not(feature = "key-matching-listener"))]
        let (asks_peers, on_key) = (row.counts_peers(), false);
        // The peers first: the row keeps their answer for the judge that asks it as the hold lets go,
        // where the session's own entities are walked for each that asks.
        if asks_peers && Self::peers_answer(row, key, node.as_ref(), on_key, peers) {
            return true;
        }
        // A listener on a key reads what zenoh's matching status reads: the session's own entities
        // whatever their origin.
        #[cfg(feature = "key-matching-listener")]
        match row.owner {
            FilterOwner::KeyListener { .. } => {
                return row.count_local() && self.local_matches(row.plane, key);
            }
            FilterOwner::Entity => {}
            #[cfg(feature = "declaration-aggregation")]
            FilterOwner::Aggregate => return false,
        }
        // A write addressed to one node reaches none of the session's own subscribers.
        node.is_none() && row.count_local() && self.local_declares(row.plane, key)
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
        match row.kept_answer(written) {
            PeersAnswer::Shut => false,
            PeersAnswer::Open | PeersAnswer::OpenByOne => true,
            PeersAnswer::Unread => Self::read_peers(row, key, node, on_key, peers),
        }
    }

    /// [`Self::peers_answer`] of a row that keeps none: every peer's declarations read, and the row
    /// keeping what they say.
    // Out of line: the read of a filter's listeners, its judge and its own question read them by this
    // one body, each filter once until a peer declares.
    #[inline(never)]
    fn read_peers<R: PeerDeclarations>(
        row: &WriteFilterRow<P::Key>,
        key: &str,
        node: Option<&SessionZid>,
        on_key: bool,
        peers: &R,
    ) -> bool {
        let verdict = match node {
            Some(node) => peers.declares_at(row.plane, key, node.as_slice()),
            // A listener on a key holds no write back, so it counts the peers by the
            // rule of a matching status, which is not always where a write goes.
            None if on_key => peers.matching_declares(row.plane, key),
            None => peers.declares_asked(row.plane, key, row.aggregated()),
        };
        let answer = if verdict {
            PeersAnswer::Open
        } else {
            PeersAnswer::Shut
        };
        row.keep_answer(answer, peers.written());
        verdict
    }

    /// Whether a peer of `peers` declared what meets the key of the write filter in `row`, for which
    /// the filter's key is told: where one opens the filter, by the answer the filter is judged by
    /// ([`Self::judge_filter`]), kept by its row for that; and where one that opens it not yet meets
    /// the key all the same, as a peer's subscriber around the key does once the peer answered the
    /// filter's aggregated Interest ([`PeerDeclarations::declares_asked`]). None where the filter's entity sends to
    /// its own session alone.
    pub fn peers_meet(&self, row: DeclaredRow, peers: &impl PeerDeclarations) -> bool {
        row.handle()
            .and_then(|filter| self.kept_write_filter(filter))
            .is_some_and(|row| {
                let (key, node) = (text(&row.key), row.node());
                row.counts_peers()
                    && (Self::peers_answer(row, key, node.as_ref(), false, peers)
                        || (node.is_none()
                            && row.asks_aggregated()
                            && peers.declares(row.plane, key)))
            })
    }

    /// What says that a face's peer told all it holds of what write filter `row` counts: the end of its
    /// answer to the row's own Interest, or, for a publisher's that asks none as an aggregate asks for
    /// it, to an aggregate's whose key includes the row's; and the end of its initial declarations,
    /// which alone tells a filter nothing asks the peer for.
    pub fn told_all(&self, row: &WriteFilterRow<P::Key>) -> ToldAll {
        if row.asks_peers() {
            return ToldAll::Answered(row.answered.get());
        }
        #[cfg(all(feature = "declaration-aggregation", feature = "keyexpr-includes"))]
        {
            let mut answered: Option<FaceMarks> = None;
            self.each_filter_from_first(|_, aggregate| {
                if aggregate.owner == FilterOwner::Aggregate
                    && aggregate.plane == row.plane
                    && crate::keyexpr_match::keyexpr_includes(aggregate.key(), row.key())
                {
                    let answers = aggregate.answered.get();
                    answered = Some(answered.map_or(answers, |before| before.joined(answers)));
                }
            });
            if let Some(answered) = answered {
                return ToldAll::Answered(answered);
            }
        }
        ToldAll::Initial
    }

    /// The peer of the face at place `at` ended its answer to the Interest `interest`: whether that is a
    /// write filter's, which holds back from here on what the peer did not declare. What the peers
    /// answered each filter stands under `written`, the count the caller moves to for it, where it
    /// names one, but for this one where it asked an aggregated answer: the peer's rows are read by
    /// another rule for it from here on ([`PeerDeclarations::declares_asked`]).
    pub fn filter_answered(
        &self,
        interest: crate::wire_id::InterestId,
        at: usize,
        written: Option<NonZeroU64>,
    ) -> bool {
        let mut answers = false;
        self.each_filter_from_first(|_, row| {
            if matches!(row.named, FilterName::Asks { id, .. } if id == interest) {
                row.answered.set(row.answered.get().marked(at, true));
                answers = true;
            }
        });
        if let (true, Some(written)) = (answers, written) {
            self.each_filter_from_first(|_, row| {
                let reads_anew = row.asks_aggregated()
                    && matches!(row.named, FilterName::Asks { id, .. } if id == interest);
                if !reads_anew {
                    row.stands(written);
                }
            });
        }
        answers
    }

    /// Whether a write filter holds the Interest `interest`: what a peer says in answer to it is
    /// what that filter asks for.
    pub fn asks_under(&self, interest: crate::wire_id::InterestId) -> bool {
        self.any_filter(|row| matches!(row.named, FilterName::Asks { id, .. } if id == interest))
    }

    /// Whether the Interest a write filter asks the peer on `link`, the one `interest` names where it
    /// names one, asks for a declaration of `kind` on `key`: each on a key the filter's meets, or, for
    /// an aggregated answer of a peer that `aggregates`, the one on the filter's own key.
    pub fn asks_peers_for(
        &self,
        interest: Option<crate::wire_id::InterestId>,
        kind: crate::declare::remote::DeclKind,
        key: &str,
        link: crate::link_restriction::FaceLink,
        aggregates: bool,
    ) -> bool {
        use crate::declare::remote::DeclKind;
        self.any_filter(|row| {
            let FilterName::Asks { id, aggregate } = row.named else {
                return false;
            };
            interest.is_none_or(|interest| interest == id)
                && matches!(
                    (kind, row.plane),
                    (DeclKind::Subscriber, Plane::Subscribers)
                        | (DeclKind::Queryable, Plane::Queryables { .. })
                )
                && row.links().admits(link)
                && if aggregate && aggregates {
                    text(&row.key) == key
                } else {
                    row.meets(key)
                }
        })
    }

    /// The link of the face at place `at` ended: the peer of the next one has told no write filter
    /// anything.
    pub fn forget_answers(&self, at: usize) {
        self.each_filter_from_first(|_, row| {
            row.answered.set(row.answered.get().marked(at, false));
        });
    }

    /// Whether write filter `row` lets a write through by the reach its row keeps, and by each half
    /// of a reach whatever reach the row keeps: the session's own entities, which reach the row's key
    /// as `own` says where the row is addressed to no node, and the peers. The
    /// halves are what a write that carries its own reach is judged by
    /// (`crate::filter_verdicts::FilterVerdicts::way`), so a write read before a change of its
    /// entity's reach and one read after are each judged by the reach they carry. A row that is
    /// no entity's holds no write back by a reach: both halves are its own answer. Each side is
    /// read once: the row's answer is made of the halves. The peers' half is open while one of them is
    /// still to say it told all it holds ([`PeerDeclarations::untold`]), which the filter's own answer
    /// ([`Self::write_filter_row_open`]), a matching status, does not count.
    pub fn write_filter_row_answer(
        &self,
        row: &WriteFilterRow<P::Key>,
        peers: &impl PeerDeclarations,
        own: bool,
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
        let own = node.is_none() && CountsOwn::new(row.plane, true).get() && own;
        // What a peer did not declare holds a write back once the peer told all it holds: until then
        // a match may be on its way, and a write held back for want of it is lost with nobody told.
        #[cfg(feature = "link-write-filter")]
        let unfiltered = || peers.unfiltered(row.links(), node.as_ref().map(SessionZid::as_slice));
        #[cfg(not(feature = "link-write-filter"))]
        let unfiltered = || false;
        let peers = Self::peers_answer(row, key, node.as_ref(), false, peers)
            || peers.untold(
                self.told_all(row),
                row.links(),
                node.as_ref().map(SessionZid::as_slice),
            )
            || unfiltered();
        FilterAnswer {
            // The row's own count asks no more than the session delivers, so its half is the
            // reach's half where it asks it.
            by_row: (row.count_local() && own) || (row.counts_peers() && peers),
            own,
            peers,
        }
    }

    /// Whether the session's one answer lets through a write of write filter `row`'s entity that may
    /// go to the session's own entities where `reach` says so first and to its peers where it says
    /// so second: what [`Self::judge_filter`] answers of it but for the links that state no write is
    /// held back from them, which open the filter for themselves alone. What a face whose link
    /// states nothing is sent the write by, in a session where another link states a rule.
    #[cfg(feature = "link-write-filter")]
    pub fn session_lets_through(
        &self,
        row: &WriteFilterRow<P::Key>,
        judging: FilterJudging,
        reach: (bool, bool),
        peers: &impl PeerDeclarations,
    ) -> bool {
        if !(judging.judged && row.holds_writes() && (row.node().is_some() || !judging.grouped)) {
            return true;
        }
        let (to_own, to_peers) = reach;
        let (key, node) = (text(&row.key), row.node());
        if to_peers || !WRITE_FILTERS_KEEP_PEERS {
            let open = Self::peers_answer(row, key, node.as_ref(), false, peers)
                || peers.untold(
                    self.told_all(row),
                    row.links(),
                    node.as_ref().map(SessionZid::as_slice),
                );
            if open {
                return true;
            }
        }
        to_own
            && node.is_none()
            && CountsOwn::new(row.plane, true).get()
            && match row.plane() {
                Plane::Subscribers => {
                    judging.own_subscribers
                        && crate::pubsub::LocalSubscribers::has_local_matching(self, key)
                }
                plane => judging.own_queryables && self.local_declares(plane, key),
            }
    }

    /// The verdict of write filter `row` as the session reads itself by `judging` and its peers by
    /// `peers`: whether it holds a write back, by the reach its row keeps and by each half of a
    /// reach ([`Self::write_filter_row_answer`]), and whether one of the session's own subscribers
    /// wants what its key carries, which none is asked of a filter addressed to one node. A filter no peer's declarations judge holds nothing back, nor
    /// does one addressed to no node while the session holds a multicast group.
    ///
    /// `stood` is the verdict last written of the row where nothing but the peers' declarations moved
    /// since it was judged so: what the session's own entities answered then they answer now, and none
    /// is walked. They are walked once otherwise, the subscribers for both what they want and what a
    /// publisher's filter lets through.
    pub fn judge_filter(
        &self,
        row: &WriteFilterRow<P::Key>,
        judging: FilterJudging,
        stood: Option<crate::filter_verdicts::RowVerdict>,
        peers: &impl PeerDeclarations,
    ) -> crate::filter_verdicts::RowVerdict {
        let (wanted_here, own) = match stood.filter(|_| OWN_COUNTED) {
            Some(stood) => (stood.wanted_here, !stood.shut_own),
            None => {
                let wanted = judging.own_subscribers
                    && crate::pubsub::LocalSubscribers::has_local_matching(self, row.key());
                let own = match row.plane() {
                    Plane::Subscribers => wanted,
                    plane => judging.own_queryables && self.local_declares(plane, row.key()),
                };
                (wanted, own)
            }
        };
        let answer =
            (judging.judged && row.holds_writes() && (row.node().is_some() || !judging.grouped))
                .then(|| self.write_filter_row_answer(row, peers, own));
        crate::filter_verdicts::RowVerdict {
            holds_back: answer.is_some_and(|answer| !answer.by_row),
            wanted_here: wanted_here && row.node().is_none(),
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
    /// ([`Self::matching_moved`]) and writes the words a write reads.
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
        row.planned.set(None);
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
                .map(|room| row.keep_room(room))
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
        self.listeners_fit(filter, Some(count))?;
        row.reserved_listeners.set(count);
        Ok(())
    }

    /// Whether the bound of the matching listeners holds what every write filter needs of it, the
    /// listeners declared on it or those reserved for it, whichever are more: `filter` with
    /// `reserved` reserved, or with one more declared on it where that is `None`. Read off the
    /// filters alone, as each counts the listeners that stand on it and none stands on no filter.
    /// The tables hold `filter`, as the callers looked it up.
    #[cfg(feature = "filter-listeners")]
    fn listeners_fit(
        &self,
        filter: WriteFilterHandle,
        reserved: Option<u16>,
    ) -> Result<(), RegisterError> {
        let filters = self.kept_write_filters().ok_or(RegisterError::TableFull)?;
        let mut needed = 0usize;
        for (handle, row) in filters.iter() {
            let mut stand = usize::from(row.listeners);
            let mut kept = row.reserved_listeners();
            if handle == filter {
                match reserved {
                    Some(count) => kept = count,
                    None => stand = stand.saturating_add(1),
                }
            }
            needed = needed.saturating_add(stand.max(usize::from(kept)));
        }
        if !Self::keeps(ListenerKind::Matching)
            || needed > self.subscriber_bounds.of_kind(ListenerKind::Matching)
        {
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
    /// facts word. A filter the tables do not hold keeps nothing.
    #[cfg(feature = "alloc")]
    pub fn keep_write_filter_plain(&self, filter: WriteFilterHandle, plain: Option<QosLevels>) {
        self.set_write_filter_plain(filter, plain, false);
    }

    /// [`Self::keep_write_filter_plain`] for an entity whose writes carry more than their payload
    /// where `bodied` ([`PlainWay::bodied`]).
    #[cfg(feature = "alloc")]
    fn set_write_filter_plain(
        &self,
        filter: WriteFilterHandle,
        plain: Option<QosLevels>,
        bodied: bool,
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
        if let Some(levels) = plain {
            row.words.facts.keep_levels(levels);
        }
        row.plain.set(plain.and_then(|_| PlainWay::of(bodied)));
    }

    /// Keep the plain way of write filter `filter`'s entity again as its declaration kept it, from
    /// the levels its facts word holds now: what a change of the entity's levels ends with, so the
    /// next write that brings nothing of its own is planned with the new ones. A row that holds no
    /// declaration of its key keeps none, as one declared so.
    /// `bodied` says whether the entity's writes carry more than their payload by now
    /// ([`PlainWay::bodied`]).
    #[cfg(feature = "alloc")]
    pub fn state_write_filter_plain(&self, filter: WriteFilterHandle, bodied: bool) {
        let Some(row) = self
            .kept_write_filters()
            .and_then(|filters| filters.get(filter))
        else {
            return;
        };
        let named = row.own.and_then(|own| self.keyexprs().declared(own));
        let plain = named.map(|_| row.words.facts.levels());
        self.set_write_filter_plain(filter, plain, bodied);
    }

    /// Whether the status of write filter `row` changed for its listeners, the new one now recorded
    /// as the one they are owed: a filter is read once however many listeners it has, as
    /// zenoh-pico's filter updates its state once and calls each of its callbacks
    /// (`vendor/zenoh-pico/src/net/filtering.c` @ `_z_write_filter_ctx_update_state`). One no
    /// listener is declared on is not read.
    pub fn matching_moved(
        &self,
        row: &WriteFilterRow<P::Key>,
        peers: &impl PeerDeclarations,
    ) -> bool {
        if row.listeners == 0 {
            return false;
        }
        let now = self.write_filter_row_open(row, peers);
        row.matching.replace(now) != now
    }

    /// Read the status of the filter the matching listener `listener` is declared on
    /// ([`Self::matching_moved`]): what a listener declared now is owed is read of its filter's
    /// status now. Whether it changed for another listener of that filter, which is owed it too:
    /// `listener`'s own first call is begun by its handle ([`Self::begin_owed`]).
    pub fn read_listened(
        &self,
        listener: MatchingListenerHandle,
        peers: &impl PeerDeclarations,
    ) -> bool {
        self.matching_listeners()
            .get(listener)
            .and_then(|listener| self.kept_write_filter(listener.filter))
            .is_some_and(|row| self.matching_moved(row, peers) && row.listeners > 1)
    }

    /// The status the matching listener `row` is owed, `None` for a row of another kind, one owed
    /// nothing, or one a call of which runs: owed is its filter's status (the one
    /// [`Self::matching_moved`] recorded) when it is not the one it was last told. A
    /// listener whose call runs stays owed, left to that call ([`Latched::leave`]), whose end
    /// has its caller walk again: two calls of one never overlap, and each is told the status it
    /// is owed last.
    ///
    /// [`Latched::leave`]: crate::row_callback::Latched::leave
    fn owed_status<'r>(&self, row: &'r Subscriber<F, P>) -> Option<(&'r Matching<F>, bool)> {
        let listener = listener_of::<F, P>(row)?;
        let now = self
            .kept_write_filter(listener.filter)
            .is_some_and(|filter| filter.matching.get());
        (listener.told.get() != now && !row.callback.leave()).then_some((listener, now))
    }

    /// Begin the call the matching listener `listener` is owed, if it is owed one
    /// ([`Self::read_listened`]): the call, and the status it is told, recorded as told. What the
    /// hold that declared it begins, so its first call is found by no walk of the table.
    pub fn begin_owed(
        &self,
        listener: MatchingListenerHandle,
    ) -> Option<(RowCall<SubscriberCallback<F>>, bool)> {
        let named = DeclaredRow::of(listener);
        let (listener, owed) = self.owed_status(self.entity_row(named)?)?;
        let call = self.begin_entity(named)?;
        listener.told.set(owed);
        Some((call, owed))
    }

    // ---- pending gets ----------------------------------------------------------------------

    /// Whether a get of `kind` finds a row now: the table has one free, and the build asks for gets
    /// of its kind, none for a snapshot without `liveliness-get`. What a caller reads before it
    /// makes the get's callback, so a get refused for want of a row makes none.
    pub fn has_room_for_get(&self, kind: GetKind) -> bool {
        // Tables that keep no pending get have no room for one.
        (cfg!(feature = "liveliness-get") || kind == GetKind::Query)
            && self
                .pending_gets_table()
                .is_some_and(|table| !table.is_full())
    }

    /// Begin the get `ask` names, holding `callback`: of its `kind`, its replies passing its
    /// `accept`, consolidated by its `mode` over every leg, ending unanswered at its `deadline`,
    /// which its caller is told of as its `told` says: its row and the request id every leg's
    /// query carries. It owes nothing yet: its caller owes each leg it asks ([`Self::owe_leg`])
    /// and reads the get's end once it has asked them
    /// ([`Self::settle_get_issue`]).
    ///
    /// Refused in the order the other declarations are, so a refused get keeps no row and no
    /// key: table room for it ([`Self::has_room_for_get`]), then the gate's
    /// key (`KeyexprTooLong` past what a row holds, `TableFull` when the key arena has no room),
    /// and the callback is handed back.
    pub fn begin_get(
        &mut self,
        ask: PendingGetAsk<'_>,
        callback: F::Reply,
    ) -> Result<GetBegun, Refused<F::Reply>> {
        match self.reserve_get(&ask) {
            // The tables' own get hands nothing itself, so no timestamp is shown to it.
            Ok(slot) => Ok(slot
                .fill(callback, false, None, &[], GetArrival::default())
                .0),
            Err(why) => Err(Refused::new(why, callback)),
        }
    }

    /// The row of the get `ask` names, reserved: everything [`Self::begin_get`] refuses is judged
    /// here, before any callback is handed, so a refused get's callback is never moved from where
    /// its caller holds it, as zenoh-pico registers a query's record before it writes the callback
    /// into it (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `_z_pending_query_t *pq = _z_unsafe_register_pending_query(zn);`). The slot is freed again
    /// where the reservation is dropped unfilled. `ask` stays where its caller wrote it until the
    /// fill reads the row's columns off it.
    pub fn reserve_get<'a>(
        &'a mut self,
        ask: &'a PendingGetAsk<'a>,
    ) -> Result<GetSlot<'a, F, P>, RegisterError> {
        let kind = ask.kind;
        // A build with no liveliness get keeps no row of a snapshot.
        if !cfg!(feature = "liveliness-get") && kind != GetKind::Query {
            return Err(RegisterError::TableFull);
        }
        let narrow = if self.requests.is_narrow() {
            Some(self.narrow_request(kind)?)
        } else {
            None
        };
        let lend = self.pending_gets_lend();
        let vacant =
            <F::GetPresence as Presence>::get_mut::<PendingGets<F, P>>(&mut self.pending_gets)
                .and_then(|gets| gets.vacant_in(lend))
                .ok_or(RegisterError::TableFull)?;
        let vacant = match narrow {
            None => vacant,
            Some(_) => vacant.at_least_generation(crate::wire_id::NarrowRequests::ROWS_FROM),
        };
        let narrow = narrow.unwrap_or(0);
        let gate = match ask.accept {
            crate::reply_acceptance::ReplyAcceptance::Any => None,
            crate::reply_acceptance::ReplyAcceptance::Matching(key)
            | crate::reply_acceptance::ReplyAcceptance::Unjudged(key) => {
                Some(KeyMaker::key(&self.keys, key).map_err(unkept)?)
            }
        };
        // Taken once the row has room, so a refused get spends no id.
        #[cfg(feature = "liveliness-get")]
        let interest = match kind {
            GetKind::Query => 0,
            GetKind::Snapshot => self.next_entity.take().ok_or(RegisterError::IdsExhausted)?,
        };
        let handle = vacant.handle();
        let request = if narrow == 0 {
            request_of(handle)
        } else {
            RequestId::from(narrow)
        };
        #[cfg(feature = "liveliness-get")]
        let asked = match kind {
            GetKind::Query => request,
            GetKind::Snapshot => interest,
        };
        #[cfg(not(feature = "liveliness-get"))]
        let asked = request;
        self.gets_asked = self.gets_asked.wrapping_add(1);
        Ok(GetSlot {
            vacant,
            asked: self.gets_asked,
            get_due: &mut self.get_due,
            begun: GetBegun { handle, asked },
            gate,
            ask,
            narrow,
            #[cfg(feature = "liveliness-get")]
            interest,
        })
    }

    /// How many places of a get's column are links'.
    const LINK_PLACES: usize = {
        let column = <F::GetLegs as crate::get_legs::LegColumn>::PLACES;
        if F::LINK_PLACES < column {
            F::LINK_PLACES
        } else {
            column
        }
    };

    /// A link of the session came up whose ends agreed on a request id of `bits`: every query begun
    /// from here on is asked under an id within it, whatever links it is asked of. What is asked
    /// beside them, a group or the session's own queryables, is asked under the id the get's row makes
    /// ([`request_of`]), which finds the get too.
    pub fn keep_requests_to(&mut self, bits: crate::wire_id::RequestIdBits) {
        self.requests.keep_to(bits);
    }

    /// The request id the get about to begin carries in place of its handle's, where a link keeps
    /// the session's requests narrow: 0 for a snapshot, which no request asks. Refused as a full
    /// table is once a query waits under every id of the size or an answer may still come under it to
    /// one that is over (`abandoned`), and where the session has no room to count those.
    #[cold]
    #[inline(never)]
    fn narrow_request(&mut self, kind: GetKind) -> Result<u16, RegisterError> {
        if kind != GetKind::Query {
            return Ok(0);
        }
        if !self.abandoned.lay::<P>(&self.keys, Self::LINK_PLACES) {
            return Err(RegisterError::TableFull);
        }
        let mut requests = self.requests;
        // A row begun before the session's requests were narrow is found by its handle's id.
        let given = requests.next(|id| {
            self.abandoned.holds(Self::LINK_PLACES, id)
                || self
                    .pending_get_where(|handle, row| {
                        RequestId::from(row.narrow()) == id || request_of(handle) == id
                    })
                    .is_some()
        });
        self.requests = requests;
        given.ok_or(RegisterError::TableFull)
    }

    /// The first pending get `is` picks.
    fn pending_get_where(
        &self,
        is: impl Fn(PendingGetHandle, &PendingGet<F, P>) -> bool,
    ) -> Option<PendingGetHandle> {
        let mut cursor = 0;
        while let Some((handle, row)) = self.next_kept_pending_get(&mut cursor) {
            if is(handle, row) {
                return Some(handle);
            }
        }
        None
    }

    /// The query whose legs carry the id `missed` makes ([`request_of`]), where no row is of that
    /// handle: one asked under a narrow id ([`Self::keep_requests_to`]). What the read of an answer
    /// asks once its id's own row does not stand, so an answer to a query asked under its handle's
    /// id looks no further than its row.
    #[cold]
    #[inline(never)]
    fn narrow_get_of(&self, missed: PendingGetHandle) -> Option<PendingGetHandle> {
        if !self.requests.is_narrow() {
            return None;
        }
        let request = request_of(missed);
        self.pending_get_where(|_, row| {
            row.narrow() != 0 && RequestId::from(row.narrow()) == request
        })
    }

    /// The request id the legs of the query `handle` names carry; `None` for a get that is no
    /// longer pending.
    pub fn request_carried(&self, handle: PendingGetHandle) -> Option<RequestId> {
        let row = self.kept_pending_get(handle)?;
        Some(match row.narrow() {
            0 => request_of(handle),
            narrow => RequestId::from(narrow),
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
        if let Some(row) = self.kept_pending_get(handle) {
            return Some((handle, row));
        }
        let handle = self.narrow_get_of(handle)?;
        Some((handle, self.kept_pending_get(handle)?))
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
    /// tables held: the one admission of an answer. Refused unless a Response is on a key the
    /// tables' gate takes (the refusal counted there, whatever get it names; a token is asked of no
    /// gate), the get is of that kind, stands, that face still owes it a Final (a reply after its
    /// face's Final, or from a face it never asked, is no answer of it) and its gate admits the
    /// reply; then its mode's consolidation holds it back, drops it as stale, or lets it through, with a call of the get's callback begun for the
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
    ) -> ReplyAdmitted<RowCall<PendingGet<F, P>>> {
        self.admit_reply_placed(handle, answers, at, (None, 0), reply, &mut None)
    }

    /// Take what an answer of the kind `answers` names that comes from the face at place `at` to the get
    /// `handle` names, and is not read yet, is handed or kept by, of at most `bytes` bytes with its key
    /// written out: the call of the get where none runs and none is waited for, else a place to wait in,
    /// each where `turn` says that no link of the session's line waits longer for it
    /// ([`crate::answer_line`]). Asked and taken in one hold, so no other answer comes between, and one
    /// read is never let go of for want of room ([`Self::admit_reply_placed`]). Where there is none for
    /// it, [`AnswerPlace::Full`], a call that runs is left to be told as it ends that something waits for
    /// it, as with a reply that waits, and what hands that ([`Self::take_waiting`]) tells the line.
    #[cfg(feature = "storage-profile")]
    pub fn place_answer(
        &mut self,
        handle: PendingGetHandle,
        answers: GetKind,
        at: usize,
        bytes: usize,
        turn: crate::answer_line::Turn,
    ) -> AnswerPlace<RowCall<PendingGet<F, P>>> {
        use crate::get_legs::LegColumn;
        let (lend, held) = (self.pending_gets_lend(), self.held_lend());
        let Some(row) =
            <F::GetPresence as Presence>::get_mut::<PendingGets<F, P>>(&mut self.pending_gets)
                .and_then(|gets| gets.get_mut_in(lend, handle))
        else {
            return match self.narrow_get_of(handle) {
                Some(get) if answers == GetKind::Query => {
                    self.place_answer(get, answers, at, bytes, turn)
                }
                _ => AnswerPlace::Unneeded,
            };
        };
        if !row.is_of(answers) || row.fate() != GetFate::Standing || !row.owed.owes(at) {
            return AnswerPlace::Unneeded;
        }
        let mut hold = self.held.lend(held, &self.keys);
        if !row.callback.leave() && !hold.waits(&row.held.get()) {
            if !turn.first_of_its {
                return AnswerPlace::Full;
            }
            return row.begin().map_or(AnswerPlace::Unneeded, |call| {
                AnswerPlace::Taken(Reserved::Call(call))
            });
        }
        if !turn.first_of_all {
            return AnswerPlace::Full;
        }
        hold.take_place(bytes).map_or(AnswerPlace::Full, |place| {
            AnswerPlace::Taken(Reserved::Place(place))
        })
    }

    /// The get the answers carrying the id `handle` was read off are of: the one of that handle, or the
    /// query asked under that id as a narrow one ([`Self::keep_requests_to`]).
    #[cfg(feature = "storage-profile")]
    pub fn get_of_answer(&self, handle: PendingGetHandle) -> Option<PendingGetHandle> {
        match self.kept_pending_get(handle) {
            Some(_) => Some(handle),
            None => self.narrow_get_of(handle),
        }
    }

    /// What there is for the answer to the get of the row `row` that the link of the face at `at` stopped
    /// before ([`crate::answer_line`]). A call of the get that runs is left to be told as it ends that
    /// something waits for it, as [`Self::place_answer`] leaves it.
    #[cfg(feature = "storage-profile")]
    #[cold]
    pub fn left_answer_has(
        &mut self,
        row: core::num::NonZeroU16,
        at: usize,
    ) -> crate::answer_line::Has {
        use crate::answer_line::Has;
        use crate::get_legs::LegColumn;
        let held = self.held_lend();
        let mut cursor = usize::from(row.get()).saturating_sub(1);
        let found = self.next_kept_pending_get(&mut cursor);
        let Some((_, get)) = found.filter(|(get, _)| get.to_bits().get() as u16 == row.get())
        else {
            return Has::Unneeded;
        };
        if get.fate() != GetFate::Standing || !get.owed.owes(at) {
            return Has::Unneeded;
        }
        let (runs, chain) = (get.callback.leave(), get.held.get());
        if runs || self.held.lend(held, &self.keys).waits(&chain) {
            Has::Busy
        } else {
            Has::Free
        }
    }

    /// Let go of `place`, whose answer was handed to no get.
    #[cfg(feature = "storage-profile")]
    pub fn let_go_place(&mut self, place: crate::reply_hold::ReplyPlace) {
        let held = self.held_lend();
        self.held.lend(held, &self.keys).let_go_place(place);
    }

    /// [`Self::admit_reply`] of a reply that came from `member`, the member of the group whose
    /// face is at place `at` that sent it, by the id its JOIN gave; `None` where the engine
    /// names none, and the tag of its node there, 0 for a link's peer. A get narrowed to one
    /// node (`Self::admit_answers_only_of`) takes only that member's replies.
    #[cfg(feature = "storage-profile")]
    pub fn admit_reply_from(
        &mut self,
        handle: PendingGetHandle,
        answers: GetKind,
        at: usize,
        from: (Option<&[u8]>, u64),
        reply: &crate::reply_sink::ReplyRef<'_>,
    ) -> ReplyAdmitted<RowCall<PendingGet<F, P>>> {
        self.admit_reply_placed(handle, answers, at, from, reply, &mut None)
    }

    /// [`Self::admit_reply_from`] of a reply that holds `taken`, where it does
    /// ([`Self::place_answer`]): handed in the call or kept in the place it holds. What it has no use for
    /// is left in `taken` for its holder: a call to end, a place to let go of ([`Self::let_go_place`]).
    #[cfg(feature = "storage-profile")]
    pub fn admit_reply_placed(
        &mut self,
        handle: PendingGetHandle,
        answers: GetKind,
        at: usize,
        (member, node): (Option<&[u8]>, u64),
        reply: &crate::reply_sink::ReplyRef<'_>,
        taken: &mut Option<Reserved<RowCall<PendingGet<F, P>>>>,
    ) -> ReplyAdmitted<RowCall<PendingGet<F, P>>> {
        use crate::get_legs::LegColumn;
        if answers == GetKind::Query && !reply.admitted_by(&mut self.key_gate) {
            return ReplyAdmitted::Dropped;
        }
        const {
            assert!(row_may_lie_in::<P>(ReplyCallback::<F>::READS_ROW_IN_PLACE), "a callback whose calls read its row in place, on another thread, needs its row out of every &mut of the tables: in the arena, on the lent policy");
        }
        let (lend, held) = (self.pending_gets_lend(), self.held_lend());
        let (tie, read_ms) = (self.consolidation_tie.get(), self.read_ms);
        let Some(row) =
            <F::GetPresence as Presence>::get_mut::<PendingGets<F, P>>(&mut self.pending_gets)
                .and_then(|gets| gets.get_mut_in(lend, handle))
        else {
            return match self.narrow_get_of(handle) {
                Some(get) if answers == GetKind::Query => {
                    self.admit_reply_placed(get, answers, at, (member, node), reply, taken)
                }
                _ => ReplyAdmitted::Dropped,
            };
        };
        if !row.is_of(answers)
            || row.fate() != GetFate::Standing
            || !row.owed.owes(at)
            || !row.answered_by(member)
        {
            return ReplyAdmitted::Dropped;
        }
        if !row.admits(reply) {
            return ReplyAdmitted::Refused;
        }
        row.answered();
        if F::PATIENCE_TICKS != 0 {
            row.hear_answer(read_ms);
        }
        let consolidated = crate::reply_hold::consolidate(
            row.mode.mode(),
            tie,
            &mut self.held.lend(held, &self.keys).of(row.held.get_mut()),
            reply,
            &mut |_| {},
        );
        match consolidated {
            crate::reply_hold::Consolidated::Forwarded
            | crate::reply_hold::Consolidated::Refused(_) => {
                // The calls of one get never overlap: a reply let through beside one waits for its
                // end, behind those that wait already ([`Self::take_waiting`]).
                let its = member
                    .zip(reply.sample_node())
                    .map(|(member, of)| crate::peer_target::names_node(of, member));
                let after_loss = row.passes_loss(at, node, its);
                if <F::Latch as RowLatch>::OTHER_THREADS {
                    let mut place = match taken.take() {
                        Some(Reserved::Call(call)) => {
                            row.hands_after_loss(after_loss);
                            return ReplyAdmitted::Passed(Some(call));
                        }
                        Some(Reserved::Place(place)) => Some(place),
                        None => None,
                    };
                    let runs = row.callback.leave();
                    let mut hold = self.held.lend(held, &self.keys);
                    let mut chain = row.held.get();
                    if runs || hold.waits(&chain) {
                        let kept = hold.queue(&mut chain, reply, after_loss, &mut place);
                        row.held.set(chain);
                        return match kept {
                            Ok(()) => ReplyAdmitted::Held,
                            Err(_) => {
                                row.cut(GetFate::Short);
                                ReplyAdmitted::Lost
                            }
                        };
                    }
                    *taken = place.map(Reserved::Place);
                }
                row.hands_after_loss(after_loss);
                ReplyAdmitted::Passed(row.begin())
            }
            crate::reply_hold::Consolidated::Held => ReplyAdmitted::Held,
            crate::reply_hold::Consolidated::Stale => ReplyAdmitted::Dropped,
        }
    }

    /// Whether the snapshot `handle` names was handed the token `told` names, on `key`, over another
    /// face than its own ([`Self::keep_told`]).
    #[cfg(all(feature = "storage-profile", feature = "liveliness-get"))]
    pub fn was_told(
        &mut self,
        handle: PendingGetHandle,
        key: &str,
        told: &crate::reply_hold::TokenTold<'_>,
    ) -> bool {
        let Some(row) = self.kept_pending_get(handle) else {
            return false;
        };
        let chain = row.held.get();
        let lend = self.held_lend();
        self.held.lend(lend, &self.keys).told(&chain, key, told)
    }

    /// Keep that the snapshot `handle` names was handed `reply`, the token `told` names, for the
    /// answers of the node's other links: until the get goes, or its row is wanted.
    #[cfg(all(feature = "storage-profile", feature = "liveliness-get"))]
    pub fn keep_told(
        &mut self,
        handle: PendingGetHandle,
        reply: &crate::reply_sink::ReplyRef<'_>,
        told: &crate::reply_hold::TokenTold<'_>,
    ) {
        let Some(row) = self.kept_pending_get(handle) else {
            return;
        };
        let mut chain = row.held.get();
        let lend = self.held_lend();
        self.held
            .lend(lend, &self.keys)
            .keep_told(&mut chain, reply, told);
        if let Some(row) = self.kept_pending_get(handle) {
            row.held.set(chain);
        }
    }

    /// An answer to the standing get `handle` names, of the kind `answers`, that came from the face at
    /// place `at`, and from `member` of a group there where the engine names one, was let go of before
    /// it could be read ([`IterationEvent::AnswerOverlong`](crate::driver_loop::IterationEvent)): the
    /// get is told a reply was lost at its end ([`GetFate::Short`]). A get that face owes nothing is
    /// told nothing of it.
    #[cfg(feature = "storage-profile")]
    pub fn lose_reply(
        &mut self,
        handle: PendingGetHandle,
        answers: GetKind,
        at: usize,
        member: Option<&[u8]>,
    ) {
        let get = self.get_answered(handle, answers, at, member);
        if let Some(row) = get.and_then(|get| self.kept_pending_get(get)) {
            row.cut(GetFate::Short);
        }
    }

    /// A part of an answer to the get `handle` names came at `now`, from where [`Self::lose_reply`]
    /// says, and is not its last ([`IterationEvent::AnswerComes`](crate::driver_loop::IterationEvent)):
    /// a get whose owner waits on its last answer waits on from it ([`Self::waits_on`]).
    #[cfg(feature = "storage-profile")]
    #[cold]
    #[inline(never)]
    pub fn hear_part(
        &mut self,
        handle: PendingGetHandle,
        answers: GetKind,
        at: usize,
        member: Option<&[u8]>,
        now: u64,
    ) {
        if F::PATIENCE_TICKS == 0 {
            return;
        }
        let get = self.get_answered(handle, answers, at, member);
        if let Some(row) = get.and_then(|get| self.kept_pending_get_mut(get)) {
            row.hear_answer(Self::ms_of(now));
        }
    }

    /// A part of a message that answers nothing came from the face at place `at`
    /// ([`IterationEvent::PartComes`](crate::driver_loop::IterationEvent)): an answer that face owes may
    /// lie behind it, so each get it owes one waits on, where its owner waits on its last answer
    /// ([`Self::waits_on`]).
    #[cfg(feature = "reply-loss-marks")]
    #[cold]
    #[inline(never)]
    pub fn part_ahead(&mut self, at: usize) {
        use crate::get_legs::LegColumn;
        let mut cursor = 0;
        while let Some((handle, row)) = self.next_kept_pending_get(&mut cursor) {
            if row.fate() == GetFate::Standing && row.owed.owes(at) {
                let row = self.kept_pending_get_mut(handle);
                if let Some(behind) = row.and_then(GetRow::behind_mut) {
                    behind.comes();
                }
            }
        }
    }

    /// Whether a standing get's owner counts its time from the last answer ([`Self::waits_on`]), so a
    /// part of one that came is to be told ([`Self::hear_part`]).
    #[cfg(feature = "reply-loss-marks")]
    #[cold]
    #[inline(never)]
    pub fn hears_parts(&self) -> bool {
        if F::PATIENCE_TICKS == 0 || self.next_get_deadline().is_none() {
            return false;
        }
        let mut cursor = 0;
        core::iter::from_fn(|| self.next_kept_pending_get(&mut cursor)).any(|(_, row)| {
            row.fate() == GetFate::Standing && row.owner.and_then(GetsOwner::patience_ms).is_some()
        })
    }

    /// The get an answer from the face at place `at`, and from `member` of a group there, is one to, by
    /// the `handle` it names, as an answer read whole finds it (`Self::admit_reply_placed`): none where that
    /// face owes it nothing.
    #[cfg(feature = "storage-profile")]
    fn get_answered(
        &self,
        handle: PendingGetHandle,
        answers: GetKind,
        at: usize,
        member: Option<&[u8]>,
    ) -> Option<PendingGetHandle> {
        use crate::get_legs::LegColumn;
        let get = self.get_of_answer(handle)?;
        let row = self.kept_pending_get(get)?;
        (row.is_of(answers) && row.owed.owes(at) && row.answered_by(member)).then_some(get)
    }

    /// Messages of the face at place `at`, of `member` of a group there where the engine names one,
    /// tagged `node` (0 for a link's peer, or where its group's as one is told of), were lost, and nothing
    /// says what they were
    /// ([`IterationEvent::AnswersMissed`](crate::driver_loop::IterationEvent)): every standing get
    /// that peer still owes an answer is told at its end that its answer may be cut
    /// ([`GetFate::Holed`]). One whose Final the peer said (`Self::end_member`), or that was asked
    /// before it came (`Self::owe_members`), is told nothing.
    #[cfg(feature = "storage-profile")]
    #[cold]
    #[inline(never)]
    pub fn miss_replies(&mut self, at: usize, member: Option<&[u8]>, node: u64) {
        let mut cursor = 0;
        while let Some((handle, row)) = self.next_kept_pending_get(&mut cursor) {
            if !row.owes_from(at, node) || !row.answered_by(member) {
                continue;
            }
            if let Some(row) = self.kept_pending_get_mut(handle) {
                row.lose_reply(at, node);
            }
        }
    }

    /// Begin a call of the get `handle` names, the tables held, whether or not it still stands:
    /// what the call is made with once they are let go, `None` when no live row is named. See
    /// [`Self::begin_entity`].
    pub fn begin_reply(&self, handle: PendingGetHandle) -> Option<RowCall<PendingGet<F, P>>> {
        const {
            assert!(row_may_lie_in::<P>(ReplyCallback::<F>::READS_ROW_IN_PLACE), "a callback whose calls read its row in place, on another thread, needs its row out of every &mut of the tables: in the arena, on the lent policy");
        }
        self.kept_pending_get(handle)?.begin()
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
        let lend = self.pending_gets_lend();
        #[cfg(feature = "storage-profile")]
        let held = self.held_lend();
        let entry = Self::get_entry(&mut self.pending_gets, lend, handle)?;
        Self::count_abandoned(entry.get()?, &mut self.abandoned, &[]);
        Self::retire_entry(
            entry,
            #[cfg(feature = "storage-profile")]
            self.held.lend(held, &self.keys),
            mark,
            |row| row,
        )
    }

    /// The live get `handle` names, found once in `gets`, the pending gets' table alone, so what
    /// the row's get holds back is let go of beside it.
    fn get_entry<'t>(
        gets: &'t mut PendingGetsKept<F, P>,
        lend: SlotsLend<PendingGet<F, P>, PENDING_GET_ROWS, P>,
        handle: PendingGetHandle,
    ) -> Option<Entry<'t, kind::PendingGet, PendingGet<F, P>>> {
        <F::GetPresence as Presence>::get_mut::<PendingGets<F, P>>(gets)?
            .lend(lend)
            .into_entry(handle)
    }

    /// The narrow id the get of `row` was asked under counted in `abandoned` for each link that owes
    /// it a Final still, but for those it waited for the room of (`unasked`): until the get is
    /// retired, in this hold, its row holds the id.
    #[inline]
    fn count_abandoned(
        row: &PendingGet<F, P>,
        abandoned: &mut abandoned::Abandoned,
        unasked: &[u64],
    ) {
        if row.narrow() != 0 {
            abandoned.count(Self::LINK_PLACES, row.narrow(), row.owed(), unasked);
        }
    }

    /// Retire the get of `entry`, `mark` run on its callback first, and let go of what its row
    /// still holds back in `held` ([`Self::cancel_get`]). What its links may still answer is counted
    /// before ([`Self::count_abandoned`]), and what `part` keeps of a row handed back now is handed
    /// back in its place.
    // Compiled into the take that found the row (`Self::take_get`), which looks it up once.
    #[inline]
    fn retire_entry<U>(
        mut entry: Entry<'_, kind::PendingGet, PendingGet<F, P>>,
        #[cfg(feature = "storage-profile")] mut held: crate::reply_hold::HeldView<'_, P>,
        mark: impl FnOnce(&ReplyCallback<F>),
        part: impl FnOnce(PendingGet<F, P>) -> U,
    ) -> Option<Removal<U>> {
        let row = entry.get()?;
        mark(&row.callback);
        // The row may stay pinned for a call that runs on; nothing reads its chain after this.
        #[cfg(feature = "storage-profile")]
        let mut chain = row.held.get();
        if !(row.callback.retire() || entry.pin()) {
            return None;
        }
        let removed = entry.remove_for(part);
        #[cfg(feature = "storage-profile")]
        held.let_go(&mut chain);
        removed
    }

    /// The one write of a standing get's debt, its column (`crate::get_legs::LegColumn`): `settle`
    /// says which change, and what is left of the get comes back. `None` where the change changed
    /// nothing: a handle that names no live get, a get that no longer stands (a loss alone takes
    /// its bit all the same), a leg not owed or owed already, a stray Final. A leg owed or taken
    /// back reads no end ([`LegEnded::Owed`]): the hold that asked or took back its legs reads it
    /// once ([`LegSettle::TakeBack`]), so no leg taken back while others are still to be asked ends
    /// the get, as zenoh-pico counts a query's Finals before it sends it
    /// (`vendor/zenoh-pico/src/net/primitives.c` @ `pq->_remaining_finals = (uint32_t)remaining_finals;`).
    /// A Final, a loss and the hold's read end the get once its column owes nothing: answered, or
    /// cut short where a peer it was to ask sends none ([`GetFate::cut_short`]).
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
        let Some(row) = self.kept_pending_get_mut(handle) else {
            // A Final's handle is read off the id it carries, which a query asked under a narrow
            // id does not make: every other change names its get by the get's own handle.
            return match settle {
                LegSettle::Final { at, .. } => match self.narrow_get_of(handle) {
                    Some(get) => self.settle_leg(get, settle),
                    None => {
                        if self.requests.is_narrow() {
                            let links = Self::LINK_PLACES;
                            self.abandoned.answered(links, request_of(handle), at);
                        }
                        None
                    }
                },
                _ => None,
            };
        };
        let stands = row.fate() == GetFate::Standing;
        let cut = match settle {
            LegSettle::Lost { .. } => Some(GetFate::Lost),
            #[cfg(feature = "session-multicast")]
            LegSettle::Left { .. } => Some(GetFate::Lost),
            LegSettle::TakeBack { cut, .. } => cut,
            _ => None,
        };
        // The face whose leg ends, and whether all it owes does.
        let (at, whole) = match settle {
            // A loss takes the face's bit whatever the get's end, so the face that takes the place
            // next is owed nothing of it.
            LegSettle::Lost { at } | LegSettle::Moved { at } => (Some(at), true),
            // So does what an ended get's links send or never were sent: what it owes as its row
            // goes is what may still come (`Self::retire_entry`).
            LegSettle::Final { at, member } if !stands && row.answered_by(member) => {
                (Some(at), false)
            }
            LegSettle::TakeBack { links, .. } if !stands => {
                row.owed.take_links(links);
                return None;
            }
            _ if !stands => return None,
            LegSettle::Owe { at, leg } => {
                row.owed.owe(at, leg)?;
                return Some(LegEnded::Owed);
            }
            LegSettle::OweLinks { links } => {
                row.owed.owe_links(links);
                return Some(LegEnded::Owed);
            }
            LegSettle::TakeBack { links, .. } => {
                row.owed.take_links(links);
                (None, true)
            }
            LegSettle::Final { at, member } if row.answered_by(member) => (Some(at), false),
            #[cfg(feature = "session-multicast")]
            LegSettle::Left { at, most } => {
                if !row.owed.at_most(at, most) {
                    return None;
                }
                (None, true)
            }
            LegSettle::Final { .. } => return None,
        };
        if at.is_some_and(|at| !row.owed.end(at, whole)) || !stands {
            return None;
        }
        // Read before the cut: a refusal said by this change is no room of the links it waits for.
        #[cfg(feature = "reply-loss-marks")]
        let room_came = row.room_came();
        if let Some(why) = cut {
            row.cut(why);
        }
        if !row.owed.is_empty() {
            #[cfg(feature = "reply-loss-marks")]
            if room_came {
                return Some(self.end_unasked(handle));
            }
            return Some(LegEnded::Owed);
        }
        #[cfg(all(feature = "session-multicast", feature = "reply-loss-marks"))]
        row.joins_losses();
        row.give_fate(row.over());
        row.until = EndedGets::number(ending);
        let of = (row.asked, row.heard);
        self.ending = EndedGets::with_one(ending);
        self.last_ended = Some(handle);
        self.hear_behind(of);
        Some(LegEnded::Over)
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

    /// [`Self::owe_leg`] of the group at place `at`, whose `members` that stand, by the tags of
    /// their nodes (`crate::multicast_dispatch::MulticastDispatcher::node_tag`), owe the get `finals` Finals between them. One that comes later was
    /// asked nothing and owes nothing.
    #[cfg(feature = "session-multicast")]
    pub fn owe_members(
        &mut self,
        handle: PendingGetHandle,
        at: usize,
        finals: u16,
        members: impl Iterator<Item = u64>,
    ) -> bool {
        use crate::get_legs::{LegColumn, LegOwes};
        let owed = self.owe_leg(handle, at, LegOwes::Members(finals));
        if let Some(row) = self.kept_pending_get_mut(handle).filter(|_| owed) {
            for node in members {
                let _ = row.owed.set_member(at, node, true);
            }
            // A token that answers a snapshot is admitted under no member's tag.
            #[cfg(feature = "reply-loss-marks")]
            if row.is_query() {
                row.owed.mark_losses(at);
            }
        }
        owed
    }

    /// The legs of the standing get `handle` names asked of every face whose bit `links` sets,
    /// one Final each, in one write: what its issue owes once the hold that begins it knows the
    /// faces it asks, before anything the hold sends can be answered. Whether the get stood.
    /// [`Self::settle_leg`]'s [`LegSettle::OweLinks`].
    pub fn owe_legs(&mut self, handle: PendingGetHandle, links: &[u64]) -> bool {
        self.settle_leg(handle, LegSettle::OweLinks { links })
            .is_some()
    }

    /// The standing get `handle` names, one whose links have room ([`GetRow::room_came`]), ends where it owes
    /// nothing but the legs of links it was not asked of: they stand in its row to its end, whose owner is
    /// told of each ([`TakenGet::unasked`]).
    #[cfg(feature = "reply-loss-marks")]
    #[cold]
    #[inline(never)]
    fn end_unasked(&mut self, handle: PendingGetHandle) -> LegEnded {
        use crate::get_legs::LegColumn;
        let links = self.unasked;
        let rests =
            (self.kept_pending_get(handle)).is_some_and(|row| !row.owed.owes_but(links.links()));
        if rests && self.end_standing(handle, GetRow::over) {
            LegEnded::Over
        } else {
            LegEnded::Owed
        }
    }

    /// The links with no room for a get that waits for some, but for those no such get owes any more.
    #[cfg(feature = "reply-loss-marks")]
    #[cold]
    #[inline(never)]
    pub fn unasked_links(&mut self) -> <F::GetLegs as crate::get_legs::LegColumn>::Links {
        use crate::get_legs::LegColumn;
        let mut gone = self.unasked;
        let mut cursor = 0;
        while let Some((_, row)) = self.next_kept_pending_get(&mut cursor) {
            if row.waits_for_room() {
                gone.take_links(row.owed.links());
            }
        }
        self.unasked.take_links(gone.links());
        self.unasked
    }

    /// The standing get `handle` names goes on for the links whose bit `left` sets, which had no room for
    /// its request: it owes their legs as if they were asked, so the loss of one is told to the gets that
    /// wait for it and to no other ([`Self::lose_face_legs`]), and ends with them owed once one of them has
    /// room ([`Self::links_have_room`]) and every other leg is over.
    ///
    /// Of a get that waits so, the leg of a link with no room is one it was not asked, whichever get found
    /// the link so. Where it was asked before that the leg is taken for one all the same, and the link is
    /// asked again; its Final to come is counted from here ([`abandoned`]), as nothing tells it from
    /// the others at the get's end, and what it is counted under is kept back till the link ends.
    #[cfg(feature = "reply-loss-marks")]
    #[cold]
    #[inline(never)]
    pub fn wait_for_room(&mut self, handle: PendingGetHandle, left: &[u64]) {
        use crate::get_legs::{first_bit_from, LegColumn};
        // Those another get found so before.
        let full = self.unasked_links();
        let full = full.links();
        let Some(row) = self.kept_pending_get(handle) else {
            return;
        };
        row.wait_for_room();
        self.unasked.owe_links(left);
        if !self.requests.is_narrow() {
            return;
        }
        let mut cursor = 0;
        while let Some((get, row)) = self.next_kept_pending_get(&mut cursor) {
            if !row.waits_for_room() || row.narrow() == 0 {
                continue;
            }
            // Of this get the links found full before, and of each other the ones found so now.
            let (of, but) = if get == handle {
                (full, left)
            } else {
                (left, full)
            };
            let (id, mut asked) = (row.narrow(), row.owed);
            asked.take_links(but);
            let mut from = 0;
            while let Some(at) = first_bit_from(of, from) {
                from = at.saturating_add(1);
                if asked.owes(at) {
                    self.abandoned.owes(Self::LINK_PLACES, id, at);
                }
            }
        }
    }

    /// The links whose bit `roomed` sets have room for what a get waited to ask them, so each standing get
    /// that waits for one of them ([`Self::wait_for_room`]) waits for none any more, a node not asked
    /// ([`GetFate::Unasked`]): it ends once the links it was asked of are done, and its owner asks the
    /// others again. One whose own such links all went waits for none of these.
    #[cfg(feature = "reply-loss-marks")]
    #[cold]
    #[inline(never)]
    pub fn links_have_room(&mut self, roomed: &[u64]) {
        use crate::get_legs::LegColumn;
        let mut cursor = 0;
        while let Some((handle, row)) = self.next_kept_pending_get(&mut cursor) {
            if row.fate() != GetFate::Standing
                || !row.waits_for_room()
                || !row.owed.owes_one_of(roomed)
            {
                continue;
            }
            row.cut(GetFate::Unasked);
            let _ = self.end_unasked(handle);
        }
    }

    /// A hold of the issue of the get `handle` names is done with its legs: what the faces whose
    /// bit `links` sets owe is taken back, their legs having gone out to nobody, a group's with the
    /// Final of each member it was asked of, and the get's end is read once, cut short where it goes
    /// on without a peer it was to ask (`cut`). What is left of the get, `None` for one that no
    /// longer stands. [`Self::settle_leg`]'s [`LegSettle::TakeBack`].
    pub fn settle_get_issue(
        &mut self,
        handle: PendingGetHandle,
        links: &[u64],
        cut: Option<GetFate>,
    ) -> Option<LegEnded> {
        self.settle_leg(handle, LegSettle::TakeBack { links, cut })
    }

    /// The request of a query that is over and whose row went while its issue ran (`begun`) went out to
    /// none of the faces whose bit `links` sets: no Final comes from them for the id it was asked
    /// under. Nothing for a get whose row stands, whose own legs say so ([`Self::settle_get_issue`]).
    #[cold]
    #[inline(never)]
    pub fn never_asked(&mut self, begun: GetBegun, links: &[u64]) {
        if !self.requests.is_narrow() || self.kept_pending_get(begun.handle).is_some() {
            return;
        }
        let mut at = 0;
        while let Some(link) = crate::get_legs::first_bit_from(links, at) {
            self.abandoned
                .answered(Self::LINK_PLACES, begun.asked, link);
            at = link.saturating_add(1);
        }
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

    /// Take, for the snapshot `handle` names, only the tokens on a key `key` meets: one asked of a group
    /// on a wider key than its own (`crate::group_ask::widened`). Whether it stood to be narrowed, and
    /// there was room for the key.
    #[cfg(all(feature = "liveliness-get", feature = "session-multicast"))]
    #[cold]
    pub fn admit_answers_only_on(&mut self, handle: PendingGetHandle, key: &str) -> bool {
        let Ok(kept) = KeyMaker::key(&self.keys, key) else {
            return false;
        };
        match self.kept_pending_get_mut(handle) {
            Some(row) if row.fate() == GetFate::Standing => {
                row.gate = Some(kept);
                true
            }
            _ => false,
        }
    }

    /// The session's own tokens answer the snapshot `handle` names beside its peers', as they do not
    /// one addressed to another node, and are to be handed from the row `from` of the table of
    /// entities on: from the first as the snapshot is asked, from past the last one handed at each
    /// step of the walk that hands them, and `None` once it handed them all, or for a session that holds
    /// none. Kept in the snapshot's row
    /// ([`GetRow::own_tokens_ahead`]), so two threads that hand them hand each token once.
    #[cfg(feature = "liveliness-get")]
    pub fn answer_by_own_tokens(&mut self, handle: PendingGetHandle, from: Option<usize>) {
        if let Some(row) = self.kept_pending_get_mut(handle) {
            row.hand_own_tokens_from(from);
        }
    }

    /// Leave the tokens the session knows that the snapshot `handle` names was yet to be handed to whoever
    /// ends the call of it that runs ([`Self::next_tokens_left`]), with the legs they are owed on: for its
    /// issue, which found no place for the next to wait in. The caller holds the tables since that place was
    /// refused, so the call it was refused for has not ended meanwhile.
    #[cfg(feature = "liveliness-get")]
    pub fn leave_tokens(&mut self, handle: PendingGetHandle) {
        if let Some(row) = self.kept_pending_get(handle) {
            row.leave_tokens(true);
        }
    }

    /// Begin the one call the tokens its peers' tables hold for the snapshot `handle` names are all
    /// handed in, so nobody else hands any meanwhile and the walk of them stands with its caller:
    /// [`AnswerPlace::Full`] where another thread's runs, to which they are left
    /// ([`Self::leave_tokens`]), as they are to one that is yet to hand what waited for its own.
    #[cfg(all(feature = "storage-profile", feature = "liveliness-get"))]
    pub fn begin_tokens(
        &mut self,
        handle: PendingGetHandle,
    ) -> AnswerPlace<RowCall<PendingGet<F, P>>> {
        let (lend, held) = (self.pending_gets_lend(), self.held_lend());
        let Some(row) =
            <F::GetPresence as Presence>::get_mut::<PendingGets<F, P>>(&mut self.pending_gets)
                .and_then(|gets| gets.get_mut_in(lend, handle))
                .filter(|row| row.fate() == GetFate::Standing)
        else {
            return AnswerPlace::Unneeded;
        };
        let runs = row.callback.leave();
        if runs || self.held.lend(held, &self.keys).waits(&row.held.get()) {
            row.leave_tokens(true);
            return AnswerPlace::Full;
        }
        row.begin().map_or(AnswerPlace::Unneeded, |call| {
            AnswerPlace::Taken(Reserved::Call(call))
        })
    }

    /// A snapshot whose issue left some of the tokens the session knows to be handed
    /// ([`Self::leave_tokens`]) and no call of which runs, with the id it is asked under; one that runs is
    /// told to look as it ends. Asked by
    /// the maker of a call whose end answers
    /// [`Finish::Again`](crate::row_callback::Finish::Again), once no reply waits ([`Self::take_waiting`]).
    #[cfg(all(feature = "storage-profile", feature = "liveliness-get"))]
    #[cold]
    pub fn next_tokens_left(&self) -> Option<(crate::wire_id::InterestId, PendingGetHandle)> {
        let mut cursor = 0;
        while let Some((handle, row)) = self.next_kept_pending_get(&mut cursor) {
            let left = row.tokens_left() && row.fate() == GetFate::Standing;
            // A call begun since the one they were left to ended is left them in its turn.
            if left && !row.callback.leave() {
                return Some((row.interest(), handle));
            }
        }
        None
    }

    /// Every one of the session's own tokens was handed to the snapshot `handle` names. Where its issue
    /// left tokens to be handed, the leg at place `at` they were owed on ends with them: what is left of the
    /// get then ([`Self::answer_leg`]). Else `None`, that leg being the issue's to give back.
    #[cfg(feature = "liveliness-get")]
    pub fn own_tokens_over(&mut self, handle: PendingGetHandle, at: usize) -> Option<LegEnded> {
        self.answer_by_own_tokens(handle, None);
        self.kept_pending_get(handle)
            .filter(|row| row.tokens_left())?;
        self.answer_leg(handle, at)
    }

    /// Every token the session knows for the snapshot `handle` names was handed to it. Where its issue left
    /// tokens to be handed ([`Self::next_tokens_left`]), the legs of the faces whose bits `links` sets end
    /// with them: what is left of the get then. Else `None`, those legs being the issue's to give back.
    #[cfg(feature = "liveliness-get")]
    pub fn left_tokens_over(
        &mut self,
        handle: PendingGetHandle,
        links: &[u64],
    ) -> Option<LegEnded> {
        self.kept_pending_get(handle)
            .filter(|row| row.tokens_left())?
            .leave_tokens(false);
        self.settle_get_issue(handle, links, None)
    }

    /// A Final of the get `handle` names came from the face at place `at`: one of its legs ends
    /// when that face owes it one ([`crate::get_legs::LegColumn::end`]), a group's member taking
    /// one from its group's count. What is left of the get, `None` for a stray Final: of a face the
    /// get was not asked of, or that owes it nothing more, or of a get no longer standing.
    /// [`Self::settle_leg`]'s [`LegSettle::Final`].
    pub fn answer_leg(&mut self, handle: PendingGetHandle, at: usize) -> Option<LegEnded> {
        self.settle_leg(handle, LegSettle::Final { at, member: None })
    }

    /// [`Self::answer_leg`] of a Final that came from `member`, the member of the group that sent
    /// it, as `Self::admit_reply_from` reads a reply's: a get narrowed to one node ends its leg on
    /// that member's Final alone, and a Final of another member is stray.
    pub fn answer_leg_from(
        &mut self,
        handle: PendingGetHandle,
        at: usize,
        member: Option<&[u8]>,
    ) -> Option<LegEnded> {
        self.settle_leg(handle, LegSettle::Final { at, member })
    }

    /// The node tagged `node` of the group at place `at` said its
    /// Final of the get `handle` names: what is lost of that member from now on is none of the get's
    /// ([`Self::miss_replies`]). Said ahead of the end of its leg ([`Self::answer_leg`]), which is not to
    /// be ended where this answers `false`: that member owed the get none, so its Final, one said twice
    /// or of a member that came after the get was asked, is stray and no other's.
    #[cfg(feature = "session-multicast")]
    pub fn end_member(&mut self, handle: PendingGetHandle, at: usize, node: u64) -> bool {
        use crate::get_legs::LegColumn;
        let get = match self.kept_pending_get(handle) {
            Some(_) => Some(handle),
            None => self.narrow_get_of(handle),
        };
        get.and_then(|get| self.kept_pending_get_mut(get))
            .is_none_or(|row| row.owed.set_member(at, node, false) != Some(false))
    }

    /// The node of the group at place `at` whose records are handed under the tag `sender` began again, or,
    /// where it `may_go_on`, may have, or opened its transport anew at another address: a snapshot asked
    /// of it before is asked of it once more ([`Self::next_asked_again`]) and goes on owed, whether one
    /// does. A query is not, as a queryable would answer it twice: the node owes it nothing but where it
    /// may go on ([`Self::member_left`]).
    #[cfg(feature = "session-multicast")]
    #[cold]
    pub fn member_began_anew(&mut self, at: usize, node: u64, may_go_on: bool) -> bool {
        use crate::get_legs::LegColumn;
        let (mut cursor, mut asks) = (0, false);
        while let Some((handle, _)) = self.next_kept_pending_get(&mut cursor) {
            let again = (self.kept_pending_get_mut(handle))
                .is_some_and(|row| row.stands_as_snapshot() && row.owed.came_again(at, node));
            if !again && !may_go_on {
                let _ = self.end_member(handle, at, node);
            }
            asks |= again;
        }
        asks
    }

    /// The next snapshot at or after `cursor` that a member of the group at place `at` owed its answer to
    /// as it came again, and that the group owes yet: what the group is asked for once more, by the same
    /// Interest. The cursor moves past it.
    #[cfg(all(feature = "session-multicast", feature = "liveliness-get"))]
    #[cold]
    pub fn next_asked_again(&self, at: usize, cursor: &mut usize) -> Option<&PendingGet<F, P>> {
        use crate::get_legs::LegColumn;
        while let Some((_, row)) = self.next_kept_pending_get(cursor) {
            if row.stands_as_snapshot() && row.owed.asks_again(at) {
                return Some(row);
            }
        }
        None
    }

    /// Whether the node tagged `node` of the group at place `at` owes the snapshot `handle` names no
    /// answer though it is asked for one more ([`Self::next_asked_again`]): what it says of it then it said
    /// before, or was not asked.
    #[cfg(all(feature = "session-multicast", feature = "liveliness-get"))]
    pub fn said_already(&self, handle: PendingGetHandle, at: usize, node: u64) -> bool {
        use crate::get_legs::LegColumn;
        self.kept_pending_get(handle).is_some_and(|row| {
            row.owed.asks_again(at) && row.owed.member_owes(at, node) == Some(false)
        })
    }

    /// The node tagged `node` of the group at place `at` left it, and says no Final there, or is in a life
    /// that was asked nothing: whoever has its tag from here on owes none of the gets asked before. What the
    /// group owes them without it is [`Self::end_left`]'s.
    #[cfg(feature = "session-multicast")]
    pub fn member_left(&mut self, at: usize, node: u64) {
        let mut cursor = 0;
        while let Some((handle, _)) = self.next_kept_pending_get(&mut cursor) {
            let _ = self.end_member(handle, at, node);
        }
    }

    /// A member of the group at place `at` left it: each standing get goes on without what it owed, cut
    /// short as by a link lost ([`Self::lose_face_legs`]). `owing` counts the nodes that stand in the
    /// group and owe a get, handed whether the node of a tag and an id owes it nothing, and a
    /// get is owed no more Finals than that. The bound is read off who stands, so it is the same
    /// however many left since the last, in whichever order, and one that said its Final takes no
    /// other's with it.
    ///
    /// A node past those a get tells apart (`crate::get_legs::LegColumn::member_owes`) counts as
    /// owing while it stands, so one that left there, others there having answered, may be waited for
    /// until the get's deadline.
    #[cfg(feature = "session-multicast")]
    #[cold]
    #[inline(never)]
    pub fn end_left(&mut self, at: usize, owing: impl Fn(&dyn Fn(u64, &[u8]) -> bool) -> usize) {
        use crate::get_legs::LegColumn;
        let mut cursor = 0;
        while let Some((handle, row)) = self.next_kept_pending_get(&mut cursor) {
            if row.fate() != GetFate::Standing || !row.owed.owes(at) {
                continue;
            }
            let most = owing(&|tag, node| row.owes_member(at, tag, node) == Some(false));
            let most = u16::try_from(most).unwrap_or(u16::MAX);
            let _ = self.settle_leg(handle, LegSettle::Left { at, most });
        }
    }

    /// The face at place `at` lost its link and sends no Final now: each standing get it owes
    /// ends what it owed ([`crate::get_legs::LegColumn::end`]: a link's one leg, a group's own
    /// count), the last ending a get answered, and no get keeps its bit, standing or ended
    /// ([`LegSettle::Lost`]). One that ended and is not taken yet is told of that beside its end.
    pub fn lose_face_legs(&mut self, at: usize) {
        self.abandoned.link_ended(Self::LINK_PLACES, at);
        let mut cursor = 0;
        while let Some((handle, row)) = self.next_kept_pending_get(&mut cursor) {
            #[cfg(feature = "reply-loss-marks")]
            {
                use crate::get_legs::LegColumn;
                if row.fate() != GetFate::Standing && row.owed.owes(at) {
                    row.is_short_of(ShortOf::CUT);
                }
            }
            #[cfg(not(feature = "reply-loss-marks"))]
            let _ = row;
            let _ = self.settle_leg(handle, LegSettle::Lost { at });
        }
        #[cfg(feature = "reply-loss-marks")]
        {
            use crate::get_legs::LegColumn;
            let _ = self.unasked.end(at, true);
        }
    }

    /// Each get that stands ends closed, its row left for the close's walk
    /// ([`GetsPicked::Each`]) and named by no claim: asked before the links go, whose ends would
    /// else be why it ended.
    pub fn close_gets(&mut self) {
        let mut cursor = 0;
        while let Some((handle, _)) = self.next_kept_pending_get(&mut cursor) {
            if let Some(row) = self.kept_pending_get_mut(handle) {
                if row.give_fate(GetFate::Closed) {
                    row.until = u64::MAX;
                }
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
    // The row that named the last answer is read first, as a peer answers a snapshot in one run of
    // tokens and its Final, so the gets beside it are walked once for a run and not once a token.
    // Out of line: each reader of a snapshot's answer, its declaration, its Final and its lent
    // answer, inlined the lookup.
    #[cfg(feature = "liveliness-get")]
    #[inline(never)]
    pub fn snapshot_get(&self, id: crate::wire_id::InterestId) -> Option<PendingGetHandle> {
        let named = |(_, row): &(PendingGetHandle, &PendingGet<F, P>)| {
            row.is_of(GetKind::Snapshot) && row.interest == id
        };
        let mut last = usize::from(self.snapshot_at.get());
        let (handle, _) = self
            .next_kept_pending_get(&mut last)
            .filter(named)
            .or_else(|| self.kept_pending_get_rows().find(named))?;
        // A place is below `slot_map::MAX_SLOTS`, a `u16`.
        self.snapshot_at.set(handle.place() as u16);
        Some(handle)
    }

    /// The standing get `handle` names timed out, whatever its legs still owe: it takes no reply
    /// from here on, and its callback is owed a timeout after what it held. Whether it stood.
    pub fn time_out_get(&mut self, handle: PendingGetHandle) -> bool {
        self.end_standing(handle, |_| GetFate::TimedOut)
    }

    /// End the standing get `handle` names as `over` reads of its row, whatever its legs still owe:
    /// whether it stood.
    fn end_standing(
        &mut self,
        handle: PendingGetHandle,
        over: impl FnOnce(&PendingGet<F, P>) -> GetFate,
    ) -> bool {
        let ending = self.ending;
        let Some(row) = self.kept_pending_get_mut(handle) else {
            return false;
        };
        if row.fate() != GetFate::Standing {
            return false;
        }
        #[cfg(all(feature = "session-multicast", feature = "reply-loss-marks"))]
        row.joins_losses();
        row.give_fate(over(row));
        row.until = EndedGets::number(ending);
        let of = (row.asked, row.heard);
        self.ending = EndedGets::with_one(ending);
        self.last_ended = Some(handle);
        self.hear_behind(of);
        true
    }

    /// The millisecond of `now`, never the 0 that is none.
    fn ms_of(now: u64) -> u32 {
        (now.checked_div(F::PATIENCE_TICKS).unwrap_or(0) as u32).max(1)
    }

    /// The standing get of `row` is due at `now`: the instant it is over at instead, where its owner
    /// waits as long on every answer (`GetsOwner::of_column`) and one came since. An answer for a get
    /// asked before it is one for it too, as a link brings the answers in the order they were asked.
    /// Where none came, it waits as long once more for one that may lie behind something else
    /// (`AnswersBehind`).
    pub fn waits_on(&self, row: &PendingGet<F, P>, now: u64) -> Option<u64> {
        self.waits_again(row, now).map(|(until, _)| until)
    }

    /// [`Self::waits_on`], and what the row keeps of the waits it was given then.
    fn waits_again(
        &self,
        row: &PendingGet<F, P>,
        now: u64,
    ) -> Option<(u64, get_row::AnswersBehind)> {
        if F::PATIENCE_TICKS == 0 {
            return None;
        }
        let mut left = 0;
        let patience = row.owner?.patience_ms()?;
        let mut cursor = 0;
        while let Some((_, other)) = self.next_kept_pending_get(&mut cursor) {
            let before = row.asked.wrapping_sub(other.asked) as i16 >= 0;
            if before && other.heard != 0 && other.fate() == GetFate::Standing {
                // An answer read past `now` came as late as one read at it.
                let age = Self::ms_of(now).wrapping_sub(other.heard) as i32;
                left = left.max(patience.saturating_sub(age.max(0) as u32));
            }
        }
        let (left, behind) = match left {
            0 => (patience, row.owner?.behind()?.waits_on()?),
            left => (left, row.owner?.behind()?.answered_ahead()),
        };
        let until = now.checked_add(u64::from(left).saturating_mul(F::PATIENCE_TICKS))?;
        Some((until, behind))
    }

    /// A get that is over, the `asked`th, had its last answer at `heard`: those asked after it
    /// waited behind that.
    fn hear_behind(&mut self, (asked, heard): (u16, u32)) {
        // None was asked after the last one asked.
        if F::PATIENCE_TICKS == 0 || heard == 0 || asked == self.gets_asked {
            return;
        }
        let mut cursor = 0;
        while let Some((handle, row)) = self.next_kept_pending_get(&mut cursor) {
            let later = row.heard == 0 || heard.wrapping_sub(row.heard) as i32 > 0;
            if later && row.asked.wrapping_sub(asked) as i16 > 0 {
                if let Some(row) = self.kept_pending_get_mut(handle) {
                    row.heard = heard;
                }
            }
        }
    }

    /// Take the gets that ended since the last claim, for the caller to hand out once it lets go of
    /// the tables ([`Self::take_get`]): called by every hold that may have ended one, so a claim
    /// holds what its own hold ended. `None` where none ended. No row is read: each get that ends
    /// keeps the number of the claim it ended under, and the gets that end after this are of the next.
    #[inline(always)]
    pub fn take_ended_gets(&mut self) -> Option<EndedGets> {
        if self.ending & EndedGets::COUNT == 0 {
            return None;
        }
        self.claim_ended_gets()
    }

    /// [`Self::take_ended_gets`] where a get ended.
    // Out of line: every hold that may end a get takes its ends through this one body.
    #[inline(never)]
    fn claim_ended_gets(&mut self) -> Option<EndedGets> {
        let claim = self.ending;
        self.ending = (claim | EndedGets::COUNT).wrapping_add(1);
        let one = if claim & EndedGets::COUNT == 1 {
            self.last_ended
        } else {
            None
        };
        core::num::NonZeroU32::new(claim).map(|word| EndedGets { word, one })
    }

    /// Leave the gets that ended since the last claim to the thread that takes what was left
    /// ([`Self::take_left_gets`]), whichever it is: for a hold whose thread hands out none itself.
    /// Whether any was left.
    pub fn leave_ended_gets(&mut self) -> bool {
        let Some(claim) = self.take_ended_gets() else {
            return false;
        };
        self.renumber_ended(EndedGets::number(claim.word.get()), ENDED_LEFT)
    }

    /// Take every get left ([`Self::leave_ended_gets`]) that no thread took yet, as
    /// [`Self::take_ended_gets`] takes those a hold ended.
    pub fn take_left_gets(&mut self) -> Option<EndedGets> {
        if self.renumber_ended(ENDED_LEFT, EndedGets::number(self.ending)) {
            // A claim of more than one: its walk reads the whole table.
            self.ending |= EndedGets::COUNT;
        }
        self.take_ended_gets()
    }

    /// Take the replies one get's running call was waited for by ([`Self::admit_reply`]), that call
    /// over: with the call begun to hand them, so what comes meanwhile waits for it in turn. `None`
    /// where none waits, or none whose get has no call running. The gets are served by turns, one reply
    /// each, from the one after the get served last (round robin): of `n` gets whose replies wait, none
    /// waits for more than `n - 1` calls of the others', however many replies one is brought. Asked by the
    /// maker of a call whose end answers [`Finish::Again`](crate::row_callback::Finish::Again), till it
    /// answers `None`.
    #[cfg(feature = "storage-profile")]
    #[cold]
    #[inline(never)]
    pub fn take_waiting(&mut self) -> Option<WaitingReplies<F, P>> {
        if !<F::Latch as RowLatch>::OTHER_THREADS {
            return None;
        }
        let lend = self.held_lend();
        let from = self.held.served_to();
        let (mut cursor, mut again) = (from, false);
        loop {
            let Some((handle, row)) = self.next_kept_pending_get(&mut cursor) else {
                if again {
                    return None;
                }
                (cursor, again) = (0, true);
                continue;
            };
            if again && cursor > from {
                return None;
            }
            let mut chain = row.held.get();
            if row.callback.running() {
                continue;
            }
            let held = {
                let mut hold = self.held.lend(lend, &self.keys);
                if !hold.waits(&chain) {
                    continue;
                }
                hold.lend_waiting(&mut chain)
            };
            self.held.serve_to(cursor);
            let row = self.kept_pending_get(handle)?;
            row.held.set(chain);
            // Each reply that waited says so of itself.
            row.hands_after_loss(crate::reply_sink::LostBefore::Nothing);
            let call = row.begin()?;
            return Some(WaitingReplies { handle, held, call });
        }
    }

    /// What the queries of `owner` have of the answer of the face at place `at`, or of the member of a
    /// group there tagged `node` (0 for a link's peer)
    /// ([`FaceHeard`]). Where a call holds it up, that call's end answers
    /// [`Finish::Again`](crate::row_callback::Finish::Again), so its maker walks what waited
    /// ([`Self::take_waiting`]) and the owner may ask again after. A get that ended but was not taken
    /// yet has its end to come, which its owner is told: a face that owed it when it ended owes it still.
    #[cfg(feature = "reply-loss-marks")]
    #[cold]
    #[inline(never)]
    pub fn heard_of_face(&mut self, owner: GetsOwner, at: usize, node: u64) -> FaceHeard {
        let lend = self.held_lend();
        let (mut cursor, mut heard) = (0, FaceHeard::Whole);
        while let Some((_, row)) = self.next_kept_pending_get(&mut cursor) {
            if row.owner != Some(owner) || !row.is_query() {
                continue;
            }
            // One that ended keeps who owed it until its end is told.
            if row.owes_from(at, node) {
                return FaceHeard::InPart;
            }
            if row.fate() != GetFate::Standing {
                heard = heard.max(FaceHeard::Untold);
                continue;
            }
            if row.lacks_some() {
                heard = FaceHeard::Holed;
            }
            if <F::Latch as RowLatch>::OTHER_THREADS && heard < FaceHeard::BehindACall {
                let (runs, chain) = (row.callback.leave(), row.held.get());
                if runs || self.held.lend(lend, &self.keys).waits(&chain) {
                    heard = FaceHeard::BehindACall;
                }
            }
        }
        heard
    }

    /// Whether the query `handle` names is one of a subscriber's column, which reads what each face
    /// answered apart ([`Self::heard_of_face`]).
    pub fn is_columns_query(&self, handle: PendingGetHandle) -> bool {
        let row = (self.kept_pending_get(handle))
            .or_else(|| self.kept_pending_get(self.narrow_get_of(handle)?));
        row.is_some_and(|row| row.is_query() && row.owner.is_some_and(GetsOwner::asks_again))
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

    /// How many replies the consolidating gets could not hold back, for want of room.
    #[cfg(feature = "storage-profile")]
    pub fn held_refused(&self) -> u32 {
        u32::from(self.held.refused())
    }

    /// Time out every standing get whose deadline is at or before `now`, whatever its legs still
    /// owe ([`Self::time_out_get`]), but for one that waits on ([`Self::waits_on`]), and settle the gets' due time on the earliest deadline of a
    /// get that still stands, in one walk of the table. No walk while the due time is ahead of
    /// `now`: no get is due then, and as a lower bound the due time is still a true one.
    pub fn time_out_gets(&mut self, now: u64) {
        if F::PATIENCE_TICKS != 0 {
            self.read_ms = Self::ms_of(now);
        }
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
            if deadline > now {
                self.lower_get_due(deadline);
            } else if let Some((until, behind)) = self.waits_again(row, now) {
                if let Some(row) = self.kept_pending_get_mut(handle) {
                    row.until = until;
                    if let Some(kept) = row.behind_mut() {
                        *kept = behind;
                    }
                }
                self.lower_get_due(until);
            } else {
                self.time_out_get(handle);
            }
        }
    }

    /// Take the deadline of the standing get `handle` names, so no sweep times it out
    /// ([`Self::time_out_gets`]) until it is given one back ([`Self::give_deadline`]): for an issue
    /// that waits to send its request, and ends by that deadline itself. `u64::MAX` of one that has
    /// none, and `None` of a get that stands no more.
    #[cold]
    pub fn take_deadline(&mut self, handle: PendingGetHandle) -> Option<u64> {
        let row = self.kept_pending_get_mut(handle)?;
        if row.fate() != GetFate::Standing {
            return None;
        }
        Some(core::mem::replace(&mut row.until, u64::MAX))
    }

    /// Give the standing get `handle` names the deadline taken of it ([`Self::take_deadline`]), which
    /// may have passed: the next sweep times it out then. Whether it stood; one that ended keeps the
    /// number of its end.
    #[cold]
    pub fn give_deadline(&mut self, handle: PendingGetHandle, deadline: u64) -> bool {
        let row = self.kept_pending_get_mut(handle);
        let Some(row) = row.filter(|row| row.fate() == GetFate::Standing) else {
            return false;
        };
        row.until = deadline;
        self.lower_get_due(deadline);
        true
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
                && admits(row.stated.origin.get(), local)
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
            admits(row.stated.origin.get(), local) && keyexpr_intersects(text(&row.key.key), key)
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
    /// the walk read one, and matched otherwise (`Self::walk_rows`). A verdict's reach takes one
    /// matching listener a pin, the first owed its filter's status (`Self::owed_status`),
    /// recorded as told as it is taken. One pin of the one table serves them all, as zenoh-pico's
    /// one trigger of its subscriptions takes the kind as data
    /// (`vendor/zenoh-pico/src/session/subscription.c` @
    /// `z_result_t _z_trigger_subscriptions_impl(_z_session_t *zn, _z_subscriber_kind_t sub_kind`).
    /// `begin` answers none for a row it passes. Whether the pin reached the table's end; `false`
    /// when `calls` had no room for a row reached, where `reach` is left so that the next pin
    /// begins with that row, or when a verdict found a second listener owed. The calls are what the record
    /// is handed to once the tables are let go: a row declared after this pin is not among them,
    /// and a row undeclared after it keeps its slot until its call here has ended. A walk that stops
    /// at a full room is fenced there, at the last entity id the tables handed out, and its later
    /// pins pass every row declared since: the walk reaches the rows its first pin saw, as
    /// zenoh-pico's delivery reaches the subscriptions it took under its lock
    /// (`vendor/zenoh-pico/src/session/subscription.c` @ `_z_subscription_get_infos`), at any count
    /// of rows and any room. End each call with [`RowCall::end`]; when it was the last call of a row
    /// undeclared meanwhile, let the row go with [`Self::release_entity_over`].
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
        // Read once and written once, whichever way the pin ends: the place is behind the reach's
        // kind, which would else be asked again for each part of it.
        let mut at = reach.place().map_or(PinPlace::START, |place| *place);
        let whole = loop {
            let place = at.next;
            let Some((_, row)) = self.next_entity(&mut at.next) else {
                break reach.whole();
            };
            // The reach is asked of a row past the fence too: it moves a planned walk on.
            if !reach.reaches(self, &mut at.next, row, &rows) || row.id > at.fence {
                continue;
            }
            if calls.room_left() == 0 {
                at.stop_at(place, self.next_entity.given);
                break false;
            }
            if let Some(call) = begin(&row.callback) {
                let kept = calls.put(call).is_ok();
                debug_assert!(kept, "room for the call was found before it began");
            }
        };
        if let Some(place) = reach.place() {
            *place = at;
        }
        whole
    }

    /// The call `begin` begins on the one row `fan`, a peer's message no pin was made for, reaches, where
    /// the key gate asks nothing of it: what [`Self::pin`] makes for such a message, with no room for
    /// calls. With it the place of that row, from which [`Self::next_entity`] finds it again while the
    /// rows stand. The plan of its key, where one was read in this hold of the tables
    /// ([`Self::read_plan`]), names that row with no walk, and a message with none is walked until it
    /// reaches a second ([`PinnedFanOut::alone`]). `None` for every other message, whose calls the pin
    /// finds, and where that row does not hear it or begins no call.
    pub fn begin_alone<C>(
        &self,
        fan: &mut PinnedFanOut<'_>,
        begin: impl FnOnce(&SubscriberCallback<F>) -> Option<C>,
    ) -> Option<(usize, C)> {
        const {
            assert!(row_may_lie_in::<P>(SubscriberCallback::<F>::READS_ROW_IN_PLACE), "a callback whose calls read its row in place, on another thread, needs its row out of every &mut of the tables: in the arena, on the lent policy");
        }
        if !self.key_gate_open() {
            return None;
        }
        let planned = if <P::PlanPresence as Presence>::KEPT {
            fan.planned.as_ref()
        } else {
            None
        };
        let (place, row) = if let Some(read) = planned {
            let read = <KeyPlans as Presence>::read(read);
            debug_assert_eq!(read.at, self.plan_count(), "read in this hold");
            let place = read.rows.only()?;
            let (_, row) = self.next_entity(&mut { place })?;
            if !fan.reach.hears(fan.face, row) {
                return None;
            }
            (place, row)
        } else {
            let mut next = 0;
            fan.alone(core::iter::from_fn(|| {
                let (handle, row) = self.next_entity(&mut next)?;
                Some((handle.place(), row))
            }))?
        };
        Some((place, begin(&row.callback)?))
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
                Some(self.walk_rows(fan.key.text(), &mut fan.planned, &mut fan.place.next))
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
    /// reach a row. A refused one reaches none.
    fn fan_admitted(&mut self, fan: &mut PinnedFanOut<'_>) -> bool {
        if fan.ungated {
            fan.ungated = false;
            if matches!(
                admit_from_peer(&mut self.key_gate, fan.key.text(), fan.class),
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
    ///
    /// `next`, the place the walk looks for its next row from, is moved on to the next row the plan
    /// names. A walk of the rows it names goes from each to the next ([`PlannedRows::go_on`]), so
    /// it passes no other row, and a walk with no plan is asked nothing for it.
    fn walk_rows(
        &self,
        key: &str,
        read: &mut Option<Planned>,
        next: &mut usize,
    ) -> WalkRows<P::PlanPresence> {
        if <P::PlanPresence as Presence>::KEPT {
            if let Some(held) = read.as_mut() {
                let planned = self.planned(key, *<KeyPlans as Presence>::read(held));
                if let Some(again) = <KeyPlans as Presence>::record(planned) {
                    *held = again;
                }
                if let Some(rows) = <P::PlanPresence as Presence>::record(planned.rows) {
                    planned.rows.go_on(next);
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
        let mut key = AskedKey::new(key);
        let mut rows = PlannedRows::EMPTY;
        for (handle, row) in self.entity_rows() {
            if pattern_meets(row, &mut key) {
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
        let mut cursor = 0;
        let walk = self.walk_rows(key, &mut read, &mut cursor);
        let mut key = AskedKey::new(key);
        // The rows reached are found before any is handed the message; a row of another kind is
        // handed no sample (`SubscriberRows::sink_at`).
        let mut handed_rows = PlannedRows::EMPTY;
        while let Some((handle, row)) = self.next_entity(&mut cursor) {
            let place = handle.place();
            if walk.meets(&mut cursor, row, &mut key)
                && row_hears(row.stated.origin.get(), row.links, heard)
            {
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
        let mut fan = PinnedFanOut::local(key);
        self.entity_rows()
            .any(|(_, row)| fan_reaches(&mut fan, row))
    }

    /// Hold `rows`, the rows a plan names for a message on `key`, to the rows of the one table of
    /// entities whose patterns meet the key ([`pattern_meets`]): a plan that differs is one a
    /// write of a row reached without its door.
    #[cfg(debug_assertions)]
    fn hold_to_walk(&self, key: &str, rows: &PlannedRows) {
        let mut asked = AskedKey::new(key);
        for (handle, row) in self.entity_rows() {
            debug_assert_eq!(
                rows.contains(handle.place()),
                pattern_meets(row, &mut asked),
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

    /// Let go of the entity `row` names, undeclared while a call of it ran, once an undeclaration
    /// that joined it ([`RowGone::joined`]) reads no call of it running: its callback, to drop
    /// where no lock is held. `None` for a row no slot holds retired, and a table that holds no
    /// entity.
    pub fn release_entity(&mut self, row: DeclaredRow) -> Option<TakenRow<F>> {
        row.table.listener()?;
        self.release_retired(SubscriberHandle::from_bits(row.row)?)
    }

    /// The work of [`Self::release_entity`] and [`Self::release_entity_over`], on the row `handle`
    /// names.
    // Out of line: the row moves out of its slot in this one body, however it was named.
    #[inline(never)]
    fn release_retired(&mut self, handle: SubscriberHandle) -> Option<TakenRow<F>> {
        let mut entities = self.subscribers_mut();
        match entities.release(handle) {
            Some(row) => Some(TakenRow::of_listener(row.into_callback().into_callback())),
            // A row the close kept, or one whose retraction is owed, holds a pin past this one: its
            // callback goes, the row stays.
            None if Self::ROWS_OUTLIVE => Self::close_kept(entities, handle),
            None => None,
        }
    }

    /// Whether a row of the one table of entities may outlive its callback ([`Listener::Closed`]).
    const ROWS_OUTLIVE: bool = <<F::Told as told::ToldState>::Outlived as OutlivedKind>::HELD;

    /// Take the callback out of the row `handle` names, one held past its calls, for its key
    /// ([`Going::Closed`]) or its retraction, and whose last call ended: the callback, to drop where no lock is held,
    /// the row left in its slot with its key. `None` for a row a call of which still runs, which
    /// the call's end takes it from, one taken already, and a handle of no retired row.
    fn close_kept(
        mut entities: SubscribersMut<'_, F, P>,
        handle: SubscriberHandle,
    ) -> Option<TakenRow<F>> {
        let row = entities.retired_mut(handle)?;
        // A call reads the callback where it lies, so it is taken only once none runs.
        if row.callback.running() || row.callback.closed() {
            return None;
        }
        row.callback.close().map(TakenRow::of_listener)
    }

    /// Let go of the entity whose row lies over `at`, undeclared while a call of it ran with no
    /// undeclaration waiting, once that call, its last, ended ([`crate::row_callback::Finish::Last`]):
    /// its callback, to drop where no lock is held. The row is found by where it lies, the one
    /// thing a call keeps of it, so no walk of the table looks for it. `None` for an address no
    /// retired row of the one table of entities covers.
    pub fn release_entity_over(&mut self, at: core::ptr::NonNull<u8>) -> Option<TakenRow<F>> {
        let entities = self.subscribers_mut();
        let handle = entities.retired_handle_over(at.as_ptr().cast_const())?;
        self.release_retired(handle)
    }

    // ---- the tables, to read ---------------------------------------------------------------

    /// What the tables' set lends the table of the key expression declarations: its rows in the
    /// set's [`SessionTableRows`] on the lent and the region policies, nothing where the table keeps
    /// them itself.
    #[allow(clippy::type_complexity)] // An alias of it would be a type that keeps the rows.
    fn keyexprs_lend(
        &self,
    ) -> SlotsLend<
        KeyDeclarationRow<P::Key>,
        { caps::MAX_DECLARED_KEYEXPRS },
        P,
        KeyexprHead<P::KeyLen>,
    > {
        P::lend_field::<SessionTableRows<F, P>, _>(
            self.rows,
            core::mem::offset_of!(SessionTableRows<F, P>, keyexprs),
        )
    }

    /// What the tables' set lends the one table of entities ([`Self::keyexprs_lend`]).
    fn subscribers_lend(&self) -> SlotsLend<Subscriber<F, P>, SUBSCRIBER_ROWS, P> {
        P::lend_field::<SessionTableRows<F, P>, _>(
            self.rows,
            core::mem::offset_of!(SessionTableRows<F, P>, subscribers),
        )
    }

    /// What the tables' set lends the write filters' table ([`Self::keyexprs_lend`]).
    fn write_filters_lend(&self) -> SlotsLend<WriteFilterRow<P::Key>, FILTER_ROWS, P> {
        P::lend_field::<SessionTableRows<F, P>, _>(
            self.rows,
            core::mem::offset_of!(SessionTableRows<F, P>, write_filters),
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
        P::lend_field(
            self.rows,
            core::mem::offset_of!(SessionTableRows<F, P>, held),
        )
    }

    /// What the tables' set lends the pending gets' table ([`Self::keyexprs_lend`]).
    fn pending_gets_lend(&self) -> SlotsLend<PendingGet<F, P>, PENDING_GET_ROWS, P> {
        P::lend_field::<SessionTableRows<F, P>, SlotRows<PendingGet<F, P>, PENDING_GET_ROWS>>(
            self.rows,
            core::mem::offset_of!(SessionTableRows<F, P>, pending_gets),
        )
    }

    /// The key expression declarations.
    pub fn keyexprs(&self) -> KeyexprsRef<'_, P> {
        self.keyexprs.lend_ref(self.keyexprs_lend())
    }

    /// The key expression declaration `handle` names, read by its head in one call
    /// ([`SlotMap::head_in`]).
    pub fn keyexpr(&self, handle: KeyexprHandle) -> Option<KeyexprRow<'_, P::Key, P::KeyLen>> {
        let head = self.keyexprs.head_in(self.keyexprs_lend(), handle)?;
        Some(KeyexprRow::by_head(head))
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
    pub fn next_entity(&self, cursor: &mut usize) -> Option<(SubscriberHandle, &Subscriber<F, P>)> {
        #[cfg(test)]
        plans::WALKED.with(|count| count.set(count.get() + 1));
        self.subscribers
            .next_from_in(self.subscribers_lend(), cursor)
    }

    /// Every key expression declaration, in the table's order, each step one call
    /// ([`SlotMap::iter_in`]).
    fn keyexpr_rows(
        &self,
    ) -> impl Iterator<Item = (KeyexprHandle, KeyexprRow<'_, P::Key, P::KeyLen>)> + '_ {
        self.keyexprs
            .iter_headed_in(self.keyexprs_lend())
            .map(KeyexprRow::of)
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

    /// What the one declaration that answers for the queryables on `key` says, told the peer whose
    /// link is `to`: `None` where none it may be told of meets the key, and otherwise whether it is
    /// complete, as one that is complete and includes the whole key makes it
    /// (`zenoh/src/net/routing/dispatcher/queries.rs` @ `other_ke.includes(self_ke)`).
    #[cfg(all(
        feature = "storage-profile",
        feature = "interest-answer",
        feature = "keyexpr-includes"
    ))]
    pub fn aggregated_queryable(&self, key: &str, to: FaceLink) -> Option<bool> {
        let mut stands = None;
        any_queryable::<F, P, _>(self.subscribers(), |queryable| {
            if queryable.origin.allows_remote()
                && queryable.links.admits(to)
                && crate::keyexpr_match::keyexpr_intersects(queryable.pattern, key)
            {
                let complete = queryable.complete
                    && crate::keyexpr_canon::keyexpr_includes_as_canon(queryable.pattern, key);
                stands = Some(stands == Some(true) || complete);
            }
            stands == Some(true)
        });
        stands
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
        let own = crate::wireexpr_resolve::OwnSpace::of_keyexprs(self.keyexprs.lend_ref(keyexprs));
        #[cfg(feature = "shared-key-ids")]
        let own = own.with_shared(self.shared_key_ids.as_ref());
        (own, OwnQueriesMut(self.subscribers.lend(entities)))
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
        let own = crate::wireexpr_resolve::OwnSpace::of_keyexprs(self.keyexprs.lend_ref(keyexprs));
        #[cfg(feature = "shared-key-ids")]
        let own = own.with_shared(self.shared_key_ids.as_ref());
        (
            own,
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
    // In line: a declaration of a running session reads it of the row it just wrote.
    #[inline(always)]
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

    /// Which of the write filters these tables keep a peer's declaration of `kind` on `key` meets:
    /// a subscriber a publisher's filter, a queryable a querier's, each by intersection,
    /// which every rule a filter counts the peers' declarations by implies (equality, inclusion).
    /// A declaration that meets none moves no filter's verdict and none of its listeners. A token
    /// is no filter's kind, and is read as meeting them, since what reads it is not a filter.
    ///
    /// A declaration can only open a filter, so one a peer makes now answers each filter it opens
    /// (`WriteFilterRow::opened_by`) with no row of a peer's walked, and leaves every other what it
    /// kept: `opens` is the count the peers' answer is kept under ([`PeerDeclarations::written`]),
    /// which the caller moves the count to where a filter is met, and `None` keeps none and tells no
    /// filter met from another.
    pub fn write_filters_meet(
        &self,
        kind: crate::declare::remote::DeclKind,
        key: &str,
        opens: Option<NonZeroU64>,
    ) -> crate::declare::remote::Meeting {
        use crate::declare::remote::{DeclKind, Meeting};
        let Some(table) = self.write_filters_table() else {
            return Meeting::NONE;
        };
        let mut met = Meeting::NONE;
        let mut read = 0_usize;
        table.any_in(self.write_filters_lend(), |row| {
            let meets = match (kind, row.plane) {
                (DeclKind::Subscriber, Plane::Subscribers)
                | (DeclKind::Queryable, Plane::Queryables { .. }) => row.meets(key),
                (DeclKind::Token, _) => {
                    met = Meeting::SOME;
                    return true;
                }
                _ => false,
            };
            // Every filter is asked where one opened keeps its answer, and the first met ends the
            // walk where none does.
            match opens {
                Some(at) => {
                    if meets {
                        met = if met.met() {
                            Meeting::SOME
                        } else {
                            Meeting::alone(read)
                        };
                        row.gained(key, at);
                    }
                    read = read.saturating_add(1);
                    false
                }
                None => {
                    if meets {
                        met = Meeting::SOME;
                    }
                    meets
                }
            }
        });
        // The count moves where a filter is met, and only there: the filters the key does not meet are
        // told apart where it met one alone.
        if let (Some(at), Some(alone), true) = (opens, met.nth(), read > 1) {
            self.each_filter_from_first(|nth, row| {
                if nth != alone {
                    row.stands(at);
                }
            });
        }
        met
    }

    /// A peer's declaration on `key` went, whose row keeps the filters it met (`met`), read as these
    /// filters stand ([`Self::filter_moves`]): a retraction can only shut a filter, so the one it met
    /// alone is shut where it alone had opened it, and every other keeps its answer, under
    /// `written`, the count the caller moves to. A key that met several leaves each to ask the peers.
    pub fn write_filters_lost(
        &self,
        key: &str,
        met: crate::declare::remote::Meeting,
        written: Option<NonZeroU64>,
    ) {
        let (Some(at), Some(alone)) = (written, met.nth()) else {
            return;
        };
        self.each_filter_from_first(|nth, row| {
            if nth == alone {
                row.lost(key, at);
            } else {
                row.stands(at);
            }
        });
    }

    /// Every write filter asks the peers again: what it kept of their answers was read of rows they no
    /// longer hold so.
    pub fn write_filters_unread(&self) {
        self.each_filter_from_first(|_, row| row.verdict.set(PeersAnswer::Unread));
    }

    /// `each` of every write filter, with how many stand before it.
    #[inline(always)]
    fn each_filter_from_first(&self, mut each: impl FnMut(usize, &WriteFilterRow<P::Key>)) {
        let Some(table) = self.write_filters_table() else {
            return;
        };
        let mut nth = 0_usize;
        table.any_in(self.write_filters_lend(), |row| {
            each(nth, row);
            nth = nth.saturating_add(1);
            false
        });
    }

    /// Whether `asks` holds of a write filter.
    fn any_filter(&self, asks: impl FnMut(&WriteFilterRow<P::Key>) -> bool) -> bool {
        self.write_filters_table()
            .is_some_and(|table| table.any_in(self.write_filters_lend(), asks))
    }

    /// How many times the write filters were declared or undeclared, and a declaration held back for
    /// a peer's match: under one count a key's answer of [`Self::write_filters_meet`], and of
    /// whether it reaches a held-back one, stands.
    pub fn filter_moves(&self) -> crate::declare::remote::FilterMoves {
        self.filter_moves
    }

    /// Whether no write filter stands, read off the table's count: a row let go of that still
    /// holds its slot counts as one that stands.
    pub fn keeps_no_write_filter(&self) -> bool {
        self.write_filters_table()
            .is_none_or(|filters| filters.is_empty())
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
    #[cfg(any(feature = "liveliness-get", feature = "declare-relay"))]
    pub fn kept_pending_get_rows(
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

// SAFETY: of a policy whose sequences are empty at all zero bytes (`ZeroSeqs`) and whose key handle
// is `ZeroEmpty` (the region's `LentKeys`, whose zero is no arena): the ids are counts of ids handed out, the generation floor of zero is the
// first, a zero expression id is minted as 1 and none is minted again, the shared key ids of zero
// are none (`ZeroOption`) and no peer is said to hold them, the declarations' rules of zero are each policy's
// first value, upstream's, or no byte where the build fixes it (`KeyexprRules`,
// `own_key::DeclareRules`),
// the request id, the epochs and the filters' moves are counts, the gets' due time of zero is none; the key gate of zero
// is the open one; no room is laid to count abandoned ids in (`Abandoned`), and the column of the links
// with no room names none (`LegColumn`); the handle the rows are published to tells no one at zero (`RowsPublished`); the match memory and the held replies are `ZeroEmpty` of such a policy; every
// table is a `SlotMap` of it (`ZeroEmpty`) or, absent, no bytes (`Presence` is sealed to the two);
// the plane bounds, the subscribers' bounds and the gets' bounds of zero are none. Nothing drops a
// value, every sequence holding none.
unsafe impl<F: RowCallbacks, P: crate::bounded::ZeroSeqs> ZeroEmpty for SessionTables<F, P> where
    P::Keys: ZeroEmpty
{
}

/// The lines a description holds for one [`SessionTables`], at most: the set's handle, where its
/// policy's sets lend by one, one for each of its four tables and one for its held replies; and its
/// one key arena handle.
pub const SESSION_TABLE_LINES: usize = 6;

/// The rows of a [`SessionTables`]: each table's [`SlotRows`] at the build's bound of it, none of a
/// kind the build keeps none of, what names, as a type, the rows the set's handle lends the tables
/// ([`Storage::Lend`]).
// Each table's rows are written out here and nowhere else: a name for them would be a second type that
// keeps the rows.
#[allow(clippy::type_complexity)]
pub struct SessionTableRows<F: RowCallbacks, P: Storage = Region> {
    keyexprs: SlotRows<
        KeyDeclarationRow<<P as Storage>::Key>,
        { caps::MAX_DECLARED_KEYEXPRS },
        KeyexprHead<<P as Storage>::KeyLen>,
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
unsafe impl<F: RowCallbacks, P: Storage> ZeroEmpty for SessionTableRows<F, P> {}

impl TableRows {
    /// The counts the lines of the tables' description are lent ([`SessionTables::places`]) but
    /// the one table of entities', whose rows are of the kinds the tables keep
    /// ([`SessionTables::row_counts`]).
    pub const fn counts(&self) -> RowCounts {
        RowCounts::NONE
            .with(RowCount::Keyexprs, self.keyexprs)
            .with(RowCount::Subscribers, self.subscribers)
            .with(RowCount::WriteFilters, self.write_filters())
            .with(RowCount::PendingGets, self.pending_gets)
            .with(RowCount::HeldReplies, self.table_replies())
    }

    /// The rows of the held replies' own table, of the replies the session may hold: those past them
    /// take no memory until they are held ([`HELD_ROWS`](crate::reply_hold::HELD_ROWS)).
    const fn table_replies(&self) -> usize {
        #[cfg(feature = "storage-profile")]
        if self.held_replies > crate::reply_hold::HELD_ROWS {
            return crate::reply_hold::HELD_ROWS;
        }
        self.held_replies
    }
}

impl<F: RowCallbacks, P: Described> SessionTables<F, P> {
    /// The description of tables at `at`: the set's handle where its policy's sets lend by one, a
    /// line for the slots of each table the build keeps and one for the held replies, each lent
    /// the count of [`TableRows`] that holds it, and the tables' handle to the key arena: what a
    /// plan walks to lend a session its tables ([`lend_region`](crate::key_arena::lend_region)),
    /// and a region's open at the build's bounds
    /// ([`write_laid_out`](crate::bounded::write_laid_out)).
    pub const fn places(at: usize) -> RegionLines<SESSION_TABLE_LINES> {
        // The tables a declaration takes a row of may lie beside one another; a get's lies alone, its
        // first row beside the first of the replies held for it.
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
            .seq(
                <Keyexprs<P>>::place(at.wrapping_add(core::mem::offset_of!(Self, keyexprs)))
                    .counted(RowCount::Keyexprs)
                    .of_slots(SlotsLie::Beside),
            )
            .seq(
                <Subscribers<F, P>>::place(
                    at.wrapping_add(core::mem::offset_of!(Self, subscribers)),
                )
                .counted(subscriber_rows)
                .of_slots(SlotsLie::Beside),
            );
        if <F::FilterPresence as Presence>::KEPT {
            lines = lines.seq(
                <WriteFilters<P>>::place(
                    at.wrapping_add(core::mem::offset_of!(Self, write_filters)),
                )
                .counted(RowCount::WriteFilters)
                .of_slots(SlotsLie::Beside),
            );
        }
        if <F::GetPresence as Presence>::KEPT {
            lines = lines.seq(
                <PendingGets<F, P>>::place(
                    at.wrapping_add(core::mem::offset_of!(Self, pending_gets)),
                )
                .counted(RowCount::PendingGets)
                .of_slots(SlotsLie::Down),
            );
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
        O: OutlivedKind,
        Lt: RowLatch,
        Rows: RowLayout,
    > SubscriberRowsView
    for SlotsRef<
        'a,
        kind::Subscriber,
        SubscriberRow<Key, Latched<Listener<S, L, T, Q, M, O>, Lt>>,
        Rows,
    >
{
    fn any_row<F: FnMut(RowRef<'_>) -> bool>(&self, mut f: F) -> bool {
        self.iter().any(|(_, row)| {
            row.callback.samples().is_some()
                && f(RowRef {
                    pattern: text(&row.key.key),
                    facts: row.key.facts,
                    origin: row.stated.origin.get(),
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
        O: OutlivedKind,
        Lt: RowLatch,
        Rows: RowLayout,
    > SubscriberRowsView
    for SlotsMut<
        'a,
        kind::Subscriber,
        SubscriberRow<Key, Latched<Listener<S, L, T, Q, M, O>, Lt>>,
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
        O: OutlivedKind,
        Lt: RowLatch,
        Rows: RowLayout,
    > SubscriberRows
    for SlotsMut<
        'a,
        kind::Subscriber,
        SubscriberRow<Key, Latched<Listener<S, L, T, Q, M, O>, Lt>>,
        Rows,
    >
{
    type Sink = S;
    type RowId = SubscriberHandle;

    fn each_row_mut<F: FnMut(usize, RowRef<'_>, SubscriberHandle, RowAccess<'_, S>)>(
        &mut self,
        mut f: F,
    ) {
        if Latched::<Listener<S, L, T, Q, M, O>, Lt>::READS_ROW_IN_PLACE {
            for (place, handle, row) in self.read().live_handles() {
                if let Some(callback) = row.callback.samples() {
                    let found = RowRef {
                        pattern: text(&row.key.key),
                        facts: row.key.facts,
                        origin: row.stated.origin.get(),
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
                    facts: row.key.facts,
                    origin: row.stated.origin.get(),
                    links: row.links,
                };
                if let Some(callback) = row.callback.samples_mut() {
                    f(place, found, handle, RowAccess::Held(callback));
                }
            }
        }
    }

    fn sink_at(&mut self, position: usize) -> Option<(SubscriberHandle, RowAccess<'_, S>)> {
        if Latched::<Listener<S, L, T, Q, M, O>, Lt>::READS_ROW_IN_PLACE {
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
        let own = crate::wireexpr_resolve::OwnSpace::of_keyexprs(self.keyexprs());
        #[cfg(feature = "shared-key-ids")]
        let own = own.with_shared(self.key_ids_beside());
        Some(own)
    }

    #[cfg(all(feature = "shared-key-ids", feature = "storage-profile"))]
    fn key_ids_beside(&self) -> Option<&crate::shared_key_ids::KeyIds> {
        self.shared_key_ids()
    }

    fn declared_keys(&self) -> crate::key_gate::DeclaredKeys<'static> {
        self.key_gate.declared_keys()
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
                f(
                    u64::from(row.id),
                    text(&row.key.key),
                    row.stated.origin.get(),
                );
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
                && f(
                    u64::from(row.id),
                    text(&row.key.key),
                    row.stated.origin.get(),
                )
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
    /// The key, whose facts a row the walk matches it against asks for: a walk of the rows a plan
    /// names reads none of them.
    key: AskedKey<'k>,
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
    /// Refused by the key gate: the message reaches no row.
    reaches_none: bool,
    /// The link of the face a peer's message or token came over, which a row hears it through
    /// only when its links admit it ([`RowLinks::admits`]); unnamed until it is said
    /// ([`Self::through`]).
    face: FaceLink,
    /// Where the walk stands between its pins.
    place: PinPlace,
}

/// Where a walk of the one table of entities stands between its pins: what a pin begins from, and
/// what the next is left. A message's fan and a peer's query keep one, by the same rule.
#[derive(Clone, Copy)]
pub(crate) struct PinPlace {
    /// The place the next row is looked for from: the one after the row pinned last.
    next: usize,
    /// The last entity id a row the walk reaches holds, set where a pin first stopped at a full
    /// room, or by the walk of the session's own token: a row declared since holds a later one.
    /// `EntityId::MAX`, which passes no row, until then.
    fence: EntityId,
}

impl PinPlace {
    /// Of a walk no pin was made for: from the table's first row, no row past it.
    pub(crate) const START: Self = Self {
        next: 0,
        fence: EntityId::MAX,
    };

    /// A pin that had no room for the row at `place` stopped there: the next begins with that row,
    /// and the walk is fenced at `given`, the last entity id a row it reaches may hold, where it is
    /// not fenced yet.
    fn stop_at(&mut self, place: usize, given: EntityId) {
        self.next = place;
        if self.fence == EntityId::MAX {
            self.fence = given;
        }
    }
}

/// The calls of the rows one message or one peer token reaches, pinned in one hold of the tables
/// ([`SessionTables::pin_subscribers`]), in the table's order: room for a chunk of them, a walk
/// past it pinned again from where it stopped once the chunk's calls were made.
///
/// A fixed array the delivery holds in its own frame while it makes the calls with the tables let
/// go of, so it takes no heap; its cost is stack: [`PINNED_ROWS`] calls and a length. A call is a
/// row's address, of whatever kind the row is (8 rows, 80 bytes on a 64-bit target): the
/// delivery reads the kind off the row. A callback that puts on its
/// own session from inside the call holds a second one in a frame above the first: the put's own
/// pin of the subscribers it reaches.
pub type PinnedSubscribers<F> = PinnedRoom<RowCall<SubscriberCallback<F>>>;

/// The most calls one pin takes: a walk that reaches more stops there and is pinned again, fenced
/// at that first stop ([`SessionTables::pin`]), so the room in the frame of every delivery holds a
/// chunk of rows and not every row of a kind.
const PIN_CHUNK: usize = 8;

/// Room for the calls of one pin in the one table of entities: a chunk of the subscribers a
/// message reaches, the liveliness subscribers a token reaches, or the queryables a query reaches
/// (a query's pin, [`SessionTables::pin`], fills the same room), and no more than the most rows of
/// one kind the tables hold.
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
        if most > PIN_CHUNK {
            most = PIN_CHUNK;
        }
        most
    },
>;

/// The most rows one pin takes in the one table of entities, the room of a pin ([`PinnedRoom`]):
/// what one pin takes at once ([`PinnedSubscribers`]).
pub const PINNED_ROWS: usize = PinnedRoom::<()>::ROWS;

/// Whether a peer token on `key` reaches the liveliness subscriber `row`: a row whose pattern
/// intersects the key, and, of a historical token, only one that asked for history. Whether the
/// row is a liveliness subscriber's is its callback's to say.
fn token_reaches<Key: KeyBacking, Cb>(
    row: &SubscriberRow<Key, Cb>,
    key: &str,
    historical: bool,
) -> bool {
    (!historical || row.stated.history) && keyexpr_intersects(text(&row.key.key), key)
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
    /// Whether the walk on `key` reaches `row`, the row just before `next`, by its
    /// pattern: named by the key's plan, as every row its walk is given is, or matched against the
    /// key ([`pattern_meets`]). `next`, the place the walk looks for its next row from, is moved on
    /// to the next row the plan names.
    fn meets<Key: KeyBacking, S, L, T, Q, M, O: OutlivedKind, Lt>(
        &self,
        next: &mut usize,
        row: &KindsRow<Key, S, L, T, Q, M, O, Lt>,
        key: &mut AskedKey<'_>,
    ) -> bool {
        match self {
            Self::Named(rows) => {
                Pr::read(rows).go_on(next);
                true
            }
            Self::Matched => pattern_meets(row, key),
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

/// Whether the pattern of `row`, a row whose calls are handed a message, a token or a query, meets
/// `key`: a row of any other kind meets no key. The three kinds match by one rule,
/// as a key no matcher takes (one with an empty chunk, or deeper than the matcher's bound) meets no
/// pattern of any of them. What a plan of the key holds for the row, whoever named the key and from
/// whichever face.
fn pattern_meets<Key: KeyBacking, S, L, T, Q, M, O: OutlivedKind, Lt>(
    row: &KindsRow<Key, S, L, T, Q, M, O, Lt>,
    key: &mut AskedKey<'_>,
) -> bool {
    matches!(
        row.callback.kind().facts().record,
        KindRecord::Sample | KindRecord::Token | KindRecord::Query
    ) && meets(row, key)
}

/// Whether the pattern of `row`, whatever its kind, meets `key`.
fn meets<Key: KeyBacking, Cb>(row: &SubscriberRow<Key, Cb>, key: &mut AskedKey<'_>) -> bool {
    keyexpr_intersects_asked(text(&row.key.key), row.key.facts, key)
}

/// The kind of row a [`PinnedFanOut`] reaches: the subscribers, for a message, or the liveliness
/// subscribers, for a peer token.
#[derive(Clone, Copy, Debug)]
enum FanReach {
    /// A message: `remote` when it is a peer's, not the session's own, which reads which origins
    /// of the rows admit it.
    Samples {
        remote: bool,
        /// The face its other copy was told through ([`PinnedFanOut::told_through`]).
        #[cfg(feature = "group-link-once")]
        told: Option<FaceLink>,
    },
    /// A peer token, `historical` when it answers a CURRENT interest, which reaches only the rows
    /// that asked for history.
    Tokens {
        historical: bool,
        /// Which of the rows it reaches are told ([`PinnedFanOut::told_to`]).
        #[cfg(feature = "session-multicast")]
        to: crate::declare::remote::Audience,
        /// The last entity id handed out as the token came ([`PinnedFanOut::came_after`]).
        #[cfg(wz_keeps_unmet)]
        given: EntityId,
        /// What the token came over.
        #[cfg(feature = "link-sets")]
        over: TokenOver,
        /// The other holders of the token's key ([`PinnedFanOut::beside`]), or the other links the
        /// token goes over ([`PinnedFanOut::along`]).
        #[cfg(any(feature = "liveliness-by-key", feature = "link-sets"))]
        beside: crate::link_restriction::KeyHolders,
    },
}

/// What a token told to the liveliness subscribers came over, by which a row limited to a set of
/// links hears it.
#[cfg(feature = "link-sets")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TokenOver {
    /// The fan's one face: a row an other holder reaches is told nothing.
    Face,
    /// None: the token is the session's own ([`PinnedFanOut::own`]).
    Own,
    /// The fan's face and the other links beside it ([`PinnedFanOut::along`]): a row either
    /// reaches is told.
    Links,
}

impl FanReach {
    /// Whether `row`, whose pattern meets the key, takes a record of this reach that came over the
    /// face of `face`: a row of the kind the record is handed to ([`handed`]) that hears it by
    /// what the row alone decides, its locality and its links of a message, its links and its
    /// asking for history of a token.
    fn hears<Key: KeyBacking, S, L, T, Q, M, O: OutlivedKind, Lt>(
        self,
        face: FaceLink,
        row: &KindsRow<Key, S, L, T, Q, M, O, Lt>,
    ) -> bool {
        match self {
            Self::Samples {
                remote,
                #[cfg(feature = "group-link-once")]
                told,
            } => {
                let hears = |face| {
                    row_hears(
                        row.stated.origin.get(),
                        row.links,
                        HeardFrom::remote_through(remote, face),
                    )
                };
                let through = handed(row, KindRecord::Sample) && hears(face);
                #[cfg(feature = "group-link-once")]
                let through = through && !told.is_some_and(hears);
                through
            }
            Self::Tokens {
                historical,
                #[cfg(feature = "session-multicast")]
                to,
                #[cfg(wz_keeps_unmet)]
                given,
                #[cfg(feature = "link-sets")]
                over,
                #[cfg(any(feature = "liveliness-by-key", feature = "link-sets"))]
                beside,
            } => {
                let through = row.links.admits(face);
                #[cfg(any(feature = "liveliness-by-key", feature = "link-sets"))]
                let beside = beside.reach(row.links);
                #[cfg(feature = "link-sets")]
                let through = match over {
                    TokenOver::Links => through || beside,
                    TokenOver::Own => !beside,
                    TokenOver::Face => through && !beside,
                };
                #[cfg(all(feature = "liveliness-by-key", not(feature = "link-sets")))]
                let through = through && !beside;
                let live = !historical;
                #[cfg(wz_keeps_unmet)]
                let live = live && row.id <= given;
                #[cfg(feature = "session-multicast")]
                let through = through && to.hears(row.id, row.stated.history);
                handed(row, KindRecord::Token) && through && (row.stated.history || live)
            }
        }
    }
}

/// A row of the one table of entities, over its kinds' callbacks and the latch of their form.
type KindsRow<Key, S, L, T, Q, M, O, Lt> =
    SubscriberRow<Key, Latched<Listener<S, L, T, Q, M, O>, Lt>>;

/// The one row a record reaches with its place, where it reaches one alone ([`PinnedFanOut::alone`]).
type RowAlone<'r, Key, S, L, T, Q, M, O, Lt> =
    Option<(usize, &'r KindsRow<Key, S, L, T, Q, M, O, Lt>)>;

/// Whether `row` is of a kind whose calls are handed `record` ([`KindFacts::record`]). Each
/// reach asks it in the arm that names its record, not once before the walk: a record read ahead
/// of the walk is a loop invariant the walk would be compiled again for, once per record.
fn handed<Key: KeyBacking, S, L, T, Q, M, O: OutlivedKind, Lt>(
    row: &KindsRow<Key, S, L, T, Q, M, O, Lt>,
    record: KindRecord,
) -> bool {
    row.callback.kind().facts().record == record
}

/// Whether `fan` reaches `row`: a row that takes its record by what the row alone decides
/// ([`FanReach::hears`]) and whose pattern meets its key ([`meets`]).
fn fan_reaches<Key: KeyBacking, S, L, T, Q, M, O: OutlivedKind, Lt>(
    fan: &mut PinnedFanOut<'_>,
    row: &KindsRow<Key, S, L, T, Q, M, O, Lt>,
) -> bool {
    fan.reach.hears(fan.face, row) && meets(row, &mut fan.key)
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
        /// Whether this pin took a listener.
        taken: bool,
        /// Whether it found another owed after the one it took, for the next pin.
        more: bool,
    },
}

impl PinReach<'_, '_> {
    /// Where the walk stands. `None` for a verdict's, which looks from the table's first row at every
    /// pin and passes none, so a listener owed again while its call ran is found once it ended.
    fn place(&mut self) -> Option<&mut PinPlace> {
        match self {
            Self::Fan(fan) => Some(&mut fan.place),
            #[cfg(all(feature = "request-query", feature = "storage-profile"))]
            Self::Query(query) => Some(query.place()),
            Self::Verdict { .. } => None,
        }
    }

    /// Whether a pin that walked to the table's end leaves nothing to pin: a verdict's that found
    /// a second listener owed is pinned again for it.
    fn whole(&self) -> bool {
        !matches!(self, Self::Verdict { more: true, .. })
    }

    /// Whether the walk reaches `row` of the table of `tables`: a fan's a row that takes
    /// its record by what the row alone decides ([`FanReach::hears`]) and whose pattern meets the
    /// key as `rows` reads it ([`WalkRows::meets`]); a query's a queryable by the rule of every
    /// fan-out of a peer's query; a verdict's the first listener owed a status and no row after
    /// it, the status recorded as told as the listener is taken, as its call is told it. A planned
    /// fan's walk is given the rows its plan names alone, and moves `next`, the place it looks for
    /// its next row from, on to the next of them.
    // Out of line: inlined, the walk's loop is compiled again for each kind of reach, its kind
    // being the same at every row.
    #[inline(never)]
    fn reaches<F: RowCallbacks, P: Storage>(
        &mut self,
        tables: &SessionTables<F, P>,
        next: &mut usize,
        row: &Subscriber<F, P>,
        rows: &WalkRows<P::PlanPresence>,
    ) -> bool {
        // The rows' one match is asked after the kinds' own rules, once for all of them: an arm of
        // its own in each kind is the match compiled again.
        let key = match self {
            Self::Fan(fan) => {
                if let WalkRows::Named(rows) = rows {
                    <P::PlanPresence as Presence>::read(rows).go_on(next);
                    return fan.reach.hears(fan.face, row);
                }
                if !fan.reach.hears(fan.face, row) {
                    return false;
                }
                &mut fan.key
            }
            #[cfg(all(feature = "request-query", feature = "storage-profile"))]
            Self::Query(query) => {
                if !handed(row, KindRecord::Query) || !query.heard_by(queryable_ref(row)) {
                    return false;
                }
                query.key()
            }
            Self::Verdict { now, taken, more } => {
                let Some((listener, owed)) = tables.owed_status(row) else {
                    return false;
                };
                if *taken {
                    *more = true;
                    return false;
                }
                listener.told.set(owed);
                **now = owed;
                *taken = true;
                return true;
            }
        };
        meets(row, key)
    }
}

/// The last of the entity ids `told`, 0 for none.
// Out of line and cold: only a walk whose room is full asks, and it is generic code, which each
// record's read would hold a copy of.
#[cold]
#[inline(never)]
fn last_id(told: impl Iterator<Item = EntityId>) -> EntityId {
    told.max().unwrap_or(0)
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
            key: AskedKey::new(key),
            planned: None,
            reach: FanReach::Tokens {
                historical,
                #[cfg(feature = "session-multicast")]
                to: crate::declare::remote::Audience::EVERY,
                #[cfg(wz_keeps_unmet)]
                given: EntityId::MAX,
                #[cfg(feature = "link-sets")]
                over: TokenOver::Face,
                #[cfg(any(feature = "liveliness-by-key", feature = "link-sets"))]
                beside: crate::link_restriction::KeyHolders::default(),
            },
            class: None,
            ungated: false,
            reaches_none: false,
            face: FaceLink::UNNAMED,
            place: PinPlace::START,
        }
    }

    /// This walk, of a peer's token that came once the session had handed out the entity id `given` and
    /// is read now, as its node is known by now: a row declared since that asked for no history is told
    /// nothing of a token that came before it, and one that asked for it is told it with the others.
    #[cfg(wz_keeps_unmet)]
    pub fn came_after(mut self, given: EntityId) -> Self {
        if let FanReach::Tokens { given: held, .. } = &mut self.reach {
            *held = given;
        }
        self
    }

    /// This walk, of a word of a peer's token told to `to` of the rows it reaches: those it is news to
    /// ([`crate::declare::liveliness_subscriber::TokenNews::audience`]).
    #[cfg(feature = "session-multicast")]
    pub fn told_to(mut self, to: crate::declare::remote::Audience) -> Self {
        if let FanReach::Tokens { to: held, .. } = &mut self.reach {
            *held = to;
        }
        self
    }

    /// This walk, of the session's own token declared under `id` and pinned under a later hold: a
    /// row declared since holds a later id, found the token standing, and is reached by its history
    /// alone, so no row hears the token twice.
    pub fn declared_as(mut self, id: EntityId) -> Self {
        self.place.fence = id;
        self
    }

    /// The walk of the subscribers a peer's message on `key` reaches, as [`Self::new`], over what
    /// the key's delivery plan named as the message was read, `planned`, where the peer named a key
    /// it declared by its id alone ([`SessionTables::read_plan`]). `None` is [`Self::new`]'s walk.
    // Written where it lies, as [`Self::through`]: one made from another stands twice in the frame every
    // callback of the walk runs over.
    pub fn of_peer(key: &'k str, class: Option<ClassId>, planned: Option<Planned>) -> Self {
        let mut walk = Self::new(key, class);
        walk.planned = planned;
        walk
    }

    /// Make this the walk of the second copy of a peer's message its node sent two ways, the first told
    /// through `first`: a row that hears that face was handed it. `None` for a message told by no
    /// other way.
    #[cfg(feature = "group-link-once")]
    // In its place: the walk lies in the frame every callback it makes runs over.
    pub fn told_through(&mut self, first: Option<FaceLink>) {
        if let FanReach::Samples { told, .. } = &mut self.reach {
            *told = first;
        }
    }

    /// This walk, of a token whose key `holders` hold beside it: a row one of them reaches hears
    /// the key alive before the token comes and after it goes, and is told neither.
    #[cfg(any(feature = "liveliness-by-key", feature = "link-sets"))]
    pub fn beside(mut self, holders: crate::link_restriction::KeyHolders) -> Self {
        if let FanReach::Tokens { beside, .. } = &mut self.reach {
            *beside = holders;
        }
        self
    }

    /// This walk, of a token its node took back by one word for every link it told it over: a row
    /// that hears one of `links` is told of it as one that hears the walk's own face is.
    #[cfg(feature = "link-sets")]
    pub fn along(mut self, links: crate::link_restriction::KeyHolders) -> Self {
        if let FanReach::Tokens { over, beside, .. } = &mut self.reach {
            *over = TokenOver::Links;
            *beside = links;
        }
        self
    }

    /// This walk, of a token of the session's own: no face is asked of a row's links, as none is of
    /// a message of the session's own ([`Self::local`]).
    pub fn own(self) -> Self {
        #[cfg(feature = "link-sets")]
        {
            let mut walk = self;
            if let FanReach::Tokens { over, .. } = &mut walk.reach {
                *over = TokenOver::Own;
            }
            walk
        }
        #[cfg(not(feature = "link-sets"))]
        self
    }

    /// Whether it is the first walk of a peer's message: not of one the session itself published, of a
    /// token, nor of the second copy of a message told by another way.
    pub fn is_a_peers_first_copy(&self) -> bool {
        matches!(
            self.reach,
            FanReach::Samples {
                remote: true,
                #[cfg(feature = "group-link-once")]
                told: None,
            }
        )
    }

    /// This walk, of a message or a token that came over the face of `face`: a row whose links
    /// do not admit that face is not reached. A message of the session's own is heard by no
    /// face, and is reached whatever this says.
    pub fn through(mut self, face: FaceLink) -> Self {
        self.face = face;
        self
    }

    /// [`SessionTables::pin_subscribers`] of a message's fan over the rows the tables told a
    /// [`RowsPublished`] of, by a reader that does not hold them: `rows` each row told and not
    /// withdrawn, with its place, in the order of their places, and `gate_open` what the tables
    /// told of their key gate. Whether the walk reached the last row, as a pin says; `None`, with
    /// nothing of the walk moved, for a fan this does not walk: a peer token's, whose rows are not
    /// told, one read off its key's plan, which the tables hold, and a peer's message not put to
    /// the gate yet where the gate asks something of it, since asking counts on the gate, which
    /// only the tables' holder writes. The caller pins those with the tables held.
    pub fn pin_published<'r, Key, S, L, T, Q, M, O: OutlivedKind + 'r, Lt, C, R>(
        &mut self,
        gate_open: bool,
        rows: R,
        calls: &mut impl crate::bounded::PinRoom<C>,
        mut begin: impl FnMut(&Latched<Listener<S, L, T, Q, M, O>, Lt>) -> Option<C>,
    ) -> Option<bool>
    where
        R: IntoIterator<
            Item = (
                usize,
                &'r SubscriberRow<Key, Latched<Listener<S, L, T, Q, M, O>, Lt>>,
            ),
        >,
        R::IntoIter: Clone,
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
        let rows = rows.into_iter();
        let told = rows.clone();
        for (place, row) in rows {
            if place < self.place.next || !fan_reaches(self, row) {
                continue;
            }
            if calls.room_left() == 0 {
                // The rows told are every subscriber the tables held as the list was read, so one
                // declared since holds a later id than each of them.
                self.place
                    .stop_at(place, last_id(told.map(|(_, row)| row.id)));
                return Some(false);
            }
            if let Some(call) = begin(&row.callback) {
                let kept = calls.put(call).is_ok();
                debug_assert!(kept, "room for the call was found before it began");
            }
            self.place.next = place.saturating_add(1);
        }
        Some(true)
    }

    /// The one row of `rows`, every one a walk finds with its place and in the order of their places,
    /// that this message or token reaches, before any pin of it: none where it reaches no row or
    /// several. The rows are left to the pin to walk from the first of several, and it finds none left
    /// where this passed them all.
    pub fn alone<'r, Key, S, L, T, Q, M, O: OutlivedKind + 'r, Lt>(
        &mut self,
        rows: impl IntoIterator<Item = (usize, &'r KindsRow<Key, S, L, T, Q, M, O, Lt>)>,
    ) -> RowAlone<'r, Key, S, L, T, Q, M, O, Lt>
    where
        Key: KeyBacking + 'r,
        S: 'r,
        L: 'r,
        T: 'r,
        Q: 'r,
        M: 'r,
        Lt: 'r,
    {
        let mut reached = None;
        for (place, row) in rows {
            if !fan_reaches(self, row) {
                continue;
            }
            if let Some((first, _)) = reached {
                self.place.next = first;
                return None;
            }
            reached = Some((place, row));
        }
        self.place.next = usize::MAX;
        reached
    }

    fn from_origin(key: &'k str, remote: bool, class: Option<ClassId>) -> Self {
        Self {
            key: AskedKey::new(key),
            planned: None,
            reach: FanReach::Samples {
                remote,
                #[cfg(feature = "group-link-once")]
                told: None,
            },
            class,
            ungated: remote,
            reaches_none: false,
            face: FaceLink::UNNAMED,
            place: PinPlace::START,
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
        facts: row.key.facts,
        origin: row.stated.origin.get(),
        links: row.links,
        complete: row.stated.complete.get(),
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
                facts: row.key.facts,
                origin: row.stated.origin.get(),
                links: row.links,
                complete: row.stated.complete.get(),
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
        heard: HeardFrom,
        target: Option<crate::query_mode::QueryTarget>,
        deliver: D,
    ) -> usize {
        fire_queryables(self, keyexpr, heard, target, deliver)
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
        heard: HeardFrom,
        target: Option<crate::query_mode::QueryTarget>,
        deliver: D,
    ) -> usize {
        fire_queryables(self, keyexpr, heard, target, deliver)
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

mod abandoned;
#[cfg(feature = "entity-change")]
pub mod change;
mod get_end;
mod get_row;
pub mod own_key;
mod plans;
mod row_fact;

pub use get_end::{EndsGets, GetsPicked, TakenGet};
pub use get_row::{GetFate, GetRow, GetsOwner, ShortOf, GET_ROW_FEATURES, MAY_TELL_CUT};
pub use plans::{KeyPlan, PlanRead, Planned, PlannedRows};
pub mod told;

#[cfg(test)]
pub(crate) mod tests;

/// A retracted declaration's slot reached by a holder on another thread while the tables write
/// their own, read by the interpreter alone (the `miri` lane), which runs its threads one at a time
/// by a seeded order and tells a byte two of them reach with nothing between them: a fact of the
/// memory the model checker, which sees the atomics and not the bytes, cannot see. Clippy compiles
/// it too, so it is kept.
#[cfg(test)]
#[cfg(any(miri, clippy))]
mod interpreted {
    use super::tests::{placed, Calls, GivenBack, PLACED_KEY_BYTES};
    use super::{KeyHold, KeyexprFacts, Region, SessionTables};
    use crate::built_tables::rows;

    const ROUNDS: usize = 8;

    /// Turned red by a key or a length written in place while a reader reads it.
    #[test]
    fn a_retracted_hold_is_read_beside_no_write_of_its_slot() {
        let (mut tables, _) = placed::<Calls>(&rows(), PLACED_KEY_BYTES);
        let key = "demo/stale";
        let first = tables.declare_keyexpr(key).unwrap();
        // SAFETY: the declaration's own hold, at the address of its row, in tables that keep their
        // rows apart from themselves and stand past the scope that reads it.
        let stale = unsafe { KeyHold::taken(first.handle, first.at) };
        assert_eq!(tables.retract_keyexpr(first.handle), Some(first.id));
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let at = stale.row_address().expect("a hold the tables placed");
                for _ in 0..ROUNDS {
                    // SAFETY: the tables stand past the scope, and the hold keeps the row's slot.
                    assert_eq!(unsafe { stale.mapping_id() }, 0, "names none");
                    // SAFETY: as above.
                    let held = unsafe { SessionTables::<Calls, Region>::row_held(at) };
                    assert_eq!(held.key(), key, "its own key");
                    assert_eq!(held.head().key_len(), key.len(), "and its length");
                }
            });
            for _ in 0..ROUNDS {
                let later = tables.declare_keyexpr("demo/stale/later").unwrap();
                assert_eq!(tables.retract_keyexpr(later.handle), Some(later.id));
                assert_eq!(tables.undeclare_keyexpr(later.handle), None);
            }
        });
        stale.release(&GivenBack::default());
        assert_eq!(tables.undeclare_keyexpr(first.handle), None);
    }

    /// Turned red by a count kept in the row's value, which the table writes whole as it puts a
    /// row.
    #[test]
    fn a_hold_given_back_beside_the_tables_races_no_write_of_them() {
        let (mut tables, _) = placed::<Calls>(&rows(), PLACED_KEY_BYTES);
        let first = tables.declare_keyexpr("demo/race/first").unwrap();
        // SAFETY: the row lies where it was put while a hold counts it, in tables that stand past
        // the scope.
        let count = unsafe { KeyexprFacts::count_at(first.at) };
        for _ in 0..ROUNDS {
            assert_eq!(count.retain(first.handle), Ok(()));
        }
        assert_eq!(tables.retract_keyexpr(first.handle), Some(first.id));
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for _ in 0..ROUNDS {
                    assert!(count.release_shared(first.handle));
                }
            });
            for _ in 0..ROUNDS {
                let again = tables.declare_keyexpr("demo/race/again").unwrap();
                assert!(tables.retract_keyexpr(again.handle).is_some());
                assert_eq!(tables.undeclare_keyexpr(again.handle), None);
            }
        });
        assert_eq!(tables.undeclare_keyexpr(first.handle), None);
        assert!(tables.keyexprs().is_empty(), "the last hold freed the slot");
    }
}
#[cfg(test)]
mod went;
