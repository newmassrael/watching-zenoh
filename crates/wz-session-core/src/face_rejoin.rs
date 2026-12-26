// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A face's fragmented messages rejoined in zenoh-pico's shape: one buffer for each reliability of
//! the face's peer, claimed from the session's chain buffers at a message's first fragment and
//! given back once the message is handed or dropped, as zenoh-pico keeps `_dbuf_reliable` and
//! `_dbuf_best_effort` for each peer (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
//! `static z_result_t _z_unicast_handle_fragment_inner(`). What an engine stages a link's
//! fragments in where it names no reassembly Router (`docs/design/face-fragment-rejoin.md`):
//! no slot machine, no quota of chains, no deadline. A partial message waits for its next
//! fragment, or for a fragment or a drop of its channel's gate that clears it. A group's members
//! hold two such buffers each, in the member's row of the group's table ([`MemberRow`]), as
//! zenoh-pico's member entries do.
//!
//! [`MemberRow`]: crate::member_row::MemberRow
//!
//! The checks are zenoh-pico's, in its order, on a fragment its channel's gate admitted: one that
//! does not follow the last `Frame` or `Fragment` that gate admitted clears a buffer holding
//! bytes, so a message cut short is ended by the next message's first fragment, whatever frames
//! came between the two (`_sn_rx_reliable`, which a `Frame` moves too); with the chain
//! markers negotiated, a start marker restarts the buffer, a fragment with none on an empty buffer
//! is dropped and a drop marker clears it; a first fragment claims the buffer, and one that finds
//! none free asks for the link to end, as zenoh-pico drops a peer whose buffer it cannot allocate;
//! a message past the bound is dropped at its last fragment, the link kept; the last fragment
//! hands the message where the buffer holds it.

use crate::chain_staging::ChainBytes;
use crate::chain_staging::ChainClaims;
use crate::chain_staging::ChainStaging;
use crate::chain_staging::ReclaimsChains;
use crate::driver_loop::ReassemblyDropReason;
use crate::extfragment::FragmentMarkers;
use crate::member_row::MemberColumn;
use crate::qos::Priority;
use crate::reassembly_dispatch::FirstAfterGap;

/// One fragment as its face's buffers read it, its head admitted by its channel's gates.
#[derive(Clone, Copy, Debug)]
pub struct FaceFragment<'a> {
    /// The fragment's channel: reliable or best-effort.
    pub reliable: bool,
    /// Whether its channel's gate found it the next on the channel: one past the last `Frame` or
    /// `Fragment` the gate admitted there, or the first the gate saw, as zenoh-pico judges a
    /// fragment against its channel's last sequence number
    /// (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
    /// `consecutive = _z_sn_consecutive(ztu->_common._sn_res, peer->_sn_rx_reliable, msg->_sn);`).
    pub follows: bool,
    /// Whether more fragments of its message follow (the `M` bit).
    pub more: bool,
    /// Its priority: a fragment of another priority than the message under way does not follow it.
    pub priority: Priority,
    /// Its chain markers where the handshake settled the peer marks its chains, `None` where it
    /// does not, so none is read.
    pub markers: Option<FragmentMarkers>,
    /// What a start marker on a fragment that does not follow does to the message under way: the
    /// session's `fragment-first-after-gap`.
    pub first_after_gap: FirstAfterGap,
    /// The bytes it carries of its message.
    pub payload: &'a [u8],
}

/// What a fragment did to its channel's buffer ([`FaceRejoin::fragment`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejoin {
    /// Read into the buffer: its message waits for its next fragment, or, past the bound, for its
    /// last to drop it.
    Staged,
    /// The last fragment of its message: the message was handed whole.
    Handed,
    /// Not read into the buffer.
    Dropped,
    /// A first fragment that found no buffer free: a face's link is to end, as zenoh-pico drops
    /// the peer whose buffer it cannot allocate (`vendor/zenoh-pico/src/transport/unicast/read.c` @
    /// `_Z_ERROR("Dropping peer due to processing error");`); a group member's fragment is dropped
    /// ([`MemberRejoin`]).
    NoBuffer,
}

/// The answer of [`FaceRejoin::fragment`]: what the fragment did, and the drop it is reported as,
/// of the fragment itself or of the partial message it cleared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rejoined {
    /// What the fragment did.
    pub rejoin: Rejoin,
    /// The drop to report, where one was made.
    pub dropped: Option<ReassemblyDropReason>,
}

impl Rejoined {
    const fn of(rejoin: Rejoin, dropped: Option<ReassemblyDropReason>) -> Self {
        Self { rejoin, dropped }
    }

    const fn dropped(why: ReassemblyDropReason) -> Self {
        Self::of(Rejoin::Dropped, Some(why))
    }
}

/// One channel's buffer: zenoh-pico's `_Z_DBUF_STATE_NULL` while it holds no chain, `INIT` while
/// it does, `OVERFLOW` once its message passed the bound.
struct RejoinBuf<C> {
    /// The chain buffer held while a message is rejoined.
    chain: Option<C>,
    /// The message passed the bound: its last fragment drops it.
    overflow: bool,
    /// The priority of the message under way.
    priority: Priority,
}

impl<C> RejoinBuf<C> {
    const fn empty() -> Self {
        Self {
            chain: None,
            overflow: false,
            priority: Priority::DEFAULT,
        }
    }

    /// Give the buffer back, with what it held.
    // Out of line: every way a fragment's chain ends gives its buffer back, and each inlined
    // carried the release of the chain of its own.
    #[inline(never)]
    fn clear<const SLOTS: usize, const CAP: usize, S>(&mut self, staging: &mut S)
    where
        S: ChainStaging<SLOTS, CAP, Chain = C>,
    {
        if let Some(chain) = self.chain.take() {
            staging.release(chain);
        }
        self.overflow = false;
    }
}

/// The two buffers of one peer, one for each reliability, as zenoh-pico's peer entry holds
/// `_dbuf_reliable` and `_dbuf_best_effort`: a face's ([`FaceRejoin`]) or a group member's, which
/// lie in its row of the member table ([`MemberRejoin`]). The chain buffers they hold are claimed of
/// a staging the holder keeps.
pub struct RejoinPair<C> {
    reliable: RejoinBuf<C>,
    best_effort: RejoinBuf<C>,
}

/// The buffers one peer's pair holds at once: one for each reliability.
const PAIR_CHAINS: usize = 2;

impl<C> RejoinPair<C> {
    const fn empty() -> Self {
        Self {
            reliable: RejoinBuf::empty(),
            best_effort: RejoinBuf::empty(),
        }
    }

    fn channel(&self, reliable: bool) -> &RejoinBuf<C> {
        if reliable {
            &self.reliable
        } else {
            &self.best_effort
        }
    }

    /// Whether the channel's buffer holds a chain buffer now: a message is under way on it.
    pub fn holds(&self, reliable: bool) -> bool {
        self.channel(reliable).chain.is_some()
    }

    fn channel_mut(&mut self, reliable: bool) -> &mut RejoinBuf<C> {
        if reliable {
            &mut self.reliable
        } else {
            &mut self.best_effort
        }
    }

    /// The partial message of the channel of `reliable`, where one of `priority` is under way,
    /// dropped and its buffer given back to `staging`.
    fn clear_channel<const SLOTS: usize, const CAP: usize, S>(
        &mut self,
        staging: &mut S,
        reliable: bool,
        priority: Priority,
    ) where
        S: ChainStaging<SLOTS, CAP, Chain = C>,
    {
        let buf = self.channel_mut(reliable);
        if buf.priority == priority {
            buf.clear(staging);
        }
    }

    /// Both buffers given back to `staging`, with what they held.
    fn clear<const SLOTS: usize, const CAP: usize, S>(&mut self, staging: &mut S)
    where
        S: ChainStaging<SLOTS, CAP, Chain = C>,
    {
        self.reliable.clear(staging);
        self.best_effort.clear(staging);
    }

    /// Read `frag` into its channel's buffer, its chain buffer claimed of `staging` at its
    /// message's first fragment ([`FaceRejoin::fragment`]): the answer, or the chain of the
    /// message it completed, which the caller hands on ([`hand_completed`]).
    // One body for a link's face and a group's member where a build has both: the delivery, the
    // one part that differs by caller, is the caller's.
    #[cfg_attr(feature = "session-multicast", inline(never))]
    fn fragment<const SLOTS: usize, const CAP: usize, S>(
        &mut self,
        staging: &mut S,
        frag: FaceFragment<'_>,
        max_bytes: usize,
    ) -> FragmentRead<C>
    where
        S: ChainStaging<SLOTS, CAP, Chain = C>,
    {
        let buf = self.channel_mut(frag.reliable);
        let holds = buf
            .chain
            .as_ref()
            .is_some_and(|chain| staging.staged_len(chain) > 0);
        let (first, dropped) = match frag.markers {
            Some(markers) => (markers.first, markers.dropped),
            None => (false, false),
        };
        if frag.markers.is_some() && !first && !holds {
            return FragmentRead::Answered(Rejoined::dropped(
                ReassemblyDropReason::MissingStartMarker,
            ));
        }
        // A start marker is read as the start it is, whatever the message under way, as zenoh reads
        // the markers first; under `drop` one past a gap goes with that message instead.
        let starts = first && (frag.first_after_gap.restarts() || frag.follows);
        let out_of_order = holds && !starts && (frag.priority != buf.priority || !frag.follows);
        if first || dropped || out_of_order {
            buf.clear(staging);
        }
        if out_of_order {
            return FragmentRead::Answered(Rejoined::dropped(ReassemblyDropReason::OutOfOrder));
        }
        if dropped {
            return FragmentRead::Answered(Rejoined::dropped(ReassemblyDropReason::SenderDropped));
        }
        let superseded = (first && holds).then_some(ReassemblyDropReason::Superseded);
        buf.priority = frag.priority;
        let chain = match &mut buf.chain {
            Some(chain) => chain,
            None => match staging.acquire() {
                Some(chain) => buf.chain.insert(chain),
                None => return FragmentRead::Answered(Rejoined::of(Rejoin::NoBuffer, superseded)),
            },
        };
        if !buf.overflow {
            let len = frag.payload.len();
            let within = staging.staged_len(chain).saturating_add(len) <= max_bytes
                && staging.fits(chain, len);
            buf.overflow = !within || staging.append_fitted(chain, frag.payload).is_err();
        }
        if frag.more {
            return FragmentRead::Answered(Rejoined::of(Rejoin::Staged, superseded));
        }
        let overflow = buf.overflow;
        buf.overflow = false;
        let Some(chain) = buf.chain.take() else {
            return FragmentRead::Answered(Rejoined::of(Rejoin::Dropped, superseded));
        };
        if overflow {
            staging.release(chain);
            return FragmentRead::Answered(Rejoined::dropped(
                ReassemblyDropReason::CapacityOverflow,
            ));
        }
        FragmentRead::Completed { chain, superseded }
    }
}

impl<C> MemberColumn for RejoinPair<C> {
    const EMPTY: Self = Self::empty();
    const CHAINS: usize = PAIR_CHAINS;
}

/// What [`RejoinPair::fragment`] read: its answer, or the chain of the message its fragment
/// completed, with the partial message it superseded on the way.
pub(crate) enum FragmentRead<C> {
    Answered(Rejoined),
    Completed {
        chain: C,
        superseded: Option<ReassemblyDropReason>,
    },
}

/// Hand the message `read` completed to `deliver`, or answer what `read` answered: lent where
/// the arena can move its buffer into shared storage, so a keeper of what the message carries takes
/// a range of it; kept where it can only hold its buffer out of its table for the call; borrowed
/// otherwise, and the buffer given back after.
fn hand_completed<const SLOTS: usize, const CAP: usize, S>(
    staging: &mut S,
    read: FragmentRead<S::Chain>,
    deliver: impl FnOnce(ChainBytes<'_, S::Flag>),
) -> Rejoined
where
    S: ChainStaging<SLOTS, CAP>,
{
    let (chain, superseded) = match read {
        FragmentRead::Answered(answer) => return answer,
        FragmentRead::Completed { chain, superseded } => (chain, superseded),
    };
    #[cfg(feature = "rx-shared-bytes")]
    let chain = match staging.lend(chain) {
        Ok(lent) => {
            deliver(ChainBytes::Lent(lent));
            return Rejoined::of(Rejoin::Handed, superseded);
        }
        Err(chain) => chain,
    };
    match staging.keep(chain) {
        Ok(kept) => deliver(ChainBytes::Kept(kept)),
        Err(chain) => {
            deliver(ChainBytes::Borrowed(staging.bytes(&chain)));
            staging.release(chain);
        }
    }
    Rejoined::of(Rejoin::Handed, superseded)
}

/// The two buffers of a face's peer, one for each reliability, and the session's chain buffers
/// they claim from (`S`, at most two chains open at once). The face's own: a column of the face's
/// receive, so nothing is lent to the receive and nothing asks whether it is.
pub struct FaceRejoin<const SLOTS: usize, const CAP: usize, S: ChainStaging<SLOTS, CAP>> {
    staging: S,
    peer: RejoinPair<S::Chain>,
}

// A face's peer holds a buffer for each reliability, and hands the message its last fragment
// completes in that same buffer.
impl<const SLOTS: usize, const CAP: usize, S: ChainStaging<SLOTS, CAP>> ChainClaims
    for FaceRejoin<SLOTS, CAP, S>
{
    const AT_ONCE: Option<usize> = Some(PAIR_CHAINS);
}

impl<const SLOTS: usize, const CAP: usize, S: ChainStaging<SLOTS, CAP>> FaceRejoin<SLOTS, CAP, S> {
    /// The buffers of a face whose chains claim their buffers of `staging`, none claimed yet.
    pub const fn new(staging: S) -> Self {
        Self {
            staging,
            peer: RejoinPair::empty(),
        }
    }

    /// The chain buffers the face claims from.
    pub fn staging(&self) -> &S {
        &self.staging
    }

    /// Whether the channel's buffer holds a chain buffer now: a message is under way on it.
    pub fn holds(&self, reliable: bool) -> bool {
        self.peer.holds(reliable)
    }

    /// The bytes of the message under way on the channel of `reliable`, none where none is. Gated as
    /// its reader, the unicast receive (`drive`), is.
    #[cfg(feature = "session-unicast")]
    pub(crate) fn staged(&self, reliable: bool) -> &[u8] {
        let chain = self.peer.channel(reliable).chain.as_ref();
        chain.map_or(&[], |chain| self.staging.bytes(chain))
    }

    /// The channel's gate dropped a `Frame` or a `Fragment` of `priority`: its partial message, where
    /// one of that priority is under way, is dropped and its buffer given back, as zenoh-pico
    /// clears its buffer on a message out of order.
    pub fn clear_channel(&mut self, reliable: bool, priority: Priority) {
        self.peer
            .clear_channel(&mut self.staging, reliable, priority);
    }

    /// Read `frag` into its channel's buffer, its message at most `max_bytes` long, and hand the
    /// message it completes to `deliver`: kept, where the staging can give its buffer away
    /// ([`ChainStaging::keep`]), so a delivery that reads its records after the call holds the
    /// buffer with them; else borrowed for the call, and the buffer given back after.
    pub fn fragment(
        &mut self,
        frag: FaceFragment<'_>,
        max_bytes: usize,
        deliver: impl FnOnce(ChainBytes<'_, S::Flag>),
    ) -> Rejoined {
        let read = self.peer.fragment(&mut self.staging, frag, max_bytes);
        hand_completed(&mut self.staging, read, deliver)
    }
}

/// What a group's members' buffers are claimed of: the session's chain buffers (`S`), each claimed
/// at its message's first fragment. The buffers themselves, two for each member
/// ([`RejoinPair`]), lie in the member's row of the group's member table
/// (`crate::member_row::RowWithChains`), as each of zenoh-pico's member entries holds its own
/// (`vendor/zenoh-pico/src/transport/multicast/rx.c` @
/// `static z_result_t _z_multicast_handle_fragment_inner(`), so each call is handed the row's. A
/// member's row is given again to the next member once the last one left, so its buffers are given
/// back first ([`Self::let_go`]). A first fragment that finds no buffer free is dropped, and the
/// member and the group stay, as zenoh-pico's read of a group drops the message it could not
/// process (`vendor/zenoh-pico/src/transport/multicast/read.c` @
/// `_Z_ERROR("Dropping message due to processing error: %d", ret);`).
pub struct MemberRejoin<const SLOTS: usize, const CAP: usize, S: ChainStaging<SLOTS, CAP>> {
    staging: S,
    /// The longest message a member's chain may rejoin: the group's `max_message_size`.
    max_bytes: usize,
}

impl<const SLOTS: usize, const CAP: usize, S: ChainStaging<SLOTS, CAP>>
    MemberRejoin<SLOTS, CAP, S>
{
    /// The members of a group claiming their chain buffers of `staging`, none claimed yet, a
    /// message bound at `CAP` until the group states its own.
    pub const fn new(staging: S) -> Self {
        Self {
            staging,
            max_bytes: CAP,
        }
    }

    /// The chain buffers the members claim from.
    pub fn staging(&self) -> &S {
        &self.staging
    }

    /// Bound each message a member's chain rejoins at `max_bytes`, the group's
    /// `transport/link/rx/max_message_size`.
    pub fn bound_messages(&mut self, max_bytes: usize) {
        self.max_bytes = max_bytes;
    }

    /// The gate of the member that holds `member` dropped a `Frame` or a `Fragment` of
    /// `priority` on the channel of `reliable`: its partial message there is dropped
    /// ([`FaceRejoin::clear_channel`]).
    pub fn clear_channel(
        &mut self,
        member: &mut RejoinPair<S::Chain>,
        reliable: bool,
        priority: Priority,
    ) {
        member.clear_channel(&mut self.staging, reliable, priority);
    }

    /// The member that holds `member` left: both its buffers given back, before its row is given
    /// again.
    pub fn let_go(&mut self, member: &mut RejoinPair<S::Chain>) {
        member.clear(&mut self.staging);
    }

    /// Read `frag`, sent by the member that holds `member`, into its buffer of its channel, as a
    /// face's fragment is read ([`FaceFragment`] through [`FaceRejoin::fragment`]), its message
    /// bounded by the group's bound.
    pub fn fragment(
        &mut self,
        member: &mut RejoinPair<S::Chain>,
        frag: FaceFragment<'_>,
        deliver: impl FnOnce(ChainBytes<'_, S::Flag>),
    ) -> Rejoined {
        let read = self.read(member, frag);
        self.hand(read, deliver)
    }

    /// [`Self::fragment`] up to what it hands: `frag` read into `member`, whose row is done with
    /// before the message it completed is handed ([`Self::hand`]).
    pub(crate) fn read(
        &mut self,
        member: &mut RejoinPair<S::Chain>,
        frag: FaceFragment<'_>,
    ) -> FragmentRead<S::Chain> {
        member.fragment(&mut self.staging, frag, self.max_bytes)
    }

    /// Hand the message `read` completed to `deliver`, or answer what its fragment did.
    pub(crate) fn hand(
        &mut self,
        read: FragmentRead<S::Chain>,
        deliver: impl FnOnce(ChainBytes<'_, S::Flag>),
    ) -> Rejoined {
        hand_completed(&mut self.staging, read, deliver)
    }
}

impl<const SLOTS: usize, const CAP: usize, S: ReclaimsChains<SLOTS, CAP>>
    MemberRejoin<SLOTS, CAP, S>
{
    /// Every member's buffers given back: a session of the group ended, or one begins over the
    /// rows a session before it left, whose release emptied each row with its member.
    pub fn let_go_every(&mut self) {
        self.staging.reclaim();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::byte_cells::LentByteCells;
    use crate::chain_staging::LentStaging;
    use core::ptr::NonNull;
    use std::vec::Vec;

    /// The longest message a test's buffers take.
    const CAP: usize = 16;

    /// A face's buffers, two chains open at most, each in a buffer of [`CAP`] bytes.
    type Face = FaceRejoin<2, CAP, LentStaging<2, CAP>>;

    /// A session's table of `N` chain buffers: its record, the links of at most a record's bytes
    /// of buffers and its bytes, in the test's frame, aligned as an arena's spans are.
    #[repr(C, align(16))]
    struct Table<const N: usize> {
        record: [u8; LentByteCells::RECORD_BYTES],
        flags: [u8; LentByteCells::RECORD_BYTES],
        bytes: [[u8; CAP]; N],
    }

    impl<const N: usize> Table<N> {
        fn new() -> Self {
            Self {
                record: [0; LentByteCells::RECORD_BYTES],
                flags: [0; LentByteCells::RECORD_BYTES],
                bytes: [[0; CAP]; N],
            }
        }

        /// The table laid over this memory, once: a second lay would free what the first lent.
        fn cells(&mut self) -> LentByteCells {
            const {
                assert!(
                    LentByteCells::head_bytes(N) <= 2 * LentByteCells::RECORD_BYTES,
                    "the flags fit their field"
                )
            };
            // SAFETY: a record, N zeroed links and N zeroed cells of CAP bytes after it, aligned to 16, all in
            // the test's frame, which outlives the table's handle and every buffer it lends.
            unsafe { LentByteCells::over(NonNull::from(&mut *self).cast::<u8>(), CAP, N) }
        }
    }

    /// A fragment its channel's gate found the next on the channel.
    fn frag(reliable: bool, more: bool, payload: &[u8]) -> FaceFragment<'_> {
        FaceFragment {
            reliable,
            follows: true,
            more,
            priority: Priority::DEFAULT,
            markers: None,
            first_after_gap: FirstAfterGap::Drop,
            payload,
        }
    }

    /// Read `f` into `face`: its answer and the message it handed, if any.
    fn read(face: &mut Face, f: FaceFragment<'_>) -> (Rejoined, Option<Vec<u8>>) {
        let mut handed = None;
        let rejoined = face.fragment(f, CAP, |bytes| {
            handed = Some(bytes.as_slice().to_vec());
        });
        (rejoined, handed)
    }

    const STAGED: Rejoined = Rejoined::of(Rejoin::Staged, None);
    const HANDED: Rejoined = Rejoined::of(Rejoin::Handed, None);

    /// A message in three fragments is handed once, whole, at its last, kept in the buffer it was
    /// read into until the delivery drops it, and the buffer goes back then. Turned red by a
    /// message handed before its last fragment or twice, or by a buffer the face keeps after it.
    #[test]
    fn a_message_in_fragments_is_rejoined_in_its_faces_buffer_and_walked_once() {
        let mut table = Table::<3>::new();
        let cells = table.cells();
        let mut face = Face::new(LentStaging::over(&cells, 2));
        assert_eq!(read(&mut face, frag(true, true, b"ab")), (STAGED, None));
        assert_eq!(cells.in_use(), 1, "the first fragment claims the buffer");
        assert_eq!(read(&mut face, frag(true, true, b"cd")), (STAGED, None));
        let mut kept = None;
        let mut handings = 0;
        let rejoined = face.fragment(frag(true, false, b"e"), CAP, |bytes| {
            handings += 1;
            if let ChainBytes::Kept(bytes) = bytes {
                kept = Some(bytes);
            }
        });
        assert_eq!((rejoined, handings), (HANDED, 1), "handed once");
        let kept = kept.expect("a lent table's buffer is kept by the delivery");
        assert_eq!(kept.as_slice(), b"abcde");
        assert!(
            !face.holds(true),
            "the face holds no buffer past its message"
        );
        assert_eq!(cells.in_use(), 1, "the delivery holds the buffer");
        drop(kept);
        assert_eq!(cells.in_use(), 0, "and gives it back when it drops it");
    }

    /// A face's peer holds at most the buffers its pair declares ([`ChainClaims::AT_ONCE`]), the
    /// message its last fragment completes handed in its own buffer: a table of that many takes
    /// the most a face claims (a chain open on each reliability, one completed and handed while the
    /// other is staged, then the next on the first), and a table one short refuses the second
    /// channel's first fragment. Turned red by a declared count under what a face claims, or by a
    /// handed message that holds its buffer past the delivery, so the next chain claims another.
    #[test]
    fn a_faces_chains_take_at_most_the_buffers_its_pair_declares() {
        const AT_ONCE: usize = match <Face as ChainClaims>::AT_ONCE {
            Some(at_once) => at_once,
            None => usize::MAX,
        };
        assert_eq!(AT_ONCE, 2, "one buffer for each reliability");
        let mut table = Table::<AT_ONCE>::new();
        let cells = table.cells();
        let mut face = Face::new(LentStaging::over(&cells, AT_ONCE));
        assert_eq!(read(&mut face, frag(true, true, b"ab")), (STAGED, None));
        assert_eq!(read(&mut face, frag(false, true, b"xy")), (STAGED, None));
        assert_eq!(
            read(&mut face, frag(true, false, b"c")),
            (HANDED, Some(b"abc".to_vec()))
        );
        assert_eq!(
            read(&mut face, frag(true, true, b"de")),
            (STAGED, None),
            "the next reliable chain claims the buffer its message gave back"
        );
        assert_eq!(cells.in_use(), AT_ONCE);
        let mut short = Table::<{ AT_ONCE - 1 }>::new();
        let short_cells = short.cells();
        let mut face = Face::new(LentStaging::over(&short_cells, AT_ONCE));
        assert_eq!(
            read(&mut face, frag(true, true, b"ab")),
            (STAGED, None),
            "CONTROL: the first channel finds its buffer"
        );
        assert_eq!(
            read(&mut face, frag(false, true, b"xy")).0.rejoin,
            Rejoin::NoBuffer
        );
    }

    /// A message rejoined in a buffer of the allocator's table is handed lent, as the very buffer
    /// its fragments were written into, and the table's count is free at once: the buffer is the
    /// delivery's and owes the table nothing. CONTROL: the same message rejoined in a buffer of a
    /// lent table, the form a build without an allocator stages in, is kept as it always was, its
    /// buffer out of the table until the delivery drops it. Turned red by a face that keeps where
    /// its arena lends (`staging.lend` not asked in `RejoinPair::fragment`), an own table that
    /// does not lend (`OwnStaging::lend`), or a lend that copies the bytes (`OwnBuf::into_vec`).
    #[cfg(feature = "rx-shared-bytes")]
    #[test]
    fn a_message_rejoined_in_an_own_buffer_is_lent_as_that_buffer() {
        use crate::byte_cells::HeapByteCells;
        use crate::chain_staging::OwnStaging;

        let cells = HeapByteCells::try_new(CAP, 2).expect("the table's count");
        let mut face = FaceRejoin::<2, CAP, OwnStaging<2, CAP>>::new(OwnStaging::over(&cells, 2));
        assert_eq!(face.fragment(frag(true, true, b"ab"), CAP, |_| {}), STAGED);
        assert_eq!(face.fragment(frag(true, true, b"cd"), CAP, |_| {}), STAGED);
        let staged = face
            .peer
            .reliable
            .chain
            .as_ref()
            .map(|chain| face.staging.bytes(chain).as_ptr())
            .expect("the message's buffer");
        let mut lent = None;
        let rejoined = face.fragment(frag(true, false, b"e"), CAP, |bytes| {
            if let ChainBytes::Lent(bytes) = bytes {
                lent = Some(bytes);
            }
        });
        assert_eq!(rejoined, HANDED);
        let lent = lent.expect("an own table's buffer is lent");
        assert_eq!(lent.as_slice(), b"abcde");
        assert_eq!(
            lent.as_slice().as_ptr(),
            staged,
            "the buffer the fragments were written into"
        );
        assert_eq!(cells.in_use(), 0, "the buffer owes the table nothing");

        let mut table = Table::<3>::new();
        let lent_cells = table.cells();
        let mut control = Face::new(LentStaging::over(&lent_cells, 2));
        assert_eq!(read(&mut control, frag(true, true, b"ab")), (STAGED, None));
        let mut kept = None;
        let rejoined = control.fragment(frag(true, false, b"cd"), CAP, |bytes| {
            if let ChainBytes::Kept(bytes) = bytes {
                kept = Some(bytes);
            }
        });
        assert_eq!(rejoined, HANDED);
        let kept = kept.expect("CONTROL: a lent table's buffer is kept, not lent");
        assert_eq!(
            lent_cells.in_use(),
            1,
            "CONTROL: the delivery holds the buffer"
        );
        drop(kept);
        assert_eq!(lent_cells.in_use(), 0);
    }

    /// A fragment its channel's gate did not find the next on the channel drops the partial
    /// message and gives the buffer back, as zenoh-pico's consecutive check does; on an empty
    /// buffer it is read as any other, and starts a message of its own. Turned red by the gate's
    /// verdict left unread.
    #[test]
    fn a_fragment_that_is_not_the_next_drops_the_partial_message() {
        let mut table = Table::<3>::new();
        let cells = table.cells();
        let mut face = Face::new(LentStaging::over(&cells, 2));
        let past_a_gap = |more: bool, payload: &'static [u8]| FaceFragment {
            follows: false,
            ..frag(true, more, payload)
        };
        assert_eq!(read(&mut face, frag(true, true, b"ab")), (STAGED, None));
        assert_eq!(
            read(&mut face, past_a_gap(true, b"cd")),
            (Rejoined::dropped(ReassemblyDropReason::OutOfOrder), None)
        );
        assert_eq!(
            cells.in_use(),
            0,
            "the dropped message's buffer is given back"
        );
        assert_eq!(
            read(&mut face, past_a_gap(true, b"x")),
            (STAGED, None),
            "an empty buffer reads a fragment past a gap as any other"
        );
        assert_eq!(
            read(&mut face, frag(true, false, b"y")),
            (HANDED, Some(b"xy".to_vec()))
        );
    }

    /// A fragment of another priority than the message under way does not follow it, though the
    /// gate of its own conduit found it the next there. Turned red by a priority left unread.
    #[test]
    fn a_fragment_of_another_priority_does_not_follow_the_message() {
        let mut table = Table::<3>::new();
        let cells = table.cells();
        let mut face = Face::new(LentStaging::over(&cells, 2));
        assert_eq!(read(&mut face, frag(false, true, b"a")), (STAGED, None));
        let other = FaceFragment {
            priority: Priority::DataHigh,
            ..frag(false, false, b"b")
        };
        assert_eq!(
            read(&mut face, other),
            (Rejoined::dropped(ReassemblyDropReason::OutOfOrder), None)
        );
        assert_eq!(
            cells.in_use(),
            0,
            "the dropped message's buffer is given back"
        );
    }

    /// A start marker starts its message whatever the priority of the message under way, which it
    /// supersedes: one that follows it under either `fragment-first-after-gap` value, one past a
    /// gap under `restart`. Turned red by a priority judged before the start marker.
    #[test]
    fn a_start_marker_of_another_priority_starts_its_message() {
        for (policy, follows) in [
            (FirstAfterGap::Drop, true),
            (FirstAfterGap::Restart, true),
            (FirstAfterGap::Restart, false),
        ] {
            let mut table = Table::<3>::new();
            let cells = table.cells();
            let mut face = Face::new(LentStaging::over(&cells, 2));
            let marked = |first: bool, priority: Priority, f: FaceFragment<'static>| FaceFragment {
                priority,
                markers: Some(FragmentMarkers {
                    first,
                    dropped: false,
                }),
                first_after_gap: policy,
                ..f
            };
            let open = marked(true, Priority::DEFAULT, frag(true, true, b"ab"));
            assert_eq!(
                read(&mut face, open),
                (STAGED, None),
                "{policy:?}, follows {follows}"
            );
            let next = FaceFragment {
                follows,
                ..marked(true, Priority::DataHigh, frag(true, true, b"cd"))
            };
            assert_eq!(
                read(&mut face, next),
                (
                    Rejoined::of(Rejoin::Staged, Some(ReassemblyDropReason::Superseded)),
                    None
                ),
                "{policy:?}, follows {follows}"
            );
            let last = marked(false, Priority::DataHigh, frag(true, false, b"ef"));
            assert_eq!(
                read(&mut face, last),
                (HANDED, Some(b"cdef".to_vec())),
                "{policy:?}, follows {follows}"
            );
        }
    }

    /// A message past the bound is read on to its last fragment and dropped there, its buffer
    /// given back and nothing handed; the face goes on. Turned red by a message handed past the
    /// bound, or by an overflow that drops the message before its last fragment.
    #[test]
    fn a_message_past_the_bound_is_dropped_at_its_last_fragment_and_the_link_stays() {
        let mut table = Table::<3>::new();
        let cells = table.cells();
        let mut face = Face::new(LentStaging::over(&cells, 2));
        let mut bounded = |f: FaceFragment<'_>| {
            let mut handed = false;
            let rejoined = face.fragment(f, 4, |_| handed = true);
            (rejoined, handed)
        };
        assert_eq!(bounded(frag(true, true, b"abc")), (STAGED, false));
        assert_eq!(bounded(frag(true, true, b"de")), (STAGED, false));
        assert_eq!(
            cells.in_use(),
            1,
            "the overflowed message holds its buffer to its end"
        );
        assert_eq!(
            bounded(frag(true, false, b"f")),
            (
                Rejoined::dropped(ReassemblyDropReason::CapacityOverflow),
                false
            )
        );
        assert_eq!(cells.in_use(), 0);
        assert_eq!(
            bounded(frag(true, false, b"ok")),
            (HANDED, true),
            "the next message is rejoined"
        );
    }

    /// A start marker on a fragment that does not follow the message under way, under each
    /// `fragment-first-after-gap` value: `drop` drops the message and the fragment, so the
    /// fragment after it finds no start and is dropped too; `restart` supersedes the message and
    /// starts one with the fragment, which the next completes. Turned red by a gap judged before
    /// the start marker under `restart`, or after it under `drop` (`FaceRejoin::fragment`).
    #[test]
    fn a_start_marker_past_a_gap_drops_or_restarts_as_the_policy_says() {
        for policy in [FirstAfterGap::Drop, FirstAfterGap::Restart] {
            // A build whose policy admits no `drop` has none of its code.
            if policy == FirstAfterGap::Drop && policy.restarts() {
                continue;
            }
            let mut table = Table::<3>::new();
            let cells = table.cells();
            let mut face = Face::new(LentStaging::over(&cells, 2));
            let marked =
                |follows: bool, more: bool, first: bool, payload: &'static [u8]| FaceFragment {
                    follows,
                    markers: Some(FragmentMarkers {
                        first,
                        dropped: false,
                    }),
                    first_after_gap: policy,
                    ..frag(true, more, payload)
                };
            assert_eq!(
                read(&mut face, marked(true, true, true, b"ab")),
                (STAGED, None),
                "{policy:?}"
            );
            let past_a_gap = read(&mut face, marked(false, true, true, b"cd"));
            let last = read(&mut face, marked(true, false, false, b"ef"));
            match policy {
                FirstAfterGap::Drop => {
                    assert_eq!(
                        past_a_gap,
                        (Rejoined::dropped(ReassemblyDropReason::OutOfOrder), None)
                    );
                    assert_eq!(
                        last,
                        (
                            Rejoined::dropped(ReassemblyDropReason::MissingStartMarker),
                            None
                        )
                    );
                }
                FirstAfterGap::Restart => {
                    assert_eq!(
                        past_a_gap,
                        (
                            Rejoined::of(Rejoin::Staged, Some(ReassemblyDropReason::Superseded)),
                            None
                        )
                    );
                    assert_eq!(last, (HANDED, Some(b"cdef".to_vec())));
                }
            }
            assert_eq!(cells.in_use(), 0, "{policy:?}: no buffer is kept");
        }
    }

    /// With the markers negotiated, a fragment with no start marker on an empty buffer is dropped
    /// and claims nothing, a start marker restarts a buffer that holds bytes, and a drop marker
    /// gives the buffer back; with none negotiated a fragment's markers are not read. Turned red
    /// by markers read where none were negotiated, or left unread where they were.
    #[test]
    fn the_start_marker_resets_the_buffer_and_the_drop_marker_drops_it() {
        let mut table = Table::<3>::new();
        let cells = table.cells();
        let mut face = Face::new(LentStaging::over(&cells, 2));
        let marked =
            |more: bool, first: bool, dropped: bool, payload: &'static [u8]| FaceFragment {
                markers: Some(FragmentMarkers { first, dropped }),
                ..frag(true, more, payload)
            };
        assert_eq!(
            read(&mut face, marked(true, false, false, b"a")),
            (
                Rejoined::dropped(ReassemblyDropReason::MissingStartMarker),
                None
            )
        );
        assert_eq!(
            cells.in_use(),
            0,
            "a fragment with no start claims no buffer"
        );
        assert_eq!(
            read(&mut face, marked(true, true, false, b"old")),
            (STAGED, None)
        );
        assert_eq!(
            read(&mut face, marked(true, true, false, b"new")),
            (
                Rejoined::of(Rejoin::Staged, Some(ReassemblyDropReason::Superseded)),
                None
            )
        );
        assert_eq!(
            read(&mut face, marked(false, false, false, b"!")),
            (HANDED, Some(b"new!".to_vec()))
        );
        assert_eq!(
            read(&mut face, marked(true, true, false, b"x")),
            (STAGED, None)
        );
        assert_eq!(
            read(&mut face, marked(true, false, true, b"")),
            (Rejoined::dropped(ReassemblyDropReason::SenderDropped), None)
        );
        assert_eq!(cells.in_use(), 0, "the drop marker gives the buffer back");
        // CONTROL: a start marker on a face whose peer marks nothing is not read, so a fragment
        // with none on an empty buffer starts its message.
        let unread = FaceFragment {
            markers: None,
            ..marked(false, false, false, b"plain")
        };
        assert_eq!(read(&mut face, unread), (HANDED, Some(b"plain".to_vec())));
    }

    /// A drop of the channel's gate gives back the buffer of a message of its priority under way,
    /// and leaves the other channel's and another priority's. Turned red by a gate's drop that
    /// leaves the partial message, or clears a channel it did not name.
    #[test]
    fn a_frame_the_gate_drops_clears_its_channels_buffer() {
        let mut table = Table::<3>::new();
        let cells = table.cells();
        let mut face = Face::new(LentStaging::over(&cells, 2));
        assert_eq!(read(&mut face, frag(true, true, b"r")), (STAGED, None));
        assert_eq!(read(&mut face, frag(false, true, b"b")), (STAGED, None));
        assert_eq!(cells.in_use(), 2, "CONTROL: one buffer for each channel");
        face.clear_channel(true, Priority::DataHigh);
        assert!(
            face.holds(true),
            "another priority's drop leaves the message"
        );
        face.clear_channel(true, Priority::DEFAULT);
        assert!(!face.holds(true));
        assert!(face.holds(false), "the best-effort message stands");
        assert_eq!(cells.in_use(), 1);
    }

    /// A first fragment that finds no buffer free asks for the link to end, on either channel,
    /// and holds nothing. Turned red by such a fragment dropped as if the link could go on.
    #[test]
    fn a_first_fragment_that_finds_no_buffer_ends_the_link() {
        let mut table = Table::<1>::new();
        let cells = table.cells();
        let held = cells.claim().expect("the table's one buffer");
        let mut face = Face::new(LentStaging::over(&cells, 2));
        for reliable in [true, false] {
            assert_eq!(
                read(&mut face, frag(reliable, true, b"a")),
                (Rejoined::of(Rejoin::NoBuffer, None), None)
            );
            assert!(!face.holds(reliable));
        }
        drop(held);
        assert_eq!(
            read(&mut face, frag(true, false, b"a")),
            (HANDED, Some(b"a".to_vec())),
            "CONTROL: a free buffer is claimed"
        );
    }

    /// The two channels rejoin apart, interleaved, each in its own buffer. Turned red by one
    /// buffer for both.
    #[test]
    fn each_channel_rejoins_its_messages_in_its_own_buffer() {
        let mut table = Table::<3>::new();
        let cells = table.cells();
        let mut face = Face::new(LentStaging::over(&cells, 2));
        assert_eq!(read(&mut face, frag(true, true, b"re")), (STAGED, None));
        assert_eq!(read(&mut face, frag(false, true, b"be")), (STAGED, None));
        assert_eq!(
            read(&mut face, frag(true, false, b"l")),
            (HANDED, Some(b"rel".to_vec()))
        );
        assert_eq!(
            read(&mut face, frag(false, false, b"st")),
            (HANDED, Some(b"best".to_vec()))
        );
    }

    /// A face whose link is lost goes with its pump, its buffers with it: the buffer a partial
    /// message holds goes back to the session's chain buffers as the face's buffers drop, so the
    /// link dialled again finds every buffer free. Turned red by a staging that holds its claims by
    /// index alone and leaves their cells taken when it drops.
    #[test]
    fn a_lost_link_gives_its_buffers_back() {
        let mut table = Table::<2>::new();
        let cells = table.cells();
        let mut face = Face::new(LentStaging::over(&cells, 2));
        assert_eq!(read(&mut face, frag(true, true, b"ab")), (STAGED, None));
        assert_eq!(read(&mut face, frag(false, true, b"cd")), (STAGED, None));
        assert_eq!(
            cells.in_use(),
            2,
            "CONTROL: each partial message holds a buffer"
        );
        drop(face);
        assert_eq!(cells.in_use(), 0, "the lost link's buffers went back");
        let mut again = Face::new(LentStaging::over(&cells, 2));
        assert_eq!(read(&mut again, frag(true, true, b"ef")), (STAGED, None));
        assert_eq!(read(&mut again, frag(false, true, b"gh")), (STAGED, None));
    }

    /// A group's members' buffers as the rows of its table hold them: three rows, four chains open
    /// at most, each in a buffer of [`CAP`] bytes.
    struct Members {
        rejoin: MemberRejoin<4, CAP, LentStaging<4, CAP>>,
        rows: [RejoinPair<crate::chain_staging::LentChain>; 3],
    }

    impl Members {
        fn new(staging: LentStaging<4, CAP>) -> Self {
            Self {
                rejoin: MemberRejoin::new(staging),
                rows: [MemberColumn::EMPTY; 3],
            }
        }

        fn holds(&self, member: usize, reliable: bool) -> bool {
            self.rows[member].holds(reliable)
        }

        fn let_go(&mut self, member: usize) {
            self.rejoin.let_go(&mut self.rows[member]);
        }
    }

    /// Read `f`, sent by the member at `member`, into `members`: its answer and the message it
    /// handed, if any.
    fn read_member(
        members: &mut Members,
        member: usize,
        f: FaceFragment<'_>,
    ) -> (Rejoined, Option<Vec<u8>>) {
        let mut handed = None;
        let rejoined = members
            .rejoin
            .fragment(&mut members.rows[member], f, |bytes| {
                handed = Some(bytes.as_slice().to_vec());
            });
        (rejoined, handed)
    }

    /// Two members' messages whose fragments interleave, on the same sequence numbers, each
    /// rejoin in the member's own buffer and are handed whole. Turned red by a member's fragment
    /// read into a buffer another member's row holds (`LentStaging`'s claim of one for both).
    #[test]
    fn a_group_members_fragments_rejoin_in_the_members_own_buffers() {
        let mut table = Table::<4>::new();
        let cells = table.cells();
        let mut members = Members::new(LentStaging::over(&cells, 4));
        assert_eq!(
            read_member(&mut members, 0, frag(true, true, b"ab")),
            (STAGED, None)
        );
        assert_eq!(
            read_member(&mut members, 1, frag(true, true, b"xy")),
            (STAGED, None)
        );
        assert_eq!(cells.in_use(), 2, "a buffer for each member");
        assert_eq!(
            read_member(&mut members, 0, frag(true, false, b"c")),
            (HANDED, Some(b"abc".to_vec()))
        );
        assert_eq!(
            read_member(&mut members, 1, frag(true, false, b"z")),
            (HANDED, Some(b"xyz".to_vec()))
        );
        assert_eq!(cells.in_use(), 0);
    }

    /// A member that leaves gives both its buffers back, and the next member its row is given to
    /// starts with none: its fragment is no continuation of the last member's message. The other
    /// rows keep theirs. Turned red by a `let_go` that leaves a channel's buffer.
    #[test]
    fn a_member_that_leaves_gives_its_buffers_back() {
        let mut table = Table::<4>::new();
        let cells = table.cells();
        let mut members = Members::new(LentStaging::over(&cells, 4));
        let _ = read_member(&mut members, 0, frag(true, true, b"ab"));
        let _ = read_member(&mut members, 0, frag(false, true, b"cd"));
        let _ = read_member(&mut members, 1, frag(true, true, b"xy"));
        assert_eq!(cells.in_use(), 3, "CONTROL: three buffers held");
        members.let_go(0);
        assert_eq!(cells.in_use(), 1, "the member's two given back");
        assert!(!members.holds(0, true) && !members.holds(0, false));
        assert!(members.holds(1, true), "the other member keeps its own");
        assert_eq!(
            read_member(&mut members, 0, frag(true, false, b"e")),
            (HANDED, Some(b"e".to_vec())),
            "the row's next message is its own"
        );
    }

    /// Every buffer goes back with the rows that held them where those are emptied without the
    /// staging, as a table's are when its session ends, and each may be claimed again once the
    /// staging's count goes back with `let_go_every`. Turned red by a chain that leaves its buffer
    /// with the staging, or a `reclaim` that leaves the count.
    #[test]
    fn every_buffer_goes_back_once_the_rows_are_emptied() {
        let mut table = Table::<4>::new();
        let cells = table.cells();
        let mut members = Members::new(LentStaging::over(&cells, 4));
        let _ = read_member(&mut members, 0, frag(true, true, b"ab"));
        let _ = read_member(&mut members, 1, frag(false, true, b"cd"));
        let _ = read_member(&mut members, 2, frag(true, true, b"ef"));
        let _ = read_member(&mut members, 2, frag(false, true, b"gh"));
        members.rows = [MemberColumn::EMPTY; 3];
        assert_eq!(cells.in_use(), 0, "every row's buffers went back");
        assert_eq!(
            read_member(&mut members, 2, frag(true, false, b"i")).0,
            Rejoined::of(Rejoin::NoBuffer, None),
            "CONTROL: the staging counts each chain yet"
        );
        members.rejoin.let_go_every();
        assert_eq!(
            read_member(&mut members, 2, frag(true, false, b"i")),
            (HANDED, Some(b"i".to_vec())),
            "the last row's next message is its own"
        );
    }

    /// Where a chain's buffer is its own, the buffer goes back with the emptied row, and the count
    /// of the chains the staging holds open goes back with `let_go_every`. Turned red by a
    /// `reclaim` that leaves the count, which refuses the next session's first message.
    #[cfg(feature = "alloc")]
    #[test]
    fn an_own_buffer_goes_with_its_row_and_its_count_with_let_go_every() {
        use crate::byte_cells::HeapByteCells;
        use crate::chain_staging::OwnStaging;

        let cells = HeapByteCells::try_new(CAP, 2).expect("a table's count");
        let mut rejoin =
            MemberRejoin::<2, CAP, OwnStaging<2, CAP>>::new(OwnStaging::over(&cells, 1));
        let mut row = RejoinPair::EMPTY;
        assert_eq!(
            rejoin.fragment(&mut row, frag(true, true, b"ab"), |_| {}),
            STAGED
        );
        assert_eq!(cells.in_use(), 1, "CONTROL: the message holds a buffer");
        row = RejoinPair::EMPTY;
        assert_eq!(cells.in_use(), 0, "the buffer went with the row");
        assert_eq!(
            rejoin.fragment(&mut row, frag(true, true, b"ab"), |_| {}),
            Rejoined::of(Rejoin::NoBuffer, None),
            "CONTROL: the staging counts the chain yet"
        );
        rejoin.let_go_every();
        assert_eq!(
            rejoin.fragment(&mut row, frag(true, true, b"ab"), |_| {}),
            STAGED
        );
    }

    /// A member's first fragment that finds none of the session's chain buffers free is dropped
    /// and the other member's message goes on: the answer is `NoBuffer`, which the group's read
    /// reports as a drop and does not end the group on. Turned red by a member's chain that takes
    /// a buffer another member holds.
    #[test]
    fn a_members_first_fragment_that_finds_no_buffer_is_dropped() {
        let mut table = Table::<1>::new();
        let cells = table.cells();
        let mut members = Members::new(LentStaging::over(&cells, 1));
        let _ = read_member(&mut members, 0, frag(true, true, b"ab"));
        assert_eq!(
            read_member(&mut members, 1, frag(true, true, b"xy")),
            (Rejoined::of(Rejoin::NoBuffer, None), None)
        );
        assert!(!members.holds(1, true));
        assert_eq!(
            read_member(&mut members, 0, frag(true, false, b"c")),
            (HANDED, Some(b"abc".to_vec())),
            "the member that holds the buffer completes its message"
        );
    }

    /// A member's message is bounded by the group's bound once stated, not the buffer's length:
    /// past it the message is dropped at its last fragment. Turned red by a bound the members'
    /// fragments do not read (`MemberRejoin::bound_messages`).
    #[test]
    fn a_members_message_is_bounded_by_the_groups_bound() {
        let mut table = Table::<4>::new();
        let cells = table.cells();
        let mut members = Members::new(LentStaging::over(&cells, 4));
        members.rejoin.bound_messages(3);
        let _ = read_member(&mut members, 2, frag(true, true, b"ab"));
        assert_eq!(
            read_member(&mut members, 2, frag(true, false, b"cd")),
            (
                Rejoined::dropped(ReassemblyDropReason::CapacityOverflow),
                None
            )
        );
        assert_eq!(cells.in_use(), 0);
    }

    /// What a group's members claim their buffers of is as large whatever the table's rows are: the
    /// buffers lie in the rows, so no second table of them follows the member table. Turned red by
    /// a `MemberRejoin` that holds a row for each member again.
    #[test]
    fn what_the_members_claim_of_holds_no_row_of_them() {
        assert!(
            core::mem::size_of::<MemberRejoin<4, CAP, LentStaging<4, CAP>>>()
                <= core::mem::size_of::<LentStaging<4, CAP>>() + core::mem::size_of::<usize>()
        );
    }
}
