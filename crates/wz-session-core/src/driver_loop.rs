// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R76 / R83 / R311di-12 — Driver-loop outcome envelope + iteration
//! event observer surface.
//!
//! `DriverLoopOutcome` summarises a single iteration of
//! `poll_and_dispatch_one` (wz-runtime-tokio): typed FSM advance,
//! KeepAlive side-effect, R74 `FramePayload` with the decoded
//! `NetworkMessage` batch, parse error, or link-lost event.
//!
//! `IterationEvent<'a, 'f>` wraps either a borrowed `&DriverLoopOutcome`
//! (the poll arm fired) or a `LeaseCheckOutcome` (the lease-deadline
//! arm fired), and is the observer callback's parameter inside
//! `drive_session_until_terminal`.
//!
//! Both types are runtime-agnostic — they only reference primitive
//! types, `Vec`, and earlier-migrated wz-session-core types
//! (`NetworkMessage`, `InboundParseError`, `LostCause`,
//! `LeaseCheckOutcome`) plus the wz-codecs `ExtEntry` projection from
//! `FramePayload.extensions`. Alloc-gated due to the Vec fields.

#[cfg(feature = "alloc")]
use alloc::vec::Vec;

#[cfg(feature = "alloc")]
use wz_codecs::ext_entry::ExtEntryOwned;

use crate::lease::{KeepAliveCheckOutcome, LeaseCheckOutcome};
use crate::link::LostCause;
use crate::parse_error::InboundParseError;

/// R76 — outcome of a single iteration of the production driver
/// loop. Five observable outcomes the caller dispatches on: a typed
/// FSM event reached the engine; a KeepAlive parsed and updated the
/// lease stamp but did not advance the FSM (R72b); a Frame envelope
/// parsed and its payload decoded into a `NetworkMessage` batch the
/// application layer should dispatch (R74); the wire bytes failed to
/// parse (the helper raises `FramingError` to the FSM and returns
/// `ParseError` for logging); or the link itself terminated.
///
/// `#[derive(Debug)]` derives transitively over wz-codecs codec
/// structs (e.g. `ExtEntry`) — those carry the category-uniform
/// `Debug + Clone + PartialEq` derive set per
/// `sce-build::forge::rust_derive_policy::RustDeriveCategory::CodecStruct`
/// SSOT (SCE 14ff5e36d).
#[derive(Clone, Debug)]
pub enum DriverLoopOutcome {
    /// A typed `SessionFsmUnicastEvent` reached `Engine::process_event`;
    /// any state transition triggered by the event has completed.
    AdvancedFsm,
    /// The inbound frame parsed to a `KeepAlive` record. The lease
    /// stamp was updated inside `handle_inbound` (R72b); the engine
    /// state is unchanged.
    SideEffectOnly,
    /// R74 — the inbound frame parsed to a `Frame` transport envelope
    /// whose tail payload decoded into a batch of `NetworkMessage`
    /// records. The session FSM is unchanged (Frame receipt is not a
    /// session-state trigger); the application layer dispatches
    /// `messages` against its per-MID handler set.
    ///
    /// The heap profile's outcome: it owns the decoded batch. The per-session slot
    /// profile delivers each record where its frame lies (`InPlaceRecord`), and a
    /// frame with none to deliver is `Self::EmptyFrame` where no allocator exists.
    #[cfg(feature = "alloc")]
    FramePayload {
        reliable: bool,
        sn: u64,
        /// The frame's records, owned; a list of no size that is always empty in the build that
        /// lends every record ([`FrameRecords`]).
        messages: FrameRecords,
        has_ext: bool,
        extensions: Vec<ExtEntryOwned>,
        /// R311y221 — the DELIVERED-frame priority band (the decoded ext_qos),
        /// surfaced on the delivery outcome so a consumer of this `FramePayload`
        /// can read the band the frame arrived on. `Priority::DEFAULT` under a
        /// non-QoS session, the lowlatency lean-rx path, and the multicast plane
        /// (whose per-priority conduits stay deferred, R311y215 step 8). The
        /// FUNCTIONAL RX priority — the per-priority SN-conduit gate
        /// (`admit_rx_frame_sn`) and the reassembly chain key — was complete in
        /// y215; y221 threads the SAME decoded band onto the delivered outcome so a
        /// transit re-forward (`forward_push`) can preserve it end-to-end instead
        /// of re-banding to DEFAULT. R311y223/y226 SCOPE (honesty): this is the FRAME
        /// CONDUIT band (SN-conduit gate + `select_link`) and is deliberately
        /// TRANSPORT-ONLY — it is NOT stamped onto the app `Sample`. The
        /// app-observable priority is the SEPARATE per-message Push qos ext, which
        /// zenoh/pico both source independently of the frame conduit (y226 surfaces it
        /// via `Sample::priority()`); the local-subscriber / client-attachment seams
        /// carry this frame band on the WIRE (transit + client egress) but do not
        /// project it onto the delivered `Sample`. Unconditional
        /// (not `#[cfg]`-gated): the variant is ungated and `qos::Priority` is
        /// always compiled, so a gated field would feature-skew every consumer
        /// match (signature-stability).
        priority: crate::qos::Priority,
    },
    /// A `Frame` every record of which is a plain `Put` (see [`crate::plain_push`]),
    /// reported as the records' places in the frame rather than as the owned messages
    /// [`Self::FramePayload`] carries: what a data stream is made of, delivered to the
    /// subscribers without building a message per record.
    ///
    /// Produced only for a session whose host turned the lane on
    /// ([`crate::session_actions::SessionLinkActions::set_plain_put_lane`]), and for a
    /// frame where EVERY record is plain; one record that is anything else (a declare,
    /// a request, a put with a timestamp) makes the whole frame a [`Self::FramePayload`],
    /// so the order of a frame's records is never split between the two forms. Its
    /// `reliable`, `sn` and `priority` are the frame's, as the owned outcome's are, and
    /// the frame passed the same sequence-number gate.
    #[cfg(feature = "alloc")]
    FramePlainPuts {
        reliable: bool,
        sn: u64,
        priority: crate::qos::Priority,
        /// The frame's batch of records; `puts` are ranges of it.
        payload: crate::link::RxBytes,
        puts: Vec<crate::plain_push::PlainPut>,
    },
    /// A `Frame` the session read that carried no record to deliver: the heap
    /// profile reports it as a [`Self::FramePayload`] with an empty batch, and a
    /// build with no allocator, which has no batch to be empty, reports this
    /// instead. Its `reliable`, `sn` and `priority` are the frame's, as the
    /// owned outcome's are.
    #[cfg(not(feature = "alloc"))]
    EmptyFrame {
        reliable: bool,
        sn: u64,
        priority: crate::qos::Priority,
    },
    /// `parse_inbound` rejected the wire bytes, OR the Frame envelope
    /// parsed but `parse_frame_payload` could not decode an authored
    /// network-MID envelope inside the payload batch (e.g. a truncated
    /// `Request` body). The helper has already injected `FramingError`
    /// into the engine so the session-fsm `framing.error` transition
    /// fires; the variant is returned so the caller can log the
    /// underlying error.
    ParseError(InboundParseError),
    /// The link reported `LostCause`. The helper has injected
    /// `LinkLost` into the engine so the `link.lost` transition
    /// fires; the cause is returned for logging.
    LinkLost(LostCause),
    /// R311ke — an inbound Frame/Fragment SN fell outside its channel's
    /// half-window ([`crate::sn::RxSn`] gate — zenoh-pico
    /// `_z_sn_precedes`, unicast/rx.c:100-185): a stale, duplicated, or
    /// reordered datagram. Dropped without FSM advance (pico's silent
    /// drop — an INFO-level event, not a session error); the payload
    /// never reaches the application layer. On a rejection the drive
    /// helper also clears the channel's in-progress reassembly chain
    /// (pico's dbuf-clear, rx.c:112-113) so a chain whose continuation
    /// was superseded never completes from mixed generations. TCP's
    /// in-order delivery cannot produce this; UDP unicast can.
    #[cfg(feature = "codec-frame")]
    RxSnRejected {
        /// R311y215 — the QoS priority conduit the rejected frame gated on, so
        /// the drive helper clears the in-progress reassembly chain on the RIGHT
        /// (peer, reliable, priority) key (SN-safety F4). DEFAULT under non-QoS.
        priority: crate::qos::Priority,
        reliable: bool,
        sn: u64,
    },
    /// R311kc — the InitAck's size parameters exceeded our InitSyn
    /// advertisement (the zenoh-pico
    /// `_Z_ERR_TRANSPORT_OPEN_SN_RESOLUTION` rejection,
    /// unicast/transport.c:123-140: "Any of the size parameters in the
    /// InitAck must be less or equal than the one in the InitSyn").
    /// The dispatcher has already injected `FramingError` so the FSM's
    /// `framing.error` arm tears the session down with
    /// `CloseReason::Invalid` (wire Close(INVALID) — pico aborts
    /// without a Close frame; wz spends the one frame on a clean
    /// teardown since the initiator-side reply is not an amplification
    /// vector). Surfaced as its own variant so the open loop maps it to
    /// a typed open error instead of folding it into `Terminal`.
    #[cfg(feature = "codec-init-body")]
    InitAckCapsRejected,
    /// R311y817 — the InitAck's `0x7` PATCH extension announced a level
    /// ABOVE our InitSyn's, the same "must be less or equal than the one
    /// in the InitSyn" rule as [`Self::InitAckCapsRejected`] applied to
    /// the one establishment parameter that rides the ext chain instead
    /// of the body. zenoh `bail!`s out of `PatchFsm::recv_init_ack`
    /// (`unicast/establishment/ext/patch.rs:78-84`) and zenoh-pico
    /// returns `_Z_ERR_GENERIC` before building its OpenSyn
    /// (`unicast/transport.c:142-148`), so the dispatcher injects
    /// `EstablishmentExtRejected` and the FSM tears the session down with
    /// `CloseReason::Generic` (wire Close(GENERIC)).
    ///
    /// R311y823 — GENERIC rather than the INVALID its body-side sibling
    /// closes with, and that is upstream's split rather than a wz taste:
    /// zenoh tags each establishment failure with the reason to close on,
    /// and every EXTENSION handler's error carries `close::reason::GENERIC`
    /// (`unicast/establishment/open.rs:321-364`) where the body's size
    /// parameters carry `INVALID` (`open.rs:288,304`). The patch rides the
    /// ext chain, so it takes the ext family's reason even though pico
    /// checks it inside the same rule block as the three sizes.
    ///
    /// Its own variant rather than a fold into `InitAckCapsRejected`
    /// because the two answer different questions about the peer — "it
    /// enlarged a size we have to allocate for" against "it speaks a
    /// protocol revision we do not" — and pico itself separates them,
    /// down to a different error code (`_Z_ERR_GENERIC`, carrying an
    /// upstream `TODO: Use a better error code?`).
    ///
    /// INITIATOR-ONLY, and that asymmetry is upstream's: an InitSyn
    /// announcing a future level is negotiated DOWN by the acceptor's
    /// `min()`, never refused.
    #[cfg(feature = "codec-init-body")]
    InitAckPatchRejected,
    /// The dial named a node
    /// ([`crate::session_actions::SessionLinkActions::expect_peer_zid`]) and the
    /// InitAck came from another zid (decision D4 of
    /// `docs/session-lifecycle-intent.md`). The dispatcher has injected
    /// `FramingError`, so the session closes with `CloseReason::Invalid`
    /// before any OpenSyn, as upstream closes a link whose InitAck does not
    /// carry the expected zid (`io/zenoh-transport/src/unicast/establishment/open.rs`
    /// @ `// Check if the expected_zid matches the peer's ZID`).
    ///
    /// Its own variant because the peer broke no rule of the protocol: it is
    /// another node answering at the locator the dial used, and an opener
    /// retries or reports that differently from a peer that sent bad
    /// parameters.
    #[cfg(feature = "codec-init-body")]
    InitAckPeerMismatch,
    /// The node refused the link while its handshake was running
    /// ([`crate::link_admission::LinkAdmission`]): it holds, or prefers, another link to the node
    /// on the other end. The peer has been sent `Close(MAX_LINKS)`, the reason zenoh gives, and the
    /// FSM stays where it was: nothing was sent or taken over the link that the application, or
    /// the peer's, could have seen, which is what a refusal after the handshake cannot say.
    ///
    /// Its own variant because nothing was wrong with the peer or the link: the open ends, as
    /// upstream's does with `Link` error `MaxLinks`, and an opener that dialled neither retries
    /// nor reports it as a failure.
    #[cfg(feature = "alloc")]
    LinkRefused,
    /// The node refused the link while its handshake was running because it had no room for
    /// it: every link its admission may hold was held when the link was opened
    /// ([`crate::link_admission::LinkAdmission::has_row`]). Not [`Self::LinkRefused`], which
    /// says the node holds the peer by another link: the dispatcher has injected
    /// `FramingError`, so the session closes with `CloseReason::Invalid`, the reason upstream
    /// closes a transport past `max_sessions` with
    /// (`io/zenoh-transport/src/unicast/manager.rs` @ `max_sessions`), and the open fails as
    /// a connect to a full node does.
    #[cfg(feature = "alloc")]
    LinkNoRoom,
    /// R2539 — the peer's `init::ext::RegionName` (`0x8`) was PRESENT and its
    /// value is not a region name: not UTF-8, empty, or over
    /// [`crate::extregion::MAX_REGION_NAME_LEN`] bytes.
    ///
    /// An extension-handler failure, so it closes GENERIC through
    /// `establishment.ext_rejected` like the patch above, not `INVALID`.
    ///
    /// ⚠ SYMMETRIC, unlike `InitAckPatchRejected`, and that is upstream's
    /// shape too: both `RegionNameFsm` receive arms are
    /// `ext.map(ext_to_name).transpose()?`
    /// (`io/zenoh-transport/src/unicast/establishment/ext/region_name.rs`
    /// @ `fn recv_init_syn`,
    /// @ `fn recv_init_ack`), so an acceptor refuses a malformed InitSyn
    /// exactly as an initiator refuses a malformed InitAck. There is no
    /// negotiation to lower it into — a region name is an identity, not a
    /// level.
    #[cfg(feature = "codec-init-body")]
    InitRegionRejected,
    /// A handshake message (an Init or an Open) arrived in a handshake step that awaits another
    /// one, and the session's `handshake-stray-message` is `fail`: the attempt ends with
    /// `framing.error` and so a Close(INVALID), as upstream's establishment ends on any message
    /// but the one it reads next.
    #[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
    HandshakeStrayRejected,
    /// The same message under `handshake-stray-message = ignore`: dropped before it is admitted
    /// or merged, and the step goes on waiting for its own message under the deadline it had.
    #[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
    HandshakeStrayIgnored,
    /// Under `handshake-stray-message = ignore-and-replay`, the peer repeated the step this
    /// side's last establishment answer answered, and the held answer went out again as it was
    /// first sent; the step goes on waiting under the deadline it had.
    #[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
    HandshakeStrayReplayed,
    /// The same repeat, with no answer held to send again (it was longer than the
    /// `HELD_ANSWER_MAX` a `session-slot` build holds, or the link took no slot for it): the
    /// message is dropped as under `ignore`, and this names that the replay did not happen.
    #[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
    HandshakeStrayNotReplayed,
    /// An InitSyn announced a protocol version other than
    /// [`wz_codecs::wire_const::PROTOCOL_VERSION`], carried here.
    ///
    /// zenoh refuses it first thing, before reading any other field, and closes
    /// INVALID (`io/zenoh-transport/src/unicast/establishment/accept.rs` @
    /// `if init_syn.version != input.mine_version {`), so the dispatcher
    /// injects `FramingError` and the FSM closes with `CloseReason::Invalid`.
    /// A body laid out by another protocol revision is not one this node can
    /// claim to have read, and answering it with an InitAck would be
    /// negotiating fields it does not know the meaning of.
    ///
    /// ACCEPTOR-ONLY, as upstream's is: neither reference checks the version an
    /// InitAck carries. zenoh-pico checks no InitSyn's either; wz follows zenoh,
    /// the stricter of the two, because the byte decides how every byte after
    /// it is laid out.
    #[cfg(feature = "codec-init-body")]
    InitSynVersionRejected {
        /// The version the InitSyn announced.
        version: u8,
    },
    /// R2858 — the peer's `open::ext::RemoteBound` (`0x7` on the OPEN
    /// carrier) was PRESENT and, after upstream's `as u8` truncation, is
    /// neither bound. Both roles refuse it with GENERIC through
    /// `establishment.ext_rejected`, as upstream's two receive arms do
    /// ([`crate::extbound`]).
    #[cfg(feature = "codec-open-body")]
    OpenRemoteBoundRejected,
    /// Item 751 — THIS node's south partition cannot place the peer, so there is
    /// no bound to announce on the Open and the handshake fails before it is
    /// sent, with GENERIC through `establishment.ext_rejected`: upstream's bound
    /// callback `?`s the same error out of building its Open
    /// (`io/zenoh-transport/src/unicast/establishment/open.rs`
    /// @ `.map_err(|e| (e, Some(close::reason::GENERIC)))?`). The one error the
    /// partition raises here is a router remote matching a subregion of a node
    /// that is not a router.
    #[cfg(feature = "codec-open-body")]
    OpenLocalBoundUnplaceable(crate::region_partition::RegionError),
    /// session-extqos (R311y506) — the peer's `init::ext::QoSLink` body could
    /// not be reconciled with ours: its priority band is not on the required
    /// side of the containment, its reliability contradicts ours, it carried
    /// both QoS forms at once, or its z64 body is not a valid state encoding.
    /// Every one of those is a `zerror!` bail-out inside zenoh's
    /// `QoSFsm::recv_init_syn` / `recv_init_ack`, which `?`s out of the
    /// establishment FSM and aborts the handshake — so the dispatcher injects
    /// `EstablishmentExtRejected` and the FSM tears the session down with
    /// `CloseReason::Generic` (R311y823; zenoh's ext-handler `map_err` carries
    /// `close::reason::GENERIC`, `establishment/open.rs:321`). Its own variant
    /// (the `InitAckCapsRejected` pattern) so the open loop can map it to a
    /// typed open error rather than folding it into `Terminal`.
    #[cfg(all(feature = "session-extqos", feature = "codec-init-body"))]
    QosLinkRejected(crate::extqos::QosLinkError),
    /// session-extshm — the peer's `open::ext::Shm` commits this link to shared
    /// memory in a way this node cannot honour, and both roles refuse it: the
    /// acceptor an OpenSyn whose body does not decode, whose challenge is not
    /// ours, or whose counters cannot be opened; the initiator an OpenAck after
    /// an offer it could not use, or one whose body or counters it cannot read
    /// ([`crate::extshm::ShmAuthError`]). zenoh 1.10.2 errors out of the
    /// establishment on each, so the dispatcher injects
    /// `EstablishmentExtRejected` and the FSM tears the session down with
    /// `CloseReason::Generic`, the reason zenoh's extension `map_err` carries.
    /// Its own variant (the `InitAckCapsRejected` pattern) so the open loop can
    /// map it to a typed error.
    ///
    /// The Init phase never reaches this: a challenge that does not decode or
    /// does not match there degrades to "no shared memory", as upstream's does.
    /// Gated on the OPEN codec, the one whose frames raise it.
    #[cfg(all(feature = "session-extshm", feature = "codec-open-body"))]
    ShmChallengeRejected,
    /// R3b — a Z_EXT_AUTH method rejected the peer on a handshake recv stage
    /// (a bad usrpwd credential / unknown user / missing required sub-ext, or a
    /// malformed auth ext). The dispatcher injects `EstablishmentExtRejected`
    /// so the FSM tears the session down with `CloseReason::Generic` (wire
    /// Close(GENERIC), R311y823) — the wz mirror of zenoh's establishment FSM
    /// `?`-propagating the usrpwd verify error into a transport close
    /// (`auth/usrpwd.rs:418/424`), which its caller closes GENERIC on
    /// (`establishment/open.rs:329`). Surfaced as its own variant so the open loop
    /// maps it to a typed open-loop auth-reject error (the
    /// `InitAckCapsRejected` pattern). The carried `AuthError` identifies the
    /// method failure for logging.
    #[cfg(feature = "session-extauth")]
    AuthRejected(crate::auth_dispatch::AuthError),
    /// R311im — the inbound frame parsed to a transport `Fragment`
    /// (`T_MID_FRAGMENT`, MID `0x06`). Reassembly is stateful — the slot
    /// pool ([`crate::reassembly_dispatch::ReassemblyDispatcher`]) lives in
    /// the drive loop, not in the pure `poll_and_dispatch_one` dispatch
    /// helper — so the helper surfaces the decoded fragment here and the
    /// drive loop feeds it to the dispatcher. On chain completion the drive
    /// loop synthesizes a `FramePayload` from the reassembled bytes (the
    /// reassembled message re-enters the same per-MID dispatch path a
    /// `T_MID_FRAME` payload would). The session FSM is unchanged (fragment
    /// receipt is not a session-state trigger, like `Frame`).
    #[cfg(all(feature = "alloc", feature = "reassembly"))]
    Fragment {
        reliable: bool,
        sn: u64,
        more: bool,
        payload: Vec<u8>,
        has_ext: bool,
        extensions: Vec<ExtEntryOwned>,
        /// R311y215 — the QoS priority projected from this fragment's `ext_qos`,
        /// carried up so the drive loop keys the reassembly chain by (peer,
        /// reliable, priority). DEFAULT for a pre-QoS chain.
        priority: crate::qos::Priority,
        /// R311y578 — the `0x2 First` / `0x3 Drop` chain-boundary markers,
        /// carried up so the drive loop can hand them to the Router, which
        /// owns the chain state the rules act on (clear-and-restart on
        /// First, refuse a marker-less chain start, abort on Drop).
        markers: crate::extfragment::FragmentMarkers,
    },
}

/// R83 — per-iteration event surfaced to the
/// `drive_session_until_terminal` observer callback. Each
/// iteration of the driver loop runs exactly one branch of the
/// inner `tokio::select!` (or the no-baseline `await`) and fires
/// the callback with the matching variant before looping.
///
/// Variant choice mirrors the loop body's two work paths:
///
/// - [`IterationEvent::Poll`] fires when the
///   `poll_and_dispatch_one` arm completes — i.e. the link
///   produced a `LinkEvent`. The borrowed [`DriverLoopOutcome`]
///   reflects whatever the dispatch helper returned: typed FSM
///   advance, `KeepAlive` side-effect, R74 `FramePayload` with
///   the decoded `NetworkMessage` batch, `ParseError`, or
///   `LinkLost`. Application-layer dispatch reads
///   `FramePayload.messages` here.
/// - [`IterationEvent::Lease`] fires when the lease-deadline
///   sleep arm wins the `tokio::select!` race — i.e. the peer
///   has gone silent. The carried [`LeaseCheckOutcome`] is the
///   helper's verdict (`NotMonitored` / `NoBaseline` / `WithinLease` /
///   `Expired`);
///   on `Expired` the FSM has already been advanced to `Closing`
///   inside the helper, so the next loop top will return
///   `Terminated`.
///
/// The borrow `'a` is the loop iteration's stack frame. Observers
/// that need to retain outcome data across iterations must clone
/// the relevant fields (e.g. `FramePayload.messages.clone()`) into
/// owned storage; the reference does not outlive the callback.
///
/// `'f` is the inbound frame's, the bytes an [`IterationEvent::InPlace`]
/// record lies in: the codec's lent messages are invariant in it, so it is
/// named apart from `'a`, the shorter borrow of the record itself. An event
/// that lends no record leaves `'f` free.
///
/// Synchronous contract. The callback runs inside the
/// `tokio::select!` arm, so heavy work blocks the loop. Callers
/// with expensive consumers should buffer (`Vec`, `mpsc::Sender`)
/// inside the closure and drain on a separate task.
///
/// `Copy` because both variants are payload-cheap: `Poll` carries
/// only a `&DriverLoopOutcome` reference (references are `Copy`),
/// and `Lease(LeaseCheckOutcome)` is itself a unit-only enum that
/// derives `Copy`. Making `IterationEvent` `Copy` lets a single
/// observer callback fan the same event out to multiple
/// `dispatch_iteration_event` consumers (subscriber + queryable
/// registries) without having to manually re-construct the variant
/// or split the dispatch into separate iterations.
#[derive(Clone, Copy, Debug)]
pub enum IterationEvent<'a, 'f> {
    /// `poll_and_dispatch_one` returned. The borrowed outcome
    /// covers all five `DriverLoopOutcome` variants.
    Poll(&'a DriverLoopOutcome),
    /// `tokio::time::sleep` won the select race against the poll
    /// future; `check_lease_deadline` has already run and its
    /// verdict is carried here. `Copy` because the enum has only
    /// unit variants.
    Lease(LeaseCheckOutcome),
    /// R311kx — the keepalive TX deadline check ran (the AP loop runs it
    /// on every deadline-arm wake alongside the lease check; the MCU loop
    /// when the busy-poll compare crosses the TX deadline) and its
    /// verdict is carried here. On `Emitted` a KeepAlive wire frame went
    /// out through `send_keep_alive` — the TX liveness counterpart of
    /// `Lease` (which watches the PEER's silence). Carries the ungated
    /// [`KeepAliveCheckOutcome`] so this variant — and every consumer's
    /// match — stays feature-independent; only the producer
    /// (`check_keepalive_deadline`) is `transport-keepalive`-gated.
    /// `Copy` (a unit-only enum).
    KeepAlive(KeepAliveCheckOutcome),
    /// The per-iteration reassembly deadline sweep evicted one or more
    /// chains whose continuation never arrived (the carried `usize` is the
    /// count). Emitted by `crate::drive::sweep_reporting` from both the AP
    /// and MCU drive loops so the application layer can observe a peer that
    /// began a fragmented message and abandoned it — the silent-eviction
    /// counterpart of the `Poll(FramePayload)` chain-completion event.
    /// `Copy` (a bare `usize`). Consumers that only care about `Poll` ignore
    /// it via their `if let Poll(..)` partial match.
    ReassemblyTimeout(usize),
    /// A reassembly chain was dropped at ingest — an out-of-order /
    /// capacity-overflow abort, or a per-peer-quota / pool-exhaustion
    /// refusal. Emitted by [`crate::drive::report_outcome_reassembling`] when
    /// a fragment ingest returns a terminal non-completion outcome, so the
    /// application can observe a malformed / abusive fragment stream — the
    /// drop counterpart of `Poll(FramePayload)` (completion) and
    /// `ReassemblyTimeout` (deadline). Carries an ungated
    /// [`ReassemblyDropReason`] (a stable observer-API mirror of the
    /// reassembly-internal abort/refuse reasons) so this variant — and every
    /// consumer's match — stays feature-independent.
    ReassemblyDropped(ReassemblyDropReason),
    /// R311y784 — a multicast group peer left, by its own Close or by lease
    /// expiry. Fired ONCE per departing peer, BEFORE its pool slot recycles,
    /// which is the only window in which its zid still exists to report.
    ///
    /// This is the §3.2 `emit_peer_lost` effect point, which the SCXML has
    /// marked since R311jh and which had no realisation until this round: the
    /// dispatcher drove the peer FSM to Expired and freed the slot, and the
    /// application was never told. Both upstreams do tell — zenoh calls
    /// `peer.handler.closed()` from `del_peer`
    /// (`io/zenoh-transport/src/multicast/transport.rs:427-446`), pico calls
    /// `_z_interest_peer_disconnected` / `_z_connectivity_peer_disconnected`
    /// (`src/transport/multicast/lease.c:110-133`, `multicast/rx.c:513-536`).
    ///
    /// Carries an ungated [`MulticastPeerLost`] so this variant — and every
    /// consumer's match — stays feature-independent; only the producers (the
    /// two drive loops) are `session-multicast`-gated. `Copy`.
    MulticastPeerLost(MulticastPeerLost),
    /// R2728 — a multicast group peer was ADMITTED, by the JOIN that allocated
    /// it a slot. Fired ONCE per admission, never on the refresh a live peer's
    /// periodic beacon takes — the `JoinOutcome::Admitted` / `Refreshed` split
    /// the dispatcher already computes and, until this round, discarded.
    ///
    /// The admitting twin of [`MulticastPeerLost`], and it closes the asymmetry
    /// that variant's own doc left standing: wz told an application a peer had
    /// gone and never told it one had come, so the first observable fact about
    /// any group peer was its removal. Both references announce the admission
    /// from the new-entry branch — zenoh builds the peer's FACE there
    /// (`zenoh/src/net/routing/gateway.rs` @ `pub fn new_peer_multicast`), pico
    /// fires its connectivity callback there
    /// (`vendor/zenoh-pico/src/transport/multicast/rx.c` @
    /// `_z_connectivity_peer_connected(`).
    ///
    /// Carries an ungated [`MulticastPeerArrived`] so this variant — and every
    /// consumer's match — stays feature-independent; only the producer (the
    /// shared RX dispatch SSOT) is `session-multicast`-gated. `Copy`.
    MulticastPeerArrived(MulticastPeerArrived),
    /// Item 751 — the group member whose data the NEXT [`IterationEvent::Poll`]
    /// carries. Fired by the multicast RX dispatch immediately before each
    /// `Poll` it fans, for a whole Frame and for a reassembled chain alike.
    ///
    /// A multicast Frame carries no zid (the dispatcher keys members by datagram
    /// source), so the `Poll` alone is anonymous data. Upstream's routing never
    /// sees anonymous data: each member has a face stamped with its zid
    /// (`zenoh/src/net/routing/gateway.rs` @ `pub fn new_peer_multicast`), and
    /// the inter-region filter is handed it as the forwarder
    /// (`zenoh/src/net/routing/dispatcher/pubsub.rs` @ `fwd_zid: Some(&src_face.zid),`).
    /// The pairing is by order, not by a field of `Poll`, because `Poll` is the
    /// one event the unicast loops and every application observer already
    /// consume and a field there would change all of them. An observer that does
    /// not care ignores this event, as it ignores the other multicast ones.
    /// Carries the same ungated [`MulticastPeerId`] the departure does. `Copy`.
    MulticastSource(MulticastPeerId),
    /// The application layer's own deadline has come due: the moment it stated through
    /// [`SessionLinkActions::set_app_wake_deadline_ms`](crate::session_actions::SessionLinkActions::set_app_wake_deadline_ms)
    /// is now or past.
    ///
    /// A session's steady state is event-free: the loop raises an event for a datagram, for the
    /// lease or keep-alive coming due, and for little else, so a layer whose work is not one of
    /// those (a pending query's deadline, a query left for it by the application) would run only
    /// when one of them happened to fall near. This is the event that says "your time". It
    /// carries nothing and the layer has no obligation: the deadline is spent when the event is
    /// raised, so the layer that wants another states it again, and one that does not is not
    /// woken again for it. An observer that has no deadlines ignores it. Ungated, as the others.
    AppWake,
    /// ARCHITECTURE section 9.2 ("Codec::decode parses in place from slot",
    /// "Event emitted with `&slot` borrow") — ONE record of an inbound `Frame`,
    /// decoded where the frame lies and handed over borrowed: the receive path
    /// of the fixed-memory MCU profile (`drive::dispatch_datagram`, reached
    /// under `wz-runtime-coop`'s `rx-in-place`) emits it for every Push, Request
    /// and Response record, in place of a `Poll(FramePayload)` carrying the
    /// owned message, so a subscriber, a queryable or a pending get is handed
    /// the frame's own bytes and nothing is built on the heap for the record.
    ///
    /// The record is valid for the call only; its bytes go when the link takes
    /// its buffer back. A consumer that keeps something copies it, which is what
    /// [`Sample::from_view`](crate::sample::Sample::from_view) does for a
    /// subscriber. Every other record of the same frame still arrives as a
    /// `Poll(FramePayload)` of one owned message, in wire order with these.
    ///
    /// A consumer that reads Push, Request or Response data out of
    /// `Poll(FramePayload)` must read this variant too, or it misses every such
    /// record on that path: the subscriber registry, the queryable registry, the
    /// reply registry and the switchboard do, through the observer fan. Ungated
    /// like the other variants, so every consumer's match stays
    /// feature-independent; only the producer is gated. `Copy`.
    InPlace(InPlaceRecord<'a, 'f>),
    /// ARCHITECTURE section 9.3 — one inbound `Fragment` read where its unit
    /// lies, its payload staged into its reassembly slot straight from there:
    /// what the reassembling in-place receive path
    /// (`drive::dispatch_datagram_reassembling`, reached under
    /// `wz-runtime-coop`'s `rx-in-place` with `reassembly`) reports in place of
    /// `Poll(DriverLoopOutcome::Fragment)`, whose payload is an owned copy.
    ///
    /// Carries a borrowed descriptor, not the payload's bytes: the unit and
    /// where in it the payload starts, valid for the call only. A consumer that
    /// counts or inspects fragments reads this variant as it reads
    /// `Poll(Fragment)` on the copying path. A chain the fragment completes
    /// arrives after it, as `InPlace` and `Poll(FramePayload)` events read in
    /// the slot. Ungated, like the other variants; only the producer is gated.
    /// `Copy`.
    InPlaceFragment(InPlaceFragment<'a>),
}

/// One inbound `Fragment` read where its unit lies: what
/// [`IterationEvent::InPlaceFragment`] carries. The fields of
/// `DriverLoopOutcome::Fragment` but the extension chain (its two facts a
/// participant acts on, the priority and the chain-boundary markers, are
/// here), with the payload as a range of the unit instead of a copy of it.
#[derive(Clone, Copy, Debug)]
pub struct InPlaceFragment<'a> {
    unit: &'a [u8],
    payload_at: usize,
    reliable: bool,
    sn: u64,
    more: bool,
    has_ext: bool,
    priority: crate::qos::Priority,
    /// Only a build that reassembles reads a fragment at all.
    #[cfg(feature = "reassembly")]
    markers: crate::extfragment::FragmentMarkers,
}

impl<'a> InPlaceFragment<'a> {
    /// The fragment at the front of `unit`, whose head is `head` and whose payload starts at
    /// `payload_at`. Built by the reassembling in-place receive path alone.
    #[cfg(all(feature = "reassembly", feature = "session-unicast"))]
    pub(crate) fn of_head(
        unit: &'a [u8],
        payload_at: usize,
        head: &crate::inbound::FragmentHead<crate::inbound::InPlaceExtChain>,
    ) -> Self {
        debug_assert!(
            payload_at <= unit.len(),
            "the payload starts inside the unit"
        );
        Self {
            unit,
            payload_at,
            reliable: head.reliable,
            sn: head.sn,
            more: head.more,
            has_ext: head.has_ext,
            priority: head.priority(),
            markers: head.markers(),
        }
    }

    /// The whole unit the fragment was read from.
    pub fn unit(&self) -> &'a [u8] {
        self.unit
    }

    /// Where in [`Self::unit`] the payload lies: from the end of the head to
    /// the end of the unit (a `Fragment` consumes the rest of its unit).
    pub fn payload_range(&self) -> core::ops::Range<usize> {
        self.payload_at..self.unit.len()
    }

    /// The payload: the bytes staged into the chain's slot.
    pub fn payload(&self) -> &'a [u8] {
        self.unit.get(self.payload_at..).unwrap_or_default()
    }

    /// Whether the fragment rode the reliable channel (the R bit).
    pub fn reliable(&self) -> bool {
        self.reliable
    }

    /// The fragment's sequence number.
    pub fn sn(&self) -> u64 {
        self.sn
    }

    /// Whether more fragments follow (the M bit).
    pub fn more(&self) -> bool {
        self.more
    }

    /// Whether the fragment carried an extension chain of its own.
    pub fn has_ext(&self) -> bool {
        self.has_ext
    }

    /// The priority its QoS extension carries, `Priority::DEFAULT` without one.
    pub fn priority(&self) -> crate::qos::Priority {
        self.priority
    }

    /// The chain-boundary markers it carries.
    #[cfg(feature = "reassembly")]
    pub fn markers(&self) -> crate::extfragment::FragmentMarkers {
        self.markers
    }
}

/// Whether this build's in-place receive delivers only what it can lend (`rx-lent-only`): a
/// record the lent form cannot carry is a counted refusal there, never an owned projection.
///
/// A constant and not only a `cfg`, as [`crate::tx_buf::TX_LEND_ONLY`] is, so a crate written for
/// the profile that projects (the AP's `wz-runtime-tokio`, whose shared-memory samples and
/// instrumented messages take the projection) refuses a build graph that unified the selector in.
pub const RX_LENT_ONLY: bool = cfg!(feature = "rx-lent-only");

/// Whether a record decoded into its owned message can reach the session's tables in this build.
/// `false` in a build that lends only (`rx-lent-only`) and lends every record, the control records
/// too (`rx-lent-control`), whose tables read no owned message for an instrument of their own (the
/// counters of `transport-stats`, the namespace strip of `routing-namespace`, a group's
/// `multicast-declarations` and `multicast-ingress-gate`), that inflates no batch for the copying
/// receive to read (`transport-compression`), and whose group, if it joins one, lends its records
/// as a link's are lent. That build is the cooperative C library's, whose receive is in place: a
/// `Poll(FramePayload)` it raises carries no message, and each table reads a batch through
/// `owned_records`, so the tables' readers of owned messages are left out of its text.
pub const OWNED_RECORDS: bool = !cfg!(all(
    feature = "rx-lent-only",
    feature = "rx-lent-control",
    not(feature = "transport-stats"),
    not(feature = "routing-namespace"),
    not(feature = "multicast-declarations"),
    not(feature = "multicast-ingress-gate"),
    not(feature = "transport-compression"),
    any(
        feature = "session-unicast",
        not(feature = "session-multicast")
    )
));

/// The owned messages of a delivered batch, for a table that reads them: `messages` in a build
/// whose tables take owned records ([`OWNED_RECORDS`]), and `None` in one that lends them all,
/// whose batches are lists of no size ([`FrameRecords`]).
#[cfg(feature = "alloc")]
#[inline(always)]
pub fn owned_records(
    messages: &[crate::network_message::NetworkMessage],
) -> Option<&[crate::network_message::NetworkMessage]> {
    if OWNED_RECORDS {
        Some(messages)
    } else {
        debug_assert!(
            messages.is_empty(),
            "a build that lends every record delivers no owned one"
        );
        None
    }
}

/// The test stand-in for this build's receive: `outcome`, a frame a test wrote as owned messages
/// (a `FramePayload`, or the plain-put lane's `FramePlainPuts`), is handed to `on_event` as the
/// receive of this build delivers that frame. Where the tables read owned records
/// ([`OWNED_RECORDS`]) that is the outcome itself. The build that lends every record raises no
/// outcome that carries a message, and its tables read none, so there the frame's batch is walked
/// where it lies and each record handed on lent (`report_lent_record`), as its receive hands it;
/// an outcome that carries no batch is handed as it is. A test of a table states its claim once
/// and checks it in the form the build ships.
// Its callers are the tests of the tables, each under the features of its own table: the limits'
// (a queryable), the observer's (a Push it routes, a subscriber's interest, a liveliness get), and
// the group reply sink's. The table tests of `pubsub` and `slot_observer` need a Push and a
// `pubsub-put`, which the observer's clause holds.
#[cfg(all(
    test,
    feature = "alloc",
    any(
        feature = "query-queryable",
        all(
            feature = "codec-push",
            any(
                feature = "pubsub-put",
                feature = "declare-subscriber",
                all(feature = "liveliness-get", feature = "liveliness-subscriber")
            )
        ),
        all(
            feature = "declare-subscriber",
            any(not(feature = "interest-answer"), feature = "codec-declare")
        ),
        all(
            feature = "session-multicast",
            feature = "codec-frame",
            feature = "codec-declare",
            feature = "declare-final",
            feature = "storage-profile",
            any(feature = "liveliness-token", feature = "declare-subscriber")
        )
    )
))]
pub(crate) fn deliver_frame(
    outcome: &DriverLoopOutcome,
    mut on_event: impl FnMut(IterationEvent<'_, '_>),
) {
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "rx-lent-only",
        feature = "rx-lent-control",
        not(feature = "transport-stats"),
        not(feature = "routing-namespace"),
        not(feature = "multicast-declarations"),
        not(feature = "multicast-ingress-gate"),
        not(feature = "transport-compression")
    ))]
    if lent_delivery::deliver(outcome, &mut on_event) {
        return;
    }
    on_event(IterationEvent::Poll(outcome));
}

/// `deliver_frame` in the build that lends every record: the build [`OWNED_RECORDS`] names, with
/// the unicast receive whose walk lends the records.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-frame",
    feature = "session-unicast",
    feature = "rx-lent-only",
    feature = "rx-lent-control",
    not(feature = "transport-stats"),
    not(feature = "routing-namespace"),
    not(feature = "multicast-declarations"),
    not(feature = "multicast-ingress-gate"),
    not(feature = "transport-compression")
))]
mod lent_delivery {
    use super::{
        report_lent_record, DriverLoopOutcome, EventSink, FrameRecords, IterationEvent,
        OWNED_RECORDS,
    };
    use crate::network_message::{new_record_buf, try_for_each_record, NetworkMessage, RecordForm};
    use alloc::vec::Vec;

    // The gate of this module is the condition of `OWNED_RECORDS`, written again: a condition
    // added to one and not to the other stops this build rather than feeding its tables a form
    // they do not read.
    const _: () = assert!(
        !OWNED_RECORDS,
        "the lent delivery of the tests is the build whose tables read no owned record"
    );

    /// Walk the batch `outcome` carries where it lies and hand each record to `on_event` lent, a
    /// batch with no record as the empty frame the walk reports; `false`, with nothing handed,
    /// for an outcome that carries no batch.
    pub(super) fn deliver(outcome: &DriverLoopOutcome, on_event: &mut dyn EventSink) -> bool {
        // The records the test wrote, where it wrote them as messages: each must come out of the
        // walk, or a fixture the wire cannot carry (a header of no message kind) would reach no
        // table here while the owned form of the same test hands it on.
        let (batch, written, reliable, sn, priority) = match outcome {
            DriverLoopOutcome::FramePayload {
                reliable,
                sn,
                priority,
                messages,
                ..
            } => (
                batch_of(messages),
                Some(messages.len()),
                *reliable,
                *sn,
                *priority,
            ),
            DriverLoopOutcome::FramePlainPuts {
                reliable,
                sn,
                priority,
                payload,
                ..
            } => (payload.to_vec(), None, *reliable, *sn, *priority),
            _ => return false,
        };
        let mut record = new_record_buf();
        let mut walked = 0usize;
        try_for_each_record(&batch, &mut record, RecordForm::LentControl, |one| {
            report_lent_record(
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
                &mut *on_event,
            );
            walked += 1;
            Ok(())
        })
        .expect("a frame a test writes is walked whole");
        if let Some(written) = written {
            assert_eq!(
                walked, written,
                "every message a test writes into a frame is walked as a record"
            );
        }
        on_event.end_records();
        if walked == 0 {
            on_event.event(IterationEvent::Poll(&DriverLoopOutcome::FramePayload {
                reliable,
                sn,
                messages: FrameRecords::new(),
                has_ext: false,
                extensions: Vec::new(),
                priority,
            }));
        }
        true
    }

    /// The batch a peer writes for `messages`: each record's bytes, in order.
    fn batch_of(messages: &[NetworkMessage]) -> Vec<u8> {
        let mut batch = Vec::new();
        for message in messages {
            let record = match message {
                #[cfg(feature = "codec-request")]
                NetworkMessage::Request(request) => {
                    request.try_as_borrowed().expect("a view").encode_to_vec()
                }
                #[cfg(feature = "codec-push")]
                NetworkMessage::Push(push) => {
                    push.try_as_borrowed().expect("a view").encode_to_vec()
                }
                #[cfg(feature = "codec-response-final")]
                NetworkMessage::ResponseFinal(done) => {
                    done.try_as_borrowed().expect("a view").encode_to_vec()
                }
                NetworkMessage::Oam(oam) => oam.try_as_borrowed().expect("a view").encode_to_vec(),
                NetworkMessage::Interest(interest) => {
                    interest.try_as_borrowed().expect("a view").encode_to_vec()
                }
                #[cfg(feature = "codec-response")]
                NetworkMessage::Response(response) => {
                    response.try_as_borrowed().expect("a view").encode_to_vec()
                }
                #[cfg(feature = "codec-declare")]
                NetworkMessage::Declare(declare) => {
                    declare.try_as_borrowed().expect("a view").encode_to_vec()
                }
                NetworkMessage::Unknown { body, .. } => body.clone(),
            };
            batch.extend_from_slice(&record);
        }
        batch
    }
}

/// The records a [`DriverLoopOutcome::FramePayload`] carries: the owned messages where the tables
/// read them ([`OWNED_RECORDS`]), and, in the build that lends every record, a list of no size that
/// is always empty, so an outcome dropped there (a handshake's, a refusal, an empty frame) links no
/// drop of an owned message. A test build of this crate keeps the list, which its fixtures fill.
/// `FrameRecords::new()` and [`frame_records`] are the spellings both forms share.
#[cfg(all(
    feature = "alloc",
    any(
        test,
        not(feature = "rx-lent-only"),
        not(feature = "rx-lent-control"),
        feature = "transport-stats",
        feature = "routing-namespace",
        feature = "multicast-declarations",
        feature = "multicast-ingress-gate",
        feature = "transport-compression",
        all(feature = "session-multicast", not(feature = "session-unicast"))
    )
))]
pub type FrameRecords = Vec<crate::network_message::NetworkMessage>;

#[cfg(all(
    feature = "alloc",
    not(any(
        test,
        not(feature = "rx-lent-only"),
        not(feature = "rx-lent-control"),
        feature = "transport-stats",
        feature = "routing-namespace",
        feature = "multicast-declarations",
        feature = "multicast-ingress-gate",
        feature = "transport-compression",
        all(feature = "session-multicast", not(feature = "session-unicast"))
    ))
))]
pub use no_records::{frame_records, FrameRecords};

/// [`FrameRecords`] of a batch a copying decode made: the batch itself, where the tables read owned
/// records.
#[cfg(all(
    feature = "alloc",
    any(
        test,
        not(feature = "rx-lent-only"),
        not(feature = "rx-lent-control"),
        feature = "transport-stats",
        feature = "routing-namespace",
        feature = "multicast-declarations",
        feature = "multicast-ingress-gate",
        feature = "transport-compression",
        all(feature = "session-multicast", not(feature = "session-unicast"))
    )
))]
#[inline(always)]
pub fn frame_records(messages: Vec<crate::network_message::NetworkMessage>) -> FrameRecords {
    messages
}

#[cfg(all(
    feature = "alloc",
    not(any(
        test,
        not(feature = "rx-lent-only"),
        not(feature = "rx-lent-control"),
        feature = "transport-stats",
        feature = "routing-namespace",
        feature = "multicast-declarations",
        feature = "multicast-ingress-gate",
        feature = "transport-compression",
        all(feature = "session-multicast", not(feature = "session-unicast"))
    ))
))]
mod no_records {
    use alloc::vec::Vec;

    use crate::network_message::NetworkMessage;

    /// The records of a batch in the build that lends every record: none. See the list form of
    /// [`super::FrameRecords`].
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct FrameRecords;

    impl FrameRecords {
        /// The empty list, the only one there is.
        pub const fn new() -> Self {
            Self
        }
    }

    // A table reads the list as a slice (`owned_records`, `iter`, `is_empty`) in either form;
    // this one is always empty.
    impl core::ops::Deref for FrameRecords {
        type Target = [NetworkMessage];

        fn deref(&self) -> &[NetworkMessage] {
            Default::default()
        }
    }

    impl core::ops::DerefMut for FrameRecords {
        fn deref_mut(&mut self) -> &mut [NetworkMessage] {
            Default::default()
        }
    }

    impl<'a> IntoIterator for &'a FrameRecords {
        type Item = &'a NetworkMessage;
        type IntoIter = core::slice::Iter<'a, NetworkMessage>;

        fn into_iter(self) -> Self::IntoIter {
            self.iter()
        }
    }

    impl<'a> IntoIterator for &'a mut FrameRecords {
        type Item = &'a mut NetworkMessage;
        type IntoIter = core::slice::IterMut<'a, NetworkMessage>;

        fn into_iter(self) -> Self::IntoIter {
            self.iter_mut()
        }
    }

    /// [`FrameRecords`] of a batch a copying decode made. The receive of this build is in place and
    /// lends every record, so only a decode that is not (the copying receive of a `Frame`, a
    /// reassembled chain handed up as an owned `Fragment`, a group member's retractions taken as one
    /// batch) makes one; its records go where the tables would leave them, unread, and a debug build
    /// stops at one, as [`super::owned_records`] does.
    #[inline(always)]
    pub fn frame_records(messages: Vec<NetworkMessage>) -> FrameRecords {
        debug_assert!(
            messages.is_empty(),
            "a build that lends every record decodes no owned one"
        );
        FrameRecords
    }
}

// The list is the owned one exactly where the tables read owned records: a selector that drifts
// from `OWNED_RECORDS` does not build.
#[cfg(all(feature = "alloc", not(test)))]
const _: () = assert!(
    OWNED_RECORDS == (core::mem::size_of::<FrameRecords>() != 0),
    "an outcome holds owned records exactly where the tables read them"
);

/// A record the in-place receive path lent whose lent form does not represent it (a sliced
/// payload, a key past the room it is composed in, a timestamp stack): the caller delivers its
/// owned projection instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwedToProjection;

/// One record of an inbound `Frame` decoded where the frame lies, with the
/// frame's own reliability, SN and priority: what [`IterationEvent::InPlace`]
/// carries.
///
/// Three kinds travel this way on every build: a Push ([`Self::push`]), a
/// Request ([`Self::request`]) and a Response ([`Self::response`]), each read by
/// the registry that consumes it (the subscribers, the queryables, the pending
/// gets); a record of any other kind is decoded into its owned message and
/// reported as `Poll(FramePayload)`.
///
/// Where control records are lent (`rx-lent-control`: the per-session slot profile,
/// and a heap engine whose every record is read in place) the control kinds travel
/// this way too: a Declare (`declare`), an Interest (`interest`) and a ResponseFinal
/// (`response_final`). Their owned messages are what the slot profile cannot build:
/// the boxed `DeclareOwned` and the lists it carries are heap, and the same
/// mirror at the inline profile would put the spread of the codecs' widest bodies
/// into the one record buffer of every pump and refuse a keyexpr past the codec's
/// own text bound, which the decode where the frame lies reads whole. Exactly one
/// accessor answers `Some`.
///
/// `'a` is the borrow of the decoded record, lent for the call; `'f` is the
/// frame's, the bytes its keys, payloads and text lie in, in which the codec's
/// lent messages are invariant.
#[derive(Clone, Copy, Debug)]
pub struct InPlaceRecord<'a, 'f> {
    reliable: bool,
    sn: u64,
    priority: crate::qos::Priority,
    // Where an accessor reads it: a lending build that reads no control kind off
    // the wire (no `rx-control`, no lent ResponseFinal) has no record to lend.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        all(
            feature = "rx-lent-control",
            feature = "codec-frame",
            any(
                feature = "rx-control",
                all(feature = "codec-response-final", feature = "rx-response")
            )
        )
    ))]
    record: RecordView<'a, 'f>,
    // The member of a group that sent the record, by whose own ids the keys it names are read
    // (0: the one peer of a link), and whether the keyexpr it declares is past what that member
    // may hold. Only a group that lends its records and keeps its members apart has a member.
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "session-unicast",
        feature = "rx-lent-control",
        any(not(feature = "transport-stats"), feature = "reassembly"),
        not(feature = "routing-namespace"),
        not(feature = "multicast-declarations"),
        not(feature = "multicast-ingress-gate")
    ))]
    sender: u64,
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "session-unicast",
        feature = "rx-lent-control",
        any(not(feature = "transport-stats"), feature = "reassembly"),
        not(feature = "routing-namespace"),
        not(feature = "multicast-declarations"),
        not(feature = "multicast-ingress-gate")
    ))]
    past_sender_bound: bool,
    // The QoS the host's ingress gave the record (`Admission::DeliverWith`), which the dispatch
    // delivers it with in place of the one its chain carries. Only a heap engine runs an ingress.
    #[cfg(feature = "alloc")]
    effective_qos: Option<crate::sample::QosLevel>,
    _frame: core::marker::PhantomData<(&'a (), &'f [u8])>,
}

/// The kind of a record of a frame (`InPlaceRecord::kind`): the kind as data, the same in every
/// build, so a sink's one switch on it compiles whatever kinds the build reads off the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordKind {
    /// A Push: a put or a delete for the subscribers.
    Push,
    /// A Request: a query for the queryables.
    Request,
    /// A Response: a reply for a pending get.
    Response,
    /// A ResponseFinal: the end of a pending get's replies.
    ResponseFinal,
    /// A Declare: a peer's declaration for the control tables.
    Declare,
    /// An Interest: a peer's interest for the control tables.
    Interest,
    /// An Oam: a mesh's topology, for a heap host's planes of it.
    Oam,
}

/// A record of a frame read where the frame lies, by kind: the one record type of the receive.
/// The walk hands it on as it read it (`WalkedRecord::Lent`), and an [`InPlaceRecord`] lends the
/// same view with the frame's place, as zenoh-pico's walk hands each receiver the one
/// `_z_network_message_t` it decoded (`vendor/zenoh-pico/src/session/rx.c` @
/// `z_result_t _z_handle_network_message(`).
///
/// Only the unicast receive path builds one (and the tests that stand in for
/// it, each under its own registry's features); a build without it still has
/// the type, so that the record's accessors are the same API in every build,
/// and may construct no variant.
#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-response",
    all(
        feature = "rx-lent-control",
        feature = "codec-frame",
        any(
            feature = "rx-control",
            all(feature = "codec-response-final", feature = "rx-response")
        )
    )
))]
#[cfg_attr(
    not(any(
        feature = "session-unicast",
        all(feature = "session-multicast", not(feature = "alloc"))
    )),
    allow(dead_code)
)]
#[derive(Clone, Copy, Debug)]
pub(crate) enum RecordView<'a, 'f> {
    /// Never made: it holds the lifetimes in a build that reads no kind of record.
    #[allow(dead_code)]
    Never(
        core::convert::Infallible,
        core::marker::PhantomData<(&'a (), &'f ())>,
    ),
    #[cfg(all(
        feature = "codec-push",
        any(
            all(
                feature = "alloc",
                any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
            ),
            feature = "rx-push"
        )
    ))]
    /// A Push: its view, which holds its extension chains as the bytes they occupy, and the
    /// extensions its delivery reads, picked out as they were decoded.
    Push(&'a crate::network_message::PushRead<'f>),
    #[cfg(feature = "codec-request")]
    /// A Request: its view, its extension chains as the bytes they occupy.
    Request(&'a wz_codecs::request::RequestView<'f>),
    #[cfg(all(
        feature = "codec-response",
        any(
            all(
                feature = "alloc",
                any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
            ),
            feature = "rx-response"
        )
    ))]
    /// A Response: its view.
    Response(&'a wz_codecs::response::ResponseView<'f>),
    #[cfg(all(
        feature = "rx-lent-control",
        feature = "codec-declare",
        feature = "rx-control"
    ))]
    /// A Declare, where control records are lent.
    Declare(&'a wz_codecs::declare::DeclareView<'f>),
    #[cfg(all(
        feature = "rx-lent-control",
        feature = "codec-frame",
        feature = "codec-response-final",
        feature = "rx-response"
    ))]
    /// A ResponseFinal, where control records are lent.
    ResponseFinal(&'a wz_codecs::response_final::ResponseFinalView<'f>),
    #[cfg(all(feature = "alloc", feature = "rx-lent-control", feature = "rx-control"))]
    /// An Oam, where control records are lent to a heap host: what a mesh's topology is read off.
    Oam(&'a wz_codecs::oam::OamView<'f>),
    #[cfg(all(
        feature = "rx-lent-control",
        feature = "codec-frame",
        feature = "rx-control"
    ))]
    /// An Interest, where control records are lent.
    Interest(&'a wz_codecs::interest::InterestView<'f>),
}

impl<'a, 'f> InPlaceRecord<'a, 'f> {
    /// The record `record`, the view the walk read, of a frame at `sn` on the `reliable` channel
    /// and `priority` band: the one constructor, whatever the kind. Built by the unicast receive
    /// path (`lent_in_place`), the group's lent retractions, and the tests that stand in for them.
    // The record's own condition, and then its callers', each written as the caller's own gate:
    // the walk's `WalkedRecord::Lent` arm, the group's member scope and retractions, and the test
    // modules (and tests) that make a record.
    #[cfg(all(
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            all(
                feature = "rx-lent-control",
                feature = "codec-frame",
                any(
                    feature = "rx-control",
                    all(feature = "codec-response-final", feature = "rx-response")
                )
            )
        ),
        any(
            // `lent_in_place`'s `WalkedRecord::Lent` arm.
            all(
                feature = "codec-frame",
                any(
                    feature = "session-unicast",
                    all(feature = "session-multicast", not(feature = "alloc"))
                ),
                any(
                    feature = "codec-push",
                    feature = "codec-request",
                    feature = "codec-response",
                    feature = "rx-lent-control"
                ),
                any(
                    all(
                        feature = "codec-push",
                        any(
                            all(
                                feature = "alloc",
                                any(
                                    test,
                                    not(feature = "rx-lent-control"),
                                    feature = "routing-namespace"
                                )
                            ),
                            feature = "rx-push"
                        )
                    ),
                    feature = "codec-request",
                    all(
                        feature = "codec-response",
                        any(
                            all(
                                feature = "alloc",
                                any(
                                    test,
                                    not(feature = "rx-lent-control"),
                                    feature = "routing-namespace"
                                )
                            ),
                            feature = "rx-response"
                        )
                    ),
                    all(feature = "rx-lent-control", feature = "rx-control"),
                    all(
                        feature = "rx-lent-control",
                        feature = "codec-response-final",
                        feature = "rx-response"
                    )
                )
            ),
            // `scope_lent_record`.
            all(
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
                feature = "codec-close"
            ),
            // `MulticastDispatcher::hand_member_retractions`.
            all(
                feature = "alloc",
                feature = "codec-declare",
                feature = "session-unicast",
                feature = "rx-lent-control",
                any(not(feature = "transport-stats"), feature = "reassembly"),
                not(feature = "routing-namespace"),
                not(feature = "multicast-declarations"),
                not(feature = "multicast-ingress-gate"),
                feature = "codec-frame",
                feature = "codec-join",
                feature = "codec-close"
            ),
            // The tests that make a record of their own; the rest lie within the gates above.
            all(
                test,
                any(
                    // `observer`'s queryable interest replies.
                    all(
                        feature = "alloc",
                        feature = "query-queryable",
                        feature = "declare-queryable",
                        any(feature = "liveliness-token", feature = "declare-subscriber"),
                        feature = "interest-answer",
                        feature = "rx-lent-control",
                        feature = "rx-control"
                    ),
                    // `reply::in_place`.
                    all(feature = "codec-response", feature = "query-reply"),
                    // `pubsub::in_place`.
                    all(feature = "alloc", feature = "pubsub-put"),
                    // `query::in_place`.
                    all(
                        feature = "codec-request",
                        feature = "alloc",
                        feature = "query-queryable"
                    ),
                    // `slot_observer`'s record fan.
                    all(
                        feature = "codec-push",
                        feature = "codec-declare",
                        feature = "pubsub-put",
                        feature = "declare-subscriber",
                        feature = "rx-lent-control",
                        feature = "rx-control"
                    ),
                    // `declare::lent_tests`.
                    all(
                        feature = "rx-lent-control",
                        feature = "codec-declare",
                        feature = "codec-response-final",
                        feature = "declare-subscriber",
                        feature = "declare-queryable",
                        feature = "liveliness-token",
                        feature = "liveliness-subscriber",
                        feature = "liveliness-get",
                        feature = "keyexpr-includes"
                    )
                )
            )
        )
    ))]
    pub(crate) fn of_frame(
        record: RecordView<'a, 'f>,
        reliable: bool,
        sn: u64,
        priority: crate::qos::Priority,
    ) -> Self {
        Self {
            reliable,
            sn,
            priority,
            record,
            #[cfg(all(
                feature = "session-multicast",
                feature = "alloc",
                feature = "codec-declare",
                feature = "session-unicast",
                feature = "rx-lent-control",
                any(not(feature = "transport-stats"), feature = "reassembly"),
                not(feature = "routing-namespace"),
                not(feature = "multicast-declarations"),
                not(feature = "multicast-ingress-gate")
            ))]
            sender: 0,
            #[cfg(all(
                feature = "session-multicast",
                feature = "alloc",
                feature = "codec-declare",
                feature = "session-unicast",
                feature = "rx-lent-control",
                any(not(feature = "transport-stats"), feature = "reassembly"),
                not(feature = "routing-namespace"),
                not(feature = "multicast-declarations"),
                not(feature = "multicast-ingress-gate")
            ))]
            past_sender_bound: false,
            #[cfg(feature = "alloc")]
            effective_qos: None,
            _frame: core::marker::PhantomData,
        }
    }

    /// Whether the carrying frame rode the reliable channel.
    pub fn reliable(&self) -> bool {
        self.reliable
    }

    /// The QoS the host's ingress gave this record, `None` when it is delivered with the QoS its
    /// chain carries: what the dispatch of a Push or a Request reads before its chain.
    #[inline(always)]
    pub fn effective_qos(&self) -> Option<crate::sample::QosLevel> {
        #[cfg(feature = "alloc")]
        {
            self.effective_qos
        }
        #[cfg(not(feature = "alloc"))]
        {
            None
        }
    }

    /// This record, delivered with `qos` ([`Admission::DeliverWith`]).
    #[cfg(feature = "alloc")]
    pub fn with_effective_qos(mut self, qos: crate::sample::QosLevel) -> Self {
        self.effective_qos = Some(qos);
        self
    }

    /// The carrying frame's sequence number.
    pub fn sn(&self) -> u64 {
        self.sn
    }

    /// The carrying frame's priority band.
    pub fn priority(&self) -> crate::qos::Priority {
        self.priority
    }

    /// The sender of the record among those whose declarations one table of the session holds:
    /// the tag of the member of a group that sent it, under which the keyexpr ids it names are
    /// read and bound ([`crate::wire_id::sender_peer_key`]), or 0 for the one peer of a link.
    pub fn sender(&self) -> u64 {
        #[cfg(all(
            feature = "session-multicast",
            feature = "alloc",
            feature = "codec-declare",
            feature = "session-unicast",
            feature = "rx-lent-control",
            any(not(feature = "transport-stats"), feature = "reassembly"),
            not(feature = "routing-namespace"),
            not(feature = "multicast-declarations"),
            not(feature = "multicast-ingress-gate")
        ))]
        {
            self.sender
        }
        #[cfg(not(all(
            feature = "session-multicast",
            feature = "alloc",
            feature = "codec-declare",
            feature = "session-unicast",
            feature = "rx-lent-control",
            any(not(feature = "transport-stats"), feature = "reassembly"),
            not(feature = "routing-namespace"),
            not(feature = "multicast-declarations"),
            not(feature = "multicast-ingress-gate")
        )))]
        {
            0
        }
    }

    /// This record as sent by the group member tagged `sender`.
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "session-unicast",
        feature = "rx-lent-control",
        any(not(feature = "transport-stats"), feature = "reassembly"),
        not(feature = "routing-namespace"),
        not(feature = "multicast-declarations"),
        not(feature = "multicast-ingress-gate"),
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn sent_by(mut self, sender: u64) -> Self {
        self.sender = sender;
        self
    }

    /// This record, a keyexpr declaration its member made past the ids it may hold
    /// (`MAX_MEMBER_KEYEXPRS`): the table of the session's aliases binds nothing for it and
    /// counts it as one it has no room for.
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "session-unicast",
        feature = "rx-lent-control",
        any(not(feature = "transport-stats"), feature = "reassembly"),
        not(feature = "routing-namespace"),
        not(feature = "multicast-declarations"),
        not(feature = "multicast-ingress-gate"),
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn past_sender_bound(mut self) -> Self {
        self.past_sender_bound = true;
        self
    }

    /// Whether the record's member had declared as many keyexprs as it may hold
    /// ([`Self::past_sender_bound`]).
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "session-unicast",
        feature = "rx-lent-control",
        any(not(feature = "transport-stats"), feature = "reassembly"),
        not(feature = "routing-namespace"),
        not(feature = "multicast-declarations"),
        not(feature = "multicast-ingress-gate")
    ))]
    pub(crate) fn is_past_sender_bound(&self) -> bool {
        self.past_sender_bound
    }

    /// The Push, as its view: its keyexpr and payload ranges of the frame, and its extension chains
    /// as the bytes they occupy, walked where they lie. `None` when the record is of another kind.
    ///
    /// Always `None` in a build that reads no Push off the wire (`rx-push`).
    #[cfg(feature = "codec-push")]
    pub fn push(&self) -> Option<&'a wz_codecs::push::PushView<'f>> {
        match self.record {
            #[cfg(any(
                all(
                    feature = "alloc",
                    any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
                ),
                feature = "rx-push"
            ))]
            RecordView::Push(push) => Some(&push.view),
            #[allow(unreachable_patterns)]
            _ => None,
        }
    }

    /// The Push as the reader read it: its view, and the extensions its delivery reads, picked out
    /// of its chains as the reader decoded them, so the delivery walks no chain again. `None`
    /// when the record is of another kind, and always in a build that reads no Push off the wire.
    // Read by the delivery of a lent Push (`pubsub`'s `in_place`).
    #[cfg(all(
        feature = "storage-profile",
        any(feature = "pubsub-put", feature = "pubsub-delete")
    ))]
    pub(crate) fn push_read(&self) -> Option<&'a crate::network_message::PushRead<'f>> {
        match self.record {
            #[cfg(any(
                all(
                    feature = "alloc",
                    any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
                ),
                feature = "rx-push"
            ))]
            RecordView::Push(push) => Some(push),
            #[allow(unreachable_patterns)]
            _ => None,
        }
    }

    /// The Request, as its view: its keyexpr and body ranges of the frame, and its extension chains as
    /// the bytes they occupy, walked where they lie (a chain is not held, so a Request is a few words
    /// however many extensions it may carry). `None` when the record is of another kind.
    #[cfg(feature = "codec-request")]
    pub fn request(&self) -> Option<&'a wz_codecs::request::RequestView<'f>> {
        match self.record {
            RecordView::Request(request) => Some(request),
            #[allow(unreachable_patterns)]
            _ => None,
        }
    }

    /// The Response, read as its view where its frame lies: a few words and the bytes
    /// its keyexpr, extensions and body occupy. `None` when the record is of another kind.
    ///
    /// Always `None` in a build that reads no Response off the wire (`rx-response`).
    #[cfg(feature = "codec-response")]
    pub fn response(&self) -> Option<&'a wz_codecs::response::ResponseView<'f>> {
        match self.record {
            #[cfg(any(
                all(
                    feature = "alloc",
                    any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
                ),
                feature = "rx-response"
            ))]
            RecordView::Response(response) => Some(response),
            #[allow(unreachable_patterns)]
            _ => None,
        }
    }

    /// The Declare, as it is decoded, its keyexpr, extensions and inner body
    /// ranges of the frame. `None` when the record is of another kind.
    ///
    /// Always `None` in a build that does not lend its control records
    /// (`rx-lent-control`), where a Declare arrives as an owned message of
    /// `Poll(FramePayload)`, or reads none off the wire (`rx-control`). Present in every
    /// build with the codec, so a consumer reads both forms whatever the build lends.
    #[cfg(feature = "codec-declare")]
    pub fn declare(&self) -> Option<&'a wz_codecs::declare::DeclareView<'f>> {
        #[cfg(all(feature = "rx-lent-control", feature = "rx-control"))]
        if let RecordView::Declare(declare) = self.record {
            return Some(declare);
        }
        None
    }

    /// The ResponseFinal, as its view reads it. `None` when the record is of another
    /// kind, and always in a build that does not lend its control records
    /// (`rx-lent-control`) or reads no Response off the wire (`rx-response`).
    #[cfg(all(feature = "codec-frame", feature = "codec-response-final"))]
    pub fn response_final(&self) -> Option<&'a wz_codecs::response_final::ResponseFinalView<'f>> {
        #[cfg(all(feature = "rx-lent-control", feature = "rx-response"))]
        if let RecordView::ResponseFinal(response_final) = self.record {
            return Some(response_final);
        }
        None
    }

    /// Whether the record is a Response or a ResponseFinal: what the pending gets alone read, so
    /// a dispatch that tells the record's kind hands it to them and to no other plane.
    pub fn is_reply(&self) -> bool {
        #[cfg(feature = "codec-response")]
        if self.response().is_some() {
            return true;
        }
        #[cfg(all(feature = "codec-frame", feature = "codec-response-final"))]
        if self.response_final().is_some() {
            return true;
        }
        false
    }

    /// The Interest, as its view reads it, its keyexpr and extensions ranges of the
    /// frame. `None` when the record is of another kind, and always in a build that
    /// does not lend its control records (`rx-lent-control`) or reads none off the
    /// wire (`rx-control`).
    #[cfg(feature = "codec-frame")]
    pub fn interest(&self) -> Option<&'a wz_codecs::interest::InterestView<'f>> {
        #[cfg(all(feature = "rx-lent-control", feature = "rx-control"))]
        if let RecordView::Interest(interest) = self.record {
            return Some(interest);
        }
        None
    }
    /// The Oam, as its view reads it. `None` when the record is of another kind, and always in a
    /// build that does not lend its control records (`rx-lent-control`) or reads none off the
    /// wire (`rx-control`).
    #[cfg(all(feature = "alloc", feature = "codec-frame"))]
    pub fn oam(&self) -> Option<&'a wz_codecs::oam::OamView<'f>> {
        #[cfg(all(feature = "rx-lent-control", feature = "rx-control"))]
        if let RecordView::Oam(oam) = self.record {
            return Some(oam);
        }
        None
    }

    /// What the record is, as data: the one question a sink switches on to hand the record to the
    /// one plane that reads it, as zenoh-pico's dispatch switches on the record's tag
    /// (`vendor/zenoh-pico/src/session/rx.c` @ `switch (msg->_tag) {`).
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        all(
            feature = "rx-lent-control",
            feature = "codec-frame",
            any(
                feature = "rx-control",
                all(feature = "codec-response-final", feature = "rx-response")
            )
        )
    ))]
    pub fn kind(&self) -> RecordKind {
        match self.record {
            RecordView::Never(never, _) => match never {},
            #[cfg(all(
                feature = "codec-push",
                any(
                    all(
                        feature = "alloc",
                        any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
                    ),
                    feature = "rx-push"
                )
            ))]
            RecordView::Push(_) => RecordKind::Push,
            #[cfg(feature = "codec-request")]
            RecordView::Request(_) => RecordKind::Request,
            #[cfg(all(
                feature = "codec-response",
                any(
                    all(
                        feature = "alloc",
                        any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
                    ),
                    feature = "rx-response"
                )
            ))]
            RecordView::Response(_) => RecordKind::Response,
            #[cfg(all(
                feature = "rx-lent-control",
                feature = "codec-declare",
                feature = "rx-control"
            ))]
            RecordView::Declare(_) => RecordKind::Declare,
            #[cfg(all(
                feature = "rx-lent-control",
                feature = "codec-frame",
                feature = "codec-response-final",
                feature = "rx-response"
            ))]
            RecordView::ResponseFinal(_) => RecordKind::ResponseFinal,
            #[cfg(all(
                feature = "rx-lent-control",
                feature = "codec-frame",
                feature = "rx-control"
            ))]
            RecordView::Interest(_) => RecordKind::Interest,
            #[cfg(all(feature = "alloc", feature = "rx-lent-control", feature = "rx-control"))]
            RecordView::Oam(_) => RecordKind::Oam,
        }
    }

    /// The record as the owned message a receive that decodes whole hands: what a host that needs
    /// one record's owned form (a policy that rewrites it, a refusal that charges it) makes of
    /// it, once. `None` for a kind this has no owned projection of, and for a view the
    /// projection refuses.
    #[cfg(feature = "alloc")]
    pub fn to_message(&self) -> Option<crate::network_message::NetworkMessage> {
        use crate::network_message::NetworkMessage;
        #[cfg(feature = "codec-push")]
        if let Some(push) = self.push() {
            let push = crate::wire::push_of_view(push).ok()?;
            return Some(NetworkMessage::Push(alloc::boxed::Box::new(push)));
        }
        #[cfg(feature = "codec-request")]
        if let Some(request) = self.request() {
            let request = crate::wire::request_of_view(request).ok()?;
            return Some(NetworkMessage::Request(alloc::boxed::Box::new(request)));
        }
        #[cfg(feature = "codec-response")]
        if let Some(response) = self.response() {
            let response = crate::wire::response_of_view(response).ok()?;
            return Some(NetworkMessage::Response(alloc::boxed::Box::new(response)));
        }
        #[cfg(all(feature = "rx-lent-control", feature = "codec-frame"))]
        if let Some(message) = crate::network_message::control_message_of(self) {
            return Some(message);
        }
        None
    }

    /// The record as a receive that decodes whole reports it: a `Poll(FramePayload)` of its one
    /// owned message ([`Self::to_message`]) at its frame's reliability, sequence number and band,
    /// the QoS the host's ingress gave it written in. What a host whose readers take owned
    /// messages is handed ([`OwnedFrames`]). `None` where `to_message` gives none, and for a QoS
    /// the message's chain has no room for.
    #[cfg(feature = "alloc")]
    pub fn to_owned_outcome(&self) -> Option<DriverLoopOutcome> {
        let message = self.to_message()?;
        let message = match self.effective_qos() {
            Some(qos) => with_ingress_qos(message, qos)?,
            None => message,
        };
        Some(DriverLoopOutcome::FramePayload {
            reliable: self.reliable,
            sn: self.sn,
            messages: frame_records(alloc::vec![message]),
            has_ext: false,
            extensions: alloc::vec::Vec::new(),
            priority: self.priority,
        })
    }
}

/// `message` with `qos`, the QoS a host's ingress gave it, written into its QoS extension: a
/// Push's or a Request's, the kinds whose QoS an ingress sets; any other kind as it came. `None`
/// for a chain with no room for the entry.
#[cfg(feature = "alloc")]
fn with_ingress_qos(
    mut message: crate::network_message::NetworkMessage,
    qos: crate::sample::QosLevel,
) -> Option<crate::network_message::NetworkMessage> {
    use crate::network_message::NetworkMessage;
    match &mut message {
        #[cfg(feature = "codec-push")]
        NetworkMessage::Push(push) => crate::declare_ext_qos::set_push_qos(push, qos).ok()?,
        #[cfg(feature = "codec-request")]
        NetworkMessage::Request(request) => {
            crate::declare_ext_qos::set_request_qos(request, qos).ok()?
        }
        _ => {
            let _ = qos;
        }
    }
    Some(message)
}

/// A host whose readers take owned messages, over the sink it hands them to: every event as it
/// came, and each record lent where its frame lies handed as the owned batch of its one message
/// ([`InPlaceRecord::to_owned_outcome`]). The owned form is made by the host that reads it, so the
/// receive walks every frame the one way, whoever reads it.
#[cfg(feature = "alloc")]
pub struct OwnedFrames<'s, S: ?Sized> {
    sink: &'s mut S,
}

#[cfg(feature = "alloc")]
impl<'s, S: EventSink + ?Sized> OwnedFrames<'s, S> {
    /// The host over `sink`.
    pub fn new(sink: &'s mut S) -> Self {
        Self { sink }
    }
}

#[cfg(feature = "alloc")]
impl<S: EventSink + ?Sized> EventSink for OwnedFrames<'_, S> {
    fn event(&mut self, event: IterationEvent<'_, '_>) {
        match event {
            IterationEvent::InPlace(record) => self.record(record),
            other => self.sink.event(other),
        }
    }

    fn judges(&self) -> bool {
        self.sink.judges()
    }

    fn admit(&mut self, facts: &crate::judged::JudgedFacts<'_>) -> Admission {
        self.sink.admit(facts)
    }

    fn record(&mut self, record: InPlaceRecord<'_, '_>) {
        if let Some(outcome) = record.to_owned_outcome() {
            self.sink.event(IterationEvent::Poll(&outcome));
        }
    }

    fn end_records(&mut self) {
        self.sink.end_records();
    }
}

impl IterationEvent<'_, '_> {
    /// Whether the event hands the application a `Push`: a record lent where its
    /// frame lies ([`IterationEvent::InPlace`]), or, on the heap profile, an owned
    /// batch with a Push in it ([`IterationEvent::Poll`] of a `FramePayload`).
    ///
    /// The one question a consumer that only wants to know a Push arrived asks, whichever
    /// profile delivered it: the two forms are different events, and a reader that
    /// matched only one of them would miss every Push the other delivers.
    #[cfg(feature = "codec-push")]
    pub fn delivers_push(&self) -> bool {
        match self {
            IterationEvent::InPlace(record) => record.push().is_some(),
            #[cfg(feature = "alloc")]
            IterationEvent::Poll(DriverLoopOutcome::FramePayload { messages, .. }) => {
                owned_records(messages).is_some_and(|messages| {
                    messages
                        .iter()
                        .any(|m| matches!(m, crate::network_message::NetworkMessage::Push(_)))
                })
            }
            _ => false,
        }
    }
}

/// Where a receive path reports what it reads: every [`IterationEvent`], and, apart from
/// them, the records of a frame it LENDS.
///
/// The two are different callees on purpose. A record is lent while the frame it lies in
/// is still on the stack under the walk, so what answers it is on top of the receive; an
/// event that is not a lent record (the application layer's wake, a handshake's outcome, a
/// timer) is raised with no frame lent. A layer that sends work of its own (a query it was
/// asked to make, a put that came due) does it in [`Self::event`] and not in
/// [`Self::record`], and the call graph of the image says so: the walk calls `record`
/// of the sink it was handed, so what `record` reaches is what a stack bound adds to the
/// frame of the receive, and what only `event` reaches is not.
///
/// The unicast receive (`drive`, `unicast_rx`, `transport_timers`) takes its sink as a type
/// parameter and not as a trait object: a build drives its sessions through one sink, so the
/// receive calls that sink's methods directly and is one body for it.
///
/// Every `FnMut(IterationEvent)` is a sink whose `record` is the in-place event, which is
/// what the heap profile and the tests pass.
pub trait EventSink {
    /// One event of the session's drive loop.
    fn event(&mut self, event: IterationEvent<'_, '_>);

    /// Whether this host judges the records it is handed ([`Self::admit`]): a host that states
    /// an ingress answers `true`, and the walk reads the facts of each record for it. Defaults to
    /// `false`, so a host with no policy has no record's facts read.
    #[cfg(feature = "alloc")]
    fn judges(&self) -> bool {
        false
    }

    /// Whether the record whose facts are `facts`, read by the one receive walk, lent or owned,
    /// is handed at all: as it was read, with the QoS the host's ingress gives it, or nowhere.
    /// Asked once for each record, before it is handed, and only of a host that judges
    /// ([`Self::judges`]).
    #[cfg(feature = "alloc")]
    fn admit(&mut self, _facts: &crate::judged::JudgedFacts<'_>) -> Admission {
        Admission::Deliver
    }

    /// One record of an inbound frame, lent for the call. Defaults to the event that
    /// carries it ([`IterationEvent::InPlace`]).
    fn record(&mut self, record: InPlaceRecord<'_, '_>) {
        self.event(IterationEvent::InPlace(record));
    }

    /// One inbound `Fragment`, staged into its chain where its unit lies. Defaults to the event
    /// that carries it ([`IterationEvent::InPlaceFragment`]). A host none of whose readers takes a
    /// fragment answers nothing here, so the staging pays nothing for telling it: the chain the
    /// fragment completes reaches the host as records all the same.
    fn fragment(&mut self, fragment: InPlaceFragment<'_>) {
        self.event(IterationEvent::InPlaceFragment(fragment));
    }

    /// Whether the host takes another record now. A host whose delivery has no room left for
    /// what one more record can hand it answers `false`, and the walk of a datagram the link
    /// keeps ([`Self::holds_datagram`]) stops before the next record, to go on from it on a later
    /// step. Asked only after a record was handed, so a step always moves on. Defaults to `true`.
    fn takes_another(&mut self) -> bool {
        true
    }

    /// The records of the frame just walked have been handed, all of them or as many as the host
    /// took: a host that put off what follows each record of a run does it now. Called once a
    /// frame, after its last record and before what the frame's walk answers is acted on. Defaults
    /// to nothing.
    fn end_records(&mut self) {}

    /// Whether the datagram being dispatched stays where the link holds it when its dispatch
    /// stops before its end, to be lent again whole on a later step. Defaults to `false`: what
    /// follows the first message is then parked as a copy, or, with no allocator, read at once.
    fn holds_datagram(&self) -> bool {
        false
    }

    /// The records handed from here on lie in `message`, a message rejoined from its fragments and
    /// kept in the buffer its chain was staged into, until [`Self::end_rejoined`]. Defaults to
    /// nothing.
    fn lend_rejoined(&mut self, _message: &crate::byte_cells::KeptBytes) {}

    /// The records of `message` are handed. A host that keeps what it was handed past the call
    /// keeps `message` with it, for as long as it reads them there: no chain is staged into its
    /// buffer until it drops. Defaults to dropping it, which gives the buffer back at once.
    fn end_rejoined(&mut self, _message: crate::byte_cells::KeptBytes) {}

    /// Walk the records of a payload lent where it lies (`walk`) into this sink, each handed
    /// before the next is decoded: how far the walk read, and whether it stopped before a record
    /// this sink took no further (`walk` allowing it). What every lent `Frame` and rejoined
    /// message of a face is read through, a link's and a group's member's alike.
    // Out of line and over the sink's own type: a link's read reaches it directly, and the group's
    // receive, which holds the sink as an object, through the sink's table, so the session's sink
    // has one record walk whichever face the payload came by, and no caller takes a copy of it.
    #[cfg(any(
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
    ))]
    #[inline(never)]
    fn walk_lent(
        &mut self,
        walk: LentWalk<'_>,
    ) -> Result<(usize, bool), crate::parse_error::InboundParseError> {
        walk_lent_payload(walk, self)
    }
}

impl<F: FnMut(IterationEvent<'_, '_>) + ?Sized> EventSink for F {
    fn event(&mut self, event: IterationEvent<'_, '_>) {
        self(event)
    }
}

/// The sink of a step that reads nothing, such as a stopped session's last step, which sends its
/// Close and returns before any receive: every event is let go of, and a payload handed to its
/// walk is passed over unread. A host that holds the session's sink as an object hands this one
/// where it has no sink of its own, so the object's table adds no second record walk beside the
/// session's sink's.
pub struct Unread;

impl EventSink for Unread {
    fn event(&mut self, _event: IterationEvent<'_, '_>) {}

    // Passed over whole and not stopped: no record of it is lent, so none is counted either.
    #[cfg(any(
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
    ))]
    fn walk_lent(
        &mut self,
        walk: LentWalk<'_>,
    ) -> Result<(usize, bool), crate::parse_error::InboundParseError> {
        Ok((walk.payload.len(), false))
    }
}

/// The sink of one datagram's read, the one type every face's receive hands its walk: what is
/// read goes to the session's sink `sink`, and whether another record is taken is the session's
/// to say, whichever face the datagram came by. Whether the datagram stays where it lies when the
/// read stops (`holds`) is the receive half's, read once for the datagram, since only the
/// receive knows whether it lends the same bytes again.
pub struct ReadSink<'a, F: ?Sized> {
    holds: bool,
    sink: &'a mut F,
}

impl<'a, F: EventSink + ?Sized> ReadSink<'a, F> {
    /// The read of a datagram its receive keeps (`holds`) or not, into `sink`.
    pub fn new(holds: bool, sink: &'a mut F) -> Self {
        Self { holds, sink }
    }
}

impl<F: EventSink + ?Sized> EventSink for ReadSink<'_, F> {
    fn event(&mut self, event: IterationEvent<'_, '_>) {
        self.sink.event(event)
    }

    #[cfg(feature = "alloc")]
    fn judges(&self) -> bool {
        self.sink.judges()
    }

    #[cfg(feature = "alloc")]
    fn admit(&mut self, facts: &crate::judged::JudgedFacts<'_>) -> Admission {
        self.sink.admit(facts)
    }

    fn record(&mut self, record: InPlaceRecord<'_, '_>) {
        self.sink.record(record)
    }

    fn fragment(&mut self, fragment: InPlaceFragment<'_>) {
        self.sink.fragment(fragment)
    }

    fn takes_another(&mut self) -> bool {
        self.sink.takes_another()
    }

    fn end_records(&mut self) {
        self.sink.end_records()
    }

    fn holds_datagram(&self) -> bool {
        self.holds
    }

    fn lend_rejoined(&mut self, message: &crate::byte_cells::KeptBytes) {
        self.sink.lend_rejoined(message)
    }

    fn end_rejoined(&mut self, message: crate::byte_cells::KeptBytes) {
        self.sink.end_rejoined(message)
    }

    // The session's sink walks the records: a read's sink adds nothing the walk reads, so every
    // face's read reaches the one walk of the session's sink.
    #[cfg(any(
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
    ))]
    #[inline]
    fn walk_lent(
        &mut self,
        walk: LentWalk<'_>,
    ) -> Result<(usize, bool), crate::parse_error::InboundParseError> {
        self.sink.walk_lent(walk)
    }
}

/// Hand one record a walk LENT ([`crate::network_message::try_for_each_record`]) to
/// `sink` as the record it carries ([`EventSink::record`]), with the carrying frame's
/// own reliability, SN and priority, as `lent_in_place` makes it. The one place a lent record
/// is handed on as it is, shared by the unicast receive path and the multicast one, so a Push is
/// delivered the same whichever transport it arrived on.
///
/// Where the build keeps a group's members apart, `member` is the column of the member that sent
/// it (`scope_lent_record`), `None` for a link's record.
///
/// Its callers are the unicast walk (`drive`, which is `session-unicast`) and the
/// multicast walk of a build with no allocator; a test build that has neither carries
/// no caller, so `test` is not a reason to compile it.
#[cfg(all(
    feature = "codec-frame",
    any(
        feature = "session-unicast",
        all(feature = "session-multicast", not(feature = "alloc"))
    ),
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "rx-lent-control"
    )
))]
pub(crate) fn report_lent_record<S: EventSink + ?Sized>(
    one: crate::network_message::WalkedRecord<'_, '_>,
    reliable: bool,
    sn: u64,
    priority: crate::qos::Priority,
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
    member: Option<&mut crate::multicast_member_scope::MemberDeclarations>,
    sink: &mut S,
) {
    if let Some(record) = lent_in_place(one, reliable, sn, priority) {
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
        let mut scoped = None;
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
        let record = match member {
            Some(member) => scope_lent_record(record, member, &mut scoped),
            None => record,
        };
        #[cfg(feature = "alloc")]
        match admission_of(sink, || crate::judged::JudgedFacts::of_record(&record)) {
            Admission::Deliver => sink.record(record),
            Admission::DeliverWith(qos) => sink.record(record.with_effective_qos(qos)),
            Admission::Drop => {}
        }
        #[cfg(not(feature = "alloc"))]
        sink.record(record);
    }
}

/// The host's ingress answer for one record of a walk, its facts read (`facts`) only for a host
/// that judges ([`EventSink::judges`]): the one question every record a walk reads is asked
/// before it is handed, a lent one by [`report_lent_record`] and an owned one by the walk of a
/// frame (`drive::walk_records_in_place`), the two places a walk hands a record.
// Compiled where one of its two callers is: `report_lent_record` (a unicast walk that lends a
// kind) or `drive::admit_message` (a walk that still decodes an owned record).
#[cfg(all(
    feature = "alloc",
    feature = "codec-frame",
    any(
        all(
            feature = "session-unicast",
            any(
                feature = "codec-push",
                feature = "codec-request",
                feature = "codec-response",
                feature = "rx-lent-control"
            )
        ),
        any(
            test,
            not(feature = "rx-lent-control"),
            feature = "routing-namespace",
            feature = "transport-compression"
        )
    )
))]
#[inline(always)]
pub(crate) fn admission_of<'f, S: EventSink + ?Sized>(
    sink: &mut S,
    facts: impl FnOnce() -> crate::judged::JudgedFacts<'f>,
) -> Admission {
    if !sink.judges() {
        return Admission::Deliver;
    }
    sink.admit(&facts())
}

/// What a host answers of one record before it is handed ([`EventSink::admit`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    /// Hand the record ([`EventSink::record`]).
    Deliver,
    /// Hand the record with the QoS the host's ingress gave it, which its dispatch delivers it with
    /// ([`InPlaceRecord::effective_qos`]).
    #[cfg(feature = "alloc")]
    DeliverWith(crate::sample::QosLevel),
    /// Hand it nowhere: the host's ingress refuses it.
    Drop,
}

/// The record a walk LENT ([`crate::network_message::try_for_each_record`]) carries, with the
/// carrying frame's own reliability, SN and priority: the one place a lent record becomes its
/// [`InPlaceRecord`].
///
/// A record the walk read and judged and no consumer reads further
/// ([`WalkedRecord::Skipped`](crate::network_message::WalkedRecord::Skipped)) is none. An OWNED
/// record is the caller's (it builds the outcome that reports it), so it is none here too.
#[cfg(all(
    feature = "codec-frame",
    any(
        feature = "session-unicast",
        all(feature = "session-multicast", not(feature = "alloc"))
    ),
    any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response",
        feature = "rx-lent-control"
    )
))]
// Its arguments are read by the arm of a kind the build reads; a slot build that reads none has no arm.
#[allow(unused_variables)]
// Inlined at each walk, so a link's walk hands its record on in one body as before.
#[inline(always)]
pub(crate) fn lent_in_place<'r, 'f>(
    one: crate::network_message::WalkedRecord<'r, 'f>,
    reliable: bool,
    sn: u64,
    priority: crate::qos::Priority,
) -> Option<InPlaceRecord<'r, 'f>> {
    use crate::network_message::WalkedRecord;
    match one {
        // Owned: the caller's, see above.
        #[cfg(all(
            feature = "alloc",
            any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
        ))]
        WalkedRecord::Owned(_) => None,
        // The view the walk read is the record the sink is lent, whatever its kind.
        #[cfg(any(
            all(
                feature = "codec-push",
                any(
                    all(
                        feature = "alloc",
                        any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
                    ),
                    feature = "rx-push"
                )
            ),
            feature = "codec-request",
            all(
                feature = "codec-response",
                any(
                    all(
                        feature = "alloc",
                        any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
                    ),
                    feature = "rx-response"
                )
            ),
            all(feature = "rx-lent-control", feature = "rx-control"),
            all(
                feature = "rx-lent-control",
                feature = "codec-response-final",
                feature = "rx-response"
            )
        ))]
        WalkedRecord::Lent(view) => Some(InPlaceRecord::of_frame(view, reliable, sn, priority)),
        // Read and judged, and nothing reads it further: no event, and the walk
        // counts it as a record dispatched.
        #[cfg(feature = "rx-lent-control")]
        WalkedRecord::Skipped => None,
    }
}

/// Walk a data payload's records where they lie, handing each to `on_event` as
/// [`report_lent_record`] does, before the next is decoded: what a `Frame`'s payload
/// and a reassembled chain are read through on a profile that lends every record
/// ([`RecordForm::LentControl`](crate::network_message::RecordForm::LentControl)). A
/// payload with no record is reported as one empty frame
/// ([`DriverLoopOutcome::EmptyFrame`]), as the unicast walk reports it.
///
/// With `may_stop`, the walk ends before a record once `on_event` takes no other
/// ([`EventSink::takes_another`]), asked after each record it was handed, as the unicast walk of
/// a datagram its link keeps asks: answered with how far into `payload` it read and whether it
/// stopped so, with records still unread, which a later walk reads from there.
///
/// An error from a record ends the walk after the records before it were handed over.
/// The walk takes no session and holds one record at a time, so it allocates nothing
/// whatever the peer put in the payload.
///
/// A link's walk where the build lends every record, the multicast receive path of a build with
/// no allocator, and that of a heap build whose every
/// record is lent (`rx-lent-control`) and that reads a unicast frame where it lies, whose readers
/// this walk shares; any other heap build decodes a batch owned (`multicast_rx`). A build with the
/// counters of `transport-stats` lends here only the datagrams its transport keeps, and hands
/// `counted` each record it lends, as the unicast walk does.
///
/// `walk` names the payload and what the carrying frame says of its records; its `member` is the
/// column of the member that sent the payload, its declarations where the dispatcher keeps its
/// members apart: each Declare is scoped by the member and every record goes under the member's
/// tag (`scope_lent_record`). `None` (a link's records) hands each record on as it is.
///
/// Built where a link's walk lends every record or the group's receive (`multicast_rx`) is; its
/// one caller is [`EventSink::walk_lent`], which both reach it through.
#[cfg(any(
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
))]
pub(crate) fn walk_lent_payload<F: EventSink + ?Sized>(
    walk: LentWalk<'_>,
    on_event: &mut F,
) -> Result<(usize, bool), crate::parse_error::InboundParseError> {
    use crate::network_message::{try_for_each_record_while, RecordForm};
    // The record closure reads some of the walk's fields, the walk below is handed others.
    let (payload, buffer) = (walk.payload, walk.record);
    let (reliable, sn, priority, may_stop) = (walk.reliable, walk.sn, walk.priority, walk.may_stop);
    #[cfg(feature = "alloc")]
    let has_ext = walk.has_ext;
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
    let mut member = walk.member;
    #[cfg(all(feature = "transport-stats", feature = "alloc"))]
    let counted = walk.counted;
    let mut dispatched = false;
    let walked = try_for_each_record_while(
        payload,
        buffer,
        RecordForm::LentControl,
        |one| {
            // One place makes the record and hands it on, whichever column it goes on with.
            report_lent_record(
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
                member.as_deref_mut(),
                &mut *on_event,
            );
            dispatched = true;
            // A host with no room for another record ends the walk before the next.
            Ok(!may_stop || on_event.takes_another())
        },
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        counted,
    );
    // What the host put off for the records it was handed is owed whatever the walk answers.
    on_event.end_records();
    let walked = walked?;
    if !dispatched {
        #[cfg(feature = "alloc")]
        on_event.event(IterationEvent::Poll(&DriverLoopOutcome::FramePayload {
            reliable,
            sn,
            messages: FrameRecords::new(),
            has_ext,
            extensions: alloc::vec::Vec::new(),
            priority,
        }));
        #[cfg(not(feature = "alloc"))]
        on_event.event(IterationEvent::Poll(&DriverLoopOutcome::EmptyFrame {
            reliable,
            sn,
            priority,
        }));
    }
    Ok(walked)
}

/// What a walk of a payload lent where it lies is handed ([`EventSink::walk_lent`]): the payload
/// and the record buffer the walk passes around, the carrying frame's reliability, SN and
/// priority, whether the walk may stop before a record the sink takes no further (a receive that
/// keeps its datagram), and, by build, whether the frame carried an extension chain (an empty
/// frame's report says so), the sending member's column and the counter of each record lent.
#[cfg(any(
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
))]
pub struct LentWalk<'a> {
    pub(crate) payload: &'a [u8],
    pub(crate) record: &'a mut crate::network_message::RecordBuf,
    pub(crate) reliable: bool,
    pub(crate) sn: u64,
    pub(crate) priority: crate::qos::Priority,
    pub(crate) may_stop: bool,
    #[cfg(feature = "alloc")]
    pub(crate) has_ext: bool,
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
    pub(crate) member: Option<&'a mut crate::multicast_member_scope::MemberDeclarations>,
    #[cfg(all(feature = "transport-stats", feature = "alloc"))]
    pub(crate) counted: &'a mut dyn FnMut(&crate::network_message::RecordClass<'_>),
}

#[cfg(any(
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
))]
impl<'a> LentWalk<'a> {
    /// The walk of `payload`'s records, of a frame of `reliable`, `sn` and `priority`, through
    /// `record`, stopping before a record the sink takes no further where `may_stop`; handed no
    /// member's column.
    pub(crate) fn new(
        payload: &'a [u8],
        record: &'a mut crate::network_message::RecordBuf,
        reliable: bool,
        sn: u64,
        priority: crate::qos::Priority,
        may_stop: bool,
        #[cfg(all(feature = "transport-stats", feature = "alloc"))] counted: &'a mut dyn FnMut(
            &crate::network_message::RecordClass<'_>,
        ),
    ) -> Self {
        Self {
            payload,
            record,
            reliable,
            sn,
            priority,
            may_stop,
            #[cfg(feature = "alloc")]
            has_ext: false,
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
            member: None,
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            counted,
        }
    }

    /// The same walk of a frame that carried an extension chain or not, `has_ext`, which a frame
    /// with no record reports.
    #[cfg(feature = "alloc")]
    pub(crate) fn with_ext(self, has_ext: bool) -> Self {
        Self { has_ext, ..self }
    }

    /// The same walk, each record handed under the column of the member that sent it, `member`.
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
    pub(crate) fn with_member(
        self,
        member: Option<&'a mut crate::multicast_member_scope::MemberDeclarations>,
    ) -> Self {
        Self { member, ..self }
    }
}

/// The record a group's walk lent, sent by the member whose declarations `member` holds: a Declare
/// scoped by the member (`MemberDeclarations::scope_lent`), put in `scoped` for the record to
/// borrow, one past the ids it may hold marked so, and every record under the member's tag, as the
/// owned form scopes a batch (`MulticastDispatcher::apply_member_scope`).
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
fn scope_lent_record<'a, 'f>(
    record: InPlaceRecord<'a, 'f>,
    member: &mut crate::multicast_member_scope::MemberDeclarations,
    scoped: &'a mut Option<wz_codecs::declare::DeclareView<'f>>,
) -> InPlaceRecord<'a, 'f> {
    use crate::multicast_member_scope::PastBound;
    let tag = member.tag();
    match record.declare().map(|declare| member.scope_lent(declare)) {
        Some(Ok(Some(declare))) => {
            let declare: &'a wz_codecs::declare::DeclareView<'f> = scoped.insert(declare);
            InPlaceRecord::of_frame(
                crate::driver_loop::RecordView::Declare(declare),
                record.reliable(),
                record.sn(),
                record.priority(),
            )
            .sent_by(tag)
        }
        Some(Err(PastBound)) => record.past_sender_bound().sent_by(tag),
        Some(Ok(None)) | None => record.sent_by(tag),
    }
}

/// Build the [`DriverLoopOutcome`] a completed reassembly chain re-enters
/// the loop with: the reassembled bytes go back through
/// [`parse_frame_payload_lending`](crate::network_message::parse_frame_payload_lending),
/// so the application's per-MID dispatch sees the reassembled message exactly
/// as it sees a `T_MID_FRAME` payload, and what it is handed holds a copy of
/// its own and not a slice of the reassembler's slot. The reassembled bytes are the inner
/// NetworkMessage batch; transport ext chains were per-fragment, so the
/// reassembled outcome carries none. Shared by the unicast
/// [`crate::drive::report_outcome_reassembling`] and the multicast
/// [`crate::multicast_dispatch::ingest_multicast_fragment`] completion
/// closures (one re-entry SSOT). `reassembly` implies `codec-frame`, so
/// the payload parser is in scope.
///
/// R311y221 — `priority` is the reassembled chain's band (keyed on
/// `(peer, reliable, priority)` at ingest): the unicast caller passes the
/// chain's real decoded priority, the multicast caller passes DEFAULT (its
/// per-priority conduits stay deferred, R311y215 step 8), so the synthesized
/// whole-frame outcome carries the same band the un-fragmented path would.
#[cfg(all(feature = "alloc", feature = "reassembly"))]
pub fn reassembled_frame_outcome(
    reliable: bool,
    sn: u64,
    priority: crate::qos::Priority,
    msg: &[u8],
) -> DriverLoopOutcome {
    reassembled_chain_outcome(
        reliable,
        sn,
        priority,
        crate::reassembly_dispatch::ChainBytes::Borrowed(msg),
    )
}

/// [`reassembled_frame_outcome`] over the chain as the Router delivers it
/// ([`ChainBytes`](crate::reassembly_dispatch::ChainBytes)), which is what the
/// receive loops call.
///
/// ARCHITECTURE section 9.3 -- a LENT chain is decoded where it lies: every
/// message is a range of the reassembly staging itself (the pooled arena's
/// slot, or the heap arena's buffer moved, not copied), so the payload the
/// application is handed IS the bytes the fragments were staged into, and the
/// staging goes home when the last of those ranges drops. A BORROWED chain is
/// the arena that cannot lend: its bytes are valid for this call only, and they
/// are copied once into a buffer the messages share
/// ([`parse_frame_payload_lending`](crate::network_message::parse_frame_payload_lending)),
/// as before.
#[cfg(all(feature = "alloc", feature = "reassembly"))]
pub fn reassembled_chain_outcome(
    reliable: bool,
    sn: u64,
    priority: crate::qos::Priority,
    chain: crate::reassembly_dispatch::ChainBytes<'_>,
) -> DriverLoopOutcome {
    use crate::reassembly_dispatch::ChainBytes;
    // The participant refuses a batch whose chains hold an extension the message
    // does not define, with the M bit set, as the unfragmented path does. The
    // refusal is reported and the batch dropped, as upstream drops a reassembled
    // message it cannot read without closing the link
    // (`io/zenoh-transport/src/common/defragmentation.rs` @
    // `let res: Option<NetworkMessage> = rcodec.read(&mut reader).ok();`).
    let parsed = match &chain {
        ChainBytes::Borrowed(msg) => crate::network_message::admit_frame_payload_lending(msg),
        #[cfg(feature = "rx-shared-bytes")]
        ChainBytes::Lent(bytes) => crate::network_message::admit_frame_payload_in(bytes),
        // A kept buffer is a cell of its session's table, which no message may outlive: copied
        // once, as a borrowed chain is.
        ChainBytes::Kept(kept) => {
            crate::network_message::admit_frame_payload_lending(kept.as_slice())
        }
    };
    match parsed {
        Ok(messages) => DriverLoopOutcome::FramePayload {
            reliable,
            sn,
            messages: frame_records(messages),
            has_ext: false,
            extensions: Vec::new(),
            priority,
        },
        Err(parse_err) => DriverLoopOutcome::ParseError(parse_err),
    }
}

/// What a completed chain's walk is handed by the face its fragments came by
/// ([`rejoin_fragment`]): the member a group's chain is from, named to the sink ahead of its
/// records (none for a link's); whether a chain whose records do not decode is reported (a link's
/// peer has a session the error is told to, a group's sender has none); and, by build, the member's
/// column of declarations, the counter told each record lent, and what is done to an owned outcome
/// before the sink sees it.
#[cfg(all(
    feature = "reassembly",
    any(
        feature = "session-unicast",
        all(
            feature = "session-multicast",
            feature = "codec-join",
            feature = "codec-close",
            not(feature = "alloc")
        )
    )
))]
pub(crate) struct ChainFace<'a> {
    source: Option<MulticastPeerId>,
    reports_decode_error: bool,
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
    member: Option<&'a mut crate::multicast_member_scope::MemberDeclarations>,
    #[cfg(all(feature = "transport-stats", feature = "alloc"))]
    count: &'a mut dyn FnMut(&crate::network_message::RecordClass<'_>),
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
    owned: &'a mut dyn FnMut(&mut DriverLoopOutcome),
    // The lifetime of the columns, held where the build borrows none of them.
    _columns: core::marker::PhantomData<&'a mut ()>,
}

#[cfg(all(
    feature = "reassembly",
    any(
        feature = "session-unicast",
        all(
            feature = "session-multicast",
            feature = "codec-join",
            feature = "codec-close",
            not(feature = "alloc")
        )
    )
))]
impl<'a> ChainFace<'a> {
    /// The face of a chain from `source` (a group's member, or none for a link's), reporting a
    /// chain that does not decode or not, counting each record lent with `count` and doing
    /// `owned` to each owned outcome; handed no member's column.
    pub(crate) fn new(
        source: Option<MulticastPeerId>,
        reports_decode_error: bool,
        #[cfg(all(feature = "transport-stats", feature = "alloc"))] count: &'a mut dyn FnMut(
            &crate::network_message::RecordClass<'_>,
        ),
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
        owned: &'a mut dyn FnMut(&mut DriverLoopOutcome),
    ) -> Self {
        Self {
            source,
            reports_decode_error,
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
            member: None,
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            count,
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
            owned,
            _columns: core::marker::PhantomData,
        }
    }

    /// The same face, each record handed under the column of the member that sent it, `member`.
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
    pub(crate) fn with_member(
        self,
        member: Option<&'a mut crate::multicast_member_scope::MemberDeclarations>,
    ) -> Self {
        Self { member, ..self }
    }
}

/// Stage one admitted fragment into its chain's slot of `reasm` and, when it completes the chain,
/// walk the message's records into `sink` with what `face` says: the one stage of every face's
/// fragments, a link's and a group member's, whose arms differ only in the gate before it and the
/// columns they fill. The completed message is read in the buffer its fragments were staged into,
/// kept when the arena can give the buffer away (a sink that holds the records it is handed holds
/// the buffer with them, `EventSink::lend_rejoined`) and borrowed for the call when it cannot;
/// `record` is the buffer each record is decoded into, made for the chain where the face keeps
/// none. The chain this fragment ended besides its own, a chain that does not decode where the
/// face reports it, and a chain the ingest dropped are told to `sink` in that order.
// Out of line where a link and a member both stage fragments, so both reach the one body; inlined
// where only one face does.
#[cfg(all(
    feature = "reassembly",
    any(
        feature = "session-unicast",
        all(
            feature = "session-multicast",
            feature = "codec-join",
            feature = "codec-close",
            not(feature = "alloc")
        )
    )
))]
#[cfg_attr(
    all(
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
    ),
    inline(never)
)]
#[cfg_attr(
    not(all(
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
    )),
    inline(always)
)]
pub(crate) fn rejoin_fragment<const SLOTS: usize, const CAP: usize, S, P, F>(
    reasm: &mut crate::reassembly_dispatch::ReassemblyDispatcher<SLOTS, CAP, S, P>,
    fragment: crate::reassembly_dispatch::Fragment<'_>,
    sn_mask: crate::sn::Sn,
    now_ms: u64,
    face: ChainFace<'_>,
    record: Option<&mut crate::network_message::RecordBuf>,
    sink: &mut F,
) where
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers,
    F: EventSink + ?Sized,
{
    use crate::reassembly_dispatch::ChainBytes;
    let (reliable, sn, priority) = (fragment.reliable, fragment.sn, fragment.priority);
    let ChainFace {
        source,
        reports_decode_error,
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
        member,
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        count,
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
        owned,
        ..
    } = face;
    let mut dropped_by_decode = None;
    let ingested = reasm.ingest_keeping(fragment, sn_mask, now_ms, |chain: ChainBytes<'_>| {
        if let Some(sender) = source {
            sink.event(IterationEvent::MulticastSource(sender));
        }
        if let ChainBytes::Kept(kept) = &chain {
            sink.lend_rejoined(kept);
        }
        let mut made = None;
        let record = match record {
            Some(record) => record,
            None => made.insert(crate::network_message::new_record_buf()),
        };
        // Every face's records go through the walk of the session's sink where the build has it.
        #[cfg(any(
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
        ))]
        let walked = {
            let walk = LentWalk::new(
                chain.as_slice(),
                record,
                reliable,
                sn,
                priority,
                false,
                #[cfg(all(feature = "transport-stats", feature = "alloc"))]
                count,
            );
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
            let walk = walk.with_member(member);
            sink.walk_lent(walk)
        };
        // A build without it stages a link's fragments alone, walked as a `Frame`'s records are.
        #[cfg(not(any(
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
        )))]
        let walked = crate::drive::walk_records_in_place(
            chain.as_slice(),
            crate::drive::RecordCarrier::rejoined(reliable, sn, priority),
            #[cfg(all(
                feature = "alloc",
                any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
            ))]
            &mut || Ok(alloc::vec::Vec::new()),
            #[cfg(all(
                feature = "alloc",
                any(test, not(feature = "rx-lent-control"), feature = "routing-namespace")
            ))]
            owned,
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            count,
            record,
            &mut *sink,
        );
        dropped_by_decode = walked.err();
        if let ChainBytes::Kept(kept) = chain {
            sink.end_rejoined(kept);
        }
    });
    if let Some(displaced) = reasm.displaced_by_last_ingest() {
        sink.event(IterationEvent::ReassemblyDropped(
            ReassemblyDropReason::from_displaced(displaced),
        ));
    }
    if let Some(parse_err) = dropped_by_decode.filter(|_| reports_decode_error) {
        sink.event(IterationEvent::Poll(&DriverLoopOutcome::ParseError(
            parse_err,
        )));
    }
    if let Some(reason) = ReassemblyDropReason::from_ingest(ingested) {
        sink.event(IterationEvent::ReassemblyDropped(reason));
    }
}

/// Why a reassembly chain was dropped at ingest, surfaced on
/// [`IterationEvent::ReassemblyDropped`]. A stable, feature-independent
/// mirror of the reassembly-internal `AbortReason` / `RefuseReason` (which
/// live behind the `reassembly` feature); kept separate so the public
/// observer API does not leak the gated dispatcher types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReassemblyDropReason {
    /// A continuation arrived whose SN was not the chain's expected next SN —
    /// strict in-order policy aborted the chain (§2.5, `fragment.ooo`).
    OutOfOrder,
    /// Staging the fragment would exceed the slot's capacity — the §7.1
    /// reassembly-capacity hard error.
    CapacityOverflow,
    /// The peer already held `per_peer_quota` open chains (§5.M quota-first).
    PeerQuota,
    /// Every slot was occupied by another peer's in-progress chain.
    PoolExhausted,
    /// R311y578 — the SENDER announced the chain was abandoned (the
    /// `0x3 Drop` marker). Kept apart from [`Self::OutOfOrder`]: this is a
    /// healthy sender saying so on the wire, not a receiver-side inference
    /// from SNs, and an observer that conflated the two would read a
    /// congested-but-correct link as a lossy one.
    SenderDropped,
    /// R311y578 — a `0x2 First` marker restarted a chain that was already
    /// open on the same key; the staged prefix was discarded. Reported for
    /// the discarded chain, beside the outcome of the fragment that
    /// restarted it.
    Superseded,
    /// The pool was full and its oldest-wins overflow policy ended this
    /// chain, the oldest open one, to give its slot to a new chain. Reported
    /// beside the outcome of the fragment that took the slot.
    Evicted,
    /// R311y578 — the fragment would have started a chain but carried no
    /// `0x2 First` marker on a session that negotiated them. The
    /// observer-vs-participant case: a reader attached to a live flow sees
    /// this for every chain already in progress when it attached.
    MissingStartMarker,
    /// A continuation's SN was not the chain's last plus one and the router did
    /// not know the SN ring, so it could not say whether the step was a wrap or
    /// a loss. Kept apart from [`Self::OutOfOrder`], the judgement on a known
    /// ring. A session that negotiated its ring never reports this one: it is
    /// the mirror of the router's own word, which only a reader that missed the
    /// handshake reaches.
    Unresolvable,
}

/// R311y784 / R311y787 — the multicast departure observer surface,
/// re-exported from [`crate::multicast_peer_lost`] where it is DEFINED.
///
/// It moved out of this module in R311y787 and the re-export is not
/// cosmetic: these types are allocation-free and their producer (the
/// multicast Router) compiles on the no-alloc MCU profile, where this
/// `alloc`-gated module does not exist at all — naming them through
/// `crate::driver_loop` was an E0432 on run-ci Layer G.12. The path stays
/// because [`IterationEvent::MulticastPeerLost`] carries the value and the
/// alloc-side consumers (wz-runtime-tokio, wz-session-lwip) name it here.
pub use crate::multicast_peer_lost::{
    MulticastPeerId, MulticastPeerLost, MulticastPeerLostReason, OBSERVER_ZID_MAX,
};

/// R2728 — the multicast ARRIVAL observer surface, re-exported from
/// [`crate::multicast_peer_arrived`] where it is DEFINED, on the same terms and
/// for the same reason as the departure re-export above: the type is
/// allocation-free and its producer compiles on the no-alloc MCU profile, while
/// this module is `alloc`-gated. The path stays because
/// [`IterationEvent::MulticastPeerArrived`] carries the value and the alloc-side
/// consumers name it here.
pub use crate::multicast_peer_arrived::MulticastPeerArrived;

#[cfg(feature = "reassembly")]
impl ReassemblyDropReason {
    /// Map a terminal non-completion ingest to this feature-independent
    /// observer mirror; `None` for the progressing outcomes (Begun /
    /// Continued / Reassembled), which the caller reports through their
    /// own events. Shared by the unicast and multicast ingest reporters
    /// (one mapping SSOT). Lives here, not on `IngestOutcome`: the
    /// reassembly dispatcher also compiles on the no-alloc MCU profile,
    /// where this alloc-gated observer module does not exist.
    pub fn from_ingest(
        outcome: crate::reassembly_dispatch::IngestOutcome,
    ) -> Option<ReassemblyDropReason> {
        use crate::reassembly_dispatch::{AbortReason, IngestOutcome, RefuseReason};
        match outcome {
            IngestOutcome::Aborted(AbortReason::OutOfOrder) => {
                Some(ReassemblyDropReason::OutOfOrder)
            }
            IngestOutcome::Aborted(AbortReason::CapacityOverflow) => {
                Some(ReassemblyDropReason::CapacityOverflow)
            }
            IngestOutcome::Refused(RefuseReason::PeerQuota) => {
                Some(ReassemblyDropReason::PeerQuota)
            }
            IngestOutcome::Refused(RefuseReason::PoolExhausted) => {
                Some(ReassemblyDropReason::PoolExhausted)
            }
            IngestOutcome::Aborted(AbortReason::SenderDropped) => {
                Some(ReassemblyDropReason::SenderDropped)
            }
            IngestOutcome::Aborted(AbortReason::Superseded) => {
                Some(ReassemblyDropReason::Superseded)
            }
            IngestOutcome::Refused(RefuseReason::MissingStartMarker) => {
                Some(ReassemblyDropReason::MissingStartMarker)
            }
            IngestOutcome::Aborted(AbortReason::Unresolvable) => {
                Some(ReassemblyDropReason::Unresolvable)
            }
            IngestOutcome::Begun | IngestOutcome::Continued | IngestOutcome::Reassembled => None,
        }
    }

    /// Map the chain an ingest ended for a fragment not of it
    /// ([`ReassemblyDispatcher::displaced_by_last_ingest`](crate::reassembly_dispatch::ReassemblyDispatcher::displaced_by_last_ingest))
    /// to this observer mirror. Every ingest reporter raises it beside
    /// [`Self::from_ingest`]'s, since one fragment can end two chains.
    pub fn from_displaced(displaced: crate::reassembly_dispatch::DisplacedChain) -> Self {
        use crate::reassembly_dispatch::DisplacedChain;
        match displaced {
            DisplacedChain::Superseded => ReassemblyDropReason::Superseded,
            DisplacedChain::Evicted => ReassemblyDropReason::Evicted,
        }
    }
}

/// R76b — terminal result of a production session drive loop. Runtime-
/// agnostic: the AP `drive_session_until_terminal` (tokio `select!` loop)
/// and the lwIP MCU `run_session` (sync polling loop) both return this.
/// Stage 4b hoisted it here from `wz-runtime-tokio::session_glue` so the
/// two loops share one outcome SSOT; wz-runtime-tokio re-exports it.
#[derive(Debug, PartialEq, Eq)]
pub enum DriverOutcome {
    /// The engine reached a terminal state
    /// (`Engine::is_in_final_state() == true`) via FSM transition.
    /// Production callers exit the session lifecycle here; the
    /// outbound driver close has already been dispatched by the
    /// `Closed.onentry` action chain.
    Terminated,
    /// The caller-supplied `max_iters` cap was reached without the
    /// engine reaching a terminal state. Test callers use this to
    /// bound runaway loops; production callers pass `None` for
    /// unlimited iteration.
    IterationLimit,
    /// The session was never run: what its loop is made of found no room
    /// on the heap (the cooperative pump's own reassembly table). Nothing
    /// was sent; a caller reads it as a session that could not open.
    Refused,
}

// A batch put back together from fragments is judged like one that arrived whole:
// a message in it that holds an extension it does not define, with the M bit set,
// refuses the batch (`commons/zenoh-codec/src/common/extension.rs` @
// `if u.is_mandatory() {`).
#[cfg(all(test, feature = "reassembly", feature = "codec-push"))]
mod reassembled_batch_tests {
    use super::*;
    use crate::wire::parts::{ExtEntryOwned, ExtEntryOwnedVariant};
    use wz_codecs::ext_unit::ExtUnit;
    use wz_codecs_test_support::TestWire as _;

    fn push_with_put_ext(header: u8) -> Vec<u8> {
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

    /// A test build keeps the owned list, so a reassembled batch hands its one record on whole.
    #[test]
    fn a_reassembled_batch_keeps_its_records_where_the_outcome_holds_owned_ones() {
        let priority = crate::qos::Priority::DEFAULT;
        let outcome = reassembled_frame_outcome(true, 1, priority, &push_with_put_ext(0x03));
        let DriverLoopOutcome::FramePayload { messages, .. } = &outcome else {
            panic!("a batch that decodes is a frame's payload, got {outcome:?}");
        };
        assert_eq!(messages.len(), 1);
        assert!(matches!(
            messages[0],
            crate::network_message::NetworkMessage::Push(_)
        ));
    }

    #[test]
    fn a_reassembled_batch_with_a_mandatory_look_alike_is_refused() {
        let priority = crate::qos::Priority::DEFAULT;
        assert!(matches!(
            reassembled_frame_outcome(true, 1, priority, &push_with_put_ext(0x03)),
            DriverLoopOutcome::FramePayload { .. }
        ));
        assert!(matches!(
            reassembled_frame_outcome(true, 1, priority, &push_with_put_ext(0x13)),
            DriverLoopOutcome::ParseError(InboundParseError::UnknownMandatoryExt { eid: 0x13 })
        ));
    }
}

// The walk's view of a record is the record the sink is lent: no kind is matched on the way.
#[cfg(all(
    test,
    feature = "session-unicast",
    feature = "codec-push",
    feature = "alloc"
))]
mod record_view_tests {
    use super::*;
    use crate::network_message::{PushRead, WalkedRecord};

    /// A Push the walk lends reaches the sink as the very view the walk read, at its frame's place.
    /// Turned red by a `lent_in_place` whose `WalkedRecord::Lent` arm drops the view or makes the
    /// record of anything but the view the walk read.
    #[test]
    fn a_lent_record_is_the_view_the_walk_read_at_its_frames_place() {
        let push = PushRead::default();
        let record = lent_in_place(
            WalkedRecord::Lent(RecordView::Push(&push)),
            true,
            9,
            crate::qos::Priority::DEFAULT,
        )
        .expect("a lent Push is a record of its frame");
        assert!(core::ptr::eq(record.push().expect("the Push"), &push.view));
        assert_eq!((record.reliable(), record.sn()), (true, 9));
        assert_eq!(record.priority(), crate::qos::Priority::DEFAULT);
    }

    /// A lent Push made into its owned message is the Push the frame carried. Turned red by a
    /// `to_message` that answers another kind, or an owned form of anything but the view.
    #[test]
    fn a_lent_push_made_whole_is_the_push_its_frame_carried() {
        let sent =
            crate::push_build::build_push_literal("demo/whole", b"v").expect("a literal put");
        let wire = sent.encode_to_vec();
        let push = PushRead {
            view: wz_codecs::push::PushView::decode(&mut sce_forge_runtime::codec::SceCursor::new(
                &wire,
            ))
            .expect("the Push decodes where it lies"),
            ..PushRead::default()
        };
        let record = InPlaceRecord::of_frame(
            crate::driver_loop::RecordView::Push(&push),
            true,
            1,
            crate::qos::Priority::DEFAULT,
        );
        match record.to_message() {
            Some(crate::network_message::NetworkMessage::Push(held)) => {
                assert_eq!(held.encode_to_vec(), wire, "the Push the frame carried");
            }
            other => panic!("a lent Push is made a Push, not {other:?}"),
        }
    }

    /// A lent Oam is of its own kind, and made into its owned message it is the Oam its frame
    /// carried, which a heap host reads a mesh's topology off. Turned red by a `kind` arm that
    /// names another kind, or a `to_message` that drops the Oam or projects another kind.
    #[cfg(all(
        feature = "rx-lent-control",
        feature = "rx-control",
        feature = "codec-frame"
    ))]
    #[test]
    fn a_lent_oam_is_its_own_kind_and_made_whole_is_the_oam_its_frame_carried() {
        let wire = wz_codecs::lent::Oam {
            id: 3,
            ..Default::default()
        }
        .encode_to_vec();
        let view =
            wz_codecs::oam::OamView::decode(&mut sce_forge_runtime::codec::SceCursor::new(&wire))
                .expect("the Oam decodes where it lies");
        let record = InPlaceRecord::of_frame(
            crate::driver_loop::RecordView::Oam(&view),
            true,
            1,
            crate::qos::Priority::DEFAULT,
        );
        assert_eq!(record.kind(), RecordKind::Oam);
        match record.to_message() {
            Some(crate::network_message::NetworkMessage::Oam(oam)) => assert_eq!(oam.id, 3),
            other => panic!("a lent Oam is made an Oam, not {other:?}"),
        }
    }

    /// A host that reads owned messages is handed a lent record as the owned batch of its one
    /// message, at the record's frame and with the QoS its ingress gave it. Turned red by an
    /// `OwnedFrames` that hands the record lent, drops it, or loses its frame or its QoS.
    #[cfg(not(feature = "rx-lent-only"))]
    #[test]
    fn a_host_of_owned_messages_is_handed_a_lent_push_as_its_frames_owned_batch() {
        let sent =
            crate::push_build::build_push_literal("demo/owned", b"v").expect("a literal put");
        let wire = sent.encode_to_vec();
        let push = PushRead {
            view: wz_codecs::push::PushView::decode(&mut sce_forge_runtime::codec::SceCursor::new(
                &wire,
            ))
            .expect("the Push decodes where it lies"),
            ..PushRead::default()
        };
        let qos =
            crate::sample::QosLevel::DEFAULT.with_congestion(crate::qos::CongestionControl::Block);
        let record = InPlaceRecord::of_frame(
            crate::driver_loop::RecordView::Push(&push),
            true,
            7,
            crate::qos::Priority::DEFAULT,
        )
        .with_effective_qos(qos);
        let mut handed = alloc::vec::Vec::new();
        let mut host = |event: IterationEvent<'_, '_>| match event {
            IterationEvent::Poll(DriverLoopOutcome::FramePayload {
                reliable,
                sn,
                messages,
                ..
            }) => handed.push((*reliable, *sn, messages.to_vec())),
            IterationEvent::InPlace(_) => panic!("a host of owned messages is handed none lent"),
            _ => {}
        };
        OwnedFrames::new(&mut host).record(record);
        let [(reliable, sn, messages)] = handed.as_slice() else {
            panic!("one owned batch for the one record, not {}", handed.len());
        };
        assert_eq!((*reliable, *sn), (true, 7), "at the record's frame");
        match messages.as_slice() {
            [crate::network_message::NetworkMessage::Push(push)] => assert_eq!(
                crate::declare_ext_qos::read_push_qos(push),
                qos,
                "with the QoS its ingress gave it"
            ),
            other => panic!("the batch is the one Push, not {other:?}"),
        }
    }

    /// A lent Declare made into its owned message is the declaration its frame carried, which a
    /// host of owned messages is handed. Turned red by a `to_message` that drops a lent control
    /// record or projects another declaration.
    #[cfg(all(
        feature = "rx-lent-control",
        feature = "rx-control",
        feature = "codec-declare",
        feature = "codec-frame"
    ))]
    #[test]
    fn a_lent_declare_made_whole_is_the_declaration_its_frame_carried() {
        let sent = crate::declare_build::build_declare_subscriber(7, 0, Some("a/b"))
            .expect("a subscriber declaration");
        let wire = sent.try_as_borrowed().expect("a view").encode_to_vec();
        let view = wz_codecs::declare::DeclareView::decode(
            &mut sce_forge_runtime::codec::SceCursor::new(&wire),
        )
        .expect("the Declare decodes where it lies");
        let record = InPlaceRecord::of_frame(
            crate::driver_loop::RecordView::Declare(&view),
            true,
            1,
            crate::qos::Priority::DEFAULT,
        );
        assert_eq!(record.kind(), RecordKind::Declare);
        match record.to_message() {
            Some(crate::network_message::NetworkMessage::Declare(declare)) => {
                assert_eq!(
                    declare.try_as_borrowed().expect("a view").encode_to_vec(),
                    wire,
                    "the declaration the frame carried"
                );
            }
            other => panic!("a lent Declare is made a Declare, not {other:?}"),
        }
    }

    /// A record's kind is the kind of the view it lends. Turned red by a `kind` arm that names
    /// another kind than its view's.
    #[test]
    fn a_pushs_kind_is_push() {
        let push = PushRead::default();
        let record = InPlaceRecord::of_frame(
            crate::driver_loop::RecordView::Push(&push),
            false,
            1,
            crate::qos::Priority::DEFAULT,
        );
        assert_eq!(record.kind(), RecordKind::Push);
    }

    /// As above, for a Request: a sink keyed by kind hands it to the queryables and not to the
    /// subscribers. Turned red by `kind`'s Request arm naming another kind.
    #[cfg(feature = "codec-request")]
    #[test]
    fn a_requests_kind_is_request() {
        let request = wz_codecs::request::RequestView::default();
        let record = InPlaceRecord::of_frame(
            crate::driver_loop::RecordView::Request(&request),
            false,
            1,
            crate::qos::Priority::DEFAULT,
        );
        assert_eq!(record.kind(), RecordKind::Request);
    }

    /// A record the walk read and no consumer reads further is lent to no sink. Turned red by a
    /// `lent_in_place` that makes a record of `WalkedRecord::Skipped`.
    #[cfg(feature = "rx-lent-control")]
    #[test]
    fn a_skipped_record_is_lent_to_no_sink() {
        let none = lent_in_place(
            WalkedRecord::Skipped,
            false,
            1,
            crate::qos::Priority::DEFAULT,
        );
        assert!(none.is_none());
    }
}

/// The admission the one receive walk asks of its host before it hands a record.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-frame",
    feature = "codec-declare",
    feature = "session-unicast",
    feature = "rx-lent-control",
    feature = "rx-control"
))]
mod admission_tests {
    use super::{report_lent_record, Admission, EventSink, InPlaceRecord, IterationEvent};

    /// A host that counts the records it was handed, refusing all of them when `refuses`.
    struct Host {
        refuses: bool,
        handed: usize,
    }

    impl EventSink for Host {
        fn event(&mut self, _event: IterationEvent<'_, '_>) {}

        fn judges(&self) -> bool {
            true
        }

        fn admit(&mut self, _facts: &crate::judged::JudgedFacts<'_>) -> Admission {
            if self.refuses {
                Admission::Drop
            } else {
                Admission::Deliver
            }
        }

        fn record(&mut self, _record: InPlaceRecord<'_, '_>) {
            self.handed += 1;
        }
    }

    /// A record the host admits is handed, and one it refuses is not. Red on a walk that hands a
    /// record without asking (`report_lent_record`'s admission), which hands the refused one too.
    #[test]
    fn a_record_the_host_refuses_is_handed_nowhere() {
        use sce_forge_runtime::codec::SceCursor;
        let wire = crate::declare_build::build_declare_subscriber(9, 0, Some("home/sub"))
            .expect("build")
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec();
        let declare = wz_codecs::declare::DeclareView::decode(&mut SceCursor::new(&wire))
            .expect("it decodes");
        for refuses in [false, true] {
            let mut host = Host { refuses, handed: 0 };
            report_lent_record(
                crate::network_message::WalkedRecord::Lent(super::RecordView::Declare(&declare)),
                true,
                0,
                crate::qos::Priority::DEFAULT,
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
                &mut host,
            );
            assert_eq!(host.handed, usize::from(!refuses), "refused: {refuses}");
        }
    }

    /// A host that admits every record with the QoS `gives`, and keeps the QoS each record it is
    /// handed carries.
    struct Gives {
        gives: crate::sample::QosLevel,
        handed: Option<Option<crate::sample::QosLevel>>,
    }

    impl EventSink for Gives {
        fn event(&mut self, _event: IterationEvent<'_, '_>) {}

        fn judges(&self) -> bool {
            true
        }

        fn admit(&mut self, _facts: &crate::judged::JudgedFacts<'_>) -> Admission {
            Admission::DeliverWith(self.gives)
        }

        fn record(&mut self, record: InPlaceRecord<'_, '_>) {
            self.handed = Some(record.effective_qos());
        }
    }

    /// A record the host admits with a QoS is handed carrying it, which its dispatch delivers it
    /// with. Red on a walk that hands the record as it was read (`report_lent_record`'s
    /// `DeliverWith` arm), whose effective QoS is then none.
    #[test]
    fn a_record_admitted_with_a_qos_is_handed_carrying_it() {
        use sce_forge_runtime::codec::SceCursor;
        let wire = crate::declare_build::build_declare_subscriber(9, 0, Some("home/sub"))
            .expect("build")
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec();
        let declare = wz_codecs::declare::DeclareView::decode(&mut SceCursor::new(&wire))
            .expect("it decodes");
        let gives = crate::sample::QosLevel::from_parts(
            crate::qos::Priority::RealTime,
            crate::qos::CongestionControl::Block,
            true,
        );
        let mut host = Gives {
            gives,
            handed: None,
        };
        report_lent_record(
            crate::network_message::WalkedRecord::Lent(super::RecordView::Declare(&declare)),
            true,
            0,
            crate::qos::Priority::DEFAULT,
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
            &mut host,
        );
        assert_eq!(
            host.handed,
            Some(Some(gives)),
            "handed once, carrying the host's QoS"
        );
    }
}
