// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The SCOUT plane — multicast peer discovery, and the `hello` a discovered
//! peer is reported as.
//!
//! The DRIVE is zenoh's scout a program asks for, run by the engine the build runs its sessions on
//! (`window`): a Scout on every interface the config's group can be reached by, again at
//! upstream's cadence, each Hello handed over as it arrives, for the budget the options state. This
//! module is only the shim — read the options and the config, map a neutral hello onto zenoh-c's
//! types, and call the C closure.
//!
//! ## `whatami` is an INDEXED BITMASK, not an ordinal list
//!
//! `Z_WHATAMI_ROUTER` is 1, `PEER` is 2 and `CLIENT` is 4, so 3 is
//! "router|peer" — a COMBINATION, not a third role. Rendering it as a role list
//! indexed by the value is the mistake this module pins against, and it is
//! invisible to a test that only checks the two single-bit values.

use std::ffi::{c_int, c_void};

use wz_open_plan::scouting_plan::ScoutingPlan;
use wz_open_plan::zenoh_config::ZenohNodeConfig;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::scouting_host::{
    ScoutedHello, SCOUTING_TIMEOUT_DEFAULT_MS, SCOUTING_WHAT_DEFAULT,
};

use crate::abi::{
    z_loaned_hello_t, z_moved_closure_hello_t, z_moved_config_t, z_moved_hello_t,
    z_owned_closure_hello_t, z_owned_hello_t, z_owned_string_array_t, z_view_string_t, Handle,
};
use crate::config::ConfigState;
use crate::ffi::{guard_val, guarded};
use crate::option_defaults::{defaults, preset, write_defaults, Defaults};
use crate::result::{ZResult, Z_EGENERIC, Z_EINVAL, Z_ENULL, Z_OK};
use crate::string::view_string_over;
use crate::string_array::StringArrayState;
use crate::zid::z_id_t;

/// What `z_scout` reads of its options before it scouts: the roles asked for and the budget.
#[derive(Debug, PartialEq, Eq)]
struct ScoutRequest {
    what: u8,
    budget_ms: u64,
}

impl ScoutRequest {
    /// Read off the options, or off their defaults when there are none, as zenoh-c reads them
    /// (`src/scouting.rs` @ `let options = options.cloned().unwrap_or_default();`): the config's
    /// `scouting/timeout` is a session's, which upstream's scout does not read. `None` for a
    /// `what` that names no set of roles once it is read as a byte, as zenoh-c reads it
    /// (`WhatAmIMatcher::try_from(options.what as u8)`), which the scout refuses.
    fn read(options: Option<&z_scout_options_t>) -> Option<Self> {
        let (what, budget_ms) = options.map_or(
            (
                c_int::from(SCOUTING_WHAT_DEFAULT),
                SCOUTING_TIMEOUT_DEFAULT_MS,
            ),
            |options| (options.what, options.timeout_ms),
        );
        // Cut to its low byte, as zenoh-c's cast cuts it.
        let what = what as u8;
        (what <= ALL_ROLES).then_some(Self { what, budget_ms })
    }
}

/// Every role's bit: the largest `what` a scout takes.
const ALL_ROLES: u8 = (Z_WHATAMI_ROUTER | Z_WHATAMI_PEER | Z_WHATAMI_CLIENT) as u8;

/// The plan a scout of `cfg` for the roles `what` names runs, and the policies its sockets are
/// opened under: the group, the interface and the hop limit the config states, read by the reader
/// an open reads it with, and nothing else of it, as upstream's scout reads its config
/// ([`ScoutingPlan::for_scout`]). `None` for a config that reader refuses or whose
/// `scouting/multicast/address` is not a socket address in zenoh's form, which the scout refuses
/// rather than scouting somewhere the config did not name.
fn scout_plan(cfg: &ConfigState, what: u8) -> Option<(ScoutingPlan, SessionPolicy)> {
    let document = cfg.read_nested().ok()?;
    let node = ZenohNodeConfig::from_json5(document.expose()).ok()?.config;
    let plan = ScoutingPlan::for_scout(&node, what).ok()?;
    // The policies the config states, each one it leaves unstated at zenoh-c's own value, as an
    // open resolves them.
    let policy =
        wz_open_plan::open_plan::resolve_policy(Some(&node), crate::session::STANDS_IN_FOR);
    Some((plan, policy))
}

/// The scout of the engine the build runs its sessions on, by the same rule `z_open` picks the
/// engine with: zenoh's scout of `plan` for the roles `what` names for `budget_ms`, under
/// `policy`, on the host's sockets and the clock a session opened from `cfg` runs on, lending
/// every Hello to `each` as it arrives, and returning once the budget has passed; `false` for a
/// scout that could not be run.
#[cfg(feature = "os-host")]
mod window {
    use wz_capi_coop::scout::sockets_of;
    use wz_capi_port::ScoutAsk;
    use wz_open_plan::scouting_plan::ScoutingPlan;
    use wz_session_core::policy::SessionPolicy;
    use wz_session_core::scouting_host::ScoutedHello;

    use crate::config::ConfigState;

    pub(super) fn scout(
        cfg: &ConfigState,
        plan: &ScoutingPlan,
        policy: &SessionPolicy,
        what: u8,
        budget_ms: u64,
        mut each: impl FnMut(&ScoutedHello),
    ) -> bool {
        // The time base the config names, which the config holds for the window.
        #[cfg(feature = "time-base")]
        let time_base = cfg.time_base.as_ref();
        #[cfg(not(feature = "time-base"))]
        let time_base = {
            let _ = cfg;
            None
        };
        // Each Scout names no asker, as zenoh's scout's do.
        let ask = ScoutAsk::under((plan.group, plan.port), what, None, budget_ms, policy);
        crate::session::survey(time_base, ask, sockets_of(plan, policy), |hello| {
            each(hello);
            true
        });
        true
    }
}

/// `Z_WHATAMI_ROUTER` = 1.
pub const Z_WHATAMI_ROUTER: c_int = 1;
/// `Z_WHATAMI_PEER` = 2.
pub const Z_WHATAMI_PEER: c_int = 2;
/// `Z_WHATAMI_CLIENT` = 4.
pub const Z_WHATAMI_CLIENT: c_int = 4;

/// The three roles as DATA symbols, which zenoh-c exports beside the `z_whatami_t` enum
/// (`zenoh_commons.h`: `extern const unsigned int Z_ROUTER`, `Z_PEER`, `Z_CLIENT`). A program
/// that names them without the enum links against these, and a shared library that lacks them
/// leaves it with an undefined reference; the values are the bits of the role mask above.
#[no_mangle]
pub static Z_ROUTER: std::ffi::c_uint = Z_WHATAMI_ROUTER as std::ffi::c_uint;
#[no_mangle]
pub static Z_PEER: std::ffi::c_uint = Z_WHATAMI_PEER as std::ffi::c_uint;
#[no_mangle]
pub static Z_CLIENT: std::ffi::c_uint = Z_WHATAMI_CLIENT as std::ffi::c_uint;

/// zenoh-c `z_scout_options_t` (`zenoh_commons.h:1115-1125`) — 16 bytes.
#[repr(C)]
pub struct z_scout_options_t {
    /// The scouting budget in milliseconds.
    pub timeout_ms: u64,
    /// Which roles to scout for — a BITMASK (`z_what_t`).
    pub what: c_int,
}

const _: () = {
    assert!(std::mem::size_of::<z_scout_options_t>() == 16);
    assert!(std::mem::align_of::<z_scout_options_t>() == 8);
};

/// Fill default scout options (zenoh-c `z_scout_options_default`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_scout_options_default(this_: *mut z_scout_options_t) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), SCOUT_DEFAULTS) };
}

/// The defaults [`z_scout_options_default`] writes: the scouting host's timeout and kinds.
const SCOUT_DEFAULTS: Defaults = defaults!(
    z_scout_options_t,
    &[
        preset!(z_scout_options_t, timeout_ms: u64 = SCOUTING_TIMEOUT_DEFAULT_MS),
        preset!(z_scout_options_t, what: c_int = SCOUTING_WHAT_DEFAULT as c_int),
    ]
);

/// Render a `whatami` bitmask as a static view string (zenoh-c
/// `z_whatami_to_view_string`).
///
/// The strings are `'static`, so the view borrows nothing the caller can
/// outlive.
///
/// # Safety
/// `str_out` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_whatami_to_view_string(
    whatami: c_int,
    str_out: *mut z_view_string_t,
) -> ZResult {
    guarded(|| {
        if str_out.is_null() {
            return Z_ENULL;
        }
        // Written before the lookup so an unknown mask leaves an empty string
        // rather than a stale stack value.
        // SAFETY: the caller's contract.
        unsafe { *str_out = z_view_string_t::null_value() };
        // Indexed by the MASK, so the combinations render as combinations. A
        // list indexed by role ordinal would print "client" for router|peer.
        let text = match whatami {
            1 => "router",
            2 => "peer",
            3 => "router|peer",
            4 => "client",
            5 => "router|client",
            6 => "peer|client",
            7 => "router|peer|client",
            _ => return Z_EINVAL,
        };
        // SAFETY: the caller's contract; `text` is `'static`.
        unsafe { *str_out = view_string_over(text) };
        Z_OK
    })
}

/// Behind a hello handle: one discovered peer, the Hello the scout decoded, read in zenoh-c's
/// forms when a door asks.
#[repr(C)]
pub(crate) struct HelloState {
    /// This state's own address, set once it sits where it stays: the first word a loaned
    /// pointer names (`crate::loan_at`), so a pointer to the state and a pointer to an owned
    /// hello that holds it both read back as this state.
    me: usize,
    hello: ScoutedHello,
}

impl HelloState {
    fn new(hello: ScoutedHello) -> Self {
        Self { me: 0, hello }
    }

    /// Record the address this state is at. Call it once the state is where it stays.
    fn bind(&mut self) {
        self.me = self as *const HelloState as usize;
    }
}

/// Read the [`HelloState`] behind a loaned hello.
///
/// # Safety
/// `this_` must be null or a valid loaned hello whose handle is live.
unsafe fn hello_state<'a>(this_: *const z_loaned_hello_t) -> Option<&'a HelloState> {
    // SAFETY: the caller's contract — the first word at `this_` is the state's address, whether
    // `this_` is the state or the owned hello that holds it (`crate::loan_at`).
    let at = unsafe { crate::loan_at::state_at(this_ as *const c_void) };
    if at.is_null() {
        return None;
    }
    // SAFETY: a live `HelloState` this crate owns.
    Some(unsafe { &*at.cast::<HelloState>() })
}

/// The discovered peer's zid (zenoh-c `z_hello_zid`).
///
/// # Safety
/// `this_` must be null or a live loaned hello.
#[no_mangle]
pub unsafe extern "C" fn z_hello_zid(this_: *const z_loaned_hello_t) -> z_id_t {
    guard_val(z_id_t::empty(), || {
        // SAFETY: the caller's contract, delegated.
        unsafe { hello_state(this_) }
            .map_or_else(z_id_t::empty, |s| z_id_t::from_wire(s.hello.zid.as_slice()))
    })
}

/// The discovered peer's role (zenoh-c `z_hello_whatami`).
///
/// # Safety
/// `this_` must be null or a live loaned hello.
#[no_mangle]
pub unsafe extern "C" fn z_hello_whatami(this_: *const z_loaned_hello_t) -> c_int {
    guard_val(Z_WHATAMI_PEER, || {
        // SAFETY: the caller's contract, delegated.
        unsafe { hello_state(this_) }
            .map_or(Z_WHATAMI_PEER, |s| c_int::from(s.hello.whatami.to_api()))
    })
}

/// The discovered peer's advertised locators (zenoh-c `z_hello_locators`).
///
/// Writes an OWNED array the caller drops, rather than a borrow: `z_scout.c`
/// reads the locators inside the callback and drops them there, but nothing in
/// the ABI stops it from keeping them, and a borrow would dangle the moment the
/// callback returned.
///
/// # Safety
/// `this_` must be null or a live loaned hello; `locators_out` must be null or
/// valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_hello_locators(
    this_: *const z_loaned_hello_t,
    locators_out: *mut z_owned_string_array_t,
) {
    guard_val((), || {
        if locators_out.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        unsafe { *locators_out = z_owned_string_array_t::null_value() };
        // SAFETY: the caller's contract, delegated.
        let locators = match unsafe { hello_state(this_) } {
            Some(state) => state.hello.locators.as_slice(),
            None => &[],
        };
        let handle = Box::into_raw(Box::new(StringArrayState::from_strings(locators))) as Handle;
        // SAFETY: the caller's contract.
        unsafe { *locators_out = z_owned_string_array_t::from_handle(handle) };
    });
}

/// Borrow an owned hello (zenoh-c `z_hello_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned hello.
#[no_mangle]
pub unsafe extern "C" fn z_hello_loan(this_: *const z_owned_hello_t) -> *const z_loaned_hello_t {
    this_ as *const z_loaned_hello_t
}

/// `true` iff the owned hello holds a live state (zenoh-c
/// `z_internal_hello_check`).
///
/// # Safety
/// `this_` must be null or a valid owned hello.
#[no_mangle]
pub unsafe extern "C" fn z_internal_hello_check(this_: *const z_owned_hello_t) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Zero an owned hello (zenoh-c `z_internal_hello_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned hello.
#[no_mangle]
pub unsafe extern "C" fn z_internal_hello_null(this_: *mut z_owned_hello_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_hello_t::null_value() };
    }
}

// --- R311y568: the hello's mutable loan + the owned-copy pair ---------------

/// Mutably borrow an owned hello (zenoh-c `z_hello_loan_mut`).
///
/// A CAST, like its immutable twin: owned and loaned hello share one layout with
/// the handle at offset 0, which is what lets `hello_state` serve both.
///
/// # Safety
/// `this_` must be null or a valid owned hello.
#[no_mangle]
pub unsafe extern "C" fn z_hello_loan_mut(this_: *mut z_owned_hello_t) -> *mut z_loaned_hello_t {
    this_ as *mut z_loaned_hello_t
}

/// Deep-copy a borrowed hello into an owned one (zenoh-c `z_hello_clone`).
///
/// The reason a hello NEEDS an owned copy: `z_scout.c` reads inside the callback,
/// but nothing in the ABI stops a program from keeping the peer's identity, and
/// the borrow it was handed dies when the callback returns — the same argument
/// [`z_hello_locators`] already makes for handing back an OWNED locator array
/// rather than a view.
///
/// # Safety
/// `dst` must be null or valid and writable; `this_` must be null or a live
/// loaned hello.
#[no_mangle]
pub unsafe extern "C" fn z_hello_clone(dst: *mut z_owned_hello_t, this_: *const z_loaned_hello_t) {
    guard_val((), || {
        if dst.is_null() {
            return;
        }
        // The gravestone first, so cloning a null hello yields an empty owned
        // value rather than leaving a stale stack one.
        // SAFETY: the caller's contract.
        unsafe { *dst = z_owned_hello_t::null_value() };
        // SAFETY: the caller's contract, delegated.
        let Some(state) = (unsafe { hello_state(this_) }) else {
            return;
        };
        let mut copy = Box::new(HelloState::new(state.hello.clone()));
        copy.bind();
        let handle = Box::into_raw(copy) as Handle;
        // SAFETY: the caller's contract.
        unsafe { *dst = z_owned_hello_t::from_handle(handle) };
    });
}

/// Take ownership of a mutably borrowed hello (zenoh-c
/// `z_hello_take_from_loaned`).
///
/// A MOVE out of an owned hello, a COPY out of a callback's argument, for the reason spelled out
/// at [`crate::sample::z_sample_take_from_loaned`]: the loaned pointer names either a live owned
/// value, which is emptied, or a callback frame's state, which is copied (`crate::loan_at`).
///
/// # Safety
/// `dst` must be null or valid and writable; `src` must be null, a live owned hello or a live
/// loaned hello.
#[no_mangle]
pub unsafe extern "C" fn z_hello_take_from_loaned(
    dst: *mut z_owned_hello_t,
    src: *mut z_loaned_hello_t,
) {
    if dst.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    match unsafe { crate::loan_at::take_slot(src as *mut c_void, z_owned_hello_t::null_value()) } {
        Some(handle) => {
            // SAFETY: the caller's contract — `dst` is writable. The word moved is not followed.
            unsafe { *dst = z_owned_hello_t::from_handle(handle) }
        }
        // SAFETY: the caller's contract, delegated.
        None => unsafe { z_hello_clone(dst, src as *const z_loaned_hello_t) },
    }
}

/// Free an owned hello (zenoh-c `z_hello_drop`).
///
/// # Safety
/// `this_` must be null or a valid moved hello.
#[no_mangle]
pub unsafe extern "C" fn z_hello_drop(this_: *mut z_moved_hello_t) {
    crate::abi::owned_row!(
        drop z_owned_hello_t,
        z_moved_hello_t,
        z_internal_hello_null,
        z_internal_hello_check,
        z_hello_drop,
    );
    let _ = guarded(|| {
        // SAFETY: the caller's contract; a live handle is a leaked `Box<HelloState>`.
        unsafe { crate::abi::retire(this_, |v| drop(Box::from_raw(v.handle as *mut HelloState))) };
        Z_OK
    });
}

/// Construct a hello closure from its parts (zenoh-c `z_closure_hello`).
///
/// # Safety
/// `this_` must be valid and writable; `call` / `drop` must be null or valid C
/// function pointers.
#[no_mangle]
pub unsafe extern "C" fn z_closure_hello(
    this_: *mut z_owned_closure_hello_t,
    call: crate::abi::z_closure_hello_callback_t,
    drop: crate::abi::z_closure_drop_callback_t,
    context: *mut c_void,
) {
    guard_val((), || {
        if this_.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        unsafe {
            *this_ = z_owned_closure_hello_t {
                context,
                call,
                drop,
            }
        };
    });
}

/// Drop a hello closure that was never used (zenoh-c `z_closure_hello_drop`).
///
/// # Safety
/// `closure_` must be null or a valid moved closure.
#[no_mangle]
pub unsafe extern "C" fn z_closure_hello_drop(closure_: *mut z_moved_closure_hello_t) {
    crate::abi::owned_row!(
        drop z_owned_closure_hello_t,
        z_moved_closure_hello_t,
        crate::handlers::z_internal_closure_hello_null,
        crate::handlers::z_internal_closure_hello_check,
        z_closure_hello_drop,
    );
    let _ = guarded(|| {
        // SAFETY: the caller's contract.
        unsafe { crate::abi::retire(closure_, |v| crate::abi::release_closure(v.context, v.drop)) };
        Z_OK
    });
}

/// Scout the network for peers (zenoh-c `z_scout`), consuming the config and
/// the closure.
///
/// BLOCKS for the whole budget, which is upstream's contract: `z_scout.c` calls
/// it and then prints its summary line, so returning early would reorder that
/// program's output. Each Hello reaches the closure as it arrives, a node that
/// answers several Scouts or on several interfaces once for each, as upstream's
/// scout hands them over.
///
/// The closure's `drop` runs exactly ONCE, AFTER the last callback — that is the
/// signal `z_scout.c` prints "Dropping scout" on.
///
/// Refused with `Z_EINVAL`, as zenoh-c refuses them: a `what` that names no set
/// of roles, which leaves the config the caller's; no config; and a config whose
/// scouting group is not a socket address.
///
/// # Safety
/// `config` must be null or a valid moved config, which is consumed;
/// `callback` must be null or a valid moved closure, which is consumed;
/// `options` must be null or a valid scout options struct.
#[no_mangle]
pub unsafe extern "C" fn z_scout(
    config: *mut z_moved_config_t,
    callback: *mut z_moved_closure_hello_t,
    options: *const z_scout_options_t,
) -> ZResult {
    guarded(|| {
        if callback.is_null() {
            return Z_ENULL;
        }
        // Take the closure APART first, exactly as upstream does: the parts are
        // lifted out and the slot nulled, so the `drop` this function runs at
        // the end cannot also be run by a later `z_closure_hello_drop` on the
        // same storage.
        // SAFETY: the caller's contract.
        let (user_call, user_drop, user_ctx) = unsafe {
            let owned = &mut (*callback)._this;
            let parts = (owned.call, owned.drop, owned.context);
            *owned = z_owned_closure_hello_t::null_value();
            parts
        };
        // The user's drop is armed on EVERY exit path below — an early return
        // that skipped it would leave the C program waiting for a completion
        // signal that never comes.
        let run_drop = || {
            if let Some(dropfn) = user_drop {
                // SAFETY: upstream's contract — drop runs once; unwinds caught.
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
                    dropfn(user_ctx);
                }));
            }
        };

        // The options are read before the config is taken, as zenoh-c reads them: a `what` it
        // refuses leaves the config the caller's.
        // SAFETY: the caller's contract: `options` is null or a valid struct.
        let Some(ScoutRequest { what, budget_ms }) =
            ScoutRequest::read(unsafe { options.as_ref() })
        else {
            run_drop();
            return Z_EINVAL;
        };
        // Consume the config: read what we need, then release the handle.
        let cfg: Option<Box<ConfigState>> = if config.is_null() {
            None
        } else {
            // SAFETY: the caller's contract.
            unsafe {
                let handle = (*config)._this.handle;
                (*config)._this = crate::abi::z_owned_config_t::null_value();
                if handle.is_null() {
                    None
                } else {
                    Some(Box::from_raw(handle as *mut ConfigState))
                }
            }
        };
        // A scout of no config is refused, as zenoh-c refuses it ("Config not provided").
        let Some(cfg) = cfg else {
            run_drop();
            return Z_EINVAL;
        };
        let Some((plan, policy)) = scout_plan(&cfg, what) else {
            run_drop();
            return Z_EINVAL;
        };

        // The config is kept for the window, which may run on a time base it holds.
        let scouted = window::scout(&cfg, &plan, &policy, what, budget_ms, |hello| {
            let Some(call) = user_call else {
                return;
            };
            let mut state = HelloState::new(hello.clone());
            // Bound where it stays: the callback's argument is the state itself, the first word
            // of which is its address (`crate::loan_at`).
            state.bind();
            let loaned = &state as *const HelloState as *mut z_loaned_hello_t;
            // SAFETY: `call` is the C callback and `state` outlives it; the
            // borrowed hello is valid only for its duration. An unwind across
            // the C boundary is UB, so it is caught.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
                call(loaned, user_ctx);
            }));
        });

        run_drop();
        if scouted {
            Z_OK
        } else {
            Z_EGENERIC
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abi::z_moved_string_array_t;
    use crate::string_array::{
        z_string_array_drop, z_string_array_get, z_string_array_len, z_string_array_loan,
    };

    /// A config built through the C doors from `entries`, each a key and its json5 text, which
    /// `f` reads; dropped after.
    fn with_config<R>(entries: &[(&str, &str)], f: impl FnOnce(&ConfigState) -> R) -> R {
        use crate::abi::{z_moved_config_t, z_owned_config_t};
        use crate::config::{
            config_state, z_config_default, z_config_drop, z_config_loan_mut,
            zc_config_insert_json5,
        };

        // SAFETY: a zeroed owned config is the gravestone this ABI defines.
        let mut cfg: z_owned_config_t = unsafe { std::mem::zeroed() };
        // SAFETY: a writable owned slot.
        assert_eq!(unsafe { z_config_default(&mut cfg) }, Z_OK);
        for (key, value) in entries {
            let key = std::ffi::CString::new(*key).expect("no NUL");
            let value = std::ffi::CString::new(*value).expect("no NUL");
            // SAFETY: a live config and two NUL-terminated strings.
            let rc = unsafe {
                zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), value.as_ptr())
            };
            assert_eq!(rc, Z_OK, "the insert takes {value:?}");
        }
        // SAFETY: a live config.
        let state = unsafe { config_state(z_config_loan_mut(&mut cfg)) }.expect("a config");
        let read = f(state);
        // SAFETY: the owned config is live and dropped once.
        unsafe { z_config_drop((&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>()) };
        read
    }

    /// The options are read as zenoh-c reads them: their defaults where there are none, whatever
    /// the config states of `scouting/timeout`, and a `what` cut to its low byte, refused once
    /// that byte names a bit no role has.
    #[test]
    fn a_scout_reads_its_options_as_zenoh_c_does() {
        let options = |what: c_int| z_scout_options_t {
            timeout_ms: 25,
            what,
        };
        assert_eq!(
            ScoutRequest::read(None),
            Some(ScoutRequest {
                what: 3,
                budget_ms: 1000
            }),
            "no options: zenoh-c's defaults"
        );
        assert_eq!(
            ScoutRequest::read(Some(&options(7))),
            Some(ScoutRequest {
                what: 7,
                budget_ms: 25
            })
        );
        assert_eq!(
            ScoutRequest::read(Some(&options(0))),
            Some(ScoutRequest {
                what: 0,
                budget_ms: 25
            }),
            "no role is a set of roles"
        );
        assert_eq!(
            ScoutRequest::read(Some(&options(0x102))).map(|request| request.what),
            Some(2),
            "the low byte"
        );
        assert_eq!(ScoutRequest::read(Some(&options(8))), None);
        assert_eq!(ScoutRequest::read(Some(&options(-1))), None);
    }

    /// How many times the closure of a refusal test was dropped.
    unsafe extern "C" fn count_drop(context: *mut c_void) {
        // SAFETY: the context is the test's counter, alive for the scout.
        unsafe {
            (*(context as *const std::sync::atomic::AtomicUsize))
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        };
    }

    /// A scout zenoh-c refuses is refused with `Z_EINVAL` and its closure dropped once: a `what`
    /// that names a bit no role has, which leaves the config the caller's, and no config at all.
    #[test]
    fn a_scout_zenoh_c_refuses_is_refused_and_drops_its_closure() {
        use crate::abi::{z_moved_config_t, z_owned_config_t};
        use crate::config::{z_config_default, z_config_drop, z_internal_config_check};
        use std::sync::atomic::AtomicUsize;
        use std::sync::atomic::Ordering::SeqCst;

        let dropped = AtomicUsize::new(0);
        let closure = || {
            // SAFETY: a zeroed owned closure is the gravestone `z_closure_hello` overwrites.
            let mut closure: z_owned_closure_hello_t = unsafe { std::mem::zeroed() };
            let context = &dropped as *const AtomicUsize as *mut c_void;
            // SAFETY: a writable slot; the context is the test's counter.
            unsafe { z_closure_hello(&mut closure, None, Some(count_drop), context) };
            closure
        };
        let refused = z_scout_options_t {
            timeout_ms: 25,
            what: 8,
        };
        // SAFETY: a zeroed owned config is the gravestone this ABI defines.
        let mut cfg: z_owned_config_t = unsafe { std::mem::zeroed() };
        // SAFETY: a writable owned slot.
        assert_eq!(unsafe { z_config_default(&mut cfg) }, Z_OK);
        let mut first = closure();
        // SAFETY: a live config and closure, and options that outlive the call.
        let rc = unsafe {
            z_scout(
                (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
                (&mut first as *mut z_owned_closure_hello_t).cast::<z_moved_closure_hello_t>(),
                &refused,
            )
        };
        assert_eq!(rc, Z_EINVAL, "a what of no roles");
        assert_eq!(dropped.load(SeqCst), 1);
        // SAFETY: the owned config, read and then dropped once.
        unsafe {
            assert!(
                z_internal_config_check(&cfg),
                "a refused what leaves the config the caller's"
            );
            z_config_drop((&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>());
        }

        let mut second = closure();
        // SAFETY: no config, a live closure and no options.
        let rc = unsafe {
            z_scout(
                std::ptr::null_mut(),
                (&mut second as *mut z_owned_closure_hello_t).cast::<z_moved_closure_hello_t>(),
                std::ptr::null(),
            )
        };
        assert_eq!(rc, Z_EINVAL, "no config");
        assert_eq!(dropped.load(SeqCst), 2);
    }

    /// A scout with no interface to ask by runs for its whole budget of the host's clock and no
    /// longer, and then answers `Z_OK` and drops its closure once, as zenoh-c's `z_scout` sleeps
    /// its timeout whatever it finds. The clock is the model's: with no socket to read, the scout
    /// only rests, which is what moves it. Turned red by a scout that ran another budget than its
    /// options state, failed, or did not drop its closure.
    #[cfg(feature = "os-host")]
    #[test]
    fn a_scout_on_the_cooperative_engine_runs_its_budget_and_drops_its_closure_once() {
        wz_host_sync::model::simulate(scouts_a_budget_by_no_interface);
    }

    #[cfg(feature = "os-host")]
    fn scouts_a_budget_by_no_interface() {
        use crate::abi::{z_moved_config_t, z_owned_config_t};
        use crate::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
        use std::sync::atomic::AtomicUsize;
        use std::sync::atomic::Ordering::SeqCst;

        let dropped = AtomicUsize::new(0);
        // SAFETY: a zeroed owned closure is the gravestone `z_closure_hello` overwrites.
        let mut closure: z_owned_closure_hello_t = unsafe { std::mem::zeroed() };
        let context = &dropped as *const AtomicUsize as *mut c_void;
        // SAFETY: a writable slot; the context is the test's counter.
        unsafe { z_closure_hello(&mut closure, None, Some(count_drop), context) };
        // SAFETY: a zeroed owned config is the gravestone this ABI defines.
        let mut cfg: z_owned_config_t = unsafe { std::mem::zeroed() };
        // SAFETY: a writable owned slot.
        assert_eq!(unsafe { z_config_default(&mut cfg) }, Z_OK);
        let key = std::ffi::CString::new("scouting/multicast/interface").unwrap();
        let nowhere = std::ffi::CString::new("\"no-such-interface\"").unwrap();
        // SAFETY: a live config and two NUL-terminated strings.
        let rc = unsafe {
            zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), nowhere.as_ptr())
        };
        assert_eq!(rc, Z_OK);
        let options = z_scout_options_t {
            timeout_ms: 150,
            what: 3,
        };
        let started = wz_host_sync::model::now_ns();
        // SAFETY: a live config and closure, and options that outlive the call.
        let rc = unsafe {
            z_scout(
                (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
                (&mut closure as *mut z_owned_closure_hello_t).cast::<z_moved_closure_hello_t>(),
                &options,
            )
        };
        let took = wz_host_sync::model::now_ns() - started;
        assert_eq!(rc, Z_OK);
        assert_eq!(dropped.load(SeqCst), 1);
        assert_eq!(took, 150_000_000);
    }

    /// The plan is the group, the interface and the hop limit the config states, upstream's
    /// default group where it names none, and none (which `z_scout` refuses with `Z_EINVAL`) for
    /// a zenoh-pico locator or a group with no port. The config is built through the C doors
    /// where they take the text; the two they refuse (`ConfigState::refuses`) are held in a
    /// state directly, which the plan refuses all the same.
    #[test]
    fn a_scout_plans_on_the_group_interface_and_hop_limit_its_config_states() {
        use std::net::IpAddr;

        let group_of = |address: Option<&str>| {
            let quoted = address.map(|address| format!("\"{address}\""));
            let entries: Vec<(&str, &str)> = quoted
                .iter()
                .map(|value| ("scouting/multicast/address", value.as_str()))
                .collect();
            with_config(&entries, |cfg| {
                scout_plan(cfg, 3).map(|(plan, _)| (plan.group, plan.port))
            })
        };
        let ip = |text: &str| text.parse::<IpAddr>().expect("an address");
        assert_eq!(
            group_of(None),
            Some((ip("224.0.0.224"), 7446)),
            "upstream's default"
        );
        assert_eq!(
            group_of(Some("224.0.0.231:7493")),
            Some((ip("224.0.0.231"), 7493))
        );
        assert_eq!(
            group_of(Some("[ff05::231]:7493")),
            Some((ip("ff05::231"), 7493))
        );
        let held = |text: &str| {
            let mut state = crate::config::ConfigState::default();
            state.insert_value(
                "scouting/multicast/address",
                wz_session_core::json5::Json5Value::String(String::from(text)),
            );
            scout_plan(&state, 3).map(|(plan, _)| (plan.group, plan.port))
        };
        assert_eq!(held("udp/224.0.0.231:7493"), None, "a zenoh-pico locator");
        assert_eq!(held("224.0.0.231"), None, "a group with no port");
        assert_eq!(
            held("224.0.0.231:7493"),
            Some((ip("224.0.0.231"), 7493)),
            "CONTROL: a state holding a socket address plans on it"
        );

        let (plan, _) = with_config(
            &[
                ("scouting/multicast/interface", "\"lo\""),
                ("scouting/multicast/ttl", "3"),
            ],
            |cfg| scout_plan(cfg, 1),
        )
        .expect("a config that states an interface and a hop limit plans");
        assert_eq!(plan.interface.as_deref(), Some("lo"));
        assert_eq!(plan.ttl, Some(3));
        let (plan, _) = with_config(&[], |cfg| scout_plan(cfg, 1)).expect("a default config");
        assert_eq!(plan.interface, None, "upstream's `auto`");
        assert_eq!(plan.ttl, None);
    }

    /// The whatami map is an INDEXED BITMASK: 3 is "router|peer", not a third
    /// role. A table indexed by role ordinal would print "client" here, and a
    /// test that only checked ROUTER and PEER could not tell the difference.
    #[test]
    fn whatami_renders_the_bitmask_combinations() {
        let render = |w: c_int| -> Option<String> {
            let mut out = z_view_string_t::null_value();
            // SAFETY: `out` is a live local.
            let rc = unsafe { z_whatami_to_view_string(w, &mut out) };
            if rc != Z_OK {
                return None;
            }
            // SAFETY: `out` now views a `'static` string.
            Some(unsafe {
                String::from_utf8_lossy(std::slice::from_raw_parts(out.ptr, out.len)).into_owned()
            })
        };
        assert_eq!(render(1).as_deref(), Some("router"));
        assert_eq!(render(2).as_deref(), Some("peer"));
        assert_eq!(render(3).as_deref(), Some("router|peer"));
        assert_eq!(render(4).as_deref(), Some("client"));
        assert_eq!(render(7).as_deref(), Some("router|peer|client"));
        assert_eq!(
            render(0),
            None,
            "0 is not a role and must not render as one"
        );
        assert_eq!(render(8), None);
    }

    /// The defaults are upstream's: a one-second budget scouting for
    /// ROUTER|PEER.
    #[test]
    fn the_scout_options_default_is_one_second_router_peer() {
        let mut opts = z_scout_options_t {
            timeout_ms: 0,
            what: 0,
        };
        // SAFETY: `opts` is a live local.
        unsafe { z_scout_options_default(&mut opts) };
        assert_eq!(opts.timeout_ms, 1000);
        assert_eq!(opts.what, 3);
    }

    /// Every accessor answers a NULL hello without dereferencing it.
    #[test]
    fn the_hello_accessors_answer_null_without_dereferencing_it() {
        // SAFETY: passing NULL is exactly what these guards exist for.
        unsafe {
            assert_eq!(z_hello_whatami(std::ptr::null()), Z_WHATAMI_PEER);
            let mut arr = z_owned_string_array_t::from_handle(core::ptr::without_provenance_mut::<
                core::ffi::c_void,
            >(1));
            z_hello_locators(std::ptr::null(), &mut arr);
            assert_eq!(z_string_array_len(z_string_array_loan(&arr)), 0);
            let mut moved = z_moved_string_array_t { _this: arr };
            z_string_array_drop(&mut moved);
            assert!(!z_internal_hello_check(std::ptr::null()));
            z_hello_drop(std::ptr::null_mut());
            assert_eq!(z_string_array_len(std::ptr::null()), 0);
            assert!(z_string_array_get(std::ptr::null(), 0).is_null());
        }
    }

    /// A hello's doors read the Hello the scout decoded in zenoh-c's forms: its zid padded to
    /// sixteen bytes, its role as the API's bit, every locator in wire order; and a clone reads
    /// the same. Turned red by a door that reads another field of the Hello, or a clone that
    /// drops one.
    #[test]
    fn a_hellos_doors_read_the_decoded_hello_and_its_clone_reads_the_same() {
        use crate::abi::z_moved_hello_t;
        use crate::string::{z_string_data, z_string_len};
        use wz_codecs::whatami::WhatAmI;
        use wz_session_core::session_zid::SessionZid;

        let decoded = ScoutedHello {
            version: 9,
            whatami: WhatAmI::Router,
            zid: SessionZid::new(&[0x5A, 0x01, 0x02]).expect("a zid a node can have"),
            locators: vec!["tcp/10.0.0.1:7447".into(), "udp/10.0.0.1:7447".into()],
        };
        let mut state = Box::new(HelloState::new(decoded));
        state.bind();
        let loaned = &*state as *const HelloState as *const z_loaned_hello_t;
        let read = |hello: *const z_loaned_hello_t| {
            // SAFETY: a live hello this test holds, and an owned array it drops.
            unsafe {
                let mut arr = z_owned_string_array_t::null_value();
                z_hello_locators(hello, &mut arr);
                let array = z_string_array_loan(&arr);
                let locators: Vec<String> = (0..z_string_array_len(array))
                    .map(|k| {
                        let s = z_string_array_get(array, k);
                        let bytes = std::slice::from_raw_parts(
                            z_string_data(s).cast::<u8>(),
                            z_string_len(s),
                        );
                        String::from_utf8(bytes.to_vec()).expect("a locator is text")
                    })
                    .collect();
                let mut moved = z_moved_string_array_t { _this: arr };
                z_string_array_drop(&mut moved);
                (z_hello_zid(hello).id, z_hello_whatami(hello), locators)
            }
        };
        let mut zid = [0u8; 16];
        zid[..3].copy_from_slice(&[0x5A, 0x01, 0x02]);
        let expected = (
            zid,
            Z_WHATAMI_ROUTER,
            vec![
                String::from("tcp/10.0.0.1:7447"),
                String::from("udp/10.0.0.1:7447"),
            ],
        );
        assert_eq!(read(loaned), expected, "the hello reads the decoded Hello");
        let mut copy = z_owned_hello_t::null_value();
        // SAFETY: a writable owned slot and a live hello.
        unsafe { z_hello_clone(&mut copy, loaned) };
        // SAFETY: the owned clone is live.
        let cloned = unsafe { z_hello_loan(&copy) };
        assert_eq!(read(cloned), expected, "its clone reads the same");
        let mut moved = z_moved_hello_t { _this: copy };
        // SAFETY: the owned clone is live and dropped once.
        unsafe { z_hello_drop(&mut moved) };
    }

    /// A scout of this ABI asks on the family wildcard with no interface to ask on, as zenoh-c's
    /// `z_scout`, where the build's domain holds `scout-wildcard-ask` on and its environment
    /// states nothing: it opens at zenoh-c's own value, not the declared default, which is
    /// zenoh-pico's. A build without the capability holds only off. Turned red by a scout resolved
    /// over the declared default rather than the ABI's original (`crate::session::STANDS_IN_FOR`).
    #[test]
    fn a_scout_asks_on_the_wildcard_as_zenoh_cs_where_the_build_holds_it() {
        use wz_session_core::policy::ScoutWildcardAsk;
        let (_, policy) =
            with_config(&[], |cfg| scout_plan(cfg, 3)).expect("a default config plans");
        let holds_on = SessionPolicy::defaults()
            .select_scout_wildcard_ask(ScoutWildcardAsk::On)
            .is_ok();
        #[cfg(not(feature = "scout-wildcard-ask"))]
        assert!(!holds_on, "a build without the capability holds only off");
        if !ScoutWildcardAsk::STATED {
            assert_eq!(policy.scout_wildcard_ask(), holds_on);
        }
    }
}
