// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The key step of a declaration of the session's own, in one body of the tables: the declaration
//! that names the entity's key found or made, judged, numbered and moved to the wire, then the
//! entity's row, as zenoh-pico's `_z_register_subscriber` declares its key before its row
//! (`vendor/zenoh-pico/src/net/primitives.c` @
//! `_z_declared_keyexpr_declare_non_wild_prefix(zn, &s._key, keyexpr)`). What the step answers
//! is the rows the caller tells the peers, in the order they are told; what it refuses, and what
//! the telling refuses after it, is given back here ([`SessionTables::declare`]), so no
//! caller keeps a value of its own of what the step took. [`SessionTables::declare`] is the step
//! and the entity's row in one take and one body of every kind, as zenoh-pico's one call
//! registers the key and the row: the caller hands the row's callback made, and tells the peers
//! what the take made afterwards, in the order it was made.

use core::hint::cold_path;

use crate::declare_refusal::{DeclareRefusal, Refusal, StatementNotHonoured};
use crate::key_gate::{EntityKind, CLOSED_BUILT};
use crate::limit_binding::Quota;
use crate::link_restriction::RowLinks;
use crate::locality::Locality;
use crate::named_key::KeyShape;
use crate::policy::EntityKeyDeclaration;
use crate::qos::QosLevels;
use crate::registry_error::RegisterError;
use crate::row_callback::ListenerKind;
use crate::session_zid::SessionZid;
use crate::wire_id::EntityId;

use super::told::{told_entity, EntitySays, MadeSays, ToldFacts};
#[cfg(doc)]
use super::FilterFacts;
use super::{
    DeclaredEntity, DeclaredTable, FilterNumber, FilterOwner, KeyForm, KeyGoes, KeyexprGone,
    KeyexprHandle, KeyexprRef, ListenerAsk, ListenerCallback, OfMatch, OwnDeclaration, Plane,
    Retraction, RowCallbacks, RowWrite, SessionTables, TakenRow, HOLDS_FOR_MATCH,
};
use crate::bounded::Storage;
use crate::policy::{
    EntityLinkRestriction, LocalQueryable, LocalSubscriber, SessionPolicy, WriteFilterScope,
};
use crate::policy_binding::{in_build, Bound, PolicyValue};

/// A declaration found by its name for an entity's key: its row, where the row lies, whether the
/// peers hold it, and how many bytes of the key it covers ([`SessionTables::named_row`]).
type NamedRow = (
    KeyexprHandle,
    core::ptr::NonNull<super::KeyexprFacts>,
    bool,
    Option<usize>,
);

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
    /// What the session's links state of the write filters apart from its `write-filter-scope`.
    #[cfg(feature = "link-write-filter")]
    link_filters: LinkFilters,
}

/// What the links of a session state of its write filters
/// (`crate::link_settings::RowStatements::write_filters`), read once at its open.
#[cfg(feature = "link-write-filter")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LinkFilters {
    /// Whether any link or node states a rule of its own, so a write asks each face for its own.
    stated: bool,
    /// Whether any states `On`, whose peer is asked what it holds whatever the session's scope.
    ask: bool,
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
        #[cfg(feature = "link-write-filter")]
        link_filters: LinkFilters {
            stated: false,
            ask: false,
        },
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
            #[cfg(feature = "link-write-filter")]
            link_filters: LinkFilters::default(),
        }
    }

    /// Read the rules the session's links state of its write filters.
    #[cfg(feature = "link-write-filter")]
    pub(super) fn read_link_filters(
        &mut self,
        stated: impl Iterator<Item = crate::link_settings::LinkWriteFilter>,
    ) {
        for filter in stated {
            self.link_filters.stated = true;
            self.link_filters.ask |= filter == crate::link_settings::LinkWriteFilter::On;
        }
    }

    /// Whether a link of the session states a rule of its own for the write filters.
    #[cfg(feature = "link-write-filter")]
    #[inline(always)]
    pub(super) fn links_state_filters(self) -> bool {
        self.link_filters.stated
    }

    /// Whether a write filter asks no Interest of the peers: under `write-filter-scope = off`, where
    /// no link states that its own peer's declarations hold writes back from it.
    fn filters_ask_none(self) -> bool {
        #[cfg(feature = "link-write-filter")]
        if self.link_filters.ask {
            return false;
        }
        self.filter_scope.get() == WriteFilterScope::Off
    }

    /// Whether a write filter sends its entity's writes to the links whose peer declared what it
    /// counts alone.
    pub(super) fn filters_by_link(self) -> bool {
        self.filter_scope.get() == WriteFilterScope::Link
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

/// How a declaration's key is named, as its caller states it: by the entity's own declaration of
/// the key up to `cut`, as zenoh-pico's declaration of an entity declares its key first
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `_z_declared_keyexpr_declare_non_wild_prefix(zn, &s._key, keyexpr)`), or by the declaration the
/// caller holds alone, where `cut` covers nothing. The key is cut by [`KeyStated::cut`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyStated {
    /// How much of the key the entity's own declaration covers.
    pub cut: OwnPrefix,
    /// The declaration the caller holds through the call.
    pub held: Option<HeldDeclaration>,
    /// Whether the entity's retraction names its own key.
    pub retracts: bool,
    /// Whether the entity is announced on the key the caller handed, or on its own declaration.
    pub announced: bool,
    /// Whether the session's closed key gate admits the key in the entity's role first
    /// (`RowAsk::gated_kind`).
    pub gated: bool,
    /// Whether the declaration is refused while the session's links are lost and it refuses a
    /// write to them, which the caller of [`SessionTables::declare`] judges under its take: for an
    /// ABI whose declaration fails with its first send.
    pub needs_link: bool,
    /// What the loan of the entity's key names as its owner
    /// ([`KeyLoan::own`](super::KeyLoan::own)), null for an ABI that writes the loan's words
    /// itself or lends no key.
    pub owner: *const (),
}

impl KeyStated {
    /// A key its caller names by the declaration `named` alone, the id `0` for a key that goes on
    /// the wire by its text: the entity declares none of its own and is announced on it. Its
    /// caller judged the key, and numbered the entity of a write filter.
    pub const fn on_callers(named: KeyexprRef, retracts: bool) -> Self {
        Self {
            cut: OwnPrefix::Nothing,
            held: Some(HeldDeclaration {
                declaration: named,
                prefix_len: 0,
            }),
            retracts,
            announced: true,
            gated: false,
            needs_link: false,
            owner: core::ptr::null(),
        }
    }

    /// The key of an entity of `kind` on a session whose `entity-key-declaration` is `keys`, which
    /// its caller names by the declaration `named`, or by its text for the id `0`: under `zenoh` a
    /// key named by its text is declared and announced as that library declares one of the kind
    /// ([`EntityKeyDeclaration::rule`]). Any other key goes as its caller named it
    /// ([`Self::on_callers`]): the declaration it names was made for it already, and the door of an
    /// entity declared as zenoh-pico does states its own rule.
    pub const fn ruled(
        keys: EntityKeyDeclaration,
        kind: ListenerKind,
        named: KeyexprRef,
        retracts: bool,
    ) -> Self {
        let stated = Self::on_callers(named, retracts);
        let keyed = match kind {
            ListenerKind::Samples => KeyedKind::Subscriber,
            ListenerKind::Queries => KeyedKind::Queryable,
            // A token and a liveliness subscriber declare no key of their own under `zenoh`, and
            // the other kinds are told to no peer.
            _ => return stated,
        };
        if named.id != 0 || !matches!(in_build(keys), EntityKeyDeclaration::Zenoh) {
            return stated;
        }
        let rule = keys.rule(keyed);
        Self {
            cut: rule.own,
            announced: rule.on_callers_key,
            ..stated
        }
    }

    /// The declaration `key`, the entity's, goes on the wire by as the caller named it, the id
    /// `0` for none: the one it states, or the one the caller holds where the entity is announced
    /// on the caller's key (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_declare_subscriber`);
    /// none for one longer than the key.
    pub(super) fn named(&self, key: &str) -> KeyexprRef {
        match *self {
            Self {
                announced: true,
                held: Some(held),
                ..
            } if held.prefix_len <= key.len() => held.declaration,
            _ => KeyexprRef::default(),
        }
    }

    /// The part of `key` the entity's own declaration covers. Refused with [`RegisterError::KeyexprTooLong`] for a key
    /// longer than `longest`, the session's bound, before anything is declared, so that no
    /// declaration is sent for an entity the session cannot keep.
    pub fn cut<'k>(&self, key: &'k str, longest: Quota) -> Result<OwnCut<'k>, RegisterError> {
        if !longest.admits(key.len()) {
            return Err(RegisterError::KeyexprTooLong);
        }
        let (prefix, _) = self.cut.split(key);
        // zenoh-pico's `_z_keyexpr_declare_prefix`: an empty prefix declares nothing. Its
        // `_z_declared_keyexpr_is_fully_optimized` and `_is_non_wild_prefix_optimized` arms: the
        // caller's key is the declaration already.
        let named = if prefix.is_empty() {
            Some(KeyexprRef::by_id(0))
        } else {
            self.held
                .filter(|held| held.prefix_len == prefix.len())
                .map(|held| held.declaration)
        };
        Ok(OwnCut { prefix, named })
    }

    /// `why`, a refusal of an entity on `key` before its key is declared, at the step the one
    /// declaration answers it at: a key the entity's own declaration names past `longest`, the
    /// session's bound, first, at the key; a kind this build keeps no row of at the entity; any
    /// other at the key where the declaration would declare one, and at the entity where the key
    /// is the caller's or named already.
    // Out of line: a refusal alone reads it.
    #[inline(never)]
    pub fn refused(&self, key: &str, longest: Quota, why: Refusal) -> DeclareRefusal {
        match self.cut(key, longest) {
            Err(long) => DeclareRefusal::at_key(long),
            Ok(OwnCut { named: None, .. }) if !matches!(why, Refusal::NotBuilt) => {
                DeclareRefusal::Key(why)
            }
            Ok(_) => DeclareRefusal::Entity(why),
        }
    }
}

/// What a declaration's row keeps beside its key ([`SessionTables::declare`]).
pub enum RowAsk<'k, 's, C> {
    /// An entity whose row keeps a callback, or the session's own token: its facts and the order
    /// its door made, in the caller's place, which the row's callback is made of once, at the
    /// row's write. The order leaves the place only for the write; a refusal leaves it there.
    Listener(&'s mut Option<ListenerAsk<C>>),
    /// A write filter: what its door states of it, in the caller's place, where the tables write
    /// what they find of it beside ([`FilterAsk`]).
    WriteFilter(&'s mut FilterAsk<'k>),
}

/// What a write filter is put as: what its door states, written once, and what the tables find of
/// it as they declare it, which the row is written from as it lies.
#[derive(Clone, Copy)]
pub struct FilterAsk<'k> {
    /// What it counts.
    pub plane: Plane,
    /// The word of what every write of its entity is sent with ([`FilterFacts::word`]), whose
    /// destination says whether the session's own entities and the peers' declarations count.
    pub word: u32,
    /// The timeout every get of a querier is asked with, zero for a publisher.
    pub timeout_ms: u32,
    /// The one node its writes are addressed to, `None` for every node, kept in a build with
    /// `publish-statements`.
    pub node: Option<SessionZid>,
    /// Whether its Interest asks for aggregated answers.
    pub aggregate: bool,
    /// When the session's faces are asked its Interest.
    pub asks: Asking,
    /// The schema of its entity's encoding.
    pub schema: Option<&'k [u8]>,
    /// Whether a write of its entity that brings nothing of its own is sent plain, the way made as
    /// the row is written (`PlainWay::of`): kept where the entity's own
    /// declaration names its key and it is addressed to no one node.
    #[cfg(feature = "alloc")]
    pub plain: bool,
    /// Whether the session's own entities count, and whether the peers' declarations do.
    pub(super) count_local: bool,
    pub(super) count_peers: bool,
    /// The id of its entity, `0` for none.
    pub(super) entity: EntityId,
    /// What numbers it on the wire.
    pub(super) number: FilterNumber,
    /// Whose bound it is counted under.
    pub(super) owner: FilterOwner,
}

impl<'k> FilterAsk<'k> {
    /// The filter of an entity whose writes are sent with `word`, counting `plane`, its Interest
    /// asked as `asks` says and its answers not aggregated: with no timeout, node or schema, and no
    /// write sent plain.
    pub const fn new(plane: Plane, word: u32, asks: Asking) -> Self {
        Self {
            word,
            asks,
            ..Self::counting(plane, false, FilterNumber::Names, FilterOwner::Entity)
        }
    }

    /// The filter `owner` holds with no entity's word behind it, numbered as `number` says:
    /// counting the peers' declarations of `plane`, and the session's own entities where
    /// `count_local`.
    pub(super) const fn counting(
        plane: Plane,
        count_local: bool,
        number: FilterNumber,
        owner: FilterOwner,
    ) -> Self {
        Self {
            plane,
            word: 0,
            timeout_ms: 0,
            node: None,
            aggregate: false,
            asks: Asking::Never,
            schema: None,
            #[cfg(feature = "alloc")]
            plain: false,
            count_local,
            count_peers: true,
            entity: 0,
            number,
            owner,
        }
    }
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
    /// that it names the key: [`Refusal::NotBuilt`] for an entity's order of a kind this build
    /// keeps no row of, which its door left out.
    pub(super) fn retract(&self) -> Result<Retraction, Refusal> {
        match self {
            Self::Listener(place) => match place.as_ref().map(ListenerAsk::kind) {
                None => Err(Refusal::NotBuilt),
                // zenoh-pico's token takes the session's next entity id
                // (`vendor/zenoh-pico/src/net/liveliness.c` @ `uint32_t id = _z_get_entity_id(_Z_RC_IN_VAL(zn));`).
                // A token's retraction names its key as its announcement does, and no door lends
                // its key.
                Some(ListenerKind::Token) => Ok(Retraction::AsAnnounced),
                // Its Interest names no key when it ends: its id alone does.
                Some(ListenerKind::Tokens) => Ok(Retraction::ById),
                Some(_) => Ok(Retraction::Own),
            },
            Self::WriteFilter(_) => Ok(Retraction::ById),
        }
    }

    /// Whether the entity's row could not answer by the rule `links` is read by: a liveliness
    /// subscriber's, whichever rule it is. What the other holders of a token's key are to its row is
    /// kept as one set of slots (`KeyHolders`), which tells no two conditions of a link apart.
    fn refuses_rule_of(&self, links: RowLinks) -> bool {
        #[cfg(feature = "entity-link-rules")]
        {
            links.rule() != crate::link_restriction::LinkRule::EITHER
                && matches!(self, Self::Listener(place)
                    if place.as_ref().map(ListenerAsk::kind) == Some(ListenerKind::Tokens))
        }
        #[cfg(not(feature = "entity-link-rules"))]
        {
            let _ = links;
            false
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
            Self::WriteFilter(ask) => Some(match ask.plane {
                Plane::Subscribers => EntityKind::Publisher,
                Plane::Queryables { .. } => EntityKind::Querier,
            }),
        }
    }
}

/// A declaration made ([`SessionTables::declare`]), answered by value: the entity's row, and what
/// its caller tells of its key before it tells the entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Made {
    /// The entity's row.
    pub entity: DeclaredEntity,
    /// Whether the entity's own declaration was made now.
    pub made: bool,
    /// The own declaration held once more that the peers are told again, where the session's
    /// `redeclared-key-announce` says `again`.
    pub again: Option<KeyexprHandle>,
    /// The declarations of the key that go to the wire with the entity, in the order they are
    /// told: the entity's own, then the one the caller named it by.
    pub told: [Option<KeyexprHandle>; 2],
    /// Whether those of `told` were not moved, as a write filter's key waits for a peer to declare
    /// what meets it: the caller asks the peers for the filter and its key alike
    /// ([`SessionTables::peers_meet`]) and moves them ([`SessionTables::tell_waiting`]). Read where
    /// the session holds a key for that alone ([`SessionTables::holds_for_match`]), so a build that
    /// holds none compiles the asking out.
    pub waits: OfMatch,
    /// Whether a link that stands may lack a declaration the entity's key is named by, its own or
    /// the one the caller named it by, once those of `told` are told: where one was told before, to
    /// the links that matched it alone. Read as `waits` is.
    pub in_part: OfMatch,
}

impl<F: RowCallbacks, P: Storage> SessionTables<F, P> {
    /// Whether the entity declared finds the declaration `handle`, of which `told` says whether the
    /// peers were told it, told as it needs it: a write filter (`filters`) on whichever links, any
    /// other entity, whose own declaration names it, on every one
    /// ([`Self::told_by_match`]).
    fn told_for(&self, handle: KeyexprHandle, told: bool, filters: bool) -> bool {
        told && (!HOLDS_FOR_MATCH || filters || !self.told_by_match(handle))
    }

    /// Declare the entity on `key`, its key named as `stated` says, whose row keeps what `entity`
    /// asks, in one take, in zenoh-pico's order: a set the session honours none of, and one a
    /// liveliness subscriber reads by a rule, refused by name (`links`, `None` for every link),
    /// the key admitted by the closed key gate in the
    /// entity's role, the entity's own declaration found or made
    /// ([`Self::declare_keyexpr_on`], which writes `evicted`), a write filter's entity numbered, and the
    /// row, its key named and owned as the declaration left it and retracted as its kind names.
    ///
    /// A listener's ask leaves the caller's place, and its row's callback is made of it by `make`
    /// once; a refused row leaves it in `left`, for the caller to let go of where it holds no lock.
    /// Made, the declarations its key is named by are moved to the wire with it and named in the
    /// order they are told ([`Made::told`]), nothing of it told yet: the caller tells them, then
    /// the entity, and takes the row back where a client's one link refuses one
    /// ([`Going::Untold`](super::Going::Untold)). Refused, what it took is given back here: the
    /// entity's id, and its hold of the own declaration, with its row where it was made now
    /// ([`KeyGoes::WithRow`]); no peer was told any of it, so nothing is left to retract but
    /// `evicted`.
    ///
    /// A write filter asks the faces its Interest as its rule says ([`Asking`]), whether a router
    /// is a peer read of `side` only where the rule asks it; its row keeps the id each group is
    /// asked by, asked or not. `side` says which entity an aggregate of its own stands for
    /// ([`DeclareSide::stands_on`]), and whether a peer's declaration already names a write filter's
    /// key, which is held back until one does where the session holds it for that
    /// ([`Self::holds_for_match`]).
    ///
    /// `says` is where a caller that tells the peers has what the entity and its own declaration are
    /// told as written, to tell them by with no look at their rows: nothing of a row told to no peer,
    /// of a write filter, nor of the declaration the caller named the key by, which are read off
    /// their rows. A caller that tells no one hands none, and none of it is worked out.
    // Out of line, every kind's declaration this one body.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    pub fn declare<'k, C>(
        &mut self,
        key: &'k str,
        stated: &KeyStated,
        links: Option<RowLinks>,
        longest: Quota,
        entity: &mut RowAsk<'k, '_, C>,
        make: impl FnOnce(C) -> ListenerCallback<F>,
        side: &mut impl DeclareSide,
        evicted: &mut Option<KeyexprGone>,
        left: &mut Option<TakenRow<F>>,
        says: Option<&mut Option<MadeSays>>,
    ) -> Result<Made, DeclareRefusal> {
        let refused = |why| stated.refused(key, longest, why);
        let retract = or_refuse!(entity.retract(), why => refused(why));
        let filters = matches!(entity, RowAsk::WriteFilter(_));
        let cut = or_refuse!(stated.cut(key, longest), why => DeclareRefusal::at_key(why));
        if links.is_some_and(|links| !self.declare_rules.honours() || entity.refuses_rule_of(links))
        {
            cold_path();
            return Err(refused(Refusal::NotHonoured(StatementNotHonoured::Links)));
        }
        // An open gate admits every key, and the kind is read for a closed one alone.
        if CLOSED_BUILT && stated.gated && self.key_gate.is_closed() {
            or_refuse!(
                self.admit_closed(key, entity),
                why => DeclareRefusal::Entity(Refusal::from(why))
            );
        }
        let links = links.unwrap_or(RowLinks::ANY);
        // The entity's own declaration, with where its row lies where the hold is taken of it here,
        // whether its row is handed that hold, and whether it was made now. The bytes of the key a
        // declaration covers are read of its row only where it was not taken of the key here
        // ([`Self::named_row`]).
        let (mut made, mut taken) = (false, None);
        let own = match cut.named {
            None => {
                let declared = or_refuse!(
                    self.declare_keyexpr_on(cut.prefix, links, false, Some(evicted)),
                    why => DeclareRefusal::at_key(why)
                );
                made = declared.new;
                taken = Some(declared);
                KeyexprRef {
                    id: declared.id,
                    row: Some(declared.handle),
                }
            }
            Some(named) => named,
        };
        let mut own_row = match taken {
            Some(own) => Some((own.handle, own.at, own.told, Some(cut.prefix.len()))),
            // The id `0` names no declaration, so none is looked for.
            None if own.id == 0 => None,
            None => self.named_row(own, key),
        };
        // The declaration the caller named the key by, where it is a row beside the entity's own:
        // one that covers as much of the key as the entity's own is that one, so this covers
        // another part and is another row.
        let named = stated.named(key);
        let by_own = named == own;
        let mut beside = if by_own || named.id == 0 {
            None
        } else {
            self.named_row(named, key)
        };
        // The entity is announced on the caller's, or on its own.
        let on_own = by_own || !stated.announced;
        let form = KeyForm {
            prefix: if on_own { own_row } else { beside }.map(|(handle, ..)| handle),
            own: own_row.map(|(handle, at, ..)| OwnDeclaration {
                handle,
                handed: taken.is_some().then_some(at),
            }),
            // Its id alone where the declaration states no key for it.
            retraction: if stated.retracts {
                retract
            } else {
                Retraction::ById
            },
        };
        let mut id = 0;
        // What the entity is told with, where it is told to the peers.
        let mut told_with = None;
        let written = match *entity {
            RowAsk::Listener(ref mut place) => match place.take() {
                None => {
                    cold_path();
                    Err(DeclareRefusal::Entity(Refusal::NotBuilt))
                }
                #[cfg_attr(not(feature = "declaration-aggregation"), allow(unused_mut))]
                Some(mut ask) => {
                    // A subscriber an aggregate includes is told to no peer.
                    #[cfg(feature = "declaration-aggregation")]
                    if !ask.facts.untold.get()
                        && ask.kind == ListenerKind::Samples
                        && side.stands_on(key, Some(ask.origin()))
                    {
                        ask.make_untold();
                    }
                    let origin = ask.origin();
                    if told_entity(ask.kind, origin, ask.facts.is_untold()) {
                        told_with = Some(ToldFacts {
                            origin,
                            complete: ask.complete(),
                            history: ask.history(),
                        });
                    }
                    let into = DeclaredTable::of_listener(ask.kind);
                    let callback = make(ask.callback);
                    let row = RowWrite::Listener(ask.kind, ask.facts, links, callback, left);
                    self.write_row(key, form, row)
                        .map(|declared| declared.entity_in(into))
                        .map_err(DeclareRefusal::at_entity)
                }
            },
            // A write filter counts the session's own entities only where the session delivers
            // to them, and asks nothing of the peers under `write-filter-scope = off`.
            RowAsk::WriteFilter(ref mut ask) => 'filter: {
                // zenoh-pico takes a writer's id once its key is declared and before its filter is
                // made, whose Interest takes the next (`vendor/zenoh-pico/src/net/primitives.c` @
                // `publisher->_id = _z_get_entity_id(_Z_RC_IN_VAL(zn));`).
                // An entity whose declaration covers none of its key is numbered by its caller.
                if !cut.prefix.is_empty() {
                    match self.take_entity_id() {
                        Some(taken) => id = taken,
                        None => {
                            cold_path();
                            break 'filter Err(DeclareRefusal::Id);
                        }
                    }
                }
                let rules = self.declare_rules;
                let destination = QosLevels::of_bits(ask.word).destination;
                ask.count_local = destination.allows_local() && rules.counts_own(ask.plane);
                ask.count_peers = destination.allows_remote();
                ask.entity = id;
                // The plain way only where the entity's own declaration names its key, whose head a
                // plain Put writes.
                #[cfg(feature = "alloc")]
                {
                    ask.plain &= own.id != 0;
                }
                let asks = ask.asks;
                // A publisher's filter an aggregate includes asks nothing of its own where it would
                // ask: the aggregate's filter asks for it, once for every publisher under it.
                #[cfg(feature = "declaration-aggregation")]
                let asks = match asks.asks(|| side.router_peer()) {
                    true if matches!(ask.plane, Plane::Subscribers)
                        && side.stands_on(key, None) =>
                    {
                        Asking::Never
                    }
                    true => Asking::Always,
                    false => Asking::Never,
                };
                // The groups are asked by the id whether the faces are asked by it or not.
                ask.number = if rules.filters_ask_none() {
                    FilterNumber::Spends
                } else if asks.asks(|| side.router_peer()) {
                    FilterNumber::Asks {
                        aggregate: ask.aggregate,
                    }
                } else {
                    FilterNumber::Names
                };
                let row = RowWrite::Filter(ask, links);
                self.write_row(key, form, row)
                    .map(|declared| declared.entity_in(DeclaredTable::Interests))
                    .map_err(DeclareRefusal::at_entity)
            }
        };
        let entity = match written {
            Ok(entity) => entity,
            Err(at) => {
                cold_path();
                if id != 0 {
                    self.next_entity.give_back(id);
                }
                if let Some(own) = taken {
                    let goes = if made {
                        KeyGoes::WithRow
                    } else {
                        KeyGoes::AsRuled
                    };
                    self.let_go_of_keyexpr(own.handle, goes);
                }
                return Err(at);
            }
        };
        entity.owned_by(stated.owner);
        // The caller's declaration and the entity's own, each moved to the wire with this first
        // entity; one made now goes whatever the session rules of a key declared alone. Where each
        // stood was read as it was found, so no row is looked for again but to move it. A write
        // filter's Interest names its key whole as well, so its key waits where the session holds
        // one for a peer's match, which the caller asks for as it judges the filter.
        let (mut waits, mut in_part) = (false, false);
        // All a peer's match is asked for is asked here, and only of a session that holds keys back
        // for one.
        if HOLDS_FOR_MATCH && self.holds_for_match() {
            cold_path();
            for (handle, _, told, _) in [&mut own_row, &mut beside].into_iter().flatten() {
                *told = self.told_for(*handle, *told, filters);
                waits |= filters && !*told;
                in_part |= self.tells_by_match()
                    && self
                        .keyexpr(*handle)
                        .is_some_and(|row| row.told_in_part(self.held_by_peers()));
            }
        }
        let own_told = own_row.and_then(|(own, _, told, _)| match told {
            true => made.then_some(own),
            false if waits => None,
            false => self.tell_keyexpr(own),
        });
        let own_stands = own_told.is_some() || own_row.is_some_and(|(_, _, told, _)| told);
        let own_covers = own_row.and_then(|(.., covers)| covers);
        let own_row = own_row.map(|(handle, ..)| handle);
        let again = match own_row {
            Some(own) if own_told.is_none() && taken.is_some() => {
                cold_path();
                (!waits && self.tells_again()).then_some(own)
            }
            _ => None,
        };
        let beside_told = beside
            .filter(|&(_, _, told, _)| !told && !waits)
            .and_then(|(beside, ..)| self.tell_keyexpr(beside));
        // What the telling says of the two rows, worked out of what the steps above found.
        if let Some(place) = says {
            let says = place.insert(MadeSays::on(links));
            if let Some(own) = taken.as_ref().filter(|_| own_stands) {
                says.tells_key(own, cut.prefix.len());
            }
            // The entity's own that waits is told, once it is, as it was found here.
            if HOLDS_FOR_MATCH && waits {
                if let Some(own) = &taken {
                    says.tells_key(own, cut.prefix.len());
                }
            }
            if let Some(facts) = told_with {
                // The declaration the entity is announced on, whether the peers hold it, the bytes of
                // the key it covers, and whether the entity's row holds it, so it stands as long.
                let (id, stands, covers, held) = match beside {
                    _ if on_own => (own.id, own_stands, own_covers, true),
                    Some((_, _, told, covers)) => (
                        named.id,
                        told || beside_told.is_some(),
                        covers,
                        own_row.is_none(),
                    ),
                    None => (0, false, None, true),
                };
                let named = match covers.filter(|_| stands) {
                    Some(covers) => KeyShape::under(id, key.len().saturating_sub(covers)),
                    None => KeyShape::WHOLE,
                };
                // A liveliness subscriber may be told in a later take, so it is spoken of only where
                // its own row keeps the declaration it is named by.
                if held || entity.row.table != DeclaredTable::LivelinessSubscribers {
                    says.tells_entity(EntitySays {
                        row: entity.row,
                        id: entity.id,
                        named,
                        facts,
                    });
                }
            }
        }
        Ok(Made {
            entity,
            made,
            again,
            told: if HOLDS_FOR_MATCH && waits {
                // Those that wait are named with none moved.
                [
                    own_told.or(own_row.filter(|_| !own_stands)),
                    beside
                        .filter(|&(_, _, told, _)| !told)
                        .map(|(beside, ..)| beside),
                ]
            } else {
                [own_told, beside_told]
            },
            waits: OfMatch::new(waits),
            in_part: OfMatch::new(in_part),
        })
    }

    /// The declaration `named` names, found in its row for an entity on `key`: the row, where it
    /// lies, whether the peers hold it, and how many bytes of `key` it covers, `None` where it
    /// covers none.
    // Out of line: an entity whose own declaration is made of its key here reads none by its name,
    // and one named on a declaration its caller holds reads up to two.
    #[inline(never)]
    fn named_row(&self, named: KeyexprRef, key: &str) -> Option<NamedRow> {
        let (handle, row) = self.keyexpr_row_at(named)?;
        let told = !self.holds_local() || row.told();
        let declared = row.key();
        let covers = key.starts_with(declared).then_some(declared.len());
        Some((handle, row.held_at(), told, covers))
    }

    /// Admit `key` by the closed key gate as a key of `entity`'s kind
    /// ([`Self::admit_declared`]): a kind the gate does not judge is admitted.
    // Out of line: what a session with no closed set declares asks for none of it.
    #[inline(never)]
    fn admit_closed<C>(
        &mut self,
        key: &str,
        entity: &RowAsk<'_, '_, C>,
    ) -> Result<(), crate::key_gate::Refusal> {
        match entity.gated_kind() {
            Some(kind) => self.admit_declared(key, kind),
            None => Ok(()),
        }
    }
}
