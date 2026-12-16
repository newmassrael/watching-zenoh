// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The key step of a declaration of the session's own, in one body of the tables: the declaration
//! that names the entity's key found or made, judged, numbered and moved to the wire, as
//! zenoh-pico's `_z_register_subscriber` declares its key before its row
//! (`vendor/zenoh-pico/src/net/primitives.c` @
//! `_z_declared_keyexpr_declare_non_wild_prefix(zn, &s._key, keyexpr)`). What the step answers
//! is the rows the caller tells the peers, in the order they are told; what it refuses, and what
//! the telling refuses after it, is given back here ([`SessionTables::give_back_named`]), so no
//! caller keeps a value of its own of what the step took. [`SessionTables::declare`] is the step
//! and the entity's row in one take and one body of every kind, as zenoh-pico's one call
//! registers the key and the row: the caller hands the row's callback made, and tells the peers
//! what the take made afterwards, in the order it was made.

use crate::declare_form::RetractionKey;
use crate::key_gate::{EntityKind, CLOSED_BUILT};
use crate::limit_binding::Quota;
use crate::link_restriction::RowLinks;
use crate::policy::EntityKeyDeclaration;
use crate::registry_error::RegisterError;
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

/// How an order's key is named on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnKey<'k> {
    /// By the declaration the caller named it by, which goes on the wire with its first entity,
    /// its retraction naming `retraction`, `None` for none.
    Given { retraction: Option<RetractionKey> },
    /// By the entity's own declaration, of `prefix`, the part of the key it covers, `rest` the
    /// key past it: `named` when one covers it already (the id `0` for an empty prefix, which
    /// declares nothing), made or held once more here otherwise. Its retraction names its own key
    /// where `retracts`.
    Own {
        prefix: &'k str,
        rest: &'k str,
        named: Option<KeyexprRef>,
        retracts: bool,
    },
}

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
/// ([`SessionTables::rule_declarations`]); the default rules a session whose open stated none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeclareRules {
    /// `write-filter-scope = off`: a write filter asks no Interest of the peers.
    pub filters_ask_none: bool,
    /// Whether the session delivers to its own subscribers and to its own queryables, which a
    /// write filter counts only where its entity sends to its own session too.
    pub own_subscribers: bool,
    pub own_queryables: bool,
    /// `entity-link-restriction`: whether a set of links an entity is limited to is honoured.
    pub honours: bool,
    /// The gate each new key of the session's own is judged by before any link is told it.
    pub outbound: OutboundKeyGate,
}

impl Default for DeclareRules {
    fn default() -> Self {
        Self {
            filters_ask_none: false,
            own_subscribers: false,
            own_queryables: false,
            honours: false,
            outbound: OutboundKeyGate::AsHeld,
        }
    }
}

/// How a declaration's key goes on the wire and in its retraction: as its key step names it
/// (`own`), by the caller's declaration or by the entity's own, as zenoh-pico's declaration of an
/// entity declares its key first (`vendor/zenoh-pico/src/net/primitives.c` @
/// `_z_declared_keyexpr_declare_non_wild_prefix(zn, &s._key, keyexpr)`); announced on the key the
/// caller handed where `announced`, or on the entity's own declaration. The session's key gate
/// admits the key in the role `gate` names first, `None` for one it does not ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyNaming<'k> {
    pub own: OwnKey<'k>,
    pub announced: bool,
    pub gate: Option<EntityKind>,
}

impl KeyNaming<'_> {
    /// Whether the key step declares the entity's own key: a refusal before the entity's row is
    /// the key's then, and the entity's where the key is the caller's or named already.
    pub fn declares_key(&self) -> bool {
        matches!(self.own, OwnKey::Own { named: None, .. })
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
        let (own, on_callers_key) = match (self, kind) {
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

/// How a declaration's key is named, as its caller states it before the key is read
/// ([`StatedNaming::name`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyStated {
    /// By the declaration the caller named it by, its retraction naming `retraction`.
    Given { retraction: Option<RetractionKey> },
    /// By the entity's own declaration of the key up to `cut`, the caller holding `held`, its
    /// retraction naming its own key where `retracts`.
    Own {
        cut: OwnPrefix,
        held: Option<HeldDeclaration>,
        retracts: bool,
    },
}

/// A declaration's [`KeyNaming`] as its caller states it: what the key step reads of the key is
/// read once, by [`Self::name`], where the declaration's one body begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatedNaming {
    pub key: KeyStated,
    pub announced: bool,
    pub gate: Option<EntityKind>,
}

impl StatedNaming {
    /// On a key the caller declared itself, its retraction naming `retraction`, `None` for none:
    /// announced on that key, and asked of no key gate.
    pub fn given(retraction: Option<RetractionKey>) -> Self {
        Self {
            key: KeyStated::Given { retraction },
            announced: true,
            gate: None,
        }
    }

    /// The refusal [`Self::name`] answers at the key, read alone: a key the entity's own
    /// declaration names, longer than `longest`. A door that refuses the entity before its
    /// naming is read asks this first, so that the key's refusal comes first whatever refuses.
    pub fn measure(&self, key: &str, longest: Quota) -> Result<(), RegisterError> {
        match self.key {
            KeyStated::Own { .. } => measured(longest, key),
            KeyStated::Given { .. } => Ok(()),
        }
    }

    /// The naming of `key`: the caller's declaration as stated, or the entity's own cut of it
    /// ([`OwnCut::of`]), refused for a key longer than `longest`. A key the caller declared is
    /// not measured here: its declaration measured it.
    #[inline]
    pub fn name(self, key: &str, longest: Quota) -> Result<KeyNaming<'_>, RegisterError> {
        let own = match self.key {
            KeyStated::Given { retraction } => OwnKey::Given { retraction },
            KeyStated::Own {
                cut,
                held,
                retracts,
            } => {
                let OwnCut {
                    prefix,
                    rest,
                    named,
                } = OwnCut::of(longest, key, cut, held)?;
                OwnKey::Own {
                    prefix,
                    rest,
                    named,
                    retracts,
                }
            }
        };
        Ok(KeyNaming {
            own,
            announced: self.announced,
            gate: self.gate,
        })
    }
}

/// What a declaration asks of its key step ([`SessionTables::name_key`]).
#[derive(Clone, Copy, Debug)]
pub struct NameAsk<'k> {
    /// The entity's key.
    pub key: &'k str,
    /// How the key is named.
    pub naming: KeyNaming<'k>,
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
    /// Whether the entity takes an id of its own between its key and its row (a write filter's).
    pub numbered: bool,
    /// What its retraction names beside its id.
    pub retract: RetractAs,
}

impl<'k> NameAsk<'k> {
    /// The retraction of the entity whose own declaration the key step left as `own`.
    fn retraction(&self, own: Option<KeyexprRef>) -> Retraction {
        let named = match self.naming.own {
            OwnKey::Given { retraction } => retraction,
            OwnKey::Own { rest, retracts, .. } => retracts.then(|| match own {
                Some(own) if own.id != 0 => RetractionKey::declared(own.id, rest),
                _ => RetractionKey::literal(),
            }),
        };
        match (self.retract, named) {
            (RetractAs::Named, Some(key)) => Retraction::Named(key),
            (RetractAs::AsAnnounced, Some(_)) => Retraction::AsAnnounced,
            _ => Retraction::ById,
        }
    }

    /// The declaration the entity's row names its key by, and the one it owns with whether it
    /// takes the step's hold of it: the step's own declaration where it names the key, unless the
    /// entity is announced on the caller's key, which it then owns all the same.
    fn row_keys(&self, named: &KeyNamed) -> (KeyexprRef, (KeyexprRef, bool)) {
        match self.naming.own {
            OwnKey::Given { .. } => (self.given, (self.given_own, self.given_hands)),
            OwnKey::Own { .. } => {
                let own = named.own.unwrap_or_default();
                let declared = if self.naming.announced {
                    self.given
                } else {
                    own
                };
                (declared, (own, named.handed))
            }
        }
    }

    /// How a write filter's Interest names its key: by the entity's own declaration where that
    /// names the key on the wire, with the rest past it, the whole key where it covers none;
    /// as `name` says otherwise.
    pub fn interest_name(&self, named: &KeyNamed, name: InterestName<'k>) -> InterestName<'k> {
        match self.naming.own {
            OwnKey::Own { rest, .. } if !self.naming.announced => {
                let (mapping_id, suffix) = match named.own {
                    Some(own) if own.id != 0 => (own.id, rest),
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
}

/// What a declaration's row keeps beside its key ([`SessionTables::declare`]).
pub enum RowAsk<'k, 's, C> {
    /// An entity whose row keeps a callback, or the session's own token: its facts and the order
    /// its door made, in the caller's place, which the row's callback is made of once, at the
    /// row's write. The order leaves the place only for the write; a refusal leaves it there.
    Listener(&'s mut Option<ListenerAsk<C>>),
    /// A write filter, as [`EntityAsk::WriteFilter`] states one: what it counts, whether the
    /// session's own entities and the peers' declarations count, how its Interest is named
    /// (`None` for none), and the schema of its entity's encoding.
    WriteFilter {
        plane: Plane,
        count_local: bool,
        count_peers: bool,
        ask: Option<InterestName<'k>>,
        schema: Option<&'k [u8]>,
    },
}

/// What the peers are told of a key step, in the order it is told ([`SessionTables::declare_own`],
/// [`KeyNamed::told`]); the default is nothing.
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

/// A key step made ([`SessionTables::name_key`]); the default is a step that took nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyNamed {
    /// The entity's own declaration, `None` for a key the caller named.
    pub own: Option<KeyexprRef>,
    /// Whether the step took a hold of it, which the entity's row takes over.
    pub handed: bool,
    /// Whether the step made it new.
    pub made: bool,
    /// The id a numbered entity took, `0` for none.
    pub entity: EntityId,
    /// What the peers are told of the step.
    pub told: KeyTold,
    /// The holds a refusal hands back for the caller to let go of, as their holders' going does,
    /// after the evicted declaration's retraction is told: those a refused row kept and the
    /// step's own ([`SessionTables::give_back_named`]). A caller that keeps one leaks its
    /// declaration: the engine's refused-request tests read the declarations left after each
    /// refusal that hands holds back, the row's and the id's.
    pub holds: [Option<KeyexprHandle>; 3],
}

impl<F: RowCallbacks, P: Storage> SessionTables<F, P> {
    /// Declare `prefix` as the session's own on `links`, or hold the declaration of it the session
    /// made already once more, under an id `usable` admits: a full table makes room of a
    /// declaration the session keeps for the peers until its close, and a new key the session's
    /// outbound gate refuses ([`DeclareRules::outbound`]) is not declared, as no link would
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
                .is_some_and(|row| self.declare_rules.outbound.refuses(row.key()))
        {
            self.let_go_of_keyexpr(declared.handle, KeyGoes::WithRow);
            return Err(Unnamed::Outbound);
        }
        told.rows[0] = (declared.new && on_wire).then_some(declared.handle);
        told.again =
            (!declared.new && on_wire && self.keyexpr_rules.again).then_some(declared.handle);
        Ok(declared)
    }

    /// The key step of `ask` in zenoh-pico's order, written to `named`, which the caller hands as
    /// a step that took nothing ([`KeyNamed::default`]): a set the session honours none of refused
    /// by name, the key admitted by the closed key gate in its role, the entity's own declaration
    /// found or made ([`Self::declare_own`]), and the entity's id where it is numbered apart.
    /// Refused, what it took is given back ([`Self::give_back_named`]): the caller tells the
    /// retraction of the declaration evicted on the way ([`KeyTold::evicted`]) and lets go of the
    /// holds handed back ([`KeyNamed::holds`]).
    // Out of line: every kind's declaration is this one key step. What it took is written where
    // the caller keeps it, so nothing of it is laid out twice.
    #[inline(never)]
    pub fn name_key(
        &mut self,
        ask: &NameAsk<'_>,
        named: &mut KeyNamed,
        usable: impl KeyIdRule,
    ) -> Result<(), RefusedAt> {
        if let OwnKey::Own {
            prefix,
            named: held,
            ..
        } = ask.naming.own
        {
            if ask.restricted && !self.declare_rules.honours {
                return Err(match held {
                    None => RefusedAt::Key(Unnamed::SetNotHonoured),
                    Some(_) => RefusedAt::Entity(Unnamed::SetNotHonoured),
                });
            }
            if let (true, Some(kind)) = (CLOSED_BUILT, ask.naming.gate) {
                self.admit_declared(ask.key, kind)
                    .map_err(|why| RefusedAt::Entity(Unnamed::Gate(why)))?;
            }
            let own = match held {
                Some(held) => held,
                None => {
                    let made = self
                        .declare_own(prefix, ask.links, usable, &mut named.told)
                        .map_err(RefusedAt::Key)?;
                    named.handed = true;
                    named.made = made.new;
                    KeyexprRef {
                        id: made.id,
                        row: Some(made.handle),
                    }
                }
            };
            named.own = Some(own);
            // zenoh-pico takes a writer's id once its key is declared and before its filter is
            // made, whose Interest takes the next (`vendor/zenoh-pico/src/net/primitives.c` @
            // `publisher->_id = _z_get_entity_id(_Z_RC_IN_VAL(zn));`).
            if ask.numbered {
                match self.take_entity_id() {
                    Some(id) => named.entity = id,
                    None => {
                        self.give_back_named(named, (None, None));
                        return Err(RefusedAt::Id);
                    }
                }
            }
        }
        Ok(())
    }

    /// Declare the entity `ask` names, whose row keeps what `entity` asks, in one take: its key
    /// step ([`Self::name_key`]), written to `named`, then its row, its key named and owned as the
    /// step left it and retracted as its kind names. An entity's row callback is made of its
    /// order by `make` once, where the row is written ([`Self::declare_listener_on`]). Refused at
    /// either, what the step took is given back ([`Self::give_back_named`]), nothing is left
    /// declared once the caller lets go of the holds handed back ([`KeyNamed::holds`]), and an
    /// entity's order stays in the caller's place as the door made it, for the caller to let go
    /// of where it holds no lock; the caller tells the retraction of the declaration evicted on
    /// the way ([`KeyTold::evicted`]). Made, the declarations its key is named by are moved to the
    /// wire with it ([`KeyTold::rows`]), nothing of it told yet: the caller tells the step's rows,
    /// then the entity's, and takes the row back where a client's one link refuses one
    /// ([`Self::untell_named`]).
    // Out of line, every kind's declaration this one body: what it takes and hands back is
    // written where the caller keeps it, so no value of it is laid out twice between the frames.
    #[inline(never)]
    pub fn declare<'k, C>(
        &mut self,
        ask: &NameAsk<'k>,
        entity: RowAsk<'k, '_, C>,
        make: impl FnOnce(C) -> ListenerCallback<F>,
        named: &mut KeyNamed,
        usable: impl KeyIdRule,
    ) -> Result<DeclaredEntity, RefusedAt> {
        self.name_key(ask, named, usable)?;
        let (declared, (own, handed)) = ask.row_keys(named);
        let form = self
            .key_form_at(declared, ask.retraction(named.own))
            .owning(self.own_at(own, handed));
        let written = match entity {
            // Taken out of the caller's place once the table admits the row, and left there when
            // the table refuses it.
            RowAsk::Listener(place) => {
                self.declare_listener_on(ask.key, form, place, make, ask.links)
            }
            // A write filter counts the session's own entities only where the session delivers
            // to them, and asks nothing of the peers under `write-filter-scope = off`.
            RowAsk::WriteFilter {
                plane,
                count_local,
                count_peers,
                ask: name,
                schema,
            } => {
                let rules = self.declare_rules;
                let filter = FilterAsk {
                    plane,
                    key: ask.key,
                    count_local: count_local
                        && match plane {
                            Plane::Subscribers => rules.own_subscribers,
                            Plane::Queryables { .. } => rules.own_queryables,
                        },
                    count_peers,
                    schema,
                };
                let name = name
                    .filter(|_| !rules.filters_ask_none)
                    .map(|name| ask.interest_name(named, name));
                self.put_entity_filter(filter, name, form, ask.links)
                    .map_err(|why| (why, (None, None)))
            }
        };
        match written {
            Ok(row) => {
                named.told.rows[1] = self.tell_keyexpr(ask.given);
                named.told.rows[2] = named.own.and_then(|own| self.tell_keyexpr(own));
                Ok(row)
            }
            Err((why, kept)) => {
                self.give_back_named(named, kept);
                Err(RefusedAt::Entity(Unnamed::Table(why)))
            }
        }
    }

    /// Hold `Local` again the rows of `named` from its `from`th on ([`KeyTold::rows`]),
    /// which no peer was told: a declaration made now, and each moved to the wire with this
    /// entity.
    pub fn untell_named(&mut self, named: &KeyNamed, from: usize) {
        for row in named.told.rows.iter().skip(from).flatten() {
            self.untell_keyexpr(*row);
        }
    }

    /// Give back what the key step `named` took, which no peer was told, and `kept`, the holds a
    /// refused row could not give back where they lie: the own declaration it made held `Local`
    /// again (the step moves no other row to the wire: its declaration does, once the row stands),
    /// and the entity's id. Each hold it took, and each of `kept`, is written to `named`
    /// ([`KeyNamed::holds`]) for the caller to let go of as its holder's going does, which tells
    /// the retraction of each that goes with it, a declaration made now going with nothing to
    /// retract.
    // Out of line: a refused row and a refused id give back by this one body.
    #[inline(never)]
    pub fn give_back_named(&mut self, named: &mut KeyNamed, (prefix, held): HeldKeyexprs) {
        if let Some(made) = named.told.rows[0] {
            self.untell_keyexpr(made);
        }
        if named.entity != 0 {
            self.next_entity.give_back(named.entity);
        }
        let own = named.own.and_then(|own| own.row).filter(|_| named.handed);
        named.holds = [prefix, held, own];
    }
}
