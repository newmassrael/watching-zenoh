// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How a node gossips, as its document states it: `scouting/gossip/{enabled,target,autoconnect,
//! autoconnect_strategy,multihop}` resolved for the node's role. The policy and its one resolver
//! are the gossip core's (`wz_router_core::gossip`), which every engine runs and every reader of
//! a configuration resolves through; what this module adds is the document's keys as the keys the
//! resolver reads ([`GossipKeys`] for [`ZenohNodeConfig`]).

pub use wz_router_core::gossip::{
    default_autoconnect, default_target, GossipKeys, GossipPolicy, GossipTargetNamesClient,
};
use wz_router_core::gossip::{AutoConnectStrategies, WhatAmIMatcher};

use crate::zenoh_config::ZenohNodeConfig;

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

#[cfg(test)]
mod tests {
    use super::*;
    use wz_codecs::whatami::WhatAmI;

    /// The shipped policy is zenoh's, per role: a router or a peer gossips to routers and peers
    /// and a client to nobody; a router dials nobody and a peer or a client every role.
    #[test]
    fn the_shipped_policy_is_zenohs_for_each_role() {
        let rp = WhatAmIMatcher::empty().router().peer();
        let all = WhatAmIMatcher::empty().router().peer().client();
        for (role, target, autoconnect) in [
            (WhatAmI::Router, rp, WhatAmIMatcher::empty()),
            (WhatAmI::Peer, rp, all),
            (WhatAmI::Client, WhatAmIMatcher::empty(), all),
        ] {
            let policy = GossipPolicy::shipped(role);
            assert_eq!(policy.target, target, "{role:?}");
            assert_eq!(policy.autoconnect, autoconnect, "{role:?}");
            assert_eq!(policy.strategies, AutoConnectStrategies::default());
        }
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
            // Field by field, as a caller outside this crate builds the document.
            #[allow(clippy::field_reassign_with_default)]
            let mut config = ZenohNodeConfig::default();
            config.scout_gossip_target = Some(target);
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
