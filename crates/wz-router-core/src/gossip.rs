// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The gossip of a peer, sans-I/O: how two nodes that each hold a link to a third come to dial
//! each other.
//!
//! zenoh's peer runs it by default, its config's gossip switch being on, and it is the whole of
//! what introduces peers when multicast scouting reaches nobody: a node that opens a link tells the
//! node at the far end every node it knows and where each can be reached, and passes on what it
//! learns of a neighbour to the others it holds (`zenoh/src/net/protocol/gossip.rs` @
//! `pub(crate) fn add_link(`). A node that learns of a peer it has no link to, and whose role its
//! autoconnect policy admits, dials it (`zenoh/src/net/protocol/gossip.rs` @
//! `if self.autoconnect.should_autoconnect(zid, whatami) {`).
//!
//! The rules are one body, the table of [`rows`]: told that a face came up, went down, or that a
//! list arrived, it answers what to send on which face and which nodes to dial, with no I/O, no
//! lock and no `std`, over rows a store holds, fixed where a build holds what its peers add to
//! its rows and growing where it grows with them. An engine holds one under its own lock, sends
//! the lists it owes on its faces and dials the nodes: the cooperative engine's session, and the
//! tokio engine's `gossip_plane`. This module is what is around the table: the policy a
//! configuration's `scouting/gossip` keys resolve to ([`GossipPolicy::resolve`], the one resolver
//! every reader of a configuration calls), which faces gossip takes ([`takes_face_of`]), and the
//! identity a face's handshake gives it.
//!
//! A router's peer region runs the same exchange in its graph, with the routing mesh around it
//! (`router_forward`, the pin's `Gossip` object of `hat/peer`); that graph is the router's, as
//! its routes read it.

use alloc::string::String;
use alloc::vec::Vec;

use wz_routing_graph::WhatAmI;
use wz_session_core::extbound::Bound;

/// The types a policy is written in, named here so that a reader of a configuration resolves one
/// with this crate alone.
pub use wz_codecs::whatami::WhatAmIMatcher;
pub use wz_routing_graph::{AutoConnectStrategies, AutoConnectStrategy};

// The rules, over rows a store holds (`docs/design/gossip-fixed-rows.md`).
pub mod rows;

/// How long a peer's open waits, in milliseconds, for the nodes it connects to behind the ones it
/// dials first, those its gossip names among them: `scouting/delay`'s shipped default
/// (`commons/zenoh-config/src/defaults.rs` @ `pub const delay: u64 = 500;`). zenoh's open adds a
/// node its gossip names to the conditions it waits for
/// (`zenoh/src/net/protocol/gossip.rs` @ `runtime.start_conditions().add_peer_connector_zid(zid);`)
/// and waits for them no longer than this
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `&& tokio::time::timeout(delay, self.state.start_conditions.notified())`),
/// then returns without them, their dials going on behind it. The one default every reader of a
/// configuration and every ABI that states none takes.
pub const SCOUTING_DELAY_MS: u64 = 500;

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

/// The keys of `scouting/gossip` a configuration states for a node, each `None` where it states
/// nothing: what [`GossipPolicy::resolve`] reads, so every reader of a configuration (zenoh's
/// document, the pico ABI's numbered keys) is resolved by the one rule.
pub trait GossipKeys {
    /// `scouting/gossip/enabled`.
    fn gossip_enabled(&self) -> Option<bool>;
    /// `scouting/gossip/target`, for this node's role.
    fn gossip_target(&self) -> Option<WhatAmIMatcher>;
    /// `scouting/gossip/autoconnect`, for this node's role.
    fn gossip_autoconnect(&self) -> Option<WhatAmIMatcher>;
    /// `scouting/gossip/autoconnect_strategy`, for this node's role.
    fn gossip_autoconnect_strategy(&self) -> Option<AutoConnectStrategies>;
    /// `scouting/gossip/multihop`.
    fn gossip_multihop(&self) -> Option<bool>;
}

/// The keys of `scouting/gossip` as values, for a reader that holds them apart from a document.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StatedGossipKeys {
    /// See [`GossipKeys::gossip_enabled`].
    pub enabled: Option<bool>,
    /// See [`GossipKeys::gossip_target`].
    pub target: Option<WhatAmIMatcher>,
    /// See [`GossipKeys::gossip_autoconnect`].
    pub autoconnect: Option<WhatAmIMatcher>,
    /// See [`GossipKeys::gossip_autoconnect_strategy`].
    pub autoconnect_strategy: Option<AutoConnectStrategies>,
    /// See [`GossipKeys::gossip_multihop`].
    pub multihop: Option<bool>,
}

impl GossipKeys for StatedGossipKeys {
    fn gossip_enabled(&self) -> Option<bool> {
        self.enabled
    }

    fn gossip_target(&self) -> Option<WhatAmIMatcher> {
        self.target
    }

    fn gossip_autoconnect(&self) -> Option<WhatAmIMatcher> {
        self.autoconnect
    }

    fn gossip_autoconnect_strategy(&self) -> Option<AutoConnectStrategies> {
        self.autoconnect_strategy
    }

    fn gossip_multihop(&self) -> Option<bool> {
        self.multihop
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

    /// The policy `keys` state for a node of role `whatami`, or `None` when they say gossip is
    /// off. A key that is not stated takes its shipped value, and a stated empty set is kept as
    /// the instruction it is. A target that names `client` is refused, as the real library
    /// refuses to open a session with one.
    pub fn resolve<K: GossipKeys + ?Sized>(
        keys: &K,
        whatami: WhatAmI,
    ) -> Result<Option<Self>, GossipTargetNamesClient> {
        if keys.gossip_enabled() == Some(false) {
            return Ok(None);
        }
        let shipped = Self::shipped(whatami);
        let policy = Self {
            target: keys.gossip_target().unwrap_or(shipped.target),
            autoconnect: keys.gossip_autoconnect().unwrap_or(shipped.autoconnect),
            strategies: keys
                .gossip_autoconnect_strategy()
                .unwrap_or(shipped.strategies),
            multihop: keys.gossip_multihop().unwrap_or(shipped.multihop),
        };
        if policy.target.matches(WhatAmI::Client) {
            return Err(GossipTargetNamesClient);
        }
        Ok(Some(policy))
    }
}

/// What the handshake of a face says of the node at its far end: the identity gossip keys the
/// face on, in the forms the wire carried them. [`rows::GossipTable::face_up`] reads it borrowed
/// ([`FaceIdentity::seen`]).
#[derive(Clone, Debug, Default)]
pub struct FaceIdentity {
    /// The far end's zid, as its INIT carried it. `None` for a face the handshake gave none.
    pub zid: Option<Vec<u8>>,
    /// Its role in the 2-bit wire form (0 router, 1 peer, 2 client).
    pub whatami_wire: Option<u8>,
    /// The bound it announced on its Open.
    pub remote_bound: Option<Bound>,
}

/// The role a far end announced in the 2-bit wire form, an absent or unknown value taken for a
/// peer, as the routing plane takes it.
fn role_of_wire(whatami_wire: Option<u8>) -> WhatAmI {
    whatami_wire
        .and_then(WhatAmI::from_wire)
        .unwrap_or(WhatAmI::Peer)
}

/// Whether gossip takes a face whose far end announced `whatami_wire` (the 2-bit wire form,
/// `None` where the handshake gave none): every face but a client's. A client is a leaf that is
/// never sent topology and never introduced, and upstream places a client's face on a peer in a
/// region of its own, south of the one whose hat gossips (`zenoh/src/net/runtime/region.rs` @
/// `fn compute_auto_region`), so its gossip never sees it. A host asks this before it builds
/// anything of a face for the table.
pub fn takes_face_of(whatami_wire: Option<u8>) -> bool {
    role_of_wire(whatami_wire) != WhatAmI::Client
}

/// A node gossip named and the policy admits dialling: its zid, as the wire carried it, and where
/// it said it can be reached. The host dials it, unless it holds a link to it by then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GossipDial {
    /// The node's zid.
    pub zid: Vec<u8>,
    /// Its locators, as it advertised them; never empty.
    pub locators: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wire role bytes: router 0, peer 1, client 2.
    const WIRE_ROUTER: u8 = 0;
    const WIRE_PEER: u8 = 1;
    const WIRE_CLIENT: u8 = 2;

    /// A client's face is not gossip's, and every other role is, as is a face whose handshake
    /// named none. Turned red by a role read that takes a client for another.
    #[test]
    fn a_clients_face_is_not_taken() {
        assert!(!takes_face_of(Some(WIRE_CLIENT)));
        for wire in [Some(WIRE_ROUTER), Some(WIRE_PEER), Some(3), None] {
            assert!(takes_face_of(wire), "{wire:?} is taken");
        }
    }

    /// The role bytes the handshake carries map as the routing plane maps them, an unknown one
    /// to a peer.
    #[test]
    fn an_unknown_role_is_taken_for_a_peer() {
        assert_eq!(role_of_wire(Some(WIRE_ROUTER)), WhatAmI::Router);
        assert_eq!(role_of_wire(Some(WIRE_CLIENT)), WhatAmI::Client);
        assert_eq!(role_of_wire(Some(3)), WhatAmI::Peer);
        assert_eq!(role_of_wire(None), WhatAmI::Peer);
    }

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

    /// The keys a reader states resolve key by key: none stated is the shipped policy, a stated
    /// key replaces that key alone (a stated empty set staying the instruction "nobody"), and a
    /// stated `enabled: false` is no policy whatever else is stated.
    #[test]
    fn stated_keys_resolve_to_the_policy_they_state_key_by_key() {
        let mut keys = StatedGossipKeys::default();
        assert_eq!(
            GossipPolicy::resolve(&keys, WhatAmI::Peer),
            Ok(Some(GossipPolicy::shipped(WhatAmI::Peer)))
        );
        keys.autoconnect = Some(WhatAmIMatcher::empty());
        keys.multihop = Some(true);
        let policy = GossipPolicy::resolve(&keys, WhatAmI::Peer)
            .expect("no client in the target")
            .expect("gossip is on");
        assert_eq!(policy.autoconnect, WhatAmIMatcher::empty());
        assert!(policy.multihop);
        assert_eq!(policy.target, GossipPolicy::shipped(WhatAmI::Peer).target);
        keys.enabled = Some(false);
        assert_eq!(GossipPolicy::resolve(&keys, WhatAmI::Peer), Ok(None));
    }

    /// A stated target that names `client` is refused, whichever reader stated it.
    #[test]
    fn stated_keys_whose_target_names_clients_are_refused() {
        let keys = StatedGossipKeys {
            target: Some(WhatAmIMatcher::empty().peer().client()),
            ..StatedGossipKeys::default()
        };
        assert_eq!(
            GossipPolicy::resolve(&keys, WhatAmI::Peer),
            Err(GossipTargetNamesClient)
        );
    }
}
