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
//! gossip as its records are dispatched, walked where its frame lies. What the
//! gossip owes a face is one of that face's debts, marked under the same hold (`owe_lists`) and
//! written before everything else the face is owed (`Replays::tell_owed`), its link holding back
//! every other send until then (`Session::note_owing`): each list goes ahead of every message
//! decided after it, and a face whose link has no room holds back no other face.
//! Where nothing is kept of what a face is owed (`wz_told_at_once`) the lists are sent once the
//! session's lock is let go of (`Session::carry_lists`). Each node the gossip names is dialled by
//! the session's own turn (`Session::session_turn`) as a face of its own beside the dial role's, as
//! `Session::attach_face` dials one.

use super::*;
use core::fmt::Display;
use wz_router_core::gossip::rows::{FaceSeen, GossipCounts, GossipTable};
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
use held::{OwedSpace, Store};

// The gossip over a store that grows with the peers, where the build grows with them.
#[cfg(not(wz_gossip_rows))]
mod grown;
#[cfg(not(wz_gossip_rows))]
use grown::{OwedSpace, Store};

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
    /// `None` while the session's turn dials what it owes, which no other hold sees.
    owed: Option<OwedSpace>,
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
            owed: Some(owed),
            dialling: BoundedVec::new_static(),
        })
    }

    /// The face `face` came up to the node `who` names, this session reachable at
    /// `locators`, its listeners as bound: the table owes the faces their lists.
    /// The locators are set at each face, so a port bound after the open rides the next list.
    pub(super) fn face_up<D: Display>(
        &mut self,
        face: FaceId,
        who: &GossipFace,
        locators: impl IntoIterator<Item = D>,
    ) {
        self.table.set_self_locators(locators);
        // The node the face reached is held now: a dial still under way to it is not waited on.
        if let Some(zid) = who.zid() {
            self.dialling.retain(|(dialled, _)| dialled != zid);
        }
        self.table.face_up(face, who.seen());
    }

    /// The face `face` went down, and with it the node at its far end and a dial it was.
    pub(super) fn face_down(&mut self, face: FaceId) {
        self.table.face_down(face);
        self.dialling.retain(|(_, dialled)| *dialled != face);
    }

    /// `record`, a record the face `face` read, walked where it lies: what it changed the table owes
    /// the faces and names to dial. A record that is not a topology list, and one from a face the
    /// table holds no link for, is none of gossip's.
    pub(super) fn heard(&mut self, face: FaceId, record: &InPlaceRecord<'_, '_>) {
        if let Some(oam) = record.oam() {
            let table = &mut self.table;
            if let Some(space) = self.owed.as_mut() {
                space.with(|owed| table.inbound(face, oam, owed));
            }
        }
    }

    /// Whether any node the table named is still to be dialled.
    pub(super) fn owes_dials(&self) -> bool {
        self.owed.as_ref().is_some_and(OwedSpace::owes)
    }

    /// Whether each node the table named was dialled, or is not to be.
    #[cfg(feature = "open-plan")]
    pub(super) fn rests(&self) -> bool {
        !self.owes_dials()
    }

    /// Whether the far end of the face `face` told this session a list since the face came up.
    #[cfg(feature = "open-plan")]
    pub(super) fn told_by(&self, face: FaceId) -> bool {
        self.table.told_by(face)
    }

    /// Whether any face is still to be told a list.
    pub(super) fn owes_lists(&self) -> bool {
        self.table.owes_lists()
    }

    /// Whether the face `face` is still to be told a list.
    #[cfg(any(test, not(wz_told_at_once)))]
    pub(super) fn owes_list(&self, face: FaceId) -> bool {
        self.table.owes_list(face)
    }

    /// The faces still to be told a list.
    pub(super) fn owing_faces(&self) -> impl Iterator<Item = FaceId> + '_ {
        self.table.owing_faces()
    }

    /// Tell the face `face` what it is owed, as one list handed to `send`, which answers whether the
    /// face is owed it no longer. Whether the face is owed anything after.
    pub(super) fn tell(&mut self, face: FaceId, send: impl FnOnce(&[u8]) -> bool) -> bool {
        let table = &mut self.table;
        match self.owed.as_mut() {
            Some(space) => space.with(|room| table.tell(face, room, send)),
            None => table.owes_list(face),
        }
    }

    /// No face is told a list: the router speaks for the session on them.
    pub(super) fn forget_lists(&mut self) {
        self.table.forget_lists();
    }

    /// The dials owed, taken for the session's turn to begin each, under the hold it gives their
    /// place back in ([`Self::dials_begun`]): `None` when none is owed.
    fn take_dials(&mut self) -> Option<OwedSpace> {
        self.owed.take_if(|space| space.owes())
    }

    /// Each dial of `space` was begun, or needed none.
    fn dials_begun(&mut self, mut space: OwedSpace) {
        space.clear();
        self.owed = Some(space);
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
    /// locators the session's ports are bound to. What it owes the faces is marked under the same
    /// hold (`owe_lists`).
    pub(super) fn gossip_face_up(&mut self, face: FaceId, who: &GossipFace) {
        if let Some(gossip) = self.gossip.as_mut() {
            gossip.face_up(face, who, self.transport.links.listening());
        }
    }

    /// The face `face` went down: the session's gossip forgets it.
    pub(super) fn gossip_face_down(&mut self, face: FaceId) {
        if let Some(gossip) = self.gossip.as_mut() {
            gossip.face_down(face);
        }
    }

    /// `record`, a record the face `face` read, handed to the session's gossip: a node it named to
    /// dial owes the session's turn, and what it owes the faces is marked under the same hold
    /// (`owe_lists`).
    pub(super) fn hear_gossip(&mut self, face: FaceId, record: &InPlaceRecord<'_, '_>) {
        let Some(gossip) = self.gossip.as_mut() else {
            return;
        };
        gossip.heard(face, record);
        if gossip.owes_dials() {
            self.ledger.owe();
        }
    }

    /// Whether the session's gossip has anything for the session's turn to carry out: a node to
    /// dial, and, where nothing is kept of what a face is owed, a list to send.
    pub(super) fn gossip_owes(&self) -> bool {
        self.gossip.as_ref().is_some_and(|gossip| {
            gossip.owes_dials() || (cfg!(wz_told_at_once) && gossip.owes_lists())
        })
    }
}

/// Whether the session's gossip still owes the face at place `at` a list.
#[cfg(not(wz_told_at_once))]
pub(super) fn owes_list_at<L, C, Abi>(core: &EngineState<L, C, Abi>, at: usize) -> bool
where
    L: CoopLinks + 'static,
    C: ClockSource + 'static,
    Abi: EngineCallbacks,
{
    core.engine
        .gossip
        .as_ref()
        .filter(|gossip| gossip.owes_lists())
        .is_some_and(|gossip| {
            core.faces
                .face(at)
                .is_some_and(|place| gossip.owes_list(place.id))
        })
}

/// The lists the session's gossip owes, made debts of their faces under the hold that made them:
/// each such face marked as owing (`SessionTables::owe_face`), so whatever is decided next is
/// written to it after its list. None where the router speaks for the session on its faces, whose
/// own gossip tells them.
fn owe_lists<L, C, Abi>(core: &mut EngineState<L, C, Abi>)
where
    L: CoopLinks + 'static,
    C: ClockSource + 'static,
    Abi: EngineCallbacks,
{
    #[cfg(feature = "router")]
    let speaks = core.engine.speaks_on_faces();
    #[cfg(not(feature = "router"))]
    let speaks = true;
    let Some(gossip) = core
        .engine
        .gossip
        .as_mut()
        .filter(|gossip| gossip.owes_lists())
    else {
        return;
    };
    if !speaks {
        gossip.forget_lists();
        return;
    }
    #[cfg(not(wz_told_at_once))]
    for id in gossip.owing_faces() {
        if let Some((at, _)) = core.faces.placed().find(|(_, place)| place.id == id) {
            tables_mut(&mut core.app).owe_face(at);
        }
    }
    #[cfg(wz_told_at_once)]
    core.engine.ledger.owe();
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// What the session's gossip owes the faces, made their debts (`owe_lists`) and noted on each
    /// (`Self::note_owing`) under the hold `core` that made it, so no message sent after it, with a
    /// decision of its own or with none, overtakes a list.
    pub(super) fn gossip_owes_faces(&self, core: &mut EngineState<L, C, Abi>) {
        if core
            .engine
            .gossip
            .as_ref()
            .is_some_and(SessionGossip::owes_lists)
        {
            owe_lists(core);
            #[cfg(not(wz_told_at_once))]
            let _ = self.note_owing(core);
        }
    }

    /// Write the lists owed to those of `faces`, where a send found no room, that are owed one:
    /// whether any was. A send held behind a list alone finds its room once it is written, so it
    /// writes it as an operation that stands behind the declarations writes those, and waits for
    /// no turn of the reader: it may be the reader's own.
    #[cfg(all(wz_send_waits, not(wz_told_at_once)))]
    #[inline(never)]
    pub(super) fn tell_lists(&self, faces: &DroppedOn) -> bool {
        let mut told = false;
        let mut from = 0;
        while let Some(at) = faces.next_from(from) {
            from = at.saturating_add(1);
            let owes = self
                .direct
                .get(at)
                .is_some_and(direct::DirectRow::owes_told)
                && self.live().is_some_and(|live| owes_list_at(&live.0, at));
            if owes {
                told = true;
                #[cfg(wz_plans)]
                let _ = self.write_told_of(at, false, None);
            }
        }
        #[cfg(not(wz_plans))]
        if told {
            self.write_told();
        }
        told
    }

    /// Carry out what the session's gossip answered, with no face's slot held
    /// (`Self::session_turn`): each node it names that no face holds and no dial is under way to
    /// dialled at the first of its locators the session begins a dial to, and, where nothing is kept
    /// of what a face is owed, each list sent (`Self::carry_lists`). A node whose every locator is
    /// refused (too long, or the session holds as many faces as it admits) is not dialled, and is
    /// dialled when the gossip names it again.
    pub(super) fn carry_gossip(&self) {
        #[cfg(wz_told_at_once)]
        self.carry_lists();
        let Some(mut live) = self.live() else {
            return;
        };
        let core = &mut live.0;
        let Some(owed) = core
            .engine
            .gossip
            .as_mut()
            .and_then(SessionGossip::take_dials)
        else {
            return;
        };
        // The session's due is read off whether the gossip owes (`Timing::quiet_due_us`), which
        // this ends: uncounted, the let-go leaves the due owed at once, and the session's read
        // waits for nothing until something else moves.
        core.engine.ledger.moved();
        for dial in owed.dials() {
            self.dial_gossip_node(core, dial.zid(), dial.locators());
        }
        if let Some(gossip) = core.engine.gossip.as_mut() {
            gossip.dials_begun(owed);
        }
    }

    /// Send each face the list it is owed, as a send of this build's form is made: in its call, a
    /// link's room waited for there. A list whose link another send holds is owed still, for the
    /// session's next turn; one to a face that is not up is owed no more.
    #[cfg(wz_told_at_once)]
    pub(super) fn carry_lists(&self) {
        let _ = self.planned(|core, legs| {
            let Some(gossip) = core
                .engine
                .gossip
                .as_mut()
                .filter(|gossip| gossip.owes_lists())
            else {
                return;
            };
            core.engine.ledger.moved();
            let mut from = None;
            // Each face once, in the order of their numbers, so one owed still is not met again.
            loop {
                let next = gossip
                    .owing_faces()
                    .filter(|&id| from.is_none_or(|from| id > from))
                    .min();
                let Some(id) = next else {
                    break;
                };
                from = next;
                let wire = core
                    .faces
                    .placed()
                    .find(|(_, place)| place.id == id)
                    .and_then(|(_, place)| FaceRec::up_wire(place));
                let _ = gossip.tell(id, |list| {
                    wire.as_ref()
                        .is_none_or(|wire| legs.list(wire, list).is_some())
                });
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

    /// What `g` owes: each list with its face, taken by it, and each dial with its zid and locators,
    /// begun.
    type Carry = (Vec<(u64, Vec<u8>)>, Vec<(Vec<u8>, Vec<String>)>);

    fn carry(g: &mut SessionGossip) -> Carry {
        let faces: Vec<u64> = g.owing_faces().collect();
        let mut lists = Vec::new();
        for face in faces {
            let left = g.tell(face, |list| {
                lists.push((face, list.to_vec()));
                true
            });
            assert!(!left, "a list a face took is owed no more");
        }
        let mut dials = Vec::new();
        if let Some(owed) = g.take_dials() {
            dials.extend(owed.dials().map(|dial| {
                (
                    dial.zid().to_vec(),
                    dial.locators().map(ToString::to_string).collect(),
                )
            }));
            g.dials_begun(owed);
        }
        (lists, dials)
    }

    /// `list` read on the face `face` of `g` where its bytes lie, as a record's OAM hands it.
    fn hear(g: &mut SessionGossip, face: u64, list: &[u8]) {
        let view = LinkstateListView::decode(&mut SceCursor::new(list)).expect("a list");
        let table = &mut g.table;
        let space = g.owed.as_mut().expect("no turn is dialling");
        space.with(|owed| table.received(face, &view, owed));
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
            self.nodes[a].1.face_up(fa, &peer(nb), locators(na));
            self.nodes[b].1.face_up(fb, &peer(na), locators(nb));
            self.settle();
        }

        fn settle(&mut self) {
            for _ in 0..100 {
                if !self
                    .nodes
                    .iter()
                    .any(|(_, g)| g.owes_lists() || g.owes_dials())
                {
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
                        hear(&mut self.nodes[to].1, at, &list);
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

    /// A face that comes up is owed its list until it takes it, and once. A face with no zid is held
    /// and told nothing. Turned red by a `tell` that ends the debt of a face that took nothing, or
    /// one that keeps it after the list was taken.
    #[test]
    fn a_new_face_is_owed_its_list_until_it_takes_it() {
        let mut hub = gossip(1, shipped());
        assert!(
            !hub.owes_lists(),
            "CONTROL: nothing is owed before a face comes up"
        );
        let anonymous = GossipFace {
            zid: None,
            whatami_wire: Some(WIRE_PEER),
            remote_bound: None,
        };
        hub.face_up(9, &anonymous, locators(1));
        assert!(!hub.owes_lists(), "a face with no zid is told nothing");

        hub.face_up(10, &peer(2), locators(1));
        assert!(hub.owes_list(10) && !hub.owes_list(9));
        assert!(hub.tell(10, |_| false), "a face that took nothing is owed");
        assert!(hub.owes_list(10));
        assert!(!hub.tell(10, |list| !list.is_empty()), "and is told it");
        assert!(!hub.owes_lists());
    }

    /// A list written while dials are owed leaves them as they were, and the turn that begins them
    /// leaves none. Turned red by a list written over the dials, or dials begun twice.
    #[test]
    fn a_list_told_beside_owed_dials_leaves_them() {
        let mut hub = gossip(1, shipped());
        let mut b = gossip(2, shipped());
        b.face_up(7, &peer(1), locators(2));
        hub.face_up(1, &peer(2), locators(1));
        for (_, list) in carry(&mut b).0 {
            hear(&mut hub, 1, &list);
        }
        let _ = carry(&mut hub);
        hub.face_up(2, &peer(3), locators(1));

        let mut c = gossip(3, shipped());
        c.face_up(9, &peer(1), locators(3));
        for (_, list) in carry(&mut hub).0.iter().filter(|(face, _)| *face == 2) {
            hear(&mut c, 9, list);
        }
        assert!(c.owes_dials(), "CONTROL: a node to dial is named");
        assert!(c.owes_list(9), "CONTROL: beside the list the hub is owed");
        assert!(!c.tell(9, |_| true));
        let (lists, dials) = carry(&mut c);
        assert!(lists.is_empty());
        assert_eq!(dials, [(zid(2), locators(2))]);
        assert!(!c.owes_dials(), "begun once");
    }

    /// Lists forgotten are owed to no face (`forget_lists`): what the router's making leaves.
    #[test]
    fn lists_forgotten_are_owed_to_no_face() {
        let mut hub = gossip(1, shipped());
        hub.face_up(10, &peer(2), locators(1));
        assert!(hub.owes_lists(), "CONTROL");
        hub.forget_lists();
        assert!(!hub.owes_lists() && !hub.owes_list(10));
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
        g.face_up(43, &peer(5), locators(1));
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
        g.face_up(10, &peer(2), locators(1));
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
