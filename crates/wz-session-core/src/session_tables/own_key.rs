// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The key step of a declaration of the session's own, in one body of the tables: the declaration
//! that names the entity's key found or made, judged, numbered and moved to the wire, as
//! zenoh-pico's `_z_register_subscriber` declares its key before its row
//! (`vendor/zenoh-pico/src/net/primitives.c` @
//! `_z_declared_keyexpr_declare_non_wild_prefix(zn, &s._key, keyexpr)`). What the step answers
//! is the rows the caller tells the peers, in the order they are told; what it refuses, and what
//! the telling refuses after it, is given back here ([`SessionTables::declare`]), so no
//! caller keeps a value of its own of what the step took. [`SessionTables::declare`] is the step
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
    DeclaredEntity, FilterAsk, HeldKeyexprs, InterestName, KeyGoes, KeyIdRule, KeyexprDeclared,
    KeyexprGone, KeyexprHandle, KeyexprRef, LentRule, ListenerAsk, ListenerCallback, Plane,
    Retraction, RowCallbacks, SessionTables,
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
    /// takes the step's hold of it: the step's own declaration where it names the key, unless the
    /// entity is announced on the caller's key, which it then owns all the same.
    fn row_keys(&self, named: &Step) -> (KeyexprRef, (KeyexprRef, bool)) {
        match self.stated {
            KeyStated::Given { .. } => (self.given, (self.given_own, self.given_hands)),
            KeyStated::Own { announced, .. } => {
                let own = named.own.unwrap_or_default();
                let declared = if announced { self.given } else { own };
                (declared, (own, named.handed))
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

/// What a key step took ([`SessionTables::name_key`]), written where the one declaration keeps it;
/// the default is a step that took nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Step {
    /// The entity's own declaration, `None` for a key the caller named.
    own: Option<KeyexprRef>,
    /// Whether the step took a hold of it, which the entity's row takes over.
    handed: bool,
    /// Whether the step made it new.
    made: bool,
    /// The id a numbered entity took, `0` for none.
    entity: EntityId,
    /// What the peers are told of the step.
    told: KeyTold,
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

/// A declaration refused ([`SessionTables::declare`]): the step that refused, and the key
/// expression declarations that went as what it took was given back, the one a full table evicted
/// for room first, whose retractions the caller tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotDeclared {
    /// The step that refused.
    pub at: RefusedAt,
    /// The declarations that went, in the order their retractions are told.
    pub gone: [Option<KeyexprGone>; 4],
}

impl<F: RowCallbacks, P: Storage> SessionTables<F, P> {
    /// Declare `prefix` as the session's own on `links`, or hold the declaration of it the session
    /// made already once more, under an id `usable` admits: a full table makes room of a
    /// declaration the session keeps for the peers until its close, and a new key the session's
    /// outbound gate refuses (`outbound-key-canon`, [`DeclareRules`]) is not declared, as no link would
    /// carry it. What the peers are told of it is written to `told`, which the caller hands as
    /// nothing told: the row told now, a new one the session tells as it is made, the row told
    /// again, and the declaration evicted for room, whose retraction goes first; that one is
    /// written there when the key is refused too.
    // Out of line: the program's declaration of a key and every entity's key step are this body.
    // What it tells is written where the caller keeps it, so no answer of it is moved out again.
    #[inline(never)]
    pub fn declare_own(
        &mut self,
        prefix: &str,
        links: RowLinks,
        usable: impl KeyIdRule,
        told: &mut KeyTold,
    ) -> Result<KeyexprDeclared, Unnamed> {
        let made = match self.declare_keyexpr_on(prefix, links, false, LentRule(&usable)) {
            Err(RegisterError::TableFull) => {
                told.evicted = self.evict_retired_keyexpr();
                match told.evicted {
                    Some(_) => self.declare_keyexpr_on(prefix, links, false, LentRule(&usable)),
                    None => Err(RegisterError::TableFull),
                }
            }
            made => made,
        };
        let declared = made.map_err(Unnamed::Table)?;
        let on_wire = self.keyexpr(declared.handle).is_some_and(|row| row.told());
        if declared.new
            && self
                .keyexpr(declared.handle)
                .is_some_and(|row| self.declare_rules.outbound().refuses(row.key()))
        {
            self.let_go_of_keyexpr(declared.handle, KeyGoes::WithRow);
            return Err(Unnamed::Outbound);
        }
        told.rows[0] = (declared.new && on_wire).then_some(declared.handle);
        told.again =
            (!declared.new && on_wire && self.keyexpr_rules.again()).then_some(declared.handle);
        Ok(declared)
    }

    /// The key step of `order` in zenoh-pico's order, written to `step`, which the caller hands as
    /// a step that took nothing: a set the session honours none of refused by name, the key
    /// admitted by the closed key gate in its role, the entity's own declaration found or made
    /// ([`Self::declare_own`]), and the entity's id where it is `numbered` apart. Refused, what
    /// it took up to the refusal stays written to `step`, for the one declaration to give back.
    // Out of line: the one declaration's step and its row are two bodies, the step's read apart.
    #[inline(never)]
    fn name_key(
        &mut self,
        order: &DeclareOrder<'_>,
        numbered: bool,
        step: &mut Step,
        usable: impl KeyIdRule,
    ) -> Result<(), RefusedAt> {
        let cut = order
            .cut
            .map_err(|why| RefusedAt::Key(Unnamed::Table(why)))?;
        if let (
            Some(OwnCut {
                prefix,
                named: held,
                ..
            }),
            KeyStated::Own { gate, .. },
        ) = (cut, order.stated)
        {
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
                Some(held) => held,
                None => {
                    let made = self
                        .declare_own(prefix, order.links, usable, &mut step.told)
                        .map_err(RefusedAt::Key)?;
                    step.handed = true;
                    step.made = made.new;
                    KeyexprRef {
                        id: made.id,
                        row: Some(made.handle),
                    }
                }
            };
            step.own = Some(own);
            // zenoh-pico takes a writer's id once its key is declared and before its filter is
            // made, whose Interest takes the next (`vendor/zenoh-pico/src/net/primitives.c` @
            // `publisher->_id = _z_get_entity_id(_Z_RC_IN_VAL(zn));`).
            if numbered {
                step.entity = self.take_entity_id().ok_or(RefusedAt::Id)?;
            }
        }
        Ok(())
    }

    /// Declare the entity `order` names, whose row keeps what `row` asks, in one take: its key
    /// step ([`Self::name_key`]), then its row, its key named and owned as the step left it and
    /// retracted as its kind names. An entity's row callback is made of its order by `make` once,
    /// where the row is written ([`Self::declare_listener_on`]). Made, the declarations its key is
    /// named by are moved to the wire with it ([`KeyTold::rows`]), nothing of it told yet: the
    /// caller tells the step's rows, then the entity's, and takes the row back where a client's
    /// one link refuses one ([`Self::untell`]). Refused at either, what the step took is given
    /// back here, each hold let go of as its holder's going does, and the declarations that went
    /// with it are answered for the caller to tell their retractions, the one a full table evicted
    /// on the way first; an entity's order stays in the caller's place as the door made it, for
    /// the caller to let go of where it holds no lock. A write filter asks the faces its Interest
    /// as its rule says ([`Asking`]), whether a router is a peer read of `side` only where the
    /// rule asks it, and is answered with the name each group is asked by ([`Made::interest`]);
    /// an entity is answered with what its row keeps beside its callback ([`Made::listener`]).
    /// `side` says which entity an aggregate of its own stands for ([`DeclareSide::stands_on`]).
    // Out of line, every kind's declaration this one body: what it takes is written where it
    // keeps it, and what it answers is by value.
    #[inline(never)]
    pub fn declare<'k, C>(
        &mut self,
        order: &DeclareOrder<'k>,
        entity: RowAsk<'k, '_, C>,
        make: impl FnOnce(C) -> ListenerCallback<F>,
        usable: impl KeyIdRule,
        side: &mut impl DeclareSide,
    ) -> Result<Made<'k>, NotDeclared> {
        let retract = entity.retract().map_err(|why| NotDeclared {
            at: order.refused(why),
            gone: [None, None, None, None],
        })?;
        let mut step = Step::default();
        let numbered = matches!(entity, RowAsk::WriteFilter { .. });
        if let Err(at) = self.name_key(order, numbered, &mut step, usable) {
            return Err(self.give_back(&step, at, (None, None)));
        }
        let (declared, (own, handed)) = order.row_keys(&step);
        let form = self
            .key_form_at(declared, order.retraction(retract, step.own))
            .owning(self.own_at(own, handed));
        let mut interest = None;
        let mut listener = None;
        let written = match entity {
            // Taken out of the caller's place once the table admits the row, and left there when
            // the table refuses it. A subscriber an aggregate includes is told to no peer.
            RowAsk::Listener(place) => {
                listener = place.as_ref().map(|ask| ListenerFacts {
                    kind: ask.kind(),
                    origin: ask.origin(),
                    complete: ask.complete(),
                    history: ask.history(),
                });
                #[cfg(feature = "declaration-aggregation")]
                if let Some(samples) = place
                    .as_mut()
                    .filter(|ask| ask.kind() == ListenerKind::Samples)
                {
                    if side.stands_on(order.key, Some(samples.origin())) {
                        samples.make_untold();
                    }
                }
                self.declare_listener_on(order.key, form, place, make, order.links)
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
                let filter = FilterAsk {
                    plane,
                    key: order.key,
                    count_local: count_local && rules.counts_own(plane),
                    count_peers,
                    schema,
                    entity: step.entity,
                    #[cfg(feature = "alloc")]
                    plain: plain.zip(step.own.filter(|own| own.id != 0)),
                };
                interest = (!rules.filters_ask_none()).then(|| order.interest_name(step.own, name));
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
                    Some(name) if asks.asks(|| side.router_peer()) => {
                        super::FilterNumber::Asks(name)
                    }
                    name => super::FilterNumber::Spends(name),
                };
                self.put_entity_filter(filter, number, form, order.links)
                    .map_err(|why| (why, (None, None)))
            }
        };
        match written {
            Ok(entity) => {
                step.told.rows[1] = self.tell_keyexpr(order.given);
                step.told.rows[2] = step.own.and_then(|own| self.tell_keyexpr(own));
                Ok(Made {
                    entity,
                    own: step.own,
                    made: step.made,
                    id: step.entity,
                    told: step.told,
                    interest,
                    listener,
                })
            }
            Err((why, kept)) => {
                Err(self.give_back(&step, RefusedAt::Entity(Unnamed::Table(why)), kept))
            }
        }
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

    /// Give back what the key step `step` took, refused `at`, which no peer was told, and `kept`,
    /// the holds a refused row could not give back where they lie: the own declaration it made
    /// held `Local` again, the entity's id, and each hold let go of as its holder's going does.
    /// The declarations that went with their last hold are answered, after the one a full table
    /// evicted on the way, a declaration made now going with nothing to retract.
    // Out of line: a refused row and a refused step give back by this one body.
    #[inline(never)]
    fn give_back(
        &mut self,
        step: &Step,
        at: RefusedAt,
        (prefix, held): HeldKeyexprs,
    ) -> NotDeclared {
        if let Some(made) = step.told.rows[0] {
            self.untell_keyexpr(made);
        }
        if step.entity != 0 {
            self.next_entity.give_back(step.entity);
        }
        let own = step.own.and_then(|own| own.row).filter(|_| step.handed);
        let [prefix, held, own] = [prefix, held, own]
            .map(|hold| hold.and_then(|hold| self.let_go_of_keyexpr(hold, KeyGoes::AsRuled)));
        NotDeclared {
            at,
            gone: [step.told.evicted, prefix, held, own],
        }
    }
}
