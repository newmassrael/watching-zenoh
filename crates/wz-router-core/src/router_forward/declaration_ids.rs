// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The numbers of the declarations this node sends to a face that keeps them by id.
//!
//! A declaration this forwarder floods is SOURCED: its id is 0 and it names its key inline, and a
//! withdrawal names the key in `ext_wire_expr`, because the mesh keeps declarations by key. A
//! face that keeps them by id takes every such declaration as the one before it. Two faces are
//! of that kind:
//!
//! - The router that holds this node as a CLIENT, the one face of its client hat
//!   ([`FaceRouter::for_node_with_clock`] at Client), keeps a client's declarations by the id the
//!   client numbered them with
//!   (`zenoh/src/net/routing/hat/broker/pubsub.rs` @ `.remote_subs.remove(&id)`). A node that
//!   sends them all as id 0 has each replace the one before: of every key it declares, the
//!   router holds the last. A client numbers each declaration with an id of its own, one for each
//!   resource (`zenoh/src/net/routing/hat/client/pubsub.rs` @ `.next_id`),
//!   and withdraws it by that id.
//! - A peer south of this node keeps the liveliness tokens it is told by id. A token reaches it
//!   twice, in the flood of the token and in the answer to the interest that asked for the
//!   tokens held, and under two numbers the peer holds the token twice and the withdrawal, which
//!   names one of them, leaves it held. The pin's peer hat gives a token one id for a face
//!   (`zenoh/src/net/routing/hat/peer/token.rs` @ `local_tokens`), whatever way it is sent.
//!
//! The number is given where the declaration leaves for the face
//! ([`OnTables::number_declaration`]), so that every route to the face is numbered alike and the
//! tables stay as they are.

use super::taken_over::ToldBefore;
use super::*;
use crate::face_io::FaceIo;

/// The ids this node gave the declarations it sent to one face, by the kind and key they are
/// of. Kept by the face and gone with it, as the pin's face context is.
#[derive(Default)]
pub(super) struct DeclarationIds {
    last: u64,
    given: HashMap<(EntityKind, String), u64>,
    /// What the face was told before the router held it (`taken_over`), empty for every other.
    before: Vec<Before>,
}

/// A declaration a face was told before the router held it, by the node's session, which numbers
/// each entity where the router numbers each key: a key may have several.
struct Before {
    told: ToldBefore,
    /// Whether the router declared the key since, and so holds it as the face does.
    claimed: bool,
}

impl Before {
    /// Whether it was told of an entity of `kind` on `key`.
    fn is_of(&self, kind: EntityKind, key: &str) -> bool {
        self.told.kind == kind && self.told.keyexpr.as_deref() == Some(key)
    }
}

impl DeclarationIds {
    /// The id of the declaration of `key`: the one it was given before, or a new one. A key
    /// declared again (a queryable whose completeness changed, a token sent in the flood and
    /// again in an answer) is the same declaration and keeps its id, so the face takes it as
    /// the update it is.
    fn declare(&mut self, kind: EntityKind, key: String) -> u64 {
        if let Some(id) = self.given.get(&(kind, key.clone())) {
            return *id;
        }
        // 0 is the id of a sourced declaration, so a number of ours is never 0.
        self.last += 1;
        self.given.insert((kind, key), self.last);
        self.last
    }

    /// The id the declaration of `key` was given, which its withdrawal names. `None` for a key
    /// this node never declared to the face.
    fn withdraw(&mut self, kind: EntityKind, key: &str) -> Option<u64> {
        self.given.remove(&(kind, key.to_owned()))
    }

    /// Keep `declared`, what the face was told before the router held it: the key keeps the id it
    /// was told under, a complete queryable's before another's, and no id given from here on is one
    /// of theirs.
    pub(super) fn told_before<'t>(&mut self, declared: impl Iterator<Item = &'t ToldBefore>) {
        for told in declared {
            self.last = self.last.max(told.id);
            // One that went holds no key: its id alone is no other's.
            let Some(key) = &told.keyexpr else {
                continue;
            };
            let given = self.given.entry((told.kind, key.clone()));
            match given {
                std::collections::hash_map::Entry::Occupied(mut given) => {
                    if told.complete {
                        given.insert(told.id);
                    }
                }
                std::collections::hash_map::Entry::Vacant(given) => {
                    given.insert(told.id);
                }
            }
            self.before.push(Before {
                told: told.clone(),
                claimed: false,
            });
        }
    }

    /// Whether the face holds this declaration of `key` as it was told it before the router held
    /// the face, so it is not told it: the first declaration of the key since, which claims it,
    /// where it says what the face holds.
    fn holds_already(&mut self, kind: EntityKind, key: &str, complete: bool) -> bool {
        if self.before.is_empty() {
            return false;
        }
        let mut first = false;
        let mut held_complete = false;
        for before in &mut self.before {
            if before.is_of(kind, key) {
                first |= !core::mem::replace(&mut before.claimed, true);
                held_complete |= before.told.complete;
            }
        }
        first && held_complete == complete
    }

    /// Take out an id the face was told `key` under before the router held it, beside the one its
    /// withdrawal names (`given`): each entity's, which the face lets go of one by one.
    fn withdraw_before(&mut self, kind: EntityKind, key: &str, given: Option<u64>) -> Vec<u64> {
        let mut others = Vec::new();
        self.before.retain(|before| {
            let of_key = before.is_of(kind, key);
            if of_key && Some(before.told.id) != given {
                others.push(before.told.id);
            }
            !of_key
        });
        others
    }

    /// Take out what the face was told before the router held it of the keys the router has not
    /// declared since: the entities that went before the router was told of them.
    pub(super) fn unclaimed(&mut self) -> Vec<ToldBefore> {
        let mut gone = Vec::new();
        let given = &mut self.given;
        self.before.retain(|before| {
            if !before.claimed {
                let told = &before.told;
                if let Some(key) = &told.keyexpr {
                    given.remove(&(told.kind, key.clone()));
                }
                gone.push(told.clone());
            }
            before.claimed
        });
        gone
    }
}

/// Which planes of declarations leave numbered for a face.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Numbered {
    /// None: the face keeps declarations by key, or by the id of the interest that asked.
    Nothing,
    /// Liveliness tokens alone.
    Tokens,
    /// Every plane.
    Everything,
}

impl Numbered {
    fn covers(self, kind: EntityKind) -> bool {
        match self {
            Self::Nothing => false,
            Self::Tokens => kind == EntityKind::Token,
            Self::Everything => true,
        }
    }
}

impl<
        T: std::ops::Deref<Target = Tables<F, L>>,
        F: FaceIo,
        L: RouterEngine,
        C: TablesHold<Tables<F, L>>,
    > OnTables<'_, T, F, L, C>
{
    /// The role the face `id` is held under by the store of what it asked for and was told of
    /// `kind` ([`FutureInterestStore`]), which gives those declarations their ids; `None` where
    /// they are numbered here, or are not kept by id.
    pub(super) fn told_by_store(&self, id: FaceId, kind: EntityKind) -> Option<InterestOrigin> {
        if kind == EntityKind::Token && !cfg!(feature = "routing-token-tables") {
            return None;
        }
        let state = self.tables.faces.get(&id)?;
        if self.is_client_face(id) {
            Some(InterestOrigin::Client)
        } else if self.asks_for_declarations(id) && !self.numbered_for(state.runtime).covers(kind) {
            Some(InterestOrigin::PeerHat)
        } else {
            None
        }
    }

    /// What leaves numbered for `face`: everything for the router that holds this node as a
    /// client, tokens for a face of a south region the peer hat serves (its subscribers and
    /// queryables carry the id of the interest that asked for them).
    fn numbered_for(&self, face: &FaceRuntime<F, L>) -> Numbered {
        if self.tables.numbers_every_declaration_to(face.tier) {
            Numbered::Everything
        } else if self.tables.serves_asking_peers(face.tier) {
            Numbered::Tokens
        } else {
            Numbered::Nothing
        }
    }

    /// Number a declaration that leaves for `state`; any other message, and any face that keeps
    /// declarations by key, is returned as it came. `None` for a declaration the face holds as it
    /// was told it before the router held the face ([`DeclarationIds::holds_already`]), and for one
    /// that waits for the older gateways ([`Self::held_from`]). A
    /// withdrawal of a key the face was told under several ids names the last of them, and each of
    /// the others is left in `others` for the caller to withdraw before it.
    pub(super) fn number_declaration(
        &self,
        state: Face<'_, F, L>,
        mut msg: NetworkMessage,
        others: &mut Vec<u64>,
    ) -> Option<NetworkMessage> {
        if self.held_from(state.runtime, &msg) {
            return None;
        }
        let numbered = self.numbered_for(state.runtime);
        if numbered == Numbered::Nothing || !matches!(msg, NetworkMessage::Declare(_)) {
            return Some(msg);
        }
        // Declarations leave on the reliable channel.
        let key = resolve_governed_keyexpr(
            &JudgedFacts::of_message(&msg, true),
            &state.facts.keyexpr_table,
        );
        let Some(key) = key else {
            return Some(msg);
        };
        let NetworkMessage::Declare(declare) = &mut msg else {
            return Some(msg);
        };
        let holds = L::with(&state.runtime.declaration_ids, |ids| {
            match &mut declare.body {
                DeclareOwnedVariant::CodecZenohDeclSubscriber(s)
                    if numbered.covers(EntityKind::Subscriber) =>
                {
                    if ids.holds_already(EntityKind::Subscriber, &key, false) {
                        return true;
                    }
                    s.id = ids.declare(EntityKind::Subscriber, key);
                }
                DeclareOwnedVariant::CodecZenohDeclQueryable(q)
                    if numbered.covers(EntityKind::Queryable) =>
                {
                    let info = read_queryable_info(wz_session_core::held_list::HeldList::entries(
                        &q.extensions,
                    ));
                    if ids.holds_already(EntityKind::Queryable, &key, info.complete) {
                        return true;
                    }
                    q.id = ids.declare(EntityKind::Queryable, key);
                }
                DeclareOwnedVariant::CodecZenohDeclToken(t)
                    if numbered.covers(EntityKind::Token) =>
                {
                    if ids.holds_already(EntityKind::Token, &key, false) {
                        return true;
                    }
                    t.id = ids.declare(EntityKind::Token, key);
                }
                DeclareOwnedVariant::CodecZenohUndeclSubscriber(u)
                    if numbered.covers(EntityKind::Subscriber) =>
                {
                    let given = ids.withdraw(EntityKind::Subscriber, &key);
                    others.extend(ids.withdraw_before(EntityKind::Subscriber, &key, given));
                    if let Some(id) = given {
                        u.id = id;
                    }
                }
                DeclareOwnedVariant::CodecZenohUndeclQueryable(u)
                    if numbered.covers(EntityKind::Queryable) =>
                {
                    let given = ids.withdraw(EntityKind::Queryable, &key);
                    others.extend(ids.withdraw_before(EntityKind::Queryable, &key, given));
                    if let Some(id) = given {
                        u.id = id;
                    }
                }
                DeclareOwnedVariant::CodecZenohUndeclToken(u)
                    if numbered.covers(EntityKind::Token) =>
                {
                    let given = ids.withdraw(EntityKind::Token, &key);
                    others.extend(ids.withdraw_before(EntityKind::Token, &key, given));
                    if let Some(id) = given {
                        u.id = id;
                    }
                }
                _ => {}
            }
            false
        });
        (!holds).then_some(msg)
    }
}

/// What a `Declare` says, in one short line for the routing event: the kind, the id it carries,
/// the interest it answers and the key it names (`?` for a key that is an alias). The whole
/// record is a kilobyte of extensions, and the event is written for every declaration a router
/// sends.
pub(super) fn declare_digest(msg: &NetworkMessage) -> String {
    let NetworkMessage::Declare(declare) = msg else {
        return String::new();
    };
    let (kind, id) = match &declare.body {
        DeclareOwnedVariant::CodecZenohDeclSubscriber(s) => ("declare-subscriber", s.id),
        DeclareOwnedVariant::CodecZenohDeclQueryable(q) => ("declare-queryable", q.id),
        DeclareOwnedVariant::CodecZenohDeclToken(t) => ("declare-token", t.id),
        DeclareOwnedVariant::CodecZenohUndeclSubscriber(u) => ("undeclare-subscriber", u.id),
        DeclareOwnedVariant::CodecZenohUndeclQueryable(u) => ("undeclare-queryable", u.id),
        DeclareOwnedVariant::CodecZenohUndeclToken(u) => ("undeclare-token", u.id),
        _ => ("declare-other", 0),
    };
    let key = resolve_governed_keyexpr(&JudgedFacts::of_message(msg, true), &Default::default())
        .unwrap_or_else(|| "?".to_owned());
    format!(
        "{kind} id={id} interest={:?} key={key}",
        declare.interest_id
    )
}

#[cfg(test)]
mod tests {
    use super::super::test_session::TestRouter as RouterForwarder;
    use super::*;

    /// A key has one id on a face whatever way it is sent, and its withdrawal names that id: the
    /// token a south peer is told in the flood and again in the answer is held once there.
    #[test]
    fn a_key_keeps_its_id_until_it_is_withdrawn() {
        let mut ids = DeclarationIds::default();
        let first = ids.declare(EntityKind::Token, "live/a".to_owned());
        assert_eq!(ids.declare(EntityKind::Token, "live/a".to_owned()), first);
        assert_eq!(ids.withdraw(EntityKind::Token, "live/a"), Some(first));
        assert_eq!(
            ids.withdraw(EntityKind::Token, "live/a"),
            None,
            "a withdrawn key has no id to name"
        );
        assert_ne!(
            ids.declare(EntityKind::Token, "live/a".to_owned()),
            first,
            "declared again, it is a new declaration"
        );
    }

    /// Two keys never share an id, and no id is 0, which is the id of a sourced declaration: the
    /// router that holds this node as a client keeps one declaration for each id.
    #[test]
    fn two_keys_have_two_ids_and_none_is_zero() {
        let mut ids = DeclarationIds::default();
        let a = ids.declare(EntityKind::Subscriber, "demo/a".to_owned());
        let b = ids.declare(EntityKind::Subscriber, "demo/b".to_owned());
        let q = ids.declare(EntityKind::Queryable, "demo/a".to_owned());
        assert!(a != 0 && b != 0 && q != 0);
        assert!(a != b && a != q && b != q);
    }

    /// A peer of the pin's peer hat keeps a node's queryables by the id they were sent with and
    /// holds the first resource of an id it already has, so a peer node numbers what it sends
    /// north, as the client of a router does. A router's own faces and the faces south of a peer
    /// node are not of that kind.
    #[test]
    fn a_peer_node_and_a_client_node_number_what_they_send_north() {
        let zid = Zid::from_slice(&[7, 7, 7, 7]);
        let numbers = |node: &RouterForwarder, region: Region| {
            node.on_tables().tables.numbers_every_declaration_to(region)
        };
        let peer = RouterForwarder::peer(zid);
        assert!(numbers(&peer, NORTH_REGION));
        assert!(
            !numbers(&peer, CLIENTS_REGION),
            "the clients south of a peer node are told by the interest that asked"
        );
        let router = RouterForwarder::new(zid);
        assert!(
            !numbers(&router, NORTH_REGION),
            "a router's north keeps declarations by key"
        );
        let client = RouterForwarder::client(zid);
        assert!(numbers(&client, NORTH_REGION));
    }

    /// The planes a face is numbered for: a south peer's subscribers and queryables carry the id
    /// of the interest that asked, so only its tokens are numbered here.
    #[test]
    fn a_south_peer_is_numbered_for_tokens_alone() {
        assert!(Numbered::Tokens.covers(EntityKind::Token));
        assert!(!Numbered::Tokens.covers(EntityKind::Subscriber));
        assert!(!Numbered::Tokens.covers(EntityKind::Queryable));
        assert!(Numbered::Everything.covers(EntityKind::Queryable));
        assert!(!Numbered::Nothing.covers(EntityKind::Token));
    }
}
