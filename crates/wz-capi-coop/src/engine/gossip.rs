// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's gossip on the cooperative engine (`gossip`), one for each session, held with the
//! session's state under its one lock: `wz-router-core`'s gossip table, over the rows the session's
//! plan lent where what the peers add is held to the build's rows (`wz_gossip_rows`, [`held`]), over
//! a store that grows with the peers where the build does (`grown`). The two forms differ in their
//! store and in where the table owes; the rules and everything around them are one.
//!
//! The rules (what a new face is told, what a received list changes and passes on, which nodes
//! are worth dialling) are `wz-router-core`'s, which the tokio engine runs too. What is this
//! engine's is where the gossip is told and where its answers are carried out: a face is told up
//! as its handshake completes (`FaceLinks::bring_up_with`), with the identity that handshake gave it,
//! and down as its link is lost (`FaceLinks::lose_face_link`); an OAM a face reads is handed to the
//! gossip as its records are dispatched, walked where its frame lies. What the gossip owes is
//! carried out by the session's own turn once its lock is let go of (`Session::session_turn`):
//! each list sent on its face as a reliable OAM, each node it names dialled as a face of its own
//! beside the dial role's, as `Session::attach_face` dials one.

use super::*;
use core::fmt::Display;
use wz_router_core::gossip::rows::{FaceSeen, GossipCounts, GossipTable, Owed};
#[cfg(feature = "router")]
use wz_router_core::gossip::GossipDial;
use wz_router_core::gossip::GossipPolicy;
use wz_session_core::bounded::{BoundedVec, Static};
use wz_session_core::caps;
use wz_session_core::driver_loop::InPlaceRecord;
use wz_session_core::extbound::Bound;
use wz_session_core::locator_directory::LocatorText;

// The gossip held in the rows the session's plan lent, where what the peers add is held to the
// build's rows.
#[cfg(wz_gossip_rows)]
pub(crate) mod held;
#[cfg(wz_gossip_rows)]
use held::{Carried, OwedSpace, Store};

// The gossip over a store that grows with the peers, where the build grows with them.
#[cfg(not(wz_gossip_rows))]
mod grown;
#[cfg(not(wz_gossip_rows))]
use grown::{Carried, OwedSpace, Store};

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

/// The gossip of one session: its table, where it owes what it decides, and the nodes a dial of
/// the session's gossip is under way to.
pub(crate) struct SessionGossip {
    table: GossipTable<Store>,
    owed: OwedSpace,
    /// The node each dial still under way reaches, with the face it was dialled as: a node the
    /// table names again while its face has not come up is not dialled a second time. As many as
    /// can be under way at once: a dial is a face, and the session admits each one `MAX_FACES`
    /// admits beside the dial role's.
    dialling: BoundedVec<(SessionZid, FaceId), { caps::MAX_FACES + 1 }, Static>,
}

impl SessionGossip {
    /// The gossip of a session with zid `zid` and role `whatami` under `policy`, as the ABI
    /// resolved it from its configuration, over `store`, owing into `owed`: `None` for a session
    /// that does not gossip (no policy), for a client, which is a leaf no node is introduced to (the
    /// ABIs resolve a client's policy to none, as zenoh's client runs no gossip), for a zid the
    /// table cannot hold, and for a store with no row for the session's own node.
    fn over(
        zid: &[u8],
        whatami: WhatAmI,
        policy: Option<GossipPolicy>,
        store: Store,
        owed: OwedSpace,
    ) -> Option<Self> {
        if whatami == WhatAmI::Client {
            return None;
        }
        Some(Self {
            table: GossipTable::with_policy(store, zid, whatami, policy?)?,
            owed,
            dialling: BoundedVec::new_static(),
        })
    }

    /// `f` handed the table and where it owes, past what a carrier reads: whether `f` owed
    /// anything.
    fn owe(&mut self, f: impl FnOnce(&mut GossipTable<Store>, &mut Owed<'_>)) -> bool {
        let table = &mut self.table;
        self.owed.owe(|owed| f(table, owed))
    }

    /// The face `face` came up to the node `who` names, this session reachable at
    /// `locators`, its listeners as bound: whether the table owed anything to carry out.
    /// The locators are set at each face, so a port bound after the open rides the next list.
    pub(super) fn face_up<D: Display>(
        &mut self,
        face: FaceId,
        who: &GossipFace,
        locators: impl IntoIterator<Item = D>,
    ) -> bool {
        self.table.set_self_locators(locators);
        // The node the face reached is held now: a dial still under way to it is not waited on.
        if let Some(zid) = who.zid() {
            self.dialling.retain(|(dialled, _)| dialled != zid);
        }
        self.owe(|table, owed| table.face_up(face, who.seen(), owed))
    }

    /// The face `face` went down, and with it the node at its far end and a dial it was.
    pub(super) fn face_down(&mut self, face: FaceId) {
        self.table.face_down(face);
        self.dialling.retain(|(_, dialled)| *dialled != face);
    }

    /// `record`, a record the face `face` read, walked where it lies: whether the table owed
    /// anything to carry out. A record that is not a topology list, and one from a face the table
    /// holds no link for, is none of gossip's.
    pub(super) fn heard(&mut self, face: FaceId, record: &InPlaceRecord<'_, '_>) -> bool {
        let Some(oam) = record.oam() else {
            return false;
        };
        self.owe(|table, owed| table.inbound(face, oam, owed))
    }

    /// Whether anything the table owed is still to be carried out, past what a carrier reads.
    pub(super) fn owes(&self) -> bool {
        self.owed.owes()
    }

    /// Whether each record the table owed was carried out: every node it named was dialled, or is
    /// not to be.
    #[cfg(feature = "open-plan")]
    pub(super) fn rests(&self) -> bool {
        !self.owed.owes() && !self.owed.carries()
    }

    /// Whether the far end of the face `face` told this session a list since the face came up.
    #[cfg(feature = "open-plan")]
    pub(super) fn told_by(&self, face: FaceId) -> bool {
        self.table.told_by(face)
    }

    /// The records owed so far, for the session's turn to carry out with the session's lock let
    /// go of: none while another carrier reads its own, or when nothing is owed. The table owes
    /// past them until the carrier ends its carry ([`Self::end_carry`]).
    pub(super) fn begin_carry(&mut self) -> Option<Carried> {
        self.owed.begin_carry()
    }

    /// The records a carrier read are carried out: whether any were owed meanwhile, which are
    /// owed still.
    pub(super) fn end_carry(&mut self) -> bool {
        self.owed.end_carry()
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

    /// A dial to the node `zid` was begun as the face `face`. A dial is a face the session
    /// admits, so the rows hold every one under way.
    pub(super) fn dialled(&mut self, zid: &[u8], face: FaceId) {
        if let Ok(zid) = SessionZid::new(zid) {
            let _ = self.dialling.push((zid, face));
        }
    }

    /// The graph this session holds, as the text an admin space answers a `linkstate` query with.
    pub(crate) fn graph_text(&self) -> String {
        let mut text = String::new();
        self.table.write_graph(&mut text);
        text
    }

    /// What the table's bounds refused so far.
    pub(crate) fn counts(&self) -> GossipCounts {
        self.table.counts()
    }
}

impl UpFacts {
    /// What the face's handshake said of its far end, as the session's gossip reads a face:
    /// `None` for a face the gossip does not take (a client's, `takes_face_of`).
    pub(super) fn gossip_identity(&self) -> Option<GossipFace> {
        wz_router_core::gossip::takes_face_of(self.whatami).then_some(GossipFace {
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
    Session<L, C, Abi>
{
    /// Carry out what the session's gossip answered, with the session's lock let go of and no
    /// face's slot held (`Self::session_turn`): each list sent on its face as a reliable OAM, and
    /// each node it names that no face holds and no dial is under way to dialled at the first of
    /// its locators the session begins a dial to. A face that went down before its list was sent
    /// is sent nothing; a node whose every locator is refused (too long, or the session holds as
    /// many faces as it admits) is not dialled, and is dialled when the gossip names it again.
    ///
    /// The records owed so far are handed to the carrier (`SessionGossip::begin_carry`), the gossip
    /// owing past them while they are carried; one carrier at a time, and what was owed meanwhile
    /// owes the next turn.
    pub(super) fn carry_gossip(&self) {
        use wz_router_core::gossip::rows::OwedRecord;
        let carried = {
            let Some(mut live) = self.live() else {
                return;
            };
            let engine = &mut live.0.engine;
            let Some(gossip) = engine.gossip.as_mut() else {
                return;
            };
            let carried = gossip.begin_carry();
            // The session's due is read off whether the gossip owes (`Timing::quiet_due_us`), which
            // a carrier's taking ends: uncounted, the let-go leaves the due owed at once, and the
            // session's read waits for nothing until something else moves.
            if carried.is_some() {
                engine.ledger.moved();
            }
            carried
        };
        let Some(carried) = carried else {
            return;
        };
        // SAFETY: the records are the carrier's alone until `end_carry` below, the gossip writing
        // only past them, and lie in the session's state, which stands as long as the engine.
        #[cfg(wz_gossip_rows)]
        let records = unsafe { carried.records() };
        #[cfg(not(wz_gossip_rows))]
        let records = carried.records();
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
    fn send_gossip_list(&self, face: FaceId, list: &[u8]) {
        // The router speaks for the session on its faces (`EngineHalf::speaks_on_faces`), its own
        // gossip among it: the session's lists are not sent.
        #[cfg(feature = "router")]
        if self.router().is_some() {
            return;
        }
        self.send_gossip_on(face, &ControlMsg::LinkState(list));
    }

    /// Send what `send` writes on the face `face`, the one leg of a plan of its own: nothing to a
    /// face that is not up.
    fn send_gossip_on(&self, face: FaceId, send: &dyn SendTo<C, SinkOf<L>>) {
        let _ = self.planned_with(Some(send), |core, legs| {
            let up = core.faces.placed().find_map(|(at, place)| {
                FaceRec::up_wire(place)
                    .filter(|_| place.id == face)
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
    /// own beside the dial role's: what a node's router's link-state names. Called with the
    /// session's lock let go of.
    #[cfg(feature = "router")]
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
    /// `core`. A locator one of the session's own endpoints names is left to the session's dial of
    /// it, which may not have reached the node yet, as upstream's gossip connects to none of the
    /// locators its configuration's endpoints name (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `.filter(|l| !configured_locators.contains(l))`): dialled again, the node would be held by
    /// two faces, and every message between the two nodes carried twice.
    fn dial_gossip_node<'l>(
        &self,
        core: &mut EngineState<L, C, Abi>,
        zid: &[u8],
        locators: impl IntoIterator<Item = &'l str>,
    ) {
        let faces = &core.faces;
        let held = faces.placed().any(|(_, place)| {
            FaceRec::facts(place)
                .and_then(|facts| facts.peer.as_ref())
                .is_some_and(|peer| peer.as_slice() == zid)
        });
        let wanted = !held
            && core.engine.gossip.as_mut().is_some_and(|gossip| {
                gossip.wants_dial(zid, |id| faces.placed().any(|(_, place)| place.id == id))
            });
        if !wanted {
            return;
        }
        // Dialled for the node, as upstream's gossip connects through `connect_peer`.
        let node = wz_session_core::credential_identity::zid_from_wire(zid);
        let begun = locators.into_iter().find_map(|locator| {
            if core.engine.transport.endpoints.dials_locator(locator) {
                return None;
            }
            let named = LocatorText::try_from(locator).ok()?;
            self.dial_named(core, &named, node).ok()
        });
        if let (Some(face), Some(gossip)) = (begun, core.engine.gossip.as_mut()) {
            gossip.dialled(zid, face);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{GossipFace, SessionGossip};
    use alloc::collections::BTreeMap;
    use alloc::string::{String, ToString};
    use alloc::vec;
    use alloc::vec::Vec;
    use sce_forge_runtime::codec::SceCursor;
    use wz_codecs::linkstate_list::LinkstateListView;
    use wz_codecs::whatami::WhatAmIMatcher;
    use wz_router_core::gossip::rows::{OwedRecord, OwedRecords};
    use wz_router_core::gossip::GossipPolicy;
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

    /// The gossip of a session as the build's form makes it (`SessionGossip::of_test`).
    fn of(zid: &[u8], whatami: WhatAmI, policy: Option<GossipPolicy>) -> Option<SessionGossip> {
        SessionGossip::of_test(zid, whatami, policy)
    }

    fn gossip(n: u8, policy: Option<GossipPolicy>) -> SessionGossip {
        of(&zid(n), WhatAmI::Peer, policy).expect("a peer")
    }

    /// `f` handed the records a carrier of `g` reads, its carry ended after: what `f` made of
    /// them, and whether anything was owed meanwhile. `None` when there was nothing to carry.
    fn carrying<T>(
        g: &mut SessionGossip,
        f: impl FnOnce(&mut SessionGossip, &dyn Fn() -> Vec<Vec<u8>>, OwedRecords<'_>) -> T,
    ) -> Option<(T, bool)> {
        let carried = g.begin_carry()?;
        // SAFETY: nothing writes the records a carrier reads until its carry ends below.
        #[cfg(wz_gossip_rows)]
        let records = || unsafe { carried.records() };
        #[cfg(not(wz_gossip_rows))]
        let records = || carried.records();
        let lists = || {
            records()
                .filter_map(|record| match record {
                    OwedRecord::List { list, .. } => Some(list.to_vec()),
                    OwedRecord::Dial(_) => None,
                })
                .collect()
        };
        let made = f(g, &lists, records());
        Some((made, g.end_carry()))
    }

    /// What a carrier reads of `g`, each list with its face and each dial with its zid and
    /// locators, its carry ended.
    type Carry = (Vec<(u64, Vec<u8>)>, Vec<(Vec<u8>, Vec<String>)>);

    fn carry(g: &mut SessionGossip) -> Carry {
        carrying(g, |_, _, records| {
            let mut lists = Vec::new();
            let mut dials = Vec::new();
            for record in records {
                match record {
                    OwedRecord::List { face, list } => lists.push((face, list.to_vec())),
                    OwedRecord::Dial(dial) => dials.push((
                        dial.zid().to_vec(),
                        dial.locators().map(ToString::to_string).collect(),
                    )),
                }
            }
            (lists, dials)
        })
        .map(|(carried, _)| carried)
        .unwrap_or_default()
    }

    /// `list` read on the face `face` of `g` where its bytes lie, as a record's OAM hands it.
    fn hear(g: &mut SessionGossip, face: u64, list: &[u8]) -> bool {
        let view = LinkstateListView::decode(&mut SceCursor::new(list)).expect("a list");
        g.owe(|table, owed| table.received(face, &view, owed))
    }

    /// Sessions' gossip and the faces between them, each list a face is owed carried to the other
    /// end as a session's turn carries it, until none owes anything.
    struct Mesh {
        nodes: Vec<(u8, SessionGossip)>,
        /// (node, face) -> the (node, face) at the other end.
        wires: BTreeMap<(usize, u64), (usize, u64)>,
        next_face: u64,
        /// What each node was named to dial, in the order it was named.
        dialled: Vec<(usize, Vec<u8>, Vec<String>)>,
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
            self.nodes.push((n, gossip(n, policy)));
            self.nodes.len() - 1
        }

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
                if !self.nodes.iter().any(|(_, g)| g.owes()) {
                    return;
                }
                let owed: Vec<_> = self.nodes.iter_mut().map(|(_, g)| carry(g)).collect();
                for (from, (lists, dials)) in owed.into_iter().enumerate() {
                    self.dialled.extend(
                        dials
                            .into_iter()
                            .map(|(zid, locators)| (from, zid, locators)),
                    );
                    for (face, list) in lists {
                        let Some(&(to, at)) = self.wires.get(&(from, face)) else {
                            continue;
                        };
                        let _ = hear(&mut self.nodes[to].1, at, &list);
                    }
                }
            }
            panic!("the mesh does not settle");
        }

        fn dials_of(&self, node: usize) -> Vec<(&[u8], &[String])> {
            self.dialled
                .iter()
                .filter(|(who, _, _)| *who == node)
                .map(|(_, zid, locators)| (zid.as_slice(), locators.as_slice()))
                .collect()
        }
    }

    /// A session gossips only with a policy, in a role other than a client's, under a zid the
    /// table holds. Turned red by an `over` that keeps a client's or a policy-less session's
    /// gossip (`if whatami == WhatAmI::Client` dropped, or `policy?` read as the shipped one).
    #[test]
    fn a_session_gossips_only_with_a_policy_as_a_peer_or_router() {
        let router = Some(GossipPolicy::shipped(WhatAmI::Router));
        let client = Some(GossipPolicy::shipped(WhatAmI::Client));
        assert!(of(&zid(1), WhatAmI::Peer, shipped()).is_some());
        assert!(of(&zid(1), WhatAmI::Router, router).is_some());
        assert!(
            of(&zid(1), WhatAmI::Peer, None).is_none(),
            "no policy, no gossip"
        );
        assert!(
            of(&zid(1), WhatAmI::Client, client).is_none(),
            "a client is a leaf"
        );
        assert!(
            of(&[0; 16], WhatAmI::Peer, shipped()).is_none(),
            "a zid the table cannot hold"
        );
    }

    /// A face that comes up is owed its list, carried once: a second carrier finds nothing while
    /// the first reads, and once the carry ends nothing is owed. A face with no zid is held and
    /// told nothing. Turned red by an `end_carry` that leaves what was carried, or a
    /// `begin_carry` that hands the same records to two carriers.
    #[test]
    fn a_new_face_is_owed_its_list_once() {
        let mut hub = gossip(1, shipped());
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
        let (faces, owed_meanwhile) = carrying(&mut hub, |hub, _, records| {
            assert!(hub.begin_carry().is_none(), "one carrier at a time");
            records
                .map(|record| match record {
                    OwedRecord::List { face, .. } => face,
                    OwedRecord::Dial(_) => panic!("no node to dial"),
                })
                .collect::<Vec<u64>>()
        })
        .expect("the list is owed");
        assert_eq!(faces, [10], "the new face alone is told");
        assert!(!owed_meanwhile, "nothing was owed meanwhile");
        assert!(!hub.owes(), "what was carried is carried out once");
        assert!(hub.begin_carry().is_none());
    }

    /// What the table owes while a carrier reads is kept apart from the records it reads, which do
    /// not change, and is owed once the carry ends, alone. Turned red by an `owe` that writes over
    /// the carried records, or an `end_carry` that drops what was owed meanwhile.
    #[test]
    fn what_is_owed_while_a_carrier_reads_is_kept_past_its_records() {
        let mut hub = gossip(1, shipped());
        assert!(hub.face_up(10, &peer(2), locators(1)));
        let ((), owed_meanwhile) = carrying(&mut hub, |hub, lists, _| {
            let before = lists();
            assert!(
                hub.face_up(11, &peer(3), locators(1)),
                "the second face is owed"
            );
            assert!(hub.owes(), "past what the carrier reads");
            assert_eq!(lists(), before, "the carried records are left alone");
        })
        .expect("the list is owed");
        assert!(owed_meanwhile, "what was owed meanwhile is owed still");
        let (lists, _) = carry(&mut hub);
        assert_eq!(
            lists.iter().map(|(face, _)| *face).collect::<Vec<_>>(),
            [11],
            "the second face's list alone"
        );
    }

    /// Two sessions that each hold a face to a third are named to each other by it, each at the
    /// locators the other set as its face came up. Turned red by a `face_up` that sets no
    /// locators, or a carry that loses a record.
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
                .any(|(dialled, at)| *dialled == zid(other).as_slice() && *at == locators(other))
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
            mesh.dials_of(c)
                .iter()
                .any(|(dialled, _)| *dialled == zid(2).as_slice()),
            "CONTROL: the shipped policy dials"
        );
    }

    /// A node a dial is under way to is not dialled again while that dial's face stands; once the
    /// face is no longer held, or went down, or a face came up to the node, it may be. Turned red
    /// by a `wants_dial` that keeps an entry whose face is gone, or one that never refuses.
    #[test]
    fn a_node_is_dialled_once_while_its_dial_stands() {
        let mut g = gossip(1, shipped());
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
    /// Turned red by a `face_down` that does not tell the table.
    #[test]
    fn a_face_that_went_down_is_forgotten() {
        let mut g = gossip(1, shipped());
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
