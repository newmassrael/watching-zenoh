// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! §5.27 `api-compat-c` — zenoh-ext's DEPRECATED standalone families:
//! `ze_publication_cache` and `ze_querying_subscriber`.
//!
//! ## Why these exist when `ze_advanced_*` already does
//!
//! R311y564's symbol census found 317 zenoh-c symbols wz did not define; by
//! R311y568 the archive arm was at 0 and the `unstable-shm` arm at 83, in
//! exactly two feature planes. These 18 symbols are the smaller plane, and the
//! debt ledger describes them accurately: "upstream's older standalone spellings
//! of ideas wz implements as `ze_advanced_*`".
//!
//! Upstream marks both families `@warning This API is deprecated`. That is a
//! reason to implement them EXACTLY as upstream does and not to grow them —
//! never a reason to omit them, because a symbol wz does not define is a program
//! upstream can write and wz cannot link. Deprecated is a statement about what
//! new code should use; it is not a statement about what a drop-in must export.
//!
//! ## Built ON this crate's own C entry points, deliberately
//!
//! Both families are composed from `z_declare_subscriber`, `z_declare_queryable`,
//! `z_get` and `z_query_reply` — the same public functions a C program would
//! call — rather than from the engine underneath them, so they run on either. This
//! mirrors how upstream builds them (zenoh-ext is written against the zenoh API,
//! not against its internals) and it buys the property that matters here: the
//! cache's queryable and the querying subscriber's subscriber cannot drift from
//! an ordinary declaration, because they ARE ordinary declarations. A locality
//! rule, a canon gate or a QoS default added to the primitives reaches these for
//! free.
//!
//! ## `PublicationCache` semantics, read off upstream rather than guessed
//!
//! `zenoh-ext/src/publication_cache.rs` @ `PublicationCache`:
//!
//! - A subscriber on `key_expr` with `Locality::SessionLocal` — the cache stores
//!   what THIS session publishes, not what the network carries. Getting this
//!   wrong in the permissive direction would make the cache answer with samples
//!   the publisher never sent.
//! - A queryable on `key_expr/queryable_suffix` (plain `key_expr` when the suffix
//!   is NULL), carrying the caller's `queryable_origin` and `queryable_complete`.
//! - A per-RESOURCE ring keyed by `sample.key_expr()/suffix`, each bounded by
//!   `history`; a NEW key beyond `resources_limit` is DROPPED with the sample,
//!   never silently evicting another key.
//! - On a query whose keyexpr contains no `*`, reply from that exact key's ring;
//!   otherwise reply from every ring whose key INTERSECTS. Upstream branches on
//!   the literal presence of `*`, and this reproduces that rather than
//!   "improving" it — the two differ for a key holding a `$*`, and a difference
//!   from upstream is the defect this file exists to avoid.
//!
//! - Each reply is filtered by the query's `_time` range, and only when the query
//!   carries a range upstream's parser accepts AND the sample carries a
//!   timestamp: an unreadable `_time`, or a sample with no timestamp, is not
//!   filtered. The range is [`wz_ext_pubsub::time_range`], the one reader the
//!   advanced cache uses too.
//!
//! ## `QueryingSubscriber` semantics
//!
//! `zenoh-c/src/querying_subscriber.rs:74-113` for the option defaults and
//! `zenoh-ext/src/querying_subscriber.rs` @ `QueryingSubscriber` for the
//! behaviour: a subscriber that
//! additionally issues a `get` at declaration time and merges the replies into
//! the same callback. `ze_querying_subscriber_get` issues another one later.
//!
//! What the callback sees is the MERGE, not the arrival order: while any query is in
//! flight the replies AND the live samples are parked, and when the last one ends
//! they are delivered together, those without a timestamp first and the rest by
//! timestamp, one sample per timestamp. That is `crate::fetching`; this file only
//! declares the subscriber, raises the count of queries in flight before it does,
//! and hands each query a reply closure that lowers it.

use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::sync::Arc;

use std::time::SystemTime;
use wz_host_sync::Mutex;

use wz_ext_pubsub::time_range::{contains_ntp64, of_parameters, TimeRange};
use wz_session_core::publication_cache_store::{store_fate, StoreFate};

use crate::fetching::Fetching;

use crate::abi::{
    z_loaned_keyexpr_t, z_loaned_query_t, z_loaned_sample_t, z_loaned_session_t, z_moved_bytes_t,
    z_moved_closure_sample_t, z_owned_bytes_t, z_owned_closure_sample_t, Handle,
};
use crate::declared::{leave, Background};
use crate::ffi::{guard_val, guarded};
use crate::keyexpr::keyexpr_str;
use crate::option_defaults::{defaults, preset, write_defaults, Defaults};
use crate::publisher::{zc_locality_default, zc_locality_t};
use crate::result::{ZResult, Z_EGENERIC, Z_ENULL, Z_OK};

/// `ze_owned_publication_cache_t` / `ze_loaned_publication_cache_t`
/// (`zenoh_opaque.h:960-962,989-991`). Unmoved by either feature axis: the type
/// holds a boxed handle here and a `PublicationCache` upstream, and neither
/// `Z_FEATURE_UNSTABLE_API` nor `Z_FEATURE_SHARED_MEMORY` changes its size.
const PUB_CACHE_SIZE: usize = 128;
/// `ze_owned_querying_subscriber_t` / `ze_loaned_querying_subscriber_t`
/// (`zenoh_opaque.h:970-972,996-998`).
const QUERYING_SUB_SIZE: usize = 80;

// ── The option structs ────────────────────────────────────────────────────────

/// `ze_publication_cache_options_t` (`zenoh_commons.h:1274-1295`).
#[repr(C)]
pub struct ze_publication_cache_options_t {
    /// The suffix appended to `key_expr` for the cache's QUERYABLE. NULL means
    /// the queryable sits on `key_expr` itself.
    pub queryable_suffix: *const z_loaned_keyexpr_t,
    /// Which queries the cache's queryable will answer.
    pub queryable_origin: zc_locality_t,
    /// The `complete` flag for that queryable.
    pub queryable_complete: bool,
    /// Ring depth PER RESOURCE. Upstream's default is 1, not 0.
    pub history: usize,
    /// Distinct-key ceiling; 0 means unlimited (`zenoh-c
    /// publication_cache.rs:82` treats 0 as "do not call resources_limit").
    pub resources_limit: usize,
}

/// `ze_querying_subscriber_options_t` (`zenoh_commons.h:1304-1331`).
#[repr(C)]
pub struct ze_querying_subscriber_options_t {
    /// Which publications the underlying subscriber accepts.
    pub allowed_origin: zc_locality_t,
    /// The selector the declaration-time query uses. NULL means the
    /// subscriber's own keyexpr.
    pub query_selector: *const z_loaned_keyexpr_t,
    /// Target for that query.
    pub query_target: std::ffi::c_int,
    /// Consolidation for that query.
    pub query_consolidation: crate::get::z_query_consolidation_t,
    /// Accepted reply keyexprs for that query.
    pub query_accept_replies: std::ffi::c_int,
    /// Timeout in ms; 0 means "leave the default".
    pub query_timeout_ms: u64,
}

/// Upstream's defaults (`zenoh-c publication_cache.rs:46-55`). `history` is 1
/// and NOT 0 — a zeroed struct would build a cache that retains nothing, which
/// is the shape a `memset` caller would silently get.
///
/// # Safety
/// `this_` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn ze_publication_cache_options_default(
    this_: *mut ze_publication_cache_options_t,
) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), PUBLICATION_CACHE_DEFAULTS) };
}

/// The defaults [`ze_publication_cache_options_default`] writes: a queryable on the key itself
/// that answers any origin and is not complete, a history of one and no limit of resources.
const PUBLICATION_CACHE_DEFAULTS: Defaults = defaults!(
    ze_publication_cache_options_t,
    &[
        preset!(
            ze_publication_cache_options_t,
            queryable_origin: zc_locality_t = crate::publisher::ZC_LOCALITY_ANY
        ),
        preset!(ze_publication_cache_options_t, history: usize = 1),
    ]
);

/// Upstream's defaults (`zenoh-c querying_subscriber.rs:74-85`).
///
/// # Safety
/// `this_` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn ze_querying_subscriber_options_default(
    this_: *mut ze_querying_subscriber_options_t,
) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), QUERYING_SUBSCRIBER_DEFAULTS) };
}

/// The defaults [`ze_querying_subscriber_options_default`] writes: any origin, the key itself as
/// the selector, a get's default target, no consolidation, a get's default reply keys and the
/// session's timeout (0).
const QUERYING_SUBSCRIBER_DEFAULTS: Defaults = defaults!(
    ze_querying_subscriber_options_t,
    &[
        preset!(
            ze_querying_subscriber_options_t,
            allowed_origin: zc_locality_t = crate::publisher::ZC_LOCALITY_ANY
        ),
        preset!(
            ze_querying_subscriber_options_t,
            query_target: std::ffi::c_int = crate::get::Z_QUERY_TARGET_BEST_MATCHING
        ),
        preset!(
            ze_querying_subscriber_options_t,
            query_consolidation.mode: std::ffi::c_int = crate::get::Z_CONSOLIDATION_MODE_NONE
        ),
        preset!(
            ze_querying_subscriber_options_t,
            query_accept_replies: std::ffi::c_int = crate::get::ZC_REPLY_KEYEXPR_MATCHING_QUERY
        ),
    ]
);

// ── The owned / loaned / moved handles ────────────────────────────────────────

macro_rules! ext_handle_type {
    ($owned:ident, $loaned:ident, $moved:ident, $size:ident) => {
        #[repr(C)]
        pub struct $owned {
            pub(crate) handle: Handle,
            pub(crate) _pad: [u8; $size - std::mem::size_of::<Handle>()],
        }

        #[repr(C)]
        pub struct $loaned {
            pub(crate) handle: Handle,
            pub(crate) _pad: [u8; $size - std::mem::size_of::<Handle>()],
        }

        #[repr(C)]
        pub struct $moved {
            pub(crate) _this: $owned,
        }

        impl $owned {
            pub(crate) fn null_value() -> Self {
                Self {
                    handle: std::ptr::null_mut(),
                    _pad: [0u8; $size - std::mem::size_of::<Handle>()],
                }
            }
        }

        crate::abi::owned_type!(handle $owned, $moved);
    };
}

ext_handle_type!(
    ze_owned_publication_cache_t,
    ze_loaned_publication_cache_t,
    ze_moved_publication_cache_t,
    PUB_CACHE_SIZE
);
ext_handle_type!(
    ze_owned_querying_subscriber_t,
    ze_loaned_querying_subscriber_t,
    ze_moved_querying_subscriber_t,
    QUERYING_SUB_SIZE
);

const _: () = {
    assert!(std::mem::size_of::<ze_owned_publication_cache_t>() == PUB_CACHE_SIZE);
    assert!(std::mem::align_of::<ze_owned_publication_cache_t>() == 8);
    assert!(std::mem::size_of::<ze_owned_querying_subscriber_t>() == QUERYING_SUB_SIZE);
    assert!(std::mem::align_of::<ze_owned_querying_subscriber_t>() == 8);
};

// ── The publication cache ─────────────────────────────────────────────────────

/// One retained publication. Everything a reply must reproduce is COPIED at
/// cache time: the sample the callback sees is borrowed for exactly that call,
/// so keeping a pointer would be a use-after-free the moment the ring outlived
/// the callback — which is its entire purpose.
struct CachedSample {
    keyexpr: String,
    payload: Vec<u8>,
    kind: crate::abi::z_sample_kind_t,
    attachment: Option<Vec<u8>>,
    timestamp: Option<crate::timestamp::z_timestamp_t>,
}

/// The ring plus its bounds. Split out of [`PubCacheState`] so the two callbacks
/// can hold it WITHOUT holding the state that owns their own handles — a state
/// that owned its subscriber while its subscriber's callback owned the state
/// would be a reference cycle that never drops.
struct CacheCore {
    rings: Mutex<HashMap<String, VecDeque<CachedSample>>>,
    history: usize,
    resources_limit: usize,
    queryable_suffix: Option<String>,
}

impl CacheCore {
    /// Upstream's store step (`publication_cache.rs:260-283`): key the ring by
    /// `sample.key_expr()/suffix`, bound each ring by `history`, and DROP a
    /// sample whose key would exceed `resources_limit` rather than evicting a
    /// different key to make room.
    fn store(&self, sample: CachedSample) {
        let key = match &self.queryable_suffix {
            Some(suffix) => format!("{}/{}", sample.keyexpr, suffix),
            None => sample.keyexpr.clone(),
        };
        let mut rings = self.rings.lock();
        let held = rings.len();
        // A limit of 0 is zenoh-c's "no limit".
        let limit = (self.resources_limit != 0).then_some(self.resources_limit);
        let queue = rings.get_mut(&key);
        match store_fate(
            queue.as_ref().map(|queue| queue.len()),
            self.history,
            held,
            limit,
        ) {
            StoreFate::Append => {
                if let Some(queue) = queue {
                    queue.push_back(sample);
                }
            }
            StoreFate::ReplaceOldest => {
                if let Some(queue) = queue {
                    queue.pop_front();
                    queue.push_back(sample);
                }
            }
            StoreFate::NewRing => {
                rings.insert(key, VecDeque::from([sample]));
            }
            // Upstream logs and drops. Dropping is the observable half, and it
            // is the half a test can see.
            StoreFate::Drop => {}
        }
    }
}

/// The owned side: the two declarations plus the shared ring.
struct PubCacheState {
    /// Held so the ring's lifetime is the CACHE HANDLE's, not the last
    /// callback's. Both trampolines own their own clone, so this one is never
    /// read — dropping it would leave the ring alive purely by the accident of
    /// which declaration is torn down last, which is not a lifetime anyone
    /// could reason about.
    _core: Arc<CacheCore>,
    /// Its subscriber, on the publication's key, whose record keeps the key the cache answers
    /// for ([`ze_publication_cache_keyexpr`]).
    sub: crate::abi::z_owned_subscriber_t,
    qbl: crate::abi::z_owned_queryable_t,
}

impl Drop for PubCacheState {
    fn drop(&mut self) {
        // Undeclare through the SAME entry points a C program would use, so a
        // cache teardown and a hand-rolled one take one path.
        let mut moved_sub = crate::abi::z_moved_subscriber_t {
            _this: std::mem::replace(
                &mut self.sub,
                crate::abi::z_owned_subscriber_t::null_value(),
            ),
        };
        // SAFETY: `moved_sub` holds this cache's own live subscriber, moved out
        // exactly once by the `replace` above.
        unsafe { crate::sub::z_subscriber_drop(&mut moved_sub) };
        let mut moved_qbl = crate::abi::z_moved_queryable_t {
            _this: std::mem::replace(&mut self.qbl, crate::abi::z_owned_queryable_t::null_value()),
        };
        // SAFETY: as above, for the queryable.
        unsafe { crate::query::z_queryable_drop(&mut moved_qbl) };
    }
}

impl Background for PubCacheState {
    fn background(mut self) {
        let sub = std::mem::replace(
            &mut self.sub,
            crate::abi::z_owned_subscriber_t::null_value(),
        );
        let qbl = std::mem::replace(&mut self.qbl, crate::abi::z_owned_queryable_t::null_value());
        // SAFETY: this cache's own subscriber and queryable, each moved out once.
        unsafe {
            leave::<crate::sub::SubscriberState>(sub.handle);
            leave::<crate::query::QueryableState>(qbl.handle);
        }
    }
}

/// Read the state behind a loaned publication cache.
///
/// # Safety
/// `this_` must be null or a valid loaned cache whose handle slot holds a live
/// `PubCacheState` pointer.
unsafe fn pub_cache_state<'a>(
    this_: *const ze_loaned_publication_cache_t,
) -> Option<&'a PubCacheState> {
    if this_.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*this_).handle };
    if handle.is_null() {
        return None;
    }
    // SAFETY: as above — a live `Box<PubCacheState>` this crate leaked.
    Some(unsafe { &*(handle as *const PubCacheState) })
}

/// The cache's SUBSCRIBER callback, as a C trampoline over an `Arc<CacheCore>`.
///
/// # Safety
/// Called by the subscriber plane with a valid loaned sample and this cache's
/// own context pointer.
unsafe extern "C" fn cache_on_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
    if sample.is_null() || context.is_null() {
        return;
    }
    // SAFETY: `context` is the `Arc<CacheCore>` raw pointer this file installed;
    // borrowed, never consumed — the drop callback owns the release.
    let core = unsafe { &*(context as *const CacheCore) };
    // SAFETY: the caller's contract, for every accessor below.
    let stored = unsafe {
        let ke = crate::sample::z_sample_keyexpr(sample);
        let Some(keyexpr) = keyexpr_str(ke) else {
            return;
        };
        let payload = crate::sample::z_sample_payload(sample);
        let mut owned_slice = crate::abi::z_owned_slice_t::null_value();
        let body = if crate::bytes::z_bytes_to_slice(payload, &mut owned_slice) == Z_OK {
            let loaned = crate::slice::z_slice_loan(&owned_slice);
            let data = crate::slice::z_slice_data(loaned);
            let len = crate::slice::z_slice_len(loaned);
            let out = if data.is_null() || len == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(data, len).to_vec()
            };
            let mut moved = crate::abi::z_moved_slice_t { _this: owned_slice };
            crate::slice::z_slice_drop(&mut moved);
            out
        } else {
            Vec::new()
        };
        let attachment_ptr = crate::sample::z_sample_attachment(sample);
        let attachment = if attachment_ptr.is_null() {
            None
        } else {
            let mut att_slice = crate::abi::z_owned_slice_t::null_value();
            if crate::bytes::z_bytes_to_slice(attachment_ptr, &mut att_slice) == Z_OK {
                let loaned = crate::slice::z_slice_loan(&att_slice);
                let data = crate::slice::z_slice_data(loaned);
                let len = crate::slice::z_slice_len(loaned);
                let out = if data.is_null() || len == 0 {
                    None
                } else {
                    Some(std::slice::from_raw_parts(data, len).to_vec())
                };
                let mut moved = crate::abi::z_moved_slice_t { _this: att_slice };
                crate::slice::z_slice_drop(&mut moved);
                out
            } else {
                None
            }
        };
        let ts_ptr = crate::sample::z_sample_timestamp(sample);
        let timestamp = if ts_ptr.is_null() {
            None
        } else {
            Some(std::ptr::read(ts_ptr))
        };
        CachedSample {
            keyexpr: keyexpr.to_owned(),
            payload: body,
            kind: crate::sample::z_sample_kind(sample),
            attachment,
            timestamp,
        }
    };
    core.store(stored);
}

/// Release the `Arc<CacheCore>` a trampoline context holds.
///
/// # Safety
/// `context` must be a pointer produced by `Arc::into_raw` on an
/// `Arc<CacheCore>`, released exactly once.
unsafe extern "C" fn cache_context_drop(context: *mut c_void) {
    if context.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    drop(unsafe { Arc::from_raw(context as *const CacheCore) });
}

/// The cache's QUERYABLE callback: reply from the rings.
///
/// # Safety
/// Called by the queryable plane with a valid loaned query and this cache's own
/// context pointer.
unsafe extern "C" fn cache_on_query(query: *mut z_loaned_query_t, context: *mut c_void) {
    if query.is_null() || context.is_null() {
        return;
    }
    // SAFETY: as `cache_on_sample`.
    let core = unsafe { &*(context as *const CacheCore) };
    // SAFETY: the caller's contract.
    let Some(query_ke) = (unsafe { keyexpr_str(crate::query::z_query_keyexpr(query)) }) else {
        return;
    };
    let query_ke = query_ke.to_owned();
    // SAFETY: `query` is the loaned query this callback was handed.
    let time_range = unsafe { query_time_range(query) };
    let rings = core.rings.lock();
    // Upstream branches on the LITERAL presence of `*`, not on "is this a
    // pattern" — reproduced rather than improved, because a difference from
    // upstream here is exactly the defect this family exists to avoid.
    let exact = !query_ke.contains('*');
    for (key, queue) in rings.iter() {
        let matches = if exact {
            key == &query_ke
        } else {
            wz_session_core::keyexpr_match::keyexpr_intersects(&query_ke, key)
        };
        if !matches {
            continue;
        }
        for sample in queue {
            // Upstream filters only when the query has a range it can read AND the
            // sample has a timestamp (`publication_cache.rs:321-325`); a sample
            // without one is replied to every query.
            if let (Some(range), Some(timestamp)) = (&time_range, &sample.timestamp) {
                if !contains_ntp64(range, timestamp._time) {
                    continue;
                }
            }
            // SAFETY: every pointer below is built here and valid for the call.
            unsafe { reply_cached(query, sample) };
        }
    }
}

/// The `_time` range a query carries, resolved against the moment it is answered.
///
/// # Safety
/// `query` must be a valid loaned query.
unsafe fn query_time_range(query: *const z_loaned_query_t) -> Option<TimeRange<SystemTime>> {
    let mut parameters = crate::abi::z_view_string_t::null_value();
    // SAFETY: the caller's contract; `parameters` is a writable view.
    unsafe { crate::query::z_query_parameters(query, &mut parameters) };
    // SAFETY: `parameters` was just written and lives to the end of this call.
    let loaned = unsafe { crate::string::z_view_string_loan(&parameters) };
    // SAFETY: as above.
    let bytes = unsafe { crate::string::loaned_string_bytes(loaned) }?;
    of_parameters(std::str::from_utf8(bytes).ok()?, SystemTime::now())
}

/// Reply one cached sample to `query`, reproducing its kind, attachment and
/// timestamp.
///
/// # Safety
/// `query` must be a valid loaned query.
unsafe fn reply_cached(query: *const z_loaned_query_t, sample: &CachedSample) {
    let mut view = crate::abi::z_view_keyexpr_t::null_value();
    // SAFETY: the string is a canonical keyexpr this cache stored from a live
    // sample, and the view borrows it for exactly the calls below.
    if unsafe {
        crate::keyexpr::z_view_keyexpr_from_substr(
            &mut view,
            sample.keyexpr.as_ptr() as *const std::ffi::c_char,
            sample.keyexpr.len(),
        )
    } != Z_OK
    {
        return;
    }
    // SAFETY: `view` was just initialised.
    let ke = unsafe { crate::keyexpr::z_view_keyexpr_loan(&view) };

    let mut attachment = z_owned_bytes_t::null_value();
    let attachment_ptr: *mut z_moved_bytes_t = match &sample.attachment {
        Some(bytes) => {
            // SAFETY: `bytes` is live for this call.
            unsafe {
                crate::bytes::z_bytes_copy_from_buf(&mut attachment, bytes.as_ptr(), bytes.len())
            };
            &mut crate::abi::z_moved_bytes_t { _this: attachment } as *mut _
        }
        None => std::ptr::null_mut(),
    };
    let timestamp_ptr = match &sample.timestamp {
        Some(ts) => ts as *const _ as *mut crate::timestamp::z_timestamp_t,
        None => std::ptr::null_mut(),
    };

    if sample.kind == crate::abi::Z_SAMPLE_KIND_DELETE {
        // SAFETY: `z_query_reply_del_options_default` assigns the WHOLE struct, so
        // the uninitialised slot is fully written before any field is read.
        let mut opts = unsafe {
            let mut slot =
                std::mem::MaybeUninit::<crate::query::z_query_reply_del_options_t>::uninit();
            crate::query::z_query_reply_del_options_default(slot.as_mut_ptr());
            slot.assume_init()
        };
        opts.timestamp = timestamp_ptr;
        opts.attachment = attachment_ptr;
        // SAFETY: all pointers are live for this call.
        unsafe { crate::query::z_query_reply_del(query, ke, &mut opts) };
        return;
    }

    let mut payload = z_owned_bytes_t::null_value();
    // SAFETY: `sample.payload` is live for this call.
    unsafe {
        crate::bytes::z_bytes_copy_from_buf(
            &mut payload,
            sample.payload.as_ptr(),
            sample.payload.len(),
        )
    };
    let mut moved_payload = z_moved_bytes_t { _this: payload };
    // SAFETY: as the del twin — the default writer assigns the whole struct.
    let mut opts = unsafe {
        let mut slot = std::mem::MaybeUninit::<crate::query::z_query_reply_options_t>::uninit();
        crate::query::z_query_reply_options_default(slot.as_mut_ptr());
        slot.assume_init()
    };
    opts.timestamp = timestamp_ptr;
    opts.attachment = attachment_ptr;
    // SAFETY: all pointers are live for this call; the payload is CONSUMED by
    // `z_query_reply` on every path, which is why it is built per reply.
    unsafe { crate::query::z_query_reply(query, ke, &mut moved_payload, &mut opts) };
}

/// Whether the session `session` stamps what it publishes, which a publication cache needs: it
/// answers a query's `_time` range by the stamps its samples carry. It is the node clock the
/// engine's place holds, which stamps the session's own publications, as the advanced publisher
/// reads it; `Err(Z_ENULL)` for a handle that is not there.
///
/// # Safety
/// `session` must be null or a live loaned session.
#[cfg(feature = "os-host")]
unsafe fn session_stamps(session: *const z_loaned_session_t) -> Result<bool, ZResult> {
    // SAFETY: the caller's contract.
    let held = unsafe { crate::session::session_handle(session) }.ok_or(Z_ENULL)?;
    Ok(held.engine().node_clock().view().is_stamping())
}

/// Declare a publication cache (zenoh-c `ze_declare_publication_cache`,
/// `zenoh_commons.h:6101-6105`).
///
/// # Safety
/// `session` must be a valid loaned session; `pub_cache` must be valid and
/// writable; `key_expr` must be a valid loaned keyexpr; `options` must be null or
/// a valid options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_declare_publication_cache(
    session: *const z_loaned_session_t,
    pub_cache: *mut ze_owned_publication_cache_t,
    key_expr: *const z_loaned_keyexpr_t,
    options: *mut ze_publication_cache_options_t,
) -> ZResult {
    guarded(|| {
        if pub_cache.is_null() {
            return Z_ENULL;
        }
        // The gravestone contract, written before any fallible work.
        // SAFETY: the caller's contract.
        unsafe { *pub_cache = ze_owned_publication_cache_t::null_value() };

        // SAFETY: the caller's contract.
        let Some(ke) = (unsafe { keyexpr_str(key_expr) }) else {
            return Z_ENULL;
        };

        // SAFETY: the caller's contract for the options struct.
        let (suffix, queryable_origin, queryable_complete, history, resources_limit) =
            unsafe { publication_cache_params(options) };
        // A suffix makes a key of its own here, in the form `z_keyexpr_join` makes of the two.
        let queryable_ke = match &suffix {
            Some(s) => match crate::keyexpr::canonize(&format!("{ke}/{s}")) {
                Ok(joined) => joined,
                Err(code) => return code,
            },
            None => ke.to_owned(),
        };
        // A cache stamps nothing itself and answers time-range queries by the
        // stamps its samples carry, so upstream refuses a session that holds no
        // clock: `PublicationCache` fails `conf.session.hlc().is_none()` with
        // "the 'timestamping' setting must be enabled", which zenoh-c reports as
        // `Z_EGENERIC` (`zenoh-ext/src/publication_cache.rs` @
        // `if conf.session.hlc().is_none() {`). Refused here, before anything is
        // declared, so the caller is left holding the gravestone written above.
        // SAFETY: the caller's contract.
        match unsafe { session_stamps(session) } {
            Ok(true) => {}
            Ok(false) => return Z_EGENERIC,
            Err(code) => return code,
        }

        let core = Arc::new(CacheCore {
            rings: Mutex::new(HashMap::new()),
            // Upstream keeps the last sample of a history of 0: its queue lets go of
            // the oldest before it takes the new one, which finds none to let go of.
            history: history.max(1),
            resources_limit,
            queryable_suffix: suffix,
        });

        // The SUBSCRIBER: session-local, because the cache stores what THIS
        // session publishes (`publication_cache.rs:220-223`).
        let mut sub_closure = z_owned_closure_sample_t::from_parts(
            Arc::into_raw(core.clone()) as *mut c_void,
            Some(cache_on_sample),
        );
        sub_closure.drop = Some(cache_context_drop);
        let mut moved_sub_closure = z_moved_closure_sample_t { _this: sub_closure };
        // SAFETY: the default writer assigns the whole struct.
        let mut sub_opts = unsafe {
            let mut slot = std::mem::MaybeUninit::<crate::sub::z_subscriber_options_t>::uninit();
            crate::sub::z_subscriber_options_default(slot.as_mut_ptr());
            slot.assume_init()
        };
        sub_opts.allowed_origin = crate::publisher::ZC_LOCALITY_SESSION_LOCAL;
        let mut sub = crate::abi::z_owned_subscriber_t::null_value();
        // SAFETY: the caller's session handle, plus locals built here.
        let rc = unsafe {
            crate::sub::z_declare_subscriber(
                session,
                &mut sub,
                key_expr,
                &mut moved_sub_closure,
                &mut sub_opts,
            )
        };
        if rc != Z_OK {
            return rc;
        }

        // The QUERYABLE, on `key_expr[/suffix]`.
        let mut view = crate::abi::z_view_keyexpr_t::null_value();
        // SAFETY: `queryable_ke` is live across the declare below, and a key already.
        unsafe {
            crate::keyexpr::z_view_keyexpr_from_substr_unchecked(
                &mut view,
                queryable_ke.as_ptr() as *const std::ffi::c_char,
                queryable_ke.len(),
            )
        };
        let mut qbl_closure = crate::abi::z_owned_closure_query_t::from_parts(
            Arc::into_raw(core.clone()) as *mut c_void,
            Some(cache_on_query),
        );
        qbl_closure.drop = Some(cache_context_drop);
        let mut moved_qbl_closure = crate::abi::z_moved_closure_query_t { _this: qbl_closure };
        // SAFETY: the default writer assigns the whole struct.
        let mut qbl_opts = unsafe {
            let mut slot = std::mem::MaybeUninit::<crate::query::z_queryable_options_t>::uninit();
            crate::query::z_queryable_options_default(slot.as_mut_ptr());
            slot.assume_init()
        };
        qbl_opts.complete = queryable_complete;
        qbl_opts.allowed_origin = queryable_origin;
        let mut qbl = crate::abi::z_owned_queryable_t::null_value();
        // SAFETY: locals built here plus the caller's session handle.
        let rc = unsafe {
            crate::query::z_declare_queryable(
                session,
                &mut qbl,
                crate::keyexpr::z_view_keyexpr_loan(&view),
                &mut moved_qbl_closure,
                &mut qbl_opts,
            )
        };
        if rc != Z_OK {
            // The subscriber already landed; tear it down rather than leaking a
            // half-declared cache the caller has no handle to.
            let mut moved = crate::abi::z_moved_subscriber_t { _this: sub };
            // SAFETY: `sub` is this call's own live subscriber.
            unsafe { crate::sub::z_subscriber_drop(&mut moved) };
            return rc;
        }

        let state = Box::new(PubCacheState {
            _core: core,
            sub,
            qbl,
        });
        // SAFETY: `pub_cache` was checked non-null above.
        unsafe { (*pub_cache).handle = Box::into_raw(state) as Handle };
        Z_OK
    })
}

/// Read a `ze_publication_cache_options_t`, or upstream's defaults for NULL.
///
/// # Safety
/// `options` must be null or a valid options struct.
unsafe fn publication_cache_params(
    options: *const ze_publication_cache_options_t,
) -> (Option<String>, zc_locality_t, bool, usize, usize) {
    if options.is_null() {
        return (None, zc_locality_default(), false, 1, 0);
    }
    // SAFETY: the caller's contract, for every read below.
    unsafe {
        let suffix = keyexpr_str((*options).queryable_suffix).map(|s| s.to_owned());
        (
            suffix,
            (*options).queryable_origin,
            (*options).queryable_complete,
            (*options).history,
            (*options).resources_limit,
        )
    }
}

/// Declare a publication cache the C side never holds (zenoh-c
/// `ze_declare_background_publication_cache`).
///
/// Its subscriber and its queryable are left to the session, as a background subscriber and
/// queryable are, so the cache lives until the session closes.
///
/// # Safety
/// As [`ze_declare_publication_cache`], minus the out-parameter.
#[no_mangle]
pub unsafe extern "C" fn ze_declare_background_publication_cache(
    session: *const z_loaned_session_t,
    key_expr: *const z_loaned_keyexpr_t,
    options: *mut ze_publication_cache_options_t,
) -> ZResult {
    let mut owned = ze_owned_publication_cache_t::null_value();
    // SAFETY: the caller's contract, delegated; the local is what the owned door wrote, handed on.
    unsafe {
        let code = ze_declare_publication_cache(session, &mut owned, key_expr, options);
        leave::<PubCacheState>(owned.handle);
        code
    }
}

/// The keyexpr this cache was declared under (zenoh-c
/// `ze_publication_cache_keyexpr`). This is the PUBLICATION keyexpr, not the
/// queryable's suffixed form — upstream returns `pub_key_expr`.
///
/// # Safety
/// `this_` must be null or a valid loaned cache.
#[no_mangle]
pub unsafe extern "C" fn ze_publication_cache_keyexpr(
    this_: *const ze_loaned_publication_cache_t,
) -> *const z_loaned_keyexpr_t {
    guard_val(std::ptr::null(), || {
        // SAFETY: the caller's contract, delegated.
        match unsafe { pub_cache_state(this_) } {
            // SAFETY: the cache's own subscriber, live while the cache is.
            Some(state) => unsafe {
                crate::sub::z_subscriber_keyexpr(crate::sub::z_subscriber_loan(&state.sub))
            },
            None => std::ptr::null(),
        }
    })
}

/// Borrow a publication cache (zenoh-c `ze_publication_cache_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned cache.
#[no_mangle]
pub unsafe extern "C" fn ze_publication_cache_loan(
    this_: *const ze_owned_publication_cache_t,
) -> *const ze_loaned_publication_cache_t {
    this_ as *const ze_loaned_publication_cache_t
}

/// Gravestone a publication cache (zenoh-c `ze_internal_publication_cache_null`).
///
/// # Safety
/// `this_` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn ze_internal_publication_cache_null(
    this_: *mut ze_owned_publication_cache_t,
) {
    if this_.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    unsafe { *this_ = ze_owned_publication_cache_t::null_value() };
}

/// Is this cache live (zenoh-c `ze_internal_publication_cache_check`)?
///
/// # Safety
/// `this_` must be null or a valid owned cache.
#[no_mangle]
pub unsafe extern "C" fn ze_internal_publication_cache_check(
    this_: *const ze_owned_publication_cache_t,
) -> bool {
    if this_.is_null() {
        return false;
    }
    // SAFETY: the caller's contract.
    !unsafe { (*this_).handle }.is_null()
}

/// Undeclare a publication cache (zenoh-c `ze_undeclare_publication_cache`).
///
/// # Safety
/// `this_` must be null or a valid moved cache.
#[no_mangle]
pub unsafe extern "C" fn ze_undeclare_publication_cache(
    this_: *mut ze_moved_publication_cache_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract; a live handle is a leaked `Box<PubCacheState>`.
        unsafe {
            crate::abi::retire(this_, |v| {
                drop(Box::from_raw(v.handle as *mut PubCacheState))
            })
        };
        Z_OK
    })
}

/// Drop a publication cache (zenoh-c `ze_publication_cache_drop`) — undeclare,
/// discarding the result, exactly as upstream defines it.
///
/// # Safety
/// As [`ze_undeclare_publication_cache`].
#[no_mangle]
pub unsafe extern "C" fn ze_publication_cache_drop(this_: *mut ze_moved_publication_cache_t) {
    crate::abi::owned_row!(
        drop ze_owned_publication_cache_t,
        ze_moved_publication_cache_t,
        ze_internal_publication_cache_null,
        ze_internal_publication_cache_check,
        ze_publication_cache_drop,
    );
    // SAFETY: the caller's contract, delegated.
    let _ = unsafe { ze_undeclare_publication_cache(this_) };
}

// ── The querying subscriber ───────────────────────────────────────────────────

/// The owned side: the subscriber, plus what a later
/// [`ze_querying_subscriber_get`] needs to issue another query.
struct QueryingSubState {
    /// The live subscriber, whose record keeps the key a get with no selector of its own asks on.
    sub: crate::abi::z_owned_subscriber_t,
    /// The user callback and the merge in front of it, shared between the live
    /// subscriber and every query's reply forwarding. `Arc` because all of them
    /// reach it and none owns it.
    fetching: Arc<Fetching>,
    session: *const z_loaned_session_t,
}

// SAFETY: `session` is a borrowed loaned-session pointer whose target outlives
// this state by the C contract (a session must not be closed while a subscriber
// declared on it is live), and every other field is already Send + Sync.
unsafe impl Send for QueryingSubState {}
// SAFETY: as above — the state is only ever read through a shared reference.
unsafe impl Sync for QueryingSubState {}

impl Drop for QueryingSubState {
    fn drop(&mut self) {
        let mut moved = crate::abi::z_moved_subscriber_t {
            _this: std::mem::replace(
                &mut self.sub,
                crate::abi::z_owned_subscriber_t::null_value(),
            ),
        };
        // SAFETY: this state's own live subscriber, moved out exactly once.
        unsafe { crate::sub::z_subscriber_drop(&mut moved) };
    }
}

impl Background for QueryingSubState {
    fn background(mut self) {
        let sub = std::mem::replace(
            &mut self.sub,
            crate::abi::z_owned_subscriber_t::null_value(),
        );
        // SAFETY: this state's own live subscriber, moved out exactly once.
        unsafe { leave::<crate::sub::SubscriberState>(sub.handle) };
    }
}

/// Read the state behind a loaned querying subscriber.
///
/// # Safety
/// `this_` must be null or a valid loaned querying subscriber whose handle slot
/// holds a live `QueryingSubState` pointer.
unsafe fn querying_sub_state<'a>(
    this_: *const ze_loaned_querying_subscriber_t,
) -> Option<&'a QueryingSubState> {
    if this_.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*this_).handle };
    if handle.is_null() {
        return None;
    }
    // SAFETY: as above.
    Some(unsafe { &*(handle as *const QueryingSubState) })
}

/// Park one OK reply's sample in the merge. Nothing reaches the user's callback
/// on arrival; the samples go out when the last query in flight has ended.
///
/// # Safety
/// Called by the get plane with a valid loaned reply and an `Arc<Fetching>` raw
/// pointer as context.
unsafe extern "C" fn forward_reply_to_sample(
    reply: *mut crate::abi::z_loaned_reply_t,
    context: *mut c_void,
) {
    if reply.is_null() || context.is_null() {
        return;
    }
    // SAFETY: the context is the `Arc<Fetching>` pointer installed below;
    // borrowed for this call only.
    let fetching = unsafe { &*(context as *const Fetching) };
    // SAFETY: the caller's contract.
    if !unsafe { crate::get::z_reply_is_ok(reply) } {
        return;
    }
    // SAFETY: as above.
    let sample = unsafe { crate::get::z_reply_ok_mut(reply) };
    if sample.is_null() {
        return;
    }
    // SAFETY: a sample this crate's get plane handed to a callback.
    unsafe { fetching.reply(sample) };
}

/// A query has ended: lower the count of queries in flight, which delivers the
/// parked samples if it was the last, and release the `Arc<Fetching>` its reply
/// context holds.
///
/// This is the reply closure's `drop`, which the get plane runs once when the
/// query is over (and on every path that consumes the closure without issuing it),
/// so it is the one place a `begin_fetch` is paid back.
///
/// # Safety
/// `context` must come from `Arc::into_raw` on an `Arc<Fetching>`, released once.
unsafe extern "C" fn fetch_context_drop(context: *mut c_void) {
    if context.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    let fetching = unsafe { Arc::from_raw(context as *const Fetching) };
    fetching.end_fetch();
}

/// Release the `Arc<Fetching>` the LIVE subscription's closure context holds. It
/// does not touch the count: a subscription ending is not a query ending.
///
/// # Safety
/// `context` must come from `Arc::into_raw` on an `Arc<Fetching>`, released once.
unsafe extern "C" fn live_context_drop(context: *mut c_void) {
    if context.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    drop(unsafe { Arc::from_raw(context as *const Fetching) });
}

/// Issue one query whose OK replies are parked in `fetching`.
///
/// The caller has ALREADY called [`Fetching::begin_fetch`]: upstream raises the
/// count before the live subscriber is declared, not when the query leaves, and
/// the closure built here pays it back when the query ends, on every path.
///
/// # Safety
/// `session` and `selector` must be valid; `options` must be null or valid.
unsafe fn issue_forwarding_get(
    session: *const z_loaned_session_t,
    selector: *const z_loaned_keyexpr_t,
    fetching: &Arc<Fetching>,
    options: *mut crate::get::z_get_options_t,
) -> ZResult {
    let mut closure = crate::abi::z_owned_closure_reply_t::from_parts(
        Arc::into_raw(fetching.clone()) as *mut c_void,
        Some(forward_reply_to_sample),
    );
    closure.drop = Some(fetch_context_drop);
    let mut moved = crate::abi::z_moved_closure_reply_t { _this: closure };
    // SAFETY: the caller's contract plus the locals built here.
    unsafe { crate::get::z_get(session, selector, std::ptr::null(), &mut moved, options) }
}

/// Declare a querying subscriber (zenoh-c `ze_declare_querying_subscriber`,
/// `zenoh_commons.h:6120-6125`).
///
/// # Safety
/// `session` must be a valid loaned session; `querying_subscriber` must be valid
/// and writable; `key_expr` must be a valid loaned keyexpr; `callback` must be a
/// valid moved closure; `options` must be null or a valid options struct.
#[no_mangle]
pub unsafe extern "C" fn ze_declare_querying_subscriber(
    session: *const z_loaned_session_t,
    querying_subscriber: *mut ze_owned_querying_subscriber_t,
    key_expr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut ze_querying_subscriber_options_t,
) -> ZResult {
    guarded(|| {
        // Consume the moved closure FIRST, as every declare in this crate does:
        // from here the `CClosure` owns the C `drop(context)` responsibility, so
        // an early return still frees the caller's context.
        // SAFETY: the caller's contract.
        let taken = unsafe { crate::sub::CClosure::take(callback) };
        let (Some(user), false) = (taken, querying_subscriber.is_null()) else {
            return Z_ENULL;
        };
        // SAFETY: the caller's contract.
        unsafe { *querying_subscriber = ze_owned_querying_subscriber_t::null_value() };
        // The id live samples that carry no timestamp are stamped with.
        // SAFETY: the caller's contract.
        let zid = unsafe { crate::zid::z_info_zid(session) }.id;
        let fetching = Arc::new(Fetching::new(user, zid));

        // SAFETY: the caller's contract.
        if unsafe { keyexpr_str(key_expr) }.is_none() {
            return Z_ENULL;
        }

        // Upstream raises the count of queries in flight BEFORE it declares the
        // subscriber (`register_handler`, then `declare_subscriber`), so a sample
        // that lands between the two already waits for the initial query.
        fetching.begin_fetch();

        // The LIVE half: an ordinary subscriber carrying the caller's origin.
        let mut sub_closure = z_owned_closure_sample_t::from_parts(
            Arc::into_raw(fetching.clone()) as *mut c_void,
            Some(forward_sample),
        );
        sub_closure.drop = Some(live_context_drop);
        let mut moved_sub_closure = z_moved_closure_sample_t { _this: sub_closure };
        // SAFETY: the default writer assigns the whole struct.
        let mut sub_opts = unsafe {
            let mut slot = std::mem::MaybeUninit::<crate::sub::z_subscriber_options_t>::uninit();
            crate::sub::z_subscriber_options_default(slot.as_mut_ptr());
            slot.assume_init()
        };
        // SAFETY: the caller's contract for the options struct.
        if !options.is_null() {
            sub_opts.allowed_origin = unsafe { (*options).allowed_origin };
        }
        let mut sub = crate::abi::z_owned_subscriber_t::null_value();
        // SAFETY: the caller's session handle plus locals built here.
        let rc = unsafe {
            crate::sub::z_declare_subscriber(
                session,
                &mut sub,
                key_expr,
                &mut moved_sub_closure,
                &mut sub_opts,
            )
        };
        if rc != Z_OK {
            // No query will pay the count back, so pay it here.
            fetching.end_fetch();
            return rc;
        }

        let handle = Box::into_raw(Box::new(QueryingSubState {
            sub,
            fetching: fetching.clone(),
            session,
        }));
        // SAFETY: checked non-null above.
        unsafe { (*querying_subscriber).handle = handle as Handle };

        // The HISTORY half, issued AFTER the subscriber is live so a sample
        // published between the two is not lost. Upstream orders it the same way.
        // SAFETY: the pointers are the caller's plus this call's own state.
        let selector = unsafe { querying_selector(options) }.unwrap_or(key_expr);
        let mut get_opts = unsafe { querying_get_options(options) };
        // SAFETY: as above. The count was raised before the subscriber was declared,
        // and the closure built here lowers it when the query ends.
        let _ = unsafe { issue_forwarding_get(session, selector, &fetching, &mut get_opts) };
        Z_OK
    })
}

/// A live sample: the user's callback when no query is in flight, the merge when
/// one is.
///
/// # Safety
/// Called by the subscriber plane with a valid loaned sample and an
/// `Arc<Fetching>` raw pointer as context.
unsafe extern "C" fn forward_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
    if sample.is_null() || context.is_null() {
        return;
    }
    // SAFETY: as `forward_reply_to_sample`.
    let fetching = unsafe { &*(context as *const Fetching) };
    // SAFETY: the sample is the one the subscriber plane handed this callback.
    unsafe { fetching.live(sample.cast_mut()) };
}

/// The query selector an options struct names, or `None` for "the subscriber's
/// own keyexpr".
///
/// # Safety
/// `options` must be null or valid.
unsafe fn querying_selector(
    options: *const ze_querying_subscriber_options_t,
) -> Option<*const z_loaned_keyexpr_t> {
    if options.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let selector = unsafe { (*options).query_selector };
    if selector.is_null() {
        None
    } else {
        Some(selector)
    }
}

/// Fold the query half of a `ze_querying_subscriber_options_t` into a
/// `z_get_options_t`.
///
/// # Safety
/// `options` must be null or valid.
unsafe fn querying_get_options(
    options: *const ze_querying_subscriber_options_t,
) -> crate::get::z_get_options_t {
    // SAFETY: the default writer assigns the whole struct.
    let mut out = unsafe {
        let mut slot = std::mem::MaybeUninit::<crate::get::z_get_options_t>::uninit();
        crate::get::z_get_options_default(slot.as_mut_ptr());
        slot.assume_init()
    };
    // The querying subscriber's query is not an ordinary get's: its builder defaults to NO
    // consolidation (`subscriber_ext.rs`, `.querying()`, `ConsolidationMode::None`), so that a
    // publication cache answers with its whole history and not the latest value per key. A
    // program that passes no options at all (`z_int_pub_cache_query_sub_test`) is owed that.
    out.consolidation = crate::get::z_query_consolidation_none();
    if options.is_null() {
        return out;
    }
    // SAFETY: the caller's contract, for every read below.
    unsafe {
        out.target = (*options).query_target;
        // Read FIELD-WISE: `z_query_consolidation_t` is not `Copy`, and this
        // struct is borrowed through a raw pointer the caller still owns.
        out.consolidation = crate::get::z_query_consolidation_t {
            mode: (*options).query_consolidation.mode,
        };
        out.accept_replies = (*options).query_accept_replies;
        // Upstream leaves the builder's own default in place for 0
        // (`querying_subscriber.rs:112-114`), so 0 must NOT be written through
        // as a zero timeout — that would be an immediate expiry, not a default.
        if (*options).query_timeout_ms != 0 {
            out.timeout_ms = (*options).query_timeout_ms;
        }
    }
    out
}

/// Declare a querying subscriber the C side never holds (zenoh-c
/// `ze_declare_background_querying_subscriber`).
///
/// # Safety
/// As [`ze_declare_querying_subscriber`], minus the out-parameter.
#[no_mangle]
pub unsafe extern "C" fn ze_declare_background_querying_subscriber(
    session: *const z_loaned_session_t,
    key_expr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut ze_querying_subscriber_options_t,
) -> ZResult {
    let mut owned = ze_owned_querying_subscriber_t::null_value();
    // SAFETY: the caller's contract, delegated; the local is what the owned door wrote, handed on.
    unsafe {
        let code = ze_declare_querying_subscriber(session, &mut owned, key_expr, callback, options);
        leave::<QueryingSubState>(owned.handle);
        code
    }
}

/// Issue an ADDITIONAL query on `selector`, merging its replies into the
/// subscriber's callback (zenoh-c `ze_querying_subscriber_get`).
///
/// # Safety
/// `this_` must be null or a valid loaned querying subscriber; `selector` must be
/// null or a valid loaned keyexpr; `options` must be null or a valid get-options
/// struct.
#[no_mangle]
pub unsafe extern "C" fn ze_querying_subscriber_get(
    this_: *const ze_loaned_querying_subscriber_t,
    selector: *const z_loaned_keyexpr_t,
    options: *mut crate::get::z_get_options_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract, delegated.
        let Some(state) = (unsafe { querying_sub_state(this_) }) else {
            // SAFETY: the caller's contract.
            unsafe { crate::get::let_go_of_options(options) };
            return Z_ENULL;
        };
        let target = if selector.is_null() {
            // SAFETY: the subscriber's own, live while the state is.
            unsafe { crate::sub::z_subscriber_keyexpr(crate::sub::z_subscriber_loan(&state.sub)) }
        } else {
            selector
        };
        if target.is_null() {
            // SAFETY: the caller's contract.
            unsafe { crate::get::let_go_of_options(options) };
            return Z_ENULL;
        }
        // A NULL options is upstream's "defaults", and the borrowed struct must
        // not be mutated, so the default is materialised locally.
        let mut local_opts;
        let opts = if options.is_null() {
            // SAFETY: the default writer assigns the whole struct.
            local_opts = unsafe {
                let mut slot = std::mem::MaybeUninit::<crate::get::z_get_options_t>::uninit();
                crate::get::z_get_options_default(slot.as_mut_ptr());
                slot.assume_init()
            };
            &mut local_opts as *mut _
        } else {
            options
        };
        // Raised before the query leaves, as upstream's `register_handler` does; the
        // query's reply closure lowers it when the query ends.
        state.fetching.begin_fetch();
        // SAFETY: the caller's contract plus this state's own session pointer.
        unsafe { issue_forwarding_get(state.session, target, &state.fetching, opts) }
    })
}

/// Borrow a querying subscriber (zenoh-c `ze_querying_subscriber_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned querying subscriber.
#[no_mangle]
pub unsafe extern "C" fn ze_querying_subscriber_loan(
    this_: *const ze_owned_querying_subscriber_t,
) -> *const ze_loaned_querying_subscriber_t {
    this_ as *const ze_loaned_querying_subscriber_t
}

/// Gravestone a querying subscriber (zenoh-c
/// `ze_internal_querying_subscriber_null`).
///
/// # Safety
/// `this_` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn ze_internal_querying_subscriber_null(
    this_: *mut ze_owned_querying_subscriber_t,
) {
    if this_.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    unsafe { *this_ = ze_owned_querying_subscriber_t::null_value() };
}

/// Is this querying subscriber live (zenoh-c
/// `ze_internal_querying_subscriber_check`)?
///
/// # Safety
/// `this_` must be null or a valid owned querying subscriber.
#[no_mangle]
pub unsafe extern "C" fn ze_internal_querying_subscriber_check(
    this_: *const ze_owned_querying_subscriber_t,
) -> bool {
    if this_.is_null() {
        return false;
    }
    // SAFETY: the caller's contract.
    !unsafe { (*this_).handle }.is_null()
}

/// Undeclare a querying subscriber (zenoh-c
/// `ze_undeclare_querying_subscriber`).
///
/// # Safety
/// `this_` must be null or a valid moved querying subscriber.
#[no_mangle]
pub unsafe extern "C" fn ze_undeclare_querying_subscriber(
    this_: *mut ze_moved_querying_subscriber_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract; a live handle is a leaked `Box<QueryingSubState>`.
        unsafe {
            crate::abi::retire(this_, |v| {
                drop(Box::from_raw(v.handle as *mut QueryingSubState))
            })
        };
        Z_OK
    })
}

/// Drop a querying subscriber (zenoh-c `ze_querying_subscriber_drop`).
///
/// # Safety
/// As [`ze_undeclare_querying_subscriber`].
#[no_mangle]
pub unsafe extern "C" fn ze_querying_subscriber_drop(this_: *mut ze_moved_querying_subscriber_t) {
    crate::abi::owned_row!(
        drop ze_owned_querying_subscriber_t,
        ze_moved_querying_subscriber_t,
        ze_internal_querying_subscriber_null,
        ze_internal_querying_subscriber_check,
        ze_querying_subscriber_drop,
    );
    // SAFETY: the caller's contract, delegated.
    let _ = unsafe { ze_undeclare_querying_subscriber(this_) };
}
