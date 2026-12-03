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
//! defined: a function is an import, and a type is one the core writes and reads, the program's
//! storage of the core's size. A type the doors only point at is a type of no size here, and a
//! type they allocate, or keep a copy of as a C program copies the struct its header declares, is
//! as many words as the core's, so the doors hold the core's values as the program does and never
//! look inside them; the fields of a type are declared only where the doors read or write them, as
//! the C header declares them. A copy of a type of no size holds nothing, and a pointer to it
//! points into the door's own memory, which the core then reads as its value: the extension arm of
//! `scripts/lib/layer_direction_gate.py` refuses a door that holds one by value.
//!
//! Each block of imports names the core library it imports from on Windows, where a DLL resolves
//! its imports when it is linked: `raw-dylib`, so the import is made from the DLL's name and needs
//! no import library, and by the undecorated name on 32-bit Windows, which is how the core exports
//! its C functions there. Elsewhere the build script names the core (`build.rs`). In the core's
//! tests (`cfg(test)`) no block names a library: the imports resolve to the core's own exports in
//! the test executable.
//!
//! The core's own tests compile this file against the core
//! (`crates/wz-capi-pico/src/additional_view_tests.rs`) and hold each declaration to the core's:
//! the size, alignment and field offsets of each type, the value of each constant and the
//! signature of each function. A declaration that drifts from the core fails there, in the core's
//! own build, and not in a program.

/// Types of the core's values (`crate::abi`).
pub mod abi {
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

    /// A subscriber's options (pico `z_subscriber_options_t`), only pointed at.
    #[repr(C)]
    pub struct z_subscriber_options_t {
        _opaque: [u8; 0],
    }
}

/// The payloads and strings the doors make and read (`crate::bytes`).
pub mod bytes {
    #[cfg_attr(
        all(not(test), windows, target_arch = "x86"),
        link(
            name = "wz_capi_pico",
            kind = "raw-dylib",
            import_name_type = "undecorated"
        )
    )]
    #[cfg_attr(
        all(not(test), windows, not(target_arch = "x86")),
        link(name = "wz_capi_pico", kind = "raw-dylib")
    )]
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
        pub fn z_string_data(
            string: *const super::abi::z_loaned_string_t,
        ) -> *const core::ffi::c_char;
        pub fn z_string_len(string: *const super::abi::z_loaned_string_t) -> usize;
    }
}

/// The key expressions the doors make and read (`crate::keyexpr`).
pub mod keyexpr {
    #[cfg_attr(
        all(not(test), windows, target_arch = "x86"),
        link(
            name = "wz_capi_pico",
            kind = "raw-dylib",
            import_name_type = "undecorated"
        )
    )]
    #[cfg_attr(
        all(not(test), windows, not(target_arch = "x86")),
        link(name = "wz_capi_pico", kind = "raw-dylib")
    )]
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

/// The versioned extension interface (`crate::ext_interface`).
pub mod ext_interface {
    /// The major version of the interface these doors were written against.
    pub const ZEXT_INTERFACE_MAJOR: u16 = 1;
    /// The minor version of the interface these doors were written against.
    pub const ZEXT_INTERFACE_MINOR: u16 = 6;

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
        pub reserved: u32,
    }

    /// What the core says of a session (`zext_session_facts_t`).
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct zext_session_facts_t {
        pub struct_size: usize,
        pub closed: bool,
        pub replay_reply_shape: zext_replay_shape_kind_t,
        pub replay_serve_holds_sends: bool,
        pub replay_live_before_answer: zext_replay_live_t,
        pub targeted_query: bool,
        pub reserved: [u8; 3],
        pub querier_max_pending_queries: usize,
        pub replay_depth_max: usize,
        pub outbound_key_canon: bool,
        pub reserved_tail: [u8; 7],
    }

    /// What the core says of the process's runtime (`zext_runtime_facts_t`).
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct zext_runtime_facts_t {
        pub struct_size: usize,
        pub message_catalog_entries: usize,
        pub e2e_supervised_streams: usize,
    }

    #[cfg_attr(
        all(not(test), windows, target_arch = "x86"),
        link(
            name = "wz_capi_pico",
            kind = "raw-dylib",
            import_name_type = "undecorated"
        )
    )]
    #[cfg_attr(
        all(not(test), windows, not(target_arch = "x86")),
        link(name = "wz_capi_pico", kind = "raw-dylib")
    )]
    extern "C" {
        pub fn zext_interface_version(out: *mut zext_interface_version_t)
            -> crate::result::ZResult;
        pub fn zext_interface_major_1() -> u16;
        #[cfg(feature = "query")]
        pub fn zext_interface_session_facts(
            session: *const super::session::z_loaned_session_t,
            out: *mut zext_session_facts_t,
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
        #[cfg(feature = "replay-cache")]
        pub fn zext_interface_declare_history_queryable(
            session: *const super::session::z_loaned_session_t,
            queryable: *mut super::query::z_owned_queryable_t,
            keyexpr: *const super::abi::z_loaned_keyexpr_t,
            callback: *mut super::query::z_moved_closure_query_t,
            options: *const super::query::z_queryable_options_t,
        ) -> crate::result::ZResult;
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

    #[cfg_attr(
        all(not(test), windows, target_arch = "x86"),
        link(
            name = "wz_capi_pico",
            kind = "raw-dylib",
            import_name_type = "undecorated"
        )
    )]
    #[cfg_attr(
        all(not(test), windows, not(target_arch = "x86")),
        link(name = "wz_capi_pico", kind = "raw-dylib")
    )]
    extern "C" {
        pub fn zext_event_emit(
            level: u8,
            source: u16,
            args: *const u64,
            arg_count: usize,
        ) -> crate::result::ZResult;
    }
}

/// The ids of the peers of a session (`crate::zid`).
#[cfg(feature = "replay-cache")]
pub mod zid {
    /// The bytes of a zenoh id.
    pub const Z_ID_SIZE: usize = 16;

    /// A zenoh id (pico `z_id_t`).
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct z_id_t {
        pub id: [u8; Z_ID_SIZE],
    }
}

/// The publisher and the subscriber the replay doors drive, and the publisher the transfer sender
/// puts on (`crate::pubsub`).
#[cfg(any(feature = "replay-cache", feature = "transfer-sender"))]
pub mod pubsub {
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

    /// A moved subscriber (pico `z_moved_subscriber_t`), only pointed at.
    #[repr(C)]
    pub struct z_moved_subscriber_t {
        _opaque: [u8; 0],
    }

    #[cfg_attr(
        all(not(test), windows, target_arch = "x86"),
        link(
            name = "wz_capi_pico",
            kind = "raw-dylib",
            import_name_type = "undecorated"
        )
    )]
    #[cfg_attr(
        all(not(test), windows, not(target_arch = "x86")),
        link(name = "wz_capi_pico", kind = "raw-dylib")
    )]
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
        pub fn z_publisher_put(
            publisher: *const z_loaned_publisher_t,
            payload: *mut super::abi::z_moved_bytes_t,
            options: *const z_publisher_put_options_t,
        ) -> crate::result::ZResult;
        pub fn z_sample_payload(
            sample: *const z_loaned_sample_t,
        ) -> *const super::abi::z_loaned_bytes_t;
        pub fn z_subscriber_move(
            subscriber: *mut z_owned_subscriber_t,
        ) -> *mut z_moved_subscriber_t;
        pub fn z_undeclare_subscriber(
            subscriber: *mut z_moved_subscriber_t,
        ) -> crate::result::ZResult;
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

    #[cfg_attr(
        all(not(test), windows, target_arch = "x86"),
        link(
            name = "wz_capi_pico",
            kind = "raw-dylib",
            import_name_type = "undecorated"
        )
    )]
    #[cfg_attr(
        all(not(test), windows, not(target_arch = "x86")),
        link(name = "wz_capi_pico", kind = "raw-dylib")
    )]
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
        pub fn z_queryable_move(queryable: *mut z_owned_queryable_t) -> *mut z_moved_queryable_t;
        pub fn z_undeclare_queryable(queryable: *mut z_moved_queryable_t)
            -> crate::result::ZResult;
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

    /// A moved cancellation token (pico `z_moved_cancellation_token_t`), only pointed at.
    #[cfg(feature = "unstable-api")]
    #[repr(C)]
    pub struct z_moved_cancellation_token_t {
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
        #[cfg(feature = "local-queryable")]
        pub allowed_destination: core::ffi::c_int,
        pub target: core::ffi::c_int,
        pub timeout_ms: u64,
        pub attachment: *mut super::abi::z_moved_bytes_t,
        #[cfg(feature = "unstable-api")]
        pub source_info: *mut z_source_info_t,
        #[cfg(feature = "unstable-api")]
        pub cancellation_token: *mut z_moved_cancellation_token_t,
        pub accept_replies: core::ffi::c_int,
    }

    #[cfg_attr(
        all(not(test), windows, target_arch = "x86"),
        link(
            name = "wz_capi_pico",
            kind = "raw-dylib",
            import_name_type = "undecorated"
        )
    )]
    #[cfg_attr(
        all(not(test), windows, not(target_arch = "x86")),
        link(name = "wz_capi_pico", kind = "raw-dylib")
    )]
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
        pub fn z_get(
            session: *const super::session::z_loaned_session_t,
            keyexpr: *const super::abi::z_loaned_keyexpr_t,
            parameters: *const core::ffi::c_char,
            callback: *mut z_moved_closure_reply_t,
            options: *mut z_get_options_t,
        ) -> crate::result::ZResult;
        pub fn z_get_options_default(options: *mut z_get_options_t);
        pub fn z_reply_is_ok(reply: *const z_loaned_reply_t) -> bool;
        pub fn z_reply_ok(
            reply: *const z_loaned_reply_t,
        ) -> *const super::pubsub::z_loaned_sample_t;
    }
}

/// The get of the core addressed to one node (`crate::get_end`).
#[cfg(feature = "replay-cache")]
pub mod get_end {
    /// A set of the session's links (pico-side `zext_link_set_t`).
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct zext_link_set_t {
        pub slots: u64,
    }

    /// `zext_get`'s options (`zext_get_options_t`), which the replay subscriber sizes, fills
    /// with `zext_get_options_default` and names its publisher's node in.
    #[repr(C)]
    pub struct zext_get_options_t {
        pub struct_size: usize,
        pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
        pub links: zext_link_set_t,
        pub ended: Option<unsafe extern "C" fn(end: u8, context: *mut core::ffi::c_void)>,
        pub destination: *const super::zid::z_id_t,
        pub fallback: u8,
        pub reserved: [u8; 7],
    }

    #[cfg_attr(
        all(not(test), windows, target_arch = "x86"),
        link(
            name = "wz_capi_pico",
            kind = "raw-dylib",
            import_name_type = "undecorated"
        )
    )]
    #[cfg_attr(
        all(not(test), windows, not(target_arch = "x86")),
        link(name = "wz_capi_pico", kind = "raw-dylib")
    )]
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
    /// `entity` of a listener and an event: a queryable (`zext_entity_kind_t`).
    pub const ZEXT_ENTITY_QUERYABLE: u8 = 2;

    /// One declaration or retraction a listener is told (`zext_declaration_event_t`).
    #[repr(C)]
    #[derive(Debug, Clone, Copy)]
    pub struct zext_declaration_event_t {
        pub struct_size: usize,
        pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
        pub kind: u8,
        pub entity: u8,
        pub zid_len: u8,
        pub reserved: [u8; 5],
        pub id: u64,
        pub keyexpr: *const core::ffi::c_char,
        pub keyexpr_len: usize,
        pub zid: [u8; wz_session_core::session_zid::ZID_MAX],
        pub phase: u8,
        pub reserved_tail: [u8; 7],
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

    #[cfg_attr(
        all(not(test), windows, target_arch = "x86"),
        link(
            name = "wz_capi_pico",
            kind = "raw-dylib",
            import_name_type = "undecorated"
        )
    )]
    #[cfg_attr(
        all(not(test), windows, not(target_arch = "x86")),
        link(name = "wz_capi_pico", kind = "raw-dylib")
    )]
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

/// The closures the doors take from the program (`crate::closures`, `zext/handles.h`): each
/// event of no size here, the closure's three words, and the core's doors around it, through which
/// a door calls the program and ends the closure.
#[cfg(any(
    feature = "e2e-supervision",
    feature = "replay-cache",
    feature = "transfer-receiver"
))]
pub mod closures {
    use core::ffi::c_void;

    /// The program's `drop(context)` of a closure.
    pub type DropCallback = Option<unsafe extern "C" fn(context: *mut c_void)>;

    /// The bytes of a loss the core states (`STREAM_LOSS_BYTES`).
    #[cfg(feature = "e2e-supervision")]
    pub const STREAM_LOSS_BYTES: usize = 4 * core::mem::size_of::<usize>() + 8;
    /// The alignment of a loss the core states (`STREAM_LOSS_ALIGN`).
    #[cfg(feature = "e2e-supervision")]
    pub const STREAM_LOSS_ALIGN: usize = core::mem::align_of::<usize>();

    /// A loss a stream supervisor tells (`zext_stream_loss_t`), storage of the core's size:
    /// the door builds the loss whole and hands the program a pointer to it.
    #[cfg(feature = "e2e-supervision")]
    #[repr(C)]
    pub struct zext_stream_loss_t {
        _opaque: [usize; STREAM_LOSS_BYTES / core::mem::size_of::<usize>()],
    }

    #[cfg(feature = "e2e-supervision")]
    const _: () = assert!(
        core::mem::size_of::<zext_stream_loss_t>() == STREAM_LOSS_BYTES
            && core::mem::align_of::<zext_stream_loss_t>() == STREAM_LOSS_ALIGN
    );

    /// The program's call: the event, then its context.
    #[cfg(feature = "e2e-supervision")]
    pub type zext_closure_stream_loss_callback_t =
        Option<unsafe extern "C" fn(event: *const zext_stream_loss_t, context: *mut c_void)>;

    /// An owned closure, the three words of every closure: as the program's storage, and as the
    /// doors' tests build one.
    #[cfg(feature = "e2e-supervision")]
    #[repr(C)]
    pub struct zext_owned_closure_stream_loss_t {
        pub context: *mut c_void,
        pub call: zext_closure_stream_loss_callback_t,
        pub drop: DropCallback,
    }

    /// A loaned closure, only pointed at.
    #[cfg(feature = "e2e-supervision")]
    #[repr(C)]
    pub struct zext_loaned_closure_stream_loss_t {
        _opaque: [u8; 0],
    }

    /// A moved closure: the owned one it was moved from, which a door takes.
    #[cfg(feature = "e2e-supervision")]
    #[repr(C)]
    pub struct zext_moved_closure_stream_loss_t {
        pub _this: zext_owned_closure_stream_loss_t,
    }

    /// The bytes of a sample the core states (`REPLAY_SAMPLE_BYTES`).
    #[cfg(feature = "replay-cache")]
    pub const REPLAY_SAMPLE_BYTES: usize = 4 * core::mem::size_of::<usize>() + 104;
    /// The alignment of a sample the core states (`REPLAY_SAMPLE_ALIGN`).
    #[cfg(feature = "replay-cache")]
    pub const REPLAY_SAMPLE_ALIGN: usize = core::mem::align_of::<u64>();

    /// A sample a replay subscriber hands on (`zext_replay_sample_t`), storage of the core's
    /// size: the door builds the sample whole and hands the program a pointer to it. Words of 64
    /// bits, the alignment of the verdict's counters on every target.
    #[cfg(feature = "replay-cache")]
    #[repr(C)]
    pub struct zext_replay_sample_t {
        _opaque: [u64; REPLAY_SAMPLE_BYTES / 8],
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

    #[cfg_attr(
        all(not(test), windows, target_arch = "x86"),
        link(
            name = "wz_capi_pico",
            kind = "raw-dylib",
            import_name_type = "undecorated"
        )
    )]
    #[cfg_attr(
        all(not(test), windows, not(target_arch = "x86")),
        link(name = "wz_capi_pico", kind = "raw-dylib")
    )]
    extern "C" {
        #[cfg(feature = "e2e-supervision")]
        pub fn zext_closure_stream_loss(
            closure: *mut zext_owned_closure_stream_loss_t,
            call: zext_closure_stream_loss_callback_t,
            drop: DropCallback,
            context: *mut c_void,
        ) -> crate::result::ZResult;
        #[cfg(feature = "e2e-supervision")]
        pub fn zext_closure_stream_loss_call(
            closure: *const zext_loaned_closure_stream_loss_t,
            event: *const zext_stream_loss_t,
        );
        #[cfg(feature = "e2e-supervision")]
        pub fn zext_closure_stream_loss_loan(
            closure: *const zext_owned_closure_stream_loss_t,
        ) -> *const zext_loaned_closure_stream_loss_t;
        #[cfg(feature = "e2e-supervision")]
        pub fn zext_closure_stream_loss_move(
            closure: *mut zext_owned_closure_stream_loss_t,
        ) -> *mut zext_moved_closure_stream_loss_t;
        #[cfg(feature = "e2e-supervision")]
        pub fn zext_closure_stream_loss_drop(closure: *mut zext_moved_closure_stream_loss_t);
        #[cfg(feature = "e2e-supervision")]
        pub fn zext_internal_closure_stream_loss_null(
            closure: *mut zext_owned_closure_stream_loss_t,
        );
        #[cfg(feature = "e2e-supervision")]
        pub fn zext_internal_closure_stream_loss_check(
            closure: *const zext_owned_closure_stream_loss_t,
        ) -> bool;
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

/// The program's time base, which the supervision and replay doors hold and read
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

    #[cfg_attr(
        all(not(test), windows, target_arch = "x86"),
        link(
            name = "wz_capi_pico",
            kind = "raw-dylib",
            import_name_type = "undecorated"
        )
    )]
    #[cfg_attr(
        all(not(test), windows, not(target_arch = "x86")),
        link(name = "wz_capi_pico", kind = "raw-dylib")
    )]
    extern "C" {
        pub fn zext_time_base_new(
            this_: *mut zext_owned_time_base_t,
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
