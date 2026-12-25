// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `z_open`, the session ownership family, and the mapping of an open's refusals onto zenoh-c's
//! codes.
//!
//! What a config document means for an open (the role, the endpoints, the phases, the security,
//! and every refusal) is `wz_open_plan::open_plan::OpenPlan`, one value for every engine, read
//! here for the engine the build runs its sessions on (`plan_of`). This module holds what is
//! the same on every engine: the doors that take the config and own the handle, and the codes a
//! refusal is answered with. The session itself and its open are the engine's half: the
//! cooperative engine's (`coop_engine`, `os-host`), a handle type `SessionHandle` with its
//! `open`, `close` and `is_closed`.

use std::ffi::c_void;

use wz_open_plan::open_plan::{
    dial_role, refuse_unrouted_router, EngineBuild, EngineCarries, OpenPlan, OpenRefusal,
    StatedEndpoints,
};
use wz_open_plan::secret_text::SecretText;
use wz_session_core::bounded::{heap_text_copy, CapacityFull};
use wz_session_core::json5::Json5Value;
use wz_session_core::policy::Original;

use crate::abi::{z_loaned_session_t, z_moved_config_t, z_moved_session_t, z_owned_session_t};
use crate::config::{config_state, ConfigState};
use crate::ffi::{guard_val, guarded};
use crate::option_defaults::{defaults, write_defaults, Defaults};
use crate::result::{ZResult, Z_EINVAL, Z_ENETWORK, Z_ENULL, Z_OK};

// Read by the link doors (`crate::events`) and the session's admin space alone.
#[cfg(any(
    not(feature = "zenoh-c-no-unstable-api"),
    all(
        feature = "os-host",
        feature = "queryable",
        feature = "local-queryable"
    )
))]
pub(crate) use udp_mtu::ZENOH_UDP_MTU;

#[cfg(any(
    not(feature = "zenoh-c-no-unstable-api"),
    all(
        feature = "os-host",
        feature = "queryable",
        feature = "local-queryable"
    )
))]
mod udp_mtu {
    /// The MTU zenoh's UDP multicast link reports, by target
    /// (`io/zenoh-links/zenoh-link-udp/src/lib.rs` @
    /// `const UDP_MAX_MTU: BatchSize = u16::MAX - 8 - 40;` and the `UDP_MTU_LIMIT` beside it):
    /// what a group member's link reports as its MTU, in the link doors and in the session's
    /// admin space. Where zenoh's limit is its `UDP_MAX_MTU`, it is the one the session core
    /// declares, which the zenoh preset's datagram links receive into.
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    pub(crate) const ZENOH_UDP_MTU: u16 = wz_session_core::link::UDP_MAX_MTU;
    #[cfg(target_os = "macos")]
    pub(crate) const ZENOH_UDP_MTU: u16 = 9_216;
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    pub(crate) const ZENOH_UDP_MTU: u16 = 8_192;
}

// A session's open for the doors' tests: a peer with nothing to open, which only a build of the
// `listen-in-background` policy starts alone.
#[cfg(all(test, feature = "peer", feature = "listen-in-background"))]
pub(crate) mod quiet_peer;

// The engine's half of the session (`lib.rs` refuses a build without it).
#[cfg(feature = "os-host")]
mod coop_engine;
#[cfg(feature = "os-host")]
use coop_engine as engine;
#[cfg(all(feature = "os-host", any(feature = "liveliness", feature = "query")))]
pub(crate) use coop_engine::shut_or;
#[cfg(all(feature = "os-host", feature = "scout"))]
pub(crate) use coop_engine::survey;
#[cfg(feature = "os-host")]
pub(crate) use coop_engine::{
    own_publication, stamps_publications, Engine, EngineHold, SessionHandle,
};
/// Where a session's listeners can be dialled, the one path either engine answers it on.
pub use engine::info_locators;
/// The link schemes a session of this build opens a link of, as its engine carries them.
#[cfg(feature = "config-verdict")]
pub(crate) use engine::link_schemes;
/// The engine a plan is read for and what its session applies itself, which the configuration
/// doors answer by (`crate::config_surface::wz_capi_c_config_disposition`).
#[cfg(feature = "config-surface")]
pub(crate) use engine::{Build, SESSION_REACH};
// The open with a client storage of its own, which `shm`'s `z_open_with_custom_shm_clients` is.
#[cfg(all(
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
pub(crate) use engine::open_with_shm_clients;

/// Read the [`SessionHandle`] behind a loaned session.
///
/// # Safety
/// `zs` must be null, or a valid loaned session whose handle slot holds a live
/// `Box::into_raw::<SessionHandle>` pointer (what [`z_open`] installs).
pub(crate) unsafe fn session_handle<'a>(
    zs: *const z_loaned_session_t,
) -> Option<&'a SessionHandle> {
    if zs.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*zs).handle };
    if handle.is_null() {
        return None;
    }
    // SAFETY: as above — a live `Box<SessionHandle>` this crate leaked.
    Some(unsafe { &*(handle as *const SessionHandle) })
}

/// Construct and open a session, consuming the moved config (zenoh-c `z_open`).
///
/// # Safety
/// `this_` must be valid and writable; `config` must be a valid moved config.
/// `_options` is accepted for ABI compatibility and ignored — zenoh-c's
/// `z_open_options_t` is a single `uint8_t _dummy` at this version.
#[no_mangle]
pub unsafe extern "C" fn z_open(
    this_: *mut z_owned_session_t,
    config: *mut z_moved_config_t,
    _options: *const c_void,
) -> ZResult {
    // SAFETY: the caller's contract, delegated.
    let opened = guarded(|| unsafe { engine::open(this_, config) });
    // What the open logged on the program's thread is handed on now, where it holds nothing.
    wz_session_core::diag::flush();
    opened
}

/// What a refusal of the open is, in zenoh-c's two codes.
///
/// zenoh-c answers every refusal of `zenoh::open` with `Z_ENETWORK` (`src/session.rs` @
/// `result::Z_ENETWORK`). A configuration that reaches an open which cannot be established
/// (nothing to dial, a group where a link is needed, a transport that refuses its own offer, a
/// gossip target or a router weighed twice, material the open cannot make a mechanism or a
/// channel of) is that code, as the same configs are on the real library. One the open refuses
/// for what it STATES and the real library would open (a key this build cannot hold, a role it
/// does not have, a credential stated by half) is `Z_EINVAL`, a setting the open cannot honour.
/// The match is exhaustive: a new refusal must choose.
fn refusal_code(refusal: OpenRefusal) -> ZResult {
    match refusal {
        OpenRefusal::DocumentUnreadable
        | OpenRefusal::Security
        | OpenRefusal::TlsNotInBuild
        | OpenRefusal::ZenohId
        | OpenRefusal::Scouting
        | OpenRefusal::RoleNotInBuild
        | OpenRefusal::TimestampingNotInBuild
        | OpenRefusal::MulticastCompressionNotInBuild
        | OpenRefusal::Namespace
        | OpenRefusal::GatewayNotCarried
        | OpenRefusal::LinkNotInBuild
        | OpenRefusal::PluginHostNotInBuild
        | OpenRefusal::Aggregation
        | OpenRefusal::StatsNotInBuild
        | OpenRefusal::Policies
        | OpenRefusal::ConnectPastLimit
        | OpenRefusal::ProcessLimitOverBuild { .. }
        | OpenRefusal::ProcessLimitsTaken
        | OpenRefusal::GossipNotInBuild
        | OpenRefusal::EndpointTailsDiffer
        | OpenRefusal::SessionsPastBuild
        | OpenRefusal::LinksPastBuild => Z_EINVAL,
        OpenRefusal::QosWithLowlatency
        | OpenRefusal::GossipTarget
        | OpenRefusal::RepeatedLinkWeight
        | OpenRefusal::SecurityMaterial
        | OpenRefusal::TlsMaterial
        | OpenRefusal::NothingToDial
        | OpenRefusal::UnsupportedProtocol
        | OpenRefusal::GroupInConnect
        | OpenRefusal::NoDialableEndpoint => Z_ENETWORK,
    }
}

/// zenoh-c's `mode` key (`Z_CONFIG_MODE_KEY`, `zenoh_constants.h:23`).
const MODE_KEY: &str = "mode";
/// `connect/endpoints` (`Z_CONFIG_CONNECT_KEY`, `:24`).
const CONNECT_KEY: &str = "connect/endpoints";
/// `listen/endpoints` (`Z_CONFIG_LISTEN_KEY`, `:25`).
const LISTEN_KEY: &str = "listen/endpoints";

/// Every string the value at `key` denotes, in written order: a string itself, an array its
/// string elements, anything else none.
///
/// Upstream's own `parse_args.h` spells a mode and an endpoint either bare or as a one-element
/// list, and zenoh-c dials the whole `connect/endpoints` list.
fn stated_strings<'a>(cfg: &'a ConfigState, key: &str) -> Vec<&'a str> {
    match cfg.value(key) {
        Some(Json5Value::String(text)) => vec![text.as_str()],
        Some(Json5Value::Array(items)) => items
            .iter()
            .filter_map(|item| match item {
                Json5Value::String(text) => Some(text.as_str()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// A copy of `cfg` that states `mode`, as `mode` when it states none.
///
/// The open picks its role from `mode` and, when the key is absent, dials as zenoh's default
/// role, a peer, in a build that carries the peer role, and as a client in one that does not
/// (`wz_open_plan::open_plan::dial_role`), while wz's reader resolves an absent `mode` to
/// upstream's default whatever the build carries. A mode-dependent value such as
/// `connect/timeout_ms: { client: 0, peer: -1 }` read through that reader would then be resolved
/// for a role the session does not dial as; stating the dialled role first makes the two
/// readings one.
///
/// `Err` when the heap has no room for the copy.
fn stating_mode(cfg: &ConfigState, mode: &str) -> Result<ConfigState, CapacityFull<()>> {
    let mut copy = cfg.try_deep_copy()?;
    if copy.value(MODE_KEY).is_none() {
        let mode = heap_text_copy(mode).ok_or(CapacityFull(()))?;
        copy.try_insert_value(MODE_KEY, Json5Value::String(mode))?;
    }
    Ok(copy)
}

/// The endpoints the flat config store states for this open: `connect/endpoints` is the whole
/// list (R2948: each endpoint is dialled on its own schedule) and `listen/endpoints` is what the
/// store holds, empty when it holds none (the plan then asks the document).
fn stated_endpoints(cfg: &ConfigState) -> StatedEndpoints {
    let all = |key| {
        stated_strings(cfg, key)
            .into_iter()
            .map(str::to_owned)
            .collect()
    };
    StatedEndpoints {
        connect: all(CONNECT_KEY),
        listen: all(LISTEN_KEY),
    }
}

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
        let (text, code) = match plan_of(cfg) {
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

/// The plan an open of `cfg` runs: the one reading of a config that [`open_session`] opens and
/// `wz_capi_c_config_device_requires` describes (`config-verdict`), so the two cannot read a
/// document differently.
///
/// The upstream implementation this ABI stands in for: a session it opens starts from that
/// implementation's own behaviour where the build and the config state nothing
/// ([`SessionPolicy::of_original`]), so a plain build runs as zenoh-c does.
pub(crate) const STANDS_IN_FOR: Original = Original::ZenohC;

/// What this library carries over its engine, read from the engine's own statement: the peer and
/// router roles and what a peer does with its scouting group are this library's (`peer`,
/// `router-node`, `peer-scouting`), whatever its engine's crate was built with. Those features turn the engine's on, and another crate of the same build can turn them on
/// too (a test build's dependency, a program's other library), so a library built without the role
/// still refuses it by its key and never listens.
const fn library_carries(engine: EngineCarries) -> EngineCarries {
    EngineCarries {
        peer: cfg!(feature = "peer") && engine.peer,
        scout_answer: cfg!(feature = "peer-scouting") && engine.scout_answer,
        scout_autoconnect: cfg!(feature = "peer-scouting") && engine.scout_autoconnect,
        router_node: cfg!(feature = "router-node") && engine.router_node,
        ..engine
    }
}

/// The document is read for the role the session DIALS as, because several keys are
/// mode-dependent upstream ([`stating_mode`]). It goes through wz's one reader
/// of a stock config, in the plan, read for what this library carries over its engine
/// ([`library_carries`]).
pub(crate) fn plan_of(cfg: &ConfigState) -> Result<OpenPlan, OpenRefusal> {
    type E = engine::Build;
    let role = dial_role::<E>(stated_strings(cfg, MODE_KEY).first().copied());
    let stated = stated_endpoints(cfg);
    // A heap with no room for the document leaves none, which the plan refuses as unreadable.
    let document = stating_mode(cfg, role.to_str())
        .ok()
        .and_then(|stated| stated.read_nested().ok());
    let plan = OpenPlan::resolve::<E>(
        role,
        stated,
        document.as_ref().map(SecretText::expose),
        STANDS_IN_FOR,
    )?;
    // Each engine opens a router as a node; a library built without one has no router to open,
    // and the session it would open in its place forwards nothing between its faces.
    refuse_unrouted_router(role, E::CARRIES.router_node)?;
    // Subregions of `gateway/south` are placed by a node alone. An engine that runs one opens
    // one where the plan fits it; one that does not has nothing here to place a remote by, and
    // the open says so and does not run without them.
    plan.refuse_uncarried_south(role, E::CARRIES.router_node)?;
    Ok(plan)
}

/// The config `z_open` is handed, taken from the caller: the session is written as a gravestone
/// first, so it is one on every refusal after, as zenoh-c states ("the session will be in its
/// gravestone state"), and the moved config is left null, so a defensive `z_config_drop` after
/// the open is a no-op. `Z_ENULL` for a null session or config, which zenoh-c's references cannot
/// be, and `Z_EINVAL` for a config in its gravestone state, as zenoh-c answers a config it is not
/// provided (zenoh-c `src/session.rs` @ `crate::report_error!("Config not provided");`).
///
/// # Safety
/// As [`z_open`].
pub(crate) unsafe fn take_config(
    this_: *mut z_owned_session_t,
    config: *mut z_moved_config_t,
) -> Result<Box<ConfigState>, ZResult> {
    if this_.is_null() || config.is_null() {
        return Err(Z_ENULL);
    }
    // SAFETY: the caller's contract; written before any fallible work.
    unsafe { *this_ = z_owned_session_t::null_value() };
    // SAFETY: the caller's contract.
    let loaned = unsafe { &raw mut (*config)._this } as *mut crate::abi::z_loaned_config_t;
    // SAFETY: as above.
    if unsafe { config_state(loaned) }.is_none() {
        return Err(Z_EINVAL);
    }
    // SAFETY: as above.
    let handle = unsafe { (*config)._this.handle };
    // SAFETY: as above.
    unsafe { (*config)._this = crate::abi::z_owned_config_t::null_value() };
    // SAFETY: a live `Box<ConfigState>` this crate leaked, as `config_state` found it; z_open
    // consumes it.
    Ok(unsafe { Box::from_raw(handle as *mut ConfigState) })
}

/// Close a session (zenoh-c `z_close`): stop the drive loop and join its thread.
/// Does not free the owned struct — that is [`z_session_drop`].
///
/// # Safety
/// `session` must be null or a valid loaned session.
#[no_mangle]
pub unsafe extern "C" fn z_close(
    session: *mut z_loaned_session_t,
    _options: *mut c_void,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract, delegated.
        match unsafe { session_handle(session) } {
            Some(handle) => {
                // A session the application drives is closed on its drive thread alone, where its
                // links are called.
                #[cfg(feature = "config-drive")]
                if let Some(code) = handle.refuses_close() {
                    return code;
                }
                // The close would wait for what the frames below this call hold.
                if handle.engine_ref().is_in_program_call() {
                    return crate::result::Z_EGENERIC;
                }
                handle.close();
                // What the close logged is handed on, as the open's is.
                wz_session_core::diag::flush();
                Z_OK
            }
            None => Z_ENULL,
        }
    })
}

/// `true` iff the owned session holds a live handle (zenoh-c
/// `z_internal_session_check`).
///
/// # Safety
/// `this_` must be null or a valid owned session.
#[no_mangle]
pub unsafe extern "C" fn z_internal_session_check(this_: *const z_owned_session_t) -> bool {
    guard_val(false, || {
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Zero an owned session (zenoh-c `z_internal_session_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned session.
#[no_mangle]
pub unsafe extern "C" fn z_internal_session_null(this_: *mut z_owned_session_t) {
    if !this_.is_null() {
        unsafe { *this_ = z_owned_session_t::null_value() };
    }
}

/// Borrow a session immutably (zenoh-c `z_session_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned session.
#[no_mangle]
pub unsafe extern "C" fn z_session_loan(
    this_: *const z_owned_session_t,
) -> *const z_loaned_session_t {
    this_ as *const z_loaned_session_t
}

/// Borrow a session mutably (zenoh-c `z_session_loan_mut`).
///
/// # Safety
/// `this_` must be null or a valid owned session.
#[no_mangle]
pub unsafe extern "C" fn z_session_loan_mut(
    this_: *mut z_owned_session_t,
) -> *mut z_loaned_session_t {
    this_ as *mut z_loaned_session_t
}

/// Drop an owned session (zenoh-c `z_session_drop`): closes if not already, then
/// frees the `SessionHandle` (a crate-private type, so not a link in this public documentation).
///
/// # Safety
/// `this_` must be null or a valid moved session whose handle is live.
#[no_mangle]
pub unsafe extern "C" fn z_session_drop(this_: *mut z_moved_session_t) {
    crate::abi::owned_row!(
        drop z_owned_session_t,
        z_moved_session_t,
        z_internal_session_null,
        z_internal_session_check,
        z_session_drop,
    );
    let _ = guarded(|| {
        // SAFETY: the caller's contract; a live handle is a leaked `Box<SessionHandle>`.
        unsafe {
            crate::abi::retire(this_, |v| {
                let handle = Box::from_raw(v.handle as *mut SessionHandle);
                handle.close();
                drop(handle);
            })
        };
        Z_OK
    });
}

/// zenoh-c's `z_open_options_t` (`zenoh_commons.h:883-885`) — a placeholder.
///
/// Declared rather than taken as `void*` so a C program using the documented
/// shape compiles, and so the footprint gate can measure it.
#[repr(C)]
pub struct z_open_options_t {
    /// Upstream's own name for the placeholder byte.
    pub _dummy: u8,
}

/// zenoh-c's `z_close_options_t` (`zenoh_commons.h:473-491`).
///
/// FEATURE-DEPENDENT, like the publisher options: `Z_FEATURE_UNSTABLE_API`
/// replaces the placeholder byte with a close timeout and a concurrent-close
/// handle out-pointer.
#[repr(C)]
pub struct z_close_options_t {
    /// The close timeout in milliseconds; 0 means upstream's default of 10 s.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    pub internal_timeout_ms: u32,
    /// An optional out-pointer for a concurrent-close handle. wz closes
    /// synchronously, so a non-null request here is ACCEPTED and the handle is
    /// left untouched — a named divergence rather than a silent one, and the
    /// shape a caller who never sets it cannot observe.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    pub internal_out_concurrent: *mut c_void,
    /// Upstream's placeholder on the no-unstable arm.
    #[cfg(feature = "zenoh-c-no-unstable-api")]
    pub _dummy: u8,
}

/// Upstream's defaults for `z_open_options_t` (zenoh-c `z_open_options_default`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_open_options_default(this_: *mut z_open_options_t) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), OPEN_DEFAULTS) };
}

/// The defaults [`z_open_options_default`] writes: its one placeholder byte zero.
const OPEN_DEFAULTS: Defaults = defaults!(z_open_options_t);

/// Upstream's defaults for `z_close_options_t` (zenoh-c
/// `z_close_options_default`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_close_options_default(this_: *mut z_close_options_t) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), CLOSE_DEFAULTS) };
}

/// The defaults [`z_close_options_default`] writes: no timeout of its own and no count of the
/// tasks left, or, without the unstable API, its one placeholder byte zero.
const CLOSE_DEFAULTS: Defaults = defaults!(z_close_options_t);

// --- R311y568: the CONCURRENT-CLOSE handle family ---------------------------

/// zenoh-c `zc_owned_concurrent_close_handle_t` — 16 bytes at align 8, MEASURED
/// against the unstable oracle's header (it is declared on that arm only, which
/// is why the whole family is unstable-gated here as upstream gates it).
///
/// ## wz closes SYNCHRONOUSLY, so this handle is always a gravestone
///
/// [`z_close_options_t::internal_out_concurrent`] already records the divergence:
/// wz's close runs to completion inside `z_close`, so there is no separate task
/// to control and the out-param is left untouched. The four functions below are
/// therefore the operations on a handle that is never non-null.
///
/// That is not a stub. Upstream's contract for an uninitialised handle is that
/// `zc_internal_concurrent_close_handle_check` reads `false`, `_wait` has nothing
/// to wait for, and `_drop` is a no-op — which is exactly what a C program that
/// never set the option gets from upstream too, and exactly what it gets here
/// whether or not it set it. Their absence, by contrast, was a LINK error for any
/// program that named them.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
#[repr(C)]
pub struct zc_owned_concurrent_close_handle_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [u8; 8],
}

/// Moved concurrent-close handle (zenoh-c `zc_moved_concurrent_close_handle_t`).
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
#[repr(C)]
pub struct zc_moved_concurrent_close_handle_t {
    pub(crate) _this: zc_owned_concurrent_close_handle_t,
}

// wz closes synchronously, so a handle never holds a close to wait for.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
crate::abi::owned_type!(
    zc_owned_concurrent_close_handle_t,
    zc_moved_concurrent_close_handle_t,
    |_v| false
);

#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
const _: () = {
    assert!(std::mem::size_of::<zc_owned_concurrent_close_handle_t>() == 16);
    assert!(std::mem::align_of::<zc_owned_concurrent_close_handle_t>() == 8);
    assert!(std::mem::size_of::<zc_moved_concurrent_close_handle_t>() == 16);
};

#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
impl zc_owned_concurrent_close_handle_t {
    /// The gravestone value — the only value wz ever produces.
    pub(crate) fn null_value() -> Self {
        Self {
            handle: std::ptr::null_mut(),
            _pad: [0u8; 8],
        }
    }
}

/// Wait for a concurrent close to finish (zenoh-c
/// `zc_concurrent_close_handle_wait`).
///
/// `Z_OK` on a gravestone, which is the honest answer rather than a convenient
/// one: wz's `z_close` has ALREADY completed by the time it returns, so "the
/// close this handle refers to has finished" is true. Reporting an error would
/// tell a C program its session failed to close when it did.
///
/// # Safety
/// `handle` must be null or a valid moved concurrent-close handle.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
#[no_mangle]
pub unsafe extern "C" fn zc_concurrent_close_handle_wait(
    handle: *mut zc_moved_concurrent_close_handle_t,
) -> crate::result::ZResult {
    // SAFETY: the caller's contract, delegated — the handle is consumed either
    // way, as a `zc_moved_*` parameter must be.
    unsafe { zc_concurrent_close_handle_drop(handle) };
    crate::result::Z_OK
}

/// Free a concurrent-close handle (zenoh-c `zc_concurrent_close_handle_drop`).
///
/// # Safety
/// `this_` must be null or a valid moved concurrent-close handle.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
#[no_mangle]
pub unsafe extern "C" fn zc_concurrent_close_handle_drop(
    this_: *mut zc_moved_concurrent_close_handle_t,
) {
    crate::abi::owned_row!(
        drop zc_owned_concurrent_close_handle_t,
        zc_moved_concurrent_close_handle_t,
        zc_internal_concurrent_close_handle_null,
        zc_internal_concurrent_close_handle_check,
        zc_concurrent_close_handle_drop,
    );
    // SAFETY: the caller's contract; the gravestone is written and nothing is let go.
    unsafe { crate::abi::retire(this_, |_| ()) };
}

/// `true` iff the handle refers to a live concurrent close (zenoh-c
/// `zc_internal_concurrent_close_handle_check`).
///
/// Always `false` here — see the type's docs.
///
/// # Safety
/// `this_` must be null or a valid owned concurrent-close handle.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
#[no_mangle]
pub unsafe extern "C" fn zc_internal_concurrent_close_handle_check(
    this_: *const zc_owned_concurrent_close_handle_t,
) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Zero a concurrent-close handle (zenoh-c
/// `zc_internal_concurrent_close_handle_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned concurrent-close handle.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
#[no_mangle]
pub unsafe extern "C" fn zc_internal_concurrent_close_handle_null(
    this_: *mut zc_owned_concurrent_close_handle_t,
) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = zc_owned_concurrent_close_handle_t::null_value() };
    }
}

/// The last error this thread recorded, as a view string (zenoh-c
/// `zc_get_last_error`).
///
/// wz records none: every entry point in this crate reports its verdict through
/// its `z_result_t` return, and [`crate::ffi`] maps even a panic onto
/// `Z_EINVAL` rather than stashing a message. So this writes the EMPTY view,
/// which is upstream's own answer when nothing has failed.
///
/// The divergence is that a wz caller learns nothing MORE from this than the
/// return code already told them — never something different, and never a stale
/// message from an unrelated call, which is the failure mode a thread-local
/// error string has.
///
/// UNSTABLE-gated, because upstream gates it (`zenoh_commons.h:5774`).
///
/// # Safety
/// `out` must be null or valid and writable.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
#[no_mangle]
pub unsafe extern "C" fn zc_get_last_error(out: *mut crate::abi::z_view_string_t) {
    if !out.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *out = crate::abi::z_view_string_t::null_value() };
    }
}

/// `true` iff the session has been closed (zenoh-c `z_session_is_closed`).
///
/// R311y564 — the accessor existed on `SessionState` from the day the drive
/// loop was written, and its doc comment named this very export; only the
/// `#[no_mangle]` wrapper was missing, so a C program asking the question did
/// not link. A null or gravestoned handle reads as CLOSED, which is the safe
/// direction: there is no live session behind it.
///
/// # Safety
/// `session` must be null or a valid loaned session.
#[no_mangle]
pub unsafe extern "C" fn z_session_is_closed(session: *const z_loaned_session_t) -> bool {
    guard_val(true, || {
        // SAFETY: the caller's contract, delegated.
        unsafe { session_handle(session) }.is_none_or(SessionHandle::is_closed)
    })
}

#[cfg(test)]
mod stated_key_tests {
    use super::*;

    fn stating(key: &str, value: Json5Value) -> ConfigState {
        let mut cfg = ConfigState::default();
        cfg.insert_value(key, value);
        cfg
    }

    fn text(s: &str) -> Json5Value {
        Json5Value::String(s.to_owned())
    }

    #[test]
    fn a_key_denotes_its_string_or_the_strings_of_its_list_in_order() {
        assert_eq!(
            stated_strings(&stating(MODE_KEY, text("peer")), MODE_KEY),
            ["peer"]
        );
        let list = Json5Value::Array(vec![
            text("tcp/127.0.0.1:1"),
            Json5Value::Number("7".to_owned()),
            text("udp/127.0.0.1:2"),
        ]);
        assert_eq!(
            stated_strings(&stating(CONNECT_KEY, list), CONNECT_KEY),
            ["tcp/127.0.0.1:1", "udp/127.0.0.1:2"],
            "a list's strings in written order, its other elements none"
        );
        assert!(stated_strings(&stating(MODE_KEY, Json5Value::Bool(true)), MODE_KEY).is_empty());
        assert!(stated_strings(&ConfigState::default(), LISTEN_KEY).is_empty());
        assert!(
            stated_strings(&stating(MODE_KEY, text("peer")), LISTEN_KEY).is_empty(),
            "another key's value is not this one's"
        );
    }

    #[test]
    fn a_stated_mode_is_kept_and_an_absent_one_is_the_dialled_role() {
        let peer = stating(MODE_KEY, text("peer"));
        assert_eq!(
            stating_mode(&peer, "client")
                .expect("room for the copy")
                .value(MODE_KEY),
            Some(&text("peer"))
        );
        let none = ConfigState::default();
        assert_eq!(
            stating_mode(&none, "client")
                .expect("room for the copy")
                .value(MODE_KEY),
            Some(&text("client"))
        );
        assert_eq!(
            none.value(MODE_KEY),
            None,
            "the config itself is not changed"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An open refused for the limits of the process's machines, over the build's value or other
    /// than those a machine was made under, is a value this ABI refuses, as a refused document is.
    #[test]
    fn a_refused_limit_of_the_process_is_an_invalid_value() {
        assert_eq!(refusal_code(OpenRefusal::ProcessLimitsTaken), Z_EINVAL);
        assert_eq!(
            refusal_code(OpenRefusal::ProcessLimitOverBuild {
                limit: "MESSAGE_CATALOG_ENTRIES"
            }),
            Z_EINVAL
        );
    }

    /// A document that states what the engine cannot hold, gossip in a build without it or
    /// endpoint tails it cannot run apart, is refused as a value, as a clock the build lacks is.
    #[test]
    fn a_stated_key_the_engine_cannot_hold_is_an_invalid_value() {
        assert_eq!(refusal_code(OpenRefusal::TimestampingNotInBuild), Z_EINVAL);
        assert_eq!(refusal_code(OpenRefusal::GossipNotInBuild), Z_EINVAL);
        assert_eq!(refusal_code(OpenRefusal::EndpointTailsDiffer), Z_EINVAL);
        assert_eq!(refusal_code(OpenRefusal::SessionsPastBuild), Z_EINVAL);
        assert_eq!(refusal_code(OpenRefusal::LinksPastBuild), Z_EINVAL);
    }

    /// A document upstream reads and fails the start of the node by, a router weighed twice, is an
    /// open that could not be established, as the gossip target upstream refuses there is.
    #[test]
    fn what_upstream_refuses_at_the_start_of_the_node_is_a_failed_open() {
        assert_eq!(refusal_code(OpenRefusal::GossipTarget), Z_ENETWORK);
        assert_eq!(refusal_code(OpenRefusal::RepeatedLinkWeight), Z_ENETWORK);
    }

    /// A session of this ABI opens at zenoh-c's own value of each policy whose declared default
    /// moved to zenoh-pico's own, so what a plain build runs did not move with the core's
    /// defaults. A value is read where the build's domain holds it, which an environment that
    /// states the policy narrows to the stated value. Turned red by an open resolved over the
    /// declared default rather than zenoh-c's, or by a table that lost zenoh-c's own value of one.
    #[test]
    fn a_session_opens_at_zenoh_cs_own_values_not_the_declared_defaults() {
        use wz_session_core::policy::{original_default, POLICIES};

        const MOVED: [(&str, &str); 34] = [
            ("tx-expiry-keeps-session", "off"),
            ("multicast-link-requires-iface", "off"),
            ("crossing-links", "tie-by-zid"),
            ("handshake-cookie", "stateless"),
            ("held-publish-drop", "held-faces"),
            ("aggregate-filter-match", "intersects"),
            ("lookup-after-loss", "off"),
            ("scout-multicast-interfaces", "on"),
            ("tls-empty-roots-refused", "off"),
            ("declare-qos-ext", "stamped"),
            ("held-replies-at-deadline", "deliver"),
            ("redeclared-key-announce", "once"),
            ("initial-push-interest-id", "none"),
            ("reply-err-key", "query-key"),
            ("reply-err-qos", "query"),
            ("unwritable-reply", "answer-err"),
            ("consolidation-numbering", "auto-at-zero"),
            ("liveliness-interest-qos", "carry"),
            ("join-sn-resolution", "default"),
            ("open-initial-sn", "zid-hash"),
            ("link-lease", "peers"),
            ("droppable", "best-effort-or-drop"),
            ("initial-push-remote", "north-bound-peer"),
            ("fragment-first-after-gap", "restart"),
            ("stale-sn-chain", "keep"),
            ("reply-ext-chain", "read-past"),
            ("retraction-naming", "none"),
            ("entity-key-declaration", "zenoh"),
            ("link-refusal", "close-with-reason"),
            ("establishment-failure", "close-with-reason"),
            ("lease-expiry", "after-last-receipt"),
            ("endpoint-pair-rule", "zenoh"),
            ("key-declaration-demand", "south-on-interest"),
            ("closed-entity-key", "keep"),
        ];
        // The policies `deploy/wz-config.toml` carries by the `zenoh-session-rules` capability.
        const ZENOH_SESSION_RULES: [&str; 14] = [
            "join-sn-resolution",
            "open-initial-sn",
            "link-lease",
            "droppable",
            "fragment-first-after-gap",
            "stale-sn-chain",
            "reply-ext-chain",
            "reply-err-qos",
            "unwritable-reply",
            "initial-push-remote",
            "request-target",
            "consolidation-numbering",
            "liveliness-interest-qos",
            "closed-entity-key",
        ];
        let opened = wz_open_plan::open_plan::resolve_policy(None, STANDS_IN_FOR);
        for (id, own) in MOVED {
            assert_eq!(original_default(id, STANDS_IN_FOR), Some(own), "{id}");
            let Some(entry) = POLICIES.iter().find(|entry| entry.is_named(id)) else {
                // A policy a capability carries has no row in a build without it, which runs its
                // first value alone: `off`, zenoh-c's own, for the refusal of empty TLS roots, and
                // zenoh-pico's for the rules of zenoh's session and for which links are told a key
                // expression.
                if id == "tls-empty-roots-refused" {
                    assert!(!opened.tls_empty_roots_refused());
                } else if id == "key-declaration-demand"
                    && !cfg!(feature = "keyexpr-declare-on-interest")
                {
                    assert_eq!(
                        opened.key_declaration_demand(),
                        wz_session_core::policy::KeyDeclarationDemand::EveryLink
                    );
                } else {
                    assert!(
                        ZENOH_SESSION_RULES.contains(&id) && !cfg!(feature = "zenoh-session-rules"),
                        "{id}: a row is missing only for a rule of zenoh's session in a build \
                         without them, and for key-declaration-demand in a build without \
                         keyexpr-declare-on-interest"
                    );
                }
                continue;
            };
            if entry.domain().contains(own) {
                assert_eq!(entry.value_in(&opened), own, "{id}");
            }
        }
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
