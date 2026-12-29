// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The peers of a session, read one at a time ([`crate::SessionApi::next_peer`],
//! [`crate::SessionApi::next_group_member`]).
//!
//! A C ABI lists them to a C callback (zenoh-pico's `z_info_peers_zid` and
//! `z_info_routers_zid`), which must not run under the session's lock and must not cost a list
//! on the heap: each identity is copied out of one call, which takes the session and lets it go,
//! and handed on after. [`each_peer`] and [`each_group_member`] are that walk. A Rust caller
//! that wants the whole list as values reads it through [`PeerLists`].

use alloc::vec::Vec;

use wz_session_core::session_zid::SessionZid;
use wz_session_core::WhatAmI;

use crate::SessionApi;

/// An established peer of a session: its zid, and the role it announced in its 2-bit wire form
/// (0 router, 1 peer, 2 client).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeerIdentity {
    /// The zid its handshake carried.
    pub zid: SessionZid,
    /// The role it announced, as the wire carries it.
    pub whatami: u8,
}

/// Hand `each` every item `next` answers, in key order: `next(from)` is the item with the least
/// key at or past `from`.
fn walk<T>(mut next: impl FnMut(u64) -> Option<(u64, T)>, mut each: impl FnMut(T)) {
    let mut from = 0;
    while let Some((key, item)) = next(from) {
        each(item);
        match key.checked_add(1) {
            Some(after) => from = after,
            None => break,
        }
    }
}

/// Hand `each` every established peer of `engine`'s session ([`crate::SessionApi::next_peer`]),
/// with nothing of the session held while it runs.
pub fn each_peer<E: SessionApi + ?Sized>(engine: &E, each: impl FnMut(PeerIdentity)) {
    walk(|from| engine.next_peer(from), each);
}

/// Hand `each` the zid of every node that is a member of a group `engine`'s session joined
/// ([`crate::SessionApi::next_group_member`]), once whatever groups hold it, with nothing of the
/// session held while it runs.
pub fn each_group_member<E: SessionApi + ?Sized>(engine: &E, mut each: impl FnMut(SessionZid)) {
    let mut last = None;
    while let Some(zid) = engine.next_group_member(last) {
        each(zid);
        last = Some(zid);
    }
}

/// Whether an established link of `engine`'s session reaches the node `node` names, or, for a write
/// that falls back to its groups (`falls_back`), a member of a group the session joined is that
/// node: the test a write addressed to one node is answered sent to none by, which each C ABI makes
/// as its write is.
pub fn reaches_node<E: SessionApi + ?Sized>(engine: &E, node: &[u8], falls_back: bool) -> bool {
    let mut reached = false;
    let mut meet = |zid: &SessionZid| {
        reached |= wz_session_core::peer_target::names_node(node, zid.as_slice());
    };
    each_peer(engine, |peer| meet(&peer.zid));
    if falls_back {
        each_group_member(engine, |member| meet(&member));
    }
    reached
}

/// A node a session knows of, as a C ABI lists them: an established peer, or a member of a group
/// the session joined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnownNode {
    /// An established peer, with the role it announced.
    Peer(PeerIdentity),
    /// A member of a group the session joined, whatever role it announced.
    GroupMember(SessionZid),
}

/// Hand `each` every established peer of `engine`'s session, then every member of the groups it
/// joined that was not handed as a peer that announced itself one, with nothing of the session held
/// while it runs: one walk, so a door that lists both hands each to its callback from one place, and
/// a node both linked and in a group, or in several groups, once.
pub fn each_known_node<E: SessionApi + ?Sized>(engine: &E, mut each: impl FnMut(KnownNode)) {
    let mut walked = Walked::default();
    while let Some(node) = walked.next(
        |from| engine.next_peer(from),
        |after| engine.next_group_member(after),
    ) {
        each(node);
    }
}

/// How far [`each_known_node`] walked.
#[derive(Default)]
struct Walked {
    /// The key of the last peer handed: a link that comes up behind the walk of the peers was
    /// handed as none, so its node is still handed as the member it is.
    peer: Option<u64>,
    /// Whether the walk is past the peers.
    peers_read: bool,
    /// The last member read.
    member: Option<SessionZid>,
}

impl Walked {
    /// The next node to hand: the peers `peer` answers, then the members `member` answers that no
    /// peer handed is.
    fn next(
        &mut self,
        peer: impl Fn(u64) -> Option<(u64, PeerIdentity)>,
        member: impl Fn(Option<SessionZid>) -> Option<SessionZid>,
    ) -> Option<KnownNode> {
        if !self.peers_read {
            let from = self.peer.map_or(Some(0), |last| last.checked_add(1));
            if let Some((key, found)) = from.and_then(&peer) {
                self.peer = Some(key);
                return Some(KnownNode::Peer(found));
            }
            self.peers_read = true;
        }
        loop {
            let zid = member(self.member)?;
            self.member = Some(zid);
            if !self.handed_as_peer(zid, &peer) {
                return Some(KnownNode::GroupMember(zid));
            }
        }
    }

    /// Whether a peer the walk handed that announced itself one, as `peer` answers them, is the
    /// node `zid` names.
    fn handed_as_peer(
        &self,
        zid: SessionZid,
        peer: impl Fn(u64) -> Option<(u64, PeerIdentity)>,
    ) -> bool {
        let mut from = Some(0);
        while let Some((key, linked)) = from
            .and_then(&peer)
            .filter(|(key, _)| Some(*key) <= self.peer)
        {
            if linked.whatami == WhatAmI::Peer.to_wire() && linked.zid == zid {
                return true;
            }
            from = key.checked_add(1);
        }
        false
    }
}

/// The peers of a session as whole lists, for a Rust caller with a heap: what [`each_peer`] and
/// [`each_group_member`] hand on, collected.
pub trait PeerLists {
    /// The zid and the wire role of every established peer.
    fn peer_identities(&self) -> Vec<(Vec<u8>, u8)>;

    /// The zid of every member of every group the session joined.
    fn group_member_zids(&self) -> Vec<Vec<u8>>;
}

impl<E: SessionApi + ?Sized> PeerLists for E {
    fn peer_identities(&self) -> Vec<(Vec<u8>, u8)> {
        let mut peers = Vec::new();
        each_peer(self, |peer| peers.push((peer.zid.to_vec(), peer.whatami)));
        peers
    }

    fn group_member_zids(&self) -> Vec<Vec<u8>> {
        let mut members = Vec::new();
        each_group_member(self, |zid| members.push(zid.to_vec()));
        members
    }
}

#[cfg(test)]
mod tests {
    use super::{walk, KnownNode, PeerIdentity, Walked};
    use alloc::vec::Vec;
    use core::cell::Cell;
    use wz_session_core::session_zid::SessionZid;
    use wz_session_core::WhatAmI;

    /// The nodes a walk hands, each by the first byte of its zid, of the links `links` and of the
    /// members `groups` holds as each is asked for; `told` is told each node as it is handed.
    fn handed<'a>(
        links: &[(u64, PeerIdentity)],
        groups: impl Fn() -> &'a [&'a [u8]],
        mut told: impl FnMut(u8),
    ) -> Vec<(char, u8)> {
        let mut walked = Walked::default();
        let mut handed = Vec::new();
        while let Some(node) = walked.next(
            |from| links.iter().copied().find(|(key, _)| *key >= from),
            |after| {
                let held = groups().iter().flat_map(|group| group.iter());
                held.map(|first| zid(&[*first]))
                    .filter(|zid| Some(*zid) > after)
                    .min()
            },
        ) {
            let (kind, node) = match node {
                KnownNode::Peer(peer) => ('p', peer.zid),
                KnownNode::GroupMember(zid) => ('m', zid),
            };
            handed.push((kind, node.as_slice()[0]));
            told(node.as_slice()[0]);
        }
        handed
    }

    fn zid(bytes: &[u8]) -> SessionZid {
        SessionZid::new(bytes).expect("a zid")
    }

    fn linked(bytes: &[u8], role: WhatAmI) -> PeerIdentity {
        PeerIdentity {
            zid: zid(bytes),
            whatami: role.to_wire(),
        }
    }

    /// A member is passed over where a link the walk handed reaches its node as a peer, however the
    /// two spell the node, and where that alone: a link of another role or of another node leaves
    /// it, and so does one that came up behind the walk of the peers, handed as none. Turned red by a
    /// member read with no look at the links, by one passed over for any link to its node, or by one
    /// passed over for a link that was not handed.
    #[test]
    fn a_member_is_passed_over_for_a_link_handed_as_a_peer_alone() {
        let groups: [&[u8]; 1] = [&[0xa1, 0xc3]];
        let members = |link: &[u8], role: WhatAmI| {
            let mut read = handed(&[(7, linked(link, role))], || &groups, |_| ());
            read.retain(|(kind, _)| *kind == 'm');
            read.into_iter().map(|(_, node)| node).collect::<Vec<_>>()
        };
        assert_eq!(members(&[0xa1], WhatAmI::Peer), [0xc3]);
        assert_eq!(members(&[0xa1, 0], WhatAmI::Peer), [0xc3]);
        assert_eq!(members(&[0xc3], WhatAmI::Peer), [0xa1]);
        let both = [0xa1, 0xc3];
        assert_eq!(members(&[0xa1], WhatAmI::Router), both, "a router");
        assert_eq!(members(&[0xa1], WhatAmI::Client), both, "a client");
        assert_eq!(members(&[0xa1, 0xb9], WhatAmI::Peer), both, "another node");
        let behind = Walked {
            peer: Some(6),
            ..Walked::default()
        };
        let link = |from| (from <= 7).then_some((7, linked(&[0xa1], WhatAmI::Peer)));
        assert!(!behind.handed_as_peer(zid(&[0xa1]), link), "not handed");
        let read = Walked {
            peer: Some(7),
            ..Walked::default()
        };
        assert!(read.handed_as_peer(zid(&[0xa1]), link), "CONTROL: handed");
    }

    /// The peers are walked first, each key asked past the one before, then the members, a peer at
    /// the last key ending the peers alone. Turned red by a walk that skips either, or that ends at
    /// the last key of the peers.
    #[test]
    fn peers_are_walked_then_members_each_from_the_first_key() {
        let groups: [&[u8]; 1] = [&[1]];
        for last in [5, u64::MAX] {
            let peers = [
                (0, linked(&[8], WhatAmI::Peer)),
                (last, linked(&[9], WhatAmI::Peer)),
            ];
            let read = handed(&peers, || &groups, |_| ());
            let expected = [('p', 8), ('p', 9), ('m', 1)];
            assert_eq!(read, expected, "the peers' last key {last}");
        }
    }

    /// A node several groups hold is handed once, and one that stands throughout the walk is
    /// handed whatever group it comes into or goes of while the walk is at another node. Turned red
    /// by a walk of the groups in turn: one that hands each group's members hands the node of both
    /// twice, and one that passes over a node an earlier group holds loses the node that came into
    /// it behind the walk.
    #[test]
    fn a_node_of_several_groups_is_handed_once_whatever_group_it_moves_to() {
        const BEFORE: [&[u8]; 2] = [&[4, 2], &[3, 2]];
        const INTO: [&[u8]; 2] = [&[4, 2, 3], &[3, 2]];
        const OUT_OF: [&[u8]; 2] = [&[4], &[3, 2]];
        const ACROSS: [&[u8]; 2] = [&[3], &[2, 4]];
        for then in [BEFORE, INTO, OUT_OF, ACROSS] {
            for moved_at in [2, 3, 4] {
                let moved = Cell::new(false);
                let groups = || match moved.get() {
                    false => &BEFORE[..],
                    true => &then[..],
                };
                let read = handed(&[], groups, |node| {
                    moved.set(moved.get() || node == moved_at);
                });
                let expected = [('m', 2), ('m', 3), ('m', 4)];
                assert_eq!(read, expected, "{then:?} from the node {moved_at}");
            }
        }
    }

    /// A walk asks from 0 and then past each key answered, so it reads every item once in key
    /// order whatever the gaps between the keys, and stops at the last.
    #[test]
    fn a_walk_reads_each_item_once_past_the_key_before() {
        let items = [(2u64, 'a'), (3, 'b'), (9, 'c')];
        let mut asked = Vec::new();
        let mut read = Vec::new();
        walk(
            |from| {
                asked.push(from);
                items.iter().copied().find(|(key, _)| *key >= from)
            },
            |item| read.push(item),
        );
        assert_eq!(read, ['a', 'b', 'c']);
        assert_eq!(
            asked,
            [0, 3, 4, 10],
            "each ask is past the key answered before it"
        );
    }

    /// An item at the last key ends the walk instead of asking past it.
    #[test]
    fn a_walk_ends_at_the_last_key() {
        let mut read = 0;
        walk(|from| (from == 0).then_some((u64::MAX, ())), |()| read += 1);
        assert_eq!(read, 1);
    }
}
