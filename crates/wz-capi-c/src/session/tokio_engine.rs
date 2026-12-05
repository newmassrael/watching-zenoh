// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tokio engine's half of the session (`engine-tokio`): the handle a session opens as, and
//! its open.
//!
//! Neither the drive machinery nor the reading of the config is here. The drive is
//! [`wz_capi_core::drive`], shared with the zenoh-pico ABI, and the config is read into the plan
//! by the door the engines share (`super::plan_of`). This half hands the core the plan, adds the
//! choices that are zenoh-c's (how it transmits, who runs a local delivery's callbacks, how its
//! faces are driven), and maps the core's neutral failures onto zenoh-c's codes.

use wz_capi_core::drive::{FaceDrive, OpenError, SessionState};
#[cfg(feature = "router-node")]
use wz_capi_core::drive::{NodeRole, RouterState};
use wz_capi_core::faces::{no_shm_clients, OpenShmClients};
use wz_capi_core::open_plan::{AbiChoices, IntoArguments, TokioEngine};
use wz_runtime_tokio::session::LocalDeliveryDrain;
use wz_runtime_tokio::session_glue::TxQueueConf;
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
use wz_session_core::face::{FaceEventSink, FaceSnapshot};
use wz_session_core::policy::SessionPolicy;

use super::{plan_of, refusal_code, session_handle, take_config};
use crate::abi::{z_loaned_session_t, z_moved_config_t, z_owned_session_t, Handle};
#[cfg(feature = "config-verdict")]
use crate::config::config_state;
#[cfg(feature = "config-verdict")]
use crate::ffi::guarded;
#[cfg(feature = "router-node")]
use crate::result::Z_EUNAVAILABLE;
use crate::result::{ZResult, Z_EINVAL, Z_ENETWORK, Z_ENULL, Z_OK};

/// The engine a session's doors reach it through: the port's `SessionEngine`, the registry's or
/// the node's behind one table of functions.
pub(crate) type Engine = wz_capi_port::PortEngine;

/// A count of the session's engine: what an entity declared on the session holds.
pub(crate) type EngineHold = std::sync::Arc<Engine>;

/// What the handle slot of a session holds: the registry of faces every open produces, or, in a
/// build with `router-node`, the node a config that keeps its south apart opens as (only a node
/// places a remote by a subregion of `gateway/south`).
///
/// The operations of this ABI are written over the registry ([`session_state`]); a node answers
/// the ones it carries through [`session_handle`] and `Z_EUNAVAILABLE` to the rest
/// ([`not_a_registry`]), so that a node is never taken for a handle that is not there.
pub(crate) enum SessionHandle {
    /// The registry of faces: it joins no two of the faces it holds. Boxed, as the node is behind
    /// its `Arc`: the handle is one pointer whatever the session's state grows to hold.
    Registry(Box<SessionState>),
    /// A node that forwards between the faces it holds.
    #[cfg(feature = "router-node")]
    Node(std::sync::Arc<RouterState>),
}

impl SessionHandle {
    /// Stop the session and wait for what it runs on. Closing a closed session is no error.
    pub(crate) fn close(&self) {
        match self {
            Self::Registry(state) => state.close(),
            #[cfg(feature = "router-node")]
            Self::Node(node) => node.close(),
        }
    }

    /// Whether [`Self::close`] has run.
    pub(crate) fn is_closed(&self) -> bool {
        match self {
            Self::Registry(state) => state.is_closed(),
            #[cfg(feature = "router-node")]
            Self::Node(node) => node.is_closed(),
        }
    }

    /// The session as the port's engine: the registry's or the node's, which every declaration
    /// of an entity goes through, whatever holds the session.
    pub(crate) fn engine(&self) -> EngineHold {
        match self {
            Self::Registry(state) => state.shared.as_engine(),
            #[cfg(feature = "router-node")]
            Self::Node(node) => node.as_engine(),
        }
    }

    /// The session as the port's engine, borrowed for the length of one call: what a put door
    /// publishes through, with no count taken.
    pub(crate) fn engine_ref(&self) -> &Engine {
        match self {
            Self::Registry(state) => state.shared.engine_ref(),
            #[cfg(feature = "router-node")]
            Self::Node(node) => &**node,
        }
    }

    /// The most bytes of one message the session sends: the bound this library's reassembly
    /// Router is built with, which the registry and a node share and the sender refuses by.
    pub(crate) fn max_message_bytes(&self) -> usize {
        wz_runtime_tokio::reassembly::REASSEMBLY_CHAIN_CAP
    }

    /// The identity the session announces, as the 16 bytes of `z_id_t`.
    pub(crate) fn zid(&self) -> [u8; 16] {
        match self {
            Self::Registry(state) => state.zid(),
            #[cfg(feature = "router-node")]
            Self::Node(node) => crate::zid::z_id_t::from_wire(node.zid()).id,
        }
    }

    /// The next time off the node's clock, the one the session stamps its data with (the
    /// registry's or the node's), read with no stamping policy applied: `None` where the role
    /// holds no clock.
    pub(crate) fn node_timestamp(&self) -> Option<wz_session_core::sample::TimestampHint> {
        match self {
            Self::Registry(state) => state.shared.node_hlc().clock_stamp(),
            #[cfg(feature = "router-node")]
            Self::Node(node) => node.node_hlc().clock_stamp(),
        }
    }

    /// The id and the announced role of every established peer, the role in its 2-bit wire form
    /// (0 router, 1 peer, 2 client): the registry's sessions, or the faces a node holds.
    pub(crate) fn peer_identities(&self) -> Vec<(Vec<u8>, u8)> {
        match self {
            Self::Registry(state) => state.shared.peer_identities(),
            #[cfg(feature = "router-node")]
            Self::Node(node) => node
                .forwarder()
                .face_snapshots()
                .into_iter()
                .map(|face| (face.zid.to_vec(), face.whatami))
                .collect(),
        }
    }

    /// The policies the session runs under, as its open resolved them: the registry's or the
    /// node's. What a door admits a statement a policy governs by; compiled where such a door is,
    /// and for the tests that read what an open handed the session.
    #[cfg(any(
        all(test, feature = "peer"),
        feature = "rx-callback-offload",
        feature = "switch-doors"
    ))]
    pub(crate) fn session_policy(&self) -> &SessionPolicy {
        match self {
            Self::Registry(state) => state.shared.session_policy(),
            #[cfg(feature = "router-node")]
            Self::Node(node) => node.session_policy(),
        }
    }

    /// The limits the session runs under, as its open resolved them: the registry's or the
    /// node's. An entity declared on the session takes its own limits from here.
    #[cfg(feature = "rx-callback-offload")]
    pub(crate) fn session_limits(&self) -> &wz_session_core::limits::SessionLimits {
        match self {
            Self::Registry(state) => state.shared.session_limits(),
            #[cfg(feature = "router-node")]
            Self::Node(node) => node.session_limits(),
        }
    }

    /// What the session applies itself above its links, as its open compiled it from the
    /// configuration: the registry's or the node's, read the same way.
    pub(crate) fn session_defaults(&self) -> &wz_capi_core::session_defaults::SessionDefaults {
        match self {
            Self::Registry(state) => state.session_defaults(),
            #[cfg(feature = "router-node")]
            Self::Node(node) => node.session_defaults(),
        }
    }

    /// `options` of a publication on `keyexpr`, with the QoS `qos/publication` gives that key
    /// written over them: what `z_put`, `z_delete` and `z_declare_publisher` publish with, as
    /// upstream's session overwrites the QoS of each of the three.
    pub(crate) fn publication_options<'a>(
        &self,
        keyexpr: &str,
        options: wz_session_core::publish_options::PublishOptions<'a>,
    ) -> wz_session_core::publish_options::PublishOptions<'a> {
        self.session_defaults()
            .publication_qos
            .apply(keyexpr, options)
    }

    /// The session's own shared-memory state, which the open attached to the registry or to the
    /// node, or `None` for a session opened without it.
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    pub(crate) fn shm(&self) -> Option<&std::sync::Arc<crate::shm::SessionShm>> {
        match self {
            Self::Registry(state) => {
                state.abi_extension::<std::sync::Arc<crate::shm::SessionShm>>()
            }
            #[cfg(feature = "router-node")]
            Self::Node(node) => node.abi_extension::<std::sync::Arc<crate::shm::SessionShm>>(),
        }
    }

    /// Whether some peer of the session negotiated shared memory, so that a payload copied into
    /// it would be sent to someone as a descriptor.
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    pub(crate) fn has_shm_peer(&self) -> bool {
        match self {
            Self::Registry(state) => state.shared.has_shm_peer(),
            #[cfg(feature = "router-node")]
            Self::Node(node) => node.has_shm_peer(),
        }
    }

    /// Where the session's listeners can be dialled, as they bound: the registry's record or the
    /// node's.
    fn listen_locators(&self) -> Vec<String> {
        match self {
            Self::Registry(state) => state.shared.listen_locators(),
            #[cfg(feature = "router-node")]
            Self::Node(node) => node.listen_locators().to_vec(),
        }
    }

    /// Where the transports and links of this session are read, and their coming and going is
    /// watched. Compiled where its one reader is (`events`, which the `nounstable` arms do not
    /// export).
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    pub(crate) fn face_source(&self) -> FaceSource {
        match self {
            Self::Registry(state) => FaceSource::Registry(state.shared.clone()),
            #[cfg(feature = "router-node")]
            Self::Node(node) => FaceSource::Node(node.clone()),
        }
    }
}

/// The faces of a session as the transports and links a program lists and listens for. A
/// listener holds its own copy, so that it can unwatch after the session handle is gone. Gated as
/// its one reader, `events`, is.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
#[derive(Clone)]
pub(crate) enum FaceSource {
    Registry(std::sync::Arc<wz_capi_core::faces::SharedSession>),
    #[cfg(feature = "router-node")]
    Node(std::sync::Arc<RouterState>),
}

#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
impl FaceSource {
    /// Every transport zenoh reports: each unicast face, then, on the registry, each member of
    /// each group the session joined, a multicast transport of its own
    /// (`zenoh/src/net/runtime/mod.rs` @ `.map(|ref peer| Transport::new(peer, true));`). A node
    /// joins no group through this ABI, so it lists its faces.
    pub(crate) fn connected(&self) -> Vec<FaceSnapshot> {
        match self {
            Self::Registry(shared) => {
                #[cfg_attr(not(feature = "multicast-transport"), allow(unused_mut))]
                let mut all = shared.face_snapshots();
                #[cfg(feature = "multicast-transport")]
                all.extend(shared.group_member_snapshots());
                all
            }
            #[cfg(feature = "router-node")]
            Self::Node(node) => node.forwarder().face_snapshots(),
        }
    }

    /// Observe the faces coming up and going down; the id undoes it ([`Self::unwatch`]).
    pub(crate) fn watch(&self, sink: FaceEventSink) -> u64 {
        match self {
            Self::Registry(shared) => shared.watch_faces(sink),
            #[cfg(feature = "router-node")]
            Self::Node(node) => node.forwarder().watch_faces(sink),
        }
    }

    /// Stop observing.
    pub(crate) fn unwatch(&self, watcher: u64) {
        match self {
            Self::Registry(shared) => {
                shared.unwatch_faces(watcher);
            }
            #[cfg(feature = "router-node")]
            Self::Node(node) => {
                node.forwarder().unwatch_faces(watcher);
            }
        }
    }
}

/// Read the [`SessionState`] of the registry behind a loaned session: `None` for a handle that
/// is not there and for a node, which an operation written over the registry cannot be run on.
/// What such an operation answers when it finds none is [`not_a_registry`].
///
/// # Safety
/// As [`session_handle`].
///
/// Compiled where an operation written over the registry is: the modules that call it carry these
/// gates (`group`, `zenoh_ext` in `lib.rs`), and a build with none of them (the fuzz
/// targets' `e2e-sender` alone) has no caller.
#[cfg(any(
    all(feature = "group", not(feature = "zenoh-c-no-unstable-api")),
    all(
        feature = "query",
        feature = "queryable",
        not(feature = "zenoh-c-no-unstable-api")
    )
))]
pub(crate) unsafe fn session_state<'a>(zs: *const z_loaned_session_t) -> Option<&'a SessionState> {
    // SAFETY: the caller's contract.
    match unsafe { session_handle(zs) }? {
        SessionHandle::Registry(state) => Some(state),
        #[cfg(feature = "router-node")]
        SessionHandle::Node(_) => None,
    }
}

/// What an operation written over the registry answers when [`session_state`] found none:
/// `Z_EUNAVAILABLE` for a session that is a node, which is there but does not carry the
/// operation yet, and `Z_ENULL` for a handle that is not there.
///
/// # Safety
/// As [`session_handle`].
pub(crate) unsafe fn not_a_registry(zs: *const z_loaned_session_t) -> ZResult {
    // SAFETY: the caller's contract.
    match unsafe { session_handle(zs) } {
        #[cfg(feature = "router-node")]
        Some(SessionHandle::Node(_)) => Z_EUNAVAILABLE,
        _ => Z_ENULL,
    }
}

/// Where the listeners of `session` can be dialled, as upstream's `SessionInfo::locators` lists
/// them: the locator each listener got when it bound. A listener stated with port 0 is listed with
/// the port the system gave it, so a caller that binds port 0 learns the port after the bind and
/// never chooses a number before it. A listener bound to one address is listed at that address;
/// one bound to an unspecified address at the host's addresses other than the loopback ones.
/// Empty for a session that listens on nothing, `None` where there is no session.
///
/// A Rust function of this library and not a C door: zenoh-c has no door for it, and its callers
/// are the tests that link this library as a Rust crate.
///
/// # Safety
/// `session` must be null or a valid loaned session.
pub unsafe fn info_locators(session: *const z_loaned_session_t) -> Option<Vec<String>> {
    // SAFETY: the caller's contract, delegated.
    unsafe { session_handle(session) }.map(SessionHandle::listen_locators)
}

/// Open a session over the tokio engine from the config `z_open` was handed, with no client
/// storage of its own for shared memory.
///
/// # Safety
/// As `z_open`.
pub(super) unsafe fn open(this_: *mut z_owned_session_t, config: *mut z_moved_config_t) -> ZResult {
    // SAFETY: the caller's contract, delegated.
    unsafe { open_session(this_, config, no_shm_clients()) }
}

/// What this ABI decides about an open, beyond what the config says.
///
/// zenoh's own bounded queue and waits: this ABI stands for zenoh-c. The queue carries two
/// policies, taken from `policy`, and the window of one of them, taken from `limits`: the plan's
/// snapshots.
fn abi_choices(
    shm_clients: OpenShmClients,
    policy: &SessionPolicy,
    limits: &wz_session_core::limits::SessionLimits,
) -> AbiChoices {
    AbiChoices {
        tx_queue: TxQueueConf::of_snapshot(policy, limits),
        // zenoh-c has no switch for a session's read task: its runtime drives the session from
        // the open.
        start_read_task: true,
        // R3069 -- zenoh-c runs the callbacks of a delivery a session makes to itself INSIDE the
        // call that causes it, on the calling thread (measured: a put's subscriber, a get's
        // queryable and its reply, and a put made from inside a callback, all complete before the
        // call returns). A callback may therefore run on the thread that called, as well as on
        // the drive thread for what arrives from a peer; a C program written for zenoh-c already
        // tolerates both, and one that puts and then reads what its callback set relies on the
        // first.
        local_delivery: LocalDeliveryDrain::Caller,
        // zenoh's session tells its own liveliness subscribers of its own tokens, and its own
        // liveliness get finds them.
        liveliness_to_self: true,
        // R3073 -- zenoh-c's peer ends what it sends a new peer with the initial interest's
        // Final, and the open of a zenoh peer that dials this one waits for it.
        initial_interest: true,
        reply_keys: wz_session_core::reply_acceptance::ReplyKeyDialect::Zenoh,
        // zenoh-c's callbacks are concurrent across links (`CClosure` is `Sync`): its receive
        // runtime serves each link on its own, and a callback that blocks holds up its link and
        // no other. A face of this session has a thread of its own.
        face_drive: FaceDrive::PerFace,
        shm_clients,
        // R3052 -- shared memory is offered at the handshake on the shared-memory arm (the
        // condition the `shm` module itself has), and a node's multicast transports are reported
        // as shared-memory ones wherever the build carries the axis (MEASURED: the real library's
        // `z_info` printed `is_shm: true` for a zenohd member).
        offer_shm: cfg!(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        )),
        groups_report_shm: cfg!(feature = "zenoh-c-shared-memory"),
    }
}

/// What this ABI's session applies itself of the keys only a session applies, for
/// [`wz_capi_core::open_plan::key_state`]: the QoS `qos/publication` gives its publications,
/// always; shared memory on the shared-memory arm, where its open makes the subsystem when asked;
/// and, where it also holds the session's provider (that arm with the unstable API), the copy of
/// a large put, query value and reply (`crate::shm::Promotion`), so that the list of messages a
/// copy is made for is acted on whole there.
pub(crate) const SESSION_REACH: wz_capi_core::open_plan::SessionReach =
    wz_capi_core::open_plan::SessionReach {
        publication_qos: true,
        shared_memory: cfg!(feature = "zenoh-c-shared-memory"),
        promotion: if cfg!(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        )) {
            wz_capi_core::session_defaults::PromotedMessages::ALL
        } else {
            wz_capi_core::session_defaults::PromotedMessages::NONE
        },
    };

/// What an open of `config` would ask of the operating system, as one JSON object with the keys of
/// the target-build manifest (docs/target-build-contract.md T9): `requires` (what every run of it
/// cannot go on without), `may_require` (the rest it may ask for, `null` when part of it has no
/// name) and `unknown` (why it has none). It reads the config through the same plan [`z_open`]
/// runs, and does not consume it.
///
/// A config the open would refuse returns that refusal's code, and the string names it with the
/// keys at fault: no requirement is written for an open that would not happen.
///
/// A door of `config-verdict`: the requirement table it reads is linked through it alone.
///
/// # Safety
/// `config` must be null or a valid loaned config; `out_requirement` must be valid and writable.
#[cfg(feature = "config-verdict")]
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_config_device_requires(
    config: *const crate::abi::z_loaned_config_t,
    out_requirement: *mut crate::abi::z_owned_string_t,
) -> ZResult {
    guarded(|| {
        if out_requirement.is_null() {
            return Z_ENULL;
        }
        // SAFETY: checked non-null above.
        unsafe { *out_requirement = crate::string::null_string() };
        // SAFETY: the caller's contract; the config is only read.
        let Some(cfg) = (unsafe { config_state(config.cast_mut()) }) else {
            return Z_ENULL;
        };
        let (text, code) = match plan_of::<TokioEngine>(cfg) {
            Ok(plan) => (plan.device_requires().to_json(), Z_OK),
            Err(refusal) => (
                format!(
                    "{refusal:?}: the open refuses this configuration ({})",
                    refusal.key()
                ),
                refusal_code(refusal),
            ),
        };
        // SAFETY: checked non-null above.
        unsafe { *out_requirement = crate::string::owned_string_from(text.as_bytes()) };
        code
    })
}

/// The open `z_open` and `z_open_with_custom_shm_clients` both are: the same config, the same
/// refusals and the same session, over `shm_clients` as its shared-memory reader (R3065). The
/// default is the reader every session had before this crate could be given one, POSIX alone.
///
/// # Safety
/// As [`z_open`].
pub(crate) unsafe fn open_session(
    this_: *mut z_owned_session_t,
    config: *mut z_moved_config_t,
    shm_clients: OpenShmClients,
) -> ZResult {
    // SAFETY: the caller's contract, delegated.
    let cfg = match unsafe { take_config(this_, config) } {
        Ok(cfg) => cfg,
        Err(code) => return code,
    };
    // Everything the document decides, and every refusal, before anything is bound or dialled.
    let plan = plan_of::<TokioEngine>(&cfg);
    // The time base the config names, which the session holds from here on.
    #[cfg(feature = "time-base")]
    let time_base = cfg.time_base.clone();
    drop(cfg);
    let plan = match plan {
        Ok(plan) => plan,
        Err(refusal) => return refusal_code(refusal),
    };
    // The limits of the process's machines the document states hold the process to them, before
    // anything is bound or dialled; an open that would change those a machine was made under is
    // refused as one that states a value the build refuses.
    if let Err(refusal) = plan.admit_process_limits() {
        return refusal_code(refusal);
    }
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    let shm_keys = plan.shm;
    // A router is opened as the router data plane, and a peer or a client that keeps its south
    // apart as the node that places a remote by it. The registry of faces, which forwards between
    // none of the faces it holds, is the open of every other plan, and of every plan in a build
    // without `router-node`.
    #[cfg(feature = "router-node")]
    let node = plan.node_role(plan.role);
    let choices = abi_choices(shm_clients, &plan.session_policy, &plan.session_limits);
    // Mutable only where a shared-memory client set or a time base re-takes the stance below.
    #[allow(unused_mut)]
    let mut arguments = plan.into_arguments(choices);
    // A session on a time base the program supplies: its clock is made over it at the open. A node
    // that forwards between its faces is not timed by one, and its open refuses it by name
    // (`router_refusal`, `Z_EINVAL` below).
    #[cfg(feature = "time-base")]
    {
        arguments.stance.time_base = time_base;
    }
    // R3065 -- a session opened over a client storage advertises the protocols of THAT
    // reader: the stance takes both from the one set, so the list a peer's sender reads is
    // never wider than what the session resolves.
    #[cfg(feature = "zenoh-c-shared-memory")]
    if let Some(wz_capi_core::faces::ShmReader::Clients(set)) = arguments.stance.shm_clients.clone()
    {
        arguments.stance = match arguments.stance.with_shm_clients(set) {
            Ok(stance) => stance,
            // More protocols than an auth segment has slots for: upstream's
            // `AuthUnicast::new` refuses it, which fails the open.
            Err(_) => return Z_ENETWORK,
        };
    }
    #[cfg(feature = "router-node")]
    if let Some(role) = node {
        return open_node(
            this_,
            arguments,
            role,
            #[cfg(all(
                feature = "zenoh-c-shared-memory",
                not(feature = "zenoh-c-no-unstable-api")
            ))]
            shm_keys,
        );
    }
    match arguments.run() {
        Ok(state) => {
            // R2957 — the session's own shared-memory provider, as its
            // config states it; built on first ask, as upstream's is.
            #[cfg(all(
                feature = "zenoh-c-shared-memory",
                not(feature = "zenoh-c-no-unstable-api")
            ))]
            let _ = state.set_abi_extension(crate::shm::SessionShm::from_config(
                shm_keys.enabled,
                shm_keys.transport_optimization,
                shm_keys.pool_size,
            ));
            let h = Box::into_raw(Box::new(SessionHandle::Registry(Box::new(state)))) as Handle;
            unsafe { *this_ = z_owned_session_t::from_handle(h) };
            Z_OK
        }
        Err(error) => open_failure(error),
    }
}

/// The core reports a NEUTRAL failure; zenoh-c's vocabulary for "the session could not be
/// established" is Z_ENETWORK, whichever the cause. A node clock refused for the bound
/// `UHLC_MAX_DELTA_MS` states is a setting the open cannot honour, which this ABI answers as it
/// answers a document that states one ([`refusal_code`]): `Z_EINVAL`.
fn open_failure(error: OpenError) -> ZResult {
    match error {
        OpenError::DriveFailed
        | OpenError::LinkFailed
        | OpenError::SchemeUnknown
        | OpenError::HandshakeFailed(_) => Z_ENETWORK,
        OpenError::ClockRefused(_) => Z_EINVAL,
    }
}

/// Open the node `role` names, as the session of `this_`: what `arguments` ask that the node does
/// not carry yet fails the open by its key, as it does for the Rust API.
///
/// # Safety
/// `this_` must be valid and writable.
#[cfg(feature = "router-node")]
unsafe fn open_node(
    this_: *mut z_owned_session_t,
    arguments: wz_capi_core::open_plan::OpenArguments,
    role: NodeRole,
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    shm_keys: wz_capi_core::open_plan::ShmKeys,
) -> ZResult {
    if arguments.router_refusal().is_some() {
        return Z_EINVAL;
    }
    match arguments.run_node(role) {
        Ok(node) => {
            // The node's own shared-memory provider, as its config states it and as the
            // registry's is: built on first ask.
            #[cfg(all(
                feature = "zenoh-c-shared-memory",
                not(feature = "zenoh-c-no-unstable-api")
            ))]
            let _ = node.set_abi_extension(crate::shm::SessionShm::from_config(
                shm_keys.enabled,
                shm_keys.transport_optimization,
                shm_keys.pool_size,
            ));
            let h =
                Box::into_raw(Box::new(SessionHandle::Node(std::sync::Arc::new(node)))) as Handle;
            // SAFETY: the caller's contract.
            unsafe { *this_ = z_owned_session_t::from_handle(h) };
            Z_OK
        }
        Err(error) => open_failure(error),
    }
}

#[cfg(all(test, feature = "config-verdict"))]
mod device_requires_tests {
    use super::*;
    use crate::config_verdict::tests::ask;

    #[test]
    fn a_client_that_dials_one_address_is_told_its_open_needs_a_tcp_socket() {
        // SAFETY: the fixture builds the config through the C insert path.
        let (rc, text) = unsafe {
            ask(
                wz_capi_c_config_device_requires,
                &[
                    ("mode", "\"client\""),
                    ("connect/endpoints", "[\"tcp/192.0.2.1:7447\"]"),
                    ("scouting/multicast/enabled", "false"),
                ],
            )
        };
        assert_eq!(rc, Z_OK, "{text}");
        assert!(text.starts_with("{\"requires\": ["), "{text}");
        assert!(text.contains("\"sockets-tcp\""), "{text}");
    }

    #[test]
    fn a_null_out_slot_is_refused_before_the_config_is_read() {
        // SAFETY: both pointers are null, which the door refuses before reading either.
        let rc =
            unsafe { wz_capi_c_config_device_requires(std::ptr::null(), std::ptr::null_mut()) };
        assert_eq!(rc, Z_ENULL);
    }
}

/// A document's `zext` member through this ABI as a C program writes it: the session the open makes
/// runs under the policies the member states, and a member the reader refuses fails the open with
/// the code of a configuration refused for what it states. The session is a peer, which a build
/// without `peer` refuses before the document's policies are looked at.
#[cfg(all(test, feature = "peer"))]
mod policy_document_tests {
    use std::ffi::CString;

    use super::*;
    use crate::abi::z_owned_config_t;
    use crate::config::{
        z_config_default, z_config_loan_mut, zc_config_from_str, zc_config_insert_json5,
    };
    use crate::session::*;
    use wz_runtime_tokio_test_support::free_port;
    use wz_session_core::policy::SubscriberOverload;
    use wz_session_core::policy_binding::PolicyValue;

    /// A node clock the open refused (the bound `UHLC_MAX_DELTA_MS` states is one it does not
    /// honour) is a setting the open cannot honour, answered as a document that states one is:
    /// `Z_EINVAL`, where a session that could not be established is `Z_ENETWORK`.
    #[test]
    fn a_refused_node_clock_fails_the_open_as_a_refused_setting() {
        let refused = wz_node_time::node_clock::MaxDeltaRefused::NotMilliseconds {
            stated: "soon".to_owned(),
        };
        assert_eq!(open_failure(OpenError::ClockRefused(refused)), Z_EINVAL);
        assert_eq!(open_failure(OpenError::DriveFailed), Z_ENETWORK);
        assert_eq!(
            open_failure(OpenError::HandshakeFailed(
                wz_capi_core::drive::HandshakeFailure::Unexpected
            )),
            Z_ENETWORK,
            "a handshake the far end refused is a session that could not be established"
        );
    }

    /// A value of `subscriber-overload` other than the build default that the build's domain
    /// allows, by its id; the build default itself where the build allows one value.
    fn a_chosen_overload() -> &'static str {
        <SubscriberOverload as PolicyValue>::ALL
            .iter()
            .copied()
            .find(|value| {
                *value != <SubscriberOverload as PolicyValue>::DEFAULT
                    && <SubscriberOverload as PolicyValue>::DOMAIN.contains(*value)
            })
            .unwrap_or(<SubscriberOverload as PolicyValue>::DEFAULT)
            .id()
    }

    /// Open a peer that listens on the loopback and scouts for nobody, read by
    /// `zc_config_from_str` from a document whose `zext` member is `member`: the code of the open, and
    /// the session it made, a gravestone when it made none.
    unsafe fn open_with(member: &str) -> (ZResult, z_owned_session_t) {
        let document = CString::new(format!(
            r#"{{ mode: "peer", listen: {{ endpoints: ["tcp/127.0.0.1:{}"] }},
                  scouting: {{ multicast: {{ enabled: false }} }}, zext: {member} }}"#,
            free_port()
        ))
        .unwrap();
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(zc_config_from_str(&mut cfg, document.as_ptr()), Z_OK);
        let mut session: z_owned_session_t = std::mem::zeroed();
        let code = z_open(
            &mut session,
            (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
            std::ptr::null(),
        );
        (code, session)
    }

    #[test]
    fn a_session_runs_under_the_policies_its_document_states() {
        let value = a_chosen_overload();
        // SAFETY: a session this test opens, reads through its loan and closes; the config is a
        // local the open consumes.
        unsafe {
            let (code, mut session) = open_with(&format!(
                r#"{{ policies: {{ "subscriber-overload": "{value}" }} }}"#
            ));
            assert_eq!(code, Z_OK);
            let handle = session_handle(z_session_loan(&session)).expect("the open made a session");
            assert_eq!(handle.session_policy().subscriber_overload().id(), value);
            let _ = z_close(z_session_loan_mut(&mut session), std::ptr::null_mut());
            z_session_drop((&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    #[test]
    fn a_refused_wz_member_fails_the_open_as_a_refused_configuration() {
        // SAFETY: as above; the open makes no session, so there is none to close.
        unsafe {
            let (code, session) =
                open_with(r#"{ policies: { "subscriber-overload": "sometimes" } }"#);
            assert_eq!(code, Z_EINVAL);
            assert!(
                session_handle(z_session_loan(&session)).is_none(),
                "a refused open leaves the gravestone"
            );
        }
    }

    /// Open the same peer as [`open_with`], its config made by `z_config_default` and one
    /// `zc_config_insert_json5` per key, the keys of `zext` after the peer's own, each insert
    /// answering `Z_OK`: the code of the open, and the session it made.
    unsafe fn open_inserting(member: &[(&str, &str)]) -> (ZResult, z_owned_session_t) {
        let listen = format!(r#"["tcp/127.0.0.1:{}"]"#, free_port());
        let peer = [
            ("mode", r#""peer""#),
            ("listen/endpoints", listen.as_str()),
            ("scouting/multicast/enabled", "false"),
        ];
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        for (key, value) in peer.iter().chain(member) {
            let (k, v) = (CString::new(*key).unwrap(), CString::new(*value).unwrap());
            assert_eq!(
                zc_config_insert_json5(z_config_loan_mut(&mut cfg), k.as_ptr(), v.as_ptr()),
                Z_OK,
                "{key} = {value}"
            );
        }
        let mut session: z_owned_session_t = std::mem::zeroed();
        let code = z_open(
            &mut session,
            (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
            std::ptr::null(),
        );
        (code, session)
    }

    /// A policy stated by inserting under `zext/policies` reaches the session the open makes, as
    /// the same statement in a document does.
    #[test]
    fn a_session_runs_under_the_policies_its_inserts_state() {
        let value = a_chosen_overload();
        let quoted = format!(r#""{value}""#);
        // SAFETY: as above.
        unsafe {
            let (code, mut session) =
                open_inserting(&[("zext/policies/subscriber-overload", quoted.as_str())]);
            assert_eq!(code, Z_OK);
            let handle = session_handle(z_session_loan(&session)).expect("the open made a session");
            assert_eq!(handle.session_policy().subscriber_overload().id(), value);
            let _ = z_close(z_session_loan_mut(&mut session), std::ptr::null_mut());
            z_session_drop((&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// An open whose config states no policy runs as zenoh-c does: this ABI stands in for
    /// zenoh-c, and the session it makes holds zenoh-c's own snapshot, not the declared defaults.
    #[test]
    fn a_session_that_states_no_policy_runs_as_zenoh_c_does() {
        assert_eq!(STANDS_IN_FOR, Original::ZenohC);
        // SAFETY: as above.
        unsafe {
            let (code, mut session) = open_inserting(&[]);
            assert_eq!(code, Z_OK);
            let handle = session_handle(z_session_loan(&session)).expect("the open made a session");
            assert_eq!(
                *handle.session_policy(),
                SessionPolicy::of_original(Original::ZenohC)
            );
            let _ = z_close(z_session_loan_mut(&mut session), std::ptr::null_mut());
            z_session_drop((&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// The session limits of the registry of faces `handle` is: what the open handed its tables.
    fn limits_of(handle: &SessionHandle) -> wz_session_core::limits::SessionLimits {
        match handle {
            SessionHandle::Registry(state) => *state.shared.session_limits(),
            #[cfg(feature = "router-node")]
            SessionHandle::Node(_) => {
                panic!("a peer that listens and keeps no south apart opens as the registry")
            }
        }
    }

    /// Open a peer as [`open_inserting`] does, with `inserts`, and compare what the session runs
    /// under with what `expected` states: a member a node takes reaches the session's limits, and
    /// one it refuses fails the open as a refused configuration and opens nothing.
    ///
    /// # Safety
    /// As [`open_inserting`].
    unsafe fn open_held_to(
        name: &str,
        inserts: &[(&str, &str)],
        expected: &wz_session_core::limit_corpus::Expected,
    ) {
        let (code, mut session) = open_inserting(inserts);
        if !expected.is_selected() {
            assert_eq!(code, Z_EINVAL, "{name}");
            assert!(
                session_handle(z_session_loan(&session)).is_none(),
                "{name}: a refused open leaves the gravestone"
            );
            return;
        }
        assert_eq!(code, Z_OK, "{name}");
        let handle = session_handle(z_session_loan(&session)).expect("the open made a session");
        let held = expected.check_session(&limits_of(handle));
        let _ = z_close(z_session_loan_mut(&mut session), std::ptr::null_mut());
        z_session_drop((&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>());
        if let Err(why) = held {
            panic!("{name}: {why}");
        }
    }

    /// The limits stated by inserting `zext/limits`, or each `zext/limits/<id>` on its own, reach
    /// the session the open makes, for each member of the corpus every door is held to, as a node
    /// reads it: a limit the build does not have, a value that is no whole number, a value its
    /// domain leaves out and a limit only the build decides fail the open.
    #[test]
    fn a_session_runs_under_the_limits_its_inserts_state() {
        use wz_session_core::limit_corpus::cases;

        for case in cases() {
            // SAFETY: as above; the session a taken member opens is closed by the helper.
            unsafe {
                open_held_to(
                    case.name,
                    &[("zext/limits", case.limits.as_str())],
                    &case.node,
                );
            }
            let by_key: Vec<(String, String)> = case
                .node
                .selected()
                .iter()
                .map(|(limit, value)| {
                    let value = wz_session_core::limit_corpus::json5_value(*value);
                    (format!("zext/limits/{limit}"), value)
                })
                .collect();
            if by_key.is_empty() {
                continue;
            }
            let inserts: Vec<(&str, &str)> = by_key
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_str()))
                .collect();
            // SAFETY: as above.
            unsafe { open_held_to(case.name, &inserts, &case.node) };
        }
    }

    /// An insert the member stores and the resolution refuses fails the open with the code of a
    /// configuration refused for what it states: a value the policy does not have, a policy the
    /// build does not have, a profile it does not have, a member that is no object, and a limit
    /// the build does not have.
    #[test]
    fn a_refused_insert_fails_the_open_as_a_refused_configuration() {
        for refused in [
            ("zext/policies/subscriber-overload", r#""sometimes""#),
            ("zext/policies/no-such-policy", r#""on""#),
            ("zext/profile", r#""no-such-profile""#),
            ("zext", r#""standard""#),
            ("zext/limits", "{ NO_SUCH_LIMIT: 1 }"),
        ] {
            // SAFETY: as above; the open makes no session, so there is none to close.
            unsafe {
                let (code, session) = open_inserting(&[refused]);
                assert_eq!(code, Z_EINVAL, "{refused:?}");
                assert!(
                    session_handle(z_session_loan(&session)).is_none(),
                    "{refused:?}: a refused open leaves the gravestone"
                );
            }
        }
    }
}

/// The locators a session lists are where its listeners bound: a listener stated with port 0 is
/// dialled at the port it was given, and a session that listens on nothing, or is not there,
/// lists none.
#[cfg(all(test, feature = "peer"))]
mod locator_tests {
    use std::ffi::CString;

    use super::*;
    use crate::abi::z_owned_config_t;
    use crate::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
    use crate::session::*;

    /// Open a session from `entries`, one `zc_config_insert_json5` per key: the code of the open,
    /// and the session it made.
    unsafe fn open(entries: &[(&str, &str)]) -> (ZResult, z_owned_session_t) {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        for (key, value) in entries {
            let (k, v) = (CString::new(*key).unwrap(), CString::new(*value).unwrap());
            assert_eq!(
                zc_config_insert_json5(z_config_loan_mut(&mut cfg), k.as_ptr(), v.as_ptr()),
                Z_OK,
                "{key} = {value}"
            );
        }
        let mut session: z_owned_session_t = std::mem::zeroed();
        let code = z_open(
            &mut session,
            (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
            std::ptr::null(),
        );
        (code, session)
    }

    unsafe fn close(mut session: z_owned_session_t) {
        let _ = z_close(z_session_loan_mut(&mut session), std::ptr::null_mut());
        z_session_drop((&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>());
    }

    #[test]
    fn a_listener_bound_to_port_zero_is_dialled_at_the_port_it_was_given() {
        // SAFETY: sessions this test opens, reads through their loans and closes; each config is
        // a local the open consumes.
        unsafe {
            let (code, listener) = open(&[
                ("mode", r#""peer""#),
                ("listen/endpoints", r#"["tcp/127.0.0.1:0"]"#),
                ("scouting/multicast/enabled", "false"),
            ]);
            assert_eq!(code, Z_OK);
            let locators =
                info_locators(z_session_loan(&listener)).expect("the open made a session");
            assert_eq!(locators.len(), 1, "one listener, one locator: {locators:?}");
            let port = locators[0]
                .strip_prefix("tcp/127.0.0.1:")
                .and_then(|port| port.parse::<u16>().ok())
                .expect("a tcp locator on the address the listener was stated at");
            assert_ne!(
                port, 0,
                "the locator names the port the system gave the listener"
            );

            // The port is the listener's: a client told only this locator opens, which a client
            // does once it holds a session with what it dialled.
            let connect = format!(r#"["{}"]"#, locators[0]);
            let (code, client) = open(&[
                ("mode", r#""client""#),
                ("connect/endpoints", connect.as_str()),
                ("scouting/multicast/enabled", "false"),
            ]);
            assert_eq!(code, Z_OK, "a client dialling {connect} opens");
            assert_eq!(
                info_locators(z_session_loan(&client)),
                Some(Vec::new()),
                "a session that listens on nothing lists no locator"
            );
            close(client);
            close(listener);
        }
    }

    #[test]
    fn no_session_lists_no_locator() {
        let gravestone = z_owned_session_t::null_value();
        // SAFETY: a null loan, and the loan of a gravestone whose handle slot is null; neither is
        // read past the slot.
        unsafe {
            assert!(info_locators(std::ptr::null()).is_none());
            assert!(info_locators(z_session_loan(&gravestone)).is_none());
        }
    }
}

/// A session that scouts for nobody and connects to nobody, for the tests of the doors that declare
/// on a session: a peer, the registry's, or a router, a node's.
#[cfg(test)]
pub(crate) mod quiet_peer {
    use std::ffi::CString;

    use crate::abi::{z_moved_config_t, z_moved_session_t, z_owned_config_t, z_owned_session_t};
    use crate::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
    use crate::result::Z_OK;
    use crate::session::{z_close, z_open, z_session_drop, z_session_loan_mut};

    /// Open a peer.
    ///
    /// # Safety
    /// None of the caller's: every handle it passes is a local of its own.
    pub(crate) unsafe fn open() -> z_owned_session_t {
        open_as("peer")
    }

    /// Open a session of `mode`, listening on a loopback port of its own.
    ///
    /// # Safety
    /// As [`open`].
    pub(crate) unsafe fn open_as(mode: &str) -> z_owned_session_t {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        let listen = format!(
            "[\"tcp/127.0.0.1:{}\"]",
            wz_runtime_tokio_test_support::free_port()
        );
        for (key, value) in [
            ("scouting/multicast/enabled", "false".to_owned()),
            ("mode", format!("\"{mode}\"")),
            ("listen/endpoints", listen),
        ] {
            let key = CString::new(key).unwrap();
            let value = CString::new(value).unwrap();
            assert_eq!(
                zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), value.as_ptr()),
                Z_OK,
                "{mode}"
            );
        }
        let mut session: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(
                &mut session,
                (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
                std::ptr::null()
            ),
            Z_OK
        );
        session
    }

    /// Close `session`, whether or not it was closed already, and let it go.
    ///
    /// # Safety
    /// `session` is one [`open`] answered.
    pub(crate) unsafe fn close(mut session: z_owned_session_t) {
        let _ = z_close(z_session_loan_mut(&mut session), std::ptr::null_mut());
        z_session_drop((&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>());
    }
}
