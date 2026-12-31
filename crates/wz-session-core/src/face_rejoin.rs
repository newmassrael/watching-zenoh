// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A face's fragmented messages rejoined in zenoh-pico's shape: one buffer for each reliability of
//! the face's peer, claimed from the session's chain buffers at a message's first fragment and
//! given back once the message is handed or dropped, as zenoh-pico keeps `_dbuf_reliable` and
//! `_dbuf_best_effort` for each peer (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
//! `static z_result_t _z_unicast_handle_fragment_inner(`). A build whose links carry a conduit for
//! each priority (`transport-qos`) keeps such a pair for each of them, as zenoh does
//! (`io/zenoh-transport/src/common/priority.rs` @ `pub(crate) defrag: DefragBuffer,`), so messages
//! of several priorities whose fragments interleave are each rejoined. What an engine stages a link's
//! fragments in where it names no reassembly Router (`docs/design/face-fragment-rejoin.md`):
//! no slot machine, no quota of chains, no deadline. A partial message waits for its next
//! fragment, or for a fragment or a drop of its channel's gate that clears it. A group's members
//! hold such buffers each, in the member's row of the group's table ([`MemberRow`]), as
//! zenoh-pico's member entries do.
//!
//! [`MemberRow`]: crate::member_row::MemberRow
//!
//! The checks are zenoh-pico's, in its order, on a fragment its channel's gate admitted, but one.
//! A message is the bytes of consecutive fragments, so a `Frame` the gate admits on a channel ends
//! the message under way there, and the fragment after it is read into an empty buffer. zenoh-pico
//! judges a fragment against the last number of its channel (`_sn_rx_reliable`), which that
//! `Frame` moved too, and joins the two parts; zenoh judges it against the last fragment
//! (`io/zenoh-transport/src/common/defragmentation.rs` @ `if sn != self.sn.get() {`), as this does.
//! The end is read at that next fragment, off the number each buffer keeps of its last one, so a
//! `Frame` does nothing for it. Then: a fragment past a gap clears a buffer holding bytes; with the
//! chain markers negotiated, a start marker restarts the buffer, a fragment with none on an empty buffer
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
use crate::network_message::{answers_in_parts, Answered};
use crate::qos::Priority;
use crate::reassembly_dispatch::FirstAfterGap;
use crate::sn::{Sn, PEER_CHANNELS};
#[cfg(wz_keeps_unmet)]
use crate::unmet::{Unmet, ROOM};
use core::borrow::BorrowMut;
#[cfg(feature = "transport-qos")]
use core::{borrow::Borrow, marker::PhantomData, mem::MaybeUninit, ptr::NonNull};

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
    /// Its number on its channel's ring.
    pub sn: Sn,
    /// The number the gate admitted last on the channel before it, of a `Frame` or a `Fragment`,
    /// on the same ring.
    pub after: Sn,
    /// Whether more fragments of its message follow (the `M` bit).
    pub more: bool,
    /// Its priority, whose conduit's buffer it is read into where the build carries a conduit for
    /// each; where it carries one, a fragment of another priority than the message under way does
    /// not follow it.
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
    /// What the message answers, where its first bytes say so, of one that waits for its next fragment
    /// or was dropped past the bound: told whoever asked (`Self::told`).
    pub answers: Option<Answered>,
}

impl Rejoined {
    const fn of(rejoin: Rejoin, dropped: Option<ReassemblyDropReason>) -> Self {
        Self {
            rejoin,
            dropped,
            answers: None,
        }
    }

    /// What whoever asked is told of the message, before its drop: that a part of the answer came, or
    /// that it was lost past the bound. Asked by the read of a link (`crate::drive`) and by a group's
    /// of its members' chains (`crate::multicast_dispatch`).
    #[cfg(any(
        feature = "session-unicast",
        all(
            feature = "session-multicast",
            feature = "codec-frame",
            feature = "codec-join",
            feature = "codec-close"
        ),
        all(test, feature = "codec-response", feature = "codec-push")
    ))]
    pub(crate) fn told(&self) -> Option<crate::driver_loop::IterationEvent<'static, 'static>> {
        use crate::driver_loop::IterationEvent;
        self.answers.map(|answered| match self.rejoin {
            Rejoin::Staged => IterationEvent::AnswerComes(answered),
            _ => IterationEvent::AnswerOverlong(answered),
        })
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
    /// The number of the last fragment of the message under way.
    last: Sn,
    /// The message passed the bound: its last fragment drops it.
    overflow: bool,
    /// The priority of the message under way, where one conduit carries every priority's.
    #[cfg(not(feature = "transport-qos"))]
    priority: Priority,
}

impl<C> RejoinBuf<C> {
    const fn empty() -> Self {
        Self {
            chain: None,
            last: 0,
            overflow: false,
            #[cfg(not(feature = "transport-qos"))]
            priority: Priority::DEFAULT,
        }
    }

    /// Whether the message under way is of `priority`: always, in a buffer of that priority's own
    /// conduit.
    fn carries(&self, _priority: Priority) -> bool {
        #[cfg(feature = "transport-qos")]
        {
            true
        }
        #[cfg(not(feature = "transport-qos"))]
        {
            self.priority == _priority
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

/// The two buffers of one conduit, one for each reliability, as zenoh-pico's peer entry holds
/// `_dbuf_reliable` and `_dbuf_best_effort`.
struct RejoinPair<C> {
    reliable: RejoinBuf<C>,
    best_effort: RejoinBuf<C>,
}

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

    fn channel_mut(&mut self, reliable: bool) -> &mut RejoinBuf<C> {
        if reliable {
            &mut self.reliable
        } else {
            &mut self.best_effort
        }
    }
}

/// The buffers of one peer, a pair for each conduit its sequence numbers are kept on
/// (`crate::sn::RxConduits`): a face's ([`FaceRejoin`]) or a group member's, which lie in its row of
/// the member table ([`MemberRejoin`]). The chain buffers they hold are claimed of a staging the
/// holder keeps.
pub struct PeerRejoin<C> {
    #[cfg(feature = "transport-qos")]
    conduits: [RejoinPair<C>; Priority::NUM],
    #[cfg(not(feature = "transport-qos"))]
    conduit: RejoinPair<C>,
}

impl<C> PeerRejoin<C> {
    const fn empty() -> Self {
        #[cfg(feature = "transport-qos")]
        {
            Self {
                conduits: [const { RejoinPair::empty() }; Priority::NUM],
            }
        }
        #[cfg(not(feature = "transport-qos"))]
        {
            Self {
                conduit: RejoinPair::empty(),
            }
        }
    }

    fn channel(&self, reliable: bool, _priority: Priority) -> &RejoinBuf<C> {
        #[cfg(feature = "transport-qos")]
        {
            _priority.of(&self.conduits).channel(reliable)
        }
        #[cfg(not(feature = "transport-qos"))]
        {
            self.conduit.channel(reliable)
        }
    }

    /// Whether the buffer `priority`'s fragments of the channel are read into holds a chain buffer
    /// now: a message is under way there.
    pub fn holds(&self, reliable: bool, priority: Priority) -> bool {
        self.channel(reliable, priority).chain.is_some()
    }

    fn channel_mut(&mut self, reliable: bool, _priority: Priority) -> &mut RejoinBuf<C> {
        #[cfg(feature = "transport-qos")]
        {
            _priority.of_mut(&mut self.conduits).channel_mut(reliable)
        }
        #[cfg(not(feature = "transport-qos"))]
        {
            self.conduit.channel_mut(reliable)
        }
    }

    /// Every buffer given back to `staging`, with what it held.
    fn clear<const SLOTS: usize, const CAP: usize, S>(&mut self, staging: &mut S)
    where
        S: ChainStaging<SLOTS, CAP, Chain = C>,
    {
        #[cfg(feature = "transport-qos")]
        let conduits = &mut self.conduits;
        #[cfg(not(feature = "transport-qos"))]
        let conduits = core::slice::from_mut(&mut self.conduit);
        for pair in conduits {
            pair.reliable.clear(staging);
            pair.best_effort.clear(staging);
        }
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
        let buf = self.channel_mut(frag.reliable, frag.priority);
        // One past the bound may have staged nothing.
        let mut holds = buf.overflow
            || buf
                .chain
                .as_ref()
                .is_some_and(|chain| staging.staged_len(chain) > 0);
        // A `Frame` came between: the message under way ended at it.
        let cut = (holds && buf.last != frag.after).then_some(ReassemblyDropReason::OutOfOrder);
        if cut.is_some() {
            buf.clear(staging);
            holds = false;
        }
        let (first, dropped) = match frag.markers {
            Some(markers) => (markers.first, markers.dropped),
            None => (false, false),
        };
        if frag.markers.is_some() && !first && !holds {
            return FragmentRead::Answered(Rejoined::dropped(
                cut.unwrap_or(ReassemblyDropReason::MissingStartMarker),
            ));
        }
        // A start marker is read as the start it is, whatever the message under way, as zenoh reads
        // the markers first; under `drop` one past a gap goes with that message instead.
        let starts = first && (frag.first_after_gap.restarts() || frag.follows);
        let out_of_order = holds && !starts && (!buf.carries(frag.priority) || !frag.follows);
        if first || dropped || out_of_order {
            buf.clear(staging);
        }
        if out_of_order {
            return FragmentRead::Answered(Rejoined::dropped(ReassemblyDropReason::OutOfOrder));
        }
        if dropped {
            return FragmentRead::Answered(Rejoined::dropped(ReassemblyDropReason::SenderDropped));
        }
        let superseded = cut.or((first && holds).then_some(ReassemblyDropReason::Superseded));
        buf.last = frag.sn;
        #[cfg(not(feature = "transport-qos"))]
        {
            buf.priority = frag.priority;
        }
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
            return FragmentRead::Answered(Rejoined {
                answers: answers_in_parts(staging.bytes(chain)),
                ..Rejoined::of(Rejoin::Staged, superseded)
            });
        }
        let overflow = buf.overflow;
        buf.overflow = false;
        let Some(chain) = buf.chain.take() else {
            return FragmentRead::Answered(Rejoined::of(Rejoin::Dropped, superseded));
        };
        if overflow {
            let answers = answers_in_parts(staging.bytes(&chain));
            staging.release(chain);
            return FragmentRead::Answered(Rejoined {
                answers,
                ..Rejoined::dropped(ReassemblyDropReason::CapacityOverflow)
            });
        }
        FragmentRead::Completed { chain, superseded }
    }
}

impl<C> MemberColumn for PeerRejoin<C> {
    const EMPTY: Self = Self::empty();
    const CHAINS: usize = PEER_CHANNELS;
}

/// What [`PeerRejoin::fragment`] read: its answer, or the chain of the message its fragment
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

/// A peer's buffers in a place of its holder's, apart from the stage that reads them, which owns
/// them there: a peer of a build with QoS conduits has a buffer for each reliability of each
/// priority, and only a fragment reads or writes one, so a holder whose receive lies among what
/// every message reads keeps them behind it.
#[cfg(feature = "transport-qos")]
pub struct PlacedRejoin<C>(NonNull<PeerRejoin<C>>, PhantomData<PeerRejoin<C>>);

// SAFETY: the buffers are reached through this alone, as a value of them would be.
#[cfg(feature = "transport-qos")]
unsafe impl<C: Send> Send for PlacedRejoin<C> {}
// SAFETY: as `Send`.
#[cfg(feature = "transport-qos")]
unsafe impl<C: Sync> Sync for PlacedRejoin<C> {}

#[cfg(feature = "transport-qos")]
impl<C> PlacedRejoin<C> {
    /// The buffers of a peer written in `at`, no message under way in any of them.
    ///
    /// # Safety
    /// `at` is valid for reads and writes, stays where it lies and is reached through nothing else
    /// while this lives, and what it held is overwritten without being dropped.
    pub unsafe fn empty_in(at: NonNull<MaybeUninit<PeerRejoin<C>>>) -> Self {
        let at = at.cast::<PeerRejoin<C>>();
        // SAFETY: the place is the caller's to write. A pair at a time: a value of them all would
        // lie in this frame first.
        unsafe {
            let pairs = core::ptr::addr_of_mut!((*at.as_ptr()).conduits).cast::<RejoinPair<C>>();
            for conduit in 0..Priority::NUM {
                pairs.add(conduit).write(RejoinPair::empty());
            }
        }
        Self(at, PhantomData)
    }
}

#[cfg(feature = "transport-qos")]
impl<C> Borrow<PeerRejoin<C>> for PlacedRejoin<C> {
    fn borrow(&self) -> &PeerRejoin<C> {
        // SAFETY: written whole and owned by this (`Self::empty_in`).
        unsafe { self.0.as_ref() }
    }
}

#[cfg(feature = "transport-qos")]
impl<C> BorrowMut<PeerRejoin<C>> for PlacedRejoin<C> {
    fn borrow_mut(&mut self) -> &mut PeerRejoin<C> {
        // SAFETY: as `borrow`'s, and lent for as long as this is borrowed to change.
        unsafe { self.0.as_mut() }
    }
}

#[cfg(feature = "transport-qos")]
impl<C> Drop for PlacedRejoin<C> {
    fn drop(&mut self) {
        // SAFETY: as `borrow_mut`'s, and dropped once, by their one owner.
        unsafe { self.0.drop_in_place() }
    }
}

/// The buffers of a face's peer ([`PeerRejoin`]) and the session's chain buffers they claim from
/// (`S`, at most [`PEER_CHANNELS`] chains open at once). The face's own, so nothing is lent to the
/// receive and nothing asks whether it is: held here, or in a place of the holder's (`P`,
/// `PlacedRejoin`).
pub struct FaceRejoin<
    const SLOTS: usize,
    const CAP: usize,
    S: ChainStaging<SLOTS, CAP>,
    P = PeerRejoin<<S as ChainStaging<SLOTS, CAP>>::Chain>,
> {
    staging: S,
    peer: P,
}

// A face's peer holds a buffer for each reliability of each conduit, and hands the message its last
// fragment completes in that same buffer.
impl<const SLOTS: usize, const CAP: usize, S: ChainStaging<SLOTS, CAP>, P> ChainClaims
    for FaceRejoin<SLOTS, CAP, S, P>
{
    const AT_ONCE: Option<usize> = Some(PEER_CHANNELS);
}

impl<const SLOTS: usize, const CAP: usize, S: ChainStaging<SLOTS, CAP>> FaceRejoin<SLOTS, CAP, S> {
    /// The buffers of a face whose chains claim their buffers of `staging`, none claimed yet.
    pub const fn new(staging: S) -> Self {
        Self {
            staging,
            peer: PeerRejoin::empty(),
        }
    }
}

impl<const SLOTS: usize, const CAP: usize, S, P> FaceRejoin<SLOTS, CAP, S, P>
where
    S: ChainStaging<SLOTS, CAP>,
    P: BorrowMut<PeerRejoin<S::Chain>>,
{
    /// The buffers `peer` holds, none with a message under way, claiming their chain buffers of
    /// `staging`.
    pub const fn over(staging: S, peer: P) -> Self {
        Self { staging, peer }
    }

    /// The chain buffers the face claims from.
    pub fn staging(&self) -> &S {
        &self.staging
    }

    /// Whether a message is under way where `priority`'s fragments of the channel are read
    /// ([`PeerRejoin::holds`]).
    pub fn holds(&self, reliable: bool, priority: Priority) -> bool {
        let peer: &PeerRejoin<S::Chain> = self.peer.borrow();
        peer.holds(reliable, priority)
    }

    /// The bytes of the message under way where `priority`'s fragments of the channel are read, none
    /// where none is. Gated as its reader, the unicast receive (`drive`), is.
    #[cfg(feature = "session-unicast")]
    pub(crate) fn staged(&self, reliable: bool, priority: Priority) -> &[u8] {
        let peer: &PeerRejoin<S::Chain> = self.peer.borrow();
        let chain = peer.channel(reliable, priority).chain.as_ref();
        chain.map_or(&[], |chain| self.staging.bytes(chain))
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
        let peer: &mut PeerRejoin<S::Chain> = self.peer.borrow_mut();
        let read = peer.fragment(&mut self.staging, frag, max_bytes);
        hand_completed(&mut self.staging, read, deliver)
    }
}

/// What a group's members' buffers are claimed of: the session's chain buffers (`S`), each claimed
/// at its message's first fragment. The buffers themselves, each member's its own
/// ([`PeerRejoin`]), lie in the member's row of the group's member table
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
    /// The chain buffer borrowed for what nodes declared that are no members yet, their JOINs not
    /// heard (`Unmet`): one of those the members may claim, held only while something is kept in
    /// it. Not a free member's row's own: a table that grows has none before the JOIN, and a row is
    /// given to whichever node joins first.
    #[cfg(wz_keeps_unmet)]
    unmet: Option<S::Chain>,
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
            #[cfg(wz_keeps_unmet)]
            unmet: None,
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

    /// The member that holds `member` left: every buffer of it given back, before its row is given
    /// again.
    pub fn let_go(&mut self, member: &mut PeerRejoin<S::Chain>) {
        member.clear(&mut self.staging);
    }

    /// Read `frag`, sent by the member that holds `member`, into its buffer of its channel, as a
    /// face's fragment is read ([`FaceFragment`] through [`FaceRejoin::fragment`]), its message
    /// bounded by the group's bound.
    pub fn fragment(
        &mut self,
        member: &mut PeerRejoin<S::Chain>,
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
        member: &mut PeerRejoin<S::Chain>,
        frag: FaceFragment<'_>,
    ) -> FragmentRead<S::Chain> {
        // A member's message goes ahead of what waits for a JOIN.
        #[cfg(wz_keeps_unmet)]
        if self.unmet.is_some()
            && !member.holds(frag.reliable, frag.priority)
            && !self.staging.has_room()
        {
            self.give_back_unmet();
        }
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

    /// When the first of what is kept of nodes that are no members yet is let go of
    /// (`Self::outlive_unmet`): `u64::MAX` where nothing is. A message under way has no time of its
    /// own.
    #[cfg(wz_group_frames)]
    pub(crate) fn due_ms(&self) -> u64 {
        #[cfg(wz_keeps_unmet)]
        if let Some(chain) = &self.unmet {
            return crate::unmet::due_ms(self.staging.bytes(chain)).unwrap_or(u64::MAX);
        }
        u64::MAX
    }
}

#[cfg(wz_keeps_unmet)]
impl<const SLOTS: usize, const CAP: usize, S: ChainStaging<SLOTS, CAP>>
    MemberRejoin<SLOTS, CAP, S>
{
    /// What is kept of nodes that are no members yet; `None` while no buffer is borrowed for it.
    pub(crate) fn unmet(&mut self) -> Option<Unmet<'_>> {
        let chain = self.unmet.as_mut()?;
        Some(Unmet::over(self.staging.bytes_mut(chain)))
    }

    /// [`Self::unmet`], a buffer borrowed for it where none is: `None` where the members have but
    /// one free, which is left to a message, or none long enough.
    pub(crate) fn borrow_unmet(&mut self) -> Option<Unmet<'_>> {
        if self.unmet.is_none() {
            if self.staging.available() < 2 {
                return None;
            }
            let mut chain = self.staging.acquire()?;
            if !Self::begin_unmet(&mut self.staging, &mut chain) {
                self.staging.release(chain);
                return None;
            }
            self.unmet = Some(chain);
        }
        self.unmet()
    }

    /// Lay a room that keeps nothing in `chain`, of the longest length it takes: whether it is long
    /// enough to keep anything.
    fn begin_unmet(staging: &mut S, chain: &mut S::Chain) -> bool {
        let mut len = ROOM;
        while !staging.fits(chain, len) {
            len /= 2;
        }
        staging.buf(chain, len).is_ok()
            && staging.commit(chain, len).is_ok()
            && Unmet::begin(staging.bytes_mut(chain))
    }

    /// Let go of what was kept until `now_ms` or sooner, and give the buffer back where nothing is
    /// left in it.
    pub(crate) fn outlive_unmet(&mut self, now_ms: u64) {
        if let Some(mut unmet) = self.unmet() {
            unmet.let_go(now_ms, None);
        }
        self.settle_unmet();
    }

    /// Give the borrowed buffer back where nothing is left in it.
    // Out of line: asked behind a frame kept, a JOIN read and a sweep.
    #[inline(never)]
    pub(crate) fn settle_unmet(&mut self) {
        let kept = self
            .unmet
            .as_ref()
            .is_some_and(|chain| !crate::unmet::keeps_nothing(self.staging.bytes(chain)));
        if !kept {
            self.give_back_unmet();
        }
    }

    /// Give the borrowed buffer back with whatever is kept in it.
    fn give_back_unmet(&mut self) {
        if let Some(chain) = self.unmet.take() {
            self.staging.release(chain);
        }
    }
}

impl<const SLOTS: usize, const CAP: usize, S: ReclaimsChains<SLOTS, CAP>>
    MemberRejoin<SLOTS, CAP, S>
{
    /// Every member's buffers given back: a session of the group ended, or one begins over the
    /// rows a session before it left, whose release emptied each row with its member.
    pub fn let_go_every(&mut self) {
        #[cfg(wz_keeps_unmet)]
        self.give_back_unmet();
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

    /// A face's buffers, one for each channel at most, each in a buffer of [`CAP`] bytes.
    type Face = FaceRejoin<PEER_CHANNELS, CAP, LentStaging<PEER_CHANNELS, CAP>>;

    /// A session's table of `N` chain buffers: its record, the links of at most `PEER_CHANNELS`
    /// buffers and its bytes, in the test's frame, aligned as an arena's spans are.
    #[repr(C, align(16))]
    struct Table<const N: usize> {
        record: [u8; LentByteCells::RECORD_BYTES],
        flags: [u8; 4 * LentByteCells::RECORD_BYTES],
        bytes: [[u8; CAP]; N],
    }

    impl<const N: usize> Table<N> {
        fn new() -> Self {
            Self {
                record: [0; LentByteCells::RECORD_BYTES],
                flags: [0; 4 * LentByteCells::RECORD_BYTES],
                bytes: [[0; CAP]; N],
            }
        }

        /// The table laid over this memory, once: a second lay would free what the first lent.
        fn cells(&mut self) -> LentByteCells {
            const {
                assert!(
                    LentByteCells::head_bytes(N) <= 5 * LentByteCells::RECORD_BYTES,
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
            sn: 0,
            after: 0,
            more,
            priority: Priority::DEFAULT,
            markers: None,
            first_after_gap: FirstAfterGap::Drop,
            payload,
        }
    }

    /// Every channel a peer numbers its fragments on, the default priority's first.
    fn channels() -> Vec<(bool, Priority)> {
        let others = (0..Priority::NUM as u8)
            .map(Priority::from_wire)
            .filter(|priority| *priority != Priority::DEFAULT);
        core::iter::once(Priority::DEFAULT)
            .chain(others)
            .take(crate::sn::GROUP_SN_CONDUITS)
            .flat_map(|priority| [(true, priority), (false, priority)])
            .collect()
    }

    /// [`frag`] on `channel`.
    fn on((reliable, priority): (bool, Priority), more: bool, payload: &[u8]) -> FaceFragment<'_> {
        FaceFragment {
            priority,
            ..frag(reliable, more, payload)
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
            !face.holds(true, Priority::DEFAULT),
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
        assert_eq!(AT_ONCE, PEER_CHANNELS, "one buffer for each channel");
        let mut table = Table::<AT_ONCE>::new();
        let cells = table.cells();
        let mut face = Face::new(LentStaging::over(&cells, AT_ONCE));
        for (at, channel) in channels().into_iter().enumerate() {
            assert_eq!(cells.in_use(), at);
            assert_eq!(read(&mut face, on(channel, true, b"ab")), (STAGED, None));
        }
        assert_eq!(cells.in_use(), AT_ONCE);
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
        for (at, channel) in channels().into_iter().enumerate() {
            let rejoin = read(&mut face, on(channel, true, b"ab")).0.rejoin;
            let last = at + 1 == AT_ONCE;
            assert_eq!(
                rejoin,
                if last {
                    Rejoin::NoBuffer
                } else {
                    Rejoin::Staged
                },
                "CONTROL: every channel but the last finds its buffer"
            );
        }
    }

    /// Buffers in a place of their holder's rejoin as the stage's own do, a message a channel, and
    /// go with the stage: every chain buffer they held is the table's again, and the place takes the
    /// next stage's. Turned red by a stage that leaves its peer's chains in the place, or by a place
    /// written over with what the last stage left.
    #[cfg(feature = "transport-qos")]
    #[test]
    fn buffers_in_their_holders_place_go_with_the_stage_that_read_them() {
        let mut table = Table::<PEER_CHANNELS>::new();
        let cells = table.cells();
        let mut room = MaybeUninit::uninit();
        let at = NonNull::from(&mut room);
        for life in 0..2 {
            // SAFETY: the room is this test's, outlives the stage and is reached through it alone.
            let peer = unsafe { PlacedRejoin::empty_in(at) };
            let staging = LentStaging::<PEER_CHANNELS, CAP>::over(&cells, PEER_CHANNELS);
            let mut face = FaceRejoin::over(staging, peer);
            let mut handed = None;
            for channel in channels() {
                assert!(
                    !face.holds(channel.0, channel.1),
                    "life {life} begins empty"
                );
                assert_eq!(face.fragment(on(channel, true, b"ab"), CAP, |_| {}), STAGED);
            }
            assert_eq!(cells.in_use(), PEER_CHANNELS, "CONTROL: a buffer a channel");
            let rejoined = face.fragment(frag(true, false, b"c"), CAP, |bytes| {
                handed = Some(bytes.as_slice().to_vec());
            });
            assert_eq!((rejoined, handed), (HANDED, Some(b"abc".to_vec())));
            drop(face);
            assert_eq!(cells.in_use(), 0, "life {life} gave every buffer back");
        }
    }

    /// A message rejoined in a buffer of the allocator's table is handed lent, as the very buffer
    /// its fragments were written into, and the table's count is free at once: the buffer is the
    /// delivery's and owes the table nothing. CONTROL: the same message rejoined in a buffer of a
    /// lent table, the form a build without an allocator stages in, is kept as it always was, its
    /// buffer out of the table until the delivery drops it. Turned red by a face that keeps where
    /// its arena lends (`staging.lend` not asked in `PeerRejoin::fragment`), an own table that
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
            .channel(true, Priority::DEFAULT)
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

    /// A `Frame` admitted on a message's channel between two of its fragments ends the message
    /// there: the part before it is never joined with the part after it, though each number follows
    /// the last on the channel. The fragment after it is read into an empty buffer: under the
    /// markers it is dropped without a start marker and starts its message with one, under either
    /// policy and past a gap too, and with no markers it starts a message. CONTROL: the same two
    /// fragments with nothing between are one message, across the end of the ring too. Turned red
    /// by a fragment judged against the last number of its channel alone (`frag.follows`), as
    /// zenoh-pico judges it.
    #[test]
    fn a_frame_between_two_fragments_ends_the_message() {
        const TOP: Sn = 0x7f;
        let numbered = |sn: Sn, after: Sn, marker: Option<bool>, more: bool| FaceFragment {
            sn,
            after,
            follows: sn == (after + 1) & TOP,
            markers: marker.map(|first| FragmentMarkers {
                first,
                dropped: false,
            }),
            ..frag(true, more, if more { b"ab" } else { b"cd" })
        };
        let cut = Some(ReassemblyDropReason::OutOfOrder);
        for policy in [FirstAfterGap::Drop, FirstAfterGap::Restart] {
            let ruled = |f: FaceFragment<'static>| FaceFragment {
                first_after_gap: policy,
                ..f
            };
            let start = |sn: Sn, marked: bool| {
                ruled(numbered(
                    sn,
                    sn.wrapping_sub(1) & TOP,
                    marked.then_some(true),
                    true,
                ))
            };
            for marked in [false, true] {
                let said = marked.then_some(false);
                for (first, last) in [(5, 6), (TOP, 0)] {
                    let mut table = Table::<3>::new();
                    let cells = table.cells();
                    let mut face = Face::new(LentStaging::over(&cells, 2));
                    assert_eq!(read(&mut face, start(first, marked)), (STAGED, None));
                    assert_eq!(
                        read(&mut face, ruled(numbered(last, first, said, false))),
                        (HANDED, Some(b"abcd".to_vec())),
                        "CONTROL: {policy:?}, markers {marked}, {first} then {last}"
                    );
                }
                let mut table = Table::<3>::new();
                let cells = table.cells();
                let mut face = Face::new(LentStaging::over(&cells, 2));
                assert_eq!(read(&mut face, start(5, marked)), (STAGED, None));
                assert_eq!(
                    read(&mut face, ruled(numbered(7, 6, said, false))),
                    if marked {
                        (Rejoined::of(Rejoin::Dropped, cut), None)
                    } else {
                        (Rejoined::of(Rejoin::Handed, cut), Some(b"cd".to_vec()))
                    },
                    "{policy:?}, markers {marked}: the frame was 6"
                );
                assert_eq!(cells.in_use(), 0, "no buffer is kept");
                for sn in [8, 9] {
                    assert_eq!(read(&mut face, start(5, marked)), (STAGED, None));
                    assert_eq!(
                        read(
                            &mut face,
                            ruled(numbered(sn, 7, marked.then_some(true), true))
                        ),
                        (Rejoined::of(Rejoin::Staged, cut), None),
                        "{policy:?}, markers {marked}: the frame was 7, the next message {sn}"
                    );
                    assert_eq!(
                        read(&mut face, ruled(numbered(sn + 1, sn, said, false))),
                        (HANDED, Some(b"abcd".to_vec())),
                        "{policy:?}, markers {marked}: the message after the frame is whole"
                    );
                }
            }
        }
    }

    /// A message whose first fragment is past the bound, so none of it is staged, is ended by a
    /// `Frame` too: the message after it is handed whole. CONTROL: with no `Frame` between, the
    /// fragments after it are its own, and it is dropped at its last. Turned red by a buffer that
    /// reads a message as under way by its staged bytes alone, whose overflow drops the next one.
    #[test]
    fn a_frame_ends_a_message_past_the_bound_that_staged_nothing() {
        let numbered = |sn: Sn, after: Sn, more: bool, payload: &'static [u8]| FaceFragment {
            sn,
            after,
            ..frag(true, more, payload)
        };
        let cut = Some(ReassemblyDropReason::OutOfOrder);
        for (at, read_as) in [
            (
                1,
                (
                    Rejoined::dropped(ReassemblyDropReason::CapacityOverflow),
                    None,
                ),
            ),
            (2, (Rejoined::of(Rejoin::Handed, cut), Some(b"ab".to_vec()))),
        ] {
            let mut table = Table::<3>::new();
            let cells = table.cells();
            let mut face = Face::new(LentStaging::over(&cells, 2));
            let past = numbered(0, 0, true, &[7; CAP + 1]);
            assert_eq!(read(&mut face, past), (STAGED, None));
            assert_eq!(
                read(&mut face, numbered(at, at - 1, false, b"ab")),
                read_as,
                "the last fragment is {at}, the message past the bound 0"
            );
            assert_eq!(cells.in_use(), 0, "no buffer is kept");
        }
    }

    /// Messages of every priority and both reliabilities whose fragments interleave are each handed
    /// whole, as each channel's fragments are of its own message: a gap of one priority ends that
    /// priority's message alone, and a start marker starts its own priority's
    /// message and supersedes no other. Turned red by one buffer for a reliability's priorities
    /// (`PeerRejoin::channel_mut`).
    #[cfg(feature = "transport-qos")]
    #[test]
    fn interleaved_messages_of_every_priority_are_each_rejoined() {
        let mut table = Table::<PEER_CHANNELS>::new();
        let cells = table.cells();
        let mut face = Face::new(LentStaging::over(&cells, PEER_CHANNELS));
        let part = |channel: (bool, Priority), last: bool| -> [u8; 2] {
            [
                channel.1.wire_byte() + u8::from(channel.0) * 16,
                u8::from(last),
            ]
        };
        for channel in channels() {
            assert_eq!(
                read(&mut face, on(channel, true, &part(channel, false))),
                (STAGED, None),
                "{channel:?}"
            );
        }
        let (gap, marked) = ((true, Priority::RealTime), (true, Priority::DataLow));
        assert_eq!(
            read(
                &mut face,
                FaceFragment {
                    follows: false,
                    ..on(gap, true, b"?")
                }
            ),
            (Rejoined::dropped(ReassemblyDropReason::OutOfOrder), None)
        );
        assert_eq!(
            read(
                &mut face,
                FaceFragment {
                    markers: Some(FragmentMarkers {
                        first: true,
                        dropped: false,
                    }),
                    ..on(marked, true, &part(marked, false))
                }
            ),
            (
                Rejoined::of(Rejoin::Staged, Some(ReassemblyDropReason::Superseded)),
                None
            )
        );
        assert_eq!(cells.in_use(), PEER_CHANNELS - 1);
        for channel in channels() {
            let whole = [part(channel, false), part(channel, true)].concat();
            let ended = channel == gap;
            assert_eq!(face.holds(channel.0, channel.1), !ended, "{channel:?}");
            if !ended {
                assert_eq!(
                    read(&mut face, on(channel, false, &part(channel, true))),
                    (HANDED, Some(whole)),
                    "{channel:?}"
                );
            }
        }
        assert_eq!(cells.in_use(), 0);
    }

    /// Where one conduit carries every priority, a fragment of another priority than the message
    /// under way does not follow it, though the gate found it the next there. Turned red by a
    /// priority left unread.
    #[cfg(not(feature = "transport-qos"))]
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

    /// Where one conduit carries every priority, a start marker starts its message whatever the
    /// priority of the message under way, which it supersedes: one that follows it under either `fragment-first-after-gap` value, one past a
    /// gap under `restart`. Turned red by a priority judged before the start marker.
    #[cfg(not(feature = "transport-qos"))]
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

    /// A reply names the request it answers with each part of it that waits for the next, and as it is
    /// dropped past the bound, and any other message, or a reply whose id the buffer had no room for,
    /// names none. Turned red by a buffer given back before it is read, by a reply under way or a
    /// dropped one told as the other, or by a message that is no reply and names one.
    #[cfg(all(feature = "codec-response", feature = "codec-push"))]
    #[test]
    fn a_reply_in_parts_names_its_request() {
        use crate::driver_loop::IterationEvent;
        use wz_codecs::wire_const::{N_MID_PUSH, N_MID_RESPONSE};
        let mut table = Table::<2>::new();
        let cells = table.cells();
        let mut face = Face::new(LentStaging::over(&cells, 2));
        let mut told = |parts: [&[u8]; 3]| {
            let mut read = |more, part| {
                let read = face.fragment(frag(true, more, part), CAP, |_| panic!("past the bound"));
                (read.told(), read.dropped)
            };
            let [head, body, last] = parts;
            let ((first, _), (next, _)) = (read(true, head), read(true, body));
            let (over, dropped) = read(false, last);
            assert_eq!(dropped, Some(ReassemblyDropReason::CapacityOverflow));
            [first, next, over].map(|told| match told {
                None => None,
                Some(IterationEvent::AnswerComes(answered)) => Some((true, answered)),
                Some(IterationEvent::AnswerOverlong(answered)) => Some((false, answered)),
                Some(_) => panic!("no word of an answer"),
            })
        };
        let request = Answered::Request(300);
        let named = [true, true, false]
            .map(|comes| crate::session_tables::MAY_TELL_CUT.then_some((comes, request)));
        // The id is a variable-length integer: 300 is these two bytes.
        let reply = [N_MID_RESPONSE, 0xac, 0x02, 0];
        assert_eq!(told([&reply, &[0; CAP], b"e"]), named);
        assert_eq!(told([&[N_MID_PUSH, 0], &[0; CAP], b"e"]), [None; 3]);
        assert_eq!(told([&[N_MID_RESPONSE; CAP + 1], &[0; 2], b"e"]), [None; 3]);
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
            assert!(!face.holds(reliable, Priority::DEFAULT));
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
        rows: [PeerRejoin<crate::chain_staging::LentChain>; 3],
    }

    impl Members {
        fn new(staging: LentStaging<4, CAP>) -> Self {
            Self {
                rejoin: MemberRejoin::new(staging),
                rows: [MemberColumn::EMPTY; 3],
            }
        }

        fn holds(&self, member: usize, reliable: bool) -> bool {
            self.rows[member].holds(reliable, Priority::DEFAULT)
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

    /// A member that leaves gives its buffers back, and the next member its row is given to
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
        let mut row = PeerRejoin::EMPTY;
        assert_eq!(
            rejoin.fragment(&mut row, frag(true, true, b"ab"), |_| {}),
            STAGED
        );
        assert_eq!(cells.in_use(), 1, "CONTROL: the message holds a buffer");
        row = PeerRejoin::EMPTY;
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

    /// The buffer borrowed for what waits for a JOIN is one of those the members claim, of a lent
    /// table and of the allocator's alike: written and read where it lies, given back with the last
    /// declaration, and none is borrowed where one is left, where none is long enough for a
    /// declaration, or while one is. Turned red by a staging that lends no bytes to write
    /// (`ChainStaging::bytes_mut`), or by a buffer borrowed and not given back.
    #[cfg(wz_keeps_unmet)]
    #[test]
    fn what_waits_for_a_join_lies_in_a_buffer_of_the_members() {
        use crate::byte_cells::HeapByteCells;
        use crate::chain_staging::OwnStaging;
        use crate::unmet::UnmetFrame;
        use core::net::SocketAddr;

        const LONG: usize = 256;

        /// Two buffers of [`LONG`] bytes, laid as [`Table`]'s are.
        #[repr(C, align(16))]
        struct Two {
            head: [u8; 5 * LentByteCells::RECORD_BYTES],
            bytes: [[u8; LONG]; 2],
        }

        fn walk<S: ReclaimsChains<2, LONG>>(staging: S, in_use: impl Fn() -> usize) {
            let src = SocketAddr::from(([10, 0, 0, 1], 7447));
            let frame = UnmetFrame::new(src, 9, Priority::DEFAULT, 1, 0);
            let mut rejoin = MemberRejoin::<2, LONG, S>::new(staging);
            assert!(rejoin.unmet().is_none(), "CONTROL: nothing borrowed");
            let mut unmet = rejoin.borrow_unmet().expect("two buffers free");
            assert!(unmet.keep(&frame, b"one"));
            let mut again = rejoin.borrow_unmet().expect("the one borrowed");
            assert!(again.keep(&frame, b"two"));
            assert_eq!(in_use(), 1, "one, however often it is asked for");
            rejoin.settle_unmet();
            assert_eq!(in_use(), 1, "CONTROL: something is kept");
            let kept = rejoin.unmet().expect("borrowed yet");
            let kept: Vec<_> = kept.of(&frame, 0).map(|run| run.1.to_vec()).collect();
            assert_eq!(kept, [b"onetwo".to_vec()]);
            rejoin.outlive_unmet(8);
            assert_eq!(in_use(), 1, "CONTROL: its time is not past");
            rejoin.outlive_unmet(9);
            assert_eq!(in_use(), 0, "given back");

            let mut row = PeerRejoin::EMPTY;
            assert_eq!(
                rejoin.fragment(&mut row, frag(true, true, b"ab"), |_| {}),
                STAGED
            );
            assert!(rejoin.borrow_unmet().is_none(), "the last one free");
            assert_eq!(in_use(), 1);
        }

        let mut table = Two {
            head: [0; 5 * LentByteCells::RECORD_BYTES],
            bytes: [[0; LONG]; 2],
        };
        // SAFETY: as `Table::cells`', of two cells of LONG bytes, whose head fits its field.
        let cells: LentByteCells =
            unsafe { LentByteCells::over(NonNull::from(&mut table).cast::<u8>(), LONG, 2) };
        walk(LentStaging::over(&cells, 2), || cells.in_use());
        let cells: HeapByteCells = HeapByteCells::try_new(LONG, 2).expect("a table's count");
        walk(OwnStaging::over(&cells, 2), || cells.in_use());

        let mut table = Table::<4>::new();
        let cells = table.cells();
        let mut short = Members::new(LentStaging::over(&cells, 4));
        assert!(short.rejoin.borrow_unmet().is_none(), "no room for a run");
        assert_eq!(cells.in_use(), 0);
    }

    /// What a group's members claim their buffers of is as large whatever the table's rows are: the
    /// buffers lie in the rows, so no second table of them follows the member table. Turned red by
    /// a `MemberRejoin` that holds a row for each member again.
    #[test]
    fn what_the_members_claim_of_holds_no_row_of_them() {
        #[cfg(wz_keeps_unmet)]
        let unmet = core::mem::size_of::<crate::chain_staging::LentChain>();
        #[cfg(not(wz_keeps_unmet))]
        let unmet = 0;
        assert!(
            core::mem::size_of::<MemberRejoin<4, CAP, LentStaging<4, CAP>>>()
                <= core::mem::size_of::<LentStaging<4, CAP>>()
                    + core::mem::size_of::<usize>()
                    + unmet
        );
    }

    /// The handle of the buffer borrowed for what waits for a JOIN costs a group less than its
    /// members' chains give back by lengths of half a word, and none of the buffer's: a group of one
    /// row is no larger than one that borrows none and whose chains hold their lengths in whole
    /// words. Turned red by a chain whose lengths take a word each (`ChainLen`) or that holds its
    /// buffer's (`LentCell`), or by a room of the group's own (`MemberRejoin::unmet`).
    #[cfg(target_pointer_width = "64")]
    #[test]
    fn a_group_is_smaller_than_one_of_whole_lengths_that_borrows_none() {
        use crate::byte_cells::ByteBuf;
        use crate::chain_staging::LentChain;
        use core::mem::size_of;

        type Staging = LentStaging<4, CAP>;
        /// A chain's buffer, its length and what it reserved, in a word each.
        type Whole = (ByteBuf, usize, usize);

        const fn whole<const ROWS: usize>() -> usize {
            size_of::<[PeerRejoin<Whole>; ROWS]>() + size_of::<Staging>() + size_of::<usize>()
        }
        const fn now<const ROWS: usize>() -> usize {
            size_of::<[PeerRejoin<LentChain>; ROWS]>() + size_of::<MemberRejoin<4, CAP, Staging>>()
        }
        assert_eq!(
            size_of::<LentChain>() + 2 * size_of::<usize>(),
            size_of::<Whole>()
        );
        assert!(now::<2>() < whole::<2>());
        assert!(now::<1>() <= whole::<1>());
    }
}
