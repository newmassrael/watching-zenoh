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
use crate::link_restriction::RowLinks;
use crate::registry_error::RegisterError;
use crate::wire_id::{EntityId, ExprId};

#[cfg(doc)]
use super::EntityAsk;
use super::{
    DeclaredEntity, FilterAsk, HeldKeyexprs, InterestName, KeyexprDeclared, KeyexprGone,
    KeyexprHandle, KeyexprRef, ListenerAsk, ListenerCallback, Plane, Retraction, RowCallbacks,
    SessionTables,
};
use crate::bounded::Storage;
use crate::session_init_params::OutboundKeyGate;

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

/// What a declaration asks of its key step ([`SessionTables::name_key`]).
#[derive(Clone, Copy, Debug)]
pub struct NameAsk<'k> {
    /// The entity's key.
    pub key: &'k str,
    /// How the key is named.
    pub own: OwnKey<'k>,
    /// The declaration the key the caller handed names, the id `0` for none.
    pub given: KeyexprRef,
    /// What that key states as the entity's own declaration, and whether it hands the row its
    /// hold: what the row owns of a key the caller named.
    pub given_own: KeyexprRef,
    pub given_hands: bool,
    /// Whether the entity goes on the wire on the caller's key though its own declaration names
    /// it: a key the caller announces it on.
    pub announced: bool,
    /// The links the entity is limited to, which its own declaration is declared on.
    pub links: RowLinks,
    /// Whether the entity is limited to a set at all.
    pub restricted: bool,
    /// The role the session's key gate admits the key in, `None` for one it does not ask.
    pub gate: Option<EntityKind>,
    /// Whether the entity takes an id of its own between its key and its row (a write filter's).
    pub numbered: bool,
    /// What its retraction names beside its id.
    pub retract: RetractAs,
}

impl<'k> NameAsk<'k> {
    /// The retraction of the entity whose own declaration the key step left as `own`.
    fn retraction(&self, own: Option<KeyexprRef>) -> Retraction {
        let named = match self.own {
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
        match self.own {
            OwnKey::Given { .. } => (self.given, (self.given_own, self.given_hands)),
            OwnKey::Own { .. } => {
                let own = named.own.unwrap_or_default();
                let declared = if self.announced { self.given } else { own };
                (declared, (own, named.handed))
            }
        }
    }

    /// How a write filter's Interest names its key: by the entity's own declaration where that
    /// names the key on the wire, with the rest past it, the whole key where it covers none;
    /// as `name` says otherwise.
    fn interest_name(&self, named: &KeyNamed, name: InterestName<'k>) -> InterestName<'k> {
        match self.own {
            OwnKey::Own { rest, .. } if !self.announced => {
                let (mapping_id, suffix) = match named.own {
                    Some(own) if own.id != 0 => (own.id, rest),
                    _ => (0, self.key),
                };
                InterestName {
                    mapping_id,
                    suffix: Some(suffix),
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

/// A key's own declaration refused ([`SessionTables::declare_own`]), and the declaration a full
/// table evicted on the way, whose retraction the caller tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NameRefused {
    pub at: RefusedAt,
    pub evicted: Option<KeyexprGone>,
}

/// The session's own declaration of a key made or held once more ([`SessionTables::declare_own`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnMade {
    /// The declaration, with the hold taken of it.
    pub declared: KeyexprDeclared,
    /// The row the peers are told now: a new one the session tells as it is made.
    pub tell: Option<KeyexprHandle>,
    /// The row the peers are told again: one held once more where the session's
    /// `redeclared-key-announce` says `again`.
    pub again: Option<KeyexprHandle>,
    /// The retired declaration a full table evicted for room, whose retraction is told first.
    pub evicted: Option<KeyexprGone>,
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

/// A declaration refused ([`SessionTables::declare`]): the step that refused it, and the
/// declarations that went on the way, whose retractions the caller tells: a retired one a full
/// table evicted for room, and each the give-back let go of last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeclareRefused {
    pub at: RefusedAt,
    pub gone: [Option<KeyexprGone>; 4],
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
    /// The rows the peers are told, in order: the own declaration made, then, once the entity's
    /// row stands ([`SessionTables::declare`]), the caller's declaration and the own one each
    /// moved to the wire with this first entity.
    pub tell: [Option<KeyexprHandle>; 3],
    /// The own declaration told again ([`OwnMade::again`]).
    pub again: Option<KeyexprHandle>,
    /// The declaration a full table evicted on the way.
    pub evicted: Option<KeyexprGone>,
}

impl<F: RowCallbacks, P: Storage> SessionTables<F, P> {
    /// Declare `prefix` as the session's own on `links`, or hold the declaration of it the session
    /// made already once more, under an id `usable` admits: a full table makes room of a
    /// declaration the session keeps for the peers until its close, and a new key the session's
    /// outbound gate refuses ([`DeclareRules::outbound`]) is not declared, as no link would
    /// carry it.
    // Out of line: the program's declaration of a key and every entity's key step are this body.
    #[inline(never)]
    pub fn declare_own(
        &mut self,
        prefix: &str,
        links: RowLinks,
        usable: impl Fn(ExprId) -> bool,
    ) -> Result<OwnMade, NameRefused> {
        let mut evicted = None;
        let made = match self.declare_keyexpr_on(prefix, links, false, &usable) {
            Err(RegisterError::TableFull) => {
                evicted = self.evict_retired_keyexpr();
                match evicted {
                    Some(_) => self.declare_keyexpr_on(prefix, links, false, &usable),
                    None => Err(RegisterError::TableFull),
                }
            }
            made => made,
        };
        let refused = |why| NameRefused {
            at: RefusedAt::Key(why),
            evicted,
        };
        let declared = made.map_err(|why| refused(Unnamed::Table(why)))?;
        let told = self.keyexpr(declared.handle).is_some_and(|row| row.told());
        if declared.new
            && self
                .keyexpr(declared.handle)
                .is_some_and(|row| self.declare_rules.outbound.judge(row.key()).is_err())
        {
            self.undeclare_keyexpr(declared.handle);
            return Err(refused(Unnamed::Outbound));
        }
        let tell = (declared.new && told).then_some(declared.handle);
        let again = (!declared.new && told && self.keyexpr_rules.again).then_some(declared.handle);
        Ok(OwnMade {
            declared,
            tell,
            again,
            evicted,
        })
    }

    /// The key step of `ask` in zenoh-pico's order, written to `named`, which the caller hands as
    /// a step that took nothing ([`KeyNamed::default`]): a set the session honours none of refused
    /// by name, the key admitted by the closed key gate in its role, the entity's own declaration
    /// found or made ([`Self::declare_own`]), and the entity's id where it is numbered apart.
    /// Refused, the step that refused it; what it took stays written to `named`, a retired
    /// declaration a full table evicted among it, for its caller to give back
    /// ([`Self::give_back_named`]).
    // Inlined: its one caller, the declaration, gives back every refusal's take by one call.
    #[inline(always)]
    pub fn name_key(
        &mut self,
        ask: &NameAsk<'_>,
        named: &mut KeyNamed,
        usable: impl Fn(ExprId) -> bool,
    ) -> Result<(), RefusedAt> {
        if let OwnKey::Own {
            prefix,
            named: held,
            ..
        } = ask.own
        {
            let step = |why| match held {
                None => RefusedAt::Key(why),
                Some(_) => RefusedAt::Entity(why),
            };
            if ask.restricted && !self.declare_rules.honours {
                return Err(step(Unnamed::SetNotHonoured));
            }
            if let (true, Some(kind)) = (CLOSED_BUILT, ask.gate) {
                self.admit_declared(ask.key, kind)
                    .map_err(|why| RefusedAt::Entity(Unnamed::Gate(why)))?;
            }
            let own = match held {
                Some(held) => held,
                None => {
                    let made = match self.declare_own(prefix, ask.links, usable) {
                        Ok(made) => made,
                        Err(refused) => {
                            named.evicted = refused.evicted;
                            return Err(refused.at);
                        }
                    };
                    named.handed = true;
                    named.made = made.declared.new;
                    named.tell[0] = made.tell;
                    named.again = made.again;
                    named.evicted = made.evicted;
                    KeyexprRef {
                        id: made.declared.id,
                        row: Some(made.declared.handle),
                    }
                }
            };
            named.own = Some(own);
            // zenoh-pico takes a writer's id once its key is declared and before its filter is
            // made, whose Interest takes the next (`vendor/zenoh-pico/src/net/primitives.c` @
            // `publisher->_id = _z_get_entity_id(_Z_RC_IN_VAL(zn));`).
            if ask.numbered {
                named.entity = self.take_entity_id().ok_or(RefusedAt::Id)?;
            }
        }
        Ok(())
    }

    /// Declare the entity `ask` names, whose row keeps what `entity` asks, in one take: its key
    /// step ([`Self::name_key`]), written to `named`, then its row, its key named and owned as the
    /// step left it and retracted as its kind names. An entity's row callback is made of its
    /// order by `make` once, where the row is written ([`Self::declare_listener_on`]). Refused at
    /// either, what the step took is given back ([`Self::give_back_named`]), nothing is left
    /// declared, and an entity's order stays in the caller's place as the door made it, for the
    /// caller to let go of where it holds no lock; the caller tells the retractions the refusal
    /// answers. Made, the declarations its key is named by are moved to the wire with it
    /// ([`KeyNamed::tell`]), nothing of it told yet: the caller tells the step's rows, then the
    /// entity's, and takes the row back where a client's one link refuses one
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
        usable: impl Fn(ExprId) -> bool,
    ) -> Result<DeclaredEntity, DeclareRefused> {
        let (at, kept) = match self.name_key(ask, named, usable) {
            Ok(()) => match self.write_row(ask, entity, make, named) {
                Ok(row) => {
                    named.tell[1] = self.tell_keyexpr(ask.given);
                    named.tell[2] = named.own.and_then(|own| self.tell_keyexpr(own));
                    return Ok(row);
                }
                Err((why, kept)) => (RefusedAt::Entity(Unnamed::Table(why)), kept),
            },
            Err(at) => (at, (None, None)),
        };
        Err(DeclareRefused {
            at,
            gone: self.give_back_named(named, kept),
        })
    }

    /// The row of the entity `ask` names, beside its key as the key step `named` left it: an
    /// entity's, its callback made by `make` where it is written, or a write filter's. Refused,
    /// why, and the holds the refusal kept.
    // Inlined: the declaration is its one caller.
    #[inline(always)]
    fn write_row<'k, C>(
        &mut self,
        ask: &NameAsk<'k>,
        entity: RowAsk<'k, '_, C>,
        make: impl FnOnce(C) -> ListenerCallback<F>,
        named: &KeyNamed,
    ) -> Result<DeclaredEntity, (RegisterError, HeldKeyexprs)> {
        let (declared, (own, handed)) = ask.row_keys(named);
        let form = self
            .key_form_at(declared, ask.retraction(named.own))
            .owning(self.own_at(own, handed));
        match entity {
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
        }
    }

    /// Hold `Local` again the rows of `named` from its `from`th on ([`KeyNamed::tell`]),
    /// which no peer was told: a declaration made now, and each moved to the wire with this
    /// entity.
    pub fn untell_named(&mut self, named: &KeyNamed, from: usize) {
        for row in named.tell.iter().skip(from).flatten() {
            self.untell_keyexpr(*row);
        }
    }

    /// Give back what the key step `named` took, which no peer was told, and `kept`, the holds a
    /// refused row could not give back where they lie: the own declaration it made held `Local`
    /// again (the step moves no other row to the wire: its declaration does, once the row stands),
    /// the entity's id, and each hold let go of as its holder's going does, a declaration made now
    /// going with nothing to retract. What went on the way, for the caller to tell its retraction:
    /// the declaration the step evicted, then each that went with its last hold.
    // Inlined: the declaration gives back every refusal's take by its one call of it, and answers
    // the refusal's retractions whole where the refusal carries them.
    #[inline(always)]
    pub fn give_back_named(
        &mut self,
        named: &KeyNamed,
        (prefix, held): HeldKeyexprs,
    ) -> [Option<KeyexprGone>; 4] {
        if let Some(made) = named.tell[0] {
            self.untell_keyexpr(made);
        }
        if named.entity != 0 {
            self.next_entity.give_back(named.entity);
        }
        let own = named.own.and_then(|own| own.row).filter(|_| named.handed);
        let mut gone = [named.evicted, None, None, None];
        for (gone, hold) in gone[1..].iter_mut().zip([prefix, held, own]) {
            *gone = hold.and_then(|hold| self.let_go_of_keyexpr(hold));
        }
        gone
    }
}
