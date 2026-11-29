// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! One peer's receive row: what a transport keeps of a peer it receives from, the same for a
//! unicast link's one peer and for each member of a group, as zenoh-pico keeps one
//! `_z_transport_peer_common_t` for both (`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h`
//! @ `} _z_transport_peer_common_t;`): the peer's zid and role, its inbound gates, the fragment
//! marker rule it negotiated, and when it was last heard against the lease it is held to. A
//! group's member row adds the address it is found by; a link's peer is the link's own.

use crate::runtime_cell::WordCell;
use crate::session_zid::SessionZid;
use crate::sn;
use wz_codecs::whatami::WhatAmI;

/// One peer's receive row ([module docs](self)).
pub struct PeerRx<W: WordCell> {
    /// The peer's zenoh id, learned from the message that admitted it (a member's JOIN); `None`
    /// while the row holds no peer.
    pub(crate) zid: Option<SessionZid>,
    /// The peer's node role, from the same message; `None` while the row holds no peer.
    pub(crate) whatami: Option<WhatAmI>,
    /// The peer's inbound gates, one per `(priority, channel)` conduit, on the ring the peer
    /// stated, in the word the transport is built over: a frame and a fragment of the peer are
    /// judged by them (`Self::admit`).
    pub(crate) gates: sn::RxConduitWords<W>,
    /// The protocol patch level negotiated with the peer, `min(CURRENT_PATCH, announced)`, the
    /// one gate on whether the peer's fragment chains are read under the chain-boundary markers
    /// (zenoh-pico `src/transport/multicast/rx.c` @
    /// `entry->common._patch = msg->_patch < _Z_CURRENT_PATCH ? msg->_patch : _Z_CURRENT_PATCH`).
    #[cfg(feature = "reassembly")]
    pub(crate) patch: u8,
    /// When the peer was last heard, a reading of the session's millisecond clock: any message of
    /// it counts, ahead of its gate, as zenoh-pico sets `_received` before it judges a frame.
    heard_ms: u64,
    /// The lease the peer stated, in milliseconds (zenoh-pico `entry->_lease = msg->_lease`).
    lease_ms: u64,
}

impl<W: WordCell> PeerRx<W> {
    /// A row that holds no peer: no identity, gates that admitted nothing, no marker rule.
    pub fn new() -> Self {
        Self {
            zid: None,
            whatami: None,
            gates: sn::RxConduitWords::new(0),
            #[cfg(feature = "reassembly")]
            patch: crate::extpatch::NO_PATCH,
            heard_ms: 0,
            lease_ms: 0,
        }
    }

    /// The peer was heard at `now_ms`.
    #[inline]
    pub fn heard(&mut self, now_ms: u64) {
        self.heard_ms = now_ms;
    }

    /// Hold the peer to the lease `lease_ms` it stated.
    #[inline]
    pub fn hold_lease(&mut self, lease_ms: u64) {
        self.lease_ms = lease_ms;
    }

    /// Judge a frame or a fragment of the peer numbered `sn` on the wire, on the conduit of
    /// `priority` and `reliable`, heard at `now_ms`: the peer is heard whatever the gate
    /// answers, as zenoh-pico marks it received before its gate.
    #[inline]
    pub fn admit(
        &mut self,
        priority: crate::qos::Priority,
        reliable: bool,
        sn: u64,
        now_ms: u64,
    ) -> sn::RxAdmit {
        self.heard_ms = now_ms;
        self.gates
            .admit_judged(priority, reliable, sn::from_wire(sn))
    }

    /// Whether the peer's lease lapsed at `now_ms`, held to the lesser of its stated lease and
    /// the transport's own bound `cap_ms`. `heard_ms` names the millisecond that had begun when
    /// the peer was heard, so the window runs from its end: a reading of `heard + window` itself
    /// can be less than a window after the peer was heard.
    #[inline]
    pub fn lapsed(&self, now_ms: u64, cap_ms: u64) -> bool {
        now_ms > self.heard_ms.saturating_add(self.lease_ms.min(cap_ms))
    }

    /// The row back to holding no peer, so a row taken again never reads a peer that went.
    pub fn clear(&mut self) {
        self.zid = None;
        self.whatami = None;
        self.heard_ms = 0;
        self.lease_ms = 0;
        self.gates.clear();
        #[cfg(feature = "reassembly")]
        {
            self.patch = crate::extpatch::NO_PATCH;
        }
    }
}

impl<W: WordCell> Default for PeerRx<W> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    /// A peer is heard by every message, admitted or stale, and its lease runs from the last of
    /// them, held to the lesser of its own lease and the transport's bound. Turned red by an
    /// admit that hears only an admitted message, or a lease read past its window or not capped.
    #[test]
    fn a_peer_is_heard_ahead_of_its_gate_and_held_to_the_lesser_lease() {
        let mut row = PeerRx::<Cell<u64>>::new();
        row.gates.seed_join(
            sn::mask_from_res(0x02),
            sn::from_wire(10),
            sn::from_wire(10),
        );
        row.hold_lease(1_000);
        assert_eq!(
            row.admit(crate::qos::Priority::DEFAULT, true, 10, 5),
            sn::RxAdmit::Accept,
            "CONTROL: the next number is admitted"
        );
        assert_eq!(
            row.admit(crate::qos::Priority::DEFAULT, true, 3, 500),
            sn::RxAdmit::Stale,
            "a number behind the gate is stale"
        );
        assert!(
            !row.lapsed(1_500, 10_000),
            "heard at 500 by the stale message"
        );
        assert!(
            row.lapsed(1_501, 10_000),
            "the stated lease, run from the last hearing"
        );
        assert!(
            row.lapsed(701, 200),
            "the transport's bound caps the stated lease"
        );
        row.clear();
        assert!(row.zid.is_none() && row.whatami.is_none());
    }
}
