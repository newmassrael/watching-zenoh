// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The publisher plane: a declared handle that publishes on a fixed keyexpr.
//!
//! ## The options structs are MIRRORED FIELD FOR FIELD, not sized by hand
//!
//! `z_publisher_options_t` and `z_publisher_put_options_t` are TRANSPARENT in
//! upstream's header (`zenoh_commons.h:644-673` / `902-923`): the C side stack-
//! allocates one, calls `*_options_default` on it, then assigns to its fields. So
//! a matching total size is not enough — every field must sit at upstream's
//! offset.
//!
//! They are therefore declared here with the SAME fields in the SAME order and
//! Rust computes the layout, which is exactly how upstream's header came to exist
//! (cbindgen emitted it FROM the Rust structs). Hand-computing a byte count would
//! be re-deriving what the compiler already knows, and it is the step that gets
//! silently wrong.
//!
//! Both are FEATURE-DEPENDENT — `Z_FEATURE_UNSTABLE_API` adds `reliability` to
//! one and `source_info` to the other — so each has two arms under the crate's
//! existing `zenoh-c-no-unstable-api` feature, the same split `z_owned_bytes_t`
//! already carries. The lane measures both against the installed header.
//!
//! ## What a publisher IS here
//!
//! A publisher is its write filter's row, as zenoh-pico's is: the row keeps its key and the
//! declaration it names the key by, the options it was declared with and what its declaration
//! stated, and the handle keeps the session's engine and the filter alone (`PublisherState`).
//! Every write of it goes through the filter (`SessionApi::publish_filtered`), which names the
//! key as the row keeps it, and the sibling `wz-capi-pico` keeps its publisher the same way.

use std::ffi::c_void;
use std::ptr::NonNull;
#[cfg(feature = "switch-doors")]
use std::sync::atomic::Ordering;

#[cfg(feature = "switch-doors")]
use wz_session_core::admission_retry::AdmissionRetry;
use wz_session_core::bounded::heap_box;
use wz_session_core::link_restriction::EntityLinks;
#[cfg(feature = "switch-doors")]
use wz_session_core::link_restriction::LinkRestriction;
use wz_session_core::locality::Locality;
use wz_session_core::policy::SendWithoutLink;
use wz_session_core::publish_options::{PublishEncoding, PublishOptions, QosLevels};
use wz_session_core::qos::{CongestionControl, Priority};
use wz_session_core::sample::SampleKind;
use wz_session_core::session_tables::own_key::{Asking, FilterAsk, KeyStated, OwnPrefix, RowAsk};
use wz_session_core::session_tables::{FilterFacts, KeyLoan, Plane, KEY_LOAN_WORDS};

use crate::abi::{
    z_loaned_keyexpr_t, z_loaned_publisher_t, z_loaned_session_t, z_moved_bytes_t,
    z_moved_encoding_t, z_moved_publisher_t, z_owned_publisher_t, Handle,
};
use crate::bytes::{take_payload, Payload};
use crate::ffi::{guard_val, guarded};
use crate::keyexpr::keyexpr_str;
use crate::option_defaults::{defaults, preset, write_defaults, Defaults, Preset};
#[cfg(feature = "switch-doors")]
use crate::result::Z_EUNAVAILABLE;
use crate::result::{delete_code, publish_refusal, ZResult, Z_EGENERIC, Z_EINVAL, Z_ENULL, Z_OK};
use crate::session::session_handle;
use crate::statement::stated_on;
// The engine is its own type and answers the port's calls by the traits: the session's id
// `z_publisher_id` reads, the links a stated declaration keeps (`PublisherState::stated`), and
// what the tests ask of it.
#[cfg(all(
    feature = "os-host",
    any(
        test,
        not(feature = "zenoh-c-no-unstable-api"),
        feature = "switch-doors"
    )
))]
use wz_capi_port::SessionApi;
#[cfg(feature = "switch-doors")]
use wz_capi_port::{DeclareRefusal, Refusal};

/// zenoh-c's `z_congestion_control_t` — a plain C enum, so `c_int`-sized.
pub type z_congestion_control_t = std::ffi::c_int;
/// zenoh-c's `z_priority_t`.
pub type z_priority_t = std::ffi::c_int;
/// zenoh-c's `z_reliability_t`.
pub type z_reliability_t = std::ffi::c_int;
/// zenoh-c's `zc_locality_t` (`zenoh_commons.h:273-286`).
pub type zc_locality_t = std::ffi::c_int;

// R311y545 — THE TWO CONSTANTS BELOW WERE WRONG, AND THE ERROR HAS ONE CAUSE:
// zenoh-c's enums are NOT zenoh-pico's, and this crate was carrying the pico
// sibling's values. zenoh-pico has `Z_CONGESTION_CONTROL_BLOCK = 1` /
// `DROP = 0` (`api/constants.h`); zenoh-c INVERTS them. It was invisible while
// the fields were accepted-and-ignored — nothing read the value — and it
// becomes a wire divergence the moment they are honoured, which is what this
// round does.
//
// MEASURED, not read: a C probe compiled against the installed header and
// linked against the real `libzenohc.so` prints
// `publisher.congestion_control=1`, and the twice-and-diff leg
// `upstream_option_defaults_on_wz_capi_c_match_real_libzenohc` now runs that
// probe against BOTH libraries on every C1cc pass so a future edit cannot
// re-introduce either value.
/// `Z_CONGESTION_CONTROL_BLOCK` = 0 (`zenoh_commons.h:45-60`) — messages are
/// NOT dropped on congestion. Note the inversion against zenoh-pico.
pub const Z_CONGESTION_CONTROL_BLOCK: z_congestion_control_t = 0;
/// `Z_CONGESTION_CONTROL_DROP` = 1 — upstream's publisher default
/// (`CongestionControl::DEFAULT_PUSH`).
pub const Z_CONGESTION_CONTROL_DROP: z_congestion_control_t = 1;
/// `Z_CONGESTION_CONTROL_BLOCK_FIRST` = 2 — present only under
/// `Z_FEATURE_UNSTABLE_API`.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
pub const Z_CONGESTION_CONTROL_BLOCK_FIRST: z_congestion_control_t = 2;
/// `Z_PRIORITY_REAL_TIME` = 1 — upstream's highest application priority.
pub const Z_PRIORITY_REAL_TIME: z_priority_t = 1;
/// `Z_PRIORITY_DATA` = 5 — upstream's default priority.
pub const Z_PRIORITY_DATA: z_priority_t = 5;
/// `Z_PRIORITY_BACKGROUND` = 7 — upstream's lowest.
pub const Z_PRIORITY_BACKGROUND: z_priority_t = 7;
/// `Z_RELIABILITY_BEST_EFFORT` = 0 (`commons.rs:300-305`).
pub const Z_RELIABILITY_BEST_EFFORT: z_reliability_t = 0;
/// `Z_RELIABILITY_RELIABLE` = 1 — upstream's default
/// (`z_reliability_default()` = `Reliability::default()`). This was 0, the
/// second half of the pico-values transcription described above.
pub const Z_RELIABILITY_RELIABLE: z_reliability_t = 1;
/// `ZC_LOCALITY_ANY` = 0.
pub const ZC_LOCALITY_ANY: zc_locality_t = 0;
/// `ZC_LOCALITY_SESSION_LOCAL` = 1.
pub const ZC_LOCALITY_SESSION_LOCAL: zc_locality_t = 1;
/// `ZC_LOCALITY_REMOTE` = 2.
pub const ZC_LOCALITY_REMOTE: zc_locality_t = 2;

// --- R311y568: the option struct + four constant getters --------------------

/// Options for `z_publisher_delete` (`zenoh_commons.h:890-895`) — 8 bytes, one
/// field.
///
/// R311y568 — NOT DECLARED until this round; [`z_publisher_delete`] took
/// `*mut c_void`, which is the same "no signature to write against" gap y565
/// closed for `z_query_reply_del_options_t` and y545 for `z_put_options_t`.
#[repr(C)]
pub struct z_publisher_delete_options_t {
    /// The timestamp of this message. BORROWED — a concrete struct the caller
    /// keeps, as on every other option struct that carries one.
    pub timestamp: *const crate::timestamp::z_timestamp_t,
}

/// Fill default publisher-delete options (zenoh-c
/// `z_publisher_delete_options_default`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_delete_options_default(
    this_: *mut z_publisher_delete_options_t,
) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), PUBLISHER_DELETE_DEFAULTS) };
}

/// The defaults [`z_publisher_delete_options_default`] writes: a null timestamp.
const PUBLISHER_DELETE_DEFAULTS: Defaults = defaults!(z_publisher_delete_options_t);

// The four constant getters. Each returns a value this file already names as a
// constant, so the getter is a one-line read rather than a second transcription
// — and each value was MEASURED against the real `libzenohc.so` by a C probe
// before being written here, because this file has been wrong about exactly
// this kind of number before (see the R311y545 note above).

/// zenoh's default congestion control for PUSH messages — a put (zenoh-c
/// `z_internal_congestion_control_default_push`).
///
/// `Z_CONGESTION_CONTROL_DROP` (1), measured. Note that this is the OPPOSITE of
/// the request / response default below: a data push may be dropped under
/// congestion, while a query must not be.
#[no_mangle]
pub extern "C" fn z_internal_congestion_control_default_push() -> z_congestion_control_t {
    Z_CONGESTION_CONTROL_DROP
}

/// zenoh's default congestion control for REQUEST messages — a get (zenoh-c
/// `z_internal_congestion_control_default_request`).
///
/// `Z_CONGESTION_CONTROL_BLOCK` (0), measured: the request default
/// (`CongestionControl::DEFAULT_REQUEST`), which the get and querier option defaults write.
#[no_mangle]
pub extern "C" fn z_internal_congestion_control_default_request() -> z_congestion_control_t {
    REQUEST_CONGESTION
}

/// The congestion control a request is sent at when its asker states none, as zenoh-c spells it:
/// what [`z_internal_congestion_control_default_request`] answers and the get and querier option
/// defaults write.
pub(crate) const REQUEST_CONGESTION: z_congestion_control_t =
    congestion_to_c(wz_session_core::qos::CongestionControl::DEFAULT_REQUEST);

// R2239 — `z_internal_congestion_control_default_response` used to be here.
// zenoh-c 1.10.0 RETIRED it: the pinned header declares two of the family and
// the pinned `libzenohc.so` exports two (`nm -D`, push and request). A symbol
// wz defines and the reference does not is a surface that is not the ABI it
// claims to be, which is what `wz_exports_nothing_the_reference_does_not`
// measures — and nothing in this crate called it.

/// zenoh's default priority (zenoh-c `z_priority_default`).
///
/// `Z_PRIORITY_DATA` (5), measured.
#[no_mangle]
pub extern "C" fn z_priority_default() -> z_priority_t {
    Z_PRIORITY_DATA
}

/// zenoh's default RELIABILITY (zenoh-c `z_reliability_default`).
///
/// `Z_RELIABILITY_RELIABLE` (1). UNSTABLE-gated, as upstream gates both this and
/// the `reliability` option fields it supplies a default for.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
#[no_mangle]
pub extern "C" fn z_reliability_default() -> z_reliability_t {
    Z_RELIABILITY_RELIABLE
}

/// zenoh's default destination locality (zenoh-c `zc_locality_default`).
///
/// `ZC_LOCALITY_ANY` (0), measured — both local and remote.
#[no_mangle]
pub extern "C" fn zc_locality_default() -> zc_locality_t {
    ZC_LOCALITY_ANY
}

/// The SAME default under upstream's newer spelling (zenoh-c
/// `z_locality_default`).
///
/// R2239 — zenoh-c 1.10.0 defines BOTH `z_locality_default` and
/// `zc_locality_default` (measured with `nm -D` on the pinned
/// `libzenohc.so`), so this is an addition rather than the rename its
/// `reply_keyexpr` neighbour needed. Delegates rather than repeating the
/// constant: two entry points to one answer, which is what upstream ships.
#[no_mangle]
pub extern "C" fn z_locality_default() -> zc_locality_t {
    zc_locality_default()
}

/// zenoh-c's `z_congestion_control_t` as wz's typed [`CongestionControl`], or `Z_EINVAL` for a
/// value the enum does not name: the one reading of the field, made where the call is.
///
/// `BLOCK_FIRST` maps to `BlockFirst`, as upstream's `From<z_congestion_control_t>` does
/// (`zenoh-c/src/commons.rs` @ `z_congestion_control_t::BLOCK_FIRST => CongestionControl::BlockFirst,`):
/// zenoh's QoS byte encodes `BlockFirst` in a bit of its own. The constant exists only in the
/// unstable-API arm, as upstream's enum variant does; in the other arm 2 is not a value of the
/// type and is refused as any other.
pub(crate) const fn congestion_of(c: z_congestion_control_t) -> Result<CongestionControl, ZResult> {
    match c {
        Z_CONGESTION_CONTROL_BLOCK => Ok(CongestionControl::Block),
        Z_CONGESTION_CONTROL_DROP => Ok(CongestionControl::Drop),
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        Z_CONGESTION_CONTROL_BLOCK_FIRST => Ok(CongestionControl::BlockFirst),
        _ => Err(Z_EINVAL),
    }
}

/// zenoh-c's `z_reliability_t` as wz's typed reliability, as upstream's
/// `From<z_reliability_t>` gives it (`BEST_EFFORT = 0`, `RELIABLE = 1`), or `Z_EINVAL` for a
/// value the enum does not name.
///
/// Upstream folds it on put, delete and publisher declare, and documents what
/// it is for: not retransmission, but "a marker on the wire" that "may be used
/// to select the best link available"
/// (`zenoh-c/src/commons.rs` @ `/// It is rather used as a marker on the wire and it may be used to select the best link available (e.g. TCP for reliable data and UDP for best effort data).`).
/// In wz that marker is the frame's reliable flag, which
/// `PublishOptions::reliability` already drives.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
pub(crate) const fn reliability_of(
    r: z_reliability_t,
) -> Result<wz_session_core::reliability::Reliability, ZResult> {
    match r {
        Z_RELIABILITY_BEST_EFFORT => Ok(wz_session_core::reliability::Reliability::BestEffort),
        Z_RELIABILITY_RELIABLE => Ok(wz_session_core::reliability::Reliability::Reliable),
        _ => Err(Z_EINVAL),
    }
}

/// R2946 — wz's typed [`CongestionControl`] as zenoh-c's value, the inverse of
/// [`congestion_of`] (upstream's `From<CongestionControl>`,
/// `zenoh-c/src/commons.rs` @ `CongestionControl::BlockFirst => z_congestion_control_t::BLOCK_FIRST,`).
///
/// Without the unstable API upstream has no `BLOCK_FIRST` to report, and the
/// zenoh it is built on decodes the block-first flag alone as `Drop`
/// (`commons/zenoh-protocol/src/network/mod.rs` @
/// `(false, true) => CongestionControl::Drop,`), so that arm reports `DROP`.
pub(crate) const fn congestion_to_c(c: CongestionControl) -> z_congestion_control_t {
    match c {
        CongestionControl::Block => Z_CONGESTION_CONTROL_BLOCK,
        CongestionControl::Drop => Z_CONGESTION_CONTROL_DROP,
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        CongestionControl::BlockFirst => Z_CONGESTION_CONTROL_BLOCK_FIRST,
        #[cfg(feature = "zenoh-c-no-unstable-api")]
        CongestionControl::BlockFirst => Z_CONGESTION_CONTROL_DROP,
    }
}

/// zenoh-c's `z_priority_t` as wz's typed [`Priority`], or `Z_EINVAL` for a value the enum does
/// not name.
///
/// zenoh-c's enum spans 1..=7; wire priority 0 (`Control`) is reserved for zenoh's own control
/// traffic and has no zenoh-c spelling, so it is accepted on the wire and never taken from a C
/// option.
pub(crate) const fn priority_of(p: z_priority_t) -> Result<Priority, ZResult> {
    match p {
        1..=7 => Ok(Priority::from_wire(p as u8)),
        _ => Err(Z_EINVAL),
    }
}

/// The priority `*_options_default` writes, read through [`priority_of`], so the default is
/// stated once, as the C value the options carry.
pub(crate) const DEFAULT_PRIORITY: Priority = match priority_of(Z_PRIORITY_DATA) {
    Ok(priority) => priority,
    Err(_) => panic!("Z_PRIORITY_DATA is a value of z_priority_t"),
};

/// The congestion control a put's `*_options_default` writes, read through [`congestion_of`].
pub(crate) const DEFAULT_CONGESTION: CongestionControl =
    match congestion_of(Z_CONGESTION_CONTROL_DROP) {
        Ok(congestion) => congestion,
        Err(_) => panic!("Z_CONGESTION_CONTROL_DROP is a value of z_congestion_control_t"),
    };

/// Options for `z_declare_publisher` (`zenoh_commons.h:644-673`).
///
/// `encoding` is a `z_moved_encoding_t*`, and R311y545 made it a TYPED pointer
/// because the field is now READ: the declare path resolves the label through
/// `take_stated_encoding` and every put
/// on this publisher carries it. The layout is unchanged — a pointer is a
/// pointer — but the type now says what the code does.
#[repr(C)]
pub struct z_publisher_options_t {
    /// Default encoding for messages published here.
    pub encoding: *mut z_moved_encoding_t,
    /// Congestion control to apply when routing.
    pub congestion_control: z_congestion_control_t,
    /// Priority of published messages.
    pub priority: z_priority_t,
    /// Bypass batching for lower latency.
    pub is_express: bool,
    /// Publisher reliability. Present only under `Z_FEATURE_UNSTABLE_API`.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    pub reliability: z_reliability_t,
    /// Allowed destination for this publisher.
    pub allowed_destination: zc_locality_t,
}

/// Options for `z_publisher_put` (`zenoh_commons.h:902-923`).
#[repr(C)]
pub struct z_publisher_put_options_t {
    /// Encoding of the published data. Overrides the publisher's default when
    /// set, as upstream's `PutBuilder::encoding` does.
    pub encoding: *mut z_moved_encoding_t,
    /// Timestamp of the publication — a BORROWED `const z_timestamp_t*`,
    /// null for "unstamped".
    ///
    /// R2947 — READ, as upstream's `z_publisher_put` reads it
    /// (`zenoh-c/src/publisher.rs` @ `builder = builder.timestamp(Some(*timestamp.as_rust_type_ref()));`),
    /// through the same `crate::timestamp::timestamp_hint` seam the
    /// session-level put and both deletes use. It used to be UNREAD on the
    /// premise that `z_timestamp_t` was not declared here; the type has been
    /// declared since R311y557 and this field was the one reader left behind.
    pub timestamp: *const c_void,
    /// Source info. Present only under `Z_FEATURE_UNSTABLE_API`.
    ///
    /// R311y563 — READ and CONSUMED (a `z_moved_*` field transfers ownership on
    /// every path, including the error ones).
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    pub source_info: *const crate::source_info::z_source_info_t,
    /// Attachment to carry alongside the payload.
    pub attachment: *mut z_moved_bytes_t,
}

/// What a publisher lends of its key, written in its write filter's row's loan words
/// (`KeyLoan`): the key as zenoh-c lends one, aliasing the text the
/// row keeps, which [`z_publisher_keyexpr`] answers, and the declaration every write names the
/// whole key by, `None` for the literal. Neither holds anything: the row holds the text and the
/// declaration while the filter stands.
#[repr(C)]
struct RowLoan {
    key: z_loaned_keyexpr_t,
    own: Option<wz_session_core::wire_id::ExprId>,
}

const _: () = assert!(
    std::mem::size_of::<RowLoan>() <= KEY_LOAN_WORDS * std::mem::size_of::<usize>()
        && std::mem::align_of::<RowLoan>() <= std::mem::align_of::<usize>(),
    "a publisher's loan fits its row's loan words"
);

impl RowLoan {
    /// The key the row keeps.
    fn text(&self) -> Option<&str> {
        // SAFETY: the alias was made over the text of the row these words lie in, which stands
        // while they are read.
        unsafe { self.key.alias_text() }
    }
}

/// The bit of a publisher's facts word ([`FilterFacts::word`]) that says its declaration stated
/// links, a retry or the all-or-none form ([`PublishOptions::statement`]), which each write then reads off
/// its row: the first of the bits the word keeps for this ABI.
#[cfg(feature = "switch-doors")]
const STATED: u32 = 1 << FilterFacts::KIND_AT;

/// The bit of a publisher's facts word that says its session answers a write its link failed as a
/// failed one (`send-without-link = refuse`): written as the publisher is declared, since a write on
/// it is made without the session's handle.
const TELLS_UNSENT: u32 = 1 << (FilterFacts::KIND_AT + 1);

/// What the session of the publisher whose row keeps `facts` answers a write its link failed. Read
/// before the write is made: the row goes with a session closed under it.
fn unsent_of(facts: &FilterFacts) -> SendWithoutLink {
    if facts.word().load(Ordering::Relaxed) & TELLS_UNSENT != 0 {
        SendWithoutLink::Refuse
    } else {
        SendWithoutLink::Accept
    }
}

/// What a publisher's statement states beside its links, in the bytes its filter's row keeps for
/// this ABI where it states either: a retry of `attempts` further passes, zero for none, and
/// whether each write goes to all of its links or to none.
#[cfg(feature = "switch-doors")]
#[derive(Clone, Copy)]
#[repr(C)]
struct Stated {
    attempts: u32,
    delay_us: u32,
    atomic: bool,
}

/// Behind a `z_owned_publisher_t` handle: the session's engine and the publisher's write filter,
/// whose row keeps everything else of it, as zenoh-pico's publisher is its filter's row: its key
/// and the declaration it names it by, its QoS, its reliability and its destination, its encoding
/// and that encoding's schema, its links and what its statement states beside them.
pub(crate) struct PublisherState {
    /// The session's engine, the registry's, held counted so that the publisher's filter is let go
    /// of on it after the session handle has been let go of.
    pub(crate) engine: crate::session::EngineHold,
    /// The publisher's write filter, by which every write of it and its undeclaration reach its
    /// row.
    filter: wz_capi_port::FilterId,
    /// The row's loan words ([`RowLoan`]), the row's facts beside them
    /// ([`FilterFacts::beside_loan`]).
    loan: NonNull<[usize; KEY_LOAN_WORDS]>,
    /// The background matching listener this publisher declared, if any.
    ///
    /// Behind a `Mutex` rather than reached through a `&mut`, because the C side
    /// declares a listener through a `const z_loaned_publisher_t*`: upstream's
    /// signature takes a shared borrow, so the mutation has to be interior. It
    /// also makes the attach thread-safe without any argument about which thread
    /// a C program declares from.
    matching: wz_host_sync::Mutex<Option<crate::matching::MatchingHold>>,
    /// What the session copies a large put into its provider by, kept from the declaration
    /// because a put on the publisher is made without the session handle; `None` for a session
    /// opened without a provider.
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    promotion: Option<crate::shm::Promotion>,
}

impl Drop for PublisherState {
    fn drop(&mut self) {
        // The row holds the publisher's key's declaration and its question to the faces and lets
        // both go with it: the last holder of each retracts it on every face, and nothing goes on
        // the wire while another publisher on the same key still holds it.
        self.engine.undeclare_write_filter(self.filter);
    }
}

impl PublisherState {
    /// The publisher's loan and facts, where its filter's row keeps them; `None` once its session
    /// is closed, which undeclares the row.
    fn row(&self) -> Option<(&RowLoan, &FilterFacts)> {
        if self.engine.is_closed() {
            return None;
        }
        // SAFETY: the words are the row's, which stands while the publisher does on an open
        // session: only its drop undeclares the filter. The loan was written in them as the
        // publisher was declared, before its handle was answered.
        Some(unsafe {
            (
                &*self.loan.cast::<RowLoan>().as_ptr(),
                FilterFacts::beside_loan(self.loan),
            )
        })
    }

    /// The options every write of kind `kind` starts from, read off the publisher's row (`facts`):
    /// its QoS, its reliability and its destination, the encoding a put is declared with and its
    /// schema where the row keeps one, and what its declaration stated.
    fn options(&self, facts: &FilterFacts, kind: SampleKind) -> PublishOptions<'_> {
        let opts = facts.options(kind, &|| {
            // SAFETY: the row keeps the schema while the filter stands, which it does while the
            // publisher does, whose borrow the options hold.
            self.engine
                .filter_schema(self.filter)
                .map(|view| unsafe { view.bytes() })
        });
        #[cfg(feature = "switch-doors")]
        if facts.word().load(Ordering::Relaxed) & STATED != 0 {
            return self.stated(opts);
        }
        opts
    }

    /// `opts` with what the publisher's declaration stated laid on them: the links its row keeps,
    /// and the retry and the all-or-none form its row's bytes keep.
    // Out of line: only a publisher whose declaration stated something reads it.
    #[cfg(feature = "switch-doors")]
    #[inline(never)]
    fn stated<'a>(&self, opts: PublishOptions<'a>) -> PublishOptions<'a> {
        let opts = opts.with_links(
            self.engine
                .write_filter_link_set(self.filter)
                .unwrap_or(LinkRestriction::Any),
        );
        let Some(room) = self.engine.filter_room(self.filter) else {
            return opts;
        };
        // SAFETY: the bytes are the row's, kept for this publisher as it was declared, a `Stated`
        // written there then, and read with no alignment, as they were written.
        let stated = unsafe { room.cast::<Stated>().as_ptr().read_unaligned() };
        let opts = match AdmissionRetry::new(stated.attempts, stated.delay_us) {
            Ok(retry) => opts.with_admission_retry(retry),
            Err(_) => opts,
        };
        if stated.atomic {
            opts.with_atomic_tx()
        } else {
            opts
        }
    }

    /// The code a write that states a time of its own (`states_time`) is refused with where the
    /// session's `entity-timestamp-opt-in` is on: zenoh-c declares no publisher to stamp, so none
    /// of this ABI's is one ([`wz_capi_port::StatementNotHonoured::StampedPut`]). The time the
    /// session gives a write that states none is not asked about, nor are the advanced publisher's.
    #[inline(always)]
    fn admits_time(&self, states_time: bool, unsent: SendWithoutLink) -> Result<(), ZResult> {
        self.engine
            .admit_stamped_put(|| states_time)
            .map_err(|refused| publish_refusal(refused.into(), unsent))
    }

    /// Publish `payload` with `opts` through the publisher's filter, which names the key as its
    /// row keeps it and holds none of its writes back, stamped off the session's clock where `opts`
    /// carry no time, as a put of the session is (`crate::bytes::publish_outbound`).
    fn publish(
        &self,
        payload: &[u8],
        opts: &PublishOptions<'_>,
    ) -> Result<usize, wz_capi_port::FanoutError> {
        use wz_capi_port::{FilteredPut, FilteredWrite};
        let opts = &*crate::session::own_publication(&self.engine, opts);
        match self
            .engine
            .publish_filtered(self.filter, payload, FilteredWrite::Options(opts))
        {
            FilteredPut::Sent(sent) => sent,
            // A lifted filter holds nothing back: one that answers so went with its session.
            FilteredPut::Suppressed | FilteredPut::NotPlain => Ok(0),
        }
    }

    /// Whether a put of the publisher that brings nothing of its own carries nothing beyond what
    /// its row's facts (`facts`) keep, so its session sends it as the row keeps it
    /// ([`Self::put_bare`]): its declaration stated nothing past its options, and its session
    /// stamps nothing it publishes, which only options of the put's own carry.
    fn rides_bare(&self, facts: &FilterFacts) -> bool {
        #[cfg(feature = "switch-doors")]
        if facts.word().load(Ordering::Relaxed) & STATED != 0 {
            return false;
        }
        #[cfg(not(feature = "switch-doors"))]
        let _ = facts;
        !crate::session::stamps_publications(&self.engine)
    }

    /// Whether the publisher's filter's row keeps a plain way, which a put that brings nothing of
    /// its own goes where it is plain on its session: what its declaration decided.
    /// Read off the options every write of it starts from, as its row's facts keep them, which
    /// are the declaration's.
    // The tests that call it are those of a lone peer and those of the simulated world.
    #[cfg(all(
        test,
        feature = "peer",
        any(
            feature = "listen-in-background",
            all(
                feature = "app-transport",
                feature = "config-drive",
                feature = "session-step"
            )
        )
    ))]
    pub(crate) fn keeps_plain(&self) -> bool {
        self.row().is_some_and(|(_, facts)| {
            goes_plain(
                &self.options(facts, SampleKind::Put),
                facts.levels(),
                &self.engine,
            )
        })
    }

    /// Put `payload` with nothing of its own the plain way the publisher's filter's row keeps,
    /// `facts` the row's: `None`, nothing sent, where the put is not plain on this session, which
    /// its caller sends with options ([`Self::publish`]).
    pub(crate) fn put_bare(
        &self,
        payload: &[u8],
        facts: &FilterFacts,
    ) -> Option<Result<usize, wz_capi_port::FanoutError>> {
        use wz_capi_port::{FilteredPut, FilteredWrite};
        match self.engine.publish_filtered(
            self.filter,
            payload,
            FilteredWrite::Bare(facts, wz_session_core::publish_options::WriteOwn::NONE),
        ) {
            FilteredPut::Sent(sent) => Some(sent),
            // A lifted filter holds nothing back: one that answers so went with its session.
            FilteredPut::Suppressed => Some(Ok(0)),
            FilteredPut::NotPlain => None,
        }
    }

    /// Record a background matching listener, retiring any previous one.
    ///
    /// Replacing rather than appending is upstream's shape: a second background
    /// declaration on one publisher supersedes the first, and the old
    /// `MatchingHold`'s `Drop` is what undeclares it. The old value is released
    /// OUTSIDE the mutex — a retraction can re-enter the session.
    pub(crate) fn attach_matching(&self, hold: crate::matching::MatchingHold) {
        let previous = self.matching.lock().replace(hold);
        drop(previous);
    }
}

/// The publish options a C publisher uses when it passes NO options — the
/// values `z_publisher_options_default` writes, resolved.
///
/// R311y554 — `Locality::Any`, the value `z_publisher_options_default` writes.
/// It was `Locality::Remote` until the drive-task hand-off landed; see
/// [`crate::put::put_options`] for why that pin was a soundness workaround
/// rather than the fidelity choice its doc comment claimed, and what replaced
/// it. The one-local-delivery-per-session fan split lives in the session's
/// engine, so the per-face replica count is no longer this function's problem.
pub(crate) fn publisher_put_options() -> PublishOptions<'static> {
    PublishOptions::put()
        .with_locality(Locality::Any)
        .with_priority(DEFAULT_PRIORITY)
        .with_congestion_control(DEFAULT_CONGESTION)
        .with_express(false)
}

/// Fold a `z_publisher_options_t` into the wz publish bundle, or `Z_EINVAL` for a value of an
/// enum field the enum does not name. The levels and the locality are declared once here and
/// inherited by every `z_publisher_put` on the handle, which is upstream's shape:
/// `z_publisher_put_options_t` carries none of them.
///
/// The QoS sub-fields are set through the three TYPED setters rather than a
/// hand-assembled `QosLevel`, so the packed byte's layout stays in its one
/// place (`QosLevel::from_parts`) — the same reason `with_priority` exists on
/// the Rust API.
///
/// # Safety
/// `options` must be null or a valid publisher-options struct whose `encoding`
/// field is null or a valid moved encoding.
pub(crate) unsafe fn resolve_publisher_options(
    options: *mut z_publisher_options_t,
) -> Result<PublishOptions<'static>, ZResult> {
    let base = publisher_put_options();
    if options.is_null() {
        return Ok(base);
    }
    // SAFETY: the caller's contract.
    let opts = unsafe { &mut *options };
    // The moved encoding is taken whatever the levels read, so a refused declaration consumes it
    // as a declared one does.
    // SAFETY: the caller's contract for the pointee.
    let encoding = unsafe { crate::encoding::take_stated_encoding(&mut opts.encoding) };
    let resolved = crate::put::stated_qos(
        base,
        opts.priority,
        opts.congestion_control,
        opts.is_express,
        opts.allowed_destination,
    )?;
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    let resolved = resolved.with_reliability(reliability_of(opts.reliability)?);
    Ok(match encoding {
        Some(hint) => resolved.with_encoding(hint),
        None => resolved,
    })
}

/// The owned halves of a `z_publisher_put_options_t`, TAKEN.
///
/// A plain value rather than a `PublishOptions` fold because the take has to
/// happen unconditionally — upstream documents every owned options field as
/// "consumed upon function return", so an early `Z_ENULL` still has to
/// invalidate the caller's values — while the base it overrides is only
/// reachable once the publisher handle is known live.
#[derive(Default)]
struct PutOverrides {
    encoding: Option<wz_session_core::sample::EncodingHint>,
    attachment: Option<Payload>,
    /// R311y563 — the per-put source identity. Owned like the attachment, and
    /// for the same reason: upstream types it `z_moved_source_info_t*`.
    source_info: Option<wz_session_core::sample::SourceInfo>,
    /// R2947 — the per-put timestamp. READ rather than taken: upstream types
    /// it `const z_timestamp_t*`, a value the caller keeps.
    timestamp: Option<wz_session_core::sample::TimestampHint>,
}

impl PutOverrides {
    /// Whether the put brought nothing of its own: no encoding, attachment, source or
    /// timestamp over the publisher's declare-time options.
    fn is_empty(&self) -> bool {
        self.encoding.is_none()
            && self.attachment.is_none()
            && self.source_info.is_none()
            && self.timestamp.is_none()
    }

    /// Take the owned fields out of a `z_publisher_put_options_t`.
    ///
    /// # Safety
    /// `options` must be null or a valid publisher-put-options struct whose
    /// `encoding` / `attachment` fields are null or valid moved values.
    unsafe fn take(options: *mut z_publisher_put_options_t) -> Self {
        if options.is_null() {
            return Self::default();
        }
        // SAFETY: the caller's contract.
        let opts = unsafe { &mut *options };
        // Bound before the literal so the field init stays arm-independent —
        // upstream gates the FIELD, so on the no-unstable arm there is nothing
        // to take and `crate::source_info` is not compiled.
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        // SAFETY: as above. TAKEN, for the same reason the attachment is: a
        // `z_moved_*` field transfers ownership on return, so a second put
        // through the same options struct must not see it again.
        let taken_source_info =
            unsafe { crate::source_info::borrowed_source_info(opts.source_info) };
        #[cfg(feature = "zenoh-c-no-unstable-api")]
        let taken_source_info: Option<wz_session_core::sample::SourceInfo> = None;
        Self {
            // SAFETY: as above. TAKEN — an encoding may be heap-owned since
            // R311y564 (`z_encoding_from_str`), so a read would leak the
            // caller's label and leave their owned value non-null.
            encoding: unsafe { crate::encoding::take_stated_encoding(&mut opts.encoding) },
            // SAFETY: as above. TAKEN — `take_payload` reclaims the box and
            // gravestones the caller's slot, so a program that puts twice with
            // one options struct does not double-free.
            attachment: unsafe { take_payload(opts.attachment) },
            source_info: taken_source_info,
            // SAFETY: as above — BORROWED, null or a live `z_timestamp_t`.
            timestamp: unsafe { crate::timestamp::timestamp_hint(opts.timestamp) },
        }
    }

    /// Apply over a publisher's declare-time bundle.
    ///
    /// Per-put encoding OVERRIDES the publisher's default (upstream's
    /// `PutBuilder::encoding` wins over `PublisherBuilder::encoding`); an
    /// absent one leaves the publisher's in place. The attachment is per-put
    /// only — `z_publisher_options_t` carries no attachment field, and is borrowed from these
    /// overrides for as long as the publish runs.
    fn apply<'a>(&'a self, base: PublishOptions<'a>) -> PublishOptions<'a> {
        let with_encoding = match &self.encoding {
            Some(hint) => base.with_encoding_lent(hint),
            None => base,
        };
        let with_attachment = match self.attachment.as_deref() {
            Some(blob) => with_encoding.with_attachment(blob),
            None => with_encoding,
        };
        let with_source_info = match &self.source_info {
            Some(info) => with_attachment.with_source_info(info.clone()),
            None => with_attachment,
        };
        match &self.timestamp {
            Some(hint) => with_source_info.with_timestamp(hint.clone()),
            None => with_source_info,
        }
    }
}

impl PublisherState {
    /// What the publisher's matching is asked of: the engine of its session, the subscribers of
    /// its key, counted where it sends, as its filter's row keeps them; `None` once its session is
    /// closed.
    pub(crate) fn match_subject(&self) -> Option<crate::matching::MatchSubject<'_>> {
        let (loan, facts) = self.row()?;
        Some(crate::matching::MatchSubject {
            engine: self.engine.clone(),
            plane: wz_capi_port::FilterPlane::Subscribers,
            key: loan.text()?,
            locality: facts.levels().destination,
            #[cfg(feature = "os-host")]
            filter: Some(self.filter),
        })
    }
}

/// Read the handle behind a loaned publisher.
///
/// # Safety
/// `this_` must be null, or a valid loaned publisher whose handle slot holds a
/// live `PublisherState` pointer.
pub(crate) unsafe fn publisher_handle<'a>(
    this_: *const z_loaned_publisher_t,
) -> Option<&'a PublisherState> {
    if this_.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*this_).handle };
    if handle.is_null() {
        return None;
    }
    // SAFETY: as above — a live `Box<PublisherState>` this crate leaked.
    Some(unsafe { &*(handle as *const PublisherState) })
}

/// Fill in the default publisher options (zenoh-c `z_publisher_options_default`).
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_options_default(this_: *mut z_publisher_options_t) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), PUBLISHER_DEFAULTS) };
}

/// The levels [`z_publisher_options_default`] writes, a null encoding and no express beside
/// them. Congestion is DROP, and it is 1 here (the constant's own note): a 0 spelled BLOCK to
/// every C program that read the field back.
pub(crate) const PUBLISHER_SET: &[Preset] = &[
    preset!(
        z_publisher_options_t,
        congestion_control: z_congestion_control_t = Z_CONGESTION_CONTROL_DROP
    ),
    preset!(z_publisher_options_t, priority: z_priority_t = Z_PRIORITY_DATA),
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    preset!(z_publisher_options_t, reliability: z_reliability_t = Z_RELIABILITY_RELIABLE),
    preset!(z_publisher_options_t, allowed_destination: zc_locality_t = ZC_LOCALITY_ANY),
];

/// The defaults [`z_publisher_options_default`] writes ([`PUBLISHER_SET`]).
const PUBLISHER_DEFAULTS: Defaults = defaults!(z_publisher_options_t, PUBLISHER_SET);

/// Fill in the default publisher-put options (zenoh-c
/// `z_publisher_put_options_default`).
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_put_options_default(this_: *mut z_publisher_put_options_t) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), PUBLISHER_PUT_DEFAULTS) };
}

/// The defaults [`z_publisher_put_options_default`] writes: every field null.
const PUBLISHER_PUT_DEFAULTS: Defaults = defaults!(z_publisher_put_options_t);

/// Declare a publisher (zenoh-c `z_declare_publisher`).
///
/// R311y545 — `options` is READ. Encoding, congestion control, priority and
/// express are folded into the publish bundle every put on this publisher
/// starts from, which is what upstream's `_declare_publisher_inner` does with
/// the same four. R311y554 makes it FIVE: `allowed_destination` is honoured
/// too, declared once here and inherited by every `z_publisher_put`.
/// R2947 makes it SIX: `reliability` is folded too. This comment used to say
/// upstream does not put it on the wire, quoting half of upstream's note; the
/// other half says it IS "a marker on the wire" (see `reliability_of`).
///
/// # Safety
/// `session` must be a valid loaned session; `publisher` must be valid and
/// writable; `key_expr` must be a valid loaned keyexpr; `options` must be null
/// or a valid publisher-options struct.
#[no_mangle]
pub unsafe extern "C" fn z_declare_publisher(
    session: *const z_loaned_session_t,
    publisher: *mut z_owned_publisher_t,
    key_expr: *const z_loaned_keyexpr_t,
    options: *mut z_publisher_options_t,
) -> ZResult {
    // SAFETY: the caller's contract, delegated; a publisher that states nothing beyond its options.
    unsafe {
        declare_publisher_stated(
            session,
            publisher,
            key_expr,
            options,
            Ok(PublishOptions::default()),
        )
    }
}

/// Whether a put of a publisher that brings nothing of its own may go the plain way, its writes
/// starting from `base` and riding with `levels` on `engine`'s session: where the options are plain,
/// as no put of upstream's publisher is held back (`zenoh/src/api/builders/publisher.rs` @
/// `self.publisher.session.resolve_put(`): never one of a publisher to its own session alone, as
/// the plain way writes to the faces, nor one of a session whose clock stamps each of its
/// publications, which no plain put is.
fn goes_plain(
    base: &PublishOptions<'_>,
    levels: QosLevels,
    engine: &crate::session::EngineHold,
) -> bool {
    base.plain_put_params().is_some()
        && levels.destination.allows_remote()
        && !crate::session::stamps_publications(engine)
}

/// The body of [`z_declare_publisher`], for a publisher that may state more than the options do.
/// `statement` is what the declaration stated or the code its refusal answers; a refused
/// declaration leaves the publisher in its gravestone state and declares nothing. Every put and
/// delete on the publisher starts from what it stated.
///
/// # Safety
/// As [`z_declare_publisher`].
pub(crate) unsafe fn declare_publisher_stated(
    session: *const z_loaned_session_t,
    publisher: *mut z_owned_publisher_t,
    key_expr: *const z_loaned_keyexpr_t,
    options: *mut z_publisher_options_t,
    statement: Result<PublishOptions<'static>, ZResult>,
) -> ZResult {
    guarded(|| {
        // What the options state, resolved before anything else is read: it takes the moved
        // encoding, which every refusal below lets go of.
        // SAFETY: the caller's contract for `options`.
        let stated = unsafe { resolve_publisher_options(options) };
        if publisher.is_null() {
            return Z_ENULL;
        }
        // The gravestone contract, written before any fallible work.
        unsafe { *publisher = z_owned_publisher_t::null_value() };
        let statement = match statement {
            Ok(statement) => statement,
            Err(refusal) => return refusal,
        };

        // SAFETY: the caller's contract for both handles.
        let (Some(held), Some(ke)) = (unsafe { session_handle(session) }, unsafe {
            keyexpr_str(key_expr)
        }) else {
            return Z_ENULL;
        };
        // Every publisher is declared through the session's engine, which it holds counted so
        // that its filter is let go of after the session handle has been.
        let engine = held.engine();
        // A closed session declares no publisher, whatever its destination, as zenoh's refuses
        // one (`zenoh/src/api/session.rs` @ `fn declare_publisher_inner`).
        if engine.is_closed() {
            return Z_EGENERIC;
        }
        // No door of a build without the switch doors states anything, and its rows keep no bytes
        // for what a statement states.
        #[cfg(not(feature = "switch-doors"))]
        if statement.statement().is_some() {
            return Z_EGENERIC;
        }
        // What the declaration stated is part of the options every write starts from, and a
        // statement of links, a retry or all-or-none is what makes `plain_put_params` answer
        // `None`, so no put on this publisher takes the plain way past it. The QoS the
        // configuration gives the key is the publisher's, over what the declaration states, as
        // upstream's declaration takes it.
        let stated = match stated {
            Ok(stated) => stated,
            Err(refusal) => return refusal,
        };
        let base = stated_on(held.publication_options(ke, stated), &statement);
        let levels = QosLevels::of_options(&base);
        let encoding = base.encoding.as_ref().map(PublishEncoding::view);
        let Some(word) = FilterFacts::word_of(levels, encoding.map(|encoding| encoding.packed_id))
        else {
            return Z_EINVAL;
        };
        let Some(links) = EntityLinks::stated(statement.links) else {
            return Z_EGENERIC;
        };
        let plain = goes_plain(&base, levels, &engine);
        // The place the publisher's state stands on is taken first, so a heap with no room for it
        // refuses while nothing is declared.
        let Ok(place) = heap_box(std::mem::MaybeUninit::<PublisherState>::uninit) else {
            return Z_EGENERIC;
        };
        #[cfg(feature = "switch-doors")]
        let word = if statement.statement().is_none() {
            word
        } else {
            word | STATED
        };
        let word = if held.unsent().refuses_unlinked() {
            word | TELLS_UNSENT
        } else {
            word
        };
        // A publisher declared over a key the caller declared on this session names it by that
        // declaration, of which its row takes a hold. One declared over any other key declares
        // the key itself, as zenoh-pico does for every publisher: the peer then reads each put as
        // an id, and does not match the key's text against its tables once per message, which
        // the reader measured at about a third of what it spends on a literal put. The row holds
        // the declaration for the publisher's life.
        // SAFETY: the caller's contract for `key_expr`, already read above by `keyexpr_str`.
        let caller_declared = unsafe { crate::keyexpr::held_declaration(key_expr, &engine) };
        // A publisher asks every face for the subscribers of its key, once for the future and for
        // what stands now, and holds the question for its life, as upstream's declaration asks
        // (`zenoh/src/api/session.rs` @ `fn declare_publisher_inner`): a peer or router tells a
        // client the declarations it holds an Interest in, and without the question the
        // publisher's matching status never sees a subscriber, whether or not a matching listener
        // is declared. One that writes to its own session alone asks nobody.
        let asks = if levels.destination.allows_remote() {
            Asking::Always
        } else {
            Asking::Never
        };
        let mut filter = FilterAsk::new(Plane::Subscribers, word, asks);
        filter.schema = encoding.and_then(|encoding| encoding.schema);
        filter.plain = plain;
        let declared = engine.declare_row(
            ke,
            KeyStated {
                cut: OwnPrefix::Whole,
                held: caller_declared,
                retracts: false,
                announced: false,
                gated: true,
                needs_link: false,
                owner: core::ptr::null(),
            },
            links,
            RowAsk::WriteFilter(&mut filter),
        );
        let (row, loan) = match declared {
            Ok(declared) => declared,
            // A set of links this session does not honour, as a put that states one is answered.
            #[cfg(feature = "switch-doors")]
            Err(DeclareRefusal::Key(Refusal::NotHonoured(_)))
            | Err(DeclareRefusal::Entity(Refusal::NotHonoured(_))) => return Z_EUNAVAILABLE,
            // The session has no entity id left, no room for the row, or is closed: a publisher
            // that cannot ask could never be told it matches.
            Err(_) => return Z_EGENERIC,
        };
        let filter = row.row_id();
        // zenoh's publisher is held back by no filter: each write goes to every link, while the
        // filter still asks its Interest and answers the matching status.
        let lifted = engine.lift_write_filter(filter);
        #[cfg(feature = "switch-doors")]
        let lifted = lifted && keep_stated(&engine, filter, &statement).is_some();
        if !lifted {
            engine.undeclare_write_filter(filter);
            return Z_EGENERIC;
        }
        // SAFETY: the words are the row's, which stands until the publisher lets its filter go,
        // and no one reads them before the publisher's handle is answered; the engine lent the key
        // in them as it made the row, its text lying in the row, a `str` there while the row
        // stands, which the publisher's loan is written over once both are read.
        unsafe {
            let text = KeyLoan::lent_text(loan);
            let own = KeyLoan::lent_with(loan).map(|own| own.id());
            loan.cast::<RowLoan>().as_ptr().write(RowLoan {
                key: z_loaned_keyexpr_t::alias(text),
                own,
            });
        }
        let state = PublisherState {
            engine,
            filter,
            loan,
            matching: wz_host_sync::Mutex::new(None),
            #[cfg(all(
                feature = "zenoh-c-shared-memory",
                not(feature = "zenoh-c-no-unstable-api")
            ))]
            promotion: crate::shm::Promotion::of(held),
        };
        let boxed = Box::write(place, state);
        unsafe { *publisher = z_owned_publisher_t::from_handle(Box::into_raw(boxed) as Handle) };
        Z_OK
    })
}

/// Keep in filter `filter`'s row what `statement` states beside its links, where it states a
/// retry or the all-or-none form, in bytes the row keeps for this ABI; `None` where the session has
/// no room for them.
#[cfg(feature = "switch-doors")]
fn keep_stated(
    engine: &crate::session::EngineHold,
    filter: wz_capi_port::FilterId,
    statement: &PublishOptions<'_>,
) -> Option<()> {
    if statement.admission_retry.is_none() && !statement.atomic_tx {
        return Some(());
    }
    let room = engine
        .keep_filter_room(filter, std::mem::size_of::<Stated>())
        .ok()?;
    let stated = Stated {
        attempts: statement
            .admission_retry
            .map_or(0, |retry| retry.attempts.get()),
        delay_us: statement.admission_retry.map_or(0, |retry| retry.delay_us),
        atomic: statement.atomic_tx,
    };
    // SAFETY: the bytes are the row's, as many as asked, written by no one else, and written with
    // no alignment.
    unsafe { room.cast::<Stated>().as_ptr().write_unaligned(stated) };
    Some(())
}

/// Publish on a declared publisher's keyexpr (zenoh-c `z_publisher_put`).
///
/// The payload is CONSUMED on every path, as upstream specifies ("the payload and
/// all owned options fields are consumed upon function return") — so an error
/// return still invalidates the caller's value rather than leaving them a
/// double-free.
///
/// # Safety
/// `this_` must be null or a valid loaned publisher; `payload` must be a valid
/// moved bytes; `options` must be null or a valid publisher-put-options struct.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_put(
    this_: *const z_loaned_publisher_t,
    payload: *mut z_moved_bytes_t,
    options: *mut z_publisher_put_options_t,
) -> ZResult {
    // SAFETY: the caller's contract.
    guarded(|| unsafe { put_answering(this_, payload, options, publish_refusal) })
}

/// [`z_publisher_put`], a put the engine refused answered as `refused` says, handed the refusal and
/// what the session answers a write its link failed: the caller that puts the pieces of one message
/// goes on past one that a peer took and another missed.
///
/// # Safety
/// As [`z_publisher_put`]'s, inside a panic guard.
#[inline(always)]
pub(crate) unsafe fn put_answering(
    this_: *const z_loaned_publisher_t,
    payload: *mut z_moved_bytes_t,
    options: *mut z_publisher_put_options_t,
    refused: impl Fn(wz_capi_port::FanoutError, SendWithoutLink) -> ZResult,
) -> ZResult {
    // Taken FIRST and unconditionally — see the doc note. The options'
    // owned fields go the same way, and for the same reason, which is why
    // `apply_publisher_put_options` runs before the null check below.
    // SAFETY: the caller's contract.
    let payload = unsafe { crate::bytes::take_outbound(payload) };
    // SAFETY: the caller's contract for the options struct.
    let overrides = unsafe { PutOverrides::take(options) };
    // SAFETY: the caller's contract.
    let (Some(held), Some(payload)) = (unsafe { publisher_handle(this_) }, payload) else {
        return Z_ENULL;
    };
    let state = held;
    // A publisher of a closed session sends nothing: zenoh's put finds no primitives to send
    // through (`zenoh/src/api/session.rs` @ `.ok_or(SessionClosedError)?;`), which zenoh-c's
    // publisher put names (`zenoh-c/src/publisher.rs` @
    // `Err(e) if e.downcast_ref::<SessionClosedError>().is_some() => result::Z_ESESSION_CLOSED,`).
    let Some((loan, facts)) = state.row() else {
        return crate::result::Z_ESESSION_CLOSED;
    };
    let unsent = unsent_of(facts);
    if let Err(untimed) = state.admits_time(overrides.timestamp.is_some(), unsent) {
        return untimed;
    }
    // The loan names the key a shared-memory put is sent on.
    #[cfg(not(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    )))]
    let _ = loan;
    // A large plain payload the session copies into its provider, as a put made on the
    // session itself is. Asked before the plain lane, which sends bytes.
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    if let Some(handle) = state.promotion.as_ref().and_then(|promotion| {
        promotion.promote(
            wz_open_plan::session_defaults::PromotedMessage::Put,
            &payload,
        )
    }) {
        let Some(key) = loan.text() else {
            return Z_EGENERIC;
        };
        let publish = overrides.apply(state.options(facts, SampleKind::Put));
        return match crate::put::publish_promoted(
            state.engine.as_ref(),
            key,
            &crate::bytes::wire_key(loan.own),
            handle,
            &publish,
        ) {
            Ok(_) => Z_OK,
            Err(why) => refused(why, unsent),
        };
    }
    // A put that brings nothing of its own goes the plain way its filter's row keeps, and with
    // options, as any other, where it is not plain on this session.
    let bare = match &payload {
        crate::bytes::Outbound::Bytes(bytes) => {
            (overrides.is_empty() && state.rides_bare(facts)).then_some(bytes)
        }
        #[cfg(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        ))]
        crate::bytes::Outbound::Chunk(_) => None,
    };
    if let Some(sent) = bare.and_then(|bytes| state.put_bare(bytes, facts)) {
        return match sent {
            Ok(_) => Z_OK,
            Err(why) => refused(why, unsent),
        };
    }
    // What the publisher's row keeps is the base; the per-put options taken above override
    // it field by field.
    let publish = overrides.apply(state.options(facts, SampleKind::Put));
    let sent = match payload {
        crate::bytes::Outbound::Bytes(bytes) => state.publish(&bytes, &publish),
        // A payload that is a chunk of shared memory goes out as its descriptor on either key
        // (R3059), named as the row names it.
        #[cfg(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        ))]
        chunk @ crate::bytes::Outbound::Chunk(_) => match loan.text() {
            Some(key) => crate::bytes::publish_outbound(
                state.engine.as_ref(),
                key,
                &crate::bytes::wire_key(loan.own),
                chunk,
                &publish,
            ),
            None => return Z_EGENERIC,
        },
    };
    match sent {
        Ok(_) => Z_OK,
        Err(why) => refused(why, unsent),
    }
}

/// Publish a Del on a declared publisher's keyexpr (zenoh-c
/// `z_publisher_delete`).
///
/// # Safety
/// `this_` must be null or a valid loaned publisher; `options` must be null or a
/// valid publisher-delete options struct.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_delete(
    this_: *const z_loaned_publisher_t,
    options: *mut z_publisher_delete_options_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract.
        let Some(held) = (unsafe { publisher_handle(this_) }) else {
            return Z_ENULL;
        };
        // A publisher of a closed session sends nothing, as zenoh's delete finds no primitives to
        // send through (`zenoh/src/api/session.rs` @ `.ok_or(SessionClosedError)?;`), which
        // zenoh-c's publisher delete answers `Z_EGENERIC` as every refusal of it
        // (`zenoh-c/src/publisher.rs` @ `if let Err(e) = del.wait() {`).
        let Some((_, facts)) = held.row() else {
            return crate::result::Z_EGENERIC;
        };
        let unsent = unsent_of(facts);
        // R311y545 — the publisher's declare-time QoS applies to its Del as
        // well as its Put, which is upstream's shape (`z_publisher_delete`
        // resolves off the same `Publisher`). Only the kind differs; the
        // encoding is left out because a Del body has no encoding slot
        // (`_z_msg_del_t`).
        let options = {
            let base = held.options(facts, SampleKind::Del);
            // R311y568 — the per-call TIMESTAMP, which is the struct's only
            // field and is now HONOURED rather than accepted-and-ignored. It
            // reaches the same `with_timestamp` seam the session-level
            // `z_delete_options_t` uses, so a publisher Del and a session Del
            // stamp the wire identically.
            if options.is_null() {
                base
            } else {
                // SAFETY: the caller's contract — BORROWED, a concrete struct
                // the caller keeps, exactly as on the put side.
                match unsafe {
                    crate::timestamp::timestamp_hint((*options).timestamp as *const c_void)
                } {
                    Some(hint) => base.with_timestamp(hint),
                    None => base,
                }
            }
        };
        if let Err(refused) = held.admits_time(options.timestamp.is_some(), unsent) {
            return refused;
        }
        match held.publish(&[], &options) {
            Ok(_) => Z_OK,
            Err(why) => delete_code(publish_refusal(why, unsent)),
        }
    })
}

/// This publisher's GLOBAL ENTITY ID (zenoh-c `z_publisher_id`).
///
/// R311y566 — added because the `source_info` foreign adjudicator needs it:
/// `z_entity_global_id_t` is OPAQUE upstream with accessors and NO constructor,
/// so a C program cannot mint one. The only way to obtain one is to ask an
/// entity for its own, and `z_publisher_id` is the entry point a publisher-side
/// `z_source_info_new` is written against.
///
/// The zid half is the SESSION's, which is what upstream reports too — a
/// publisher is not a separate node. The eid half is wz's per-publisher id; a
/// gravestoned publisher answers the empty id rather than a stale one.
///
/// UNSTABLE-gated as upstream gates it (`#if defined(Z_FEATURE_UNSTABLE_API)`),
/// and it has to be: `z_entity_global_id_t` lives in [`crate::advanced`], which
/// is not compiled on the other arm. A helper's cfg must be the OR of every arm
/// that calls it, and this one's return TYPE fixes the arm for it.
///
/// # Safety
/// `publisher` must be null or a valid loaned publisher.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
#[no_mangle]
pub unsafe extern "C" fn z_publisher_id(
    publisher: *const z_loaned_publisher_t,
) -> crate::entity::z_entity_global_id_t {
    // R311y568 — through the shared constructor, which is where the zid/eid
    // convention is now stated once for all five entity-id accessors.
    guard_val(crate::entity::z_entity_global_id_t::empty(), || {
        // SAFETY: the caller's contract.
        match unsafe { publisher_handle(publisher) } {
            Some(state) => crate::entity::z_entity_global_id_t::for_entity_of(
                state.engine.zid(),
                publisher as *const c_void,
            ),
            None => crate::entity::z_entity_global_id_t::empty(),
        }
    })
}

/// This publisher's keyexpr (zenoh-c `z_publisher_keyexpr`): the loan its filter's row keeps,
/// aliasing the key the row keeps; null once its session is closed, which undeclares the row, as
/// zenoh-pico's answers null once its session is gone.
///
/// # Safety
/// `this_` must be null or a valid loaned publisher. The returned view borrows
/// the publisher and is valid for as long as it is and its session is open.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_keyexpr(
    this_: *const z_loaned_publisher_t,
) -> *const z_loaned_keyexpr_t {
    guard_val(std::ptr::null(), || {
        // SAFETY: the caller's contract.
        match unsafe { publisher_handle(this_) } {
            Some(held) => held.row().map_or(std::ptr::null(), |(loan, _)| {
                &loan.key as *const z_loaned_keyexpr_t
            }),
            None => std::ptr::null(),
        }
    })
}

/// Undeclare a publisher (zenoh-c `z_undeclare_publisher`).
///
/// # Safety
/// `this_` must be null or a valid moved publisher.
#[no_mangle]
pub unsafe extern "C" fn z_undeclare_publisher(this_: *mut z_moved_publisher_t) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract; a live handle is a leaked `Box<PublisherState>`.
        unsafe {
            crate::abi::retire(this_, |v| {
                drop(Box::from_raw(v.handle as *mut PublisherState))
            })
        };
        Z_OK
    })
}

/// Drop a publisher (zenoh-c `z_publisher_drop`) — what `z_drop(z_move(pub))`
/// dispatches to.
///
/// # Safety
/// `this_` must be null or a valid moved publisher.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_drop(this_: *mut z_moved_publisher_t) {
    crate::abi::owned_row!(
        drop z_owned_publisher_t,
        z_moved_publisher_t,
        z_internal_publisher_null,
        z_internal_publisher_check,
        z_publisher_drop,
    );
    // SAFETY: the caller's contract, delegated — the slot is nulled there, so a
    // double drop is a no-op.
    let _ = unsafe { z_undeclare_publisher(this_) };
}

/// Borrow a publisher (zenoh-c `z_publisher_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned publisher.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_loan(
    this_: *const z_owned_publisher_t,
) -> *const z_loaned_publisher_t {
    this_ as *const z_loaned_publisher_t
}

/// Mutably borrow a publisher (zenoh-c `z_publisher_loan_mut`).
///
/// # Safety
/// `this_` must be null or a valid owned publisher.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_loan_mut(
    this_: *mut z_owned_publisher_t,
) -> *mut z_loaned_publisher_t {
    this_ as *mut z_loaned_publisher_t
}

/// `true` iff the owned publisher holds a live handle (zenoh-c
/// `z_internal_publisher_check`).
///
/// # Safety
/// `this_` must be null or a valid owned publisher.
#[no_mangle]
pub unsafe extern "C" fn z_internal_publisher_check(this_: *const z_owned_publisher_t) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Zero an owned publisher (zenoh-c `z_internal_publisher_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned publisher.
#[no_mangle]
pub unsafe extern "C" fn z_internal_publisher_null(this_: *mut z_owned_publisher_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_publisher_t::null_value() };
    }
}

#[cfg(test)]
mod locality_tests {
    use super::*;

    /// R311y554 — the publisher declares its locality ONCE and every
    /// `z_publisher_put` inherits it, which is upstream's shape:
    /// `z_publisher_put_options_t` carries no locality field of its own, so the
    /// declaration is the only place a program can express it.
    #[test]
    fn publisher_options_carry_the_callers_allowed_destination() {
        for (c_value, expected) in [
            (ZC_LOCALITY_ANY, Locality::Any),
            (ZC_LOCALITY_SESSION_LOCAL, Locality::SessionLocal),
            (ZC_LOCALITY_REMOTE, Locality::Remote),
        ] {
            let mut o = z_publisher_options_t {
                encoding: std::ptr::null_mut(),
                congestion_control: Z_CONGESTION_CONTROL_DROP,
                priority: Z_PRIORITY_DATA,
                is_express: false,
                #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
                reliability: Z_RELIABILITY_RELIABLE,
                allowed_destination: c_value,
            };
            // SAFETY: a live local whose owned field is null.
            let resolved =
                unsafe { resolve_publisher_options(&mut o) }.expect("values the enums name");
            assert_eq!(
                resolved.allowed_destination, expected,
                "z_publisher_options_t.allowed_destination = {c_value} -> {expected:?}",
            );
        }
    }
}

/// R2947 — `z_publisher_put`'s per-put timestamp reaches the publish bundle.
#[cfg(test)]
mod put_timestamp_tests {
    use super::*;

    /// A caller-minted timestamp on `z_publisher_put_options_t` is read into
    /// the bundle (trailing zid zeros trimmed, as every timestamp reader here
    /// does); a null one leaves the bundle unstamped. Before R2947 the field was
    /// skipped, so the first assertion is the one a regression reds.
    #[test]
    fn a_publisher_put_timestamp_reaches_the_bundle() {
        let mut id = [0u8; crate::zid::Z_ID_SIZE];
        id[..3].copy_from_slice(&[0xA1, 0xB2, 0xC3]);
        let ts = crate::timestamp::z_timestamp_t {
            _time: 0x0123_4567_89AB_CDEF,
            _id: id,
        };
        let mut opts = std::mem::MaybeUninit::<z_publisher_put_options_t>::uninit();
        // SAFETY: a live, writable options slot.
        unsafe { z_publisher_put_options_default(opts.as_mut_ptr()) };
        // SAFETY: written by the default above.
        let mut opts = unsafe { opts.assume_init() };
        opts.timestamp = &ts as *const _ as *const c_void;
        // SAFETY: a live struct whose owned fields are null and whose timestamp
        // borrows `ts`, which outlives the call.
        let stamped_overrides = unsafe { PutOverrides::take(&mut opts) };
        let stamped = stamped_overrides.apply(publisher_put_options());
        let hint = stamped.timestamp.expect("the per-put timestamp is carried");
        assert_eq!(hint.time, 0x0123_4567_89AB_CDEF);
        assert_eq!(hint.zid, vec![0xA1, 0xB2, 0xC3]);

        opts.timestamp = std::ptr::null();
        // SAFETY: as above, with a null timestamp.
        let unstamped_overrides = unsafe { PutOverrides::take(&mut opts) };
        let unstamped = unstamped_overrides.apply(publisher_put_options());
        assert!(
            unstamped.timestamp.is_none(),
            "null is upstream's unstamped"
        );
    }
}

/// R2946 (open-debt item 403) — the congestion mapping in both directions,
/// per ABI arm.
#[cfg(test)]
mod congestion_tests {
    use super::*;

    /// Every value of the arm's enum maps to the variant upstream's `From`
    /// gives it, and back. The damage this catches is the one it replaced:
    /// `BLOCK_FIRST => Block` makes the round trip report `BLOCK`.
    #[test]
    fn every_c_congestion_value_round_trips_through_the_typed_enum() {
        #[allow(unused_mut)]
        let mut arm = vec![
            (Z_CONGESTION_CONTROL_BLOCK, CongestionControl::Block),
            (Z_CONGESTION_CONTROL_DROP, CongestionControl::Drop),
        ];
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        arm.push((
            Z_CONGESTION_CONTROL_BLOCK_FIRST,
            CongestionControl::BlockFirst,
        ));
        for (c, typed) in arm {
            assert_eq!(congestion_of(c), Ok(typed), "{c} -> {typed:?}");
            assert_eq!(congestion_to_c(typed), c, "{typed:?} -> {c}");
        }
    }

    /// A `BLOCK_FIRST` publisher option reaches the packed QoS byte as
    /// upstream's block-first flag (bit 5), `nodrop` clear.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    #[test]
    fn a_block_first_publisher_option_packs_the_block_first_flag() {
        let mut o = z_publisher_options_t {
            encoding: std::ptr::null_mut(),
            congestion_control: Z_CONGESTION_CONTROL_BLOCK_FIRST,
            priority: Z_PRIORITY_DATA,
            is_express: false,
            reliability: Z_RELIABILITY_RELIABLE,
            allowed_destination: ZC_LOCALITY_ANY,
        };
        // SAFETY: a live local whose owned field is null.
        let resolved = unsafe { resolve_publisher_options(&mut o) }.expect("values the enums name");
        let qos = resolved.qos.expect("a publisher bundle carries its QoS");
        assert_eq!(qos.congestion(), CongestionControl::BlockFirst);
        assert_eq!(qos.raw & 0x28, 0x20, "block-first flag set, nodrop clear");
    }

    /// R2947 — the publisher's declared reliability reaches the bundle every
    /// put on it starts from. `BEST_EFFORT` is the probe because the default is
    /// `RELIABLE`.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    #[test]
    fn a_publisher_carries_its_declared_reliability() {
        let mut o = z_publisher_options_t {
            encoding: std::ptr::null_mut(),
            congestion_control: Z_CONGESTION_CONTROL_DROP,
            priority: Z_PRIORITY_DATA,
            is_express: false,
            reliability: Z_RELIABILITY_BEST_EFFORT,
            allowed_destination: ZC_LOCALITY_ANY,
        };
        // SAFETY: a live local whose owned field is null.
        let resolved = unsafe { resolve_publisher_options(&mut o) }.expect("values the enums name");
        assert_eq!(
            resolved.reliability,
            wz_session_core::reliability::Reliability::BestEffort
        );
        assert_eq!(
            reliability_of(Z_RELIABILITY_RELIABLE),
            Ok(wz_session_core::reliability::Reliability::Reliable)
        );
        assert_eq!(reliability_of(7), Err(Z_EINVAL));
    }

    /// A congestion control, a priority, a reliability or a destination zenoh-c's enum does not
    /// name refuses the publisher's options, `Z_EINVAL`, and the moved encoding is taken all the
    /// same; the CONTROL is the enums' own values, which are read. Turned red by a field read
    /// through a conversion that takes every value.
    #[test]
    fn a_publishers_options_outside_their_enums_are_refused() {
        for unnamed in [-1, 3, 7] {
            assert_eq!(congestion_of(unnamed), Err(Z_EINVAL), "{unnamed}");
        }
        #[cfg(feature = "zenoh-c-no-unstable-api")]
        assert_eq!(congestion_of(2), Err(Z_EINVAL), "BLOCK_FIRST is not named");
        for unnamed in [-1, 0, 8, 0x7f] {
            assert_eq!(priority_of(unnamed), Err(Z_EINVAL), "{unnamed}");
        }
        for named in 1..=7 {
            assert!(priority_of(named).is_ok(), "{named}");
        }
        let options = |congestion_control, priority, allowed_destination| z_publisher_options_t {
            encoding: std::ptr::null_mut(),
            congestion_control,
            priority,
            is_express: false,
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            reliability: Z_RELIABILITY_RELIABLE,
            allowed_destination,
        };
        for (field, mut o) in [
            (
                "congestion control",
                options(7, Z_PRIORITY_DATA, ZC_LOCALITY_ANY),
            ),
            (
                "priority",
                options(Z_CONGESTION_CONTROL_DROP, 0, ZC_LOCALITY_ANY),
            ),
            (
                "destination",
                options(Z_CONGESTION_CONTROL_DROP, Z_PRIORITY_DATA, 3),
            ),
        ] {
            // SAFETY: a live local whose owned field is null.
            let refused = unsafe { resolve_publisher_options(&mut o) };
            assert_eq!(refused.err(), Some(Z_EINVAL), "{field}");
        }
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        {
            let mut o = options(Z_CONGESTION_CONTROL_DROP, Z_PRIORITY_DATA, ZC_LOCALITY_ANY);
            o.reliability = 2;
            // SAFETY: a live local whose owned field is null.
            let refused = unsafe { resolve_publisher_options(&mut o) };
            assert_eq!(refused.err(), Some(Z_EINVAL), "reliability");
        }
        let mut control = options(Z_CONGESTION_CONTROL_DROP, Z_PRIORITY_DATA, ZC_LOCALITY_ANY);
        // SAFETY: a live local whose owned field is null.
        assert!(
            unsafe { resolve_publisher_options(&mut control) }.is_ok(),
            "CONTROL"
        );
    }

    /// Without the unstable API upstream cannot name `BLOCK_FIRST`, and the
    /// zenoh under it decodes the flag alone as `Drop`.
    #[cfg(feature = "zenoh-c-no-unstable-api")]
    #[test]
    fn a_block_first_sample_reads_as_drop_without_the_unstable_api() {
        assert_eq!(
            congestion_to_c(CongestionControl::BlockFirst),
            Z_CONGESTION_CONTROL_DROP
        );
    }
}

/// `qos/publication` on this ABI: the session a configuration opens holds the rules, a put or a
/// delete is published with what they give its key, and a publisher is declared with it. Each
/// case is one the Rust API preset is held to as well
/// (`wz_open_plan::session_defaults::PUBLICATION_QOS_CASES`), on a peer and on a router.
// The tests open a peer with nothing to open, which only `listen-in-background` starts.
#[cfg(all(test, feature = "peer", feature = "listen-in-background"))]
mod publication_qos_tests {
    use std::ffi::CString;

    use super::*;
    use crate::abi::{z_moved_session_t, z_owned_session_t, z_view_keyexpr_t};
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use crate::session::quiet_peer::open_stating;
    use crate::session::{z_close, z_session_drop, z_session_loan, z_session_loan_mut};
    use wz_open_plan::session_defaults::{PublicationQosCase, PUBLICATION_QOS_CASES};

    /// A session of `mode` that listens on the loopback and scouts for nobody, configured with
    /// `rules` as its `qos/publication`.
    unsafe fn open(mode: &str, rules: &str) -> z_owned_session_t {
        open_stating(mode, &[("qos/publication", rules)])
    }

    /// `given` is `stated` with what `case` gives its key written over it, and nothing else.
    fn holds(case: &PublicationQosCase, stated: &PublishOptions, given: &PublishOptions, on: &str) {
        let label = format!("{on}: {} on {}", case.rules, case.key);
        let stated_qos = stated.qos.expect("a publication carries its QoS");
        let qos = given.qos.expect("a publication carries its QoS");
        let expected = &case.expected;
        assert_eq!(
            qos.priority(),
            expected.priority.unwrap_or(stated_qos.priority()),
            "{label}"
        );
        assert_eq!(
            qos.congestion(),
            expected
                .congestion_control
                .unwrap_or(stated_qos.congestion()),
            "{label}"
        );
        assert_eq!(
            qos.is_express(),
            expected.express.unwrap_or(stated_qos.is_express()),
            "{label}"
        );
        assert_eq!(
            given.reliability,
            expected.reliability.unwrap_or(stated.reliability),
            "{label}"
        );
        assert_eq!(
            given.allowed_destination,
            expected
                .allowed_destination
                .unwrap_or(stated.allowed_destination),
            "{label}"
        );
    }

    /// Every shared case, on a session of `mode`: the rules the open compiled, a put's options,
    /// and the options a publisher is declared with.
    fn every_case_on(mode: &str) {
        for case in PUBLICATION_QOS_CASES {
            // SAFETY: a session this test opens and closes, loaned for each call; every owned
            // out-parameter is a local.
            unsafe {
                let mut session = open(mode, case.rules);
                let loaned = z_session_loan(&session);
                let held = session_handle(loaned).expect("an open session");
                assert_eq!(
                    held.session_defaults()
                        .publication_qos
                        .defaults_for(case.key),
                    case.expected,
                    "{mode}: the rules the open compiled"
                );

                // A put, with the options a NULL `z_put_options_t` resolves to.
                let stated = publisher_put_options();
                let put = held.publication_options(case.key, stated.clone());
                holds(case, &stated, &put, &format!("{mode} put"));

                // A publisher declared with NULL options.
                let key = CString::new(case.key).unwrap();
                let mut view: z_view_keyexpr_t = std::mem::zeroed();
                assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
                let mut publisher: z_owned_publisher_t = std::mem::zeroed();
                assert_eq!(
                    z_declare_publisher(
                        loaned,
                        &mut publisher,
                        z_view_keyexpr_loan(&view),
                        std::ptr::null_mut()
                    ),
                    Z_OK
                );
                let state =
                    publisher_handle(z_publisher_loan(&publisher)).expect("a declared publisher");
                let (_, facts) = state.row().expect("a publisher of an open session");
                let declared = state.options(facts, SampleKind::Put);
                holds(case, &stated, &declared, &format!("{mode} publisher"));
                assert_eq!(
                    z_undeclare_publisher(
                        (&mut publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>()
                    ),
                    Z_OK
                );

                let _ = z_close(z_session_loan_mut(&mut session), std::ptr::null_mut());
                z_session_drop(
                    (&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>(),
                );
            }
        }
    }

    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn the_registry_gives_each_publication_what_its_key_is_configured_with() {
        every_case_on("peer");
    }

    /// The same of a router's session, which routes between its faces on the same engine.
    #[cfg(feature = "router-node")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_router_gives_each_publication_what_its_key_is_configured_with() {
        every_case_on("router");
    }
}

/// A publisher of the registry is declared through the session's engine, and what it took there
/// is let go of there.
// The tests open a peer with nothing to open, which only `listen-in-background` starts.
#[cfg(all(test, feature = "peer", feature = "listen-in-background"))]
mod engine_tests {
    use std::ffi::CString;

    use super::*;
    use crate::abi::{z_owned_session_t, z_view_keyexpr_t};
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use crate::session::quiet_peer::{close, engine_of, open, open_as};
    use crate::session::{z_close, z_session_loan, z_session_loan_mut};
    // The engine answers a hold of a key by the trait.
    #[cfg(feature = "os-host")]
    use wz_capi_port::KeyHolds;

    const KEY: &str = "wz/publisher/engine";

    /// Declare a publisher on [`KEY`] that sends to `destination`, answering the code.
    unsafe fn declare(
        session: &z_owned_session_t,
        publisher: &mut z_owned_publisher_t,
        destination: zc_locality_t,
    ) -> ZResult {
        let key = CString::new(KEY).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let mut options: z_publisher_options_t = std::mem::zeroed();
        z_publisher_options_default(&mut options);
        options.allowed_destination = destination;
        z_declare_publisher(
            z_session_loan(session),
            publisher,
            z_view_keyexpr_loan(&view),
            &mut options,
        )
    }

    /// The publisher's row holds its key's declaration on the session's own engine, which its
    /// loan names and a holder of the same key shares, and gives it back as the publisher is
    /// undeclared: the declaration is gone after. Turned red by a publisher that holds a
    /// declaration of its own beside its row, or a row that keeps the declaration past its
    /// publisher.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_publishers_row_holds_its_keys_declaration_on_its_engine() {
        // SAFETY: a session and a publisher this test declares, loaned for each call.
        unsafe {
            let session = open();
            let held = session_handle(z_session_loan(&session)).expect("an open session");
            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(declare(&session, &mut publisher, ZC_LOCALITY_ANY), Z_OK);
            let state =
                publisher_handle(z_publisher_loan(&publisher)).expect("a declared publisher");
            assert!(
                std::ptr::eq::<crate::session::Engine>(&*state.engine, &*held.engine()),
                "the publisher holds the session's engine"
            );
            let (loan, _) = state.row().expect("a publisher of an open session");
            assert_eq!(
                loan.text(),
                Some(KEY),
                "the loan aliases the key the row keeps"
            );
            let own = loan
                .own
                .expect("an undeclared key is declared by its publisher's row");
            let engine = state.engine.clone();
            let hold = engine
                .acquire_keyexpr(KEY)
                .expect("an open session holds the key");
            assert_eq!(
                hold.mapping_id(),
                own,
                "a holder of the key shares the row's"
            );
            let row = hold.row().expect("a hold of an open session names its row");
            hold.release(&*engine);
            assert_eq!(
                engine
                    .declared_prefix(row, KEY)
                    .map(|(declared, _)| declared),
                Some(own),
                "the holder's going leaves the row's hold"
            );
            assert_eq!(
                z_undeclare_publisher(
                    (&mut publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>()
                ),
                Z_OK
            );
            assert_eq!(
                engine.declared_prefix(row, KEY),
                None,
                "the row's hold was the last, and it went with the publisher"
            );
            close(session);
        }
    }

    /// The encoding a publisher is declared with lies in its filter's row, its schema with it: a
    /// put is sent with both, a delete with neither, and the row keeps no plain way for a
    /// publisher whose puts carry an encoding. CONTROL: one declared with none sends none. Turned
    /// red by a row that keeps the packed id where `FilterFacts::encoding` does not read it, or
    /// the schema not kept or not read back.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_publishers_encoding_lies_in_its_row_with_its_schema() {
        use crate::abi::z_owned_encoding_t;
        // SAFETY: a session, an encoding and publishers this test declares, loaned for each call;
        // the encoding is moved into the declaration that consumes it.
        unsafe {
            let session = open();
            let key = CString::new(KEY).unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let mut encoding: z_owned_encoding_t = std::mem::zeroed();
            assert_eq!(
                crate::encoding::z_encoding_from_str(&mut encoding, c"text/plain;utf8".as_ptr()),
                Z_OK
            );
            let mut options: z_publisher_options_t = std::mem::zeroed();
            z_publisher_options_default(&mut options);
            options.encoding =
                (&mut encoding as *mut z_owned_encoding_t).cast::<z_moved_encoding_t>();
            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(
                z_declare_publisher(
                    z_session_loan(&session),
                    &mut publisher,
                    z_view_keyexpr_loan(&view),
                    &mut options,
                ),
                Z_OK
            );
            let state =
                publisher_handle(z_publisher_loan(&publisher)).expect("a declared publisher");
            let (_, facts) = state.row().expect("a publisher of an open session");
            let put = state.options(facts, SampleKind::Put);
            let sent = put
                .encoding
                .as_ref()
                .map(PublishEncoding::view)
                .expect("a put carries the declared encoding");
            assert_eq!(sent.packed_id & 1, 1, "the packed id says it has a schema");
            assert_eq!(sent.schema, Some(&b"utf8"[..]));
            assert!(
                state.options(facts, SampleKind::Del).encoding.is_none(),
                "a delete carries none"
            );
            assert!(!state.keeps_plain(), "an encoded put keeps no plain way");
            assert_eq!(
                z_undeclare_publisher(
                    (&mut publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>()
                ),
                Z_OK
            );

            let mut bare: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(declare(&session, &mut bare, ZC_LOCALITY_ANY), Z_OK);
            let state = publisher_handle(z_publisher_loan(&bare)).expect("a declared publisher");
            let (_, facts) = state.row().expect("a publisher of an open session");
            assert!(
                state.options(facts, SampleKind::Put).encoding.is_none(),
                "CONTROL: a publisher declared with no encoding sends none"
            );
            assert_eq!(
                z_undeclare_publisher(
                    (&mut bare as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>()
                ),
                Z_OK
            );
            close(session);
        }
    }

    /// What a publisher's statement states beside its links lies in the bytes its row keeps for
    /// this ABI, and every write reads it back: a retry and the all-or-none form. CONTROL: a
    /// publisher that states nothing reads neither. Turned red by a statement kept nowhere, or
    /// read back as another.
    #[cfg(feature = "switch-doors")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_publishers_statement_lies_in_its_row() {
        let retry = AdmissionRetry::new(3, 20).expect("a further pass");
        // SAFETY: a session and publishers this test declares, loaned for each call.
        unsafe {
            let session = open();
            let key = CString::new(KEY).unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            for (statement, label) in [
                (
                    PublishOptions::default()
                        .with_admission_retry(retry)
                        .with_atomic_tx(),
                    "stated",
                ),
                (PublishOptions::default(), "CONTROL: nothing stated"),
            ] {
                let mut publisher: z_owned_publisher_t = std::mem::zeroed();
                assert_eq!(
                    declare_publisher_stated(
                        z_session_loan(&session),
                        &mut publisher,
                        z_view_keyexpr_loan(&view),
                        std::ptr::null_mut(),
                        Ok(statement.clone()),
                    ),
                    Z_OK,
                    "{label}"
                );
                let state =
                    publisher_handle(z_publisher_loan(&publisher)).expect("a declared publisher");
                let (_, facts) = state.row().expect("a publisher of an open session");
                let put = state.options(facts, SampleKind::Put);
                assert_eq!(put.admission_retry, statement.admission_retry, "{label}");
                assert_eq!(put.atomic_tx, statement.atomic_tx, "{label}");
                assert_eq!(
                    z_undeclare_publisher(
                        (&mut publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>()
                    ),
                    Z_OK
                );
            }
            close(session);
        }
    }

    /// A closed session refuses a publisher to peers and one to itself alike, and the slot stays
    /// the gravestone.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_closed_session_declares_no_publisher() {
        for destination in [
            ZC_LOCALITY_ANY,
            ZC_LOCALITY_REMOTE,
            ZC_LOCALITY_SESSION_LOCAL,
        ] {
            // SAFETY: a session this test opens and closes, loaned for each call.
            unsafe {
                let mut session = open();
                assert_eq!(
                    z_close(z_session_loan_mut(&mut session), std::ptr::null_mut()),
                    Z_OK
                );
                let mut publisher: z_owned_publisher_t = std::mem::zeroed();
                assert_eq!(
                    declare(&session, &mut publisher, destination),
                    Z_EGENERIC,
                    "destination {destination}"
                );
                assert!(
                    !z_internal_publisher_check(&publisher),
                    "destination {destination}"
                );
                close(session);
            }
        }
    }

    /// The writes of a closed session answer as zenoh-c's, whose put and delete find no
    /// primitives there (`zenoh/src/api/session.rs` @ `.ok_or(SessionClosedError)?;`): a put,
    /// the session's and a publisher's, names the closed session (`Z_ESESSION_CLOSED`), and a
    /// delete answers `Z_EGENERIC`, as zenoh-c answers every refusal of a delete. The CONTROL is
    /// the publisher's put before the close. Turned red by a closed session's write answered as
    /// sent.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_closed_sessions_writes_answer_as_zenoh_cs_do() {
        use crate::abi::{z_moved_bytes_t, z_owned_bytes_t};
        let moved =
            |bytes: &mut z_owned_bytes_t| (bytes as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>();
        // SAFETY: a session and a publisher this test opens, each loaned for each call; each
        // payload is moved into the one call that consumes it.
        unsafe {
            let payload = || {
                let mut bytes: z_owned_bytes_t = std::mem::zeroed();
                assert_eq!(
                    crate::bytes::z_bytes_copy_from_str(&mut bytes, c"v".as_ptr()),
                    Z_OK
                );
                bytes
            };
            let mut session = open();
            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(declare(&session, &mut publisher, ZC_LOCALITY_ANY), Z_OK);
            let loaned = z_publisher_loan(&publisher);
            let mut bytes = payload();
            assert_eq!(
                z_publisher_put(loaned, moved(&mut bytes), std::ptr::null_mut()),
                Z_OK,
                "CONTROL: a put of an open session"
            );
            assert_eq!(
                z_close(z_session_loan_mut(&mut session), std::ptr::null_mut()),
                Z_OK
            );
            let mut bytes = payload();
            assert_eq!(
                z_publisher_put(loaned, moved(&mut bytes), std::ptr::null_mut()),
                crate::result::Z_ESESSION_CLOSED,
                "a publisher's put"
            );
            assert_eq!(
                z_publisher_delete(loaned, std::ptr::null_mut()),
                Z_EGENERIC,
                "a publisher's delete"
            );
            let key = CString::new(KEY).unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let mut bytes = payload();
            assert_eq!(
                crate::put::z_put(
                    z_session_loan(&session),
                    z_view_keyexpr_loan(&view),
                    moved(&mut bytes),
                    std::ptr::null_mut()
                ),
                crate::result::Z_ESESSION_CLOSED,
                "the session's put"
            );
            assert_eq!(
                crate::put::z_delete(
                    z_session_loan(&session),
                    z_view_keyexpr_loan(&view),
                    std::ptr::null_mut()
                ),
                Z_EGENERIC,
                "the session's delete"
            );
            z_publisher_drop(
                (&mut publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>(),
            );
            close(session);
        }
    }

    /// A publisher's matching status counts the subscribers where it sends: a subscriber of its
    /// own session matches a publisher to both or to the session alone, and not one to the peers
    /// alone.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_publisher_is_matched_only_where_it_sends() {
        matched_only_where_it_sends("peer");
    }

    /// The same of a router's publisher.
    #[cfg(feature = "router-node")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_router_publisher_is_matched_only_where_it_sends() {
        matched_only_where_it_sends("router");
    }

    /// A publisher of a closed session is matched by nothing, wherever it sent. Turned red by a
    /// closed session's filter read as one that a subscriber matches.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_closed_sessions_publisher_is_matched_by_nothing() {
        use crate::matching::{z_matching_status_t, z_publisher_get_matching_status};
        use crate::session::{z_close, z_session_loan_mut};

        for destination in [
            ZC_LOCALITY_ANY,
            ZC_LOCALITY_SESSION_LOCAL,
            ZC_LOCALITY_REMOTE,
        ] {
            // SAFETY: a session and a publisher this test declares, loaned for each call and let
            // go of once.
            unsafe {
                let mut session = open_as("peer");
                let mut publisher: z_owned_publisher_t = std::mem::zeroed();
                assert_eq!(declare(&session, &mut publisher, destination), Z_OK);
                assert_eq!(
                    z_close(z_session_loan_mut(&mut session), std::ptr::null_mut()),
                    Z_OK
                );
                let mut status = z_matching_status_t { matching: true };
                assert_eq!(
                    z_publisher_get_matching_status(z_publisher_loan(&publisher), &mut status),
                    Z_OK
                );
                assert!(!status.matching, "destination {destination}");
                let _ = z_undeclare_publisher(
                    (&mut publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>(),
                );
                close(session);
            }
        }
    }

    fn matched_only_where_it_sends(mode: &str) {
        use crate::matching::{z_matching_status_t, z_publisher_get_matching_status};
        use wz_capi_port::{ListenerAsk, SubscriberSink, WireKey};
        use wz_session_core::link_restriction::LinkRestriction;
        use wz_session_core::sink::SampleRef;

        // SAFETY: a session, a subscription and publishers this test declares, loaned for each
        // call.
        unsafe {
            let session = open_as(mode);
            let engine = engine_of(&session);
            let row = engine
                .declare_entity_on_link_set(
                    KEY,
                    WireKey::literal(),
                    LinkRestriction::Any,
                    None,
                    ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                    ),
                )
                .expect("an open session with ids left declares")
                .id;
            for (destination, matched) in [
                (ZC_LOCALITY_ANY, true),
                (ZC_LOCALITY_SESSION_LOCAL, true),
                (ZC_LOCALITY_REMOTE, false),
            ] {
                let mut publisher: z_owned_publisher_t = std::mem::zeroed();
                assert_eq!(declare(&session, &mut publisher, destination), Z_OK);
                let mut status = z_matching_status_t { matching: !matched };
                assert_eq!(
                    z_publisher_get_matching_status(z_publisher_loan(&publisher), &mut status),
                    Z_OK
                );
                assert_eq!(
                    status.matching, matched,
                    "{mode}: destination {destination}"
                );
                assert_eq!(
                    z_undeclare_publisher(
                        (&mut publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>()
                    ),
                    Z_OK
                );
            }
            engine.undeclare_entity(row);
            close(session);
        }
    }

    /// Where a publisher's matching listener hears its own session, in the simulated world
    /// (`crate::sim_world`), which is at rest before each absence is read.
    #[cfg(all(
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod own_session_matching {
        use super::*;

        use crate::sim_world::World;

        /// A publisher's matching listener counts the subscribers where the publisher sends, as its
        /// status does: the session's own subscriber turns the listener of a publisher to both or to
        /// the session alone true while it stands and false once it goes, and the listener of a
        /// publisher to the peers alone never hears a match.
        #[test]
        fn a_publishers_listener_hears_its_own_session_only_where_it_sends() {
            listener_hears_only_where_it_sends("peer");
        }

        /// The same of a router's publisher.
        #[cfg(feature = "router-node")]
        #[test]
        fn a_router_publishers_listener_hears_its_own_session_only_where_it_sends() {
            listener_hears_only_where_it_sends("router");
        }

        fn listener_hears_only_where_it_sends(mode: &str) {
            use std::sync::Mutex;

            use crate::matching::{
                z_closure_matching_status, z_matching_status_t, z_moved_closure_matching_status_t,
                z_owned_closure_matching_status_t,
                z_publisher_declare_background_matching_listener,
            };
            use wz_capi_port::{ListenerAsk, SubscriberSink, WireKey};
            use wz_session_core::link_restriction::LinkRestriction;
            use wz_session_core::sink::SampleRef;

            unsafe extern "C" fn record(status: *const z_matching_status_t, context: *mut c_void) {
                // SAFETY: the context is the test's log, which outlives the listener.
                let log = unsafe { &*(context as *const Mutex<Vec<bool>>) };
                // SAFETY: the status is valid for the call.
                log.lock()
                    .expect("test mutex")
                    .push(unsafe { (*status).matching });
            }

            let world = World::new();
            let session = world.opened(
                &[
                    ("mode", format!("\"{mode}\"")),
                    ("listen/endpoints", format!("[\"{}\"]", World::locator(0))),
                ],
                mode,
            );
            // SAFETY: a session, publishers, their listeners and a subscription this test declares,
            // loaned for each call; each listener goes with its publisher, before its log does.
            unsafe {
                let engine = engine_of(&session);
                for (destination, heard) in [
                    (ZC_LOCALITY_ANY, true),
                    (ZC_LOCALITY_SESSION_LOCAL, true),
                    (ZC_LOCALITY_REMOTE, false),
                ] {
                    let log = Mutex::new(Vec::<bool>::new());
                    let mut publisher: z_owned_publisher_t = std::mem::zeroed();
                    assert_eq!(declare(&session, &mut publisher, destination), Z_OK);
                    let mut closure: z_owned_closure_matching_status_t = std::mem::zeroed();
                    z_closure_matching_status(
                        &mut closure,
                        Some(record),
                        None,
                        (&log as *const Mutex<Vec<bool>>)
                            .cast_mut()
                            .cast::<c_void>(),
                    );
                    assert_eq!(
                        z_publisher_declare_background_matching_listener(
                            z_publisher_loan(&publisher),
                            (&mut closure as *mut z_owned_closure_matching_status_t)
                                .cast::<z_moved_closure_matching_status_t>(),
                        ),
                        Z_OK
                    );
                    let row = engine
                        .declare_entity_on_link_set(
                            KEY,
                            WireKey::literal(),
                            LinkRestriction::Any,
                            None,
                            ListenerAsk::subscriber(
                                Locality::Any,
                                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                            ),
                        )
                        .expect("an open session with ids left declares")
                        .id;
                    let told = |matching: bool| {
                        world.turns_to_rest();
                        log.lock().expect("test mutex").last() == Some(&matching)
                    };
                    assert_eq!(
                        told(true),
                        heard,
                        "destination {destination}: the subscriber came"
                    );
                    engine.undeclare_entity(row);
                    if heard {
                        assert!(
                            told(false),
                            "destination {destination}: the subscriber went"
                        );
                    }
                    assert_eq!(
                        log.lock().expect("test mutex").contains(&true),
                        heard,
                        "destination {destination}"
                    );
                    assert_eq!(
                        z_undeclare_publisher(
                            (&mut publisher as *mut z_owned_publisher_t)
                                .cast::<z_moved_publisher_t>()
                        ),
                        Z_OK
                    );
                }
            }
            world.end([session]);
        }
    }
}
