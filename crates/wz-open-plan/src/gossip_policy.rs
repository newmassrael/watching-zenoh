// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How a node gossips, as its document states it: `scouting/gossip/{enabled,target,autoconnect,
//! autoconnect_strategy,multihop}` resolved for the node's role. The plane that runs the gossip
//! is an engine's (`wz_runtime_tokio::gossip_plane`); what the document asks of it is read here.

use wz_codecs::whatami::{WhatAmI, WhatAmIMatcher};
use wz_routing_graph::AutoConnectStrategies;

use crate::zenoh_config::ZenohNodeConfig;

/// The roles a node of role `whatami` gossips to: `scouting/gossip/target`'s shipped default
/// (`commons/zenoh-config/src/defaults.rs` @ `pub mod gossip {`), a router or a peer for a
/// router or a peer and nobody for a client.
pub const fn default_target(whatami: WhatAmI) -> WhatAmIMatcher {
    match whatami {
        WhatAmI::Router | WhatAmI::Peer => WhatAmIMatcher::empty().router().peer(),
        WhatAmI::Client => WhatAmIMatcher::empty(),
    }
}

/// The roles a node of role `whatami` dials when gossip names them:
/// `scouting/gossip/autoconnect`'s shipped default, which is nobody for a router and every
/// role for a peer or a client. The tie-break under it is `always`.
pub const fn default_autoconnect(whatami: WhatAmI) -> WhatAmIMatcher {
    match whatami {
        WhatAmI::Router => WhatAmIMatcher::empty(),
        WhatAmI::Peer | WhatAmI::Client => WhatAmIMatcher::empty().router().peer().client(),
    }
}

/// How a node gossips: whom it sends topology to, whom it dials when gossip names a node, and the
/// tie-break applied to that dial. The three values `scouting/gossip/{target,autoconnect,
/// autoconnect_strategy}` give a node of one role; whether the node gossips at all is the
/// caller's (`scouting/gossip/enabled`), and is answered by holding a plane or not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GossipPolicy {
    /// The roles a face may be sent topology as. A face of another role is held and told
    /// nothing, though what it sends is still taken in.
    pub target: WhatAmIMatcher,
    /// The roles dialled when gossip names them.
    pub autoconnect: WhatAmIMatcher,
    /// The tie-break per role dialled.
    pub strategies: AutoConnectStrategies,
    /// Whether the graph floods the nodes it learns of past the next hop (`scouting/gossip/
    /// multihop`): a node then hears of the peers two links away, with the locators to dial them,
    /// and not only of its neighbours.
    pub multihop: bool,
}

/// A config's gossip target names `client`, which upstream refuses when the node opens
/// (`"client" is not allowed as gossip target`): a client is a leaf and is never sent topology.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GossipTargetNamesClient;

impl core::fmt::Display for GossipTargetNamesClient {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("\"client\" is not allowed as gossip target")
    }
}

impl GossipPolicy {
    /// zenoh's shipped policy for a node of role `whatami`: the three defaults above.
    pub fn shipped(whatami: WhatAmI) -> Self {
        Self {
            target: default_target(whatami),
            autoconnect: default_autoconnect(whatami),
            strategies: AutoConnectStrategies::default(),
            multihop: false,
        }
    }

    /// The policy `config` states for a node of role `whatami`, or `None` when it says gossip is
    /// off. A key the document does not state takes its shipped value, and a stated empty set
    /// is kept as the instruction it is. A target that names `client` is refused, as the real
    /// library refuses to open a session with one.
    pub fn resolve(
        config: &ZenohNodeConfig,
        whatami: WhatAmI,
    ) -> Result<Option<Self>, GossipTargetNamesClient> {
        if config.scout_gossip_enabled == Some(false) {
            return Ok(None);
        }
        let shipped = Self::shipped(whatami);
        let policy = Self {
            target: config.scout_gossip_target.unwrap_or(shipped.target),
            autoconnect: config
                .scout_gossip_autoconnect
                .unwrap_or(shipped.autoconnect),
            strategies: config
                .scout_gossip_autoconnect_strategy
                .unwrap_or(shipped.strategies),
            multihop: config.scout_gossip_multihop.unwrap_or(shipped.multihop),
        };
        if policy.target.matches(WhatAmI::Client) {
            return Err(GossipTargetNamesClient);
        }
        Ok(Some(policy))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
