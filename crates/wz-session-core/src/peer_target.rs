// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Addressing a query or a write to one node: the part of the `targeted-query` and
//! `targeted-publication` policies that every engine shares.
//!
//! # The decision
//!
//! A query goes to every link whose peers declared a queryable the key matches, and the caller
//! has no say in which. A caller that wants an answer from one node, a node it has just heard of
//! or one it must not mix with the others, names the node's identity. The identity is the one
//! the session handshake gave the link (`crate::lifecycle_node::Zid` is its fixed-size form);
//! it names a node, not a link or a queryable, because a node is what the caller knows and
//! the link that reaches it is the engine's business.
//!
//! # What a named query does
//!
//! It is sent on the link of that node and on no other. A node with no link is not asked and
//! the query is not widened to the others: widening would answer a question the caller did not
//! ask, from nodes it meant to leave out. The session-local leg and a multicast group are left
//! out too, since neither is the one node's link. This module holds only the value's rules; the
//! engine that holds the links applies them where it fans a query out.
//!
//! # A node no link reaches
//!
//! A query may name a fallback ([`NodeFallback`]): asked on no link because none reaches the
//! node, it is asked of each multicast group whose members include that node, and the session
//! takes the replies and the Final of that member alone, so the other members' answers never reach
//! the caller. A link that reaches the node is asked instead, and no group then. With no fallback
//! (the default) a node with no link is asked nothing, as above.
//!
//! # The default is no target
//!
//! `None` is upstream's query, and it is the only one a session without the policy has. A call
//! that names a node on such a session is refused by [`crate::peer_target::admit_by`] with a
//! reason, not ignored.
//!
//! # A write addressed to one node
//!
//! A put or a delete names a node by the same identity and goes out as a named query does: on
//! that node's link alone, to no group and to none of the session's own subscribers. A publisher
//! may name the node as it is declared, and then every write it makes is addressed to that node and
//! its matching status counts that node's subscribers alone. Both are admitted by their own policy,
//! `targeted-publication` ([`crate::peer_target::admit_publication_by`]), so a deployment that
//! addresses its queries does not address its writes by the same switch.
//!
//! # A write addressed to several nodes
//!
//! A write may name a set of nodes ([`TargetNodes`]) and is then one write to all of them or to
//! none: it is sent on the link of each named node and on no other, judged once, so a node no
//! link reaches when the write is decided leaves every node unsent rather than some. The session's
//! own identity in the set hands the write to the session's own subscribers, once, beside the
//! links. Upstream zenoh restricts a write only by locality; a set of nodes is wz's own, admitted
//! by the same `targeted-publication` policy as one node.
//!
//! # Which faces a write goes to
//!
//! A write's [`Target`] is every node, one node or a set of nodes, and [`Target::faces`] is the
//! one judgement of it under the take that sends the write ([`Target::unreached`] where an engine
//! asks only whether a set is short of a node): of the faces up
//! that its links and its destination admit, the faces it goes to, whether the session's own
//! subscribers are handed it, and whether a set is left short of a node, so that no face is sent
//! it. The engine walks its own faces; this module says which of them a write takes.
//!
//! # A write to a node no face reaches
//!
//! A write addressed to one node may name the groups' fallback as a query does
//! ([`NodeFallback::Groups`], admitted by `publish-fallback`): where no face it may use reaches the
//! node when the take that sends it decides it, it is sent on one multicast group whose member
//! table holds the node ([`fallback_leg`]). A group's datagram reaches every member, so the other
//! members of that group receive the write too: a datagram cannot leave a member out, as zenoh-pico's
//! multicast transport sends every message to the whole group
//! (`vendor/zenoh-pico/src/transport/common/tx.c` @
//! `_z_transport_tx_send_n_msg(&zn->_tp._transport._multicast._common, z_msg, reliability, cong_ctrl, NULL);`),
//! while its unicast transport can address one peer (`vendor/zenoh-pico/src/transport/common/tx.c` @
//! `// Send to a single peer, convert to peer list`).
//!
//! The node receives the write once:
//! - a face that reaches the node is up: the write goes to that face and to no group, so the node
//!   does not take it twice, once on its link and once on its group;
//! - the node is a member of several groups: the write goes to one of them, the one at the lowest
//!   place of the session's table, never to each, so the node does not take it once per group.
//!
//! The writes to one node keep their order:
//! - a face that is up but has no room for the write is no reason to fall back: an earlier write
//!   to the node may still wait in that face's queue, and a copy sent on a group would overtake it;
//!   the write is dropped on the face as any write is, and reported so;
//! - the writes that fall back take one group while the node's faces and the groups holding it stay
//!   as they are, and a group's reliable channel delivers in the order of its sequence numbers, so
//!   the node takes them in the order they were made. A face coming up or going, or the node
//!   joining or leaving a group, moves the writes after it to another path, as a link that is
//!   opened again starts a new order upstream.

/// The longest node identity, in bytes. A session identity is 1 to 16 bytes on the wire.
pub const MAX_PEER_ID_BYTES: usize = 16;

/// How a query or a write addressed to one node is sent when no link reaches that node. Read only
/// with a node named.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NodeFallback {
    /// Sent to nobody: the query ends with no reply and the write reaches no node, never widened.
    #[default]
    Nothing,
    /// A query is asked of each multicast group whose member table holds the node, taking that
    /// member's replies and Final alone; a write is sent on one such group ([`fallback_leg`]).
    Groups,
}

/// Where a write addressed to one node that falls back to its groups ([`NodeFallback::Groups`]) is
/// sent, as the take that decides it found the faces and the groups ([`fallback_leg`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FallbackLeg {
    /// A face the write may use reaches the node: the write goes to that face and to no group.
    Face,
    /// No face reaches the node: the write goes to the group at this place of the session's table
    /// and to no other group.
    Group(usize),
    /// No face reaches the node and no group the write may use holds it: the write goes nowhere.
    Nowhere,
}

/// The leg of a write addressed to one node that falls back to its groups: `face_up` whether a face
/// the write may use reaches the node, and `holders` the places of the groups the write may use
/// whose member tables hold the node, in any order. A face wins over every group, and of the groups
/// the lowest place, so the node takes the write once and two writes to it take one path while the
/// faces and the groups stay as they are (the module doc).
pub fn fallback_leg(face_up: bool, holders: impl IntoIterator<Item = usize>) -> FallbackLeg {
    if face_up {
        return FallbackLeg::Face;
    }
    holders
        .into_iter()
        .min()
        .map_or(FallbackLeg::Nowhere, FallbackLeg::Group)
}

/// Why a target could not be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerTargetError {
    /// The identity has no bytes.
    Empty,
    /// The identity has more than [`MAX_PEER_ID_BYTES`] bytes.
    TooLong(usize),
    /// The session's policy that admits the call is off, so it may name no node: the policy
    /// the call is admitted by.
    PolicyOff(TargetPolicy),
}

/// The policy a call addressed to one node is admitted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetPolicy {
    /// `targeted-query`, for a query.
    Query,
    /// `targeted-publication`, for a put, a delete or a publisher.
    Publication,
}

impl TargetPolicy {
    /// The policy's id, as a document and a refusal name it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Query => "targeted-query",
            Self::Publication => "targeted-publication",
        }
    }
}

impl core::fmt::Display for PeerTargetError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Empty => f.write_str("a query target must name a node by at least one byte"),
            Self::TooLong(n) => write!(
                f,
                "a query target of {n} bytes is longer than the {MAX_PEER_ID_BYTES} a node identity has"
            ),
            Self::PolicyOff(policy) => write!(
                f,
                "this session does not let the call be addressed to one node \
                 (policy {} is off)",
                policy.id()
            ),
        }
    }
}

impl core::error::Error for PeerTargetError {}

/// The target `zid` names, checked for the shape of a node identity.
pub const fn check(zid: &[u8]) -> Result<(), PeerTargetError> {
    if zid.is_empty() {
        Err(PeerTargetError::Empty)
    } else if zid.len() > MAX_PEER_ID_BYTES {
        Err(PeerTargetError::TooLong(zid.len()))
    } else {
        Ok(())
    }
}

/// `target` admitted by the policy `policy`, which is `enabled`, or the reason it is not: no
/// target is always admitted, and a target is admitted only when the policy is on and its shape
/// is a node identity's.
pub const fn admit(
    target: Option<&[u8]>,
    enabled: bool,
    policy: TargetPolicy,
) -> Result<(), PeerTargetError> {
    match target {
        None => Ok(()),
        Some(zid) => {
            if !enabled {
                return Err(PeerTargetError::PolicyOff(policy));
            }
            check(zid)
        }
    }
}

/// Whether `zid`, a node's identity as its link's handshake gave it, is the node `target` names:
/// the two compared zero-padded to [`MAX_PEER_ID_BYTES`], so an identity a C ABI pads to sixteen
/// bytes and one the wire carries with its trailing zero bytes cut name one node. The one test
/// every engine makes of a face for a call addressed to one node; an identity longer than a node's
/// names none.
// Out of line: each call that names a node asks it of each face, and each ask carried a copy.
#[inline(never)]
pub fn names_node(target: &[u8], zid: &[u8]) -> bool {
    let (short, long) = if target.len() <= zid.len() {
        (target, zid)
    } else {
        (zid, target)
    };
    long.len() <= MAX_PEER_ID_BYTES
        && long
            .strip_prefix(short)
            .is_some_and(|rest| rest.iter().all(|byte| *byte == 0))
}

/// The nodes one write is addressed to, each by its identity padded to [`MAX_PEER_ID_BYTES`] as a
/// C ABI holds one, none the all-zero identity, which names no node: a set sent to all of its nodes
/// or to none ([`Self::new`]), or a list whose reached nodes are each sent the write whatever
/// becomes of the others (`Self::reached`). Borrowed for the write: a holder that keeps a publish
/// past its call keeps no set, and so keeps no publish that states one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetNodes<'a> {
    nodes: &'a [[u8; MAX_PEER_ID_BYTES]],
    /// Whether the write goes to every node named or to none.
    #[cfg(feature = "publish-reached-targets")]
    whole: bool,
}

/// Why a set of nodes could not be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetNodesError {
    /// The set names no node.
    Empty,
    /// The identity at this place has no byte that is not zero, and so names no node.
    NoNode(usize),
    /// The identity at this place names the node an earlier one names: a write reaches a node
    /// once, and a set that names one twice is a mistake its caller is told of rather than one
    /// folded away.
    Repeated(usize),
}

impl core::fmt::Display for TargetNodesError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Empty => f.write_str("a set of nodes must name at least one node"),
            Self::NoNode(at) => write!(f, "the identity at {at} of a set of nodes names no node"),
            Self::Repeated(at) => write!(
                f,
                "the identity at {at} of a set of nodes names a node an earlier one names"
            ),
        }
    }
}

impl core::error::Error for TargetNodesError {}

impl<'a> TargetNodes<'a> {
    /// The set `nodes` names, or why it names none: an empty list, an all-zero identity or one
    /// that repeats an earlier node.
    pub fn new(nodes: &'a [[u8; MAX_PEER_ID_BYTES]]) -> Result<Self, TargetNodesError> {
        if nodes.is_empty() {
            return Err(TargetNodesError::Empty);
        }
        for (at, node) in nodes.iter().enumerate() {
            if node.iter().all(|byte| *byte == 0) {
                return Err(TargetNodesError::NoNode(at));
            }
            if nodes.iter().take(at).any(|earlier| earlier == node) {
                return Err(TargetNodesError::Repeated(at));
            }
        }
        Ok(Self {
            nodes,
            #[cfg(feature = "publish-reached-targets")]
            whole: true,
        })
    }

    /// The list `nodes` names, whose write goes to each node of it that is reached and passes the
    /// others over, or the place of an all-zero identity. An empty list names no node, and its
    /// write goes nowhere; an identity named twice is one node, as the write asks of each link
    /// whether the list names its peer.
    #[cfg(feature = "publish-reached-targets")]
    pub fn reached(nodes: &'a [[u8; MAX_PEER_ID_BYTES]]) -> Result<Self, TargetNodesError> {
        match nodes
            .iter()
            .position(|node| node.iter().all(|byte| *byte == 0))
        {
            Some(at) => Err(TargetNodesError::NoNode(at)),
            None => Ok(Self {
                nodes,
                whole: false,
            }),
        }
    }

    /// Whether the write goes to every node named or to none ([`Self::new`]), and not to those
    /// reached alone (`Self::reached`): always in a build without `publish-reached-targets`, which
    /// makes no list.
    #[inline(always)]
    pub const fn all_or_none(self) -> bool {
        #[cfg(feature = "publish-reached-targets")]
        {
            self.whole
        }
        #[cfg(not(feature = "publish-reached-targets"))]
        {
            true
        }
    }

    /// The identities of the set, in the order it was given.
    pub const fn nodes(self) -> &'a [[u8; MAX_PEER_ID_BYTES]] {
        self.nodes
    }

    /// Whether the set names the node `zid` is, as [`names_node`] compares them.
    pub fn names(self, zid: &[u8]) -> bool {
        self.nodes.iter().any(|node| names_node(node, zid))
    }

    /// Whether the set names a node other than `own`: one a link must reach.
    pub fn names_another(self, own: &[u8]) -> bool {
        self.nodes.iter().any(|node| !names_node(node, own))
    }

    /// Whether `reaches` holds of every node of the set other than `own`, each asked once in the
    /// set's order until one is not reached.
    pub fn reaches_others(
        self,
        own: &[u8],
        reaches: impl FnMut(&[u8; MAX_PEER_ID_BYTES]) -> bool,
    ) -> bool {
        self.nodes
            .iter()
            .filter(|node| !names_node(node.as_slice(), own))
            .all(reaches)
    }
}

/// Who a write is addressed to: what picks its faces and its own leg ([`Self::faces`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target<'a> {
    /// Every node: each face that wants the write, and the session's own subscribers.
    Every,
    /// One node, by its identity: that node's face alone and no subscriber of the session's; a
    /// node no face reaches is sent nothing, never the others.
    Node(&'a [u8]),
    /// The nodes named, all of them or none, or those reached ([`TargetNodes`]).
    Nodes(TargetNodes<'a>),
}

/// The session's own node as a write's target reads it: its identity, and whether its own
/// subscribers may be handed the write (its `local-subscriber` policy and the write's
/// destination both admit it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnNode<'a> {
    /// The session's own identity.
    pub zid: &'a [u8],
    /// Whether the session's own subscribers may be handed the write.
    pub takes: bool,
}

impl OwnNode<'_> {
    /// This node for a write whose destination is `destination`: its subscribers are handed the
    /// write only where the destination admits the session's own.
    pub fn under(self, destination: crate::locality::Locality) -> Self {
        Self {
            takes: self.takes && destination.allows_local(),
            ..self
        }
    }
}

/// What a write's target found of the faces up ([`Target::faces`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetFaces {
    own: bool,
    unreached: bool,
}

impl TargetFaces {
    /// Whether the write is handed to the session's own subscribers.
    pub const fn own_leg(self) -> bool {
        self.own
    }

    /// Whether the write is sent to no face and handed to no subscriber of the session's: a set
    /// one node of which no face reaches, or whose own node the session may not hand it, or a list
    /// none of whose nodes is reached.
    pub const fn unreached(self) -> bool {
        self.unreached
    }
}

impl Target<'_> {
    /// Whether the write goes to a face whose peer said of itself the identity `peer` is: every
    /// face for every node, and otherwise a face of a node addressed alone. A face whose peer said
    /// nothing of itself is no node's.
    pub fn takes_peer(self, peer: Option<&[u8]>) -> bool {
        match self {
            Self::Every => true,
            Self::Node(node) => peer.is_some_and(|peer| names_node(node, peer)),
            Self::Nodes(nodes) => peer.is_some_and(|peer| nodes.names(peer)),
        }
    }

    /// Whether the write has a leg on a link: none for a set that names the session `own` alone.
    pub fn takes_links(self, own: &[u8]) -> bool {
        match self {
            Self::Nodes(nodes) => nodes.names_another(own),
            Self::Every | Self::Node(_) => true,
        }
    }

    /// Whether the target names the session `own`, whose subscribers are then handed the write:
    /// every node does, a node addressed alone is that node's alone, and a set does where it
    /// names the session.
    pub fn takes_own(self, own: &[u8]) -> bool {
        match self {
            Self::Every => true,
            Self::Node(_) => false,
            Self::Nodes(nodes) => nodes.names(own),
        }
    }

    /// Whether the write is sent to no face and handed to no subscriber of the session's, asked
    /// before any is: a set that names the session, which `own` may not be handed it on, or one a
    /// node of which other than the session `reached` does not hold of. `reached` is asked each such
    /// node as a set of it alone, in the set's order, until one is not reached; never for another
    /// target, which is never unreached. A list sent to the nodes reached alone is unreached where
    /// none is, the session among them, each asked until one is.
    pub fn unreached(
        self,
        own: OwnNode<'_>,
        mut reached: impl FnMut(TargetNodes<'_>) -> bool,
    ) -> bool {
        let Self::Nodes(nodes) = self else {
            return false;
        };
        let mut reaches = |node: &[u8; MAX_PEER_ID_BYTES]| {
            reached(TargetNodes {
                nodes: core::slice::from_ref(node),
                #[cfg(feature = "publish-reached-targets")]
                whole: nodes.whole,
            })
        };
        if nodes.all_or_none() {
            return (nodes.names(own.zid) && !own.takes) || !nodes.reaches_others(own.zid, reaches);
        }
        !(nodes.names(own.zid) && own.takes) && nodes.reaches_others(own.zid, |node| !reaches(node))
    }

    /// The faces of `up` the write goes to, each handed to `take` once, and what the target found
    /// of them. `up` walks, each time it is called, the faces up as `(place, peer)` that the
    /// write's links and destination admit, read under the take that sends the write. A set is
    /// unreached, and goes nowhere, where a node of it other than the session's own is the peer of
    /// no face of `up`, or where it names the session and `own` may not be handed it; its faces
    /// are still handed to `take`, for the caller to send none of them. A list sent to the nodes
    /// reached alone is unreached only where none is.
    pub fn faces<'z, I>(
        self,
        own: OwnNode<'_>,
        up: impl Fn() -> I,
        mut take: impl FnMut(usize),
    ) -> TargetFaces
    where
        I: Iterator<Item = (usize, Option<&'z [u8]>)>,
    {
        for (at, peer) in up() {
            if self.takes_peer(peer) {
                take(at);
            }
        }
        let unreached = self.unreached(own, |node| {
            up().any(|(_, peer)| peer.is_some_and(|peer| node.names(peer)))
        });
        TargetFaces {
            own: own.takes && self.takes_own(own.zid) && !unreached,
            unreached,
        }
    }
}

/// [`admit`] by the `targeted-query` policy of `policy`, the snapshot of the session the query
/// is made on: the call an entry point that holds that snapshot makes.
pub const fn admit_by(
    target: Option<&[u8]>,
    policy: &crate::policy::SessionPolicy,
) -> Result<(), PeerTargetError> {
    admit(target, policy.targeted_query(), TargetPolicy::Query)
}

/// [`admit`] by the `targeted-publication` policy of `policy`, the snapshot of the session a put
/// or a delete is made on or a publisher is declared on.
pub const fn admit_publication_by(
    target: Option<&[u8]>,
    policy: &crate::policy::SessionPolicy,
) -> Result<(), PeerTargetError> {
    admit(
        target,
        policy.targeted_publication(),
        TargetPolicy::Publication,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_target_is_admitted_whatever_the_policy() {
        assert_eq!(admit(None, false, TargetPolicy::Query), Ok(()));
        assert_eq!(admit(None, true, TargetPolicy::Publication), Ok(()));
        assert_eq!(
            admit_by(None, &crate::policy::SessionPolicy::defaults()),
            Ok(())
        );
    }

    /// A node is named whatever trailing zero bytes either side carries, and by no other node's
    /// identity or one longer than a node's. Turned red by a comparison of the bytes as given, which
    /// misses a padded identity.
    #[test]
    fn a_node_is_named_by_its_identity_padded() {
        assert!(names_node(&[0xc7, 0xd1], &[0xc7, 0xd1]));
        assert!(names_node(&[0xc7, 0xd1], &[0xc7, 0xd1, 0, 0]));
        let mut padded = [0u8; MAX_PEER_ID_BYTES];
        padded[..2].copy_from_slice(&[0xc7, 0xd1]);
        assert!(names_node(&padded, &[0xc7, 0xd1]));
        assert!(!names_node(&[0xc7, 0xd1], &[0xc7, 0xd2]));
        assert!(!names_node(&[0xc7], &[0xc7, 0xd1]));
        assert!(
            !names_node(&[0xc7; 17], &[0xc7; 17]),
            "longer than a node's"
        );
    }

    /// Every pair of identities up to one byte past a node's is compared as the two zero-padded to
    /// a node's length are, whichever is the longer, each with the last byte of its own zero, the
    /// other's or another. Turned red by a comparison that reads the longer one's rest on one side
    /// alone, or not at all.
    #[test]
    fn a_node_is_named_as_the_padded_identities_compare() {
        fn padded(bytes: &[u8]) -> Option<[u8; MAX_PEER_ID_BYTES]> {
            let mut out = [0u8; MAX_PEER_ID_BYTES];
            out.get_mut(..bytes.len())?.copy_from_slice(bytes);
            Some(out)
        }
        const LENGTHS: usize = MAX_PEER_ID_BYTES + 2;
        let lasts = [0u8, 0xc7, 0xd1];
        let ids: [([u8; LENGTHS], usize); LENGTHS * 3] = core::array::from_fn(|at| {
            let len = at / lasts.len();
            let mut id = [0xc7; LENGTHS];
            if let Some(end) = len.checked_sub(1) {
                id[end] = lasts[at % lasts.len()];
            }
            (id, len)
        });
        let ids = ids.each_ref().map(|(id, len)| &id[..*len]);
        let mut named = 0usize;
        for target in ids {
            for zid in ids {
                let same = matches!(
                    (padded(target), padded(zid)),
                    (Some(a), Some(b)) if a == b
                );
                assert_eq!(names_node(target, zid), same, "{target:?} and {zid:?}");
                named += usize::from(same);
            }
        }
        assert!(
            named > ids.len(),
            "CONTROL: more pairs than each with itself"
        );
    }

    #[test]
    fn a_target_needs_the_policy_on() {
        let zid = [7u8; 16];
        assert_eq!(
            admit(Some(&zid), false, TargetPolicy::Query),
            Err(PeerTargetError::PolicyOff(TargetPolicy::Query))
        );
        assert_eq!(admit(Some(&zid), true, TargetPolicy::Query), Ok(()));
        let defaults = crate::policy::SessionPolicy::defaults();
        assert_eq!(
            admit_by(Some(&zid), &defaults).is_ok(),
            defaults.targeted_query()
        );
    }

    /// The snapshot a target is asked with decides, not the build.
    #[test]
    fn a_target_is_admitted_by_the_snapshot_it_is_asked_with() {
        use crate::policy::{SessionPolicy, TargetedQuery};
        use crate::policy_binding::PolicyValue;
        let zid = [7u8; 16];
        assert_eq!(admit_by(None, &SessionPolicy::defaults()), Ok(()));
        if TargetedQuery::DOMAIN.is_singleton() {
            return;
        }
        let mut on = SessionPolicy::defaults();
        on.select_targeted_query(TargetedQuery::On)
            .expect("the domain holds both values");
        let mut off = on;
        off.select_targeted_query(TargetedQuery::Off)
            .expect("the domain holds both values");
        assert_eq!(admit_by(Some(&zid), &on), Ok(()));
        let no_zid: [u8; 0] = [];
        assert_eq!(admit_by(Some(&no_zid), &on), Err(PeerTargetError::Empty));
        assert_eq!(
            admit_by(Some(&zid), &off),
            Err(PeerTargetError::PolicyOff(TargetPolicy::Query))
        );
    }

    /// A write's target is admitted by `targeted-publication` alone: `targeted-query` on admits
    /// none while it is off, and a query's target is not admitted by it. Turned red by an
    /// admission of a write that reads the query's policy.
    #[test]
    fn a_writes_target_is_admitted_by_its_own_policy() {
        use crate::policy::{SessionPolicy, TargetedPublication, TargetedQuery};
        use crate::policy_binding::PolicyValue;
        let zid = [7u8; 16];
        assert_eq!(
            admit_publication_by(None, &SessionPolicy::defaults()),
            Ok(())
        );
        if TargetedPublication::DOMAIN.is_singleton() || TargetedQuery::DOMAIN.is_singleton() {
            return;
        }
        let mut queries = SessionPolicy::defaults();
        queries
            .select_targeted_query(TargetedQuery::On)
            .expect("the domain holds both values");
        queries
            .select_targeted_publication(TargetedPublication::Off)
            .expect("the domain holds both values");
        assert_eq!(
            admit_publication_by(Some(&zid), &queries),
            Err(PeerTargetError::PolicyOff(TargetPolicy::Publication))
        );
        assert_eq!(admit_by(Some(&zid), &queries), Ok(()));
        let mut writes = queries;
        writes
            .select_targeted_query(TargetedQuery::Off)
            .expect("the domain holds both values");
        writes
            .select_targeted_publication(TargetedPublication::On)
            .expect("the domain holds both values");
        assert_eq!(admit_publication_by(Some(&zid), &writes), Ok(()));
        assert_eq!(
            admit_by(Some(&zid), &writes),
            Err(PeerTargetError::PolicyOff(TargetPolicy::Query))
        );
        let no_zid: [u8; 0] = [];
        assert_eq!(
            admit_publication_by(Some(&no_zid), &writes),
            Err(PeerTargetError::Empty)
        );
    }

    /// A refusal names the policy that refused the call, the words a caller matches on. Turned
    /// red by a refusal that names both policies whichever one refused.
    #[test]
    fn a_refusal_names_the_policy_that_refused() {
        use core::fmt::Write as _;

        struct Text {
            bytes: [u8; 128],
            len: usize,
        }
        impl core::fmt::Write for Text {
            fn write_str(&mut self, s: &str) -> core::fmt::Result {
                let end = self.len + s.len();
                self.bytes
                    .get_mut(self.len..end)
                    .ok_or(core::fmt::Error)?
                    .copy_from_slice(s.as_bytes());
                self.len = end;
                Ok(())
            }
        }
        fn shown(refusal: PeerTargetError, words: &str, not: &str) {
            let mut text = Text {
                bytes: [0; 128],
                len: 0,
            };
            write!(text, "{refusal}").expect("the refusal fits");
            let text = core::str::from_utf8(&text.bytes[..text.len]).expect("text");
            assert!(text.contains(words), "{text}");
            assert!(!text.contains(not), "{text}");
        }
        shown(
            PeerTargetError::PolicyOff(TargetPolicy::Query),
            "policy targeted-query is off",
            "targeted-publication",
        );
        shown(
            PeerTargetError::PolicyOff(TargetPolicy::Publication),
            "policy targeted-publication is off",
            "targeted-query",
        );
    }

    fn padded(bytes: &[u8]) -> [u8; MAX_PEER_ID_BYTES] {
        let mut node = [0u8; MAX_PEER_ID_BYTES];
        node[..bytes.len()].copy_from_slice(bytes);
        node
    }

    /// A set names at least one node, each by an identity that is not all zero, none twice; the
    /// place of the first identity refused is told. Turned red by a check that skips the zero
    /// identity or the repeat, or that names the wrong place.
    #[test]
    fn a_set_of_nodes_names_each_node_once() {
        let a = padded(&[0xc1]);
        let b = padded(&[0xc2, 0x07]);
        assert_eq!(TargetNodes::new(&[]), Err(TargetNodesError::Empty));
        assert_eq!(
            TargetNodes::new(&[a, [0; MAX_PEER_ID_BYTES]]),
            Err(TargetNodesError::NoNode(1))
        );
        assert_eq!(
            TargetNodes::new(&[a, b, a]),
            Err(TargetNodesError::Repeated(2))
        );
        let set = [a, b];
        let nodes = TargetNodes::new(&set).expect("two nodes, each once");
        assert_eq!(nodes.nodes(), &set);
    }

    /// A list sent to the nodes reached alone takes an empty list and a repeated identity, refuses
    /// an identity of no node by its place, and is told apart from a set. Turned red by a list
    /// checked as a set, or by a set that says it is sent to the nodes reached alone.
    #[cfg(feature = "publish-reached-targets")]
    #[test]
    fn a_list_of_nodes_may_be_empty_and_name_one_twice() {
        let a = padded(&[0xc1]);
        let none = TargetNodes::reached(&[]).expect("an empty list");
        assert!(none.nodes().is_empty() && !none.all_or_none());
        let twice = [a, a];
        let list = TargetNodes::reached(&twice).expect("a node named twice");
        assert!(list.names(&[0xc1]) && !list.all_or_none());
        assert_eq!(
            TargetNodes::reached(&[a, [0; MAX_PEER_ID_BYTES]]),
            Err(TargetNodesError::NoNode(1))
        );
        assert!(TargetNodes::new(&[a]).expect("a set").all_or_none());
    }

    /// A list takes the face of each node of it that has one, once for a node named twice, and is
    /// unreached only where no node of it is reached: the session's own is reached where its
    /// subscribers may be handed the write, and an empty list reaches none. Turned red by a list
    /// judged as a set, whose first node short leaves every node unsent, or by one read as reached
    /// with no node of it reached.
    #[cfg(feature = "publish-reached-targets")]
    #[test]
    fn a_list_takes_the_faces_reached_and_is_unreached_only_where_none_is() {
        let own = [0xa1];
        let takes = OwnNode {
            zid: &own,
            takes: true,
        };
        let quiet = OwnNode {
            zid: &own,
            takes: false,
        };
        let up = up_faces();
        let c2 = padded(&[0xc2]);
        let gone = padded(&[0xc9]);
        let listed = |ids| Target::Nodes(TargetNodes::reached(ids).expect("a list"));

        let some = [gone, c2, c2];
        let (places, found) = taken(listed(&some), takes, &up);
        assert_eq!(places, [3], "the one node with a face, once");
        assert!(!found.unreached() && !found.own_leg());

        let with_own = [padded(&own), gone];
        let (places, found) = taken(listed(&with_own), takes, &up);
        assert!(places.is_empty());
        assert!(!found.unreached() && found.own_leg(), "its own node alone");
        let (_, found) = taken(listed(&with_own), quiet, &up);
        assert!(found.unreached() && !found.own_leg());

        let own_and_c2 = [padded(&own), c2];
        let (places, found) = taken(listed(&own_and_c2), quiet, &up);
        assert_eq!(places, [3]);
        assert!(
            !found.unreached() && !found.own_leg(),
            "passed over where its subscribers may not be handed it"
        );

        let none = [gone];
        assert!(taken(listed(&none), takes, &up).1.unreached());
        assert!(!listed(&[]).takes_links(&own));
        assert!(listed(&[]).unreached(takes, |_| unreachable!("no node to ask of")));
    }

    /// A set names a node by its identity however many trailing zero bytes either side carries,
    /// and tells the nodes other than the session's own apart from it. Turned red by a comparison
    /// of the bytes as given, or by a walk of the others that asks the session's own node.
    #[test]
    fn a_set_of_nodes_tells_the_sessions_own_node_from_the_others() {
        let own = [0xa1, 0x02];
        let set = [padded(&own), padded(&[0xc1]), padded(&[0xc2])];
        let nodes = TargetNodes::new(&set).expect("three nodes");
        assert!(nodes.names(&own));
        assert!(nodes.names(&[0xc1, 0, 0]));
        assert!(!nodes.names(&[0xc3]));
        assert!(nodes.names_another(&own));
        let only_own = [padded(&own)];
        let alone = TargetNodes::new(&only_own).expect("one node");
        assert!(!alone.names_another(&own));
        assert!(
            alone.reaches_others(&own, |_| false),
            "no other node to reach"
        );
        let mut asked = [0u8; 3];
        let mut count = 0;
        assert!(nodes.reaches_others(&own, |node| {
            asked[count] = node[0];
            count += 1;
            true
        }));
        assert_eq!(
            asked[..count],
            [0xc1, 0xc2],
            "the others, in the set's order"
        );
        count = 0;
        assert!(!nodes.reaches_others(&own, |node| {
            asked[count] = node[0];
            count += 1;
            node[0] != 0xc1
        }));
        assert_eq!(
            asked[..count],
            [0xc1],
            "the walk ends at the first node not reached"
        );
    }

    /// The faces up of a session `[0xa1]`, as `(place, peer)`: `0xc1` at 0, `0xc3` at 1, a face
    /// whose peer said nothing at 2, and `0xc2` at 3.
    fn up_faces() -> [(usize, Option<&'static [u8]>); 4] {
        [
            (0, Some(&[0xc1])),
            (1, Some(&[0xc3])),
            (2, None),
            (3, Some(&[0xc2, 0, 0])),
        ]
    }

    /// The places a target takes of `up`, and what it found.
    fn taken(
        target: Target<'_>,
        own: OwnNode<'_>,
        up: &[(usize, Option<&[u8]>)],
    ) -> (std::vec::Vec<usize>, TargetFaces) {
        let mut places = std::vec::Vec::new();
        let found = target.faces(own, || up.iter().copied(), |at| places.push(at));
        (places, found)
    }

    /// A set takes the face of each of its nodes and no other, nor a face whose peer said nothing
    /// of itself, and is reached where every node but the session's own has a face; one node with
    /// no face, or the session's own named where its subscribers may not be handed the write,
    /// leaves the set unreached, with no own leg. A set that names the session alone has no leg on
    /// a link and needs no face. Turned red by a set read as reached with a node short, by an own
    /// node judged against the faces, or by a face of another node taken.
    #[test]
    fn a_set_takes_the_face_of_each_node_or_is_unreached() {
        let own = [0xa1];
        let takes = OwnNode {
            zid: &own,
            takes: true,
        };
        let set = [padded(&own), padded(&[0xc1]), padded(&[0xc2])];
        let target = Target::Nodes(TargetNodes::new(&set).expect("three nodes"));
        let up = up_faces();
        let (places, found) = taken(target, takes, &up);
        assert_eq!(places, [0, 3]);
        assert!(!found.unreached());
        assert!(found.own_leg(), "the set names the session");
        let (_, found) = taken(target, takes, &up[..3]);
        assert!(found.unreached(), "0xc2 has no face");
        assert!(!found.own_leg());
        let refused = OwnNode {
            zid: &own,
            takes: false,
        };
        let (_, found) = taken(target, refused, &up);
        assert!(
            found.unreached(),
            "the session's own node may not be handed it"
        );
        let remote_only = takes.under(crate::locality::Locality::Remote);
        assert!(
            !remote_only.takes,
            "a destination of peers alone hands the session nothing"
        );
        assert!(taken(target, remote_only, &up).1.unreached());
        assert!(takes.under(crate::locality::Locality::Any).takes);
        let alone = [padded(&own)];
        let target = Target::Nodes(TargetNodes::new(&alone).expect("one node"));
        assert!(!target.takes_links(&own));
        let (places, found) = taken(target, takes, &[]);
        assert!(places.is_empty());
        assert!(!found.unreached() && found.own_leg());
    }

    /// A set is unreached where a node of it is not reached, each asked as a set of itself in the
    /// set's order and no further than the first not reached, or where it names the session and the
    /// session's subscribers may not be handed the write, its nodes then not asked; every node and
    /// one node are never unreached and ask nothing. Turned red by a judgement that asks the
    /// session's own node of the faces, asks past the first node short, or judges one node as a set.
    #[test]
    fn a_set_is_unreached_by_the_first_node_not_reached() {
        let own = [0xa1];
        let takes = OwnNode {
            zid: &own,
            takes: true,
        };
        let quiet = OwnNode {
            zid: &own,
            takes: false,
        };
        let set = [padded(&[0xc1]), padded(&own), padded(&[0xc2])];
        let target = Target::Nodes(TargetNodes::new(&set).expect("three nodes"));
        let mut asked = std::vec::Vec::new();
        assert!(!target.unreached(takes, |node| {
            assert_eq!(node.nodes().len(), 1, "one node at a time");
            asked.push(node.nodes()[0][0]);
            true
        }));
        assert_eq!(asked, [0xc1, 0xc2], "the others, in the set's order");
        asked.clear();
        assert!(target.unreached(takes, |node| {
            asked.push(node.nodes()[0][0]);
            false
        }));
        assert_eq!(asked, [0xc1], "no further than the first short");
        assert!(target.unreached(quiet, |_| unreachable!("refused for the session's own")));
        for alone in [Target::Every, Target::Node(&[0xc9])] {
            assert!(!alone.unreached(quiet, |_| unreachable!("no set to ask of")));
        }
    }

    /// Every node takes every face and the session's own leg where it may be handed the write;
    /// one node takes its face alone and no own leg, and a node with no face sends nothing but is
    /// no refusal. Turned red by a node addressed alone widened to the others, or read as a set.
    #[test]
    fn every_node_takes_every_face_and_one_node_its_own() {
        let own = [0xa1];
        let takes = OwnNode {
            zid: &own,
            takes: true,
        };
        let up = up_faces();
        let (places, found) = taken(Target::Every, takes, &up);
        assert_eq!(places, [0, 1, 2, 3]);
        assert!(found.own_leg() && !found.unreached());
        let quiet = OwnNode {
            zid: &own,
            takes: false,
        };
        assert!(!taken(Target::Every, quiet, &up).1.own_leg());
        let (places, found) = taken(Target::Node(&[0xc2]), takes, &up);
        assert_eq!(places, [3]);
        assert!(!found.own_leg() && !found.unreached());
        let (places, found) = taken(Target::Node(&[0xc9]), takes, &up);
        assert!(places.is_empty(), "never widened");
        assert!(!found.unreached());
        assert!(Target::Node(&[0xc9]).takes_links(&own));
        assert!(!Target::Node(&own).takes_own(&own));
    }

    /// A write that falls back goes to a face that reaches its node and to no group, whatever the
    /// groups hold; with no such face, to the lowest place of the groups that hold the node and to
    /// that one alone, whatever order they are named in; with neither, nowhere. Turned red by a
    /// fallback that also takes a group beside an up face (a node taking the write twice), by one
    /// that takes the first group named rather than the lowest (two writes to the node on two
    /// groups as the order of a walk changes), or by one that widens a write no group holds.
    #[test]
    fn a_write_that_falls_back_takes_its_face_else_the_lowest_group_holding_its_node() {
        assert_eq!(fallback_leg(true, [3, 1]), FallbackLeg::Face);
        assert_eq!(fallback_leg(true, []), FallbackLeg::Face);
        assert_eq!(fallback_leg(false, [5, 2, 7]), FallbackLeg::Group(2));
        assert_eq!(fallback_leg(false, [7, 5, 2]), FallbackLeg::Group(2));
        assert_eq!(fallback_leg(false, [4]), FallbackLeg::Group(4));
        assert_eq!(fallback_leg(false, []), FallbackLeg::Nowhere);
        assert_eq!(NodeFallback::default(), NodeFallback::Nothing);
    }

    #[test]
    fn a_target_has_the_shape_of_a_node_identity() {
        assert_eq!(check(&[]), Err(PeerTargetError::Empty));
        assert_eq!(check(&[1]), Ok(()));
        assert_eq!(check(&[1; MAX_PEER_ID_BYTES]), Ok(()));
        assert_eq!(
            check(&[1; MAX_PEER_ID_BYTES + 1]),
            Err(PeerTargetError::TooLong(MAX_PEER_ID_BYTES + 1))
        );
        // The shape is judged after the policy: an off policy says so first.
        assert_eq!(
            admit(Some(&[]), false, TargetPolicy::Publication),
            Err(PeerTargetError::PolicyOff(TargetPolicy::Publication))
        );
        assert_eq!(
            admit(Some(&[]), true, TargetPolicy::Publication),
            Err(PeerTargetError::Empty)
        );
    }
}
