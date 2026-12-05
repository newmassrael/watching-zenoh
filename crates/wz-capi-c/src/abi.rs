// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The zenoh-c owned / loaned / moved struct layouts, and the compile-time
//! assertions that pin them.
//!
//! ## Opaque blobs, which is what makes this tractable
//!
//! zenoh-c's owned types are `ALIGN(8)` structs wrapping a fixed-size
//! `uint8_t[N]` (`zenoh_opaque.h`) — the C side stack-allocates them and never
//! reads inside. A drop-in must therefore match the SIZE and ALIGNMENT exactly
//! and is otherwise free to lay out its own contents, which is why this file
//! stores a Rust handle in the leading pointer slot and zero-pads the rest.
//!
//! An ABI is not copyrightable expression, so reproducing the layout contract is
//! a clean-room reproduction, not a copy of zenoh-c's EPL/Apache sources.
//!
//! ## Why the numbers are ASSERTED here and MEASURED in the lane
//!
//! The sizes below are transcribed, and transcribed numbers rot: `zenoh_opaque.h`
//! is generated per zenoh-c version and per `Z_FEATURE_*` set, so a different
//! installation can legitimately disagree. The const assertions in this file
//! catch a mistake in THIS file. They cannot catch the header moving underneath —
//! only reading the installed header can, which is Layer C1bc's job (it compares
//! these numbers against `zenoh_opaque.h` and against `sizeof` as a C compiler
//! sees it, and fails loudly on drift).
//!
//! Two gates, because they answer different questions: "is this file
//! self-consistent" and "is this file still true of the ABI".
//!
//! ## The footprints are FEATURE-DEPENDENT, and WHICH BUILD IS SHIPPED IS DERIVED
//!
//! Two claims used to live in this paragraph and neither survived measurement.
//! R311y498 wrote that `z_owned_bytes_t` is 40 bytes with
//! `Z_FEATURE_UNSTABLE_API` and 32 without; R311y540 refuted that with
//! upstream's own generator — the 40 is the SHARED-MEMORY number — and put a
//! second claim in its place, that what upstream publishes is the no-unstable
//! build. R2278 refuted THAT one: the published archive is the `unstable-shm`
//! build, at 1.5.0 and at 1.10.0 alike, measured by fetching both packages and
//! reading the `zenoh_configure.h` inside each, and confirmed against the
//! `-DZENOHC_BUILD_WITH_*=ON` pair on upstream's own release workflow.
//!
//! The PATTERN is worth more than either claim. The observation was right both
//! times — two builds exist and their type sizes differ — and the attribution
//! was wrong both times. R311y540 read its arm off a `~/.local` nobody had
//! established was the package, which is the same mistake one place over.
//!
//! So the arm is not asserted here any more. `scripts/lib/zenoh_c_archive_arm.py`
//! derives it, from upstream and from the install, and adjudicates every
//! sentence in this tree that states it — this one included.
//!
//! What is true of the SIZES, measured by running UPSTREAM'S OWN opaque-type
//! generator (`build-resources/opaque-types`, which emits
//! `type: X, align: N, size: M` as compilation errors) under zenoh-c's PINNED
//! toolchain:
//!
//! - `z_owned_bytes_t` does not move with unstable at all; it moves with
//!   SHARED-MEMORY. There is no `Z_FEATURE_UNSTABLE_API`-driven 40-byte
//!   `z_owned_bytes_t` under either arm, at either pinned version.
//! - Which types move, and by how much, is NOT restated here. It is a table
//!   that rots — R2239 found this doc claiming an unstable delta of 32 for
//!   `z_owned_sample_t` when zenoh 1.10.0 makes it 56 — and it is already
//!   carried as data, in [`crate::abi_origin::WZ_CAPI_C_ABI_COMPOSITION`],
//!   where `scripts/lib/capi_c_abi_provenance.py` evaluates every row against
//!   upstream's four generated tables and derives the population of moving
//!   types from those tables rather than from the list.
//!
//! The generator is a VALIDATED oracle rather than an assumed one: the arm the
//! installed oracle actually IS reproduces its `zenoh_opaque.h` exactly, and
//! the calibration step refuses to compare anything until it does. Getting
//! there took removing two variables — the exact feature list (which turned out
//! not to matter: `zenoh/default` and the archive's list give identical tables)
//! and the TOOLCHAIN (which did, and still does: `z_owned_task_t` is 32 bytes
//! under zenoh-c 1.5.0's pinned 1.85.0 and 24 under the 1.97.1 that 1.10.0
//! pins, which is why the channel is read out of the checkout).
//!
//! So "wz is a zenoh-c drop-in" is still not a complete sentence — it has to
//! name the build — but the sentence now names the right builds. Layer C1cc
//! reads `Z_FEATURE_UNSTABLE_API` out of the INSTALLED header and selects the
//! matching cdylib arm, which means the arm the installed oracle is NOT gets
//! measured by nothing. That is why `scripts/check-capi-c-opaque-arms.sh`
//! exists: it drives upstream's generator for BOTH arms and compares each
//! against a cdylib built for it.

use std::ffi::c_void;

/// `true` when this build targets a zenoh-c compiled WITH
/// `Z_FEATURE_UNSTABLE_API`. That is the DEFAULT arm; the
/// `zenoh-c-no-unstable-api` feature selects the other.
const UNSTABLE: bool = !cfg!(feature = "zenoh-c-no-unstable-api");
/// `true` when this build targets a zenoh-c compiled WITH
/// `Z_FEATURE_SHARED_MEMORY`. OFF by default, which R2278 measured to be a
/// DIVERGENCE from what a consumer installs: the published archive (what
/// `install-zenoh-c.sh` provisions) is the `unstable-shm` build. R2286 settled
/// that the default stays put: cargo features are additive, so it has to sit at
/// the origin or an arm leaves additive reach. That archive's `unstable-shm`
/// build is reached by adding this feature, and the divergence is PRICED rather
/// than declared -- `scripts/lib/zenoh_c_archive_arm.py` reds if no lane leg
/// runs it.
const SHM: bool = cfg!(feature = "zenoh-c-shared-memory");

// The sizes that MOVE across the two-axis feature space. Every number below
// came out of upstream's own opaque-type generator under zenoh-c's pinned
// toolchain; `scripts/check-capi-c-opaque-arms.sh` re-measures them on all four
// arms, and `scripts/lib/capi_c_abi_provenance.py` re-derives each expression
// below from those same four tables — including WHICH types belong in this
// block, so a type that starts moving cannot stay a plain literal further down.
//
// The two axes are INDEPENDENT and their deltas ADD, but the deltas are
// PER-TYPE, so expressing them as one shared constant would be a coincidence
// waiting to break. The deltas are also per-VERSION: 1.5.0 -> 1.10.0 moved
// `z_owned_sample_t`'s unstable delta from 32 to 56 and gave
// `z_owned_reply_err_t` an unstable axis it did not have.
const BYTES_SIZE: usize = if SHM { 40 } else { 32 };
const PUBLISHER_SIZE: usize = if SHM { 120 } else { 112 };
pub(crate) const ENCODING_SIZE: usize = if SHM { 48 } else { 40 };
#[cfg(feature = "queryable")]
const QUERY_SIZE: usize = if SHM { 144 } else { 136 };
const BYTES_WRITER_SIZE: usize = if SHM { 64 } else { 56 };
const SERIALIZER_SIZE: usize = BYTES_WRITER_SIZE;
const SAMPLE_SIZE: usize = 184 + if SHM { 16 } else { 0 } + if UNSTABLE { 56 } else { 0 };
#[cfg(feature = "query")]
const REPLY_SIZE: usize = 184 + if SHM { 16 } else { 0 } + if UNSTABLE { 80 } else { 0 };
// The reply ERROR. DERIVED rather than a measured literal, and the derivation
// is upstream's own struct rather than a fitted delta: `ReplyError` is
// `{ ZBytes payload, Encoding encoding }` plus, since zenoh 1.10.0 and only
// under `unstable`, `Option<TimestampStack>` — so its footprint IS the two
// footprints this file already carries, plus that field.
//
// R2239 — the third term is the round's lesson, not decoration. Until 1.10.0
// the derivation was the first two terms and a COMMENT saying why, and when
// upstream added the field the comment stayed true-looking while the sum went
// wrong on both unstable arms. A composition stated in prose is not checked by
// anything, which is why this one is also a row in
// `crate::abi_origin::WZ_CAPI_C_ABI_COMPOSITION`, evaluated against upstream's
// four generated tables on every §5.27 run.
#[cfg(feature = "query")]
const REPLY_ERR_SIZE: usize =
    BYTES_SIZE + ENCODING_SIZE + if UNSTABLE { TIMESTAMP_STACK_SIZE } else { 0 };
/// `Option<TimestampStack>` — the THIRD field zenoh 1.10.0 gives `ReplyError`
/// behind `feature = "unstable"`, and the reason `REPLY_ERR_SIZE` stopped being
/// `BYTES_SIZE + ENCODING_SIZE` alone at that version.
#[cfg(feature = "query")]
const TIMESTAMP_STACK_SIZE: usize = 32;

/// A raw pointer used as an FFI handle slot. Null = "gravestone / not present",
/// which is zenoh-c's own word for a moved-from or failed-to-construct value.
pub(crate) type Handle = *mut c_void;

/// Declare one zenoh-c owned/loaned/moved family whose C footprint is `$size`
/// bytes at align 8.
///
/// The padding is expressed in `Handle`-sized units and checked against `$size`
/// by a const assertion, so a wrong pad count is a compile error rather than a
/// struct that merely looks right.
macro_rules! define_opaque {
    // `#[$doors]` gates the owned type's constructors where only some builds hold the doors that
    // make one: the cooperative build holds a family's type before its doors (T3).
    ($(#[$doors:meta])? $Owned:ident, $Loaned:ident, $Moved:ident, $size:expr) => {
        /// Owned value: our handle in slot 0, zero padding to the C size.
        #[repr(C)]
        pub struct $Owned {
            pub(crate) handle: Handle,
            pub(crate) _pad: [u8; $size - std::mem::size_of::<Handle>()],
        }

        /// Loaned view — the SAME layout, so `loan` is a pointer cast and the
        /// handle sits at offset 0 either way.
        #[repr(C)]
        pub struct $Loaned {
            pub(crate) handle: Handle,
            pub(crate) _pad: [u8; $size - std::mem::size_of::<Handle>()],
        }

        /// Moved wrapper — zenoh-c's `z_moved_X_t` is literally
        /// `struct { z_owned_X_t _this; }`.
        #[repr(C)]
        pub struct $Moved {
            pub(crate) _this: $Owned,
        }

        // The two constructors are generated for the LOANED type as well as the
        // owned one. Not symmetry for its own sake: a borrowed view minted by a
        // marshal (`z_sample_payload`, `z_sample_keyexpr`) is a loaned value that
        // has to be BUILT, and the alternative is hand-writing the same two
        // functions per type with the pad arithmetic re-derived each time — the
        // shape a const assertion catches only after someone gets it wrong.
        $(#[$doors])?
        impl $Owned {
            /// The gravestone value: a null handle and zeroed padding.
            #[inline]
            pub(crate) fn null_value() -> Self {
                Self {
                    handle: std::ptr::null_mut(),
                    _pad: [0u8; $size - std::mem::size_of::<Handle>()],
                }
            }

            /// Wrap a `Box::into_raw` pointer.
            ///
            /// `allow(dead_code)`: some families are RECEIVE-ONLY in this ABI —
            /// `z_owned_hello_t` is one, because upstream only ever hands a
            /// hello to a callback and this slice ships no hello channel to
            /// escape one into. The type still has to exist (a C program may
            /// declare and null one), and its `null_value` stays checked.
            #[inline]
            #[allow(dead_code)]
            pub(crate) fn from_handle(handle: Handle) -> Self {
                Self {
                    handle,
                    _pad: [0u8; $size - std::mem::size_of::<Handle>()],
                }
            }
        }

        impl $Loaned {
            /// The gravestone value: a null handle and zeroed padding.
            #[inline]
            #[allow(dead_code)]
            pub(crate) fn null_value() -> Self {
                Self {
                    handle: std::ptr::null_mut(),
                    _pad: [0u8; $size - std::mem::size_of::<Handle>()],
                }
            }

            /// Borrow whatever lives behind `handle` — the pointee's lifetime is
            /// the caller's obligation.
            #[inline]
            #[allow(dead_code)]
            pub(crate) fn from_handle(handle: Handle) -> Self {
                Self {
                    handle,
                    _pad: [0u8; $size - std::mem::size_of::<Handle>()],
                }
            }
        }

        const _: () = {
            assert!(std::mem::size_of::<$Owned>() == $size);
            assert!(std::mem::align_of::<$Owned>() == 8);
            assert!(std::mem::size_of::<$Loaned>() == $size);
            assert!(std::mem::align_of::<$Loaned>() == 8);
            // The moved wrapper is a newtype, so it must not add a byte.
            assert!(std::mem::size_of::<$Moved>() == $size);
        };
    };
}

/// Declare only the OWNED + MOVED half of a family, for the types whose loaned
/// form is a zero-sized TAG rather than a stack-allocatable struct.
///
// R2259 (open-debt item 593) — reachable from the rest of the crate, not only
// from this module. The link/transport event planes declare four opaque families
// of their own, and hand-writing the handle-plus-pad arithmetic per family is
// exactly the shape the const assertion inside this macro exists to make
// unnecessary. A `macro_rules!` is otherwise visible only below its definition
// in ITS OWN module, so this re-export is what lets `crate::define_opaque!`
// resolve elsewhere.
// Gated on the ONE consumer: `events` is the only module outside this one that
// expands it, and that module is absent on the no-unstable arms and on the cooperative engine,
// where an ungated re-export is an unused import and `-D warnings` is right to say so.
#[cfg(all(feature = "engine-tokio", not(feature = "zenoh-c-no-unstable-api")))]
pub(crate) use define_opaque;

/// `z_owned_sample_t` / `z_owned_query_t` / `z_owned_reply_t` are all
/// stack-allocated by the C side, so their SIZE is ABI — but the matching
/// `z_loaned_*` is only ever seen as a pointer, and this crate aims that pointer
/// straight at its own marshal (see [`z_loaned_sample_t`]). Emitting a loaned
/// blob for them too would define a type nothing constructs.
macro_rules! define_opaque_owned {
    // `#[$doors]` as `define_opaque!`'s.
    ($(#[$doors:meta])? $Owned:ident, $Moved:ident, $size:expr) => {
        /// Owned value: our handle in slot 0, zero padding to the C size.
        #[repr(C)]
        pub struct $Owned {
            pub(crate) handle: Handle,
            pub(crate) _pad: [u8; $size - std::mem::size_of::<Handle>()],
        }

        /// Moved wrapper — zenoh-c's `z_moved_X_t` is literally
        /// `struct { z_owned_X_t _this; }`.
        #[repr(C)]
        pub struct $Moved {
            pub(crate) _this: $Owned,
        }

        $(#[$doors])?
        impl $Owned {
            /// The gravestone value: a null handle and zeroed padding.
            #[inline]
            pub(crate) fn null_value() -> Self {
                Self {
                    handle: std::ptr::null_mut(),
                    _pad: [0u8; $size - std::mem::size_of::<Handle>()],
                }
            }

            /// Wrap a `Box::into_raw` pointer.
            #[inline]
            pub(crate) fn from_handle(handle: Handle) -> Self {
                Self {
                    handle,
                    _pad: [0u8; $size - std::mem::size_of::<Handle>()],
                }
            }
        }

        const _: () = {
            assert!(std::mem::size_of::<$Owned>() == $size);
            assert!(std::mem::align_of::<$Owned>() == 8);
            assert!(std::mem::size_of::<$Moved>() == $size);
        };
    };
}

define_opaque!(
    #[cfg(feature = "engine-tokio")]
    z_owned_session_t,
    z_loaned_session_t,
    z_moved_session_t,
    8
);
// `z_owned_bytes_t` moves with SHARED-MEMORY, not with unstable — 32 without,
// 40 with, on both unstable arms. The 40 the two-arm split here used to
// attribute to `Z_FEATURE_UNSTABLE_API` was real; it was the SHM number. A `//`
// comment, not `///`: a doc comment on a macro INVOCATION documents nothing and
// is a hard error under `warnings = "deny"`.
define_opaque!(
    z_owned_bytes_t,
    z_loaned_bytes_t,
    z_moved_bytes_t,
    BYTES_SIZE
);
define_opaque!(
    #[cfg(feature = "engine-tokio")]
    z_owned_config_t,
    z_loaned_config_t,
    z_moved_config_t,
    2064
);
// The subscriber family — align 8, and `z_sub.c` stack-allocates the owned one,
// so this is a size the C side genuinely depends on. Unlike `z_owned_bytes_t`
// it moves with NEITHER axis (measured on all four generated tables), which is
// why the size is a literal here and carries no composition row.
define_opaque!(
    #[cfg(feature = "engine-tokio")]
    z_owned_subscriber_t,
    z_loaned_subscriber_t,
    z_moved_subscriber_t,
    56
);
// The liveliness token family — 16 bytes at align 8 (`zenoh_opaque.h:345-347`),
// and `z_liveliness.c` stack-allocates the owned one.
#[cfg(feature = "liveliness")]
define_opaque!(
    z_owned_liveliness_token_t,
    z_loaned_liveliness_token_t,
    z_moved_liveliness_token_t,
    16
);
// The encoding family — 40 bytes at align 8 (`zenoh_opaque.h:232-234`).
// `z_pub.c` stack-allocates the owned one to hold a clone of a constant.
define_opaque!(
    z_owned_encoding_t,
    z_loaned_encoding_t,
    z_moved_encoding_t,
    ENCODING_SIZE
);
// The publisher family — align 8, size in `PUBLISHER_SIZE` above. `z_pub.c` /
// `z_pong.c` / `z_pub_thr.c` all stack-allocate the owned one, so this is the
// largest size the C side depends on outside the config.
define_opaque!(
    #[cfg(feature = "engine-tokio")]
    z_owned_publisher_t,
    z_loaned_publisher_t,
    z_moved_publisher_t,
    PUBLISHER_SIZE
);

// --- the planes R311y539 adds -----------------------------------------------
//
// Sizes MEASURED against this installation's `zenoh_opaque.h` by a C compiler
// (the layout gate re-measures every one of them on every run). The
// `Z_FEATURE_UNSTABLE_API` arm is NOT split for any of these: only one oracle
// build exists on this machine, so a second arm would be a TRANSCRIBED number
// with nothing to check it — the failure mode this file's own header warns
// about. See the crate's residual list.

// The owned sample — a type that moves on BOTH axes; see `SAMPLE_SIZE`. Its
// handle points at a heap `SampleMarshal`, which is the SAME type the borrowed
// `z_loaned_sample_t` aims at, so every existing sample accessor serves the
// owned form with no second path. `z_pull.c` / `z_storage.c` stack-allocate it,
// so the size is a size the C side genuinely depends on.
define_opaque_owned!(
    #[cfg(feature = "engine-tokio")]
    z_owned_sample_t,
    z_moved_sample_t,
    SAMPLE_SIZE
);
// The queryable family; `z_queryable.c` stack-allocates the owned one.
#[cfg(feature = "queryable")]
define_opaque!(
    z_owned_queryable_t,
    z_loaned_queryable_t,
    z_moved_queryable_t,
    56
);
// The querier family; `z_querier.c` stack-allocates the owned one.
#[cfg(feature = "query")]
define_opaque!(z_owned_querier_t, z_loaned_querier_t, z_moved_querier_t, 88);
// The owned query; `z_queryable_with_channels.c` stack-allocates it to receive
// an ESCAPED query off its fifo.
#[cfg(feature = "queryable")]
define_opaque_owned!(z_owned_query_t, z_moved_query_t, QUERY_SIZE);
// The owned reply — the sample's moving partner; see `REPLY_SIZE`. Every
// channel-based get stack-allocates it.
#[cfg(feature = "query")]
define_opaque_owned!(z_owned_reply_t, z_moved_reply_t, REPLY_SIZE);
// The reply ERROR — see `REPLY_ERR_SIZE` for why its size is a derivation from
// upstream's field composition rather than a literal per arm.
//
// R311y568 — until this round the family was BORROW-ONLY, justified by
// `z_reply_err` handing back a pointer into the reply's own marshal so that
// "there is no owned form to construct". The justification was about what the
// corpus EXERCISES, and the census asks the other question: `z_owned_reply_err_t`
// is a type a C program can declare, and its eleven functions were eleven link
// errors. It was the single largest blocker on the zenoh-c arm.
//
// OWNED-only, like `z_owned_reply_t` next door: upstream declares a
// `z_loaned_reply_err_t` of the same footprint too, but every producer of one in
// this crate aims it at a `ReplyMarshal`, so the loaned form stays the
// zero-sized TAG defined below.
#[cfg(feature = "query")]
define_opaque_owned!(z_owned_reply_err_t, z_moved_reply_err_t, REPLY_ERR_SIZE);
// The TASK — the one type whose size the TOOLCHAIN moves rather than a feature.
// It is `Option<JoinHandle<()>>`, so its footprint is std's: 32 bytes under the
// 1.85.0 that zenoh-c 1.5.0 pinned, 24 under the 1.97.1 that 1.10.0 pins. That
// is why `check-capi-c-opaque-arms.sh` reads the channel out of the checkout
// instead of hardcoding one, and why moving the zenoh-c pin moved this number
// without any zenoh type changing.
// OWNED-only: upstream declares no loaned form for a task.
define_opaque_owned!(z_owned_task_t, z_moved_task_t, 24);
// The hello family — 48 bytes; `z_scout.c` never stack-allocates one (the
// callback receives a pointer), but the owned form is what a hello channel
// would hand back and the size is measured either way.
#[cfg(feature = "scout")]
define_opaque!(z_owned_hello_t, z_loaned_hello_t, z_moved_hello_t, 48);
// The string-array family — 24 bytes; `z_scout.c` stack-allocates the owned one
// for `z_hello_locators`.
define_opaque!(
    z_owned_string_array_t,
    z_loaned_string_array_t,
    z_moved_string_array_t,
    24
);
// The bytes WRITER — 56 bytes; `z_bytes.c` stack-allocates the owned one.
define_opaque!(
    z_owned_bytes_writer_t,
    z_loaned_bytes_writer_t,
    z_moved_bytes_writer_t,
    BYTES_WRITER_SIZE
);
// The SERIALIZER — 56 bytes, and the same handle representation as the writer.
// That is an ABI fact rather than a convenience: upstream's serializer wraps a
// writer at offset 0, so a program is free to hand one to the other's
// functions.
define_opaque!(
    ze_owned_serializer_t,
    ze_loaned_serializer_t,
    ze_moved_serializer_t,
    SERIALIZER_SIZE
);
// The three CHANNEL handlers — 8 bytes each, a bare handle with no padding.
#[cfg(feature = "query")]
define_opaque!(
    z_owned_fifo_handler_reply_t,
    z_loaned_fifo_handler_reply_t,
    z_moved_fifo_handler_reply_t,
    8
);
#[cfg(feature = "queryable")]
define_opaque!(
    z_owned_fifo_handler_query_t,
    z_loaned_fifo_handler_query_t,
    z_moved_fifo_handler_query_t,
    8
);
define_opaque!(
    #[cfg(feature = "engine-tokio")]
    z_owned_ring_handler_sample_t,
    z_loaned_ring_handler_sample_t,
    z_moved_ring_handler_sample_t,
    8
);
// R311y565 — the other THREE of the six. Upstream ships fifo AND ring for each
// of sample / query / reply; this crate had one of each shape and the remaining
// three were symbols a C program could name and not link. All 8 bytes, measured
// by a C probe against the installed header like their siblings.
define_opaque!(
    #[cfg(feature = "engine-tokio")]
    z_owned_fifo_handler_sample_t,
    z_loaned_fifo_handler_sample_t,
    z_moved_fifo_handler_sample_t,
    8
);
#[cfg(feature = "queryable")]
define_opaque!(
    z_owned_ring_handler_query_t,
    z_loaned_ring_handler_query_t,
    z_moved_ring_handler_query_t,
    8
);
#[cfg(feature = "query")]
define_opaque!(
    z_owned_ring_handler_reply_t,
    z_loaned_ring_handler_reply_t,
    z_moved_ring_handler_reply_t,
    8
);
// The MUTEX family — 24 bytes at align 8; `z_ping.c` / `z_storage.c`
// stack-allocate the owned one.
define_opaque!(z_owned_mutex_t, z_loaned_mutex_t, z_moved_mutex_t, 24);

/// The CONDVAR, which is the one type here that cannot hold a pointer.
///
/// `z_owned_condvar_t` is 8 bytes at align **4** and `z_loaned_condvar_t` is
/// **4** — measured, and the loaned one is the constraint: a pointer does not
/// fit in it at all, so the handle-in-slot-0 shape every other family uses is
/// structurally unavailable. A `u32` key into a process-wide registry is what
/// remains, and `z_condvar_loan` is still a plain cast because the key sits at
/// offset 0 of both.
#[repr(C)]
pub struct z_owned_condvar_t {
    pub(crate) key: u32,
    pub(crate) _pad: u32,
}

/// The 4-byte borrowed condvar (`z_loaned_condvar_t`).
#[repr(C)]
pub struct z_loaned_condvar_t {
    pub(crate) key: u32,
}

/// Moved condvar (`z_moved_condvar_t`).
#[repr(C)]
pub struct z_moved_condvar_t {
    pub(crate) _this: z_owned_condvar_t,
}

impl z_owned_condvar_t {
    /// The gravestone: key 0, which the registry never issues.
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self { key: 0, _pad: 0 }
    }
}

const _: () = {
    assert!(std::mem::size_of::<z_owned_condvar_t>() == 8);
    assert!(std::mem::align_of::<z_owned_condvar_t>() == 4);
    assert!(std::mem::size_of::<z_loaned_condvar_t>() == 4);
    assert!(std::mem::align_of::<z_loaned_condvar_t>() == 4);
    assert!(std::mem::size_of::<z_moved_condvar_t>() == 8);
};

/// One slice representation shared by all three of zenoh-c's slice types, for
/// exactly the reason [`StringRepr`] is shared by the string ones: both loans
/// are pointer casts upstream, so an owned slice and a view slice must be
/// READABLE as the same loaned shape.
///
/// `owned` is the freeing handle — a leaked `Box<Vec<u8>>` for
/// `z_owned_slice_t`, null for a view.
#[repr(C)]
pub struct SliceRepr {
    pub(crate) ptr: *const u8,
    pub(crate) len: usize,
    pub(crate) owned: Handle,
    pub(crate) _pad: usize,
}

impl SliceRepr {
    /// The gravestone: an empty, non-owning slice.
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            ptr: std::ptr::null(),
            len: 0,
            owned: std::ptr::null_mut(),
            _pad: 0,
        }
    }
}

/// Owned slice (zenoh-c `z_owned_slice_t`) — frees its buffer on drop.
pub type z_owned_slice_t = SliceRepr;
/// Loaned slice (zenoh-c `z_loaned_slice_t`) — what both loan casts produce.
pub type z_loaned_slice_t = SliceRepr;
/// Borrowed slice view (zenoh-c `z_view_slice_t`) — never frees.
pub type z_view_slice_t = SliceRepr;

/// Moved slice (zenoh-c `z_moved_slice_t`).
#[repr(C)]
pub struct z_moved_slice_t {
    pub(crate) _this: z_owned_slice_t,
}

const _: () = {
    assert!(std::mem::size_of::<SliceRepr>() == 32);
    assert!(std::mem::align_of::<SliceRepr>() == 8);
    assert!(std::mem::size_of::<z_moved_slice_t>() == 32);
};

/// The borrowed query a queryable callback receives.
///
/// A zero-sized TAG, for the same reason [`z_loaned_sample_t`] is: the C side
/// never stack-allocates one — it receives a `z_loaned_query_t*` and hands it
/// back to the accessors — so the pointer aims straight at wz's own
/// `QueryMarshal`. The 136-byte `z_owned_query_t`
/// above is the type that IS stack-allocated, and it carries a handle to the
/// same marshal.
#[cfg(feature = "queryable")]
#[repr(C)]
pub struct z_loaned_query_t {
    _opaque: [u8; 0],
}

/// The borrowed reply a get callback receives — the same tag shape, for the
/// same reason.
#[cfg(feature = "query")]
#[repr(C)]
pub struct z_loaned_reply_t {
    _opaque: [u8; 0],
}

/// The borrowed reply ERROR `z_reply_err` hands back.
#[cfg(feature = "query")]
#[repr(C)]
pub struct z_loaned_reply_err_t {
    _opaque: [u8; 0],
}

/// The C callback a QUERY closure carries (`zenoh_commons.h:551`).
#[cfg(feature = "queryable")]
pub type z_closure_query_callback_t =
    Option<unsafe extern "C" fn(query: *mut z_loaned_query_t, context: *mut c_void)>;

/// Owned query closure (zenoh-c `z_owned_closure_query_t`) — TRANSPARENT
/// upstream, so it matches field for field.
#[cfg(feature = "queryable")]
#[repr(C)]
pub struct z_owned_closure_query_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_query_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Moved query closure (zenoh-c `z_moved_closure_query_t`).
#[cfg(feature = "queryable")]
#[repr(C)]
pub struct z_moved_closure_query_t {
    pub(crate) _this: z_owned_closure_query_t,
}

#[cfg(feature = "queryable")]
impl z_owned_closure_query_t {
    /// Build one from its parts, with the channel drop already wired.
    ///
    /// The channel constructors need this: a macro that named the fields
    /// directly would have to know each family's callback type, which is the one
    /// thing that differs between them.
    #[inline]
    pub(crate) fn from_parts(context: *mut c_void, call: z_closure_query_callback_t) -> Self {
        Self {
            context,
            call,
            drop: Some(crate::handlers::channel_drop),
        }
    }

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

/// The C callback a REPLY closure carries (`zenoh_commons.h:567`).
#[cfg(feature = "query")]
pub type z_closure_reply_callback_t =
    Option<unsafe extern "C" fn(reply: *mut z_loaned_reply_t, context: *mut c_void)>;

/// Owned reply closure (zenoh-c `z_owned_closure_reply_t`), transparent.
#[cfg(feature = "query")]
#[repr(C)]
pub struct z_owned_closure_reply_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_reply_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Moved reply closure (zenoh-c `z_moved_closure_reply_t`).
#[cfg(feature = "query")]
#[repr(C)]
pub struct z_moved_closure_reply_t {
    pub(crate) _this: z_owned_closure_reply_t,
}

#[cfg(feature = "query")]
impl z_owned_closure_reply_t {
    /// Build one from its parts, with the channel drop already wired.
    ///
    /// The channel constructors need this: a macro that named the fields
    /// directly would have to know each family's callback type, which is the one
    /// thing that differs between them.
    #[inline]
    pub(crate) fn from_parts(context: *mut c_void, call: z_closure_reply_callback_t) -> Self {
        Self {
            context,
            call,
            drop: Some(crate::handlers::channel_drop),
        }
    }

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

/// The C callback a HELLO closure carries (`zenoh_commons.h:499`).
#[cfg(feature = "scout")]
pub type z_closure_hello_callback_t =
    Option<unsafe extern "C" fn(hello: *mut z_loaned_hello_t, context: *mut c_void)>;

/// Owned hello closure (zenoh-c `z_owned_closure_hello_t`), transparent.
#[cfg(feature = "scout")]
#[repr(C)]
pub struct z_owned_closure_hello_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_hello_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Moved hello closure (zenoh-c `z_moved_closure_hello_t`).
#[cfg(feature = "scout")]
#[repr(C)]
pub struct z_moved_closure_hello_t {
    pub(crate) _this: z_owned_closure_hello_t,
}

#[cfg(feature = "scout")]
impl z_owned_closure_hello_t {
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

#[cfg(feature = "queryable")]
const _: () = {
    assert!(std::mem::size_of::<z_owned_closure_query_t>() == 24);
    assert!(std::mem::align_of::<z_owned_closure_query_t>() == 8);
};
#[cfg(feature = "query")]
const _: () = assert!(std::mem::size_of::<z_owned_closure_reply_t>() == 24);
#[cfg(feature = "scout")]
const _: () = assert!(std::mem::size_of::<z_owned_closure_hello_t>() == 24);

/// The borrowed sample a subscriber callback receives.
///
/// A zero-sized TAG rather than a `define_opaque!` family, and the difference is
/// load-bearing: the C side never stack-allocates a `z_loaned_sample_t` — it only
/// ever receives a `z_loaned_sample_t*` from the callback and hands it back to the
/// accessors. So wz points that pointer straight at its own
/// `SampleMarshal` and the accessors cast back,
/// which keeps the marshal's fields directly reachable instead of hidden behind a
/// handle slot the C side would then be free to mis-size.
///
/// [`z_owned_sample_t`] (genuinely stack-allocated by `z_pull.c` and
/// `z_storage.c`) is defined above and stores a handle to a HEAP marshal of the
/// same type — so a loan is `handle as *const z_loaned_sample_t` and every
/// accessor below serves both forms unchanged.
#[repr(C)]
pub struct z_loaned_sample_t {
    _opaque: [u8; 0],
}

/// zenoh-c's `z_sample_kind_t` (`zenoh_commons.h:200-209`): how the sample was
/// issued. A C enum with two values, so it occupies a `c_int`-sized 4 bytes —
/// checked below rather than assumed.
pub type z_sample_kind_t = std::ffi::c_int;
/// `Z_SAMPLE_KIND_PUT` = 0.
pub const Z_SAMPLE_KIND_PUT: z_sample_kind_t = 0;
/// `Z_SAMPLE_KIND_DELETE` = 1.
pub const Z_SAMPLE_KIND_DELETE: z_sample_kind_t = 1;

const _: () = {
    assert!(std::mem::size_of::<z_sample_kind_t>() == 4);
};

/// One string representation shared by all three of zenoh-c's string types.
///
/// `z_string_loan` and `z_view_string_loan` are both plain pointer casts
/// upstream — an owned string and a view string must therefore be READABLE as
/// the same loaned shape. Giving the three types one repr is what makes those
/// casts honest here instead of two layouts that happen to agree today.
///
/// `owned` is the freeing handle: non-null for `z_owned_string_t` (a leaked
/// `Box<Vec<u8>>`), null for a view, which borrows. That is the entire
/// difference between the two.
#[repr(C)]
pub struct StringRepr {
    pub(crate) ptr: *const u8,
    pub(crate) len: usize,
    pub(crate) owned: Handle,
    pub(crate) _pad: usize,
}

impl StringRepr {
    /// The gravestone: an empty, non-owning string.
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            ptr: std::ptr::null(),
            len: 0,
            owned: std::ptr::null_mut(),
            _pad: 0,
        }
    }
}

/// Owned string (zenoh-c `z_owned_string_t`) — frees its buffer on drop.
pub type z_owned_string_t = StringRepr;
/// Loaned string (zenoh-c `z_loaned_string_t`) — what both loan casts produce.
pub type z_loaned_string_t = StringRepr;
/// Borrowed string view (zenoh-c `z_view_string_t`) — never frees.
pub type z_view_string_t = StringRepr;

/// Moved string (zenoh-c `z_moved_string_t`).
#[repr(C)]
pub struct z_moved_string_t {
    pub(crate) _this: z_owned_string_t,
}

const _: () = {
    assert!(std::mem::size_of::<StringRepr>() == 32);
    assert!(std::mem::align_of::<StringRepr>() == 8);
    assert!(std::mem::size_of::<z_moved_string_t>() == 32);
};

/// The C callback a sample closure carries (`zenoh_commons.h:583`).
///
/// Nullable, because zenoh-c's gravestone closure has a null `_call` and calling
/// one is specified as a no-op.
pub type z_closure_sample_callback_t =
    Option<unsafe extern "C" fn(sample: *const z_loaned_sample_t, context: *mut c_void)>;

/// The C drop a closure carries (`zenoh_commons.h:584`). Also nullable.
pub type z_closure_drop_callback_t = Option<unsafe extern "C" fn(context: *mut c_void)>;

/// Owned sample closure (zenoh-c `z_owned_closure_sample_t`).
///
/// TRANSPARENT, not opaque, and that is upstream's choice rather than a
/// simplification here: `zenoh_commons.h:581-585` declares the three fields
/// inline because the C side constructs the value itself through the `z_closure`
/// macro. So this must match FIELD FOR FIELD, not merely in total size.
#[repr(C)]
pub struct z_owned_closure_sample_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_sample_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Moved sample closure (zenoh-c `z_moved_closure_sample_t`).
#[repr(C)]
pub struct z_moved_closure_sample_t {
    pub(crate) _this: z_owned_closure_sample_t,
}

// The sample closure's constructors, for the channels and the doors that hand a sample to one.
#[cfg(feature = "engine-tokio")]
impl z_owned_closure_sample_t {
    /// Build one from its parts, with the channel drop already wired. See the
    /// query family's twin for why the channel macros need this.
    #[inline]
    pub(crate) fn from_parts(context: *mut c_void, call: z_closure_sample_callback_t) -> Self {
        Self {
            context,
            call,
            drop: Some(crate::handlers::channel_drop),
        }
    }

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

// R311y565 — the LOANED closure views. zenoh-c's closures are transparent and
// its `loan` is a pointer cast, so each loaned type is its owned sibling's
// footprint under a different name. Declared rather than aliased because
// upstream's header declares them as distinct types and a C program stores the
// pointer in a variable of that exact type.
/// Loaned query closure — the same footprint as the owned one.
#[cfg(feature = "queryable")]
#[repr(C)]
pub struct z_loaned_closure_query_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_query_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Loaned reply closure.
#[cfg(feature = "query")]
#[repr(C)]
pub struct z_loaned_closure_reply_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_reply_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Loaned hello closure.
#[cfg(feature = "scout")]
#[repr(C)]
pub struct z_loaned_closure_hello_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_hello_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Loaned sample closure.
#[repr(C)]
pub struct z_loaned_closure_sample_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_sample_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

#[cfg(feature = "queryable")]
const _: () = assert!(std::mem::size_of::<z_loaned_closure_query_t>() == 24);
#[cfg(feature = "query")]
const _: () = assert!(std::mem::size_of::<z_loaned_closure_reply_t>() == 24);
#[cfg(feature = "scout")]
const _: () = assert!(std::mem::size_of::<z_loaned_closure_hello_t>() == 24);
const _: () = assert!(std::mem::size_of::<z_loaned_closure_sample_t>() == 24);

const _: () = {
    assert!(std::mem::size_of::<z_owned_closure_sample_t>() == 24);
    assert!(std::mem::align_of::<z_owned_closure_sample_t>() == 8);
    assert!(std::mem::size_of::<z_moved_closure_sample_t>() == 24);
};

/// The VIEW keyexpr — a borrowed keyexpr the C side stack-allocates.
///
/// A separate family from the owned one because zenoh-c names it separately and
/// `z_put.c` uses only this shape; the owned/moved keyexpr arrives with a later
/// slice.
#[repr(C)]
pub struct z_view_keyexpr_t {
    pub(crate) handle: Handle,
    pub(crate) _pad: [u8; 32 - std::mem::size_of::<Handle>()],
}

/// The loaned keyexpr `z_view_keyexpr_loan` hands back.
#[repr(C)]
pub struct z_loaned_keyexpr_t {
    pub(crate) handle: Handle,
    pub(crate) _pad: [u8; 32 - std::mem::size_of::<Handle>()],
}

/// What a VIEW keyexpr's `handle` holds while the view ALIASES the caller's bytes, which is
/// zenoh-c's contract for the view family: the address of this static. It is never null, so
/// `handle.is_null()` still means "empty", and it is never a heap block, so the paths that
/// free an owned keyexpr's state can tell a view from one and leave it alone.
static VIEW_ALIAS_MARK: u8 = 0;

/// The value an aliasing view keeps in `handle`.
#[inline]
pub(crate) fn view_alias_mark() -> Handle {
    std::ptr::addr_of!(VIEW_ALIAS_MARK).cast_mut().cast()
}

/// Whether `handle` is the mark of an aliasing view and not a boxed keyexpr state.
#[inline]
pub(crate) fn is_view_alias_handle(handle: Handle) -> bool {
    handle == view_alias_mark()
}

/// The pointer and the length of the aliased bytes sit in the first two words after the handle.
const VIEW_WORD: usize = std::mem::size_of::<usize>();

const _: () = assert!(32 - std::mem::size_of::<Handle>() >= 2 * VIEW_WORD);

impl z_view_keyexpr_t {
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            handle: std::ptr::null_mut(),
            _pad: [0u8; 32 - std::mem::size_of::<Handle>()],
        }
    }

    /// A view that ALIASES `text`, as zenoh-c's does: the struct keeps the address and the
    /// length of the caller's bytes and allocates nothing, so there is nothing to release and a
    /// copy of the struct is as good as the original. The caller's string must outlive every
    /// use of the view (zenoh-c's contract, and the one the drop-in is written against).
    #[inline]
    pub(crate) fn alias(text: &str) -> Self {
        let mut pad = [0u8; 32 - std::mem::size_of::<Handle>()];
        pad[..VIEW_WORD].copy_from_slice(&(text.as_ptr() as usize).to_ne_bytes());
        pad[VIEW_WORD..2 * VIEW_WORD].copy_from_slice(&text.len().to_ne_bytes());
        Self {
            handle: view_alias_mark(),
            _pad: pad,
        }
    }
}

impl z_loaned_keyexpr_t {
    /// The gravestone value.
    #[cfg(feature = "engine-tokio")]
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            handle: std::ptr::null_mut(),
            _pad: [0u8; 32 - std::mem::size_of::<Handle>()],
        }
    }

    /// Borrow the `KeyexprState` behind `handle` — its lifetime is the caller's
    /// obligation. This is how a `SampleMarshal` publishes the keyexpr it owns.
    #[cfg(feature = "engine-tokio")]
    #[inline]
    pub(crate) fn from_handle(handle: Handle) -> Self {
        Self {
            handle,
            _pad: [0u8; 32 - std::mem::size_of::<Handle>()],
        }
    }

    /// The text an ALIASING view points at, or `None` when this is not one, or when the bytes
    /// the caller owns are no longer UTF-8 (they are re-read on every use, because they are the
    /// caller's to change).
    ///
    /// # Safety
    /// If this is an aliasing view, the caller's string it was made over must still be live.
    #[inline]
    pub(crate) unsafe fn alias_text<'a>(&self) -> Option<&'a str> {
        if !is_view_alias_handle(self.handle) {
            return None;
        }
        let ptr = usize::from_ne_bytes(self._pad[..VIEW_WORD].try_into().ok()?);
        let len = usize::from_ne_bytes(self._pad[VIEW_WORD..2 * VIEW_WORD].try_into().ok()?);
        if ptr == 0 {
            return None;
        }
        // SAFETY: the caller's contract — the string the view was made over is live, and it
        // had `len` bytes.
        let bytes = unsafe { std::slice::from_raw_parts(ptr as *const u8, len) };
        std::str::from_utf8(bytes).ok()
    }
}

const _: () = {
    assert!(std::mem::size_of::<z_view_keyexpr_t>() == 32);
    assert!(std::mem::align_of::<z_view_keyexpr_t>() == 8);
    assert!(std::mem::size_of::<z_loaned_keyexpr_t>() == 32);
    assert!(std::mem::align_of::<z_loaned_keyexpr_t>() == 8);
};

/// The OWNED keyexpr — 32 bytes at align 8 (`zenoh_opaque.h:220-222`).
///
/// R311y564. The view family above shipped first because `z_put.c` uses only
/// that shape; the owned one is what `z_keyexpr_from_str` / `z_keyexpr_clone` /
/// `z_declare_keyexpr` produce and what `z_keyexpr_drop` reclaims. Same
/// footprint as the view and same `KeyexprState` behind the handle, so
/// `crate::keyexpr::keyexpr_str` serves all three without a second path — the
/// distinction is OWNERSHIP, which lives in whether a drop frees.
#[repr(C)]
pub struct z_owned_keyexpr_t {
    pub(crate) handle: Handle,
    pub(crate) _pad: [u8; 32 - std::mem::size_of::<Handle>()],
}

/// Moved wrapper — zenoh-c's `z_moved_keyexpr_t` is `struct { z_owned_keyexpr_t _this; }`.
#[repr(C)]
pub struct z_moved_keyexpr_t {
    pub(crate) _this: z_owned_keyexpr_t,
}

impl z_owned_keyexpr_t {
    /// The gravestone value: a null handle and zeroed padding.
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            handle: std::ptr::null_mut(),
            _pad: [0u8; 32 - std::mem::size_of::<Handle>()],
        }
    }

    /// Wrap a `Box::into_raw` pointer.
    #[inline]
    pub(crate) fn from_handle(handle: Handle) -> Self {
        Self {
            handle,
            _pad: [0u8; 32 - std::mem::size_of::<Handle>()],
        }
    }
}

const _: () = {
    assert!(std::mem::size_of::<z_owned_keyexpr_t>() == 32);
    assert!(std::mem::align_of::<z_owned_keyexpr_t>() == 8);
    assert!(std::mem::size_of::<z_moved_keyexpr_t>() == 32);
};

/// The layout numbers this build asserts, in a form a gate can READ back out of
/// the compiled cdylib rather than re-transcribing.
///
/// ## Why an ARRAY and not a struct (changed R311y539)
///
/// Until R311y539 this was a `#[repr(C)]` struct the test declared a parallel
/// copy of. That shape has a failure mode the comment on the test itself named:
/// the cdylib writes through the caller's pointer, so a test copy NARROWER than
/// the exported struct is a stack overwrite in the test process — silent, and
/// worse than the drift it stands in for. Widening the table by twenty-odd
/// entries in one round makes that a question of when, not whether.
///
/// The array form removes the hazard structurally. The caller says how many
/// slots it has; this writes at most that many and returns the TRUE count, so a
/// width disagreement surfaces as an assertion on a returned integer instead of
/// as memory corruption. The names live in `WZ_CAPI_C_LAYOUT_NAMES` and are
/// read out of the same artifact, so the gate never re-transcribes them either.
/// ## Why the table SPLITS in two (R311y543)
///
/// `WZ_CAPI_C_LAYOUT_NAMES_BASE` is what every arm has. The `ze_advanced_*`
/// plane is `#if defined(Z_FEATURE_UNSTABLE_API)` in upstream's header, so on a
/// no-unstable build those types do not exist to compare against — putting them
/// in one flat table would make the gate assert a size against a header that
/// declares nothing of the name. The split lets the C probe append exactly the
/// same half when (and only when) the oracle's `zenoh_configure.h` defines the
/// feature, which is the condition the cdylib arm is chosen by anyway.
pub const WZ_CAPI_C_LAYOUT_NAMES_BASE: &[&str] = &[
    "z_owned_session_t",
    "z_owned_bytes_t",
    "z_view_keyexpr_t",
    "z_owned_config_t",
    "align",
    "z_owned_subscriber_t",
    "z_owned_string_t",
    "z_owned_closure_sample_t",
    "z_owned_publisher_t",
    "z_publisher_options_t",
    "z_publisher_put_options_t",
    "z_owned_encoding_t",
    "z_owned_closure_zid_t",
    "z_owned_closure_matching_status_t",
    "z_id_t",
    "z_id_t/align",
    "z_clock_t",
    "z_matching_status_t",
    // R311y539 — the query / reply / channel / sync / serialization planes.
    "z_owned_sample_t",
    "z_owned_string_array_t",
    "z_owned_bytes_writer_t",
    "ze_owned_serializer_t",
    "z_owned_ring_handler_sample_t",
    "z_owned_mutex_t",
    "z_owned_condvar_t",
    "z_owned_condvar_t/align",
    "z_loaned_condvar_t",
    "z_loaned_condvar_t/align",
    "z_owned_slice_t",
    "z_bytes_reader_t",
    "z_bytes_slice_iterator_t",
    "ze_deserializer_t",
    // R311y543 — the base subscriber options. NOT unstable-gated in upstream's
    // header (present on both installed oracles), and it is the struct
    // `ze_advanced_subscriber_options_t` embeds at offset 0.
    "z_subscriber_options_t",
    // R311y545 — the SESSION-level put / delete options. Newly DECLARED this
    // round (both entry points took `void*` before), and both are transparent
    // and stack-allocated by the C side, so they belong to this gate for the
    // same reason `z_publisher_options_t` does.
    "z_put_options_t",
    "z_delete_options_t",
    // R311y557 — `z_timestamp_t`, newly declared so the `timestamp` field on
    // the put / delete / publisher option structs has a type to point at. The
    // ALIGNMENT is pinned beside the size because upstream declares this one
    // `ALIGN(8) { uint8_t _0[24]; }` and 24 bytes at align 4 would also be 24
    // bytes — the size alone cannot tell the two apart.
    "z_timestamp_t",
    "z_timestamp_t/align",
    // R311y564 — the OWNED keyexpr, newly declared so `z_keyexpr_from_str` /
    // `z_declare_keyexpr` have a result type. Same footprint as the view, and
    // the gate measures it rather than inheriting that claim.
    "z_owned_keyexpr_t",
    // R311y565 — the other three of upstream's six channel handlers. Stack-
    // allocated by every program that uses a channel, so their size is ABI.
    "z_owned_fifo_handler_sample_t",
    // R311y568 — the seven types the DROP-IN CENSUS forced into existence. Each
    // is stack-allocated by a C program (or, for the two option structs and the
    // consolidation, written through by an `_options_default` / returned BY
    // VALUE), so every one of these sizes is ABI the C side depends on.
    "z_owned_task_t",
    "z_task_attr_t",
    "z_publisher_delete_options_t",
    // The log closure family — TRANSPARENT upstream, so the gate measures the
    // footprint the `zc_closure` macro writes through.
    "zc_owned_closure_log_t",
    // The matching-status closure's LOANED half. Its owned sibling is already
    // in this table; the loaned one is what `z_closure_matching_status_loan`
    // casts to, and the cast is only sound if the two footprints agree.
    "z_loaned_closure_matching_status_t",
];

/// The `Z_FEATURE_UNSTABLE_API`-only half of the table — the `ze_advanced_*`
/// plane `crate::advanced` declares. Empty on the no-unstable arm, where
/// upstream declares none of these types.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
pub const WZ_CAPI_C_LAYOUT_NAMES_UNSTABLE: &[&str] = &[
    "z_entity_global_id_t",
    // The ALIGNMENT is the tell for this one — 4, not 8 — so it is pinned
    // beside the size rather than left to be implied by it.
    "z_entity_global_id_t/align",
];

/// The capability halves of the table: the types a capability's module declares, present when
/// the capability is built. A build without it exports none of that module's doors, so the
/// layout table it reads back names none of its types either.
#[cfg(feature = "scout")]
pub const WZ_CAPI_C_LAYOUT_NAMES_SCOUT: &[&str] = &[
    "z_scout_options_t",
    "z_owned_hello_t",
    "z_owned_closure_hello_t",
];
/// Empty without the `scout` feature.
#[cfg(not(feature = "scout"))]
pub const WZ_CAPI_C_LAYOUT_NAMES_SCOUT: &[&str] = &[];

/// The liveliness subscriber's options.
#[cfg(feature = "liveliness")]
pub const WZ_CAPI_C_LAYOUT_NAMES_LIVELINESS: &[&str] = &[
    "z_liveliness_subscriber_options_t",
    "z_owned_liveliness_token_t",
];
/// Empty without the `liveliness` feature.
#[cfg(not(feature = "liveliness"))]
pub const WZ_CAPI_C_LAYOUT_NAMES_LIVELINESS: &[&str] = &[];

/// The snapshot get of the liveliness plane.
#[cfg(feature = "liveliness-get")]
pub const WZ_CAPI_C_LAYOUT_NAMES_LIVELINESS_GET: &[&str] = &["z_liveliness_get_options_t"];
/// Empty without the `liveliness-get` feature.
#[cfg(not(feature = "liveliness-get"))]
pub const WZ_CAPI_C_LAYOUT_NAMES_LIVELINESS_GET: &[&str] = &[];

/// The requesting end of a query: `z_get`, the querier, and the consolidation `z_get` takes —
/// returned by value into a C stack slot by the five `z_query_consolidation_*` constructors, so
/// its size is what the caller's frame reserves.
#[cfg(feature = "query")]
pub const WZ_CAPI_C_LAYOUT_NAMES_QUERY: &[&str] = &[
    "z_get_options_t",
    "z_querier_options_t",
    "z_querier_get_options_t",
    "z_query_consolidation_t",
    "z_owned_querier_t",
    "z_owned_reply_t",
    "z_owned_reply_err_t",
    "z_owned_fifo_handler_reply_t",
    "z_owned_ring_handler_reply_t",
    "z_owned_closure_reply_t",
];
/// Empty without the `query` feature.
#[cfg(not(feature = "query"))]
pub const WZ_CAPI_C_LAYOUT_NAMES_QUERY: &[&str] = &[];

/// The answering end of a query: the queryable and its replies. R311y565 — the DEL reply
/// options are transparent and stack-allocated by the C side like their Put sibling, so they
/// belong here for the same reason `z_query_reply_options_t` does.
#[cfg(feature = "queryable")]
pub const WZ_CAPI_C_LAYOUT_NAMES_QUERYABLE: &[&str] = &[
    "z_queryable_options_t",
    "z_query_reply_options_t",
    "z_query_reply_del_options_t",
    "z_query_reply_err_options_t",
    "z_owned_queryable_t",
    "z_owned_query_t",
    "z_owned_fifo_handler_query_t",
    "z_owned_ring_handler_query_t",
    "z_owned_closure_query_t",
];
/// Empty without the `queryable` feature.
#[cfg(not(feature = "queryable"))]
pub const WZ_CAPI_C_LAYOUT_NAMES_QUERYABLE: &[&str] = &[];

/// The `ze_advanced_*` plane [`crate::advanced`] declares: unstable upstream, and present when
/// the `advanced` feature is built.
#[cfg(all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api")))]
pub const WZ_CAPI_C_LAYOUT_NAMES_ADVANCED: &[&str] = &[
    "ze_miss_t",
    "ze_owned_closure_miss_t",
    "ze_owned_advanced_publisher_t",
    "ze_owned_advanced_subscriber_t",
    "ze_owned_sample_miss_listener_t",
    "ze_advanced_publisher_cache_options_t",
    "ze_advanced_publisher_sample_miss_detection_options_t",
    "ze_advanced_publisher_options_t",
    "ze_advanced_publisher_put_options_t",
    "ze_advanced_subscriber_history_options_t",
    "ze_advanced_subscriber_last_sample_miss_detection_options_t",
    "ze_advanced_subscriber_recovery_options_t",
    "ze_advanced_subscriber_options_t",
];
/// Empty without the `advanced` feature and on the no-unstable arm.
#[cfg(not(all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api"))))]
pub const WZ_CAPI_C_LAYOUT_NAMES_ADVANCED: &[&str] = &[];

/// The no-unstable arm's unstable half: empty, because upstream's header
/// declares none of those types there.
#[cfg(feature = "zenoh-c-no-unstable-api")]
pub const WZ_CAPI_C_LAYOUT_NAMES_UNSTABLE: &[&str] = &[];

/// The `Z_FEATURE_SHARED_MEMORY` **and** `Z_FEATURE_UNSTABLE_API` half — the
/// provider / buffer plane [`crate::shm`] declares. Upstream gates every one of
/// these on BOTH features together, so this is a third half rather than a
/// second axis folded into the unstable one.
#[cfg(all(
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
pub const WZ_CAPI_C_LAYOUT_NAMES_SHM: &[&str] = &[
    "z_owned_shm_t",
    "z_owned_shm_mut_t",
    "z_owned_shm_provider_t",
    // R2957 — upstream's Arc-shared provider, the same 104 bytes.
    "z_owned_shared_shm_provider_t",
    "z_alloc_alignment_t",
    "z_buf_layout_alloc_result_t",
    "z_buf_alloc_result_t",
    // R2289 (open-debt item 607) — the C-supplied backend plane. These five
    // cross the ABI BY VALUE rather than behind a handle, so a field this tree
    // added, dropped or reordered is a wild call at run time; the in-file
    // `const _` assertions can only check this crate against itself, which is
    // the half that cannot see upstream's header move.
    "zc_context_t",
    "zc_threadsafe_context_t",
    "z_chunk_descriptor_t",
    "z_allocated_chunk_t",
    "zc_shm_provider_backend_callbacks_t",
    // And the two opaque families the callbacks pass, whose SIZE is the part a
    // C caller allocates on its own stack.
    "z_owned_ptr_in_segment_t",
    "z_owned_chunk_alloc_result_t",
];

/// Empty on every arm whose header declares no SHM plane.
#[cfg(not(all(
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
)))]
pub const WZ_CAPI_C_LAYOUT_NAMES_SHM: &[&str] = &[];

/// The full name table for THIS build: base half, then unstable, then the capabilities built
/// (scout, liveliness, query, queryable, advanced), then SHM.
#[cfg(feature = "engine-tokio")]
pub fn layout_names() -> Vec<&'static str> {
    WZ_CAPI_C_LAYOUT_NAMES_BASE
        .iter()
        .chain(WZ_CAPI_C_LAYOUT_NAMES_UNSTABLE.iter())
        .chain(WZ_CAPI_C_LAYOUT_NAMES_SCOUT.iter())
        .chain(WZ_CAPI_C_LAYOUT_NAMES_LIVELINESS.iter())
        .chain(WZ_CAPI_C_LAYOUT_NAMES_LIVELINESS_GET.iter())
        .chain(WZ_CAPI_C_LAYOUT_NAMES_QUERY.iter())
        .chain(WZ_CAPI_C_LAYOUT_NAMES_QUERYABLE.iter())
        .chain(WZ_CAPI_C_LAYOUT_NAMES_ADVANCED.iter())
        .chain(WZ_CAPI_C_LAYOUT_NAMES_SHM.iter())
        .copied()
        .collect()
}

/// This build's footprint table, in [`layout_names`] order.
#[cfg(feature = "engine-tokio")]
fn layout_values() -> Vec<usize> {
    use std::mem::{align_of, size_of};
    #[allow(unused_mut)]
    let mut values: Vec<usize> = vec![
        size_of::<z_owned_session_t>(),
        size_of::<z_owned_bytes_t>(),
        size_of::<z_view_keyexpr_t>(),
        size_of::<z_owned_config_t>(),
        align_of::<z_owned_session_t>(),
        size_of::<z_owned_subscriber_t>(),
        size_of::<z_owned_string_t>(),
        size_of::<z_owned_closure_sample_t>(),
        size_of::<z_owned_publisher_t>(),
        size_of::<crate::publisher::z_publisher_options_t>(),
        size_of::<crate::publisher::z_publisher_put_options_t>(),
        size_of::<z_owned_encoding_t>(),
        size_of::<crate::zid::z_owned_closure_zid_t>(),
        size_of::<crate::matching::z_owned_closure_matching_status_t>(),
        size_of::<crate::zid::z_id_t>(),
        align_of::<crate::zid::z_id_t>(),
        size_of::<crate::platform::z_clock_t>(),
        size_of::<crate::matching::z_matching_status_t>(),
        size_of::<z_owned_sample_t>(),
        size_of::<z_owned_string_array_t>(),
        size_of::<z_owned_bytes_writer_t>(),
        size_of::<ze_owned_serializer_t>(),
        size_of::<z_owned_ring_handler_sample_t>(),
        size_of::<z_owned_mutex_t>(),
        size_of::<z_owned_condvar_t>(),
        align_of::<z_owned_condvar_t>(),
        size_of::<z_loaned_condvar_t>(),
        align_of::<z_loaned_condvar_t>(),
        size_of::<z_owned_slice_t>(),
        size_of::<crate::bytes::z_bytes_reader_t>(),
        size_of::<crate::bytes::z_bytes_slice_iterator_t>(),
        size_of::<crate::serde::ze_deserializer_t>(),
        size_of::<crate::sub::z_subscriber_options_t>(),
        size_of::<crate::put::z_put_options_t>(),
        size_of::<crate::put::z_delete_options_t>(),
        size_of::<crate::timestamp::z_timestamp_t>(),
        align_of::<crate::timestamp::z_timestamp_t>(),
        size_of::<z_owned_keyexpr_t>(),
        size_of::<z_owned_fifo_handler_sample_t>(),
        size_of::<z_owned_task_t>(),
        size_of::<crate::task::z_task_attr_t>(),
        size_of::<crate::publisher::z_publisher_delete_options_t>(),
        size_of::<crate::log::zc_owned_closure_log_t>(),
        size_of::<crate::matching::z_loaned_closure_matching_status_t>(),
    ];
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    values.extend_from_slice(&[
        size_of::<crate::entity::z_entity_global_id_t>(),
        align_of::<crate::entity::z_entity_global_id_t>(),
    ]);
    #[cfg(feature = "scout")]
    values.extend_from_slice(&[
        size_of::<crate::scout::z_scout_options_t>(),
        size_of::<z_owned_hello_t>(),
        size_of::<z_owned_closure_hello_t>(),
    ]);
    #[cfg(feature = "liveliness")]
    values.extend_from_slice(&[
        size_of::<crate::liveliness::z_liveliness_subscriber_options_t>(),
        size_of::<z_owned_liveliness_token_t>(),
    ]);
    #[cfg(feature = "liveliness-get")]
    values.push(size_of::<crate::liveliness::z_liveliness_get_options_t>());
    #[cfg(feature = "query")]
    values.extend_from_slice(&[
        size_of::<crate::get::z_get_options_t>(),
        size_of::<crate::querier::z_querier_options_t>(),
        size_of::<crate::querier::z_querier_get_options_t>(),
        size_of::<crate::get::z_query_consolidation_t>(),
        size_of::<z_owned_querier_t>(),
        size_of::<z_owned_reply_t>(),
        size_of::<z_owned_reply_err_t>(),
        size_of::<z_owned_fifo_handler_reply_t>(),
        size_of::<z_owned_ring_handler_reply_t>(),
        size_of::<z_owned_closure_reply_t>(),
    ]);
    #[cfg(feature = "queryable")]
    values.extend_from_slice(&[
        size_of::<crate::query::z_queryable_options_t>(),
        size_of::<crate::query::z_query_reply_options_t>(),
        size_of::<crate::query::z_query_reply_del_options_t>(),
        size_of::<crate::query::z_query_reply_err_options_t>(),
        size_of::<z_owned_queryable_t>(),
        size_of::<z_owned_query_t>(),
        size_of::<z_owned_fifo_handler_query_t>(),
        size_of::<z_owned_ring_handler_query_t>(),
        size_of::<z_owned_closure_query_t>(),
    ]);
    #[cfg(all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api")))]
    values.extend_from_slice(&[
        size_of::<crate::advanced::ze_miss_t>(),
        size_of::<crate::advanced::ze_owned_closure_miss_t>(),
        size_of::<crate::advanced::ze_owned_advanced_publisher_t>(),
        size_of::<crate::advanced::ze_owned_advanced_subscriber_t>(),
        size_of::<crate::advanced::ze_owned_sample_miss_listener_t>(),
        size_of::<crate::advanced::ze_advanced_publisher_cache_options_t>(),
        size_of::<crate::advanced::ze_advanced_publisher_sample_miss_detection_options_t>(),
        size_of::<crate::advanced::ze_advanced_publisher_options_t>(),
        size_of::<crate::advanced::ze_advanced_publisher_put_options_t>(),
        size_of::<crate::advanced::ze_advanced_subscriber_history_options_t>(),
        size_of::<crate::advanced::ze_advanced_subscriber_last_sample_miss_detection_options_t>(),
        size_of::<crate::advanced::ze_advanced_subscriber_recovery_options_t>(),
        size_of::<crate::advanced::ze_advanced_subscriber_options_t>(),
    ]);
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    values.extend_from_slice(&[
        size_of::<crate::shm::z_owned_shm_t>(),
        size_of::<crate::shm::z_owned_shm_mut_t>(),
        size_of::<crate::shm::z_owned_shm_provider_t>(),
        size_of::<crate::shm::z_owned_shared_shm_provider_t>(),
        size_of::<crate::shm::z_alloc_alignment_t>(),
        size_of::<crate::shm::z_buf_layout_alloc_result_t>(),
        size_of::<crate::shm::z_buf_alloc_result_t>(),
        size_of::<crate::shm::zc_context_t>(),
        size_of::<crate::shm::zc_threadsafe_context_t>(),
        size_of::<crate::shm::z_chunk_descriptor_t>(),
        size_of::<crate::shm::z_allocated_chunk_t>(),
        size_of::<crate::shm::zc_shm_provider_backend_callbacks_t>(),
        size_of::<crate::shm::z_owned_ptr_in_segment_t>(),
        size_of::<crate::shm::z_owned_chunk_alloc_result_t>(),
    ]);
    values
}

/// The NUL-terminated name of layout entry `index`, or NULL past the end.
///
/// R311y540. Exported so a gate written in another language reads the names out
/// of the SAME artifact it reads the values from. The alternative is a second
/// copy of `WZ_CAPI_C_LAYOUT_NAMES` in the tool, which is the drift hazard the
/// array form of `wz_capi_c_layout` was introduced to remove — putting it back
/// one language over would have undone that.
///
/// The strings are `'static` and NUL-terminated here rather than in the const
/// table, so the table itself stays readable as plain Rust.
///
/// # Safety
/// Takes no pointers; the returned pointer is `'static` and must not be freed.
#[cfg(feature = "engine-tokio")]
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_layout_name(index: usize) -> *const std::ffi::c_char {
    use std::sync::OnceLock;
    static NUL_TERMINATED: OnceLock<Vec<std::ffi::CString>> = OnceLock::new();
    let table = NUL_TERMINATED.get_or_init(|| {
        layout_names()
            .into_iter()
            // The names are ASCII literals in this file, so the only way this
            // could fail is an embedded NUL nobody can write by accident.
            .map(|name| std::ffi::CString::new(name).expect("a layout name has no interior NUL"))
            .collect()
    });
    table
        .get(index)
        .map_or(std::ptr::null(), |name| name.as_ptr())
}

/// R2301 (open-debt item 634) — THE REVISION OF THIS LIBRARY'S OWN (wz) DOOR
/// SET, as a number a consumer receives at run time.
///
/// # What it is a number ABOUT, which is narrower than the library
///
/// It moves when the set of `wz_capi_c_*` symbols changes, or when the memory
/// rule `wz_capi_c.h` states changes. It says NOTHING about the drop-in
/// `z_*` / `zc_*` / `ze_*` surface: that one is upstream zenoh-c's contract,
/// upstream's header declares it, and a number minted here could only ever be a
/// second, disagreeing opinion about it. `wz_capi_c_layout` answers the other
/// question a drop-in raises — whether the STRUCTS are the size upstream's are.
///
/// # Why a door and not only a `#define`
///
/// `wz_capi_c.h` carries `WZ_CAPI_C_ABI_REVISION` as well, and the two exist
/// for opposite moments. The macro is what a consumer compiled against; this is
/// what it is running against. Comparing them is how a consumer detects the one
/// failure a header cannot: a build linked to a library it was not compiled
/// for. Item 634 is exactly that gap — the header shipped in R2300 with no way
/// to answer "which build of the library is this".
///
/// # Safety
/// None; takes no arguments and touches no memory.
#[no_mangle]
pub extern "C" fn wz_capi_c_abi_version() -> i32 {
    WZ_CAPI_C_ABI_REVISION
}

/// The revision [`wz_capi_c_abi_version`] reports, and the value
/// `wz_capi_c.h`'s `WZ_CAPI_C_ABI_REVISION` must equal.
///
/// R2301 starts it at 1: the wz door set of `wz-capi-c` had no revision at all
/// before this round, so there is no earlier number to be compatible with. The
/// pin that keeps it honest is `scripts/lib/capi_c_abi_pin.py`, which reads
/// this number by CALLING the built library rather than by finding this
/// literal — a gate that read this line would be pinning the text an author had
/// just edited.
///
/// R2797 moves it to 2: `wz_capi_c_config_disposition` is a new door, and a
/// new door under the old revision is a library whose version cannot answer
/// the only question a new door raises.
///
/// ⚠ R2799 — AND IT STILL DOES NOT ANSWER "IS DOOR X HERE". A consumer read
/// the header's pair check as a feature probe, which it is not: `== N` refuses
/// a later library that still has the door, `>= N` survives a removal, and
/// neither observes anything. A single door is tested by RESOLVING ITS SYMBOL;
/// this number is what EXPLAINS an absence afterwards. The header block carries
/// the full argument, because the caller who needs it is reading C.
///
/// R2932 moves it to 3: the group membership doors (`crate::group`).
///
/// It moves to 4 for the config verdict as rows
/// (`crate::config_verdict_rows`), fifteen new symbols.
///
/// It moves to 5 for the sender of an end-to-end protected message
/// (`crate::e2e_sender`), eight new symbols.
///
/// It moves to 6 for the size of a message (`crate::limits`), one new symbol,
/// and for the code `z_put`, `z_delete` and the publisher's put and delete answer
/// with when a message is larger than the session sends
/// (`WZ_CAPI_C_E_VALUE_TOO_LARGE`, which was `Z_EINVAL` before).
///
/// It moves to 7 for what an open of a configuration would ask of the operating system
/// (`wz_capi_c_config_device_requires`), one new symbol.
///
/// It moves to 8 for the four instruments of the observation plane
/// (`crate::clock_source`, `crate::event_log`, `crate::supervision`, `crate::snapshot`),
/// eighteen new symbols and the code `WZ_CAPI_C_E_FULL`. Each set is a feature that is off in a
/// build made as the reference is, so a library without it exports none of its doors and the
/// number says which header the library was built against, not which doors it has.
///
/// It moves to 9 for the conformance digest of the build (`crate::conformance`,
/// `wz_capi_c_conformance_digest`, decision C15), one new symbol present in every build.
///
/// It moves to 10 for a node's lifecycle verbs from a client (`crate::lifecycle`): the key a verb
/// is asked by (`wz_capi_c_lifecycle_key`) and the answer read back (`wz_capi_c_lifecycle_read`),
/// two new symbols and the two structs they take, in a build with `lifecycle-doors` (off by
/// default since the doors cost every build about 19 KB; zenoh-c has none).
///
/// It moves to 11 for the identity a client presents over TLS, made on the computer it runs on
/// (`crate::identity`, `wz_capi_c_identity_make`), one new symbol and the struct it fills, in a
/// build with `identity-make` (off by default, as the observation plane's features are) on unix.
///
/// It moves to 12 for the statements a call makes beyond the zenoh-c options
/// (`crate::switch_doors`): seven `wz_capi_c_*_ext` doors, three `_default` functions and the three
/// statement structs, ten new symbols, and the code `WZ_CAPI_C_E_POLICY_OFF`, in a build with
/// `switch-doors` (off by default, as the features above are).
///
/// It moves to 13 for the two doors that state the links of a liveliness entity
/// (`wz_capi_c_liveliness_declare_token_ext`, `wz_capi_c_liveliness_declare_subscriber_ext`), two
/// new symbols taking the revision-12 `wz_capi_c_entity_ext_t`, in a build with `switch-doors`,
/// which now names the liveliness capability as it names query and queryable.
///
/// It moves to 14 for the sender of a declared segment profile (`crate::segment_sender`): ten new
/// symbols (seven `wz_capi_c_segment_sender_*`, `wz_capi_c_segment_put_options_default` and the two
/// internal doors) and the structs they take, in a build with `segment-sender` (off by default).
///
/// It moves to 15 with no new symbol: `wz_capi_c_config_disposition` has a fourth answer,
/// `WZ_CAPI_C_CONFIG_NOT_IN_BUILD`, and `wz_capi_c_config_honoured` lists the keys THIS
/// library honours, which leaves out the keys of a capability it was built without (the traffic
/// policy's in a build without `interceptors`, for one).
///
/// It moves to 16 with no new symbol: the rule `wz_capi_c.h` states for the clock a program
/// registers changed. `z_timestamp_new` gives a program the node clock's time (the registered
/// clock where one is), whatever the clock's standing, and the `clock-quality-stamping` policy
/// holds back only the data the node stamps; before it, `z_timestamp_new` read the system clock.
/// Under that policy an advanced publisher, every sample of which carries a time, refuses its put
/// (`Z_EGENERIC`) and its delete until the clock is reported synchronised, and sends nothing;
/// before it, the sample went out stamped with the system clock.
///
/// It moves to 17 for a subscriber whose callback runs off the receive path (`crate::offload`):
/// `wz_capi_c_declare_subscriber_offloaded`, `wz_capi_c_offload_options_default` and
/// `wz_capi_c_subscriber_offload_stats`, three new symbols and the two structs they take, in a
/// build with `rx-callback-offload` (off by default).
///
/// It moves to 18 for the door that states the links of a liveliness get
/// (`wz_capi_c_liveliness_get_ext`), one new symbol taking the revision-12 `wz_capi_c_entity_ext_t`,
/// in a build with `switch-doors` and `liveliness-get`.
///
/// It moves to 19 for a time base the program supplies (`crate::time_base`): eight new symbols
/// (`wz_capi_c_time_base_new`, `_advanced`, `_loan`, `_move`, `_drop`, `wz_capi_c_config_time_base`
/// and the two internal doors) and the structs they take, in a build with `time-base` (off by
/// default).
///
/// It moves to 20 for what a config's access control decides for a list of messages
/// (`crate::acl_verdict`, `wz_capi_c_config_acl_verdicts`), one new symbol answering refusals in
/// the revision-4 verdict rows, in a build with `config-verdict` and `interceptors` (both on by
/// default).
///
/// It moves to 21 with no new symbol: the reading a program's resource source writes
/// (`wz_capi_c_resource_reading_t`) starts with `struct_size`, which the library sets before it
/// calls the source and past which the source writes nothing, so a source built against 20 writes
/// its readings where the library reads the size and the availability bits.
pub const WZ_CAPI_C_ABI_REVISION: i32 = 21;

// The same revision, carried as an ELF note for a tool that describes this library for a device it
// cannot run on and so cannot call `wz_capi_c_abi_version` (`wz-abi-stamp`;
// `docs/target-build-contract.md` T6). The layout arm is the two switches that move the C types a
// program allocates; `unstable_api` is the inverse of the feature that removes it.
wz_abi_stamp::stamp!(
    family = "capi-c",
    revision = WZ_CAPI_C_ABI_REVISION as u32,
    layout = [
        ("unstable_api", !cfg!(feature = "zenoh-c-no-unstable-api")),
        ("shared_memory", cfg!(feature = "zenoh-c-shared-memory")),
    ],
);

/// Report this build's footprints — the drop-in's half of the layout gate.
///
/// Writes at most `cap` entries through `out` (ignored when null) and returns
/// the number this build actually has. A caller whose buffer is short gets a
/// truncated prefix and a count that says so; it never gets its frame written
/// past.
///
/// # Safety
/// `out` must be null, or valid and writable for `cap` `usize`s.
#[cfg(feature = "engine-tokio")]
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_layout(out: *mut usize, cap: usize) -> usize {
    let values = layout_values();
    if !out.is_null() {
        let n = cap.min(values.len());
        // SAFETY: the caller's contract bounds `out` at `cap`, and `n <= cap`.
        unsafe { std::ptr::copy_nonoverlapping(values.as_ptr(), out, n) };
    }
    values.len()
}

/// R2172 (open-debt item 548) — HOW MANY CONFIG KEYS WZ'S JSON5 READER HONOURS.
///
/// # ⚠ THIS IS THE EXACTLY-NAMED FINITE PART, NOT THE WHOLE ANSWER (R2797)
///
/// Walking this list to the end does NOT tell a caller which keys wz honours.
/// `HONOURED_CONFIG_KEYS` is one of five organs
/// [`wz_runtime_tokio::zenoh_config::honours_config_key`] ORs together, and the
/// honoured set it describes is INFINITE — `plugins/storage_manager/storages/
/// <any name the operator chose>/key_expr` is honoured, and no finite list
/// holds every name. A consumer classifying an upstream document with this
/// list alone gets `plugins` and nothing below it, which is the position a
/// consumer of this door reported arriving in.
///
/// [`wz_capi_c_config_disposition`] is the door that answers; this one stays
/// because a finite list is still the right shape for the flat surface and
/// because the gates that COMPARE two builds' surfaces need a set, not a
/// predicate. Ask this one what wz names; ask that one what wz does.
///
/// # ⚠ WHOSE SURFACE THIS IS, because two live in this crate and they differ
///
/// It is `HONOURED_CONFIG_KEYS` — what `ZenohNodeConfig::from_json5` applies
/// when wz reads a stock zenoh config document. It is NOT the set
/// [`crate::session::z_open`] reads off a `z_owned_config_t`: that path takes
/// three (`connect/endpoints`, `listen/endpoints`, `mode`) through this crate's
/// own JSON5 parser, and says so at its own call site. Measured this round
/// rather than assumed, because reporting one of those two under the other's
/// name would be a confident wrong answer — the shape this repository refuses
/// harder than silence.
///
/// The door is here because this is where a GATE can reach it: the primary
/// caller is a tool in another language, exactly as [`wz_capi_c_layout`]'s doc
/// states for itself, not a C program branching on the result.
///
/// # The gap this closes
///
/// `wz_dissect_readable_surfaces` set the precedent: a build reports what it can
/// READ, derived from its own dispatch, so a consumer asks the artifact instead
/// of guessing. Configuration had no counterpart, and the route that left was
/// parsing [`wz_runtime_tokio::zenoh_config`] — which fails in the direction
/// this repository keeps paying for. A parser aimed at a module that MOVED does
/// not go red; it matches nothing and reports an empty set. That is the
/// consumer-side face of "a population of zero reports green".
///
/// # Why this door is here and not beside its precedent
///
/// Measured, and it is the opposite of where item 548's own prescription
/// pointed. `wz-capi-dissect` does not depend on `wz-runtime-tokio`, and
/// `analysis_surface_parity.py`'s `NO_REACH_PATH[2]` already DECLARES that
/// neither analysis surface reads or writes configuration — *"they take capture
/// bytes and hand back documents"* — so a config symbol there would contradict a
/// live gate rather than merely widen a crate. This crate already takes
/// configuration (`z_config_*`, seventeen doors), already depends on
/// `wz-runtime-tokio`, and already carries wz-own doors of this exact shape:
/// [`wz_capi_c_layout`] beside it, whose doc gives this door's argument word for
/// word — the alternative is a second copy of the list in the tool, which is the
/// drift hazard the exported form was introduced to remove.
///
/// # The surface of THIS build
///
/// The list is what this library honours, which is `HONOURED_CONFIG_KEYS` less the keys whose
/// reader is a capability the library was built without
/// ([`wz_runtime_tokio::zenoh_config::CAPABILITY_HONOURED_KEYS`]): the traffic policy's keys in
/// a build without `interceptors`, `transport/link/tls` in one with neither a `tls/` nor a `quic/`
/// link, `gateway/south` in one without `router-node`. Two libraries built with different
/// capabilities answer different lists, and that difference is the one the door exists to
/// report. For such a key
/// [`wz_capi_c_config_disposition`] answers [`WZ_CAPI_C_CONFIG_NOT_IN_BUILD`].
///
/// # Safety
/// None; takes no arguments and touches no memory.
#[cfg(feature = "engine-tokio")]
#[no_mangle]
pub extern "C" fn wz_capi_c_config_honoured_count() -> usize {
    wz_runtime_tokio::zenoh_config::honoured_config_keys_in_build().count()
}

/// R2172 (open-debt item 548) — the NUL-terminated name of honoured config key
/// `index`, or NULL past the end.
///
/// Indexed straight into the build's part of `HONOURED_CONFIG_KEYS`
/// ([`wz_runtime_tokio::zenoh_config::honoured_config_keys_in_build`]), which
/// keeps that list as its SSOT and is what keeps this door from becoming its
/// SECOND WRITER: a door that spelled
/// its own list would answer this call happily and drift the moment a key was
/// added. `the_config_surface_door_reports_the_constant_and_not_a_second_copy`
/// is where that is held, and it compares against the constant as a VALUE rather
/// than as text — a gate outside Rust cannot make that comparison without
/// parsing the module, which is the copy this door removes.
///
/// NULL past the end so the end of the list is a fact a caller can FIND, not a
/// length it has to trust — the walk [`wz_capi_c_layout_name`] already teaches.
///
/// The strings are NUL-terminated here rather than in the constant, so the
/// constant itself stays readable as plain Rust and its other readers
/// (`wz-ap-demo`'s coverage tests, `wz_reads_a_stock_zenohd_config`) are
/// untouched by this door existing.
///
/// # Safety
/// Takes no pointers; the returned pointer is `'static` and must not be freed.
#[cfg(feature = "engine-tokio")]
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_config_honoured(index: usize) -> *const std::ffi::c_char {
    use std::sync::OnceLock;
    static NUL_TERMINATED: OnceLock<Vec<std::ffi::CString>> = OnceLock::new();
    let table = NUL_TERMINATED.get_or_init(|| {
        wz_runtime_tokio::zenoh_config::honoured_config_keys_in_build()
            // The keys are ASCII path literals, so the only way this could fail
            // is an embedded NUL nobody can write by accident.
            .map(|key| {
                std::ffi::CString::new(key).expect("a honoured config key has no interior NUL")
            })
            .collect()
    });
    table
        .get(index)
        .map_or(std::ptr::null(), |key| key.as_ptr())
}

/// The four answers [`wz_capi_c_config_disposition`] writes through `out`.
///
/// The numbers are ABI: they are what a consumer in another language compares
/// against, so adding one is a `WZ_CAPI_C_ABI_REVISION` event (the fourth,
/// [`WZ_CAPI_C_CONFIG_NOT_IN_BUILD`], moved it to 15) and renumbering them is a
/// breaking one.
#[cfg(feature = "engine-tokio")]
pub const WZ_CAPI_C_CONFIG_HONOURED: i32 = 0;
/// See [`WZ_CAPI_C_CONFIG_HONOURED`]. This build does not act on the key AND
/// SAYS SO ON PURPOSE.
#[cfg(feature = "engine-tokio")]
pub const WZ_CAPI_C_CONFIG_DECLARED_UNHONOURED: i32 = 1;
/// See [`WZ_CAPI_C_CONFIG_HONOURED`]. This build has NO STATEMENT about the
/// key — a misspelling, or surface upstream grew after this build was cut.
#[cfg(feature = "engine-tokio")]
pub const WZ_CAPI_C_CONFIG_UNKNOWN: i32 = 2;
/// See [`WZ_CAPI_C_CONFIG_HONOURED`]. wz honours the key in a library built with the capability
/// its reader belongs to, and THIS library was built without it: a configuration that states an
/// instruction there does not open, and one that states upstream's default opens and applies
/// nothing.
#[cfg(feature = "engine-tokio")]
pub const WZ_CAPI_C_CONFIG_NOT_IN_BUILD: i32 = 3;

/// R2797 — WHAT THIS BUILD SAYS ABOUT ONE CONFIG KEY, ASKED BY NAME.
///
/// # Why a predicate and not a longer list
///
/// [`wz_capi_c_config_honoured`] enumerates, and an enumeration cannot answer
/// this question — not because the list is short but because the honoured set
/// is INFINITE. `plugins/storage_manager/storages/<name>/key_expr` is honoured
/// for every `<name>` an operator writes, so a consumer walking that list to
/// NULL sees `plugins` and has to guess at everything below it. The report that
/// produced this round is that guess being refused, correctly, on the
/// consumer's side.
///
/// So this door CALLS
/// [`wz_runtime_tokio::zenoh_config::config_key_disposition`] rather than
/// spelling anything. That is the same argument
/// [`wz_capi_c_config_honoured`]'s doc makes for indexing the constant instead
/// of copying it, carried one step further: the in-tree SSOT is already a
/// predicate over five organs, and a door that mirrored one organ was always
/// going to answer for a fifth of it.
///
/// # Why more than two answers
///
/// A bool would merge "wz has looked at this key and does not read it" with
/// "nobody here has ever classified this", and those are opposite advice to the
/// operator who wrote the key: the first is a supported deployment, the second
/// is a typo. Merging them is the loss the consumer refused to take, which is
/// why handing them a bool would only have moved it back across the door.
///
/// The fourth, [`WZ_CAPI_C_CONFIG_NOT_IN_BUILD`], keeps a key this library was
/// built without the reader of apart from both: wz honours it, and a library
/// built with the capability would act on it.
///
/// # The key's spelling
///
/// `path` is a NUL-terminated key path with `/` SEPARATORS —
/// `transport/unicast/max_sessions`, not a dotted or JSON-pointer spelling.
/// Nothing is normalised on the way in, deliberately: a separator this door
/// silently accepted would make a misspelling look like a key, which is the one
/// direction [`WZ_CAPI_C_CONFIG_UNKNOWN`] exists to keep visible.
///
/// Returns `Z_ENULL` for a null argument, `Z_EPARSE` for a path that is not
/// UTF-8, and `Z_OK` otherwise. `*out` is set to
/// [`WZ_CAPI_C_CONFIG_UNKNOWN`] before anything else, so a caller that ignores
/// the return reads "no statement" rather than stack contents — the direction
/// of that mistake worth having.
///
/// # Safety
/// `path` must be null or a valid NUL-terminated string; `out` must be null or
/// valid and writable.
#[cfg(feature = "engine-tokio")]
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_config_disposition(
    path: *const std::ffi::c_char,
    out: *mut i32,
) -> crate::result::ZResult {
    use crate::result::{Z_ENULL, Z_EPARSE, Z_OK};
    use wz_runtime_tokio::zenoh_config::ConfigKeyDisposition as D;

    crate::ffi::guarded(|| {
        if out.is_null() {
            return Z_ENULL;
        }
        // SAFETY: checked non-null immediately above.
        unsafe { *out = WZ_CAPI_C_CONFIG_UNKNOWN };
        if path.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract — a NUL-terminated string.
        let Ok(path) = (unsafe { std::ffi::CStr::from_ptr(path) }).to_str() else {
            return Z_EPARSE;
        };
        let answer = match session_key_answer(path) {
            Some(answer) => answer,
            None => match wz_runtime_tokio::zenoh_config::config_key_disposition(path) {
                D::Honoured => WZ_CAPI_C_CONFIG_HONOURED,
                D::DeclaredUnhonoured => WZ_CAPI_C_CONFIG_DECLARED_UNHONOURED,
                D::Unknown => WZ_CAPI_C_CONFIG_UNKNOWN,
                D::NotInBuild => WZ_CAPI_C_CONFIG_NOT_IN_BUILD,
            },
        };
        // SAFETY: checked non-null above.
        unsafe { *out = answer };
        Z_OK
    })
}

/// What [`wz_capi_c_config_disposition`] answers for a key only a session applies
/// (`wz_runtime_tokio::zenoh_config::SESSION_HONOURED_KEYS`), which the reader's disposition
/// cannot answer for this library: whether THIS library's session acts on it is a fact of its
/// build ([`crate::session::SESSION_REACH`]). Acted on is honoured; a key this library has
/// looked at and does not act on, though its build carries shared memory, is declared
/// unhonoured; a shared-memory key in a library built without shared memory is not in the
/// build, and a configuration that states it opens and applies nothing, as upstream's library
/// built so does. `None` for any other key.
#[cfg(feature = "engine-tokio")]
fn session_key_answer(path: &str) -> Option<i32> {
    use wz_capi_core::open_plan::{session_key_state, KeyState, TokioEngine};
    Some(
        match session_key_state::<TokioEngine>(path, crate::session::SESSION_REACH)? {
            KeyState::Mapped => WZ_CAPI_C_CONFIG_HONOURED,
            KeyState::Unmapped => WZ_CAPI_C_CONFIG_DECLARED_UNHONOURED,
            KeyState::Inert => WZ_CAPI_C_CONFIG_NOT_IN_BUILD,
        },
    )
}

#[cfg(all(test, feature = "engine-tokio"))]
mod config_disposition_tests {
    use super::*;
    use crate::result::{Z_ENULL, Z_EPARSE, Z_OK};

    fn ask(path: &str) -> (crate::result::ZResult, i32) {
        let c = std::ffi::CString::new(path).unwrap();
        let mut out = i32::MIN;
        // SAFETY: both pointers are valid for the call.
        let rc = unsafe { wz_capi_c_config_disposition(c.as_ptr(), &mut out) };
        (rc, out)
    }

    /// The door must agree with the predicate it calls, over a corpus that
    /// reaches every organ — including the one no index of
    /// `wz_capi_c_config_honoured` can reach.
    #[test]
    fn the_door_answers_for_a_plugins_leaf_no_index_of_the_enumeration_reaches() {
        let leaf = "plugins/storage_manager/storages/demo/key_expr";
        assert_eq!(ask(leaf), (Z_OK, WZ_CAPI_C_CONFIG_HONOURED));

        // Red-first, kept: the enumeration door cannot produce this string at
        // any index, which is why the predicate door exists.
        let mut found = false;
        for index in 0.. {
            // SAFETY: the door is documented to return NULL past the end.
            let p = unsafe { wz_capi_c_config_honoured(index) };
            if p.is_null() {
                break;
            }
            // SAFETY: a non-NULL return is a 'static NUL-terminated string.
            if unsafe { std::ffi::CStr::from_ptr(p) }.to_str() == Ok(leaf) {
                found = true;
                break;
            }
        }
        assert!(
            !found,
            "the enumeration now carries {leaf}, so this witness proves nothing"
        );
    }

    /// A key only a session applies is answered for THIS library's session: the per-key
    /// publication QoS is honoured in every build, the shared-memory subsystem where the library
    /// has shared memory, and the copy's threshold and the list of messages it is made for where
    /// it also has the session's provider, which copies a put, a query's value and a reply. A
    /// shared-memory key in a library without shared memory is out of its build.
    #[test]
    fn a_session_key_is_answered_for_this_librarys_session() {
        let shm = cfg!(feature = "zenoh-c-shared-memory");
        let provider = cfg!(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        ));
        let not_acted_on = if shm {
            WZ_CAPI_C_CONFIG_DECLARED_UNHONOURED
        } else {
            WZ_CAPI_C_CONFIG_NOT_IN_BUILD
        };
        assert_eq!(ask("qos/publication"), (Z_OK, WZ_CAPI_C_CONFIG_HONOURED));
        assert_eq!(
            ask("transport/shared_memory/mode"),
            (
                Z_OK,
                if shm {
                    WZ_CAPI_C_CONFIG_HONOURED
                } else {
                    WZ_CAPI_C_CONFIG_NOT_IN_BUILD
                }
            )
        );
        assert_eq!(
            ask("transport/shared_memory/transport_optimization/message_size_threshold"),
            (
                Z_OK,
                if provider {
                    WZ_CAPI_C_CONFIG_HONOURED
                } else {
                    not_acted_on
                }
            )
        );
        assert_eq!(
            ask("transport/shared_memory/transport_optimization/messages"),
            (
                Z_OK,
                if provider {
                    WZ_CAPI_C_CONFIG_HONOURED
                } else {
                    not_acted_on
                }
            )
        );
        // CONTROL: a key that is not a session's is answered by the reader, as before, in both
        // of the reader's answers. The keys are taken from the reader's own lists, so a key
        // moving from one list to the other moves the control with it.
        use wz_runtime_tokio::zenoh_config::{
            honoured_config_keys_in_build, SESSION_HONOURED_KEYS, UNHONOURED_UPSTREAM_CONFIG_KEYS,
        };
        match UNHONOURED_UPSTREAM_CONFIG_KEYS
            .iter()
            .copied()
            .find(|key| !SESSION_HONOURED_KEYS.contains(key))
        {
            Some(key) => assert_eq!(
                ask(key),
                (Z_OK, WZ_CAPI_C_CONFIG_DECLARED_UNHONOURED),
                "{key}"
            ),
            // The day the last such key is honoured the list holds a session's keys at most,
            // and the reader has no unhonoured answer left to give for any other.
            None => assert!(
                UNHONOURED_UPSTREAM_CONFIG_KEYS
                    .iter()
                    .all(|key| SESSION_HONOURED_KEYS.contains(key)),
                "the reader declares no key unhonoured outside a session's"
            ),
        }
        let honoured = honoured_config_keys_in_build()
            .find(|key| !SESSION_HONOURED_KEYS.contains(key))
            .expect("the reader honours a key that is not a session's in every build");
        assert_eq!(
            ask(honoured),
            (Z_OK, WZ_CAPI_C_CONFIG_HONOURED),
            "{honoured}"
        );
    }

    #[test]
    fn the_door_separates_a_declared_decision_from_a_typo() {
        assert_eq!(
            ask("plugins/storage_manager/storages/demo/replication"),
            (Z_OK, WZ_CAPI_C_CONFIG_DECLARED_UNHONOURED)
        );
        assert_eq!(
            ask("plugins/storage_manager/storages/demo/typo_field"),
            (Z_OK, WZ_CAPI_C_CONFIG_UNKNOWN)
        );
        assert_eq!(ask("mode"), (Z_OK, WZ_CAPI_C_CONFIG_HONOURED));
    }

    /// The paths of the document's `zext` member that the open reads are keys this library
    /// honours; a path below the member that the open refuses is not, a limit whose machines
    /// still read the build's value among them.
    #[test]
    fn the_door_honours_the_paths_of_the_wz_member_the_open_reads() {
        for path in [
            "zext",
            "zext/profile",
            "zext/policies",
            "zext/policies/key-set",
            "zext/limits",
            "zext/limits/MAX_SUBSCRIPTIONS",
        ] {
            assert_eq!(ask(path), (Z_OK, WZ_CAPI_C_CONFIG_HONOURED), "{path}");
        }
        for path in [
            "zext/colour",
            "zext/limits/max",
            "zext/limits/MAX_TASKS",
            "zext/policies/no-such-policy",
        ] {
            assert_eq!(ask(path), (Z_OK, WZ_CAPI_C_CONFIG_UNKNOWN), "{path}");
        }
        let limits = wz_session_core::limits::SESSION_LIMITS
            .iter()
            .map(|entry| (entry.id(), entry.read_from_snapshot()))
            .chain(
                wz_session_core::limits::RUNTIME_LIMITS
                    .iter()
                    .map(|entry| (entry.id(), entry.read_from_snapshot())),
            );
        for (limit, read) in limits {
            let path = format!("zext/limits/{limit}");
            let disposition = if read {
                WZ_CAPI_C_CONFIG_HONOURED
            } else {
                WZ_CAPI_C_CONFIG_UNKNOWN
            };
            assert_eq!(ask(&path), (Z_OK, disposition), "{path}");
        }
    }

    /// Every key the enumeration door reports must come back `Honoured` from
    /// the predicate door. The two doors are one answer asked twice; a
    /// disagreement means the finite half has drifted out of the chain.
    #[test]
    fn the_enumeration_is_a_subset_of_what_the_predicate_honours() {
        let mut checked = 0usize;
        for index in 0.. {
            // SAFETY: the door is documented to return NULL past the end.
            let p = unsafe { wz_capi_c_config_honoured(index) };
            if p.is_null() {
                break;
            }
            // SAFETY: a non-NULL return is a 'static NUL-terminated string.
            let key = unsafe { std::ffi::CStr::from_ptr(p) }.to_str().unwrap();
            assert_eq!(
                ask(key),
                (Z_OK, WZ_CAPI_C_CONFIG_HONOURED),
                "{key} is enumerated as honoured and the predicate disagrees"
            );
            checked += 1;
        }
        assert!(checked > 50, "only {checked} keys carried the comparison");
    }

    /// A key whose reader is a capability is honoured and enumerated by a library built with the
    /// capability, and by one built without it answered `NOT_IN_BUILD` and left out of the list.
    #[test]
    fn a_capability_key_is_answered_for_the_library_asked() {
        let enumerated: Vec<String> = (0..)
            .map(|index| {
                // SAFETY: the door is documented to return NULL past the end.
                unsafe { wz_capi_c_config_honoured(index) }
            })
            .take_while(|p| !p.is_null())
            .map(|p| {
                // SAFETY: a non-NULL return is a 'static NUL-terminated string.
                unsafe { std::ffi::CStr::from_ptr(p) }
                    .to_str()
                    .expect("a config key is UTF-8")
                    .to_owned()
            })
            .collect();
        let table = wz_runtime_tokio::zenoh_config::CAPABILITY_HONOURED_KEYS;
        assert!(
            !table.is_empty(),
            "no capability key, so this proves nothing"
        );
        for (key, _, built) in table {
            let listed = enumerated.iter().any(|name| name == key);
            if *built {
                assert_eq!(ask(key), (Z_OK, WZ_CAPI_C_CONFIG_HONOURED), "{key}");
                assert!(listed, "{key} is honoured here and not enumerated");
            } else {
                assert_eq!(ask(key), (Z_OK, WZ_CAPI_C_CONFIG_NOT_IN_BUILD), "{key}");
                assert!(!listed, "{key} is out of this library and enumerated");
            }
        }
    }

    #[test]
    fn a_refused_argument_is_not_a_fourth_disposition() {
        let mut out = i32::MIN;
        // SAFETY: a null path with a valid `out` is the documented case.
        let rc = unsafe { wz_capi_c_config_disposition(std::ptr::null(), &mut out) };
        assert_eq!(rc, Z_ENULL);
        assert_eq!(
            out, WZ_CAPI_C_CONFIG_UNKNOWN,
            "a caller ignoring the return must not read stack contents"
        );

        // SAFETY: a null `out` is the documented case; nothing is written.
        let rc = unsafe { wz_capi_c_config_disposition(c"mode".as_ptr(), std::ptr::null_mut()) };
        assert_eq!(rc, Z_ENULL);

        // Not UTF-8, so not a key path any document could carry.
        let bad = [0xffu8, 0x00];
        // SAFETY: `bad` is NUL-terminated and `out` is valid.
        let rc = unsafe {
            wz_capi_c_config_disposition(bad.as_ptr().cast::<std::ffi::c_char>(), &mut out)
        };
        assert_eq!(rc, Z_EPARSE);
        assert_eq!(out, WZ_CAPI_C_CONFIG_UNKNOWN);
    }
}

#[cfg(all(test, feature = "engine-tokio"))]
mod layout_tests {
    use super::*;

    /// The names and the values are two lists that must stay the same length.
    ///
    /// Until R311y543 `layout_values` was an array SIZED from the names, so a
    /// forgotten value failed to compile. The two-half split (base + unstable)
    /// gives up that coupling — a `Vec` has no length in its type — so the
    /// length equality is asserted here instead, and it is the check that
    /// catches an entry added to one half and forgotten in the other.
    ///
    /// The distinctness half catches the other mistake: a name added and a
    /// value added in the WRONG position, which compiles and would silently
    /// compare `z_owned_mutex_t` against a condvar. Duplicate names are what
    /// that looks like.
    #[test]
    fn every_layout_entry_has_a_distinct_name() {
        let names = layout_names();
        let mut seen = std::collections::BTreeSet::new();
        for name in &names {
            assert!(seen.insert(*name), "duplicate layout entry name: {name}");
        }
        assert_eq!(
            names.len(),
            layout_values().len(),
            "the name table and the value table disagree on length — an entry \
             was added to one half and forgotten in the other"
        );
        assert_eq!(seen.len(), layout_values().len());
    }

    /// The names a C-side gate reads through `wz_capi_c_layout_name` must BE
    /// the names this build has, at the same indices — the export is the only
    /// thing standing between the arms gate and a second, drifting copy of the
    /// table.
    #[test]
    fn the_exported_names_match_the_table_index_for_index() {
        let names = layout_names();
        for (i, expected) in names.iter().enumerate() {
            // SAFETY: `i` is in range and the returned pointer is 'static.
            let ptr = unsafe { wz_capi_c_layout_name(i) };
            assert!(
                !ptr.is_null(),
                "entry {i} ({expected}) exported a NULL name"
            );
            // SAFETY: a 'static NUL-terminated ASCII literal from this file.
            let got = unsafe { std::ffi::CStr::from_ptr(ptr) };
            assert_eq!(got.to_str().expect("ASCII"), *expected);
        }
        // SAFETY: one past the end is the documented end-of-table signal.
        assert!(unsafe { wz_capi_c_layout_name(names.len()) }.is_null());
    }

    /// A short buffer is TRUNCATED, not overrun, and the true count still comes
    /// back. This is the property the struct form did not have.
    #[test]
    fn a_short_buffer_is_truncated_and_the_true_count_is_returned() {
        let mut buf = [usize::MAX; 4];
        // SAFETY: `buf` is a valid, writable 4-slot array and `cap` says so.
        let total = unsafe { wz_capi_c_layout(buf.as_mut_ptr(), 3) };
        assert_eq!(total, layout_names().len());
        assert_eq!(buf[0], std::mem::size_of::<z_owned_session_t>());
        assert_eq!(
            buf[3],
            usize::MAX,
            "the fourth slot was outside `cap` and must not have been written"
        );
        // SAFETY: null is the documented "count only" call.
        assert_eq!(unsafe { wz_capi_c_layout(std::ptr::null_mut(), 0) }, total);
    }

    /// R2172 (open-debt item 548) — THE CONFIG-SURFACE DOOR REPORTS THE
    /// CONSTANT, and is not a second copy of it.
    ///
    /// # Why the comparison is against the constant as a VALUE
    ///
    /// The failure this rules out is the one `wz_dissect_readable_surfaces`'
    /// own test names: asserting that the door "has some keys" passes just as
    /// well against a door that spelled its own list, and such a door is
    /// correct on the day it is written and wrong on the day a key is added.
    /// So the door's output is held against `HONOURED_CONFIG_KEYS` itself,
    /// element for element — which only a test INSIDE Rust can do. The gate
    /// outside (`scripts/lib/capi_c_config_surface.py`) deliberately does not
    /// try: reading the constant there would mean parsing the module, which is
    /// the second copy this door exists to remove, one language over.
    ///
    /// # The anti-vacuity leg, which is not decoration
    ///
    /// A build whose constant were empty would satisfy every assertion above
    /// vacuously — zero keys equal zero keys — while reporting a surface that
    /// tells a consumer nothing. That is this workspace's standing "a
    /// population of zero reports green", so the count is required to be
    /// non-zero and every key to be non-empty.
    #[test]
    fn the_config_surface_door_reports_the_constant_and_not_a_second_copy() {
        // The build's part of the constant: the constant itself less the keys of a capability this
        // library was built without.
        let in_build: Vec<&str> =
            wz_runtime_tokio::zenoh_config::honoured_config_keys_in_build().collect();

        let count = wz_capi_c_config_honoured_count();
        assert_eq!(
            count,
            in_build.len(),
            "the door's count and the constant it reports must be one fact"
        );
        assert!(
            count > 0,
            "a build reporting an empty config surface satisfies every \
             'the key is there' assertion vacuously"
        );

        for (index, expected) in in_build.iter().enumerate() {
            // SAFETY: `index` is below the reported count, and the returned
            // pointer is `'static` and NUL-terminated by construction.
            let got = unsafe {
                let raw = wz_capi_c_config_honoured(index);
                assert!(!raw.is_null(), "index {index} is NULL below the count");
                std::ffi::CStr::from_ptr(raw)
            };
            assert_eq!(
                got.to_str().expect("a config key is UTF-8"),
                *expected,
                "index {index} does not report the constant's key"
            );
            assert!(
                !expected.is_empty(),
                "an empty key would report a surface entry that names nothing"
            );
        }

        // The end is FINDABLE, not merely promised by the count: a consumer
        // walking to NULL is the shape `wz_capi_c_layout_name` teaches.
        // SAFETY: reading one past the end is the documented terminator call.
        assert!(
            unsafe { wz_capi_c_config_honoured(count) }.is_null(),
            "one past the end must be NULL so a walk can stop"
        );
    }
}
