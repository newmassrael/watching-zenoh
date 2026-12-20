// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The pico C library as a C program links it: the shared object [`wz_capi_pico_cdylib`] finds,
//! opened by name, its exports called through the C ABI. The same exports of another library of
//! that ABI, the real zenoh-pico one, are reached the same way ([`PicoLib::open_at`]).
//!
//! The files here hold the library to what a C consumer sees, so they reach it through the same
//! artifact rather than through the ABI crate's rlib: the rlib's exports would sit beside the real
//! zenoh-pico ones this crate links, and its cooperative engine cannot share a build graph with the
//! harness's own runtime. Opened `RTLD_LOCAL`, the library resolves its own names, not this
//! process's.

use std::ffi::{c_char, c_void};
use std::path::Path;

use libloading::os::unix::{Library as UnixLibrary, RTLD_LOCAL, RTLD_NOW};
use libloading::Library;
use wz_integration_tests::common::wz_capi_pico_cdylib;

/// pico's `Z_CONFIG_CONNECT_KEY`.
pub(crate) const Z_CONFIG_CONNECT_KEY: u8 = 0x41;
/// pico's `Z_CONFIG_LISTEN_KEY`.
pub(crate) const Z_CONFIG_LISTEN_KEY: u8 = 0x42;
/// pico's `Z_OK`.
pub(crate) const Z_OK: i8 = 0;

/// An owned or view value of the C API, as a C program allocates one: zeroed storage the library
/// writes, larger and at least as aligned as any such value the library has.
#[repr(C, align(16))]
pub(crate) struct Slot([u8; 1024]);

impl Slot {
    pub(crate) fn zeroed() -> Self {
        Self([0; 1024])
    }

    pub(crate) fn ptr(&mut self) -> *mut c_void {
        self.0.as_mut_ptr().cast()
    }

    pub(crate) fn as_const(&self) -> *const c_void {
        self.0.as_ptr().cast()
    }
}

/// pico's `z_matching_status_t`.
#[repr(C)]
pub(crate) struct MatchingStatus {
    pub(crate) matching: bool,
}

/// A loaned or moved value: the pointer the library hands back.
pub(crate) type Handle = *mut c_void;

/// The exports these files call, resolved once from the opened library.
pub(crate) struct PicoLib {
    _lib: Library,
    pub(crate) z_config_default: unsafe extern "C" fn(Handle) -> i8,
    pub(crate) z_config_loan_mut: unsafe extern "C" fn(Handle) -> Handle,
    pub(crate) z_config_move: unsafe extern "C" fn(Handle) -> Handle,
    pub(crate) zp_config_insert: unsafe extern "C" fn(Handle, u8, *const c_char) -> i8,
    pub(crate) z_open: unsafe extern "C" fn(Handle, Handle, *const c_void) -> i8,
    pub(crate) z_session_loan: unsafe extern "C" fn(*const c_void) -> Handle,
    pub(crate) z_session_loan_mut: unsafe extern "C" fn(Handle) -> Handle,
    pub(crate) z_session_move: unsafe extern "C" fn(Handle) -> Handle,
    pub(crate) z_close: unsafe extern "C" fn(Handle, *const c_void) -> i8,
    pub(crate) z_session_drop: unsafe extern "C" fn(Handle),
    pub(crate) z_view_keyexpr_from_str: unsafe extern "C" fn(Handle, *const c_char) -> i8,
    pub(crate) z_view_keyexpr_from_str_unchecked: unsafe extern "C" fn(Handle, *const c_char),
    pub(crate) z_view_keyexpr_loan: unsafe extern "C" fn(*const c_void) -> Handle,
    pub(crate) z_bytes_copy_from_buf: unsafe extern "C" fn(Handle, *const u8, usize) -> i8,
    pub(crate) z_bytes_move: unsafe extern "C" fn(Handle) -> Handle,
    pub(crate) z_put: unsafe extern "C" fn(Handle, Handle, Handle, *const c_void) -> i8,
    pub(crate) z_declare_publisher:
        unsafe extern "C" fn(Handle, Handle, Handle, *const c_void) -> i8,
    pub(crate) z_publisher_loan: unsafe extern "C" fn(*const c_void) -> Handle,
    pub(crate) z_closure_matching_status: unsafe extern "C" fn(
        Handle,
        Option<unsafe extern "C" fn(*const MatchingStatus, *mut c_void)>,
        Option<unsafe extern "C" fn(*mut c_void)>,
        *mut c_void,
    ) -> i8,
    pub(crate) z_closure_matching_status_move: unsafe extern "C" fn(Handle) -> Handle,
    pub(crate) z_publisher_declare_matching_listener:
        unsafe extern "C" fn(Handle, Handle, Handle) -> i8,
    pub(crate) z_publisher_get_matching_status:
        unsafe extern "C" fn(Handle, *mut MatchingStatus) -> i8,
    pub(crate) z_matching_listener_move: unsafe extern "C" fn(Handle) -> Handle,
    pub(crate) z_undeclare_matching_listener: unsafe extern "C" fn(Handle) -> i8,
    pub(crate) z_keyexpr_from_str: unsafe extern "C" fn(Handle, *const c_char) -> i8,
    pub(crate) z_keyexpr_includes: unsafe extern "C" fn(Handle, Handle) -> bool,
    pub(crate) z_keyexpr_loan: unsafe extern "C" fn(*const c_void) -> Handle,
    pub(crate) z_keyexpr_move: unsafe extern "C" fn(Handle) -> Handle,
    pub(crate) z_keyexpr_drop: unsafe extern "C" fn(Handle),
    pub(crate) z_declare_keyexpr: unsafe extern "C" fn(Handle, Handle, Handle) -> i8,
    pub(crate) z_undeclare_keyexpr: unsafe extern "C" fn(Handle, Handle) -> i8,
    pub(crate) z_closure_sample: unsafe extern "C" fn(
        Handle,
        Option<unsafe extern "C" fn(Handle, *mut c_void)>,
        Option<unsafe extern "C" fn(*mut c_void)>,
        *mut c_void,
    ) -> i8,
    pub(crate) z_closure_sample_move: unsafe extern "C" fn(Handle) -> Handle,
    pub(crate) z_declare_subscriber:
        unsafe extern "C" fn(Handle, Handle, Handle, Handle, *const c_void) -> i8,
    pub(crate) z_subscriber_move: unsafe extern "C" fn(Handle) -> Handle,
    pub(crate) z_undeclare_subscriber: unsafe extern "C" fn(Handle) -> i8,
    pub(crate) z_sample_keyexpr: unsafe extern "C" fn(Handle) -> Handle,
    pub(crate) z_keyexpr_as_view_string: unsafe extern "C" fn(Handle, Handle) -> i8,
    pub(crate) z_view_string_loan: unsafe extern "C" fn(*const c_void) -> Handle,
    pub(crate) z_string_data: unsafe extern "C" fn(Handle) -> *const c_char,
    pub(crate) z_string_len: unsafe extern "C" fn(Handle) -> usize,
    pub(crate) z_closure_query: unsafe extern "C" fn(
        Handle,
        Option<unsafe extern "C" fn(Handle, *mut c_void)>,
        Option<unsafe extern "C" fn(*mut c_void)>,
        *mut c_void,
    ) -> i8,
    pub(crate) z_closure_query_move: unsafe extern "C" fn(Handle) -> Handle,
    pub(crate) z_declare_queryable:
        unsafe extern "C" fn(Handle, Handle, Handle, Handle, *const c_void) -> i8,
    pub(crate) z_queryable_move: unsafe extern "C" fn(Handle) -> Handle,
    pub(crate) z_undeclare_queryable: unsafe extern "C" fn(Handle) -> i8,
    pub(crate) z_query_keyexpr: unsafe extern "C" fn(Handle) -> Handle,
    pub(crate) z_closure_reply: unsafe extern "C" fn(
        Handle,
        Option<unsafe extern "C" fn(Handle, *mut c_void)>,
        Option<unsafe extern "C" fn(*mut c_void)>,
        *mut c_void,
    ) -> i8,
    pub(crate) z_closure_reply_move: unsafe extern "C" fn(Handle) -> Handle,
    pub(crate) z_get:
        unsafe extern "C" fn(Handle, Handle, *const c_char, Handle, *mut c_void) -> i8,
}

/// The export `name` of `lib`, as the function type the caller states.
///
/// # Safety
/// `T` must be the export's C signature.
unsafe fn export<T: Copy>(lib: &Library, name: &str) -> T {
    let symbol = format!("{name}\0");
    *lib.get::<T>(symbol.as_bytes())
        .unwrap_or_else(|e| panic!("the library does not export {name}: {e}"))
}

impl PicoLib {
    /// The library [`wz_capi_pico_cdylib`] finds, opened and resolved.
    pub(crate) fn open() -> Self {
        Self::open_at(&wz_capi_pico_cdylib())
    }

    /// The library of the pico C ABI at `path`, opened in a namespace of its own and resolved.
    pub(crate) fn open_at(path: &Path) -> Self {
        // SAFETY: the library's initialisers are the C library's own, as a C program runs them;
        // each export is resolved as the C signature the pico headers give it.
        unsafe {
            let lib: Library = UnixLibrary::open(Some(path), RTLD_NOW | RTLD_LOCAL)
                .unwrap_or_else(|e| panic!("cannot open {}: {e}", path.display()))
                .into();
            Self {
                z_config_default: export(&lib, "z_config_default"),
                z_config_loan_mut: export(&lib, "z_config_loan_mut"),
                z_config_move: export(&lib, "z_config_move"),
                zp_config_insert: export(&lib, "zp_config_insert"),
                z_open: export(&lib, "z_open"),
                z_session_loan: export(&lib, "z_session_loan"),
                z_session_loan_mut: export(&lib, "z_session_loan_mut"),
                z_session_move: export(&lib, "z_session_move"),
                z_close: export(&lib, "z_close"),
                z_session_drop: export(&lib, "z_session_drop"),
                z_view_keyexpr_from_str: export(&lib, "z_view_keyexpr_from_str"),
                z_view_keyexpr_from_str_unchecked: export(
                    &lib,
                    "z_view_keyexpr_from_str_unchecked",
                ),
                z_view_keyexpr_loan: export(&lib, "z_view_keyexpr_loan"),
                z_bytes_copy_from_buf: export(&lib, "z_bytes_copy_from_buf"),
                z_bytes_move: export(&lib, "z_bytes_move"),
                z_put: export(&lib, "z_put"),
                z_declare_publisher: export(&lib, "z_declare_publisher"),
                z_publisher_loan: export(&lib, "z_publisher_loan"),
                z_closure_matching_status: export(&lib, "z_closure_matching_status"),
                z_closure_matching_status_move: export(&lib, "z_closure_matching_status_move"),
                z_publisher_declare_matching_listener: export(
                    &lib,
                    "z_publisher_declare_matching_listener",
                ),
                z_publisher_get_matching_status: export(&lib, "z_publisher_get_matching_status"),
                z_matching_listener_move: export(&lib, "z_matching_listener_move"),
                z_undeclare_matching_listener: export(&lib, "z_undeclare_matching_listener"),
                z_keyexpr_from_str: export(&lib, "z_keyexpr_from_str"),
                z_keyexpr_includes: export(&lib, "z_keyexpr_includes"),
                z_keyexpr_loan: export(&lib, "z_keyexpr_loan"),
                z_keyexpr_move: export(&lib, "z_keyexpr_move"),
                z_keyexpr_drop: export(&lib, "z_keyexpr_drop"),
                z_declare_keyexpr: export(&lib, "z_declare_keyexpr"),
                z_undeclare_keyexpr: export(&lib, "z_undeclare_keyexpr"),
                z_closure_sample: export(&lib, "z_closure_sample"),
                z_closure_sample_move: export(&lib, "z_closure_sample_move"),
                z_declare_subscriber: export(&lib, "z_declare_subscriber"),
                z_subscriber_move: export(&lib, "z_subscriber_move"),
                z_undeclare_subscriber: export(&lib, "z_undeclare_subscriber"),
                z_sample_keyexpr: export(&lib, "z_sample_keyexpr"),
                z_keyexpr_as_view_string: export(&lib, "z_keyexpr_as_view_string"),
                z_view_string_loan: export(&lib, "z_view_string_loan"),
                z_string_data: export(&lib, "z_string_data"),
                z_string_len: export(&lib, "z_string_len"),
                z_closure_query: export(&lib, "z_closure_query"),
                z_closure_query_move: export(&lib, "z_closure_query_move"),
                z_declare_queryable: export(&lib, "z_declare_queryable"),
                z_queryable_move: export(&lib, "z_queryable_move"),
                z_undeclare_queryable: export(&lib, "z_undeclare_queryable"),
                z_query_keyexpr: export(&lib, "z_query_keyexpr"),
                z_closure_reply: export(&lib, "z_closure_reply"),
                z_closure_reply_move: export(&lib, "z_closure_reply_move"),
                z_get: export(&lib, "z_get"),
                _lib: lib,
            }
        }
    }

    /// A session opened with `endpoint` under `key`, or `None` when `z_open` refuses.
    ///
    /// # Safety
    /// The returned session must be let go of with [`Self::close`].
    pub(crate) unsafe fn open_session(
        &self,
        key: u8,
        endpoint: &std::ffi::CStr,
    ) -> Option<Box<Slot>> {
        let mut config = Box::new(Slot::zeroed());
        assert_eq!((self.z_config_default)(config.ptr()), Z_OK);
        assert_eq!(
            (self.zp_config_insert)(
                (self.z_config_loan_mut)(config.ptr()),
                key,
                endpoint.as_ptr()
            ),
            Z_OK
        );
        let mut session = Box::new(Slot::zeroed());
        ((self.z_open)(
            session.ptr(),
            (self.z_config_move)(config.ptr()),
            std::ptr::null(),
        ) == Z_OK)
            .then_some(session)
    }

    /// `z_close` and `z_session_drop` of `session`, as a C program lets one go.
    ///
    /// # Safety
    /// `session` must be one [`Self::open_session`] opened, let go of once.
    pub(crate) unsafe fn close(&self, session: &mut Slot) {
        (self.z_close)((self.z_session_loan_mut)(session.ptr()), std::ptr::null());
        (self.z_session_drop)((self.z_session_move)(session.ptr()));
    }

    /// A view of the key `keyexpr`.
    ///
    /// # Safety
    /// `keyexpr` must outlive the view.
    pub(crate) unsafe fn keyexpr(&self, keyexpr: &std::ffi::CStr) -> Box<Slot> {
        let mut view = Box::new(Slot::zeroed());
        assert_eq!(
            (self.z_view_keyexpr_from_str)(view.ptr(), keyexpr.as_ptr()),
            Z_OK
        );
        view
    }
}
