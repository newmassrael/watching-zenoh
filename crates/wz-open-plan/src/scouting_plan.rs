// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a node does with multicast scouting, as its document states it: the group, the
//! interface, the hop limit, the windows and the roles it connects to and answers. The sockets and
//! the windows are an engine's (`wz_capi_core::scouting_node`); what the document asks of them
//! is read here.

use std::net::IpAddr;
use std::time::Duration;

use wz_codecs::whatami::{WhatAmI, WhatAmIMatcher};
use wz_routing_graph::{AutoConnect, AutoConnectStrategies, Zid};

use wz_router_core::gossip::SCOUTING_DELAY_MS;

use crate::node_defaults::scout_multicast_socket;
use crate::zenoh_config::ZenohNodeConfig;

/// `scouting/timeout`'s default, in milliseconds; `scouting/delay`'s is [`SCOUTING_DELAY_MS`].
const TIMEOUT_DEFAULT_MS: u64 = 3000;

/// `scouting/multicast/autoconnect`'s default for a node of role `whatami`: a router connects
/// to nobody a scout finds, a peer or a client to a router, a peer or a client
/// (`commons/zenoh-config/src/defaults.rs` @ `pub mod autoconnect {`).
fn default_autoconnect(whatami: WhatAmI) -> WhatAmIMatcher {
    match whatami {
        WhatAmI::Router => WhatAmIMatcher::empty(),
        WhatAmI::Peer | WhatAmI::Client => WhatAmIMatcher::empty().router().peer().client(),
    }
}

/// What a session does with multicast scouting, resolved from its config.
///
/// Every field is a value the config states or zenoh's shipped default for it
/// (`commons/zenoh-config/src/defaults.rs` @ `pub mod multicast {`); the host that reads the
/// config resolves them, so this crate holds no reading of its own.
#[derive(Clone, Debug)]
pub struct ScoutingPlan {
    /// The group scouts go to: `scouting/multicast/address`, of either family.
    pub group: IpAddr,
    /// Its port.
    pub port: u16,
    /// `scouting/multicast/interface`, `None` for upstream's `"auto"`.
    pub interface: Option<String>,
    /// `scouting/multicast/ttl`, `None` for the OS default (one subnet).
    pub ttl: Option<u32>,
    /// `scouting/delay`: how long a peer's open waits for its first scouted connection.
    pub delay: Duration,
    /// `scouting/timeout`: how long a client with nothing to dial scouts before it fails.
    pub timeout: Duration,
    /// `scouting/multicast/autoconnect` for this node's role: which roles it opens a session to
    /// when they answer. EMPTY is a real instruction (a router's default) and means it scouts
    /// for nobody.
    pub matcher: WhatAmIMatcher,
    /// `scouting/multicast/autoconnect_strategy`: the tie-break per discovered role.
    pub strategies: AutoConnectStrategies,
    /// `scouting/multicast/listen` for this node's role: whether it ANSWERS a Scout, so that
    /// another node can find it. Upstream's default is on for all three roles
    /// (`commons/zenoh-config/src/defaults.rs` @ `pub mod listen {`).
    pub answers: bool,
}

/// The group and port `scouting/multicast/address` names, zenoh's default for an unstated one, or
/// the refusal of one that is not a socket address: the one reading of the key, which `z_scout`
/// reads it by too ([`scout_multicast_socket`]).
fn group_of(node: &ZenohNodeConfig) -> Result<(IpAddr, u16), ScoutingConfigError> {
    scout_multicast_socket(node.scout_multicast_address.as_deref())
        .map(|socket| (socket.ip(), socket.port()))
        .map_err(|text| ScoutingConfigError::Address(text.to_owned()))
}

/// The group a config named is not one this node can scout on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScoutingConfigError {
    /// `scouting/multicast/address` is not a socket address (`<ipv4>:<port>` or
    /// `[<ipv6>]:<port>`), so it is refused by name and not scouted on as a different group.
    Address(String),
}

impl ScoutingPlan {
    /// Whether this node looks for anyone at all.
    pub fn scouts(&self) -> bool {
        !self.matcher.is_empty()
    }

    /// The plan a node of role `whatami` with this config follows, or `None` when it scouts not
    /// at all because `scouting/multicast/enabled` is off.
    ///
    /// Every key left unstated takes zenoh's shipped default, which at the pinned version is:
    /// `224.0.0.224:7446`, interface `auto`, `scouting/delay` 500 ms, `scouting/timeout`
    /// 3000 ms, and autoconnect to routers, peers AND clients for a peer or a client and to
    /// nobody for a router, each under the `always` tie-break
    /// (`commons/zenoh-config/src/defaults.rs` @ `pub mod scouting {`).
    pub fn resolve(
        node: &ZenohNodeConfig,
        whatami: WhatAmI,
    ) -> Result<Option<Self>, ScoutingConfigError> {
        if !node.multicast_scouting {
            return Ok(None);
        }
        let (group, port) = group_of(node)?;
        let matcher = node
            .scout_multicast_autoconnect
            .unwrap_or_else(|| default_autoconnect(whatami));
        Ok(Some(Self {
            group,
            port,
            interface: node
                .scout_multicast_interface
                .clone()
                .filter(|iface| iface != "auto"),
            ttl: node.scout_multicast_ttl,
            delay: Duration::from_millis(node.scouting_delay_ms.unwrap_or(SCOUTING_DELAY_MS)),
            timeout: Duration::from_millis(node.scouting_timeout_ms.unwrap_or(TIMEOUT_DEFAULT_MS)),
            matcher,
            strategies: node
                .scout_multicast_autoconnect_strategy
                .unwrap_or_default(),
            answers: node.scout_multicast_listen.unwrap_or(true),
        }))
    }

    /// The plan of a scout a program asks for, as upstream's `scout(what, config)` reads its
    /// config (`zenoh/src/api/scouting.rs` @ `zenoh_config::defaults::scouting::multicast::address`): the group, the interface and
    /// the hop limit the config states or zenoh's default for each, and NOTHING ELSE of it.
    /// Whether the config enables multicast scouting is a session's question, which `scout` does
    /// not ask; and a scout has no delay, no timeout, no tie-break and no role to answer for.
    /// `what` is the roles it asks for, in the API form.
    pub fn for_scout(node: &ZenohNodeConfig, what: u8) -> Result<Self, ScoutingConfigError> {
        let (group, port) = group_of(node)?;
        let mut matcher = WhatAmIMatcher::empty();
        for role in [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client] {
            if what & role.to_api() != 0 {
                matcher = match role {
                    WhatAmI::Router => matcher.router(),
                    WhatAmI::Peer => matcher.peer(),
                    WhatAmI::Client => matcher.client(),
                };
            }
        }
        Ok(Self {
            group,
            port,
            interface: node
                .scout_multicast_interface
                .clone()
                .filter(|iface| iface != "auto"),
            ttl: node.scout_multicast_ttl,
            delay: Duration::from_millis(SCOUTING_DELAY_MS),
            timeout: Duration::from_millis(TIMEOUT_DEFAULT_MS),
            matcher,
            strategies: AutoConnectStrategies::default(),
            answers: false,
        })
    }

    /// Whether a node of zid `own` connects to the node of zid `found` and role `whatami` that
    /// answered its Scout: the role is one `scouting/multicast/autoconnect` names and the
    /// tie-break `scouting/multicast/autoconnect_strategy` gives that role passes, as zenoh's
    /// `AutoConnect::should_autoconnect` decides it (`zenoh/src/net/common.rs` @
    /// `pub(crate) fn should_autoconnect(&self, to: ZenohIdProto, what: WhatAmI) -> bool {`).
    /// A node never connects to itself, as zenoh's `connect_peer` passes its own zid over
    /// (`zenoh/src/net/runtime/orchestrator.rs` @ `if zid != &manager.zid() {`).
    pub fn admits(&self, own: &[u8], found: &[u8], whatami: WhatAmI) -> bool {
        let own = Zid::from_slice(own);
        let found = Zid::from_slice(found);
        own != found
            && AutoConnect::with_strategies(own, self.matcher, self.strategies)
                .should_autoconnect(found, whatami)
    }

    /// The Scout's `what` byte: the roles asked for, in the API form
    /// (`Router=1 | Peer=2 | Client=4`).
    pub fn what(&self) -> u8 {
        [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client]
            .into_iter()
            .filter(|role| self.matcher.matches(*role))
            .fold(0u8, |bits, role| bits | role.to_api())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;
    use wz_codecs::whatami::WhatAmI as Role;

    fn resolved(node: &ZenohNodeConfig, role: Role) -> ScoutingPlan {
        ScoutingPlan::resolve(node, role)
            .expect("the config resolves")
            .expect("scouting is on")
    }

    /// A config that states nothing about scouting resolves to zenoh's shipped defaults, per role:
    /// the group `224.0.0.224:7446`, interface `auto`, a 500 ms delay and a 3 s timeout, and
    /// autoconnect to routers, peers AND clients for a peer or a client and to nobody for a
    /// router. The expected values are read off the pinned upstream's `scouting` defaults
    /// (`commons/zenoh-config/src/defaults.rs` @ `pub const delay: u64 = 500;`) and not off this
    /// crate.
    #[test]
    fn an_unstated_config_takes_zenohs_shipped_defaults_per_role() {
        let node = ZenohNodeConfig::default();
        for role in [Role::Peer, Role::Client] {
            let plan = resolved(&node, role);
            assert_eq!(
                (plan.group, plan.port),
                (IpAddr::V4(Ipv4Addr::new(224, 0, 0, 224)), 7446)
            );
            assert_eq!(plan.interface, None);
            assert_eq!(plan.ttl, None);
            assert_eq!(plan.delay, Duration::from_millis(500));
            assert_eq!(plan.timeout, Duration::from_millis(3000));
            assert!(plan.scouts());
            // router (1) | peer (2) | client (4)
            assert_eq!(plan.what(), 7, "a {role:?} asks for every role");
            assert!(
                plan.answers,
                "a {role:?} answers a Scout unless told not to"
            );
        }
        let router = resolved(&node, Role::Router);
        assert!(!router.scouts(), "a router connects to nobody it finds");
        assert_eq!(router.what(), 0);
        assert!(
            router.answers,
            "a router connects to nobody and is still found: `listen` is on for all three roles"
        );
    }

    /// Each stated key replaces its default, and `"auto"` is no interface.
    #[test]
    fn a_stated_config_replaces_each_default() {
        let mut node = ZenohNodeConfig {
            scout_multicast_address: Some(String::from("224.0.0.231:7511")),
            scout_multicast_interface: Some(String::from("lo")),
            scout_multicast_ttl: Some(3),
            scouting_delay_ms: Some(40),
            scouting_timeout_ms: Some(70),
            scout_multicast_autoconnect: Some(WhatAmIMatcher::empty().router()),
            scout_multicast_listen: Some(false),
            ..ZenohNodeConfig::default()
        };
        let plan = resolved(&node, Role::Peer);
        assert!(
            !plan.answers,
            "`scouting/multicast/listen: false` is honoured"
        );
        assert_eq!(
            (plan.group, plan.port),
            (IpAddr::V4(Ipv4Addr::new(224, 0, 0, 231)), 7511)
        );
        assert_eq!(plan.interface.as_deref(), Some("lo"));
        assert_eq!(plan.ttl, Some(3));
        assert_eq!(plan.delay, Duration::from_millis(40));
        assert_eq!(plan.timeout, Duration::from_millis(70));
        assert_eq!(plan.what(), 1, "routers alone");

        node.scout_multicast_interface = Some(String::from("auto"));
        assert_eq!(resolved(&node, Role::Peer).interface, None);
    }

    /// A node connects to a node of a role its autoconnect names, under that role's tie-break, and
    /// never to itself: `greater-zid` toward peers admits a lesser zid and refuses a greater one,
    /// `always` toward routers admits either, and a client is refused where the matcher leaves it
    /// out. Turned red by a tie-break read for the wrong role, a comparison turned around, or a node
    /// that admits its own Hello.
    #[test]
    fn a_found_node_is_connected_to_as_the_autoconnect_keys_say() {
        let node = ZenohNodeConfig {
            scout_multicast_autoconnect: Some(WhatAmIMatcher::empty().router().peer()),
            scout_multicast_autoconnect_strategy: Some(AutoConnectStrategies::PerTarget {
                to_router: Some(wz_routing_graph::AutoConnectStrategy::Always),
                to_peer: Some(wz_routing_graph::AutoConnectStrategy::GreaterZid),
                to_client: None,
            }),
            ..ZenohNodeConfig::default()
        };
        let plan = resolved(&node, Role::Peer);
        let own = [0x50u8];
        assert!(plan.admits(&own, &[0x40], Role::Peer));
        assert!(!plan.admits(&own, &[0x60], Role::Peer));
        assert!(plan.admits(&own, &[0x60], Role::Router));
        assert!(!plan.admits(&own, &[0x40], Role::Client));
        assert!(
            !plan.admits(&own, &[0x50, 0x00], Role::Router),
            "a node admitted itself"
        );
    }

    /// An EMPTY autoconnect is an instruction and not an absence: it is what a router's config
    /// resolves to, and it means the node looks for nobody, whatever its role.
    #[test]
    fn an_empty_autoconnect_scouts_for_nobody() {
        let node = ZenohNodeConfig {
            scout_multicast_autoconnect: Some(WhatAmIMatcher::empty()),
            ..ZenohNodeConfig::default()
        };
        assert!(!resolved(&node, Role::Client).scouts());
    }

    /// An IPv6 group is a plan like any other: the family is the group's, and the port follows it.
    #[test]
    fn an_ipv6_group_resolves_to_a_plan() {
        let node = ZenohNodeConfig {
            scout_multicast_address: Some(String::from("[ff05::231]:7511")),
            ..ZenohNodeConfig::default()
        };
        let plan = resolved(&node, Role::Peer);
        assert_eq!(
            (plan.group, plan.port),
            (IpAddr::from([0xff05, 0, 0, 0, 0, 0, 0, 0x231]), 7511)
        );
    }

    /// A scout a program asks for reads the group, the interface and the hop limit of a config
    /// and nothing else of it: not whether multicast scouting is on (a session's question), and
    /// the roles are the ones it asks for. A group that is not a socket address is refused by name.
    #[test]
    fn a_scout_a_program_asks_for_reads_the_group_and_not_whether_scouting_is_on() {
        let mut node = ZenohNodeConfig {
            multicast_scouting: false,
            scout_multicast_address: Some(String::from("224.0.0.231:7511")),
            scout_multicast_interface: Some(String::from("auto")),
            scout_multicast_ttl: Some(3),
            ..ZenohNodeConfig::default()
        };
        let plan = ScoutingPlan::for_scout(&node, 1 | 2).expect("a plan");
        assert_eq!(
            (plan.group, plan.port),
            (IpAddr::V4(Ipv4Addr::new(224, 0, 0, 231)), 7511)
        );
        assert_eq!((plan.interface.as_deref(), plan.ttl), (None, Some(3)));
        assert_eq!(plan.what(), 1 | 2, "routers and peers, not clients");
        assert_eq!(ScoutingPlan::for_scout(&node, 4).unwrap().what(), 4);
        assert_eq!(
            ScoutingPlan::for_scout(&ZenohNodeConfig::default(), 2)
                .unwrap()
                .port,
            7446,
            "an unstated group is zenoh's"
        );
        node.scout_multicast_address = Some(String::from("not-an-address"));
        assert_eq!(
            ScoutingPlan::for_scout(&node, 2).err(),
            Some(ScoutingConfigError::Address(String::from("not-an-address")))
        );
    }

    /// With multicast scouting off there is no plan, and a group that is not a socket address is
    /// refused by name and not replaced by another.
    #[test]
    fn scouting_off_is_no_plan_and_an_unusable_group_is_refused() {
        let mut node = ZenohNodeConfig {
            multicast_scouting: false,
            ..ZenohNodeConfig::default()
        };
        assert!(ScoutingPlan::resolve(&node, Role::Peer)
            .expect("resolves")
            .is_none());

        node.multicast_scouting = true;
        for text in ["not-an-address", "224.0.0.224", "ff02::1:7446"] {
            node.scout_multicast_address = Some(text.to_owned());
            assert_eq!(
                ScoutingPlan::resolve(&node, Role::Peer).err(),
                Some(ScoutingConfigError::Address(text.to_owned())),
                "`{text}` is not a group and port"
            );
        }
    }
}
