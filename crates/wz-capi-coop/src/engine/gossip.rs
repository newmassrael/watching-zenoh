// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's gossip on the cooperative engine (`gossip`), one for each session, held with the
//! session's state under its one lock: where what the peers add is held to the build's rows
//! (`wz_gossip_rows`), `wz-router-core`'s table over rows the session's plan lent ([`held`]);
//! where the build grows with its peers, its sans-I/O [`GossipCore`] over the graph of the heap.
//!
//! The rules (what a new face is told, what a received list changes and passes on, which nodes
//! are worth dialling) are `wz-router-core`'s, which the tokio engine runs too. What is this
//! engine's is where the gossip is told and where its answers are carried out: a face is told up
//! as its handshake completes (`Core::bring_up_with`), with the identity that handshake gave it,
//! and down as its link is lost (`Core::lose_face_link`); an OAM a face reads is handed to the
//! gossip as its records are dispatched. What the gossip answered is kept and carried out by the
//! session's own turn once its lock is let go of (`CoopEngine::session_turn`): each list sent on
//! its face as a reliable OAM, each node it names dialled as a face of its own beside the dial
//! role's, as `CoopEngine::attach_face` dials one.

use super::*;
#[cfg(not(wz_gossip_rows))]
use alloc::string::ToString;
#[cfg(wz_gossip_rows)]
use wz_router_core::gossip::rows::FaceSeen;
#[cfg(any(feature = "router", not(wz_gossip_rows)))]
use wz_router_core::gossip::GossipDial;
#[cfg(not(wz_gossip_rows))]
use wz_router_core::gossip::{Effects, FaceIdentity, GossipCore, GossipPolicy, Outbound};
use wz_session_core::driver_loop::InPlaceRecord;
use wz_session_core::extbound::Bound;
use wz_session_core::locator_directory::LocatorText;

// The gossip held in the rows the session's plan lent, where what the peers add is held to the
// build's rows.
#[cfg(wz_gossip_rows)]
pub(crate) mod held;
#[cfg(wz_gossip_rows)]
pub(super) use held::SessionGossip;

/// What the handshake of a face said of its far end, as the session's gossip reads a face: its
/// zid, its role in the 2-bit wire form and the region bound it announced, a value of its own
/// that takes nothing of the heap.
#[derive(Clone, Copy, Debug)]
pub(super) struct GossipFace {
    zid: Option<SessionZid>,
    whatami_wire: Option<u8>,
    remote_bound: Option<Bound>,
}

impl GossipFace {
    /// The face as the gossip's table reads it, the zid borrowed.
    #[cfg(wz_gossip_rows)]
    pub(super) fn seen(&self) -> FaceSeen<'_> {
        FaceSeen {
            zid: self.zid.as_ref().map(SessionZid::as_slice),
            whatami_wire: self.whatami_wire,
            remote_bound: self.remote_bound,
        }
    }

    /// The zid of the far end, where the handshake gave one.
    pub(super) fn zid(&self) -> Option<&SessionZid> {
        self.zid.as_ref()
    }
}

/// The gossip of one session where the build grows with its peers: its core, what the core
/// answered that is not carried out yet, and the nodes a dial of the session's gossip is under way
/// to.
#[cfg(not(wz_gossip_rows))]
pub(super) struct SessionGossip {
    core: GossipCore,
    /// The lists to send, each on its face, in the order the core answered them.
    sends: Vec<Outbound>,
    /// The nodes to dial, in the order the core named them.
    dials: Vec<GossipDial>,
    /// The node each dial still under way reaches, with the face it was dialled as: a node the
    /// core names again while its face has not come up is not dialled a second time.
    dialling: Vec<(Vec<u8>, FaceId)>,
}

#[cfg(not(wz_gossip_rows))]
impl SessionGossip {
    /// The gossip of a session with zid `zid` and role `whatami` under `policy`, as the ABI
    /// resolved it from its configuration: `None` for a session that does not gossip (no
    /// policy), for a client, which is a leaf no node is introduced to (the ABIs resolve a
    /// client's policy to none, as zenoh's client runs no gossip), and for a zid the graph
    /// cannot hold.
    pub(super) fn of(zid: &[u8], whatami: WhatAmI, policy: Option<GossipPolicy>) -> Option<Self> {
        if whatami == WhatAmI::Client {
            return None;
        }
        Some(Self {
            core: GossipCore::with_policy(zid, whatami, policy?)?,
            sends: Vec::new(),
            dials: Vec::new(),
            dialling: Vec::new(),
        })
    }

    /// The face `face` came up to the node `who` names, this session reachable at
    /// `locators`, its listeners as bound: whether the core answered anything to carry out.
    /// The locators are set at each face, so a port bound after the open rides the next list.
    pub(super) fn face_up<D: core::fmt::Display>(
        &mut self,
        face: FaceId,
        who: &GossipFace,
        locators: impl IntoIterator<Item = D>,
    ) -> bool {
        self.core
            .set_self_locators(locators.into_iter().map(|at| at.to_string()).collect());
        // The node the face reached is held now: a dial still under way to it is not waited on.
        if let Some(zid) = who.zid() {
            self.dialling
                .retain(|(dialled, _)| dialled.as_slice() != zid.as_slice());
        }
        let identity = FaceIdentity {
            zid: who.zid().map(|zid| zid.as_slice().to_vec()),
            whatami_wire: who.whatami_wire,
            remote_bound: who.remote_bound,
        };
        let effects = self.core.face_up(face, &identity);
        self.keep(effects)
    }

    /// The face `face` went down, and with it the node at its far end and a dial it was.
    pub(super) fn face_down(&mut self, face: FaceId) {
        self.core.face_down(face);
        self.dialling.retain(|(_, dialled)| *dialled != face);
    }

    /// `record`, a record the face `face` read, handed to the core in its owned form: whether
    /// the core answered anything to carry out.
    pub(super) fn heard(&mut self, face: FaceId, record: &InPlaceRecord<'_, '_>) -> bool {
        record
            .to_message()
            .is_some_and(|message| self.heard_message(face, &message))
    }

    /// `message` arrived on the face `face`: whether the core answered anything to carry out. A
    /// message that is not a topology list, and one from a face the core holds no link for, is
    /// none of gossip's.
    fn heard_message(&mut self, face: FaceId, message: &NetworkMessage) -> bool {
        let effects = self.core.inbound(face, message);
        self.keep(effects)
    }

    /// Whether anything the core answered is still to be carried out.
    pub(super) fn owes(&self) -> bool {
        !self.sends.is_empty() || !self.dials.is_empty()
    }

    /// What the core answered and is not carried out yet, taken: each is carried out once.
    pub(super) fn take_owed(&mut self) -> (Vec<Outbound>, Vec<GossipDial>) {
        (
            core::mem::take(&mut self.sends),
            core::mem::take(&mut self.dials),
        )
    }

    /// Whether the node `zid` is to be dialled now: not while a dial of this gossip to it is under
    /// way, a dial whose face `stands` still holds. A face that is no longer held ended its dial
    /// without coming up (a refused or unreachable endpoint), and the node may be dialled again.
    pub(super) fn wants_dial(&mut self, zid: &[u8], stands: impl Fn(FaceId) -> bool) -> bool {
        self.dialling.retain(|(_, face)| stands(*face));
        !self
            .dialling
            .iter()
            .any(|(dialled, _)| dialled.as_slice() == zid)
    }

    /// A dial to the node `zid` was begun as the face `face`.
    pub(super) fn dialled(&mut self, zid: &[u8], face: FaceId) {
        self.dialling.push((zid.to_vec(), face));
    }

    /// The graph this session holds, as the text an admin space answers a `linkstate` query with.
    pub(super) fn graph_text(&self) -> String {
        self.core.graph_text()
    }

    /// Keep `effects` to carry out: whether there were any.
    fn keep(&mut self, effects: Effects) -> bool {
        let Effects { sends, dials } = effects;
        let any = !sends.is_empty() || !dials.is_empty();
        self.sends.extend(sends);
        self.dials.extend(dials);
        any
    }
}

impl UpFacts {
    /// What the face's handshake said of its far end, as the session's gossip reads a face:
    /// `None` for a face the gossip does not take (a client's, `GossipCore::takes_face_of`).
    pub(super) fn gossip_identity(&self) -> Option<GossipFace> {
        wz_router_core::gossip::GossipCore::takes_face_of(self.whatami).then_some(GossipFace {
            zid: self.peer,
            whatami_wire: self.whatami,
            remote_bound: self.remote_bound,
        })
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> EngineHalf<L, C, Abi> {
    /// The face `face` came up to the node `who` names: the session's gossip is told, with the
    /// locators the session's ports are bound to, and what it answered owes the session's turn.
    pub(super) fn gossip_face_up(&mut self, face: FaceId, who: &GossipFace) {
        let Some(gossip) = self.gossip.as_mut() else {
            return;
        };
        if gossip.face_up(face, who, self.transport.links.listening()) {
            self.ledger.owe();
        }
    }

    /// The face `face` went down: the session's gossip forgets it.
    pub(super) fn gossip_face_down(&mut self, face: FaceId) {
        if let Some(gossip) = self.gossip.as_mut() {
            gossip.face_down(face);
        }
    }

    /// `record`, a record the face `face` read, handed to the session's gossip: what the gossip
    /// answered owes the session's turn.
    pub(super) fn hear_gossip(&mut self, face: FaceId, record: &InPlaceRecord<'_, '_>) {
        let Some(gossip) = self.gossip.as_mut() else {
            return;
        };
        if gossip.heard(face, record) {
            self.ledger.owe();
        }
    }

    /// Whether the session's gossip has anything to carry out.
    pub(super) fn gossip_owes(&self) -> bool {
        self.gossip.as_ref().is_some_and(SessionGossip::owes)
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    CoopEngine<L, C, Abi>
{
    /// Carry out what the session's gossip answered, with the session's lock let go of and no
    /// face's slot held (`Self::session_turn`): each list sent on its face as a reliable OAM, and
    /// each node it names that no face holds and no dial is under way to dialled at the first of
    /// its locators the session begins a dial to. A face that went down before its list was sent
    /// is sent nothing; a node whose every locator is refused (too long, or the session holds as
    /// many faces as it admits) is not dialled, and is dialled when the gossip names it again.
    ///
    /// The records owed so far are read where the gossip wrote them, which it writes past while
    /// they are carried (`held::SessionGossip::begin_carry`); one carrier at a time, and what was
    /// owed meanwhile owes the next turn.
    #[cfg(wz_gossip_rows)]
    pub(super) fn carry_gossip(&self) {
        use wz_router_core::gossip::rows::OwedRecord;
        let carried = {
            let Some(mut live) = self.live() else {
                return;
            };
            match live.0.engine.gossip.as_mut() {
                Some(gossip) => gossip.begin_carry(),
                None => return,
            }
        };
        let Some(carried) = carried else {
            return;
        };
        // SAFETY: the records are the carrier's alone until `end_carry` below, the gossip writing
        // only past them, and lie in the session's state, which stands as long as the engine.
        let records = unsafe { carried.records() };
        let mut dials = false;
        for record in records.clone() {
            match record {
                OwedRecord::List { face, list } => self.send_gossip_list(face, list),
                OwedRecord::Dial(_) => dials = true,
            }
        }
        if dials {
            if let Some(mut live) = self.live() {
                for record in records {
                    if let OwedRecord::Dial(dial) = record {
                        self.dial_gossip_node(&mut live.0, dial.zid(), dial.locators());
                    }
                }
            }
        }
        let Some(mut live) = self.live() else {
            return;
        };
        let core = &mut live.0;
        if core
            .engine
            .gossip
            .as_mut()
            .is_some_and(SessionGossip::end_carry)
        {
            core.engine.ledger.owe();
        }
    }

    /// Send `list`, the bytes of a link-state list, on the face `face` as the reliable OAM that
    /// carries it, written into the frame from the list's bytes (`send_linkstate_list`): nothing
    /// to a face that is not up.
    #[cfg(wz_gossip_rows)]
    fn send_gossip_list(&self, face: FaceId, list: &[u8]) {
        // The router speaks for the session on its faces (`EngineHalf::speaks_on_faces`), its own
        // gossip among it: the session's lists are not sent.
        #[cfg(feature = "router")]
        if self.router().is_some() {
            return;
        }
        let send =
            |actions: &LinkActions<C, SinkOf<L>>| actions.send_linkstate_list(list, true).is_ok();
        self.send_gossip_on(face, &send);
    }

    /// Carry out what the session's gossip core answered, with the session's lock let go of and no
    /// face's slot held (`Self::session_turn`): see the form over rows.
    #[cfg(not(wz_gossip_rows))]
    pub(super) fn carry_gossip(&self) {
        let (sends, dials) = {
            let Some(mut live) = self.live() else {
                return;
            };
            match live.0.engine.gossip.as_mut() {
                Some(gossip) => gossip.take_owed(),
                None => return,
            }
        };
        for Outbound { face, oam } in sends {
            // The router speaks for the session on its faces (`EngineHalf::speaks_on_faces`),
            // its own gossip among it: the session's lists are not sent.
            #[cfg(feature = "router")]
            if self.router().is_some() {
                continue;
            }
            let message = NetworkMessage::Oam(oam);
            let send = |actions: &LinkActions<C, SinkOf<L>>| {
                actions
                    .send_network_message(message.clone(), true, false)
                    .is_ok()
            };
            self.send_gossip_on(face, &send);
        }
        if !dials.is_empty() {
            self.dial_gossip_named(dials);
        }
    }

    /// Send what `send` writes on the face `face`, the one leg of a plan of its own: nothing to a
    /// face that is not up.
    fn send_gossip_on(&self, face: FaceId, send: &dyn SendTo<C, SinkOf<L>>) {
        let _ = self.planned_with(Some(send), |core, legs| {
            let up = core.session.faces.placed().find_map(|(at, place)| {
                place
                    .face
                    .up_wire(place.row)
                    .filter(|_| place.row.id == face)
                    .map(|wire| (at, wire))
            });
            if let Some((at, wire)) = up {
                let mut entry = None;
                let _ = legs.own(at, &wire, &mut entry);
            }
        });
    }

    /// Dial each node `dials` names that no face holds and no dial of the session's gossip is
    /// under way to, at the first of its locators the session begins a dial to, as a face of its
    /// own beside the dial role's: what the session's gossip core names, and on a node what its
    /// router's link-state names. Called with the session's lock let go of.
    #[cfg(any(feature = "router", not(wz_gossip_rows)))]
    pub(super) fn dial_gossip_named(&self, dials: Vec<GossipDial>) {
        let Some(mut live) = self.live() else {
            return;
        };
        for GossipDial { zid, locators } in dials {
            self.dial_gossip_node(&mut live.0, &zid, locators.iter().map(String::as_str));
        }
    }

    /// Dial the node `zid` at the first of `locators` the session begins a dial to, unless a face
    /// holds it or a dial of the session's gossip is under way to it, under the session's lock
    /// `core`.
    fn dial_gossip_node<'l>(
        &self,
        core: &mut Core<L, C, Abi>,
        zid: &[u8],
        locators: impl IntoIterator<Item = &'l str>,
    ) {
        let faces = &core.session.faces;
        let held = faces.placed().any(|(_, place)| {
            place
                .face
                .facts(place.row)
                .and_then(|facts| facts.peer.as_ref())
                .is_some_and(|peer| peer.as_slice() == zid)
        });
        let wanted = !held
            && core.engine.gossip.as_mut().is_some_and(|gossip| {
                gossip.wants_dial(zid, |id| {
                    faces.placed().any(|(_, place)| place.row.id == id)
                })
            });
        if !wanted {
            return;
        }
        let begun = locators.into_iter().find_map(|locator| {
            let named = LocatorText::try_from(locator).ok()?;
            self.dial_named(core, named).ok()
        });
        if let (Some(face), Some(gossip)) = (begun, core.engine.gossip.as_mut()) {
            gossip.dialled(zid, face);
        }
    }
}

#[cfg(all(test, not(wz_gossip_rows)))]
mod tests {
    use super::{GossipFace, SessionGossip};
    use alloc::collections::BTreeMap;
    use alloc::string::String;
    use alloc::vec;
    use alloc::vec::Vec;
    use wz_codecs::whatami::WhatAmIMatcher;
    use wz_router_core::gossip::{GossipDial, GossipPolicy, Outbound};
    use wz_session_core::network_message::NetworkMessage;
    use wz_session_core::session_zid::SessionZid;
    use wz_session_core::WhatAmI;

    const WIRE_PEER: u8 = 1;

    fn zid(n: u8) -> Vec<u8> {
        vec![n; 16]
    }

    fn peer(n: u8) -> GossipFace {
        GossipFace {
            zid: Some(SessionZid::new(&zid(n)).expect("a zid")),
            whatami_wire: Some(WIRE_PEER),
            remote_bound: None,
        }
    }

    fn shipped() -> Option<GossipPolicy> {
        Some(GossipPolicy::shipped(WhatAmI::Peer))
    }

    fn locators(n: u8) -> Vec<String> {
        vec![alloc::format!("tcp/10.0.0.{n}:7447")]
    }

    /// Sessions' gossip and the faces between them, each list a face is owed carried to the other
    /// end as a session's turn carries it, until none owes anything.
    struct Mesh {
        nodes: Vec<(u8, SessionGossip)>,
        /// (node, face) -> the (node, face) at the other end.
        wires: BTreeMap<(usize, u64), (usize, u64)>,
        next_face: u64,
        /// What each node was named to dial, in the order it was named.
        dialled: Vec<(usize, GossipDial)>,
    }

    impl Mesh {
        fn new() -> Self {
            Self {
                nodes: Vec::new(),
                wires: BTreeMap::new(),
                next_face: 0,
                dialled: Vec::new(),
            }
        }

        fn node(&mut self, n: u8, policy: Option<GossipPolicy>) -> usize {
            let gossip = SessionGossip::of(&zid(n), WhatAmI::Peer, policy).expect("a peer");
            self.nodes.push((n, gossip));
            self.nodes.len() - 1
        }

        /// A link between `a` and `b`, each end's face up with the other's identity and its own
        /// locators, and what it starts carried to the end.
        fn link(&mut self, a: usize, b: usize) {
            let (fa, fb) = (self.next_face, self.next_face + 1);
            self.next_face += 2;
            self.wires.insert((a, fa), (b, fb));
            self.wires.insert((b, fb), (a, fa));
            let (na, nb) = (self.nodes[a].0, self.nodes[b].0);
            let _ = self.nodes[a].1.face_up(fa, &peer(nb), locators(na));
            let _ = self.nodes[b].1.face_up(fb, &peer(na), locators(nb));
            self.settle();
        }

        fn settle(&mut self) {
            for _ in 0..100 {
                if !self.nodes.iter().any(|(_, gossip)| gossip.owes()) {
                    return;
                }
                let owed: Vec<_> = self
                    .nodes
                    .iter_mut()
                    .map(|(_, gossip)| gossip.take_owed())
                    .collect();
                for (from, (sends, dials)) in owed.into_iter().enumerate() {
                    self.dialled
                        .extend(dials.into_iter().map(|dial| (from, dial)));
                    for out in sends {
                        let Some(&(to, face)) = self.wires.get(&(from, out.face)) else {
                            continue;
                        };
                        let _ = self.nodes[to]
                            .1
                            .heard_message(face, &Outbound::into_message(out));
                    }
                }
            }
            panic!("the mesh does not settle");
        }

        fn dials_of(&self, node: usize) -> Vec<&GossipDial> {
            self.dialled
                .iter()
                .filter(|(who, _)| *who == node)
                .map(|(_, dial)| dial)
                .collect()
        }
    }

    /// A session gossips only with a policy, in a role other than a client's, under a zid the
    /// graph holds. Turned red by an `of` that keeps a client's or a policy-less session's
    /// gossip (`if whatami == WhatAmI::Client` dropped, or `policy?` read as the shipped one).
    #[test]
    fn a_session_gossips_only_with_a_policy_as_a_peer_or_router() {
        let router = Some(GossipPolicy::shipped(WhatAmI::Router));
        let client = Some(GossipPolicy::shipped(WhatAmI::Client));
        assert!(SessionGossip::of(&zid(1), WhatAmI::Peer, shipped()).is_some());
        assert!(SessionGossip::of(&zid(1), WhatAmI::Router, router).is_some());
        assert!(
            SessionGossip::of(&zid(1), WhatAmI::Peer, None).is_none(),
            "no policy, no gossip"
        );
        assert!(
            SessionGossip::of(&zid(1), WhatAmI::Client, client).is_none(),
            "a client is a leaf"
        );
        assert!(
            SessionGossip::of(&[0; 16], WhatAmI::Peer, shipped()).is_none(),
            "a zid the graph cannot hold"
        );
    }

    /// A face that comes up is owed its list, carried out once: what is taken is no longer owed.
    /// A face with no zid is held and told nothing. Turned red by a `take_owed` that leaves what
    /// it took, or an `owes` that reads the dials alone.
    #[test]
    fn a_new_face_is_owed_its_list_once() {
        let mut hub = SessionGossip::of(&zid(1), WhatAmI::Peer, shipped()).expect("a peer");
        assert!(
            !hub.owes(),
            "CONTROL: nothing is owed before a face comes up"
        );
        let anonymous = GossipFace {
            zid: None,
            whatami_wire: Some(WIRE_PEER),
            remote_bound: None,
        };
        assert!(
            !hub.face_up(9, &anonymous, locators(1)),
            "a face with no zid is told nothing"
        );
        assert!(!hub.owes());

        assert!(hub.face_up(10, &peer(2), locators(1)));
        assert!(hub.owes());
        let (sends, dials) = hub.take_owed();
        assert!(dials.is_empty());
        assert_eq!(
            sends.iter().map(|out| out.face).collect::<Vec<_>>(),
            [10],
            "the new face alone is told"
        );
        assert!(matches!(
            Outbound::into_message(sends.into_iter().next().expect("one list")),
            NetworkMessage::Oam(_)
        ));
        assert!(!hub.owes(), "what was taken is carried out once");
        let (sends, dials) = hub.take_owed();
        assert!(sends.is_empty() && dials.is_empty());
    }

    /// Two sessions that each hold a face to a third are named to each other by it, each at the
    /// locators the other set as its face came up. Turned red by a `face_up` that sets no
    /// locators (a node that advertises none is not a candidate), or a `heard` that keeps
    /// nothing the core answered.
    #[test]
    fn a_hub_names_the_two_sessions_that_hold_a_face_to_it() {
        let mut mesh = Mesh::new();
        let hub = mesh.node(1, shipped());
        let b = mesh.node(2, shipped());
        let c = mesh.node(3, shipped());
        mesh.link(b, hub);
        mesh.link(c, hub);
        let named = |node, other: u8| {
            mesh.dials_of(node)
                .iter()
                .any(|dial| dial.zid == zid(other) && dial.locators == locators(other))
        };
        assert!(named(b, 3), "B dials C where C is: {:?}", mesh.dials_of(b));
        assert!(named(c, 2), "C dials B where B is: {:?}", mesh.dials_of(c));
        assert!(mesh.dials_of(hub).is_empty(), "the hub holds both already");
    }

    /// A policy whose autoconnect names nobody names no node to dial, while the other end, under
    /// the shipped policy, is still named the first. Turned red by gossip that dials past its
    /// policy.
    #[test]
    fn a_policy_that_autoconnects_to_nobody_names_no_node() {
        let mut policy = GossipPolicy::shipped(WhatAmI::Peer);
        policy.autoconnect = WhatAmIMatcher::empty();
        let mut mesh = Mesh::new();
        let hub = mesh.node(1, shipped());
        let b = mesh.node(2, Some(policy));
        let c = mesh.node(3, shipped());
        mesh.link(b, hub);
        mesh.link(c, hub);
        assert!(mesh.dials_of(b).is_empty(), "{:?}", mesh.dials_of(b));
        assert!(
            mesh.dials_of(c).iter().any(|dial| dial.zid == zid(2)),
            "CONTROL: the shipped policy dials"
        );
    }

    /// A node a dial is under way to is not dialled again while that dial's face stands; once the
    /// face is no longer held, or went down, or a face came up to the node, it may be. Turned red
    /// by a `wants_dial` that keeps an entry whose face is gone, or one that never refuses.
    #[test]
    fn a_node_is_dialled_once_while_its_dial_stands() {
        let mut g = SessionGossip::of(&zid(1), WhatAmI::Peer, shipped()).expect("a peer");
        assert!(
            g.wants_dial(&zid(5), |_| true),
            "CONTROL: nothing under way"
        );
        g.dialled(&zid(5), 40);
        assert!(!g.wants_dial(&zid(5), |face| face == 40), "the dial stands");
        assert!(g.wants_dial(&zid(6), |face| face == 40), "another node");
        assert!(g.wants_dial(&zid(5), |_| false), "the dial's face is gone");

        g.dialled(&zid(5), 41);
        g.face_down(41);
        assert!(g.wants_dial(&zid(5), |_| true), "the dial's face went down");

        g.dialled(&zid(5), 42);
        let _ = g.face_up(43, &peer(5), locators(1));
        assert!(
            g.wants_dial(&zid(5), |_| true),
            "the node came up on another face"
        );
    }

    /// The face that went down is forgotten: the graph holds the session's own node alone again.
    /// Turned red by a `face_down` that does not tell the core.
    #[test]
    fn a_face_that_went_down_is_forgotten() {
        let mut g = SessionGossip::of(&zid(1), WhatAmI::Peer, shipped()).expect("a peer");
        let _ = g.face_up(10, &peer(2), locators(1));
        assert_eq!(
            g.graph_text().matches("label").count(),
            2,
            "CONTROL: two nodes"
        );
        g.face_down(10);
        let without = g.graph_text();
        assert_eq!(without.matches("label").count(), 1, "{without}");
    }
}
