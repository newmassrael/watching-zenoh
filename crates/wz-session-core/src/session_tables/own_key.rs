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

use crate::key_gate::{EntityKind, CLOSED_BUILT};
use crate::limit_binding::Quota;
use crate::link_restriction::RowLinks;
use crate::locality::Locality;
use crate::policy::EntityKeyDeclaration;
use crate::qos::QosLevels;
use crate::registry_error::RegisterError;
use crate::row_callback::ListenerKind;
use crate::session_zid::SessionZid;
use crate::wire_id::EntityId;

#[cfg(doc)]
use super::FilterFacts;
use super::{
    DeclaredEntity, FilterAsk, KeyForm, KeyGoes, KeyIdRule, KeyexprDeclared, KeyexprGone,
    KeyexprHandle, KeyexprRef, LentRule, ListenerAsk, ListenerCallback, OwnDeclaration, Plane,
    Retraction, RowCallbacks, SessionTables,
};
use crate::bounded::Storage;
use crate::policy::{
    EntityLinkRestriction, LocalQueryable, LocalSubscriber, SessionPolicy, WriteFilterScope,
};
use crate::policy_binding::{in_build, Bound, PolicyValue};

/// What the session's policies rule of its own declarations, stated once at its open
/// ([`SessionTables::rule`]). Each policy is held as the session's policy holds it ([`Bound`]), so
/// one the build fixes to a value is held in no byte and read as a constant, and the branches of
/// its other values are compiled out.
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
    /// A publisher, whose write filter's Interest names the key.
    Publisher,
    /// A querier, whose write filter's Interest names the key.
    Querier,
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
            (_, KeyedKind::Publisher | KeyedKind::Querier) => (OwnPrefix::Whole, false),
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

/// The part of a key an entity's own declaration covers, and the declaration that covers that part
/// already: the id `0` for an empty part, which declares nothing, and the
/// caller's when it covers exactly that part; `None` when the part is to be declared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnCut<'k> {
    pub prefix: &'k str,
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
        let (prefix, _) = own.split(key);
        // zenoh-pico's `_z_keyexpr_declare_prefix`: an empty prefix declares nothing. Its
        // `_z_declared_keyexpr_is_fully_optimized` and `_is_non_wild_prefix_optimized` arms: the
        // caller's key is the declaration already.
        let named = if prefix.is_empty() {
            Some(KeyexprRef::by_id(0))
        } else {
            held.filter(|held| held.prefix_len == prefix.len())
                .map(|held| held.declaration)
        };
        Ok(Self { prefix, named })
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
    /// By the declaration the caller named it by, `named`, the id `0` for a key it names by its
    /// text, which goes on the wire with its first entity; `own` is the declaration the caller
    /// states as the entity's own, the id `0` for none, its hold handed to the row where
    /// `hands`; its retraction naming its own key where `retracts`.
    Given {
        named: KeyexprRef,
        own: KeyexprRef,
        hands: bool,
        retracts: bool,
    },
    /// By the entity's own declaration of the key up to `cut`, the caller holding `held`, its
    /// retraction naming its own key where `retracts`; announced on the key the caller handed
    /// where `announced`, or on that declaration. The session's key gate admits the key in the
    /// entity's role first ([`RowAsk::gated_kind`]).
    Own {
        cut: OwnPrefix,
        held: Option<HeldDeclaration>,
        retracts: bool,
        announced: bool,
    },
}

impl KeyStated {
    /// The declaration `key`, the entity's, goes on the wire by as the caller named it, the id
    /// `0` for none: the one it states, or the one the caller holds where the entity is announced
    /// on the caller's key (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_declare_subscriber`);
    /// none for one longer than the key.
    pub(super) fn named(&self, key: &str) -> KeyexprRef {
        match *self {
            Self::Given { named, .. } => named,
            Self::Own {
                announced: true,
                held: Some(held),
                ..
            } if held.prefix_len <= key.len() => held.declaration,
            Self::Own { .. } => KeyexprRef::default(),
        }
    }
}

/// A declaration of the session's own as its door orders it, handed whole to the tables' one
/// declaration ([`SessionTables::declare`]): its key and how its caller states the key is named,
/// and the links it is limited to.
#[derive(Clone, Copy, Debug)]
pub struct DeclareOrder<'k> {
    /// The entity's key.
    key: &'k str,
    /// How the key is named.
    stated: KeyStated,
    /// The part of the key the entity's own declaration covers ([`OwnCut::of`]), `None` for a
    /// key the caller named, whose declaration measured it; refused for a key longer than the
    /// session holds. Made once by [`Self::new`] for every reader of the order (the door's
    /// refusals, the key step): a cut made at each reader
    /// is compiled into each.
    cut: Result<Option<OwnCut<'k>>, RegisterError>,
    /// The links the entity is limited to, which its own declaration is declared on.
    pub links: RowLinks,
    /// Whether the entity is limited to a set at all.
    pub restricted: bool,
}

impl<'k> DeclareOrder<'k> {
    /// The order of an entity on `key`, named as `stated` says, the session holding keys up to
    /// `longest`; limited to a set where `restricted`, on every link until the take sets
    /// [`Self::links`]. The key is cut here, once.
    // Out of line: the engine's declaration and its canon form of the key make it.
    #[inline(never)]
    pub fn new(key: &'k str, stated: KeyStated, longest: Quota, restricted: bool) -> Self {
        let cut = match stated {
            KeyStated::Given { .. } => Ok(None),
            KeyStated::Own { cut, held, .. } => OwnCut::of(longest, key, cut, held).map(Some),
        };
        Self {
            key,
            stated,
            cut,
            links: RowLinks::ANY,
            restricted,
        }
    }

    /// The entity's key.
    pub fn key(&self) -> &'k str {
        self.key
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

    /// What the entity's retraction names beside its id, `retract` by its kind: its id alone
    /// where the declaration states no key for it.
    fn retraction(&self, retract: Retraction) -> Retraction {
        match self.stated {
            KeyStated::Given { retracts: true, .. } | KeyStated::Own { retracts: true, .. } => {
                retract
            }
            _ => Retraction::ById,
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
    /// A write filter, as its row keeps it: what it counts; the word of what every write of its
    /// entity is sent with ([`FilterFacts::word`]), whose destination says whether the session's
    /// own entities and the peers' declarations count; the timeout every get of a querier is asked
    /// with, zero for a publisher; the one node its writes are addressed to, `None` for every
    /// node, kept in a build with `publish-statements`; whether its Interest asks for aggregated
    /// answers and when the session's faces are asked it; the schema of its entity's encoding;
    /// and whether a write of its entity that brings nothing of its own is sent plain, which its
    /// row keeps where the entity's own declaration names its key and it is addressed to no one
    /// node.
    WriteFilter {
        plane: Plane,
        word: u32,
        timeout_ms: u32,
        node: Option<SessionZid>,
        aggregate: bool,
        asks: Asking,
        schema: Option<&'k [u8]>,
        #[cfg(feature = "alloc")]
        plain: bool,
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
    /// What the entity's retraction names beside its id by its kind, where its declaration states
    /// that it names the key: [`Unnamed::NotBuilt`] for an entity's order of a kind this build
    /// keeps no row of, which its door left out.
    pub(super) fn retract(&self) -> Result<Retraction, Unnamed> {
        match self {
            Self::Listener(place) => match place.as_ref().map(ListenerAsk::kind) {
                None => Err(Unnamed::NotBuilt),
                // zenoh-pico's token takes the session's next entity id
                // (`vendor/zenoh-pico/src/net/liveliness.c` @ `uint32_t id = _z_get_entity_id(_Z_RC_IN_VAL(zn));`).
                // A token's retraction names its key as its announcement does, and no door lends
                // its key.
                Some(ListenerKind::Token) => Ok(Retraction::AsAnnounced),
                // Its Interest names no key when it ends: its id alone does.
                Some(ListenerKind::Tokens) => Ok(Retraction::ById),
                Some(_) => Ok(Retraction::Own),
            },
            Self::WriteFilter { .. } => Ok(Retraction::ById),
        }
    }

    /// The kind the session's key gate admits the entity's key in: `None` for a liveliness
    /// subscriber, whose key is an Interest's pattern and no data key, as the gate's note says of
    /// a query's selector, and for an order of a kind this build keeps no row of.
    pub(super) fn gated_kind(&self) -> Option<EntityKind> {
        match self {
            Self::Listener(place) => match place.as_ref()?.kind() {
                ListenerKind::Samples => Some(EntityKind::Subscriber),
                ListenerKind::Queries => Some(EntityKind::Queryable),
                ListenerKind::Token => Some(EntityKind::LivelinessToken),
                _ => None,
            },
            Self::WriteFilter {
                plane: Plane::Subscribers,
                ..
            } => Some(EntityKind::Publisher),
            Self::WriteFilter { .. } => Some(EntityKind::Querier),
        }
    }
}

/// What the peers are told of a key step, in the order it is told, written where the caller keeps
/// it ([`SessionTables::declare_own`], [`SessionTables::declare`]); the default is nothing.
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
}

/// A declaration made ([`SessionTables::declare`]), answered by value: the entity's row, and what
/// its key step took that the caller reads past the take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Made {
    /// The entity's row.
    pub entity: DeclaredEntity,
    /// The entity's own declaration, `None` for a key the caller named.
    pub own: Option<KeyexprRef>,
    /// Whether the step made that declaration new.
    pub made: bool,
    /// The id a numbered entity took, `0` for none.
    pub id: EntityId,
}

impl<F: RowCallbacks, P: Storage> SessionTables<F, P> {
    /// Declare `prefix` as the session's own on `links`, or hold the declaration of it the session
    /// made already once more, under an id `usable` admits: a full table makes room of a
    /// declaration the session keeps for the peers until its close. What the peers are told of it is written to `told`, which the caller hands as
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
            Err(RegisterError::TableFull) if super::RETIRES => {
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
        told.rows[0] = (declared.new && on_wire).then_some(declared.handle);
        told.again =
            (!declared.new && on_wire && self.keyexpr_rules.again()).then_some(declared.handle);
        Ok(declared)
    }

    /// The key step of `order` in zenoh-pico's order, written to `step`, which the caller hands as
    /// a step that took nothing: a set the session honours none of refused by name, the key
    /// admitted by the closed key gate in the role `gate` names, `None` for one it does not ask,
    /// the entity's own declaration found or made
    /// ([`Self::declare_own`], which writes `told`), and the entity's id where it is `numbered`
    /// apart. Refused, what it took up to the refusal stays written to `step`, for the one
    /// declaration to give back.
    // Out of line: the one declaration's step and its row are two bodies, the step's read apart.
    #[inline(never)]
    fn name_key(
        &mut self,
        order: &DeclareOrder<'_>,
        gate: Option<EntityKind>,
        numbered: bool,
        step: &mut Step,
        usable: impl KeyIdRule,
        told: &mut KeyTold,
    ) -> Result<(), RefusedAt> {
        let cut = order
            .cut
            .map_err(|why| RefusedAt::Key(Unnamed::Table(why)))?;
        if let Some(OwnCut {
            prefix,
            named: held,
        }) = cut
        {
            if order.restricted && !self.declare_rules.honours() {
                return Err(match held {
                    None => RefusedAt::Key(Unnamed::SetNotHonoured),
                    Some(_) => RefusedAt::Entity(Unnamed::SetNotHonoured),
                });
            }
            if let Some(kind) = gate {
                self.admit_declared(order.key, kind)
                    .map_err(|why| RefusedAt::Entity(Unnamed::Gate(why)))?;
            }
            let own = match held {
                Some(held) => held,
                None => {
                    let made = self
                        .declare_own(prefix, order.links, usable, told)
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
    /// step (`Self::name_key`), then its row, its key named and owned as the step left it and
    /// retracted as its kind names. An entity's row callback is made of its order by `make` once,
    /// where the row is written ([`Self::declare_listener_on`]). Made, the declarations its key is
    /// named by are moved to the wire with it and written to `told`, which the caller hands as
    /// nothing told ([`KeyTold::rows`]), nothing of it told yet: the caller tells the step's rows,
    /// then the entity's, and takes the row back where a client's one link refuses one
    /// ([`Going::Untold`](super::Going::Untold)). Refused at either, what the step took is given
    /// back here, and nothing is left to retract but the declaration a full table evicted on the
    /// way, which `told` names then too; an entity's order stays in the caller's place as the door
    /// made it, for the caller to let go of where it holds no lock. A write filter asks the faces
    /// its Interest as its rule says ([`Asking`]), whether a router is a peer read of `side` only
    /// where the rule asks it; its row keeps the id each group is asked by, asked or not. `side`
    /// says which entity an aggregate of its own stands for ([`DeclareSide::stands_on`]).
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
        told: &mut KeyTold,
    ) -> Result<Made, RefusedAt> {
        let retract = entity.retract().map_err(|why| order.refused(why))?;
        let mut step = Step::default();
        let numbered = matches!(entity, RowAsk::WriteFilter { .. });
        // An open gate admits every key, and the kind is read for a closed one alone.
        let gate = if CLOSED_BUILT {
            entity.gated_kind()
        } else {
            None
        };
        if let Err(at) = self.name_key(order, gate, numbered, &mut step, usable, told) {
            self.give_back(&step);
            return Err(at);
        }
        // The caller's declaration and the entity's own, each found once and named by its row from
        // here on: the own one at the row the step took its hold at, or with the caller's where
        // the caller's key names both by one.
        let named = order.stated.named(order.key);
        let given = self.keyexpr_at(named);
        let (own, handed) = match (step.own, order.stated) {
            (Some(own), _) => (own, step.handed),
            (None, KeyStated::Given { own, hands, .. }) => (own, hands),
            (None, KeyStated::Own { .. }) => (KeyexprRef::default(), false),
        };
        let own = match own.row {
            _ if own == named => given,
            Some(row) if step.handed => Some(row),
            _ => self.keyexpr_at(own),
        };
        let form = KeyForm {
            prefix: match order.stated {
                KeyStated::Own {
                    announced: false, ..
                } => own,
                _ => given,
            },
            own: own.map(|handle| OwnDeclaration { handle, handed }),
            retraction: order.retraction(retract),
        };
        let written = match entity {
            // Taken out of the caller's place once the table admits the row, and left there when
            // the table refuses it. A subscriber an aggregate includes is told to no peer.
            RowAsk::Listener(place) => {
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
                word,
                timeout_ms,
                node,
                aggregate,
                asks,
                schema,
                #[cfg(feature = "alloc")]
                plain,
            } => {
                let rules = self.declare_rules;
                let destination = QosLevels::of_bits(word).destination;
                #[cfg(not(feature = "publish-statements"))]
                let _ = node;
                // The row keeps the entity's facts and its plain way as it is put, under this
                // take: the way only where the entity's own declaration names its key, whose head
                // a plain Put writes, and to no one node, as the plain way writes to every face.
                let filter = FilterAsk {
                    plane,
                    key: order.key,
                    count_local: destination.allows_local() && rules.counts_own(plane),
                    count_peers: destination.allows_remote(),
                    schema,
                    entity: step.entity,
                    word,
                    timeout_ms,
                    #[cfg(feature = "publish-statements")]
                    node,
                    #[cfg(feature = "alloc")]
                    plain: step
                        .own
                        .filter(|own| plain && node.is_none() && own.id != 0),
                };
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
                // The groups are asked by the id whether the faces are asked by it or not.
                let number = if rules.filters_ask_none() {
                    super::FilterNumber::Spends
                } else if asks.asks(|| side.router_peer()) {
                    super::FilterNumber::Asks { aggregate }
                } else {
                    super::FilterNumber::Names
                };
                self.put_entity_filter(filter, number, form, order.links)
            }
        };
        match written {
            Ok(entity) => {
                told.rows[1] = given.and_then(|given| self.tell_keyexpr(given));
                // One told as the step made it is on the wire already.
                told.rows[2] = step
                    .own
                    .and(own)
                    .filter(|_| told.rows[0].is_none())
                    .and_then(|own| self.tell_keyexpr(own));
                Ok(Made {
                    entity,
                    own: step.own,
                    made: step.made,
                    id: step.entity,
                })
            }
            Err(why) => {
                self.give_back(&step);
                Err(RefusedAt::Entity(Unnamed::Table(why)))
            }
        }
    }

    /// Give back what the key step `step` took, which no peer was told: the entity's id, and its
    /// hold of the own declaration let go of, with its row where the step made it
    /// ([`KeyGoes::WithRow`]) and as its holder's going does where it stood. Nothing is left to
    /// retract: a declaration made now was told to no one, and one held again has another holder
    /// or is retired once more.
    // Out of line: a refused row and a refused step give back by this one body.
    #[inline(never)]
    fn give_back(&mut self, step: &Step) {
        if step.entity != 0 {
            self.next_entity.give_back(step.entity);
        }
        if let Some(own) = step.own.and_then(|own| own.row).filter(|_| step.handed) {
            let goes = match step.made {
                true => KeyGoes::WithRow,
                false => KeyGoes::AsRuled,
            };
            self.let_go_of_keyexpr(own, goes);
        }
    }
}
