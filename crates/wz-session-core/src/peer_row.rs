// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! One peer's row: what a session keeps of one face and its link, in one value of the session's
//! table of faces ([`crate::face_table::FaceTable`]), as zenoh-pico keeps a peer in one record
//! (`include/zenoh-pico/transport/transport.h` @ `typedef struct _z_transport_peer_unicast_t`):
//! the face's number and the life of its link, the columns of what its peer wrote, what its
//! watchers are still to be told, what its life left of the link, the link it holds, the dial
//! under way and what the engine keeps of the link beside them.
//!
//! The parts whose types are an engine's are named by the engine ([`PeerParts`]); the row lays
//! them out in one place and is the one owner of each. A row is many kilobytes and is written
//! where it lies, never moved: its columns are written through a pointer to each as its place is
//! taken, and the row is whole once they are.
//!
//! The part of a peer every transport keeps alike, a unicast link's one peer and each member of a
//! group, is one value ([`PeerCommon`]), as zenoh-pico keeps one `_z_transport_peer_common_t` for
//! both (`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @
//! `} _z_transport_peer_common_t;`). The peer's identity is written once by whoever admits it,
//! under `&mut`: the admitted Open of a link, the first JOIN of a member. What the receive and the
//! lease job read under no lock is a word of the runtime's (`W`): the gates of the peer's channels,
//! the instant it was last heard, the lease it is held to and the patch level its fragment chains
//! are read under. A JOIN refreshes them under the hold its group's frames are judged under; a
//! link's handshake writes them before its first data frame.
//!
//! The lease is judged there, once, for both kinds of peer ([`PeerCommon::lapsed`]): a peer is
//! lost once its lease has wholly passed since the millisecond it
//! was last heard in. A group judges each of its members so, at its own lapse
//! (`MulticastDispatcher::sweep_one`).
//!
//! # Lines
//!
//! A row is many cache lines long, and a message or a step that finds nothing to do reads a few
//! words of it. In the compiler's order those words lie wherever their size and alignment put
//! them, a line for each few bytes. So each part of a row is laid out as declared (`repr(C)`), the
//! words every message reads at one end of it and what a link's making, its loss or a rare message
//! reads at the other, and the parts stand so that the ends every message reads meet. A field goes
//! to the end its readers are at; the fields smaller than a word stand in one run, so the order
//! costs the row no byte. Where a run every message reads must not grow past a line or two, its
//! length is asserted beside the part (`offset_of!`).

#[cfg(feature = "session-unicast")]
use core::cell::UnsafeCell;
#[cfg(feature = "session-unicast")]
use core::mem::ManuallyDrop;
use core::mem::MaybeUninit;
#[cfg(feature = "session-unicast")]
use core::ptr::{addr_of_mut, NonNull};
use core::sync::atomic::Ordering;

use wz_codecs::whatami::WhatAmI;

#[cfg(feature = "session-unicast")]
use crate::bounded::{left_empty, ZeroEmpty, ZeroOption};
#[cfg(feature = "session-unicast")]
use crate::face_table::Strided;
#[cfg(feature = "session-unicast")]
use crate::link_life::{FaceLife, LinkRole, LinkTimes, UnicastLink};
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

/// What a transport keeps for one peer it receives from, a link's peer and a group's member
/// alike (the module's doc).
///
/// Laid out as declared (`repr(C)`), the gates each frame is judged by last (`peer_row`, "Lines").
#[repr(C)]
pub struct PeerCommon<W: WordCell = core::cell::Cell<u64>, N = ()> {
    /// The peer's zenoh id; `None` while the row holds no peer, but for one it remembers
    /// ([`Self::remember`]). The gates are those of the peer named, and admitted nothing where none
    /// is.
    zid: Option<SessionZid>,
    /// The peer's role, as its Init or JOIN stated it; `None` while the row holds no peer.
    whatami: Option<WhatAmI>,
    /// What the peer's table notes of it beside what every transport keeps: up to four bytes, which
    /// lie in those the id and the role leave ahead of the words. Nothing of a link's peer.
    noted: N,
    /// The millisecond the peer was last heard in, on the session's monotonic clock; of one the row
    /// remembers, where it stood and till when it is kept ([`Self::remember`]).
    heard_ms: W,
    /// The lease the peer is held to, in milliseconds: the one it stated, before the transport's
    /// own cap ([`Self::lapsed`]); of one the row remembers, when that ran out ([`Self::remember`]).
    lease_ms: W,
    /// The protocol patch level the peer's fragment chains are read under
    /// ([`crate::extpatch::negotiate_patch`]).
    patch: W,
    /// The gates of the peer's channels, one pair per conduit.
    gates: RxConduitWords<W>,
}

// The id, the role and a noted number end where the words of a 64-bit alignment begin.
const _: () = assert!(
    core::mem::offset_of!(PeerCommon<core::cell::Cell<u64>, u32>, heard_ms) == 24,
    "what a table notes of a peer takes bytes of its own"
);

/// How many leases from when it was last heard a peer is kept in the row that remembers it, ahead of
/// another met first: a table that may add a row adds it while the row is kept. A hold-down as TCP's
/// TIME-WAIT is one (RFC 9293, 3.6.1), so the rows of peers that never come back are bounded by
/// those let go of in that time. The silence a peer's numbers are taken to go on past
/// (`PeerSlot::FRAMES_UNHEARD` of a group's table).
const KEPT_LEASES: u64 = 6;

/// How long of a remembered peer's address `PeerCommon::heard_ms` holds in its low bits.
const REMEMBERED_AT_BITS: u32 = 32;

impl<W: WordCell, N: Copy + Default> PeerCommon<W, N> {
    /// A row that holds no peer, its gates on the ring of `mask`.
    pub fn new(mask: Sn) -> Self {
        let mut row = MaybeUninit::uninit();
        // SAFETY: the place is this frame's, aligned for a row, and written whole.
        unsafe {
            Self::write_at(row.as_mut_ptr(), mask);
            row.assume_init()
        }
    }

    /// [`Self::new`] written at `at` field by field, for a row made where it stays: a value of it
    /// would bring the bytes of the room of the id it has none of out of the frame of its making.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped.
    #[inline]
    pub unsafe fn write_at(at: *mut Self, mask: Sn) {
        write_fields!(
            at,
            PeerCommon {
                zid: None,
                whatami: None,
                noted: N::default(),
                gates: RxConduitWords::new(mask),
                heard_ms: W::new(0),
                lease_ms: W::new(0),
                patch: W::new(u64::from(crate::extpatch::NO_PATCH)),
            } in_place {}
        );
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
        self.gates.clear();
        self.remember(0);
    }

    /// Note `noted` of the peer the row holds.
    pub fn note(&mut self, noted: N) {
        self.noted = noted;
    }

    /// What [`Self::note`] was given last, the default before any.
    pub fn noted(&self) -> N {
        self.noted
    }

    /// Hold the peer no more and remember it: one let go of while it may still stand, which its table
    /// knows by its id when it is met again, by `at`, what its table makes of the address it stood at,
    /// and by its gates, which stay where it was heard last. It is kept for [`KEPT_LEASES`] of its own
    /// from then ([`Self::is_kept`]), and when its lease ran out stays known
    /// ([`Self::had_lapsed`]). A table clears the row ([`Self::clear`]) before it admits
    /// another peer to it.
    pub fn remember(&mut self, at: u32) {
        self.whatami = None;
        let lease_ms = self.lease_ms.load(Ordering::Relaxed);
        let heard_ms = self.heard_ms.load(Ordering::Relaxed);
        let until_ms = heard_ms.saturating_add(lease_ms.saturating_mul(KEPT_LEASES));
        let lapse_ms = self.lapse_due_ms().unwrap_or(0);
        let lapse_ms = lapse_ms.min(heard_ms.saturating_add(i32::MAX as u64));
        let word = until_ms.wrapping_shl(REMEMBERED_AT_BITS) | u64::from(at);
        self.heard_ms.store(word, Ordering::Relaxed);
        let word = lapse_ms.wrapping_shl(REMEMBERED_AT_BITS);
        self.lease_ms.store(word, Ordering::Relaxed);
        self.read_chains_at(crate::extpatch::NO_PATCH);
    }

    /// Whether the lease of the peer the row remembers had run out at `at_ms` ([`Self::lapse_due_ms`]),
    /// a time within 24 days of that.
    pub(crate) fn had_lapsed(&self, at_ms: u64) -> bool {
        let lapse_ms = self.lease_ms.load(Ordering::Relaxed) >> REMEMBERED_AT_BITS;
        let since_ms = (at_ms as u32).wrapping_sub(lapse_ms as u32);
        self.zid.is_some() && since_ms <= u32::MAX >> 1
    }

    /// The millisecond the peer the row holds was last heard in.
    pub(crate) fn heard_at_ms(&self) -> u64 {
        self.heard_ms.load(Ordering::Relaxed)
    }

    /// A frame of the remembered peer, of head `head`, arrived and was not read: `numbers` of its
    /// channel are not lost, its own and any its sender says by it that it left out. One behind what
    /// was heard counts none: its number was met as a later one was read.
    #[cfg(wz_group_counts_loss)]
    pub(crate) fn turn_away(&self, head: RxHead, numbers: u32) {
        let sn = crate::sn::from_wire(head.sn);
        if self.gates.admits(head.priority, head.reliable, sn) {
            let held = self.turned_away();
            let more = u64::from(numbers.min(u32::MAX.wrapping_sub(held)));
            let word = self.lease_ms.load(Ordering::Relaxed);
            self.lease_ms
                .store(word.wrapping_add(more), Ordering::Relaxed);
        }
    }

    /// How many numbers of the remembered peer are known not to be lost though none was read
    /// ([`Self::turn_away`]), kept below when its lease ran out ([`Self::remember`]).
    #[cfg(wz_group_counts_loss)]
    pub(crate) fn turned_away(&self) -> u32 {
        self.lease_ms.load(Ordering::Relaxed) as u32
    }

    /// What [`Self::remember`] was told of the address of the peer the row remembers.
    pub fn remembered_at(&self) -> u32 {
        self.heard_ms.load(Ordering::Relaxed) as u32
    }

    /// Whether the row remembers a peer it is to keep at `now_ms` ([`Self::remember`]). The instant is
    /// read by the bits the word has for it, which go round in weeks: one past for half of those reads
    /// as one to come, and costs its table a row.
    pub fn is_kept(&self, now_ms: u64) -> bool {
        let until_ms = self.heard_ms.load(Ordering::Relaxed) >> REMEMBERED_AT_BITS;
        let left_ms = (until_ms as u32).wrapping_sub(now_ms as u32);
        self.zid.is_some() && (1..=u32::MAX >> 1).contains(&left_ms)
    }

    /// The peer's zenoh id, `None` while the row holds no peer and remembers none.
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

    /// The peer's link is gone and the next one is not yet admitted: every channel back to having
    /// admitted nothing, on the ring of `mask`, and the chains read under no markers. The identity
    /// and the lease are left to the admission that follows.
    pub fn reopen(&self, mask: Sn) {
        self.gates.clear();
        self.gates.set_ring(mask);
        self.read_chains_at(crate::extpatch::NO_PATCH);
    }

    /// Whether the peer's fragment chains are read under the start and drop markers.
    #[inline]
    pub fn honours_fragment_markers(&self) -> bool {
        u8::try_from(self.patch.load(Ordering::Relaxed))
            .is_ok_and(crate::extpatch::has_fragmentation_markers)
    }

    /// The first millisecond at which [`Self::lapsed`] answers `true` as the peer was last heard,
    /// `None` for a row that holds no peer. A host holds it as the
    /// peer's lease due and reads it anew when that due comes: a receipt since only moves it later.
    pub fn lapse_due_ms(&self) -> Option<u64> {
        self.zid?;
        Some(
            self.heard_ms
                .load(Ordering::Relaxed)
                .saturating_add(self.lease_ms.load(Ordering::Relaxed))
                .saturating_add(1),
        )
    }

    /// Whether the peer's lease has wholly passed at `now_ms` since the
    /// millisecond it was last heard in: a reading names the millisecond that has begun, so the
    /// window runs from its end, and a peer is never lost before a whole lease has passed. A row
    /// that holds no peer has none to lose.
    pub fn lapsed(&self, now_ms: u64) -> bool {
        self.lapse_due_ms().is_some_and(|due_ms| now_ms >= due_ms)
    }
}

/// What a session's kernel keeps of its peer (`SessionRuntime::KernelPeer`): nothing where the
/// peer's row keeps it, the peer itself where no row does.
pub trait KernelPeer<W: WordCell> {
    /// What the kernel keeps for a peer not yet admitted, its gates on the ring of `mask`.
    fn of_ring(mask: Sn) -> Self;
}

impl<W: WordCell> KernelPeer<W> for () {
    fn of_ring(_mask: Sn) -> Self {}
}

impl<W: WordCell> KernelPeer<W> for PeerCommon<W> {
    fn of_ring(mask: Sn) -> Self {
        Self::new(mask)
    }
}

#[cfg(test)]
mod common_tests {
    use super::{PeerCommon, RxHead};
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

    fn row() -> PeerCommon {
        PeerCommon::new(mask_from_res(2))
    }

    fn admitted(lease_ms: u64, now_ms: u64) -> PeerCommon {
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
        assert!(!peer.lapsed(110), "a whole lease has not passed");
        assert!(peer.lapsed(111));
        peer.heard(50);
        assert!(!peer.lapsed(150), "the receipt started it again");
        assert!(peer.lapsed(151));
    }

    /// The lease due is the first millisecond the peer is judged lapsed, read as it was last heard:
    /// one before it the peer stands, at it the peer has lapsed, and a receipt moves it. A row that
    /// holds no peer has none. Turned red by a due one millisecond off `lapsed` either way.
    #[test]
    fn the_lease_due_is_the_first_millisecond_the_peer_has_lapsed() {
        let peer = admitted(100, 10);
        let due = peer.lapse_due_ms().expect("a peer is held");
        assert!(!peer.lapsed(due - 1), "CONTROL: the peer stands before it");
        assert!(peer.lapsed(due));
        peer.heard(50);
        assert_eq!(peer.lapse_due_ms(), Some(151), "a receipt moves it later");
        assert_eq!(row().lapse_due_ms(), None);
    }

    /// A peer that states another lease is held for that one from its last receipt, and a row that
    /// holds no peer, or no longer does, never lapses. Turned red by a judge that keeps the first
    /// lease, or one that judges an empty row.
    #[test]
    fn a_restated_lease_holds_the_peer_and_an_empty_row_never_lapses() {
        let mut peer = admitted(100, 10);
        peer.hold_to(20);
        assert!(!peer.lapsed(30));
        assert!(peer.lapsed(31), "the restated lease has passed");
        peer.clear();
        assert!(!peer.lapsed(u64::MAX));
        assert!(!row().lapsed(u64::MAX));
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
            .seed_join(mask_from_res(2), from_wire(5), from_wire(9), true);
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

    /// A row that remembers a peer keeps its id and its gates and nothing else of it, and a cleared
    /// one neither. Turned red by gates cleared as the peer is let go of, or kept for the next one.
    #[test]
    fn a_remembered_peer_keeps_its_id_and_its_gates() {
        let mut peer = admitted(100, 10);
        assert_eq!(peer.admit_head(head(true, 5)), RxAdmit::Accept);
        peer.remember(7);
        assert_eq!(peer.zid(), Some(&[1, 2, 3, 4].into()));
        assert_eq!((peer.whatami(), peer.remembered_at()), (None, 7));
        assert_eq!(peer.gates().last_reliable(), Some(from_wire(5)));
        peer.clear();
        assert_eq!((peer.zid(), peer.remembered_at()), (None, 0));
        assert_eq!(peer.gates().last_reliable(), None);
    }

    /// A row keeps the peer it remembers for six of its leases from when it was last heard, over the
    /// end of the bits the instant is held by too, and a cleared one keeps none. Turned red by a peer
    /// kept from the clock's 0, for a lease that is not its own, or read by its address.
    #[test]
    fn a_remembered_peer_is_kept_for_six_of_its_leases() {
        for heard_ms in [10, u64::from(u32::MAX) - 300] {
            let mut peer = admitted(100, heard_ms);
            peer.remember(u32::MAX);
            assert_eq!(peer.remembered_at(), u32::MAX);
            assert!(peer.is_kept(heard_ms + 101), "as its lease ends");
            assert!(peer.is_kept(heard_ms + 599));
            assert!(!peer.is_kept(heard_ms + 600));
            peer.clear();
            assert!(!peer.is_kept(heard_ms + 101));
        }
    }

    /// The end of a remembered peer's lease stays known, over the end of the bits it is held by too and
    /// of a lease longer than they tell apart. Turned red by an end read of the clock's 0, or by one of
    /// a lease not cut to them.
    #[test]
    fn a_remembered_peer_is_known_by_when_its_lease_ran_out() {
        for heard_ms in [10, u64::from(u32::MAX) - 50] {
            let mut peer = admitted(100, heard_ms);
            let due_ms = peer.lapse_due_ms().expect("a peer stands");
            peer.remember(7);
            assert!(!peer.had_lapsed(due_ms - 1) && peer.had_lapsed(due_ms));
            peer.clear();
            assert!(!peer.had_lapsed(due_ms), "of nobody");
        }
        let mut peer = admitted(u64::MAX, 10);
        peer.remember(7);
        assert!(!peer.had_lapsed(1 << 30));
    }

    /// The numbers a remembered peer's frames say were not lost are counted, those of a frame behind
    /// what was heard are not, and none moves the gates. Turned red by a count that takes every frame,
    /// or by one kept for the next peer remembered.
    #[cfg(wz_group_counts_loss)]
    #[test]
    fn the_frames_of_a_remembered_peer_are_counted_and_move_nothing() {
        let mut peer = admitted(100, 10);
        assert_eq!(peer.admit_head(head(true, 5)), RxAdmit::Accept);
        peer.remember(7);
        assert_eq!(peer.turned_away(), 0, "none yet, whatever lease it stated");
        peer.turn_away(head(true, 9), 2);
        peer.turn_away(head(true, 7), 1);
        peer.turn_away(head(true, 5), 1);
        assert_eq!(peer.turned_away(), 3);
        assert!(!peer.had_lapsed(110) && peer.had_lapsed(111), "as it was");
        assert_eq!(peer.gates().last_reliable(), Some(from_wire(5)));
        peer.clear();
        assert_eq!(peer.turned_away(), 0);
    }

    /// A reopen leaves the gates admitting the first frame they see on the ring it names, the
    /// chains under no markers, and the peer's identity as it was. Turned red by a reopen that keeps
    /// a baseline, the old ring or the markers, or that forgets the peer.
    #[test]
    fn a_reopen_clears_the_gates_onto_its_ring_and_keeps_the_peer() {
        let peer = admitted(100, 0);
        peer.gates().seed(from_wire(5));
        peer.read_chains_at(1);
        assert_eq!(
            peer.admit_head(head(true, 3)),
            RxAdmit::Stale,
            "CONTROL: seeded at 5"
        );
        peer.reopen(mask_from_res(0));
        assert_eq!(peer.gates().ring(), mask_from_res(0));
        assert_eq!(peer.admit_head(head(true, 3)), RxAdmit::Accept);
        assert!(!peer.honours_fragment_markers());
        assert!(
            peer.zid().is_some(),
            "the identity is the next admission's to write"
        );
    }
}

/// The types an engine lays one peer's row out of ([`PeerRow`]).
#[cfg(feature = "session-unicast")]
pub trait PeerParts: 'static {
    /// The columns of what the face's peer wrote and is owed, and how the face reads its peer's
    /// Responses: the session's half of the face.
    type Row: 'static;
    /// What the face's watchers are still to be told of it.
    type Told: 'static;
    /// What the row keeps of its link while the link is in its handshake or up.
    type Placed: 'static;
    /// What the row keeps of a link made for the face whose handshake is not begun.
    type Made: 'static;
    /// A dial under way of the face's link.
    type Dial: 'static;
    /// Where the telling of the session's declarations to the link's peer stands.
    type Replay: 'static;
    /// What the link said of its peer when it came up, while it is up.
    type Facts: 'static;
    /// The rate limits of the session's ingress rules as the face's link runs them.
    type Ingress: 'static;
    /// What the face's links lost in the lives that ended.
    type Lost: 'static;
    /// The row's read slot: what a read holds while it steps the link's receive.
    type Slot: 'static;
    /// What the engine keeps of the row beside its parts, each a word or a cell the reads and the
    /// sends share with no hold of the session.
    type Words: 'static;
    /// The place the send part of the row's link lies in.
    type Site: 'static;
    /// Where the session of the link placed in the row lies.
    type Session: 'static;
    /// Where the link placed in the row lies.
    type Body: 'static;
    /// What the row holds of the group a group's row stands for: its members' rows.
    type Group: 'static;
    /// Where the row's link stands ([`FaceLife`]), a group's joins walked by the same life as a
    /// link's dials.
    type Life: 'static;
    /// What the row's life left of its link ([`FaceUp`](crate::face_table::FaceUp)), for a row whose place holds a link;
    /// nothing for a row that holds none.
    type Up: 'static;
    /// What every transport keeps alike of the row's peer (`PeerCommon`), for a row that stands
    /// for one peer; nothing for a row that stands for many.
    type Common: 'static;

    /// Let go of what the row holds that its fields do not drop by themselves, before they drop:
    /// the row's last act ([`PeerRow`]'s drop).
    fn drop_row(_row: &mut PeerRow<Self>)
    where
        Self: Sized,
    {
    }
}

/// What a face holds for its link: nothing, a dial under way, or the link a dial made or a port
/// gave. Where the link stands (dialled, in its handshake, up, waiting, standing by) is the row's
/// life's alone ([`PeerLocked::life`]); this is the I/O that life asks for. A dial under way lies in
/// the row's `dial`.
#[cfg(feature = "session-unicast")]
pub enum LinkStage<W, M = core::convert::Infallible> {
    /// No link: not dialled yet, between two dials, waiting to dial again, or standing by.
    Idle,
    /// A dial under way, in the row's `dial`.
    Dialing,
    /// A link made for the face whose handshake is not begun: the face's one owner of the link
    /// from its dial's answer to its placing, let go of with any link put in its place. No send
    /// goes through it.
    Made(M),
    /// A link in its handshake or established: the session's sends go through it once it is up.
    Placed(W),
}

#[cfg(feature = "session-unicast")]
impl<W, M> LinkStage<W, M> {
    /// What the row keeps of the link while it is in its handshake or up.
    pub fn placed(&self) -> Option<&W> {
        match self {
            LinkStage::Placed(placed) => Some(placed),
            _ => None,
        }
    }
}

/// One peer's row; see the module. The row stands for the session's life, made at its place's
/// first face; a face holds its locked part from its take of the place to its let go
/// ([`Self::locked_at`]), and the rest is shared, with no hold of the session, by the reads and the
/// sends of the face's link.
///
/// Laid out as declared (`repr(C)`): the parts written as the row is made, then the rooms written
/// once something comes to lie in them: what a dial, a link or a refusal of one leaves (the end of
/// `locked`) and the link placed in the row. A row no link was placed in, as the dial role's of a session that only listens, so
/// writes its front alone ([`Self::MADE_BYTES`]): in the compiler's order the rooms lay between the
/// parts, and the row of a session with no link was written at both of its ends, a page each.
/// First of the parts, those each message reads.
#[cfg(feature = "session-unicast")]
#[repr(C)]
pub struct PeerRow<K: PeerParts> {
    /// The place the send part of the row's link lies in. Dropped by the row, after `slot` and
    /// before `words`.
    pub site: ManuallyDrop<K::Site>,
    /// What the engine keeps beside the row's parts. Dropped after the parts whose drop may reach
    /// the words (the read slot's, the send place's); what the words hold that must go before the
    /// send place, the engine lets go of first ([`PeerParts::drop_row`]).
    pub words: K::Words,
    /// What every transport keeps alike of the row's peer: its gates, read by the row's receive
    /// under no hold of the session and lent to each step of the link's session.
    pub common: K::Common,
    /// What the row holds of the group a group's row stands for: its members' rows.
    pub group: K::Group,
    /// The row's read slot: what a read holds while it steps the link's receive. Dropped by the
    /// row, first of its parts, once the engine let go of what goes before it
    /// ([`PeerParts::drop_row`]).
    pub slot: ManuallyDrop<K::Slot>,
    /// The part the session's lock guards: reached only through the table of faces, whose hold
    /// is the proof that the lock is held, and so never read through a shared borrow of the row.
    /// Last of the parts a making writes, as it ends in those left zero.
    locked: UnsafeCell<MaybeUninit<PeerLocked<K>>>,
    /// Where the session of the link placed in the row lies.
    pub session: K::Session,
    /// Where the link placed in the row lies.
    pub body: K::Body,
}

// SAFETY: the locked part is reached only under the session's lock, through the table of faces
// (`Self::locked_at`), whose lock vouches for its values as it does for every other value the
// session's state holds; the row is shared as its other parts are.
#[cfg(feature = "session-unicast")]
unsafe impl<K: PeerParts> Sync for PeerRow<K>
where
    K::Slot: Sync,
    K::Words: Sync,
    K::Site: Sync,
    K::Session: Sync,
    K::Body: Sync,
    K::Group: Sync,
    K::Common: Sync,
{
}

// SAFETY: as `Sync`: the locked part goes with the row only as the session's state goes, under its
// lock's vouching.
#[cfg(feature = "session-unicast")]
unsafe impl<K: PeerParts> Send for PeerRow<K>
where
    K::Slot: Send,
    K::Words: Send,
    K::Site: Send,
    K::Session: Send,
    K::Body: Send,
    K::Group: Send,
    K::Common: Send,
{
}

#[cfg(feature = "session-unicast")]
impl<K: PeerParts> PeerRow<K> {
    /// The locked part of the row at `at`, reached from the row's own pointer, so a place the
    /// table of faces hands out keeps the row's provenance; nothing is read.
    ///
    /// # Safety
    /// `at` points inside one allocation, at a place aligned for a row.
    pub unsafe fn locked_at(at: *mut Self) -> *mut PeerLocked<K> {
        // SAFETY: the caller's contract; a field's place is taken, not read. `UnsafeCell` and
        // `MaybeUninit` are each laid out as the value they hold.
        unsafe { UnsafeCell::raw_get(core::ptr::addr_of!((*at).locked)) }.cast()
    }

    /// The places of a range of the table of faces in the rows of that range: each is the locked
    /// part of its row ([`Self::locked_at`]), so the table's hold of a place is a hold of that part
    /// and of nothing else of the row.
    ///
    /// # Safety
    /// `first` and each `stride` bytes after it, `rows` times, are places of rows aligned for a
    /// row, inside one allocation that stays where it is for as long as the store stands, `stride`
    /// is at least a row's size, and nothing but the store's table reaches a row's locked part.
    pub const unsafe fn locked_places(
        first: NonNull<Self>,
        stride: usize,
        rows: usize,
    ) -> Strided<PeerLocked<K>> {
        let part = core::mem::offset_of!(Self, locked);
        // SAFETY: the caller's contract: the first row's locked part lies in that row and each
        // other a stride after it. Named by a wrapping step, as no row need lie at `first` where
        // `rows` is none.
        unsafe {
            let first = NonNull::new_unchecked(first.as_ptr().cast::<u8>().wrapping_add(part));
            Strided::over(first, stride, rows)
        }
    }

    /// The bytes of a row from its first to the end of the parts the making of its first face
    /// writes: past them lie only what a dial, a link or a refusal of one leaves in the row, and the
    /// rooms of the link placed in it.
    // An `UnsafeCell` and a `MaybeUninit` are each laid out as the value they hold, so the locked
    // part's fields lie at its own offsets.
    pub const MADE_BYTES: usize = core::mem::offset_of!(Self, locked) + PeerLocked::<K>::MADE_BYTES;

    /// The engine's words of the row at `at`, named before the row is known to be made; nothing
    /// is read.
    ///
    /// # Safety
    /// As [`Self::locked_at`].
    pub unsafe fn words_at(at: *mut Self) -> *mut K::Words {
        // SAFETY: the caller's contract; a field's place is taken, not read.
        unsafe { core::ptr::addr_of_mut!((*at).words) }
    }
}

#[cfg(feature = "session-unicast")]
impl<K: PeerParts> Drop for PeerRow<K> {
    fn drop(&mut self) {
        K::drop_row(self);
        // SAFETY: each is dropped once, here, and read by nothing after: the row goes, and the
        // fields it drops by itself after this reach neither.
        unsafe {
            ManuallyDrop::drop(&mut self.slot);
            ManuallyDrop::drop(&mut self.site);
        }
    }
}

/// The part of one peer's row the session's lock guards ([`PeerRow::locked_at`]): held while a
/// face holds the row's place in the table of faces, written as it takes the place and dropped as
/// it lets go of it.
///
/// Laid out as declared (`repr(C)`): first what a face's making writes, then what holds something
/// only once a dial, a link or a refusal of one left it there. Each of those is empty at zero bytes
/// ([`ZeroEmpty`]) and the row is made in zeroed memory, so a place's first face writes none of
/// them and the pages they alone lie in stay unwritten.
#[cfg(feature = "session-unicast")]
#[repr(C)]
pub struct PeerLocked<K: PeerParts> {
    /// Where the face's link stands: the one state of it the session keeps, moved with the
    /// census of the session's faces (`FaceLife::input`).
    pub life: K::Life,
    /// The face's number, for as long as the session holds the face.
    pub id: u64,
    /// The session's half of the face: what its peer wrote and is owed.
    pub row: K::Row,
    /// The link the face holds.
    pub link: LinkStage<K::Placed, K::Made>,
    /// Where the telling of the session's declarations to the link's peer stands.
    pub replay: K::Replay,
    /// The rate limits of the session's ingress rules as the face's link runs them.
    pub ingress: K::Ingress,
    /// What the face's links lost in the lives that ended.
    pub lost: K::Lost,
    /// The row of the port the face's link was taken on, by which the handshakes of its listener
    /// entry are counted against a budget the entry states (`listen_shares`); none for a face
    /// that dials.
    #[cfg(feature = "listen-set")]
    pub taken_on: Option<u8>,
    /// Whether the row holds a face: a place taken for a face still being made, one whose face
    /// was dropped while the session keeps its row, and a group's hold none.
    pub held: bool,
    /// Whether a face was made here before, so the parts below lie as it left them; `false` in the
    /// zeroed memory the row is made in.
    pub made: bool,
    /// What the face's watchers are still to be told of it.
    pub told: K::Told,
    /// What the face's life left of its link, written by the look at the life.
    pub up: K::Up,
    /// What the link said of its peer when it came up, while it is up.
    pub facts: K::Facts,
    /// The dial under way of the face, while it dials: let go of before the link it made.
    pub dial: ZeroOption<K::Dial>,
}

// The dial goes ahead of the link it made, whatever the order the parts lie in.
#[cfg(feature = "session-unicast")]
impl<K: PeerParts> Drop for PeerLocked<K> {
    fn drop(&mut self) {
        self.dial.clear();
    }
}

#[cfg(feature = "session-unicast")]
impl<K: PeerParts> PeerLocked<K> {
    /// The bytes of the part from its first to the last the making of a place's first face writes:
    /// past them lie the parts left zero.
    pub const MADE_BYTES: usize = core::mem::offset_of!(Self, told);

    /// The bytes a later face's making writes zero past them: every part left zero, to the flag of
    /// the dial, whose place holds nothing without it.
    const LEFT_BYTES: usize =
        core::mem::offset_of!(Self, dial) + ZeroOption::<K::Dial>::FLAG_BYTES - Self::MADE_BYTES;

    /// The session's half of the row at `at`: what a maker of the set writes before the face's
    /// number and life are, and a region's walk reaches before the face is made.
    pub fn row_at(at: *mut Self) -> *mut K::Row {
        // An offset from the row's address, not a place reached through it: a pointer to no row
        // yet stays a pointer, and nothing is read.
        at.cast::<u8>()
            .wrapping_add(core::mem::offset_of!(Self, row))
            .cast()
    }

    /// Write the number and the life of the face the row at `at` is made for: `id`, and a life
    /// of `role` over `endpoints` endpoints counted in `times`, `Idle`, built where it lies.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and nothing else reaches the
    /// row's number and life; what they held is overwritten without being dropped.
    // Out of line: each face's open inlined the life's build in its row.
    #[inline(never)]
    pub unsafe fn write_face(
        at: *mut Self,
        id: u64,
        times: LinkTimes,
        role: LinkRole,
        endpoints: usize,
    ) where
        K: PeerParts<Life = FaceLife>,
    {
        // SAFETY: the caller's contract; the life is written whole by `init_in` (a
        // `MaybeUninit<T>` has the layout of `T`, and a `FaceLife` the layout of its life).
        unsafe {
            addr_of_mut!((*at).id).write(id);
            UnicastLink::init_in(
                &mut *addr_of_mut!((*at).life).cast::<MaybeUninit<UnicastLink>>(),
                times,
                role,
                endpoints,
            );
        }
    }

    /// Write every part of the row at `at` beside its session's half, its number and its life:
    /// nothing told of the face yet, no link and no dial, and what the engine keeps of the link
    /// as it keeps it of none; held as a face by `held`. The parts empty at zero bytes are left as
    /// they lie for a place's first face, and written zero over what an earlier face left.
    ///
    /// # Safety
    /// `at` is valid for reads and writes of a `Self` and aligned for it, and nothing else reaches
    /// the parts written; what they held is overwritten without being dropped. From `made` on, the
    /// place's bytes are zero, or a face was made there before by this and dropped.
    // Out of line: one body for every place a session makes, whichever role it is made for.
    #[inline(never)]
    pub unsafe fn write_parts(at: *mut Self, held: bool)
    where
        K::Told: ZeroEmpty,
        K::Replay: Default,
        K::Facts: ZeroEmpty,
        K::Ingress: Default,
        K::Lost: Default,
        K::Up: ZeroEmpty,
    {
        // A part added to the row and not written here or by its makers above would be read
        // uninitialised: this names every field with no `..`, so adding one does not compile
        // until it is named, and so written, here.
        let _every_part_is_written = |row: &Self| {
            let Self {
                id: _,
                life: _,
                row: _,
                told: _,
                up: _,
                held: _,
                made: _,
                dial: _,
                link: _,
                replay: _,
                facts: _,
                ingress: _,
                lost: _,
                #[cfg(feature = "listen-set")]
                    taken_on: _,
            } = row;
        };
        // SAFETY: the caller's contract; each part is written once through a pointer to it, those
        // past the front (`repr(C)`) by their bytes, whose zeros are each one's empty value.
        unsafe {
            left_empty(addr_of_mut!((*at).told));
            left_empty(addr_of_mut!((*at).up));
            left_empty(addr_of_mut!((*at).facts));
            left_empty(addr_of_mut!((*at).dial));
            if addr_of_mut!((*at).made).replace(true) {
                at.cast::<u8>()
                    .add(Self::MADE_BYTES)
                    .write_bytes(0, Self::LEFT_BYTES);
            }
            addr_of_mut!((*at).held).write(held);
            addr_of_mut!((*at).link).write(LinkStage::Idle);
            addr_of_mut!((*at).replay).write(K::Replay::default());
            addr_of_mut!((*at).ingress).write(K::Ingress::default());
            addr_of_mut!((*at).lost).write(K::Lost::default());
            #[cfg(feature = "listen-set")]
            addr_of_mut!((*at).taken_on).write(None);
        }
    }
}

#[cfg(all(test, feature = "session-unicast"))]
mod tests {
    use super::*;
    use crate::link_life::{LinkPhase, OpenRetry, PaceRule, Reconnect};

    /// A row whose parts are none of an engine's.
    struct Bare;

    impl PeerParts for Bare {
        type Row = ();
        type Told = ();
        type Placed = u8;
        type Made = u16;
        type Dial = ();
        type Replay = ();
        type Facts = ();
        type Ingress = ();
        type Lost = ();
        type Slot = ();
        type Words = ();
        type Site = ();
        type Session = ();
        type Body = ();
        type Group = ();
        type Common = ();
        type Life = FaceLife;
        type Up = crate::face_table::FaceUp;
    }

    /// The times a test's row counts its life in: none of them is reached, as nothing steps the
    /// life.
    const TIMES: LinkTimes = LinkTimes {
        open_timeout_ms: 1_000,
        open_counts: crate::link_life::OpenCounts::APART,
        redial_ms: None,
        dial_look_ms: 10,
        open_retry: OpenRetry::Once,
        pace: PaceRule::PICO,
        reconnect: Reconnect::AT_ONCE,
        holds_retried_endpoint: false,
    };

    /// A row's face is written where the row lies: its number, and an `Idle` life of the role it
    /// was made for. Turned red by a `write_face` that leaves the number or the life unwritten.
    #[test]
    fn a_rows_face_is_its_number_and_an_idle_life_of_its_role() {
        let mut row = MaybeUninit::<PeerLocked<Bare>>::uninit();
        let at = row.as_mut_ptr();
        // SAFETY: the row is this test's alone and aligned; only its number and life are written
        // and read, each through a pointer to it, and nothing of the row is dropped.
        let (id, phase, role) = unsafe {
            PeerLocked::write_face(at, 7, TIMES, LinkRole::Taken, 0);
            let life = &*addr_of_mut!((*at).life);
            (*addr_of_mut!((*at).id), life.phase(), life.role())
        };
        assert_eq!(id, 7);
        assert_eq!(phase, LinkPhase::Idle);
        assert_eq!(role, LinkRole::Taken);
    }

    /// A row's parts beside its face are written as a place is taken: held as the maker says, no
    /// link, no dial, no port it was taken on, and the engine's parts as they are of no link.
    /// Turned red by a `write_parts` that wrote `held` as anything but what it was handed, or
    /// left a link, a dial or the port of the row's last face in the row.
    #[test]
    fn a_rows_parts_are_written_holding_no_link_and_no_dial() {
        for held in [false, true] {
            let mut row = MaybeUninit::<PeerLocked<Bare>>::zeroed();
            let at = row.as_mut_ptr();
            // SAFETY: the row is this test's alone, aligned and zero; only its parts are written and
            // read, each through a pointer to it, and nothing of the row is dropped.
            let (written, idle, dial) = unsafe {
                // The port a face before this one was taken on, which the place's new face holds
                // none of.
                #[cfg(feature = "listen-set")]
                addr_of_mut!((*at).taken_on).write(Some(3));
                PeerLocked::write_parts(at, held);
                #[cfg(feature = "listen-set")]
                assert_eq!(*addr_of_mut!((*at).taken_on), None, "no port");
                (
                    *addr_of_mut!((*at).held),
                    matches!(*addr_of_mut!((*at).link), LinkStage::Idle),
                    (*addr_of_mut!((*at).dial)).is_none(),
                )
            };
            assert_eq!(written, held);
            assert!(idle, "no link");
            assert!(dial, "no dial");
        }
    }

    /// A row whose link leaves facts in it.
    struct Kept;

    impl PeerParts for Kept {
        type Row = ();
        type Told = u8;
        type Placed = u8;
        type Made = u16;
        type Dial = u32;
        type Replay = ();
        type Facts = ZeroOption<u64>;
        type Ingress = ();
        type Lost = ();
        type Slot = ();
        type Words = ();
        type Site = ();
        type Session = ();
        type Body = ();
        type Group = ();
        type Common = ();
        type Life = FaceLife;
        type Up = ();
    }

    /// A place's first face writes nothing past the row's front, and a later one finds nothing of
    /// the face before it there. Turned red by a `write_parts` that writes a part left zero, by
    /// one that takes a place's second face for its first, whose row would hold the facts and the
    /// dial of the face that went, or by a part declared past the front that a making writes.
    #[test]
    fn a_places_first_face_leaves_its_late_parts_and_a_later_one_empties_them() {
        const LEFT: u8 = 0x5a;
        type Row = PeerLocked<Kept>;
        let mut row = MaybeUninit::<Row>::zeroed();
        let at = row.as_mut_ptr();
        let bytes = core::mem::size_of::<Row>();
        // SAFETY: the row is this test's alone and aligned, zero but for the marks past its front,
        // which are read as bytes alone; its parts are read once the marks are written zero, and
        // none of them holds anything to drop.
        unsafe {
            at.cast::<u8>()
                .add(Row::MADE_BYTES)
                .write_bytes(LEFT, bytes - Row::MADE_BYTES);
            PeerLocked::write_parts(at, true);
            let past = core::slice::from_raw_parts(
                at.cast::<u8>().add(Row::MADE_BYTES),
                bytes - Row::MADE_BYTES,
            );
            assert!(
                past.iter().all(|byte| *byte == LEFT),
                "the first making writes past its front of {} bytes",
                Row::MADE_BYTES
            );
            PeerLocked::write_parts(at, true);
            assert_eq!(*addr_of_mut!((*at).told), 0, "nothing told");
            assert!((*addr_of_mut!((*at).facts)).is_none(), "no facts");
            assert!((*addr_of_mut!((*at).dial)).is_none(), "no dial");
        }
    }

    /// What a test's row drops, counted: its told part and its own drop.
    static TOLD_DROPS: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
    static ROW_DROPS: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

    /// A told part that counts its drops.
    struct CountedTold;

    // SAFETY: a type of no bytes, whose drop counts and gives nothing back.
    unsafe impl ZeroEmpty for CountedTold {}

    impl Drop for CountedTold {
        fn drop(&mut self) {
            TOLD_DROPS.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
        }
    }

    /// A row whose engine counts its drop and whose told part counts its own.
    struct Counted;

    impl PeerParts for Counted {
        type Row = ();
        type Told = CountedTold;
        type Placed = u8;
        type Made = u16;
        type Dial = ();
        type Replay = ();
        type Facts = ();
        type Ingress = ();
        type Lost = ();
        type Slot = ();
        type Words = u32;
        type Site = ();
        type Session = ();
        type Body = ();
        type Group = ();
        type Common = ();
        type Life = FaceLife;
        type Up = crate::face_table::FaceUp;

        fn drop_row(row: &mut PeerRow<Self>) {
            assert_eq!(row.words, 9, "the engine's drop sees the row whole");
            ROW_DROPS.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
        }
    }

    /// The locked part is written and read through the place `locked_at` names, inside the row,
    /// and the row's drop is the engine's once, leaving the locked part to the table of faces that
    /// let go of it. Turned red by a `locked_at` that names any other place than the row's cell, a
    /// drop that does not call `drop_row`, or one that drops the locked part.
    #[test]
    fn a_rows_locked_part_lies_in_its_cell_and_its_drop_is_the_engines() {
        let mut row = PeerRow::<Counted> {
            locked: UnsafeCell::new(MaybeUninit::zeroed()),
            slot: ManuallyDrop::new(()),
            words: 9,
            site: ManuallyDrop::new(()),
            session: (),
            body: (),
            group: (),
            common: (),
        };
        // SAFETY: the row is this test's alone and its locked part is written once through the
        // place, then read through the cell.
        let id = unsafe {
            let at = PeerRow::locked_at(core::ptr::addr_of_mut!(row));
            PeerLocked::write_face(at, 7, TIMES, LinkRole::Taken, 0);
            PeerLocked::write_parts(at, true);
            (*row.locked.get()).assume_init_ref().id
        };
        assert_eq!(id, 7);
        // SAFETY: as above; the words are read through the place `words_at` names.
        let words = unsafe { *PeerRow::words_at(core::ptr::addr_of_mut!(row)) };
        assert_eq!(words, 9);
        let told_before = TOLD_DROPS.load(core::sync::atomic::Ordering::SeqCst);
        drop(row);
        assert_eq!(ROW_DROPS.load(core::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(
            TOLD_DROPS.load(core::sync::atomic::Ordering::SeqCst),
            told_before,
            "the locked part is the table's to drop"
        );
    }

    /// What the two ranges' told parts drop, counted apart from the test above's.
    static LINK_TOLD_DROPS: core::sync::atomic::AtomicUsize =
        core::sync::atomic::AtomicUsize::new(0);
    static GROUP_TOLD_DROPS: core::sync::atomic::AtomicUsize =
        core::sync::atomic::AtomicUsize::new(0);

    /// A link's told part that counts its drops.
    struct LinkTold;

    // SAFETY: as `CountedTold`.
    unsafe impl ZeroEmpty for LinkTold {}

    impl Drop for LinkTold {
        fn drop(&mut self) {
            LINK_TOLD_DROPS.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
        }
    }

    /// A group's told part that counts its drops.
    struct GroupTold;

    // SAFETY: as `CountedTold`.
    unsafe impl ZeroEmpty for GroupTold {}

    impl Drop for GroupTold {
        fn drop(&mut self) {
            GROUP_TOLD_DROPS.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
        }
    }

    /// A link's row of the two ranges' test.
    struct Linked;

    impl PeerParts for Linked {
        type Row = ();
        type Told = LinkTold;
        type Placed = ();
        type Made = ();
        type Dial = ();
        type Replay = ();
        type Facts = ();
        type Ingress = ();
        type Lost = ();
        type Slot = ();
        type Words = u32;
        type Site = ();
        type Session = ();
        type Body = ();
        type Group = ();
        type Common = ();
        type Life = FaceLife;
        type Up = crate::face_table::FaceUp;
    }

    /// A group's row of the two ranges' test: a group part and nothing of a link.
    struct Grouped;

    impl PeerParts for Grouped {
        type Row = ();
        type Told = GroupTold;
        type Placed = ();
        type Made = core::convert::Infallible;
        type Dial = ();
        type Replay = ();
        type Facts = ();
        type Ingress = ();
        type Lost = ();
        type Slot = ();
        type Words = ();
        type Site = ();
        type Session = ();
        type Body = ();
        type Group = u64;
        type Common = ();
        type Life = FaceLife;
        type Up = crate::face_table::FaceUp;
    }

    /// A table over a store of faces' rows beside a store of groups' rows: a face's place is its
    /// row's locked part, no face is taken past the faces' rows, and the groups' rows are reached
    /// through the table and never dropped by it, as their owner keeps them. Turned red by a place
    /// that is not its row's locked part, by a face taken past its rows, or by a group's row
    /// dropped by the table.
    #[test]
    fn a_table_holds_faces_in_their_rows_and_never_drops_the_groups_rows() {
        use crate::face_table::{FaceKind, FaceTable, PlaceStore};
        type Table = FaceTable<
            PeerLocked<Linked>,
            Strided<PeerLocked<Linked>>,
            4,
            (),
            PeerLocked<Grouped>,
            Strided<PeerLocked<Grouped>>,
        >;
        let link_row = |words| PeerRow::<Linked> {
            locked: UnsafeCell::new(MaybeUninit::zeroed()),
            slot: ManuallyDrop::new(()),
            site: ManuallyDrop::new(()),
            session: (),
            body: (),
            group: (),
            common: (),
            words,
        };
        let mut links = [link_row(1), link_row(2)];
        let mut groups = [PeerRow::<Grouped> {
            locked: UnsafeCell::new(MaybeUninit::zeroed()),
            slot: ManuallyDrop::new(()),
            site: ManuallyDrop::new(()),
            session: (),
            body: (),
            group: 30,
            common: (),
            words: (),
        }];
        let link_places: [*const PeerLocked<Linked>; 2] = [
            // SAFETY: a field's place is named, not read.
            unsafe { PeerRow::locked_at(addr_of_mut!(links[0])) },
            // SAFETY: as above.
            unsafe { PeerRow::locked_at(addr_of_mut!(links[1])) },
        ];
        // SAFETY: as above.
        let group_place = unsafe { PeerRow::locked_at(addr_of_mut!(groups[0])) };
        let mut table = MaybeUninit::<Table>::uninit();
        // SAFETY: the rows are this test's, an array's each a row apart, and only the table
        // reaches their locked parts until it is dropped, before them.
        let mut table = unsafe {
            Table::write_ranged_in(
                NonNull::from(&mut table).cast(),
                PeerRow::locked_places(
                    NonNull::from(&mut links[0]),
                    core::mem::size_of::<PeerRow<Linked>>(),
                    2,
                ),
                PeerRow::locked_places(
                    NonNull::from(&mut groups[0]),
                    core::mem::size_of::<PeerRow<Grouped>>(),
                    1,
                ),
                (),
            );
            table.assume_init()
        };
        let face = |id| {
            move |place: &mut MaybeUninit<PeerLocked<Linked>>, _: &mut ()| {
                // SAFETY: the table hands out a place of a whole value to write.
                unsafe {
                    PeerLocked::write_face(place.as_mut_ptr(), id, TIMES, LinkRole::Taken, 0);
                    PeerLocked::write_parts(place.as_mut_ptr(), true);
                }
            }
        };
        // SAFETY: `face` writes the place whole.
        let taken = unsafe { table.take(1, FaceKind::Taken, face(11)) }.map(|p| &*p as *const _);
        assert_eq!(
            taken,
            Some(link_places[1]),
            "a link's place is its row's locked part"
        );
        assert_eq!(table.get(1).map(|p| p.id), Some(11));
        // SAFETY: as above.
        let refused = unsafe { table.take(2, FaceKind::Taken, face(12)) }.is_some();
        assert!(!refused, "no face is taken past the faces' rows");
        assert_eq!(
            table.group_store().made(0).map(NonNull::as_ptr),
            Some(group_place),
            "a group's place is its row's locked part, reached by the table's groups' store"
        );
        assert_eq!(
            table
                .held_places()
                .map(|(at, _)| at)
                .collect::<std::vec::Vec<_>>(),
            [1]
        );
        let (links_before, groups_before) = (
            LINK_TOLD_DROPS.load(core::sync::atomic::Ordering::SeqCst),
            GROUP_TOLD_DROPS.load(core::sync::atomic::Ordering::SeqCst),
        );
        drop(table);
        assert_eq!(
            LINK_TOLD_DROPS.load(core::sync::atomic::Ordering::SeqCst),
            links_before + 1,
            "the table's drop lets the link go"
        );
        assert_eq!(
            GROUP_TOLD_DROPS.load(core::sync::atomic::Ordering::SeqCst),
            groups_before,
            "the table drops nothing of a group's row"
        );
        assert_eq!(
            groups[0].group, 30,
            "the group's part is the row's, not the table's"
        );
    }

    /// The stage keeps what the row holds of a link only once it is placed. Turned red by a
    /// stage read as placed while idle, dialing or made.
    #[test]
    fn a_stage_is_read_placed_only_once_placed() {
        assert_eq!(LinkStage::<u8, u16>::Idle.placed(), None);
        assert_eq!(LinkStage::<u8, u16>::Dialing.placed(), None);
        assert_eq!(LinkStage::<u8, u16>::Made(3).placed(), None);
        assert_eq!(LinkStage::<u8, u16>::Placed(5).placed(), Some(&5));
    }
}
