// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311lv — the shared multicast RX classify + dispatch SSOT.
//!
//! The §3.1 RxDispatch decision — "which [`MulticastDispatcher`] method does an
//! inbound datagram's transport MID drive?" — lives here ONCE, consumed by BOTH
//! the AP drive loop (`wz_runtime_tokio::multicast_glue::drive_multicast_session`)
//! and the MCU drive loop (`wz_session_lwip::multicast_drive::run_multicast_session`).
//! Before R311lv each loop carried its own copy of the classify match; this
//! realises the engine-free contract those loops state — every decision
//! PRIMITIVE is the shared `wz_session_core` SSOT, the loops own only the IO +
//! clock structure around it.
//!
//! The JOIN admit, the Frame admit-and-fan, and the KeepAlive lease refresh are
//! handled here in full (none touch reassembly state). The reassembly-divergent
//! tails — Fragment reassembly and the pre-Close peer-chain abort — are returned
//! as [`MulticastRxNext`].
//!
//! Two entry points layer that: [`dispatch_multicast_inbound`] is the classify
//! that returns the tail (a non-reassembly loop calls it and acts only on
//! `Close`); [`dispatch_multicast_inbound_reassembling`] (R311mh) is the
//! reassembly-aware wrapper that applies the FULL tail with the caller's
//! reassembly Router, so a reassembly-built loop calls ONE function and the tail
//! wiring is no longer hand-mirrored per loop. The Router type itself
//! (`ReassemblyDispatcher`) stays caller-owned (feature-gated, profile-specific
//! pool dims) — the SSOT takes it by `&mut`.
//!
//! # What a build reads in place
//!
//! Every build reads a group's `Frame` and a completed chain where they lie and lends each
//! record, as the unicast receive does: nothing of the batch is decoded into an owned message. The
//! counters of `transport-stats` read each record lent by the class read off it; the host's
//! admission gate (`multicast-ingress-gate`) is asked of each record's facts before it is handed;
//! a member's declarations (`multicast-declarations`) are absorbed into its tables as it sent
//! them and a key it named through its own alias is carried as its literal; and the member's
//! namespace (`routing-namespace`) strips each record's key where it lies. A datagram whose
//! transport keeps it is read by `dispatch_multicast_inbound_kept` (`reassembly`), which stops
//! before a record the host has no room for.

use core::net::SocketAddr;

use crate::driver_loop::{EventSink, IterationEvent};
use crate::face_table::PeerFacts;
use crate::group_hold::Held;
use crate::join_decode::{named_body, read_join};
#[cfg(feature = "alloc")]
use crate::link::RxBytes;
use crate::member_life::SaidLife;
use crate::member_row::MemberRow;
use crate::multicast_dispatch::HeadIngest;
use crate::multicast_dispatch::{
    admit_head, tell_duties, tell_lapsed, HeardJoin, JoinOutcome, JoinRefuse, JoinTerms, Lapsed,
};
#[cfg(feature = "reassembly")]
use crate::multicast_dispatch::{ingest_multicast_fragment_in_place, LapseWalk, MemberChains};
use crate::multicast_dispatch::{MulticastDispatcher, TableGrowth, TableRef};
#[cfg(feature = "transport-qos")]
use crate::multicast_join::join_qos;
use crate::multicast_join::{join_batch_shared, judge_join, JoinMismatch};
use crate::multicast_params::{GroupJoinRule, MulticastParams};
#[cfg(feature = "reassembly")]
use crate::multicast_peer_lost::MulticastPeerLostReason;
use crate::multicast_stats::MulticastStatsRecorder;
#[cfg(feature = "reassembly")]
use crate::reassembly_dispatch::ReassemblyDispatcher;
use crate::wire_const;

/// Whether the walks of a whole datagram lend a group's records: every build does, the form
/// they hand to the steps they share with the walk of a kept datagram.
const WHOLE_WALK_LENDS: bool = true;

/// What an inbound multicast datagram still needs from the caller AFTER the
/// shared [`dispatch_multicast_inbound`] has applied the non-reassembly
/// dispatch. `Done` for JOIN / KeepAlive / admitted-Frame / unknown MIDs; the
/// other variants hand the reassembly-divergent tail back to the loop (which
/// owns the reassembly Router).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MulticastRxNext {
    /// Fully handled by the SSOT; nothing more for the caller.
    Done,
    /// A `T_MID_CLOSE`: the caller calls `close_by_src` (a reassembly caller
    /// aborts the peer's chains FIRST, before the slot index can recycle).
    Close,
    /// A `T_MID_FRAGMENT`: the caller reassembles it (or drops it when its
    /// reassembly feature is off — pico "Fragment dropped because
    /// fragmentation feature is deactivated").
    Fragment,
}

/// R311y633 (§17.6) — how many bytes the message at the front of `msg`
/// occupies, when that is knowable AND another message can follow it.
///
/// `None` means the walk over this framing unit ends here: either the message
/// consumes the remainder by construction, or its extent is unknown and a walk
/// that guessed would dispatch bytes parsed out of the middle of something.
fn multicast_message_len(msg: &[u8]) -> Option<usize> {
    match msg.first().map(|h| h & 0x1f) {
        // A Frame's extent is the one its arm read (`FrameRead::end`), so it is not read a
        // second time here. A Fragment reads to the end of its unit by construction.
        Some(wire_const::T_MID_FRAME) | Some(wire_const::T_MID_FRAGMENT) => None,
        // A JOIN's extent is the one its arm of `dispatch_multicast_message` read
        // (`MessageRead::read`), so it is not read a second time here: one that arm could not
        // read has none.
        Some(wire_const::T_MID_JOIN) => None,
        // A KeepAlive, a Close, an OAM, an Init and an Open were dispatched already: the walk asks
        // only how far each reaches.
        _ => control_message_len(msg).filter(|consumed| *consumed > 0 && *consumed < msg.len()),
    }
}

/// How far a control message the walk does not read itself reaches (a Close, a KeepAlive, a
/// transport OAM, an Init, an Open, or a message of an id no reader takes), for the walk to step
/// past it. A group acts on neither handshake message, as zenoh-pico's multicast receive reads
/// each and does nothing with it (`vendor/zenoh-pico/src/transport/multicast/rx.c` @
/// `case _Z_MID_T_INIT:`). Read where it lies by the session's reader of a control message
/// (`inbound::read_control`), the read its links take each of these messages with: a build that
/// has that reader compiles no second read of a transport message for its groups. A message whose
/// chain the session refuses has no extent, so the walk ends there, as upstream's read of a batch
/// ends at a message it cannot decode. `0`, an extent that reader cannot know, is
/// the owned decode's `0` too.
#[cfg(feature = "session-unicast")]
fn control_message_len(msg: &[u8]) -> Option<usize> {
    let mut read = crate::inbound::ControlRead::UNREAD;
    crate::inbound::read_control(crate::ext_admit::ChainRules::BUILD, msg, &mut read).ok()
}

/// `control_message_len` of a build without the session's reader of a control message: a Close,
/// a KeepAlive and an OAM by their views read as a participant reads them
/// (`inbound::control_extent`), so that no owned decode copies an OAM's body to learn its length,
/// and any other message by the owned decode.
#[cfg(not(feature = "session-unicast"))]
fn control_message_len(msg: &[u8]) -> Option<usize> {
    match crate::inbound::control_extent(msg) {
        Some(read) => read.ok(),
        None => crate::inbound::parse_inbound_consuming(msg)
            .ok()
            .map(|(_, consumed)| consumed),
    }
}

/// The extent of a message another can follow in its unit, `None` where the walk ends there.
fn followed(msg: &[u8], consumed: usize) -> Option<usize> {
    (consumed > 0 && consumed < msg.len()).then_some(consumed)
}

/// What [`dispatch_multicast_message`] came to for one message: the verdict the walk goes on
/// with, and, for a message its arm read whole (a JOIN), how far that read reached, so the walk
/// steps past the message by that one read.
struct MessageRead {
    next: MulticastRxNext,
    /// `Some` where the arm read the message whole: its extent when another message can follow
    /// it, `None` inside where the walk ends there. `None` where the arm did not read it whole.
    read: Option<Option<usize>>,
}

impl MessageRead {
    /// A verdict whose message the walk steps past by [`multicast_message_len`].
    fn unread(next: MulticastRxNext) -> Self {
        Self { next, read: None }
    }

    /// How far the walk steps past `msg`, the message this verdict is of: by the read its arm
    /// made, or by [`multicast_message_len`] where it made none.
    fn step(&self, msg: &[u8]) -> Option<usize> {
        match self.read {
            Some(extent) => extent,
            None => multicast_message_len(msg),
        }
    }
}

/// R311y633 (§17.6) — dispatch EVERY transport message the datagram carried.
///
/// # Why a datagram is not a message
///
/// This is the path zenoh's own batch loop is written for: its multicast rx
/// reads `while !batch.is_empty()` over a received unit
/// (`zenoh-transport-1.5.0/src/multicast/rx.rs:287`), and pico does not even
/// re-read the link while its buffer still holds bytes
/// (`vendor/zenoh-pico/src/transport/multicast/rx.c:68-77`, advancing by one
/// message at `:99`). Batching is on by default in zenoh's transmission
/// pipeline (`common/pipeline.rs:318` holds the batch instead of flushing it),
/// so a group member's data frame batched behind its keepalive or its JOIN was
/// being dropped here.
///
/// The walk stops at the first message whose verdict is not
/// [`MulticastRxNext::Done`]: `Frame` and `Fragment` consume the remainder, and
/// a `Close` ends the peer whose later messages would otherwise re-admit it.
///
/// R2848 — `stats` is told of each transport message decoded here and of each
/// network message handed up, attributed to its sender (see
/// [`MulticastStatsRecorder`]); the datagram's bytes are the caller's to count,
/// since it is the caller that read them. `&()` records nothing.
pub fn dispatch_multicast_inbound<F, R, Grow: TableGrowth, const MAX_PEERS: usize, W: MemberRow>(
    dispatcher: &mut MulticastDispatcher<MAX_PEERS, Grow, W>,
    params: &MulticastParams,
    bytes: &[u8],
    src: SocketAddr,
    now_ms: u64,
    on_event: &mut F,
    stats: &R,
) -> MulticastRxNext
where
    F: FnMut(IterationEvent<'_, '_>),
    R: MulticastStatsRecorder + ?Sized,
{
    walk_multicast_inbound(
        &mut TableRef::of(dispatcher),
        params,
        GroupDatagram { bytes, src, now_ms },
        #[cfg(feature = "alloc")]
        None,
        on_event,
        &mut |_: usize, _: &mut W::Chains| {},
        stats,
    )
}

/// [`dispatch_multicast_inbound`] over a table its holder shares with readers ([`TableRef`]), which
/// the walk reads while it hands records out and changes only between two hand-outs.
pub fn dispatch_multicast_inbound_held<
    F,
    R,
    Grow: TableGrowth,
    const MAX_PEERS: usize,
    W: MemberRow,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    params: &MulticastParams,
    bytes: &[u8],
    src: SocketAddr,
    now_ms: u64,
    on_event: &mut F,
    stats: &R,
) -> MulticastRxNext
where
    F: EventSink + ?Sized,
    R: MulticastStatsRecorder + ?Sized,
{
    walk_multicast_inbound(
        dispatcher,
        params,
        GroupDatagram { bytes, src, now_ms },
        #[cfg(feature = "alloc")]
        None,
        on_event,
        &mut |_: usize, _: &mut W::Chains| {},
        stats,
    )
}

/// [`dispatch_multicast_inbound`] over a datagram that can be SHARED: a data
/// frame's payload, and the messages decoded out of it, are ranges of `unit`
/// rather than copies, so on a lent datagram (see
/// [`RxBytes::into_lent`](crate::link::RxBytes::into_lent)) a sample from the
/// group is a reference to the buffer the link read.
///
/// The decode runs over `unit`'s own bytes, which is what makes a range of them
/// recognisable as part of `unit`; this is not [`dispatch_multicast_inbound`]
/// over a copy. The walk, the verdicts and everything the observer sees are the
/// same code, [`dispatch_multicast_inbound`]'s own, with an origin to share.
///
/// Heap profile only: a datagram that is shared is an [`RxBytes`], which is a `Vec` or a
/// reference to one. The slot profile reads the datagram where the link wrote it.
#[cfg(feature = "alloc")]
pub fn dispatch_multicast_inbound_in<
    F,
    R,
    Grow: TableGrowth,
    const MAX_PEERS: usize,
    W: MemberRow,
>(
    dispatcher: &mut MulticastDispatcher<MAX_PEERS, Grow, W>,
    params: &MulticastParams,
    unit: &RxBytes,
    src: SocketAddr,
    now_ms: u64,
    on_event: &mut F,
    stats: &R,
) -> MulticastRxNext
where
    F: FnMut(IterationEvent<'_, '_>),
    R: MulticastStatsRecorder + ?Sized,
{
    walk_multicast_inbound(
        &mut TableRef::of(dispatcher),
        params,
        GroupDatagram {
            bytes: unit.as_slice(),
            src,
            now_ms,
        },
        Some(unit),
        on_event,
        &mut |_: usize, _: &mut W::Chains| {},
        stats,
    )
}

/// The walk behind [`dispatch_multicast_inbound`] and
/// [`dispatch_multicast_inbound_in`]: the datagram's batch, un-wrapped first when the group
/// compresses ([`unwrap_batch`]), then walked message by message
/// ([`walk_multicast_batch`]).
///
/// `on_evict` is handed the pool-slot index of a member the walk drops, before
/// the slot recycles; see [`dispatch_multicast_message`].
fn walk_multicast_inbound<F, R, E, Grow: TableGrowth, const MAX_PEERS: usize, W: MemberRow>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    params: &MulticastParams,
    datagram: GroupDatagram<&[u8]>,
    #[cfg(feature = "alloc")] origin: Option<&RxBytes>,
    on_event: &mut F,
    on_evict: &mut E,
    stats: &R,
) -> MulticastRxNext
where
    F: EventSink + ?Sized,
    E: FnMut(usize, &mut W::Chains),
    R: MulticastStatsRecorder + ?Sized,
{
    let GroupDatagram { bytes, src, now_ms } = datagram;
    #[cfg(feature = "transport-compression")]
    if params.compression {
        // The messages are ranges of the batch the header was taken off, or of the buffer it
        // was decompressed into, and not of the datagram: a compressing group's samples are
        // not shared with the buffer the link read.
        let Some(batch) = unwrap_batch(params, bytes) else {
            return MulticastRxNext::Done;
        };
        return walk_multicast_batch(
            dispatcher,
            params,
            GroupDatagram {
                bytes: &batch,
                src,
                now_ms,
            },
            #[cfg(feature = "alloc")]
            None,
            on_event,
            on_evict,
            stats,
        );
    }
    walk_multicast_batch(
        dispatcher,
        params,
        GroupDatagram { bytes, src, now_ms },
        #[cfg(feature = "alloc")]
        origin,
        on_event,
        on_evict,
        stats,
    )
}

/// The batch a compressing group's datagram carries: the `BatchHeader` read, and the payload
/// decompressed when its bit says it is compressed, into a buffer bounded by the group's batch
/// size ([`crate::compression::decompress_batch`]). `None` for a datagram that is empty or whose
/// payload does not decompress, which the group drops. Upstream does more with a batch it cannot
/// read: the error ends its receive task and its multicast transport is deleted
/// (`io/zenoh-transport/src/multicast/link.rs` @ `RX task failed`), so one such datagram takes the
/// group down for that node; wz drops the datagram and goes on, so a member that disagrees about
/// the wrap cannot end the group for the others.
#[cfg(feature = "transport-compression")]
fn unwrap_batch(params: &MulticastParams, datagram: &[u8]) -> Option<alloc::vec::Vec<u8>> {
    crate::compression::decompress_batch(datagram, usize::from(params.batch_size))
}

/// The walk over one batch of transport messages. `origin`, when there is one, is the
/// [`RxBytes`] that `bytes` was taken from; each message of the batch is handed
/// to [`dispatch_multicast_message`] with the range of it that starts at that
/// message.
fn walk_multicast_batch<F, R, E, Grow: TableGrowth, const MAX_PEERS: usize, W: MemberRow>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    params: &MulticastParams,
    datagram: GroupDatagram<&[u8]>,
    #[cfg(feature = "alloc")] origin: Option<&RxBytes>,
    on_event: &mut F,
    on_evict: &mut E,
    stats: &R,
) -> MulticastRxNext
where
    F: EventSink + ?Sized,
    E: FnMut(usize, &mut W::Chains),
    R: MulticastStatsRecorder + ?Sized,
{
    let GroupDatagram { bytes, src, now_ms } = datagram;
    let mut pos = 0usize;
    loop {
        // `pos` steps by what each message took of the bytes, so it stays within them.
        let msg = bytes.get(pos..).unwrap_or_default();
        #[cfg(feature = "alloc")]
        let msg_unit = origin.and_then(|unit| unit.subslice(pos..bytes.len()));
        let read = dispatch_multicast_message::<_, _, _, _, MAX_PEERS, WHOLE_WALK_LENDS, _>(
            dispatcher,
            params,
            GroupDatagram {
                bytes: msg,
                src,
                now_ms,
            },
            #[cfg(feature = "alloc")]
            msg_unit.as_ref(),
            Held::of(on_event),
            on_evict,
            stats,
        );
        if !matches!(read.next, MulticastRxNext::Done) {
            return read.next;
        }
        match read.step(msg) {
            Some(consumed) => pos = pos.saturating_add(consumed),
            None => return MulticastRxNext::Done,
        }
    }
}

/// Classify one inbound multicast datagram by its transport MID and apply the
/// §3.2 dispatch that needs no reassembly state: JOIN -> validate + admit (own
/// zid filtered, since a link that cannot tell its own source echoes our own
/// beacon); Frame -> the
/// per-channel SN gate + (on Admit) fan the NetworkMessage batch to `on_event`
/// as an [`IterationEvent::Poll`]; KeepAlive -> lease refresh. Close and
/// Fragment are returned via [`MulticastRxNext`] for the caller's
/// reassembly-aware tail. `src` is the §3.2 peer key (the datagram source
/// address — Frame / KeepAlive / Close carry no zid on the wire, exactly like
/// zenoh-pico `_z_find_peer_entry`).
///
/// R2848 — a transport message is counted where it DECODES, whoever sent it,
/// because upstream counts inside its batch walk before it looks the sender up
/// (`io/zenoh-transport/src/multicast/rx.rs` @ `stats.inc_transport_message(zenoh_stats::Rx, 1);`).
/// A KeepAlive, a Close and a Fragment are counted off their MID, which is all
/// of them this arm reads; a JOIN or a Frame that does not decode is not
/// counted, as upstream's walk stops at a decoding error.
///
/// A member whose JOIN changed the group's terms is dropped here under
/// zenoh-pico's rule, and `on_evict` is handed its pool-slot index first, as
/// the Close tail and the lease sweep hand theirs: the reassembly chains are
/// keyed by that index, so the reassembly-running caller aborts them before
/// the index can be issued to the next member. A caller with no Router passes
/// an observer that does nothing.
///
/// `LENT` is the form of the walk that reached the message. A `Frame` is read in the form of the
/// walks of a whole datagram (`WHOLE_WALK_LENDS`): the walk of a kept one reads its frames itself.
fn dispatch_multicast_message<
    F,
    R,
    E,
    Grow: TableGrowth,
    const MAX_PEERS: usize,
    const LENT: bool,
    W: MemberRow,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    params: &MulticastParams,
    datagram: GroupDatagram<&[u8]>,
    #[cfg(feature = "alloc")] origin: Option<&RxBytes>,
    mut on_event: Held<'_, F>,
    on_evict: &mut E,
    stats: &R,
) -> MessageRead
where
    F: EventSink + ?Sized,
    E: FnMut(usize, &mut W::Chains),
    R: MulticastStatsRecorder + ?Sized,
{
    let GroupDatagram { bytes, src, now_ms } = datagram;
    // The frame is read where its datagram lies, whatever unit it came in.
    #[cfg(feature = "alloc")]
    let _ = origin;
    match bytes.first().map(|h| h & 0x1f) {
        // The frame is read where its datagram lies and each record lent; the walk steps past it
        // by how far its records went, a transport message of the same batch read on from there.
        Some(wire_const::T_MID_FRAME) => {
            let read = dispatch_multicast_frame_in_place::<_, _, _, MAX_PEERS, LENT, _>(
                dispatcher,
                GroupDatagram { bytes, src, now_ms },
                FrameWalk {
                    resume: None,
                    may_stop: false,
                },
                on_event,
                stats,
            );
            MessageRead {
                next: read.next,
                read: Some(followed(bytes, read.end)),
            }
        }
        Some(wire_const::T_MID_FRAGMENT) => {
            stats.transport_message_received();
            MessageRead::unread(MulticastRxNext::Fragment)
        }
        _ => group_control::<F, R, E, Grow, MAX_PEERS, LENT, W>(
            dispatcher,
            params,
            datagram,
            &mut on_event,
            on_evict,
            stats,
        ),
    }
}

/// The arm of [`dispatch_multicast_message`] for a message that carries no data: a JOIN, a
/// KeepAlive, a Close, and every id the group does not read. The walk of a kept datagram reads a
/// member's `Frame` and `Fragment` itself and hands this arm the rest, so what it instantiates
/// for its sink holds no frame's walk.
fn group_control<
    F,
    R,
    E,
    Grow: TableGrowth,
    const MAX_PEERS: usize,
    const LENT: bool,
    W: MemberRow,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    params: &MulticastParams,
    datagram: GroupDatagram<&[u8]>,
    on_event: &mut Held<'_, F>,
    on_evict: &mut E,
    stats: &R,
) -> MessageRead
where
    F: EventSink + ?Sized,
    E: FnMut(usize, &mut W::Chains),
    R: MulticastStatsRecorder + ?Sized,
{
    let GroupDatagram { bytes, src, now_ms } = datagram;
    // The Close a session begins with says whose life begins by the JOIN behind it, so the two are one
    // message: apart, a Close that came late would end the life it begins.
    let begun = bytes
        .strip_prefix(&crate::handshake_encode::MULTICAST_FORMER_CLOSE)
        .filter(|join| join.first().map(|h| h & 0x1f) == Some(wire_const::T_MID_JOIN));
    if begun.is_some() {
        stats.transport_message_received();
    }
    let (bytes, whole) = (begun.unwrap_or(bytes), bytes);
    match bytes.first().map(|h| h & 0x1f) {
        Some(wire_const::T_MID_JOIN) => {
            let join = GroupDatagram { bytes, src, now_ms };
            join_arm::<_, _, _, _, MAX_PEERS, _>(
                dispatcher, params, join, whole, on_event, on_evict, stats,
            )
        }
        Some(wire_const::T_MID_KEEP_ALIVE) => {
            stats.transport_message_received();
            // A liveness ping refreshes the sender's lease (robustness if its
            // JOIN beacons are lost).
            dispatcher.get(on_event.hold()).refresh_by_src(src, now_ms);
            MessageRead::unread(MulticastRxNext::Done)
        }
        Some(wire_const::T_MID_CLOSE) => {
            stats.transport_message_received();
            MessageRead::unread(MulticastRxNext::Close)
        }
        _ => MessageRead::unread(MulticastRxNext::Done),
    }
}

/// What a JOIN of another node came to once the table met it, which its observer is told
/// ([`join_arm`]).
struct JoinTold {
    zid: crate::session_zid::SessionZid,
    /// The role the judge admitted it by, which its arrival names.
    whatami: Option<wz_codecs::whatami::WhatAmI>,
    met: crate::multicast_dispatch::JoinMet,
    /// The sender the JOIN shows a loss of.
    lost: Option<u64>,
    #[cfg(wz_group_counts_loss)]
    missed: u32,
    /// Whether the group is to be named every key in full.
    #[cfg(feature = "group-key-form")]
    in_full: bool,
}

/// The JOIN arm of [`group_control`]: `datagram` the JOIN, `whole` the message, which has the
/// Close a session begins with ahead of it where it is longer.
// Out of line, and the JOIN seated by a body that returned (`hear_join`): neither what reads a
// JOIN stands under the records of a frame, nor under what the observer does as it is told one.
#[inline(never)]
fn join_arm<F, R, E, Grow: TableGrowth, const MAX_PEERS: usize, W: MemberRow>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    params: &MulticastParams,
    datagram: GroupDatagram<&[u8]>,
    whole: &[u8],
    on_event: &mut Held<'_, F>,
    on_evict: &mut E,
    stats: &R,
) -> MessageRead
where
    F: EventSink + ?Sized,
    E: FnMut(usize, &mut W::Chains),
    R: MulticastStatsRecorder + ?Sized,
{
    let src = datagram.src;
    let (done, told) = hear_join(
        dispatcher, params, datagram, whole, on_event, on_evict, stats,
    );
    // Read where it lies: taken apart, it would stand in this frame twice.
    let Some(told) = &told else {
        return done;
    };
    let (zid, met) = (told.zid, &told.met);
    #[cfg(feature = "group-key-form")]
    if told.in_full {
        on_event.event(IterationEvent::MulticastKeysInFull);
    }
    #[cfg(wz_group_counts_loss)]
    if told.missed != 0 && matches!(met.outcome, JoinOutcome::Admitted | JoinOutcome::Refreshed) {
        on_event.miss_frames(told.missed);
    }
    let gone = Lapsed {
        lost: met.left,
        duties: met.gone,
    };
    tell_lapsed(on_event, gone);
    tell_duties(on_event, met.taken);
    // R2728 — announce the ARRIVAL: fired only for a JOIN that took a
    // row, the same call site both references announce from
    // (`zenoh/src/net/routing/gateway.rs` @
    // `pub fn new_peer_multicast`, which is where zenoh mints
    // that peer's FACE, and
    // `vendor/zenoh-pico/src/transport/multicast/rx.c` @
    // `_z_connectivity_peer_connected(`). A `Refreshed` beacon must
    // NOT re-announce: a consumer that builds per-peer state on arrival
    // would rebuild it every join interval.
    if let (JoinOutcome::Admitted, Some(whatami)) = (met.outcome, told.whatami) {
        on_event.event(IterationEvent::MulticastPeerArrived(PeerFacts {
            zid,
            addr: src,
            whatami,
        }));
    }
    if let (Some(sender), JoinOutcome::Refreshed) = (told.lost, met.outcome) {
        on_event.miss_answers(Some(zid), sender);
    }
    tell_duties(on_event, met.duties);
    if crate::dropped::DroppedLog::WRITES
        && met.outcome == JoinOutcome::Refused(JoinRefuse::PeerTableFull)
    {
        let so_far = dispatcher.get(on_event.hold()).join_refusals();
        on_event.event(IterationEvent::MulticastPeerRefused { zid, so_far });
    }
    done
}

/// Read the JOIN of `datagram` and have the table meet it: how far the walk steps past it, and what
/// its observer is told, which this tells nothing. `None` for one that does not decode, and for
/// this node's own.
// A JOIN announces its zid; validate (§3.2 rejection rules), then admit / refresh the peer at this
// address. Filter our own zid: a node is not its own peer. The beacon is read once: its body, and
// its QoS SNs and patch level off the extension chain of the same view, and the walk steps past it
// by how far that read reached.
#[inline(never)]
fn hear_join<F, R, E, Grow: TableGrowth, const MAX_PEERS: usize, W: MemberRow>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    params: &MulticastParams,
    datagram: GroupDatagram<&[u8]>,
    whole: &[u8],
    on_event: &Held<'_, F>,
    on_evict: &mut E,
    stats: &R,
) -> (MessageRead, Option<JoinTold>)
where
    F: EventSink + ?Sized,
    E: FnMut(usize, &mut W::Chains),
    R: MulticastStatsRecorder + ?Sized,
{
    let GroupDatagram { bytes, src, now_ms } = datagram;
    let begun = whole.len() != bytes.len();
    let joined = read_join(bytes);
    let done = MessageRead {
        next: MulticastRxNext::Done,
        read: Some(joined.as_ref().and_then(|(_, consumed)| {
            let ahead = whole.len().saturating_sub(bytes.len());
            followed(whole, ahead.saturating_add(*consumed))
        })),
    };
    let read = joined.and_then(|(view, _)| {
        let named = named_body(&view)?;
        Some((view, named))
    });
    let Some((view, (join, zid))) = read else {
        return (done, None);
    };
    #[cfg(not(any(feature = "transport-qos", feature = "reassembly")))]
    let _ = &view;
    // R2848 — counted before the own-zid filter, as upstream counts
    // what its link hands over. Every group link of wz's stacks (host
    // sockets, Zephyr, lwIP, tokio) drops what its own sender sent
    // before it gets here, as upstream's link does, so a JOIN of this
    // node's zid is another node's that took the same zid, or one a
    // sender whose source no address names (a wildcard bind, a
    // program's own transport) sent, and that link received it.
    stats.transport_message_received();
    if zid == params.zid {
        return (done, None);
    }
    // R311y227 — the JOIN `ext_qos` (`None` = a non-qos peer), whose
    // per-priority next-SNs seed each of the peer's conduits. A build
    // without `transport-qos` reads no offer.
    #[cfg(feature = "transport-qos")]
    let qos_next_sns = join_qos(&view);
    #[cfg(not(feature = "transport-qos"))]
    let qos_next_sns = None;
    let judged = judge_join(&join, params, qos_next_sns.is_some());
    let pico = params.join_rule() == GroupJoinRule::Pico;
    // The role the judge admitted it by, which its arrival names.
    let whatami = judged.as_ref().ok().map(|baseline| baseline.whatami);
    let batch_shared = join_batch_shared(&join, params);
    let terms = match judged {
        Ok(baseline) if batch_shared => JoinTerms::Agreed {
            baseline,
            qos_next_sns,
        },
        Ok(_) if pico => JoinTerms::Refused { lets_go: true },
        Ok(baseline) => JoinTerms::OfMember {
            baseline,
            qos_next_sns,
        },
        // Which terms an ALREADY-ADMITTED address can no longer be read by is
        // the rule's (`GroupJoinRule`); what then becomes of it is the group's
        // `known-peer-mismatch`. zenoh-pico reads a member's resolutions and
        // batch size and ignores a Join of another version
        // (`src/transport/multicast/rx.c` @
        // `if (msg->_version != Z_PROTO_VERSION) {` returns before the member
        // is looked at); zenoh reads every term it admitted the member by
        // (`io/zenoh-transport/src/multicast/rx.rs` @
        // `|| join.resolution != peer.resolution`).
        Err(mismatch) => JoinTerms::Refused {
            lets_go: !pico || mismatch == JoinMismatch::Resolution,
        },
    };
    let heard = HeardJoin {
        zid,
        src,
        terms,
        judges_rejoin: !pico,
        begins: false,
        // R2417 — the member's protocol PATCH level, off the SAME beacon: the
        // level is the sole gate on reading its fragment chains under the
        // `0x2 First` / `0x3 Drop` rules, and both references read it from
        // the JOIN that admits the member
        // (`vendor/zenoh-pico/src/transport/multicast/rx.c` @
        // `entry->common._patch = msg->_patch < _Z_CURRENT_PATCH ? msg->_patch : _Z_CURRENT_PATCH;`,
        // `io/zenoh-transport/src/multicast/transport.rs` @
        // `patch: min(PatchType::CURRENT, join.ext_patch),`).
        #[cfg(feature = "reassembly")]
        patch: crate::multicast_join::join_patch(&view),
        life: crate::multicast_join::join_life(&view).map(|said| SaidLife {
            number: said.life,
            changes: said.changes,
        }),
        now_ms,
    };
    // The row that lost it, read before the JOIN moves its numbers.
    let table = dispatcher.get(on_event.hold());
    let lost = (crate::session_tables::MAY_TELL_CUT && table.join_shows_loss(src, &heard.terms))
        .then(|| table.row_of(src).map_or(0, |row| table.sender_at(row)));
    #[cfg(wz_group_counts_loss)]
    let missed = table.frames_missed_by(&heard);
    let hold = on_event.hold();
    // Asked only where a row is grown, and of one type for every sink, so the table's
    // body is one too.
    let room: &mut dyn FnMut() -> bool = &mut || on_event.room_for_member();
    let met = if begun {
        dispatcher
            .exclusive(hold)
            .meet_join_begun(heard, &mut *on_evict, room)
    } else {
        dispatcher
            .exclusive(hold)
            .meet_join_seated(heard, &mut *on_evict, room)
    };
    // Every JOIN says the list, so no frame of a member is read before its own did.
    #[cfg(feature = "group-key-form")]
    let in_full = matches!(met.outcome, JoinOutcome::Admitted | JoinOutcome::Refreshed)
        && dispatcher
            .exclusive(on_event.hold())
            .hear_list(src, crate::multicast_join::join_list(&view));
    let told = JoinTold {
        zid,
        whatami,
        met,
        lost,
        #[cfg(wz_group_counts_loss)]
        missed,
        #[cfg(feature = "group-key-form")]
        in_full,
    };
    (done, Some(told))
}

/// What the walk of a group `Frame` read where its datagram lies came to: the verdict the walk of
/// the datagram goes on with, and, when it stopped before a record the host had no room for,
/// where in the message that record starts.
struct FrameRead {
    next: MulticastRxNext,
    // Read by the walk of a datagram a transport keeps, which a build without reassembly has none of.
    #[cfg(feature = "reassembly")]
    stopped_at: Option<usize>,
    /// Whether the frame came from an address no member holds, so none of its records was read.
    #[cfg(wz_keeps_unmet)]
    unmet: bool,
    /// Where in the message the frame's records ended: the end of its unit, or a transport message
    /// of the same batch that follows its last record, which the walk reads on from.
    end: usize,
}

impl FrameRead {
    /// A frame whose read ends the walk of its datagram with `next`.
    fn ended(next: MulticastRxNext, message: &[u8]) -> Self {
        Self {
            next,
            #[cfg(feature = "reassembly")]
            stopped_at: None,
            #[cfg(wz_keeps_unmet)]
            unmet: false,
            end: message.len(),
        }
    }
}

/// How the walk of one group `Frame` goes: from where an earlier walk stopped in it, whether it
/// may stop before a record.
#[derive(Debug, Clone, Copy)]
struct FrameWalk {
    resume: Option<usize>,
    may_stop: bool,
}

/// The `Frame` arm of [`dispatch_multicast_message`]: the frame's head read where its datagram
/// lies, and a head that does not decode, or whose own extension chain a participant must refuse,
/// ends the walk with nothing of the frame read, as zenoh's decode of a frame refuses it; an
/// admitted head is read on by [`member_frame_in_place`].
fn dispatch_multicast_frame_in_place<
    F,
    R,
    Grow: TableGrowth,
    const MAX_PEERS: usize,
    const LENT: bool,
    W: MemberRow,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    datagram: GroupDatagram<&[u8]>,
    walk: FrameWalk,
    on_event: Held<'_, F>,
    stats: &R,
) -> FrameRead
where
    F: EventSink + ?Sized,
    R: MulticastStatsRecorder + ?Sized,
{
    let rules = dispatcher.get(on_event.hold()).chain_rules();
    match crate::inbound::parse_frame_in_place(rules, datagram.bytes) {
        Some(Ok((head, payload_at))) => member_frame_in_place::<F, R, Grow, MAX_PEERS, LENT, W>(
            dispatcher,
            datagram,
            (head, payload_at),
            walk,
            on_event,
            stats,
        ),
        _ => FrameRead::ended(MulticastRxNext::Done, datagram.bytes),
    }
}

/// A group `Frame` whose head was read and admitted by its own chain (its head, and where its
/// payload starts), for a build that lends a group's records: the frame is read where its datagram
/// lies, admitted by the same per-channel SN gate, and each record of its payload is lent to the
/// observer as [`IterationEvent::InPlace`], preceded by the [`IterationEvent::MulticastSource`]
/// that names the member, a member's declarations scoped by the member where the dispatcher keeps
/// its members apart. The records end at the end of the unit or at a transport message of the same
/// batch (`FrameRead::end`), which the walk reads on from, as a link's walk does.
///
/// `resume` is where in `bytes` the next record starts in a frame an earlier walk stopped in:
/// its head was admitted then, so the SN gate is not asked again, and its records are read on
/// from there. With `may_stop` (a transport that keeps the datagram) the walk ends before a
/// record once `on_event` takes no other (`FrameRead::stopped_at`). A frame whose reliable
/// channel jumped forward is lent as the next one is, its member kept: `reliable-gap-reconnect`
/// reopens a unicast link, and a group has none to reopen.
///
/// A payload that stops decoding ends the walk where it fails, with the records before it
/// already handed over: a multicast peer has no session to tell, so the datagram stays
/// unanswered, which is also what the owned form does with a batch that does not decode
/// (there nothing before the failure has been handed over, because the batch is decoded
/// whole first). A build with `transport-stats` counts each record lent against the member that
/// sent it, by the class read off the record, where the owned form counts each message of the
/// batch it hands over.
fn member_frame_in_place<
    F,
    R,
    Grow: TableGrowth,
    const MAX_PEERS: usize,
    const LENT: bool,
    W: MemberRow,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    datagram: GroupDatagram<&[u8]>,
    (head, payload_at): (
        crate::inbound::FrameHead<crate::inbound::InPlaceExtChain>,
        usize,
    ),
    walk: FrameWalk,
    mut on_event: Held<'_, F>,
    stats: &R,
) -> FrameRead
where
    F: EventSink + ?Sized,
    R: MulticastStatsRecorder + ?Sized,
{
    let GroupDatagram { bytes, src, now_ms } = datagram;
    let FrameWalk { resume, may_stop } = walk;
    let (reliable, sn, priority) = (head.reliable, head.sn, head.priority());
    // The member is looked up once, for its head and for its records.
    let peer_idx = dispatcher.get(on_event.hold()).ear_at(src);
    // A frame read on from where an earlier walk stopped was counted and admitted then.
    if resume.is_none() {
        stats.transport_message_received();
        let head = crate::peer_row::RxHead {
            priority,
            reliable,
            sn,
        };
        let judged = admit_head(dispatcher, peer_idx, head, now_ms, &mut on_event);
        match judged.verdict() {
            Some(crate::sn::RxAdmit::Gap { missing }) => {
                #[cfg(wz_group_counts_loss)]
                on_event.miss_frames(missing);
                #[cfg(not(wz_group_counts_loss))]
                let _ = missing;
                if crate::session_tables::MAY_TELL_CUT && reliable {
                    let table = dispatcher.get(on_event.hold());
                    let member = peer_idx.and_then(|row| table.peer_zid(row)).copied();
                    let sender = peer_idx.map_or(0, |row| table.sender_at(row));
                    on_event.miss_answers(member, sender);
                }
            }
            Some(verdict) if verdict != crate::sn::RxAdmit::Stale => {}
            // A frame the SN gate refused, or of no member, ends the walk with its records unread;
            // the message under way on its channel is as it was.
            _ => {
                #[cfg(wz_group_counts_loss)]
                if dispatcher
                    .get(on_event.hold())
                    .turned_away_head(judged, src, head, 1)
                {
                    on_event.event(IterationEvent::FrameTurnedAway);
                }
                let mut read = FrameRead::ended(MulticastRxNext::Done, bytes);
                if judged == HeadIngest::UnknownPeer {
                    #[cfg(wz_keeps_unmet)]
                    {
                        read.unmet = true;
                    }
                    if crate::session_tables::MAY_TELL_CUT {
                        let rules = dispatcher.get(on_event.hold()).chain_rules();
                        let records = bytes.get(payload_at..).unwrap_or_default();
                        let unread =
                            tell_unmet_answers(&mut on_event, rules, records, sn, priority);
                        read.end = bytes.len().saturating_sub(unread);
                    }
                }
                return read;
            }
        }
    }
    let records_at = resume.unwrap_or(payload_at).min(bytes.len());
    let walked = lend_member_records(
        dispatcher,
        peer_idx,
        bytes.get(records_at..).unwrap_or_default(),
        (reliable, sn, priority),
        may_stop,
        on_event,
        stats,
    );
    let end = match walked {
        Ok((read, _)) => records_at.saturating_add(read),
        Err(_) => bytes.len(),
    };
    FrameRead {
        next: MulticastRxNext::Done,
        // Only a datagram a transport keeps is walked on from where the walk stopped.
        #[cfg(feature = "reassembly")]
        stopped_at: matches!(walked, Ok((_, true))).then_some(end),
        #[cfg(wz_keeps_unmet)]
        unmet: false,
        end,
    }
}

/// Step over the record `rest` begins with, of a frame numbered `sn` at `priority`, shown to `look` by
/// the walk of `on_event`, which is handed none: the record, what lies behind it, and whether the
/// frame's records go on there. `None` where it does not decode by `rules`.
#[cold]
#[inline(never)]
fn show_record<'b, F: EventSink + ?Sized>(
    on_event: &mut Held<'_, F>,
    rules: crate::ext_admit::ChainRules,
    rest: &'b [u8],
    (sn, priority): (u64, crate::qos::Priority),
    look: &dyn Fn(&crate::driver_loop::InPlaceRecord<'_, '_>),
) -> Option<(&'b [u8], &'b [u8], bool)> {
    // One record a walk, whose end says where its bytes do.
    let shown = |record: &crate::driver_loop::InPlaceRecord<'_, '_>| {
        look(record);
        false
    };
    let shown: &crate::driver_loop::Look<'_> = &shown;
    #[cfg(all(feature = "transport-stats", feature = "alloc"))]
    let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
    let mut walk = crate::driver_loop::LentWalk::new(
        rules,
        rest,
        true,
        sn,
        priority,
        false,
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        &mut uncounted,
    )
    .shown_to(&shown);
    let (read, more) = on_event.show(&mut walk).ok()?;
    let (record, behind) = rest.split_at_checked(read)?;
    Some((record, behind, more && !record.is_empty()))
}

/// Tell `on_event` of each reply among `records`, those of a frame from an address no member holds, as of
/// one lost ([`IterationEvent::AnswerUnread`]): its node heard who asked, which would take the end of the
/// members' answers for the end of all there are. Answers how many bytes lie behind the frame's records,
/// of a message that follows it in its datagram.
#[cold]
#[inline(never)]
fn tell_unmet_answers<F: EventSink + ?Sized>(
    on_event: &mut Held<'_, F>,
    rules: crate::ext_admit::ChainRules,
    records: &[u8],
    sn: u64,
    priority: crate::qos::Priority,
) -> usize {
    let mut rest = records;
    while !rest.is_empty() {
        let Some((record, behind, more)) =
            show_record(on_event, rules, rest, (sn, priority), &|_| {})
        else {
            return 0;
        };
        if let Some(answered) = crate::network_message::reply_to(record) {
            on_event.event(IterationEvent::AnswerUnread(answered));
        }
        rest = behind;
        if !more {
            break;
        }
    }
    rest.len()
}

/// Keep what `frame`, one of the reliable channel from an address no member holds, declares in the place
/// `chains` borrow for it: its records' bytes, with where it came from and when, and its number and
/// priority. They are judged by `rules` as they are shown to a look by the walk of `on_event`, which is
/// handed none: the declarations that answer no Interest, where no number is missing ahead of the frame.
/// With one there is no room or no place for, or a frame that does not decode, goes all that was kept
/// of its node. A fragment is followed by its number as a frame of no records.
#[cfg(wz_keeps_unmet)]
#[cold]
#[inline(never)]
fn keep_unmet<X, M: MemberChains<X>, F: EventSink + ?Sized>(
    chains: &mut M,
    on_event: &mut Held<'_, F>,
    rules: crate::ext_admit::ChainRules,
    params: &MulticastParams,
    frame: GroupDatagram<&[u8]>,
    (sn, priority): (u64, crate::qos::Priority),
) {
    let GroupDatagram { bytes, src, now_ms } = frame;
    let ring = crate::sn::mask_from_res(params.seq_num_res);
    let frame = crate::unmet::UnmetFrame::new(
        src,
        now_ms.saturating_add(params.join_interval_ms),
        priority,
        crate::sn::from_wire(sn) & ring,
        on_event.given(),
    );
    let kept = core::cell::Cell::new(false);
    let look = |record: &crate::driver_loop::InPlaceRecord<'_, '_>| {
        use wz_codecs::declare::DeclareViewVariant as V;
        kept.set(record.declare().is_some_and(|declare| {
            let asked = declare.interest_id.as_option().copied();
            !crate::extbound::answers_current_interest(asked)
                && !matches!(declare.body, V::CodecZenohDeclFinal(_))
        }));
    };
    if let Some(mut unmet) = chains.unmet(false) {
        if !unmet.follow(&frame, ring, now_ms) {
            return;
        }
    }
    let mut rest = bytes;
    let whole = loop {
        if rest.is_empty() {
            break true;
        }
        kept.set(false);
        let Some((record, behind, more)) =
            show_record(on_event, rules, rest, (sn, priority), &look)
        else {
            break false;
        };
        // A frame that declares nothing borrows no place.
        if kept.get()
            && !chains
                .unmet(true)
                .is_some_and(|mut unmet| unmet.keep(&frame, record))
        {
            break false;
        }
        if !more {
            break true;
        }
        rest = behind;
    };
    if let Some(mut unmet) = chains.unmet(false).filter(|_| !whole) {
        unmet.let_go(now_ms, Some(&frame));
    }
    chains.settle_unmet();
}

/// Read what `chains` keep of the node at `src`, one whose JOIN was heard: each run of declarations
/// that ends at the number before the one the JOIN says comes next, as its frames came, told `on_event`
/// with when they did ([`EventSink::came_after`]). Nothing where the JOIN made it no member, whose
/// declarations stay for another.
#[cfg(wz_keeps_unmet)]
#[cold]
#[inline(never)]
fn hand_unmet<M, F, R, Grow: TableGrowth, const MAX_PEERS: usize, W: MemberRow>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    chains: &mut M,
    src: SocketAddr,
    now_ms: u64,
    on_event: &mut F,
    stats: &R,
) where
    M: MemberChains<W::Chains>,
    F: EventSink + ?Sized,
    R: MulticastStatsRecorder + ?Sized,
{
    let held = Held::of(&mut *on_event);
    let row = dispatcher.get(held.hold()).row_of(src);
    let (Some(row), Some(mut unmet)) = (row, chains.unmet(false)) else {
        return;
    };
    let sender = dispatcher.get(held.hold()).sender_at(row);
    let life = dispatcher.get(held.hold()).life_of(sender);
    let node = crate::unmet::UnmetFrame::node(src);
    {
        let mut kept = unmet.of(&node, now_ms);
        loop {
            let mut held = Held::of(&mut *on_event);
            let Some((frame, records)) = kept.next() else {
                // The JOIN counted each of those words, which were said ahead of it.
                if let Some(life) = life {
                    dispatcher.get(held.hold()).holds_life(sender, life);
                }
                held.came_after(crate::wire_id::EntityId::MAX);
                break;
            };
            let (sn, priority) = (frame.sn(), frame.priority());
            if dispatcher.get(held.hold()).last_heard(row, priority) != Some(sn) {
                continue;
            }
            if priority == crate::qos::Priority::DEFAULT {
                dispatcher.exclusive(held.hold()).said_ahead(row, now_ms);
            }
            held.came_after(frame.given());
            let place = (true, crate::sn::to_wire(sn), priority);
            // Each was read whole as it was kept.
            let _ = lend_member_records(dispatcher, Some(row), records, place, false, held, stats);
        }
    }
    unmet.let_go(now_ms, Some(&node));
    chains.settle_unmet();
}

/// Lend `records`, the records of a frame the member in row `peer_idx` of the table sent (`None`
/// for an address no member holds), each at the frame's place (`place`: its reliability, SN and
/// band), through what the group keeps of that member (its scope, its declarations, aliases and
/// namespace) and the host's admission gate, as the group's receive lends a frame it admitted.
/// Answers what the walk answers (`EventSink::walk_lent`), which may stop before a
/// record the host takes no further where `may_stop`.
pub(crate) fn lend_member_records<F, R, Grow: TableGrowth, const MAX_PEERS: usize, W: MemberRow>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    peer_idx: Option<usize>,
    records: &[u8],
    place: (bool, u64, crate::qos::Priority),
    may_stop: bool,
    mut on_event: Held<'_, F>,
    stats: &R,
) -> Result<(usize, bool), crate::parse_error::InboundParseError>
where
    F: EventSink + ?Sized,
    R: MulticastStatsRecorder + ?Sized,
{
    let (reliable, sn, priority) = place;
    #[cfg(not(all(feature = "transport-stats", feature = "alloc")))]
    let _ = stats;
    // A member that has not shown whether it holds the session's list is read for that first, ahead
    // of what its records are handed to.
    #[cfg(wz_hears_lists)]
    if let Some(row) = peer_idx.filter(|_| reliable) {
        if dispatcher.get(on_event.hold()).awaits_shown(row) {
            // SAFETY: `on_event` holds the table's lock, and hands nothing out as it shows records
            // (`Held::show`), for as long as the reference is used.
            let table = dispatcher.get(unsafe { crate::group_hold::Hold::assume() });
            if hear_what_shows(table, row, records, place, &mut on_event) {
                on_event.event(IterationEvent::MulticastKeysInFull);
            }
        }
    }
    let member = peer_idx
        .and_then(|row| dispatcher.get(on_event.hold()).peer_zid(row))
        .copied();
    // The name is told with the lock held, as no host dispatches it, so the row is the member's
    // still where the walk is made below.
    if let Some(member) = member {
        on_event.event(IterationEvent::MulticastSource(member));
    }
    #[cfg(all(feature = "transport-stats", feature = "alloc"))]
    let mut counted = |record: &crate::network_message::RecordClass<'_>| {
        if let Some(member) = &member {
            stats.network_record_received(member.as_slice(), record.priority, &record.class);
        }
    };
    let walk = crate::driver_loop::LentWalk::new(
        dispatcher.get(on_event.hold()).chain_rules(),
        records,
        reliable,
        sn,
        priority,
        may_stop,
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        &mut counted,
    );
    #[cfg(all(feature = "alloc", feature = "codec-declare",))]
    let walk = walk.with_member(
        peer_idx.and_then(|row| dispatcher.get(on_event.hold()).member_sender(row, reliable)),
    );
    // SAFETY: the walk holds the sink's lock again after each record one of these is asked of, so
    // it is held as the next is asked, and as they are let go of.
    #[cfg(any(
        feature = "routing-namespace",
        feature = "multicast-declarations",
        feature = "multicast-ingress-gate"
    ))]
    let rows = unsafe { dispatcher.across_records() };
    // The member's declarations are absorbed as it sent them, then its namespace strips each
    // record's key or drops the record, before the record is lent; a key it named through its own
    // alias is carried as its literal.
    #[cfg(feature = "multicast-declarations")]
    let mut ingress = peer_idx.and_then(|row| rows.member_ingress(row));
    #[cfg(feature = "multicast-declarations")]
    let walk = match ingress.as_mut() {
        Some(ingress) => walk.with_admission(ingress),
        None => walk,
    }
    .with_aliases(peer_idx.and_then(|row| rows.member_aliases(row)));
    // The member's namespace strips each record's key, or drops the record, before it is lent.
    #[cfg(all(feature = "routing-namespace", not(feature = "multicast-declarations")))]
    let mut namespace = peer_idx.and_then(|row| rows.namespace_scope(row));
    #[cfg(all(feature = "routing-namespace", not(feature = "multicast-declarations")))]
    let walk = match namespace.as_deref_mut() {
        Some(ingress) => walk.with_admission(ingress),
        None => walk,
    };
    let on_event = on_event.lend();
    // Each record is asked of the host's admission gate before it is handed, after the member's
    // scope.
    #[cfg(feature = "multicast-ingress-gate")]
    let mut gated = crate::multicast_dispatch::GatedSink::new(rows.ingress_gate(), on_event);
    #[cfg(feature = "multicast-ingress-gate")]
    let on_event = &mut gated;
    let mut walk = walk;
    on_event.walk_lent(&mut walk)
}

/// Read `records`, those of a frame at `place` the member in row `row` of `table` sent, for what they
/// show of the list of keys the session names its group's by (`MulticastDispatcher::hear_shown`), as
/// far as they decode. The walk of `on_event` shows them, which is handed none here. Whether the group
/// is to be named every key in full by them.
#[cfg(wz_hears_lists)]
#[cold]
#[inline(never)]
fn hear_what_shows<
    F: EventSink + ?Sized,
    Grow: TableGrowth,
    const MAX_PEERS: usize,
    W: MemberRow,
>(
    table: &MulticastDispatcher<MAX_PEERS, Grow, W>,
    row: usize,
    records: &[u8],
    place: (bool, u64, crate::qos::Priority),
    on_event: &mut Held<'_, F>,
) -> bool {
    let lacks = core::cell::Cell::new(false);
    let look = |record: &crate::driver_loop::InPlaceRecord<'_, '_>| {
        lacks.set(lacks.get() | table.hear_shown(row, record));
        true
    };
    show_records(table.chain_rules(), records, place, &look, |walk| {
        // One that does not decode ends the walk that hands them out too, where it is told.
        let _ = on_event.show(walk);
    });
    lacks.get()
}

/// Show `look` each record of `records`, those of a frame or a rejoined message at `place`, by `walk`,
/// the walk of the sink they are handed to after.
#[cfg(wz_hears_lists)]
pub(crate) fn show_records(
    rules: crate::ext_admit::ChainRules,
    records: &[u8],
    (reliable, sn, priority): (bool, u64, crate::qos::Priority),
    look: &crate::driver_loop::Look<'_>,
    walk: impl FnOnce(&mut crate::driver_loop::LentWalk<'_>),
) {
    #[cfg(feature = "transport-stats")]
    let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
    let mut shown = crate::driver_loop::LentWalk::new(
        rules,
        records,
        reliable,
        sn,
        priority,
        false,
        #[cfg(feature = "transport-stats")]
        &mut uncounted,
    )
    .shown_to(&look);
    walk(&mut shown);
}

/// The reassembly-aware RX dispatch: [`dispatch_multicast_inbound`] PLUS the
/// reassembly-divergent tail, applied with the caller's reassembly Router so
/// Fragment reassembly and the pre-Close peer-chain abort live HERE ONCE
/// instead of being hand-mirrored in each drive loop's match (R311mh — the session-review Finding B: the classify was
/// already SSOT via [`dispatch_multicast_inbound`], but the tail wiring was
/// duplicated byte-for-byte between the AP `multicast_glue` and MCU
/// `multicast_drive` loops). Both reassembly-built loops call THIS; a
/// non-reassembly loop calls the plain [`dispatch_multicast_inbound`] and acts
/// only on [`MulticastRxNext::Close`] (a Fragment is a no-op
/// without a Router). zenoh-pico parity: the Close tail aborts the peer's
/// chains BEFORE `close_by_src`, and a member dropped for a JOIN that changed
/// the group's terms has its chains aborted before its slot is freed, so a
/// recycled slot index can never continue a dead peer's chain.
#[cfg(feature = "reassembly")]
pub fn dispatch_multicast_inbound_reassembling<
    F,
    const MAX_PEERS: usize,
    const SLOTS: usize,
    const CAP: usize,
    S,
    R,
    Grow: TableGrowth,
    W: MemberRow,
    P,
>(
    dispatcher: &mut MulticastDispatcher<MAX_PEERS, Grow, W>,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    params: &MulticastParams,
    datagram: GroupDatagram<&[u8]>,
    on_event: &mut F,
    stats: &R,
) where
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers<Peer = crate::reassembly_dispatch::PeerKey>,
    F: FnMut(IterationEvent<'_, '_>),
    R: MulticastStatsRecorder + ?Sized,
{
    let GroupDatagram { bytes, src, now_ms } = datagram;
    walk_multicast_inbound_reassembling(
        &mut TableRef::of(dispatcher),
        reasm,
        params,
        GroupDatagram { bytes, src, now_ms },
        #[cfg(feature = "alloc")]
        None,
        on_event,
        stats,
    )
}

/// [`dispatch_multicast_inbound_reassembling`] over a datagram that can be
/// SHARED, as [`dispatch_multicast_inbound_in`] is to the plain entry point: a
/// data frame's payload and the messages decoded out of it are ranges of `unit`.
/// A completed reassembly chain is still a borrowed slot of the reassembler and
/// is copied once into a buffer of its own, as it is on the unicast path.
#[cfg(all(feature = "reassembly", feature = "alloc"))]
pub fn dispatch_multicast_inbound_reassembling_in<
    F,
    const MAX_PEERS: usize,
    const SLOTS: usize,
    const CAP: usize,
    S,
    R,
    Grow: TableGrowth,
    W: MemberRow,
    P,
>(
    dispatcher: &mut MulticastDispatcher<MAX_PEERS, Grow, W>,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    params: &MulticastParams,
    datagram: GroupDatagram<&RxBytes>,
    on_event: &mut F,
    stats: &R,
) where
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers<Peer = crate::reassembly_dispatch::PeerKey>,
    F: FnMut(IterationEvent<'_, '_>),
    R: MulticastStatsRecorder + ?Sized,
{
    let GroupDatagram {
        bytes: unit,
        src,
        now_ms,
    } = datagram;
    walk_multicast_inbound_reassembling(
        &mut TableRef::of(dispatcher),
        reasm,
        params,
        GroupDatagram {
            bytes: unit.as_slice(),
            src,
            now_ms,
        },
        Some(unit),
        on_event,
        stats,
    )
}

/// The walk behind [`dispatch_multicast_inbound_reassembling`] and its `_in` twin: the
/// datagram's batch, un-wrapped first when the group compresses, as
/// [`walk_multicast_inbound`] does, then walked ([`walk_multicast_batch_reassembling`]).
#[cfg(feature = "reassembly")]
fn walk_multicast_inbound_reassembling<
    F,
    const MAX_PEERS: usize,
    const SLOTS: usize,
    const CAP: usize,
    S,
    R,
    Grow: TableGrowth,
    W: MemberRow,
    P,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    params: &MulticastParams,
    datagram: GroupDatagram<&[u8]>,
    #[cfg(feature = "alloc")] origin: Option<&RxBytes>,
    on_event: &mut F,
    stats: &R,
) where
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers<Peer = crate::reassembly_dispatch::PeerKey>,
    F: EventSink + ?Sized,
    R: MulticastStatsRecorder + ?Sized,
{
    let GroupDatagram { bytes, src, now_ms } = datagram;
    #[cfg(feature = "transport-compression")]
    if params.compression {
        let Some(batch) = unwrap_batch(params, bytes) else {
            return;
        };
        return walk_multicast_batch_reassembling(
            dispatcher,
            reasm,
            params,
            GroupDatagram {
                bytes: &batch,
                src,
                now_ms,
            },
            #[cfg(feature = "alloc")]
            None,
            on_event,
            stats,
        );
    }
    walk_multicast_batch_reassembling(
        dispatcher,
        reasm,
        params,
        GroupDatagram { bytes, src, now_ms },
        #[cfg(feature = "alloc")]
        origin,
        on_event,
        stats,
    )
}

/// The walk over one batch, with the reassembly tail run per message.
#[cfg(feature = "reassembly")]
fn walk_multicast_batch_reassembling<
    F,
    const MAX_PEERS: usize,
    const SLOTS: usize,
    const CAP: usize,
    S,
    R,
    Grow: TableGrowth,
    W: MemberRow,
    P,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    params: &MulticastParams,
    datagram: GroupDatagram<&[u8]>,
    #[cfg(feature = "alloc")] origin: Option<&RxBytes>,
    on_event: &mut F,
    stats: &R,
) where
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers<Peer = crate::reassembly_dispatch::PeerKey>,
    F: EventSink + ?Sized,
    R: MulticastStatsRecorder + ?Sized,
{
    let GroupDatagram { bytes, src, now_ms } = datagram;
    // R311y633 (§17.6) — the SAME walk as the plain entry point, but the tail
    // has to run per MESSAGE: the `Fragment` arm re-parses the bytes it was
    // handed, and parsing from the front of the DATAGRAM would read the message
    // at offset zero instead of the one that produced the verdict.
    let mut pos = 0usize;
    loop {
        let msg = bytes.get(pos..).unwrap_or_default();
        #[cfg(feature = "alloc")]
        let msg_unit = origin.and_then(|unit| unit.subslice(pos..bytes.len()));
        // A member the message drops takes its chains with it, aborted before
        // its slot index can be issued again, as the Close arm below does.
        let read = dispatch_multicast_message::<_, _, _, _, MAX_PEERS, WHOLE_WALK_LENDS, _>(
            dispatcher,
            params,
            GroupDatagram {
                bytes: msg,
                src,
                now_ms,
            },
            #[cfg(feature = "alloc")]
            msg_unit.as_ref(),
            Held::of(on_event),
            &mut chains_let_go(reasm),
            stats,
        );
        match read.next {
            MulticastRxNext::Done => match read.step(msg) {
                Some(consumed) => {
                    pos = pos.saturating_add(consumed);
                    continue;
                }
                None => return,
            },
            // Every other verdict is terminal for this unit: a Frame or a Fragment ate
            // the remainder, and a Close ended the peer that the bytes behind it
            // would otherwise re-admit.
            other => {
                reassembling_tail::<_, MAX_PEERS, _, _, _, WHOLE_WALK_LENDS, _>(
                    dispatcher,
                    reasm,
                    GroupDatagram {
                        bytes: msg,
                        src,
                        now_ms,
                    },
                    other,
                    on_event,
                    stats,
                );
                return;
            }
        }
    }
}

/// The reassembly-divergent tail of one message whose verdict is not
/// [`MulticastRxNext::Done`] on the walk of a whole datagram, in the form of the walk that reached
/// it (`LENT`): a fragment is staged and its completed chain handed over lent or owned. The
/// walk of a datagram a transport keeps ([`dispatch_multicast_inbound_kept`]) reads each verdict by
/// its own arm and calls the step it needs, so a frame's arm there carries no fragment's staging.
#[cfg(feature = "reassembly")]
fn reassembling_tail<
    F,
    const MAX_PEERS: usize,
    M: MemberChains<W::Chains>,
    R,
    Grow: TableGrowth,
    const LENT: bool,
    W: MemberRow,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    reasm: &mut M,
    datagram: GroupDatagram<&[u8]>,
    next: MulticastRxNext,
    on_event: &mut F,
    stats: &R,
) where
    F: EventSink + ?Sized,
    R: MulticastStatsRecorder + ?Sized,
{
    let GroupDatagram {
        bytes: msg,
        src,
        now_ms,
    } = datagram;
    let mut on_event = Held::of(on_event);
    match next {
        MulticastRxNext::Done => {}
        MulticastRxNext::Fragment => {
            // A walk that lends stages the fragment from where its datagram lies and lends the
            // records of a completed chain; one whose own chain a participant must refuse reads as
            // refused and is dropped whole, as zenoh's decode of a fragment refuses it.
            if LENT {
                let rules = dispatcher.get(on_event.hold()).chain_rules();
                if let Some(Ok(fragment)) = crate::inbound::parse_fragment_in_place(rules, msg) {
                    stage_member_fragment::<_, MAX_PEERS, _, _, _, _>(
                        dispatcher,
                        reasm,
                        GroupDatagram {
                            bytes: msg,
                            src,
                            now_ms,
                        },
                        fragment,
                        on_event,
                        stats,
                    );
                }
            }
        }
        MulticastRxNext::Close => member_closed::<F, MAX_PEERS, M, Grow, LENT, W>(
            dispatcher,
            reasm,
            (src, now_ms),
            &mut on_event,
        ),
    }
}

/// What the member table is handed to let go of the chains of a member that leaves. A closure is of
/// its function's types, so one written in a walk would make the table's bodies anew for each sink a
/// walk is made for; this one is of the chains alone.
#[cfg(feature = "reassembly")]
fn chains_let_go<X, M: MemberChains<X>>(chains: &mut M) -> impl FnMut(usize, &mut X) + '_ {
    |member, row| chains.let_go(member, row)
}

/// The member at `src` announced its departure (a `Close`): its chains in progress die with it
/// before its row can be issued again (pico's per-entry dbufs), it is let go of, its departure is
/// handed out. R311y784 — an announced departure is told apart from the sweep's inferred one at
/// the observer: a member saying it leaves and one that stopped answering are different facts.
#[cfg(feature = "reassembly")]
fn member_closed<
    F,
    const MAX_PEERS: usize,
    M: MemberChains<W::Chains>,
    Grow: TableGrowth,
    const LENT: bool,
    W: MemberRow,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    reasm: &mut M,
    (src, now_ms): (SocketAddr, u64),
    on_event: &mut Held<'_, F>,
) where
    F: EventSink + ?Sized,
{
    let closed = dispatcher.exclusive(on_event.hold()).drop_by_src(
        src,
        MulticastPeerLostReason::Closed,
        now_ms,
        chains_let_go(reasm),
    );
    if let Some(closed) = closed {
        tell_lapsed(on_event, closed);
    }
}

/// A member's `Fragment` whose head was read and admitted by its own chain (its head, and where
/// its payload starts), staged from where its datagram lies into the member's chains and the
/// records of a chain it completes lent (`ingest_multicast_fragment_in_place`). A fragment whose
/// reliable channel jumped forward is staged as the next one is, its member kept.
#[cfg(feature = "reassembly")]
fn stage_member_fragment<
    F,
    const MAX_PEERS: usize,
    M: MemberChains<W::Chains>,
    R,
    Grow: TableGrowth,
    W: MemberRow,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    reasm: &mut M,
    datagram: GroupDatagram<&[u8]>,
    (head, payload_at): (
        crate::inbound::FragmentHead<crate::inbound::InPlaceExtChain>,
        usize,
    ),
    on_event: Held<'_, F>,
    stats: &R,
) where
    F: EventSink + ?Sized,
    R: MulticastStatsRecorder + ?Sized,
{
    let GroupDatagram {
        bytes: msg,
        src,
        now_ms,
    } = datagram;
    // A walk that lends counts a record of a chain only where the counters are kept.
    #[cfg(not(all(feature = "transport-stats", feature = "alloc")))]
    let _ = stats;
    ingest_multicast_fragment_in_place(
        dispatcher,
        reasm,
        crate::multicast_dispatch::GroupFragment {
            src,
            reliable: head.reliable,
            sn: head.sn,
            more: head.more,
            priority: head.priority(),
            markers: head.markers(),
            payload: msg.get(payload_at..).unwrap_or_default(),
        },
        now_ms,
        on_event,
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        &mut |zid: &[u8], record: &crate::network_message::RecordClass<'_>| {
            stats.network_record_received(zid, record.priority, &record.class)
        },
    );
}

/// One datagram a group's link received: its bytes (a slice of them, or the buffer the link
/// lends), the member it came from, and when.
#[derive(Debug, Clone, Copy)]
pub struct GroupDatagram<B> {
    /// The datagram's bytes.
    pub bytes: B,
    /// The member that sent it.
    pub src: SocketAddr,
    /// When it was received, on the session's clock.
    pub now_ms: u64,
}

/// How the walk of a datagram its transport keeps goes on ([`dispatch_multicast_inbound_kept`]):
/// from where an earlier walk stopped, if it did, and whether it may stop before a record the host
/// has no room for.
#[cfg(feature = "reassembly")]
#[derive(Debug, Clone, Copy)]
pub struct GroupWalk {
    /// Where an earlier walk of the same datagram stopped, `None` for its first.
    pub resume: Option<GroupResume>,
    /// Whether the walk may stop before a record, which a transport that keeps the datagram
    /// allows.
    pub may_stop: bool,
}

/// Where the walk of a group's datagram the transport keeps stopped because the host had no room
/// for another record ([`dispatch_multicast_inbound_kept`]): the message it stopped before or in,
/// and, inside a `Frame`, the record it stopped before. The next walk of the same datagram goes on
/// from there.
#[cfg(feature = "reassembly")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroupResume {
    /// Where in the datagram the message starts.
    message: usize,
    /// Where in that message the next record of its `Frame` starts, when the walk stopped
    /// inside one.
    record: Option<usize>,
}

/// [`dispatch_multicast_inbound_reassembling`] over a datagram its transport may keep: where the
/// group's records are lent (a build with no allocator, and a heap build whose every record is
/// lent, whether or not it keeps the counters of `transport-stats`, which count each record
/// lent), the datagram is read where it lies from `resume`, as the unicast receive reads a
/// datagram its link keeps, and with `may_stop` the walk ends before a message, or before a
/// record of a `Frame`, once `on_event` takes no other ([`EventSink::takes_another`], asked after
/// a message or a record was handed): the answer is where it stopped, for the transport to keep
/// the datagram and the next walk to go on from. Nothing of the datagram is copied to wait. A
/// `Frame`'s head is admitted by the SN gate once, when its walk begins.
///
/// A build that decodes a group's batch owned (one that strips a namespace, resolves a member's
/// aliases or gates what a member sends) reads the datagram whole, as
/// [`dispatch_multicast_inbound_reassembling`] does, and never stops. A group that compresses its
/// batches has the batch read whole too, lent from the buffer the decompression wrote.
#[cfg(feature = "reassembly")]
pub fn dispatch_multicast_inbound_kept<
    const MAX_PEERS: usize,
    const SLOTS: usize,
    const CAP: usize,
    S,
    F,
    R,
    Grow: TableGrowth,
    W: MemberRow,
    P,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    params: &MulticastParams,
    datagram: GroupDatagram<&[u8]>,
    walk: GroupWalk,
    on_event: &mut F,
    stats: &R,
) -> Option<GroupResume>
where
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers<Peer = crate::reassembly_dispatch::PeerKey>,
    F: crate::driver_loop::EventSink + ?Sized,
    R: MulticastStatsRecorder + ?Sized,
{
    walk_group_kept(dispatcher, reasm, params, datagram, walk, on_event, stats)
}

/// [`dispatch_multicast_inbound_kept`] with the members' fragments rejoined in `chains`, the
/// face's Router or the members' own buffers (`MemberChains`).
#[cfg(feature = "reassembly")]
pub(crate) fn walk_group_kept<
    const MAX_PEERS: usize,
    M: MemberChains<W::Chains>,
    F,
    R,
    Grow: TableGrowth,
    W: MemberRow,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    reasm: &mut M,
    params: &MulticastParams,
    datagram: GroupDatagram<&[u8]>,
    walk: GroupWalk,
    on_event: &mut F,
    stats: &R,
) -> Option<GroupResume>
where
    F: crate::driver_loop::EventSink + ?Sized,
    R: MulticastStatsRecorder + ?Sized,
{
    let GroupDatagram { bytes, src, now_ms } = datagram;
    let GroupWalk { resume, may_stop } = walk;
    {
        // The batch of a group that compresses is the buffer it was decompressed into, which no
        // transport keeps: it is walked whole, and lent as a kept datagram is.
        #[cfg(feature = "transport-compression")]
        if params.compression {
            let batch = unwrap_batch(params, bytes)?;
            return walk_kept(
                dispatcher,
                reasm,
                params,
                GroupDatagram {
                    bytes: &batch,
                    src,
                    now_ms,
                },
                GroupWalk {
                    resume: None,
                    may_stop: false,
                },
                on_event,
                stats,
            );
        }
        walk_kept(
            dispatcher,
            reasm,
            params,
            GroupDatagram { bytes, src, now_ms },
            GroupWalk { resume, may_stop },
            on_event,
            stats,
        )
    }
}

/// The walk behind [`dispatch_multicast_inbound_kept`], which lends a group's records: the walk of
/// a link's datagram (`unit_walk::walk_units`) with each message's head read by a link's reader
/// (`unit_walk::read_head`), whose `Frame` and `Fragment` arms read the member at `src` and
/// whose control arm is the group's (a JOIN, a KeepAlive, a Close). A head refused whole ends the
/// walk: a member has no session to tell.
#[cfg(feature = "reassembly")]
fn walk_kept<const MAX_PEERS: usize, M: MemberChains<W::Chains>, F, R, Grow, W: MemberRow>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    reasm: &mut M,
    params: &MulticastParams,
    datagram: GroupDatagram<&[u8]>,
    walk: GroupWalk,
    on_event: &mut F,
    stats: &R,
) -> Option<GroupResume>
where
    F: crate::driver_loop::EventSink + ?Sized,
    R: MulticastStatsRecorder + ?Sized,
    Grow: TableGrowth,
{
    let GroupDatagram { bytes, src, now_ms } = datagram;
    let GroupWalk { resume, may_stop } = walk;
    let from = resume.map(|resume| (resume.message, resume.record));
    let read = |msg: &[u8], record: Option<usize>, on_event: &mut F| {
        use crate::unit_walk::Head;
        let message = GroupDatagram {
            bytes: msg,
            src,
            now_ms,
        };
        // Held once a message of the datagram: the records of the one before let the lock go.
        let mut held = Held::of(&mut *on_event);
        let rules = dispatcher.get(held.hold()).chain_rules();
        let used = match crate::unit_walk::read_head(rules, msg) {
            Head::Frame(head, payload_at) => {
                #[cfg(wz_keeps_unmet)]
                let (reliable, sn, priority) = (head.reliable, head.sn, head.priority());
                let read = member_frame_in_place::<_, _, _, MAX_PEERS, true, _>(
                    dispatcher,
                    message,
                    (head, payload_at),
                    FrameWalk {
                        resume: record,
                        may_stop,
                    },
                    held,
                    stats,
                );
                if let Some(stopped) = read.stopped_at {
                    return ((), stopped, true);
                }
                #[cfg(wz_keeps_unmet)]
                if read.unmet && reliable {
                    keep_unmet::<W::Chains, M, F>(
                        reasm,
                        &mut Held::of(&mut *on_event),
                        rules,
                        params,
                        GroupDatagram {
                            bytes: msg.get(payload_at..).unwrap_or_default(),
                            ..message
                        },
                        (sn, priority),
                    );
                }
                match read.next {
                    MulticastRxNext::Done => read.end,
                    MulticastRxNext::Close | MulticastRxNext::Fragment => msg.len(),
                }
            }
            Head::Fragment(head, payload_at) => {
                stats.transport_message_received();
                // Nothing of it is kept, and what was kept of its node still runs up to its number.
                #[cfg(wz_keeps_unmet)]
                if head.reliable && reasm.unmet(false).is_some() {
                    keep_unmet::<W::Chains, M, F>(
                        reasm,
                        &mut held,
                        rules,
                        params,
                        GroupDatagram {
                            bytes: &[],
                            ..message
                        },
                        (head.sn, head.priority()),
                    );
                }
                stage_member_fragment::<_, MAX_PEERS, _, _, _, _>(
                    dispatcher,
                    reasm,
                    message,
                    (head, payload_at),
                    held,
                    stats,
                );
                msg.len()
            }
            Head::Control => {
                // A member the message drops takes its chains with it, as in the walk of a
                // whole datagram; a Close ends the walk with its member gone.
                let read = group_control::<_, _, _, _, MAX_PEERS, true, _>(
                    dispatcher,
                    params,
                    message,
                    &mut held,
                    &mut chains_let_go(reasm),
                    stats,
                );
                match read.next {
                    MulticastRxNext::Close => {
                        member_closed::<_, MAX_PEERS, _, _, true, _>(
                            dispatcher,
                            reasm,
                            (src, now_ms),
                            &mut held,
                        );
                        msg.len()
                    }
                    _ => {
                        #[cfg(wz_keeps_unmet)]
                        if reasm.unmet(false).is_some() {
                            hand_unmet(dispatcher, reasm, src, now_ms, on_event, stats);
                        }
                        read.step(msg).unwrap_or(msg.len())
                    }
                }
            }
            // A group member has no session to end its batch by: the reason and the decode's
            // error are told to no one.
            Head::Refused(_why, _error) => msg.len(),
            // Only a link's receive reads a unit as a lean batch.
            #[cfg(all(feature = "transport-lowlatency", feature = "session-unicast"))]
            Head::Lean => msg.len(),
        };
        ((), used, false)
    };
    let (_, stop) = crate::unit_walk::walk_units(bytes, from, may_stop, on_event, read);
    stop.map(|(message, record, _)| GroupResume { message, record })
}

/// The reassembly-aware multicast sweep tick: reclaim stalled reassembly chains
/// past their deadline (surfacing the timed-out count as an
/// [`IterationEvent::ReassemblyTimeout`]) THEN evict leased-out peers, aborting
/// each evicted slot's chains before its index recycles. The reassembly twin of
/// the bare [`MulticastDispatcher::sweep`] — R311mh extracts it so the AP
/// `multicast_glue` and MCU `multicast_drive` loops stop hand-mirroring the
/// identical `sweep_reporting` + `sweep_with(abort_peer_chains)` pair. A
/// non-reassembly loop calls [`sweep_multicast_members`] instead.
#[cfg(feature = "reassembly")]
pub fn sweep_multicast_reassembling<
    F,
    const MAX_PEERS: usize,
    const SLOTS: usize,
    const CAP: usize,
    S,
    Grow: TableGrowth,
    W: MemberRow,
    P,
>(
    dispatcher: &mut MulticastDispatcher<MAX_PEERS, Grow, W>,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    now_ms: u64,
    on_event: &mut F,
) where
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers<Peer = crate::reassembly_dispatch::PeerKey>,
    F: FnMut(IterationEvent<'_, '_>),
{
    sweep_reassembling::<F, MAX_PEERS, _, Grow, WHOLE_WALK_LENDS, W>(
        &mut TableRef::of(dispatcher),
        reasm,
        now_ms,
        &mut Held::of(on_event),
    );
}

/// [`sweep_multicast_reassembling`] for a group whose datagrams its transport may keep, read by
/// `dispatch_multicast_inbound_kept`.
#[cfg(feature = "reassembly")]
pub fn sweep_multicast_kept<
    F,
    const MAX_PEERS: usize,
    const SLOTS: usize,
    const CAP: usize,
    S,
    Grow: TableGrowth,
    W: MemberRow,
    P,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    now_ms: u64,
    on_event: &mut F,
) where
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers<Peer = crate::reassembly_dispatch::PeerKey>,
    F: FnMut(IterationEvent<'_, '_>),
{
    sweep_group_kept(dispatcher, reasm, now_ms, &mut Held::of(on_event));
}

/// [`sweep_multicast_kept`] with the members' fragments rejoined in `chains`, the face's Router
/// or the members' own buffers (`MemberChains`).
#[cfg(feature = "reassembly")]
pub(crate) fn sweep_group_kept<
    F,
    const MAX_PEERS: usize,
    M: MemberChains<W::Chains>,
    Grow: TableGrowth,
    W: MemberRow,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    chains: &mut M,
    now_ms: u64,
    on_event: &mut Held<'_, F>,
) where
    F: EventSink + ?Sized,
{
    sweep_reassembling::<F, MAX_PEERS, M, Grow, true, W>(dispatcher, chains, now_ms, on_event);
}

/// The member at `src` said it leaves (a `Close`), in a host that keeps no chains of its
/// members: it is let go of, and `on_event` is told of its departure and of what its node has its
/// lines do, as a reassembling walk tells them.
pub fn close_multicast_member<F, const MAX_PEERS: usize, Grow: TableGrowth, W: MemberRow>(
    dispatcher: &mut MulticastDispatcher<MAX_PEERS, Grow, W>,
    src: SocketAddr,
    now_ms: u64,
    on_event: &mut F,
) where
    F: FnMut(IterationEvent<'_, '_>),
{
    if let Some(closed) = dispatcher.close_by_src(src, now_ms) {
        tell_lapsed(&mut Held::of(on_event), closed);
    }
}

/// [`sweep_multicast_reassembling`] for a host that keeps no chains of its members: each one
/// whose lease lapsed at `now_ms` is let go of, and told as [`close_multicast_member`] tells one.
pub fn sweep_multicast_members<F, const MAX_PEERS: usize, Grow: TableGrowth, W: MemberRow>(
    dispatcher: &mut MulticastDispatcher<MAX_PEERS, Grow, W>,
    now_ms: u64,
    on_event: &mut F,
) where
    F: FnMut(IterationEvent<'_, '_>),
{
    let on_event = &mut Held::of(on_event);
    dispatcher.sweep_with(now_ms, |_| {}, |lapsed| tell_lapsed(on_event, lapsed));
}

/// The sweep behind [`sweep_multicast_reassembling`] and `sweep_multicast_kept`.
#[cfg(feature = "reassembly")]
fn sweep_reassembling<
    F,
    const MAX_PEERS: usize,
    M: MemberChains<W::Chains>,
    Grow: TableGrowth,
    const LENT: bool,
    W: MemberRow,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    reasm: &mut M,
    now_ms: u64,
    on_event: &mut Held<'_, F>,
) where
    F: EventSink + ?Sized,
{
    reasm.sweep_deadlines(now_ms, &mut |event: IterationEvent<'_, '_>| {
        on_event.event(event)
    });
    // The two observers serve two different consumers and both are used here:
    // the slot INDEX aborts this node's own chains (private bookkeeping), the
    // DEPARTURE tells the application which peer went quiet. They are separate
    // so the chain abort is the Router's own, whatever the peer machine hands up.
    // Each expired member is let go of, and only then its departure handed out; the one walk
    // leaves the table holding the first lapse of those left.
    let mut walk = LapseWalk::new();
    while let Some(lapsed) =
        dispatcher
            .exclusive(on_event.hold())
            .sweep_one(now_ms, &mut walk, &mut |at, chains| {
                reasm.let_go(at, chains)
            })
    {
        tell_lapsed(on_event, lapsed);
    }
}

// What these read is each record a group datagram lends.
#[cfg(all(
    test,
    feature = "session-multicast",
    feature = "codec-join",
    feature = "alloc",
))]
mod batch_walk_tests {
    use super::*;
    use crate::multicast_dispatch::MulticastConfig;
    use crate::multicast_join::encode_join;
    use crate::multicast_peer_lost::MulticastPeerLostReason;
    use crate::sn::{self, MulticastTxConduits};
    use alloc::vec::Vec;
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};
    use wz_codecs::whatami::WhatAmI;

    const PEER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 7447);

    fn params(zid: &[u8]) -> MulticastParams {
        MulticastParams {
            whatami: WhatAmI::Peer,
            zid: crate::session_zid::SessionZid::new(zid)
                .expect("a 1 to 16 byte zid, not all zero"),
            lease_ms: 5_000,
            join_interval_ms: 1,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
            tx_queue: crate::session_init_params::TxQueueConf::of_snapshot(
                &crate::policy::SessionPolicy::defaults(),
                &crate::limits::SessionLimits::BUILD,
            ),
            link_rx: crate::session_init_params::LinkRxConf::default(),
            max_sessions: None,
            policy: crate::policy::SessionPolicy::defaults(),
            limits: crate::limits::SessionLimits::BUILD,
        }
    }

    /// A peer's beacon, through the REAL encoder so the fixture cannot drift
    /// from what wz emits on the wire.
    fn peer_join(zid: &[u8]) -> Vec<u8> {
        let p = params(zid);
        encode_join(
            &p,
            &MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res)),
        )
    }

    /// One `T_MID_FRAME` at sn 0 carrying no network records — enough to be
    /// FANNED, which is the thing the walk either reaches or does not.
    fn frame_sn0() -> Vec<u8> {
        alloc::vec![
            wire_const::T_MID_FRAME | wz_codecs::wire_const::FLAG_T_FRAME_R,
            0x00,
        ]
    }

    fn running<const N: usize>() -> MulticastDispatcher<N> {
        let mut d = MulticastDispatcher::<N>::new(MulticastConfig::new(5_000));
        // A dispatcher alone holds no link: the open it is asked for is the
        // test's to answer, and there is nothing to bind.
        assert!(d.create().open());
        assert!(!d.notify_link_ready().release());
        d
    }

    /// The bytes of one of a member's buffers. A build that keeps its sequences in place
    /// (`bounded-heapless`) holds a pair of buffers for each priority of each member in the table
    /// itself, so a longer one overflows the stack of the thread that builds the table by value.
    #[cfg(feature = "reassembly")]
    const OWN_BYTES: usize = 256;

    /// The buffers of one member of the group ([`OwnTable`]), heap ones.
    #[cfg(feature = "reassembly")]
    type OwnBufs = crate::face_rejoin::PeerRejoin<crate::chain_staging::HeapChain<OWN_BYTES>>;

    /// A group's table whose rows hold their members' buffers.
    #[cfg(feature = "reassembly")]
    type OwnTable = MulticastDispatcher<
        4,
        crate::table_growth::FixedTable,
        crate::member_row::RowWithChains<core::cell::Cell<u64>, OwnBufs>,
    >;

    /// What the members of an [`OwnTable`] claim their buffers of: four at most.
    #[cfg(feature = "reassembly")]
    type OwnChains = crate::face_rejoin::MemberRejoin<
        4,
        OWN_BYTES,
        crate::chain_staging::HeapStaging<4, OWN_BYTES>,
    >;

    /// A running group whose rows hold their members' buffers, and what those are claimed of.
    #[cfg(feature = "reassembly")]
    fn running_own() -> (OwnTable, OwnChains) {
        let mut d = OwnTable::new(MulticastConfig::new(5_000));
        assert!(d.create().open());
        assert!(!d.notify_link_ready().release());
        let staging = crate::chain_staging::BuildsOwnStorage::new();
        (d, OwnChains::new(staging))
    }

    /// Whether row `row` of `d` holds a buffer of the reliable channel of the default priority.
    #[cfg(feature = "reassembly")]
    fn holds_reliable(d: &mut OwnTable, row: usize) -> bool {
        d.member_chains_mut(row)
            .is_some_and(|bufs| bufs.holds(true, crate::qos::Priority::DEFAULT))
    }

    /// How many buffers the members of `chains`'s group may still claim.
    #[cfg(feature = "reassembly")]
    fn claims_left(chains: &OwnChains) -> usize {
        crate::chain_staging::ChainStaging::available(chains.staging())
    }

    /// R311y633 (§17.6) — a multicast datagram carrying a JOIN AND a data
    /// frame delivers BOTH.
    ///
    /// # Why this shape
    ///
    /// It is the batch this path exists to receive: zenoh's multicast rx is
    /// where the `while !batch.is_empty()` loop lives
    /// (`zenoh-transport-1.5.0/src/multicast/rx.rs:287`), and its transmission
    /// pipeline holds a batch open by default rather than flushing per message
    /// (`common/pipeline.rs:318`). A beacon and a publish leaving together is
    /// therefore ordinary, and before this round the frame behind the beacon
    /// was dropped without a trace — the peer was admitted and its data was
    /// not.
    ///
    /// The JOIN must come FIRST for the frame to be admitted at all (the SN
    /// gate has no conduit for an unknown peer), which is also why the two
    /// halves cannot be checked separately: the frame's delivery PROVES the
    /// walk continued past a message that had already been fully handled.
    #[test]
    fn a_multicast_datagram_carrying_a_join_and_a_frame_delivers_both() {
        let mut d = running::<4>();
        let local = params(&[0x11; 4]);
        let mut unit = peer_join(&[0x22; 4]);
        unit.extend_from_slice(&frame_sn0());

        let mut polls = 0usize;
        let next = dispatch_multicast_inbound(
            &mut d,
            &local,
            &unit,
            PEER,
            1_000,
            &mut |event| {
                if matches!(event, IterationEvent::Poll(_)) {
                    polls += 1;
                }
            },
            &(),
        );

        assert!(
            matches!(next, MulticastRxNext::Done),
            "both messages were handled here; got {next:?}"
        );
        assert!(
            d.peer_index_by_src(PEER).is_some(),
            "the JOIN at the front admitted the peer"
        );
        assert_eq!(
            polls, 1,
            "the frame BEHIND the beacon must be fanned: a walk that stopped \
             at the JOIN reports zero"
        );
    }

    /// The walk steps past a JOIN by the read that admitted its member, and no other reader is
    /// asked how far a JOIN reaches: `multicast_message_len` answers none for one, so a walk that
    /// read the beacon again to step past it would end there. Two beacons and a frame in one
    /// datagram admit the member and fan the frame. Turned red by a JOIN arm that hands the walk
    /// no extent (`MessageRead::read`), or by a second reader of a JOIN's extent.
    #[test]
    fn a_join_is_stepped_past_by_the_read_that_admitted_its_member() {
        let beacon = peer_join(&[0x22; 4]);
        let mut unit = beacon.clone();
        unit.extend_from_slice(&frame_sn0());
        assert_eq!(
            multicast_message_len(&unit),
            None,
            "a JOIN's extent is its dispatch's read alone"
        );

        let mut d = running::<4>();
        let local = params(&[0x11; 4]);
        let mut unit = beacon.clone();
        unit.extend_from_slice(&beacon);
        unit.extend_from_slice(&frame_sn0());
        let mut polls = 0usize;
        let next = dispatch_multicast_inbound(
            &mut d,
            &local,
            &unit,
            PEER,
            1_000,
            &mut |event| {
                if matches!(event, IterationEvent::Poll(_)) {
                    polls += 1;
                }
            },
            &(),
        );
        assert!(matches!(next, MulticastRxNext::Done), "got {next:?}");
        assert!(
            d.peer_index_by_src(PEER).is_some(),
            "the beacons admitted the member"
        );
        assert_eq!(polls, 1, "the frame behind both beacons is fanned");
    }

    /// A compressing group's datagram is a batch: read through its `BatchHeader`, and
    /// decompressed when the header says so, before the walk. A beacon that leaves with a frame in
    /// one datagram delivers both, as in a plain group; the beacon of a compressing member, as
    /// `encode_join` writes it, admits that member on its own; and a datagram a plain member sent
    /// (no header in front) is dropped and admits nobody.
    #[cfg(feature = "transport-compression")]
    #[test]
    fn a_compressing_group_reads_its_datagrams_as_batches() {
        let local = MulticastParams {
            compression: true,
            ..params(&[0x11; 4])
        };
        let polls = |datagram: &[u8]| {
            let mut d = running::<4>();
            let mut polls = 0usize;
            let next = dispatch_multicast_inbound(
                &mut d,
                &local,
                datagram,
                PEER,
                1_000,
                &mut |event| {
                    if matches!(event, IterationEvent::Poll(_)) {
                        polls += 1;
                    }
                },
                &(),
            );
            assert!(matches!(next, MulticastRxNext::Done), "got {next:?}");
            (polls, d.peer_index_by_src(PEER).is_some())
        };

        let mut unit = peer_join(&[0x22; 4]);
        unit.extend_from_slice(&frame_sn0());
        assert_eq!(
            polls(&crate::compression::compress_batch(&unit)),
            (1, true),
            "the beacon and the frame behind it, in a batch"
        );

        let member = MulticastParams {
            compression: true,
            ..params(&[0x22; 4])
        };
        let beacon = encode_join(
            &member,
            &MulticastTxConduits::new(sn::mask_from_res(member.seq_num_res)),
        );
        assert_eq!(
            beacon[0] & crate::compression::BATCH_HEADER_COMPRESSION,
            0,
            "a beacon this small is sent raw, behind a clear header"
        );
        assert_eq!(polls(&beacon), (0, true), "the beacon admits its member");

        assert_eq!(
            polls(&unit),
            (0, false),
            "a datagram with no header in front is not a batch of this group"
        );
        assert_eq!(polls(&[]), (0, false), "an empty datagram is dropped");
    }

    /// A group member's data frame whose message holds an extension the message
    /// does not define, with the M bit set, is dropped whole, and the same frame
    /// with the bit clear is delivered: the multicast seam of the
    /// mandatory-extension rule (`commons/zenoh-codec/src/common/extension.rs` @
    /// `if u.is_mandatory() {`). The extension is a unit with id 3 on the Put,
    /// which no Put declares in either shape.
    #[cfg(feature = "codec-push")]
    #[test]
    fn a_frame_whose_message_holds_an_unknown_mandatory_extension_is_dropped() {
        use wz_codecs::ext_entry::{ExtEntryOwned, ExtEntryOwnedVariant};
        use wz_codecs::ext_unit::ExtUnit;

        let delivered = |header: u8| {
            let mut push = crate::push_build::build_push_literal("demo/mc", b"v").unwrap();
            let crate::wire::PushOwnedVariant::CodecZenohMsgPut(put) = &mut push.body else {
                panic!("a literal put carries a Put body");
            };
            // Neither header is the shared-memory marker, so the Put stays inline; the setter
            // sets the body header's `Z` bit with the chain.
            crate::put_payload::set_chain(
                put,
                [ExtEntryOwned {
                    header,
                    body: ExtEntryOwnedVariant::CodecZenohExtUnit(ExtUnit::default()),
                }],
            )
            .expect("one entry fits");
            let mut datagram = peer_join(&[0x22; 4]);
            datagram.extend_from_slice(&crate::frame_encode::encode_frame_with_push(0, push, true));
            let mut payloads = 0usize;
            let _ = dispatch_multicast_inbound(
                &mut running::<4>(),
                &params(&[0x11; 4]),
                &datagram,
                PEER,
                1_000,
                &mut |event| {
                    // A delivered record is lent.
                    if matches!(event, IterationEvent::InPlace(_)) {
                        payloads += 1;
                    }
                },
                &(),
            );
            payloads
        };
        assert_eq!(delivered(0x03), 1, "the optional unit is skipped");
        assert_eq!(delivered(0x13), 0, "the mandatory one drops the batch");
    }

    /// Item 751 — a data frame from a group member is announced WITH the member
    /// who sent it, immediately before the `Poll` that carries it.
    ///
    /// Upstream gives each group member its own face and stamps the member's zid
    /// on it (`zenoh/src/net/routing/gateway.rs` @ `pub fn new_peer_multicast`),
    /// and the routing layer asks that zid of every message it routes
    /// (`zenoh/src/net/routing/dispatcher/pubsub.rs` @ `fwd_zid: Some(&src_face.zid),`).
    /// A Frame carries no zid on the wire, so the identity is the dispatcher's
    /// (it keys peers by datagram source); without this event the observer saw
    /// anonymous data. The member is the one whose JOIN opened the datagram, not
    /// a sender the test names separately.
    #[test]
    fn a_group_frame_is_preceded_by_the_member_that_sent_it() {
        let mut d = running::<4>();
        let local = params(&[0x11; 4]);
        let mut unit = peer_join(&[0x22; 4]);
        unit.extend_from_slice(&frame_sn0());

        let mut order: Vec<(&'static str, [u8; 4])> = Vec::new();
        dispatch_multicast_inbound(
            &mut d,
            &local,
            &unit,
            PEER,
            1_000,
            &mut |event| match event {
                IterationEvent::MulticastSource(from) => {
                    let mut zid = [0u8; 4];
                    zid.copy_from_slice(from.as_slice());
                    order.push(("source", zid));
                }
                IterationEvent::Poll(_) => order.push(("poll", [0; 4])),
                _ => {}
            },
            &(),
        );

        assert_eq!(
            order,
            [("source", [0x22; 4]), ("poll", [0; 4])],
            "the member is named once, right before its data"
        );
    }

    /// A reliable message of a member that was lost is told once, with the member and before what
    /// showed it: by the frame behind it, or by the JOIN whose number is past it. A frame that is the
    /// next, one heard before, a jump of the best-effort channel and a JOIN that states no more than was
    /// heard tell nothing. Turned red by a gap read by the member's chains alone
    /// (`member_frame_in_place`), or by a JOIN that moves the member's numbers unasked
    /// (`MulticastDispatcher::join_shows_loss`).
    #[test]
    fn a_lost_message_of_a_member_is_told_by_what_shows_it() {
        let mut d = running::<4>();
        let local = params(&[0x11; 4]);
        let frame = |reliable: bool, sn: u8| {
            let mut unit = frame_sn0();
            if !reliable {
                unit[0] &= !wz_codecs::wire_const::FLAG_T_FRAME_R;
            }
            unit[1] = sn;
            unit
        };
        let join = |next: u8| {
            let p = params(&[0x22; 4]);
            let mut sent = MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res));
            for _ in 0..next {
                let _ = sent.mint(crate::qos::Priority::DEFAULT, true);
            }
            encode_join(&p, &sent)
        };
        let mut other = join(9);
        let zid = other.windows(4).position(|four| four == [0x22; 4]);
        let zid = zid.expect("the JOIN names its node");
        other[zid..zid + 4].fill(0x33);
        let mut heard = |unit: Vec<u8>| {
            let mut order = Vec::new();
            dispatch_multicast_inbound(
                &mut d,
                &local,
                &unit,
                PEER,
                1_000,
                &mut |event| match event {
                    IterationEvent::MulticastSource(from) => {
                        assert_eq!(from.as_slice(), [0x22; 4]);
                        order.push("member");
                    }
                    IterationEvent::AnswersMissed(_) => order.push("lost"),
                    IterationEvent::Poll(_) => order.push("read"),
                    _ => {}
                },
                &(),
            );
            order
        };
        let told = |then: &[&'static str]| {
            let mut told = Vec::new();
            if crate::session_tables::MAY_TELL_CUT {
                told.extend(["member", "lost"]);
            }
            told.extend_from_slice(then);
            told
        };
        assert_eq!(heard(join(0)), [""; 0], "admitted");
        assert_eq!(heard(frame(true, 0)), ["member", "read"], "the first");
        assert_eq!(heard(frame(true, 1)), ["member", "read"], "the next");
        assert_eq!(
            heard(frame(true, 3)),
            told(&["member", "read"]),
            "past a loss"
        );
        assert_eq!(heard(frame(true, 2)), [""; 0], "an old one");
        assert_eq!(heard(frame(false, 5)), ["member", "read"], "best effort");
        assert_eq!(heard(join(4)), [""; 0], "a JOIN of what was heard");
        assert_eq!(heard(join(6)), told(&[]), "a JOIN past a loss");
        assert_eq!(heard(frame(true, 6)), ["member", "read"], "told once");
        assert_eq!(heard(other), [""; 0], "another node at its address");
    }

    /// A beacon whose chain holds its QoS SNs and its patch level behind an entry of another id
    /// admits its member with the level, as the beacon in its own order does: the receive arm
    /// reads the JOIN once and takes its body, its SNs and its level off that one view. Turned
    /// red by an arm whose chain reader stops at the entry it does not know, or that takes the
    /// level off a reading other than the one that admitted the member.
    #[test]
    #[cfg(all(
        feature = "reassembly",
        feature = "transport-fragmentation",
        feature = "transport-qos",
        feature = "codec-push"
    ))]
    fn a_joins_extensions_behind_another_entry_reach_the_member_it_admits() {
        use crate::reassembly_dispatch::{ReassemblyConfig, ReassemblyDispatcher};

        const PEER_B: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 7448);

        fn qos_join(zid: &[u8]) -> Vec<u8> {
            let mut p = params(zid);
            p.is_qos = true;
            encode_join(
                &p,
                &MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res)),
            )
        }

        let in_order = qos_join(&[0x22; 4]);
        let reordered = qos_join(&[0x33; 4]);
        let silent = crate::multicast_join::join_without_chain(&reordered);
        let mut behind = silent.clone();
        behind[0] |= wire_const::FLAG_T_Z;
        behind.push(0x0f | crate::ext_header::EXT_FLAG_Z);
        behind.extend_from_slice(&reordered[silent.len()..]);

        let mut local = params(&[0x11; 4]);
        local.is_qos = true;
        let mut d = running::<4>();
        let mut r: ReassemblyDispatcher<4, 4096> =
            ReassemblyDispatcher::new(ReassemblyConfig::new(2, 5_000));
        for (src, beacon) in [(PEER, in_order), (PEER_B, behind)] {
            dispatch_multicast_inbound_reassembling(
                &mut d,
                &mut r,
                &local,
                GroupDatagram {
                    bytes: &beacon,
                    src,
                    now_ms: 0,
                },
                &mut |_| {},
                &(),
            );
            let member = d
                .peer_index_by_src(src)
                .expect("the beacon admits its member");
            assert!(
                d.peer_honours_fragment_markers(member),
                "the level the beacon announced reaches the member it admitted"
            );
        }
    }

    /// R2417 — the whole seam FROM THE WIRE: a beacon's announced patch level
    /// reaches the peer table through this classifier, and it is what decides
    /// whether that peer's fragment chains are read under the chain-boundary
    /// rules.
    ///
    /// ## Why this test exists beside the dispatcher's own
    ///
    /// `multicast_dispatch`'s discriminator sets the level by calling
    /// `record_peer_patch` directly, so it pins the GATE and says nothing about
    /// where the level comes from. Everything between the beacon bytes and that
    /// call is unproven there: this arm decoding the JOIN's extension chain,
    /// and the Fragment arm passing the fragment's own markers instead of
    /// discarding them through a `..`. Both were the defect — the markers were
    /// decoded by `parse_inbound` and then dropped one call short of the
    /// reassembly Router.
    ///
    /// Two peers, ONE difference: peer A's beacon is what `encode_join`
    /// produces (an announcement), peer B's is that same beacon with its
    /// extension chain removed and `Z` cleared — the wire a peer built without
    /// fragmentation support emits. Both then send the SAME marker-less
    /// fragment as a chain start, at the same SN, on the same clock.
    #[test]
    #[cfg(all(
        feature = "reassembly",
        feature = "transport-fragmentation",
        feature = "codec-push"
    ))]
    fn an_announced_patch_level_reaches_the_peer_table_from_the_beacon() {
        use crate::driver_loop::ReassemblyDropReason;
        use crate::reassembly_dispatch::{ReassemblyConfig, ReassemblyDispatcher};

        const PEER_B: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 7448);

        /// The same beacon with its announcement taken away: body only, `Z`
        /// cleared. Derived from the production encoder so only the extension
        /// chain differs between the two peers.
        fn silent_join(zid: &[u8]) -> Vec<u8> {
            crate::multicast_join::join_without_chain(&peer_join(zid))
        }

        /// A chain-start fragment with NO extension chain at all — the wire a
        /// patch-0 sender emits. `Z` clear, `M` set (more follow), `R` set.
        fn markerless_first_fragment(sn: u8, payload: &[u8]) -> Vec<u8> {
            let mut out = alloc::vec![
                wire_const::T_MID_FRAGMENT
                    | wz_codecs::wire_const::FLAG_T_FRAGMENT_R
                    | wz_codecs::wire_const::FLAG_T_FRAGMENT_M,
                sn,
            ];
            out.extend_from_slice(payload);
            out
        }

        let local = params(&[0x11; 4]);
        let mut d = running::<4>();
        let mut drops: Vec<ReassemblyDropReason> = Vec::new();
        let mut r: ReassemblyDispatcher<4, 4096> =
            ReassemblyDispatcher::new(ReassemblyConfig::new(2, 5_000));

        for (src, beacon, zid) in [
            (PEER, peer_join(&[0x22; 4]), 0x22u8),
            (PEER_B, silent_join(&[0x33; 4]), 0x33u8),
        ] {
            let _ = zid;
            dispatch_multicast_inbound_reassembling(
                &mut d,
                &mut r,
                &local,
                GroupDatagram {
                    bytes: &beacon,
                    src,
                    now_ms: 0,
                },
                &mut |_| {},
                &(),
            );
            assert!(
                d.peer_index_by_src(src).is_some(),
                "both beacons admit their peer; only the announcement differs"
            );
            dispatch_multicast_inbound_reassembling(
                &mut d,
                &mut r,
                &local,
                GroupDatagram {
                    bytes: &markerless_first_fragment(0, b"chain-start-without-a-marker"),
                    src,
                    now_ms: 1,
                },
                &mut |event| {
                    if let IterationEvent::ReassemblyDropped(reason) = event {
                        drops.push(reason);
                    }
                },
                &(),
            );
        }

        assert_eq!(
            drops,
            [ReassemblyDropReason::MissingStartMarker],
            "exactly ONE of the two peers is held to the marker contract: the \
             one whose beacon announced it. A level that never left the wire \
             would give zero drops; a session-global gate would give two"
        );

        // And the announcing peer's REAL chain — the one wz's own TX emits,
        // whose leading fragment carries the `0x2 First` ext — reassembles
        // under the contract it announced.
        //
        // This leg exists because a CONTROL PROBE showed the assertion above
        // does not need it: restoring the pre-round hard-coded
        // `FragmentMarkers::NONE` at the ingest left that one GREEN, since a
        // marker-less fixture cannot tell a discarded marker from an absent
        // one. Nothing else in this file walked a marker off the wire.
        let frame = crate::frame_encode::encode_frame_with_push(
            1,
            crate::push_build::build_push_literal("demo/mc", b"marked-chain-from-wire")
                .expect("push fixture"),
            true,
        );
        // An MTU under the frame's own length is what forces the re-frame; the
        // `chain.len() > 1` assertion below is what checks it actually did.
        let mtu = frame.len() / 2 + 8;
        let mut tx = MulticastTxConduits::new(sn::mask_from_res(local.seq_num_res));
        let chain =
            crate::frame_encode::multicast_frame_or_fragments(frame, 1, true, mtu, &mut tx, None);
        assert!(
            chain.len() > 1,
            "the fixture must actually fragment, or this leg witnesses nothing"
        );

        let mut payloads = 0usize;
        // Item 751 — the reassembled batch is attributed to its member, too.
        let mut sources = 0usize;
        let mut chain_drops: Vec<ReassemblyDropReason> = Vec::new();
        for (i, dgram) in chain.iter().enumerate() {
            dispatch_multicast_inbound_reassembling(
                &mut d,
                &mut r,
                &local,
                GroupDatagram {
                    bytes: dgram,
                    src: PEER,
                    now_ms: 2 + i as u64,
                },
                &mut |event| match event {
                    IterationEvent::InPlace(record) if record.push().is_some() => payloads += 1,
                    IterationEvent::MulticastSource(from) => {
                        assert_eq!(from.as_slice(), [0x22; 4]);
                        sources += 1;
                    }
                    IterationEvent::ReassemblyDropped(reason) => chain_drops.push(reason),
                    _ => {}
                },
                &(),
            );
        }
        assert_eq!(
            sources, payloads,
            "the reassembled batch names the member that sent it, once"
        );
        assert!(
            chain_drops.is_empty(),
            "wz's own marked chain must not be refused by the contract wz \
             announces: {chain_drops:?}"
        );
        assert_eq!(
            payloads, 1,
            "the marked chain reassembles into exactly one Push"
        );
    }

    /// A member that restarts a chain reaches the observer as ONE dropped
    /// chain, `Superseded`, beside the new chain it then completes.
    ///
    /// The member announces the marker contract and sends wz's own marked
    /// chains: the first fragment of one chain, then the whole of another
    /// whose `0x2 First` ends the first. The restart's own fragment is a chain
    /// start, so before the router reported what it evicted, the stranded
    /// chain ended without a word.
    #[test]
    #[cfg(all(
        feature = "reassembly",
        feature = "transport-fragmentation",
        feature = "codec-push"
    ))]
    fn a_restarted_member_chain_is_reported_dropped_once_as_superseded() {
        use crate::driver_loop::ReassemblyDropReason;
        use crate::reassembly_dispatch::{ReassemblyConfig, ReassemblyDispatcher};

        let local = params(&[0x11; 4]);
        let mut d = running::<4>();
        let mut r: ReassemblyDispatcher<4, 4096> =
            ReassemblyDispatcher::new(ReassemblyConfig::new(2, 5_000));
        dispatch_multicast_inbound_reassembling(
            &mut d,
            &mut r,
            &local,
            GroupDatagram {
                bytes: &peer_join(&[0x22; 4]),
                src: PEER,
                now_ms: 0,
            },
            &mut |_| {},
            &(),
        );
        assert!(d.peer_index_by_src(PEER).is_some());

        // Two marked chains at consecutive sequence numbers: the first starts
        // at 0, the second at 1, so the member's SN gate admits both.
        let chain_at = |first_sn: sn::Sn| {
            let frame = crate::frame_encode::encode_frame_with_push(
                sn::to_wire(first_sn),
                crate::push_build::build_push_literal("demo/mc", b"restarted-chain-from-wire")
                    .expect("push fixture"),
                true,
            );
            let mtu = frame.len() / 2 + 8;
            let mut tx = MulticastTxConduits::new(sn::mask_from_res(local.seq_num_res));
            crate::frame_encode::multicast_frame_or_fragments(
                frame, first_sn, true, mtu, &mut tx, None,
            )
        };
        let stranded = chain_at(0);
        let restart = chain_at(1);
        assert!(
            stranded.len() > 1 && restart.len() > 1,
            "the fixture must fragment, or no chain is left open to strand"
        );

        let mut drops: Vec<ReassemblyDropReason> = Vec::new();
        let mut payloads = 0usize;
        for (i, dgram) in core::iter::once(&stranded[0])
            .chain(restart.iter())
            .enumerate()
        {
            dispatch_multicast_inbound_reassembling(
                &mut d,
                &mut r,
                &local,
                GroupDatagram {
                    bytes: dgram,
                    src: PEER,
                    now_ms: 1 + i as u64,
                },
                &mut |event| match event {
                    IterationEvent::InPlace(record) if record.push().is_some() => payloads += 1,
                    IterationEvent::ReassemblyDropped(reason) => drops.push(reason),
                    _ => {}
                },
                &(),
            );
        }
        assert_eq!(
            drops,
            [ReassemblyDropReason::Superseded],
            "the stranded chain is reported once, and nothing else is dropped"
        );
        assert_eq!(payloads, 1, "the restarted chain reassembles whole");
        assert_eq!(r.active_chains(), 0);
    }

    /// A member dropped because its JOIN changed the group's terms takes its
    /// open chains with it, as a member that closes or lapses does: the chains
    /// are keyed by its slot index, and the next member given that index must
    /// not find them open.
    ///
    /// zenoh's rule keeps the member on such a JOIN (it refuses the JOIN), so
    /// its chain stays open there; that leg is the control that the chain was
    /// open to be aborted at all.
    #[test]
    #[cfg(all(feature = "reassembly", feature = "transport-fragmentation"))]
    fn a_member_dropped_for_changed_terms_takes_its_open_chains_with_it() {
        use crate::reassembly_dispatch::{ReassemblyConfig, ReassemblyDispatcher};

        /// The member's beacon at `batch_size`, announcing no patch level, so
        /// a fragment without markers starts its chain.
        fn silent_join(batch_size: u16) -> Vec<u8> {
            let mut p = params(&[0x22; 4]);
            p.batch_size = batch_size;
            let beacon = encode_join(
                &p,
                &MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res)),
            );
            crate::multicast_join::join_without_chain(&beacon)
        }

        /// Feed one datagram from the member, returning the departures it
        /// caused.
        fn feed(
            d: &mut MulticastDispatcher<4>,
            r: &mut ReassemblyDispatcher<4, 4096>,
            local: &MulticastParams,
            unit: &[u8],
            now_ms: u64,
        ) -> Vec<MulticastPeerLostReason> {
            let mut lost = Vec::new();
            dispatch_multicast_inbound_reassembling(
                d,
                r,
                local,
                GroupDatagram {
                    bytes: unit,
                    src: PEER,
                    now_ms,
                },
                &mut |event| {
                    if let IterationEvent::MulticastPeerLost(departure) = event {
                        lost.push(departure.reason);
                    }
                },
                &(),
            );
            lost
        }

        // A chain start with no markers: `R` and `M` set, sn 0, two bytes.
        let first_fragment = alloc::vec![
            wire_const::T_MID_FRAGMENT
                | wz_codecs::wire_const::FLAG_T_FRAGMENT_R
                | wz_codecs::wire_const::FLAG_T_FRAGMENT_M,
            0x00,
            0xAB,
            0xCD,
        ];

        for (rule, dropped) in [(GroupJoinRule::Pico, true), (GroupJoinRule::Zenoh, false)] {
            let Some(local) = params(&[0x11; 4]).under_rule(rule) else {
                continue;
            };
            let mut d = running::<4>();
            let mut r: ReassemblyDispatcher<4, 4096> =
                ReassemblyDispatcher::new(ReassemblyConfig::new(2, 5_000));

            assert!(feed(&mut d, &mut r, &local, &silent_join(2_048), 0).is_empty());
            assert!(d.peer_index_by_src(PEER).is_some(), "{rule:?}: admitted");
            feed(&mut d, &mut r, &local, &first_fragment, 1);
            assert_eq!(r.active_chains(), 1, "{rule:?}: the member's chain is open");

            let lost = feed(&mut d, &mut r, &local, &silent_join(1_024), 2);
            if dropped {
                assert_eq!(lost, [MulticastPeerLostReason::CapabilitiesChanged]);
                assert!(d.peer_index_by_src(PEER).is_none(), "{rule:?}: dropped");
                assert_eq!(
                    r.active_chains(),
                    0,
                    "{rule:?}: the dropped member's chain went with it"
                );
                assert_eq!(r.staging_available(), 4);
            } else {
                assert!(lost.is_empty(), "{rule:?}: {lost:?}");
                assert!(d.peer_index_by_src(PEER).is_some(), "{rule:?}: kept");
                assert_eq!(r.active_chains(), 1, "{rule:?}: the chain stays open");
            }
        }
    }

    /// R311y633 (§17.6) — and the walk stops where the extent is unknown
    /// rather than dispatching bytes it cannot place.
    ///
    /// `0x00` is no transport MID, so nothing can say where that candidate
    /// ends; the JOIN in front of it is still handled.
    #[test]
    fn a_tail_whose_extent_is_unknown_stops_the_walk_without_dispatching_it() {
        let mut d = running::<4>();
        let local = params(&[0x11; 4]);
        let mut unit = peer_join(&[0x22; 4]);
        unit.extend_from_slice(&[0x00, 0x11, 0x22]);

        let mut polls = 0usize;
        let next = dispatch_multicast_inbound(
            &mut d,
            &local,
            &unit,
            PEER,
            1_000,
            &mut |event| {
                if matches!(event, IterationEvent::Poll(_)) {
                    polls += 1;
                }
            },
            &(),
        );

        assert!(matches!(next, MulticastRxNext::Done), "{next:?}");
        assert!(d.peer_index_by_src(PEER).is_some(), "the JOIN still landed");
        assert_eq!(polls, 0, "and nothing was invented from the tail");
    }

    /// A beacon from a peer announcing `whatami`, through the REAL encoder so
    /// the fixture cannot drift from what wz emits. The role is the field the
    /// arrival event carries, so it has to be chooseable.
    fn peer_join_as(zid: &[u8], whatami: WhatAmI) -> Vec<u8> {
        let mut p = params(zid);
        p.whatami = whatami;
        encode_join(
            &p,
            &MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res)),
        )
    }

    /// Collect every arrival a datagram produces, so a test can assert the
    /// COUNT as well as the contents — the count is the half that separates an
    /// admission from a refresh.
    fn arrivals_of<const N: usize>(
        d: &mut MulticastDispatcher<N>,
        local: &MulticastParams,
        unit: &[u8],
        now_ms: u64,
    ) -> Vec<PeerFacts> {
        let mut seen = Vec::new();
        dispatch_multicast_inbound(
            d,
            local,
            unit,
            PEER,
            now_ms,
            &mut |event| {
                if let IterationEvent::MulticastPeerArrived(a) = event {
                    seen.push(a);
                }
            },
            &(),
        );
        seen
    }

    /// R2728 (§5.21 `router-multicast-faces`) — an admitted peer is ANNOUNCED,
    /// carrying the identity and the role its JOIN declared.
    ///
    /// The departure half has existed since R311y784 and this half did not, so
    /// the first observable fact about any group peer was its removal. Both
    /// references announce from the branch that allocates the peer its entry:
    /// zenoh mints that peer's FACE there
    /// (`zenoh/src/net/routing/gateway.rs` @ `pub fn new_peer_multicast`) and
    /// pico fires its connectivity callback there
    /// (`vendor/zenoh-pico/src/transport/multicast/rx.c` @
    /// `_z_connectivity_peer_connected(`).
    ///
    /// The ROLE is asserted, not just the zid: it is what upstream's
    /// face-builder classifies the new face by, and a Router-announcing peer is
    /// the case the Designated-Router election turns on.
    #[test]
    fn an_admitted_multicast_peer_is_announced_with_its_zid_and_role() {
        let mut d = running::<4>();
        let local = params(&[0x11; 4]);
        let unit = peer_join_as(&[0x22; 4], WhatAmI::Router);

        let seen = arrivals_of(&mut d, &local, &unit, 1_000);

        assert!(d.peer_index_by_src(PEER).is_some(), "the JOIN was admitted");
        assert_eq!(seen.len(), 1, "exactly one arrival for one admission");
        assert_eq!(
            (seen[0].zid, seen[0].addr),
            ([0x22; 4].into(), PEER),
            "the arrival names the peer that joined and where its datagrams come from",
        );
        assert_eq!(
            seen[0].whatami,
            WhatAmI::Router,
            "and the role it announced, which is what a face is classified by",
        );
    }

    /// The beacon of a peer that writes its zid `zid` with a zero byte after it, which wz's own
    /// encoder never does.
    fn peer_join_padded(zid: [u8; 3]) -> Vec<u8> {
        const LAST: u8 = 0x99;
        let stated = [zid[0], zid[1], zid[2], LAST];
        let mut unit = peer_join(&stated);
        let at = unit
            .windows(stated.len())
            .position(|bytes| bytes == stated)
            .expect("the beacon states the zid");
        unit[at + zid.len()] = 0;
        unit
    }

    /// A peer that writes its zid with trailing zeros is announced by the zid its row holds, the
    /// one its departure names. Turned red by an arrival that names the bytes the beacon wrote.
    #[test]
    fn an_arrival_names_the_zid_the_members_row_holds() {
        let mut d = running::<4>();
        let local = params(&[0x11; 4]);
        let seen = arrivals_of(&mut d, &local, &peer_join_padded([0x22, 0x23, 0x24]), 1_000);
        let row = d.peer_index_by_src(PEER).expect("the JOIN was admitted");
        let held = d.member_zid_at(row).flatten().expect("the row's member");
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].zid.as_slice(), held.as_slice());
        assert_eq!(seen[0].zid.as_slice(), &[0x22, 0x23, 0x24]);
    }

    /// The node's own zid written with a trailing zero is its own still, and joins nobody. Turned
    /// red by the beacon's bytes compared with the zid as they are written.
    #[test]
    fn the_nodes_own_zid_joins_nobody_however_it_is_written() {
        let mut d = running::<4>();
        let local = params(&[0x22, 0x23, 0x24]);
        let seen = arrivals_of(&mut d, &local, &peer_join_padded([0x22, 0x23, 0x24]), 1_000);
        assert!(seen.is_empty());
        assert_eq!(d.active_peers(), 0);
        let other = params(&[0x22, 0x23]);
        assert_eq!(
            arrivals_of(&mut d, &other, &peer_join_padded([0x22, 0x23, 0x24]), 1_000).len(),
            1,
            "CONTROL: another node's"
        );
    }

    /// R2728 — a live peer's periodic beacon is a REFRESH and announces
    /// nothing.
    ///
    /// This is the assertion the event exists to satisfy rather than a corner
    /// case: a JOIN beacon repeats every `join_interval_ms` for as long as the
    /// peer is on the group, so a consumer that built per-peer state on every
    /// arrival would rebuild it forever. The dispatcher has always separated
    /// `Admitted` from `Refreshed`; until this round both call sites discarded
    /// that outcome, which is exactly why announcing was not possible without
    /// announcing wrongly.
    #[test]
    fn a_live_peers_repeat_beacon_refreshes_and_announces_nothing() {
        let mut d = running::<4>();
        let local = params(&[0x11; 4]);
        let unit = peer_join_as(&[0x22; 4], WhatAmI::Peer);

        let first = arrivals_of(&mut d, &local, &unit, 1_000);
        assert_eq!(first.len(), 1, "the admitting beacon announces");

        // The SAME peer beacons again, inside its lease. Two further beacons,
        // so a fixture that happened to hold on one repeat cannot pass.
        let second = arrivals_of(&mut d, &local, &unit, 1_500);
        let third = arrivals_of(&mut d, &local, &unit, 2_000);

        assert!(
            d.peer_index_by_src(PEER).is_some(),
            "the peer is still admitted — the beacons were not refusals",
        );
        assert_eq!(
            (second.len(), third.len()),
            (0, 0),
            "a refresh is not an arrival",
        );
    }

    /// What the group's walk of one datagram from the member handed on, at `now_ms`.
    fn heard_of(
        d: &mut MulticastDispatcher<4>,
        local: &MulticastParams,
        unit: &[u8],
        now_ms: u64,
    ) -> Heard {
        let mut heard = Heard::default();
        dispatch_multicast_inbound(
            d,
            local,
            unit,
            PEER,
            now_ms,
            &mut |event| heard.of(event),
            &(),
        );
        heard
    }

    /// A JOIN that states what the member's one before it did came late, or is the first word of
    /// another life of the member's, and the frame behind it says which, under either rule of the
    /// group (`docs/group-token-knowledge.md`, rule 8): a number the member said already is another
    /// life's, as none is said twice in one, and is handed on; the next one is of the life that goes
    /// on, behind which the number said already is stale. The CONTROL is that number ahead of the
    /// JOIN, stale. Turned red by a JOIN that says nothing of the life, behind which the other life
    /// is not heard.
    #[test]
    fn a_number_said_again_behind_a_late_join_is_of_another_life() {
        for rule in [GroupJoinRule::Pico, GroupJoinRule::Zenoh] {
            let Some(local) = params(&[0x11; 4]).under_rule(rule) else {
                continue;
            };
            for (behind, handed) in [([0, 0, 1], [1, 0, 1]), ([1, 0, 2], [1, 0, 1])] {
                let mut d = running::<4>();
                let join = peer_join(&[0x22; 4]);
                let shape = alloc::format!("{rule:?}, {behind:?}");

                assert_eq!(heard_of(&mut d, &local, &join, 1).arrived, 1, "{shape}");
                let first = frame_at(0, true);
                assert_eq!(heard_of(&mut d, &local, &first, 2).polls, 1, "{shape}");
                assert_eq!(
                    heard_of(&mut d, &local, &first, 3).polls,
                    0,
                    "CONTROL {shape}"
                );
                assert_eq!(
                    heard_of(&mut d, &local, &join, 4),
                    Heard::default(),
                    "{shape}"
                );
                let heard = [(behind[0], 5), (behind[1], 6), (behind[2], 7)]
                    .map(|(sn, at)| heard_of(&mut d, &local, &frame_at(sn, true), at).polls);
                assert_eq!(heard, handed, "{shape}");
                assert_eq!(d.incompatible_joins(), 0, "{shape}: no JOIN was refused");
            }
        }
    }

    /// A member's JOIN that states another role or lease than it was admitted under is refused
    /// under zenoh's rule: it is counted, and the member it can no longer be read by is let go
    /// under the group's `forget-peer`, told as `CapabilitiesChanged`. Under zenoh-pico's rule
    /// what it states is taken. Turned red by a Zenoh rule that takes either of the two, keeps
    /// the member, or refuses a JOIN and does not count it.
    #[test]
    fn a_members_join_that_changes_its_terms_is_refused_under_zenohs_rule_only() {
        fn join_as(whatami: WhatAmI, lease_ms: u64) -> Vec<u8> {
            let mut p = params(&[0x22; 4]);
            p.whatami = whatami;
            p.lease_ms = lease_ms;
            encode_join(
                &p,
                &MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res)),
            )
        }
        let admitted = join_as(WhatAmI::Peer, 5_000);
        let changed = [
            ("the role", join_as(WhatAmI::Router, 5_000)),
            ("the lease", join_as(WhatAmI::Peer, 1_000)),
        ];
        /// The member as the table holds it: its role, and whether a quiet 2 s loses it.
        fn stands(mut d: MulticastDispatcher<4>) -> (WhatAmI, bool) {
            let member = d.members().next().expect("the member stands");
            d.sweep(2);
            let lost = d.sweep_with(2_010, |_| {}, |_| {}) != 0;
            (member.whatami, lost)
        }
        let as_admitted = (WhatAmI::Peer, false);
        for rule in [GroupJoinRule::Pico, GroupJoinRule::Zenoh] {
            for (what, changed) in &changed {
                let Some(local) = params(&[0x11; 4]).under_rule(rule) else {
                    continue;
                };
                let mut d = running::<4>();
                assert_eq!(heard_of(&mut d, &local, &admitted, 1).arrived, 1);
                let heard = heard_of(&mut d, &local, changed, 2);
                let refused = rule == GroupJoinRule::Zenoh;
                assert_eq!(
                    d.incompatible_joins(),
                    u32::from(refused),
                    "{rule:?}, {what}"
                );
                if refused {
                    assert_eq!(
                        heard.lost,
                        [MulticastPeerLostReason::CapabilitiesChanged],
                        "{what}"
                    );
                    assert_eq!(d.active_peers(), 0, "{what}: the member was let go");
                } else {
                    assert_eq!(heard, Heard::default(), "{what}");
                    assert_ne!(stands(d), as_admitted, "{what}: what it stated is taken");
                }
            }
        }
    }

    /// Another node's JOIN from a member's address takes the member's place under zenoh's rule: the
    /// member's departure is told under the tag its declarations were heard under, by which the
    /// session's observer retracts them as it is told (`MemberRows::of`), and nothing of them is
    /// handed again; the node is admitted as a new member, and its frames are heard from the
    /// numbers its own JOIN states. It takes the row the departure emptied and so that row's tag
    /// (`group_member.scxml`, `node.left`), told only behind the departure that retracted what the
    /// tag held. Turned red by a JOIN refused for its id, under which the node's own traffic keeps
    /// the gone member standing, by a departure that names another tag than the gone member's
    /// records came under, or by an arrival told ahead of it.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[test]
    fn another_nodes_join_takes_the_place_of_the_member_at_its_address_under_zenohs_rule() {
        use crate::driver_loop::RecordKind;

        // zenoh's rule is judged only in a build whose domain of `group-join-rule` holds it.
        let Some(local) = params(&[0x11; 4]).under_rule(GroupJoinRule::Zenoh) else {
            return;
        };
        let mut d = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000).scoping_members());
        assert!(d.create().open());
        assert!(!d.notify_link_ready().release());
        let mut declaring = frame_sn0();
        declaring.extend(wz_codecs_test_support::TestWire::wire(&fx::stamped(
            fx::declare(fx::decl_subscriber(9, 0, Some("demo/s"))),
        )));
        let mut walked = |unit: &[u8], now_ms: u64| {
            let (mut heard, mut declares, mut departed) =
                (Heard::default(), Vec::new(), Vec::new());
            let mut gone_first = None;
            dispatch_multicast_inbound(
                &mut d,
                &local,
                unit,
                PEER,
                now_ms,
                &mut |event| {
                    match &event {
                        IterationEvent::InPlace(record) if record.kind() == RecordKind::Declare => {
                            declares.push(record.sender());
                        }
                        IterationEvent::MulticastPeerLost(lost) => departed.push(lost.sender),
                        IterationEvent::MulticastPeerArrived(_) => {
                            gone_first = Some(!departed.is_empty());
                        }
                        _ => {}
                    }
                    heard.of(event);
                },
                &(),
            );
            (heard.lost, gone_first, declares, departed)
        };

        assert_eq!(walked(&peer_join(&[0x22; 4]), 1).1, Some(false));
        let first = walked(&declaring, 2).2;
        assert_eq!(first.len(), 1, "CONTROL: the member's declaration is heard");
        assert!(
            walked(&declaring, 3).2.is_empty(),
            "CONTROL: its numbers moved"
        );

        assert_eq!(
            walked(&peer_join(&[0x33; 4]), 4),
            (
                alloc::vec![MulticastPeerLostReason::Replaced],
                Some(true),
                Vec::new(),
                first.clone()
            ),
            "the departure under the member's tag, and the arrival behind it"
        );
        let second = walked(&declaring, 5).2;
        assert_eq!(
            second.len(),
            1,
            "the node's frame is heard from its own numbers"
        );
        assert_eq!(
            second, first,
            "under the tag of the row the departure emptied"
        );

        let members: Vec<_> = d
            .members()
            .map(|member| member.zid.as_slice().to_vec())
            .collect();
        assert_eq!(members, [alloc::vec![0x33; 4]]);
        assert_eq!(d.incompatible_joins(), 0, "no JOIN was refused");
    }

    /// A member's JOIN that offers per-priority conduits, where the JOIN it was admitted by offered
    /// none or the other way round, is refused under zenoh's rule, its numbers left where they
    /// were. Turned red by a Zenoh rule that does not compare the offer.
    #[cfg(feature = "transport-qos")]
    #[test]
    fn a_members_join_that_changes_its_qos_offer_is_refused_under_zenohs_rule() {
        let join_offering = |is_qos: bool| {
            let mut p = params(&[0x22; 4]);
            p.is_qos = is_qos;
            encode_join(
                &p,
                &MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res)),
            )
        };
        for admitted in [false, true] {
            // zenoh's rule is judged only in a build whose domain of `group-join-rule` holds it.
            let Some(mut local) = params(&[0x11; 4]).under_rule(GroupJoinRule::Zenoh) else {
                return;
            };
            local.is_qos = true;
            let mut d = running::<4>();
            assert_eq!(
                heard_of(&mut d, &local, &join_offering(admitted), 1).arrived,
                1
            );
            heard_of(&mut d, &local, &join_offering(admitted), 2);
            assert_eq!(d.incompatible_joins(), 0, "CONTROL: the same offer");
            heard_of(&mut d, &local, &join_offering(!admitted), 3);
            assert_eq!(d.incompatible_joins(), 1, "admitted with {admitted}");
        }
    }

    /// The beacon of the node `[0x22; 4]` with one term its receiver does not share: another
    /// protocol version, SN resolution or batch size.
    fn joins_of_an_unshared_term() -> [(&'static str, Vec<u8>); 3] {
        let beacon = |change: fn(&mut MulticastParams)| {
            let mut p = params(&[0x22; 4]);
            change(&mut p);
            encode_join(
                &p,
                &MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res)),
            )
        };
        // The version is no parameter of a group: another revision's is written on the wire.
        let mut version = beacon(|_| {});
        assert_eq!(version[1], wz_codecs::wire_const::PROTOCOL_VERSION);
        version[1] -= 1;
        [
            ("the version", version),
            ("the resolution", beacon(|p| p.seq_num_res = 0x01)),
            ("the batch size", beacon(|p| p.batch_size = 8_192)),
        ]
    }

    /// A node whose first JOIN does not share the group's version, SN resolution or batch size is
    /// not admitted under either rule: the JOIN is counted, and nobody is told of an arrival, or of
    /// a departure of a node that never came. The CONTROL is the node's JOIN of shared terms.
    /// Turned red by a term the walk admits a node over, by a refused JOIN left uncounted, or by
    /// one told as a departure.
    #[test]
    fn a_join_of_an_unshared_term_admits_no_node_under_either_rule() {
        for rule in [GroupJoinRule::Pico, GroupJoinRule::Zenoh] {
            let Some(local) = params(&[0x11; 4]).under_rule(rule) else {
                continue;
            };
            for (what, join) in joins_of_an_unshared_term() {
                let mut d = running::<4>();
                assert_eq!(
                    heard_of(&mut d, &local, &join, 1),
                    Heard::default(),
                    "{rule:?}, {what}"
                );
                assert_eq!(d.active_peers(), 0, "{rule:?}, {what}");
                assert_eq!(d.incompatible_joins(), 1, "{rule:?}, {what}");
                assert_eq!(
                    heard_of(&mut d, &local, &peer_join(&[0x22; 4]), 2).arrived,
                    1,
                    "CONTROL {rule:?}: its JOIN of shared terms"
                );
            }
        }
    }

    /// A member's JOIN of another protocol version is counted and leaves the member standing under
    /// zenoh-pico's rule, which ignores such a JOIN before it looks at the member, and lets the
    /// member go under zenoh's; one of another SN resolution lets it go under both, told as
    /// `CapabilitiesChanged`. Turned red by a Pico rule that lets a member go for its version, or
    /// by either rule keeping a member whose numbers it can no longer read.
    #[test]
    fn a_members_join_of_another_version_is_ignored_under_picos_rule_only() {
        for rule in [GroupJoinRule::Pico, GroupJoinRule::Zenoh] {
            let Some(local) = params(&[0x11; 4]).under_rule(rule) else {
                continue;
            };
            let [version, resolution, _] = joins_of_an_unshared_term();
            let ignored = rule == GroupJoinRule::Pico;
            for ((what, join), kept) in [(version, ignored), (resolution, false)] {
                let mut d = running::<4>();
                assert_eq!(
                    heard_of(&mut d, &local, &peer_join(&[0x22; 4]), 1).arrived,
                    1
                );
                let lost = heard_of(&mut d, &local, &join, 2).lost;
                let told: &[MulticastPeerLostReason] = if kept {
                    &[]
                } else {
                    &[MulticastPeerLostReason::CapabilitiesChanged]
                };
                assert_eq!(lost, told, "{rule:?}, {what}");
                assert_eq!(d.active_peers(), usize::from(kept), "{rule:?}, {what}");
                assert_eq!(d.incompatible_joins(), 1, "{rule:?}, {what}");
            }
        }
    }

    /// Whether a group has room is asked before a new node's terms are read under zenoh's rule, as
    /// zenoh asks it (`io/zenoh-transport/src/multicast/rx.rs` @
    /// `if zread!(self.peers).len() >= self.manager.config.multicast.max_sessions {`), so a JOIN of
    /// another batch size that meets a full table is a refusal; zenoh-pico's rule reads the terms
    /// first and counts the same JOIN incompatible. Turned red by a walk that hands both rules'
    /// JOINs to the table in one order.
    #[test]
    fn a_full_table_turns_a_join_away_before_its_terms_under_zenohs_rule_only() {
        let newcomer = SocketAddr::new(PEER.ip(), PEER.port() + 1);
        let [_, _, (_, batch)] = joins_of_an_unshared_term();
        for (rule, refusals, incompatible) in
            [(GroupJoinRule::Zenoh, 1, 0), (GroupJoinRule::Pico, 0, 1)]
        {
            let Some(local) = params(&[0x11; 4]).under_rule(rule) else {
                continue;
            };
            let mut d = MulticastDispatcher::<4>::new(
                MulticastConfig::new(5_000).with_max_sessions(Some(1)),
            );
            assert!(d.create().open());
            assert!(!d.notify_link_ready().release());
            assert_eq!(
                heard_of(&mut d, &local, &peer_join(&[0x33; 4]), 1).arrived,
                1,
                "{rule:?}: the first member takes the one place"
            );
            dispatch_multicast_inbound(&mut d, &local, &batch, newcomer, 2, &mut |_| {}, &());
            assert_eq!(d.active_peers(), 1, "{rule:?}");
            assert_eq!(
                (d.join_refusals(), d.incompatible_joins()),
                (refusals, incompatible),
                "{rule:?}: refusals, incompatible JOINs"
            );
        }
    }

    /// Under zenoh's rule a member's JOIN of another batch size is heard: neither counted nor a
    /// reason to let the member go, as zenoh reads a batch size at a node's admission alone. Under
    /// zenoh-pico's rule the member is let go. Turned red by a Zenoh rule that refuses it.
    #[test]
    fn a_members_join_of_another_batch_size_is_heard_under_zenohs_rule_only() {
        let join_of_batch = |batch_size: u16| {
            let mut p = params(&[0x22; 4]);
            p.batch_size = batch_size;
            encode_join(
                &p,
                &MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res)),
            )
        };
        for rule in [GroupJoinRule::Zenoh, GroupJoinRule::Pico] {
            let Some(local) = params(&[0x11; 4]).under_rule(rule) else {
                continue;
            };
            let ours = local.batch_size;
            let mut d = running::<4>();
            assert_eq!(heard_of(&mut d, &local, &join_of_batch(ours), 1).arrived, 1);
            let heard = heard_of(&mut d, &local, &join_of_batch(ours / 2), 2);
            let zenoh = rule == GroupJoinRule::Zenoh;
            assert_eq!(heard.lost.is_empty(), zenoh, "{rule:?}");
            assert_eq!(d.active_peers(), usize::from(zenoh), "{rule:?}");
            assert_eq!(d.incompatible_joins(), u32::from(!zenoh), "{rule:?}");
        }
    }

    /// R2728 — a peer that LEFT and comes back is announced again.
    ///
    /// The anti-vacuity arm of the refresh test above: a producer that fired
    /// only on the very first JOIN this node ever saw would also pass that
    /// test, and would be wrong. The event tracks ADMISSION, so the readmission
    /// after a departure is a second arrival — and the two answers are only
    /// distinguishable because this fixture makes the peer actually leave.
    #[test]
    fn a_peer_that_left_and_rejoined_is_announced_again() {
        let mut d = running::<4>();
        let local = params(&[0x11; 4]);
        let unit = peer_join_as(&[0x22; 4], WhatAmI::Peer);

        assert_eq!(arrivals_of(&mut d, &local, &unit, 1_000).len(), 1);

        // Announced departure: the peer multicasts a Close, which frees its
        // slot (the `Closed` reason, not an inferred lease expiry).
        let left = d.close_by_src(PEER, 2_000).and_then(|gone| gone.lost);
        assert!(left.is_some(), "the peer really left before it came back");
        assert!(d.peer_index_by_src(PEER).is_none(), "its slot was freed");

        let again = arrivals_of(&mut d, &local, &unit, 3_000);
        assert_eq!(again.len(), 1, "a readmission is an arrival, not a refresh");
    }

    /// The Close a node begins with is read with the JOIN behind it, as one message: it ends the member of
    /// another node at the address, told as one that said it goes, and none of the JOIN's own node, however
    /// much was heard of it; and what follows the JOIN in the datagram is read. The CONTROLs are that Close
    /// alone and a node's that goes ahead of a JOIN, which the walk hands back. Turned red by a Close read
    /// apart from its JOIN (`group_control`), by the JOIN's node let go of for it, or by a walk that goes
    /// on from the JOIN's end as if no Close were ahead of it.
    #[test]
    fn the_close_a_node_begins_with_is_read_with_its_join() {
        const NODE: [u8; 4] = [0x22; 4];
        let local = params(&[0x11; 4]);
        let former = crate::handshake_encode::MULTICAST_FORMER_CLOSE;
        let begins = [&former[..], &peer_join(&NODE), &frame_at(0, true)].concat();
        for (stood, sent, ends) in [
            (None, false, 0),
            (Some(NODE), false, 0),
            (Some(NODE), true, 0),
            (Some([0x33; 4]), false, 1),
            (Some([0x33; 4]), true, 1),
        ] {
            let mut d = running::<4>();
            if let Some(stood) = stood {
                heard_of(&mut d, &local, &peer_join(&stood), 1_000);
            }
            if sent {
                heard_of(&mut d, &local, &frame_at(0, true), 1_000);
            }
            let heard = heard_of(&mut d, &local, &begins, 1_000);
            let right = Heard {
                polls: 1,
                lost: alloc::vec![MulticastPeerLostReason::Closed; ends],
                arrived: usize::from(stood != Some(NODE)),
            };
            assert_eq!(heard, right, "{stood:?}, {sent}");
            assert_eq!(d.active_peers(), 1, "{stood:?}, {sent}");
        }
        let mut goes = [0u8; 2];
        crate::handshake_encode::encode_multicast_close_into_slice(&mut goes).expect("it fits");
        let ahead = [&goes[..], &peer_join(&NODE)].concat();
        for goes in [&former[..], &goes, &ahead] {
            let mut d = running::<4>();
            heard_of(&mut d, &local, &peer_join(&NODE), 1_000);
            let next =
                dispatch_multicast_inbound(&mut d, &local, goes, PEER, 1_000, &mut |_| {}, &());
            assert_eq!(next, MulticastRxNext::Close, "CONTROL: {goes:02x?}");
        }
    }

    /// One empty `Frame` at `sn` (below 0x80, one byte on the wire)    /// One empty `Frame` at `sn` (below 0x80, one byte on the wire) on the reliable or the
    /// best-effort channel.
    fn frame_at(sn: u8, reliable: bool) -> Vec<u8> {
        let channel = if reliable {
            wz_codecs::wire_const::FLAG_T_FRAME_R
        } else {
            0
        };
        alloc::vec![wire_const::T_MID_FRAME | channel, sn]
    }

    /// What the walk of one datagram from the member handed on: frames, departures, arrivals.
    #[derive(Debug, Default, PartialEq, Eq)]
    struct Heard {
        polls: usize,
        lost: Vec<MulticastPeerLostReason>,
        arrived: usize,
    }

    impl Heard {
        fn of(&mut self, event: IterationEvent<'_, '_>) {
            match event {
                IterationEvent::Poll(_) => self.polls += 1,
                IterationEvent::MulticastPeerLost(lost) => self.lost.push(lost.reason),
                IterationEvent::MulticastPeerArrived(_) => self.arrived += 1,
                _ => {}
            }
        }
    }

    /// What the records a member sends show of the session's list, over the group's own receive: a
    /// member that says the list or another in its JOIN, one that says none and names a key by a
    /// number it declared none of, on each message that names one, and one that declares as a node
    /// of no list does, whichever comes first. The number shows nothing on the best-effort channel, after a
    /// gap on the reliable one, or of a member whose JOIN says it had spoken. The group is named keys by
    /// number once its opening passed and every member holds the list, and in full from the JOIN that
    /// brings one that has not shown it, which the walk tells ahead of the arrival. Turned red by a
    /// frame's records read for nobody (`hear_what_shows`), by a gap that takes nothing back
    /// (`PeerList::missed`), or by an event told behind the arrival.
    #[cfg(all(wz_hears_lists, feature = "codec-push"))]
    #[test]
    fn what_a_member_says_shows_whether_it_holds_the_sessions_list() {
        use crate::peer_list::Shown;
        use crate::shared_key_ids::{GroupForms, GroupList, KeyIds, ListHolders};
        const KEY: &[u8] = b"lab/listed";
        let frame = |sn: u8, reliable: bool, records: &[&[u8]]| {
            let mut unit = frame_at(sn, reliable);
            records
                .iter()
                .for_each(|record| unit.extend_from_slice(record));
            unit
        };
        // A Declare of the body `body`: a KeyExpr, a Subscriber, a Queryable or a Token under id 1.
        let declare = |header: u8, id: u8, text: &[u8]| {
            let mut record = alloc::vec![0x1e, header, 1, id];
            if !text.is_empty() {
                record.push(text.len() as u8);
                record.extend_from_slice(text);
            }
            record
        };
        let numbered = |kind: u8| declare(kind | 0x40, 5, &[]);
        let in_full = |kind: u8| declare(kind | 0x20, 0, KEY);
        let put: &[u8] = &[0x1d | 0x40, 5, 0x01, 1, b'v'];
        let asks: &[u8] = &[0x19 | 0x20, 9, 0x10 | 0x40 | 0x02, 5];
        let ids = KeyIds::new([(5, "lab/listed")]).expect("a valid list");
        let digest = ids.digest();
        let join = |from: &[u8], list: Option<u64>, sent: u8| {
            let local = params(from);
            let mut tx = MulticastTxConduits::new(sn::mask_from_res(local.seq_num_res));
            for _ in 0..sent {
                tx.mint(crate::qos::Priority::DEFAULT, true);
            }
            let mut room = [0; 256];
            let len = crate::multicast_join::encode_join_saying(
                &local,
                &tx,
                &crate::multicast_join::JoinSays {
                    list,
                    ..Default::default()
                },
                &mut room,
            );
            room[..len.expect("a JOIN in 256 bytes")].to_vec()
        };
        let local = params(&[0x11; 4]);
        let run_of = |stated: bool, list: Option<u64>, sent: u8, units: &[Vec<u8>]| {
            let mut d =
                MulticastDispatcher::<4>::new(MulticastConfig::new(5_000).scoping_members());
            assert!(d.create().open());
            assert!(!d.notify_link_ready().release());
            let forms = GroupForms {
                names: true,
                vouched: true,
            };
            let holders = match stated {
                // The member's zid, [0x22; 4].
                true => alloc::vec![0x2222_2222],
                false => Vec::new(),
            };
            d.set_key_list(Some(
                GroupList::new(ids.clone(), forms)
                    .held_by(ListHolders::new(holders).expect("the list fits")),
            ));
            assert_eq!(d.names_by_list(1, 10), Some(false), "it just joined");
            let mut told = Vec::new();
            let joined = join(&[0x22; 4], list, sent);
            for unit in core::iter::once(&joined).chain(units) {
                dispatch_multicast_inbound(
                    &mut d,
                    &local,
                    unit,
                    PEER,
                    1,
                    &mut |event: IterationEvent<'_, '_>| match event {
                        IterationEvent::MulticastKeysInFull => told.push("full"),
                        IterationEvent::MulticastPeerArrived(_) => told.push("arrived"),
                        _ => {}
                    },
                    &(),
                );
            }
            let row = d.peer_index_by_src(PEER).expect("the member's row");
            let shown = d.shown_at(row).expect("a member");
            assert_eq!(d.names_by_list(5_500, 10), Some(false), "still opening");
            assert_eq!(d.names_by_list(5_501, 10), Some(shown == Shown::Holds));
            assert!(d.close_by_src(PEER, 5_501).is_some());
            assert_eq!(d.names_by_list(5_502, 10), Some(false), "nobody hears it");
            let held_to = stated && list.is_none();
            // Said once: by the JOIN of a member that is not held to the list, or by what shows that
            // one the deployment states to hold it does not.
            match (list == digest && digest.is_some()) || held_to {
                true if held_to && shown == Shown::Lacks => assert_eq!(told, ["arrived", "full"]),
                true => assert_eq!(told, ["arrived"]),
                false => assert_eq!(told, ["full", "arrived"]),
            }
            shown
        };
        let run = |list: Option<u64>, sent: u8, units: &[Vec<u8>]| run_of(false, list, sent, units);
        let first = |record: &[u8]| run(None, 0, &[frame(0, true, &[record])]);

        assert_eq!(run(digest, 7, &[]), Shown::Holds);
        assert_eq!(run(digest.map(|digest| digest ^ 1), 0, &[]), Shown::Lacks);
        assert_eq!(run(None, 0, &[]), Shown::Unknown);
        let (keyexpr, subscriber, queryable, token) = (0x00, 0x02, 0x04, 0x06);
        for record in [
            put,
            asks,
            &numbered(subscriber),
            &numbered(queryable),
            &numbered(token),
        ] {
            assert_eq!(first(record), Shown::Holds, "{record:x?}");
        }
        for kind in [keyexpr, subscriber, queryable, token] {
            assert_eq!(first(&in_full(kind)), Shown::Lacks, "{kind:x}");
        }
        assert_eq!(
            run(None, 0, &[frame(0, true, &[&in_full(keyexpr), put])]),
            Shown::Lacks,
            "a number it declared"
        );
        let stated = |record: &[u8]| run_of(true, None, 0, &[frame(0, true, &[record])]);
        assert_eq!(stated(put), Shown::Holds, "stated to hold it");
        assert_eq!(stated(&in_full(token)), Shown::Lacks, "against the word");
        assert_eq!(run(None, 0, &[frame(0, false, &[put])]), Shown::Unknown);
        assert_eq!(run(None, 0, &[frame(1, true, &[put])]), Shown::Unknown);
        assert_eq!(run(None, 7, &[frame(7, true, &[put])]), Shown::Unknown);
    }

    /// Every mode of `reliable-gap-reconnect`. The policy reopens a unicast link; a group has no
    /// link to reopen, so a member's walk reads none of them.
    const EVERY_GAP_MODE: [crate::policy::ReliableGapReconnect; 4] = [
        crate::policy::ReliableGapReconnect::Off,
        crate::policy::ReliableGapReconnect::UntilDeclarationsSynced,
        crate::policy::ReliableGapReconnect::UntilDeclarationsSyncedWhenBegun,
        crate::policy::ReliableGapReconnect::Always,
    ];

    /// A frame whose reliable channel jumped forward, before anything ended the member's
    /// declarations, is handed on and its member kept under every mode of
    /// `reliable-gap-reconnect`: the gate skips to the frame's number and the member's later
    /// frames are handed on as they come. Turned red by a walk that lets the member go for the
    /// jump, or that refuses the frames after it until a JOIN.
    #[test]
    fn a_reliable_jump_keeps_the_member_and_hands_on_its_later_frames() {
        fn feed(
            d: &mut MulticastDispatcher<4>,
            local: &MulticastParams,
            unit: &[u8],
            now_ms: u64,
        ) -> Heard {
            let mut heard = Heard::default();
            let next = dispatch_multicast_inbound(
                d,
                local,
                unit,
                PEER,
                now_ms,
                &mut |event| heard.of(event),
                &(),
            );
            assert_eq!(next, MulticastRxNext::Done);
            heard
        }
        let one_poll = Heard {
            polls: 1,
            ..Heard::default()
        };
        let mut ran = 0usize;
        for mode in EVERY_GAP_MODE {
            let mut local = params(&[0x11; 4]);
            // A build that holds the policy at one value tests that value alone.
            if local.policy.select_reliable_gap_reconnect(mode).is_err() {
                continue;
            }
            ran += 1;
            let mut d = running::<4>();
            let mut unit = peer_join(&[0x22; 4]);
            unit.extend_from_slice(&frame_at(0, true));
            assert_eq!(
                feed(&mut d, &local, &unit, 1),
                Heard {
                    polls: 1,
                    arrived: 1,
                    ..Heard::default()
                },
                "{mode:?}: CONTROL"
            );
            for (sn, now_ms) in [(5u8, 2u64), (6, 3), (7, 4)] {
                assert_eq!(
                    feed(&mut d, &local, &frame_at(sn, true), now_ms),
                    one_poll,
                    "{mode:?}: the reliable frame at {sn}"
                );
            }
            assert!(d.peer_index_by_src(PEER).is_some(), "{mode:?}: kept");
            assert_eq!(d.active_peers(), 1, "{mode:?}");
        }
        assert!(ran > 0, "no mode of the policy is in this build's domain");
    }

    /// The walks that reassemble keep a member whose reliable channel jumped, whether the jump is
    /// a `Frame` or a `Fragment`, under every mode of `reliable-gap-reconnect`, and hand on the
    /// member's next frame: the walk of a whole datagram and the walk of one its transport keeps
    /// (the one a cooperative engine's group reads). Turned red by a walk of either form that lets
    /// the member go for the jump.
    #[test]
    #[cfg(all(feature = "reassembly", feature = "transport-fragmentation"))]
    fn a_reliable_jump_keeps_the_member_on_the_walks_that_reassemble() {
        use crate::reassembly_dispatch::{ReassemblyConfig, ReassemblyDispatcher};

        /// A chain start or continuation with no markers: `R` and `M` set, two bytes.
        fn fragment_at(sn: u8) -> Vec<u8> {
            alloc::vec![
                wire_const::T_MID_FRAGMENT
                    | wz_codecs::wire_const::FLAG_T_FRAGMENT_R
                    | wz_codecs::wire_const::FLAG_T_FRAGMENT_M,
                sn,
                0xAB,
                0xCD,
            ]
        }

        /// The member's beacon announcing no patch level, so a fragment without markers starts
        /// its chain.
        fn silent_join() -> Vec<u8> {
            let p = params(&[0x22; 4]);
            let beacon = encode_join(
                &p,
                &MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res)),
            );
            crate::multicast_join::join_without_chain(&beacon)
        }

        fn feed(
            kept: bool,
            d: &mut MulticastDispatcher<4>,
            r: &mut ReassemblyDispatcher<4, 4096>,
            local: &MulticastParams,
            unit: &[u8],
            now_ms: u64,
        ) -> Heard {
            let mut heard = Heard::default();
            let datagram = GroupDatagram {
                bytes: unit,
                src: PEER,
                now_ms,
            };
            if kept {
                let mut sink = |event: IterationEvent<'_, '_>| heard.of(event);
                let stopped = dispatch_multicast_inbound_kept(
                    &mut TableRef::of(d),
                    r,
                    local,
                    datagram,
                    GroupWalk {
                        resume: None,
                        may_stop: false,
                    },
                    &mut sink,
                    &(),
                );
                assert_eq!(stopped, None);
            } else {
                dispatch_multicast_inbound_reassembling(
                    d,
                    r,
                    local,
                    datagram,
                    &mut |event| heard.of(event),
                    &(),
                );
            }
            heard
        }

        let mut ran = 0usize;
        for kept in [false, true] {
            for mode in EVERY_GAP_MODE {
                let mut local = params(&[0x11; 4]);
                if local.policy.select_reliable_gap_reconnect(mode).is_err() {
                    continue;
                }
                ran += 1;
                for jump in [frame_at(5, true), fragment_at(5)] {
                    let mut d = running::<4>();
                    let mut r: ReassemblyDispatcher<4, 4096> =
                        ReassemblyDispatcher::new(ReassemblyConfig::new(2, 5_000));
                    let joined = feed(kept, &mut d, &mut r, &local, &silent_join(), 0);
                    assert_eq!(joined.arrived, 1, "{kept} {mode:?}");
                    feed(kept, &mut d, &mut r, &local, &fragment_at(0), 1);
                    assert_eq!(r.active_chains(), 1, "{kept} {mode:?}: CONTROL: open");
                    let heard = feed(kept, &mut d, &mut r, &local, &jump, 2);
                    assert!(heard.lost.is_empty(), "{kept} {mode:?} {jump:02x?}");
                    assert!(
                        d.peer_index_by_src(PEER).is_some(),
                        "{kept} {mode:?} {jump:02x?}: kept"
                    );
                    let next = feed(kept, &mut d, &mut r, &local, &frame_at(6, true), 3);
                    assert!(next.lost.is_empty(), "{kept} {mode:?} {jump:02x?}");
                    assert_eq!(
                        next.polls, 1,
                        "{kept} {mode:?} {jump:02x?}: the next frame is handed on"
                    );
                    assert!(d.peer_index_by_src(PEER).is_some(), "{kept} {mode:?}");
                }
            }
        }
        assert!(ran > 0, "no mode of the policy is in this build's domain");
    }

    /// One fragment of the member's reliable channel at `sn`, with no markers.
    #[cfg(all(feature = "reassembly", feature = "codec-push"))]
    fn fragment(sn: u8, more: bool, payload: &[u8]) -> Vec<u8> {
        let more = if more {
            wz_codecs::wire_const::FLAG_T_FRAGMENT_M
        } else {
            0
        };
        let mut unit = alloc::vec![
            wire_const::T_MID_FRAGMENT | wz_codecs::wire_const::FLAG_T_FRAGMENT_R | more,
            sn,
        ];
        unit.extend_from_slice(payload);
        unit
    }

    /// What a node declared before its JOIN was heard is read behind it, in the order it came and
    /// told by when it did, where its numbers run up to the one the JOIN says comes next, a frame
    /// or a fragment that declares nothing passed over. An answer to an Interest and its end, a frame
    /// of the best-effort channel, what a number is missing behind, what came a JOIN's interval ago and
    /// what a JOIN says is yet to come are read by nobody, and nothing is read twice. Turned red by a
    /// frame dropped for the want of its member (`keep_unmet`), or by a JOIN whose number is not asked
    /// (`hand_unmet`).
    #[test]
    #[cfg(all(wz_keeps_unmet, feature = "codec-push"))]
    fn what_a_node_declared_before_its_join_is_read_behind_it() {
        use crate::wire_id::EntityId;

        /// The tokens handed, each with the last entity id handed out as it came, and the last now.
        #[derive(Default)]
        struct Told {
            tokens: Vec<(u64, EntityId)>,
            came: Option<EntityId>,
            given: EntityId,
        }
        impl EventSink for Told {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {}

            fn record(&mut self, record: crate::driver_loop::InPlaceRecord<'_, '_>) {
                use wz_codecs::declare::DeclareViewVariant as V;
                if let Some(V::CodecZenohDeclToken(token)) = record.declare().map(|d| &d.body) {
                    let came = self.came.unwrap_or(EntityId::MAX);
                    self.tokens.push((token.id, came));
                }
            }

            fn given(&self) -> EntityId {
                self.given
            }

            fn came_after(&mut self, given: EntityId) {
                self.came = Some(given);
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        const INTERVAL_MS: u64 = 100;
        const NOW: EntityId = EntityId::MAX;
        let token = |sn: u8, id: u64| {
            let declare = fx::declare_envelope_decl_token(fx::decl_token(id, 0, Some("k")));
            crate::frame_encode::encode_frame_with_declare(u64::from(sn), declare, true)
        };
        let answer = |sn: u8, id: u64| {
            let token = fx::decl_token(id, 0, Some("k"));
            let declare = fx::declare_envelope_decl_token_with_interest(token, 5);
            crate::frame_encode::encode_frame_with_declare(u64::from(sn), declare, true)
        };
        let ended = |sn: u8| {
            let declare = fx::declare_envelope_decl_final_with_interest(5);
            crate::frame_encode::encode_frame_with_declare(u64::from(sn), declare, true)
        };
        let beside = |sn: u8, id: u64| {
            let declare = fx::declare_envelope_decl_token(fx::decl_token(id, 0, Some("k")));
            crate::frame_encode::encode_frame_with_declare(u64::from(sn), declare, false)
        };
        let join = |next: u8| {
            let p = params(&[0x22; 4]);
            let mut sent = MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res));
            for _ in 0..next {
                let _ = sent.mint(crate::qos::Priority::DEFAULT, true);
            }
            encode_join(&p, &sent)
        };
        let local = MulticastParams {
            join_interval_ms: INTERVAL_MS,
            ..params(&[0x11; 4])
        };
        // Each unit with when it comes; an id more is handed out behind each.
        let told = |units: &[(u64, Vec<u8>)]| {
            let (mut d, mut rows) = running_own();
            let mut sink = Told::default();
            for (now_ms, unit) in units {
                walk_group_kept(
                    &mut TableRef::of(&mut d),
                    &mut rows,
                    &local,
                    GroupDatagram {
                        bytes: unit,
                        src: PEER,
                        now_ms: *now_ms,
                    },
                    GroupWalk {
                        resume: None,
                        may_stop: false,
                    },
                    &mut sink,
                    &(),
                );
                sink.given += 1;
            }
            sink.tokens
        };

        assert_eq!(
            told(&[
                (1, token(0, 7)),
                (2, token(1, 8)),
                (3, join(2)),
                (4, token(2, 9))
            ]),
            [(7, 0), (8, 1), (9, NOW)],
            "in their order, and the next as it comes"
        );
        assert_eq!(
            told(&[(1, token(0, 7)), (2, join(1)), (3, join(1))]),
            [(7, 0)],
            "read once"
        );
        assert_eq!(
            told(&[
                (1, token(0, 7)),
                (2, answer(1, 8)),
                (3, ended(2)),
                (4, join(3))
            ]),
            [(7, 0)],
            "no answer to what this node or another asked"
        );
        assert_eq!(
            told(&[(1, token(0, 7)), (2, beside(9, 8)), (3, join(1))]),
            [(7, 0)],
            "nor what came best effort"
        );
        assert_eq!(
            told(&[
                (1, token(0, 7)),
                (2, fragment(1, true, b"part")),
                (3, join(2))
            ]),
            [(7, 0)],
            "past a fragment"
        );
        let nobody: [(u64, EntityId); 0] = [];
        assert_eq!(
            told(&[
                (1, token(0, 7)),
                (2, fragment(2, true, b"part")),
                (3, join(3))
            ]),
            nobody,
            "a fragment missing one ahead of it"
        );
        assert_eq!(
            told(&[(1, token(0, 7)), (2, token(2, 8)), (3, join(3))]),
            [(8, 1)],
            "a frame missing ahead of the second"
        );
        assert_eq!(
            told(&[(1, token(0, 7)), (2, join(3))]),
            nobody,
            "a frame missing ahead of the JOIN"
        );
        assert_eq!(
            told(&[(1, token(1, 7)), (2, join(1))]),
            nobody,
            "yet to come by the JOIN"
        );
        let late = 1 + INTERVAL_MS;
        assert_eq!(
            told(&[(1, token(0, 7)), (late - 1, join(1))]),
            [(7, 0)],
            "CONTROL: within the interval"
        );
        assert_eq!(
            told(&[(1, token(0, 7)), (late, join(1))]),
            nobody,
            "past it"
        );
    }

    /// What a node said before its JOIN was heard shows that it is in the life of that JOIN, as what it
    /// says next would: another life met behind it gives the lines held of this one the lease they end
    /// by. Turned red by a frame read behind its JOIN that its node's machine is not told of
    /// (`MulticastDispatcher::said_ahead`).
    #[test]
    #[cfg(all(wz_keeps_unmet, feature = "codec-push"))]
    fn what_a_node_said_before_its_join_shows_the_life_of_it() {
        use crate::member_duty::Duty;

        #[derive(Default)]
        struct Told(Vec<Duty>);
        impl EventSink for Told {
            fn event(&mut self, event: IterationEvent<'_, '_>) {
                if let IterationEvent::MulticastNodeDuties(told) = event {
                    self.0.extend(told.duties);
                }
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        let token = |sn: u8| {
            let declare = fx::declare_envelope_decl_token(fx::decl_token(7, 0, Some("k")));
            crate::frame_encode::encode_frame_with_declare(u64::from(sn), declare, true)
        };
        let join = |next: u8| {
            let p = params(&[0x22; 4]);
            let mut sent = MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res));
            for _ in 0..next {
                let _ = sent.mint(crate::qos::Priority::DEFAULT, true);
            }
            encode_join(&p, &sent)
        };
        let local = MulticastParams {
            join_interval_ms: 100,
            ..params(&[0x11; 4])
        };
        // Beside the address a node is met at first, what the last of the units it says from another had
        // its lines do.
        const BESIDE: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 7448);
        let told = |units: &[Vec<u8>]| {
            let (mut d, mut rows) = running_own();
            let mut last = Vec::new();
            let met = join(0);
            let units =
                core::iter::once((BESIDE, &met)).chain(units.iter().map(|unit| (PEER, unit)));
            for (now_ms, (src, unit)) in (1..).zip(units) {
                let mut sink = Told::default();
                walk_group_kept(
                    &mut TableRef::of(&mut d),
                    &mut rows,
                    &local,
                    GroupDatagram {
                        bytes: unit,
                        src,
                        now_ms,
                    },
                    GroupWalk {
                        resume: None,
                        may_stop: false,
                    },
                    &mut sink,
                    &(),
                );
                last = sink.0;
            }
            last
        };
        assert_eq!(
            told(&[token(0), join(1), join(0)]),
            [Duty::DoubtLife],
            "said ahead of the JOIN"
        );
        assert_eq!(
            told(&[join(0), token(0), join(0)]),
            [Duty::DoubtLife],
            "CONTROL: behind it"
        );
        assert_eq!(
            told(&[join(1), join(0)]),
            [Duty::DoubtLifeAgain],
            "CONTROL: never"
        );
    }

    /// What is kept for a JOIN lies in one of the members' chain buffers, borrowed with the first
    /// declaration kept, whichever node said it, and given back with the last: read behind the JOIN,
    /// made void by a number missing, past its time at the sweep the group has due for it, at the
    /// session's end, or as a member's message finds no other buffer. The last buffer free is not
    /// borrowed, and a frame that declares nothing borrows none. Turned red by a buffer that stays
    /// borrowed (`MemberRejoin::settle_unmet`), by a group with nothing due while one is
    /// (`MemberRejoin::due_ms`), or by a message dropped for the want of the one borrowed
    /// (`MemberRejoin::read`).
    #[test]
    #[cfg(all(wz_keeps_unmet, feature = "codec-push"))]
    fn what_is_kept_for_a_join_borrows_a_chain_buffer() {
        const INTERVAL_MS: u64 = 100;
        /// The buffers the members claim of ([`OwnChains`]).
        const BUFFERS: usize = 4;

        struct Group {
            table: OwnTable,
            chains: OwnChains,
            local: MulticastParams,
            tokens: usize,
        }
        struct Tokens<'t>(&'t mut usize);
        impl EventSink for Tokens<'_> {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {}

            fn record(&mut self, record: crate::driver_loop::InPlaceRecord<'_, '_>) {
                *self.0 += usize::from(record.declare().is_some());
            }

            fn takes_units(&mut self, _begun: bool) {}
        }
        impl Group {
            fn new() -> Self {
                let (table, chains) = running_own();
                let local = MulticastParams {
                    join_interval_ms: INTERVAL_MS,
                    ..params(&[0x11; 4])
                };
                Self {
                    table,
                    chains,
                    local,
                    tokens: 0,
                }
            }

            /// Read `unit` of node `node`, and answer the buffers left to claim.
            fn feed(&mut self, node: u8, unit: &[u8], now_ms: u64) -> usize {
                let port = 7_000 + u16::from(node);
                walk_group_kept(
                    &mut TableRef::of(&mut self.table),
                    &mut self.chains,
                    &self.local,
                    GroupDatagram {
                        bytes: unit,
                        src: SocketAddr::new(PEER.ip(), port),
                        now_ms,
                    },
                    GroupWalk {
                        resume: None,
                        may_stop: false,
                    },
                    &mut Tokens(&mut self.tokens),
                    &(),
                );
                claims_left(&self.chains)
            }

            /// Sweep at `now_ms`, and answer the buffers left to claim.
            fn sweep(&mut self, now_ms: u64) -> usize {
                let mut sink = Tokens(&mut self.tokens);
                sweep_group_kept(
                    &mut TableRef::of(&mut self.table),
                    &mut self.chains,
                    now_ms,
                    &mut Held::of(&mut sink),
                );
                claims_left(&self.chains)
            }
        }

        let token = |sn: u8| {
            let declare = fx::declare_envelope_decl_token(fx::decl_token(7, 0, Some("k")));
            crate::frame_encode::encode_frame_with_declare(u64::from(sn), declare, true)
        };
        // With no chain markers, so a fragment without one starts a message.
        let join = |node: u8, next: u8| {
            let p = params(&[0x20 + node; 4]);
            let mut sent = MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res));
            for _ in 0..next {
                let _ = sent.mint(crate::qos::Priority::DEFAULT, true);
            }
            crate::multicast_join::join_without_chain(&encode_join(&p, &sent))
        };

        let mut group = Group::new();
        assert_eq!(
            group.feed(1, &frame_at(0, true), 1),
            BUFFERS,
            "no declaration"
        );
        assert_eq!(group.chains.due_ms(), u64::MAX);
        assert_eq!(group.feed(1, &token(1), 2), BUFFERS - 1);
        assert_eq!(group.feed(2, &token(0), 3), BUFFERS - 1, "one for them all");
        assert_eq!(group.chains.due_ms(), 2 + INTERVAL_MS, "the first of them");
        assert_eq!(group.feed(1, &join(1, 2), 4), BUFFERS - 1, "the other's");
        assert_eq!(group.tokens, 1);
        assert_eq!(group.chains.due_ms(), 3 + INTERVAL_MS);
        assert_eq!(group.sweep(2 + INTERVAL_MS), BUFFERS - 1, "CONTROL");
        assert_eq!(group.sweep(3 + INTERVAL_MS), BUFFERS, "past its time");
        assert_eq!(group.chains.due_ms(), u64::MAX);

        assert_eq!(group.feed(3, &token(0), 200), BUFFERS - 1);
        assert_eq!(group.feed(3, &join(3, 1), 201), BUFFERS, "read");
        assert_eq!(group.tokens, 2);
        assert_eq!(group.feed(4, &token(0), 202), BUFFERS - 1);
        assert_eq!(
            group.feed(4, &fragment(2, true, b"part"), 203),
            BUFFERS,
            "a number missing"
        );
        assert_eq!(group.feed(4, &token(3), 204), BUFFERS - 1);
        group.chains.let_go_every();
        assert_eq!(claims_left(&group.chains), BUFFERS, "the session's end");

        let mut group = Group::new();
        for node in 1..=4 {
            assert_eq!(group.feed(node, &join(node, 0), 1), BUFFERS);
        }
        let first = fragment(0, true, b"part");
        assert_eq!(group.feed(1, &first, 2), 3);
        assert_eq!(group.feed(2, &first, 2), 2);
        assert_eq!(group.feed(5, &token(0), 3), 1);
        assert_eq!(group.feed(3, &first, 4), 0, "the last one free");
        assert_ne!(group.chains.due_ms(), u64::MAX, "CONTROL: still kept");
        assert_eq!(group.feed(4, &first, 5), 0);
        assert!(holds_reliable(&mut group.table, 3), "the message's now");
        assert_eq!(group.chains.due_ms(), u64::MAX);

        let mut group = Group::new();
        for node in 1..=3 {
            group.feed(node, &join(node, 0), 1);
            group.feed(node, &first, 2);
        }
        assert_eq!(group.feed(5, &token(0), 3), 1, "left to a message");
        assert_eq!(group.chains.due_ms(), u64::MAX);
        assert_eq!(group.feed(5, &join(5, 1), 4), 1);
        assert_eq!(group.tokens, 0, "dropped, as it was before");
    }

    /// A member's message in two fragments rejoins in the member's own buffers on the walk of a
    /// datagram the transport keeps, and is handed once, whole, at its last fragment; the buffer
    /// goes back then. A jump of the member's reliable channel keeps the member, even under
    /// `reliable-gap-reconnect = always`. Turned red by a kept walk that stages a member's
    /// fragment anywhere but its own row (`MemberChains::stage`), or that lets a member go for a
    /// jump.
    #[test]
    #[cfg(all(feature = "reassembly", feature = "codec-push"))]
    fn a_members_fragments_rejoin_in_its_own_buffers_on_the_kept_walk() {
        /// What the walk handed: the messages decoded, the ones that did not, the departures.
        #[derive(Debug, Default, PartialEq, Eq)]
        struct Walked {
            handed: usize,
            refused: usize,
            lost: usize,
        }

        fn feed(
            d: &mut OwnTable,
            rows: &mut OwnChains,
            local: &MulticastParams,
            unit: &[u8],
            now_ms: u64,
        ) -> Walked {
            let mut walked = Walked::default();
            let mut sink = |event: IterationEvent<'_, '_>| match event {
                IterationEvent::Poll(crate::driver_loop::DriverLoopOutcome::ParseError(_)) => {
                    walked.refused += 1;
                }
                IterationEvent::Poll(_) | IterationEvent::InPlace(_) => walked.handed += 1,
                IterationEvent::MulticastPeerLost(_) => walked.lost += 1,
                _ => {}
            };
            let stopped = walk_group_kept(
                &mut TableRef::of(d),
                rows,
                local,
                GroupDatagram {
                    bytes: unit,
                    src: PEER,
                    now_ms,
                },
                GroupWalk {
                    resume: None,
                    may_stop: false,
                },
                &mut sink,
                &(),
            );
            assert_eq!(stopped, None);
            walked
        }

        let member = params(&[0x22; 4]);
        let silent_join = crate::multicast_join::join_without_chain(&encode_join(
            &member,
            &MulticastTxConduits::new(sn::mask_from_res(member.seq_num_res)),
        ));
        let push = wz_codecs_test_support::TestWire::wire(
            &crate::push_build::build_push_literal("a/1", b"v").expect("a literal put"),
        );
        let (head, tail) = push.split_at(push.len() / 2);

        let mut local = params(&[0x11; 4]);
        let (mut d, mut rows) = running_own();
        feed(&mut d, &mut rows, &local, &silent_join, 0);
        let row = d
            .peer_index_by_src(PEER)
            .expect("the JOIN admitted the member");
        assert_eq!(
            feed(&mut d, &mut rows, &local, &fragment(0, true, head), 1),
            Walked::default()
        );
        assert!(
            holds_reliable(&mut d, row),
            "the first fragment claims the row's buffer"
        );
        assert_eq!(
            feed(&mut d, &mut rows, &local, &fragment(1, false, tail), 2),
            Walked {
                handed: 1,
                ..Walked::default()
            },
            "handed once, whole"
        );
        assert!(
            !holds_reliable(&mut d, row),
            "the buffer goes back with the message"
        );

        if local
            .policy
            .select_reliable_gap_reconnect(crate::policy::ReliableGapReconnect::Always)
            .is_ok()
        {
            feed(&mut d, &mut rows, &local, &fragment(2, true, head), 3);
            assert!(
                holds_reliable(&mut d, row),
                "CONTROL: a partial message holds the buffer"
            );
            assert_eq!(
                feed(&mut d, &mut rows, &local, &frame_at(9, true), 4).lost,
                0,
                "a jump under always keeps the member"
            );
            assert!(d.peer_index_by_src(PEER).is_some(), "the member stands");
        }
    }

    /// Where a session chose its members' fragments to rejoin, the Router of the group's face or
    /// each member's own buffers, every call the one walk makes of the chains goes to that kind
    /// and to no other: a fragment staged and its message handed once, whole; a partial message
    /// left by a stale frame, and dropped with the member's Close, past a Router's deadline, with
    /// the member's lease, past the bound of a message, and with every chain of the group. The
    /// CONTROL of each drop is the partial message held before it. Turned red by an arm of `ChosenChains` that hands a call to the other kind
    /// or to none.
    #[test]
    #[cfg(all(feature = "reassembly", feature = "codec-push"))]
    fn chosen_chains_rejoin_a_members_fragments_where_the_session_chose() {
        use crate::group_step::{ChosenChains, GroupChains, GroupRead};
        use crate::reassembly_dispatch::{ReassemblyConfig, ReassemblyDispatcher};
        type Router = ReassemblyDispatcher<4, OWN_BYTES>;
        type OwnRow = crate::member_row::RowWithChains<core::cell::Cell<u64>, OwnBufs>;
        type Fixed = crate::table_growth::FixedTable;

        /// One group: its table, both kinds of chains, and which one its session chose.
        struct Group {
            table: OwnTable,
            router: Router,
            own: OwnChains,
            to_router: bool,
            local: MulticastParams,
        }

        impl Group {
            /// `f` over the chosen chains and the table.
            fn with<T>(
                &mut self,
                f: impl FnOnce(&mut ChosenChains<'_, Router, OwnChains>, &mut OwnTable) -> T,
            ) -> T {
                let mut chosen = if self.to_router {
                    ChosenChains::Router(&mut self.router)
                } else {
                    ChosenChains::Own(&mut self.own)
                };
                f(&mut chosen, &mut self.table)
            }

            /// The messages `unit` handed, and the departures.
            fn feed(&mut self, unit: &[u8], now_ms: u64) -> (usize, usize) {
                let local = self.local.clone();
                let (mut handed, mut lost) = (0, 0);
                let mut sink = |event: IterationEvent<'_, '_>| match event {
                    IterationEvent::Poll(_) | IterationEvent::InPlace(_) => handed += 1,
                    IterationEvent::MulticastPeerLost(_) => lost += 1,
                    _ => {}
                };
                let stopped = self.with(|chains, table| {
                    chains.walk(
                        &mut TableRef::of(table),
                        &local,
                        GroupRead {
                            datagram: GroupDatagram {
                                bytes: unit,
                                src: PEER,
                                now_ms,
                            },
                            resume: None,
                            may_stop: false,
                        },
                        &mut sink,
                        &(),
                    )
                });
                assert_eq!(stopped, None);
                (handed, lost)
            }

            /// Whether the Router holds a partial message, and whether the members' own buffers do.
            fn holds(&self) -> (bool, bool) {
                (
                    self.router.active_chains() != 0,
                    claims_left(&self.own) != 4,
                )
            }

            fn due_ms(&mut self) -> u64 {
                self.with(|chains, _| GroupChains::<4, Fixed, OwnRow>::due_ms(chains))
            }

            /// The departures a sweep at `now_ms` told.
            fn sweep(&mut self, now_ms: u64) -> usize {
                let mut lost = 0;
                let mut sink = |event: IterationEvent<'_, '_>| {
                    if let IterationEvent::MulticastPeerLost(_) = event {
                        lost += 1;
                    }
                };
                self.with(|chains, table| {
                    chains.sweep(&mut TableRef::of(table), now_ms, &mut Held::of(&mut sink));
                });
                lost
            }
        }

        let member = params(&[0x22; 4]);
        let join = crate::multicast_join::join_without_chain(&encode_join(
            &member,
            &MulticastTxConduits::new(sn::mask_from_res(member.seq_num_res)),
        ));
        let push = wz_codecs_test_support::TestWire::wire(
            &crate::push_build::build_push_literal("a/1", b"v").expect("a literal put"),
        );
        let (first, last) = push.split_at(push.len() / 2);
        let mut close = [0u8; 2];
        let len = crate::handshake_encode::encode_multicast_close_into_slice(&mut close)
            .expect("a Close fits two bytes");
        let close = &close[..len];

        for to_router in [true, false] {
            let held = (to_router, !to_router);
            let (table, own) = running_own();
            let mut group = Group {
                table,
                router: Router::new(ReassemblyConfig::new(4, 1_000)),
                own,
                to_router,
                local: params(&[0x11; 4]),
            };
            group.feed(&join, 0);
            assert_eq!(group.feed(&fragment(0, true, first), 1), (0, 0));
            assert_eq!(group.holds(), held, "staged where it chose: {to_router}");
            assert_eq!(
                group.due_ms() != u64::MAX,
                to_router,
                "a Router's chain has a deadline, a member's own buffer none"
            );
            assert_eq!(
                group.feed(&fragment(1, false, last), 2),
                (1, 0),
                "handed once, whole: {to_router}"
            );
            assert_eq!(group.holds(), (false, false));

            group.feed(&fragment(2, true, first), 3);
            assert_eq!(group.holds(), held, "CONTROL: a partial message");
            group.feed(&frame_at(0, true), 4);
            assert_eq!(group.holds(), held, "a stale frame: {to_router}");
            assert_eq!(group.feed(close, 6), (0, 1));
            assert_eq!(group.holds(), (false, false), "its Close: {to_router}");

            group.feed(&join, 7);
            group.feed(&fragment(0, true, first), 8);
            assert_eq!(group.holds(), held, "CONTROL: a partial message");
            assert_eq!(group.sweep(1_508), 0);
            assert_eq!(
                group.holds(),
                (false, !to_router),
                "a Router's chain past its deadline, a member's own buffer with none"
            );
            group.feed(&fragment(1, true, first), 1_509);
            assert_eq!(group.holds(), held, "CONTROL: a partial message");
            let lost = group.sweep(60_000) + group.sweep(120_000);
            assert_eq!(lost, 1, "its lease: {to_router}");
            assert_eq!(group.holds(), (false, false), "its lease: {to_router}");

            group.with(|chains, _| {
                GroupChains::<4, Fixed, OwnRow>::bound_messages(chains, push.len() - 1);
            });
            group.feed(&join, 120_001);
            group.feed(&fragment(0, true, first), 120_002);
            assert_eq!(group.holds(), held, "CONTROL: under the bound so far");
            assert_eq!(
                group.feed(&fragment(1, false, last), 120_003),
                (0, 0),
                "past the bound: {to_router}"
            );

            group.feed(&fragment(2, true, first), 120_004);
            assert_eq!(group.holds(), held, "CONTROL: a partial message");
            group.with(|chains, _| GroupChains::<4, Fixed, OwnRow>::let_go_every(chains));
            assert_eq!(group.holds(), (false, false), "every chain: {to_router}");
        }
    }

    /// The frames a member's datagram `unit` lends on the walk of a datagram the transport keeps,
    /// counted by the report of each (an empty frame reports one).
    #[cfg(feature = "reassembly")]
    fn kept_frames(
        d: &mut OwnTable,
        rows: &mut OwnChains,
        local: &MulticastParams,
        unit: &[u8],
    ) -> usize {
        let mut polls = 0usize;
        let mut sink = |event: IterationEvent<'_, '_>| {
            if matches!(event, IterationEvent::Poll(_)) {
                polls += 1;
            }
        };
        let stopped = walk_group_kept(
            &mut TableRef::of(d),
            rows,
            local,
            GroupDatagram {
                bytes: unit,
                src: PEER,
                now_ms: 1,
            },
            GroupWalk {
                resume: None,
                may_stop: false,
            },
            &mut sink,
            &(),
        );
        assert_eq!(stopped, None, "a walk that may not stop goes to the end");
        polls
    }

    /// The frames a member's datagram `unit` lends on the walk of a whole datagram.
    #[cfg(feature = "reassembly")]
    fn whole_frames(d: &mut OwnTable, local: &MulticastParams, unit: &[u8]) -> usize {
        let mut polls = 0usize;
        dispatch_multicast_inbound(
            d,
            local,
            unit,
            PEER,
            1,
            &mut |event| {
                if matches!(event, IterationEvent::Poll(_)) {
                    polls += 1;
                }
            },
            &(),
        );
        polls
    }

    /// A member's `Frame` whose own extension chain holds a mandatory entry no reader knows is
    /// refused whole by both walks of a group's datagram, as zenoh's decode of a frame refuses it,
    /// and its sequence number is not taken: a frame of the same number is lent after it. The
    /// controls: the QoS extension, which every reader knows, and an unknown entry that is not
    /// mandatory are lent. Turned red by a member's walk that reads a frame's head without
    /// judging its chain (`unit_walk::read_head`, `dispatch_multicast_frame_in_place`).
    #[test]
    #[cfg(feature = "reassembly")]
    fn a_members_frame_whose_own_chain_must_be_refused_is_lent_nothing() {
        /// An empty reliable `Frame` at `sn` whose own chain is `chain`.
        fn frame_with(sn: u8, chain: &[u8]) -> Vec<u8> {
            let mut unit = alloc::vec![
                wire_const::T_MID_FRAME
                    | wz_codecs::wire_const::FLAG_T_FRAME_R
                    | wz_codecs::wire_const::FLAG_T_Z,
                sn,
            ];
            unit.extend_from_slice(chain);
            unit
        }
        // The QoS extension at priority Data; a unit extension of id 0xF, not mandatory; the
        // same, mandatory.
        const QOS: &[u8] = &[0x31, 0x05];
        const UNKNOWN: &[u8] = &[0x0F];
        const UNKNOWN_MANDATORY: &[u8] = &[0x1F];

        let local = params(&[0x11; 4]);
        let (mut d, mut rows) = running_own();
        assert_eq!(
            kept_frames(&mut d, &mut rows, &local, &peer_join(&[0x22; 4])),
            0
        );
        assert!(
            d.peer_index_by_src(PEER).is_some(),
            "the JOIN admitted the member"
        );
        assert_eq!(
            kept_frames(&mut d, &mut rows, &local, &frame_with(0, QOS)),
            1,
            "CONTROL: a frame carrying the QoS extension is lent"
        );
        assert_eq!(
            kept_frames(&mut d, &mut rows, &local, &frame_with(1, UNKNOWN)),
            1,
            "CONTROL: an unknown entry that is not mandatory is stepped over"
        );
        assert_eq!(
            kept_frames(&mut d, &mut rows, &local, &frame_with(2, UNKNOWN_MANDATORY)),
            0,
            "the kept walk refuses the frame whole"
        );
        assert_eq!(
            kept_frames(&mut d, &mut rows, &local, &frame_at(2, true)),
            1,
            "the refused frame took no sequence number"
        );
        assert_eq!(
            whole_frames(&mut d, &local, &frame_with(3, UNKNOWN_MANDATORY)),
            0,
            "the walk of a whole datagram refuses it too"
        );
        assert_eq!(whole_frames(&mut d, &local, &frame_at(3, true)), 1);
    }

    /// Two `Frame`s of one member in one datagram are both lent, by both walks of a group's
    /// datagram: the records of the first end at the second's header, and the walk reads on from
    /// there, as a link's walk does and as zenoh's batch walk reads every message of a batch.
    /// Turned red by a walk that takes a member's frame to end its datagram (`FrameRead::end`).
    #[test]
    #[cfg(feature = "reassembly")]
    fn a_members_two_frames_in_one_datagram_are_both_lent() {
        let local = params(&[0x11; 4]);
        let (mut d, mut rows) = running_own();
        kept_frames(&mut d, &mut rows, &local, &peer_join(&[0x22; 4]));
        let mut two = frame_at(0, true);
        two.extend_from_slice(&frame_at(1, true));
        assert_eq!(
            kept_frames(&mut d, &mut rows, &local, &two),
            2,
            "the kept walk lends both"
        );
        let mut two = frame_at(2, true);
        two.extend_from_slice(&frame_at(3, false));
        assert_eq!(
            whole_frames(&mut d, &local, &two),
            2,
            "the walk of a whole datagram lends both"
        );
    }

    /// How the records of a member's datagram of two frames, of two Pushes and of one, are handed
    /// by the walk of a whole datagram, or by that of one the transport keeps (`kept`), to a host
    /// that lets its lock go for each: a session of the namespace `myns`, or of none.
    #[cfg(all(feature = "reassembly", feature = "codec-push", feature = "rx-push"))]
    fn locked_walk(kept: bool, namespaced: bool) -> crate::group_hold::Locked {
        let local = params(&[0x11; 4]);
        let (mut d, mut rows) = running_own();
        #[cfg(feature = "routing-namespace")]
        if namespaced {
            d.set_namespace(crate::namespace::Namespace::with_keys(
                crate::keyexpr_prefix::OwnedNonWildKeyExpr::new("myns").expect("a namespace"),
                crate::table_hasher::TableHasher::from_seeds(1, 2),
            ));
        }
        #[cfg(not(feature = "routing-namespace"))]
        let _ = namespaced;
        kept_frames(&mut d, &mut rows, &local, &peer_join(&[0x22; 4]));
        let mut unit = Vec::new();
        for (sn, keys) in [(0, &["myns/a", "myns/b"][..]), (1, &["myns/c"][..])] {
            unit.extend(frame_at(sn, true));
            for key in keys {
                unit.extend(wz_codecs_test_support::TestWire::wire(
                    &crate::push_build::build_push_literal(key, b"v").expect("a literal put"),
                ));
            }
        }
        let datagram = GroupDatagram {
            bytes: unit.as_slice(),
            src: PEER,
            now_ms: 1,
        };
        let mut sink = crate::group_hold::Locked::default();
        let mut table = TableRef::of(&mut d);
        let _ = crate::multicast_dispatch::member_lookups::take();
        if kept {
            let whole = GroupWalk {
                resume: None,
                may_stop: false,
            };
            let stopped = walk_group_kept(
                &mut table,
                &mut rows,
                &local,
                datagram,
                whole,
                &mut sink,
                &(),
            );
            assert_eq!(stopped, None, "a walk that may not stop goes to the end");
        } else {
            let GroupDatagram { bytes, src, now_ms } = datagram;
            let next = dispatch_multicast_inbound_held(
                &mut table,
                &local,
                bytes,
                src,
                now_ms,
                &mut sink,
                &(),
            );
            assert!(matches!(next, MulticastRxNext::Done), "got {next:?}");
        }
        sink
    }

    /// A host that lets its lock go for each record is asked to take it where the walk next
    /// reaches the members' table, at the next message of the datagram, and not for the next
    /// record of a frame, which reads nothing of the table. A build that keeps each member's
    /// declarations asks the member's row for every record, and so is asked to take it after each.
    /// Turned red by a walk that reaches the table without a hold made since the record before
    /// (`Held::of` made once for the datagram: one take), or by one that takes it after every
    /// record of a member whose row is asked nothing (`read_lent_records`' `reaches`).
    #[cfg(all(feature = "reassembly", feature = "codec-push", feature = "rx-push"))]
    #[test]
    fn a_datagrams_records_let_the_lock_go_until_the_walk_next_reaches_the_table() {
        let expected = if cfg!(feature = "multicast-declarations") {
            (4, [true, true, true].to_vec())
        } else {
            (2, [true, false, true].to_vec())
        };
        for kept in [false, true] {
            let walked = locked_walk(kept, false);
            assert_eq!((walked.takes, walked.handed), expected, "kept: {kept}");
        }
    }

    /// The walk of a datagram finds its member once for each message: a frame's records, whatever
    /// the session asks of the member's row for each, are lent from the row its head was judged in.
    /// Turned red by a walk that asks the table for the member by its address again
    /// (`member_frame_in_place`).
    #[cfg(all(feature = "reassembly", feature = "codec-push", feature = "rx-push"))]
    #[test]
    fn a_frames_records_are_lent_from_the_row_its_head_was_judged_in() {
        for kept in [false, true] {
            let walked = locked_walk(kept, true);
            assert_eq!(
                walked.handed.len(),
                3,
                "CONTROL: two frames of three records"
            );
            assert_eq!(
                crate::multicast_dispatch::member_lookups::take(),
                2,
                "kept: {kept}"
            );
        }
    }

    /// The walk of a member whose records its namespace strips asks the member's row for each, so
    /// the lock is held again after every record, the last too, as the row is let go of. Turned
    /// red by a walk that asks the row of a record with the lock let go of by the one before
    /// (`read_lent_records`' `reaches`).
    #[cfg(all(
        feature = "reassembly",
        feature = "codec-push",
        feature = "rx-push",
        feature = "routing-namespace"
    ))]
    #[test]
    fn a_namespaced_members_records_are_each_asked_of_its_row_under_the_lock() {
        for kept in [false, true] {
            let walked = locked_walk(kept, true);
            assert_eq!(walked.handed, [true, true, true], "kept: {kept}");
            assert_eq!((walked.takes, walked.held), (4, true), "kept: {kept}");
        }
    }

    /// On the walk of a datagram the transport keeps, a member's `Close` lets the member go, told
    /// once, with the buffer of its partial message, and a stale `Frame` of the message's channel
    /// leaves both. Turned red by a kept walk that reads a Close and keeps the member or its
    /// buffers (`member_closed`), or that gives the buffer back on a frame its gate drops.
    #[test]
    #[cfg(feature = "reassembly")]
    fn a_members_close_and_no_stale_frame_ends_its_partial_message_on_the_kept_walk() {
        /// A fragment of the member's reliable channel at `sn` that more follow, with no markers.
        fn first_fragment(sn: u8) -> Vec<u8> {
            alloc::vec![
                wire_const::T_MID_FRAGMENT
                    | wz_codecs::wire_const::FLAG_T_FRAGMENT_R
                    | wz_codecs::wire_const::FLAG_T_FRAGMENT_M,
                sn,
                0xAB,
                0xCD,
            ]
        }

        /// The departures the kept walk of `unit` told.
        fn lost(
            d: &mut OwnTable,
            rows: &mut OwnChains,
            local: &MulticastParams,
            unit: &[u8],
        ) -> usize {
            let mut lost = 0usize;
            let mut sink = |event: IterationEvent<'_, '_>| {
                if matches!(event, IterationEvent::MulticastPeerLost(_)) {
                    lost += 1;
                }
            };
            let stopped = walk_group_kept(
                &mut TableRef::of(d),
                rows,
                local,
                GroupDatagram {
                    bytes: unit,
                    src: PEER,
                    now_ms: 1,
                },
                GroupWalk {
                    resume: None,
                    may_stop: false,
                },
                &mut sink,
                &(),
            );
            assert_eq!(stopped, None, "a walk that may not stop goes to the end");
            lost
        }

        // A member announcing no patch level, so a fragment without markers begins its chain.
        let member = params(&[0x22; 4]);
        let silent_join = crate::multicast_join::join_without_chain(&encode_join(
            &member,
            &MulticastTxConduits::new(sn::mask_from_res(member.seq_num_res)),
        ));
        let local = params(&[0x11; 4]);
        let (mut d, mut rows) = running_own();
        assert_eq!(lost(&mut d, &mut rows, &local, &silent_join), 0);
        let row = d
            .peer_index_by_src(PEER)
            .expect("the JOIN admitted the member");

        lost(&mut d, &mut rows, &local, &first_fragment(0));
        assert!(
            holds_reliable(&mut d, row),
            "the first fragment claims the buffer"
        );
        lost(&mut d, &mut rows, &local, &frame_at(0, true));
        assert!(
            holds_reliable(&mut d, row),
            "a stale frame leaves its channel's partial message"
        );
        assert!(d.peer_index_by_src(PEER).is_some(), "and the member");

        assert_eq!(
            lost(&mut d, &mut rows, &local, &[wire_const::T_MID_CLOSE, 0x00]),
            1,
            "the Close lets the member go, told once"
        );
        assert!(d.peer_index_by_src(PEER).is_none(), "the member is gone");
        assert!(!holds_reliable(&mut d, row), "and its buffer with it");
        assert_eq!(claims_left(&rows), 4, "which the next member may claim");
    }
}

/// The member table a walk holds shared while it hands out: read by a callback of the hand-out, and
/// by another thread under the lock the hand-out lets go of.
#[cfg(all(
    test,
    feature = "session-multicast",
    feature = "codec-join",
    feature = "alloc"
))]
mod held_table_tests {
    use super::*;
    use crate::driver_loop::IterationEvent;
    use crate::multicast_dispatch::{MulticastConfig, TablePlace};
    use crate::multicast_join::encode_join;
    use crate::sn::{self, MulticastTxConduits};
    use alloc::vec::Vec;
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};
    use wz_codecs::whatami::WhatAmI;

    const PEER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 7447);

    fn params(zid: &[u8]) -> MulticastParams {
        MulticastParams {
            whatami: WhatAmI::Peer,
            zid: crate::session_zid::SessionZid::new(zid)
                .expect("a 1 to 16 byte zid, not all zero"),
            lease_ms: 5_000,
            join_interval_ms: 1,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
            tx_queue: crate::session_init_params::TxQueueConf::of_snapshot(
                &crate::policy::SessionPolicy::defaults(),
                &crate::limits::SessionLimits::BUILD,
            ),
            link_rx: crate::session_init_params::LinkRxConf::default(),
            max_sessions: None,
            policy: crate::policy::SessionPolicy::defaults(),
            limits: crate::limits::SessionLimits::BUILD,
        }
    }

    /// A member's beacon followed by its keep-alive: the walk admits the member, hands its arrival
    /// out, then writes the instant it was heard through the shared table.
    fn join_then_keep_alive() -> Vec<u8> {
        let p = params(&[0x22; 4]);
        let mut datagram = encode_join(
            &p,
            &MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res)),
        );
        datagram.push(wire_const::T_MID_KEEP_ALIVE);
        datagram
    }

    /// A place whose table runs a session: built, its link opened.
    fn running_place() -> TablePlace<4> {
        let place = TablePlace::<4>::new();
        // SAFETY: nothing else reaches the place yet.
        let mut prepared = unsafe { place.prepare(MulticastConfig::new(5_000)) };
        // SAFETY: nothing else reaches the place, and nothing is handed out.
        let table = prepared.exclusive(unsafe { crate::group_hold::Hold::assume() });
        assert!(table.create().open());
        assert!(!table.notify_link_ready().release());
        place
    }

    /// A callback the walk hands a member's arrival to reads the table it is walked over, as the
    /// session's readers do, and finds the member there: the walk admitted it before handing the
    /// arrival out, and holds the table shared while it does. The CONTROL is the read before the
    /// walk, which finds no member. Turned red by an arrival handed out before the admission, or a
    /// read that does not see the table the walk changed (`dispatch_multicast_message`).
    #[test]
    fn a_callback_reading_the_table_during_a_hand_out_sees_the_admitted_member() {
        let place = running_place();
        // SAFETY: read on this thread, while nothing changes the table.
        let before = unsafe { place.read() }.map(|table| table.members().count());
        assert_eq!(before, Some(0), "CONTROL: no member before the walk");
        // SAFETY: the table is read beside the handle only by the callback below, on this thread,
        // while the walk hands an event out.
        let mut held = unsafe { place.handle() }.expect("the place built its table");
        let mut seen = Vec::new();
        let next = dispatch_multicast_inbound_held(
            &mut held,
            &params(&[0x11; 4]),
            &join_then_keep_alive(),
            PEER,
            1_000,
            &mut |event: IterationEvent<'_, '_>| {
                if let IterationEvent::MulticastPeerArrived(arrived) = event {
                    // SAFETY: read while the walk hands the arrival out, the table held shared.
                    let table = unsafe { place.read() }.expect("built");
                    let members: Vec<_> = table.members().map(|m| m.zid).collect();
                    seen.push((arrived.zid, members));
                }
            },
            &(),
        );
        assert!(matches!(next, MulticastRxNext::Done));
        assert_eq!(seen.len(), 1, "one arrival handed out");
        assert_eq!(
            seen[0].1,
            [seen[0].0],
            "the arriving member is in the table it reads"
        );
    }

    /// The place, sent to the thread that reads it under the lock the walk changes it under.
    #[cfg(feature = "model")]
    struct Reader<'a>(&'a TablePlace<4>);

    // SAFETY: the place is reached by one thread at a time, each holding the lock of the test
    // below while it does, and the walk lets that lock go only while it hands an event out.
    #[cfg(feature = "model")]
    unsafe impl Send for Reader<'_> {}

    /// Another thread that reads the table under the lock the walk lets go of while it hands an
    /// event out finds the member the walk admitted, as a program's thread that lists the
    /// transports does while a group's record is handed out: the hand-out waits for that thread,
    /// so the read falls inside it in every schedule the model checker searches. The CONTROL is
    /// the read made once the walk is over, which finds the same member. Turned red by an arrival
    /// handed out before the admission (`dispatch_multicast_message`).
    #[cfg(feature = "model")]
    #[test]
    fn a_second_thread_reading_under_the_lock_during_a_hand_out_sees_the_admitted_member() {
        use wz_host_sync::model::{check, scope};
        use wz_host_sync::Mutex;
        check(|| {
            let place = running_place();
            let lock = Mutex::new(());
            let members = |place: &TablePlace<4>| {
                // SAFETY: each caller holds the lock the walk changes the table under.
                unsafe { place.read() }.map_or(0, |table| table.members().count())
            };
            scope(|threads| {
                let mut guard = Some(lock.lock());
                let (reader, shared_lock) = (Reader(&place), &lock);
                let mut reader = Some(threads.spawn(move || {
                    let reader = reader;
                    let _held = shared_lock.lock();
                    members(reader.0)
                }));
                // SAFETY: the other thread reads the table only under `lock`, which this thread
                // holds but while it hands an event out.
                let mut held = unsafe { place.handle() }.expect("the place built its table");
                let mut during = None;
                dispatch_multicast_inbound_held(
                    &mut held,
                    &params(&[0x11; 4]),
                    &join_then_keep_alive(),
                    PEER,
                    1_000,
                    &mut |event: IterationEvent<'_, '_>| {
                        if matches!(event, IterationEvent::MulticastPeerArrived(_)) {
                            guard = None;
                            during = reader.take().map(|reader| reader.join());
                            guard = Some(lock.lock());
                        }
                    },
                    &(),
                );
                assert_eq!(during, Some(1), "during the hand-out");
                assert_eq!(members(&place), 1, "CONTROL: after the walk");
                drop(guard);
            });
        });
    }
}

/// The walk of a group datagram steps over a Close, a KeepAlive, a transport OAM, an Init and an
/// Open by the reader `control_message_len` names (the session's reader of a control message, or
/// in a build without it the view of each of the first three), as far as the owned decode reads
/// it, and stops where that decode refuses or where the session refuses the message's chain.
#[cfg(test)]
mod control_extent_tests {
    use super::multicast_message_len;
    #[cfg(not(feature = "session-unicast"))]
    use crate::inbound::control_extent;
    use crate::inbound::parse_inbound_consuming;
    use crate::wire_const::FLAG_T_Z;
    #[cfg(feature = "codec-keep-alive")]
    use crate::wire_const::T_MID_KEEP_ALIVE;
    #[cfg(feature = "alloc")]
    use crate::wire_const::T_MID_OAM;
    use crate::wire_const::{FLAG_T_CLOSE_S, T_MID_CLOSE, T_MID_FRAME};
    #[cfg(feature = "codec-init-body")]
    use crate::wire_const::{FLAG_T_INIT_A, T_MID_INIT};
    #[cfg(feature = "codec-open-body")]
    use crate::wire_const::{FLAG_T_OPEN_A, T_MID_OPEN};

    /// A byte behind the message, so that a known extent is short of the unit.
    const NEXT: u8 = 0x1E;

    /// `unit` is stepped over by its view to where its owned decode ends.
    fn steps_as_decoded(unit: &[u8]) {
        let owned = parse_inbound_consuming(unit).ok().map(|(_, used)| used);
        assert!(owned.is_some(), "{unit:02x?}: the fixture decodes");
        #[cfg(not(feature = "session-unicast"))]
        assert_eq!(
            control_extent(unit).expect("a control message").ok(),
            owned,
            "{unit:02x?}"
        );
        assert_eq!(multicast_message_len(unit), owned, "{unit:02x?}");
    }

    #[test]
    fn a_close_and_a_keep_alive_are_stepped_over_as_far_as_their_decode_reads() {
        steps_as_decoded(&[T_MID_CLOSE, 0x00, NEXT]);
        steps_as_decoded(&[T_MID_CLOSE | FLAG_T_CLOSE_S, 0x07, NEXT]);
        #[cfg(feature = "codec-keep-alive")]
        {
            steps_as_decoded(&[T_MID_KEEP_ALIVE, NEXT]);
            steps_as_decoded(&[T_MID_KEEP_ALIVE | FLAG_T_Z, 0x0F, NEXT]);
        }
    }

    /// `unit`, which an observer reads to `len`, is refused by the session for its chain: the
    /// walk ends there.
    fn ends_where_the_session_refuses(unit: &[u8], len: usize) {
        let owned = parse_inbound_consuming(unit).ok().map(|(_, used)| used);
        assert_eq!(owned, Some(len), "{unit:02x?}: an observer reads it whole");
        #[cfg(not(feature = "session-unicast"))]
        assert!(matches!(control_extent(unit), Some(Err(_))), "{unit:02x?}");
        assert_eq!(multicast_message_len(unit), None, "{unit:02x?}");
    }

    /// A Close and a KeepAlive whose chain carries an unknown mandatory entry, which every set of
    /// rules a session reads by refuses, end the walk of their unit, as upstream's read of a batch
    /// ends at a message it cannot decode, though an observer reads them whole. Turned red by a
    /// step that reads past a chain as an observer does.
    #[test]
    fn a_close_and_a_keep_alive_the_session_refuses_end_the_walk() {
        ends_where_the_session_refuses(&[T_MID_CLOSE | FLAG_T_Z, 0x00, 0x1F, NEXT], 3);
        #[cfg(feature = "codec-keep-alive")]
        ends_where_the_session_refuses(&[T_MID_KEEP_ALIVE | FLAG_T_Z, 0x1F, NEXT], 2);
    }

    /// A Close whose chain carries a byte-string extension is stepped over where it lies, as far as
    /// its decode reads, and one whose extension is cut short ends the walk as its decode refuses.
    /// Turned red by a step that reads the chain otherwise than the decode keeps it.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_close_with_a_byte_string_extension_is_stepped_over_as_its_decode_reads_it() {
        steps_as_decoded(&[T_MID_CLOSE | FLAG_T_Z, 0x00, 0x42, 0x02, 0xAB, 0xCD, NEXT]);
        let cut = [T_MID_CLOSE | FLAG_T_Z, 0x00, 0x42, 0x05, 0xAB];
        assert!(parse_inbound_consuming(&cut).is_err());
        #[cfg(not(feature = "session-unicast"))]
        assert!(matches!(control_extent(&cut), Some(Err(_))));
        assert_eq!(multicast_message_len(&cut), None);
    }

    /// A KeepAlive and a transport OAM whose chain carries a byte-string extension cut short end
    /// the walk, as their decode refuses them, and are not stepped over by what was read of them.
    /// Turned red by a step that reports an extent for a control message its reader refused.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_keep_alive_and_an_oam_whose_chain_is_cut_end_the_walk_as_their_decode_refuses_them() {
        #[cfg(feature = "codec-keep-alive")]
        {
            let cut = [T_MID_KEEP_ALIVE | FLAG_T_Z, 0x42, 0x05, 0xAB];
            assert!(parse_inbound_consuming(&cut).is_err());
            assert_eq!(multicast_message_len(&cut), None);
        }
        let cut = [T_MID_OAM | FLAG_T_Z, 0x01, 0x42, 0x05, 0xAB];
        assert!(parse_inbound_consuming(&cut).is_err());
        assert_eq!(multicast_message_len(&cut), None);
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn an_oam_is_stepped_over_by_its_view_and_a_reserved_one_ends_the_walk() {
        steps_as_decoded(&[T_MID_OAM, 0x01, NEXT]);
        steps_as_decoded(&[T_MID_OAM | 0x20, 0x01, 0x05, NEXT]);
        steps_as_decoded(&[T_MID_OAM | 0x40, 0x01, 0x02, 0xAB, 0xCD, NEXT]);
        steps_as_decoded(&[T_MID_OAM | FLAG_T_Z, 0x01, 0x42, 0x02, 0xAB, 0xCD, NEXT]);
        let reserved = [T_MID_OAM | 0x60, 0x01, NEXT];
        assert!(parse_inbound_consuming(&reserved).is_err());
        #[cfg(not(feature = "session-unicast"))]
        assert!(matches!(control_extent(&reserved), Some(Err(_))));
        assert_eq!(multicast_message_len(&reserved), None);
    }

    #[test]
    fn a_frame_is_left_to_the_walk_and_ends_it() {
        let unit = [T_MID_FRAME, 0x01, NEXT];
        #[cfg(not(feature = "session-unicast"))]
        assert!(control_extent(&unit).is_none());
        assert_eq!(multicast_message_len(&unit), None);
    }

    /// `unit`, a handshake message, is stepped over to where its owned decode ends, by no view of
    /// a Close, a KeepAlive or an OAM.
    #[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
    fn handshake_steps_as_decoded(unit: &[u8]) {
        let owned = parse_inbound_consuming(unit).ok().map(|(_, used)| used);
        assert!(owned.is_some(), "{unit:02x?}: the fixture decodes");
        #[cfg(not(feature = "session-unicast"))]
        assert!(control_extent(unit).is_none(), "{unit:02x?}");
        assert_eq!(multicast_message_len(unit), owned, "{unit:02x?}");
    }

    /// An InitSyn and an InitAck with a cookie are stepped over as far as their decode reads them,
    /// and an Init whose zid names no node ends the walk, as its decode refuses it. Turned red by a
    /// reader of the handshake's extent that reads it otherwise than the decode does, or that stops
    /// the walk at a handshake the decode reads.
    #[cfg(feature = "codec-init-body")]
    #[test]
    fn an_init_is_stepped_over_as_far_as_its_decode_reads_and_a_refused_one_ends_the_walk() {
        handshake_steps_as_decoded(&[T_MID_INIT, 0x09, 0x01, 0xAA, NEXT]);
        handshake_steps_as_decoded(&[
            T_MID_INIT | FLAG_T_INIT_A,
            0x09,
            0x12,
            0xAA,
            0xBB,
            0x03,
            0x01,
            0x02,
            0x03,
            NEXT,
        ]);
        let unnamed = [T_MID_INIT, 0x09, 0x01, 0x00, NEXT];
        assert!(parse_inbound_consuming(&unnamed).is_err());
        #[cfg(not(feature = "session-unicast"))]
        assert!(control_extent(&unnamed).is_none());
        assert_eq!(multicast_message_len(&unnamed), None);
    }

    /// An OpenAck and an OpenSyn that echoes a cookie are stepped over as far as their decode reads
    /// them, and an Open whose cookie is cut short ends the walk.
    #[cfg(feature = "codec-open-body")]
    #[test]
    fn an_open_is_stepped_over_as_far_as_its_decode_reads_and_a_cut_one_ends_the_walk() {
        handshake_steps_as_decoded(&[T_MID_OPEN | FLAG_T_OPEN_A, 0x0A, 0x01, NEXT]);
        handshake_steps_as_decoded(&[T_MID_OPEN, 0x0A, 0x01, 0x02, 0xC1, 0xC2, NEXT]);
        let cut = [T_MID_OPEN, 0x0A, 0x01, 0x05, 0xC1];
        assert!(parse_inbound_consuming(&cut).is_err());
        assert_eq!(multicast_message_len(&cut), None);
    }

    /// A message of an id no reader of the build takes has no extent the walk could step by, so the
    /// walk ends there rather than stepping by nothing. Turned red by a reader whose unknown extent,
    /// `0`, reaches the walk as a step.
    #[test]
    fn a_message_of_an_id_no_reader_takes_ends_the_walk() {
        let unit = [0x1F, NEXT];
        #[cfg(not(feature = "session-unicast"))]
        assert!(control_extent(&unit).is_none());
        assert_eq!(multicast_message_len(&unit), None);
    }
}

/// A group's whole datagram in a build that keeps the counters: its records are lent and counted
/// off each record, as the walk of a kept datagram counts them.
#[cfg(all(
    test,
    feature = "transport-stats",
    feature = "session-multicast",
    feature = "codec-join",
    feature = "codec-push",
    feature = "alloc",
))]
mod counted_lent_tests {
    use super::*;
    use crate::multicast_dispatch::MulticastConfig;
    use crate::multicast_join::encode_join;
    use crate::sn::{self, MulticastTxConduits};
    use core::cell::Cell;
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};
    use wz_codecs::whatami::WhatAmI;

    const PEER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 7447);

    fn params(zid: &[u8]) -> MulticastParams {
        MulticastParams {
            whatami: WhatAmI::Peer,
            zid: crate::session_zid::SessionZid::new(zid)
                .expect("a 1 to 16 byte zid, not all zero"),
            lease_ms: 5_000,
            join_interval_ms: 1,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
            tx_queue: crate::session_init_params::TxQueueConf::of_snapshot(
                &crate::policy::SessionPolicy::defaults(),
                &crate::limits::SessionLimits::BUILD,
            ),
            link_rx: crate::session_init_params::LinkRxConf::default(),
            max_sessions: None,
            policy: crate::policy::SessionPolicy::defaults(),
            limits: crate::limits::SessionLimits::BUILD,
        }
    }

    /// What the walk told the counters: records lent, messages owned.
    #[derive(Default)]
    struct Counted {
        lent: Cell<usize>,
        owned: Cell<usize>,
    }

    impl MulticastStatsRecorder for Counted {
        fn network_message_received(
            &self,
            _zid: &[u8],
            _msg: &crate::network_message::NetworkMessage,
        ) {
            self.owned.set(self.owned.get() + 1);
        }

        fn network_record_received(
            &self,
            zid: &[u8],
            _priority: crate::qos::Priority,
            _class: &crate::stats::NetworkStatsClass,
        ) {
            assert_eq!(zid, [0x22; 4], "counted on the member that sent it");
            self.lent.set(self.lent.get() + 1);
        }
    }

    /// A member's beacon and then a frame of one Push, in one datagram: the Push is handed lent,
    /// no owned batch is, and the counters are told of it once, off the record. The CONTROL is the
    /// member the beacon admitted. Turned red by a build with the counters that decodes a group's
    /// whole datagram owned (`dispatch_multicast_message`'s owned `Frame` arm).
    #[test]
    fn a_whole_datagram_is_lent_and_counted_off_its_records() {
        let mut d = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        assert!(d.create().open());
        assert!(!d.notify_link_ready().release());
        let member = params(&[0x22; 4]);
        let mut unit = encode_join(
            &member,
            &MulticastTxConduits::new(sn::mask_from_res(member.seq_num_res)),
        );
        unit.extend_from_slice(&[
            wire_const::T_MID_FRAME | wz_codecs::wire_const::FLAG_T_FRAME_R,
            0x00,
        ]);
        unit.extend(wz_codecs_test_support::TestWire::wire(
            &crate::push_build::build_push_literal("demo/counted", b"v").expect("a literal put"),
        ));
        let counted = Counted::default();
        let (mut lent, mut owned) = (0usize, 0usize);
        let next = dispatch_multicast_inbound(
            &mut d,
            &params(&[0x11; 4]),
            &unit,
            PEER,
            1_000,
            &mut |event| match event {
                IterationEvent::InPlace(_) => lent += 1,
                IterationEvent::Poll(_) => owned += 1,
                _ => {}
            },
            &counted,
        );
        assert!(matches!(next, MulticastRxNext::Done), "got {next:?}");
        assert!(d.peer_index_by_src(PEER).is_some(), "CONTROL: admitted");
        assert_eq!((lent, owned), (1, 0), "the Push lent, no owned batch");
        assert_eq!(
            (counted.lent.get(), counted.owned.get()),
            (1, 0),
            "counted once, off the record"
        );
    }
}

/// A group's records asked of the host's admission gate where the walk lends them.
#[cfg(all(
    test,
    feature = "multicast-ingress-gate",
    feature = "session-multicast",
    feature = "codec-join",
    feature = "codec-push",
    feature = "alloc",
))]
mod gated_lent_tests {
    use super::*;
    use crate::multicast_dispatch::MulticastConfig;
    use crate::multicast_join::encode_join;
    use crate::sn::{self, MulticastTxConduits};
    use alloc::boxed::Box;
    use alloc::vec::Vec;
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};
    use wz_codecs::whatami::WhatAmI;

    const PEER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 7447);

    fn params(zid: &[u8]) -> MulticastParams {
        MulticastParams {
            whatami: WhatAmI::Peer,
            zid: crate::session_zid::SessionZid::new(zid)
                .expect("a 1 to 16 byte zid, not all zero"),
            lease_ms: 5_000,
            join_interval_ms: 1,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
            tx_queue: crate::session_init_params::TxQueueConf::of_snapshot(
                &crate::policy::SessionPolicy::defaults(),
                &crate::limits::SessionLimits::BUILD,
            ),
            link_rx: crate::session_init_params::LinkRxConf::default(),
            max_sessions: None,
            policy: crate::policy::SessionPolicy::defaults(),
            limits: crate::limits::SessionLimits::BUILD,
        }
    }

    /// A member's beacon, then a frame of two Pushes, `a/1` and `secret/2`, in one datagram.
    fn join_then_two_pushes() -> Vec<u8> {
        let member = params(&[0x22; 4]);
        let mut unit = encode_join(
            &member,
            &MulticastTxConduits::new(sn::mask_from_res(member.seq_num_res)),
        );
        unit.extend_from_slice(&[
            wire_const::T_MID_FRAME | wz_codecs::wire_const::FLAG_T_FRAME_R,
            0x00,
        ]);
        for key in ["a/1", "secret/2"] {
            unit.extend(wz_codecs_test_support::TestWire::wire(
                &crate::push_build::build_push_literal(key, b"v").expect("a literal put"),
            ));
        }
        unit
    }

    /// The records the walk hands lent, with or without a gate that refuses `secret/**`.
    fn lent_with(gated: bool) -> (usize, usize) {
        let mut d = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        assert!(d.create().open());
        assert!(!d.notify_link_ready().release());
        if gated {
            d.set_ingress_gate(Some(Box::new(|facts: &crate::judged::JudgedFacts<'_>| {
                !matches!(
                    facts.key(),
                    Some(crate::judged::JudgedKey::Wire { suffix: Some(key), .. })
                        if key.starts_with("secret/")
                )
            })));
        }
        let (mut lent, mut owned) = (0usize, 0usize);
        dispatch_multicast_inbound(
            &mut d,
            &params(&[0x11; 4]),
            &join_then_two_pushes(),
            PEER,
            1_000,
            &mut |event| match event {
                IterationEvent::InPlace(_) => lent += 1,
                IterationEvent::Poll(_) => owned += 1,
                _ => {}
            },
            &(),
        );
        (lent, owned)
    }

    /// A gate that refuses `secret/**` drops that record of a lent frame and keeps the other, and
    /// no owned batch is made. The CONTROL is the same datagram with no gate, both records lent.
    /// Turned red by a gated build that decodes a group's frame owned, or a lent walk that does
    /// not ask the gate (`GatedSink`).
    #[test]
    fn a_gated_groups_records_are_lent_and_the_refused_one_is_handed_nowhere() {
        assert_eq!(lent_with(false), (2, 0), "CONTROL: both lent, none owned");
        assert_eq!(lent_with(true), (1, 0), "the refused one handed nowhere");
    }

    /// The sink that asks the gate takes its host's lock where the walk asks for it. Turned red
    /// by a `GatedSink` that does not pass the asking on.
    #[test]
    fn a_gated_sink_asks_its_host_to_hold_its_lock() {
        let mut host = crate::group_hold::Locked::default();
        crate::multicast_dispatch::GatedSink::new(None, &mut host).hold();
        assert_eq!((host.held, host.takes), (true, 1));
    }
}

/// A group's records stripped by the member's namespace where the walk lends them.
#[cfg(all(
    test,
    feature = "routing-namespace",
    feature = "session-multicast",
    feature = "codec-join",
    feature = "codec-push",
    feature = "rx-push",
))]
mod namespaced_lent_tests {
    use super::*;
    use crate::multicast_dispatch::MulticastConfig;
    use crate::multicast_join::encode_join;
    use crate::sn::{self, MulticastTxConduits};
    use alloc::string::{String, ToString};
    use alloc::vec::Vec;
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};
    use wz_codecs::whatami::WhatAmI;

    const PEER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 7447);

    fn params(zid: &[u8]) -> MulticastParams {
        MulticastParams {
            whatami: WhatAmI::Peer,
            zid: crate::session_zid::SessionZid::new(zid)
                .expect("a 1 to 16 byte zid, not all zero"),
            lease_ms: 5_000,
            join_interval_ms: 1,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
            tx_queue: crate::session_init_params::TxQueueConf::of_snapshot(
                &crate::policy::SessionPolicy::defaults(),
                &crate::limits::SessionLimits::BUILD,
            ),
            link_rx: crate::session_init_params::LinkRxConf::default(),
            max_sessions: None,
            policy: crate::policy::SessionPolicy::defaults(),
            limits: crate::limits::SessionLimits::BUILD,
        }
    }

    /// The keys of the Pushes the walk lends of a member's beacon and a frame of `myns/a` and
    /// `other/b`, and the owned batches it hands, under the namespace `myns` or none.
    fn lent_keys(namespaced: bool) -> (Vec<String>, usize) {
        let mut d = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        assert!(d.create().open());
        assert!(!d.notify_link_ready().release());
        if namespaced {
            d.set_namespace(crate::namespace::Namespace::with_keys(
                crate::keyexpr_prefix::OwnedNonWildKeyExpr::new("myns").expect("a namespace"),
                crate::table_hasher::TableHasher::from_seeds(1, 2),
            ));
        }
        let member = params(&[0x22; 4]);
        let mut unit = encode_join(
            &member,
            &MulticastTxConduits::new(sn::mask_from_res(member.seq_num_res)),
        );
        unit.extend_from_slice(&[
            wire_const::T_MID_FRAME | wz_codecs::wire_const::FLAG_T_FRAME_R,
            0x00,
        ]);
        for key in ["myns/a", "other/b"] {
            unit.extend(wz_codecs_test_support::TestWire::wire(
                &crate::push_build::build_push_literal(key, b"v").expect("a literal put"),
            ));
        }
        let (mut keys, mut owned) = (Vec::new(), 0usize);
        dispatch_multicast_inbound(
            &mut d,
            &params(&[0x11; 4]),
            &unit,
            PEER,
            1_000,
            &mut |event| match event {
                IterationEvent::InPlace(record) => {
                    if let Some(crate::judged::JudgedKey::Wire {
                        suffix: Some(key), ..
                    }) = crate::judged::JudgedFacts::of_record(&record).key()
                    {
                        keys.push(key.to_string());
                    }
                }
                IterationEvent::Poll(_) => owned += 1,
                _ => {}
            },
            &(),
        );
        (keys, owned)
    }

    /// Under the namespace `myns` the member's `myns/a` is lent as `a` and `other/b`, outside it,
    /// is handed nowhere, with no owned batch made; the CONTROL is the same datagram with no
    /// namespace, both lent as they were sent. Turned red by a namespaced build that decodes a
    /// group's frame owned, or a lent walk not handed the member's namespace (`namespace_scope`).
    #[test]
    fn a_namespaced_groups_records_are_lent_stripped_and_the_foreign_one_dropped() {
        let (plain, plain_owned) = lent_keys(false);
        assert_eq!(
            (plain, plain_owned),
            (["myns/a".to_string(), "other/b".to_string()].to_vec(), 0),
            "CONTROL"
        );
        let (keys, owned) = lent_keys(true);
        assert_eq!((keys, owned), (["a".to_string()].to_vec(), 0));
    }
}

/// A group member's declarations absorbed where the walk lends them, its keys named through its
/// own aliases carried as their literals: the tables hold what the member sent, namespace and all,
/// as upstream's router tables hold a multicast face's keys.
#[cfg(all(
    test,
    feature = "multicast-declarations",
    feature = "routing-namespace",
    feature = "codec-push",
    feature = "rx-push",
    feature = "rx-control",
))]
mod declared_lent_tests {
    use super::*;
    use crate::multicast_dispatch::MulticastConfig;
    use crate::multicast_join::encode_join;
    use crate::sn::{self, MulticastTxConduits};
    use alloc::string::{String, ToString};
    use alloc::vec::Vec;
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};
    use wz_codecs::whatami::WhatAmI;

    const PEER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 7447);

    fn params(zid: &[u8]) -> MulticastParams {
        MulticastParams {
            whatami: WhatAmI::Peer,
            zid: crate::session_zid::SessionZid::new(zid)
                .expect("a 1 to 16 byte zid, not all zero"),
            lease_ms: 5_000,
            join_interval_ms: 1,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
            tx_queue: crate::session_init_params::TxQueueConf::of_snapshot(
                &crate::policy::SessionPolicy::defaults(),
                &crate::limits::SessionLimits::BUILD,
            ),
            link_rx: crate::session_init_params::LinkRxConf::default(),
            max_sessions: None,
            policy: crate::policy::SessionPolicy::defaults(),
            limits: crate::limits::SessionLimits::BUILD,
        }
    }

    /// What the walk of a member's beacon and a frame of an alias `5 -> myns/k`, a subscription
    /// to `other/s` and a Push to the alias `5` with `/a` left: the subscriptions the member's
    /// table holds, the literals the lent records carry, and the owned batches handed.
    fn walked(namespaced: bool) -> (Vec<String>, Vec<String>, usize) {
        let mut d = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        assert!(d.create().open());
        assert!(!d.notify_link_ready().release());
        if namespaced {
            d.set_namespace(crate::namespace::Namespace::with_keys(
                crate::keyexpr_prefix::OwnedNonWildKeyExpr::new("myns").expect("a namespace"),
                crate::table_hasher::TableHasher::from_seeds(1, 2),
            ));
        }
        let member = params(&[0x22; 4]);
        let mut unit = encode_join(
            &member,
            &MulticastTxConduits::new(sn::mask_from_res(member.seq_num_res)),
        );
        unit.extend_from_slice(&[
            wire_const::T_MID_FRAME | wz_codecs::wire_const::FLAG_T_FRAME_R,
            0x00,
        ]);
        unit.extend(wz_codecs_test_support::TestWire::wire(&fx::stamped(
            fx::declare(fx::decl_kexpr(5, "myns/k")),
        )));
        unit.extend(wz_codecs_test_support::TestWire::wire(&fx::stamped(
            fx::declare(fx::decl_subscriber(9, 0, Some("other/s"))),
        )));
        unit.extend(wz_codecs_test_support::TestWire::wire(
            &crate::push_build::build_push_aliased(5, Some("/a"), b"v").expect("an aliased put"),
        ));
        let (mut literals, mut owned) = (Vec::new(), 0usize);
        dispatch_multicast_inbound(
            &mut d,
            &params(&[0x11; 4]),
            &unit,
            PEER,
            1_000,
            &mut |event| match event {
                IterationEvent::InPlace(record) => {
                    if let Some(literal) = record.literal_key() {
                        literals.push(literal.to_string());
                    }
                }
                IterationEvent::Poll(_) => owned += 1,
                _ => {}
            },
            &(),
        );
        (d.group_sub_keyexprs(), literals, owned)
    }

    /// The member's subscription outside the namespace is in its table as it was sent, and its
    /// Push to its own alias is lent carrying the alias's literal, namespace and all, with no owned
    /// batch made; the CONTROL is the same frame with no namespace, which holds and carries the
    /// same. Turned red by a walk that absorbs a member's declarations after the namespace strips
    /// them (`MemberIngress`), one that carries no literal (`member_literal`), or a declarations
    /// build that decodes a group's frame owned.
    #[test]
    fn a_members_declarations_are_held_as_sent_and_its_alias_lent_as_its_literal() {
        let expected = (
            ["other/s".to_string()].to_vec(),
            ["myns/k/a".to_string()].to_vec(),
            0,
        );
        assert_eq!(walked(false), expected, "CONTROL: no namespace");
        assert_eq!(
            walked(true),
            expected,
            "a namespace changes nothing the tables hold"
        );
    }
}

/// A member's Request read from a datagram its transport keeps, lent apart from the walk of its
/// `Frame` where the host hands Requests so.
#[cfg(all(
    test,
    feature = "reassembly",
    feature = "session-multicast",
    feature = "codec-join",
    feature = "codec-close",
    feature = "storage-profile",
    feature = "alloc",
    feature = "codec-request",
    feature = "rx-request",
    feature = "request-query",
    feature = "codec-push",
))]
mod apart_request_tests {
    use super::*;
    use crate::driver_loop::RecordKind;
    use crate::multicast_dispatch::MulticastConfig;
    use crate::multicast_join::encode_join;
    use crate::reassembly_dispatch::{ReassemblyConfig, ReassemblyDispatcher};
    use crate::sn::{self, MulticastTxConduits};
    use alloc::vec::Vec;
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};
    use wz_codecs::whatami::WhatAmI;
    use wz_codecs_test_support::TestWire;

    const PEER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 7447);

    fn params(zid: &[u8]) -> MulticastParams {
        MulticastParams {
            whatami: WhatAmI::Peer,
            zid: crate::session_zid::SessionZid::new(zid)
                .expect("a 1 to 16 byte zid, not all zero"),
            lease_ms: 5_000,
            join_interval_ms: 1,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
            tx_queue: crate::session_init_params::TxQueueConf::of_snapshot(
                &crate::policy::SessionPolicy::defaults(),
                &crate::limits::SessionLimits::BUILD,
            ),
            link_rx: crate::session_init_params::LinkRxConf::default(),
            max_sessions: None,
            policy: crate::policy::SessionPolicy::defaults(),
            limits: crate::limits::SessionLimits::BUILD,
        }
    }

    /// What the host was handed, in order: each record's kind, and each end of a frame's records.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Seen {
        Record(RecordKind),
        End,
    }

    /// A host that leaves a Request where it lies while `leaves`.
    struct Host {
        leaves: bool,
        seen: Vec<Seen>,
    }

    impl EventSink for Host {
        fn event(&mut self, event: IterationEvent<'_, '_>) {
            if let IterationEvent::InPlace(record) = event {
                self.seen.push(Seen::Record(record.kind()));
            }
        }

        fn leaves_request(&mut self, _wire: usize) -> bool {
            self.leaves
        }

        fn end_records(&mut self) {
            self.seen.push(Seen::End);
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    /// The member's beacon and one `Frame` of a query and then a put, in one datagram.
    fn datagram() -> Vec<u8> {
        let member = params(&[0x22; 4]);
        let mut unit = encode_join(
            &member,
            &MulticastTxConduits::new(sn::mask_from_res(member.seq_num_res)),
        );
        unit.extend_from_slice(&[
            wire_const::T_MID_FRAME | wz_codecs::wire_const::FLAG_T_FRAME_R,
            0x00,
        ]);
        let key = crate::wire_key::WireKey::literal("demo/apart").expect("a key");
        unit.extend(
            crate::request_build::build_request_query(7, key)
                .expect("a query")
                .wire(),
        );
        unit.extend(
            crate::push_build::build_push_literal("demo/apart", b"v")
                .expect("a literal put")
                .wire(),
        );
        unit
    }

    /// The walk of `unit` from `resume` into `host`, kept by its transport where `may_stop`.
    fn walk(
        d: &mut MulticastDispatcher<4>,
        r: &mut ReassemblyDispatcher<4, 4096>,
        unit: &[u8],
        host: &mut Host,
        resume: Option<GroupResume>,
        may_stop: bool,
    ) -> Option<GroupResume> {
        dispatch_multicast_inbound_kept(
            &mut TableRef::of(d),
            r,
            &params(&[0x11; 4]),
            GroupDatagram {
                bytes: unit,
                src: PEER,
                now_ms: 1_000,
            },
            GroupWalk { resume, may_stop },
            host,
            &(),
        )
    }

    fn running() -> (MulticastDispatcher<4>, ReassemblyDispatcher<4, 4096>) {
        let mut d = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        assert!(d.create().open());
        assert!(!d.notify_link_ready().release());
        (
            d,
            ReassemblyDispatcher::new(ReassemblyConfig::new(2, 5_000)),
        )
    }

    /// A query and a put in one `Frame` of a member are handed in order, the query lent apart:
    /// its frame's records end once it is lent, before the put's walk, which ends them again. A
    /// datagram kept at a query its host leaves stops before it with nothing handed, and the next
    /// walk lends it apart and reads on. Turned red by a walk that hands the query itself, its
    /// records not ended behind it, and by one that lends a query its host leaves.
    #[test]
    fn a_members_request_is_lent_apart_from_the_walk_of_its_frame() {
        use RecordKind::{Push, Request};
        use Seen::{End, Record};
        let unit = datagram();
        let (mut d, mut r) = running();
        let mut host = Host {
            leaves: false,
            seen: Vec::new(),
        };
        assert_eq!(walk(&mut d, &mut r, &unit, &mut host, None, false), None);
        assert!(d.peer_index_by_src(PEER).is_some(), "CONTROL: admitted");
        assert_eq!(host.seen, [Record(Request), End, Record(Push), End]);
        let (mut d, mut r) = running();
        let mut host = Host {
            leaves: true,
            seen: Vec::new(),
        };
        let kept = walk(&mut d, &mut r, &unit, &mut host, None, true);
        assert!(kept.is_some(), "the datagram is kept at the query");
        assert_eq!(host.seen, [End], "nothing handed before the query");
        host.leaves = false;
        host.seen.clear();
        assert_eq!(walk(&mut d, &mut r, &unit, &mut host, kept, true), None);
        assert_eq!(host.seen, [Record(Request), End, Record(Push), End]);
    }
}
