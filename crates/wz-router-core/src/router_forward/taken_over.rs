// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A face the router takes over from the node's session (`docs/design/node-on-first-client.md`,
//! section 7): a session that becomes a node while links stand told their peers what it declared,
//! asked them its interests and its queries, and numbered all of it. The peer said nothing wrong
//! and hears nothing of the change, so the router goes on from what the session told:
//!
//! - what the peer was told is not told to it again. The first declaration the router makes of a
//!   key the peer holds is not sent, and its withdrawal names the ids the session told it under
//!   (`declaration_ids`);
//! - what the peer holds and the node declares no more, its retraction owed as the router was made,
//!   is withdrawn once the node's entities are hosted ([`FaceRouter::settle`]);
//! - an interest the session asked of a router is the router's to ask, under an id of its own, so
//!   the session's ends;
//! - a query or a liveliness get the session has out is answered to the session still, through its
//!   local face ([`FaceRouter::take_over_query`], `FaceRouter::take_over_interest`), and none the
//!   router sends takes its number.
//!
//! The order is the caller's: the face is taken over ([`FaceRouter::take_over`]), the router goes
//! on from what its peer was told ([`FaceRouter::go_on_from`]) under the one hold in which the
//! session tells it no more, the node's entities are hosted, and then the face is settled.

use super::*;
use crate::router_inbound::RouterInbound as _;
use wz_session_core::wire_id::RequestId;

/// A declaration the peer of a face taken over was told of the node before the router held the
/// face.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToldBefore {
    /// The kind of entity it is of.
    pub kind: EntityKind,
    /// Whether it is a queryable that answers for the whole of its key.
    pub complete: bool,
    /// The id it was declared under.
    pub id: u64,
    /// Its key, whole; `None` for one the node declares no more, whose end the peer is owed.
    pub keyexpr: Option<String>,
}

/// What the peer of a face taken over holds of the node, as the node's session told it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeldByPeer {
    /// The entities it was told and not told the end of, those that went since among them.
    pub declared: Vec<ToldBefore>,
    /// The ids of the interests it was asked and not told the end of.
    pub asked: Vec<u64>,
    /// Whether it was told the end of the node's initial declarations, or is owed none.
    pub ended: bool,
    /// Whether it is a gateway that was told nothing yet, as the older ones have not handled the
    /// list that names it ([`FaceRouter::wait_for_gateways`]).
    pub waits: bool,
    /// The id of the interest that asked it last whether it had handled its list, 0 for none: the
    /// router gives it to none of its own.
    pub question: u64,
}

/// A face of the node's session as the session hands it over: what stands between the two ends of its
/// link as the router is made.
#[derive(Clone, Debug)]
pub struct HandedFace {
    /// The id the router holds it by.
    pub id: FaceId,
    /// What its peer holds of the node ([`FaceRouter::go_on_from`]).
    pub held: HeldByPeer,
    /// What its peer declared and asked of the node
    /// ([`adopt`](crate::router_inbound::RouterInbound::adopt)).
    pub said: Vec<NetworkMessage>,
}

/// A query the node's session has out on faces taken over ([`FaceRouter::take_over_query`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskedBefore {
    /// Its number, the session's own, by which every face was sent it.
    pub rid: RequestId,
    /// How long the session waits for its end still.
    pub left: Duration,
    /// The faces that owe its end.
    pub faces: Vec<FaceId>,
}

/// How a face comes to the router.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Coming {
    /// Its link came up: its peer is told what the node holds and the end of it.
    New,
    /// Its link was up before the router was made ([`FaceRouter::take_over`]).
    TakenOver,
}

/// `message`, the withdrawal of an entity, as the withdrawal of `id` in its place. `None` for a
/// message that withdraws no entity.
pub(super) fn withdrawal_under(message: &NetworkMessage, id: u64) -> Option<NetworkMessage> {
    let NetworkMessage::Declare(declare) = message else {
        return None;
    };
    let mut declare = declare.clone();
    match &mut declare.body {
        DeclareOwnedVariant::CodecZenohUndeclSubscriber(gone) => gone.id = id,
        DeclareOwnedVariant::CodecZenohUndeclQueryable(gone) => gone.id = id,
        DeclareOwnedVariant::CodecZenohUndeclToken(gone) => gone.id = id,
        _ => return None,
    }
    Some(NetworkMessage::Declare(declare))
}

impl<F: FaceIo, L: RouterEngine, C: TablesHold<Tables<F, L>>> FaceRouter<F, L, C> {
    /// Hold the face `id`, whose link was up before this router was made, from now on:
    /// [`register`](crate::router_inbound::RouterInbound::register) of a face whose peer was told
    /// of the node by its session, so it is told nothing of the end of the node's initial
    /// declarations, which is left to [`Self::settle`]. What its peer declared is handed over after
    /// it ([`adopt`](crate::router_inbound::RouterInbound::adopt)). Called before the router hosts
    /// anything of the node.
    pub fn take_over(&self, id: FaceId, face: &F) {
        self.enrol(id, face, Coming::TakenOver);
    }

    /// Go on, on the face `id` taken over, from `held`, what its peer holds of the node: called
    /// where nothing more is told it by the session, and before the node's entities are hosted.
    /// Sends nothing.
    pub fn go_on_from(&self, id: FaceId, held: &HeldByPeer) {
        let asked = held.asked.iter().copied().max().unwrap_or(0);
        let asked = asked.max(held.question);
        self.interest_ids
            .fetch_max(asked, std::sync::atomic::Ordering::Relaxed);
        self.on_tables().take_told(id, held);
    }

    /// The lists this router floods of its node are numbered after `last`, the number of the last
    /// one the node's session told: a neighbour takes no list numbered before one it holds. Called
    /// before the first face is held.
    pub fn number_lists_after(&self, last: u64) {
        let mut on = self.on_tables_mut();
        for (_, hat) in on.tables.hats.iter_mut() {
            if let Some(hat) = hat.mesh_mut() {
                hat.net_mut().number_after(last);
            }
        }
    }

    /// Hold the query `asked` the node's session has out, as one the session asked this router:
    /// what the faces that owe its end answer reaches the session's local face, and its end once
    /// each ended it or the wait is over. No query sent on them later takes its number. Called once
    /// those faces are taken over, and before the router sends any query.
    pub fn take_over_query(&self, asked: &AskedBefore) {
        let on = self.on_tables();
        let deadline = on.tick_at(on.deadline_after(asked.left));
        let to = QueryReturn {
            face: LOCAL_FACE,
            rid: asked.rid,
            qos: wz_session_core::sample::QosLevel::DEFAULT,
        };
        L::with(&self.pending, |pending| {
            pending.take_over(to, deadline, &asked.faces);
        });
    }

    /// Hold the interest `id` the node's session has out on `faces` for the tokens alive now, as one
    /// the session asked this router under `id` ([`OnTables::ask_routers_current_tokens`]): each
    /// token those faces answer it with reaches the session's local face, and its end once each
    /// ended it or `left` is over. No interest the router asks later takes its id. Called once those
    /// faces are taken over.
    #[cfg(feature = "routing-interest-pending-gc")]
    pub fn take_over_interest(&self, id: u64, left: Duration, faces: &[FaceId]) {
        self.interest_ids
            .fetch_max(id, std::sync::atomic::Ordering::Relaxed);
        self.on_tables().hold_asked(id, left, faces);
    }

    /// Settle the face `id` with what its peer held of the node as it was taken over, now that
    /// the node's entities are hosted: what the node declares no more is withdrawn, the interests
    /// its session asked end, the router having asked its own, and the end of the initial
    /// declarations is told where it was owed.
    pub fn settle(&self, id: FaceId, held: &HeldByPeer) {
        self.on_tables().settle(id, held);
    }

    /// [`register`](crate::router_inbound::RouterInbound::register) of the face `id`, which comes
    /// as `coming` says.
    pub(super) fn enrol(&self, id: FaceId, face: &F, coming: Coming) {
        let mut on = self.on_tables_mut();
        // The accept loop mints every id once (`FaceId::mint`), so a face still held under this one
        // is gone, and leaves as any face does: its seat is no other's while a route names it.
        while on.tables.faces.contains_key(&id) {
            drop(on);
            self.deregister(id);
            on = self.on_tables_mut();
        }
        let moved_graph = on.register(id, face, coming);
        // A face that joined may be a gateway of a region, which moves what is advertised. It can
        // be one only through the link it adds to a mesh's graph, the filter's one input a face
        // moves (`GatewayView` reads the graphs, and every holder's change of what it holds is
        // propagated where it is made): a face that added none, a client's, is not reconciled
        // for, so its coming costs no walk of every token held.
        #[cfg(feature = "routing-token-tables")]
        if moved_graph {
            on.reconcile_token_advertisements();
        }
        #[cfg(not(feature = "routing-token-tables"))]
        let _ = moved_graph;
    }
}

impl<
        T: std::ops::Deref<Target = Tables<F, L>>,
        F: FaceIo,
        L: RouterEngine,
        C: TablesHold<Tables<F, L>>,
    > OnTables<'_, T, F, L, C>
{
    /// Keep on the face `id` the ids its peer was told the node's entities under.
    fn take_told(&self, id: FaceId, held: &HeldByPeer) {
        if let Some(state) = self.tables.faces.get(&id) {
            L::with(&state.runtime.declaration_ids, |ids| {
                ids.told_before(&held.declared);
            });
        }
    }

    /// [`FaceRouter::settle`] on the tables.
    fn settle(&self, id: FaceId, held: &HeldByPeer) {
        let Some((tier, gone)) = self.tables.faces.get(&id).map(|state| {
            let gone = L::with(&state.runtime.declaration_ids, |ids| ids.unclaimed());
            (state.runtime.tier, gone)
        }) else {
            return;
        };
        let form = self.declare_form();
        let went = held.declared.iter().filter(|told| told.keyexpr.is_none());
        for ToldBefore {
            kind,
            id: of,
            keyexpr,
            ..
        } in went.cloned().chain(gone)
        {
            let withdrawal = match kind {
                EntityKind::Subscriber => {
                    LentDeclaration::UndeclareSubscriber { id: of, key: None }
                }
                EntityKind::Queryable => LentDeclaration::UndeclareQueryable { id: of, key: None },
                EntityKind::Token => LentDeclaration::UndeclareToken { id: of, key: None },
            };
            if let Some(message) = keyless_declaration(form, &withdrawal) {
                match keyexpr {
                    Some(keyexpr) => self.send_one_to_face_about(id, message, &keyexpr),
                    None => self.send_one_to_face(id, message),
                }
            }
        }
        for asked in &held.asked {
            self.send_one_to_face(
                id,
                NetworkMessage::Interest(
                    wz_session_core::interest_build::build_interest_final_propagated(*asked),
                ),
            );
        }
        if !held.ended {
            self.end_initial_declarations(id, tier);
        }
    }
}
