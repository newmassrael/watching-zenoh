// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a test plays a group's member by on the wire: the member's beacon, the hand of a datagram
//! to a session as its stack hands one in, and the walk of what a session sent.

use wz_session_core::inbound::{parse_inbound_consuming, InboundFrame};
use wz_session_core::join_decode::read_join;
use wz_session_core::limits::SessionLimits;
use wz_session_core::multicast_join::encode_join;
use wz_session_core::multicast_params::MulticastParams;
use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};
use wz_session_core::policy::SessionPolicy;
use wz_session_core::session_init_params::{LinkRxConf, TxQueueConf};
use wz_session_core::sn::{mask_from_res, MulticastTxConduits};
use wz_session_core::wire_const::T_MID_JOIN;
use wz_session_core::WhatAmI;

use super::group_stack::{source, Network};

/// The terms member `member` beacons, the group's (`super::group_stack::profile`).
pub(super) fn params(member: u8) -> MulticastParams {
    let policy = SessionPolicy::defaults();
    MulticastParams {
        whatami: WhatAmI::Peer,
        zid: wz_session_core::session_zid::SessionZid::from_array([member; 4]),
        lease_ms: 10_000,
        join_interval_ms: 100,
        seq_num_res: 0x02,
        req_id_res: 0x02,
        batch_size: 2_048,
        is_qos: false,
        compression: false,
        tx_queue: TxQueueConf::of_snapshot(&policy, &SessionLimits::BUILD),
        link_rx: LinkRxConf::default(),
        max_sessions: None,
        policy,
        limits: SessionLimits::BUILD,
    }
}

/// Member `member`'s beacon, which says its first frame is numbered 0.
#[cfg(any(
    feature = "threads",
    all(feature = "liveliness", feature = "multicast-beside-unicast"),
    all(feature = "push", feature = "queryable", wz_face_places)
))]
pub(super) fn beacon(member: u8) -> Vec<u8> {
    beacon_under(&params(member))
}

/// The beacon of a member under `params`, which says its first frame is numbered 0.
pub(super) fn beacon_under(params: &MulticastParams) -> Vec<u8> {
    encode_join(
        params,
        &MulticastTxConduits::new(mask_from_res(params.seq_num_res)),
    )
}

/// The beacon of `member`, whose JOIN says that the next number of either of its channels is
/// `next`: its last two bytes, or the two ahead of the patch level a build that reassembles
/// ends it with.
#[cfg(any(
    all(feature = "liveliness", feature = "multicast-beside-unicast"),
    all(
        feature = "threads",
        any(feature = "liveliness", all(feature = "query", feature = "queryable"))
    )
))]
pub(super) fn beacon_at(member: u8, next: u8) -> Vec<u8> {
    let mut join = beacon(member);
    // The header of the extension that carries the level, and the level.
    let level = [0x27, wz_session_core::extpatch::CURRENT_PATCH];
    let patch = if join.ends_with(&level) {
        level.len()
    } else {
        0
    };
    let at = join.len() - patch - 2;
    assert_eq!(join[at..at + 2], [0, 0], "CONTROL: the numbers' place");
    join[at..at + 2].fill(next);
    join
}

/// Hand `datagram` to `to`'s session as its stack hands in what the group carries, from
/// `from`'s address.
pub(super) fn hand_in(network: &Network, to: u8, from: u8, datagram: &[u8]) {
    hand_in_from(network, to, &source(from), datagram);
}

/// [`hand_in`] from the address `from`.
pub(super) fn hand_in_from(network: &Network, to: u8, from: &str, datagram: &[u8]) {
    let (link, transport) = {
        let joined = network.joined.lock().unwrap();
        let to = joined
            .iter()
            .find(|joined| joined.member == to)
            .expect("the member joined");
        // SAFETY: a row names a transport whose storage stands (`Joined::transport`), and it is
        // held before the lock that keeps the row is let go.
        let held = unsafe { to.transport.hold() };
        (to.link, held.expect("its transport"))
    };
    transport
        .received(link, datagram, Some(from))
        .expect("the stack takes the datagram");
}

/// Whether `asked` is a session's ask of its group for all that stands of its members' subscribers and
/// queryables, or a liveliness subscriber's for the tokens that stand and those to come.
#[cfg(feature = "liveliness")]
pub(super) fn asks_what_stands(
    asked: &wz_session_core::transport_profile::owned::InterestOwned,
) -> bool {
    let of_all = wz_session_core::interest_build::interest_body(&asked.header_c_or_f)
        .is_some_and(|body| body.su() && body.keyexpr.as_option().is_none());
    asked.c() && (asked.f() || of_all)
}

/// An Interest that asks a member to say what it holds.
#[cfg(feature = "liveliness")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Ask {
    pub(super) id: u64,
    /// Whether for its tokens, among others or alone.
    pub(super) tokens: bool,
    /// Whether it is the one a session makes its group where it may have missed something of a token:
    /// zenoh-pico's members answer it nothing, and wz's say their tokens again with no id of an
    /// Interest, and the end of the answer.
    pub(super) again: bool,
}

#[cfg(feature = "liveliness")]
impl Ask {
    /// `None` for an Interest of what is to come alone, and for the end of one.
    pub(super) fn of(
        asked: &wz_session_core::transport_profile::owned::InterestOwned,
    ) -> Option<Self> {
        let body = wz_session_core::interest_build::interest_body(&asked.header_c_or_f)?;
        let every_token = body.to() && !body.su() && !body.qu() && !body.ke();
        let again = !asked.c()
            && asked.f()
            && every_token
            && body.keyexpr.as_option().is_none()
            && asked.interest_id >> 31 == 1;
        (asked.c() || again).then_some(Self {
            id: asked.interest_id,
            tokens: body.to(),
            again,
        })
    }

    /// The Interest a token said in answer names.
    pub(super) fn named(self) -> Option<u64> {
        (!self.again).then_some(self.id)
    }
}

/// Hand `each` what `datagram` carries: `None` for a JOIN, and each network message of its
/// frame.
pub(super) fn walk_datagram(datagram: &[u8], mut each: impl FnMut(Option<NetworkMessage>)) {
    let mut rest = datagram;
    while let Some(head) = rest.first() {
        if head & 0x1f == T_MID_JOIN {
            each(None);
            let Some((_, len)) = read_join(rest) else {
                break;
            };
            rest = &rest[len..];
            continue;
        }
        let Ok((InboundFrame::Frame { payload, .. }, _)) = parse_inbound_consuming(rest) else {
            break;
        };
        let messages = parse_frame_payload(&payload).expect("a frame the session wrote");
        for message in messages {
            each(Some(message));
        }
        // A frame's records run to the end of its datagram.
        break;
    }
}
