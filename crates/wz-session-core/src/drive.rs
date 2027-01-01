// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Stage 3 — runtime-agnostic drive-loop dispatch core.
//!
//! `dispatch_datagram` reads one datagram a link lends where it lies and drives the
//! engine-free session FSM, handing each record and outcome to the caller's sink as it is
//! read. Generic over `R: SessionRuntime` / `T: TimeSource` so every runtime's loop dispatches
//! through the same SSOT.
//!
//! `dispatch_datagram_reassembling` stages each `Fragment` into the const-generic reassembly
//! pool where its datagram lies and walks a completed chain where it is staged;
//! generic over the pool dims + runtime so the AP (32/65536) and MCU (4/4096)
//! profiles share one ingest path. The peer ZID (the §2.3 chain key) is copied
//! out of the session's facts (`remote_peer_zid`) before the pool is driven,
//! so the pool's machine never runs under the facts' lock.

use wz_runtime_core::TimeSource;

#[cfg(feature = "codec-frame")]
use crate::unicast_rx::RxReassembly;

use crate::driver_loop::DriverLoopOutcome;
use crate::lease::LeaseCheckOutcome;
#[cfg(feature = "transport-keepalive")]
use crate::link::BoxedLinkDriver;
use crate::link::{SessionRuntime, UnitFrame};
use crate::session_actions::{SessionActionsBinding, SessionLinkActions, SESSION_HOST_REALIZATION};
use crate::session_fsm_unicast::{
    SessionFsmUnicastActions, SessionFsmUnicastMachine, SessionFsmUnicastPolicy,
};
#[cfg(all(feature = "codec-frame", feature = "transport-lowlatency"))]
use wz_codecs::wire_const;

/// Count one record the in-place walk lent, by its class read off the record as it was decoded
/// (`network_message::RecordClass`): the received network message counters and the payload
/// observer, by upstream's rules.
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

/// R2825 — count one received TRANSPORT message, on the JSON counters and on
/// the receiving link's registry cell: one per message decoded out of a unit,
/// as upstream's batch walk counts
/// (`io/zenoh-transport/src/unicast/universal/rx.rs` @ `stats.inc_transport_message(zenoh_stats::Rx, 1);`).
///
/// `resource-snapshot` — the same message is spaced from the one before it on the
/// session's own clock, so the two instruments count the same messages from one seam
/// and cannot disagree about which they are.
/// Either feature alone puts the seam in the build, where the build reads frames or lean
/// batches, the only units it is called for; with both off it is absent.
#[cfg(all(
    any(feature = "transport-stats", feature = "resource-snapshot"),
    any(feature = "codec-frame", feature = "transport-lowlatency")
))]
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
/// the outcome names the cause: what a loop does with a link that reports itself lost (a
/// `LinkEvent::Lost`, or a stream link closed under a build with no allocator).
pub fn dispatch_link_lost<R: SessionRuntime, T: TimeSource>(
    engine: &mut SessionEngine<R, T>,
    cause: crate::link::LostCause,
    sink: &mut dyn crate::driver_loop::EventSink,
) -> DriverLoopOutcome {
    // A Close goes only over a session that is up: a handshake or a close under way ends quiet.
    let state = engine.get_current_state();
    let up = state == crate::session_fsm_unicast::SessionFsmUnicastState::Established;
    let actions = engine.policy().actions();
    let told = cause.link_cause();
    #[cfg(feature = "call-cause")]
    let told = told_in(state, told);
    actions.note_end_cause(told);
    let event = failing_event(
        actions.params(),
        up && cause.may_tell_peer(),
        crate::session_fsm_unicast::SessionFsmUnicastEvent::LinkLost,
    );
    step_session(engine, event, sink);
    DriverLoopOutcome::LinkLost(cause)
}

/// The link a dial waited for was not made, `cause` being why: the session's machine is told it is
/// lost. No message of the session's left over it, so its handshake ended unanswered, as one whose
/// link is never made does.
pub fn link_not_made<R: SessionRuntime, T: TimeSource>(
    engine: &mut SessionEngine<R, T>,
    cause: crate::link::LostCause,
    sink: &mut dyn crate::driver_loop::EventSink,
) {
    #[cfg(feature = "call-cause")]
    engine.policy().actions().note_end(
        cause.link_cause(),
        crate::transport_refusal::HandshakeLoss::Unanswered,
    );
    #[cfg(not(feature = "call-cause"))]
    let _ = cause;
    step_session(
        engine,
        crate::session_fsm_unicast::SessionFsmUnicastEvent::LinkLost,
        sink,
    );
}

/// The one place a failure of the link under a session is told to its machine: the event for a
/// link this end lets go of, `quiet` being the one that writes nothing (`link.lost`, the
/// session's own lease's end included, or `peer.close` for a Close its peer sent). `link.failing` where the session's
/// `loss-close` policy owes the peer a Close and the link can still take one (`writable`): any
/// session under `every-session`, and a client's under `client-sessions`, as zenoh-pico's
/// client closes its transport with EXPIRED on every failure of its lease and read tasks
/// (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
/// `_z_unicast_transport_close(ztu, _Z_CLOSE_EXPIRED);`) and its peer lets an expired peer go
/// with nothing sent; `quiet` otherwise, as zenoh ends a failed link
/// (`io/zenoh-transport/src/unicast/universal/link.rs` @ `self.link.close(None).await`). A build
/// without `lease-expiry-close` has no Close to write and raises `quiet` always.
fn failing_event<P: core::borrow::Borrow<crate::policy::SessionPolicy>, M>(
    params: &crate::session_init_params::SessionInitParams<P, M>,
    writable: bool,
    quiet: crate::session_fsm_unicast::SessionFsmUnicastEvent,
) -> crate::session_fsm_unicast::SessionFsmUnicastEvent {
    if crate::close_reason::LEASE_EXPIRY_CLOSES && writable && params.loss_tells_peer() {
        crate::session_fsm_unicast::SessionFsmUnicastEvent::LinkFailing
    } else {
        quiet
    }
}

/// The link under a session is open: the FSM is told, which is what a `LinkEvent::Ready` says.
pub fn dispatch_link_ready<R: SessionRuntime, T: TimeSource>(
    engine: &mut SessionEngine<R, T>,
) -> DriverLoopOutcome {
    step_session(
        engine,
        crate::session_fsm_unicast::SessionFsmUnicastEvent::LinkOpened,
        // A link that opens has no other writer yet.
        &mut crate::driver_loop::Unread,
    );
    DriverLoopOutcome::AdvancedFsm
}

/// The session a unit is read for and the gates of the peer it is judged by: the session's actions
/// and what the row its link lies in keeps of that peer (`crate::peer_row::PeerRow::common`), or
/// what a transport with no row keeps of it beside the session. Lent together to every step of a
/// unit's read, which judges with both.
pub struct ReadFor<'a, R: SessionRuntime, T: TimeSource> {
    /// The session the unit is read for.
    pub actions: &'a SessionLinkActions<R, T>,
    /// The gates of the session's peer.
    pub peer: &'a crate::peer_row::PeerCommon<R::Word>,
}

impl<'a, R: SessionRuntime, T: TimeSource> ReadFor<'a, R, T> {
    /// The read for `actions`, judged by `peer`'s gates.
    #[inline(always)]
    pub fn new(
        actions: &'a SessionLinkActions<R, T>,
        peer: &'a crate::peer_row::PeerCommon<R::Word>,
    ) -> Self {
        Self { actions, peer }
    }
}

impl<R: SessionRuntime, T: TimeSource> Clone for ReadFor<'_, R, T> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}

impl<R: SessionRuntime, T: TimeSource> Copy for ReadFor<'_, R, T> {}

/// The checks a transport message that maps to an event of the session's machine passes before
/// the engine takes it: a handshake message out of its step, the admission of an accepted
/// handshake, the merges and refusals of its extensions, the node's say on the link, judged for
/// the reader of a unit that is not a `Frame` (`read_control_in_place`). `chain` is the
/// extension chain beside the message's facts, an Init's or an Open's and empty for any other
/// message. The event the engine is to take is handed back in `to_engine`; the engine is read
/// here, never driven. Inlined into the reader, so its frame holds what the judgement holds.
#[cfg(wz_frame_admission)]
#[inline(always)]
// The engine's state is read only by the handshake checks, which a build without the Init body
// has none of.
#[cfg_attr(not(feature = "codec-init-body"), allow(unused_variables))]
fn decide_admitted<'f, R: SessionRuntime, T: TimeSource, C: crate::inbound::ExtChainRead<'f>>(
    event: crate::session_fsm_unicast::SessionFsmUnicastEvent,
    facts: &crate::inbound::ControlFacts<'_>,
    chain: C,
    to_engine: &mut Option<crate::session_fsm_unicast::SessionFsmUnicastEvent>,
    read_for: ReadFor<'_, R, T>,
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
    // A handshake message reaches this only as the one the link's step awaits
    // ([`crate::link_step`], read in `dispatch_unit`): below, an InitAck is the initiator's awaited
    // InitAck, and so are the other three theirs.
    // The peer's chain is read once for every reader below: its patch level and its region
    // identity off an Init as one walk answers them (some for every Init; a chain read where it
    // lies answers what the walk of its read found). The readers of the extensions a build
    // negotiates walk the entries the chain yields (`chain.entries()`), where they lie, and
    // nothing of the chain is copied for them.
    #[cfg(feature = "codec-init-body")]
    let (peer_patch, peer_region) = match facts {
        crate::inbound::ControlFacts::Init(_) => {
            let (patch, region) = chain.patch_and_region();
            (Some(patch), Some(region))
        }
        _ => (None, None),
    };
    // R311il — §2.7 dispatcher admission pre-classify. The
    // accept-side caps (half-open + token bucket on
    // init_syn; cookie HMAC on open_syn) depend on HOST
    // state, not on the triggering frame's wire payload, so
    // the engine-free FSM carries no `cond=` for them — the
    // dispatcher evaluates admission and injects the event
    // only when it passes. A denied InitSyn drops silently: no
    // Close frame, no FSM advance (anti-amplification per the
    // §2.7 trust-class matrix). A denied OpenSyn is answered as
    // `handshake-stray-message` says, below. Engine-free successor
    // of the retired Lua `cond="cookie_valid()"` transition guard.
    let admit = match event {
        // A build with no accept side has neither event (the session machine states
        // that gate), no cookie to verify and no handshake to admit: a peer's InitSyn
        // or OpenSyn maps to no event there, and `None` below drops it. Naming
        // `cookie_valid` only under the accept feature is also what leaves the cookie
        // decoder and its HMAC out of an initiator-only image.
        #[cfg(feature = "session-unicast-accept")]
        E::InitSynReceived => {
            read_for.actions.half_open_cap_available() && read_for.actions.accept_rate_token()
        }
        #[cfg(feature = "session-unicast-accept")]
        E::OpenSynReceived => read_for.actions.cookie_valid(),
        _ => true,
    };
    if !admit {
        // An OpenSyn whose cookie is refused in the step that awaits it is judged as a message
        // out of its step, so under `fail` the attempt ends INVALID as upstream's acceptor answers
        // an unknown cookie (`io/zenoh-transport/src/unicast/establishment/accept.rs` @
        // `"Rejecting OpenSyn on: {}. Unknown cookie."`). The Close amplifies nothing: it is
        // shorter than the OpenSyn it answers and goes back over a link that already took this
        // node's InitAck.
        #[cfg(all(feature = "session-unicast-accept", feature = "codec-open-body"))]
        if matches!(event, E::OpenSynReceived) {
            return refuse_awaited(
                E::FramingError,
                DriverLoopOutcome::HandshakeStrayRejected,
                to_engine,
                read_for.actions,
            );
        }
        return DriverLoopOutcome::SideEffectOnly;
    }
    // Refused before anything of it is recorded (`SessionLinkActions::admit_init_with`, below), so
    // the patch `min()` there never sees a level the session refuses. After the admission gate, as
    // an InitSyn that gate turns away is dropped with no word.
    #[cfg(feature = "codec-init-body")]
    if let crate::inbound::ControlFacts::Init(init) = facts {
        let refused = refused_init(init, peer_patch.unwrap_or_default(), read_for.actions);
        if let Some((event, outcome)) = refused {
            return refuse_awaited(event, outcome, to_engine, read_for.actions);
        }
    }
    // An InitSyn of another protocol version is refused before any
    // of its fields is negotiated, as upstream refuses it before
    // reading the resolution (`DriverLoopOutcome::InitSynVersionRejected`).
    // After the admission gate, so an InitSyn over the half-open
    // cap or the rate limit is still dropped silently rather than
    // answered with a Close: the anti-amplification rule outranks
    // the courtesy of saying why.
    #[cfg(all(feature = "codec-init-body", feature = "session-unicast-accept"))]
    if let crate::inbound::ControlFacts::Init(crate::inbound::InitFacts {
        is_ack: false,
        version,
        ..
    }) = facts
    {
        if *version != wz_codecs::wire_const::PROTOCOL_VERSION {
            *to_engine = Some(E::FramingError);
            return DriverLoopOutcome::InitSynVersionRejected { version: *version };
        }
    }
    // An Init of this node's own zid is a link of the node to itself, whichever side dialled it:
    // it holds no peer, and what the node declared would reach it as a peer's. Upstream refuses it
    // once the Opens were exchanged (`io/zenoh-transport/src/unicast/manager.rs` @
    // `Attempt to establish transport to itself`); refused at the Init, no step of the handshake
    // is answered for it.
    #[cfg(feature = "codec-init-body")]
    if let crate::inbound::ControlFacts::Init(crate::inbound::InitFacts {
        zid: Some(zid), ..
    }) = facts
    {
        if *zid == read_for.actions.params.zid {
            *to_engine = Some(E::AdmissionToSelf);
            return DriverLoopOutcome::InitOfOwnZid;
        }
    }
    // The Init the step takes, admitted, is recorded here and nowhere else: the peer's zid, role
    // and sizing caps the checks and the effects below read, with its region and its patch level.
    //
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
    //
    // The region is judged before anything of the Init is recorded, and what is recorded is
    // recorded in one hold of the facts (`SessionLinkActions::admit_init_with`).
    #[cfg(feature = "codec-init-body")]
    if let (crate::inbound::ControlFacts::Init(init), Some(region), Some(patch)) =
        (facts, peer_region, peer_patch)
    {
        if !read_for.actions.admit_init_with(init, region, patch) {
            *to_engine = Some(E::EstablishmentExtRejected);
            return DriverLoopOutcome::InitRegionRejected;
        }
        // Whether the peer holds the build's key table, off every admitted Init as the patch level
        // is: a later Init of the handshake is the one that stands. Apart from the hold above, as
        // a reader between the two finds the table not agreed, which names keys as a link without
        // one does.
        #[cfg(feature = "static-key-ids")]
        read_for
            .actions
            .admit_peer_key_table(chain.key_table_digest());
        // What the peer says of the dictionary it was opened with, likewise: before it is taken the
        // link's form alone says whether the peer holds this node's.
        #[cfg(feature = "shared-key-ids")]
        read_for
            .actions
            .admit_peer_dictionary(chain.dictionary_digest());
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
    // the facts (`admit_open_ack`).
    //
    // A build without `handshake-regions` reads no bound off either Open: the chain answers none,
    // so an OpenSyn has nothing to refuse and an OpenAck takes none. A session whose link does not
    // read the regions (`reads_handshake_regions`) passes the entry over as such a build does.
    #[cfg(all(
        feature = "codec-open-body",
        feature = "session-unicast-accept",
        feature = "handshake-regions"
    ))]
    if let crate::inbound::ControlFacts::Open(crate::inbound::OpenFacts { is_ack: false, .. }) =
        facts
    {
        if !read_for
            .actions
            .admit_read_peer_remote_bound(chain.remote_bound())
        {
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
        if !read_for.actions.admit_open_ack(
            read_for.peer,
            *lease,
            *initial_sn,
            chain.remote_bound(),
        ) {
            *to_engine = Some(E::EstablishmentExtRejected);
            return DriverLoopOutcome::OpenRemoteBoundRejected;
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
        read_for
            .actions
            .admit_open_syn(read_for.peer, *lease, *initial_sn);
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
        read_for.actions.negotiate_lowlatency_against_peer(
            crate::extlowlatency::peer_offered_lowlatency(chain.entries()),
        );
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
        read_for
            .actions
            .negotiate_qos_against_peer(crate::extqos::peer_offered_qos(chain.entries()));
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
        if let Err(err) = read_for
            .actions
            .negotiate_qos_link_against_peer(*is_ack, chain.entries())
        {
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
        read_for.actions.negotiate_compression_against_peer(
            crate::extcompression::peer_offered_compression(chain.entries()),
        );
    }
    // session-extshm — the same `&=` merge for the SHM
    // capability (the scoped unit-ext negotiation) on every
    // admitted Init frame, BEFORE the InitAck reflect.
    #[cfg(all(feature = "session-extshm", feature = "codec-init-body"))]
    if let crate::inbound::ControlFacts::Init(_) = facts {
        read_for
            .actions
            .negotiate_shm_against_peer(read_for.actions.shm_peer_offered(chain.entries()));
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
            read_for.actions.shm_recv_init_ack(chain.entries());
        } else {
            read_for.actions.shm_recv_init_syn(chain.entries());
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
            read_for.actions.shm_recv_open_ack(chain.entries())
        } else {
            read_for.actions.shm_recv_open_syn(chain.entries())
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
            }) => Some(
                read_for
                    .actions
                    .with_auth(|d| d.accept_recv_init_syn(chain.entries())),
            ),
            #[cfg(feature = "codec-init-body")]
            crate::inbound::ControlFacts::Init(crate::inbound::InitFacts {
                is_ack: true, ..
            }) => Some(
                read_for
                    .actions
                    .with_auth(|d| d.open_recv_init_ack(chain.entries())),
            ),
            #[cfg(feature = "codec-open-body")]
            crate::inbound::ControlFacts::Open(crate::inbound::OpenFacts {
                is_ack: false, ..
            }) => Some(
                // R2566 — the accept stage's OUTPUT is an identity,
                // and this is the seam that lands it. Assigned
                // unconditionally (including `None`) so a
                // re-handshake that authenticates nobody clears the
                // previous principal instead of leaving it readable.
                read_for
                    .actions
                    .with_auth(|d| d.accept_recv_open_syn(chain.entries()))
                    .map(|id| read_for.actions.set_peer_auth_id(id)),
            ),
            #[cfg(feature = "codec-open-body")]
            crate::inbound::ControlFacts::Open(crate::inbound::OpenFacts {
                is_ack: true, ..
            }) => Some(
                read_for
                    .actions
                    .with_auth(|d| d.open_recv_open_ack(chain.entries())),
            ),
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
            }) => read_for
                .actions
                .with_multilink(|d| d.accept_recv_init_syn(chain.entries())),
            #[cfg(feature = "codec-init-body")]
            crate::inbound::ControlFacts::Init(crate::inbound::InitFacts {
                is_ack: true, ..
            }) => read_for
                .actions
                .with_multilink(|d| d.open_recv_init_ack(chain.entries())),
            #[cfg(feature = "codec-open-body")]
            crate::inbound::ControlFacts::Open(crate::inbound::OpenFacts {
                is_ack: false, ..
            }) => read_for
                .actions
                .with_multilink(|d| d.accept_recv_open_syn(chain.entries())),
            #[cfg(feature = "codec-open-body")]
            crate::inbound::ControlFacts::Open(crate::inbound::OpenFacts {
                is_ack: true, ..
            }) => read_for
                .actions
                .with_multilink(|d| d.open_recv_open_ack(chain.entries())),
            _ => None,
        };
        if let Some(Err(e)) = ml {
            *to_engine = Some(E::EstablishmentExtRejected);
            return DriverLoopOutcome::AuthRejected(e);
        }
        // Latch the peer's captured ephemeral pubkey (no-op
        // when no dispatch / no key captured yet).
        read_for.actions.capture_multilink_pubkey();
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
        if !read_for
            .actions
            .init_ack_zid_acceptable(zid.as_deref().unwrap_or_default())
        {
            *to_engine = Some(E::FramingError);
            return DriverLoopOutcome::InitAckPeerMismatch;
        }
    }
    // The node's say on the link, asked while it is still being established
    // ([`crate::link_admission::LinkAdmission`]). The acceptor is asked before its OpenAck
    // is sent, as upstream asks it (`io/zenoh-transport/src/unicast/establishment/accept.rs`
    // @ `Do not send the OpenAck right now since we might still incur in MAX_LINKS error`).
    // The initiator is asked before its OpenSyn and again before it takes the OpenAck,
    // which upstream does not ask: it sends the OpenSyn on every InitAck from the node it
    // expected (`io/zenoh-transport/src/unicast/establishment/open.rs` @
    // `fsm.send_open_syn((&mut link_unicast, &mut state, osyn_in))`) and keeps two links
    // that crossed in one transport. The initiator's questions, and the acceptor's wait for a
    // dial of its node past its OpenSyn, are this node's extension
    // for one face per zid: they keep a link either end admitted from being closed by the
    // other, which the trait's documentation measures. A link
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
            }) => read_for.actions.link_admitted(zid.as_ref()),
            // Before the InitAck, as a listener with no face left refuses: a client of zenoh-pico
            // takes a Close in place of the OpenAck for an open link, finds it ended and dials
            // again with no pause (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
            // `// THIS LOG STRING USED IN TEST, change with caution`). The OpenSyn is asked again:
            // another handshake may have taken the last place meanwhile.
            #[cfg(all(
                feature = "link-capacity",
                feature = "codec-init-body",
                feature = "session-unicast-accept"
            ))]
            crate::inbound::ControlFacts::Init(crate::inbound::InitFacts {
                is_ack: false,
                zid,
                ..
            }) => read_for.actions.link_arrives(zid.as_ref()),
            #[cfg(all(feature = "codec-open-body", feature = "session-unicast-accept"))]
            crate::inbound::ControlFacts::Open(crate::inbound::OpenFacts {
                is_ack: false, ..
            }) => {
                // The zid is the one the InitSyn named. It is read by the
                // method, not here with `peer_zid()`: that copies it into a
                // `Vec`, one allocation per accepted handshake of every
                // build with a heap, guarded or not.
                read_for.actions.link_admitted_for_remote()
            }
            #[cfg(feature = "codec-open-body")]
            crate::inbound::ControlFacts::Open(crate::inbound::OpenFacts {
                is_ack: true, ..
            }) => read_for.actions.link_confirmed(),
            _ => true,
        };
        if !admitted {
            if !read_for.actions.link_has_row() {
                *to_engine = Some(crate::session_fsm_unicast::SessionFsmUnicastEvent::FramingError);
                // The Close says INVALID, which a frame the peer built wrong is closed with too.
                crate::diag_warn!(
                    target: crate::diag::LINK_TARGET,
                    "a link is refused in its handshake: the session holds as many links as it \
                     has room for"
                );
                return DriverLoopOutcome::LinkNoRoom;
            }
            // The machine stays where it awaits the OpenSyn, under the deadline it has there: the
            // link is answered (`answer_link_that_waited`) once the node's own dial ended.
            if read_for.actions.link_waits() {
                return DriverLoopOutcome::SideEffectOnly;
            }
            // Refused with no event for the machine: the Close that tells the peer is written by
            // the step that drives the session (`control_unit`), under what its sends are made
            // under, as the judgement drives nothing.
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
    // without `handshake-regions`, or a session whose link does not read
    // the regions, decides none and so announces none, as zenoh-pico's
    // Open carries none.
    #[cfg(all(
        feature = "codec-init-body",
        feature = "codec-open-body",
        feature = "handshake-regions"
    ))]
    {
        let sends_an_open = match facts {
            crate::inbound::ControlFacts::Init(crate::inbound::InitFacts {
                is_ack: true, ..
            }) => true,
            // The acceptor's Open, which only a build with the accepting role is handed here.
            #[cfg(feature = "session-unicast-accept")]
            crate::inbound::ControlFacts::Open(crate::inbound::OpenFacts {
                is_ack: false, ..
            }) => true,
            _ => false,
        };
        if sends_an_open {
            if let Err(why) = read_for.actions.decide_local_remote_bound() {
                *to_engine = Some(E::EstablishmentExtRejected);
                return DriverLoopOutcome::OpenLocalBoundUnplaceable(why);
            }
        }
    }
    // The reason of a Close that ends the handshake, which the machine's event does not carry, is
    // kept for the owner of the dial and for the program that asks why the endpoint is no link.
    #[cfg(feature = "codec-close")]
    if let crate::inbound::ControlFacts::Close { reason, .. } = facts {
        if !read_for.actions.is_established() {
            read_for.actions.note_peer_close(*reason);
        }
    }
    // The peer refused the link in its handshake with `MaxLinks`: it holds, or prefers,
    // another link to this node, which upstream logs at debug and goes on from, as it
    // is not a fault of either end
    // (`io/zenoh-transport/src/unicast/establishment/open.rs` @
    // `close::reason::MAX_LINKS => tracing::debug!`).
    // The FSM takes the Close, and the open reports what it reports for a link its own
    // node refused, [`DriverLoopOutcome::LinkRefused`], so that a connect whose link
    // the other end refused is told apart from one that failed. Only a link its node admits
    // (`SessionLinkActions::admits_link`) reads it so: a link of a session whose node does not
    // admit its links (a client's) and every link of a build without `link-admission` takes it
    // as any Close, as upstream's open does.
    #[cfg(all(
        feature = "link-admission",
        target_has_atomic = "ptr",
        feature = "codec-close"
    ))]
    if matches!(
        facts,
        crate::inbound::ControlFacts::Close { reason, .. }
            if *reason == crate::close_reason::CloseReason::MaxLinks as u8
    ) && !read_for.actions.is_established()
        && read_for.actions.admits_link()
    {
        *to_engine = Some(event);
        return DriverLoopOutcome::LinkRefused;
    }
    // A Close at session scope on an established session closes its transport whole, which
    // the face's departure tells apart from a link that is lost, as upstream does
    // (`io/zenoh-transport/src/unicast/universal/rx.rs` @
    // `fn handle_close(&self, link: &Link, _reason: u8, session: bool) -> ZResult<()> {`).
    #[cfg(all(feature = "codec-close", feature = "transport-closed-whole"))]
    if matches!(
        facts,
        crate::inbound::ControlFacts::Close { session: true, .. }
    ) && read_for.actions.is_established()
    {
        read_for.actions.note_closed_whole();
    }
    // A Close at session scope on an established session deletes the whole transport:
    // this link takes it as a peer Close, and the links beside it are told through the
    // session (see `SessionLinkActions::peer_deleted_transport`).
    #[cfg(all(feature = "transport-multilink", feature = "codec-close"))]
    if matches!(
        facts,
        crate::inbound::ControlFacts::Close { session: true, .. }
    ) && read_for.actions.is_established()
    {
        read_for.actions.peer_deleted_transport();
    }
    *to_engine = Some(event);
    DriverLoopOutcome::AdvancedFsm
}

/// Why the Init a step awaits is refused for what it says: the event that ends the attempt on it
/// and the outcome that names it, or `None` for one the session takes.
///
/// An InitAck may take no more than the InitSyn offered, in its patch level and in its resolutions
/// (of the two batch sizes the session uses the smaller), and the patch is judged first: zenoh-pico judges it last and answers its open by
/// the last it refused (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
/// `if (iam._body._init._patch <= ism._body._init._patch) {`). An Init of either side is then
/// refused whose stated batch holds no session (`SessionLinkActions::peer_batch_holds_session`),
/// a refusal neither upstream makes.
///
/// The sizes end the attempt with INVALID and the patch with GENERIC, the reasons zenoh gives a
/// resolution (`io/zenoh-transport/src/unicast/establishment/open.rs` @
/// `"Invalid FrameSN resolution on {}: {:?} > {:?}",`) and an extension.
/// A peer whose stated batch holds no Close is told by the link's end alone, no message going out
/// past the size its reader stated.
#[cfg(all(wz_frame_admission, feature = "codec-init-body"))]
fn refused_init<R: SessionRuntime, T: TimeSource>(
    init: &crate::inbound::InitFacts<'_>,
    peer_patch: u8,
    actions: &SessionLinkActions<R, T>,
) -> Option<(
    crate::session_fsm_unicast::SessionFsmUnicastEvent,
    DriverLoopOutcome,
)> {
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    let (told, outcome) = if init.is_ack && !actions.init_ack_patch_acceptable(peer_patch) {
        (
            E::EstablishmentExtRejected,
            DriverLoopOutcome::InitAckPatchRejected,
        )
    } else if init.is_ack && !actions.init_ack_caps_acceptable(init.s.map(|s| s.sn_res)) {
        (E::FramingError, DriverLoopOutcome::InitAckCapsRejected)
    } else if !actions.peer_batch_holds_session(init) {
        (E::FramingError, DriverLoopOutcome::InitBatchTooSmall)
    } else {
        return None;
    };
    let takes_close = init
        .s
        .is_none_or(|s| usize::from(s.batch_size) >= actions.close_bytes());
    Some((if takes_close { told } else { E::LinkLost }, outcome))
}

/// Refuse the message the link's step awaits for what it carries ([`crate::link_step::judge_refused`]):
/// `event` for the engine and `outcome` under `fail`, and over a link that brings each message
/// once whatever the policy; elsewhere the message dropped with nothing of it recorded, the step
/// waiting on for one it takes, under `ignore`.
#[cfg(all(
    wz_frame_admission,
    any(
        feature = "codec-init-body",
        all(feature = "session-unicast-accept", feature = "codec-open-body")
    )
))]
fn refuse_awaited<R: SessionRuntime, T: TimeSource>(
    event: crate::session_fsm_unicast::SessionFsmUnicastEvent,
    outcome: DriverLoopOutcome,
    to_engine: &mut Option<crate::session_fsm_unicast::SessionFsmUnicastEvent>,
    actions: &SessionLinkActions<R, T>,
) -> DriverLoopOutcome {
    use crate::link_step::{judge_refused, Verdict};
    let policy = actions.params.policy.handshake_stray_message();
    if judge_refused(policy, actions.link.brings_each_once()) == Verdict::Reject {
        note_refused(&outcome, actions);
        *to_engine = Some(event);
        return outcome;
    }
    DriverLoopOutcome::HandshakeStrayIgnored
}

/// Tell the session its handshake ended on an answer this end refused, where `outcome` names one
/// the reason of its Close does not say apart: an InitAck past the sizes or the patch offered, and a
/// message out of its step. Told before the machine is handed the end, whose own cause then finds
/// it told; any other outcome tells nothing here.
#[cfg(feature = "codec-frame")]
fn note_refused<R: SessionRuntime, T: TimeSource>(
    outcome: &DriverLoopOutcome,
    actions: &SessionLinkActions<R, T>,
) {
    use crate::transport_refusal::HandshakeLoss;
    let how = match outcome {
        #[cfg(feature = "codec-init-body")]
        DriverLoopOutcome::InitAckCapsRejected | DriverLoopOutcome::InitBatchTooSmall => {
            HandshakeLoss::SizesRefused
        }
        #[cfg(feature = "codec-init-body")]
        DriverLoopOutcome::InitAckPatchRejected => HandshakeLoss::PatchRefused,
        DriverLoopOutcome::HandshakeStrayRejected => HandshakeLoss::MessageRefused,
        _ => return,
    };
    actions.note_end(answer_refused(), how);
}

/// Why a link goes whose handshake this end ended over what the peer sent: an answer it refused,
/// and another failure in a build that tells no such kind (`call-cause`).
#[cfg(any(feature = "call-cause", feature = "codec-frame"))]
const fn answer_refused() -> crate::link::LinkCause {
    use crate::link::{LinkCause, LinkCauseKind};
    let kind = if cfg!(feature = "call-cause") {
        LinkCauseKind::AnswerRefused
    } else {
        LinkCauseKind::Other
    };
    LinkCause::new(kind, 0)
}

/// `cause` as an end of the session in `state` is told it: what the peer sent that this end could
/// not take is an answer it refused while the handshake runs, and the end of a link that stood after.
#[cfg(feature = "call-cause")]
fn told_in(
    state: crate::session_fsm_unicast::SessionFsmUnicastState,
    cause: crate::link::LinkCause,
) -> crate::link::LinkCause {
    use crate::session_fsm_unicast::SessionFsmUnicastState as S;
    if cause.kind == crate::link::LinkCauseKind::Protocol
        && !matches!(state, S::Established | S::Closing | S::Closed)
    {
        answer_refused()
    } else {
        cause
    }
}

/// Whether `unit`, which came in the step `step`, is another session's of the same two addresses, by the
/// tag it says or does not (`SessionLinkActions::hears`): it is counted as any transport message is,
/// and its datagram passed over whole with nothing of it recorded, not even as a sign of the peer's
/// life.
#[cfg(all(feature = "codec-frame", feature = "datagram-close-tag"))]
fn of_another_session<R: SessionRuntime, T: TimeSource>(
    step: crate::link_step::LinkStep,
    unit: &[u8],
    actions: &SessionLinkActions<R, T>,
) -> bool {
    if actions.hears(step, unit) {
        return false;
    }
    crate::diag_debug!(
        target: crate::diag::LINK_TARGET,
        "a message of another session of the same addresses passed over, from {}",
        crate::diag::PeerId(actions.peer_session_zid().as_deref())
    );
    #[cfg(any(feature = "transport-stats", feature = "resource-snapshot"))]
    note_rx_transport_message(actions);
    true
}

/// The verdict of the link's step on a unit that reaches a session that is not open, judged off
/// its header before anything of it is read ([`crate::link_step::judge`]): `None` for the message
/// the step takes, which is read as any unit, and otherwise what [`control_unit`] tells and steps
/// for it. Whatever follows a message the step does not take is passed over with it: a step of the
/// establishment is one message, and upstream reads one of a batch there.
#[cfg(feature = "codec-frame")]
#[inline(always)]
fn step_verdict<R: SessionRuntime, T: TimeSource>(
    step: crate::link_step::LinkStep,
    unit: &[u8],
    actions: &SessionLinkActions<R, T>,
) -> Option<(
    DriverLoopOutcome,
    Option<crate::session_fsm_unicast::SessionFsmUnicastEvent>,
    usize,
)> {
    use crate::link_step::{judge, LinkStep, Message, Verdict};
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    #[cfg(feature = "datagram-close-tag")]
    if of_another_session(step, unit, actions) {
        return Some((DriverLoopOutcome::HandshakeStrayIgnored, None, unit.len()));
    }
    let policy = actions.params.policy.handshake_stray_message();
    let got = Message::of_header(unit.first().copied());
    let verdict = judge(step, got, policy);
    if matches!(step, LinkStep::Awaits(_)) && got != Message::Close {
        actions.forget_close_of_one_try();
    }
    // The Init the step took, which the network brought twice, or whose answer it lost: no message
    // out of its step, so no value of the policy judges it.
    let repeated = matches!(step, LinkStep::Awaits(_))
        && verdict != Verdict::Pass
        && actions.is_init_repeated(unit);
    #[cfg(all(feature = "codec-init-body", feature = "session-unicast-accept"))]
    let asked_again = repeated && got == Message::InitSyn;
    // Read as the first was, for its answer to be written of it (`control_unit`).
    #[cfg(all(feature = "codec-init-body", feature = "session-unicast-accept"))]
    if asked_again && actions.answers_by_init() {
        return None;
    }
    let (outcome, decided) = match verdict {
        Verdict::Pass => {
            if matches!(got, Message::InitSyn | Message::InitAck) {
                actions.note_init(unit);
                #[cfg(all(wz_held_answer, wz_frame_admission))]
                if crate::session_actions::HELD_ANSWER_SLOTS != 0 {
                    actions.note_answered_init(unit);
                }
            }
            return None;
        }
        // The peer of an acceptor may wait for the answer yet; an initiator's has an OpenSyn to read,
        // and asks it for nothing by its InitAck.
        #[cfg(all(feature = "codec-init-body", feature = "session-unicast-accept"))]
        _ if asked_again && actions.fixed_cookie() && actions.answer_init_again() => {
            (DriverLoopOutcome::HandshakeStrayReplayed, None)
        }
        Verdict::Reject if repeated => (DriverLoopOutcome::HandshakeStrayIgnored, None),
        Verdict::Reject => {
            // Told ahead of `note_refused`, which says of the outcome alone that it is a message out
            // of its step: the first told is kept.
            if matches!(got, Message::Data | Message::KeepAlive) {
                use crate::transport_refusal::HandshakeLoss;
                let how = match step {
                    LinkStep::Awaits(Message::OpenAck) => Some(HandshakeLoss::OpenAckLost),
                    // Over a stream such a message is the answer of the node dialled: the stream is
                    // this dial's alone.
                    LinkStep::Awaits(Message::InitAck) if !actions.link.brings_each_once() => {
                        Some(HandshakeLoss::SessionHeld)
                    }
                    _ => None,
                };
                if let Some(how) = how {
                    actions.note_end(answer_refused(), how);
                }
            }
            (
                DriverLoopOutcome::HandshakeStrayRejected,
                Some(E::FramingError),
            )
        }
        Verdict::Drop if step == LinkStep::Shut => (DriverLoopOutcome::SideEffectOnly, None),
        Verdict::Drop => (DriverLoopOutcome::HandshakeStrayIgnored, None),
        Verdict::Replay => (replay_held_answer(unit, actions), None),
    };
    #[cfg(any(feature = "transport-stats", feature = "resource-snapshot"))]
    note_rx_transport_message(actions);
    note_refused(&outcome, actions);
    Some((outcome, decided, unit.len()))
}

/// Send the held establishment answer again, for a peer that sent `init`, the Init it answers,
/// again. Another Init in the same step (of another node, or offering something else) is one that
/// answer was not made for: it is dropped as any message the step does not take.
#[cfg(feature = "codec-frame")]
fn replay_held_answer<R: SessionRuntime, T: TimeSource>(
    init: &[u8],
    actions: &SessionLinkActions<R, T>,
) -> DriverLoopOutcome {
    // A build that writes neither answer holds none, so it has nothing to send again.
    #[cfg(all(wz_held_answer, wz_frame_admission))]
    match actions.repeats_answered_init(init) {
        Some(false) => return DriverLoopOutcome::HandshakeStrayIgnored,
        Some(true) if actions.resend_held_answer() => {
            return DriverLoopOutcome::HandshakeStrayReplayed;
        }
        _ => {}
    }
    #[cfg(not(all(wz_held_answer, wz_frame_admission)))]
    let _ = (init, actions);
    DriverLoopOutcome::HandshakeStrayNotReplayed
}

/// What [`admit_head_in_place`] made of the head of a `Frame` or a `Fragment`.
#[cfg(feature = "codec-frame")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum HeadAdmission {
    /// The head passed both gates of [`admit_head_in_place`]: its payload is read. `missing` is
    /// how many numbers the SN gate found missing between it and the last it admitted on its
    /// channel: none for the next there, and for the first the gate saw.
    Admitted { missing: u32 },
    /// The SN gate dropped it: what follows its payload in the batch is read on.
    Dropped,
    /// Its link ended: nothing more of the unit is read.
    Ended,
}

/// What the gates of [`admit_head_in_place`] read off the head of a `Frame` or a `Fragment` read
/// where it lies, and when its datagram was received.
#[cfg(feature = "codec-frame")]
#[derive(Clone, Copy)]
struct HeadGates {
    head: crate::peer_row::RxHead,
    received_ms: u64,
    unit: HeadOf,
}

/// Whose head [`HeadGates`] is.
#[cfg(feature = "codec-frame")]
#[derive(Clone, Copy)]
enum HeadOf {
    Frame,
    #[cfg(feature = "reassembly")]
    Fragment,
    /// A `Fragment` that carries none of its message.
    #[cfg(feature = "reassembly")]
    BareFragment,
}

/// The head of a `Frame` or a `Fragment` read where it lies ([`dispatch_datagram`]), judged for
/// both: the unit counted and the link's receive stamp moved to when its datagram was received,
/// then the two gates it passes before its payload is read. A priority other than the default on a
/// session that negotiated no QoS is link-fatal ([`crate::link::LostCause::UnknownPriority`]), and
/// its channel's gate is not asked; the per-(priority, reliable) conduit SN gate then judges it
/// (pico `_z_sn_precedes`). `missing` of one admitted is none where the gate found it the next on
/// its channel, one past the last `Frame` or `Fragment` it admitted there or the first it saw,
/// rather than past a gap: zenoh-pico's `consecutive`, which a fragment is read under.
// Inlined in the read of a `Frame`, the traffic's path, where the next frame on its channel is
// answered; every other verdict is [`refuse_frame`]'s.
#[cfg(feature = "codec-frame")]
#[inline(always)]
fn admit_head_in_place<
    R: SessionRuntime,
    T: TimeSource,
    F: crate::driver_loop::EventSink + ?Sized,
>(
    read_for: ReadFor<'_, R, T>,
    engine: &mut SessionEngine<R, T>,
    head: HeadGates,
    on_event: &mut F,
) -> HeadAdmission {
    let verdict = judge_head(read_for, &head);
    if verdict == Some(crate::sn::RxAdmit::Accept) {
        return HeadAdmission::Admitted { missing: 0 };
    }
    refuse_frame(read_for, engine, head.head, head.unit, verdict, on_event)
}

/// The verdict of the gates on `head`, its unit counted and the link's receive stamp moved: none for
/// a priority the session negotiated no QoS for.
#[cfg(feature = "codec-frame")]
#[inline(always)]
fn judge_head<R: SessionRuntime, T: TimeSource>(
    read_for: ReadFor<'_, R, T>,
    head: &HeadGates,
) -> Option<crate::sn::RxAdmit> {
    let HeadGates {
        head, received_ms, ..
    } = *head;
    // The datagram's bytes were counted when it was read (`account_datagram`); the head is one
    // transport message of it.
    #[cfg(any(feature = "transport-stats", feature = "resource-snapshot"))]
    note_rx_transport_message(read_for.actions);
    read_for.actions.stamp_rx_activity_at(received_ms);
    let known = read_for.actions.negotiated_qos() || head.priority == crate::qos::Priority::DEFAULT;
    known.then(|| read_for.actions.admit_rx_head(read_for.peer, head))
}

/// [`admit_head_in_place`] of a reliable `Frame` that carries nothing. On a link that may lose a
/// datagram it is the keep-alive of a peer that repeats the last number it used
/// (`SessionLinkActions::send_repeated_number`): an old number is one that came, and nothing is
/// refused, and a new one is that of a frame the link lost, judged as the jump past it would be. A
/// link that brings each message once lost none, and the head is judged as any other.
#[cfg(feature = "codec-frame")]
#[cold]
#[inline(never)]
fn admit_repeated<R: SessionRuntime, T: TimeSource, F: crate::driver_loop::EventSink + ?Sized>(
    read_for: ReadFor<'_, R, T>,
    engine: &mut SessionEngine<R, T>,
    head: HeadGates,
    on_event: &mut F,
) -> HeadAdmission {
    use crate::sn::RxAdmit;
    let verdict = match judge_head(read_for, &head) {
        verdict if read_for.actions.link.brings_each_once() => verdict,
        Some(RxAdmit::Stale) => return HeadAdmission::Dropped,
        Some(RxAdmit::Accept) => Some(RxAdmit::Gap { missing: 1 }),
        // The number itself is of one lost too, beside those jumped over to it.
        Some(RxAdmit::Gap { missing }) => Some(RxAdmit::Gap {
            missing: missing.saturating_add(1),
        }),
        None => None,
    };
    refuse_frame(read_for, engine, head.head, head.unit, verdict, on_event)
}

/// Whether the build tells its host how many numbers a channel jumped over
/// (`crate::driver_loop::IterationEvent`'s `FramesMissed`).
#[cfg(feature = "codec-frame")]
const COUNTS_MISSED: bool = cfg!(feature = "received-loss-count");

/// What becomes of a `Frame` or a `Fragment` whose head is not the next on its channel: `verdict`
/// is the SN gate's, none for a priority the session negotiated no QoS for.
///
/// A stale, duplicate or reordered frame is [`DriverLoopOutcome::RxSnRejected`]. A frame that
/// jumped forward on the RELIABLE channel passes, as upstream's does, unless the
/// `reliable-gap-reconnect` policy reacts to it ([`crate::sn::on_gap`]): then the frames
/// the jump skipped are lost for good on a channel that promises them, so the link ends as lost
/// (as [`crate::link::LostCause::UnknownPriority`] does) and a supervisor that reopens the
/// session redoes the declaration sync. The frame that showed the jump is dropped with the link.
/// A jump that ends no link and may have taken a declaration of the peer's is told before the frame
/// is read ([`crate::driver_loop::IterationEvent::DeclarationsMissed`]), and so is one on a link that
/// may lose a message, whatever the policy, for the gets the peer is still to answer
/// ([`crate::driver_loop::IterationEvent::AnswersMissed`]).
///
/// The peer's first `Frame` on a streamed link since its Open, numbered past the Open's
/// `initial_sn`, passes before the end of its declarations
/// ([`SessionLinkActions::first_frame_since_open`]): a peer that numbers its first frame on a new
/// link from where its own sending stood would otherwise have every link it is dialled on end at
/// that frame, and every redial with it. A `Fragment` is not excused: its chain is numbered on.
///
/// A `Fragment` that carries nothing and shows one number missing passes whatever the policy says:
/// it is how a sender that dropped the rest of a message for want of room tells it (the stop of the
/// cut chain, or the First that leads the next one: `PlaceState::chain`), and it left that number
/// out itself. A unit the link lost before it is a second number missing, and one lost behind it is
/// shown by a unit that carries something.
///
/// A refusal is reported to `on_event` as the copying path reports it. The path holds no decoded
/// message, so the engine takes the event of a link that ends at once, before the report.
#[cfg(feature = "codec-frame")]
#[cold]
#[inline(never)]
fn refuse_frame<R: SessionRuntime, T: TimeSource, F: crate::driver_loop::EventSink + ?Sized>(
    read_for: ReadFor<'_, R, T>,
    engine: &mut SessionEngine<R, T>,
    head: crate::peer_row::RxHead,
    unit: HeadOf,
    verdict: Option<crate::sn::RxAdmit>,
    on_event: &mut F,
) -> HeadAdmission {
    use crate::policy::ReliableGapReconnect as Mode;
    use crate::session_actions::PeerSaid as Said;
    use crate::sn::{GapEnd, RxAdmit};
    let cause = match verdict {
        Some(RxAdmit::Accept) => return HeadAdmission::Admitted { missing: 0 },
        Some(RxAdmit::Stale) => {
            on_event.event(crate::driver_loop::IterationEvent::Poll(
                &DriverLoopOutcome::RxSnRejected {
                    priority: head.priority,
                    reliable: head.reliable,
                    sn: head.sn,
                },
            ));
            // The gates stand where the Open seeded them, but the peer's first frame has been. A link
            // that may bring a frame late asks no such thing of the Open, and reads it for another
            // (`SessionLinkActions::brings_late_keys`).
            if crate::sn::GAPS_ARE_REACTED_TO && read_for.actions.link.brings_each_once() {
                read_for
                    .actions
                    .with_facts(|facts| facts.handshake.peer_said = Said::Nothing);
            }
            return HeadAdmission::Dropped;
        }
        // One judgement of the gate whatever the mode: a gap passes unless the mode reacts to it on
        // the reliable channel.
        Some(RxAdmit::Gap { missing }) => {
            let actions = read_for.actions;
            // Whatever the numbers left out were, the peer may have declared a number by one.
            #[cfg(feature = "shared-key-ids")]
            if head.reliable {
                if let Some(reading) = actions.miss_declaration() {
                    on_event.event(crate::driver_loop::IterationEvent::KeyTable(reading));
                }
            }
            // The mode is the session's, from the snapshot its creator handed it. A build whose
            // domain holds only `off` (upstream's) reads it as a constant, and the test folds away.
            let mode = actions.params.policy.reliable_gap_reconnect();
            let end = if head.reliable && !matches!(mode, Mode::Off) {
                crate::sn::on_gap(mode, actions.peer_synced(), actions.link.brings_each_once())
            } else {
                GapEnd::Passes
            };
            // Whether what was jumped over may have been an answer the link lost.
            let answers = crate::session_tables::MAY_TELL_CUT
                && head.reliable
                && !actions.link.brings_each_once();
            // A gap that does nothing to the link is told where the build writes lines or counts what
            // was missed, and judged no further where it does neither and no get is told of it.
            if end == GapEnd::Passes
                && !(head.reliable && cfg!(feature = "log"))
                && !answers
                && !COUNTS_MISSED
            {
                return HeadAdmission::Admitted { missing };
            }
            // Whether the sender left the numbers out itself, and nothing was lost.
            let left_out = match unit {
                HeadOf::Frame => {
                    !actions.peer_declarations_final_seen()
                        && actions.first_frame_since_open(read_for.peer, head, missing)
                }
                #[cfg(feature = "reassembly")]
                HeadOf::Fragment => false,
                #[cfg(feature = "reassembly")]
                HeadOf::BareFragment => missing == 1,
            };
            #[cfg(feature = "received-loss-count")]
            if !left_out {
                on_event.event(crate::driver_loop::IterationEvent::FramesMissed(missing));
            }
            if left_out || end != GapEnd::EndsLink {
                #[cfg(feature = "log")]
                if !left_out && head.reliable {
                    actions.tell_missing(missing);
                }
                if !left_out && end == GapEnd::MissesDeclarations {
                    on_event.event(crate::driver_loop::IterationEvent::DeclarationsMissed);
                }
                if !left_out && answers {
                    on_event.event(crate::driver_loop::IterationEvent::AnswersMissed(0));
                }
                return HeadAdmission::Admitted { missing };
            }
            crate::link::LostCause::ReliableGap
        }
        None => crate::link::LostCause::UnknownPriority,
    };
    end_by(engine, UnitEnd::Lost(cause), on_event);
    HeadAdmission::Ended
}

/// [`admit_head_in_place`] of a `Fragment` that carries `carried` bytes of its message, one body
/// for every stage that reads one.
#[cfg(feature = "reassembly")]
#[inline(never)]
fn admit_fragment<R: SessionRuntime, T: TimeSource, F: crate::driver_loop::EventSink + ?Sized>(
    read_for: ReadFor<'_, R, T>,
    engine: &mut SessionEngine<R, T>,
    head: &crate::inbound::FragmentHead<crate::inbound::InPlaceExtChain>,
    carried: usize,
    received_ms: u64,
    on_event: &mut F,
) -> HeadAdmission {
    // A build that ends no link for a gap and counts none asks nothing of what the fragment carries.
    let unit = if (crate::sn::GAPS_ARE_REACTED_TO || COUNTS_MISSED) && carried == 0 {
        HeadOf::BareFragment
    } else {
        HeadOf::Fragment
    };
    let gates = HeadGates {
        head: crate::peer_row::RxHead {
            priority: head.priority(),
            reliable: head.reliable,
            sn: head.sn,
        },
        received_ms,
        unit,
    };
    admit_head_in_place(read_for, engine, gates, on_event)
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
    /// The unit was a transport message that carries no data (a handshake message, a KeepAlive, a
    /// Close, and any message this build reads no data from, a `Fragment` among them where it
    /// reassembles none), read where it lies as one message and judged.
    Control,
    /// The session compresses its batches: the datagram was inflated into a buffer of its own,
    /// written by the decompressor, and its units were read where that buffer lies.
    Inflated,
    /// The unit was an admissible `Fragment` on a receive that holds no reassembly Router
    /// ([`dispatch_datagram`]): its head passed the gates a staged fragment's passes, and it was
    /// dropped. `dispatch_datagram_reassembling` stages one in place.
    FragmentUnstaged,
    /// The unit was a `Frame` or a `Fragment` refused whole, for the reason given: the session
    /// took `framing.error`.
    Refused(Refused),
    /// The unit was a reliable `Fragment` that would open a chain the session's pool of chain
    /// buffers has none free for, left unread where the link keeps its datagram, to be read on
    /// from once a chain gives its buffer back (`ReassemblyDispatcher::waits_for_buffer`).
    FragmentHeld,
    /// The unit was a reliable `Fragment` that would open a chain the session's pool has no
    /// buffer for, on a link that keeps no datagram to read on from: the session was closed before
    /// the fragment's SN gate took it, rather than the message lost while the link went on. Where
    /// the face rejoins its messages in its own buffers (`crate::face_rejoin`), a first
    /// `Fragment` of either reliability that found no buffer free, past its gates: the session was
    /// closed, as zenoh-pico drops a peer whose buffer it cannot allocate.
    FragmentClosed,
    /// The unit was not read at all: the Router its session's links share was not lent to this
    /// receive (`crate::unicast_rx::RouterLend`), outside the session's step or inside another
    /// receive's call. A receive asks whether it may take input before it reads its link, so this
    /// is counted to show a case the engine rules out if it ever happens.
    RouterHeld,
}

/// Why [`dispatch_datagram`] refused a `Frame` or a `Fragment` whole
/// ([`DatagramPath::Refused`]), which a group member's walk reads by too.
#[cfg(feature = "codec-frame")]
pub use crate::unit_walk::Refused;

/// What the reader of a link's datagrams keeps from one datagram to the next
/// ([`dispatch_datagram`]): where the dispatch of a datagram its link keeps
/// ([`LentDatagram::kept`]) stopped, for the
/// step that is lent the same bytes again to read on from there instead of from the start.
///
/// The receive of one link reads its datagrams one at a time and owns its reader, so noting where
/// a dispatch stopped and taking it back are writes of its own and no hold of a lock.
#[cfg(feature = "codec-frame")]
pub struct DatagramReader {
    resume: DatagramResume,
    /// The batch a datagram of a session that compresses its batches inflated to, kept while
    /// its dispatch stopped part-way: the link keeps the datagram, and the step lent it again
    /// reads on in this batch, where `resume` notes, rather than inflating it again.
    #[cfg(all(feature = "alloc", feature = "transport-compression"))]
    inflated: Option<alloc::vec::Vec<u8>>,
}

#[cfg(feature = "codec-frame")]
impl DatagramReader {
    /// A reader with no step to read on from.
    pub fn new() -> Self {
        Self {
            resume: DatagramResume::default(),
            #[cfg(all(feature = "alloc", feature = "transport-compression"))]
            inflated: None,
        }
    }

    /// Whether the dispatch of the datagram last lent stopped before its end, so its link is to
    /// keep it and lend it again. With no allocator, only at a Request the session has no room to
    /// answer (`wz_requests_stay`).
    #[inline]
    pub fn resumes(&self) -> bool {
        #[cfg(feature = "alloc")]
        {
            self.resume.at.is_some()
        }
        #[cfg(all(wz_requests_stay, not(feature = "alloc")))]
        {
            self.resume.stay.is_some()
        }
        #[cfg(not(any(feature = "alloc", wz_requests_stay)))]
        {
            false
        }
    }

    /// Whether the dispatch of the datagram last lent, `len` bytes long, stopped at its end, where
    /// its last record is one left for the host
    /// ([`EventSink::ask_place`](crate::driver_loop::EventSink::ask_place)): the stop is then let
    /// go of, for a link whose datagram lies unwritten until that record is handed and need not lend
    /// it again. Never of a batch inflated into a buffer of the reader's own, which the reader keeps
    /// for as long as the stop stands, nor with no allocator.
    #[inline]
    pub fn ends(&mut self, len: usize) -> bool {
        #[cfg(all(feature = "alloc", feature = "transport-compression"))]
        if self.inflated.is_some() {
            return false;
        }
        #[cfg(feature = "alloc")]
        {
            let ends = self.resume.at == Some((len, None));
            if ends {
                self.resume.at = None;
            }
            ends
        }
        #[cfg(not(feature = "alloc"))]
        {
            let _ = len;
            false
        }
    }

    /// Whether the next record of `datagram`, read on from where its dispatch stopped or from its
    /// start, is the end of what the host asked and no more (`unit_walk::begins_with_end`): what a read
    /// that is over takes of it ([`EventSink::takes_ends`](crate::driver_loop::EventSink::takes_ends)).
    /// A batch of a session that compresses them (`compressed`) is looked into once one is inflated
    /// here alone. With no allocator none is, for no dispatch stops behind an end.
    #[cold]
    pub fn ends_ahead(&self, datagram: &[u8], compressed: bool) -> bool {
        #[cfg(feature = "alloc")]
        {
            #[cfg(feature = "transport-compression")]
            let datagram = match &self.inflated {
                Some(batch) => batch.as_slice(),
                None if compressed => return false,
                None => datagram,
            };
            #[cfg(not(feature = "transport-compression"))]
            let _ = compressed;
            let (at, record) = self.resume.at.unwrap_or((0, None));
            datagram
                .get(at..)
                .is_some_and(|ahead| crate::unit_walk::begins_with_end(ahead, record))
        }
        #[cfg(not(feature = "alloc"))]
        {
            let _ = (datagram, compressed);
            false
        }
    }

    /// Whether the dispatch of the datagram last lent stopped at a reliable fragment that waits
    /// for a chain buffer (`DatagramPath::FragmentHeld`): its link keeps the datagram, and the
    /// input is for reading again once a chain gives its buffer back, not at once. Never, with no
    /// allocator.
    #[inline]
    pub fn waits_for_buffer(&self) -> bool {
        #[cfg(feature = "alloc")]
        {
            self.resume.at.is_some() && self.resume.for_buffer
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

/// Where the dispatch of a datagram its link keeps stopped at a Request ([`DatagramResume`]), in the
/// four bytes a session of the slot profile keeps of it: the message, as its offset in the datagram,
/// and where in the message, zero for no stop, one for a stop before the message and else two more
/// than the offset of the record.
#[cfg(any(all(wz_requests_stay, not(feature = "alloc")), test))]
#[derive(Clone, Copy, Default)]
struct RequestStay {
    unit: u16,
    record: u16,
}

#[cfg(any(all(wz_requests_stay, not(feature = "alloc")), test))]
impl RequestStay {
    /// Whether a stop anywhere in a datagram of `len` bytes has a place here. One of none is read to
    /// its end.
    fn holds(len: usize) -> bool {
        len < usize::from(u16::MAX).saturating_sub(1)
    }

    fn is_some(self) -> bool {
        self.record != 0
    }

    /// The stop as the walk of the datagram reads it.
    fn get(self) -> Option<(usize, Option<usize>)> {
        self.is_some().then(|| {
            let record = self.record.checked_sub(2).map(usize::from);
            (usize::from(self.unit), record)
        })
    }

    /// The stop at `record` of the message at `unit`, in a datagram that has a place here
    /// ([`Self::holds`]).
    fn at(unit: usize, record: Option<usize>) -> Self {
        let short = |at: usize| u16::try_from(at).unwrap_or(u16::MAX);
        Self {
            unit: short(unit),
            record: record.map_or(1, |record| short(record.saturating_add(2))),
        }
    }
}

#[cfg(test)]
mod request_stay_tests {
    use super::RequestStay;

    /// A stop reads back as it was made, wherever in the longest datagram that has a place it is, and
    /// none is told from a stop before a message, whose `Frame` is still to be admitted. Turned red by
    /// a stop before a message read back as one at its first record, or by an offset cut short.
    #[test]
    fn a_stop_reads_back_as_it_was_made() {
        assert_eq!(RequestStay::default().get(), None);
        let longest = usize::from(u16::MAX) - 2;
        assert!(RequestStay::holds(longest) && !RequestStay::holds(longest + 1));
        for stop in [
            (0, None),
            (0, Some(0)),
            (7, Some(3)),
            (longest, Some(longest)),
        ] {
            let stay = RequestStay::at(stop.0, stop.1);
            assert!(stay.is_some());
            assert_eq!(stay.get(), Some(stop));
        }
    }
}

/// Where the dispatch of a datagram its link keeps stopped ([`DatagramReader`]). Holds nothing
/// in a build that keeps no datagram.
#[cfg(feature = "codec-frame")]
#[derive(Default)]
struct DatagramResume {
    #[cfg(all(wz_requests_stay, not(feature = "alloc")))]
    stay: RequestStay,
    /// The transport message to read next, as its offset in the datagram, and, for a `Frame`
    /// some of whose records were handed, where its next record starts, as an offset in that
    /// message. That `Frame` was admitted (its SN taken, its bytes counted) when it was first
    /// read, and is not admitted again.
    #[cfg(feature = "alloc")]
    at: Option<(usize, Option<usize>)>,
    /// Whether the dispatch stopped there for a reliable fragment that waits for a chain buffer
    /// (`DatagramPath::FragmentHeld`), and not because the host took no further record.
    #[cfg(feature = "alloc")]
    for_buffer: bool,
}

/// Dispatch one inbound datagram that the link LENDS, where it lies, and hand
/// every event to `on_event` as it happens.
///
/// The receive of every unicast session. The unit is borrowed for the length of the call, the
/// payload is read where it lies, and the records are decoded and dispatched one at a time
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
///   `DriverLoopOutcome::FramePayload` of that one message; a build that lends its
///   control records lends a Declare, an Interest and a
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
/// Every unit's header is read once (`read_unit`) and the unit handed to the arm that reads it
/// (`dispatch_unit`): a handshake, KeepAlive or Close at the front is read where it lies as one
/// transport message and judged ([`DatagramPath::Control`]); a `Frame` whose head does not decode
/// or whose own extension chain must be refused takes the FSM's `framing.error` arm whole
/// ([`DatagramPath::Refused`]); a Fragment on a path with no Router passes its gates and is
/// dropped ([`DatagramPath::FragmentUnstaged`]; `dispatch_datagram_reassembling` stages a
/// Fragment in place). A compressed batch is inflated into a buffer of its own first, as zenoh
/// un-wraps a batch before it reads any message, and its units are read there
/// ([`DatagramPath::Inflated`]). A `Frame` is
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
    read_for: ReadFor<'_, R, T>,
    engine: &mut SessionEngine<R, T>,
    reader: &mut DatagramReader,
    now_ms: u64,
    on_event: &mut F,
) -> DatagramPath {
    dispatch_datagram_in(
        LentDatagram::bytes(unit),
        read_for,
        engine,
        reader,
        &mut (),
        now_ms,
        on_event,
    )
}

/// A datagram a link lends the receive: its bytes, the frame they lie in ([`UnitFrame`]), and
/// whether the link keeps it where it lies.
/// The face's walk carries one in every build of the session (`face_read`); what reads it is the
/// dispatch of a build that decodes frames, through [`LentDatagram::parts`].
#[derive(Clone, Copy)]
pub struct LentDatagram<'u> {
    bytes: &'u [u8],
    frame: UnitFrame<'u>,
    kept: bool,
}

impl<'u> LentDatagram<'u> {
    /// A datagram lent as bare bytes, in no frame the walk can share.
    pub fn bytes(bytes: &'u [u8]) -> Self {
        Self {
            bytes,
            frame: UnitFrame::default(),
            kept: false,
        }
    }

    /// A datagram that is the whole of `frame`, whose ranges the walk lends on.
    #[cfg(feature = "rx-shared-bytes")]
    pub fn frame(frame: &'u crate::link::RxBytes) -> Self {
        Self {
            bytes: frame.as_slice(),
            frame: Some(frame),
            kept: false,
        }
    }

    /// The same datagram, staying where its link holds it when its dispatch stops before its end
    /// and lent again whole on a later step, where `kept`; a link that lends it once has it read to
    /// its end. The receive's to say, read once for the datagram, since only the receive knows
    /// whether it lends the same bytes again.
    pub fn kept_by_link(self, kept: bool) -> Self {
        Self { kept, ..self }
    }

    /// Whether its link keeps the datagram ([`Self::kept_by_link`]).
    pub fn kept(&self) -> bool {
        self.kept
    }

    /// The datagram's bytes and the frame they lie in.
    pub fn parts(self) -> (&'u [u8], UnitFrame<'u>) {
        (self.bytes, self.frame)
    }
}

/// [`dispatch_datagram`] of `datagram`, its records carrying the frame it lies in and its
/// fragments taken by `stage` ([`RxReassembly`]): its bytes counted, a compressed batch inflated,
/// then each unit dispatched where it lies. A message rejoined from fragments lies in its stage's
/// buffer, no range of the frame.
///
/// One body whichever stage a receive holds, which is asked of a fragment and of nothing on the
/// path of the traffic.
#[cfg(feature = "codec-frame")]
#[inline]
pub fn dispatch_datagram_in<
    R: SessionRuntime,
    T: TimeSource,
    G: RxReassembly,
    F: crate::driver_loop::EventSink + ?Sized,
>(
    datagram: LentDatagram<'_>,
    read_for: ReadFor<'_, R, T>,
    engine: &mut SessionEngine<R, T>,
    reader: &mut DatagramReader,
    stage: &mut G,
    now_ms: u64,
    on_event: &mut F,
) -> DatagramPath {
    // A link that keeps its datagram is read where it lies and stopped where the host has no
    // room, to go on from there when the link lends it again; with no allocator, only for a Request.
    #[cfg(feature = "alloc")]
    let kept = datagram.kept();
    #[cfg(all(wz_requests_stay, not(feature = "alloc")))]
    let kept = datagram.kept() && RequestStay::holds(datagram.bytes.len());
    #[cfg(not(any(feature = "alloc", wz_requests_stay)))]
    let kept = false;
    let (unit, frame) = datagram.parts();
    account_datagram(unit, kept, reader, read_for.actions);
    #[cfg(all(feature = "alloc", feature = "transport-compression"))]
    let inflated = match batch_of(unit, kept, reader, read_for.actions, engine, on_event) {
        Ok(inflated) => inflated,
        Err(path) => return path,
    };
    // An inflated batch lies in a buffer of its own, no range of the frame.
    #[cfg(all(feature = "alloc", feature = "transport-compression"))]
    let (unit, frame) = match &inflated {
        Some(batch) => (batch.as_slice(), UnitFrame::default()),
        None => (unit, frame),
    };
    let mut received_ms = now_ms;
    let path = dispatch_units(
        unit,
        &mut reader.resume,
        kept,
        on_event,
        |unit: &[u8], resume: Option<usize>, on_event: &mut F| {
            let step = UnitStep {
                resume,
                may_stop: kept,
                received_ms,
            };
            let read = dispatch_unit(
                unit,
                frame,
                step,
                read_for,
                &mut *engine,
                &mut *stage,
                on_event,
            );
            // A control message stamps its receipt by a reading of its own, later than the
            // datagram's: a `Frame` behind it is stamped no earlier.
            if read.0 == DatagramPath::Control {
                core::hint::cold_path();
                received_ms = received_ms.max(read_for.actions.clock.now_monotonic_ms());
            }
            read
        },
    );
    #[cfg(all(feature = "alloc", feature = "transport-compression"))]
    if let Some(batch) = inflated {
        keep_batch(reader, batch);
        return DatagramPath::Inflated;
    }
    match path {
        Some(path) => path,
        None => no_unit(unit, read_for, engine, on_event),
    }
}

/// The bytes of a datagram, counted once as they came off the wire, the copying path's parity
/// point (zenoh's `rx_bytes`): when it is first read, and not again when a datagram its link
/// keeps is read on from where a step stopped.
#[cfg(feature = "codec-frame")]
fn account_datagram<R: SessionRuntime, T: TimeSource>(
    datagram: &[u8],
    kept: bool,
    reader: &DatagramReader,
    actions: &SessionLinkActions<R, T>,
) {
    if !(kept && reader.resumes()) {
        account_bytes_in_place(datagram, actions);
    }
}

/// The batch `unit` carries for a session that compresses its batches: the one `reader` kept from
/// a dispatch of the same datagram that stopped part-way, where the link keeps it (`kept`), or
/// else `unit` inflated ([`inflate_datagram`]). A batch kept from a datagram read to its end, or
/// lent by a link that keeps none, is let go of.
#[cfg(all(
    feature = "codec-frame",
    feature = "alloc",
    feature = "transport-compression"
))]
fn batch_of<R: SessionRuntime, T: TimeSource, F: crate::driver_loop::EventSink + ?Sized>(
    unit: &[u8],
    kept: bool,
    reader: &mut DatagramReader,
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
    on_event: &mut F,
) -> Result<Option<alloc::vec::Vec<u8>>, DatagramPath> {
    match reader.inflated.take() {
        Some(batch) if kept && reader.resumes() => Ok(Some(batch)),
        _ => inflate_datagram(unit, actions, engine, on_event),
    }
}

/// Keep `batch`, the inflated batch a dispatch just read, with `reader` where the dispatch stopped
/// part-way, for the step its link lends the datagram again; let go of it where it read to its end.
#[cfg(all(
    feature = "codec-frame",
    feature = "alloc",
    feature = "transport-compression"
))]
fn keep_batch(reader: &mut DatagramReader, batch: alloc::vec::Vec<u8>) {
    if reader.resumes() {
        reader.inflated = Some(batch);
    }
}

/// The batch a datagram of a session that compresses its batches carries, inflated into a buffer
/// of its own before any transport message of it is read, as zenoh un-wraps the batch first:
/// `Ok(None)` for a session that does not compress, whose datagram is the batch. A batch that does
/// not inflate, or would past the session's batch bound, is a framing error: the engine takes it,
/// `on_event` is told, and the path is the answer.
#[cfg(all(
    feature = "codec-frame",
    feature = "alloc",
    feature = "transport-compression"
))]
fn inflate_datagram<R: SessionRuntime, T: TimeSource, F: crate::driver_loop::EventSink + ?Sized>(
    datagram: &[u8],
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
    on_event: &mut F,
) -> Result<Option<alloc::vec::Vec<u8>>, DatagramPath> {
    if !actions.compresses_batches() {
        return Ok(None);
    }
    match crate::compression::decompress_batch(datagram, actions.negotiated_batch_mtu()) {
        Some(batch) => Ok(Some(batch)),
        None => {
            end_by(
                engine,
                UnitEnd::Unread(crate::parse_error::InboundParseError::CompressionFailed),
                on_event,
            );
            Err(DatagramPath::Inflated)
        }
    }
}

/// The dispatch of a datagram: its transport messages one after the other where the datagram
/// lies, `units` reading each (its unit, where the next record of a `Frame` stopped in
/// starts), and the path of the first, `None` for a datagram that holds no message. A datagram that
/// holds more than one message is read on a message at a time, as upstream's batch walk does:
/// nothing of it is copied to wait for a later turn.
///
/// A datagram its link keeps (`kept`, [`LentDatagram::kept`]) is
/// read from where the last step stopped (`resume`, taken), and before each message after the
/// first, and inside a `Frame` before each record after the first, the host is asked whether it
/// takes another; where it does not, the dispatch notes where it stopped in `resume`
/// ([`DatagramReader::resumes`]) and the link keeps the datagram for a later step, in its own
/// buffer, which it does not read into again until the dispatch has gone through it.
///
/// `units` reads each unit, from where the next record of a `Frame` an earlier step stopped in
/// starts, and answers the path the unit took, the bytes of the datagram it went through, and
/// whether it stopped before a record. A type of its own and not a trait object: a build links one
/// receive of the two, so the walk and the read of a unit are one body there. The walk is a group
/// member's too ([`crate::unit_walk::walk_units`]).
#[cfg(feature = "codec-frame")]
fn dispatch_units<F: crate::driver_loop::EventSink + ?Sized>(
    datagram: &[u8],
    resume: &mut DatagramResume,
    kept: bool,
    on_event: &mut F,
    units: impl FnMut(&[u8], Option<usize>, &mut F) -> UnitRead,
) -> Option<DatagramPath> {
    // Only a kept datagram has a step to go on from.
    #[cfg(feature = "alloc")]
    let from = if kept { resume.at.take() } else { None };
    #[cfg(all(wz_requests_stay, not(feature = "alloc")))]
    let from = core::mem::take(&mut resume.stay).get().filter(|_| kept);
    #[cfg(not(any(feature = "alloc", wz_requests_stay)))]
    let from: Option<(usize, Option<usize>)> = None;
    // The walk a group member's datagram is walked by too, inlined here.
    let (path, stop) = crate::unit_walk::walk_units(datagram, from, kept, on_event, units);
    #[cfg(feature = "alloc")]
    {
        // A dispatch that stopped inside a unit for a fragment that waits for a chain buffer, not
        // because the host took no further record.
        resume.for_buffer = matches!(stop, Some((_, _, Some(DatagramPath::FragmentHeld))));
        if let Some((unit, record, _)) = stop {
            resume.at = Some((unit, record));
        }
    }
    #[cfg(all(wz_requests_stay, not(feature = "alloc")))]
    if let Some((unit, record, _)) = stop {
        resume.stay = RequestStay::at(unit, record);
    }
    #[cfg(not(any(feature = "alloc", wz_requests_stay)))]
    let _ = (stop, resume);
    path
}

/// The path of a datagram that holds no message: an open session passes it over, as both upstreams
/// read a batch until nothing of it is left, and a link whose establishment awaits a message has
/// got another in its place ([`step_verdict`]), as both upstreams read one message of a batch there
/// and end the attempt on a batch that holds none
/// (`io/zenoh-transport/src/unicast/link.rs` @
/// `.map_err(|_| zerror!("Decode error on link: {}", self))?;`,
/// `vendor/zenoh-pico/src/transport/common/rx.c` @
/// `ret = _z_transport_message_decode(&l_t_msg, &zbf);`).
#[cfg(feature = "codec-frame")]
#[cold]
#[inline(never)]
fn no_unit<R: SessionRuntime, T: TimeSource, F: crate::driver_loop::EventSink + ?Sized>(
    datagram: &[u8],
    read_for: ReadFor<'_, R, T>,
    engine: &mut SessionEngine<R, T>,
    on_event: &mut F,
) -> DatagramPath {
    let at = crate::link_step::LinkStep::of(engine.get_current_state());
    // A kept datagram read on from its own end holds none more, which is no message missing.
    if datagram.is_empty() && matches!(at, crate::link_step::LinkStep::Awaits(_)) {
        control_unit(datagram, ControlRead::Step(at), read_for, engine, on_event);
        return DatagramPath::Control;
    }
    DatagramPath::InPlace
}

/// The one dispatch of the unit at the front of `unit`, whichever receive reads the datagram
/// ([`dispatch_datagram`], [`dispatch_datagram_reassembling`]): its header read once
/// ([`read_unit`]) and the unit handed to the arm that reads it, `stage` being what the receive
/// does with a `Fragment` ([`RxReassembly`]), which a build that rejoins none leaves unread. Answered with the path the unit took, how many bytes of `unit` it was, and
/// whether it stopped part-way. A `Fragment`, a lean batch and a refused unit consume what is left
/// of the datagram, as does a message of the establishment; a `Frame` consumes its records, and a
/// control message of an open session its own length, the datagram being read on from where it
/// ended. For a datagram the link keeps, a `Frame` may stop
/// before a record, the bytes it consumed then being where that record starts, and `step` says
/// where its records go on from on a later step ([`frame_in_place`]).
// The arm of a `Frame`, its head's read and its gates are one body with the walk of the datagram:
// each hands the next everything it was handed, so a call apiece wrote and read it all again for
// each unit. Every other arm is out of line.
#[cfg(feature = "codec-frame")]
#[inline(always)]
fn dispatch_unit<
    R: SessionRuntime,
    T: TimeSource,
    G: RxReassembly,
    F: crate::driver_loop::EventSink + ?Sized,
>(
    unit: &[u8],
    frame: UnitFrame<'_>,
    step: UnitStep,
    read_for: ReadFor<'_, R, T>,
    engine: &mut SessionEngine<R, T>,
    stage: &mut G,
    on_event: &mut F,
) -> UnitRead {
    #[cfg(not(feature = "reassembly"))]
    let _ = stage;
    // What the link takes where it stands is one table, read here for every unit
    // ([`crate::link_step`]): off an open session every unit is judged by it before it is read,
    // and an open session, which takes its data, judges the units that carry none below.
    let at = crate::link_step::LinkStep::of(engine.get_current_state());
    if at != crate::link_step::LinkStep::Open {
        core::hint::cold_path();
        if let Some(used) = control_unit(unit, ControlRead::Step(at), read_for, engine, on_event) {
            return (DatagramPath::Control, used, false);
        }
    }
    // Every arm but the two that read the unit as one message answers for itself.
    let (path, read) = match read_unit(unit, read_for.actions) {
        Unit::Frame(head, payload_at) => {
            let (used, stopped) = frame_in_place(
                unit,
                frame,
                head,
                step.frame_at(payload_at),
                read_for,
                engine,
                on_event,
            );
            return (DatagramPath::InPlace, used, stopped);
        }
        #[cfg(feature = "reassembly")]
        Unit::Fragment(head, payload_at) => {
            let fragment = FragmentUnit {
                unit,
                head,
                payload_at,
                step,
            };
            return stage.take_fragment(
                fragment,
                read_for.actions,
                read_for.peer,
                engine,
                on_event,
            );
        }
        #[cfg(feature = "transport-lowlatency")]
        Unit::Lean => {
            return lean_in_place(unit, read_for.actions, engine, step, on_event);
        }
        Unit::Control => (DatagramPath::Control, ControlRead::Message(at)),
        Unit::Refused(refused, error) => {
            (DatagramPath::Refused(refused), ControlRead::Refused(error))
        }
    };
    core::hint::cold_path();
    // Only a step's verdict passes a unit back unread.
    let used = control_unit(unit, read, read_for, engine, on_event).unwrap_or(unit.len());
    (path, used, false)
}

/// An admissible `Fragment` at the front of a unit, as its receive's stage takes it
/// ([`RxReassembly::take_fragment`]): the unit, its head decoded, where in it its payload starts,
/// and how the dispatch has the unit read.
#[cfg(feature = "reassembly")]
pub struct FragmentUnit<'u> {
    unit: &'u [u8],
    head: crate::inbound::FragmentHead<crate::inbound::InPlaceExtChain>,
    payload_at: usize,
    step: UnitStep,
}

#[cfg(feature = "reassembly")]
impl FragmentUnit<'_> {
    /// What a stage that cannot be reached answers of the fragment: the rest of the datagram passed
    /// over, the Router it would be staged in held elsewhere. Only a lent Router can be found not
    /// lent, and a Router is lent only in a build with `alloc` (`crate::unicast_rx::RouterLend`).
    #[cfg(feature = "alloc")]
    pub(crate) fn unreached(&self) -> UnitRead {
        (DatagramPath::RouterHeld, self.unit.len(), false)
    }
}

/// How one unit of a datagram was read: the path it took, how many bytes of the datagram it was,
/// and whether the read stopped part-way through it.
#[cfg(feature = "codec-frame")]
pub type UnitRead = (DatagramPath, usize, bool);

/// A `Fragment` on a path that holds no reassembly Router ([`dispatch_datagram`]). Its head passes
/// the gates a staged fragment's passes, so a prioritized fragment on a session that negotiated no
/// QoS still ends the link and its SN still moves its channel's gate; then it is dropped, as
/// zenoh-pico built without fragmentation drops one, and its payload runs to the end of its unit.
#[cfg(feature = "reassembly")]
#[cold]
#[inline(never)]
pub(crate) fn fragment_without_router<
    R: SessionRuntime,
    T: TimeSource,
    F: crate::driver_loop::EventSink + ?Sized,
>(
    fragment: &FragmentUnit<'_>,
    read_for: ReadFor<'_, R, T>,
    engine: &mut SessionEngine<R, T>,
    on_event: &mut F,
) -> UnitRead {
    if matches!(
        admit_fragment(
            read_for,
            engine,
            &fragment.head,
            fragment.unit.len().saturating_sub(fragment.payload_at),
            fragment.step.received_ms,
            on_event,
        ),
        HeadAdmission::Admitted { .. }
    ) {
        on_event.event(crate::driver_loop::IterationEvent::Poll(
            &DriverLoopOutcome::SideEffectOnly,
        ));
    }
    (DatagramPath::FragmentUnstaged, fragment.unit.len(), false)
}

/// [`dispatch_datagram`] for a session that reassembles: the same path for
/// every unit, and a `Fragment` is read where it lies too, its payload staged
/// into its chain's slot in `reasm` straight from the unit. ARCHITECTURE
/// section 9.3 allows that one copy and this path makes no other:
///
/// - the head (SN, extension chain, R and M bits) is decoded where the unit
///   lies, and its chain is kept as header bytes, so reading it allocates
///   nothing;
/// - the fragment passes the gates a `Frame`'s head passes, in their order: a
///   prioritized fragment on a session that negotiated no QoS is
///   link-fatal, and a stale, duplicate or reordered SN is dropped alone, its
///   channel's chain left as it stands;
/// - it is reported to `on_event` as [`IterationEvent::InPlaceFragment`](crate::driver_loop::IterationEvent::InPlaceFragment), a
///   borrowed descriptor of the unit and where its payload starts;
/// - its payload goes to the Router, which copies it into the chain's slot;
/// - a chain it completes is read IN ITS SLOT, borrowed for the delivery call,
///   record by record as a `Frame`'s payload is: every record is lent where
///   the slot holds it, and nothing of the message is copied out of the slot.
///
/// Every other unit takes the path [`dispatch_datagram`] takes, and its events
/// go to `on_event` as they are. A compressed batch is inflated first and
/// its fragments are staged from where the inflated batch lies, as any other.
///
/// A completed message's records are dispatched as they are decoded, as a
/// `Frame`'s are, so a record that does not decode is reported after the
/// records before it. A reassembled message that does not decode does not take
/// `framing.error`: the error is reported and the rest of the message dropped,
/// as upstream drops a reassembled message it cannot read.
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
    read_for: ReadFor<'_, R, T>,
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
    dispatch_datagram_in(
        LentDatagram::bytes(unit),
        read_for,
        engine,
        reader,
        reasm,
        now_ms,
        on_event,
    )
}

/// Tell `on_event` what whoever asked is told of an answer in parts.
// Out of line: the event is then on no frame the message of a whole chain is walked on.
#[cfg(feature = "reassembly")]
#[cold]
#[inline(never)]
fn tell_answer<F: crate::driver_loop::EventSink + ?Sized>(
    on_event: &mut F,
    told: crate::driver_loop::IterationEvent<'_, '_>,
) {
    on_event.event(told);
}

/// An admissible `Fragment` read into its face's buffer for its
/// reliability, and its priority where the build carries a conduit for each, from where it lies (`FaceRejoin`), in zenoh-pico's order: the
/// channel's gates first, a fragment they drop leaving the channel's buffer as it was; then the buffer's own
/// checks (`FaceRejoin::fragment`), which read the SN gate's verdict of whether the fragment is the
/// next on its channel and what number it admitted there before it; and
/// the message a last fragment completes walked where the buffer holds it. A first fragment that
/// finds no buffer free closes the session, as zenoh-pico drops a peer whose buffer it cannot
/// allocate, rather than reading on past a lost message.
// Cold and out of line, as `fragment_in_place` is: a datagram's unit is a Frame on the traffic's
// path.
#[cfg(feature = "reassembly")]
#[cold]
#[inline(never)]
pub(crate) fn fragment_in_face<
    R,
    T,
    const SLOTS: usize,
    const CAP: usize,
    S,
    P,
    F: crate::driver_loop::EventSink + ?Sized,
>(
    fragment: FragmentUnit<'_>,
    read_for: ReadFor<'_, R, T>,
    engine: &mut SessionEngine<R, T>,
    rejoin: &mut crate::face_rejoin::FaceRejoin<SLOTS, CAP, S, P>,
    on_event: &mut F,
) -> UnitRead
where
    R: SessionRuntime,
    T: TimeSource,
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: core::borrow::BorrowMut<crate::face_rejoin::PeerRejoin<S::Chain>>,
{
    use crate::face_rejoin::{FaceFragment, Rejoin};
    let FragmentUnit {
        unit,
        head,
        payload_at,
        step,
    } = fragment;
    let priority = head.priority();
    let markers = head.markers();
    let crate::inbound::FragmentHead {
        reliable, sn, more, ..
    } = head;
    if leaves_request(
        step.may_stop,
        more,
        rejoin.staged(reliable, priority),
        unit.len().saturating_sub(payload_at),
        on_event,
    ) {
        return (DatagramPath::FragmentInPlace, 0, true);
    }
    if leaves_answer(
        step.may_stop,
        more,
        rejoin.staged(reliable, priority),
        unit.len().saturating_sub(payload_at),
        on_event,
    ) {
        return (DatagramPath::FragmentInPlace, 0, true);
    }
    let carried = unit.len().saturating_sub(payload_at);
    let missing = match admit_fragment(read_for, engine, &head, carried, step.received_ms, on_event)
    {
        HeadAdmission::Admitted { missing } => missing,
        HeadAdmission::Dropped | HeadAdmission::Ended => {
            return (DatagramPath::FragmentInPlace, unit.len(), false)
        }
    };
    on_event.fragment(crate::driver_loop::InPlaceFragment::of_head(
        unit, payload_at, &head,
    ));
    // What the handshake settled, read off the receive state the admitted Open wrote it in: the
    // markers rule; and the session's configured message bound.
    let ring = read_for.peer.gates().ring();
    let number = crate::sn::from_wire(sn) & ring;
    let fragment = FaceFragment {
        reliable,
        follows: missing == 0,
        sn: number,
        after: crate::sn::last_before(ring, number, missing),
        more,
        priority,
        markers: read_for.peer.honours_fragment_markers().then_some(markers),
        first_after_gap: crate::reassembly_dispatch::FirstAfterGap::of_policy(
            read_for.actions.params.policy.fragment_first_after_gap(),
        ),
        payload: unit.get(payload_at..).unwrap_or_default(),
    };
    let max_bytes = read_for.actions.params.link_rx.max_message_size;
    // A rejoined message's records count nothing: its fragments were counted as they came.
    #[cfg(all(feature = "transport-stats", feature = "alloc"))]
    let mut count_none = |_: &crate::network_message::RecordClass<'_>| {};
    // The session's namespace strips each rejoined record's key, as a `Frame`'s.
    #[cfg(feature = "routing-namespace")]
    let mut admit = crate::session_actions::NamespaceAdmit(read_for.actions);
    let face = crate::driver_loop::ChainFace::new(
        read_for.actions.chain_rules(),
        None,
        // A rejoined message that does not decode is reported and dropped; the session goes on.
        true,
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        &mut count_none,
    );
    #[cfg(feature = "routing-namespace")]
    let face = face.with_admission(&mut admit);
    let mut dropped_by_decode = None;
    let rejoined = rejoin.fragment(fragment, max_bytes, |chain| {
        dropped_by_decode = crate::driver_loop::walk_rejoined(
            chain,
            (reliable, sn, priority),
            face,
            &mut *on_event,
        );
    });
    if rejoined.rejoin == Rejoin::NoBuffer {
        crate::diag_debug!(
            target: crate::diag::LINK_TARGET,
            "the first fragment of a message found no room to join it in: the session closes"
        );
        step_session(
            engine,
            crate::session_fsm_unicast::SessionFsmUnicastEvent::SessionClose,
            &mut crate::face_read::walk::Around(on_event),
        );
        return (DatagramPath::FragmentClosed, unit.len(), false);
    }
    if let Some(parse_err) = dropped_by_decode {
        on_event.event(crate::driver_loop::IterationEvent::Poll(
            &DriverLoopOutcome::ParseError(parse_err),
        ));
    }
    if let Some(told) = rejoined.told() {
        tell_answer(on_event, told);
    }
    if let Some(reason) = rejoined.dropped {
        on_event.event(crate::driver_loop::IterationEvent::ReassemblyDropped(
            reason,
        ));
    }
    (DatagramPath::FragmentInPlace, unit.len(), false)
}

/// The chain key's peer half of the fragments the link of `actions` carries: where the link's
/// receive keys its chains by the link's peer (`ChainPeers::LINK_KEYED`), at most
/// `PEER_KEY_MAX` bytes of its zid, and how many; otherwise the empty key, with no lock taken.
#[cfg(feature = "reassembly")]
fn chain_peer<R, T, P>(
    actions: &SessionLinkActions<R, T>,
) -> ([u8; crate::reassembly_dispatch::PEER_KEY_MAX], usize)
where
    R: SessionRuntime,
    T: TimeSource,
    P: crate::reassembly_dispatch::ChainPeers,
{
    let mut peer = [0u8; crate::reassembly_dispatch::PEER_KEY_MAX];
    let peer_len = if P::LINK_KEYED {
        actions.fact_remote_peer_zid(|zid| {
            let zid: &[u8] = zid.as_deref().unwrap_or(&[]);
            for (to, from) in peer.iter_mut().zip(zid) {
                *to = *from;
            }
            zid.len().min(crate::reassembly_dispatch::PEER_KEY_MAX)
        })
    } else {
        0
    };
    (peer, peer_len)
}

/// How [`control_unit`] reads a unit no record walk reads: by the verdict of the step of a link
/// whose session is not open, before anything of it is read ([`step_verdict`]); the transport
/// message at its front; or a `Frame` or a `Fragment` [`read_unit`] refused whole ([`Refused`]),
/// with the error its head's decode gave, or none for a head that decoded and whose own extension
/// chain a participant must refuse.
#[cfg(feature = "codec-frame")]
#[derive(Clone, Copy)]
enum ControlRead {
    Step(crate::link_step::LinkStep),
    Message(crate::link_step::LinkStep),
    Refused(Option<crate::parse_error::InboundParseError>),
}

/// The one body of the units [`dispatch_unit`] hands no record walk, the control units, the
/// refused one and the one out of its link's step, answered with how many bytes of `unit` they
/// were, or `None` for a unit the step takes, which is read on. A control unit is the
/// transport message at its front that carries no data (a handshake message, a KeepAlive, a
/// Close, and any message this build reads no data from), read where the link holds it and
/// judged as the session's machine judges it ([`read_control_in_place`]); the reader of the
/// datagram goes on from where the message ended, as upstream's batch walk does, past a message of
/// an open session, and is done with it past one of the establishment. A refused unit
/// is not decoded a second time: the session takes `framing.error`, and `on_event` is told the
/// error the head's decode gave, or, for a refused extension chain, the step: one transport message
/// read, as a control message counts one. Either way the engine takes the event the read decided,
/// then `on_event` is told the outcome. Nothing is copied onto the heap and nothing is parked.
///
/// A `Fragment` of a build that reassembles none reads as a message the reader does not take, a
/// framing error, so the receive links no owned decode of any transport message.
///
/// Two frames, each only as deep as its own work: the read and the judgement
/// ([`read_control_in_place`], whose working copies of the views, facts and chain are gone before
/// the engine moves), and the engine taking the event here, whose answer to a handshake (the next
/// message written and sent) is the deepest path the receive reaches.
#[cfg(feature = "codec-frame")]
// Out of line: it is the path of a handshake, a KeepAlive, a Close and a refusal, which is not the
// path of the traffic. Inlined into the dispatch of a unit, the outcome it tells and the decode of
// a handshake body and its extension chain (a few KB of arrays) are part of the frame of every
// Frame the session receives.
#[inline(never)]
fn control_unit<R: SessionRuntime, T: TimeSource, F: crate::driver_loop::EventSink + ?Sized>(
    unit: &[u8],
    read: ControlRead,
    read_for: ReadFor<'_, R, T>,
    engine: &mut SessionEngine<R, T>,
    on_event: &mut F,
) -> Option<usize> {
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    #[cfg_attr(
        not(all(
            feature = "accept-cookie",
            feature = "codec-init-body",
            feature = "session-unicast-accept"
        )),
        allow(unused_mut)
    )]
    let (mut outcome, mut decided, used) = match read {
        ControlRead::Step(at) => step_verdict(at, unit, read_for.actions)?,
        ControlRead::Message(at) => read_control_in_place(unit, at, read_for),
        ControlRead::Refused(Some(error)) => (
            DriverLoopOutcome::ParseError(error),
            Some(E::FramingError),
            unit.len(),
        ),
        ControlRead::Refused(None) => {
            #[cfg(any(feature = "transport-stats", feature = "resource-snapshot"))]
            note_rx_transport_message(read_for.actions);
            (
                DriverLoopOutcome::AdvancedFsm,
                Some(E::FramingError),
                unit.len(),
            )
        }
    };
    // A link this node's admission refused (`decide_admitted`) is told so by the Close the read
    // writes on it, made under what the host's sends on the link are made under, as the answer to
    // a peer's Close is, so it is never written beside another thread's send. A peer's own refusal
    // comes with its Close for the machine to take (`decided`), and writes nothing here.
    #[cfg(all(
        feature = "link-admission",
        target_has_atomic = "ptr",
        any(feature = "codec-init-body", feature = "codec-open-body"),
        wz_frame_admission
    ))]
    if decided.is_none() && matches!(outcome, DriverLoopOutcome::LinkRefused) {
        refuse_link(
            read_for.actions,
            engine,
            &mut crate::face_read::walk::Around(&mut *on_event),
        );
    }
    // The InitSyn that is answered already, read again for the same answer (`step_verdict`): the
    // machine awaits its peer's OpenSyn as before.
    #[cfg(all(
        feature = "accept-cookie",
        feature = "codec-init-body",
        feature = "session-unicast-accept"
    ))]
    if matches!(decided, Some(E::InitSynReceived))
        && engine.get_current_state()
            == crate::session_fsm_unicast::SessionFsmUnicastState::SentInitAck
    {
        decided = None;
        outcome = if read_for.actions.answer_init_again() {
            DriverLoopOutcome::HandshakeStrayReplayed
        } else {
            DriverLoopOutcome::HandshakeStrayIgnored
        };
    }
    if let Some(event) = decided {
        let mut sink = crate::face_read::walk::Around(&mut *on_event);
        // A client's established session answers its peer's Close where its `loss-close` policy
        // owes a Close on a link it lets go of: zenoh-pico's client reads the Close as a failed
        // read (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
        // `ret = _Z_ERR_CONNECTION_CLOSED;`), and its read task's failure closes its transport
        // with EXPIRED as every other failure does, letting the link go at once. The answer is
        // written here and the machine is told the peer's Close: a session the peer closed waits
        // for nothing more of its link. Over a stream alone, which carries this session and no
        // other: a datagram reaches whoever holds the address now, and a peer that dials again
        // from it would read the answer to its last session as the answer to its InitSyn.
        #[cfg(feature = "codec-close")]
        if matches!(event, E::PeerClose)
            && read_for.actions.link.brings_each_once()
            && read_for.actions.is_established()
            && failing_event(&read_for.actions.params, true, event) != event
        {
            crate::driver_loop::EventSink::sends(
                &mut sink,
                true,
                crate::thin_call::Step::new(&mut || {
                    read_for.actions.answer_peer_close();
                }),
            );
        }
        step_session(engine, event, &mut sink);
    }
    on_event.event(crate::driver_loop::IterationEvent::Poll(&outcome));
    // What the step left the link reading an undeclared id by is told after it, once the
    // engine took the message (an acceptor lets its agreement go with the InitAck it sent, and an
    // OpenSyn's cookie puts it back), so every reader of the link's records reads it alike.
    #[cfg(any(feature = "static-key-ids", feature = "shared-key-ids"))]
    if matches!(outcome, DriverLoopOutcome::AdvancedFsm) {
        on_event.event(crate::driver_loop::IterationEvent::KeyTable(
            read_for.actions.key_table_reading(),
        ));
    }
    Some(used)
}

/// The reading half of [`control_unit`], out of line so the message it read (the
/// views of the unit it judged by) is gone before the engine takes the event the judgement
/// decided. The message is read where it lies (`inbound::read_control`): a handshake body is
/// judged by the document's view of the unit, and nothing of it is copied out but the
/// extension chain its readers take.
#[cfg(feature = "codec-frame")]
#[inline(never)]
fn read_control_in_place<R: SessionRuntime, T: TimeSource>(
    unit: &[u8],
    at: crate::link_step::LinkStep,
    read_for: ReadFor<'_, R, T>,
) -> (
    DriverLoopOutcome,
    Option<crate::session_fsm_unicast::SessionFsmUnicastEvent>,
    usize,
) {
    use crate::link_step::Message;
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    // Off an open session the step's verdict judged it ([`step_verdict`]).
    #[cfg(feature = "datagram-close-tag")]
    if at == crate::link_step::LinkStep::Open && of_another_session(at, unit, read_for.actions) {
        return (DriverLoopOutcome::HandshakeStrayIgnored, None, unit.len());
    }
    // Judged where the read wrote it: the message's facts are borrowed out of it.
    let mut message = crate::inbound::ControlRead::UNREAD;
    let read = crate::inbound::read_control(read_for.actions.chain_rules(), unit, &mut message);
    let used = match read {
        Ok(used) => used,
        Err(err) => {
            return (
                DriverLoopOutcome::ParseError(err),
                Some(E::FramingError),
                unit.len(),
            )
        }
    };
    let facts = message.facts();
    // Compiled only where the line is written: a build without `log` keeps no look at the facts.
    #[cfg(all(feature = "codec-close", feature = "log"))]
    if let crate::inbound::ControlFacts::Close { reason, session } = facts {
        crate::diag_debug!(
            target: crate::diag::LINK_TARGET,
            "close received reason={reason} session={session} from {}",
            crate::diag::PeerId(read_for.actions.peer_session_zid().as_deref())
        );
    }
    // A step of the establishment is one message, and upstream reads one of a batch there: what
    // follows the message in its batch goes with it.
    let used = if at == crate::link_step::LinkStep::Open {
        used
    } else {
        unit.len()
    };
    let got = Message::of_header(unit.first().copied());
    let policy = read_for.actions.params.policy.handshake_stray_message();
    // Off an open session the step's verdict took the message before it was read
    // ([`step_verdict`]), so only an open session passes one over here, by its row of the step's
    // table. An id no transport message has is never passed over: where the next message starts is
    // not known past it, and it ends the session below.
    let passed_over = !matches!(facts, crate::inbound::ControlFacts::Unread(_))
        && at == crate::link_step::LinkStep::Open
        && !crate::link_step::open_takes(got);
    // A late handshake message an open session passes over in silence is no sign of its peer's
    // life, and nothing of one is recorded either way.
    let silent =
        passed_over && got.of_handshake() && crate::link_step::established_drops_silently(policy);
    // A control message is rare beside a `Frame`, so its stamp reads the clock rather than the
    // in-place read carrying the turn's time through every call down to it.
    if !passed_over {
        read_for
            .actions
            .observe_control(facts, crate::session_actions::ReadClock);
    } else if !silent {
        read_for.actions.stamp_rx_activity();
    }
    // R2825 — one transport message read off the front of the unit.
    #[cfg(any(feature = "transport-stats", feature = "resource-snapshot"))]
    note_rx_transport_message(read_for.actions);
    // Read for its length alone. One whose extension chain must be refused ended the read above,
    // and with it the session, as any message's does.
    if passed_over {
        let outcome = if silent {
            DriverLoopOutcome::HandshakeStrayIgnored
        } else {
            DriverLoopOutcome::SideEffectOnly
        };
        return (outcome, None, used);
    }
    // A Close of this try alone ends nothing of a dial, which hears its peer until its turn is over.
    #[cfg(feature = "codec-close")]
    if let (
        crate::link_step::LinkStep::Awaits(Message::InitAck | Message::OpenAck),
        crate::inbound::ControlFacts::Close { reason, .. },
    ) = (at, facts)
    {
        if read_for.actions.hears_past_close(*reason) {
            return (DriverLoopOutcome::HandshakeStrayIgnored, None, used);
        }
    }
    let mut decided = None;
    let outcome = match crate::inbound::control_event(facts) {
        Some(event) => decide_admitted(event, facts, message.chain(), &mut decided, read_for),
        None => match facts {
            #[cfg(feature = "codec-keep-alive")]
            crate::inbound::ControlFacts::KeepAlive => DriverLoopOutcome::SideEffectOnly,
            // A `Frame` or a `Fragment` the in-place reader did not read is read no further.
            _ => {
                decided = Some(E::FramingError);
                DriverLoopOutcome::AdvancedFsm
            }
        },
    };
    (outcome, decided, used)
}

/// The accounting of a unit's bytes, the on-the-wire total, before anything is decoded out of
/// it.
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
/// the lean wire has no envelope, no SN and no per-priority conduit). A unit its
/// link keeps is read from where an earlier step stopped in it, and stops where
/// the host takes no further, as a `Frame` does (`step`).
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
    step: UnitStep,
    on_event: &mut F,
) -> UnitRead {
    let UnitStep {
        resume,
        may_stop,
        received_ms,
    } = step;
    let from = resume.unwrap_or(0);
    let carrier = RecordCarrier {
        reliable: true,
        sn: 0,
        priority: crate::qos::Priority::DEFAULT,
        #[cfg(feature = "alloc")]
        has_ext: false,
        may_stop,
    };
    let walked = walk_records_in_place(
        actions.chain_rules(),
        unit.get(from..).unwrap_or_default(),
        carrier,
        UnitFrame::default(),
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        &mut |class: &crate::network_message::RecordClass<'_>| count_rx_record(actions, class),
        #[cfg(feature = "routing-namespace")]
        &mut crate::session_actions::NamespaceAdmit(actions),
        // A link of a build that strips no namespace asks nothing of a record before it is lent.
        #[cfg(all(feature = "multicast-declarations", not(feature = "routing-namespace")))]
        &mut (),
        on_event,
    );
    match walked {
        Ok((read, stopped)) => {
            let read = from.saturating_add(read);
            // The receipt of the transport message the batch is, which keeps the
            // peer's lease as a `Frame`'s head does (`admit_head_in_place`).
            actions.stamp_rx_activity_at(received_ms);
            // R2825 — a lean datagram is ONE transport message whatever it
            // carries, which is how upstream's lowlatency rx counts it: as it is
            // read to its end.
            #[cfg(any(feature = "transport-stats", feature = "resource-snapshot"))]
            if read == unit.len() || !stopped {
                note_rx_transport_message(actions);
            }
            if stopped {
                return (DatagramPath::LowLatencyInPlace, read, true);
            }
        }
        Err(parse_err) => end_by(engine, UnitEnd::Unread(parse_err), on_event),
    }
    (DatagramPath::LowLatencyInPlace, unit.len(), false)
}

/// Why a unit the receive reads no further ends its link ([`end_by`]).
#[cfg(feature = "codec-frame")]
#[derive(Clone, Copy)]
enum UnitEnd {
    /// The records of a batch do not decode: the session takes `framing.error`, as both reference
    /// implementations end a batch they cannot read. One of a record whose id names no message ends
    /// the link with nothing on the wire, as `link.lost` does, for the same cause.
    Unread(crate::parse_error::InboundParseError),
    /// A gate of a `Frame` or a `Fragment` ends the link ([`refuse_frame`]).
    Lost(crate::link::LostCause),
}

/// A unit the receive reads no further ends its link: the session's machine takes the event `end`
/// names, then `on_event` is told why. One body for the gates that end a link and the batch that
/// does not decode, so the machine's step and the report are compiled once for them.
#[cfg(feature = "codec-frame")]
#[cold]
#[inline(never)]
fn end_by<R: SessionRuntime, T: TimeSource, F: crate::driver_loop::EventSink + ?Sized>(
    engine: &mut SessionEngine<R, T>,
    end: UnitEnd,
    on_event: &mut F,
) {
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    let (event, outcome) = match end {
        UnitEnd::Unread(parse_err) => {
            let mut event = E::FramingError;
            if let crate::parse_error::InboundParseError::UnassignedId { .. } = parse_err {
                // The event it ends by names no cause (`end_cause_of`).
                if let Some((cause, how)) = end_cause_of(event) {
                    engine.policy().actions().note_end(cause, how);
                }
                event = E::LinkLost;
            }
            (event, DriverLoopOutcome::ParseError(parse_err))
        }
        UnitEnd::Lost(cause) => {
            // The event names no cause (`end_cause_of`).
            #[cfg(feature = "call-cause")]
            engine.policy().actions().note_end_cause(cause.link_cause());
            (E::LinkLost, DriverLoopOutcome::LinkLost(cause))
        }
    };
    step_session(
        engine,
        event,
        &mut crate::face_read::walk::Around(&mut *on_event),
    );
    on_event.event(crate::driver_loop::IterationEvent::Poll(&outcome));
}

/// How many bytes of a `Frame`'s `payload` its records take: all of it, or the bytes before the
/// batch's next transport message. Read by the session's own walk of a lent payload
/// ([`crate::driver_loop::LentWalk::unlent`]), which steps over each record and hands `on_event`
/// none, so a receive reads records with one reader whether it lends them or not. A walk that
/// fails cannot say where the records end, and answers all of it, as a frame whose records do not
/// decode is read no further.
///
/// `late` is the frame's head where a key it declares may be news
/// ([`SessionLinkActions::brings_late_keys`]): `on_event` is handed each such declaration
/// it takes ([`EventSink::takes_late_key`](crate::driver_loop::EventSink::takes_late_key)), and no
/// other record.
// Out of line: no Frame of the traffic is dropped, and the walk it makes is as large as the one that
// reads a Frame.
#[cfg(feature = "codec-frame")]
#[cold]
#[inline(never)]
fn pass_over_records<F: crate::driver_loop::EventSink + ?Sized>(
    rules: crate::ext_admit::ChainRules,
    payload: &[u8],
    late: Option<crate::peer_row::RxHead>,
    on_event: &mut F,
) -> usize {
    // Records stepped over are no records received: none is counted.
    #[cfg(all(feature = "transport-stats", feature = "alloc"))]
    let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
    let (sn, priority) = late.map_or((0, crate::qos::Priority::DEFAULT), |head| {
        (head.sn, head.priority)
    });
    let mut walk = crate::driver_loop::LentWalk::new(
        rules,
        payload,
        true,
        sn,
        priority,
        false,
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        &mut uncounted,
    )
    .unlent(late.is_some());
    on_event
        .walk_lent(&mut walk)
        .map_or(payload.len(), |(read, _)| read)
}

/// What the unit a link holds `part` of says as far as it came: the first answer in it
/// ([`IterationEvent::AnswerComes`]), one of the records of a `Frame` or of a lean batch, or the message a
/// `Fragment` begins or goes on with in `router`; of a part that answers nothing one by one, and of one
/// that ends before it says so, as every one of a batch sent compressed, that something comes
/// ([`IterationEvent::PartComes`]); and nothing of a link's own control message.
///
/// Read at most once in a millisecond the link received in, as a get counts its time in those: a
/// stream that runs brings many parts in one, and each part of a long batch is read from its front.
#[cfg(wz_hears_parts)]
pub(crate) fn part_answers<R, T, Router, F>(
    part: &[u8],
    actions: &SessionLinkActions<R, T>,
    router: &mut Router,
    on_event: &mut F,
) -> Option<crate::driver_loop::IterationEvent<'static, 'static>>
where
    R: SessionRuntime,
    T: TimeSource,
    Router: RxReassembly,
    F: crate::driver_loop::EventSink + ?Sized,
{
    use crate::driver_loop::IterationEvent;
    let now_ms = actions.clock.now_monotonic_ms();
    if (actions.link).fact_last_inbound_at(|heard| *heard == Some(now_ms)) {
        return None;
    }
    #[cfg(feature = "transport-compression")]
    let part = if actions.compresses_batches() {
        crate::compression::sent_plain(part).unwrap_or_default()
    } else {
        part
    };
    let said = |answered: Option<_>| {
        Some(answered.map_or(IterationEvent::PartComes, IterationEvent::AnswerComes))
    };
    #[cfg(not(feature = "reassembly"))]
    let _ = router;
    let mut units = part;
    while !units.is_empty() {
        let payload_at = match read_unit(units, actions) {
            Unit::Frame(_, payload_at) => payload_at,
            #[cfg(feature = "reassembly")]
            Unit::Fragment(head, payload_at) => {
                let first = units.get(payload_at..).unwrap_or_default();
                let channel = (head.reliable, head.priority());
                return said(router.answer_under_way(channel, first, actions));
            }
            #[cfg(feature = "transport-lowlatency")]
            Unit::Lean => 0,
            Unit::Control | Unit::Refused(..) => return None,
        };
        let payload = units.get(payload_at..).unwrap_or_default();
        let first = core::cell::Cell::new(None);
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        let mut uncounted = |_: &crate::network_message::RecordClass<'_>| {};
        let mut walk = crate::driver_loop::LentWalk::new(
            actions.chain_rules(),
            payload,
            true,
            0,
            crate::qos::Priority::DEFAULT,
            false,
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            &mut uncounted,
        )
        .up_to_answer(&first);
        let walked = on_event.walk_lent(&mut walk);
        // A record that does not read is one the part ends in.
        let (None, Ok((read, _))) = (first.get(), walked) else {
            return said(first.get());
        };
        units = payload.get(read..).unwrap_or_default();
    }
    said(None)
}

/// What `reasm` holds of the message the fragments of `channel` go on with, in the session of
/// `actions`: none where the next begins one.
#[cfg(all(feature = "reassembly", wz_hears_parts))]
pub(crate) fn staged_for<'r, R, T, const SLOTS: usize, const CAP: usize, S, P>(
    reasm: &'r ReassemblyDispatcher<SLOTS, CAP, S, P>,
    (reliable, priority): (bool, crate::qos::Priority),
    actions: &SessionLinkActions<R, T>,
) -> &'r [u8]
where
    R: SessionRuntime,
    T: TimeSource,
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers,
{
    let (peer_key, peer_len) = chain_peer::<R, T, P>(actions);
    // The plan reads the chain a fragment is of, and nothing else of it.
    let plan = reasm.plan(&ReassemblyFragment {
        peer_key: peer_key.get(..peer_len).unwrap_or_default(),
        reliable,
        sn: 0,
        more: 1,
        payload: &[],
        priority,
        markers: crate::extfragment::FragmentMarkers::default(),
    });
    reasm.staged(&plan)
}

/// The admissible `Frame` at the front of a unit, read where it lies once its head passed the
/// gates ([`admit_head_in_place`]): how far into the unit the read went, and whether it stopped
/// before a record of the `Frame` because the host had no room for it (`may_stop`, a link that
/// keeps its datagram). `read` names where the next record starts in a `Frame` an earlier step
/// stopped in (its head was admitted then, and its records are read on from there) and when the
/// datagram was received, the stamp an admitted head moves the link's last receipt to.
#[cfg(feature = "codec-frame")]
#[inline(always)]
fn frame_in_place<R: SessionRuntime, T: TimeSource, F: crate::driver_loop::EventSink + ?Sized>(
    unit: &[u8],
    frame: UnitFrame<'_>,
    head: crate::inbound::FrameHead<crate::inbound::InPlaceExtChain>,
    read: FrameRead,
    read_for: ReadFor<'_, R, T>,
    engine: &mut SessionEngine<R, T>,
    on_event: &mut F,
) -> (usize, bool) {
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
        ..
    } = head;
    // A resumed frame's head was admitted by the step that stopped in it.
    if !resumed {
        let gates = HeadGates {
            head: crate::peer_row::RxHead {
                priority,
                reliable,
                sn,
            },
            received_ms,
            unit: HeadOf::Frame,
        };
        let admission = if crate::sn::GAPS_ARE_REACTED_TO && reliable && records_at >= unit.len() {
            admit_repeated(read_for, engine, gates, on_event)
        } else {
            admit_head_in_place(read_for, engine, gates, on_event)
        };
        match admission {
            HeadAdmission::Admitted { .. } => {}
            // A frame the SN gate refused is dropped with its records, and the batch goes on
            // behind them: a frame of the other reliability may follow it in the same batch.
            // Upstream drains the refused frame's reader and reads on
            // (`commons/zenoh-codec/src/transport/frame.rs` @
            // `impl<R: BacktrackableReader> Drop for FrameReader<'_, R> {`).
            HeadAdmission::Dropped => {
                core::hint::cold_path();
                let late = Some(gates.head)
                    .filter(|head| read_for.actions.brings_late_keys(read_for.peer, *head));
                let end = records_at.saturating_add(pass_over_records(
                    read_for.actions.chain_rules(),
                    unit.get(records_at..).unwrap_or_default(),
                    late,
                    on_event,
                ));
                return (end, false);
            }
            // A refusal that ends the link reads nothing more.
            HeadAdmission::Ended => {
                core::hint::cold_path();
                return (unit.len(), false);
            }
        }
    }
    let carrier = RecordCarrier {
        reliable,
        sn,
        priority,
        #[cfg(feature = "alloc")]
        has_ext,
        may_stop,
    };
    let walked = walk_records_in_place(
        read_for.actions.chain_rules(),
        // The records begin after the frame's head, or where a stopped walk left them, both
        // within the unit.
        unit.get(records_at..).unwrap_or_default(),
        carrier,
        frame,
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        &mut |class: &crate::network_message::RecordClass<'_>| {
            count_rx_record(read_for.actions, class)
        },
        #[cfg(feature = "routing-namespace")]
        &mut crate::session_actions::NamespaceAdmit(read_for.actions),
        // A link of a build that strips no namespace asks nothing of a record before it is lent.
        #[cfg(all(feature = "multicast-declarations", not(feature = "routing-namespace")))]
        &mut (),
        on_event,
    );
    match walked {
        // The walk ends at a transport message of the same batch (a second Frame header, a
        // KeepAlive): the unit goes on from there. Or it stopped before a record, which the next
        // step reads from.
        Ok((read, stopped)) => (records_at.saturating_add(read), stopped),
        Err(parse_err) => {
            core::hint::cold_path();
            end_by(engine, UnitEnd::Unread(parse_err), on_event);
            (unit.len(), false)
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
                all(feature = "session-unicast", feature = "alloc",)
            )
        ),
        all(
            feature = "codec-frame",
            feature = "session-unicast",
            feature = "storage-profile"
        )
    ))
))]
impl RecordCarrier {
    pub(crate) fn rejoined(reliable: bool, sn: u64, priority: crate::qos::Priority) -> Self {
        Self {
            reliable,
            sn,
            priority,
            #[cfg(feature = "alloc")]
            has_ext: false,
            may_stop: false,
        }
    }
}

/// Walk `payload`'s records where they lie and lend each to `on_event` before the next is read:
/// the walk of the session's sink (`EventSink::walk_lent`), the one a group's member's records go
/// through as well, handed no member's column. `count` is told the class of each record
/// (`transport-stats`): a `Frame`'s count, a rejoined message's count nothing. `ingress` is what
/// the walk asks of each record before it is lent (`crate::lent_ingress`): the session's namespace
/// (`routing-namespace`), which strips each record's key in place or drops it, or nothing.
#[cfg(feature = "codec-frame")]
pub(crate) fn walk_records_in_place<F: crate::driver_loop::EventSink + ?Sized>(
    rules: crate::ext_admit::ChainRules,
    payload: &[u8],
    carrier: RecordCarrier,
    frame: UnitFrame<'_>,
    #[cfg(all(feature = "transport-stats", feature = "alloc"))] count: &mut dyn FnMut(
        &crate::network_message::RecordClass<'_>,
    ),
    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    ingress: &mut dyn crate::lent_ingress::LentIngress,
    on_event: &mut F,
) -> Result<(usize, bool), crate::parse_error::InboundParseError> {
    let walk = crate::driver_loop::LentWalk::new(
        rules,
        payload,
        carrier.reliable,
        carrier.sn,
        carrier.priority,
        carrier.may_stop,
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        count,
    );
    #[cfg(feature = "alloc")]
    let walk = walk.with_ext(carrier.has_ext);
    #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
    let walk = walk.with_admission(ingress);
    #[cfg(feature = "rx-shared-bytes")]
    let walk = walk.with_frame(frame);
    #[cfg(not(feature = "rx-shared-bytes"))]
    let _ = frame;
    #[cfg(wz_tells_undecoded)]
    let walk = walk.ending_link();
    let mut walk = walk;
    on_event.walk_lent(&mut walk)
}

/// Lend `on_event` `record`, which it kept behind a Request of the link `actions` is of
/// ([`EventSink::keep_in_line`](crate::driver_loop::EventSink::keep_in_line)), as the walk of its frame
/// would have, offered to the session's namespace now: how far the walk went, and whether, where
/// `may_stop`, the host left it to be lent again.
#[cfg(all(
    feature = "codec-frame",
    feature = "session-unicast",
    feature = "storage-profile"
))]
pub fn lend_in_line<R: SessionRuntime, T: TimeSource, F: crate::driver_loop::EventSink + ?Sized>(
    actions: &SessionLinkActions<R, T>,
    record: crate::driver_loop::LineRecord<'_>,
    may_stop: bool,
    on_event: &mut F,
) -> Result<(usize, bool), crate::parse_error::InboundParseError> {
    #[cfg(feature = "routing-namespace")]
    let mut admit = crate::session_actions::NamespaceAdmit(actions);
    let walk = crate::driver_loop::LentWalk::in_line(actions.chain_rules(), record, may_stop);
    #[cfg(feature = "routing-namespace")]
    let walk = walk.with_admission(&mut admit);
    let mut walk = walk;
    on_event.walk_lent(&mut walk)
}

/// The bits of a network message's first byte that name it.
#[cfg(all(
    feature = "reassembly",
    feature = "codec-request",
    feature = "rx-request"
))]
const MESSAGE_ID: u8 = 0x1f;

/// Whether a fragment is left unread for the host, which takes no Request now
/// ([`EventSink::leaves_request`](crate::driver_loop::EventSink::leaves_request)): the last of its
/// message (`more` unset) in a datagram its link keeps (`may_stop`). `staged` is what its chain
/// holds, whose first byte says which message it is, and `last` the bytes its last fragment adds. No
/// other message is asked of, so the read of a peer's answers goes on past one, and a build that
/// reads no Request leaves none. Asked before the fragment passes a gate, so one left has moved
/// nothing: its chain keeps its place, and the fragment is read again whole.
#[cfg(feature = "reassembly")]
fn leaves_request<F: crate::driver_loop::EventSink + ?Sized>(
    may_stop: bool,
    more: bool,
    staged: &[u8],
    last: usize,
    on_event: &mut F,
) -> bool {
    #[cfg(all(feature = "codec-request", feature = "rx-request"))]
    {
        may_stop
            && !more
            && staged
                .first()
                .is_some_and(|head| head & MESSAGE_ID == wz_codecs::wire_const::N_MID_REQUEST)
            && on_event.leaves_request(staged.len().saturating_add(last))
    }
    #[cfg(not(all(feature = "codec-request", feature = "rx-request")))]
    {
        let _ = (may_stop, more, staged, last, on_event);
        false
    }
}

/// [`leaves_request`] of an answer to a get, or a Declare, the host has no place for
/// ([`EventSink::leaves_answer`](crate::driver_loop::EventSink::leaves_answer)): what its chain holds
/// says what it is, so it is asked of no other message. Of any message that is no Request while the host
/// keeps one the message stands behind, the host is asked whether it has room to keep it instead
/// ([`EventSink::leaves_in_line`](crate::driver_loop::EventSink::leaves_in_line)).
#[cfg(feature = "reassembly")]
fn leaves_answer<F: crate::driver_loop::EventSink + ?Sized>(
    may_stop: bool,
    more: bool,
    staged: &[u8],
    last: usize,
    on_event: &mut F,
) -> bool {
    let Some(header) = staged.first().filter(|_| may_stop && !more) else {
        return false;
    };
    let wire = staged.len().saturating_add(last);
    // A build that reads no Request keeps none for a message to stand behind.
    #[cfg(all(feature = "codec-request", feature = "rx-request"))]
    if header & MESSAGE_ID != wz_codecs::wire_const::N_MID_REQUEST && on_event.stands_behind() {
        core::hint::cold_path();
        return on_event.leaves_in_line(staged, wire);
    }
    crate::network_message::may_be_left(*header) && on_event.leaves_answer(staged, wire)
}

/// The admissible `Fragment` at the front of a unit, staged into its chain's
/// slot from where it lies ([`dispatch_datagram_reassembling`]).
// Cold and out of line: a datagram's unit is a Frame on the traffic's path, and inlined the stage
// of a fragment and the read of the message it completes were part of that path's body.
#[cfg(feature = "reassembly")]
#[cold]
#[inline(never)]
pub(crate) fn fragment_in_place<
    R,
    T,
    const SLOTS: usize,
    const CAP: usize,
    S,
    P,
    F: crate::driver_loop::EventSink + ?Sized,
>(
    fragment: FragmentUnit<'_>,
    read_for: ReadFor<'_, R, T>,
    engine: &mut SessionEngine<R, T>,
    reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
    on_event: &mut F,
) -> UnitRead
where
    R: SessionRuntime,
    T: TimeSource,
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers,
{
    let FragmentUnit {
        unit,
        head,
        payload_at,
        step,
    } = fragment;
    let UnitStep {
        may_stop,
        received_ms: now_ms,
        ..
    } = step;
    let priority = head.priority();
    let markers = head.markers();
    let crate::inbound::FragmentHead {
        reliable, sn, more, ..
    } = head;
    // Copied out of the facts first: the Router delivers a completed chain from inside the
    // ingest, and what the delivery dispatches must not run under the facts' lock.
    let (peer_key, peer_len) = chain_peer::<R, T, P>(read_for.actions);
    let peer_key = peer_key.get(..peer_len).unwrap_or_default();
    // What the handshake settled, read off the receive state the admitted Open wrote it in, as
    // the copying loop's report reads it: the markers rule and the SN ring; and the session's
    // configured message bound.
    reasm.set_fragmentation_markers(read_for.peer.honours_fragment_markers());
    let fragment = ReassemblyFragment {
        peer_key,
        reliable,
        sn,
        more: u8::from(more),
        payload: unit.get(payload_at..).unwrap_or_default(),
        priority,
        markers,
    };
    // A reliable message is not lost for want of a reassembly buffer. Asked once the fragment's SN
    // gate's verdict is read and before the gate takes it, so a fragment the gate would drop is
    // dropped, and one left unread has moved no channel and is judged again when it is read: where
    // the link keeps the datagram, a reliable fragment that would open a chain the session's pool
    // has no buffer for is left unread, and the link is read on from it once a chain gives its
    // buffer back, its input held back meanwhile. A link that keeps none (or a build with no
    // allocator) has no place to leave it in, and reading on past it would lose the message while
    // the link goes on: the session is closed instead, as zenoh-pico closes one whose buffer it
    // cannot allocate, so the peer sees the link end and not a gap in a reliable channel. The
    // Router's answer is the ingest's own reading of its slots, which the ingest takes below.
    let plan = reasm.plan(&fragment);
    if reliable
        && reasm.waits_for_buffer(&fragment, &plan)
        && read_for
            .actions
            .rx_frame_sn_admits(read_for.peer, priority, reliable, sn)
    {
        // A build that keeps a datagram for a Request alone cannot tell this stop from that one.
        if may_stop && cfg!(any(feature = "alloc", not(wz_requests_stay))) {
            return (DatagramPath::FragmentHeld, 0, true);
        }
        crate::diag_debug!(
            target: crate::diag::LINK_TARGET,
            "the first fragment of a reliable message found no room to join it in, on a link that \
             keeps no input: the session closes"
        );
        step_session(
            engine,
            crate::session_fsm_unicast::SessionFsmUnicastEvent::SessionClose,
            &mut crate::face_read::walk::Around(on_event),
        );
        return (DatagramPath::FragmentClosed, unit.len(), false);
    }
    if leaves_request(
        may_stop,
        more,
        reasm.staged(&plan),
        fragment.payload.len(),
        on_event,
    ) {
        return (DatagramPath::FragmentInPlace, 0, true);
    }
    if leaves_answer(
        may_stop,
        more,
        reasm.staged(&plan),
        fragment.payload.len(),
        on_event,
    ) {
        return (DatagramPath::FragmentInPlace, 0, true);
    }
    // The copying `Fragment` arm's two gates, in its order.
    let carried = unit.len().saturating_sub(payload_at);
    match admit_fragment(read_for, engine, &head, carried, now_ms, on_event) {
        HeadAdmission::Admitted { .. } => {}
        HeadAdmission::Dropped | HeadAdmission::Ended => {
            return (DatagramPath::FragmentInPlace, unit.len(), false)
        }
    }
    on_event.fragment(crate::driver_loop::InPlaceFragment::of_head(
        unit, payload_at, &head,
    ));
    reasm.set_max_message_bytes(read_for.actions.params.link_rx.max_message_size);
    let sn_mask = read_for.peer.gates().ring();
    // A rejoined message's records count nothing: its fragments were counted as they came. Held
    // here, as the chain's face lends it past this statement.
    #[cfg(all(feature = "transport-stats", feature = "alloc"))]
    let mut count_none = |_: &crate::network_message::RecordClass<'_>| {};
    // The session's namespace strips each rejoined record's key, as a `Frame`'s.
    #[cfg(feature = "routing-namespace")]
    let mut admit = crate::session_actions::NamespaceAdmit(read_for.actions);
    let face = crate::driver_loop::ChainFace::new(
        read_for.actions.chain_rules(),
        None,
        // A reassembled message that does not decode is reported and dropped; the session goes
        // on, as on the copying path.
        true,
        #[cfg(all(feature = "transport-stats", feature = "alloc"))]
        &mut count_none,
    );
    #[cfg(feature = "routing-namespace")]
    let face = face.with_admission(&mut admit);
    crate::driver_loop::rejoin_fragment(reasm, fragment, plan, sn_mask, now_ms, face, on_event);
    (DatagramPath::FragmentInPlace, unit.len(), false)
}

/// What the front of a unit is, read once off its header ([`read_unit`]): the head a group
/// member's walk reads too, or on a lean lowlatency session a unit that is a batch from its first
/// byte (`Unit::Lean`).
#[cfg(feature = "codec-frame")]
use crate::unit_walk::Head as Unit;

/// The unit at `unit`'s front, by the message id its header names, read once: a `Frame`'s head,
/// and a `Fragment`'s in a build that reassembles, decoded where the unit lies and judged by its
/// own extension chain; every other id is the control arm's, which a build that reassembles none
/// reads a `Fragment` by too, as one more id it reads no data from.
#[cfg(feature = "codec-frame")]
#[inline(always)]
fn read_unit<R: SessionRuntime, T: TimeSource>(
    unit: &[u8],
    actions: &SessionLinkActions<R, T>,
) -> Unit {
    // The lean transport frames nothing (zenoh's lean receive, `codec/transport/mod.rs`): a unit
    // is a bare network message batch, or a KeepAlive or a Close, whose wire form is the same in
    // both modes and which the control arm reads as on any session. An empty unit is no batch.
    #[cfg(feature = "transport-lowlatency")]
    if actions.is_lowlatency() && actions.is_established() {
        return match unit.first().map(|header| header & 0x1F) {
            None | Some(wire_const::T_MID_KEEP_ALIVE) => Unit::Control,
            #[cfg(feature = "codec-close")]
            Some(wire_const::T_MID_CLOSE) => Unit::Control,
            Some(_) => Unit::Lean,
        };
    }
    crate::unit_walk::read_link_head(actions.chain_rules(), unit)
}

/// R77/R84 — compare the session's lease baseline against `params.lease` and
/// end the link when the window has elapsed, told as the lease's timeout: by
/// `link.failing` where the session owes its peer a Close(EXPIRED), and by the
/// quiet `link.lost` where it does not (`failing_event`).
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
/// The governing window is the lease the peer's Open said
/// ([`SessionLinkActions::adopted_lease_ms`]), as a group's member is held
/// for the one its Join said; pre-OPEN (`peer_open_lease_ms` empty) the
/// local window governs alone.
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
        // Its caller holds what its sends are made under.
        Some(deadlines) => judge_lease(
            actions,
            engine,
            now_ms,
            deadlines,
            &mut crate::driver_loop::Unread,
        ),
        None if actions.link.lease_armed() => LeaseCheckOutcome::NoBaseline,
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
    sink: &mut dyn crate::driver_loop::EventSink,
) -> LeaseCheckOutcome {
    #[cfg(any(
        feature = "declaration-sync-watch",
        feature = "declaration-sync-lose-link"
    ))]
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
        #[cfg(feature = "call-cause")]
        actions.note_given_up();
        step_session(engine, E::LinkLost, sink);
        return LeaseCheckOutcome::DeclarationsStalled;
    }
    // A first sync of the peer's that outlasted its time ends the link however long the lease
    // still has: lost where this node dialled it, which the session's reconnect dials again, and
    // closed with a generic Close where it accepted it, which nothing dials again.
    #[cfg(feature = "declaration-sync-lose-link")]
    if deadlines
        .episode
        .is_some_and(|deadline_ms| now_ms >= deadline_ms)
    {
        let event = if actions.link_accepted() {
            E::SessionClose
        } else {
            #[cfg(feature = "call-cause")]
            actions.note_given_up();
            E::LinkLost
        };
        step_session(engine, event, sink);
        return LeaseCheckOutcome::DeclarationsStalled;
    }
    if now_ms >= deadlines.expiry {
        end_as_expired(actions, engine, sink)
    } else {
        LeaseCheckOutcome::WithinLease
    }
}

/// End `actions`' link as one whose lease ran out: the one end a link comes to for a time that
/// passed on it, once it is established.
pub(crate) fn end_as_expired<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
    sink: &mut dyn crate::driver_loop::EventSink,
) -> LeaseCheckOutcome {
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    // Told as the lease's end before the event, which a Close owed may follow.
    actions.note_end_cause(crate::link::LinkCause::new(
        crate::link::LinkCauseKind::Timeout,
        0,
    ));
    let event = failing_event(&actions.params, true, E::LinkLost);
    step_session(engine, event, sink);
    LeaseCheckOutcome::Expired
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
    sink: &mut dyn crate::driver_loop::EventSink,
) -> bool {
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    if actions.take_requested_close() {
        actions.note_closed_whole();
        step_session(engine, E::SessionClose, sink);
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
    sink: &mut dyn crate::driver_loop::EventSink,
) -> bool {
    #[cfg(feature = "session-close-ingress")]
    if check_requested_close(actions, engine, sink) {
        return true;
    }
    // R2923 — a sender's blocking message found no room in `wait_before_close`:
    // the statechart's `tx.congestion.exhaust -> Closed`, which nothing raised
    // before and which, as zenoh 1.10.2 deletes the transport, sends no Close frame.
    if actions.take_congestion_close() {
        use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
        actions.note_closed_whole();
        #[cfg(feature = "call-cause")]
        actions.note_given_up();
        step_session(engine, E::TxCongestionExhaust, sink);
        return true;
    }
    // The peer deleted the transport on another link of this session: this link
    // ends as on a peer Close, without a Close frame of its own.
    #[cfg(feature = "transport-multilink")]
    if actions.take_transport_deleted() {
        use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
        actions.note_closed_whole();
        step_session(engine, E::PeerClose, sink);
        return true;
    }
    #[cfg(all(
        feature = "link-admission",
        target_has_atomic = "ptr",
        feature = "codec-open-body",
        feature = "session-unicast-accept",
        wz_frame_admission
    ))]
    if actions.take_admission_ask()
        // A link that waited and is closing for another cause is let into no node.
        && engine.get_current_state()
            == crate::session_fsm_unicast::SessionFsmUnicastState::SentInitAck
    {
        return answer_link_that_waited(actions, engine, sink);
    }
    false
}

/// Refuse a link its node's admission did not take ([`SessionLinkActions::refuse_link`]), what it
/// writes made under `sink`'s hold of the link's sends, and end its session.
#[cfg(all(
    feature = "link-admission",
    target_has_atomic = "ptr",
    any(feature = "codec-init-body", feature = "codec-open-body"),
    wz_frame_admission
))]
#[cold]
#[inline(never)]
fn refuse_link<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
    sink: &mut dyn crate::driver_loop::EventSink,
) {
    sink.sends(
        true,
        crate::thin_call::Step::new(&mut || actions.refuse_link()),
    );
    step_session(
        engine,
        crate::session_fsm_unicast::SessionFsmUnicastEvent::LinkLost,
        sink,
    );
}

/// Ask the node again of an acceptor's link that waited for a dial of the node to end
/// ([`crate::link_admission::LinkAdmission::waits`]), and answer the OpenSyn it holds: with the
/// OpenAck the machine sends on it, or refused as the read of the OpenSyn refuses one
/// (`control_unit`). What the OpenSyn carried was taken as it was read, so the machine is told of
/// it alone. Whether the link was answered: another dial of the node may hold it still.
#[cfg(all(
    feature = "link-admission",
    target_has_atomic = "ptr",
    feature = "codec-open-body",
    feature = "session-unicast-accept",
    wz_frame_admission
))]
#[cold]
#[inline(never)]
fn answer_link_that_waited<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    engine: &mut SessionEngine<R, T>,
    sink: &mut dyn crate::driver_loop::EventSink,
) -> bool {
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    let outcome = if actions.link_admitted_for_remote() {
        #[cfg(all(feature = "codec-init-body", feature = "handshake-regions"))]
        let decided = actions.decide_local_remote_bound().map_or_else(
            |why| {
                (
                    E::EstablishmentExtRejected,
                    DriverLoopOutcome::OpenLocalBoundUnplaceable(why),
                )
            },
            |_| (E::OpenSynReceived, DriverLoopOutcome::AdvancedFsm),
        );
        #[cfg(not(all(feature = "codec-init-body", feature = "handshake-regions")))]
        let decided = (E::OpenSynReceived, DriverLoopOutcome::AdvancedFsm);
        step_session(engine, decided.0, sink);
        decided.1
    } else if actions.link_waits() {
        return false;
    } else {
        refuse_link(actions, engine, sink);
        DriverLoopOutcome::LinkRefused
    };
    sink.event(crate::driver_loop::IterationEvent::Poll(&outcome));
    #[cfg(any(feature = "static-key-ids", feature = "shared-key-ids"))]
    if matches!(outcome, DriverLoopOutcome::AdvancedFsm) {
        sink.event(crate::driver_loop::IterationEvent::KeyTable(
            actions.key_table_reading(),
        ));
    }
    true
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
                "session lifecycle: a request to close the session came with no key, so it cannot \
                 be authorised, and is ignored: bind it as a command"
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
                "session lifecycle: a command came on a key that is \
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
                    "session lifecycle: a command arrived from a peer \
                     whose zid no secure channel proved; refusing. Lifecycle verbs \
                     need a TLS or QUIC link whose peer certificate's key hashes to \
                     the peer's zid."
                );
                return false;
            }
            // A profile with no session manager cannot answer an open, and a
            // node that did nothing would look like one that refused it on
            // policy: the distinction an operator needs.
            Decision::Deny(Refusal::NotBound) => {
                crate::diag_warn!(
                    "session lifecycle: an open command arrived and this host bound \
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

/// Count the peer of `actions`' link heard at `now_ms` where its lease ends by then and
/// `unread` finds that this node holds input of the link it has not read: the silence such a lease
/// would end is this node's own. For a driver that is about to hand the link its time without its
/// input, or whose link can read none of it now; a lease with time left asks nothing of the link.
pub fn hear_unread<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    now_ms: u64,
    unread: impl FnOnce() -> bool,
) {
    if lease_wake_deadline(actions).is_some_and(|due_ms| now_ms >= due_ms) && unread() {
        actions.stamp_rx_activity_at(now_ms);
    }
}

/// Count the peer of `actions`' link heard now: bytes moved between the two, though the link holds
/// its input unread for want of room to answer it (`wz_requests_stay`).
#[cfg(wz_requests_stay)]
pub fn hear_moved<R: SessionRuntime, T: TimeSource>(actions: &SessionLinkActions<R, T>) {
    actions.stamp_rx_activity();
}

/// How long after a look at a lease that found nothing to judge it by the next one is made
/// ([`put_off_lease`]), in milliseconds: long enough that a link looked at so for long costs its
/// reader little, and short beside any lease.
const LEASE_LOOK_MS: u64 = 10;

/// Put the judgement of a lease of `actions`' link that has ended by `now_ms` off to a next look
/// (`LEASE_LOOK_MS`), the peer not counted heard: for a driver that cannot tell now whether the
/// peer was silent (`untold`), as its link could not read what may wait. A link looked at again once
/// it could read ends at that look where nothing of its peer's waited, and not a lease later. A
/// lease with time left is left as it is, `untold` not asked.
pub fn put_off_lease<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    now_ms: u64,
    untold: impl FnOnce() -> bool,
) {
    if lease_deadlines(actions).is_some_and(|deadlines| now_ms >= deadlines.expiry) && untold() {
        // The receipt whose lease ends at the next look, which no stamp the lease ended by is past:
        // the expiry counts from the end of the stamp's millisecond.
        let window_ms = actions.adopted_lease_ms().saturating_add(1);
        actions.link.note_received_at(
            now_ms
                .saturating_add(LEASE_LOOK_MS)
                .saturating_sub(window_ms),
        );
    }
}

/// What a link's lease is judged by, read from the link's stamps once: the lease's own
/// expiry and, where the build keeps it, the end of the watch of the peer's initial declarations.
/// The wake ([`lease_wake_deadline`]) and the judgement ([`judge_lease`]) read the same value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LeaseDeadlines {
    /// When the lease the peer said loses it: a whole lease after the later of the establishment and
    /// the last receipt.
    expiry: u64,
    /// When the watch of the peer's initial declarations ends, while it runs, in a build that keeps
    /// one (`declaration-sync-watch`).
    #[cfg(feature = "declaration-sync-watch")]
    watch: Option<u64>,
    /// When the peer's first declaration sync is taken as one that will not end, under the
    /// `lose-link` value of `declaration-sync-timeout`, in a build that carries it
    /// (`declaration-sync-lose-link`).
    #[cfg(feature = "declaration-sync-lose-link")]
    episode: Option<u64>,
}

impl LeaseDeadlines {
    /// The earliest of them: when a driver wakes for the lease.
    pub(crate) fn wake(self) -> u64 {
        let wake = self.expiry;
        #[cfg(feature = "declaration-sync-watch")]
        let wake = self.watch.map_or(wake, |watch| wake.min(watch));
        #[cfg(feature = "declaration-sync-lose-link")]
        let wake = self.episode.map_or(wake, |episode| wake.min(episode));
        wake
    }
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
    use crate::session_actions::word_stamp;
    // The monitor runs while the session is established, asked before the stamps are read and
    // after: a reopen lowers the phase before it clears them (`StampWords`), so stamps read in
    // part after a clear are never answered.
    let link = &actions.link;
    if !link.lease_armed() {
        return None;
    }
    #[cfg(any(
        feature = "declaration-sync-watch",
        feature = "declaration-sync-lose-link"
    ))]
    let established = link.established_word();
    let heard = link.heard_word();
    if !link.lease_armed() {
        return None;
    }
    // A stamp is a reading, which names the millisecond that has begun, and the receipt may have
    // come anywhere in it: counted from the stamp itself, the lease would expire up to a
    // millisecond before it has passed. It is counted from the end of that millisecond here, where
    // the deadline is read, and not where the stamp is written: the stamp stays the reading, which
    // the keep-alive and the declaration watch count from too, and a receipt costs no more.
    let heard = word_stamp(heard)?;
    // A link this end told its end is read for what its peer sent before it read so, and ends as
    // the peer ends it. One that never does is lost by a lease all the same, whatever it goes on
    // sending.
    #[cfg(all(feature = "transport-keepalive", feature = "session-unicast-accept"))]
    let heard = told_end(actions).map_or(heard, |told| heard.min(told));
    Some(LeaseDeadlines {
        expiry: crate::dues::deadline_after(heard, actions.adopted_lease_ms()),
        #[cfg(feature = "declaration-sync-watch")]
        watch: actions.declaration_watch_deadline_after(word_stamp(established)),
        #[cfg(feature = "declaration-sync-lose-link")]
        episode: actions.declaration_episode_deadline_after(word_stamp(established)),
    })
}

/// When `actions`' link was last to speak, where this end told its peer that it ends and reads it
/// still (`SessionLinkActions::tell_link_end`): `None` of any other link, one whose writer a write
/// found gone among them, whose receive ends it. Read off the link's keep-alive, which keeps no
/// tick of a link that sends nothing more: the start of the tick the link was told in, so no later
/// than the tell and less than an interval before it.
#[cfg(all(feature = "transport-keepalive", feature = "session-unicast-accept"))]
fn told_end<R: SessionRuntime, T: TimeSource>(actions: &SessionLinkActions<R, T>) -> Option<u64> {
    use crate::session_actions::{keepalive_start, later_word, word_stamp};
    if actions.link.tx.transport_available.is_open()
        || actions.end_cause().kind != crate::link::LinkCauseKind::ClosedHere
    {
        return None;
    }
    let word = actions.link.keepalive_word();
    let start = keepalive_start(word)?;
    let established = actions.link.established_word();
    #[cfg(feature = "carries-keep-alive-after-send")]
    if paces_after_last_send(actions) {
        return word_stamp(last_speech(actions, established).1);
    }
    word_stamp(start.map_or(established, |_| later_word(established, word)))
}

/// R311kx — absolute next keepalive TX deadline (ms): the end of the link's
/// keepalive tick, `max(established_at, keepalive_tick_at) + keepalive_interval_ms`,
/// the establishment itself while no tick of a dialled link has ended, or `None` pre-Established. The TX-side wake twin of [`lease_wake_deadline`]:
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
    /// The word of the start of the link's tick these deadlines were read in, which the judge that
    /// ends it finds unchanged: a second judge of the same tick finds it ended. Under
    /// `after-last-send`, the word of the line's last send ([`take_keepalive_due`]).
    tick: u64,
    /// The interval the link's ticks last.
    interval_ms: u64,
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
    use crate::session_actions::{keepalive_start, later_word, word_stamp};
    // One load reads the worker's state and the tick it is in; a reopen's clear stops the worker
    // in the same word, so no tick of a closed transport is read beside a cleared stamp.
    let word = actions.link.keepalive_word();
    let start = keepalive_start(word)?;
    let established = actions.link.established_word();
    #[cfg(feature = "carries-keep-alive-after-send")]
    let after_send = paces_after_last_send(actions);
    #[cfg(not(feature = "carries-keep-alive-after-send"))]
    let after_send = false;
    let interval = actions.keepalive_interval_ms();
    // Under `tick` the first tick ends at the establishment, as zenoh-pico's keep-alive task first
    // turns as the transport starts (`vendor/zenoh-pico/src/net/session.c` @
    // `tasks[_Z_TRANSPORT_TASK_KEEP_ALIVE] = _zp_unicast_keep_alive_task_fn;`), and then after
    // each interval: its ticks end at 0, i, 2i. A link this node accepted has none that ends at the
    // establishment: its answer to the OPEN began its first tick (`begin_tick_at_open_answer`),
    // which ends at i. Under `after-last-send` the first due is an
    // interval after the establishment, as zenoh's tracker first sleeps a whole one
    // (`io/zenoh-transport/src/unicast/universal/link.rs` @
    // `tokio::time::sleep_until((latest_reset + timeout).into()).await;`).
    let (tick, line, first) = match start {
        None if !after_send => (word, established, 0),
        _ => (word, later_word(established, word), interval),
    };
    // Under `after-last-send` the due counts from the line's last send, and is taken by that word.
    #[cfg(feature = "carries-keep-alive-after-send")]
    let (tick, line) = if after_send {
        last_speech(actions, established)
    } else {
        (tick, line)
    };
    let line = word_stamp(line);
    // A driver whose hand-over is its write has every frame mark the tick (`emit_on_link`), so
    // the establishment and the tick are all the speech its line has, and no clock is read.
    #[cfg(not(feature = "link-wire-reports"))]
    let link = line.map(|b| b.saturating_add(first));
    #[cfg(feature = "link-wire-reports")]
    let (link, companion) = {
        let now = actions.clock.now_monotonic_ms();
        // A driver with a queue between hand-over and write reports when its writer last
        // finished a write, and that is when the line spoke (its data frames never mark the
        // tick, `emit_on_link`). Folded in as a stamp on the session's clock: the driver answers
        // an elapsed time, so the two clocks need no common epoch.
        // A link retired under the session reports no write.
        let held = actions.link.tx.hold();
        let facts = actions.link.tx.facts();
        let written = if facts.reports_wire_writes() {
            held.as_deref()
                .and_then(|driver| driver.ms_since_wire_write())
                .map(|ago| now.saturating_sub(ago))
        } else {
            None
        };
        // No stamp is below every stamp, so each `max` is the later of those there are.
        let link = line.max(written).map(|b| b.saturating_add(first));
        // The companion's line is its own last write and nothing the session marks: its frames
        // never mark the link's tick (`emit_on_link`), and the link's never stand in for it.
        let class = crate::reliability::Reliability::BestEffort;
        let companion = if facts.carries_apart(class) {
            let written = held
                .as_deref()
                .and_then(|driver| driver.ms_since_wire_write_for(class))
                .map(|ago| now.saturating_sub(ago));
            word_stamp(established)
                .max(written)
                .map(|b| b.saturating_add(interval))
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
        interval_ms: interval,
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
    let outcome = keepalive_deadlines(actions).map_or(
        crate::lease::KeepAliveCheckOutcome::Inactive,
        |deadlines| {
            // Its caller holds what its sends are made under.
            judge_keepalive(actions, now_ms, deadlines, &mut crate::driver_loop::Unread)
        },
    );
    // A retraction owed since its link had no room is tried at each turn as well
    // (`SessionLinkActions::send_owed_retractions`); one still without room stays owed.
    #[cfg(feature = "session-reconnect")]
    let _ = actions.send_owed_retractions();
    // The KeepAlive the tick owes, or one owed since its link had no room, which is tried at each
    // turn and not woken for.
    if actions.send_owed_keep_alive(&mut crate::driver_loop::Unread) == Some(Ok(())) {
        crate::lease::KeepAliveCheckOutcome::Emitted
    } else {
        outcome
    }
}

/// Judge the keepalive of `actions`' link at `now_ms` by the deadlines a reader of its stamps
/// found ([`keepalive_deadlines`]), for a driver that read the deadlines to know whether to wake: a
/// tick that ended with the line silent owes a KeepAlive, which its caller sends in the same turn
/// (`SessionLinkActions::send_owed_keep_alive`, the one send of a KeepAlive the timers make), and
/// one the line spoke in owes none. `Emitted` for a KeepAlive of the companion's alone, whose line
/// is told apart and which is sent here under `sink`'s hold
/// ([`crate::driver_loop::EventSink::sends`]).
#[cfg(feature = "transport-keepalive")]
pub(crate) fn judge_keepalive<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    now_ms: u64,
    deadlines: KeepaliveDeadlines,
    sink: &mut dyn crate::driver_loop::EventSink,
) -> crate::lease::KeepAliveCheckOutcome {
    use crate::lease::KeepAliveCheckOutcome as K;
    if !actions.link.tx.transport_available.is_open() || deadlines.earliest().is_none() {
        return K::Inactive;
    }
    // The tick ends once: only if it is still the tick the deadlines were read in, in one
    // compare-and-swap of its stamp, so the tokio pacer beside the loop cannot answer it twice.
    let tick_ended = deadlines
        .link
        .is_some_and(|due_ms| take_keepalive_due(actions, &deadlines, due_ms, now_ms));
    if tick_ended {
        let tx = &actions.link.tx;
        // A frame whose rest is left was handed over, and its peer has none of it to read.
        let silent = !tx.transmitted.take() || tx.hold().is_some_and(|link| link.leaves_rest());
        crate::runtime_cell::FlagCell::store(
            &tx.keep_alive_owed,
            silent,
            core::sync::atomic::Ordering::Relaxed,
        );
    }
    // Each line by its own clock: the companion's keepalive goes when its own
    // deadline passes, whether or not the link's did.
    #[cfg(feature = "link-wire-reports")]
    if deadlines.companion.is_some_and(|due_ms| now_ms >= due_ms) {
        // Tried, as the link's own is: a companion's that found the link held is due still.
        let mut emitted = false;
        sink.sends(
            false,
            crate::thin_call::Step::new(&mut || {
                emitted = actions
                    .send_keep_alive_apart(crate::reliability::Reliability::BestEffort)
                    .is_ok();
            }),
        );
        if emitted {
            return K::Emitted;
        }
    }
    #[cfg(not(feature = "link-wire-reports"))]
    let _ = sink;
    K::WithinInterval
}

/// Whether the session paces its keep-alives after the link's last send (`keep-alive-pace`), which
/// only a build that carries `keep-alive-after-send` may.
#[cfg(feature = "carries-keep-alive-after-send")]
#[inline]
fn paces_after_last_send<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
) -> bool {
    matches!(
        actions.params.policy.keep_alive_pace(),
        crate::policy::KeepAlivePace::AfterLastSend
    )
}

/// The words of when `actions`' line last spoke, for a keep-alive paced after its last send: the
/// one a judge takes the due by (`LinkTx::take_sent_due`), and the later of it and
/// `established`, the word of the establishment, which the due counts from.
#[cfg(feature = "carries-keep-alive-after-send")]
#[inline]
fn last_speech<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    established: u64,
) -> (u64, u64) {
    let sent = actions.link.tx.sent_word();
    (sent, crate::session_actions::later_word(established, sent))
}

/// End the keep-alive tick of the group `actions` sends on, due by `now_ms`, by the rule a link's
/// keep-alive goes by (`take_keepalive_due`), its holder holding what the group's sends are made
/// under: when the group's keep-alive is due next. Under `tick` a KeepAlive leaves where the group
/// was silent in the tick, and the next ends at `next_ms`, which the group's step counted; under
/// `after-last-send` one leaves where the group was silent for `interval_ms`, and the next is due
/// that long after its last send. One the socket has no room for is told
/// ([`GroupTick::refused`]) and not owed here: the next tick finds the group as quiet.
#[cfg(all(feature = "transport-keepalive", feature = "session-multicast"))]
#[inline]
pub fn end_group_tick<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    now_ms: u64,
    interval_ms: u64,
    next_ms: u64,
) -> GroupTick {
    let keep_alive = || {
        actions
            .send_keep_alive(&mut crate::driver_loop::Unread)
            .is_err()
    };
    #[cfg(feature = "carries-keep-alive-after-send")]
    if paces_after_last_send(actions) {
        let read = || {
            let (tick, line) = last_speech(actions, actions.link.established_word());
            let due_ms = crate::session_actions::word_stamp(line)
                .map_or(now_ms, |spoke_ms| spoke_ms.saturating_add(interval_ms));
            let read = KeepaliveDeadlines {
                link: Some(due_ms),
                #[cfg(feature = "link-wire-reports")]
                companion: None,
                tick,
                interval_ms,
            };
            (read, due_ms)
        };
        let (deadlines, due_ms) = read();
        let refused = take_keepalive_due(actions, &deadlines, due_ms, now_ms) && keep_alive();
        let next_ms = read().1;
        return GroupTick { next_ms, refused };
    }
    let _ = (now_ms, interval_ms);
    let mut refused = false;
    let _ = (actions.link.tx.transmitted).end_tick(|| refused = keep_alive());
    GroupTick { next_ms, refused }
}

/// How a group's keep-alive tick ended ([`end_group_tick`]).
#[cfg(all(feature = "transport-keepalive", feature = "session-multicast"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroupTick {
    /// When the group's keep-alive is due next.
    pub next_ms: u64,
    /// Whether the tick owed a KeepAlive the group's link did not take.
    pub refused: bool,
}

/// Take the keep-alive of `actions`' link due at `due_ms`, by the deadlines `read` it was
/// found in: `false` before `now_ms` reaches it, and where another judge took
/// it first. The one place the session's `keep-alive-pace` decides when a KeepAlive is owed:
/// under `tick`, as zenoh-pico's keep-alive task, the tick ends here and the KeepAlive goes only if
/// the line was silent in it (`Transmitted::end_tick`), so a line that spoke just after a tick
/// began is silent for up to two intervals; under `after-last-send`, as zenoh's link writer
/// restarts its keep-alive at each batch (`io/zenoh-transport/src/unicast/universal/link.rs` @
/// `keep_alive_tracker.reset();`), the due is an interval after the last send, the line was
/// silent since, and the tick's mark is cleared so the KeepAlive goes.
///
/// A tick begins where the last one ended and not at its judge ([`crate::dues::tick_start`]): the
/// lease task of a zenoh-pico peer counts whole windows from the establishment, and the ticks
/// of a window end within it by no more than the lease's division leaves over, which judges a
/// millisecond late each would use up in a few ticks.
#[cfg(feature = "transport-keepalive")]
#[inline]
fn take_keepalive_due<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    read: &KeepaliveDeadlines,
    due_ms: u64,
    now_ms: u64,
) -> bool {
    if now_ms < due_ms {
        return false;
    }
    #[cfg(feature = "carries-keep-alive-after-send")]
    if paces_after_last_send(actions) {
        let taken = actions.link.tx.take_sent_due(read.tick, now_ms);
        if taken {
            actions.link.tx.transmitted.clear();
        }
        return taken;
    }
    let began_ms = crate::dues::tick_start(due_ms, now_ms, read.interval_ms);
    actions.link.end_keepalive_tick(read.tick, began_ms)
}

/// The FSM engine [`new_session_engine`] yields, named once here.
///
/// R2364 — the alias exists because a driver that wants to STORE the engine
/// (rather than hold it in a local of an inference-typed `let`) has to write
/// the type out, and writing it out names the generated machine. That is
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
/// (`process_event`, `get_current_state`, `is_in_final_state`, `initialize`). It is the form
/// the generator prints as the document's own transition body, over the same actions trait
/// ([`SessionFsmUnicastActions`], which [`SessionActionsBinding`] implements), so what runs is
/// the compiled machine and not the table engine over the same policy.
pub type SessionEngine<R, T> = SessionFsmUnicastMachine<SessionActionsBinding<R, T>>;

/// Raise `event` on a session's machine, then carry out what the step asked of the link
/// ([`SessionLinkActions::carry_link_intents`]): the one step a holder of a session takes, so the
/// machine's action bodies record the link's open and close and do none of its I/O. A step that
/// moves the machine to another state has the link's due read anew: the handshake's deadline is
/// the state's (`handshake_deadline_for`), and a unit of input taken with no bookkeeping after it
/// (`UnicastTransport::input_at`) would otherwise leave the due the state before held, as an
/// InitAck refused leaves the Opening's bound in place of the Closing's.
///
/// What the step writes (a Close, an answer of the handshake) and the link's end it may carry are
/// made under `sink`'s hold of the link's sends ([`crate::driver_loop::EventSink::sends`]), taken
/// here alone, as zenoh-pico's one send of a transport message takes its transmit lock
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `z_result_t _z_transport_tx_send_t_msg(_z_transport_common_t *ztc, const _z_transport_message_t *t_msg,`);
/// the step that answers the peer's OpenSyn is handed to `crate::driver_loop::EventSink::opens`.
/// A caller that holds what its sends are made under, or has no other writer, hands
/// [`crate::driver_loop::Unread`].
// Out of line: each of the messages and ends that step a session inlined it whole.
#[inline(never)]
pub fn step_session<R: SessionRuntime, T: TimeSource>(
    engine: &mut SessionEngine<R, T>,
    event: crate::session_fsm_unicast::SessionFsmUnicastEvent,
    sink: &mut dyn crate::driver_loop::EventSink,
) {
    #[cfg(feature = "session-unicast-accept")]
    let opens = matches!(
        event,
        crate::session_fsm_unicast::SessionFsmUnicastEvent::OpenSynReceived
    ) && engine.get_current_state()
        == crate::session_fsm_unicast::SessionFsmUnicastState::SentInitAck;
    let mut step = || {
        if let Some((cause, how)) = end_cause_of(event) {
            #[cfg(feature = "call-cause")]
            let cause = told_in(engine.get_current_state(), cause);
            engine.policy().actions().note_end(cause, how);
        }
        let before = engine.get_current_state();
        engine.process_event(event);
        let actions = engine.policy().actions();
        let after = engine.get_current_state();
        if after != before {
            actions.rearm_due();
            // The Close a session sends names a reason only; which event closed it is told here.
            if after == crate::session_fsm_unicast::SessionFsmUnicastState::Closing {
                crate::diag_debug!(
                    target: crate::diag::LINK_TARGET,
                    "closing on {event:?} from {before:?}: {}",
                    actions.actions_handle().end_cause()
                );
            }
        }
        actions.carry_link_intents();
    };
    let step = crate::thin_call::Step::new(&mut step);
    #[cfg(feature = "session-unicast-accept")]
    if opens {
        sink.opens(step);
        return;
    }
    sink.sends(true, step);
}

/// Why a session's link ends when its machine is handed `event`, for the events that end it with
/// a cause of their own: the peer's Close, a message this side refused,
/// which it closes the link for, and a deadline of the handshake that passed at the end that dialled
/// or at the one that took the link; and how a handshake it
/// ends ended, which tells the peer's Close, and a peer that did not answer, apart from a link its
/// peer let go of (`SessionLinkActions::handshake_loss`). A loss of the
/// link itself, and the lease's end, are told with their cause where they are read
/// ([`dispatch_link_lost`], [`judge_lease`]).
fn end_cause_of(
    event: crate::session_fsm_unicast::SessionFsmUnicastEvent,
) -> Option<(
    crate::link::LinkCause,
    crate::transport_refusal::HandshakeLoss,
)> {
    use crate::link::{LinkCause, LinkCauseKind};
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    use crate::transport_refusal::HandshakeLoss;
    let (kind, how) = match event {
        E::PeerClose => (LinkCauseKind::ClosedByPeer, HandshakeLoss::ClosedByPeer),
        #[cfg(feature = "call-cause")]
        E::FramingError | E::AdmissionToSelf => (LinkCauseKind::Protocol, HandshakeLoss::LinkLost),
        #[cfg(not(feature = "call-cause"))]
        E::FramingError | E::AdmissionToSelf => (LinkCauseKind::Other, HandshakeLoss::LinkLost),
        E::InitAckTimeout | E::OpenAckTimeout => {
            (LinkCauseKind::Timeout, HandshakeLoss::Unanswered)
        }
        #[cfg(feature = "session-unicast-accept")]
        E::AcceptingInactivityTimeout => (LinkCauseKind::Timeout, HandshakeLoss::Unanswered),
        _ => return None,
    };
    Some((LinkCause::new(kind, 0), how))
}

/// Build a session machine ([`SessionFsmUnicastMachine`]) over the generated engine-free
/// [`SessionFsmUnicastPolicy`], parameterised over a [`SessionActionsBinding`]
/// wrapping a clone of `actions`. Generic over `R: SessionRuntime` so the AP
/// tokio loop and the lwIP MCU sync loop construct the FSM engine the same way
/// (Stage 4b SSOT — wz-runtime-tokio's `new_session_engine<T>` delegates here).
/// The caller retains `actions` (to read trace / observe link state) and drives
/// the returned engine with `dispatch_datagram` / `check_lease_deadline`.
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
    SessionFsmUnicastMachine::new(PolicyConstructor::<BINDING_PERFORMS>.build(binding))
}

/// [`new_session_engine`] built inside `slot`: the same engine, written where it will live, so a
/// caller that keeps it in a cell of a table never holds all of it (1 KB and more on the fixed
/// client) on its own stack. The slot may be uninitialised; whatever it held is not dropped. The
/// machine keeps `actions`, its holder's one handle on them ([`SessionActionsBinding::actions_handle`]).
pub fn new_session_engine_in<R: SessionRuntime, T: TimeSource>(
    slot: &mut core::mem::MaybeUninit<SessionEngine<R, T>>,
    actions: R::ActionsHandle<T>,
    entropy: R::EntropyDraw,
) -> &mut SessionEngine<R, T> {
    let binding = SessionActionsBinding::new(actions, entropy);
    SessionFsmUnicastMachine::new_in_place(
        slot,
        PolicyConstructor::<BINDING_PERFORMS>.build(binding),
    )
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
    sce_rust_runtime::session_id!("session-unicast");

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

#[cfg(feature = "reassembly")]
use crate::reassembly_dispatch::{Fragment as ReassemblyFragment, ReassemblyDispatcher};

// R311mh — `sweep_reporting` relocated to `crate::reassembly_dispatch`: it is a
// pure reassembly helper (no unicast actions / runtime generic), so housing it in this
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
        assert!(crate::network_message::admit_frame_payload_in(
            crate::ext_admit::ChainRules::BUILD,
            &optional
        )
        .is_ok());
        let mandatory = crate::link::RxBytes::from(push_with_put_ext(0x13));
        assert_eq!(
            crate::network_message::admit_frame_payload_in(
                crate::ext_admit::ChainRules::BUILD,
                &mandatory
            )
            .unwrap_err(),
            crate::parse_error::InboundParseError::UnknownMandatoryExt { eid: 0x13 }
        );
    }

    /// A batch whose Response carries a Reply with an extension that is not mandatory is admitted at
    /// the seam as the same Reply without one is, and refused where the extension is mandatory, by
    /// zenoh-pico's rules and by the build's. Turned red by a seam that refuses a Reply for an
    /// entry of its own chain, or that does not judge that chain.
    #[cfg(all(feature = "alloc", feature = "codec-response"))]
    #[test]
    fn a_reply_carrying_an_extension_is_refused_for_a_mandatory_one_alone() {
        use crate::ext_admit::ChainRules;
        // A Response to request 1 on `k`, then its Reply: with the unit extension `entry`, the last
        // of its chain, and without, each followed by a Put of one byte.
        let with_ext = |entry: u8| [0x3B, 0x01, 0x00, 0x01, b'k', 0x84, entry, 0x01, 0x01, 0xAA];
        let without = [0x3B, 0x01, 0x00, 0x01, b'k', 0x04, 0x01, 0x01, 0xAA];
        let admitted = |rules: ChainRules, bytes: &[u8]| {
            crate::network_message::admit_frame_payload_in(
                rules,
                &crate::link::RxBytes::from(bytes.to_vec()),
            )
            .map(|messages| messages.len())
        };
        for rules in [ChainRules::PICO, ChainRules::BUILD] {
            assert_eq!(admitted(rules, &with_ext(0x0E)), Ok(1), "{rules:?}");
            assert_eq!(admitted(rules, &without), Ok(1), "{rules:?}");
            assert_eq!(
                admitted(rules, &with_ext(0x1F)),
                Err(crate::parse_error::InboundParseError::UnknownMandatoryExt { eid: 0x1F }),
                "{rules:?}"
            );
        }
    }

    /// The seam and the walk of a link's frame judge a batch by the rules they are handed, not by
    /// the build's: a Put whose source info names a zid of zeros passes zenoh-pico's rules and is
    /// refused by C33's, in one build, where one carrying an entry of the reserved encoding with
    /// the `M` bit clear is refused by both. Turned red by a seam or a walk that reads its rules
    /// off the build (`ChainRules::BUILD`) and not off its caller, or by a set that reads the
    /// reserved encoding past.
    #[cfg(feature = "rx-push")]
    #[test]
    fn the_seam_and_the_walk_judge_a_batch_by_the_rules_they_are_handed() {
        use crate::driver_loop::{EventSink, InPlaceRecord, IterationEvent};
        use crate::ext_admit::ChainRules;
        use crate::parse_error::InboundParseError as Refused;

        /// A host that counts the records it is lent.
        struct Lent(usize);
        impl EventSink for Lent {
            fn event(&mut self, event: IterationEvent<'_, '_>) {
                if let IterationEvent::InPlace(record) = event {
                    self.record(record);
                }
            }
            fn record(&mut self, _record: InPlaceRecord<'_, '_>) {
                self.0 += 1;
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        // The encoder writes a unit entry's encoding bits off its body, so the entry is written as
        // a unit and its bytes are then turned to the entry's.
        let with_entry = |entry: &[u8]| {
            let push = push_with_put_ext(0x0F);
            let at = push
                .windows(2)
                .position(|bytes| bytes == [0x81, 0x0F])
                .expect("the Put's one entry follows its header")
                + 1;
            [&push[..at], entry, &push[at + 1..]].concat()
        };
        let reserved = with_entry(&[0x6F]);
        let refused = Refused::ReservedExtEncoding { eid: 0x6F };
        // A source info: flags of a zid of one byte, the zid, an entity id and a sequence number.
        let zeros = with_entry(&[0x41, 4, 0x00, 0x00, 0x01, 0x01]);
        let cases = [
            (ChainRules::PICO, &reserved, Some(refused)),
            (ChainRules::PICO, &zeros, None),
            #[cfg(feature = "ext-body-rules")]
            (ChainRules::BODY, &reserved, Some(refused)),
            #[cfg(feature = "ext-body-rules")]
            (
                ChainRules::BODY,
                &zeros,
                Some(Refused::MalformedExt { eid: 0x41 }),
            ),
        ];
        for (rules, wire, refusal) in cases {
            let frame = crate::link::RxBytes::from(wire.clone());
            assert_eq!(
                crate::network_message::admit_frame_payload_in(rules, &frame).err(),
                refusal,
                "{rules:?}"
            );
            let mut host = Lent(0);
            let walked = super::walk_records_in_place(
                rules,
                wire,
                super::RecordCarrier {
                    reliable: true,
                    sn: 0,
                    priority: crate::qos::Priority::DEFAULT,
                    has_ext: false,
                    may_stop: false,
                },
                crate::link::UnitFrame::default(),
                #[cfg(feature = "transport-stats")]
                &mut |_record: &crate::network_message::RecordClass<'_>| {},
                #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
                &mut (),
                &mut host,
            );
            assert_eq!(walked.err(), refusal, "{rules:?}");
            assert_eq!(host.0, usize::from(refusal.is_none()), "{rules:?}");
        }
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
    use alloc::vec::Vec;

    /// A host that judges (`judges`) and admits (`admits`) or refuses every record, counting
    /// what it is asked and what reaches it, lent or in an owned outcome.
    struct Judge {
        judges: bool,
        admits: bool,
        asked: usize,
        handed: usize,
        told: usize,
    }

    impl EventSink for Judge {
        fn event(&mut self, event: IterationEvent<'_, '_>) {
            if let IterationEvent::Poll(outcome) = event {
                self.told += 1;
                if let DriverLoopOutcome::FramePayload { messages, .. } = outcome {
                    self.handed += messages.len();
                }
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

        fn takes_units(&mut self, _begun: bool) {}
    }

    /// The bytes of `message`'s view, as a peer writes it into a frame.
    macro_rules! wire {
        ($message:expr) => {{
            let message = $message;
            let view = message.try_as_borrowed().expect("a view");
            view.encode_to_vec()
        }};
    }

    /// A Request, a kind this build reads with `rx-request` and refuses by name without it, its Query
    /// body crossed where the build has no codec of one (`request-query` off).
    fn request() -> Vec<u8> {
        crate::request_build::laid_out::literal(1, "demo/q")
    }

    /// One record of each kind a session reads, in the order a peer writes them one after another:
    /// a Push, a Request, a Response, a ResponseFinal, a Declare and an Interest, each with whether
    /// this build reads its kind off the wire (`network_message::pull`): a Push with `rx-push`, a
    /// Request with `rx-request`, a Response and a ResponseFinal with `rx-response`, a Declare and
    /// an Interest with `rx-control`.
    fn records() -> [(bool, Vec<u8>); 6] {
        let key = crate::wire_key::WireKey::literal("demo/q").expect("a literal key");
        let done =
            crate::response_final_build::build_response_final(1, crate::sample::QosLevel::DEFAULT);
        [
            (
                cfg!(feature = "rx-push"),
                wire!(crate::push_build::build_push_literal("demo/a", b"x").expect("push")),
            ),
            (cfg!(feature = "rx-request"), request()),
            (
                cfg!(feature = "rx-response"),
                wire!(
                    crate::response_build::build_response_reply(1, key, b"abc").expect("response")
                ),
            ),
            (cfg!(feature = "rx-response"), wire!(done)),
            (
                cfg!(feature = "rx-control"),
                wire!(fx::stamped(fx::declare(fx::decl_subscriber(
                    9,
                    0,
                    Some("home/sub")
                )))),
            ),
            (
                cfg!(feature = "rx-control"),
                wire!(crate::interest_build::build_interest_final(7)),
            ),
        ]
    }

    /// A frame of the records of `records` whose kind this build reads, and how many it holds. A
    /// kind the build does not read ends the walk of its frame, so it is left out here.
    fn every_kind_read() -> (Vec<u8>, usize) {
        let mut payload = Vec::new();
        let mut kinds = 0;
        for (read, record) in records() {
            if read {
                payload.extend(record);
                kinds += 1;
            }
        }
        (payload, kinds)
    }

    /// `payload`, a frame's, walked into `host`, every record lent.
    fn walk(payload: &[u8], host: &mut Judge) {
        let carrier = super::RecordCarrier {
            reliable: true,
            sn: 0,
            priority: crate::qos::Priority::DEFAULT,
            has_ext: false,
            may_stop: false,
        };
        super::walk_records_in_place(
            crate::ext_admit::ChainRules::BUILD,
            payload,
            carrier,
            crate::link::UnitFrame::default(),
            #[cfg(feature = "transport-stats")]
            &mut |_record: &crate::network_message::RecordClass<'_>| {},
            #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
            &mut (),
            host,
        )
        .expect("the frame walks");
    }

    /// `payload` walked into a host that refuses every record, one that admits them and one that
    /// does not judge: the first is asked of `kinds` records and handed none, the second is handed
    /// each, the third is asked nothing and handed each.
    fn holds_admission(payload: &[u8], kinds: usize) {
        for (judges, admits, asked, handed) in [
            (true, false, kinds, 0),
            (true, true, kinds, kinds),
            (false, false, 0, kinds),
        ] {
            let mut host = Judge {
                judges,
                admits,
                asked: 0,
                handed: 0,
                told: 0,
            };
            walk(payload, &mut host);
            assert_eq!(
                (host.asked, host.handed),
                (asked, handed),
                "judges {judges}, admits {admits}"
            );
        }
    }

    /// Each record of every kind this build reads is asked of before it is handed. Red on any kind
    /// that reaches the host without the admission (`report_lent_record`): it is handed although
    /// refused.
    #[test]
    fn every_kind_of_record_reaches_the_host_only_through_its_admission() {
        let (payload, kinds) = every_kind_read();
        holds_admission(&payload, kinds);
    }

    /// The records of a `Frame` the SN gate dropped are read by the walk the session lends records
    /// through only to find where they end: the walk stops before the batch's next transport
    /// message (a KeepAlive here), and the host is asked of no record, handed none and told
    /// nothing, not even an empty frame. CONTROL: the same payload walked lent asks of and hands
    /// each record. Red if the walk lends (`lends` not read in `walk_lent_payload`), tells the
    /// host of a frame with no record lent, or answers other than the records' extent.
    #[test]
    fn a_dropped_frames_records_are_stepped_over_up_to_the_next_transport_message() {
        let (mut payload, kinds) = every_kind_read();
        let records = payload.len();
        payload.push(wz_codecs::wire_const::T_MID_KEEP_ALIVE);
        let mut host = Judge {
            judges: true,
            admits: true,
            asked: 0,
            handed: 0,
            told: 0,
        };
        let read = super::pass_over_records(
            crate::ext_admit::ChainRules::BUILD,
            &payload,
            None,
            &mut host,
        );
        assert_eq!(read, records, "the walk ends where the KeepAlive starts");
        assert_eq!(
            (host.asked, host.handed, host.told),
            (0, 0, 0),
            "nothing of the dropped frame reaches the host"
        );
        let mut control = Judge {
            judges: true,
            admits: true,
            asked: 0,
            handed: 0,
            told: 0,
        };
        walk(&payload[..records], &mut control);
        assert_eq!(
            (control.asked, control.handed),
            (kinds, kinds),
            "CONTROL: walked lent, each record is asked of and handed"
        );
    }

    /// A build that does not read some kind (a node that asked no query reads no Response) takes
    /// the frame from the first record of that kind on as one it has no decoder for: the records
    /// before it are asked of and handed, it and a Request after it are neither. Red if a kind the
    /// build does not read is asked of or handed, or if the walk reads past it.
    #[cfg(not(all(feature = "rx-push", feature = "rx-response", feature = "rx-control")))]
    #[test]
    fn a_kind_this_build_does_not_read_ends_the_walk_unasked() {
        let (mut payload, kinds) = every_kind_read();
        // A Request the build does not read is refused by name, which ends the walk otherwise: it is
        // only the last here, past a kind with no decoder.
        for (read, record) in records() {
            if !read && record != request() {
                payload.extend(record);
            }
        }
        payload.extend(request());
        holds_admission(&payload, kinds);
    }
}

/// A datagram a link lends as shareable storage hands that storage to every record walked out of
/// it, so a dispatch takes a range of it rather than a copy.
#[cfg(all(
    test,
    feature = "rx-shared-bytes",
    feature = "codec-frame",
    feature = "codec-request",
    feature = "session-unicast"
))]
mod walk_frame_tests {
    use crate::driver_loop::{EventSink, InPlaceRecord, IterationEvent};
    use crate::link::RxBytes;

    /// A host that notes, of each record it is lent, whether it carries `frame` itself.
    struct Frames<'s> {
        frame: &'s RxBytes,
        carried: alloc::vec::Vec<bool>,
    }

    impl EventSink for Frames<'_> {
        fn event(&mut self, event: IterationEvent<'_, '_>) {
            if let IterationEvent::InPlace(record) = event {
                self.record(record);
            }
        }

        fn record(&mut self, record: InPlaceRecord<'_, '_>) {
            self.carried.push(
                record
                    .frame()
                    .is_some_and(|held| core::ptr::eq(held, self.frame)),
            );
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    /// The records of `payload`, walked as lying in `frame`, into `host`.
    fn walk(payload: &[u8], frame: crate::link::UnitFrame<'_>, host: &mut Frames<'_>) {
        let carrier = super::RecordCarrier {
            reliable: true,
            sn: 0,
            priority: crate::qos::Priority::DEFAULT,
            has_ext: false,
            may_stop: false,
        };
        super::walk_records_in_place(
            crate::ext_admit::ChainRules::BUILD,
            payload,
            carrier,
            frame,
            #[cfg(feature = "transport-stats")]
            &mut |_record: &crate::network_message::RecordClass<'_>| {},
            #[cfg(any(feature = "routing-namespace", feature = "multicast-declarations"))]
            &mut (),
            host,
        )
        .expect("the frame walks");
    }

    /// Each of two Requests walked out of a lent frame reaches the host with that very frame.
    /// CONTROL: the same bytes walked as lying in no frame lend records with none. Turned red by a
    /// walk that drops the frame (`LentWalk::with_frame` not reached, or `report_lent_record`
    /// handing the record on without `lying_in`).
    #[test]
    fn each_record_of_a_lent_frame_carries_it() {
        let mut payload = alloc::vec::Vec::new();
        for rid in [1, 2] {
            payload.extend(crate::request_build::laid_out::literal(rid, "demo/q"));
        }
        let frame = RxBytes::lend(payload);
        let mut host = Frames {
            frame: &frame,
            carried: alloc::vec::Vec::new(),
        };
        walk(frame.as_slice(), Some(&frame), &mut host);
        assert_eq!(host.carried, [true, true], "each record carries the frame");
        let mut control = Frames {
            frame: &frame,
            carried: alloc::vec::Vec::new(),
        };
        walk(
            frame.as_slice(),
            crate::link::UnitFrame::default(),
            &mut control,
        );
        assert_eq!(
            control.carried,
            [false, false],
            "CONTROL: a walk in no frame lends none"
        );
    }
}

#[cfg(all(
    test,
    feature = "reassembly",
    feature = "codec-push",
    feature = "codec-request",
    feature = "rx-request"
))]
mod long_request_tests {
    use super::leaves_request;
    use crate::driver_loop::{EventSink, IterationEvent};
    use wz_codecs::wire_const::{N_MID_PUSH, N_MID_REQUEST};

    /// A host that keeps no Request past `most` bytes, and notes the lengths it was asked of.
    struct Keeps {
        most: usize,
        asked: std::vec::Vec<usize>,
    }

    impl EventSink for Keeps {
        fn event(&mut self, _event: IterationEvent<'_, '_>) {}

        fn leaves_request(&mut self, wire: usize) -> bool {
            self.asked.push(wire);
            wire > self.most
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    /// The host is asked of the last fragment of a Request in a unit its link keeps, whatever
    /// flags its header has, and told the whole length; of no other message, no fragment before
    /// the last, no chain that begins with it, and no unit the link does not keep. Turned red by a
    /// Push asked of, which would stop the read at a peer's long put, or a length that leaves out
    /// the last fragment.
    #[test]
    fn a_host_is_asked_of_a_requests_last_fragment_alone() {
        let mut host = Keeps {
            most: 4,
            asked: std::vec::Vec::new(),
        };
        let request = [N_MID_REQUEST | 0xe0, 1, 2];
        assert!(leaves_request(true, false, &request, 2, &mut host));
        assert!(!leaves_request(true, false, &request, 1, &mut host));
        assert_eq!(host.asked, [5, 4]);
        for (kept, more, staged) in [
            (true, false, &[N_MID_PUSH, 1, 2][..]),
            (true, true, &request),
            (true, false, &[]),
            (false, false, &request),
        ] {
            assert!(!leaves_request(kept, more, staged, 9, &mut host));
        }
        assert_eq!(host.asked, [5, 4], "none of them asked of");
    }
}

#[cfg(all(
    test,
    feature = "reassembly",
    feature = "codec-push",
    feature = "codec-declare",
    feature = "codec-response"
))]
mod left_answer_tests {
    use super::leaves_answer;
    use crate::driver_loop::{EventSink, IterationEvent};
    use wz_codecs::wire_const::{FLAG_N_DECLARE_I, N_MID_DECLARE, N_MID_PUSH, N_MID_RESPONSE};

    /// A host with no place for an answer, which notes what it was asked of.
    #[derive(Default)]
    struct NoPlace(std::vec::Vec<(std::vec::Vec<u8>, usize)>);

    impl EventSink for NoPlace {
        fn event(&mut self, _event: IterationEvent<'_, '_>) {}

        fn leaves_answer(&mut self, head: &[u8], wire: usize) -> bool {
            self.0.push((head.to_vec(), wire));
            true
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    /// The host is asked of the last fragment of an answer in a unit its link keeps, with what the
    /// chain holds and the whole length: of a Response, and of a Declare, made for an Interest or not. Of no
    /// other message, no fragment before the last, no chain that begins with it, and no unit the link
    /// does not keep. Turned red by a Push asked of, or a length that leaves out the last fragment.
    #[test]
    fn a_host_is_asked_of_an_answers_last_fragment_alone() {
        let response = [N_MID_RESPONSE | 0x20, 1, 2];
        let token = [N_MID_DECLARE | FLAG_N_DECLARE_I, 7];
        let mut host = NoPlace::default();
        assert!(leaves_answer(true, false, &response, 5, &mut host));
        assert!(leaves_answer(true, false, &token, 1, &mut host));
        let declared = [N_MID_DECLARE, 1];
        assert!(leaves_answer(true, false, &declared, 4, &mut host));
        let asked = [
            (response.to_vec(), 8),
            (token.to_vec(), 3),
            (declared.to_vec(), 6),
        ];
        assert_eq!(host.0, asked);
        for (kept, more, staged) in [
            (true, false, &[N_MID_PUSH, 1, 2][..]),
            (true, true, &response),
            (true, true, &declared),
            (true, false, &[]),
            (false, false, &response),
        ] {
            assert!(!leaves_answer(kept, more, staged, 9, &mut host));
        }
        assert_eq!(host.0, asked, "none of them asked of");
    }

    /// A host that keeps a Request, asked whether it has room behind it.
    #[cfg(all(feature = "codec-request", feature = "rx-request"))]
    #[derive(Default)]
    struct Behind(std::vec::Vec<(std::vec::Vec<u8>, usize)>);

    #[cfg(all(feature = "codec-request", feature = "rx-request"))]
    impl EventSink for Behind {
        fn event(&mut self, _event: IterationEvent<'_, '_>) {}

        fn stands_behind(&self) -> bool {
            true
        }

        fn leaves_in_line(&mut self, head: &[u8], wire: usize) -> bool {
            self.0.push((head.to_vec(), wire));
            true
        }

        fn leaves_answer(&mut self, _head: &[u8], _wire: usize) -> bool {
            unreachable!("a message to be kept is asked no place");
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    /// Whatever a message in fragments is, a host that keeps a Request it stands behind is asked for
    /// room before its last is taken, with its whole length; of a Request it is not, nor before the last,
    /// nor of a unit the link does not keep. Turned red by a Push of more than one fragment not asked of.
    #[cfg(all(feature = "codec-request", feature = "rx-request"))]
    #[test]
    fn a_host_that_keeps_a_request_is_asked_of_any_message_behind_it() {
        use wz_codecs::wire_const::N_MID_REQUEST;
        let mut host = Behind::default();
        let push = [N_MID_PUSH, 1, 2];
        assert!(leaves_answer(true, false, &push, 5, &mut host));
        let response = [N_MID_RESPONSE, 1];
        assert!(leaves_answer(true, false, &response, 5, &mut host));
        for (kept, more, staged) in [
            (true, false, &[N_MID_REQUEST | 0x20, 1][..]),
            (true, true, &push),
            (false, false, &push),
        ] {
            assert!(!leaves_answer(kept, more, staged, 9, &mut host));
        }
        assert_eq!(host.0, [(push.to_vec(), 8), (response.to_vec(), 7)]);
    }
}

#[cfg(test)]
mod end_cause_tests {
    use super::end_cause_of;
    use crate::link::{LinkCause, LinkCauseKind};
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    use crate::transport_refusal::HandshakeLoss;

    /// The peer's Close ends the link as the peer's close, marked as its Close, a message this
    /// side refused as that (another failure without `call-cause`), and a deadline of the
    /// handshake, at either end, as a time run out that no one answered in; an event that ends nothing of its own tells no cause, a
    /// loss and a lease's end being told where they are read. Turned red by an end told as
    /// another kind, or a mark on any end but the peer's Close.
    #[test]
    fn an_event_that_ends_the_link_names_its_cause() {
        assert_eq!(
            end_cause_of(E::PeerClose),
            Some((
                LinkCause::new(LinkCauseKind::ClosedByPeer, 0),
                HandshakeLoss::ClosedByPeer
            ))
        );
        let against = if cfg!(feature = "call-cause") {
            LinkCauseKind::Protocol
        } else {
            LinkCauseKind::Other
        };
        for refused in [E::FramingError, E::AdmissionToSelf] {
            assert_eq!(
                end_cause_of(refused),
                Some((LinkCause::new(against, 0), HandshakeLoss::LinkLost)),
                "{refused:?}"
            );
        }
        for deadline in [
            E::InitAckTimeout,
            E::OpenAckTimeout,
            #[cfg(feature = "session-unicast-accept")]
            E::AcceptingInactivityTimeout,
        ] {
            assert_eq!(
                end_cause_of(deadline),
                Some((
                    LinkCause::new(LinkCauseKind::Timeout, 0),
                    HandshakeLoss::Unanswered
                )),
                "{deadline:?}"
            );
        }
        assert_eq!(end_cause_of(E::LinkLost), None);
        assert_eq!(end_cause_of(E::SessionClose), None);
    }
}
