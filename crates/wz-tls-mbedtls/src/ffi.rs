// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The calls of `csrc/wz_tls.h`, declared by hand: every argument is a scalar, a pointer or
//! one of the plain structs [`Io`] and [`ServerName`], so no Mbed TLS layout crosses into Rust.
//! One call is Mbed TLS's own, its base64 decoder, whose arguments are bytes and lengths alone.

use core::ffi::{c_char, c_int, c_void};
use core::marker::{PhantomData, PhantomPinned};

pub const ZID_BYTES: usize = 16;

pub const WANT_READ: c_int = -0x10010;
pub const WANT_WRITE: c_int = -0x10011;

pub const E_TRANSPORT: c_int = -0x10001;
pub const E_NO_PEER_CERT: c_int = -0x10002;
pub const E_STATE: c_int = -0x10003;
pub const E_NO_TRUST: c_int = -0x10004;
pub const E_CHAIN_TOO_LONG: c_int = -0x10005;

pub const IO_WOULD_BLOCK: c_int = -1;
pub const IO_FAILED: c_int = -2;

pub const CLIENT: c_int = 0;
pub const SERVER: c_int = 1;

pub const BY_ZID: c_int = 0;
pub const BY_CHAIN: c_int = 1;
#[cfg(feature = "psk")]
pub const BY_PSK: c_int = 2;

pub const STREAM: c_int = 0;
#[cfg(feature = "dtls")]
pub const DATAGRAMS: c_int = 1;

/// PSA's "insufficient memory", which Mbed TLS also returns for a failed allocation
/// (`MBEDTLS_ERR_SSL_ALLOC_FAILED` is defined as it).
pub const PSA_ERROR_INSUFFICIENT_MEMORY: c_int = -141;
/// `PSA_ERROR_BUFFER_TOO_SMALL`, which `mbedtls_base64_decode` answers a buffer too small for what
/// it decodes with, and a null one with the length it would need (`mbedtls/base64.h`).
#[cfg(feature = "alloc")]
pub const BASE64_BUFFER_TOO_SMALL: c_int = -138;
/// `MBEDTLS_ERR_X509_INVALID_FORMAT` (`mbedtls/x509.h`): a certificate's format is not one
/// Mbed TLS parses.
pub const X509_INVALID_FORMAT: c_int = -0x2180;
/// `MBEDTLS_ERR_PK_TYPE_MISMATCH` (`mbedtls/pk.h`): what `mbedtls_pk_check_pair` answers of a private
/// key whose public half is not the one asked of.
pub const PK_TYPE_MISMATCH: c_int = -0x3F00;
/// `MBEDTLS_ERR_X509_CERT_VERIFY_FAILED` (`mbedtls/x509.h`): the peer's chain did not verify.
#[cfg(feature = "vendored")]
pub const X509_CERT_VERIFY_FAILED: c_int = -0x2700;
/// `MBEDTLS_ERR_SSL_BAD_CERTIFICATE` (`mbedtls/ssl.h`): the peer's certificate is not for the use.
#[cfg(feature = "vendored")]
pub const SSL_BAD_CERTIFICATE: c_int = -0x7A00;
/// `MBEDTLS_ERR_SSL_FATAL_ALERT_MESSAGE` (`mbedtls/ssl.h`): the peer ended the handshake.
#[cfg(feature = "vendored")]
pub const SSL_FATAL_ALERT_MESSAGE: c_int = -0x7780;
/// `MBEDTLS_ERR_SSL_HANDSHAKE_FAILURE` (`mbedtls/ssl.h`).
#[cfg(feature = "vendored")]
pub const SSL_HANDSHAKE_FAILURE: c_int = -0x6E00;
/// `MBEDTLS_SSL_HS_CERTIFICATE_VERIFY` (`mbedtls/ssl.h`).
#[cfg(feature = "vendored")]
pub const HS_CERTIFICATE_VERIFY: c_int = 15;

/// `WZ_TLS_OID_MAX`.
#[cfg(feature = "vendored")]
pub const OID_MAX: usize = 16;

/// `struct wz_tls_unread`.
#[cfg(feature = "vendored")]
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Unread {
    pub certificate: core::ffi::c_uint,
    pub of_key: c_int,
    pub oid: [u8; OID_MAX],
    pub oid_len: usize,
}

/// `struct wz_tls_refused`.
#[cfg(feature = "vendored")]
#[repr(C)]
#[derive(Default)]
pub struct Refused {
    pub alert: c_int,
    pub message: c_int,
    pub verdict: u32,
    pub unread: Unread,
}

/// `struct wz_tls_identity`, only ever behind a pointer.
#[repr(C)]
pub struct Identity {
    _opaque: [u8; 0],
    _marker: PhantomData<(*mut u8, PhantomPinned)>,
}

/// `struct wz_tls_trust`, only ever behind a pointer.
#[repr(C)]
pub struct Trust {
    _opaque: [u8; 0],
    _marker: PhantomData<(*mut u8, PhantomPinned)>,
}

/// `struct wz_tls_session`, only ever behind a pointer.
#[repr(C)]
pub struct Session {
    _opaque: [u8; 0],
    _marker: PhantomData<(*mut u8, PhantomPinned)>,
}

/// `struct wz_tls_cookies`, only ever behind a pointer.
#[cfg(feature = "dtls")]
#[repr(C)]
pub struct Cookies {
    _opaque: [u8; 0],
    _marker: PhantomData<(*mut u8, PhantomPinned)>,
}

/// `WZ_TLS_DTLS_DATAGRAM_MAX`.
#[cfg(feature = "dtls")]
pub const DTLS_DATAGRAM_MAX: usize = 1024;
/// `WZ_TLS_DTLS_PEER_MAX`.
#[cfg(feature = "dtls")]
pub const DTLS_PEER_MAX: usize = 32;

/// `wz_tls_now_ms`.
#[cfg(feature = "dtls")]
pub type NowMs = unsafe extern "C" fn(ctx: *mut c_void) -> u64;

/// `struct wz_tls_io`.
#[repr(C)]
pub struct Io {
    pub ctx: *mut c_void,
    pub send: unsafe extern "C" fn(ctx: *mut c_void, buf: *const u8, len: usize) -> c_int,
    pub recv: unsafe extern "C" fn(ctx: *mut c_void, buf: *mut u8, len: usize) -> c_int,
}

/// `struct wz_tls_psk`.
#[cfg(feature = "psk")]
#[repr(C)]
pub struct PskRef {
    pub key: *const u8,
    pub key_len: usize,
    pub identity: *const u8,
    pub identity_len: usize,
    #[cfg(feature = "psk-legacy-suite")]
    pub tls12: c_int,
    /// What configures a session of the key ([`wz_tls_conf_psk`]), stated by what makes it.
    pub configure: PskConfigure,
}

/// `struct wz_tls_psk`'s `configure`.
#[cfg(feature = "psk")]
pub type PskConfigure =
    unsafe extern "C" fn(s: *mut Session, how: *const Opening, endpoint: c_int) -> c_int;

/// `struct wz_tls_dtls_server`.
#[cfg(feature = "dtls")]
#[repr(C)]
pub struct DtlsServer {
    pub cookies: *const Cookies,
    pub peer: *const u8,
    pub peer_len: usize,
}

/// `struct wz_tls_server_name`.
#[repr(C)]
pub struct ServerName {
    pub host: *const c_char,
    pub address: *const u8,
    pub address_len: usize,
    pub check: c_int,
}

/// `struct wz_tls_opening`, its fields under the same features as the C side's
/// (`WZ_TLS_PSK` and `WZ_TLS_DTLS` are defined by them, `build.rs`).
#[repr(C)]
pub struct Opening {
    pub role: c_int,
    pub transport: c_int,
    pub answer: c_int,
    pub own: *const Identity,
    pub trust: *const Trust,
    pub name: *const ServerName,
    #[cfg(feature = "psk")]
    pub psk: *const PskRef,
    #[cfg(feature = "dtls")]
    pub server: *const DtlsServer,
    #[cfg(feature = "dtls")]
    pub now_ms: Option<NowMs>,
}

/// Every call into the C side is made through [`crate::lock::locked`]: the library keeps one
/// arena and one PSA key store in process-wide state, so with `host-lock` no two calls overlap, on
/// whatever thread. Each declaration below is both the foreign function (in `raw`) and the
/// locked function the rest of the crate calls, so a call added here cannot skip the lock.
macro_rules! locked_calls {
    ($( $(#[$attr:meta])* fn $name:ident($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)?; )*) => {
        mod raw {
            use super::*;
            extern "C" {
                $( $(#[$attr])* pub fn $name($($arg: $ty),*) $(-> $ret)?; )*
            }
        }
        $(
            $(#[$attr])*
            /// # Safety
            ///
            /// The contract of the C function of this name (`csrc/wz_tls.h`).
            pub unsafe fn $name($($arg: $ty),*) $(-> $ret)? {
                crate::lock::locked(|| unsafe { raw::$name($($arg),*) })
            }
        )*
    };
}

locked_calls! {
    fn wz_tls_start(arena: *mut u8, len: usize) -> c_int;
    #[cfg(feature = "vendored")]
    fn wz_tls_started() -> c_int;
    fn wz_tls_arena_peak(bytes: *mut usize, blocks: *mut usize) -> c_int;
    fn wz_tls_arena_peak_reset();
    fn wz_tls_key_store(slots: *mut usize, keys: *mut usize);

    fn wz_tls_identity_generate(out: *mut *mut Identity, subject: *const c_char) -> c_int;
    fn wz_tls_identity_make_der(
        subject: *const c_char,
        cert: *mut u8,
        cert_cap: usize,
        cert_len: *mut usize,
        key: *mut u8,
        key_cap: usize,
        key_len: *mut usize,
    ) -> c_int;
    fn wz_tls_identity_zid(id: *const Identity, zid: *mut u8);
    fn wz_tls_identity_cert(id: *const Identity, der: *mut *const u8, len: *mut usize);
    fn wz_tls_identity_from_pem(
        out: *mut *mut Identity,
        chain: *const u8,
        chain_len: usize,
        key: *const u8,
        key_len: usize,
    ) -> c_int;
    fn wz_tls_identity_free(id: *mut Identity);

    fn wz_tls_trust_from_pem(
        out: *mut *mut Trust,
        roots: *const u8,
        len: usize,
        check_dates: c_int,
        now: i64,
    ) -> c_int;
    fn wz_tls_trust_free(trust: *mut Trust);
    fn wz_tls_trust_set_now(trust: *mut Trust, check_dates: c_int, now: i64);

    fn wz_tls_session_open(out: *mut *mut Session, how: *const Opening, io: *const Io) -> c_int;
    #[cfg(feature = "dtls")]
    fn wz_tls_cookies_new(out: *mut *mut Cookies) -> c_int;
    #[cfg(feature = "dtls")]
    fn wz_tls_cookies_free(cookies: *mut Cookies);
    #[cfg(feature = "dtls")]
    fn wz_tls_dtls_timer_ms(s: *const Session) -> i64;
    #[cfg(feature = "dtls")]
    fn wz_tls_dtls_cookie_requests(s: *const Session) -> core::ffi::c_uint;
    #[cfg(feature = "dtls")]
    fn wz_tls_dtls_payload_max(s: *const Session) -> c_int;
    fn wz_tls_session_set_io_ctx(s: *mut Session, ctx: *mut c_void);
    fn wz_tls_session_handshake(s: *mut Session) -> c_int;
    #[cfg(feature = "vendored")]
    fn wz_tls_session_refused(s: *const Session, out: *mut Refused);
    #[cfg(feature = "vendored")]
    fn wz_tls_pem_unread(pem: *const u8, len: usize, out: *mut Unread);
    fn wz_tls_session_peer_zid(s: *const Session, zid: *mut u8) -> c_int;
    fn wz_tls_session_peer_end(s: *const Session, der: *mut *const u8, len: *mut usize) -> c_int;
    fn wz_tls_session_suite(s: *const Session) -> *const c_char;
    fn wz_tls_session_write(s: *mut Session, buf: *const u8, len: usize) -> c_int;
    fn wz_tls_session_read(s: *mut Session, buf: *mut u8, len: usize) -> c_int;
    fn wz_tls_session_pending(s: *const Session) -> c_int;
    fn wz_tls_session_close_notify(s: *mut Session);
    fn wz_tls_session_free(s: *mut Session);

    // Mbed TLS's decoder (`mbedtls/base64.h`), the one zenoh-pico's link decodes a key's base64
    // value with; it keeps no state, and is taken under the lock as every call here is.
    #[cfg(feature = "alloc")]
    fn mbedtls_base64_decode(
        dst: *mut u8,
        dlen: usize,
        olen: *mut usize,
        src: *const u8,
        slen: usize,
    ) -> c_int;
}

// Never called from Rust, so no lock of its own: a key holds its address for the C side, which
// calls it while a session opens, under that call's lock.
#[cfg(feature = "psk")]
extern "C" {
    pub fn wz_tls_conf_psk(s: *mut Session, how: *const Opening, endpoint: c_int) -> c_int;
}
