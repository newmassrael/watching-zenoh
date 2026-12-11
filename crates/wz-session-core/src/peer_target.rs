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

/// The longest node identity, in bytes. A session identity is 1 to 16 bytes on the wire.
pub const MAX_PEER_ID_BYTES: usize = 16;

/// How a query addressed to one node is asked when no link reaches that node. Read only with a
/// node named.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NodeFallback {
    /// Asked of nobody: the query ends with no reply, never widened.
    #[default]
    Nothing,
    /// Asked of each multicast group whose member table holds the node, taking that member's
    /// replies and Final alone.
    Groups,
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
pub fn names_node(target: &[u8], zid: &[u8]) -> bool {
    fn padded(bytes: &[u8]) -> Option<[u8; MAX_PEER_ID_BYTES]> {
        let mut out = [0u8; MAX_PEER_ID_BYTES];
        out.get_mut(..bytes.len())?.copy_from_slice(bytes);
        Some(out)
    }
    matches!((padded(target), padded(zid)), (Some(a), Some(b)) if a == b)
}

/// The nodes one write is addressed to, each by its identity padded to [`MAX_PEER_ID_BYTES`] as a
/// C ABI holds one, none repeated and none the all-zero identity, which names no node
/// ([`Self::new`]). Borrowed for the write: a holder that keeps a publish past its call keeps no
/// set, and so keeps no publish that states one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetNodes<'a> {
    nodes: &'a [[u8; MAX_PEER_ID_BYTES]],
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
        Ok(Self { nodes })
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
    pub fn reaches_others(self, own: &[u8], mut reaches: impl FnMut(&[u8]) -> bool) -> bool {
        self.nodes
            .iter()
            .filter(|node| !names_node(node.as_slice(), own))
            .all(|node| reaches(node))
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
