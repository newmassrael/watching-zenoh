// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session becomes a node as its first link to a remote south of it comes up
//! (`CoopConfig::node_at_south`, `docs/design/node-on-first-client.md`).
//!
//! The router is made beside the session as it runs, and set in one hold of the session's lock
//! ([`Session::make_node`]). The faces' read slots are held from before the first hold to the last
//! face's settling, so nothing a peer sends is read by a session that speaks for itself no more
//! nor by a router that does not know the face yet:
//!
//! - in the first hold the session stops telling its faces' peers what it declares
//!   (`EngineHalf::hushed`), and what each was told and declared is read;
//! - with the session let go of, the router no other thread knows takes the faces over from that:
//!   its tables are never taken under the session's lock by a router that is known, and a face it
//!   holds is told what the others declared through its send place, which ranks before that lock;
//! - in the second hold what the program did since is read, what the session has out is moved to
//!   the router, and the router is set. A put, a get or a declaration is decided under that lock,
//!   so each is the session's whole or the router's whole.
//!
//! What stands for a link of the session (`answered`) stands on through this, as the link does: which
//! faces a put of the session's goes to is asked of the one rule whoever sends it
//! (`Session::goes_to`).
//!
//! The link that has the session become a node is not read until then
//! ([`Session::hold_first_south`]): what its peer sends is for the router to forward.

use super::*;

use wz_router_core::router_forward::HandedFace;
use wz_session_core::policy::DeclareQosExt;

#[cfg(feature = "query")]
use wz_router_core::router_forward::AskedBefore;
#[cfg(feature = "query")]
use wz_session_core::get_legs::{LegColumn, LegOwes};
#[cfg(feature = "query")]
use wz_session_core::session_tables::{GetFate, LegSettle, PendingGetHandle};

/// How long the session's reader waits, in microseconds, to ask again for the read slot of a face
/// another read steps still as the session is to become a node.
const ASK_AGAIN_US: u64 = 1_000;

/// A face whose link is up as the router is made, with what the session hands over of it.
type TakenFace<'s, L, C, Abi> = (&'s direct::DirectFace<L, C, Abi>, HandedFace);

/// What making the session's router left to tell the program, once the faces' read slots are let
/// go of (`Session::tell_becoming`).
pub(super) struct Became {
    /// Whether a matching listener's verdict moved.
    matching: bool,
    /// The gets that ended.
    gets: Option<EndedGets>,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Have `face`, whose link the look brought up or lost, wait unread where it is the link that
    /// has the session become a node (`CoopConfig::node_at_south`), and the session's own entry
    /// make the router at once (`Self::become_node`); read it again where its link is gone. Under
    /// the hold that saw the link up. Nothing once the router is made.
    pub(in crate::engine) fn hold_first_south(
        &self,
        core: &mut EngineState<L, C, Abi>,
        face: &direct::DirectFace<L, C, Abi>,
        up: bool,
        now_us: u64,
    ) {
        if self.router.get().is_some() {
            return;
        }
        if up && Self::holds_south(core, face) {
            self.gate(face);
            core.engine.router_tick_us = now_us;
        } else {
            self.ungate(face);
        }
    }

    /// Whether `face`'s link reaches a remote the session, were it a node, places south of it, and
    /// has the session become one.
    fn holds_south(core: &EngineState<L, C, Abi>, face: &direct::DirectFace<L, C, Abi>) -> bool {
        core.engine.config.node_at_south.is_some()
            && core.faces.face(face.row()).is_some_and(|place| {
                place
                    .facts
                    .get()
                    .is_some_and(|facts| facts.south_of(core.engine.config.whatami))
            })
    }

    /// Make the session a node where a link of it reaches a remote south of it still: owed the
    /// session's own entry by `Self::hold_first_south`, called in the reader's seat with nothing
    /// of the session held. A face another read steps is asked for again a while later, as that
    /// read may be in a callback of the program's, and so is a session that keeps records behind
    /// Requests (`Self::want_room`).
    pub(in crate::engine) fn become_node(&self) {
        let made = self.with_faces_lent(false, |faces| {
            let stands = {
                let mut held = self.live()?;
                let core = &mut held.0;
                let stands = faces
                    .iter()
                    .any(|face| Self::link_up(core, face) && Self::holds_south(core, face));
                if !stands {
                    core.engine.router_tick_us = u64::MAX;
                }
                stands
            };
            // What the links brought before the router reads them is the session's to take, and what it
            // declares the router's to be handed with the rest: a line that keeps any hands it first.
            #[cfg(wz_owes_answers)]
            let stands = stands && !self.want_room();
            stands.then(|| self.make_node(faces)).flatten()
        });
        match made {
            Some(became) => self.tell_becoming(became),
            None => {
                if let Some(mut held) = self.live() {
                    let now_us = held.0.now_us();
                    held.0.engine.router_tick_us = now_us.saturating_add(ASK_AGAIN_US);
                }
            }
        }
    }

    /// Make the session's router over `faces`, every face the session's reads turn, their read slots
    /// held (the module's own account says in what steps), called in the reader's seat, where alone
    /// a router is made. `None` where the session is closed: it is never stepped again and holds no
    /// face a router could route.
    pub(super) fn make_node(
        &self,
        faces: &direct::FewFaces<&direct::DirectFace<L, C, Abi>>,
    ) -> Option<Became> {
        let zid = wz_routing_graph::Zid::from_slice(&wz_capi_port::SessionApi::zid(self));
        let mut taken = direct::FewFaces::default();
        let role;
        #[cfg(feature = "gossip")]
        let mut lists_told = 0;
        {
            let mut held = self.live()?;
            let core = &mut held.0;
            role = match core.engine.role_ahead.take() {
                Some(made) => made,
                None => self.role_of(&core.engine, zid),
            };
            core.engine.hushed = true;
            // The router tells each face its own list as it takes it.
            #[cfg(feature = "gossip")]
            if let Some(gossip) = core.engine.gossip.as_mut() {
                gossip.forget_lists();
                lists_told = gossip.own_number();
            }
            for &face in faces.iter() {
                if Self::joins_a_face(face) || !Self::link_up(core, face) {
                    continue;
                }
                let said = core.faces.face(face.row()).map(|place| {
                    let peer = &place.row.peer;
                    peer.say_again(DeclareQosExt::Stamped)
                });
                let handed = HandedFace {
                    id: Self::router_face_id(face),
                    held: core.held_by_peer(face.row()),
                    said: said.unwrap_or_default(),
                };
                taken.push((face, handed));
            }
        }
        #[cfg(feature = "gossip")]
        role.router.number_lists_after(lists_told);
        self.hand_faces_over(&role, faces, &mut taken);
        let became = self.set_router(role, &taken)?;
        self.host_session_entities();
        if let Some(role) = self.router.get() {
            for (_, handed) in taken.iter() {
                role.router.settle(handed.id, &handed.held);
            }
            role.router.ask_gateways();
        }
        Some(became)
    }

    /// Whether `face`'s link joined another row's face.
    fn joins_a_face(face: &direct::DirectFace<L, C, Abi>) -> bool {
        #[cfg(wz_face_joins)]
        {
            face.joined_face().is_some()
        }
        #[cfg(not(wz_face_joins))]
        {
            let _ = face;
            false
        }
    }

    /// Have the router of `role`, which no other thread knows, hold each face of `taken` from what
    /// its peer holds of the session, then what the peers declared, and then each of `faces` whose
    /// link joined one of them. What the peers declared comes after every face is held with what its
    /// peer was told, as the router tells the other faces of it. A face the router refuses is taken
    /// out of `taken`.
    fn hand_faces_over(
        &self,
        role: &RouterRole<L, C, Abi>,
        faces: &direct::FewFaces<&direct::DirectFace<L, C, Abi>>,
        taken: &mut direct::FewFaces<TakenFace<'_, L, C, Abi>>,
    ) {
        let router = &*role.router;
        self.advertise_ports(role);
        taken.retain(|(face, handed)| {
            let held = CoopFace::of(face);
            if Self::refused_by(router, handed.id, &held) {
                return false;
            }
            #[cfg(wz_router_resource_snapshot)]
            face.forget_reading();
            router.take_over(handed.id, &held, handed.held.handover);
            router.go_on_from(handed.id, &handed.held);
            true
        });
        for (face, handed) in taken.iter() {
            RouterInbound::adopt(router, handed.id, &handed.said);
            face.routed().store(true, Ordering::Relaxed);
        }
        #[cfg(wz_face_joins)]
        for &face in faces.iter() {
            if Self::joins_a_face(face) {
                self.hold_joined_in_router(router, face);
            }
        }
        #[cfg(not(wz_face_joins))]
        let _ = faces;
    }

    /// Set the router of `role`, which holds `taken`, as the session's, in the one hold of the
    /// session's lock from which it speaks for the session. The router's tables are taken under it
    /// here alone: no other thread knows the router yet, so none is waited for.
    fn set_router(
        &self,
        role: RouterRole<L, C, Abi>,
        taken: &direct::FewFaces<TakenFace<'_, L, C, Abi>>,
    ) -> Option<Became> {
        let mut held = self.live()?;
        let core = &mut held.0;
        #[cfg(feature = "query")]
        Self::move_gets(core, &role, taken);
        // A filter reads what the router declares from here, which the first turn would answer.
        role.matches
            .answers
            .keep(role.match_answers(Self::filter_keys(core)));
        // Before what the faces told is let go of, which it reads.
        #[cfg(feature = "liveliness")]
        Self::count_standing_tokens(
            &role,
            &core.app,
            &core.faces,
            &LentKeys::from(core.keys),
            #[cfg(feature = "liveliness-to-self")]
            core.engine.config.liveliness_to_self.is_some(),
        );
        for (face, _) in taken.iter() {
            let at = face.row();
            if let Some(place) = core.faces.face_mut(at) {
                place.row.peer.forget_said();
            }
            let tables = tables_mut(&mut core.app);
            tables.forget_told(at);
            #[cfg(not(wz_told_at_once))]
            tables.owes_nothing(at);
        }
        core.quiet_replays();
        core.engine.routed_matches = Some(Arc::clone(&role.matches));
        core.engine.hushed = false;
        // The first tick is due at once: the session's next turn of its own entry takes it.
        core.engine.router_tick_us = 0;
        // Nothing the session owed holds back the sends the router makes from here.
        #[cfg(not(wz_told_at_once))]
        let _ = self.note_owing(core);
        let set = self.router.set(role).is_ok();
        debug_assert!(set, "a router is made in the reader's seat alone");
        // A link that came up since the faces were read is the router's to take as any new one is.
        let now_us = core.now_us();
        for face in self.turned() {
            if Self::link_up(core, face) && !face.routed().load(Ordering::Relaxed) {
                self.arm_life(face, now_us);
            }
        }
        core.matching.wrote();
        Some(Became {
            matching: self.matching_moved(core),
            gets: self.ended_gets(core),
        })
    }

    /// Move each get the session has out on `taken` to the router of `role`: the faces' legs of it
    /// are the one leg on the router from here, which its peers answer through (`Self::hand_routed`).
    /// A get whose row has no room for that leg keeps its own, and ends by its deadline.
    #[cfg(feature = "query")]
    fn move_gets(
        core: &mut EngineState<L, C, Abi>,
        role: &RouterRole<L, C, Abi>,
        taken: &direct::FewFaces<TakenFace<'_, L, C, Abi>>,
    ) {
        let now_us = core.now_us();
        #[cfg(wz_asks_again)]
        let full = tables_mut(&mut core.app).unasked_links();
        let out: Vec<(PendingGetHandle, u64, Vec<usize>)> = tables(&core.app)
            .kept_pending_get_rows()
            .filter(|(_, row)| row.fate() == GetFate::Standing)
            .map(|(get, row)| {
                let owing = taken
                    .iter()
                    .map(|(face, _)| face.row())
                    .filter(|&at| row.owed().owes(at));
                // A leg a column's get waits to ask was asked of nobody the router could wait for.
                #[cfg(wz_asks_again)]
                let owing = owing.filter(|&at| !(row.waits_for_room() && full.owes(at)));
                (get, row.deadline(), owing.collect())
            })
            .collect();
        for (get, until, owing) in out {
            let tables = tables_mut(&mut core.app);
            if owing.is_empty() || !tables.owe_leg(get, registry::ROUTER_PLACE, LegOwes::Final) {
                continue;
            }
            for &at in &owing {
                let _ = tables.settle_leg(get, LegSettle::Moved { at });
            }
            let left = Duration::from_micros(until.saturating_sub(now_us));
            let faces: Vec<_> = owing.iter().map(|&at| RouterFaceId(at as u64)).collect();
            #[cfg(feature = "liveliness-get")]
            if let Some(id) = tables.snapshot_interest(get) {
                let id = u64::from(id);
                role.local.interests_after(id);
                role.local.tokens().ask(id, get, Vec::new());
                role.router.take_over_interest(id, left, &faces);
                continue;
            }
            role.router.take_over_query(&AskedBefore {
                rid: tables
                    .request_carried(get)
                    .unwrap_or_else(|| wz_session_core::session_tables::request_of(get)),
                left,
                faces,
            });
        }
    }

    /// Tell the program what the router's making came to, with nothing of the session held.
    pub(super) fn tell_becoming(&self, became: Option<Became>) {
        if let Some(became) = became {
            self.tell_matching(became.matching);
            self.end_gets(became.gets);
        }
    }
}
