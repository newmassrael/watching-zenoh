// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer node hands what crosses its region over from the gateways it is linked to to a new one, in
//! the steps [`gateway_handover`](crate::gateway_handover) gives and says why.
//!
//! What a face was asked and told is its own ([`HandingOver`]), written under the hold that writes
//! the tables: where a face registers, a Declare is taken in and a face leaves. A route reads it with
//! the tables held for reading, and another thread may write it meanwhile. So a message is sent to
//! the older gateways first, and a face left out of its route is looked at once more after: where it
//! is left out still, no list was sent yet, and the older ones read the message before it; where it
//! is not, the message goes to it as well.

use super::*;
use crate::gateway_handover::Handover;
use crate::heard_again::{HeardAgain, HeardCell, HEARD};
use std::sync::atomic::{AtomicBool, Ordering};

/// The publications a peer node heard across its region, or sent there, of late ([`HeardAgain`]).
pub(super) struct HeardNorth<L: RouterLocks> {
    ring: L::Lock<HeardAgain<Vec<HeardCell>>>,
    /// Whether one can come by two links: the node is linked to a gateway and to another face north.
    /// Read without the ring's lock by every publication routed.
    listens: AtomicBool,
}

impl<L: RouterLocks> HeardNorth<L> {
    /// The ring of a node of the mode `node_mode`, whose cells are taken here once, and only for a peer:
    /// another node is no peer of a region with gateways.
    pub(super) fn of(node_mode: WhatAmI) -> Self {
        let cells = if node_mode == WhatAmI::Peer { HEARD } else { 0 };
        Self {
            ring: L::mutex(HeardAgain::over(vec![HeardCell::default(); cells])),
            listens: AtomicBool::new(false),
        }
    }
}

/// What the node keeps of a face in a handing over.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct HandingOver {
    handover: Handover,
    /// Whether the node declared more to the face since it asked it.
    declared: bool,
    /// Whether a list of the node's links was kept from the face, as one of them is to a new gateway
    /// that does not hold what the node declares yet.
    links_wait: bool,
}

/// A send to a gateway left out of the route of a put or a query while a send to an older one waited
/// for room: it is looked at again once that one was made ([`OnTables::left_out`]). A query's
/// branch to the gateway is open until then.
pub(super) struct PassedGateway {
    pub(super) gateway: FaceId,
    /// The other faces it went to.
    pub(super) beside: Vec<FaceId>,
    pub(super) msg: NetworkMessage,
    /// Held back from no face: the gateway was picked as one it goes to.
    pub(super) egress: Egress<'static>,
}

impl<F: FaceIo, L: RouterEngine, C: TablesHold<Tables<F, L>>> FaceRouter<F, L, C> {
    /// Ask each face taken over that its session was to ask still whether it holds what the node
    /// declares ([`HeldByPeer::handover`]): called once each was told all of it.
    pub fn ask_gateways(&self) {
        let mut on = self.on_tables_mut();
        for (id, _) in on.handing_over() {
            on.ask_gateway(id);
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
    /// The faces north of the node, with what is kept of each.
    fn handing_over(&self) -> Vec<(FaceId, HandingOver)> {
        self.tables
            .faces
            .of_tier(NORTH_REGION)
            .map(|(id, state)| (id, L::with(&state.runtime.handing_over, |kept| *kept)))
            .collect()
    }

    /// What is kept of the face `id`, written by `with`; nothing for a face that is gone.
    fn with_handing_over<R: Default>(
        &self,
        id: FaceId,
        with: impl FnOnce(&mut HandingOver) -> R,
    ) -> R {
        let state = self.tables.faces.get(&id);
        state.map_or_else(R::default, |state| {
            L::with(&state.runtime.handing_over, with)
        })
    }

    /// The face `id` is held from now on, and the faces are not told of it yet: where it is a gateway
    /// of a peer node beside the ones the node is linked to, their lists leave the node's links out
    /// until it answers ([`Self::ask_gateway`]). `before` is where a face taken over stood.
    pub(super) fn begin_handing_over(&self, id: FaceId, before: Option<Handover>) {
        if !self.tables.face_based(NORTH_REGION) || !self.tables.exchanges_topology(NORTH_REGION) {
            return;
        }
        let kept = self.handing_over();
        if !kept.iter().any(|(face, _)| *face == id) {
            return;
        }
        let gateways = self.gateway_faces();
        let node = |id: &FaceId| self.tables.faces.get(id).and_then(|s| s.runtime.peer_zid);
        let others = || kept.iter().filter(|(face, _)| *face != id);
        let next = || Handover::next_link(others().map(|(_, other)| other.handover));
        let handover = match before.filter(|before| before.link() != 0) {
            Some(before) => before,
            None if !gateways.contains(&id) => Handover::default(),
            // The session it is taken over from handed nothing over to it.
            None if before.is_some() => {
                let mut handover = Handover::of_new(next());
                handover.hold();
                handover
            }
            None => {
                let zid = node(&id);
                let same = others().find(|(face, other)| {
                    other.handover.link() != 0 && zid.is_some() && node(face) == zid
                });
                let mut handover = same.map_or_else(
                    || Handover::of_new(next()),
                    |(_, same)| {
                        let mut handover = same.handover;
                        handover.ask(0);
                        handover
                    },
                );
                if others().all(|(_, other)| other.handover.link() == 0) {
                    handover.hold();
                }
                handover
            }
        };
        // Single hop tells its links to a gateway alone.
        let every = self.north_net().gossip_multihop();
        let waits = others().any(|(_, other)| handover.waits_for(&other.handover));
        self.with_handing_over(id, |kept| {
            *kept = HandingOver {
                handover,
                declared: false,
                links_wait: waits && (every || handover.link() != 0),
            };
        });
        for (face, other) in others() {
            if (every || other.handover.link() != 0) && other.handover.waits_for(&handover) {
                self.with_handing_over(*face, |kept| kept.links_wait = true);
            }
        }
        self.listen_north();
    }

    /// The faces north came or went: whether a publication can come by two of them.
    pub(super) fn listen_north(&self) {
        let north = self.handing_over();
        let gateway = north.iter().any(|(_, kept)| kept.handover.link() != 0);
        let listens = gateway && north.len() > 1;
        self.fwd.heard.listens.store(listens, Ordering::Relaxed);
    }

    /// Whether `push` of the key `keyexpr`, which the face `id` sent, came by another face first. One
    /// that did not is known from now on.
    pub(super) fn heard_again(&self, id: FaceId, keyexpr: &str, push: RoutedPush<'_, '_>) -> bool {
        if !self.fwd.heard.listens.load(Ordering::Relaxed) {
            return false;
        }
        push.name().is_some_and(|name| {
            L::with(&self.fwd.heard.ring, |ring| {
                ring.again(id.0, keyexpr, push.is_put(), name)
            })
        })
    }

    /// `push` of the key `keyexpr`, stamped, which the node's own session sends: known when a gateway
    /// carries it back.
    pub(super) fn keep_own_push(&self, keyexpr: &str, push: &PushOwned) {
        let _ = self.heard_again(LOCAL_FACE, keyexpr, RoutedPush::Held(push));
    }

    /// Whether the lists the face `id` is told leave the node's links out.
    pub(super) fn links_wait(&self, id: FaceId) -> bool {
        self.with_handing_over(id, |kept| kept.links_wait)
    }

    /// Ask the face `id`, which was told all the node declares, whether it holds it, where it is to be
    /// asked.
    pub(super) fn ask_gateway(&mut self, id: FaceId)
    where
        T: std::ops::DerefMut,
    {
        if !self.with_handing_over(id, |kept| kept.handover.owes_question()) {
            return;
        }
        let question = self.mint_interest_id();
        match wz_session_core::interest_build::build_interest_liveliness_get(
            question,
            0,
            Some(wz_session_core::wz_root::LINK_BARRIER_KEY),
        ) {
            Ok(interest) => {
                self.with_handing_over(id, |kept| {
                    kept.handover.ask(question);
                    kept.declared = false;
                });
                self.send_one_to_face(id, NetworkMessage::Interest(interest));
            }
            Err(e) => {
                wz_session_core::diag_warn!(
                    "router forward: gateway {id:?} was not asked what it holds: {e:?}"
                );
                self.with_handing_over(id, |kept| kept.handover.hold());
                self.tell_links_that_waited();
            }
        }
    }

    /// `msg` leaves for the face of `runtime`: a declaration behind the question the face was asked is
    /// one its answer does not speak of. One that withdraws an entity leaves nothing the face is to
    /// hold.
    pub(super) fn declares_behind_question(
        &self,
        runtime: &FaceRuntime<F, L>,
        msg: &NetworkMessage,
    ) {
        let NetworkMessage::Declare(declare) = msg else {
            return;
        };
        if matches!(
            declare.body,
            DeclareOwnedVariant::CodecZenohDeclSubscriber(_)
                | DeclareOwnedVariant::CodecZenohDeclQueryable(_)
                | DeclareOwnedVariant::CodecZenohDeclToken(_)
        ) {
            L::with(&runtime.handing_over, |kept| kept.declared = true);
        }
    }

    /// `declare`, which the face `id` sent: whether it is the answer to what the face was asked, after
    /// which the older gateways are told of it, or it is asked again.
    pub(super) fn hear_answer(&mut self, id: FaceId, declare: &DeclareOwned) -> bool
    where
        T: std::ops::DerefMut,
    {
        let (DeclareOwnedVariant::CodecZenohDeclFinal(_), Some(&question)) =
            (&declare.body, declare.interest_id.as_option())
        else {
            return false;
        };
        let answers =
            self.with_handing_over(id, |kept| kept.handover.answer(question, kept.declared));
        if answers {
            self.ask_gateway(id);
            self.tell_links_that_waited();
        }
        answers
    }

    /// Tell each face a list of the node's links was kept from, and that waits for no gateway now,
    /// what they are.
    pub(super) fn tell_links_that_waited(&mut self)
    where
        T: std::ops::DerefMut,
    {
        let kept = self.handing_over();
        let waits = |mine: &HandingOver| {
            let mut others = kept.iter();
            others.any(|(_, other)| mine.handover.waits_for(&other.handover))
        };
        let told: Vec<FaceId> = kept
            .iter()
            .filter(|(_, mine)| mine.links_wait && !waits(mine))
            .map(|(id, _)| *id)
            .collect();
        if told.is_empty() {
            return;
        }
        // A list that left the links out may have had the number the node's entry has: one that names
        // them under it would be read as nothing new.
        let net = self.tables.mesh_mut(NORTH_REGION).net_mut();
        net.renumber();
        let list = net
            .build_self_links_delta()
            .and_then(|list| build_linkstate_oam_owned(&list));
        let newest = kept.iter().map(|(_, other)| other.handover.link()).max();
        for id in told {
            // Before the list: what is routed from here on goes to the new gateway as well.
            self.with_handing_over(id, |kept| {
                kept.links_wait = false;
                kept.handover.tell(newest.unwrap_or(0));
            });
            match &list {
                Ok(oam) => self.send_links_behind_data(id, NetworkMessage::Oam(oam.clone())),
                Err(e) => wz_session_core::diag_warn!(
                    "router forward: face {id:?} was not told the node's links: {e:?}"
                ),
            }
        }
    }

    /// Whether what goes to the faces `goes` takes is not to go to the face `id` of them, a gateway, as
    /// an older one of them was not told of it ([`Handover::left_out`]).
    pub(super) fn left_out(&self, id: FaceId, goes: impl Fn(FaceId, Option<Zid>) -> bool) -> bool {
        let mine = self.with_handing_over(id, |kept| kept.handover);
        // The first gateway is newer than none.
        if mine.link() <= 1 {
            return false;
        }
        let mut faces = self.tables.faces.of_tier(NORTH_REGION);
        faces.any(|(other, state)| {
            let older = L::with(&state.runtime.handing_over, |kept| kept.handover);
            mine.left_out(&older) && goes(other, state.runtime.peer_zid)
        })
    }

    /// Send `left`, whose gateway was left out as its put or query was routed, where it is not now. A
    /// query's branch to one that is still goes with nothing told: the older gateways carry the
    /// query past it.
    pub(super) fn look_at_left_out(&self, left: PassedGateway) {
        let PassedGateway {
            gateway,
            beside,
            msg,
            egress,
        } = left;
        if self.left_out(gateway, |id, _| beside.contains(&id)) {
            if let Some(branch) = Branch::of(gateway, &msg) {
                self.let_go_unsent(branch, false);
            }
            return;
        }
        if let Some(state) = self.tables.faces.get(&gateway) {
            self.egress_to_face(
                gateway,
                state,
                msg,
                egress.reliable,
                egress.express,
                egress.priority,
                None,
            );
        }
    }
}
