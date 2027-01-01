// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The get (querier) half of the pico query plane: `z_closure_reply`,
//! `z_get` / `z_get_with_parameters_substr`, `z_get_options_t`, and the
//! loaned-reply accessors.
//!
//! The responder half is [`crate::query`]; this is its querier twin. A C `z_get`
//! fans ONE wz `Session::query` per connected face (pico's "a get goes to the
//! session's whole peer set") and threads every face's replies back into the one
//! C reply closure.
//!
//! ## Completion is the drop of the get's one callback
//!
//! pico signals a get's completion by running the reply closure's
//! `drop(context)` once, when no further reply can arrive
//! (`_z_query`/`_z_trigger_query_reply_final`, and `_z_drop_handler_execute`
//! directly when `remaining_finals == 0`, `src/net/primitives.c:560-562`). Here
//! the engine is handed the get's one callback, which it drops once, when the
//! get is over (`wz_capi_port::SessionApi::issue_get`): once its last leg ended and its
//! issue returned, or within the call for a get that reached nobody or was
//! refused. The cooperative engine is handed the get's C closure's own parts
//! (`reply_callback`), whose drop is the C `drop(context)`, with how its end is
//! told where the program asked for it: the engine's row of the get is all of it.
//! On the tokio engine a told get lies in a place of its session's (`GetPlace`,
//! `crate::get_row::GetRecord`), which keeps how its end is told, and is handed a
//! callback over the place, whose drop gives the place back.
//!
//! The legs are the engine's to count, where they are its fact: the cooperative
//! engine keeps one row a get, which its legs and its asker's own leg hold; the
//! tokio engine asks each face a query of its own, each holding a count of the
//! one callback. A face that dies mid-flight drops its pending entry, and its leg
//! with it, so no path waits for a Final that will not come, and none has to wait
//! for a deadline to conclude the get is over.
//!
//! The door reads nothing of the get once it has handed the callback over: the
//! engine may have ended the get, and given its place back, before it returns.
//!
//! ## CONSOLIDATION
//!
//! Both engines hold a get's replies to its mode by one rule, `wz_session_core::reply_hold`:
//!
//! - **LATEST** keeps the newest reply of each key and hands it at the last Final. AUTO resolves to
//!   it unless the selector names `_time=`, as zenoh-pico resolves it
//!   (`vendor/zenoh-pico/src/net/primitives.c` @ `if (consolidation == Z_CONSOLIDATION_MODE_AUTO) {`).
//!   AUTO is `z_get_options_default`'s mode, so a stock `z_get` that two queryables answer on one
//!   key hears one reply.
//! - **MONOTONIC** hands a reply on as it comes, one with no timestamp among them, unless its key
//!   already had a stamped one it does not take the place of, as zenoh does
//!   (`zenoh/src/api/session.rs` @ `ConsolidationMode::Monotonic => {`). Its byte is on the wire as
//!   zenoh-pico writes it; zenoh-pico hands the stale replies on too: the cell
//!   `Z_CONSOLIDATION_MODE_MONOTONIC 0 scene`.
//!
//! no-alloc LATEST is a NAMED NON-divergence rather than a gap: pico's cache is
//! unbounded HEAP (`vendor/zenoh-pico/src/collections/list.c` @
//! `_z_slist_t *node = (_z_slist_t *)z_malloc(node_size);`), so there is no
//! no-alloc design to port — pico's "MCU" profile has an allocator and wz's
//! no-alloc profile is a strictly stronger target the reference never had.
//!
//! The inventory's `query-consolidation` atom claimed `C=indep reply dedup`;
//! R311y296 corrected that reason to say what is actually built (the Q_C wire
//! ext) and what is not, rather than leave the SSOT asserting a behaviour no
//! code implements. The atom stays `active` — that is right on the A3 invariant,
//! since the ext IS a real cfg knob gating real code — because the A3 grammar
//! has no "active but half-built" tag (its `PARTIAL` tag requires `reserved`,
//! and a reserved atom must have zero cfg sites, which this one does not). The
//! honesty therefore lives in the reason's prose and here, not in a status flip.
//!
//! ## What is deliberately NOT exported, and why that is loud
//!
//! Same principle as the responder half: a symbol this round cannot honour is
//! withheld so the C program fails at LINK time rather than silently misbehaving.
//!
//! - The **owned-reply family** (`z_reply_clone` / `z_reply_take_from_loaned` /
//!   the `z_owned_reply_t` ownership set) — pico's channel handlers
//!   (`include/zenoh-pico/api/handlers.h`, e.g. `z_fifo_channel_reply_new`) are
//!   `static inline` and call it, so exporting it without the retained-reply
//!   seam would make every channel-based get compile, link, and then silently
//!   drop its replies. Same argument, same seam, as the owned-QUERY family.
//! - `z_reply_err_encoding` → `z_loaned_encoding_t` (the encoding family this
//!   round does not build).
//!
//! `z_reply_replier_id` looks like a third but is not: it is
//! `#ifdef Z_FEATURE_UNSTABLE_API` (`primitives.h:2720-2731`) and that flag
//! defaults to 0 (`vendor/zenoh-pico/cmake/feature_config.cmake` @
//! `set(Z_FEATURE_UNSTABLE_API 0`), so a default build has no
//! such symbol to match — the same reason `z_queryable_id` was not a gap in R3a.
//!
//! The **querier family** (`z_declare_querier` / `z_querier_get`) is not a bound get either:
//! pico's querier owns a DECLARED entity, so it lives with its declaration in `querier.rs`.

use core::ffi::c_void;

use wz_capi_port::cancellation::TokenRef;
use wz_session_core::byte_run::ReplyRun;

use wz_session_core::link_restriction::EntityLinks;
use wz_session_core::locality::Locality;
use wz_session_core::peer_target::NodeFallback;
use wz_session_core::query_mode::{ConsolidationMode, QueryTarget};
use wz_session_core::query_parts::QueryAsk;
use wz_session_core::reply_sink::{ReplyKind, ReplyRef};
use wz_session_core::sample::{EncodingRef, QosLevel};
use wz_session_core::session_zid::SessionZid;
use wz_session_core::sink::SampleRef;

use crate::abi::{z_loaned_keyexpr_t, z_moved_bytes_t};
use crate::door_links::DoorLinks;
use crate::ffi::{guard_val, guarded, CClosure as FfiClosure};
use crate::keyexpr::wire_key_of;
use crate::option_defaults::{defaults, write_defaults, Defaults};
use crate::pubsub::{z_loaned_sample_t, SampleCell, SampleMarshal, SampleParts};
use crate::refusal::{refusal_code, Door};
use crate::reply_keyexpr::{parameters_has_anyke, z_reply_keyexpr_t};
use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL, Z_OK};
use crate::session::{z_loaned_session_t, EngineHold};
use core::cell::UnsafeCell;
use wz_capi_port::WireKey;

// The reply's closure, the owned error and the values a get states are in every build; a get's are
// these.
pub use crate::lent_reply::*;
pub use crate::query_values::*;

/// pico `Z_GET_TIMEOUT_DEFAULT` = 10000 ms
/// (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `#define Z_GET_TIMEOUT_DEFAULT 10000`).
///
/// Load-bearing, and NOT interchangeable with "no timeout": pico's `z_get`
/// rewrites `timeout_ms == 0` to this value before issuing
/// (`src/api/api.c:1762-1764`), so in pico 0 means "default", never "infinite".
///
/// R311y326 — wz now agrees on this build. `QueryOptions::effective_timeout_ms`
/// resolves `timeout_ms == 0` to `DEFAULT_QUERY_TIMEOUT_MS`, and this crate
/// composes `query-timeout` (Cargo.toml), so C's `0` would resolve to the same
/// 10s whether or not `get_timeout_ms` rewrote it. This doc previously said
/// wz's `0` meant the OPPOSITE (never-expire, leaking the pending entry) — that
/// held only before y326 and only on a `query-timeout`-off build. The rewrite in
/// `get_timeout_ms` is now belt-and-suspenders on this build; see there for
/// the half that is still load-bearing (the `u64 -> u32` saturation).
pub const Z_GET_TIMEOUT_DEFAULT: u64 = 10_000;

/// A reply as its accessors read it, the one a callback is lent and the head of a kept one
/// ([`KeptReply`]): its sample, which holds the value of an Ok reply and the payload and encoding
/// of an error alike, as zenoh-pico's reply holds the sample or the error in one place
/// (`vendor/zenoh-pico/include/zenoh-pico/net/reply.h` @ `typedef struct _z_reply_data_t {`).
/// The `z_reply_ok` arm reuses [`SampleMarshal`] because it must hand back a
/// `z_loaned_sample_t`, so the sample accessors serve this plane unchanged.
///
/// A lent reply is valid for exactly the duration of one `call`, the same scope pico gives its
/// own loaned reply. Using the pointer afterwards, or from another thread, is undefined behaviour
/// in pico too. No tripwire is added for that, for the reason [`crate::query::QueryMarshal`]
/// records: after the frame dies, READING a validity flag is itself the use-after-free it was
/// meant to intercept.
#[repr(C)]
pub(crate) struct ReplyMarshal {
    /// The sample the reply carries: the Put/Del body, or the error's payload and encoding. First,
    /// so a cell naming it names the reply too ([`reply_part_holding`]).
    sample: SampleMarshal,
    /// The cell `z_reply_ok` lends, naming [`Self::sample`] with the reply's payload; and the
    /// error's readers read through it. Written once the marshal lies where it is read
    /// ([`Self::bind_cells`]); emptied by a take of the sample out of the reply.
    sample_cell: UnsafeCell<SampleCell>,
    /// The cell `z_reply_err` lends, naming this marshal; emptied by a take of the error out of
    /// the reply.
    err_cell: UnsafeCell<crate::abi::Cell<()>>,
    is_ok: bool,
    /// The node and entity the Response names in its responder extension, all zero for a
    /// Response that names none: what `z_reply_replier_id` answers. Not the sample's source,
    /// which a router or a queryable stating its own source info makes another node's.
    #[cfg(feature = "unstable-api")]
    replier: crate::entity::z_entity_global_id_t,
    /// The owned replies that hold a kept reply, each clone of it one more; none for the marshal a
    /// callback is lent, which no owned reply holds.
    holders: Holders,
}

/// A reply kept past its callback, behind a `z_owned_reply_t` or a `z_owned_reply_err_t`: its
/// marshal first, at the address their loans hand out, viewing the parts it holds.
#[repr(C)]
pub(crate) struct KeptReply {
    marshal: ReplyMarshal,
    parts: SampleParts,
}

/// How many owned replies hold one kept reply ([`ReplyMarshal::holders`]). A kept reply's parts
/// are written once, where it is kept, and only read after, so its clones share it: every owned
/// reply of it is the one object, given back at the last owner's drop, as zenoh-pico's reply
/// clone counts its payload rather than copying it. A library of one thread
/// (`single-thread`) counts with a plain word, as nothing else reads it: a marshal holds raw
/// pointers, so it is neither `Send` nor `Sync` and no count of it crosses a thread in Rust.
struct Holders(
    #[cfg(not(feature = "single-thread"))] core::sync::atomic::AtomicU32,
    #[cfg(feature = "single-thread")] core::cell::Cell<u32>,
);

impl Holders {
    /// The word of a reply that lies in the image (`LostReply`): held by every owner and counted
    /// for none, so that nothing is written where nothing may be. A count stops short of it.
    const STANDING: u32 = u32::MAX;

    /// `held` owners: none for a lent marshal, one for a kept one.
    const fn of(held: u32) -> Self {
        #[cfg(not(feature = "single-thread"))]
        return Self(core::sync::atomic::AtomicU32::new(held));
        #[cfg(feature = "single-thread")]
        return Self(core::cell::Cell::new(held));
    }

    /// The word as it reads now, with no order of what the owners did.
    fn word(&self) -> u32 {
        #[cfg(not(feature = "single-thread"))]
        return self.0.load(core::sync::atomic::Ordering::Relaxed);
        #[cfg(feature = "single-thread")]
        return self.0.get();
    }

    /// Whether the marshal lies in the image ([`Self::STANDING`]).
    fn standing(&self) -> bool {
        self.word() == Self::STANDING
    }

    /// One owner more of a kept reply: `false` for a lent marshal, which no owner holds, and
    /// `Z_ERR_OVERFLOW` past the most owners the count holds.
    fn hold_once_more(&self) -> Result<bool, ZResult> {
        // A kept reply's count is at least the one of the owner whose loan this is, so a lent
        // marshal, of none, is the only one read at zero.
        match self.word() {
            0 => return Ok(false),
            Self::STANDING => return Ok(true),
            _ => {}
        }
        let one_more = |held: u32| held.checked_add(1).filter(|more| *more != Self::STANDING);
        #[cfg(not(feature = "single-thread"))]
        {
            use core::sync::atomic::Ordering;
            self.0
                .try_update(Ordering::Relaxed, Ordering::Relaxed, one_more)
                .map(|_| true)
                .map_err(|_| crate::result::Z_ERR_OVERFLOW)
        }
        #[cfg(feature = "single-thread")]
        {
            let more = one_more(self.0.get()).ok_or(crate::result::Z_ERR_OVERFLOW)?;
            self.0.set(more);
            Ok(true)
        }
    }

    /// One owner lets go: whether it was the last. What each owner did with the reply happens
    /// before the last one's drop of it (release, then acquire before the reply is let go of).
    ///
    /// The one owner left writes no count: nobody else holds a loan to make another of, so the
    /// count it reads at one stays there.
    fn let_go_once(&self) -> bool {
        match self.held() {
            1 => return true,
            Self::STANDING => return false,
            _ => {}
        }
        #[cfg(not(feature = "single-thread"))]
        {
            self.0.fetch_sub(1, core::sync::atomic::Ordering::AcqRel) == 1
        }
        #[cfg(feature = "single-thread")]
        {
            let held = self.0.get().saturating_sub(1);
            self.0.set(held);
            held == 0
        }
    }

    /// The owners now, after what each that let go did with the reply; [`Self::STANDING`] of one
    /// nobody writes, which its reader reads with no order, as none is defined of memory that may
    /// not be written.
    fn held(&self) -> u32 {
        let held = self.word();
        #[cfg(not(feature = "single-thread"))]
        if held != Self::STANDING {
            // Read again rather than a fence, which ThreadSanitizer does not read.
            return self.0.load(core::sync::atomic::Ordering::Acquire);
        }
        held
    }

    /// Whether an owned reply holds the marshal: a kept reply's, never a lent one's.
    fn kept(&self) -> bool {
        self.word() > 0
    }

    /// Whether more than one owned reply holds the marshal.
    fn shared(&self) -> bool {
        self.held() > 1
    }
}

/// The bytes of `run`, which its answerer lends in one slice; none of one it does not.
const fn flat_of(run: ReplyRun<'_>) -> &[u8] {
    match run.flat() {
        Some(bytes) => bytes,
        None => &[],
    }
}

impl ReplyMarshal {
    /// The sample `view` carries, each part where its answerer lends it: a Put's value, a Del's with
    /// no payload, and an error's payload and encoding.
    const fn sample_of<'v>(view: &ReplyRef<'v>) -> SampleRef<'v> {
        let payload = flat_of(view.payload);
        let (payload, kind): (&[u8], _) = match view.kind {
            ReplyKind::Del => (&[], wz_session_core::sample::SampleKind::Del),
            // Only Put and Del reach `z_reply_ok`; an error's sample is read for its payload and
            // encoding alone, the C side gating on `z_reply_is_ok` first.
            ReplyKind::Put | ReplyKind::Err => (payload, wz_session_core::sample::SampleKind::Put),
        };
        let mut sample = SampleRef::new(
            view.keyexpr,
            payload,
            kind,
            wz_session_core::reliability::Reliability::Reliable,
        );
        // The reply's own metadata rides its sample: an attachment, a value encoding and a body
        // timestamp are all carried on a Put reply's inner body, and dropping them here made a
        // foreign queryable's attachment invisible to upstream's own `z_get_attachment.c`. An
        // error's encoding is the error's, which the record holds for an Err, as pico's
        // `z_reply_err_encoding` answers what the error carried (`vendor/zenoh-pico/src/api/api.c`
        // @ `z_reply_err_encoding`).
        sample.attachment = match view.attachment {
            Some(run) => Some(flat_of(run)),
            None => None,
        };
        sample.encoding = match view.encoding {
            Some((packed_id, Some(schema))) => Some((packed_id, Some(flat_of(schema)))),
            Some((packed_id, None)) => Some((packed_id, None)),
            None => None,
        };
        sample.timestamp = match view.timestamp {
            Some(stamp) => Some((stamp.time, stamp.zid)),
            None => None,
        };
        // A reply carries a source identity: `has_source_info` is computed off the shared
        // push-body `_commons` before the `_is_put` split
        // (`vendor/zenoh-pico/src/protocol/codec/message.c:259-261`).
        sample.source_info = view.source_info;
        #[cfg(feature = "link-peer")]
        {
            sample = sample.stating_link_peer(view.link_peer);
        }
        sample
    }

    /// Write at `at` the marshal a get's callback is lent for `view`: a view of its `sample`
    /// ([`Self::sample_of`]), with nothing copied, as a subscriber's sample is lent
    /// ([`SampleMarshal::lent`]), and its cells bound there. What is kept past the call is copied
    /// when it is kept ([`KeptReply::write_at`]).
    ///
    /// # Safety
    /// `at` is valid for writes of a marshal and aligned for one, and stays where it is while the
    /// marshal is read; the marshal is let go before `sample` and the borrows it holds end.
    unsafe fn write_lent(
        at: *mut Self,
        view: &ReplyRef<'_>,
        sample: &SampleRef<'_>,
        shows_timestamp: bool,
    ) {
        // SAFETY: the caller's; each field is written once through a pointer to it, the cells by
        // `Self::bind_cells`.
        unsafe {
            core::ptr::addr_of_mut!((*at).sample)
                .write(SampleMarshal::lent(sample, shows_timestamp));
            core::ptr::addr_of_mut!((*at).is_ok).write(!matches!(view.kind, ReplyKind::Err));
            #[cfg(feature = "unstable-api")]
            core::ptr::addr_of_mut!((*at).replier).write(replier_of(view.responder));
            core::ptr::addr_of_mut!((*at).holders).write(Holders::of(0));
            Self::bind_cells(at);
        }
    }

    /// Write the cells of the marshal at `at`, which lies where it is read from now on: its
    /// sample's, over the sample's payload, and its error's, each naming its part of the marshal, which a reply's owners hold with it.
    ///
    /// Out of line: the lent marshal of every get's callback and every kept reply write their
    /// cells through this one body.
    ///
    /// # Safety
    /// `at` holds a marshal, its cells not yet written, that stays where it is while it is read.
    #[inline(never)]
    unsafe fn bind_cells(at: *mut Self) {
        // SAFETY: the caller's; the sample is written, and each cell is written through a pointer to
        // it, as nothing was there to read.
        unsafe {
            (*at).sample.held = crate::pubsub::Held::OfReply;
            let cell = UnsafeCell::raw_get(core::ptr::addr_of!((*at).sample_cell));
            (*at).sample.write_cell(cell);
            // The handle names the reply, of which the sample is the first field, so a reader of
            // the reply's fields past the sample reads them through it ([`reply_part_holding`]);
            // one made of the sample's borrow reaches the sample alone.
            core::ptr::addr_of_mut!((*cell).handle).write(at.cast::<c_void>());
            UnsafeCell::raw_get(core::ptr::addr_of!((*at).err_cell))
                .write(crate::abi::Cell::lending(at.cast_const()));
        }
    }

    /// The cell of the reply's sample, as `z_reply_ok` lends it and the error's readers read it.
    pub(crate) fn sample_loan(&self) -> *const z_loaned_sample_t {
        self.sample_cell
            .get()
            .cast_const()
            .cast::<z_loaned_sample_t>()
    }

    /// The node at the far end of the link the reply came over, when its engine named one, on
    /// either arm: the reply's own, which a kept reply copied with its parts.
    #[cfg(feature = "link-peer")]
    pub(crate) fn link_peer(&self) -> Option<wz_session_core::session_zid::SessionZid> {
        self.sample.link_peer()
    }
}

impl KeptReply {
    /// Write at `at` the reply `src` views, kept: its sample's parts copied where they lie
    /// ([`SampleParts::write_kept`]), in the slot `into` claimed where there is a claim, and its
    /// marshal written once, over them, with one owner. A refusal of room writes and holds nothing.
    ///
    /// # Safety
    /// `at` is the place of a kept reply, valid for writes of one and aligned for it, which holds
    /// nothing to drop.
    unsafe fn write_at(
        at: *mut Self,
        src: &ReplyMarshal,
        into: crate::bytes::LayIn<'_>,
    ) -> Result<(), crate::bytes::NoRoom> {
        let parts = core::ptr::addr_of_mut!((*at).parts);
        let payload = crate::pubsub::cell_payload(src.sample_cell.get());
        // SAFETY: the caller's: the parts' place in a kept reply's, holding nothing.
        unsafe { SampleParts::write_kept(parts, &src.sample, payload, into)? };
        let marshal = core::ptr::addr_of_mut!((*at).marshal);
        // SAFETY: the caller's: each field of the marshal is written once through a pointer to
        // it, its sample over the parts written above, which are let go with it, and its cells
        // once it lies where it is read. A part a take emptied out of `src` is empty in the copy,
        // as zenoh-pico's copy of a reply copies what the reply holds.
        unsafe {
            SampleMarshal::write_over(core::ptr::addr_of_mut!((*marshal).sample), &*parts);
            core::ptr::addr_of_mut!((*marshal).is_ok).write(src.is_ok);
            #[cfg(feature = "unstable-api")]
            core::ptr::addr_of_mut!((*marshal).replier).write(src.replier);
            core::ptr::addr_of_mut!((*marshal).holders).write(Holders::of(1));
            ReplyMarshal::bind_cells(marshal);
            if (*src.sample_cell.get()).handle.is_null() {
                SampleCell::write_empty((*marshal).sample_cell.get());
            }
            if (*src.err_cell.get()).handle.is_null() {
                (*(*marshal).err_cell.get()).handle = core::ptr::null_mut();
            }
        }
        Ok(())
    }
}

/// The replier a Response's responder extension names, as zenoh-pico reads it into the reply
/// (`vendor/zenoh-pico/src/session/rx.c` @
/// `_z_entity_global_id_t replier_id = {.zid = resp->_ext_responder._zid,`): the zid zero-padded
/// to its sixteen bytes, and all zero for a Response with no such extension, as pico's decoder
/// leaves it.
#[cfg(feature = "unstable-api")]
fn replier_of(responder: Option<(&[u8], u32)>) -> crate::entity::z_entity_global_id_t {
    match responder {
        Some((zid, eid)) => crate::entity::z_entity_global_id_t {
            zid: crate::zid::z_id_t::from_wire(zid),
            eid,
        },
        None => NO_REPLIER,
    }
}

/// The replier of a Response that names none.
#[cfg(feature = "unstable-api")]
const NO_REPLIER: crate::entity::z_entity_global_id_t = crate::entity::z_entity_global_id_t {
    zid: crate::zid::z_id_t::empty(),
    eid: 0,
};

// --- the OWNED reply family -------------------------------------------------

/// Let go of one owned reply's hold of its marshal, the owned reply's and the owned error's alike,
/// which hold the one marshal under two types.
///
/// # Safety
/// `handle` must be a live [`KeptReply`]'s handle, let go of once by each owner.
pub(crate) unsafe fn free_reply_marshal(handle: *mut c_void) {
    let_go_of_reply(handle);
}

/// [`free_reply_marshal`], answering whether the marshal's place was given back: the last owner's
/// drop gives it back, and an owner's drop before then leaves it where it lies.
///
/// # Safety
/// As [`free_reply_marshal`].
unsafe fn let_go_of_reply(handle: *mut c_void) -> bool {
    let kept = handle.cast::<KeptReply>();
    if !(*kept).marshal.holders.let_go_once() {
        return false;
    }
    crate::object_slot::release(kept);
    true
}

/// The one reply that says a reply was lost, the session's own "Reply lost"
/// ([`LOST_REPLY`]), a constant of the image: it is handed where there was no memory for a reply, so
/// it takes none, and nobody writes it ([`Holders::STANDING`]), so it is made before the program
/// runs and shared by every thread. Its parts ([`LostParts`]) hold cells, which a `static` would lie
/// in writable memory for; as words they hold none.
#[repr(C)]
struct LostReply {
    /// The alignment of the parts.
    _on: [u64; 0],
    words: [core::mem::MaybeUninit<*const c_void>; LostReply::WORDS],
}

/// The parts of a [`LostReply`]: what its marshal views, and the marshal.
struct LostParts {
    sample: SampleRef<'static>,
    marshal: ReplyMarshal,
}

// SAFETY: nothing writes it.
unsafe impl Sync for LostReply {}

const _: () = assert!(
    core::mem::align_of::<LostReply>() >= core::mem::align_of::<LostParts>(),
    "the words lie where their parts may"
);

static LOST: LostReply = LostReply {
    _on: [],
    // SAFETY: words that may be unwritten hold any value of their size, each pointer whole in one.
    words: unsafe {
        core::mem::transmute::<LostParts, [core::mem::MaybeUninit<*const c_void>; LostReply::WORDS]>(
            LostParts::lying_at((&raw const LOST).cast::<LostParts>()),
        )
    },
};

// A constant that names a `static` of memory that may be written does not compile.
const _: &LostReply = &LOST;

/// What the [`LostReply`] says.
const LOST_REPLY: ReplyRef<'static> = wz_session_core::reply_sink::reply_lost_reply(0);

impl LostReply {
    const WORDS: usize = core::mem::size_of::<LostParts>() / core::mem::size_of::<*const c_void>();

    /// The marshal, as an owned reply's handle names it.
    fn marshal() -> *const ReplyMarshal {
        // SAFETY: a field of the parts the image holds, whose address alone is made.
        unsafe { &raw const (*(&raw const LOST).cast::<LostParts>()).marshal }
    }
}

impl LostParts {
    /// The parts, made to be read at `at`.
    ///
    /// # Safety
    /// `at` is the place of some.
    const unsafe fn lying_at(at: *const Self) -> Self {
        let sample = ReplyMarshal::sample_of(&LOST_REPLY);
        // SAFETY: the caller's: the fields' addresses alone are made; the payload is the image's.
        let (marshal, payload) = unsafe {
            (
                &raw const (*at).marshal,
                crate::abi::z_owned_bytes_t::lent(sample.payload),
            )
        };
        Self {
            sample,
            marshal: ReplyMarshal {
                // SAFETY: the caller's, and an error of the session's own states its encoding.
                sample: unsafe {
                    SampleMarshal::standing(
                        &raw const (*marshal).sample,
                        &raw const (*at).sample,
                        &sample,
                    )
                },
                sample_cell: UnsafeCell::new(SampleCell {
                    handle: marshal.cast_mut().cast::<c_void>(),
                    shape: crate::pubsub::SampleShape::viewing(payload),
                }),
                err_cell: UnsafeCell::new(crate::abi::Cell::lending(marshal)),
                is_ok: false,
                #[cfg(feature = "unstable-api")]
                replier: NO_REPLIER,
                holders: Holders::of(Holders::STANDING),
            },
        }
    }
}

/// Let go of the reply the owned reply at `owned` holds, if it holds one, and have it hold the
/// [`LostReply`] in its place, which it lets go of with nothing to do.
///
/// # Safety
/// `owned` points at an owned reply of the caller's, whole or null.
#[cold]
#[inline(never)]
pub(crate) unsafe fn say_lost_in(owned: *mut c_void) {
    let owned = owned.cast::<z_owned_reply_t>();
    // SAFETY: the caller's.
    unsafe {
        z_reply_drop(z_reply_move(owned));
        z_internal_reply_null(owned);
        (*owned).handle = LostReply::marshal().cast_mut().cast::<c_void>();
    }
}

/// The kept reply of the reply `marshal`: one owner more of a reply kept already, the same
/// object, and of a reply lent to a callback a copy in a place of its own from the pool of
/// replies, bound at its final address. Every door that keeps a reply past its callback makes it,
/// the reply's and the error's alike, whose cells name the one marshal.
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the pool is full or the copy's bytes find no room.
///
/// # Safety
/// `at` is a live `ReplyMarshal`'s handle, as the cell that names it holds it.
unsafe fn keep_reply_of(
    at: *const ReplyMarshal,
    into: crate::bytes::LayIn<'_>,
) -> Result<*mut c_void, ZResult> {
    // SAFETY: the caller's.
    let marshal = unsafe { &*at };
    if marshal.holders.hold_once_more()? {
        // The handle as the cell holds it, not one made of the borrow above: the last owner gives
        // the place back through it.
        return Ok(at.cast_mut().cast::<c_void>());
    }
    let Some(slot) = crate::object_slot::Slot::take(crate::object_slot::Kind::Reply) else {
        return Err(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY);
    };
    // SAFETY: the copy writes a whole kept reply at the slot's place when it answers `Ok`, and
    // nothing when it is refused, which gives the place back.
    let owned = unsafe { slot.try_fill_in_place(|at| KeptReply::write_at(at, marshal, into)) }
        .map_err(crate::bytes::no_room_code)?;
    Ok(owned.cast::<c_void>())
}

/// Write at `dst` the owned cell of the kept reply [`keep_reply_of`] makes of what the cell
/// `marshal` names: the reply's and the error's alike, as both name a reply marshal.
///
/// # Safety
/// `dst` is a nulled owned reply or error reply.
pub(crate) unsafe fn keep_reply_into(
    dst: *mut u8,
    marshal: *const ReplyMarshal,
    into: crate::bytes::LayIn<'_>,
) -> ZResult {
    match keep_reply_of(marshal, into) {
        Ok(kept) => {
            dst.cast::<*mut c_void>().write(kept);
            Z_OK
        }
        Err(code) => code,
    }
}

/// [`keep_reply_into`] of the reply the loaned cell `src` names.
///
/// # Safety
/// `dst` is a nulled owned reply; `src` a reply's cell whose handle is not null, which every
/// caller has checked, so it is read without a check of its own.
unsafe fn keep_reply(dst: *mut u8, src: *const c_void, into: crate::bytes::LayIn<'_>) -> ZResult {
    keep_reply_into(dst, src.cast::<*const ReplyMarshal>().read(), into)
}

/// How the reply cell `cell` holds the reply it names: an owned reply's is one of the owners of
/// its kept reply, and a callback's lends what the engine lends.
///
/// # Safety
/// `cell` is a reply's cell whose handle is not null.
unsafe fn reply_holding(cell: *const c_void) -> crate::abi::Holding {
    match reply_marshal(cell.cast()) {
        Some(marshal) if marshal.holders.kept() => crate::abi::Holding::Owns,
        _ => crate::abi::Holding::Lends,
    }
}

/// How a cell inside the reply marshal at `reply`, naming its sample or the marshal for its
/// error, holds that part: it lends it for a reply one owner holds or none, and shares it for one
/// several owned replies hold, which a take of the part must not empty for the others.
///
/// # Safety
/// `reply` is a live reply marshal.
pub(crate) unsafe fn reply_part_holding(reply: *const c_void) -> crate::abi::Holding {
    if (*reply.cast::<ReplyMarshal>()).holders.shared() {
        crate::abi::Holding::Shares
    } else {
        crate::abi::Holding::Lends
    }
}

/// How the error reply cell `cell` holds the reply it names: the error cell inside the reply as
/// [`reply_part_holding`] says, and an owned error reply's as one owner of its kept reply.
///
/// # Safety
/// `cell` is an error reply's cell whose handle is not null.
pub(crate) unsafe fn reply_err_holding(cell: *const c_void) -> crate::abi::Holding {
    let Some(marshal) = crate::abi::handle_ref::<c_void, ReplyMarshal>(cell) else {
        return crate::abi::Holding::Lends;
    };
    if core::ptr::eq(cell, marshal.err_cell.get().cast_const().cast()) {
        return reply_part_holding(core::ptr::from_ref(marshal).cast());
    }
    reply_holding(cell)
}

crate::abi::impl_boxed_element!(
    z_owned_reply_t,
    z_moved_reply_t,
    z_loaned_reply_t,
    (),
    248,
    free_reply_marshal,
    keep_reply,
    reply_holding,
    crate::handlers::ChannelElement::Reply,
    z_internal_reply_null,
    z_internal_reply_check,
    z_reply_loan,
    z_reply_loan_mut,
    z_reply_move,
    z_reply_take,
    z_reply_drop,
    z_reply_take_from_loaned
);

/// The marshal the loaned reply's cell names, or `None` on a null pointer or an empty cell.
///
/// # Safety
/// `reply` must be null or a reply's cell this crate wrote.
pub(crate) unsafe fn reply_marshal<'a>(reply: *const z_loaned_reply_t) -> Option<&'a ReplyMarshal> {
    crate::abi::handle_ref::<z_loaned_reply_t, ReplyMarshal>(reply)
}

/// The sample of the error the loaned error reply's cell names, which holds the error's payload
/// and encoding as an Ok reply's sample holds its value; `None` for a null pointer or an empty
/// cell. The cell `z_reply_err` lends and an owned error's both name a reply marshal.
///
/// # Safety
/// `err` must be null or an error reply's cell this crate wrote.
pub(crate) unsafe fn reply_err_sample(
    err: *const z_loaned_reply_err_t,
) -> Option<*const z_loaned_sample_t> {
    crate::abi::handle_ref::<z_loaned_reply_err_t, ReplyMarshal>(err).map(ReplyMarshal::sample_loan)
}

/// The encoding of the error the loaned error reply's cell names, null as [`reply_err_sample`] is
/// none. The one of the image's reply was written with it ([`SampleMarshal::encoding_written`]).
///
/// # Safety
/// As [`reply_err_sample`]'s.
pub(crate) unsafe fn reply_err_encoding(
    err: *const z_loaned_reply_err_t,
) -> *const crate::encoding::z_loaned_encoding_t {
    match crate::abi::handle_ref::<z_loaned_reply_err_t, ReplyMarshal>(err) {
        Some(marshal) if marshal.holders.standing() => marshal.sample.encoding_written(),
        Some(marshal) => crate::pubsub::z_sample_encoding(marshal.sample_loan()),
        None => core::ptr::null(),
    }
}

/// A C get's reply closure as its door adopts it — the querier plane's instantiation of the
/// shared [`crate::ffi::CClosure`] mechanism. A get the door refuses before it is asked drops it,
/// which runs the C `drop(context)` once; a get asked hands its parts on as the get's one
/// callback ([`reply_callback`]), whose drop runs it instead. That drop IS the get's completion
/// signal (see the module doc).
pub(crate) type CReplyClosure = FfiClosure<z_closure_reply_callback_t>;

// Who calls a get's C closure, and on which thread: the querier plane's own argument, which
// `reply_callback` hands the session's get callback (`held_reply`). It is genuinely different from the sample / query
// planes' and must not be paraphrased from them — in particular the "drive-task-only" phrasing
// they use is FALSE here. Each leg of the get calls its one callback through a shared borrow,
// from whichever thread delivers.
//
// `call` — WHO invokes it is pico's contract, which this ABI keeps in each arm.
// Without `local-queryable`, only the drive thread: every face of a session is
// driven on ONE task, `on_reply` runs at a `drain_deferred_fires` site, and the
// one drain site reachable from the C APPLICATION thread is `Session::query`'s
// own tail, gated on `allows_local` — closed, because `write_query` gives a
// get `Locality::Remote` in that arm and the queryables are Remote too
// (`faces::queryable_options`). With `local-queryable`, a get that reaches the
// session's own queryable is answered inside the calls that make it, on the
// threads that call: the reply arrives on the thread that called
// `z_query_reply`, while a peer's reply may arrive on the drive thread at once.
// pico does the same: a reply to a local query is delivered locally and
// synchronously (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_send_reply`,
// `query->_is_local`), its reply callback running outside the session lock. A
// program built with that switch is written for it. `SharedSession::dispatch`
// is the only caller of the UNGATED `sweep_expired_queries`.
//
// `drop` — CANNOT be attributed to the drive thread, and this is where the
// querier plane genuinely diverges from its siblings. It runs wherever the engine
// lets the get's one callback go, which is the drive thread for a real
// final / timeout sweep / face death, but the C thread for a get that issued no
// live query at all (zero faces, or every face's `query` erroring at issue).
// That is sound, and pico-faithful: pico likewise runs the drop handler on the
// CALLING thread when `remaining_finals == 0` (`src/net/primitives.c:560-562`).
// The serialization is the engine's: a live `call` borrows the callback, and the
// engine lets it go only once no borrow is left, on either thread.

/// The get's one callback, made of its adopted C closure: each reply a leg of the get was handed,
/// which the get's row admitted, goes to the C function through [`hand_reply`], and its drop at
/// the get's end runs the C `drop(context)` and then lets `then` go, the hold of whom the get
/// was asked under (its session; a querier's get holds none, the engine's row of it holding the
/// closure), so a close made from inside the closure's own callback finds the session's place
/// standing until the drop has run. The
/// callback is the get's own: a get with no token and no told end is handed to the engine as it
/// is, and lies in no place.
pub(crate) fn reply_callback(
    closure: CReplyClosure,
    then: Option<wz_capi_port::LetGo>,
) -> crate::session::Reply {
    let (context, call, drop) = closure.into_c_parts();
    // SAFETY: `marshal_reply` calls the closure's own C function with its own context from the
    // threads the argument above names, and the engine runs the drop once, after the last call,
    // and lets `then` go after it.
    unsafe { held_reply(call.map(erase_reply_call), context, drop, then) }
}

/// Hand `view` to a C reply closure: the function the get's callback holds, erased, called with
/// `context`, the reply's timestamp shown only when `shows_timestamp`.
///
/// # Safety
/// `call` is a reply callback `erase_reply_call` erased, `context` its closure's context, and
/// the call may be made from here, now.
pub(crate) unsafe fn marshal_reply(
    call: wz_capi_port::CCall,
    context: *mut c_void,
    view: &ReplyRef<'_>,
    shows_timestamp: bool,
) {
    // SAFETY: the caller's.
    unsafe { hand_reply(call, context, view, shows_timestamp) };
}

/// A C reply closure's parts as the cooperative engine's get holds them: this ABI's own get
/// callback.
///
/// # Safety
/// [`crate::callbacks::PicoReply::c`]'s.
#[inline(always)]
unsafe fn held_reply(
    call: Option<wz_capi_port::CCall>,
    context: *mut c_void,
    drop: Option<wz_capi_port::CDrop>,
    then: Option<wz_capi_port::LetGo>,
) -> crate::session::Reply {
    // SAFETY: the caller's.
    unsafe { crate::callbacks::PicoReply::c(call, context, drop, then) }
}

/// The C function of a reply closure, its first argument erased as the port holds it.
fn erase_reply_call(
    call: unsafe extern "C" fn(*mut z_loaned_reply_t, *mut c_void),
) -> wz_capi_port::CCall {
    // SAFETY: the two differ in the pointee of the first argument alone, and pointers to sized
    // types are passed alike, so the function is called as it was written to be.
    unsafe {
        core::mem::transmute::<
            unsafe extern "C" fn(*mut z_loaned_reply_t, *mut c_void),
            wz_capi_port::CCall,
        >(call)
    }
}

/// Hand one reply to the C reply function `call` with `context`: the row judges each reply by
/// the reading of the session's dialect, zenoh-pico's for this ABI, so this judges none again.
///
/// Marshals the wz [`ReplyRef`] into a borrowed `z_loaned_reply_t` and invokes
/// `call`. The marshal is valid only for that call — pico's contract, which is
/// why the C side must copy anything it keeps.
///
/// # Safety
/// [`marshal_reply`]'s.
unsafe fn hand_reply(
    call: wz_capi_port::CCall,
    context: *mut c_void,
    view: &ReplyRef<'_>,
    shows_timestamp: bool,
) {
    lent_marshal(view, shows_timestamp, |marshal| {
        let mut cell = crate::abi::Cell::lending(core::ptr::from_ref(marshal));
        // pico hands its reply callback a mutable reply (`z_closure_reply_callback_t`), and a
        // take empties the cell, so the pointer is the cell's mutable one, erased to the port's
        // argument.
        let reply = core::ptr::from_mut(&mut cell).cast::<c_void>().cast_const();
        // SAFETY: the caller's; the marshal outlives the call, and the borrowed reply is valid only
        // for its length (pico's contract).
        unsafe { crate::ffi::InCallback::call(call, reply, context) };
    });
}

/// `then` of the marshal a get's callback is lent for `view`: its payload, attachment and schema
/// each lent where its answerer lends it, and nothing copied, as zenoh-pico hands the reply its
/// receive decoded. A reply kept past the call copies them ([`KeptReply::write_at`]).
fn lent_marshal<R>(
    view: &ReplyRef<'_>,
    shows_timestamp: bool,
    then: impl FnOnce(&ReplyMarshal) -> R,
) -> R {
    let sample = ReplyMarshal::sample_of(view);
    // Never dropped: every part of a lent marshal is lent, so its drop would let go of nothing.
    let mut marshal = core::mem::MaybeUninit::<ReplyMarshal>::uninit();
    // SAFETY: the place is this frame's and stays where it is for `then`; the marshal is read no
    // later than this call's end, before `sample` and inside the borrow of `view`.
    unsafe { ReplyMarshal::write_lent(marshal.as_mut_ptr(), view, &sample, shows_timestamp) };
    // SAFETY: written just above.
    then(unsafe { &*marshal.as_ptr() })
}

// --- get options -----------------------------------------------------------

/// Get options (pico `z_get_options_t`, `api/types.h:479-497`).
///
/// `allowed_destination` is absent because `Z_FEATURE_LOCAL_QUERYABLE` is 0 in
/// the generated config; the `source_info` / `cancellation_token` pair is
/// PRESENT because `Z_FEATURE_UNSTABLE_API` is defined there. Same rule and same
/// build as [`crate::pubsub::z_put_options_t`]: read the arms off the GENERATED
/// `config.h` the drop-in's programs compile against, not off the cmake default.
///
/// R311y562 FIXED A LIVE ABI DEFECT HERE, and it was not a missing feature —
/// it was a WRONG OFFSET. The struct previously omitted the unstable pair on the
/// reasoning that the flag "defaults **0**" in pico's CMake configuration, which is the
/// R311y466 trap this crate's own put-options doc warns about:
/// `scripts/build-zenoh-pico-cli.sh:454,512` configures the reference pico with
/// `-DZ_FEATURE_UNSTABLE_API=ON`, and
/// `target/zenoh-pico-build/zenohpico/include/zenoh-pico/config.h` carries a
/// bare `#define Z_FEATURE_UNSTABLE_API`.
///
/// The pair sits BEFORE `accept_replies` in upstream's declaration, so omitting
/// it did not merely hide two fields — it MOVED the field after them. Measured
/// on the reference header, `accept_replies` is at offset **72**; this struct
/// placed it at **56**, which in the caller's memory is the `source_info`
/// POINTER. Every drop-in program that called `z_get_options_default` and passed
/// the result read its reply-keyexpr policy out of the low half of a null
/// pointer — i.e. `0`, which is not the `Z_REPLY_KEYEXPR_MATCHING_QUERY` the
/// default sets. No test in the tree could see it: the corpus witnesses
/// BEHAVIOUR, and no upstream example varies `accept_replies`.
#[repr(C)]
pub struct z_get_options_t {
    /// `z_moved_bytes_t*` — the query's value payload. Honoured.
    pub payload: *mut z_moved_bytes_t,
    /// `z_moved_encoding_t*` — the query's value encoding. Honoured (R311y562);
    /// it was carried opaque with the stated reason "no exported `z_encoding_*`
    /// to build one with", which stopped being true when the encoding family
    /// landed.
    pub encoding: *mut crate::encoding::z_moved_encoding_t,
    pub consolidation: z_query_consolidation_t,
    pub congestion_control: crate::qos::z_congestion_control_t,
    pub priority: crate::qos::z_priority_t,
    pub is_express: bool,
    /// Only with `locality-options-query`, between `is_express` and `target` as pico
    /// declares it; `target` moves from 32 to 36 and nothing after it moves.
    #[cfg(feature = "locality-options-query")]
    pub allowed_destination: crate::locality::z_locality_t,
    pub target: z_query_target_t,
    pub timeout_ms: u64,
    /// `z_moved_bytes_t*` — an optional attachment on the query. Honoured.
    pub attachment: *mut z_moved_bytes_t,
    /// `z_source_info_t*` — the `(zid, eid, sn)` stamped on the outbound Query
    /// body (ext 0x01). Honoured (R311y562). This and `cancellation_token` exist
    /// only with `unstable-api`, as only with `Z_FEATURE_UNSTABLE_API` upstream.
    #[cfg(feature = "unstable-api")]
    pub source_info: *mut crate::pubsub::z_source_info_t,
    /// `z_moved_cancellation_token_t*` — HONOURED as of R311y575, and typed
    /// rather than `c_void` because the type is the contract: this is a MOVED
    /// handle upstream consumes unconditionally
    /// (`z_cancellation_token_drop(opt.cancellation_token)`,
    /// `vendor/zenoh-pico/src/api/api.c:1783`), so reading it as an opaque
    /// pointer leaked one token per get and left the caller's owned struct
    /// non-null, making ownership ambiguous rather than merely leaked.
    ///
    /// Cancelling the token unregisters this get's pending replies on every
    /// face; an ALREADY-cancelled token fails the call with `Z_ERR_CANCELLED`
    /// and sends no Query, both mirroring upstream (see
    /// `wz_capi_coop::Session::issue_get`).
    #[cfg(feature = "unstable-api")]
    pub cancellation_token: *mut crate::cancellation::z_moved_cancellation_token_t,
    pub accept_replies: z_reply_keyexpr_t,
}

/// The upstream layout this struct must match, in each arm of
/// `Z_FEATURE_UNSTABLE_API`: measured against the reference build's header
/// (`-DZENOH_LINUX -DZ_FEATURE_UNSTABLE_API`), 80 B with `accept_replies` at 72;
/// against upstream's default header, 64 B with `accept_replies` at 56.
///
/// R311y562 — the SIZE alone would not have caught the defect this replaces.
/// A struct can be the wrong size for a harmless reason (a missing tail field
/// nobody reads) or a harmful one (a field displaced under a caller's writes),
/// and only an OFFSET assertion tells those apart. So the field that moved is
/// pinned by offset, not merely counted.
///
/// Every number here is the 64-bit host's (the crate root says how a 32-bit build is held): the
/// struct mixes pointers with a `uint64_t` whose alignment a 32-bit ABI decides (4 on 32-bit x86
/// Linux, 8 on Windows), so its 32-bit offsets are not these halved, and the `repr(C)` mirror of
/// the header's fields takes them from the target.
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(core::mem::align_of::<z_get_options_t>() == 8);
    // Every field AFTER the feature-conditional region, by offset. These are
    // the assertions that would have caught the defect: the struct was 64 B
    // instead of 80 B, which reads as "two tail fields missing" — harmless —
    // when in fact the missing pair sits BEFORE `accept_replies` and displaced
    // it by 16 B. A size check cannot tell those two stories apart.
    assert!(core::mem::offset_of!(z_get_options_t, attachment) == 48);
    // The local queryable's field takes the padding after `is_express`.
    assert!(
        core::mem::offset_of!(z_get_options_t, target)
            == if cfg!(feature = "locality-options-query") {
                36
            } else {
                32
            }
    );
};

#[cfg(all(feature = "unstable-api", target_pointer_width = "64"))]
const _: () = {
    assert!(core::mem::size_of::<z_get_options_t>() == 80);
    assert!(core::mem::offset_of!(z_get_options_t, source_info) == 56);
    assert!(core::mem::offset_of!(z_get_options_t, cancellation_token) == 64);
    assert!(core::mem::offset_of!(z_get_options_t, accept_replies) == 72);
};

#[cfg(all(not(feature = "unstable-api"), target_pointer_width = "64"))]
const _: () = {
    assert!(core::mem::size_of::<z_get_options_t>() == 64);
    assert!(core::mem::offset_of!(z_get_options_t, accept_replies) == 56);
};

/// How to re-measure the numbers above, so the next round checks rather than
/// inherits them (this file has now been wrong once by inheriting):
///
/// ```text
/// $ cat > /tmp/off.c <<'EOF'
/// #include <stdio.h>
/// #include <stddef.h>
/// #include "zenoh-pico.h"
/// int main(void){ printf("%zu %zu\n", sizeof(z_get_options_t),
///                        offsetof(z_get_options_t, accept_replies)); }
/// EOF
/// $ gcc -DZENOH_LINUX -DZ_FEATURE_UNSTABLE_API \
///       -Itarget/debug/build/zenoh-pico-sys-*/out/include /tmp/off.c -o /tmp/off && /tmp/off
/// 80 72
/// ```
///
/// `-DZ_FEATURE_UNSTABLE_API` reproduces the REFERENCE build's config: that flag
/// is the only one on which
/// `target/zenoh-pico-build/zenohpico/include/zenoh-pico/config.h` (built by
/// `scripts/build-zenoh-pico-cli.sh` with `-DZ_FEATURE_UNSTABLE_API=ON`) and the
/// `zenoh-pico-sys` crate's generated config differ — both carry
/// `Z_FEATURE_LOCAL_SUBSCRIBER 0` and `Z_FEATURE_LOCAL_QUERYABLE 0`.
#[cfg(doc)]
pub struct GetOptionsLayoutProvenance;

/// zenoh-pico's default of each field of an options struct that states a get's query, each where
/// `$options` holds it, and with `local-queryable` the destination pico's default reaches every
/// queryable by (`Z_LOCALITY_ANY`): the fields a default lays in `z_get_options_t` and
/// `z_querier_options_t` alike, so either default reads back as what a NULL pointer means
/// ([`state_defaults`]).
macro_rules! shape_defaults {
    ($options:ty) => {
        [
            $crate::option_defaults::preset!(
                $options,
                target: $crate::get::z_query_target_t = $crate::get::Z_QUERY_TARGET_BEST_MATCHING
            ),
            $crate::option_defaults::preset!(
                $options,
                consolidation.mode: $crate::get::z_consolidation_mode_t =
                    $crate::get::Z_CONSOLIDATION_MODE_AUTO
            ),
            $crate::option_defaults::preset!($options, timeout_ms: u64 = 0),
            $crate::option_defaults::preset!(
                $options,
                accept_replies: $crate::reply_keyexpr::z_reply_keyexpr_t =
                    $crate::reply_keyexpr::Z_REPLY_KEYEXPR_MATCHING_QUERY
            ),
            $crate::option_defaults::preset!(
                $options,
                congestion_control: $crate::qos::z_congestion_control_t =
                    $crate::get::DEFAULT_GET_CONGESTION
            ),
            $crate::option_defaults::preset!(
                $options,
                priority: $crate::qos::z_priority_t = $crate::qos::Z_PRIORITY_DEFAULT
            ),
            $crate::option_defaults::preset!($options, is_express: bool = false),
            #[cfg(feature = "locality-options-query")]
            $crate::option_defaults::preset!(
                $options,
                allowed_destination: $crate::locality::z_locality_t =
                    $crate::locality::Z_LOCALITY_ANY
            ),
        ]
    };
}

pub(crate) use shape_defaults;

/// The congestion a get's options default to, read from the request default
/// (`CongestionControl::DEFAULT_REQUEST`): pico's request default is BLOCK where the wire's DEFAULT
/// byte is DROP, so a default `z_get` puts a QoS ext on the wire, as pico's own does
/// (`vendor/zenoh-pico/src/api/api.c` @ `z_get_options_default`).
pub(crate) const DEFAULT_GET_CONGESTION: crate::qos::z_congestion_control_t =
    crate::qos::congestion_to_pico(wz_session_core::qos::CongestionControl::DEFAULT_REQUEST);

/// The defaults [`z_get_options_default`] writes: a get's shape at pico's defaults, the moved
/// fields null.
const GET_DEFAULTS: Defaults = defaults!(z_get_options_t, &shape_defaults!(z_get_options_t));

/// Fill default get options (pico `z_get_options_default`,
/// `src/api/api.c:1723-1741`).
///
/// Note `accept_replies` defaults to `Z_REPLY_KEYEXPR_MATCHING_QUERY`, not ANY:
/// `z_reply_keyexpr_default()` is `Z_REPLY_KEYEXPR_DEFAULT` which is defined as
/// `Z_REPLY_KEYEXPR_MATCHING_QUERY` (`api/constants.h:291`). And `timeout_ms`
/// defaults to **0**, which `z_get` then rewrites to
/// [`Z_GET_TIMEOUT_DEFAULT`] — 0 here means "default", never "infinite".
#[no_mangle]
pub unsafe extern "C" fn z_get_options_default(options: *mut z_get_options_t) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), GET_DEFAULTS) };
}

/// The effective timeout for a get, applying pico's `0 → default` rewrite
/// (`src/api/api.c:1762-1764`).
///
/// R311y326 — the 0->default rewrite here is now redundant with
/// `QueryOptions::effective_timeout_ms`, which resolves `0` to
/// `DEFAULT_QUERY_TIMEOUT_MS` on a `query-timeout` build (this crate composes
/// it). It is kept deliberately: this doc used to warn that wz's `timeout_ms = 0`
/// meant the OPPOSITE ("never expires"), which was true pre-y326 and remains true
/// on a hypothetical `query-timeout`-off build, so rewriting here keeps the C API
/// correct regardless of wz's feature set. The genuinely load-bearing half below
/// is the `u64 -> u32` saturation, which the wz accessor does not do.
///
/// wz's `QueryOptions::timeout_ms` is a `u32`; pico's is a `u64`. A value past
/// `u32::MAX` (~49 days) saturates rather than wrapping — wrapping could turn a
/// huge timeout into a tiny one and expire a get almost immediately, which is
/// the one failure mode worth spending a `min` on.
const fn get_timeout_ms(timeout_ms: u64) -> u32 {
    let effective = if timeout_ms == 0 {
        Z_GET_TIMEOUT_DEFAULT
    } else {
        timeout_ms
    };
    saturated_ms(effective)
}

/// `ms` as wz's `u32` field holds it, saturated rather than wrapped, for the reason
/// [`get_timeout_ms`] records.
const fn saturated_ms(ms: u64) -> u32 {
    if ms > u32::MAX as u64 {
        u32::MAX
    } else {
        ms as u32
    }
}

/// pico's `Z_SELECTOR_TIME` = `"_time="` (`api/constants.h:17`) — the selector
/// key whose presence makes an AUTO consolidation resolve to NONE.
const SELECTOR_TIME: &[u8] = b"_time=";

/// Whether the selector parameters carry a `_time=` range, pico's
/// `_z_strstr(parameters, parameters + parameters_len, Z_SELECTOR_TIME) != NULL`
/// (`src/net/primitives.c:568`).
///
/// A plain substring search, deliberately: unlike `_anyke` (whose responder-side
/// parse enforces `;` boundaries), pico's AUTO resolution really is an
/// unanchored `_z_strstr`, so anchoring it here would DIVERGE — a selector such
/// as `xx_time=1` resolves to NONE in pico and must resolve to NONE here.
fn parameters_has_time_selector(parameters: &[u8]) -> bool {
    parameters
        .windows(SELECTOR_TIME.len())
        .any(|window| window == SELECTOR_TIME)
}

/// The mode pico's `consolidation` names, `None` for AUTO, which each get resolves on its own
/// parameters ([`write_query`]), or `Z_EINVAL` for a value the enum does not name.
///
/// pico resolves AUTO on the CLIENT before encoding
/// (`src/net/primitives.c:567-573`): `_time=` in the selector → NONE (a
/// time-ranged query wants every matching sample), else LATEST. So AUTO never
/// reaches the wire, which is why wz's `ConsolidationMode` has no `Auto`
/// variant to map onto. The rule is `ConsolidationMode::resolve_auto_on`, the one the Rust API
/// resolves by; what is pico's here is only the READING of the time range
/// (`parameters_has_time_selector`, an unanchored `_z_strstr`).
///
/// A value out of pico's enum (a caller writing a raw int) is `Z_EINVAL`: pico would write the raw
/// byte (`codec/message.c:401` encodes any value but AUTO), which no peer's enum names.
const fn consolidation_of(
    consolidation: z_consolidation_mode_t,
) -> Result<Option<ConsolidationMode>, ZResult> {
    match consolidation {
        Z_CONSOLIDATION_MODE_AUTO => Ok(None),
        Z_CONSOLIDATION_MODE_NONE => Ok(Some(ConsolidationMode::None)),
        Z_CONSOLIDATION_MODE_MONOTONIC => Ok(Some(ConsolidationMode::Monotonic)),
        Z_CONSOLIDATION_MODE_LATEST => Ok(Some(ConsolidationMode::Latest)),
        _ => Err(Z_EINVAL),
    }
}

// --- z_get -----------------------------------------------------------------

/// Where a get door's options struct holds what it moves into the get: the value's payload and
/// encoding, the attachment, the source info and the cancellation token, each null where the
/// struct has no such field. Read by the door that knows the struct, typed
/// (`z_get_options_t::moved_at`, `z_querier_get_options_t::moved_at`,
/// `z_liveliness_get_options_t::moved_at`), and taken there once ([`moved_in`]).
#[derive(Clone, Copy)]
pub(crate) struct MovedAt {
    pub(crate) payload: *mut z_moved_bytes_t,
    pub(crate) encoding: *mut c_void,
    pub(crate) attachment: *mut z_moved_bytes_t,
    #[cfg(feature = "unstable-api")]
    pub(crate) source_info: *const crate::pubsub::z_source_info_t,
    #[cfg(feature = "unstable-api")]
    pub(crate) token: *mut crate::cancellation::z_moved_cancellation_token_t,
}

impl MovedAt {
    /// Whether no part of the query's value is moved in: each of its pointers is null. The token is
    /// none of them ([`taken_token`]).
    #[inline(always)]
    fn holds_no_value(&self) -> bool {
        #[cfg(feature = "unstable-api")]
        let unsourced = self.source_info.is_null();
        #[cfg(not(feature = "unstable-api"))]
        let unsourced = true;
        self.payload.is_null() && self.encoding.is_null() && self.attachment.is_null() && unsourced
    }

    /// What NULL options hold: nothing moved in.
    pub(crate) const NONE: Self = Self {
        payload: core::ptr::null_mut(),
        encoding: core::ptr::null_mut(),
        attachment: core::ptr::null_mut(),
        #[cfg(feature = "unstable-api")]
        source_info: core::ptr::null(),
        #[cfg(feature = "unstable-api")]
        token: core::ptr::null_mut(),
    };
}

impl z_get_options_t {
    /// Where these options hold what they move into a get.
    pub(crate) fn moved_at(&self) -> MovedAt {
        MovedAt {
            payload: self.payload,
            encoding: self.encoding.cast(),
            attachment: self.attachment,
            #[cfg(feature = "unstable-api")]
            source_info: self.source_info,
            #[cfg(feature = "unstable-api")]
            token: self.cancellation_token,
        }
    }
}

/// A payload or an attachment a get's options moved in, read for the call as a put reads it
/// (`crate::bytes::take_moved_bytes`): where it lies, a borrow of a callback's sample
/// included, as the get is asked within the call; a chain joined in one piece, and with no room
/// for the join refused once the get's closure is adopted ([`adopted`]).
type MovedBytes = Result<Option<crate::bytes::ByteBuf>, crate::bytes::NoRoom>;

/// Write into `query` what a get's options holding these pico values state of it: its target,
/// the consolidation it names (`None` for AUTO, which [`write_query`] resolves on the get's
/// parameters), its timeout, whether it accepts replies on any key, its request QoS and where it
/// may go. Read off `z_get_options_t` by each get of the session, and off `z_querier_options_t`
/// once, at the querier's declaration, whose write filter's row keeps it for every get through it
/// ([`state_query`]).
///
/// `Z_QUERY_TARGET_BEST_MATCHING` is the default the query leaves unset; a target set is the
/// get's own, kept with it as pico keeps `pq->_target`, and its
/// Request carries none where the session's form omits it (`request-target`). Accepting replies
/// on any key is not a wire field: pico transmits it by APPENDING `_anyke` to the parameter list
/// (`src/net/primitives.c:575-578` + `codec/message.c:413-425`), which [`write_query`] does. The
/// congestion, priority and express flag are packed as pico packs them onto the Request's
/// `_z_n_qos_t` (`vendor/zenoh-pico/src/api/api.c` @
/// `_z_n_qos_t qos = _z_n_qos_make(opt.is_express, opt.congestion_control == Z_CONGESTION_CONTROL_BLOCK, opt.priority);`).
/// Out of line: a get of the session and a querier's declaration read it alike, one body for both.
/// A value an enum field does not name is `Z_EINVAL`; the get it states is refused whole, so what
/// it wrote into `query` before the field is never sent.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
pub(crate) fn stated_by(
    query: &mut QueryAsk<'_>,
    target: z_query_target_t,
    consolidation: z_consolidation_mode_t,
    timeout_ms: u64,
    accept_replies: z_reply_keyexpr_t,
    congestion_control: crate::qos::z_congestion_control_t,
    priority: crate::qos::z_priority_t,
    is_express: bool,
    destination: Locality,
) -> Result<(), ZResult> {
    query.parts.target = match target {
        Z_QUERY_TARGET_BEST_MATCHING => None,
        Z_QUERY_TARGET_ALL => Some(QueryTarget::All),
        Z_QUERY_TARGET_ALL_COMPLETE => Some(QueryTarget::AllComplete),
        _ => return Err(Z_EINVAL),
    };
    query.parts.consolidation = consolidation_of(consolidation)?;
    query.parts.timeout_ms = get_timeout_ms(timeout_ms);
    query.parts.anyke = match accept_replies {
        crate::reply_keyexpr::Z_REPLY_KEYEXPR_ANY => true,
        crate::reply_keyexpr::Z_REPLY_KEYEXPR_MATCHING_QUERY => false,
        _ => return Err(Z_EINVAL),
    };
    query.parts.qos = QosLevel::from_parts(
        crate::qos::priority_of(priority)?,
        crate::qos::congestion_of(congestion_control)?,
        is_express,
    );
    query.allowed_destination = destination;
    Ok(())
}

/// Write into `query` what a NULL options pointer of either door states: the values
/// `z_get_options_default` and `z_querier_options_default` write, as pico reads a NULL pointer as
/// its defaults (`api.c:1756-1761`). The destination is the locality of every entity of the build
/// without `locality-options-query`'s field (`Z_FEATURE_LOCAL_QUERYABLE` defaults to 0):
/// `Locality::Remote` without `local-queryable`, as a default pico build has no local queryable
/// for a get to reach, and `Locality::Any` with it, the session's policy deciding. A get that
/// reaches the session's own queryables does so inside the call, on the calling thread, as pico's
/// `_z_session_deliver_query_locally` does; see the argument above [`reply_callback`] for what
/// each arm means for the reply callback.
pub(crate) fn state_defaults(query: &mut QueryAsk<'_>) {
    query.parts.target = None;
    query.parts.consolidation = None;
    query.parts.timeout_ms = get_timeout_ms(0);
    query.parts.anyke = false;
    query.parts.qos = QosLevel::from_parts(
        wz_session_core::qos::Priority::Data,
        wz_session_core::qos::CongestionControl::DEFAULT_REQUEST,
        false,
    );
    query.allowed_destination = crate::locality::default_locality!("local-queryable");
}

/// Write into the query `$query` what the options `$options` state of it ([`stated_by`]): a
/// `z_get_options_t` or a `z_querier_options_t`, which declare these fields under one name each.
/// `Z_EINVAL` for a value of an enum field the enum does not name.
macro_rules! state_query {
    ($query:expr, $options:expr) => {{
        let options = $options;
        #[cfg(feature = "locality-options-query")]
        let destination = $crate::locality::locality_of(options.allowed_destination);
        // Without the field a get takes the locality of every entity of the build: remote only
        // without the delivery, as pico's without `Z_FEATURE_LOCAL_QUERYABLE`, and every one with
        // it, the session's policy deciding.
        #[cfg(not(feature = "locality-options-query"))]
        let destination: Result<_, $crate::result::ZResult> =
            Ok($crate::locality::default_locality!("local-queryable"));
        destination.and_then(|destination| {
            $crate::get::stated_by(
                $query,
                options.target,
                options.consolidation.mode,
                options.timeout_ms,
                options.accept_replies,
                options.congestion_control,
                options.priority,
                options.is_express,
                destination,
            )
        })
    }};
}

pub(crate) use state_query;

/// Complete the query a get stated in `query` ([`stated_by`], [`state_defaults`], or a querier's
/// row) for its `parameters`, where the get's frame holds them: the parameters are the caller's, followed by pico's implicit `_anyke` where the
/// get accepts any key and the caller did not write it, a bare one (pico's own guard, "extra
/// _anyke parameter only if it's not already in the parameters list"), so the caller's parameters
/// are not copied to append it and a flag written by hand is not sent twice. An AUTO consolidation
/// is resolved on the parameters' time range.
// Out of line: the doors of each kind of get share this one body, as the one door did.
#[inline(never)]
fn write_query<'a>(query: &mut QueryAsk<'a>, parameters: &'a [u8]) {
    let parts = &mut query.parts;
    parts.parameters = parameters;
    // pico's `pen_qry->_anyke` is the OR of the option and the selector the caller wrote by hand:
    // `_anyke_in_parameters || _anyke_option` (`vendor/zenoh-pico/src/net/primitives.c` @
    // `pq->_anyke = _anyke_in_parameters || _anyke_option;`). The get's row judges each reply by
    // the acceptance it reads off the query in the session's dialect, zenoh-pico's for this ABI, so
    // the door judges none.
    parts.anyke = parts.anyke && !parameters_has_anyke(parameters);
    parts.consolidation = Some(ConsolidationMode::resolve_auto_on(
        parts.consolidation,
        parameters_has_time_selector(parameters),
    ));
    parts.compose();
}

/// Lend `query` the value, its encoding, the source info and the attachment a get's options moved
/// in, where the get's frame holds them, so a get copies none of them: a get with no encoding of
/// its own sends its value with `fallback`, a querier's. No bytes under the zero encoding are no
/// value (`wz_session_core::query_parts::QueryParts::value`).
#[inline(always)]
fn lend_value<'a>(
    query: &mut QueryAsk<'a>,
    payload: &'a MovedBytes,
    attachment: &'a MovedBytes,
    encoding: &'a Option<crate::encoding::OwnedEncoding>,
    fallback: Option<EncodingRef<'a>>,
    source_info: Option<&'a wz_session_core::sample::SourceInfo>,
) {
    let lent = |slot: &'a MovedBytes| match slot {
        Ok(Some(bytes)) => bytes.flat().unwrap_or_default(),
        _ => &[],
    };
    let encoding = encoding
        .as_ref()
        .map(crate::encoding::OwnedEncoding::view)
        .or(fallback)
        .unwrap_or(EncodingRef {
            packed_id: 0,
            schema: None,
        });
    query.parts.value = Some((encoding, lent(payload)));
    query.parts.source_info = source_info;
    query.parts.attachment = lent(attachment);
}

/// The get's closure, adopted and nulled at its source as pico does. A null `callback` is
/// `Z_ERR_NULL`; from here every refusal of the get reports it over by the closure's drop.
///
/// # Safety
/// `callback` must be null or a valid moved reply closure.
#[inline(always)]
unsafe fn adopted(callback: *mut z_moved_closure_reply_t) -> Result<CReplyClosure, ZResult> {
    if callback.is_null() {
        return Err(Z_ERR_NULL);
    }
    // SAFETY: the caller's.
    Ok(unsafe { adopt_reply_closure(callback) })
}

/// What a query's options moved in of its value, taken once, first, so it is let go of on every
/// path: the payload and its encoding, the attachment and the source info. The cancellation token
/// is taken beside it ([`taken_token`]), the engine's to keep past the query it lends.
struct Moved(core::mem::ManuallyDrop<MovedParts>);

/// The parts of [`Moved`].
struct MovedParts {
    payload: MovedBytes,
    attachment: MovedBytes,
    encoding: Option<crate::encoding::OwnedEncoding>,
    source_info: Option<wz_session_core::sample::SourceInfo>,
}

impl Drop for Moved {
    // Out of line: the doors of each kind of get share this one body, as they do [`Moved::take`].
    #[inline(never)]
    fn drop(&mut self) {
        // SAFETY: the parts are let go of here alone, and not reached after.
        unsafe { core::mem::ManuallyDrop::drop(&mut self.0) }
    }
}

impl Moved {
    fn of(parts: MovedParts) -> Self {
        Self(core::mem::ManuallyDrop::new(parts))
    }

    /// Take what `at` holds of a value, written where `moved` lies.
    ///
    /// # Safety
    /// Each pointer of `at` is null or a moved value of its kind this crate produced, its source
    /// info null or a valid one.
    // Out of line: the doors of each kind of get share this one body, as the one door did.
    #[inline(never)]
    unsafe fn take(at: &MovedAt, moved: &mut Option<Self>) {
        // SAFETY: the caller's.
        *moved = Some(unsafe {
            Self::of(MovedParts {
                payload: crate::bytes::take_moved_bytes(at.payload),
                attachment: crate::bytes::take_moved_bytes(at.attachment),
                encoding: crate::encoding::take_moved_encoding(at.encoding),
                #[cfg(feature = "unstable-api")]
                source_info: crate::pubsub::source_info_hint_of(at.source_info),
                #[cfg(not(feature = "unstable-api"))]
                source_info: None,
            })
        });
    }

    /// The get's closure, adopted ([`adopted`]); then a payload or an attachment that had no room
    /// to be joined refuses the get with its code, so the closure's drop reports the get over.
    ///
    /// # Safety
    /// As [`adopted`].
    #[inline(always)]
    unsafe fn adopt(
        moved: &Option<Self>,
        callback: *mut z_moved_closure_reply_t,
    ) -> Result<CReplyClosure, ZResult> {
        // SAFETY: the caller's.
        let closure = unsafe { adopted(callback) }?;
        match moved.as_ref().map(|moved| &*moved.0) {
            Some(
                MovedParts {
                    payload: Err(no_room),
                    ..
                }
                | MovedParts {
                    attachment: Err(no_room),
                    ..
                },
            ) => Err(crate::bytes::no_room_code(*no_room)),
            _ => Ok(closure),
        }
    }

    /// Lend `query` what the get's options moved in, under `fallback` where they moved no encoding
    /// in (a querier's): of a get that moved nothing in, the fallback alone, over no bytes.
    #[inline(always)]
    fn lend<'a>(
        moved: &'a Option<Self>,
        query: &mut QueryAsk<'a>,
        fallback: Option<EncodingRef<'a>>,
    ) {
        match moved {
            Some(moved) => moved.lend_held(query, fallback),
            None => query.parts.value = fallback.map(|encoding| (encoding, &[][..])),
        }
    }

    /// Lend `query` the value under its encoding, or under `fallback` where the get moved none in
    /// (a querier's), the source info and the attachment, where they lie ([`lend_value`]).
    // Out of line: the doors of each kind of get share this one body, as the one door did.
    #[inline(never)]
    fn lend_held<'a>(&'a self, query: &mut QueryAsk<'a>, fallback: Option<EncodingRef<'a>>) {
        let parts = &*self.0;
        lend_value(
            query,
            &parts.payload,
            &parts.attachment,
            &parts.encoding,
            fallback,
            parts.source_info.as_ref(),
        );
    }
}

/// What a door's options hold, read by `at` and taken: the parts of a value into `moved`, which
/// stays `None` where they move none in, as zenoh-pico's door drops nothing of a null field, so a
/// get that carries no value makes no record of one; and the cancellation token.
///
/// # Safety
/// Each pointer `at` reads is null or a moved value of its kind this crate produced, its source
/// info null or a valid one.
// Out of line: where the options hold the parts is read in a frame that has returned before the
// get is issued.
#[inline(never)]
unsafe fn moved_in(at: impl FnOnce() -> MovedAt, moved: &mut Option<Moved>) -> Option<TokenRef> {
    let at = at();
    // SAFETY: the caller's.
    let token = unsafe { taken_token(at) };
    if !at.holds_no_value() {
        // SAFETY: the caller's.
        unsafe { Moved::take(&at, moved) };
    }
    token
}

/// The cancellation token `at` holds, taken; none in a build without the unstable API, whose
/// options hold none.
///
/// # Safety
/// `at.token` is null or a moved token this crate produced.
#[inline(always)]
unsafe fn taken_token(at: MovedAt) -> Option<TokenRef> {
    #[cfg(feature = "unstable-api")]
    {
        // SAFETY: the caller's.
        unsafe { crate::cancellation::take_moved_cancellation_token(at.token) }
            .map(TokenRef::shared)
    }
    #[cfg(not(feature = "unstable-api"))]
    {
        let _ = at;
        None
    }
}

/// The selector parameters `parameters` points at, `len` bytes; none for a null pointer of no
/// length, and `Z_EINVAL` for one with a length, which each get answers once its session and its
/// key are read (cell `z_get_with_parameters_substr 3 null`).
///
/// # Safety
/// `parameters` must be null or readable for `len` bytes, for as long as the slice is used.
unsafe fn parameters_in<'a>(
    parameters: *const core::ffi::c_char,
    len: usize,
) -> Result<&'a [u8], ZResult> {
    if len == 0 {
        Ok(&[])
    } else if parameters.is_null() {
        Err(Z_EINVAL)
    } else {
        Ok(core::slice::from_raw_parts(parameters.cast::<u8>(), len))
    }
}

/// The session a get is asked on, the get's key, the node it is addressed to (`zext_get`'s
/// destination) or the code that refusal answers, how that node is asked where no link reaches
/// it, and the set of links the get is limited to (`zext_get`'s, `zext_liveliness_get`'s).
pub(crate) struct OnSession {
    pub(crate) zs: *const z_loaned_session_t,
    pub(crate) keyexpr: *const z_loaned_keyexpr_t,
    pub(crate) addressed: Result<Option<SessionZid>, ZResult>,
    pub(crate) fallback: NodeFallback,
    pub(crate) links: DoorLinks,
}

impl OnSession {
    /// What every `z_*` door asks: every node, on every link.
    pub(crate) const fn of(
        zs: *const z_loaned_session_t,
        keyexpr: *const z_loaned_keyexpr_t,
    ) -> Self {
        Self {
            zs,
            keyexpr,
            addressed: Ok(None),
            fallback: NodeFallback::Nothing,
            links: DoorLinks::NONE,
        }
    }
}

/// Adopt a moved reply closure and null the source, exactly as pico does
/// (`_z_closure_reply_t closure = callback->_this._val;
/// z_internal_closure_reply_null(&callback->_this);`).
///
/// From here the returned closure owns the C `drop(context)`, and because that
/// drop IS the get's completion signal, releasing it on an error path correctly
/// reports "this get is over". It is counted in no owner: the get's callback made of it
/// ([`reply_callback`]) holds whom the get is asked under instead.
/// Shared with `z_querier_get` and `z_liveliness_get`, which have the same
/// contract.
///
/// # Safety
/// `callback` must be a non-null, valid moved reply closure.
pub(crate) unsafe fn adopt_reply_closure(callback: *mut z_moved_closure_reply_t) -> CReplyClosure {
    let owned = &mut (*callback)._this;
    let adopted = CReplyClosure::uncounted(owned.context, owned.call, owned.drop);
    *owned = z_owned_closure_reply_t::null_value();
    adopted
}

/// The value of `$result`, or the door's return of the code it was refused with.
macro_rules! or_answer {
    ($result:expr) => {
        match $result {
            Ok(value) => value,
            Err(code) => return code,
        }
    };
}

/// What a get of the session reads of the session it is asked on, once its closure is adopted:
/// the node it is addressed to and how that node is asked where no link reaches it, the links it
/// is limited to, the key as text and the session's engine. The node and the set of links are
/// admitted before the session is read, as the zenoh-c ABI's statement doors answer theirs; a
/// closed session is not judged here: the engine reads the session's life first and refuses the
/// get with zenoh-pico's code for it (`refusal_code`), as zenoh-pico reads it once, in
/// `_z_query`.
struct AskedOn<'a> {
    target_peer: Option<SessionZid>,
    node_fallback: NodeFallback,
    links: EntityLinks,
    keyexpr: &'a str,
    engine: &'a EngineHold,
}

impl OnSession {
    /// What this door names, read where the program lent it.
    ///
    /// # Safety
    /// The session and the key are null or live loans, standing for the call.
    #[inline(always)]
    unsafe fn asked<'a>(&self) -> Result<AskedOn<'a>, ZResult> {
        let target_peer = self.addressed?;
        let links = self.links.admitted_links()?;
        // SAFETY: the caller's: a live loan or null.
        let handle = unsafe { crate::session::session_of(self.zs) }?;
        // SAFETY: the caller's: a live loan or null.
        let keyexpr = unsafe { crate::keyexpr::key_of(self.keyexpr) }?;
        Ok(AskedOn {
            target_peer,
            node_fallback: self.fallback,
            links,
            keyexpr,
            engine: crate::session::engine_held(handle),
        })
    }
}

/// The engine's one issue of the get `order` writes (`wz_capi_coop::Session::issue_get`), its
/// replies handed to `callback` and its end told through the door's half `ext` names, when it
/// names one: an engine that keeps no end of a get refuses it before anything of it is asked, and
/// the get's callback keeps how the end reaches the program, told as the engine lets it go
/// (`crate::callbacks::PicoReply::told`), the door telling nothing of it after. The engine drops
/// the callback once the get is over, within the call for one that reached nobody or was refused:
/// nothing of the get is read after.
// Out of line: the doors of each kind of get share this one body, as the one door did.
#[inline(never)]
fn issue(
    engine: &EngineHold,
    order: &wz_capi_port::GetOrder<'_>,
    token: Option<TokenRef>,
    callback: crate::session::Reply,
    ext: crate::get_end::GetExt,
) -> ZResult {
    #[cfg(feature = "get-options")]
    let callback = or_answer!(crate::get_end::told_callback(callback, ext, engine));
    #[cfg(not(feature = "get-options"))]
    let _ = ext;
    match engine.issue_get(order, token, callback) {
        Ok(_) => Z_OK,
        #[cfg(feature = "call-cause")]
        Err(wz_capi_port::Refusal::Unavailable) if engine.is_in_program_call() => {
            crate::session::refused_in_call()
        }
        Err(refused) => refusal_code(refused, Door::Get),
    }
}

/// The door's own refusal a wz door adds to its upstream twin (`crate::get_end`), answered once
/// the get's closure is adopted; every upstream door hands [`crate::get_end::GetExt::NONE`].
#[inline(always)]
fn door_refused(ext: crate::get_end::GetExt) -> Result<(), ZResult> {
    #[cfg(any(
        feature = "get-options",
        feature = "get-to-peer",
        feature = "switch-doors"
    ))]
    if ext.refused() != Z_OK {
        return Err(ext.refused());
    }
    #[cfg(not(any(
        feature = "get-options",
        feature = "get-to-peer",
        feature = "switch-doors"
    )))]
    let _ = ext;
    Ok(())
}

/// The door of a get of the session (`z_get`, `z_get_with_parameters_substr`, `zext_get`), as
/// zenoh-pico's `z_get_with_parameters_substr`: what the options move in is taken first, so it is
/// let go of on every path; the closure is adopted next, so every refusal after it reports the get
/// over by its drop; the query is written once, from the options, where the order holds it, the
/// get's one record, and handed to the engine's one issue of a get ([`issue`]). A value the
/// options state outside an enum is refused once the closure is adopted; a key the session's gate
/// refuses is refused by the engine before anything is sent, as the declare paths refuse it. A
/// query names the caller's key in its own wire form, as zenoh-pico's `_z_query` does
/// (`_z_declared_keyexpr_alias_to_wire(keyexpr, ...)`). The session is held last, once nothing
/// is left to refuse the get but its engine, which lets the hold go with the get's callback, so the
/// session's close waits for the closure to finish and be dropped.
///
/// There is no zenoh-pico behaviour to mirror for a null callback (zenoh-pico dereferences it and
/// crashes); the standard is the door's own consume-on-every-path contract, as zenoh-pico drops
/// the moved bytes, the encoding and the token at every exit (`src/api/api.c:1753-1786`).
///
/// # Safety
/// The session and the key `on` names are null or live loans; `options` is null or a live
/// struct whose moved fields are null or moved values this crate produced; `parameters` is null or
/// readable for `parameters_len` bytes; `callback` is null or a valid moved reply closure; the door's half of a told get,
/// when `ext` names one, stands for the call.
#[inline(never)]
pub(crate) unsafe fn get_on_session(
    on: OnSession,
    options: *mut z_get_options_t,
    parameters: *const core::ffi::c_char,
    parameters_len: usize,
    callback: *mut z_moved_closure_reply_t,
    ext: crate::get_end::GetExt,
) -> ZResult {
    // SAFETY: the caller's: null or a live struct of this door.
    let options = unsafe { options.as_ref() };
    let mut moved = None;
    let at = || options.map_or(MovedAt::NONE, |options| options.moved_at());
    // SAFETY: as above: each moved field is null or a moved value of its kind.
    let token = unsafe { moved_in(at, &mut moved) };
    // Named by the order until the session is read, which names the key's wire form.
    let literal = WireKey::literal();
    let mut order =
        wz_capi_port::GetOrder::plain("", &literal, wz_capi_port::GetOf::Query(QueryAsk::PLAIN));
    let wz_capi_port::GetOf::Query(query) = &mut order.of else {
        // Never taken: the order was written a query on the line above, which the compiler reads.
        return crate::result::Z_ERR_GENERIC;
    };
    // What the get states of its query, written where the order holds it, refused once the closure
    // is adopted.
    let options_read = match options {
        Some(options) => state_query!(&mut *query, options),
        None => {
            state_defaults(query);
            Ok(())
        }
    };
    // SAFETY: the caller's.
    let closure = or_answer!(unsafe { Moved::adopt(&moved, callback) });
    or_answer!(options_read);
    or_answer!(door_refused(ext));
    // SAFETY: the caller's.
    let asked = or_answer!(unsafe { on.asked() });
    // SAFETY: the caller's.
    let parameters = or_answer!(unsafe { parameters_in(parameters, parameters_len) });
    // SAFETY: the caller's: a live loan.
    let wire = unsafe { wire_key_of(&*on.keyexpr, EngineHold::as_ref(asked.engine)) };
    write_query(query, parameters);
    Moved::lend(&moved, query, None);
    // An engine that cannot honour a set asks no link and the get answers
    // `ZEXT_ERR_UNSUPPORTED` (`refusal::refusal_code`).
    query.links = asked.links.set();
    #[cfg(feature = "entity-link-rules")]
    {
        query.link_rule = asked.links.rule();
    }
    // SAFETY: the door's report stands for the call (`zext_get`'s frame), and the query lends
    // it for the call alone.
    #[cfg(feature = "link-report")]
    if let Some(report) = unsafe { ext.report() } {
        query.link_report = Some(wz_session_core::link_report::ReportRef::of(report));
    }
    // A target reaches here only from `zext_get`'s destination, admitted by the session's
    // snapshot, so only a build whose domain allows the `targeted-query` policy on can be
    // handed one. Read as a `const` item, the domain is decided when the crate is compiled,
    // so a build that allows only off has no addressed path: off costs nothing. An engine that
    // cannot address a get to one node asks no link and the get answers
    // `ZEXT_ERR_UNSUPPORTED`, completed with no reply.
    const TARGETED: bool = crate::get_to_peer::TARGETED_IN_DOMAIN;
    if TARGETED {
        query.target_peer = asked.target_peer;
        query.node_fallback = asked.node_fallback;
    }
    order.keyexpr = asked.keyexpr;
    order.wire = &wire;
    let then = Some(EngineHold::into_let_go(asked.engine.clone()));
    issue(
        asked.engine,
        &order,
        token,
        reply_callback(closure, then),
        ext,
    )
}

/// The door of a get through a querier (`z_querier_get`,
/// `z_querier_get_with_parameters_substr`), as zenoh-pico's: the get is asked under the
/// querier's key, the query its row states and the encoding it was declared with, for the querier
/// as the owner its release ends the get by, on the links its write filter's row keeps, which the
/// engine reads by the filter; refused as zenoh-pico refuses a get on an undeclared querier
/// ([`crate::write_filter::FilterHandle::asked`]). What the options move in, the closure and the
/// query are taken, adopted and written as the session's door does ([`get_on_session`]).
///
/// # Safety
/// `querier` is null or a live loaned querier; `options` is null or a live struct whose moved
/// fields are null or moved values this crate produced; `parameters` is null or readable for
/// `parameters_len` bytes; `callback` is null or a valid moved reply closure.
#[inline(never)]
pub(crate) unsafe fn get_on_querier(
    querier: *const crate::querier::z_loaned_querier_t,
    options: *mut crate::querier::z_querier_get_options_t,
    parameters: *const core::ffi::c_char,
    parameters_len: usize,
    callback: *mut z_moved_closure_reply_t,
) -> ZResult {
    // SAFETY: the caller's: null or a live struct of this door.
    let options = unsafe { options.as_ref() };
    let mut moved = None;
    let at = || options.map_or(MovedAt::NONE, |options| options.moved_at());
    // SAFETY: as above: each moved field is null or a moved value of its kind.
    let token = unsafe { moved_in(at, &mut moved) };
    // SAFETY: the caller's.
    let closure = or_answer!(unsafe { Moved::adopt(&moved, callback) });
    // SAFETY: the caller's: a live loaned querier or null.
    let handle = or_answer!(unsafe { crate::querier::querier_of(querier) });
    let engine = or_answer!(handle.asked());
    // SAFETY: the caller's.
    let parameters = or_answer!(unsafe { parameters_in(parameters, parameters_len) });
    let querier = handle.entity();
    // SAFETY: the querier stands for the call, on the session `engine` holds.
    let wire = unsafe { querier.wire(&engine) };
    let mut order = wz_capi_port::GetOrder {
        filter: Some(querier.id()),
        ..wz_capi_port::GetOrder::plain(
            querier.asked_key(),
            &wire,
            wz_capi_port::GetOf::Query(QueryAsk::PLAIN),
        )
    };
    let wz_capi_port::GetOf::Query(query) = &mut order.of else {
        // Never taken: the order was written a query on the line above, which the compiler reads.
        return crate::result::Z_ERR_GENERIC;
    };
    querier.ask_into(&engine, query);
    write_query(query, parameters);
    // A querier's get is asked for the querier, whose undeclaration ends it by its row.
    query.owner = Some(querier.owner());
    // A get's own encoding wins; without one the value is sent with the encoding the querier was
    // declared with.
    Moved::lend(&moved, query, querier.asked_encoding(&engine));
    // The links its gets go out on are its filter's row's, which the engine reads by the
    // order's filter: the get itself states none.
    query.links = EntityLinks::ANY.set();
    #[cfg(feature = "entity-link-rules")]
    {
        query.link_rule = EntityLinks::ANY.rule();
    }
    // The engine's row of the get holds the closure, whatever the querier does.
    issue(
        &engine,
        &order,
        token,
        reply_callback(closure, None),
        crate::get_end::GetExt::NONE,
    )
}

/// The door of a liveliness snapshot of the tokens alive under the key (`z_liveliness_get`,
/// `zext_liveliness_get`), asked on the links of `on` and, where it names a node, on that node's link
/// alone, every link for the upstream door: the
/// token its options move in is taken first, the closure adopted next, and the snapshot handed to
/// the engine's one issue of a get ([`issue`]) under the key whole, as a declaration-plane
/// Interest on the set of links it states. zenoh-pico's liveliness get keeps no deadline at all
/// (`vendor/zenoh-pico/src/net/liveliness.c` @ `_ZP_UNUSED(timeout_ms);`): the one wz keeps ends it
/// as a query's does (`get-tells-cut-short`).
///
/// # Safety
/// As [`get_on_session`], `options` a liveliness get's.
#[cfg(feature = "liveliness-get")]
#[inline(never)]
pub(crate) unsafe fn snapshot_on_session(
    on: OnSession,
    options: *mut crate::liveliness::z_liveliness_get_options_t,
    callback: *mut z_moved_closure_reply_t,
    ext: crate::get_end::GetExt,
) -> ZResult {
    // SAFETY: the caller's: null or a live struct of this door.
    let options = unsafe { options.as_ref() };
    // SAFETY: as above: its token is null or a moved token.
    let token = unsafe { taken_token(options.map_or(MovedAt::NONE, |options| options.moved_at())) };
    let standing_ms = options.map_or(0, |options| options.timeout_ms);
    // SAFETY: the caller's.
    let closure = or_answer!(unsafe { adopted(callback) });
    or_answer!(door_refused(ext));
    // SAFETY: the caller's.
    let asked = or_answer!(unsafe { on.asked() });
    let wire = WireKey::literal();
    let tokens = wz_capi_port::GetOf::tokens(saturated_ms(standing_ms));
    #[cfg(feature = "get-to-peer")]
    let tokens = tokens.tokens_asked_of(asked.target_peer);
    let order = wz_capi_port::GetOrder {
        links: asked.links.set(),
        ..wz_capi_port::GetOrder::plain(asked.keyexpr, &wire, tokens)
    };
    let then = Some(EngineHold::into_let_go(asked.engine.clone()));
    issue(
        asked.engine,
        &order,
        token,
        reply_callback(closure, then),
        ext,
    )
}

/// Send a distributed query (pico `z_get`). Consumes the moved closure and the
/// moved `options->payload` / `options->attachment`.
///
/// `parameters` is a NUL-terminated C string; pico's own `z_get` is exactly this
/// `strlen` delegation to [`z_get_with_parameters_substr`]
/// (`src/api/api.c:1743-1746`).
///
/// Of `options`: `payload`, `attachment`, `target`, `timeout_ms` and
/// `accept_replies` are honoured — the last on BOTH halves (the `_anyke`
/// selector append and the get's row, which judges each reply's key).
///
/// `consolidation` is TRANSMITTED but not applied: see `THE CONSOLIDATION
/// DIVERGENCE` in the module doc. `encoding` is unreachable (opaque, no exported
/// constructor).
///
/// R311y551 — `congestion_control` / `priority` / `is_express` are HONOURED.
/// This paragraph used to record them as "carried for layout and dropped — a
/// NAMED DIVERGENCE ... wz's `QueryOptions` has no QoS arm to route them to",
/// which was an accurate description of a missing seam rather than of a design
/// choice. The seam now exists (`QueryOptions::qos` ->
/// `QueryMetadata::qos` -> `RequestQueryBuilder::request_qos`), so the three
/// pack into the `_z_n_qos_t` byte on the Request exactly as pico's `z_get`
/// does (`api.c:1773`).
#[no_mangle]
pub unsafe extern "C" fn z_get(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    parameters: *const core::ffi::c_char,
    callback: *mut z_moved_closure_reply_t,
    options: *mut z_get_options_t,
) -> ZResult {
    let len = crate::abi::c_str_len(parameters);
    z_get_with_parameters_substr(zs, keyexpr, parameters, len, callback, options)
}

/// Send a distributed query with explicitly-sized parameters (pico
/// `z_get_with_parameters_substr`) — the variant for a selector that is a
/// SUBSTRING of a larger buffer and so not NUL-terminated at its end.
#[no_mangle]
pub unsafe extern "C" fn z_get_with_parameters_substr(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    parameters: *const core::ffi::c_char,
    parameters_len: usize,
    callback: *mut z_moved_closure_reply_t,
    options: *mut z_get_options_t,
) -> ZResult {
    guarded(|| {
        get_on_session(
            OnSession::of(zs, keyexpr),
            options,
            parameters,
            parameters_len,
            callback,
            crate::get_end::GetExt::NONE,
        )
    })
}

// --- loaned-reply accessors ------------------------------------------------

/// Whether the reply is a data reply rather than an error (pico
/// `z_reply_is_ok`). A null / spent reply reports `false`, the conservative
/// answer (pico would dereference and crash).
#[no_mangle]
pub unsafe extern "C" fn z_reply_is_ok(reply: *const z_loaned_reply_t) -> bool {
    guard_val(|| reply_marshal(reply).is_some_and(|marshal| marshal.is_ok))
}

/// Borrow a data reply's sample (pico `z_reply_ok`). The C side must check
/// [`z_reply_is_ok`] first — pico documents the same precondition; here a
/// mismatched call yields null rather than a garbage sample.
///
/// Read the sample's Put/Del discriminant with `z_sample_kind`: R3a's
/// `z_query_reply_del` can produce a Del reply, whose payload is legitimately
/// empty.
#[no_mangle]
pub unsafe extern "C" fn z_reply_ok(reply: *const z_loaned_reply_t) -> *const z_loaned_sample_t {
    guard_val(|| match reply_marshal(reply) {
        Some(marshal) if marshal.is_ok => marshal.sample_loan(),
        _ => core::ptr::null(),
    })
}

/// Borrow an error reply's error (pico `z_reply_err`). Null unless the reply is
/// an Err — the mirror of [`z_reply_ok`]'s gate.
#[no_mangle]
pub unsafe extern "C" fn z_reply_err(
    reply: *const z_loaned_reply_t,
) -> *const z_loaned_reply_err_t {
    guard_val(|| match reply_marshal(reply) {
        Some(marshal) if !marshal.is_ok => marshal.err_cell.get().cast_const().cast(),
        _ => core::ptr::null(),
    })
}

/// A reply a program keeps, for the tests of what holds one.
#[cfg(test)]
pub(crate) fn kept_for_test() -> z_owned_reply_t {
    let view = ReplyRef::new(1, "demo/kept", ReplyKind::Put, b"v");
    lent_marshal(&view, true, |lent| {
        let cell = crate::abi::Cell::lending(core::ptr::from_ref(lent));
        // SAFETY: an owned reply of this frame, whose null value is all zero bits, and a cell read
        // while the reply is lent.
        unsafe {
            let mut kept: z_owned_reply_t = core::mem::zeroed();
            assert_eq!(z_reply_clone(&mut kept, cell.as_loaned()), Z_OK);
            kept
        }
    })
}

/// An owned reply of a loaned one (pico `z_reply_clone`): a copy of one lent to a callback, one
/// owner more of one kept already.
///
/// Routed through the SAME `keep_reply` `z_reply_take_from_loaned` keeps a lent reply with, so the
/// two cannot diverge.
///
/// # Safety
/// `dst` must be valid and writable; `this_` must be null or a live loaned
/// reply.
#[no_mangle]
pub unsafe extern "C" fn z_reply_clone(
    dst: *mut z_owned_reply_t,
    this_: *const z_loaned_reply_t,
) -> ZResult {
    guarded(|| {
        crate::abi::element_copy_into(
            dst.cast(),
            this_.cast(),
            <z_owned_reply_t>::facts(),
            <z_owned_reply_t>::KEEP_COPY,
        )
    })
}

/// The global id of the entity that sent a reply (pico
/// `z_reply_replier_id`), `false` when the reply carried none.
///
/// The id is the one the Response names in its responder extension, for an Ok
/// reply and an Err alike, and not the source of the reply's sample: a reply
/// routed through a node, or one whose queryable stated a source info of its own,
/// names a source other than its replier. `false`, with `out_id` left as it
/// was, where the id names neither a node nor an entity, as pico's
/// `_z_entity_global_id_check` judges it (`vendor/zenoh-pico/src/api/api.c` @
/// `if (_z_entity_global_id_check(&reply->data.replier_id)) {`): a Response with
/// no responder extension, whose id pico leaves all zero.
///
/// # Safety
/// `reply` must be null or a live loaned reply; `out_id` must be null or valid
/// and writable.
#[cfg(feature = "unstable-api")]
#[no_mangle]
pub unsafe extern "C" fn z_reply_replier_id(
    reply: *const z_loaned_reply_t,
    out_id: *mut crate::entity::z_entity_global_id_t,
) -> bool {
    guard_val(|| {
        if out_id.is_null() {
            return false;
        }
        let Some(marshal) = reply_marshal(reply) else {
            return false;
        };
        let replier = marshal.replier;
        if replier.zid.id == crate::zid::z_id_t::empty().id && replier.eid == 0 {
            return false;
        }
        *out_id = replier;
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytes::ByteBuf;

    /// A Put reply of `"demo/stamped"` whose timestamp, when it has one, is held as parts, as every
    /// record states it.
    fn stamped(time: Option<u64>) -> ReplyRef<'static> {
        ReplyRef {
            timestamp: time
                .map(|time| wz_session_core::reply_stage::TimestampParts { time, zid: &[7, 8] }),
            ..ReplyRef::new(1, "demo/stamped", ReplyKind::Put, b"v")
        }
    }

    /// `then` of the marshal a callback is lent for `view`, as a get's callback is lent it.
    fn lent_reply<R>(view: &ReplyRef<'_>, then: impl FnOnce(&ReplyMarshal) -> R) -> R {
        lent_marshal(view, true, then)
    }

    /// `then` of a reply kept of the lent `lent`, written where it lies and let go of after.
    fn kept_reply<R>(lent: &ReplyMarshal, then: impl FnOnce(&ReplyMarshal) -> R) -> R {
        let mut at = core::mem::MaybeUninit::<KeptReply>::uninit();
        // SAFETY: a place of its own for the kept reply, written whole, read where it lies and
        // dropped once.
        unsafe {
            KeptReply::write_at(at.as_mut_ptr(), lent, crate::bytes::LayIn::ARENA)
                .expect("room for the copy");
            let answer = then(&(*at.as_ptr()).marshal);
            core::ptr::drop_in_place(at.as_mut_ptr());
            answer
        }
    }

    /// A reply names the node at the far end of its link where its engine stated one, and a copy
    /// kept past its callback keeps it; a reply its engine stated none for is answered as one of no
    /// link. Turned red by a marshal that does not read it off its view (`ReplyMarshal::sample_of`) or a
    /// kept copy that drops it (`SampleParts::write_kept`).
    #[cfg(feature = "link-peer")]
    #[test]
    fn a_reply_and_its_kept_copy_name_the_link_peer() {
        use crate::result::{ZEXT_ERR_NOT_FOUND, ZEXT_ERR_UNSUPPORTED, Z_OK};
        let read = |marshal: &ReplyMarshal| {
            let mut out = crate::zid::z_id_t { id: [0; 16] };
            let cell = crate::abi::Cell::lending(marshal);
            let loaned = cell.as_loaned::<z_loaned_reply_t>();
            // SAFETY: a reply this crate marshalled, and an out of this frame.
            let code = unsafe { crate::link_peer::zext_reply_get_link_peer(loaned, &mut out) };
            (code, out.id)
        };
        let mut id = [0u8; 16];
        id[..4].copy_from_slice(&[0xc1; 4]);
        let (named, none) = if crate::link_peer::CARRIED {
            ((Z_OK, id), ZEXT_ERR_NOT_FOUND)
        } else {
            ((ZEXT_ERR_UNSUPPORTED, [0; 16]), ZEXT_ERR_UNSUPPORTED)
        };
        let view = stamped(Some(42));
        let linked = ReplyRef {
            link_peer: wz_session_core::session_zid::SessionZid::new(&[0xc1; 4]).ok(),
            ..view
        };
        lent_reply(&linked, |marshal| {
            assert_eq!(read(marshal), named);
            kept_reply(marshal, |kept| {
                assert_eq!(read(kept), named, "the kept copy keeps it");
            });
        });
        lent_reply(&view, |plain| {
            assert_eq!(read(plain).0, none, "a reply of no link");
        });
    }

    /// A reply's payload is read where the view holds it, with nothing copied for the callback,
    /// and a reply kept past it holds a copy of its own.
    #[test]
    fn a_reply_reads_its_payload_in_place_and_a_kept_one_copies_it() {
        let view = stamped(Some(42));
        let read = |marshal: &ReplyMarshal| {
            // SAFETY: the marshal is bound and alive while it is read.
            unsafe {
                crate::bytes::bytes_ref(crate::pubsub::z_sample_payload(marshal.sample_loan()))
                    .expect("a payload")
                    .as_slice()
                    .as_ptr()
            }
        };
        lent_reply(&view, |marshal| {
            assert_eq!(
                read(marshal),
                view.payload.flat().expect("one slice").as_ptr(),
                "read where the view holds it"
            );
            kept_reply(marshal, |kept| {
                assert_ne!(
                    read(kept),
                    view.payload.flat().expect("one slice").as_ptr(),
                    "the kept reply owns its bytes"
                );
            });
        });
    }

    /// What a C reply callback read of the reply it was handed, through the program's accessors.
    #[derive(Debug, Default, PartialEq)]
    struct ReadReply {
        calls: usize,
        ok: bool,
        key: String,
        payload: Option<Vec<u8>>,
    }

    unsafe extern "C" fn read_reply(reply: *mut z_loaned_reply_t, context: *mut c_void) {
        let read = &mut *context.cast::<ReadReply>();
        read.calls += 1;
        read.ok = z_reply_is_ok(reply);
        let payload = if read.ok {
            let sample = z_reply_ok(reply);
            read.key = crate::keyexpr::keyexpr_str(crate::pubsub::z_sample_keyexpr(sample))
                .expect("a key")
                .to_owned();
            crate::pubsub::z_sample_payload(sample)
        } else {
            z_reply_err_payload(z_reply_err(reply))
        };
        read.payload = crate::bytes::bytes_ref(payload).map(|bytes| bytes.as_slice().to_vec());
    }

    /// A get's callback hands its C closure a reply whose accessors read what the record holds: a
    /// data reply's key and payload, and an error's payload. Turned red by a hand-out that passes
    /// the program another pointer or context.
    #[test]
    fn a_gets_callback_reads_through_its_accessors_what_the_reply_holds() {
        let mut read = ReadReply::default();
        let context = (&mut read as *mut ReadReply).cast::<c_void>();
        let callback = reply_callback(
            CReplyClosure::uncounted(context, Some(read_reply), None),
            None,
        );
        let hand = |reply: &ReplyRef<'_>| {
            wz_session_core::callbacks::GetCallback::hand(&callback, reply, true);
            // SAFETY: the context is `read`, which the callback wrote and returned from.
            unsafe { core::mem::take(&mut *context.cast::<ReadReply>()) }
        };
        assert_eq!(
            hand(&stamped(Some(42))),
            ReadReply {
                calls: 1,
                ok: true,
                key: "demo/stamped".to_owned(),
                payload: Some(b"v".to_vec()),
            }
        );
        assert_eq!(
            hand(&ReplyRef::new(2, "", ReplyKind::Err, b"boom")),
            ReadReply {
                calls: 1,
                ok: false,
                key: String::new(),
                payload: Some(b"boom".to_vec()),
            }
        );
        drop(callback);
    }

    /// The time of the timestamp a C reply callback's sample shows, `None` for one it shows none.
    unsafe extern "C" fn read_stamp(reply: *mut z_loaned_reply_t, context: *mut c_void) {
        let stamp = crate::pubsub::z_sample_timestamp(z_reply_ok(reply));
        *context.cast::<Option<u64>>() =
            (!stamp.is_null()).then(|| crate::pubsub::z_timestamp_ntp64_time(stamp));
    }

    /// A get's callback shows its C closure the reply's timestamp only when it is told to, the
    /// marshal hiding it rather than the reply being copied without it, as a subscriber's sample
    /// is: the get that shows timestamps reads the record's, the one that does not reads none.
    /// Turned red by a hand-out that drops the flag (`ReplyMarshal::write_lent` lending with `true`)
    /// or reads the record's timestamp whatever it is told.
    #[test]
    fn a_gets_callback_shows_the_timestamp_only_when_told() {
        let mut seen: Option<u64> = Some(0);
        let context = (&mut seen as *mut Option<u64>).cast::<c_void>();
        let callback = reply_callback(
            CReplyClosure::uncounted(context, Some(read_stamp), None),
            None,
        );
        let hand = |shows: bool| {
            wz_session_core::callbacks::GetCallback::hand(&callback, &stamped(Some(42)), shows);
            // SAFETY: the context is `seen`, which the callback wrote and returned from.
            unsafe { *context.cast::<Option<u64>>() }
        };
        assert_eq!(hand(true), Some(42), "shown");
        assert_eq!(hand(false), None, "hidden");
        drop(callback);
    }

    /// A reply's payload, attachment and schema are lent the program each in one piece where its
    /// answerer lends them, nothing copied for the call, and a reply kept past it holds each whole
    /// in its own. Turned red by a part laid elsewhere for the call (`lent_marshal`), one read in
    /// another's place, or a kept copy that reads its answerer's bytes (`SampleParts::write_kept`).
    #[test]
    fn a_reply_lends_each_part_where_it_lies_and_keeps_it_whole() {
        let view = ReplyRef {
            encoding: Some((0x0B, Some(ReplyRun::of(b"text")))),
            attachment: Some(ReplyRun::of(b"ATTACHED")),
            ..stamped(Some(42))
        };
        let parts = |marshal: &ReplyMarshal| {
            let sample = marshal.sample_loan();
            // SAFETY: the sample is the marshal's, alive and bound while it is read.
            unsafe {
                [
                    crate::bytes::bytes_ref(crate::pubsub::z_sample_payload(sample))
                        .and_then(ByteBuf::flat),
                    crate::bytes::bytes_ref(crate::pubsub::z_sample_attachment(sample))
                        .and_then(ByteBuf::flat),
                    crate::encoding::encoding_view(crate::pubsub::z_sample_encoding(sample))
                        .and_then(|view| view.schema),
                ]
                .map(|part| part.map(|part| (part.as_ptr(), part.to_vec())))
            }
        };
        let schema = view.encoding.and_then(|(_, schema)| schema);
        let lent_at =
            [Some(view.payload), view.attachment, schema].map(|run| run.and_then(|run| run.flat()));
        let (lent, kept) = lent_reply(&view, |marshal| {
            (parts(marshal), kept_reply(marshal, parts))
        });
        assert_eq!(
            lent,
            lent_at.map(|part| part.map(|part| (part.as_ptr(), part.to_vec())))
        );
        for (kept, lent) in kept.into_iter().zip(lent_at) {
            let (kept, lent) = (kept.expect("kept"), lent.expect("lent"));
            assert_eq!(kept.1, lent);
            assert_ne!(kept.0, lent.as_ptr(), "a copy");
        }
    }

    /// A reply and a reply error are cloned through one body: each owned copy holds a kept reply
    /// of its own, a null destination is refused, and a null source is refused with the
    /// destination left null whatever it held.
    ///
    /// # Control
    ///
    /// A body that does not null the destination before it refuses a null source leaves the
    /// stale handle in place and reds the last assertion.
    #[test]
    fn both_reply_clones_keep_a_copy_through_one_body() {
        lent_reply(&stamped(Some(42)), both_clones_of);
    }

    /// [`both_reply_clones_keep_a_copy_through_one_body`] of the reply `marshal` lent.
    fn both_clones_of(marshal: &ReplyMarshal) {
        let cell = crate::abi::Cell::lending(marshal);
        let at = cell.as_loaned::<c_void>();
        // SAFETY: a bound marshal, as a callback is lent it; each clone is dropped once, and the
        // stale handle below is never read.
        unsafe {
            let mut reply: z_owned_reply_t = core::mem::zeroed();
            assert_eq!(z_reply_clone(&mut reply, at.cast()), Z_OK);
            assert!(!reply.handle.is_null());
            assert_ne!(
                reply.handle.cast_const(),
                core::ptr::from_ref(marshal).cast::<c_void>(),
                "a copy of its own"
            );
            let mut err = z_owned_reply_err_t {
                handle: core::ptr::null_mut(),
                _pad: [0u8; REPLY_ERR_BYTES - core::mem::size_of::<*mut c_void>()],
            };
            assert_eq!(z_reply_err_clone(&mut err, at.cast()), Z_OK);
            assert!(!err.handle.is_null());
            assert_ne!(err.handle, reply.handle, "each clone keeps its own");
            z_reply_drop(z_reply_move(&mut reply));
            z_reply_err_drop(z_reply_err_move(&mut err));

            assert_eq!(z_reply_clone(core::ptr::null_mut(), at.cast()), Z_ERR_NULL);
            err.handle = at.cast_mut().cast::<c_void>();
            assert_eq!(z_reply_err_clone(&mut err, core::ptr::null()), Z_ERR_NULL);
            assert!(
                err.handle.is_null(),
                "a refused clone leaves its destination null"
            );
        }
    }

    /// A count goes from its one owner to the most it holds and back, one short of the word that says a
    /// reply is the image's, which no hold and no release moves. Turned red by a count that reaches
    /// that word (`Holders::hold_once_more`), a release of it that counts, or a last owner that is
    /// not told so (`Holders::let_go_once`).
    #[test]
    fn a_count_of_owners_stops_short_of_the_images_word() {
        let lent = Holders::of(0);
        assert_eq!(lent.hold_once_more(), Ok(false));
        assert!(!lent.kept());
        let kept = Holders::of(1);
        assert_eq!(kept.hold_once_more(), Ok(true));
        assert!(kept.shared());
        assert!(!kept.let_go_once(), "one is left");
        assert!(kept.kept() && !kept.shared());
        assert!(kept.let_go_once(), "the last");
        let most = Holders::of(Holders::STANDING - 1);
        let refused = Err(crate::result::Z_ERR_OVERFLOW);
        assert_eq!(most.hold_once_more(), refused);
        assert!(!most.standing());
        let standing = Holders::of(Holders::STANDING);
        assert_eq!(standing.hold_once_more(), Ok(true));
        assert!(!standing.let_go_once());
        assert!(standing.standing() && standing.shared() && standing.kept());
    }

    /// The word that a reply was lost lies in the image, written by nobody: two channels' words, a
    /// clone of one and the error taken out of another each hold it, and none of them counts itself
    /// there. Each says what the session's own reply says, by every reader of an error. Turned red by
    /// a hold or a release that writes the count of the one word (`Holders`), and by a word whose
    /// parts are not the reply's (`LostParts::lying_at`).
    #[test]
    fn the_word_of_a_lost_reply_counts_none_of_its_holders() {
        /// The payload and the packed encoding id of the error at `err`.
        unsafe fn said(err: *const z_loaned_reply_err_t) -> (Vec<u8>, u32) {
            use crate::lent_reply::{z_reply_err_encoding, z_reply_err_payload};
            let payload = crate::bytes::bytes_ref(z_reply_err_payload(err)).expect("a payload");
            let encoding = crate::encoding::encoding_view(z_reply_err_encoding(err));
            (
                payload.as_slice().to_vec(),
                encoding.expect("an encoding").packed_id,
            )
        }
        let view = wz_session_core::reply_sink::reply_lost_reply(0);
        // SAFETY: a lent marshal's error, read while it is lent.
        let own = lent_reply(&view, |lent| unsafe {
            said(lent.err_cell.get().cast_const().cast())
        });
        // SAFETY: owned replies of this frame, null before they are written and dropped once each.
        unsafe {
            let mut words: [z_owned_reply_t; 2] = [core::mem::zeroed(), kept_for_test()];
            for word in &mut words {
                say_lost_in(core::ptr::from_mut(word).cast());
            }
            let marshal = reply_marshal(z_reply_loan(&words[0])).expect("a word");
            let held = marshal.holders.held();
            assert!(marshal.holders.shared(), "a part of it is never taken out");
            let mut clone: z_owned_reply_t = core::mem::zeroed();
            assert_eq!(z_reply_clone(&mut clone, z_reply_loan(&words[0])), Z_OK);
            let mut err = z_owned_reply_err_t {
                handle: core::ptr::null_mut(),
                _pad: [0u8; REPLY_ERR_BYTES - core::mem::size_of::<*mut c_void>()],
            };
            let lent = z_reply_err(z_reply_loan(&words[1]));
            assert_eq!(
                z_reply_err_take_from_loaned(&mut err, lent.cast_mut()),
                Z_OK
            );
            assert_eq!(marshal.holders.held(), held, "four hold it");
            assert_eq!(said(z_reply_err_loan(&err)), own);
            for word in words.iter_mut().chain([&mut clone]) {
                let loaned = z_reply_loan(word);
                assert!(!z_reply_is_ok(loaned));
                assert_eq!(said(z_reply_err(loaned)), own);
                z_reply_drop(z_reply_move(word));
            }
            z_reply_err_drop(z_reply_err_move(&mut err));
            assert_eq!(marshal.holders.held(), held, "and none does");
        }
    }

    /// A kept reply's parts are written where they lie in the copy and read back as the reply lent
    /// them once the lent one is gone: its payload, its attachment and its timestamp. Turned red
    /// by a copy that writes its parts anywhere but its own field (`KeptReply::write_at`)
    /// or reads one part for another.
    #[test]
    fn a_kept_reply_reads_back_the_parts_it_was_lent() {
        let view = ReplyRef {
            attachment: Some(wz_session_core::byte_run::ReplyRun::of(b"att")),
            ..stamped(Some(42))
        };
        lent_reply(&view, |marshal| kept_reply(marshal, kept_parts_read_back));
    }

    /// [`a_kept_reply_reads_back_the_parts_it_was_lent`] of the kept reply `kept`.
    fn kept_parts_read_back(kept: &ReplyMarshal) {
        let sample = kept.sample_loan();
        // SAFETY: the copy is bound and alive while it is read.
        unsafe {
            let bytes = |at| {
                crate::bytes::bytes_ref(at)
                    .expect("a part")
                    .as_slice()
                    .to_vec()
            };
            assert_eq!(bytes(crate::pubsub::z_sample_payload(sample)), b"v");
            assert_eq!(bytes(crate::pubsub::z_sample_attachment(sample)), b"att");
            let stamp = &*crate::pubsub::z_sample_timestamp(sample);
            assert!(stamp.valid);
            assert_eq!(stamp.time, 42);
            assert_eq!(stamp.id.id[..2], [7, 8]);
        }
    }

    /// A reply kept into a claimed slot of a reservation lies there, taking nothing of the arena,
    /// and one past the slot's bytes is refused with `_Z_ERR_SYSTEM_OUT_OF_MEMORY`, its claim
    /// recording it, with no block of the arena taken in the slot's place. Turned red by a copy that
    /// leaves its claim for the arena (`Block::laid`), or a refusal of the slot read as no room
    /// elsewhere.
    #[cfg(feature = "placed-channels")]
    #[test]
    fn a_reply_kept_into_a_claimed_slot_lies_there_and_one_past_it_is_refused() {
        use crate::bytes::block_tests::{arena_free_bytes, blocks_of_an_arena};
        blocks_of_an_arena(crate::process_pool::least_arena_bytes(), |_| {
            let view = stamped(Some(42));
            let short = crate::bytes::Reservation::reserve(1, 1).expect("room");
            let roomy = crate::bytes::Reservation::reserve(1, 1024).expect("room");
            let free = arena_free_bytes();
            let mut claim = short.claim().expect("the slot");
            // SAFETY: a marshal as a callback is lent it, live for the call.
            let refused = lent_reply(&view, |lent| unsafe {
                keep_reply_of(lent, crate::bytes::LayIn::slot(&mut claim))
            });
            assert_eq!(refused, Err(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY));
            assert!(claim.past(), "refused for the slot's bytes");
            assert_eq!(
                arena_free_bytes(),
                free,
                "no block of the arena in the slot's place"
            );
            drop(claim);
            let mut claim = roomy.claim().expect("the slot");
            // SAFETY: as above.
            let kept = lent_reply(&view, |lent| unsafe {
                keep_reply_of(lent, crate::bytes::LayIn::slot(&mut claim))
            })
            .expect("a copy in the slot");
            assert!(!claim.past());
            drop(claim);
            assert_eq!(
                arena_free_bytes(),
                free,
                "the copy took nothing of the arena"
            );
            assert_eq!(roomy.free_slots(), 0);
            // SAFETY: the kept reply's one owner, read while it lives and let go once.
            unsafe {
                let sample = (*kept.cast::<ReplyMarshal>()).sample_loan();
                let payload = crate::bytes::bytes_ref(crate::pubsub::z_sample_payload(sample))
                    .expect("a payload")
                    .as_slice()
                    .to_vec();
                assert_eq!(payload, b"v");
                assert!(let_go_of_reply(kept));
            }
            assert_eq!(roomy.free_slots(), 1, "the slot is free again");
        });
    }

    /// A kept reply cloned is the one object held once more: the clone takes no place of the pool
    /// of replies, reads the reply after the first owner's drop, and the place goes back at the
    /// last owner's drop alone. An owned error of the kept reply is one owner more of it too.
    /// Turned red by a clone of a kept reply that copies it (another handle), or a drop that gives
    /// the place back while an owner still holds it.
    #[test]
    fn a_kept_reply_cloned_is_one_object_given_back_at_its_last_owners_drop() {
        let view = stamped(Some(42));
        // SAFETY: a marshal as a callback is lent it; the first clone is a kept reply of its own,
        // each further owner holds it, and each owner lets it go once.
        unsafe {
            let kept = lent_reply(&view, |lent| {
                keep_reply_of(lent, crate::bytes::LayIn::ARENA).expect("a copy")
            });
            assert_eq!((*kept.cast::<ReplyMarshal>()).holders.held(), 1);
            let again = keep_reply_of(kept.cast::<ReplyMarshal>(), crate::bytes::LayIn::ARENA)
                .expect("one owner more");
            assert_eq!(again, kept, "the one object, no place of its own");
            let mut err = z_owned_reply_err_t {
                handle: core::ptr::null_mut(),
                _pad: [0u8; REPLY_ERR_BYTES - core::mem::size_of::<*mut c_void>()],
            };
            let kept_cell = crate::abi::Cell::lending(kept.cast::<ReplyMarshal>());
            assert_eq!(z_reply_err_clone(&mut err, kept_cell.as_loaned()), Z_OK);
            assert_eq!(
                err.handle, kept,
                "an owned error of it holds the same object"
            );
            assert_eq!((*kept.cast::<ReplyMarshal>()).holders.held(), 3);
            assert!(!let_go_of_reply(kept), "two owners still hold it");
            assert!(!let_go_of_reply(err.handle), "one owner still holds it");
            let marshal = &*again.cast::<ReplyMarshal>();
            let payload =
                crate::bytes::bytes_ref(crate::pubsub::z_sample_payload(marshal.sample_loan()))
                    .expect("a payload");
            assert_eq!(
                view.payload,
                payload.as_slice(),
                "read after the other owners let go"
            );
            assert!(let_go_of_reply(again), "the last owner gives it back");
        }
    }

    /// A kept reply of one owner, never cloned, gives its place back at that owner's drop.
    /// Turned red by a kept reply that counts no owner of its own (its drop would leave it held for
    /// good).
    #[test]
    fn a_kept_reply_of_one_owner_is_given_back_at_its_drop() {
        lent_reply(&stamped(None), |lent| {
            assert_eq!(lent.holders.held(), 0, "no owner holds a lent reply");
            // SAFETY: a marshal as a callback is lent it; its one kept copy is let go of once.
            unsafe {
                let kept = keep_reply_of(lent, crate::bytes::LayIn::ARENA).expect("a copy");
                assert_ne!(
                    kept.cast_const(),
                    core::ptr::from_ref(lent).cast::<c_void>()
                );
                assert!(let_go_of_reply(kept), "its one owner gives it back");
            }
        });
    }

    /// A take of an owned reply moves its cell whole, as zenoh-pico's `f_move` does: the
    /// destination names the one kept reply, no owner more of it, and the owned reply taken from is
    /// left null, so a program that never drops it leaves no count behind and one that drops it
    /// lets go of nothing. Turned red by a take of an owned reply's cell that keeps one owner more
    /// (`reply_holding`), or one that leaves the source naming the reply.
    #[test]
    fn a_take_of_an_owned_reply_moves_it_and_leaves_it_null() {
        lent_reply(&stamped(Some(42)), |lent| {
            let cell = crate::abi::Cell::lending(lent);
            // SAFETY: owned replies of this frame, each dropped once; the lent cell is read while
            // the reply is lent.
            unsafe {
                let mut first: z_owned_reply_t = core::mem::zeroed();
                assert_eq!(z_reply_clone(&mut first, cell.as_loaned()), Z_OK);
                let kept = first.handle.cast::<ReplyMarshal>();
                let mut second: z_owned_reply_t = core::mem::zeroed();
                assert_eq!(
                    z_reply_take_from_loaned(&mut second, z_reply_loan_mut(&mut first)),
                    Z_OK
                );
                assert_eq!(second.handle, kept.cast(), "the one kept reply, moved");
                assert!(!z_internal_reply_check(&first), "the source is left null");
                assert_eq!((*kept).holders.held(), 1, "no owner more");
                z_reply_drop(z_reply_move(&mut first));
                assert_eq!(
                    (*kept).holders.held(),
                    1,
                    "the emptied source let go of nothing"
                );
                assert!(
                    let_go_of_reply(second.handle),
                    "its one owner gives it back"
                );
            }
        });
    }

    /// A reply a callback takes is kept, one owner of it, and the cell it was lent is left empty,
    /// as zenoh-pico's take moves the value out of the loan: the cell reads as no reply for the
    /// rest of the call, and the kept reply reads what was delivered after it. Turned red by a take
    /// that leaves the lent cell naming the call's marshal (`Holding::Lends` in
    /// `crate::abi::element_take_into`).
    #[test]
    fn a_reply_taken_inside_its_callback_outlives_the_call() {
        let view = stamped(Some(42));
        // SAFETY: an owned element's null value is all zero bits.
        let mut owned: z_owned_reply_t = unsafe { core::mem::zeroed() };
        lent_reply(&view, |lent| {
            let mut cell = crate::abi::Cell::lending(lent);
            let at = core::ptr::from_mut(&mut cell).cast::<z_loaned_reply_t>();
            // SAFETY: the reply's cell as a callback is lent it, and an owned reply of this frame.
            unsafe {
                assert_eq!(z_reply_take_from_loaned(&mut owned, at), Z_OK);
                assert!(cell.handle.is_null(), "the lent cell is left empty");
                assert!(z_reply_ok(at).is_null(), "and lends no sample");
            }
        });
        // SAFETY: the owned reply the take wrote, let go of once.
        unsafe {
            let kept = &*owned.handle.cast::<ReplyMarshal>();
            assert_eq!(kept.holders.held(), 1, "one owner of the copy");
            let payload =
                crate::bytes::bytes_ref(crate::pubsub::z_sample_payload(kept.sample_loan()))
                    .expect("a payload");
            assert_eq!(payload.as_slice(), b"v");
            z_reply_drop(z_reply_move(&mut owned));
        }
    }

    /// A take of the sample of a kept reply several owners hold keeps a sample of its own and
    /// leaves the reply's, as each of zenoh-pico's owned replies is its own copy; a take of the
    /// sample of one held once moves it out, the reply left with an empty one. Turned red by a take
    /// that empties a shared reply's sample for every owner (`reply_part_holding`).
    #[test]
    fn a_take_of_a_shared_replys_sample_leaves_it_to_the_other_owners() {
        lent_reply(&stamped(Some(42)), |lent| {
            let cell = crate::abi::Cell::lending(lent);
            // SAFETY: owned replies and samples of this frame, each dropped once.
            unsafe {
                let mut first: z_owned_reply_t = core::mem::zeroed();
                assert_eq!(z_reply_clone(&mut first, cell.as_loaned()), Z_OK);
                let mut second: z_owned_reply_t = core::mem::zeroed();
                assert_eq!(z_reply_clone(&mut second, z_reply_loan(&first)), Z_OK);
                let mut taken: crate::pubsub::z_owned_sample_t = core::mem::zeroed();
                let shared = z_reply_ok(z_reply_loan(&second)).cast_mut();
                assert_eq!(
                    crate::pubsub::z_sample_take_from_loaned(&mut taken, shared),
                    Z_OK
                );
                assert!(crate::pubsub::z_internal_sample_check(&taken));
                let read = |sample| {
                    crate::bytes::bytes_ref(crate::pubsub::z_sample_payload(sample))
                        .map(|bytes| bytes.as_slice().to_vec())
                };
                assert_eq!(
                    read(crate::pubsub::z_sample_loan(&taken)),
                    Some(b"v".to_vec())
                );
                assert_eq!(
                    read(z_reply_ok(z_reply_loan(&first))),
                    Some(b"v".to_vec()),
                    "the other owner still reads it"
                );
                crate::pubsub::z_sample_drop(crate::pubsub::z_sample_move(&mut taken));
                z_reply_drop(z_reply_move(&mut second));

                let alone = z_reply_ok(z_reply_loan(&first)).cast_mut();
                assert_eq!(
                    crate::pubsub::z_sample_take_from_loaned(&mut taken, alone),
                    Z_OK
                );
                assert_eq!(
                    read(crate::pubsub::z_sample_loan(&taken)),
                    Some(b"v".to_vec())
                );
                assert_eq!(read(z_reply_ok(z_reply_loan(&first))), None, "moved out");
                crate::pubsub::z_sample_drop(crate::pubsub::z_sample_move(&mut taken));
                z_reply_drop(z_reply_move(&mut first));
            }
        });
    }

    /// A null owned reply lends an empty cell: it is no Ok reply and no error, as no reply is, and
    /// a copy or a take of it is `Z_OK` with the destination left null. Turned red by a reader
    /// that reads the empty cell's null handle as a marshal, or a copy that refuses it.
    #[test]
    fn a_null_reply_lends_an_empty_one() {
        // SAFETY: owned replies of this frame, nulled before a door reads them.
        unsafe {
            let mut empty: z_owned_reply_t = core::mem::zeroed();
            z_internal_reply_null(&mut empty);
            let loaned = z_reply_loan(&empty);
            assert!(!loaned.is_null(), "a null reply lends its cell");
            assert!(z_reply_ok(loaned).is_null());
            assert!(z_reply_err(loaned).is_null());
            let mut copy: z_owned_reply_t = core::mem::zeroed();
            assert_eq!(z_reply_clone(&mut copy, loaned), Z_OK);
            assert!(!z_internal_reply_check(&copy));
            assert_eq!(
                z_reply_take_from_loaned(&mut copy, z_reply_loan_mut(&mut empty)),
                Z_OK
            );
            assert!(!z_internal_reply_check(&copy));
        }
    }

    /// An error taken out of a kept reply is one owner more of the reply, the reply's error cell
    /// left empty as zenoh-pico's take leaves the loan, and a take of an owned error moves its
    /// cell whole, no owner more, the owned error taken from left null. Turned red by an error
    /// cell of a reply held once read as one several owners share (`reply_err_holding`), or by a
    /// take of an owned error that holds the reply once more.
    #[test]
    fn an_error_taken_from_a_reply_or_an_owned_error_holds_the_reply_once() {
        let null_err = || z_owned_reply_err_t {
            handle: core::ptr::null_mut(),
            _pad: [0u8; REPLY_ERR_BYTES - core::mem::size_of::<*mut c_void>()],
        };
        let err = ReplyRef::new(1, "demo/err", ReplyKind::Err, b"broken");
        lent_reply(&err, |lent| {
            let cell = crate::abi::Cell::lending(lent);
            // SAFETY: an owned reply and owned errors of this frame, each dropped once.
            unsafe {
                let mut reply: z_owned_reply_t = core::mem::zeroed();
                assert_eq!(z_reply_clone(&mut reply, cell.as_loaned()), Z_OK);
                let kept = reply.handle.cast::<ReplyMarshal>();
                let mut first = null_err();
                let of_reply = z_reply_err(z_reply_loan(&reply)).cast_mut();
                assert_eq!(z_reply_err_take_from_loaned(&mut first, of_reply), Z_OK);
                assert_eq!(first.handle, kept.cast(), "the error holds the reply");
                assert_eq!((*kept).holders.held(), 2);
                assert_eq!(
                    crate::bytes::z_bytes_len(z_reply_err_payload(of_reply)),
                    0,
                    "taken out of the reply"
                );
                let mut second = null_err();
                assert_eq!(
                    z_reply_err_take_from_loaned(&mut second, z_reply_err_loan_mut(&mut first)),
                    Z_OK
                );
                assert_eq!(second.handle, kept.cast(), "moved");
                assert!(
                    !z_internal_reply_err_check(&first),
                    "the source is left null"
                );
                assert_eq!((*kept).holders.held(), 2, "a move holds it no more");
                let payload =
                    crate::bytes::bytes_ref(z_reply_err_payload(z_reply_err_loan(&second)))
                        .expect("the error's payload");
                assert_eq!(payload.as_slice(), b"broken");
                z_reply_err_drop(z_reply_err_move(&mut first));
                assert_eq!(
                    (*kept).holders.held(),
                    2,
                    "the emptied error let go of nothing"
                );
                z_reply_err_drop(z_reply_err_move(&mut second));
                assert_eq!((*kept).holders.held(), 1);
                z_reply_drop(z_reply_move(&mut reply));
            }
        });
    }

    /// A reply whose Response names `responder` in its responder extension and whose sample
    /// names `source` as its source: two nodes once a router forwards the reply, or once the
    /// queryable states a source info of its own.
    #[cfg(feature = "unstable-api")]
    struct Answered {
        kind: ReplyKind,
        responder: Option<(&'static [u8], u32)>,
        source: Option<wz_session_core::sample::SourceInfo>,
    }

    #[cfg(feature = "unstable-api")]
    impl Answered {
        fn record(&self) -> ReplyRef<'_> {
            ReplyRef {
                responder: self.responder,
                source_info: self
                    .source
                    .as_ref()
                    .map(wz_session_core::sample::SourceInfo::view),
                ..ReplyRef::new(1, "demo/answered", self.kind, b"v")
            }
        }
    }

    /// What `z_reply_replier_id` answers for a reply `marshal` holds: whether it named one, and
    /// the id it left, which starts as a pattern no reply names.
    #[cfg(feature = "unstable-api")]
    fn replier_answer(marshal: &ReplyMarshal) -> (bool, [u8; 16], u32) {
        let mut out = crate::entity::z_entity_global_id_t {
            zid: crate::zid::z_id_t { id: [0xa5; 16] },
            eid: 0xa5a5,
        };
        let cell = crate::abi::Cell::lending(marshal);
        let at = cell.as_loaned::<z_loaned_reply_t>();
        // SAFETY: a bound marshal, as a callback is lent it, and a writable id.
        let named = unsafe { z_reply_replier_id(at, &mut out) };
        (named, out.zid.id, out.eid)
    }

    /// The replier of a reply as its marshal is built for the callback.
    #[cfg(feature = "unstable-api")]
    fn replier_of_record(view: &Answered) -> (bool, [u8; 16], u32) {
        lent_reply(&view.record(), replier_answer)
    }

    #[cfg(feature = "unstable-api")]
    fn padded(zid: &[u8]) -> [u8; 16] {
        let mut id = [0u8; 16];
        for (to, from) in id.iter_mut().zip(zid) {
            *to = *from;
        }
        id
    }

    /// The replier is the node and entity the Response's responder extension names, not the
    /// source of the reply's sample, for an Ok reply and an Err alike, and a reply kept past its
    /// callback names the same one. Turned red by a door that answers the sample's source info
    /// (`z_reply_replier_id`), by a marshal that does not read the view's responder
    /// (`ReplyMarshal::write_lent`), or by a kept copy that does not carry it (`KeptReply::write_at`).
    #[cfg(feature = "unstable-api")]
    #[test]
    fn a_replier_is_the_responder_the_response_names_not_the_sample_source() {
        let routed = Answered {
            kind: ReplyKind::Put,
            responder: Some((&[0x11, 0x22][..], 7)),
            source: Some(wz_session_core::sample::SourceInfo::new(
                &[0x99, 0x88],
                3,
                1,
            )),
        };
        assert_eq!(
            replier_of_record(&routed),
            (true, padded(&[0x11, 0x22]), 7),
            "the responder, zero-padded, not the source"
        );
        let err = Answered {
            kind: ReplyKind::Err,
            ..routed
        };
        assert_eq!(
            replier_of_record(&err),
            (true, padded(&[0x11, 0x22]), 7),
            "an Err reply names its replier too"
        );

        let full = Answered {
            kind: ReplyKind::Put,
            responder: Some((&[0x33; 16][..], u32::MAX)),
            source: None,
        };
        let kept = lent_reply(&full.record(), |marshal| {
            kept_reply(marshal, replier_answer)
        });
        assert_eq!(
            kept,
            (true, [0x33; 16], u32::MAX),
            "a kept reply names the replier its Response named"
        );
    }

    /// A Response that names no responder has no replier, whatever source its sample names, and
    /// the id is left as it was; one whose responder is the all-zero id with entity 0 has none
    /// either, as pico judges it, while one with a zero zid and an entity names that entity.
    /// Turned red by a door that answers the sample's source info for a reply with no
    /// responder, or one that answers `true` for an id that names nothing.
    #[cfg(feature = "unstable-api")]
    #[test]
    fn a_reply_with_no_responder_names_no_replier() {
        let anonymous = Answered {
            kind: ReplyKind::Put,
            responder: None,
            source: Some(wz_session_core::sample::SourceInfo::new(&[0x99], 3, 1)),
        };
        assert_eq!(
            replier_of_record(&anonymous),
            (false, [0xa5; 16], 0xa5a5),
            "no replier, and the id left as it was"
        );
        let zero = Answered {
            kind: ReplyKind::Put,
            responder: Some((&[0x00][..], 0)),
            source: None,
        };
        assert_eq!(replier_of_record(&zero), (false, [0xa5; 16], 0xa5a5));
        let entity_only = Answered {
            kind: ReplyKind::Del,
            responder: Some((&[0x00][..], 5)),
            source: None,
        };
        assert_eq!(replier_of_record(&entity_only), (true, [0u8; 16], 5));
        // SAFETY: a null reply is refused before anything is read.
        let named = unsafe { z_reply_replier_id(core::ptr::null(), core::ptr::null_mut()) };
        assert!(!named);
    }

    /// A reply lent to a callback reads its row where the row lies, and a reply kept of it reads
    /// its own copy: a Put's payload through `z_reply_ok`, an error's payload and encoding through
    /// `z_reply_err`, each kind refused the other's accessor, a Del's payload empty. An error's
    /// payload is the one view its sample lends, as its encoding is the sample's, as zenoh-pico's
    /// reply holds its sample or its error in one place (`_z_reply_data_t`). Turned red by an
    /// error payload held apart from the sample, or a kept reply that reads the lent bytes.
    #[test]
    fn a_reply_lent_reads_its_row_and_a_kept_one_its_copy() {
        let bytes = |at: *const crate::abi::z_loaned_bytes_t| {
            // SAFETY: the loaned bytes of a marshal alive while they are read.
            unsafe { crate::bytes::bytes_ref(at).expect("bytes").as_slice() }
        };
        let schema = |at: *const crate::encoding::z_loaned_encoding_t| {
            // SAFETY: the loaned encoding of a marshal alive while it is read.
            unsafe {
                let state = &*(*at).handle.cast::<crate::encoding::EncodingState>();
                state.view().schema.map(<[u8]>::to_vec)
            }
        };
        let err = ReplyRef {
            encoding: Some((0x0B, Some(wz_session_core::byte_run::ReplyRun::of(b"text")))),
            ..ReplyRef::new(1, "demo/err", ReplyKind::Err, b"broken")
        };
        let lent_at = err.payload.flat().expect("one slice").as_ptr();
        lent_reply(&err, |marshal| {
            let marshal_cell = crate::abi::Cell::lending(marshal);
            let at = marshal_cell.as_loaned::<z_loaned_reply_t>();
            // SAFETY: a reply lent as a callback is lent it, alive while it is read.
            unsafe {
                assert!(!z_reply_is_ok(at));
                assert!(z_reply_ok(at).is_null(), "an error lends no sample");
                let error = z_reply_err(at);
                assert!(!error.is_null());
                let payload = z_reply_err_payload(error);
                assert_eq!(
                    payload,
                    crate::pubsub::z_sample_payload(marshal.sample_loan()),
                    "the one view its sample lends"
                );
                assert_eq!(bytes(payload), b"broken");
                assert_eq!(bytes(payload).as_ptr(), lent_at, "read where the row lies");
                assert_eq!(schema(z_reply_err_encoding(error)), Some(b"text".to_vec()));
            }
            kept_reply(marshal, |kept| {
                let kept_cell = crate::abi::Cell::lending(kept);
                let at = kept_cell.as_loaned::<z_loaned_reply_t>();
                // SAFETY: a kept reply, alive while it is read.
                unsafe {
                    assert!(!z_reply_is_ok(at));
                    let error = z_reply_err(at);
                    let payload = z_reply_err_payload(error);
                    assert_eq!(bytes(payload), b"broken", "the kept error's own copy");
                    assert_ne!(bytes(payload).as_ptr(), lent_at);
                    assert_eq!(schema(z_reply_err_encoding(error)), Some(b"text".to_vec()));
                }
            });
        });

        let put = stamped(Some(42));
        let lent_at = put.payload.flat().expect("one slice").as_ptr();
        lent_reply(&put, |marshal| {
            let marshal_cell = crate::abi::Cell::lending(marshal);
            let at = marshal_cell.as_loaned::<z_loaned_reply_t>();
            // SAFETY: as above.
            unsafe {
                assert!(z_reply_is_ok(at));
                assert!(z_reply_err(at).is_null(), "a value lends no error");
                let payload = crate::pubsub::z_sample_payload(z_reply_ok(at));
                assert_eq!(bytes(payload), b"v");
                assert_eq!(bytes(payload).as_ptr(), lent_at);
            }
            kept_reply(marshal, |kept| {
                let kept_cell = crate::abi::Cell::lending(kept);
                let at = kept_cell.as_loaned::<z_loaned_reply_t>();
                // SAFETY: as above.
                unsafe {
                    let payload = crate::pubsub::z_sample_payload(z_reply_ok(at));
                    assert_eq!(bytes(payload), b"v");
                    assert_ne!(bytes(payload).as_ptr(), lent_at);
                }
            });
        });

        let del = ReplyRef::new(1, "demo/del", ReplyKind::Del, b"ignored");
        lent_reply(&del, |marshal| {
            let marshal_cell = crate::abi::Cell::lending(marshal);
            let at = marshal_cell.as_loaned::<z_loaned_reply_t>();
            // SAFETY: as above.
            unsafe {
                assert!(z_reply_is_ok(at));
                let sample = z_reply_ok(at);
                let payload = crate::bytes::bytes_ref(crate::pubsub::z_sample_payload(sample));
                assert_eq!(payload.map_or(0, |bytes| bytes.as_slice().len()), 0);
                assert_eq!(
                    crate::pubsub::z_sample_kind(sample),
                    crate::pubsub::Z_SAMPLE_KIND_DELETE
                );
            }
        });
    }

    /// The time word the reply's sample answers `z_sample_timestamp` with.
    fn sample_time(view: &ReplyRef<'_>) -> Option<u64> {
        lent_reply(view, |marshal| {
            // SAFETY: the sample is the marshal's, alive for the call.
            let stamp = unsafe { crate::pubsub::z_sample_timestamp(marshal.sample_loan()) };
            // SAFETY: a non-null answer points at the marshal's timestamp, alive here.
            (!stamp.is_null()).then(|| unsafe { (*stamp).time })
        })
    }

    /// A reply's timestamp reaches its sample from the parts its view states, and a reply with
    /// none has none.
    #[test]
    fn a_reply_timestamp_is_read_from_its_parts() {
        assert_eq!(sample_time(&stamped(Some(42))), Some(42), "from the parts");
        assert_eq!(sample_time(&stamped(None)), None, "none stated");
    }

    /// pico rewrites `timeout_ms == 0` to `Z_GET_TIMEOUT_DEFAULT` before
    /// issuing (`api.c:1762-1764`); [`get_timeout_ms`] mirrors that so C's 0
    /// becomes the 10s default. R311y326 — the rewrite is now belt-and-suspenders
    /// on a `query-timeout` build (this crate composes it): wz's
    /// `QueryOptions::effective_timeout_ms` ALSO resolves a 0 to the default, so
    /// C's 0 would reach 10s either way. The rewrite is kept for the `u64 -> u32`
    /// saturation and to stay correct on a hypothetical `query-timeout`-off
    /// build, where wz's 0 still means never-expire. The test name predates
    /// y326; what it pins is `get_timeout_ms(0) == 10_000`, which is unchanged.
    #[test]
    fn timeout_zero_means_picos_default_not_wzs_never_expires() {
        assert_eq!(
            get_timeout_ms(0),
            10_000,
            "0 is pico's DEFAULT sentinel, not 'no timeout'"
        );
        assert_eq!(get_timeout_ms(1), 1, "a real timeout passes through");
        assert_eq!(get_timeout_ms(100), 100);
        // pico's field is u64, wz's is u32: saturate rather than wrap. Wrapping
        // would turn a huge timeout into a tiny one and expire the get almost
        // at once — the one failure mode worth guarding.
        assert_eq!(get_timeout_ms(u64::MAX), u32::MAX);
        assert_eq!(get_timeout_ms(u32::MAX as u64 + 1), u32::MAX);
    }

    /// The request-side QoS trio reaches the query from pico's option struct. The twin of `wz-capi-c`'s
    /// `a_get_options_qos_trio_reaches_the_query_options_and_the_wire`, and the
    /// continuation into the wire is `wz-runtime-tokio`'s
    /// `query_options_qos_reaches_the_request_wire`.
    ///
    /// The reason BOTH ABIs need their own copy rather than sharing one: pico's
    /// `z_congestion_control_t` is INVERTED against zenoh-c's — BLOCK is **1**
    /// here and **0** there. R311y545 put pico's values into the zenoh-c
    /// crate for exactly this reason and the defect survived because no reader
    /// existed. Now that both are read, each mapping is pinned against its own
    /// upstream's constant, and the arm below deliberately picks the value that
    /// means the OPPOSITE thing in the sibling ABI.
    #[test]
    fn the_get_options_qos_trio_reaches_the_query() {
        use wz_session_core::qos::{CongestionControl, Priority};

        // 0 is DROP in pico and BLOCK in zenoh-c. A mapping cribbed from the
        // sibling inverts the `nodrop` bit, and this assertion is what sees it.
        let stated = stated_of(
            Z_QUERY_TARGET_BEST_MATCHING,
            Z_CONSOLIDATION_MODE_AUTO,
            0,
            crate::reply_keyexpr::Z_REPLY_KEYEXPR_MATCHING_QUERY,
            crate::qos::Z_CONGESTION_CONTROL_DROP,
            1, // Z_PRIORITY_REAL_TIME, distinct from the default (5).
            true,
            Locality::Remote,
        );
        let packed = asked(&[], stated, |query| query.parts.qos);
        assert_eq!(packed.priority(), Priority::RealTime, "priority");
        assert_eq!(packed.congestion(), CongestionControl::Drop, "congestion");
        assert!(packed.is_express(), "express");

        // The options-default triple must populate the slot too: pico's
        // request-side default is BLOCK, which is NOT the wire DEFAULT byte, so
        // a default `z_get` legitimately carries a QoS ext. Leaving it unset
        // would downgrade every default query to Drop.
        let packed = asked(&[], defaults(), |query| query.parts.qos);
        assert_eq!(packed.congestion(), CongestionControl::Block);
        assert_eq!(packed.priority(), Priority::Data);
        assert!(!packed.is_express());
    }

    /// A get's parameters, value, encoding and attachment are read where the caller holds them:
    /// the query lends each, and none of them is copied; parameters that need no `_anyke` are
    /// the caller's own bytes too.
    #[test]
    fn a_gets_query_lends_what_the_caller_holds() {
        let schema = *b"utf8";
        let encoding = wz_session_core::sample::EncodingRef {
            packed_id: (4 << 1) | 1,
            schema: Some(&schema),
        };
        let params_in = b"a=1".as_slice();
        let owned =
            |bytes: &[u8]| -> MovedBytes { crate::bytes::ByteBuf::copy_of(bytes).map(Some) };
        let held = owned(b"value");
        let attachment = owned(b"attached");
        let mut moved_in = crate::encoding::z_owned_encoding_t::null_value();
        // SAFETY: a live local, taken once and left alone until `own` is dropped.
        let own = unsafe {
            assert_eq!(
                crate::encoding::store_encoding(&mut moved_in, encoding),
                Z_OK
            );
            crate::encoding::take_moved_encoding(core::ptr::addr_of_mut!(moved_in).cast())
        };
        assert!(own.is_some(), "the encoding is moved in");
        let mut query = defaults();
        write_query(&mut query, params_in);
        lend_value(&mut query, &held, &attachment, &own, None, None);
        let parts = query.parts;
        let (carried, payload) = parts.value.expect("a get states its value");
        let bytes_of = |slot: &MovedBytes| match slot {
            Ok(Some(bytes)) => bytes.as_slice().as_ptr(),
            _ => core::ptr::null(),
        };
        assert_eq!(payload, b"value");
        assert_eq!(payload.as_ptr(), bytes_of(&held), "the value is lent");
        assert_eq!(parts.attachment, b"attached");
        assert_eq!(
            parts.attachment.as_ptr(),
            bytes_of(&attachment),
            "the attachment is lent"
        );
        assert_eq!(
            parts.parameters.as_ptr(),
            params_in.as_ptr(),
            "the parameters are lent"
        );
        assert_eq!(carried, encoding);
        // A get that accepts any key lends the same bytes: the flag is written after them where the
        // get is written, and only a reader that asks for them in one piece copies them.
        let any = stated(
            Z_CONSOLIDATION_MODE_AUTO,
            crate::reply_keyexpr::Z_REPLY_KEYEXPR_ANY,
        );
        asked(params_in, any, |query| {
            assert_eq!(query.parts.parameters.as_ptr(), params_in.as_ptr());
        });
        assert_eq!(
            sent(params_in, crate::reply_keyexpr::Z_REPLY_KEYEXPR_ANY),
            b"a=1;_anyke"
        );
    }

    /// The query a get hands the core is its shape as the door read it, each field of it, and a
    /// get that states none hands zenoh-pico's defaults; what its options moved in is there too.
    /// Turned red by a field of the statement `write_query` leaves at the query's default, by one
    /// it reads from another, or by a field `stated_by` maps from another.
    #[test]
    fn a_get_hands_the_core_its_shape_as_read() {
        use wz_session_core::qos::{CongestionControl, Priority};

        let plain = asked(b"", defaults(), |query| {
            assert!(query.target_peer.is_none() && !query.links.is_restricted());
            (
                query.allowed_destination,
                query.parts.target,
                query.parts.consolidation,
                query.parts.timeout_ms,
                query.parts.anyke,
                query.parts.source_info.is_none(),
                query.parts.carried().map(|carried| carried.value.is_none()),
                query.parts.attachment.is_empty(),
            )
        });
        assert_eq!(
            plain,
            (
                defaults().allowed_destination,
                None,
                Some(ConsolidationMode::Latest),
                10_000,
                false,
                true,
                Ok(true),
                true,
            )
        );
        let stated = stated_of(
            Z_QUERY_TARGET_ALL_COMPLETE,
            Z_CONSOLIDATION_MODE_MONOTONIC,
            1_234,
            crate::reply_keyexpr::Z_REPLY_KEYEXPR_ANY,
            crate::qos::Z_CONGESTION_CONTROL_DROP,
            1,
            true,
            Locality::SessionLocal,
        );
        let source_info = Some(wz_session_core::sample::SourceInfo::new(&[7; 4], 9, 11));
        let none: MovedBytes = Ok(None);
        let mut query = stated;
        write_query(&mut query, b"a=1");
        let lent = source_info.as_ref();
        lend_value(&mut query, &none, &none, &None, None, lent);
        assert_eq!(query.allowed_destination, Locality::SessionLocal);
        assert_eq!(query.parts.target, Some(QueryTarget::AllComplete));
        assert_eq!(
            query.parts.consolidation,
            Some(ConsolidationMode::Monotonic)
        );
        assert_eq!(query.parts.timeout_ms, 1_234);
        assert_eq!(query.parts.parameters, b"a=1");
        assert!(query.parts.anyke);
        assert_eq!(query.parts.source_info, lent);
        assert_eq!(
            query.parts.qos,
            QosLevel::from_parts(Priority::RealTime, CongestionControl::Drop, true)
        );
    }

    /// A get with no encoding of its own sends its value with the fallback, a querier's, and one
    /// with its own sends its own. Turned red by `lend_value` preferring the fallback or
    /// reading none.
    #[test]
    fn a_gets_own_encoding_wins_over_its_queriers() {
        fn encoding(schema: &[u8]) -> wz_session_core::sample::EncodingRef<'_> {
            wz_session_core::sample::EncodingRef {
                packed_id: (4 << 1) | 1,
                schema: Some(schema),
            }
        }
        let (own, querier): (&[u8], &[u8]) = (b"own", b"querier");
        let fallback = encoding(querier);
        let none: MovedBytes = Ok(None);
        let sent = |held: &Option<crate::encoding::OwnedEncoding>| {
            let mut query = QueryAsk::PLAIN;
            lend_value(&mut query, &none, &none, held, Some(fallback), None);
            query
                .parts
                .value
                .map(|(carried, _)| carried.schema.map(<[u8]>::to_vec))
        };
        assert_eq!(
            sent(&None),
            Some(Some(querier.to_vec())),
            "none of its own: the querier's"
        );
        let mut moved_in = crate::encoding::z_owned_encoding_t::null_value();
        // SAFETY: a live local, taken once and left alone until `held` is dropped.
        let held = unsafe {
            assert_eq!(
                crate::encoding::store_encoding(&mut moved_in, encoding(own)),
                Z_OK
            );
            crate::encoding::take_moved_encoding(core::ptr::addr_of_mut!(moved_in).cast())
        };
        assert_eq!(sent(&held), Some(Some(own.to_vec())), "its own");
    }

    /// A get whose options move no value in makes no record of one: the session's get states no
    /// value, and a querier's the encoding its querier declared, over no bytes. One part moved in,
    /// whichever it is, is taken. Turned red by `holds_no_value` not reading a part, or by
    /// `Moved::lend` dropping the querier's encoding.
    #[test]
    fn a_get_that_moves_no_value_in_keeps_no_record_of_one() {
        let mut none = None;
        // SAFETY: nothing is moved in.
        let token = unsafe { moved_in(|| MovedAt::NONE, &mut none) };
        assert!(none.is_none() && token.is_none());
        let mut query = QueryAsk::PLAIN;
        Moved::lend(&none, &mut query, None);
        assert_eq!(
            query.parts,
            wz_session_core::query_parts::QueryParts::PLAIN,
            "a get of the session"
        );
        let declared = wz_session_core::sample::EncodingRef {
            packed_id: 4 << 1,
            schema: None,
        };
        Moved::lend(&none, &mut query, Some(declared));
        assert_eq!(query.parts.value, Some((declared, &[][..])), "a querier's");

        // Read for null alone: a dangling pointer is never followed.
        let bytes = core::ptr::NonNull::<z_moved_bytes_t>::dangling().as_ptr();
        for at in [
            MovedAt {
                payload: bytes,
                ..MovedAt::NONE
            },
            MovedAt {
                encoding: bytes.cast(),
                ..MovedAt::NONE
            },
            MovedAt {
                attachment: bytes,
                ..MovedAt::NONE
            },
            #[cfg(feature = "unstable-api")]
            MovedAt {
                source_info: bytes.cast_const().cast(),
                ..MovedAt::NONE
            },
        ] {
            assert!(!at.holds_no_value());
        }
        #[cfg(feature = "unstable-api")]
        assert!(
            MovedAt {
                token: bytes.cast(),
                ..MovedAt::NONE
            }
            .holds_no_value(),
            "CONTROL: a token is no part of a value"
        );
    }

    /// A get lends the source its options name, all sixteen bytes of its zid, and a source of the
    /// null zid is none. Turned red by a zid cut at its last byte that is no zero, or by the null
    /// one sent.
    #[cfg(feature = "unstable-api")]
    #[test]
    fn a_get_lends_the_source_its_options_name() {
        use wz_session_core::sample::SourceInfo;

        let mut source = crate::pubsub::z_source_info_t::empty();
        let asked = |source: &crate::pubsub::z_source_info_t| {
            let at = MovedAt {
                source_info: source,
                ..MovedAt::NONE
            };
            let mut moved = None;
            // SAFETY: a live source, and nothing else moved in.
            let _ = unsafe { moved_in(|| at, &mut moved) };
            let mut query = QueryAsk::PLAIN;
            Moved::lend(&moved, &mut query, None);
            query.parts.source_info.cloned()
        };
        assert_eq!(asked(&source), None, "the null source names none");
        source._source_id.zid.id[0] = 0x21;
        source._source_id.eid = 7;
        source._source_sn = 9;
        let mut zid = [0; 16];
        zid[0] = 0x21;
        assert_eq!(asked(&source), Some(SourceInfo::of_padded(&zid, 7, 9)));
    }

    /// The parameters a get with `parameters` and `accept_replies` sends, in one piece.
    fn sent(parameters: &[u8], accept_replies: z_reply_keyexpr_t) -> Vec<u8> {
        asked(
            parameters,
            stated(Z_CONSOLIDATION_MODE_AUTO, accept_replies),
            |query| {
                query
                    .parts
                    .sent_parameters()
                    .unwrap_or_default()
                    .into_owned()
            },
        )
    }

    /// `accept_replies = ANY` is transmitted by APPENDING `_anyke` to the
    /// selector, which is precisely what R3a's responder-side parse recovers.
    /// This is the querier half of that round-trip.
    #[test]
    fn accept_replies_any_appends_picos_implicit_anyke() {
        let any = crate::reply_keyexpr::Z_REPLY_KEYEXPR_ANY;
        let matching = crate::reply_keyexpr::Z_REPLY_KEYEXPR_MATCHING_QUERY;

        // Empty selector → the bare key (pico's no-params encoder arm).
        assert_eq!(sent(b"", any), b"_anyke".to_vec());
        // Non-empty → `;`-separated (pico's has_params arm).
        assert_eq!(sent(b"a=1", any), b"a=1;_anyke".to_vec());
        // MATCHING_QUERY (the DEFAULT) appends nothing.
        assert_eq!(sent(b"a=1", matching), b"a=1".to_vec());
        assert_eq!(sent(b"", matching), b"".to_vec());
        // pico's own guard: don't append when the caller already wrote it.
        assert_eq!(sent(b"_anyke", any), b"_anyke".to_vec());
        assert_eq!(sent(b"a=1;_anyke", any), b"a=1;_anyke".to_vec());
        // ...but a DECOY is not the flag, so the append still happens (the
        // boundary rules R3a ported are what make this the right answer).
        assert_eq!(sent(b"no_anyke", any), b"no_anyke;_anyke".to_vec());
    }

    /// The querier-side round-trip that pins R3a against R3b: what
    /// a get sends is what `parameters_has_anyke` reads back.
    #[test]
    fn transmitted_anyke_is_recovered_by_the_responder_parse() {
        for selector in [&b""[..], b"a=1", b"a=1;b=2", b"no_anyke", b"_anykey=1"] {
            let any = sent(selector, crate::reply_keyexpr::Z_REPLY_KEYEXPR_ANY);
            assert!(
                parameters_has_anyke(&any),
                "an ANY get's selector {any:?} must parse as _anyke on the responder"
            );
            let matching = sent(
                selector,
                crate::reply_keyexpr::Z_REPLY_KEYEXPR_MATCHING_QUERY,
            );
            assert!(
                !parameters_has_anyke(&matching),
                "a MATCHING_QUERY get's selector {matching:?} must NOT parse as _anyke"
            );
        }
    }

    /// The get's row reads which reply keys the get accepts as zenoh-pico reads them, in the
    /// dialect the pico ABI opens its sessions in: the option's `_anyke` or a bare one the caller
    /// wrote is any key, and a plain get, a decoy and an `_anyke` with a value are the matching
    /// ones, so the door judges no reply again. Turned red by `write_query` not ORing a written flag
    /// into the query, by the query losing the appended flag, and by the row reading zenoh's
    /// dialect, which takes `_anyke=1` as any key.
    #[test]
    fn the_gets_row_reads_its_acceptance_as_zenoh_pico_does() {
        let any = crate::reply_keyexpr::Z_REPLY_KEYEXPR_ANY;
        let matching = crate::reply_keyexpr::Z_REPLY_KEYEXPR_MATCHING_QUERY;
        // What a get asks: zenoh-pico's acceptance and the row's.
        let read = |parameters: &[u8], accept_replies| {
            let written = parameters_has_anyke(parameters);
            let anyke = accept_replies == any && !written;
            let row = asked(
                parameters,
                stated(Z_CONSOLIDATION_MODE_AUTO, accept_replies),
                |query| {
                    query
                        .parts
                        .accepts_in(wz_session_core::reply_acceptance::ReplyKeyDialect::Pico)
                },
            );
            (anyke || written, row)
        };
        use wz_session_core::reply_acceptance::ReplyKeyExpr;
        let (any_key, matching_keys) = (ReplyKeyExpr::Any, ReplyKeyExpr::MatchingQuery);
        assert_eq!(read(b"", matching), (false, matching_keys), "a plain get");
        assert_eq!(
            read(b"a=1", any),
            (true, any_key),
            "the option's flag, appended"
        );
        assert_eq!(
            read(b"_anyke", matching),
            (true, any_key),
            "a bare flag by hand"
        );
        assert_eq!(
            read(b"a=1;_anyke", any),
            (true, any_key),
            "both, the flag once"
        );
        assert_eq!(
            read(b"no_anyke", matching),
            (false, matching_keys),
            "a decoy"
        );
        assert_eq!(
            read(b"_anyke=1", matching),
            (false, matching_keys),
            "a flag with a value: the matching keys, to zenoh-pico and to the row alike"
        );
    }

    /// pico resolves AUTO on the client: `_time=` in the selector → NONE, else
    /// LATEST (`src/net/primitives.c:567-573`). The search is an unanchored
    /// `_z_strstr`, so — unlike `_anyke` — a decoy DOES match, and reproducing
    /// that is fidelity, not a bug.
    #[test]
    fn auto_consolidation_resolves_on_the_time_selector_like_pico() {
        assert!(parameters_has_time_selector(b"_time=[now(-1h)..now()]"));
        assert!(parameters_has_time_selector(b"a=1;_time=[..]"));
        assert!(!parameters_has_time_selector(b""));
        assert!(!parameters_has_time_selector(b"a=1"));
        // `_z_strstr` is unanchored: pico matches these too, so we must.
        assert!(parameters_has_time_selector(b"xx_time=1"));
        // ...but a `_time` without the `=` is not the key.
        assert!(!parameters_has_time_selector(b"_time"));
    }

    /// What `read` reads of the query of a get that asks with `parameters`, stated `stated`, and
    /// carries nothing the options moved in.
    fn asked<R>(
        parameters: &[u8],
        stated: QueryAsk<'static>,
        read: impl FnOnce(QueryAsk<'_>) -> R,
    ) -> R {
        let none: MovedBytes = Ok(None);
        let mut query = stated;
        write_query(&mut query, parameters);
        lend_value(&mut query, &none, &none, &None, None, None);
        read(query)
    }

    /// What options at pico's defaults but for `consolidation` and `accept_replies` state, read
    /// as a door reads them.
    fn stated(
        consolidation: z_consolidation_mode_t,
        accept_replies: z_reply_keyexpr_t,
    ) -> QueryAsk<'static> {
        stated_of(
            Z_QUERY_TARGET_BEST_MATCHING,
            consolidation,
            0,
            accept_replies,
            DEFAULT_GET_CONGESTION,
            crate::qos::Z_PRIORITY_DEFAULT,
            false,
            defaults().allowed_destination,
        )
    }

    /// The query options holding these pico values state ([`stated_by`]).
    #[allow(clippy::too_many_arguments)]
    fn stated_of(
        target: z_query_target_t,
        consolidation: z_consolidation_mode_t,
        timeout_ms: u64,
        accept_replies: z_reply_keyexpr_t,
        congestion_control: crate::qos::z_congestion_control_t,
        priority: crate::qos::z_priority_t,
        is_express: bool,
        destination: Locality,
    ) -> QueryAsk<'static> {
        let mut query = QueryAsk::PLAIN;
        stated_by(
            &mut query,
            target,
            consolidation,
            timeout_ms,
            accept_replies,
            congestion_control,
            priority,
            is_express,
            destination,
        )
        .expect("values the enums name");
        query
    }

    /// The query a NULL options pointer states ([`state_defaults`]).
    fn defaults() -> QueryAsk<'static> {
        let mut query = QueryAsk::PLAIN;
        state_defaults(&mut query);
        query
    }

    /// What a stated query says of a get's shape, each field a door states, to compare two
    /// statements by.
    fn shape(
        query: &QueryAsk<'_>,
    ) -> (
        Option<QueryTarget>,
        Option<ConsolidationMode>,
        u32,
        bool,
        QosLevel,
        Locality,
    ) {
        (
            query.parts.target,
            query.parts.consolidation,
            query.parts.timeout_ms,
            query.parts.anyke,
            query.parts.qos,
            query.allowed_destination,
        )
    }

    /// The consolidation an AUTO `z_get` is given, for `parameters`.
    fn auto_get_consolidation(parameters: &str) -> Option<ConsolidationMode> {
        asked(parameters.as_bytes(), defaults(), |query| {
            query.parts.consolidation
        })
    }

    /// The C ABI and the Rust API resolve AUTO by ONE rule: on every selector
    /// both upstreams read alike, a default `z_get` is given the mode the Rust
    /// API's `resolve_auto` gives. They part only where the two READINGS of a
    /// time range part, and those inputs are pinned to pico's answer, so a
    /// change to the rule moves both paths and a change to either reading is
    /// seen here.
    #[test]
    fn auto_resolves_by_the_rust_apis_rule_and_differs_only_by_picos_reading() {
        for parameters in [
            "",
            "a=1",
            "_max=5;_anyke",
            "_time=[now(-1h)..now()]",
            "a=1;_time=[..]",
            "_timeout=5",
        ] {
            assert_eq!(
                auto_get_consolidation(parameters),
                Some(ConsolidationMode::resolve_auto(None, parameters)),
                "{parameters:?}: the C ABI and the Rust API must agree"
            );
        }
        // pico's unanchored `_z_strstr` matches inside another key, and does not
        // match a key with no `=`; zenoh's key match does the opposite.
        assert_eq!(
            auto_get_consolidation("xx_time=1"),
            Some(ConsolidationMode::None)
        );
        assert_eq!(
            ConsolidationMode::resolve_auto(None, "xx_time=1"),
            ConsolidationMode::Latest
        );
        assert_eq!(
            auto_get_consolidation("_time"),
            Some(ConsolidationMode::Latest)
        );
        assert_eq!(
            ConsolidationMode::resolve_auto(None, "_time"),
            ConsolidationMode::None
        );
    }

    /// A named mode is kept, even under a time range: pico resolves only AUTO
    /// (`vendor/zenoh-pico/src/net/primitives.c` @ `if (consolidation == Z_CONSOLIDATION_MODE_AUTO) {`).
    /// A value outside pico's enum is refused. Turned red by a raw value read as AUTO.
    #[test]
    fn a_named_consolidation_is_kept_and_a_raw_one_is_refused() {
        let named = |mode, parameters: &str| {
            let shape = stated(mode, crate::reply_keyexpr::Z_REPLY_KEYEXPR_MATCHING_QUERY);
            asked(parameters.as_bytes(), shape, |query| {
                query.parts.consolidation
            })
        };
        assert_eq!(
            named(Z_CONSOLIDATION_MODE_MONOTONIC, "_time=[..]"),
            Some(ConsolidationMode::Monotonic)
        );
        assert_eq!(
            named(Z_CONSOLIDATION_MODE_LATEST, "_time=[..]"),
            Some(ConsolidationMode::Latest)
        );
        assert_eq!(
            named(Z_CONSOLIDATION_MODE_NONE, ""),
            Some(ConsolidationMode::None)
        );
        for raw in [-2, 3, 7] {
            assert_eq!(consolidation_of(raw), Err(Z_EINVAL), "{raw}");
        }
        assert_eq!(consolidation_of(Z_CONSOLIDATION_MODE_AUTO), Ok(None));
    }

    /// A get's or a querier's options that state a value an enum field does not name are refused,
    /// `Z_EINVAL`, field by field: the target, the consolidation, the replies it accepts, the
    /// congestion control, the priority and, with its field, the destination. The CONTROL is the
    /// default options, which are read. Turned red by a field read through a conversion that takes
    /// every value.
    #[test]
    fn a_gets_options_outside_their_enums_are_refused() {
        let read = |change: &dyn Fn(&mut z_get_options_t)| {
            let mut options: z_get_options_t = unsafe { core::mem::zeroed() };
            // SAFETY: `options` is a live, writable struct.
            unsafe { z_get_options_default(&mut options) };
            change(&mut options);
            let mut query = QueryAsk::PLAIN;
            state_query!(&mut query, &options)
        };
        assert_eq!(read(&|_| ()), Ok(()), "CONTROL: the defaults");
        assert_eq!(read(&|o| o.target = 3), Err(Z_EINVAL), "target");
        assert_eq!(
            read(&|o| o.consolidation.mode = 3),
            Err(Z_EINVAL),
            "consolidation"
        );
        assert_eq!(read(&|o| o.accept_replies = 2), Err(Z_EINVAL), "replies");
        assert_eq!(
            read(&|o| o.congestion_control = 2),
            Err(Z_EINVAL),
            "congestion control"
        );
        assert_eq!(read(&|o| o.priority = 0), Err(Z_EINVAL), "priority");
        assert_eq!(read(&|o| o.priority = 8), Err(Z_EINVAL), "priority");
        #[cfg(feature = "locality-options-query")]
        assert_eq!(
            read(&|o| o.allowed_destination = 3),
            Err(Z_EINVAL),
            "destination"
        );
        assert_eq!(read(&|o| o.priority = 7), Ok(()), "CONTROL: background");
    }

    /// A get lies in no place: the session lays out none, and the engine is handed its one
    /// callback, made of its C closure, whose drop is the get's end; a get that reached nobody is
    /// over within the call, its closure dropped once. Turned red by a session that lays out a
    /// get's place, or by a callback dropped twice or never.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_get_takes_no_place_and_its_callback_is_its_end() {
        use crate::object_slot::{Kind, Slot};
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };
        use core::sync::atomic::{AtomicUsize, Ordering};

        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn counted_drop(_context: *mut c_void) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }
        let closure = || {
            let mut owned = z_owned_closure_reply_t::null_value();
            // SAFETY: `owned` is a live, writable closure struct.
            let code = unsafe {
                z_closure_reply(&mut owned, None, Some(counted_drop), core::ptr::null_mut())
            };
            assert_eq!(code, Z_OK);
            owned
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) };
        let engine = engine_held(handle.expect("an open session has its handle")).clone();
        assert!(
            Slot::<u64>::take_entity(&engine, Kind::Get).is_none(),
            "the session lays out no place of a get"
        );

        let key = crate::abi::z_loaned_keyexpr_t::borrowed(b"demo/get".as_ptr(), 8);
        let mut owned = closure();
        // SAFETY: the session and the key are live; `owned` is a valid closure moved in.
        let code = unsafe {
            z_get(
                z_session_loan(&session),
                &key,
                core::ptr::null(),
                z_closure_reply_move(&mut owned),
                core::ptr::null_mut(),
            )
        };
        assert_eq!(code, Z_OK, "a get that reached nobody is over");
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            1,
            "its callback was let go within the call, once"
        );

        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A get on a closed session is refused by the engine with zenoh-pico's code for a closed
    /// session, its closure dropped once within the call, the door reading no close of its own;
    /// a session whose handle slot is empty is no session, `Z_ERR_NULL`, its closure dropped too.
    /// Turned red by `refusal_code` answering a closed session at `Door::Get` with another code,
    /// by an engine that asks a closed session's links, or by the door reading an empty slot as a
    /// session.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_get_on_a_closed_session_is_refused_by_the_engine() {
        use crate::result::Z_ERR_SESSION_CLOSED;
        use crate::session::{
            listening_on_loopback, z_close, z_owned_session_t, z_session_drop, z_session_loan,
            z_session_loan_mut, z_session_move,
        };
        use core::sync::atomic::{AtomicUsize, Ordering};

        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn counted_drop(_context: *mut c_void) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }
        let closure = || {
            let mut owned = z_owned_closure_reply_t::null_value();
            // SAFETY: `owned` is a live, writable closure struct.
            let code = unsafe {
                z_closure_reply(&mut owned, None, Some(counted_drop), core::ptr::null_mut())
            };
            assert_eq!(code, Z_OK);
            owned
        };
        let key = crate::abi::z_loaned_keyexpr_t::borrowed(b"demo/get".as_ptr(), 8);

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let closed = unsafe { z_close(z_session_loan_mut(&mut session), core::ptr::null()) };
        assert_eq!(closed, Z_OK);
        let mut owned = closure();
        // SAFETY: the session and the key are live; `owned` is a valid closure moved in.
        let code = unsafe {
            z_get(
                z_session_loan(&session),
                &key,
                core::ptr::null(),
                z_closure_reply_move(&mut owned),
                core::ptr::null_mut(),
            )
        };
        assert_eq!(
            code, Z_ERR_SESSION_CLOSED,
            "zenoh-pico's code for a closed session"
        );
        assert_eq!(DROPS.load(Ordering::SeqCst), 1, "its closure let go once");

        let empty = z_owned_session_t {
            _val: core::ptr::null_mut(),
            _cnt: core::ptr::null_mut(),
        };
        let mut owned = closure();
        // SAFETY: a loaned session of this frame whose slot is null; the key is live.
        let code = unsafe {
            z_get(
                z_session_loan(&empty),
                &key,
                core::ptr::null(),
                z_closure_reply_move(&mut owned),
                core::ptr::null_mut(),
            )
        };
        assert_eq!(code, Z_EINVAL, "an empty slot is no session");
        assert_eq!(DROPS.load(Ordering::SeqCst), 2, "its closure let go once");

        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// Each get door's default is written by its own row through the one writer, as pico's
    /// defaults by name: a struct that held `0xAA` in every byte holds what a zeroed struct given
    /// pico's defaults field by field holds, a get's shape where its struct states one. Turned red
    /// by a default door that writes its struct itself or by another door's row, a row whose size
    /// leaves a byte unwritten, or a shape default laid at another field's offset.
    #[test]
    fn each_get_default_is_written_by_its_row() {
        use crate::option_defaults::defaulted;
        use crate::option_fields::zeroed_with;
        use crate::qos::{Z_CONGESTION_CONTROL_BLOCK, Z_PRIORITY_DEFAULT};
        use crate::querier::{
            z_querier_get_options_default, z_querier_get_options_t, z_querier_options_default,
            z_querier_options_t, QUERIER_DEFAULTS, QUERIER_GET_DEFAULTS,
        };
        use crate::reply_keyexpr::Z_REPLY_KEYEXPR_MATCHING_QUERY;
        // SAFETY: each door fills a struct of its own type; each expected value is a zeroed
        // struct given pico's defaults by name.
        unsafe {
            let get = defaulted(GET_DEFAULTS, |at| z_get_options_default(at.cast()));
            let want = zeroed_with(|want: &mut z_get_options_t| {
                want.consolidation = z_query_consolidation_t {
                    mode: Z_CONSOLIDATION_MODE_AUTO,
                };
                want.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
                want.priority = Z_PRIORITY_DEFAULT;
                want.target = Z_QUERY_TARGET_BEST_MATCHING;
                want.accept_replies = Z_REPLY_KEYEXPR_MATCHING_QUERY;
                #[cfg(feature = "locality-options-query")]
                {
                    want.allowed_destination = crate::locality::Z_LOCALITY_ANY;
                }
            });
            assert_eq!(get, want, "pico's get defaults");

            let querier = defaulted(QUERIER_DEFAULTS, |at| z_querier_options_default(at.cast()));
            let want = zeroed_with(|want: &mut z_querier_options_t| {
                want.consolidation = z_query_consolidation_t {
                    mode: Z_CONSOLIDATION_MODE_AUTO,
                };
                want.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
                want.priority = Z_PRIORITY_DEFAULT;
                want.target = Z_QUERY_TARGET_BEST_MATCHING;
                want.accept_replies = Z_REPLY_KEYEXPR_MATCHING_QUERY;
                #[cfg(feature = "locality-options-query")]
                {
                    want.allowed_destination = crate::locality::Z_LOCALITY_ANY;
                }
            });
            assert_eq!(querier, want, "pico's querier defaults");

            let querier_get = defaulted(QUERIER_GET_DEFAULTS, |at| {
                z_querier_get_options_default(at.cast());
            });
            let want = zeroed_with(|_: &mut z_querier_get_options_t| {});
            assert_eq!(querier_get, want, "every querier get option null");

            #[cfg(feature = "liveliness-get")]
            {
                use crate::liveliness::{
                    z_liveliness_get_options_default, z_liveliness_get_options_t,
                    LIVELINESS_GET_DEFAULTS,
                };
                let liveliness = defaulted(LIVELINESS_GET_DEFAULTS, |at| {
                    assert_eq!(z_liveliness_get_options_default(at.cast()), Z_OK);
                });
                let want = zeroed_with(|_: &mut z_liveliness_get_options_t| {});
                assert_eq!(liveliness, want, "a zero timeout and no token");
            }
        }
    }

    /// A get and a querier asked with pico's default options, and a get given none, ask at the pico
    /// preset's request default, which blocks. The CONTROL is pico's DROP, read as `Drop`. Turned
    /// red by a default door that writes DROP, or by one that no longer reads the preset's value.
    #[test]
    fn a_default_get_and_querier_ask_at_the_presets_request_qos() {
        use crate::qos::{congestion_of, Z_CONGESTION_CONTROL_DROP};
        use crate::querier::{z_querier_options_default, z_querier_options_t};
        use wz_session_core::qos::CongestionControl;

        let contract = Ok(CongestionControl::DEFAULT_REQUEST);
        assert_eq!(
            congestion_of(Z_CONGESTION_CONTROL_DROP),
            Ok(CongestionControl::Drop),
            "CONTROL: DROP reads as Drop"
        );
        // SAFETY: each struct is zeroed, live and writable, and filled by its own door.
        let (get, querier) = unsafe {
            let mut get: z_get_options_t = core::mem::zeroed();
            z_get_options_default(&mut get);
            let mut querier: z_querier_options_t = core::mem::zeroed();
            z_querier_options_default(&mut querier);
            (get, querier)
        };
        assert_eq!(congestion_of(get.congestion_control), contract, "z_get");
        assert_eq!(
            congestion_of(querier.congestion_control),
            contract,
            "z_querier"
        );
        assert_eq!(
            Ok(defaults().parts.qos.congestion()),
            contract,
            "a get given no options"
        );
    }

    /// A NULL options pointer states what the options `z_get_options_default` writes do, read
    /// through the one reader a caller's options go through: the get's body reads NULL options as
    /// [`state_defaults`]. Turned red by a default that `stated_by` reads apart from it.
    #[test]
    fn a_null_gets_shape_is_the_default_options_shape() {
        let mut options: z_get_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: `options` is a live, writable struct.
        unsafe { z_get_options_default(&mut options) };
        let mut read = QueryAsk::PLAIN;
        state_query!(&mut read, &options).expect("the defaults are values the enums name");
        assert_eq!(shape(&read), shape(&defaults()));
        assert_eq!(
            shape(&stated(
                Z_CONSOLIDATION_MODE_AUTO,
                crate::reply_keyexpr::Z_REPLY_KEYEXPR_MATCHING_QUERY
            )),
            shape(&defaults())
        );
    }

    /// Every field a caller sets reaches the get's shape from its own field.
    #[test]
    fn a_gets_shape_reads_each_field_the_caller_set() {
        let mut options: z_get_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: `options` is a live, writable struct.
        unsafe { z_get_options_default(&mut options) };
        options.target = Z_QUERY_TARGET_ALL;
        options.consolidation = z_query_consolidation_t {
            mode: Z_CONSOLIDATION_MODE_NONE,
        };
        options.timeout_ms = 1234;
        options.accept_replies = crate::reply_keyexpr::Z_REPLY_KEYEXPR_ANY;
        options.congestion_control = crate::qos::Z_CONGESTION_CONTROL_DROP;
        options.priority = 2;
        options.is_express = true;
        let mut stated = QueryAsk::PLAIN;
        state_query!(&mut stated, &options).expect("values the enums name");
        assert_eq!(stated.parts.target, Some(QueryTarget::All));
        assert_eq!(stated.parts.consolidation, Some(ConsolidationMode::None));
        assert_eq!(stated.parts.timeout_ms, 1234);
        assert!(stated.parts.anyke);
        assert_eq!(
            stated.parts.qos,
            QosLevel::from_parts(
                wz_session_core::qos::Priority::from_wire(2),
                wz_session_core::qos::CongestionControl::Drop,
                true
            )
        );
        assert_ne!(shape(&stated), shape(&defaults()));
    }

    /// A get's closure is adopted only from a non-null callback, and a get whose payload or
    /// attachment had no room to be copied is refused with that code AFTER its closure is
    /// adopted, so the closure's drop runs and the caller's closure is left null.
    #[test]
    fn a_get_adopts_its_closure_before_a_refusal_for_room() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn counted_drop(_context: *mut c_void) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }
        let closure = || {
            let mut owned = z_owned_closure_reply_t::null_value();
            // SAFETY: `owned` is a live, writable closure struct.
            let code = unsafe {
                z_closure_reply(&mut owned, None, Some(counted_drop), core::ptr::null_mut())
            };
            assert_eq!(code, Z_OK);
            owned
        };

        let moved = |payload: MovedBytes, attachment: MovedBytes| {
            Some(Moved::of(MovedParts {
                payload,
                attachment,
                encoding: None,
                source_info: None,
            }))
        };
        // SAFETY: a null callback is refused before anything is adopted.
        let refused = unsafe { Moved::adopt(&None, core::ptr::null_mut()) };
        assert!(matches!(refused, Err(Z_ERR_NULL)));
        assert_eq!(DROPS.load(Ordering::SeqCst), 0);

        for (payload, attachment) in [
            (Err(crate::bytes::NoRoom), Ok(None)),
            (Ok(None), Err(crate::bytes::NoRoom)),
        ] {
            let before = DROPS.load(Ordering::SeqCst);
            let mut owned = closure();
            // SAFETY: `owned` is a valid closure moved into the call.
            let refused = unsafe {
                Moved::adopt(
                    &moved(payload, attachment),
                    z_closure_reply_move(&mut owned),
                )
            };
            assert!(
                matches!(refused, Err(code) if code == crate::bytes::no_room_code(crate::bytes::NoRoom))
            );
            assert_eq!(
                DROPS.load(Ordering::SeqCst),
                before + 1,
                "the refused get's closure is reported over"
            );
            assert!(owned.drop.is_none(), "the caller's closure was taken");
        }

        let before = DROPS.load(Ordering::SeqCst);
        let mut owned = closure();
        // SAFETY: `owned` is a valid closure moved into the call.
        let taken = unsafe { Moved::adopt(&None, z_closure_reply_move(&mut owned)) };
        let cclosure = taken.unwrap_or_else(|_| panic!("a get with room adopts"));
        assert!(owned.drop.is_none(), "the caller's closure was taken");
        asked(b"p=1", defaults(), |query| {
            assert_eq!(query.parts.parameters, b"p=1");
            let carried = query.parts.carried().expect("the wire carries it");
            assert!(carried.value.is_none() && carried.attachment.is_none());
            assert!(carried.source_info.is_none());
        });
        drop(cclosure);
        assert_eq!(DROPS.load(Ordering::SeqCst), before + 1);
    }

    /// Each get door's options move their parts into the get from the field that holds each, read
    /// typed, and once: a second take off the same options finds each moved value gone. NULL
    /// options move nothing, and a borrow of a delivered sample's payload is read where it lies.
    /// Turned red by a `moved_at` that names another field than the struct holds the part in
    /// (`z_get_options_t`'s, `z_querier_get_options_t`'s), a take that leaves the caller's value
    /// in place, or one that copies a borrow.
    #[test]
    fn a_get_doors_options_move_their_parts_in_once() {
        use crate::abi::z_owned_bytes_t;
        use crate::encoding::{z_encoding_from_str, z_encoding_move, z_owned_encoding_t};
        use crate::{z_bytes_copy_from_str, z_bytes_move};

        // As the get's body takes a moved payload or attachment.
        let take = |moved: *mut crate::abi::z_moved_bytes_t| {
            // SAFETY: `moved` is null or a moved value this test made.
            unsafe { crate::bytes::take_moved_bytes(moved) }
        };
        // SAFETY: each pointer is null or a moved value this test made, taken as the get's body
        // takes it.
        let read = |at: MovedAt| unsafe {
            (
                take(at.payload)
                    .ok()
                    .flatten()
                    .map(|b| b.as_slice().to_vec()),
                take(at.attachment)
                    .ok()
                    .flatten()
                    .map(|b| b.as_slice().to_vec()),
                crate::encoding::take_moved_encoding(at.encoding)
                    .map(|encoding| encoding.view().schema.is_some()),
            )
        };
        let taken = (Some(b"v".to_vec()), Some(b"a".to_vec()), Some(true));
        let gone = (None, None, None);
        // zenoh-pico's drop, which ends its get, clears the schema alone, so an encoding keeps its id
        // (`vendor/zenoh-pico/src/api/api.c` @ `z_encoding_drop(opt.encoding);`): one moved in may be a
        // constant of read-only data, where nothing can be written.
        let left = (None, None, Some(false));
        assert_eq!(read(MovedAt::NONE), gone, "NULL options move nothing");

        // A borrow of a delivered sample's payload is read where its marshal holds it, as a put
        // reads it: the get is asked within the call, which the marshal outlives.
        let lent_bytes = *b"lent";
        // SAFETY: `lent_bytes` outlives `held`, which outlives every read of the borrow.
        let held = unsafe { crate::bytes::ByteBuf::lent(&lent_bytes) };
        let mut lent = crate::abi::z_moved_bytes_t {
            _this: z_owned_bytes_t::borrowed(&held),
        };
        let borrowed = take(core::ptr::addr_of_mut!(lent))
            .expect("a borrow asks no room")
            .expect("a borrow is read");
        assert_eq!(
            borrowed.as_slice().as_ptr(),
            lent_bytes.as_ptr(),
            "a borrow is not copied"
        );
        drop(borrowed);

        let bytes = |text: &core::ffi::CStr| {
            let mut owned = z_owned_bytes_t::null_value();
            // SAFETY: `owned` is a live, writable struct and `text` NUL-terminated.
            assert_eq!(
                unsafe { z_bytes_copy_from_str(&mut owned, text.as_ptr()) },
                Z_OK
            );
            owned
        };
        let encoding = || {
            let mut owned = z_owned_encoding_t::null_value();
            // SAFETY: as above.
            assert_eq!(
                unsafe { z_encoding_from_str(&mut owned, c"text/plain;s".as_ptr()) },
                Z_OK
            );
            owned
        };

        let (mut value, mut attachment, mut coding) = (bytes(c"v"), bytes(c"a"), encoding());
        let mut options: z_get_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: `options` is a live, writable struct; the moved values live in this frame.
        unsafe {
            z_get_options_default(&mut options);
            options.payload = z_bytes_move(&mut value);
            options.attachment = z_bytes_move(&mut attachment);
            options.encoding = z_encoding_move(&mut coding);
            assert_eq!(read(options.moved_at()), taken, "a get's own");
            assert_eq!(read(options.moved_at()), left, "taken once");
        }

        let (mut value, mut attachment, mut coding) = (bytes(c"v"), bytes(c"a"), encoding());
        let mut options: crate::querier::z_querier_get_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        unsafe {
            crate::querier::z_querier_get_options_default(&mut options);
            options.payload = z_bytes_move(&mut value);
            options.attachment = z_bytes_move(&mut attachment);
            options.encoding = z_encoding_move(&mut coding).cast();
            assert_eq!(read(options.moved_at()), taken, "a querier's get's");
            assert_eq!(read(options.moved_at()), left, "taken once");
        }
    }

    /// The token a get door's options move in is taken from its field, once, for a get of the
    /// session, of a querier and of the liveliness tokens alike. Turned red by a `moved_at` whose
    /// token names another field.
    #[cfg(feature = "unstable-api")]
    #[test]
    fn a_get_doors_token_is_taken_from_its_field_once() {
        use crate::cancellation::take_moved_cancellation_token as take;
        use crate::cancellation::{
            z_cancellation_token_move, z_cancellation_token_new, z_owned_cancellation_token_t,
        };
        #[cfg(feature = "object-pool")]
        let _held = crate::cancellation::pool_of_tokens_held();
        let token = || {
            let mut owned: z_owned_cancellation_token_t = unsafe { core::mem::zeroed() };
            // SAFETY: `owned` is a live, writable struct.
            assert_eq!(unsafe { z_cancellation_token_new(&mut owned) }, Z_OK);
            owned
        };
        // SAFETY: each options struct is a live local whose token is moved in from this frame.
        unsafe {
            let mut held = token();
            let mut options: z_get_options_t = core::mem::zeroed();
            options.cancellation_token = z_cancellation_token_move(&mut held);
            assert!(take(options.moved_at().token).is_some(), "a get's own");
            assert!(take(options.moved_at().token).is_none(), "taken once");

            let mut held = token();
            let mut options: crate::querier::z_querier_get_options_t = core::mem::zeroed();
            options.cancellation_token = z_cancellation_token_move(&mut held);
            assert!(
                take(options.moved_at().token).is_some(),
                "a querier's get's"
            );
            assert!(take(options.moved_at().token).is_none(), "taken once");

            #[cfg(feature = "liveliness-get")]
            {
                let mut held = token();
                let mut options: crate::liveliness::z_liveliness_get_options_t =
                    core::mem::zeroed();
                options.cancellation_token = z_cancellation_token_move(&mut held);
                assert!(
                    take(options.moved_at().token).is_some(),
                    "a liveliness get's"
                );
                assert!(take(options.moved_at().token).is_none(), "taken once");
            }
        }
    }

    /// A pooled token's slot goes back to its pool once the last of its handles and of the gets it
    /// was handed to let go, in whichever order they end, over a seeded run of news, clones,
    /// cancels, drops, gets of the session, of a querier and of the liveliness tokens, and ends of
    /// those gets: after each step the pool holds one slot for each token a handle or a get still
    /// holds. Turned red by a get door that takes no count of the token it is handed
    /// (`moved_at`), or a token whose slot its last count keeps (`give_back_token`).
    #[cfg(feature = "object-pool")]
    #[test]
    fn a_pooled_tokens_slot_goes_back_once_its_handles_and_gets_let_go() {
        use crate::cancellation::{
            take_moved_cancellation_token, z_cancellation_token_cancel, z_cancellation_token_clone,
            z_cancellation_token_drop, z_cancellation_token_loan, z_cancellation_token_loan_mut,
            z_cancellation_token_move, z_cancellation_token_new, z_owned_cancellation_token_t,
        };
        use wz_capi_port::cancellation::CancellationToken;
        use wz_capi_port::lodge::Strong;
        /// A token of the run: the handles the program holds and the counts its gets hold.
        struct Held {
            handles: std::vec::Vec<z_owned_cancellation_token_t>,
            gets: std::vec::Vec<Strong<CancellationToken>>,
        }
        /// A get door's options with `handle` moved in, read as that door reads them: the count
        /// the get holds.
        unsafe fn handed(
            handle: &mut z_owned_cancellation_token_t,
            door: usize,
        ) -> Strong<CancellationToken> {
            // SAFETY: each options struct is a live local, every moved field null but the token.
            unsafe {
                let at = match door {
                    0 => {
                        let mut options: z_get_options_t = core::mem::zeroed();
                        options.cancellation_token = z_cancellation_token_move(handle);
                        options.moved_at()
                    }
                    #[cfg(feature = "liveliness-get")]
                    2 => {
                        let mut options: crate::liveliness::z_liveliness_get_options_t =
                            core::mem::zeroed();
                        options.cancellation_token = z_cancellation_token_move(handle);
                        options.moved_at()
                    }
                    _ => {
                        let mut options: crate::querier::z_querier_get_options_t =
                            core::mem::zeroed();
                        options.cancellation_token = z_cancellation_token_move(handle);
                        options.moved_at()
                    }
                };
                take_moved_cancellation_token(at.token)
                    .expect("the door takes the token it is handed")
            }
        }

        let _held = crate::cancellation::pool_of_tokens_held();
        let in_use = || crate::process_pool::token_report().in_use;
        let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
        let mut next = |bound: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % bound as u64) as usize
        };
        let mut tokens: std::vec::Vec<Held> = std::vec::Vec::new();
        // SAFETY: all-zero bytes are a null token.
        let mut first: z_owned_cancellation_token_t = unsafe { core::mem::zeroed() };
        // SAFETY: a local handle.
        assert_eq!(
            unsafe { z_cancellation_token_new(&mut first) },
            Z_OK,
            "CONTROL: the pools are reserved and hold a token"
        );
        let before = in_use();
        let (mut gets_handed, mut gets_ended) = (0usize, 0usize);
        for _ in 0..2000 {
            let step = next(6);
            match step {
                0 if tokens.len() < 8 => {
                    // SAFETY: all-zero bytes are a null token.
                    let mut handle: z_owned_cancellation_token_t = unsafe { core::mem::zeroed() };
                    // SAFETY: a local handle.
                    assert_eq!(unsafe { z_cancellation_token_new(&mut handle) }, Z_OK);
                    tokens.push(Held {
                        handles: std::vec![handle],
                        gets: std::vec::Vec::new(),
                    });
                }
                1 | 2 | 5 if !tokens.is_empty() => {
                    let at = next(tokens.len());
                    let held = &mut tokens[at];
                    if held.handles.is_empty() {
                        continue;
                    }
                    let one = next(held.handles.len());
                    match step {
                        1 => {
                            // SAFETY: all-zero bytes are a null token.
                            let mut copy: z_owned_cancellation_token_t =
                                unsafe { core::mem::zeroed() };
                            // SAFETY: a live handle and a local one.
                            let cloned = unsafe {
                                z_cancellation_token_clone(
                                    &mut copy,
                                    z_cancellation_token_loan(&held.handles[one]),
                                )
                            };
                            assert_eq!(cloned, Z_OK);
                            held.handles.push(copy);
                        }
                        2 => {
                            let mut handle = held.handles.swap_remove(one);
                            // SAFETY: a live handle, let go of once.
                            unsafe {
                                z_cancellation_token_drop(z_cancellation_token_move(&mut handle))
                            };
                        }
                        _ => {
                            // SAFETY: a live handle; no get registered a link to wait for.
                            let cancelled = unsafe {
                                z_cancellation_token_cancel(z_cancellation_token_loan_mut(
                                    &mut held.handles[one],
                                ))
                            };
                            assert_eq!(cancelled, Z_OK);
                        }
                    }
                }
                3 if !tokens.is_empty() => {
                    let at = next(tokens.len());
                    let held = &mut tokens[at];
                    if held.handles.is_empty() {
                        continue;
                    }
                    let one = next(held.handles.len());
                    let mut handle = held.handles.swap_remove(one);
                    // SAFETY: a live handle, moved into the options once.
                    held.gets.push(unsafe { handed(&mut handle, next(3)) });
                    gets_handed += 1;
                }
                4 if !tokens.is_empty() => {
                    let at = next(tokens.len());
                    let held = &mut tokens[at];
                    if held.gets.is_empty() {
                        continue;
                    }
                    let one = next(held.gets.len());
                    drop(held.gets.swap_remove(one));
                    gets_ended += 1;
                }
                _ => continue,
            }
            tokens.retain(|held| !held.handles.is_empty() || !held.gets.is_empty());
            assert_eq!(
                in_use(),
                before + tokens.len(),
                "one slot for each token a handle or a get holds"
            );
        }
        assert!(
            gets_handed > 0 && gets_ended > 0,
            "CONTROL: the run handed tokens to gets and ended gets"
        );
        for held in tokens {
            for mut handle in held.handles {
                // SAFETY: a live handle, let go of once.
                unsafe { z_cancellation_token_drop(z_cancellation_token_move(&mut handle)) };
            }
            drop(held.gets);
        }
        assert_eq!(in_use(), before, "every token of the run went back");
        // SAFETY: a live handle, let go of once.
        unsafe { z_cancellation_token_drop(z_cancellation_token_move(&mut first)) };
        assert_eq!(in_use(), before - 1);
    }

    /// The parameters a get reads: none for a zero length, the bytes otherwise, and a refusal for a
    /// null pointer with a length. Turned red by `parameters_in` reading that one as none.
    #[test]
    fn a_gets_parameters_are_read_where_they_lie() {
        let text = b"a=1;b=2\0";
        let ptr = text.as_ptr().cast::<core::ffi::c_char>();
        // SAFETY: `text` is NUL-terminated and readable for its length.
        unsafe {
            assert_eq!(parameters_in(core::ptr::null(), 3), Err(Z_EINVAL));
            assert_eq!(parameters_in(core::ptr::null(), 0), Ok(&b""[..]));
            assert_eq!(parameters_in(ptr, 0), Ok(&b""[..]));
            assert_eq!(parameters_in(ptr, 3), Ok(&b"a=1"[..]));
        }
    }

    /// Every get door adopts its closure before it reads where the get is asked from: a get on no
    /// session and a get through no querier each run the closure's drop once, answer
    /// `Z_ERR_NULL` and leave the caller's closure null. Turned red by a get door that
    /// reads the session or the querier before the adoption (the drop count stays where it was).
    #[test]
    fn a_get_from_a_querier_and_from_a_session_adopt_alike() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn counted_drop(_context: *mut c_void) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }
        let closure = || {
            let mut owned = z_owned_closure_reply_t::null_value();
            // SAFETY: `owned` is a live, writable closure struct.
            let code = unsafe {
                z_closure_reply(&mut owned, None, Some(counted_drop), core::ptr::null_mut())
            };
            assert_eq!(code, Z_OK);
            owned
        };

        let mut owned = closure();
        // SAFETY: a null session, key and parameters; `owned` is a valid closure moved in.
        let rc = unsafe {
            z_get(
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null(),
                z_closure_reply_move(&mut owned),
                core::ptr::null_mut(),
            )
        };
        assert_eq!(rc, Z_ERR_NULL, "no session");
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            1,
            "the session's get dropped it"
        );
        assert!(owned.drop.is_none(), "the caller's closure was taken");

        let mut owned = closure();
        // SAFETY: a null querier and parameters; `owned` is a valid closure moved in.
        let rc = unsafe {
            crate::querier::z_querier_get_with_parameters_substr(
                core::ptr::null(),
                core::ptr::null(),
                0,
                z_closure_reply_move(&mut owned),
                core::ptr::null_mut(),
            )
        };
        assert_eq!(rc, Z_ERR_NULL, "no querier");
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            2,
            "the querier's get dropped it"
        );
        assert!(owned.drop.is_none(), "the caller's closure was taken");
    }
}
