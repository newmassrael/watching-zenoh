// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session LIFECYCLE half of the neutral model: per-session state, the
//! dedicated drive thread, and the dial / listen loops.
//!
//! Moved here verbatim from `wz-capi-pico::session` at R311y498 so a second C
//! ABI can sit on it. Only three things changed, and none of them is behaviour:
//! the visibility widened to `pub` (it now crosses a crate boundary), the thread
//! and runtime NAMES dropped their `-pico` (they are shared now), and the one
//! pico-typed edge — `open_blocking` returning `Result<_, ZResult>` with pico's
//! `Z_ERR_GENERIC` — became [`OpenError`], which each ABI maps onto its own
//! codes. zenoh-pico's `z_result_t` and zenoh-c's are both `int8_t`, but their
//! VALUES differ, so returning one ABI's constant from shared code would have
//! been a latent wrong-code bug the moment the second ABI arrived.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
// Only the tests build a channel of their own: the open's hand-off to its caller is
// `crate::handoff`, which parks the caller without a std `Thread` handle.
#[cfg(test)]
use std::sync::mpsc;
use std::sync::Mutex as StdMutex;
use std::sync::{Arc, Condvar};
use std::task::{Context, Poll, Waker};
use std::thread::JoinHandle;
use std::time::Duration;

use tokio::sync::Notify;

use wz_host_sync::ThreadRole;
use wz_open_plan::configured_zid::ZID_LENGTH;
use wz_runtime_tokio::accept_bounds::AcceptBounds;
#[cfg(feature = "node-scouting")]
use wz_runtime_tokio::accept_loop::DialIntent;
#[cfg(feature = "peer")]
use wz_runtime_tokio::accept_loop::{
    accept_loop_offering_spawned, accept_loop_offering_spawned_local, DialIntentReceiver,
    DialIntentSender, FaceExecutor, SpawnedDrive,
};
use wz_runtime_tokio::limits::SessionLimits;
use wz_runtime_tokio::link_socket::LinkDefaults;
use wz_runtime_tokio::node_clock::{NodeHlc, TimestampingEnabled};
use wz_runtime_tokio::policy::{SessionPolicy, SnResolution, TcpKeepalive};
use wz_runtime_tokio::retry_period::RetryPolicy;
use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::session::LocalDeliveryDrain;
use wz_runtime_tokio::session_glue::{
    drive_session_dyn_send, DriveClosures, EntropyUnavailable, IterationEvent, KeepAliveConf,
    LinkRxConf, OsEntropy, OutboundKeyGate, RecordIntake, SendHostStage, SessionInitParams,
    SessionTimeouts, SessionZid, SigningKey, TxQueueConf, WhatAmI,
};
#[cfg(feature = "peer")]
use wz_runtime_tokio::session_open::{bind_endpoint_with_config, AcceptConfig, BoundListener};
use wz_runtime_tokio::session_open::{
    dial_endpoint, initiate_and_open_session_with_staging, offer_for_connect, DialConfig,
    OpenedSession, OpenedSessionParts, SessionOffer, DEFAULT_OPEN_TICK_MS,
};
#[cfg(feature = "peer")]
use wz_runtime_tokio::startup_phase::{
    drive_bind_phase_on, drive_phase_on, endpoint_policy, retry_until_bound_on, PhaseArm,
    PhasePolicy,
};
use wz_runtime_tokio::startup_phase::{drive_connect_phase_on, endpoint_schedule, PhaseBudget};

#[cfg(feature = "peer")]
use crate::faces::{CApiForwarder, GossipSetup};
use crate::faces::{OpenShmClients, SessionResources, SharedSession, DIAL_FACE_ID};
use crate::gossip::GossipPolicy;
use crate::handoff::{handoff, Reporter};
#[cfg(feature = "node-scouting")]
use crate::scouting_node::{ScoutLink, ScoutingPlan};
#[cfg(feature = "peer")]
use crate::scouting_responder::{bind_responder, Advertised, LateLocators, Responder};
use wz_platform::caller_span::CallerSpan;

// How an open's two phases treat an endpoint that fails is the document's, read by the open plan
// (`wz-open-plan`); the phases are run here and by the runtime.
pub use wz_open_plan::startup_phase::{DialPhase, ListenPhase};

/// Everything ONE dial attempt needs, owned, so a peer's per-endpoint faces
/// can each hold it on their own task.
struct Dialer {
    /// Each endpoint's dial config, built before any dial so a bad trust bundle
    /// fails the open rather than one attempt.
    dial_cfgs: Vec<(String, DialConfig)>,
    /// `transport/unicast/open_timeout`: the bound on each open this dialer makes, a configured
    /// endpoint's or a found one's, its dial and its handshake together.
    open_timeout: std::time::Duration,
    params: SessionInitParams,
    /// What every link this session dials offers at its handshake. See
    /// [`open_blocking`].
    offer: SessionOffer,
    clock: TokioTime,
    /// R3070 -- the trust material every dial is built from, kept so a locator the session
    /// FINDS (one no `dial_cfgs` entry was built for) is dialled the way a configured one is.
    #[cfg(feature = "node-scouting")]
    tls: CapiTlsConfig,
    /// The layer of each link kind, under a found locator's own keys as under a configured one's.
    #[cfg(feature = "node-scouting")]
    layer: LinkDefaults,
    /// `tcp-keepalive` of the session, kept so a locator it finds is dialled with its stream
    /// socket kept alive as a configured one's is.
    #[cfg(feature = "node-scouting")]
    keepalive: TcpKeepalive,
    /// What the node presents to a peer it dials (`transport/auth/usrpwd/{user,password}`),
    /// installed on every session this dialer opens before its first wire byte.
    auth: Option<crate::node_auth::NodeAuth>,
    /// The prefix the node's keys carry on the wire, which every session this dialer opens is
    /// made in.
    #[cfg(feature = "routing-namespace")]
    namespace: Option<wz_session_core::namespace::Namespace>,
    /// The node's admission of a second link to a node it holds, taken by every link this dialer
    /// opens before its first wire byte, as the accept loop's links take it, so the handshake
    /// asks it at the InitAck and again before the OpenAck is taken. `None` for a client, which
    /// holds one link.
    admission: Option<Arc<dyn wz_session_core::link_admission::LinkAdmission>>,
    /// The transport the program supplies, kept so a locator the session FINDS is dialled over
    /// it as a configured one is.
    #[cfg(feature = "node-scouting")]
    app: AppSlot,
}

impl Dialer {
    /// Dial `endpoint` and run the outbound handshake: upstream's
    /// `open_transport_unicast`, which both connects and opens the session and
    /// is what `peers_connector_retry` re-attempts. A peer that is up but not
    /// yet serving therefore retries like one that is down.
    async fn open(&self, endpoint: &str) -> Result<OpenedSession, OpenError> {
        self.open_endpoint(endpoint)
            .await
            .map_err(DialFailure::into_open_error)
    }

    /// [`Self::open`] for the first walk of a node's connect endpoints, which a link the node
    /// refused does not fail: the node holds, or prefers, another link to the one it dialled
    /// ([`wz_session_core::link_admission::LinkAdmission`]), so what the connect was for, being
    /// linked to that node, is true without a session of this dial. `None` is that answer. A
    /// dial that the walk repeats, or the re-dial of a lost link, still reads it as a dial that
    /// did not open, which is retried on its schedule and refused again while the other link
    /// stands.
    #[cfg(feature = "peer")]
    async fn open_or_held(&self, endpoint: &str) -> Result<Option<OpenedSession>, OpenError> {
        match self.open_endpoint(endpoint).await {
            Ok(session) => Ok(Some(session)),
            Err(DialFailure::Held) => Ok(None),
            Err(DialFailure::Failed(why)) => Err(why),
        }
    }

    async fn open_endpoint(&self, endpoint: &str) -> Result<OpenedSession, DialFailure> {
        let dial_cfg = self
            .dial_cfgs
            .iter()
            .find(|(e, _)| e == endpoint)
            .map(|(_, cfg)| cfg)
            .ok_or(OpenError::DriveFailed)?;
        self.open_with(endpoint, dial_cfg, None).await
    }

    /// Dial a locator the session found by scouting and open a session to `expected`, the node
    /// that answered from it. Upstream's `open_transport_unicast_with_zid`: a link that opens to
    /// another node than the Hello named is not the connection that was wanted. The dial is made
    /// for that node (decision D4 of `docs/session-lifecycle-intent.md`), so a link that another
    /// node answers closes at its InitAck, before any OpenSyn, as upstream's `open_link` closes
    /// it; it is [`OpenError::LinkFailed`], as a link that does not open is. `expected` is the
    /// zid as the routing graph spells it, trimmed or not.
    #[cfg(feature = "node-scouting")]
    async fn open_scouted(
        &self,
        locator: &str,
        expected: &[u8],
    ) -> Result<OpenedSession, OpenError> {
        let expected = wz_session_core::credential_identity::zid_from_wire(expected)
            .ok_or(OpenError::LinkFailed)?;
        let dial_cfg = dial_over(
            dial_config(&self.tls, locator)
                .map_err(|_| OpenError::LinkFailed)?
                .with_link_defaults(self.layer.clone())
                .with_tcp_keepalive(self.keepalive),
            &self.app,
        );
        self.open_with(locator, &dial_cfg, Some(expected))
            .await
            .map_err(DialFailure::into_open_error)
    }

    /// Dial `endpoint` and open a session over the link: a link that cannot be dialled is
    /// named as [`OpenError::of_endpoint`] names it, a link another node answers than the one
    /// `expected` names is [`OpenError::LinkFailed`], a handshake the far end answered out of
    /// step, lost or left unanswered is [`OpenError::HandshakeFailed`], and one that failed
    /// otherwise is [`OpenError::DriveFailed`]; a link the node refused in its handshake is
    /// [`DialFailure::Held`].
    async fn open_with(
        &self,
        endpoint: &str,
        dial_cfg: &DialConfig,
        expected: Option<[u8; wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES]>,
    ) -> Result<OpenedSession, DialFailure> {
        // The dial and the handshake are one open, bounded by `transport/unicast/open_timeout`
        // on the session's clock as `open_within_on` bounds the runtime's opens; one that runs
        // out did not complete. Run out after the dial, it waited for an answer that did not
        // come; run out in the dial, the link did not open.
        let dialled = AtomicBool::new(false);
        match wz_runtime_tokio::runtime_impl::timeout_on(
            &self.clock,
            wz_runtime_tokio::runtime_impl::whole_ms(self.open_timeout),
            self.open_unbounded(endpoint, dial_cfg, expected, &dialled),
        )
        .await
        {
            Ok(opened) => opened,
            Err(_) if dialled.load(Ordering::Relaxed) => Err(DialFailure::Failed(
                OpenError::HandshakeFailed(HandshakeFailure::TimedOut),
            )),
            Err(_) => Err(DialFailure::Failed(OpenError::LinkFailed)),
        }
    }

    /// [`Self::open_with`] without its bound; `dialled` is set once the link is dialled.
    async fn open_unbounded(
        &self,
        endpoint: &str,
        dial_cfg: &DialConfig,
        expected: Option<[u8; wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES]>,
        dialled: &AtomicBool,
    ) -> Result<OpenedSession, DialFailure> {
        // The endpoint's own QoS band rides the node's offer, as upstream's
        // opener reads it off the endpoint it dials.
        let offer = offer_for_connect(self.offer, endpoint).map_err(|_| OpenError::LinkFailed)?;
        let dialed = dial_endpoint(endpoint, dial_cfg)
            .await
            .map_err(|e| OpenError::of_endpoint(endpoint, &e))?;
        dialled.store(true, Ordering::Relaxed);
        // What the node presents is installed before any wire byte, so the InitSyn carries the
        // authentication offer. A node that states no credential installs nothing and dials as
        // it always did.
        let auth = self.auth.clone();
        // The session is made in the node's namespace and keeps it for its life.
        #[cfg(feature = "routing-namespace")]
        let made_in = wz_runtime_tokio::session_glue::MadeIn::new(self.namespace.clone());
        #[cfg(not(feature = "routing-namespace"))]
        let made_in = wz_runtime_tokio::session_glue::MadeIn::default();
        let admission = self.admission.clone();
        let stage = move |actions: &Arc<wz_runtime_tokio::session_glue::SessionLinkActions>| {
            if let Some(zid) = expected {
                actions.expect_peer_zid(zid);
            }
            if let Some(admission) = &admission {
                actions.install_link_admission(Arc::clone(admission), true);
            }
            #[cfg(any(feature = "access-extauth-usrpwd", feature = "access-extauth-pubkey"))]
            if let Some(dispatch) = auth.as_ref().and_then(|auth| auth.dial_dispatch()) {
                actions.install_auth_dispatch(dispatch);
            }
            #[cfg(not(any(feature = "access-extauth-usrpwd", feature = "access-extauth-pubkey")))]
            let _ = (&auth, actions);
            Ok(())
        };
        initiate_and_open_session_with_staging(
            dialed,
            self.params.clone(),
            offer,
            made_in,
            stage,
            self.clock,
            None,
            DEFAULT_OPEN_TICK_MS,
            // The handshake is held to the open's bound and to no shorter window, so the bound
            // `open_with` holds the open to is the one that ends it.
            SessionTimeouts::from_build().with_open_timeout(self.open_timeout),
        )
        .await
        .map_err(|e| {
            use wz_runtime_tokio::session_open::OpenError as Handshake;
            match e {
                Handshake::InitAckPeerMismatch => DialFailure::Failed(OpenError::LinkFailed),
                Handshake::LinkRefused => DialFailure::Held,
                // An initiator's handshake that ends before Established, not on its own bound:
                // the far end answered a step with another message, a Close among them, as a
                // node does that refuses the link.
                Handshake::Terminal => {
                    DialFailure::Failed(OpenError::HandshakeFailed(HandshakeFailure::Unexpected))
                }
                Handshake::LinkLost(_) => {
                    DialFailure::Failed(OpenError::HandshakeFailed(HandshakeFailure::LinkLost))
                }
                Handshake::HandshakeTimeout | Handshake::OpenTimeout(_) => {
                    DialFailure::Failed(OpenError::HandshakeFailed(HandshakeFailure::TimedOut))
                }
                _ => DialFailure::Failed(OpenError::DriveFailed),
            }
        })
    }
}

/// Why a dial gave no session: it failed, or the node refused the link in its handshake because
/// it holds or prefers another to the node it dialled.
enum DialFailure {
    Failed(OpenError),
    Held,
}

impl From<OpenError> for DialFailure {
    fn from(why: OpenError) -> Self {
        Self::Failed(why)
    }
}

impl DialFailure {
    /// A link the node refused is a dial that did not open, to a caller that does not tell it
    /// apart.
    fn into_open_error(self) -> OpenError {
        match self {
            Self::Failed(why) => why,
            Self::Held => OpenError::DriveFailed,
        }
    }
}

/// Why [`open_blocking`] could not produce a live session.
///
/// Deliberately NOT a `z_result_t`: the two C ABIs wz exports both typedef that
/// to `int8_t` and then disagree about the VALUES, so shared code returning one
/// ABI's constant would be a wrong-code bug in the other. Each shim maps this.
///
/// Not `Copy`: a refusal carries its reason ([`Self::ClockRefused`]), which the caller reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    /// The drive thread could not be spawned, its runtime could not be built,
    /// or the session did not reach Established.
    DriveFailed,
    /// Open-debt item 911 (found on the way) — a link the session was told to listen on, connect
    /// to or join could not be opened: zenoh-pico's `_Z_ERR_TRANSPORT_OPEN_FAILED`
    /// (`vendor/zenoh-pico/src/link/link.c` @ `ret = _Z_ERR_TRANSPORT_OPEN_FAILED;`).
    LinkFailed,
    /// An endpoint names a scheme no link of this build serves: zenoh-pico's
    /// `_Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN` (`ret = _Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN;`).
    SchemeUnknown,
    /// A dialled link's handshake did not reach a session, for the reason carried. zenoh-pico's
    /// open answers each reason with a code of its own, which the far end's behaviour decides and
    /// not the caller's (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
    /// `static z_result_t _z_unicast_handshake_open(`).
    HandshakeFailed(HandshakeFailure),
    /// The node was to have a clock and its clock was refused: `UHLC_MAX_DELTA_MS` states a bound
    /// the clock does not honour, carried here as the clock's own reason. Upstream's node does not
    /// start on such a value, and a node opened without the clock it was asked for would stamp
    /// nothing in silence.
    ClockRefused(wz_runtime_tokio::node_clock::MaxDeltaRefused),
    /// Two groups of the session state one port, and its group links do not keep each datagram by
    /// the address it was sent to (a host that tells none, or the program's transport), so no
    /// datagram on that port could be told to be one group's
    /// (`wz_capi_port::group::first_not_told_apart`): refused before any group is joined.
    GroupsNotToldApart,
}

impl OpenError {
    /// Why `endpoint` could not be opened, `error` being what opening it answered: a scheme no
    /// parse or no link of this build knows, or else a link that did not open.
    fn of_endpoint(endpoint: &str, error: &std::io::Error) -> Self {
        use wz_runtime_tokio::locator::{parse_any_locator, AnyLocatorError, LocatorParseError};
        let unknown_scheme = matches!(
            parse_any_locator(endpoint),
            Err(AnyLocatorError::Ip(LocatorParseError::UnknownProto(_)))
        );
        if unknown_scheme || error.kind() == std::io::ErrorKind::Unsupported {
            Self::SchemeUnknown
        } else {
            Self::LinkFailed
        }
    }
}

/// Why a dialled link's handshake did not reach a session ([`OpenError::HandshakeFailed`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandshakeFailure {
    /// The far end answered a step of the handshake with another message, a Close among them, as
    /// a node does that refuses the link: zenoh-pico's `_Z_ERR_MESSAGE_UNEXPECTED`
    /// (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
    /// `_Z_ERROR_RETURN(_Z_ERR_MESSAGE_UNEXPECTED);`).
    Unexpected,
    /// The link was lost before the far end answered: zenoh-pico's
    /// `_Z_ERR_TRANSPORT_RX_FAILED` (`vendor/zenoh-pico/src/transport/common/rx.c` @
    /// `return _Z_ERR_TRANSPORT_RX_FAILED;`).
    LinkLost,
    /// The far end did not answer within the open's bound: zenoh-pico's
    /// `_Z_ERR_TRANSPORT_RX_DURATION_EXPIRED` (`vendor/zenoh-pico/src/transport/common/rx.c` @
    /// `ret = _Z_ERR_TRANSPORT_RX_DURATION_EXPIRED;`).
    TimedOut,
}

/// Where the drive role reports whether the session opened, and why not.
type OpenReport = Reporter<Result<(), OpenError>>;

// --- the read task ---------------------------------------------------------

/// Whether the session's drive is being RUN: zenoh-pico's background executor,
/// as a C program sees it.
///
/// pico spawns the keep-alive, lease, read and accept tasks onto an executor when
/// it opens a session, and starts that executor only `if (opts.auto_start_read_task)`
/// (`vendor/zenoh-pico/src/api/api.c` @ `if (opts.auto_start_read_task) {`).
/// `zp_stop_read_task` stops it and `zp_start_read_task` starts it again, both
/// idempotent, and `zp_read_task_is_running` answers whether it is started
/// (`vendor/zenoh-pico/src/runtime/background_executor.c` @
/// `z_result_t _z_background_executor_inner_stop(`). While it is stopped the
/// session reads nothing, sends no keep-alive, checks no lease and accepts no
/// peer, and what arrives waits in the socket. A program relies on that: it opens
/// without the task, declares its subscribers, and starts it, so that nothing is
/// delivered to a subscriber that did not exist yet.
///
/// Every role of a wz session is driven by ONE future on the session's drive
/// thread (the accept loop holds every accepted face, a peer's faces are local
/// tasks that run only when it is polled), so the executor is one switch:
/// `Pausable` stops polling that future while the task is stopped. The faces
/// also wait here (`wait_running`) right after their open, before they read
/// a frame, so frames already in the socket when `z_open` returns are not read in
/// the same poll that announced the open.
///
/// The OPEN itself is never gated: pico connects a client and binds a listener
/// inside `z_open`, before its executor could run, and the gate passes until the
/// role has announced that the open is done (`mark_opened`). Closing
/// always passes, or the drive thread could never end.
///
/// A stop is SYNCHRONOUS, as pico's is: pico suspends its executor and joins the
/// executor's thread (`vendor/zenoh-pico/src/runtime/background_executor.c` @
/// `_Z_SET_IF_OK(ret, _z_task_join(&task_to_join));`), so when `zp_stop_read_task`
/// returns no callback is running and none will run. [`ReadGate::stop`] wakes the
/// drive thread and waits until it has parked, which is after whatever callback
/// it was inside has returned. A stop or a start made ON the drive thread, which
/// is where every callback runs, is REFUSED and changes nothing, as pico refuses
/// both from its executor's thread (`vendor/zenoh-pico/src/runtime/background_executor.c`
/// @ `return _Z_ERR_INVALID;  // suspend cannot be called from executor thread`);
/// waiting there would be waiting for itself.
pub struct ReadGate {
    /// pico's `_started`.
    running: AtomicBool,
    /// Whether the role has announced the open to the caller.
    opened: AtomicBool,
    /// Set by [`SessionState::close`].
    closing: AtomicBool,
    /// Whoever is parked on this gate.
    wakers: StdMutex<Vec<Waker>>,
    /// Every gated future that is alive and has been polled: the top-level drive and
    /// each spawned face. A stop waits for ALL of them (see [`GateTasks`]).
    tasks: StdMutex<GateTasks>,
    /// How many stops have been asked for.
    stop_epoch: AtomicU64,
    /// Signalled when a task parks or ends, and when the wait must end.
    parked: Condvar,
    /// Where the faces of the session are driven: see [`FaceDrive`]. The gate is the
    /// session's executor, which is why the choice lives here and travels with it to every
    /// place that spawns a face.
    face_drive: FaceDrive,
}

/// Where the data plane of each face of a session runs: the read, the decode and the
/// delivery to the C callbacks.
///
/// This is the ABI's contract and not a tuning knob. zenoh-pico's callbacks all run on the
/// session's one read task, so a program written for it does not lock what its callbacks
/// share, and a stop of the read task is a stop of every callback ([`ReadGate`]). zenoh-c's
/// callbacks are documented as concurrent (`CClosure` is `Sync`), and its receive runtime
/// serves each link on its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FaceDrive {
    /// Every face is driven on the session's drive thread, one at a time: zenoh-pico's.
    #[default]
    Serial,
    /// Every face is driven on a thread of its own, so that a callback that blocks, or just
    /// runs long, holds up its own link and no other: zenoh-c's. The control plane (the accept
    /// loop, the handshakes, the dials) stays on the drive thread.
    PerFace,
}

/// The gated futures of one session, which is what a synchronous stop has to wait for.
///
/// A node's callbacks run on more than one thread once each face is a task of its own, so
/// "the drive thread has parked" became "every task that can run a callback has parked".
/// A task is registered by its first poll (a future never polled holds nothing) and leaves
/// when it is dropped, so a stop never waits for one that is gone.
#[derive(Default)]
struct GateTasks {
    next: u64,
    slots: BTreeMap<u64, TaskSlot>,
}

/// One gated future's place in the gate.
struct TaskSlot {
    /// Its own waker, refreshed on each poll, so a stop can make it look at the gate even
    /// while it is idle.
    waker: Option<Waker>,
    /// The newest stop this task has parked for.
    parked_for: u64,
}

thread_local! {
    /// The gates whose gated futures this thread is polling right now, innermost last. A
    /// callback of a session runs inside one of those polls, so "this thread is inside the
    /// gate's poll" is "this is a callback of the session": the test that a stop or a start
    /// from a callback is refused, which pico does from its executor's thread.
    static POLLING: core::cell::RefCell<Vec<usize>> = const { core::cell::RefCell::new(Vec::new()) };
}

/// A start or a stop was made from inside the session's own callbacks. pico
/// answers `_Z_ERR_INVALID` and does nothing, and so does this ABI. The port's
/// type (`wz-capi-port`), which every engine's read task answers with.
pub use wz_capi_port::CalledFromReadTask;

impl ReadGate {
    /// A gate whose task runs from the start when `running`, and that otherwise
    /// holds the session as soon as its open has been announced.
    fn new(running: bool) -> Self {
        Self {
            running: AtomicBool::new(running),
            opened: AtomicBool::new(false),
            closing: AtomicBool::new(false),
            wakers: StdMutex::new(Vec::new()),
            tasks: StdMutex::new(GateTasks::default()),
            stop_epoch: AtomicU64::new(0),
            parked: Condvar::new(),
            face_drive: FaceDrive::Serial,
        }
    }

    /// The same gate, for a session whose faces are driven as `face_drive` says.
    fn with_face_drive(mut self, face_drive: FaceDrive) -> Self {
        self.face_drive = face_drive;
        self
    }

    fn face_drive(&self) -> FaceDrive {
        self.face_drive
    }

    /// Whether the calling thread is inside a poll of one of THIS gate's futures, which is
    /// where every callback of the session runs. Another session's gate is not this one:
    /// a callback of one session may stop another.
    fn in_callback(&self) -> bool {
        let this = self as *const ReadGate as usize;
        POLLING.with(|polling| polling.borrow().contains(&this))
    }

    /// The role has reached its ready point: from here a stopped task holds the
    /// session. Called BEFORE the caller is told, so a program that stops the task
    /// the moment `z_open` returns finds the gate already armed.
    fn mark_opened(&self) {
        self.opened.store(true, Ordering::SeqCst);
    }

    /// Whether the read task is running (`zp_read_task_is_running`). A closed
    /// session runs nothing.
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst) && !self.closing.load(Ordering::SeqCst)
    }

    /// Start the task (`zp_start_read_task`); idempotent, as pico's is. Refused
    /// from a callback, where a callback running means the task already does.
    pub fn start(&self) -> Result<(), CalledFromReadTask> {
        if self.in_callback() {
            return Err(CalledFromReadTask);
        }
        self.running.store(true, Ordering::SeqCst);
        self.wake_all();
        Ok(())
    }

    /// Stop the task (`zp_stop_read_task`); idempotent, as pico's is. Returns when
    /// EVERY gated future of the session has parked, so no callback is running on any
    /// thread and none will until the task is started (see the type's documentation).
    /// Refused from a callback, which would be waiting for itself.
    pub fn stop(&self) -> Result<(), CalledFromReadTask> {
        if self.in_callback() {
            return Err(CalledFromReadTask);
        }
        // The epoch first, then the flag: a task that sees the flag sees an epoch at
        // least this one, which is what it acknowledges.
        let epoch = self.stop_epoch.fetch_add(1, Ordering::SeqCst) + 1;
        self.running.store(false, Ordering::SeqCst);
        self.wake_tasks();
        self.wait_until_parked(epoch);
        Ok(())
    }

    /// Make every gated future look at the gate, even one that is idle.
    fn wake_tasks(&self) {
        let wakers: Vec<Waker> = match self.tasks.lock() {
            Ok(tasks) => tasks
                .slots
                .values()
                .filter_map(|slot| slot.waker.clone())
                .collect(),
            Err(_) => return,
        };
        for waker in wakers {
            waker.wake();
        }
    }

    /// Wait until every gated future has parked for stop number `epoch`, or no longer
    /// can (the session is closing, or the future is gone), or someone has started the
    /// task again meanwhile. A gate with no future that has ever been polled, or none
    /// left, has nothing to wait for.
    fn wait_until_parked(&self, epoch: u64) {
        loop {
            {
                let Ok(tasks) = self.tasks.lock() else {
                    return;
                };
                let all_parked = tasks.slots.values().all(|slot| slot.parked_for >= epoch);
                if all_parked
                    || self.closing.load(Ordering::SeqCst)
                    || self.running.load(Ordering::SeqCst)
                {
                    return;
                }
                // Timed, so that a wake-up that raced the checks above is noticed.
                let waited = self.parked.wait_timeout(tasks, Duration::from_millis(50));
                if waited.is_err() {
                    return;
                }
            }
            // A task that registered, or went idle, since the last wake is asked again.
            self.wake_tasks();
        }
    }

    /// The gated future `id` is about to park because the task is stopped: say so, for
    /// the newest stop asked for.
    fn acknowledge_park(&self, id: u64) {
        let epoch = self.stop_epoch.load(Ordering::SeqCst);
        if let Ok(mut tasks) = self.tasks.lock() {
            if let Some(slot) = tasks.slots.get_mut(&id) {
                if slot.parked_for < epoch {
                    slot.parked_for = epoch;
                }
            }
        }
        self.parked.notify_all();
    }

    /// Register the gated future on its first poll (`registered` holds its id from then
    /// on) and keep its waker for a stop.
    fn note_poll(&self, registered: &mut Option<u64>, waker: &Waker) -> Option<u64> {
        let mut tasks = self.tasks.lock().ok()?;
        let id = match *registered {
            Some(id) => id,
            None => {
                let id = tasks.next;
                tasks.next += 1;
                tasks.slots.insert(
                    id,
                    TaskSlot {
                        waker: None,
                        parked_for: 0,
                    },
                );
                *registered = Some(id);
                id
            }
        };
        if let Some(slot) = tasks.slots.get_mut(&id) {
            if !slot
                .waker
                .as_ref()
                .is_some_and(|known| known.will_wake(waker))
            {
                slot.waker = Some(waker.clone());
            }
        }
        Some(id)
    }

    /// The gated future `id` is gone: a stop has nobody left to wait for in its place.
    fn task_ended(&self, id: u64) {
        if let Ok(mut tasks) = self.tasks.lock() {
            tasks.slots.remove(&id);
        }
        self.parked.notify_all();
    }

    /// The session is closing: everything passes, so the drive can unwind.
    fn close(&self) {
        self.closing.store(true, Ordering::SeqCst);
        self.wake_all();
        self.parked.notify_all();
    }

    /// Whether a face, or the accept loop, may read.
    fn faces_may_run(&self) -> bool {
        self.running.load(Ordering::SeqCst) || self.closing.load(Ordering::SeqCst)
    }

    /// Whether the session's top-level future may be polled.
    fn drive_may_run(&self) -> bool {
        !self.opened.load(Ordering::SeqCst) || self.faces_may_run()
    }

    fn park(&self, waker: &Waker) {
        if let Ok(mut parked) = self.wakers.lock() {
            if !parked.iter().any(|w| w.will_wake(waker)) {
                parked.push(waker.clone());
            }
        }
    }

    fn wake_all(&self) {
        let parked = match self.wakers.lock() {
            Ok(mut parked) => std::mem::take(&mut *parked),
            Err(_) => return,
        };
        for waker in parked {
            waker.wake();
        }
    }

    /// [`Self::wait_running`]'s blocking form, for a face whose own thread steps its session and
    /// is no gated future ([`pump_face`]): returns at once while the task runs, and otherwise
    /// holds the thread until it is started (or the session closes). Its place in the gate
    /// (`registered`, taken at its first call, let go of by [`Self::leave`]) parks for each stop,
    /// so a stop returns once the thread is held here, as it returns once a gated future has
    /// parked. `wake` must end whatever the thread blocks in between two calls (its link's wait)
    /// as well as this hold: a stop wakes it to come here.
    #[cfg(unix)]
    fn hold_while_stopped(&self, registered: &mut Option<u64>, wake: &Waker) {
        loop {
            let id = self.note_poll(registered, wake);
            if self.faces_may_run() {
                return;
            }
            self.park(wake);
            // Re-checked after the waker is published, so a start that landed between the check
            // and the park is not lost.
            if self.faces_may_run() {
                return;
            }
            if let Some(id) = id {
                self.acknowledge_park(id);
            }
            std::thread::park();
        }
    }

    /// The thread that held `registered` ([`Self::hold_while_stopped`]) ends: a stop has nobody
    /// left to wait for in its place.
    #[cfg(unix)]
    fn leave(&self, registered: Option<u64>) {
        if let Some(id) = registered {
            self.task_ended(id);
        }
    }

    /// Wait until the task runs (or the session closes). A face calls this right
    /// after its open, and the listen role before its accept loop.
    async fn wait_running(&self) {
        std::future::poll_fn(|cx| {
            if self.faces_may_run() {
                return Poll::Ready(());
            }
            self.park(cx.waker());
            // Re-checked after the waker is published, so a start that landed
            // between the check and the park is not lost.
            if self.faces_may_run() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await
    }

    /// Announce the open to the caller: arm the gate, then report success. The
    /// order is the point (see [`Self::mark_opened`]). `true` when the caller is
    /// gone.
    fn announce_open(&self, tx: &OpenReport) -> bool {
        self.mark_opened();
        tx.send(Ok(())).is_err()
    }
}

/// The session's top-level future, polled only while its read task may run.
///
/// A future that is not polled reads no socket, fires no timer and runs none of
/// the local tasks it owns, which is exactly a stopped executor. Its writers are
/// spawned tasks on the runtime and keep running, as a pico `z_put` writes on the
/// caller's thread whether or not the executor does.
///
/// A session has several: the top-level drive, and each face that is a task of its own
/// ([`GateFaces`]). Each is registered in the gate by its first poll, and a stop waits for
/// every one of them to park.
struct Pausable<F> {
    gate: Arc<ReadGate>,
    inner: Pin<Box<F>>,
    /// This future's place in the gate, taken by its first poll.
    registered: Option<u64>,
    /// Whether this future takes a place in the gate at all: see [`Self::nested`].
    takes_a_slot: bool,
}

impl<F> Pausable<F> {
    fn new(gate: Arc<ReadGate>, inner: F) -> Self {
        Self {
            gate,
            inner: Box::pin(inner),
            registered: None,
            takes_a_slot: true,
        }
    }

    /// A gated future that is polled only from inside ANOTHER gated future's poll, on its
    /// thread: a serial face, which is a local task of the drive thread's `LocalSet`. It
    /// holds while the task is stopped, as every gated future does, and takes no place in
    /// the gate, so a stop does not wait for it.
    ///
    /// It must not take one. A stop waits until every place has parked, and a nested future
    /// parks only when it is polled, which happens only inside its parent's poll; a parent
    /// that is polled after the stop parks before it polls anything inside it. So once the
    /// drive thread was idle when the stop came, the nested place could never park: the stop
    /// woke the parent, the parent parked and said so, the stop woke it again, and the two
    /// threads passed that wake back and forth for as long as anyone waited. Measured on the
    /// hosted pico lane (`pico_read_task_twice_and_diff`, three runs in a row): the C driver
    /// never returned from `zp_stop_read_task`, and both its thread and the drive thread were
    /// running when the test gave up.
    ///
    /// Nothing is lost by not waiting for it. The parent's place parks at the start of a poll
    /// on the same thread that runs the nested future, so when it has parked the nested
    /// future is not running, and it is not polled again until a start.
    #[cfg(feature = "peer")]
    fn nested(gate: Arc<ReadGate>, inner: F) -> Self {
        Self {
            gate,
            inner: Box::pin(inner),
            registered: None,
            takes_a_slot: false,
        }
    }
}

/// Marks the calling thread as inside a poll of a gate's future for as long as it lives,
/// which is what [`ReadGate::in_callback`] reads. Dropped on unwind too, so a panic in a
/// callback does not leave the thread marked.
struct PollingGuard;

impl PollingGuard {
    fn enter(gate: &ReadGate) -> Self {
        POLLING.with(|polling| polling.borrow_mut().push(gate as *const ReadGate as usize));
        PollingGuard
    }
}

impl Drop for PollingGuard {
    fn drop(&mut self) {
        POLLING.with(|polling| {
            polling.borrow_mut().pop();
        });
    }
}

impl<F: Future> Future for Pausable<F> {
    type Output = F::Output;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<F::Output> {
        let this = self.get_mut();
        let id = if this.takes_a_slot {
            this.gate.note_poll(&mut this.registered, cx.waker())
        } else {
            None
        };
        if !this.gate.drive_may_run() {
            this.gate.park(cx.waker());
            if !this.gate.drive_may_run() {
                // Parked: the inner future is not polled again until a start, so
                // no callback of the session is running on its account. A stop
                // waits for every future of the session to be here.
                if let Some(id) = id {
                    this.gate.acknowledge_park(id);
                }
                return Poll::Pending;
            }
        }
        let _polling = PollingGuard::enter(&this.gate);
        this.inner.as_mut().poll(cx)
    }
}

impl<F> Drop for Pausable<F> {
    fn drop(&mut self) {
        if let Some(id) = self.registered {
            self.gate.task_ended(id);
        }
    }
}

/// Spawn `future` on the session's runtime as a task of its own, gated like the top-level
/// drive: it is polled only while the read task may run, and a stop waits for it.
///
/// What a face that is not driven by the accept loop (a dialled endpoint's leg) uses to be a
/// task of its own and not a share of the drive thread.
#[cfg(feature = "peer")]
fn spawn_gated<F>(gate: &Arc<ReadGate>, future: F) -> tokio::task::JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    // Onto the session's OWN runtime, named as a handle and not through the ambient spelling:
    // this node builds one runtime per session ([`open_blocking`]) and has no part in the
    // `WZ_RUNTIME` subsystem partition, so there is no subsystem for the task to name.
    tokio::runtime::Handle::current().spawn(Pausable::new(
        gate.clone(),
        CallerSpan::current().carry(future),
    ))
}

/// Spawn the leg of one endpoint (its dial, its re-dials and its face), where the session's
/// [`FaceDrive`] puts it: a local task of the drive thread for [`FaceDrive::Serial`], a task
/// of the runtime for [`FaceDrive::PerFace`], whose face is then moved to a thread of its own
/// by [`drive_face_on`] and which is otherwise idle (it dials, and waits).
///
/// Called on the drive thread's `LocalSet`, which `Serial` needs.
#[cfg(feature = "peer")]
fn spawn_leg<F>(gate: &Arc<ReadGate>, future: F) -> tokio::task::JoinHandle<()>
where
    F: Future<Output = ()> + Send + 'static,
{
    match gate.face_drive() {
        FaceDrive::Serial => tokio::task::spawn_local(CallerSpan::current().carry(future)),
        FaceDrive::PerFace => spawn_gated(gate, future),
    }
}

/// What a face's thread reports back to the task that waits for it.
enum OwnThreadEnd<T> {
    /// The future ran to its end.
    Done(T),
    /// The thread could not run it (no runtime could be built there): the waiter runs it itself.
    Inline,
}

/// What stops a face's thread when the task waiting for it goes away, and then waits for it.
///
/// The wait is what `z_close` rests on: the callbacks of a face run on this thread, and the C
/// `drop(context)` that follows a close must not race one. It is skipped when the thread being
/// dropped from is the face's own (a callback that closes its own session cannot wait for
/// itself).
struct OwnThreadGuard {
    cancel: Arc<Notify>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for OwnThreadGuard {
    fn drop(&mut self) {
        self.cancel.notify_one();
        if let Some(thread) = self.thread.take() {
            if thread.thread().id() != std::thread::current().id() {
                let _ = thread.join();
            }
        }
    }
}

/// Run `future` on a thread of its own, polled only while the read task may run ([`Pausable`]),
/// and hand its output to whoever awaits the result.
///
/// This is what makes a face independent of every other: the face's callbacks run on this
/// thread, so a callback that blocks stops this face and nothing else. A pool of workers
/// cannot promise that. Measured on a session with two faces: the drive of both landed on one
/// worker, and the first callback to block held the second face for as long as it blocked, with
/// four workers as with two.
///
/// The thread has a runtime of its own with a clock and a reactor, and the face's TCP socket is
/// given to that reactor before the face is driven ([`drive_face_on`]): the thread sleeps in its
/// own wait and reads when the socket is readable. Left with the session's runtime, the socket
/// would be found readable by a worker of that runtime, which would wake this thread through a
/// futex: a thread hop on every message received.
///
/// Dropping the result before it is ready cancels the future (it is dropped on its own thread)
/// and waits for the thread. If no thread can be had the future runs as a task of the runtime
/// instead, which is a worse place for it and not a failure.
fn run_on_own_thread<F>(
    gate: Arc<ReadGate>,
    future: F,
) -> Pin<Box<dyn Future<Output = F::Output> + Send>>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    // The face's thread is polled in the span its leg runs in, as is the fallback that polls it
    // here.
    let future = CallerSpan::current().carry(future);
    // Handed to the thread through a slot, so that when no thread starts the future is still
    // here to be run another way.
    let slot = Arc::new(StdMutex::new(Some(future)));
    let cancel = Arc::new(Notify::new());
    let (done_tx, done_rx) = tokio::sync::oneshot::channel::<OwnThreadEnd<F::Output>>();
    let started = FACE.builder().stack_size(DRIVE_THREAD_STACK_BYTES).spawn({
        let slot = slot.clone();
        let cancel = cancel.clone();
        let gate = gate.clone();
        move || {
            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_io()
                .enable_time()
                .build()
            {
                Ok(rt) => rt,
                Err(_) => {
                    let _ = done_tx.send(OwnThreadEnd::Inline);
                    return;
                }
            };
            let Some(future) = slot.lock().ok().and_then(|mut slot| slot.take()) else {
                return;
            };
            let end = rt.block_on(async {
                tokio::select! {
                    output = Pausable::new(gate, future) => Some(output),
                    _ = cancel.notified() => None,
                }
            });
            if let Some(output) = end {
                let _ = done_tx.send(OwnThreadEnd::Done(output));
            }
        }
    });
    let thread = match started {
        Ok(thread) => thread,
        Err(_) => {
            let future = slot.lock().ok().and_then(|mut slot| slot.take());
            return match future {
                Some(future) => Box::pin(Pausable::new(gate, future)),
                None => Box::pin(std::future::pending()),
            };
        }
    };
    let guard = OwnThreadGuard {
        cancel,
        thread: Some(thread),
    };
    Box::pin(async move {
        let _guard = guard;
        match done_rx.await {
            Ok(OwnThreadEnd::Done(output)) => output,
            Ok(OwnThreadEnd::Inline) => {
                let future = slot.lock().ok().and_then(|mut slot| slot.take());
                match future {
                    Some(future) => Pausable::new(gate, future).await,
                    None => std::future::pending().await,
                }
            }
            // The thread ended with no output and was not cancelled: the face's drive panicked.
            // The panic is raised again here, where the task that spawned this one reads it as
            // the drive of that face having failed.
            Err(_) => panic!("the thread of a face ended without a result"),
        }
    })
}

/// [`drive_face`], where the session's [`FaceDrive`] runs it: inline for `Serial`, on a thread
/// of its own for `PerFace`.
async fn drive_face_on(
    face: u64,
    session: OpenedSession,
    shared: Arc<SharedSession>,
    closing: impl Future<Output = ()> + Send + 'static,
    on_up: impl FnOnce() + Send + 'static,
    gate: Arc<ReadGate>,
) -> bool {
    match gate.face_drive() {
        FaceDrive::Serial => {
            drive_face(
                face,
                session,
                &shared,
                closing,
                on_up,
                &gate,
                #[cfg(unix)]
                None,
            )
            .await
        }
        FaceDrive::PerFace => {
            // A face whose link its own thread can read steps its session there with no runtime
            // of its own ([`pump_face`]), the node's ingress asked of each record its receive
            // walks ([`PumpedSink`]), whether the node states a policy or not.
            #[cfg(unix)]
            let mut session = session;
            #[cfg(unix)]
            if let Some(handed) = session.inbound.hand_over() {
                return drive_face(face, session, &shared, closing, on_up, &gate, Some(handed))
                    .await;
            }
            let own = gate.clone();
            run_on_own_thread(own, async move {
                // The thread's own reactor takes the socket, so that its reads are woken by
                // the socket and not by another thread's reactor.
                let mut session = session;
                session.inbound.rebind_to_current_runtime();
                drive_face(
                    face,
                    session,
                    &shared,
                    closing,
                    on_up,
                    &gate,
                    #[cfg(unix)]
                    None,
                )
                .await
            })
            .await
        }
    }
}

// --- per-session state -----------------------------------------------------

/// The C session handle: the face registry + subscription SSOT the C thread
/// declares and publishes through, plus the drive thread's shutdown signal and
/// join handle.
pub struct SessionState {
    pub shared: Arc<SharedSession>,
    /// This session's own zid, zero-padded to 16 bytes; the INIT carries the same id with
    /// the trailing zero bytes trimmed (see [`session_zids`]).
    ///
    /// R311y528 — minted on the CALLING thread in [`open_blocking`] and handed
    /// to the drive thread, rather than minted inside the drive future. pico's
    /// `z_info_zid` must report the identity the peer actually sees
    /// (`~/zenoh-pico/src/api/api.c`, `_z_session_get_zid`), so the id has to
    /// exist somewhere the C thread can read it. Minting it before the spawn is
    /// also what makes the two equal by construction instead of by convention:
    /// there is one `fresh_zid()` call per session and both readers use it.
    zid: [u8; ZID_LENGTH],
    shutdown: Arc<Notify>,
    stop: Arc<AtomicBool>,
    driver: StdMutex<Option<JoinHandle<()>>>,
    /// R2957 — per-session state that belongs to ONE C ABI and not to this
    /// ABI-neutral core: zenoh-c's session owns a shared-memory provider
    /// (upstream's `Runtime::get_shm_provider`), and zenoh-pico has no shared
    /// memory at all. Set once, by the shim, right after the open; see
    /// [`Self::set_abi_extension`].
    abi_extension: wz_platform::os::OnceLock<Box<dyn std::any::Any + Send + Sync>>,
    /// Whether the session's drive is being run: pico's background executor. See
    /// [`ReadGate`].
    read_gate: Arc<ReadGate>,
    /// What the session applies itself above its links, as its open was told
    /// ([`OpenStance::session_defaults`]).
    session_defaults: crate::session_defaults::SessionDefaults,
    /// The time base the session's clock reads, held for as long as the session runs
    /// ([`OpenStance::time_base`]).
    #[cfg(feature = "time-base")]
    _time_base: Option<wz_runtime_tokio::time_base::TimeBaseHold>,
}

impl SessionState {
    /// Start the read task (pico `zp_start_read_task`); idempotent. Refused from
    /// inside one of the session's own callbacks.
    pub fn start_read_task(&self) -> Result<(), CalledFromReadTask> {
        self.read_gate.start()
    }

    /// Stop the read task (pico `zp_stop_read_task`); idempotent, and it returns
    /// only once no callback is running. While it is stopped the session reads
    /// nothing and sends no keep-alive, and what arrives waits in the socket.
    /// Refused from inside one of the session's own callbacks.
    pub fn stop_read_task(&self) -> Result<(), CalledFromReadTask> {
        self.read_gate.stop()
    }

    /// Whether the read task is running (pico `zp_read_task_is_running`).
    pub fn read_task_is_running(&self) -> bool {
        self.read_gate.is_running()
    }

    /// Attach this ABI's per-session state. Once: a second call is refused and
    /// returns the value it was handed, so a shim cannot silently replace
    /// state a live handle already reads.
    pub fn set_abi_extension<E: std::any::Any + Send + Sync>(&self, ext: E) -> Result<(), E> {
        self.abi_extension.set_with(ext, |ext| Box::new(ext))
    }

    /// This ABI's per-session state, if the shim attached one of type `E`.
    pub fn abi_extension<E: std::any::Any>(&self) -> Option<&E> {
        self.abi_extension.get()?.downcast_ref::<E>()
    }

    /// What the session applies itself above its links, which every ABI that publishes through
    /// it reads here.
    pub fn session_defaults(&self) -> &crate::session_defaults::SessionDefaults {
        &self.session_defaults
    }

    /// This session's own zid (pico `z_info_zid`). Always the id the INIT
    /// carried, padded — see the field.
    pub fn zid(&self) -> [u8; ZID_LENGTH] {
        self.zid
    }

    /// Whether [`Self::close`] has already run (R311y559 — pico
    /// `z_session_is_closed`).
    ///
    /// Reads the SAME `stop` latch the drive loop races against, rather than a
    /// second flag set beside it: a separate "closed" boolean would have to be
    /// kept in step with the latch, and the whole point of the latch is that it
    /// is the one fact both the C thread and the drive thread agree on.
    pub fn is_closed(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Signal the drive loop to stop and join the driver thread. Idempotent.
    pub fn close(&self) {
        // The latch is set BEFORE the notify, and is what makes the close
        // race-free: a `Notify` permit is single-use, so the latch covers a
        // `z_close` landing before the shutdown future is ever polled, while
        // `notify_one` (which stores a permit when no waiter is parked yet)
        // covers one landing between that check and the await. `notify_waiters`
        // would instead DROP the wakeup and the join below would hang.
        self.stop.store(true, Ordering::SeqCst);
        // The gate is opened BEFORE the join, and that is load-bearing: a session
        // whose read task is stopped is not being polled at all, so neither the
        // latch above nor the notify below could reach the shutdown future inside
        // it, and the join would wait for a thread that is waiting for this call.
        self.read_gate.close();
        self.shutdown.notify_one();
        if let Ok(mut guard) = self.driver.lock() {
            if let Some(handle) = guard.take() {
                let _ = handle.join();
            }
        }
        // Drop every face, which ENDS every in-flight `z_get` — pico's
        // `_z_session_close` -> `_z_flush_pending_queries`
        // (`~/zenoh-pico/src/session/utils.c:194`). See
        // [`SharedSession::clear_faces`] for why this is load-bearing rather
        // than tidiness: without it a get outstanding at `z_close` never fires
        // its completion, and one issued after `z_close` hangs forever.
        //
        // Ordering is the whole safety argument: the driver thread is JOINED
        // above, so no drive-thread callback can race the C `drop(context)`
        // this runs. Idempotent — a second `close` (or the `Drop` impl) finds
        // the registry already empty.
        self.shared.clear_faces();
        // And the declarations, whose closures the faces' copies no longer hold alone: a close
        // runs the `drop(context)` of every closure the session holds, the background ones
        // included, as pico's does.
        self.shared.clear_declarations();
        // And the gets the session asked for itself that still stand (one a query the program
        // keeps holds open on the session's own queryable): ended here, then joined, so no call
        // or end of one runs on another thread once the close returns.
        self.shared.end_live_gets();
    }
}

impl Drop for SessionState {
    fn drop(&mut self) {
        self.close();
    }
}

/// A fresh session zid, mirroring pico's default.
///
/// pico generates one per session: `_z_session_get_zid` takes the zid from
/// `Z_CONFIG_SESSION_ZID_KEY` when the config carries one, and otherwise
/// generates a random `Z_ZID_LENGTH`-byte id
/// (`~/zenoh-pico/src/api/api.c:846-855`). Round 1 instead hard-coded one zid
/// per ROLE, so every dialer this library opened claimed the SAME identity —
/// tolerable while a session held exactly one peer, but wrong for a listener
/// meant to hold several DISTINCT ones, since zenoh identifies a peer by its
/// zid.
///
/// Scope of the fix, measured rather than assumed: with this crate's feature set
/// the collision is currently LATENT, not an observed break. `transport-multilink`
/// (whose `join_link` aggregates same-zid links onto one logical session) is not
/// in the default bundle, and `FaceForwarder::dedups_faces_by_zid` defaults to
/// false, so two same-zid dialers are today still held as two faces — the
/// multi-peer gate test passes either way. This is a fidelity fix that also
/// closes that latent hazard, not a repair of a reproduced failure.
///
/// The override is [`ConfiguredZid`]: a caller whose config states an id opens on
/// that one and this is what it does NOT call. The zenoh-c ABI reads its `id`
/// key and the zenoh-pico ABI its `Z_CONFIG_SESSION_ZID_KEY`, so this is the path of a config
/// that states neither.
///
/// `None` on OS-entropy failure, which fails the open — the choice the session
/// makes for every per-handshake value it draws: a source that fails leaves no
/// value to use rather than a reused one (`draw_cookie_nonce` in
/// wz-session-core's `session_actions.rs`). Handing back a fixed id instead
/// would reintroduce exactly the peer-collision this exists to prevent.
///
/// (R2783 re-pointed this: it cited `OpenError::AuthEntropy` by line, a
/// variant that no longer exists because no open seam draws a challenge now.)
fn fresh_zid() -> Option<[u8; ZID_LENGTH]> {
    let mut zid = [0u8; ZID_LENGTH];
    getrandom::getrandom(&mut zid).ok()?;
    // An id of all zero bytes names nothing (zenoh refuses it), as a failed source does.
    if zid.iter().all(|byte| *byte == 0) {
        return None;
    }
    Some(zid)
}

/// The two forms of the id a session stands on, from ONE choice: what
/// `z_info_zid` reports (sixteen bytes) and what the INIT carries.
///
/// The first is the id zero-padded to sixteen bytes and the second the trimmed form of
/// it, and it is the trimmed one that goes on the wire: zenoh writes an id as the bytes up
/// to its last non-zero one, so `c11e47c11e49` is six on the wire and a peer that logs the
/// session's id reads it as such. That holds for a minted id as much as for a configured
/// one: a minted id whose last byte is zero (one in 256) is fifteen bytes on the wire, and
/// the sixteen it used to put there made a node found through the routing graph, which
/// holds the trimmed form, unequal to the same node met on a link. `None` only when the
/// entropy source fails on the default path, which fails the open.
///
/// A free function and not a block in [`open_blocking`] so that the choice can be
/// held by a test that has no peer to look at the INIT.
fn session_zids(configured: Option<ConfiguredZid>) -> Option<([u8; ZID_LENGTH], SessionZid)> {
    match configured {
        Some(configured) => Some((configured.padded(), configured.into_wire())),
        None => minted_zids(fresh_zid()?),
    }
}

/// The two forms of the id a session opens on, from `configured`, the id its configuration
/// states, which is the session's whatever `policy` says: an unstated one is drawn at random
/// (upstream's), or derived under `zid-derivation = address-ports` from `owned`, the node's own
/// address its configuration states, and the `listen` endpoints ([`derived_zids`]). A refused
/// derivation fails the open with its reason logged, and so does an entropy source that fails.
fn open_zids(
    configured: Option<ConfiguredZid>,
    policy: &SessionPolicy,
    listen: &[String],
    owned: Option<[u8; 4]>,
) -> Result<([u8; ZID_LENGTH], SessionZid), OpenError> {
    match (configured, policy.zid_derivation()) {
        (None, wz_session_core::policy::ZidDerivation::AddressPorts) => derived_zids(listen, owned)
            .map_err(|refused| {
                log_open_failure("zid", &refused.to_string());
                OpenError::DriveFailed
            }),
        (configured, _) => session_zids(configured).ok_or(OpenError::DriveFailed),
    }
}

/// The two forms of the id `zid-derivation = address-ports` derives from `owned`, the node's
/// own address its configuration states, the `listen` endpoints and eight random bytes, see
/// [`wz_session_core::zid_derivation`]: the stated address heads the id, else the first listener
/// that binds an address of the node's. A node that states none and whose listeners name none is
/// refused with the reason, as is one whose random source fails.
fn derived_zids(
    listen: &[String],
    owned: Option<[u8; 4]>,
) -> Result<([u8; ZID_LENGTH], SessionZid), DerivedZidError> {
    use wz_session_core::zid_derivation::{ListenerFacts, RANDOM_BYTES};
    let mut random = [0u8; RANDOM_BYTES];
    getrandom::getrandom(&mut random).map_err(|_| DerivedZidError::Entropy)?;
    let derived = ListenerFacts::of_endpoints(listen.iter().map(String::as_str))
        .derive(owned, random)
        .map_err(DerivedZidError::Address)?;
    minted_zids(derived).ok_or(DerivedZidError::Entropy)
}

/// Why [`derived_zids`] derived no zid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DerivedZidError {
    /// Neither the configuration nor the listeners gave the node an address a zid can be built
    /// on.
    Address(wz_session_core::zid_derivation::ZidDerivationError),
    /// The random source failed, which fails the open as a random zid's failure does.
    Entropy,
}

impl core::fmt::Display for DerivedZidError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Address(refused) => core::fmt::Display::fmt(refused, f),
            Self::Entropy => f.write_str("the random source gave no bytes for the zid"),
        }
    }
}

/// The two forms of an id the session minted for itself, see [`session_zids`]. `None` for
/// sixteen zero bytes, which trim to no zid at all.
fn minted_zids(minted: [u8; ZID_LENGTH]) -> Option<([u8; ZID_LENGTH], SessionZid)> {
    let wire = SessionZid::new(wz_runtime_tokio::zid_hex::canonical_zid(&minted)).ok()?;
    Some((minted, wire))
}

// The identity a document states is read by the open plan (`wz-open-plan`).
pub use wz_open_plan::configured_zid::ConfiguredZid;

/// What a session's links are told about transmitting: the queue model the calling ABI stands
/// for, and the batch size the session ADVERTISES in its InitSyn or InitAck.
///
/// The batch size is the half of the negotiation this node controls: the size both ends settle on
/// is the smaller of the two advertised, and a frame the writer builds past it is fragmented
/// (`emit_frame_or_fragments`). It was a constant here, so a config that stated
/// `transport/link/tx/batch_size` was read and then not put on the wire, and a session could not
/// be made to negotiate anything below 65535. Travelling WITH the queue model because both are
/// read at the same place, `init_params` (not linked: it is private), by every role that mints
/// parameters.
#[derive(Clone, Copy, Debug)]
pub struct LinkTx {
    /// The transmit model: see [`OpenStance::tx_queue`].
    pub queue: TxQueueConf,
    /// The batch size advertised, in bytes.
    pub batch_size: u16,
    /// The lease advertised, in milliseconds: see [`OpenStance::lease_ms`].
    pub lease_ms: u64,
    /// How often the session's keepalive speaks on an idle link: see
    /// [`OpenStance::keep_alive`].
    pub keep_alive: KeepAliveConf,
    /// The width of the sequence numbers advertised in the InitSyn or InitAck: see
    /// [`OpenStance::sn_resolution`].
    pub sn_resolution: SnResolution,
}

/// What a session's links are told, as upstream's `transport/link` block holds it: the transmit
/// half [`LinkTx`] and the receive half [`LinkRxConf`].
///
/// The two halves travel as one value because they are read at the same place, `init_params` (not
/// linked: it is private), and every role and every group that mints parameters is handed both.
/// The receive half was `LinkRxConf::default()` there, so neither ABI could bound what its
/// sessions rejoin from fragments: zenoh-c read `transport/link/rx/max_message_size` and dropped
/// it, and zenoh-pico's `FRAG_MAX_SIZE` had nowhere to go.
#[derive(Clone, Copy, Debug)]
pub struct LinkConf {
    /// The transmit half.
    pub tx: LinkTx,
    /// The receive half: see [`OpenStance::link_rx`].
    pub rx: LinkRxConf,
    /// How long an inbound link gets to complete its handshake and how many get it at once:
    /// see [`OpenStance::accept`]. Read by the accepting roles only.
    pub accept: AcceptBounds,
    /// The policies of the session the links belong to: see [`OpenStance::session_policy`].
    /// Carried here because `init_params` is where every role hands them to a session.
    pub policy: SessionPolicy,
    /// The session limits of the session the links belong to: see
    /// [`OpenStance::session_limits`]. Carried here for the reason [`Self::policy`] is.
    pub limits: SessionLimits,
    /// What the session holds a key it declares to: see [`OpenStance::key_gate`]. Carried here
    /// for the reason [`Self::policy`] is.
    pub key_gate: OutboundKeyGate,
}

// The defaults a document plans from where it states none are the reader's (`wz-open-plan`).
pub use wz_open_plan::node_defaults::{DEFAULT_BATCH_SIZE, DEFAULT_LEASE_MS};

/// Fixed session-init parameters (mirrors the wz-ap-demo defaults), with a
/// per-session [`fresh_zid`].
///
/// R311y820 — FALLIBLE, and the reason is the same one that already made
/// `fresh_zid` fallible six lines above: this builder needs OS entropy, and
/// there is no honest constant to fall back to. The cookie signing key was
/// `vec![0xAB; 32]`, a literal in a public repository, so every session this C
/// ABI opened as an acceptor minted its anti-amplification cookie under a key
/// anyone could read.
pub(crate) fn init_params(
    whatami: WhatAmI,
    zid: SessionZid,
    link_conf: LinkConf,
) -> Result<SessionInitParams, EntropyUnavailable> {
    Ok(SessionInitParams {
        whatami,
        zid,
        seq_num_res: link_conf.tx.sn_resolution,
        req_id_res: 2,
        batch_size: link_conf.tx.batch_size,
        lease_ms: link_conf.tx.lease_ms,
        keep_alive: link_conf.tx.keep_alive,
        initial_sn: 0,
        cookie: Vec::new(),
        tx_queue: link_conf.tx.queue,
        link_rx: link_conf.rx,
        policy: link_conf.policy,
        limits: link_conf.limits,
        cookie_signing_key: SigningKey::from_entropy(&mut OsEntropy)?.into(),
        region: None,
        key_gate: link_conf.key_gate,
    })
}

/// Everything both drive roles need that is not the endpoint itself.
///
/// R311y528 — introduced when threading the session zid through pushed
/// `drive_dial` to eight parameters. Grouping is the right answer rather than a
/// second `#[allow(clippy::too_many_arguments)]`: these six travel TOGETHER by
/// construction — they are exactly the per-session state `open_blocking` mints
/// and hands to whichever role runs — and passing them as one value also removes
/// the argument-order hazard six same-shaped `Arc`s otherwise carry. The
/// pre-existing allow on `drive_listen` came off with it.
struct DriveContext {
    /// This session's own zid in the form the INIT carries: fixed on the calling
    /// thread, from the same value as [`SessionState::zid`], so the two cannot
    /// disagree. Sixteen random bytes on the default path; the trimmed bytes of a
    /// [`ConfiguredZid`] when the config stated one.
    zid: SessionZid,
    shared: Arc<SharedSession>,
    /// Unblocks `z_open`: `true` once the role has reached its ready point
    /// (handshake settled for dial, bind complete for listen), `false` on any
    /// failure before it.
    tx: OpenReport,
    shutdown: Arc<Notify>,
    stop: Arc<AtomicBool>,
    clock: TokioTime,
    /// The transmit model the calling ABI stands for: zenoh's bounded queue for
    /// zenoh-c, pico's blocking write for zenoh-pico. See [`open_blocking`].
    link_conf: LinkConf,
    /// The capabilities the calling ABI's session offers, dialled and accepted
    /// alike. See [`open_blocking`].
    offer: SessionOffer,
    /// Whether the session's drive is being run. Shared with [`SessionState`],
    /// which is what a C program starts and stops it through.
    gate: Arc<ReadGate>,
    /// R3070 -- what the session does with multicast scouting, when it scouts at all: see
    /// [`OpenStance::scouting`].
    #[cfg(feature = "node-scouting")]
    scouting: Option<ScoutingPlan>,
    /// R3074 -- where the nodes a peer is told of are posted to be dialled, and the end the
    /// connector reads them from. Scouting posts the nodes a Hello names and the gossip plane
    /// (which holds a sender of its own, in the registry) posts the nodes a list names, so one
    /// task dials both and the two cannot dial the same node twice.
    #[cfg(feature = "peer")]
    dials: (DialIntentSender, DialIntentReceiver),
    /// Whether the session gossips, as [`OpenStance::gossip`] says and its role allows.
    #[cfg(feature = "peer")]
    gossiping: bool,
    /// R3076 -- what an endpoint of `listen` that cannot be bound does to the open, and R3089 --
    /// how long and how often it is tried; see [`OpenStance::listen_phase`].
    #[cfg(feature = "peer")]
    listen_phase: ListenPhase,
    /// The transport the program supplies, which every dial and listen of the session goes over
    /// when it is there (see `AppSlot`).
    app: AppSlot,
}

/// The shutdown signal both roles race their drive against. See
/// [`SessionState::close`] for why the latch and the notify are both needed.
async fn shutdown_future(shutdown: Arc<Notify>, stop: Arc<AtomicBool>) {
    if stop.load(Ordering::SeqCst) {
        return;
    }
    shutdown.notified().await;
}

/// What a dial needs before its first attempt: the dialer, and each endpoint on its schedule.
struct DialSetup {
    scheduled: Vec<(String, RetryPolicy)>,
    dialer: Arc<Dialer>,
}

/// Build what the `connect` role dials with, or `None` when the open cannot go on and the caller
/// reports it.
///
/// R311y534 — the dial config is BUILT from the caller's TLS material rather than defaulted.
/// Everything that can fail it runs before the handshake, so a bad trust bundle reports an open
/// failure to the C caller.
///
/// R2948 — for EVERY connect endpoint, not only the first: zenoh-c dials the whole
/// `connect/endpoints` list, and each endpoint carries its own schedule, the global
/// `connect/retry` with its `#retry_period_*` tail on top (`endpoint_schedule`).
fn prepare_dial(
    ctx: &DriveContext,
    endpoints: &[String],
    links: &SessionLinks,
    phase: &DialPhase,
    whatami: WhatAmI,
) -> Option<DialSetup> {
    let mut dial_cfgs: Vec<(String, DialConfig)> = Vec::with_capacity(endpoints.len());
    for endpoint in endpoints {
        match links.dial_config(endpoint) {
            Ok(config) => dial_cfgs.push((endpoint.clone(), dial_over(config, &ctx.app))),
            Err(error) => {
                log_open_failure("dial configuration of a connect endpoint", &error);
                return None;
            }
        }
    }
    let scheduled: Vec<(String, RetryPolicy)> = endpoints
        .iter()
        .map(|e| (e.clone(), endpoint_schedule(phase.schedule, e)))
        .collect();
    // R311y820 — fallible the way the step above is: report the open failure to the C caller
    // rather than dial with a cookie key anybody could forge. Minted ONCE, before the phase: it
    // is not a connect failure, so it is not what `connect/retry` re-attempts.
    let params = match init_params(whatami, ctx.zid, ctx.link_conf) {
        Ok(params) => params,
        Err(error) => {
            log_open_failure("session parameters of the dial", &error);
            return None;
        }
    };
    let dialer = Arc::new(Dialer {
        dial_cfgs,
        open_timeout: phase.open_timeout,
        params,
        offer: ctx.offer,
        clock: ctx.clock,
        #[cfg(feature = "node-scouting")]
        tls: links.tls.session.clone(),
        #[cfg(feature = "node-scouting")]
        layer: links.layer.clone(),
        #[cfg(feature = "node-scouting")]
        keepalive: links.keepalive,
        auth: ctx.shared.node_auth().cloned(),
        #[cfg(feature = "routing-namespace")]
        namespace: ctx.shared.node_namespace().cloned(),
        // A peer's links are the ones that collide: a client dials one node, once.
        admission: if whatami == WhatAmI::Peer {
            ctx.shared.link_admission()
        } else {
            None
        },
        #[cfg(feature = "node-scouting")]
        app: ctx.app.clone(),
    });
    Some(DialSetup { scheduled, dialer })
}

/// A client with nothing to dial scouts for the first node it can open a session to; one with an
/// endpoint dials only that (R3070, upstream's `connect_first`).
#[cfg(feature = "node-scouting")]
fn client_scouting(
    scouting: Option<ScoutingPlan>,
    endpoints: &[String],
    zid: &[u8],
) -> Option<(ScoutingPlan, Vec<u8>)> {
    scouting
        .filter(ScoutingPlan::scouts)
        .filter(|_| endpoints.is_empty())
        .map(|plan| (plan, zid.to_vec()))
}

/// The `connect` role of a build that has no `peer` feature: the client's. The session is
/// opened to ONE endpoint of the list (or, with `scout`, to the first node found), held, and
/// dialled again when it is lost. There is no listener to bind, no responder, no walk over
/// several endpoints and no accept loop in such a build, and [`open_blocking`] has refused the
/// config that would have asked for them.
#[cfg(not(feature = "peer"))]
async fn drive_dial(
    endpoints: Vec<String>,
    whatami: WhatAmI,
    links: SessionLinks,
    phase: DialPhase,
    ctx: DriveContext,
) {
    let Some(DialSetup { scheduled, dialer }) =
        prepare_dial(&ctx, &endpoints, &links, &phase, whatami)
    else {
        let _ = ctx.tx.send(Err(OpenError::DriveFailed));
        return;
    };
    #[cfg(feature = "node-scouting")]
    let scouting = client_scouting(ctx.scouting, &endpoints, &ctx.zid);
    let DriveContext {
        shared,
        tx,
        shutdown,
        stop,
        gate,
        ..
    } = ctx;
    drive_client(
        endpoints,
        scheduled,
        #[cfg(feature = "node-scouting")]
        scouting,
        phase,
        dialer,
        shared,
        tx,
        shutdown,
        stop,
        gate,
    )
    .await;
}

/// The `connect` role: dial, run the outbound handshake, land the one peer in
/// the registry, then pump it until `z_close`. `tx` unblocks `z_open` once the
/// handshake has settled — pico's blocking client open — unless `phase` says
/// the open does not wait for its peer, in which case it unblocks first.
///
/// R3067 -- `listen` is the session's own listener, for a session that also
/// dials. A peer or router accepts on it beside its dials; a client binds it
/// and serves nothing on it (see where the client branch holds it), which is
/// what the real library does with one stated beside a `connect`.
#[cfg(feature = "peer")]
async fn drive_dial(
    endpoints: Vec<String>,
    listen: Vec<String>,
    whatami: WhatAmI,
    links: SessionLinks,
    phase: DialPhase,
    ctx: DriveContext,
) {
    let Some(DialSetup { scheduled, dialer }) =
        prepare_dial(&ctx, &endpoints, &links, &phase, whatami)
    else {
        let _ = ctx.tx.send(Err(OpenError::DriveFailed));
        return;
    };
    let DriveContext {
        zid,
        shared,
        tx,
        shutdown,
        stop,
        clock,
        link_conf,
        offer,
        gate,
        scouting,
        dials,
        gossiping,
        listen_phase,
        app,
    } = ctx;
    // R2950 — the two ROLES connect differently upstream, and each is built
    // here as upstream builds it. A client connects through
    // `connect_peers_single_link` and holds ONE session ("the client mode only
    // allows connecting to a single endpoint", `DEFAULT_CONFIG.json5`); a peer
    // or router through `connect_peers_multiply_links`, which connects to EVERY
    // endpoint it can, each with its own failure policy. See [`drive_peer`].
    //
    // R3067 -- the listener, when the session has one, is bound BEFORE the first
    // dial and for either role, as upstream's `start_client` and `start_peer`
    // both bind their listeners before they connect; a bind that fails fails
    // the open, because the caller asked for a listener.
    //
    // R3076 -- every endpoint the config states, in its order, under `listen/exit_on_failure`.
    // R3089 -- and under the budget and the retry of `listen/timeout_ms` and `listen/retry`.
    let BoundListeners { legs: listen, late } = match bind_listeners(
        &listen,
        listen_phase,
        &links,
        &app,
        zid,
        link_conf,
        offer,
        clock,
        whatami,
    )
    .await
    {
        Ok(bound) => bound,
        Err(cause) => {
            let _ = tx.send(Err(cause));
            return;
        }
    };
    // R3074 -- where gossip tells a neighbour this node can be dialled: the locators the
    // listeners ACTUALLY got, without the loopback ones, as upstream's `get_locators_noloopback`
    // lists them. Set before the first face can come up, so the first list a neighbour is sent
    // carries them. A node with no listener tells none, and is introduced to nobody as a node to
    // dial, though it dials what it is told of.
    let listeners: Vec<&BoundListener> = listen.iter().map(|leg| &leg.listening.listener).collect();
    // R3089 -- and the listeners that bind later add theirs to this list when they do.
    let bound_before = Advertised::of_all(&listeners).remote;
    shared.set_listen_locators(bound_before.clone());
    if gossiping {
        shared.set_gossip_locators(bound_before.clone());
    }
    let late = late.listening(bound_before, gossiping);
    // R3071 -- bound once its listener is, for either role: a client's bound-and-unserved
    // listener is advertised too (measured: a real client with a listener answers a Scout naming
    // it, and one with none answers with no locators at all). When it STARTS answering is the
    // role's: a peer or router's after its connect walk (R3125), a client's after it connects.
    let responder = match bound_responder(
        scouting.as_ref(),
        whatami,
        &zid,
        &listeners,
        late.locators(),
        &link_conf.policy,
    )
    .await
    {
        Ok(responder) => responder,
        Err(()) => {
            let _ = tx.send(Err(OpenError::DriveFailed));
            return;
        }
    };
    if whatami != WhatAmI::Client {
        // R3070 -- a peer or router that scouts also dials what it finds, beside the endpoints
        // it was told, as upstream's `start_peer` starts its scouting after its connects.
        let scouting = scouting.filter(ScoutingPlan::scouts);
        // R3074 -- and what it is told of, by a Hello or by a list, is dialled by one task.
        // A node that neither scouts nor gossips is told of nobody and needs none.
        let dials = (scouting.is_some() || gossiping).then_some(dials);
        // R3125 -- and findable only then. The responder is bound and held here, and started by
        // `drive_peer` once its connect walk has ended: upstream spawns it in `start_scout`, which
        // `start_peer` and `start_router` both run after `connect_peers`. Started at the bind, as
        // it was, a peer whose walk is one attempt that the open waits for answered a Scout in
        // the middle of that attempt.
        let router_hold = (whatami == WhatAmI::Router).then_some(phase.router_hold);
        drive_peer(
            endpoints,
            listen,
            late,
            scouting,
            zid.to_vec(),
            dials,
            responder,
            router_hold,
            phase,
            dialer,
            shared,
            tx,
            shutdown,
            stop,
            gate,
        )
        .await;
        return;
    }
    // A client's listener is BOUND and serves nobody. Measured on the real
    // library: a client stated with `listen` and `connect` opens, its port is
    // taken, and a peer that dials it reaches nothing and is reached by
    // nothing (the sample each side publishes never arrives at the other) -- the
    // client's routing owns exactly one face, the link it dialled
    // (`zenoh/src/net/routing/hat/client/mod.rs` @
    // `debug_assert_eq!(self.owned_faces(ctx.tables).count(), 1);`). So the
    // listener is held for the session's life and no accept loop runs on it.
    let _bound_and_unserved = listen;
    // R3070 -- a client with no endpoint of its own scouts for the first node it can open a
    // session to (upstream's `connect_first`); one with an endpoint dials only that.
    let scouting = client_scouting(scouting, &endpoints, &zid);
    // R3071 -- and a client that SEARCHES answers no Scout until it has connected, where one that
    // was told its endpoint answers from the start (see [`Responder`]).
    let (_findable, after_connecting) = if scouting.is_some() {
        (None, responder)
    } else {
        (responder.map(Responder::start), None)
    };
    // R3089 -- a listener of a client that is bound after the open is held as the others are.
    let listening_shared = shared.clone();
    tokio::select! {
        _ = drive_client(
            endpoints,
            scheduled,
            scouting,
            after_connecting,
            phase,
            dialer,
            shared,
            tx,
            shutdown,
            stop,
            gate,
        ) => {}
        _ = late.hold(listening_shared) => {}
    }
}

/// R3071 -- bind the responder that makes the session FINDABLE when its plan says it answers a
/// Scout: the group joined, ready to answer with the zid, the role and where the session's
/// listener is reached (nothing, for a session with none). `Ok(None)` for a session that does
/// not scout at all or does not answer.
///
/// Bound here and started by the caller, because a client that searches starts answering only
/// once it has connected (see [`Responder`]). The started responder is held by the role's drive
/// for the session's life and dropped with it. A bind that fails is an open failure, as the
/// listener's is: a session that was told to be findable is never silently not.
///
/// `policy` is the session's snapshot, which the responder's group socket is opened under.
#[cfg(feature = "peer")]
async fn bound_responder(
    plan: Option<&ScoutingPlan>,
    whatami: WhatAmI,
    zid: &[u8],
    listeners: &[&BoundListener],
    late: LateLocators,
    policy: &SessionPolicy,
) -> Result<Option<Responder>, ()> {
    let Some(plan) = plan else {
        return Ok(None);
    };
    bind_responder(
        plan,
        whatami,
        zid,
        Advertised::of_all(listeners),
        late,
        policy,
    )
    .await
    .map_err(|_| ())
}

/// A client with nothing to dial: scout the group and open a session to the first node that
/// answers and can be opened to, within the plan's timeout.
///
/// Upstream's `connect_first`: every Hello with a locator is tried (`connect`), the first node
/// that connects ends the search, and a search that outlives `scouting/timeout` fails the open.
/// The scouting stops when this returns, as upstream's does: a client does not autoconnect to a
/// second node.
///
/// `policy` is the session's snapshot, which the scouting sockets are opened under.
#[cfg(feature = "node-scouting")]
async fn connect_first(
    plan: &ScoutingPlan,
    zid: &[u8],
    dialer: &Dialer,
    policy: &SessionPolicy,
) -> Result<OpenedSession, ()> {
    // A bind that fails fails the open, as upstream's `connect_first` is reached only after its
    // multicast bind succeeded.
    let link = ScoutLink::bind(plan, policy).await.map_err(|_| ())?;
    let (intents_tx, mut intents) = tokio::sync::mpsc::unbounded_channel();
    let scouting = link.autoconnect(plan, zid, &intents_tx);
    tokio::pin!(scouting);
    // `scouting/timeout` of the session's clock, as the opens it makes are.
    use wz_runtime_core::TimeSource as _;
    let deadline = dialer
        .clock
        .sleep(wz_runtime_tokio::runtime_impl::whole_ms(plan.timeout));
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            Some(intent) = intents.recv() => {
                if let Some(session) = dial_scouted(dialer, &intent).await {
                    return Ok(session);
                }
            }
            _ = &mut scouting => return Err(()),
            _ = &mut deadline => return Err(()),
        }
    }
}

/// Open a session to the node `intent` names, through the first of its locators that opens to
/// that node, as upstream's `connect` walks them.
#[cfg(feature = "node-scouting")]
async fn dial_scouted(dialer: &Dialer, intent: &DialIntent) -> Option<OpenedSession> {
    for locator in &intent.locators {
        if let Ok(session) = dialer.open_scouted(locator, &intent.zid).await {
            return Some(session);
        }
    }
    None
}

/// A client's drive: connect to ONE endpoint of the list, hold the one session,
/// and re-dial it when it is lost.
///
/// R3067 -- the body `drive_dial` held inline; it moved here unchanged when the
/// dial gained a listener to bind before it.
#[allow(clippy::too_many_arguments)]
async fn drive_client(
    endpoints: Vec<String>,
    scheduled: Vec<(String, RetryPolicy)>,
    #[cfg(feature = "node-scouting")] scouting: Option<(ScoutingPlan, Vec<u8>)>,
    #[cfg(feature = "peer")] answer_after_connecting: Option<Responder>,
    phase: DialPhase,
    dialer: Arc<Dialer>,
    shared: Arc<SharedSession>,
    tx: OpenReport,
    shutdown: Arc<Notify>,
    stop: Arc<AtomicBool>,
    gate: Arc<ReadGate>,
) {
    // The one face is numbered by the connect row its link reached (`faces::link_slot_of_face`),
    // which a re-dial may change.
    let face_of = |endpoint: &str| {
        let row = endpoints.iter().position(|listed| listed == endpoint);
        DIAL_FACE_ID + row.unwrap_or(0) as u64
    };
    let attempt = |endpoint: &str, _attempt: u32| {
        let dialer = dialer.clone();
        let face = face_of(endpoint);
        let endpoint = endpoint.to_owned();
        async move { dialer.open(&endpoint).await.map(|opened| (face, opened)) }
    };
    // R2948 — the RE-DIAL list, each endpoint on the re-dial schedule with its
    // own `#` tail on top, run unbounded as upstream's `peers_connector_retry`
    // runs until the endpoint connects or the session is closed.
    let rescheduled: Vec<(String, RetryPolicy)> = match phase.redial {
        Some(redial) => endpoints
            .iter()
            .map(|e| (e.clone(), endpoint_schedule(redial, e)))
            .collect(),
        None => Vec::new(),
    };
    // R2948 — over the whole list, by `drive_connect_phase`: the endpoints in order, the
    // first one that retries retried alone until the budget is spent where the session's
    // `client-connect-holds-endpoint` holds, as zenoh's client connect does, and the
    // retrying ones raced on their own schedules otherwise. A client that did not connect fails
    // its open: upstream's client connect never reads `exit_on_failure`
    // (R2942 correcting R2936, which released a client too).
    //
    // R3070 -- with nothing configured to dial and scouting on, the first connection is a
    // scouted one instead (`connect_first`), and nothing is re-dialled behind it: `rescheduled`
    // is empty because `endpoints` is, so a lost link ends the session as it would on the real
    // library, which scouts for no second node.
    // A scouted link dials no row of the session's, which states none: it is the walk's first.
    #[cfg(feature = "node-scouting")]
    let scouted = match &scouting {
        Some((plan, zid)) => Some(
            connect_first(plan, zid, &dialer, shared.session_policy())
                .await
                .map(|opened| (DIAL_FACE_ID, opened))
                .map_err(|e| log_open_failure("scouted connect", &e)),
        ),
        None => None,
    };
    #[cfg(not(feature = "node-scouting"))]
    let scouted: Option<Result<(u64, OpenedSession), ()>> = None;
    // A scouted connect that finds nobody is no link this session was told of; the connect
    // phase names why its last attempt failed, a phase cut off before any answered being a link
    // that did not open.
    let first = match scouted {
        Some(first) => first.map_err(|()| OpenError::DriveFailed),
        None => drive_connect_phase_on(
            &dialer.clock,
            phase.policy.budget,
            &scheduled,
            shared.session_policy().client_connect_holds_endpoint(),
            &attempt,
        )
        .await
        .map_err(|e| {
            log_open_failure(&format!("connect to {endpoints:?}"), &e);
            e.last.unwrap_or(OpenError::LinkFailed)
        }),
    };
    let (mut face, mut session) = match first {
        Ok(opened) => opened,
        Err(cause) => {
            let _ = tx.send(Err(cause));
            return;
        }
    };
    // R3071 -- connected, so findable, as upstream's client spawns its responder after
    // `connect_first`. Held until the session ends.
    #[cfg(feature = "peer")]
    let _findable = answer_after_connecting.map(Responder::start);
    let mut released = false;

    loop {
        // A client's session has exactly one peer, so it occupies one face, the
        // one of the connect row its link reached; from here the C surface is
        // role-agnostic (it fans over whatever faces the registry holds). A
        // re-dialled session lands in the face of the row it reaches, and
        // `face_up` replays the declarations onto it.
        //
        // R311y557 — the LOCAL PLANE's drain is an arm of THIS select, not a
        // `tokio::spawn`. Both placements keep the C application thread out of
        // the C callbacks, which an ABI that drains its plane on the drive task
        // (zenoh-pico's) needs; only this one also keeps the plane's deliveries
        // from overlapping the face's, because a `select!` polls its arms on ONE
        // task while the per-session runtime has two worker threads a spawned
        // task could land on. (R3069: zenoh-c's plane drains on the calling
        // thread, and this arm drains only what a staging path left behind.)
        let abandoned = Arc::new(AtomicBool::new(false));
        tokio::select! {
            _ = drive_face_on(
                face,
                session,
                shared.clone(),
                shutdown_future(shutdown.clone(), stop.clone()),
                {
                    let abandoned = abandoned.clone();
                    let gate = gate.clone();
                    let tx = tx.clone();
                    move || {
                        if !released {
                            abandoned.store(gate.announce_open(&tx), Ordering::SeqCst);
                        }
                    }
                },
                gate.clone(),
            ) => {}
            _ = shared.drive_local_plane() => {}
        }
        if abandoned.load(Ordering::SeqCst) {
            return;
        }
        released = true;

        // R2948 — a session that ended for any reason but `z_close` has lost its
        // link, and zenoh re-dials the configured endpoints behind it. The latch is
        // what `z_close` sets before it notifies, so it tells the two apart.
        if stop.load(Ordering::SeqCst) || rescheduled.is_empty() {
            return;
        }
        // The redial races every endpoint, as zenoh's redial of a closed session stops at the
        // first that connects (`zenoh/src/net/runtime/orchestrator.rs` @
        // `.peers_connector_retry(peers, runtime.whatami() == WhatAmI::Client)`).
        let redialing = drive_connect_phase_on(
            &dialer.clock,
            PhaseBudget::UNBOUNDED,
            &rescheduled,
            false,
            &attempt,
        );
        (face, session) = tokio::select! {
            again = redialing => match again {
                Ok(again) => again,
                Err(_) => return,
            },
            _ = shared.drive_local_plane() => return,
            _ = shutdown_future(shutdown.clone(), stop.clone()) => return,
        };
    }
}

/// Drive ONE established face until its session ends or `closing` fires, then
/// take the face down and drain it. `on_up` runs once the face is registered,
/// which is where a client's open is released.
///
/// What ends a pumped face's wait from another thread: its link's waker, and the thread itself,
/// which a stop of the read task holds parked (`ReadGate::hold_while_stopped`).
#[cfg(unix)]
struct PumpWake {
    link: wz_runtime_tokio::face_pump::LinkWaker,
    /// The face's thread, set by the thread as it starts.
    thread: wz_platform::os::OnceLock<std::thread::Thread>,
}

#[cfg(unix)]
impl std::task::Wake for PumpWake {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.link.wake();
        if let Some(thread) = self.thread.get() {
            thread.unpark();
        }
    }
}

/// The intake of a face the drive loop drives ([`RecordIntake`]): the node's ingress, through the
/// face's handle, asked of each record the receive reads when the node states a policy. A face the
/// registry no longer holds has its records handed, to nobody.
struct HeldIntake<'a>(&'a Option<crate::faces::FaceHandle>);

impl RecordIntake for HeldIntake<'_> {
    fn judges(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(crate::faces::FaceHandle::judges)
    }

    fn admit(
        &mut self,
        facts: &wz_session_core::judged::JudgedFacts<'_>,
    ) -> wz_session_core::driver_loop::Admission {
        self.0
            .as_ref()
            .map_or(wz_session_core::driver_loop::Admission::Deliver, |held| {
                held.admit(facts)
            })
    }
}

/// The sink a pumped face's receive reports to: each event to the face's session
/// (`FaceHandle::dispatch`), and each record its walk reads, lent or owned, asked of the node's
/// ingress first (`FaceHandle::admit`) when the node states a policy (`FaceHandle::judges`). A
/// face the registry no longer holds is handed nothing.
#[cfg(unix)]
struct PumpedSink<'a> {
    held: Option<&'a crate::faces::FaceHandle>,
}

#[cfg(unix)]
impl wz_session_core::driver_loop::EventSink for PumpedSink<'_> {
    fn event(&mut self, event: IterationEvent<'_, '_>) {
        if let Some(held) = self.held {
            held.dispatch(event);
        }
    }

    fn judges(&self) -> bool {
        self.held.is_some_and(|held| held.judges())
    }

    fn admit(
        &mut self,
        facts: &wz_session_core::judged::JudgedFacts<'_>,
    ) -> wz_session_core::driver_loop::Admission {
        self.held
            .map_or(wz_session_core::driver_loop::Admission::Deliver, |held| {
                held.admit(facts)
            })
    }

    // Holds nothing past a unit: each unit is a take of its own.
    fn runs_on(&mut self) -> bool {
        false
    }

    fn takes_units(&mut self, _begun: bool) {}
}

/// What a pumped face's thread is given of its face beside its link and its machine
/// ([`pump_face`]).
#[cfg(unix)]
struct PumpedFace<'a> {
    face: u64,
    actions: &'a Arc<wz_runtime_tokio::session_glue::SessionLinkActions>,
    clock: TokioTime,
    /// The face's re-arm signal: a get's leg issued or ended moves the host's deadline.
    revised: Option<Arc<Notify>>,
    shared: &'a Arc<SharedSession>,
    gate: &'a Arc<ReadGate>,
}

/// Step the session of a face on a thread of its own over the link `handed` gave, as the
/// cooperative engine steps a link's session (`FacePump`): each event to the face's session
/// (`FaceHandle::dispatch`), the host's deadline its earliest pending get, the link's wait ended
/// by a request from outside the loop and by the face's re-arm signal, and the read gate held
/// before each step (`ReadGate::hold_while_stopped`), until the session ends or `closing`
/// resolves. The session's machine `engine` is handed back for the face's drain. A link that
/// cannot be made, or a thread that cannot start, steps nothing.
#[cfg(unix)]
async fn pump_face(
    at: PumpedFace<'_>,
    handed: wz_runtime_tokio::session_open::HandedLink,
    engine: wz_runtime_tokio::face_pump::FaceEngine,
    closing: Pin<&mut impl Future<Output = ()>>,
) -> wz_runtime_tokio::face_pump::FaceEngine {
    let Ok(mut link) = handed.into_face_link() else {
        return engine;
    };
    let wake = Arc::new(PumpWake {
        link: link.waker(),
        thread: wz_platform::os::OnceLock::new(),
    });
    let ring = Waker::from(Arc::clone(&wake));
    let stop = Arc::new(AtomicBool::new(false));
    // The machine goes to the thread through a slot, so that when no thread starts it is still
    // here to be drained.
    let slot = Arc::new(StdMutex::new(Some(engine)));
    let (done_tx, done_rx) = tokio::sync::oneshot::channel();
    let PumpedFace {
        face,
        actions,
        clock,
        revised,
        shared,
        gate,
    } = at;
    let started = FACE.builder().stack_size(DRIVE_THREAD_STACK_BYTES).spawn({
        let (slot, stop, ring, wake) = (slot.clone(), stop.clone(), ring.clone(), wake.clone());
        let (actions, shared, gate) = (actions.clone(), shared.clone(), gate.clone());
        move || {
            use wz_runtime_core::TimeSource as _;
            let _ = wake.thread.set(std::thread::current());
            let Some(engine) = slot.lock().ok().and_then(|mut slot| slot.take()) else {
                return;
            };
            let mut pump = wz_runtime_tokio::face_pump::FacePump::new(
                actions,
                engine,
                SessionTimeouts::from_build(),
            );
            pump.ring_with(ring.clone(), revised);
            // Held by this thread alone and let go of before the machine is handed back, so
            // the registry's entry is the session's last holder when the face goes down.
            let held = shared.face_handle(face);
            let mut on_event = PumpedSink {
                held: held.as_ref(),
            };
            let now = || clock.now_monotonic_ms();
            let mut registered = None;
            while !stop.load(Ordering::SeqCst) {
                gate.hold_while_stopped(&mut registered, &ring);
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let extra = held.as_ref().and_then(|held| held.next_reply_deadline_ms());
                if pump.step(&mut link, &now, extra, &mut on_event).is_some() {
                    break;
                }
            }
            gate.leave(registered);
            drop(held);
            let _ = done_tx.send(pump.into_engine());
        }
    });
    if started.is_err() {
        if let Some(engine) = slot.lock().ok().and_then(|mut slot| slot.take()) {
            return engine;
        }
        panic!("a face's thread that did not start took its session's machine");
    }
    let mut done_rx = done_rx;
    tokio::select! {
        done = &mut done_rx => {
            if let Ok(engine) = done {
                return engine;
            }
        }
        () = closing => {}
    }
    stop.store(true, Ordering::SeqCst);
    ring.wake_by_ref();
    match done_rx.await {
        Ok(engine) => engine,
        // The thread ended with no machine: the face's step panicked. The panic is raised again
        // here, where the task that drives the face reads it as that face's drive having failed.
        Err(_) => panic!("the thread of a pumped face ended without its session's machine"),
    }
}

/// R2950 — split out of the dial loop so a client's one face and a peer's
/// per-endpoint faces run the same body: the ordering arguments below are the
/// whole of its correctness, and a second copy would be a second place for
/// them to rot.
///
/// R3067 -- `false` when the registry did not admit the face because the node it
/// links to is already held by another: the link is closed and `on_up` has not
/// run. `true` when the face was held and has since ended.
async fn drive_face(
    face: u64,
    session: OpenedSession,
    shared: &Arc<SharedSession>,
    closing: impl std::future::Future<Output = ()>,
    on_up: impl FnOnce(),
    gate: &Arc<ReadGate>,
    #[cfg(unix)] pumped: Option<wz_runtime_tokio::session_open::HandedLink>,
) -> bool {
    // R2455 — an `OpenedSession` dismantles ONLY through `into_parts`, which is
    // what carries the writer handle out by name rather than letting it fall
    // out of a capture (`OpenedSession`'s `Drop` impl states the rule). This
    // task holds it for the whole drive below.
    let OpenedSessionParts {
        mut engine,
        actions,
        inbound,
        writer_handle,
        clock,
        ..
    } = session.into_parts();
    // R3067 -- a node this session already has a face to is not given a second
    // one ([`SharedSession::face_up`]). The link is closed the way every face's
    // is, through the drain, and `on_up` does not run: the open was not
    // released by a face that is not held.
    //
    // This is the form that waits (it is async) until the faces told of the new link have
    // processed the announcement, before the declarations are replayed over it.
    if !shared.face_up_after_links_told(face, &actions, true).await {
        OpenedSession {
            engine,
            actions,
            inbound,
            writer_handle,
            clock,
        }
        .drain_to_close()
        .await;
        return false;
    }
    on_up();
    // A session opened without its read task reads nothing until it is started
    // (see [`ReadGate`]). The open above is done and was announced; this is the
    // first frame the face would read, so this is where it waits. `closing` ends
    // the wait too: a peer whose open failed closes its faces through it, and a
    // face held here must not outlive that.
    let mut closing = std::pin::pin!(closing);
    let closed_while_held = tokio::select! {
        _ = gate.wait_running() => false,
        _ = closing.as_mut() => true,
    };

    let mut driver = inbound;
    let timeouts = SessionTimeouts::from_build();
    // `face_up` above registered the face, so its re-arm signal exists.
    let revised = shared.deadline_revised(face);

    // The local plane is NOT an arm here: a session holds one plane however
    // many faces it has, so the caller drives it once (R311y557's reason,
    // stated at the call sites).
    //
    // Skipped when the session closed while the face was held above: a face that
    // was told to go must not read one frame on its way out.
    // A face whose read was handed to its own thread is stepped there; any other is driven here.
    #[cfg(unix)]
    let handed = pumped;
    #[cfg(not(unix))]
    let handed: Option<core::convert::Infallible> = None;
    if !closed_while_held {
        match handed {
            #[cfg(unix)]
            Some(handed) => {
                let at = PumpedFace {
                    face,
                    actions: &actions,
                    clock,
                    revised: revised.clone(),
                    shared,
                    gate,
                };
                engine = pump_face(at, handed, engine, closing.as_mut()).await;
            }
            #[cfg(not(unix))]
            Some(never) => match never {},
            None => {
                // The face as its drive holds it: each event and each wake reaches the face's session
                // with no lookup in the registry (`FaceHandle`). Held in this block alone, so it is let
                // go before `face_down` below and the registry's entry stays the session's last holder.
                let held = shared.face_handle(face);
                // The `IterationEvent<'_, '_>` annotation is load-bearing: `drive_session_until_terminal`
                // needs a HIGHER-RANKED `FnMut(IterationEvent<'_, '_>)`, and without it inference
                // pins the closure to one specific lifetime ("implementation of `FnMut` is not
                // general enough").
                let dispatch = |event: IterationEvent<'_, '_>| {
                    if let Some(held) = &held {
                        held.dispatch(event);
                    }
                };
                // R311y296 — the dial role does NOT go through `accept_loop`, so the
                // `FaceForwarder::next_extra_deadline_ms` hook that arms the accepted
                // faces' wakes cannot reach it; this closure is the dial role's equivalent,
                // passed straight to the drive. Both roles therefore sweep expired `z_get`s
                // on their own drive thread at the deadline rather than on the ~3333 ms
                // keepalive cadence — a `connect` session is the ordinary pico get client
                // (a `z_get` to a router), so leaving this path on the plain drive would
                // have made the sweep late exactly where it matters most.
                let next_deadline = || held.as_ref().and_then(|held| held.next_reply_deadline_ms());
                // Through the runtime's one type-erased loop ([`drive_session_dyn_send`]), which the
                // node's accepted faces are driven by too: the loop is compiled once for every face of
                // the library, whichever role and whichever close the face was made with.
                //
                // R2702/R2703 — no session-owned stages: the C API drives a session whose §5.16 policy
                // and whose subscriptions, if any, belong to the embedding application, and this loop
                // does not own one.
                let mut hooks = DriveClosures {
                    on_event: dispatch,
                    next_extra_deadline: next_deadline,
                    // The node's traffic policy, asked of each record the receive reads before it is
                    // handed: the dial role does not go through `accept_loop` either, so
                    // `FaceForwarder::admit_record` cannot reach it and this is its equivalent.
                    intake: HeldIntake(&held),
                    after_dispatch: || None::<SendHostStage<'_>>,
                };
                tokio::select! {
                    _ = drive_session_dyn_send(
                        &mut driver,
                        &actions,
                        &mut engine,
                        None,
                        &clock,
                        &timeouts,
                        revised.as_deref(),
                        &mut hooks,
                    ) => {}
                    _ = closing.as_mut() => {}
                }
            }
        }
    }

    // `face_down` FIRST, and the ordering is load-bearing for LATENCY, not for
    // delivery — a distinction established by damaging it rather than by
    // reasoning about it. The registry's `FaceEntry` holds this session's
    // `TokioSession`, hence a clone of the `Arc<SessionLinkActions>` that owns
    // the outbound sender, and the drain below ends when that channel closes.
    // Move this line after the drain and every byte still arrives (the writer
    // drains the channel during the window either way; only its EXIT is missed),
    // so the delivery gate stays green — while every `z_close` silently pays the
    // full `WRITER_DRAIN_MS`: measured 51.5 ms against 0.1-0.5 ms.
    // `an_idle_z_close_does_not_burn_the_whole_drain_window` is what holds it.
    shared.face_down(face);
    // R311y486 — DRAIN, do not detach. `drop(writer_handle)` only detaches the
    // task, and `open_blocking`'s driver thread drops its per-session runtime on
    // the very next line, which aborts that task wherever it stands: with an
    // unbounded outbound channel and a peer that has stopped reading, "wherever
    // it stands" routinely means blocked mid-write with encoded frames still
    // queued, and every one of them is discarded after `z_put` already returned
    // `Z_OK`.
    //
    // The pico contract this restores is NOT that its `z_close` flushes — read
    // `_z_session_close` (`vendor/zenoh-pico/src/session/utils.c:167`) and it
    // stops the runtime and frees the resource / subscription / queryable /
    // pending-query registries; it moves no outbound byte. It does not have to:
    // pico's `z_put` writes on the CALLING thread all the way down
    // (`_z_write` -> `_z_send_n_msg` -> `_z_transport_tx_send_n_msg`,
    // `vendor/zenoh-pico/src/net/primitives.c:170`,
    // `vendor/zenoh-pico/src/transport/common/tx.c:487`), so when it returns the
    // bytes are already the kernel's and there is no queue left to lose. This
    // crate's `z_put` hands off to an async writer task instead — a queue pico
    // does not have, and therefore a teardown obligation pico does not have.
    // Draining it is what makes the two `z_put`s mean the same thing to a C
    // caller.
    //
    // Reconstructing the struct to reach `drain_to_close` is deliberate: the
    // drop order (engine before actions before the bounded await) is the whole
    // correctness argument, and R311y484 recorded it as the thing to COPY. A
    // hand-inlined copy here would be a second place for that order to rot, so
    // the dial role runs the library's own primitive — the same one
    // `accept_loop` drains every accepted face through, which is why the LISTEN
    // role never had this defect.
    OpenedSession {
        engine,
        actions,
        inbound: driver,
        writer_handle,
        clock,
    }
    .drain_to_close()
    .await;
    true
}

/// The PEER connect: upstream's `connect_peers_multiply_links`
/// (`zenoh/src/net/runtime/orchestrator.rs` @
/// `async fn connect_peers_multiply_links(&self, peers: &[EndPoints]) -> ZResult<()> {`),
/// with each connected endpoint as a face of its own.
///
/// R2950. Every endpoint is walked in order and forks on ITS arm — the global
/// `connect/timeout_ms` and `connect/exit_on_failure` with its `#` tail on top
/// ([`endpoint_policy`], [`endpoint_schedule`]):
///
/// - one attempt, and a failure either fails the open or is stepped over;
/// - retried until it connects, holding the open up;
/// - retried in the background, the open not waiting past the start window.
///
/// `connect/timeout_ms` bounds that whole walk, as upstream's outer timeout
/// does, and a walk that runs out of it fails the open. The background
/// endpoints are then waited for up to `start_window` (`scouting/delay` under
/// `open/return_conditions/connect_scouted`) before the open returns.
///
/// Each connected endpoint gets its OWN face, drive, drain and re-dial — the
/// face ids are `DIAL_FACE_ID + i`, which cannot meet the accept loop's ids
/// (see [`DIAL_FACE_ID`]). The faces run on a `LocalSet`, because a session's
/// drive futures are not `Send`, and on this task, so none of them can outlive
/// the session's runtime.
///
/// R3067 -- `listen` is the session's own listener, when it has one: a peer
/// that is both a listener and a dialler, which zenoh starts when a config
/// states `listen` and `connect` together. Upstream binds the listeners first
/// and connects after, and so does this: the accept loop is a local task beside
/// the dial faces, running from before the first dial, so a peer that dials
/// this one while it is still walking its own connect list is accepted.
///
/// R3070 -- `scouting` is the plan of a peer that also looks for others on the multicast group:
/// scouting starts after the connects, as upstream's `start_peer` runs `start_scout` after
/// `connect_peers`, a group that cannot be joined fails the open, and the open's start window
/// waits for the first scouted connection as well as for the endpoints it was told.
///
/// R3074 -- `dials` is the channel the nodes this peer is told of are posted on, and `zid` is
/// its own wire zid, which a node told of must not be. It is `Some` for a peer that scouts or
/// gossips, and one connector reads it for both, so a node scouting and gossip both name is
/// dialled once.
///
/// R3125 -- `responder` is the answer to a Scout, bound and not yet started: it starts here, once
/// the walk has ended and has not failed, where upstream's `start_scout` spawns it. `router_hold`
/// is `Some` for a router, whose open is held for `scouting/delay` in full after that, where a
/// peer's ends as soon as its start conditions are met.
#[cfg(feature = "peer")]
#[allow(clippy::too_many_arguments)]
async fn drive_peer(
    endpoints: Vec<String>,
    listen: Vec<ListenLeg>,
    late: LateBinds,
    scouting: Option<ScoutingPlan>,
    zid: Vec<u8>,
    dials: Option<(DialIntentSender, DialIntentReceiver)>,
    responder: Option<Responder>,
    router_hold: Option<std::time::Duration>,
    phase: DialPhase,
    dialer: Arc<Dialer>,
    shared: Arc<SharedSession>,
    tx: OpenReport,
    shutdown: Arc<Notify>,
    stop: Arc<AtomicBool>,
    gate: Arc<ReadGate>,
) {
    // The session's snapshot, which the scouting sockets are opened under.
    let session_policy = *shared.session_policy();
    let (closing_tx, closing_rx) = tokio::sync::watch::channel(false);
    let window = Arc::new(StartWindow::default());
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let mut faces: Vec<tokio::task::JoinHandle<()>> = Vec::new();
            for leg in listen {
                faces.push(spawn_accept_leg(leg, &shared, &gate, closing_rx.clone()));
            }
            // R3089 -- and the listeners whose bind goes on in the background, each served from
            // the moment it binds.
            faces.extend(late.spawn(&shared, &gate, &closing_rx));
            // The walk's budget, on the session's clock as every wait of the open is.
            use wz_runtime_core::TimeSource as _;
            let clock = dialer.clock;
            let deadline = phase.policy.budget.deadline().map(|d| {
                clock
                    .now_monotonic_ms()
                    .saturating_add(wz_runtime_tokio::runtime_impl::whole_ms(d))
            });
            let mut failed = false;
            // Why the walk failed, for the open's report: a link that did not open unless an
            // attempt named its own cause.
            let mut cause = OpenError::LinkFailed;
            let mut registered_faces: Vec<tokio::sync::oneshot::Receiver<()>> = Vec::new();
            for (i, endpoint) in endpoints.iter().enumerate() {
                let policy = endpoint_policy(phase.policy, endpoint);
                let schedule = endpoint_schedule(phase.schedule, endpoint);
                let arm = policy.arm(schedule);
                let leg = FaceLeg {
                    face: DIAL_FACE_ID + i as u64,
                    endpoint: endpoint.clone(),
                    redial: phase.redial.map(|r| endpoint_schedule(r, endpoint)),
                    dialer: dialer.clone(),
                    shared: shared.clone(),
                    closing: closing_rx.clone(),
                    window: window.clone(),
                    gate: gate.clone(),
                };
                match arm {
                    PhaseArm::OnceThenFail | PhaseArm::OnceThenSkip => {
                        match within(&clock, deadline, dialer.open_or_held(endpoint)).await {
                            // The walk's budget ran out: upstream's outer
                            // timeout fails the whole connect.
                            None => {
                                failed = true;
                                break;
                            }
                            Some(Ok(Some(session))) => {
                                let (owed, registered) = FaceOwed::awaited_by_the_walk();
                                registered_faces.push(registered);
                                faces.push(spawn_leg(&gate, leg.run(Some(session), None, owed)))
                            }
                            // The node refused the link: it holds, or prefers, another to the
                            // node this endpoint reached, so the connect is met by that link,
                            // which is a face of its own when its handshake ends.
                            Some(Ok(None)) => {}
                            Some(Err(why)) if arm.ends_startup() => {
                                cause = why;
                                failed = true;
                                break;
                            }
                            Some(Err(_)) => {}
                        }
                    }
                    PhaseArm::RetryThenFail => {
                        let retried = drive_phase_on(
                            &clock,
                            PhasePolicy {
                                budget: PhaseBudget::UNBOUNDED,
                                ..policy
                            },
                            schedule,
                            |_| dialer.open_or_held(endpoint),
                        );
                        match within(&clock, deadline, retried).await {
                            Some(Ok(Some(session))) => {
                                let (owed, registered) = FaceOwed::awaited_by_the_walk();
                                registered_faces.push(registered);
                                faces.push(spawn_leg(&gate, leg.run(Some(session), None, owed)))
                            }
                            // A link the node refused is met by the one it holds (see above).
                            Some(Ok(None)) => {}
                            // Unbounded, so only the walk's budget ends it.
                            _ => {
                                failed = true;
                                break;
                            }
                        }
                    }
                    PhaseArm::RetryInBackground => {
                        window.expect_one();
                        faces.push(spawn_leg(
                            &gate,
                            leg.run(None, Some(schedule), FaceOwed::none()),
                        ));
                    }
                }
            }
            // Every endpoint the walk connected is a face in the registry before the open
            // is released, so a caller's first call after `z_open` fans over it (see
            // [`FaceOwed`]). The faces' tasks run while this waits: they are spawned on
            // this task's own `LocalSet`.
            if !failed {
                for registered in registered_faces {
                    let _ = registered.await;
                }
            }
            // R3125 -- findable from here: the walk is over. A walk that failed leaves the
            // responder unstarted, as upstream's `connect_peers` returns its error before
            // `start_scout` runs. Held to the end of this block, which is the session's life.
            let _findable = if failed {
                None
            } else {
                responder.map(Responder::start)
            };
            if !failed {
                // The group is joined before anything is started, so a group that cannot be
                // joined fails the open with no task of this half running.
                let mut scout = None;
                if let Some(plan) = scouting {
                    match ScoutLink::bind(&plan, &session_policy).await {
                        Ok(link) => scout = Some((plan, link)),
                        Err(_) => {
                            cause = OpenError::DriveFailed;
                            failed = true;
                        }
                    }
                }
                if let (false, Some((intents_tx, intents))) = (failed, dials) {
                    // The open waits for a scouted connection only when it was told
                    // nothing to connect to: with endpoints, the window is theirs.
                    // Measured: a peer whose live endpoint connected opens in 10 ms on
                    // the real library whether or not it scouts, and one with none
                    // waits out `scouting/delay` for the first node it finds. A node that
                    // does not scout has no such window: what gossip tells it of is dialled
                    // when it is told, and the open does not wait for it.
                    let waits_for_scouted = scout.is_some() && endpoints.is_empty();
                    if waits_for_scouted {
                        window.expect_one();
                    }
                    if let Some((plan, link)) = scout {
                        let mut scout_closing = closing_rx.clone();
                        let scout_zid = zid.clone();
                        faces.push(tokio::task::spawn_local(CallerSpan::current().carry(
                            async move {
                                tokio::select! {
                                    _ = link.autoconnect(&plan, &scout_zid, &intents_tx) => {}
                                    _ = scout_closing.wait_for(|c| *c) => {}
                                }
                            },
                        )));
                    }
                    let connector = scouted_connector(ScoutedPeers {
                        configured: endpoints.clone(),
                        intents,
                        own_zid: zid,
                        // Past every connect row's face, so a scouted peer's names no slot.
                        first_face: DIAL_FACE_ID
                            + endpoints
                                .len()
                                .max(wz_session_core::caps::MAX_STATIC_CONNECT)
                                as u64,
                        dialer: dialer.clone(),
                        shared: shared.clone(),
                        gate: gate.clone(),
                        window: window.clone(),
                        releases_window: waits_for_scouted,
                        closing: closing_rx.clone(),
                    });
                    faces.push(tokio::task::spawn_local(
                        CallerSpan::current().carry(connector),
                    ));
                }
            }
            if failed {
                let _ = closing_tx.send(true);
                for face in faces {
                    let _ = face.await;
                }
                let _ = tx.send(Err(cause));
                return;
            }
            match router_hold {
                // R3125 -- a router sleeps `scouting/delay` out, whatever its connects did and
                // whether or not it scouts, as upstream's `start_router` ends.
                Some(hold) => {
                    clock
                        .sleep(wz_runtime_tokio::runtime_impl::whole_ms(hold))
                        .await
                }
                // The start window: the background endpoints, up to the window.
                None => {
                    if let Some(span) = phase.start_window {
                        window.wait(&clock, span).await;
                    }
                }
            }
            if gate.announce_open(&tx) {
                let _ = closing_tx.send(true);
                for face in faces {
                    let _ = face.await;
                }
                return;
            }
            // R311y557 — the local plane on THIS task, beside the faces' tasks
            // on the same `LocalSet`: one thread, so its deliveries cannot
            // overlap a face's.
            tokio::select! {
                _ = shared.drive_local_plane() => {}
                _ = shutdown_future(shutdown.clone(), stop.clone()) => {}
            }
            let _ = closing_tx.send(true);
            for face in faces {
                let _ = face.await;
            }
        })
        .await;
}

/// The locator an endpoint names: the endpoint without its `#` configuration tail, as upstream's
/// `EndPoint::to_locator` drops it (`commons/zenoh-protocol/src/core/endpoint.rs` @
/// `pub const CONFIG_SEPARATOR: char = '#';`). The `?` metadata stays, so two endpoints that
/// differ in it are two locators.
#[cfg(feature = "peer")]
fn endpoint_locator(endpoint: &str) -> &str {
    endpoint
        .split_once('#')
        .map_or(endpoint, |(locator, _)| locator)
}

/// The locators of a scouted node that scouting may dial: those that are not one of the endpoints
/// the config STATES to connect to. Upstream filters its scouted locators against the configured
/// `connect/endpoints` and ignores the node when none is left ("Already connecting to locators of
/// {zid} (connect configuration). Ignore.", `zenoh/src/net/runtime/orchestrator.rs` @
/// `.filter(|l| !configured_locators.contains(l))`), because those endpoints have a schedule of
/// their own that is already connecting to that node.
///
/// MEASURED on this tree before it had the filter: a peer that stated `connect` to a real peer
/// and scouted dialled the same node twice, the real peer admits one link per node and refused
/// the second, and when the refused one was the stated endpoint (3 runs in 30, the scouted dial
/// having answered first) the endpoint went back to its retry schedule and the open ran out
/// `scouting/delay`, 513 ms against 25. Compared as strings, as upstream compares `Locator`s, so
/// a name and the address it resolves to are two locators there and here.
#[cfg(feature = "peer")]
fn scouted_locators_to_dial(configured: &[String], scouted: &[String]) -> Vec<String> {
    scouted
        .iter()
        .filter(|locator| {
            !configured
                .iter()
                .any(|endpoint| endpoint_locator(endpoint) == locator.as_str())
        })
        .cloned()
        .collect()
}

/// The zids of the scouted nodes being dialled right now, shared by the connector and its legs.
#[cfg(feature = "peer")]
type DialingSet = Arc<StdMutex<std::collections::BTreeSet<Vec<u8>>>>;

/// The set under its lock. A holder that panicked left a set that is still a set, so a poisoned
/// lock is read through.
#[cfg(feature = "peer")]
fn dialing_zids(
    set: &DialingSet,
) -> std::sync::MutexGuard<'_, std::collections::BTreeSet<Vec<u8>>> {
    set.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What the task that dials the nodes a peer's scouting finds is given.
#[cfg(feature = "peer")]
struct ScoutedPeers {
    /// The endpoints the config states to connect to: scouting does not dial their locators.
    configured: Vec<String>,
    intents: tokio::sync::mpsc::UnboundedReceiver<DialIntent>,
    /// This node's own wire zid: its own Scout can come back through the group.
    own_zid: Vec<u8>,
    /// The first face id of the nodes found, after the ones the configured endpoints use.
    first_face: u64,
    dialer: Arc<Dialer>,
    shared: Arc<SharedSession>,
    gate: Arc<ReadGate>,
    window: Arc<StartWindow>,
    /// Whether the open is waiting on this connector: the first node it connects to releases
    /// `window`. `false` when the session has endpoints of its own, whose window it is.
    releases_window: bool,
    closing: tokio::sync::watch::Receiver<bool>,
}

/// Dial each node the session's scouting admits, on a face of its own, until the session closes.
///
/// R3070 -- upstream's `connect_peer`, which `autoconnect_all` calls for every Hello of every
/// window: a node this session already holds a face to, or is already dialling, is not dialled
/// again, and one whose face was lost is dialled the next time it answers. That is the whole of
/// the recovery for a scouted link, so a face that ends is not re-dialled here.
#[cfg(feature = "peer")]
async fn scouted_connector(peers: ScoutedPeers) {
    let ScoutedPeers {
        configured,
        mut intents,
        own_zid,
        first_face,
        dialer,
        shared,
        gate,
        window,
        releases_window,
        mut closing,
    } = peers;
    // Shared by the legs, which are tasks of their own on the runtime's workers.
    let dialing: DialingSet = Arc::default();
    // Already "announced" when the open is not waiting: `one_connected` lowers a count that
    // `expect_one` raised, and lowering one nobody raised would wrap it.
    let announced = Arc::new(AtomicBool::new(!releases_window));
    let mut next_face = first_face;
    let mut legs: Vec<tokio::task::JoinHandle<()>> = Vec::new();
    // Each leg waits on its own copy of the signal; the loop's own is borrowed by the wait below.
    let leg_closing = closing.clone();
    loop {
        tokio::select! {
            intent = intents.recv() => {
                let Some(mut intent) = intent else { break };
                if wz_runtime_tokio::zid_hex::same_zid(&intent.zid, &own_zid)
                    || shared.holds_peer(&intent.zid)
                    || dialing_zids(&dialing).contains(&intent.zid)
                {
                    continue;
                }
                // A node the config states an endpoint of is the endpoint's to connect to.
                intent.locators = scouted_locators_to_dial(&configured, &intent.locators);
                if intent.locators.is_empty() {
                    continue;
                }
                dialing_zids(&dialing).insert(intent.zid.clone());
                let face = next_face;
                next_face += 1;
                legs.retain(|leg| !leg.is_finished());
                legs.push(spawn_leg(&gate, scouted_leg(
                    face,
                    intent,
                    dialer.clone(),
                    shared.clone(),
                    gate.clone(),
                    window.clone(),
                    leg_closing.clone(),
                    dialing.clone(),
                    announced.clone(),
                )));
            }
            _ = closing.wait_for(|c| *c) => break,
        }
    }
    for leg in legs {
        let _ = leg.await;
    }
}

/// One scouted node's face: dial it, then drive the face until the session closes or the link
/// ends. The first scouted connection of the session releases the open's start window.
#[cfg(feature = "peer")]
#[allow(clippy::too_many_arguments)]
async fn scouted_leg(
    face: u64,
    intent: DialIntent,
    dialer: Arc<Dialer>,
    shared: Arc<SharedSession>,
    gate: Arc<ReadGate>,
    window: Arc<StartWindow>,
    mut closing: tokio::sync::watch::Receiver<bool>,
    dialing: DialingSet,
    announced: Arc<AtomicBool>,
) {
    let mut ended = closing.clone();
    let opened = tokio::select! {
        opened = dial_scouted(&dialer, &intent) => opened,
        _ = ended.wait_for(|c| *c) => None,
    };
    dialing_zids(&dialing).remove(&intent.zid);
    let Some(session) = opened else {
        return;
    };
    // The first scouted connection releases the window, once its face is registered.
    let mut owed = FaceOwed::none();
    if !announced.swap(true, Ordering::SeqCst) {
        owed.window = Some(window);
    }
    let owed = Arc::new(StdMutex::new(owed));
    drive_face_on(
        face,
        session,
        shared,
        async move {
            let _ = closing.wait_for(|c| *c).await;
        },
        {
            let owed = owed.clone();
            move || pay(&owed)
        },
        gate,
    )
    .await;
    pay(&owed);
}

/// Pay what a leg owes the open, from wherever its face runs. Idempotent, as [`FaceOwed::pay`].
#[cfg(feature = "peer")]
fn pay(owed: &StdMutex<FaceOwed>) {
    if let Ok(mut owed) = owed.lock() {
        owed.pay();
    }
}

/// `fut`, bounded by `deadline` when there is one: a time of `clock`, in its milliseconds.
#[cfg(feature = "peer")]
async fn within<T>(
    clock: &TokioTime,
    deadline: Option<u64>,
    fut: impl std::future::Future<Output = T>,
) -> Option<T> {
    use wz_runtime_core::TimeSource as _;
    match deadline {
        Some(at) => wz_runtime_tokio::runtime_impl::timeout_on(
            clock,
            at.saturating_sub(clock.now_monotonic_ms()),
            fut,
        )
        .await
        .ok(),
        None => Some(fut.await),
    }
}

/// The background endpoints a peer's open waits for, and the wake that tells
/// it one connected — upstream's `start_conditions`.
#[cfg(feature = "peer")]
#[derive(Default)]
struct StartWindow {
    pending: std::sync::atomic::AtomicUsize,
    connected: Notify,
}

#[cfg(feature = "peer")]
impl StartWindow {
    fn expect_one(&self) {
        self.pending.fetch_add(1, Ordering::SeqCst);
    }

    fn one_connected(&self) {
        self.pending.fetch_sub(1, Ordering::SeqCst);
        self.connected.notify_one();
    }

    /// Until every expected endpoint connected, or `span` of `clock` passed.
    async fn wait(&self, clock: &TokioTime, span: std::time::Duration) {
        use wz_runtime_core::TimeSource as _;
        let until = clock
            .now_monotonic_ms()
            .saturating_add(wz_runtime_tokio::runtime_impl::whole_ms(span));
        while self.pending.load(Ordering::SeqCst) > 0 {
            let left = until.saturating_sub(clock.now_monotonic_ms());
            if wz_runtime_tokio::runtime_impl::timeout_on(clock, left, self.connected.notified())
                .await
                .is_err()
            {
                return;
            }
        }
    }
}

/// What an open is owed by one face, paid at the one moment the face can be used: when it
/// is in the session's registry.
///
/// A connected link is not yet a face. [`drive_face`] registers it ([`SharedSession::face_up`])
/// a task later, and every C call that fans over the registry (`z_get`, a put, a declare)
/// reads it from the calling thread the instant the open returns. An open released at "the
/// link connected" therefore let a caller's first `z_get` find no face: it completed at once
/// with no query on the wire, and the peer's queryable waited for ever. MEASURED on the pico
/// ABI, roughly one hang in a hundred runs of a two-session get with sixteen running at
/// once, the registry holding zero faces when the get fanned out. Zenoh-pico adds its peer
/// inside `z_open`, so that call returns with the peer in place.
///
/// Paid by [`drive_face`]'s `on_up`, which runs after the registration, and on drop, which
/// covers a face the registry refused (a node already held) and a leg that ended before
/// connecting: neither may keep the open waiting. Paying is idempotent.
#[cfg(feature = "peer")]
struct FaceOwed {
    /// The in-walk dial's signal: the walk waits for it before it releases the open.
    registered: Option<tokio::sync::oneshot::Sender<()>>,
    /// The start window a background or scouted endpoint is counted in.
    window: Option<Arc<StartWindow>>,
}

#[cfg(feature = "peer")]
impl FaceOwed {
    fn none() -> Self {
        Self {
            registered: None,
            window: None,
        }
    }

    /// A debt the open's walk waits on, and the receiver it waits with.
    fn awaited_by_the_walk() -> (Self, tokio::sync::oneshot::Receiver<()>) {
        let (registered, paid) = tokio::sync::oneshot::channel();
        (
            Self {
                registered: Some(registered),
                window: None,
            },
            paid,
        )
    }

    fn pay(&mut self) {
        if let Some(registered) = self.registered.take() {
            let _ = registered.send(());
        }
        if let Some(window) = self.window.take() {
            window.one_connected();
        }
    }
}

#[cfg(feature = "peer")]
impl Drop for FaceOwed {
    fn drop(&mut self) {
        self.pay();
    }
}

/// One peer endpoint's face for the session's life: connect, drive, drain,
/// re-dial.
#[cfg(feature = "peer")]
struct FaceLeg {
    face: u64,
    endpoint: String,
    /// The re-dial schedule after a lost link, `None` for none.
    redial: Option<RetryPolicy>,
    dialer: Arc<Dialer>,
    shared: Arc<SharedSession>,
    closing: tokio::sync::watch::Receiver<bool>,
    window: Arc<StartWindow>,
    gate: Arc<ReadGate>,
}

#[cfg(feature = "peer")]
impl FaceLeg {
    /// Drive this endpoint's face from `first` (already connected) or by
    /// connecting on `schedule` (a background endpoint), until the session
    /// closes. A background endpoint's first connect is what the start window
    /// waits on.
    ///
    /// `owed` is what the open is owed once this leg's FIRST face is registered; a background
    /// endpoint's is the start window, an in-walk dial's is the walk's own wait.
    async fn run(
        self,
        first: Option<OpenedSession>,
        schedule: Option<RetryPolicy>,
        mut owed: FaceOwed,
    ) {
        let mut session = first;
        let mut connecting = schedule;
        if session.is_none() {
            owed.window = Some(self.window.clone());
        }
        loop {
            let opened = match session.take() {
                Some(opened) => opened,
                None => {
                    let Some(schedule) = connecting.take() else {
                        return;
                    };
                    let mut closing = self.closing.clone();
                    let dialed = drive_phase_on(
                        &self.dialer.clock,
                        PhasePolicy {
                            budget: PhaseBudget::UNBOUNDED,
                            exit_on_failure: false,
                        },
                        schedule,
                        |_| self.dialer.open(&self.endpoint),
                    );
                    tokio::select! {
                        dialed = dialed => match dialed {
                            Ok(opened) => opened,
                            Err(_) => return,
                        },
                        _ = closing.wait_for(|c| *c) => return,
                    }
                }
            };
            let mut closing = self.closing.clone();
            // `owed` is shared with the face, which may run on a thread of its own.
            let shared_owed = Arc::new(StdMutex::new(std::mem::replace(
                &mut owed,
                FaceOwed::none(),
            )));
            drive_face_on(
                self.face,
                opened,
                self.shared.clone(),
                async move {
                    let _ = closing.wait_for(|c| *c).await;
                },
                // After the registration, which is what the open is owed (see
                // [`FaceOwed`]); a face the registry refused never gets here, and is
                // paid below.
                {
                    let shared_owed = shared_owed.clone();
                    move || pay(&shared_owed)
                },
                self.gate.clone(),
            )
            .await;
            pay(&shared_owed);
            // R2948's rule, per face: a face that ended for any reason but
            // `z_close` has lost its link, and upstream re-dials that endpoint
            // (`closed_link` -> `peer_connector_retry`).
            if *self.closing.borrow() {
                return;
            }
            connecting = self.redial;
        }
    }
}

/// The TLS material a C-ABI `z_open` carries, already RESOLVED to PEM bytes: the port's value,
/// because the cooperative engine takes the same one. Re-exported here at the path this crate has
/// always had.
pub use wz_platform::tls_material::{CapiTlsConfig, SessionTls, TlsRole};

/// The mTLS client-auth pair of `tls`, in the type the tokio runtime's dial takes: `Some` only
/// when BOTH halves are present ([`CapiTlsConfig::client_auth_pair`]).
#[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
fn client_auth(tls: &CapiTlsConfig) -> Option<wz_runtime_tokio::tls_config::ClientAuthPem<'_>> {
    tls.client_auth_pair()
        .map(|(cert, key)| wz_runtime_tokio::tls_config::ClientAuthPem {
            cert_chain_pem: cert,
            private_key_pem: key,
        })
}

/// The HOST of a `<scheme>/<host>:<port>` locator, for use as the TLS SNI /
/// verified name.
///
/// rustls takes the name as an explicit value rather than deriving it from the
/// socket address, so a dial has to say which name it is talking to. pico
/// derives the same thing from its own locator (`_z_endpoint_t`'s address), so
/// taking it from the locator here is the faithful reading rather than a
/// convenience — and it is what makes `verify_name_on_connect=true` mean
/// something, since a hard-coded name would verify a cert against a constant.
///
/// Returns `None` for a locator with no `<scheme>/` prefix or no host.
fn locator_host(endpoint: &str) -> Option<&str> {
    let rest = endpoint.split_once('/')?.1;
    // Strip a query/config suffix (`tcp/1.2.3.4:7447?foo=bar`) before the port,
    // then the port itself. An IPv6 literal is bracketed, so the LAST colon is
    // the port separator in every form the locator grammar allows.
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let host = match rest.rsplit_once(':') {
        Some((host, _port)) => host,
        None => rest,
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    (!host.is_empty()).then_some(host)
}

/// Build the LISTEN [`AcceptConfig`] from the resolved TLS material.
///
/// R311y534 — this now fills BOTH acceptor slots from the one cert pair, which
/// is what zenoh does (one tls block, two backends) and what pico's key names
/// already implied. Before, only the quic slot was filled, so a
/// `z_open(listen="tls/..")` carrying a perfectly good cert still bound to a
/// typed `Unsupported`: the material was present and the slot it belonged in was
/// never set. Each slot is independently feature-gated, so a build with one
/// backend and not the other fills only the slot it has.
///
/// Both-or-neither on the pair: a listener told to present a cert with no key is
/// a configuration error, not a cert-free listener.
#[cfg(feature = "peer")]
fn listen_accept_config(tls: &CapiTlsConfig) -> std::io::Result<AcceptConfig> {
    let cfg = AcceptConfig::default();
    let (cert, key) = match (&tls.listen_cert_pem, &tls.listen_key_pem) {
        (Some(cert), Some(key)) => (cert, key),
        (None, None) => return Ok(cfg),
        _ => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "a cert-bearing listen needs BOTH the listen certificate and private-key \
                 config values",
            ))
        }
    };

    // The mTLS client-CA bundle is the SAME root-CA value pico uses for the dial side; pico
    // carries one CA per config, not one per direction. Both certificate-bearing links take it.
    #[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
    let client_ca = tls
        .require_client_auth
        .then_some(tls.root_ca_pem.as_deref())
        .flatten();

    #[cfg(feature = "transport-link-tls")]
    let cfg = {
        use wz_runtime_tokio::session_open::TlsAcceptConfig;
        cfg.with_tls(TlsAcceptConfig::from_pem(cert, key, client_ca)?)
    };

    #[cfg(feature = "transport-link-quic")]
    let cfg = {
        use wz_runtime_tokio::session_open::QuicAcceptConfig;
        cfg.with_quic(QuicAcceptConfig::from_pem(cert, key, client_ca)?)
    };

    // Neither backend compiled in: the cert material is inert because a `tls/` or
    // `quic/` listen surfaces the runtime's typed `Unsupported` at bind anyway.
    #[cfg(not(any(feature = "transport-link-tls", feature = "transport-link-quic")))]
    let _ = (cert, key);

    Ok(cfg)
}

/// Build the DIAL [`DialConfig`] from the resolved TLS material — the dial
/// mirror of [`listen_accept_config`], and new at R311y534.
///
/// Before it existed the C ABI dialed with [`DialConfig::default`] unconditionally,
/// so a `tls/...` connect had no trust bundle and no name to verify and could not
/// complete a handshake at all, regardless of what the caller had configured.
///
/// R2603 (open-debt 727) — it no longer bails when the caller configured no root
/// CA. That bail was correct on its own premise, which it stated: without a
/// configured CA there was nothing to verify the peer against, so it returned
/// the cert-free default and let the runtime report an unsupported dial "rather
/// than this function inventing a trust policy". 727 overturns the premise. A
/// trust policy now EXISTS one layer down — `server_trust_roots` seeds the
/// public WebPKI roots, as zenoh does — so this function invents nothing by
/// passing the caller's `Option` straight through: `None` means the public
/// roots, which is what a pico application dialing a publicly-trusted peer
/// expects and what it could not get before.
///
/// The material is built only for the scheme that reads it: `tls/` reads the tls slot,
/// `quic/` and `quic-datagram/` the quic one, and every other link ignores both. Built for
/// every endpoint, a path-addressed one (`unixsock-stream/<path>`, `serial/<dev>`) handed its
/// path to rustls as a server name, which refused it and failed the whole open before
/// anything was dialled.
fn dial_config(tls: &CapiTlsConfig, endpoint: &str) -> std::io::Result<DialConfig> {
    let cfg = DialConfig::default();
    let root_ca = tls.root_ca_pem.as_deref();
    // The dialed host doubles as SNI and, under `Verify`, as the name checked
    // against the peer cert's SAN.
    let server_name = locator_host(endpoint).unwrap_or("localhost");
    let scheme = endpoint
        .split_once('/')
        .map_or(endpoint, |(scheme, _)| scheme);

    #[cfg(feature = "transport-link-tls")]
    let cfg = if scheme != "tls" {
        cfg
    } else {
        use wz_runtime_tokio::session_open::TlsDialConfig;
        use wz_runtime_tokio::tls_config::ServerNameVerification;
        let verification = if tls.verify_name_on_connect {
            ServerNameVerification::Verify
        } else {
            ServerNameVerification::AnyName
        };
        cfg.with_tls(TlsDialConfig::from_pem(
            root_ca,
            server_name,
            client_auth(tls),
            verification,
        )?)
    };

    #[cfg(feature = "transport-link-quic")]
    let cfg = if !matches!(scheme, "quic" | "quic-datagram") {
        cfg
    } else {
        use wz_runtime_tokio::session_open::QuicDialConfig;
        use wz_runtime_tokio::tls_config::ServerNameVerification;
        // The same two keys as the tls link: whether the name dialled is checked against the
        // certificate, and the client certificate a server that asks for one is given.
        let verification = if tls.verify_name_on_connect {
            ServerNameVerification::Verify
        } else {
            ServerNameVerification::AnyName
        };
        cfg.with_quic(QuicDialConfig::from_pem(
            root_ca,
            server_name,
            client_auth(tls),
            verification,
        )?)
    };

    #[cfg(not(any(feature = "transport-link-tls", feature = "transport-link-quic")))]
    let _ = (root_ca, server_name, scheme);

    Ok(cfg)
}

/// What every link the session dials or binds is made of beside its endpoint: the certificate
/// material of its `tls/` and `quic/` links, and the layer of each link kind its endpoint's own
/// socket keys are laid over ([`OpenStance::link_defaults`]). One value, so no dial or bind can
/// be built from the one and not the other. No `Default`: the keepalive is the session's.
#[derive(Debug, Clone)]
struct SessionLinks {
    tls: SessionTls,
    layer: LinkDefaults,
    /// `tcp-keepalive` of the session ([`OpenStance::session_policy`]): whether each stream
    /// socket it dials or listens on is kept alive.
    keepalive: TcpKeepalive,
}

impl SessionLinks {
    /// What a dial of `endpoint` is made with: the material of its link ([`dial_config`]) over
    /// the layer of its kind, its stream sockets kept alive as the session's policy states.
    fn dial_config(&self, endpoint: &str) -> std::io::Result<DialConfig> {
        dial_config(self.tls.for_link(TlsRole::Dial, endpoint), endpoint).map(|cfg| {
            cfg.with_link_defaults(self.layer.clone())
                .with_tcp_keepalive(self.keepalive)
        })
    }

    /// What a listener on `endpoint` is bound with: the material of its link
    /// ([`listen_accept_config`]) over the layer of its kind, kept alive as a dial is.
    #[cfg(feature = "peer")]
    fn accept_config(&self, endpoint: &str) -> std::io::Result<AcceptConfig> {
        listen_accept_config(self.tls.for_link(TlsRole::Listen, endpoint)).map(|cfg| {
            cfg.with_link_defaults(self.layer.clone())
                .with_tcp_keepalive(self.keepalive)
        })
    }
}

/// A bound `listen` endpoint, and the parameters its accept loop mints the
/// sessions it accepts from: everything the `listen` role has decided before
/// it announces anything to the caller.
#[cfg(feature = "peer")]
struct Listening {
    listener: BoundListener,
    params: SessionInitParams,
    accept: AcceptBounds,
}

/// A bound listener together with what [`accept_faces`] needs beside it, as one
/// leg of a session that also dials. See [`drive_peer`].
#[cfg(feature = "peer")]
struct ListenLeg {
    listening: Listening,
    offer: SessionOffer,
    clock: TokioTime,
    /// The endpoint's place in the `listen` list, which is what keeps the faces of two
    /// listeners apart (see [`accept_faces`]). The place it was STATED at, and not the order the
    /// binds finished in, so an endpoint bound late keeps its own range.
    index: u64,
}

/// Run `leg`'s accept loop as a local task, until `closing` is set. Called on a
/// `LocalSet`, because the accept loop's drive futures are not `Send`.
#[cfg(feature = "peer")]
fn spawn_accept_leg(
    leg: ListenLeg,
    shared: &Arc<SharedSession>,
    gate: &Arc<ReadGate>,
    mut closing: tokio::sync::watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    let ListenLeg {
        listening,
        offer,
        clock,
        index,
    } = leg;
    let shared = shared.clone();
    let gate = gate.clone();
    tokio::task::spawn_local(CallerSpan::current().carry(async move {
        accept_faces(listening, offer, clock, shared, index, &gate, async move {
            let _ = closing.wait_for(|c| *c).await;
        })
        .await;
    }))
}

/// An endpoint of `listen` the bind phase left to the background: still to be bound, on its own
/// schedule, while the session is already open.
#[cfg(feature = "peer")]
struct PendingBind {
    /// The endpoint's place in the `listen` list; see [`ListenLeg::index`].
    index: u64,
    endpoint: String,
    schedule: RetryPolicy,
}

/// What [`bind_listeners`] made of a `listen` list: the legs bound before the open went on, and
/// the endpoints still being bound after it.
#[cfg(feature = "peer")]
struct BoundListeners {
    legs: Vec<ListenLeg>,
    /// R3089 -- bound by [`LateBinds::spawn`] once a role is running them.
    late: LateBinds,
}

/// R3089 -- the endpoints of `listen` that bind after the open has returned, with what binding
/// them needs: upstream's `spawn_add_listener`, run by the role that serves the faces.
///
/// A listener bound this way is served from the moment it binds, and told to a neighbour from
/// then on: the next Hello names it, and so does the next list gossip sends (MEASURED on the real
/// library: a Scout asked before the bind is answered with no locator and one asked after it with
/// the new one). A neighbour that already holds the list gossip sent before is not sent a new one.
#[cfg(feature = "peer")]
struct LateBinds {
    pending: Vec<PendingBind>,
    links: SessionLinks,
    app: AppSlot,
    zid: SessionZid,
    link_conf: LinkConf,
    offer: SessionOffer,
    clock: TokioTime,
    /// Where each listener that binds late is told to the scouting responder; the responder reads
    /// the same handle ([`bound_responder`]).
    locators: LateLocators,
    /// The locators of the listeners bound before the open returned: a listener bound late adds
    /// its own to them, in what the session reports of where it listens and, when it gossips,
    /// in what gossip tells.
    bound_before: Vec<String>,
    /// Whether the session gossips, so that the locators of a late listener are told to it too.
    gossiping: bool,
    /// The role the session was opened as, which a late listener answers a dial-in with.
    whatami: WhatAmI,
}

#[cfg(feature = "peer")]
impl LateBinds {
    /// Tell the scouting responder, the session's own record of where it listens, and the gossip
    /// plane when the session has one, the locators of a listener that has just bound.
    fn advertise(
        locators: &LateLocators,
        bound_before: &[String],
        gossiping: bool,
        shared: &SharedSession,
        listener: &BoundListener,
    ) {
        let bound = Advertised::of(listener);
        locators.add(&bound.local, &bound.remote);
        let mut all = bound_before.to_vec();
        for locator in locators.snapshot().1 {
            if !all.contains(&locator) {
                all.push(locator);
            }
        }
        shared.set_listen_locators(all.clone());
        if gossiping {
            shared.set_gossip_locators(all);
        }
    }

    /// The handle the responder of this session reads the locators of its late listeners from.
    fn locators(&self) -> LateLocators {
        self.locators.clone()
    }

    /// Report the locators of the listeners bound before the open returned, and those bound later
    /// after them, and gossip them when the session gossips.
    fn listening(mut self, bound_before: Vec<String>, gossiping: bool) -> Self {
        self.bound_before = bound_before;
        self.gossiping = gossiping;
        self
    }

    /// Bind each pending endpoint, on its schedule, as a local task that serves its faces from the
    /// moment it binds, until `closing` is set. Called on a `LocalSet`, like [`spawn_accept_leg`].
    fn spawn(
        self,
        shared: &Arc<SharedSession>,
        gate: &Arc<ReadGate>,
        closing: &tokio::sync::watch::Receiver<bool>,
    ) -> Vec<tokio::task::JoinHandle<()>> {
        let LateBinds {
            pending,
            links,
            app,
            zid,
            link_conf,
            offer,
            clock,
            locators,
            bound_before,
            gossiping,
            whatami,
        } = self;
        pending
            .into_iter()
            .map(|pending| {
                let links = links.clone();
                let app = app.clone();
                let (shared, gate) = (shared.clone(), gate.clone());
                let (locators, bound_before) = (locators.clone(), bound_before.clone());
                let mut closing = closing.clone();
                tokio::task::spawn_local(CallerSpan::current().carry(async move {
                    let bound = retry_until_bound_on(&clock, pending.schedule, |_| {
                        bind_one(&pending.endpoint, &links, &app, zid, link_conf, whatami)
                    });
                    let listening = tokio::select! {
                        listening = bound => listening,
                        _ = closing.wait_for(|c| *c) => return,
                    };
                    LateBinds::advertise(
                        &locators,
                        &bound_before,
                        gossiping,
                        &shared,
                        &listening.listener,
                    );
                    accept_faces(
                        listening,
                        offer,
                        clock,
                        shared,
                        pending.index,
                        &gate,
                        async move {
                            let _ = closing.wait_for(|c| *c).await;
                        },
                    )
                    .await;
                }))
            })
            .collect()
    }

    /// Bind each pending endpoint and HOLD it for as long as this future is polled, serving no
    /// face: a client's listener is bound and serves nobody (see where the client role holds its
    /// own). Never completes.
    async fn hold(self, shared: Arc<SharedSession>) {
        let LateBinds {
            pending,
            links,
            app,
            zid,
            link_conf,
            clock,
            locators,
            bound_before,
            gossiping,
            whatami,
            ..
        } = self;
        let local = tokio::task::LocalSet::new();
        local
            .run_until(async {
                let held: Vec<_> = pending
                    .into_iter()
                    .map(|pending| {
                        let links = links.clone();
                        let app = app.clone();
                        let locators = locators.clone();
                        let (shared, bound_before) = (shared.clone(), bound_before.clone());
                        tokio::task::spawn_local(CallerSpan::current().carry(async move {
                            let listening = retry_until_bound_on(&clock, pending.schedule, |_| {
                                bind_one(&pending.endpoint, &links, &app, zid, link_conf, whatami)
                            })
                            .await;
                            // A client that answers a Scout names its listener as it binds, and
                            // reports it as a place it listens.
                            LateBinds::advertise(
                                &locators,
                                &bound_before,
                                gossiping,
                                &shared,
                                &listening.listener,
                            );
                            std::future::pending::<()>().await;
                        }))
                    })
                    .collect();
                for task in held {
                    let _ = task.await;
                }
                // Nothing pending is nothing to hold, and the caller races this against the
                // role it holds for: it must not be the one that ends.
                std::future::pending::<()>().await;
            })
            .await;
    }
}

/// Say WHY an open failed, on stderr, when `WZ_CAPI_LOG` is set; return `()` so it drops into a
/// `map_err`.
///
/// The C caller is told only that the open failed (`Z_ERR_GENERIC`), and a program that prints
/// "Unable to open session!" has nothing more to say, so a failed bind, a refused dial and a
/// handshake that timed out read the same. zenoh-pico says which in its own debug log (a build
/// that logs prints `bind() failed for address 127.0.0.1: Address already in use`), and a flake
/// hunt on the drop-in legs found that without an equivalent here a failure on THIS side had no
/// evidence at all. Standard library only and silent unless asked: this crate has no logging
/// dependency, and an environment variable read once per failed open costs nothing on the path
/// that works.
fn log_open_failure(what: &str, why: &dyn core::fmt::Debug) {
    if std::env::var_os("WZ_CAPI_LOG").is_some() {
        std::eprintln!("[wz-capi] open failed: {what}: {why:?}");
    }
}

/// Fail the open of a node whose clock was refused (`NodeHlc::clock_refused`): the bound
/// `UHLC_MAX_DELTA_MS` states is one the clock does not honour, so the node has no clock where
/// it was to have one. Both opens of this crate, the registry's and the router node's, build the
/// node's clock and ask this before any thread or socket exists; the refusal goes back to the
/// caller as [`OpenError::ClockRefused`], which each ABI maps.
fn refuse_a_refused_clock(node_hlc: &NodeHlc) -> Result<(), OpenError> {
    match node_hlc.clock_refused() {
        None => Ok(()),
        Some(refused) => {
            log_open_failure("node clock", &format_args!("{refused}"));
            Err(OpenError::ClockRefused(refused.clone()))
        }
    }
}

/// One attempt to bind `endpoint`, as the runtime's phase drivers ask for it: the listener, or
/// nothing.
#[cfg(feature = "peer")]
async fn bind_one(
    endpoint: &str,
    links: &SessionLinks,
    app: &AppSlot,
    zid: SessionZid,
    link_conf: LinkConf,
    whatami: WhatAmI,
) -> Result<Listening, OpenError> {
    bind_listener(endpoint, links, app, zid, link_conf, whatami).await
}

/// Bind the endpoints a session's `listen` states, in the order the config states them, under the
/// policy and the schedule of its bind phase.
///
/// R3076 -- upstream's `bind_listeners_impl` (`zenoh/src/net/runtime/orchestrator.rs` @
/// `async fn bind_listeners_impl(&self, listeners: &[EndPoint]) -> ZResult<()> {`) binds each in
/// turn, and an endpoint that cannot be bound ends the open when `listen/exit_on_failure` says so
/// (its default, `true`) and is skipped with a warning when it does not, even when none of them
/// can be bound. MEASURED on the real library with a second endpoint already taken: the default
/// opens with -4 though the first bound, and `exit_on_failure: false` opens with 0 whichever
/// endpoint is taken, the node then listening on the others and, with all taken, on nothing.
///
/// R3089 -- and the budget and the retry the real library gives a bind that fails, which
/// [`drive_bind_phase`] transcribes: with a `listen/timeout_ms` that is not zero, an endpoint that
/// cannot be bound is tried again on the `listen/retry` schedule, holding the open up until it
/// binds or the budget is spent (MEASURED: a port freed 700 ms in is bound at 1000 ms and the
/// open returns then; a port that stays taken fails the open with -4 at the budget), or, when
/// `exit_on_failure` is false, tried in the background while the open returns at once (MEASURED:
/// 2 ms, and the port answers a connect once it is freed).
///
/// `None` is an open failure, which the caller reports. The legs come back in the order that
/// they were bound; each carries the place its endpoint was stated at, and that is what names its
/// face ids.
#[cfg(feature = "peer")]
#[allow(clippy::too_many_arguments)]
async fn bind_listeners(
    endpoints: &[String],
    phase: ListenPhase,
    links: &SessionLinks,
    app: &AppSlot,
    zid: SessionZid,
    link_conf: LinkConf,
    offer: SessionOffer,
    clock: TokioTime,
    whatami: WhatAmI,
) -> Result<BoundListeners, OpenError> {
    // A phase that fails names why its last attempt did; one cut off before any answered is a
    // link that did not open.
    let outcome = drive_bind_phase_on(
        &clock,
        phase.policy,
        phase.schedule,
        endpoints,
        |position, _| bind_one(&endpoints[position], links, app, zid, link_conf, whatami),
    )
    .await
    .map_err(|e| {
        log_open_failure("bind phase", &e);
        e.last.unwrap_or(OpenError::LinkFailed)
    })?;
    let legs = outcome
        .bound
        .into_iter()
        .map(|(position, listening)| ListenLeg {
            listening,
            offer,
            clock,
            index: position as u64,
        })
        .collect();
    let pending = outcome
        .background
        .into_iter()
        .map(|(position, schedule)| PendingBind {
            index: position as u64,
            endpoint: endpoints[position].clone(),
            schedule,
        })
        .collect();
    Ok(BoundListeners {
        legs,
        late: LateBinds {
            pending,
            links: links.clone(),
            app: app.clone(),
            zid,
            link_conf,
            offer,
            clock,
            locators: LateLocators::default(),
            bound_before: Vec::new(),
            gossiping: false,
            whatami,
        },
    })
}

/// Bind the session's `listen` endpoint. `None` is an open failure, which the
/// caller reports.
///
/// R3067 -- split out of the listen role so a session that also dials binds
/// its listener the same way, and first, as upstream does
/// (`zenoh/src/net/runtime/orchestrator.rs` @
/// `self.bind_listeners(&listeners).await?;` before `self.connect_peers`).
#[cfg(feature = "peer")]
async fn bind_listener(
    endpoint: &str,
    links: &SessionLinks,
    app: &AppSlot,
    zid: SessionZid,
    link_conf: LinkConf,
    whatami: WhatAmI,
) -> Result<Listening, OpenError> {
    // Everything that can fail the open runs BEFORE the success signal the
    // caller sends, so a failure is reported to the C caller rather than
    // silently killing a listener it was told had opened.
    // R311y406 / R311y534 — thread the LISTEN server cert (native
    // Z_CONFIG_TLS_LISTEN_* keys, path or inline base64) into the bind's
    // AcceptConfig, so a `z_open(listen="tls/..")` or `z_open(listen="quic/..")`
    // carrying the cert presents it (was a cert-free `bind_endpoint` ->
    // cert-absence reject). Each backend's slot is filled only when its feature
    // is compiled in; without it that scheme surfaces `Unsupported` at bind
    // regardless -- see `listen_accept_config`.
    let accept_cfg = links.accept_config(endpoint).map_err(|e| {
        log_open_failure("listen configuration", &e);
        OpenError::DriveFailed
    })?;
    let accept_cfg = accept_over(accept_cfg, app);
    let listener = bind_endpoint_with_config(endpoint, &accept_cfg)
        .await
        .map_err(|e| {
            log_open_failure(&format!("bind {endpoint}"), &e);
            OpenError::of_endpoint(endpoint, &e)
        })?;
    // CALLER fail-fast (mesh accept loop): pico's z_open(listen) holds N
    // concurrent inbound peers off ONE listener, so a NON-mesh-capable acceptor
    // (one that could not feed a multi-accept loop) is rejected here -- z_open
    // reports the open failure to the C caller (an `OpenError` the ABI maps to its code),
    // the pico twin of run_router's bind-time guard and the BIND-time twin of the
    // accept loop's runtime `AcceptedLink::supports_mesh_multi_peer` backstop.
    //
    // ⛔ R2723 -- THIS NO LONGER REFUSES, for the reason its `run_router` twin
    // records: the guard rejected any acceptor that could not yield N CONCURRENT
    // peers, which since R311y805 has meant serial alone, so a
    // `z_open(listen="serial/...")` returned `Z_ERR_GENERIC`. R2722 gave the
    // serial listener link-liveness feedback, so it serves peers one AT A TIME
    // and feeds the accept loop like any other listener. The predicate is still
    // true, and its `run_router` twin REPORTS it; this crate does not, because it
    // has no logging dependency and adding one so a C-ABI core can emit a single
    // advisory line would be a heavier trade than the line is worth. Its only
    // channel to a caller is `tx.send(bool)`, which says opened-or-not and has no
    // room for an advisory -- so the guard is gone rather than turned into an
    // empty block dressed as one.
    // R311y820 — drawn HERE, above the `tx.send(true)` the caller sends, and the
    // placement is the point: after that send the C caller has already been told
    // the open succeeded, so an entropy failure could only be reported as "no
    // peer ever connects". Built before the bind is announced, it is an ordinary
    // open failure like the two above.
    // The role the session was opened as, which is what the INIT answer tells a node that
    // dials in: a `mode: router` session says Router, so the dialler lists it among its
    // routers (`z_info_routers_zid`) and not among its peers. It was always Peer here.
    let params = init_params(whatami, zid, link_conf).map_err(|e| {
        log_open_failure(&format!("session parameters for {endpoint}"), &e);
        OpenError::DriveFailed
    })?;
    Ok(Listening {
        listener,
        params,
        accept: link_conf.accept,
    })
}

/// The [`FaceExecutor`] of a [`FaceDrive::PerFace`] node: every face's drive runs on a thread of
/// its own ([`run_on_own_thread`]), polled only while the node's read task may run, as the
/// top-level drive is ([`Pausable`]), and is one of the futures a stop waits for.
#[cfg(feature = "peer")]
struct GateFaces {
    gate: Arc<ReadGate>,
}

#[cfg(feature = "peer")]
impl FaceExecutor for GateFaces {
    fn wrap(&self, drive: SpawnedDrive) -> SpawnedDrive {
        run_on_own_thread(self.gate.clone(), drive)
    }

    /// The face's thread has a reactor of its own ([`run_on_own_thread`]), so the accepted face
    /// gives its socket to it, as a dialled face does in [`drive_face_on`].
    fn polls_on_its_own_reactor(&self) -> bool {
        true
    }
}

/// The [`FaceExecutor`] of a [`FaceDrive::Serial`] node: every face's drive is a local task of
/// the drive thread, polled only while the node's read task may run, as the top-level drive is
/// ([`Pausable::nested`]); a stop waits for the top-level drive, inside whose poll every such
/// face runs, and not for each face. The thread is the same one that
/// runs every callback, so a program's callbacks stay serial; what each face no longer shares
/// is the accept loop's task, which would otherwise be polled again, with all its arms, for
/// every frame of every face.
#[cfg(feature = "peer")]
struct SerialFaces {
    gate: Arc<ReadGate>,
}

#[cfg(feature = "peer")]
impl FaceExecutor for SerialFaces {
    fn wrap(&self, drive: SpawnedDrive) -> SpawnedDrive {
        Box::pin(Pausable::nested(self.gate.clone(), drive))
    }
}

/// Accept on a bound listener until `shutdown`, driving every accepted peer as the session's
/// [`FaceDrive`] says.
///
/// The accept loop is the CONTROL plane and runs on this one task: it accepts, runs each
/// handshake, bounds the sessions and lands each face in the registry through
/// `CApiForwarder`. Under [`FaceDrive::Serial`] it drives the faces too, one after another on
/// this task, which is zenoh-pico's contract. Under [`FaceDrive::PerFace`] the DATA plane is
/// not here: the drive of each face runs on a thread of its own ([`GateFaces`]), so N peers
/// are read, decoded and delivered by N threads, and a callback that blocks holds up its own
/// peer alone. Shutdown is a future the loop races, so a `z_close` with NO peer ever connected
/// unwinds a pending `accept()` cleanly.
///
/// R3076 -- `index` is the listener's place among the session's, and the faces it accepts are
/// numbered inside its own range of the registry's face ids ([`CApiForwarder::listening`]): each
/// accept loop counts its faces from zero, so two listeners that shared the registry unshifted
/// would each hand it a face 0.
#[cfg(feature = "peer")]
async fn accept_faces(
    listening: Listening,
    offer: SessionOffer,
    clock: TokioTime,
    shared: Arc<SharedSession>,
    index: u64,
    gate: &Arc<ReadGate>,
    shutdown: impl Future<Output = ()>,
) {
    // pico accepts in a task of its executor, so a listener opened without the
    // read task is BOUND and accepts nobody until it is started: a peer that
    // dials meanwhile waits in the backlog, and is served once the task starts.
    gate.wait_running().await;
    let forwarder = Arc::new(CApiForwarder::listening(shared, index));
    let Listening {
        listener,
        params,
        accept,
    } = listening;
    match gate.face_drive() {
        FaceDrive::Serial => {
            let _summary = accept_loop_offering_spawned_local(
                listener,
                params,
                offer,
                accept,
                clock,
                DEFAULT_OPEN_TICK_MS,
                shutdown,
                |_event| {},
                forwarder,
                Arc::new(SerialFaces { gate: gate.clone() }),
            )
            .await;
        }
        FaceDrive::PerFace => {
            let _summary = accept_loop_offering_spawned(
                listener,
                params,
                offer,
                accept,
                clock,
                DEFAULT_OPEN_TICK_MS,
                shutdown,
                |_event| {},
                forwarder,
                Arc::new(GateFaces { gate: gate.clone() }),
            )
            .await;
        }
    }
}

/// The `listen` role: bind, unblock `z_open` immediately, then hold N
/// concurrent inbound peers until `z_close` — pico's non-blocking listener.
///
/// R3076 -- over every endpoint the session states, each with its own accept loop on a
/// `LocalSet` (the loops' drive futures are not `Send`), as [`drive_peer`] runs its own.
#[cfg(feature = "peer")]
async fn drive_listen(
    endpoints: Vec<String>,
    links: SessionLinks,
    whatami: WhatAmI,
    ctx: DriveContext,
) {
    let DriveContext {
        zid,
        shared,
        tx,
        shutdown,
        stop,
        clock,
        link_conf,
        offer,
        gate,
        // A listener that is not also a dialler scouts for nobody (see `open_blocking`'s
        // routing), and is still FOUND when its plan answers.
        scouting,
        // And gossips to nobody: a listener that gossips is routed to the dial role, which is
        // the one that dials what it is told of.
        dials: _,
        gossiping: _,
        listen_phase,
        app,
    } = ctx;
    let BoundListeners { legs, late } = match bind_listeners(
        &endpoints,
        listen_phase,
        &links,
        &app,
        zid,
        link_conf,
        offer,
        clock,
        whatami,
    )
    .await
    {
        Ok(bound) => bound,
        Err(cause) => {
            let _ = tx.send(Err(cause));
            return;
        }
    };
    let listeners: Vec<&BoundListener> = legs.iter().map(|leg| &leg.listening.listener).collect();
    // Where this node listens, for what the session reports of itself (`info().locators()`): the
    // locators the listeners ACTUALLY got, without the loopback ones an unspecified bind expands
    // to. [`drive_dial`] records them for a node that dials, and this role is the one that does
    // not (a listener that does not gossip, scout or connect), so it records them itself: before
    // it did, a peer that listened and dialled nobody reported that it listened nowhere, and a
    // program that asks a listener where to reach it (every upstream test that opens a pair)
    // was told of none. A node that does not gossip tells no gossip plane.
    let bound_before = Advertised::of_all(&listeners).remote;
    shared.set_listen_locators(bound_before.clone());
    let late = late.listening(bound_before, false);
    let _findable = match bound_responder(
        scouting.as_ref(),
        whatami,
        &zid,
        &listeners,
        late.locators(),
        &link_conf.policy,
    )
    .await
    {
        Ok(responder) => responder.map(Responder::start),
        Err(()) => {
            let _ = tx.send(Err(OpenError::DriveFailed));
            return;
        }
    };
    // The bind is the WHOLE of pico's `z_open(listen)`: it binds + listens,
    // spawns an async accept task, and returns with zero peers and no error.
    // Unblocking here — before any peer exists — is the R2 fix; Round 1 awaited
    // the first peer instead, which was both a divergence and an uncancellable
    // hang. It also means the endpoint IS bound once `z_open` returns, so a
    // caller that dials it next cannot race the bind.
    if gate.announce_open(&tx) {
        return;
    }
    let (closing_tx, closing_rx) = tokio::sync::watch::channel(false);
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let mut accepts: Vec<_> = legs
                .into_iter()
                .map(|leg| spawn_accept_leg(leg, &shared, &gate, closing_rx.clone()))
                .collect();
            // R3089 -- and the listeners whose bind goes on in the background.
            accepts.extend(late.spawn(&shared, &gate, &closing_rx));
            // R311y557 — the LISTEN role is where the local plane matters most: a
            // listener is unblocked by the BIND, so every put it makes before its first
            // peer connects had nowhere to deliver in-process. The drain rides this
            // task's `select!` for the same one-task reason `drive_dial` does.
            tokio::select! {
                _ = shared.drive_local_plane() => {}
                _ = shutdown_future(shutdown, stop) => {}
            }
            let _ = closing_tx.send(true);
            for accept in accepts {
                let _ = accept.await;
            }
        })
        .await;
}

/// A session with no endpoint at all: the open is the whole of it, and what the
/// session does is deliver to itself.
///
/// R3067 -- zenoh starts a peer or router that has nothing to listen on,
/// nothing to connect to and no scouting without complaint: it is alone, and
/// its own publishers and subscribers still meet (measured on the real library,
/// `open` answers 0 and a same-session subscriber is delivered). Before this a
/// config like that was refused, which no program written for zenoh-c expects.
#[cfg(feature = "peer")]
async fn drive_idle(whatami: WhatAmI, ctx: DriveContext) {
    let DriveContext {
        zid,
        shared,
        tx,
        shutdown,
        stop,
        gate,
        scouting,
        ..
    } = ctx;
    // R3071 -- a session with no listener is still findable when it answers a Scout: it says
    // what it is and that it has nowhere to be dialled, as upstream's does for `listen: []`.
    let _findable = match bound_responder(
        scouting.as_ref(),
        whatami,
        &zid,
        &[],
        LateLocators::default(),
        shared.session_policy(),
    )
    .await
    {
        Ok(responder) => responder.map(Responder::start),
        Err(()) => {
            let _ = tx.send(Err(OpenError::DriveFailed));
            return;
        }
    };
    if gate.announce_open(&tx) {
        return;
    }
    tokio::select! {
        _ = shared.drive_local_plane() => {}
        _ = shutdown_future(shutdown, stop) => {}
    }
}

/// Open-debt item 913 — what the drive needs to join a session's groups, gathered on the
/// calling thread before the drive starts.
#[cfg(feature = "multicast-transport")]
struct GroupSetup {
    joins: Vec<GroupJoin>,
    shared: Arc<SharedSession>,
    /// The session's wire zid, which every group's beacon carries and its receive gate
    /// drops when its own traffic loops back.
    zid: SessionZid,
    whatami: WhatAmI,
    tx_queue: TxQueueConf,
    /// The session's receive half, which bounds what each group rejoins from fragments as it
    /// bounds the unicast links.
    link_rx: LinkRxConf,
    /// The session's snapshot, which each group's parameters carry to its drive loop and its
    /// sockets are opened under, as the unicast links are.
    policy: SessionPolicy,
    /// The session's snapshot of its limits, which each group's parameters carry beside
    /// [`Self::policy`].
    limits: SessionLimits,
    /// Where a group that cannot be joined reports the open as failed, before the role
    /// reports anything.
    opened: OpenReport,
    /// The transport the program supplies, which every group of the session is joined over
    /// when it is there.
    app: AppSlot,
}

/// One group, resolved from its [`GroupJoin`]: where it is and what this session
/// advertises on it.
#[cfg(feature = "multicast-transport")]
struct ResolvedGroup {
    endpoint: String,
    /// [`GroupJoin::is_shm`].
    is_shm: bool,
    /// [`GroupJoin::declarations`].
    declarations: GroupDeclarations,
    /// [`GroupJoin::slot`].
    slot: Option<wz_session_core::link_restriction::LinkSlot>,
    link: GroupLinkSpec,
    params: wz_runtime_tokio::multicast_glue::MulticastParams,
}

/// The link a group runs over, as its endpoint names it.
#[cfg(feature = "multicast-transport")]
enum GroupLinkSpec {
    /// A UDP multicast group: its address, its port and the socket keys of its metadata, held
    /// apart because they are many times the size of the other kinds' handles.
    Udp {
        group: std::net::IpAddr,
        port: u16,
        opts: Box<wz_runtime_tokio::McastGroupOptions>,
    },
    /// Open-debt item 911 — raw Ethernet, as the `reth/` endpoint configures it; held apart
    /// as the UDP keys are, the locator being many times the size of a program transport's handle.
    #[cfg(all(feature = "raweth-transport", target_os = "linux"))]
    RawEth(Box<wz_runtime_tokio::raweth_link::RethLocator>),
    /// A group the program's transport joins, named by its endpoint: the program's stack holds
    /// the socket, and the group's link is held to the session's queue bound.
    #[cfg(feature = "app-transport")]
    App(wz_runtime_tokio::app_link::SessionTransport),
}

#[cfg(feature = "multicast-transport")]
impl ResolvedGroup {
    /// Read `join`'s endpoint as a router reads its group locator: a `udp/` locator, either
    /// family, with the socket keys of its metadata, or, in a build with the raweth transport,
    /// a `reth/` endpoint as zenoh-pico reads one. `None` is an endpoint that names no group,
    /// which fails the open.
    ///
    /// `policy` is the session's snapshot: the group's parameters carry it, and its sockets are
    /// opened under its link policies. `limits` is the session's snapshot of its limits, which
    /// the parameters carry beside it.
    fn resolve(
        join: &GroupJoin,
        zid: SessionZid,
        whatami: WhatAmI,
        tx_queue: TxQueueConf,
        link_rx: LinkRxConf,
        policy: &SessionPolicy,
        limits: &SessionLimits,
    ) -> Option<Self> {
        let mut link = Self::link_of(&join.endpoint, policy)?;
        // A group that states its own loopback takes it over the session's; the ABI admitted
        // only a value the build's domain holds.
        if let (GroupLinkSpec::Udp { opts, .. }, Some(loopback)) = (&mut link, join.loopback) {
            opts.loopback = loopback;
        }
        Some(Self {
            endpoint: join.endpoint.clone(),
            is_shm: join.is_shm,
            declarations: join.declarations,
            slot: join.slot,
            link,
            // The port's conversion, which the cooperative engine's groups take too.
            params: join
                .profile
                .params(whatami, zid, tx_queue, link_rx, *policy, *limits),
        })
    }

    /// The link `endpoint` names, or `None` (logged) for one that names no group. A UDP
    /// group is read by the group endpoint reader every engine opens a group from, so this one
    /// refuses what the others refuse, and its sockets take the two link policies as `policy`
    /// holds them.
    fn link_of(endpoint: &str, policy: &SessionPolicy) -> Option<GroupLinkSpec> {
        use wz_session_core::group_locator::{parse_group_locator, GroupLocator, PairRule};

        match parse_group_locator(endpoint, PairRule::OF_THE_BUILD) {
            Ok(GroupLocator::Udp(group)) => Some(GroupLinkSpec::Udp {
                group: group.group().ip(),
                port: group.group().port(),
                opts: Box::new(wz_runtime_tokio::McastGroupOptions {
                    keys: Some(group),
                    ..wz_runtime_tokio::McastGroupOptions::of_policy(policy)
                }),
            }),
            #[cfg(all(feature = "raweth-transport", target_os = "linux"))]
            Ok(GroupLocator::RawEth(reth)) => Some(GroupLinkSpec::RawEth(Box::new(reth))),
            Ok(_) => {
                log_open_failure(
                    &format!("group {endpoint}"),
                    &"a group of a kind this build does not join",
                );
                None
            }
            Err(e) => {
                log_open_failure(&format!("group {endpoint}"), &e);
                None
            }
        }
    }
}

/// Open-debt item 913 — join the session's groups, then run `role` beside them, on the
/// thread that runs the session's callbacks.
///
/// Every group is bound before the role runs, so a group that cannot be joined fails the
/// open before the role reports anything, as a listener that cannot be bound does
/// ([`bind_listeners`]); the role then reports the open. When the role returns (the session
/// is closing, or its own open failed) every group is stopped, which announces the
/// departure on the group, and its face leaves the registry.
#[cfg(feature = "multicast-transport")]
async fn serve_beside_groups(setup: GroupSetup, role: impl Future<Output = ()>) {
    let GroupSetup {
        joins,
        shared,
        zid,
        whatami,
        tx_queue,
        link_rx,
        policy,
        limits,
        opened,
        app,
    } = setup;
    if joins.is_empty() {
        role.await;
        return;
    }
    // A group link over the host's sockets keeps its own group's datagrams by their destination
    // where the host tells it; the program's transport hands a link no destination.
    #[cfg(feature = "app-transport")]
    let over_app = app.is_some();
    #[cfg(not(feature = "app-transport"))]
    let over_app = false;
    let tells_apart = !over_app && wz_runtime_tokio::UdpDriver::GROUP_LINKS_TELL_DESTINATION;
    if let Some(shared) = wz_capi_port::group::first_not_told_apart(&joins, tells_apart) {
        log_open_failure(
            &format!(
                "group {}",
                joins
                    .get(shared.row)
                    .map_or("", |join| join.endpoint.as_str())
            ),
            &format_args!(
                "the port {} of group {} is stated again",
                shared.port, shared.with
            ),
        );
        let _ = opened.send(Err(OpenError::GroupsNotToldApart));
        return;
    }
    let Some(groups) = joins
        .iter()
        .map(|join| ResolvedGroup::resolve(join, zid, whatami, tx_queue, link_rx, &policy, &limits))
        .collect::<Option<Vec<_>>>()
    else {
        // An endpoint that names no group this build can join: pico's listen of it finds no
        // link for its scheme.
        let _ = opened.send(Err(OpenError::SchemeUnknown));
        return;
    };
    // Over the program's transport each group is joined by the program, on the endpoint read as
    // a group was read above; no socket of the system's is bound for it.
    #[cfg(feature = "app-transport")]
    let groups: Vec<ResolvedGroup> = match &app {
        Some(transport) => groups
            .into_iter()
            .map(|group| ResolvedGroup {
                link: GroupLinkSpec::App(transport.clone()),
                ..group
            })
            .collect(),
        None => groups,
    };
    #[cfg(not(feature = "app-transport"))]
    let _ = app;
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async move {
            let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
            let (up_tx, mut up_rx) = tokio::sync::mpsc::unbounded_channel::<bool>();
            let faces: Vec<_> = groups
                .into_iter()
                .enumerate()
                .map(|(index, group)| {
                    let (shared, stop, up) = (shared.clone(), stop_rx.clone(), up_tx.clone());
                    tokio::task::spawn_local(CallerSpan::current().carry(async move {
                        let ResolvedGroup {
                            endpoint,
                            is_shm,
                            declarations,
                            slot,
                            link,
                            params,
                        } = group;
                        let label = GroupLabel {
                            endpoint: &endpoint,
                            is_shm,
                            declarations,
                            slot,
                        };
                        match link {
                            GroupLinkSpec::Udp { group, port, opts } => {
                                // A group named with port 0 is given its port when it is first
                                // bound, and a bind again after the link was lost keeps it: the
                                // locator the session lists is the group's for as long as it is
                                // joined.
                                let bound_port = std::rc::Rc::new(std::cell::Cell::new(port));
                                let listing = shared.clone();
                                serve_group(
                                    shared,
                                    index as u64,
                                    label,
                                    &params,
                                    || {
                                        let bound = wz_runtime_tokio::UdpDriver::bind_multicast_link(
                                            group,
                                            bound_port.get(),
                                            opts.as_socket_config(),
                                        );
                                        let (bound_port, listing) =
                                            (bound_port.clone(), listing.clone());
                                        async move {
                                            let driver = bound.await?;
                                            if let Some(addr) = driver.peer_addr() {
                                                bound_port.set(addr.port());
                                                listing.set_group_locator(
                                                    index as u64,
                                                    format!("udp/{addr}"),
                                                );
                                            }
                                            Ok(driver)
                                        }
                                    },
                                    stop,
                                    up,
                                )
                                .await
                            }
                            // The same group face over the program's transport: each join asks
                            // the program to join, and a leave is the link's close.
                            #[cfg(feature = "app-transport")]
                            GroupLinkSpec::App(transport) => {
                                let locator = endpoint.clone();
                                serve_group(
                                    shared,
                                    index as u64,
                                    label,
                                    &params,
                                    || {
                                        let (transport, locator) =
                                            (transport.clone(), locator.clone());
                                        async move {
                                            wz_runtime_tokio::app_link::join_group(
                                                &transport.transport,
                                                &locator,
                                                transport.queue,
                                            )
                                            .await
                                        }
                                    },
                                    stop,
                                    up,
                                )
                                .await
                            }
                            // Open-debt item 911 — the same group face over raw Ethernet.
                            #[cfg(all(feature = "raweth-transport", target_os = "linux"))]
                            GroupLinkSpec::RawEth(reth) => {
                                serve_group(
                                    shared,
                                    index as u64,
                                    label,
                                    &params,
                                    || {
                                        let reth = reth.clone();
                                        async move {
                                            wz_runtime_tokio::raweth_group::RawEthGroupDriver::open_endpoint(*reth)
                                        }
                                    },
                                    stop,
                                    up,
                                )
                                .await
                            }
                        }
                    }))
                })
                .collect();
            drop(up_tx);
            let mut joined = 0;
            while joined < faces.len() {
                match up_rx.recv().await {
                    Some(true) => joined += 1,
                    _ => break,
                }
            }
            if joined == faces.len() {
                role.await;
            } else {
                // A group that could not be joined is a listen link that did not open.
                let _ = opened.send(Err(OpenError::LinkFailed));
            }
            let _ = stop_tx.send(true);
            for face in faces {
                let _ = face.await;
            }
        })
        .await;
}

/// What a group face is beside what it carries: the endpoint the session joined it by, whether
/// its transports are shared-memory ones ([`GroupJoin::is_shm`]), and what the session tells it
/// of its declarations ([`GroupJoin::declarations`]).
#[cfg(feature = "multicast-transport")]
#[derive(Clone, Copy)]
struct GroupLabel<'a> {
    endpoint: &'a str,
    is_shm: bool,
    declarations: GroupDeclarations,
    /// [`GroupJoin::slot`].
    slot: Option<wz_session_core::link_restriction::LinkSlot>,
}

/// One group face for its whole life: bind and join, register as face `id` of the
/// registry once joined, dispatch what the group carries into it and expire the gets
/// that wait on it, until `stop` changes or the link is lost for good.
///
/// `bind` makes each join's link: the UDP group link in a session, an in-memory one in a
/// test. `up` hears the first join once, whether it came up or not.
#[cfg(feature = "multicast-transport")]
async fn serve_group<D, B, Fut>(
    shared: Arc<SharedSession>,
    id: u64,
    label: GroupLabel<'_>,
    params: &wz_runtime_tokio::multicast_glue::MulticastParams,
    bind: B,
    mut stop: tokio::sync::watch::Receiver<bool>,
    up: tokio::sync::mpsc::UnboundedSender<bool>,
) where
    D: wz_runtime_tokio::multicast_glue::MulticastLinkDriver,
    B: FnMut() -> Fut,
    Fut: Future<Output = std::io::Result<D>>,
{
    use wz_runtime_tokio::multicast_glue::{
        serve_group_face, GroupFaceSeams, GroupFaceSpec, McastGroupMembership, MulticastTxProducer,
    };

    let producer = MulticastTxProducer::new();
    let membership = McastGroupMembership::new();
    // Weak: the registry holds the membership, so a strong handle here would keep the
    // registry alive through its own face.
    let registry = Arc::downgrade(&shared);
    membership.observe(Arc::new(move |members| {
        if let Some(shared) = registry.upgrade() {
            shared.group_members_moved(id, members);
        }
    }));
    let session = shared.new_mcast_face_session(producer.clone(), &membership, label.is_shm);
    let revised = Arc::new(Notify::new());
    // The meter of what the group delivers: the loop feeds it across re-joins, the registry
    // reads it for the session's snapshot and retires it when the face leaves.
    #[cfg(feature = "resource-snapshot")]
    let messages = Arc::new(wz_session_core::interval_meter::BuildIntervalMeter::new());
    let serve = serve_group_face(
        GroupFaceSpec {
            label: "capi multicast group",
            params,
            tick_ms: GROUP_TICK_MS,
            node_stats: None,
            membership: Some(&membership),
            // The group's events feed this one session's observer, which must tell two members'
            // declarations apart.
            scope_members: true,
            #[cfg(feature = "resource-snapshot")]
            messages: Some(messages.as_ref()),
            #[cfg(not(feature = "resource-snapshot"))]
            messages: None,
        },
        bind,
        GroupFaceSeams {
            on_event: |event: IterationEvent<'_, '_>| {
                crate::faces::dispatch_mcast_event(&session, event)
            },
            on_members: |_: &[Vec<u8>]| {},
            on_group_subs: |_: &[String]| {},
        },
        &producer,
        &mut stop,
        |joined: Result<(), &std::io::Error>| {
            match joined {
                Ok(()) => shared.mcast_face_up(
                    id,
                    crate::faces::McastFaceParts {
                        session: &session,
                        revised: &revised,
                        membership: &membership,
                        producer: &producer,
                        endpoint: label.endpoint,
                        is_shm: label.is_shm,
                        declarations: label.declarations,
                        slot: label.slot,
                        #[cfg(feature = "resource-snapshot")]
                        messages: &messages,
                    },
                ),
                Err(e) => log_open_failure(&format!("join {}", label.endpoint), e),
            }
            let _ = up.send(joined.is_ok());
        },
    );
    tokio::select! {
        _ = serve => {}
        _ = crate::faces::sweep_mcast_face(&session, &revised) => {}
    }
    shared.mcast_face_down(id);
}

/// The tick of a group face's loop: how often a quiet loop looks at its beacon, its lease
/// sweep and its stop. Shorter than any beacon interval an ABI advertises, so the beacon
/// leaves on its own schedule.
#[cfg(feature = "multicast-transport")]
const GROUP_TICK_MS: u64 = 50;

/// What the calling ABI, and the config it read, decide about the session being
/// opened — as distinct from where it connects.
///
/// Grouped rather than passed one by one, on the rule `DriveContext` states:
/// these three travel together by construction, each is a fact the two ABIs
/// answer differently, and a fourth parameter beside them was the one that took
/// [`open_blocking`] past clippy's limit. The alternative, an `#[allow]` on the
/// function, would be an escape hatch disabling the lint at the site it fired on.
pub struct OpenStance {
    /// The transmit model of the ABI calling this. The two ABIs this core serves
    /// transmit differently: a zenoh-c session puts onto zenoh's bounded queue
    /// and drops a droppable message after `wait_before_drop`
    /// ([`TxQueueConf::of_snapshot`]), while pico writes on the caller's thread and
    /// never drops for a full socket ([`TxQueueConf::pico_of_snapshot`]); either is
    /// built under [`Self::session_policy`].
    pub tx_queue: TxQueueConf,
    /// The batch size the session advertises at its handshake, dialled and accepted alike; see
    /// [`LinkTx`]. A zenoh-c session reads it from `transport/link/tx/batch_size` and a session
    /// whose config states none passes [`DEFAULT_BATCH_SIZE`]; zenoh-pico's ABI has no such key
    /// and passes the number its build states for pico's `BATCH_UNICAST_SIZE`.
    pub batch_size: u16,
    /// The lease the session advertises at its handshake, in milliseconds; see [`LinkTx`]. A
    /// zenoh-c session reads it from `transport/link/tx/lease` and one whose config states none
    /// passes [`DEFAULT_LEASE_MS`]; zenoh-pico's ABI passes the number its build states for pico's
    /// `Z_TRANSPORT_LEASE`.
    pub lease_ms: u64,
    /// How often the session's keepalive speaks on an idle link; see [`LinkTx`]. A zenoh-c
    /// session reads it from `transport/link/tx/keep_alive` (keepalives in its own lease) and one
    /// whose config states none passes [`KeepAliveConf::default`]; zenoh-pico's ABI passes the
    /// number its build states for pico's `Z_TRANSPORT_LEASE_EXPIRE_FACTOR`, which divides the
    /// adopted lease.
    pub keep_alive: KeepAliveConf,
    /// The width of the sequence numbers the session advertises at its handshake: the
    /// `sn-resolution` policy of [`Self::session_policy`] (`SessionPolicy::sn_resolution`),
    /// which is the 32 bits both zenoh and zenoh-pico advertise unless the snapshot states
    /// another. The two sides of a unicast session run the narrower of the two advertised widths.
    pub sn_resolution: SnResolution,
    /// What the session's links, unicast and every group's, rejoin from fragments; see
    /// [`LinkConf`]. A zenoh-c session reads it from `transport/link/rx/max_message_size` and one
    /// whose config states none passes [`LinkRxConf::default`]; zenoh-pico's ABI has no such key
    /// and passes the number its build states for pico's `FRAG_MAX_SIZE`.
    pub link_rx: LinkRxConf,
    /// How long an inbound link gets to complete its whole handshake and how many get it at
    /// once, for a session that listens: see [`AcceptBounds`]. A zenoh-c session reads them from
    /// `transport/unicast/accept_timeout` and `accept_pending`, upstream's defaults when its
    /// config states none; zenoh-pico's ABI passes the number its build states for pico's
    /// `Z_TRANSPORT_ACCEPT_TIMEOUT` with upstream's pending count.
    pub accept: AcceptBounds,
    /// What the session's links offer at their handshake, every dialled link and
    /// every accepted one alike: the other half of the same fact. A zenoh-c
    /// session offers what its config enables — QoS, and shared memory on the
    /// shared-memory build, are on by default upstream — while zenoh-pico
    /// negotiates none of them on unicast (its InitSyn carries the patch ext and
    /// nothing else, `vendor/zenoh-pico/src/protocol/codec/transport.c` @
    /// `z_result_t _z_init_encode(`) and passes [`SessionOffer::universal`]. It
    /// is a value the caller supplies rather than one this crate derives because
    /// the two ABIs read their configs through different keys.
    pub offer: SessionOffer,
    /// The id the config STATES, or `None` for a session that states none. Given
    /// for the same reason as `offer`: zenoh-c reads its `id` key and zenoh-pico
    /// its numeric one, each with its own refusals, and what reaches here is
    /// already a [`ConfiguredZid`], so this crate restates neither.
    pub zid: Option<ConfiguredZid>,
    /// Whether the session's read task runs from the start. zenoh-pico starts its
    /// executor in `z_open` only if the caller's `auto_start_read_task` is set
    /// (default true), and a zenoh-c session has no such switch, so it always
    /// passes true. False opens a session that connects or binds and then reads
    /// nothing until [`SessionState::start_read_task`]; see [`ReadGate`].
    pub start_read_task: bool,
    /// R3064 -- the node's `timestamping.enabled` map: which roles hold a clock. Read from the
    /// config by the ABI that reads configs (`ZenohConfigIngest::timestamping_enabled` in the
    /// runtime, for zenoh-c), and [`TimestampingEnabled::default`] (zenoh's shipped map: only a router
    /// stamps) for an ABI that has no such key, which is what every session was given before
    /// this field existed. The session builds ONE clock from it, for the role it dials as, and
    /// every session of the node shares that clock.
    pub timestamping: TimestampingEnabled,
    /// R3065 -- the shared-memory reader this session was opened over: its node's client
    /// storage, or `None` for the reader of the process (its global storage). It reaches the
    /// registry, which gives it to the plane and to every face session. The list its auth segment
    /// advertises is [`Self::offer`]'s, and the two are set together by [`Self::with_shm_clients`]
    /// so that a node never lists a protocol its reader cannot resolve.
    pub shm_clients: OpenShmClients,
    /// R3069 -- who runs the callbacks of a delivery the session makes to ITSELF; see
    /// [`SessionResources::local_delivery`]. zenoh-pico's ABI says [`LocalDeliveryDrain::DriveTask`]
    /// and zenoh-c's says [`LocalDeliveryDrain::Caller`].
    pub local_delivery: LocalDeliveryDrain,
    /// Whether the liveliness tokens of the session are told to its own liveliness subscribers
    /// and answer its own liveliness gets; see [`SessionResources::liveliness_to_self`].
    pub liveliness_to_self: bool,
    /// R3070 -- what the session does with multicast scouting, or `None` for a session that does
    /// not scout: zenoh-pico's ABI, whose scouting is a call a program makes, and a config that
    /// turned it off. A peer or router that has a plan dials what it finds beside its endpoints;
    /// a client with no endpoint scouts for the first node it can open to. A plan whose matcher
    /// is empty (a router's default) looks for nobody and is the same as `None`. A build without
    /// the `node-scouting` feature has no such field: it scouts for nothing.
    #[cfg(feature = "node-scouting")]
    pub scouting: Option<ScoutingPlan>,
    /// R3073 -- whether a face this node reaches as a north-bound peer is ended with the
    /// `DeclareFinal` of the initial interest; see [`SessionResources::initial_interest`].
    /// Both ABIs say `true`: zenoh-c's peer hat sends it to a peer it meets as a north-bound
    /// peer, and zenoh-pico's session sends it to every peer link it adds as a peer. The rule
    /// itself only sends from a peer to a peer, so a client session sends none either way.
    pub initial_interest: bool,
    /// How the session reads which reply keys a query accepts; see
    /// [`SessionResources::reply_keys`].
    pub reply_keys: wz_session_core::reply_acceptance::ReplyKeyDialect,
    /// R3074 -- how a peer or router session gossips, or `None` for one that does not: it tells
    /// a face it meets which nodes it knows and where they are, and dials the nodes it is told
    /// of ([`SessionResources::gossip`]). zenoh-c's ABI resolves it from its config (R3075: the
    /// four `scouting/gossip` keys a C session reads), which is zenoh's shipped policy when the
    /// config says nothing and `None` when it turns gossip off; zenoh-pico's says `None`, its
    /// peers being introduced by scouting alone. A client never gossips whatever this says.
    pub gossip: Option<GossipPolicy>,
    /// R3076 -- what an endpoint of `listen` that cannot be bound does to the open, which is
    /// upstream's `listen/exit_on_failure` and its default (`true`): with `false` that endpoint
    /// is skipped and the session listens on the others, or on nothing. R3089 -- and with
    /// `listen/timeout_ms` and `listen/retry` how long and how often it is tried first. zenoh-c's
    /// ABI reads them from its config; zenoh-pico's says [`ListenPhase::SHIPPED`], its listener
    /// being one endpoint whose failure has always failed the open at the first attempt.
    pub listen_phase: ListenPhase,
    /// Where the faces of the session are driven: zenoh-pico's ABI says [`FaceDrive::Serial`],
    /// its callbacks all running on its one read task, and zenoh-c's says
    /// [`FaceDrive::PerFace`], its callbacks being concurrent across links.
    pub face_drive: FaceDrive,
    /// What the node's config asks of the peers it accepts ([`SessionResources::auth`]):
    /// zenoh-c's ABI resolves it from `transport/auth/usrpwd/dictionary_file`, and `None` is a
    /// node that authenticates nobody. zenoh-pico's ABI carries no such key and says `None`.
    pub auth: Option<crate::node_auth::NodeAuth>,
    /// The traffic policy the node's config states ([`SessionResources::policy`]): zenoh-c's ABI
    /// compiles `access_control`, `low_pass_filter` and `downsampling` into it, and an inert
    /// policy is a node that states none. zenoh-pico's ABI reads no such keys and says inert.
    pub policy: crate::node_policy::NodePolicy,
    /// The prefix the session's keys carry on the wire (`namespace`), which every link it dials
    /// and every link it accepts is made in. `None` is a session whose keys
    /// are the wire's. A build without `routing-namespace` has no decorator to install one with,
    /// and an open that is handed a prefix it cannot install fails ([`OpenError::DriveFailed`]).
    pub namespace: Option<String>,
    /// How the node keeps its south apart (`gateway/south`). Only a node that forwards between
    /// its faces has a south to partition (`router_node`); the registry of faces holds the
    /// value and places nothing by it.
    pub gateway_south: wz_session_core::region_partition::SouthPartition,
    /// Open-debt item 913 — the multicast groups the session joins, each one face to every
    /// member beside the unicast ones, bound before the open answers. The calling ABI decides
    /// which of its endpoints names a group and what the group's beacon advertises; empty for
    /// a session that joins none. A build without the `multicast-transport` feature refuses
    /// an open that names one.
    pub groups: Vec<GroupJoin>,
    /// What the session applies itself above its links: the QoS of its publications per key,
    /// when the shared-memory subsystem is made, and which payloads are copied into shared memory
    /// ([`SessionDefaults`](crate::session_defaults::SessionDefaults)). zenoh-c's ABI and the Rust
    /// API compile it from their configuration; zenoh-pico's reads no such keys and says the
    /// default, which applies nothing.
    pub session_defaults: crate::session_defaults::SessionDefaults,
    /// The time base the program supplies (`time-base`): the session's clock reads and waits on
    /// it in place of the system's, and the session holds it for as long as it runs. `None` times
    /// the session by the system's clock. The calling ABI's, not the document's: a plan leaves it
    /// `None`.
    #[cfg(feature = "time-base")]
    pub time_base: Option<wz_runtime_tokio::time_base::TimeBaseHold>,
    /// The snapshot of the policies the session runs under, resolved once by the open that
    /// created it (`open_plan::resolve_snapshot` for a plan, the ABI's own open otherwise). Every
    /// session, link and face the open makes is handed it; none reads the build.
    pub session_policy: SessionPolicy,
    /// The snapshot of the session limits, resolved by the same open and handed to the same
    /// sessions as [`Self::session_policy`]: their tables read their bounds here.
    pub session_limits: wz_session_core::limits::SessionLimits,
    /// The snapshot of the node's runtime limits, resolved by the same open: the node a router
    /// or forwarding peer open runs reads its limits here, the directory of the locators it dials
    /// from among them.
    pub runtime_limits: wz_session_core::limits::RuntimeLimits,
    /// What every session of the node holds a key it declares to before a face is told it, its
    /// local plane's and each face's alike: the calling ABI states it. zenoh-c's ABI and the Rust
    /// API state [`OutboundKeyGate::Canon`], as zenoh refuses a key not in canon form where it is
    /// made; zenoh-pico's ABI states its session's `outbound-key-canon` policy
    /// ([`OutboundKeyGate::of_policy`]), off as zenoh-pico sends the text its key holds.
    pub key_gate: OutboundKeyGate,
    /// The most gets of each kind the session holds pending at once, which the calling ABI states:
    /// zenoh-pico's ABI the session's limits within the build's values, as the cooperative engine
    /// bounds them ([`crate::pending_gets::PendingGetBounds::of_limits`]), zenoh's API none.
    pub pending_gets: crate::pending_gets::PendingGetBounds,
    /// The transport the program supplies, which carries every link the session dials or listens
    /// on in place of the system's sockets; `None` opens on the sockets the locators name. A
    /// locator the transport does not carry fails the open as a scheme this build does not know.
    #[cfg(feature = "app-transport")]
    pub app_transport: Option<Arc<wz_runtime_tokio::app_link::AppTransport>>,
    /// The layer of each link kind the session dials and binds (`transport/link/tcp`,
    /// `transport/link/tls`), under every endpoint's own keys of its kind, as upstream's manager
    /// lays an endpoint's parameters over its kind's. Empty for a session whose endpoints alone
    /// decide.
    pub link_defaults: LinkDefaults,
}

/// The transport the program supplies, as the dial and listen roles carry it: the stance's
/// [`OpenStance::app_transport`] as the session opens its links over it, held to the session's
/// limits, in a build with the `app-transport` feature, and nothing in one without, so a session
/// of that build holds no field for it.
#[cfg(feature = "app-transport")]
type AppSlot = Option<wz_runtime_tokio::app_link::SessionTransport>;
/// See the alias of the same name: a build without the feature carries no transport.
#[cfg(not(feature = "app-transport"))]
#[derive(Clone, Debug)]
struct AppSlot;

/// The slot of a role that carries no program transport, in either build: the one spelling a
/// role written for both uses, so neither build constructs the other's shape. Its readers are the
/// router node, which binds over the system's sockets alone, and the scouting tests, which build
/// only with `node-scouting` (a test build without it has no reader, and the constant would be
/// dead).
#[cfg(all(
    feature = "app-transport",
    any(feature = "router-node", all(test, feature = "node-scouting"))
))]
const NO_APP: AppSlot = None;
/// See the constant of the same name.
#[cfg(all(
    not(feature = "app-transport"),
    any(feature = "router-node", all(test, feature = "node-scouting"))
))]
const NO_APP: AppSlot = AppSlot;

/// `cfg` dialling over the program's transport when the session has one.
#[cfg(feature = "app-transport")]
fn dial_over(cfg: DialConfig, app: &AppSlot) -> DialConfig {
    match app {
        Some(app) => cfg.with_app_transport(app.clone()),
        None => cfg,
    }
}

/// `cfg` as it is: a build without the feature has no transport to dial over.
#[cfg(not(feature = "app-transport"))]
fn dial_over(cfg: DialConfig, _app: &AppSlot) -> DialConfig {
    cfg
}

/// `cfg` listening over the program's transport when the session has one.
#[cfg(all(feature = "peer", feature = "app-transport"))]
fn accept_over(cfg: AcceptConfig, app: &AppSlot) -> AcceptConfig {
    match app {
        Some(app) => cfg.with_app_transport(app.clone()),
        None => cfg,
    }
}

/// `cfg` as it is: a build without the feature has no transport to listen over.
#[cfg(all(feature = "peer", not(feature = "app-transport")))]
fn accept_over(cfg: AcceptConfig, _app: &AppSlot) -> AcceptConfig {
    cfg
}

/// Open-debt item 913 — the multicast groups a session joins, as the calling ABI states them:
/// the port's (`wz_capi_port::group`), which the cooperative engine reads too, so the two
/// engines judge a group by one set of rules. Named here as well, where the open's types are.
pub use wz_capi_port::group::{GroupDeclarations, GroupJoin, GroupProfile};

#[cfg(feature = "session-extshm")]
impl OpenStance {
    /// This stance for a session opened over the client `storage`: the reader is the storage's,
    /// and the protocols the offer advertises are exactly the storage's. `Err` when the storage
    /// names more protocols than an auth segment has slots for.
    pub fn with_shm_clients(
        mut self,
        storage: Arc<wz_shm_host::shm_reader::ShmClientStorage>,
    ) -> Result<Self, wz_shm_host::shm_reader::TooManyShmProtocols> {
        self.offer = self
            .offer
            .with_shm_protocols(wz_shm_host::shm_reader::advertised(&storage)?);
        self.shm_clients = Some(crate::faces::ShmReader::Clients(storage));
        Ok(self)
    }

    /// This stance for a session whose shared-memory reader is the host's own: `make` builds the
    /// resolver of each session. The offer lists the default protocols (POSIX alone), so the
    /// resolver must read POSIX chunks; a host that reads others supplies a client storage
    /// ([`Self::with_shm_clients`]) instead.
    pub fn with_shm_resolver(
        mut self,
        make: Arc<
            dyn Fn() -> Box<dyn wz_session_core::extshm::ShmResolver + Send + Sync> + Send + Sync,
        >,
    ) -> Self {
        self.shm_clients = Some(crate::faces::ShmReader::Host(make));
        self
    }
}

/// The threads that each drive one face.
static FACE: ThreadRole = ThreadRole::new("zext-face");

/// The stack, in bytes, of the thread a session's drive runs on.
///
/// The thread's stack is the one thing about it the host chooses and not the platform: a thread
/// spawned with no size gets 2 MiB (Linux and macOS) or 1 MiB (Windows), and everything the
/// session does on it, accepting a face, running its handshake, taking in what it sends and
/// answering it, is polled on that stack. An unoptimised build gives those futures frames of
/// tens of KiB each, and a topology list a node is told of (gossip, R3074) is built and read
/// through bounded containers the codec holds inline, which is a frame of its own on top of
/// them. MEASURED on Linux, debug, with the three C ABI crates built together (so that one
/// feature set serves them all): with every listening peer gossiping, 2 MiB aborts with
/// this thread's stack overflowed in eight test binaries and 3 MiB passes,
/// where the same tests pass at 2 MiB with the node told not to gossip. Windows' debug codegen spends more per frame
/// than Linux's, which is why the demo, which polls the same futures on a thread of its own,
/// states 16 MiB for every host (`DEMO_STACK_BYTES`), and so does this: the budget is the
/// session's, the same on every host, and the pages are reserved and not touched until used.
const DRIVE_THREAD_STACK_BYTES: usize = 16 * 1024 * 1024;

/// How many worker threads a session's runtime has. They run the socket reactor, the writers and
/// the control tasks (a dial and its waiting); a face's own drive, and so its callbacks, runs on
/// a thread of its own under [`FaceDrive::PerFace`] and not here, so this is not the node's
/// receive parallelism.
///
/// Two by default, which is what the reactor and the writers of a node of a few links need; a
/// runtime is made PER session and a program may open many. `WZ_CAPI_WORKER_THREADS` raises it
/// for a node whose writers are the limit.
///
/// A session driven serially ([`FaceDrive::Serial`]) has no workers unless that variable is
/// set: its runtime is the drive thread's alone ([`open_blocking`]).
fn drive_workers() -> usize {
    std::env::var("WZ_CAPI_WORKER_THREADS")
        .ok()
        .and_then(|text| text.parse::<usize>().ok())
        .filter(|workers| *workers >= 1)
        .unwrap_or(2)
}

/// Whether a session's runtime is the drive thread's alone: a serial drive, in a build with the
/// `serial-drive-own-thread` feature, whose node did not ask for workers by name.
fn drive_runs_on_its_own_thread(drive: FaceDrive, workers_requested: bool) -> bool {
    cfg!(feature = "serial-drive-own-thread")
        && matches!(drive, FaceDrive::Serial)
        && !workers_requested
}

/// How long a read that would wait keeps reading its socket before it sleeps, for the nodes of
/// this process: `WZ_CAPI_RX_BUSY_POLL_US` when it is set (zero turns it off), else what the
/// build says, which is [`RX_BUSY_POLL_BUILD_US`] under the `rx-busy-poll` feature and nothing
/// without it. Busy-polling takes a reply that comes back inside the budget on a core that
/// never went idle. A spin that finds nothing makes the next reads skip theirs (see
/// `link_pipeline::SpinGate`), so the budget's CPU time is paid by a link that is in a round
/// trip and by almost no other.
fn rx_busy_poll_budget(configured: Option<&str>) -> Duration {
    let micros = configured
        .and_then(|text| text.trim().parse::<u64>().ok())
        .unwrap_or(if cfg!(feature = "rx-busy-poll") {
            RX_BUSY_POLL_BUILD_US
        } else {
            0
        });
    Duration::from_micros(micros)
}

/// The budget a build with the `rx-busy-poll` feature polls for. Measured on a pinned loopback
/// round trip of 8 bytes: 30, 50 and 100 us all gave the same median (13-14 us) and 99th
/// percentile (17 us), 10 us left the median at 15 us, so the middle of the plateau is taken. The
/// budget is only spent in full by a spin that finds nothing, and the gate then backs off.
const RX_BUSY_POLL_BUILD_US: u64 = 50;

/// Open a session: spawn the drive thread and wait for the role's open
/// outcome. For `connect` that is the settled handshake; for `listen` it is
/// only the bind.
///
/// R3067 -- the roles are a SET: `connect` and `listen` together are a peer
/// that dials and accepts (its listener bound first, then its dials, the open
/// outcome that of the dials), and neither is a session that delivers only to
/// itself. A client stated with both binds its listener and serves nothing on
/// it, which is what the real library opens it as.
///
/// `dial_phase` decides how long the `connect` role keeps trying before it
/// reports the failure; the `listen` role does not read it. `stance` is what the
/// calling ABI decides about the session itself: see [`OpenStance`].
pub fn open_blocking(
    connect: Vec<String>,
    listen: Vec<String>,
    tls: SessionTls,
    dial_whatami: WhatAmI,
    dial_phase: DialPhase,
    stance: OpenStance,
) -> Result<SessionState, OpenError> {
    let OpenStance {
        tx_queue,
        batch_size,
        lease_ms,
        keep_alive,
        sn_resolution,
        link_rx,
        accept,
        offer,
        zid,
        start_read_task,
        timestamping,
        shm_clients,
        local_delivery,
        liveliness_to_self,
        #[cfg(feature = "node-scouting")]
        scouting,
        initial_interest,
        reply_keys,
        #[cfg(feature = "peer")]
        gossip,
        #[cfg(feature = "peer")]
        listen_phase,
        face_drive,
        auth,
        policy,
        namespace,
        groups,
        session_defaults,
        #[cfg(feature = "time-base")]
        time_base,
        session_policy,
        session_limits,
        runtime_limits,
        key_gate,
        pending_gets,
        #[cfg(feature = "app-transport")]
        app_transport,
        link_defaults,
        ..
    } = stance;
    let links = SessionLinks {
        tls,
        layer: link_defaults,
        keepalive: session_policy.tcp_keepalive(),
    };
    #[cfg(feature = "app-transport")]
    let app: AppSlot = app_transport.map(|transport| {
        wz_runtime_tokio::app_link::SessionTransport::new(transport, &session_limits)
    });
    #[cfg(not(feature = "app-transport"))]
    let app = AppSlot;
    // The prefix as the decorator takes it. The plan validated the text, so a text that does not
    // convert here came from a caller that built its stance by hand; the open fails with it, and
    // so does a build that has no decorator to install one with, and neither is run unprefixed.
    // Its keys are drawn here, once for the node, of the source its sessions draw of; a source
    // that gives none fails the open as a zid it cannot draw does.
    #[cfg(feature = "routing-namespace")]
    let namespace = match namespace
        .as_deref()
        .map(wz_session_core::keyexpr_prefix::OwnedNonWildKeyExpr::new)
    {
        None => None,
        Some(Ok(prefix)) => {
            match wz_session_core::namespace::Namespace::draw(prefix, &mut OsEntropy) {
                Ok(namespace) => Some(namespace),
                Err(error) => {
                    log_open_failure("namespace", &error);
                    return Err(OpenError::DriveFailed);
                }
            }
        }
        Some(Err(error)) => {
            log_open_failure("namespace", &error);
            return Err(OpenError::DriveFailed);
        }
    };
    // Without the decorator the plan has already refused a document that states a namespace
    // (`OpenRefusal::Namespace`), so a stance that carries one was built by hand. That is a
    // programmer's error, and it is asserted and not branched on: a branch here moved the
    // inlining of this function and grew every image of the C ABIs by about seven kilobytes
    // (measured, `pico-client-small` 1,513,660 -> 1,520,432), for a case no document reaches.
    #[cfg(not(feature = "routing-namespace"))]
    debug_assert!(
        namespace.is_none(),
        "a namespace reached an open of a build that has no decorator to install it"
    );
    // A build without the transport has no group to join, and a session that was asked to
    // join one is not opened as one that joins none.
    #[cfg(not(feature = "multicast-transport"))]
    if !groups.is_empty() {
        log_open_failure("groups", &"this build has no multicast transport");
        return Err(OpenError::DriveFailed);
    }
    // R3070 -- a session that scouts for nodes to connect to dials them with the dial role,
    // whether or not it was also told an endpoint, so the plan decides the route alongside the
    // endpoints: a router's empty one scouts for nobody and routes as before.
    #[cfg(feature = "node-scouting")]
    let scouts = scouting.as_ref().is_some_and(ScoutingPlan::scouts);
    #[cfg(not(feature = "node-scouting"))]
    let scouts = false;
    // A build without the `peer` feature is the client's: it opens to the endpoints it is told
    // of (or finds its router, with `scout`), and has no listener, no accept loop and no role
    // but the client's to open as. A config that asks for more is refused here, before any
    // thread or socket exists, and not run as the client it is not.
    #[cfg(not(feature = "peer"))]
    if !listen.is_empty() || dial_whatami != WhatAmI::Client || (connect.is_empty() && !scouts) {
        return Err(OpenError::DriveFailed);
    }
    let link_conf = LinkConf {
        tx: LinkTx {
            queue: tx_queue,
            batch_size,
            lease_ms,
            keep_alive,
            sn_resolution,
        },
        rx: link_rx,
        accept,
        policy: session_policy,
        limits: session_limits,
        key_gate,
    };
    // The session's clock, which every face, its drive loop and its lease read: the program's time
    // base when the defaults name one, held by the session's state for as long as it runs, and the
    // system's otherwise.
    #[cfg(feature = "time-base")]
    let clock = match &time_base {
        Some(time_base) => TokioTime::on_time_base(time_base.time()),
        None => TokioTime::new(),
    };
    #[cfg(not(feature = "time-base"))]
    let clock = TokioTime::new();
    // R3074 -- where the nodes a peer is told of are posted. Made here because both ends are
    // needed before the drive thread starts: the registry's plane holds the sender, and the
    // role that dials holds the receiver.
    #[cfg(feature = "peer")]
    let (dial_tx, dial_rx) = tokio::sync::mpsc::unbounded_channel();
    #[cfg(feature = "peer")]
    let gossip = gossip.filter(|_| dial_whatami != WhatAmI::Client);
    #[cfg(feature = "peer")]
    let gossiping = gossip.is_some();
    // Fixed here, on the CALLING thread, so `SessionState` can hand it to
    // `z_info_zid` and the INIT cannot disagree with it — see the field doc.
    // A stated zid is the session's whatever the policy says; an unstated one is drawn at random
    // (upstream's), or derived from the node's own address and its listeners under
    // `zid-derivation = address-ports`.
    let (zid, wire_zid) = open_zids(
        zid,
        &session_policy,
        &listen,
        session_defaults.owned_address,
    )?;
    // R3064 -- the node's clock, built ONCE here from the identity just fixed and the role the
    // session plays, and handed to the registry, which installs a clone on its plane and on every
    // face session it makes. `None` inside when the config does not enable timestamping for this
    // role, which is zenoh's own answer (`enabled().get(whatami)`) and the shipped one for a peer
    // or client. Its `clock-quality-stamping` policy is the snapshot the open resolved, and its bound
    // is the node's runtime limits the same open resolved.
    let node_hlc = NodeHlc::for_node_by(
        &wire_zid,
        dial_whatami,
        timestamping,
        &session_policy,
        &runtime_limits,
    );
    // A bound `UHLC_MAX_DELTA_MS` states that the clock does not honour leaves the node without
    // the clock it was to have; the open fails with the reason rather than run a session that
    // stamps nothing, as upstream's node does not start on such a value.
    refuse_a_refused_clock(&node_hlc)?;
    // The key ids every node shares and the form of each face, from the endpoints in the order
    // the faces are numbered by. A form the session cannot honour (`shared` with no dictionary,
    // an endpoint stated twice), or a dictionary past the session's limit, fails the open before
    // any thread or socket exists.
    #[cfg(feature = "shared-key-ids")]
    let key_ids = match crate::faces::KeyIdPlan::new(
        &session_defaults.key_ids,
        &session_policy,
        &session_limits,
        &connect,
        &listen,
    ) {
        Ok(plan) => plan,
        Err(refused) => {
            log_open_failure("key-wire form", &refused);
            return Err(OpenError::DriveFailed);
        }
    };
    // A build without the dictionary names keys as upstream does and no other way, so a session
    // told to name them otherwise is not opened as if it had not been told.
    #[cfg(not(feature = "shared-key-ids"))]
    if session_policy.key_wire_form() != wz_session_core::policy::KeyWireForm::Declared {
        log_open_failure(
            "key-wire form",
            &"a build without the shared-key-ids capability names keys as `declared` only",
        );
        return Err(OpenError::DriveFailed);
    }
    // Nor does it leave the key expressions out of a liveliness interest, which needs the shared
    // form on every link.
    #[cfg(not(feature = "shared-key-ids"))]
    if !session_policy
        .liveliness_interest_keyexprs()
        .admitted(false)
    {
        log_open_failure(
            "liveliness-interest-keyexprs",
            &"`omit` needs the shared-key-ids capability and the `shared` key-wire form",
        );
        return Err(OpenError::DriveFailed);
    }
    // R311y820 — one line below the mint, and fallible for the same reason:
    // both need OS entropy and neither has an honest constant to fall back to.
    let shared = Arc::new(
        SharedSession::new_with_resources(
            clock,
            wire_zid,
            SessionResources {
                node_hlc,
                shm_clients,
                local_delivery,
                liveliness_to_self,
                initial_interest,
                reply_keys,
                #[cfg(feature = "peer")]
                gossip: gossip.map(|policy| GossipSetup {
                    whatami: dial_whatami,
                    policy,
                    dials: dial_tx.clone(),
                }),
                auth,
                policy,
                #[cfg(feature = "routing-namespace")]
                namespace,
                aggregation: session_defaults.aggregation.clone(),
                session_policy,
                session_limits,
                key_gate,
                #[cfg(feature = "shared-key-ids")]
                key_ids,
                pending_gets,
            },
        )
        .map_err(|_| OpenError::DriveFailed)?,
    );
    let shutdown = Arc::new(Notify::new());
    // The node's own closed latch, not a new one: every entity holding `shared` reads it.
    let stop = shared.closed_latch();
    let (tx, rx) = handoff::<Result<(), OpenError>>();

    let drive_shared = shared.clone();
    let drive_shutdown = shutdown.clone();
    let drive_stop = stop.clone();
    let read_gate = Arc::new(ReadGate::new(start_read_task).with_face_drive(face_drive));
    let drive_gate = read_gate.clone();

    // One dedicated multi-thread runtime PER session, owned by its driver
    // thread: the `block_on` future need not be `Send` (the control plane, the
    // accept loops and the local plane, stay on it), while the socket writer
    // tasks and the I/O reactor run on the runtime's worker threads. The DRIVE OF
    // EACH FACE runs on the drive thread under `FaceDrive::Serial` and on a thread
    // of its own under `FaceDrive::PerFace` ([`run_on_own_thread`]), never on a
    // worker: a pool cannot keep a blocked callback from holding the face beside
    // it. A shared runtime driven by two `block_on`s starved the concurrent
    // handshake (the acceptor timed out into a pre-Established Terminal);
    // per-session isolation lets each session drive its own links.
    //
    // The workers carry the stack of the drive thread, because the control tasks they
    // run (a dial's handshake) poll the same futures (see [`DRIVE_THREAD_STACK_BYTES`]).
    wz_runtime_tokio::link_pipeline::set_rx_busy_poll(rx_busy_poll_budget(
        std::env::var("WZ_CAPI_RX_BUSY_POLL_US").ok().as_deref(),
    ));
    // Taken on the opener's thread: the drive thread runs the whole session inside it.
    let opener = CallerSpan::current();
    static DRIVE: ThreadRole = ThreadRole::new("zext-drive");
    static WORKERS: ThreadRole = ThreadRole::new("zext-worker");
    let handle = DRIVE
        .builder()
        .stack_size(DRIVE_THREAD_STACK_BYTES)
        .spawn(move || {
            // A serial drive runs every face, and its callbacks, on this thread, and with its
            // reactor and clock on workers beside it each message is a thread hop (the worker
            // finds the socket readable and wakes this thread through a futex): a request and
            // its reply paid two, about 2 µs each, and the idle wake of a sleeping thread
            // besides. So it gets a runtime of this thread alone, which sleeps in its own
            // wait and reads when the socket is readable. A node that states how many
            // workers it wants (`WZ_CAPI_WORKER_THREADS`) gets them.
            let single = drive_runs_on_its_own_thread(
                drive_gate.face_drive(),
                std::env::var_os("WZ_CAPI_WORKER_THREADS").is_some(),
            );
            let built = if single {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
            } else {
                tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(drive_workers())
                    .thread_stack_size(DRIVE_THREAD_STACK_BYTES)
                    .enable_all()
                    .thread_name_fn(|| WORKERS.next_name())
                    .build()
            };
            let rt = match built {
                Ok(rt) => rt,
                Err(_) => {
                    let _ = tx.send(Err(OpenError::DriveFailed));
                    return;
                }
            };
            // Open-debt item 913 — the groups, joined on this thread before the role reports
            // the open and served beside it ([`serve_beside_groups`]).
            #[cfg(feature = "multicast-transport")]
            let group_setup = GroupSetup {
                joins: groups,
                shared: drive_shared.clone(),
                zid: wire_zid,
                whatami: dial_whatami,
                tx_queue: link_conf.tx.queue,
                link_rx: link_conf.rx,
                policy: link_conf.policy,
                limits: link_conf.limits,
                opened: tx.clone(),
                app: app.clone(),
            };
            let ctx = DriveContext {
                zid: wire_zid,
                shared: drive_shared,
                tx,
                shutdown: drive_shutdown,
                stop: drive_stop,
                clock,
                link_conf,
                offer,
                gate: drive_gate.clone(),
                #[cfg(feature = "node-scouting")]
                scouting,
                #[cfg(feature = "peer")]
                dials: (dial_tx, dial_rx),
                #[cfg(feature = "peer")]
                gossiping,
                #[cfg(feature = "peer")]
                listen_phase,
                app,
            };
            // R3074 -- and a listener that gossips is a peer that dials what it is told of, so
            // it takes the dial role as one that scouts does. A session that gossips with no
            // listener and nothing to connect to has nobody to be told of by, and stays alone.
            #[cfg(feature = "peer")]
            let gossips_with_a_listener = ctx.gossiping && !listen.is_empty();
            // Polled only while the read task may run ([`Pausable`]): a stopped
            // task is a session nobody is driving, which is what pico's is.
            #[cfg(feature = "peer")]
            opener.in_scope(|| {
                rt.block_on(Pausable::new(drive_gate, async move {
                    let role = async move {
                        if !connect.is_empty() || scouts || gossips_with_a_listener {
                            drive_dial(connect, listen, dial_whatami, links, dial_phase, ctx).await;
                        } else if !listen.is_empty() {
                            drive_listen(listen, links, dial_whatami, ctx).await;
                        } else {
                            // R3067 -- no endpoint: a session alone, as zenoh starts one.
                            // Whether a config MAY open without one is the calling ABI's
                            // decision (a client may not, and a peer that scouts reaches
                            // others through it), so it is asked there, not here.
                            drive_idle(dial_whatami, ctx).await;
                        }
                    };
                    #[cfg(feature = "multicast-transport")]
                    serve_beside_groups(group_setup, role).await;
                    #[cfg(not(feature = "multicast-transport"))]
                    role.await;
                }))
            });
            // The client's build has the one role, and `open_blocking` has refused any config
            // that has nothing to dial or find.
            #[cfg(not(feature = "peer"))]
            opener.in_scope(|| {
                rt.block_on(Pausable::new(
                    drive_gate,
                    drive_dial(connect, dial_whatami, links, dial_phase, ctx),
                ))
            });
            // `rt` is dropped here, after the drive loop has returned.
        })
        .map_err(|_| OpenError::DriveFailed)?;

    match rx.recv() {
        Ok(Ok(())) => {
            // Upstream makes the subsystem at the end of an open that succeeded.
            crate::session_defaults::init_shared_memory(session_defaults.shm_init);
            Ok(SessionState {
                shared,
                zid,
                shutdown,
                stop,
                driver: StdMutex::new(Some(handle)),
                abi_extension: wz_platform::os::OnceLock::new(),
                read_gate,
                session_defaults,
                #[cfg(feature = "time-base")]
                _time_base: time_base,
            })
        }
        // Open failed (bind / link / handshake error), and the drive role said why. Join the
        // finished thread and report.
        Ok(Err(cause)) => {
            let _ = handle.join();
            Err(cause)
        }
        // The drive thread returned without saying.
        Err(_) => {
            let _ = handle.join();
            Err(OpenError::DriveFailed)
        }
    }
}

// A router node: the router data plane run as a session a program holds, which is not the
// registry of faces the other roles are (see the module).
#[cfg(feature = "router-node")]
mod router_node;
#[cfg(feature = "router-node")]
pub(crate) use router_node::{open_router_blocking, refused_ask as router_refused_ask};
#[cfg(feature = "router-node")]
pub use router_node::{
    FinalHandler, KeyHandler, LivelinessHandler, LocalLiveliness, MatchHandler, NodeRole,
    PeriodicJob, ReplyHandler, ReplyIngress, RouterHeld, RouterQueryHolder, RouterState,
};

#[cfg(test)]
mod tests {
    use super::*;

    /// A thread that steps its own face is held by a stopped read task as a gated future is: the
    /// stop returns once the thread is held, the thread passes nothing while the task is stopped,
    /// and it passes again once the task is started. Ordered by the gate's own handshakes (the
    /// stop waits for the thread's park, the thread reports each pass), with no sleep. Red on a
    /// hold that lets the thread pass while the task is stopped, or one whose place in the gate
    /// never parks (the stop would not return).
    #[cfg(unix)]
    #[test]
    fn a_stopped_read_task_holds_a_face_its_own_thread_steps() {
        struct Unpark(std::thread::Thread);
        impl std::task::Wake for Unpark {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }
        let gate = Arc::new(ReadGate::new(true));
        gate.mark_opened();
        let done = Arc::new(AtomicBool::new(false));
        let (passes_tx, passes) = mpsc::channel::<()>();
        let stepping = std::thread::spawn({
            let (gate, done) = (gate.clone(), done.clone());
            move || {
                let wake = Waker::from(Arc::new(Unpark(std::thread::current())));
                let mut registered = None;
                while !done.load(Ordering::SeqCst) {
                    gate.hold_while_stopped(&mut registered, &wake);
                    let _ = passes_tx.send(());
                    std::thread::park();
                }
                gate.leave(registered);
            }
        });
        passes
            .recv()
            .expect("the thread passes while the task runs");
        gate.stop()
            .expect("a stop from outside the session's threads");
        while passes.try_recv().is_ok() {}
        assert!(
            passes.try_recv().is_err(),
            "nothing passes while the task is stopped"
        );
        gate.start()
            .expect("a start from outside the session's threads");
        passes
            .recv()
            .expect("the thread passes once the task is started");
        done.store(true, Ordering::SeqCst);
        stepping.thread().unpark();
        stepping.join().expect("the thread ends");
    }

    /// Both halves of what the links are told reach the parameters every role mints, the
    /// receive half included: it was `LinkRxConf::default()` there whatever the ABI passed. So
    /// does the outbound key gate the calling ABI states, here zenoh-pico's `AsHeld` and not
    /// zenoh's `Canon`.
    #[test]
    fn the_parameters_a_session_is_given_carry_both_halves_of_its_link() {
        let stated = LinkConf {
            tx: LinkTx {
                queue: TxQueueConf::pico_of_snapshot(
                    &SessionPolicy::defaults(),
                    &wz_session_core::limits::SessionLimits::BUILD,
                ),
                batch_size: 2048,
                lease_ms: 4000,
                keep_alive: KeepAliveConf::ZENOH,
                sn_resolution: SnResolution::Bits8,
            },
            rx: LinkRxConf {
                buffer_size: 4 * 65_535,
                max_message_size: 4096,
                ..LinkRxConf::default()
            },
            accept: AcceptBounds::default(),
            policy: SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
            limits: SessionLimits::BUILD,
            key_gate: OutboundKeyGate::AsHeld,
        };
        let params = init_params(WhatAmI::Client, [0xC1; 4].into(), stated).expect("entropy");
        assert_eq!(params.seq_num_res, SnResolution::Bits8);
        assert_eq!(params.batch_size, 2048);
        assert_eq!(params.lease_ms, 4000);
        assert_eq!(params.keep_alive, KeepAliveConf::ZENOH);
        assert_eq!(params.link_rx, stated.rx);
        assert_eq!(params.key_gate, OutboundKeyGate::AsHeld);
        // Control: the defaults are other values, so the equalities above are the stated ones
        // reaching the parameters and not defaults both sides share.
        assert_ne!(stated.rx, LinkRxConf::default());
        assert_ne!(stated.tx.keep_alive, KeepAliveConf::default());
    }

    /// The parameters every role mints carry the snapshot its links were handed, not the build's.
    #[test]
    fn the_parameters_a_session_is_given_carry_the_snapshot_of_its_links() {
        use wz_runtime_tokio::policy::CrossingLinks;
        let build = SessionPolicy::defaults();
        let other = match build.crossing_links() {
            CrossingLinks::TieByZid => CrossingLinks::KeepEach,
            CrossingLinks::KeepEach => CrossingLinks::TieByZid,
        };
        let mut handed = SessionPolicy::defaults();
        if handed.select_crossing_links(other).is_err() {
            // The build allows one value: there is no other snapshot to hand.
            return;
        }
        let link_conf = LinkConf {
            tx: LinkTx {
                queue: TxQueueConf::of_snapshot(
                    &handed,
                    &wz_session_core::limits::SessionLimits::BUILD,
                ),
                batch_size: DEFAULT_BATCH_SIZE,
                lease_ms: DEFAULT_LEASE_MS,
                keep_alive: KeepAliveConf::default(),
                sn_resolution: handed.sn_resolution(),
            },
            rx: LinkRxConf::default(),
            accept: AcceptBounds::default(),
            policy: handed,
            limits: SessionLimits::BUILD,
            key_gate: OutboundKeyGate::Canon,
        };
        let params = init_params(WhatAmI::Peer, [0xC2; 4].into(), link_conf).expect("entropy");
        assert_eq!(params.policy, handed);
        assert_ne!(
            params.policy, build,
            "the handed snapshot is not the build's"
        );
    }

    /// The parameters every role mints carry the session limits its links were handed, not the
    /// build's.
    #[test]
    fn the_parameters_a_session_is_given_carry_the_limits_of_its_links() {
        use wz_session_core::limit_binding::{LimitSpec, Quota};
        use wz_session_core::limits::MaxSubscriptions;
        let mut handed = SessionLimits::BUILD;
        if handed.select_max_subscriptions(Quota::at_most(2)).is_err() {
            // The build allows one value: there is no other snapshot to hand.
            assert!(MaxSubscriptions::DOMAIN.is_singleton());
            return;
        }
        let link_conf = LinkConf {
            tx: LinkTx {
                queue: TxQueueConf::of_snapshot(
                    &SessionPolicy::defaults(),
                    &wz_session_core::limits::SessionLimits::BUILD,
                ),
                batch_size: DEFAULT_BATCH_SIZE,
                lease_ms: DEFAULT_LEASE_MS,
                keep_alive: KeepAliveConf::default(),
                sn_resolution: SnResolution::default(),
            },
            rx: LinkRxConf::default(),
            accept: AcceptBounds::default(),
            policy: SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
            limits: handed,
            key_gate: OutboundKeyGate::Canon,
        };
        let params = init_params(WhatAmI::Peer, [0xC3; 4].into(), link_conf).expect("entropy");
        assert_eq!(params.limits, handed);
        assert_eq!(params.limits.max_subscriptions(), Quota::at_most(2));
        assert_ne!(
            params.limits,
            SessionLimits::BUILD,
            "the handed snapshot is not the build's"
        );
    }

    /// A face of a per-face node is polled on a thread with a reactor of its own, so an accepted
    /// face gives its socket to that reactor; a serial node polls its faces on the drive thread,
    /// in the runtime the faces were accepted in, and keeps them registered there.
    #[cfg(feature = "peer")]
    #[test]
    fn only_a_per_face_node_moves_an_accepted_faces_socket_to_the_faces_thread() {
        let gate = Arc::new(ReadGate::new(true));
        assert!(GateFaces { gate: gate.clone() }.polls_on_its_own_reactor());
        assert!(!SerialFaces { gate }.polls_on_its_own_reactor());
    }

    /// The session runtime is the drive thread's alone only for a serial drive,
    /// in a build that asked for it, whose node did not name workers; a
    /// per-face drive keeps its multi-thread runtime in every build.
    #[test]
    fn a_serial_drive_runs_on_its_own_thread_only_when_built_and_not_overridden() {
        let built = cfg!(feature = "serial-drive-own-thread");
        assert_eq!(
            drive_runs_on_its_own_thread(FaceDrive::Serial, false),
            built
        );
        assert!(!drive_runs_on_its_own_thread(FaceDrive::Serial, true));
        assert!(!drive_runs_on_its_own_thread(FaceDrive::PerFace, false));
        assert!(!drive_runs_on_its_own_thread(FaceDrive::PerFace, true));
    }

    /// The variable wins over the build, and zero turns busy-polling off in a build that has it.
    #[test]
    fn the_busy_poll_budget_is_the_variable_then_the_build() {
        let built = if cfg!(feature = "rx-busy-poll") {
            RX_BUSY_POLL_BUILD_US
        } else {
            0
        };
        assert_eq!(rx_busy_poll_budget(None), Duration::from_micros(built));
        assert_eq!(
            rx_busy_poll_budget(Some("not a number")),
            Duration::from_micros(built)
        );
        assert_eq!(rx_busy_poll_budget(Some("25")), Duration::from_micros(25));
        assert_eq!(rx_busy_poll_budget(Some(" 7 ")), Duration::from_micros(7));
        assert_eq!(rx_busy_poll_budget(Some("0")), Duration::ZERO);
    }

    /// An id built from its wire bytes is the same value as one read from text, and a wire form
    /// zenoh would not write (no bytes, more than sixteen, or a trailing zero) names no id.
    #[test]
    fn an_id_built_from_its_wire_bytes_is_the_one_zenoh_would_write() {
        let wire = [0x49, 0x1e, 0xc1, 0x47, 0x1e, 0xc1];
        assert_eq!(
            ConfiguredZid::from_wire(&wire),
            ConfiguredZid::from_zenoh_text("c11e47c11e49")
        );
        assert!(ConfiguredZid::from_wire(&[0xff; 16]).is_some());
        for refused in [&[][..], &[0u8][..], &[1, 0][..], &[1u8; 17][..]] {
            assert!(
                ConfiguredZid::from_wire(refused).is_none(),
                "{refused:?} is not the wire form of an id"
            );
        }
    }

    /// The form that goes on the wire is the TRIMMED one, and the form
    /// `z_info_zid` reports is the padded one, both from one choice.
    ///
    /// Nothing else holds this: the differential against the real library reads
    /// `z_info_zid`, which is padded whichever form the INIT carries, so a session
    /// that put sixteen bytes with ten zeros on the wire would pass it. This is
    /// the choice itself, asked with no peer.
    #[test]
    fn a_configured_id_goes_on_the_wire_trimmed_and_reads_back_padded() {
        let configured = ConfiguredZid::from_zenoh_text("c11e47c11e49").expect("accepted");
        let (state, wire) = session_zids(Some(configured)).expect("no entropy needed");
        assert_eq!(
            wire,
            vec![0x49, 0x1e, 0xc1, 0x47, 0x1e, 0xc1],
            "the INIT's bytes"
        );
        assert_eq!(&state[..6], wire.as_slice(), "the same id");
        assert_eq!(&state[6..], &[0u8; 10], "padded for z_info_zid");

        // No id: the trimmed form of the minted sixteen bytes on the wire, and a new one each
        // time.
        let (state_a, wire_a) = session_zids(None).expect("entropy");
        let (state_b, _) = session_zids(None).expect("entropy");
        assert_eq!(
            wire_a.as_slice(),
            wz_runtime_tokio::zid_hex::canonical_zid(&state_a),
            "one choice, two views"
        );
        assert_ne!(state_a, state_b, "a session with no id mints its own");
    }

    /// `zid-derivation = address-ports` over a session's `listen` endpoints: the first endpoint
    /// that binds a node's own IPv4 address heads the id, the lowest `tcp` and `udp` ports follow
    /// little-endian, and the random half differs between two opens. A wildcard listener, a group
    /// the node joins and a scheme that is neither `tcp` nor `udp` say nothing.
    #[test]
    fn a_derived_id_reads_the_address_and_lowest_ports_of_the_listeners() {
        let listen = [
            "tcp/0.0.0.0:31000".to_string(),
            "udp/224.0.0.240:30000".to_string(),
            "tls/10.9.8.6:29000".to_string(),
            "tcp/10.9.8.7:31500".to_string(),
            "udp/10.9.8.7:32500".to_string(),
            "udp/10.9.8.8:32400".to_string(),
        ];
        let (state_a, wire_a) = derived_zids(&listen, None).expect("a listener names the node");
        let (state_b, _) = derived_zids(&listen, None).expect("a listener names the node");
        assert_eq!(
            &state_a[..4],
            &[10, 9, 8, 7],
            "the first listener that names one"
        );
        assert_eq!(
            &state_a[4..6],
            &31_000u16.to_le_bytes(),
            "the lowest tcp port"
        );
        assert_eq!(
            &state_a[6..8],
            &32_400u16.to_le_bytes(),
            "the lowest udp port"
        );
        assert_eq!(
            &state_a[..8],
            &state_b[..8],
            "the derived half is the node's"
        );
        assert_ne!(
            &state_a[8..],
            &state_b[8..],
            "the random half is drawn each open"
        );
        assert_eq!(
            wire_a.as_slice(),
            wz_runtime_tokio::zid_hex::canonical_zid(&state_a),
            "one choice, two views, as for a random id"
        );
    }

    /// A session whose listeners bind no address of its own, or that has none, derives no id:
    /// the open is refused with the reason rather than given a random one.
    #[test]
    fn a_derived_id_with_no_address_of_the_node_is_refused() {
        use wz_session_core::zid_derivation::ZidDerivationError;
        for listen in [
            vec![],
            vec!["tcp/0.0.0.0:31000".to_string()],
            vec!["udp/239.1.2.3:30000".to_string()],
        ] {
            assert_eq!(
                derived_zids(&listen, None),
                Err(DerivedZidError::Address(ZidDerivationError::NoAddress)),
                "{listen:?}"
            );
        }
    }

    /// A node that only dials has no listener: the address its configuration states
    /// (`zext/owned-address`) heads the id, both port fields are `0`, as the address-ports rule
    /// writes them for a node with no listener of either protocol, and the random half follows.
    /// The stated address heads the id over a listener's too, whose ports still follow it.
    #[test]
    fn a_derived_id_of_a_node_that_only_dials_is_its_stated_address() {
        let (state, wire) =
            derived_zids(&[], Some([127, 0, 0, 1])).expect("the stated address names the node");
        assert_eq!(&state[..8], &[127, 0, 0, 1, 0, 0, 0, 0]);
        assert_eq!(
            wire.as_slice(),
            wz_runtime_tokio::zid_hex::canonical_zid(&state),
            "one choice, two views"
        );
        let listen = ["tcp/10.9.8.7:31500".to_string()];
        let (state, _) =
            derived_zids(&listen, Some([10, 77, 0, 5])).expect("the stated address names the node");
        assert_eq!(
            &state[..4],
            &[10, 77, 0, 5],
            "the stated address over the listener's"
        );
        assert_eq!(
            &state[4..6],
            &31_500u16.to_le_bytes(),
            "the listener's port"
        );
        assert_eq!(&state[6..8], &[0, 0], "no udp listener");
    }

    /// The open's choice of id: a stated one stands whatever the policy says; under
    /// `address-ports` a node that only dials opens on its stated address and is refused without
    /// one, and under `random` the stated address is not read.
    #[test]
    fn the_open_derives_its_id_from_the_stated_address_under_address_ports() {
        use wz_session_core::policy::ZidDerivation;
        let mut derives = SessionPolicy::defaults();
        if derives
            .select_zid_derivation(ZidDerivation::AddressPorts)
            .is_err()
        {
            // A build whose domain of the policy leaves the value out derives no id at all.
            return;
        }
        let (state, _) =
            open_zids(None, &derives, &[], Some([127, 0, 0, 1])).expect("the stated address");
        assert_eq!(&state[..8], &[127, 0, 0, 1, 0, 0, 0, 0]);
        assert_eq!(
            open_zids(None, &derives, &[], None).err(),
            Some(OpenError::DriveFailed),
            "a node that only dials and states no address is refused"
        );
        let configured = ConfiguredZid::from_zenoh_text("c11e47c11e49").expect("accepted");
        let (_, wire) = open_zids(Some(configured), &derives, &[], None).expect("stated");
        assert_eq!(
            wire,
            vec![0x49, 0x1e, 0xc1, 0x47, 0x1e, 0xc1],
            "a stated id stands"
        );
        if SessionPolicy::defaults().zid_derivation() == ZidDerivation::Random {
            let (state, _) = open_zids(None, &SessionPolicy::defaults(), &[], Some([127, 0, 0, 1]))
                .expect("a random id");
            assert_ne!(&state[..4], &[127, 0, 0, 1], "random draws every byte");
        }
    }

    /// A minted id whose last byte is zero (one in 256) is fifteen bytes on the wire and
    /// sixteen to `z_info_zid`, as a configured one is.
    ///
    /// It went out as sixteen. The routing graph holds an id trimmed, so a node a gossip
    /// list named was not the node the link then opened to, the dial was closed, and the
    /// chain of five peers of the gossip differential ended one link short in about one run in
    /// fifty (its first node dials three others, in each of two arms).
    #[test]
    fn a_minted_id_with_a_zero_tail_goes_on_the_wire_trimmed() {
        let mut minted = [0x11u8; ZID_LENGTH];
        minted[ZID_LENGTH - 1] = 0;
        let (state, wire) = minted_zids(minted).expect("not all zero");
        assert_eq!(state, minted, "z_info_zid reports all sixteen");
        assert_eq!(
            wire.as_slice(),
            &minted[..ZID_LENGTH - 1],
            "the INIT's bytes"
        );

        let mut longer = [0x22u8; ZID_LENGTH];
        longer[ZID_LENGTH - 3..].fill(0);
        let (_, wire) = minted_zids(longer).expect("not all zero");
        assert_eq!(wire.len(), ZID_LENGTH - 3, "every trailing zero byte goes");

        // Sixteen zero bytes trim to no zid, and the session is refused one rather than opened
        // on an empty INIT zid.
        assert_eq!(minted_zids([0u8; ZID_LENGTH]), None);
    }

    /// Decision D4 on the C ABI: a scouted open is made for the node the Hello named, so a
    /// locator another node answers closes at its InitAck, with INVALID and no OpenSyn, and the
    /// open is `LinkFailed`; the same far end, dialled for the node it is, gets the OpenSyn. The
    /// far end answers every InitSyn with an InitAck from `FIXTURE_LISTENER_ZID` and reports the
    /// first frame the dialler sends after it.
    #[cfg(feature = "node-scouting")]
    fn scouted_open_for(expected: &[u8]) -> (Result<(), OpenError>, Vec<u8>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use wz_session_wire_fixtures::craft_initack_wire_with_caps;

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("a runtime");
        rt.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind");
            let addr = listener.local_addr().expect("local_addr");
            let far_end = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.expect("accept");
                let mut len = [0u8; 2];
                stream.read_exact(&mut len).await.expect("read prefix");
                let mut body = vec![0u8; u16::from_le_bytes(len) as usize];
                stream.read_exact(&mut body).await.expect("read InitSyn");
                // The dialler's resolutions (2 and 2) and batch, answered unchanged: nothing
                // but the zid can refuse this InitAck.
                let init_ack = craft_initack_wire_with_caps(&[0xC0, 0x01], 2 | (2 << 2), 1024);
                let mut wire = (init_ack.len() as u16).to_le_bytes().to_vec();
                wire.extend_from_slice(&init_ack);
                stream.write_all(&wire).await.expect("write InitAck");
                stream.read_exact(&mut len).await.expect("read next prefix");
                let mut next = vec![0u8; u16::from_le_bytes(len) as usize];
                stream.read_exact(&mut next).await.expect("read next frame");
                next
            });
            let dialer = Dialer {
                dial_cfgs: Vec::new(),
                open_timeout: wz_runtime_tokio::session_open::OPEN_TIMEOUT,
                params: init_params(
                    WhatAmI::Client,
                    [0xC1; 4].into(),
                    LinkConf {
                        tx: LinkTx {
                            queue: TxQueueConf::of_snapshot(
                                &SessionPolicy::defaults(),
                                &wz_session_core::limits::SessionLimits::BUILD,
                            ),
                            batch_size: 1024,
                            lease_ms: DEFAULT_LEASE_MS,
                            keep_alive: KeepAliveConf::default(),
                            sn_resolution: SnResolution::default(),
                        },
                        rx: LinkRxConf::default(),
                        accept: AcceptBounds::default(),
                        policy: SessionPolicy::of_original(
                            wz_session_core::policy::Original::ZenohC,
                        ),
                        limits: SessionLimits::BUILD,
                        key_gate: OutboundKeyGate::Canon,
                    },
                )
                .expect("entropy"),
                offer: SessionOffer::universal(),
                clock: TokioTime::new(),
                tls: CapiTlsConfig::default(),
                layer: LinkDefaults::default(),
                keepalive: TcpKeepalive::default(),
                app: NO_APP,
                auth: None,
                #[cfg(feature = "routing-namespace")]
                namespace: None,
                admission: None,
            };
            let opened = dialer
                .open_scouted(&format!("tcp/{addr}"), expected)
                .await
                .map(|_| ());
            let next = tokio::time::timeout(std::time::Duration::from_secs(5), far_end)
                .await
                .expect("the dialler sent a frame after the InitAck")
                .expect("the far end ran");
            (opened, next)
        })
    }

    #[cfg(feature = "node-scouting")]
    #[test]
    fn a_scouted_open_another_node_answers_closes_invalid_at_its_init_ack() {
        use wz_codecs::wire_const::T_MID_CLOSE;
        let (opened, next) = scouted_open_for(&[0xB0, 0xB1, 0xB2, 0xB3]);
        assert_eq!(opened, Err(OpenError::LinkFailed));
        assert_eq!(
            next.first().map(|h| h & 0x1f),
            Some(T_MID_CLOSE),
            "the frame after the InitAck is a Close, not an OpenSyn: {next:02x?}"
        );
        assert_eq!(
            next.get(1).copied(),
            Some(wz_session_core::close_reason::CloseReason::Invalid as u8),
            "and it carries INVALID: {next:02x?}"
        );
    }

    #[cfg(feature = "node-scouting")]
    #[test]
    fn a_scouted_open_of_the_node_that_answers_goes_on_to_the_open() {
        use wz_codecs::wire_const::T_MID_OPEN;
        // The trimmed spelling, as the routing graph holds it.
        let (_opened, next) = scouted_open_for(&wz_session_wire_fixtures::FIXTURE_LISTENER_ZID);
        assert_eq!(
            next.first().map(|h| h & 0x1f),
            Some(T_MID_OPEN),
            "the frame after the InitAck is the OpenSyn: {next:02x?}"
        );
    }

    /// What the far end of [`a_client_dials_a_far_end_that`] does once it has read the dialler's
    /// InitSyn.
    #[derive(Clone, Copy)]
    enum FarEnd {
        /// Answers the handshake: an InitAck, and an OpenAck to the OpenSyn.
        Opens,
        /// Closes the link with `MAX_LINKS` where its InitAck should come, as a node that refuses
        /// the link at the dialler's zid does.
        Refuses,
        /// Lets the link go and answers nothing.
        HangsUp,
        /// Holds the link and answers nothing.
        IsSilent,
    }

    /// A client's dial of a far end that does `far`, opened as a client's connect opens each
    /// endpoint (`Dialer::open`), within `open_timeout`.
    fn a_client_dials_a_far_end_that(far: FarEnd, open_timeout: Duration) -> Result<(), OpenError> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpStream;
        use wz_session_wire_fixtures::{craft_initack_wire_with_caps, craft_openack_wire};

        async fn send(stream: &mut TcpStream, message: &[u8]) {
            let mut wire = (message.len() as u16).to_le_bytes().to_vec();
            wire.extend_from_slice(message);
            stream.write_all(&wire).await.expect("write a message");
        }
        async fn take(stream: &mut TcpStream) {
            let mut len = [0u8; 2];
            stream.read_exact(&mut len).await.expect("read a prefix");
            let mut body = vec![0u8; u16::from_le_bytes(len) as usize];
            stream.read_exact(&mut body).await.expect("read a message");
        }

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("a runtime");
        rt.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind");
            let endpoint = format!("tcp/{}", listener.local_addr().expect("local_addr"));
            let far_end = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.expect("accept");
                take(&mut stream).await;
                match far {
                    FarEnd::Opens => {
                        // The dialler's resolutions (2 and 2) and batch, answered unchanged.
                        let init_ack =
                            craft_initack_wire_with_caps(&[0xC0, 0x01], 2 | (2 << 2), 1024);
                        send(&mut stream, &init_ack).await;
                        take(&mut stream).await;
                        send(&mut stream, &craft_openack_wire(0)).await;
                    }
                    FarEnd::Refuses => {
                        let close = [
                            wz_codecs::wire_const::T_MID_CLOSE,
                            wz_session_core::close_reason::CloseReason::MaxLinks as u8,
                        ];
                        send(&mut stream, &close).await;
                    }
                    FarEnd::HangsUp => return,
                    FarEnd::IsSilent => {}
                }
                // Held until the dialler lets it go, so the dialler reads what was said and no
                // loss of the link.
                let mut rest = Vec::new();
                let _ = stream.read_to_end(&mut rest).await;
            });
            let dial_cfg = dial_config(&CapiTlsConfig::default(), &endpoint).expect("dial config");
            let dialer = Dialer {
                dial_cfgs: vec![(endpoint.clone(), dial_cfg)],
                open_timeout,
                params: init_params(
                    WhatAmI::Client,
                    [0xC1; 4].into(),
                    LinkConf {
                        tx: LinkTx {
                            queue: TxQueueConf::of_snapshot(
                                &SessionPolicy::defaults(),
                                &wz_session_core::limits::SessionLimits::BUILD,
                            ),
                            batch_size: 1024,
                            lease_ms: DEFAULT_LEASE_MS,
                            keep_alive: KeepAliveConf::default(),
                            sn_resolution: SnResolution::default(),
                        },
                        rx: LinkRxConf::default(),
                        accept: AcceptBounds::default(),
                        policy: SessionPolicy::of_original(
                            wz_session_core::policy::Original::ZenohC,
                        ),
                        limits: SessionLimits::BUILD,
                        key_gate: OutboundKeyGate::Canon,
                    },
                )
                .expect("entropy"),
                offer: SessionOffer::universal(),
                clock: TokioTime::new(),
                #[cfg(feature = "node-scouting")]
                tls: CapiTlsConfig::default(),
                #[cfg(feature = "node-scouting")]
                layer: LinkDefaults::default(),
                #[cfg(feature = "node-scouting")]
                keepalive: TcpKeepalive::default(),
                #[cfg(feature = "node-scouting")]
                app: NO_APP,
                auth: None,
                #[cfg(feature = "routing-namespace")]
                namespace: None,
                admission: None,
            };
            let opened = dialer.open(&endpoint).await.map(drop);
            far_end.abort();
            opened
        })
    }

    /// A dial the far end refuses with a Close where its InitAck should come is a handshake
    /// answered out of step, the reason zenoh-pico's open gives it, and not a session that could
    /// not be started; the same far end answering the handshake opens. Turned red by the
    /// handshake's end folded into `DriveFailed` again (`Dialer::open_unbounded`'s
    /// `Handshake::Terminal` arm).
    #[test]
    fn a_dial_the_far_end_refuses_is_a_handshake_answered_out_of_step() {
        let bound = wz_runtime_tokio::session_open::OPEN_TIMEOUT;
        assert_eq!(
            a_client_dials_a_far_end_that(FarEnd::Opens, bound),
            Ok(()),
            "a far end that answers the handshake opens"
        );
        assert_eq!(
            a_client_dials_a_far_end_that(FarEnd::Refuses, bound),
            Err(OpenError::HandshakeFailed(HandshakeFailure::Unexpected))
        );
    }

    /// A dial whose far end lets the link go before it answers is a handshake whose link was
    /// lost. Turned red by `Dialer::open_unbounded`'s `Handshake::LinkLost` arm folded into
    /// `DriveFailed` again.
    #[test]
    fn a_dial_whose_far_end_lets_the_link_go_is_a_lost_handshake() {
        let bound = wz_runtime_tokio::session_open::OPEN_TIMEOUT;
        assert_eq!(
            a_client_dials_a_far_end_that(FarEnd::Opens, bound),
            Ok(()),
            "a far end that answers the handshake opens"
        );
        assert_eq!(
            a_client_dials_a_far_end_that(FarEnd::HangsUp, bound),
            Err(OpenError::HandshakeFailed(HandshakeFailure::LinkLost))
        );
    }

    /// A dial whose far end holds the link and answers nothing is a handshake out of time once
    /// the open's bound runs out, the dial itself having opened. Turned red by the bound's end
    /// after the dial read as `DriveFailed` or as a link that did not open
    /// (`Dialer::open_with`), or by the handshake's own bound folded into `DriveFailed`.
    #[test]
    fn a_dial_the_far_end_leaves_unanswered_is_a_handshake_out_of_time() {
        let bound = Duration::from_millis(300);
        assert_eq!(
            a_client_dials_a_far_end_that(FarEnd::Opens, bound),
            Ok(()),
            "a far end that answers the handshake opens within the same bound"
        );
        assert_eq!(
            a_client_dials_a_far_end_that(FarEnd::IsSilent, bound),
            Err(OpenError::HandshakeFailed(HandshakeFailure::TimedOut))
        );
    }

    /// An admission that refuses every link at the zid, as a node does that holds, or prefers,
    /// another link to the node on the other end.
    #[cfg(feature = "peer")]
    struct RefusesEveryLink;

    #[cfg(feature = "peer")]
    impl wz_session_core::link_admission::LinkAdmission for RefusesEveryLink {
        fn open(&self, _dialled: bool) -> u64 {
            1
        }
        fn reserve(&self, _token: u64, _remote_zid: &[u8]) -> bool {
            false
        }
        fn confirm(&self, _token: u64) -> bool {
            true
        }
        fn release(&self, _token: u64) {}
    }

    /// An admission that admits every link, as a node's does that holds no other link to the node
    /// on the other end.
    #[cfg(feature = "peer")]
    struct AdmitsEveryLink;

    #[cfg(feature = "peer")]
    impl wz_session_core::link_admission::LinkAdmission for AdmitsEveryLink {
        fn open(&self, _dialled: bool) -> u64 {
            1
        }
        fn reserve(&self, _token: u64, _remote_zid: &[u8]) -> bool {
            true
        }
        fn confirm(&self, _token: u64) -> bool {
            true
        }
        fn release(&self, _token: u64) {}
    }

    /// A dial whose far end answers the InitAck and then closes the link with `MAX_LINKS` where
    /// the OpenAck should come, opened as the first walk of a node's connect endpoints opens it
    /// with `admission` installed on its link: whether it is held by another link (`Ok(false)`).
    #[cfg(feature = "peer")]
    fn a_dial_the_peer_refuses_with_max_links(
        admission: Option<Arc<dyn wz_session_core::link_admission::LinkAdmission>>,
    ) -> Result<bool, OpenError> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use wz_session_wire_fixtures::craft_initack_wire_with_caps;

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("a runtime");
        rt.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind");
            let endpoint = format!("tcp/{}", listener.local_addr().expect("local_addr"));
            let far_end = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.expect("accept");
                let mut len = [0u8; 2];
                stream.read_exact(&mut len).await.expect("read prefix");
                let mut body = vec![0u8; u16::from_le_bytes(len) as usize];
                stream.read_exact(&mut body).await.expect("read InitSyn");
                let init_ack = craft_initack_wire_with_caps(&[0xC0, 0x01], 2 | (2 << 2), 1024);
                let mut wire = (init_ack.len() as u16).to_le_bytes().to_vec();
                wire.extend_from_slice(&init_ack);
                stream.write_all(&wire).await.expect("write InitAck");
                stream
                    .read_exact(&mut len)
                    .await
                    .expect("read OpenSyn prefix");
                let mut open_syn = vec![0u8; u16::from_le_bytes(len) as usize];
                stream
                    .read_exact(&mut open_syn)
                    .await
                    .expect("read OpenSyn");
                // A Close of the link, reason MAX_LINKS, where the OpenAck should be.
                let close = [
                    wz_codecs::wire_const::T_MID_CLOSE,
                    wz_session_core::close_reason::CloseReason::MaxLinks as u8,
                ];
                let mut wire = (close.len() as u16).to_le_bytes().to_vec();
                wire.extend_from_slice(&close);
                stream.write_all(&wire).await.expect("write Close");
            });
            let dial_cfg = dial_config(&CapiTlsConfig::default(), &endpoint).expect("dial config");
            let dialer = Dialer {
                dial_cfgs: vec![(endpoint.clone(), dial_cfg)],
                open_timeout: wz_runtime_tokio::session_open::OPEN_TIMEOUT,
                params: init_params(
                    WhatAmI::Peer,
                    [0xC1; 4].into(),
                    LinkConf {
                        tx: LinkTx {
                            queue: TxQueueConf::of_snapshot(
                                &SessionPolicy::defaults(),
                                &wz_session_core::limits::SessionLimits::BUILD,
                            ),
                            batch_size: 1024,
                            lease_ms: DEFAULT_LEASE_MS,
                            keep_alive: KeepAliveConf::default(),
                            sn_resolution: SnResolution::default(),
                        },
                        rx: LinkRxConf::default(),
                        accept: AcceptBounds::default(),
                        policy: SessionPolicy::of_original(
                            wz_session_core::policy::Original::ZenohC,
                        ),
                        limits: SessionLimits::BUILD,
                        key_gate: OutboundKeyGate::Canon,
                    },
                )
                .expect("entropy"),
                offer: SessionOffer::universal(),
                clock: TokioTime::new(),
                #[cfg(feature = "node-scouting")]
                tls: CapiTlsConfig::default(),
                #[cfg(feature = "node-scouting")]
                layer: LinkDefaults::default(),
                #[cfg(feature = "node-scouting")]
                keepalive: TcpKeepalive::default(),
                #[cfg(feature = "node-scouting")]
                app: NO_APP,
                auth: None,
                #[cfg(feature = "routing-namespace")]
                namespace: None,
                admission,
            };
            let held = dialer
                .open_or_held(&endpoint)
                .await
                .map(|opened| opened.is_some());
            let _ = tokio::time::timeout(std::time::Duration::from_secs(5), far_end).await;
            held
        })
    }

    /// The same answer for a link the OTHER end refused: the node it dialled holds, or prefers,
    /// another link to it and closes this one with `MAX_LINKS` where the OpenAck should come
    /// (the accepting side of the same two links that cross). Only a link its node admits reads
    /// it so: one with no admission, a client's, takes the Close as any, a connect that failed,
    /// as upstream's open does. Turned red by the refusal read without the node's admission.
    #[cfg(feature = "peer")]
    #[test]
    fn a_link_the_peer_refuses_with_max_links_is_not_a_connect_that_failed() {
        assert_eq!(
            a_dial_the_peer_refuses_with_max_links(Some(Arc::new(AdmitsEveryLink))),
            Ok(false),
            "a link the peer closed with MAX_LINKS is held by another, not failed"
        );
        assert!(
            a_dial_the_peer_refuses_with_max_links(None).is_err(),
            "a link no admission holds takes the peer's MAX_LINKS as a connect that failed"
        );
    }

    /// A link the node refuses in its handshake is the node being linked to the one it dialled
    /// by another link, so the first walk of its connect endpoints reads it as that and not as a
    /// connect that failed (a restarted peer that dials a node whose old dialler dials it back at
    /// the same moment); the peer is told `MAX_LINKS` and no OpenSyn is sent.
    #[cfg(feature = "peer")]
    #[test]
    fn a_link_the_node_refuses_is_not_a_connect_that_failed() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use wz_codecs::wire_const::T_MID_CLOSE;
        use wz_session_wire_fixtures::craft_initack_wire_with_caps;

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("a runtime");
        let (held, next) = rt.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind");
            let endpoint = format!("tcp/{}", listener.local_addr().expect("local_addr"));
            let far_end = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.expect("accept");
                let mut len = [0u8; 2];
                stream.read_exact(&mut len).await.expect("read prefix");
                let mut body = vec![0u8; u16::from_le_bytes(len) as usize];
                stream.read_exact(&mut body).await.expect("read InitSyn");
                let init_ack = craft_initack_wire_with_caps(&[0xC0, 0x01], 2 | (2 << 2), 1024);
                let mut wire = (init_ack.len() as u16).to_le_bytes().to_vec();
                wire.extend_from_slice(&init_ack);
                stream.write_all(&wire).await.expect("write InitAck");
                stream.read_exact(&mut len).await.expect("read next prefix");
                let mut next = vec![0u8; u16::from_le_bytes(len) as usize];
                stream.read_exact(&mut next).await.expect("read next frame");
                next
            });
            let dial_cfg = dial_config(&CapiTlsConfig::default(), &endpoint).expect("dial config");
            let dialer = Dialer {
                dial_cfgs: vec![(endpoint.clone(), dial_cfg)],
                open_timeout: wz_runtime_tokio::session_open::OPEN_TIMEOUT,
                params: init_params(
                    WhatAmI::Peer,
                    [0xC1; 4].into(),
                    LinkConf {
                        tx: LinkTx {
                            queue: TxQueueConf::of_snapshot(
                                &SessionPolicy::defaults(),
                                &wz_session_core::limits::SessionLimits::BUILD,
                            ),
                            batch_size: 1024,
                            lease_ms: DEFAULT_LEASE_MS,
                            keep_alive: KeepAliveConf::default(),
                            sn_resolution: SnResolution::default(),
                        },
                        rx: LinkRxConf::default(),
                        accept: AcceptBounds::default(),
                        policy: SessionPolicy::of_original(
                            wz_session_core::policy::Original::ZenohC,
                        ),
                        limits: SessionLimits::BUILD,
                        key_gate: OutboundKeyGate::Canon,
                    },
                )
                .expect("entropy"),
                offer: SessionOffer::universal(),
                clock: TokioTime::new(),
                #[cfg(feature = "node-scouting")]
                tls: CapiTlsConfig::default(),
                #[cfg(feature = "node-scouting")]
                layer: LinkDefaults::default(),
                #[cfg(feature = "node-scouting")]
                keepalive: TcpKeepalive::default(),
                #[cfg(feature = "node-scouting")]
                app: NO_APP,
                auth: None,
                #[cfg(feature = "routing-namespace")]
                namespace: None,
                admission: Some(Arc::new(RefusesEveryLink)),
            };
            let held = dialer
                .open_or_held(&endpoint)
                .await
                .map(|opened| opened.is_some());
            let next = tokio::time::timeout(std::time::Duration::from_secs(5), far_end)
                .await
                .expect("the dialler sent a frame after the InitAck")
                .expect("the far end ran");
            (held, next)
        });
        assert_eq!(
            held,
            Ok(false),
            "a refused link is held by another, not failed"
        );
        assert_eq!(
            next.first().map(|h| h & 0x1f),
            Some(T_MID_CLOSE),
            "the frame after the InitAck is a Close, not an OpenSyn: {next:02x?}"
        );
        assert_eq!(
            next.get(1).copied(),
            Some(wz_session_core::close_reason::CloseReason::MaxLinks as u8),
            "and it carries MAX_LINKS: {next:02x?}"
        );
    }

    /// The certificate material rides only the scheme that reads it. A path-addressed endpoint
    /// has no host to name, and before this its path reached rustls as a server name, which
    /// refused it and failed the open.
    #[test]
    fn a_dial_carries_certificate_material_only_for_the_scheme_that_reads_it() {
        let tls = CapiTlsConfig::default();
        for endpoint in [
            "unixsock-stream//tmp/wz-dial/hub.sock",
            "serial//dev/ttyUSB0#baudrate=115200",
            "tcp/127.0.0.1:7447",
            "ws/127.0.0.1:7447",
        ] {
            let cfg = dial_config(&tls, endpoint)
                .unwrap_or_else(|e| panic!("{endpoint} has a dial config: {e}"));
            #[cfg(feature = "transport-link-tls")]
            assert!(cfg.tls.is_none(), "{endpoint} carries tls material");
            #[cfg(feature = "transport-link-quic")]
            assert!(cfg.quic.is_none(), "{endpoint} carries quic material");
            let _ = cfg;
        }
        #[cfg(feature = "transport-link-tls")]
        assert!(dial_config(&tls, "tls/127.0.0.1:7447")
            .unwrap()
            .tls
            .is_some());
        #[cfg(feature = "transport-link-quic")]
        for endpoint in ["quic/127.0.0.1:7447", "quic-datagram/127.0.0.1:7447"] {
            assert!(dial_config(&tls, endpoint).unwrap().quic.is_some());
        }
    }

    /// Every dial and every listener the session makes is built over the layer of each link kind
    /// its stance states, beside the certificate material of its link, and a session that states
    /// none builds them over an empty one (the CONTROL). Turned red by a dial or a bind config
    /// built from the material alone, which would leave a document's buffers read and unset.
    #[test]
    fn a_sessions_dials_and_listeners_carry_the_layer_of_each_link_kind() {
        use wz_session_core::locator_grammar::StreamBuffers;

        const TCP: &str = "tcp/127.0.0.1:7447";
        let layer = LinkDefaults::of_stream_buffers(
            StreamBuffers {
                send: Some(8192),
                receive: Some(4096),
            },
            StreamBuffers::NONE,
        );
        let links = SessionLinks {
            tls: SessionTls::default(),
            layer: layer.clone(),
            keepalive: TcpKeepalive::On,
        };
        assert_eq!(
            links.dial_config(TCP).expect("a dial config").link_defaults,
            layer
        );
        #[cfg(feature = "peer")]
        assert_eq!(
            links
                .accept_config(TCP)
                .expect("a listen config")
                .link_defaults,
            layer
        );
        assert_eq!(
            SessionLinks {
                layer: LinkDefaults::default(),
                ..links
            }
            .dial_config(TCP)
            .expect("a dial config")
            .link_defaults,
            LinkDefaults::default(),
            "CONTROL"
        );
    }

    /// Every dial and every listener the session makes keeps its stream sockets alive as the
    /// session's `tcp-keepalive` states, whichever value the build defaults to. Turned red by a
    /// dial or a bind config that leaves the build's value whatever the session's policy holds.
    #[test]
    fn a_sessions_dials_and_listeners_keep_alive_as_its_policy_states() {
        const TCP: &str = "tcp/127.0.0.1:7447";
        for keepalive in [TcpKeepalive::On, TcpKeepalive::OsDefault] {
            let links = SessionLinks {
                tls: SessionTls::default(),
                layer: LinkDefaults::default(),
                keepalive,
            };
            assert_eq!(
                links.dial_config(TCP).expect("a dial config").tcp_keepalive,
                keepalive,
                "a dial under {keepalive:?}"
            );
            #[cfg(feature = "peer")]
            assert_eq!(
                links
                    .accept_config(TCP)
                    .expect("a listen config")
                    .tcp_keepalive,
                keepalive,
                "a listen under {keepalive:?}"
            );
        }
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("a current-thread runtime")
    }

    /// `delay`, then `act`, on a thread of its own: the C thread that starts or
    /// closes a session the drive thread has stopped polling.
    fn later(delay_ms: u64, act: impl FnOnce() + Send + 'static) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            act();
        })
    }

    /// The state pico's `zp_read_task_is_running` reads, through every transition:
    /// start and stop are idempotent, and a closed session runs nothing.
    #[test]
    fn the_read_task_flag_follows_start_stop_and_close() {
        let gate = ReadGate::new(true);
        assert!(gate.is_running(), "auto_start_read_task true starts it");
        gate.stop().expect("a stop off the drive thread");
        gate.stop().expect("a stop off the drive thread");
        assert!(!gate.is_running(), "a stop is idempotent");
        gate.start().expect("a start off the drive thread");
        gate.start().expect("a start off the drive thread");
        assert!(gate.is_running(), "a start is idempotent");
        assert!(!ReadGate::new(false).is_running(), "false opens it stopped");
        gate.close();
        assert!(!gate.is_running(), "a closed session runs nothing");
    }

    /// The open is never gated: a gate that starts stopped still lets the role
    /// connect or bind, because pico does both inside `z_open`, before any
    /// executor could run. It holds the drive only from the announcement.
    #[test]
    fn a_gate_that_starts_stopped_lets_the_open_through() {
        let gate = Arc::new(ReadGate::new(false));
        let ran = Arc::new(AtomicBool::new(false));
        let ran_in = ran.clone();
        runtime().block_on(Pausable::new(gate.clone(), async move {
            ran_in.store(true, Ordering::SeqCst)
        }));
        assert!(
            ran.load(Ordering::SeqCst),
            "the open was held by a stopped gate"
        );

        let (tx, rx) = handoff::<Result<(), OpenError>>();
        assert!(!gate.announce_open(&tx), "the receiver is alive");
        assert_eq!(rx.recv(), Ok(Ok(())));
        assert!(
            !gate.drive_may_run(),
            "after the announcement a stopped gate holds the drive"
        );
    }

    /// A stopped read task is not polled AT ALL, and a start resumes it. The
    /// future reads the gate on its first poll, so a poll made while stopped
    /// would record `false`: nothing about timing is asserted.
    #[test]
    fn a_stopped_read_task_is_not_polled_until_it_is_started() {
        let gate = Arc::new(ReadGate::new(true));
        gate.mark_opened();
        gate.stop().expect("a stop off the drive thread");
        let running_when_polled = Arc::new(AtomicBool::new(false));
        let seen = running_when_polled.clone();
        let inner_gate = gate.clone();
        let starter = later(150, {
            let gate = gate.clone();
            move || gate.start().expect("a start off the drive thread")
        });
        runtime().block_on(async {
            tokio::time::timeout(
                std::time::Duration::from_secs(10),
                Pausable::new(gate.clone(), async move {
                    seen.store(inner_gate.is_running(), Ordering::SeqCst);
                }),
            )
            .await
            .expect("a start must resume a stopped read task");
        });
        starter.join().expect("the starter");
        assert!(
            running_when_polled.load(Ordering::SeqCst),
            "the drive was polled while the read task was stopped"
        );
    }

    /// Closing passes a stopped gate. Without it `SessionState::close` would join a
    /// thread that is waiting for the close: the stop latch and the notify reach
    /// only a future that is polled.
    #[test]
    fn a_close_wakes_a_stopped_read_task() {
        let gate = Arc::new(ReadGate::new(true));
        gate.mark_opened();
        gate.stop().expect("a stop off the drive thread");
        let closer = later(150, {
            let gate = gate.clone();
            move || gate.close()
        });
        runtime().block_on(async {
            tokio::time::timeout(
                std::time::Duration::from_secs(10),
                Pausable::new(gate.clone(), async {}),
            )
            .await
            .expect("a close must wake a stopped read task");
        });
        closer.join().expect("the closer");
    }

    /// The face-level wait: held while stopped, released by a start and by a
    /// close.
    #[test]
    fn a_face_waits_for_the_read_task_and_a_close_releases_it() {
        let gate = Arc::new(ReadGate::new(false));
        let rt = runtime();
        let held = rt.block_on(async {
            tokio::time::timeout(std::time::Duration::from_millis(100), gate.wait_running()).await
        });
        assert!(held.is_err(), "a stopped read task must hold the face");

        let starter = later(100, {
            let gate = gate.clone();
            move || gate.start().expect("a start off the drive thread")
        });
        rt.block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(10), gate.wait_running()).await
        })
        .expect("a start must release the face");
        starter.join().expect("the starter");

        gate.stop().expect("a stop off the drive thread");
        let closer = later(100, {
            let gate = gate.clone();
            move || gate.close()
        });
        rt.block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(10), gate.wait_running()).await
        })
        .expect("a close must release the face");
        closer.join().expect("the closer");
    }

    /// Stop the gate from a thread of its own and fail if that does not return in
    /// five seconds: a stop that never returns is the defect, and it must read as
    /// a failed test rather than a hung one.
    fn stop_within_five_seconds(gate: &Arc<ReadGate>) {
        let (tx, rx) = mpsc::channel();
        let stopper = gate.clone();
        std::thread::spawn(move || {
            stopper.stop().expect("a stop off the drive thread");
            let _ = tx.send(());
        });
        rx.recv_timeout(std::time::Duration::from_secs(5))
            .expect("a stop did not return within five seconds");
    }

    /// Spin until `cond` holds, or fail after ten seconds.
    fn wait_until(what: &str, mut cond: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !cond() {
            assert!(std::time::Instant::now() < deadline, "never saw: {what}");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// A stop is synchronous. The drive thread runs a future whose every step
    /// blocks for a while, as a callback does; the stop is made while one is
    /// running and must return only when it is over, after which nothing runs
    /// until a start. A stop that returned at once would leave `in_flight` set.
    #[test]
    fn a_stop_returns_only_when_no_callback_is_running() {
        let gate = Arc::new(ReadGate::new(true));
        gate.mark_opened();
        let polls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let in_flight = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicBool::new(false));
        let drive = {
            let (gate, polls, in_flight, done) =
                (gate.clone(), polls.clone(), in_flight.clone(), done.clone());
            std::thread::spawn(move || {
                runtime().block_on(Pausable::new(gate, async move {
                    while !done.load(Ordering::SeqCst) {
                        in_flight.store(true, Ordering::SeqCst);
                        std::thread::sleep(std::time::Duration::from_millis(40));
                        polls.fetch_add(1, Ordering::SeqCst);
                        in_flight.store(false, Ordering::SeqCst);
                        tokio::task::yield_now().await;
                    }
                }));
            })
        };

        wait_until("a step in flight", || in_flight.load(Ordering::SeqCst));
        stop_within_five_seconds(&gate);
        assert!(
            !in_flight.load(Ordering::SeqCst),
            "the stop returned while a step was still running"
        );
        let frozen = polls.load(Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(
            polls.load(Ordering::SeqCst),
            frozen,
            "the drive ran after the stop returned"
        );

        gate.start().expect("a start off the drive thread");
        wait_until("the drive to resume", || {
            polls.load(Ordering::SeqCst) > frozen
        });
        done.store(true, Ordering::SeqCst);
        drive.join().expect("the drive thread");
    }

    /// Every callback runs on the drive thread, so a stop or a start made there
    /// would wait for itself: both are refused and change nothing.
    #[test]
    fn a_stop_or_a_start_on_the_drive_thread_is_refused_and_changes_nothing() {
        let gate = Arc::new(ReadGate::new(true));
        gate.mark_opened();
        let (tx, rx) = mpsc::channel();
        // On a thread of its own: a stop that waited for itself would never return,
        // and that must read as a failed test rather than a hung one.
        let gate_in = gate.clone();
        std::thread::spawn(move || {
            runtime().block_on(Pausable::new(gate_in.clone(), async move {
                let stop = gate_in.stop();
                let start = gate_in.start();
                let _ = tx.send((stop, start, gate_in.is_running()));
            }));
        });
        let seen = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("a stop on the drive thread waited for itself");
        assert_eq!(
            seen,
            (Err(CalledFromReadTask), Err(CalledFromReadTask), true),
            "a stop and a start on the drive thread must be refused, leaving the task running"
        );
    }

    /// A drive thread that is idle -- nothing to read, no timer due, which is where
    /// a session spends nearly all its time -- is woken by the stop and parks, so
    /// the stop returns. A gate that only set the flag would leave it asleep.
    #[test]
    fn a_stop_reaches_a_drive_that_is_idle() {
        let gate = Arc::new(ReadGate::new(true));
        gate.mark_opened();
        let polled = Arc::new(AtomicBool::new(false));
        let polled_in = polled.clone();
        let release = Arc::new(Notify::new());
        let release_in = release.clone();
        let drive = {
            let gate = gate.clone();
            std::thread::spawn(move || {
                runtime().block_on(Pausable::new(gate, async move {
                    polled_in.store(true, Ordering::SeqCst);
                    release_in.notified().await;
                }));
            })
        };
        wait_until("the drive's first poll", || polled.load(Ordering::SeqCst));

        stop_within_five_seconds(&gate);

        // Let the drive end, so its thread can be joined.
        gate.start().expect("a start off the drive thread");
        release.notify_one();
        drive.join().expect("the drive thread");
    }

    /// A serial node's faces are local tasks polled inside the drive's own poll
    /// ([`Pausable::nested`]). With the drive idle when the stop comes -- the face waiting
    /// for its next frame -- the stop returns, the face does not run until a start, and it
    /// runs again after one. A face that took a place in the gate never parked here: the
    /// drive parks before it polls anything inside it, and the stop waited for the face.
    #[cfg(feature = "peer")]
    #[test]
    fn a_stop_reaches_an_idle_drive_whose_faces_are_nested() {
        let gate = Arc::new(ReadGate::new(true));
        gate.mark_opened();
        let ticks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let tick = Arc::new(Notify::new());
        let done = Arc::new(AtomicBool::new(false));
        let drive = {
            let (gate, ticks, tick, done) =
                (gate.clone(), ticks.clone(), tick.clone(), done.clone());
            std::thread::spawn(move || {
                runtime().block_on(Pausable::new(gate.clone(), async move {
                    let local = tokio::task::LocalSet::new();
                    local
                        .run_until(async move {
                            let face =
                                tokio::task::spawn_local(Pausable::nested(gate, async move {
                                    while !done.load(Ordering::SeqCst) {
                                        tick.notified().await;
                                        ticks.fetch_add(1, Ordering::SeqCst);
                                    }
                                }));
                            let _ = face.await;
                        })
                        .await;
                }));
            })
        };
        tick.notify_one();
        wait_until("the face's first tick", || {
            ticks.load(Ordering::SeqCst) >= 1
        });

        stop_within_five_seconds(&gate);
        let frozen = ticks.load(Ordering::SeqCst);
        tick.notify_one();
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(
            ticks.load(Ordering::SeqCst),
            frozen,
            "a nested face ran after the stop returned"
        );

        gate.start().expect("a start off the drive thread");
        wait_until("the face to resume", || {
            ticks.load(Ordering::SeqCst) > frozen
        });
        done.store(true, Ordering::SeqCst);
        tick.notify_one();
        drive.join().expect("the drive thread");
    }

    /// A drive that has ended has nobody left to park, so a stop made afterwards
    /// must not wait for it.
    #[test]
    fn a_stop_does_not_wait_for_a_drive_that_is_gone() {
        let gate = Arc::new(ReadGate::new(true));
        gate.mark_opened();
        runtime().block_on(Pausable::new(gate.clone(), async {}));
        stop_within_five_seconds(&gate);
    }

    /// A stop waits for EVERY gated future of the session, not for one of them: once each
    /// face is a task of its own, callbacks run on several threads. Two futures on threads
    /// of their own are each inside a step that blocks, the second for three times as long
    /// as the first; the stop made while both are in flight returns only when both are over,
    /// and after it neither runs until a start.
    #[test]
    fn a_stop_waits_for_every_gated_task() {
        let gate = Arc::new(ReadGate::new(true));
        gate.mark_opened();
        let done = Arc::new(AtomicBool::new(false));
        let polls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let in_flight = [
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        ];
        let steps_ms = [40u64, 120];
        let drives: Vec<_> = (0..2)
            .map(|i| {
                let (gate, polls, done, in_flight) = (
                    gate.clone(),
                    polls.clone(),
                    done.clone(),
                    in_flight[i].clone(),
                );
                let step = steps_ms[i];
                std::thread::spawn(move || {
                    runtime().block_on(Pausable::new(gate, async move {
                        while !done.load(Ordering::SeqCst) {
                            in_flight.store(true, Ordering::SeqCst);
                            std::thread::sleep(std::time::Duration::from_millis(step));
                            polls.fetch_add(1, Ordering::SeqCst);
                            in_flight.store(false, Ordering::SeqCst);
                            tokio::task::yield_now().await;
                        }
                    }));
                })
            })
            .collect();

        wait_until("both steps in flight", || {
            in_flight[0].load(Ordering::SeqCst) && in_flight[1].load(Ordering::SeqCst)
        });
        stop_within_five_seconds(&gate);
        assert!(
            !in_flight[0].load(Ordering::SeqCst) && !in_flight[1].load(Ordering::SeqCst),
            "the stop returned while a step of one of the futures was still running"
        );
        let frozen = polls.load(Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(
            polls.load(Ordering::SeqCst),
            frozen,
            "a future ran after the stop returned"
        );

        gate.start().expect("a start off a callback");
        wait_until("the futures to resume", || {
            polls.load(Ordering::SeqCst) > frozen
        });
        done.store(true, Ordering::SeqCst);
        for drive in drives {
            drive.join().expect("a drive thread");
        }
    }

    /// "Inside a callback" is a property of ONE gate: a callback of one session may stop
    /// another session, which waits for that session's futures and not for itself.
    #[test]
    fn a_callback_of_one_session_may_stop_another() {
        let first = Arc::new(ReadGate::new(true));
        first.mark_opened();
        let second = Arc::new(ReadGate::new(true));
        second.mark_opened();
        let (tx, rx) = mpsc::channel();
        let (first_in, second_in) = (first.clone(), second.clone());
        std::thread::spawn(move || {
            runtime().block_on(Pausable::new(first_in, async move {
                let _ = tx.send((second_in.stop(), second_in.is_running()));
            }));
        });
        let seen = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("a stop of another session from a callback did not return");
        assert_eq!(
            seen,
            (Ok(()), false),
            "a callback of one session is not a callback of the other"
        );
    }

    #[cfg(feature = "peer")]
    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|text| (*text).to_owned()).collect()
    }

    /// R3073 -- scouting does not dial a locator the config states as an endpoint, and keeps the
    /// rest of the node's locators: the stated endpoint has a schedule of its own, and a second
    /// link to the same node is refused by it (one link per node), which sent the endpoint back to
    /// its retry schedule and the open through `scouting/delay`.
    #[cfg(feature = "peer")]
    #[test]
    fn scouting_does_not_dial_a_locator_the_config_states() {
        let configured = strings(&["tcp/127.0.0.1:7447"]);
        // Only the stated one: nothing is left, and the node is ignored.
        assert!(
            scouted_locators_to_dial(&configured, &strings(&["tcp/127.0.0.1:7447"])).is_empty()
        );
        // Another of the node's locators stays a way in.
        assert_eq!(
            scouted_locators_to_dial(
                &configured,
                &strings(&["tcp/127.0.0.1:7447", "tcp/10.0.0.7:7447"])
            ),
            strings(&["tcp/10.0.0.7:7447"])
        );
        // Nothing stated: nothing is removed.
        assert_eq!(
            scouted_locators_to_dial(&[], &strings(&["tcp/127.0.0.1:7447"])),
            strings(&["tcp/127.0.0.1:7447"])
        );
    }

    /// An endpoint's `#` configuration tail is not part of its locator, and its `?` metadata is:
    /// upstream's `to_locator` drops the first and keeps the second, and a scouted locator has
    /// no tail to begin with.
    #[cfg(feature = "peer")]
    #[test]
    fn an_endpoints_tail_is_not_its_locator_and_its_metadata_is() {
        assert_eq!(endpoint_locator("tcp/127.0.0.1:7447"), "tcp/127.0.0.1:7447");
        assert_eq!(
            endpoint_locator("tcp/127.0.0.1:7447#iface=lo"),
            "tcp/127.0.0.1:7447"
        );
        assert_eq!(
            endpoint_locator("udp/127.0.0.1:7447?rel=1#iface=lo"),
            "udp/127.0.0.1:7447?rel=1"
        );
        let with_tail = strings(&["tcp/127.0.0.1:7447#retry_period_init_ms=100"]);
        assert!(scouted_locators_to_dial(&with_tail, &strings(&["tcp/127.0.0.1:7447"])).is_empty());
        // Metadata makes it another locator: the reliable and unreliable links of one address.
        let reliable = strings(&["udp/127.0.0.1:7447?rel=1"]);
        assert_eq!(
            scouted_locators_to_dial(&reliable, &strings(&["udp/127.0.0.1:7447"])),
            strings(&["udp/127.0.0.1:7447"])
        );
    }

    /// The stance of a pico-shaped peer, as `wz-capi-pico` opens one.
    #[cfg(feature = "peer")]
    fn peer_stance() -> OpenStance {
        OpenStance {
            tx_queue: TxQueueConf::pico_of_snapshot(
                &SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
            batch_size: DEFAULT_BATCH_SIZE,
            lease_ms: DEFAULT_LEASE_MS,
            keep_alive: KeepAliveConf::PICO,
            sn_resolution: SnResolution::default(),
            link_rx: LinkRxConf::default(),
            accept: AcceptBounds::default(),
            offer: SessionOffer::universal(),
            zid: None,
            start_read_task: true,
            timestamping: TimestampingEnabled::default(),
            shm_clients: crate::faces::no_shm_clients(),
            local_delivery: LocalDeliveryDrain::DriveTask,
            liveliness_to_self: false,
            scouting: None,
            initial_interest: true,
            reply_keys: Default::default(),
            gossip: None,
            listen_phase: ListenPhase::SHIPPED,
            face_drive: FaceDrive::Serial,
            auth: None,
            policy: crate::node_policy::NodePolicy::default(),
            namespace: None,
            gateway_south: wz_session_core::region_partition::SouthPartition::Auto,
            groups: Vec::new(),
            session_defaults: Default::default(),
            #[cfg(feature = "time-base")]
            time_base: None,
            session_policy: SessionPolicy::of_original(
                wz_session_core::policy::Original::ZenohPico,
            ),
            session_limits: wz_session_core::limits::SessionLimits::defaults(),
            runtime_limits: wz_session_core::limits::RuntimeLimits::defaults(),
            key_gate: OutboundKeyGate::of_policy(&SessionPolicy::of_original(
                wz_session_core::policy::Original::ZenohPico,
            )),
            pending_gets: crate::pending_gets::PendingGetBounds::UNBOUNDED,
            #[cfg(feature = "app-transport")]
            app_transport: None,
            link_defaults: LinkDefaults::default(),
        }
    }

    /// The registry an open makes holds the snapshot its stance handed it, not the build's.
    #[cfg(feature = "peer")]
    #[test]
    fn the_registry_an_open_makes_holds_the_snapshot_of_its_stance() {
        use wz_runtime_tokio::policy::CrossingLinks;
        let mut handed = peer_stance().session_policy;
        let other = match handed.crossing_links() {
            CrossingLinks::TieByZid => CrossingLinks::KeepEach,
            CrossingLinks::KeepEach => CrossingLinks::TieByZid,
        };
        if handed.select_crossing_links(other).is_err() {
            // The build allows one value: there is no other snapshot to hand.
            return;
        }
        let state = open_blocking(
            Vec::new(),
            Vec::new(),
            SessionTls::default(),
            WhatAmI::Peer,
            DialPhase::ONCE,
            OpenStance {
                session_policy: handed,
                ..peer_stance()
            },
        )
        .expect("a peer with nothing to dial or bind opens alone");
        assert_eq!(*state.shared.session_policy(), handed);
        assert_ne!(*state.shared.session_policy(), peer_stance().session_policy);
        state.close();
    }

    /// The registry an open makes holds the keys its local plane declares to the gate its stance
    /// states, zenoh's `Canon` and zenoh-pico's `AsHeld` alike, and not one of its own. Turned red
    /// by a plane that states `Canon` whatever the calling ABI said.
    #[cfg(feature = "peer")]
    #[test]
    fn the_registry_an_open_makes_holds_the_key_gate_of_its_stance() {
        for gate in [OutboundKeyGate::Canon, OutboundKeyGate::AsHeld] {
            let state = open_blocking(
                Vec::new(),
                Vec::new(),
                SessionTls::default(),
                WhatAmI::Peer,
                DialPhase::ONCE,
                OpenStance {
                    key_gate: gate,
                    ..peer_stance()
                },
            )
            .expect("a peer with nothing to dial or bind opens alone");
            assert_eq!(state.shared.local_session().actions().params.key_gate, gate);
            state.close();
        }
    }

    /// Two groups of one session on one port.
    #[cfg(all(feature = "peer", feature = "multicast-transport"))]
    fn groups_on_one_port(first: &str, second: &str, port: u16) -> Vec<GroupJoin> {
        use wz_capi_port::group::{GroupDeclarations, GroupProfile};
        let join = |endpoint: String, index: usize| GroupJoin {
            endpoint,
            profile: GroupProfile {
                lease_ms: 10_000,
                join_interval_ms: 100,
                max_sessions: None,
                seq_num_res: wz_session_core::policy::SnResolution::Bits32,
                req_id_res: 0x02,
                batch_size: 2_048,
                is_qos: false,
                compression: false,
            },
            is_shm: false,
            declarations: GroupDeclarations::Entities,
            slot: wz_session_core::link_restriction::LinkSlot::group(index),
            loopback: None,
        };
        vec![
            join(format!("udp/{first}:{port}#iface=127.0.0.1"), 0),
            join(format!("udp/{second}:{port}#iface=127.0.0.1"), 1),
        ]
    }

    /// Two groups on one port over the host's sockets are refused before any is joined exactly
    /// where the host tells no destination; where it does, each link keeps its own group's
    /// datagrams and the open goes on (whether the host then joins the groups is the host's).
    /// Red when the drive refuses groups its links tell apart, or joins groups they cannot.
    #[cfg(all(feature = "peer", feature = "multicast-transport"))]
    #[test]
    fn two_groups_on_one_port_are_refused_only_where_the_links_cannot_tell_them_apart() {
        let port = std::net::UdpSocket::bind("0.0.0.0:0")
            .and_then(|probe| probe.local_addr())
            .expect("a free port")
            .port();
        let opened = open_blocking(
            Vec::new(),
            Vec::new(),
            SessionTls::default(),
            WhatAmI::Peer,
            DialPhase::ONCE,
            OpenStance {
                groups: groups_on_one_port("239.255.77.21", "239.255.77.22", port),
                ..peer_stance()
            },
        );
        let refused = matches!(opened, Err(OpenError::GroupsNotToldApart));
        assert_eq!(
            refused,
            !wz_runtime_tokio::UdpDriver::GROUP_LINKS_TELL_DESTINATION,
            "{:?}",
            opened.as_ref().err()
        );
        if let Ok(state) = opened {
            state.close();
        }
    }

    /// Over the program's transport, which hands a link no destination, two groups on one port are
    /// refused before any is joined, whatever the host's sockets could tell: the program sees no
    /// open of either. Red when the drive reads the host's answer for a transport it does not use.
    #[cfg(all(
        feature = "peer",
        feature = "multicast-transport",
        feature = "app-transport"
    ))]
    #[test]
    fn two_groups_on_one_port_over_the_programs_transport_are_refused() {
        use std::sync::{Arc, Mutex};
        use wz_runtime_tokio::app_link::{host_transport, AppPort};
        use wz_session_core::app_link_table::{AppLinkKind, LinkHandle, ProgramOpen, ProgramSend};

        /// A program's stack that notes each open it is asked for and makes none.
        struct Asked(Arc<Mutex<Vec<String>>>);
        impl AppPort for Asked {
            fn open(&self, _link: LinkHandle, _kind: AppLinkKind, locator: &str) -> ProgramOpen {
                self.0.lock().unwrap().push(locator.into());
                ProgramOpen::Refused
            }
            fn send(&self, _link: LinkHandle, _bytes: &[u8]) -> ProgramSend {
                ProgramSend::Closed
            }
            fn close(&self, _link: LinkHandle) {}
        }

        let asked = Arc::new(Mutex::new(Vec::new()));
        let opened = open_blocking(
            Vec::new(),
            Vec::new(),
            SessionTls::default(),
            WhatAmI::Peer,
            DialPhase::ONCE,
            OpenStance {
                groups: groups_on_one_port("239.7.7.1", "239.7.7.2", 7451),
                app_transport: Some(host_transport(Box::new(Asked(Arc::clone(&asked))))),
                ..peer_stance()
            },
        );
        assert!(
            matches!(opened, Err(OpenError::GroupsNotToldApart)),
            "{:?}",
            opened.as_ref().err()
        );
        assert!(
            asked.lock().unwrap().is_empty(),
            "no group was opened: {:?}",
            asked.lock().unwrap()
        );
    }

    /// The tokio engine's form of one session in two groups, over the program's transport: each
    /// group is a link of its own opened with its own locator; the session lists the member of
    /// each, its put reaches both and each member's put reaches it; the members of one group never
    /// see the other's traffic, the session forwarding nothing between its groups. A group whose
    /// profile admits one member turns a second away. Red when a session joins only its first
    /// group, dispatches one group's datagrams to another, or reads a group's cap off another.
    #[cfg(all(
        feature = "peer",
        feature = "multicast-transport",
        feature = "app-transport"
    ))]
    #[test]
    fn two_groups_over_the_programs_stack() {
        use std::sync::{Arc, Mutex};
        use std::time::{Duration, Instant};
        use wz_capi_port::group::{GroupDeclarations, GroupJoin, GroupProfile};
        use wz_capi_port::{SessionApi, SubscriberSink, WireKey};
        use wz_session_core::locality::Locality;
        use wz_session_core::publish_options::PublishOptions;
        use wz_session_core::sink::SampleRef;

        const FIRST: &str = "udp/239.7.7.1:7451#iface=lan7";
        const SECOND: &str = "udp/239.7.7.2:7452#iface=lan7";
        let join = |endpoint: &str, index: usize, cap: Option<usize>| GroupJoin {
            endpoint: endpoint.to_owned(),
            profile: GroupProfile {
                lease_ms: 10_000,
                join_interval_ms: 100,
                max_sessions: cap,
                seq_num_res: SnResolution::default(),
                req_id_res: 0x02,
                batch_size: 2_048,
                is_qos: false,
                compression: false,
            },
            is_shm: false,
            declarations: GroupDeclarations::Entities,
            slot: wz_session_core::link_restriction::LinkSlot::group(index),
            loopback: None,
        };
        let groups = Arc::new(wz_capi_port::test_groups::Groups::default());
        let open = |member: u8, joins: Vec<GroupJoin>| {
            open_blocking(
                Vec::new(),
                Vec::new(),
                SessionTls::default(),
                WhatAmI::Peer,
                DialPhase::ONCE,
                OpenStance {
                    zid: ConfiguredZid::from_wire(&[member; 4]),
                    groups: joins,
                    app_transport: Some(groups.transport(member)),
                    ..peer_stance()
                },
            )
            .expect("the member joins its groups over the program's stack")
        };
        let eventually = |what: &str, done: &mut dyn FnMut() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !done() {
                assert!(Instant::now() < deadline, "timed out waiting for {what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let members = |state: &SessionState| {
            let mut zids = state.shared.group_member_zids();
            zids.sort();
            zids
        };
        let zid = |member: u8| vec![member; 4];
        let subscribe = |state: &SessionState| {
            let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
            let into = Arc::clone(&heard);
            state
                .shared
                .declare_entity_on_wire(
                    "demo/two/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::EntityOrder::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                            into.lock().unwrap().push(sample.payload.to_vec());
                        }),
                    ),
                )
                .expect("a session with ids left declares");
            heard
        };
        let put = |state: &SessionState, key: &str, payload: &[u8]| {
            state
                .shared
                .publish_all(
                    key,
                    payload,
                    &PublishOptions::put().with_locality(Locality::Remote),
                )
                .expect("a put the groups carry");
        };
        let holds = |heard: &Arc<Mutex<Vec<Vec<u8>>>>, payload: &[u8]| {
            heard.lock().unwrap().iter().any(|p| p == payload)
        };

        // The first group admits one member of the session's in both; the second states no cap.
        let both = open(1, vec![join(FIRST, 0, Some(1)), join(SECOND, 1, None)]);
        assert_eq!(
            groups.opened_by(1),
            [FIRST.to_owned(), SECOND.to_owned()],
            "one group link a group, each opened with its own locator"
        );
        let first = open(2, vec![join(FIRST, 0, None)]);
        let second = open(3, vec![join(SECOND, 0, None)]);
        eventually(
            "each session to list the members of its groups",
            &mut || {
                members(&both) == [zid(2), zid(3)]
                    && members(&first) == [zid(1)]
                    && members(&second) == [zid(1)]
            },
        );
        let at_both = subscribe(&both);
        let at_first = subscribe(&first);
        let at_second = subscribe(&second);
        put(&both, "demo/two/both", b"from-both");
        put(&first, "demo/two/first", b"from-first");
        put(&second, "demo/two/second", b"from-second");
        eventually("each put to reach the members of its group", &mut || {
            holds(&at_first, b"from-both")
                && holds(&at_second, b"from-both")
                && holds(&at_both, b"from-first")
                && holds(&at_both, b"from-second")
        });
        assert!(
            !holds(&at_first, b"from-second"),
            "the first heard the second group"
        );
        assert!(
            !holds(&at_second, b"from-first"),
            "the second heard the first group"
        );

        // A second member of the capped group is turned away; the other group's cap is its own.
        let capped_out = open(4, vec![join(FIRST, 0, None)]);
        let other = open(5, vec![join(SECOND, 0, None)]);
        eventually("the newcomers to list the session in both", &mut || {
            members(&capped_out).contains(&zid(1)) && members(&other).contains(&zid(1))
        });
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            members(&both),
            [zid(2), zid(3), zid(5)],
            "the capped group keeps its one member; the other admits both of its own"
        );
        for state in [&other, &capped_out, &second, &first, &both] {
            state.close();
        }
    }

    /// The node clock an open makes stamps by the `clock-quality-stamping` value of its stance's
    /// snapshot: no reference is reported for it, so it withholds the stamp of data exactly when
    /// the value is `trusted-only`.
    #[cfg(feature = "peer")]
    #[test]
    fn the_clock_an_open_makes_stamps_by_the_snapshot_of_its_stance() {
        use wz_runtime_tokio::node_clock::DataStamp;
        use wz_runtime_tokio::policy::ClockQualityStamping;
        let mut opened = 0;
        for value in [
            ClockQualityStamping::Always,
            ClockQualityStamping::TrustedOnly,
        ] {
            let mut handed = peer_stance().session_policy;
            if handed.select_clock_quality_stamping(value).is_err() {
                continue;
            }
            let state = open_blocking(
                Vec::new(),
                Vec::new(),
                SessionTls::default(),
                WhatAmI::Peer,
                DialPhase::ONCE,
                OpenStance {
                    // A peer holds a clock only when its map says so.
                    timestamping: TimestampingEnabled::all(true),
                    session_policy: handed,
                    ..peer_stance()
                },
            )
            .expect("a peer with nothing to dial or bind opens alone");
            assert!(state.shared.node_hlc().is_stamping());
            assert_eq!(
                state.shared.node_hlc().data_stamp() == DataStamp::Withheld,
                value == ClockQualityStamping::TrustedOnly,
                "{}",
                value.id()
            );
            state.close();
            opened += 1;
        }
        assert!(opened >= 1, "the build's domain holds at least its default");
    }

    /// Set on a child process of this test binary that a clock-bound test starts: the child
    /// opens what its test opens and prints what came of it.
    #[cfg(feature = "peer")]
    const CLOCK_BOUND_CHILD: &str = "WZ_CAPI_CORE_CLOCK_BOUND_CHILD";

    /// What the open of the test `test` came to in a process of its own whose `UHLC_MAX_DELTA_MS`
    /// is `stated`: `refused` or `opened`. A process of its own because the variable is the
    /// process's: set in this one, it would refuse the clock of every test running beside it.
    #[cfg(feature = "peer")]
    fn open_under_stated_bound(test: &str, stated: &str) -> String {
        let output = std::process::Command::new(std::env::current_exe().expect("this test binary"))
            .args(["--exact", test, "--nocapture", "--test-threads=1"])
            .env(CLOCK_BOUND_CHILD, "1")
            .env("UHLC_MAX_DELTA_MS", stated)
            .stdin(std::process::Stdio::null())
            .output()
            .expect("run the open in a process of its own");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success(),
            "the child under `{stated}` failed:\n{stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        // The test harness prints the child's line after the test's own name on the same line,
        // so the mark is looked for anywhere in a line.
        stdout
            .lines()
            .find_map(|line| {
                line.split_once("CLOCK-BOUND-OPEN ")
                    .map(|(_, verdict)| verdict)
            })
            .map(str::to_owned)
            .unwrap_or_else(|| panic!("the child under `{stated}` ran no open:\n{stdout}"))
    }

    /// The child's half of a clock-bound test: print what `opened` came to.
    #[cfg(feature = "peer")]
    fn report_clock_bound_open<S>(opened: Result<S, OpenError>, close: impl FnOnce(S)) {
        let verdict = match opened {
            Ok(state) => {
                close(state);
                "opened"
            }
            // The reason the caller is given is the clock's own, naming the variable.
            Err(OpenError::ClockRefused(refused)) => {
                assert!(
                    refused.to_string().contains("UHLC_MAX_DELTA_MS"),
                    "{refused}"
                );
                "refused"
            }
            Err(other) => panic!("the open failed otherwise: {other:?}"),
        };
        std::println!("CLOCK-BOUND-OPEN {verdict}");
    }

    /// An open whose node is to have a clock fails when `UHLC_MAX_DELTA_MS` states a bound the
    /// clock does not honour, and opens under one it does: a session that stamps nothing in place
    /// of the clock it was asked for would be a silent fallback.
    #[cfg(feature = "peer")]
    #[test]
    fn an_open_whose_stated_clock_bound_is_refused_fails() {
        const NAME: &str = "drive::tests::an_open_whose_stated_clock_bound_is_refused_fails";
        if std::env::var_os(CLOCK_BOUND_CHILD).is_some() {
            let opened = open_blocking(
                Vec::new(),
                Vec::new(),
                SessionTls::default(),
                WhatAmI::Peer,
                DialPhase::ONCE,
                OpenStance {
                    // A peer holds a clock only when its map says so.
                    timestamping: TimestampingEnabled::all(true),
                    ..peer_stance()
                },
            );
            report_clock_bound_open(opened, |state| state.close());
            return;
        }
        assert_eq!(open_under_stated_bound(NAME, "soon"), "refused");
        assert_eq!(
            open_under_stated_bound(
                NAME,
                &wz_session_core::caps::CLOCK_MAX_FORWARD_STEP_MS.to_string()
            ),
            "opened",
            "the control: the build's own bound"
        );
    }

    /// The router node's open, which builds its clock in its forwarder, fails the same way.
    #[cfg(feature = "router-node")]
    #[test]
    fn a_router_node_whose_stated_clock_bound_is_refused_fails_to_open() {
        const NAME: &str =
            "drive::tests::a_router_node_whose_stated_clock_bound_is_refused_fails_to_open";
        if std::env::var_os(CLOCK_BOUND_CHILD).is_some() {
            let listen = vec![format!(
                "tcp/127.0.0.1:{}",
                wz_runtime_tokio_test_support::free_port()
            )];
            let opened = open_router_blocking(
                NodeRole::Router,
                Vec::new(),
                listen,
                CapiTlsConfig::default(),
                DialPhase::ONCE,
                OpenStance {
                    timestamping: TimestampingEnabled::all(true),
                    ..peer_stance()
                },
            );
            report_clock_bound_open(opened, |state| state.close());
            return;
        }
        assert_eq!(open_under_stated_bound(NAME, "soon"), "refused");
        assert_eq!(
            open_under_stated_bound(
                NAME,
                &wz_session_core::caps::CLOCK_MAX_FORWARD_STEP_MS.to_string()
            ),
            "opened",
            "the control: the build's own bound"
        );
    }

    /// A router node asks a get through the port by its own face on every link: an order that
    /// states a set of links is refused by that statement, and one whose key has no canon form
    /// within the bound as a key the node does not hold, each letting go of its callback in the
    /// call. The CONTROL is a query whose key's form fits, which the node asks. Turned red by a
    /// node that asks a get on a set it does not read, or that reads no form of its order (the
    /// long key then asked as given).
    #[cfg(all(feature = "router-node", feature = "query"))]
    #[test]
    fn a_router_node_asks_a_get_in_its_orders_form_on_every_link() {
        use std::sync::atomic::AtomicUsize;
        use wz_capi_port::{GetOf, GetOrder, Refusal, StatementNotHonoured};
        use wz_session_core::keyexpr_canon::KeyexprDialect;
        use wz_session_core::link_restriction::LinkRestriction;

        /// Counts the callback's drop.
        struct Dropped(Arc<AtomicUsize>);
        impl Drop for Dropped {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let listen = vec![format!(
            "tcp/127.0.0.1:{}",
            wz_runtime_tokio_test_support::free_port()
        )];
        let node = open_router_blocking(
            NodeRole::Router,
            Vec::new(),
            listen,
            CapiTlsConfig::default(),
            DialPhase::ONCE,
            peer_stance(),
        )
        .unwrap_or_else(|_| panic!("the node opens"));
        let dropped = Arc::new(AtomicUsize::new(0));
        let ask = |order: &GetOrder<'_>| {
            let gone = Dropped(Arc::clone(&dropped));
            wz_capi_port::SessionApi::issue_get(
                &node,
                order,
                None,
                wz_capi_port::ReplyCallback::shared(
                    move |_view: &wz_session_core::reply_sink::ReplyRef<'_>| {
                        let _ = &gone;
                    },
                ),
            )
        };
        let opts = wz_session_core::query_options::QueryOptions::get();
        let query = opts.ask();
        let wire = wz_capi_port::WireKey::literal();
        let in_form = |keyexpr| GetOrder {
            canon: Some(KeyexprDialect::Pico),
            ..GetOrder::plain(keyexpr, &wire, GetOf::Query(&query))
        };
        assert!(
            ask(&in_form("demo/node/**/*")).is_ok(),
            "CONTROL: a form within the bound is asked"
        );
        let refused = dropped.load(Ordering::SeqCst);
        let on_set = GetOrder {
            links: LinkRestriction::only([1]).expect("one slot"),
            ..GetOrder::plain("demo/node/a", &wire, GetOf::Query(&query))
        };
        assert_eq!(
            ask(&on_set),
            Err(Refusal::NotHonoured(StatementNotHonoured::Links))
        );
        let long = format!(
            "demo/node/{}",
            "x".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES)
        );
        assert_eq!(ask(&in_form(&long)), Err(Refusal::KeyTooLong));
        assert!(
            dropped.load(Ordering::SeqCst) >= refused + 2,
            "each refused get let go of its callback in the call"
        );
        node.close();
    }

    /// The `seq_num_res` code of the first InitSyn a session dialling `stance` puts on the wire,
    /// read off a bare TCP listener that closes after the frame, so what is compared is the byte
    /// a peer receives and not a value the session reports of itself.
    ///
    /// The frame is the stream link's two-byte length and then the INIT: a header with the `S`
    /// flag (`0x40`) when sizes follow, the version, a byte whose high nibble is the zid's length
    /// less one, the zid, and the byte `|x|x|x|x|RID|FSN|` of the two resolutions.
    #[cfg(feature = "peer")]
    fn advertised_sn_code(stance: OpenStance) -> u8 {
        use std::io::Read as _;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a listener");
        let port = listener.local_addr().expect("its port").port();
        let opener = std::thread::spawn(move || {
            // The peer closes after the InitSyn, so the open fails: what it sent is the subject.
            let _ = open_blocking(
                vec![format!("tcp/127.0.0.1:{port}")],
                Vec::new(),
                SessionTls::default(),
                WhatAmI::Peer,
                DialPhase::ONCE,
                stance,
            );
        });
        let (mut stream, _) = listener.accept().expect("the session dials");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("a read timeout");
        let mut length = [0u8; 2];
        stream.read_exact(&mut length).expect("the frame's length");
        let mut frame = vec![0u8; u16::from_le_bytes(length) as usize];
        stream.read_exact(&mut frame).expect("the frame");
        assert_eq!(frame[0] & 0x1F, 0x01, "the first message is an INIT");
        assert_eq!(frame[0] & 0x20, 0, "it is an InitSyn, not an InitAck");
        assert_ne!(
            frame[0] & 0x40,
            0,
            "a session that states its sizes sets the S flag: {frame:02x?}"
        );
        let zid_len = usize::from(frame[2] >> 4) + 1;
        let resolutions = frame[3 + zid_len];
        drop(stream);
        drop(listener);
        opener.join().expect("the opener thread");
        resolutions & 0x03
    }

    /// Each width of the `sn-resolution` policy reaches the wire as its own code in the InitSyn,
    /// and the default is the 32 bits both originals advertise. One test names every value, so a
    /// width that a build could state and the session did not carry has a row that fails.
    #[cfg(feature = "peer")]
    #[test]
    fn the_init_syn_advertises_the_width_the_sn_resolution_policy_states() {
        let expected = [
            (SnResolution::Bits32, 0x02),
            (SnResolution::Bits8, 0x00),
            (SnResolution::Bits16, 0x01),
            (SnResolution::Bits64, 0x03),
        ];
        assert_eq!(expected.len(), SnResolution::WIDTHS.len());
        for (width, code) in expected {
            let stance = OpenStance {
                sn_resolution: width,
                ..peer_stance()
            };
            assert_eq!(
                advertised_sn_code(stance),
                code,
                "{} is advertised as the two-bit code {code}",
                width.id()
            );
        }
    }

    #[cfg(feature = "peer")]
    fn open_peer(connect: Vec<String>, listen: Vec<String>) -> Result<SessionState, OpenError> {
        open_blocking(
            connect,
            listen,
            SessionTls::default(),
            WhatAmI::Peer,
            DialPhase::ONCE,
            peer_stance(),
        )
    }

    /// `stance` with its `local-queryable` policy on, as zenoh's sessions run: a get the session
    /// asks reaches its own queryables, which a pico-shaped stance's policy keeps off.
    #[cfg(all(
        feature = "peer",
        feature = "query",
        feature = "queryable",
        feature = "local-queryable"
    ))]
    fn asking_itself(mut stance: OpenStance) -> OpenStance {
        stance
            .session_policy
            .select_local_queryable(wz_session_core::policy::LocalQueryable::On)
            .expect("a build of local-queryable holds on in its domain");
        stance
    }

    /// The close ends a get of the session's own that a query the program keeps on the session's
    /// own queryable holds open, and returns though the query is still kept and nobody releases
    /// it before the close returns: the get's end is handed out at the close, once, and the query's release after
    /// it ends nothing more, as the cooperative engine's close ends its gets. The CONTROL is the
    /// get, open before the close. Turned red by a close that joins the gets it did not end
    /// (`LiveGets::end_all` not called), which waits for the release for ever, or a release that
    /// hands the end out again.
    #[cfg(all(
        feature = "peer",
        feature = "query",
        feature = "queryable",
        feature = "local-queryable"
    ))]
    #[test]
    fn a_close_ends_a_get_a_kept_query_holds_open_and_returns() {
        use std::sync::atomic::AtomicUsize;
        use std::sync::mpsc::channel;
        use std::sync::Mutex;
        use std::time::{Duration, Instant};

        /// The get's callback's own drop: counted.
        struct Ends(Arc<AtomicUsize>);
        impl Drop for Ends {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        let state = Arc::new(
            open_blocking(
                Vec::new(),
                vec!["tcp/127.0.0.1:0".to_owned()],
                SessionTls::default(),
                WhatAmI::Peer,
                DialPhase::ONCE,
                asking_itself(peer_stance()),
            )
            .expect("a listening peer opens"),
        );
        let kept: Arc<Mutex<Option<wz_capi_port::QueryRow>>> = Arc::default();
        let (keeping, session) = (Arc::clone(&kept), Arc::downgrade(&state.shared));
        let sink = wz_capi_port::QueryableSink::shared(move |_, row, _queryable| {
            let Some(session) = session.upgrade() else {
                return;
            };
            if let Ok(Some(row)) = wz_capi_port::SessionApi::keep_query(&*session, row) {
                *keeping.lock().unwrap() = Some(row);
            }
        });
        wz_capi_port::SessionApi::declare_entity_on_wire(
            &*state.shared,
            "demo/close/kept",
            wz_capi_port::WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::queryable(
                wz_session_core::locality::Locality::Any,
                true,
                false,
                sink,
            ),
        )
        .expect("the session declares its queryable");
        let ends = Arc::new(AtomicUsize::new(0));
        let end = Ends(Arc::clone(&ends));
        let callback = wz_capi_port::ReplyCallback::shared(move |_| {
            let _ = &end;
        });
        let mut opts = wz_session_core::query_options::QueryOptions::get();
        opts.allowed_destination = wz_session_core::locality::Locality::Any;
        let asked = wz_capi_port::SessionApi::issue_get(
            &*state.shared,
            &wz_capi_port::GetOrder::plain(
                "demo/close/kept",
                &wz_capi_port::WireKey::literal(),
                wz_capi_port::GetOf::Query(&opts.ask()),
            ),
            None,
            callback,
        );
        assert!(asked.is_ok(), "{asked:?}");
        let deadline = Instant::now() + Duration::from_secs(5);
        while kept.lock().unwrap().is_none() {
            assert!(Instant::now() < deadline, "the queryable keeps the query");
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(
            ends.load(Ordering::SeqCst),
            0,
            "CONTROL: the kept query holds the get open"
        );
        // On a thread of its own, so a close that waits for the release fails the test, not
        // hangs it; the release is made on this thread, after the close.
        let (returned, closed) = channel::<usize>();
        let closing = {
            let (state, ends) = (Arc::clone(&state), Arc::clone(&ends));
            std::thread::spawn(move || {
                state.close();
                let _ = returned.send(ends.load(Ordering::SeqCst));
            })
        };
        assert_eq!(
            closed
                .recv_timeout(Duration::from_secs(5))
                .expect("the close returns with the query still kept"),
            1,
            "the close handed the get's end out"
        );
        closing.join().expect("the close returns");
        let row = kept.lock().unwrap().take().expect("the kept query");
        wz_capi_port::SessionApi::release_query(&*state.shared, row);
        assert_eq!(ends.load(Ordering::SeqCst), 1, "once");
    }

    /// A session whose ABI bounds its pending queries refuses the get past the bound before it is
    /// asked, its callback let go of within the call, as the cooperative engine's table of pending
    /// gets does and with the refusal it answers, and admits a get again once the one pending
    /// ended. The CONTROL is the first get, held open by the query the session's own queryable
    /// keeps. Turned red by a get past the bound that is asked (`PendingGets::admit` not read in
    /// `get_reaching`), or a place not given back at the get's end.
    #[cfg(all(
        feature = "peer",
        feature = "query",
        feature = "queryable",
        feature = "local-queryable"
    ))]
    #[test]
    fn a_get_past_the_pending_bound_is_refused_and_one_ended_gives_its_place_back() {
        use std::sync::atomic::AtomicUsize;
        use std::sync::Mutex;
        use std::time::{Duration, Instant};

        /// The get's callback's own drop: counted.
        struct Ends(Arc<AtomicUsize>);
        impl Drop for Ends {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        /// Ask a get of the session's own queryable, whose callback's drop counts in `ends`.
        fn ask(
            state: &SessionState,
            ends: &Arc<AtomicUsize>,
        ) -> Result<usize, wz_capi_port::Refusal> {
            let end = Ends(Arc::clone(ends));
            let callback = wz_capi_port::ReplyCallback::shared(move |_| {
                let _ = &end;
            });
            let mut opts = wz_session_core::query_options::QueryOptions::get();
            opts.allowed_destination = wz_session_core::locality::Locality::Any;
            wz_capi_port::SessionApi::issue_get(
                &*state.shared,
                &wz_capi_port::GetOrder::plain(
                    "demo/bound/kept",
                    &wz_capi_port::WireKey::literal(),
                    wz_capi_port::GetOf::Query(&opts.ask()),
                ),
                None,
                callback,
            )
        }

        let state = open_blocking(
            Vec::new(),
            vec!["tcp/127.0.0.1:0".to_owned()],
            SessionTls::default(),
            WhatAmI::Peer,
            DialPhase::ONCE,
            OpenStance {
                pending_gets: crate::pending_gets::PendingGetBounds {
                    queries: Some(1),
                    liveliness_gets: None,
                },
                ..asking_itself(peer_stance())
            },
        )
        .expect("a listening peer opens");
        let kept: Arc<Mutex<Option<wz_capi_port::QueryRow>>> = Arc::default();
        let (keeping, session) = (Arc::clone(&kept), Arc::downgrade(&state.shared));
        let sink = wz_capi_port::QueryableSink::shared(move |_, row, _queryable| {
            let Some(session) = session.upgrade() else {
                return;
            };
            if let Ok(Some(row)) = wz_capi_port::SessionApi::keep_query(&*session, row) {
                *keeping.lock().unwrap() = Some(row);
            }
        });
        wz_capi_port::SessionApi::declare_entity_on_wire(
            &*state.shared,
            "demo/bound/kept",
            wz_capi_port::WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::queryable(
                wz_session_core::locality::Locality::Any,
                true,
                false,
                sink,
            ),
        )
        .expect("the session declares its queryable");
        let deadline = Instant::now() + Duration::from_secs(5);

        let first = Arc::new(AtomicUsize::new(0));
        assert!(
            ask(&state, &first).is_ok(),
            "CONTROL: the first get is asked"
        );
        while kept.lock().unwrap().is_none() {
            assert!(Instant::now() < deadline, "the queryable keeps the query");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(first.load(Ordering::SeqCst), 0, "the kept query holds it");

        let second = Arc::new(AtomicUsize::new(0));
        assert_eq!(
            ask(&state, &second),
            Err(wz_capi_port::Refusal::TableFull),
            "past the bound"
        );
        assert_eq!(
            second.load(Ordering::SeqCst),
            1,
            "its callback let go of within the call"
        );

        let row = kept.lock().unwrap().take().expect("the kept query");
        wz_capi_port::SessionApi::release_query(&*state.shared, row);
        while first.load(Ordering::SeqCst) == 0 {
            assert!(Instant::now() < deadline, "the release ends the first get");
            std::thread::sleep(Duration::from_millis(1));
        }
        // The place goes just after the callback, on the thread that let it go.
        let third = Arc::new(AtomicUsize::new(0));
        while ask(&state, &third).is_err() {
            assert!(
                Instant::now() < deadline,
                "the ended get gave its place back"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        state.close();
    }

    /// A session whose ABI bounds no pending get (zenoh's API, a zenoh-pico library whose objects
    /// are the heap's) asks a get with more gets pending than the build's bound, where one bounded
    /// at the build's value refuses it. The CONTROL is the bounded session. Turned red by a bound
    /// read from the build where the stance states none.
    #[cfg(all(feature = "peer", feature = "query"))]
    #[test]
    fn a_session_of_no_pending_bound_asks_past_the_builds_bound() {
        let past = wz_session_core::caps::MAX_PENDING_QUERIES;
        let ask = |state: &SessionState| {
            let mut opts = wz_session_core::query_options::QueryOptions::get();
            opts.allowed_destination = wz_session_core::locality::Locality::Remote;
            wz_capi_port::SessionApi::issue_get(
                &*state.shared,
                &wz_capi_port::GetOrder::plain(
                    "demo/unbound",
                    &wz_capi_port::WireKey::literal(),
                    wz_capi_port::GetOf::Query(&opts.ask()),
                ),
                None,
                wz_capi_port::ReplyCallback::shared(|_| {}),
            )
        };
        for (bounds, refused) in [
            (
                crate::pending_gets::PendingGetBounds {
                    queries: Some(past),
                    liveliness_gets: None,
                },
                true,
            ),
            (crate::pending_gets::PendingGetBounds::UNBOUNDED, false),
        ] {
            let state = open_blocking(
                Vec::new(),
                Vec::new(),
                SessionTls::default(),
                WhatAmI::Peer,
                DialPhase::ONCE,
                OpenStance {
                    pending_gets: bounds,
                    ..peer_stance()
                },
            )
            .expect("a peer opens");
            // The build's bound of gets held pending, each by its place.
            let held: Vec<_> = (0..past)
                .map(|_| {
                    state
                        .shared
                        .pending_queries
                        .admit()
                        .expect("a place within the build's bound")
                })
                .collect();
            assert_eq!(
                ask(&state) == Err(wz_capi_port::Refusal::TableFull),
                refused,
                "{bounds:?}"
            );
            drop(held);
            state.close();
        }
    }

    /// The close returns after a get's end that runs on a thread the drive is not: a get that
    /// reached nobody ends inside its issue, on the program's thread, and while its drop runs
    /// there a close made on a third thread waits for it, as zenoh-pico's close waits for the
    /// callbacks in flight, so a program may free what the callback reads once the close returns.
    /// The CONTROL is the close, not returned while the drop is held. Turned red by a close that
    /// joins no get of the session (`SharedSession::end_live_gets` not called, or a get's callback
    /// not counted in `get_reaching`).
    #[cfg(all(feature = "peer", feature = "query"))]
    #[test]
    fn a_close_returns_after_a_gets_end_running_on_another_thread() {
        use std::sync::atomic::AtomicBool;
        use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
        use std::sync::Mutex;
        use std::time::Duration;

        /// The get's callback's own drop: tells it began, waits for its release, marks it over.
        struct SlowEnd {
            entered: Mutex<Sender<()>>,
            release: Mutex<Receiver<()>>,
            over: Arc<AtomicBool>,
        }
        impl Drop for SlowEnd {
            fn drop(&mut self) {
                let _ = self.entered.lock().unwrap().send(());
                let _ = self
                    .release
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(5));
                self.over.store(true, Ordering::SeqCst);
            }
        }

        let state = open_peer(Vec::new(), vec!["tcp/127.0.0.1:0".to_owned()])
            .expect("a listening peer opens");
        let (entered, inside) = channel::<()>();
        let (release, released) = channel::<()>();
        let over = Arc::new(AtomicBool::new(false));
        let end = SlowEnd {
            entered: Mutex::new(entered),
            release: Mutex::new(released),
            over: Arc::clone(&over),
        };
        let callback = wz_capi_port::ReplyCallback::shared(move |_| {
            let _ = &end;
        });
        // Of the session's faces alone, of which it has none: no leg is issued, and the issue's own
        // hold, its last, lets the callback go on the asking thread.
        let mut opts = wz_session_core::query_options::QueryOptions::get();
        opts.allowed_destination = wz_session_core::locality::Locality::Remote;
        let (state, opts) = (&state, &opts);
        std::thread::scope(|scope| {
            let asking = scope.spawn(move || {
                wz_capi_port::SessionApi::issue_get(
                    &*state.shared,
                    &wz_capi_port::GetOrder::plain(
                        "demo/close/g",
                        &wz_capi_port::WireKey::literal(),
                        wz_capi_port::GetOf::Query(&opts.ask()),
                    ),
                    None,
                    callback,
                )
            });
            inside
                .recv_timeout(Duration::from_secs(5))
                .expect("the get's end runs on the asking thread");
            let (returned, closed) = channel::<bool>();
            let seen = Arc::clone(&over);
            let closing = scope.spawn(move || {
                state.close();
                let _ = returned.send(seen.load(Ordering::SeqCst));
            });
            assert_eq!(
                closed.recv_timeout(Duration::from_millis(200)),
                Err(RecvTimeoutError::Timeout),
                "CONTROL: the close waits while the get's end runs"
            );
            release.send(()).expect("the end waits for its release");
            assert!(
                closed
                    .recv_timeout(Duration::from_secs(5))
                    .expect("the end's return woke the close"),
                "the end was over before the close returned"
            );
            closing.join().expect("the close returns");
            assert_eq!(
                asking.join().expect("the get returns"),
                Ok(0),
                "the get reached nobody"
            );
        });
    }

    /// A caller's first call after `z_open` finds the peer the open dialled.
    ///
    /// The open is released when the link has connected, and the face is registered by a
    /// task of the drive thread a moment after: a `z_get` issued on the calling thread
    /// straight after the open fans over the registry, found it empty, completed with no
    /// query on the wire, and the peer's queryable waited for ever. This opens a dialling
    /// peer against a listening one and reads the registry on the calling thread the
    /// instant the open returns, over many opens at once; before the open waited for the
    /// registration it read an empty registry on 1160 of 1200 opens. A C caller's own
    /// thread starts and its own calls take longer than that read, which is why the hang it
    /// caused was one run in a hundred and not one in one.
    ///
    /// Each round's port is one no other round in this process was given, and the face is
    /// checked to be to THIS round's listener. A port picked by binding and letting go can be
    /// handed to two rounds at once. Where the second listener's bind is refused (Linux) that
    /// round retries; on Windows both binds succeed, because a wz listener sets SO_REUSEADDR as
    /// upstream's does and that option lets a second socket bind a port a live listener holds.
    /// A dial can then be accepted by the other round's listener, whose teardown takes the face
    /// down before this round reads. The open is released only once its face is registered, so
    /// a face that left the registry is the route to an empty read, and that is the reading of
    /// the 1 of 1200 hosted Platform run 38013268899 counted on Windows. A face to another
    /// listener is counted apart, so a shared port that survives is reported as what it is.
    #[cfg(feature = "peer")]
    #[test]
    fn an_open_that_dialled_a_peer_returns_with_its_face_in_the_registry() {
        const THREADS: usize = 8;
        const ROUNDS_PER_THREAD: usize = 150;
        // Eight rounds at a time, each a listener and a dialler with a runtime apiece, hold
        // hundreds of descriptors at once: more than the 1024 a build host's shell allows, where
        // the open fails with `Too many open files` and the test reports the host's setting as
        // a failed dial. The process asks for what it needs.
        let limit = wz_runtime_tokio_test_support::raise_open_file_limit(65_536);
        assert!(
            limit >= 4096,
            "the open-file limit is {limit}, too low for {THREADS} concurrent rounds"
        );
        let workers: Vec<_> = (0..THREADS)
            .map(|_| {
                std::thread::spawn(|| {
                    let (mut empty, mut foreign) = (0usize, 0usize);
                    // What a face that is neither empty nor ours looked like: the round's
                    // endpoint, the listener's id and the id each face reported, so a
                    // hosted failure says which of "to another listener" and "ours, but
                    // not yet identified" it was.
                    let mut sightings: Vec<String> = Vec::new();
                    for _ in 0..ROUNDS_PER_THREAD {
                        // A port the listener's own bind chooses would need the listen role to
                        // report it. This one no other caller in the process was given; a process
                        // outside this one can still take it first, and that round is retried.
                        let (listener, endpoint) = loop {
                            let endpoint = format!(
                                "tcp/127.0.0.1:{}",
                                wz_runtime_tokio_test_support::free_port()
                            );
                            if let Ok(listener) = open_peer(Vec::new(), vec![endpoint.clone()]) {
                                break (listener, endpoint);
                            }
                        };
                        let dialler =
                            open_peer(vec![endpoint.clone()], Vec::new()).expect("the dial opens");
                        let faces = dialler.shared.face_sessions_with_wake();
                        let ours = listener.zid();
                        if faces.is_empty() {
                            empty += 1;
                        } else if !faces.iter().any(|(session, _)| {
                            // `ours` is the sixteen bytes `z_info_zid` reports and the wire
                            // carries the id trimmed: the same id, in two spellings.
                            session.actions().peer_zid().is_some_and(|peer| {
                                wz_session_core::zid_hex::same_zid(&peer, &ours[..])
                            })
                        }) {
                            foreign += 1;
                            if sightings.len() < 3 {
                                let seen: Vec<String> = faces
                                    .iter()
                                    .map(|(session, _)| {
                                        format!("{:02x?}", session.actions().peer_zid())
                                    })
                                    .collect();
                                sightings.push(format!(
                                    "{endpoint}: listener {:02x?}, faces {seen:?}",
                                    &ours[..]
                                ));
                            }
                        }
                        drop(dialler);
                        drop(listener);
                    }
                    (empty, foreign, sightings)
                })
            })
            .collect();
        let (empty, foreign, sightings) = workers
            .into_iter()
            .map(|worker| worker.join().expect("a worker panicked"))
            .fold((0, 0, Vec::new()), |(e, f, mut seen), (we, wf, ws)| {
                seen.extend(ws);
                (e + we, f + wf, seen)
            });
        let opens = THREADS * ROUNDS_PER_THREAD;
        assert_eq!(
            empty, 0,
            "{empty} of {opens} opens returned before the face they dialled was in the registry"
        );
        assert_eq!(
            foreign, 0,
            "{foreign} of {opens} dials were accepted by another round's listener on the same port; first sightings: {sightings:#?}"
        );
    }
}

/// Open-debt item 913 — two C sessions on one group, each through its multicast face: the
/// drive's own face loop (`serve_group`) over the in-memory group, and the registry's replay
/// and fan-outs above it. Time is real: each face writes through the process-wide transmit
/// runtime, which a paused clock would race (see
/// `two_sessions_put_and_get_through_their_group_faces`).
#[cfg(all(test, feature = "multicast-transport"))]
mod multicast_face_tests {
    use std::io;
    use std::net::{Ipv4Addr, SocketAddr};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use tokio::sync::{mpsc, watch, Notify};
    use wz_runtime_tokio::locality::Locality;
    use wz_runtime_tokio::multicast_glue::MulticastParams;
    #[cfg(feature = "queryable")]
    use wz_runtime_tokio::query_sink::{QueryRef, ReplyOut};
    #[cfg(feature = "queryable")]
    use wz_runtime_tokio::reply_sink::ReplyRef;
    use wz_runtime_tokio::runtime_impl::TokioTime;
    use wz_runtime_tokio::session::PublishOptions;
    #[cfg(feature = "queryable")]
    use wz_runtime_tokio::session::QueryOptions;
    use wz_runtime_tokio::sink::SampleRef;
    use wz_runtime_tokio_test_support::multicast_bus::GroupBus;

    use super::{
        serve_group, GroupDeclarations, GroupJoin, GroupLabel, GroupLinkSpec, GroupProfile,
        LinkRxConf, ResolvedGroup, SessionPolicy, TxQueueConf, WhatAmI,
    };
    use crate::faces::{SharedSession, SubscriberSink};

    const ENDPOINT: &str = "udp/224.0.0.224:7447";

    /// Open-debt item 911 — an endpoint names its group's link: a `udp/` multicast address the
    /// UDP group, a unicast one no group at all, and, with the raweth transport, a `reth/`
    /// endpoint the raw Ethernet group pico reads it as (its own MAC, its interface).
    #[test]
    fn an_endpoint_names_the_link_of_its_group() {
        let policy = SessionPolicy::defaults();
        assert!(matches!(
            ResolvedGroup::link_of(ENDPOINT, &policy),
            Some(GroupLinkSpec::Udp { port: 7447, .. })
        ));
        assert!(ResolvedGroup::link_of("udp/127.0.0.1:7447", &policy).is_none());
        #[cfg(all(feature = "raweth-transport", target_os = "linux"))]
        {
            let Some(GroupLinkSpec::RawEth(reth)) =
                ResolvedGroup::link_of("reth/02:00:00:00:00:01#iface=eth9", &policy)
            else {
                panic!("a reth/ endpoint is a raw Ethernet group");
            };
            assert_eq!(reth.smac, [0x02, 0, 0, 0, 0, 0x01]);
            assert_eq!(reth.interface(), "eth9");
        }
        #[cfg(not(all(feature = "raweth-transport", target_os = "linux")))]
        assert!(ResolvedGroup::link_of("reth/02:00:00:00:00:01", &policy).is_none());
    }

    /// A UDP group is read by the reader every engine opens a group from: its keys reach the
    /// group's sockets, and what that reader refuses (metadata a group does not keep, a `join`
    /// of the other family, an endpoint past `MAX_GROUP_ENDPOINT_LEN`) names no group here.
    #[test]
    fn a_udp_group_is_read_as_every_engine_reads_it() {
        use std::net::{IpAddr, Ipv4Addr};
        let policy = SessionPolicy::defaults();
        let Some(GroupLinkSpec::Udp { group, port, opts }) =
            ResolvedGroup::link_of("udp/224.0.0.224:7447#ttl=3;join=224.0.0.225", &policy)
        else {
            panic!("a udp multicast endpoint names a UDP group");
        };
        assert_eq!(
            (group, port),
            (IpAddr::V4(Ipv4Addr::new(224, 0, 0, 224)), 7447)
        );
        let socket = opts.as_socket_config();
        assert_eq!(socket.ttl, Some(3));
        assert_eq!(
            socket.extra_joins,
            [IpAddr::V4(Ipv4Addr::new(224, 0, 0, 225))]
        );
        assert!(
            ResolvedGroup::link_of("udp/224.0.0.224:7447#join=ff02::1", &policy).is_none(),
            "a join of the other family"
        );
        let mut long = String::from("udp/224.0.0.224:7447#x=");
        while long.len() <= wz_session_core::caps::MAX_GROUP_ENDPOINT_LEN {
            long.push('e');
        }
        assert!(ResolvedGroup::link_of(&long, &policy).is_none());
    }

    /// A group of a session is resolved under the session's snapshot and not the build's: its
    /// parameters carry the snapshot to the drive loop, and its sockets take the two link
    /// policies from it. Each value of `multicast-loopback` that sets the socket is selected
    /// where the domain allows it, and so is `multicast-link-requires-iface` on.
    #[test]
    fn a_group_is_resolved_under_the_sessions_snapshot() {
        use wz_runtime_tokio::policy::{MulticastLinkRequiresIface, MulticastLoopback};
        let join = GroupJoin {
            endpoint: ENDPOINT.to_owned(),
            profile: GroupProfile {
                lease_ms: 10_000,
                join_interval_ms: 100,
                max_sessions: None,
                seq_num_res: wz_session_core::policy::SnResolution::Bits32,
                req_id_res: 0x02,
                batch_size: 2_048,
                is_qos: false,
                compression: false,
            },
            is_shm: false,
            declarations: GroupDeclarations::None,
            slot: wz_session_core::link_restriction::LinkSlot::group(0),
            loopback: None,
        };
        for value in [MulticastLoopback::On, MulticastLoopback::Off] {
            let mut policy = SessionPolicy::defaults();
            if policy.select_multicast_loopback(value).is_err() {
                continue;
            }
            let requires = policy
                .select_multicast_link_requires_iface(MulticastLinkRequiresIface::On)
                .is_ok();
            let group = ResolvedGroup::resolve(
                &join,
                wz_session_core::session_zid::SessionZid::from_array([0x0A]),
                WhatAmI::Peer,
                TxQueueConf::of_snapshot(&policy, &wz_session_core::limits::SessionLimits::BUILD),
                LinkRxConf::default(),
                &policy,
                &wz_session_core::limits::SessionLimits::BUILD,
            )
            .expect("a udp multicast endpoint names a group");
            assert_eq!(group.params.policy, policy, "{value:?}");
            let opts = match group.link {
                GroupLinkSpec::Udp { opts, .. } => opts,
                // The raweth variant exists only in a build with that transport.
                #[allow(unreachable_patterns)]
                _ => panic!("a udp/ endpoint is a UDP group"),
            };
            assert_eq!(opts.loopback, value);
            assert_eq!(opts.link_requires_iface, requires);
        }
    }

    /// A group that states its own loopback opens its sockets with it, whatever the session's
    /// policy, and a group that states none takes the session's. Red when `ResolvedGroup::resolve`
    /// drops `GroupJoin::loopback`.
    #[test]
    fn a_groups_own_loopback_is_taken_over_the_sessions() {
        use wz_runtime_tokio::policy::MulticastLoopback;
        let policy = SessionPolicy::defaults();
        let join = |loopback| GroupJoin {
            endpoint: ENDPOINT.to_owned(),
            profile: GroupProfile {
                lease_ms: 10_000,
                join_interval_ms: 100,
                max_sessions: None,
                seq_num_res: wz_session_core::policy::SnResolution::Bits32,
                req_id_res: 0x02,
                batch_size: 2_048,
                is_qos: false,
                compression: false,
            },
            is_shm: false,
            declarations: GroupDeclarations::None,
            slot: wz_session_core::link_restriction::LinkSlot::group(0),
            loopback,
        };
        let loopback_of = |loopback| {
            let group = ResolvedGroup::resolve(
                &join(loopback),
                wz_session_core::session_zid::SessionZid::from_array([0x0A]),
                WhatAmI::Peer,
                TxQueueConf::of_snapshot(&policy, &wz_session_core::limits::SessionLimits::BUILD),
                LinkRxConf::default(),
                &policy,
                &wz_session_core::limits::SessionLimits::BUILD,
            )
            .expect("a udp multicast endpoint names a group");
            match group.link {
                GroupLinkSpec::Udp { opts, .. } => opts.loopback,
                // The other variants exist only in builds with their transports.
                #[allow(unreachable_patterns)]
                _ => panic!("a udp/ endpoint is a UDP group"),
            }
        };
        for stated in [
            MulticastLoopback::OsDefault,
            MulticastLoopback::On,
            MulticastLoopback::Off,
        ] {
            assert_eq!(loopback_of(Some(stated)), stated, "{stated:?}");
        }
        assert_eq!(loopback_of(None), policy.multicast_loopback());
    }

    /// `TX_NO_PROGRESS_WINDOW_US` stated in the session's limits reaches its group: the group's
    /// parameters carry the snapshot of limits the open resolved, its queue holds the stated
    /// window, and a machine of the group that makes its queue from the parameters, as the emit
    /// of a group does, makes the same one.
    #[test]
    fn a_group_is_resolved_under_the_sessions_stated_window() {
        use wz_runtime_tokio::policy::TxNoProgressDeadline;
        let mut policy = SessionPolicy::defaults();
        if policy
            .select_tx_no_progress_deadline(TxNoProgressDeadline::On)
            .is_err()
        {
            // The build keeps the policy off: no queue holds a window.
            return;
        }
        let mut limits = wz_session_core::limits::SessionLimits::defaults();
        if limits.select_tx_no_progress_window_us(2_000).is_err() {
            // A build of one value refuses another: there is no other snapshot to hand.
            return;
        }
        let join = GroupJoin {
            endpoint: ENDPOINT.to_owned(),
            profile: GroupProfile {
                lease_ms: 10_000,
                join_interval_ms: 100,
                max_sessions: None,
                seq_num_res: wz_session_core::policy::SnResolution::Bits32,
                req_id_res: 0x02,
                batch_size: 2_048,
                is_qos: false,
                compression: false,
            },
            is_shm: false,
            declarations: GroupDeclarations::None,
            slot: wz_session_core::link_restriction::LinkSlot::group(0),
            loopback: None,
        };
        let group = ResolvedGroup::resolve(
            &join,
            wz_session_core::session_zid::SessionZid::from_array([0x0A]),
            WhatAmI::Peer,
            TxQueueConf::of_snapshot(&policy, &limits),
            LinkRxConf::default(),
            &policy,
            &limits,
        )
        .expect("a udp multicast endpoint names a group");
        assert_eq!(group.params.limits, limits);
        assert_eq!(group.params.tx_queue.no_progress_us, Some(2_000));
        assert_eq!(
            TxQueueConf::of_snapshot(&group.params.policy, &group.params.limits),
            group.params.tx_queue
        );
    }

    /// A group's session is made with the node's snapshot and not the build's: each value of
    /// `subscriber-overload` the domain allows is selected into the node and read back from the
    /// group's session, whose declarations read it.
    #[tokio::test]
    async fn a_group_session_holds_the_nodes_snapshot() {
        use wz_runtime_tokio::multicast_glue::{McastGroupMembership, MulticastTxProducer};
        use wz_runtime_tokio::policy::SubscriberOverload;
        for value in [
            SubscriberOverload::Block,
            SubscriberOverload::Reject,
            SubscriberOverload::KeepLatest,
        ] {
            let mut policy = SessionPolicy::defaults();
            if policy.select_subscriber_overload(value).is_err() {
                continue;
            }
            let shared = SharedSession::new(TokioTime::new(), [0x0B; 16].into(), policy)
                .expect("test host entropy");
            let face = shared.new_mcast_face_session(
                MulticastTxProducer::new(),
                &McastGroupMembership::new(),
                false,
            );
            assert_eq!(*face.policy(), policy, "{value:?}");
        }
    }

    /// A peer's beacon, every 100 ms.
    fn params(zid: &[u8]) -> MulticastParams {
        MulticastParams {
            whatami: WhatAmI::Peer,
            zid: wz_session_core::session_zid::SessionZid::new(zid)
                .expect("a 1 to 16 byte zid, not all zero"),
            lease_ms: 10_000,
            join_interval_ms: 100,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
            tx_queue: super::TxQueueConf::of_snapshot(
                &super::SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
            link_rx: Default::default(),
            max_sessions: None,
            policy: SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
            limits: wz_session_core::limits::SessionLimits::BUILD,
        }
    }

    /// A session with the zid `byte` repeated.
    fn session(byte: u8) -> Arc<SharedSession> {
        Arc::new(
            SharedSession::new(
                TokioTime::new(),
                [byte; 16].into(),
                SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
            )
            .expect("test host entropy"),
        )
    }

    /// Serve `shared`'s group face on this task's `LocalSet` until `stop` changes, joined
    /// over `bus` at `port`, telling the group of its declarations as `declarations` says.
    fn join(
        bus: &GroupBus,
        port: u16,
        shared: &Arc<SharedSession>,
        declarations: GroupDeclarations,
        stop: watch::Receiver<bool>,
        up: mpsc::UnboundedSender<bool>,
    ) -> tokio::task::JoinHandle<()> {
        let zid = shared.zid().to_vec();
        let mut link = Some(bus.attach(
            SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            Arc::new(Notify::new()),
        ));
        let shared = shared.clone();
        tokio::task::spawn_local(async move {
            serve_group(
                shared,
                0,
                GroupLabel {
                    endpoint: ENDPOINT,
                    is_shm: false,
                    declarations,
                    slot: wz_session_core::link_restriction::LinkSlot::group(0),
                },
                &params(&zid),
                move || {
                    std::future::ready(link.take().ok_or_else(|| io::Error::other("bound once")))
                },
                stop,
                up,
            )
            .await
        })
    }

    /// A subscriber that counts what it hears on `demo/mc/put`.
    fn counting_subscriber(heard: &Arc<AtomicUsize>) -> SubscriberSink {
        let heard = heard.clone();
        Arc::new(move || {
            let heard = heard.clone();
            Box::new(move |sample: &SampleRef<'_>| {
                assert_eq!(sample.keyexpr, "demo/mc/put");
                heard.fetch_add(1, Ordering::SeqCst);
            })
        })
    }

    /// A queryable of `session` that answers `pong` through its port by the row of each call:
    /// what the port's one declaration is handed for it.
    #[cfg(feature = "queryable")]
    fn answering_queryable(session: &Arc<SharedSession>) -> wz_capi_port::QueryableSink {
        let session = Arc::downgrade(session);
        wz_capi_port::QueryableSink::shared(
            move |query: &QueryRef<'_>,
                  row: wz_capi_port::QueryRow,
                  _queryable: wz_capi_port::QblId| {
                let session = session
                    .upgrade()
                    .expect("the session outlives the calls of its queryables");
                wz_capi_port::answer_query(
                    &*session,
                    row,
                    query.keyexpr,
                    &mut |out: &mut dyn ReplyOut| {
                        let _ = out.send(wz_runtime_tokio::query_sink::AnswerParts::put(b"pong"));
                    },
                )
                .expect("the row of a call answers its query");
            },
        )
    }

    /// One get's reply callback: what it heard, and a share of the hold whose last drop
    /// is the get's end.
    #[cfg(feature = "queryable")]
    struct Leg {
        replies: Arc<Mutex<Vec<Vec<u8>>>>,
        _end: Arc<EndsOnDrop>,
    }

    #[cfg(feature = "queryable")]
    impl Leg {
        fn fire(&self, view: &ReplyRef<'_>) {
            self.replies
                .lock()
                .expect("replies")
                .push(view.payload.to_vec());
        }
    }

    #[cfg(feature = "queryable")]
    struct EndsOnDrop(Arc<Notify>);

    #[cfg(feature = "queryable")]
    impl Drop for EndsOnDrop {
        fn drop(&mut self) {
            self.0.notify_one();
        }
    }

    /// A's put reaches B's subscriber, declared before B joined (the face's replay), and
    /// A's get is answered by B's queryable, declared after (the live declaration), and
    /// ends on B's final rather than its own timeout: the get counted the one member it
    /// held. Once B undeclares its subscriber, A's put reaches nothing on B. A joins as
    /// zenoh-pico does, the kind of group a get is asked on
    /// ([`GroupDeclarations::asks_queries`]).
    ///
    /// On the real clock, as every test of this module: each face's datagrams are written
    /// by a task on the process-wide transmit runtime
    /// ([`wz_runtime_tokio::runtime_pool::WzRuntime::Tx`]),
    /// which a paused clock does not wait for. While this runtime waits on that one, a
    /// paused clock advances to its next timer, so a bound here would elapse before the
    /// datagram it waits for was written.
    #[cfg(feature = "queryable")]
    #[tokio::test]
    async fn two_sessions_put_and_get_through_their_group_faces() {
        let local = tokio::task::LocalSet::new();
        local
            .run_until(async {
                let bus = GroupBus::new(ENDPOINT);
                let (stop_tx, stop_rx) = watch::channel(false);
                let (up_tx, mut up_rx) = mpsc::unbounded_channel();
                let a = session(0xa1);
                let b = session(0xb2);
                let heard = Arc::new(AtomicUsize::new(0));
                let sub = b
                    .port_subscriber(
                        "demo/mc/**".into(),
                        Locality::Any,
                        counting_subscriber(&heard),
                    )
                    .expect("a session with ids left declares");
                let a_task = join(
                    &bus,
                    1,
                    &a,
                    GroupDeclarations::Entities,
                    stop_rx.clone(),
                    up_tx.clone(),
                );
                let b_task = join(&bus, 2, &b, GroupDeclarations::None, stop_rx, up_tx);
                assert_eq!(up_rx.recv().await, Some(true), "the first face joined");
                assert_eq!(up_rx.recv().await, Some(true), "the second face joined");
                let _qbl = wz_capi_port::SessionApi::declare_entity_on_wire(
                    &*b,
                    "demo/mc/q",
                    crate::faces::WireKey::literal(),
                    None,
                    wz_capi_port::EntityOrder::queryable(
                        Locality::Any,
                        true,
                        false,
                        answering_queryable(&b),
                    ),
                );
                // Each admits the other from its beacon; a put before B admits A is dropped
                // by B, as a frame from a member that never joined is.
                for _ in 0..50 {
                    a.publish_all("demo/mc/put", b"one", &PublishOptions::default())
                        .expect("a put the codec can carry");
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    if heard.load(Ordering::SeqCst) > 0 {
                        break;
                    }
                }
                assert!(heard.load(Ordering::SeqCst) > 0, "A's put never reached B");
                // Two beacons more, so A holds B as a member whatever the order of the two.
                tokio::time::sleep(Duration::from_millis(250)).await;
                assert_eq!(
                    a.group_member_zids(),
                    [b.zid().to_vec()],
                    "A's group holds B"
                );

                let replies = Arc::new(Mutex::new(Vec::new()));
                let ended = Arc::new(Notify::new());
                let hold = Arc::new(EndsOnDrop(ended.clone()));
                let mut legs = Vec::new();
                a.fan_query(Locality::Remote, Default::default(), None, |query| {
                    // The default reach: every link.
                    legs.push(query.locality());
                    let leg = Leg {
                        replies: replies.clone(),
                        _end: hold.clone(),
                    };
                    query
                        .query(
                            "demo/mc/q",
                            QueryOptions::default().with_timeout_ms(10_000),
                            move |view: &ReplyRef<'_>| leg.fire(view),
                        )
                        .ok()
                        .map(|handle| handle.rid())
                });
                drop(hold);
                assert_eq!(legs, [Locality::Remote], "one leg: the group, and no face");
                tokio::time::timeout(Duration::from_secs(5), ended.notified())
                    .await
                    .expect("the get ended on B's final, well before its 10 s timeout");
                assert_eq!(*replies.lock().expect("replies"), [b"pong".to_vec()]);

                b.port_retract(sub);
                let before = heard.load(Ordering::SeqCst);
                a.publish_all("demo/mc/put", b"two", &PublishOptions::default())
                    .expect("a put the codec can carry");
                tokio::time::sleep(Duration::from_millis(250)).await;
                assert_eq!(
                    heard.load(Ordering::SeqCst),
                    before,
                    "an undeclared subscriber heard"
                );

                // `resource-snapshot`: what the group's face delivered is in the session's count,
                // and stays in it when the face leaves. B heard A's beacons and puts, so its
                // count is more than the one beacon; when both faces have ended the registry
                // holds no face and still reads what they counted, which is the ledger's.
                #[cfg(feature = "resource-snapshot")]
                let counted = {
                    let reading = b.message_reading();
                    assert!(
                        reading.messages >= 2,
                        "B's group face counted the messages A sent: {reading:?}"
                    );
                    reading.messages
                };

                stop_tx.send(true).expect("the faces watch the stop");
                a_task.await.expect("A's face ended");
                b_task.await.expect("B's face ended");

                #[cfg(feature = "resource-snapshot")]
                assert!(
                    b.message_reading().messages >= counted,
                    "a group that has left keeps what it counted: the node's count does not fall"
                );
            })
            .await;
    }

    /// A get asks no group the session joined as zenoh joins one, and still asks the session's
    /// own plane; a session that joined the same group as zenoh-pico does asks it as well. The
    /// second session is the control: its group leg shows that the first's face was up when
    /// the get was fanned.
    #[tokio::test]
    async fn a_get_asks_no_group_joined_as_zenoh_joins_one() {
        let local = tokio::task::LocalSet::new();
        local
            .run_until(async {
                let bus = GroupBus::new(ENDPOINT);
                let (stop_tx, stop_rx) = watch::channel(false);
                let (up_tx, mut up_rx) = mpsc::unbounded_channel();
                let zenoh = session(0xa1);
                let pico = session(0xb2);
                let zenoh_task = join(
                    &bus,
                    1,
                    &zenoh,
                    GroupDeclarations::Subscribers,
                    stop_rx.clone(),
                    up_tx.clone(),
                );
                let pico_task = join(&bus, 2, &pico, GroupDeclarations::Entities, stop_rx, up_tx);
                assert_eq!(up_rx.recv().await, Some(true), "the first face joined");
                assert_eq!(up_rx.recv().await, Some(true), "the second face joined");

                /// The locality of each leg a get from `shared` would be issued on, in order.
                fn legs(shared: &SharedSession) -> Vec<Locality> {
                    let mut legs = Vec::new();
                    shared.fan_query(Locality::Any, Default::default(), None, |query| {
                        legs.push(query.locality());
                        None
                    });
                    legs
                }
                assert_eq!(
                    legs(&zenoh),
                    [Locality::SessionLocal],
                    "zenoh's group is not asked; the plane is"
                );
                assert_eq!(
                    legs(&pico),
                    [Locality::Remote, Locality::SessionLocal],
                    "zenoh-pico's group is asked, then the plane"
                );

                stop_tx.send(true).expect("the faces watch the stop");
                zenoh_task.await.expect("the first face ended");
                pico_task.await.expect("the second face ended");
            })
            .await;
    }

    /// A member of A's group is a multicast transport of A's: listed with its one link,
    /// announced as it arrives, and announced again as it leaves when B stops, whose Close
    /// A hears. A's request for a JOIN reaches its one group.
    ///
    /// # Control
    ///
    /// With the drive's `observe` registration removed, no event is announced and the
    /// listing stays empty: the first wait runs out. Without B's Close, A drops B only when
    /// its 10 s lease expires, and the second wait reads no clock, so A still lists B when its
    /// turns run out: the test cannot pass on the lease. The Close reaches A because the bus
    /// keeps a member's place while a send half of its link lives, as a socket does (see
    /// `GroupBus`); the test ran on the real clock for the reason
    /// [`two_sessions_put_and_get_through_their_group_faces`] gives.
    #[tokio::test]
    async fn a_member_is_announced_and_listed_as_a_multicast_transport() {
        use crate::faces::{FaceEventKind, FaceEventSink, FaceSnapshot};

        let local = tokio::task::LocalSet::new();
        local
            .run_until(async {
                let bus = GroupBus::new(ENDPOINT);
                let (a_stop, a_stop_rx) = watch::channel(false);
                let (b_stop, b_stop_rx) = watch::channel(false);
                let (up_tx, mut up_rx) = mpsc::unbounded_channel();
                let a = session(0xa1);
                let b = session(0xb2);
                let events: Arc<Mutex<Vec<(FaceEventKind, FaceSnapshot)>>> =
                    Arc::new(Mutex::new(Vec::new()));
                let heard = events.clone();
                a.watch_faces(FaceEventSink::of_arc(Arc::new(
                    move |kind: FaceEventKind, snapshot: &FaceSnapshot| {
                        heard.lock().expect("events").push((kind, snapshot.clone()));
                    },
                )));
                let a_task = join(
                    &bus,
                    1,
                    &a,
                    GroupDeclarations::None,
                    a_stop_rx,
                    up_tx.clone(),
                );
                let b_task = join(&bus, 2, &b, GroupDeclarations::None, b_stop_rx, up_tx);
                assert_eq!(up_rx.recv().await, Some(true), "the first face joined");
                assert_eq!(up_rx.recv().await, Some(true), "the second face joined");
                // B's arrival waits for B's JOIN beacon, which leaves on the loop's clock (every
                // 100 ms), so this wait is time. Its bound is generous: a run that reaches it has
                // not been slow, it has lost the beacon.
                let mut waited = 0;
                while a.group_member_snapshots().is_empty() {
                    assert!(waited < 200, "A never listed B");
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    waited += 1;
                }

                let listed = a.group_member_snapshots();
                assert_eq!(listed.len(), 1, "{listed:?}");
                let member = &listed[0];
                assert_eq!(member.zid, [0xb2; 16]);
                assert_eq!(member.whatami, WhatAmI::Peer.to_wire());
                assert!(member.is_multicast);
                assert!(a.face_snapshots().is_empty(), "a member is no unicast face");
                let link = &member.links[..];
                assert_eq!(link.len(), 1, "{link:?}");
                assert_eq!(link[0].src, "udp/127.0.0.1:1");
                assert_eq!(link[0].dst, "udp/127.0.0.1:2");
                let group = link[0].group.as_ref().expect("a member's link has a group");
                assert_eq!(
                    (group.locator.as_str(), group.endpoint.as_str()),
                    (ENDPOINT, ENDPOINT)
                );
                assert_eq!(
                    events
                        .lock()
                        .expect("events")
                        .iter()
                        .map(|(kind, s)| (*kind, s.zid))
                        .collect::<Vec<_>>(),
                    [(FaceEventKind::Up, [0xb2; 16])],
                    "B's arrival, once"
                );
                assert_eq!(a.send_join_on_groups(), 1, "A's one group was asked");

                b_stop.send(true).expect("B's face watches its stop");
                b_task.await.expect("B's face ended");
                // B's face ends after its transmit task has written everything queued, its Close
                // included, so the Close is already in A's channel: what is left is A's loop, on
                // this very thread, taking it. That is a matter of turns and not of time, so the
                // bound is a count of the turns this task gives up and no clock is read.
                let mut turns = 0;
                while !a.group_member_snapshots().is_empty() {
                    assert!(turns < 1_000, "A still lists B after its Close");
                    tokio::task::yield_now().await;
                    turns += 1;
                }
                let seen: Vec<_> = events
                    .lock()
                    .expect("events")
                    .iter()
                    .map(|(kind, s)| (*kind, s.zid, String::from(s.links[0].dst.as_str())))
                    .collect();
                assert_eq!(
                    seen,
                    [
                        (FaceEventKind::Up, [0xb2; 16], "udp/127.0.0.1:2".to_owned()),
                        (
                            FaceEventKind::Down,
                            [0xb2; 16],
                            "udp/127.0.0.1:2".to_owned()
                        ),
                    ],
                    "B left as it arrived"
                );

                a_stop.send(true).expect("A's face watches its stop");
                a_task.await.expect("A's face ended");
            })
            .await;
    }
}
