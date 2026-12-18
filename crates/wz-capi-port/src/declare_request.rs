// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! One request for the declaration of an entity on its own key: [`DeclareRequest`], which a
//! declaring door reads its arguments into and [`crate::SessionApi::declare_entity`] carries out, and
//! [`FilteredRequest`] for an entity that writes through a write filter (a publisher, a querier),
//! which [`crate::SessionApi::declare_filtered`] carries out with the same key step.
//!
//! A door states what its ABI's reference library states of an entity: its kind, its key, how
//! much of the key the entity's own declaration covers, the declaration the caller holds when its
//! key is one, and the kind's own facts. The engine does the declaration's work in one body for
//! every kind: the key's declaration, whole or up to its non-wild prefix, then the entity's row,
//! which takes over the hold the key's declaration took. So no door declares a key, hands a hold
//! or gives one back, and no hold of the declaration is taken twice.

use core::ptr::NonNull;
use wz_session_core::callbacks::AbiCallbacks;
use wz_session_core::declare_form::{InterestAsk, RetractionKey};
use wz_session_core::key_gate::{EntityKind, CLOSED_BUILT};
use wz_session_core::keyexpr_canon::KeyexprDialect;
use wz_session_core::limit_binding::Quota;
use wz_session_core::link_restriction::EntityLinks;
use wz_session_core::locality::Locality;
use wz_session_core::row_callback::{EntityCallback, ListenerKind};

use wz_session_core::publish_options::QosLevels;
use wz_session_core::session_tables::{KeyexprRef, ListenerAsk, KEY_LOAN_WORDS};
use wz_session_core::session_zid::SessionZid;
use wz_session_core::wire_id::EntityId;

use crate::{
    Declared, EngineCallbacks, EntityRow, FilterId, FilterPlane, KeyHold, KeyView, PortCallbacks,
    Refusal, SessionApi, WireKey,
};

pub use wz_session_core::session_tables::own_key::{non_wild_prefix, HeldDeclaration, OwnPrefix};

/// The callbacks an order of an engine's callback set holds, a kind's only where the port states
/// that kind (`queryable`, `liveliness`): elsewhere the kind's type is
/// [`core::convert::Infallible`], so an order of it cannot be made and every arm that reads it is
/// left out of the build.
pub trait OrderCallbacks {
    /// A queryable's.
    type Queryable;
    /// A liveliness subscriber's.
    type Liveliness;
    /// What stands for a liveliness token, which calls nothing.
    type Token;
}

impl<A: EngineCallbacks> OrderCallbacks for A {
    #[cfg(feature = "queryable")]
    type Queryable = <A as AbiCallbacks>::Queryable;
    #[cfg(not(feature = "queryable"))]
    type Queryable = core::convert::Infallible;
    #[cfg(feature = "liveliness")]
    type Liveliness = <A as AbiCallbacks>::Liveliness;
    #[cfg(not(feature = "liveliness"))]
    type Liveliness = core::convert::Infallible;
    #[cfg(feature = "liveliness")]
    type Token = ();
    #[cfg(not(feature = "liveliness"))]
    type Token = core::convert::Infallible;
}

/// The callback an order hands the entity's row, of the callback set `A`.
pub type OrderCallback<A> = EntityCallback<
    <A as AbiCallbacks>::Sample,
    <A as OrderCallbacks>::Liveliness,
    <A as OrderCallbacks>::Token,
    <A as OrderCallbacks>::Queryable,
>;

/// The entity a declaration makes, as the row the engine keeps of it: its kind and the facts only
/// that kind states (what a door states of the entity past its key, [`DeclareRequest::order`]),
/// and its callback, which goes with its row, or with the refusal. The door that declares the
/// entity knows its kind and makes the order of it (`Self::subscriber` and its kin), so an
/// engine reads the kind as data ([`Self::ask`]) and moves the order into its row whole
/// ([`Self::into_ask`]); an engine that keeps a body per kind takes it apart by kind
/// ([`Self::into_kind`]).
///
/// A kind beside the subscriber is made only in a build with its capability (`queryable`,
/// `liveliness`), so an order no engine of the build serves cannot be made. An engine refuses a
/// kind it does not serve, which another crate of the same build may have turned on.
///
/// Its callbacks are of the callback set `A` of the engine the order is handed to
/// ([`SessionApi::Callbacks`]): the port's own unless the engine names another.
pub struct EntityOrder<A: EngineCallbacks = PortCallbacks>(ListenerAsk<OrderCallback<A>>);

impl<A: EngineCallbacks> EntityOrder<A> {
    /// A subscriber receiving the publications `allowed_origin` admits, handing them to `sink`.
    pub const fn subscriber(allowed_origin: Locality, sink: A::Sample) -> Self {
        Self(ListenerAsk::subscriber(allowed_origin, sink))
    }

    /// A queryable answering the queries `allowed_origin` admits, handing them to `sink`: whether
    /// its declaration says it answers `complete`ly, and whether it answers for a history cache
    /// (an advanced publisher's cache, a replay publisher's), which an engine that keeps rows for
    /// caches (`MAX_HISTORY_QUERYABLES`) counts there and one that keeps none counts as any
    /// queryable.
    #[cfg(feature = "queryable")]
    pub const fn queryable(
        allowed_origin: Locality,
        complete: bool,
        history: bool,
        sink: A::Queryable,
    ) -> Self {
        Self(ListenerAsk::queryable(
            allowed_origin,
            complete,
            history,
            sink,
        ))
    }

    /// The order of a queryable, marked a history cache's; an order of another kind as it was.
    #[cfg(feature = "queryable")]
    pub fn history_cache(self) -> Self {
        Self(self.0.history_cache())
    }

    /// A liveliness token.
    #[cfg(feature = "liveliness")]
    pub const fn token() -> Self {
        Self(ListenerAsk::token(()))
    }

    /// A liveliness subscriber handing the tokens' changes to `sink`, the tokens already alive
    /// first with `history`.
    #[cfg(feature = "liveliness")]
    pub const fn liveliness_subscriber(history: bool, sink: A::Liveliness) -> Self {
        Self(ListenerAsk::liveliness_subscriber(history, sink))
    }

    /// The order as the row reads it: its kind and its facts.
    pub const fn ask(&self) -> &ListenerAsk<OrderCallback<A>> {
        &self.0
    }

    /// The order as the row keeps it, its callback to be made into the row's.
    pub fn into_ask(self) -> ListenerAsk<OrderCallback<A>> {
        self.0
    }

    /// The kind the session's key gate admits the entity's key in: `None` for a liveliness
    /// subscriber, whose key is an Interest's pattern and no data key, as the gate's note says of a
    /// query's selector.
    pub fn gated_kind(&self) -> Option<EntityKind> {
        match self.0.kind() {
            ListenerKind::Samples => Some(EntityKind::Subscriber),
            ListenerKind::Queries => Some(EntityKind::Queryable),
            ListenerKind::Token => Some(EntityKind::LivelinessToken),
            _ => None,
        }
    }

    /// The order taken apart by its kind, for an engine that keeps a body per kind.
    pub fn into_kind(self) -> OrderKind<A> {
        let ask = self.0;
        let allowed_origin = ask.origin();
        #[cfg(feature = "queryable")]
        let complete = ask.complete();
        #[cfg(any(feature = "queryable", feature = "liveliness"))]
        let history = ask.history();
        match ask.into_callback() {
            EntityCallback::Samples(sink) => OrderKind::Subscriber {
                allowed_origin,
                sink,
            },
            #[cfg(feature = "queryable")]
            EntityCallback::Queries(sink) => OrderKind::Queryable {
                complete,
                history,
                allowed_origin,
                sink,
            },
            #[cfg(not(feature = "queryable"))]
            EntityCallback::Queries(never) => match never {},
            #[cfg(feature = "liveliness")]
            EntityCallback::Token(()) => OrderKind::Token,
            #[cfg(feature = "liveliness")]
            EntityCallback::Tokens(sink) => OrderKind::LivelinessSubscriber { history, sink },
            #[cfg(not(feature = "liveliness"))]
            EntityCallback::Token(never) | EntityCallback::Tokens(never) => match never {},
        }
    }
}

/// An order taken apart by its kind ([`EntityOrder::into_kind`]): each kind with the facts only
/// it states. A kind beside the subscriber is a variant only in a build with its capability
/// (`queryable`, `liveliness`). A crate that matches it keeps an arm for the kinds it does not
/// serve, which another crate of the same build may have turned on.
#[non_exhaustive]
pub enum OrderKind<A: EngineCallbacks = PortCallbacks> {
    /// A subscriber.
    Subscriber {
        /// Whose publications it receives.
        allowed_origin: Locality,
        /// Its callback, let go of with its row, or with the refusal.
        sink: A::Sample,
    },
    /// A queryable.
    #[cfg(feature = "queryable")]
    Queryable {
        /// Whether its declaration says it answers completely.
        complete: bool,
        /// Whether it answers for a history cache ([`EntityOrder::queryable`]).
        history: bool,
        /// Whose queries it answers.
        allowed_origin: Locality,
        /// Its callback, let go of with its row, or with the refusal.
        sink: A::Queryable,
    },
    /// A liveliness token.
    #[cfg(feature = "liveliness")]
    Token,
    /// A liveliness subscriber.
    #[cfg(feature = "liveliness")]
    LivelinessSubscriber {
        /// Whether the tokens already alive are delivered first.
        history: bool,
        /// Its callback, let go of with its row, or with the refusal.
        sink: A::Liveliness,
    },
}

// The witness that a build with neither capability states a subscriber alone: the binding below is
// irrefutable only while that holds, so such a build that could state another kind fails here.
#[cfg(not(any(feature = "queryable", feature = "liveliness")))]
impl<A: EngineCallbacks> EntityOrder<A> {
    /// The subscriber the order states: whose publications it receives, and its callback.
    pub fn into_subscriber(self) -> (Locality, A::Sample) {
        let OrderKind::Subscriber {
            allowed_origin,
            sink,
        } = self.into_kind();
        (allowed_origin, sink)
    }
}

/// The kind of the entity that writes through a write filter counting `plane`, as the session's
/// key gate admits its key: a publisher, or a querier.
pub fn writer_kind(plane: FilterPlane) -> EntityKind {
    match plane {
        FilterPlane::Subscribers => EntityKind::Publisher,
        FilterPlane::Queryables { .. } => EntityKind::Querier,
    }
}

/// The session's key gate asked (`ask`, the engine's [`crate::SessionApi::admit_declared`]) of a local
/// declaration of `kind`, before anything of it is declared or told: the entity refused for a key
/// the gate does not admit in that role. Asked only where `closed_built` (the closed key set is
/// compiled in, [`CLOSED_BUILT`]), whose gate may refuse; elsewhere a gate admits every key and the
/// engine's lock is not taken for it. A kind of `None` is not asked.
fn admitted(
    closed_built: bool,
    kind: Option<EntityKind>,
    ask: impl FnOnce(EntityKind) -> Result<(), Refusal>,
) -> Result<(), DeclareRefusal> {
    match kind {
        Some(kind) if closed_built => ask(kind).map_err(DeclareRefusal::Entity),
        _ => Ok(()),
    }
}

/// What a declaring door asks of the engine for one entity ([`crate::SessionApi::declare_entity`]),
/// its callback of the engine's callback set `A`.
pub struct DeclareRequest<'a, A: EngineCallbacks = PortCallbacks> {
    /// The entity's key, read where the caller keeps it for the call.
    pub keyexpr: &'a str,
    /// How much of the key the entity's own declaration covers.
    pub own: OwnPrefix,
    /// The declaration the caller's key is on this session, when it is one.
    pub held: Option<HeldDeclaration>,
    /// The key the entity is announced on when its own declaration is not: the caller's key, as
    /// zenoh-pico announces a subscriber. `None` announces it on its own declaration, as
    /// zenoh-pico announces a queryable, a token and a liveliness subscriber's Interest.
    pub announced_on: Option<WireKey>,
    /// Whether its undeclaration names its own key beside its id. A token's names the key it was
    /// announced on, and a liveliness subscriber's Interest ends by its id alone whatever this says.
    pub retracts_naming_key: bool,
    /// The links the entity may use (policy `entity-link-restriction`) and the rule they are
    /// read by, which the door admitted by the session's policy: every link for a door that states
    /// none. A statement the engine cannot honour refuses the declaration
    /// ([`crate::SessionApi::declare_entity_on_links`]).
    pub links: EntityLinks,
    /// The kind of entity, and what it alone states; its callback goes with its row, or with the
    /// refusal.
    pub order: EntityOrder<A>,
}

/// Why [`crate::SessionApi::declare_entity`] declared nothing, by the step that refused: an ABI
/// answers a refused declaration of the key at the key's own door, and a refused entity at the
/// entity's. Either way nothing is held and nothing stays declared, and the callback the request
/// carried has been let go of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclareRefusal {
    /// The declaration of the entity's own key: a key longer than a row of the session holds
    /// ([`Refusal::KeyTooLong`]), or one the session refused to declare.
    Key(Refusal),
    /// The entity itself, its key's declaration given back.
    Entity(Refusal),
    /// The entity's own id, which an entity numbered apart from its row takes between its key
    /// and its write filter ([`crate::SessionApi::declare_filtered`]): the session has handed out
    /// every one. Its key's declaration given back.
    Id,
}

/// When a write filter asks the peers, through an Interest on its entity's key, whether anything
/// there would receive what the entity sends: the declaring ABI's reference library's rule by the
/// session's role, which the door knows and the engine does not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterestRule {
    /// Always, for one answer aggregated over the key: zenoh-pico's client.
    Aggregated,
    /// Only while some peer of the session is a router, for answers one by one: zenoh-pico's
    /// peer, which otherwise learns what its peers volunteer.
    WhileRouterPeer,
    /// Always, for answers one by one: zenoh's publisher, whose declaration asks every face for
    /// what stands on its key and what comes (`zenoh/src/api/session.rs` @
    /// `fn declare_publisher_inner`).
    OneByOne,
    /// Never: the entity sends to its own session alone, which no peer's declaration reaches.
    Never,
}

impl InterestRule {
    /// The Interest asked on `keyexpr` named as `wire` names it, or `None` for none (zenoh-pico's
    /// `_z_add_interest` and the flags `_z_write_filter_create` gives it). `router_peer` is read
    /// only where the rule asks it.
    pub fn ask<'k>(
        self,
        router_peer: impl FnOnce() -> bool,
        keyexpr: &'k str,
        wire: &'k WireKey,
    ) -> Option<InterestAsk<'k>> {
        let aggregate = match self {
            Self::Aggregated => true,
            Self::WhileRouterPeer if router_peer() => false,
            Self::OneByOne => false,
            Self::WhileRouterPeer | Self::Never => return None,
        };
        let (mapping_id, suffix) = wire.names_in(keyexpr);
        Some(InterestAsk {
            mapping_id,
            suffix,
            aggregate,
        })
    }
}

/// The write filter [`crate::SessionApi::declare_write_filter_on_link_set`] declares, as
/// [`crate::SessionApi::declare_write_filter`]'s arguments name it: what it counts, its key, the
/// declaration the key is named by, its Interest, whose declarations count, and the schema its
/// record keeps.
#[derive(Clone, Copy)]
pub struct FilterOrder<'a> {
    /// What the filter counts.
    pub plane: FilterPlane,
    /// The entity's key.
    pub keyexpr: &'a str,
    /// The key as the wire names it, with the declaration the record holds.
    pub wire: &'a WireKey,
    /// The Interest the filter asks, `None` for one it does not ask.
    pub ask: Option<InterestAsk<'a>>,
    /// Where the filter's entity sends, which says whose declarations count
    /// ([`crate::SessionApi::declare_write_filter`]).
    pub destination: Locality,
    /// The schema of the encoding the entity is declared with.
    pub schema: Option<&'a [u8]>,
}

/// What a door declaring an entity that writes through a write filter asks of the engine
/// ([`crate::SessionApi::declare_filtered`]): zenoh-pico's `_z_declare_publisher` and
/// `_z_declare_querier`, whose entity's own declaration covers the whole key.
pub struct FilteredRequest<'a> {
    /// The entity's key, read where the caller keeps it for the call.
    pub keyexpr: &'a str,
    /// The declaration the caller's key is on this session, when it is one.
    pub held: Option<HeldDeclaration>,
    /// What the filter counts: subscribers for a publisher, queryables for a querier.
    pub plane: FilterPlane,
    /// When the filter asks the peers.
    pub interest: InterestRule,
    /// Where the entity sends, which says whose declarations its filter counts
    /// ([`crate::SessionApi::declare_write_filter`]).
    pub destination: Locality,
    /// The schema of the encoding the entity is declared with, which the filter's record keeps
    /// ([`crate::SessionApi::filter_schema`]); `None` for none.
    pub schema: Option<&'a [u8]>,
    /// The links every write of the entity is limited to (policy `entity-link-restriction`),
    /// which the door admitted by the session's policy and the filter's record keeps from its
    /// declaration ([`crate::SessionApi::declare_write_filter_on_links`]), with the rule they are
    /// read by: every link for a door that states none.
    pub links: EntityLinks,
    /// The one node every write of the entity is addressed to (policy `targeted-publication`),
    /// which the door admitted by the session's policy and the filter's record keeps
    /// ([`crate::SessionApi::address_write_filter`]): `None` for every node.
    pub node: Option<SessionZid>,
    /// The levels a write of the entity that brings nothing of its own is sent the plain way with,
    /// which the filter's row keeps where a declaration names the whole key
    /// ([`crate::SessionApi::keep_write_filter_plain`]): `None` for the general way, which an
    /// entity addressed to one node takes.
    pub plain: Option<QosLevels>,
    /// The dialect whose canonical form of `keyexpr` the entity is declared on, kept where the
    /// session keeps its keys and read back by the entity's key: a text its door found has one and
    /// is not in it. `None` for a text declared as it is, in canon form or as given; `held` names
    /// no declaration of a text declared in its form, as the caller's declaration covers the text.
    pub canon: Option<KeyexprDialect>,
}

/// What [`crate::SessionApi::declare_filtered`] answers: the filter the entity writes through, the
/// entity's own id, and its key as the filter's record keeps it and as the wire names it.
///
/// The filter and the id are two facts, as zenoh-pico's entity keeps its `_filter` and its `_id`:
/// a write reaches the filter's row by its handle, which the id, a number the wire carries, is
/// not.
pub struct DeclaredFiltered {
    /// The write filter, by which every write of the entity and its undeclaration reach the
    /// filter's row.
    pub filter: FilterId,
    /// The entity's own id, taken after its key's declaration and before its filter's Interest.
    pub entity: EntityId,
    /// The entity's key, where the filter's record keeps it ([`Declared::key`]).
    pub key: KeyView,
    /// The declaration every write of the entity names its whole key by on the wire, with the row
    /// it lies at; the id `0` when nothing covers the key, which a write then names by its text.
    /// It holds nothing: the filter's record holds the declaration.
    pub own: KeyexprRef,
    /// The words the door writes the loan of the entity's key in, where the filter's record keeps
    /// them ([`crate::SessionApi::filter_key_loan`]); the entity's id is written in its facts
    /// ([`crate::SessionApi::filter_facts`]) and its plain way kept before the answer.
    pub loan: NonNull<[usize; KEY_LOAN_WORDS]>,
}

/// A declaration's key step as its request states it, before anything is declared: how much of
/// the key the entity's own declaration covers, and the declaration that covers it already, when
/// one does. Every engine's key step reads it, whether the engine declares the key under a take of
/// its own ([`crate::SessionApi::acquire_keyexpr_on`]) or with the entity, under one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnKeyStep<'k> {
    /// The part of the key the entity's own declaration covers.
    pub prefix: &'k str,
    /// The key past it.
    pub rest: &'k str,
    /// The declaration that covers `prefix` already: the id `0` for an empty prefix, which
    /// declares nothing, and the caller's when it covers exactly `prefix`. `None` when `prefix`
    /// is to be declared.
    pub named: Option<KeyexprRef>,
}

impl<'k> OwnKeyStep<'k> {
    /// The key step of `keyexpr` up to `own`, the caller holding `held`. Refused for a key longer
    /// than `longest`, a row of the session ([`crate::SessionApi::longest_key`]), before anything is
    /// declared, so that no declaration is sent for an entity the session cannot keep.
    pub fn of(
        longest: Quota,
        keyexpr: &'k str,
        own: OwnPrefix,
        held: Option<HeldDeclaration>,
    ) -> Result<Self, Refusal> {
        let wz_session_core::session_tables::own_key::OwnCut {
            prefix,
            rest,
            named,
        } = wz_session_core::session_tables::own_key::OwnCut::of(longest, keyexpr, own, held)?;
        Ok(Self {
            prefix,
            rest,
            named,
        })
    }

    /// The entity's own declaration: the one that names the prefix already, or the one `declare`
    /// makes of it, holding it once, which hold the entity's row takes over.
    #[inline(always)]
    pub fn resolve<E>(
        self,
        declare: impl FnOnce(&'k str) -> Result<KeyexprRef, E>,
    ) -> Result<OwnDeclaration<'k>, E> {
        Ok(match self.named {
            Some(declaration) => OwnDeclaration::named(declaration, self.rest, false),
            None => OwnDeclaration::named(declare(self.prefix)?, self.rest, true),
        })
    }
}

/// The declaration of an entity's own key, as the request's key step left it
/// ([`OwnKeyStep::resolve`]).
pub struct OwnDeclaration<'k> {
    /// The declaration, the id `0` for none.
    declaration: KeyexprRef,
    /// The key past what the declaration covers, cut once by the key step so that naming it on
    /// the wire and in the retraction reads no boundary of the text again.
    rest: &'k str,
    /// Whether the key step took a hold of the declaration, which the entity's row takes over;
    /// not where the caller's key holds it for the call or nothing is declared.
    handed: bool,
}

impl<'k> OwnDeclaration<'k> {
    /// `declaration` as the entity's own, `rest` the key past it, where an engine's tables made
    /// the key step under the declaration's own take and say whether it took the hold the entity's
    /// row takes over (`handed`).
    pub fn named(declaration: KeyexprRef, rest: &'k str, handed: bool) -> Self {
        Self {
            declaration,
            rest,
            handed,
        }
    }

    /// The declaration, the id `0` for none.
    pub fn declaration(&self) -> KeyexprRef {
        self.declaration
    }

    /// Whether the key step took the hold the entity's row takes over.
    pub fn handed(&self) -> bool {
        self.handed
    }

    /// `wire`, stating this declaration as the entity's own at its row: handing the entity's row
    /// the hold the key step took, or naming the caller's, of which the row takes a hold of its
    /// own.
    pub fn owning_in(&self, mut wire: WireKey) -> WireKey {
        self.own_in(&mut wire);
        wire
    }

    /// State this declaration as the entity's own in `wire`, where it lies, as
    /// [`Self::owning_in`] does.
    pub fn own_in(&self, wire: &mut WireKey) {
        wire.own_in_place(self.declaration, self.handed);
    }

    /// zenoh-pico's `_z_declared_keyexpr_alias_to_wire` of the entity's own key: the
    /// declaration's id and the rest of the key, named by its length, or the literal when
    /// nothing covers it.
    pub fn wire(&self) -> WireKey {
        if self.declaration.id == 0 {
            return WireKey::literal();
        }
        WireKey::aliased_tail(self.declaration.id, self.rest.len()).at_row(self.declaration.row)
    }

    /// The entity's own key as its retraction names it: the declaration and the rest of the
    /// key, or the literal when nothing covers it.
    pub fn retraction(&self) -> RetractionKey {
        if self.declaration.id == 0 {
            return RetractionKey::literal();
        }
        RetractionKey::declared(self.declaration.id, self.rest)
    }

    /// The entity's key as the engine is handed it: announced on `announced_on`, or on this
    /// declaration when that is `None`, stating this declaration as the entity's own
    /// ([`Self::owning_in`]), and its retraction naming its own key when `retracts_naming_key`.
    pub fn naming(
        &self,
        announced_on: Option<WireKey>,
        retracts_naming_key: bool,
    ) -> (WireKey, Option<RetractionKey>) {
        let wire = self.owning_in(announced_on.unwrap_or_else(|| self.wire()));
        (wire, retracts_naming_key.then(|| self.retraction()))
    }
}

/// The key step of a declaration on an engine that declares the key under a take of its own: the
/// declaration of `keyexpr` up to `own` on `engine`, none for an empty prefix, the caller's
/// `held` one when it covers exactly that prefix, or one held here on `links`, the links the
/// entity is told to, so the key's id reaches no peer the entity does not; with the hold it took.
// Out of line: the key step of both declarations (`declare`, `declare_filtered`) is this
// one body, which each would otherwise carry a copy of.
#[inline(never)]
fn take<'k, E: SessionApi + ?Sized>(
    engine: &E,
    keyexpr: &'k str,
    own: OwnPrefix,
    held: Option<HeldDeclaration>,
    links: EntityLinks,
) -> Result<(OwnDeclaration<'k>, Option<KeyHold>), Refusal> {
    let mut taken = None;
    let own = OwnKeyStep::of(engine.longest_key(), keyexpr, own, held)?.resolve(
        |prefix| -> Result<KeyexprRef, Refusal> {
            let hold = engine.acquire_keyexpr_on_links(prefix, links)?;
            let declaration = KeyexprRef {
                id: hold.mapping_id(),
                row: hold.row(),
            };
            taken = Some(hold);
            Ok(declaration)
        },
    )?;
    Ok((own, taken))
}

/// The entity declared or refused: a row that stands took over the hold the key step took,
/// which leaves its holders unreturned; a refusal gives it back.
// Out of line for the reason `take` is: both declarations end with it.
#[inline(never)]
fn settle<E: SessionApi + ?Sized>(engine: &E, taken: Option<KeyHold>, recorded: bool) {
    match taken {
        Some(hold) if recorded => hold.handed_over(),
        Some(hold) => hold.release(engine),
        None => {}
    }
}

/// [`crate::SessionApi::declare_entity`]'s body, one for every kind. An entity limited to a set of
/// links is declared by [`crate::SessionApi::declare_entity_on_link_set`], and every other one by
/// [`crate::SessionApi::declare_entity_on_wire`].
pub(crate) fn declare<E: SessionApi + ?Sized>(
    engine: &E,
    request: DeclareRequest<'_, E::Callbacks>,
) -> Result<Declared<EntityRow>, DeclareRefusal> {
    let DeclareRequest {
        keyexpr,
        own,
        held,
        announced_on,
        retracts_naming_key,
        links,
        order,
    } = request;
    admitted(CLOSED_BUILT, order.gated_kind(), |kind| {
        engine.admit_declared(keyexpr, kind)
    })?;
    let (own, taken) = take(engine, keyexpr, own, held, links).map_err(DeclareRefusal::Key)?;
    // No match on the kind here: the engine's one declaration reads it.
    let (wire, retraction) = own.naming(announced_on, retracts_naming_key);
    let declared = if links.is_restricted() {
        engine.declare_entity_on_links(keyexpr, wire, links, retraction, order)
    } else {
        engine.declare_entity_on_wire(keyexpr, wire, retraction, order)
    };
    settle(engine, taken, declared.is_ok());
    declared.map_err(DeclareRefusal::Entity)
}

/// [`declare_filtered`] of a request whose key is declared in its canonical form in `dialect`: the
/// form written into a room of the bound on this frame alone and declared as the text, so the
/// frame of a declaration of a text as it is holds no room. An engine that keeps its keys itself
/// keeps the form there instead. A text with no form within the bound is refused at the key.
#[cold]
#[inline(never)]
fn declare_canonized<E: SessionApi + ?Sized>(
    engine: &E,
    request: FilteredRequest<'_>,
    dialect: KeyexprDialect,
) -> Result<DeclaredFiltered, DeclareRefusal> {
    let mut room =
        [core::mem::MaybeUninit::<u8>::uninit(); wz_session_core::caps::MAX_KEYEXPR_BYTES];
    let form = wz_session_core::keyexpr_canon::canonize_parts_as(
        &[request.keyexpr.as_bytes()],
        &mut room,
        dialect,
        wz_session_core::keyexpr_canon::PartsForm::Canonized,
    )
    .map_err(|_| DeclareRefusal::Key(Refusal::KeyTooLong))?;
    declare_filtered(
        engine,
        FilteredRequest {
            keyexpr: form,
            held: None,
            canon: None,
            ..request
        },
    )
}

/// [`crate::SessionApi::declare_filtered`]'s body: the key step of [`declare`] for the whole key,
/// the entity's id, then its write filter, whose record takes over the key step's hold; then what
/// the record keeps of the entity, its id and its plain way, and the words its key is lent in.
pub(crate) fn declare_filtered<E: SessionApi + ?Sized>(
    engine: &E,
    request: FilteredRequest<'_>,
) -> Result<DeclaredFiltered, DeclareRefusal> {
    if let Some(dialect) = request.canon {
        return declare_canonized(engine, request, dialect);
    }
    let FilteredRequest {
        keyexpr,
        held,
        plane,
        interest,
        destination,
        schema,
        links,
        node,
        plain,
        canon: _,
    } = request;
    admitted(CLOSED_BUILT, Some(writer_kind(plane)), |kind| {
        engine.admit_declared(keyexpr, kind)
    })?;
    // The filter's Interest names the key by this declaration, so the declaration is told to the
    // links the Interest is asked of: the entity's set where the engine asks only those, every
    // link where it asks every link and keeps the set after the declaration.
    // A rule is read where the row is made, so a statement of one goes with the declaration
    // whatever the engine asks: one that reads no rule refuses it there.
    let on_set =
        links.is_restricted() && (engine.asks_write_filters_on_link_set() || links.states_rule());
    let (own, taken) = take(
        engine,
        keyexpr,
        OwnPrefix::Whole,
        held,
        if on_set { links } else { EntityLinks::ANY },
    )
    .map_err(DeclareRefusal::Key)?;
    // zenoh-pico takes the entity's id once its key is declared and before its filter is made,
    // whose Interest takes the next (`vendor/zenoh-pico/src/net/primitives.c` @
    // `publisher->_id = _z_get_entity_id(_Z_RC_IN_VAL(zn));`).
    let declared = match engine.next_entity_id() {
        Some(entity) => {
            let owning = own.owning_in(own.wire());
            let filter = FilterOrder {
                plane,
                keyexpr,
                wire: &owning,
                ask: interest.ask(|| engine.has_router_peer(), keyexpr, &owning),
                destination,
                schema,
            };
            let declared = if on_set {
                engine.declare_write_filter_on_links(filter, links)
            } else {
                engine.declare_write_filter(
                    plane,
                    keyexpr,
                    &owning,
                    filter.ask,
                    destination,
                    schema,
                )
            };
            declared
                .map(|declared| (declared.id, entity, declared.key))
                .map_err(DeclareRefusal::Entity)
        }
        None => Err(DeclareRefusal::Id),
    };
    settle(engine, taken, declared.is_ok());
    let (filter, entity, key) = declared?;
    // A set the engine keeps after the declaration and cannot honour refuses the entity, its
    // filter, which took over the key's hold, undeclared: nothing is left declared.
    if links.is_restricted() && !on_set {
        if let Err(refused) = engine.limit_write_filter_links(filter, links.set()) {
            engine.undeclare_write_filter(filter);
            return Err(DeclareRefusal::Entity(refused));
        }
    }
    // A node the engine cannot address refuses the entity as a set does.
    if let Some(node) = node {
        if let Err(refused) = engine.address_write_filter(filter, node) {
            engine.undeclare_write_filter(filter);
            return Err(DeclareRefusal::Entity(refused));
        }
    }
    let own = own.declaration();
    // The words the door writes the loan of the key in, which an engine that lends no key or no
    // words has none of: the entity is refused as one of a closed session, its filter undeclared.
    let loan = (!key.is_absent())
        .then(|| engine.filter_key_loan(filter))
        .flatten();
    let Some(loan) = loan else {
        engine.undeclare_write_filter(filter);
        return Err(DeclareRefusal::Entity(Refusal::Closed));
    };
    if let Some(words) = engine.filter_facts(filter) {
        // SAFETY: the words lie in the filter's row, which stands, and no one reads them before
        // the entity's handle is handed out.
        unsafe { words.as_ptr().write([entity as usize]) };
    }
    // The plain way names the key by a declaration, which a key the entity declared none of has
    // not: such an entity writes the general way, which a fresh row keeps already.
    if let Some(params) = plain.filter(|_| own.id != 0) {
        engine.keep_write_filter_plain(filter, Some((params, own)));
    }
    Ok(DeclaredFiltered {
        filter,
        entity,
        key,
        own,
        loan,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        admitted, non_wild_prefix, writer_kind, DeclareRefusal, EntityKind, FilterPlane,
        InterestRule, OwnDeclaration, OwnPrefix, Refusal,
    };
    use crate::WireKey;
    use wz_session_core::session_tables::KeyexprRef;

    /// zenoh-pico's rule for a write filter's Interest: a client asks always, for an aggregated
    /// answer, and reads nothing of its peers to decide; a peer asks for answers one by one, and
    /// only while a router is among its peers. zenoh's publisher asks always, one by one, and one
    /// that sends to its own session alone never. Each names the key as the entity's wire names
    /// it. Turned red by an aggregate read the other way, a peer that asks with no router peer, a
    /// client that reads the peers, or a rule of zenoh's that reads them or asks the other way.
    #[test]
    fn a_filters_interest_is_asked_by_the_rule_of_the_sessions_role() {
        let key = "demo/pub";
        let wire = WireKey::aliased_tail(5, 0);
        let fields = |rule: InterestRule, router: bool| {
            rule.ask(|| router, key, &wire)
                .map(|ask| (ask.mapping_id, ask.suffix, ask.aggregate))
        };
        assert_eq!(
            fields(InterestRule::Aggregated, false),
            Some((5, None, true))
        );
        assert_eq!(
            fields(InterestRule::WhileRouterPeer, true),
            Some((5, None, false))
        );
        assert_eq!(fields(InterestRule::WhileRouterPeer, false), None);
        for router in [false, true] {
            assert_eq!(
                fields(InterestRule::OneByOne, router),
                Some((5, None, false)),
                "one by one, router peer {router}"
            );
            assert_eq!(
                fields(InterestRule::Never, router),
                None,
                "router peer {router}"
            );
        }
        let client = InterestRule::Aggregated.ask(
            || panic!("a client asks whatever its peers are"),
            key,
            &wire,
        );
        assert!(client.is_some());
        let literal = WireKey::literal();
        let named = InterestRule::Aggregated
            .ask(|| false, key, &literal)
            .map(|ask| (ask.mapping_id, ask.suffix));
        assert_eq!(named, Some((0, Some(key))), "no declaration: the key whole");
    }

    /// The entity's own key names the rest past its declaration by its length, on the wire and in
    /// its retraction, so nothing of the key is copied; with nothing declared it is named whole.
    /// Turned red by a rest cut at another length than the declaration covers, or a declaration
    /// of id `0` named on the wire.
    #[test]
    fn the_own_declaration_names_the_rest_of_the_key_by_its_length() {
        let key = "demo/kd/ret/**";
        let (_, rest) = OwnPrefix::NonWild.split(key);
        let own = OwnDeclaration {
            declaration: KeyexprRef::by_id(5),
            rest,
            handed: false,
        };
        assert_eq!(own.retraction().names(key), (5, "/**"));
        assert_eq!(own.wire().names_in(key), (5, Some("/**")));
        let whole = OwnDeclaration {
            declaration: KeyexprRef::by_id(0),
            rest: key,
            handed: false,
        };
        assert_eq!(whole.retraction().names(key), (0, key));
        assert!(whole.wire().is_literal());
    }

    /// A request's key is announced on its own declaration unless it names another, and its
    /// retraction names its own key only when it asks to; either way the declaration is the
    /// entity's own. Turned red by a key step that announces on its own declaration whatever the
    /// request names, or that names the key in every retraction.
    #[test]
    fn a_request_names_its_announcement_and_its_retraction_as_it_states() {
        let key = "demo/kd/ret/**";
        let own = OwnDeclaration {
            declaration: KeyexprRef::by_id(5),
            rest: "/**",
            handed: false,
        };
        let (wire, retraction) = own.naming(None, true);
        assert_eq!(
            wire.names_in(key),
            (5, Some("/**")),
            "on its own declaration"
        );
        assert_eq!(retraction.map(|named| named.names(key)), Some((5, "/**")));
        assert_eq!(wire.own_declared().id, 5, "the declaration is its own");
        let (wire, retraction) = own.naming(Some(WireKey::literal()), false);
        assert!(wire.is_literal(), "on the key the request names");
        assert!(retraction.is_none(), "a retraction by its id alone");
        assert_eq!(
            wire.own_declared().id,
            5,
            "the declaration is still its own"
        );
    }

    /// A build with neither `queryable` nor `liveliness` orders a subscriber alone, and hands it back
    /// whole: its origin, and its callback, let go of once with what holds it. Turned red by an order
    /// that loses its origin or drops its callback on the way.
    #[cfg(not(any(feature = "queryable", feature = "liveliness")))]
    #[test]
    fn a_build_without_the_other_kinds_orders_a_subscriber_alone() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        use wz_session_core::locality::Locality;
        use wz_session_core::sink::SampleRef;

        use super::EntityOrder;
        use crate::SubscriberSink;

        static DROPPED: AtomicUsize = AtomicUsize::new(0);
        unsafe fn ignore(_context: *mut core::ffi::c_void, _sample: &SampleRef<'_>) {}
        unsafe fn count_drop(_context: *mut core::ffi::c_void) {
            DROPPED.fetch_add(1, Ordering::SeqCst);
        }
        // SAFETY: `ignore` reads nothing and `count_drop` only counts, from any thread.
        let sink = unsafe { SubscriberSink::raw(ignore, core::ptr::null_mut(), Some(count_drop)) };
        let order: EntityOrder = EntityOrder::subscriber(Locality::Remote, sink);
        let (origin, sink) = order.into_subscriber();
        assert_eq!(origin, Locality::Remote);
        assert_eq!(
            DROPPED.load(Ordering::SeqCst),
            0,
            "the callback is handed on"
        );
        drop(sink);
        assert_eq!(DROPPED.load(Ordering::SeqCst), 1, "and let go of once");
    }

    /// An order states its kind as the session's key gate reads it, and is taken apart by that kind
    /// with its facts and its callback, which is let go of once. Turned red by an order that states
    /// another kind, or loses its origin or its callback on the way.
    #[test]
    fn an_order_states_its_kind_and_is_taken_apart_by_it() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        use wz_session_core::locality::Locality;
        use wz_session_core::row_callback::ListenerKind;
        use wz_session_core::sink::SampleRef;

        use super::{EntityOrder, OrderKind};
        use crate::SubscriberSink;

        static DROPPED: AtomicUsize = AtomicUsize::new(0);
        unsafe fn ignore(_context: *mut core::ffi::c_void, _sample: &SampleRef<'_>) {}
        unsafe fn count_drop(_context: *mut core::ffi::c_void) {
            DROPPED.fetch_add(1, Ordering::SeqCst);
        }
        // SAFETY: `ignore` reads nothing and `count_drop` only counts, from any thread.
        let sink = unsafe { SubscriberSink::raw(ignore, core::ptr::null_mut(), Some(count_drop)) };
        let order: EntityOrder = EntityOrder::subscriber(Locality::Remote, sink);
        assert!(matches!(order.gated_kind(), Some(EntityKind::Subscriber)));
        assert_eq!(order.ask().kind(), ListenerKind::Samples);
        match order.into_kind() {
            OrderKind::Subscriber {
                allowed_origin,
                sink,
            } => {
                assert_eq!(allowed_origin, Locality::Remote);
                assert_eq!(
                    DROPPED.load(Ordering::SeqCst),
                    0,
                    "the callback is handed on"
                );
                drop(sink);
            }
            #[allow(unreachable_patterns)]
            _ => panic!("a subscriber's order taken apart as another kind"),
        }
        assert_eq!(DROPPED.load(Ordering::SeqCst), 1, "and let go of once");
        #[cfg(feature = "liveliness")]
        {
            let token: EntityOrder = EntityOrder::token();
            assert!(matches!(
                token.gated_kind(),
                Some(EntityKind::LivelinessToken)
            ));
            assert!(matches!(token.into_kind(), OrderKind::Token));
        }
    }

    /// zenoh-pico's `_z_keyexpr_non_wild_prefix_len`, case by case: up to the `/` before the
    /// first `*`, the whole key without one, nothing when the key opens wild.
    #[test]
    fn the_non_wild_prefix_stops_at_the_chunk_before_the_first_star() {
        assert_eq!(non_wild_prefix("demo/kd/sub/**"), "demo/kd/sub");
        assert_eq!(non_wild_prefix("demo/kd/qbl/*/x"), "demo/kd/qbl");
        assert_eq!(non_wild_prefix("demo/kd/pub"), "demo/kd/pub");
        assert_eq!(non_wild_prefix("**"), "");
        assert_eq!(non_wild_prefix("a/b$*/c"), "a");
    }

    /// The non-wild prefix is cut at the `/` before the first `*` whatever the chunks before
    /// it hold, multi-byte characters included, and is the whole key or nothing at the two ends.
    #[test]
    fn the_non_wild_prefix_is_cut_at_a_boundary_of_the_text() {
        assert_eq!(
            non_wild_prefix("d\u{e9}mo/\u{d55c}/sub/**"),
            "d\u{e9}mo/\u{d55c}/sub"
        );
        assert_eq!(non_wild_prefix("\u{d55c}/*"), "\u{d55c}");
        assert_eq!(non_wild_prefix("\u{d55c}\u{ae00}"), "\u{d55c}\u{ae00}");
        assert_eq!(non_wild_prefix("*/a"), "");
        assert_eq!(non_wild_prefix("a*/b"), "");
        assert_eq!(non_wild_prefix(""), "");
    }

    /// The whole key's declaration covers the whole key, wild chunks and all; the non-wild one
    /// stops before them, and the rest is what it leaves, so the two parts make the key. Turned
    /// red by a `split` that reads the two the same, or a rest that is not the key's end.
    #[test]
    fn a_whole_declaration_covers_the_wild_chunks_and_a_non_wild_one_stops_before_them() {
        assert_eq!(OwnPrefix::Whole.split("demo/a/**"), ("demo/a/**", ""));
        assert_eq!(OwnPrefix::NonWild.split("demo/a/**"), ("demo/a", "/**"));
        assert_eq!(OwnPrefix::NonWild.split("demo/a"), ("demo/a", ""));
        assert_eq!(OwnPrefix::NonWild.split("**"), ("", "**"));
        assert_eq!(
            OwnPrefix::NonWild.split("d\u{e9}mo/\u{d55c}/*"),
            ("d\u{e9}mo/\u{d55c}", "/*")
        );
    }

    /// In a build whose gate may refuse, the engine is asked of the entity's kind and its refusal
    /// refuses the entity; elsewhere, and for an entity of no gated kind, nothing is asked. Turned
    /// red by an `admitted` that asks in an open build, drops the engine's refusal, or answers it
    /// as the key's.
    #[test]
    fn the_gate_is_asked_of_the_entitys_kind_where_it_may_refuse() {
        let mut asked = None;
        assert_eq!(
            admitted(true, Some(EntityKind::Querier), |kind| {
                asked = Some(kind);
                Err(Refusal::NoRoom)
            }),
            Err(DeclareRefusal::Entity(Refusal::NoRoom))
        );
        assert_eq!(asked, Some(EntityKind::Querier));
        assert_eq!(
            admitted(true, Some(EntityKind::Subscriber), |_| Ok(())),
            Ok(())
        );
        let unasked = |_| -> Result<(), Refusal> { panic!("the gate is not asked") };
        assert_eq!(
            admitted(false, Some(EntityKind::Subscriber), unasked),
            Ok(())
        );
        assert_eq!(admitted(true, None, unasked), Ok(()));
    }

    /// A publisher's filter counts subscribers and a querier's queryables: each writer's key is
    /// admitted in its own role. Turned red by the two kinds swapped.
    #[test]
    fn a_writers_key_is_admitted_in_its_own_role() {
        assert_eq!(writer_kind(FilterPlane::Subscribers), EntityKind::Publisher);
        assert_eq!(
            writer_kind(FilterPlane::Queryables {
                complete_required: true
            }),
            EntityKind::Querier
        );
    }

    /// A token's key is admitted in the token's role. Turned red by a token read as another kind or
    /// left unasked.
    #[cfg(feature = "liveliness")]
    #[test]
    fn a_tokens_key_is_admitted_in_the_tokens_role() {
        assert_eq!(
            <super::EntityOrder>::token().gated_kind(),
            Some(EntityKind::LivelinessToken)
        );
    }

    /// The key step reads the request alone: a key past the session's bound is refused before
    /// anything else; an empty prefix is named by the id `0`; the caller's declaration names the
    /// prefix it covers exactly, and no other. Turned red by a bound read after the split, an empty
    /// prefix left to be declared, or a caller's declaration taken for a prefix it does not cover.
    #[test]
    fn the_key_step_names_what_declares_the_prefix_already() {
        use super::{HeldDeclaration, OwnKeyStep};
        use wz_session_core::limit_binding::Quota;

        let bound = Quota::at_most(12);
        assert_eq!(
            OwnKeyStep::of(bound, "demo/kd/sub/**", OwnPrefix::NonWild, None),
            Err(Refusal::KeyTooLong)
        );
        let step = OwnKeyStep::of(bound, "demo/a/**", OwnPrefix::NonWild, None);
        assert_eq!(
            step,
            Ok(OwnKeyStep {
                prefix: "demo/a",
                rest: "/**",
                named: None,
            })
        );
        let wild = OwnKeyStep::of(bound, "**/x", OwnPrefix::NonWild, None).map(|s| s.named);
        assert_eq!(wild, Ok(Some(KeyexprRef::by_id(0))), "nothing to declare");
        let held = HeldDeclaration {
            declaration: KeyexprRef::by_id(7),
            prefix_len: "demo/a".len(),
        };
        let covered = OwnKeyStep::of(bound, "demo/a/**", OwnPrefix::NonWild, Some(held));
        assert_eq!(covered.map(|s| s.named), Ok(Some(KeyexprRef::by_id(7))));
        let whole = OwnKeyStep::of(bound, "demo/a/**", OwnPrefix::Whole, Some(held));
        assert_eq!(
            whole.map(|s| s.named),
            Ok(None),
            "it covers less than the key"
        );
    }

    /// A step whose prefix is named already declares nothing and hands no hold; one that declares
    /// hands the entity's row the hold of what it declared, and a refused declaration refuses the
    /// step. Turned red by a named step that declares, a declared one that hands nothing, or a
    /// refusal dropped.
    #[test]
    fn a_key_step_declares_only_what_is_not_named_and_hands_its_hold() {
        use super::OwnKeyStep;

        let named = OwnKeyStep {
            prefix: "demo/a",
            rest: "/**",
            named: Some(KeyexprRef::by_id(7)),
        };
        let own = named
            .resolve(|_| -> Result<KeyexprRef, Refusal> { panic!("nothing is declared") })
            .expect("named already");
        assert_eq!(own.declaration(), KeyexprRef::by_id(7));
        assert!(!own.handed());
        let (wire, _) = own.naming(None, false);
        assert!(!wire.hands_own(), "the row takes a hold of its own");

        let row = core::num::NonZeroU32::new(3)
            .and_then(wz_session_core::session_tables::KeyexprHandle::from_bits);
        assert!(row.is_some(), "a row of index 3");
        let declared = KeyexprRef { id: 9, row };
        let mut asked = None;
        let own = OwnKeyStep {
            named: None,
            ..named
        }
        .resolve(|prefix| -> Result<KeyexprRef, Refusal> {
            asked = Some(prefix);
            Ok(declared)
        })
        .expect("declared");
        assert_eq!(asked, Some("demo/a"), "the prefix alone is declared");
        assert!(own.handed());
        let (wire, _) = own.naming(None, false);
        assert_eq!(wire.own_declared(), declared);
        assert!(wire.hands_own(), "the row takes the step's hold");

        let refused = OwnKeyStep {
            named: None,
            ..named
        }
        .resolve(|_| Err(Refusal::TableFull));
        assert!(matches!(refused, Err(Refusal::TableFull)));
    }
}
