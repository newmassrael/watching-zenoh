// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The gossip plane of a peer on the tokio engine: `wz-router-core`'s sans-I/O [`GossipCore`]
//! behind a lock, posting the nodes it names to the accept loop's dials.
//!
//! The rules (what a new link is told, what a received list changes and passes on, which nodes
//! are worth dialling, and the policy `scouting/gossip` resolves to) are the core's, so the
//! cooperative engine runs the same ones. This module is what is the tokio engine's: the lock, the
//! dial channel, the identity a session's handshake gives a face, and the keys zenoh's document
//! states ([`GossipKeys`] for [`ZenohNodeConfig`]).
//!
//! The peer node's `RouterForwarder` runs the same graph in its north region with the whole
//! routing mesh around it. This is the part of that which a session that routes nothing needs, so a
//! session that only wants to be introduced does not carry the mesh.

use std::sync::{Mutex, MutexGuard, PoisonError};

use wz_codecs::whatami::WhatAmIMatcher;
use wz_routing_graph::{AutoConnectStrategies, WhatAmI};
use wz_runtime_core::TimeSource;
use wz_session_core::link::SessionRuntime;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::session_actions::SessionLinkActions;

pub use wz_router_core::gossip::{
    default_autoconnect, default_target, Effects, FaceIdentity, GossipCore, GossipDial, GossipKeys,
    GossipPolicy, GossipTargetNamesClient, Outbound, StatedGossipKeys,
};

use crate::accept_loop::{DialIntent, DialIntentOrigin, DialIntentSender};
use crate::zenoh_config::ZenohNodeConfig;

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

/// zenoh's document states the keys of `scouting/gossip` as the reader read them.
impl GossipKeys for ZenohNodeConfig {
    fn gossip_enabled(&self) -> Option<bool> {
        self.scout_gossip_enabled
    }

    fn gossip_target(&self) -> Option<WhatAmIMatcher> {
        self.scout_gossip_target
    }

    fn gossip_autoconnect(&self) -> Option<WhatAmIMatcher> {
        self.scout_gossip_autoconnect
    }

    fn gossip_autoconnect_strategy(&self) -> Option<AutoConnectStrategies> {
        self.scout_gossip_autoconnect_strategy
    }

    fn gossip_multihop(&self) -> Option<bool> {
        self.scout_gossip_multihop
    }
}

/// A [`GossipCore`] behind a lock, posting the nodes it learns to dial.
///
/// The lock is held for the decision and released before anything is sent or posted, so a host
/// that sends under a lock of its own never holds this one across it.
pub struct GossipPlane {
    core: Mutex<GossipCore>,
    dials: DialIntentSender,
}

impl GossipPlane {
    /// A plane for a node with `self_zid` and role `whatami`, posting its dials to `dials`.
    /// `None` when `self_zid` is not one the graph can hold.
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
        Some(Self {
            core: Mutex::new(GossipCore::with_policy(self_zid, whatami, policy)?),
            dials,
        })
    }

    fn core(&self) -> MutexGuard<'_, GossipCore> {
        // A panic under this lock leaves the graph as the panic found it, which is still a
        // graph; refusing every later face would turn one bad list into a session that never
        // meets anyone.
        self.core.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// See [`GossipCore::set_self_locators`].
    pub fn set_self_locators(&self, locators: Vec<String>) {
        self.core().set_self_locators(locators);
    }

    /// See [`GossipCore::graph_text`].
    pub fn graph_text(&self) -> String {
        self.core().graph_text()
    }

    /// A face came up. The messages to send are returned; the dials are posted.
    pub fn face_up(&self, face: u64, who: &FaceIdentity) -> Vec<Outbound> {
        let effects = self.core().face_up(face, who);
        self.post(effects)
    }

    /// A face went down.
    pub fn face_down(&self, face: u64) {
        self.core().face_down(face);
    }

    /// The network messages that arrived on `face`: every topology list among them is taken in.
    /// The messages to send are returned; the dials are posted.
    pub fn inbound(&self, face: u64, messages: &[NetworkMessage]) -> Vec<Outbound> {
        let mut sends = Vec::new();
        for message in messages {
            let effects = self.core().inbound(face, message);
            sends.extend(self.post(effects));
        }
        sends
    }

    /// Post the dials of `effects` and hand back its messages.
    fn post(&self, effects: Effects) -> Vec<Outbound> {
        for GossipDial { zid, locators } in effects.dials {
            // An unbounded send that fails means the session is closing and nothing drains the
            // dials any more; there is nothing to do with the node then.
            let _ = self.dials.send(DialIntent {
                zid,
                locators,
                origin: DialIntentOrigin::Gossip,
            });
        }
        effects.sends
    }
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

    /// A node the core names is posted to the accept loop as gossip's dial, with the zid and
    /// the locators the core named.
    #[test]
    fn a_named_node_is_posted_as_gossips_dial() {
        let (dials, mut posted) = tokio::sync::mpsc::unbounded_channel();
        let plane = GossipPlane::new(&zid(1), WhatAmI::Peer, dials).expect("a zid");
        let named = GossipDial {
            zid: zid(3),
            locators: vec!["tcp/10.0.0.3:7447".to_owned()],
        };
        let sends = plane.post(Effects {
            sends: Vec::new(),
            dials: vec![named.clone()],
        });
        assert!(sends.is_empty());
        let dial = posted.try_recv().expect("the node is posted");
        assert_eq!(
            (dial.zid, dial.locators, dial.origin),
            (named.zid, named.locators, DialIntentOrigin::Gossip)
        );
    }

    /// A config that turns gossip off resolves to no policy, whatever else it states; one that
    /// states nothing resolves to the shipped policy; one that states a key replaces that key
    /// alone, a stated empty set staying the instruction "nobody".
    #[test]
    fn a_config_resolves_to_the_policy_it_states_key_by_key() {
        let mut config = ZenohNodeConfig::default();
        assert_eq!(
            GossipPolicy::resolve(&config, WhatAmI::Peer),
            Ok(Some(GossipPolicy::shipped(WhatAmI::Peer))),
            "an unstated config is zenoh's defaults"
        );

        config.scout_gossip_autoconnect = Some(WhatAmIMatcher::empty());
        config.scout_gossip_autoconnect_strategy = Some(AutoConnectStrategies::Unique(
            wz_routing_graph::AutoConnectStrategy::GreaterZid,
        ));
        let policy = GossipPolicy::resolve(&config, WhatAmI::Peer)
            .expect("no client in the target")
            .expect("gossip is on");
        assert_eq!(
            policy.autoconnect,
            WhatAmIMatcher::empty(),
            "stated empty is nobody"
        );
        assert_eq!(
            policy.strategies,
            AutoConnectStrategies::Unique(wz_routing_graph::AutoConnectStrategy::GreaterZid)
        );
        assert_eq!(
            policy.target,
            GossipPolicy::shipped(WhatAmI::Peer).target,
            "the key not stated keeps its shipped value"
        );

        config.scout_gossip_enabled = Some(false);
        assert_eq!(
            GossipPolicy::resolve(&config, WhatAmI::Peer),
            Ok(None),
            "off is off, whatever else is stated"
        );
        config.scout_gossip_enabled = Some(true);
        assert!(GossipPolicy::resolve(&config, WhatAmI::Peer).is_ok_and(|p| p.is_some()));
    }

    /// A target that names `client` is refused, as the real library refuses to open one; a
    /// target that names no client, however narrow, is not.
    #[test]
    fn a_target_that_names_clients_is_refused() {
        let resolved = |target: WhatAmIMatcher| {
            let config = ZenohNodeConfig {
                scout_gossip_target: Some(target),
                ..ZenohNodeConfig::default()
            };
            GossipPolicy::resolve(&config, WhatAmI::Peer)
        };
        assert_eq!(
            resolved(WhatAmIMatcher::empty().peer().client()),
            Err(GossipTargetNamesClient)
        );
        assert!(resolved(WhatAmIMatcher::empty().router()).is_ok());
        assert!(
            resolved(WhatAmIMatcher::empty()).is_ok(),
            "tell nobody is an instruction a node may be given"
        );
    }
}
