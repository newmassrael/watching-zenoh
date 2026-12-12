// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! One row of what a transport keeps for one peer it receives from: a unicast link's one peer and
//! each member of a group alike, as zenoh-pico keeps one `_z_transport_peer_common_t` for both
//! (`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @ `} _z_transport_peer_common_t;`).
//!
//! The peer's identity is written once by whoever admits it, under `&mut`: the admitted Open of a
//! link, the first JOIN of a member. What the receive and the lease job read under no lock is a word
//! of the runtime's (`W`): the gates of the peer's channels, the instant it was last heard, the lease
//! it is held to and the patch level its fragment chains are read under. A JOIN refreshes them under
//! the hold its group's frames are judged under; a link's handshake writes them before its first
//! data frame.
//!
//! The lease is judged here, once, for both kinds of peer ([`PeerRx::lapsed`]): a peer is lost once
//! its lease, capped by the transport's own, has run out since the millisecond it was last heard
//! in, as the session's `lease-expiry` reads it (`LeaseExpiry::lost_at`).

use core::sync::atomic::Ordering;

use wz_codecs::whatami::WhatAmI;

use crate::qos::Priority;
use crate::runtime_cell::WordCell;
use crate::session_zid::SessionZid;
use crate::sn::{RxAdmit, RxConduitWords, Sn};

/// What the gates of a peer read off the head of a `Frame` or a `Fragment` it sent, a link's peer
/// or a group's member alike: the conduit's priority, the channel and the number as the wire
/// carries it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RxHead {
    /// The conduit's priority; `DEFAULT` on a session or a member that negotiated none.
    pub priority: Priority,
    /// Whether the head is of the reliable channel.
    pub reliable: bool,
    /// The sequence number as the wire carries it.
    pub sn: u64,
}

/// What a transport keeps for one peer it receives from (the module's doc).
pub struct PeerRx<W: WordCell = core::cell::Cell<u64>> {
    /// The peer's zenoh id; `None` while the row holds no peer.
    zid: Option<SessionZid>,
    /// The peer's role, as its Init or JOIN stated it; `None` while the row holds no peer.
    whatami: Option<WhatAmI>,
    /// The gates of the peer's channels, one pair per conduit.
    gates: RxConduitWords<W>,
    /// The millisecond the peer was last heard in, on the session's monotonic clock.
    heard_ms: W,
    /// The lease the peer is held to, in milliseconds: the one it stated, before the transport's
    /// own cap ([`Self::lapsed`]).
    lease_ms: W,
    /// The protocol patch level the peer's fragment chains are read under
    /// ([`crate::extpatch::negotiate_patch`]).
    patch: W,
}

impl<W: WordCell> PeerRx<W> {
    /// A row that holds no peer, its gates on the ring of `mask`.
    pub fn new(mask: Sn) -> Self {
        Self {
            zid: None,
            whatami: None,
            gates: RxConduitWords::new(mask),
            heard_ms: W::new(0),
            lease_ms: W::new(0),
            patch: W::new(u64::from(crate::extpatch::NO_PATCH)),
        }
    }

    /// Hold the peer `zid` of role `whatami`, heard at `now_ms` and held to `lease_ms`: what a
    /// link's admitted Open and a member's JOIN do. The gates are seeded apart, by the Open's
    /// initial number or the JOIN's next numbers ([`Self::gates`]).
    pub fn admit(&mut self, zid: SessionZid, whatami: WhatAmI, lease_ms: u64, now_ms: u64) {
        self.zid = Some(zid);
        self.whatami = Some(whatami);
        self.lease_ms.store(lease_ms, Ordering::Relaxed);
        self.heard(now_ms);
    }

    /// Make the row hold no peer again, its gates admitting nothing on the ring they had: what a
    /// peer's loss and a link's reopen do.
    pub fn clear(&mut self) {
        self.zid = None;
        self.whatami = None;
        self.gates.clear();
        self.heard_ms.store(0, Ordering::Relaxed);
        self.lease_ms.store(0, Ordering::Relaxed);
        self.patch
            .store(u64::from(crate::extpatch::NO_PATCH), Ordering::Relaxed);
    }

    /// Keep the id of the peer that left a row just cleared: what a group's table tells that
    /// peer's return by ([`crate::multicast_dispatch`]). The row holds no peer by it; the table's
    /// own address of the row says whether one does.
    #[cfg(feature = "session-multicast")]
    pub(crate) fn keep_id(&mut self, left: SessionZid) {
        self.zid = Some(left);
    }

    /// The peer's zenoh id, `None` while the row holds no peer.
    pub fn zid(&self) -> Option<&SessionZid> {
        self.zid.as_ref()
    }

    /// The peer's role, `None` while the row holds no peer.
    pub fn whatami(&self) -> Option<WhatAmI> {
        self.whatami
    }

    /// The gates of the peer's channels, which a link's Open and a member's JOIN seed.
    pub fn gates(&self) -> &RxConduitWords<W> {
        &self.gates
    }

    /// Judge the head of one `Frame` or `Fragment` of the peer on its conduit's channel: the one
    /// gate a link's frames and a member's pass, the baseline moved as the verdict says.
    #[inline]
    pub fn admit_head(&self, head: RxHead) -> RxAdmit {
        self.gates
            .admit_judged(head.priority, head.reliable, crate::sn::from_wire(head.sn))
    }

    /// The peer was heard at `now_ms`: what every message read from it is.
    #[inline]
    pub fn heard(&self, now_ms: u64) {
        self.heard_ms.store(now_ms, Ordering::Relaxed);
    }

    /// Hold the peer to `lease_ms` from now on: a lease adopted, or restated by a JOIN.
    pub fn hold_to(&self, lease_ms: u64) {
        self.lease_ms.store(lease_ms, Ordering::Relaxed);
    }

    /// The lease the peer is held to, as it stated it; `None` for a row that holds no peer.
    pub fn lease_ms(&self) -> Option<u64> {
        self.zid?;
        Some(self.lease_ms.load(Ordering::Relaxed))
    }

    /// Read the peer's fragment chains under the patch level `patch` from now on.
    pub fn read_chains_at(&self, patch: u8) {
        self.patch.store(u64::from(patch), Ordering::Relaxed);
    }

    /// Whether the peer's fragment chains are read under the start and drop markers.
    #[inline]
    pub fn honours_fragment_markers(&self) -> bool {
        u8::try_from(self.patch.load(Ordering::Relaxed))
            .is_ok_and(crate::extpatch::has_fragmentation_markers)
    }

    /// The first millisecond at which [`Self::lapsed`] answers `true` as the peer was last heard,
    /// its lease capped at `cap_ms`, under `rule` (`LeaseExpiry::lost_at`); `None` for a row
    /// that holds no peer. A host holds it as the peer's lease due and reads it anew when that due
    /// comes: a receipt since only moves it later.
    pub fn lapse_due_ms(&self, rule: crate::policy::LeaseExpiry, cap_ms: u64) -> Option<u64> {
        self.zid?;
        let lease_ms = self.lease_ms.load(Ordering::Relaxed).min(cap_ms);
        Some(rule.lost_at(self.heard_ms.load(Ordering::Relaxed), lease_ms))
    }

    /// Whether the peer's lease, capped at `cap_ms`, has run out at `now_ms` under `rule` since
    /// the millisecond it was last heard in: a reading names the millisecond that has begun, so the
    /// window runs from its end, and a peer is never lost before a whole lease has passed. A row
    /// that holds no peer has none to lose.
    pub fn lapsed(&self, now_ms: u64, rule: crate::policy::LeaseExpiry, cap_ms: u64) -> bool {
        self.lapse_due_ms(rule, cap_ms)
            .is_some_and(|due_ms| now_ms >= due_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::{PeerRx, RxHead};
    use crate::policy::LeaseExpiry;
    use crate::qos::Priority;
    use crate::sn::{from_wire, mask_from_res, RxAdmit};
    use wz_codecs::whatami::WhatAmI;

    /// The head of a frame of the DEFAULT conduit numbered `sn` on `reliable`'s channel.
    fn head(reliable: bool, sn: u64) -> RxHead {
        RxHead {
            priority: Priority::DEFAULT,
            reliable,
            sn,
        }
    }

    /// zenoh's rule, which every test here but the once-a-lease one judges by.
    const ZENOH: LeaseExpiry = LeaseExpiry::AfterLastReceipt;

    fn row() -> PeerRx {
        PeerRx::new(mask_from_res(2))
    }

    fn admitted(lease_ms: u64, now_ms: u64) -> PeerRx {
        let mut peer = row();
        peer.admit([1, 2, 3, 4].into(), WhatAmI::Peer, lease_ms, now_ms);
        peer
    }

    /// A peer is lost once its lease has wholly passed since the millisecond it was last heard in,
    /// and not a millisecond before; a receipt starts the lease again. Turned red by a judge that
    /// reads the lease from the stamp itself (`>=`), or that a receipt does not move.
    #[test]
    fn a_peer_lapses_a_whole_lease_after_it_was_last_heard() {
        let peer = admitted(100, 10);
        assert!(
            !peer.lapsed(110, ZENOH, u64::MAX),
            "a whole lease has not passed"
        );
        assert!(peer.lapsed(111, ZENOH, u64::MAX));
        peer.heard(50);
        assert!(
            !peer.lapsed(150, ZENOH, u64::MAX),
            "the receipt started it again"
        );
        assert!(peer.lapsed(151, ZENOH, u64::MAX));
    }

    /// The lease due is the first millisecond the peer is judged lapsed, read as it was last heard:
    /// one before it the peer stands, at it the peer has lapsed, and a receipt moves it. A row that
    /// holds no peer has none. Turned red by a due one millisecond off `lapsed` either way.
    #[test]
    fn the_lease_due_is_the_first_millisecond_the_peer_has_lapsed() {
        let peer = admitted(100, 10);
        let due = peer.lapse_due_ms(ZENOH, u64::MAX).expect("a peer is held");
        assert!(
            !peer.lapsed(due - 1, ZENOH, u64::MAX),
            "CONTROL: the peer stands before it"
        );
        assert!(peer.lapsed(due, ZENOH, u64::MAX));
        assert_eq!(
            peer.lapse_due_ms(ZENOH, 40),
            Some(10 + 40 + 1),
            "the cap is the shorter"
        );
        peer.heard(50);
        assert_eq!(
            peer.lapse_due_ms(ZENOH, u64::MAX),
            Some(151),
            "a receipt moves it later"
        );
        assert_eq!(row().lapse_due_ms(ZENOH, u64::MAX), None);
    }

    /// The lease a peer states is held to the transport's own when that is shorter, and a row that
    /// holds no peer, or no longer does, never lapses. Turned red by a judge that ignores the cap,
    /// or one that judges an empty row.
    #[test]
    fn a_lease_is_capped_by_the_transports_and_an_empty_row_never_lapses() {
        let mut peer = admitted(100, 10);
        assert!(peer.lapsed(51, ZENOH, 40), "the cap is the shorter");
        assert!(!peer.lapsed(50, ZENOH, 40));
        peer.hold_to(20);
        assert!(
            peer.lapsed(31, ZENOH, 40),
            "the adopted lease is the shorter now"
        );
        peer.clear();
        assert!(!peer.lapsed(u64::MAX, ZENOH, 0));
        assert!(!row().lapsed(u64::MAX, ZENOH, 0));
        assert!(peer.zid().is_none() && peer.whatami().is_none());
    }

    /// The lease a row reports is the one its peer stated last, uncapped, and a row that holds no
    /// peer reports none. Turned red by a reading of a cleared row's last lease.
    #[test]
    fn a_rows_lease_is_its_peers_last_stated_and_an_empty_rows_none() {
        let mut peer = admitted(100, 10);
        assert_eq!(peer.lease_ms(), Some(100));
        peer.hold_to(20);
        assert_eq!(peer.lease_ms(), Some(20), "restated");
        peer.clear();
        assert_eq!(peer.lease_ms(), None);
        assert_eq!(row().lease_ms(), None);
    }

    /// The row's gates judge each channel of a conduit apart, from where a JOIN seeded them, and a
    /// cleared row's gates admit the first frame they see. Turned red by a row that judges both
    /// channels on one gate, or a clear that keeps a baseline.
    #[test]
    fn the_rows_gates_judge_each_channel_from_its_seed() {
        let mut peer = admitted(100, 0);
        peer.gates()
            .seed_join(mask_from_res(2), from_wire(5), from_wire(9));
        assert_eq!(peer.admit_head(head(true, 5)), RxAdmit::Accept);
        assert_eq!(peer.admit_head(head(true, 5)), RxAdmit::Stale);
        assert_eq!(peer.admit_head(head(false, 9)), RxAdmit::Accept);
        peer.clear();
        assert_eq!(peer.admit_head(head(true, 3)), RxAdmit::Accept);
    }

    /// Chains are read under the markers only once a patch level that has them is set, and not
    /// after the row is cleared. Turned red by a row that starts with the markers or keeps them
    /// across a clear.
    #[test]
    fn the_markers_follow_the_patch_level_set_and_go_with_a_clear() {
        let mut peer = admitted(100, 0);
        assert!(!peer.honours_fragment_markers());
        peer.read_chains_at(1);
        assert!(peer.honours_fragment_markers());
        peer.clear();
        assert!(!peer.honours_fragment_markers());
    }

    /// Under `once-a-lease` the peer is judged at each multiple of its lease: one heard in a lease
    /// is kept by the judgment that ends it and lost at the next, a receipt in the same lease moves
    /// nothing and one in a later lease moves the loss by whole leases, and it is never lost
    /// before zenoh's rule would lose it. The CONTROL is zenoh's rule over the same receipts.
    /// Turned red by a loss off the multiples of the lease, by one a receipt in the same lease
    /// moves, or by one before zenoh's.
    #[test]
    fn under_once_a_lease_a_peer_is_lost_at_the_second_judgment_after_it_was_heard() {
        const PICO: LeaseExpiry = LeaseExpiry::OnceALease;
        let peer = admitted(100, 10);
        assert_eq!(peer.lapse_due_ms(ZENOH, u64::MAX), Some(111), "CONTROL");
        assert_eq!(peer.lapse_due_ms(PICO, u64::MAX), Some(200));
        assert!(
            !peer.lapsed(199, PICO, u64::MAX),
            "the judgment at 100 kept it"
        );
        assert!(
            peer.lapsed(200, PICO, u64::MAX),
            "the one at 200 heard nothing since"
        );
        peer.heard(99);
        assert_eq!(
            peer.lapse_due_ms(PICO, u64::MAX),
            Some(200),
            "a receipt in the same lease moves nothing"
        );
        peer.heard(100);
        assert_eq!(
            peer.lapse_due_ms(PICO, u64::MAX),
            Some(300),
            "one in the next moves it a lease"
        );
        assert_eq!(peer.lapse_due_ms(ZENOH, u64::MAX), Some(201), "CONTROL");
        assert_eq!(
            peer.lapse_due_ms(PICO, 40),
            Some(160),
            "the cap is the lease judged by"
        );
        for heard_ms in [0, 1, 39, 40, 41, 99, 1_000] {
            assert!(
                PICO.lost_at(heard_ms, 40) >= ZENOH.lost_at(heard_ms, 40)
                    && PICO.lost_at(heard_ms, 40) <= heard_ms + 2 * 40,
                "between zenoh's loss and two leases after {heard_ms}"
            );
        }
        assert_eq!(
            PICO.lost_at(7, 0),
            ZENOH.lost_at(7, 0),
            "no lease, no lease to judge"
        );
    }
}
