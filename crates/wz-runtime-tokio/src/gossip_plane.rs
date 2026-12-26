// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The gossip plane of a peer on the tokio engine: `wz-router-core`'s gossip table over the store
//! that grows with the peers (`GrowingGossipStore`) behind a lock, posting the nodes it names to the
//! accept loop's dials.
//!
//! The rules (what a new link is told, what a received list changes and passes on, which nodes
//! are worth dialling, and the policy `scouting/gossip` resolves to) are the table's, so the
//! cooperative engine runs the same ones. This module is what is the tokio engine's: the lock, the
//! dial channel, the messages the lists the table owes go out in, and the identity a session's
//! handshake gives a face. The keys zenoh's document states are read into the table's policy by
//! the configuration's reader (`wz_open_plan::gossip_policy`).
//!
//! The peer node's `RouterForwarder` runs the same exchange in its north region with the whole
//! routing mesh around it. This is the part of that which a session that routes nothing needs, so a
//! session that only wants to be introduced does not carry the mesh.

use std::sync::{Mutex, MutexGuard, PoisonError};

use sce_forge_runtime::codec::SceCursor;
use wz_codecs::linkstate_list::LinkstateListView;
use wz_router_core::gateway_handover::Asked;
use wz_router_core::gossip::rows::{GossipTable, GrowingGossipStore, Owed, OwedDials};
use wz_routing_graph::WhatAmI;
use wz_runtime_core::TimeSource;
use wz_session_core::link::SessionRuntime;
use wz_session_core::linkstate_oam::{
    linkstate_oam_owned_of, try_parse_linkstate_oam, LinkstateOam,
};
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::session_actions::SessionLinkActions;
use wz_session_core::transport_profile::owned::OamOwned;

pub use wz_router_core::gossip::{
    default_autoconnect, default_target, FaceIdentity, GossipDial, GossipKeys, GossipPolicy,
    GossipTargetNamesClient, StatedGossipKeys,
};

use crate::accept_loop::{DialIntent, DialIntentOrigin, DialIntentSender};

/// The identity the session behind `actions` negotiated with its far end.
pub fn face_identity<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
) -> FaceIdentity {
    FaceIdentity {
        zid: actions.peer_zid(),
        whatami_wire: actions.peer_whatami_wire(),
        remote_bound: actions.peer_remote_bound(),
    }
}

/// One message for a face to send: a list the table owes, in the OAM that carries it.
#[derive(Debug)]
pub struct Outbound {
    /// The face, by the id the host brought it up under.
    pub face: u64,
    /// The topology message, ready to go out as a network message.
    pub oam: OamOwned,
}

impl Outbound {
    /// The message in the form a session sends.
    pub fn into_message(self) -> NetworkMessage {
        NetworkMessage::Oam(self.oam)
    }
}

/// The gossip table of a node behind a lock, posting the nodes it names to dial.
///
/// The lock is held for the decision and released before anything is sent or posted, so a host
/// that sends under a lock of its own never holds this one across it.
pub struct GossipPlane {
    table: Mutex<GossipTable<GrowingGossipStore>>,
    dials: DialIntentSender,
}

impl GossipPlane {
    /// A plane for a node with `self_zid` and role `whatami`, posting its dials to `dials`.
    /// `None` when `self_zid` is not one a node holds.
    pub fn new(self_zid: &[u8], whatami: WhatAmI, dials: DialIntentSender) -> Option<Self> {
        Self::with_policy(self_zid, whatami, GossipPolicy::shipped(whatami), dials)
    }

    /// [`Self::new`] under a policy a config stated.
    pub fn with_policy(
        self_zid: &[u8],
        whatami: WhatAmI,
        policy: GossipPolicy,
        dials: DialIntentSender,
    ) -> Option<Self> {
        let table = GossipTable::with_policy(GrowingGossipStore::new(), self_zid, whatami, policy)?;
        Some(Self {
            table: Mutex::new(table),
            dials,
        })
    }

    fn table(&self) -> MutexGuard<'_, GossipTable<GrowingGossipStore>> {
        // A panic under this lock leaves the table as the panic found it, which is still a
        // table; refusing every later face would turn one bad list into a session that never
        // meets anyone.
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Where this node can be reached: the locators that ride every entry it sends about itself.
    pub fn set_self_locators(&self, locators: Vec<String>) {
        self.table()
            .set_self_locators(locators.iter().map(String::as_str));
    }

    /// The graph this node holds, as the text its admin space answers a `linkstate` query with.
    pub fn graph_text(&self) -> String {
        let mut text = String::new();
        self.table().write_graph(&mut text);
        text
    }

    /// A face came up. The messages to send are returned.
    pub fn face_up(&self, face: u64, who: &FaceIdentity) -> Vec<Outbound> {
        let mut table = self.table();
        table.face_up(face, who.seen());
        take_lists(&mut table)
    }

    /// A face went down.
    pub fn face_down(&self, face: u64) {
        self.table().face_down(face);
    }

    /// The network messages that arrived on `face`: every topology list among them is taken in.
    /// The messages to send are returned; the dials are posted.
    pub fn inbound(&self, face: u64, messages: &[NetworkMessage]) -> Vec<Outbound> {
        let mut owed = Vec::new();
        for message in messages {
            let NetworkMessage::Oam(oam) = message else {
                continue;
            };
            let LinkstateOam::Decoded(list) = try_parse_linkstate_oam(oam) else {
                continue;
            };
            // The table walks a list where its bytes lie; an owned message holds it decoded.
            let bytes = list.encode_to_vec();
            let Ok(view) = LinkstateListView::decode(&mut SceCursor::new(&bytes)) else {
                continue;
            };
            self.table()
                .received(face, &view, &mut Owed::growing(&mut owed));
        }
        self.post(&owed);
        take_lists(&mut self.table())
    }

    /// Post the dials `owed` names.
    fn post(&self, owed: &[u8]) {
        for dial in OwedDials::of(owed) {
            // An unbounded send that fails means the session is closing and nothing drains the
            // dials any more; there is nothing to do with the node then.
            let _ = self.dials.send(DialIntent {
                zid: dial.zid().to_vec(),
                locators: dial.locators().map(String::from).collect(),
                origin: DialIntentOrigin::Gossip,
            });
        }
    }
}

/// The messages that carry what `table` owes its faces, one for each. A list the codec cannot
/// carry is not sent: a node that cannot be told rather than one that is lied to.
fn take_lists(table: &mut GossipTable<GrowingGossipStore>) -> Vec<Outbound> {
    // This engine asks no new gateway whether it holds what the session declares: each is let in at
    // once, as upstream lets it.
    let asking: Vec<u64> = table.asking_faces().collect();
    for face in asking {
        table.ask(face, || Asked::Never);
    }
    let faces: Vec<u64> = table.owing_faces().collect();
    let mut sends = Vec::with_capacity(faces.len());
    let mut room = Vec::new();
    for face in faces {
        table.tell(face, &mut Owed::growing(&mut room), |list| {
            match linkstate_oam_owned_of(list) {
                Ok(oam) => sends.push(Outbound { face, oam }),
                Err(err) => {
                    wz_session_core::diag_debug!("gossip: a topology list did not encode: {err:?}");
                }
            }
            true
        });
    }
    sends
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIRE_PEER: u8 = 1;

    fn zid(n: u8) -> Vec<u8> {
        vec![n; 16]
    }

    fn identity(zid: &[u8], wire: u8) -> FaceIdentity {
        FaceIdentity {
            zid: Some(zid.to_vec()),
            whatami_wire: Some(wire),
            remote_bound: None,
        }
    }

    /// The plane turns a network message into the same decision, and ignores what is not
    /// gossip: a list that decodes is taken in, any other message is passed over.
    #[test]
    fn the_plane_takes_in_topology_lists_and_nothing_else() {
        let (dials, mut posted) = tokio::sync::mpsc::unbounded_channel();
        let hub = GossipPlane::new(&zid(1), WhatAmI::Peer, dials).expect("a zid");
        hub.set_self_locators(vec!["tcp/10.0.0.1:7447".to_owned()]);
        let b = GossipPlane::new(
            &zid(2),
            WhatAmI::Peer,
            tokio::sync::mpsc::unbounded_channel().0,
        )
        .expect("a zid");
        b.set_self_locators(vec!["tcp/10.0.0.2:7447".to_owned()]);

        let to_b = hub.face_up(10, &identity(&zid(2), WIRE_PEER));
        let to_hub = b.face_up(20, &identity(&zid(1), WIRE_PEER));
        assert!(!to_b.is_empty() && !to_hub.is_empty(), "a link is told");

        // What B told the hub is taken in and the hub passes on nothing it has no one to tell.
        let messages: Vec<NetworkMessage> =
            to_hub.into_iter().map(Outbound::into_message).collect();
        let passed_on = hub.inbound(10, &messages);
        assert!(
            passed_on.iter().all(|out| out.face == 10),
            "the hub holds one face and answers on it only"
        );
        assert!(
            posted.try_recv().is_err(),
            "the hub is told of no node it does not have a link to"
        );
        // A message that is not an OAM is not gossip's.
        assert!(hub.inbound(10, &[]).is_empty());
    }

    /// A hub that holds a face to B tells C of B when C comes up, and C's plane posts B to the
    /// accept loop as gossip's dial, with the zid and the locators B stated. Turned red by a plane
    /// that drops a dial the table owes, or posts it under another origin.
    #[test]
    fn a_named_node_is_posted_as_gossips_dial() {
        let quiet = || tokio::sync::mpsc::unbounded_channel().0;
        let hub = GossipPlane::new(&zid(1), WhatAmI::Peer, quiet()).expect("a zid");
        hub.set_self_locators(vec!["tcp/10.0.0.1:7447".to_owned()]);
        let b = GossipPlane::new(&zid(2), WhatAmI::Peer, quiet()).expect("a zid");
        b.set_self_locators(vec!["tcp/10.0.0.2:7447".to_owned()]);
        let (dials, mut posted) = tokio::sync::mpsc::unbounded_channel();
        let c = GossipPlane::new(&zid(3), WhatAmI::Peer, dials).expect("a zid");

        let _ = hub.face_up(10, &identity(&zid(2), WIRE_PEER));
        let to_hub: Vec<NetworkMessage> = b
            .face_up(20, &identity(&zid(1), WIRE_PEER))
            .into_iter()
            .map(Outbound::into_message)
            .collect();
        let _ = hub.inbound(10, &to_hub);
        let to_c: Vec<NetworkMessage> = hub
            .face_up(11, &identity(&zid(3), WIRE_PEER))
            .into_iter()
            .filter(|out| out.face == 11)
            .map(Outbound::into_message)
            .collect();
        let _ = c.face_up(30, &identity(&zid(1), WIRE_PEER));
        let _ = c.inbound(30, &to_c);
        let dial = posted.try_recv().expect("B is posted");
        assert_eq!(
            (dial.zid, dial.locators, dial.origin),
            (
                zid(2),
                vec!["tcp/10.0.0.2:7447".to_owned()],
                DialIntentOrigin::Gossip
            )
        );
    }
}
