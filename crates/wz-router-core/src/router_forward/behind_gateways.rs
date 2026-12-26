// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A new link of a peer node to a gateway is told what the node declares once every gateway the
//! node was linked to before has handled the list that names the new one
//! ([`handled_lists`](crate::handled_lists), which says why). Until then no declaration of an
//! entity leaves for it ([`OnTables::held_from`]), and once it goes on it is told all the node then
//! holds, as a face that comes up is.
//!
//! What is asked and answered is each face's own ([`BehindGateways`]), and changed under the hold
//! that writes the tables, where a face registers, a Declare is taken in and a face leaves.

use super::*;
use crate::handled_lists::{HandledLists, HANDLED_WITHIN_MS};

/// What the node waits for of a face that is a gateway, and by when.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct BehindGateways {
    lists: HandledLists,
    /// When what the face waits for is waited for no longer, as the engine's clock reads.
    until_us: u64,
}

impl<F: FaceIo, L: RouterEngine, C: TablesHold<Tables<F, L>>> FaceRouter<F, L, C> {
    /// Have the face `id` taken over wait for the other gateways as its session had it wait
    /// ([`HeldByPeer::waits`]): called once every face is taken over, and before the router is told
    /// anything to declare.
    pub fn wait_for_gateways(&self, id: FaceId) {
        self.on_tables_mut().wait_for_gateways(id);
    }
}

impl<
        T: std::ops::Deref<Target = Tables<F, L>>,
        F: FaceIo,
        L: RouterEngine,
        C: TablesHold<Tables<F, L>>,
    > OnTables<'_, T, F, L, C>
{
    /// The faces north of the node, with what it waits for of each.
    fn behind_gateways(&self) -> Vec<(FaceId, BehindGateways)> {
        self.tables
            .faces
            .of_tier(NORTH_REGION)
            .map(|(id, state)| {
                (
                    id,
                    L::with(&state.runtime.behind_gateways, |behind| *behind),
                )
            })
            .collect()
    }

    /// Keep `behind` of the face `id`.
    fn set_behind(&self, id: FaceId, behind: BehindGateways) {
        if let Some(state) = self.tables.faces.get(&id) {
            L::with(&state.runtime.behind_gateways, |kept| *kept = behind);
        }
    }

    /// The link of the face `id` has come up, and the other faces were told of it: where it reaches
    /// a gateway of a peer node beside the ones the node is linked to, ask each of those whether it
    /// has handled the list, and have the new face wait for the answers. Whether it waits.
    pub(super) fn wait_for_gateways(&self, id: FaceId) -> bool
    where
        T: std::ops::DerefMut,
    {
        if !self.tables.face_based(NORTH_REGION) || !self.tables.exchanges_topology(NORTH_REGION) {
            return false;
        }
        let gateways = self.gateway_faces();
        if !gateways.contains(&id) {
            return false;
        }
        let node = |id: &FaceId| self.tables.faces.get(id).and_then(|s| s.runtime.peer_zid);
        let new = node(&id);
        let older: Vec<FaceId> = gateways
            .iter()
            .copied()
            .filter(|other| *other != id && node(other) != new)
            .collect();
        if older.is_empty() {
            return false;
        }
        let kept = self.behind_gateways();
        let link = HandledLists::next_link(kept.iter().map(|(_, behind)| behind.lists));
        let new = BehindGateways {
            lists: HandledLists::of_new(link),
            until_us: self.deadline_after(Duration::from_millis(HANDLED_WITHIN_MS)),
        };
        self.set_behind(id, new);
        for (other, mut behind) in kept.into_iter().filter(|(other, _)| older.contains(other)) {
            behind.lists.tell(link);
            let question = self.mint_interest_id();
            match wz_session_core::interest_build::build_interest_liveliness_get(
                question,
                0,
                Some(wz_session_core::wz_root::LINK_BARRIER_KEY),
            ) {
                Ok(interest) => {
                    behind.lists.ask(question);
                    self.send_one_to_face(other, NetworkMessage::Interest(interest));
                }
                Err(e) => {
                    behind.lists.give_up();
                    wz_session_core::diag_warn!(
                        "router forward: gateway {other:?} was not asked of its list: {e:?}"
                    );
                }
            }
            self.set_behind(other, behind);
        }
        true
    }

    /// Whether `msg`, for the face of `runtime`, declares or withdraws an entity while the face
    /// waits for the older gateways: it does not leave. The face holds nothing of the node, so a
    /// withdrawal has nothing to withdraw, and is told all that stands when it goes on. An answer to
    /// an interest of the face's own is not held.
    pub(super) fn held_from(&self, runtime: &FaceRuntime<F, L>, msg: &NetworkMessage) -> bool {
        let NetworkMessage::Declare(declare) = msg else {
            return false;
        };
        let entity = matches!(
            declare.body,
            DeclareOwnedVariant::CodecZenohDeclSubscriber(_)
                | DeclareOwnedVariant::CodecZenohUndeclSubscriber(_)
                | DeclareOwnedVariant::CodecZenohDeclQueryable(_)
                | DeclareOwnedVariant::CodecZenohUndeclQueryable(_)
                | DeclareOwnedVariant::CodecZenohDeclToken(_)
                | DeclareOwnedVariant::CodecZenohUndeclToken(_)
        );
        entity
            && declare.interest_id.as_option().is_none()
            && L::with(&runtime.behind_gateways, |behind| behind.lists.waits())
    }

    /// `declare`, which the face `id` sent: whether it is the answer to what the face was asked of
    /// its list, after which the faces that waited for it go on.
    pub(super) fn hear_handled(&mut self, id: FaceId, declare: &DeclareOwned) -> bool
    where
        T: std::ops::DerefMut,
    {
        let (DeclareOwnedVariant::CodecZenohDeclFinal(_), Some(&question)) =
            (&declare.body, declare.interest_id.as_option())
        else {
            return false;
        };
        let answers = self.tables.faces.get(&id).is_some_and(|state| {
            L::with(&state.runtime.behind_gateways, |behind| {
                behind.lists.answer(question)
            })
        });
        if answers {
            self.go_on_past_gateways();
        }
        answers
    }

    /// Whether a face has waited for the older gateways as long as it is to.
    pub(super) fn gateways_overdue(&self) -> bool {
        let now_us = self.now_us();
        let mut north = self.tables.faces.of_tier(NORTH_REGION);
        north.any(|(_, state)| {
            L::with(&state.runtime.behind_gateways, |behind| {
                behind.lists.waits() && behind.until_us <= now_us
            })
        })
    }

    /// Tell each face that waited for the older gateways, and waits for none now or has waited as
    /// long as it is to, what the node holds.
    pub(super) fn go_on_past_gateways(&mut self)
    where
        T: std::ops::DerefMut,
    {
        let kept = self.behind_gateways();
        let now_us = self.now_us();
        for (id, mut behind) in kept.iter().copied() {
            let mut others = kept.iter();
            if !behind.lists.waits()
                || (behind.until_us > now_us
                    && others.any(|(_, other)| behind.lists.waits_for(&other.lists)))
            {
                continue;
            }
            behind.lists.go_on();
            self.set_behind(id, behind);
            self.replay_declarations_to_new_face(id, NORTH_REGION);
        }
    }
}
