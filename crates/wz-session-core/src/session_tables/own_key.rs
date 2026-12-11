// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The key step of a declaration of the session's own, in one body of the tables: the declaration
//! that names the entity's key found or made, judged, numbered and moved to the wire, as
//! zenoh-pico's `_z_register_subscriber` declares its key before its row
//! (`vendor/zenoh-pico/src/net/primitives.c` @
//! `_z_declared_keyexpr_declare_non_wild_prefix(zn, &s._key, keyexpr)`). What the step answers
//! is the rows the caller tells the peers, in the order they are told ([`KeyTells`]); what it
//! refuses is given back here ([`SessionTables::give_back_named`]), and what the telling refuses
//! after it is held back by the declaration's answer ([`Declaring::refuse_told`]), so no caller
//! keeps a value of its own of what the step took. [`SessionTables::declare`] is the step and
//! the entity's row in one take and one body of every kind, as zenoh-pico's one call registers
//! the key and the row: the caller hands the row's callback made, and tells the peers what the
//! take made afterwards, in the order it was made.

use core::marker::PhantomData;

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

/// A declaration refused ([`SessionTables::declare`], [`SessionTables::name_key`]): the step
/// that refused it, and the declarations that went on the way, whose retractions the caller
/// tells: a retired one a full table evicted for room, and each the give-back let go of last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeclareRefused {
    pub at: RefusedAt,
    pub gone: [Option<KeyexprGone>; 4],
}

impl From<NameRefused> for DeclareRefused {
    fn from(refused: NameRefused) -> Self {
        Self {
            at: refused.at,
            gone: [refused.evicted, None, None, None],
        }
    }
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
    pub tell: [Option<KeyexprHandle>; KEY_ROWS],
    /// The own declaration told again ([`OwnMade::again`]).
    pub again: Option<KeyexprHandle>,
    /// The declaration a full table evicted on the way.
    pub evicted: Option<KeyexprGone>,
}

/// One key expression declaration a key step answers for the peers ([`KeyTells`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyTell {
    /// The retraction of a retired declaration a full table evicted for room.
    Retract(KeyexprGone),
    /// A declaration held once more that the session tells again ([`OwnMade::again`]).
    Again(KeyexprHandle),
    /// A declaration the peers are told now: made now, or moved to the wire with the entity. A
    /// client's one link refusing it fails the declaration ([`Declaring::refuse_told`]).
    New(KeyexprHandle),
}

/// The key expression declarations a key step answers for the peers ([`Self::tell`]).
#[derive(Clone, Copy, Debug)]
pub struct KeyTells {
    evicted: Option<KeyexprGone>,
    again: Option<KeyexprHandle>,
    rows: [Option<KeyexprHandle>; KEY_ROWS],
}

/// How far a key step's telling went ([`KeyTells::tell`]): the place of the first declaration
/// told now that a link refused, or past the last where none was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Told(usize);

impl Told {
    /// Whether every declaration was told.
    pub fn whole(self) -> bool {
        self.0 >= KEY_ROWS
    }
}

/// The rows a key step tells now ([`KeyNamed::tell`]).
const KEY_ROWS: usize = 3;

impl KeyTells {
    /// Tell each declaration by `tell`, in order: the evicted one's retraction before any
    /// declaration, so the peers never hold more of the session's declarations than its table
    /// does, then the one told again, then each told now, until `tell` answers that a link
    /// refused one told now, the rest then untold. `tell`'s answer is read for those alone.
    // Each call names its kind, so a caller's `tell` laid out here reads no kind back.
    pub fn tell(self, mut tell: impl FnMut(KeyTell) -> bool) -> Told {
        if let Some(gone) = self.evicted {
            tell(KeyTell::Retract(gone));
        }
        if let Some(row) = self.again {
            tell(KeyTell::Again(row));
        }
        let refused = self
            .rows
            .iter()
            .position(|row| row.is_some_and(|row| tell(KeyTell::New(row))));
        Told(refused.unwrap_or(KEY_ROWS))
    }
}

impl OwnMade {
    /// What the peers are told of the declaration, in order ([`KeyTells`]).
    pub fn tells(&self) -> KeyTells {
        KeyTells {
            evicted: self.evicted,
            again: self.again,
            rows: [self.tell, None, None],
        }
    }
}

/// What a declaration's key step leaves its caller once its row stands ([`Declaring::key`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyStood {
    /// The entity's own declaration, `None` for a key the caller named.
    pub own: Option<KeyexprRef>,
    /// Whether the step took a hold of it, which the entity's row took over.
    pub handed: bool,
    /// Whether the step made it new.
    pub made: bool,
    /// The id a numbered entity took, `0` for none.
    pub entity: EntityId,
}

/// A declaration whose row stands in the tables and whose telling is not answered yet
/// ([`SessionTables::declare`]): the caller tells the peers what it answers ([`Self::tells`])
/// and answers it once, [`Self::stood`] where every destination took it, else
/// [`Self::refuse_told`]. The type holds the once: both take it by value. It borrows nothing, so
/// the caller tells the peers between the declaration and its answer, and it proves nothing of
/// the tables meanwhile: the caller's one take of the session (`planned_whole` in the C ABI
/// engine) keeps the tables from any other writer from the declaration to its answer, and the
/// declaration is answered within that take, on the thread that holds it.
#[must_use = "a declaration is answered once its telling is: stood or refused"]
pub struct Declaring {
    named: KeyNamed,
    entity: DeclaredEntity,
    // Answered under the take it was made in, on the thread holding it.
    take: PhantomData<*const ()>,
}

impl Declaring {
    /// The entity declared: its row, its id and its key as the row keeps it.
    pub fn entity(&self) -> DeclaredEntity {
        self.entity
    }

    /// What the key step left the caller.
    pub fn key(&self) -> KeyStood {
        KeyStood {
            own: self.named.own,
            handed: self.named.handed,
            made: self.named.made,
            entity: self.named.entity,
        }
    }

    /// What the peers are told of the declaration's keys, in order, before the entity
    /// ([`KeyTells`]).
    pub fn tells(&self) -> KeyTells {
        KeyTells {
            evicted: self.named.evicted,
            again: self.named.again,
            rows: self.named.tell,
        }
    }

    /// Every destination took the declaration: what the key step left the caller.
    pub fn stood(self) -> KeyStood {
        self.key()
    }

    /// A client's one link refused the declaration's telling at `told` ([`KeyTells::tell`]):
    /// a key, or, with every key told, the entity or what came after it, so the declaration fails
    /// whole, as zenoh-pico's client takes back a subscription its one transport refused
    /// (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `_z_unregister_subscription(_Z_RC_IN_VAL(zn), _Z_SUBSCRIBER_KIND_SUBSCRIBER, &sp_s);`).
    /// The keys from the refused one on, which no peer was told, are held `Local` again, so the
    /// row's going takes them with nothing to retract; those told before it stay told. The row
    /// stands: the caller takes it back as an undeclaration takes it, nothing of the entity told.
    /// Refused at the key where the key refused was the first told, the declaration the step made
    /// now.
    pub fn refuse_told<F: RowCallbacks, P: Storage>(
        self,
        tables: &mut SessionTables<F, P>,
        told: Told,
    ) -> RefusedAt {
        for row in self.named.tell.iter().skip(told.0).flatten() {
            tables.untell_keyexpr(*row);
        }
        if told.0 == 0 {
            RefusedAt::Key(Unnamed::Untold)
        } else {
            RefusedAt::Entity(Unnamed::Untold)
        }
    }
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
    /// Refused, nothing it took is held, and what went on the way is answered for the caller to
    /// tell its retraction.
    // Out of line: every kind's declaration is this one key step. What it took is written where
    // the caller keeps it, so nothing of it is laid out twice.
    #[inline(never)]
    pub fn name_key(
        &mut self,
        ask: &NameAsk<'_>,
        named: &mut KeyNamed,
        usable: impl Fn(ExprId) -> bool,
    ) -> Result<(), DeclareRefused> {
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
            let refused = |at| DeclareRefused {
                at,
                gone: [None; 4],
            };
            if ask.restricted && !self.declare_rules.honours {
                return Err(refused(step(Unnamed::SetNotHonoured)));
            }
            if let (true, Some(kind)) = (CLOSED_BUILT, ask.gate) {
                self.admit_declared(ask.key, kind)
                    .map_err(|why| refused(RefusedAt::Entity(Unnamed::Gate(why))))?;
            }
            let own = match held {
                Some(held) => held,
                None => {
                    let made = self.declare_own(prefix, ask.links, usable)?;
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
                match self.take_entity_id() {
                    Some(id) => named.entity = id,
                    None => {
                        return Err(DeclareRefused {
                            at: RefusedAt::Id,
                            gone: self.give_back_named(named, (None, None)),
                        })
                    }
                }
            }
        }
        Ok(())
    }

    /// Declare the entity `ask` names, whose row keeps what `entity` asks, in one take: its key
    /// step ([`Self::name_key`]), then its row, its key named and owned as the step left it and
    /// retracted as its kind names. An entity's row callback is made of its order by `make` once,
    /// where the row is written ([`Self::declare_listener_on`]). Refused at either, what the step
    /// took is given back ([`Self::give_back_named`]), nothing is left declared, and an entity's
    /// order stays in the caller's place as the door made it, for the caller to let go of where
    /// it holds no lock; the caller tells the retractions the refusal answers. Made, the
    /// declarations its key is named by are moved to the wire with it, nothing of it told yet: the
    /// caller tells the step's rows, then the entity's, and answers the declaration
    /// ([`Declaring`]).
    // Out of line, every kind's declaration this one body: what the step took is kept in the
    // answer it hands, so no value of it is laid out twice between the frames.
    #[inline(never)]
    pub fn declare<'k, C>(
        &mut self,
        ask: &NameAsk<'k>,
        entity: RowAsk<'k, '_, C>,
        make: impl FnOnce(C) -> ListenerCallback<F>,
        usable: impl Fn(ExprId) -> bool,
    ) -> Result<Declaring, DeclareRefused> {
        let mut named = KeyNamed::default();
        let named = &mut named;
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
            Ok(entity) => {
                named.tell[1] = self.tell_keyexpr(ask.given);
                named.tell[2] = named.own.and_then(|own| self.tell_keyexpr(own));
                Ok(Declaring {
                    named: *named,
                    entity,
                    take: PhantomData,
                })
            }
            Err((why, kept)) => Err(DeclareRefused {
                at: RefusedAt::Entity(Unnamed::Table(why)),
                gone: self.give_back_named(named, kept),
            }),
        }
    }

    /// Give back what the key step `named` took, which no peer was told, and `kept`, the holds a
    /// refused row could not give back where they lie: the own declaration it made held `Local`
    /// again (the step moves no other row to the wire: its declaration does, once the row stands),
    /// the entity's id, and each hold let go of as its holder's going does, a declaration made now
    /// going with nothing to retract. What went on the way, for the caller to tell its retraction:
    /// the declaration the step evicted, then each that went with its last hold.
    // Out of line: a refused row and a refused id give back by this one body, which answers the
    // refusal's retractions whole where the refusal carries them.
    #[inline(never)]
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
