// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The subscriber plane: the sample closure the C side builds, and the
//! declaration it hands that closure to.
//!
//! ## One C subscription is N wz subscribers
//!
//! A zenoh-c session is "one session, many peers"; a wz unicast `Session` is
//! exactly one peer. The session's engine resolves that with its faces
//! and a declaration SSOT replayed onto each face as it comes up, so a
//! `z_declare_subscriber` before any peer is connected still records the
//! subscription and every FUTURE face gets it. That is upstream's
//! declare-before-peer behaviour and it is shared with the zenoh-pico ABI rather
//! than re-derived here.
//!
//! The subscriber is declared through the port as every preset declares one
//! ([`wz_capi_port::SessionApi::declare_entity_on_link_set`]): its one callback lies in the
//! engine's row and every face calls it through a shared borrow, and the C
//! `drop(context)` runs when the engine lets the row's callback go, after its last
//! call.
//!
//! ## Consume-on-all-paths
//!
//! `z_declare_subscriber` takes a `z_moved_closure_sample_t*`. Upstream consumes
//! it whether or not the declaration succeeds, so the closure is adopted FIRST
//! here and the source nulled immediately: an early error return then drops the
//! adopted value, which runs the C `drop(context)` exactly once. Reading the
//! session first and returning early would leak the caller's context on that
//! path — a divergence visible only as a leak in their code, not ours.

use std::ffi::c_void;
use std::mem::MaybeUninit;

use wz_session_core::bounded::{heap_box, CapacityFull};
use wz_session_core::sink::SampleRef;

use crate::abi::{
    z_closure_drop_callback_t, z_closure_sample_callback_t, z_loaned_keyexpr_t, z_loaned_session_t,
    z_loaned_subscriber_t, z_moved_closure_sample_t, z_moved_subscriber_t,
    z_owned_closure_sample_t, z_owned_subscriber_t, Handle,
};
use crate::ffi::{guard_val, guarded, CClosure as FfiClosure};
use crate::keyexpr::keyexpr_str;
use crate::option_defaults::{defaults, preset, write_defaults, Defaults, Preset};
use crate::result::{ZResult, Z_ENULL, Z_EUNAVAILABLE, Z_OK};
use crate::sample::MarshalCache;
use crate::session::session_handle;

use wz_capi_port::{EntityRow, ListenerAsk, Refusal, SubscriberSink};
use wz_session_core::link_restriction::LinkRestriction;

/// The Rust-side wrapper a subscription's per-face callbacks share.
pub(crate) type CClosure = FfiClosure<z_closure_sample_callback_t>;

// A subscriber's `call` runs on the drive thread for what a peer sends and, for a delivery the
// session makes to itself, on the calling thread inside the call that causes it, as zenoh-c runs
// it (this ABI's open chooses `LocalDeliveryDrain::Caller`, `crate::session::open_session`).
// The closure's contract covers both (`crate::ffi::CClosure`); `drop` runs when the engine lets
// the row's callback go, which is after its last call has returned.

/// Build the wz-side subscriber callback of a C closure, which it owns: a shared
/// callback, as the C closure of this ABI is (`Sync`), which the session calls from the
/// dispatch that matched it, and which two threads may call at once.
///
/// The borrowed sample is valid only for the duration of the call, which is
/// zenoh-c's contract and why the C side must copy anything it keeps.
pub(crate) fn make_subscriber_callback(
    closure: CClosure,
) -> impl Fn(&SampleRef<'_>) + Send + Sync + 'static {
    // The marshal the callback hands the C side is kept from one sample to the next and
    // rewritten in place: a stream's every message would otherwise build a whole marshal
    // (a keyexpr string, a boundary list, the views over them) and drop it again. One call at a
    // time rewrites it; a call that overlaps another builds one of its own.
    let kept = wz_host_sync::Mutex::new(MarshalCache::new());
    move |view: &SampleRef<'_>| {
        let Some(call) = closure.callback() else {
            return;
        };
        let ctx = closure.context();
        let hand = |sample| {
            // SAFETY: `call` is the C callback and `sample` is valid for exactly
            // this call. A panic unwinding OUT of the C callback across this
            // `extern "C"` boundary is UB and would tear down the drive thread,
            // so it is caught here — the drive loop survives a misbehaving
            // callback rather than taking the session with it.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
                call(sample, ctx);
            }));
        };
        match kept.try_lock() {
            Some(mut cache) => cache.with_view(view, hand),
            None => MarshalCache::new().with_view(view, hand),
        }
    }
}

/// The sink that hands each sample to `callback`, kept in a place of its own until the engine lets
/// the sink go; the refusal of a heap with no room for it lets `callback` go.
fn sink_over<F>(callback: F) -> Result<SubscriberSink, CapacityFull<()>>
where
    F: Fn(&SampleRef<'_>) + Send + Sync + 'static,
{
    /// # Safety
    /// `context` is a live `F`.
    unsafe fn call<F: Fn(&SampleRef<'_>)>(context: *mut c_void, sample: &SampleRef<'_>) {
        // SAFETY: the caller's.
        unsafe { (*context.cast::<F>())(sample) }
    }
    let context = placed(callback)?;
    // SAFETY: the callback is `Send + Sync` and called through a shared borrow, so from any thread
    // and from inside itself; `let_go_placed` runs once, after the last call.
    Ok(unsafe { SubscriberSink::raw(call::<F>, context, Some(let_go_placed::<F>)) })
}

/// `callback` in a place of its own, for a sink that holds it by its address until
/// [`let_go_placed`]; the refusal of a heap with no room for it lets `callback` go.
pub(crate) fn placed<F>(callback: F) -> Result<*mut c_void, CapacityFull<()>> {
    Ok(Box::into_raw(heap_box(|| callback)?).cast())
}

/// Let go of what [`placed`] placed.
///
/// # Safety
/// `context` is what [`placed`] answered for an `F`, let go of once.
pub(crate) unsafe fn let_go_placed<F>(context: *mut c_void) {
    // SAFETY: the caller's.
    drop(unsafe { Box::from_raw(context.cast::<F>()) });
}

/// Behind a `z_owned_subscriber_t` handle: the C subscription's row in the
/// session's engine.
///
/// Dropping it retracts the subscription — removed from the SSOT so no future
/// face replays it, and every live face's wz subscriber dropped, which emits
/// each wire undeclare and lets the closure go (→ the C `drop(context)`).
struct SubscriberState {
    holder: SubscriberHolder,
    /// The key this subscription was declared under, lent where the engine's record of it keeps
    /// it ([`crate::keyexpr::lent_key`]), so [`z_subscriber_keyexpr`] can answer.
    keyexpr: z_loaned_keyexpr_t,
    /// The lane the callback runs behind, for a subscription declared offloaded. A field after the
    /// holder, so it is dropped after `Drop` has retracted the subscription: no face feeds a lane
    /// that is stopping.
    #[cfg(feature = "rx-callback-offload")]
    offload: Option<crate::offload::SubscriberLane>,
}

/// Where a subscription's callback runs.
#[derive(Clone, Copy)]
pub(crate) enum Delivery {
    /// On the thread that delivers the sample, as zenoh-c runs it.
    Inline,
    /// Behind a delivery lane of its own, on a thread of its own, with the answer a full lane
    /// gives.
    #[cfg(feature = "rx-callback-offload")]
    Offloaded(wz_session_core::policy::SubscriberOverload),
}

/// The lane of the subscriber behind `subscriber`, when it was declared offloaded.
///
/// # Safety
/// `subscriber` must be null or a valid loaned subscriber.
#[cfg(feature = "rx-callback-offload")]
pub(crate) unsafe fn offload_of<'a>(
    subscriber: *const z_loaned_subscriber_t,
) -> Option<&'a crate::offload::SubscriberLane> {
    if subscriber.is_null() {
        return None;
    }
    // SAFETY: the caller's contract — the handle is null or a live `Box<SubscriberState>`.
    let handle = unsafe { (*subscriber).handle };
    if handle.is_null() {
        return None;
    }
    // SAFETY: as above.
    unsafe { &*(handle as *const SubscriberState) }
        .offload
        .as_ref()
}

/// What a subscription is declared on, and so what retracts it: a row of the session's engine,
/// the registry's or a node's, declared through the port as every preset declares a subscriber, a
/// data subscription and a liveliness one alike. Retracted by the port, which waits for the
/// callback to be let go of, as zenoh-c's undeclare waits for its callbacks. It holds the engine
/// counted, so that the subscription can be retracted after the session handle has been let go of.
pub(crate) struct SubscriberHolder {
    pub(crate) engine: crate::session::EngineHold,
    pub(crate) row: EntityRow,
}

/// The place a `SubscriberState` is kept in, taken before the subscription is declared, so a heap
/// with no room for it refuses while nothing is declared.
///
/// Shared with the LIVELINESS plane rather than duplicated there, and that is not
/// tidiness: `z_liveliness_declare_subscriber` hands the C side back the SAME
/// `z_owned_subscriber_t`, so both kinds must be undeclarable through the one
/// `z_undeclare_subscriber` below. One state type is what makes that true by
/// construction; the engines number both kinds from one count for the same reason.
pub(crate) struct StatePlace(Box<MaybeUninit<SubscriberState>>);

impl StatePlace {
    /// A place of the heap, or its refusal.
    pub(crate) fn take() -> Result<Self, CapacityFull<()>> {
        heap_box(MaybeUninit::uninit).map(Self)
    }

    /// Leak the state of the subscription `holder` retracts, whose key the engine's record of it
    /// lends, and hand back the handle a `z_owned_subscriber_t` carries.
    pub(crate) fn handle(self, holder: SubscriberHolder) -> Handle {
        // SAFETY: the record stands while the subscription does, which the state retracts as it
        // goes.
        let keyexpr = unsafe {
            crate::keyexpr::lent_key(wz_capi_port::SessionApi::entity_key_loan(
                &*holder.engine,
                holder.row,
            ))
        };
        let state = SubscriberState {
            holder,
            keyexpr,
            #[cfg(feature = "rx-callback-offload")]
            offload: None,
        };
        Box::into_raw(Box::write(self.0, state)) as Handle
    }
}

impl Drop for SubscriberState {
    fn drop(&mut self) {
        self.holder.engine.undeclare_entity(self.holder.row);
    }
}

/// Options for `z_declare_subscriber` (`zenoh_commons.h:464-470`).
///
/// TRANSPARENT upstream and exactly ONE field wide, which is the whole reason it
/// is declared rather than left as the `*mut c_void` this plane used until the
/// advanced subscriber needed it: `ze_advanced_subscriber_options_t` EMBEDS one
/// at offset 0, so its four bytes set every later field's offset. The pico ABI's
/// equivalent is a one-byte dummy, so the two option structs are genuinely
/// different sizes and neither may borrow the other's number.
///
/// R311y554 — the field is READ. It reaches the wz subscriber registration as
/// `SubscribeOptions::allowed_origin`, which is the predicate that decides
/// whether a loopback-origin Sample fires this subscription at all.
#[repr(C)]
pub struct z_subscriber_options_t {
    /// Restrict matching publications by their origin locality.
    pub allowed_origin: crate::publisher::zc_locality_t,
}

/// The `allowed_origin` a subscriber declaration should carry, defaulting to
/// upstream's own `z_subscriber_options_default` value when the caller passes
/// NULL (which `z_sub.c` does), or `Z_EINVAL` for a value the enum does not name.
///
/// # Safety
/// `options` must be null or a valid subscriber-options struct.
unsafe fn subscriber_allowed_origin(
    options: *const z_subscriber_options_t,
) -> Result<wz_session_core::locality::Locality, crate::result::ZResult> {
    if options.is_null() {
        return Ok(wz_session_core::locality::Locality::Any);
    }
    // SAFETY: the caller's contract.
    crate::put::locality_of(unsafe { (*options).allowed_origin })
}

/// Fill in the default subscriber options (zenoh-c
/// `z_subscriber_options_default`).
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn z_subscriber_options_default(this_: *mut z_subscriber_options_t) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), SUBSCRIBER_DEFAULTS) };
}

/// The defaults [`z_subscriber_options_default`] writes: any origin.
pub(crate) const SUBSCRIBER_SET: &[Preset] = &[preset!(
    z_subscriber_options_t,
    allowed_origin: crate::publisher::zc_locality_t = crate::publisher::ZC_LOCALITY_ANY
)];

/// The defaults [`z_subscriber_options_default`] writes ([`SUBSCRIBER_SET`]).
const SUBSCRIBER_DEFAULTS: Defaults = defaults!(z_subscriber_options_t, SUBSCRIBER_SET);

/// Construct a sample closure from its parts (zenoh-c `z_closure_sample`).
///
/// The `z_closure` macro dispatches here for a `z_owned_closure_sample_t*`. Note
/// upstream's argument ORDER — `(this_, call, drop, context)` — which is not the
/// struct's field order; getting it wrong compiles and then calls the context as
/// a function.
///
/// # Safety
/// `this_` must be valid and writable. `call` / `drop` must be null or valid C
/// function pointers, and `context` is opaque to wz.
#[no_mangle]
pub unsafe extern "C" fn z_closure_sample(
    this_: *mut z_owned_closure_sample_t,
    call: z_closure_sample_callback_t,
    drop: z_closure_drop_callback_t,
    context: *mut c_void,
) {
    guard_val((), || {
        if this_.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        unsafe {
            *this_ = z_owned_closure_sample_t {
                context,
                call,
                drop,
            }
        };
    });
}

/// Drop a closure that was never declared (zenoh-c `z_closure_sample_drop`):
/// run the C `drop(context)` and null the struct.
///
/// # Safety
/// `closure_` must be null or a valid moved closure.
#[no_mangle]
pub unsafe extern "C" fn z_closure_sample_drop(closure_: *mut z_moved_closure_sample_t) {
    crate::abi::owned_row!(
        drop z_owned_closure_sample_t,
        z_moved_closure_sample_t,
        crate::handlers::z_internal_closure_sample_null,
        crate::handlers::z_internal_closure_sample_check,
        z_closure_sample_drop,
    );
    let _ = guarded(|| {
        // SAFETY: the caller's contract.
        unsafe { crate::abi::retire(closure_, |v| crate::abi::release_closure(v.context, v.drop)) };
        Z_OK
    });
}

/// Declare a subscriber (zenoh-c `z_declare_subscriber`). Consumes the moved
/// closure on every path. `Z_EUNAVAILABLE` for a declaration the session cannot make, one the heap
/// has no room for among them, with nothing declared.
///
/// # Safety
/// `session` must be a valid loaned session; `subscriber` must be valid and
/// writable; `key_expr` must be a valid loaned keyexpr; `callback` must be a
/// valid moved closure. `options` must be null or a valid subscriber-options
/// struct; R311y554 READS its one field, `allowed_origin`.
#[no_mangle]
pub unsafe extern "C" fn z_declare_subscriber(
    session: *const z_loaned_session_t,
    subscriber: *mut z_owned_subscriber_t,
    key_expr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut z_subscriber_options_t,
) -> ZResult {
    // SAFETY: the caller's contract, delegated; a subscriber limited to no links.
    unsafe {
        declare_subscriber_on(
            session,
            subscriber,
            key_expr,
            callback,
            options,
            Ok(LinkRestriction::Any),
        )
    }
}

/// The body of [`z_declare_subscriber`], for a subscriber that may be limited to some links.
/// `links` is the restriction the declaration stated or the code its refusal answers; the closure
/// is consumed and the subscriber left in its gravestone state either way, so a refused
/// declaration runs the C `drop(context)` once and declares nothing.
///
/// # Safety
/// As [`z_declare_subscriber`].
pub(crate) unsafe fn declare_subscriber_on(
    session: *const z_loaned_session_t,
    subscriber: *mut z_owned_subscriber_t,
    key_expr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut z_subscriber_options_t,
    links: Result<LinkRestriction, ZResult>,
) -> ZResult {
    // SAFETY: the caller's contract, delegated.
    unsafe {
        declare_subscriber_delivered(
            session,
            subscriber,
            key_expr,
            callback,
            options,
            links,
            Delivery::Inline,
        )
    }
}

/// The body of [`declare_subscriber_on`], for a subscriber whose callback runs where `delivery`
/// says. An offloaded one whose lane cannot be started (its answer to a full lane is `block`,
/// which no loop of this ABI's sessions drains, the heap has no room for the lane, or the host
/// starts no thread for it) answers
/// `Z_EUNAVAILABLE`, with the closure consumed and nothing declared.
///
/// # Safety
/// As [`z_declare_subscriber`].
pub(crate) unsafe fn declare_subscriber_delivered(
    session: *const z_loaned_session_t,
    subscriber: *mut z_owned_subscriber_t,
    key_expr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut z_subscriber_options_t,
    links: Result<LinkRestriction, ZResult>,
    delivery: Delivery,
) -> ZResult {
    guarded(|| {
        // Consume the moved closure FIRST (see the module note on
        // consume-on-all-paths): from here the `CClosure` owns the C
        // `drop(context)` responsibility, so every early return below frees the
        // caller's context exactly as upstream does.
        // SAFETY: the caller's contract.
        let taken = unsafe { CClosure::take(callback) };
        let (Some(cclosure), false) = (taken, subscriber.is_null()) else {
            return Z_ENULL;
        };
        // The gravestone contract, written before any fallible work: upstream
        // specifies that on failure "subscriber will be in its gravestone state".
        unsafe { *subscriber = z_owned_subscriber_t::null_value() };
        // A refusal returns with the closure adopted above, which is dropped with the frame.
        let links = match links {
            Ok(links) => links,
            Err(refusal) => return refusal,
        };

        // SAFETY: the caller's contract for both handles.
        let (Some(held), Some(ke)) = (unsafe { session_handle(session) }, unsafe {
            keyexpr_str(key_expr)
        }) else {
            return Z_ENULL;
        };

        // SAFETY: the caller's contract for the options struct.
        let allowed_origin = match unsafe { subscriber_allowed_origin(options) } {
            Ok(origin) => origin,
            Err(refusal) => return refusal,
        };
        let Ok(place) = StatePlace::take() else {
            return Z_EUNAVAILABLE;
        };
        // An offloaded callback runs on a thread of its own behind a lane of its own, which the
        // row's callback feeds; the lane is kept with the subscription and stopped after it.
        #[cfg(feature = "rx-callback-offload")]
        let mut offload = None;
        let sink = match delivery {
            Delivery::Inline => match sink_over(make_subscriber_callback(cclosure)) {
                Ok(sink) => sink,
                Err(CapacityFull(())) => return Z_EUNAVAILABLE,
            },
            #[cfg(feature = "rx-callback-offload")]
            Delivery::Offloaded(overload) => {
                let Some(lane) = crate::offload::SubscriberLane::spawn(
                    held.session_limits(),
                    overload,
                    make_subscriber_callback(cclosure),
                ) else {
                    return Z_EUNAVAILABLE;
                };
                let Ok(sink) = sink_over(lane.feed()) else {
                    return Z_EUNAVAILABLE;
                };
                offload = Some(lane);
                sink
            }
        };
        // One declaration through the port, whichever engine holds the session: the registry
        // fans it out to every face and replays it onto each that comes up, a node hosts it on its
        // data plane, as `allowed_origin` admits. A set of links an engine cannot honour, and a
        // session that has handed out every entity id, are this ABI's code for a declaration it
        // cannot make, the closure the engine dropped having run its drop; a closed session is
        // refused as zenoh-c refuses one (`Z_EGENERIC`).
        let engine = held.engine();
        let row = match engine.declare_entity_on_link_set(
            ke,
            // SAFETY: the caller's contract for `key_expr`, already read above.
            unsafe { crate::keyexpr::keyexpr_wire(key_expr, &engine) },
            links,
            None,
            ListenerAsk::subscriber(allowed_origin, sink),
        ) {
            Ok(declared) => declared.id,
            Err(Refusal::Closed) => return crate::result::Z_EGENERIC,
            Err(_) => return Z_EUNAVAILABLE,
        };
        let handle = place.handle(SubscriberHolder { engine, row });
        #[cfg(feature = "rx-callback-offload")]
        if let Some(lane) = offload {
            // SAFETY: `handle` is the `Box<SubscriberState>` leaked just above, not yet handed out.
            unsafe { (*(handle as *mut SubscriberState)).offload = Some(lane) };
        }
        unsafe { *subscriber = z_owned_subscriber_t::from_handle(handle) };
        Z_OK
    })
}

/// Declare a subscriber the C side never holds (zenoh-c
/// `z_declare_background_subscriber`): it lives until the session is closed.
///
/// The difference from [`z_declare_subscriber`] is ownership, not behaviour.
/// There is no `z_owned_subscriber_t` to hand back, so nothing can undeclare it —
/// the registry's SSOT entry (and with it the C closure) is released
/// when the session drops, which is exactly upstream's "background" contract.
///
/// Implemented by declaring into a LOCAL owned handle and discarding it, rather
/// than by a second registry path: a background subscription is an ordinary one
/// whose handle was thrown away, and giving it its own path is how the two would
/// drift.
///
/// Discarding the local is a genuine leak and that is the intent, not an
/// oversight to be papered over with `mem::forget`. `z_owned_subscriber_t` is a
/// plain `#[repr(C)]` struct with NO `Drop` — the retraction lives in the boxed
/// `SubscriberState` behind its handle, and only [`z_undeclare_subscriber`]
/// reclaims that. With no handle in the C side's hands, nobody can call it, so
/// the subscription lives until the session's registry is torn down. `mem::forget`
/// here would be a no-op that merely LOOKED load-bearing.
///
/// # Safety
/// `session` must be a valid loaned session; `key_expr` must be a valid loaned
/// keyexpr; `callback` must be a valid moved closure; `options` must be null or
/// a valid options struct, read as [`z_declare_subscriber`] reads it.
#[no_mangle]
pub unsafe extern "C" fn z_declare_background_subscriber(
    session: *const z_loaned_session_t,
    key_expr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut z_subscriber_options_t,
) -> ZResult {
    let mut sink = z_owned_subscriber_t::null_value();
    // SAFETY: the caller's contract, delegated — the local sink absorbs the
    // handle the owned form would have written out, and then goes out of scope
    // without reclaiming it. See the doc note.
    unsafe { z_declare_subscriber(session, &mut sink, key_expr, callback, options) }
}

/// This subscriber's GLOBAL ENTITY ID (zenoh-c `z_subscriber_id`).
///
/// R311y568. UNSTABLE-gated as upstream gates it, and it has to be:
/// `z_entity_global_id_t` lives in [`crate::entity`], which is not compiled on
/// the other arm. Built through the shared `z_entity_global_id_t::for_entity_of`
/// constructor, so the zid / eid convention is stated once for all five
/// entity-id accessors.
///
/// # Safety
/// `subscriber` must be null or a valid loaned subscriber.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
#[no_mangle]
pub unsafe extern "C" fn z_subscriber_id(
    subscriber: *const crate::abi::z_loaned_subscriber_t,
) -> crate::entity::z_entity_global_id_t {
    crate::ffi::guard_val(crate::entity::z_entity_global_id_t::empty(), || {
        if subscriber.is_null() {
            return crate::entity::z_entity_global_id_t::empty();
        }
        // SAFETY: the caller's contract — a live `Box<SubscriberState>`.
        let handle = unsafe { (*subscriber).handle };
        if handle.is_null() {
            return crate::entity::z_entity_global_id_t::empty();
        }
        // SAFETY: as above.
        let state = unsafe { &*(handle as *const SubscriberState) };
        crate::entity::z_entity_global_id_t::for_entity_of(
            wz_capi_port::SessionApi::zid(&*state.holder.engine),
            subscriber as *const std::ffi::c_void,
        )
    })
}

/// The keyexpr a subscriber was declared under (zenoh-c `z_subscriber_keyexpr`).
///
/// R311y568. The borrow is valid for as long as the subscriber is — the state is
/// boxed and the view is aimed at its own field.
///
/// Serves the LIVELINESS subscriber too, because both kinds share one
/// `SubscriberState` (see `StatePlace` for why), so
/// `z_liveliness_declare_subscriber`'s handle answers here as well.
///
/// # Safety
/// `subscriber` must be null or a valid loaned subscriber.
#[no_mangle]
pub unsafe extern "C" fn z_subscriber_keyexpr(
    subscriber: *const crate::abi::z_loaned_subscriber_t,
) -> *const z_loaned_keyexpr_t {
    crate::ffi::guard_val(std::ptr::null(), || {
        if subscriber.is_null() {
            return std::ptr::null();
        }
        // SAFETY: the caller's contract — the handle is a live
        // `Box<SubscriberState>` this crate leaked.
        let handle = unsafe { (*subscriber).handle };
        if handle.is_null() {
            return std::ptr::null();
        }
        // SAFETY: as above.
        let state = unsafe { &*(handle as *const SubscriberState) };
        crate::keyexpr::lent_key_at(
            &state.keyexpr,
            wz_capi_port::SessionApi::entity_key_loan(&*state.holder.engine, state.holder.row)
                .is_some(),
        )
    })
}

/// Undeclare a subscriber (zenoh-c `z_undeclare_subscriber`): drops the wz
/// subscribers (each emitting its wire undeclare) and the callback (→ the C
/// `drop(context)`).
///
/// # Safety
/// `this_` must be null or a valid moved subscriber.
#[no_mangle]
pub unsafe extern "C" fn z_undeclare_subscriber(this_: *mut z_moved_subscriber_t) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract; a live handle is a leaked `Box<SubscriberState>`.
        unsafe {
            crate::abi::retire(this_, |v| {
                drop(Box::from_raw(v.handle as *mut SubscriberState))
            })
        };
        Z_OK
    })
}

/// Drop a subscriber (zenoh-c `z_subscriber_drop`) — what `z_drop(z_move(sub))`
/// dispatches to. Identical to [`z_undeclare_subscriber`] but returns nothing,
/// which is upstream's split.
///
/// # Safety
/// `this_` must be null or a valid moved subscriber.
#[no_mangle]
pub unsafe extern "C" fn z_subscriber_drop(this_: *mut z_moved_subscriber_t) {
    crate::abi::owned_row!(
        drop z_owned_subscriber_t,
        z_moved_subscriber_t,
        z_internal_subscriber_null,
        z_internal_subscriber_check,
        z_subscriber_drop,
    );
    // SAFETY: the caller's contract, delegated — the slot is nulled there, so a
    // double drop is a no-op.
    let _ = unsafe { z_undeclare_subscriber(this_) };
}

/// Borrow a subscriber (zenoh-c `z_subscriber_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned subscriber.
#[no_mangle]
pub unsafe extern "C" fn z_subscriber_loan(
    this_: *const z_owned_subscriber_t,
) -> *const z_loaned_subscriber_t {
    this_ as *const z_loaned_subscriber_t
}

/// `true` iff the owned subscriber holds a live handle (zenoh-c
/// `z_internal_subscriber_check`).
///
/// # Safety
/// `this_` must be null or a valid owned subscriber.
#[no_mangle]
pub unsafe extern "C" fn z_internal_subscriber_check(this_: *const z_owned_subscriber_t) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Zero an owned subscriber (zenoh-c `z_internal_subscriber_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned subscriber.
#[no_mangle]
pub unsafe extern "C" fn z_internal_subscriber_null(this_: *mut z_owned_subscriber_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_subscriber_t::null_value() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use wz_session_core::locality::Locality;

    /// R311y554 — `z_subscriber_options_t`'s ONE field is read.
    ///
    /// It reaches `SubscribeOptions::allowed_origin`, the predicate that
    /// decides whether a loopback-origin Sample fires this subscription. Until
    /// this round the struct was declared purely so
    /// `ze_advanced_subscriber_options_t` — which embeds one at offset 0 — had
    /// the right size, and the field itself was carried and dropped.
    ///
    /// NULL resolves to upstream's own default (`ZC_LOCALITY_ANY`), which is
    /// what `z_sub.c` passes and therefore the value that decides whether the
    /// stock example can see its own session's put.
    #[test]
    fn subscriber_options_allowed_origin_is_read_on_every_value() {
        // SAFETY: null is the documented "use defaults" input.
        assert_eq!(
            unsafe { subscriber_allowed_origin(std::ptr::null()) },
            Ok(Locality::Any),
            "z_subscriber_options_default writes ZC_LOCALITY_ANY",
        );
        for (c_value, expected) in [
            (crate::publisher::ZC_LOCALITY_ANY, Locality::Any),
            (
                crate::publisher::ZC_LOCALITY_SESSION_LOCAL,
                Locality::SessionLocal,
            ),
            (crate::publisher::ZC_LOCALITY_REMOTE, Locality::Remote),
        ] {
            let o = z_subscriber_options_t {
                allowed_origin: c_value,
            };
            // SAFETY: a live local.
            assert_eq!(
                unsafe { subscriber_allowed_origin(&o) },
                Ok(expected),
                "z_subscriber_options_t.allowed_origin = {c_value} -> {expected:?}",
            );
        }
        // An origin the enum does not name is refused, `Z_EINVAL`.
        for unnamed in [-1, 3, 99] {
            let o = z_subscriber_options_t {
                allowed_origin: unnamed,
            };
            // SAFETY: a live local.
            assert_eq!(
                unsafe { subscriber_allowed_origin(&o) },
                Err(crate::result::Z_EINVAL),
                "{unnamed}"
            );
        }
    }

    use crate::abi::z_loaned_sample_t;
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// How many times [`count_and_call_again`] ran.
    static CALLS: AtomicUsize = AtomicUsize::new(0);

    thread_local! {
        /// What the C callback runs once, from inside its first call.
        static AGAIN: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
    }

    /// A C callback that counts its calls, each handed a sample, and runs [`AGAIN`] once.
    unsafe extern "C" fn count_and_call_again(
        sample: *const z_loaned_sample_t,
        _context: *mut c_void,
    ) {
        assert!(!sample.is_null(), "every call is handed a sample");
        CALLS.fetch_add(1, Ordering::SeqCst);
        let again = AGAIN.with(|again| again.borrow_mut().take());
        if let Some(again) = again {
            again();
        }
    }

    /// A face's callback as the faces of one subscriber share it.
    type SharedCallback = Arc<dyn Fn(&SampleRef<'_>) + Send + Sync>;

    /// A face's callback called again while a call of it runs (here from inside the C callback,
    /// as a delivery a callback causes on its own thread is) hands the inner call a marshal of its
    /// own: both calls reach the C side and the outer one returns. Red on a callback that waits for
    /// the marshal its own call holds (the inner call never returns), or that drops a call it
    /// cannot take the marshal for.
    #[test]
    fn a_call_that_overlaps_another_is_handed_a_marshal_of_its_own() {
        let closure = CClosure::new(
            std::ptr::null_mut(),
            Some(
                count_and_call_again as unsafe extern "C" fn(*const z_loaned_sample_t, *mut c_void),
            ),
            None,
        );
        let callback: SharedCallback = Arc::new(make_subscriber_callback(closure));
        let sample = wz_session_core::sink::SampleRef::new(
            "wz/overlap",
            b"x",
            wz_session_core::sample_kind::SampleKind::Put,
            wz_session_core::reliability::Reliability::Reliable,
        );
        let inner = Arc::clone(&callback);
        AGAIN.with(|again| {
            *again.borrow_mut() = Some(Box::new(move || {
                let nested = wz_session_core::sink::SampleRef::new(
                    "wz/overlap/inner",
                    b"y",
                    wz_session_core::sample_kind::SampleKind::Put,
                    wz_session_core::reliability::Reliability::Reliable,
                );
                inner(&nested);
            }))
        });
        CALLS.store(0, Ordering::SeqCst);
        callback(&sample);
        assert_eq!(
            CALLS.load(Ordering::SeqCst),
            2,
            "the outer call and the one inside it"
        );
        callback(&sample);
        assert_eq!(
            CALLS.load(Ordering::SeqCst),
            3,
            "and the kept marshal serves the next call"
        );
    }

    /// How many times [`count_drop`] ran.
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    static DROPS: AtomicUsize = AtomicUsize::new(0);

    /// A C closure's drop that counts its runs.
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    unsafe extern "C" fn count_drop(_context: *mut c_void) {
        DROPS.fetch_add(1, Ordering::SeqCst);
    }

    /// A subscriber the door declares on its session's engine is retracted through it when its
    /// handle is undeclared, and the C closure's drop has run by the time the undeclare returns,
    /// as zenoh-c's undeclare waits for its callbacks. CONTROL: the drop has not run while the
    /// subscriber stands. Red on a holder that retracts by anything but the engine's row, or an
    /// undeclare that returns before the closure is let go of.
    // The test opens a peer with nothing to open, which only `listen-in-background` starts.
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn an_undeclared_subscriber_has_let_its_closure_go_through_the_engine() {
        use std::ffi::CString;

        use crate::abi::z_view_keyexpr_t;
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::session::quiet_peer::{close, open};
        use crate::session::z_session_loan;

        DROPS.store(0, Ordering::SeqCst);
        // SAFETY: a session, a key view, a closure and a subscriber this test makes, each a local
        // moved once.
        unsafe {
            let session = open();
            let key = CString::new("wz/sub/port").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            z_closure_sample(&mut closure, None, Some(count_drop), std::ptr::null_mut());
            let mut owned: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&session),
                    &mut owned,
                    z_view_keyexpr_loan(&view),
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            assert_eq!(
                DROPS.load(Ordering::SeqCst),
                0,
                "CONTROL: the closure stands with the subscriber"
            );
            assert_eq!(
                z_undeclare_subscriber(
                    (&mut owned as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            assert_eq!(
                DROPS.load(Ordering::SeqCst),
                1,
                "the closure was let go of by the time the undeclare returned"
            );
            close(session);
        }
    }

    /// A subscriber's key is lent where the engine's record of the subscription keeps it: the
    /// accessor answers the record's text, not the caller's nor a copy of the subscriber's own.
    /// Past the session's close it answers that text still where the close keeps the record
    /// (`closed-entity-key` = `keep`, zenoh-c's, which the build's zenoh-session-rules carry),
    /// and null where the close let the record go; the undeclaration lets the record go.
    ///
    /// Turned red by a state that keeps a copy of the key (another address than the record's), an
    /// accessor that answers the key past its record, a close that lets go of a record it keeps,
    /// or an undeclaration that leaves the kept record.
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_subscribers_key_is_lent_from_the_engines_record() {
        use std::ffi::CString;

        use crate::abi::z_view_keyexpr_t;
        use crate::keyexpr::{keyexpr_str, z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::session::quiet_peer::open;
        use crate::session::{z_close, z_session_loan, z_session_loan_mut};

        // SAFETY: a session, a key view, a closure and a subscriber this test makes, each a local
        // moved once.
        unsafe {
            let mut session = open();
            let key = CString::new("wz/sub/lent").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            z_closure_sample(&mut closure, None, None, std::ptr::null_mut());
            let mut owned: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&session),
                    &mut owned,
                    z_view_keyexpr_loan(&view),
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            let state = &*(owned.handle as *const SubscriberState);
            let words =
                wz_capi_port::SessionApi::entity_key_loan(&*state.holder.engine, state.holder.row)
                    .expect("the record lends the key");
            let lent = keyexpr_str(z_subscriber_keyexpr(z_subscriber_loan(&owned)));
            assert_eq!(lent, Some("wz/sub/lent"));
            assert_eq!(
                lent.map(str::as_ptr),
                Some(wz_session_core::session_tables::KeyLoan::lent_text(words).as_ptr()),
                "the key lies in the record"
            );
            let (engine, row) = (
                session_handle(z_session_loan(&session))
                    .expect("an open session")
                    .engine(),
                state.holder.row,
            );
            let _ = z_close(z_session_loan_mut(&mut session), std::ptr::null_mut());
            let after = z_subscriber_keyexpr(z_subscriber_loan(&owned));
            if cfg!(feature = "zenoh-session-rules") {
                assert_eq!(
                    keyexpr_str(after).map(str::as_ptr),
                    Some(wz_session_core::session_tables::KeyLoan::lent_text(words).as_ptr()),
                    "the close keeps the key in the record, as zenoh-c's handle keeps it"
                );
            } else {
                assert!(after.is_null(), "no key past the record the close let go");
            }
            assert_eq!(
                z_undeclare_subscriber(
                    (&mut owned as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            assert!(
                wz_capi_port::SessionApi::entity_key_loan(&*engine, row).is_none(),
                "the record goes with the subscriber"
            );
            drop(engine);
            crate::session::z_session_drop(
                (&mut session as *mut crate::abi::z_owned_session_t)
                    .cast::<crate::abi::z_moved_session_t>(),
            );
        }
    }

    /// A subscriber's id names its session's zid, read from the session's engine the subscriber
    /// holds: the same zid `z_info_zid` answers while the session stands, past its close and past
    /// the session handle's drop. CONTROL: the zid read before the close. Turned red by an id that
    /// names any zid but the engine's, or none once the session is closed or its handle let go.
    #[cfg(all(
        feature = "peer",
        feature = "listen-in-background",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_subscribers_id_names_its_engines_zid_past_close_and_drop() {
        use std::ffi::CString;

        use crate::abi::z_view_keyexpr_t;
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::session::quiet_peer::open;
        use crate::session::{z_close, z_session_loan, z_session_loan_mut};

        // SAFETY: a session, a key view, a closure and a subscriber this test makes, each a local
        // moved once; the subscriber holds the engine counted past the session handle's drop.
        unsafe {
            let mut session = open();
            let zid = crate::zid::z_info_zid(z_session_loan(&session)).id;
            let key = CString::new("wz/sub/id").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            z_closure_sample(&mut closure, None, None, std::ptr::null_mut());
            let mut owned: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&session),
                    &mut owned,
                    z_view_keyexpr_loan(&view),
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            assert_ne!(zid, [0; 16], "CONTROL: the open session names a zid");
            assert_eq!(
                z_subscriber_id(z_subscriber_loan(&owned)).zid.id,
                zid,
                "CONTROL"
            );
            let _ = z_close(z_session_loan_mut(&mut session), std::ptr::null_mut());
            assert_eq!(
                z_subscriber_id(z_subscriber_loan(&owned)).zid.id,
                zid,
                "past the close"
            );
            crate::session::z_session_drop(
                (&mut session as *mut crate::abi::z_owned_session_t)
                    .cast::<crate::abi::z_moved_session_t>(),
            );
            assert_eq!(
                z_subscriber_id(z_subscriber_loan(&owned)).zid.id,
                zid,
                "past the session handle's drop"
            );
            assert_eq!(
                z_undeclare_subscriber(
                    (&mut owned as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
        }
    }

    /// How many times [`count_refused_drop`] ran.
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    static REFUSED_DROPS: AtomicUsize = AtomicUsize::new(0);

    /// The drop of the closures the refused declarations take.
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    unsafe extern "C" fn count_refused_drop(_context: *mut c_void) {
        REFUSED_DROPS.fetch_add(1, Ordering::SeqCst);
    }

    /// Each allocation of a subscriber's declaration refused alone: the door answers that nothing
    /// can be declared, leaves the null subscriber and has run the closure's drop once; with room it
    /// declares. Turned red by a closure or a handle whose place ends the program, and by a
    /// refusal past the engine's row that leaves the row declared.
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_full_heap_is_answered_by_the_subscribers_declaration() {
        use crate::abi::z_view_keyexpr_t;
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::session::quiet_peer::{close, open};
        use crate::session::z_session_loan;
        use wz_host_test_support::heap_count::refused_at;

        // SAFETY: a session, a key view, closures and subscribers this test makes, each a local
        // moved once.
        unsafe {
            let session = open();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut view, c"wz/sub/full".as_ptr()),
                Z_OK
            );
            for given in 0.. {
                let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
                z_closure_sample(
                    &mut closure,
                    None,
                    Some(count_refused_drop),
                    std::ptr::null_mut(),
                );
                let mut owned: z_owned_subscriber_t = std::mem::zeroed();
                let before = REFUSED_DROPS.load(Ordering::SeqCst);
                let (code, reached) = refused_at(given, || {
                    z_declare_subscriber(
                        z_session_loan(&session),
                        &mut owned,
                        z_view_keyexpr_loan(&view),
                        (&mut closure as *mut z_owned_closure_sample_t)
                            .cast::<z_moved_closure_sample_t>(),
                        std::ptr::null_mut(),
                    )
                });
                let dropped = REFUSED_DROPS.load(Ordering::SeqCst) - before;
                let declared = z_internal_subscriber_check(&owned);
                z_undeclare_subscriber(
                    (&mut owned as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>(),
                );
                if !reached {
                    assert_eq!((code, declared, dropped), (Z_OK, true, 0));
                    assert!(given > 0, "a subscriber made of no memory");
                    break;
                }
                assert_eq!(
                    (code, declared, dropped),
                    (Z_EUNAVAILABLE, false, 1),
                    "allocation {given}"
                );
            }
            close(session);
        }
    }
}
