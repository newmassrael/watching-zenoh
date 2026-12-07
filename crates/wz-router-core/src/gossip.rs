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
//! The decisions are the graph crate's, which holds them as `LinkstateNetwork` in its
//! single-hop gossip mode, written against that same upstream file: what a new link is told
//! (`build_new_link_bootstrap`), who hears of a link that was added
//! (`link_hears_link_added`), what a received list changes (`ingest_linkstate_list`) and what
//! of it is passed on (`build_reflood_for`). This module is the part around them that is not
//! the graph's: which faces exist and what they are, which roles the node gossips to, what a
//! learnt node turns into, and the policy a configuration's `scouting/gossip` keys resolve to
//! ([`GossipPolicy::resolve`], the one resolver every reader of a configuration calls).
//!
//! [`GossipCore`] is told that a face came up, went down, or sent a message, and it answers with
//! what to send on which face and which nodes to dial; it does no I/O, holds no lock and needs no
//! `std`. An engine holds one under its own lock, sends the answered messages on its faces and
//! dials the nodes: the tokio engine's `gossip_plane`, and the cooperative engine's.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};

use wz_routing_graph::{AutoConnect, LinkId, LinkstateNetwork, WhatAmI, Zid};
use wz_session_core::extbound::{region_and_bound_of, Bound};
use wz_session_core::linkstate_oam::{
    build_linkstate_oam_owned, try_parse_linkstate_oam, LinkstateOam,
};
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::transport_profile::owned::{LinkstateListOwned, OamOwned};

/// The types a policy is written in, named here so that a reader of a configuration resolves one
/// with this crate alone.
pub use wz_codecs::whatami::WhatAmIMatcher;
pub use wz_routing_graph::{AutoConnectStrategies, AutoConnectStrategy};

// The same rules over rows a store holds, with nothing of the heap taken as a face comes up or a
// list is read (`docs/design/gossip-fixed-rows.md`).
pub mod rows;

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
/// face on, in the forms the wire carried them.
#[derive(Clone, Debug, Default)]
pub struct FaceIdentity {
    /// The far end's zid, as its INIT carried it. `None` for a face the handshake gave none.
    pub zid: Option<Vec<u8>>,
    /// Its role in the 2-bit wire form (0 router, 1 peer, 2 client).
    pub whatami_wire: Option<u8>,
    /// The bound it announced on its Open.
    pub remote_bound: Option<Bound>,
}

impl FaceIdentity {
    /// The role, taking an absent or unknown wire value for a peer, as the routing plane does.
    fn whatami(&self) -> WhatAmI {
        role_of_wire(self.whatami_wire)
    }
}

/// The role a far end announced in the 2-bit wire form, an absent or unknown value taken for a
/// peer, as the routing plane takes it.
fn role_of_wire(whatami_wire: Option<u8>) -> WhatAmI {
    whatami_wire
        .and_then(WhatAmI::from_wire)
        .unwrap_or(WhatAmI::Peer)
}

/// One message for a face to send.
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

/// A node gossip named and the policy admits dialling: its zid, as the wire carried it, and where
/// it said it can be reached. The host dials it, unless it holds a link to it by then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GossipDial {
    /// The node's zid.
    pub zid: Vec<u8>,
    /// Its locators, as it advertised them; never empty.
    pub locators: Vec<String>,
}

/// What the plane answers to one event.
#[derive(Debug, Default)]
pub struct Effects {
    /// Messages to send, each on the face it names. Reliable: topology is control traffic.
    pub sends: Vec<Outbound>,
    /// Nodes the plane learnt of and its policy admits dialling.
    pub dials: Vec<GossipDial>,
}

/// A face the plane knows of.
#[derive(Debug)]
struct Face {
    /// The face's link in the graph: absent for a face that is not a routing neighbour (no zid,
    /// or this node's own zid).
    link: Option<LinkId>,
    zid: Option<Zid>,
    whatami: WhatAmI,
}

/// The gossip rules of one node, with no I/O. See the module documentation.
pub struct GossipCore {
    net: LinkstateNetwork,
    /// The roles this node sends topology to.
    target: WhatAmIMatcher,
    /// The roles it dials, and the tie-break under them.
    autoconnect: AutoConnect,
    faces: BTreeMap<u64, Face>,
}

impl GossipCore {
    /// The rules of a node with `self_zid` and role `whatami`, under zenoh's shipped defaults:
    /// gossip single hop, to a router or a peer, dialling any role it learns of.
    ///
    /// `None` when `self_zid` is not a zid the graph can hold (empty, or all zero).
    pub fn new(self_zid: &[u8], whatami: WhatAmI) -> Option<Self> {
        Self::with_policy(self_zid, whatami, GossipPolicy::shipped(whatami))
    }

    /// [`Self::new`] under a policy a config stated, in place of the shipped one.
    pub fn with_policy(self_zid: &[u8], whatami: WhatAmI, policy: GossipPolicy) -> Option<Self> {
        let zid = Zid::try_from(self_zid).ok()?;
        let mut net = LinkstateNetwork::new(zid, whatami);
        // zenoh's peer mode is gossip (`routing.peer.mode` = "peer_to_peer"): the graph's own
        // default is the linkstate mode this crate's sessions do not run.
        net.set_full_linkstate(false);
        net.set_gossip_multihop(policy.multihop);
        Some(Self {
            net,
            target: policy.target,
            autoconnect: AutoConnect::with_strategies(zid, policy.autoconnect, policy.strategies),
            faces: BTreeMap::new(),
        })
    }

    /// Where this node can be reached, as locators. They ride every entry it sends about itself,
    /// so a node that is told of this one learns where to dial; set before the first face comes
    /// up and a neighbour has them from its first list.
    pub fn set_self_locators(&mut self, locators: Vec<String>) {
        self.net.set_self_locators(locators);
    }

    /// The graph this node holds, as the text its admin space answers a `linkstate` query with:
    /// one vertex for each node it knows, labelled with the node's zid in hex
    /// (`zenoh/src/net/runtime/adminspace.rs` @ `fn linkstate_data`, which answers each region's
    /// hat with its `info`).
    ///
    /// Under multihop the graph is the whole of what the node learnt. Without it the graph is
    /// the node and the nodes it holds a face to: upstream's single-hop `Gossip` object records
    /// a node when that node sends its own entry, and a node it only hears of is used to dial
    /// and not kept (`zenoh/src/net/protocol/gossip.rs` @ `if zid == src {`).
    pub fn graph_text(&self) -> String {
        let label = |zid: &Zid| wz_session_core::zid_hex::zid_to_zenoh_hex(zid.as_slice());
        if self.net.gossip_multihop() {
            return self.net.dot_with(label);
        }
        let mut nodes = vec![*self.net.self_zid()];
        for held in self.faces.values() {
            if let Some(zid) = held.zid {
                if !nodes.contains(&zid) {
                    nodes.push(zid);
                }
            }
        }
        let mut text = String::from("graph {\n");
        for (index, zid) in nodes.iter().enumerate() {
            text.push_str(&format!("    {index} [ label = \"{}\" ]\n", label(zid)));
        }
        text.push_str("}\n");
        text
    }

    /// Whether a face of role `whatami` is sent topology.
    fn gossips_to(&self, whatami: WhatAmI) -> bool {
        self.target.matches(whatami)
    }

    /// Whether gossip takes a face whose far end announced `whatami_wire` (the 2-bit wire form,
    /// `None` where the handshake gave none): every face but a client's. A client is a leaf that
    /// is never sent topology and never introduced, and upstream places a client's face on a peer
    /// in a region of its own, south of the one whose hat gossips
    /// (`zenoh/src/net/runtime/region.rs` @ `fn compute_auto_region`), so its gossip never sees
    /// it. A host asks this before it builds anything of a face for [`Self::face_up`].
    pub fn takes_face_of(whatami_wire: Option<u8>) -> bool {
        role_of_wire(whatami_wire) != WhatAmI::Client
    }

    /// A face came up: bring its far end into the graph and tell it, and the faces that hear of
    /// a new link, what upstream's `Gossip::add_link` tells.
    ///
    /// A client's face is not gossip's ([`Self::takes_face_of`]): nothing of it is held and
    /// nothing is answered. A face with no usable zid, or one that is this node's own, is held and
    /// not linked: a node with no identity has nothing to be introduced by.
    pub fn face_up(&mut self, face: u64, who: &FaceIdentity) -> Effects {
        if !Self::takes_face_of(who.whatami_wire) {
            return Effects::default();
        }
        let self_zid = *self.net.self_zid();
        let whatami = who.whatami();
        let neighbour = who
            .zid
            .as_deref()
            .and_then(|bytes| Zid::try_from(bytes).ok())
            .filter(|zid| *zid != self_zid);
        let Some(neighbour) = neighbour else {
            self.faces.insert(
                face,
                Face {
                    link: None,
                    zid: None,
                    whatami,
                },
            );
            return Effects::default();
        };
        // Whether this far end is new to the graph and not merely a new face: a second link to
        // a node already known tells the others less.
        let was_new = self.net.get_node(&neighbour).is_none();
        let self_whatami = self
            .net
            .get_node(&self_zid)
            .and_then(|node| node.whatami)
            .unwrap_or(WhatAmI::Peer);
        // The far end is a gateway of this node's region when it announced itself south of it,
        // or when the two roles put it there (`compute_auto_region`).
        let gateway = region_and_bound_of(self_whatami, whatami, who.remote_bound)
            .is_some_and(|(_, bound)| bound.is_south());
        let link = self.net.add_link_bound(neighbour, whatami, gateway);
        self.faces.insert(
            face,
            Face {
                link: Some(link),
                zid: Some(neighbour),
                whatami,
            },
        );

        let full = Self::built(self.net.build_new_link_bootstrap(link));
        let delta = Self::built(
            self.net
                .build_link_added_delta_for_existing(&neighbour, was_new),
        )
        .flatten();
        let mut effects = Effects::default();
        for (id, held) in &self.faces {
            if !self.gossips_to(held.whatami) {
                continue;
            }
            let list = if *id == face {
                // The new link is told every node.
                full.as_ref()
            } else if held.zid == Some(neighbour) {
                // Another link to the same node: it learns of this change from the new link's
                // own bootstrap.
                None
            } else if held.link.is_some_and(|l| self.net.link_hears_link_added(l)) {
                delta.as_ref()
            } else {
                None
            };
            if let Some(oam) = list.and_then(Self::carrier) {
                effects.sends.push(Outbound { face: *id, oam });
            }
        }
        effects
    }

    /// A face went down: forget it and, with it, the node at its far end.
    ///
    /// Nothing is sent. Upstream's gossip removes the node and tells nobody
    /// (`Gossip::remove_link`): a node that is still reachable another way is told of again the
    /// next time one of its neighbours learns of it.
    pub fn face_down(&mut self, face: u64) {
        if let Some(Face {
            link: Some(link), ..
        }) = self.faces.remove(&face)
        {
            self.net.remove_link(link);
        }
    }

    /// `message` arrived on `face`: a topology list is taken in ([`Self::received`]), and any
    /// other message, an OAM that is not a topology list or a corrupt one, is not gossip's.
    pub fn inbound(&mut self, face: u64, message: &NetworkMessage) -> Effects {
        let NetworkMessage::Oam(oam) = message else {
            return Effects::default();
        };
        match try_parse_linkstate_oam(oam) {
            LinkstateOam::Decoded(list) => self.received(face, list),
            _ => Effects::default(),
        }
    }

    /// `list` arrived on `face`: take in what it tells, pass on what that changed, and name the
    /// nodes it makes worth dialling.
    ///
    /// A list from a face that is not linked (a client's, which is not held, or one with no zid)
    /// is dropped, as upstream drops one from a link it does not hold.
    pub fn received(&mut self, face: u64, list: LinkstateListOwned) -> Effects {
        let Some(link) = self.faces.get(&face).and_then(|held| held.link) else {
            return Effects::default();
        };
        let changes = self.net.ingest_linkstate_list(link, list);
        let self_zid = *self.net.self_zid();
        let mut effects = Effects::default();

        // Upstream checks every entry it is told of, new or not: a node whose locators arrive
        // after it was first named is dialled when they do.
        for zid in changes.new.iter().chain(changes.updated.iter()) {
            // Itself, or a node it already holds a link to: upstream skips both, and a host that
            // dials by the intent asks the same of its own registry as well, since a link can
            // come up between this answer and the dial.
            if *zid == self_zid || self.faces.values().any(|held| held.zid == Some(*zid)) {
                continue;
            }
            let Some(whatami) = self.net.get_node(zid).and_then(|node| node.whatami) else {
                continue;
            };
            if !self.autoconnect.should_autoconnect(*zid, whatami) {
                continue;
            }
            // A node that advertised no locator is recorded and not a candidate.
            let Some(locators) = self.net.node_locators(zid).filter(|l| !l.is_empty()) else {
                continue;
            };
            effects.dials.push(GossipDial {
                zid: zid.as_slice().to_vec(),
                locators: locators.to_vec(),
            });
        }

        for (id, held) in &self.faces {
            if !self.gossips_to(held.whatami) {
                continue;
            }
            let reflood =
                Self::built(self.net.build_reflood_for(&changes, held.zid, *id == face)).flatten();
            if let Some(oam) = reflood.as_ref().and_then(Self::carrier) {
                effects.sends.push(Outbound { face: *id, oam });
            }
        }
        effects
    }

    /// The list the graph built, or nothing for one past the bound, which the graph refuses when
    /// it builds it. A refused list is not sent: this is a node that cannot be told rather than a
    /// node that is lied to.
    fn built<T, E: core::fmt::Debug>(list: Result<T, E>) -> Option<T> {
        match list {
            Ok(list) => Some(list),
            Err(err) => {
                wz_session_core::diag_debug!("gossip: the graph refused a topology list: {err:?}");
                None
            }
        }
    }

    /// `list` as the message that carries it. A list past the bound never gets here, it is
    /// refused when it is built; one the codec cannot encode is not sent either.
    fn carrier(list: &LinkstateListOwned) -> Option<OamOwned> {
        match build_linkstate_oam_owned(list) {
            Ok(oam) => Some(oam),
            Err(err) => {
                wz_session_core::diag_debug!("gossip: a topology list did not encode: {err:?}");
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wire role bytes: router 0, peer 1, client 2.
    const WIRE_ROUTER: u8 = 0;
    const WIRE_PEER: u8 = 1;
    const WIRE_CLIENT: u8 = 2;

    fn zid(n: u8) -> Vec<u8> {
        vec![n; 16]
    }

    /// A list that says nothing, built by the graph as it builds the list of no nodes.
    fn empty_list() -> LinkstateListOwned {
        LinkstateNetwork::new(Zid::from_slice(&zid(9)), WhatAmI::Peer)
            .build_linkstate_gossip(&[])
            .expect("no node is within the bound")
    }

    fn identity(zid: &[u8], wire: u8) -> FaceIdentity {
        FaceIdentity {
            zid: Some(zid.to_vec()),
            whatami_wire: Some(wire),
            remote_bound: None,
        }
    }

    /// A handful of nodes and the faces between them, with every message delivered.
    struct Mesh {
        nodes: Vec<(Vec<u8>, u8, GossipCore)>,
        /// (node, face) -> the (node, face) at the other end.
        wires: BTreeMap<(usize, u64), (usize, u64)>,
        next_face: u64,
        /// What each node was told to dial, in the order it was told.
        dialled: Vec<(usize, GossipDial)>,
        /// How many messages crossed, to see that a mesh settles.
        crossed: usize,
    }

    impl Mesh {
        fn new() -> Self {
            Self {
                nodes: Vec::new(),
                wires: BTreeMap::new(),
                next_face: 0,
                dialled: Vec::new(),
                crossed: 0,
            }
        }

        /// A node of wire role `wire`, reachable at `locator` when it has one.
        fn node(&mut self, id: u8, wire: u8, locator: Option<&str>) -> usize {
            let whatami = WhatAmI::from_wire(wire).expect("a role");
            self.node_with(id, wire, locator, GossipPolicy::shipped(whatami))
        }

        /// [`Self::node`] under a policy of its own.
        fn node_with(
            &mut self,
            id: u8,
            wire: u8,
            locator: Option<&str>,
            policy: GossipPolicy,
        ) -> usize {
            let whatami = WhatAmI::from_wire(wire).expect("a role");
            let mut core = GossipCore::with_policy(&zid(id), whatami, policy).expect("a zid");
            if let Some(locator) = locator {
                core.set_self_locators(vec![locator.to_owned()]);
            }
            self.nodes.push((zid(id), wire, core));
            self.nodes.len() - 1
        }

        /// A link between two nodes, each side brought up on a face of its own, and the traffic
        /// it starts carried to the end.
        fn link(&mut self, a: usize, b: usize) -> (u64, u64) {
            let (fa, fb) = (self.next_face, self.next_face + 1);
            self.next_face += 2;
            self.wires.insert((a, fa), (b, fb));
            self.wires.insert((b, fb), (a, fa));
            let who_b = identity(&self.nodes[b].0.clone(), self.nodes[b].1);
            let who_a = identity(&self.nodes[a].0.clone(), self.nodes[a].1);
            let from_a = self.nodes[a].2.face_up(fa, &who_b);
            let from_b = self.nodes[b].2.face_up(fb, &who_a);
            let mut queue: Vec<(usize, Outbound)> = Vec::new();
            for effects in [(a, from_a), (b, from_b)] {
                let (node, effects) = effects;
                self.dialled
                    .extend(effects.dials.into_iter().map(|d| (node, d)));
                queue.extend(effects.sends.into_iter().map(|o| (node, o)));
            }
            self.pump(queue);
            (fa, fb)
        }

        /// Deliver every message until none is left. A mesh that never settles is a gossip storm
        /// and fails here rather than hangs.
        fn pump(&mut self, mut queue: Vec<(usize, Outbound)>) {
            while let Some((from, out)) = queue.pop() {
                self.crossed += 1;
                assert!(self.crossed < 500, "the mesh does not settle");
                let Some(&(to, face)) = self.wires.get(&(from, out.face)) else {
                    continue;
                };
                let NetworkMessage::Oam(oam) = out.into_message() else {
                    unreachable!("a gossip message is an OAM");
                };
                let LinkstateOam::Decoded(list) = try_parse_linkstate_oam(&oam) else {
                    panic!("a gossip message decodes as a topology list");
                };
                let effects = self.nodes[to].2.received(face, list);
                self.dialled
                    .extend(effects.dials.into_iter().map(|d| (to, d)));
                queue.extend(effects.sends.into_iter().map(|o| (to, o)));
            }
        }

        fn dials_of(&self, node: usize) -> Vec<&GossipDial> {
            self.dialled
                .iter()
                .filter(|(who, _)| *who == node)
                .map(|(_, d)| d)
                .collect()
        }
    }

    /// The case gossip exists for. B and C each connect to A and to nothing else: A is the only
    /// node that knows both. Each of B and C is told of the other and where it can be reached,
    /// by A, and is told to dial it.
    #[test]
    fn a_hub_introduces_the_two_peers_that_connected_to_it() {
        let mut mesh = Mesh::new();
        let a = mesh.node(1, WIRE_PEER, Some("tcp/10.0.0.1:7447"));
        let b = mesh.node(2, WIRE_PEER, Some("tcp/10.0.0.2:7447"));
        let c = mesh.node(3, WIRE_PEER, Some("tcp/10.0.0.3:7447"));
        mesh.link(b, a);
        mesh.link(c, a);

        let b_dials = mesh.dials_of(b);
        assert!(
            b_dials
                .iter()
                .any(|d| d.zid == zid(3) && d.locators == ["tcp/10.0.0.3:7447"]),
            "B is told to dial C where C said it is: {b_dials:?}"
        );
        let c_dials = mesh.dials_of(c);
        assert!(
            c_dials
                .iter()
                .any(|d| d.zid == zid(2) && d.locators == ["tcp/10.0.0.2:7447"]),
            "C is told to dial B where B said it is: {c_dials:?}"
        );
    }

    /// The order the two connect in does not matter: the one that came first is introduced by
    /// the hub forwarding what it learnt, the one that came second by the hub's bootstrap.
    #[test]
    fn who_connects_to_the_hub_first_does_not_change_who_is_introduced() {
        for first_is_b in [true, false] {
            let mut mesh = Mesh::new();
            let a = mesh.node(1, WIRE_PEER, Some("tcp/10.0.0.1:7447"));
            let b = mesh.node(2, WIRE_PEER, Some("tcp/10.0.0.2:7447"));
            let c = mesh.node(3, WIRE_PEER, Some("tcp/10.0.0.3:7447"));
            if first_is_b {
                mesh.link(b, a);
                mesh.link(c, a);
            } else {
                mesh.link(c, a);
                mesh.link(b, a);
            }
            assert!(
                mesh.dials_of(b).iter().any(|d| d.zid == zid(3)),
                "B dials C (B first: {first_is_b})"
            );
            assert!(
                mesh.dials_of(c).iter().any(|d| d.zid == zid(2)),
                "C dials B (B first: {first_is_b})"
            );
        }
    }

    /// A node that said where it can be reached nowhere is known and is not dialled: there is
    /// nothing to dial.
    #[test]
    fn a_node_with_no_locator_is_not_a_dial_candidate() {
        let mut mesh = Mesh::new();
        let a = mesh.node(1, WIRE_PEER, Some("tcp/10.0.0.1:7447"));
        let b = mesh.node(2, WIRE_PEER, Some("tcp/10.0.0.2:7447"));
        let c = mesh.node(3, WIRE_PEER, None);
        mesh.link(b, a);
        mesh.link(c, a);
        assert!(
            mesh.dials_of(b).iter().all(|d| d.zid != zid(3)),
            "B has nowhere to dial C at"
        );
        assert!(
            mesh.dials_of(c).iter().any(|d| d.zid == zid(2)),
            "C, which can dial, is still told of B"
        );
    }

    /// A router's shipped autoconnect names nobody: it is told of peers and dials none of them.
    #[test]
    fn a_router_dials_nobody_it_is_told_of() {
        let mut mesh = Mesh::new();
        let a = mesh.node(1, WIRE_PEER, Some("tcp/10.0.0.1:7447"));
        let r = mesh.node(2, WIRE_ROUTER, Some("tcp/10.0.0.2:7447"));
        let c = mesh.node(3, WIRE_PEER, Some("tcp/10.0.0.3:7447"));
        mesh.link(r, a);
        mesh.link(c, a);
        assert!(
            mesh.dials_of(r).is_empty(),
            "a router's policy admits no role"
        );
        assert!(
            mesh.dials_of(c).iter().any(|d| d.zid == zid(2)),
            "the peer is told of the router and dials it"
        );
    }

    /// A client is a leaf: it is not held, not gossiped to, and nothing it sends is taken in. A
    /// peer behind the hub is not introduced to it.
    #[test]
    fn a_client_is_neither_told_nor_introduced() {
        let mut core = GossipCore::new(&zid(1), WhatAmI::Peer).expect("a zid");
        let up = core.face_up(7, &identity(&zid(9), WIRE_CLIENT));
        assert!(
            up.sends.is_empty() && up.dials.is_empty(),
            "a client is sent no topology on coming up"
        );
        let later = core.face_up(8, &identity(&zid(2), WIRE_PEER));
        assert!(
            later.sends.iter().all(|out| out.face != 7),
            "a peer coming up is not announced to the client"
        );
        let from_client = core.received(7, empty_list());
        assert!(
            from_client.sends.is_empty() && from_client.dials.is_empty(),
            "a list from a client is not taken in"
        );
    }

    /// A client's face is not gossip's: the core holds nothing of it, and a host asks
    /// [`GossipCore::takes_face_of`] before it builds anything of the face. Every other role, and
    /// a face whose handshake named none, is taken. Turned red by a core that keeps a client's
    /// face among its faces, or by a role read that takes a client for another.
    #[test]
    fn a_clients_face_is_not_held() {
        assert!(!GossipCore::takes_face_of(Some(WIRE_CLIENT)));
        for wire in [Some(WIRE_ROUTER), Some(WIRE_PEER), Some(3), None] {
            assert!(GossipCore::takes_face_of(wire), "{wire:?} is taken");
        }
        let mut core = GossipCore::new(&zid(1), WhatAmI::Peer).expect("a zid");
        let _ = core.face_up(7, &identity(&zid(9), WIRE_CLIENT));
        assert!(
            core.faces.is_empty(),
            "nothing of the client's face is held"
        );
        core.face_down(7);
        let _ = core.face_up(8, &identity(&zid(2), WIRE_PEER));
        assert_eq!(core.faces.len(), 1, "CONTROL: a peer's face is held");
    }

    /// A face that is this node's own zid, or has none, is held without a link: it is no
    /// neighbour, and a list on it is dropped.
    #[test]
    fn a_face_with_no_usable_identity_is_not_a_neighbour() {
        let mut core = GossipCore::new(&zid(1), WhatAmI::Peer).expect("a zid");
        for who in [
            identity(&zid(1), WIRE_PEER),
            FaceIdentity::default(),
            FaceIdentity {
                zid: Some(vec![0; 16]),
                whatami_wire: Some(WIRE_PEER),
                remote_bound: None,
            },
        ] {
            let up = core.face_up(3, &who);
            assert!(up.sends.is_empty(), "nothing is told to {who:?}");
            let got = core.received(3, empty_list());
            assert!(got.sends.is_empty() && got.dials.is_empty());
            core.face_down(3);
        }
    }

    /// A node whose face went down is forgotten, so a new link to it is told as a new one and
    /// the node is dialled again by whoever learns of it.
    #[test]
    fn a_node_whose_face_went_down_is_introduced_again_when_it_returns() {
        let mut mesh = Mesh::new();
        let a = mesh.node(1, WIRE_PEER, Some("tcp/10.0.0.1:7447"));
        let b = mesh.node(2, WIRE_PEER, Some("tcp/10.0.0.2:7447"));
        let c = mesh.node(3, WIRE_PEER, Some("tcp/10.0.0.3:7447"));
        mesh.link(b, a);
        let (_, face_on_a) = mesh.link(c, a);
        let before = mesh.dials_of(b).len();

        // C leaves A: A forgets it, sending nothing.
        mesh.nodes[a].2.face_down(face_on_a);
        // And comes back on a new face.
        mesh.link(c, a);
        assert!(
            mesh.dials_of(b).len() > before,
            "B is told of C again when C returns"
        );
    }

    /// Nothing about two nodes that are not each other's neighbour is sent to a face outside
    /// the gossip target: a router that gossips to routers only leaves a peer face alone.
    #[test]
    fn a_face_outside_the_target_is_sent_nothing() {
        let mut core = GossipCore::new(&zid(1), WhatAmI::Peer).expect("a zid");
        core.target = WhatAmIMatcher::empty().router();
        let up = core.face_up(1, &identity(&zid(2), WIRE_PEER));
        assert!(up.sends.is_empty(), "a peer is not a target: {up:?}");
        let up = core.face_up(2, &identity(&zid(3), WIRE_ROUTER));
        assert!(
            up.sends.iter().all(|out| out.face == 2),
            "only the router is told"
        );
        assert!(!up.sends.is_empty(), "and it is told");
    }

    /// The role bytes the handshake carries map as the routing plane maps them, an unknown one
    /// to a peer.
    #[test]
    fn an_unknown_role_is_taken_for_a_peer() {
        assert_eq!(identity(&zid(2), WIRE_ROUTER).whatami(), WhatAmI::Router);
        assert_eq!(identity(&zid(2), WIRE_CLIENT).whatami(), WhatAmI::Client);
        assert_eq!(identity(&zid(2), 3).whatami(), WhatAmI::Peer);
        assert_eq!(FaceIdentity::default().whatami(), WhatAmI::Peer);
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

    /// A target that excludes the roles a node meets sends them nothing, so a hub with it
    /// introduces no one; the hub still takes in what its leaves send.
    #[test]
    fn an_empty_target_sends_nothing_and_introduces_no_one() {
        let mut mesh = Mesh::new();
        let silent = GossipPolicy {
            target: WhatAmIMatcher::empty(),
            ..GossipPolicy::shipped(WhatAmI::Peer)
        };
        let a = mesh.node_with(1, WIRE_PEER, Some("tcp/10.0.0.1:7447"), silent);
        let b = mesh.node(2, WIRE_PEER, Some("tcp/10.0.0.2:7447"));
        let c = mesh.node(3, WIRE_PEER, Some("tcp/10.0.0.3:7447"));
        mesh.link(b, a);
        mesh.link(c, a);
        assert!(
            mesh.dials_of(b).iter().all(|d| d.zid != zid(3)),
            "B is not told of C by a hub that tells nobody"
        );
        assert!(mesh.dials_of(c).iter().all(|d| d.zid != zid(2)));
    }

    /// An autoconnect that admits nobody dials nobody it is told of, and the others still do.
    #[test]
    fn an_empty_autoconnect_dials_nobody() {
        let mut mesh = Mesh::new();
        let a = mesh.node(1, WIRE_PEER, Some("tcp/10.0.0.1:7447"));
        let deaf = GossipPolicy {
            autoconnect: WhatAmIMatcher::empty(),
            ..GossipPolicy::shipped(WhatAmI::Peer)
        };
        let b = mesh.node_with(2, WIRE_PEER, Some("tcp/10.0.0.2:7447"), deaf);
        let c = mesh.node(3, WIRE_PEER, Some("tcp/10.0.0.3:7447"));
        mesh.link(b, a);
        mesh.link(c, a);
        assert!(mesh.dials_of(b).is_empty(), "B's policy admits no role");
        assert!(
            mesh.dials_of(c).iter().any(|d| d.zid == zid(2)),
            "C, under the shipped policy, still dials B"
        );
    }

    /// Under `greater-zid` only the node whose zid is the greater dials: of two nodes that are
    /// told of each other, one dials and the other does not.
    #[test]
    fn a_greater_zid_strategy_dials_from_the_greater_end_only() {
        let greater = GossipPolicy {
            strategies: AutoConnectStrategies::Unique(
                wz_routing_graph::AutoConnectStrategy::GreaterZid,
            ),
            ..GossipPolicy::shipped(WhatAmI::Peer)
        };
        let mut mesh = Mesh::new();
        let a = mesh.node(1, WIRE_PEER, Some("tcp/10.0.0.1:7447"));
        let b = mesh.node_with(2, WIRE_PEER, Some("tcp/10.0.0.2:7447"), greater);
        let c = mesh.node_with(3, WIRE_PEER, Some("tcp/10.0.0.3:7447"), greater);
        mesh.link(b, a);
        mesh.link(c, a);
        assert!(
            mesh.dials_of(c).iter().any(|d| d.zid == zid(2)),
            "C (zid 3) is the greater and dials B (zid 2)"
        );
        assert!(
            mesh.dials_of(b).iter().all(|d| d.zid != zid(3)),
            "B (zid 2) is the lesser and does not dial C"
        );
    }

    /// A message that arrives on a face is taken in when it is a topology list and passed over
    /// otherwise: the hub that hears B's list on B's face answers on that face alone and is
    /// told of nobody it could dial, and a message that is no OAM changes nothing.
    #[test]
    fn a_face_takes_in_topology_lists_and_nothing_else() {
        let mut hub = GossipCore::new(&zid(1), WhatAmI::Peer).expect("a zid");
        hub.set_self_locators(vec!["tcp/10.0.0.1:7447".to_owned()]);
        let mut b = GossipCore::new(&zid(2), WhatAmI::Peer).expect("a zid");
        b.set_self_locators(vec!["tcp/10.0.0.2:7447".to_owned()]);
        let to_b = hub.face_up(10, &identity(&zid(2), WIRE_PEER));
        let to_hub = b.face_up(20, &identity(&zid(1), WIRE_PEER));
        assert!(
            !to_b.sends.is_empty() && !to_hub.sends.is_empty(),
            "a link is told"
        );
        for out in to_hub.sends {
            let answer = hub.inbound(10, &out.into_message());
            assert!(
                answer.sends.iter().all(|out| out.face == 10),
                "the hub holds one face and answers on it only"
            );
            assert!(
                answer.dials.is_empty(),
                "the hub is told of no node to dial"
            );
        }
        let other = NetworkMessage::Unknown {
            mid: 0x1F,
            body: Vec::new(),
        };
        let passed = hub.inbound(10, &other);
        assert!(passed.sends.is_empty() && passed.dials.is_empty());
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
