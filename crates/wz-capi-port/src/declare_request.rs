// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! One request for the declaration of an entity on its own key: [`DeclareRequest`], which a
//! declaring door reads its arguments into and [`SessionEngine::declare_entity`] carries out, and
//! [`FilteredRequest`] for an entity that writes through a write filter (a publisher, a querier),
//! which [`SessionEngine::declare_filtered`] carries out with the same key step.
//!
//! A door states what its ABI's reference library states of an entity: its kind, its key, how
//! much of the key the entity's own declaration covers, the declaration the caller holds when its
//! key is one, and the kind's own facts. The engine does the declaration's work in one body for
//! every kind: the key's declaration, whole or up to its non-wild prefix, then the entity's row,
//! which takes over the hold the key's declaration took. So no door declares a key, hands a hold
//! or gives one back, and no hold of the declaration is taken twice.

use wz_session_core::declare_form::{InterestAsk, RetractionKey};
use wz_session_core::locality::Locality;
use wz_session_core::session_tables::KeyexprRef;
use wz_session_core::wire_id::EntityId;

use crate::{
    Declared, EntityRow, FilterId, FilterPlane, KeyHold, KeyView, LivelinessSink, QueryableSink,
    Refusal, SessionEngine, SubscriberSink, WireKey,
};

/// How much of an entity's key the entity's own declaration covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnPrefix {
    /// The whole key (zenoh-pico's `_z_declared_keyexpr_declare`).
    Whole,
    /// The key up to its first wild chunk (zenoh-pico's
    /// `_z_declared_keyexpr_declare_non_wild_prefix`).
    NonWild,
}

impl OwnPrefix {
    /// The part of `key` the declaration covers.
    pub fn of(self, key: &str) -> &str {
        match self {
            Self::Whole => key,
            Self::NonWild => non_wild_prefix(key),
        }
    }
}

/// zenoh-pico's `_z_keyexpr_non_wild_prefix_len`, as the prefix itself: the key up to the `/`
/// before the first `*`, the whole key when there is none, empty when the key opens wild.
///
/// The prefix ends at an ASCII byte or at the key's end, both boundaries of the text, so `get`
/// always answers it; taking it by `get` rather than by index leaves the declaration no path
/// to the formatter of a failed slice.
pub fn non_wild_prefix(key: &str) -> &str {
    let bytes = key.as_bytes();
    let len = match bytes.iter().position(|&b| b == b'*') {
        Some(star) => bytes
            .get(..star)
            .and_then(|head| head.iter().rposition(|&b| b == b'/'))
            .unwrap_or(0),
        None => bytes.len(),
    };
    key.get(..len).unwrap_or_default()
}

/// A declaration the caller holds on the session through the call, which the entity names as its
/// own when it covers exactly what the entity's own declaration would: the caller's key is that
/// declaration already, so none is made and the entity's row takes a hold of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldDeclaration {
    /// The declaration, with the row its holder found it at.
    pub declaration: KeyexprRef,
    /// How many bytes of the key it covers.
    pub prefix_len: usize,
}

/// The kind of entity a request declares, with the facts only that kind states.
pub enum DeclareKind {
    /// A subscriber, announced on `announced_on`, the caller's own key, as zenoh-pico announces
    /// it, and not on its own declaration.
    Subscriber {
        /// How the caller's key goes on the wire.
        announced_on: WireKey,
        /// Whose publications it receives.
        allowed_origin: Locality,
        /// Whether its undeclaration names its own key beside its id.
        retracts_naming_key: bool,
        /// Its callback, let go of with its row, or with the refusal.
        sink: SubscriberSink,
    },
    /// A queryable, announced on its own declaration.
    Queryable {
        /// Whether its declaration says it answers completely.
        complete: bool,
        /// Whose queries it answers.
        allowed_origin: Locality,
        /// Whether its undeclaration names its own key beside its id.
        retracts_naming_key: bool,
        /// Its callback, let go of with its row, or with the refusal.
        sink: QueryableSink,
    },
    /// A liveliness token, announced on its own declaration and retracted naming it. Its
    /// declaration answers its id alone ([`KeyView::ABSENT`]): no door lends a token's key.
    Token,
    /// A liveliness subscriber, whose Interest names its own declaration.
    LivelinessSubscriber {
        /// Whether the tokens already alive are delivered first.
        history: bool,
        /// Its callback, let go of with its row, or with the refusal.
        sink: LivelinessSink,
    },
}

/// What an engine records of an entity past its key ([`SessionEngine::declare_entity_on_wire`]):
/// its kind, as data the engine reads the row it keeps by, and the facts only that kind states.
/// A door states a [`DeclareKind`]; the key step names the entity's key on the wire and its
/// retraction, and what is left of the kind is this.
pub enum EntityOrder {
    /// A subscriber.
    Subscriber {
        /// Whose publications it receives.
        allowed_origin: Locality,
        /// Its callback, let go of with its row, or with the refusal.
        sink: SubscriberSink,
    },
    /// A queryable.
    Queryable {
        /// Whether its declaration says it answers completely.
        complete: bool,
        /// Whose queries it answers.
        allowed_origin: Locality,
        /// Its callback, let go of with its row, or with the refusal.
        sink: QueryableSink,
    },
    /// A liveliness token.
    Token,
    /// A liveliness subscriber.
    LivelinessSubscriber {
        /// Whether the tokens already alive are delivered first.
        history: bool,
        /// Its callback, let go of with its row, or with the refusal.
        sink: LivelinessSink,
    },
}

/// What a declaring door asks of the engine for one entity ([`SessionEngine::declare_entity`]).
pub struct DeclareRequest<'a> {
    /// The entity's key, read where the caller keeps it for the call.
    pub keyexpr: &'a str,
    /// How much of the key the entity's own declaration covers.
    pub own: OwnPrefix,
    /// The declaration the caller's key is on this session, when it is one.
    pub held: Option<HeldDeclaration>,
    /// The kind of entity, and what it alone states.
    pub kind: DeclareKind,
}

/// Why [`SessionEngine::declare_entity`] declared nothing, by the step that refused: an ABI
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
    /// and its write filter ([`SessionEngine::declare_filtered`]): the session has handed out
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
}

impl InterestRule {
    /// The Interest asked on `keyexpr` named as `wire` names it, or `None` for none (zenoh-pico's
    /// `_z_add_interest` and the flags `_z_write_filter_create` gives it). `router_peer` is read
    /// only where the rule asks it.
    fn ask<'k>(
        self,
        router_peer: impl FnOnce() -> bool,
        keyexpr: &'k str,
        wire: &'k WireKey,
    ) -> Option<InterestAsk<'k>> {
        let aggregate = match self {
            Self::Aggregated => true,
            Self::WhileRouterPeer if router_peer() => false,
            Self::WhileRouterPeer => return None,
        };
        let (mapping_id, suffix) = wire.names_in(keyexpr);
        Some(InterestAsk {
            mapping_id,
            suffix,
            aggregate,
        })
    }
}

/// What a door declaring an entity that writes through a write filter asks of the engine
/// ([`SessionEngine::declare_filtered`]): zenoh-pico's `_z_declare_publisher` and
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
    /// Whether the session's own entities count too.
    pub count_local: bool,
}

/// What [`SessionEngine::declare_filtered`] answers: the filter the entity writes through, the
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
    /// The entity's key as every write of it names it on the wire: its own declaration's id, or
    /// the literal when nothing covers it. It holds nothing: the filter's record holds the
    /// declaration.
    pub wire: WireKey,
}

/// The declaration of an entity's own key, as the request's key step left it.
struct OwnDeclaration {
    /// The declaration, the id `0` for none.
    declaration: KeyexprRef,
    /// How many bytes of the key it covers.
    prefix_len: usize,
    /// The hold the key step took, which the entity's row takes over; `None` where the caller's
    /// key holds the declaration for the call or nothing is declared.
    taken: Option<KeyHold>,
}

impl OwnDeclaration {
    /// The declaration of `keyexpr` up to `own` on `engine`: none for an empty prefix, the
    /// caller's `held` one when it covers exactly that prefix, or one held here. Refused, holding
    /// nothing, for a key longer than a row of the session holds, which is checked before
    /// anything is declared so that no declaration is sent for an entity the session cannot keep.
    // Out of line: the key step of both declarations (`declare`, `declare_filtered`) is this
    // one body, which each would otherwise carry a copy of.
    #[inline(never)]
    fn take<E: SessionEngine + ?Sized>(
        engine: &E,
        keyexpr: &str,
        own: OwnPrefix,
        held: Option<HeldDeclaration>,
    ) -> Result<Self, Refusal> {
        if keyexpr.len() > wz_session_core::caps::MAX_KEYEXPR_BYTES {
            return Err(Refusal::KeyTooLong);
        }
        let prefix = own.of(keyexpr);
        let prefix_len = prefix.len();
        let named = |declaration| Self {
            declaration,
            prefix_len,
            taken: None,
        };
        // zenoh-pico's `_z_keyexpr_declare_prefix`: an empty prefix declares nothing.
        if prefix.is_empty() {
            return Ok(named(KeyexprRef::by_id(0)));
        }
        // zenoh-pico's `_z_declared_keyexpr_is_fully_optimized` and
        // `_is_non_wild_prefix_optimized` arms: the caller's key is the declaration already.
        if let Some(held) = held.filter(|held| held.prefix_len == prefix_len) {
            return Ok(named(held.declaration));
        }
        let hold = engine.acquire_keyexpr(prefix)?;
        Ok(Self {
            declaration: KeyexprRef {
                id: hold.mapping_id(),
                row: hold.row(),
            },
            prefix_len,
            taken: Some(hold),
        })
    }

    /// `wire`, stating this declaration as the entity's own at its row: handing the entity's row
    /// the hold the key step took, or naming the caller's, of which the row takes a hold of its
    /// own.
    fn owning_in(&self, wire: WireKey) -> WireKey {
        match &self.taken {
            Some(hold) => wire.handing_own(hold),
            None => wire.with_own(self.declaration),
        }
    }

    /// zenoh-pico's `_z_declared_keyexpr_alias_to_wire` of the entity's own key: the
    /// declaration's id and the rest of `keyexpr`, named by its length, or the literal when
    /// nothing covers it.
    fn wire(&self, keyexpr: &str) -> WireKey {
        match keyexpr.get(self.prefix_len..) {
            Some(rest) if self.declaration.id != 0 => {
                WireKey::aliased_tail(self.declaration.id, rest.len()).at_row(self.declaration.row)
            }
            _ => WireKey::literal(),
        }
    }

    /// The entity's own key as its retraction names it: the declaration and the rest of
    /// `keyexpr`, or the literal when nothing covers it.
    fn retraction(&self, keyexpr: &str) -> RetractionKey {
        match keyexpr.get(self.prefix_len..) {
            Some(rest) if self.declaration.id != 0 => {
                RetractionKey::declared(self.declaration.id, rest)
            }
            _ => RetractionKey::literal(),
        }
    }

    /// The entity declared or refused: a row that stands took over the hold the key step took,
    /// which leaves its holders unreturned; a refusal gives it back.
    fn settle<E: SessionEngine + ?Sized>(self, engine: &E, recorded: bool) {
        match self.taken {
            Some(hold) if recorded => hold.handed_over(engine),
            Some(hold) => hold.release(engine),
            None => {}
        }
    }
}

/// [`SessionEngine::declare_entity`]'s body, one for every kind.
pub(crate) fn declare<E: SessionEngine + ?Sized>(
    engine: &E,
    request: DeclareRequest<'_>,
) -> Result<Declared<EntityRow>, DeclareRefusal> {
    let DeclareRequest {
        keyexpr,
        own,
        held,
        kind,
    } = request;
    let own = OwnDeclaration::take(engine, keyexpr, own, held).map_err(DeclareRefusal::Key)?;
    let retraction = own.retraction(keyexpr);
    // Every kind but the subscriber is announced on its own declaration; a token's retraction
    // names its key always, and a liveliness subscriber's Interest ends by its id alone.
    let (wire, retraction, order) = match kind {
        DeclareKind::Subscriber {
            announced_on,
            allowed_origin,
            retracts_naming_key,
            sink,
        } => (
            own.owning_in(announced_on),
            retracts_naming_key.then_some(retraction),
            EntityOrder::Subscriber {
                allowed_origin,
                sink,
            },
        ),
        DeclareKind::Queryable {
            complete,
            allowed_origin,
            retracts_naming_key,
            sink,
        } => (
            own.owning_in(own.wire(keyexpr)),
            retracts_naming_key.then_some(retraction),
            EntityOrder::Queryable {
                complete,
                allowed_origin,
                sink,
            },
        ),
        DeclareKind::Token => (
            own.owning_in(own.wire(keyexpr)),
            Some(retraction),
            EntityOrder::Token,
        ),
        DeclareKind::LivelinessSubscriber { history, sink } => (
            own.owning_in(own.wire(keyexpr)),
            None,
            EntityOrder::LivelinessSubscriber { history, sink },
        ),
    };
    let declared = engine.declare_entity_on_wire(keyexpr, wire, retraction, order);
    own.settle(engine, declared.is_ok());
    declared.map_err(DeclareRefusal::Entity)
}

/// [`SessionEngine::declare_filtered`]'s body: the key step of [`declare`] for the whole key,
/// the entity's id, then its write filter, whose record takes over the key step's hold.
pub(crate) fn declare_filtered<E: SessionEngine + ?Sized>(
    engine: &E,
    request: FilteredRequest<'_>,
) -> Result<DeclaredFiltered, DeclareRefusal> {
    let FilteredRequest {
        keyexpr,
        held,
        plane,
        interest,
        count_local,
    } = request;
    let own = OwnDeclaration::take(engine, keyexpr, OwnPrefix::Whole, held)
        .map_err(DeclareRefusal::Key)?;
    // zenoh-pico takes the entity's id once its key is declared and before its filter is made,
    // whose Interest takes the next (`vendor/zenoh-pico/src/net/primitives.c` @
    // `publisher->_id = _z_get_entity_id(_Z_RC_IN_VAL(zn));`).
    let Some(entity) = engine.next_entity_id() else {
        own.settle(engine, false);
        return Err(DeclareRefusal::Id);
    };
    let wire = own.wire(keyexpr);
    let owning = own.owning_in(own.wire(keyexpr));
    let ask = interest.ask(|| engine.has_router_peer(), keyexpr, &owning);
    let declared = engine.declare_write_filter(plane, keyexpr, &owning, ask, count_local);
    own.settle(engine, declared.is_ok());
    let declared = declared.map_err(DeclareRefusal::Entity)?;
    Ok(DeclaredFiltered {
        filter: declared.id,
        entity,
        key: declared.key,
        wire,
    })
}

#[cfg(test)]
mod tests {
    use super::{non_wild_prefix, InterestRule, OwnDeclaration, OwnPrefix};
    use crate::WireKey;
    use wz_session_core::session_tables::KeyexprRef;

    /// zenoh-pico's rule for a write filter's Interest: a client asks always, for an aggregated
    /// answer, and reads nothing of its peers to decide; a peer asks for answers one by one, and
    /// only while a router is among its peers. Both name the key as the entity's wire names it.
    /// Turned red by an aggregate read the other way, a peer that asks with no router peer, or a
    /// client that reads the peers.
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
        let own = OwnDeclaration {
            declaration: KeyexprRef::by_id(5),
            prefix_len: "demo/kd/ret".len(),
            taken: None,
        };
        assert_eq!(own.retraction(key).names(key), (5, "/**"));
        assert_eq!(own.wire(key).names_in(key), (5, Some("/**")));
        let whole = OwnDeclaration {
            declaration: KeyexprRef::by_id(0),
            prefix_len: 0,
            taken: None,
        };
        assert_eq!(whole.retraction(key).names(key), (0, key));
        assert!(whole.wire(key).is_literal());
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
    /// stops before them. Turned red by an `of` that reads the two the same.
    #[test]
    fn a_whole_declaration_covers_the_wild_chunks_and_a_non_wild_one_stops_before_them() {
        assert_eq!(OwnPrefix::Whole.of("demo/a/**"), "demo/a/**");
        assert_eq!(OwnPrefix::NonWild.of("demo/a/**"), "demo/a");
        assert_eq!(OwnPrefix::NonWild.of("demo/a"), "demo/a");
    }
}
