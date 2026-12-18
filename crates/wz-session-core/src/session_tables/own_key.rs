// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The key step of a declaration of the session's own, in one body of the tables: the declaration
//! that names the entity's key found or made, judged, numbered and moved to the wire, as
//! zenoh-pico's `_z_register_subscriber` declares its key before its row
//! (`vendor/zenoh-pico/src/net/primitives.c` @
//! `_z_declared_keyexpr_declare_non_wild_prefix(zn, &s._key, keyexpr)`). What the step answers
//! is the rows the caller tells the peers, in the order they are told; it is judged whole before
//! anything is kept, so a refusal changes nothing and no caller gives anything back
//! ([`SessionTables::declare`]). [`SessionTables::declare`] is the step
//! and the entity's row in one take and one body of every kind, as zenoh-pico's one call
//! registers the key and the row: the caller hands the row's callback made, and tells the peers
//! what the take made afterwards, in the order it was made.

use crate::declare_form::RetractionKey;
use crate::key_gate::{EntityKind, CLOSED_BUILT};
use crate::limit_binding::Quota;
use crate::link_restriction::RowLinks;
use crate::locality::Locality;
use crate::policy::EntityKeyDeclaration;
use crate::registry_error::RegisterError;
use crate::row_callback::ListenerKind;
use crate::wire_id::EntityId;

#[cfg(doc)]
use super::EntityAsk;
use super::{
    place_keyexpr, DeclaredEntity, FilterAsk, FilterNumber, FilterOwner, FilterPlace,
    FoundDeclaration, InterestName, KeyForm, KeyIdRule, KeyJudged, KeyexprDeclared, KeyexprGone,
    KeyexprHandle, KeyexprPlace, KeyexprRef, ListenerAsk, ListenerCallback, NewKeyexpr, Plane,
    Retraction, RowCallbacks, RowFacts, SessionTables, SubscriberPlace,
};
use crate::bounded::Storage;
use crate::outbound_key_gate::OutboundKeyGate;
use crate::policy::{
    EntityLinkRestriction, LocalQueryable, LocalSubscriber, OutboundKeyCanon, SessionPolicy,
    WriteFilterScope,
};
use crate::policy_binding::{in_build, Bound, PolicyValue};

/// What a kind's retraction names beside its id, where its declaration states a key for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetractAs {
    /// Its id alone, whatever the declaration states: a liveliness subscriber's Interest and a
    /// write filter's.
    ById,
    /// The key as its announcement names it: a token's.
    AsAnnounced,
    /// The key as the declaration states it: a subscriber's and a queryable's.
    Named,
}

/// What the session's policies rule of its own declarations, stated once at its open
/// ([`SessionTables::rule`]). Each policy is held as the session's policy holds it ([`Bound`]), so
/// one the build fixes to a value is held in no byte and read as a constant, and the branches of
/// its other values are not built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeclareRules {
    /// `write-filter-scope`: `off` asks a write filter's Interest of no peer.
    filter_scope: Bound<WriteFilterScope, { WriteFilterScope::HELD }>,
    /// `local-subscriber` and `local-queryable`: whether the session delivers to its own
    /// subscribers and to its own queryables, which a write filter counts only where its entity
    /// sends to its own session too.
    own_subscribers: Bound<LocalSubscriber, { LocalSubscriber::HELD }>,
    own_queryables: Bound<LocalQueryable, { LocalQueryable::HELD }>,
    /// `entity-link-restriction`: whether a set of links an entity is limited to is honoured.
    honours: Bound<EntityLinkRestriction, { EntityLinkRestriction::HELD }>,
    /// `outbound-key-canon`: the gate each new key of the session's own is judged by before any
    /// link is told it.
    outbound: Bound<OutboundKeyCanon, { OutboundKeyCanon::HELD }>,
}

impl Default for DeclareRules {
    fn default() -> Self {
        Self::UNRULED
    }
}

impl DeclareRules {
    /// The rules of tables no open has ruled yet: upstream's, each where the build's domain holds
    /// it, as the tables' zero bytes are.
    const UNRULED: Self = Self {
        filter_scope: Bound::or_build_default(
            WriteFilterScope::Session,
            WriteFilterScope::Session as usize,
        ),
        own_subscribers: Bound::or_build_default(
            LocalSubscriber::Off,
            LocalSubscriber::Off as usize,
        ),
        own_queryables: Bound::or_build_default(LocalQueryable::Off, LocalQueryable::Off as usize),
        honours: Bound::or_build_default(
            EntityLinkRestriction::Off,
            EntityLinkRestriction::Off as usize,
        ),
        outbound: Bound::or_build_default(OutboundKeyCanon::Off, OutboundKeyCanon::Off as usize),
    };

    /// The rules `policy` states. Each value is one the policy holds, so inside the build's
    /// domain.
    pub(crate) fn of(policy: &SessionPolicy) -> Self {
        Self {
            filter_scope: Bound::inside(policy.write_filter_scope()),
            own_subscribers: Bound::inside(LocalSubscriber::from(policy.local_subscriber())),
            own_queryables: Bound::inside(LocalQueryable::from(policy.local_queryable())),
            honours: Bound::inside(EntityLinkRestriction::from(
                policy.entity_link_restriction(),
            )),
            outbound: Bound::inside(OutboundKeyCanon::from(policy.outbound_key_canon())),
        }
    }

    /// Whether a write filter asks no Interest of the peers.
    fn filters_ask_none(self) -> bool {
        self.filter_scope.get() == WriteFilterScope::Off
    }

    /// Whether a write filter counts the session's own entities of `plane`.
    fn counts_own(self, plane: Plane) -> bool {
        match plane {
            Plane::Subscribers => self.own_subscribers.get() == LocalSubscriber::On,
            Plane::Queryables { .. } => self.own_queryables.get() == LocalQueryable::On,
        }
    }

    /// Whether a set of links an entity is limited to is honoured.
    fn honours(self) -> bool {
        self.honours.get() == EntityLinkRestriction::On
    }

    /// The gate each new key of the session's own is judged by.
    fn outbound(self) -> OutboundKeyGate {
        if self.outbound.get() == OutboundKeyCanon::On {
            OutboundKeyGate::Canon
        } else {
            OutboundKeyGate::AsHeld
        }
    }
}

/// How much of an entity's key the entity's own declaration covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnPrefix {
    /// The whole key (zenoh-pico's `_z_declared_keyexpr_declare`).
    Whole,
    /// The key up to its first wild chunk (zenoh-pico's
    /// `_z_declared_keyexpr_declare_non_wild_prefix`).
    NonWild,
    /// None of it: the entity declares no key of its own, as upstream's liveliness token
    /// (`zenoh/src/api/session.rs` @ `wire_expr: key_expr.to_wire(self).to_owned(),`).
    Nothing,
}

impl OwnPrefix {
    /// `key` cut where the declaration ends: the part it covers and the rest.
    pub fn split(self, key: &str) -> (&str, &str) {
        match self {
            Self::Whole => (key, ""),
            Self::Nothing => ("", key),
            // A cut that is no boundary of the text covers nothing, as `non_wild_prefix` does.
            Self::NonWild => key.split_at_checked(non_wild_len(key)).unwrap_or(("", key)),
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
    key.get(..non_wild_len(key)).unwrap_or_default()
}

/// A kind of entity whose key its declaration names: what [`EntityKeyDeclaration::rule`] is read
/// for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyedKind {
    /// A subscriber.
    Subscriber,
    /// A queryable.
    Queryable,
    /// A liveliness token.
    Token,
    /// A liveliness subscriber, whose Interest names the key.
    LivelinessSubscriber,
}

/// What an entity declares of its key and which key it is announced on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnKeyRule {
    /// How much of the key the entity's own declaration covers.
    pub own: OwnPrefix,
    /// Whether it is announced on the key the program handed; otherwise on its own declaration.
    pub on_callers_key: bool,
}

impl EntityKeyDeclaration {
    /// The rule an entity of `kind` declares its key by under this value (`entity-key-declaration`):
    /// the one reading of the policy.
    pub const fn rule(self, kind: KeyedKind) -> OwnKeyRule {
        let (own, on_callers_key) = match (in_build(self), kind) {
            (_, KeyedKind::Queryable) => (OwnPrefix::NonWild, false),
            (Self::Zenoh, KeyedKind::Subscriber) => (OwnPrefix::NonWild, false),
            (Self::ZenohPico, KeyedKind::Subscriber) => (OwnPrefix::NonWild, true),
            (Self::Zenoh, KeyedKind::Token | KeyedKind::LivelinessSubscriber) => {
                (OwnPrefix::Nothing, true)
            }
            (Self::ZenohPico, KeyedKind::Token | KeyedKind::LivelinessSubscriber) => {
                (OwnPrefix::Whole, false)
            }
        };
        OwnKeyRule {
            own,
            on_callers_key,
        }
    }
}

/// How many bytes of `key` its non-wild prefix ([`non_wild_prefix`]) covers.
fn non_wild_len(key: &str) -> usize {
    let bytes = key.as_bytes();
    match bytes.iter().position(|&b| b == b'*') {
        Some(star) => bytes
            .get(..star)
            .and_then(|head| head.iter().rposition(|&b| b == b'/'))
            .unwrap_or(0),
        None => bytes.len(),
    }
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

/// The part of a key an entity's own declaration covers, the key past it, and the declaration that
/// covers that part already: the id `0` for an empty part, which declares nothing, and the
/// caller's when it covers exactly that part; `None` when the part is to be declared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnCut<'k> {
    pub prefix: &'k str,
    pub rest: &'k str,
    pub named: Option<KeyexprRef>,
}

impl<'k> OwnCut<'k> {
    /// The cut of `key` up to `own`, the caller holding `held`. Refused with
    /// [`RegisterError::KeyexprTooLong`] for a key longer than `longest`, the session's bound,
    /// before anything is declared, so that no declaration is sent for an entity the session
    /// cannot keep.
    #[inline]
    pub fn of(
        longest: Quota,
        key: &'k str,
        own: OwnPrefix,
        held: Option<HeldDeclaration>,
    ) -> Result<Self, RegisterError> {
        measured(longest, key)?;
        let (prefix, rest) = own.split(key);
        // zenoh-pico's `_z_keyexpr_declare_prefix`: an empty prefix declares nothing. Its
        // `_z_declared_keyexpr_is_fully_optimized` and `_is_non_wild_prefix_optimized` arms: the
        // caller's key is the declaration already.
        let named = if prefix.is_empty() {
            Some(KeyexprRef::by_id(0))
        } else {
            held.filter(|held| held.prefix_len == prefix.len())
                .map(|held| held.declaration)
        };
        Ok(Self {
            prefix,
            rest,
            named,
        })
    }
}

/// `key` refused with [`RegisterError::KeyexprTooLong`] where it is longer than `longest`.
#[inline]
fn measured(longest: Quota, key: &str) -> Result<(), RegisterError> {
    if longest.admits(key.len()) {
        Ok(())
    } else {
        Err(RegisterError::KeyexprTooLong)
    }
}

/// How a declaration's key is named, as its caller states it: by the caller's declaration, or by
/// the entity's own, as zenoh-pico's declaration of an entity declares its key first
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `_z_declared_keyexpr_declare_non_wild_prefix(zn, &s._key, keyexpr)`). The key is cut once, where
/// its order is made ([`DeclareOrder::new`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyStated {
    /// By the declaration the caller named it by, which goes on the wire with its first entity,
    /// its retraction naming `retraction`, `None` for none.
    Given { retraction: Option<RetractionKey> },
    /// By the entity's own declaration of the key up to `cut`, the caller holding `held`, its
    /// retraction naming its own key where `retracts`; announced on the key the caller handed
    /// where `announced`, or on that declaration. The session's key gate admits the key in the
    /// role `gate` names first, `None` for one it does not ask.
    Own {
        cut: OwnPrefix,
        held: Option<HeldDeclaration>,
        retracts: bool,
        announced: bool,
        gate: Option<EntityKind>,
    },
}

/// A declaration of the session's own as its door orders it, handed whole to the tables' one
/// declaration ([`SessionTables::declare`]): its key and how its caller states the key is named,
/// what the key the caller handed names, and the links it is limited to.
#[derive(Clone, Copy, Debug)]
pub struct DeclareOrder<'k> {
    /// The entity's key.
    key: &'k str,
    /// How the key is named.
    stated: KeyStated,
    /// The part of the key the entity's own declaration covers ([`OwnCut::of`]), `None` for a
    /// key the caller named, whose declaration measured it; refused for a key longer than the
    /// session holds. Made once by [`Self::new`] for every reader of the order (the door's
    /// refusals, the key step, the retraction, the Interest's name): a cut made at each reader
    /// is compiled into each.
    cut: Result<Option<OwnCut<'k>>, RegisterError>,
    /// The declaration the key the caller handed names, the id `0` for none.
    pub given: KeyexprRef,
    /// What that key states as the entity's own declaration, and whether it hands the row its
    /// hold: what the row owns of a key the caller named.
    pub given_own: KeyexprRef,
    pub given_hands: bool,
    /// The links the entity is limited to, which its own declaration is declared on.
    pub links: RowLinks,
    /// Whether the entity is limited to a set at all.
    pub restricted: bool,
}

impl<'k> DeclareOrder<'k> {
    /// The order of an entity on `key`, named as `stated` says, the session holding keys up to
    /// `longest`: the key the caller handed names `given`, states `given_own` as the entity's own
    /// declaration and hands the row its hold where `given_hands`; limited to a set where
    /// `restricted`, on every link until the take sets [`Self::links`]. The key is cut here, once.
    #[inline]
    pub fn new(
        key: &'k str,
        stated: KeyStated,
        longest: Quota,
        given: KeyexprRef,
        given_own: KeyexprRef,
        given_hands: bool,
        restricted: bool,
    ) -> Self {
        let cut = match stated {
            KeyStated::Given { .. } => Ok(None),
            KeyStated::Own { cut, held, .. } => OwnCut::of(longest, key, cut, held).map(Some),
        };
        Self {
            key,
            stated,
            cut,
            given,
            given_own,
            given_hands,
            links: RowLinks::ANY,
            restricted,
        }
    }

    /// The entity's key.
    pub fn key(&self) -> &'k str {
        self.key
    }

    /// This order on `key` in place of the key it was made on, cut again as [`Self::new`] cuts
    /// it, the session holding keys up to `longest`: for a key the session keeps in another form
    /// than the caller handed (its canon form, kept under the take that declares it), which every
    /// reader of the order then reads.
    pub fn keyed<'f>(&self, key: &'f str, longest: Quota) -> DeclareOrder<'f> {
        DeclareOrder {
            links: self.links,
            ..DeclareOrder::new(
                key,
                self.stated,
                longest,
                self.given,
                self.given_own,
                self.given_hands,
                self.restricted,
            )
        }
    }

    /// `why`, a refusal before the key step, at the step the key step answers it at: a key the
    /// entity's own declaration names past the session's bound first, at the key; a kind this
    /// build keeps no row of at the entity; any other at the key where the step would declare
    /// one, and at the entity where the key is the caller's or named already.
    pub fn refused(&self, why: Unnamed) -> RefusedAt {
        match self.cut {
            Err(long) => RefusedAt::Key(Unnamed::Table(long)),
            Ok(Some(OwnCut { named: None, .. })) if !matches!(why, Unnamed::NotBuilt) => {
                RefusedAt::Key(why)
            }
            Ok(_) => RefusedAt::Entity(why),
        }
    }

    /// The key past the entity's own declaration: the whole key where the caller named it, and
    /// where the cut refused it, an order the key step refuses before anything reads its rest.
    fn rest(&self) -> &'k str {
        match self.cut {
            Ok(Some(cut)) => cut.rest,
            Ok(None) | Err(_) => self.key,
        }
    }

    /// The retraction of the entity whose kind's retraction names `retract` beside its id, and
    /// whose own declaration the key step left as `own`.
    fn retraction(&self, retract: RetractAs, own: Option<KeyexprRef>) -> Retraction {
        let named = match self.stated {
            KeyStated::Given { retraction } => retraction,
            KeyStated::Own { retracts, .. } => retracts.then(|| match own {
                Some(own) if own.id != 0 => RetractionKey::declared(own.id, self.rest()),
                _ => RetractionKey::literal(),
            }),
        };
        match (retract, named) {
            (RetractAs::Named, Some(key)) => Retraction::Named(key),
            (RetractAs::AsAnnounced, Some(_)) => Retraction::AsAnnounced,
            _ => Retraction::ById,
        }
    }

    /// The declaration the entity's row names its key by, and the one it owns with whether it
    /// takes the step's hold of it (`handed`): the step's own declaration `own` where it names the
    /// key, unless the entity is announced on the caller's key, which it then owns all the same.
    fn row_keys(&self, own: Option<KeyexprRef>, handed: bool) -> (KeyexprRef, (KeyexprRef, bool)) {
        match self.stated {
            KeyStated::Given { .. } => (self.given, (self.given_own, self.given_hands)),
            KeyStated::Own { announced, .. } => {
                let own = own.unwrap_or_default();
                let declared = if announced { self.given } else { own };
                (declared, (own, handed))
            }
        }
    }

    /// How a write filter's Interest names its key: by the entity's own declaration where that
    /// names the key on the wire, with the rest past it, the whole key where it covers none;
    /// as `name` says otherwise.
    pub fn interest_name(
        &self,
        own: Option<KeyexprRef>,
        name: InterestName<'k>,
    ) -> InterestName<'k> {
        match self.stated {
            KeyStated::Own {
                announced: false, ..
            } => {
                let (mapping_id, suffix) = match own {
                    Some(own) if own.id != 0 => (own.id, self.rest()),
                    _ => (0, self.key),
                };
                InterestName {
                    mapping_id,
                    suffix: crate::wire_key::KeyText::new(suffix),
                    aggregate: name.aggregate,
                }
            }
            _ => name,
        }
    }
}

/// Why a key step refused, by the step a caller answers it at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefusedAt {
    /// The declaration of the entity's own key.
    Key(Unnamed),
    /// The entity, its key named already or the caller's.
    Entity(Unnamed),
    /// The entity's own id: every one was handed out.
    Id,
}

/// What refused a key step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unnamed {
    /// The tables: no room, no id, a key they cannot keep.
    Table(RegisterError),
    /// The session's closed key gate, for the key in its role.
    Gate(crate::key_gate::Refusal),
    /// A set of links the session honours none of.
    SetNotHonoured,
    /// The outbound key gate, which no link would carry the key past.
    Outbound,
    /// The telling: a client's one link refused a row of it.
    Untold,
    /// The entity's kind: one this build keeps no row of, which another crate of the build
    /// turned on in the port.
    NotBuilt,
    /// The session: its close has begun.
    Closed,
}

/// What a declaration's row keeps beside its key ([`SessionTables::declare`]).
pub enum RowAsk<'k, 's, C> {
    /// An entity whose row keeps a callback, or the session's own token: its facts and the order
    /// its door made, in the caller's place, which the row's callback is made of once, at the
    /// row's write. The order leaves the place only for the write; a refusal leaves it there.
    Listener(&'s mut Option<ListenerAsk<C>>),
    /// A write filter, as [`EntityAsk::WriteFilter`] states one: what it counts, whether the
    /// session's own entities and the peers' declarations count, how its Interest names its key
    /// where the filter's own declaration does not ([`DeclareOrder::interest_name`]), when the
    /// session's faces are asked it, and the schema of its entity's encoding; and how a write of
    /// its entity that brings nothing of its own is sent plain, `None` for the general way, which
    /// its row keeps where the entity's own declaration names its key.
    WriteFilter {
        plane: Plane,
        count_local: bool,
        count_peers: bool,
        name: InterestName<'k>,
        asks: Asking,
        schema: Option<&'k [u8]>,
        #[cfg(feature = "alloc")]
        plain: Option<crate::publish_options::PlainPutParams>,
    },
}

/// What the one declaration reads of the session beside its tables, from its caller, which holds
/// the faces and the aggregates ([`SessionTables::declare`]).
pub trait DeclareSide {
    /// Whether some peer of the session is a router.
    fn router_peer(&self) -> bool;

    /// Whether an aggregate of the caller's stands for the entity on `key`, which is then told to
    /// no peer and asks nothing of its own, the aggregate's row told for it: a subscriber that
    /// hears `origin`, or a publisher's write filter for `None`. The caller keeps the aggregate
    /// it answers yes for, to declare it with the entity. None stands where the caller keeps no
    /// aggregates.
    fn stands_on(&mut self, _key: &str, _origin: Option<Locality>) -> bool {
        false
    }
}

impl<R: Fn() -> bool> DeclareSide for R {
    fn router_peer(&self) -> bool {
        self()
    }
}

/// What an entity's row keeps beside its callback, as its declaration answers it
/// ([`Made::listener`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListenerFacts {
    /// The entity's kind.
    pub kind: ListenerKind,
    /// The origins a subscriber hears or a queryable answers; any for a token and a liveliness
    /// subscriber.
    pub origin: Locality,
    /// Whether a queryable answers for the whole of its key.
    pub complete: bool,
    /// Whether a liveliness subscriber asks for the tokens alive, or a queryable answers for a
    /// history cache.
    pub history: bool,
}

/// When a write filter asks the session's faces its Interest ([`RowAsk::WriteFilter`]), where
/// the session's `write-filter-scope` asks any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asking {
    /// Never: the filter's entity sends to its own session alone.
    Never,
    /// Always, as zenoh-pico's client asks it.
    Always,
    /// Only while some peer of the session is a router, as zenoh-pico's peer asks it, read as the
    /// filter is declared.
    WhileRouterPeer,
}

impl Asking {
    /// Whether the Interest is asked, `router_peer` read only where the rule asks it.
    pub fn asks(self, router_peer: impl FnOnce() -> bool) -> bool {
        match self {
            Self::Never => false,
            Self::Always => true,
            Self::WhileRouterPeer => router_peer(),
        }
    }
}

impl<C> RowAsk<'_, '_, C> {
    /// What the entity's retraction names beside its id, by its kind: [`Unnamed::NotBuilt`] for
    /// an entity's order of a kind this build keeps no row of, which its door left out.
    pub(super) fn retract(&self) -> Result<RetractAs, Unnamed> {
        match self {
            Self::Listener(place) => match place.as_ref().map(ListenerAsk::kind) {
                None => Err(Unnamed::NotBuilt),
                // zenoh-pico's token takes the session's next entity id
                // (`vendor/zenoh-pico/src/net/liveliness.c` @ `uint32_t id = _z_get_entity_id(_Z_RC_IN_VAL(zn));`).
                // A token's retraction names its key as its announcement does, and no door lends
                // its key.
                Some(ListenerKind::Token) => Ok(RetractAs::AsAnnounced),
                // Its Interest names no key when it ends: its id alone does.
                Some(ListenerKind::Tokens) => Ok(RetractAs::ById),
                Some(_) => Ok(RetractAs::Named),
            },
            Self::WriteFilter { .. } => Ok(RetractAs::ById),
        }
    }
}

/// What the peers are told of a key step, in the order it is told ([`SessionTables::declare_own`],
/// [`Made::told`]); the default is nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyTold {
    /// The retired declaration a full table evicted for room, whose retraction is told first.
    pub evicted: Option<KeyexprGone>,
    /// The own declaration held once more that the peers are told again, where the session's
    /// `redeclared-key-announce` says `again`.
    pub again: Option<KeyexprHandle>,
    /// The rows the peers are told, in order: the own declaration made, then, once the entity's
    /// row stands ([`SessionTables::declare`]), the caller's declaration and the own one each
    /// moved to the wire with this first entity.
    pub rows: [Option<KeyexprHandle>; 3],
}

/// A declaration made ([`SessionTables::declare`]), answered by value: the entity's row, and what
/// its key step took that the caller reads, the rows the peers are told among it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Made<'k> {
    /// The entity's row.
    pub entity: DeclaredEntity,
    /// The entity's own declaration, `None` for a key the caller named.
    pub own: Option<KeyexprRef>,
    /// Whether the step made that declaration new.
    pub made: bool,
    /// The id a numbered entity took, `0` for none.
    pub id: EntityId,
    /// What the peers are told of the declaration, in order, before the entity.
    pub told: KeyTold,
    /// How a write filter's Interest names its key, which each group is asked by whether the
    /// session's faces are asked it or not; `None` for an entity of another kind, and for every
    /// filter under `write-filter-scope = off`, which asks no one.
    pub interest: Option<InterestName<'k>>,
    /// What an entity's row keeps beside its callback, `None` for a write filter.
    pub listener: Option<ListenerFacts>,
}

impl Made<'_> {
    /// What a caller keeps of the declaration past the take that made it: all of it but the name
    /// its Interest was asked by ([`Self::interest`]), which borrows the order's key and is read
    /// under that take.
    pub fn past_take(self) -> Made<'static> {
        Made {
            entity: self.entity,
            own: self.own,
            made: self.made,
            id: self.id,
            told: self.told,
            interest: None,
            listener: self.listener,
        }
    }
}

/// The own declaration of an entity's key its key step judged ([`SessionTables::judge_key`]),
/// nothing changed yet.
enum OwnJudged<P: Storage> {
    /// None: a key the caller named, which the caller's declarations name.
    None,
    /// The caller's, held by the caller, which the row holds too.
    Held(KeyexprRef),
    /// The session's own, found or made, whose step's hold the row takes over.
    Own(KeyJudged<P>),
}

impl<P: Storage> OwnJudged<P> {
    /// The entity's own declaration as its holder names it before it is written: a new one by the
    /// id it takes, at no row yet.
    fn named(&self) -> Option<KeyexprRef> {
        match self {
            Self::None => None,
            Self::Held(held) => Some(*held),
            Self::Own(KeyJudged::Again { found, id, .. }) => Some(KeyexprRef {
                id: *id,
                row: Some(found.handle),
            }),
            Self::Own(KeyJudged::New(new)) => Some(KeyexprRef::by_id(new.id())),
        }
    }
}

/// What an entity's row asks once its declaration was judged, before its place is taken
/// ([`SessionTables::declare`]).
enum RowPending<'k, 's, C> {
    /// An entity whose row keeps a callback, its ask in the caller's place.
    Listener {
        room: Result<(), RegisterError>,
        facts: RowFacts,
        ask: &'s mut Option<ListenerAsk<C>>,
    },
    /// A write filter, numbered as `number` says.
    Filter {
        ask: FilterAsk<'k>,
        number: FilterNumber<'k>,
        form: KeyForm,
    },
}

/// The row of a declaration judged, its place taken ([`SessionTables::declare`]): an entity's
/// with its callback taken out of the caller's place, or a write filter's.
enum RowPlace<'a, 's, F: RowCallbacks, P: Storage, C> {
    Listener {
        place: SubscriberPlace<'a, F, P>,
        ask: ListenerAsk<C>,
        slot: &'s mut Option<ListenerAsk<C>>,
    },
    Filter(FilterPlace<'a, P>),
}

impl<F: RowCallbacks, P: Storage> SessionTables<F, P> {
    /// Declare `prefix` as the session's own on `links`, or hold the declaration of it the session
    /// made already once more, under an id `usable` admits: judged whole first
    /// ([`Self::judge_own`]), so a refusal changes nothing, then written. A full table makes room
    /// of a declaration the session keeps for the peers until its close. What the peers are told of
    /// it is written to `told`, which the caller hands as nothing told: the row told now, a new one
    /// the session tells as it is made, the row told again, and the declaration evicted for room,
    /// whose retraction goes first.
    // Out of line: the program's declaration of a key is this body.
    #[inline(never)]
    pub fn declare_own(
        &mut self,
        prefix: &str,
        links: RowLinks,
        usable: impl KeyIdRule,
        told: &mut KeyTold,
    ) -> Result<KeyexprDeclared, Unnamed> {
        let declared = match self.judge_own(prefix, links, usable)? {
            KeyJudged::Again { found, id, revive } => self.hold_again(found, id, revive),
            KeyJudged::New(new) => {
                let lend = self.keyexprs_lend();
                let (_, keyexprs, next_expr) = self.split();
                let placed = place_keyexpr::<P>(keyexprs, lend, new, next_expr)
                    .map(|place| (place.evicted(), place.put().0));
                match placed {
                    Ok((evicted, declared)) => {
                        told.evicted = evicted;
                        declared
                    }
                    Err((why, evicted)) => {
                        told.evicted = self.owe_evicted(evicted);
                        return Err(Unnamed::Table(why));
                    }
                }
            }
        };
        self.owe_evicted(told.evicted);
        self.tell_own(&declared, told);
        Ok(declared)
    }

    /// Judge the session's own declaration of `prefix` on `links` ([`Self::judge_keyexpr`]),
    /// a full table making room of a retired one, and a new key the session's outbound gate
    /// refuses (`outbound-key-canon`, [`DeclareRules`]) refused, as no link would carry it.
    fn judge_own(
        &self,
        prefix: &str,
        links: RowLinks,
        usable: impl KeyIdRule,
    ) -> Result<KeyJudged<P>, Unnamed> {
        let judged = self
            .judge_keyexpr(prefix, links, false, usable, true)
            .map_err(Unnamed::Table)?;
        match &judged {
            KeyJudged::New(new) if self.declare_rules.outbound().refuses(new.key()) => {
                Err(Unnamed::Outbound)
            }
            _ => Ok(judged),
        }
    }

    /// The retraction of `evicted`, the retired declaration a full table took out for room, owed
    /// to the faces it was told to; answered back for the caller to tell first.
    fn owe_evicted(&mut self, evicted: Option<KeyexprGone>) -> Option<KeyexprGone> {
        if let Some(gone) = &evicted {
            self.owe_keyexpr_retraction(gone);
        }
        evicted
    }

    /// What the peers are told of the session's own declaration `declared`: a new one on the
    /// wire as it is made, one held once more again where the session's
    /// `redeclared-key-announce` says `again`.
    fn tell_own(&self, declared: &KeyexprDeclared, told: &mut KeyTold) {
        let on_wire = self.keyexpr(declared.handle).is_some_and(|row| row.told());
        told.rows[0] = (declared.new && on_wire).then_some(declared.handle);
        told.again =
            (!declared.new && on_wire && self.keyexpr_rules.again()).then_some(declared.handle);
    }

    /// The key step of `order` in zenoh-pico's order, judged, nothing kept: a set the session
    /// honours none of refused by name, the key admitted by the closed key gate in its role, the
    /// entity's own declaration found or to be made ([`Self::judge_own`]), and, where the entity
    /// is `numbered` apart, the id it takes, left but not handed out.
    fn judge_key(
        &mut self,
        order: &DeclareOrder<'_>,
        numbered: bool,
        usable: impl KeyIdRule,
    ) -> Result<(OwnJudged<P>, EntityId), RefusedAt> {
        let cut = order
            .cut
            .map_err(|why| RefusedAt::Key(Unnamed::Table(why)))?;
        let (
            Some(OwnCut {
                prefix,
                named: held,
                ..
            }),
            KeyStated::Own { gate, .. },
        ) = (cut, order.stated)
        else {
            return Ok((OwnJudged::None, 0));
        };
        if order.restricted && !self.declare_rules.honours() {
            return Err(match held {
                None => RefusedAt::Key(Unnamed::SetNotHonoured),
                Some(_) => RefusedAt::Entity(Unnamed::SetNotHonoured),
            });
        }
        if let (true, Some(kind)) = (CLOSED_BUILT, gate) {
            self.admit_declared(order.key, kind)
                .map_err(|why| RefusedAt::Entity(Unnamed::Gate(why)))?;
        }
        let own = match held {
            Some(held) => OwnJudged::Held(held),
            None => OwnJudged::Own(
                self.judge_own(prefix, order.links, usable)
                    .map_err(RefusedAt::Key)?,
            ),
        };
        // zenoh-pico takes a writer's id once its key is declared and before its filter is
        // made, whose Interest takes the next (`vendor/zenoh-pico/src/net/primitives.c` @
        // `publisher->_id = _z_get_entity_id(_Z_RC_IN_VAL(zn));`).
        let entity = match numbered {
            true => self.next_entity_id().ok_or(RefusedAt::Id)?,
            false => 0,
        };
        Ok((own, entity))
    }

    /// Declare the entity `order` names, whose row keeps what `row` asks, in one take: judged
    /// whole first, nothing kept ([`Self::judge_key`], then the row's admission and the place of
    /// its key's own declaration, a full table's room made last), then written, which nothing
    /// refuses: the key's own declaration made or held once more, then the row, its key named and
    /// owned as the step judged it and retracted as its kind names. An entity's row callback is
    /// made of its order by `make` once, where the row is written. Made, the declarations its key
    /// is named by are moved to the wire with it ([`KeyTold::rows`]), nothing of it told yet: the
    /// caller tells the step's rows, then the entity's. Refused, nothing of the tables changed,
    /// and an entity's order stays in the caller's place as the door made it, for the caller to
    /// let go of where it holds no lock. A write filter asks the faces its Interest as its rule
    /// says ([`Asking`]), whether a router is a peer read of `side` only where the rule asks it,
    /// and is answered with the name each group is asked by ([`Made::interest`]); an entity is
    /// answered with what its row keeps beside its callback ([`Made::listener`]). `side` says
    /// which entity an aggregate of its own stands for ([`DeclareSide::stands_on`]).
    // Out of line, every kind's declaration this one body.
    #[inline(never)]
    pub fn declare<'k, C>(
        &mut self,
        order: &DeclareOrder<'k>,
        entity: RowAsk<'k, '_, C>,
        make: impl FnOnce(C) -> ListenerCallback<F>,
        usable: impl KeyIdRule,
        side: &mut impl DeclareSide,
    ) -> Result<Made<'k>, RefusedAt> {
        let retract = entity.retract().map_err(|why| order.refused(why))?;
        let numbered = matches!(entity, RowAsk::WriteFilter { .. });
        let (own, entity_id) = self.judge_key(order, numbered, usable)?;
        let named = own.named();
        let (declared, (own_ref, handed)) = order.row_keys(named, matches!(own, OwnJudged::Own(_)));
        let form = self
            .key_form_at(declared, order.retraction(retract, named))
            .owning(self.own_at(own_ref, handed));
        // A new own declaration is written before the row, which is named by it then: its key too
        // where the key is named by its own declaration.
        let names_key = declared == own_ref;
        let (again, new) = match own {
            OwnJudged::Own(KeyJudged::Again { found, id, revive }) => {
                (Some((found, id, revive)), None)
            }
            OwnJudged::Own(KeyJudged::New(new)) => (None, Some(new)),
            OwnJudged::None | OwnJudged::Held(_) => (None, None),
        };
        let evicts = new.as_ref().and_then(NewKeyexpr::evicts);
        let table = |why| RefusedAt::Entity(Unnamed::Table(why));
        let mut interest = None;
        let mut listener = None;
        let pending = match entity {
            // A subscriber an aggregate includes is told to no peer.
            RowAsk::Listener(ask) => {
                listener = ask.as_ref().map(|ask| ListenerFacts {
                    kind: ask.kind(),
                    origin: ask.origin(),
                    complete: ask.complete(),
                    history: ask.history(),
                });
                #[cfg(feature = "declaration-aggregation")]
                if let Some(samples) = ask
                    .as_mut()
                    .filter(|ask| ask.kind() == ListenerKind::Samples)
                {
                    if side.stands_on(order.key, Some(samples.origin())) {
                        samples.make_untold();
                    }
                }
                let facts = ask
                    .as_ref()
                    .map(|ask| RowFacts {
                        links: order.links,
                        ..ask.facts
                    })
                    .ok_or(table(RegisterError::TableFull))?;
                RowPending::Listener {
                    room: self.entity_room(facts.kind, facts.history),
                    facts,
                    ask,
                }
            }
            // A write filter counts the session's own entities only where the session delivers
            // to them, and asks nothing of the peers under `write-filter-scope = off`.
            RowAsk::WriteFilter {
                plane,
                count_local,
                count_peers,
                name,
                asks,
                schema,
                #[cfg(feature = "alloc")]
                plain,
            } => {
                let rules = self.declare_rules;
                // The row keeps the entity's id and its plain way as it is put, under this take:
                // the way only where the entity's own declaration names its key, whose head a
                // plain Put writes.
                let ask = FilterAsk {
                    plane,
                    key: order.key,
                    count_local: count_local && rules.counts_own(plane),
                    count_peers,
                    schema,
                    entity: entity_id,
                    #[cfg(feature = "alloc")]
                    plain: plain.zip(named.filter(|own| own.id != 0)),
                };
                interest = (!rules.filters_ask_none()).then(|| order.interest_name(named, name));
                // A publisher's filter an aggregate includes asks nothing of its own where it would
                // ask: the aggregate's filter asks for it, once for every publisher under it.
                #[cfg(feature = "declaration-aggregation")]
                let asks = match asks.asks(|| side.router_peer()) {
                    true if matches!(plane, Plane::Subscribers)
                        && side.stands_on(order.key, None) =>
                    {
                        Asking::Never
                    }
                    true => Asking::Always,
                    false => Asking::Never,
                };
                // The groups are asked by the name whether the faces are asked it or not.
                let number = match interest {
                    Some(name) if asks.asks(|| side.router_peer()) => FilterNumber::Asks(name),
                    name => FilterNumber::Spends(name),
                };
                self.filter_room(plane, FilterOwner::Entity)
                    .map_err(table)?;
                RowPending::Filter {
                    ask,
                    number,
                    form: form.as_filters(),
                }
            }
        };
        let found = match &pending {
            RowPending::Listener { .. } => self.find_declarations(order.key, form, evicts),
            RowPending::Filter { form, .. } => self.find_declarations(order.key, *form, evicts),
        };
        let (subscribers, filters, keyexprs_lend) = (
            self.subscribers_lend(),
            self.write_filters_lend(),
            self.keyexprs_lend(),
        );
        let (parts, keyexprs, next_expr) = self.split();
        let mut row = match pending {
            RowPending::Listener { room, facts, ask } => {
                let place = parts
                    .admit_listener(room, subscribers, order.key, form, found, facts)
                    .map_err(table)?;
                // Past its admission nothing refuses the row but the room of its key's
                // declaration, which puts the ask back, so the ask leaves its place here.
                let Some(taken) = ask.take() else {
                    return Err(table(RegisterError::TableFull));
                };
                RowPlace::Listener {
                    place,
                    ask: taken,
                    slot: ask,
                }
            }
            RowPending::Filter { ask, number, form } => RowPlace::Filter(
                parts
                    .admit_filter(
                        ask,
                        number,
                        form,
                        found,
                        FilterOwner::Entity,
                        order.links,
                        filters,
                        EntityId::from(entity_id != 0),
                    )
                    .map_err(table)?,
            ),
        };
        let key = new
            .map(|new| place_keyexpr::<P>(keyexprs, keyexprs_lend, new, next_expr))
            .transpose();
        // A refusal is read off before the place is taken out, so the tables are lent no more
        // once it is answered.
        let refused = key.as_ref().err().copied();
        let key = key.ok().flatten();
        if let Some((why, evicted)) = refused {
            drop(key);
            row.refused();
            self.owe_evicted(evicted);
            return Err(RefusedAt::Key(Unnamed::Table(why)));
        }
        // Judged whole: from here nothing refuses.
        let evicted = key.as_ref().and_then(KeyexprPlace::evicted);
        let made = key.map(|place| {
            let (declared, found) = place.put();
            row.name_made(found, names_key);
            declared
        });
        let entity = row.put(make);
        let mut told = KeyTold {
            evicted: self.owe_evicted(evicted),
            ..KeyTold::default()
        };
        let made =
            made.or_else(|| again.map(|(found, id, revive)| self.hold_again(found, id, revive)));
        if let Some(made) = &made {
            self.tell_own(made, &mut told);
        }
        let own = match made {
            Some(made) => Some(KeyexprRef {
                id: made.id,
                row: Some(made.handle),
            }),
            None => named,
        };
        told.rows[1] = self.tell_keyexpr(order.given);
        told.rows[2] = own.and_then(|own| self.tell_keyexpr(own));
        Ok(Made {
            entity,
            own,
            made: made.is_some_and(|made| made.new),
            id: entity_id,
            told,
            interest,
            listener,
        })
    }

    /// Hold back the rows of the declaration `made` names from the `told`th on
    /// ([`KeyTold::rows`]), which no peer was told as a client's one link refused one: held
    /// `Local` again, so the entity's going, which takes the declaration back whole
    /// ([`Self::undeclare`]), takes them with nothing to retract.
    pub fn untell(&mut self, made: &Made<'_>, told: usize) {
        for row in made.told.rows.iter().skip(told).flatten() {
            self.untell_keyexpr(*row);
        }
    }
}

impl<F: RowCallbacks, P: Storage, C> RowPlace<'_, '_, F, P, C> {
    /// Write the row, an entity's callback made of its order by `make`: what it is declared as.
    fn put(self, make: impl FnOnce(C) -> ListenerCallback<F>) -> DeclaredEntity {
        match self {
            Self::Listener { place, ask, .. } => place.put_entity(make(ask.callback)),
            Self::Filter(place) => place.put().entity(),
        }
    }

    /// Let go of the row's place, refused after it was taken: an entity's order back in the
    /// caller's place as the door made it.
    fn refused(self) {
        if let Self::Listener { place, ask, slot } = self {
            drop(place);
            *slot = Some(ask);
        }
    }

    /// Name the entity's own key by `made`, the declaration of it written now, whose hold the
    /// declaration hands the row; a write filter holds its own declaration only where it names
    /// its key.
    fn name_made(&mut self, made: FoundDeclaration, names_key: bool) {
        match self {
            Self::Listener { place, .. } => place.place.name_made(made, names_key),
            Self::Filter(place) if names_key => place.place.name_made(made, true),
            Self::Filter(_) => {}
        }
    }
}
