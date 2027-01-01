// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The core of the pico C ABI as the doors of the additional features see it from a library of
//! their own: the items of its C ABI and of the extension interface that they name, declared the
//! way a C program declares them from the headers, and imported from the core library through C.
//!
//! It declares what the doors' sources name, their tests included: the doors' tests are the core
//! crate's to run, but a check of this crate compiles them too, so what they name is declared here.
//!
//! Each module has the name of the core module the doors name it by (`crate::bytes`,
//! `crate::ext_interface`, ...), so the doors' sources compile unchanged over it. Nothing here is
//! defined but the helpers that run a call through one import (`told`): a function is an import, and
//! a type is one the core writes and reads, the program's storage of the core's size. A type the doors only point at is a type of no size here, and a
//! type they allocate, or keep a copy of as a C program copies the struct its header declares, is
//! as many words as the core's, so the doors hold the core's values as the program does and never
//! look inside them; the fields of a type are declared only where the doors read or write them, as
//! the C header declares them. A copy of a type of no size holds nothing, and a pointer to it
//! points into the door's own memory, which the core then reads as its value: the extension arm of
//! `scripts/lib/layer_direction_gate.py` refuses a door that holds one by value.
//!
//! Each block of imports is written in `core_imports!`, which the crate that compiles this file
//! defines. This library's build script writes it (`wz_cdylib_build::pico_core_imports`) to name, on
//! Windows, where a DLL resolves its imports when it is linked, the core library the build names:
//! `raw-dylib`, so the import is made from the DLL's name and needs no import library, and by the
//! undecorated name on 32-bit Windows, which is how the core exports its C functions there.
//! Elsewhere the build script names the core (`build.rs`). The core's tests define it to name no
//! library: the imports resolve to the core's own exports in the test executable.
//!
//! The core's own tests compile this file against the core
//! (`crates/wz-capi-pico/src/additional_view_tests.rs`) and hold each declaration to the core's:
//! the size, alignment and field offsets of each type, the value of each constant and the
//! signature of each function. A declaration that drifts from the core fails there, in the core's
//! own build, and not in a program.

/// Types of the core's values (`crate::abi`).
pub mod abi {
    // The one rule of an owned type's null, take and drop, which this library compiles as the
    // core does (`crate::owned_rule`): the doors drop their own types by it. Which of it a build
    // uses is its doors' choice.
    #[allow(unused_imports)]
    pub(crate) use crate::owned_rule::*;

    /// The row a door enters in the registry the core's test of the gravestones walks (the
    /// core's `owned_rows`): this library enters none, as the core's library does not.
    #[allow(unused_macros)]
    macro_rules! owned_row {
        ($($row:tt)*) => {};
    }
    #[allow(unused_imports)]
    pub(crate) use owned_row;

    /// Whether a drop is counted instead of let go: never in this library, which has no test
    /// of the gravestones of its own.
    #[cfg(test)]
    pub(crate) fn counted_instead(_made_up: impl FnOnce() -> bool) -> bool {
        false
    }

    /// An owned string (pico `z_owned_string_t`), four words of the core's.
    #[repr(C)]
    pub struct z_owned_string_t {
        _opaque: [*mut core::ffi::c_void; 4],
    }

    /// A loaned string (pico `z_loaned_string_t`), only pointed at.
    #[repr(C)]
    pub struct z_loaned_string_t {
        _opaque: [u8; 0],
    }

    /// A moved string (pico `z_moved_string_t`), only pointed at.
    #[repr(C)]
    pub struct z_moved_string_t {
        _opaque: [u8; 0],
    }

    /// A string view (pico `z_view_string_t`), four words of the core's.
    #[repr(C)]
    pub struct z_view_string_t {
        _opaque: [*mut core::ffi::c_void; 4],
    }

    /// A loaned key expression (pico `z_loaned_keyexpr_t`), only pointed at.
    #[repr(C)]
    pub struct z_loaned_keyexpr_t {
        _opaque: [u8; 0],
    }

    /// A key expression view (pico `z_view_keyexpr_t`), six words of the core's.
    #[repr(C)]
    pub struct z_view_keyexpr_t {
        _opaque: [*mut core::ffi::c_void; 6],
    }

    /// An owned payload (pico `z_owned_bytes_t`), four words of the core's.
    #[repr(C)]
    pub struct z_owned_bytes_t {
        _opaque: [*mut core::ffi::c_void; 4],
    }

    /// A loaned payload (pico `z_loaned_bytes_t`), only pointed at.
    #[repr(C)]
    pub struct z_loaned_bytes_t {
        _opaque: [u8; 0],
    }

    /// A moved payload (pico `z_moved_bytes_t`), only pointed at.
    #[repr(C)]
    pub struct z_moved_bytes_t {
        _opaque: [u8; 0],
    }
}

/// The session the doors are handed (`crate::session`).
pub mod session {
    /// A loaned session (pico `z_loaned_session_t`), two words of the core's: the replay doors
    /// keep a copy of the loan they are handed.
    #[repr(C)]
    pub struct z_loaned_session_t {
        _opaque: [*mut core::ffi::c_void; 2],
    }

    /// A subscriber's options (pico `z_subscriber_options_t`), whose origin a transfer endpoint's
    /// binding states where the arm has one; only pointed at in an arm without it.
    #[repr(C)]
    pub struct z_subscriber_options_t {
        #[cfg(feature = "locality-options-sub")]
        pub allowed_origin: core::ffi::c_int,
        #[cfg(not(feature = "locality-options-sub"))]
        _opaque: [u8; 0],
    }
}

/// The payloads and strings the doors make and read (`crate::bytes`).
pub mod bytes {
    core_imports! {
        extern "C" {
            pub fn z_bytes_copy_from_buf(
                bytes: *mut super::abi::z_owned_bytes_t,
                data: *const u8,
                len: usize,
            ) -> crate::result::ZResult;
            pub fn z_bytes_move(
                bytes: *mut super::abi::z_owned_bytes_t,
            ) -> *mut super::abi::z_moved_bytes_t;
            pub fn z_internal_string_null(string: *mut super::abi::z_owned_string_t);
            pub fn z_internal_string_check(string: *const super::abi::z_owned_string_t) -> bool;
            pub fn z_string_loan(
                string: *const super::abi::z_owned_string_t,
            ) -> *const super::abi::z_loaned_string_t;
            pub fn z_string_move(
                string: *mut super::abi::z_owned_string_t,
            ) -> *mut super::abi::z_moved_string_t;
            pub fn z_string_drop(string: *mut super::abi::z_moved_string_t);
            pub fn z_string_copy_from_substr(
                string: *mut super::abi::z_owned_string_t,
                value: *const core::ffi::c_char,
                len: usize,
            ) -> crate::result::ZResult;
            pub fn z_string_from_str(
                string: *mut super::abi::z_owned_string_t,
                value: *mut core::ffi::c_char,
                deleter: Option<
                    unsafe extern "C" fn(*mut core::ffi::c_void, *mut core::ffi::c_void),
                >,
                context: *mut core::ffi::c_void,
            ) -> crate::result::ZResult;
            pub fn z_string_data(
                string: *const super::abi::z_loaned_string_t,
            ) -> *const core::ffi::c_char;
            pub fn z_string_len(string: *const super::abi::z_loaned_string_t) -> usize;
        }
    }
}

/// The key expressions the doors make and read (`crate::keyexpr`).
pub mod keyexpr {
    core_imports! {
        extern "C" {
            pub fn z_keyexpr_as_view_string(
                keyexpr: *const super::abi::z_loaned_keyexpr_t,
                string: *mut super::abi::z_view_string_t,
            ) -> crate::result::ZResult;
            pub fn z_view_keyexpr_empty(keyexpr: *mut super::abi::z_view_keyexpr_t);
            pub fn z_view_keyexpr_from_str(
                keyexpr: *mut super::abi::z_view_keyexpr_t,
                name: *const core::ffi::c_char,
            ) -> crate::result::ZResult;
            pub fn z_view_keyexpr_from_substr(
                keyexpr: *mut super::abi::z_view_keyexpr_t,
                name: *const core::ffi::c_char,
                len: usize,
            ) -> crate::result::ZResult;
            pub fn z_view_keyexpr_loan(
                keyexpr: *const super::abi::z_view_keyexpr_t,
            ) -> *const super::abi::z_loaned_keyexpr_t;
            pub fn z_view_string_loan(
                string: *const super::abi::z_view_string_t,
            ) -> *const super::abi::z_loaned_string_t;
        }
    }
}

/// The versioned extension interface (`crate::ext_interface`).
pub mod ext_interface {
    // The version these doors are built against and the roles they have the core run a call in,
    // which the core's file states for both libraries.
    #[cfg(feature = "call-cause")]
    pub use crate::interface_version::zext_interface_call_role_t;
    pub use crate::interface_version::{
        ZEXT_INTERFACE_CALL_ASIDE, ZEXT_INTERFACE_CALL_PROGRAM, ZEXT_INTERFACE_CALL_STEP,
        ZEXT_INTERFACE_MAJOR, ZEXT_INTERFACE_MINOR,
    };

    /// What `replay_reply_shape` of the session facts says.
    pub type zext_replay_shape_kind_t = u8;
    /// `replay_reply_shape`: one reply per frame, as it was sent.
    pub const ZEXT_REPLAY_SHAPE_FRAME_PER_SAMPLE: zext_replay_shape_kind_t = 0;
    /// `replay_reply_shape`: each frame as the pieces of its segment profile.
    pub const ZEXT_REPLAY_SHAPE_SEGMENTED: zext_replay_shape_kind_t = 1;
    /// What `replay_live_before_answer` of the session facts says.
    pub type zext_replay_live_t = u8;
    /// `replay_live_before_answer`: a live sample is handed on as it arrives.
    pub const ZEXT_REPLAY_LIVE_DELIVER: zext_replay_live_t = 0;
    /// `replay_live_before_answer`: live samples wait for the first round.
    pub const ZEXT_REPLAY_LIVE_HOLD_BACK: zext_replay_live_t = 1;

    /// The version of the interface (`zext_interface_version_t`).
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct zext_interface_version_t {
        pub struct_size: usize,
        pub major: u16,
        pub minor: u16,
        pub reserved: [u8; core::mem::size_of::<usize>() - 4],
    }

    // SAFETY: `#[repr(C)]`, `struct_size` first.
    crate::sized::sized_out!(unsafe zext_interface_version_t);

    /// What the core says of a session (`zext_session_facts_t`).
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct zext_session_facts_t {
        pub struct_size: usize,
        pub querier_max_pending_queries: usize,
        pub replay_depth_max: usize,
        pub closed: bool,
        pub replay_reply_shape: zext_replay_shape_kind_t,
        pub replay_serve_holds_sends: bool,
        pub replay_live_before_answer: zext_replay_live_t,
        pub targeted_query: bool,
        pub targeted_publication: bool,
        pub entity_link_restriction: bool,
        pub publisher_admission_retry: bool,
        pub link_peer_carried: bool,
        pub reserved: [u8; core::mem::size_of::<usize>() - 1],
    }

    /// What the core says of the process's runtime (`zext_runtime_facts_t`).
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct zext_runtime_facts_t {
        pub struct_size: usize,
        pub message_catalog_entries: usize,
        pub e2e_supervised_streams: usize,
        pub e2e_sender_slots: usize,
        pub instance_key_fields: usize,
        pub instances_per_message: usize,
        pub catalog_replay_depth_max: usize,
    }

    /// `awaits` of `zext_after_answer_t`: the end of the answer, its final gone.
    #[cfg(feature = "replay-cache")]
    pub const ZEXT_AFTER_ANSWER_OVER: u32 = wz_session_core::after_answer::Awaited::Over as u32;
    /// `awaits` of `zext_after_answer_t`: room to go on with an answer.
    #[cfg(feature = "replay-cache")]
    pub const ZEXT_AFTER_ANSWER_ROOM: u32 = wz_session_core::after_answer::Awaited::Room as u32;
    /// `awaits` of `zext_after_answer_t`: the end of an answer left short.
    #[cfg(feature = "replay-cache")]
    pub const ZEXT_AFTER_ANSWER_OVER_SHORT: u32 =
        wz_session_core::after_answer::Awaited::OverShort as u32;
    /// Added to an end of an answer in `awaits`: the run puts what waited for that end.
    #[cfg(feature = "replay-cache")]
    pub const ZEXT_AFTER_ANSWER_PUTS: u32 = wz_session_core::after_answer::PUTS;
    /// Set by the core in `awaits` as it runs an end no final left behind the whole answer of.
    #[cfg(feature = "replay-cache")]
    pub const ZEXT_AFTER_ANSWER_CUT: u32 = wz_session_core::after_answer::CUT;
    /// Added to an end with `ZEXT_AFTER_ANSWER_PUTS`: it stands for the link the query came by.
    #[cfg(feature = "replay-cache")]
    pub const ZEXT_AFTER_ANSWER_LINK: u32 = wz_session_core::after_answer::LINK;
    /// Set by the core in `awaits` with `ZEXT_AFTER_ANSWER_LINK` once the answer is over.
    #[cfg(feature = "replay-cache")]
    pub const ZEXT_AFTER_ANSWER_ENDED: u32 = wz_session_core::after_answer::ENDED;

    /// `awaits` of a `zext_after_answer_link_t` whose call is a put left to those that stand for links.
    #[cfg(feature = "replay-cache")]
    pub const ZEXT_AFTER_ANSWER_LEFT: u32 = wz_session_core::after_answer::LEFT;

    /// `awaits` of a `zext_after_answer_link_t` whose call asks for one more run of the one in its
    /// `context`.
    #[cfg(feature = "replay-cache")]
    pub const ZEXT_AFTER_ANSWER_AGAIN: u32 = wz_session_core::after_answer::AGAIN;

    /// `awaits` of a `zext_after_answer_t` whose call exchanges the query a kept query names.
    #[cfg(feature = "replay-cache")]
    pub const ZEXT_AFTER_ANSWER_LINE: u32 = wz_session_core::after_answer::LINE;

    /// What runs once an answer is over (`zext_after_answer_t`).
    #[cfg(feature = "replay-cache")]
    #[repr(C)]
    pub struct zext_after_answer_t {
        pub run: Option<unsafe extern "C" fn(context: *mut core::ffi::c_void)>,
        pub context: *mut core::ffi::c_void,
        pub next: *mut core::ffi::c_void,
        pub waits: u32,
        pub awaits: u32,
    }

    /// What stands for the link a query came by (`zext_after_answer_link_t`).
    #[cfg(feature = "replay-cache")]
    #[repr(C)]
    pub struct zext_after_answer_link_t {
        pub after: zext_after_answer_t,
        pub publisher: *const super::pubsub::z_loaned_publisher_t,
        pub link: u64,
        pub report_or_thread: *mut core::ffi::c_void,
        pub run_of: *mut core::ffi::c_void,
        pub filter: u32,
        pub place: u32,
        pub state: u32,
        pub request: u32,
        pub passes_from: u32,
        pub gives_up: u32,
    }

    core_imports! {
        extern "C" {
            pub fn zext_interface_version(out: *mut zext_interface_version_t)
                -> crate::result::ZResult;
            pub fn zext_interface_major_3() -> u16;
            #[cfg(any(
                feature = "query",
                all(
                    feature = "transfer-endpoint",
                    feature = "publication-fallback",
                    feature = "face-send-places",
                    feature = "link-peer",
                    feature = "connectivity"
                )
            ))]
            pub fn zext_interface_session_facts(
                session: *const super::session::z_loaned_session_t,
                out: *mut zext_session_facts_t,
            ) -> crate::result::ZResult;
            #[cfg(feature = "replay-cache")]
            pub fn zext_interface_admits_histories(
                session: *const super::session::z_loaned_session_t,
            ) -> crate::result::ZResult;
            #[cfg(all(
                feature = "transfer-endpoint",
                feature = "publication-fallback",
                feature = "face-send-places",
                feature = "link-peer",
                feature = "connectivity"
            ))]
            pub fn zext_interface_admits_bindings(
                session: *const super::session::z_loaned_session_t,
            ) -> crate::result::ZResult;
            #[cfg(feature = "transfer-sender")]
            pub fn zext_interface_admits_transfers(
                publisher: *const super::pubsub::z_loaned_publisher_t,
            ) -> crate::result::ZResult;
            pub fn zext_interface_runtime_facts(
                out: *mut zext_runtime_facts_t,
            ) -> crate::result::ZResult;
            pub fn zext_interface_bytes_view(
                bytes: *const super::abi::z_loaned_bytes_t,
                data: *mut *const u8,
                len: *mut usize,
            ) -> crate::result::ZResult;
            pub fn zext_interface_run_in_callback(
                body: Option<unsafe extern "C" fn(context: *mut core::ffi::c_void)>,
                context: *mut core::ffi::c_void,
            ) -> crate::result::ZResult;
            #[cfg(all(feature = "log-sink", feature = "transfer-endpoint"))]
            pub fn zext_interface_warn(
                text: *const core::ffi::c_char,
                len: usize,
            ) -> crate::result::ZResult;
            #[cfg(feature = "call-cause")]
            pub fn zext_interface_call(
                role: zext_interface_call_role_t,
                body: Option<
                    unsafe extern "C" fn(context: *mut core::ffi::c_void) -> crate::result::ZResult,
                >,
                context: *mut core::ffi::c_void,
            ) -> crate::result::ZResult;
            #[cfg(feature = "call-cause")]
            pub fn zext_interface_short_storage(need: usize, len: usize) -> crate::result::ZResult;
            #[cfg(feature = "time-base")]
            pub fn zext_interface_time_base_hold(
                time_base: *const super::time_base::zext_loaned_time_base_t,
                out: *mut super::time_base::zext_owned_time_base_t,
            ) -> crate::result::ZResult;
            #[cfg(feature = "time-base")]
            pub fn zext_interface_time_base_now_ms32(
                time_base: *const super::time_base::zext_loaned_time_base_t,
                out: *mut u32,
            ) -> crate::result::ZResult;
            #[cfg(all(feature = "time-base", feature = "transfer-endpoint"))]
            pub fn zext_interface_time_base_now_ms64(
                time_base: *const super::time_base::zext_loaned_time_base_t,
                out: *mut u64,
            ) -> crate::result::ZResult;
            #[cfg(feature = "replay-cache")]
            pub fn zext_interface_cancellation_token_new(
                token: *mut super::cancellation::z_owned_cancellation_token_t,
            ) -> crate::result::ZResult;
            #[cfg(feature = "replay-cache")]
            pub fn zext_interface_declare_history_queryable(
                session: *const super::session::z_loaned_session_t,
                queryable: *mut super::query::z_owned_queryable_t,
                keyexpr: *const super::abi::z_loaned_keyexpr_t,
                callback: *mut super::query::z_moved_closure_query_t,
                options: *const super::query::z_queryable_options_t,
            ) -> crate::result::ZResult;
            #[cfg(feature = "replay-cache")]
            pub fn zext_interface_after_answer(
                query: *const super::query::z_loaned_query_t,
                after: *mut zext_after_answer_t,
            ) -> crate::result::ZResult;
            #[cfg(feature = "replay-cache")]
            pub fn zext_interface_tell_subscriber_first(
                subscriber: *const super::pubsub::z_loaned_subscriber_t,
            ) -> crate::result::ZResult;
        }
    }
}

/// The boundary helpers of the doors that tell why a call failed (`crate::ffi`), beside the import
/// each of them runs a call in.
///
/// The record of why a call failed is the core's, one a thread, and it counts a call as its export
/// ends. A door built apart is an export of this library, and what it calls of the core is an export
/// of the core: so each door's body, and each call a door makes of the core as a step of its own or
/// aside from it, runs inside `zext_interface_call`, by which the core counts it as it counts a door
/// of its own. What a refusal's code does not say is noted there too: storage of the program's too
/// short, by `zext_interface_short_storage`.
#[cfg(feature = "call-cause")]
pub(crate) mod told {
    use core::ffi::c_void;
    use core::ptr::addr_of_mut;

    use super::ext_interface::{
        zext_interface_call, zext_interface_call_role_t, zext_interface_short_storage,
        ZEXT_INTERFACE_CALL_ASIDE, ZEXT_INTERFACE_CALL_PROGRAM, ZEXT_INTERFACE_CALL_STEP,
    };
    use crate::result::{ZResult, Z_EINVAL};

    /// Run an export body that returns a status code, its failure told to the calling thread's
    /// record of why a call failed.
    #[inline(always)]
    pub(crate) fn guarded(body: impl FnOnce() -> ZResult) -> ZResult {
        run_as(ZEXT_INTERFACE_CALL_PROGRAM, body)
    }

    /// Call an export as a step of another call, whose refusal is the thread's failure where the
    /// step's ends it.
    #[inline(always)]
    pub(crate) fn step(call: impl FnOnce() -> ZResult) -> ZResult {
        run_as(ZEXT_INTERFACE_CALL_STEP, call)
    }

    /// Call an export whose answer is not the program's: its failure is not the thread's.
    #[inline(always)]
    pub(crate) fn aside(call: impl FnOnce() -> ZResult) -> ZResult {
        run_as(ZEXT_INTERFACE_CALL_ASIDE, call)
    }

    /// `Z_EINVAL`, the answer of a door over `len` bytes of the program's of which it takes `need`,
    /// the two told to the core's record.
    #[cold]
    #[inline(never)]
    pub(crate) fn short_storage(need: usize, len: usize) -> ZResult {
        // SAFETY: a function of the core that takes two numbers.
        unsafe { zext_interface_short_storage(need, len) }
    }

    /// Run `call` in the core as `role` and answer what it answered.
    fn run_as<F: FnOnce() -> ZResult>(role: zext_interface_call_role_t, call: F) -> ZResult {
        /// Runs the closure in the `Option` its context points at.
        unsafe extern "C" fn run<F: FnOnce() -> ZResult>(context: *mut c_void) -> ZResult {
            // SAFETY: `run_as` hands the place of its own closure, which outlives the call.
            match unsafe { (*context.cast::<Option<F>>()).take() } {
                Some(call) => call(),
                // The core runs a body once.
                None => Z_EINVAL,
            }
        }
        let mut call = Some(call);
        // SAFETY: `run` is instantiated for the closure whose place it is handed.
        unsafe { zext_interface_call(role, Some(run::<F>), addr_of_mut!(call).cast()) }
    }
}

/// The node's event log, which the instance keys report to (`crate::event_log`).
#[cfg(feature = "event-ring")]
pub mod event_log {
    /// `level` of an event the library reports.
    pub const ZEXT_EVENT_LEVEL_LIBRARY: u8 = 255;
    /// `source` of an event that says an instance key dropped a sample.
    pub const ZEXT_EVENT_SOURCE_INSTANCE_KEY_DROPPED: u16 = 0xFF02;
    /// The first argument of that event: the key field did not decode.
    pub const ZEXT_EVENT_INSTANCE_KEY_UNDECODABLE: u64 = 0;
    /// The first argument of that event: the key field is absent.
    pub const ZEXT_EVENT_INSTANCE_KEY_ABSENT: u64 = 1;
    /// The first argument of that event: the key is not one the program listed.
    pub const ZEXT_EVENT_INSTANCE_KEY_NOT_LISTED: u64 = 2;

    core_imports! {
        extern "C" {
            pub fn zext_event_emit(
                level: u8,
                source: u16,
                args: *const u64,
                arg_count: usize,
            ) -> crate::result::ZResult;
        }
    }
}

/// The ids of the peers of a session (`crate::zid`): the senders a replay subscriber asks, the nodes
/// a transfer endpoint's samples come from and go to, and those the options of a write name.
#[cfg(any(
    feature = "replay-cache",
    feature = "transfer-endpoint",
    feature = "transfer-sender"
))]
pub mod zid {
    /// The bytes of a zenoh id.
    pub const Z_ID_SIZE: usize = 16;

    /// A zenoh id (pico `z_id_t`).
    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    pub struct z_id_t {
        pub id: [u8; Z_ID_SIZE],
    }
}

/// The publisher and the subscriber the replay doors drive, the publisher the transfer sender puts
/// on, and the subscribers a transfer endpoint's binding receives by (`crate::pubsub`).
#[cfg(any(
    feature = "replay-cache",
    feature = "transfer-sender",
    all(
        feature = "transfer-endpoint",
        feature = "publication-fallback",
        feature = "face-send-places",
        feature = "link-peer",
        feature = "connectivity"
    )
))]
pub mod pubsub {
    /// What a sample says of its key (pico `z_sample_kind_t`).
    pub type z_sample_kind_t = core::ffi::c_int;
    /// A sample that deletes its key; of a transport event, a transport that closed.
    pub const Z_SAMPLE_KIND_DELETE: z_sample_kind_t = 1;

    /// A put's options (pico `z_put_options_t`), whose destination a transfer endpoint's binding
    /// sets after `z_put_options_default` where the arm has one: its layout is the arm's, as
    /// `z_get_options_t`'s is.
    #[repr(C)]
    pub struct z_put_options_t {
        pub encoding: *mut core::ffi::c_void,
        pub congestion_control: core::ffi::c_int,
        pub priority: core::ffi::c_int,
        pub timestamp: *mut core::ffi::c_void,
        pub is_express: bool,
        pub attachment: *mut super::abi::z_moved_bytes_t,
        #[cfg(feature = "locality-options-sub")]
        pub allowed_destination: core::ffi::c_int,
        #[cfg(feature = "unstable-api")]
        pub reliability: core::ffi::c_int,
        #[cfg(feature = "unstable-api")]
        pub source_info: *mut core::ffi::c_void,
    }

    /// A loaned publisher (pico `z_loaned_publisher_t`), four words of the core's: the replay
    /// publisher keeps a copy of the loan it is handed.
    #[repr(C)]
    pub struct z_loaned_publisher_t {
        _opaque: [*mut core::ffi::c_void; 4],
    }

    /// A publisher put's options (pico `z_publisher_put_options_t`), only pointed at.
    #[repr(C)]
    pub struct z_publisher_put_options_t {
        _opaque: [u8; 0],
    }

    /// A loaned sample (pico `z_loaned_sample_t`), only pointed at.
    #[repr(C)]
    pub struct z_loaned_sample_t {
        _opaque: [u8; 0],
    }

    /// An owned sample closure (pico `z_owned_closure_sample_t`), three words of the core's.
    #[repr(C)]
    pub struct z_owned_closure_sample_t {
        _opaque: [*mut core::ffi::c_void; 3],
    }

    /// A moved sample closure (pico `z_moved_closure_sample_t`), only pointed at.
    #[repr(C)]
    pub struct z_moved_closure_sample_t {
        _opaque: [u8; 0],
    }

    /// An owned subscriber (pico `z_owned_subscriber_t`), four words of the core's.
    #[repr(C)]
    pub struct z_owned_subscriber_t {
        _opaque: [*mut core::ffi::c_void; 4],
    }

    /// A loaned subscriber (pico `z_loaned_subscriber_t`), four words of the core's: the replay
    /// subscriber keeps a copy of its subscriber's loan.
    #[repr(C)]
    pub struct z_loaned_subscriber_t {
        _opaque: [*mut core::ffi::c_void; 4],
    }

    /// A moved subscriber (pico `z_moved_subscriber_t`), only pointed at.
    #[repr(C)]
    pub struct z_moved_subscriber_t {
        _opaque: [u8; 0],
    }

    core_imports! {
        extern "C" {
            pub fn z_closure_sample(
                closure: *mut z_owned_closure_sample_t,
                call: Option<
                    unsafe extern "C" fn(
                        sample: *const z_loaned_sample_t,
                        context: *mut core::ffi::c_void,
                    ),
                >,
                drop: Option<unsafe extern "C" fn(context: *mut core::ffi::c_void)>,
                context: *mut core::ffi::c_void,
            ) -> crate::result::ZResult;
            pub fn z_closure_sample_move(
                closure: *mut z_owned_closure_sample_t,
            ) -> *mut z_moved_closure_sample_t;
            pub fn z_declare_subscriber(
                session: *const super::session::z_loaned_session_t,
                subscriber: *mut z_owned_subscriber_t,
                keyexpr: *const super::abi::z_loaned_keyexpr_t,
                callback: *mut z_moved_closure_sample_t,
                options: *const super::session::z_subscriber_options_t,
            ) -> crate::result::ZResult;
            #[cfg(feature = "locality-options-sub")]
            pub fn z_put_options_default(options: *mut z_put_options_t);
            pub fn z_sample_payload(
                sample: *const z_loaned_sample_t,
            ) -> *const super::abi::z_loaned_bytes_t;
            #[cfg(feature = "replay-cache")]
            pub fn z_subscriber_loan(
                subscriber: *const z_owned_subscriber_t,
            ) -> *const z_loaned_subscriber_t;
            pub fn z_subscriber_move(
                subscriber: *mut z_owned_subscriber_t,
            ) -> *mut z_moved_subscriber_t;
            pub fn z_undeclare_subscriber(
                subscriber: *mut z_moved_subscriber_t,
            ) -> crate::result::ZResult;
        }
    }
}

/// The transports of a session, whose closing a transfer endpoint's binding listens for
/// (`crate::connectivity`).
#[cfg(all(
    feature = "transfer-endpoint",
    feature = "publication-fallback",
    feature = "face-send-places",
    feature = "link-peer",
    feature = "connectivity"
))]
pub mod connectivity {
    use core::ffi::c_void;

    /// A loaned transport (pico `z_loaned_transport_t`), only pointed at.
    #[repr(C)]
    pub struct z_loaned_transport_t {
        _opaque: [u8; 0],
    }

    /// A loaned transport event (pico `z_loaned_transport_event_t`), only pointed at.
    #[repr(C)]
    pub struct z_loaned_transport_event_t {
        _opaque: [u8; 0],
    }

    /// An owned transport event closure (pico `z_owned_closure_transport_event_t`), three words
    /// of the core's.
    #[repr(C)]
    pub struct z_owned_closure_transport_event_t {
        _opaque: [*mut c_void; 3],
    }

    /// A moved transport event closure, only pointed at.
    #[repr(C)]
    pub struct z_moved_closure_transport_event_t {
        _opaque: [u8; 0],
    }

    /// An owned transport events listener (pico `z_owned_transport_events_listener_t`), five
    /// words of the core's: the binding keeps one.
    #[repr(C)]
    pub struct z_owned_transport_events_listener_t {
        _opaque: [*mut c_void; 5],
    }

    /// A moved transport events listener, only pointed at.
    #[repr(C)]
    pub struct z_moved_transport_events_listener_t {
        _opaque: [u8; 0],
    }

    /// A transport events listener's options (pico `z_transport_events_listener_options_t`),
    /// only pointed at.
    #[repr(C)]
    pub struct z_transport_events_listener_options_t {
        _opaque: [u8; 0],
    }

    core_imports! {
        extern "C" {
            pub fn z_closure_transport_event(
                closure: *mut z_owned_closure_transport_event_t,
                call: Option<
                    unsafe extern "C" fn(event: *mut z_loaned_transport_event_t, context: *mut c_void),
                >,
                drop: Option<unsafe extern "C" fn(context: *mut c_void)>,
                context: *mut c_void,
            ) -> crate::result::ZResult;
            pub fn z_closure_transport_event_move(
                closure: *mut z_owned_closure_transport_event_t,
            ) -> *mut z_moved_closure_transport_event_t;
            pub fn z_declare_transport_events_listener(
                session: *const super::session::z_loaned_session_t,
                listener: *mut z_owned_transport_events_listener_t,
                callback: *mut z_moved_closure_transport_event_t,
                options: *const z_transport_events_listener_options_t,
            ) -> crate::result::ZResult;
            pub fn z_transport_event_kind(
                event: *const z_loaned_transport_event_t,
            ) -> super::pubsub::z_sample_kind_t;
            pub fn z_transport_event_transport(
                event: *const z_loaned_transport_event_t,
            ) -> *const z_loaned_transport_t;
            pub fn z_transport_events_listener_move(
                listener: *mut z_owned_transport_events_listener_t,
            ) -> *mut z_moved_transport_events_listener_t;
            pub fn z_transport_zid(transport: *const z_loaned_transport_t) -> super::zid::z_id_t;
            pub fn z_undeclare_transport_events_listener(
                listener: *mut z_moved_transport_events_listener_t,
            ) -> crate::result::ZResult;
        }
    }
}

/// The node at the far end of the link a sample came over, which a transfer endpoint's binding
/// receives from (`crate::link_peer`).
#[cfg(all(
    feature = "transfer-endpoint",
    feature = "publication-fallback",
    feature = "face-send-places",
    feature = "link-peer",
    feature = "connectivity"
))]
pub mod link_peer {
    core_imports! {
        extern "C" {
            pub fn zext_sample_get_link_peer(
                sample: *const super::pubsub::z_loaned_sample_t,
                out: *mut super::zid::z_id_t,
            ) -> crate::result::ZResult;
        }
    }
}

/// Where a put goes, which a transfer endpoint's binding states of its own (`crate::locality`).
#[cfg(all(
    feature = "transfer-endpoint",
    feature = "publication-fallback",
    feature = "face-send-places",
    feature = "link-peer",
    feature = "connectivity",
    feature = "locality-options-sub"
))]
pub mod locality {
    /// Other nodes alone (pico `Z_LOCALITY_REMOTE`).
    pub const Z_LOCALITY_REMOTE: core::ffi::c_int =
        wz_session_core::locality::Locality::Remote as core::ffi::c_int;
}

/// The puts that say what became of them (`crate::publication`): the one a transfer endpoint's binding
/// sends each sample by, to one node where the protocol says so, and a publisher's, which puts the
/// pieces of a message (`crate::piece_put`).
#[cfg(any(
    feature = "replay-cache",
    feature = "transfer-sender",
    all(
        feature = "transfer-endpoint",
        feature = "publication-fallback",
        feature = "face-send-places",
        feature = "link-peer",
        feature = "connectivity"
    )
))]
pub mod publication {
    #[cfg(all(
        feature = "transfer-endpoint",
        feature = "publication-fallback",
        feature = "face-send-places",
        feature = "link-peer",
        feature = "connectivity"
    ))]
    pub use super::node_publication::*;

    /// What became of one write (`zext_send_outcome_t`).
    pub type zext_send_outcome_t = u8;
    /// Handed to the links it may reach.
    pub const ZEXT_SEND_SENT: zext_send_outcome_t = 0;
    /// Refused, nothing of it sent.
    #[cfg(feature = "replay-cache")]
    pub const ZEXT_SEND_REFUSED: zext_send_outcome_t = 4;
    /// Taken by some of the links it was made for and not by another.
    pub const ZEXT_SEND_PARTIAL: zext_send_outcome_t = 5;

    /// What became of one write (`zext_send_report_t`), which the core writes before the put
    /// returns.
    #[repr(C)]
    pub struct zext_send_report_t {
        pub struct_size: usize,
        pub outcome: zext_send_outcome_t,
        pub reserved: [u8; core::mem::size_of::<usize>() - 1],
    }

    /// What a write states beside its upstream options (`zext_put_options_t`), one struct for a put
    /// and a publisher's; a member the doors leave at zero states nothing.
    #[repr(C)]
    pub struct zext_put_options_t {
        pub struct_size: usize,
        pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
        pub destination: *const super::zid::z_id_t,
        pub attachment: *mut super::abi::z_moved_bytes_t,
        pub report: *mut zext_send_report_t,
        pub link_report: *mut crate::link_report::zext_link_report_t,
        pub targets: *const super::zid::z_id_t,
        pub target_count: usize,
        /// `links`, `qos` and `retry`.
        pub how_unstated: [u64; 3],
        pub fallback: u8,
        pub targets_mode: u8,
        pub destination_by: u8,
        pub reserved: [u8; 5],
    }

    /// A publisher's put's.
    #[cfg(any(feature = "replay-cache", feature = "transfer-sender"))]
    pub type zext_publisher_put_options_t = zext_put_options_t;

    impl Default for zext_put_options_t {
        /// Nothing stated.
        fn default() -> Self {
            Self {
                struct_size: core::mem::size_of::<Self>(),
                reserved_size: [0; 8 - core::mem::size_of::<usize>()],
                destination: core::ptr::null(),
                attachment: core::ptr::null_mut(),
                report: core::ptr::null_mut(),
                link_report: core::ptr::null_mut(),
                targets: core::ptr::null(),
                target_count: 0,
                how_unstated: [0; 3],
                fallback: 0,
                targets_mode: 0,
                destination_by: 0,
                reserved: [0; 5],
            }
        }
    }

    core_imports! {
        extern "C" {
            #[cfg(any(feature = "replay-cache", feature = "transfer-sender"))]
            pub fn zext_publisher_put(
                publisher: *const super::pubsub::z_loaned_publisher_t,
                payload: *mut super::abi::z_moved_bytes_t,
                options: *const super::pubsub::z_publisher_put_options_t,
                ext: *const zext_publisher_put_options_t,
            ) -> crate::result::ZResult;
        }
    }
}

/// What the binding of a transfer endpoint puts a sample to one node by (`publication`).
#[cfg(all(
    feature = "transfer-endpoint",
    feature = "publication-fallback",
    feature = "face-send-places",
    feature = "link-peer",
    feature = "connectivity"
))]
pub mod node_publication {
    use super::publication::{zext_put_options_t, zext_send_outcome_t};

    /// Held back by its publisher's filter.
    pub const ZEXT_SEND_HELD_BACK: zext_send_outcome_t = 1;
    /// No established link reached who the write was for: nothing was sent.
    pub const ZEXT_SEND_NO_ROUTE: zext_send_outcome_t = 2;
    /// Dropped for congestion.
    pub const ZEXT_SEND_DROPPED: zext_send_outcome_t = 3;

    /// The library chose the node a put goes to itself.
    pub const ZEXT_DESTINATION_BY_LIBRARY: u8 = 1;

    core_imports! {
        extern "C" {
            pub fn zext_put(
                session: *const super::session::z_loaned_session_t,
                keyexpr: *const super::abi::z_loaned_keyexpr_t,
                payload: *mut super::abi::z_moved_bytes_t,
                options: *const super::pubsub::z_put_options_t,
                ext: *const zext_put_options_t,
            ) -> crate::result::ZResult;
        }
    }
}

/// The queryable the replay publisher answers through (`crate::query`).
#[cfg(feature = "replay-cache")]
pub mod query {
    /// A loaned query (pico `z_loaned_query_t`), only pointed at.
    #[repr(C)]
    pub struct z_loaned_query_t {
        _opaque: [u8; 0],
    }

    /// An owned query (pico `z_owned_query_t`): two words of the core's on a target of any width, both
    /// of which the core writes.
    #[repr(C)]
    pub struct z_owned_query_t {
        _opaque: [*mut core::ffi::c_void; 2],
    }

    /// A moved query (pico `z_moved_query_t`), only pointed at.
    #[repr(C)]
    pub struct z_moved_query_t {
        _opaque: [u8; 0],
    }

    /// An owned query closure (pico `z_owned_closure_query_t`), three words of the core's.
    #[repr(C)]
    pub struct z_owned_closure_query_t {
        _opaque: [*mut core::ffi::c_void; 3],
    }

    /// A moved query closure (pico `z_moved_closure_query_t`), only pointed at.
    #[repr(C)]
    pub struct z_moved_closure_query_t {
        _opaque: [u8; 0],
    }

    /// An owned queryable (pico `z_owned_queryable_t`), four words of the core's.
    #[repr(C)]
    pub struct z_owned_queryable_t {
        _opaque: [*mut core::ffi::c_void; 4],
    }

    /// A moved queryable (pico `z_moved_queryable_t`), only pointed at.
    #[repr(C)]
    pub struct z_moved_queryable_t {
        _opaque: [u8; 0],
    }

    /// A queryable's options (pico `z_queryable_options_t`), only pointed at.
    #[repr(C)]
    pub struct z_queryable_options_t {
        _opaque: [u8; 0],
    }

    /// A reply's options (pico `z_query_reply_options_t`), only pointed at.
    #[repr(C)]
    pub struct z_query_reply_options_t {
        _opaque: [u8; 0],
    }

    core_imports! {
        extern "C" {
            pub fn z_closure_query(
                closure: *mut z_owned_closure_query_t,
                call: Option<
                    unsafe extern "C" fn(
                        query: *const z_loaned_query_t,
                        context: *mut core::ffi::c_void,
                    ),
                >,
                drop: Option<unsafe extern "C" fn(context: *mut core::ffi::c_void)>,
                context: *mut core::ffi::c_void,
            ) -> crate::result::ZResult;
            pub fn z_closure_query_move(
                closure: *mut z_owned_closure_query_t,
            ) -> *mut z_moved_closure_query_t;
            pub fn z_declare_queryable(
                session: *const super::session::z_loaned_session_t,
                queryable: *mut z_owned_queryable_t,
                keyexpr: *const super::abi::z_loaned_keyexpr_t,
                callback: *mut z_moved_closure_query_t,
                options: *const z_queryable_options_t,
            ) -> crate::result::ZResult;
            pub fn z_query_keyexpr(
                query: *const z_loaned_query_t,
            ) -> *const super::abi::z_loaned_keyexpr_t;
            pub fn z_query_reply(
                query: *const z_loaned_query_t,
                keyexpr: *const super::abi::z_loaned_keyexpr_t,
                payload: *mut super::abi::z_moved_bytes_t,
                options: *const z_query_reply_options_t,
            ) -> crate::result::ZResult;
            // The doors give no options, so the view states no type of them.
            pub fn z_query_reply_err(
                query: *const z_loaned_query_t,
                payload: *mut super::abi::z_moved_bytes_t,
                options: *const core::ffi::c_void,
            ) -> crate::result::ZResult;
            pub fn z_query_clone(
                dst: *mut z_owned_query_t,
                this_: *const z_loaned_query_t,
            ) -> crate::result::ZResult;
            pub fn z_query_loan(this_: *const z_owned_query_t) -> *const z_loaned_query_t;
            pub fn z_query_move(this_: *mut z_owned_query_t) -> *mut z_moved_query_t;
            pub fn z_query_drop(this_: *mut z_moved_query_t);
            pub fn z_queryable_move(queryable: *mut z_owned_queryable_t) -> *mut z_moved_queryable_t;
            pub fn z_undeclare_queryable(queryable: *mut z_moved_queryable_t)
                -> crate::result::ZResult;
        }
    }
}

/// The token the replay subscriber asks its gets under (`crate::cancellation`).
#[cfg(feature = "replay-cache")]
pub mod cancellation {
    /// An owned cancellation token (pico `z_owned_cancellation_token_t`), two words of the core's.
    #[repr(C)]
    pub struct z_owned_cancellation_token_t {
        _opaque: [*mut core::ffi::c_void; 2],
    }

    /// A loaned cancellation token (pico `z_loaned_cancellation_token_t`), only pointed at.
    #[repr(C)]
    pub struct z_loaned_cancellation_token_t {
        _opaque: [u8; 0],
    }

    /// A moved cancellation token (pico `z_moved_cancellation_token_t`), only pointed at.
    #[repr(C)]
    pub struct z_moved_cancellation_token_t {
        _opaque: [u8; 0],
    }

    core_imports! {
        extern "C" {
            pub fn z_cancellation_token_clone(
                dst: *mut z_owned_cancellation_token_t,
                src: *const z_loaned_cancellation_token_t,
            ) -> crate::result::ZResult;
            pub fn z_cancellation_token_cancel(
                token: *mut z_loaned_cancellation_token_t,
            ) -> crate::result::ZResult;
            pub fn z_cancellation_token_loan(
                token: *const z_owned_cancellation_token_t,
            ) -> *const z_loaned_cancellation_token_t;
            pub fn z_cancellation_token_move(
                token: *mut z_owned_cancellation_token_t,
            ) -> *mut z_moved_cancellation_token_t;
            pub fn z_cancellation_token_drop(token: *mut z_moved_cancellation_token_t);
        }
    }
}

/// The get the replay subscriber asks (`crate::get`).
#[cfg(feature = "replay-cache")]
pub mod get {
    /// `z_query_consolidation_t.mode`: every reply, none merged.
    pub const Z_CONSOLIDATION_MODE_NONE: core::ffi::c_int = 0;
    /// `z_get_options_t.target`: every queryable that matches.
    pub const Z_QUERY_TARGET_ALL: core::ffi::c_int = 1;

    /// A loaned reply (pico `z_loaned_reply_t`), only pointed at.
    #[repr(C)]
    pub struct z_loaned_reply_t {
        _opaque: [u8; 0],
    }

    /// An owned reply closure (pico `z_owned_closure_reply_t`), three words of the core's.
    #[repr(C)]
    pub struct z_owned_closure_reply_t {
        _opaque: [*mut core::ffi::c_void; 3],
    }

    /// A moved reply closure (pico `z_moved_closure_reply_t`), only pointed at.
    #[repr(C)]
    pub struct z_moved_closure_reply_t {
        _opaque: [u8; 0],
    }

    /// A moved encoding (pico `z_moved_encoding_t`), only pointed at.
    #[repr(C)]
    pub struct z_moved_encoding_t {
        _opaque: [u8; 0],
    }

    /// A source info (pico `z_source_info_t`), only pointed at.
    #[cfg(feature = "unstable-api")]
    #[repr(C)]
    pub struct z_source_info_t {
        _opaque: [u8; 0],
    }

    /// The consolidation of a get (pico `z_query_consolidation_t`).
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct z_query_consolidation_t {
        pub mode: core::ffi::c_int,
    }

    /// A get's options (pico `z_get_options_t`), whose fields the replay subscriber sets after
    /// `z_get_options_default`: its layout is the arm's, the unstable API's two fields and the
    /// local queryable's one present as the core's build has them.
    #[repr(C)]
    pub struct z_get_options_t {
        pub payload: *mut super::abi::z_moved_bytes_t,
        pub encoding: *mut z_moved_encoding_t,
        pub consolidation: z_query_consolidation_t,
        pub congestion_control: core::ffi::c_int,
        pub priority: core::ffi::c_int,
        pub is_express: bool,
        #[cfg(feature = "locality-options-query")]
        pub allowed_destination: core::ffi::c_int,
        pub target: core::ffi::c_int,
        pub timeout_ms: u64,
        pub attachment: *mut super::abi::z_moved_bytes_t,
        #[cfg(feature = "unstable-api")]
        pub source_info: *mut z_source_info_t,
        #[cfg(feature = "unstable-api")]
        pub cancellation_token: *mut super::cancellation::z_moved_cancellation_token_t,
        pub accept_replies: core::ffi::c_int,
    }

    core_imports! {
        extern "C" {
            pub fn z_closure_reply(
                closure: *mut z_owned_closure_reply_t,
                call: Option<
                    unsafe extern "C" fn(reply: *mut z_loaned_reply_t, context: *mut core::ffi::c_void),
                >,
                drop: Option<unsafe extern "C" fn(context: *mut core::ffi::c_void)>,
                context: *mut core::ffi::c_void,
            ) -> crate::result::ZResult;
            pub fn z_closure_reply_move(
                closure: *mut z_owned_closure_reply_t,
            ) -> *mut z_moved_closure_reply_t;
            pub fn z_get_options_default(options: *mut z_get_options_t);
            pub fn z_reply_is_ok(reply: *const z_loaned_reply_t) -> bool;
            pub fn z_reply_ok(
                reply: *const z_loaned_reply_t,
            ) -> *const super::pubsub::z_loaned_sample_t;
        }
    }
}

/// The get of the core addressed to one node (`crate::get_end`).
#[cfg(feature = "replay-cache")]
pub mod get_end {
    /// How a get ended (`zext_get_end_t`).
    pub type zext_get_end_t = u8;
    /// Every queryable it reached answered.
    pub const ZEXT_GET_ANSWERED: zext_get_end_t = 0;
    /// Its deadline passed first.
    pub const ZEXT_GET_TIMED_OUT: zext_get_end_t = 1;

    /// A set of the session's links (pico-side `zext_link_set_t`).
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct zext_link_set_t {
        pub slots: u64,
    }

    /// `zext_get`'s options (`zext_get_options_t`), which the replay subscriber sizes, fills
    /// with `zext_get_options_default` and names its publisher's node and where it hears its end in.
    #[repr(C)]
    pub struct zext_get_options_t {
        pub struct_size: usize,
        pub ended:
            Option<unsafe extern "C" fn(end: zext_get_end_t, context: *mut core::ffi::c_void)>,
        pub destination: *const super::zid::z_id_t,
        pub link_report: *mut core::ffi::c_void,
        pub links: zext_link_set_t,
        pub fallback: u8,
        /// Zero.
        pub reserved: [u8; 7],
    }

    core_imports! {
        extern "C" {
            pub fn zext_get(
                session: *const super::session::z_loaned_session_t,
                keyexpr: *const super::abi::z_loaned_keyexpr_t,
                parameters: *const core::ffi::c_char,
                callback: *mut super::get::z_moved_closure_reply_t,
                options: *mut super::get::z_get_options_t,
                ext: *const zext_get_options_t,
            ) -> crate::result::ZResult;
            pub fn zext_get_options_default(options: *mut zext_get_options_t);
        }
    }
}

/// What the peers of a session declare, which the replay subscriber listens to
/// (`crate::decl_watch`, the declaration listener).
#[cfg(feature = "replay-cache")]
pub mod decl_watch {
    /// `kind` of an event: the peer declared the entity.
    pub const ZEXT_DECLARATION_DECLARED: u8 = 0;
    /// `kind` of an event: the peer retracted the entity.
    pub const ZEXT_DECLARATION_UNDECLARED: u8 = 1;
    /// `kind` of an event: the listener lost events, `id` of them.
    pub const ZEXT_DECLARATION_LOST: u8 = 3;
    /// `phase` of an event: a declaration the peer held when the listener was declared.
    pub const ZEXT_DECLARATION_PHASE_INITIAL: u8 = 1;
    /// `entity` of a listener and an event: a queryable (`zext_entity_kind_t`).
    pub const ZEXT_ENTITY_QUERYABLE: u8 = 2;

    /// One declaration or retraction a listener is told (`zext_declaration_event_t`).
    #[repr(C)]
    #[derive(Debug, Clone, Copy)]
    pub struct zext_declaration_event_t {
        pub struct_size: usize,
        pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
        pub keyexpr: *const core::ffi::c_char,
        pub keyexpr_len: usize,
        pub id: u64,
        pub node: super::zid::z_id_t,
        pub kind: u8,
        pub entity: u8,
        pub phase: u8,
        /// Zero.
        pub reserved: [u8; 5],
    }

    /// The call of a declaration closure: the event, then the context.
    pub type zext_closure_declaration_event_callback_t = Option<
        unsafe extern "C" fn(
            event: *const zext_declaration_event_t,
            context: *mut core::ffi::c_void,
        ),
    >;

    /// An owned declaration closure (`zext_owned_closure_declaration_event_t`).
    #[repr(C)]
    pub struct zext_owned_closure_declaration_event_t {
        pub context: *mut core::ffi::c_void,
        pub call: zext_closure_declaration_event_callback_t,
        pub drop: Option<unsafe extern "C" fn(context: *mut core::ffi::c_void)>,
    }

    /// A moved declaration closure (`zext_moved_closure_declaration_event_t`).
    #[repr(C)]
    pub struct zext_moved_closure_declaration_event_t {
        pub _this: zext_owned_closure_declaration_event_t,
    }

    /// An owned listener (`zext_owned_declaration_listener_t`).
    #[repr(C)]
    pub struct zext_owned_declaration_listener_t {
        pub _handle: *mut core::ffi::c_void,
        pub _row: [*mut core::ffi::c_void; 2],
    }

    /// How a listener is declared (`zext_declaration_listener_options_t`).
    #[repr(C)]
    pub struct zext_declaration_listener_options_t {
        pub struct_size: usize,
        pub keyexpr: *const super::abi::z_loaned_keyexpr_t,
    }

    /// A moved listener (`zext_moved_declaration_listener_t`).
    #[repr(C)]
    pub struct zext_moved_declaration_listener_t {
        pub _this: zext_owned_declaration_listener_t,
    }

    core_imports! {
        extern "C" {
            pub fn zext_declare_declaration_listener(
                session: *const super::session::z_loaned_session_t,
                listener: *mut zext_owned_declaration_listener_t,
                entity: u8,
                callback: *mut zext_moved_closure_declaration_event_t,
                options: *const zext_declaration_listener_options_t,
            ) -> crate::result::ZResult;
            pub fn zext_undeclare_declaration_listener(
                listener: *mut zext_moved_declaration_listener_t,
            );
            pub fn zext_closure_declaration_event(
                closure: *mut zext_owned_closure_declaration_event_t,
                call: zext_closure_declaration_event_callback_t,
                drop: Option<unsafe extern "C" fn(context: *mut core::ffi::c_void)>,
                context: *mut core::ffi::c_void,
            ) -> crate::result::ZResult;
            pub fn zext_closure_declaration_event_move(
                closure: *mut zext_owned_closure_declaration_event_t,
            ) -> *mut zext_moved_closure_declaration_event_t;
        }
    }
}

/// The closures the doors take from the program (`crate::closures`, `zext/handles.h`): each
/// event of no size here, the closure's three words, and the core's doors around it, through which
/// a door calls the program and ends the closure.
#[cfg(any(feature = "replay-cache", feature = "transfer-receiver"))]
pub mod closures {
    use core::ffi::c_void;

    /// The program's `drop(context)` of a closure.
    pub type DropCallback = Option<unsafe extern "C" fn(context: *mut c_void)>;

    /// The bytes of a sample the core states (`REPLAY_SAMPLE_BYTES`).
    #[cfg(feature = "replay-cache")]
    pub const REPLAY_SAMPLE_BYTES: usize = 5 * core::mem::size_of::<usize>() + 16;
    /// The alignment of a sample the core states (`REPLAY_SAMPLE_ALIGN`).
    #[cfg(feature = "replay-cache")]
    pub const REPLAY_SAMPLE_ALIGN: usize = core::mem::align_of::<usize>();

    /// A sample a replay subscriber hands on (`zext_replay_sample_t`), storage of the core's
    /// size: the door builds the sample whole and hands the program a pointer to it.
    #[cfg(feature = "replay-cache")]
    #[repr(C)]
    pub struct zext_replay_sample_t {
        _opaque: [usize; REPLAY_SAMPLE_BYTES / core::mem::size_of::<usize>()],
    }

    #[cfg(feature = "replay-cache")]
    const _: () = assert!(
        core::mem::size_of::<zext_replay_sample_t>() == REPLAY_SAMPLE_BYTES
            && core::mem::align_of::<zext_replay_sample_t>() == REPLAY_SAMPLE_ALIGN
    );

    /// The program's call: the event, then its context.
    #[cfg(feature = "replay-cache")]
    pub type zext_closure_replay_sample_callback_t =
        Option<unsafe extern "C" fn(event: *const zext_replay_sample_t, context: *mut c_void)>;

    /// An owned closure, the three words of every closure: as the program's storage, and as the
    /// doors' tests build one.
    #[cfg(feature = "replay-cache")]
    #[repr(C)]
    pub struct zext_owned_closure_replay_sample_t {
        pub context: *mut c_void,
        pub call: zext_closure_replay_sample_callback_t,
        pub drop: DropCallback,
    }

    /// A loaned closure, only pointed at.
    #[cfg(feature = "replay-cache")]
    #[repr(C)]
    pub struct zext_loaned_closure_replay_sample_t {
        _opaque: [u8; 0],
    }

    /// A moved closure: the owned one it was moved from, which a door takes.
    #[cfg(feature = "replay-cache")]
    #[repr(C)]
    pub struct zext_moved_closure_replay_sample_t {
        pub _this: zext_owned_closure_replay_sample_t,
    }

    /// The bytes of a transfer the core states (`TRANSFER_EVENT_BYTES`).
    #[cfg(feature = "transfer-receiver")]
    pub const TRANSFER_EVENT_BYTES: usize = 4 * core::mem::size_of::<usize>() + 24;
    /// The alignment of a transfer the core states (`TRANSFER_EVENT_ALIGN`).
    #[cfg(feature = "transfer-receiver")]
    pub const TRANSFER_EVENT_ALIGN: usize = core::mem::align_of::<u64>();

    /// A transfer a transfer receiver tells (`zext_transfer_event_t`), storage of the core's size:
    /// the door builds the event whole and hands the program a pointer to it. Words of 64 bits,
    /// the alignment of its numbers on every target.
    #[cfg(feature = "transfer-receiver")]
    #[repr(C)]
    pub struct zext_transfer_event_t {
        _opaque: [u64; TRANSFER_EVENT_BYTES / 8],
    }

    #[cfg(feature = "transfer-receiver")]
    const _: () = assert!(
        core::mem::size_of::<zext_transfer_event_t>() == TRANSFER_EVENT_BYTES
            && core::mem::align_of::<zext_transfer_event_t>() == TRANSFER_EVENT_ALIGN
    );

    /// The program's call: the event, then its context.
    #[cfg(feature = "transfer-receiver")]
    pub type zext_closure_transfer_callback_t =
        Option<unsafe extern "C" fn(event: *const zext_transfer_event_t, context: *mut c_void)>;

    /// An owned closure, the three words of every closure: as the program's storage, and as the
    /// doors' tests build one.
    #[cfg(feature = "transfer-receiver")]
    #[repr(C)]
    pub struct zext_owned_closure_transfer_t {
        pub context: *mut c_void,
        pub call: zext_closure_transfer_callback_t,
        pub drop: DropCallback,
    }

    /// A loaned closure, only pointed at.
    #[cfg(feature = "transfer-receiver")]
    #[repr(C)]
    pub struct zext_loaned_closure_transfer_t {
        _opaque: [u8; 0],
    }

    /// A moved closure: the owned one it was moved from, which a door takes.
    #[cfg(feature = "transfer-receiver")]
    #[repr(C)]
    pub struct zext_moved_closure_transfer_t {
        pub _this: zext_owned_closure_transfer_t,
    }

    core_imports! {
        extern "C" {
            #[cfg(feature = "replay-cache")]
            pub fn zext_closure_replay_sample(
                closure: *mut zext_owned_closure_replay_sample_t,
                call: zext_closure_replay_sample_callback_t,
                drop: DropCallback,
                context: *mut c_void,
            ) -> crate::result::ZResult;
            #[cfg(feature = "replay-cache")]
            pub fn zext_closure_replay_sample_call(
                closure: *const zext_loaned_closure_replay_sample_t,
                event: *const zext_replay_sample_t,
            );
            #[cfg(feature = "replay-cache")]
            pub fn zext_closure_replay_sample_loan(
                closure: *const zext_owned_closure_replay_sample_t,
            ) -> *const zext_loaned_closure_replay_sample_t;
            #[cfg(feature = "replay-cache")]
            pub fn zext_closure_replay_sample_move(
                closure: *mut zext_owned_closure_replay_sample_t,
            ) -> *mut zext_moved_closure_replay_sample_t;
            #[cfg(feature = "replay-cache")]
            pub fn zext_closure_replay_sample_drop(closure: *mut zext_moved_closure_replay_sample_t);
            #[cfg(feature = "replay-cache")]
            pub fn zext_internal_closure_replay_sample_null(
                closure: *mut zext_owned_closure_replay_sample_t,
            );
            #[cfg(feature = "replay-cache")]
            pub fn zext_internal_closure_replay_sample_check(
                closure: *const zext_owned_closure_replay_sample_t,
            ) -> bool;
            #[cfg(feature = "transfer-receiver")]
            pub fn zext_closure_transfer(
                closure: *mut zext_owned_closure_transfer_t,
                call: zext_closure_transfer_callback_t,
                drop: DropCallback,
                context: *mut c_void,
            ) -> crate::result::ZResult;
            #[cfg(feature = "transfer-receiver")]
            pub fn zext_closure_transfer_call(
                closure: *const zext_loaned_closure_transfer_t,
                event: *const zext_transfer_event_t,
            );
            #[cfg(feature = "transfer-receiver")]
            pub fn zext_closure_transfer_loan(
                closure: *const zext_owned_closure_transfer_t,
            ) -> *const zext_loaned_closure_transfer_t;
            #[cfg(feature = "transfer-receiver")]
            pub fn zext_closure_transfer_move(
                closure: *mut zext_owned_closure_transfer_t,
            ) -> *mut zext_moved_closure_transfer_t;
            #[cfg(feature = "transfer-receiver")]
            pub fn zext_closure_transfer_drop(closure: *mut zext_moved_closure_transfer_t);
            #[cfg(feature = "transfer-receiver")]
            pub fn zext_internal_closure_transfer_null(closure: *mut zext_owned_closure_transfer_t);
            #[cfg(feature = "transfer-receiver")]
            pub fn zext_internal_closure_transfer_check(
                closure: *const zext_owned_closure_transfer_t,
            ) -> bool;
        }
    }
}

/// The stream supervisor the message catalog adds its rows to (`crate::stream_supervision`,
/// `zext/e2e.h`): the core's, only pointed at.
#[cfg(all(feature = "e2e-supervision", feature = "message-catalog"))]
pub mod stream_supervision {
    /// A loaned supervisor, only pointed at.
    #[repr(C)]
    pub struct zext_loaned_stream_supervisor_t {
        _opaque: [u8; 0],
    }

    core_imports! {
        extern "C" {
            pub fn zext_stream_supervisor_add(
                this_: *mut zext_loaned_stream_supervisor_t,
                period_ms: u32,
                factor: u16,
                sender: u32,
                awaited: bool,
                out_stream: *mut u32,
            ) -> crate::result::ZResult;
        }
    }
}

/// The program's time base, which the replay and transfer doors hold and read
/// (`crate::time_base`, `zext/handles.h` and `zext/node.h`).
#[cfg(feature = "time-base")]
pub mod time_base {
    use core::ffi::c_void;

    /// The calls a program supplies (`zext_time_base_t`), as the doors' tests build them.
    #[repr(C)]
    pub struct zext_time_base_t {
        pub struct_size: usize,
        pub context: *mut c_void,
        pub now_ns: Option<unsafe extern "C" fn(context: *mut c_void) -> u64>,
        pub drop: Option<unsafe extern "C" fn(context: *mut c_void)>,
    }

    /// An owned time base, one word of the core's: a door keeps its hold of one.
    #[repr(C)]
    pub struct zext_owned_time_base_t {
        _opaque: [*mut c_void; 1],
    }

    /// A loaned time base, only pointed at.
    #[repr(C)]
    pub struct zext_loaned_time_base_t {
        _opaque: [u8; 0],
    }

    /// A moved time base, only pointed at.
    #[repr(C)]
    pub struct zext_moved_time_base_t {
        _opaque: [u8; 0],
    }

    core_imports! {
        extern "C" {
            pub fn zext_time_base_storage_size(out: *mut usize) -> crate::result::ZResult;
            pub fn zext_time_base_new_in(
                this_: *mut zext_owned_time_base_t,
                storage: *mut c_void,
                len: usize,
                time_base: *const zext_time_base_t,
            ) -> crate::result::ZResult;
            pub fn zext_time_base_loan(
                this_: *const zext_owned_time_base_t,
            ) -> *const zext_loaned_time_base_t;
            pub fn zext_time_base_move(
                this_: *mut zext_owned_time_base_t,
            ) -> *mut zext_moved_time_base_t;
            pub fn zext_time_base_drop(this_: *mut zext_moved_time_base_t);
        }
    }
}
