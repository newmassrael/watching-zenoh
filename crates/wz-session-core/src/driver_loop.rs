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
//! types and earlier-migrated wz-session-core types
//! (`NetworkMessage`, `InboundParseError`, `LostCause`,
//! `LeaseCheckOutcome`).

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
/// An outcome owns nothing, so each step of a receive that makes one and drops it (a handshake's,
/// a refusal, an empty frame) links no drop.
#[derive(Clone, Debug)]
pub enum DriverLoopOutcome {
    /// A typed `SessionFsmUnicastEvent` reached `Engine::process_event`;
    /// any state transition triggered by the event has completed.
    AdvancedFsm,
    /// The inbound frame parsed to a `KeepAlive` record. The lease
    /// stamp was updated inside `handle_inbound` (R72b); the engine
    /// state is unchanged.
    SideEffectOnly,
    /// R74 — an inbound `Frame` transport envelope that handed none of its records, which are
    /// lent where the frame lies (`InPlaceRecord`) as the walk reads them. The session FSM is
    /// unchanged (Frame receipt is not a session-state trigger). A frame with nothing to deliver is
    /// `Self::EmptyFrame` where no allocator exists.
    #[cfg(feature = "alloc")]
    FramePayload {
        reliable: bool,
        sn: u64,
        /// The frame's records, owned: none, every record being lent ([`FrameRecords`]).
        messages: FrameRecords,
        has_ext: bool,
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
    /// A `Frame` the session read that carried no record to deliver: the heap
    /// profile reports it as a `Self::FramePayload` with an empty batch, and a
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
    /// `CloseReason::Invalid`, which the peer reads in a Close or not
    /// at all, as `establishment-failure` says (pico aborts without a
    /// Close). Surfaced as its own variant so the open loop maps it to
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
    /// on the other end. The peer has been told as the session's `link-refusal` policy says
    /// (`Close(MAX_LINKS)`, the reason zenoh gives, or the link's end alone), and the FSM stays
    /// where it was: nothing was sent or taken over the link that the application, or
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
    /// A message the link's step does not take arrived before the session is open
    /// ([`crate::link_step`]: a handshake message of another step, data, a KeepAlive), or the OpenSyn an acceptor awaits arrived with a cookie it refuses, and the session's
    /// `handshake-stray-message` is `fail`: the attempt ends with `framing.error` and so a
    /// Close(INVALID), as upstream's establishment ends on any message but the one it reads next
    /// and its acceptor on an unknown cookie.
    HandshakeStrayRejected,
    /// The Init the link's step took, brought again by a link that may bring a message twice, under
    /// `fail`, or the message of [`Self::HandshakeStrayRejected`] under `handshake-stray-message = ignore` (or `ignore-and-replay`, for a
    /// message that repeats no answered step, or an Init other than the one answered), or an
    /// InitAck wider than the offer, which `fail` answers by its own name: dropped before it is
    /// admitted or merged, and the step goes on waiting for its own message under the deadline it
    /// had. An open session under either value drops a late handshake message by this name too, and a
    /// dial a Close of one try alone (`SessionLinkActions::hears_past_close`). So does any link that is
    /// given a tag a message of its handshake, or a Close, that is another session's by it
    /// (`crate::link_tag`).
    HandshakeStrayIgnored,
    /// Under `handshake-stray-message = ignore-and-replay`, the peer repeated the step this
    /// side's last establishment answer answered, and the held answer went out again as it was
    /// first sent; or, under `fail`, an acceptor read the InitSyn it answered again over a link that may
    /// bring a message twice, and wrote its InitAck again, the same bytes; the step goes on waiting under the deadline it had.
    HandshakeStrayReplayed,
    /// The same repeat, with no answer held to send again (it, or the Init it answers, was longer
    /// than the `HELD_ANSWER_MAX` a `session-slot` build holds, or the link took no slot for it):
    /// the message is dropped as under `ignore`, and this names that the replay did not happen.
    HandshakeStrayNotReplayed,
    /// An Init carried this node's own zid, so the link would join the node to itself: the
    /// dispatcher has injected `AdmissionToSelf`, and the session closes with
    /// `CloseReason::ConnectionToSelf` before it answers the Init, upstream's reason for it
    /// (`io/zenoh-transport/src/unicast/manager.rs` @ `close::reason::CONNECTION_TO_SELF,`). Either side refuses it, whatever `handshake-stray-message` says:
    /// the peer is the node itself, so no later message of it would be another.
    #[cfg(feature = "codec-init-body")]
    InitOfOwnZid,
    /// An Init stated a batch size no session fits in, whose longest message it cannot do without is
    /// an Open with no cookie: the dispatcher has injected `FramingError`, and the session closes
    /// with `CloseReason::Invalid` before it answers the Init, on the wire only where that batch
    /// holds the Close. Either side refuses it, as an
    /// InitAck past the sizes offered is refused ([`Self::InitAckCapsRejected`]).
    #[cfg(feature = "codec-init-body")]
    InitBatchTooSmall,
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
    /// refusal. Emitted by the reassembling receive (`drive::fragment_in_place`) when
    /// a fragment ingest returns a terminal non-completion outcome, so the
    /// application can observe a malformed / abusive fragment stream — the
    /// drop counterpart of `Poll(FramePayload)` (completion) and
    /// `ReassemblyTimeout` (deadline). Carries an ungated
    /// [`ReassemblyDropReason`] (a stable observer-API mirror of the
    /// reassembly-internal abort/refuse reasons) so this variant — and every
    /// consumer's match — stays feature-independent.
    ReassemblyDropped(ReassemblyDropReason),
    /// Numbers of the peer's reliable channel were jumped over on a link that stays, and a
    /// declaration of the peer's may have been among them ([`crate::sn::GapEnd`]): fired before the
    /// frame that showed the jump is read, at every such jump. Whoever keeps what the peer declared
    /// reads it from here on as missing one, which reaches every entity
    /// (`crate::slot_observer::SlotObserverOf::miss_declarations_among`), until the peer said again
    /// what it declares (`crate::reask`) or the link is gone.
    /// Ungated, as the others. `Copy`.
    DeclarationsMissed,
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
    /// The link of a multicast group was lost, and with it every member the group had: told by a
    /// drive that joins the group again, whose members then come as new ones. What each member
    /// declared goes with it, as with a member of its own that left; no member is named, since
    /// none announced that it left.
    MulticastLinkLost,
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
    /// Carries the member as the member table lists it, in the ungated
    /// [`crate::face_table::PeerFacts`], so this variant — and every
    /// consumer's match — stays feature-independent; only the producer (the
    /// shared RX dispatch SSOT) is `session-multicast`-gated. `Copy`.
    MulticastPeerArrived(crate::face_table::PeerFacts),
    /// A group's member began again at the address this names, with no end of its transport heard
    /// (`crate::multicast_dispatch::MulticastDispatcher::began_anew`): it numbers what it declares
    /// anew. Ungated, as the others. `Copy`.
    MulticastPeerBeganAnew(core::net::SocketAddr),
    /// A group's member was heard by a JOIN at which what it declared is to be asked for, being owed
    /// (`crate::multicast_dispatch::MulticastDispatcher::asks_returned`): after its arrival is
    /// told, and at JOINs after it until its answer was heard; or one at which the last ask is to be
    /// ended (`crate::multicast_dispatch::MulticastDispatcher::ends_ask`), no member owing it an
    /// answer. Ungated, as the others. `Copy`.
    MulticastPeerReturned,
    /// The group is to be named every key in full from here on: a member heard by a JOIN has not
    /// shown that it holds the list of keys the session names the group's by
    /// (`crate::peer_list`), or one the deployment states to hold it has shown that it does not.
    /// Told ahead of all else its JOIN, or the frame that showed it, brings, so that nothing the host
    /// answers the member with names a key by number. Ungated, as the others. `Copy`.
    MulticastKeysInFull,
    /// A node's JOIN was turned away for want of a row in the group's member table
    /// (`crate::multicast_dispatch::JoinRefuse::PeerTableFull`): nothing the node sends is heard
    /// until a member leaves and it announces itself again. Told only in a build whose log is
    /// compiled in (`crate::dropped::DroppedLog::WRITES`), whose warning it is, at every such JOIN.
    /// Ungated, as the others. `Copy`.
    MulticastPeerRefused {
        /// The node, by the id its JOIN gave.
        zid: crate::session_zid::SessionZid,
        /// How many JOINs the group turned away so, this one included.
        so_far: u32,
    },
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
    /// Carries the same ungated [`crate::session_zid::SessionZid`] the departure does. `Copy`.
    MulticastSource(crate::session_zid::SessionZid),
    /// The application layer's own deadline has come due: the moment it stated through
    /// `SessionLinkActions::set_app_wake_deadline_ms`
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
    /// `Sample::from_record` does for a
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
    /// `reassembly`) reports for each fragment it stages.
    ///
    /// Carries a borrowed descriptor, not the payload's bytes: the unit and
    /// where in it the payload starts, valid for the call only. A consumer that
    /// counts or inspects fragments reads this variant. A chain the fragment completes
    /// arrives after it, as `InPlace` and `Poll(FramePayload)` events read in
    /// the slot. Ungated, like the other variants; only the producer is gated.
    /// `Copy`.
    InPlaceFragment(InPlaceFragment<'a>),
    /// How the readers of a unicast link's records read an id that no declaration names, as the
    /// handshake message the session just took left the link
    /// ([`KeyTableReading`]): told by the receive after each message the session's machine
    /// took, before any record that follows it, so every table that reads the link's records
    /// takes it alike ([`KeyTableReading::follow`]). Gated with the lists of key ids, unlike the
    /// other variants: a variant more moves the tables a match over the events compiles to, in
    /// every build, and a build with no list tells nothing of it. `Copy`.
    #[cfg(any(feature = "static-key-ids", feature = "shared-key-ids"))]
    KeyTable(KeyTableReading),
    /// A message of a kind this build reads nothing of, or one that does not decode where the read
    /// goes on past it (a group's, or one rejoined from fragments: a link ends with a `Frame` that
    /// holds one, and says so by its end, which names no id, so one whose id names no kind is told
    /// here too: [`Undecoded::ends_link`](crate::dropped::Undecoded::ends_link)), passed over with the rest of its frame
    /// ([`crate::dropped`]): told by the walk of the frame's records where it found the message,
    /// after the records before it, for a host that says so in its log or counts what it let go of. A
    /// host that reads it sends nothing there, as the frame is still under the walk. Gated with the
    /// two (`wz_tells_undecoded` of the build script), as a build of neither has nobody to tell
    /// ([`IterationEvent::undecoded`] reads it in any build). `Copy`.
    #[cfg(wz_tells_undecoded)]
    Undecoded(crate::dropped::Undecoded),
    /// An answer sent in fragments was longer than the longest message the session rejoins, and is
    /// lost, by what its first bytes say it answers: told ahead of the drop
    /// ([`IterationEvent::ReassemblyDropped`]) and of the end of its answers, which comes behind it,
    /// so a host tells who asked that a reply is missing. A message whose staged bytes end before
    /// the id it answers is told by the drop alone. `Copy`.
    AnswerOverlong(crate::network_message::Answered),
    /// An answer came on a group from an address no member holds, whose records nobody reads, and is
    /// lost, by what its first bytes say it answers: who sent it is not known, and the member a group
    /// named last ([`IterationEvent::MulticastSource`]) did not. `Copy`.
    AnswerUnread(crate::network_message::Answered),
    /// A part of an answer came, and is not its last: one of its fragments, or what a stream brought so
    /// far of the unit it lies in, told of to a host that hears parts ([`EventSink::hears_parts`]).
    /// Whoever asked, by what the answer's first bytes say, is being answered. A group names the member
    /// just before, as of the message whole. `Copy`.
    AnswerComes(crate::network_message::Answered),
    /// A part of a message came that answers nothing, or does not say so yet, told of as
    /// [`Self::AnswerComes`] is to a host that hears parts: an answer its peer sent after it is behind it
    /// on the link, for as long as it takes to come. `Copy`.
    PartComes,
    /// Numbers of the peer's reliable channel were jumped over where what carries them may lose a
    /// message, a datagram link or a group: what they carried is lost and nothing says what it was,
    /// an answer to whoever asked that peer it may be. Told, in a build whose gets may be told of it
    /// (`crate::session_tables::MAY_TELL_CUT`), as the loss is seen and before the message that
    /// showed it is read, so ahead of the end of the answers it cut. A group names the member just
    /// before ([`IterationEvent::MulticastSource`]), and its records' tag is carried here
    /// ([`InPlaceRecord::sender`]), 0 for a link's peer. `Copy`.
    AnswersMissed(u64),
    /// So many numbers of a channel of the peer, or of a member of the group, were jumped over, each
    /// that of a `Frame` or a `Fragment` this node did not read: one the link lost, or one that comes
    /// behind the one read after it. Told as the jump is seen, once for each number: by the next
    /// `Frame` or `Fragment` of the channel, or by a member's JOIN where its rule seeds the channel
    /// anew. Numbers a sender says it left out itself are not among them. `Copy`.
    #[cfg(feature = "received-loss-count")]
    FramesMissed(u32),
    /// A `Frame` or a `Fragment` came from an address no member of the group holds, and was not read, but
    /// for what it declares where that is kept for the node's JOIN (`crate::unmet`). `Copy`.
    #[cfg(feature = "received-loss-count")]
    FrameTurnedAway,
}

/// Which ids of a link's records, that no declaration names, are read in the dictionary the session was
/// handed (`shared-key-ids`), by the space each is said to be of (`M`).
#[cfg(feature = "shared-key-ids")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DictionaryRead {
    /// None.
    #[default]
    Unread,
    /// Those of this node's space (`M=0`): it names the dictionary's keys by those ids and no other key
    /// by any of them, whatever the peer numbers its own.
    Ours,
    /// Those, and those of the peer's space (`M=1`) in what it declares and asks for alone
    /// (`MappingSpaces::in_declarations`): the peer may hold the dictionary, over a link that may lose
    /// the declaration of a number, and it lost nothing of the peer yet or the deployment vouches for it.
    /// A node of the dictionary that never
    /// announces it names the key of a message as this node declared its own, which over such a link is
    /// whole (`LinkKeys::goes_whole`), so a number there is one of the peer's own.
    Said,
    /// Every one, as the peer may hold the dictionary for all it said, over a link that loses no
    /// declaration of a number and on which none of the peer's was missing (`LinkKeys::miss`). A reader that hears what the first such number shows of the peer
    /// (`LinkKeys::hear_number`) reads them as `Self::Said` until then
    /// ([`KeyTableReading::until_shown`]).
    Vouched,
    /// Those of the peer's space too, as the peer holds the same dictionary.
    Every,
}

/// How the readers of a link's records read an id that no declaration names: in a list of key ids
/// the peer holds too, and as nothing otherwise, since a peer that numbers keys of its own calls
/// another key by an id of ours. The build's key table (`static-key-ids`) is read where the link's
/// handshake agreed it, the two ends having announced the same table (`crate::extkeytable`), and
/// the dictionary the session was handed (`shared-key-ids`) for an id of this node's space, and for one
/// of the peer's where the peer holds it (`crate::shared_key_ids::LinkKeys::dictionary_read`). The
/// session decides both
/// (`SessionLinkActions::key_table_reading`) and its receive tells them to the readers in
/// `IterationEvent::KeyTable`; a reader holds one and takes each report by `Self::follow`, so
/// no reader decides it apart. Holds nothing in a build with neither list, which reads none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyTableReading {
    #[cfg(feature = "static-key-ids")]
    agreed: bool,
    #[cfg(feature = "shared-key-ids")]
    dictionary: DictionaryRead,
}

impl KeyTableReading {
    /// Neither list read: a link before its handshake, and every link of a build without one.
    pub const UNAGREED: Self = Self {
        #[cfg(feature = "static-key-ids")]
        agreed: false,
        #[cfg(feature = "shared-key-ids")]
        dictionary: DictionaryRead::Unread,
    };

    /// The table read where `agreed`, and no dictionary.
    #[cfg(feature = "static-key-ids")]
    pub const fn of_agreement(agreed: bool) -> Self {
        let mut reading = Self::UNAGREED;
        reading.agreed = agreed;
        reading
    }

    /// The same, the session's dictionary read for the ids `read` says.
    #[cfg(feature = "shared-key-ids")]
    pub const fn with_dictionary(mut self, read: DictionaryRead) -> Self {
        self.dictionary = read;
        self
    }

    /// This, for a reader that hears what a number the peer declared no key by shows of it: one of a peer
    /// that has shown nothing yet is left unread, which hands the message that names it to that
    /// reader's hearing and costs no message the reader knows the key of anything.
    #[cfg(feature = "shared-key-ids")]
    pub const fn until_shown(mut self) -> Self {
        if let DictionaryRead::Vouched = self.dictionary {
            self.dictionary = DictionaryRead::Said;
        }
        self
    }

    /// The ids the session's dictionary is read for.
    #[cfg(feature = "shared-key-ids")]
    pub const fn dictionary(self) -> DictionaryRead {
        self.dictionary
    }

    /// Whether the table is read.
    #[cfg(feature = "static-key-ids")]
    pub const fn reads_table(self) -> bool {
        self.agreed
    }

    /// Take what `event` tells the link's readers where it is the receive's report of the
    /// reading ([`IterationEvent::KeyTable`]); any other event leaves the reading as it is.
    #[cfg(any(feature = "static-key-ids", feature = "shared-key-ids"))]
    #[inline]
    pub fn follow(&mut self, event: IterationEvent<'_, '_>) {
        if let IterationEvent::KeyTable(reading) = event {
            *self = reading;
        }
    }
}

/// One inbound `Fragment` read where its unit lies: what
/// [`IterationEvent::InPlaceFragment`] carries: its head's facts (the priority and the
/// chain-boundary markers among them) and its payload as a range of the unit.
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

/// The test stand-in for this build's receive: `outcome`, a frame a test wrote as owned messages
/// (a `FramePayload`), is walked where its batch lies and each record handed to `on_event` lent
/// (`report_lent_record`), as every receive hands a frame's records; an outcome that carries no
/// batch is handed as it is. A build with no receive (no `codec-frame`, no link and no group
/// Frame) has no record to hand, so a test of a table that is handed frames needs one.
// Its callers are the tests of the tables, each under the features of its own table: the limits'
// (a queryable), the observer's (a Push it routes, a subscriber's interest, a liveliness get), and
// the group reply sink's. The table tests of `pubsub` and `slot_observer` need a Push and a `pubsub-put`, which the observer's clause holds.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-frame",
    any(feature = "session-unicast", wz_group_frames),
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
    if lent_delivery::deliver(outcome, &mut on_event) {
        return;
    }
    on_event(IterationEvent::Poll(outcome));
}

/// The walk behind `deliver_frame`, gated as it is.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-frame",
    any(feature = "session-unicast", wz_group_frames),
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
mod lent_delivery {
    use super::{
        report_lent_record, DriverLoopOutcome, EventSink, FrameRecords, IterationEvent, RecordPlace,
    };
    use crate::network_message::try_for_each_record;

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
                super::test_batch(messages),
                messages.len(),
                *reliable,
                *sn,
                *priority,
            ),
            _ => return false,
        };
        let mut walked = 0usize;
        try_for_each_record(crate::ext_admit::ChainRules::BUILD, &batch, |one| {
            report_lent_record(
                one,
                RecordPlace::of_frame(reliable, sn, priority),
                &mut *on_event,
            );
            walked += 1;
            Ok(())
        })
        .expect("a frame a test writes is walked whole");
        assert_eq!(
            walked, written,
            "every message a test writes into a frame is walked as a record"
        );
        on_event.end_records();
        if walked == 0 {
            on_event.event(IterationEvent::Poll(&DriverLoopOutcome::FramePayload {
                reliable,
                sn,
                messages: FrameRecords::new(),
                has_ext: false,
                priority,
            }));
        }
        true
    }
}

/// The batch a peer writes for `messages`: each record's bytes, in order. What a test that writes a
/// frame as messages lends to a walk.
#[cfg(all(
    test,
    feature = "alloc",
    any(
        all(
            feature = "codec-frame",
            any(feature = "session-unicast", wz_group_frames),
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
        ),
        all(
            wz_group_frames,
            any(
                feature = "routing-namespace",
                feature = "multicast-ingress-gate",
                feature = "multicast-declarations"
            )
        )
    )
))]
pub(crate) fn test_batch(
    messages: &[crate::network_message::NetworkMessage],
) -> alloc::vec::Vec<u8> {
    messages
        .iter()
        .flat_map(|message| {
            message
                .encode_to_vec()
                .expect("a message a test writes encodes")
        })
        .collect()
}

// An outcome owns nothing.
#[cfg(not(test))]
const _: () = assert!(!core::mem::needs_drop::<DriverLoopOutcome>());

/// The records a [`DriverLoopOutcome::FramePayload`] carries: none, since every receive lends a
/// frame's records where they lie (`IterationEvent::InPlace`), so an outcome dropped anywhere (a
/// handshake's, a refusal, an empty frame) links no drop of an owned message. A test build of this
/// crate keeps a list, which its fixtures fill and `deliver_frame` lends.
#[cfg(all(feature = "alloc", test))]
pub type FrameRecords = alloc::vec::Vec<crate::network_message::NetworkMessage>;

#[cfg(all(feature = "alloc", not(test)))]
pub use no_records::FrameRecords;

#[cfg(all(feature = "alloc", not(test)))]
mod no_records {
    use crate::network_message::NetworkMessage;

    /// The records of a frame's outcome: none. See [`super::FrameRecords`].
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct FrameRecords;

    impl FrameRecords {
        /// The empty list, the only one there is.
        pub const fn new() -> Self {
            Self
        }
    }

    // A reader of an outcome reads the list as a slice (`iter`, `is_empty`), always empty.
    impl core::ops::Deref for FrameRecords {
        type Target = [NetworkMessage];

        fn deref(&self) -> &[NetworkMessage] {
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
}

/// A record the in-place receive path lent whose lent form does not represent it (a sliced
/// payload, a key past the room it is composed in, a timestamp stack): the caller delivers its
/// owned projection instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwedToProjection;

impl OwedToProjection {
    /// Whether a Request or a Response is ever owed to its owned projection: never in a build that
    /// keeps none, whose read owes the peer what it owes, so a caller whose read is out of line
    /// keeps no arm for one.
    pub const BUILT: bool = cfg!(all(feature = "alloc", not(feature = "rx-lent-only")));
}

/// One record of an inbound `Frame` decoded where the frame lies, with the
/// frame's own reliability, SN and priority: what [`IterationEvent::InPlace`]
/// carries.
///
/// Three kinds travel this way on every build: a Push (`Self::push`), a
/// Request (`Self::request`) and a Response (`Self::response`), each read by
/// the registry that consumes it (the subscribers, the queryables, the pending
/// gets); a record of any other kind is decoded into its owned message and
/// reported as `Poll(FramePayload)`.
///
/// Where control records are lent (the per-session slot profile,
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
/// lent messages are invariant. The frame outlives the borrow (`'f: 'a`) in every
/// build: stated here, as a build that reads no kind of record has no view to imply it.
#[derive(Clone, Copy, Debug)]
pub struct InPlaceRecord<'a, 'f: 'a> {
    head: RecordHead<'f>,
    record: RecordView<'a, 'f>,
    // The literal the key a group member named through an alias of its own resolves to.
    #[cfg(feature = "multicast-declarations")]
    literal: Option<&'a str>,
    _frame: core::marker::PhantomData<(&'a (), &'f [u8])>,
}

/// What a record is handed with beside its view: what its frame says of it, who sent it, and how its
/// host is to take it. A walk holds one for all the records of its frame ([`RecordPlace`]) and each
/// [`InPlaceRecord`] is made with it.
// One value, so that its small fields share one word in the walk and in the record alike. Aligned as
// a word is on a 32-bit target, where the alignment of the SN alone would pad the head by a word more
// in every record of it.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(target_pointer_width = "32", repr(Rust, packed(4)))]
pub(crate) struct RecordHead<'f> {
    sn: u64,
    // The frame the record lies in where the link lent one as shareable storage
    // (`crate::link::UnitFrame`): what a dispatch takes a value's or an attachment's range of.
    #[cfg(feature = "rx-shared-bytes")]
    frame: Option<&'f crate::link::RxBytes>,
    // The member of a group that sent the record, by whose own ids the keys it names are read
    // (0: the one peer of a link). Only a group that lends its records and keeps its members apart
    // has a member.
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
    ))]
    sender: u64,
    reliable: bool,
    priority: crate::qos::Priority,
    // The QoS the host's ingress gave the record (`Admission::DeliverWith`), which the dispatch
    // delivers it with in place of the one its chain carries; none until it is asked. Only a heap
    // engine runs an ingress.
    #[cfg(feature = "alloc")]
    effective_qos: Option<crate::sample::QosLevel>,
    // Whether the walk hands the record again where its host leaves it.
    #[cfg(wz_requests_stay)]
    comes_again: bool,
    // The frame's lifetime, held where the build lends no shareable storage.
    _frame: core::marker::PhantomData<&'f ()>,
}

const _: () = assert!(align_of::<RecordHead<'_>>() == align_of::<usize>());

// Whoever makes a record: a walk, and the tests that stand in for one.
#[cfg(any(
    test,
    all(
        feature = "codec-frame",
        any(feature = "session-unicast", wz_group_frames)
    )
))]
impl RecordHead<'_> {
    /// Of a frame of `reliable`, `sn` and `priority`, lent bare by a link's peer.
    #[cfg_attr(test, allow(dead_code))]
    fn of_frame(reliable: bool, sn: u64, priority: crate::qos::Priority) -> Self {
        Self {
            sn,
            #[cfg(feature = "rx-shared-bytes")]
            frame: None,
            #[cfg(all(
                feature = "session-multicast",
                feature = "alloc",
                feature = "codec-declare",
            ))]
            sender: 0,
            reliable,
            priority,
            #[cfg(feature = "alloc")]
            effective_qos: None,
            #[cfg(wz_requests_stay)]
            comes_again: false,
            _frame: core::marker::PhantomData,
        }
    }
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
#[cfg_attr(
    not(any(feature = "session-unicast", wz_group_frames)),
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
    #[cfg(all(feature = "codec-push", feature = "rx-push"))]
    /// A Push: its view, which holds its extension chains as the bytes they occupy, and the
    /// extensions its delivery reads, picked out as they were decoded.
    Push(&'a crate::network_message::PushRead<'f>),
    #[cfg(all(feature = "codec-request", feature = "rx-request"))]
    /// A Request: its view, its extension chains as the bytes they occupy, and the extensions its
    /// dispatch reads, picked out as they were decoded.
    Request(&'a crate::network_message::RequestRead<'f>),
    /// A Request as what it asks (`EventSink::takes_asks`), with the view it was read by where it is
    /// handed under its read: a Query's is let go of by then.
    #[cfg(wz_asked_requests)]
    Asked(
        &'a crate::query::RequestAsk<'f>,
        Option<&'a crate::network_message::RequestRead<'f>>,
    ),
    /// A record left in its host's place as what it says, which lies beside it (`LeftAsk`): no
    /// host is handed one.
    #[cfg(wz_asked_requests)]
    Left,
    /// A Response as what it says (`EventSink::takes_asks`), its view let go of; the view itself of
    /// one the lent form does not represent or no get is handed, which is handed under its read
    /// where the build has an owned projection to make of it ([`OwedToProjection::BUILT`]).
    #[cfg(wz_asked_replies)]
    Replied(Result<&'a crate::reply::ReplyAsk<'f>, &'a crate::network_message::ResponseRead<'f>>),
    /// A Request whose body is a Put or a Del, lent to the subscribers as the Push of that body
    /// (`InPlaceRecord::lend_publication`): no walk lends one.
    #[cfg(wz_request_publication)]
    Publication(&'a crate::network_message::RequestRead<'f>),
    #[cfg(all(feature = "codec-response", feature = "rx-response"))]
    /// A Response: its view, and the extensions its delivery reads, picked out as they were
    /// decoded.
    Response(&'a crate::network_message::ResponseRead<'f>),
    /// A Push, or the publication of a Request, under the key its reader holds for it
    /// (`InPlaceRecord::under_key`): no walk lends one.
    #[cfg(all(
        feature = "storage-profile",
        feature = "codec-push",
        feature = "rx-push",
        any(feature = "pubsub-put", feature = "pubsub-delete")
    ))]
    NamedPush(&'a NamedPush<'a, 'f>),
    /// A Response, by its view, under the key its reader holds for it (`InPlaceRecord::under_key`): no
    /// walk lends one.
    #[cfg(all(
        feature = "storage-profile",
        feature = "codec-response",
        feature = "rx-response"
    ))]
    NamedReply(&'a NamedReply<'a, 'f>),
    #[cfg(all(feature = "codec-declare", feature = "rx-control"))]
    /// A Declare, where control records are lent.
    Declare(&'a wz_codecs::declare::DeclareView<'f>),
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-response-final",
        feature = "rx-response"
    ))]
    /// A ResponseFinal, where control records are lent.
    ResponseFinal(&'a wz_codecs::response_final::ResponseFinalView<'f>),
    #[cfg(all(feature = "alloc", feature = "codec-frame", feature = "rx-control"))]
    /// An Oam, where control records are lent to a heap host: what a mesh's topology is read off.
    Oam(&'a wz_codecs::oam::OamView<'f>),
    #[cfg(all(feature = "codec-frame", feature = "rx-control"))]
    /// An Interest, where control records are lent.
    Interest(&'a wz_codecs::interest::InterestView<'f>),
}

/// A publication as its reader read it, and the whole key that stands for the one it was sent with.
#[cfg(all(
    feature = "storage-profile",
    feature = "codec-push",
    feature = "rx-push",
    any(feature = "pubsub-put", feature = "pubsub-delete")
))]
#[derive(Clone, Copy, Debug)]
pub(crate) struct NamedPush<'a, 'f> {
    push: crate::network_message::Publication<'a, 'f>,
    key: &'f str,
}

/// A Response as its reader read it, and the whole key that stands for the one it was sent with.
#[cfg(all(
    feature = "storage-profile",
    feature = "codec-response",
    feature = "rx-response"
))]
#[derive(Clone, Copy, Debug)]
pub(crate) struct NamedReply<'a, 'f> {
    response: &'a crate::network_message::ResponseRead<'f>,
    key: &'f str,
}

impl<'a, 'f> InPlaceRecord<'a, 'f> {
    /// The record `record`, the view the walk read, handed with `head`: the one constructor, whatever
    /// the kind.
    // The record's own condition, and then its callers', each written as the caller's own gate:
    // the walk's `WalkedRecord::Lent` arm and `Self::of_frame`'s; and any test build.
    #[cfg(all(
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            all(
                feature = "codec-frame",
                any(
                    feature = "rx-control",
                    all(feature = "codec-response-final", feature = "rx-response")
                )
            )
        ),
        any(
            // A walk's lent record (`lent_in_place`), under its function's and its arm's gates.
            all(
                feature = "codec-frame",
                any(feature = "session-unicast", wz_group_frames),
                any(
                    all(feature = "codec-push", feature = "rx-push"),
                    feature = "codec-request",
                    all(feature = "codec-response", feature = "rx-response"),
                    feature = "rx-control",
                    all(feature = "codec-response-final", feature = "rx-response")
                )
            ),
            // A group member's retraction (`multicast_member_scope`), under that module's gate.
            all(
                feature = "session-multicast",
                feature = "alloc",
                feature = "codec-declare",
                feature = "codec-frame",
                feature = "codec-join",
                feature = "codec-close",
                feature = "storage-profile"
            ),
            test
        )
    ))]
    // As `Self::of_frame`, below.
    #[cfg_attr(test, allow(dead_code))]
    #[inline(always)]
    fn with_head(record: RecordView<'a, 'f>, head: RecordHead<'f>) -> Self {
        Self {
            head,
            record,
            #[cfg(feature = "multicast-declarations")]
            literal: None,
            _frame: core::marker::PhantomData,
        }
    }

    /// The record `record` of a frame at `sn` on the `reliable` channel and `priority` band, of no
    /// walk: the group's lent retractions, and the tests that stand in for a receive.
    #[cfg(all(
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            all(
                feature = "codec-frame",
                any(
                    feature = "rx-control",
                    all(feature = "codec-response-final", feature = "rx-response")
                )
            )
        ),
        any(
            // A group member's retraction (`multicast_member_scope`), under that module's gate.
            all(
                feature = "session-multicast",
                feature = "alloc",
                feature = "codec-declare",
                feature = "codec-frame",
                feature = "codec-join",
                feature = "codec-close",
                feature = "storage-profile"
            ),
            test
        )
    ))]
    // The tests that stand in for the receive each make a record under a gate of their own, which
    // no one union here holds to: a test build that makes none has it unused.
    #[cfg_attr(test, allow(dead_code))]
    pub(crate) fn of_frame(
        record: RecordView<'a, 'f>,
        reliable: bool,
        sn: u64,
        priority: crate::qos::Priority,
    ) -> Self {
        Self::with_head(record, RecordHead::of_frame(reliable, sn, priority))
    }

    /// Whether this Query is handed again by a later walk where its host leaves it
    /// ([`EventSink::leaves_request`]): one its link holds where it lies. Never a publication's
    /// Request, which its subscribers were handed already.
    #[cfg(wz_requests_stay)]
    pub(crate) fn comes_again(&self) -> bool {
        self.head.comes_again && !self.carries_publication()
    }

    /// The frame the record lies in, where the link lent it as shareable storage: a value or an
    /// attachment the record carries is handed on as a range of it (`RxBytes::subslice`), not a
    /// copy. `None` for a record of bytes the link lent bare, of a rejoined message, or of an
    /// inflated batch.
    #[cfg(feature = "rx-shared-bytes")]
    #[inline(always)]
    pub fn frame(&self) -> Option<&'f crate::link::RxBytes> {
        self.head.frame
    }

    /// This record, lying in `frame` ([`Self::frame`]).
    #[cfg(feature = "rx-shared-bytes")]
    #[inline(always)]
    pub fn lying_in(mut self, frame: Option<&'f crate::link::RxBytes>) -> Self {
        self.head.frame = frame;
        self
    }

    /// `sample`, a sample lent of this record, its payload named as its range of the frame the
    /// record lies in (`Self::frame`, `sink::SampleRef::in_frame`): unchanged for a
    /// record that lies in no shared frame, and in a build that shares none, where it is the
    /// sample as it was.
    #[inline(always)]
    pub fn place_in_frame<'s>(
        &self,
        sample: crate::sink::SampleRef<'s>,
    ) -> crate::sink::SampleRef<'s>
    where
        'f: 's,
    {
        #[cfg(feature = "rx-shared-bytes")]
        if let Some(frame) = self.head.frame {
            return sample.in_frame(frame);
        }
        sample
    }

    /// Whether the carrying frame rode the reliable channel.
    pub fn reliable(&self) -> bool {
        self.head.reliable
    }

    /// The QoS the host's ingress gave this record, `None` when it is delivered with the QoS its
    /// chain carries: what the dispatch of a Push or a Request reads before its chain.
    #[inline(always)]
    pub fn effective_qos(&self) -> Option<crate::sample::QosLevel> {
        #[cfg(feature = "alloc")]
        {
            self.head.effective_qos
        }
        #[cfg(not(feature = "alloc"))]
        {
            None
        }
    }

    /// Deliver this record with `qos` ([`Admission::DeliverWith`]).
    #[cfg(feature = "alloc")]
    pub fn set_effective_qos(&mut self, qos: crate::sample::QosLevel) {
        self.head.effective_qos = Some(qos);
    }

    /// The literal the key of this record resolves to where the group member that sent it named
    /// the key through an alias of its own (`multicast-declarations`): what a reader that holds no
    /// member's aliases reads in place of the alias, as the router's tables hold a member's keys as
    /// it sent them. `None` for a key that needs no member's alias.
    #[cfg(feature = "multicast-declarations")]
    pub fn literal_key(&self) -> Option<&'a str> {
        self.literal
    }

    /// This record, its key carried as `literal` ([`Self::literal_key`]).
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn with_literal_key(mut self, literal: &'a str) -> Self {
        self.literal = Some(literal);
        self
    }

    /// The carrying frame's sequence number.
    pub fn sn(&self) -> u64 {
        self.head.sn
    }

    /// The carrying frame's priority band.
    pub fn priority(&self) -> crate::qos::Priority {
        self.head.priority
    }

    /// The sender of the record among those whose declarations one table of the session holds:
    /// the tag of the member of a group that sent it, under which the keyexpr ids it names are
    /// read and bound ([`crate::wire_id::sender_peer_key`]), or 0 for the one peer of a link.
    pub fn sender(&self) -> u64 {
        #[cfg(all(
            feature = "session-multicast",
            feature = "alloc",
            feature = "codec-declare",
        ))]
        {
            self.head.sender
        }
        #[cfg(not(all(
            feature = "session-multicast",
            feature = "alloc",
            feature = "codec-declare",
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
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn sent_by(mut self, sender: u64) -> Self {
        self.head.sender = sender;
        self
    }

    /// The Push, as its view: its keyexpr and payload ranges of the frame, and its extension chains
    /// as the bytes they occupy, walked where they lie. `None` when the record is of another kind.
    ///
    /// Always `None` in a build that reads no Push off the wire (`rx-push`).
    #[cfg(feature = "codec-push")]
    pub fn push(&self) -> Option<&'a wz_codecs::push::PushView<'f>> {
        match self.record {
            #[cfg(feature = "rx-push")]
            RecordView::Push(push) => Some(&push.view),
            #[allow(unreachable_patterns)]
            _ => None,
        }
    }

    /// The bytes of the Push after its key expression as they arrived, its extensions and its body,
    /// which a router relays without making the Push whole (`encoded_push::RelayPush::of`). `None`
    /// when the record is of another kind, and always in a build whose lent Push keeps no bytes
    /// (one that only lends).
    #[cfg(feature = "codec-push")]
    pub fn push_tail(&self) -> Option<&'f [u8]> {
        match self.record {
            #[cfg(wz_relay_wire)]
            RecordView::Push(push) => Some(push.tail),
            #[allow(unreachable_patterns)]
            _ => None,
        }
    }

    /// The Push as the reader read it: its view, and the extensions its delivery reads, picked out
    /// of its chains as the reader decoded them, so the delivery walks no chain again; or the
    /// publication of the Request this record lends as the Push of its body
    /// (`Self::lend_publication`), borrowed as its reader read it. `None` when the record is of
    /// another kind, and always in a build that reads no Push off the wire.
    // Read by the delivery of a lent Push (`pubsub`'s `in_place`).
    #[cfg(all(
        feature = "storage-profile",
        any(feature = "pubsub-put", feature = "pubsub-delete")
    ))]
    pub(crate) fn push_read(&self) -> Option<crate::network_message::Publication<'a, 'f>> {
        match self.record {
            #[cfg(feature = "rx-push")]
            RecordView::Push(push) => Some(crate::network_message::Publication::Push(push)),
            #[cfg(wz_request_publication)]
            RecordView::Publication(request) => {
                Some(crate::network_message::Publication::Request(request))
            }
            #[cfg(feature = "rx-push")]
            RecordView::NamedPush(named) => Some(named.push),
            #[allow(unreachable_patterns)]
            _ => None,
        }
    }

    /// The key of the Push this record lends, or of the publication of the Request it does, as the
    /// parts it was sent with. `None` when the record is of another kind.
    #[cfg(all(
        feature = "storage-profile",
        feature = "codec-push",
        any(feature = "pubsub-put", feature = "pubsub-delete")
    ))]
    pub fn push_key(&self) -> Option<crate::wireexpr_resolve::ViewedParts<'f>> {
        #[cfg(feature = "rx-push")]
        if let RecordView::NamedPush(named) = self.record {
            return Some(crate::wireexpr_resolve::ViewedParts::whole(named.key));
        }
        let push = self.push_read()?;
        Some(crate::wireexpr_resolve::ViewedParts::of(
            &push.keyexpr().body,
        ))
    }

    /// The number its session gave the Push this record lends, one it sends both on a link and to a
    /// group ([`crate::way_number`]). `None` for a Push of no number, for one past what a number is
    /// counted in, which no session gives, and when the record is of another kind.
    #[cfg(all(
        feature = "group-link-once",
        feature = "storage-profile",
        any(feature = "pubsub-put", feature = "pubsub-delete")
    ))]
    pub fn way_number(&self) -> Option<u32> {
        #[cfg(feature = "rx-push")]
        if let Some(crate::network_message::Publication::Push(push)) = self.push_read() {
            // Most have no chain to walk for one.
            push.view.extensions.as_option()?;
            return Self::number_in_chain(push);
        }
        None
    }

    /// [`Self::way_number`] of a Push with extensions.
    // Out of line: the walk of the chain would lie in the frame its asker calls the subscribers under.
    #[cfg(all(
        feature = "group-link-once",
        feature = "storage-profile",
        feature = "rx-push",
        any(feature = "pubsub-put", feature = "pubsub-delete")
    ))]
    #[inline(never)]
    fn number_in_chain(push: &crate::network_message::PushRead<'_>) -> Option<u32> {
        let entries = crate::ext_view::walked(push.view.extensions.as_option());
        let number =
            crate::ext_nodeid::read_z64_of(entries, crate::way_number::WAY_NUMBER_EXT_HEADER)?;
        u32::try_from(number).ok()
    }

    /// The Request, as its view: its keyexpr and body ranges of the frame, and its extension chains as
    /// the bytes they occupy, walked where they lie (a chain is not held, so a Request is a few words
    /// however many extensions it may carry). `None` when the record is of another kind, and for a
    /// Query handed as what it asks ([`EventSink::takes_asks`]), whose view is let go of.
    #[cfg(feature = "codec-request")]
    pub fn request(&self) -> Option<&'a wz_codecs::request::RequestView<'f>> {
        self.request_read().map(|request| &request.view)
    }

    /// The bytes the Request occupies where its frame lies, as its reader read them: what a reader
    /// that dispatches it later keeps, to lend it again (`LentWalk::kept`). `None` when the
    /// record is of another kind.
    #[cfg(feature = "codec-request")]
    pub fn request_wire(&self) -> Option<&'f [u8]> {
        #[cfg(wz_asked_requests)]
        if let Some(ask) = self.asked() {
            return Some(ask.wire());
        }
        self.request_read().map(|request| request.wire)
    }

    /// The id of the Request this record lends and its key as the parts it was sent with, whichever
    /// way the Request is handed: as its view or as what it asks ([`EventSink::takes_asks`]).
    /// `None` when the record is of another kind.
    #[cfg(feature = "codec-request")]
    pub fn request_key(
        &self,
    ) -> Option<(
        crate::wire_id::RequestId,
        crate::wireexpr_resolve::ViewedParts<'f>,
    )> {
        #[cfg(wz_asked_requests)]
        if let Some(ask) = self.asked() {
            return Some(ask.key());
        }
        self.request().map(|request| {
            (
                request.rid,
                crate::wireexpr_resolve::ViewedParts::of(&request.keyexpr.body),
            )
        })
    }

    /// What the Request this record lends asks, where its host takes one so
    /// ([`EventSink::takes_asks`]): `None` for a record handed as its view alone.
    #[cfg(wz_asked_requests)]
    pub(crate) fn asked(&self) -> Option<&'a crate::query::RequestAsk<'f>> {
        match self.record {
            RecordView::Asked(ask, _) => Some(ask),
            _ => None,
        }
    }

    /// Whether this record is a Request its host takes as what it asks, on a key that lies whole
    /// where its frame or the peer's table keeps it: its query is pinned with no buffer to compose
    /// the key in (`QueryPeer::pin_request_in_place`). False for every other record.
    #[cfg(feature = "codec-request")]
    #[inline]
    pub fn asks_by_whole_key(&self) -> bool {
        #[cfg(wz_asked_requests)]
        {
            self.asked()
                .is_some_and(crate::query::RequestAsk::key_lies_whole)
        }
        #[cfg(not(wz_asked_requests))]
        {
            false
        }
    }

    /// The Request as the reader read it: its view, and the extensions its dispatch reads, picked
    /// out of its chains as the reader decoded them, so the dispatch walks no chain again. `None`
    /// when the record is of another kind.
    #[cfg(feature = "codec-request")]
    pub fn request_read(&self) -> Option<&'a crate::network_message::RequestRead<'f>> {
        match self.record {
            #[cfg(feature = "rx-request")]
            RecordView::Request(request) => Some(request),
            #[cfg(wz_asked_requests)]
            RecordView::Asked(_, view) => view,
            #[allow(unreachable_patterns)]
            _ => None,
        }
    }

    /// The Request this record lends whose body is a Put or a Del: the one this build hands to
    /// its subscribers (`Self::lend_publication`), asked by the body's tag alone.
    #[cfg(wz_request_publication)]
    fn publication(&self) -> Option<&'a crate::network_message::RequestRead<'f>> {
        use wz_codecs::request::RequestViewVariant;
        self.request_read().filter(|request| {
            matches!(
                request.view.body,
                RequestViewVariant::CodecZenohMsgPut(_) | RequestViewVariant::CodecZenohMsgDel(_)
            )
        })
    }

    /// Whether this record is a Request whose body is a Put or a Del that this build hands to its
    /// subscribers (`Self::lend_publication`). False in every build that lends none.
    pub fn carries_publication(&self) -> bool {
        #[cfg(wz_request_publication)]
        {
            self.publication().is_some()
        }
        #[cfg(not(wz_request_publication))]
        {
            false
        }
    }

    /// This record as the Push of the publication its Request carries, lent to `lend`: a Request
    /// whose body is a Put or a Del is handed to the subscribers as the Push of that body would
    /// be, on the same key, channel, band and sender, its Put or Del and its chains read where the
    /// Request's reader left them (`crate::network_message::Publication`). Its Final is the
    /// queryables' side's to owe. `None` for a record that is no such Request, in a build whose
    /// decoder reads no publication in a Request (`request-put-del`, which refuses such a body as
    /// it reads it), and in a build that reads no Push off the wire or delivers neither a Put nor a
    /// Del (`pubsub-put`, `pubsub-delete`), whose subscribers are handed none. Built in every
    /// form, so that an engine hands what the decoder read whichever crate of the build turned the
    /// reading on.
    pub fn lend_publication<R>(&self, lend: impl FnOnce(&InPlaceRecord<'_, 'f>) -> R) -> Option<R> {
        #[cfg(wz_request_publication)]
        {
            let request = self.publication()?;
            Some(lend(&InPlaceRecord {
                record: RecordView::Publication(request),
                ..*self
            }))
        }
        #[cfg(not(wz_request_publication))]
        {
            let _ = lend;
            None
        }
    }

    /// Lend this record to `hand` with its key said whole as `key`, the one it resolves to, for a reader
    /// that composes no key so long and holds it elsewhere for the call: a Push, the publication a
    /// Request carries, a Request handed as what it asks, and a Response. Its key is what
    /// [`Self::push_key`], [`Self::request_key`], [`Self::response_key`] and the lends of it say; the
    /// view it was read by, which is lent on and copied nowhere, still names it as it was sent. Whether
    /// it was lent: a record of any other kind, and a Request handed by its view alone, is not.
    // Cold and out of line: no shorter key enters it.
    #[cold]
    #[inline(never)]
    pub fn under_key(&self, key: &'f str, hand: &mut dyn FnMut(&InPlaceRecord<'_, 'f>)) -> bool {
        let mut named = |record: RecordView<'_, 'f>| {
            self.hand_as(record, hand);
            true
        };
        // An ask is named where it lies, and by what it was sent with again before `key` may go.
        #[cfg(any(wz_asked_requests, wz_asked_replies))]
        let asked = match self.record {
            #[cfg(wz_asked_requests)]
            RecordView::Asked(ask, _) => Some((ask.named_by(), RecordView::Asked(ask, None))),
            #[cfg(wz_asked_replies)]
            RecordView::Replied(Ok(ask)) => Some((ask.named_by(), self.record)),
            _ => None,
        };
        #[cfg(any(wz_asked_requests, wz_asked_replies))]
        if let Some((name, record)) = asked {
            let sent = name.replace(crate::wireexpr_resolve::ViewedParts::whole(key));
            let handed = named(record);
            name.set(sent);
            return handed;
        }
        #[cfg(all(
            feature = "storage-profile",
            feature = "codec-push",
            feature = "rx-push",
            any(feature = "pubsub-put", feature = "pubsub-delete")
        ))]
        if let Some(push) = self.push_read() {
            return named(RecordView::NamedPush(&NamedPush { push, key }));
        }
        #[cfg(all(
            feature = "storage-profile",
            feature = "codec-response",
            feature = "rx-response"
        ))]
        if let Some(response) = self.response_read() {
            return named(RecordView::NamedReply(&NamedReply { response, key }));
        }
        let _ = (key, &mut named);
        false
    }

    /// Lend `record` to `hand` in this one's place, with no literal beside it.
    // Out of line: each kind [`Self::under_key`] writes anew would make a record of its own.
    #[cold]
    #[inline(never)]
    fn hand_as(&self, record: RecordView<'_, 'f>, hand: &mut dyn FnMut(&InPlaceRecord<'_, 'f>)) {
        hand(&InPlaceRecord {
            record,
            #[cfg(feature = "multicast-declarations")]
            literal: None,
            ..*self
        });
    }

    /// The Response, read as its view where its frame lies: a few words and the bytes
    /// its keyexpr, extensions and body occupy. `None` when the record is of another kind, and for
    /// a reply handed as what it says ([`EventSink::takes_asks`]), whose view is let go of.
    ///
    /// Always `None` in a build that reads no Response off the wire (`rx-response`).
    #[cfg(feature = "codec-response")]
    pub fn response(&self) -> Option<&'a wz_codecs::response::ResponseView<'f>> {
        self.response_read().map(|response| &response.view)
    }

    /// The Response as the reader read it: its view, and the extensions its delivery reads, picked
    /// out of its chains as the reader decoded them, so the delivery walks no chain again. `None`
    /// when the record is of another kind.
    ///
    /// Always `None` in a build that reads no Response off the wire (`rx-response`).
    #[cfg(feature = "codec-response")]
    pub fn response_read(&self) -> Option<&'a crate::network_message::ResponseRead<'f>> {
        match self.record {
            #[cfg(feature = "rx-response")]
            RecordView::Response(response) => Some(response),
            #[cfg(wz_asked_replies)]
            RecordView::Replied(said) => said.err(),
            #[cfg(all(feature = "storage-profile", feature = "rx-response"))]
            RecordView::NamedReply(named) => Some(named.response),
            #[allow(unreachable_patterns)]
            _ => None,
        }
    }

    /// What the Response this record lends says, where its host takes one so
    /// ([`EventSink::takes_asks`]): `None` for a record handed as its view.
    #[cfg(wz_asked_replies)]
    pub(crate) fn reply_ask(&self) -> Option<&'a crate::reply::ReplyAsk<'f>> {
        match self.record {
            RecordView::Replied(said) => said.ok(),
            _ => None,
        }
    }

    /// The id of the request the Response this record lends answers, whichever way the Response is
    /// handed: as its view or as what it says ([`EventSink::takes_asks`]). `None` when the record
    /// is of another kind.
    #[cfg(feature = "codec-response")]
    pub fn response_id(&self) -> Option<crate::wire_id::RequestId> {
        #[cfg(wz_asked_replies)]
        if let Some(ask) = self.reply_ask() {
            return Some(ask.rid());
        }
        self.response().map(|response| response.request_id)
    }

    /// The key of the Response this record lends as the parts it was sent with, whichever way the
    /// Response is handed: as its view or as what it says ([`EventSink::takes_asks`]). `None` when
    /// the record is of another kind.
    #[cfg(feature = "codec-response")]
    pub fn response_key(&self) -> Option<crate::wireexpr_resolve::ViewedParts<'f>> {
        #[cfg(wz_asked_replies)]
        if let Some(ask) = self.reply_ask() {
            return Some(ask.key());
        }
        #[cfg(all(feature = "storage-profile", feature = "rx-response"))]
        if let Some(key) = self.reply_name() {
            return Some(crate::wireexpr_resolve::ViewedParts::whole(key));
        }
        self.response()
            .map(|response| crate::wireexpr_resolve::ViewedParts::of(&response.keyexpr.body))
    }

    /// The whole key a Response lent by its view is named by in place of the one it was sent with
    /// ([`Self::under_key`]).
    #[cfg(all(feature = "storage-profile", feature = "codec-response"))]
    pub(crate) fn reply_name(&self) -> Option<&'f str> {
        match self.record {
            #[cfg(feature = "rx-response")]
            RecordView::NamedReply(named) => Some(named.key),
            _ => None,
        }
    }

    /// Whether this record is a Response whose body is an error, as a node's telling of a query's
    /// timeout is. False in a build that reads no Response off the wire (`rx-response`).
    #[cfg(feature = "codec-response")]
    pub fn tells_error(&self) -> bool {
        #[cfg(wz_asked_replies)]
        if let Some(ask) = self.reply_ask() {
            return ask.tells_error();
        }
        self.response().is_some_and(|response| {
            matches!(
                response.body,
                wz_codecs::response::ResponseViewVariant::CodecZenohErr(_)
            )
        })
    }

    /// This record as the Declare it is ([`LentDeclare`]); `None` when it is of another kind.
    #[cfg(feature = "codec-declare")]
    #[inline(always)]
    pub fn lent_declare(&self) -> Option<LentDeclare<'_, 'a, 'f>> {
        Some(LentDeclare {
            declare: self.declare()?,
            record: self,
        })
    }

    /// The Declare, as it is decoded, its keyexpr, extensions and inner body
    /// ranges of the frame. `None` when the record is of another kind.
    ///
    /// Always `None` in a build that does not lend its control records
    ///, where a Declare arrives as an owned message of
    /// `Poll(FramePayload)`, or reads none off the wire (`rx-control`). Present in every
    /// build with the codec, so a consumer reads both forms whatever the build lends.
    #[cfg(feature = "codec-declare")]
    pub fn declare(&self) -> Option<&'a wz_codecs::declare::DeclareView<'f>> {
        #[cfg(feature = "rx-control")]
        if let RecordView::Declare(declare) = self.record {
            return Some(declare);
        }
        None
    }

    /// The ResponseFinal, as its view reads it. `None` when the record is of another
    /// kind, and always in a build that does not lend its control records
    /// or reads no Response off the wire (`rx-response`).
    #[cfg(all(feature = "codec-frame", feature = "codec-response-final"))]
    pub fn response_final(&self) -> Option<&'a wz_codecs::response_final::ResponseFinalView<'f>> {
        #[cfg(feature = "rx-response")]
        if let RecordView::ResponseFinal(response_final) = self.record {
            return Some(response_final);
        }
        None
    }

    /// Whether the record is a Response or a ResponseFinal: what the pending gets alone read, so
    /// a dispatch that tells the record's kind hands it to them and to no other plane.
    pub fn is_reply(&self) -> bool {
        // Each kind is a bool of its own build, false where the build cannot decode it, so the
        // function has one shape in every feature combination.
        #[cfg(feature = "codec-response")]
        let response = self.response_id().is_some();
        #[cfg(not(feature = "codec-response"))]
        let response = false;
        #[cfg(all(feature = "codec-frame", feature = "codec-response-final"))]
        let response_final = self.response_final().is_some();
        #[cfg(not(all(feature = "codec-frame", feature = "codec-response-final")))]
        let response_final = false;
        response || response_final
    }

    /// The Interest, as its view reads it, its keyexpr and extensions ranges of the
    /// frame. `None` when the record is of another kind, and always in a build that
    /// does not lend its control records or reads none off the
    /// wire (`rx-control`).
    #[cfg(feature = "codec-frame")]
    pub fn interest(&self) -> Option<&'a wz_codecs::interest::InterestView<'f>> {
        #[cfg(feature = "rx-control")]
        if let RecordView::Interest(interest) = self.record {
            return Some(interest);
        }
        None
    }
    /// The Oam, as its view reads it. `None` when the record is of another kind, and always in a
    /// build that does not lend its control records or reads none off the
    /// wire (`rx-control`).
    #[cfg(all(feature = "alloc", feature = "codec-frame"))]
    pub fn oam(&self) -> Option<&'a wz_codecs::oam::OamView<'f>> {
        #[cfg(feature = "rx-control")]
        if let RecordView::Oam(oam) = self.record {
            return Some(oam);
        }
        None
    }

    /// What the record is, as data: the one question a sink switches on to hand the record to the
    /// one plane that reads it, as zenoh-pico's dispatch switches on the record's tag
    /// (`vendor/zenoh-pico/src/session/rx.c` @ `switch (msg->_tag) {`).
    pub fn kind(&self) -> RecordKind {
        match self.record {
            RecordView::Never(never, _) => match never {},
            #[cfg(all(feature = "codec-push", feature = "rx-push"))]
            RecordView::Push(_) => RecordKind::Push,
            // Lent as the Push of its body.
            #[cfg(wz_request_publication)]
            RecordView::Publication(_) => RecordKind::Push,
            #[cfg(all(
                feature = "storage-profile",
                feature = "codec-push",
                feature = "rx-push",
                any(feature = "pubsub-put", feature = "pubsub-delete")
            ))]
            RecordView::NamedPush(_) => RecordKind::Push,
            #[cfg(all(
                feature = "storage-profile",
                feature = "codec-response",
                feature = "rx-response"
            ))]
            RecordView::NamedReply(_) => RecordKind::Response,
            #[cfg(all(feature = "codec-request", feature = "rx-request"))]
            RecordView::Request(_) => RecordKind::Request,
            #[cfg(wz_asked_requests)]
            RecordView::Asked(..) | RecordView::Left => RecordKind::Request,
            #[cfg(all(feature = "codec-response", feature = "rx-response"))]
            RecordView::Response(_) => RecordKind::Response,
            #[cfg(wz_asked_replies)]
            RecordView::Replied(_) => RecordKind::Response,
            #[cfg(all(feature = "codec-declare", feature = "rx-control"))]
            RecordView::Declare(_) => RecordKind::Declare,
            #[cfg(all(
                feature = "codec-frame",
                feature = "codec-response-final",
                feature = "rx-response"
            ))]
            RecordView::ResponseFinal(_) => RecordKind::ResponseFinal,
            #[cfg(all(feature = "codec-frame", feature = "rx-control"))]
            RecordView::Interest(_) => RecordKind::Interest,
            #[cfg(all(feature = "alloc", feature = "codec-frame", feature = "rx-control"))]
            RecordView::Oam(_) => RecordKind::Oam,
        }
    }

    /// The record as the owned message a receive that decodes whole hands: what a host that needs
    /// one record's owned form (a policy that rewrites it, a refusal that charges it) makes of
    /// it, once. `None` for a kind this has no owned projection of, for a view the
    /// projection refuses, and for a reply handed as what it says ([`EventSink::takes_asks`]).
    #[cfg(feature = "alloc")]
    pub fn to_message(&self) -> Option<crate::network_message::NetworkMessage> {
        #[cfg(feature = "codec-push")]
        if let Some(push) = self.push() {
            #[cfg_attr(not(feature = "multicast-declarations"), allow(unused_mut))]
            let mut push = crate::wire::push_of_view(push).ok()?;
            // A key a group member named through its own alias is written as its literal.
            #[cfg(feature = "multicast-declarations")]
            if let Some(literal) = self.literal {
                let _ = crate::push_build::set_push_keyexpr_literal(&mut push, literal);
            }
            return Some(crate::network_message::NetworkMessage::Push(
                alloc::boxed::Box::new(push),
            ));
        }
        #[cfg(wz_asked_requests)]
        if let Some(ask) = self.asked() {
            let read = ask.read_again()?;
            return Some(crate::network_message::NetworkMessage::Request(
                alloc::boxed::Box::new(crate::wire::request_of_view(&read.view).ok()?),
            ));
        }
        #[cfg(feature = "codec-request")]
        if let Some(request) = self.request() {
            #[cfg_attr(not(feature = "multicast-declarations"), allow(unused_mut))]
            let mut request = crate::wire::request_of_view(request).ok()?;
            #[cfg(feature = "multicast-declarations")]
            if let Some(literal) = self.literal {
                let _ = crate::request_build::set_request_keyexpr_literal(&mut request, literal);
            }
            return Some(crate::network_message::NetworkMessage::Request(
                alloc::boxed::Box::new(request),
            ));
        }
        #[cfg(feature = "codec-response")]
        if let Some(response) = self.response() {
            #[cfg_attr(not(feature = "multicast-declarations"), allow(unused_mut))]
            let mut response = crate::wire::response_of_view(response).ok()?;
            #[cfg(feature = "multicast-declarations")]
            if let Some(literal) = self.literal {
                let _ = crate::response_build::set_response_keyexpr_literal(&mut response, literal);
            }
            return Some(crate::network_message::NetworkMessage::Response(
                alloc::boxed::Box::new(response),
            ));
        }
        #[cfg(feature = "codec-frame")]
        if let Some(message) = crate::network_message::control_message_of(self) {
            return Some(message);
        }
        None
    }
}

impl IterationEvent<'_, '_> {
    /// The message the walk of a frame's records left unread that the event tells of, if it is one
    /// (`IterationEvent::Undecoded`): none in a build that writes no log and counts nothing received
    /// and let go of, which tells of none.
    #[inline(always)]
    pub fn undecoded(&self) -> Option<crate::dropped::Undecoded> {
        #[cfg(wz_tells_undecoded)]
        if let IterationEvent::Undecoded(undecoded) = self {
            return Some(*undecoded);
        }
        None
    }

    /// Whether the event hands the application a `Push`: a record lent where its frame lies
    /// ([`IterationEvent::InPlace`]) that is one. The one question a consumer that only wants to
    /// know a Push arrived asks.
    #[cfg(feature = "codec-push")]
    pub fn delivers_push(&self) -> bool {
        matches!(self, IterationEvent::InPlace(record) if record.push().is_some())
    }
}

/// Whether a walk of what `on_event`'s link holds goes on to what comes next, whether that begins with
/// an end asked of `begins_with_end` where the host's read is over: the one rule of a walk between two
/// records of a frame and between two messages of a batch ([`EventSink::takes_ends`]).
#[cfg(all(
    feature = "codec-frame",
    feature = "storage-profile",
    any(feature = "session-unicast", wz_group_frames)
))]
#[inline(always)]
pub(crate) fn takes_next<F: EventSink + ?Sized>(
    on_event: &mut F,
    begins_with_end: impl FnOnce() -> bool,
) -> bool {
    (on_event.takes_another() && !on_event.ends_alone())
        || (on_event.takes_ends() && begins_with_end())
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
/// frame of the receive, and what only `event` reaches is not. The one event a walk raises under
/// its frame for a message it passed over, `IterationEvent::Undecoded`, is a build's that writes
/// a log or counts what it let go of, and asks for one line and one count of it.
///
/// The unicast receive (`drive`, `unicast_rx`, `transport_timers`) takes its sink as a type
/// parameter and not as a trait object: a build drives its sessions through one sink, so the
/// receive calls that sink's methods directly and is one body for it.
///
/// Every `FnMut(IterationEvent)` is a sink whose `record` is the in-place event, which is
/// what the heap profile and the tests pass.
pub trait EventSink {
    /// One event of the session's drive loop. A sink that shares what the walk reads with other
    /// threads ([`Self::hold`]) holds its lock when it answers.
    fn event(&mut self, event: IterationEvent<'_, '_>);

    /// Hold the lock the walk's host shares what the walk reads under (a group's member table and
    /// its chains' buffers), taken again where a record handed since let it go: asked where the
    /// walk reaches any of it, and not after each record. A sink around another asks that one.
    /// Defaults to nothing, for a host that shares none of it or holds its lock through.
    fn hold(&mut self) {}

    /// Run `step`, a step the read of a link makes that may write on the link (the session's
    /// KeepAlive, its Close, a turn of its machine), under what the host's sends on the link are
    /// made under: a link has one writer at a time, as zenoh-pico's read and lease tasks send under
    /// the transmit lock its puts take
    /// (`vendor/zenoh-pico/src/transport/unicast/lease.c` @ `_zp_unicast_send_keep_alive`).
    /// With `waits` the step is always run, behind a send that holds the link; without, not while
    /// one does, and the read goes on. Whether the step is done with for this turn: run, or kept out
    /// by a send whose let go has the host make the session's next step due
    /// (`SessionLinkActions::due_as_let_in`); `false` for one the next turn is to ask for at once,
    /// this one having waited for the link in its turn. A step that can be made later is asked
    /// for without: a read that waits for a send which waits for its peer to read, whose own read
    /// waits the same way, reads nothing until one of the sends gives up. A sink around another
    /// asks that one. Defaults to running it, for a host whose read makes every send.
    fn sends(&mut self, waits: bool, mut step: crate::thin_call::Step<'_>) -> bool {
        let _ = waits;
        step.call();
        true
    }

    /// Run `step`, the one that answers the peer's OpenSyn with the OpenAck its open returns by, as
    /// [`Self::sends`] runs a step it waits for. A host whose other threads reach the link has it up
    /// before that message is written, and gives the step what its sends are made under before
    /// that: the peer's open returns to a program that may ask this host for its links at once, and
    /// a link shown then is one a send goes to, behind the OpenAck. A sink around another asks that
    /// one. Defaults to [`Self::sends`], for a host nothing reaches between two steps of a link.
    #[cfg(feature = "session-unicast-accept")]
    fn opens(&mut self, step: crate::thin_call::Step<'_>) {
        self.sends(true, step);
    }

    /// The last entity id the host's session has handed out, read as the frame of a node of the group
    /// whose JOIN was not heard yet is kept (`crate::unmet`), with the lock held. Defaults to the last
    /// there is, for a host that tells nothing by when it came ([`Self::came_after`]).
    #[cfg(wz_keeps_unmet)]
    fn given(&self) -> crate::wire_id::EntityId {
        crate::wire_id::EntityId::MAX
    }

    /// The records handed from here on came once the host's session had handed out the entity id
    /// `given` and no later one, as [`Self::given`] answered then: an entity declared since was not
    /// there to hear them. [`EntityId::MAX`](crate::wire_id::EntityId) for records that come as they are
    /// handed, as every record does unless this is told. Defaults to nothing.
    #[cfg(wz_keeps_unmet)]
    fn came_after(&mut self, given: crate::wire_id::EntityId) {
        let _ = given;
    }

    /// Whether the host has room for what it keeps beside one more row of a group's member table,
    /// asked as the table grows a row past the most it grew to, before the row is made: a host
    /// that answers `false` has the JOIN refused as one the table has no row for. Defaults to
    /// `true`, for a host that keeps nothing beside the rows. A sink around another asks that one.
    fn room_for_member(&self) -> bool {
        true
    }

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

    /// One record of an inbound frame, lent for the call, after which a sink that shares what the
    /// walk reads may hold nothing ([`Self::hold`]). Defaults to the event that
    /// carries it ([`IterationEvent::InPlace`]).
    fn record(&mut self, record: InPlaceRecord<'_, '_>) {
        self.event(IterationEvent::InPlace(record));
    }

    /// Whether the declaration of a key under the number `id`, of a reliable frame the walk passes over
    /// as one that came late (`SessionLinkActions::brings_late_keys`), is handed as one in its turn
    /// ([`Self::record`]): a host that holds no key by that number takes it. A sink around another asks
    /// that one. Defaults to none.
    fn takes_late_key(&mut self, id: crate::wire_id::ExprId) -> bool {
        let _ = id;
        false
    }

    /// Whether this host is handed a Query as what it asks and not as its view: a record whose
    /// [`InPlaceRecord::request`] is `None`, dispatched as any other, handed once the read of the
    /// Request has returned, so what its queryables are called under holds no view of it. A reply
    /// is handed so too, its [`InPlaceRecord::response`] `None`, and the end of a request's
    /// replies with its view, so its gets' callbacks are called under neither read. A
    /// host that reads the view itself answers `false`, as this defaults to; the answer is a
    /// constant of the host's build, and one that answers `true` has a place for each
    /// ([`Self::ask_place`]). A sink around another asks that one.
    fn takes_asks(&self) -> bool {
        false
    }

    /// Where a walk leaves a record for this host as what it asks ([`Self::takes_asks`]), for
    /// [`Self::hand_asked`] to hand. Asked with none being handed, the place of a host that takes
    /// asks is always there; `None`, the default, for one that takes none.
    fn ask_place(&mut self) -> Option<&mut AskPlace> {
        None
    }

    /// Hand this host the record left in its place ([`Self::ask_place`], [`AskPlace::hand`]), if
    /// one was: asked by the walk that left it once the read of it has returned, or, of a place
    /// whose records wait for the take ([`AskPlace::after_take`]), by the face's read after each
    /// take of the link's input, before anything else is read or served. Nothing for a host with
    /// no place.
    fn hand_asked(&mut self) {}

    /// Whether this host keeps a Request to dispatch later and lends it again
    /// ([`LentWalk::kept`]). One that answers `false` is lent none so, and its read of a Request
    /// is compiled with neither the key a kept one is named by nor the hand of one
    /// ([`Self::kept_request`]): the answer is a constant of the host's build. A sink around another
    /// asks that one. Defaults to `true`.
    fn keeps_requests(&self) -> bool {
        true
    }

    /// A Request the reader kept to dispatch later, lent again from where it was kept
    /// ([`LentWalk::kept`]): handed here and not as a record read now ([`Self::record`]), its
    /// key's note, its judging and its keeping having been done as it was first read. Defaults to
    /// the record's hand. Asked of no host that keeps none ([`Self::keeps_requests`]).
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-request",
        feature = "rx-request",
        feature = "session-unicast",
        feature = "storage-profile"
    ))]
    fn kept_request(&mut self, record: InPlaceRecord<'_, '_>) {
        self.record(record);
    }

    /// The record left in this host's place ([`Self::ask_place`]), lent where it lies, a Request its
    /// reader kept ([`Self::kept_request`]) where `kept`: a host that calls its program under the hand
    /// takes it so, with no copy of it under the callback. Defaults to the record's hand of a copy.
    fn record_left(&mut self, record: &InPlaceRecord<'_, '_>, kept: bool) {
        #[cfg(all(
            feature = "codec-frame",
            feature = "codec-request",
            feature = "rx-request",
            feature = "session-unicast",
            feature = "storage-profile"
        ))]
        if kept {
            return self.kept_request(*record);
        }
        let _ = kept;
        self.record(*record);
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
    /// keeps ([`crate::drive::LentDatagram::kept`]) stops before the next record, to go on from it
    /// on a later step. Asked only of what follows a record it was handed, before that is read, so
    /// it alone never keeps a step from moving on ([`Self::leaves_request`] may). Defaults to
    /// `true`.
    fn takes_another(&mut self) -> bool {
        true
    }

    /// Whether the host does nothing with an Interest: the walk reads and judges the next one as any
    /// other and lends it to nobody ([`Self::record`]). Asked before each Interest is read. A host
    /// with a reader of one anywhere, a judge of records among them, answers `false`, as this
    /// defaults to. A sink around another asks that one.
    fn passes_interests(&self) -> bool {
        false
    }

    /// The walk goes on: another record, message or unit lies behind the one handed last and is
    /// read next. What the program was called with meanwhile may have run for long, and what the
    /// host owes its links by the clock (a KeepAlive) is not held behind all that is left to hand.
    /// `now_ms` is the session's clock where the walk read it for the unit it reads next, else the
    /// host reads its own. Never told behind the last of a walk. A sink around another tells that
    /// one. Defaults to nothing.
    fn goes_on(&mut self, now_ms: Option<u64>) {
        let _ = now_ms;
    }

    /// Whether the host leaves a Request unread now, to be handed it on a later step. Asked only of
    /// a datagram the link keeps ([`crate::drive::LentDatagram::kept`]), with the most bytes the
    /// Request takes: of each Request the walk comes to, before it is read, counted or admitted;
    /// and of one in fragments, known by the first byte of its chain, before the last is taken. The
    /// walk of one left stops before it, so a host that leaves one says so of [`Self::reads_on`]
    /// too, or the same Request is read again at once. Defaults to `false`.
    ///
    /// A session of the slot profile whose link holds its Requests (`wz_requests_stay`) is asked behind
    /// each Request handed too, with `wire` 0: whether that Request is to be handed again, its
    /// answers having left in part ([`crate::query::QueryPeer::leaves_request`]).
    fn leaves_request(&mut self, wire: usize) -> bool {
        let _ = wire;
        false
    }

    /// Whether the host leaves an answer to a get unread now, having no place for it till the get may
    /// be handed it, or a Declare, having none for what it tells the program: a message of at most
    /// `wire` bytes that begins with `head` ([`crate::network_message::answered_by`],
    /// [`crate::network_message::declares`]). Asked where [`Self::leaves_request`] is, of each
    /// Response and each Declare, before it is read, counted or admitted, and of
    /// one in fragments before its last; and a host that leaves one says so of [`Self::reads_on`].
    /// Asked too of the end of a request's replies that begins a frame, in a build whose close may ask
    /// its peer ([`crate::network_message::may_end_a_close`]): a session closed leaves it to the close.
    /// Defaults to `false`.
    fn leaves_answer(&mut self, head: &[u8], wire: usize) -> bool {
        let _ = (head, wire);
        false
    }

    /// Whether a record read now stands behind a Request the host keeps to hand later. Where it does,
    /// every record that is no Request is given to it to keep ([`Self::keep_in_line`]) and not handed, so
    /// the program is handed a link's records in the order they were sent, as a peer that reads one
    /// message at a time would be. Asked as a walk of a link's records begins, and behind each Request.
    /// Defaults to `false`.
    fn stands_behind(&self) -> bool {
        false
    }

    /// `record` was read behind a Request the host keeps ([`Self::stands_behind`]): whether the host
    /// keeps it, to hand in its turn ([`crate::drive::lend_in_line`]), leaves it unread where the link
    /// holds it, which only a walk that may stop (`may_stop`) does and the host then says of
    /// [`Self::reads_on`], or has it handed now. Defaults to handed.
    fn keep_in_line(
        &mut self,
        record: LineRecord<'_>,
        may_stop: bool,
    ) -> crate::network_message::InLine {
        let _ = (record, may_stop);
        crate::network_message::InLine::Handed
    }

    /// Whether the host leaves unread a message in fragments that is no Request, of at most `wire`
    /// bytes beginning with `head`, that is to be kept behind a Request it keeps
    /// ([`Self::stands_behind`]). Asked before its last fragment is taken, where that lies in a
    /// datagram its link keeps, in place of [`Self::leaves_answer`]. Defaults to `false`.
    fn leaves_in_line(&mut self, head: &[u8], wire: usize) -> bool {
        let _ = (head, wire);
        false
    }

    /// The records of the frame just walked have been handed, all of them or as many as the host
    /// took: a host that put off what follows each record of a run does it now. Called once a
    /// walk of a frame's records, after its last record and before what the walk answers is acted
    /// on. The records before a Request do not end at it: they end once that Request is lent, or left
    /// where it lies, and the records after it end again. Defaults to nothing.
    fn end_records(&mut self) {}

    /// Whether the read of a face's input hands this sink another unit
    /// (`face_read::FaceRx::take`): a sink whose session closed reads none past the unit it was
    /// handed. Asked between two units. Defaults to `true`.
    fn reads_on(&self) -> bool {
        true
    }

    /// Whether a host whose read is over ([`Self::takes_another`] or [`Self::reads_on`] `false`, or its
    /// time gone) takes, of the unit it is in and of the next its link holds, the ends at the front:
    /// the end of a get's answers calls the program for nothing but that end, so a read that handed the
    /// last answer tells it too, up to the first record that calls for more. From a `true` on the host
    /// is handed nothing else ([`Self::ends_alone`]), reads on to no unit, and answers the same again.
    /// One that stops for another reason (its session closed, what it owes or left unread) answers
    /// `false`, as this defaults to.
    fn takes_ends(&mut self) -> bool {
        false
    }

    /// Whether the host is handed the ends its link holds and no other record ([`Self::takes_ends`]).
    /// A sink around another asks that one. Defaults to `false`.
    fn ends_alone(&self) -> bool {
        false
    }

    /// Whether someone is waited for by when its answers last came, so that the receive tells of a part
    /// of an answer that came and is not whole yet ([`IterationEvent::AnswerComes`]), which it then
    /// reads the part for, and of one of anything else ([`IterationEvent::PartComes`]). Asked of a part alone, where the link has nothing else to hand. A sink
    /// around another asks that one. Defaults to `false`.
    #[cfg(feature = "reply-loss-marks")]
    fn hears_parts(&mut self) -> bool {
        false
    }

    /// Takes of whole units begin (`begun`) or ended (`face_read::FaceRx::runs`): between the two
    /// this sink is handed what the link already holds, one unit after another while it reads on
    /// ([`Self::reads_on`]), and the link is not waited for. A host that keeps something from one unit
    /// to the next lets go of it as they end. A sink around another that does not pass this on leaves
    /// its host keeping nothing. No default, for that reason: a sink around another passes it on.
    fn takes_units(&mut self, begun: bool);

    /// The walk waits next in a receive no other holder of the session reaches (a group's,
    /// `group_step::StepReads`): what this sink holds that others wait for is let go of here, and
    /// taken again where the walk next reaches it ([`Self::hold`]). Defaults to nothing.
    fn waits(&mut self) {}

    /// Whether the reader this sink hands to owes the session a turn of its own at `now_us`, on
    /// the session's clock in microseconds, which only a later step takes: a walk that would wait
    /// in a receive again ends instead. Defaults to `false`.
    fn owes_turn(&mut self, _now_us: u64) -> bool {
        false
    }

    /// Walk the records of a payload lent where it lies (`walk`) into this sink, each handed
    /// before the next is decoded: how far the walk read, and whether it stopped with this sink to
    /// be asked again: before a record it took no further (`walk` allowing it), or behind a Query
    /// left for it ([`Self::ask_place`]), which nothing more is read before. The one walk of a
    /// receive's records: a link's `Frame`, a group member's, a message rejoined from its fragments
    /// and a lean batch alike, of a frame stepped over, and of a Request its reader kept
    /// ([`LentWalk::kept`]).
    // Out of line and over the sink's own type: a link's read and a group's receive both reach it
    // directly, so the session's sink has one record walk whichever face the payload came by, and
    // no caller takes a copy of it.
    #[cfg(any(
        all(
            feature = "codec-frame",
            feature = "session-multicast",
            feature = "codec-join",
            feature = "codec-close",
            feature = "storage-profile",
            any(
                all(feature = "session-slot", not(feature = "alloc")),
                feature = "alloc"
            )
        ),
        all(
            feature = "codec-frame",
            feature = "session-unicast",
            feature = "storage-profile"
        )
    ))]
    #[inline(never)]
    fn walk_lent(
        &mut self,
        walk: &mut LentWalk<'_>,
    ) -> Result<(usize, bool), crate::parse_error::InboundParseError> {
        walk_lent_payload(walk, self)
    }
}

impl<F: FnMut(IterationEvent<'_, '_>) + ?Sized> EventSink for F {
    fn event(&mut self, event: IterationEvent<'_, '_>) {
        self(event)
    }

    fn takes_units(&mut self, _begun: bool) {}
}

/// The sink of a step that reads nothing, such as a stopped session's last step, which sends its
/// Close and returns before any receive: every event is let go of, and a payload handed to its
/// walk is passed over unread. A host hands this one where it has no sink of its own, and its
/// record walk reads nothing, so it adds no second record walk beside the session's sink's.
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
                feature = "alloc"
            )
        ),
        all(
            feature = "codec-frame",
            feature = "session-unicast",
            feature = "storage-profile"
        )
    ))]
    fn walk_lent(
        &mut self,
        walk: &mut LentWalk<'_>,
    ) -> Result<(usize, bool), crate::parse_error::InboundParseError> {
        Ok((walk.payload.len(), false))
    }

    fn takes_units(&mut self, _begun: bool) {}
}

/// What a walk shows each record it reads to in place of a host ([`LentWalk::shown_to`]): whether it
/// reads the next.
#[cfg(wz_group_frames)]
pub(crate) type Look<'f> = dyn Fn(&InPlaceRecord<'_, '_>) -> bool + 'f;

/// What the records of a walk are read for. A key and a look are borrowed where they lie, so every walk
/// carries no more for them than it did for the key alone.
#[cfg(all(
    feature = "codec-frame",
    any(feature = "session-unicast", wz_group_frames)
))]
#[derive(Clone, Copy)]
pub(crate) enum ReadTo<'f> {
    /// To be handed as they were sent, or stepped over and nothing more.
    Sent(core::marker::PhantomData<&'f ()>),
    /// To be handed under this key in place of the one it was sent with: a Request its reader kept,
    /// its key resolved as it was first read ([`LentWalk::kept`]).
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-request",
        feature = "rx-request",
        feature = "session-unicast",
        feature = "storage-profile"
    ))]
    Kept(&'f &'f str),
    /// To be stepped over, the sink asked of the keys they declare ([`EventSink::takes_late_key`]).
    #[cfg(all(feature = "session-unicast", feature = "storage-profile"))]
    LateKeys,
    /// To be stepped over, each shown to this.
    #[cfg(wz_group_frames)]
    Look(&'f &'f Look<'f>),
    /// To be stepped over up to the first that answers, whole or not, which is noted here.
    #[cfg(wz_hears_parts)]
    Answer(&'f core::cell::Cell<Option<crate::network_message::Answered>>),
}

/// Where a lent record lies and whose it is: what a walk hands each record with besides the
/// record and the sink ([`report_lent_record`]). The head each record of the frame is made with, by
/// build the alias table of the group member that sent it, which a link's record has none of, and what
/// it is read for.
#[cfg(all(
    feature = "codec-frame",
    any(feature = "session-unicast", wz_group_frames)
))]
#[derive(Clone, Copy)]
pub(crate) struct RecordPlace<'c, 'f> {
    pub(crate) head: RecordHead<'f>,
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) aliases:
        Option<&'c core::cell::RefCell<hashbrown::HashMap<u64, alloc::string::String>>>,
    /// What it is read for.
    pub(crate) to: ReadTo<'f>,
    // The lifetimes of the columns and the frame, held where the build borrows none of them.
    pub(crate) _lent: core::marker::PhantomData<(&'c mut (), &'f ())>,
}

#[cfg(all(
    feature = "codec-frame",
    any(feature = "session-unicast", wz_group_frames)
))]
impl<'f> RecordPlace<'_, 'f> {
    /// The frame the record lies in where its link lent one as shareable storage.
    #[cfg(feature = "storage-profile")]
    fn unit_frame(&self) -> crate::link::UnitFrame<'f> {
        #[cfg(feature = "rx-shared-bytes")]
        {
            self.head.frame
        }
        #[cfg(not(feature = "rx-shared-bytes"))]
        {
            core::marker::PhantomData
        }
    }

    /// A record of a frame of `reliable`, `sn` and `priority`, lying in no shared frame, of no
    /// group member: a batch's record a host lends of its own bytes (`lend_batch`).
    #[cfg(any(test, feature = "session-unicast", wz_group_frames))]
    pub(crate) fn of_frame(reliable: bool, sn: u64, priority: crate::qos::Priority) -> Self {
        Self {
            head: RecordHead::of_frame(reliable, sn, priority),
            #[cfg(all(
                feature = "multicast-declarations",
                feature = "codec-frame",
                feature = "codec-join",
                feature = "codec-close",
                feature = "storage-profile"
            ))]
            aliases: None,
            to: ReadTo::Sent(core::marker::PhantomData),
            _lent: core::marker::PhantomData,
        }
    }
}

/// Hand one record a walk LENT ([`crate::network_message::try_for_each_record`]) to
/// `sink` as the record it carries ([`EventSink::record`]), with the carrying frame's
/// own reliability, SN and priority, as `lent_in_place` makes it. The one place a lent record
/// is handed on as it is, shared by the unicast receive path and the multicast one, so a Push is
/// delivered the same whichever transport it arrived on.
///
/// Where the build keeps a group's members apart, `member` is the tag of the member that sent it,
/// which the walk put a Declare's id under as it read it (`multicast_member_scope::scope`), `None`
/// for a link's record.
///
/// Its callers are the unicast walk (`drive`, which is `session-unicast`) and the walk of a
/// group's Frame (`multicast_rx`, `wz_group_frames`); a test build that has neither carries
/// no caller, so `test` is not a reason to compile it.
#[cfg(all(
    feature = "codec-frame",
    any(feature = "session-unicast", wz_group_frames)
))]
// Inlined where the walk reads a kind of its own, so the sink's hand of that kind is compiled into
// the body that read it and no kind is asked of the record.
#[inline(always)]
pub(crate) fn report_lent_record<'f, S: EventSink + ?Sized>(
    one: crate::network_message::WalkedRecord<'_, 'f>,
    place: RecordPlace<'_, 'f>,
    sink: &mut S,
) {
    hand_lent_record(one, place, sink, false);
}

/// Leave `record` in `sink`'s place as what it asks ([`EventSink::ask_place`]), for the walk's
/// caller to have it handed once the read of it has returned (`leaves`), or hand it here
/// (`AskPlace::leave`).
#[cfg(wz_asked_requests)]
#[inline(always)]
fn leave_asked<'a, 'f, S: EventSink + ?Sized>(
    record: InPlaceRecord<'a, 'f>,
    sink: &mut S,
    kept: bool,
    leaves: bool,
) {
    let Some(place) = sink.ask_place() else {
        debug_assert!(false, "a host is lent a record while it is handed one");
        return;
    };
    if place.leave(record, kept, leaves) {
        sink.hand_asked();
    }
}

/// Whether a record of `kind` is left for a host that takes one as what it asks
/// ([`EventSink::takes_asks`]): those whose hand calls the program under no lock.
#[cfg(wz_asked_requests)]
const fn is_left(kind: RecordKind) -> bool {
    match kind {
        RecordKind::Request => true,
        RecordKind::Response | RecordKind::ResponseFinal => cfg!(wz_asked_replies),
        RecordKind::Push | RecordKind::Declare | RecordKind::Interest | RecordKind::Oam => false,
    }
}

/// A record a walk left for its host ([`EventSink::ask_place`]): what it asks or says, and the
/// record it is handed as.
#[cfg(wz_asked_requests)]
struct LeftAsk<'a, 'f> {
    ask: Asked<'f>,
    /// The record as it was judged, which lends its view where it is handed under its read, and
    /// [`RecordView::Left`] where it is handed after it.
    record: InPlaceRecord<'a, 'f>,
}

#[cfg(wz_asked_requests)]
impl LeftAsk<'_, '_> {
    /// Whether the record is to be handed under its read: where `asked` says so, and where its key
    /// is a member's literal. One that is not keeps no view.
    #[inline(always)]
    fn under_read(&mut self, asked: bool) -> bool {
        #[cfg(feature = "multicast-declarations")]
        let asked = asked || self.record.literal_key().is_some();
        if !asked {
            self.record.record = RecordView::Left;
        }
        asked
    }
}

/// What a record left for its host asks or says ([`LeftAsk`]), of the frame alone.
#[cfg(wz_asked_requests)]
enum Asked<'f> {
    Request(crate::query::RequestAsk<'f>),
    /// A Request its reader kept and lends again ([`EventSink::kept_request`]).
    #[cfg_attr(not(feature = "session-unicast"), allow(dead_code))]
    Kept(crate::query::RequestAsk<'f>),
    #[cfg(wz_asked_replies)]
    Reply(crate::reply::ReplyAsk<'f>),
    /// The end of a request's replies, as its view: an id and a range of the frame.
    #[cfg(wz_asked_replies)]
    End(wz_codecs::response_final::ResponseFinalView<'f>),
    /// Nothing apart from its view, which it is handed by.
    Viewed,
}

/// The room lies in each link's row, so a record left there takes no more than a Query, its record
/// and whether it was kept, on every target. A build without the heap reads no value of a query, so
/// its Query is the smaller, and no host of it keeps a room.
#[cfg(all(wz_asked_replies, feature = "alloc"))]
const _: () = {
    struct Query {
        _ask: crate::query::RequestAsk<'static>,
        _record: InPlaceRecord<'static, 'static>,
        _kept: bool,
    }
    assert!(
        core::mem::size_of::<LeftAsk<'static, 'static>>() <= core::mem::size_of::<Query>(),
        "what is left of a reply grows the row"
    );
};

/// The memory an [`AskPlace`] leaves its record in, which its host keeps where no frame of a walk
/// holds it. Whole whatever its bytes are: written by the first record left in it, and by nothing
/// before.
pub struct AskRoom {
    #[cfg(wz_asked_requests)]
    left: core::mem::MaybeUninit<LeftAsk<'static, 'static>>,
}

impl AskRoom {
    /// A room nothing was left in.
    pub const fn new() -> Self {
        Self {
            #[cfg(wz_asked_requests)]
            left: core::mem::MaybeUninit::uninit(),
        }
    }
}

impl Default for AskRoom {
    fn default() -> Self {
        Self::new()
    }
}

/// Where a walk leaves the record it read last for a host that takes one as what it asks
/// ([`EventSink::ask_place`]): a Request, a Response or a ResponseFinal. What is said of it lies
/// here, for the walk alone, and the record in the room the place is made over. At most one lies
/// there: the walk hands it before it reads on, or ends after it, and the face's read hands it
/// before it takes more.
pub struct AskPlace {
    #[cfg(wz_asked_requests)]
    room: core::ptr::NonNull<AskRoom>,
    /// Whether a record lies in the room.
    #[cfg(wz_asked_requests)]
    left: bool,
    /// Whether a record of a datagram its link keeps waits here for the take that read it to
    /// return.
    #[cfg(wz_asked_requests)]
    waits: bool,
}

impl AskPlace {
    /// A place over `room` each of whose records is handed by the walk that left it.
    ///
    /// # Safety
    ///
    /// What is left here borrows the datagram it was read from, and a record handed under its read
    /// that read's view, with no lifetime to say so. Whoever makes a place answers for its host's
    /// [`EventSink::hand_asked`] handing what is left ([`Self::hand`]) whenever it is asked, and for
    /// `room`: it is valid for writes for as long as the place stands, and this place alone reaches
    /// it meanwhile.
    pub const unsafe fn under_walk(room: core::ptr::NonNull<AskRoom>) -> Self {
        // SAFETY: by the caller.
        unsafe { Self::over(room, false) }
    }

    /// A place over `room`, a record of a kept datagram waiting in it for the take or not.
    ///
    /// # Safety
    ///
    /// As [`Self::under_walk`], and [`Self::after_take`] where a record `waits`.
    const unsafe fn over(room: core::ptr::NonNull<AskRoom>, waits: bool) -> Self {
        #[cfg(not(wz_asked_requests))]
        let _ = (room, waits);
        Self {
            #[cfg(wz_asked_requests)]
            room,
            #[cfg(wz_asked_requests)]
            left: false,
            #[cfg(wz_asked_requests)]
            waits,
        }
    }

    /// A place where a record of a datagram its link keeps waits for the take that read it to
    /// return, so the program's callbacks are called under none of the receive's frames. The walk
    /// ends after it, and the face's read goes on from there.
    ///
    /// # Safety
    ///
    /// As [`Self::under_walk`]; and the host is asked to hand what waits here, or the place is
    /// dropped, before the datagram's link is next asked to receive or let go of: a datagram its
    /// link keeps ([`LentDatagram::kept`](crate::drive::LentDatagram::kept)) lies unwritten until
    /// then, as does one its link need not lend again
    /// ([`DatagramReader::ends`](crate::drive::DatagramReader::ends)), and a record of any other never
    /// waits.
    pub const unsafe fn after_take(room: core::ptr::NonNull<AskRoom>) -> Self {
        // SAFETY: by the caller.
        unsafe { Self::over(room, true) }
    }

    /// A place over `room`, where the record of a place let go of by [`Self::leave_lying`] lies.
    ///
    /// # Safety
    ///
    /// As [`Self::under_walk`]; and a record a place over `room` held lies there, that place let go
    /// of by [`Self::leave_lying`] and none made of it since.
    pub const unsafe fn left_in(room: core::ptr::NonNull<AskRoom>) -> Self {
        #[cfg(not(wz_asked_requests))]
        let _ = room;
        Self {
            #[cfg(wz_asked_requests)]
            room,
            #[cfg(wz_asked_requests)]
            left: true,
            #[cfg(wz_asked_requests)]
            waits: false,
        }
    }

    /// Have each record left here from now on handed by the walk that leaves it ([`Self::under_walk`]),
    /// where one waited for the take ([`Self::after_take`]).
    pub fn hand_under_walk(&mut self) {
        #[cfg(wz_asked_requests)]
        {
            self.waits = false;
        }
    }

    /// Let go of the place alone: a record that lies here stays in the room, for the place made of it
    /// next ([`Self::left_in`]), which hands it or lets go of it.
    #[inline(always)]
    pub fn leave_lying(self) {
        let _ = core::mem::ManuallyDrop::new(self);
    }

    /// Whether a record lies here.
    #[inline(always)]
    pub fn holds(&self) -> bool {
        #[cfg(wz_asked_requests)]
        {
            self.left
        }
        #[cfg(not(wz_asked_requests))]
        {
            false
        }
    }

    /// Leave `record` as what it asks. Whether it is to be handed now, under its read: where the
    /// caller hands it at once (`leaves` being false), where it is handed by its view, as a
    /// publication is, and where its key is a member's literal, which is lent for the hand alone.
    // Compiled into the read of each kind, whose frame has returned before the program is called: the
    // read names the kind, so an answer's asks nothing of it and is no call of its own.
    #[cfg(wz_asked_requests)]
    #[inline(always)]
    fn leave<'a, 'f>(&mut self, record: InPlaceRecord<'a, 'f>, kept: bool, leaves: bool) -> bool {
        match record.record {
            #[cfg(wz_asked_replies)]
            RecordView::Response(read) => {
                let left = self.lie(LeftAsk {
                    ask: Asked::Reply(crate::reply::ReplyAsk::envelope(read)),
                    record,
                });
                let said = match &mut left.ask {
                    Asked::Reply(ask) => ask.read_said(read) == Ok(true),
                    _ => false,
                };
                // Its view is owed to its owned projection alone; with none, it is left with its id.
                let by_view = !said && OwedToProjection::BUILT;
                if by_view {
                    left.ask = Asked::Viewed;
                }
                left.under_read(!leaves || by_view)
            }
            #[cfg(wz_asked_replies)]
            RecordView::ResponseFinal(view) => self
                .lie(LeftAsk {
                    ask: Asked::End(view.clone()),
                    record,
                })
                .under_read(!leaves),
            RecordView::Request(read) => self.leave_request(read, record, kept, leaves),
            _ => self
                .lie(LeftAsk {
                    ask: Asked::Viewed,
                    record,
                })
                .under_read(true),
        }
    }

    /// [`Self::leave`] of the Request `record`, read as `read`.
    // Out of line: a Request is left at two places of its read, kept and not.
    #[cfg(wz_asked_requests)]
    #[inline(never)]
    fn leave_request<'a, 'f>(
        &mut self,
        read: &'a crate::network_message::RequestRead<'f>,
        record: InPlaceRecord<'a, 'f>,
        kept: bool,
        leaves: bool,
    ) -> bool {
        // Its envelope written where it lies and then the rest: a Query read whole first would be held
        // here and copied there.
        let ask = crate::query::RequestAsk::envelope(read, record.effective_qos());
        let left = self.lie(LeftAsk {
            ask: if kept {
                Asked::Kept(ask)
            } else {
                Asked::Request(ask)
            },
            record,
        });
        let by_view = match &mut left.ask {
            Asked::Request(ask) | Asked::Kept(ask) => {
                ask.read_query(read);
                cfg!(wz_request_publication) && !ask.carries_query()
            }
            _ => true,
        };
        left.under_read(!leaves || by_view)
    }

    /// `left` laid in the room, where it lies.
    #[cfg(wz_asked_requests)]
    #[inline(always)]
    fn lie<'a, 'f>(&mut self, left: LeftAsk<'a, 'f>) -> &mut LeftAsk<'a, 'f> {
        debug_assert!(!self.left, "a record is left over one no one was handed");
        // SAFETY: the room is this place's alone and valid for writes (`Self::under_walk`), and the
        // lifetimes alone are changed. What is handed under its read is handed before this lend of
        // it ends; what is not lends no view, and is handed before the datagram it borrows is
        // written again or let go of, by the walk that left it or by the face's read
        // (`Self::after_take`).
        let room = unsafe {
            &mut *self
                .room
                .as_ptr()
                .cast::<core::mem::MaybeUninit<LeftAsk<'a, 'f>>>()
        };
        self.left = true;
        room.write(left)
    }

    /// Whether what lies here is an answer, a reply or the end of a request's replies.
    #[inline(always)]
    pub fn holds_answer(&self) -> bool {
        #[cfg(wz_asked_replies)]
        {
            // SAFETY: a record lies in the room where `left` says so, which this place alone reaches.
            self.left
                && !matches!(
                    unsafe { &(*self.room.as_ptr()).left.assume_init_ref().ask },
                    Asked::Request(_) | Asked::Kept(_)
                )
        }
        #[cfg(not(wz_asked_replies))]
        {
            false
        }
    }

    /// Hand `sink` the record left here, if one was, as its walk would have handed it
    /// ([`EventSink::record`]), and let go of it.
    #[inline(always)]
    pub fn hand<S: EventSink + ?Sized>(&mut self, sink: &mut S) {
        if self.holds_answer() {
            self.hand_answer(sink);
        } else {
            self.hand_request(sink);
        }
    }

    /// [`Self::hand`] of a Request, and of nothing where an answer lies here: a host that calls its
    /// program under each kind's own frame asks which lies here first ([`Self::holds_answer`]).
    #[inline(always)]
    pub fn hand_request<S: EventSink + ?Sized>(&mut self, sink: &mut S) {
        #[cfg(wz_asked_requests)]
        if self.left {
            // SAFETY: a record lies in the room, and nothing of it is read past its let-go below.
            let left = unsafe { self.lying() };
            let kept = matches!(left.ask, Asked::Kept(_)) && sink.keeps_requests();
            // The record is of that kind alone, so the host's hand of it asks no kind.
            if let Asked::Request(ask) | Asked::Kept(ask) = &left.ask {
                left.record.record = RecordView::Asked(ask, left.record.request_read());
                sink.record_left(&left.record, kept);
                self.let_go();
            }
        }
        #[cfg(not(wz_asked_requests))]
        let _ = sink;
    }

    /// [`Self::hand`] of an answer, and of nothing where a Request lies here.
    #[inline(always)]
    pub fn hand_answer<S: EventSink + ?Sized>(&mut self, sink: &mut S) {
        #[cfg(wz_asked_replies)]
        if self.left {
            // SAFETY: a record lies in the room, and nothing of it is read past its let-go below.
            let left = unsafe { self.lying() };
            let said = match &left.ask {
                Asked::Request(_) | Asked::Kept(_) => return,
                Asked::Reply(ask) => Some(RecordView::Replied(Ok(ask))),
                Asked::End(view) => Some(RecordView::ResponseFinal(view)),
                // No view is kept where no owned projection is made of one (`Self::leave`).
                Asked::Viewed if !OwedToProjection::BUILT => None,
                Asked::Viewed => left
                    .record
                    .response_read()
                    .map(|view| RecordView::Replied(Err(view))),
            };
            if let Some(said) = said {
                left.record.record = said;
                sink.record_left(&left.record, false);
            }
            self.let_go();
        }
        #[cfg(not(wz_asked_replies))]
        let _ = sink;
    }

    /// The record that lies here, where it lies: handed so, it takes no room of the frame its hand
    /// calls the program under.
    ///
    /// # Safety
    ///
    /// One lies here, and what is lent of it is read no more once it is let go of
    /// ([`Self::let_go`]) or another is left.
    #[cfg(wz_asked_requests)]
    #[inline(always)]
    unsafe fn lying<'a>(&self) -> &'a mut LeftAsk<'a, 'a> {
        // SAFETY: the room holds a record by the caller, this place alone reaches it, and the
        // lifetimes alone are changed, as where it was laid (`Self::lie`).
        unsafe {
            &mut *core::ptr::addr_of_mut!((*self.room.as_ptr()).left).cast::<LeftAsk<'a, 'a>>()
        }
    }

    /// Let go of the record left here, if one was.
    #[cfg(wz_asked_requests)]
    #[inline(always)]
    fn let_go(&mut self) {
        if core::mem::replace(&mut self.left, false) {
            // SAFETY: a record lies in the room, which this place alone reaches, and the place
            // reads it no more.
            unsafe { (*self.room.as_ptr()).left.assume_init_drop() }
        }
    }
}

// A callback that unwinds out of the hand leaves its record here.
#[cfg(wz_asked_requests)]
impl Drop for AskPlace {
    #[inline(always)]
    fn drop(&mut self) {
        self.let_go();
    }
}

/// [`report_lent_record`]; a record that a host takes as what it asks ([`is_left`]) left in the host's
/// place where the caller has it handed once the read of it has returned (`leaves`), and handed
/// from there under its read where it does not ([`leave_asked`]).
#[cfg(all(
    feature = "codec-frame",
    any(feature = "session-unicast", wz_group_frames)
))]
#[inline(always)]
fn hand_lent_record<'f, S: EventSink + ?Sized>(
    one: crate::network_message::WalkedRecord<'_, 'f>,
    place: RecordPlace<'_, 'f>,
    sink: &mut S,
    leaves: bool,
) {
    #[cfg(not(wz_asked_requests))]
    let _ = leaves;
    let RecordPlace {
        head,
        #[cfg(all(
            feature = "multicast-declarations",
            feature = "codec-frame",
            feature = "codec-join",
            feature = "codec-close",
            feature = "storage-profile"
        ))]
        aliases,
        #[cfg(all(
            feature = "codec-frame",
            feature = "codec-request",
            feature = "rx-request",
            feature = "session-unicast",
            feature = "storage-profile"
        ))]
        to,
        ..
    } = place;
    // A kept Request was judged as it was first read, so it is not asked of again. Asked of a
    // Request alone: this is compiled into the read of each kind, and what no other kind can be is
    // no hand of theirs. Its record is a value of its own and not the one handed below: that one,
    // lent out here by its address, would have its kind read back out of memory after, and the hand
    // of every kind would be compiled into a Request's read.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-request",
        feature = "rx-request",
        feature = "session-unicast",
        feature = "storage-profile"
    ))]
    if sink.keeps_requests() && matches!(to, ReadTo::Kept(_)) {
        if let Some(record) =
            lent_in_place(one, head).filter(|record| record.request_read().is_some())
        {
            #[cfg(wz_asked_requests)]
            if sink.takes_asks() {
                leave_asked(record, sink, true, leaves);
                return;
            }
            sink.kept_request(record);
            return;
        }
    }
    if let Some(record) = lent_in_place(one, head) {
        // A key the sending member named through an alias of its own travels as its literal, which
        // the router's forwarding and the host's ingress read: they hold no member's aliases.
        #[cfg(all(
            feature = "multicast-declarations",
            feature = "codec-frame",
            feature = "codec-join",
            feature = "codec-close",
            feature = "storage-profile"
        ))]
        let literal = aliases.and_then(|aliases| member_literal(&record, &aliases.borrow()));
        #[cfg(all(
            feature = "multicast-declarations",
            feature = "codec-frame",
            feature = "codec-join",
            feature = "codec-close",
            feature = "storage-profile"
        ))]
        let record = match literal.as_deref() {
            Some(literal) => record.with_literal_key(literal),
            None => record,
        };
        // The QoS is set in place, not by a call that returns the record: a build that reads no
        // kind of record has none to make, and a hand-off after such a call is unreachable code.
        #[cfg(feature = "alloc")]
        let mut record = record;
        #[cfg(feature = "alloc")]
        match admission_of(sink, || {
            let facts = crate::judged::JudgedFacts::of_record(&record);
            #[cfg(feature = "multicast-declarations")]
            if let Some(literal) = record.literal_key() {
                return facts.with_literal_key(literal);
            }
            facts
        }) {
            Admission::Deliver => {}
            Admission::DeliverWith(qos) => record.set_effective_qos(qos),
            Admission::Drop => return,
        }
        #[cfg(wz_asked_requests)]
        if sink.takes_asks() && is_left(record.kind()) {
            leave_asked(record, sink, false, leaves);
            return;
        }
        sink.record(record);
    }
}

#[cfg(all(
    feature = "multicast-declarations",
    feature = "codec-frame",
    feature = "codec-join",
    feature = "codec-close",
    feature = "storage-profile"
))]
/// The literal the key of `record` resolves to in `aliases`, the alias table of the group member
/// that sent it, where the member named the key through an alias of its own (`M=1`, an id not 0):
/// `None` for a literal key, a key of the receiver's space, or an alias the member never declared.
fn member_literal(
    record: &InPlaceRecord<'_, '_>,
    aliases: &hashbrown::HashMap<u64, alloc::string::String>,
) -> Option<alloc::string::String> {
    match crate::judged::JudgedFacts::of_record(record).key()? {
        key @ crate::judged::JudgedKey::Wire {
            id, senders: true, ..
        } if id != 0 => key.resolve_in(crate::wireexpr_resolve::MappingSpaces::peer_only(aliases)),
        _ => None,
    }
}

/// Walk `batch`, the records of a frame whose bytes the host holds itself (a capture it replays,
/// a frame a test writes), where they lie, and hand each to `sink` as a link's receive hands a
/// frame's records (`report_lent_record`), `reliable`, `sn` and `priority` being the frame's own.
/// Each record's chains are judged by `rules`: the link's where the frame came over one, the
/// build's ([`ChainRules::BUILD`](crate::ext_admit::ChainRules::BUILD)) for bytes no session read.
/// A batch with no record is reported as a link's walk reports an empty frame. Answers how far
/// the walk read, or the error of the record it stopped at, the records before it handed. A build
/// that reads a link's Frame or a group's has it.
#[cfg(all(
    feature = "codec-frame",
    any(
        feature = "session-unicast",
        all(
            feature = "session-multicast",
            feature = "codec-join",
            feature = "codec-close",
            feature = "storage-profile"
        )
    )
))]
pub fn lend_batch<S: EventSink + ?Sized>(
    rules: crate::ext_admit::ChainRules,
    batch: &[u8],
    reliable: bool,
    sn: u64,
    priority: crate::qos::Priority,
    sink: &mut S,
) -> Result<usize, crate::parse_error::InboundParseError> {
    let mut handed = false;
    let walked = crate::network_message::try_for_each_record(rules, batch, |one| {
        report_lent_record(
            one,
            RecordPlace::of_frame(reliable, sn, priority),
            &mut *sink,
        );
        handed = true;
        Ok(())
    });
    sink.end_records();
    let walked = walked?;
    if !handed {
        tell_empty_frame(
            &RecordPlace::of_frame(reliable, sn, priority),
            #[cfg(feature = "alloc")]
            false,
            sink,
        );
    }
    Ok(walked)
}

/// Report to `sink` a frame that carried no record, `place` being what it says of itself and
/// `has_ext` whether it carried an extension chain.
// Out of line: the peers of neither reference implementation write such a frame.
#[cfg(all(
    feature = "codec-frame",
    any(
        feature = "session-unicast",
        all(
            feature = "session-multicast",
            feature = "codec-join",
            feature = "codec-close",
            feature = "storage-profile"
        )
    )
))]
#[cold]
#[inline(never)]
fn tell_empty_frame<S: EventSink + ?Sized>(
    place: &RecordPlace<'_, '_>,
    #[cfg(feature = "alloc")] has_ext: bool,
    sink: &mut S,
) {
    let RecordHead {
        reliable,
        sn,
        priority,
        ..
    } = place.head;
    #[cfg(feature = "alloc")]
    sink.event(IterationEvent::Poll(&DriverLoopOutcome::FramePayload {
        reliable,
        sn,
        messages: FrameRecords::new(),
        has_ext,
        priority,
    }));
    #[cfg(not(feature = "alloc"))]
    sink.event(IterationEvent::Poll(&DriverLoopOutcome::EmptyFrame {
        reliable,
        sn,
        priority,
    }));
}

/// A record told to be a Declare ([`InPlaceRecord::lent_declare`]): what a dispatch that told the
/// record's kind hands each plane that reads a Declare, so none of them asks the record again what
/// it is.
#[cfg(feature = "codec-declare")]
#[derive(Clone, Copy, Debug)]
pub struct LentDeclare<'r, 'a, 'f: 'a> {
    declare: &'a wz_codecs::declare::DeclareView<'f>,
    record: &'r InPlaceRecord<'a, 'f>,
}

/// Whether `named`, the key an undeclaration carries beside its id, is named by an id of the reader's own
/// space.
#[cfg(feature = "codec-declare")]
fn retracts_ours(
    named: &sce_forge_runtime::codec::Maybe<wz_codecs::wire_expr_ext::WireExprExtView<'_>>,
) -> bool {
    named
        .as_option()
        .is_some_and(|named| crate::declare_ext_keyexpr::ExtKeyexpr::kept(named).names_ours())
}

#[cfg(feature = "codec-declare")]
impl<'r, 'a, 'f> LentDeclare<'r, 'a, 'f> {
    /// The Declare, as [`InPlaceRecord::declare`] lends it.
    #[inline(always)]
    pub fn view(self) -> &'a wz_codecs::declare::DeclareView<'f> {
        self.declare
    }

    /// Who sent it ([`InPlaceRecord::sender`]).
    #[inline(always)]
    pub fn sender(self) -> u64 {
        self.record.sender()
    }

    /// Whether it names its key by an id of the reader's own space (`M=0`), so a dispatch lends that
    /// space to resolve it: a declaration by its key, an undeclaration by the one it carries beside
    /// its id. A Final names none.
    #[inline(always)]
    pub fn names_own_space(self) -> bool {
        use wz_codecs::declare::DeclareViewVariant as V;
        use wz_codecs::wireexpr::WireexprViewVariant;
        let keyexpr = match &self.declare.body {
            V::CodecZenohDeclKexpr(decl) => &decl.keyexpr,
            V::CodecZenohDeclSubscriber(decl) => &decl.keyexpr,
            V::CodecZenohDeclQueryable(decl) => &decl.keyexpr,
            V::CodecZenohDeclToken(decl) => &decl.keyexpr,
            V::CodecZenohUndeclSubscriber(undecl) => return retracts_ours(&undecl.wire_expr),
            V::CodecZenohUndeclQueryable(undecl) => return retracts_ours(&undecl.wire_expr),
            V::CodecZenohUndeclToken(undecl) => return retracts_ours(&undecl.wire_expr),
            _ => return false,
        };
        matches!(keyexpr.body, WireexprViewVariant::WireexprNonlocal(_))
    }

    /// Whether it declares or undeclares a key: what binds the sender's aliases, and no plane of
    /// the declarations made on keys reads.
    #[inline(always)]
    pub fn of_key(self) -> bool {
        use wz_codecs::declare::DeclareViewVariant as V;
        matches!(
            self.declare.body,
            V::CodecZenohDeclKexpr(_) | V::CodecZenohUndeclKexpr(_)
        )
    }

    /// The number it declares a key under (`true`) or takes one back of, `None` for any other
    /// declaration and for a number no key is declared under.
    pub fn numbered_key(self) -> Option<(crate::wire_id::ExprId, bool)> {
        use wz_codecs::declare::DeclareViewVariant as V;
        let (id, declares) = match &self.declare.body {
            V::CodecZenohDeclKexpr(decl) => (decl.id, true),
            V::CodecZenohUndeclKexpr(undecl) => (undecl.id, false),
            _ => return None,
        };
        Some((crate::wire_id::ExprId::try_from(id).ok()?, declares))
    }

    /// The number it declares a key under or takes one back of ([`Self::numbered_key`]), and that key
    /// where it declares it whole.
    #[cfg(feature = "group-key-form")]
    pub fn numbered_text(self) -> Option<(crate::wire_id::ExprId, Option<&'f str>)> {
        use wz_codecs::declare::DeclareViewVariant as V;
        let (number, _) = self.numbered_key()?;
        let V::CodecZenohDeclKexpr(decl) = &self.declare.body else {
            return Some((number, None));
        };
        let parts = crate::wireexpr_resolve::ViewedParts::of(&decl.keyexpr.body);
        Some((number, parts.suffix.filter(|_| parts.id == 0)))
    }

    /// The parts the subscriber, the queryable or the token it declares names its key by, `None` for
    /// any other declaration.
    pub fn declared_parts(self) -> Option<crate::wireexpr_resolve::ViewedParts<'f>> {
        use wz_codecs::declare::DeclareViewVariant as V;
        let keyexpr = match &self.declare.body {
            V::CodecZenohDeclSubscriber(decl) => &decl.keyexpr,
            V::CodecZenohDeclQueryable(decl) => &decl.keyexpr,
            V::CodecZenohDeclToken(decl) => &decl.keyexpr,
            _ => return None,
        };
        Some(crate::wireexpr_resolve::ViewedParts::of(&keyexpr.body))
    }

    /// The key of the subscriber it declares, where its peer named it whole.
    #[cfg(feature = "shared-key-ids")]
    pub fn subscriber_spelt_out(self) -> Option<&'f str> {
        use wz_codecs::declare::DeclareViewVariant as V;
        let V::CodecZenohDeclSubscriber(decl) = &self.declare.body else {
            return None;
        };
        let parts = crate::wireexpr_resolve::ViewedParts::of(&decl.keyexpr.body);
        parts.suffix.filter(|_| parts.id == 0)
    }

    /// Whether it declares or undeclares a token, which moves no row of a peer's subscribers or
    /// queryables.
    #[cfg(feature = "liveliness-token")]
    #[inline(always)]
    pub fn of_token(self) -> bool {
        use wz_codecs::declare::DeclareViewVariant as V;
        matches!(
            self.declare.body,
            V::CodecZenohDeclToken(_) | V::CodecZenohUndeclToken(_)
        )
    }

    /// The token it says is alive, by the id a table holds it under
    /// ([`crate::wire_id::sender_entity_id`]); `None` for a retraction of one and every other
    /// declaration.
    #[cfg(feature = "liveliness-get")]
    #[inline(always)]
    pub fn alive_token(self) -> Option<u64> {
        use wz_codecs::declare::DeclareViewVariant as V;
        match &self.declare.body {
            V::CodecZenohDeclToken(token) => {
                Some(crate::wire_id::sender_entity_id(self.sender(), token.id))
            }
            _ => None,
        }
    }

    /// The record it is, for a reader of every kind.
    #[inline(always)]
    pub fn record(self) -> &'r InPlaceRecord<'a, 'f> {
        self.record
    }
}

/// The host's ingress answer for one record of a walk, its facts read (`facts`) only for a host
/// that judges ([`EventSink::judges`]): the one question every record a walk reads is asked
/// before it is handed ([`report_lent_record`], the one place a walk hands a record).
#[cfg(all(
    feature = "alloc",
    feature = "codec-frame",
    any(feature = "session-unicast", wz_group_frames)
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

/// A record of a link that stands behind a Request its host keeps ([`EventSink::keep_in_line`]): its
/// bytes as its frame held them, and what the frame said of it, which it is handed with in its turn.
#[derive(Clone, Copy, Debug)]
pub struct LineRecord<'a> {
    /// The record's bytes, whole.
    pub wire: &'a [u8],
    /// The sequence number of its frame.
    pub sn: u64,
    /// Whether it came on the reliable channel.
    pub reliable: bool,
    /// The priority of its frame.
    pub priority: crate::qos::Priority,
}

impl LineRecord<'_> {
    /// The number the record, a Declare, declares a key under (`true`) or takes one back of; `None` for
    /// every other record ([`LentDeclare::numbered_key`]).
    #[cfg(feature = "codec-declare")]
    #[cold]
    #[inline(never)]
    pub fn numbered_key(&self) -> Option<(crate::wire_id::ExprId, bool)> {
        use wz_codecs::wire_const::{D_MID_KEXPR, D_MID_UNDECL_KEXPR};
        if !crate::network_message::declares(self.wire) {
            return None;
        }
        let mut body = crate::network_message::declared_body(self.wire)?;
        let declares = match body.peek_u8().ok()? & 0x1F {
            D_MID_KEXPR => true,
            D_MID_UNDECL_KEXPR => false,
            _ => return None,
        };
        body.advance(1).ok()?;
        let id = body.read_vle_u64().ok()?;
        Some((crate::wire_id::ExprId::try_from(id).ok()?, declares))
    }
}

/// What a host answers of one record before it is handed (`EventSink::admit`).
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

/// The record a walk LENT ([`crate::network_message::try_for_each_record`]) carries, handed with
/// `head`, its frame's: the one place a lent record becomes its [`InPlaceRecord`].
///
/// A record the walk read and judged and no consumer reads further
/// ([`WalkedRecord::Skipped`](crate::network_message::WalkedRecord::Skipped)) is none. An OWNED
/// record is the caller's (it builds the outcome that reports it), so it is none here too.
#[cfg(all(
    feature = "codec-frame",
    any(feature = "session-unicast", wz_group_frames)
))]
// Its arguments are read by the arm of a kind the build reads; a slot build that reads none has no arm.
#[allow(unused_variables)]
// Inlined at each walk, so a link's walk hands its record on in one body as before.
#[inline(always)]
pub(crate) fn lent_in_place<'r, 'f>(
    one: crate::network_message::WalkedRecord<'r, 'f>,
    head: RecordHead<'f>,
) -> Option<InPlaceRecord<'r, 'f>> {
    use crate::network_message::WalkedRecord;
    match one {
        // The view the walk read is the record the sink is lent, whatever its kind.
        #[cfg(any(
            all(feature = "codec-push", feature = "rx-push"),
            feature = "codec-request",
            all(feature = "codec-response", feature = "rx-response"),
            feature = "rx-control",
            all(feature = "codec-response-final", feature = "rx-response")
        ))]
        WalkedRecord::Lent(view) => Some(InPlaceRecord::with_head(view, head)),
        // Read and judged, and nothing reads it further: no event, and the walk
        // counts it as a record dispatched.
        WalkedRecord::Skipped => None,
    }
}

/// Whether `sink` takes `one`, a record of a frame the walk steps over as one that came late: the
/// declaration of a key under a number it holds none by ([`EventSink::takes_late_key`]).
#[cfg(all(
    feature = "codec-frame",
    feature = "session-unicast",
    feature = "storage-profile",
    feature = "codec-declare"
))]
#[inline(always)]
fn takes_late<'f, F: EventSink + ?Sized>(
    one: crate::network_message::WalkedRecord<'_, 'f>,
    place: &RecordPlace<'f, 'f>,
    sink: &mut F,
) -> bool {
    if !matches!(place.to, ReadTo::LateKeys) {
        return false;
    }
    let record = lent_in_place(one, place.head);
    let declare = record.as_ref().and_then(InPlaceRecord::lent_declare);
    matches!(declare.and_then(LentDeclare::numbered_key), Some((id, true)) if sink.takes_late_key(id))
}

/// Show `one`, a record the walk passes over, to the look the walk was made for
/// ([`LentWalk::shown_to`]), where it was made for one. Whether the walk ends behind it.
#[cfg(any(
    all(
        feature = "codec-frame",
        feature = "session-multicast",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile",
        any(
            all(feature = "session-slot", not(feature = "alloc")),
            feature = "alloc"
        )
    ),
    all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile"
    )
))]
// One body for every kind's read and every consumer, where a walk of the build is shown to a look.
#[cfg_attr(wz_group_frames, cold, inline(never))]
#[cfg_attr(not(wz_group_frames), inline(always))]
fn pass_over<'f>(
    one: crate::network_message::WalkedRecord<'_, 'f>,
    place: &RecordPlace<'f, 'f>,
) -> bool {
    match place.to {
        #[cfg(wz_group_frames)]
        ReadTo::Look(look) => lent_in_place(one, place.head).is_some_and(|record| !look(&record)),
        _ => {
            let _ = one;
            false
        }
    }
}

/// The consumer of a walk of a payload lent where it lies ([`walk_lent_into`]): each record
/// handed to the walk's sink with what the carrying frame says of it, and the sink asked whether it
/// takes another before the next is read, and what it knows of a Push by its bytes (`K`).
#[cfg(any(
    all(
        feature = "codec-frame",
        feature = "session-multicast",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile",
        any(
            all(feature = "session-slot", not(feature = "alloc")),
            feature = "alloc"
        )
    ),
    all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile"
    )
))]
struct LentRecords<'w, 'f, F: ?Sized, K> {
    on_event: &'w mut F,
    place: &'w RecordPlace<'f, 'f>,
    may_stop: bool,
    /// Whether the walk lends its records ([`LentWalk::lends`]).
    lends: bool,
    /// Whether the link ends with a record that does not decode ([`LentWalk::ends_link`]).
    #[cfg(wz_tells_undecoded)]
    ends_link: bool,
    /// Whether a record is asked of something the sink's lock guards before it is handed: an
    /// ingress ([`LentWalk::admit`]) or the sending member's aliases.
    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    reaches: bool,
    /// Whether the sink may hand a record itself ([`LentWalk::lends_repeats`]).
    asks: bool,
    /// Whether a record was handed, or left.
    dispatched: bool,
    /// Whether the records handed so far have been ended ([`EventSink::end_records`]): behind a
    /// Request, until another record is taken.
    ended: bool,
    /// Whether the frame carried an extension chain ([`LentWalk::has_ext`]), which one that held no
    /// record is told with.
    #[cfg(feature = "alloc")]
    has_ext: bool,
    knows: K,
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
            feature = "alloc"
        )
    ),
    all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile"
    )
))]
impl<'f, F: EventSink + ?Sized, K: Knows<F>> crate::network_message::EachRecord<'f>
    for LentRecords<'_, 'f, F, K>
{
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-request",
        feature = "rx-request",
        feature = "session-unicast",
        feature = "storage-profile"
    ))]
    fn kept_key(&self) -> Option<&'f str> {
        if !self.on_event.keeps_requests() {
            debug_assert!(
                !matches!(self.place.to, ReadTo::Kept(_)),
                "a host that keeps no Request is lent a kept one"
            );
            return None;
        }
        match self.place.to {
            ReadTo::Kept(key) => Some(key),
            _ => None,
        }
    }

    #[inline(always)]
    fn take_record(
        &mut self,
        one: crate::network_message::WalkedRecord<'_, 'f>,
    ) -> Result<(), crate::parse_error::InboundParseError> {
        // A walk that lends nothing has read the record to step over it, but for a key that came late.
        let lends = self.lends;
        if !lends {
            #[cfg(all(
                feature = "codec-frame",
                feature = "session-unicast",
                feature = "storage-profile",
                feature = "codec-declare"
            ))]
            let taken = takes_late(one, self.place, &mut *self.on_event);
            #[cfg(not(all(
                feature = "codec-frame",
                feature = "session-unicast",
                feature = "storage-profile",
                feature = "codec-declare"
            )))]
            let taken = false;
            if !taken {
                self.may_stop |= pass_over(one, self.place);
                return Ok(());
            }
        }
        // One place makes the record and hands it on, whichever column it goes on with. A record
        // left is handed once its read has returned (`Self::asked_read`).
        #[cfg(not(wz_requests_stay))]
        let place = *self.place;
        #[cfg(wz_requests_stay)]
        let place = RecordPlace {
            head: RecordHead {
                comes_again: self.may_stop,
                ..self.place.head
            },
            ..*self.place
        };
        hand_lent_record(one, place, &mut *self.on_event, true);
        // The frame a late key came in is one of no records.
        self.dispatched |= lends;
        // What the member's row keeps is asked of the next record before it is handed.
        #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
        if self.reaches && lends {
            self.on_event.hold();
        }
        Ok(())
    }

    #[cfg(all(
        feature = "codec-frame",
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[inline(always)]
    fn sender(&self) -> Option<u64> {
        Some(self.place.head.sender)
    }

    // A walk that lends nothing steps over a frame its session dropped whole, and tells nothing.
    #[cfg(wz_tells_undecoded)]
    #[cold]
    #[inline(never)]
    fn leave_undecoded(&mut self, undecoded: crate::dropped::Undecoded) {
        let ends_link = undecoded.broken && self.ends_link;
        if self.lends && !(ends_link && undecoded.names_a_kind()) {
            self.on_event
                .event(IterationEvent::Undecoded(crate::dropped::Undecoded {
                    ends_link,
                    ..undecoded
                }));
        }
    }

    // Asked with nothing of the record read, so one left is neither counted nor handed, and is read
    // whole by a later walk. A host with no room for another ends the walk before it, as one that
    // leaves a Request does before that, but for the ends a host whose read is over takes still
    // (`takes_next`), and a frame's last record asks it nothing. What is left of the
    // frame is the most a Request's bytes can be.
    fn takes(&mut self, ahead: &[u8], follows: bool, request: bool) -> bool {
        // One that lends none stops behind the last a look asked for (`pass_over`).
        if !self.lends {
            return !(follows && self.may_stop);
        }
        if self.may_stop
            && (!takes_next(&mut *self.on_event, || {
                crate::network_message::ends_an_ask(ahead)
            }) || (request && self.on_event.leaves_request(ahead.len())))
        {
            self.dispatched = true;
            return false;
        }
        if follows {
            self.on_event.goes_on(None);
        }
        self.ended = false;
        true
    }

    // Asked with nothing of the record read, as of a Request (`Self::takes`); what is left of the frame
    // is the most the record's bytes can be.
    #[inline(always)]
    fn leaves_answer(&mut self, ahead: &[u8]) -> bool {
        #[cfg(wz_hears_parts)]
        if let (false, ReadTo::Answer(first)) = (self.lends, self.place.to) {
            core::hint::cold_path();
            first.set(crate::network_message::answered_by(ahead).map(|(answered, _)| answered));
            return first.get().is_some();
        }
        let leaves = self.lends && self.may_stop && self.on_event.leaves_answer(ahead, ahead.len());
        self.dispatched |= leaves;
        leaves
    }

    // Of a walk that lends its records alone: one of a frame its session dropped keeps none.
    #[inline(always)]
    fn stands_behind(&mut self) -> bool {
        self.lends && self.on_event.stands_behind()
    }

    #[inline(always)]
    fn step_over(&mut self, over: bool) {
        self.lends = !over;
    }

    // Out of line: the record lies in this frame, under none of the callbacks of those handed.
    #[cold]
    #[inline(never)]
    fn keep_in_line(&mut self, wire: &[u8]) -> crate::network_message::InLine {
        // A record all the same, kept, left or handed behind this.
        self.dispatched = true;
        let place = self.place;
        let record = LineRecord {
            wire,
            sn: place.head.sn,
            reliable: place.head.reliable,
            priority: place.head.priority,
        };
        self.on_event.keep_in_line(record, self.may_stop)
    }

    // A record all the same: the frame that brought it is none of no records.
    #[cfg(feature = "rx-control")]
    #[inline(always)]
    fn passes_interest(&mut self) -> bool {
        let passes = self.lends && self.on_event.passes_interests();
        self.dispatched |= passes;
        passes
    }

    #[cfg(wz_requests_stay)]
    fn stays(&mut self) -> bool {
        self.lends && self.may_stop && self.on_event.leaves_request(0)
    }

    // No record of the frame is read between one left and its hand, so the aliases and the
    // declarations it is dispatched against are those it was sent under. One left is handed
    // whatever its read came to, for the place holds nothing past this but what waits: a record of a
    // datagram the link keeps where it lies, which the walks that may stop read, in no frame lent as
    // shareable storage, which is the walk's.
    #[inline(always)]
    fn asked_read(&mut self, read: bool, request: bool) -> bool {
        if !self.lends {
            return false;
        }
        #[cfg(wz_asked_requests)]
        let left = {
            let stays = self.may_stop && read;
            #[cfg(feature = "rx-shared-bytes")]
            let stays = stays && self.place.head.frame.is_none();
            let (asked, left) = self.on_event.ask_place().map_or((false, false), |place| {
                (place.holds(), place.holds() && stays && place.waits)
            });
            if asked && !left {
                self.on_event.hand_asked();
                // As after a record (`Self::take_record`).
                #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
                if self.reaches {
                    self.on_event.hold();
                }
            }
            left
        };
        #[cfg(not(wz_asked_requests))]
        let left = {
            let _ = read;
            false
        };
        if request {
            self.on_event.end_records();
            self.ended = true;
        }
        left
    }

    fn take_known(&mut self, rest: &[u8]) -> usize {
        if !self.asks {
            return 0;
        }
        let place = self.place;
        let known = self.knows.take(
            &mut *self.on_event,
            rest,
            place.unit_frame(),
            place.head.reliable,
            place.head.priority,
        );
        self.dispatched |= known != 0;
        known
    }

    fn asks_known(&mut self) -> bool {
        self.asks && K::asks(&mut *self.on_event)
    }

    fn read_alone(&mut self, wire: &[u8]) {
        let place = self.place;
        K::read_alone(
            &mut *self.on_event,
            wire,
            place.head.reliable,
            place.head.priority,
        );
    }
}

/// What a walk asks its host of the Pushes the host may know by their bytes
/// ([`walk_lent_into`]): the questions of a [`RepeatSink`], or none, answered the same for every
/// host, which the one walk is compiled without.
#[cfg(any(
    all(
        feature = "codec-frame",
        feature = "session-multicast",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile",
        any(
            all(feature = "session-slot", not(feature = "alloc")),
            feature = "alloc"
        )
    ),
    all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile"
    )
))]
trait Knows<F: ?Sized> {
    /// [`RepeatSink::take_repeats`].
    fn take(
        &mut self,
        host: &mut F,
        rest: &[u8],
        frame: crate::link::UnitFrame<'_>,
        reliable: bool,
        priority: crate::qos::Priority,
    ) -> usize;

    /// [`RepeatSink::asks_repeats`].
    fn asks(host: &mut F) -> bool;

    /// [`RepeatSink::read_alone`].
    fn read_alone(host: &mut F, wire: &[u8], reliable: bool, priority: crate::qos::Priority);
}

/// A host that knows no record by its bytes ([`walk_lent_payload`]).
#[cfg(any(
    all(
        feature = "codec-frame",
        feature = "session-multicast",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile",
        any(
            all(feature = "session-slot", not(feature = "alloc")),
            feature = "alloc"
        )
    ),
    all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile"
    )
))]
struct KnowsNone;

#[cfg(any(
    all(
        feature = "codec-frame",
        feature = "session-multicast",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile",
        any(
            all(feature = "session-slot", not(feature = "alloc")),
            feature = "alloc"
        )
    ),
    all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile"
    )
))]
impl<F: ?Sized> Knows<F> for KnowsNone {
    fn take(
        &mut self,
        _: &mut F,
        _: &[u8],
        _: crate::link::UnitFrame<'_>,
        _: bool,
        _: crate::qos::Priority,
    ) -> usize {
        0
    }

    fn asks(_: &mut F) -> bool {
        false
    }

    fn read_alone(_: &mut F, _: &[u8], _: bool, _: crate::qos::Priority) {}
}

/// A host that knows some ([`walk_lent_repeats`]).
#[cfg(any(
    all(
        feature = "codec-frame",
        feature = "session-multicast",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile",
        any(
            all(feature = "session-slot", not(feature = "alloc")),
            feature = "alloc"
        )
    ),
    all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile"
    )
))]
struct KnowsRepeats {
    /// What the host answered of the walk's first record before the walk was made
    /// ([`LentWalk::take_front`]), until the walk asks it.
    front: Option<usize>,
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
            feature = "alloc"
        )
    ),
    all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile"
    )
))]
impl<F: RepeatSink> Knows<F> for KnowsRepeats {
    fn take(
        &mut self,
        host: &mut F,
        rest: &[u8],
        frame: crate::link::UnitFrame<'_>,
        reliable: bool,
        priority: crate::qos::Priority,
    ) -> usize {
        match self.front.take() {
            Some(known) => known,
            None => host.take_repeats(rest, frame, reliable, priority),
        }
    }

    fn asks(host: &mut F) -> bool {
        host.asks_repeats()
    }

    fn read_alone(host: &mut F, wire: &[u8], reliable: bool, priority: crate::qos::Priority) {
        host.read_alone(wire, reliable, priority);
    }
}

/// Walk a data payload's records where they lie, handing each to `on_event` as
/// [`report_lent_record`] does, before the next is decoded: what a `Frame`'s payload
/// and a reassembled chain are read through on a profile that lends every record
/// (every one). A
/// payload with no record is reported as one empty frame
/// ([`DriverLoopOutcome::EmptyFrame`]), as the unicast walk reports it.
///
/// With `may_stop`, the walk ends before a record once `on_event` takes no other
/// ([`EventSink::takes_another`]), asked of each record that follows one it was handed, as the
/// unicast walk of a datagram its link keeps asks: answered with how far into `payload` it read
/// and whether it stopped so, with records still unread, which a later walk reads from there.
///
/// An error from a record ends the walk after the records before it were handed over.
/// The walk takes no session and holds one record at a time, so it allocates nothing
/// whatever the peer put in the payload.
///
/// A link's walk where the build lends every record, the multicast receive path of a build with
/// no allocator, and that of a heap build whose every
/// record is lent and that reads a unicast frame where it lies, whose readers
/// this walk shares; any other heap build decodes a batch owned (`multicast_rx`). A build with the
/// counters of `transport-stats` lends here only the datagrams its transport keeps, and hands
/// `counted` each record it lends, as the unicast walk does.
///
/// `walk` names the payload and what the carrying frame says of its records; its `member` is the
/// column of the member that sent the payload, its declarations where the dispatcher keeps its
/// members apart: each Declare is scoped by the member and every record goes under the member's
/// tag (`report_lent_record`). `None` (a link's records) hands each record on as it is.
///
/// Built where a link's walk lends every record or the group's receive (`multicast_rx`) is; its
/// caller is [`EventSink::walk_lent`], which both reach it through. A host that knows records by
/// their bytes is walked into by [`walk_lent_repeats`].
#[cfg(any(
    all(
        feature = "codec-frame",
        feature = "session-multicast",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile",
        any(
            all(feature = "session-slot", not(feature = "alloc")),
            feature = "alloc"
        )
    ),
    all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile"
    )
))]
pub(crate) fn walk_lent_payload<F: EventSink + ?Sized>(
    walk: &mut LentWalk<'_>,
    on_event: &mut F,
) -> Result<(usize, bool), crate::parse_error::InboundParseError> {
    walk_lent_into(walk, KnowsNone, on_event)
}

/// The one walk of [`walk_lent_payload`] and [`walk_lent_repeats`], which differ in what their
/// host is asked of a Push (`K`).
#[cfg(any(
    all(
        feature = "codec-frame",
        feature = "session-multicast",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile",
        any(
            all(feature = "session-slot", not(feature = "alloc")),
            feature = "alloc"
        )
    ),
    all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile"
    )
))]
#[inline]
fn walk_lent_into<F: EventSink + ?Sized, K: Knows<F>>(
    walk: &mut LentWalk<'_>,
    knows: K,
    on_event: &mut F,
) -> Result<(usize, bool), crate::parse_error::InboundParseError> {
    let asks = walk.lends_repeats();
    // An ingress that keeps every record as it was sent is asked of none.
    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    {
        walk.admit = walk.admit.take().filter(|admit| !admit.keeps_all());
    }
    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    let asks = asks && walk.admit.is_none();
    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    let reaches = walk.reaches();
    #[cfg(all(feature = "transport-stats", feature = "alloc"))]
    let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
    let mut records = LentRecords::<F, K> {
        on_event,
        place: &walk.place,
        may_stop: walk.may_stop,
        lends: walk.lends,
        #[cfg(wz_tells_undecoded)]
        ends_link: walk.ends_link,
        #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
        reaches,
        asks,
        dispatched: false,
        ended: false,
        #[cfg(feature = "alloc")]
        has_ext: walk.has_ext,
        knows,
    };
    #[cfg(all(feature = "transport-stats", feature = "alloc"))]
    let counted: &mut dyn FnMut(&crate::network_message::RecordClass<'_>) =
        match walk.counted.as_deref_mut() {
            Some(counted) => counted,
            None => &mut uncounted,
        };
    let walked = crate::network_message::walk_each_record(
        walk.rules,
        walk.payload,
        &mut records,
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        counted,
        #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
        // Each arm shortens the namespace's lifetime to the borrow's, which no map of the `Option`
        // can.
        match &mut walk.admit {
            Some(admit) => Some(&mut **admit),
            None => None,
        },
    );
    // Read off what the walk carried: the walk and the host lie once under the callbacks.
    let LentRecords {
        on_event,
        place,
        lends,
        dispatched,
        ended,
        #[cfg(feature = "alloc")]
        has_ext,
        ..
    } = records;
    // Nothing was handed, so nothing is owed and no frame is told.
    if !lends {
        core::hint::cold_path();
        return walked;
    }
    // What the host put off for the records it was handed is owed whatever the walk answers.
    if !ended {
        on_event.end_records();
    }
    let walked = walked?;
    if !dispatched {
        tell_empty_frame(
            place,
            #[cfg(feature = "alloc")]
            has_ext,
            on_event,
        );
    }
    Ok(walked)
}

/// A host that knows records by their bytes and hands them itself: what [`walk_lent_repeats`] asks
/// of the host it walks a payload into. One that knows none walks it by
/// [`EventSink::walk_lent`]'s own body, which asks it nothing of this.
#[cfg(any(
    all(
        feature = "codec-frame",
        feature = "session-multicast",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile",
        any(
            all(feature = "session-slot", not(feature = "alloc")),
            feature = "alloc"
        )
    ),
    all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile"
    )
))]
pub trait RepeatSink: EventSink {
    /// Hand the records at the front of `rest`, the records of a frame not read yet, that the host
    /// knows by their bytes: Pushes whose bytes before their payload's length are those of one it
    /// was handed before ([`Self::read_alone`]), each handed as the walk would hand it, its payload
    /// named as its range of `frame` where the records lie in one a sample names. `reliable`
    /// and `priority` are the carrying frame's. A Push asks nothing a host keeps room for, so none of them
    /// is asked [`EventSink::takes_another`]: the walk asks it before the first of them, where one
    /// record was handed before it, and before the record after the last. How many bytes the
    /// records it handed lie in.
    fn take_repeats(
        &mut self,
        rest: &[u8],
        frame: crate::link::UnitFrame<'_>,
        reliable: bool,
        priority: crate::qos::Priority,
    ) -> usize;

    /// Whether the walk reads the next record alone, tells the host where it lay
    /// ([`Self::read_alone`]) and asks it what it knows of the records after it
    /// ([`Self::take_repeats`]); else it reads what is left of the payload through.
    fn asks_repeats(&mut self) -> bool;

    /// The record just handed, read alone ([`Self::asks_repeats`]), is `wire`, of a frame of
    /// `reliable` and `priority`.
    fn read_alone(&mut self, wire: &[u8], reliable: bool, priority: crate::qos::Priority);
}

/// [`EventSink::walk_lent`] into a host that knows records by their bytes ([`RepeatSink`]): the
/// Pushes it knows are handed by it and each other record by the walk, which asks it again of the
/// Pushes after one for as long as the host asks it to. The host is asked only of a link's records
/// that nothing between the walk and the host is asked of, and of nothing where another kind of
/// record lies; the records of any other walk are each read. A Push the host handed is counted as
/// one the walk lent is (`transport-stats`). The host is asked of the first record before the walk
/// is made, and none is made of a payload it handed whole, which most of a link's frames of one Push
/// are, unless its records are counted.
#[cfg(any(
    all(
        feature = "codec-frame",
        feature = "session-multicast",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile",
        any(
            all(feature = "session-slot", not(feature = "alloc")),
            feature = "alloc"
        )
    ),
    all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile"
    )
))]
pub fn walk_lent_repeats<F: RepeatSink>(
    walk: &mut LentWalk<'_>,
    on_event: &mut F,
) -> Result<(usize, bool), crate::parse_error::InboundParseError> {
    let front = walk.take_front(on_event);
    if front == Some(walk.payload.len()) && !walk.counts() {
        on_event.end_records();
        return Ok((walk.payload.len(), false));
    }
    walk_behind_front(walk, front, on_event)
}

/// The walk of [`walk_lent_repeats`] where the host was answered `front` of the first record and
/// records are left to read.
// Out of line: a frame the host hands whole is entered with none of the walk's room.
#[cfg(any(
    all(
        feature = "codec-frame",
        feature = "session-multicast",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile",
        any(
            all(feature = "session-slot", not(feature = "alloc")),
            feature = "alloc"
        )
    ),
    all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile"
    )
))]
#[inline(never)]
fn walk_behind_front<F: RepeatSink>(
    walk: &mut LentWalk<'_>,
    front: Option<usize>,
    on_event: &mut F,
) -> Result<(usize, bool), crate::parse_error::InboundParseError> {
    walk_lent_into(walk, KnowsRepeats { front }, on_event)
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
            feature = "alloc"
        )
    ),
    all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile"
    )
))]
pub struct LentWalk<'a> {
    /// The rules each record's chains are judged by: the link's ([`crate::session_init_params::LinkRxConf`]).
    pub(crate) rules: crate::ext_admit::ChainRules,
    pub(crate) payload: &'a [u8],
    /// What the carrying frame says of each record, and whose it is.
    pub(crate) place: RecordPlace<'a, 'a>,
    pub(crate) may_stop: bool,
    /// Whether the walk lends its records: one that does not reads each only to step over it,
    /// tells nothing and answers how far the records went ([`Self::unlent`]).
    pub(crate) lends: bool,
    /// Whether the link ends with a record that does not decode ([`Self::ending_link`]).
    #[cfg(wz_tells_undecoded)]
    pub(crate) ends_link: bool,
    #[cfg(feature = "alloc")]
    pub(crate) has_ext: bool,
    /// What counts each record lent (`transport-stats`); none for a kept Request, counted when it
    /// was first read ([`Self::kept`]).
    #[cfg(all(feature = "transport-stats", feature = "alloc"))]
    pub(crate) counted: Option<&'a mut dyn FnMut(&crate::network_message::RecordClass<'_>)>,
    /// The session's namespace, asked of each record before it is lent (`routing-namespace`):
    /// none for a walk of a session with no namespace, which keeps every record.
    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    pub(crate) admit: Option<&'a mut dyn crate::lent_ingress::LentIngress>,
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
            feature = "alloc"
        )
    ),
    all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile"
    )
))]
impl<'a> LentWalk<'a> {
    /// The walk of `payload`'s records, judged by `rules`, of a frame of `reliable`, `sn` and
    /// `priority`, stopping before a record the sink takes no further where `may_stop`; handed no
    /// member's column and no namespace.
    pub(crate) fn new(
        rules: crate::ext_admit::ChainRules,
        payload: &'a [u8],
        reliable: bool,
        sn: u64,
        priority: crate::qos::Priority,
        may_stop: bool,
        #[cfg(all(feature = "transport-stats", feature = "alloc"))] counted: &'a mut dyn FnMut(
            &crate::network_message::RecordClass<'_>,
        ),
    ) -> Self {
        Self {
            rules,
            payload,
            place: RecordPlace::of_frame(reliable, sn, priority),
            may_stop,
            lends: true,
            #[cfg(wz_tells_undecoded)]
            ends_link: false,
            #[cfg(feature = "alloc")]
            has_ext: false,
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            counted: Some(counted),
            #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
            admit: None,
        }
    }

    /// The walk of a Request its reader kept to dispatch later, whose bytes are `wire` as the walk
    /// of its frame lent them ([`InPlaceRecord::request_wire`]), named by the literal `key`, on
    /// the `reliable` channel at `priority`: what a store lends a kept Request by, through a
    /// sink's one walk ([`EventSink::walk_lent`]). The key was resolved as the Request
    /// was first read, so no declaration its peer made or let go of since names it another way;
    /// its chains were judged then too, by its session's rules, and are read here by the rules
    /// every session's hold ([`ChainRules::PICO`](crate::ext_admit::ChainRules::PICO)), which
    /// refuse nothing that one admitted. Counted by no one: it was counted when first read. Its
    /// record is handed to the sink's hand of a kept Request ([`EventSink::kept_request`]).
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-request",
        feature = "rx-request",
        feature = "session-unicast",
        feature = "storage-profile"
    ))]
    pub fn kept(
        wire: &'a [u8],
        key: &'a &'a str,
        reliable: bool,
        priority: crate::qos::Priority,
    ) -> Self {
        let mut place = RecordPlace::of_frame(reliable, 0, priority);
        place.to = ReadTo::Kept(key);
        Self {
            rules: crate::ext_admit::ChainRules::PICO,
            payload: wire,
            place,
            may_stop: false,
            lends: true,
            #[cfg(wz_tells_undecoded)]
            ends_link: false,
            #[cfg(feature = "alloc")]
            has_ext: false,
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            counted: None,
            #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
            admit: None,
        }
    }

    /// The walk of a record its host kept behind a Request ([`EventSink::keep_in_line`]), lent as the
    /// walk of its frame would have, judged by `rules`, stopping before it where `may_stop` and the
    /// sink takes it not yet. Counted by no one: it was counted as it was kept.
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "storage-profile"
    ))]
    pub(crate) fn in_line(
        rules: crate::ext_admit::ChainRules,
        record: LineRecord<'a>,
        may_stop: bool,
    ) -> Self {
        Self {
            rules,
            payload: record.wire,
            place: RecordPlace::of_frame(record.reliable, record.sn, record.priority),
            may_stop,
            lends: true,
            // A record that does not decode ends its link as it is read, and is never kept.
            #[cfg(wz_tells_undecoded)]
            ends_link: false,
            #[cfg(feature = "alloc")]
            has_ext: false,
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            counted: None,
            #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
            admit: None,
        }
    }

    /// Whether something counts each record lent.
    fn counts(&self) -> bool {
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        {
            self.counted.is_some()
        }
        #[cfg(not(all(feature = "transport-stats", feature = "alloc")))]
        {
            false
        }
    }

    /// Whether the records are a link's, which a host that knows some of them by their bytes may
    /// hand itself ([`walk_lent_repeats`]) where no ingress is asked of each
    /// (`LentIngress::keeps_all`).
    fn lends_repeats(&self) -> bool {
        #[cfg(all(
            feature = "codec-frame",
            feature = "session-multicast",
            feature = "alloc",
            feature = "codec-declare",
            feature = "codec-join",
            feature = "codec-close",
            feature = "storage-profile"
        ))]
        if self.place.head.sender != 0 {
            return false;
        }
        self.lends
    }

    /// The Pushes at the front of the payload that `host` knows by their bytes, handed by it
    /// ([`RepeatSink::take_repeats`]): how many bytes they lie in, and `None` where the walk asks the
    /// host nothing of its first record: of one that stands behind a Request the host keeps
    /// ([`EventSink::stands_behind`]) it asks whether that is kept too, whoever knows its bytes.
    #[inline]
    fn take_front<F: RepeatSink>(&self, host: &mut F) -> Option<usize> {
        if host.stands_behind() {
            core::hint::cold_path();
            return None;
        }
        #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
        if self.admit.as_ref().is_some_and(|admit| !admit.keeps_all()) {
            return None;
        }
        (self.lends_repeats() && self.at_push()).then(|| {
            let place = &self.place;
            host.take_repeats(
                self.payload,
                place.unit_frame(),
                place.head.reliable,
                place.head.priority,
            )
        })
    }

    /// Whether a Push lies in front of the records left, in a build that reads one.
    fn at_push(&self) -> bool {
        #[cfg(all(feature = "codec-push", feature = "rx-push"))]
        {
            self.payload
                .first()
                .is_some_and(|header| header & 0x1F == wz_codecs::wire_const::N_MID_PUSH)
        }
        #[cfg(not(all(feature = "codec-push", feature = "rx-push")))]
        {
            false
        }
    }

    /// This walk with each record's member alias read in `aliases`, the sending member's table.
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn with_aliases(
        mut self,
        aliases: Option<&'a core::cell::RefCell<hashbrown::HashMap<u64, alloc::string::String>>>,
    ) -> Self {
        self.place.aliases = aliases;
        self
    }

    /// This walk with each record offered to the session's namespace before it is lent.
    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    pub(crate) fn with_admission(
        mut self,
        admit: &'a mut dyn crate::lent_ingress::LentIngress,
    ) -> Self {
        self.admit = Some(admit);
        self
    }

    /// The same walk of a frame that carried an extension chain or not, `has_ext`, which a frame
    /// with no record reports. Only a link's walk is handed the frame's chain (`drive`).
    #[cfg(all(feature = "alloc", feature = "session-unicast"))]
    pub(crate) fn with_ext(mut self, has_ext: bool) -> Self {
        self.has_ext = has_ext;
        self
    }

    /// The same walk of a frame whose link ends with a record that does not decode: that end says
    /// its cause, so the walk tells nothing of the record but where its id names no kind, which the end
    /// does not say. Any other walk's reader goes on past
    /// one, and tells of it.
    #[cfg(all(wz_tells_undecoded, feature = "session-unicast"))]
    pub(crate) fn ending_link(mut self) -> Self {
        self.ends_link = true;
        self
    }

    /// Whether a record is asked of something the sink's lock guards before it is handed: an
    /// ingress or the sending member's aliases.
    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    fn reaches(&self) -> bool {
        #[cfg(all(
            feature = "multicast-declarations",
            feature = "codec-frame",
            feature = "codec-join",
            feature = "codec-close",
            feature = "storage-profile"
        ))]
        let aliased = self.place.aliases.is_some();
        #[cfg(not(all(
            feature = "multicast-declarations",
            feature = "codec-frame",
            feature = "codec-join",
            feature = "codec-close",
            feature = "storage-profile"
        )))]
        let aliased = false;
        self.admit.is_some() || aliased
    }

    /// The same walk reading each record only to step over it: no record is lent, asked of or
    /// counted, no empty frame is told and the host's end of the records is not called, and the
    /// walk answers how far into the payload the records went. Where a receive must know where a
    /// `Frame` it dropped ends in its batch, it is read by the one record reader the records it
    /// lends go through, and no second walk of records is built for it. The host is asked of
    /// each key a frame that came `late` declares, and handed the declaration of one it takes
    /// ([`EventSink::takes_late_key`]).
    #[cfg(all(feature = "session-unicast", feature = "storage-profile"))]
    pub(crate) fn unlent(mut self, late: bool) -> Self {
        self.lends = false;
        if late {
            self.place.to = ReadTo::LateKeys;
        }
        self.may_stop = false;
        self
    }

    /// The same walk showing each record to `look` where it lies, and to no host ([`Self::unlent`]),
    /// until `look` answers `false`: the walk ends behind that record. What a receive asks of records
    /// it hands to nobody, or before it hands them, is asked by the one record reader too.
    #[cfg(wz_group_frames)]
    pub(crate) fn shown_to(mut self, look: &'a &'a Look<'a>) -> Self {
        self.lends = false;
        self.place.to = ReadTo::Look(look);
        self.may_stop = false;
        self
    }

    /// The same walk stepping over its records and handing none ([`Self::unlent`]), up to the first that
    /// answers, which it notes in `first` by the head of it alone: the payload may be cut in it.
    #[cfg(wz_hears_parts)]
    pub(crate) fn up_to_answer(
        mut self,
        first: &'a core::cell::Cell<Option<crate::network_message::Answered>>,
    ) -> Self {
        self.lends = false;
        self.place.to = ReadTo::Answer(first);
        self.may_stop = false;
        self
    }

    /// The same walk, its payload lying in `frame`, which each record is handed with.
    #[cfg(feature = "rx-shared-bytes")]
    pub fn with_frame(mut self, frame: Option<&'a crate::link::RxBytes>) -> Self {
        self.place.head.frame = frame;
        self
    }

    /// The same walk, each record handed under `member`, the tag of the member that sent it.
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn with_member(mut self, member: Option<u64>) -> Self {
        self.place.head.sender = member.unwrap_or(0);
        self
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
        )
    )
))]
pub(crate) struct ChainFace<'a> {
    /// The rules each record of a rejoined message is judged by: the link's, or the group's.
    rules: crate::ext_admit::ChainRules,
    source: Option<crate::session_zid::SessionZid>,
    reports_decode_error: bool,
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    member: Option<u64>,
    #[cfg(all(feature = "transport-stats", feature = "alloc"))]
    count: &'a mut dyn FnMut(&crate::network_message::RecordClass<'_>),
    /// The session's namespace, asked of each record of a rejoined message before it is lent.
    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    admit: Option<&'a mut dyn crate::lent_ingress::LentIngress>,
    /// The sending member's alias table, as a walk's (`LentWalk::with_aliases`).
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    aliases: Option<&'a core::cell::RefCell<hashbrown::HashMap<u64, alloc::string::String>>>,
    /// What the records of the rejoined message are shown to ahead of what they are handed to
    /// (`crate::multicast_rx::show_records`), for what they show of the list of keys the session names
    /// its group's by; and whether they show that the group is to be named every key in full.
    #[cfg(wz_hears_lists)]
    hears: Option<(&'a Look<'a>, &'a core::cell::Cell<bool>)>,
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
        )
    )
))]
impl<'a> ChainFace<'a> {
    /// The member of a group the chain is from; none for a link's.
    pub(crate) fn source(&self) -> Option<crate::session_zid::SessionZid> {
        self.source
    }

    /// The tag that member's records are handed under ([`InPlaceRecord::sender`]), 0 where the build
    /// keeps no members apart.
    #[cfg(all(
        feature = "session-multicast",
        feature = "storage-profile",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close"
    ))]
    pub(crate) fn sender(&self) -> u64 {
        #[cfg(all(feature = "alloc", feature = "codec-declare"))]
        return self.member.unwrap_or(0);
        #[cfg(not(all(feature = "alloc", feature = "codec-declare")))]
        0
    }

    /// The face of a chain from `source` (a group's member, or none for a link's), its records
    /// judged by `rules`, reporting a chain that does not decode or not, counting each record lent
    /// with `count`; handed no member's column and no namespace.
    pub(crate) fn new(
        rules: crate::ext_admit::ChainRules,
        source: Option<crate::session_zid::SessionZid>,
        reports_decode_error: bool,
        #[cfg(all(feature = "transport-stats", feature = "alloc"))] count: &'a mut dyn FnMut(
            &crate::network_message::RecordClass<'_>,
        ),
    ) -> Self {
        Self {
            rules,
            source,
            reports_decode_error,
            #[cfg(all(
                feature = "codec-frame",
                feature = "session-multicast",
                feature = "alloc",
                feature = "codec-declare",
                feature = "codec-join",
                feature = "codec-close",
                feature = "storage-profile"
            ))]
            member: None,
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            count,
            #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
            admit: None,
            #[cfg(all(
                feature = "multicast-declarations",
                feature = "codec-frame",
                feature = "codec-join",
                feature = "codec-close",
                feature = "storage-profile"
            ))]
            aliases: None,
            #[cfg(wz_hears_lists)]
            hears: None,
            _columns: core::marker::PhantomData,
        }
    }

    /// The same face, the records of its rejoined message shown to the first of `hears` ahead of all,
    /// which has the second say whether the group is to be named every key in full.
    #[cfg(wz_hears_lists)]
    pub(crate) fn with_hears(
        self,
        hears: Option<(&'a Look<'a>, &'a core::cell::Cell<bool>)>,
    ) -> Self {
        Self { hears, ..self }
    }

    /// The same face, each record's member alias read in `aliases` (`LentWalk::with_aliases`).
    #[cfg(all(
        feature = "multicast-declarations",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn with_aliases(
        self,
        aliases: Option<&'a core::cell::RefCell<hashbrown::HashMap<u64, alloc::string::String>>>,
    ) -> Self {
        Self { aliases, ..self }
    }

    /// The same face, each record of a rejoined message offered to the session's namespace before
    /// it is lent.
    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    pub(crate) fn with_admission(
        self,
        admit: &'a mut dyn crate::lent_ingress::LentIngress,
    ) -> Self {
        Self {
            admit: Some(admit),
            ..self
        }
    }

    /// The same face, each record handed under `member`, the tag of the member that sent it.
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn with_member(self, member: Option<u64>) -> Self {
        Self { member, ..self }
    }
}

/// Stage one admitted fragment into its chain's slot of `reasm` and, when it completes the chain,
/// walk the message's records into `sink` with what `face` says: the one stage of every face's
/// fragments, a link's and a group member's, whose arms differ only in the gate before it and the
/// columns they fill. The completed message is read in the buffer its fragments were staged into,
/// kept for the walk when the arena can give the buffer away, and borrowed for the call when it
/// cannot;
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
        )
    )
))]
#[cfg_attr(
    all(
        feature = "session-unicast",
        feature = "session-multicast",
        feature = "codec-join",
        feature = "codec-close",
    ),
    inline(never)
)]
#[cfg_attr(
    not(all(
        feature = "session-unicast",
        feature = "session-multicast",
        feature = "codec-join",
        feature = "codec-close",
    )),
    inline(always)
)]
pub(crate) fn rejoin_fragment<const SLOTS: usize, const CAP: usize, S, P, F>(
    reasm: &mut crate::reassembly_dispatch::ReassemblyDispatcher<SLOTS, CAP, S, P>,
    fragment: crate::reassembly_dispatch::Fragment<'_>,
    plan: crate::reassembly_dispatch::IngestPlan,
    sn_mask: crate::sn::Sn,
    now_ms: u64,
    face: ChainFace<'_>,
    sink: &mut F,
) where
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers,
    F: EventSink + ?Sized,
{
    use crate::reassembly_dispatch::ChainBytes;
    let (reliable, sn, priority) = (fragment.reliable, fragment.sn, fragment.priority);
    let source = face.source();
    // Its first fragment has nothing staged to say what it answers yet.
    let comes = (fragment.more != 0)
        .then(|| crate::network_message::answers_in_parts(reasm.staged(&plan)))
        .flatten();
    let overlong = crate::network_message::answers_in_parts(reasm.overrun(&plan, &fragment));
    let mut dropped_by_decode = None;
    let ingested = reasm.ingest_keeping_planned(
        fragment,
        plan,
        sn_mask,
        now_ms,
        |chain: ChainBytes<'_, S::Flag>| {
            dropped_by_decode = walk_rejoined(chain, (reliable, sn, priority), face, &mut *sink);
        },
    );
    if let Some(displaced) = reasm.displaced_by_last_ingest() {
        sink.event(IterationEvent::ReassemblyDropped(
            ReassemblyDropReason::from_displaced(displaced),
        ));
    }
    if let Some(parse_err) = dropped_by_decode {
        sink.event(IterationEvent::Poll(&DriverLoopOutcome::ParseError(
            parse_err,
        )));
    }
    let dropped = ReassemblyDropReason::from_ingest(ingested);
    // A fragment out of its order ends the chain for that, whatever it would have added.
    let told = match dropped {
        None => comes.map(IterationEvent::AnswerComes),
        Some(ReassemblyDropReason::CapacityOverflow) => {
            overlong.map(IterationEvent::AnswerOverlong)
        }
        Some(_) => None,
    };
    if let Some(told) = told {
        if let Some(member) = source {
            sink.event(IterationEvent::MulticastSource(member));
        }
        sink.event(told);
    }
    if let Some(reason) = dropped {
        sink.event(IterationEvent::ReassemblyDropped(reason));
    }
}

/// Walk the records of `chain`, a message rejoined from its fragments, into `sink` with what
/// `face` says, as the records of a `Frame` are walked: the one walk of every face's rejoined
/// messages, whichever stage rejoined them (a Router's chain, `rejoin_fragment`, or a face's own
/// buffer, `crate::face_rejoin`). The message is carried as the fragment that completed it
/// (`carrier`: its reliability, sequence number and priority). A message kept in its buffer
/// (`ChainBytes::Kept`) holds the buffer for the walk, which gives it back to its table as it
/// ends, under the sink's hold. The parse error the message was dropped for, where `face`
/// reports one.
#[cfg(all(
    feature = "reassembly",
    any(
        feature = "session-unicast",
        all(
            feature = "session-multicast",
            feature = "codec-join",
            feature = "codec-close",
        )
    )
))]
#[inline(always)]
pub(crate) fn walk_rejoined<F: EventSink + ?Sized, K: crate::byte_cells::CellFlag>(
    chain: crate::reassembly_dispatch::ChainBytes<'_, K>,
    channel: (bool, u64, crate::qos::Priority),
    face: ChainFace<'_>,
    sink: &mut F,
) -> Option<crate::parse_error::InboundParseError> {
    use crate::reassembly_dispatch::ChainBytes;
    // A chain lent as shared storage is the frame its records lie in, so a keeper of what one
    // carries takes a range of it rather than a copy.
    #[cfg(feature = "rx-shared-bytes")]
    let frame = match &chain {
        ChainBytes::Lent(bytes) => Some(bytes),
        _ => None,
    };
    let dropped_by_decode = walk_rejoined_records(
        chain.as_slice(),
        channel,
        face,
        #[cfg(feature = "rx-shared-bytes")]
        frame,
        sink,
    );
    // The chain's buffer goes back to its stage, which the sink's lock keeps, as it is let go of;
    // a borrowed chain holds none.
    if let ChainBytes::Kept(kept) = chain {
        drop(kept);
    }
    dropped_by_decode
}

/// The records of `bytes`, a rejoined message, walked into `sink`, whose lock is held again after
/// the last ([`walk_rejoined`]).
#[cfg(all(
    feature = "reassembly",
    any(
        feature = "session-unicast",
        all(
            feature = "session-multicast",
            feature = "codec-join",
            feature = "codec-close",
        )
    )
))]
// Out of line where a link and a member both rejoin, so both reach the one body; inlined where
// only one face does.
#[cfg_attr(
    all(
        feature = "session-unicast",
        feature = "session-multicast",
        feature = "codec-join",
        feature = "codec-close",
    ),
    inline(never)
)]
#[cfg_attr(
    not(all(
        feature = "session-unicast",
        feature = "session-multicast",
        feature = "codec-join",
        feature = "codec-close",
    )),
    inline(always)
)]
fn walk_rejoined_records<F: EventSink + ?Sized>(
    bytes: &[u8],
    (reliable, sn, priority): (bool, u64, crate::qos::Priority),
    face: ChainFace<'_>,
    #[cfg(feature = "rx-shared-bytes")] frame: Option<&crate::link::RxBytes>,
    sink: &mut F,
) -> Option<crate::parse_error::InboundParseError> {
    let ChainFace {
        rules,
        source,
        reports_decode_error,
        #[cfg(all(
            feature = "codec-frame",
            feature = "session-multicast",
            feature = "alloc",
            feature = "codec-declare",
            feature = "codec-join",
            feature = "codec-close",
            feature = "storage-profile"
        ))]
        member,
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        count,
        #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
        admit,
        #[cfg(all(
            feature = "multicast-declarations",
            feature = "codec-frame",
            feature = "codec-join",
            feature = "codec-close",
            feature = "storage-profile"
        ))]
        aliases,
        #[cfg(wz_hears_lists)]
        hears,
        ..
    } = face;
    #[cfg(wz_hears_lists)]
    if let Some((look, lacks)) = hears {
        crate::multicast_rx::show_records(rules, bytes, (reliable, sn, priority), look, |walk| {
            // One that does not decode ends the walk that hands them out too, where it is told.
            let _ = sink.walk_lent(walk);
        });
        if lacks.get() {
            sink.event(IterationEvent::MulticastKeysInFull);
        }
    }
    if let Some(sender) = source {
        sink.event(IterationEvent::MulticastSource(sender));
    }
    // A chain the session names no namespace for is admitted by `()`, which keeps every
    // record: the one ingress either walk below is handed.
    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    let mut admit_all = ();
    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    let admit: &mut dyn crate::lent_ingress::LentIngress = match admit {
        Some(admit) => admit,
        None => &mut admit_all,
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
                feature = "alloc"
            )
        ),
        all(
            feature = "codec-frame",
            feature = "session-unicast",
            feature = "storage-profile"
        )
    ))]
    let walked = {
        let walk = LentWalk::new(
            rules,
            bytes,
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
            feature = "codec-join",
            feature = "codec-close",
            feature = "storage-profile"
        ))]
        let walk = walk.with_member(member);
        #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
        let walk = walk.with_admission(admit);
        #[cfg(all(
            feature = "multicast-declarations",
            feature = "codec-frame",
            feature = "codec-join",
            feature = "codec-close",
            feature = "storage-profile"
        ))]
        let walk = walk.with_aliases(aliases);
        #[cfg(feature = "rx-shared-bytes")]
        let walk = walk.with_frame(frame);
        let mut walk = walk;
        sink.walk_lent(&mut walk)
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
                feature = "alloc"
            )
        ),
        all(
            feature = "codec-frame",
            feature = "session-unicast",
            feature = "storage-profile"
        )
    )))]
    let walked = crate::drive::walk_records_in_place(
        rules,
        bytes,
        crate::drive::RecordCarrier::rejoined(reliable, sn, priority),
        #[cfg(feature = "rx-shared-bytes")]
        frame,
        #[cfg(not(feature = "rx-shared-bytes"))]
        crate::link::UnitFrame::default(),
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        count,
        #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
        admit,
        &mut *sink,
    );
    // A rejoined message holds network messages alone, so what its records end ahead of is no
    // message of the batch that follows them, as in a `Frame`, and is read by no one.
    #[cfg(wz_tells_undecoded)]
    if let Ok((read, false)) = &walked {
        if let Some(header) = bytes.get(*read) {
            core::hint::cold_path();
            sink.event(IterationEvent::Undecoded(crate::dropped::Undecoded {
                kind: header & 0x1F,
                bytes: bytes.len().saturating_sub(*read),
                broken: false,
                ends_link: false,
            }));
        }
    }
    sink.hold();
    walked.err().filter(|_| reports_decode_error)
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
pub use crate::multicast_peer_lost::{MulticastPeerLost, MulticastPeerLostReason};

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

// The walk's view of a record is the record the sink is lent: no kind is matched on the way.
#[cfg(all(
    test,
    feature = "session-unicast",
    feature = "codec-push",
    feature = "alloc"
))]
mod record_view_tests {
    use super::*;
    // A Push is lent only by a build that reads one off the wire (`rx-push`), and so are the
    // tests of a lent Push.
    #[cfg(feature = "rx-push")]
    use crate::network_message::PushRead;
    use crate::network_message::WalkedRecord;

    /// A Push the walk lends reaches the sink as the very view the walk read, at its frame's place.
    /// Turned red by a `lent_in_place` whose `WalkedRecord::Lent` arm drops the view or makes the
    /// record of anything but the view the walk read.
    #[cfg(feature = "rx-push")]
    #[test]
    fn a_lent_record_is_the_view_the_walk_read_at_its_frames_place() {
        let push = PushRead::default();
        let record = lent_in_place(
            WalkedRecord::Lent(RecordView::Push(&push)),
            RecordHead::of_frame(true, 9, crate::qos::Priority::DEFAULT),
        )
        .expect("a lent Push is a record of its frame");
        assert!(core::ptr::eq(record.push().expect("the Push"), &push.view));
        assert_eq!((record.reliable(), record.sn()), (true, 9));
        assert_eq!(record.priority(), crate::qos::Priority::DEFAULT);
    }

    /// A lent Push made into its owned message is the Push the frame carried. Turned red by a
    /// `to_message` that answers another kind, or an owned form of anything but the view.
    #[cfg(feature = "rx-push")]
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
            #[cfg(wz_relay_wire)]
            tail: &[],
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

    /// The number a Push carries is read where its frame lies, whatever else its chain holds, and
    /// one of no number reads none. Turned red by a read of another extension's value, and by a
    /// number past `u32` cut to one.
    #[cfg(all(feature = "rx-push", feature = "group-link-once"))]
    #[test]
    fn a_lent_push_tells_the_number_its_session_gave_it() {
        use crate::metadata::PushMetadata;
        let read = |sent: &crate::wire::PushOwned| {
            let wire = sent.encode_to_vec();
            let push = PushRead {
                view: wz_codecs::push::PushView::decode(
                    &mut sce_forge_runtime::codec::SceCursor::new(&wire),
                )
                .expect("the Push decodes where it lies"),
                #[cfg(wz_relay_wire)]
                tail: &[],
            };
            InPlaceRecord::of_frame(
                crate::driver_loop::RecordView::Push(&push),
                true,
                1,
                crate::qos::Priority::DEFAULT,
            )
            .way_number()
        };
        for way_number in [None, Some(0), Some(300), Some(u32::MAX)] {
            for qos in [None, Some(crate::sample::QosLevel::from_raw(0x1a))] {
                let meta = PushMetadata {
                    qos,
                    way_number,
                    ..PushMetadata::default()
                };
                let sent =
                    crate::push_build::build_push_literal_with_meta("demo/ways", b"v", &meta)
                        .expect("a literal put");
                assert_eq!(read(&sent), way_number, "{qos:?}");
            }
        }
        let mut past = crate::push_build::build_push_literal("demo/ways", b"v").expect("a put");
        crate::push_routing_context::set_push_hoplimit(&mut past, 7).expect("room");
        assert_eq!(read(&past), None, "the hop limit is no number");
        crate::held_list::edit_chain(&mut past.extensions, |chain| {
            crate::ext_nodeid::set_z64_ext(
                chain,
                crate::way_number::WAY_NUMBER_EXT_HEADER,
                Some(1 << 32),
            )
        })
        .expect("room");
        assert_eq!(read(&past), None, "no session gives a number past `u32`");
    }

    /// A lent Oam is of its own kind, and made into its owned message it is the Oam its frame
    /// carried, which a heap host reads a mesh's topology off. Turned red by a `kind` arm that
    /// names another kind, or a `to_message` that drops the Oam or projects another kind.
    #[cfg(all(feature = "rx-control", feature = "codec-frame"))]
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

    /// A lent Declare made into its owned message is the declaration its frame carried, which a
    /// host of owned messages is handed. Turned red by a `to_message` that drops a lent control
    /// record or projects another declaration.
    #[cfg(all(
        feature = "rx-control",
        feature = "codec-declare",
        feature = "codec-frame"
    ))]
    #[test]
    fn a_lent_declare_made_whole_is_the_declaration_its_frame_carried() {
        let sent = fx::stamped(fx::declare(fx::decl_subscriber(7, 0, Some("a/b"))));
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
        let told = record
            .lent_declare()
            .expect("a Declare told to be one is lent as one");
        assert!(core::ptr::eq(told.view(), &view), "the view it is");
        assert!(core::ptr::eq(told.record(), &record), "the record it is");
        assert_eq!(told.sender(), record.sender());
        assert!(
            !told.names_own_space(),
            "a key spelt out names no id of the reader's"
        );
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

    /// An undeclaration names an id of the reader's space where the key it carries does, its mapping
    /// bit clear and its id not 0, and in no other case. Turned red by a kind left out of
    /// `names_own_space`, or by a bit or an id not read (`retracts_ours`).
    #[cfg(all(feature = "codec-declare", feature = "rx-control"))]
    #[test]
    fn an_undeclaration_names_our_space_by_the_mapping_bit_of_its_key() {
        use crate::declare_ext_keyexpr::KEYEXPR_EXT_HEADER as KEY;
        use wz_codecs::wire_const as mid;
        for kind in [
            mid::D_MID_UNDECL_SUBSCRIBER,
            mid::D_MID_UNDECL_QUERYABLE,
            mid::D_MID_UNDECL_TOKEN,
        ] {
            for (key, ours) in [
                (&[][..], false),
                (&[KEY, 2, 0x00, 41], true),
                (&[KEY, 4, 0x01, 41, b'/', b'a'], true),
                (&[KEY, 2, 0x02, 41], false),
                (&[KEY, 3, 0x01, 0, b'a'], false),
            ] {
                let chained = if key.is_empty() { 0 } else { 0x80 };
                let mut wire = alloc::vec![mid::N_MID_DECLARE, kind | chained, 7];
                wire.extend_from_slice(key);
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
                let told = record.lent_declare().expect("a Declare");
                assert_eq!(told.names_own_space(), ours, "{wire:?}");
            }
        }
    }

    /// A record's kind is the kind of the view it lends. Turned red by a `kind` arm that names
    /// another kind than its view's.
    #[cfg(feature = "rx-push")]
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
        #[cfg(feature = "codec-declare")]
        assert!(record.lent_declare().is_none(), "a Push is no Declare");
    }

    /// As above, for a Request: a sink keyed by kind hands it to the queryables and not to the
    /// subscribers. Turned red by `kind`'s Request arm naming another kind.
    #[cfg(all(feature = "codec-request", feature = "rx-request"))]
    #[test]
    fn a_requests_kind_is_request() {
        let request = crate::network_message::RequestRead::default();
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
    #[test]
    fn a_skipped_record_is_lent_to_no_sink() {
        let none = lent_in_place(
            WalkedRecord::Skipped,
            RecordHead::of_frame(false, 1, crate::qos::Priority::DEFAULT),
        );
        assert!(none.is_none());
    }
}

/// The records a host knows by their bytes, asked of it between those the walk reads.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-frame",
    feature = "codec-push",
    feature = "pubsub-put",
    feature = "rx-push",
    feature = "session-unicast",
    feature = "storage-profile"
))]
mod repeats_tests {
    use super::{
        walk_lent_repeats, EventSink, InPlaceRecord, IterationEvent, LentWalk, RepeatSink,
    };
    use crate::qos::Priority;
    use alloc::vec::Vec;

    /// A host that knows the records `known` writes, keeps where the first `asks` it is handed
    /// lay, and takes `room` records in all, beside those it keeps behind a Request.
    struct Host {
        known: Vec<u8>,
        asks: usize,
        room: usize,
        handed: usize,
        repeated: usize,
        alone: Vec<Vec<u8>>,
        /// How often it was asked what it knows of the records to come.
        asked: usize,
        /// How often it was asked to hold what the walk reaches.
        held: usize,
        /// How often its records were ended.
        ended: usize,
        /// How many records it keeps behind a Request it holds, `None` for a host that holds none.
        behind: Option<usize>,
        /// Whether the records it is asked of lie in a frame a sample names.
        #[cfg(feature = "rx-shared-bytes")]
        framed: bool,
    }

    impl Host {
        fn new(known: &[u8], asks: usize, room: usize) -> Self {
            Self {
                known: known.to_vec(),
                asks,
                room,
                handed: 0,
                repeated: 0,
                alone: Vec::new(),
                asked: 0,
                held: 0,
                ended: 0,
                behind: None,
                #[cfg(feature = "rx-shared-bytes")]
                framed: false,
            }
        }
    }

    impl EventSink for Host {
        fn event(&mut self, _: IterationEvent<'_, '_>) {}

        fn hold(&mut self) {
            self.held += 1;
        }

        fn record(&mut self, _: InPlaceRecord<'_, '_>) {
            self.handed += 1;
        }

        fn takes_another(&mut self) -> bool {
            self.handed + self.repeated < self.room
        }

        fn stands_behind(&self) -> bool {
            self.behind.is_some()
        }

        fn keep_in_line(
            &mut self,
            _: super::LineRecord<'_>,
            _: bool,
        ) -> crate::network_message::InLine {
            self.behind = self.behind.map(|kept| kept + 1);
            crate::network_message::InLine::Kept
        }

        fn end_records(&mut self) {
            self.ended += 1;
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    impl RepeatSink for Host {
        fn take_repeats(
            &mut self,
            rest: &[u8],
            frame: crate::link::UnitFrame<'_>,
            reliable: bool,
            priority: Priority,
        ) -> usize {
            assert_eq!((reliable, priority), (true, Priority::DataHigh));
            #[cfg(feature = "rx-shared-bytes")]
            assert_eq!(frame.is_some(), self.framed, "told the frame the walk was");
            #[cfg(not(feature = "rx-shared-bytes"))]
            let _ = frame;
            self.asked += 1;
            let mut read = 0;
            while rest[read..].starts_with(&self.known) {
                read += self.known.len();
                self.repeated += 1;
            }
            read
        }

        fn asks_repeats(&mut self) -> bool {
            self.alone.len() < self.asks
        }

        fn read_alone(&mut self, wire: &[u8], reliable: bool, priority: Priority) {
            assert_eq!((reliable, priority), (true, Priority::DataHigh));
            self.alone.push(wire.to_vec());
        }
    }

    /// A Push on `key`, as a peer writes it.
    fn push(key: &str) -> Vec<u8> {
        crate::push_build::build_push_literal(key, b"v")
            .expect("builds")
            .try_as_borrowed()
            .expect("a view")
            .encode_to_vec()
    }

    /// `payload` walked into a host that knows `known`, asks of `asks` records and takes `room`:
    /// the walk's answer and the host.
    fn walked(
        payload: &[u8],
        known: &[u8],
        asks: usize,
        room: usize,
        may_stop: bool,
    ) -> ((usize, bool), Host) {
        let mut host = Host::new(known, asks, room);
        #[cfg(feature = "transport-stats")]
        let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
        let mut walk = LentWalk::new(
            crate::ext_admit::ChainRules::BUILD,
            payload,
            true,
            1,
            Priority::DataHigh,
            may_stop,
            #[cfg(feature = "transport-stats")]
            &mut uncounted,
        );
        let answer = walk_lent_repeats(&mut walk, &mut host).expect("the payload walks");
        (answer, host)
    }

    /// The records a host knows are handed by it and the others by the walk, which reads one alone
    /// and asks again for as long as the host asks it to, and reads the rest through once it does
    /// not; the walk ends at the next transport message either way. Red on a walk that asks once
    /// a frame, that reads a record the host handed, or that names the host another's bytes.
    #[test]
    fn a_host_is_handed_the_records_it_does_not_know() {
        let (known, other) = (push("demo/known"), push("demo/other"));
        let records = [&other, &known, &known, &other, &known].map(Vec::as_slice);
        let mut payload = records.concat();
        let read = payload.len();
        let (answer, host) = walked(&payload, &known, 8, usize::MAX, false);
        assert_eq!(answer, (read, false));
        assert_eq!((host.handed, host.repeated), (2, 3));
        assert_eq!(host.alone, [other.clone(), other.clone()]);

        payload.push(wz_codecs::wire_const::T_MID_KEEP_ALIVE);
        let (answer, host) = walked(&payload, &known, 8, usize::MAX, false);
        assert_eq!(answer, (read, false), "up to the KeepAlive");
        assert_eq!((host.handed, host.repeated), (2, 3));

        let (answer, host) = walked(&payload, &known, 1, usize::MAX, false);
        assert_eq!(answer, (read, false));
        assert_eq!(
            (host.handed, host.repeated),
            (3, 2),
            "asked after the one it asked to be read alone, then read through"
        );
        let (answer, host) = walked(&payload, &known, 0, usize::MAX, false);
        assert_eq!(answer, (read, false));
        assert_eq!(
            (host.handed, host.repeated),
            (5, 0),
            "CONTROL: a host that asks of none is handed each after the first it does not know"
        );
        assert!(host.alone.is_empty());
    }

    /// The host is asked of a payload's first Push once, before the walk, whatever it answers: a
    /// payload it hands whole ends there, its records ended once, whether or not it takes another;
    /// what it leaves is walked as records that follow. Red on a walk that asks it of the first
    /// record again, that ends the records of a payload handed whole not at all or twice, or that
    /// takes a record behind a repeat for a payload's first.
    #[test]
    fn a_host_is_asked_of_the_first_push_before_the_walk() {
        let (known, other) = (push("demo/known"), push("demo/other"));
        for may_stop in [false, true] {
            let (answer, host) = walked(&known.repeat(3), &known, 8, 1, may_stop);
            assert_eq!(answer, (3 * known.len(), false), "handed whole");
            assert_eq!((host.handed, host.repeated), (0, 3));
            assert_eq!((host.asked, host.ended), (1, 1));
        }
        let behind = [known.as_slice(), &known, &other].concat();
        let (answer, host) = walked(&behind, &known, 8, 2, true);
        assert_eq!(
            answer,
            (2 * known.len(), true),
            "room for the repeats alone"
        );
        assert_eq!((host.handed, host.asked, host.ended), (0, 1, 1));
        let (answer, host) = walked(&behind, &known, 8, 3, true);
        assert_eq!(answer, (behind.len(), false));
        assert_eq!((host.handed, host.asked, host.ended), (1, 1, 1));
        let (answer, host) = walked(&other, &known, 8, 1, true);
        assert_eq!(answer, (other.len(), false));
        assert_eq!((host.handed, host.asked, host.ended), (1, 1, 1));
    }

    /// A host that keeps a Request is asked of no Push behind it by its bytes, and is given each to keep
    /// with the rest. The CONTROL is a host that keeps none, which hands them itself. Turned red by a walk
    /// that asks first what the host knows (`LentWalk::take_front`): the values of a key read before go
    /// past the Request, and past those kept.
    #[test]
    fn a_push_known_by_its_bytes_is_kept_behind_a_request_as_any_is() {
        let (known, other) = (push("demo/known"), push("demo/other"));
        let payload = [known.as_slice(), &other, &known].concat();
        for (behind, came) in [(None, (1, 2, None)), (Some(0), (0, 0, Some(3)))] {
            let mut host = Host::new(&known, 8, usize::MAX);
            host.behind = behind;
            #[cfg(feature = "transport-stats")]
            let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
            let mut walk = LentWalk::new(
                crate::ext_admit::ChainRules::BUILD,
                &payload,
                true,
                1,
                Priority::DataHigh,
                true,
                #[cfg(feature = "transport-stats")]
                &mut uncounted,
            );
            let answer = walk_lent_repeats(&mut walk, &mut host).expect("the payload walks");
            assert_eq!(answer, (payload.len(), false));
            assert_eq!((host.handed, host.repeated, host.behind), came);
        }
    }

    /// A Push the host hands itself is counted as one the walk lends is, by the class of its own body and
    /// in the order of the frame, whether the host handed the whole of the payload or some of it.
    /// CONTROL: the same payload walked into a host that knows none. Turned red by a payload handed
    /// whole that no walk is made of, and by a Push handed that is counted by none or twice.
    #[cfg(feature = "transport-stats")]
    #[test]
    fn a_push_the_host_hands_is_counted_as_one_the_walk_lends() {
        let counts = |payload: &[u8], known: &[u8]| {
            let mut host = Host::new(known, 8, usize::MAX);
            let mut told = Vec::new();
            let mut counted = |class: &crate::network_message::RecordClass<'_>| {
                told.push(alloc::format!("{class:?}"));
            };
            let mut walk = LentWalk::new(
                crate::ext_admit::ChainRules::BUILD,
                payload,
                true,
                1,
                Priority::DataHigh,
                false,
                &mut counted,
            );
            let answer = walk_lent_repeats(&mut walk, &mut host).expect("the payload walks");
            assert_eq!(answer, (payload.len(), false));
            (told, host.handed, host.repeated)
        };
        let (known, other) = (push("demo/known"), push("demo/longer/other"));
        for (payload, repeated) in [
            (known.repeat(3), 3),
            ([known.as_slice(), &known, &other, &known].concat(), 3),
            ([other.as_slice(), &known, &other].concat(), 1),
        ] {
            let (each, handed, none) = counts(&payload, b"no record begins so");
            assert_eq!(none, 0, "CONTROL: each lent by the walk");
            assert_eq!(each.len(), handed);
            let (told, lent, by_host) = counts(&payload, &known);
            assert_eq!((lent, by_host), (handed - repeated, repeated));
            assert_eq!(told, each);
        }
    }

    /// The host is told the frame its Pushes lie in, asked of the first record or of one after
    /// another, so that it names each payload as its range of it (`Host::take_repeats` asserts it).
    /// Turned red by a walk that asks its host with no frame.
    #[cfg(feature = "rx-shared-bytes")]
    #[test]
    fn a_host_is_told_the_frame_its_pushes_lie_in() {
        let (known, other) = (push("demo/known"), push("demo/other"));
        let payload = [known.as_slice(), &other, &known].concat();
        let frame = crate::link::RxBytes::lend(payload);
        let mut host = Host::new(&known, 8, usize::MAX);
        host.framed = true;
        #[cfg(feature = "transport-stats")]
        let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
        let mut walk = LentWalk::new(
            crate::ext_admit::ChainRules::BUILD,
            frame.as_slice(),
            true,
            1,
            Priority::DataHigh,
            false,
            #[cfg(feature = "transport-stats")]
            &mut uncounted,
        )
        .with_frame(Some(&frame));
        walk_lent_repeats(&mut walk, &mut host).expect("the payload walks");
        assert_eq!((host.handed, host.repeated, host.asked), (1, 2, 2));
    }

    /// A Request behind repeats is read by the walk that handed them: the host is handed it after
    /// them, asked of the repeats once, and its records are ended once behind it. Red on a walk that
    /// takes the repeats for the whole of the payload, whose Request nobody would lend.
    #[cfg(all(feature = "codec-request", feature = "rx-request"))]
    #[test]
    fn a_request_behind_repeats_is_read_by_their_walk() {
        let known = push("demo/known");
        let mut payload = known.repeat(2);
        payload.extend_from_slice(&crate::request_build::laid_out::literal(3, "q/1"));
        let (answer, host) = walked(&payload, &known, 8, usize::MAX, false);
        assert_eq!(answer, (payload.len(), false));
        assert_eq!((host.repeated, host.handed), (2, 1));
        assert_eq!((host.asked, host.ended), (1, 1));
    }

    /// A walk that asks another of each record before it is handed, as a session's namespace does,
    /// hands its host no repeat, so none goes past what is asked; one whose every record is kept
    /// as it was sent (`LentIngress::keeps_all`), as a session that names no namespace keeps it,
    /// hands them as a walk that asks nothing does. Turned red by a walk that hands the repeats
    /// of either whatever is asked of a record, or of neither, and by one that asks the next record
    /// of an ingress with what the ingress reads let go of (`LentRecords::reaches` not set).
    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    #[test]
    fn a_walk_asked_of_each_record_hands_no_repeat() {
        struct EachAsked(usize);
        impl crate::lent_ingress::LentIngress for EachAsked {
            fn push(&mut self, _: &mut wz_codecs::wireexpr::WireexprView<'_>) -> bool {
                self.0 += 1;
                true
            }
        }
        fn counts(
            payload: &[u8],
            known: &[u8],
            admit: &mut dyn crate::lent_ingress::LentIngress,
        ) -> (usize, usize, usize) {
            let mut host = Host::new(known, 8, usize::MAX);
            #[cfg(feature = "transport-stats")]
            let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
            let mut walk = LentWalk::new(
                crate::ext_admit::ChainRules::BUILD,
                payload,
                true,
                1,
                Priority::DataHigh,
                false,
                #[cfg(feature = "transport-stats")]
                &mut uncounted,
            )
            .with_admission(admit);
            walk_lent_repeats(&mut walk, &mut host).expect("the payload walks");
            (host.handed, host.repeated, host.held)
        }
        let known = push("demo/known");
        let payload = [known.as_slice(); 3].concat();
        let mut each = EachAsked(0);
        assert_eq!(
            counts(&payload, &known, &mut each),
            (3, 0, 3),
            "held again after each record, for the next to be asked of"
        );
        assert_eq!(each.0, 3, "each record was asked of");
        assert_eq!(counts(&payload, &known, &mut ()), (0, 3, 0));
    }

    /// The records a walk handed, and each message it told of as unread, with how many were handed
    /// before it.
    #[cfg(any(
        feature = "log",
        feature = "received-loss-count",
        feature = "transport-stats"
    ))]
    struct Told(usize, Vec<(usize, crate::dropped::Undecoded)>);

    #[cfg(any(
        feature = "log",
        feature = "received-loss-count",
        feature = "transport-stats"
    ))]
    impl EventSink for Told {
        fn event(&mut self, event: IterationEvent<'_, '_>) {
            let undecoded = event.undecoded().expect("the walk tells of nothing else");
            self.1.push((self.0, undecoded));
        }

        fn record(&mut self, _: InPlaceRecord<'_, '_>) {
            self.0 += 1;
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    /// A message that does not decode, or whose id is of neither space, is told once, after the
    /// records before it, with its kind and the bytes from it on, where the read goes on past it; a
    /// walk whose link ends with it tells the one whose id is of neither space, as what ends the link,
    /// and nothing of the other, and one that lends nothing tells neither, and each answers the error.
    /// Turned red by a walk that ends at it in silence (`pull::hand_records`), or that tells a link's
    /// `Frame` of the one cut short, or nothing of the other (`LentRecords::leave_undecoded`).
    #[cfg(any(
        feature = "log",
        feature = "received-loss-count",
        feature = "transport-stats"
    ))]
    #[test]
    fn a_message_that_does_not_decode_is_told_where_the_read_goes_on() {
        let known = push("demo/known");
        let cut = known.get(..known.len() - 1).expect("a message of bytes");
        let of_no_kind = [&[0x08, 0x01], known.as_slice()].concat();
        let cases = [
            ("goes on", [true, true]),
            ("ends its link", [false, true]),
            ("unlent", [false, false]),
        ];
        let tails = [
            (cut, wz_codecs::wire_const::N_MID_PUSH),
            (&of_no_kind[..], 0x08),
        ];
        for (what, tells, (tail, kind)) in cases
            .into_iter()
            .flat_map(|(what, tells)| [0, 1].map(|at| (what, tells[at], tails[at])))
        {
            let payload = [known.as_slice(), tail].concat();
            #[cfg(feature = "transport-stats")]
            let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
            let walk = LentWalk::new(
                crate::ext_admit::ChainRules::BUILD,
                &payload,
                true,
                1,
                Priority::DataHigh,
                false,
                #[cfg(feature = "transport-stats")]
                &mut uncounted,
            );
            let mut walk = match what {
                "goes on" => walk,
                "ends its link" => walk.ending_link(),
                _ => walk.unlent(false),
            };
            let mut told = Told(0, Vec::new());
            let answer = super::walk_lent_payload(&mut walk, &mut told);
            assert!(answer.is_err(), "{what}: the error is answered");
            let undecoded = crate::dropped::Undecoded {
                kind,
                bytes: tail.len(),
                broken: true,
                ends_link: what == "ends its link",
            };
            let expected = [(1, undecoded)];
            assert_eq!(
                told.1,
                &expected[..usize::from(tells)],
                "{what}: {kind:#04x}"
            );
        }
    }

    /// A rejoined message whose records do not reach its end is told of what they leave, a link's
    /// and a member's alike: one that does not decode, and one whose id names a transport message,
    /// which a `Frame`'s batch goes on with and a rejoined message holds none of. Turned red by a
    /// walk of a rejoined message that passes over either in silence (`walk_rejoined_records`).
    #[cfg(any(
        feature = "log",
        feature = "received-loss-count",
        feature = "transport-stats"
    ))]
    #[cfg(feature = "reassembly")]
    #[test]
    fn what_a_rejoined_message_leaves_unread_is_told() {
        use crate::reassembly_dispatch::ChainBytes;
        let known = push("demo/known");
        let cut = known.get(..known.len() - 1).expect("a message of bytes");
        let transport = [wz_codecs::wire_const::T_MID_KEEP_ALIVE, 0x01];
        let push = wz_codecs::wire_const::N_MID_PUSH;
        for (tail, left) in [
            (cut, Some((push, true))),
            (&[0x18, 0x01][..], Some((0x18, true))),
            (&transport[..], Some((transport[0], false))),
            (known.as_slice(), None),
        ] {
            let message = [known.as_slice(), tail].concat();
            for reports in [true, false] {
                #[cfg(feature = "transport-stats")]
                let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
                let face = super::ChainFace::new(
                    crate::ext_admit::ChainRules::BUILD,
                    None,
                    reports,
                    #[cfg(feature = "transport-stats")]
                    &mut uncounted,
                );
                let mut told = Told(0, Vec::new());
                let chain: ChainBytes<'_> = ChainBytes::Borrowed(&message);
                let _ = super::walk_rejoined(chain, (true, 1, Priority::DataHigh), face, &mut told);
                let expected: Vec<_> = left
                    .map(|(kind, broken)| {
                        let bytes = tail.len();
                        (
                            1,
                            crate::dropped::Undecoded {
                                kind,
                                bytes,
                                broken,
                                ends_link: false,
                            },
                        )
                    })
                    .into_iter()
                    .collect();
                assert_eq!(told.1, expected, "reports: {reports}");
            }
        }
    }

    /// A message of a kind the build does not read is told once, after the records before it, with
    /// its kind and the bytes of the frame from it on, and nothing after it is lent; a walk that
    /// lends nothing tells nothing. Turned red by a walk that passes over it in silence
    /// (`EachRecord::leave_undecoded`), that counts the records before it, or that tells it of a
    /// frame its session dropped, and by a build that counts what it let go of and tells it in its
    /// log alone.
    #[cfg(all(
        not(feature = "codec-response"),
        any(
            feature = "log",
            feature = "received-loss-count",
            feature = "transport-stats"
        )
    ))]
    #[test]
    fn a_message_of_a_kind_not_read_is_told_with_the_bytes_passed_over() {
        const RESPONSE: u8 = 0x1B;
        let known = push("demo/known");
        let payload = [known.as_slice(), &[RESPONSE, 0x01], known.as_slice()].concat();
        for lends in [true, false] {
            #[cfg(feature = "transport-stats")]
            let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
            let walk = LentWalk::new(
                crate::ext_admit::ChainRules::BUILD,
                &payload,
                true,
                1,
                Priority::DataHigh,
                false,
                #[cfg(feature = "transport-stats")]
                &mut uncounted,
            );
            let mut walk = if lends { walk } else { walk.unlent(false) };
            let mut told = Told(0, Vec::new());
            let answer = super::walk_lent_payload(&mut walk, &mut told).expect("it walks");
            assert_eq!(answer, (payload.len(), false), "read to the frame's end");
            let undecoded = crate::dropped::Undecoded {
                kind: RESPONSE,
                bytes: 2 + known.len(),
                broken: false,
                ends_link: false,
            };
            let expected = [(1, undecoded)];
            assert_eq!(told.1, &expected[..usize::from(lends)], "lends: {lends}");
            assert_eq!(told.0, usize::from(lends));
        }
    }

    /// A walk that may stop ends past the record its host takes no other after, and says whether a
    /// record is left; the records a host hands itself are asked of once, before the first and
    /// after the last. Red on a walk that asks a full host what it knows of the next record, that
    /// reads on past the host's own with none asked, or that answers a frame handed whole as
    /// stopped.
    #[test]
    fn a_walk_stops_after_the_record_its_host_takes_no_other_after() {
        let (known, other) = (push("demo/known"), push("demo/other"));
        let payload = [&other, &known, &known, &other].map(Vec::as_slice).concat();
        let (one, three) = (other.len(), other.len() + 2 * known.len());
        for (room, handed, read, left) in [
            (1, 1, one, true),
            (2, 3, three, true),
            (3, 3, three, true),
            (4, 4, payload.len(), false),
        ] {
            let (answer, host) = walked(&payload, &known, 8, room, true);
            assert_eq!(answer, (read, left), "room for {room}");
            assert_eq!(host.handed + host.repeated, handed);
            let (answer, _) = walked(&payload, &known, 8, room, false);
            assert_eq!(answer, (payload.len(), false), "a walk that may not stop");
        }
    }

    /// A host is asked what it knows where a Push lies at the front and of no other record, before
    /// a Push or after one, and is told where no other record lay. Turned red by a walk that asks
    /// it of each record.
    #[cfg(all(feature = "codec-declare", feature = "rx-control"))]
    #[test]
    fn a_host_is_asked_what_it_knows_of_pushes_alone() {
        let known = push("demo/known");
        let declare = wz_codecs::lent::Declare {
            body: wz_codecs::lent::DeclareVariant::CodecZenohUndeclSubscriber(
                wz_codecs::lent::UndeclSubscriber {
                    id: 9,
                    ..Default::default()
                },
            ),
            ..Default::default()
        }
        .encode_to_vec();
        let (_, host) = walked(
            &[declare.as_slice(), &declare].concat(),
            &known,
            8,
            usize::MAX,
            false,
        );
        assert_eq!((host.handed, host.asked), (2, 0));
        assert!(host.alone.is_empty());
        let payload = [declare.as_slice(), &known, &known, &declare, &known].concat();
        let (answer, host) = walked(&payload, &known, 8, usize::MAX, false);
        assert_eq!(answer, (payload.len(), false));
        assert_eq!((host.handed, host.repeated), (2, 3));
        assert_eq!(host.asked, 2, "once for each run of Pushes");
        assert!(host.alone.is_empty(), "no Push was read by the walk");
    }

    /// A walk whose records the host may not hand itself (one that lends none here) is read
    /// through in one pass of the same loop, the host asked nothing. CONTROL: the same payload
    /// lent is partly the host's. Red on a walk that asks the host of records it may not hand.
    #[test]
    fn a_walk_the_host_may_not_hand_is_read_through_asking_it_nothing() {
        let (known, other) = (push("demo/known"), push("demo/other"));
        let payload = [&other, &known, &known].map(Vec::as_slice).concat();
        let (_, host) = walked(&payload, &known, 8, usize::MAX, false);
        assert_eq!(host.repeated, 2, "CONTROL: a lent walk asks the host");
        let mut host = Host::new(&known, 8, usize::MAX);
        #[cfg(feature = "transport-stats")]
        let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
        let mut walk = LentWalk::new(
            crate::ext_admit::ChainRules::BUILD,
            &payload,
            true,
            1,
            Priority::DataHigh,
            false,
            #[cfg(feature = "transport-stats")]
            &mut uncounted,
        )
        .unlent(false);
        let answer = walk_lent_repeats(&mut walk, &mut host).expect("the payload walks");
        assert_eq!(answer, (payload.len(), false));
        assert_eq!(
            (host.handed, host.repeated),
            (0, 0),
            "nothing lent, nothing asked"
        );
        assert!(host.alone.is_empty());
    }
}

/// The admission the one receive walk asks of its host before it hands a record.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-frame",
    feature = "codec-declare",
    feature = "session-unicast",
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

        fn takes_units(&mut self, _begun: bool) {}
    }

    /// A record the host admits is handed, and one it refuses is not. Red on a walk that hands a
    /// record without asking (`report_lent_record`'s admission), which hands the refused one too.
    #[test]
    fn a_record_the_host_refuses_is_handed_nowhere() {
        use sce_forge_runtime::codec::SceCursor;
        let wire = fx::stamped(fx::declare(fx::decl_subscriber(9, 0, Some("home/sub"))))
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec();
        let declare = wz_codecs::declare::DeclareView::decode(&mut SceCursor::new(&wire))
            .expect("it decodes");
        for refuses in [false, true] {
            let mut host = Host { refuses, handed: 0 };
            report_lent_record(
                crate::network_message::WalkedRecord::Lent(super::RecordView::Declare(&declare)),
                super::RecordPlace::of_frame(true, 0, crate::qos::Priority::DEFAULT),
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

        fn takes_units(&mut self, _begun: bool) {}
    }

    /// A record the host admits with a QoS is handed carrying it, which its dispatch delivers it
    /// with. Red on a walk that hands the record as it was read (`report_lent_record`'s
    /// `DeliverWith` arm), whose effective QoS is then none.
    #[test]
    fn a_record_admitted_with_a_qos_is_handed_carrying_it() {
        use sce_forge_runtime::codec::SceCursor;
        let wire = fx::stamped(fx::declare(fx::decl_subscriber(9, 0, Some("home/sub"))))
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
            super::RecordPlace::of_frame(true, 0, crate::qos::Priority::DEFAULT),
            &mut host,
        );
        assert_eq!(
            host.handed,
            Some(Some(gives)),
            "handed once, carrying the host's QoS"
        );
    }
}

#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-frame",
    feature = "session-unicast",
    feature = "codec-push",
    feature = "rx-push"
))]
mod lend_batch_tests {
    use super::{lend_batch, DriverLoopOutcome, IterationEvent, RecordKind};
    use crate::qos::Priority;
    use alloc::vec::Vec;

    /// What `lend_batch` hands a sink of `batch`: each lent record's kind, reliability, SN and
    /// band, and each empty frame reported.
    fn lent(batch: &[u8]) -> (Vec<(RecordKind, bool, u64, Priority)>, usize) {
        let mut records = Vec::new();
        let mut empty = 0usize;
        let walked = lend_batch(
            crate::ext_admit::ChainRules::BUILD,
            batch,
            false,
            7,
            Priority::DataHigh,
            &mut |event: IterationEvent<'_, '_>| match event {
                IterationEvent::InPlace(record) => records.push((
                    record.kind(),
                    record.reliable(),
                    record.sn(),
                    record.priority(),
                )),
                IterationEvent::Poll(DriverLoopOutcome::FramePayload { messages, .. }) => {
                    assert!(messages.is_empty(), "no record is handed owned");
                    empty += 1;
                }
                _ => {}
            },
        )
        .expect("the batch walks");
        assert_eq!(walked, batch.len(), "the walk reads the whole batch");
        (records, empty)
    }

    /// Each record of a batch the host holds is lent with the frame's own reliability, SN and
    /// band, in order, and a batch of none is the empty frame. Turned red by a walk that hands a
    /// record owned, drops one, or reports the frame's place of another frame.
    #[test]
    fn a_batch_the_host_holds_is_lent_record_by_record() {
        let push = |key: &str| {
            crate::push_build::build_push_literal(key, b"v")
                .expect("a literal put")
                .try_as_borrowed()
                .expect("a view")
                .encode_to_vec()
        };
        let place = (false, 7, Priority::DataHigh);
        let (records, empty) = lent(&[push("a/1"), push("a/2")].concat());
        assert_eq!(
            records,
            [
                (RecordKind::Push, place.0, place.1, place.2),
                (RecordKind::Push, place.0, place.1, place.2)
            ]
        );
        assert_eq!(empty, 0, "a frame with records is no empty frame");
        assert_eq!(
            lent(&[]),
            (Vec::new(), 1),
            "CONTROL: no record, one empty frame"
        );
    }
}

/// A message rejoined in shared storage is the frame its records lie in.
#[cfg(all(
    test,
    feature = "rx-shared-bytes",
    feature = "reassembly",
    feature = "session-unicast",
    feature = "codec-frame",
    feature = "codec-request"
))]
mod rejoined_frame_tests {
    use super::{walk_rejoined, ChainFace, IterationEvent};
    use crate::link::RxBytes;
    use crate::reassembly_dispatch::ChainBytes;
    use alloc::vec::Vec;

    /// Two Requests, as one rejoined message's bytes, their Query crossed where the build reads
    /// none.
    fn two_requests() -> Vec<u8> {
        let mut message = Vec::new();
        for rid in [1, 2] {
            message.extend(crate::request_build::laid_out::literal(rid, "demo/q"));
        }
        message
    }

    /// Of each record `walk_rejoined` lends out of `chain`, whether it lies in a frame whose
    /// bytes start at `at`.
    fn lying_at(chain: ChainBytes<'_>, at: *const u8) -> Vec<bool> {
        let mut lying = Vec::new();
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        let mut count = |_: &crate::network_message::RecordClass<'_>| {};
        let face = ChainFace::new(
            crate::ext_admit::ChainRules::BUILD,
            None,
            true,
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            &mut count,
        );
        let mut sink = |event: IterationEvent<'_, '_>| {
            if let IterationEvent::InPlace(record) = event {
                lying.push(
                    record
                        .frame()
                        .is_some_and(|frame| frame.as_slice().as_ptr() == at),
                );
            }
        };
        let failed = walk_rejoined(
            chain,
            (true, 0, crate::qos::Priority::DEFAULT),
            face,
            &mut sink,
        );
        assert!(failed.is_none(), "the message walks");
        lying
    }

    /// Each record of a message rejoined in shared storage reaches the sink lying in that storage,
    /// which a keeper of what it carries takes a range of. CONTROL: the same bytes rejoined
    /// borrowed lend records in no frame. Turned red by `walk_rejoined` walking a lent chain with
    /// no frame (`LentWalk::with_frame` not reached).
    #[test]
    fn each_record_of_a_lent_message_lies_in_it() {
        let lent = RxBytes::lend(two_requests());
        let at = lent.as_slice().as_ptr();
        assert_eq!(lying_at(ChainBytes::Lent(lent), at), [true, true]);
        let borrowed = two_requests();
        assert_eq!(
            lying_at(ChainBytes::Borrowed(&borrowed), borrowed.as_ptr()),
            [false, false],
            "CONTROL: a borrowed message is no frame"
        );
    }

    /// A rejoined message's walk holds the sink's lock again after its last record, before its
    /// bytes go back to the stage that keeps them. The records themselves are handed with the lock
    /// let go of by the one before. Turned red by a `walk_rejoined` that asks for no hold after
    /// its records.
    #[test]
    fn a_rejoined_messages_bytes_are_let_go_of_under_the_sinks_lock() {
        /// Whether the lock is held, and how many records were handed.
        struct Lets(bool, usize);

        impl super::EventSink for Lets {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {}

            fn hold(&mut self) {
                self.0 = true;
            }

            fn record(&mut self, _record: super::InPlaceRecord<'_, '_>) {
                (self.0, self.1) = (false, self.1 + 1);
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        let mut count = |_: &crate::network_message::RecordClass<'_>| {};
        let face = ChainFace::new(
            crate::ext_admit::ChainRules::BUILD,
            None,
            true,
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            &mut count,
        );
        let message = two_requests();
        let mut sink = Lets(true, 0);
        let chain: ChainBytes<'_> = ChainBytes::Borrowed(&message);
        let failed = walk_rejoined(
            chain,
            (true, 0, crate::qos::Priority::DEFAULT),
            face,
            &mut sink,
        );
        assert!(failed.is_none(), "the message walks");
        assert_eq!((sink.0, sink.1), (true, 2), "held again after both records");
    }
}

/// The walk of a link that holds its Requests for a session of the slot profile.
#[cfg(all(test, wz_requests_stay))]
mod staying_walk_tests {
    use super::{EventSink, InPlaceRecord, IterationEvent, LentWalk};
    use alloc::vec::Vec;

    /// A host that leaves the Request it was handed as often as `again` says, and notes of each it is
    /// handed whether it comes again.
    struct Host {
        again: usize,
        handed: Vec<bool>,
    }

    impl EventSink for Host {
        fn event(&mut self, _event: IterationEvent<'_, '_>) {}

        fn record(&mut self, record: InPlaceRecord<'_, '_>) {
            self.handed.push(record.comes_again());
        }

        fn leaves_request(&mut self, wire: usize) -> bool {
            if wire != 0 || self.again == 0 {
                return false;
            }
            self.again -= 1;
            true
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    fn walk(payload: &[u8], may_stop: bool, host: &mut Host) -> (usize, bool) {
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
        let mut walk = LentWalk::new(
            crate::ext_admit::ChainRules::PICO,
            payload,
            true,
            1,
            crate::qos::Priority::Data,
            may_stop,
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            &mut uncounted,
        );
        host.walk_lent(&mut walk).expect("the payload walks")
    }

    /// A Request its host leaves behind its hand is where the walk stops, and where the next one
    /// begins: it is handed again and the one behind it once. A walk that may not stop, the CONTROL,
    /// asks nothing and says of no Request that it comes again. Turned red by a walk that stops
    /// behind the Request, which loses the rest of its answers, or that asks of a datagram its link
    /// does not keep.
    #[test]
    fn a_request_left_behind_its_hand_is_handed_again() {
        let query = crate::request_build::laid_out::literal(5, "demo/query");
        let payload = [&query[..], &query, &query].concat();
        let mut host = Host {
            again: 2,
            handed: Vec::new(),
        };
        assert_eq!(walk(&payload, true, &mut host), (0, true), "at the first");
        assert_eq!(walk(&payload, true, &mut host), (0, true), "again");
        assert_eq!(walk(&payload, true, &mut host), (payload.len(), false));
        assert_eq!(host.handed, [true; 5], "twice left, then all three");
        let mut host = Host {
            again: 1,
            handed: Vec::new(),
        };
        assert_eq!(walk(&payload, false, &mut host), (payload.len(), false));
        assert_eq!(host.handed, [false; 3], "CONTROL: it may not stop");
        assert_eq!(host.again, 1, "CONTROL: and asks nothing");
    }
}

/// The one walk of a receive's records, the Requests among them.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-frame",
    feature = "codec-request",
    feature = "rx-request",
    feature = "session-unicast",
    feature = "storage-profile",
    feature = "codec-push",
    feature = "rx-push"
))]
mod lending_walk_tests {
    use super::{EventSink, InPlaceRecord, IterationEvent, LentWalk, RecordKind};
    use alloc::vec::Vec;

    /// A host that notes the records it is handed, the events beside them and how often its
    /// records were ended, takes another record while `room` is not run out, leaves a Request while
    /// `leaves`, does nothing with an Interest while `passes`, and past its last room takes the
    /// ends of what it asked while `takes_ends`.
    struct Host {
        room: usize,
        leaves: bool,
        passes: bool,
        takes_ends: bool,
        ends_alone: bool,
        handed: Vec<RecordKind>,
        events: usize,
        ended: usize,
        #[cfg(feature = "codec-declare")]
        late: Vec<crate::wire_id::ExprId>,
        #[cfg(feature = "codec-declare")]
        takes_late: bool,
    }

    impl Host {
        fn new(room: usize, leaves: bool) -> Self {
            Self {
                room,
                leaves,
                passes: false,
                takes_ends: false,
                ends_alone: false,
                handed: Vec::new(),
                events: 0,
                ended: 0,
                #[cfg(feature = "codec-declare")]
                late: Vec::new(),
                #[cfg(feature = "codec-declare")]
                takes_late: false,
            }
        }
    }

    impl EventSink for Host {
        fn event(&mut self, _event: IterationEvent<'_, '_>) {
            self.events += 1;
        }

        fn record(&mut self, record: InPlaceRecord<'_, '_>) {
            self.handed.push(record.kind());
        }

        fn takes_another(&mut self) -> bool {
            let takes = self.room > 0;
            self.room = self.room.saturating_sub(1);
            takes
        }

        fn leaves_request(&mut self, _wire: usize) -> bool {
            self.leaves
        }

        #[cfg(feature = "codec-declare")]
        fn takes_late_key(&mut self, id: crate::wire_id::ExprId) -> bool {
            self.late.push(id);
            self.takes_late
        }

        fn passes_interests(&self) -> bool {
            self.passes
        }

        fn takes_ends(&mut self) -> bool {
            self.ends_alone = self.takes_ends;
            self.takes_ends
        }

        fn ends_alone(&self) -> bool {
            self.ends_alone
        }

        fn end_records(&mut self) {
            self.ended += 1;
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    /// `payload` walked into `host`, its records lent or stepped over, and its datagram kept
    /// where `may_stop`: what the walk answers.
    fn walk(payload: &[u8], lends: bool, may_stop: bool, host: &mut Host) -> (usize, bool) {
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
        let walk = LentWalk::new(
            crate::ext_admit::ChainRules::PICO,
            payload,
            true,
            1,
            crate::qos::Priority::Data,
            may_stop,
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            &mut uncounted,
        );
        let mut walk = if lends { walk } else { walk.unlent(false) };
        host.walk_lent(&mut walk).expect("the payload walks")
    }

    /// `payload` walked to its end into a host with room for all of it.
    fn walked(payload: &[u8], lends: bool) -> ((usize, bool), Host) {
        let mut host = Host::new(usize::MAX, false);
        let answer = walk(payload, lends, false, &mut host);
        (answer, host)
    }

    /// A walk that may stop stops before a Request its host leaves, and before one it has no room
    /// for, the records before it ended and it not handed; and behind a Request its host had the
    /// last room for, where a record follows. The CONTROL is a walk that may not stop, handed them
    /// all by a host with no room that leaves Requests. Turned red by a walk that lends a Request
    /// before it asks its host, by one that asks a walk that may not stop, and by one that reads on
    /// behind a Request without asking.
    #[test]
    fn a_kept_payload_stops_at_the_request_its_host_does_not_take() {
        let query = crate::request_build::laid_out::literal(5, "demo/query");
        let put = push();
        let payload = [&put[..], &query, &put].concat();
        let behind = put.len() + query.len();
        for (room, leaves, read, handed) in [
            (usize::MAX, true, put.len(), &[RecordKind::Push][..]),
            (0, false, put.len(), &[RecordKind::Push]),
            (1, false, behind, &[RecordKind::Push, RecordKind::Request]),
        ] {
            let mut host = Host::new(room, leaves);
            assert_eq!(walk(&payload, true, true, &mut host), (read, true));
            assert_eq!(host.handed, handed, "room {room}, leaves {leaves}");
            assert_eq!((host.events, host.ended), (0, 1), "ended where it stopped");
        }
        let mut host = Host::new(0, true);
        let answer = walk(&payload, true, false, &mut host);
        assert_eq!(answer, (payload.len(), false), "CONTROL: it may not stop");
        assert_eq!(host.handed.len(), 3);
    }

    fn push() -> Vec<u8> {
        crate::push_build::build_push_literal("demo/put", b"v")
            .expect("a literal put")
            .try_as_borrowed()
            .expect("a view")
            .encode_to_vec()
    }

    /// A host with no room for another record that takes ends still is handed those behind its last, up
    /// to the first record that is none, whatever it says: a value, or a declaration, whose id is where
    /// an end has its own. The CONTROLs are a host that takes none, whose walk stops at the first end,
    /// and one with room for all. Turned red by a walk that stops where its host has no room
    /// (`takes_next`), or by a look that takes every Declare for an end (`ends_an_ask`).
    #[cfg(all(
        feature = "codec-response-final",
        feature = "rx-response",
        feature = "codec-declare",
        feature = "rx-control"
    ))]
    #[test]
    fn a_host_past_its_room_is_handed_the_ends_ahead_alone() {
        use wz_codecs::wire_const::{
            D_MID_FINAL, D_MID_SUBSCRIBER, FLAG_N_DECLARE_I, N_MID_DECLARE, N_MID_RESPONSE_FINAL,
        };
        let ends = [
            &[N_MID_RESPONSE_FINAL, 5][..],
            &[N_MID_DECLARE | FLAG_N_DECLARE_I, 7, D_MID_FINAL],
        ]
        .concat();
        // A subscriber told in answer to an Interest: its id, and a key named by a declared one.
        let declared = [
            N_MID_DECLARE | FLAG_N_DECLARE_I,
            D_MID_FINAL,
            D_MID_SUBSCRIBER,
            D_MID_FINAL,
            1,
        ];
        for behind in [&push()[..], &declared] {
            let payload = [&ends[..], behind].concat();
            for (room, takes_ends, read, handed) in [
                (0, true, (ends.len(), true), 2),
                (0, false, (2, true), 1),
                (usize::MAX, true, (payload.len(), false), 3),
            ] {
                let mut host = Host::new(room, false);
                host.takes_ends = takes_ends;
                let at = walk(&payload, true, true, &mut host);
                assert_eq!(at, read, "room {room}, takes {takes_ends}, {behind:?}");
                assert_eq!(host.handed.len(), handed);
            }
        }
    }

    /// Each record is handed once, in order, and the host's records end behind each Request and at
    /// the end of those after the last; the same payload stepped over is read to its end and the
    /// host handed, told and asked nothing. Turned red by a walk that ends at a Request, by one that
    /// ends the records behind a Request twice or not at all (`LentRecords::ended`), and by a walk
    /// stepped over that ends the host's records.
    #[test]
    fn a_payload_is_walked_past_its_requests() {
        let query = crate::request_build::laid_out::literal(5, "demo/query");
        let payload = [push(), query.clone(), query, push()].concat();
        let (answer, host) = walked(&payload, true);
        assert_eq!(answer, (payload.len(), false));
        assert_eq!(
            host.handed,
            [
                RecordKind::Push,
                RecordKind::Request,
                RecordKind::Request,
                RecordKind::Push
            ]
        );
        assert_eq!(host.events, 0, "no empty frame is told of");
        assert_eq!(host.ended, 3, "behind each Request, and at the end");
        let (answer, host) = walked(&payload, false);
        assert_eq!(answer, (payload.len(), false), "stepped over to its end");
        assert_eq!((host.handed.len(), host.events, host.ended), (0, 0, 0));
    }

    /// Of a payload stepped over as one that came late the host is asked of each key declared under a
    /// number, is handed the declaration where it takes it, and nothing else; of one stepped over as
    /// any other, nothing. Turned red by a walk that asks of a value or a key taken back, and by one
    /// that hands what the host did not take.
    #[cfg(all(feature = "codec-declare", feature = "rx-control"))]
    #[test]
    fn a_payload_that_came_late_tells_its_keys_alone() {
        use wz_session_core_test_support as fx;
        let wire = |declare: wz_codecs::declare::DeclareOwned<wz_codecs::Heap>| {
            declare.try_as_borrowed().expect("a view").encode_to_vec()
        };
        let declared = wire(fx::declare_envelope_decl_kexpr(fx::decl_kexpr(
            5,
            "demo/late",
        )));
        let taken_back = wire(fx::declare_envelope_undecl_kexpr(fx::undecl_kexpr(6)));
        let payload = [push(), declared, taken_back, push()].concat();
        for (late, takes_late) in [(false, false), (false, true), (true, false), (true, true)] {
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
            let mut walk = LentWalk::new(
                crate::ext_admit::ChainRules::PICO,
                &payload,
                true,
                9,
                crate::qos::Priority::Data,
                false,
                #[cfg(all(feature = "transport-stats", feature = "alloc"))]
                &mut uncounted,
            )
            .unlent(late);
            let mut host = Host::new(usize::MAX, false);
            host.takes_late = takes_late;
            let answer = host.walk_lent(&mut walk).expect("the payload walks");
            let what = alloc::format!("late {late}, takes {takes_late}");
            assert_eq!(answer, (payload.len(), false), "{what}");
            assert_eq!(host.late, &[5][..usize::from(late)], "{what}");
            let handed = &[RecordKind::Declare][..usize::from(late && takes_late)];
            assert_eq!(host.handed, handed, "{what}");
            assert_eq!((host.events, host.ended), (0, 0), "{what}");
        }
    }

    /// Of a walk shown to a look each record is shown it, in order and by the number of its frame, up to
    /// the one it asks no more behind, where the walk ends as one that left the rest; the host is handed
    /// and told nothing. Turned red by a look asked again, or by a record handed beside it.
    #[cfg(wz_group_frames)]
    #[test]
    fn a_walk_shown_to_a_look_ends_behind_the_record_it_asked_for() {
        let query = crate::request_build::laid_out::literal(5, "demo/query");
        let payload = [push(), query.clone(), push()].concat();
        let kinds = [RecordKind::Push, RecordKind::Request, RecordKind::Push];
        let to_first = push().len();
        for (asks, answer) in [
            (1, (to_first, true)),
            (2, (to_first + query.len(), true)),
            (3, (payload.len(), false)),
            (usize::MAX, (payload.len(), false)),
        ] {
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
            let seen = core::cell::RefCell::new(Vec::new());
            let look = |record: &InPlaceRecord<'_, '_>| {
                seen.borrow_mut().push((record.kind(), record.sn()));
                seen.borrow().len() < asks
            };
            let look: &super::Look<'_> = &look;
            let mut walk = LentWalk::new(
                crate::ext_admit::ChainRules::PICO,
                &payload,
                true,
                9,
                crate::qos::Priority::Data,
                true,
                #[cfg(all(feature = "transport-stats", feature = "alloc"))]
                &mut uncounted,
            )
            .shown_to(&look);
            let mut host = Host::new(usize::MAX, false);
            let read = host.walk_lent(&mut walk).expect("the payload walks");
            assert_eq!(read, answer, "asks {asks}");
            let shown = &kinds[..asks.min(3)];
            assert!(seen
                .borrow()
                .iter()
                .copied()
                .eq(shown.iter().map(|kind| (*kind, 9))));
            assert_eq!((host.handed.len(), host.events, host.ended), (0, 0, 0));
        }
    }

    /// A payload of one Interest its host passes is read to its end with nothing handed, and is no
    /// empty frame: its records end once, as they do where the Interest is handed, the CONTROL.
    /// Turned red by a host asked nothing before it is handed one, or by a frame of an Interest
    /// passed told as one of no record (`LentRecords::passes_interest`). A build that counts its
    /// records hands each, so it has none passed.
    #[cfg(all(
        feature = "rx-control",
        not(all(feature = "transport-stats", feature = "alloc"))
    ))]
    #[test]
    fn a_frame_of_an_interest_passed_is_no_empty_frame() {
        let payload =
            crate::interest_build::build_interest_subscribers(3, true, true, 0, Some("demo/**"))
                .expect("build")
                .try_as_borrowed()
                .expect("a view")
                .encode_to_vec();
        for (passes, handed) in [(false, &[RecordKind::Interest][..]), (true, &[])] {
            let mut host = Host::new(usize::MAX, false);
            host.passes = passes;
            let answer = walk(&payload, true, false, &mut host);
            assert_eq!(answer, (payload.len(), false), "passes: {passes}");
            assert_eq!(host.handed, handed, "passes: {passes}");
            assert_eq!((host.events, host.ended), (0, 1), "passes: {passes}");
        }
    }

    /// The records end at the transport message that follows a Request in the same batch: none is
    /// read past it, and no empty frame is told of there. Turned red by a walk entered again at it.
    #[test]
    fn a_payloads_records_end_at_the_transport_message_after_a_request() {
        let query = crate::request_build::laid_out::literal(5, "demo/query");
        let mut payload = query.clone();
        payload.push(wz_codecs::wire_const::T_MID_KEEP_ALIVE);
        for lends in [true, false] {
            let (answer, host) = walked(&payload, lends);
            assert_eq!(answer, (query.len(), false), "lends: {lends}");
            assert_eq!(host.handed.len(), usize::from(lends));
            assert_eq!((host.events, host.ended), (0, usize::from(lends)));
        }
    }
}

/// The walk of a frame's records whose host keeps a Request to hand later.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-frame",
    feature = "codec-request",
    feature = "rx-request",
    feature = "session-unicast",
    feature = "storage-profile",
    feature = "codec-push",
    feature = "rx-push"
))]
mod line_tests {
    use super::{EventSink, InPlaceRecord, IterationEvent, LentWalk, LineRecord, RecordKind};
    use crate::network_message::InLine;
    use crate::qos::Priority;
    use alloc::vec::Vec;

    /// A host that keeps each Request it is handed, and what comes behind it.
    #[derive(Default)]
    struct Keeps {
        holds: bool,
        /// Whether it has no room for what comes behind it.
        full: bool,
        handed: Vec<(RecordKind, u64, Priority)>,
        kept: Vec<Vec<u8>>,
        /// How many messages it was told of as unread.
        unread: usize,
    }

    impl EventSink for Keeps {
        fn event(&mut self, event: IterationEvent<'_, '_>) {
            self.unread += usize::from(event.undecoded().is_some());
        }

        fn record(&mut self, record: InPlaceRecord<'_, '_>) {
            self.holds |= record.kind() == RecordKind::Request;
            self.handed
                .push((record.kind(), record.sn(), record.priority()));
        }

        fn stands_behind(&self) -> bool {
            self.holds
        }

        fn keep_in_line(&mut self, record: LineRecord<'_>, may_stop: bool) -> InLine {
            assert_eq!(
                (record.sn, record.reliable, record.priority),
                (9, true, Priority::DataHigh),
                "with what its frame says"
            );
            if self.full {
                return if may_stop {
                    InLine::Left
                } else {
                    InLine::Handed
                };
            }
            self.kept.push(record.wire.to_vec());
            InLine::Kept
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    fn push(key: &str) -> Vec<u8> {
        crate::push_build::build_push_literal(key, b"v")
            .expect("a push on a short key")
            .try_as_borrowed()
            .expect("a view")
            .encode_to_vec()
    }

    fn walk(payload: &[u8], may_stop: bool, host: &mut Keeps) -> (usize, bool) {
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
        let mut walk = LentWalk::new(
            crate::ext_admit::ChainRules::PICO,
            payload,
            true,
            9,
            Priority::DataHigh,
            may_stop,
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            &mut uncounted,
        );
        host.walk_lent(&mut walk).expect("the payload walks")
    }

    /// The Push before a Request is handed as it is read, and each behind it is given to the host whole
    /// and handed to nobody, while a Request behind it is handed as any is; one kept is then lent alone,
    /// on the number and priority of its frame. The CONTROL is a host that keeps no Request, which is
    /// handed every record. Turned red by a Push handed behind a Request its host keeps, by one whose
    /// bytes are cut, or by one lent again as of another frame (`LentWalk::in_line`).
    #[test]
    fn what_comes_behind_a_request_its_host_keeps_is_kept_whole() {
        let (query, before) = (
            crate::request_build::laid_out::literal(5, "demo/query"),
            push("demo/before"),
        );
        let behind = [push("demo/a"), push("demo/longer/b")];
        let payload = [&before[..], &query, &behind[0], &query, &behind[1]].concat();
        let of_frame = |kind| (kind, 9, Priority::DataHigh);
        let mut host = Keeps::default();
        assert_eq!(walk(&payload, true, &mut host), (payload.len(), false));
        assert_eq!(
            host.handed,
            [RecordKind::Push, RecordKind::Request, RecordKind::Request].map(of_frame)
        );
        assert_eq!(host.kept, behind);
        host.handed.clear();
        let kept = LineRecord {
            wire: &behind[1],
            sn: 9,
            reliable: true,
            priority: Priority::DataHigh,
        };
        host.holds = false;
        let mut lent = LentWalk::in_line(crate::ext_admit::ChainRules::PICO, kept, true);
        assert_eq!(
            host.walk_lent(&mut lent).ok(),
            Some((behind[1].len(), false))
        );
        assert_eq!(host.handed, [of_frame(RecordKind::Push)]);

        let mut handed = 0;
        let mut control = |event: IterationEvent<'_, '_>| {
            handed += usize::from(matches!(event, IterationEvent::InPlace(_)));
        };
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
        let mut walk = LentWalk::new(
            crate::ext_admit::ChainRules::PICO,
            &payload,
            true,
            9,
            Priority::DataHigh,
            true,
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            &mut uncounted,
        );
        control.walk_lent(&mut walk).expect("the payload walks");
        assert_eq!(handed, 5, "CONTROL: every record");
    }

    /// A message behind a kept Request, of a kind the build reads nothing of, is kept, and told of once,
    /// as it is handed in its turn. Turned red by one told of as it is kept too.
    #[cfg(all(
        not(feature = "codec-response"),
        any(
            feature = "log",
            feature = "received-loss-count",
            feature = "transport-stats"
        )
    ))]
    #[test]
    fn a_kind_not_read_behind_a_kept_request_is_told_of_in_its_turn() {
        let query = crate::request_build::laid_out::literal(5, "demo/query");
        // A Response.
        let unknown = [0x1B, 0x01];
        let mut host = Keeps::default();
        let payload = [&query[..], &unknown].concat();
        assert_eq!(walk(&payload, true, &mut host), (payload.len(), false));
        assert_eq!((host.kept.len(), host.unread), (1, 0), "kept, and not told");
        let kept = LineRecord {
            wire: &unknown,
            sn: 9,
            reliable: true,
            priority: Priority::DataHigh,
        };
        host.holds = false;
        let mut lent = LentWalk::in_line(crate::ext_admit::ChainRules::PICO, kept, true);
        assert!(host.walk_lent(&mut lent).is_ok());
        assert_eq!(host.unread, 1, "told as it is handed");
    }

    /// A message behind a kept Request that does not decode, or whose id is of neither space, is told of
    /// once as it is read, and kept by no one. Turned red by one that ends the walk in silence, or that is
    /// kept (`pull::hand_records`).
    #[cfg(any(
        feature = "log",
        feature = "received-loss-count",
        feature = "transport-stats"
    ))]
    #[test]
    fn a_broken_message_behind_a_kept_request_is_told_of_once() {
        let query = crate::request_build::laid_out::literal(5, "demo/query");
        let whole = push("demo/a");
        for broken in [&whole[..whole.len() - 1], &[0x17, 0x01]] {
            let payload = [&query[..], broken].concat();
            let mut host = Keeps::default();
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
            let mut walk = LentWalk::new(
                crate::ext_admit::ChainRules::PICO,
                &payload,
                true,
                9,
                Priority::DataHigh,
                true,
                #[cfg(all(feature = "transport-stats", feature = "alloc"))]
                &mut uncounted,
            );
            assert!(host.walk_lent(&mut walk).is_err());
            assert_eq!((host.kept.len(), host.unread), (0, 1), "{broken:02x?}");
        }
    }

    /// A record kept says the number it declares a key under or takes one back of, whatever its key is
    /// named by, and none where it is no such declaration. Turned red by either read as the other, or by
    /// another declaration taken for one (`declared_body`).
    #[cfg(feature = "codec-declare")]
    #[test]
    fn a_record_kept_says_the_number_it_declares_a_key_under() {
        use wz_codecs::wire_const::{FLAG_N_DECLARE_I, FLAG_N_Z, N_MID_DECLARE};
        let put = push("demo/a");
        let said = |wire: &[u8]| {
            let record = LineRecord {
                wire,
                sn: 9,
                reliable: true,
                priority: Priority::DataHigh,
            };
            record
                .numbered_key()
                .map(|(id, declares)| (u64::from(id), declares))
        };
        for (wire, number) in [
            (&[N_MID_DECLARE, 0x20, 3, 0, 1, b'a'][..], Some((3, true))),
            (&[N_MID_DECLARE, 0x01, 3], Some((3, false))),
            // Answering an Interest, behind the QoS it was declared with.
            (
                &[
                    N_MID_DECLARE | FLAG_N_DECLARE_I | FLAG_N_Z,
                    7,
                    0x21,
                    5,
                    0x20,
                    0x81,
                    1,
                    0,
                    1,
                    b'a',
                ],
                Some((129, true)),
            ),
            (&[N_MID_DECLARE, 0x1a], None),
            (&put, None),
        ] {
            assert_eq!(said(wire), number, "{wire:?}");
        }
    }

    /// A record its host has no room to keep behind a Request ends the walk before it where the link
    /// holds the bytes, and a walk that begins there gives it again; one its host has handed now, as a
    /// walk that may not stop does, is handed as one read, once, and the one behind it asked of again.
    /// Turned red by a record passed over that nobody kept or was handed (`pull::hand_records`).
    #[test]
    fn a_record_its_host_has_no_room_for_stays_where_it_lies() {
        let query = crate::request_build::laid_out::literal(5, "demo/query");
        let behind = push("demo/behind");
        let payload = [&query[..], &behind].concat();
        let mut host = Keeps {
            full: true,
            ..Keeps::default()
        };
        assert_eq!(walk(&payload, true, &mut host), (query.len(), true));
        assert!(host.kept.is_empty(), "left");
        assert_eq!(walk(&behind, true, &mut host), (0, true), "and again");
        host.full = false;
        assert_eq!(walk(&behind, true, &mut host), (behind.len(), false));
        assert_eq!(host.kept, [&behind[..]]);
        host.full = true;
        host.handed.clear();
        let two = [&behind[..], &behind].concat();
        assert_eq!(walk(&two, false, &mut host), (two.len(), false));
        assert_eq!(host.kept.len(), 1, "a walk that may not stop keeps none");
        assert_eq!(host.handed.len(), 2, "and hands each once");
    }
}

/// A Request a store kept, lent again by the one walk of a sink.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-frame",
    feature = "codec-request",
    feature = "rx-request",
    feature = "session-unicast",
    feature = "storage-profile",
    feature = "codec-push"
))]
mod kept_request_tests {
    use super::{EventSink, IterationEvent, LentWalk, RecordKind};
    use crate::judged::{JudgedFacts, JudgedKey};
    use crate::qos::Priority;
    use alloc::string::String;
    use alloc::vec::Vec;

    /// One record a host is handed: its kind, its literal key, its reliability, SN and band.
    type Handed = (RecordKind, Option<String>, bool, u64, Priority);

    /// What a host is handed of `wire` lent as a Request kept under `key`, and how many bytes the
    /// walk read.
    fn lent(wire: &[u8], key: &str) -> (Vec<Handed>, Option<usize>) {
        let mut handed = Vec::new();
        let mut host = |event: IterationEvent<'_, '_>| {
            if let IterationEvent::InPlace(record) = event {
                let key = match JudgedFacts::of_record(&record).key() {
                    Some(JudgedKey::Wire { id: 0, suffix, .. }) => suffix.map(String::from),
                    _ => None,
                };
                handed.push((
                    record.kind(),
                    key,
                    record.reliable(),
                    record.sn(),
                    record.priority(),
                ));
            }
        };
        let mut walk = LentWalk::kept(wire, &key, false, Priority::DataHigh);
        let read = host.walk_lent(&mut walk).ok().map(|(read, left)| {
            assert!(!left, "a kept Request waits for no take");
            read
        });
        (handed, read)
    }

    /// A query its reader kept is lent again from its bytes, once, under the key it was resolved
    /// to and not the one it was sent with, on its channel at its band with SN 0, the walk reading
    /// all of it. Turned red by a kept walk that names the record by the key it was sent with
    /// (`LentRecords::kept_key` answering `None`).
    #[test]
    fn a_kept_request_is_lent_again_under_the_key_it_was_resolved_to() {
        let query = crate::request_build::laid_out::literal(5, "demo/sent");
        let resolved = (
            RecordKind::Request,
            Some(String::from("demo/resolved")),
            false,
            0,
            Priority::DataHigh,
        );
        assert_eq!(
            lent(&query, "demo/resolved"),
            (alloc::vec![resolved], Some(query.len()))
        );
    }

    /// A host that tells a kept Request from a record read now.
    #[derive(Default)]
    struct Telling {
        kept: Vec<RecordKind>,
        read: Vec<RecordKind>,
    }

    impl EventSink for Telling {
        fn event(&mut self, _event: IterationEvent<'_, '_>) {}

        fn record(&mut self, record: crate::driver_loop::InPlaceRecord<'_, '_>) {
            self.read.push(record.kind());
        }

        fn kept_request(&mut self, record: crate::driver_loop::InPlaceRecord<'_, '_>) {
            self.kept.push(record.kind());
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    /// A kept Request is handed to its host's hand of a kept Request and not as a record read now;
    /// the CONTROL, the same bytes lent as a Request read now, is handed as a record. Turned red by
    /// a lend that hands a kept Request as a record (`report_lent_record` asking no `kept`), which
    /// would judge and keep it a second time.
    #[test]
    fn a_kept_request_is_handed_to_the_hosts_hand_of_a_kept_one() {
        let query = crate::request_build::laid_out::literal(5, "demo/sent");
        let mut host = Telling::default();
        host.walk_lent(&mut LentWalk::kept(
            &query,
            &"demo/resolved",
            true,
            Priority::Data,
        ))
        .expect("the kept query is read");
        assert_eq!(
            (host.kept.as_slice(), host.read.as_slice()),
            (&[RecordKind::Request][..], &[][..])
        );
        let mut control = Telling::default();
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
        let mut walk = LentWalk::new(
            crate::ext_admit::ChainRules::PICO,
            &query,
            true,
            0,
            Priority::Data,
            false,
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            &mut uncounted,
        );
        control.walk_lent(&mut walk).expect("the query is read");
        assert_eq!(
            (control.kept.as_slice(), control.read.as_slice()),
            (&[][..], &[RecordKind::Request][..]),
            "CONTROL: a Request read now is a record"
        );
    }

    /// A host that is handed a Query as what it asks, where `takes`: of each record, whether it was
    /// handed as its view, the bytes of its Request, and whether it was a kept one. The id and the
    /// key each names are read whichever way it is handed.
    #[cfg(wz_asked_requests)]
    struct Asking {
        takes: bool,
        place: Option<crate::driver_loop::AskPlace>,
        named: Option<&'static str>,
        handed: Vec<(bool, Vec<u8>, bool)>,
    }

    #[cfg(wz_asked_requests)]
    impl Asking {
        fn new(
            takes: bool,
            named: Option<&'static str>,
            room: &mut crate::driver_loop::AskRoom,
        ) -> Self {
            let room = core::ptr::NonNull::from(room);
            // SAFETY: `hand_asked` hands what is left whenever it is asked, and each test's room
            // outlives its host and is reached by nothing else.
            let place = takes.then(|| unsafe { crate::driver_loop::AskPlace::under_walk(room) });
            Self {
                takes,
                place,
                named,
                handed: Vec::new(),
            }
        }

        fn push(&mut self, record: crate::driver_loop::InPlaceRecord<'_, '_>, kept: bool) {
            assert_eq!(record.kind(), RecordKind::Request);
            let wire = record.request_wire().expect("a Request").to_vec();
            let (_, key) = record.request_key().expect("a Request");
            assert_eq!(key.suffix, self.named, "the key it is handed under");
            self.handed.push((record.request().is_some(), wire, kept));
        }
    }

    #[cfg(wz_asked_requests)]
    impl EventSink for Asking {
        fn event(&mut self, _event: IterationEvent<'_, '_>) {}

        fn record(&mut self, record: crate::driver_loop::InPlaceRecord<'_, '_>) {
            self.push(record, false);
        }

        fn kept_request(&mut self, record: crate::driver_loop::InPlaceRecord<'_, '_>) {
            self.push(record, true);
        }

        fn takes_asks(&self) -> bool {
            self.takes
        }

        fn ask_place(&mut self) -> Option<&mut crate::driver_loop::AskPlace> {
            self.place.as_mut()
        }

        fn hand_asked(&mut self) {
            if let Some(mut place) = self.place.take() {
                place.hand(self);
                self.place = Some(place);
            }
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    /// What a host that takes a Query as what it asks, or not, is handed of the Request `wire`.
    #[cfg(wz_asked_requests)]
    fn asked_of(
        takes: bool,
        wire: &[u8],
        named: Option<&'static str>,
    ) -> Vec<(bool, Vec<u8>, bool)> {
        let mut room = crate::driver_loop::AskRoom::new();
        let mut host = Asking::new(takes, named, &mut room);
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
        let mut walk = LentWalk::new(
            crate::ext_admit::ChainRules::PICO,
            wire,
            true,
            0,
            Priority::Data,
            false,
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            &mut uncounted,
        );
        let walked = host.walk_lent(&mut walk).expect("the Request is read");
        assert_eq!(walked, (wire.len(), false), "read to its end");
        host.handed
    }

    /// A Query is handed once, its view let go of, to a host that takes one so, a kept one to that
    /// host's hand of a kept one; the CONTROL, a host that does not, is handed its view. Turned red
    /// by a walk that hands the Query it left twice or not at all (`LentRecords::asked_read`), by one that
    /// asks no `takes_asks`, and by a place that keeps the view (`AskPlace::leave`).
    #[cfg(wz_asked_requests)]
    #[test]
    fn a_query_is_handed_as_what_it_asks_to_a_host_that_takes_one_so() {
        let query = crate::request_build::laid_out::literal(5, "demo/sent");
        assert_eq!(
            asked_of(true, &query, Some("demo/sent")),
            [(false, query.to_vec(), false)],
            "its view is let go of"
        );
        assert_eq!(
            asked_of(false, &query, Some("demo/sent")),
            [(true, query.to_vec(), false)],
            "CONTROL: a host that reads the view is handed it"
        );
        let mut room = crate::driver_loop::AskRoom::new();
        let mut host = Asking::new(true, Some("demo/resolved"), &mut room);
        host.walk_lent(&mut LentWalk::kept(
            &query,
            &"demo/resolved",
            true,
            Priority::Data,
        ))
        .expect("the kept query is read");
        assert_eq!(host.handed, [(false, query.to_vec(), true)]);
    }

    /// A record left for its host is lent to it where it lies, in the room and in no frame of the hand,
    /// a kept Request told as one and an answer as a Request is. Turned red by a hand of a copy
    /// (`AskPlace::hand_request`, `AskPlace::hand_answer`), which would lie under the callback.
    #[cfg(wz_asked_requests)]
    #[test]
    fn a_record_left_is_lent_where_it_lies() {
        use crate::driver_loop::{AskPlace, AskRoom, InPlaceRecord};

        struct Lent {
            room: core::ops::Range<usize>,
            place: Option<AskPlace>,
            handed: Vec<(RecordKind, bool)>,
        }

        impl EventSink for Lent {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {}

            fn record_left(&mut self, record: &InPlaceRecord<'_, '_>, kept: bool) {
                let at = core::ptr::from_ref(record).addr();
                assert!(self.room.contains(&at), "the record handed is a copy");
                self.handed.push((record.kind(), kept));
            }

            fn takes_asks(&self) -> bool {
                true
            }

            fn ask_place(&mut self) -> Option<&mut AskPlace> {
                self.place.as_mut()
            }

            fn hand_asked(&mut self) {
                if let Some(mut place) = self.place.take() {
                    place.hand(self);
                    self.place = Some(place);
                }
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        let query = crate::request_build::laid_out::literal(5, "demo/sent");
        let mut room = AskRoom::new();
        let place = core::ptr::NonNull::from(&mut room);
        let at = place.addr().get();
        let mut host = Lent {
            room: at..at.saturating_add(size_of::<AskRoom>()),
            // SAFETY: `hand_asked` hands what is left whenever it is asked, and the room outlives the
            // host and is reached by nothing else.
            place: Some(unsafe { AskPlace::under_walk(place) }),
            handed: Vec::new(),
        };
        host.walk_lent(&mut LentWalk::kept(
            &query,
            &"demo/resolved",
            true,
            Priority::Data,
        ))
        .expect("the kept query is read");
        #[allow(unused_mut)]
        let mut wire = query.to_vec();
        #[cfg(wz_asked_replies)]
        wire.extend_from_slice(
            &crate::response_final_build::build_response_final(6, crate::sample::QosLevel::DEFAULT)
                .try_as_borrowed()
                .expect("a view")
                .encode_to_vec(),
        );
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
        let mut walk = LentWalk::new(
            crate::ext_admit::ChainRules::PICO,
            &wire,
            true,
            0,
            Priority::Data,
            false,
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            &mut uncounted,
        );
        host.walk_lent(&mut walk).expect("the records are read");
        assert_eq!(
            host.handed,
            [
                (RecordKind::Request, true),
                (RecordKind::Request, false),
                #[cfg(wz_asked_replies)]
                (RecordKind::ResponseFinal, false),
            ]
        );
    }

    /// A reply is handed once, its view let go of, and the end of a request's replies after it, to a
    /// host that takes what it asks so; the CONTROL, a host that does not, is handed the reply's
    /// view. A reply the lent form does not represent, one that carries a timestamp stack, and one of
    /// a body no get is handed are handed their view by both, but for a build with no owned
    /// projection to make of it, whose host is handed their id. Each is of its own kind and id
    /// whichever way it is handed, and none but an error tells one. Turned red by a
    /// walk that hands a reply it left twice or not at all (`LentRecords::asked_read`), by a kind
    /// `is_left` passes over, by a place that hands a reply its view (`AskPlace::hand`), and by one
    /// that leaves a reply it could not read whole as what it says (`AskPlace::leave`).
    #[cfg(all(wz_asked_replies, feature = "query-reply"))]
    #[test]
    fn a_reply_is_handed_as_what_it_says_to_a_host_that_takes_one_so() {
        use crate::driver_loop::{AskPlace, AskRoom, InPlaceRecord, OwedToProjection};

        struct Answered {
            place: Option<AskPlace>,
            handed: Vec<(RecordKind, u32, bool)>,
        }

        impl EventSink for Answered {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {}

            fn record(&mut self, record: InPlaceRecord<'_, '_>) {
                let ends = record.response_final().map(|end| end.request_id);
                let id = record.response_id().or(ends).expect("a reply or its end");
                assert!(record.is_reply());
                assert!(!record.tells_error(), "none of these is an error");
                self.handed
                    .push((record.kind(), id, record.response().is_some()));
            }

            fn takes_asks(&self) -> bool {
                self.place.is_some()
            }

            fn ask_place(&mut self) -> Option<&mut AskPlace> {
                self.place.as_mut()
            }

            fn hand_asked(&mut self) {
                // Taken out for the hand, which a record handed inside it would find gone.
                if let Some(mut place) = self.place.take() {
                    place.hand(self);
                    self.place = Some(place);
                }
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        let key = crate::wire_key::WireKey::literal("demo/a").expect("a literal key");
        let mut wire = crate::response_build::ResponseReplyBuilder::new(5, key, b"v")
            .build()
            .expect("build")
            .try_as_borrowed()
            .expect("a view")
            .encode_to_vec();
        #[cfg(feature = "pubsub-ts-stack")]
        {
            use crate::ts_stack::{point, TsStack};
            let key = crate::wire_key::WireKey::literal("demo/a").expect("a literal key");
            let mut stack = TsStack::new(point::SEND);
            stack.record(point::SEND, alloc::vec![5, 6], false);
            wire.extend_from_slice(
                &crate::response_build::ResponseReplyBuilder::new(7, key, b"v")
                    .ts_stack(&stack)
                    .build()
                    .expect("build")
                    .try_as_borrowed()
                    .expect("a view")
                    .encode_to_vec(),
            );
        }
        // Id 8, key id 5, and a body of a tag no Response names, read as a Reply of one byte.
        wire.extend_from_slice(&[0x1b, 8, 5, 0x06, 0x01, 1, b'd']);
        wire.extend_from_slice(
            &crate::response_final_build::build_response_final(6, crate::sample::QosLevel::DEFAULT)
                .try_as_borrowed()
                .expect("a view")
                .encode_to_vec(),
        );
        for takes in [true, false] {
            let mut room = AskRoom::new();
            let place = core::ptr::NonNull::from(&mut room);
            let mut host = Answered {
                // SAFETY: `hand_asked` hands what is left whenever it is asked, and the room
                // outlives the host and is reached by nothing else.
                place: takes.then(|| unsafe { AskPlace::under_walk(place) }),
                handed: Vec::new(),
            };
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
            let mut walk = LentWalk::new(
                crate::ext_admit::ChainRules::PICO,
                &wire,
                true,
                0,
                Priority::Data,
                false,
                #[cfg(all(feature = "transport-stats", feature = "alloc"))]
                &mut uncounted,
            );
            let walked = host.walk_lent(&mut walk).expect("both are read");
            assert_eq!(walked, (wire.len(), false), "read to its end");
            assert_eq!(
                host.handed,
                [
                    (RecordKind::Response, 5, !takes),
                    #[cfg(feature = "pubsub-ts-stack")]
                    (RecordKind::Response, 7, !takes || OwedToProjection::BUILT),
                    (RecordKind::Response, 8, !takes || OwedToProjection::BUILT),
                    (RecordKind::ResponseFinal, 6, false)
                ],
                "takes {takes}"
            );
        }
    }

    /// A Request whose body is a Put is handed with its view, off which its subscribers are lent the
    /// publication, to a host that takes a Query as what it asks too, and once. Turned red by a
    /// view let go of before the hand of a Request that carries no Query (`AskPlace::leave`).
    #[cfg(all(wz_asked_requests, wz_request_publication))]
    #[test]
    fn a_publications_request_is_handed_with_its_view() {
        // Header (mid 0x1C, M set), id 7, key id 5; then a Put of one byte.
        let put = [0x5C, 0x07, 0x05, 0x01, 0x01, b'v'];
        assert_eq!(asked_of(true, &put, None), [(true, put.to_vec(), false)]);
    }

    /// The records of a batch its host holds itself (`lend_batch`) are handed under their read, a
    /// Query as what it asks with its view: that lend has no caller who hands one left. Turned red
    /// by a Request left there for a hand that never comes (`report_lent_record`).
    #[cfg(wz_asked_requests)]
    #[test]
    fn a_query_of_a_batch_its_host_holds_is_handed_under_its_read() {
        let query = crate::request_build::laid_out::literal(5, "demo/sent");
        let mut room = crate::driver_loop::AskRoom::new();
        let mut host = Asking::new(true, Some("demo/sent"), &mut room);
        crate::driver_loop::lend_batch(
            crate::ext_admit::ChainRules::BUILD,
            &query,
            true,
            0,
            Priority::Data,
            &mut host,
        )
        .expect("the batch is read");
        assert_eq!(host.handed, [(true, query.to_vec(), false)]);
    }

    /// A host that keeps no Request ([`EventSink::keeps_requests`]).
    #[derive(Default)]
    struct KeepsNone(Telling);

    impl EventSink for KeepsNone {
        fn event(&mut self, _event: IterationEvent<'_, '_>) {}

        fn record(&mut self, record: crate::driver_loop::InPlaceRecord<'_, '_>) {
            self.0.record(record);
        }

        fn keeps_requests(&self) -> bool {
            false
        }

        fn kept_request(&mut self, record: crate::driver_loop::InPlaceRecord<'_, '_>) {
            self.0.kept_request(record);
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    /// A host that keeps no Request is handed one read now as any other host is: as a record, and
    /// nothing as a kept one. Turned red by a lend that hands such a host no Request.
    #[test]
    fn a_host_that_keeps_no_request_is_handed_one_read_now() {
        let query = crate::request_build::laid_out::literal(5, "demo/sent");
        let mut host = KeepsNone::default();
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
        let mut walk = LentWalk::new(
            crate::ext_admit::ChainRules::PICO,
            &query,
            true,
            0,
            Priority::Data,
            false,
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            &mut uncounted,
        );
        let walked = host.walk_lent(&mut walk).expect("the query is read");
        assert_eq!(walked, (query.len(), false), "read to its end");
        assert_eq!(
            (host.0.kept.as_slice(), host.0.read.as_slice()),
            (&[][..], &[RecordKind::Request][..])
        );
    }

    /// A kept Request lent to a host that says it keeps none is a fault of the host's build, told
    /// where assertions are on: it would be dispatched under the key it was sent with, which its
    /// peer may have let go of since. Turned red by a lend that passes the kept key by unsaid
    /// (`LentRecords::kept_key`).
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "a host that keeps no Request is lent a kept one")]
    fn a_kept_request_lent_to_a_host_that_keeps_none_is_told() {
        let query = crate::request_build::laid_out::literal(5, "demo/sent");
        let _ = KeepsNone::default().walk_lent(&mut LentWalk::kept(
            &query,
            &"demo/resolved",
            true,
            Priority::Data,
        ));
    }
}
