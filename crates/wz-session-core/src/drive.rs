// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Stage 3 — runtime-agnostic drive-loop dispatch core.
//!
//! `dispatch_link_event` is the synchronous body of
//! `wz-runtime-tokio::poll_and_dispatch_one` lifted out of the AP shell: it
//! takes an already-polled `LinkEvent` (the one `.await` — `driver.poll_event()`
//! — stays in the tokio async wrapper) and drives the engine-free session FSM,
//! returning the typed `DriverLoopOutcome`. Generic over `R: SessionRuntime` /
//! `T: TimeSource` so the lwIP MCU sync loop (Stage 4) dispatches through the
//! same SSOT the tokio loop does.
//!
//! `report_outcome_reassembling` drives the const-generic reassembly pool on a
//! `Fragment` outcome and re-enters `parse_frame_payload` on chain completion;
//! generic over the pool dims + runtime so the AP (32/65536) and MCU (4/4096)
//! profiles share one ingest path. The peer ZID (the §2.3 chain key) is copied
//! out of the session's facts (`inbound_peer_zid`) before the pool is driven,
//! so the pool's machine never runs under the facts' lock.

use sce_rust_runtime::Engine;

use wz_runtime_core::TimeSource;

use crate::driver_loop::DriverLoopOutcome;
use crate::lease::LeaseCheckOutcome;
#[cfg(all(feature = "transport-keepalive", feature = "link-wire-reports"))]
use crate::link::BoxedLinkDriver;
#[cfg(feature = "alloc")]
use crate::link::LinkEvent;
use crate::link::SessionRuntime;
// `InboundParseError` is named only as `::Codec(..)` in the codec-frame `Frame`
// arm (and the reassembly re-parse, which implies codec-frame); the `Err(err)`
// arm passes the value without naming the type.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
use crate::parse_error::InboundParseError;
use crate::session_actions::{SessionActionsBinding, SessionLinkActions, SESSION_HOST_REALIZATION};
use crate::session_fsm_unicast::{SessionFsmUnicastActions, SessionFsmUnicastPolicy};
// `InboundFrame` is named by the `Unknown` match arm; the codec-gated arms
// (`Frame` / `KeepAlive` / `Fragment` / `Init` / `Open` / `Close`) reuse it.
#[cfg(any(
    feature = "alloc",
    all(feature = "codec-frame", feature = "session-slot")
))]
use crate::inbound::InboundFrame;
// admit_frame_payload_in backs the codec-frame `Frame` arm only (the heap profile's:
// the slot profile reads a frame where it lies).
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
use crate::network_message::admit_frame_payload_in;

/// R2965 (open-debt item 847) — [`admit_frame_payload_in`], never inlined, for
/// [`dispatch_unit`]'s callers of it and no one else's. It takes the batch as a
/// [`RxBytes`](crate::link::RxBytes) so the messages it decodes are ranges of
/// it, not copies out of it.
///
/// Decoding a batch builds each message into a local of that message's own size
/// (an `Interest` is 336 bytes, an `Oam` 312, an extension chain 264), and a
/// target whose codegen does not overlay the locals of disjoint arms (ARMv6-M)
/// gives the enclosing function the SUM of them. Inlined into `dispatch_unit`
/// that sum was 1440 bytes of the frame that stays live under the FSM's whole
/// action chain — the deepest call the MCU acceptor makes — although a batch is
/// decoded only on the Frame path, never while an InitAck is being built.
/// Behind this call it is paid only while a batch is decoded.
///
/// A wrapper here rather than `#[inline(never)]` on the decoder itself, because
/// the decoder has other callers and that change was measured on the multicast
/// image: +592 and +668 bytes of text, past the footprint ledger's band, for a
/// stack saving that image does not need. This keeps the out-of-line copy where
/// the deep frame is.
///
/// It is also the participant seam of the mandatory-extension rule for the NETWORK
/// messages and the zenoh bodies they carry. A batch with a message whose chain
/// holds an extension the message does not define, with the M bit set, is refused
/// whole, as a batch that does not decode is; upstream's reader refuses that
/// message (`commons/zenoh-codec/src/common/extension.rs` @
/// `if u.is_mandatory() {`). The decode reads it, so a capture still sees it, and
/// the refusal is made here, in the one function both unicast paths of a whole
/// batch go through; a batch put back together from fragments and a multicast
/// batch are judged by the same [`admit_frame_payload_in`] at their own seams.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
#[inline(never)]
fn parse_frame_payload_out_of_line(
    batch: &crate::link::RxBytes,
) -> Result<alloc::vec::Vec<crate::network_message::NetworkMessage>, InboundParseError> {
    admit_frame_payload_in(batch)
}

/// A Frame's payload ends where its unit does only when nothing follows it. The sender of a
/// batch puts a message of the other reliability behind a second Frame header, and a transport
/// message behind the last record of a Frame (upstream's pipeline closes the open frame and
/// goes on in the same batch), so what follows the last network
/// record can be a transport message, and the record walk, which knows no length for it,
/// absorbs the rest of the payload as one [`NetworkMessage::Unknown`] whose id is a transport
/// id. That rest is the next unit of the batch, not a record of this frame: it is taken off
/// the frame and parked, and the driver reads it before it reaches for the link, as it reads
/// the rest of a batch that began with a handshake message.
///
/// A record with an id that is neither a network id nor a transport id stays an `Unknown`
/// record of the frame, as it was: nothing says where it ends.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
fn park_the_batch_after_the_frame<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    messages: &mut alloc::vec::Vec<crate::network_message::NetworkMessage>,
) {
    use crate::network_message::NetworkMessage;
    let ends_at_a_transport_message = matches!(
        messages.last(),
        Some(NetworkMessage::Unknown { mid, .. }) if crate::network_message::is_transport_mid(*mid)
    );
    if !ends_at_a_transport_message {
        return;
    }
    if let Some(NetworkMessage::Unknown { body, .. }) = messages.pop() {
        actions.park_pending_unit(crate::link::RxBytes::from(body));
    }
}

/// [`park_the_batch_after_the_frame`] for a frame the SN gate refused: its records are read to
/// find where they end and handed to nobody, and what follows them is parked as the next unit
/// of the batch. Upstream drops a refused frame by draining its reader and reads the batch on
/// (`commons/zenoh-codec/src/transport/frame.rs` @
/// `impl<R: BacktrackableReader> Drop for FrameReader<'_, R> {`), so a frame of the other
/// reliability behind a stale one is still delivered. A payload whose records do not decode says
/// nowhere, and nothing is parked.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
fn park_the_batch_after_a_refused_frame<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    payload: &[u8],
) {
    if let Ok(mut messages) = crate::network_message::parse_frame_payload(payload) {
        park_the_batch_after_the_frame(actions, &mut messages);
    }
}
// transport-lowlatency — the lean rx branch reads the leading message id
// (wire_const) and synthesizes an empty ext list (Vec); transport-compression's
// rx un-wrap holds the decompressed batch in a Vec too.
#[cfg(all(
    feature = "alloc",
    any(feature = "transport-lowlatency", feature = "transport-compression")
))]
use alloc::vec::Vec;
#[cfg(feature = "transport-lowlatency")]
use wz_codecs::wire_const;

/// R2371 (`transport-stats`) — charge one frame's worth of NETWORK messages,
/// then hand the batch on untouched.
///
/// Placed on the parse RESULT rather than in the per-MID dispatch below because
/// that is where the whole batch exists at once: a Frame carrying N network
/// messages counts N here and 1 at the wire seam, which is the `n_msgs` /
/// `t_msgs` distinction upstream draws. Both `parse_frame_payload` call sites —
/// the lean lowlatency path and the framed path — route through here, so a frame
/// cannot be counted on one and missed on the other.
///
/// # The alias resolver is EMPTY on this side, on purpose
///
/// Classification needs the literal key expression, and an inbound alias names
/// the PEER's id space — which lives on the face (the forwarder's per-face
/// table), not on this session. So an inbound aliased expression falls to
/// [`crate::stats::StatSpace::User`], the decided default
/// [`crate::network_message::stats_class`] documents. Passing a resolver that
/// answers `None` states that rather than reaching for the wrong table: the
/// session's OWN outbound space would resolve the peer's ids against our
/// declarations, which is not a partial answer but a wrong one.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
fn count_rx_network_messages<R: SessionRuntime, T: TimeSource>(
    _actions: &SessionLinkActions<R, T>,
    messages: alloc::vec::Vec<crate::network_message::NetworkMessage>,
) -> alloc::vec::Vec<crate::network_message::NetworkMessage> {
    #[cfg(feature = "transport-stats")]
    for msg in &messages {
        count_rx_network_message(_actions, msg);
    }
    messages
}

/// [`count_rx_network_messages`] for one message.
#[cfg(all(
    feature = "alloc",
    feature = "codec-frame",
    feature = "transport-stats"
))]
fn count_rx_network_message<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    msg: &crate::network_message::NetworkMessage,
) {
    let class = crate::network_message::stats_class(msg, |_id| None);
    // Matched against the session's `stats/filters` with the same empty resolver, so an
    // aliased key counts under no filter as it counts in the user space.
    let class = actions.stats_keys_of(class, || {
        crate::network_message::stats_keyexpr(msg, |_id| None)
    });
    actions.tx.stats.inc_rx_network(&class);
    // R2825 — the registry: the payload observed, and the message counted
    // on the link that received it, under the message's own band.
    let priority = crate::network_message::network_message_priority(msg);
    let rx = crate::stats_registry::StatsDirection::Rx;
    actions.observe_payload(rx, priority, &class);
    actions.count_network_message(rx, &actions.link.tx, priority, &class);
}

/// [`count_rx_network_message`] for a record the in-place walk lent, by its class read off the
/// record as it was decoded (`network_message::RecordClass`): the same counters, by the same rules,
/// so a record counts the same whichever form it was received in.
#[cfg(all(
    feature = "alloc",
    feature = "codec-frame",
    feature = "transport-stats"
))]
fn count_rx_record<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    record: &crate::network_message::RecordClass<'_>,
) {
    let class = actions.stats_keys_of(record.class, || record.keyexpr());
    actions.tx.stats.inc_rx_network(&class);
    let rx = crate::stats_registry::StatsDirection::Rx;
    actions.observe_payload(rx, record.priority, &class);
    actions.count_network_message(rx, &actions.link.tx, record.priority, &class);
}

/// [`count_rx_network_messages`] for a frame read on the plain-Put lane, whose records are not
/// decoded into owned messages: each is counted as the owned `Push` of the same parts would be,
/// its class by `plain_put_stats_class` and its band by the `ext_qos` rule every reader maps the
/// extension by, so the counters do not depend on which lane read the frame.
#[cfg(all(
    feature = "transport-stats",
    feature = "pubsub-put",
    not(feature = "bounded-heapless")
))]
fn count_rx_plain_puts<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    payload: &[u8],
    puts: &[crate::plain_push::PlainPut],
) {
    let rx = crate::stats_registry::StatsDirection::Rx;
    for put in puts {
        let suffix = put.suffix.and_then(|(start, end)| {
            core::str::from_utf8(payload.get(start as usize..end as usize)?).ok()
        });
        let pl_bytes = put.payload.1.saturating_sub(put.payload.0) as usize;
        let class =
            crate::network_message::plain_put_stats_class(put.id, suffix, pl_bytes, |_id| None);
        let class = actions.stats_keys_of(class, || {
            crate::network_message::stats_keyexpr_of_key(put.id, suffix, &|_id| None)
        });
        actions.tx.stats.inc_rx_network(&class);
        let priority = crate::declare_ext_qos::qos_of_raw(put.qos.map(u64::from)).priority();
        actions.observe_payload(rx, priority, &class);
        actions.count_network_message(rx, &actions.link.tx, priority, &class);
    }
}

/// R2825 — count one received TRANSPORT message, on the JSON counters and on
/// the receiving link's registry cell: one per message decoded out of a unit,
/// as upstream's batch walk counts
/// (`io/zenoh-transport/src/unicast/universal/rx.rs` @ `stats.inc_transport_message(zenoh_stats::Rx, 1);`).
///
/// `resource-snapshot` — the same message is spaced from the one before it on the
/// session's own clock, so the two instruments count the same messages from one seam
/// and cannot disagree about which they are.
/// Either feature alone puts the seam in the build; with both off it is absent.
#[cfg(any(feature = "transport-stats", feature = "resource-snapshot"))]
fn note_rx_transport_message<R: SessionRuntime, T: TimeSource>(actions: &SessionLinkActions<R, T>) {
    #[cfg(feature = "transport-stats")]
    {
        actions.tx.stats.inc_rx_transport_message();
        actions
            .tx
            .record_on_link(&actions.link.tx, |metrics, slot| {
                metrics.inc_transport_message(crate::stats_registry::StatsDirection::Rx, slot, 1)
            });
    }
    // The low 32 bits of the microsecond clock: the meter reads spans modulo 2^32.
    #[cfg(feature = "resource-snapshot")]
    actions
        .rx_intervals
        .observe(actions.clock.now_monotonic_us() as u32);
}

/// The link under a session is gone (`cause` says how): the FSM is told, and
/// the outcome names the cause. What [`dispatch_link_event`] does with a
/// `LinkEvent::Lost`, and what a loop with no allocator does with a link that
/// reports itself lost: such a build has no `LinkEvent` (its `Rx` arm holds an
/// owned frame), and a stream link can still be closed under it.
pub fn dispatch_link_lost<R: SessionRuntime, T: TimeSource>(
    engine: &mut SessionEngine<R, T>,
    cause: crate::link::LostCause,
) -> DriverLoopOutcome {
    engine.process_event(crate::session_fsm_unicast::SessionFsmUnicastEvent::LinkLost);
    DriverLoopOutcome::LinkLost(cause)
}

/// The link under a session is open: the FSM is told, which is what a `LinkEvent::Ready` says.
pub fn dispatch_link_ready<R: SessionRuntime, T: TimeSource>(
    engine: &mut SessionEngine<R, T>,
) -> DriverLoopOutcome {
    engine.process_event(crate::session_fsm_unicast::SessionFsmUnicastEvent::LinkOpened);
    DriverLoopOutcome::AdvancedFsm
}

/// Charge `datagrams` the link under a session let go of before the session read them (a
/// copying receive that found no heap room for the copy) to the session's receive drops. The
/// session never saw them, so nothing else of it moves; a build without `transport-stats` has
/// no counter to charge.
pub fn note_rx_dropped<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    datagrams: usize,
) {
    #[cfg(feature = "transport-stats")]
    actions
        .tx
        .stats
        .inc_rx_drop(crate::stats::StatDrop::Transport, datagrams, 0);
    #[cfg(not(feature = "transport-stats"))]
    let _ = (actions, datagrams);
}

/// Drive one already-polled `LinkEvent` through the inbound chain so the
/// engine-free session FSM advances. The synchronous core of
/// `wz-runtime-tokio::poll_and_dispatch_one` (whose sole `.await` —
/// `driver.poll_event()` — stays in the tokio async wrapper). Generic over the
/// runtime so the lwIP MCU loop dispatches through the same SSOT.
///
/// What is received is stamped at a reading of the session's clock taken at the stamp; a loop
/// that holds the time of its turn hands it to [`dispatch_link_event_at`] instead.
#[cfg(feature = "alloc")]
#[inline]
pub fn dispatch_link_event<R: SessionRuntime, T: TimeSource>(
    event: LinkEvent,
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
) -> DriverLoopOutcome {
    dispatch_link_event_in(event, actions, engine, crate::session_actions::ReadClock)
}

/// [`dispatch_link_event`] at `received_ms`, the reading of the session's clock its caller took
/// when the link returned `event`: the receipt the link is stamped with for every message the
/// unit holds, so the dispatch reads no clock of its own.
#[cfg(feature = "alloc")]
#[inline]
pub fn dispatch_link_event_at<R: SessionRuntime, T: TimeSource>(
    event: LinkEvent,
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
    received_ms: u64,
) -> DriverLoopOutcome {
    dispatch_link_event_in(
        event,
        actions,
        engine,
        crate::session_actions::TurnTime(received_ms),
    )
}

/// The body of [`dispatch_link_event`] and [`dispatch_link_event_at`]: what is received is
/// stamped as `receipt` says.
#[cfg(feature = "alloc")]
fn dispatch_link_event_in<R: SessionRuntime, T: TimeSource, X: crate::session_actions::Receipt>(
    event: LinkEvent,
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
    receipt: X,
) -> DriverLoopOutcome {
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    match event {
        LinkEvent::Ready => {
            engine.process_event(E::LinkOpened);
            DriverLoopOutcome::AdvancedFsm
        }
        LinkEvent::Lost { cause } => dispatch_link_lost(engine, cause),
        LinkEvent::Rx(rx) => {
            // transport-stats — count the RAW link bytes received (the on-the-
            // wire total, BEFORE the optional decompression below), the zenoh
            // rx_bytes parity point. The single inbound chokepoint every link
            // kind funnels through.
            #[cfg(feature = "transport-stats")]
            {
                actions.tx.stats.inc_rx(rx.bytes.len());
                // R2825 — the same bytes on this link's registry cell. The
                // transport-message count is NOT here: a unit carries as many
                // as the peer batched, and `dispatch_unit` counts each.
                let bytes = rx.bytes.len() as u64;
                actions
                    .tx
                    .record_on_link(&actions.link.tx, |metrics, slot| {
                        metrics.inc_bytes(crate::stats_registry::StatsDirection::Rx, slot, bytes)
                    });
            }
            // transport-compression — un-wrap the OUTERMOST wire layer FIRST
            // (zenoh decompresses the batch before any transport-message
            // dispatch). While compression is ACTIVE the datagram is
            // [BatchHeader][payload]; decompress it into `bytes` (which the
            // universal dispatch below then reads). A malformed blob — or one that
            // would expand past the negotiated mtu bound (the decompression-bomb
            // guard) — is a framing error. `compresses_batches` is the SAME
            // predicate the TX wrap uses, so this side un-wraps exactly what the
            // other side wraps: pre-establishment handshake frames pass through
            // verbatim, and so does every frame on a lean lowlatency link, where
            // zenoh's rx does not decompress either (R311y434).
            #[cfg(feature = "transport-compression")]
            let decompressed: Option<Vec<u8>> = if actions.compresses_batches() {
                match crate::compression::decompress_batch(
                    &rx.bytes,
                    actions.negotiated_batch_mtu(),
                ) {
                    Some(b) => Some(b),
                    None => {
                        engine.process_event(E::FramingError);
                        return DriverLoopOutcome::ParseError(
                            crate::parse_error::InboundParseError::CompressionFailed,
                        );
                    }
                }
            } else {
                None
            };
            // The unit, made shareable ONCE, before anything is decoded out of
            // it: a link that lent its buffer hands it up lent and a heap read
            // is moved behind the one `Arc`, so the frame's payload, the
            // messages decoded from it and a remainder parked for the next turn
            // are all ranges of this storage and not copies of it. A
            // decompressed batch is a buffer this function built, which is
            // what `RxBytes::lend` is for.
            #[cfg(feature = "transport-compression")]
            let unit = match decompressed {
                Some(inflated) => crate::link::RxBytes::lend(inflated),
                None => rx.bytes.into_lent(),
            };
            #[cfg(not(feature = "transport-compression"))]
            let unit = rx.bytes.into_lent();
            dispatch_unit(&unit, actions, engine, receipt)
        }
    }
}

/// transport-lowlatency — whether a unit of an established lean session is a
/// bare network message batch, by its leading message id (zenoh lean rx,
/// codec/transport/mod.rs:60-73): KeepAlive and Close are not (their wire form
/// is identical in both modes, top-level transport messages, never
/// Frame-wrapped, and they take the universal decode), nor is an empty unit;
/// any OTHER leading id is a bare NetworkMessage (mids 0x19..=0x1F) with no
/// Frame(sn) wrapper.
///
/// The one rule both lean receive paths classify by: the copying
/// [`dispatch_unit`] and the in-place [`dispatch_datagram`]. Using the
/// message-id constants (not the network-mid range) keeps it feature-robust:
/// `T_MID_KEEP_ALIVE` is ungated, and the `T_MID_CLOSE` arm rides `codec-close`
/// exactly like the `handle_inbound` decode arm it defers to.
#[cfg(feature = "transport-lowlatency")]
fn is_lean_network_unit(bytes: &[u8]) -> bool {
    match bytes.first().map(|h| h & 0x1F) {
        None => false,
        Some(wire_const::T_MID_KEEP_ALIVE) => false,
        #[cfg(feature = "codec-close")]
        Some(wire_const::T_MID_CLOSE) => false,
        Some(_) => true,
    }
}

/// R311y632 (§17) — dispatch ONE framing unit that [`dispatch_link_event`]
/// has already un-wrapped.
///
/// Split out so the REMAINDER of a batch can re-enter WITHOUT being handed to
/// the decompressor a second time: compression wraps the whole unit, so bytes
/// that have already come out of it must not go back in.
/// [`dispatch_pending`] is the other caller.
#[cfg(feature = "alloc")]
fn dispatch_unit<R: SessionRuntime, T: TimeSource, X: crate::session_actions::Receipt>(
    unit: &crate::link::RxBytes,
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
    receipt: X,
) -> DriverLoopOutcome {
    dispatch_unit_in(unit.as_slice(), Some(unit), actions, engine, receipt)
}

/// [`dispatch_unit`] over a unit that is only BORROWED, on a build with no allocator: the bytes
/// of a datagram where the link holds them. It is the one dispatch of a unit that is not a
/// `Frame` for that build ([`dispatch_copied`]), and runs the same code as the copying path, so a
/// handshake is judged the same way whichever way it arrived. Nothing is copied and no residue is
/// parked: the bytes of the unit the message did not consume are reported through `consumed`
/// (the length of the unit on entry, shortened to where the message ended), and the caller reads
/// the rest of the datagram where it lies, as upstream's batch walk does. A build with an
/// allocator reads such a unit by `dispatch_control_in_place`.
///
/// Out of line so its frame, which holds the decoded message, is gone before the
/// caller hands the outcome to `on_event`, which drains the session's replies:
/// inlined into `dispatch_copied`, the message and its decode were part of a
/// 2,432-byte frame that stayed live under the reply's encode (see
/// [`dispatch_unit_in`] for how the decode itself is split).
#[cfg(all(
    feature = "codec-frame",
    feature = "session-slot",
    not(feature = "alloc")
))]
#[inline(never)]
fn dispatch_unit_borrowed<R: SessionRuntime, T: TimeSource>(
    bytes: &[u8],
    consumed: &mut usize,
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
) -> DriverLoopOutcome {
    dispatch_unit_in(
        bytes,
        consumed,
        actions,
        engine,
        crate::session_actions::ReadClock,
    )
}

/// The body of [`dispatch_unit`] and `dispatch_unit_borrowed`: `bytes` is the
/// unit, and `shared` is the same unit as a shareable value when the caller has
/// one; the message read off it is stamped as received as `receipt` says.
///
/// It is three steps, and each one's frame is only as deep as its own work: the
/// decode ([`decode_unit_in`]), the checks over the decoded message
/// ([`decide_unit_in`]), and the engine taking the event the checks decided (an
/// admitted handshake message, or the refusal of one), here. Only the decoded
/// message (720 bytes on the fixed profile) is held across the first two. In one
/// function, the decode's own copies of it (the parse's result, the frame
/// destructured out of it, a 702-byte value) were slots of the frame under the
/// engine's answer to a handshake and under the parser's walk, the deepest paths a
/// session's stack reaches on the fixed-memory client.
///
/// Compiled where one of its two callers is: a build with the slot profile and no
/// `Frame` codec has neither, and this and the reading it does would be code
/// nothing calls.
#[cfg(any(
    feature = "alloc",
    all(feature = "codec-frame", feature = "session-slot")
))]
fn dispatch_unit_in<R: SessionRuntime, T: TimeSource, X: crate::session_actions::Receipt>(
    bytes: &[u8],
    #[cfg(feature = "alloc")] shared: Option<&crate::link::RxBytes>,
    #[cfg(not(feature = "alloc"))] consumed_out: &mut usize,
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
    receipt: X,
) -> DriverLoopOutcome {
    #[cfg(all(feature = "alloc", feature = "transport-lowlatency"))]
    if let Some(outcome) = dispatch_lean_unit(bytes, shared, actions, engine, receipt) {
        return outcome;
    }
    #[cfg(feature = "alloc")]
    let (outcome, decided) = read_unit_in(bytes, shared, actions, engine, receipt);
    #[cfg(not(feature = "alloc"))]
    let (outcome, decided) = read_unit_in(bytes, consumed_out, actions, engine, receipt);
    // The engine takes the event the reading decided here, once the frame of the reading is
    // gone: its answer (the next handshake message, or the Close of a refused one, written and
    // sent) is the deepest path the receive reaches, and the decoded message was a slot under it
    // that nothing read.
    if let Some(event) = decided {
        engine.process_event(event);
    }
    outcome
}

/// The reading half of [`dispatch_unit_in`]: the unit decoded and judged, and the event the
/// judgement decided handed back for the caller to give the engine.
///
/// The one slot the decoded message lives in is here: the decode writes it, the judgement reads
/// it, and neither is handed a copy. Handed on by value, the 720 bytes were a slot in each frame
/// between the parser and here, and the handshake's parse is the deepest path of the stack. Out
/// of line so that the slot is not part of the frame that gives the engine the event. The engine
/// is only read here (its state), never driven: a turn run under this frame would hold the slot
/// beneath the socket send it ends in.
#[cfg(any(
    feature = "alloc",
    all(feature = "codec-frame", feature = "session-slot")
))]
#[inline(never)]
fn read_unit_in<R: SessionRuntime, T: TimeSource, X: crate::session_actions::Receipt>(
    bytes: &[u8],
    #[cfg(feature = "alloc")] shared: Option<&crate::link::RxBytes>,
    #[cfg(not(feature = "alloc"))] consumed_out: &mut usize,
    actions: &SessionLinkActions<R, T>,
    engine: &SessionEngine<R, T>,
    receipt: X,
) -> (
    DriverLoopOutcome,
    Option<crate::session_fsm_unicast::SessionFsmUnicastEvent>,
) {
    let mut frame = InboundFrame::Unknown { mid: 0 };
    #[cfg(feature = "alloc")]
    let parsed = decode_unit_in(bytes, shared, actions, &mut frame, receipt);
    #[cfg(not(feature = "alloc"))]
    let parsed = decode_unit_in(bytes, consumed_out, actions, &mut frame, receipt);
    let mut decided = None;
    let outcome = decide_unit_in(parsed, &mut frame, &mut decided, actions, engine);
    (outcome, decided)
}

/// One transport message decoded off the front of a unit: where it ended (the message itself is
/// in the slot the decode was lent).
#[cfg(any(
    feature = "alloc",
    all(feature = "codec-frame", feature = "session-slot")
))]
type DecodedUnit = Result<usize, crate::parse_error::InboundParseError>;

/// transport-lowlatency — the unit of an established lowlatency session that is
/// a bare network message batch, dispatched as one; `None` for every other unit,
/// which [`dispatch_unit_in`] decodes as a transport message. A batch read whole is
/// a transport message received, stamped as `receipt` says.
#[cfg(all(feature = "alloc", feature = "transport-lowlatency"))]
fn dispatch_lean_unit<R: SessionRuntime, T: TimeSource, X: crate::session_actions::Receipt>(
    bytes: &[u8],
    shared: Option<&crate::link::RxBytes>,
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
    receipt: X,
) -> Option<DriverLoopOutcome> {
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    // transport-lowlatency — lean rx: once this session negotiated
    // lowlatency AND is established, a datagram whose leading message id
    // is neither Close nor KeepAlive is a BARE NetworkMessage with NO
    // Frame(sn) wrapper. zenoh's lowlatency rx dispatches the leading id
    // and routes the default (non-Close/-KeepAlive) arm straight to a
    // NetworkMessage decode (codec/transport/mod.rs:60-73). Decode the
    // payload directly and surface it as a FramePayload, synthesizing
    // reliable=true / sn=0 — the lean wire carries no SN and the
    // per-channel half-window gate (`admit_rx_frame_sn`) does not exist on
    // this path (zenoh's lowlatency transport tracks no SN). Close /
    // KeepAlive (and an empty datagram) fall through to `handle_inbound`:
    // their wire form is identical in both modes (top-level transport
    // messages, never Frame-wrapped). The `is_established` guard keeps the
    // handshake Init / Open frames (which still ride the universal path —
    // lowlatency only selects the transport post-establishment, zenoh
    // manager.rs:611) off this branch.
    if actions.is_lowlatency() && actions.is_established() {
        // Dispatch the leading message id ([`is_lean_network_unit`]).
        if is_lean_network_unit(bytes) {
            // A unit that is only borrowed is made a value of its own here, the
            // one case that needs it (a profile that reads lean units in place
            // never gets here).
            let owned;
            let unit = match shared {
                Some(unit) => unit,
                None => {
                    owned = crate::link::RxBytes::from(bytes.to_vec());
                    &owned
                }
            };
            return Some(match parse_frame_payload_out_of_line(unit) {
                Ok(messages) => {
                    // The lean wire has no transport message around its data, so
                    // the batch is the receipt that keeps the peer's lease, as a
                    // `Frame` is: a peer that sends data may send no KeepAlive.
                    receipt.stamp(actions);
                    // R2825 — a lean datagram is ONE transport message whatever
                    // it carries, which is how upstream's lowlatency rx counts it.
                    #[cfg(any(feature = "transport-stats", feature = "resource-snapshot"))]
                    note_rx_transport_message(actions);
                    DriverLoopOutcome::FramePayload {
                        reliable: true,
                        sn: 0,
                        messages: crate::driver_loop::frame_records(count_rx_network_messages(
                            actions, messages,
                        )),
                        has_ext: false,
                        extensions: Vec::new(),
                        // R311y221 — the lowlatency lean wire carries no Frame
                        // envelope and no ext_qos (zenoh lowlatency tracks no
                        // SN / no per-priority conduit), so the delivered band
                        // is DEFAULT.
                        priority: crate::qos::Priority::DEFAULT,
                    }
                }
                Err(parse_err) => {
                    engine.process_event(E::FramingError);
                    DriverLoopOutcome::ParseError(parse_err)
                }
            });
        }
    }
    None
}

/// [`dispatch_unit_in`]'s decode of the transport message at the front of a unit,
/// with what the link records about it, and the residue: parked for the next turn,
/// or (with no allocator) reported through `consumed_out`. Out of line, so the
/// parser's working copies are gone before the message is judged.
///
/// The unit is read two ways: as bytes, for the leading id and the lengths, and
/// (when there is one) as a shareable value, for every decode and for the
/// remainder it parks. The decodes run over `shared` itself and never over a copy
/// of it, because a range is recognisable as part of `shared` only if it is.
#[cfg(any(
    feature = "alloc",
    all(feature = "codec-frame", feature = "session-slot")
))]
#[inline(never)]
fn decode_unit_in<R: SessionRuntime, T: TimeSource, X: crate::session_actions::Receipt>(
    bytes: &[u8],
    #[cfg(feature = "alloc")] shared: Option<&crate::link::RxBytes>,
    #[cfg(not(feature = "alloc"))] consumed_out: &mut usize,
    actions: &SessionLinkActions<R, T>,
    frame: &mut InboundFrame,
    receipt: X,
) -> DecodedUnit {
    // R311y632 (§17) — THE UNIT IS A BATCH. Take the message at the front and
    // park whatever follows it, so the next drive-loop turn dispatches that
    // instead of the peer's next datagram. `consumed == 0` means the extent is
    // unknown (an unrecognised MID), and the walk must not guess where the next
    // message begins: nothing is parked, and the `Unknown` frame below already
    // projects to `FramingError`, which is what both reference implementations
    // do with a batch they cannot finish reading.
    #[cfg(feature = "alloc")]
    let parsed = match shared {
        Some(unit) => actions.handle_inbound_consuming_in_into(unit, frame, receipt),
        None => actions.handle_inbound_consuming_into(bytes, frame, receipt),
    };
    #[cfg(not(feature = "alloc"))]
    let parsed = actions.handle_inbound_consuming_into(bytes, frame, receipt);
    if let Ok(consumed) = &parsed {
        // R2825 — one transport message decoded off the front of the unit.
        #[cfg(any(feature = "transport-stats", feature = "resource-snapshot"))]
        note_rx_transport_message(actions);
        if *consumed > 0 && *consumed < bytes.len() {
            #[cfg(feature = "alloc")]
            {
                let rest = match shared {
                    Some(unit) => unit.subslice(*consumed..bytes.len()),
                    // A borrowed unit's residue is copied to be kept: the one copy
                    // a batch costs on this path, and a unit holding only the one
                    // message a handshake sends costs none.
                    None => bytes
                        .get(*consumed..)
                        .map(|rest| crate::link::RxBytes::from(rest.to_vec())),
                };
                if let Some(rest) = rest {
                    actions.park_pending_unit(rest);
                }
            }
            // A build with no allocator has nowhere to park a residue: it says where
            // the message ended, and the reader of the datagram goes on from there
            // over the bytes where they lie.
            #[cfg(not(feature = "alloc"))]
            {
                *consumed_out = *consumed;
            }
        }
    }
    parsed
}

/// The decoded message as [`decide_unit_in`]'s last step reads it. A heap profile's `Frame` and
/// `Fragment` hand their payload and chain on to the outcome, so it takes the message out of the
/// slot (leaving an `Unknown`); a profile with no heap has no variant that owns anything to move,
/// and is lent the slot itself, so no second copy of the message is made.
#[cfg(feature = "alloc")]
fn take_decoded(frame: &mut InboundFrame) -> InboundFrame {
    core::mem::replace(frame, InboundFrame::Unknown { mid: 0 })
}

/// See the heap form.
#[cfg(all(
    not(feature = "alloc"),
    feature = "codec-frame",
    feature = "session-slot"
))]
fn take_decoded(frame: &mut InboundFrame) -> &mut InboundFrame {
    frame
}

/// [`dispatch_unit_in`]'s judgement of one decoded transport message: every check
/// a handshake message must pass, and the dispatch of whatever is not a handshake
/// event. The event the engine is to take is handed back in `to_engine`, for the
/// caller to give the engine once this frame and the reading's are gone: a
/// message the checks admit, with [`DriverLoopOutcome::AdvancedFsm`], and the
/// refusal of one that fails them (`framing.error`, `establishment.ext_rejected`,
/// a lost link), with the outcome that names why. The engine is read here, never
/// driven.
#[cfg(any(
    feature = "alloc",
    all(feature = "codec-frame", feature = "session-slot")
))]
#[inline(never)]
// The engine's state is read only by the handshake checks, which a build without the Init body
// has none of.
#[cfg_attr(not(feature = "codec-init-body"), allow(unused_variables))]
fn decide_unit_in<R: SessionRuntime, T: TimeSource>(
    parsed: DecodedUnit,
    frame: &mut InboundFrame,
    to_engine: &mut Option<crate::session_fsm_unicast::SessionFsmUnicastEvent>,
    actions: &SessionLinkActions<R, T>,
    engine: &SessionEngine<R, T>,
) -> DriverLoopOutcome {
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    // The message is read in the slot the caller decoded it into: taking it by value, or a
    // result that held it, would be a slot of this frame the size of the message.
    match parsed {
        Ok(_) => {
            // Made once for the event and the checks: making them reads the zid.
            let facts = frame.control_facts();
            match crate::inbound::control_event(frame.ext_admission(), &facts) {
                Some(event) => decide_admitted(
                    event,
                    &facts,
                    frame.control_chain(),
                    to_engine,
                    actions,
                    engine,
                ),
                None => match take_decoded(frame) {
                    #[cfg(all(feature = "alloc", feature = "codec-frame"))]
                    InboundFrame::Frame {
                        reliable,
                        sn,
                        payload,
                        has_ext,
                        extensions,
                        priority,
                    } => {
                        // R311y215 (SN-safety F5) — a non-DEFAULT ext_qos on
                        // a session that did NOT negotiate QoS is a wire-spec
                        // violation (a peer must not prioritize without a
                        // negotiated `is_qos`). A QoS session accepts every
                        // priority on its own conduit.
                        //
                        // R2927 — and it is LINK-FATAL, as upstream's is, where
                        // wz used to drop the frame and keep the link: see
                        // [`crate::link::LostCause::UnknownPriority`]. Every
                        // build checks, since the priority is decoded in every
                        // build; a build without `transport-qos` negotiates none.
                        //
                        // R311ke — per-channel RX SN gate (pico
                        // `_z_sn_precedes`, unicast/rx.c:108-131): a stale
                        // / duplicate / reordered frame drops before its
                        // payload reaches the application layer. R311y215 —
                        // the gate is per-(priority, reliable) conduit. The
                        // typed outcome lets `report_outcome_reassembling`
                        // clear the channel's in-progress chain (dbuf-clear
                        // parity) and observers count the drop.
                        //
                        // Both gates are [`refuse_frame`], which the in-place
                        // receive path ([`dispatch_datagram`]) runs too.
                        if let Some(refused) =
                            refuse_frame(actions, to_engine, priority, reliable, sn)
                        {
                            // The frame's records are dropped and the batch goes on behind them,
                            // unless the refusal ended the link.
                            if matches!(refused, DriverLoopOutcome::RxSnRejected { .. }) {
                                park_the_batch_after_a_refused_frame(actions, &payload);
                            }
                            return refused;
                        }
                        // The lane of a data stream: a frame every record of which is a plain
                        // Put is reported as where its records lie, and the generic decode
                        // below never runs for it. One record that is anything else sends the
                        // whole frame down the generic path, so this reads what the codec
                        // reads or declines. The network counters count each record as its
                        // owned message (`count_rx_plain_puts`). Not on the fixed backing, whose
                        // bounded keyexpr buffer cannot hold every key a Put names.
                        #[cfg(all(feature = "pubsub-put", not(feature = "bounded-heapless")))]
                        if actions.plain_put_lane_open() {
                            if let Some(puts) = crate::plain_push::read_plain_puts(&payload) {
                                #[cfg(feature = "transport-stats")]
                                count_rx_plain_puts(actions, &payload, &puts);
                                return DriverLoopOutcome::FramePlainPuts {
                                    reliable,
                                    sn,
                                    priority,
                                    payload,
                                    puts,
                                };
                            }
                        }
                        match parse_frame_payload_out_of_line(&payload) {
                            // `payload` is a range of the unit when the unit was
                            // lent, so the messages below are ranges of it too.
                            Ok(mut messages) => {
                                park_the_batch_after_the_frame(actions, &mut messages);
                                DriverLoopOutcome::FramePayload {
                                    reliable,
                                    sn,
                                    messages: crate::driver_loop::frame_records(
                                        count_rx_network_messages(actions, messages),
                                    ),
                                    has_ext,
                                    extensions,
                                    // R311y221 — the true decoded band (already
                                    // in scope from the InboundFrame::Frame
                                    // destructure above; gates the RX conduit at
                                    // `admit_rx_frame_sn`). DEFAULT under non-QoS.
                                    priority,
                                }
                            }
                            Err(parse_err) => {
                                *to_engine = Some(E::FramingError);
                                DriverLoopOutcome::ParseError(parse_err)
                            }
                        }
                    }
                    #[cfg(feature = "codec-keep-alive")]
                    InboundFrame::KeepAlive { .. } => DriverLoopOutcome::SideEffectOnly,
                    // R311im — surface the decoded fragment to the drive
                    // loop, which owns the stateful ReassemblyDispatcher +
                    // clock. This pure helper cannot reassemble (no slot
                    // pool, no `now_ms`), so it hands the fragment up.
                    #[cfg(all(feature = "alloc", feature = "reassembly"))]
                    InboundFrame::Fragment {
                        reliable,
                        sn,
                        more,
                        payload,
                        has_ext,
                        extensions,
                        priority,
                        markers,
                    } => {
                        // R311y215 (SN-safety F5) / R2927 — as with Frame, a
                        // prioritized fragment on a non-QoS session is link-fatal
                        // (upstream's fragment arm bails the same way).
                        if !actions.negotiated_qos() && priority != crate::qos::Priority::DEFAULT {
                            *to_engine = Some(E::LinkLost);
                            return DriverLoopOutcome::LinkLost(
                                crate::link::LostCause::UnknownPriority,
                            );
                        }
                        // R311ke — fragments ride the same per-(priority,
                        // reliable) conduit SN counter as frames (pico gates
                        // them through the same `_z_sn_precedes`,
                        // rx.c:160-176), so the gate must see them too or a
                        // frame following a fragment chain would compare
                        // against a stale baseline. The chain-level
                        // ring-consecutive check stays in the
                        // ReassemblyDispatcher (a forward GAP passes here
                        // and aborts there, exactly pico's two-stage check),
                        // unless the `reliable-gap-reconnect` policy ends the
                        // link on it (`refuse_by_sn`).
                        if let Some(refused) =
                            refuse_by_sn(actions, to_engine, priority, reliable, sn)
                        {
                            return refused;
                        }
                        DriverLoopOutcome::Fragment {
                            reliable,
                            sn,
                            more,
                            payload,
                            has_ext,
                            extensions,
                            priority,
                            markers,
                        }
                    }
                    // A build with no accepting role has no event for a peer's InitSyn or
                    // OpenSyn: it does not negotiate with the peer, and drops the frame silently,
                    // as it drops any frame the admission refuses (no Close frame:
                    // anti-amplification).
                    #[cfg(all(
                        feature = "codec-init-body",
                        not(feature = "session-unicast-accept")
                    ))]
                    InboundFrame::Init { is_ack: false, .. } => DriverLoopOutcome::SideEffectOnly,
                    #[cfg(all(
                        feature = "codec-open-body",
                        not(feature = "session-unicast-accept")
                    ))]
                    InboundFrame::Open { is_ack: false, .. } => DriverLoopOutcome::SideEffectOnly,
                    // Every other message `inbound::control_event` projects to an event (a
                    // handshake message, a Close, a JOIN, transport OAM, a network envelope, an
                    // unknown id), so the arm above took it; one it did not is judged as the
                    // framing error it projects to.
                    _ => decide_admitted(
                        E::FramingError,
                        &frame.control_facts(),
                        frame.control_chain(),
                        to_engine,
                        actions,
                        engine,
                    ),
                },
            }
        }
        Err(err) => {
            *to_engine = Some(E::FramingError);
            DriverLoopOutcome::ParseError(err)
        }
    }
}
/// The checks a transport message that maps to an event of the session's machine passes before
/// the engine takes it: a handshake message out of its step, the admission of an accepted
/// handshake, the merges and refusals of its extensions, the node's say on the link. Shared by
/// [`decide_unit_in`] and the in-place reader of a unit that is not a `Frame`
/// (`read_control_in_place`), so a handshake is judged the same way whichever read it. The
/// message's facts are of one type whichever read gave them; `chain` is the extension chain
/// beside them, an Init's or an Open's and empty for any other message, in the form the caller
/// read it. The event the engine is to take is handed back in `to_engine`; the engine is read
/// here, never driven. Inlined into each caller, so the frame each had before holds what it held.
#[cfg(any(
    feature = "alloc",
    all(feature = "codec-frame", feature = "session-slot")
))]
#[inline(always)]
// The engine's state is read only by the handshake checks, which a build without the Init body
// has none of.
#[cfg_attr(not(feature = "codec-init-body"), allow(unused_variables))]
fn decide_admitted<R: SessionRuntime, T: TimeSource, C: crate::inbound::ExtChainRead>(
    event: crate::session_fsm_unicast::SessionFsmUnicastEvent,
    facts: &crate::inbound::ControlFacts<'_>,
    chain: C,
    to_engine: &mut Option<crate::session_fsm_unicast::SessionFsmUnicastEvent>,
    actions: &SessionLinkActions<R, T>,
    engine: &SessionEngine<R, T>,
) -> DriverLoopOutcome {
    // Every event this function hands the engine is a handshake's, an accepting side's or an
    // establishment extension's refusal (the auth and multilink stages, which name it even where no
    // handshake body is built); a build with none of these names none.
    #[cfg(any(
        feature = "codec-init-body",
        feature = "codec-open-body",
        feature = "session-unicast-accept",
        feature = "session-extauth",
        feature = "transport-multilink"
    ))]
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    // A handshake message out of its step is judged first, before any admission,
    // check or merge below can take anything from it.
    #[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
    if let Some(message) = facts.handshake_message() {
        if let Some(outcome) = judge_handshake_step(message, to_engine, actions, engine) {
            return outcome;
        }
    }
    // The peer's chain is read once for every reader below: its patch level and its region
    // identity off an Init as one walk answers them (some for every Init; a chain read where it
    // lies answers what the walk of its read found), and, for the readers of a slice of owned
    // entries that the extensions a build with an allocator negotiates take, the chain made owned
    // once.
    #[cfg(feature = "codec-init-body")]
    let (peer_patch, peer_region) = match facts {
        crate::inbound::ControlFacts::Init(_) => {
            let (patch, region) = chain.patch_and_region();
            (Some(patch), Some(region))
        }
        _ => (None, None),
    };
    #[cfg(any(
        all(
            feature = "codec-init-body",
            any(
                feature = "transport-lowlatency",
                feature = "transport-qos",
                feature = "session-extqos",
                feature = "session-extcompression",
                feature = "session-extshm",
                feature = "session-extauth",
                feature = "transport-multilink"
            )
        ),
        all(
            feature = "codec-open-body",
            any(
                feature = "session-extshm",
                feature = "session-extauth",
                feature = "transport-multilink"
            )
        )
    ))]
    let owned_chain = chain.held();
    #[cfg(any(
        all(
            feature = "codec-init-body",
            any(
                feature = "transport-lowlatency",
                feature = "transport-qos",
                feature = "session-extqos",
                feature = "session-extcompression",
                feature = "session-extshm",
                feature = "session-extauth",
                feature = "transport-multilink"
            )
        ),
        all(
            feature = "codec-open-body",
            any(
                feature = "session-extshm",
                feature = "session-extauth",
                feature = "transport-multilink"
            )
        )
    ))]
    let held: &[crate::transport_profile::ExtEntryOwned] = &owned_chain;
    // R311kc — initiator InitAck params validation (zenoh-pico
    // unicast/transport.c:123-140): an InitAck whose size
    // parameters exceed our InitSyn advertisement REJECTS the
    // session (the batch size only under the pico rule the ABI
    // states, `WiderInitAckBatch::Refuse`; zenoh adopts the
    // smaller batch) — `framing.error` drives Closing with
    // `CloseReason::Invalid` (wire Close(INVALID)) and the
    // typed outcome surfaces the reason to the open loop.
    // Unlike the silent-drop admissions below, the reject must
    // advance the FSM: hanging until the handshake timeout
    // would mislabel a non-conforming peer as a silent one.
    // `handle_inbound` already captured the (rejected) caps
    // into `inbound_peer_init_caps`; inert — the session is
    // torn down before any mint reads them.
    //
    // R311kj review fix — scoped to `SentInitSyn`, the ONE
    // Initiator state that awaits the InitAck (pico validates
    // exactly there in its open sequence). The R311kc
    // `!is_established()` scope was role-blind: a bogus
    // enlarging InitAck aimed at an ACCEPTOR mid-handshake
    // tore the session down where pico (and pre-R311kc wz)
    // lets the FSM ignore the no-transition event. Outside
    // SentInitSyn the frame now falls through to the FSM,
    // which ignores it (pico drops it).
    //
    // R311y817 — the PATCH extension is the FOURTH member of
    // that same pico rule block and was the one wz did not
    // enforce, because it rides the ext chain and
    // `init_ack_caps_acceptable` reads only the body. pico
    // checks it immediately after the three sizes
    // (`transport.c:141-149`, under Z_FEATURE_FRAGMENTATION)
    // and lets the same `ret` abort before the OpenSyn;
    // zenoh `bail!`s the equivalent out of
    // `PatchFsm::recv_init_ack`. Ordered after the size
    // check for the same reason pico orders it there, and
    // BEFORE the `negotiate_patch_against_peer` min() below,
    // which must never see a level the session is refusing
    // (zenoh's `state.patch = other_ext` likewise sits after
    // its bail).
    #[cfg(feature = "codec-init-body")]
    if let crate::inbound::ControlFacts::Init(crate::inbound::InitFacts {
        is_ack: true, s, ..
    }) = facts
    {
        use crate::session_fsm_unicast::SessionFsmUnicastState as S;
        if engine.get_current_state() == S::SentInitSyn {
            if !actions.init_ack_caps_acceptable(s.map(|s| s.sn_res), s.map(|s| s.batch_size)) {
                *to_engine = Some(E::FramingError);
                return DriverLoopOutcome::InitAckCapsRejected;
            }
            // R311y823 — the PATCH reject leaves through
            // `establishment.ext_rejected`, not `framing.error`,
            // because the reason byte differs on the wire. zenoh
            // reserves INVALID for the two BODY resolutions
            // checked immediately above (`open.rs:288,304`; it
            // adopts a larger batch rather than refusing it) and
            // closes GENERIC for every EXTENSION handler failure
            // (`open.rs:321-364`) -- and `link.close` puts that
            // byte in a Close the peer reads
            // (`unicast/link.rs:103-114`). The patch is an
            // extension, so it takes the extension's reason even
            // though it is the fourth member of pico's rule block.
            if !actions.init_ack_patch_acceptable(peer_patch.unwrap_or_default()) {
                *to_engine = Some(E::EstablishmentExtRejected);
                return DriverLoopOutcome::InitAckPatchRejected;
            }
        }
    }
    // R311il — §2.7 dispatcher admission pre-classify. The
    // accept-side caps (half-open + token bucket on
    // init_syn; cookie HMAC on open_syn) depend on HOST
    // state, not on the triggering frame's wire payload, so
    // the engine-free FSM carries no `cond=` for them — the
    // dispatcher evaluates admission and injects the event
    // only when it passes. Denial drops silently: no Close
    // frame, no FSM advance (anti-amplification per the §2.7
    // trust-class matrix). Engine-free successor of the
    // retired Lua `cond="cookie_valid()"` transition guard.
    let admit = match event {
        // A build with no accept side has neither event (the session machine states
        // that gate), no cookie to verify and no handshake to admit: a peer's InitSyn
        // or OpenSyn maps to no event there, and `None` below drops it. Naming
        // `cookie_valid` only under the accept feature is also what leaves the cookie
        // decoder and its HMAC out of an initiator-only image.
        #[cfg(feature = "session-unicast-accept")]
        E::InitSynReceived => actions.half_open_cap_available() && actions.accept_rate_token(),
        #[cfg(feature = "session-unicast-accept")]
        E::OpenSynReceived => actions.cookie_valid(),
        // R2782 — the initiator's twin, an OpenAck admitted only while one is awaited, is
        // judged below with the rest of what the OpenAck takes, in one hold of the facts.
        _ => true,
    };
    if !admit {
        return DriverLoopOutcome::SideEffectOnly;
    }
    // An InitSyn of another protocol version is refused before any
    // of its fields is negotiated, as upstream refuses it before
    // reading the resolution (`DriverLoopOutcome::InitSynVersionRejected`).
    // After the admission gate, so an InitSyn over the half-open
    // cap or the rate limit is still dropped silently rather than
    // answered with a Close: the anti-amplification rule outranks
    // the courtesy of saying why. Scoped to the state that awaits
    // an InitSyn, as the InitAck checks above are scoped to the one
    // that awaits an InitAck.
    #[cfg(all(feature = "codec-init-body", feature = "session-unicast-accept"))]
    if let crate::inbound::ControlFacts::Init(crate::inbound::InitFacts {
        is_ack: false,
        version,
        ..
    }) = facts
    {
        use crate::session_fsm_unicast::SessionFsmUnicastState as S;
        if engine.get_current_state() == S::AwaitingInitSyn
            && *version != wz_codecs::wire_const::PROTOCOL_VERSION
        {
            *to_engine = Some(E::FramingError);
            return DriverLoopOutcome::InitSynVersionRejected { version: *version };
        }
    }
    // R2772 — REBUILD the acceptor's negotiated state from the
    // cookie the peer just echoed. This is the half that makes the
    // cookie a CARRIER: R2769 gave it the state and taught the
    // guard to decode it, and the guard then threw the decoded
    // copy away because a predicate must not have side effects.
    //
    // ⛔ IT BELONGS HERE AND NOT IN `cookie_valid`, which is the
    // admission predicate the match above calls BEFORE the event
    // is injected. Upstream splits it the same way, both halves in
    // the HANDLER rather than in a check:
    // `io/zenoh-transport/src/unicast/establishment/accept.rs` @
    // `// Rebuild the state from the cookie`, and the nonce
    // compare a few lines above it in the same function.
    // Installing state from a guard would put
    // a write inside a question.
    //
    // Placed with the other post-admission merges below, and
    // BEFORE them deliberately: those merge a peer's OFFER off an
    // Init frame, while this restores an OUTCOME already
    // negotiated in this handshake. A restore that ran after a
    // merge would be overwriting the newer answer with the older.
    //
    // R2782 — and everything else an admitted OpenSyn does, in
    // one call and upstream's order: the restore, spending the
    // nonce that admitted it, then the RX SN seed and the peer
    // lease on the rebuilt state. The seed and the lease used to
    // run at PARSE time, on any OpenSyn -- before the caps they
    // read were back (they ride the cookie's head now), and on
    // frames never admitted; and an unspent nonce let a replay of
    // this very OpenSyn be admitted again after `Established`.
    // R2858 — the peer's `0x7` REMOTE-BOUND, off either Open, and a
    // present-but-invalid one REFUSED. Upstream reads it while
    // building each Open's receive output, `?`-ing a bad value out
    // with GENERIC (`io/zenoh-transport/src/unicast/establishment/accept.rs`
    // @ `other_bound: match open_syn.ext_remote_bound {`), so it is
    // an extension failure and leaves through `ext_rejected` like
    // the region name below. Placed BEFORE the admissions so a
    // refused Open seeds no SN and adopts no lease.
    //
    // An OpenAck is admitted, its bound refused or taken and the rest of it taken in one hold of
    // the facts (`admit_open_ack`); it is dropped silently, as any frame not admitted is, when
    // none is awaited (R2782: a replay after `Established` was measured to reset the RX
    // baseline).
    //
    // A build without `handshake-regions` reads no bound off either Open: the chain answers none,
    // so an OpenSyn has nothing to refuse and an OpenAck takes none.
    #[cfg(all(
        feature = "codec-open-body",
        feature = "session-unicast-accept",
        feature = "handshake-regions"
    ))]
    if let crate::inbound::ControlFacts::Open(crate::inbound::OpenFacts { is_ack: false, .. }) =
        facts
    {
        if !actions.admit_read_peer_remote_bound(chain.remote_bound()) {
            *to_engine = Some(E::EstablishmentExtRejected);
            return DriverLoopOutcome::OpenRemoteBoundRejected;
        }
    }
    #[cfg(feature = "codec-open-body")]
    if let crate::inbound::ControlFacts::Open(crate::inbound::OpenFacts {
        is_ack: true,
        lease,
        initial_sn,
        ..
    }) = facts
    {
        use crate::session_actions::OpenAckAdmission as A;
        match actions.admit_open_ack(*lease, *initial_sn, chain.remote_bound()) {
            A::Taken => {}
            A::NotAwaited => return DriverLoopOutcome::SideEffectOnly,
            A::BoundRefused => {
                *to_engine = Some(E::EstablishmentExtRejected);
                return DriverLoopOutcome::OpenRemoteBoundRejected;
            }
        }
    }
    // A build without the accepting role reaches this function with no OpenSyn: the frame
    // maps to no event there (`inbound::control_event`). Gated by the role, so the compiler
    // need not keep an arm it cannot prove unreachable from `facts` alone.
    #[cfg(all(feature = "codec-open-body", feature = "session-unicast-accept"))]
    if let crate::inbound::ControlFacts::Open(crate::inbound::OpenFacts {
        is_ack: false,
        lease,
        initial_sn,
        ..
    }) = facts
    {
        actions.admit_open_syn(*lease, *initial_sn);
    }
    // R311y578 — take the `min(local, peer)` protocol PATCH
    // level off every admitted Init frame (zenoh-pico
    // `transport.c:237-241` runs the same cap on both sides).
    // wz has emitted its own patch ext since R121f1 and never
    // read the peer's; the negotiated level is the sole gate
    // on the Fragment chain-boundary markers, so a session
    // that never took it can only ever leave them off.
    // R2539 — admit the peer's `0x8` REGION-NAME identity off
    // every admitted Init, and REFUSE a present-but-malformed
    // one. Upstream validates on receipt in both roles
    // (`io/zenoh-transport/src/unicast/establishment/ext/region_name.rs`
    // @ `fn recv_init_syn`,
    // @ `fn recv_init_ack`, each `ext.map(ext_to_name)
    // .transpose()?`), so an empty, over-long or non-UTF-8 value
    // propagates an error out of the FSM rather than reading as
    // "no region". It is an EXTENSION failure, so it leaves
    // through `establishment.ext_rejected` (GENERIC) like the
    // patch above rather than `framing.error` (INVALID).
    //
    // Placed before the patch `min()` for the same reason that
    // one sits after its own reject: a refused Init must not have
    // its other extensions merged into the session first.
    #[cfg(feature = "codec-init-body")]
    if let (Some(region), Some(patch)) = (peer_region, peer_patch) {
        if !actions.admit_init_region_and_patch(region, patch) {
            *to_engine = Some(E::EstablishmentExtRejected);
            return DriverLoopOutcome::InitRegionRejected;
        }
    }
    // transport-lowlatency — AND the peer's lowlatency offer into
    // the session capability on every admitted Init frame (zenoh
    // `is_lowlatency &= other_ext.is_some()`, both the acceptor's
    // recv_init_syn and the initiator's recv_init_ack). Runs
    // BEFORE the engine is given the event, so the acceptor's merge
    // lands before the InitSyn transition fires its InitAck send
    // (which reflects the ext only if the merged flag still
    // holds). Acceptor sees InitSyn (is_ack=false), initiator sees
    // InitAck (is_ack=true) — both are negotiation points, so the
    // arm matches any Init frame.
    #[cfg(all(feature = "transport-lowlatency", feature = "codec-init-body"))]
    if let crate::inbound::ControlFacts::Init(_) = facts {
        actions
            .negotiate_lowlatency_against_peer(crate::extlowlatency::peer_offered_lowlatency(held));
    }
    // transport-qos — the same `&=` merge for the Z_EXT_QOS
    // offer on every admitted Init frame (zenoh "both sides
    // QoS or NoQoS", both recv_init_syn and recv_init_ack),
    // BEFORE the InitAck reflect. `peer_offered_qos` accepts
    // the unit OR the z64 QoSLink form at id 0x1, and reads a
    // QoSLink by its body: a body of 0 is NoQoS, as upstream
    // reads it.
    #[cfg(all(feature = "transport-qos", feature = "codec-init-body"))]
    if let crate::inbound::ControlFacts::Init(_) = facts {
        actions.negotiate_qos_against_peer(crate::extqos::peer_offered_qos(held));
    }
    // session-extqos — the z64 `QoSLink` half: merge the
    // peer's priority band / reliability into ours under
    // the DIRECTIONAL containment (acceptor on InitSyn
    // demands a subset, initiator on InitAck demands a
    // superset). Runs right after the `&=` above, so the
    // acceptor's InitAck reflects the MERGED band. A refusal
    // is a handshake abort upstream (zenoh `?`s the
    // `zerror!` out of the establishment FSM), so wz injects
    // `FramingError` — the `InitAckCapsRejected` pattern —
    // instead of degrading to a band neither side agreed to.
    #[cfg(all(feature = "session-extqos", feature = "codec-init-body"))]
    if let crate::inbound::ControlFacts::Init(crate::inbound::InitFacts { is_ack, .. }) = facts {
        if let Err(err) = actions.negotiate_qos_link_against_peer(*is_ack, held) {
            *to_engine = Some(E::EstablishmentExtRejected);
            return DriverLoopOutcome::QosLinkRejected(err);
        }
    }
    // session-extcompression — the same `&=` merge for the
    // Z_EXT_COMPRESSION offer on every admitted Init frame
    // (zenoh `is_compression &= other_ext.is_some()`, both
    // recv_init_syn and recv_init_ack), BEFORE the InitAck
    // send reflects it.
    #[cfg(all(feature = "session-extcompression", feature = "codec-init-body"))]
    if let crate::inbound::ControlFacts::Init(_) = facts {
        actions.negotiate_compression_against_peer(
            crate::extcompression::peer_offered_compression(held),
        );
    }
    // session-extshm — the same `&=` merge for the SHM
    // capability (the scoped unit-ext negotiation) on every
    // admitted Init frame, BEFORE the InitAck reflect.
    #[cfg(all(feature = "session-extshm", feature = "codec-init-body"))]
    if let crate::inbound::ControlFacts::Init(_) = facts {
        actions.negotiate_shm_against_peer(actions.shm_peer_offered(held));
    }
    // session-extshm (R311y507) — the CHALLENGE-RESPONSE,
    // which supersedes the capability `&=` above whenever an
    // authenticator is installed. Init phase: the ACCEPTOR
    // maps the initiator's segment on InitSyn (before its
    // InitAck echoes the challenge back); the INITIATOR
    // validates that echo against its own challenge on
    // InitAck and maps the acceptor's segment.
    //
    // Neither Init step can ABORT: zenoh 1.10.x ignores an
    // InitSyn body that does not decode (the 1.5.0 `bail!` is
    // gone), and the initiator's mirror degrades to "no SHM".
    // A malformed challenge answered by silence costs the peer
    // shared memory and nothing else.
    #[cfg(all(feature = "session-extshm", feature = "codec-init-body"))]
    if let crate::inbound::ControlFacts::Init(crate::inbound::InitFacts { is_ack, .. }) = facts {
        if *is_ack {
            actions.shm_recv_init_ack(held);
        } else {
            actions.shm_recv_init_syn(held);
        }
    }
    // session-extshm (R311y507) — the Open phase, where BOTH
    // roles finally decide `is_shm`: the acceptor on the
    // initiator's echo (OpenSyn), the initiator on the
    // acceptor's OpenAck. A peer that offered SHM but never
    // proved it can map our memory lands on `is_shm = false`
    // here rather than at the capability merge — which is the
    // whole difference between a capability flag and a proof.
    //
    // From the moment a peer has COMMITTED to shared memory in
    // an Open message, zenoh 1.10.2 refuses the link rather
    // than run with shared memory on one side only: the
    // establishment fails, as for a rejected InitSyn challenge.
    #[cfg(all(feature = "session-extshm", feature = "codec-open-body"))]
    if let crate::inbound::ControlFacts::Open(crate::inbound::OpenFacts { is_ack, .. }) = facts {
        let refused = if *is_ack {
            actions.shm_recv_open_ack(held)
        } else {
            actions.shm_recv_open_syn(held)
        };
        if refused.is_err() {
            *to_engine = Some(E::EstablishmentExtRejected);
            return DriverLoopOutcome::ShmChallengeRejected;
        }
    }
    // R3b — feed the admitted handshake frame's ext chain into
    // the matching Z_EXT_AUTH demux stage BEFORE advancing the
    // FSM, so a usrpwd reject tears the session down instead of
    // emitting the next handshake message. zenoh runs auth recv
    // inside the establishment FSM transition; this is the
    // engine-free analogue, placed right where the per-event
    // admission already gates (an unadmitted frame returned
    // above and is never auth-checked). An empty dispatch admits
    // every stage (zenoh `Auth::default()`). The InitSyn/OpenSyn
    // (accept) and InitAck/OpenAck (initiator) demux stages each
    // pair an event with its frame variant.
    #[cfg(feature = "session-extauth")]
    {
        let auth: Option<Result<(), crate::auth_dispatch::AuthError>> = match facts {
            #[cfg(feature = "codec-init-body")]
            crate::inbound::ControlFacts::Init(crate::inbound::InitFacts {
                is_ack: false, ..
            }) => Some(actions.with_auth(|d| d.accept_recv_init_syn(held))),
            #[cfg(feature = "codec-init-body")]
            crate::inbound::ControlFacts::Init(crate::inbound::InitFacts {
                is_ack: true, ..
            }) => Some(actions.with_auth(|d| d.open_recv_init_ack(held))),
            #[cfg(feature = "codec-open-body")]
            crate::inbound::ControlFacts::Open(crate::inbound::OpenFacts {
                is_ack: false, ..
            }) => Some(
                // R2566 — the accept stage's OUTPUT is an identity,
                // and this is the seam that lands it. Assigned
                // unconditionally (including `None`) so a
                // re-handshake that authenticates nobody clears the
                // previous principal instead of leaving it readable.
                actions
                    .with_auth(|d| d.accept_recv_open_syn(held))
                    .map(|id| actions.set_peer_auth_id(id)),
            ),
            #[cfg(feature = "codec-open-body")]
            crate::inbound::ControlFacts::Open(crate::inbound::OpenFacts {
                is_ack: true, ..
            }) => Some(actions.with_auth(|d| d.open_recv_open_ack(held))),
            _ => None,
        };
        if let Some(Err(e)) = auth {
            *to_engine = Some(E::EstablishmentExtRejected);
            return DriverLoopOutcome::AuthRejected(e);
        }
    }
    // R311y205 (transport-multilink IMPL-2b-ii) — feed the
    // admitted handshake frame's ext chain into the matching
    // 0x4 Z_EXT_MULTILINK demux stage, BESIDE the auth demux
    // above (the 0x4 ext is UN-wrapped, not muxed through
    // auth). `with_multilink` is `None` when no dispatch is
    // installed (max_links=1) — the peer's 0x4 ext, if any, is
    // then ignored. A challenge failure rejects the session
    // exactly like an auth reject; a success latches the peer's
    // captured ephemeral pubkey (the join gate's identity key).
    #[cfg(feature = "transport-multilink")]
    {
        let ml: Option<Result<(), crate::auth_dispatch::AuthError>> = match facts {
            #[cfg(feature = "codec-init-body")]
            crate::inbound::ControlFacts::Init(crate::inbound::InitFacts {
                is_ack: false, ..
            }) => actions.with_multilink(|d| d.accept_recv_init_syn(held)),
            #[cfg(feature = "codec-init-body")]
            crate::inbound::ControlFacts::Init(crate::inbound::InitFacts {
                is_ack: true, ..
            }) => actions.with_multilink(|d| d.open_recv_init_ack(held)),
            #[cfg(feature = "codec-open-body")]
            crate::inbound::ControlFacts::Open(crate::inbound::OpenFacts {
                is_ack: false, ..
            }) => actions.with_multilink(|d| d.accept_recv_open_syn(held)),
            #[cfg(feature = "codec-open-body")]
            crate::inbound::ControlFacts::Open(crate::inbound::OpenFacts {
                is_ack: true, ..
            }) => actions.with_multilink(|d| d.open_recv_open_ack(held)),
            _ => None,
        };
        if let Some(Err(e)) = ml {
            *to_engine = Some(E::EstablishmentExtRejected);
            return DriverLoopOutcome::AuthRejected(e);
        }
        // Latch the peer's captured ephemeral pubkey (no-op
        // when no dispatch / no key captured yet).
        actions.capture_multilink_pubkey();
    }
    // Decision D4 — a dial made for a node closes on an InitAck
    // from another one. Upstream's order: after the InitAck and
    // every extension handler are taken, before the OpenSyn is
    // built, with the INVALID reason, which `framing.error`
    // closes on:
    // `io/zenoh-transport/src/unicast/establishment/open.rs` @
    // `// Check if the expected_zid matches the peer's ZID`
    #[cfg(feature = "codec-init-body")]
    if let crate::inbound::ControlFacts::Init(crate::inbound::InitFacts {
        is_ack: true, zid, ..
    }) = facts
    {
        use crate::session_fsm_unicast::SessionFsmUnicastState as S;
        if engine.get_current_state() == S::SentInitSyn
            && !actions.init_ack_zid_acceptable(zid.as_deref().unwrap_or_default())
        {
            *to_engine = Some(E::FramingError);
            return DriverLoopOutcome::InitAckPeerMismatch;
        }
    }
    // The node's say on the link, asked while it is still being established
    // ([`crate::link_admission::LinkAdmission`]). Upstream decides a second link to a
    // held node here and not after the handshake: the acceptor before its OpenAck is
    // sent, the initiator before its OpenSyn and again before it takes the OpenAck
    // (`io/zenoh-transport/src/unicast/manager.rs` @ `init_transport_unicast`). A link
    // refused here has said nothing the application could see, whichever end
    // declared first, which is the whole of the difference from closing the
    // loser after both ends have admitted it. After the checks that name the peer,
    // for the zid they have established, and before the event: a refusal leaves
    // the FSM where it was, the link closed with `MaxLinks`, and the open ends.
    // A link the node had no room for is not a second link: it closes as upstream
    // closes a transport past `max_sessions`, INVALID (`framing.error`)
    // (`io/zenoh-transport/src/unicast/manager.rs` @ `max_sessions`), and the open
    // fails, so neither end reads a full node as one that holds the other.
    // A build without `link-admission` installs no lease and asks nothing: each link that ends
    // its handshake is a face of its own, as each link zenoh-pico's peer accepts or dials is a
    // peer of its own.
    #[cfg(all(
        feature = "link-admission",
        target_has_atomic = "ptr",
        any(feature = "codec-init-body", feature = "codec-open-body")
    ))]
    {
        let admitted = match facts {
            #[cfg(feature = "codec-init-body")]
            crate::inbound::ControlFacts::Init(crate::inbound::InitFacts {
                is_ack: true,
                zid,
                ..
            }) if engine.get_current_state()
                == crate::session_fsm_unicast::SessionFsmUnicastState::SentInitSyn =>
            {
                actions.link_admitted(zid.as_ref())
            }
            #[cfg(all(feature = "codec-open-body", feature = "session-unicast-accept"))]
            crate::inbound::ControlFacts::Open(crate::inbound::OpenFacts {
                is_ack: false, ..
            }) if engine.get_current_state()
                == crate::session_fsm_unicast::SessionFsmUnicastState::SentInitAck =>
            {
                // The zid is the one the InitSyn named. It is read by the
                // method, not here with `peer_zid()`: that copies it into a
                // `Vec`, one allocation per accepted handshake of every
                // build with a heap, guarded or not.
                actions.link_admitted_for_remote()
            }
            #[cfg(feature = "codec-open-body")]
            crate::inbound::ControlFacts::Open(crate::inbound::OpenFacts {
                is_ack: true, ..
            }) => actions.link_confirmed(),
            _ => true,
        };
        if !admitted {
            if !actions.link_has_row() {
                *to_engine = Some(crate::session_fsm_unicast::SessionFsmUnicastEvent::FramingError);
                return DriverLoopOutcome::LinkNoRoom;
            }
            actions.refuse_link();
            return DriverLoopOutcome::LinkRefused;
        }
    }
    // Item 751 — decide the bound this node announces for the peer
    // on the Open the event below sends: the initiator's OpenSyn on
    // the InitAck it is waiting for, the acceptor's OpenAck on the
    // OpenSyn it just rebuilt from the cookie. Last, so every fact the
    // decision reads (the peer's zid, role and region name) is the
    // admitted one, and before the event, because upstream fails the
    // handshake on an error here instead of sending its Open. A build
    // without `handshake-regions` decides none and so announces none, as
    // zenoh-pico's Open carries none.
    #[cfg(all(
        feature = "codec-init-body",
        feature = "codec-open-body",
        feature = "handshake-regions"
    ))]
    {
        use crate::session_fsm_unicast::SessionFsmUnicastState as S;
        let sends_an_open = match facts {
            crate::inbound::ControlFacts::Init(crate::inbound::InitFacts {
                is_ack: true, ..
            }) => engine.get_current_state() == S::SentInitSyn,
            // The acceptor's Open, which only a build with the accepting role is handed here.
            #[cfg(feature = "session-unicast-accept")]
            crate::inbound::ControlFacts::Open(crate::inbound::OpenFacts {
                is_ack: false, ..
            }) => true,
            _ => false,
        };
        if sends_an_open {
            if let Err(why) = actions.decide_local_remote_bound() {
                *to_engine = Some(E::EstablishmentExtRejected);
                return DriverLoopOutcome::OpenLocalBoundUnplaceable(why);
            }
        }
    }
    // The peer refused the link in its handshake with `MaxLinks`: it holds, or prefers,
    // another link to this node, which upstream logs at debug and goes on from, as it
    // is not a fault of either end
    // (`io/zenoh-transport/src/unicast/establishment/open.rs` @
    // `close::reason::MAX_LINKS => tracing::debug!`).
    // The FSM takes the Close, and the open reports what it reports for a link its own
    // node refused, [`DriverLoopOutcome::LinkRefused`], so that a connect whose link
    // the other end refused is told apart from one that failed. A build without `link-admission`
    // takes it as any Close, as zenoh-pico's open takes one.
    #[cfg(all(feature = "link-admission", feature = "codec-close"))]
    if matches!(
        facts,
        crate::inbound::ControlFacts::Close { reason, .. }
            if *reason == crate::close_reason::CloseReason::MaxLinks as u8
    ) && !actions.is_established()
    {
        *to_engine = Some(event);
        return DriverLoopOutcome::LinkRefused;
    }
    // A Close at session scope on an established session deletes the whole transport:
    // this link takes it as a peer Close, and the links beside it are told through the
    // session (see `SessionLinkActions::peer_deleted_transport`).
    #[cfg(all(feature = "transport-multilink", feature = "codec-close"))]
    if matches!(
        facts,
        crate::inbound::ControlFacts::Close { session: true, .. }
    ) && actions.is_established()
    {
        actions.peer_deleted_transport();
    }
    *to_engine = Some(event);
    DriverLoopOutcome::AdvancedFsm
}

/// R311y632 (§17) — dispatch the next message of the framing unit already in
/// hand, if the last one did not exhaust it.
///
/// # Why the caller polls this BEFORE the link
///
/// A drive loop's shape is "poll the link, dispatch what came back". A unit
/// holding two messages therefore delivers the second one only when the PEER
/// sends again — which is a loss whenever it never does, and a latency bug
/// whenever it does. So the loops ask here first, and only reach for the link
/// when nothing is parked.
///
/// `None` is the ordinary answer: most units hold one message. What is read is stamped at a
/// reading of the session's clock taken at the stamp; a loop that holds the time of its turn
/// hands it to [`dispatch_pending_at`] instead.
#[cfg(feature = "alloc")]
pub fn dispatch_pending<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
) -> Option<DriverLoopOutcome> {
    let residue = actions.take_pending_batch()?;
    Some(dispatch_unit(
        &residue,
        actions,
        engine,
        crate::session_actions::ReadClock,
    ))
}

/// [`dispatch_pending`] at `received_ms`, the time of the turn that reads the parked rest, which
/// its message is stamped with.
#[cfg(feature = "alloc")]
pub fn dispatch_pending_at<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
    received_ms: u64,
) -> Option<DriverLoopOutcome> {
    let residue = actions.take_pending_batch()?;
    Some(dispatch_unit(
        &residue,
        actions,
        engine,
        crate::session_actions::TurnTime(received_ms),
    ))
}

/// [`dispatch_pending`] for a driver whose receive is in place ([`dispatch_datagram`],
/// `dispatch_datagram_reassembling`): what that receive parked, which is only the rest of a
/// compressed batch, inflated into a buffer of its own and read by the copying path. Every other
/// datagram is read where it lies to its end, or to where the link keeps it, and nothing of it is
/// parked. A build that does not compress parks nothing in place, and this answers `None` with
/// no copying path in its text.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
pub fn dispatch_parked_in_place<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
) -> Option<DriverLoopOutcome> {
    #[cfg(feature = "transport-compression")]
    {
        dispatch_pending(actions, engine)
    }
    #[cfg(not(feature = "transport-compression"))]
    {
        let _ = (actions, engine);
        None
    }
}

/// [`decide_unit_in`]'s first judgement of a handshake message, under the session's
/// `handshake-stray-message` ([`crate::handshake_stray`]): `Some` is the outcome of a message the
/// dispatch goes no further with. A message out of the establishment step the machine is in ends
/// the attempt under `fail` (the event handed back is `framing.error`) and is dropped under
/// `ignore`; under `ignore` an Init or Open that reaches an established session is dropped too,
/// before it is admitted or merged.
#[cfg(all(
    any(
        feature = "alloc",
        all(feature = "codec-frame", feature = "session-slot")
    ),
    any(feature = "codec-init-body", feature = "codec-open-body")
))]
fn judge_handshake_step<R: SessionRuntime, T: TimeSource>(
    message: crate::handshake_stray::HandshakeMessage,
    to_engine: &mut Option<crate::session_fsm_unicast::SessionFsmUnicastEvent>,
    actions: &SessionLinkActions<R, T>,
    engine: &SessionEngine<R, T>,
) -> Option<DriverLoopOutcome> {
    use crate::handshake_stray::{established_drops_silently, judge, StrayVerdict};
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    use crate::session_fsm_unicast::SessionFsmUnicastState as S;
    let policy = actions.params.policy.handshake_stray_message();
    let state = engine.get_current_state();
    if state == S::Established && established_drops_silently(policy) {
        return Some(DriverLoopOutcome::HandshakeStrayIgnored);
    }
    match judge(awaited_in(state), message, policy) {
        StrayVerdict::Pass => None,
        StrayVerdict::Reject => {
            *to_engine = Some(E::FramingError);
            Some(DriverLoopOutcome::HandshakeStrayRejected)
        }
        StrayVerdict::Drop => Some(DriverLoopOutcome::HandshakeStrayIgnored),
        StrayVerdict::Replay => Some(replay_held_answer(actions)),
    }
}

/// Send the held establishment answer again, for a peer that repeated the step it answers.
#[cfg(all(
    any(
        feature = "alloc",
        all(feature = "codec-frame", feature = "session-slot")
    ),
    any(feature = "codec-init-body", feature = "codec-open-body")
))]
fn replay_held_answer<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
) -> DriverLoopOutcome {
    #[cfg(any(feature = "session-unicast-open", feature = "session-unicast-accept"))]
    if actions.resend_held_answer() {
        return DriverLoopOutcome::HandshakeStrayReplayed;
    }
    #[cfg(not(any(feature = "session-unicast-open", feature = "session-unicast-accept")))]
    let _ = actions;
    DriverLoopOutcome::HandshakeStrayNotReplayed
}

/// The establishment message the machine's `state` reads next, or `None` outside the
/// establishment. The acceptor's OpenAck is sent on the OpenSyn's own step into `Established`,
/// so no state of the establishment awaits nothing.
#[cfg(all(
    any(
        feature = "alloc",
        all(feature = "codec-frame", feature = "session-slot")
    ),
    any(feature = "codec-init-body", feature = "codec-open-body")
))]
fn awaited_in(
    state: crate::session_fsm_unicast::SessionFsmUnicastState,
) -> Option<crate::handshake_stray::HandshakeMessage> {
    use crate::handshake_stray::HandshakeMessage as M;
    use crate::session_fsm_unicast::SessionFsmUnicastState as S;
    match state {
        S::SentInitSyn => Some(M::InitAck),
        S::GotInitAck => Some(M::OpenAck),
        #[cfg(feature = "session-unicast-accept")]
        S::AwaitingInitSyn => Some(M::InitSyn),
        #[cfg(feature = "session-unicast-accept")]
        S::SentInitAck => Some(M::OpenSyn),
        _ => None,
    }
}

/// The two gates a decoded `Frame` passes before its payload is read, in the
/// order the copying path has always run them: `Some` is the outcome of a frame
/// that did not pass.
///
/// - R311y215 / R2927 — a non-DEFAULT priority on a session that negotiated no
///   QoS is link-fatal (see [`crate::link::LostCause::UnknownPriority`]).
/// - R311ke / R311y215 — the per-(priority, reliable) conduit SN gate (pico
///   `_z_sn_precedes`): a stale, duplicate or reordered frame is dropped, and a forward jump on
///   the reliable channel ends the link when the `reliable-gap-reconnect` policy says so
///   (`refuse_by_sn`).
///
/// A link that ends is the engine's `LinkLost`, handed back in `to_engine` for the caller to give
/// the engine once the frame that judged the message is gone (see [`decide_unit_in`]).
#[cfg(feature = "codec-frame")]
fn refuse_frame<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    to_engine: &mut Option<crate::session_fsm_unicast::SessionFsmUnicastEvent>,
    priority: crate::qos::Priority,
    reliable: bool,
    sn: u64,
) -> Option<DriverLoopOutcome> {
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    if !actions.negotiated_qos() && priority != crate::qos::Priority::DEFAULT {
        *to_engine = Some(E::LinkLost);
        return Some(DriverLoopOutcome::LinkLost(
            crate::link::LostCause::UnknownPriority,
        ));
    }
    refuse_by_sn(actions, to_engine, priority, reliable, sn)
}

/// What [`admit_head_in_place`] made of the head of a `Frame` or a `Fragment`.
#[cfg(feature = "codec-frame")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum HeadAdmission {
    /// The head passed both gates of [`refuse_frame`]: its payload is read.
    Admitted,
    /// The SN gate dropped it: what follows its payload in the batch is read on.
    Dropped,
    /// Its link ended: nothing more of the unit is read.
    Ended,
}

/// What the gates of [`refuse_frame`] read off the head of a `Frame` or a `Fragment` read where
/// it lies, and when its datagram was received ([`admit_head_in_place`]).
#[cfg(feature = "codec-frame")]
#[derive(Clone, Copy)]
struct HeadGates {
    priority: crate::qos::Priority,
    reliable: bool,
    sn: u64,
    received_ms: u64,
}

/// The head of a `Frame` or a `Fragment` read where it lies ([`dispatch_datagram`]), judged in
/// one body for both: the unit counted and the link's receive stamp moved to when its datagram was
/// received, then the gates of [`refuse_frame`], a refusal reported to `on_event` as the copying
/// path reports it. The path holds no decoded message, so the engine takes the event of a link
/// that ends at once, before the report.
#[cfg(feature = "codec-frame")]
fn admit_head_in_place<
    R: SessionRuntime,
    T: TimeSource,
    F: crate::driver_loop::EventSink + ?Sized,
>(
    unit: &[u8],
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
    head: HeadGates,
    on_event: &mut F,
) -> HeadAdmission {
    let HeadGates {
        priority,
        reliable,
        sn,
        received_ms,
    } = head;
    account_unit_in_place(unit, actions);
    actions.stamp_rx_activity_at(received_ms);
    let mut to_engine = None;
    let Some(refused) = refuse_frame(actions, &mut to_engine, priority, reliable, sn) else {
        return HeadAdmission::Admitted;
    };
    if let Some(event) = to_engine {
        engine.process_event(event);
    }
    on_event.event(crate::driver_loop::IterationEvent::Poll(&refused));
    if matches!(refused, DriverLoopOutcome::RxSnRejected { .. }) {
        HeadAdmission::Dropped
    } else {
        HeadAdmission::Ended
    }
}

/// The per-(priority, reliable) conduit SN gate of a `Frame` or `Fragment`: `Some` is the outcome
/// of a frame that did not pass.
///
/// A stale, duplicate or reordered frame is [`DriverLoopOutcome::RxSnRejected`]. A frame that
/// jumped forward on the RELIABLE channel passes, as upstream's does, unless the
/// `reliable-gap-reconnect` policy reacts to it ([`crate::sn::reacts_to_gap`]): then the frames
/// the jump skipped are lost for good on a channel that promises them, so the link ends as lost
/// (as [`crate::link::LostCause::UnknownPriority`] does) and a supervisor that reopens the
/// session redoes the declaration sync. The frame that showed the jump is dropped with the link.
#[cfg(feature = "codec-frame")]
fn refuse_by_sn<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    to_engine: &mut Option<crate::session_fsm_unicast::SessionFsmUnicastEvent>,
    priority: crate::qos::Priority,
    reliable: bool,
    sn: u64,
) -> Option<DriverLoopOutcome> {
    use crate::policy::ReliableGapReconnect as Mode;
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    use crate::sn::RxAdmit;
    // The mode is the session's, from the snapshot its creator handed it. A build whose domain
    // holds only `off` (upstream's) reads it as a constant, and the gap test below folds away.
    let mode = actions.params.policy.reliable_gap_reconnect();
    // One judgement of the gate whatever the mode: a gap passes unless the mode reacts to it on
    // the reliable channel.
    match actions.admit_rx_frame_sn_judged(priority, reliable, sn) {
        RxAdmit::Accept => None,
        RxAdmit::Stale => Some(DriverLoopOutcome::RxSnRejected {
            priority,
            reliable,
            sn,
        }),
        RxAdmit::Gap { .. }
            if reliable
                && !matches!(mode, Mode::Off)
                && crate::sn::reacts_to_gap(mode, actions.peer_declarations_settled()) =>
        {
            *to_engine = Some(E::LinkLost);
            Some(DriverLoopOutcome::LinkLost(
                crate::link::LostCause::ReliableGap,
            ))
        }
        RxAdmit::Gap { .. } => None,
    }
}

/// Which path [`dispatch_datagram`] took one unit down: the count a profile
/// keeps of how much of its traffic is read in place and why the rest is not.
#[cfg(feature = "codec-frame")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DatagramPath {
    /// The unit began with an admissible `Frame` and was read where it lies.
    InPlace,
    /// The unit was an admissible `Fragment` and its payload was staged into
    /// its reassembly slot from where the unit lies
    /// (`dispatch_datagram_reassembling`); a chain it completed was read in
    /// that slot.
    FragmentInPlace,
    /// The unit was a lean lowlatency unit (`transport-lowlatency`): a bare
    /// network message batch with no `Frame` envelope, read where it lies as a
    /// `Frame`'s payload is.
    LowLatencyInPlace,
    /// The unit was not read as a `Frame`, for the reason given: read where it lies as one
    /// transport message, or (a compressed batch, a Fragment with no Router) copied and
    /// dispatched by [`dispatch_link_event`].
    Copied(CopyReason),
    /// The unit was not read at all: the Router its session's links share was not lent to this
    /// receive (`crate::unicast_rx::RouterLend`), outside the session's step or inside another
    /// receive's call. A receive asks whether it may take input before it reads its link, so this
    /// is counted to show a case the engine rules out if it ever happens.
    RouterHeld,
}

/// Why [`dispatch_datagram`] copied a unit instead of reading it where it lies.
/// Each is a unit the in-place path does not take by design, documented on
/// [`dispatch_datagram`]; counting them is what keeps a profile honest about
/// what its receive path costs.
#[cfg(feature = "codec-frame")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyReason {
    /// The session compresses its batches: the inflated batch is a buffer of
    /// its own, written by the decompressor.
    Compressed,
    /// A `Fragment` on a path that holds no reassembly Router
    /// ([`dispatch_datagram`]); `dispatch_datagram_reassembling` stages one
    /// in place.
    Fragment,
    /// A `Fragment` whose own extension chain a participant must refuse: the
    /// FSM's `framing.error` arm is the copying path's.
    FragmentExtRefused,
    /// A `Fragment` whose head does not decode: the copying path decodes it
    /// again and reports the error the way it always has.
    FragmentHeadUndecodable,
    /// A handshake, KeepAlive or Close, or any other unit that does not begin
    /// with a `Frame` (nor, on a lean lowlatency session, with a network
    /// message): its state changes and residue parking are the copying path's.
    NotAFrame,
    /// A `Frame` whose own extension chain a participant must refuse: the FSM's
    /// `framing.error` arm is the copying path's.
    FrameExtRefused,
    /// A `Frame` whose head does not decode: the copying path decodes it again
    /// and reports the error the way it always has.
    FrameHeadUndecodable,
}

/// What the reader of a link's datagrams keeps from one datagram to the next
/// ([`dispatch_datagram`]): the one record an inbound record is decoded into, made once, so a
/// datagram costs it nothing however many records it carries; and where the dispatch of a
/// datagram its link keeps ([`crate::driver_loop::EventSink::holds_datagram`]) stopped, for the
/// step that is lent the same bytes again to read on from there instead of from the start.
///
/// The receive of one link reads its datagrams one at a time and owns its reader, so noting where
/// a dispatch stopped and taking it back are writes of its own and no hold of a lock.
#[cfg(feature = "codec-frame")]
pub struct DatagramReader {
    record: crate::network_message::RecordBuf,
    resume: DatagramResume,
}

#[cfg(feature = "codec-frame")]
impl DatagramReader {
    /// A reader with its record made and no step to read on from.
    pub fn new() -> Self {
        Self {
            record: crate::network_message::new_record_buf(),
            resume: DatagramResume::default(),
        }
    }

    /// Whether the dispatch of the datagram last lent stopped before its end, so its link is to
    /// keep it and lend it again. Never, with no allocator: such a build keeps no datagram.
    #[inline]
    pub fn resumes(&self) -> bool {
        #[cfg(feature = "alloc")]
        {
            self.resume.at.is_some()
        }
        #[cfg(not(feature = "alloc"))]
        {
            false
        }
    }
}

#[cfg(feature = "codec-frame")]
impl Default for DatagramReader {
    fn default() -> Self {
        Self::new()
    }
}

/// Where the dispatch of a datagram its link keeps stopped ([`DatagramReader`]). Holds nothing
/// in a build with no allocator, which keeps no datagram.
#[cfg(feature = "codec-frame")]
#[derive(Default)]
struct DatagramResume {
    /// The transport message to read next, as its offset in the datagram, and, for a `Frame`
    /// some of whose records were handed, where its next record starts, as an offset in that
    /// message. That `Frame` was admitted (its SN taken, its bytes counted) when it was first
    /// read, and is not admitted again.
    #[cfg(feature = "alloc")]
    at: Option<(usize, Option<usize>)>,
}

/// How [`dispatch_datagram`] hands over a Push, a Request or a Response record:
/// lent where the frame lies when this build can deliver it so, owned otherwise.
///
/// The transport counters (`transport-stats`) do not change it: the walk counts a record it lends
/// by the owned message its bytes decode to
/// (`network_message::try_for_each_record_while`), the counters' one classification, so a build
/// that counts receives as one that does not.
///
/// A build that lends its control records (`rx-lent-control`, which the slot profile
/// selects) lends EVERY record, the control kinds (a Declare, an Interest, a
/// ResponseFinal) too
/// ([`RecordForm::LentControl`](crate::network_message::RecordForm::LentControl)):
/// the owned message a control record would otherwise become is a boxed
/// `DeclareOwned` with heap lists, which a slot has no room for and a heap engine
/// whose every record is read in place has no use for.
#[cfg(all(
    feature = "codec-frame",
    feature = "rx-lent-control",
    not(feature = "routing-namespace")
))]
const RECORD_FORM: crate::network_message::RecordForm =
    crate::network_message::RecordForm::LentControl;
#[cfg(all(
    feature = "codec-frame",
    not(feature = "rx-lent-control"),
    not(feature = "routing-namespace"),
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response"
    )
))]
const RECORD_FORM: crate::network_message::RecordForm = crate::network_message::RecordForm::Lent;
/// Without a lendable codec there is no record to lend. Under `routing-namespace` every record is
/// decoded owned too: the namespace is stripped off an owned record's key before it is handed
/// (the walk's `owned` column), and a lent record has no key to strip.
#[cfg(all(
    feature = "codec-frame",
    any(
        feature = "routing-namespace",
        all(
            not(feature = "rx-lent-control"),
            not(any(
                feature = "codec-push",
                feature = "codec-request",
                feature = "codec-response"
            ))
        )
    )
))]
const RECORD_FORM: crate::network_message::RecordForm = crate::network_message::RecordForm::Owned;

/// The form a walk reads its records in for the host `on_event`: `form`, the build's, or the
/// owned form for a host that reads owned messages
/// ([`EventSink::owns_records`](crate::driver_loop::EventSink::owns_records)), where the walk
/// decodes owned records at all.
#[cfg(feature = "codec-frame")]
#[inline]
pub(crate) fn form_for<F: crate::driver_loop::EventSink + ?Sized>(
    form: crate::network_message::RecordForm,
    on_event: &F,
) -> crate::network_message::RecordForm {
    #[cfg(all(
        feature = "alloc",
        any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
    ))]
    if on_event.owns_records() {
        return crate::network_message::RecordForm::Owned;
    }
    #[cfg(not(all(
        feature = "alloc",
        any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
    )))]
    let _ = on_event;
    form
}

/// How [`dispatch_datagram_reassembling`] hands over a lendable record of a
/// message it reassembled: as a `Frame`'s, except under `routing-namespace`,
/// whose copying path strips the namespace off the reassembled message's owned
/// outcome before the fan-out. A lent record has no owned outcome to strip, so
/// that build keeps the owned form here and the strip is not skipped.
#[cfg(all(
    feature = "reassembly",
    feature = "routing-namespace",
    not(any(
        all(
            feature = "codec-frame",
            feature = "session-multicast",
            feature = "codec-join",
            feature = "codec-close",
            feature = "storage-profile",
            any(
                all(feature = "session-slot", not(feature = "alloc")),
                all(
                    feature = "session-unicast",
                    feature = "alloc",
                    feature = "rx-lent-control",
                    any(not(feature = "transport-stats"), feature = "reassembly"),
                    not(feature = "routing-namespace"),
                    not(feature = "multicast-declarations"),
                    not(feature = "multicast-ingress-gate")
                )
            )
        ),
        all(
            feature = "codec-frame",
            feature = "session-unicast",
            feature = "storage-profile",
            feature = "rx-lent-control",
            not(all(feature = "alloc", any(test, feature = "routing-namespace")))
        )
    ))
))]
const REASSEMBLED_RECORD_FORM: crate::network_message::RecordForm =
    crate::network_message::RecordForm::Owned;
#[cfg(all(
    feature = "reassembly",
    not(feature = "routing-namespace"),
    not(any(
        all(
            feature = "codec-frame",
            feature = "session-multicast",
            feature = "codec-join",
            feature = "codec-close",
            feature = "storage-profile",
            any(
                all(feature = "session-slot", not(feature = "alloc")),
                all(
                    feature = "session-unicast",
                    feature = "alloc",
                    feature = "rx-lent-control",
                    any(not(feature = "transport-stats"), feature = "reassembly"),
                    not(feature = "routing-namespace"),
                    not(feature = "multicast-declarations"),
                    not(feature = "multicast-ingress-gate")
                )
            )
        ),
        all(
            feature = "codec-frame",
            feature = "session-unicast",
            feature = "storage-profile",
            feature = "rx-lent-control",
            not(all(feature = "alloc", any(test, feature = "routing-namespace")))
        )
    ))
))]
const REASSEMBLED_RECORD_FORM: crate::network_message::RecordForm = RECORD_FORM;

/// Dispatch one inbound datagram that the link LENDS, where it lies, and hand
/// every event to `on_event` as it happens.
///
/// The receive path of the fixed-memory MCU profile. [`dispatch_link_event`]
/// takes the datagram as an owned [`RxFrame`](crate::link::RxFrame), so a link
/// that holds it in its own buffer copies it onto the heap first; the `Frame`
/// arm then copies the payload out of that copy (an owned unit's sub-range is
/// a copy) and decodes every record of it into a list whose length the peer
/// chose, before the application sees the first one. Here the unit is borrowed
/// for the length of the call, the payload is read where it lies, and the
/// records are decoded and dispatched one at a time
/// (`network_message::for_each_record`), in wire order:
///
/// - a Push, a Request or a Response is decoded where the payload lies and
///   lent as the [`InPlace` event](crate::driver_loop::IterationEvent::InPlace):
///   its keyexpr, extensions and body are ranges of the datagram, and nothing
///   is built on the heap for it (ARCHITECTURE section 9.2). The subscriber
///   registry delivers a Push as a borrowed sample, the queryable registry a
///   Request as a borrowed query, the reply registry a Response as a borrowed
///   reply;
/// - any other record is decoded into its owned message in the `reader`'s
///   one-record buffer, which the caller keeps across datagrams, and reported as a
///   [`DriverLoopOutcome::FramePayload`] of that one message; a build that lends its
///   control records (`rx-lent-control`) lends a Declare, an Interest and a
///   ResponseFinal as the data kinds are, and decodes no record into an owned message.
///
/// Every event carries the frame's own SN, reliability and priority; a frame
/// that carries no record is reported as one `FramePayload` with none, as the
/// copying path reports it.
///
/// Only a unit that BEGINS with an admissible `Frame` takes that path, and only
/// on a session that reads its units as they arrive; on an established lean
/// lowlatency session, a unit that is a bare network message batch is read the
/// same way, the whole unit being the batch ([`DatagramPath::LowLatencyInPlace`]).
/// Everything else is answered as [`DatagramPath::Copied`] with its [`CopyReason`]: a
/// handshake, KeepAlive or Close at the front, a `Frame` whose head does not decode or whose own
/// extension chain must be refused (the FSM's `framing.error` arm), each read where it lies by the
/// copying path's decode and judgement of one transport message and nothing more; a Fragment on a
/// path with no Router, handed up by the copying path (`dispatch_datagram_reassembling` reads a
/// Fragment in place); and a compressed batch, inflated and read by the copying path. A `Frame` is
/// read to the end of its records, which is the end of its unit unless a transport message of the
/// same batch follows the last record (a second Frame header, a KeepAlive): the walk stops there
/// and the datagram is read on from that offset, where it lies, to its end. Nothing of a datagram
/// is copied to wait for a later turn.
///
/// One difference from the copying path is deliberate: when a record does not
/// decode, or carries an extension a participant must refuse, the records
/// before it have already been dispatched, and then the FSM takes
/// `framing.error` and the error is reported, where the copying path refuses
/// the whole frame first. That is zenoh-pico's receive loop
/// (`src/transport/unicast/rx.c` @ `// Handle all the zenoh message, one by one`);
/// the copying path is upstream zenoh's, which decodes a frame's messages into
/// one list before it handles any.
///
/// Whatever the path, `on_event` runs inside the link's lend, so what it does
/// is on the stack above the receive; a profile measures that before it
/// selects this path.
///
/// `reader` is what the caller keeps from one datagram to the next ([`DatagramReader`]): the
/// record each record is decoded into, and where the last dispatch of a datagram its link keeps
/// stopped, which this call reads on from and notes again where it stops, if it does.
///
/// `now_ms` is when the datagram was received, in the session's monotonic milliseconds: the
/// time of the turn of input that reads it, which its owner read once for the turn. A `Frame` or
/// a `Fragment` admitted stamps it as the link's last receipt, so a datagram reads no clock.
#[cfg(feature = "codec-frame")]
pub fn dispatch_datagram<
    R: SessionRuntime,
    T: TimeSource,
    F: crate::driver_loop::EventSink + ?Sized,
>(
    unit: &[u8],
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
    reader: &mut DatagramReader,
    now_ms: u64,
    on_event: &mut F,
) -> DatagramPath {
    // A link that keeps its datagram is read where it lies and stopped where the host has no
    // room, to go on from there when the link lends it again; with no allocator, none keeps it.
    #[cfg(feature = "alloc")]
    let kept = on_event.holds_datagram();
    #[cfg(not(feature = "alloc"))]
    let kept = false;
    let DatagramReader { record, resume } = reader;
    dispatch_units(unit, resume, kept, on_event, |unit, from, on_event| {
        let step = UnitStep {
            resume: from,
            may_stop: kept,
            received_ms: now_ms,
        };
        dispatch_datagram_unit(unit, step, actions, engine, record, on_event)
    })
}

/// The dispatch of a datagram: its transport messages one after the other where the datagram
/// lies, `unit_at` reading each (its unit, where the next record of a `Frame` stopped in
/// starts), and the path of the first. A datagram that holds more than one message is read on a
/// message at a time, as upstream's batch walk does: nothing of it is copied to wait for a later
/// turn.
///
/// A datagram its link keeps (`kept`, [`crate::driver_loop::EventSink::holds_datagram`]) is
/// read from where the last step stopped (`resume`, taken), and before each message after the
/// first, and inside a `Frame` before each record after the first, the host is asked whether it
/// takes another; where it does not, the dispatch notes where it stopped in `resume`
/// ([`DatagramReader::resumes`]) and the link keeps the datagram for a later step, in its own
/// buffer, which it does not read into again until the dispatch has gone through it.
///
/// `unit_at` is handed the unit, where the next record of a `Frame` an earlier step stopped in
/// starts, and the sink, and answers the path the unit took, the bytes of the datagram it went
/// through, and whether it stopped before a record. A type of its own and not a trait object: a
/// build links one receive of the two, so the walk and the read of a unit are one body there.
#[cfg(feature = "codec-frame")]
fn dispatch_units<F: crate::driver_loop::EventSink + ?Sized>(
    datagram: &[u8],
    resume: &mut DatagramResume,
    kept: bool,
    on_event: &mut F,
    mut unit_at: impl FnMut(&[u8], Option<usize>, &mut F) -> (DatagramPath, usize, bool),
) -> DatagramPath {
    // Only a kept datagram has a step to go on from, and only a build with an allocator keeps one.
    #[cfg(feature = "alloc")]
    let from = if kept { resume.at.take() } else { None };
    #[cfg(not(feature = "alloc"))]
    let from: Option<(usize, Option<usize>)> = None;
    let mut at = from.map_or(0, |(unit, _)| unit);
    let mut next_record = from.and_then(|(_, record)| record);
    let mut path = None;
    // Where the dispatch stopped (the unit, and the record of a `Frame` it stopped in), noted
    // once after the walk: the host asked for no more before a unit, or a `Frame` stopped before
    // a record.
    let mut stop = None;
    // A lent datagram is read from its first unit, an empty one too; a kept one that a step read
    // to its end has nothing left. The host is asked before each unit after the first, so the
    // question closes the loop and the walk has one call of `unit_at`.
    if !kept || at < datagram.len() {
        while let Some(rest) = datagram.get(at..) {
            let (read_by, used, stopped) = unit_at(rest, next_record.take(), &mut *on_event);
            path.get_or_insert(read_by);
            if stopped {
                stop = Some((at, Some(used)));
                break;
            }
            if used == 0 {
                break;
            }
            at = at.saturating_add(used);
            if at >= datagram.len() {
                break;
            }
            if kept && !on_event.takes_another() {
                stop = Some((at, None));
                break;
            }
        }
    }
    #[cfg(feature = "alloc")]
    if stop.is_some() {
        resume.at = stop;
    }
    #[cfg(not(feature = "alloc"))]
    let _ = (stop, resume);
    path.unwrap_or(DatagramPath::InPlace)
}

/// [`dispatch_datagram`] for the unit at the front of `unit`: which path it took, how many
/// bytes of `unit` that unit was, and whether it stopped part-way. A `Fragment` and a lean batch
/// consume what is left of the datagram by construction; a `Frame` consumes its records, and
/// a handshake message, a KeepAlive or a Close their own length, which a build with no
/// allocator reads and goes on from. For a datagram the link keeps (`kept`), a `Frame` may stop
/// before a record, the bytes it consumed then being where that record starts, and `step` says
/// where its records go on from on a later step ([`frame_in_place`]).
#[cfg(feature = "codec-frame")]
fn dispatch_datagram_unit<
    R: SessionRuntime,
    T: TimeSource,
    F: crate::driver_loop::EventSink + ?Sized,
>(
    unit: &[u8],
    step: UnitStep,
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
    record: &mut crate::network_message::RecordBuf,
    on_event: &mut F,
) -> (DatagramPath, usize, bool) {
    match in_place_unit(unit, actions, false) {
        Ok(InPlaceUnit::Frame(head, payload_at)) => {
            let (_, used, stopped) = frame_in_place(
                unit,
                head,
                step.frame_at(payload_at),
                actions,
                engine,
                record,
                on_event,
            );
            (DatagramPath::InPlace, used, stopped)
        }
        // Not produced when fragments are not asked for; were it, a path with
        // no Router to stage it into hands it up, which is the answer below.
        #[cfg(feature = "reassembly")]
        Ok(InPlaceUnit::Fragment(..)) => fragment_handed_up(unit, actions, engine, on_event),
        #[cfg(all(feature = "alloc", feature = "reassembly"))]
        Err(CopyReason::Fragment) => fragment_handed_up(unit, actions, engine, on_event),
        #[cfg(feature = "transport-lowlatency")]
        Ok(InPlaceUnit::Lean) => (
            lean_in_place(unit, actions, engine, record, step.received_ms, on_event),
            unit.len(),
            false,
        ),
        Err(reason) => dispatch_copied_of(unit, reason, actions, engine, on_event),
    }
}

/// A `Fragment` on a path that holds no reassembly Router ([`dispatch_datagram`]): decoded by
/// the copying path and handed up as its outcome (`DriverLoopOutcome::Fragment`), for a caller
/// that reassembles to take, as it always was. [`dispatch_datagram_reassembling`] stages a
/// fragment in place and never comes here, so a build whose receive reassembles in place does not
/// link this copy. A build with no allocator has no owned fragment and reads one as the framing
/// error its copying path's decode gave.
#[cfg(feature = "reassembly")]
fn fragment_handed_up<
    R: SessionRuntime,
    T: TimeSource,
    F: crate::driver_loop::EventSink + ?Sized,
>(
    unit: &[u8],
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
    on_event: &mut F,
) -> (DatagramPath, usize, bool) {
    #[cfg(feature = "alloc")]
    {
        let frame = crate::link::RxFrame::new(alloc::vec::Vec::from(unit));
        on_event.event(crate::driver_loop::IterationEvent::Poll(
            &dispatch_link_event(LinkEvent::Rx(frame), actions, engine),
        ));
        (
            DatagramPath::Copied(CopyReason::Fragment),
            unit.len(),
            false,
        )
    }
    #[cfg(not(feature = "alloc"))]
    {
        dispatch_copied_of(unit, CopyReason::Fragment, actions, engine, on_event)
    }
}

/// [`dispatch_copied`], with whether it stopped part-way (it never does). Nothing of the datagram
/// is parked: the message read, the dispatch goes on from where it ended, where the datagram lies.
#[cfg(feature = "codec-frame")]
fn dispatch_copied_of<
    R: SessionRuntime,
    T: TimeSource,
    F: crate::driver_loop::EventSink + ?Sized,
>(
    unit: &[u8],
    reason: CopyReason,
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
    on_event: &mut F,
) -> (DatagramPath, usize, bool) {
    let (path, used) = dispatch_copied(unit, reason, actions, engine, on_event);
    (path, used, false)
}

/// [`dispatch_datagram`] for a session that reassembles: the same path for
/// every unit, and a `Fragment` is read where it lies too, its payload staged
/// into its chain's slot in `reasm` straight from the unit. ARCHITECTURE
/// section 9.3 allows that one copy and this path makes no other:
///
/// - the head (SN, extension chain, R and M bits) is decoded where the unit
///   lies, and its chain is kept as header bytes, so reading it allocates
///   nothing;
/// - the fragment passes the gates the copying path's `Fragment` arm runs, in
///   its order: a prioritized fragment on a session that negotiated no QoS is
///   link-fatal, and a stale, duplicate or reordered SN is dropped and clears
///   its channel's chain (the dbuf-clear [`report_outcome_reassembling`] makes
///   for the copying loop);
/// - it is reported to `on_event` as [`IterationEvent::InPlaceFragment`], a
///   borrowed descriptor of the unit and where its payload starts, in place of
///   the copying path's `Poll(Fragment)`, whose payload is an owned copy;
/// - its payload goes to the Router, which copies it into the chain's slot;
/// - a chain it completes is read IN ITS SLOT, borrowed for the delivery call,
///   record by record as a `Frame`'s payload is: a Push is lent where the slot
///   holds it, any other record decoded into the `reader`'s record. The
///   copying path decodes the whole message into a list first, out of a copy
///   of the slot.
///
/// Every other unit takes the path [`dispatch_datagram`] takes, and its events
/// go to `on_event` as they are, with two differences: a `Frame` the SN gate
/// drops clears its channel's chain too, and a compressed batch, which the
/// copying path reads, is reported through [`report_outcome_in_place`], so a
/// fragment inside it is staged as the copying loop stages one.
///
/// One difference from the copying path is deliberate, and it is the frame
/// path's: a completed message's records are dispatched as they are decoded, so
/// a record that does not decode is reported after the records before it. The
/// copying path refuses the whole reassembled message first. Neither takes
/// `framing.error` for a reassembled message that does not decode; both report
/// the error and drop it, as upstream drops a reassembled message it cannot
/// read.
#[cfg(feature = "reassembly")]
pub fn dispatch_datagram_reassembling<
    R,
    T,
    const SLOTS: usize,
    const CAP: usize,
    S,
    P,
    F: crate::driver_loop::EventSink + ?Sized,
>(
    unit: &[u8],
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
    reader: &mut DatagramReader,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    now_ms: u64,
    on_event: &mut F,
) -> DatagramPath
where
    R: SessionRuntime,
    T: TimeSource,
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers,
{
    // A link that keeps its datagram, as [`dispatch_datagram`] reads it.
    #[cfg(feature = "alloc")]
    let kept = on_event.holds_datagram();
    #[cfg(not(feature = "alloc"))]
    let kept = false;
    let mut rejoin = Rejoin {
        reasm,
        actions,
        now_ms,
    };
    let DatagramReader { record, resume } = reader;
    dispatch_units(unit, resume, kept, on_event, |unit, from, on_event| {
        let step = UnitStep {
            resume: from,
            may_stop: kept,
            received_ms: now_ms,
        };
        dispatch_datagram_reassembling_unit(unit, step, engine, record, &mut rejoin, on_event)
    })
}

/// [`dispatch_datagram_reassembling`] for the unit at the front of `unit`, with the
/// number of bytes of `unit` it was and whether it stopped part-way, as
/// [`dispatch_datagram_unit`] answers them.
#[cfg(feature = "reassembly")]
fn dispatch_datagram_reassembling_unit<
    R,
    T,
    const SLOTS: usize,
    const CAP: usize,
    S,
    P,
    F: crate::driver_loop::EventSink + ?Sized,
>(
    unit: &[u8],
    step: UnitStep,
    engine: &mut SessionEngine<R, T>,
    record: &mut crate::network_message::RecordBuf,
    rejoin: &mut Rejoin<'_, R, T, SLOTS, CAP, S, P>,
    on_event: &mut F,
) -> (DatagramPath, usize, bool)
where
    R: SessionRuntime,
    T: TimeSource,
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers,
{
    let actions = rejoin.actions;
    match in_place_unit(unit, actions, true) {
        Ok(InPlaceUnit::Fragment(head, payload_at)) => (
            fragment_in_place(unit, head, payload_at, engine, record, rejoin, on_event),
            unit.len(),
            false,
        ),
        Ok(InPlaceUnit::Frame(head, payload_at)) => {
            let (priority, reliable) = (head.priority(), head.reliable);
            let (admitted, used, stopped) = frame_in_place(
                unit,
                head,
                step.frame_at(payload_at),
                actions,
                engine,
                record,
                on_event,
            );
            if admitted == HeadAdmission::Dropped {
                abort_rejected_channel(rejoin.reasm, actions, priority, reliable);
            }
            (DatagramPath::InPlace, used, stopped)
        }
        #[cfg(feature = "transport-lowlatency")]
        Ok(InPlaceUnit::Lean) => (
            lean_in_place(unit, actions, engine, record, step.received_ms, on_event),
            unit.len(),
            false,
        ),
        // The copying path reads the inflated batch, and a fragment in it is staged by the
        // copying loop's report.
        #[cfg(all(feature = "alloc", feature = "transport-compression"))]
        Err(CopyReason::Compressed) => {
            let mut outcome = inflated_batch_outcome(unit, actions, engine);
            settle_copied(&mut outcome, actions, on_event);
            // The observer type of every caller of the report, so it is one instance.
            let forward: &mut dyn FnMut(IterationEvent<'_, '_>) =
                &mut |event: IterationEvent<'_, '_>| on_event.event(event);
            report_outcome_in_place(&outcome, rejoin.reasm, actions, rejoin.now_ms, forward);
            (
                DatagramPath::Copied(CopyReason::Compressed),
                unit.len(),
                false,
            )
        }
        Err(reason) => dispatch_copied_of(unit, reason, actions, engine, on_event),
    }
}

/// What the reassembling receive stages a fragment with besides its unit: the session's Router,
/// the session whose facts arm it, and the time a chain's deadline is read against.
#[cfg(feature = "reassembly")]
struct Rejoin<'a, R, T, const SLOTS: usize, const CAP: usize, S, P>
where
    R: SessionRuntime,
    T: TimeSource,
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers,
{
    reasm: &'a mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    actions: &'a SessionLinkActions<R, T>,
    now_ms: u64,
}

/// A unit [`dispatch_datagram`] does not read as a `Frame` (a handshake message, a KeepAlive, a
/// Close, and a `Frame` or a `Fragment` whose head does not decode or whose chain a participant
/// must refuse): the transport message at its front read where the link holds it, judged as the
/// copying path judges it, and how many bytes of the unit it was. Nothing is copied onto the heap
/// and nothing is parked: the reader of the datagram goes on from where the message ended.
///
/// A compressed batch is the one unit that is copied: it is inflated into a buffer of its own,
/// read by the copying path ([`dispatch_link_event`]), and what follows its first message is
/// parked for the driver (`dispatch_parked_in_place`).
#[cfg(feature = "codec-frame")]
// Out of line: it is the path of a handshake, a KeepAlive and a Close and of the units that are not
// read as a Frame, which is not the path of the traffic. Inlined into the dispatch of a unit, the
// decode of a handshake body and its extension chain (a few KB of arrays) is part of the frame of
// every Frame the session receives.
#[inline(never)]
fn dispatch_copied<R: SessionRuntime, T: TimeSource, F: crate::driver_loop::EventSink + ?Sized>(
    unit: &[u8],
    reason: CopyReason,
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
    on_event: &mut F,
) -> (DatagramPath, usize) {
    #[cfg(all(feature = "alloc", feature = "transport-compression"))]
    if reason == CopyReason::Compressed {
        let mut outcome = inflated_batch_outcome(unit, actions, engine);
        settle_copied(&mut outcome, actions, on_event);
        on_event.event(crate::driver_loop::IterationEvent::Poll(&outcome));
        return (DatagramPath::Copied(reason), unit.len());
    }
    account_bytes_in_place(unit, actions);
    // A build with no allocator reads the unit by the one dispatch of a unit, which has no arm for
    // a `Frame` or a `Fragment` and so answers those with the framing error the copying path's
    // parse failure gave, and tells the datagram's reader where the message ended.
    #[cfg(not(feature = "alloc"))]
    let (outcome, consumed) = {
        let mut consumed = unit.len();
        let outcome = dispatch_unit_borrowed(unit, &mut consumed, actions, engine);
        (outcome, consumed)
    };
    #[cfg(feature = "alloc")]
    let (outcome, consumed) = match refused_data_unit(unit, reason, actions, engine) {
        Some(outcome) => (outcome, unit.len()),
        None => dispatch_control_in_place(unit, actions, engine),
    };
    on_event.event(crate::driver_loop::IterationEvent::Poll(&outcome));
    (DatagramPath::Copied(reason), consumed)
}

/// A compressed batch read in place: inflated into a buffer of its own and read by the copying
/// path ([`dispatch_link_event`]), which parks what follows its first message for the driver
/// (`dispatch_parked_in_place`).
#[cfg(all(
    feature = "alloc",
    feature = "codec-frame",
    feature = "transport-compression"
))]
fn inflated_batch_outcome<R: SessionRuntime, T: TimeSource>(
    unit: &[u8],
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
) -> DriverLoopOutcome {
    let frame = crate::link::RxFrame::new(alloc::vec::Vec::from(unit));
    dispatch_link_event(LinkEvent::Rx(frame), actions, engine)
}

/// [`dispatch_copied`]'s answer to a `Frame` or a `Fragment` the in-place reader did not read,
/// the copying path's answer made without decoding the unit a second time: one whose own
/// extension chain a participant must refuse takes `framing.error`, and one whose head does not
/// decode takes it too and reports the error its head's decode gives, each as the whole of its
/// unit. `None` for any other unit, which [`dispatch_control_in_place`] reads: that reader
/// decodes no `Frame` or `Fragment`, so a receive that is in place links no owned decode of
/// either through it.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
fn refused_data_unit<R: SessionRuntime, T: TimeSource>(
    unit: &[u8],
    reason: CopyReason,
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
) -> Option<DriverLoopOutcome> {
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    let outcome = match reason {
        // The head decoded: one transport message was read, as the copying path counts it.
        CopyReason::FrameExtRefused | CopyReason::FragmentExtRefused => {
            #[cfg(any(feature = "transport-stats", feature = "resource-snapshot"))]
            note_rx_transport_message(actions);
            DriverLoopOutcome::AdvancedFsm
        }
        CopyReason::FrameHeadUndecodable => match crate::inbound::parse_frame_in_place(unit) {
            Some(Err(err)) => DriverLoopOutcome::ParseError(err),
            _ => DriverLoopOutcome::AdvancedFsm,
        },
        #[cfg(feature = "reassembly")]
        CopyReason::FragmentHeadUndecodable => {
            match crate::inbound::parse_fragment_in_place(unit) {
                Some(Err(err)) => DriverLoopOutcome::ParseError(err),
                _ => DriverLoopOutcome::AdvancedFsm,
            }
        }
        _ => return None,
    };
    #[cfg(not(any(feature = "transport-stats", feature = "resource-snapshot")))]
    let _ = actions;
    engine.process_event(E::FramingError);
    Some(outcome)
}

/// [`dispatch_copied`]'s read of a unit on a build with an allocator: the transport message at
/// its front read where the link holds it (`inbound::read_control`, which judges a handshake
/// body by the document's view of the unit and copies none of it out), judged by
/// [`decide_admitted`] when it is an event of the session's machine, and the engine given what the
/// judgement decided once the reading's frame is gone. Answered with where the message ended: all
/// of the unit when its extent is unknown or it does not decode, as the copying path reads such a
/// unit no further.
///
/// What it does not have is the copying path's decode of a `Frame` or a `Fragment`: the one the
/// in-place reader refused is answered before this ([`refused_data_unit`]), and one that still
/// reaches it reads as a message the reader does not take, a framing error, as on a build with no
/// allocator. So a build whose receive is in place links no owned decode of any transport message
/// through it.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
#[inline(never)]
fn dispatch_control_in_place<R: SessionRuntime, T: TimeSource>(
    unit: &[u8],
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
) -> (DriverLoopOutcome, usize) {
    let (outcome, decided, used) = read_control_in_place(unit, actions, engine);
    if let Some(event) = decided {
        engine.process_event(event);
    }
    (outcome, used)
}

/// The reading half of [`dispatch_control_in_place`], out of line so the message it read (the
/// views of the unit it judged by) is gone before the engine takes the event the judgement
/// decided. The message is read where it lies (`inbound::read_control`): a handshake body is
/// judged by the document's view of the unit, and nothing of it is copied out but the
/// extension chain its readers take.
#[cfg(all(feature = "alloc", feature = "codec-frame"))]
#[inline(never)]
fn read_control_in_place<R: SessionRuntime, T: TimeSource>(
    unit: &[u8],
    actions: &SessionLinkActions<R, T>,
    engine: &SessionEngine<R, T>,
) -> (
    DriverLoopOutcome,
    Option<crate::session_fsm_unicast::SessionFsmUnicastEvent>,
    usize,
) {
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    // Judged where the read left it: the message and its facts are borrowed out of the read's
    // answer, not moved out of it.
    let read = crate::inbound::read_control(unit);
    let (message, used) = match &read {
        Ok((message, used)) => (message, *used),
        Err(err) => {
            return (
                DriverLoopOutcome::ParseError(*err),
                Some(E::FramingError),
                unit.len(),
            )
        }
    };
    let facts = message.facts();
    // A control message is rare beside a `Frame`, so its stamp reads the clock rather than the
    // in-place read carrying the turn's time through every call down to it.
    actions.observe_control(facts, crate::session_actions::ReadClock);
    // R2825 — one transport message read off the front of the unit.
    #[cfg(any(feature = "transport-stats", feature = "resource-snapshot"))]
    note_rx_transport_message(actions);
    let used = if used > 0 {
        used.min(unit.len())
    } else {
        unit.len()
    };
    let mut decided = None;
    let outcome = match crate::inbound::control_event(message.ext_admission(), facts) {
        Some(event) => {
            decide_admitted(event, facts, message.chain(), &mut decided, actions, engine)
        }
        None => match facts {
            #[cfg(feature = "codec-keep-alive")]
            crate::inbound::ControlFacts::KeepAlive => DriverLoopOutcome::SideEffectOnly,
            // A build with no accepting role drops a peer's InitSyn or OpenSyn silently, as
            // the copying path does.
            #[cfg(all(feature = "codec-init-body", not(feature = "session-unicast-accept")))]
            crate::inbound::ControlFacts::Init(crate::inbound::InitFacts {
                is_ack: false, ..
            }) => DriverLoopOutcome::SideEffectOnly,
            #[cfg(all(feature = "codec-open-body", not(feature = "session-unicast-accept")))]
            crate::inbound::ControlFacts::Open(crate::inbound::OpenFacts {
                is_ack: false, ..
            }) => DriverLoopOutcome::SideEffectOnly,
            // A `Frame` or a `Fragment` the in-place reader did not read is read no further.
            _ => {
                decided = Some(E::FramingError);
                DriverLoopOutcome::AdvancedFsm
            }
        },
    };
    (outcome, decided, used)
}

/// The accounting `dispatch_link_event` and `dispatch_unit` do for a unit and
/// the one transport message decoded off its front, for a unit read in place.
#[cfg(feature = "codec-frame")]
fn account_unit_in_place<R: SessionRuntime, T: TimeSource>(
    unit: &[u8],
    actions: &SessionLinkActions<R, T>,
) {
    account_bytes_in_place(unit, actions);
    #[cfg(any(feature = "transport-stats", feature = "resource-snapshot"))]
    note_rx_transport_message(actions);
}

/// The accounting `dispatch_link_event` does for a unit's bytes, the on-the-wire
/// total, before anything is decoded out of it.
#[cfg(feature = "codec-frame")]
fn account_bytes_in_place<R: SessionRuntime, T: TimeSource>(
    unit: &[u8],
    actions: &SessionLinkActions<R, T>,
) {
    #[cfg(feature = "transport-stats")]
    {
        actions.tx.stats.inc_rx(unit.len());
        let bytes = unit.len() as u64;
        actions
            .tx
            .record_on_link(&actions.link.tx, |metrics, slot| {
                metrics.inc_bytes(crate::stats_registry::StatsDirection::Rx, slot, bytes)
            });
    }
    #[cfg(not(feature = "transport-stats"))]
    let _ = (unit, actions);
}

/// transport-lowlatency — a lean unit read where it lies: the whole unit is a
/// bare network message batch, walked record by record as a `Frame`'s payload
/// is ([`walk_records_in_place`]), every event carrying what the copying lean
/// path's `FramePayload` carries (reliable, SN 0, the DEFAULT band, no chain:
/// the lean wire has no envelope, no SN and no per-priority conduit).
///
/// What the copying lean path does, kept: no SN gate (lowlatency tracks no
/// SN), the unit's bytes counted first, the link's receipt stamped at
/// `received_ms` and the one transport message counted once the batch has been
/// read, and a batch that does not decode raised as `framing.error`. What
/// differs is the frame path's difference: records before a bad one have been
/// dispatched when it is reported.
#[cfg(feature = "transport-lowlatency")]
fn lean_in_place<R: SessionRuntime, T: TimeSource, F: crate::driver_loop::EventSink + ?Sized>(
    unit: &[u8],
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
    record: &mut crate::network_message::RecordBuf,
    received_ms: u64,
    on_event: &mut F,
) -> DatagramPath {
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    account_bytes_in_place(unit, actions);
    let carrier = RecordCarrier {
        reliable: true,
        sn: 0,
        priority: crate::qos::Priority::DEFAULT,
        #[cfg(feature = "alloc")]
        has_ext: false,
        form: form_for(RECORD_FORM, &*on_event),
        may_stop: false,
    };
    let walked = walk_records_in_place(
        unit,
        carrier,
        #[cfg(all(
            feature = "alloc",
            any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
        ))]
        &mut || Ok(alloc::vec::Vec::new()),
        #[cfg(all(
            feature = "alloc",
            any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
        ))]
        &mut |outcome: &mut DriverLoopOutcome| receive_owned(actions, outcome),
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        &mut |class: &crate::network_message::RecordClass<'_>| count_rx_record(actions, class),
        record,
        on_event,
    );
    match walked {
        Ok(_) => {
            // The receipt of the transport message the batch is, which keeps the
            // peer's lease as a `Frame`'s head does (`admit_head_in_place`).
            actions.stamp_rx_activity_at(received_ms);
            // R2825 — a lean datagram is ONE transport message whatever it
            // carries, which is how upstream's lowlatency rx counts it.
            #[cfg(any(feature = "transport-stats", feature = "resource-snapshot"))]
            note_rx_transport_message(actions);
        }
        Err(parse_err) => {
            engine.process_event(E::FramingError);
            on_event.event(crate::driver_loop::IterationEvent::Poll(
                &DriverLoopOutcome::ParseError(parse_err),
            ));
        }
    }
    DatagramPath::LowLatencyInPlace
}

/// How many bytes of a `Frame`'s `payload` its records take, read and handed to nobody: all of
/// it, or the bytes before the batch's next transport message. A walk that fails cannot say where
/// the records end, and answers all of it, as a frame whose records do not decode is read no
/// further.
#[cfg(feature = "codec-frame")]
fn frame_records_extent(payload: &[u8], record: &mut crate::network_message::RecordBuf) -> usize {
    crate::network_message::try_for_each_record(payload, record, RECORD_FORM, |_| Ok(()))
        .unwrap_or(payload.len())
}

/// The admissible `Frame` at the front of a unit, read where it lies: what the gates made of its
/// head ([`admit_head_in_place`]), how far into the unit the read went, and whether it stopped
/// before a record of the `Frame` because the host had no room for it (`may_stop`, a link that
/// keeps its datagram). `read` names where the next record starts in a `Frame` an earlier step
/// stopped in (its head was admitted then, and its records are read on from there) and when the
/// datagram was received, the stamp an admitted head moves the link's last receipt to.
#[cfg(feature = "codec-frame")]
fn frame_in_place<R: SessionRuntime, T: TimeSource, F: crate::driver_loop::EventSink + ?Sized>(
    unit: &[u8],
    head: crate::inbound::FrameHead<crate::inbound::InPlaceExtChain>,
    read: FrameRead,
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
    record: &mut crate::network_message::RecordBuf,
    on_event: &mut F,
) -> (HeadAdmission, usize, bool) {
    use crate::driver_loop::IterationEvent;
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    let FrameRead {
        records_at,
        resumed,
        may_stop,
        received_ms,
    } = read;
    let priority = head.priority();
    let crate::inbound::FrameHead {
        reliable,
        sn,
        #[cfg(feature = "alloc")]
        has_ext,
        chain,
        ..
    } = head;
    // The frame's own chain is owned only for an owned record, which a build that lends every
    // record has none of.
    #[cfg(not(all(
        feature = "alloc",
        any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
    )))]
    let _ = chain;
    // A resumed frame's head was admitted by the step that stopped in it.
    let admitted = if resumed {
        HeadAdmission::Admitted
    } else {
        let gates = HeadGates {
            priority,
            reliable,
            sn,
            received_ms,
        };
        admit_head_in_place(unit, actions, engine, gates, on_event)
    };
    match admitted {
        HeadAdmission::Admitted => {}
        // A frame the SN gate refused is dropped with its records, and the batch goes on behind
        // them: a frame of the other reliability may follow it in the same batch. Upstream drains
        // the refused frame's reader and reads on (`commons/zenoh-codec/src/transport/frame.rs` @
        // `impl<R: BacktrackableReader> Drop for FrameReader<'_, R> {`).
        HeadAdmission::Dropped => {
            let end = records_at.saturating_add(
                unit.get(records_at..)
                    .map_or(0, |records| frame_records_extent(records, record)),
            );
            return (admitted, end, false);
        }
        // A refusal that ends the link reads nothing more.
        HeadAdmission::Ended => return (admitted, unit.len(), false),
    }
    let carrier = RecordCarrier {
        reliable,
        sn,
        priority,
        #[cfg(feature = "alloc")]
        has_ext,
        form: form_for(RECORD_FORM, &*on_event),
        may_stop,
    };
    // The frame's own chain is handed over owned only with an owned record:
    // a frame whose every record is lent never owns it.
    let walked = walk_records_in_place(
        // The records begin after the frame's head, or where a stopped walk left them, both
        // within the unit.
        unit.get(records_at..).unwrap_or_default(),
        carrier,
        #[cfg(all(
            feature = "alloc",
            any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
        ))]
        &mut || chain.owned(unit),
        #[cfg(all(
            feature = "alloc",
            any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
        ))]
        &mut |outcome: &mut DriverLoopOutcome| receive_owned(actions, outcome),
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        &mut |class: &crate::network_message::RecordClass<'_>| count_rx_record(actions, class),
        record,
        on_event,
    );
    match walked {
        // The walk ends at a transport message of the same batch (a second Frame header, a
        // KeepAlive): the unit goes on from there. Or it stopped before a record, which the next
        // step reads from.
        Ok((read, stopped)) => (admitted, records_at.saturating_add(read), stopped),
        Err(parse_err) => {
            engine.process_event(E::FramingError);
            on_event.event(IterationEvent::Poll(&DriverLoopOutcome::ParseError(
                parse_err,
            )));
            (admitted, unit.len(), false)
        }
    }
}

/// Where a `Frame`'s records are read from in its unit and how ([`frame_in_place`]): from
/// where its payload starts, or, resumed (`resumed`), from where an earlier step stopped, its
/// head admitted then; whether the read may stop before a record the host has no room for; and
/// when its datagram was received.
#[cfg(feature = "codec-frame")]
#[derive(Clone, Copy)]
struct FrameRead {
    records_at: usize,
    resumed: bool,
    may_stop: bool,
    received_ms: u64,
}

/// How [`dispatch_units`] has one unit of a datagram read: where the next record of a `Frame` an
/// earlier step stopped in starts, whether the read may stop before a record the host has no room
/// for, and when the datagram was received (`now_ms` of [`dispatch_datagram`]).
#[cfg(feature = "codec-frame")]
#[derive(Clone, Copy)]
struct UnitStep {
    resume: Option<usize>,
    may_stop: bool,
    received_ms: u64,
}

#[cfg(feature = "codec-frame")]
impl UnitStep {
    /// The read of the unit's `Frame`, whose payload starts at `payload_at`: resumed where the
    /// earlier step stopped in it, if one did.
    fn frame_at(self, payload_at: usize) -> FrameRead {
        FrameRead {
            records_at: self.resume.unwrap_or(payload_at),
            resumed: self.resume.is_some(),
            may_stop: self.may_stop,
            received_ms: self.received_ms,
        }
    }
}

/// Write `qos` into the QoS extension of an owned Push or Request, the kinds whose QoS a host's
/// ingress may set; any other message is left as it was. An `Err` is a chain a fixed profile
/// could not hold with the entry, and the message is not handed.
#[cfg(all(
    feature = "codec-frame",
    feature = "alloc",
    any(
        test,
        not(feature = "rx-lent-control"),
        feature = "routing-namespace",
        feature = "transport-compression"
    )
))]
fn set_message_qos(
    message: &mut crate::network_message::NetworkMessage,
    qos: crate::sample::QosLevel,
) -> Result<(), sce_forge_runtime::codec::CodecError> {
    use crate::network_message::NetworkMessage;
    match message {
        #[cfg(feature = "codec-push")]
        NetworkMessage::Push(push) => crate::declare_ext_qos::set_push_qos(push, qos),
        #[cfg(feature = "codec-request")]
        NetworkMessage::Request(request) => crate::declare_ext_qos::set_request_qos(request, qos),
        _ => Ok(()),
    }
}

/// The host's ingress answer for one owned `message` of a frame on the `reliable` channel
/// ([`crate::driver_loop::admission_of`]): whether it is handed, the QoS the ingress gives it
/// written into it first. A QoS the message's chain has no room for refuses it.
#[cfg(all(
    feature = "codec-frame",
    feature = "alloc",
    any(
        test,
        not(feature = "rx-lent-control"),
        feature = "routing-namespace",
        feature = "transport-compression"
    )
))]
fn admit_message<F: crate::driver_loop::EventSink + ?Sized>(
    message: &mut crate::network_message::NetworkMessage,
    reliable: bool,
    on_event: &mut F,
) -> bool {
    use crate::driver_loop::Admission;
    let admission = crate::driver_loop::admission_of(on_event, || {
        crate::judged::JudgedFacts::of_message(message, reliable)
    });
    match admission {
        Admission::Deliver => true,
        Admission::DeliverWith(qos) => set_message_qos(message, qos).is_ok(),
        Admission::Drop => false,
    }
}

/// What a batch the copying path read out of a compressed one goes through before it is handed,
/// as a record of the walk does: the session's namespace stripped (`routing-namespace`), then
/// the host's ingress asked of each message ([`admit_message`]), a message it refuses taken out.
#[cfg(all(
    feature = "alloc",
    feature = "codec-frame",
    feature = "transport-compression"
))]
pub(crate) fn settle_copied<R: SessionRuntime, T: TimeSource, F>(
    outcome: &mut DriverLoopOutcome,
    actions: &SessionLinkActions<R, T>,
    on_event: &mut F,
) where
    F: crate::driver_loop::EventSink + ?Sized,
{
    #[cfg(feature = "routing-namespace")]
    actions.apply_namespace_ingress(outcome);
    #[cfg(not(feature = "routing-namespace"))]
    let _ = actions;
    if let DriverLoopOutcome::FramePayload {
        messages, reliable, ..
    } = outcome
    {
        let reliable = *reliable;
        messages.retain_mut(|message| admit_message(message, reliable, &mut *on_event));
    }
}

/// What every event of a record walk reports of the message the records came
/// in: a `Frame`'s own SN, reliability and priority, and whether it carried an
/// extension chain, or those of the fragment that completed a reassembled one;
/// and how the walk reads them. Small enough to travel in registers.
#[cfg(feature = "codec-frame")]
#[derive(Clone, Copy)]
pub(crate) struct RecordCarrier {
    reliable: bool,
    sn: u64,
    priority: crate::qos::Priority,
    /// Read only into an owned outcome, which the heap profile alone delivers.
    #[cfg(feature = "alloc")]
    has_ext: bool,
    /// The form each record is read in.
    form: crate::network_message::RecordForm,
    /// Whether the walk may stop before a record the host has no room for (a link that keeps its
    /// datagram).
    may_stop: bool,
}

/// The carrier of a rejoined message's records, where a link's fragments are staged alone
/// (`driver_loop::rejoin_fragment`): the completing fragment's reliability, SN and priority, no
/// extension chain of its own, read in the form a reassembled message is read in and to its end.
#[cfg(all(
    feature = "reassembly",
    not(any(
        all(
            feature = "codec-frame",
            feature = "session-multicast",
            feature = "codec-join",
            feature = "codec-close",
            feature = "storage-profile",
            any(
                all(feature = "session-slot", not(feature = "alloc")),
                all(
                    feature = "session-unicast",
                    feature = "alloc",
                    feature = "rx-lent-control",
                    any(not(feature = "transport-stats"), feature = "reassembly"),
                    not(feature = "routing-namespace"),
                    not(feature = "multicast-declarations"),
                    not(feature = "multicast-ingress-gate")
                )
            )
        ),
        all(
            feature = "codec-frame",
            feature = "session-unicast",
            feature = "storage-profile",
            feature = "rx-lent-control",
            not(all(feature = "alloc", any(test, feature = "routing-namespace")))
        )
    ))
))]
impl RecordCarrier {
    pub(crate) fn rejoined<F: crate::driver_loop::EventSink + ?Sized>(
        reliable: bool,
        sn: u64,
        priority: crate::qos::Priority,
        on_event: &F,
    ) -> Self {
        Self {
            reliable,
            sn,
            priority,
            #[cfg(feature = "alloc")]
            has_ext: false,
            form: form_for(REASSEMBLED_RECORD_FORM, on_event),
            may_stop: false,
        }
    }
}

/// What a `Frame`'s walk does to the outcome its owned record is reported in before the host's
/// ingress and the sink see it: the record counted ([`count_rx_network_messages`]), then the
/// session's namespace stripped off its key (`routing-namespace`), so a policy judges the key
/// the strip made, which is also the key this session's own alias table holds.
#[cfg(all(
    feature = "codec-frame",
    feature = "alloc",
    any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
))]
fn receive_owned<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    outcome: &mut DriverLoopOutcome,
) {
    if let DriverLoopOutcome::FramePayload { messages, .. } = outcome {
        *messages = count_rx_network_messages(actions, core::mem::take(messages));
    }
    #[cfg(feature = "routing-namespace")]
    actions.apply_namespace_ingress(outcome);
}

/// Put the one owned record of a walk into the outcome that reports it. A
/// growable record buffer and the outcome's list trade places, so the buffer's one
/// slot is reused for every record and nothing is allocated here; a fixed buffer
/// has no slot to hand over, so the message is moved into the list (which keeps
/// its room for the rest of the walk's records).
#[cfg(all(
    all(
        feature = "alloc",
        any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
    ),
    feature = "codec-frame",
    not(feature = "bounded-heapless")
))]
fn hand_record_to(
    messages: &mut alloc::vec::Vec<crate::network_message::NetworkMessage>,
    one: &mut crate::network_message::RecordBuf,
) {
    core::mem::swap(messages, one);
}

/// See the growable form. The record buffer holds one message, so the move is one
/// `pop`.
#[cfg(all(
    all(
        feature = "alloc",
        any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
    ),
    feature = "codec-frame",
    feature = "bounded-heapless"
))]
fn hand_record_to(
    messages: &mut alloc::vec::Vec<crate::network_message::NetworkMessage>,
    one: &mut crate::network_message::RecordBuf,
) {
    while let Some(message) = one.pop() {
        messages.push(message);
    }
}

/// Undo [`hand_record_to`] once the outcome has been reported, so the walk's next
/// decode finds its record buffer as it left it: empty, and with its slot.
#[cfg(all(
    all(
        feature = "alloc",
        any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
    ),
    feature = "codec-frame",
    not(feature = "bounded-heapless")
))]
fn take_record_back(
    messages: &mut alloc::vec::Vec<crate::network_message::NetworkMessage>,
    one: &mut crate::network_message::RecordBuf,
) {
    core::mem::swap(messages, one);
}

/// See the growable form: the fixed buffer was emptied by the hand-over, so what
/// is left to do is to drop the reported message and keep the list's room.
#[cfg(all(
    all(
        feature = "alloc",
        any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
    ),
    feature = "codec-frame",
    feature = "bounded-heapless"
))]
fn take_record_back(
    messages: &mut alloc::vec::Vec<crate::network_message::NetworkMessage>,
    _one: &mut crate::network_message::RecordBuf,
) {
    messages.clear();
}

/// Decode `payload`'s records one at a time where they lie and hand each to
/// `on_event` before the next is decoded: a Push lent (`form` permitting) as
/// [`IterationEvent::InPlace`](crate::driver_loop::IterationEvent::InPlace), any
/// other record as a `Poll(FramePayload)` of the one owned message, decoded
/// into `record`. A payload with no record is reported as one `FramePayload`
/// with none, as the copying paths report it.
///
/// `extensions` yields the carrier's own chain, owned; it is asked once, and
/// only when an owned outcome is built. An error, from a record or from the
/// chain, ends the walk after the records before it were handed over.
///
/// What the face the records came by does besides is handed in as columns, so the walk reads no
/// session: `owned` is done to each owned outcome before the sink sees it (a `Frame`'s are
/// counted, a rejoined message's stripped of the routing namespace) and `count` is told the class
/// of each record lent (`transport-stats`).
#[cfg(all(
    feature = "codec-frame",
    not(all(
        feature = "rx-lent-control",
        not(all(feature = "alloc", any(test, feature = "routing-namespace")))
    ))
))]
pub(crate) fn walk_records_in_place<F: crate::driver_loop::EventSink + ?Sized>(
    payload: &[u8],
    carrier: RecordCarrier,
    #[cfg(all(
        feature = "alloc",
        any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
    ))]
    extensions: &mut dyn FnMut() -> Result<
        alloc::vec::Vec<wz_codecs::ext_entry::ExtEntryOwned>,
        crate::parse_error::InboundParseError,
    >,
    #[cfg(all(
        feature = "alloc",
        any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
    ))]
    owned: &mut dyn FnMut(&mut DriverLoopOutcome),
    #[cfg(all(feature = "transport-stats", feature = "alloc"))] count: &mut dyn FnMut(
        &crate::network_message::RecordClass<'_>,
    ),
    record: &mut crate::network_message::RecordBuf,
    on_event: &mut F,
) -> Result<(usize, bool), crate::parse_error::InboundParseError> {
    use crate::driver_loop::IterationEvent;
    #[cfg(all(
        feature = "alloc",
        any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
    ))]
    use crate::network_message::WalkedRecord;
    #[cfg(feature = "alloc")]
    let RecordCarrier {
        reliable,
        sn,
        priority,
        has_ext,
        form,
        may_stop,
    } = carrier;
    // A build with no allocator delivers no owned outcome, so it has no use for the
    // frame's own extension flag.
    #[cfg(not(feature = "alloc"))]
    let RecordCarrier {
        reliable,
        sn,
        priority,
        form,
        may_stop,
    } = carrier;
    #[cfg(feature = "alloc")]
    let empty = |extensions| DriverLoopOutcome::FramePayload {
        reliable,
        sn,
        messages: crate::driver_loop::FrameRecords::new(),
        has_ext,
        extensions,
        priority,
    };
    #[cfg(all(
        feature = "alloc",
        any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
    ))]
    let mut outcome: Option<DriverLoopOutcome> = None;
    let mut dispatched = false;
    let walked = crate::network_message::try_for_each_record_while(
        payload,
        record,
        form,
        |one| {
            // A build with no owned record walks none: every one is lent.
            #[cfg(all(
                not(all(
                    feature = "alloc",
                    any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
                )),
                any(
                    feature = "codec-push",
                    feature = "codec-request",
                    feature = "codec-response",
                    feature = "rx-lent-control"
                )
            ))]
            crate::driver_loop::report_lent_record(
                one,
                reliable,
                sn,
                priority,
                #[cfg(all(
                    feature = "codec-frame",
                    feature = "session-multicast",
                    feature = "alloc",
                    feature = "codec-declare",
                    feature = "session-unicast",
                    feature = "rx-lent-control",
                    any(not(feature = "transport-stats"), feature = "reassembly"),
                    not(feature = "routing-namespace"),
                    not(feature = "multicast-declarations"),
                    not(feature = "multicast-ingress-gate"),
                    feature = "codec-join",
                    feature = "codec-close",
                    feature = "storage-profile"
                ))]
                None,
                on_event,
            );
            // ... and one with no owned record and no lent kind walks no record at all.
            #[cfg(all(
                not(all(
                    feature = "alloc",
                    any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
                )),
                not(any(
                    feature = "codec-push",
                    feature = "codec-request",
                    feature = "codec-response",
                    feature = "rx-lent-control"
                ))
            ))]
            let _ = one;
            #[cfg(all(
                feature = "alloc",
                any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
            ))]
            match one {
                WalkedRecord::Owned(one) => {
                    let outcome = match &mut outcome {
                        Some(outcome) => outcome,
                        None => outcome.insert(empty(extensions()?)),
                    };
                    if let DriverLoopOutcome::FramePayload { messages, .. } = outcome {
                        hand_record_to(messages, one);
                    }
                    // What the face does to an owned record (its count, the namespace strip)
                    // comes first, then the host's ingress, asked of an owned record here as of a
                    // lent one in `report_lent_record`: a record the strip or the ingress refuses
                    // is handed nowhere.
                    owned(outcome);
                    let handed = match outcome {
                        DriverLoopOutcome::FramePayload { messages, .. } => {
                            messages.first_mut().is_some_and(|message| {
                                admit_message(message, reliable, &mut *on_event)
                            })
                        }
                        _ => true,
                    };
                    if handed {
                        on_event.event(IterationEvent::Poll(outcome));
                    }
                    if let DriverLoopOutcome::FramePayload { messages, .. } = outcome {
                        take_record_back(messages, one);
                    }
                }
                // Every lent kind becomes its in-place event in the one place that makes
                // them, shared with the multicast receive path.
                #[cfg(any(
                    feature = "codec-push",
                    feature = "codec-request",
                    feature = "codec-response",
                    feature = "rx-lent-control"
                ))]
                lent => crate::driver_loop::report_lent_record(
                    lent,
                    reliable,
                    sn,
                    priority,
                    #[cfg(all(
                        feature = "codec-frame",
                        feature = "session-multicast",
                        feature = "alloc",
                        feature = "codec-declare",
                        feature = "session-unicast",
                        feature = "rx-lent-control",
                        any(not(feature = "transport-stats"), feature = "reassembly"),
                        not(feature = "routing-namespace"),
                        not(feature = "multicast-declarations"),
                        not(feature = "multicast-ingress-gate"),
                        feature = "codec-join",
                        feature = "codec-close",
                        feature = "storage-profile"
                    ))]
                    None,
                    on_event,
                ),
            }
            dispatched = true;
            // A host with no room for another record ends the walk before the next.
            Ok(!may_stop || on_event.takes_another())
        },
        // A record lent is counted by its class, read off it as it was decoded, as an owned one is
        // counted by `owned`.
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        count,
    );
    // What the host put off for the records it was handed is owed whatever the walk answers.
    on_event.end_records();
    let (read, stopped) = walked?;
    if !dispatched {
        #[cfg(all(
            feature = "alloc",
            any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
        ))]
        on_event.event(IterationEvent::Poll(&empty(extensions()?)));
        // The frame's own chain is not owned where no record is: the empty batch
        // carries none.
        #[cfg(all(
            feature = "alloc",
            not(all(
                feature = "alloc",
                any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
            ))
        ))]
        on_event.event(IterationEvent::Poll(&empty(alloc::vec::Vec::new())));
        // A frame with no record to deliver is a frame the session read and has
        // nothing to hand on; the heap profile's empty batch, without the batch.
        #[cfg(not(feature = "alloc"))]
        on_event.event(IterationEvent::Poll(&DriverLoopOutcome::EmptyFrame {
            reliable,
            sn,
            priority,
        }));
    }
    Ok((read, stopped))
}

/// [`walk_records_in_place`] where the build lends every record: the walk of the session's sink
/// (`EventSink::walk_lent`), the one a group's member's records go through as well, handed no
/// member's column. `count` is told the class of each record (`transport-stats`): a `Frame`'s
/// count, a rejoined message's count nothing.
#[cfg(all(
    feature = "codec-frame",
    feature = "rx-lent-control",
    not(all(feature = "alloc", any(test, feature = "routing-namespace")))
))]
fn walk_records_in_place<F: crate::driver_loop::EventSink + ?Sized>(
    payload: &[u8],
    carrier: RecordCarrier,
    #[cfg(all(feature = "transport-stats", feature = "alloc"))] count: &mut dyn FnMut(
        &crate::network_message::RecordClass<'_>,
    ),
    record: &mut crate::network_message::RecordBuf,
    on_event: &mut F,
) -> Result<(usize, bool), crate::parse_error::InboundParseError> {
    // The one form of this build lends every record, which is the form the walk reads in.
    debug_assert!(carrier.form == crate::network_message::RecordForm::LentControl);
    let walk = crate::driver_loop::LentWalk::new(
        payload,
        record,
        carrier.reliable,
        carrier.sn,
        carrier.priority,
        carrier.may_stop,
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        count,
    );
    #[cfg(feature = "alloc")]
    let walk = walk.with_ext(carrier.has_ext);
    on_event.walk_lent(walk)
}

/// The admissible `Fragment` at the front of a unit, staged into its chain's
/// slot from where it lies ([`dispatch_datagram_reassembling`]).
// Cold and out of line: a datagram's unit is a Frame on the traffic's path, and inlined the stage
// of a fragment and the read of the message it completes were part of that path's body.
#[cfg(feature = "reassembly")]
#[cold]
#[inline(never)]
fn fragment_in_place<
    R,
    T,
    const SLOTS: usize,
    const CAP: usize,
    S,
    P,
    F: crate::driver_loop::EventSink + ?Sized,
>(
    unit: &[u8],
    head: crate::inbound::FragmentHead<crate::inbound::InPlaceExtChain>,
    payload_at: usize,
    engine: &mut SessionEngine<R, T>,
    record: &mut crate::network_message::RecordBuf,
    rejoin: &mut Rejoin<'_, R, T, SLOTS, CAP, S, P>,
    on_event: &mut F,
) -> DatagramPath
where
    R: SessionRuntime,
    T: TimeSource,
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers,
{
    let actions = rejoin.actions;
    let now_ms = rejoin.now_ms;
    let priority = head.priority();
    let markers = head.markers();
    let crate::inbound::FragmentHead {
        reliable, sn, more, ..
    } = head;
    // The copying `Fragment` arm's two gates, in its order; a fragment the SN gate drops clears
    // its channel's chain, as the copying loop's report does.
    let reasm = &mut *rejoin.reasm;
    let gates = HeadGates {
        priority,
        reliable,
        sn,
        received_ms: now_ms,
    };
    match admit_head_in_place(unit, actions, engine, gates, on_event) {
        HeadAdmission::Admitted => {}
        HeadAdmission::Dropped => {
            abort_rejected_channel(reasm, actions, priority, reliable);
            return DatagramPath::FragmentInPlace;
        }
        HeadAdmission::Ended => return DatagramPath::FragmentInPlace,
    }
    on_event.fragment(crate::driver_loop::InPlaceFragment::of_head(
        unit, payload_at, &head,
    ));
    // The chain key's peer half, for a Router whose key keeps one, copied out of the facts first:
    // the Router delivers a completed chain from inside the ingest, and what the delivery
    // dispatches must not run under the facts' lock. The Router keys a chain on at most this many
    // bytes of the zid. A Router whose key keeps no peer takes no lock for it.
    let mut peer = [0u8; crate::reassembly_dispatch::PEER_KEY_MAX];
    let peer_len = if P::KEYED {
        actions.fact_inbound_peer_zid(|zid| {
            let zid: &[u8] = zid.as_deref().unwrap_or(&[]);
            for (to, from) in peer.iter_mut().zip(zid) {
                *to = *from;
            }
            zid.len().min(crate::reassembly_dispatch::PEER_KEY_MAX)
        })
    } else {
        0
    };
    // What the handshake settled, read off the receive state the admitted Open wrote it in, as
    // the copying loop's report reads it: the markers rule and the SN ring; and the session's
    // configured message bound.
    reasm.set_fragmentation_markers(actions.rx_fragment_markers());
    reasm.set_max_message_bytes(actions.params.link_rx.max_message_size);
    let sn_mask = actions.rx_ring();
    let face = crate::driver_loop::ChainFace::new(
        None,
        // A reassembled message that does not decode is reported and dropped; the session goes
        // on, as on the copying path.
        true,
        // A rejoined message's records count nothing: its fragments were counted as they came.
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        &mut |_: &crate::network_message::RecordClass<'_>| {},
        // The reassembled message's copying path strips the namespace off its outcome before the
        // fan-out; so does this one.
        #[cfg(all(
            all(
                feature = "alloc",
                any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
            ),
            not(any(
                all(
                    feature = "codec-frame",
                    feature = "session-multicast",
                    feature = "codec-join",
                    feature = "codec-close",
                    feature = "storage-profile",
                    any(
                        all(feature = "session-slot", not(feature = "alloc")),
                        all(
                            feature = "session-unicast",
                            feature = "alloc",
                            feature = "rx-lent-control",
                            any(not(feature = "transport-stats"), feature = "reassembly"),
                            not(feature = "routing-namespace"),
                            not(feature = "multicast-declarations"),
                            not(feature = "multicast-ingress-gate")
                        )
                    )
                ),
                all(
                    feature = "codec-frame",
                    feature = "session-unicast",
                    feature = "storage-profile",
                    feature = "rx-lent-control",
                    not(all(feature = "alloc", any(test, feature = "routing-namespace")))
                )
            ))
        ))]
        &mut |_outcome: &mut DriverLoopOutcome| {
            #[cfg(feature = "routing-namespace")]
            actions.apply_namespace_ingress(_outcome);
        },
    );
    let fragment = ReassemblyFragment {
        peer_key: peer.get(..peer_len).unwrap_or_default(),
        reliable,
        sn,
        more: u8::from(more),
        payload: unit.get(payload_at..).unwrap_or_default(),
        priority,
        markers,
    };
    // Where a group's member stages its fragments too, a link's reach the one stage through its
    // sink as an object, as the member's do.
    #[cfg(all(
        feature = "session-unicast",
        feature = "session-multicast",
        feature = "codec-join",
        feature = "codec-close",
        any(
            not(feature = "alloc"),
            all(
                feature = "rx-lent-control",
                not(feature = "routing-namespace"),
                not(feature = "multicast-declarations"),
                not(feature = "multicast-ingress-gate")
            )
        )
    ))]
    crate::driver_loop::rejoin_fragment(
        reasm,
        fragment,
        sn_mask,
        now_ms,
        face,
        Some(record),
        &mut crate::driver_loop::ReadSink::new(false, on_event)
            as &mut dyn crate::driver_loop::EventSink,
    );
    #[cfg(not(all(
        feature = "session-unicast",
        feature = "session-multicast",
        feature = "codec-join",
        feature = "codec-close",
        any(
            not(feature = "alloc"),
            all(
                feature = "rx-lent-control",
                not(feature = "routing-namespace"),
                not(feature = "multicast-declarations"),
                not(feature = "multicast-ingress-gate")
            )
        )
    )))]
    crate::driver_loop::rejoin_fragment(
        reasm,
        fragment,
        sn_mask,
        now_ms,
        face,
        Some(record),
        on_event,
    );
    DatagramPath::FragmentInPlace
}

/// What the in-place receive path reads at the front of a unit: an admissible
/// `Frame`, or (on a path that reassembles) an admissible `Fragment`, each
/// decoded up to its payload, with the offset at which the payload starts; or,
/// on a lean lowlatency session, a unit that is a batch from its first byte.
#[cfg(feature = "codec-frame")]
enum InPlaceUnit {
    Frame(
        crate::inbound::FrameHead<crate::inbound::InPlaceExtChain>,
        usize,
    ),
    #[cfg(feature = "reassembly")]
    Fragment(
        crate::inbound::FragmentHead<crate::inbound::InPlaceExtChain>,
        usize,
    ),
    /// A lean lowlatency unit: the whole unit is the batch.
    #[cfg(feature = "transport-lowlatency")]
    Lean,
}

/// The unit at `unit`'s front when [`dispatch_datagram`] may read it where it
/// lies, a `Fragment` only when `fragments` asks for one (a path that holds a
/// Router to stage it into); otherwise why the unit goes down the copying path.
/// A head that does not decode is also the copying path's: it decodes it again
/// and reports the error the way it always has.
#[cfg(feature = "codec-frame")]
fn in_place_unit<R: SessionRuntime, T: TimeSource>(
    unit: &[u8],
    actions: &SessionLinkActions<R, T>,
    fragments: bool,
) -> Result<InPlaceUnit, CopyReason> {
    use crate::ext_admit::ExtAdmission;
    // The compressed batch is un-wrapped into a buffer of its own: the copying
    // path's.
    #[cfg(feature = "transport-compression")]
    if actions.compresses_batches() {
        return Err(CopyReason::Compressed);
    }
    #[cfg(feature = "transport-lowlatency")]
    if actions.is_lowlatency() && actions.is_established() {
        // The lean transport frames nothing: a unit is a bare network message
        // batch, read in place, or a KeepAlive / Close, which the copying path
        // decodes as it does on any session.
        return if is_lean_network_unit(unit) {
            Ok(InPlaceUnit::Lean)
        } else {
            Err(CopyReason::NotAFrame)
        };
    }
    #[cfg(not(any(feature = "transport-compression", feature = "transport-lowlatency")))]
    let _ = actions;
    if let Some(head) = crate::inbound::parse_frame_in_place(unit) {
        let (head, payload_at) = head.map_err(|_| CopyReason::FrameHeadUndecodable)?;
        return match head.ext_admission() {
            ExtAdmission::Admissible => Ok(InPlaceUnit::Frame(head, payload_at)),
            _ => Err(CopyReason::FrameExtRefused),
        };
    }
    #[cfg(feature = "reassembly")]
    if fragments {
        if let Some(head) = crate::inbound::parse_fragment_in_place(unit) {
            let (head, payload_at) = head.map_err(|_| CopyReason::FragmentHeadUndecodable)?;
            return match head.ext_admission() {
                ExtAdmission::Admissible => Ok(InPlaceUnit::Fragment(head, payload_at)),
                _ => Err(CopyReason::FragmentExtRefused),
            };
        }
    }
    #[cfg(not(feature = "reassembly"))]
    let _ = fragments;
    let fragment = unit.first().map(|h| h & 0x1F) == Some(wz_codecs::wire_const::T_MID_FRAGMENT);
    Err(if fragment {
        CopyReason::Fragment
    } else {
        CopyReason::NotAFrame
    })
}
/// R77/R84 — compare the session's lease baseline against `params.lease` and
/// inject `SessionFsmUnicastEvent::LeaseExpired` when the window has elapsed,
/// so the session-fsm `lease.expired -> Closing(Expired)` transition fires.
/// Generic over `R: SessionRuntime` so the AP tokio loop and the lwIP MCU sync
/// loop share one lease comparator (Stage 4 SSOT). The two baseline stamps are
/// read through `R::with_mutex_mut` — the AP `std::sync::Mutex` and the MCU
/// `critical_section` mutex behind one seam; the reads are SEQUENTIAL, never
/// nested, so the non-reentrant MCU mutex is safe.
///
/// Baseline (R84) = `max(established_at, last_inbound_at)`: the RX-activity
/// stamp resets the window on EVERY successfully parsed inbound message
/// (R311la — zenoh-pico `_received` parity, unicast/rx.c:88; the former
/// KeepAlive-only stamp expired sustained data-only flows), the established
/// stamp covers the pre-first-inbound window so the lease has a defined start
/// at Established entry (session-fsm §2.5). Both `None` -> `NoBaseline` (no
/// FSM mutation).
///
/// The window counts from the end of the millisecond the baseline stamp names, not from the
/// stamp itself: the lease never expires before it has wholly passed since the last receipt,
/// and expires at most a millisecond after (see `lease_deadlines`).
///
/// `now_ms` is parameterised for test determinism; production callers pass
/// `clock.now_monotonic_ms()` (the same epoch `SessionLinkActions::clock`
/// carries). `params.lease_ms` is milliseconds by contract (R311ku —
/// the wire unit is an encode/decode boundary concern, `crate::lease`),
/// matching the `u64` ms scale of the stamps (R294).
///
/// R311kv — the governing window is `min(local, peer-advertised)`:
/// zenoh-pico adopts `min(open._lease, Z_TRANSPORT_LEASE)` when the
/// peer's OPEN arrives (unicast/transport.c:193/269) and expires the
/// session by it (unicast/lease.c:147). The same min(advertised,
/// local-cap) shape the multicast per-peer sweep applies (R311ks);
/// pre-OPEN (`peer_open_lease_ms` empty) the local window governs alone.
///
/// The check is the session FSM's lease monitor, so it runs only while the
/// machine has it started (`start_lease_monitor` on `Established` entry,
/// `stop_lease_monitor` on its exit): otherwise it answers
/// [`LeaseCheckOutcome::NotMonitored`] and raises nothing.
pub fn check_lease_deadline<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
    now_ms: u64,
) -> LeaseCheckOutcome {
    // R311kx — deadline arithmetic shared with the loop wake computation
    // (`lease_wake_deadline`): `deadline = baseline + adopted window`, so
    // "the wake fired" and "the window elapsed" cannot drift apart.
    match lease_deadlines(actions) {
        Some(deadlines) => judge_lease(actions, engine, now_ms, deadlines),
        None if lease_monitored(actions) => LeaseCheckOutcome::NoBaseline,
        None => LeaseCheckOutcome::NotMonitored,
    }
}

/// Judge the lease of `actions`' link at `now_ms` by the deadlines a reader of its stamps found
/// ([`lease_deadlines`]): what [`check_lease_deadline`] does once the monitor runs and a baseline
/// exists, for a driver that read the deadlines to know whether to wake.
pub(crate) fn judge_lease<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
    now_ms: u64,
    deadlines: LeaseDeadlines,
) -> LeaseCheckOutcome {
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    // The watch of the peer's initial declarations first: the wake may be its own, and a sync
    // taken as lost ends the link however long the lease still has.
    // A window that ends a link's sync as empty (an accepted link whose peer began none, under
    // `until-declarations-synced-when-begun`) ends the watch and nothing else.
    #[cfg(feature = "declaration-sync-watch")]
    if deadlines
        .watch
        .is_some_and(|deadline_ms| now_ms >= deadline_ms)
        && actions.expire_declaration_watch() == crate::declaration_sync::WatchExpiry::LosesLink
    {
        engine.process_event(E::LinkLost);
        return LeaseCheckOutcome::DeclarationsStalled;
    }
    // Only the watch asks the actions anything here.
    #[cfg(not(feature = "declaration-sync-watch"))]
    let _ = actions;
    if now_ms >= deadlines.expiry {
        engine.process_event(E::LeaseExpired);
        LeaseCheckOutcome::Expired
    } else {
        LeaseCheckOutcome::WithinLease
    }
}

/// R2678 (`session-close-ingress`) — drain a standing close request and inject
/// `SessionFsmUnicastEvent::SessionClose`, so the session-fsm
/// `session.close -> Closing` transition fires.
///
/// The peer of [`check_lease_deadline`], and deliberately the same shape: a
/// comparator that reads a fact off the shared [`SessionLinkActions`] and
/// raises on the engine the caller owns. Generic over `R: SessionRuntime` for
/// the same reason — the AP tokio loop and the MCU sync loop call this one
/// function, so "a rail message can close a session" means the same thing on
/// both profiles rather than being an AP-only verb.
///
/// Returns whether an event was raised, so a caller can tell "nobody asked"
/// from "asked, and the machine has been told". Draining is take-once
/// ([`SessionLinkActions::take_requested_close`]): the request is consumed here
/// and a later iteration will not re-raise it.
///
/// ⚠ This does NOT wait for the close to complete. `SessionClose` is an input
/// to the machine; the session reaches `Closed` through the ordinary Closing
/// path (the goodbye frame, `ClosingTimeout`, the terminal outcome the loop
/// already returns). A caller that wants to observe the effect must observe the
/// SESSION, not this function's return — which is also why the ingress carries
/// no reply channel: upstream's own admin handler is a Push primitive with no
/// response path, so success is observable as an effect or not at all.
#[cfg(feature = "session-close-ingress")]
pub fn check_requested_close<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
) -> bool {
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    if actions.take_requested_close() {
        engine.process_event(E::SessionClose);
        true
    } else {
        false
    }
}

/// R2922 — raise, as FSM events, every request staged on the session's
/// `OutOfBand` slot: what the session was asked from outside its drive loop.
/// Both drive loops call this at the head of every iteration — the AP tokio
/// loop (`wz_runtime_tokio::session_glue`) and the cooperative MCU pump
/// (`wz_runtime_coop::session_drive`) — and the AP loop also parks on
/// `OutOfBand::signalled`, so a request reaches a loop that is waiting on its
/// link.
///
/// R2922 is also a CORRECTION of [`check_requested_close`]'s own doc, which
/// said both loops called it. Neither did: only tests standing in for the
/// loop called it, so a rail close was staged and never raised on a running
/// session. This is the call the loops make.
///
/// Returns whether an event was raised.
pub fn check_out_of_band<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
) -> bool {
    #[cfg(feature = "session-close-ingress")]
    if check_requested_close(actions, engine) {
        return true;
    }
    // R2923 — a sender's blocking message found no room in `wait_before_close`:
    // the statechart's `tx.congestion.exhaust -> Closed`, which nothing raised
    // before and which, as zenoh 1.10.2 deletes the transport, sends no Close frame.
    if actions.take_congestion_close() {
        use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
        engine.process_event(E::TxCongestionExhaust);
        return true;
    }
    // The peer deleted the transport on another link of this session: this link
    // ends as on a peer Close, without a Close frame of its own.
    #[cfg(feature = "transport-multilink")]
    if actions.take_transport_deleted() {
        use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
        engine.process_event(E::PeerClose);
        return true;
    }
    false
}

/// R2678 (`session-close-ingress`) — the switchboard ingress for session
/// lifetime: an [`crate::switchboard::EventInjector`] that turns a matched row
/// into a close request on [`SessionLinkActions`] instead of into an engine
/// call.
//
// The link is spelled as a FULL PATH rather than `[`EventInjector`]`, which is
// what R2678 wrote and what took `wz-session-core` to 534 broken doc links
// against a budget of 533: the trait lives in `crate::switchboard` and nothing
// brings it into scope here, so the bare label resolved to nothing. The
// explicit-target form `[`EventInjector`](crate::switchboard::EventInjector)`
// would fix it too and is NOT chosen: it is the shape of all 16 `redundant
// explicit link target` errors already in this crate's budget, and it becomes
// one the moment anyone adds a `use` for the trait here.
///
/// This is what lets the session machine be a switchboard target without the
/// matcher and the engine ever being in scope together. Every other injector in
/// the tree wraps an SCE `Engine` (`wz-statechart-bridge`'s `EngineInjector`,
/// the generated per-machine ones); this one wraps the shared bundle, so the
/// keyexpr table, the matcher and the `EventInjector` port are all the ones
/// both profiles already share.
///
/// ⭐ It does NOT carry the event name as a literal. The name is asked of the
/// MACHINE — `StatePolicy::get_event_from_name` on the generated session
/// policy — so the mapping has exactly one definition, the generated one. A
/// second copy of `"session.close"` here is precisely the defect class that
/// open-debt item 777 records: a string agreed between two places by hand stays
/// agreed only until one of them is edited.
/// R2718 — the lifecycle grammar, PARSED:
/// `@/<zid>/<whatami>/session/<verb>/<peer-zid>`.
///
/// ⛔ UNTIL THIS TYPE, THE GRAMMAR WAS PROSE. It was written in the owner's
/// interface decision and repeated in the doc comment above, and MEASURED
/// before this was built: the literal appeared in exactly one doc comment and
/// in test strings, and in no code at all. A `close` row worked because the
/// switchboard PATTERN matched, and nothing ever read the key's structure.
///
/// That is why it has to exist rather than be a convenience. The whole reason
/// the target rides in the key is so "may close session X only" is expressible;
/// but an authority handed a raw `&str` must re-implement this grammar to say
/// which X, so every binder would carry its own copy and they would drift. One
/// definition, and both verbs read it.
///
/// It BORROWS the key rather than owning its parts: the caller already holds
/// the arriving keyexpr for the life of the call, and this crate is `no_std`
/// with `alloc` optional — a parse that allocated five `String`s per inbound
/// command would be the wrong shape for the MCU profile that shares it.
#[cfg(feature = "session-close-ingress")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LifecycleKey<'a> {
    /// The node the command addresses — the `<zid>` chunk.
    pub node_zid: &'a str,
    /// That node's role as the sender spelled it — the `<whatami>` chunk.
    pub whatami: &'a str,
    /// The verb: `close`, and later its siblings.
    pub verb: &'a str,
    /// The verb's argument, for the verbs that take one: `reset`'s
    /// generation, `@/<zid>/<whatami>/session/reset/<generation>/<peer-zid>`
    /// (decision D6 of `docs/session-lifecycle-intent.md`), and the `passive`
    /// of an open, `.../session/open/passive/<peer-zid>` (decision D10).
    /// `None` for every other key.
    pub argument: Option<&'a str>,
    /// WHICH session the verb acts on — the `<peer-zid>` chunk, and the reason
    /// the target is in the key instead of the payload.
    pub peer_zid: &'a str,
}

/// The verb whose key carries an argument, its generation (decision D6): a
/// reset is the one verb that is not idempotent by nature, so a duplicate is
/// told apart by the generation it carries.
#[cfg(feature = "session-close-ingress")]
pub use crate::lifecycle_wire::RESET_VERB;

#[cfg(feature = "session-close-ingress")]
impl<'a> LifecycleKey<'a> {
    /// Parse an arriving keyexpr, or `None` when it is not a lifecycle key.
    ///
    /// Exactly six chunks, `@` first and the literal `session` fourth. A
    /// shorter, longer or differently-shaped key is NOT this grammar, and the
    /// caller refuses rather than guessing — a row's pattern may be a wildcard
    /// that matches keys this grammar does not describe, and admitting one
    /// would hand an authority a target it cannot have read.
    ///
    /// No chunk may be empty: `@//peer/session/close/x` names no node, and a
    /// blank target is the shape most likely to be read as "all of them".
    ///
    /// Decision D6 — `reset` alone takes one more chunk, its generation, between
    /// the verb and the target. Which verb takes an argument is the grammar's,
    /// not the caller's, so a seven-chunk key of any other verb is refused as
    /// one chunk long.
    pub fn parse(keyexpr: &'a str) -> Option<Self> {
        let mut chunks = keyexpr.split('/');
        let at = chunks.next()?;
        let node_zid = chunks.next()?;
        let whatami = chunks.next()?;
        let session = chunks.next()?;
        let verb = chunks.next()?;
        let (argument, peer_zid) = crate::lifecycle_wire::tail_of(verb, chunks)?;
        if at != "@" || session != "session" {
            return None;
        }
        if node_zid.is_empty()
            || whatami.is_empty()
            || verb.is_empty()
            || peer_zid.is_empty()
            || argument.is_some_and(str::is_empty)
        {
            return None;
        }
        Some(Self {
            node_zid,
            whatami,
            verb,
            argument,
            peer_zid,
        })
    }
}

/// R2720 — who can CREATE a session, for the node-scoped half of the grammar.
///
/// ⛔ A SEPARATE PORT FROM THE AUTHORITY AND FROM THE SESSION, and the split is
/// the finding rather than a layering preference. `close` acts on the session
/// the injector already holds — `SessionLinkActions` is right there. `open`'s
/// subject is a session that does not exist, so there is no bundle to ask; and
/// injecting the machine's own `outbound.start` into a RUNNING session is a
/// no-op, because that trigger sits only on the transition out of Init. The
/// collaborator for `open` is therefore node-scoped, and that is why it cannot
/// be the same object.
///
/// MEASURED, which is why this is an `Option` at the injector rather than a
/// required collaborator: AP has both halves of an open already — resolve the
/// key's `peer_zid` through `LinkstateNetwork::node_locators` and dial through
/// `ConnectReconcile::AddNode` — while no MCU crate depends on `wz-routing-graph`
/// at all, and `wz-session-lwip`'s `run_session` drives exactly ONE session
/// whose Acceptor/Initiator role is fixed before the loop starts. A profile
/// with no session manager has nothing to bind here, and forcing it to bind a
/// pretend one would be worse than saying so.
#[cfg(feature = "session-close-ingress")]
pub trait SessionOpener {
    /// Ask for a session to the peer this key names. `true` when the request
    /// was accepted — accepted, not completed: a dial is asynchronous, and this
    /// port answers about the ASK, exactly as the close half answers about the
    /// request rather than about the session having gone.
    fn request_open(&self, key: &LifecycleKey<'_>) -> bool;
}

#[cfg(feature = "session-close-ingress")]
impl<O: SessionOpener + ?Sized> SessionOpener for &O {
    fn request_open(&self, key: &LifecycleKey<'_>) -> bool {
        (**self).request_open(key)
    }
}

#[cfg(feature = "session-close-ingress")]
pub struct SessionLifecycleInjector<'a, R: SessionRuntime, T: TimeSource> {
    actions: &'a SessionLinkActions<R, T>,
    monitor: crate::lifecycle_monitor::Monitor<'a>,
    opener: Option<&'a dyn SessionOpener>,
}

#[cfg(feature = "session-close-ingress")]
impl<'a, R: SessionRuntime, T: TimeSource> SessionLifecycleInjector<'a, R, T> {
    /// Borrow the session's shared bundle as the lifetime-ingress port, the
    /// node's reference monitor (decision D16), which decides whether an
    /// arriving command may run and records the decision, and the opener this
    /// node can create sessions through.
    ///
    /// The monitor is a CONSTRUCTOR parameter, not a setter and not an
    /// `Option`: a host that wires this ingress cannot reach the verb without
    /// having stated who may use it, and a policy that states nobody refuses
    /// everyone.
    ///
    /// `opener` IS an `Option`, because an opener is a CAPABILITY a profile
    /// may genuinely not have (a one-session MCU drive has no session manager
    /// to bind) while a policy is a decision every profile makes. A host with
    /// no opener binds no open verb, and the monitor refuses it as not bound.
    pub fn new(
        actions: &'a SessionLinkActions<R, T>,
        monitor: crate::lifecycle_monitor::Monitor<'a>,
        opener: Option<&'a dyn SessionOpener>,
    ) -> Self {
        Self {
            actions,
            monitor,
            opener,
        }
    }
}

// The `'static` bound is the MACHINE's, not this port's: the generated
// `impl<A: SessionFsmUnicastActions + 'static> StatePolicy for
// SessionFsmUnicastPolicy<A>` is what makes `get_event_from_name` reachable, so
// naming that policy costs `T: 'static`. It sits on THIS impl rather than on
// the struct (R311y503's shape) so only the path that asks the machine pays it
// -- and it costs nothing in practice, because anything holding a session
// engine already satisfies it.
#[cfg(feature = "session-close-ingress")]
impl<R: SessionRuntime, T: TimeSource + 'static> crate::switchboard::EventInjector
    for SessionLifecycleInjector<'_, R, T>
{
    /// ⛔ THE SIGNAL SHAPE CANNOT CLOSE, and the emptiness is the gate rather
    /// than an omission. This shape is handed a name and nothing else, so an
    /// impl reading it cannot know WHICH session the request names and
    /// therefore cannot ask whether that one may be closed. Closing anyway
    /// would answer a destructive verb for a request nobody was able to judge.
    ///
    /// R2678 closed the session from here. That was the defect this residual
    /// names: the verb was reachable through the name alone.
    ///
    /// A close that arrives this way is a MISREGISTRATION, not a refusal — the
    /// row was registered with `register` where it needed `register_command` —
    /// so it is logged. The observable stays "nothing happened", because a
    /// refusal on this port is observable only as the absence of the effect and
    /// a second spelling of silence would be a different answer.
    fn inject(&mut self, event_name: &str, _event_data: &str) {
        use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
        use sce_rust_runtime::StatePolicy;
        type P<R2, T2> = SessionFsmUnicastPolicy<SessionActionsBinding<R2, T2>>;
        if <P<R, T> as StatePolicy>::get_event_from_name(event_name) == Some(E::SessionClose) {
            crate::diag_warn!(
                "SessionLifecycleInjector: a session-close event arrived on the SIGNAL \
                 path, which carries no keyexpr and so cannot be authorised; the row is \
                 ignored. Register it with `SwitchboardRegistry::register_command`."
            );
        }
    }

    /// A name the session machine reads as `SessionClose`, on a keyexpr the
    /// node's monitor permits to the peer this session proved, becomes a close
    /// request. Every other name is ignored,
    /// exactly as `Engine::raise_external_by_name` graceful-ignores a name
    /// outside the document's enum.
    ///
    /// The return value is the EFFECT, not the arrival: a refused command
    /// reports `false`, so the dispatch count a caller reads does not rise and
    /// "nothing happened" is what a refusal looks like from every side.
    fn inject_command(&mut self, event_name: &str, keyexpr: &str) -> bool {
        use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
        use sce_rust_runtime::StatePolicy;
        type P<R2, T2> = SessionFsmUnicastPolicy<SessionActionsBinding<R2, T2>>;
        let event = <P<R, T> as StatePolicy>::get_event_from_name(event_name);
        // The machine's own mapping decides which verb a row carries: neither
        // name is spelled here, for the reason open-debt item 777 records.
        if event != Some(E::SessionClose) && event != Some(E::OutboundStart) {
            return false;
        }
        // R2718 — A KEY THAT IS NOT THIS GRAMMAR IS REFUSED, not passed on. A
        // row's pattern can be a wildcard, so matching does not make the
        // arriving key a lifecycle key; and an authority handed one it cannot
        // parse would be answering about a target it never read.
        let Some(key) = LifecycleKey::parse(keyexpr) else {
            crate::diag_warn!(
                "SessionLifecycleInjector: a lifecycle row matched a key that is \
                 not `@/<zid>/<whatami>/session/<verb>/<peer-zid>`; refusing, because \
                 an authority cannot name a target it cannot read."
            );
            return false;
        };
        // Decision D16: the reference monitor decides the command. The command
        // arrived on THIS session, so its commander is the peer whose zid this
        // session's link PROVED (decisions D1, D2 and D9), and nobody shown when
        // the link proved none: a zid the peer only claims is a claim anyone
        // could make, and judging it would be judging nothing. The verb is the
        // node's when it is bound: a close always, an open only on a host that
        // bound an opener.
        use crate::lifecycle_monitor::{Channel, Decision, Object, Refusal, Request};
        use crate::lifecycle_node::{Commander, Verb};
        let closing = event == Some(E::SessionClose);
        let proven = self.actions.verified_peer_zid();
        let request = Request {
            subject: Commander::of_requester(proven.as_ref()),
            verb: if closing { Verb::Close } else { Verb::Open },
            object: Object {
                peer: key.peer_zid,
                generation: None,
                key: Some(keyexpr),
                digest: None,
            },
            channel: Channel::Push,
        };
        let bound = closing || self.opener.is_some();
        match self.monitor.decide(bound, &request) {
            Decision::Permit(_) => {}
            // Said, for the reason the misregistration arm above is said: from
            // outside a refusal looks like nothing happening.
            Decision::Deny(Refusal::Unproven) => {
                crate::diag_warn!(
                    "SessionLifecycleInjector: a lifecycle command arrived from a peer \
                     whose zid no secure channel proved; refusing. Lifecycle verbs \
                     need a TLS or QUIC link whose peer certificate's key hashes to \
                     the peer's zid (docs/session-lifecycle-intent.md, D1 and D9)."
                );
                return false;
            }
            // A profile with no session manager cannot answer an open, and a
            // node that did nothing would look like one that refused it on
            // policy: the distinction an operator needs.
            Decision::Deny(Refusal::NotBound) => {
                crate::diag_warn!(
                    "SessionLifecycleInjector: an open command arrived and this host bound \
                     no opener, so nothing can create a session here; refusing. A profile \
                     that drives one session with its role fixed at construction has no \
                     session manager to bind."
                );
                return false;
            }
            Decision::Deny(_) => return false,
        }
        if closing {
            self.actions.request_close();
            return true;
        }
        // The open goes to a DIFFERENT collaborator. The session this injector
        // holds is not the one the command is about: `outbound.start` on THIS
        // machine would be a no-op, because that trigger sits only on the
        // transition out of Init. The verb means "bring up a session to the peer
        // this key names", which is the node's work and not this session's.
        match self.opener {
            Some(opener) => opener.request_open(&key),
            None => false,
        }
    }
}

/// Merge two optional baseline stamps to the most recent one — the R84
/// `max(established_at, <activity stamp>)` rule both wake computations
/// apply.
fn max_stamp(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (None, None) => None,
        (Some(x), None) | (None, Some(x)) => Some(x),
        (Some(x), Some(y)) => Some(x.max(y)),
    }
}

/// R311kx — absolute lease-expiry deadline (ms, the shared monotonic
/// epoch): `max(established_at, last_inbound_at) + 1 +
/// adopted_lease_ms`, the window counted from the end of the stamp's
/// millisecond, or `None` pre-Established (no baseline). The wake
/// twin of [`check_lease_deadline`] — both drive loops arm their sleep /
/// busy-poll compare on this value and the comparator re-derives the same
/// deadline at fire time, so the two cannot disagree.
///
/// Closes the R311kw-carried wake-arming gap: the prior loop arming read
/// the inbound stamp alone with the LOCAL `params.lease_ms` window, so an
/// Established peer that never sent anything left the loop blocked on the
/// link poll forever (the R84 `established_at` comparator fallback was
/// unreachable — no wake ever fired to invoke it), and a shorter
/// peer-advertised lease (R311kv min) woke late by the difference.
/// R311la — the inbound stamp is the any-RX `last_inbound_at` (pico
/// `_received` parity), not the former KeepAlive-only slot.
///
/// `None` as well while the link's lease monitor is not running (before
/// `Established`, and after its exit released the monitor): a stamp left
/// from the established window is not a deadline anyone keeps.
///
/// It is also the wake of the no-progress watch of the peer's initial declarations, when that
/// watch runs and ends first (`SessionLinkActions::declaration_watch_deadline`): the comparator
/// that fires on it judges the watch before the lease, so every loop that wakes for the lease
/// keeps the watch with no deadline of its own.
pub fn lease_wake_deadline<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
) -> Option<u64> {
    lease_deadlines(actions).map(LeaseDeadlines::wake)
}

/// What a link's lease is judged by, read from the link's stamps once: the lease's own
/// expiry and, where the build keeps it, the end of the watch of the peer's initial declarations.
/// The wake ([`lease_wake_deadline`]) and the judgement ([`judge_lease`]) read the same value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LeaseDeadlines {
    /// The end of the millisecond of the later of the establishment and the last receipt, plus
    /// the adopted lease.
    expiry: u64,
    /// When the watch of the peer's initial declarations ends, while it runs, in a build that keeps
    /// one (`declaration-sync-watch`).
    #[cfg(feature = "declaration-sync-watch")]
    watch: Option<u64>,
}

impl LeaseDeadlines {
    /// The earlier of the two: when a driver wakes for the lease.
    pub(crate) fn wake(self) -> u64 {
        #[cfg(feature = "declaration-sync-watch")]
        if let Some(watch) = self.watch {
            return self.expiry.min(watch);
        }
        self.expiry
    }
}

/// Whether the session machine runs the lease monitor of `actions`' link.
fn lease_monitored<R: SessionRuntime, T: TimeSource>(actions: &SessionLinkActions<R, T>) -> bool {
    actions
        .link
        .lease_armed
        .load(core::sync::atomic::Ordering::SeqCst)
}

/// [`LeaseDeadlines`] of `actions`' link: `None` while the monitor is not running or no baseline
/// exists. The watch has no deadline without the establishment stamp, which is a baseline itself,
/// so no watch is lost to a `None`.
///
/// One body for the wait and the check of every drive loop (`TransportTimers`), which read it
/// only when a reading no longer holds: inlined, each caller would carry its own copy of the
/// stamps' read and the adopted lease's, and no step between two readings runs it.
#[inline(never)]
pub(crate) fn lease_deadlines<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
) -> Option<LeaseDeadlines> {
    let stamps = actions.link.stamps_while(&actions.link.lease_armed)?;
    // A stamp is a reading, which names the millisecond that has begun, and the receipt may have
    // come anywhere in it: counted from the stamp itself, the lease would expire up to a
    // millisecond before it has passed. It is counted from the end of that millisecond here, where
    // the deadline is read, and not where the stamp is written: the stamp stays the reading, which
    // the keep-alive and the declaration watch count from too, and a receipt costs no more.
    let expiry = max_stamp(stamps.established_at, stamps.last_inbound_at)?
        .saturating_add(1)
        .saturating_add(actions.adopted_lease_ms());
    Some(LeaseDeadlines {
        expiry,
        #[cfg(feature = "declaration-sync-watch")]
        watch: actions.declaration_watch_deadline_after(stamps.established_at),
    })
}

/// R311kx — absolute next keepalive TX deadline (ms): the end of the link's
/// keepalive tick, `max(established_at, keepalive_tick_at) + keepalive_interval_ms`,
/// or `None` pre-Established. The TX-side wake twin of [`lease_wake_deadline`]:
/// the lease deadline watches the PEER's silence, this one watches OURS —
/// zenoh-pico's keep-alive task wakes every
/// `_lease / Z_TRANSPORT_LEASE_EXPIRE_FACTOR` and emits when nothing was
/// transmitted in the window (unicast/lease.c:191), and zenoh's link writer
/// sends one when its tracker of `lease / keep_alive` runs out. The interval
/// is the session's own ([`SessionLinkActions::keepalive_interval_ms`]),
/// because the two divide different leases by different numbers.
///
/// A frame does not move the deadline: it marks the tick as one the line
/// spoke in, and the tick's end reads the mark. So a line that spoke just
/// after a tick began is silent for at most two intervals, which is inside
/// the lease for every division the session offers. A driver with a queue
/// reports its last write, which moves the deadline, as its writer is what
/// speaks.
///
/// The interval is never 0, so a degenerate 0 ms lease does not hot-spin the
/// emitter; the lease comparator expires such a session on its first check
/// regardless.
///
/// `None` whenever the link's keepalive worker is not running: the session
/// FSM starts it on `Established` entry and stops it on the exit, so a
/// session in `Closing` arms no keepalive wake on either drive loop and the
/// tokio pacer ends.
///
/// With `link-wire-reports`, on a link that carries best-effort frames apart
/// (`BoxedLinkDriver::carries_apart`), the earlier of the link's own deadline
/// and its companion's, each by its own clock.
#[cfg(feature = "transport-keepalive")]
pub fn keepalive_wake_deadline<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
) -> Option<u64> {
    keepalive_deadlines(actions)?.earliest()
}

/// The keepalive deadlines of one link: its own, and, when it carries
/// best-effort frames apart, its companion's, which the peer leases on its
/// own. Upstream runs each as a link with its own transmit task, each of which
/// writes a KeepAlive when ITS tracker runs out
/// (`io/zenoh-transport/src/unicast/universal/transport.rs` @
/// `associated_link.start_tx(transport, al_consumer, keep_alive);`), so the
/// traffic of one never stands in for the other's keepalive.
#[cfg(feature = "transport-keepalive")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct KeepaliveDeadlines {
    /// The link's own: `None` before it has a baseline.
    link: Option<u64>,
    /// The companion's: `None` on a link without one.
    #[cfg(feature = "link-wire-reports")]
    companion: Option<u64>,
    /// The start of the link's tick these deadlines were read in, which the judge that ends it
    /// finds unchanged: a second judge of the same tick finds it ended.
    tick: Option<u64>,
}

#[cfg(feature = "transport-keepalive")]
impl KeepaliveDeadlines {
    /// The earlier of the two: when a driver wakes for the keepalive.
    pub(crate) fn earliest(self) -> Option<u64> {
        #[cfg(feature = "link-wire-reports")]
        if let Some(companion) = self.companion {
            return Some(self.link.map_or(companion, |link| link.min(companion)));
        }
        self.link
    }
}

/// [`KeepaliveDeadlines`] of `actions`' link, `None` while its keepalive worker
/// is not running. Out of line for the reason `lease_deadlines` is: the wait and the check
/// read the same deadlines, and only when a reading no longer holds.
#[cfg(feature = "transport-keepalive")]
#[inline(never)]
pub(crate) fn keepalive_deadlines<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
) -> Option<KeepaliveDeadlines> {
    let crate::session_actions::LinkStamps {
        established_at: established,
        keepalive_tick_at: tick,
        ..
    } = actions.link.stamps_while(&actions.link.keepalive_armed)?;
    let interval = actions.keepalive_interval_ms();
    let line = max_stamp(established, tick);
    // A driver whose hand-over is its write has every frame mark the tick (`emit_on_link`), so
    // the establishment and the tick are all the speech its line has, and no clock is read.
    #[cfg(not(feature = "link-wire-reports"))]
    let link = line.map(|b| b.saturating_add(interval));
    #[cfg(feature = "link-wire-reports")]
    let (link, companion) = {
        let now = actions.clock.now_monotonic_ms();
        // A driver with a queue between hand-over and write reports when its writer last
        // finished a write, and that is when the line spoke (its data frames never mark the
        // tick, `emit_on_link`). Folded in as a stamp on the session's clock: the driver answers
        // an elapsed time, so the two clocks need no common epoch.
        let driver = actions.link.tx.link_driver();
        let written = if BoxedLinkDriver::reports_wire_writes(driver) {
            BoxedLinkDriver::ms_since_wire_write(driver).map(|ago| now.saturating_sub(ago))
        } else {
            None
        };
        let link = max_stamp(line, written).map(|b| b.saturating_add(interval));
        // The companion's line is its own last write and nothing the session marks: its frames
        // never mark the link's tick (`emit_on_link`), and the link's never stand in for it.
        let class = crate::reliability::Reliability::BestEffort;
        let companion = if BoxedLinkDriver::carries_apart(driver, class) {
            let written = BoxedLinkDriver::ms_since_wire_write_for(driver, class)
                .map(|ago| now.saturating_sub(ago));
            max_stamp(established, written).map(|b| b.saturating_add(interval))
        } else {
            None
        };
        (link, companion)
    };
    Some(KeepaliveDeadlines {
        link,
        #[cfg(feature = "link-wire-reports")]
        companion,
        tick,
    })
}

/// R311kx — run one keepalive TX deadline check: when the link's keepalive
/// worker is running, the transport is live, and the link's keepalive tick
/// has run out ([`keepalive_wake_deadline`]), end the tick and emit one
/// KeepAlive through [`SessionLinkActions::send_keep_alive`] if the line did
/// not speak in it; the next tick starts at `now_ms`. The TX-emitter
/// closure of the R311kv asymmetry: without it a wz node publishing
/// nothing fell silent for its whole advertised lease and the peer
/// expired it (zenoh-pico's keep-alive task is the reference,
/// unicast/lease.c:172-214).
///
/// Shared by both drive loops (the AP `tokio::select!` sleep arm and the
/// lwIP busy-poll compare), exactly as [`check_lease_deadline`] is. No
/// FSM access — a KeepAlive emit is not a session-state trigger.
///
/// With `link-wire-reports`, on a link that carries best-effort frames apart, the companion's
/// deadline is checked as well, and its KeepAlive goes on the companion alone
/// (`BoxedLinkDriver::carries_apart`).
#[cfg(feature = "transport-keepalive")]
pub fn check_keepalive_deadline<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    now_ms: u64,
) -> crate::lease::KeepAliveCheckOutcome {
    // `None`: the worker is not running, never started or stopped by the
    // machine's exit from Established.
    keepalive_deadlines(actions)
        .map_or(crate::lease::KeepAliveCheckOutcome::Inactive, |deadlines| {
            judge_keepalive(actions, now_ms, deadlines)
        })
}

/// Judge the keepalive of `actions`' link at `now_ms` by the deadlines a reader of its stamps
/// found ([`keepalive_deadlines`]): what [`check_keepalive_deadline`] does once the worker runs,
/// for a driver that read the deadlines to know whether to wake.
#[cfg(feature = "transport-keepalive")]
pub(crate) fn judge_keepalive<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    now_ms: u64,
    deadlines: KeepaliveDeadlines,
) -> crate::lease::KeepAliveCheckOutcome {
    use crate::lease::KeepAliveCheckOutcome as K;
    if !actions.link.tx.transport_available.is_open() || deadlines.earliest().is_none() {
        return K::Inactive;
    }
    let due = |deadline: Option<u64>| deadline.is_some_and(|at| now_ms >= at);
    let mut emitted = false;
    // The tick ends once: only if it is still the tick the deadlines were read in, in one
    // compare-and-swap of its stamp, so the tokio pacer beside the loop cannot answer it twice.
    let tick_ended = due(deadlines.link) && actions.link.end_keepalive_tick(deadlines.tick, now_ms);
    if tick_ended {
        let spoke = &actions.link.tx.spoke;
        // zenoh-pico's order (`src/transport/unicast/lease.c`): a keepalive only for a tick
        // the line was silent in, and the flag cleared after it, so the keepalive's own mark
        // does not count as speech in the next tick.
        if !spoke.swap(false, core::sync::atomic::Ordering::Relaxed) {
            actions.send_keep_alive();
            spoke.store(false, core::sync::atomic::Ordering::Relaxed);
            emitted = true;
        }
    }
    // Each line by its own clock: the companion's keepalive goes when its own
    // deadline passes, whether or not the link's did.
    #[cfg(feature = "link-wire-reports")]
    if due(deadlines.companion) {
        actions.send_keep_alive_apart(crate::reliability::Reliability::BestEffort);
        emitted = true;
    }
    if emitted {
        K::Emitted
    } else {
        K::WithinInterval
    }
}

/// The FSM engine [`new_session_engine`] yields, named once here.
///
/// R2364 — the alias exists because a driver that wants to STORE the engine
/// (rather than hold it in a local of an inference-typed `let`) has to write
/// the type out, and writing it out names `sce_rust_runtime::Engine`. That is
/// a dependency the AP profile happens to carry and the MCU session shell
/// (`wz-session-lwip`) does not: it reaches the engine only through this
/// crate's factory. Adding the sce dep to a crate that names no other sce
/// item, purely to spell a return type, would be a dependency edge bought
/// for a syntax problem. The alias lets any driver on any profile store the
/// engine with the dep graph unchanged, which is what the MCU
/// `SessionPump` does.
///
/// It is also the one name the transport gives its session machine: every function of the receive
/// takes the machine as this type, and reaches it by the calls a step of any form answers
/// (`process_event`, `get_current_state`, `is_in_final_state`, `initialize`). A form of the
/// machine the generator writes as a step over the same actions trait
/// ([`SessionFsmUnicastActions`], which [`SessionActionsBinding`] implements) replaces this
/// definition and the two constructors below, and nothing else.
pub type SessionEngine<R, T> = Engine<SessionFsmUnicastPolicy<SessionActionsBinding<R, T>>>;

/// Build a session [`Engine`] over the generated engine-free
/// [`SessionFsmUnicastPolicy`], parameterised over a [`SessionActionsBinding`]
/// wrapping a clone of `actions`. Generic over `R: SessionRuntime` so the AP
/// tokio loop and the lwIP MCU sync loop construct the FSM engine the same way
/// (Stage 4b SSOT — wz-runtime-tokio's `new_session_engine<T>` delegates here).
/// The caller retains `actions` (to read trace / observe link state) and drives
/// the returned engine with `dispatch_link_event` / `check_lease_deadline`.
/// `entropy` is the session's one source, which the binding draws each InitAck's
/// cookie nonce and challenges from ([`SessionRuntime::EntropyDraw`]).
///
/// docs/adr/0038 — the policy is built with `new` in a build whose binding
/// performs every duty and with `new_simulated` in one that compiles a duty
/// body out, by [`SESSION_HOST_REALIZATION`]: a build is never refused for the
/// features it left out, and a build that has them all is still held, at
/// compile time, to a binding that declares it performs.
pub fn new_session_engine<R: SessionRuntime, T: TimeSource>(
    actions: &R::ActionsHandle<T>,
    entropy: R::EntropyDraw,
) -> SessionEngine<R, T> {
    // `SessionActionsBinding.inner` is private to this crate; construct through
    // the pub `::new` constructor (mirrors the AP `new_session_engine`).
    let binding = SessionActionsBinding::new(actions.clone(), entropy);
    Engine::new(PolicyConstructor::<BINDING_PERFORMS>.build(binding))
}

/// [`new_session_engine`] built inside `slot`: the same engine, written where it will live, so a
/// caller that keeps it in a cell of a table never holds all of it (1 KB and more on the fixed
/// client) on its own stack. The slot may be uninitialised; whatever it held is not dropped.
pub fn new_session_engine_in<'s, R: SessionRuntime, T: TimeSource>(
    slot: &'s mut core::mem::MaybeUninit<SessionEngine<R, T>>,
    actions: &R::ActionsHandle<T>,
    entropy: R::EntropyDraw,
) -> &'s mut SessionEngine<R, T> {
    let binding = SessionActionsBinding::new(actions.clone(), entropy);
    Engine::new_in_place(slot, PolicyConstructor::<BINDING_PERFORMS>.build(binding))
}

/// The events that start the session machine in its accepting role: `inbound.start` in a build with
/// `session-unicast-accept`, and none without it, where the machine has no accepting role to
/// start (the feature gates that role's states and events in `session_fsm_unicast.scxml`). A
/// caller that activates an acceptor in such a build gets a machine that stays in `Init`.
///
/// The one place the answer is stated, so a runtime that starts sessions does not guess the
/// feature state of this crate from its own manifest.
pub fn acceptor_activation() -> &'static [crate::session_fsm_unicast::SessionFsmUnicastEvent] {
    #[cfg(feature = "session-unicast-accept")]
    {
        &[crate::session_fsm_unicast::SessionFsmUnicastEvent::InboundStart]
    }
    #[cfg(not(feature = "session-unicast-accept"))]
    {
        &[]
    }
}

/// [`SESSION_HOST_REALIZATION`] as the constructor choice it makes.
const BINDING_PERFORMS: bool = SESSION_HOST_REALIZATION.is_performing();

/// Chooses the generated policy's constructor by a constant, so that only the
/// chosen one is ever instantiated. Naming `SessionFsmUnicastPolicy::new` in a
/// branch not taken would still evaluate its compile-time refusal for a
/// simulating binding, which is why this is a type and not an `if`.
struct PolicyConstructor<const PERFORMS: bool>;

trait BuildSessionPolicy<A: SessionFsmUnicastActions + 'static> {
    fn build(self, actions: A) -> SessionFsmUnicastPolicy<A>;
}

/// The id the unicast session machine is built under (SCE ADR 0045: a machine takes the id its
/// host gives, and the constructor takes an id proven to be an XML Nmtoken when it is compiled,
/// SCE ADR 0073). One constant, so a bad text is a compile error and the check is not in the image.
const UNICAST_SESSION_ID: sce_rust_runtime::helpers::session_id::SessionId =
    sce_rust_runtime::session_id!("wz-session-unicast");

impl<A: SessionFsmUnicastActions + 'static> BuildSessionPolicy<A> for PolicyConstructor<true> {
    fn build(self, actions: A) -> SessionFsmUnicastPolicy<A> {
        SessionFsmUnicastPolicy::new_with_checked_session_id(UNICAST_SESSION_ID, actions)
    }
}

impl<A: SessionFsmUnicastActions + 'static> BuildSessionPolicy<A> for PolicyConstructor<false> {
    fn build(self, actions: A) -> SessionFsmUnicastPolicy<A> {
        SessionFsmUnicastPolicy::new_simulated_with_checked_session_id(UNICAST_SESSION_ID, actions)
    }
}

// ── reassembly-pool drive (reassembly-gated; `reassembly` implies `codec-frame`,
//    so `parse_frame_payload` above is in scope here too) ──
#[cfg(all(feature = "reassembly", feature = "alloc"))]
use crate::driver_loop::reassembled_chain_outcome;
#[cfg(feature = "reassembly")]
use crate::driver_loop::{IterationEvent, ReassemblyDropReason};
#[cfg(feature = "reassembly")]
use crate::reassembly_dispatch::{Fragment as ReassemblyFragment, ReassemblyDispatcher};

/// Report one driver-loop outcome, additionally driving the reassembly pool
/// when the outcome is a `Fragment`. On chain completion the reassembled bytes
/// re-enter `parse_frame_payload`, so the application's per-MID dispatch sees a
/// reassembled message exactly as it sees a `T_MID_FRAME` payload; the
/// resulting `FramePayload` (or `ParseError`) is reported as a second
/// `IterationEvent::Poll`. Non-terminal ingests (Begun / Continued / Aborted /
/// Refused) report only the `Fragment` outcome. The peer ZID (the §2.3 chain
/// key) is copied out of the session's facts (`inbound_peer_zid`) first.
///
/// Generic over the pool dims (`SLOTS` / `CAP`) so the AP (32 / 1 MiB) and MCU
/// (4 / 4096) profiles share one ingest path; the AP host passes its
/// `TokioReassembly`, the MCU loop its `CoopReassembly`.
///
/// A build with no allocator has no `Fragment` outcome to drive the pool with (the
/// fragment is staged where its datagram lies, `fragment_in_place`), so there the
/// outcome is reported and a channel-gate rejection clears its chain, and that is all.
#[cfg(feature = "reassembly")]
pub fn report_outcome_reassembling<R, T, const SLOTS: usize, const CAP: usize, S, P, F>(
    outcome: &DriverLoopOutcome,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    actions: &SessionLinkActions<R, T>,
    now_ms: u64,
    on_event: &mut F,
) where
    R: SessionRuntime,
    T: TimeSource,
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers,
    F: FnMut(IterationEvent<'_, '_>) + ?Sized,
{
    report_outcome_reassembling_with(outcome, reasm, actions, now_ms, &mut |_| {}, on_event);
}

/// [`report_outcome_reassembling`] for a loop that has an INGRESS decorator (the §5.16 policy of
/// a session that enforces one): `ingress` runs on the `FramePayload` a completed fragment chain
/// is turned into, before it is reported.
///
/// That outcome is the SECOND place an owned `FramePayload` is made. The first is the loop's own
/// decode of a whole frame, which the loop hands to its decorator; this one is made in here, from
/// the chain, and without this parameter it reached the application having skipped the
/// decorator, so a policy that denied a key, or capped a payload, held for every put that fit one
/// frame and for none that did not. A size cap is the policy a big payload most needs, and a big
/// payload is the one that is fragmented. The namespace strip right above it in the body is the
/// same shape of obligation, and has been paid here since it was written.
#[cfg(feature = "reassembly")]
pub fn report_outcome_reassembling_with<R, T, const SLOTS: usize, const CAP: usize, S, P, F, H>(
    outcome: &DriverLoopOutcome,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    actions: &SessionLinkActions<R, T>,
    now_ms: u64,
    ingress: &mut H,
    on_event: &mut F,
) where
    R: SessionRuntime,
    T: TimeSource,
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers,
    F: FnMut(IterationEvent<'_, '_>) + ?Sized,
    H: FnMut(&mut DriverLoopOutcome) + ?Sized,
{
    on_event(IterationEvent::Poll(outcome));
    if clear_rejected_chain(outcome, reasm, actions) {
        return;
    }
    #[cfg(not(feature = "alloc"))]
    let _ = (now_ms, ingress);
    #[cfg(feature = "alloc")]
    report_fragment_outcome(outcome, reasm, actions, now_ms, ingress, on_event);
}

/// R311ke — a channel-gate rejection clears that channel's in-progress
/// reassembly chain (pico clears the dbuf + state on an out-of-order
/// FRAME or FRAGMENT, rx.c:112-113/166-168): a continuation superseded
/// by the rejection must never complete a chain from mixed generations.
/// Whether `outcome` was such a rejection.
#[cfg(feature = "reassembly")]
fn clear_rejected_chain<R, T, const SLOTS: usize, const CAP: usize, S, P>(
    outcome: &DriverLoopOutcome,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    actions: &SessionLinkActions<R, T>,
) -> bool
where
    R: SessionRuntime,
    T: TimeSource,
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers,
{
    let DriverLoopOutcome::RxSnRejected {
        priority, reliable, ..
    } = outcome
    else {
        return false;
    };
    abort_rejected_channel(reasm, actions, *priority, *reliable);
    true
}

/// End the chain of the channel whose `Frame` or `Fragment` the SN gate dropped: the copying
/// loop's [`clear_rejected_chain`], and the receive in place's at the gate itself.
#[cfg(feature = "reassembly")]
// Out of line: it is the one part of a `Frame`'s dispatch whose body follows the Router's peers
// (`P`), and that dispatch is compiled into the body every datagram runs. Inlined where it is
// small (a Router of one peer's reads no zid), it gives the frame path around it, the same code
// whatever `P`, other registers and another block order: instructions on every message for an
// arm that runs only for a frame the gate dropped. A call keeps that body the same for every `P`.
#[inline(never)]
fn abort_rejected_channel<R, T, const SLOTS: usize, const CAP: usize, S, P>(
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    actions: &SessionLinkActions<R, T>,
    priority: crate::qos::Priority,
    reliable: bool,
) where
    R: SessionRuntime,
    T: TimeSource,
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers,
{
    // The zid is copied out: the abort drives the slot's machine, which does not run under the
    // facts' lock. A Router whose key keeps no peer takes no hold of the facts for it.
    let peer = if P::KEYED {
        actions.fact_inbound_peer_zid(|zid_slot| *zid_slot)
    } else {
        None
    };
    // R311y215 (SN-safety F4) — clear only the (peer, reliable, priority)
    // chain the rejected frame's conduit owns, not a sibling priority's.
    reasm.abort_channel(peer.as_deref().unwrap_or(&[]), priority, reliable);
}

/// [`report_outcome_reassembling`] for a receive in place ([`dispatch_datagram_reassembling`],
/// and what it parked, `dispatch_parked_in_place`): the outcome reported, and a channel-gate
/// rejection clears that channel's chain. Such a receive stages every fragment where its datagram
/// lies, so no outcome of it carries a `Fragment`, but one read out of a compressed batch, which
/// the copying path inflated: only a build that compresses drives the pool from an outcome here,
/// and one that does not links no decode of a reassembled chain into owned messages through it.
#[cfg(feature = "reassembly")]
pub fn report_outcome_in_place<R, T, const SLOTS: usize, const CAP: usize, S, P, F>(
    outcome: &DriverLoopOutcome,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    actions: &SessionLinkActions<R, T>,
    now_ms: u64,
    on_event: &mut F,
) where
    R: SessionRuntime,
    T: TimeSource,
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers,
    F: FnMut(IterationEvent<'_, '_>) + ?Sized,
{
    #[cfg(all(feature = "alloc", feature = "transport-compression"))]
    report_outcome_reassembling(outcome, reasm, actions, now_ms, on_event);
    #[cfg(not(all(feature = "alloc", feature = "transport-compression")))]
    {
        let _ = now_ms;
        on_event(IterationEvent::Poll(outcome));
        clear_rejected_chain(outcome, reasm, actions);
    }
}

/// The `Fragment` half of [`report_outcome_reassembling`]: drive the pool with the
/// fragment an owned outcome carries, and report what completed or was dropped.
#[cfg(all(feature = "reassembly", feature = "alloc"))]
fn report_fragment_outcome<R, T, const SLOTS: usize, const CAP: usize, S, P, F, H>(
    outcome: &DriverLoopOutcome,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    actions: &SessionLinkActions<R, T>,
    now_ms: u64,
    ingress: &mut H,
    on_event: &mut F,
) where
    R: SessionRuntime,
    T: TimeSource,
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers,
    F: FnMut(IterationEvent<'_, '_>) + ?Sized,
    H: FnMut(&mut DriverLoopOutcome) + ?Sized,
{
    let DriverLoopOutcome::Fragment {
        reliable,
        sn,
        more,
        payload,
        priority,
        markers,
        ..
    } = outcome
    else {
        return;
    };
    // R311y578 — arm the chain-boundary rules from the NEGOTIATED protocol
    // patch level before the fragment is classified. zenoh re-reads
    // `config.patch.has_fragmentation_markers()` per fragment
    // (`unicast/universal/rx.rs:155`); wz reads the settled session value,
    // which is why this is a bool write and not a negotiation.
    // The settled level is the receive state's, written when the Open was admitted, read here
    // under no lock with the ring the SN gates hold. The peer's zid (the chain key's peer half)
    // is copied out of the facts: the ingest drives the slot's machine and decodes a completed
    // chain, neither of which runs under the facts' lock. A Router whose key keeps no peer reads
    // none.
    let peer = if P::KEYED {
        actions.fact_inbound_peer_zid(|zid| *zid)
    } else {
        None
    };
    reasm.set_fragmentation_markers(actions.rx_fragment_markers());
    // The session's `transport/link/rx/max_message_size`, from its own
    // configuration rather than the host's Router construction, so every host
    // that drives a unicast session applies it.
    reasm.set_max_message_bytes(actions.params.link_rx.max_message_size);
    let sn_mask = actions.rx_ring();
    let mut completed: Option<DriverLoopOutcome> = None;
    // ARCHITECTURE section 9.3 -- the completed chain is LENT out of the
    // arena when it can be, so the reassembled message is decoded where its
    // fragments were staged and nothing copies it a second time.
    let ingest_outcome = reasm.ingest_lending(
        ReassemblyFragment {
            peer_key: peer.as_deref().unwrap_or(&[]),
            reliable: *reliable,
            sn: *sn,
            more: u8::from(*more),
            payload: payload.as_slice(),
            // R311y215 — key the chain by (peer, reliable, priority).
            priority: *priority,
            // R311y578 — the `0x2 First` / `0x3 Drop` markers this
            // fragment carried; honoured iff the level armed above says
            // the peer emits them.
            markers: *markers,
        },
        sn_mask,
        now_ms,
        |chain| {
            // R311y221 — the reassembled whole-frame carries the chain's
            // band (the `(peer, reliable, priority)` key above), so a
            // fragmented prioritized Put delivers on the same band a
            // single-frame Put would.
            completed = Some(reassembled_chain_outcome(*reliable, *sn, *priority, chain));
        },
    );
    // The chain this fragment ended besides its own (a `0x2 First` restart, or
    // an eviction from a full pool) ended before the fragment's chain was
    // delivered, so it is reported first.
    if let Some(displaced) = reasm.displaced_by_last_ingest() {
        on_event(IterationEvent::ReassemblyDropped(
            ReassemblyDropReason::from_displaced(displaced),
        ));
    }
    if let Some(o) = completed {
        // §5.21 routing-namespace — strip the REASSEMBLED FramePayload (the
        // second owned-outcome mint point) before its observer fan-out, the
        // counterpart of the direct-outcome strip in
        // `drive_session_until_terminal`. A whole-frame FramePayload is stripped
        // by the caller; a fragment chain completes here, so its synthesized
        // FramePayload would otherwise reach the app un-stripped.
        let mut o = o;
        #[cfg(feature = "routing-namespace")]
        actions.apply_namespace_ingress(&mut o);
        // Then the loop's ingress decorator, in the order the loop applies the two to a whole
        // frame: a policy governs the keyexpr the namespace strip produced.
        ingress(&mut o);
        on_event(IterationEvent::Poll(&o));
    }
    // A terminal non-completion ingest — an out-of-order / capacity-overflow
    // Abort, or a per-peer-quota / pool-exhaustion Refusal — is otherwise
    // silent. Surface it (mapped to the feature-independent observer reason)
    // so the application can observe a malformed or abusive fragment stream
    // (the drop counterpart of the FramePayload completion).
    if let Some(reason) = ReassemblyDropReason::from_ingest(ingest_outcome) {
        on_event(IterationEvent::ReassemblyDropped(reason));
    }
}

// R311mh — `sweep_reporting` relocated to `crate::reassembly_dispatch`: it is a
// pure reassembly helper (no unicast actions / runtime generic, unlike its
// ingest twin `report_outcome_reassembling`), so housing it in this
// session-unicast-gated module wrongly coupled the multicast sweep SSOT to
// `session-unicast`. It now lives next to `ReassemblyDispatcher`.

// R2718 — the lifecycle grammar's own arms. They live beside the parser rather
// than in the tokio witness because the grammar is `wz-session-core`'s: both
// profiles read it, and a test that needed a session engine could only ever run
// on the one that has a tokio runtime.
#[cfg(all(test, feature = "session-close-ingress"))]
mod lifecycle_key_tests {
    use super::LifecycleKey;

    const WELL_FORMED: &str = "@/node-a/peer/session/close/peer-b";

    #[test]
    fn a_well_formed_key_yields_every_chunk() {
        let key = LifecycleKey::parse(WELL_FORMED).expect("parses");
        assert_eq!(key.node_zid, "node-a");
        assert_eq!(key.whatami, "peer");
        assert_eq!(key.verb, "close");
        // The TARGET is the point of the whole grammar: this is the chunk that
        // makes "may close session X only" expressible.
        assert_eq!(key.peer_zid, "peer-b");
    }

    // Each arm changes ONE thing about the well-formed key, so a refusal is
    // attributable to the chunk it names and not to the shape in general.
    #[test]
    fn a_key_that_is_not_this_grammar_is_refused() {
        for (why, keyexpr) in [
            ("no leading @", "x/node-a/peer/session/close/peer-b"),
            ("not the session plane", "@/node-a/peer/config/close/peer-b"),
            ("one chunk short", "@/node-a/peer/session/close"),
            ("one chunk long", "@/node-a/peer/session/close/peer-b/extra"),
            ("empty target", "@/node-a/peer/session/close/"),
            ("empty node", "@//peer/session/close/peer-b"),
            ("empty verb", "@/node-a/peer/session//peer-b"),
        ] {
            assert!(
                LifecycleKey::parse(keyexpr).is_none(),
                "{why}: `{keyexpr}` must not parse as a lifecycle key"
            );
        }
        // ANTI-VACUITY: the key every arm above was derived from DOES parse, so
        // the refusals are about what each one changed rather than about the
        // parser refusing everything.
        assert!(LifecycleKey::parse(WELL_FORMED).is_some());
    }

    // The verb chunk is READ, not assumed: a sibling verb on the same grammar
    // parses, which is what lets `open` join `close` on one door.
    #[test]
    fn the_verb_is_a_chunk_rather_than_a_constant() {
        let close = LifecycleKey::parse("@/node-a/peer/session/close/peer-b").expect("close");
        let open = LifecycleKey::parse("@/node-a/peer/session/open/peer-b").expect("open");
        assert_eq!(close.verb, "close");
        assert_eq!(open.verb, "open");
        assert_eq!(close.peer_zid, open.peer_zid);
        assert_eq!(close.argument, None);
    }

    // Decision D6 — `reset` alone carries its generation between the verb and
    // the target; a reset without one, or with an empty one, is not the grammar.
    #[test]
    fn a_reset_carries_its_generation_and_no_other_verb_carries_one() {
        let reset = LifecycleKey::parse("@/node-a/peer/session/reset/7/peer-b").expect("reset");
        assert_eq!(reset.verb, "reset");
        assert_eq!(reset.argument, Some("7"));
        assert_eq!(reset.peer_zid, "peer-b");
        for keyexpr in [
            "@/node-a/peer/session/reset/peer-b",
            "@/node-a/peer/session/reset//peer-b",
            "@/node-a/peer/session/reset/7/peer-b/extra",
            "@/node-a/peer/session/close/7/peer-b",
        ] {
            assert!(
                LifecycleKey::parse(keyexpr).is_none(),
                "`{keyexpr}` must not parse as a lifecycle key"
            );
        }
    }
}

// The participant seam of the mandatory-extension rule for the network messages:
// the one function every receive path of a framed batch goes through refuses a
// batch whose message holds an extension it does not define, with the M bit set,
// and passes the same batch with the bit clear
// (`commons/zenoh-codec/src/common/extension.rs` @ `if u.is_mandatory() {`).
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-frame",
    feature = "codec-push"
))]
mod mandatory_extension_seam_tests {
    use super::*;
    use crate::wire::parts::{ExtEntryOwned, ExtEntryOwnedVariant};
    use wz_codecs::ext_unit::ExtUnit;
    use wz_codecs_test_support::TestWire as _;

    /// A Push whose Put carries one UNIT extension with `header`.
    fn push_with_put_ext(header: u8) -> alloc::vec::Vec<u8> {
        let mut push = crate::push_build::build_push_literal("k", b"v").unwrap();
        match &mut push.body {
            crate::wire::PushOwnedVariant::CodecZenohMsgPut(put) => {
                // The chain's `Z` flag on the Put header follows the chain.
                crate::put_payload::set_chain(
                    put,
                    [ExtEntryOwned {
                        header,
                        body: ExtEntryOwnedVariant::CodecZenohExtUnit(ExtUnit::default()),
                    }],
                )
                .unwrap();
            }
            other => panic!("a literal push carries a Put, got {other:?}"),
        }
        push.wire()
    }

    #[test]
    fn a_mandatory_extension_the_message_does_not_define_refuses_the_batch() {
        let optional = crate::link::RxBytes::from(push_with_put_ext(0x03));
        assert!(parse_frame_payload_out_of_line(&optional).is_ok());
        let mandatory = crate::link::RxBytes::from(push_with_put_ext(0x13));
        assert_eq!(
            parse_frame_payload_out_of_line(&mandatory).unwrap_err(),
            InboundParseError::UnknownMandatoryExt { eid: 0x13 }
        );
    }
}

/// The walk of a frame asks its host's ingress of every record it reads, lent or owned, before it
/// hands one: the one admission of the receive.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-frame",
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "codec-declare"
))]
mod walk_admission_tests {
    use crate::driver_loop::{
        Admission, DriverLoopOutcome, EventSink, InPlaceRecord, IterationEvent,
    };

    /// A host that judges (`judges`) and admits (`admits`) or refuses every record, counting
    /// what it is asked and what reaches it, lent or in an owned outcome.
    struct Judge {
        judges: bool,
        admits: bool,
        asked: usize,
        handed: usize,
    }

    impl EventSink for Judge {
        fn event(&mut self, event: IterationEvent<'_, '_>) {
            if let IterationEvent::Poll(DriverLoopOutcome::FramePayload { messages, .. }) = event {
                self.handed += messages.len();
            }
        }

        fn judges(&self) -> bool {
            self.judges
        }

        fn admit(&mut self, _facts: &crate::judged::JudgedFacts<'_>) -> Admission {
            self.asked += 1;
            if self.admits {
                Admission::Deliver
            } else {
                Admission::Drop
            }
        }

        fn record(&mut self, _record: InPlaceRecord<'_, '_>) {
            self.handed += 1;
        }
    }

    /// A frame of one record of each kind a session reads: a Push, a Request, a Response, a
    /// ResponseFinal, a Declare and an Interest, as a peer writes them one after another.
    fn every_kind() -> alloc::vec::Vec<u8> {
        use crate::wire_key::WireKey;
        let key = || WireKey::literal("demo/q").expect("a literal key");
        let mut payload = alloc::vec::Vec::new();
        let push = crate::push_build::build_push_literal("demo/a", b"x").expect("push");
        payload.extend(push.try_as_borrowed().expect("a view").encode_to_vec());
        let request = crate::request_build::build_request_query(1, key()).expect("request");
        payload.extend(request.try_as_borrowed().expect("a view").encode_to_vec());
        let response =
            crate::response_build::build_response_reply(1, key(), b"abc").expect("response");
        payload.extend(response.try_as_borrowed().expect("a view").encode_to_vec());
        let done =
            crate::response_final_build::build_response_final(1, crate::sample::QosLevel::DEFAULT);
        payload.extend(done.try_as_borrowed().expect("a view").encode_to_vec());
        let declare = crate::declare_build::build_declare_subscriber(9, 0, Some("home/sub"))
            .expect("declare");
        payload.extend(declare.try_as_borrowed().expect("a view").encode_to_vec());
        let interest = crate::interest_build::build_interest_final(7);
        payload.extend(interest.try_as_borrowed().expect("a view").encode_to_vec());
        payload
    }

    /// The records of [`every_kind`].
    const KINDS: usize = 6;

    /// The frame of [`every_kind`] walked into `host` in the form this build reads a frame in.
    fn walk(host: &mut Judge) {
        let payload = every_kind();
        let mut record = crate::network_message::new_record_buf();
        let carrier = super::RecordCarrier {
            reliable: true,
            sn: 0,
            priority: crate::qos::Priority::DEFAULT,
            has_ext: false,
            form: super::RECORD_FORM,
            may_stop: false,
        };
        super::walk_records_in_place(
            &payload,
            carrier,
            &mut || Ok(alloc::vec::Vec::new()),
            &mut |_outcome: &mut DriverLoopOutcome| {},
            #[cfg(feature = "transport-stats")]
            &mut |_record: &crate::network_message::RecordClass<'_>| {},
            &mut record,
            host,
        )
        .expect("the frame walks");
    }

    /// A host that refuses every record is asked of each kind and handed none; one that admits
    /// them is handed each; one that does not judge is asked nothing and handed each. Red on any
    /// kind that reaches the host without the admission, lent (`report_lent_record`) or owned
    /// (`walk_records_in_place`'s owned arm): it is handed although refused.
    #[test]
    fn every_kind_of_record_reaches_the_host_only_through_its_admission() {
        for (judges, admits, asked, handed) in [
            (true, false, KINDS, 0),
            (true, true, KINDS, KINDS),
            (false, false, 0, KINDS),
        ] {
            let mut host = Judge {
                judges,
                admits,
                asked: 0,
                handed: 0,
            };
            walk(&mut host);
            assert_eq!(
                (host.asked, host.handed),
                (asked, handed),
                "judges {judges}, admits {admits}"
            );
        }
    }
}
