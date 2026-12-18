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
//! lost once its lease, capped by the transport's own, has wholly passed since the millisecond it
//! was last heard in. A group judges each of its members so, at its own lapse
//! (`MulticastDispatcher::sweep_one`).

#[cfg(feature = "session-unicast")]
use core::cell::UnsafeCell;
#[cfg(feature = "session-unicast")]
use core::mem::MaybeUninit;
#[cfg(feature = "session-unicast")]
use core::ptr::{addr_of_mut, NonNull};
use core::sync::atomic::Ordering;

use wz_codecs::whatami::WhatAmI;

#[cfg(feature = "session-unicast")]
use crate::face_table::FaceUp;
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
pub struct PeerCommon<W: WordCell = core::cell::Cell<u64>> {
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

impl<W: WordCell> PeerCommon<W> {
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
    /// its lease capped at `cap_ms`; `None` for a row that holds no peer. A host holds it as the
    /// peer's lease due and reads it anew when that due comes: a receipt since only moves it later.
    pub fn lapse_due_ms(&self, cap_ms: u64) -> Option<u64> {
        self.zid?;
        let lease_ms = self.lease_ms.load(Ordering::Relaxed).min(cap_ms);
        Some(
            self.heard_ms
                .load(Ordering::Relaxed)
                .saturating_add(lease_ms)
                .saturating_add(1),
        )
    }

    /// Whether the peer's lease, capped at `cap_ms`, has wholly passed at `now_ms` since the
    /// millisecond it was last heard in: a reading names the millisecond that has begun, so the
    /// window runs from its end, and a peer is never lost before a whole lease has passed. A row
    /// that holds no peer has none to lose.
    pub fn lapsed(&self, now_ms: u64, cap_ms: u64) -> bool {
        if self.zid.is_none() {
            return false;
        }
        let lease_ms = self.lease_ms.load(Ordering::Relaxed).min(cap_ms);
        now_ms
            > self
                .heard_ms
                .load(Ordering::Relaxed)
                .saturating_add(lease_ms)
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
        assert!(!peer.lapsed(110, u64::MAX), "a whole lease has not passed");
        assert!(peer.lapsed(111, u64::MAX));
        peer.heard(50);
        assert!(!peer.lapsed(150, u64::MAX), "the receipt started it again");
        assert!(peer.lapsed(151, u64::MAX));
    }

    /// The lease due is the first millisecond the peer is judged lapsed, read as it was last heard:
    /// one before it the peer stands, at it the peer has lapsed, and a receipt moves it. A row that
    /// holds no peer has none. Turned red by a due one millisecond off `lapsed` either way.
    #[test]
    fn the_lease_due_is_the_first_millisecond_the_peer_has_lapsed() {
        let peer = admitted(100, 10);
        let due = peer.lapse_due_ms(u64::MAX).expect("a peer is held");
        assert!(
            !peer.lapsed(due - 1, u64::MAX),
            "CONTROL: the peer stands before it"
        );
        assert!(peer.lapsed(due, u64::MAX));
        assert_eq!(
            peer.lapse_due_ms(40),
            Some(10 + 40 + 1),
            "the cap is the shorter"
        );
        peer.heard(50);
        assert_eq!(
            peer.lapse_due_ms(u64::MAX),
            Some(151),
            "a receipt moves it later"
        );
        assert_eq!(row().lapse_due_ms(u64::MAX), None);
    }

    /// The lease a peer states is held to the transport's own when that is shorter, and a row that
    /// holds no peer, or no longer does, never lapses. Turned red by a judge that ignores the cap,
    /// or one that judges an empty row.
    #[test]
    fn a_lease_is_capped_by_the_transports_and_an_empty_row_never_lapses() {
        let mut peer = admitted(100, 10);
        assert!(peer.lapsed(51, 40), "the cap is the shorter");
        assert!(!peer.lapsed(50, 40));
        peer.hold_to(20);
        assert!(peer.lapsed(31, 40), "the adopted lease is the shorter now");
        peer.clear();
        assert!(!peer.lapsed(u64::MAX, 0));
        assert!(!row().lapsed(u64::MAX, 0));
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

    /// Let go of `made`, a link made for the face of `row` and never placed, as the face's link
    /// is put in its place or the face goes: where the link lies in the row, the row lets it go.
    /// Provided as the value's own drop, for a made link that owns itself.
    fn let_go_made(made: Self::Made, row: &PeerRow<Self>)
    where
        Self: Sized,
    {
        let _ = (made, row);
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
#[cfg(feature = "session-unicast")]
pub struct PeerRow<K: PeerParts> {
    /// The part the session's lock guards: reached only through the table of faces, whose hold
    /// is the proof that the lock is held, and so never read through a shared borrow of the row.
    locked: UnsafeCell<MaybeUninit<PeerLocked<K>>>,
    /// The row's read slot: what a read holds while it steps the link's receive. Dropped first,
    /// with what the engine lets go of before it ([`PeerParts::drop_row`]).
    pub slot: K::Slot,
    /// The place the send part of the row's link lies in.
    pub site: K::Site,
    /// Where the session of the link placed in the row lies.
    pub session: K::Session,
    /// Where the link placed in the row lies.
    pub body: K::Body,
    /// What the row holds of the group a group's row stands for: its members' rows.
    pub group: K::Group,
    /// What every transport keeps alike of the row's peer: its gates, read by the row's receive
    /// under no hold of the session and lent to each step of the link's session.
    pub common: K::Common,
    /// What the engine keeps beside the row's parts. Declared last, so the parts whose drop may
    /// reach the words (the read slot's, the send place's) go before them; what the words hold that
    /// must go before the send place, the engine lets go of first ([`PeerParts::drop_row`]).
    pub words: K::Words,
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
    /// A row whose every part is its default, its locked part not yet written: written by the
    /// first face that takes the row's place in the table of faces.
    pub fn bare() -> Self
    where
        K::Slot: Default,
        K::Site: Default,
        K::Session: Default,
        K::Body: Default,
        K::Group: Default,
        K::Common: Default,
        K::Words: Default,
    {
        Self {
            locked: UnsafeCell::new(MaybeUninit::uninit()),
            slot: Default::default(),
            site: Default::default(),
            session: Default::default(),
            body: Default::default(),
            group: Default::default(),
            common: Default::default(),
            words: Default::default(),
        }
    }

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

/// The places of a range of the table of faces in the rows of that range: each place is the locked
/// part of its row ([`PeerRow::locked_at`]), the rows `stride` bytes apart from the first, so the
/// table's hold of a place is a hold of its row's locked part and of nothing else of the row.
#[cfg(feature = "session-unicast")]
pub struct RowPlaces<K: PeerParts> {
    first: NonNull<PeerRow<K>>,
    stride: usize,
    rows: usize,
}

// SAFETY: the store holds no value, only where the rows lie; the table that holds the locked parts
// is sent and shared with it, under the session's lock.
#[cfg(feature = "session-unicast")]
unsafe impl<K: PeerParts> Send for RowPlaces<K> {}
// SAFETY: as `Send`; a shared store hands out the places' addresses alone.
#[cfg(feature = "session-unicast")]
unsafe impl<K: PeerParts> Sync for RowPlaces<K> {}

#[cfg(feature = "session-unicast")]
impl<K: PeerParts> RowPlaces<K> {
    /// The places of the `rows` rows that lie from `first`, `stride` bytes apart.
    ///
    /// # Safety
    /// `first` and each `stride` bytes after it, `rows` times, are places of rows aligned for a
    /// row, inside one allocation that stays where it is for as long as the store stands, `stride`
    /// is at least a row's size, and nothing but the store's table reaches a row's locked part.
    pub const unsafe fn over(first: NonNull<PeerRow<K>>, stride: usize, rows: usize) -> Self {
        Self {
            first,
            stride,
            rows,
        }
    }

    /// The row `at`, `None` past the rows; nothing is read.
    pub fn row(&self, at: usize) -> Option<NonNull<PeerRow<K>>> {
        if at >= self.rows {
            return None;
        }
        let offset = at.checked_mul(self.stride)?;
        // SAFETY: `at` is short of the rows, each `stride` bytes after the first inside the one
        // allocation the store was made over, which is not null.
        Some(unsafe { NonNull::new_unchecked(self.first.as_ptr().cast::<u8>().add(offset).cast()) })
    }
}

// SAFETY: each place is the locked part of its own row, the rows at least a row apart in memory the
// constructor's caller keeps in place for as long as the store stands, so no two places overlap.
#[cfg(feature = "session-unicast")]
unsafe impl<K: PeerParts> crate::face_table::PlaceStore<PeerLocked<K>> for RowPlaces<K> {
    fn places(&self) -> usize {
        self.rows
    }

    fn place(&mut self, at: usize) -> Option<NonNull<PeerLocked<K>>> {
        self.made(at)
    }

    fn made(&self, at: usize) -> Option<NonNull<PeerLocked<K>>> {
        let row = self.row(at)?;
        // SAFETY: the row lies in the store's allocation (`Self::row`), aligned for a row.
        Some(unsafe { NonNull::new_unchecked(PeerRow::locked_at(row.as_ptr())) })
    }

    unsafe fn drop_place(&self, at: usize, place: NonNull<PeerLocked<K>>) {
        match self.row(at) {
            // SAFETY: the caller's contract; `place` is that row's locked part (`Self::made`).
            Some(row) => unsafe { drop_locked(place, row) },
            // SAFETY: the caller's contract.
            None => unsafe { core::ptr::drop_in_place(place.as_ptr()) },
        }
    }
}

/// Drop the locked part at `place` of `row` where it lies, a made link it holds let go of
/// through the row first ([`PeerParts::let_go_made`]): what a store of rows' places drops a face's
/// value by ([`RowStore`]).
///
/// # Safety
/// `place` is `row`'s locked part ([`PeerRow::locked_at`]), whole, and nothing reaches it after.
#[cfg(feature = "session-unicast")]
pub unsafe fn drop_locked<K: PeerParts>(place: NonNull<PeerLocked<K>>, row: NonNull<PeerRow<K>>) {
    // SAFETY: the caller's contract: the locked part is whole and this call's alone, and lies in
    // the row's cell, which a shared borrow of the row does not read.
    let (locked, row) = unsafe { (&mut *place.as_ptr(), row.as_ref()) };
    if matches!(locked.link, LinkStage::Made(_)) {
        if let LinkStage::Made(made) = core::mem::replace(&mut locked.link, LinkStage::Idle) {
            K::let_go_made(made, row);
        }
    }
    // SAFETY: the caller's contract.
    unsafe { core::ptr::drop_in_place(place.as_ptr()) }
}

/// A store of places each of which is the locked part of a row ([`PeerRow::locked_at`]): what a
/// table of faces hands a face's row out of, beside its place, so no part of a row keeps a pointer
/// to the row it lies in.
///
/// # Safety
/// `row_of(at)` is `None` past the places and otherwise the row whose locked part
/// `made(at)` is, standing where it lies for as long as the store does.
#[cfg(feature = "session-unicast")]
pub unsafe trait RowStore<K: PeerParts>:
    crate::face_table::PlaceStore<PeerLocked<K>>
{
    /// The row of place `at`; nothing is read.
    fn row_of(&self, at: usize) -> Option<NonNull<PeerRow<K>>>;
}

// SAFETY: each place is made from its row (`Self::made`), which lies where the store's maker
// keeps it for as long as the store stands.
#[cfg(feature = "session-unicast")]
unsafe impl<K: PeerParts> RowStore<K> for RowPlaces<K> {
    fn row_of(&self, at: usize) -> Option<NonNull<PeerRow<K>>> {
        self.row(at)
    }
}

#[cfg(feature = "session-unicast")]
impl<K, S, const N: usize, M, GPl, G> crate::face_table::FaceTable<PeerLocked<K>, S, N, M, GPl, G>
where
    K: PeerParts,
    S: RowStore<K>,
    G: crate::face_table::PlaceStore<GPl>,
{
    /// The row of the face place `at` holds, its locked part reached through the table alone:
    /// `None` for a free place and past the places.
    pub fn row(&self, at: usize) -> Option<&PeerRow<K>> {
        self.kind(at)?;
        // SAFETY: a held place's row is made, where the store keeps it while the table stands
        // (`RowStore`); the borrow is shared as the table's is, and the locked part it holds lies
        // in a cell, reached through the table's places alone.
        self.store().row_of(at).map(|row| unsafe { &*row.as_ptr() })
    }

    /// The locked part of the face place `at` holds, to write, beside its row, read: `None` for a
    /// free place and past the places.
    pub fn get_with_row_mut(&mut self, at: usize) -> Option<(&mut PeerLocked<K>, &PeerRow<K>)> {
        let row = self.store().row_of(at)?;
        let place = self.get_mut(at)?;
        // SAFETY: as `Self::row`: the locked part written through `place` lies in the row's cell,
        // which a shared borrow of the row does not read.
        Some((place, unsafe { &*row.as_ptr() }))
    }
}

#[cfg(feature = "session-unicast")]
impl<K: PeerParts> Drop for PeerRow<K> {
    fn drop(&mut self) {
        K::drop_row(self);
    }
}

/// The part of one peer's row the session's lock guards ([`PeerRow::locked_at`]): held while a
/// face holds the row's place in the table of faces, written as it takes the place and dropped as
/// it lets go of it.
#[cfg(feature = "session-unicast")]
pub struct PeerLocked<K: PeerParts> {
    /// The face's number, for as long as the session holds the face.
    pub id: u64,
    /// Where the face's link stands: the one state of it the session keeps, moved with the
    /// census of the session's faces (`FaceLife::input`).
    pub life: FaceLife,
    /// The session's half of the face: what its peer wrote and is owed.
    pub row: K::Row,
    /// What the face's watchers are still to be told of it.
    pub told: K::Told,
    /// What the face's life left of its link, written by the look at the life.
    pub up: FaceUp,
    /// Whether the row holds a face: a place taken for a face still being made, one whose face
    /// was dropped while the session keeps its row, and a group's hold none.
    pub held: bool,
    /// The dial under way of the face, while it dials: let go of before the link it made.
    pub dial: Option<K::Dial>,
    /// The link the face holds.
    pub link: LinkStage<K::Placed, K::Made>,
    /// Where the telling of the session's declarations to the link's peer stands.
    pub replay: K::Replay,
    /// What the link said of its peer when it came up, while it is up.
    pub facts: K::Facts,
    /// The rate limits of the session's ingress rules as the face's link runs them.
    pub ingress: K::Ingress,
    /// What the face's links lost in the lives that ended.
    pub lost: K::Lost,
}

#[cfg(feature = "session-unicast")]
impl<K: PeerParts> PeerLocked<K> {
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
    ) {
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
    /// as it keeps it of none; held as a face by `held`.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and nothing else reaches the
    /// parts written; what they held is overwritten without being dropped.
    // Out of line: one body for every place a session makes, whichever role it is made for.
    #[inline(never)]
    pub unsafe fn write_parts(at: *mut Self, held: bool)
    where
        K::Told: Default,
        K::Replay: Default,
        K::Facts: Default,
        K::Ingress: Default,
        K::Lost: Default,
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
                dial: _,
                link: _,
                replay: _,
                facts: _,
                ingress: _,
                lost: _,
            } = row;
        };
        // SAFETY: the caller's contract; each part is written once through a pointer to it.
        unsafe {
            addr_of_mut!((*at).told).write(K::Told::default());
            addr_of_mut!((*at).up).write(FaceUp::default());
            addr_of_mut!((*at).held).write(held);
            addr_of_mut!((*at).dial).write(None);
            addr_of_mut!((*at).link).write(LinkStage::Idle);
            addr_of_mut!((*at).replay).write(K::Replay::default());
            addr_of_mut!((*at).facts).write(K::Facts::default());
            addr_of_mut!((*at).ingress).write(K::Ingress::default());
            addr_of_mut!((*at).lost).write(K::Lost::default());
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
    }

    /// The times a test's row counts its life in: none of them is reached, as nothing steps the
    /// life.
    const TIMES: LinkTimes = LinkTimes {
        open_timeout_ms: 1_000,
        redial_ms: None,
        dial_look_ms: 10,
        accept_timeout_ms: 1_000,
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
    /// link, no dial, and the engine's parts as they are of no link. Turned red by a
    /// `write_parts` that wrote `held` as anything but what it was handed, or left a link or a
    /// dial in the row.
    #[test]
    fn a_rows_parts_are_written_holding_no_link_and_no_dial() {
        for held in [false, true] {
            let mut row = MaybeUninit::<PeerLocked<Bare>>::uninit();
            let at = row.as_mut_ptr();
            // SAFETY: the row is this test's alone and aligned; only its parts are written and
            // read, each through a pointer to it, and nothing of the row is dropped.
            let (written, idle, dial) = unsafe {
                PeerLocked::write_parts(at, held);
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

    /// What a test's row drops, counted: its told part and its own drop.
    static TOLD_DROPS: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
    static ROW_DROPS: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

    /// A told part that counts its drops.
    #[derive(Default)]
    struct CountedTold;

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
            locked: UnsafeCell::new(MaybeUninit::uninit()),
            slot: (),
            words: 9,
            site: (),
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

    /// A row whose made link is a number its row keeps as it is let go of.
    struct Kept;

    impl PeerParts for Kept {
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
        type Body = core::cell::Cell<u16>;
        type Group = ();
        type Common = ();

        fn let_go_made(made: u16, row: &PeerRow<Self>) {
            row.body.set(made);
        }
    }

    /// A row's locked part dropped through its row lets the made link it holds go through the
    /// row, and a placed link by its own drop. Turned red by a `drop_locked` that drops a made
    /// link with the part, or hands the row a link that is not made.
    #[test]
    fn a_dropped_face_lets_its_made_link_go_through_its_row() {
        for (link, kept) in [(LinkStage::Made(5), 5), (LinkStage::Placed(3), 0)] {
            let mut row = PeerRow::<Kept> {
                locked: UnsafeCell::new(MaybeUninit::uninit()),
                slot: (),
                words: (),
                site: (),
                session: (),
                body: core::cell::Cell::new(0),
                group: (),
                common: (),
            };
            // SAFETY: the row is this test's alone; its locked part is written whole through the
            // place, given its link, and dropped once through its row.
            unsafe {
                let at = PeerRow::locked_at(core::ptr::addr_of_mut!(row));
                PeerLocked::write_face(at, 7, TIMES, LinkRole::Taken, 0);
                PeerLocked::write_parts(at, true);
                (*at).link = link;
                drop_locked(NonNull::new_unchecked(at), NonNull::from(&row));
            }
            assert_eq!(row.body.get(), kept);
        }
    }

    /// What the two ranges' told parts drop, counted apart from the test above's.
    static LINK_TOLD_DROPS: core::sync::atomic::AtomicUsize =
        core::sync::atomic::AtomicUsize::new(0);
    static GROUP_TOLD_DROPS: core::sync::atomic::AtomicUsize =
        core::sync::atomic::AtomicUsize::new(0);

    /// A link's told part that counts its drops.
    #[derive(Default)]
    struct LinkTold;

    impl Drop for LinkTold {
        fn drop(&mut self) {
            LINK_TOLD_DROPS.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
        }
    }

    /// A group's told part that counts its drops.
    #[derive(Default)]
    struct GroupTold;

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
    }

    /// A table of a links' range and a groups' range over rows of two kinds: each range's places
    /// are the locked parts of its own rows, a place's number picks its range, a link is never
    /// taken into a group's place nor a group past its range, and each range drops its own values,
    /// as a group goes and as the table does. Turned red by a range picked by any other rule, by a
    /// place that is not its row's locked part, or by a value dropped by the other range's kind.
    #[test]
    fn a_table_of_two_ranges_holds_each_kind_in_its_own_rows() {
        use crate::face_table::{FaceKind, FaceTable, PeerAt, PeerRanges};
        type Table = FaceTable<
            PeerLocked<Linked>,
            RowPlaces<Linked>,
            4,
            (),
            PeerLocked<Grouped>,
            RowPlaces<Grouped>,
        >;
        let link_row = |words| PeerRow::<Linked> {
            locked: UnsafeCell::new(MaybeUninit::uninit()),
            slot: (),
            site: (),
            session: (),
            body: (),
            group: (),
            common: (),
            words,
        };
        let mut links = [link_row(1), link_row(2)];
        let mut groups = [PeerRow::<Grouped> {
            locked: UnsafeCell::new(MaybeUninit::uninit()),
            slot: (),
            site: (),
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
        let group_place: *const PeerLocked<Grouped> =
            unsafe { PeerRow::locked_at(addr_of_mut!(groups[0])) };
        let mut table = MaybeUninit::<Table>::uninit();
        // SAFETY: the rows are this test's, an array's each a row apart, and only the table
        // reaches their locked parts until it is dropped, before them.
        let mut table = unsafe {
            Table::write_ranged_in(
                NonNull::from(&mut table).cast(),
                RowPlaces::over(
                    NonNull::from(&mut links[0]),
                    core::mem::size_of::<PeerRow<Linked>>(),
                    2,
                ),
                RowPlaces::over(
                    NonNull::from(&mut groups[0]),
                    core::mem::size_of::<PeerRow<Grouped>>(),
                    1,
                ),
                (),
            );
            table.assume_init()
        };
        let ranges = table.ranges();
        assert_eq!(ranges, PeerRanges::new(2, 1));
        assert_eq!(ranges.at(1), Some(PeerAt::Link(1)));
        assert_eq!(ranges.at(2), Some(PeerAt::Group(0)));
        assert_eq!(ranges.at(3), None);
        assert_eq!(ranges.group_place(0), Some(2));
        assert_eq!(ranges.group_place(1), None);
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
        assert!(!refused, "a link is not taken into a group's place");
        let group = |id| {
            move |place: &mut MaybeUninit<PeerLocked<Grouped>>| {
                // SAFETY: as a link's.
                unsafe {
                    PeerLocked::write_face(place.as_mut_ptr(), id, TIMES, LinkRole::Taken, 0);
                    PeerLocked::write_parts(place.as_mut_ptr(), false);
                }
            }
        };
        // SAFETY: `group` writes the place whole.
        let joined = unsafe { table.take_group(0, group(21)) }.map(|p| &*p as *const _);
        assert_eq!(
            joined,
            Some(group_place),
            "a group's place is its row's locked part"
        );
        // SAFETY: as above.
        assert!(
            unsafe { table.take_group(1, group(22)) }.is_none(),
            "past the range"
        );
        assert_eq!(table.kind(2), Some(FaceKind::Group));
        assert_eq!(table.group(0).map(|p| p.id), Some(21));
        let row = table.group_store().row(0);
        assert_eq!(
            row,
            Some(NonNull::from(&groups[0])),
            "a group's row is reached by its store"
        );
        assert_eq!(
            table
                .held_groups()
                .map(|(at, _)| at)
                .collect::<std::vec::Vec<_>>(),
            [0]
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
        assert!(table.let_go_group(0));
        assert!(table.group(0).is_none());
        assert_eq!(
            GROUP_TOLD_DROPS.load(core::sync::atomic::Ordering::SeqCst),
            groups_before + 1
        );
        drop(table);
        assert_eq!(
            LINK_TOLD_DROPS.load(core::sync::atomic::Ordering::SeqCst),
            links_before + 1,
            "the table's drop lets the link go"
        );
        assert_eq!(
            GROUP_TOLD_DROPS.load(core::sync::atomic::Ordering::SeqCst),
            groups_before + 1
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
