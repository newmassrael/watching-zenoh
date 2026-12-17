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

pub const IO_WOULD_BLOCK: c_int = -1;
pub const IO_FAILED: c_int = -2;

pub const CLIENT: c_int = 0;
pub const SERVER: c_int = 1;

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
}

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

    fn wz_tls_session_open_chain(
        out: *mut *mut Session,
        role: c_int,
        own: *const Identity,
        trust: *const Trust,
        name: *const ServerName,
        io: *const Io,
    ) -> c_int;

    fn wz_tls_session_open(
        out: *mut *mut Session,
        role: c_int,
        own: *const Identity,
        io: *const Io,
    ) -> c_int;
    #[cfg(feature = "psk")]
    fn wz_tls_session_open_psk(
        out: *mut *mut Session,
        role: c_int,
        psk: *const PskRef,
        io: *const Io,
    ) -> c_int;
    #[cfg(feature = "dtls")]
    fn wz_tls_cookies_new(out: *mut *mut Cookies) -> c_int;
    #[cfg(feature = "dtls")]
    fn wz_tls_cookies_free(cookies: *mut Cookies);
    #[cfg(feature = "dtls")]
    fn wz_tls_dtls_open_psk(
        out: *mut *mut Session,
        role: c_int,
        psk: *const PskRef,
        server: *const DtlsServer,
        io: *const Io,
        now_ms: NowMs,
    ) -> c_int;
    #[cfg(feature = "dtls")]
    fn wz_tls_dtls_timer_ms(s: *const Session) -> i64;
    #[cfg(feature = "dtls")]
    fn wz_tls_dtls_cookie_requests(s: *const Session) -> core::ffi::c_uint;
    #[cfg(feature = "dtls")]
    fn wz_tls_dtls_payload_max(s: *const Session) -> c_int;
    fn wz_tls_session_set_io_ctx(s: *mut Session, ctx: *mut c_void);
    fn wz_tls_session_handshake(s: *mut Session) -> c_int;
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

// The one call outside the lock: it reads and writes only its arguments and the stack, and
// allocates nothing, so no other call can overlap with anything of it. The core's handshake
// hashes through it, and a cookie is then not held behind another link's handshake.
#[cfg(feature = "vendored")]
extern "C" {
    /// SHA-256 over `head` then `tail` into the 32 bytes at `out`: 0, or the library's
    /// negative error (`csrc/wz_tls.h`).
    pub fn wz_tls_sha256_two(
        head: *const u8,
        head_len: usize,
        tail: *const u8,
        tail_len: usize,
        out: *mut u8,
    ) -> c_int;
}
