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
//! tails — Fragment reassembly, the out-of-order-Frame chain abort, and the
//! pre-Close peer-chain abort — are returned as [`MulticastRxNext`].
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
//! A build with no allocator, and a heap build whose every record is lent
//! and that reads a unicast frame where it lies (`session-unicast`), read a group's `Frame` and a
//! completed chain where they lie and lend each record, as the unicast receive does: nothing of
//! the batch is decoded into an owned message. The counters of `transport-stats` read each record
//! lent by the class read off it, as they read an owned message by its own, so they keep a build in
//! that form, and so do the host's admission gate (`multicast-ingress-gate`), asked of each
//! record's facts before it is handed, and the member's namespace (`routing-namespace`), which
//! strips each record's key where it lies. A heap build that resolves a member's aliases
//! (`multicast-declarations`) reads owned messages, and decodes the batch owned. A datagram whose transport keeps it is read
//! by `dispatch_multicast_inbound_kept` (`reassembly`), which stops before a record the host has
//! no room for, and lends its records in every build that has it.

use core::net::SocketAddr;

// A heap build whose group lends its records (see "What a build reads in place" above) decodes
// no owned batch: the owned decode, its outcome and its counting are the other heap builds'.
#[cfg(all(feature = "alloc", not(feature = "session-unicast")))]
use crate::driver_loop::DriverLoopOutcome;
use crate::driver_loop::IterationEvent;
#[cfg(all(feature = "alloc", not(feature = "session-unicast")))]
use crate::inbound::{parse_inbound, parse_inbound_consuming_in, InboundFrame};
#[cfg(feature = "alloc")]
use crate::link::RxBytes;
use crate::multicast_dispatch::{
    FrameIngest, JoinOutcome, MulticastDispatcher, TableGrowth, TableRef,
};
#[cfg(feature = "transport-qos")]
use crate::multicast_join::decode_join_qos;
use crate::multicast_join::{decode_join_named, judge_join, JoinMismatch};
use crate::multicast_params::{GroupJoinRule, MulticastParams};
use crate::multicast_peer_arrived::MulticastPeerArrived;
use crate::multicast_peer_lost::{MulticastPeerId, MulticastPeerLostReason};
#[cfg(all(feature = "alloc", not(feature = "session-unicast")))]
use crate::network_message::admit_frame_payload_in;
use crate::wire_const;
use wz_codecs::whatami::WhatAmI;
// R311mh — the reassembly-divergent tail SSOT (dispatch_multicast_inbound_reassembling
// below): the Fragment / FrameOutOfOrder / Close handlers a reassembly-capable
// loop layers onto the classify. Gated like ingest_multicast_fragment.
#[cfg(all(feature = "alloc", not(feature = "session-unicast")))]
use crate::multicast_dispatch::count_received_network_messages;
#[cfg(all(
    feature = "reassembly",
    feature = "alloc",
    not(feature = "session-unicast")
))]
use crate::multicast_dispatch::ingest_multicast_fragment_counted;
#[cfg(all(
    feature = "reassembly",
    any(not(feature = "alloc"), feature = "session-unicast")
))]
use crate::multicast_dispatch::ingest_multicast_fragment_in_place;
#[cfg(feature = "reassembly")]
use crate::multicast_dispatch::{abort_peer_chains, multicast_chain_key, LapseWalk};
use crate::multicast_stats::MulticastStatsRecorder;
#[cfg(all(feature = "alloc", not(feature = "session-unicast")))]
use crate::network_message::NetworkMessage;
#[cfg(feature = "reassembly")]
use crate::reassembly_dispatch::ReassemblyDispatcher;

/// Whether the walks of a whole datagram lend a group's records: a build with no allocator, and a
/// heap build whose group lends them (see "What a build reads in place" above). The form they
/// hand to the steps they share with the walk of a kept datagram, which lends in more builds.
const WHOLE_WALK_LENDS: bool = cfg!(any(not(feature = "alloc"), feature = "session-unicast"));

/// What an inbound multicast datagram still needs from the caller AFTER the
/// shared [`dispatch_multicast_inbound`] has applied the non-reassembly
/// dispatch. `Done` for JOIN / KeepAlive / admitted-Frame / unknown MIDs; the
/// other variants hand the reassembly-divergent tail back to the loop (which
/// owns the reassembly Router).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MulticastRxNext {
    /// Fully handled by the SSOT; nothing more for the caller.
    Done,
    /// The Frame was SN-gate-rejected as out-of-order. A caller with a
    /// reassembly Router should clear that peer-channel's in-progress chain
    /// (the dropped frame may have superseded its continuation). `reliable`
    /// selects the channel.
    FrameOutOfOrder {
        reliable: bool,
        /// R311y227 — the rejected frame's decoded QoS band, so the reassembly
        /// tail aborts THAT priority conduit's in-progress chain (a qos peer's
        /// per-priority chains gate independently). DEFAULT for a non-qos frame,
        /// so the abort targets the single DEFAULT chain as before.
        priority: crate::qos::Priority,
    },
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
        // A Frame or a Fragment reads to the end of its unit by construction
        // (`zenoh-codec-1.5.0/src/transport/frame.rs:173`), which is why a real
        // batch ends with one. Answered from the MID alone so an admitted data
        // frame is never parsed a second time just to be told it was last.
        Some(wire_const::T_MID_FRAME) | Some(wire_const::T_MID_FRAGMENT) => None,
        // A JOIN's extent is read by the JOIN decode itself, which the slot profile's
        // transport-message parse (it owns nothing a JOIN carries) cannot answer.
        Some(wire_const::T_MID_JOIN) => crate::join_decode::join_message_len(msg)
            .filter(|consumed| *consumed > 0 && *consumed < msg.len()),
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
/// (`inbound::read_control`), the read its links take each of these messages with, which answers
/// the extent and the refusals of the owned decode: a build that has that reader compiles no
/// second read of a transport message for its groups. `0`, an extent that reader cannot know, is
/// the owned decode's `0` too.
#[cfg(all(feature = "alloc", feature = "session-unicast"))]
fn control_message_len(msg: &[u8]) -> Option<usize> {
    crate::inbound::read_control(msg).ok().map(|(_, used)| used)
}

/// `control_message_len` of a build without the session's reader of a control message: a Close,
/// a KeepAlive and an OAM by their views (`inbound::control_extent`), so that no owned decode
/// copies an OAM's body to learn its length, and any other message by the owned decode.
#[cfg(not(all(feature = "alloc", feature = "session-unicast")))]
fn control_message_len(msg: &[u8]) -> Option<usize> {
    match crate::inbound::control_extent(msg) {
        Some(read) => read.ok(),
        None => crate::inbound::parse_inbound_consuming(msg)
            .ok()
            .map(|(_, consumed)| consumed),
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
pub fn dispatch_multicast_inbound<
    F,
    R,
    Grow: TableGrowth,
    const MAX_PEERS: usize,
    W: crate::runtime_cell::WordCell,
>(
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
        &mut |_: usize| {},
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
    W: crate::runtime_cell::WordCell,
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
    F: FnMut(IterationEvent<'_, '_>),
    R: MulticastStatsRecorder + ?Sized,
{
    walk_multicast_inbound(
        dispatcher,
        params,
        GroupDatagram { bytes, src, now_ms },
        #[cfg(feature = "alloc")]
        None,
        on_event,
        &mut |_: usize| {},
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
    W: crate::runtime_cell::WordCell,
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
        &mut |_: usize| {},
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
fn walk_multicast_inbound<
    F,
    R,
    E,
    Grow: TableGrowth,
    const MAX_PEERS: usize,
    W: crate::runtime_cell::WordCell,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    params: &MulticastParams,
    datagram: GroupDatagram<&[u8]>,
    #[cfg(feature = "alloc")] origin: Option<&RxBytes>,
    on_event: &mut F,
    on_evict: &mut E,
    stats: &R,
) -> MulticastRxNext
where
    F: FnMut(IterationEvent<'_, '_>),
    E: FnMut(usize),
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
fn walk_multicast_batch<
    F,
    R,
    E,
    Grow: TableGrowth,
    const MAX_PEERS: usize,
    W: crate::runtime_cell::WordCell,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    params: &MulticastParams,
    datagram: GroupDatagram<&[u8]>,
    #[cfg(feature = "alloc")] origin: Option<&RxBytes>,
    on_event: &mut F,
    on_evict: &mut E,
    stats: &R,
) -> MulticastRxNext
where
    F: FnMut(IterationEvent<'_, '_>),
    E: FnMut(usize),
    R: MulticastStatsRecorder + ?Sized,
{
    let GroupDatagram { bytes, src, now_ms } = datagram;
    let mut pos = 0usize;
    loop {
        // `pos` steps by what each message took of the bytes, so it stays within them.
        let msg = bytes.get(pos..).unwrap_or_default();
        #[cfg(feature = "alloc")]
        let msg_unit = origin.and_then(|unit| unit.subslice(pos..bytes.len()));
        let next = dispatch_multicast_message::<_, _, _, _, MAX_PEERS, WHOLE_WALK_LENDS, _>(
            dispatcher,
            params,
            GroupDatagram {
                bytes: msg,
                src,
                now_ms,
            },
            #[cfg(feature = "alloc")]
            msg_unit.as_ref(),
            on_event,
            on_evict,
            stats,
        );
        if !matches!(next, MulticastRxNext::Done) {
            return next;
        }
        match multicast_message_len(msg) {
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
/// `LENT` is the form of the walk that reached the message, which what a dropped member held is
/// retracted in (`retract_departed`). A `Frame` is read in the form of the walks of a whole
/// datagram (`WHOLE_WALK_LENDS`): the walk of a kept one reads its frames itself.
fn dispatch_multicast_message<
    F,
    R,
    E,
    Grow: TableGrowth,
    const MAX_PEERS: usize,
    const LENT: bool,
    W: crate::runtime_cell::WordCell,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    params: &MulticastParams,
    datagram: GroupDatagram<&[u8]>,
    #[cfg(feature = "alloc")] origin: Option<&RxBytes>,
    on_event: &mut F,
    on_evict: &mut E,
    stats: &R,
) -> MulticastRxNext
where
    F: FnMut(IterationEvent<'_, '_>),
    E: FnMut(usize),
    R: MulticastStatsRecorder + ?Sized,
{
    let GroupDatagram { bytes, src, now_ms } = datagram;
    // A build that lends reads a frame where its datagram lies, whatever unit it came in.
    #[cfg(all(feature = "alloc", feature = "session-unicast",))]
    let _ = origin;
    match bytes.first().map(|h| h & 0x1f) {
        Some(wire_const::T_MID_JOIN) => {
            // A JOIN announces its zid; validate (§3.2 rejection rules), then
            // admit / refresh the peer at this address. Filter our own zid: a
            // node is not its own peer.
            if let Some((join, zid)) = decode_join_named(bytes) {
                // R2848 — counted before the own-zid filter, as upstream counts
                // what its link hands over. Every group link of wz's stacks (host
                // sockets, Zephyr, lwIP, tokio) drops what its own sender sent
                // before it gets here, as upstream's link does, so a JOIN of this
                // node's zid is another node's that took the same zid, or one a
                // sender whose source no address names (a wildcard bind, a
                // program's own transport) sent, and that link received it.
                stats.transport_message_received();
                if join.zid != params.zid.as_slice() {
                    // zenoh asks whether its table has room for a new member before it reads
                    // the Join's terms, so a Join it turns away there is a refusal and not an
                    // incompatible Join, whatever it advertises. zenoh-pico reads the terms first,
                    // and its rule meets the cap where the member is admitted.
                    // SAFETY (each `exclusive` of this arm): a JOIN changes the table before
                    // anything of it is handed out, and no hand-out is made while the change is.
                    if params.join_rule == GroupJoinRule::Zenoh
                        && unsafe { dispatcher.exclusive() }.turn_away_at_capacity(src)
                    {
                        return MulticastRxNext::Done;
                    }
                    // R311y227 — the JOIN `ext_qos` (`None` = a non-qos peer), whose
                    // per-priority next-SNs seed each of the peer's conduits. A build
                    // without `transport-qos` reads no offer.
                    #[cfg(feature = "transport-qos")]
                    let qos_next_sns = decode_join_qos(bytes);
                    #[cfg(feature = "transport-qos")]
                    let peer_offers_qos = qos_next_sns.is_some();
                    #[cfg(not(feature = "transport-qos"))]
                    let peer_offers_qos = false;
                    match judge_join(&join, params, peer_offers_qos) {
                        Ok(baseline) => {
                            // R2728 (§5.21 `router-multicast-faces`) — KEEP the
                            // admission outcome: the `Admitted` / `Refreshed` split is
                            // the one fact that separates a new peer from a live
                            // peer's periodic beacon.
                            #[cfg(feature = "transport-qos")]
                            let admission = unsafe { dispatcher.exclusive() }.ingest_join_qos(
                                zid,
                                src,
                                baseline,
                                qos_next_sns,
                                now_ms,
                            );
                            #[cfg(not(feature = "transport-qos"))]
                            let admission = unsafe { dispatcher.exclusive() }
                                .ingest_join(zid, src, baseline, now_ms);
                            // R2728 — announce the ARRIVAL, the half this surface
                            // lacked: the departure event has existed since R311y784
                            // and nothing ever said a peer had COME. Fired only on
                            // `Admitted`, which is the branch that allocated the slot
                            // — the same call site both references announce from
                            // (`zenoh/src/net/routing/gateway.rs` @
                            // `pub fn new_peer_multicast`, which is where zenoh mints
                            // that peer's FACE, and
                            // `vendor/zenoh-pico/src/transport/multicast/rx.c` @
                            // `_z_connectivity_peer_connected(`). A `Refreshed`
                            // beacon must NOT re-announce: a consumer that builds
                            // per-peer state on arrival would rebuild it every join
                            // interval.
                            if matches!(admission, JoinOutcome::Admitted) {
                                on_event(IterationEvent::MulticastPeerArrived(
                                    MulticastPeerArrived {
                                        peer: MulticastPeerId::from_wire(join.zid.into_inner()),
                                        // The role is read off the BEACON, not off
                                        // `JoinBaseline::whatami` — that field is
                                        // `multicast-declarations`-gated because the
                                        // Designated-Router election is what added
                                        // it, and this announcement is owed on every
                                        // build that has a multicast ingress. Same
                                        // projection either way
                                        // (`WhatAmI::from_wire` on the 2-bit JOIN
                                        // field, `None` for a code this node does not
                                        // recognize), taken one step nearer the wire.
                                        whatami: WhatAmI::from_wire(join.whatami()),
                                        locator: src,
                                    },
                                ));
                            }
                            // R2417 — negotiate this peer's protocol PATCH level off
                            // the SAME beacon, after the admission above: the level
                            // is the sole gate on reading its fragment chains under
                            // the `0x2 First` / `0x3 Drop` rules, and both
                            // references re-copy it from EVERY JOIN rather than only
                            // the admitting one (pico
                            // `src/transport/multicast/rx.c` @
                            // `entry->common._patch = msg->_patch < _Z_CURRENT_PATCH
                            // ? msg->_patch : _Z_CURRENT_PATCH`, at its refresh site
                            // beside the lease and SN copies). A refused JOIN leaves
                            // no slot, so this is a no-op exactly then.
                            #[cfg(feature = "reassembly")]
                            dispatcher.get().record_peer_patch(
                                src,
                                crate::multicast_join::decode_join_patch(bytes),
                            );
                        }
                        Err(mismatch) => {
                            // A refused Join is counted, and its sender's frames stay
                            // unread: the SN gate has no conduit for an address that
                            // was never admitted. For an ALREADY-ADMITTED address the
                            // rule decides (`GroupJoinRule`). zenoh-pico drops a member
                            // whose resolutions or batch size changed and ignores a
                            // Join of another version
                            // (`src/transport/multicast/rx.c` @
                            // `if (msg->_version != Z_PROTO_VERSION) {` returns before
                            // the member is looked at). zenoh refuses the Join and keeps
                            // the member here; upstream then ends its whole transport
                            // (see `GroupJoinRule`), which wz does not.
                            //
                            // `drop_by_src_with` is a no-op when nothing is admitted at
                            // `src`, so the departure event cannot be manufactured for a
                            // peer that never existed.
                            unsafe { dispatcher.exclusive() }.note_incompatible_join();
                            if params.join_rule == GroupJoinRule::Pico
                                && matches!(
                                    mismatch,
                                    JoinMismatch::Resolution | JoinMismatch::BatchSize
                                )
                            {
                                let mut dropped = None;
                                unsafe { dispatcher.exclusive() }.drop_by_src_evicting(
                                    src,
                                    MulticastPeerLostReason::CapabilitiesChanged,
                                    on_evict,
                                    |lost| dropped = Some(lost),
                                );
                                if let Some(lost) = dropped {
                                    on_event(IterationEvent::MulticastPeerLost(lost));
                                }
                                // Open-debt item 913 — and what it declared goes with it.
                                #[cfg(all(feature = "codec-declare", feature = "alloc"))]
                                retract_departed::<LENT, MAX_PEERS, _, _, _>(dispatcher, on_event);
                            }
                        }
                    }
                }
            }
            MulticastRxNext::Done
        }
        // A build that lends reads the frame where its datagram lies and lends each record
        // (`dispatch_multicast_frame_in_place`); any other heap build decodes an owned batch.
        #[cfg(any(not(feature = "alloc"), feature = "session-unicast"))]
        Some(wire_const::T_MID_FRAME) => {
            dispatch_multicast_frame_in_place(
                dispatcher,
                GroupDatagram { bytes, src, now_ms },
                None,
                false,
                on_event,
                stats,
            )
            .next
        }
        #[cfg(all(feature = "alloc", not(feature = "session-unicast")))]
        Some(wire_const::T_MID_FRAME) => {
            // A1b data plane: decode, admit against the sender's per-channel SN
            // gate (which also refreshes its lease), and fan the NetworkMessage
            // batch to the observer. A frame from an unknown peer or a
            // malformed envelope / payload is dropped; an out-of-order SN hands
            // the in-progress-chain abort back to the caller.
            //
            // With an origin the frame is decoded OUT OF it, so its payload and the
            // messages walked from the payload are ranges of the datagram the link
            // read; without one the decode copies, as it always did.
            let parsed = match origin {
                Some(unit) => parse_inbound_consuming_in(unit).map(|(frame, _)| frame),
                None => parse_inbound(bytes),
            };
            if let Ok(InboundFrame::Frame {
                reliable,
                sn,
                payload,
                has_ext,
                extensions,
                priority,
                ..
            }) = parsed
            {
                stats.transport_message_received();
                // R311y227 — admit against the frame's OWN per-priority conduit
                // (the qos peer's per-conduit SN streams gate independently). A
                // non-qos frame decodes as `Priority::DEFAULT`, so it rides the
                // single DEFAULT conduit — byte-identical to the pre-R311y227 gate.
                match dispatcher
                    .get()
                    .ingest_frame_by_src_qos(src, priority, reliable, sn, now_ms)
                {
                    FrameIngest::Admitted => {
                        // A batch whose chains hold an extension its
                        // message does not define, with the M bit set, is dropped
                        // whole, as one that does not decode is.
                        if let Ok(messages) = admit_frame_payload_in(&payload) {
                            // The `ingest_frame_by_src` `&mut dispatcher` borrow
                            // ended at the match scrutinee (`FrameIngest` is a
                            // fieldless enum), so the dispatcher is free to
                            // re-borrow here for the §5.21 routing-namespace
                            // ingress strip.
                            #[cfg_attr(
                                not(any(
                                    feature = "routing-namespace",
                                    feature = "multicast-ingress-gate"
                                )),
                                allow(unused_mut)
                            )]
                            let mut outcome = DriverLoopOutcome::FramePayload {
                                reliable,
                                sn,
                                messages,
                                has_ext,
                                extensions,
                                // R311y227 — the frame's decoded `ext_qos` band,
                                // now that the per-priority conduit gate
                                // (`ingest_frame_by_src_qos`) isolates each priority
                                // stream. Surfaced to the delivery outcome so a
                                // router egress / app observes the same band the
                                // frame carried. DEFAULT for a non-qos frame (no
                                // ext_qos), so a non-`transport-qos` build is
                                // unchanged.
                                priority,
                            };
                            // §5.21 routing-namespace — strip this peer's inbound
                            // batch (per-peer via `src`) BEFORE the observer fan,
                            // the multicast INGRESS seam (the `ENamespace` mirror).
                            // No-op when no namespace is installed / feature off.
                            // §5.21 router-multicast-faces (I3a) — resolve this
                            // peer's aliased Push keyexprs against the DeclKexpr
                            // declarations it sent over the group, per peer via
                            // `src`, BEFORE the fan (the id-only -> literal mirror
                            // of the namespace strip). Runs BEFORE the namespace
                            // strip so a namespaced+aliased push is first made
                            // literal, then the prefix is stripped from the
                            // literal. No-op when the feature is off (MCU) or the
                            // peer declared no aliases.
                            // SAFETY (each `exclusive` below): the batch is handed out after the
                            // table's changes for it are made, and none is made during a hand-out.
                            #[cfg(feature = "multicast-declarations")]
                            unsafe { dispatcher.exclusive() }
                                .apply_declared_aliases(src, &mut outcome);
                            // §5.21 router-multicast-faces (sub plane, S1) — ingest
                            // this peer's DeclareSubscriber / UndeclareSubscriber into
                            // its per-peer remote-sub table (read-only on the batch),
                            // AFTER the alias pass (so an aliased sub resolves against
                            // the peer's now-populated keyexpr_table) and BEFORE the
                            // namespace strip (the alias table is namespace-inclusive).
                            // No-op when the feature is off (MCU) or the peer sent no
                            // sub declaration.
                            #[cfg(feature = "multicast-declarations")]
                            unsafe { dispatcher.exclusive() }
                                .apply_declared_subscriptions(src, &outcome);
                            // R2848 — counted here, after the alias pass and
                            // before the namespace strip; the reassembled
                            // chain counts at the same point.
                            count_received_network_messages(
                                dispatcher.get(),
                                src,
                                &outcome,
                                &mut |zid: &[u8], msg: &NetworkMessage| {
                                    stats.network_message_received(zid, msg)
                                },
                            );
                            #[cfg(feature = "routing-namespace")]
                            unsafe { dispatcher.exclusive() }
                                .apply_namespace_ingress(src, &mut outcome);
                            // The host's admission gate (access control), AFTER the strip so it
                            // judges the key the application would receive. No gate installed,
                            // or the feature off, is no work at all.
                            #[cfg(feature = "multicast-ingress-gate")]
                            dispatcher.get().apply_ingress_gate(&mut outcome);
                            // Open-debt item 913 — this member's declarations scoped apart
                            // from every other member's, on a dispatcher that keeps them
                            // apart; after the namespace strip, which correlates the raw ids.
                            #[cfg(feature = "codec-declare")]
                            dispatcher.get().apply_member_scope(src, &mut outcome);
                            // Item 751 — name the member the data is from, so the
                            // observer's `Poll` is not anonymous.
                            if let Some(zid) = dispatcher.get().peer_zid_by_src(src) {
                                on_event(IterationEvent::MulticastSource(
                                    MulticastPeerId::from_wire(zid),
                                ));
                            }
                            on_event(IterationEvent::Poll(&outcome));
                        }
                        MulticastRxNext::Done
                    }
                    FrameIngest::OutOfOrder => {
                        MulticastRxNext::FrameOutOfOrder { reliable, priority }
                    }
                    _ => MulticastRxNext::Done,
                }
            } else {
                MulticastRxNext::Done
            }
        }
        Some(wire_const::T_MID_FRAGMENT) => {
            stats.transport_message_received();
            MulticastRxNext::Fragment
        }
        Some(wire_const::T_MID_KEEP_ALIVE) => {
            stats.transport_message_received();
            // A liveness ping refreshes the sender's lease (robustness if its
            // JOIN beacons are lost).
            dispatcher.get().refresh_by_src(src, now_ms);
            MulticastRxNext::Done
        }
        Some(wire_const::T_MID_CLOSE) => {
            stats.transport_message_received();
            MulticastRxNext::Close
        }
        _ => MulticastRxNext::Done,
    }
}

/// What the walk of a group `Frame` read where its datagram lies came to: the verdict the walk of
/// the datagram goes on with, and, when it stopped before a record the host had no room for,
/// where in the message that record starts.
#[cfg(any(not(feature = "alloc"), feature = "session-unicast"))]
struct FrameRead {
    next: MulticastRxNext,
    // Read by the walk of a datagram a transport keeps, which a build without reassembly has none of.
    #[cfg(feature = "reassembly")]
    stopped_at: Option<usize>,
}

/// The `Frame` arm of [`dispatch_multicast_message`] for a build that lends a group's records:
/// the frame is read where its datagram lies, admitted by the same per-channel SN gate, and each
/// record of its payload is lent to the observer as [`IterationEvent::InPlace`], preceded by the
/// [`IterationEvent::MulticastSource`] that names the member, a member's declarations scoped by
/// the member where the dispatcher keeps its members apart.
///
/// `resume` is where in `bytes` the next record starts in a frame an earlier walk stopped in:
/// its head was admitted then, so the SN gate is not asked again, and its records are read on
/// from there. With `may_stop` (a transport that keeps the datagram) the walk ends before a
/// record once `on_event` takes no other (`FrameRead::stopped_at`).
///
/// A payload that stops decoding ends the walk where it fails, with the records before it
/// already handed over: a multicast peer has no session to tell, so the datagram stays
/// unanswered, which is also what the owned form does with a batch that does not decode
/// (there nothing before the failure has been handed over, because the batch is decoded
/// whole first). A build with `transport-stats` counts each record lent against the member that
/// sent it, by the class read off the record, where the owned form counts each message of the
/// batch it hands over.
#[cfg(any(not(feature = "alloc"), feature = "session-unicast"))]
fn dispatch_multicast_frame_in_place<
    F,
    R,
    Grow: TableGrowth,
    const MAX_PEERS: usize,
    W: crate::runtime_cell::WordCell,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    datagram: GroupDatagram<&[u8]>,
    resume: Option<usize>,
    may_stop: bool,
    on_event: &mut F,
    stats: &R,
) -> FrameRead
where
    F: crate::driver_loop::EventSink + ?Sized,
    R: MulticastStatsRecorder + ?Sized,
{
    let GroupDatagram { bytes, src, now_ms } = datagram;
    let done = |next| FrameRead {
        next,
        #[cfg(feature = "reassembly")]
        stopped_at: None,
    };
    let Some(Ok((head, payload_at))) = crate::inbound::parse_frame_in_place(bytes) else {
        return done(MulticastRxNext::Done);
    };
    let (reliable, sn, priority) = (head.reliable, head.sn, head.priority());
    // A frame read on from where an earlier walk stopped was counted and admitted then.
    if resume.is_none() {
        stats.transport_message_received();
        match dispatcher
            .get()
            .ingest_frame_by_src_qos(src, priority, reliable, sn, now_ms)
        {
            FrameIngest::Admitted => {}
            FrameIngest::OutOfOrder => {
                return done(MulticastRxNext::FrameOutOfOrder { reliable, priority })
            }
            _ => return done(MulticastRxNext::Done),
        }
    }
    // Each record is asked of the host's admission gate before it is handed, after the member's
    // scope, as the owned batch is gated after it is scoped. The sink is the gate's type from here,
    // so the walk's methods are its `EventSink`'s.
    #[cfg(feature = "multicast-ingress-gate")]
    use crate::driver_loop::EventSink as _;
    #[cfg(feature = "multicast-ingress-gate")]
    let mut gated =
        crate::multicast_dispatch::GatedSink::new(dispatcher.get().ingress_gate(), on_event);
    #[cfg(feature = "multicast-ingress-gate")]
    let on_event = &mut gated;
    let member = dispatcher
        .get()
        .peer_zid_by_src(src)
        .map(MulticastPeerId::from_wire);
    if let Some(member) = member {
        on_event.event(IterationEvent::MulticastSource(member));
    }
    let records_at = resume.unwrap_or(payload_at).min(bytes.len());
    #[cfg(all(feature = "transport-stats", feature = "alloc"))]
    let mut counted = |record: &crate::network_message::RecordClass<'_>| {
        if let Some(member) = &member {
            stats.network_record_received(member.as_slice(), record.priority, &record.class);
        }
    };
    let walk = crate::driver_loop::LentWalk::new(
        bytes.get(records_at..).unwrap_or_default(),
        reliable,
        sn,
        priority,
        may_stop,
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        &mut counted,
    );
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "session-unicast",
    ))]
    let mut scope = dispatcher.get().member_scope(src);
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "session-unicast",
    ))]
    let walk = walk.with_member(scope.as_deref_mut());
    // The member's declarations are absorbed as it sent them, then its namespace strips each
    // record's key or drops the record, before the record is lent; a key it named through its own
    // alias is carried as its literal.
    #[cfg(feature = "multicast-declarations")]
    let mut ingress = dispatcher.get().member_ingress(src);
    #[cfg(feature = "multicast-declarations")]
    let walk = match ingress.as_mut() {
        Some(ingress) => walk.with_admission(ingress),
        None => walk,
    }
    .with_aliases(dispatcher.get().member_aliases(src));
    // The member's namespace strips each record's key, or drops the record, before it is lent.
    #[cfg(all(feature = "routing-namespace", not(feature = "multicast-declarations")))]
    let mut namespace = dispatcher.get().namespace_scope(src);
    #[cfg(all(feature = "routing-namespace", not(feature = "multicast-declarations")))]
    let walk = match namespace.as_deref_mut() {
        Some(ingress) => walk.with_admission(ingress),
        None => walk,
    };
    let walked = on_event.walk_lent(walk);
    // Only a datagram a transport keeps is walked on from where the walk stopped.
    #[cfg(not(feature = "reassembly"))]
    let _ = walked;
    FrameRead {
        next: MulticastRxNext::Done,
        #[cfg(feature = "reassembly")]
        stopped_at: match walked {
            Ok((read, true)) => Some(records_at.saturating_add(read)),
            _ => None,
        },
    }
}

/// The reassembly-aware RX dispatch: [`dispatch_multicast_inbound`] PLUS the
/// reassembly-divergent tail, applied with the caller's reassembly Router so
/// the out-of-order-Frame chain abort, Fragment reassembly, and pre-Close
/// peer-chain abort live HERE ONCE instead of being hand-mirrored in each
/// drive loop's match (R311mh — the session-review Finding B: the classify was
/// already SSOT via [`dispatch_multicast_inbound`], but the tail wiring was
/// duplicated byte-for-byte between the AP `multicast_glue` and MCU
/// `multicast_drive` loops). Both reassembly-built loops call THIS; a
/// non-reassembly loop calls the plain [`dispatch_multicast_inbound`] and acts
/// only on [`MulticastRxNext::Close`] (FrameOutOfOrder / Fragment are no-ops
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
    W: crate::runtime_cell::WordCell,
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
    W: crate::runtime_cell::WordCell,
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
    W: crate::runtime_cell::WordCell,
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
    F: FnMut(IterationEvent<'_, '_>),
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
    W: crate::runtime_cell::WordCell,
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
    F: FnMut(IterationEvent<'_, '_>),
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
        let next = dispatch_multicast_message::<_, _, _, _, MAX_PEERS, WHOLE_WALK_LENDS, _>(
            dispatcher,
            params,
            GroupDatagram {
                bytes: msg,
                src,
                now_ms,
            },
            #[cfg(feature = "alloc")]
            msg_unit.as_ref(),
            on_event,
            &mut |idx: usize| abort_peer_chains(reasm, idx),
            stats,
        );
        match next {
            MulticastRxNext::Done => match multicast_message_len(msg) {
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
                reassembling_tail::<_, MAX_PEERS, SLOTS, CAP, _, _, _, WHOLE_WALK_LENDS, _, _>(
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
/// [`MulticastRxNext::Done`], shared by the walk of a whole datagram and the walk of one its
/// transport keeps ([`dispatch_multicast_inbound_kept`]), in the form of the walk that reached it
/// (`LENT`): a fragment is staged and its completed chain handed over lent or owned, and what a
/// member that closed held is retracted the same way.
#[cfg(feature = "reassembly")]
fn reassembling_tail<
    F,
    const MAX_PEERS: usize,
    const SLOTS: usize,
    const CAP: usize,
    S,
    R,
    Grow: TableGrowth,
    const LENT: bool,
    W: crate::runtime_cell::WordCell,
    P,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    datagram: GroupDatagram<&[u8]>,
    next: MulticastRxNext,
    on_event: &mut F,
    stats: &R,
) where
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers<Peer = crate::reassembly_dispatch::PeerKey>,
    F: crate::driver_loop::EventSink + ?Sized,
    R: MulticastStatsRecorder + ?Sized,
{
    let GroupDatagram {
        bytes: msg,
        src,
        now_ms,
    } = datagram;
    // A walk that lends counts a record of a chain only where the counters are kept.
    #[cfg(any(not(feature = "alloc"), feature = "session-unicast"))]
    let _ = stats;
    match next {
        MulticastRxNext::Done => {}
        MulticastRxNext::FrameOutOfOrder { reliable, priority } => {
            // An out-of-order Frame clears the channel's in-progress chain
            // (pico clears the dbuf + state, multicast/rx.c): the dropped frame
            // may have superseded the chain's continuation. R311y227 — abort the
            // SAME (peer, priority, reliable) chain the rejected frame's band
            // would have continued, so a qos peer's OTHER-priority chains are
            // untouched. DEFAULT for a non-qos frame (byte-identical to before).
            if let Some(idx) = dispatcher.get().peer_index_by_src(src) {
                reasm.abort_channel(&multicast_chain_key(idx), priority, reliable);
            }
        }
        MulticastRxNext::Fragment => {
            // A walk that lends stages the fragment from where its datagram lies and lends the
            // records of a completed chain (`ingest_multicast_fragment_in_place`).
            #[cfg(any(not(feature = "alloc"), feature = "session-unicast"))]
            if LENT {
                if let Some(Ok((head, payload_at))) = crate::inbound::parse_fragment_in_place(msg) {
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
            }
            #[cfg(all(feature = "alloc", not(feature = "session-unicast")))]
            if !LENT {
                // SN-gate per peer, reassemble per (slot, channel) chain; a
                // completed chain fans the SAME FramePayload Poll a whole Frame does
                // (zenoh-pico `_z_multicast_handle_fragment_inner`).
                if let Ok(InboundFrame::Fragment {
                    reliable,
                    sn,
                    more,
                    payload,
                    priority,
                    markers,
                    ..
                }) = parse_inbound(msg)
                {
                    // R311y227 — the fragment's decoded `ext_qos` band selects its
                    // per-priority conduit gate + reassembly chain (DEFAULT for a
                    // non-qos peer, so the pre-R311y227 path is unchanged).
                    // R2417 — `markers` is the fragment's own `0x2 First` /
                    // `0x3 Drop` projection, which `parse_inbound` has always
                    // decoded and this arm used to discard through the `..`.
                    // Whether it is ACTED ON is the peer's negotiated patch
                    // level, resolved inside the ingest from the peer table.
                    // R2848 — a completed chain's messages are counted against
                    // their sender inside the ingest, at the Frame arm's point.
                    ingest_multicast_fragment_counted(
                        dispatcher,
                        reasm,
                        crate::multicast_dispatch::GroupFragment {
                            src,
                            reliable,
                            sn,
                            more,
                            priority,
                            markers,
                            payload: &payload,
                        },
                        now_ms,
                        &mut |event: IterationEvent<'_, '_>| on_event.event(event),
                        &mut |zid: &[u8], msg: &NetworkMessage| {
                            stats.network_message_received(zid, msg)
                        },
                    );
                }
            }
        }
        MulticastRxNext::Close => {
            // The departing peer's in-progress chains die with it BEFORE its
            // slot index can recycle (pico's per-entry dbufs).
            if let Some(idx) = dispatcher.get().peer_index_by_src(src) {
                abort_peer_chains(reasm, idx);
            }
            // R311y784 — an ANNOUNCED departure. Distinguished from the
            // sweep's inferred one at the observer, because a peer saying
            // "I am leaving" and a peer that stopped answering are
            // different facts about the network. The member is let go of before its
            // departure is handed out.
            let mut closed = None;
            // SAFETY: no hand-out is made while the table is changed.
            unsafe { dispatcher.exclusive() }.close_by_src_with(src, |lost| closed = Some(lost));
            if let Some(lost) = closed {
                on_event.event(IterationEvent::MulticastPeerLost(lost));
            }
            // Open-debt item 913 — and what it declared goes with it.
            #[cfg(all(feature = "codec-declare", feature = "alloc"))]
            retract_departed::<LENT, MAX_PEERS, _, _, _>(dispatcher, on_event);
        }
    }
}

/// Hand `on_event` the undeclarations of what the members that left since the last call held, in
/// the form of the walk that dropped them (`LENT`): each lent under its member's tag, as that walk
/// hands the member's records, or as one owned batch. A heap build with the counters of
/// `transport-stats` has both forms, one for each walk (see "What a build reads in place").
#[cfg(all(feature = "codec-declare", feature = "alloc"))]
fn retract_departed<
    const LENT: bool,
    const MAX_PEERS: usize,
    Grow: TableGrowth,
    F,
    W: crate::runtime_cell::WordCell,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    on_event: &mut F,
) where
    F: crate::driver_loop::EventSink + ?Sized,
{
    #[cfg(feature = "session-unicast")]
    if LENT {
        // Each departed member's declarations are taken out of the table, and only then handed:
        // SAFETY (`exclusive`): no hand-out is made while the table is changed.
        while let Some(member) = unsafe { dispatcher.exclusive() }.take_departed() {
            for retraction in member.retracted() {
                let declare = retraction.lent();
                on_event.record(
                    crate::driver_loop::InPlaceRecord::of_frame(
                        crate::driver_loop::RecordView::Declare(&declare),
                        true,
                        0,
                        crate::qos::Priority::DEFAULT,
                    )
                    .sent_by(retraction.sender()),
                );
            }
        }
    }
    #[cfg(not(feature = "session-unicast"))]
    if !LENT {
        // SAFETY: the batch is taken out of the table before it is handed.
        let retracted = unsafe { dispatcher.exclusive() }.take_member_retractions();
        if let Some(retracted) = retracted {
            on_event.event(IterationEvent::Poll(&retracted));
        }
    }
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
///
/// [`EventSink::takes_another`]: crate::driver_loop::EventSink::takes_another
#[cfg(feature = "reassembly")]
pub fn dispatch_multicast_inbound_kept<
    const MAX_PEERS: usize,
    const SLOTS: usize,
    const CAP: usize,
    S,
    R,
    Grow: TableGrowth,
    W: crate::runtime_cell::WordCell,
    P,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    params: &MulticastParams,
    datagram: GroupDatagram<&[u8]>,
    walk: GroupWalk,
    on_event: &mut dyn crate::driver_loop::EventSink,
    stats: &R,
) -> Option<GroupResume>
where
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers<Peer = crate::reassembly_dispatch::PeerKey>,
    R: MulticastStatsRecorder + ?Sized,
{
    let GroupDatagram { bytes, src, now_ms } = datagram;
    let GroupWalk { resume, may_stop } = walk;
    #[cfg(all(feature = "alloc", not(feature = "session-unicast")))]
    {
        let _ = (resume, may_stop);
        walk_multicast_inbound_reassembling(
            dispatcher,
            reasm,
            params,
            GroupDatagram { bytes, src, now_ms },
            None,
            &mut |event: IterationEvent<'_, '_>| on_event.event(event),
            stats,
        );
        None
    }
    #[cfg(any(not(feature = "alloc"), feature = "session-unicast"))]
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

/// The walk behind [`dispatch_multicast_inbound_kept`] where a group's records are lent.
#[cfg(all(
    feature = "reassembly",
    any(not(feature = "alloc"), feature = "session-unicast")
))]
fn walk_kept<
    const MAX_PEERS: usize,
    const SLOTS: usize,
    const CAP: usize,
    S,
    R,
    Grow,
    W: crate::runtime_cell::WordCell,
    P,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    params: &MulticastParams,
    datagram: GroupDatagram<&[u8]>,
    walk: GroupWalk,
    on_event: &mut dyn crate::driver_loop::EventSink,
    stats: &R,
) -> Option<GroupResume>
where
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers<Peer = crate::reassembly_dispatch::PeerKey>,
    R: MulticastStatsRecorder + ?Sized,
    Grow: TableGrowth,
{
    let GroupDatagram { bytes, src, now_ms } = datagram;
    let GroupWalk { resume, may_stop } = walk;
    let mut at = resume.map_or(0, |resume| resume.message);
    let mut record = resume.and_then(|resume| resume.record);
    let mut first = true;
    while at < bytes.len() {
        // A walk always moves on: the host is asked only after it was handed something.
        if !first && may_stop && !on_event.takes_another() {
            return Some(GroupResume {
                message: at,
                record: None,
            });
        }
        first = false;
        let msg = bytes.get(at..).unwrap_or_default();
        let next = if msg.first().map(|h| h & 0x1f) == Some(wire_const::T_MID_FRAME) {
            let read = dispatch_multicast_frame_in_place(
                dispatcher,
                GroupDatagram {
                    bytes: msg,
                    src,
                    now_ms,
                },
                record.take(),
                may_stop,
                on_event,
                stats,
            );
            if let Some(stopped) = read.stopped_at {
                return Some(GroupResume {
                    message: at,
                    record: Some(stopped),
                });
            }
            read.next
        } else {
            // A member the message drops takes its chains with it, as in the walk of a whole
            // datagram.
            dispatch_multicast_message::<_, _, _, _, MAX_PEERS, true, _>(
                dispatcher,
                params,
                GroupDatagram {
                    bytes: msg,
                    src,
                    now_ms,
                },
                #[cfg(feature = "alloc")]
                None,
                &mut |event: IterationEvent<'_, '_>| on_event.event(event),
                &mut |idx: usize| abort_peer_chains(reasm, idx),
                stats,
            )
        };
        match next {
            MulticastRxNext::Done => at = at.saturating_add(multicast_message_len(msg)?),
            other => {
                reassembling_tail::<_, MAX_PEERS, SLOTS, CAP, _, _, _, true, _, _>(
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
                return None;
            }
        }
    }
    None
}

/// The reassembly-aware multicast sweep tick: reclaim stalled reassembly chains
/// past their deadline (surfacing the timed-out count as an
/// [`IterationEvent::ReassemblyTimeout`]) THEN evict leased-out peers, aborting
/// each evicted slot's chains before its index recycles. The reassembly twin of
/// the bare [`MulticastDispatcher::sweep`] — R311mh extracts it so the AP
/// `multicast_glue` and MCU `multicast_drive` loops stop hand-mirroring the
/// identical `sweep_reporting` + `sweep_with(abort_peer_chains)` pair. A
/// non-reassembly loop calls the bare `sweep` instead.
#[cfg(feature = "reassembly")]
pub fn sweep_multicast_reassembling<
    F,
    const MAX_PEERS: usize,
    const SLOTS: usize,
    const CAP: usize,
    S,
    Grow: TableGrowth,
    W: crate::runtime_cell::WordCell,
    P,
>(
    dispatcher: &mut MulticastDispatcher<MAX_PEERS, Grow, W>,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    now_ms: u64,
    on_event: &mut F,
) -> u64
where
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers<Peer = crate::reassembly_dispatch::PeerKey>,
    F: FnMut(IterationEvent<'_, '_>),
{
    sweep_reassembling::<F, MAX_PEERS, SLOTS, CAP, S, Grow, WHOLE_WALK_LENDS, W, P>(
        &mut TableRef::of(dispatcher),
        reasm,
        now_ms,
        on_event,
    )
}

/// [`sweep_multicast_reassembling`] for a group whose datagrams its transport may keep, read by
/// `dispatch_multicast_inbound_kept`: what each expired member held is retracted in the form that
/// walk hands a member's records, lent wherever the group can lend them.
#[cfg(feature = "reassembly")]
pub fn sweep_multicast_kept<
    F,
    const MAX_PEERS: usize,
    const SLOTS: usize,
    const CAP: usize,
    S,
    Grow: TableGrowth,
    W: crate::runtime_cell::WordCell,
    P,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    now_ms: u64,
    on_event: &mut F,
) -> u64
where
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers<Peer = crate::reassembly_dispatch::PeerKey>,
    F: FnMut(IterationEvent<'_, '_>),
{
    sweep_reassembling::<F, MAX_PEERS, SLOTS, CAP, S, Grow, true, W, P>(
        dispatcher, reasm, now_ms, on_event,
    )
}

/// The sweep behind [`sweep_multicast_reassembling`] and `sweep_multicast_kept`, retracting what
/// an expired member held in the form `LENT` names.
#[cfg(feature = "reassembly")]
fn sweep_reassembling<
    F,
    const MAX_PEERS: usize,
    const SLOTS: usize,
    const CAP: usize,
    S,
    Grow: TableGrowth,
    const LENT: bool,
    W: crate::runtime_cell::WordCell,
    P,
>(
    dispatcher: &mut TableRef<'_, MAX_PEERS, Grow, W>,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    now_ms: u64,
    on_event: &mut F,
) -> u64
where
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers<Peer = crate::reassembly_dispatch::PeerKey>,
    F: FnMut(IterationEvent<'_, '_>),
{
    crate::reassembly_dispatch::sweep_reporting(reasm, now_ms, on_event);
    // The two observers serve two different consumers and both are used here:
    // the slot INDEX aborts this node's own chains (private bookkeeping), the
    // DEPARTURE tells the application which peer went quiet. They are separate
    // so the chain abort is the Router's own, whatever the peer machine hands up.
    // Each expired member is let go of, and only then its departure handed out; the one walk
    // reads the next lapse of those left.
    let mut walk = LapseWalk::new();
    // SAFETY (`exclusive`): no hand-out is made while the table is changed.
    while let Some(departed) =
        unsafe { dispatcher.exclusive() }
            .sweep_one(now_ms, &mut walk, &mut |at| abort_peer_chains(reasm, at))
    {
        if let Some(lost) = departed {
            on_event(IterationEvent::MulticastPeerLost(lost));
        }
    }
    // Open-debt item 913 — and what each expired member declared goes with it.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    retract_departed::<LENT, MAX_PEERS, _, _, _>(dispatcher, on_event);
    walk.next_due_ms()
}

// What these read is the owned batch a heap build that does not lend decodes.
#[cfg(all(
    test,
    feature = "session-multicast",
    feature = "codec-join",
    feature = "alloc",
    not(feature = "session-unicast")
))]
mod batch_walk_tests {
    use super::*;
    use crate::multicast_dispatch::MulticastConfig;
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
            join_rule: GroupJoinRule::Pico,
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
                    if let IterationEvent::Poll(DriverLoopOutcome::FramePayload { .. }) = event {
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

    /// The multicast twin of the unicast sharing witness: the payload of a data
    /// frame a group member sent is a range of the DATAGRAM it arrived in, and
    /// not a copy of it.
    ///
    /// The datagram is a JOIN and then a data frame, so the frame is not at the
    /// front: the walk hands it the range of the datagram that starts at it, which
    /// is what a sample from the group has to be a part of. The address is read off
    /// the message the observer is handed, not off anything the test retains.
    ///
    /// The control is the copying entry point over the same bytes, which puts the
    /// payload OUTSIDE them and owns it; without it the address check could pass
    /// for a reason that has nothing to do with sharing.
    #[cfg(all(feature = "rx-shared-bytes", feature = "codec-push"))]
    #[test]
    fn a_multicast_frames_payload_is_a_range_of_the_datagram_it_arrived_in() {
        use crate::network_message::NetworkMessage;

        const BODY: &[u8] = b"multicast-payload-shared";

        /// The address of the first Push's payload in a delivered batch, and
        /// whether the message holds it as lent storage.
        fn first_payload(outcome: &DriverLoopOutcome) -> (usize, bool) {
            let DriverLoopOutcome::FramePayload { messages, .. } = outcome else {
                panic!("a data frame is fanned as a FramePayload, got {outcome:?}");
            };
            let NetworkMessage::Push(push) = &messages[0] else {
                panic!("the batch is one Push, got {:?}", messages[0]);
            };
            let crate::wire::PushOwnedVariant::CodecZenohMsgPut(put) = &push.body else {
                panic!("a literal put carries a Put body");
            };
            let wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 { payload, .. } =
                &put.extensions_has_0x12
            else {
                panic!("an inline Put");
            };
            let lent = payload.inner().is_shared();
            let at = crate::put_payload::inline_bytes(put).expect("an inline Put");
            (at.as_ptr() as usize, lent)
        }

        let push = crate::push_build::build_push_literal("demo/mc", BODY).expect("a literal put");
        let mut datagram = peer_join(&[0x22; 4]);
        datagram.extend_from_slice(&crate::frame_encode::encode_frame_with_push(0, push, true));
        let local = params(&[0x11; 4]);

        let lent = RxBytes::lend(datagram.clone());
        let span = lent.as_slice().as_ptr_range();
        let mut shared = None;
        let _ = dispatch_multicast_inbound_in(
            &mut running::<4>(),
            &local,
            &lent,
            PEER,
            1_000,
            &mut |event| {
                if let IterationEvent::Poll(outcome) = event {
                    shared = Some(first_payload(outcome));
                }
            },
            &(),
        );
        let (at, lent_field) = shared.expect("the frame behind the beacon was fanned");
        assert!(lent_field, "the message holds the payload as lent storage");
        assert!(
            span.contains(&(at as *const u8)),
            "the payload must be a range of the datagram, not a copy of it"
        );

        let span = datagram.as_ptr_range();
        let mut copied = None;
        let _ = dispatch_multicast_inbound(
            &mut running::<4>(),
            &local,
            &datagram,
            PEER,
            1_000,
            &mut |event| {
                if let IterationEvent::Poll(outcome) = event {
                    copied = Some(first_payload(outcome));
                }
            },
            &(),
        );
        let (at, lent_field) = copied.expect("the copying walk fanned the frame too");
        assert!(!lent_field, "the copying walk owns its payload");
        assert!(
            !span.contains(&(at as *const u8)),
            "the copying walk's payload lies outside the datagram"
        );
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
                    IterationEvent::Poll(crate::driver_loop::DriverLoopOutcome::FramePayload {
                        ..
                    }) => payloads += 1,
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
            "the marked chain reassembles into exactly one FramePayload"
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
                    IterationEvent::Poll(crate::driver_loop::DriverLoopOutcome::FramePayload {
                        ..
                    }) => payloads += 1,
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
            let mut local = params(&[0x11; 4]);
            local.join_rule = rule;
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
    ) -> Vec<crate::multicast_peer_arrived::MulticastPeerArrived> {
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
            seen[0].peer.as_slice(),
            &[0x22; 4],
            "the arrival names the peer that joined",
        );
        assert_eq!(
            seen[0].whatami,
            Some(WhatAmI::Router),
            "and the role it announced, which is what a face is classified by",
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
        let mut lost = 0usize;
        d.close_by_src_with(PEER, |_| lost += 1);
        assert_eq!(lost, 1, "the peer really left before it came back");
        assert!(d.peer_index_by_src(PEER).is_none(), "its slot was freed");

        let again = arrivals_of(&mut d, &local, &unit, 3_000);
        assert_eq!(again.len(), 1, "a readmission is an arrival, not a refresh");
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
            join_rule: GroupJoinRule::Pico,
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
        // SAFETY: nothing is handed out while the session is brought up.
        let table = unsafe { prepared.exclusive() };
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
            &mut |event| {
                if let IterationEvent::MulticastPeerArrived(arrived) = event {
                    // SAFETY: read while the walk hands the arrival out, the table held shared.
                    let table = unsafe { place.read() }.expect("built");
                    let members: Vec<_> = table.members_in_arrival().map(|m| m.peer).collect();
                    seen.push((arrived.peer, members));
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
    struct Reader<'a>(&'a TablePlace<4>);

    // SAFETY: the place is reached by one thread at a time, each holding the lock of the test
    // below while it does, and the walk lets that lock go only while it hands an event out.
    unsafe impl Send for Reader<'_> {}

    /// Another thread that reads the table under the lock the walk lets go of while it hands an
    /// event out finds the member the walk admitted, as a program's thread that lists the
    /// transports does while a group's record is handed out. The CONTROL is the read the thread
    /// makes once the walk is over, which finds the same member. Turned red by an arrival handed
    /// out before the admission (`dispatch_multicast_message`).
    #[test]
    fn a_second_thread_reading_under_the_lock_during_a_hand_out_sees_the_admitted_member() {
        let place = running_place();
        let lock = std::sync::Mutex::new(());
        let (ask, asked) = std::sync::mpsc::channel::<()>();
        let (tell, told) = std::sync::mpsc::channel::<usize>();
        std::thread::scope(|scope| {
            let reader = Reader(&place);
            let shared_lock = &lock;
            scope.spawn(move || {
                let reader = reader;
                while asked.recv().is_ok() {
                    let _held = shared_lock.lock().expect("the lock is whole");
                    // SAFETY: read under the lock the walk changes the table under.
                    let count = unsafe { reader.0.read() }
                        .map_or(0, |table| table.members_in_arrival().count());
                    tell.send(count).expect("the walk listens");
                }
            });
            let mut guard = Some(lock.lock().expect("the lock is whole"));
            // SAFETY: the other thread reads the table only under `lock`, which this thread holds
            // but while it hands an event out.
            let mut held = unsafe { place.handle() }.expect("the place built its table");
            let mut counts = Vec::new();
            dispatch_multicast_inbound_held(
                &mut held,
                &params(&[0x11; 4]),
                &join_then_keep_alive(),
                PEER,
                1_000,
                &mut |event| {
                    if matches!(event, IterationEvent::MulticastPeerArrived(_)) {
                        guard = None;
                        ask.send(()).expect("the reader listens");
                        counts.push(told.recv().expect("the reader answers"));
                        guard = Some(lock.lock().expect("the lock is whole"));
                    }
                },
                &(),
            );
            drop(guard);
            ask.send(()).expect("the reader listens");
            counts.push(told.recv().expect("the reader answers"));
            drop(ask);
            assert_eq!(
                counts,
                [1, 1],
                "during the hand-out, and the CONTROL after the walk"
            );
        });
    }
}

/// The walk of a group datagram steps over a Close, a KeepAlive, a transport OAM, an Init and an
/// Open by the reader `control_message_len` names (the session's reader of a control message, or
/// in a build without it the view of each of the first three), as far as the owned decode reads
/// it, and stops where that decode refuses.
#[cfg(test)]
mod control_extent_tests {
    use super::multicast_message_len;
    #[cfg(not(all(feature = "alloc", feature = "session-unicast")))]
    use crate::inbound::control_extent;
    use crate::inbound::parse_inbound_consuming;
    #[cfg(any(feature = "codec-keep-alive", feature = "alloc"))]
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
        #[cfg(not(all(feature = "alloc", feature = "session-unicast")))]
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
            steps_as_decoded(&[T_MID_KEEP_ALIVE | FLAG_T_Z, 0x1F, NEXT]);
        }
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
        #[cfg(not(all(feature = "alloc", feature = "session-unicast")))]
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
        #[cfg(not(all(feature = "alloc", feature = "session-unicast")))]
        assert!(matches!(control_extent(&reserved), Some(Err(_))));
        assert_eq!(multicast_message_len(&reserved), None);
    }

    #[test]
    fn a_frame_is_left_to_the_walk_and_ends_it() {
        let unit = [T_MID_FRAME, 0x01, NEXT];
        #[cfg(not(all(feature = "alloc", feature = "session-unicast")))]
        assert!(control_extent(&unit).is_none());
        assert_eq!(multicast_message_len(&unit), None);
    }

    /// `unit`, a handshake message, is stepped over to where its owned decode ends, by no view of
    /// a Close, a KeepAlive or an OAM.
    #[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
    fn handshake_steps_as_decoded(unit: &[u8]) {
        let owned = parse_inbound_consuming(unit).ok().map(|(_, used)| used);
        assert!(owned.is_some(), "{unit:02x?}: the fixture decodes");
        #[cfg(not(all(feature = "alloc", feature = "session-unicast")))]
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
        #[cfg(not(all(feature = "alloc", feature = "session-unicast")))]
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
        #[cfg(not(all(feature = "alloc", feature = "session-unicast")))]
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
    feature = "session-unicast",
))]
mod counted_lent_tests {
    use super::*;
    use crate::multicast_dispatch::MulticastConfig;
    use crate::multicast_join::encode_join;
    use crate::sn::{self, MulticastTxConduits};
    use alloc::vec::Vec;
    use core::cell::Cell;
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};
    use wz_codecs::whatami::WhatAmI;
    use wz_codecs_test_support::TestWire as _;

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
            join_rule: GroupJoinRule::Pico,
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
        unit.extend(
            crate::push_build::build_push_literal("demo/counted", b"v")
                .expect("a literal put")
                .encode_to_vec(),
        );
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
    feature = "session-unicast",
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
    use wz_codecs_test_support::TestWire as _;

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
            join_rule: GroupJoinRule::Pico,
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
            unit.extend(
                crate::push_build::build_push_literal(key, b"v")
                    .expect("a literal put")
                    .encode_to_vec(),
            );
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
}

/// A group's records stripped by the member's namespace where the walk lends them.
#[cfg(all(
    test,
    feature = "routing-namespace",
    feature = "session-multicast",
    feature = "codec-join",
    feature = "codec-push",
    feature = "rx-push",
    feature = "session-unicast",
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
    use wz_codecs_test_support::TestWire as _;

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
            join_rule: GroupJoinRule::Pico,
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
            d.set_namespace(
                crate::keyexpr_prefix::OwnedNonWildKeyExpr::new("myns").expect("a namespace"),
            );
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
            unit.extend(
                crate::push_build::build_push_literal(key, b"v")
                    .expect("a literal put")
                    .encode_to_vec(),
            );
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
    feature = "session-unicast"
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
    use wz_codecs_test_support::TestWire as _;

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
            join_rule: GroupJoinRule::Pico,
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
            d.set_namespace(
                crate::keyexpr_prefix::OwnedNonWildKeyExpr::new("myns").expect("a namespace"),
            );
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
        unit.extend(
            crate::declare_build::build_declare_kexpr(5, "myns/k")
                .expect("an alias")
                .encode_to_vec(),
        );
        unit.extend(
            crate::declare_build::build_declare_subscriber(9, 0, Some("other/s"))
                .expect("a subscription")
                .encode_to_vec(),
        );
        unit.extend(
            crate::push_build::build_push_aliased(5, Some("/a"), b"v")
                .expect("an aliased put")
                .encode_to_vec(),
        );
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
