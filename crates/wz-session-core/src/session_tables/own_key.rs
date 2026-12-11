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
//! and the entity's row in one take, as zenoh-pico's one call registers the key and the row; the
//! caller tells the peers what it made afterwards, in the order it was made.

use crate::declare_form::RetractionKey;
use crate::key_gate::{EntityKind, CLOSED_BUILT};
use crate::link_restriction::RowLinks;
use crate::registry_error::RegisterError;
use crate::wire_id::{EntityId, ExprId};

use super::{
    DeclaredEntity, HeldKeyexprs, KeyexprDeclared, KeyexprGone, KeyexprHandle, KeyexprRef,
    Retraction, RowCallbacks, SessionTables,
};
use crate::bounded::Storage;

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

/// What a declaration asks of its key step ([`SessionTables::name_key`]).
#[derive(Clone, Copy, Debug)]
pub struct NameAsk<'k> {
    /// The entity's key.
    pub key: &'k str,
    /// How the key is named.
    pub own: OwnKey<'k>,
    /// The declaration the key the caller handed names, the id `0` for none.
    pub given: KeyexprRef,
    /// The links the entity is limited to, which its own declaration is declared on.
    pub links: RowLinks,
    /// Whether the entity is limited to a set at all, and whether the session honours one.
    pub restricted: bool,
    pub honours: bool,
    /// The role the session's key gate admits the key in, `None` for one it does not ask.
    pub gate: Option<EntityKind>,
    /// Whether the entity takes an id of its own between its key and its row (a write filter's).
    pub numbered: bool,
    /// Whether its keys go on the wire with it: not for a matching listener, named on no wire.
    pub tells: bool,
    /// What its retraction names beside its id.
    pub retract: RetractAs,
}

impl NameAsk<'_> {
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

/// A key step refused, and the declaration a full table evicted on the way, whose retraction the
/// caller tells.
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

/// A declaration refused ([`SessionTables::declare`]): the step that refused it, and the
/// declarations that went on the way, whose retractions the caller tells: a retired one a full
/// table evicted for room, and each the give-back let go of last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeclareRefused {
    pub at: RefusedAt,
    pub gone: [Option<KeyexprGone>; 4],
}

/// A declaration made ([`SessionTables::declare`]): its row, and what its key step took, whose
/// rows the caller tells the peers before the row's own declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Made {
    pub row: DeclaredEntity,
    pub named: KeyNamed,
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
    /// The rows the peers are told, in order: the own declaration made, the caller's declaration
    /// and the own one each moved to the wire with this first entity.
    pub tell: [Option<KeyexprHandle>; 3],
    /// The own declaration told again ([`OwnMade::again`]).
    pub again: Option<KeyexprHandle>,
    /// The declaration a full table evicted on the way.
    pub evicted: Option<KeyexprGone>,
}

impl<F: RowCallbacks, P: Storage> SessionTables<F, P> {
    /// Declare `prefix` as the session's own on `links`, or hold the declaration of it the session
    /// made already once more, under an id `usable` admits: a full table makes room of a
    /// declaration the session keeps for the peers until its close, and a new key `refuses`
    /// refuses is not declared, as no link would carry it.
    // Out of line: the program's declaration of a key and every entity's key step are this body.
    #[inline(never)]
    pub fn declare_own(
        &mut self,
        prefix: &str,
        links: RowLinks,
        usable: impl Fn(ExprId) -> bool,
        refuses: impl Fn(&str) -> bool,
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
        if declared.new {
            if self
                .keyexpr(declared.handle)
                .is_some_and(|row| refuses(row.key()))
            {
                self.undeclare_keyexpr(declared.handle);
                return Err(refused(Unnamed::Outbound));
            }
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

    /// The key step of `ask` in zenoh-pico's order: a set the session honours none of refused by
    /// name, the key admitted by the closed key gate in its role, the entity's own declaration
    /// found or made ([`Self::declare_own`]), the entity's id where it is numbered apart, and the
    /// declarations its key is named by moved to the wire with it. Refused, nothing it took is
    /// held.
    // Out of line: every kind's declaration is this one key step.
    #[inline(never)]
    pub fn name_key(
        &mut self,
        ask: NameAsk<'_>,
        usable: impl Fn(ExprId) -> bool,
        refuses: impl Fn(&str) -> bool,
    ) -> Result<KeyNamed, NameRefused> {
        let mut named = KeyNamed {
            own: None,
            handed: false,
            made: false,
            entity: 0,
            tell: [None; 3],
            again: None,
            evicted: None,
        };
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
            let refused = |at| NameRefused { at, evicted: None };
            if ask.restricted && !ask.honours {
                return Err(refused(step(Unnamed::SetNotHonoured)));
            }
            if let (true, Some(kind)) = (CLOSED_BUILT, ask.gate) {
                self.admit_declared(ask.key, kind)
                    .map_err(|why| refused(RefusedAt::Entity(Unnamed::Gate(why))))?;
            }
            let own = match held {
                Some(held) => held,
                None => {
                    let made = self.declare_own(prefix, ask.links, usable, refuses)?;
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
                        let evicted = named.evicted;
                        let _ = self.give_back_named(&named, (None, None));
                        return Err(NameRefused {
                            at: RefusedAt::Id,
                            evicted,
                        });
                    }
                }
            }
        }
        if ask.tells {
            named.tell[1] = self.tell_keyexpr(ask.given);
            named.tell[2] = named.own.and_then(|own| self.tell_keyexpr(own));
        }
        Ok(named)
    }

    /// Declare the entity `ask` names in one take: its key step ([`Self::name_key`]), then its
    /// row, which `row` writes with the step's answer and the retraction its kind names. Refused
    /// at either, what the step took is given back ([`Self::give_back_named`]) and nothing is
    /// left declared; the caller tells the retractions the refusal answers. Made, nothing of it is
    /// told yet: the caller tells the step's rows, then the entity's, and takes the row back where
    /// a client's one link refuses one ([`Self::untell_named`]).
    // Out of line: every kind's declaration is this one body.
    #[inline(never)]
    pub fn declare(
        &mut self,
        ask: NameAsk<'_>,
        usable: impl Fn(ExprId) -> bool,
        refuses: impl Fn(&str) -> bool,
        row: impl FnOnce(
            &mut Self,
            &KeyNamed,
            Retraction,
        ) -> Result<DeclaredEntity, (RegisterError, HeldKeyexprs)>,
    ) -> Result<Made, DeclareRefused> {
        let named = self
            .name_key(ask, usable, refuses)
            .map_err(|refused| DeclareRefused {
                at: refused.at,
                gone: [refused.evicted, None, None, None],
            })?;
        match row(self, &named, ask.retraction(named.own)) {
            Ok(row) => Ok(Made { row, named }),
            Err((why, kept)) => {
                let [prefix, held, own] = self.give_back_named(&named, kept);
                Err(DeclareRefused {
                    at: RefusedAt::Entity(Unnamed::Table(why)),
                    gone: [named.evicted, prefix, held, own],
                })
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
    /// refused row could not give back where they lie: its rows held `Local` again, the entity's
    /// id, and each hold let go of as its holder's going does, a declaration made now going with
    /// nothing to retract. What went with its last hold, for the caller to tell its retraction.
    // Out of line: a refused row and a refused id give back by this one body.
    #[inline(never)]
    pub fn give_back_named(
        &mut self,
        named: &KeyNamed,
        (prefix, held): HeldKeyexprs,
    ) -> [Option<KeyexprGone>; 3] {
        self.untell_named(named, 0);
        if named.entity != 0 {
            self.next_entity.give_back(named.entity);
        }
        let own = named.own.and_then(|own| own.row).filter(|_| named.handed);
        let mut gone = [None; 3];
        for (gone, hold) in gone.iter_mut().zip([prefix, held, own]) {
            *gone = hold.and_then(|hold| self.let_go_of_keyexpr(hold));
        }
        gone
    }
}
