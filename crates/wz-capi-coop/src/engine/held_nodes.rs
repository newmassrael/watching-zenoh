// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The faces of a session as a lifecycle verb names them (`crate::lifecycle`): by the node a link
//! of theirs reaches, or last reached. An endpoint the session dials is the node it reached
//! (`docs/session-lifecycle-intent.md`, D6), which the life of its face keeps past the link
//! (`UnicastLink::last_node`), so a close holds back what would dial the node again and a status
//! says how it stands.
//!
//! Each is called with nothing of the session held.

use alloc::string::String;
use alloc::vec::Vec;

use wz_runtime_coop::faces::FacePlaces;
use wz_session_core::link_life::LinkRole;
use wz_session_core::locator_directory::DirectoryZid;
use wz_session_core::peer_connection::PeerConnectionState;

use super::registry::FaceId;
use super::{ClockSource, CoopLinks, EngineCallbacks, Session};

/// Whether `role` is of a face the session dials to an endpoint of its own.
fn dials_an_endpoint(role: LinkRole) -> bool {
    matches!(role, LinkRole::Dial | LinkRole::Added { .. })
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Hold no more, for the node `node`, each endpoint of the session's own whose link reaches it
    /// or last reached it, and each face of `faces`: none is dialled again, and what is under way
    /// of it is let go of (`UnicastLink::withdraw`). A link that is up stands.
    pub(crate) fn withdraw_node(&self, node: &DirectoryZid, faces: &[FaceId]) {
        let mut withdrawn = Vec::new();
        {
            let Some(mut live) = self.live() else {
                return;
            };
            for (at, place) in live.0.faces.placed_mut() {
                let own =
                    dials_an_endpoint(place.life.role()) && place.life.last_node() == Some(node);
                if own || faces.contains(&place.id) {
                    place.life.withdraw();
                    withdrawn.push(at);
                }
            }
        }
        self.look_at(&withdrawn);
    }

    /// Each endpoint of the session's own whose link reaches the node `node`, or last reached it,
    /// as the session names it, and where its link stands.
    pub(crate) fn endpoints_of(&self, node: &DirectoryZid) -> Vec<(String, PeerConnectionState)> {
        let Some(live) = self.live() else {
            return Vec::new();
        };
        let core = &live.0;
        core.faces
            .placed()
            .filter(|(_, place)| {
                dials_an_endpoint(place.life.role()) && place.life.last_node() == Some(node)
            })
            .map(|(_, place)| {
                let endpoints = &core.engine.transport.endpoints;
                (
                    endpoints.dial_text(place.life.endpoint_row()).into(),
                    place.life.connection_state(),
                )
            })
            .collect()
    }
}

#[cfg(feature = "router")]
pub(super) use by_zid::OtherNodes;

/// A router's faces as the peers it holds by their zid are held by (`wz_session_core::held_peers`).
#[cfg(feature = "router")]
mod by_zid {
    use super::*;
    use crate::arena::MAX_FACE_SETS;
    use crate::engine::{link_times, FaceRec, OpenError, UpFacts};
    use wz_routing_graph::Zid;
    use wz_session_core::credential_identity::zid_from_wire;
    use wz_session_core::held_peers::{HeldDialStands, NotDialled, PeerHost};
    use wz_session_core::link_life::LinkPhase;
    use wz_session_core::transport_refusal::Refusal;

    /// The faces dialled for a node that another one answered, the latest of them: a face goes with
    /// its link, so who answered is kept here for whoever asked for the dial. As many as the
    /// session holds faces at once.
    pub(in crate::engine) struct OtherNodes {
        faces: [Option<FaceId>; MAX_FACE_SETS],
        next: usize,
    }

    impl OtherNodes {
        pub(in crate::engine) const NONE: Self = Self {
            faces: [None; MAX_FACE_SETS],
            next: 0,
        };

        /// Another node answered the dial of `face`; the earliest one kept makes room for it.
        pub(in crate::engine) fn answered(&mut self, face: FaceId) {
            if let Some(row) = self.faces.get_mut(self.next) {
                *row = Some(face);
            }
            let after = self.next.saturating_add(1);
            self.next = if after < MAX_FACE_SETS { after } else { 0 };
        }

        fn holds(&self, face: FaceId) -> bool {
            self.faces.contains(&Some(face))
        }
    }

    /// Whether `facts` are of a link that is up to the node `node`.
    fn reaches(facts: Option<&UpFacts>, node: &DirectoryZid) -> bool {
        facts
            .and_then(|facts| facts.peer.as_ref())
            .is_some_and(|peer| zid_from_wire(peer.as_slice()).as_ref() == Some(node))
    }

    impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> PeerHost
        for Session<L, C, Abi>
    {
        fn now_ms(&self) -> u64 {
            Session::now_ms(self)
        }

        fn dial(&self, locator: &str, peer: DirectoryZid) -> Result<FaceId, NotDialled> {
            self.attach_face_for(locator, peer)
                .map_err(|error| match error {
                    OpenError::Unreachable(refused) if refused.why == Refusal::FacesFull => {
                        NotDialled::NoFace
                    }
                    _ => NotDialled::Refused,
                })
        }

        fn dial_stands(&self, face: FaceId) -> HeldDialStands {
            let Some(live) = self.live() else {
                return HeldDialStands::Gone;
            };
            let placed = live.0.faces.placed().find(|(_, place)| place.id == face);
            match placed {
                Some((_, place)) if FaceRec::facts(place).is_some() => HeldDialStands::Up,
                Some((_, place)) if place.life.phase() != LinkPhase::Closed => {
                    HeldDialStands::UnderWay
                }
                None if live.0.engine.other_nodes.holds(face) => HeldDialStands::OtherNode,
                _ => HeldDialStands::Gone,
            }
        }

        fn face_reaches(&self, face: FaceId, peer: &DirectoryZid) -> bool {
            self.live().is_some_and(|live| {
                live.0
                    .faces
                    .placed()
                    .any(|(_, place)| place.id == face && reaches(FaceRec::facts(place), peer))
            })
        }

        fn face_with(&self, peer: &DirectoryZid, proven: bool) -> Option<FaceId> {
            let (at, id) = self.live().and_then(|live| {
                live.0
                    .faces
                    .placed()
                    .find(|(_, place)| reaches(FaceRec::sent_to(place), peer))
                    .map(|(at, place)| (at, place.id))
            })?;
            if !proven {
                return Some(id);
            }
            (self.proven_at(at).as_ref() == Some(peer)).then_some(id)
        }

        fn locators_of(&self, peer: &DirectoryZid) -> Vec<String> {
            self.router()
                .and_then(|router| router.node_locators().of(&Zid::from_slice(peer)))
                .unwrap_or_default()
        }

        fn redial_wait_ms(&self, rounds: u32) -> u64 {
            self.live().map_or(0, |live| {
                link_times(&live.0.engine.config).held_node_wait_ms(rounds)
            })
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// As many faces are kept as the session holds at once, the earliest making room for one
        /// more. Turned red by a row written past the last, or an earlier one kept over it.
        #[test]
        fn the_latest_faces_another_node_answered_are_kept() {
            let mut kept = OtherNodes::NONE;
            assert!(!kept.holds(0));
            for face in 0..=MAX_FACE_SETS as FaceId {
                kept.answered(face);
                assert!(kept.holds(face));
            }
            assert!(!kept.holds(0), "the earliest made room");
            assert!(MAX_FACE_SETS == 1 || kept.holds(1));
        }
    }
}
