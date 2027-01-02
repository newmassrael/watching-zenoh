// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a C ABI asks of a session's engine: [`SessionApi`].
//!
//! The operations are those a single-threaded zenoh-pico client makes — publish, declare and
//! retract a subscriber, hold and release a key expression declaration, watch whether a peer
//! matches, filter writes nobody would receive, open and flush a batch — spelled in this crate's
//! vocabulary and session-core's types, so the ABI that calls them names no engine. An engine
//! implements the trait; an ABI holds `Arc<dyn SessionApi>` and reaches the engine through
//! nothing else (`docs/capi-pico-on-coop-engine.md`, decision D1).
//!
//! The queryable joined when the cooperative engine answered queries, the get (over
//! session-core's `QueryAsk`) when it asked them, and the liveliness token and subscriber
//! when it held and heard them, the liveliness get when it asked for the ones alive, and the
//! faces (the snapshot of each and the watch of their coming and going) when a connectivity
//! plane and an admin space read them; a capability no second engine has yet (scouting, the
//! advanced publisher) is not here: an ABI module that needs one still names its engine, and
//! joins this trait when a second engine implements it.

use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::ops::Deref;

use wz_session_core::declare_form::{InterestAsk, RetractionKey};
use wz_session_core::declare_refusal::Retraction;
use wz_session_core::face::{FaceEventSink, FaceLinkRow, FaceRowSink, FaceSnapshot, LinkTexts};
use wz_session_core::link_restriction::{EntityLinks, LinkRestriction, LinkSlot};
use wz_session_core::locality::Locality;
// The plain way's facts reach the port only where it pushes.
#[cfg(feature = "push")]
use wz_session_core::publish_options::PlainPutParams;
use wz_session_core::query_parts::QueryAsk;
use wz_session_core::query_sink::{QueryAnswer, ReplyError, ReplyFrom};
use wz_session_core::sample::TimestampHint;
use wz_session_core::session_tables::{KeyHolds, KeyexprRef};
use wz_session_core::session_zid::SessionZid;
use wz_session_core::wire_id::EntityId;

use crate::cancellation::TokenRef;
use crate::declare_request::{FilterOrder, ListenerAsk, OrderCallback};
use crate::peers::PeerIdentity;
use crate::{
    BatchStep, Declared, EntityRow, FilterId, FilterPlane, KeyHold, LinksNotHonoured, MatchId,
    QueryRow, Refusal, Tick, TickerId, WireKey,
};
use wz_session_core::decl_watch::{DeclPlane, DeclWatchKey};
use wz_session_core::held_key::SessionKeys;

/// What a session answers of the nodes its links come to ([`SessionApi::node_after`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextNode {
    /// The first of them that came after the count asked by, and is reached still.
    Came {
        /// How many nodes the session had come to reach with it ([`SessionApi::nodes_came`]).
        count: u32,
        /// The node, for an engine that asks a get of one node by name; `None` where it does not.
        node: Option<SessionZid>,
    },
    /// None did, and one may come still: the machines the engine holds as columns are told once a
    /// node is reached ([`crate::column::Entry::GetRoom`]).
    Awaited,
    /// None did and none of those asked for will: the opening is over.
    Over,
}

/// Which of the nodes its links come to a session is asked of ([`SessionApi::node_after`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comers {
    /// Those the links of the session's opening come to.
    Opening,
    /// Those, and one that comes once the opening is over.
    Later,
}

/// Whether a node came to a session after `since`, each by the count of them as it came
/// ([`SessionApi::nodes_came`]). The count wraps, so one came after another where it is less than half of
/// it on.
pub const fn came_after(count: u32, since: u32) -> bool {
    let after = count.wrapping_sub(since);
    after != 0 && after <= u32::MAX / 2
}

/// Why [`SessionApi::redeclare`] told no peer anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedeclareRefusal {
    /// The engine keeps no record of what the session declared, so it has nothing to send again.
    Unsupported,
    /// The session is closed.
    Closed,
    /// The entity was undeclared, or the row names no entity of the session
    /// ([`SessionApi::redeclare_entity`]).
    Undeclared,
}

/// What a program reads of a subscriber or a queryable it declared, and changes while it stands
/// ([`SessionApi::entity_settings`], [`SessionApi::change_entity`]).
#[cfg(feature = "entity-change")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntitySettings {
    /// The origins of what a subscriber hears, or of the queries a queryable answers.
    pub origin: wz_session_core::locality::Locality,
    /// Whether a queryable answers for the whole of its key; `false` for a subscriber.
    pub complete: bool,
}

/// A change of a standing entity's settings ([`SessionApi::change_entity`]): each member `None`
/// keeps the entity's own.
#[cfg(feature = "entity-change")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SettingsChange {
    /// The origins of what it hears, or of the queries it answers, from here on.
    pub origin: Option<wz_session_core::locality::Locality>,
    /// Whether a queryable answers for the whole of its key from here on; a subscriber has none.
    pub complete: Option<bool>,
}

/// Why [`SessionApi::change_entity`] changed nothing, or [`SessionApi::entity_settings`] read
/// nothing.
#[cfg(feature = "entity-change")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeRefusal {
    /// The engine reads and changes no standing entity in this build.
    Unsupported,
    /// The session is closed.
    Closed,
    /// No subscriber or queryable of the session stands at the row.
    Undeclared,
    /// A setting the entity's kind does not have: a completeness of a subscriber, or any setting
    /// of an entity that is neither a subscriber nor a queryable.
    NotOfKind,
    /// The session had no room for what the change declares to the peers on the entity's behalf.
    NoRoom,
}

/// The periodic jobs a session runs ([`crate::Ticker`]). Apart from [`SessionApi`] for the
/// reason [`KeyHolds`] is.
pub trait Tickers: Send + Sync {
    /// Run `tick` every `period_ms` on the engine's own clock, until it answers `false` or
    /// [`Self::stop_ticker`] is called with the id returned. At least a millisecond: a shorter
    /// period is raised to it, so a job cannot make the engine spin.
    ///
    /// The first run is one period after the call, and each next one a period after the previous
    /// run ended, so a slow tick is not run again at once to catch up. A tick runs outside the
    /// engine's locks and never alongside itself. WHERE it runs is the engine's: a runtime that
    /// has tasks runs it in one; the cooperative engine runs it from the call that steps the
    /// session, so a tick is as late as the program is slow to step.
    ///
    /// What a tick publishes by options is behind everything else a link carries: an engine may pass
    /// over a link that has not written what it holds, answer the publish as one that found no room, and
    /// run the tick once more, before its period, as such a link has room, what it publishes then going to
    /// the links passed over alone. So a tick publishes what is newest as it runs, and one that counts
    /// what it told counts a publish that answered no failure.
    ///
    /// Refused when the session's table of jobs is full or the session is closed, and with
    /// [`Refusal::NotBuilt`] by an engine with no periodic jobs in this build, which is the provided
    /// answer.
    fn start_ticker(&self, period_ms: u64, tick: Tick) -> Result<TickerId, Refusal> {
        let _ = (period_ms, tick);
        Err(Refusal::NotBuilt)
    }

    /// End the periodic job `id`: none of its runs starts after this returns. A run in flight on
    /// another thread is not interrupted and is waited for: this returns once that run has ended and
    /// the job has been let go of, its drop run, as [`SessionApi::undeclare_entity`] returns once
    /// its callback has been. Made from inside that run, or where this thread delivers for this
    /// engine ([`crate::EngineDeliveries::delivers_here`]), whose call the run may be waiting for,
    /// it returns at once and the run's end lets the job go. The engine keeps this, so every ABI
    /// over it means the same; the session core's `HeldTick` is its one body for an engine that runs its jobs
    /// in a task or a thread of their own. Ending one already ended, or one never started, does
    /// nothing.
    fn stop_ticker(&self, id: TickerId) {
        let _ = id;
    }
}

/// The kind of a get ([`GetOrder::of`]), with what it is asked with.
#[derive(Clone, Copy)]
pub enum GetOf<'a> {
    /// A query, by what it asks: the selector's parameters, the target, the consolidation, the
    /// destination and the timeout, held in the order itself, so the door that writes it writes
    /// each slot once, where the engine reads it, and keeps no record of the query beside it.
    Query(QueryAsk<'a>),
    /// The liveliness tokens alive on the key, each reply a token's declaration under the token's
    /// key.
    Tokens {
        /// How long the get stands, in milliseconds: `0` is the platform default, never none.
        timeout_ms: u32,
        /// The one node whose link the tokens are asked on, as a query's
        /// (`QueryAsk::target_peer`); `None` for every link.
        #[cfg(feature = "addressed-tokens")]
        target_peer: Option<SessionZid>,
    },
}

impl GetOf<'_> {
    /// Whether an order of this build may name the node its tokens are asked of, so an engine keeps
    /// no reading of one where none can.
    pub const TOKENS_NAME_A_NODE: bool = cfg!(feature = "addressed-tokens");

    /// The tokens alive on the key, asked on every link the order names.
    pub const fn tokens(timeout_ms: u32) -> Self {
        Self::Tokens {
            timeout_ms,
            #[cfg(feature = "addressed-tokens")]
            target_peer: None,
        }
    }

    /// This get of the tokens asked on the link to `node` alone, or on every link for `None`. A
    /// query keeps the node its own record names.
    #[cfg(feature = "addressed-tokens")]
    #[inline(always)]
    #[must_use]
    pub const fn tokens_asked_of(mut self, node: Option<SessionZid>) -> Self {
        if let Self::Tokens { target_peer, .. } = &mut self {
            *target_peer = node;
        }
        self
    }

    /// The one node whose link a get of the tokens is asked on; `None` for one asked on every
    /// link, for a query, whose own record names its node, and in a build whose orders name none.
    #[inline(always)]
    pub const fn tokens_node(&self) -> Option<&SessionZid> {
        #[cfg(feature = "addressed-tokens")]
        if let Self::Tokens { target_peer, .. } = self {
            return target_peer.as_ref();
        }
        None
    }
}

/// One get as the door the program called writes it, on its own frame, from what the program
/// handed: the key as the program lent it, how the wire names it, what the get asks, and where it
/// is asked. Every engine's one issue of a get, of every door, ABI and kind
/// ([`SessionApi::issue_get`]), reads it where it lies: the door adds no record of its own, and
/// the engine none before the get's row.
pub struct GetOrder<'a> {
    /// The key as the program lent it.
    pub keyexpr: &'a str,
    /// How the wire names [`Self::keyexpr`].
    pub wire: &'a WireKey,
    /// What the get asks: a query, which states the links it is asked on itself, or a snapshot of
    /// the liveliness tokens.
    pub of: GetOf<'a>,
    /// The set of links a snapshot is asked on; [`LinkRestriction::Any`] for every link, and for
    /// a query.
    pub links: LinkRestriction,
    /// The write filter of the querier the get is asked through, by which the engine decides the
    /// links it goes out on as the session's `write-filter-scope` says: under `link`, only the
    /// faces and groups whose peers declared a queryable the filter counts, and a group whose
    /// members declare nothing. `None` for a get of the session.
    pub filter: Option<FilterId>,
}

impl<'a> GetOrder<'a> {
    /// A get of the session on `keyexpr` as it is lent, named on the wire by `wire`, asking `of`
    /// on every link the get may use: what a door that reads no set of links for a snapshot and no
    /// querier's filter writes.
    pub const fn plain(keyexpr: &'a str, wire: &'a WireKey, of: GetOf<'a>) -> Self {
        Self {
            keyexpr,
            wire,
            of,
            links: LinkRestriction::Any,
            filter: None,
        }
    }
}

/// The operations of one session that every ABI calls in the session core's terms, whatever engine
/// runs it: the one engine trait the doors call (`docs/design/one-call-path.md` 11.11), beside
/// the two narrow seams the port's handles bind, [`KeyHolds`] (a key's hold gives itself back
/// through it) and [`Tickers`] (a ticker's handle holds it as an object). It states signatures
/// alone: an engine that is its own session forwards each to its inherent body, so the trait leaves
/// no body of its own in an image.
///
/// Every method takes `&self`: an engine is shared between the C session handle and every entity
/// declared on it (a publisher, a subscriber, a declared key expression each hold it), and the
/// C program may call in from any thread. Releases run outside the engine's locks, so a C
/// `drop(context)` reached from one may re-enter the session.
///
/// Whether the calling thread is inside a callback of the session is the engine's to answer
/// ([`crate::EngineDeliveries`]), for every wait a door makes on the session's own calls: a
/// callback of another session is no delivery of this one, so a wait made inside it waits.
pub trait SessionApi: KeyHolds + Tickers + crate::EngineDeliveries + Send + Sync + 'static {
    /// The callbacks an ABI hands this engine, typed by the ABI the engine is built for: the
    /// port's own ([`crate::PortCallbacks`]) for an engine every ABI shares, and an ABI's own for
    /// an engine one ABI instantiates, whose rows then call the ABI's callback as a function item.
    type Callbacks: crate::EngineCallbacks;

    /// Declare an entity of the kind `order` names on `keyexpr`, announced as `wire`, its row
    /// keeping what the order hands it: one entry for every kind, whose engine reads the kind as
    /// data. `retraction` is the key its undeclaration names beside its id, when the declaring
    /// ABI's reference library names one: a token's names the key it was announced on whenever
    /// one is given, and a liveliness subscriber's Interest ends by its id alone whatever is given.
    ///
    /// Refused, with what the order handed let go of, nothing declared and nothing sent:
    /// [`Refusal::NoEntityId`] once the session has handed out every declaration id it can put
    /// on the wire, rather than an id a live declaration may still hold being handed out again; a
    /// full table, a key the session cannot hold, or a closed session; [`Refusal::NotBuilt`] for
    /// a kind the engine keeps no row of in this build.
    ///
    /// Declared, it answers its row ([`EntityRow`]); the record lends the entity's key from its
    /// making on ([`Self::entity_key_loan`]). The record holds the declaration `wire` names until the
    /// entity is retracted, so the entity keeps none of its own; an engine that names the
    /// retraction by the declaration `retraction` states holds that one too, and one that names it
    /// as the entity was announced reads its own row. A callback the
    /// order hands is let go of by the engine once it is done with it, after its last call has
    /// returned; a queryable's is called with the holder of the face each query came in on, and
    /// a liveliness subscriber with `history` is handed the tokens already alive first.
    fn declare_entity_on_wire(
        &self,
        keyexpr: &str,
        wire: WireKey,
        retraction: Option<RetractionKey>,
        order: ListenerAsk<OrderCallback<Self::Callbacks>>,
    ) -> Result<Declared<EntityRow>, Refusal>;

    // The operations below that state a set of links (policy `entity-link-restriction`) are each
    // engine's to decide: the provided answers are those of an engine that does not number its
    // links, which refuses a set by name ([`LinksNotHonoured`]) and makes the call of its no-set
    // twin for no set. An engine that honours a set overrides them. The policy itself is the entry
    // point's to apply, by the session's snapshot (`LinkRestriction::admit_by`), before a set
    // reaches an engine.
    /// [`Self::declare_entity_on_wire`] limited to the links of `links`: declared to the nodes
    /// behind those links only, a liveliness subscriber's Interest asked of them only. A set the
    /// engine cannot honour is refused as that statement ([`Refusal::NotHonoured`]), and nothing
    /// is declared.
    fn declare_entity_on_link_set(
        &self,
        keyexpr: &str,
        wire: WireKey,
        links: LinkRestriction,
        retraction: Option<RetractionKey>,
        order: ListenerAsk<OrderCallback<Self::Callbacks>>,
    ) -> Result<Declared<EntityRow>, Refusal> {
        LinksNotHonoured::unless_unrestricted(links)?;
        self.declare_entity_on_wire(keyexpr, wire, retraction, order)
    }

    /// [`Self::declare_entity_on_link_set`] of a statement that may read its set by a rule
    /// (`entity-link-rules`): the entity's row admits a face as the rule reads the set. The
    /// provided answer is an engine's that reads no rule: a statement of one is refused as a set
    /// it cannot honour ([`Refusal::NotHonoured`]), nothing declared, and one of none is the call
    /// of the set's.
    fn declare_entity_on_links(
        &self,
        keyexpr: &str,
        wire: WireKey,
        links: EntityLinks,
        retraction: Option<RetractionKey>,
        order: ListenerAsk<OrderCallback<Self::Callbacks>>,
    ) -> Result<Declared<EntityRow>, Refusal> {
        LinksNotHonoured::unless_unruled(links)?;
        self.declare_entity_on_link_set(keyexpr, wire, links.set(), retraction, order)
    }

    /// Tell `sink` whether anything a write filter on `plane` counts matches `keyexpr`, now and
    /// each time that changes: a peer's subscriber, or its queryable (only a complete one when
    /// `plane` requires it); with `count_local`, the session's own too. It counts what that
    /// filter counts, because zenoh-pico's matching listener is its entity's write filter's
    /// callback (`vendor/zenoh-pico/src/api/api.c` @
    /// `_z_matching_listener_register(&_listener_id, _Z_RC_IN_VAL(&sess_rc), &querier->_filter.ctx,`)
    /// and zenoh's querier asks for complete queryables when its target is `ALL_COMPLETE`.
    ///
    /// A refused listener answers why, with `sink` already let go of and nothing asked of a peer:
    /// the caller has no listener to retract.
    fn declare_matching_listener(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        sink: <Self::Callbacks as wz_session_core::callbacks::AbiCallbacks>::Matching,
        count_local: bool,
    ) -> Result<MatchId, Refusal>;

    /// [`Self::declare_matching_listener`] for an entity whose `locality` says whose declarations
    /// count: the peers' (`Remote`), the session's own (`SessionLocal`), or both (`Any`), as
    /// upstream's matching status reads an entity by the destination it was declared with. A
    /// listener of the session's own entities alone asks no peer. [`Refusal::NotBuilt`] from an
    /// engine with no such listener in this build, which is the provided answer.
    fn declare_matching_listener_in(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        sink: <Self::Callbacks as wz_session_core::callbacks::AbiCallbacks>::Matching,
        locality: Locality,
    ) -> Result<MatchId, Refusal> {
        let _ = (plane, keyexpr, sink, locality);
        Err(Refusal::NotBuilt)
    }

    /// Whether anything `plane` counts matches `keyexpr`, from the declarations `locality` admits,
    /// read now: the one-shot twin of [`Self::declare_matching_listener_in`], which never says
    /// otherwise than its listener last did. Nothing matches on a closed session. `None` from an
    /// engine with no such status in this build, which is the provided answer.
    fn matching_status(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        locality: Locality,
    ) -> Option<bool> {
        let _ = (plane, keyexpr, locality);
        None
    }

    /// [`Self::declare_matching_listener`] of what write filter `filter` counts, on its key and with
    /// its count of the session's own, as the engine keeps them for the filter, so the filter's
    /// holder keeps no copy of them. An engine that keeps the filter's answer reads it for the
    /// listener and asks the peers nothing more, as zenoh-pico's listener is a callback of its
    /// entity's filter; the holder stops its listeners before the filter.
    /// [`Refusal::Closed`] when `filter` names no filter, as for anything of a closed session.
    /// Answers the listener's row, which [`SessionApi::undeclare_entity`] retracts as it retracts an
    /// entity's, so an ABI's handle of it is an entity's.
    fn declare_filter_matching_listener(
        &self,
        filter: FilterId,
        sink: <Self::Callbacks as wz_session_core::callbacks::AbiCallbacks>::Matching,
    ) -> Result<EntityRow, Refusal>;

    /// Declare the write filter that counts what [`Self::matching_status`] of `plane`, `keyexpr` and
    /// `locality` reads, and holds no write back: what an entity whose own filter counts otherwise
    /// declares its matching listeners on ([`Self::declare_filter_matching_listener`]), so its
    /// holder keeps this one id for all of them. [`Self::undeclare_write_filter`] ends it and them.
    /// [`Refusal::NotBuilt`] from an engine with no such filter in this build, which is the
    /// provided answer.
    fn declare_matching_filter(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        locality: Locality,
    ) -> Result<FilterId, Refusal> {
        let _ = (plane, keyexpr, locality);
        Err(Refusal::NotBuilt)
    }

    /// Stop the matching listener `id` declared on a key ([`Self::declare_matching_listener`]).
    fn undeclare_matching_listener(&self, id: MatchId);

    /// Declare a write filter on `keyexpr` (named on the wire as `wire`) that counts the
    /// declarations `plane` names, asking the peers as `ask` says or not at all. `destination`
    /// is where the filter's entity sends, and says whose declarations count: the peers'
    /// (`Remote`), the session's own (`SessionLocal`), or both (`Any`), as zenoh-pico's filter
    /// takes its entity's locality
    /// (`vendor/zenoh-pico/src/net/filtering.c` @
    /// `ctx->allow_remote = _z_locality_allows_remote(locality);`) and zenoh's matching status its
    /// entity's destination (`zenoh/src/api/session.rs` @
    /// `Locality::SessionLocal => Ok(self.matching_status_local(key_expr, matching_type)),`). The
    /// session's own count only where the session delivers to them. A filter that counts no peer
    /// still asks them as `ask` says, as zenoh-pico's does whatever its locality.
    ///
    /// The filter's Interest takes the session's next entity id whether it is sent or not, as
    /// zenoh-pico's does (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `intr._id = _z_get_entity_id(zn);`), so it is refused once the session has handed out every
    /// id ([`SessionApi::next_entity_id`]): a filter that could not ask would hold every write back. A
    /// refused filter answers why, with nothing held, asked or numbered. `ask` is lent: an engine
    /// copies the rest of the key it names only where it keeps one of its own.
    ///
    /// The record of the filter keeps `keyexpr` and holds the declaration `wire` names, as a
    /// subscriber's record holds its key's, until the filter is undeclared: the entity keeps no
    /// copy of its key and lends it from the record ([`Self::filter_key_loan`]), its text and the
    /// declaration the record holds that the key is named by, when it holds one. The caller holds that declaration through the call; a count with no
    /// room for the record refuses the filter ([`Refusal::KeyHoldsFull`]).
    ///
    /// The record keeps `schema` too, the schema of the encoding the filter's entity is declared
    /// with, as given and for as long as the filter stands ([`Self::filter_schema`]); a schema
    /// the engine has no room for refuses the filter as its key would be refused.
    fn declare_write_filter(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        wire: &WireKey,
        ask: Option<InterestAsk<'_>>,
        destination: Locality,
        schema: Option<&[u8]>,
    ) -> Result<Declared<FilterId>, Refusal>;

    /// The words the ABI keeps beside the entity holding write filter `id` (a loan of the
    /// entity's key, [`KeyLoan`](wz_session_core::session_tables::KeyLoan)), where they lie in the
    /// filter's record: the engine lends the key in them as it makes the record, the ABI writes its
    /// own word, and they lie at one address while the filter stands, the entity's facts beside
    /// them ([`FilterFacts::beside_loan`](wz_session_core::session_tables::FilterFacts::beside_loan)).
    /// `None` for a filter undeclared and one of a closed session.
    fn filter_key_loan(
        &self,
        id: FilterId,
    ) -> Option<core::ptr::NonNull<[usize; wz_session_core::session_tables::KEY_LOAN_WORDS]>>;

    /// The schema the entity holding write filter `id` was declared with
    /// ([`Self::declare_write_filter`]), where the filter's record keeps it, valid while the
    /// filter stands. `None` for an entity declared with none, a filter undeclared and one of a
    /// closed session.
    fn filter_schema(&self, id: FilterId) -> Option<crate::BytesView>;

    /// Whether filter `id` says nothing matches, so a write is not sent (zenoh-pico's
    /// `_z_write_filter_active`): every filter of a closed session, which reaches no peer.
    fn write_filter_active(&self, id: FilterId) -> bool;

    /// Whether filter `id` holds a write back on this session: it says nothing matches, no peer is
    /// still to say it told all it holds, as one on a link that may lose a declaration unseen (udp)
    /// always is, and the session has no group a write must reach regardless. A querier's holds no
    /// get back that a get of the session would be told of, its links being still to be opened.
    fn write_filter_holds_back(&self, id: FilterId) -> bool;

    /// Drop write filter `id`.
    fn undeclare_write_filter(&self, id: FilterId);

    /// State how a write of the entity holding write filter `filter` that brings nothing of its
    /// own goes the plain way: the levels it is sent with and the declaration naming its whole
    /// key, or `None` for the general way. Stated once, when the entity is declared; the filter's
    /// row keeps it, so no caller keeps a plain form of its own. Every engine states what it does
    /// with it, so none sends a bare write the general way by omission.
    fn keep_write_filter_plain(
        &self,
        filter: FilterId,
        plain: Option<(wz_session_core::publish_options::QosLevels, KeyexprRef)>,
    );

    /// State that write filter `filter` holds none of its entity's writes back, once, when the
    /// entity is declared: each goes to every link, as zenoh's publisher writes whatever its
    /// Interest found, while the filter still asks its Interest and answers its matching status.
    /// So such an entity writes through its filter (`SessionApi::publish_filtered`) and by the
    /// plain way the filter's row keeps. Whether the engine will do so: an engine that does not,
    /// which is the provided answer, leaves the filter holding, and its caller writes past it
    /// (`SessionApi::publish_on_wire_all`).
    fn lift_write_filter(&self, filter: FilterId) -> bool {
        let _ = filter;
        false
    }

    /// Limit every write of the entity holding write filter `filter` (a publisher) to the links of
    /// `links`: the filter's record keeps the set, and each write of the entity that states no set
    /// of its own is sent on those links only, as an entity declared on a set is declared to them
    /// ([`SessionApi::declare_entity_on_link_set`]). A set the engine cannot honour is refused as that
    /// statement ([`Refusal::NotHonoured`]) and the record is left as it was; no set is never
    /// refused.
    fn limit_write_filter_links(
        &self,
        filter: FilterId,
        links: LinkRestriction,
    ) -> Result<(), Refusal> {
        let _ = filter;
        LinksNotHonoured::unless_unrestricted(links)?;
        Ok(())
    }

    /// Gate each link the writes of the entity holding write filter `filter` (a publisher) go on by
    /// the history the queryable `cache` keeps (`link-history-gate`): a link that comes up takes
    /// none of those writes until `cache`'s callback has returned for a query that came over it,
    /// or `wait_ms` has passed since it came up, and a write the gate keeps off a link is not sent
    /// on it. A write is the entity's where it goes through its filter ([`Self::publish_filtered`]) or
    /// its options name it (`PublishOptions::with_publisher`). The links that stand already are not
    /// gated. The provided answer is an engine's that
    /// gates no link: refused as that statement ([`Refusal::NotHonoured`]), nothing kept.
    #[cfg(feature = "link-history-gate")]
    fn gate_write_filter_links(
        &self,
        filter: FilterId,
        cache: EntityRow,
        wait_ms: core::num::NonZeroU32,
    ) -> Result<(), Refusal> {
        let _ = (filter, cache, wait_ms);
        Err(Refusal::NotHonoured(
            crate::StatementNotHonoured::LinkHistory,
        ))
    }

    /// [`Self::declare_write_filter`] of a filter whose entity is limited to `links`, by an engine
    /// that asks a filter's Interest of a set: its
    /// record keeps the set from the declaration, as [`Self::limit_write_filter_links`] keeps it,
    /// and its Interest is asked of the nodes behind those links only, as an entity declared on a
    /// set is declared to them ([`SessionApi::declare_entity_on_link_set`]). A set the engine cannot
    /// honour is refused as that statement ([`Refusal::NotHonoured`]), and nothing is declared,
    /// which is the provided answer; no set is the call of [`Self::declare_write_filter`].
    fn declare_write_filter_on_link_set(
        &self,
        filter: FilterOrder<'_>,
        links: LinkRestriction,
    ) -> Result<Declared<FilterId>, Refusal> {
        LinksNotHonoured::unless_unrestricted(links)?;
        let FilterOrder {
            plane,
            keyexpr,
            wire,
            ask,
            destination,
            schema,
        } = filter;
        self.declare_write_filter(plane, keyexpr, wire, ask, destination, schema)
    }

    /// [`Self::declare_write_filter_on_link_set`] of a statement that may read its set by a rule
    /// (`entity-link-rules`), as [`Self::declare_entity_on_links`] is an entity's: the
    /// provided answer refuses a rule, and makes the set's call for none.
    fn declare_write_filter_on_links(
        &self,
        filter: FilterOrder<'_>,
        links: EntityLinks,
    ) -> Result<Declared<FilterId>, Refusal> {
        LinksNotHonoured::unless_unruled(links)?;
        self.declare_write_filter_on_link_set(filter, links.set())
    }

    /// What write filter `filter` answers link by link ([`FilterLinks`]): on which of the links
    /// that are up a peer declared what it counts on its key, and which of them a write of its
    /// entity (a get, for a querier's) goes to now, the entity's set of links and the session's
    /// `write-filter-scope` applied as a write applies them. `None` from an engine with no such
    /// answer in this build, which is the provided answer, and for a filter the session does not
    /// hold.
    fn write_filter_links(&self, filter: FilterId) -> Option<FilterLinks> {
        let _ = filter;
        None
    }

    /// The set of links every write of the entity holding write filter `filter` is limited to
    /// ([`Self::limit_write_filter_links`]), read off the filter's record:
    /// [`LinkRestriction::Any`] for an entity limited to none. `None` as
    /// [`SessionApi::entity_link_set`] answers none, and for a filter the session does not hold.
    fn write_filter_link_set(&self, filter: FilterId) -> Option<LinkRestriction> {
        let _ = filter;
        None
    }

    /// Whether the session has been closed: from the moment its close is called, though that close
    /// may wait still, or once its links ended it. Every operation after that answers as a closed
    /// session does: nothing is sent and nothing is declared.
    fn is_closed(&self) -> bool;

    /// Whether the program's close closed the session, which lets go of what it holds. One its links
    /// ended is closed too ([`Self::is_closed`]) and holds it until that close: what a child of the
    /// session holds back for an answer goes on past that end. The provided answer is of an engine
    /// whose links end no session.
    fn is_let_go(&self) -> bool {
        self.is_closed()
    }

    /// A fresh entity id, for the source info and the global id of what the C program declares,
    /// from the one space every declaration of the session is numbered from; `None` once the
    /// session has handed out every `u32` id, rather than an id a live entity may still hold
    /// (`wz_session_core::wire_id::next_u32_id`).
    fn next_entity_id(&self) -> Option<EntityId>;

    /// Tell the peer of every link that is up everything the session holds again (its
    /// subscriptions, queryables, tokens and interests), as a link that has just come up is told,
    /// at the pace the session's snapshot states. The count of links told. An engine that keeps
    /// no record of what it declared answers [`RedeclareRefusal::Unsupported`], the provided
    /// answer.
    fn redeclare(&self) -> Result<usize, RedeclareRefusal> {
        Err(RedeclareRefusal::Unsupported)
    }

    /// Tell the peer of every link that is up, and that the entity's links admit, the
    /// declaration of the one entity `row` names again, under its id, as [`Self::redeclare`]
    /// tells every entity: the count of links told. A link whose own telling of the session's
    /// declarations has not reached the entity is told it by that telling, and not counted.
    /// [`RedeclareRefusal::Undeclared`] for an entity that no longer stands; an engine that keeps
    /// no record of what it declared answers [`RedeclareRefusal::Unsupported`], the provided
    /// answer.
    fn redeclare_entity(&self, _row: EntityRow) -> Result<usize, RedeclareRefusal> {
        Err(RedeclareRefusal::Unsupported)
    }

    /// Tell the peer of every link that is up the declaration of the entity `row` names before
    /// anything the session sends from here on: a link whose own telling of the session's
    /// declarations has not reached the entity is told it now, ahead of its turn, so what is asked
    /// of the peer next is asked of one that holds it. A link told it already is told nothing.
    /// [`RedeclareRefusal::Undeclared`] for an entity that no longer stands; an engine that tells
    /// nothing ahead answers [`RedeclareRefusal::Unsupported`], the provided answer.
    #[cfg(feature = "replay-cache")]
    fn tell_entity_ahead(&self, _row: EntityRow) -> Result<(), RedeclareRefusal> {
        Err(RedeclareRefusal::Unsupported)
    }

    /// The settings of the subscriber or queryable `row` names, as samples and queries are
    /// matched by them now. [`ChangeRefusal::Undeclared`] for an entity that no longer stands,
    /// [`ChangeRefusal::NotOfKind`] for one of another kind; an engine that reads no standing
    /// entity's settings answers [`ChangeRefusal::Unsupported`], the provided answer.
    #[cfg(feature = "entity-change")]
    fn entity_settings(&self, _row: EntityRow) -> Result<EntitySettings, ChangeRefusal> {
        Err(ChangeRefusal::Unsupported)
    }

    /// Change the settings `change` states of the subscriber or queryable `row` names while it
    /// stands: its id, its key, its links and its callback stay, and a sample or a query matched
    /// once this returns is matched by the new settings. A peer told the entity is told what a
    /// declaration of the new settings would have told it: its declaration again under its id where
    /// a completeness moved or an origin admits a peer's traffic again, and its retraction where an
    /// origin no longer admits it, the entity standing to hear its session alone. A matching
    /// listener that counts the session's own entities is told a verdict the change moved.
    /// Refused, nothing changed, by [`ChangeRefusal`]; an engine that changes no standing entity
    /// answers [`ChangeRefusal::Unsupported`], the provided answer.
    #[cfg(feature = "entity-change")]
    fn change_entity(&self, _row: EntityRow, _change: SettingsChange) -> Result<(), ChangeRefusal> {
        Err(ChangeRefusal::Unsupported)
    }

    /// Retract the entity `row` names, of whichever kind, which the engine reads off its own
    /// record of the row. Returns once the callback the declaration was given has been let go of,
    /// its drop run, as zenoh-pico's undeclare waits for the callbacks in flight
    /// (`_z_sync_group_wait`), unless this thread delivers for this engine now
    /// ([`crate::EngineDeliveries::delivers_here`]: inside any callback of this session), which
    /// returns at once and leaves the callback to the call that ends last. From inside a callback of
    /// another session it waits. The engine keeps this, so every ABI over it means the same. A
    /// token's retraction tells the peers' liveliness subscribers it is gone. A matching listener
    /// on a filter is retracted here too, by the row its declaration answered
    /// ([`SessionApi::declare_filter_matching_listener`]), and so is a declaration watch
    /// ([`SessionApi::declare_decl_watch`]), whose sink is let go of as a callback is. Retracting one
    /// already retracted, or one never declared, does nothing. What it found of the entity is
    /// answered: [`Retraction::Closed`] for one a close ended, which an undeclaration made outside
    /// any callback returns from as it does from one it ended, after the entity's last call and
    /// its callback's drop, and [`Retraction::Unsent`] for one it ended whose retraction a client's
    /// link did not take.
    fn undeclare_entity(&self, row: EntityRow) -> Retraction;

    /// Let go of what `node` names once no delivery of this engine in flight can still reach it:
    /// the session's own list of deferred let-goes, for what a retraction made inside a callback
    /// of the session cannot let go of before that callback has returned. Run at once where no
    /// delivery of the engine is in flight, and otherwise where the last one in flight returns,
    /// with no lock of the engine held. `false`, running nothing, from an engine that keeps no
    /// such list, the provided answer: one whose callbacks run on threads of a runtime and are
    /// each held by a count that the last call to end lets go of, where what a callback reaches is held by that count and its caller lets go by
    /// it. The cooperative engine, whose session owns the memory its callbacks reach, keeps the list.
    ///
    /// # Safety
    /// `node` stands, unmoved, until its function has run, and is deferred once; its function
    /// may then be called on any thread.
    unsafe fn defer_let_go(&self, node: core::ptr::NonNull<crate::DeferredLetGo>) -> bool {
        let _ = node;
        false
    }

    /// Run what `node` names once the answer to the query `row` names is over: its callbacks returned,
    /// nothing keeps it, and its link took its Final, or will take none of this session any more. So
    /// what the program sends from there goes out behind the Final. Run with no lock of the engine
    /// held, on the thread that ended the answer or found it ended; the close of the session runs
    /// what waits still. Several nodes may wait for one query, and one node for several, run once for
    /// each; the engine allocates for none. A node may wait instead for the room to go on with the
    /// answer once a reply of it was refused for want of it, or for the end of an answer it leaves
    /// short, which is sent no Final ([`Awaited`](crate::Awaited)): one told
    /// [`AfterRefused::Over`](crate::AfterRefused::Over) of the first is told of no room any more: the
    /// answer is over, or its link is gone. While one waits for its room no clock ends what the link is
    /// owed, however long its peer takes nothing: its lease alone does. A node that puts what its program held
    /// back for the answer ([`AfterAnswer::putting`](crate::AfterAnswer::putting)) runs again for a put
    /// a link had no room for, once it has. One that waits for its turn alone
    /// ([`Awaited::Turn`](crate::Awaited::Turn)) is run for no end of any answer, on this thread before
    /// this returns where the turn is free. Refused, it runs nothing for that query
    /// ([`AfterRefused`](crate::AfterRefused)); an engine that keeps no such table answers each as
    /// over, the provided answer.
    ///
    /// # Safety
    /// `node` is new or was handed to this engine alone, and stands, unmoved, until its function has
    /// run for each query it was kept for, which may be on any thread.
    #[cfg(feature = "replay-cache")]
    unsafe fn after_answer(
        &self,
        _row: crate::QueryRow,
        _node: core::ptr::NonNull<crate::AfterAnswer>,
    ) -> Result<(), crate::AfterRefused> {
        Err(crate::AfterRefused::Over)
    }

    /// Give up the answer to the query `row` names before its end: it takes no reply from here, and its
    /// requester is told an error before the Final. The provided answer does nothing, of an engine that
    /// tells of no room.
    #[cfg(feature = "replay-cache")]
    fn give_up_answer(&self, _row: crate::QueryRow) {}

    /// Call `answers`, which goes on with the answer to the query `row` names, kept by its caller, as a
    /// queryable's callback answers one: what waits for a query ([`Self::after_answer`]) is run once
    /// `answers` returned and not from inside a reply of it, so `answers` may hold a lock such a run
    /// takes. The provided answer makes the call alone, of an engine that keeps nothing of the sort.
    #[cfg(feature = "replay-cache")]
    fn answer_kept(&self, _row: crate::QueryRow, answers: &mut dyn FnMut()) {
        answers();
    }

    /// Have `node` stand for the link the query `row` names came by
    /// ([`AfterLink`](crate::AfterLink)): while it does, the puts through the write filter `filter` left to
    /// the node (`WriteAsks::left_to_nodes`) pass that link over, and one its run makes goes there alone and answers
    /// `FanoutError::ComesBack` where the link has no room and `FanoutError::NotBegun` where it is not
    /// asked, for which the node runs again. It runs once
    /// the answer is over as well, whenever [`Self::link_again`] asks, and a last time as its link goes.
    /// Refused, as [`AfterRefused::NoLink`](crate::AfterRefused::NoLink) for a query no link the
    /// session puts on brought, nothing stands. The provided answer is that, of an engine that passes no
    /// link over.
    ///
    /// # Safety
    /// `node` was handed to this engine alone, and stands, unmoved, until its last run is over or it was
    /// let go of ([`Self::let_go_of_link`], `AfterLink::let_go_here`).
    #[cfg(feature = "replay-cache")]
    unsafe fn after_answer_link(
        &self,
        _row: crate::QueryRow,
        _node: core::ptr::NonNull<crate::AfterLink>,
        _filter: crate::FilterId,
    ) -> Result<(), crate::AfterRefused> {
        Err(crate::AfterRefused::NoLink)
    }

    /// Have `node`, kept by [`Self::after_answer_link`], run once more: on this thread before this
    /// returns, or by whoever runs it now, or once its link has the room it waits for. Refused as
    /// [`AfterRefused::Over`](crate::AfterRefused::Over) where it stands no more, the provided answer.
    #[cfg(feature = "replay-cache")]
    fn link_again(
        &self,
        _node: core::ptr::NonNull<crate::AfterLink>,
    ) -> Result<(), crate::AfterRefused> {
        Err(crate::AfterRefused::Over)
    }

    /// To how many links a put through the write filter `filter` would go now, those `left_by` passes
    /// over for a node not among them, each group's link once. The provided answer is of an engine
    /// that puts on none it can count.
    #[cfg(feature = "replay-cache")]
    fn links_a_put_reaches(
        &self,
        _filter: crate::FilterId,
        _left_by: Option<crate::LeftPut>,
    ) -> u32 {
        0
    }

    /// The word of the calling thread as the engine names the one a node's run is on, which
    /// `AfterLink::let_go_here` asks: zero, the provided answer, of an engine that runs none.
    #[cfg(feature = "replay-cache")]
    fn run_thread() -> usize
    where
        Self: Sized,
    {
        0
    }

    /// Let go of `node`, kept by [`Self::after_answer_link`], from outside its run: the puts its program
    /// gave up (`AfterLink::give_up`) are lost on its link. Refused as
    /// [`AfterRefused::Runs`](crate::AfterRefused::Runs) while another thread is in its run, and as
    /// [`AfterRefused::Over`](crate::AfterRefused::Over) where it stands no more, the provided answer.
    #[cfg(feature = "replay-cache")]
    fn let_go_of_link(
        &self,
        _node: core::ptr::NonNull<crate::AfterLink>,
    ) -> Result<(), crate::AfterRefused> {
        Err(crate::AfterRefused::Over)
    }

    /// Return once every let-go this engine owes has run: what it deferred
    /// ([`Self::defer_let_go`]), and a row it took out of its tables whose call or drop is still
    /// to come on another thread (a get its deadline retired while its last call runs). What an
    /// undeclaration made through the engine calls last, after its retractions, so it returns
    /// after the program's drops they lead to, as zenoh-pico's undeclare returns after its
    /// closure's dropper (`_z_sync_group_wait`). At once from inside a delivery of this engine
    /// ([`crate::EngineDeliveries::delivers_here`]), where the delivery runs them as it returns,
    /// as [`Self::undeclare_entity`] returns there. It may wait for the let-goes of other
    /// entities as well, never longer than the calls on other threads they wait on. The provided
    /// answer returns at once, for an engine that owes none: each let-go runs where its last
    /// holder lets it go, and each holder is joined by the undeclaration that lets it go.
    fn join_let_gos(&self) {}

    /// [`Self::undeclare_entity`], returning at once: a call of the entity's callback in flight
    /// on another thread runs to its end, and the callback is let go of as that call ends, as
    /// zenoh's undeclare returns unless it is asked to wait for the callbacks
    /// (`zenoh/src/api/subscriber.rs` @ `wait_callbacks: false,`); an ABI that is asked to
    /// waits on its own. The provided answer is [`Self::undeclare_entity`]'s, which is this one
    /// for an engine whose callbacks run on no thread but the one that retracts them.
    fn undeclare_entity_detached(&self, row: EntityRow) {
        let _ = self.undeclare_entity(row);
    }

    /// The words the ABI keeps beside the entity `row` names (a key loan and what it names its
    /// session by, [`KeyLoan`](wz_session_core::session_tables::KeyLoan)), where they lie in the
    /// engine's record of the entity: the engine lends the key in them as it makes the record
    /// ([`KeyLoan::lend`](wz_session_core::session_tables::KeyLoan::lend)), the ABI writes its own
    /// word, and they lie at one address while the entity stands. `None` for an entity retracted
    /// and one of a closed session; an engine whose records of a token keep no key may answer none
    /// for a token, whose key no door lends.
    fn entity_key_loan(
        &self,
        row: EntityRow,
    ) -> Option<core::ptr::NonNull<[usize; wz_session_core::session_tables::KEY_LOAN_WORDS]>>;

    /// The id the wire names the entity `row` names by, read off the engine's record of it: what
    /// zenoh-pico's `z_subscriber_id` and `z_queryable_id` answer, and an advanced subscriber's
    /// identity. `None` for an entity retracted, and for one of a closed session, which zenoh-pico
    /// answers as the null id. The provided answer is an engine's that names its entities by
    /// their ids ([`EntityRow::by_id`]).
    fn entity_id_of(&self, row: EntityRow) -> Option<EntityId> {
        if self.is_closed() {
            return None;
        }
        row.as_id()
    }

    /// The set of links the entity `row` names was declared on
    /// ([`SessionApi::declare_entity_on_link_set`]), read off the engine's record of it:
    /// [`LinkRestriction::Any`] for one declared on none. `None` from an engine that keeps no set
    /// in this build, which is the provided answer, for an entity retracted and for one of a closed
    /// session.
    fn entity_link_set(&self, row: EntityRow) -> Option<LinkRestriction> {
        let _ = row;
        None
    }

    /// Where the liveliness token `row` names stands with the peers of the links it may use
    /// ([`TokenState`]): which of the links that are up told their peer of it, whether one still
    /// owes it, and whether a refused send holds it back there. `None` from an engine with no such
    /// record in this build, which is the provided answer, for a token retracted and for one of a
    /// closed session.
    fn token_state(&self, row: EntityRow) -> Option<TokenState> {
        let _ = row;
        None
    }

    /// Publish `payload` on `keyexpr`, naming it on the wire as `wire` says, with `opts`. The
    /// count of deliveries, or why nothing could have carried it. The provided answer is
    /// [`crate::FanoutError::NoPush`], nothing sent, for an engine built without the Push: a
    /// feature adds what an engine must answer, never a method an engine of another crate's
    /// build lacks.
    #[cfg(feature = "push")]
    fn publish_on_wire_all(
        &self,
        keyexpr: &str,
        wire: &WireKey,
        payload: &[u8],
        opts: &wz_session_core::publish_options::PublishOptions,
    ) -> Result<usize, crate::FanoutError> {
        let _ = (keyexpr, wire, payload, opts);
        Err(crate::FanoutError::NoPush)
    }

    /// Send a plain Put on `keyexpr`, which the session's declaration `mapping_id` names whole,
    /// from `params`, to every link with no write filter asked: the plain way of an entity whose
    /// writes no filter holds back, as zenoh-c's publisher's are. `None`, nothing sent, when the
    /// put is not plain on this session (one of its own subscribers wants it, or a link stamps or
    /// judges what it sends); the caller then sends it the general way
    /// ([`Self::publish_on_wire_all`]), which answers what `Some` would have. The provided answer
    /// is `None`, for an engine whose general way is its only one.
    #[cfg(feature = "push")]
    fn put_plain_declared(
        &self,
        _keyexpr: &str,
        _mapping_id: wz_session_core::wire_id::ExprId,
        _payload: &[u8],
        _params: &PlainPutParams,
    ) -> Option<Result<usize, crate::FanoutError>> {
        None
    }

    /// Whether some peer negotiated shared memory, so that a payload put into shared memory is
    /// sent to someone as a descriptor. The provided answer is no, which is right for an engine
    /// with none.
    #[cfg(feature = "transport-shm")]
    fn has_shm_peer(&self) -> bool {
        false
    }

    /// [`Self::publish_on_wire_all`] for a payload that is a buffer of shared memory some owner of
    /// a segment holds: a peer that negotiated shared memory is sent the buffer's descriptor and
    /// any other the bytes it holds, and a subscriber of this session is handed the buffer. The
    /// provided answer is the bytes, which is right for an engine with no shared memory.
    #[cfg(all(feature = "transport-shm", feature = "push"))]
    fn publish_shm_on_wire_all(
        &self,
        keyexpr: &str,
        wire: &WireKey,
        payload: wz_session_core::extshm::ShmSendHandle,
        opts: &wz_session_core::publish_options::PublishOptions,
    ) -> Result<usize, crate::FanoutError> {
        self.publish_on_wire_all(keyexpr, wire, payload.bytes(), opts)
    }

    /// Send a plain Put through write filter `filter` on its entity's key, as the filter's record
    /// keeps it and names it on the wire, sent from `params`. The provided answer is
    /// [`crate::FanoutError::NoPush`], nothing sent, as [`Self::publish_on_wire_all`]'s is.
    #[cfg(feature = "push")]
    fn put_plain_filtered(
        &self,
        filter: FilterId,
        payload: &[u8],
        params: &PlainPutParams,
    ) -> crate::FilteredPut {
        let _ = (filter, payload, params);
        crate::FilteredPut::Sent(Err(crate::FanoutError::NoPush))
    }

    /// A bare put of the entity holding write filter `filter`, sent from the plan a take of that
    /// filter kept where one stands, as that take sent it, with nothing of the session taken but
    /// the place it is sent under; `None` where none stands, with nothing taken or sent. A plan
    /// stands for everything a bare put's door would judge (the session open and started, the
    /// entity's word saying nothing more than its row's `facts`), so a door asks for it before it
    /// judges the write, and sends one that finds none through [`Self::publish_filtered`]. The
    /// provided answer is `None`: an engine that keeps no plan.
    ///
    /// The put of a payload alone has this call of its own, apart from [`Self::publish_kept_own`],
    /// so that it is asked nothing of what a write may bring.
    #[cfg(feature = "push")]
    fn publish_kept(
        &self,
        filter: FilterId,
        payload: &[u8],
        facts: &wz_session_core::session_tables::FilterFacts,
    ) -> Option<Result<usize, crate::FanoutError>> {
        let _ = (filter, payload, facts);
        None
    }

    /// [`Self::publish_kept`] for a write that brings `own` ([`crate::FilteredWrite::Bare`]): it
    /// goes from the same plan, which stays as the entity's levels made it. The payload is read
    /// where it lies, in however many pieces.
    #[cfg(feature = "push")]
    fn publish_kept_own(
        &self,
        filter: FilterId,
        payload: &wz_session_core::byte_run::RunRef<'_>,
        facts: &wz_session_core::session_tables::FilterFacts,
        own: &wz_session_core::publish_options::KeptOwn<'_>,
    ) -> Option<Result<usize, crate::FanoutError>> {
        let _ = (filter, payload, facts, own);
        None
    }

    /// Whether a plan may stand for a write of write filter `filter`'s entity, read in one word with
    /// nothing taken: what a door asks before it makes a body its entity lays something under, so
    /// that a write no plan sends makes none for one. `true` is no promise, as the plan may be
    /// forgotten since. The provided answer is `false`: an engine that keeps no plan.
    #[cfg(feature = "push")]
    fn may_be_kept(&self, filter: FilterId) -> bool {
        let _ = filter;
        false
    }

    /// Whether write filter `filter` holds back a bare write of its entity, which is then answered
    /// `Suppressed` and counted as [`Self::publish_filtered`] counts one: what a door asks before it
    /// makes a body for a write nobody receives. The provided answer is `false`, which leaves the
    /// write to [`Self::publish_filtered`].
    #[cfg(feature = "push")]
    fn holds_back(&self, filter: FilterId) -> bool {
        let _ = filter;
        false
    }

    /// Publish what an entity holding write filter `filter` writes: the one entry a declared
    /// entity's put and delete go through. The filter's record keeps the entity's key and how the
    /// wire names it, as the entity was declared with them, so the
    /// caller keeps neither. Nothing is sent when the filter holds the write back
    /// (`Suppressed`, answered as a success as zenoh-pico answers it), nor for a filter the
    /// engine holds no more (`FanoutError::EntityGone`: its entity is). A write with options of its
    /// own (`FilteredWrite::Options`) goes the general way. A bare one (`FilteredWrite::Bare`)
    /// is decided by a take, which reads no plan ([`Self::publish_kept`] reads it), and goes as its
    /// filter's row keeps it: the plain way the row keeps
    /// ([`SessionApi::keep_write_filter_plain`]) where it is plain on the node, else it is answered
    /// `NotPlain`, nothing sent, and its caller, which knows all its entity's writes carry, sends
    /// it with options of its own. A write with options is never answered `NotPlain`. The provided
    /// answer is [`crate::FanoutError::NoPush`], nothing sent, as [`Self::publish_on_wire_all`]'s
    /// is.
    #[cfg(feature = "push")]
    fn publish_filtered(
        &self,
        filter: FilterId,
        payload: &[u8],
        write: crate::FilteredWrite<'_>,
    ) -> crate::FilteredPut {
        let _ = (filter, payload, write);
        crate::FilteredPut::Sent(Err(crate::FanoutError::NoPush))
    }

    /// Whether the session has a transport to carry a batch window: a face, or a listener that
    /// takes one. This is zenoh-pico's `_z_transport_get_common` being non-NULL, which its three
    /// `zp_batch_*` answer `_Z_ERR_TRANSPORT_NOT_AVAILABLE` for when it is not (a client whose
    /// link is gone, until it reconnects). The provided answer is `true`, for an engine with no
    /// notion of a session without a transport.
    fn has_transport(&self) -> bool {
        true
    }

    /// Take `step` on the batch window of each of the session's links (zenoh-pico's
    /// `zp_batch_start`, `zp_batch_flush` and `zp_batch_stop`): how many windows took it. One
    /// walk of the links for the three steps.
    fn batch_all(&self, step: BatchStep) -> usize;

    /// Ask the get `order` names, of every door, ABI and kind, by one issue: one leg per peer the
    /// engine reaches; for a query, one to the session's own queryables where its options admit
    /// them; for the liveliness tokens, each leg ended by its peer's DeclFinal, its timeout or the
    /// loss of its link, and its replies token declarations under the token's key, a get its
    /// timeout ended told as it says. The key is asked as the order gives it, a snapshot on the set
    /// of links it states ([`GetOrder::links`]), and a querier's get on the links its write filter
    /// decides ([`GetOrder::filter`]), which an engine that reads no scope reads as every link the get may
    /// use, as `session` and `off` ask. `callback` is the get's one [`crate::ReplyCallback`],
    /// which every leg hands its replies to: the engine drops it once, when the get is over, which
    /// is once its last leg ended and its issue returned, or within this call for a get that
    /// reached nobody or was refused; a get is over exactly when its callback is dropped. An
    /// engine that holds a callback per leg (a query asked of each face apart) counts its legs
    /// itself, as what holds the one. `token`, when the get can be cancelled, is what cancels it:
    /// the engine registers the get's fan on it before the get's first leg is asked, keeps the fan
    /// with the get's own record, and lets it go after the callback, so the token's cancel returns
    /// once the callback is dropped. A token whose cancel started already refuses the get
    /// ([`Refusal::Cancelled`]), nothing asked.
    ///
    /// The number of legs issued, `0` for a get that reached nobody (its destination admits
    /// nobody, or no link is up), which is over at once. A refused get issued no leg and sent
    /// nothing, and answers why: the session is closed; a peer or queryable it had to ask found no
    /// room in the table that holds the session's pending gets ([`Refusal::TableFull`]; where some
    /// found room, the legs that found it are issued); the key has no form within the bound
    /// ([`Refusal::KeyTooLong`]); the order states what this engine does not carry out
    /// ([`Refusal::NotHonoured`]: a set of links, or the one node a query is addressed to, which
    /// asked of every link would widen it); or the engine has no requesting end of the get's kind
    /// in this build ([`Refusal::NotBuilt`], the provided answer). A get whose request no link
    /// took, where a link was up to send it on, issued no leg either: its legs were ended at once,
    /// and it answers [`Refusal::Unavailable`], or [`Refusal::ExceedsCapacity`] for a request
    /// larger than the session sends.
    fn issue_get(
        &self,
        order: &GetOrder<'_>,
        token: Option<TokenRef>,
        callback: <Self::Callbacks as wz_session_core::callbacks::AbiCallbacks>::Reply,
    ) -> Result<usize, Refusal> {
        let _ = (order, token, callback);
        Err(Refusal::NotBuilt)
    }

    /// Whether this engine tells each get's callback how its get ended
    /// ([`crate::ReplyCallback::note_end`]): answered, timed out, cancelled or closed, as it
    /// retires the get. The provided answer is no, for an engine that keeps no end of a get apart
    /// from the drop of its callback.
    fn tells_get_ends(&self) -> bool {
        false
    }

    /// Whether a machine the engine holds as a column, refused a get for want of a row
    /// ([`Refusal::TableFull`]), is told once there is one, or that none came by the refused get's
    /// own deadline ([`crate::column::Entry::GetRoom`]): what the machine may wait for before it
    /// asks again. The provided answer is no, for an engine without columns or that tells nothing.
    fn tells_get_room(&self) -> bool {
        false
    }

    /// Whether the session reaches no other node now, so a get asks none, and tells the machines
    /// it holds as columns once it reaches one ([`crate::column::Entry::GetRoom`]): what a machine
    /// may wait for whose get is of no use until a node answers it. Read and noted at one instant,
    /// so a node reached after the answer is told of. The provided answer is no, for an engine
    /// without columns or that tells nothing.
    fn awaits_node(&self) -> bool {
        false
    }

    /// How many nodes the session came to reach so far, one that came again counted again: what
    /// [`Self::awaits_node_after`] is asked by. It wraps.
    fn nodes_came(&self) -> u32 {
        0
    }

    /// Whether the session came to reach no node since [`Self::nodes_came`] answered `since`, and
    /// tells the machines it holds as columns once it does, as [`Self::awaits_node`] does of a
    /// session that reaches none: what a machine may wait for that asked a node which went before it
    /// answered. With `by_ms`, an instant of [`Self::now_ms`], they are told by then that none came,
    /// as of a get refused for want of a row ([`Self::tells_get_room`]). The provided answer is that
    /// none came, for an engine without columns or that tells nothing.
    fn awaits_node_after(&self, since: u32, by_ms: Option<u64>) -> bool {
        let _ = by_ms;
        self.nodes_came() == since
    }

    /// The first node the links of the session's opening came to since [`Self::nodes_came`] answered
    /// `since`. The opening is what an open that waits for its links waits for, so for a session
    /// whose open returned before them these are the nodes a declaration made at its return would
    /// have found: a machine that asked the nodes reached as it was declared asks each of these
    /// too, once, and none that comes later. With [`Comers::Later`] a node that comes once the opening
    /// is over is one of them, for a machine whose get ran out of its time: one may always come. Read and
    /// noted at one instant. The provided answer is that none comes, for an
    /// engine that holds no machine.
    fn node_after(&self, since: u32, of: Comers) -> NextNode {
        let _ = (since, of);
        NextNode::Over
    }

    /// Whether the node `node` gave all of its answer to each get of `owner` that is in flight
    /// (`QueryAsk::owner`), each of its replies handed, while other nodes still owe theirs: what lets a
    /// machine that asked every node hand on what that node's publishers put, however long another says
    /// nothing. A node the session reached since [`Self::nodes_came`] answered `since` was not asked by
    /// what was asked then, and did not; with no `since` one that was asked nothing owes nothing, so the
    /// answer is whether no get of `owner` waits for that node. Where it answers later than this is asked, the machines held as
    /// columns are told, as of room for a get ([`crate::column::Entry::GetRoom`]). The provided answer is
    /// no, for an engine that does not tell one node's answer from another's: its machine waits for the
    /// get's end.
    fn node_answered(&self, owner: crate::GetsOwner, node: &[u8], since: Option<u32>) -> bool {
        let _ = (owner, node, since);
        false
    }

    /// How long, in milliseconds, an answer to a get of this session may say nothing before the
    /// machine that asked takes it for silent and asks once more for what is missing, or zero where
    /// none falls silent: a link that carries every datagram loses no Final, and a get over it ends
    /// with its answer. Over a group each may be lost, and the time is a piece of a member's lease,
    /// the session's keep-alive interval, in which a member that lives is heard. The provided answer
    /// is zero.
    fn silence_ms(&self) -> u32 {
        0
    }

    /// Tell the machines held as columns by `by_ms`, an instant of [`Self::now_ms`], as of room for
    /// a get ([`crate::column::Entry::GetRoom`]) whether or not one left: what a machine whose get
    /// may fall silent ([`Self::silence_ms`]) is walked by where no answer comes. The earliest instant
    /// asked for is kept, and told once. The provided answer tells nothing.
    fn tells_by(&self, by_ms: u64) {
        let _ = by_ms;
    }

    /// A number that moves as a link of the session comes up or goes, or a node it did not reach
    /// comes, by which [`Self::may_declare`] is asked.
    fn links_moved(&self) -> u64 {
        0
    }

    /// Whether word of what the node `node` declared may still be on its way, so a sample of it may
    /// come first: the peer of a link that reaches it, or of any where none does, did not end its
    /// initial declarations; or `node` is a client of the session or a peer the session is a client
    /// of, which may end none, and a link came up or went since [`Self::links_moved`] answered
    /// `since`; or `node` is a member of a group, which ends none either, and a node came since. Of
    /// a router it is no: what it passes on follows what it says. The provided answer is no, for an
    /// engine that knows none of it.
    fn may_declare(&self, node: &[u8], since: u64) -> bool {
        let _ = (node, since);
        false
    }

    /// Whether one queryable alone of the node `node` answers a get on `keyexpr`, as that node told this
    /// session: a link reaches it, it ended its initial declarations and tells each queryable by a
    /// declaration of its own, and one of those meets `keyexpr`. What it answers is then all its
    /// answer to the get, in the order that queryable gives it. The provided answer is no, for an
    /// engine that does not know it: its machine takes any node for one of several.
    fn one_answers(&self, node: &[u8], keyexpr: &str) -> bool {
        let _ = (node, keyexpr);
        false
    }

    /// Whether a liveliness token of another node, on a key that meets `keyexpr`, stands as the links
    /// of the session tell it: one told gone stands no more by the time its going is told. The provided
    /// answer is no, for an engine that does not know it: its machine takes a node for gone with any of
    /// its tokens.
    fn token_stands(&self, keyexpr: &str) -> bool {
        let _ = keyexpr;
        false
    }

    /// End every get asked for `owner` (`QueryAsk::owner`) that is still in flight, as
    /// a cancellation of each does: no reply of it is handed after, and each ends once, its
    /// callback let go of with the tag it kept. With `wait`, returns only once no call of them
    /// runs, as an undeclaration does; without, a call that runs ends them as it ends, for an owner
    /// that cancels from inside one of its own calls, which holds what another call of them waits
    /// for. A walk of the session's pending gets, made at an owner's undeclaration, which is rare.
    /// The provided answer ends none: an engine that finds no get by its owner lets each run to its
    /// end, which its owner reads closing.
    fn cancel_gets_of(&self, owner: crate::GetsOwner, wait: bool) {
        let _ = (owner, wait);
    }

    /// [`Self::issue_get`] of a query of the session whose VALUE is a buffer of shared memory
    /// some owner of a segment holds, as upstream's `get(..).payload(shm_buf)`: a peer that
    /// negotiated shared memory is sent the buffer's descriptor, any other its bytes, and a
    /// queryable of this session is handed the buffer. The value is `value` under the encoding
    /// `query` states, and not its payload. The provided answer asks with the bytes, which is right
    /// for an engine with no shared memory, and is what `Self::publish_shm_on_wire_all`'s is for
    /// a publication.
    #[cfg(feature = "transport-shm")]
    fn get_shm_on_wire(
        &self,
        keyexpr: &str,
        wire: &WireKey,
        query: &QueryAsk<'_>,
        value: wz_session_core::extshm::ShmSendHandle,
        token: Option<TokenRef>,
        callback: <Self::Callbacks as wz_session_core::callbacks::AbiCallbacks>::Reply,
    ) -> Result<usize, Refusal> {
        let order = GetOrder::plain(
            keyexpr,
            wire,
            GetOf::Query(query.with_payload(value.bytes())),
        );
        self.issue_get(&order, token, callback)
    }

    /// Answer the query `row` names with `answer`, naming what `from` names, as a responder of it
    /// built as its callback's is would stage it (the replies its parameters accept, its QoS, and
    /// `query_key`, the query's own key, which the caller holds), on the route it came in on:
    /// inside the query's callback on the calling thread, or after a program kept it
    /// ([`Self::keep_query`]), which one call serves alike. The engine's one way to a query's
    /// responder; a handler that writes into a responder answers through it by
    /// [`crate::answer_query`]. Refused as the responder refuses the answer (a reply keyed outside
    /// the query's key, [`ReplyError::KeyExprNotMatch`], unless the query accepts any), and with
    /// [`ReplyError::NoQuery`] when no callback of the query runs on the calling thread and no
    /// keep of it is held, which is the provided answer, of an engine that answers no query by its
    /// row. A closed session sends nothing and refuses the answer with
    /// [`ReplyError::SessionClosed`], and a query whose link has since been lost with
    /// [`ReplyError::NoRoom`], so an answer no one takes is told to its program.
    fn reply_query(
        &self,
        row: QueryRow,
        query_key: &str,
        answer: &QueryAnswer<'_>,
        from: ReplyFrom<'_>,
    ) -> Result<(), ReplyError> {
        let _ = (row, query_key, answer, from);
        Err(ReplyError::NoQuery)
    }

    /// Keep the query `row` names past its callback, which runs on the calling thread: one hold
    /// more of its `ResponseFinal`, until the row answered is released ([`Self::release_query`]).
    /// The row answered names the keep for its replies and its release. `Ok(None)`, keeping
    /// nothing, when no callback of the query runs on the calling thread, a keep made anywhere
    /// else coming after the Final it was meant to hold, which is the provided answer. Refused with
    /// [`Refusal::TableFull`] when the query's row holds as many keeps as a count holds, and
    /// [`Refusal::Closed`] for a closed session.
    fn keep_query(&self, row: QueryRow) -> Result<Option<QueryRow>, Refusal> {
        let _ = row;
        Ok(None)
    }

    /// Let go of one keep of the query `row` names: its last hold sends the query's
    /// `ResponseFinal` when its dispatch owes one. Each keep is released once; what a closed
    /// session keeps goes with its memory. The provided answer does nothing.
    fn release_query(&self, row: QueryRow) {
        let _ = row;
    }

    /// Hold `column` as the machine of the subscriber `row` names: from here every entry of the
    /// subscriber, its side subscriptions, its tokens, its gets (found by the column's place,
    /// their owner) and its jobs is walked through it under the lock the engine serializes the
    /// row's deliveries by, and what a walk keeps is handed on after that lock in the order kept
    /// ([`crate::column`]). The column stands until the row is retracted.
    ///
    /// The engine is the place's one owner from here ([`crate::column::ColumnLife`]): it holds
    /// `life` for each of its own reaches of the place (the row, each side row that carries the
    /// column where its form walks side rows at dispatch (`SubscriberSink::Column`), each get and
    /// each job the column owns, by owner, as `QueryAsk::owner` and
    /// [`crate::Tick::owner`] name it), each hold let go of where the engine lets that reach go,
    /// and the last runs the let-go once, with no lock of the engine held: at once, or once no
    /// delivery of the engine in flight can reach the place where the engine keeps that list
    /// ([`SessionApi::defer_let_go`]). A refusal takes no hold: the place stays its caller's. The
    /// provided answer holds none: an engine without columns refuses it with [`Refusal::NotBuilt`].
    ///
    /// # Safety
    /// `life` lies in the place the column names, stands, unmoved, until its let-go has run, and is
    /// handed to one attachment once, with no hold of it taken before.
    unsafe fn attach_column(
        &self,
        row: EntityRow,
        column: crate::column::Column,
        life: core::ptr::NonNull<crate::column::ColumnLife>,
    ) -> Result<(), Refusal> {
        let _ = (row, column, life);
        Err(Refusal::NotBuilt)
    }

    /// Walk the column of the subscriber `row` names with `entry`, one the engine does not
    /// dispatch through the row itself, as [`Self::attach_column`] walks those it does. Nothing
    /// for a row with no column, the provided answer's.
    fn walk_column(&self, row: EntityRow, entry: crate::column::Entry<'_>) {
        let _ = (row, entry);
    }

    /// The session's own zid, as its handshake carries it.
    fn session_zid(&self) -> SessionZid;

    /// The session's own zid, zero-padded to 16 bytes: [`Self::session_zid`] in the form a
    /// C ABI's id holds, so the two cannot disagree.
    fn zid(&self) -> [u8; 16] {
        self.session_zid().into_padded()
    }

    /// The engine's own clock, in whole milliseconds since an epoch of its choosing: monotonic,
    /// and the one its periodic jobs ([`Tickers::start_ticker`]) and its deadlines run on. A caller
    /// that measures how long ago it last heard of something (a source's retention, say) reads it
    /// here and compares two readings of this one engine, never with another clock.
    fn now_ms(&self) -> u64;

    /// The established peer with the least key at or past `from`, and its key: its zid and the
    /// role it announced, the role in its 2-bit wire form (0 router, 1 peer, 2 client), so the
    /// split between zenoh-pico's `z_info_routers_zid` and `z_info_peers_zid` is made at the ABI,
    /// where pico makes it. A link whose handshake has not completed is not listed.
    ///
    /// One peer a call, so a reader copies each identity out with nothing of the session held and
    /// acts on it (a C callback) after: [`crate::each_peer`] walks them, asking from `0` and then
    /// from each key answered plus one. The key is the engine's own. Where it is stable for the
    /// life of a peer's link, a walk reads each peer that stands throughout it once; where it is a
    /// position, a peer that goes during the walk may hide the one after it from that walk.
    fn next_peer(&self, from: u64) -> Option<(u64, PeerIdentity)>;

    /// Whether an established link of the session reaches the node `node` names, or, for a write
    /// that falls back to its groups (`falls_back`), a member of a group the session joined is that
    /// node: the test a write addressed to one node is answered sent to none by, which each C ABI
    /// makes as its write is. Asked at every such write, so it is one read of the session, not a
    /// walk of its peers.
    fn reaches_node(&self, node: &[u8], falls_back: bool) -> bool;

    /// The member with the least zid past `after`, or with the least of all for none, of the
    /// multicast groups the session joined, as its group's member table holds it, whatever role it
    /// announced: a node that several of the groups hold is one member, and stands while any of
    /// them holds it. zenoh-pico lists each of them as a peer of its multicast transport
    /// (`vendor/zenoh-pico/src/transport/multicast.c` @ `void _zp_multicast_fetch_zid(`). A
    /// group's members are not [`Self::next_peer`]'s, whose split by role is a link's. Read one at
    /// a time as [`Self::next_peer`] is ([`crate::each_group_member`]), past each zid answered, so
    /// a walk reads each node that stands throughout it once, whatever group it comes into or goes
    /// of meanwhile. An engine that joins no
    /// group has none, the provided answer.
    fn next_group_member(&self, after: Option<SessionZid>) -> Option<SessionZid> {
        let _ = after;
        None
    }

    /// Ask every multicast group the session joined to send its JOIN now, between two beacons,
    /// which then keeps its cadence from it (zenoh-pico's `zp_send_join`): how many groups were
    /// asked, `0` for a session that joined none. A closed session asks nothing and is refused
    /// ([`Refusal::Closed`]). An engine that joins no group asks none, the provided answer.
    fn send_join_on_groups(&self) -> Result<usize, Refusal> {
        Ok(0)
    }

    /// A snapshot of every established face: the peer's identity and the negotiated booleans of
    /// its transport, and the links under it. One entry for each transport a connectivity plane
    /// lists, a joined group's members included where the engine joins groups. A face whose
    /// handshake has not completed is not listed, as with
    /// [`crate::PeerLists::peer_identities`]. An engine built without the connectivity plane lists
    /// none, which is the provided answer.
    fn face_snapshots(&self) -> Vec<FaceSnapshot> {
        Vec::new()
    }

    /// The row at cursor `at` of the established faces' links: each face's links in order, the
    /// faces in the order [`Self::face_snapshots`] lists them; `None` past the last. A caller
    /// walks the faces by asking `0`, `1`, ... until `None`. The session's lock is held only
    /// while the one row is read, and the row is handed with its ends' locators written out of the
    /// engine's table ([`LinkTexts::read`]), so a caller may hand each to a program's callback
    /// between two calls. A face that comes up or goes down between two calls may be skipped or
    /// met twice: a reader that must miss none watches the faces
    /// ([`Self::watch_faces`]) before it walks them, and the watch's events cover the difference.
    /// Every engine answers it from its faces where it keeps them, one row read and nothing else:
    /// a reader walks every row, so a row read through a snapshot of every face made a walk cost
    /// the square of the faces. No answer is provided, so no engine falls back to one. An engine
    /// built without the connectivity plane lists none.
    fn face_link_at(&self, at: usize) -> Option<(FaceLinkRow, LinkTexts)>;

    /// [`Self::face_link_at`], with what the engine says of the link beside its row
    /// ([`crate::LinkFacts`]), read in the same hold. The provided answer states no fact
    /// ([`crate::LinkFacts::unstated`]), for an engine that keeps none.
    fn face_link_facts_at(&self, at: usize) -> Option<(FaceLinkRow, LinkTexts, crate::LinkFacts)> {
        self.face_link_at(at).map(|(row, texts)| {
            let facts = crate::LinkFacts::unstated(&row);
            (row, texts, facts)
        })
    }

    /// The session's links counted ([`crate::SessionLinkCounts`]), with no row read and no
    /// callback; nothing is counted of a closed session. An engine that holds its faces counts them
    /// in one hold, so the links it says are up were up at one moment. The provided answer, for an
    /// engine that counts none of its own, counts what [`Self::face_link_facts_at`] says of each,
    /// a link that comes up or goes down between two of which may be left out or counted twice.
    fn session_link_counts(&self) -> crate::SessionLinkCounts {
        let mut counts = crate::SessionLinkCounts::default();
        let mut at = 0;
        while let Some((_, _, facts)) = self.face_link_facts_at(at) {
            counts.count(&facts, 1);
            // No engine holds a row at `usize::MAX`, so the walk ends there.
            at = at.saturating_add(1);
        }
        counts
    }

    /// What the session tells of the endpoint its links are named by `slot` from
    /// ([`crate::EndpointFacts`]): how often it was tried, why the last try that came to no link did
    /// not, and whether it is up, read in one hold of the session with no callback, before any link
    /// of the session is up as after. `None` for a slot no endpoint of the session's is numbered by,
    /// and [`Refusal::Closed`] for a session its program closed: one that ended by itself answers
    /// until then. The provided answer is [`Refusal::NotBuilt`],
    /// for an engine that keeps no such record.
    #[cfg(feature = "call-cause")]
    fn endpoint_facts(
        &self,
        slot: wz_session_core::link_restriction::LinkSlot,
    ) -> Result<Option<crate::EndpointFacts>, Refusal> {
        let _ = slot;
        Err(Refusal::NotBuilt)
    }

    /// What the session counted since its open, with no callback ([`crate::SessionCounts`]),
    /// `None` for a closed session. The provided answer is `None`, for an engine that keeps no
    /// such counts.
    fn session_counts(&self) -> Option<crate::SessionCounts> {
        None
    }

    /// Tell `sink` each time a face comes up or goes down, from now on, and answer the id that
    /// stops it ([`Self::unwatch_faces`]). The sink runs where the session hands out its
    /// callbacks and never under the session's lock, so it may reach back into the session.
    /// Refused, with `sink` let go of, on a closed session, which no face comes up on, and with
    /// [`Refusal::NotBuilt`] by an engine built without the connectivity plane, which is the
    /// provided answer. An engine that tells its faces a row at a time answers it by gathering
    /// each face's rows into its snapshot (`wz_session_core::face::RowGathering`).
    fn watch_faces(&self, sink: FaceEventSink) -> Result<u64, Refusal> {
        let _ = sink;
        Err(Refusal::NotBuilt)
    }

    /// Tell `sink` each time a face comes up or goes down, from now on, a row at a time: each of
    /// its links in order, or the one row of a face with none, and answer the id that stops it
    /// ([`Self::unwatch_faces`]). Where the sink runs and when the watch is refused are as for
    /// [`Self::watch_faces`], and [`Refusal::TableFull`] by an engine whose table of watchers is
    /// at its bound. Each row carries the number of its change, in the session's order of its
    /// changes: an engine that writes its rows in place numbers them as
    /// it hands them out, with nothing allocated for an event, and one that tells snapshots
    /// numbers them in the record of its faces (`face_record`, a host's). The provided answer is
    /// [`Refusal::NotBuilt`], as for [`Self::watch_faces`].
    fn watch_face_rows(&self, sink: FaceRowSink) -> Result<u64, Refusal> {
        let _ = sink;
        Err(Refusal::NotBuilt)
    }

    /// Stop the face watch `id`, of snapshots or of rows: `true` when one was registered under
    /// it.
    fn unwatch_faces(&self, id: u64) -> bool {
        let _ = id;
        false
    }

    /// Tell `sink` what the peers of the session declare and retract of the kind `plane` names, on
    /// a key that intersects `key` (every key with none), on every link the session holds and
    /// every link that comes up later, until the row answered is retracted
    /// ([`SessionApi::undeclare_entity`], [`EntityRow::of_decl_watch`], [`crate::decl_watch`]).
    /// Refused, with `sink` let go of and nothing installed: [`Refusal::NotBuilt`] by an engine
    /// that does not watch, which is the provided answer (a watch that was taken and never told
    /// anything would read as peers that declare nothing), or by one built without the plane of
    /// the kind asked for; [`Refusal::Closed`] on a closed session; [`Refusal::TableFull`] when the
    /// session's table of observers of what a peer declares is at its bound
    /// (`MAX_DECL_OBSERVERS`); with a key, [`Refusal::KeyTooLong`] for one longer than the engine
    /// holds, and [`Refusal::NotBuilt`] for a plane whose retractions the engine cannot key (a
    /// retraction must be judged by the key it was declared on, or the watch would miss it).
    fn declare_decl_watch(
        &self,
        plane: DeclPlane,
        key: DeclWatchKey<'_>,
        sink: <Self::Callbacks as wz_session_core::callbacks::AbiCallbacks>::DeclWatch,
    ) -> Result<EntityRow, Refusal> {
        let _ = (plane, key, sink);
        Err(Refusal::NotBuilt)
    }

    /// Whether a link of the session may name a key otherwise than the [`WireKey`] an ABI hands
    /// over: the session holds key ids every node of the deployment shares, or a key-wire form
    /// other than `declared` is the session's or a link's. Each link then names the key as its
    /// own form says ([`names_on_link`](crate::names_on_link)), so an ABI that would send a
    /// declared id straight to every link (a declared publisher's plain put) goes the general
    /// way instead. The provided answer is no, an engine with none of it.
    #[cfg(feature = "key-wire-forms")]
    fn names_keys_by_link(&self) -> bool {
        false
    }

    /// The graph of each region the node's admin space answers a `linkstate` query for, as text
    /// by the region's name. An engine that holds no such graph lists none, which is the
    /// provided answer.
    fn linkstate_regions(&self) -> Vec<(String, String)> {
        Vec::new()
    }

    /// The locators this node's listeners actually got, without the loopback ones: where a
    /// neighbour can dial it. A node that listens on nothing, and an engine that listens on
    /// nothing at all, has none, which is the provided answer.
    fn listen_locators(&self) -> Vec<String> {
        Vec::new()
    }

    /// The next timestamp off this node's clock, strictly after the one before, or `None` for a
    /// node that holds no clock, which is the provided answer.
    fn node_timestamp(&self) -> Option<TimestampHint> {
        None
    }

    /// The wall clock's time as the session's own clock tells it, an NTP64 word: what a reader of
    /// the time asks where no stamp of the node's clock is its answer. `None`, the provided
    /// answer, from an engine whose wall clock is the host's, which the reader then reads itself.
    fn wall_ntp64(&self) -> Option<u64> {
        None
    }

    /// What the session's receive path has counted: the transport messages and how they were
    /// spaced, over every link under it, for the node's resource snapshot. `None` from an engine
    /// built without the `resource-snapshot` feature, which is the provided answer, and from one
    /// with no counter; a reader asks again for each snapshot and takes windows by subtraction,
    /// since every count is cumulative.
    fn message_reading(&self) -> Option<wz_session_core::resource_snapshot::BuildMessageReading> {
        None
    }

    /// Whether any connected peer is a ROUTER — zenoh-pico's `_z_session_has_router_peer`, the
    /// condition under which a peer-mode session sends Interests at all.
    fn has_router_peer(&self) -> bool;

    /// Hold a declaration of `keyexpr`, declaring it if no one holds it yet: the hold, a hold of
    /// this session's tables, which names its mapping id and its row. Refused when the session has
    /// no id left to give ([`Refusal::NoEntityId`]), no row or key room left, or is closed; and
    /// with [`Refusal::NotBuilt`] by an engine that names every key whole and holds no
    /// declaration.
    fn acquire_keyexpr(&self, keyexpr: &str) -> Result<KeyHold, Refusal>;

    /// [`Self::acquire_keyexpr`], and the mapping id the hold names, read while the session stands
    /// for the call: what a caller that keeps the id apart from the hold reads, with no read of the
    /// hold's row of its own.
    fn acquire_keyexpr_id(
        &self,
        keyexpr: &str,
    ) -> Result<(KeyHold, wz_session_core::wire_id::ExprId), Refusal> {
        let hold = self.acquire_keyexpr(keyexpr)?;
        // SAFETY: the hold is of this session's tables (`Self::acquire_keyexpr`), and the session
        // stands for the call, borrowed by it.
        let id = unsafe { hold.mapping_id() };
        Ok((hold, id))
    }

    /// Where the C ABI's objects keep their keys when the session keeps a key arena: each text
    /// once, in a block every holder counts, shared with any key of the same text the arena keeps.
    /// `None`, the provided answer, from an engine that keeps none, whose callers keep a copy of
    /// their own.
    fn key_arena(&self) -> Option<&dyn SessionKeys> {
        None
    }

    /// [`Self::acquire_keyexpr`] told to the links of `links` alone: a declaration of its own,
    /// apart from one of the same key on other links or on none, whose id only the peers behind
    /// those links are told, so an entity names its key by it only on links of that set. A set the
    /// engine cannot honour is refused as that statement ([`Refusal::NotHonoured`]), and nothing
    /// is declared.
    fn acquire_keyexpr_on(
        &self,
        keyexpr: &str,
        links: LinkRestriction,
    ) -> Result<KeyHold, Refusal> {
        LinksNotHonoured::unless_unrestricted(links)?;
        self.acquire_keyexpr(keyexpr)
    }
}

/// A write filter's answer link by link ([`SessionApi::write_filter_links`]): a bit for each
/// slot, as a set of links names a link by its slot, and a flag for the links no slot names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FilterLinks {
    /// The links whose peer declared what the filter counts on its key.
    pub matching: u64,
    /// Whether a link no slot names has such a peer.
    pub matching_unnamed: bool,
    /// The links a write of the filter's entity goes to now.
    pub routed: u64,
    /// Whether a write goes to a link no slot names.
    pub routed_unnamed: bool,
}

impl FilterLinks {
    /// Count the link of `slot`, `None` for one no slot names: whether its peer declared what the
    /// filter counts, and whether a write goes to it.
    pub fn note(&mut self, slot: Option<LinkSlot>, matching: bool, routed: bool) {
        match slot {
            Some(slot) => {
                let bit = 1u64 << slot.get();
                if matching {
                    self.matching |= bit;
                }
                if routed {
                    self.routed |= bit;
                }
            }
            None => {
                self.matching_unnamed |= matching;
                self.routed_unnamed |= routed;
            }
        }
    }
}

/// Where a liveliness token stands with the peers of its links ([`SessionApi::token_state`]):
/// a bit for each link that is up and whose peer was told the token, by its slot, a flag for such a
/// link no slot names, and what a link that is up and that the token may use still owes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TokenState {
    /// The links whose peer was told the token.
    pub told: u64,
    /// Whether a link no slot names was told it.
    pub told_unnamed: bool,
    /// Whether a link that is up and that the token may use has not told its peer of it yet.
    pub owed: bool,
    /// Whether such a link holds the token back on a send it refused: a paced replay's refused
    /// turn, retried at the pace. `false` from an engine that keeps no record of why.
    pub held_back: bool,
}

impl TokenState {
    /// Count the link whose slot's bit is `bit`, `0` for one no slot names, as one whose peer was
    /// told the token.
    #[inline]
    pub fn note_told(&mut self, bit: u64) {
        self.told |= bit;
        self.told_unnamed |= bit == 0;
    }
}

/// What holds a session's engine for as long as it is held, and reaches it without holding it
/// ([`Self::Handle`]): a count of an engine of the heap (`Arc`, reached by a `Weak`), or of one an
/// engine places in its session's own memory, reached through a row of a table of the process its
/// own crate keeps. What keeps an engine generic over this keeps either, so an
/// engine that takes no memory of the heap is not made to take it for its holders.
pub trait EngineHolder: Clone + Send + Sync + 'static + Deref<Target: SessionApi> {
    /// What reaches the engine without keeping it standing.
    type Handle: Clone + Send + Sync;

    /// A reach of the engine `this` holds.
    fn downgrade(this: &Self) -> Self::Handle;

    /// A holder of the engine `handle` reaches, while it can be: `None` once it can no longer.
    fn upgrade(handle: &Self::Handle) -> Option<Self>;

    /// Whether the session of the engine `handle` reaches has been closed, or is gone: what a
    /// reply asks before anything else. A holder whose handle tells it without reaching the
    /// engine answers so; the provided answer reaches it for the length of the question.
    fn handle_closed(handle: &Self::Handle) -> bool {
        Self::upgrade(handle).is_none_or(|engine| SessionApi::is_closed(&*engine))
    }

    /// Whether the two hold the same engine.
    fn ptr_eq(this: &Self, other: &Self) -> bool;

    /// Where the engine `this` holds lies, fixed while the engine stands: what a record that lies
    /// where no holder does names its session by (the key loan an entity's row keeps, which a
    /// door hands out a pointer to), read back by [`Self::hold_at`].
    fn address(this: &Self) -> core::ptr::NonNull<Self::Target>;

    /// A holder of the engine at `engine`, taken while one of its holders is left and its session
    /// is not closing: `None` once the session closed, so a record that names a session closed
    /// takes nothing of it.
    ///
    /// # Safety
    /// `engine` is what [`Self::address`] answered of a holder of this type, and a holder of that
    /// engine stands for the length of the call.
    unsafe fn hold_at(engine: core::ptr::NonNull<Self::Target>) -> Option<Self>;
}

impl<E: SessionApi + ?Sized> EngineHolder for Arc<E> {
    type Handle = Weak<E>;

    fn address(this: &Self) -> core::ptr::NonNull<E> {
        core::ptr::NonNull::from(&**this)
    }

    unsafe fn hold_at(engine: core::ptr::NonNull<E>) -> Option<Self> {
        // SAFETY: the caller's: the address is the value of an `Arc` a holder of which stands, so
        // the one read back here is let go of without its count being given back.
        let borrowed = core::mem::ManuallyDrop::new(unsafe { Arc::from_raw(engine.as_ptr()) });
        let held = Arc::clone(&borrowed);
        (!SessionApi::is_closed(&*held)).then_some(held)
    }

    fn downgrade(this: &Self) -> Weak<E> {
        Arc::downgrade(this)
    }

    fn upgrade(handle: &Weak<E>) -> Option<Self> {
        handle.upgrade()
    }

    fn ptr_eq(this: &Self, other: &Self) -> bool {
        Arc::ptr_eq(this, other)
    }
}

/// A child of its session that lies in its session's own places reads the engine without counting
/// it (`wz_own::Under`), so the engine's last holder is never one of its own children: the engine
/// retires each such child before its value goes (invariant I12 of docs/design/own-kernel.md), and
/// while the child stands the engine does. Its reach is itself, as a count's reach is a `Weak`.
impl<E: SessionApi> EngineHolder for wz_own::Under<E> {
    type Handle = Self;

    fn downgrade(this: &Self) -> Self {
        *this
    }

    /// A holder until the program's close, as a count's reach is one, past an end its links brought
    /// the session to as well: by I12 the engine stands while any child that holds a reach of it
    /// does, so the question is the session's alone.
    fn upgrade(handle: &Self) -> Option<Self> {
        (!SessionApi::is_let_go(&**handle)).then_some(*handle)
    }

    fn ptr_eq(this: &Self, other: &Self) -> bool {
        this.as_ptr() == other.as_ptr()
    }

    fn address(this: &Self) -> core::ptr::NonNull<E> {
        this.as_ptr()
    }

    unsafe fn hold_at(engine: core::ptr::NonNull<E>) -> Option<Self> {
        // SAFETY: the caller's: the address is of an engine a child holding it stands for, and
        // what is made of it here is held by such a child alone, retired with it before the
        // engine goes (I12).
        let under = unsafe { wz_own::Under::of(engine) };
        (!SessionApi::is_closed(&*under)).then_some(under)
    }
}

#[cfg(test)]
mod filter_links_tests {
    use super::{FilterLinks, TokenState};
    use wz_session_core::link_restriction::LinkSlot;

    /// Each link is counted in its slot's bit of the set it belongs to, a link no slot names in its
    /// flag, and neither answer touches the other. Turned red by a bit at the wrong place, or by a
    /// match counted as a route.
    #[test]
    fn each_link_is_counted_in_its_slots_bit_and_an_unnamed_one_in_its_flag() {
        let mut links = FilterLinks::default();
        links.note(LinkSlot::new(0), true, false);
        links.note(LinkSlot::new(33), false, true);
        links.note(LinkSlot::new(63), true, true);
        assert_eq!(links.matching, 1 | (1 << 63));
        assert_eq!(links.routed, (1 << 33) | (1 << 63));
        assert!(!links.matching_unnamed && !links.routed_unnamed);
        links.note(None, true, false);
        assert!(links.matching_unnamed && !links.routed_unnamed);
        links.note(None, false, true);
        assert!(links.matching_unnamed && links.routed_unnamed);
        assert_eq!(
            links.matching,
            1 | (1 << 63),
            "an unnamed link names no slot"
        );
    }

    /// A link told a token is its slot's bit, and one no slot names the flag alone. Turned red by
    /// a slot's bit that sets the flag, or an unnamed link counted in a slot.
    #[test]
    fn a_told_link_is_its_slots_bit_and_an_unnamed_one_the_flag() {
        let mut state = TokenState::default();
        state.note_told(1 << 1);
        state.note_told(1 << 32);
        assert_eq!(state.told, (1 << 1) | (1 << 32));
        assert!(!state.told_unnamed);
        state.note_told(0);
        assert!(state.told_unnamed);
        assert_eq!(
            state.told,
            (1 << 1) | (1 << 32),
            "an unnamed link names no slot"
        );
        assert!(!state.owed && !state.held_back, "telling owes nothing");
    }
}
