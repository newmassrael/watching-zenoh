// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Matching listeners — "does anyone subscribe to what I publish?"
//!
//! ## The verdict is AGGREGATED across faces, and it has to be
//!
//! wz holds N sessions where zenoh-c holds one, so a per-face pass-through would
//! print "no more matching subscribers" the moment ONE peer went away while
//! another was still subscribed — the opposite of the truth. The aggregation (an
//! OR across faces, delivered once when the session-level verdict FLIPS) lives in
//! the session's engine, behind the port's matching listener, and is shared
//! with the zenoh-pico ABI. This module is the zenoh-c spelling.
//!
//! ## BOTH forms are exported since R311y564
//!
//! `z_pub.c` calls `z_publisher_declare_background_matching_listener`, whose
//! listener "will be automatically dropped when the publisher is dropped", and
//! that was the only form here while the crate's scope rule was an upstream
//! PROGRAM. The census question is a different one — `libzenohc.so` DEFINES the
//! owned family, so a C program naming it did not link — so
//! [`z_publisher_declare_matching_listener`] and the querier twin now ship with
//! an owned [`z_owned_matching_listener_t`], its undeclare, and the two polls
//! ([`z_publisher_get_matching_status`] / [`z_querier_get_matching_status`]).
//!
//! A background listener goes with the write filter it is declared on, the publisher's own or the one
//! the publisher keeps for its matching (`MatchingFilter`), and an owned one with its handle: each
//! handle retracts by the one holder of a declaration (`crate::declared::Declared`).

use std::ffi::c_void;
use std::sync::Arc;

use wz_capi_port::MatchId;
use wz_host_sync::OnceLock;

use crate::abi::{z_closure_drop_callback_t, z_loaned_publisher_t};
use crate::declared::{Declared, Row};
use crate::ffi::{guard_val, guarded, CClosure as FfiClosure};
use crate::result::{ZResult, Z_EGENERIC, Z_ENULL, Z_OK};
use crate::session::Engine;

/// zenoh-c `z_matching_status_t` (`zenoh_commons.h:511-516`) — one `bool`.
///
/// Passed to the C callback BY POINTER, so its single field's offset is the whole
/// layout contract.
#[repr(C)]
pub struct z_matching_status_t {
    /// `true` while at least one matching entity exists.
    pub matching: bool,
}

const _: () = {
    assert!(std::mem::size_of::<z_matching_status_t>() == 1);
};

/// zenoh-c `z_closure_matching_status_callback_t`.
pub type z_closure_matching_status_callback_t =
    Option<unsafe extern "C" fn(*const z_matching_status_t, *mut c_void)>;

/// Owned matching-status closure (zenoh-c `z_owned_closure_matching_status_t`,
/// `zenoh_commons.h:523-527`).
///
/// TRANSPARENT — written directly by the C `z_closure` macro, so the field ORDER
/// is part of the ABI and not merely the size.
#[repr(C)]
pub struct z_owned_closure_matching_status_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_matching_status_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Loaned matching-status closure (zenoh-c
/// `z_loaned_closure_matching_status_t`, `zenoh_commons.h:532-536`).
///
/// Upstream declares it as three bare `size_t`s, which is the same 24-byte
/// footprint as the owned form — so [`z_closure_matching_status_loan`] is a
/// pointer cast and the fields are written out here rather than as a blob, for
/// the same reason the owned one is.
///
/// R311y568 — the type and its four functions were missing entirely, so a C
/// program that CALLED a matching-status closure (rather than only handing one
/// to `z_publisher_declare_matching_listener`) failed to link.
#[repr(C)]
pub struct z_loaned_closure_matching_status_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_matching_status_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Moved matching-status closure.
#[repr(C)]
pub struct z_moved_closure_matching_status_t {
    pub(crate) _this: z_owned_closure_matching_status_t,
}

crate::abi::owned_type!(
    closure z_owned_closure_matching_status_t,
    z_moved_closure_matching_status_t,
    z_closure_matching_status_callback_t
);

impl z_owned_closure_matching_status_t {
    /// The gravestone: no context, no callbacks.
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            context: std::ptr::null_mut(),
            call: None,
            drop: None,
        }
    }
}

const _: () = {
    assert!(std::mem::size_of::<z_owned_closure_matching_status_t>() == 24);
    assert!(std::mem::align_of::<z_owned_closure_matching_status_t>() == 8);
    assert!(std::mem::size_of::<z_moved_closure_matching_status_t>() == 24);
    // The loan is a CAST, so the two footprints must agree exactly — asserted
    // rather than assumed, because the owned form's fields are typed while
    // upstream's loaned one is three bare words.
    assert!(std::mem::size_of::<z_loaned_closure_matching_status_t>() == 24);
    assert!(std::mem::align_of::<z_loaned_closure_matching_status_t>() == 8);
};

// --- R311y568: the closure's own four entry points --------------------------

/// Borrow a matching-status closure (zenoh-c `z_closure_matching_status_loan`).
///
/// A pointer CAST — see [`z_loaned_closure_matching_status_t`].
///
/// # Safety
/// `closure` must be null or a valid owned matching-status closure.
#[no_mangle]
pub unsafe extern "C" fn z_closure_matching_status_loan(
    closure: *const z_owned_closure_matching_status_t,
) -> *const z_loaned_closure_matching_status_t {
    closure as *const z_loaned_closure_matching_status_t
}

/// Invoke a matching-status closure (zenoh-c `z_closure_matching_status_call`).
///
/// Calling an uninitialised closure is a NO-OP, which is upstream's documented
/// behaviour for every closure family.
///
/// # Safety
/// `closure` must be null or a valid loaned closure; `matching_status` must be
/// null or a valid status struct.
#[no_mangle]
pub unsafe extern "C" fn z_closure_matching_status_call(
    closure: *const z_loaned_closure_matching_status_t,
    matching_status: *const z_matching_status_t,
) {
    guard_val((), || {
        if closure.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        let (call, context) = unsafe { ((*closure).call, (*closure).context) };
        let Some(call) = call else {
            return;
        };
        // SAFETY: the caller's function pointer; an unwind back across
        // `extern "C"` is UB, so it is caught.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            call(matching_status, context);
        }));
    });
}

/// `true` iff the owned closure holds a callback (zenoh-c
/// `z_internal_closure_matching_status_check`).
///
/// # Safety
/// `this_` must be null or a valid owned matching-status closure.
#[no_mangle]
pub unsafe extern "C" fn z_internal_closure_matching_status_check(
    this_: *const z_owned_closure_matching_status_t,
) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        unsafe { crate::abi::check_owned(this_) }
    })
}

/// Zero an owned matching-status closure (zenoh-c
/// `z_internal_closure_matching_status_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned closure.
#[no_mangle]
pub unsafe extern "C" fn z_internal_closure_matching_status_null(
    this_: *mut z_owned_closure_matching_status_t,
) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_closure_matching_status_t::null_value() };
    }
}

/// The Rust-side wrapper a matching listener's callback holds.
pub(crate) type CMatchClosure = FfiClosure<z_closure_matching_status_callback_t>;

// The aggregated verdict is delivered from the drive task while the registry holds the aggregate
// mutex across the C call, so `call` is never re-entered on one context, and `drop` runs through
// the single owner the registry keeps.

/// The write filter the background matching listeners of one entity are declared on where the
/// entity's own does not answer its matching ([`MatchSubject::answering_filter`]): one for all of
/// them, declared with the first and undeclared with the entity, which ends them. The engine keeps
/// the listeners, every one the entity was given, as zenoh's entity keeps the set of its own
/// (`zenoh/src/api/publisher.rs` @ `pub(crate) matching_listeners: Arc<Mutex<HashSet<Id>>>,`).
pub(crate) struct MatchingFilter(OnceLock<Declared<FilterRow>>);

/// A write filter, by its id on the engine.
#[derive(Clone, Copy)]
struct FilterRow(wz_capi_port::FilterId);

impl Row for FilterRow {
    fn retract(self, engine: &Engine) {
        wz_capi_port::SessionApi::undeclare_write_filter(engine, self.0);
    }
}

/// What a matching listener is declared on, and so what retracts it: the listener's id on the
/// engine of its session, the registry's or a node's.
type MatchTarget = Declared<MatchRow>;

/// What names a matching listener on its engine: its id, for one declared on a key, or its row,
/// for one declared on an entity's write filter, which the engine retracts as an entity's.
#[derive(Clone, Copy)]
enum MatchRow {
    Key(MatchId),
    #[cfg(feature = "os-host")]
    Filter(wz_capi_port::EntityRow),
}

impl Row for MatchRow {
    fn retract(self, engine: &Engine) {
        match self {
            MatchRow::Key(id) => {
                wz_capi_port::SessionApi::undeclare_matching_listener(engine, id);
            }
            #[cfg(feature = "os-host")]
            MatchRow::Filter(row) => row.retract(engine),
        }
    }
}

/// What an entity's matching is asked of: the engine of its session, what the entity counts, on
/// which key, and whose declarations, which is where the entity sends or asks.
pub(crate) struct MatchSubject<'a> {
    pub(crate) engine: crate::session::EngineHold,
    pub(crate) plane: wz_capi_port::FilterPlane,
    pub(crate) key: &'a str,
    pub(crate) locality: wz_session_core::locality::Locality,
    /// The write filter the entity asks the peers by, which counts what it matches on the
    /// cooperative engine as zenoh-pico's listener is a callback of its entity's filter; `None`
    /// for one that asks nobody, which the engine is asked of by its key.
    #[cfg(feature = "os-host")]
    pub(crate) filter: Option<wz_capi_port::FilterId>,
}

impl MatchSubject<'_> {
    /// A listener told whether anything the subject counts matches, now and each time that
    /// changes, counting by where the entity sends or asks as zenoh's listener does
    /// (`zenoh/src/api/session.rs` @ `fn declare_matches_listener_inner`).
    fn listen(
        self,
        sink: Arc<dyn Fn(bool) + Send + Sync>,
    ) -> Result<MatchTarget, wz_capi_port::Refusal> {
        #[cfg(feature = "os-host")]
        if let Some(filter) = self.answering_filter() {
            let row = self
                .engine
                .declare_filter_matching_listener(filter, shared_sink(sink))?;
            return Ok(Declared {
                engine: self.engine,
                row: MatchRow::Filter(row),
            });
        }
        let id = self.engine.declare_matching_listener_in(
            self.plane,
            self.key,
            shared_sink(sink),
            self.locality,
        )?;
        Ok(Declared {
            engine: self.engine,
            row: MatchRow::Key(id),
        })
    }

    /// The write filter that answers the subject's matching as zenoh's status reads it: the
    /// entity's own for one that sends to the peers alone, whose status is what they declare
    /// (`zenoh/src/api/session.rs` @ `fn matching_status_remote(`), as its filter counts. One
    /// that sends to its own session too is matched by that session's entities whatever their
    /// origin (same file, `fn matching_status_local(`), which a filter, counting what a write
    /// delivers, leaves out where it hears the peers alone: the engine is asked by key and
    /// locality instead. So is a querier's where the session counts a peer's queryable only when
    /// it includes the querier's key (`querier-matching-includes`), since a filter counts every
    /// queryable whose key meets it.
    #[cfg(feature = "os-host")]
    fn answering_filter(&self) -> Option<wz_capi_port::FilterId> {
        let counts_as_filter = match self.plane {
            wz_capi_port::FilterPlane::Subscribers => true,
            wz_capi_port::FilterPlane::Queryables { .. } => {
                !self.engine.counts_querier_matches_by_inclusion()
            }
        };
        self.filter
            .filter(|_| counts_as_filter && !self.locality.allows_local())
    }

    /// Whether anything the subject counts matches now, read fresh.
    fn status(&self) -> bool {
        // The filter is active while nothing it counts is declared, and holds the writes back
        // (zenoh-pico's `_z_write_filter_active`).
        #[cfg(feature = "os-host")]
        if let Some(filter) = self.answering_filter() {
            return !self.engine.write_filter_active(filter);
        }
        self.engine
            .matching_status(self.plane, self.key, self.locality)
            .unwrap_or(false)
    }
}

impl MatchingFilter {
    /// That of an entity just declared, which has none.
    pub(crate) const fn new() -> Self {
        Self(OnceLock::new())
    }

    /// Declare a listener of `subject`, the entity this is kept by, which goes with the entity.
    /// `Z_EGENERIC` where the engine refuses it.
    pub(crate) fn listen(
        &self,
        subject: MatchSubject<'_>,
        sink: Arc<dyn Fn(bool) + Send + Sync>,
    ) -> ZResult {
        let listener = self.of(&subject).and_then(|filter| {
            subject
                .engine
                .declare_filter_matching_listener(filter, shared_sink(sink))
        });
        match listener {
            Ok(_) => Z_OK,
            Err(_) => Z_EGENERIC,
        }
    }

    /// The filter a listener of `subject` is declared on.
    fn of(
        &self,
        subject: &MatchSubject<'_>,
    ) -> Result<wz_capi_port::FilterId, wz_capi_port::Refusal> {
        #[cfg(feature = "os-host")]
        if let Some(filter) = subject.answering_filter() {
            return Ok(filter);
        }
        if let Some(kept) = self.0.get() {
            return Ok(kept.row.0);
        }
        let row = FilterRow(subject.engine.declare_matching_filter(
            subject.plane,
            subject.key,
            subject.locality,
        )?);
        // The C side declares through a shared loan, from any thread: one that comes second takes
        // its own filter, which no listener is on yet, back.
        let _ = self.0.set(Declared {
            engine: subject.engine.clone(),
            row,
        });
        self.0
            .get()
            .map(|kept| kept.row.0)
            .ok_or(wz_capi_port::Refusal::Closed)
    }
}

/// Construct a matching-status closure from its parts (zenoh-c
/// `z_closure_matching_status`).
///
/// Argument ORDER is `(this_, call, drop, context)`, not the struct's field
/// order — the same trap the sample and zid closures carry.
///
/// # Safety
/// `this_` must be valid and writable; `call` / `drop` must be null or valid C
/// function pointers; `context` is opaque to wz.
#[no_mangle]
pub unsafe extern "C" fn z_closure_matching_status(
    this_: *mut z_owned_closure_matching_status_t,
    call: z_closure_matching_status_callback_t,
    drop: z_closure_drop_callback_t,
    context: *mut c_void,
) {
    guard_val((), || {
        if this_.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        unsafe {
            *this_ = z_owned_closure_matching_status_t {
                context,
                call,
                drop,
            }
        };
    });
}

/// Drop a matching-status closure that was never declared (zenoh-c
/// `z_closure_matching_status_drop`).
///
/// # Safety
/// `closure_` must be null or a valid moved closure.
#[no_mangle]
pub unsafe extern "C" fn z_closure_matching_status_drop(
    closure_: *mut z_moved_closure_matching_status_t,
) {
    crate::abi::owned_row!(
        drop z_owned_closure_matching_status_t,
        z_moved_closure_matching_status_t,
        z_internal_closure_matching_status_null,
        z_internal_closure_matching_status_check,
        z_closure_matching_status_drop,
    );
    let _ = guarded(|| {
        // SAFETY: the caller's contract.
        unsafe { crate::abi::retire(closure_, |v| crate::abi::release_closure(v.context, v.drop)) };
        Z_OK
    });
}

/// Declare a background matching listener on a publisher (zenoh-c
/// `z_publisher_declare_background_matching_listener`). Consumes the moved
/// closure on every path.
///
/// # Safety
/// `publisher` must be null or a valid loaned publisher; `callback` must be a
/// valid moved closure.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_declare_background_matching_listener(
    publisher: *const z_loaned_publisher_t,
    callback: *mut z_moved_closure_matching_status_t,
) -> ZResult {
    guarded(|| {
        // Consume the moved closure FIRST (consume-on-all-paths).
        // SAFETY: the caller's contract.
        let Some(cclosure) = (unsafe { CMatchClosure::take(callback) }) else {
            return Z_ENULL;
        };
        // SAFETY: the caller's contract.
        let Some(held) = (unsafe { crate::publisher::publisher_handle(publisher) }) else {
            return Z_ENULL;
        };
        let Some(subject) = held.match_subject() else {
            return Z_EGENERIC;
        };
        held.matching.listen(subject, matching_sink(cclosure))
    })
}

// --- R311y564: the OWNED matching-listener family ---------------------------

/// Owned matching listener (zenoh-c `z_owned_matching_listener_t`) — 24 bytes
/// at align 8, MEASURED by a C probe against the installed header.
#[repr(C)]
pub struct z_owned_matching_listener_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [u8; 16],
}

/// Moved matching listener.
#[repr(C)]
pub struct z_moved_matching_listener_t {
    pub(crate) _this: z_owned_matching_listener_t,
}

crate::abi::owned_type!(handle z_owned_matching_listener_t, z_moved_matching_listener_t);

impl z_owned_matching_listener_t {
    /// The gravestone value.
    #[inline]
    fn null_value() -> Self {
        Self {
            handle: std::ptr::null_mut(),
            _pad: [0u8; 16],
        }
    }
}

const _: () = {
    assert!(std::mem::size_of::<z_owned_matching_listener_t>() == 24);
    assert!(std::mem::align_of::<z_owned_matching_listener_t>() == 8);
    assert!(std::mem::size_of::<z_moved_matching_listener_t>() == 24);
};

/// The `MatchingSink` that forwards an aggregated verdict to a C closure.
pub(crate) fn matching_sink(closure: CMatchClosure) -> Arc<dyn Fn(bool) + Send + Sync> {
    Arc::new(move |matching: bool| {
        let Some(call) = closure.callback() else {
            return;
        };
        let status = z_matching_status_t { matching };
        let ctx = closure.context();
        // SAFETY: `call` is the C callback and `status` outlives it. An unwind
        // out of the callback across `extern "C"` is UB, so it is caught.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            call(&status, ctx);
        }));
    })
}

/// The verdict callback as the port takes it: shared, as every face's watch of a registry calls it.
fn shared_sink(sink: Arc<dyn Fn(bool) + Send + Sync>) -> wz_capi_port::MatchingSink {
    wz_capi_port::MatchingSink::Shared(sink)
}

/// Install a declared listener into the caller's owned slot.
///
/// # Safety
/// `out` must be valid and writable.
unsafe fn install_listener(out: *mut z_owned_matching_listener_t, target: MatchTarget) {
    let boxed = Box::into_raw(Box::new(target)) as *mut c_void;
    // SAFETY: the caller's contract.
    unsafe {
        *out = z_owned_matching_listener_t {
            handle: boxed,
            _pad: [0u8; 16],
        }
    };
}

/// Declare an OWNED matching listener on a publisher (zenoh-c
/// `z_publisher_declare_matching_listener`). Consumes the moved closure on
/// every path.
///
/// # Safety
/// `publisher` must be null or a valid loaned publisher; `matching_listener`
/// must be valid and writable; `callback` must be a valid moved closure.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_declare_matching_listener(
    publisher: *const z_loaned_publisher_t,
    matching_listener: *mut z_owned_matching_listener_t,
    callback: *mut z_moved_closure_matching_status_t,
) -> ZResult {
    guarded(|| {
        // Consume the moved closure FIRST (consume-on-all-paths).
        // SAFETY: the caller's contract.
        let taken = unsafe { CMatchClosure::take(callback) };
        let (Some(closure), false) = (taken, matching_listener.is_null()) else {
            return Z_ENULL;
        };
        // SAFETY: the caller's contract.
        unsafe { *matching_listener = z_owned_matching_listener_t::null_value() };
        // SAFETY: as above.
        let Some(held) = (unsafe { crate::publisher::publisher_handle(publisher) }) else {
            return Z_ENULL;
        };
        let Some(Ok(target)) = held
            .match_subject()
            .map(|subject| subject.listen(matching_sink(closure)))
        else {
            return Z_EGENERIC;
        };
        // SAFETY: the slot was gravestoned above.
        unsafe { install_listener(matching_listener, target) };
        Z_OK
    })
}

// --- R311y568: the ADVANCED publisher's matching trio ------------------------
//
// The same three entry points the base publisher has, on a handle whose state is
// `crate::advanced`'s. They route through the SAME
// `SharedSession::declare_matching_listener` / `has_matching` the base plane
// uses, keyed by the advanced publisher's own declared keyexpr — so the two
// planes cannot report different verdicts for the same keyexpr.
//
// UNSTABLE-gated, and the gate is FORCED rather than chosen: upstream declares
// the whole `ze_advanced_*` plane under `#if defined(Z_FEATURE_UNSTABLE_API)`,
// so `crate::advanced` is not compiled on the other arm and these three name a
// type that does not exist there. That is the y536 rule read forwards — a
// helper's cfg is the OR of every arm that calls it — and Layer C1cc caught this
// one on its first run, because it clippies the arm the local build was not.

/// Declare an OWNED matching listener on an ADVANCED publisher (zenoh-c
/// `ze_advanced_publisher_declare_matching_listener`).
///
/// # Safety
/// `publisher` must be null or a valid loaned advanced publisher;
/// `matching_listener` must be valid and writable; `callback` must be a valid
/// moved closure, which is consumed on every path.
#[cfg(all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api")))]
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_declare_matching_listener(
    publisher: *const crate::advanced::ze_loaned_advanced_publisher_t,
    matching_listener: *mut z_owned_matching_listener_t,
    callback: *mut z_moved_closure_matching_status_t,
) -> ZResult {
    guarded(|| {
        // Consume the moved closure FIRST (consume-on-all-paths).
        // SAFETY: the caller's contract.
        let taken = unsafe { CMatchClosure::take(callback) };
        let (Some(closure), false) = (taken, matching_listener.is_null()) else {
            return Z_ENULL;
        };
        // SAFETY: the caller's contract.
        unsafe { *matching_listener = z_owned_matching_listener_t::null_value() };
        // SAFETY: as above.
        let Some(host) = (unsafe { crate::advanced::adv_pub_match_host(publisher) }) else {
            return Z_ENULL;
        };
        let Ok(target) = host.subject().listen(matching_sink(closure)) else {
            return Z_EGENERIC;
        };
        // SAFETY: the slot was gravestoned above.
        unsafe { install_listener(matching_listener, target) };
        Z_OK
    })
}

/// Declare a BACKGROUND matching listener on an ADVANCED publisher (zenoh-c
/// `ze_advanced_publisher_declare_background_matching_listener`).
///
/// The publisher keeps it, as a plain one keeps its own, and retires it as it goes; nothing can
/// undeclare it sooner.
///
/// # Safety
/// `publisher` must be null or a valid loaned advanced publisher; `callback` must
/// be a valid moved closure, which is consumed on every path.
#[cfg(all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api")))]
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_declare_background_matching_listener(
    publisher: *const crate::advanced::ze_loaned_advanced_publisher_t,
    callback: *mut z_moved_closure_matching_status_t,
) -> ZResult {
    guarded(|| {
        // Consume the moved closure FIRST (consume-on-all-paths).
        // SAFETY: the caller's contract.
        let taken = unsafe { CMatchClosure::take(callback) };
        // SAFETY: as above.
        let held = unsafe { crate::advanced::adv_pub_matching(publisher) };
        let (Some(closure), Some((host, matching))) = (taken, held) else {
            return Z_ENULL;
        };
        matching.listen(host.subject(), matching_sink(closure))
    })
}

/// Poll an ADVANCED publisher's matching status (zenoh-c
/// `ze_advanced_publisher_get_matching_status`).
///
/// # Safety
/// `this_` must be null or a valid loaned advanced publisher; `matching_status`
/// must be valid and writable.
#[cfg(all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api")))]
#[no_mangle]
pub unsafe extern "C" fn ze_advanced_publisher_get_matching_status(
    this_: *const crate::advanced::ze_loaned_advanced_publisher_t,
    matching_status: *mut z_matching_status_t,
) -> ZResult {
    guarded(|| {
        if matching_status.is_null() {
            return Z_ENULL;
        }
        // Written before any fallible work, so a caller that ignores the code
        // reads `false` rather than a stale value.
        // SAFETY: the caller's contract.
        unsafe { (*matching_status).matching = false };
        // SAFETY: as above.
        let Some(host) = (unsafe { crate::advanced::adv_pub_match_host(this_) }) else {
            return Z_ENULL;
        };
        let matching = host.subject().status();
        // SAFETY: as above.
        unsafe { (*matching_status).matching = matching };
        Z_OK
    })
}

/// Declare an OWNED matching listener on a querier (zenoh-c
/// `z_querier_declare_matching_listener`).
///
/// The querier's verdict is about QUERYABLES, not subscribers — a different
/// scope over the same aggregation, which is why it routes through
/// `declare_matching_listener_queryable` rather than the publisher's path.
///
/// # Safety
/// `querier` must be null or a valid loaned querier; `matching_listener` must
/// be valid and writable; `callback` must be a valid moved closure.
#[cfg(feature = "query")]
#[no_mangle]
pub unsafe extern "C" fn z_querier_declare_matching_listener(
    querier: *const crate::abi::z_loaned_querier_t,
    matching_listener: *mut z_owned_matching_listener_t,
    callback: *mut z_moved_closure_matching_status_t,
) -> ZResult {
    guarded(|| {
        // Consume the moved closure FIRST (consume-on-all-paths).
        // SAFETY: the caller's contract.
        let taken = unsafe { CMatchClosure::take(callback) };
        let (Some(closure), false) = (taken, matching_listener.is_null()) else {
            return Z_ENULL;
        };
        // SAFETY: the caller's contract.
        unsafe { *matching_listener = z_owned_matching_listener_t::null_value() };
        // SAFETY: as above.
        let Some(held) = (unsafe { crate::querier::querier_handle(querier) }) else {
            return Z_ENULL;
        };
        let Ok(target) = held.match_subject().listen(matching_sink(closure)) else {
            return Z_EGENERIC;
        };
        // SAFETY: the slot was gravestoned above.
        unsafe { install_listener(matching_listener, target) };
        Z_OK
    })
}

/// Poll a publisher's matching verdict (zenoh-c
/// `z_publisher_get_matching_status`).
///
/// Computed FRESH across faces rather than read off a listener's cached state,
/// so it answers correctly for a publisher that never declared one.
///
/// # Safety
/// `this_` must be null or a valid loaned publisher; `matching_status` must be
/// valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_get_matching_status(
    this_: *const z_loaned_publisher_t,
    matching_status: *mut z_matching_status_t,
) -> ZResult {
    guarded(|| {
        if matching_status.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract — written before any fallible work so a
        // caller that ignores the code reads `false` rather than a stale value.
        unsafe { (*matching_status).matching = false };
        // SAFETY: as above.
        let Some(held) = (unsafe { crate::publisher::publisher_handle(this_) }) else {
            return Z_ENULL;
        };
        // Counted where the publisher sends, as zenoh's publisher asks its session
        // (`zenoh/src/api/publisher.rs` @ `fn matching_status`): a publisher to the peers alone
        // is not matched by a subscriber of its own session. A publisher of a closed session is
        // matched by nothing.
        let matching = held.match_subject().is_some_and(|subject| subject.status());
        // SAFETY: as above.
        unsafe { (*matching_status).matching = matching };
        Z_OK
    })
}

/// Poll a querier's matching verdict (zenoh-c `z_querier_get_matching_status`).
///
/// # Safety
/// `this_` must be null or a valid loaned querier; `matching_status` must be
/// valid and writable.
#[cfg(feature = "query")]
#[no_mangle]
pub unsafe extern "C" fn z_querier_get_matching_status(
    this_: *const crate::abi::z_loaned_querier_t,
    matching_status: *mut z_matching_status_t,
) -> ZResult {
    guarded(|| {
        if matching_status.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { (*matching_status).matching = false };
        // SAFETY: as above.
        let Some(held) = (unsafe { crate::querier::querier_handle(this_) }) else {
            return Z_ENULL;
        };
        // Counted where the querier asks, as zenoh's querier asks its session
        // (`zenoh/src/api/querier.rs` @ `fn matching_status`).
        let matching = held.match_subject().status();
        // SAFETY: as above.
        unsafe { (*matching_status).matching = matching };
        Z_OK
    })
}

/// Retract a matching listener (zenoh-c `z_undeclare_matching_listener`).
///
/// # Safety
/// `this_` must be null or a valid, writable moved matching listener.
#[no_mangle]
pub unsafe extern "C" fn z_undeclare_matching_listener(
    this_: *mut z_moved_matching_listener_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract, delegated — the drop path IS the
        // retraction, so the explicit and implicit forms cannot drift.
        unsafe { z_matching_listener_drop(this_) };
        Z_OK
    })
}

/// Drop a matching listener (zenoh-c `z_matching_listener_drop`), retracting
/// its watch.
///
/// # Safety
/// `this_` must be null or a valid, writable moved matching listener.
#[no_mangle]
pub unsafe extern "C" fn z_matching_listener_drop(this_: *mut z_moved_matching_listener_t) {
    crate::abi::owned_row!(
        drop z_owned_matching_listener_t,
        z_moved_matching_listener_t,
        z_internal_matching_listener_null,
        z_internal_matching_listener_check,
        z_matching_listener_drop,
    );
    guard_val((), || {
        // SAFETY: the caller's contract; a live handle is a leaked `Box<MatchTarget>`.
        unsafe { crate::abi::retire(this_, |v| drop(Box::from_raw(v.handle as *mut MatchTarget))) };
    });
}

/// `true` iff the owned listener is live (zenoh-c
/// `z_internal_matching_listener_check`).
///
/// # Safety
/// `this_` must be null or a valid owned matching listener.
#[no_mangle]
pub unsafe extern "C" fn z_internal_matching_listener_check(
    this_: *const z_owned_matching_listener_t,
) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Gravestone an owned matching listener (zenoh-c
/// `z_internal_matching_listener_null`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_internal_matching_listener_null(
    this_: *mut z_owned_matching_listener_t,
) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_matching_listener_t::null_value() };
    }
}
