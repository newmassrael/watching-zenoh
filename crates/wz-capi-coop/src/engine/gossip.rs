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
use wz_router_core::gateway_handover::Asked;
#[cfg(feature = "router")]
use wz_router_core::gateway_handover::Handover;
use wz_router_core::gossip::rows::{
    FaceSeen, GossipCounts, GossipTable, OwedRoom as _, OwingTable,
};
#[cfg(feature = "router")]
use wz_router_core::gossip::GossipDial;
use wz_router_core::gossip::GossipPolicy;
use wz_router_core::heard_again::HeardAgain;
use wz_session_core::bounded::BoundedVec;
use wz_session_core::caps;
use wz_session_core::driver_loop::InPlaceRecord;
#[cfg(feature = "declare")]
use wz_session_core::driver_loop::LentDeclare;
use wz_session_core::extbound::Bound;
use wz_session_core::locator_directory::LocatorText;

// Which faces a message passes by while the session hands over to a new gateway.
pub(in crate::engine) mod gateways;

// The gossip held in the rows the session's plan lent, where what the peers add is held to the
// build's rows.
#[cfg(wz_gossip_rows)]
pub(crate) mod held;
#[cfg(wz_gossip_rows)]
use held::{DialRows, HeardCells, OwedSpace, Store};

// The gossip over a store that grows with the peers, where the build grows with them.
#[cfg(not(wz_gossip_rows))]
mod grown;
#[cfg(not(wz_gossip_rows))]
use grown::{DialRows, HeardCells, OwedSpace, Store};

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
            zid: self.zid.as_ref().map(SessionZid::as_slice_apart),
            whatami_wire: self.whatami_wire,
            remote_bound: self.remote_bound,
        }
    }

    /// The zid of the far end, where the handshake gave one.
    pub(super) fn zid(&self) -> Option<&SessionZid> {
        self.zid.as_ref()
    }
}

/// The gossip of one session: its table with the room it owes in, which the session's turn holds
/// while it dials what the table named, a hold no other sees, and the nodes a dial of the session's
/// gossip is under way to.
pub(crate) struct SessionGossip {
    table: OwingTable<Store, OwedSpace>,
    /// The nodes the session's gossip dials or dialled, a row each: a node the table names again
    /// while a dial to it is under way is not dialled a second time, one whose dial ends is dialled
    /// at its next locator ([`Self::dial_ended`]), and an open waits for the node of a row whichever
    /// end made the link to it ([`Self::connects`]). A row outlives its dial, and gives its place to
    /// a dial begun where none is left: as many as can be under way at once, a dial being a face and
    /// the session admitting each one `MAX_FACES` admits beside the dial role's.
    dialling: DialRows,
    /// The publications the session heard of late, by which it knows one that comes by two gateways.
    heard: HeardAgain<HeardCells>,
    /// Whether one can come by two links: the session is linked to a gateway and to another node.
    listens: bool,
}

/// A node the session's gossip dials or dialled ([`SessionGossip::dialling`]), with its last dial.
pub(crate) struct Dialling {
    zid: SessionZid,
    face: FaceId,
    /// How many of the node's locators come after the one dialled.
    left: u8,
    /// Whether the node was met: a link to it came up, or one the session dialled to it opened. It
    /// then stands, and what it ended of that link it ended for another between the two.
    met: bool,
    stands: DialStands,
}

/// Where a dial of the session's gossip stands ([`Dialling`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum DialStands {
    /// Its face has not come up, nor left the session.
    UnderWay,
    /// It ended, or its node was reached: nothing more is asked of it.
    Ended,
    /// It ended and the node is the router's to name again at the locators left: the router reads
    /// the lists of a session that routes, so the table holds no locator of it.
    #[cfg(feature = "router")]
    ToName,
    /// It ended, reaching the node or not, and the node is named again at the locators left: a
    /// session that holds more than one link to a peer goes through them all, so the node is
    /// dialled at them though a face holds it.
    #[cfg(wz_face_joins)]
    GoesOn,
}

impl DialStands {
    /// Where a dial that ended stands once its node is named again at the locators left.
    #[cfg(wz_face_joins)]
    const NAMED: Self = Self::GoesOn;
    #[cfg(not(wz_face_joins))]
    const NAMED: Self = Self::Ended;

    /// Where a dial that ended with locators left stands while the session's table names none of
    /// them.
    #[cfg(feature = "router")]
    const UNNAMED: Self = Self::ToName;
    #[cfg(not(feature = "router"))]
    const UNNAMED: Self = Self::Ended;
}

impl Dialling {
    /// Whether the dial is the one the face `face` was made for, still under way.
    fn is_of(&self, face: FaceId) -> bool {
        self.stands == DialStands::UnderWay && self.face == face
    }

    /// Whether the node is the router's to name again.
    #[cfg(feature = "router")]
    fn is_to_name(&self) -> bool {
        self.stands == DialStands::ToName
    }
}

impl SessionGossip {
    /// The gossip of a session with zid `zid` and role `whatami` under `policy`, as the ABI
    /// resolved it from its configuration, over `store`, owing into `owed`, keeping its
    /// dials in `dialling` and what it hears in `heard`: `None` for a session that does not gossip (no policy), for a client, which is a leaf no node is introduced to (the
    /// ABIs resolve a client's policy to none, as zenoh's client runs no gossip), for a zid the
    /// table cannot hold, and for a store with no row for the session's own node.
    fn over(
        zid: &[u8],
        whatami: WhatAmI,
        policy: Option<GossipPolicy>,
        store: Store,
        owed: OwedSpace,
        dialling: DialRows,
        heard: impl FnOnce() -> HeardCells,
    ) -> Option<Self> {
        if whatami == WhatAmI::Client {
            return None;
        }
        Some(Self {
            table: OwingTable::over(
                GossipTable::with_policy(store, zid, whatami, policy?)?,
                owed,
            ),
            dialling,
            heard: HeardAgain::over(heard()),
            listens: false,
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
        // The node the face reached is held now: a dial still under way to it is not waited on.
        for dial in self
            .dialling
            .iter_mut()
            .filter(|dial| who.zid() == Some(&dial.zid))
        {
            dial.met = true;
            dial.stands = DialStands::Ended;
        }
        self.tell_up(face, who, locators);
    }

    /// [`Self::face_up`] in a session that holds more than one link to a peer: the node is dialled
    /// at the locators after the one the face was dialled at, and another dial under way to it
    /// goes on, as its link joins the face.
    #[cfg(wz_face_joins)]
    fn face_up_walking<D: Display>(
        &mut self,
        face: FaceId,
        who: &GossipFace,
        locators: impl IntoIterator<Item = D>,
    ) {
        for dial in self
            .dialling
            .iter_mut()
            .filter(|dial| who.zid() == Some(&dial.zid))
        {
            dial.met = true;
        }
        self.tell_up(face, who, locators);
        self.dial_ended(face);
    }

    /// The table's half of a face that came up.
    fn tell_up<D: Display>(
        &mut self,
        face: FaceId,
        who: &GossipFace,
        locators: impl IntoIterator<Item = D>,
    ) {
        let table = self.table.table_mut();
        table.set_self_locators(locators);
        table.face_up(face, who.seen());
        self.listens = table.hears_twice();
    }

    /// The face `face` went down, and with it the node at its far end.
    pub(super) fn face_down(&mut self, face: FaceId) {
        let table = self.table.table_mut();
        table.face_down(face);
        self.listens = table.hears_twice();
    }

    /// The dial the face `face` was made for ended: the node is owed a dial at its next locator.
    /// A face that leaves the session ends a dial that reached no node.
    fn dial_ended(&mut self, face: FaceId) {
        let Some(dial) = self.dialling.iter_mut().find(|dial| dial.is_of(face)) else {
            return;
        };
        let told = self
            .table
            .dial_ended(dial.zid.as_slice_apart(), usize::from(dial.left));
        dial.stands = if dial.left == 0 {
            DialStands::Ended
        } else if told {
            DialStands::NAMED
        } else {
            DialStands::UNNAMED
        };
    }

    /// The link the dial the face `face` was made for opened, and its handshake is over: a node
    /// stands at the locator.
    fn dial_met(&mut self, face: FaceId) {
        if let Some(dial) = self.dialling.iter_mut().find(|dial| dial.is_of(face)) {
            dial.met = true;
        }
    }

    /// Whether the node `zid` is named for its dial to go on, told once: a node a face holds is
    /// dialled then alone.
    #[cfg(wz_face_joins)]
    fn goes_on(&mut self, zid: &[u8]) -> bool {
        let named = self
            .dialling
            .iter_mut()
            .find(|dial| dial.stands == DialStands::GoesOn && dial.zid.as_slice_apart() == zid);
        named.is_some_and(|dial| {
            dial.stands = DialStands::Ended;
            true
        })
    }

    /// `record`, a record the face `face` read, walked where it lies: what it changed the table owes
    /// the faces and names to dial. A record that is not a topology list, and one from a face the
    /// table holds no link for, is none of gossip's.
    pub(super) fn heard(&mut self, face: FaceId, record: &InPlaceRecord<'_, '_>) {
        if let Some(oam) = record.oam() {
            self.table.inbound(face, oam);
        }
    }

    /// Whether any node the table named, or the session's router, is still to be dialled.
    pub(super) fn owes_dials(&self) -> bool {
        #[cfg(feature = "router")]
        if self.dialling.iter().any(Dialling::is_to_name) {
            return true;
        }
        self.table.owes_dials()
    }

    /// Whether each node the table named was dialled, or is not to be.
    pub(super) fn rests(&self) -> bool {
        !self.owes_dials()
    }

    /// Whether the far end of the face `face` told this session a list since the face came up.
    pub(super) fn told_by(&self, face: FaceId) -> bool {
        self.table.table().told_by(face)
    }

    /// Whether `node` is one this gossip dials or dialled: a connector of the session, as zenoh
    /// names the one it adds as its gossip's dial begins by the node and not by a link to it
    /// (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `pub(crate) fn add_peer_connector_zid(&self, zid: ZenohIdProto) {`).
    pub(super) fn connects(&self, node: &SessionZid) -> bool {
        self.dialling.iter().any(|dial| dial.zid == *node)
    }

    /// Whether a node this gossip dialled was met and no dial to it is under way, while no link
    /// that is up reaches it, as `up` tells: it ended the session's link for its own, which is on
    /// its way. A node no locator of which opened a link is given up.
    pub(super) fn awaits(&self, up: impl Fn(&SessionZid) -> bool) -> bool {
        self.dialling
            .iter()
            .any(|dial| dial.met && dial.stands == DialStands::Ended && !up(&dial.zid))
    }

    /// The number of the session's own entry in its lists: the router made for the session numbers its
    /// own after it (`FaceRouter::number_lists_after`).
    #[cfg(feature = "router")]
    pub(super) fn own_number(&self) -> u64 {
        self.table.table().own_number()
    }

    /// Whether any face is still to be told a list.
    pub(super) fn owes_lists(&self) -> bool {
        self.table.table().owes_lists()
    }

    /// Whether the face `face` is still to be told a list.
    #[cfg(any(test, not(wz_told_at_once)))]
    pub(super) fn owes_list(&self, face: FaceId) -> bool {
        self.table.table().owes_list(face)
    }

    /// The faces still to be told a list.
    pub(super) fn owing_faces(&self) -> impl Iterator<Item = FaceId> + '_ {
        self.table.table().owing_faces()
    }

    /// Tell the face `face` what it is owed, as one list handed to `send`, which answers whether the
    /// face is owed it no longer. Whether the face is owed anything after.
    pub(super) fn tell(&mut self, face: FaceId, send: impl FnOnce(&[u8]) -> bool) -> bool {
        self.table.tell(face, send)
    }

    /// Whether a message of the session's passes by the face `face`, one of a new gateway, where it goes
    /// to the faces `goes` keeps: one of them is an older gateway's that was not told of it.
    fn left_out(&self, face: FaceId, goes: impl Fn(FaceId) -> bool) -> bool {
        self.table.table().left_out(face, goes)
    }

    /// Whether some face may be passed by ([`Self::left_out`]).
    fn hands_over(&self) -> bool {
        self.table.table().hands_over()
    }

    /// Whether a publication can come to the session by two links.
    fn hears_twice(&self) -> bool {
        self.listens
    }

    /// Whether any face is to be asked whether it holds what the session declares.
    pub(super) fn asks(&self) -> bool {
        self.table.table().asks()
    }

    /// The faces to be asked, once each was told it ([`Self::ask_gateway`]).
    #[cfg(not(wz_told_at_once))]
    pub(super) fn asking_faces(&self) -> impl Iterator<Item = FaceId> + '_ {
        self.table.table().asking_faces()
    }

    /// Ask the face `face`, which was told what the session declares, whether it holds it, where it is
    /// to be asked (`GossipTable::ask`): `send` sends the question under the Interest id it is
    /// handed, an entity id `number` takes, and answers whether the link took it, `None` where it had
    /// no room. Whether the face is owed the question still.
    pub(super) fn ask_gateway(
        &mut self,
        face: FaceId,
        number: impl FnOnce() -> Option<EntityId>,
        send: impl FnOnce(u64) -> Option<bool>,
    ) -> bool {
        self.table.table_mut().ask(face, || {
            let Some(id) = number().map(u64::from) else {
                return Asked::Never;
            };
            match send(id) {
                Some(true) => Asked::Under(id),
                Some(false) => Asked::Never,
                None => Asked::NoRoom,
            }
        })
    }

    /// Where the face `face` stands in a handing over to a new gateway (`GossipTable::handover`).
    #[cfg(feature = "router")]
    pub(super) fn handover(&self, face: FaceId) -> Handover {
        self.table.table().handover(face)
    }

    /// No face is told a list: the router speaks for the session on them.
    pub(super) fn forget_lists(&mut self) {
        self.table.table_mut().forget_lists();
    }

    /// The dials owed, taken for the session's turn to begin each, under the hold it gives their
    /// place back in ([`Self::dials_begun`]): `None` when none is owed.
    fn take_dials(&mut self) -> Option<OwedSpace> {
        self.table.take_dials()
    }

    /// The next node whose dial ended that the router is to name again, and at how many of its
    /// locators, the last ones.
    #[cfg(feature = "router")]
    fn take_ended(&mut self) -> Option<(SessionZid, usize)> {
        let ended = self.dialling.iter_mut().find(|dial| dial.is_to_name())?;
        ended.stands = DialStands::NAMED;
        Some((ended.zid, usize::from(ended.left)))
    }

    /// Each dial of `space` was begun, or needed none.
    fn dials_begun(&mut self, space: OwedSpace) {
        self.table.dials_begun(space);
    }

    /// Whether the node `zid` is to be dialled now: not while a dial of this gossip to it is under
    /// way, which it is until its face comes up or leaves the session.
    pub(super) fn wants_dial(&mut self, zid: &[u8]) -> bool {
        let dial = self
            .dialling
            .iter_mut()
            .find(|dial| dial.zid.as_slice_apart() == zid);
        dial.is_none_or(|dial| {
            // The node named anew is dialled at every locator it is named with.
            #[cfg(feature = "router")]
            if dial.is_to_name() {
                dial.stands = DialStands::Ended;
            }
            dial.stands == DialStands::Ended
        })
    }

    /// A dial to the node `zid` was begun as the face `face`, `left` of its locators after the one
    /// dialled. A dial is a face the session admits, so the rows hold every one under way: where none
    /// is left, the dial takes the row of a node no dial is under way to, one given up first.
    pub(super) fn dialled(&mut self, zid: &[u8], face: FaceId, left: usize) {
        let Ok(zid) = SessionZid::new(zid) else {
            return;
        };
        let dial = Dialling {
            zid,
            face,
            left: u8::try_from(left).unwrap_or(u8::MAX),
            met: false,
            stands: DialStands::UnderWay,
        };
        if let Some(row) = self.dialling.iter_mut().find(|row| row.zid == zid) {
            *row = Dialling {
                met: row.met,
                ..dial
            };
            return;
        }
        let Err(full) = self.dialling.push(dial) else {
            return;
        };
        let spent = self
            .dialling
            .iter_mut()
            .filter(|row| row.stands == DialStands::Ended)
            .min_by_key(|row| row.met);
        if let Some(row) = spent {
            *row = full.0;
        }
    }

    /// The graph this session holds, as the text an admin space answers a `linkstate` query with.
    pub(crate) fn graph_text(&self) -> String {
        let mut text = String::new();
        self.table.table().write_graph(&mut text);
        text
    }

    /// What the table's bounds refused so far.
    pub(crate) fn counts(&self) -> GossipCounts {
        self.table.table().counts()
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
        let Some(gossip) = self.gossip.as_mut() else {
            return;
        };
        #[cfg(wz_face_joins)]
        if self.transport.peer_links.is_some() {
            gossip.face_up_walking(face, who, self.transport.port_locators());
            if gossip.owes_dials() {
                self.ledger.owe();
            }
            return;
        }
        gossip.face_up(face, who, self.transport.port_locators());
    }

    /// The face `face` went down: the session's gossip forgets it.
    pub(super) fn gossip_face_down(&mut self, face: FaceId) {
        if let Some(gossip) = self.gossip.as_mut() {
            gossip.face_down(face);
        }
    }

    /// The handshake of the link of the face `face`, dialled to a node by its name, is over: the
    /// session's gossip is told the node was met, where the dial was its own.
    pub(super) fn gossip_dial_met(&mut self, face: FaceId) {
        if let Some(gossip) = self.gossip.as_mut() {
            gossip.dial_met(face);
        }
    }

    /// The face `face` leaves the session, or its link joined the face of its node: a dial of the
    /// session's gossip it was owes the session's turn the node's next locator.
    pub(super) fn gossip_dial_ended(&mut self, face: FaceId) {
        if let Some(gossip) = self.gossip.as_mut() {
            gossip.dial_ended(face);
            if gossip.owes_dials() {
                self.ledger.owe();
            }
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

    /// Whether `sample`, a publication the face `face` read, came by another face first.
    pub(super) fn heard_again(&mut self, face: FaceId, sample: &SampleRef<'_>) -> bool {
        self.gossip.as_mut().is_some_and(|gossip| {
            let put = sample.kind == wz_session_core::sample::SampleKind::Put;
            gossip.listens
                && sample
                    .name()
                    .is_some_and(|name| gossip.heard.again(face, sample.keyexpr, put, name))
        })
    }

    /// `declare`, a Declare the face `face` read, handed to the session's gossip: whether it is the
    /// Final of the question the face was asked behind what the session declares, which numbers its
    /// next entity `next`.
    #[cfg(feature = "declare")]
    pub(super) fn hear_gateway(
        &mut self,
        face: FaceId,
        declare: LentDeclare<'_, '_, '_>,
        next: Option<EntityId>,
    ) -> bool {
        self.gossip.as_mut().is_some_and(|gossip| {
            let declared = |question| numbered_after(question, next);
            gossip.table.declared(face, declare.view(), declared)
        })
    }
}

/// Whether the session's gossip has anything for the session's turn to carry out: a node to dial,
/// and, where nothing is kept of what a face is owed, a list to send, or a question to a face once
/// every face was told what the session declares.
pub(super) fn gossip_owes<L, C, Abi>(core: &EngineState<L, C, Abi>) -> bool
where
    L: CoopLinks + 'static,
    C: ClockSource + 'static,
    Abi: EngineCallbacks,
{
    core.engine.gossip.as_ref().is_some_and(|gossip| {
        gossip.owes_dials()
            || (cfg!(wz_told_at_once)
                && (gossip.owes_lists()
                    || (gossip.asks() && core.faces.faces().all(|face| face.replay.finished()))))
    })
}

/// Whether the session, which numbers its next entity `next`, numbered one after the question
/// `question`, an entity id it took.
pub(super) fn numbered_after(question: u64, next: Option<EntityId>) -> bool {
    next.map(u64::from) != question.checked_add(1)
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

/// The oldest face whose list the session's gossip owes, younger than the face `after` and older
/// than the one at place `than`, each left out where it is `None`: its number and its place.
#[cfg(not(wz_told_at_once))]
fn oldest_owed_list<L, C, Abi>(
    core: &EngineState<L, C, Abi>,
    after: Option<FaceId>,
    than: Option<usize>,
) -> Option<(FaceId, usize)>
where
    L: CoopLinks + 'static,
    C: ClockSource + 'static,
    Abi: EngineCallbacks,
{
    let gossip = core.engine.gossip.as_ref()?;
    let than = than
        .and_then(|at| core.faces.face(at))
        .map(|place| place.id);
    core.faces
        .placed()
        .map(|(at, place)| (place.id, at))
        .filter(|&(id, _)| {
            after.is_none_or(|after| id > after)
                && than.is_none_or(|than| id < than)
                && gossip.owes_list(id)
        })
        .min()
}

/// The lists the session's gossip owes, and the questions behind the declarations, made debts of
/// their faces under the hold that made them: each such face marked as owing (`SessionTables::owe_face`), so whatever is decided next is
/// written to it after its list. None where the router tells the faces' peers for the session, whose
/// own gossip tells them.
fn owe_lists<L, C, Abi>(core: &mut EngineState<L, C, Abi>)
where
    L: CoopLinks + 'static,
    C: ClockSource + 'static,
    Abi: EngineCallbacks,
{
    #[cfg(feature = "router")]
    let speaks = core.engine.tells_faces();
    #[cfg(not(feature = "router"))]
    let speaks = true;
    let Some(gossip) = core
        .engine
        .gossip
        .as_mut()
        .filter(|gossip| gossip.owes_lists() || gossip.asks())
    else {
        return;
    };
    if !speaks {
        gossip.forget_lists();
        return;
    }
    #[cfg(not(wz_told_at_once))]
    for id in gossip.owing_faces().chain(gossip.asking_faces()) {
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
    /// decision of its own or with none, overtakes a list. What the session's messages ask of its
    /// gateways is told under the same hold (`Self::tell_gateways`).
    pub(super) fn gossip_owes_faces(&self, core: &mut EngineState<L, C, Abi>) {
        if core
            .engine
            .gossip
            .as_ref()
            .is_some_and(|gossip| gossip.owes_lists() || gossip.asks())
        {
            owe_lists(core);
            #[cfg(not(wz_told_at_once))]
            let _ = self.note_owing(core);
        }
        self.tell_gateways(core);
    }

    /// How many faces the session's gossip still owes a list.
    #[cfg(all(
        test,
        feature = "threads",
        feature = "model",
        wz_plans,
        not(wz_told_at_once)
    ))]
    pub(crate) fn lists_owed(&self) -> usize {
        self.live().map_or(0, |live| {
            let gossip = live.0.engine.gossip.as_ref();
            gossip.map_or(0, |gossip| gossip.owing_faces().count())
        })
    }

    /// Write every list owed where one of `faces`, where a send found no room, is owed one
    /// (`Self::tell_older_lists`): whether any was. A send held behind a list alone finds its room
    /// once it is written, so it writes it as an operation that stands behind the declarations
    /// writes those, and waits for no turn of the reader: it may be the reader's own.
    #[cfg(all(wz_send_waits, not(wz_told_at_once)))]
    #[inline(never)]
    pub(super) fn tell_lists(&self, faces: &DroppedOn) -> bool {
        let mut from = 0;
        while let Some(at) = faces.next_from(from) {
            from = at.saturating_add(1);
            let owes = self
                .direct
                .get(at)
                .is_some_and(direct::DirectRow::owes_told)
                && self.live().is_some_and(|live| owes_list_at(&live.0, at));
            if owes {
                self.tell_older_lists(None);
                return true;
            }
        }
        false
    }

    /// Write the list each face older than the one at place `than` is owed, or every face where it
    /// is `None`, from the oldest. A new face's sends are held until its own list is written, and
    /// what goes to its node may reach an older face's at once, which carries it on by the lists it
    /// holds: written before the new face's, no older face's list comes after what the new one is
    /// sent. Each link is asked for room once, so one with none holds no face back. A place another
    /// send holds is waited for, as that send waits for no room while it holds it
    /// (`Self::write_leg_on`); passed over, the list would come after what the same send tells the
    /// new face next. A place the program keeps across its own calls (`transmit-hold`) is tried.
    #[cfg(not(wz_told_at_once))]
    #[inline(never)]
    pub(super) fn tell_older_lists(&self, than: Option<usize>) {
        #[cfg(all(wz_plans, wz_transmit_hold))]
        let wait = self.transmit_holder.load(Ordering::Acquire) == 0;
        #[cfg(all(wz_plans, not(wz_transmit_hold)))]
        let wait = true;
        let mut after = None;
        loop {
            let owed = self
                .live()
                .and_then(|live| oldest_owed_list(&live.0, after, than));
            let Some((id, at)) = owed else {
                return;
            };
            after = Some(id);
            #[cfg(wz_plans)]
            let _ = self.write_told_of(at, wait, None);
            #[cfg(not(wz_plans))]
            self.write_told_at(at);
        }
    }

    /// Whether the session gossips, and so holds a face's sends back behind the lists it owes.
    #[cfg(all(wz_send_waits, not(wz_one_link), not(wz_told_at_once)))]
    pub(super) fn gossips(&self) -> bool {
        self.live()
            .is_some_and(|live| live.0.engine.gossip.is_some())
    }

    /// Carry out what the session's gossip answered, with no face's slot held
    /// (`Self::session_turn`): each node it names that no face holds and no dial is under way to
    /// dialled at the first of its locators the session begins a dial to, and, where nothing is kept
    /// of what a face is owed, each list sent (`Self::carry_lists`). A dial that ends without
    /// reaching the node owes one at the locators after it. A node whose every locator is refused
    /// (too long, or the session holds as many faces as it admits) is not dialled, and is dialled
    /// when the gossip names it again.
    pub(super) fn carry_gossip(&self) {
        #[cfg(feature = "router")]
        self.name_ended_dials();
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
    /// session's next turn; one to a face that is not up is owed no more. A new gateway that was told
    /// what the session declares is asked whether it holds it, as a list is sent.
    #[cfg(wz_told_at_once)]
    pub(super) fn carry_lists(&self) {
        let _ = self.planned_with(None, |core, legs| {
            let Some(gossip) = core
                .engine
                .gossip
                .as_mut()
                .filter(|gossip| gossip.owes_lists() || gossip.asks())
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
            for place in core.faces.faces() {
                if !place.replay.finished() {
                    continue;
                }
                if let Some(wire) = FaceRec::up_wire(place) {
                    let _ = gossip.ask_gateway(
                        place.id,
                        || tables_mut(&mut core.app).take_entity_id(),
                        |question| legs.ask_gateway(&wire, question),
                    );
                }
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

    /// Have the router name each node whose dial ended at the locators after the one dialled, for
    /// the session's dial of what it named (`Self::dial_router_named`). The router is asked with
    /// nothing of the session held.
    #[cfg(feature = "router")]
    fn name_ended_dials(&self) {
        let next = || {
            let mut live = self.live()?;
            let engine = &mut live.0.engine;
            let ended = engine.gossip.as_mut()?.take_ended()?;
            engine.ledger.moved();
            Some(ended)
        };
        while let Some((zid, left)) = next() {
            if let Some(router) = self.router() {
                router.name_rest_to_dial(zid.as_slice_apart(), left);
            }
        }
    }

    /// Dial the node `zid` at the first of `locators` the session begins a dial to, unless a face
    /// holds it or a dial of the session's gossip is under way to it, under the session's lock
    /// `core`. A locator one of the session's own endpoints names is left to the session's dial of
    /// it, which may not have reached the node yet, as upstream's gossip connects to none of the
    /// locators its configuration's endpoints name (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `.filter(|l| !configured_locators.contains(l))`): dialled again, the node would be held by
    /// two faces, and every message between the two nodes carried twice. A session that holds more
    /// than one link to a peer comes back here for the locators after it once each dial ended, and
    /// dials those that give the node's face a link it holds none of (`Self::repeats_link`).
    fn dial_gossip_node<'l>(
        &self,
        core: &mut EngineState<L, C, Abi>,
        zid: &[u8],
        locators: impl IntoIterator<Item = &'l str>,
    ) {
        let held = core.faces.placed().any(|(_, place)| {
            FaceRec::sent_to(place)
                .and_then(|facts| facts.peer.as_ref())
                .is_some_and(|peer| peer.as_slice() == zid)
        });
        let Some(gossip) = core.engine.gossip.as_mut() else {
            return;
        };
        #[cfg(wz_face_joins)]
        let passed_over = !gossip.goes_on(zid) && held;
        #[cfg(not(wz_face_joins))]
        let passed_over = held;
        if passed_over || !gossip.wants_dial(zid) {
            return;
        }
        // Dialled for the node, as upstream's gossip connects through `connect_peer`.
        let node = wz_session_core::credential_identity::zid_from_wire(zid);
        let mut locators = locators.into_iter();
        let begun = locators.find_map(|locator| {
            if core.engine.transport.endpoints.dials_locator(locator) {
                return None;
            }
            #[cfg(wz_face_joins)]
            if self.repeats_link(core, zid, locator) {
                return None;
            }
            let named = LocatorText::try_from(locator).ok()?;
            self.dial_named(core, &named, node).ok()
        });
        if let (Some(face), Some(gossip)) = (begun, core.engine.gossip.as_mut()) {
            gossip.dialled(zid, face, locators.count());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DialRows, GossipFace, SessionGossip};
    use alloc::collections::BTreeMap;
    use alloc::string::{String, ToString};
    use alloc::vec;
    use alloc::vec::Vec;
    use sce_forge_runtime::codec::SceCursor;
    use wz_codecs::linkstate_list::LinkstateListView;
    use wz_codecs::whatami::WhatAmIMatcher;
    use wz_router_core::gossip::rows::OwedRoom as _;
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
        g.table.received(face, &view);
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

    /// A node a dial is under way to is not dialled again until the dial's face leaves the session
    /// or a face comes up to the node. Turned red by a `dial_ended` that keeps the entry of a face
    /// that left, or a `wants_dial` that never refuses.
    #[test]
    fn a_node_is_dialled_once_while_its_dial_stands() {
        let mut g = gossip(1, shipped());
        assert!(g.wants_dial(&zid(5)), "CONTROL: nothing under way");
        g.dialled(&zid(5), 40, 0);
        assert!(!g.wants_dial(&zid(5)), "the dial stands");
        assert!(g.wants_dial(&zid(6)), "another node");
        g.dial_ended(41);
        assert!(!g.wants_dial(&zid(5)), "another face left");
        g.dial_ended(40);
        assert!(g.wants_dial(&zid(5)), "the dial's face left");

        g.dialled(&zid(5), 42, 0);
        g.face_up(43, &peer(5), locators(1));
        assert!(g.wants_dial(&zid(5)), "the node came up on another face");
    }

    /// A node the gossip dialled is a connector whichever link to it is kept: once the dial's face
    /// came up, once another did, and once the dial's link opened and was ended, which an open waits
    /// past until a link to the node is up. A node no locator of which opened a link is given up and
    /// waited for no longer, and one never dialled is no connector. Turned red by a row that goes with
    /// its dial (`SessionGossip::connects`), or by an `awaits` that reads no `met`.
    #[test]
    fn a_node_dialled_is_a_connector_past_its_dial() {
        let node = |n: u8| SessionZid::new(&zid(n)).expect("a zid");
        let none = |_: &SessionZid| false;
        let mut g = gossip(1, shipped());
        g.face_up(9, &peer(4), locators(1));
        assert!(!g.connects(&node(4)), "CONTROL: it dialled the session");

        g.dialled(&zid(5), 40, 0);
        assert!(g.connects(&node(5)) && !g.awaits(none), "under way");
        g.dial_ended(40);
        assert!(!g.awaits(none), "no link opened: given up");

        g.dialled(&zid(5), 41, 0);
        g.dial_met(41);
        g.dial_ended(41);
        assert!(g.connects(&node(5)) && g.awaits(none), "ended by the node");
        assert!(!g.awaits(|up| *up == node(5)), "its own link is up");
        g.face_up(42, &peer(5), locators(1));
        assert!(g.connects(&node(5)), "by the link of its own");

        g.dialled(&zid(6), 43, 0);
        g.face_up(43, &peer(6), locators(1));
        assert!(g.connects(&node(6)), "by the dial's link");
    }

    /// The rows hold every dial under way however many nodes were dialled before: a dial begun where
    /// no row is left takes one of a node given up, and of one met where none was. Turned red by a
    /// dial that is dropped there, which would let its node be dialled twice.
    #[test]
    fn a_dial_begun_takes_the_row_of_a_node_no_dial_is_under_way_to() {
        let zid_of = |n: usize| [[0xee; 8], (n as u64).to_be_bytes()].concat();
        let node = |n: usize| SessionZid::new(&zid_of(n)).expect("a zid");
        let mut g = gossip(1, shipped());
        for n in 0..DialRows::ROWS {
            g.dialled(&zid_of(n), n as u64, 0);
            if n != 1 {
                g.dial_met(n as u64);
            }
            g.dial_ended(n as u64);
        }
        let past = u64::MAX;
        g.dialled(&zid(5), past - 1, 0);
        assert!(!g.wants_dial(&zid(5)), "the dial stands");
        assert!(!g.connects(&node(1)), "in the row of the one given up");
        assert!(g.connects(&node(0)), "CONTROL: one met keeps its row");
        g.dialled(&zid(6), past, 0);
        assert!(
            !g.wants_dial(&zid(6)) && !g.wants_dial(&zid(5)),
            "both stand"
        );
    }

    /// The dial of a node ended before the node was reached: it is owed a dial at the locators after
    /// the one dialled, and none where that was its last, or where the node came up meanwhile.
    /// Turned red by a `dial_ended` that names the node at every locator again, or at none.
    #[test]
    fn a_dial_that_ended_owes_the_nodes_locators_after_it() {
        let [first, second] = ["tcp/10.0.0.2:1", "tcp/10.0.0.2:2"];
        let told = || {
            let mut hub = gossip(1, shipped());
            hub.face_up(1, &peer(3), locators(1));
            let mut named = gossip(2, shipped());
            named.face_up(0, &peer(1), [first, second]);
            hub.face_up(2, &peer(2), locators(1));
            for (_, list) in carry(&mut named).0 {
                hear(&mut hub, 2, &list);
            }
            let mut g = gossip(3, shipped());
            g.face_up(9, &peer(1), locators(3));
            for (_, list) in carry(&mut hub).0.iter().filter(|(face, _)| *face == 1) {
                hear(&mut g, 9, list);
            }
            g
        };
        let named = |at: &[&str]| {
            (
                zid(2),
                at.iter().map(ToString::to_string).collect::<Vec<_>>(),
            )
        };

        let mut g = told();
        assert_eq!(carry(&mut g).1, [named(&[first, second])], "CONTROL: both");
        g.dialled(&zid(2), 40, 1);
        g.dial_ended(40);
        assert_eq!(carry(&mut g).1, [named(&[second])], "the one after it");
        g.dialled(&zid(2), 41, 0);
        g.dial_ended(41);
        assert!(!g.owes_dials(), "that was the last");

        let mut g = told();
        let _ = carry(&mut g);
        g.dialled(&zid(2), 40, 1);
        g.face_up(43, &peer(2), locators(3));
        g.dial_ended(40);
        assert!(!g.owes_dials(), "the node is held");
    }

    /// A node the table holds no locator of is the router's to name again, at as many of its last
    /// locators as were left, once its dial ended: not while the dial stands, nor where none was
    /// left, nor once a face came up to it or it was named anew. Turned red by a `dial_ended` that
    /// forgets a node the table does not hold, or an `owes_dials` that reads the table alone.
    #[cfg(feature = "router")]
    #[test]
    fn a_node_the_router_named_is_named_again_once_its_dial_ended() {
        let five = SessionZid::new(&zid(5)).expect("a zid");
        let mut g = gossip(1, shipped());
        g.dialled(&zid(5), 40, 2);
        assert!(!g.owes_dials() && g.take_ended().is_none(), "it stands");
        g.dial_ended(40);
        assert!(g.owes_dials(), "the dial ended");
        assert_eq!(g.take_ended(), Some((five, 2)));
        assert!(!g.owes_dials() && g.take_ended().is_none(), "taken once");

        g.dialled(&zid(5), 41, 0);
        g.dial_ended(41);
        assert!(!g.owes_dials(), "none was left");

        g.dialled(&zid(5), 42, 1);
        g.dial_ended(42);
        g.face_up(43, &peer(5), locators(1));
        assert!(!g.owes_dials(), "the node is held");

        g.dialled(&zid(6), 44, 1);
        g.dial_ended(44);
        assert!(g.wants_dial(&zid(6)), "named anew, it is dialled");
        assert!(!g.owes_dials(), "at what it is named with");
    }

    /// Where a node takes more than one link, a dial of it that brought its face up owes the
    /// locators after its own, as one that ended without reaching it does, and another dial under
    /// way to the node is kept. The node is then dialled though a face holds it, once for each such
    /// naming, and one a list names while no dial of it ended is not. Turned red by a face that
    /// forgets the dials under way to its node, or by a naming that is told twice.
    #[cfg(wz_face_joins)]
    #[test]
    fn a_node_is_named_at_its_other_locators_while_its_face_stands() {
        let mut g = gossip(1, shipped());
        assert!(!g.goes_on(&zid(5)), "CONTROL: no dial of it ended");
        g.dialled(&zid(5), 40, 2);
        assert!(!g.goes_on(&zid(5)), "it stands");
        g.face_up_walking(41, &peer(5), locators(1));
        assert!(!g.wants_dial(&zid(5)), "another dial goes on");
        g.face_up_walking(40, &peer(5), locators(1));
        #[cfg(feature = "router")]
        {
            let five = SessionZid::new(&zid(5)).expect("a zid");
            assert_eq!(g.take_ended(), Some((five, 2)), "the router names it");
            assert!(g.goes_on(&zid(5)), "it is dialled though held");
        }
        assert!(!g.goes_on(&zid(5)), "told once");
        assert!(g.wants_dial(&zid(5)), "no dial of it is under way");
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
