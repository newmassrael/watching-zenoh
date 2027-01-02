// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The channel's three objects over Mbed TLS: the library started on its arena ([`start`]), an
//! [`Identity`], and a [`Session`] over a byte [`Transport`].
//!
//! Single-threaded by contract, as the profile is: Mbed TLS keeps its PSA key store and its
//! arena in process-wide state with no lock, so without `host-lock` every object here is neither
//! `Send` nor `Sync`, and a program starts the library once. With `host-lock` every call into the
//! library holds its one lock (`crate::lock`), so an object here may move to another thread
//! (`Send`), and an identity or a trust that sessions on several threads borrow may be shared
//! (`Sync`).

use core::cell::{OnceCell, UnsafeCell};
use core::ffi::{c_int, c_void, CStr};
use core::fmt;
use core::marker::PhantomData;
use core::net::IpAddr;
use core::ptr::{self, NonNull};
use core::sync::atomic::{AtomicBool, Ordering};

use crate::ffi;

/// A zid derived from a key (decision D1): the first 16 bytes of SHA-256 over its DER
/// `SubjectPublicKeyInfo`.
pub type Zid = [u8; ffi::ZID_BYTES];

/// Why a channel call failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsError {
    /// The transport under the session failed; the transport holds its reason.
    Transport,
    /// The peer finished the handshake without a certificate, so it proved no key.
    NoPeerCertificate,
    /// The arena had no room: worth a later try, once a session has ended.
    OutOfMemory,
    /// The library was started twice, or used before [`start`].
    State,
    /// A chain session lacked the identity or roots its role needs, or a PEM held no
    /// certificate or key, or a certificate chain and its key were not a pair.
    NoTrust,
    /// An identity's certificate chain is longer than one message of the handshake this build
    /// sends, so no session could present it.
    ChainTooLong,
    /// Mbed TLS's or PSA's own code, negative.
    Code(i32),
}

impl TlsError {
    fn of(rc: c_int) -> Self {
        match rc {
            ffi::E_TRANSPORT => TlsError::Transport,
            ffi::E_NO_PEER_CERT => TlsError::NoPeerCertificate,
            ffi::E_STATE => TlsError::State,
            ffi::E_NO_TRUST => TlsError::NoTrust,
            ffi::E_CHAIN_TOO_LONG => TlsError::ChainTooLong,
            ffi::PSA_ERROR_INSUFFICIENT_MEMORY => TlsError::OutOfMemory,
            other => TlsError::Code(other),
        }
    }

    /// Whether [`Identity::from_pem`] refused a key it read, as another certificate's than the
    /// chain's first.
    pub fn is_unpaired(self) -> bool {
        self == TlsError::Code(ffi::PK_TYPE_MISMATCH)
    }
}

/// `rc` when it is not an error.
fn check(rc: c_int) -> Result<c_int, TlsError> {
    if rc < 0 {
        Err(TlsError::of(rc))
    } else {
        Ok(rc)
    }
}

/// The first certificate of `pem` the library reads no algorithm of (`crate::refusal::Unread`).
#[cfg(feature = "vendored")]
pub(crate) fn unread_in(pem: &CStr) -> ffi::Unread {
    let pem = pem.to_bytes_with_nul();
    let mut unread = ffi::Unread::default();
    // SAFETY: a NUL-terminated buffer read for its length, and a place for the answer.
    unsafe { ffi::wz_tls_pem_unread(pem.as_ptr(), pem.len(), &mut unread) };
    unread
}

/// Start the library: every Mbed TLS allocation from here on comes from `arena`, and PSA Crypto
/// is initialised. Once per program; a second call is [`TlsError::State`].
pub fn start(arena: &'static mut [u8]) -> Result<(), TlsError> {
    start_on(arena, false)
}

/// [`start`] on memory that is zero in every byte, as an allocation's bytes must be: what an
/// allocation takes of it the first time is not written, so a page of a buffer the library keeps
/// but does not fill is not resident on a host with paging.
///
/// # Safety
/// Every byte of `arena` is zero.
pub unsafe fn start_zeroed(arena: &'static mut [u8]) -> Result<(), TlsError> {
    start_on(arena, true)
}

/// [`start`] on a block of `bytes` bytes of addresses at `base`, of which a host with paging has
/// given no page yet: `door` commits the pages the library's allocations reach, as they first reach
/// them, so what the library does not use is neither resident nor charged to the system's commit
/// limit. An allocation `door` refuses the pages of is refused, and the next asks it again.
/// [`TlsError::State`], with nothing of the block touched, where the library has started.
///
/// # Safety
/// `base` lies on a page and starts a block the memory of `door` reserved, which reads zero once it
/// is committed, lives for the program and is reached by nothing else.
#[cfg(all(feature = "vendored", feature = "host-lock"))]
pub unsafe fn start_reserved(
    base: NonNull<u8>,
    bytes: usize,
    door: wz_heap::late_commit::CommitDoor,
) -> Result<(), TlsError> {
    // SAFETY: the caller's.
    start_laid(|| unsafe { crate::arena::lay_reserved(base, bytes, door) })
}

/// Start the library on the arena `lay` lays, asked only where the library will take it, so the
/// memory a started library refuses is handed back as it came.
#[cfg(feature = "vendored")]
fn start_laid(lay: impl FnOnce() -> Option<NonNull<crate::arena::Head>>) -> Result<(), TlsError> {
    // SAFETY: no argument; the library's own state.
    if unsafe { ffi::wz_tls_started() } != 0 {
        return Err(TlsError::State);
    }
    let head = lay().ok_or(TlsError::OutOfMemory)?;
    // SAFETY: the head laid at the arena's start, which lives for the program and which the
    // library keeps the only reference to from here on.
    check(unsafe { ffi::wz_tls_start(head.as_ptr().cast(), 0) }).map(drop)
}

/// Start the library on `arena`, whose bytes are all zero where `zeroed` says so.
fn start_on(arena: &'static mut [u8], zeroed: bool) -> Result<(), TlsError> {
    #[cfg(feature = "vendored")]
    {
        start_laid(|| crate::arena::lay(arena, zeroed))
    }
    #[cfg(not(feature = "vendored"))]
    {
        // The platform's allocator writes every allocation zero itself.
        let _ = zeroed;
        // SAFETY: `arena` is writable for its length and lives for the program, and the library
        // keeps the only reference to it from here on (the slice is consumed).
        check(unsafe { ffi::wz_tls_start(arena.as_mut_ptr(), arena.len()) }).map(drop)
    }
}

/// The static memory every Mbed TLS allocation of a program comes from. An image declares one
/// `static` (all zero bytes, so it costs no image size) and starts the library on it once
/// ([`Arena::start`]); the size is the image's budget for the channel, which
/// [`arena_peak`] measures.
pub struct Arena<const N: usize> {
    bytes: UnsafeCell<[u8; N]>,
    taken: AtomicBool,
}

// SAFETY: the bytes are handed out once, behind the `taken` flag, and from then on only the
// library (single-threaded by contract) touches them.
unsafe impl<const N: usize> Sync for Arena<N> {}

impl<const N: usize> Arena<N> {
    /// An arena of `N` zero bytes.
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        Self {
            bytes: UnsafeCell::new([0; N]),
            taken: AtomicBool::new(false),
        }
    }

    /// Start the library on this arena ([`start`]). A second start, on this arena or any other,
    /// is [`TlsError::State`].
    pub fn start(&'static self) -> Result<(), TlsError> {
        if self.taken.swap(true, Ordering::AcqRel) {
            return Err(TlsError::State);
        }
        // SAFETY: the flag above lets exactly one caller here, so this is the only reference to
        // the bytes that will ever exist, they live for the program, and nothing has written them
        // since `new` made them zero.
        unsafe { start_zeroed(&mut *self.bytes.get()) }
    }
}

/// Start the library on an allocator the platform already gave Mbed TLS (Zephyr starts one from
/// `CONFIG_MBEDTLS_HEAP_SIZE`): only PSA Crypto is initialised.
pub fn start_on_platform_arena() -> Result<(), TlsError> {
    // SAFETY: a null arena is the documented "already served" case.
    check(unsafe { ffi::wz_tls_start(ptr::null_mut(), 0) }).map(drop)
}

/// The arena's peak use since the last [`arena_peak_reset`], in bytes and in blocks, when the
/// build measures it.
pub fn arena_peak() -> Option<(usize, usize)> {
    let (mut bytes, mut blocks) = (0, 0);
    // SAFETY: both out-pointers are live.
    let rc = unsafe { ffi::wz_tls_arena_peak(&mut bytes, &mut blocks) };
    (rc == 0).then_some((bytes, blocks))
}

/// Restart the arena's peak from its current use.
pub fn arena_peak_reset() {
    // SAFETY: no argument; the library's own state.
    unsafe { ffi::wz_tls_arena_peak_reset() }
}

/// PSA's key store as the linked library counts it: an established session holds four keys of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyStore {
    /// The slots the store holds now, empty or not: those of a fixed store, or of every slice a
    /// store that grows took from the arena.
    pub slots: usize,
    /// The keys in them.
    pub keys: usize,
}

/// The key store as the library walks it now ([`KeyStore`]).
pub fn key_store() -> KeyStore {
    let (mut slots, mut keys) = (0, 0);
    // SAFETY: both out-pointers are live.
    unsafe { ffi::wz_tls_key_store(&mut slots, &mut keys) };
    KeyStore { slots, keys }
}

/// A device's identity: a P-256 key generated in the PSA key store (it never leaves it), a
/// certificate self-signed over the key, and the zid the key names.
pub struct Identity {
    raw: NonNull<ffi::Identity>,
}

// SAFETY: an identity owns its C object alone and frees it once, in its drop. With `host-lock`
// every call that reaches the object holds the library's lock (`ffi`), so it is used by one call
// at a time whatever thread makes it, and the library keeps no state of a thread: Mbed TLS and
// TF-PSA-Crypto are built from this crate's configuration alone (`build.rs` hands them
// `config/`), which leaves out their threading layer, the only part of them that keeps a lock
// or a thread's own state (`vendor/tf-psa-crypto/core/psa_crypto.c` @
// `#if defined(MBEDTLS_THREADING_C)`).
#[cfg(feature = "host-lock")]
unsafe impl Send for Identity {}
// SAFETY: as `Send`. A shared identity is read by the sessions that borrow it
// (`Session<'id, _>`), on whatever thread each runs: each read is a call under the lock, or the
// certificate's bytes (`Identity::certificate_der`), which the C side wrote when it made the
// identity and never writes after.
#[cfg(feature = "host-lock")]
unsafe impl Sync for Identity {}

impl Identity {
    /// A new identity whose certificate names `subject` (an X.509 name, `c"CN=..."`). The key is
    /// volatile: it lives until the identity is dropped.
    pub fn generate(subject: &CStr) -> Result<Self, TlsError> {
        let mut raw = ptr::null_mut();
        // SAFETY: `raw` is a live out-pointer and `subject` a NUL-terminated string.
        check(unsafe { ffi::wz_tls_identity_generate(&mut raw, subject.as_ptr()) })?;
        NonNull::new(raw)
            .map(|raw| Identity { raw })
            .ok_or(TlsError::State)
    }

    /// An identity a certificate authority made: `chain` is the end's own certificate and then
    /// its intermediates, `key` the end's own private key (PKCS#8 or SEC1), both PEM. A key that
    /// is not the first certificate's is [`TlsError::Code`] of Mbed TLS's refusal here, not a
    /// failed handshake later, and so is a chain longer than this build sends, which is
    /// [`TlsError::ChainTooLong`].
    pub fn from_pem(chain: &CStr, key: &CStr) -> Result<Self, TlsError> {
        let (chain, key) = (chain.to_bytes_with_nul(), key.to_bytes_with_nul());
        let mut raw = ptr::null_mut();
        // SAFETY: a live out-pointer and two NUL-terminated buffers, read for their lengths.
        check(unsafe {
            ffi::wz_tls_identity_from_pem(
                &mut raw,
                chain.as_ptr(),
                chain.len(),
                key.as_ptr(),
                key.len(),
            )
        })?;
        NonNull::new(raw)
            .map(|raw| Identity { raw })
            .ok_or(TlsError::State)
    }

    /// The identity, as the C side takes it, for this crate's other calls over its key.
    #[cfg(feature = "es256")]
    pub(crate) fn as_ptr(&self) -> *const ffi::Identity {
        self.raw.as_ptr()
    }

    /// The zid this identity's key names.
    pub fn zid(&self) -> Zid {
        let mut zid = [0u8; ffi::ZID_BYTES];
        // SAFETY: a live identity and a 16-byte buffer.
        unsafe { ffi::wz_tls_identity_zid(self.raw.as_ptr(), zid.as_mut_ptr()) };
        zid
    }

    /// The certificate as PEM, each line handed to `line`: the block a router's operator copies
    /// into its configuration (a zenoh router's `root_ca_certificate`). Written with no
    /// allocation, for an image's console.
    pub fn certificate_pem(&self, line: impl FnMut(fmt::Arguments<'_>)) {
        pem(PemLabel::Certificate, self.certificate_der(), line);
    }

    /// The certificate, DER: what a peer that pins by certificate (a zenoh router's
    /// `root_ca_certificate`) is given.
    pub fn certificate_der(&self) -> &[u8] {
        let (mut der, mut len) = (ptr::null(), 0);
        // SAFETY: a live identity and two live out-pointers; the bytes are the identity's and
        // live as long as it does, which the returned borrow states.
        unsafe {
            ffi::wz_tls_identity_cert(self.raw.as_ptr(), &mut der, &mut len);
            core::slice::from_raw_parts(der, len)
        }
    }
}

/// The bytes the base64 `token` spells, decoded by the Mbed TLS this crate links, as zenoh-pico's
/// link decodes a TLS key's base64 value
/// (`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c` @
/// `static z_result_t _z_tls_decode_base64(`): line breaks, and spaces before one, are passed over;
/// any other byte outside the alphabet, a quad left unfinished or padding before the end refuses,
/// as `None`. The heap with no room for the bytes is the error. Needs no [`start`]: the decoder
/// keeps no state.
#[cfg(feature = "alloc")]
pub fn decode_base64(
    token: &[u8],
) -> Result<Option<alloc::vec::Vec<u8>>, alloc::collections::TryReserveError> {
    let mut len = 0;
    // SAFETY: a null buffer of no bytes asks for the decoded length alone; `token` is read for its
    // length and `len` is a live out-pointer.
    let rc = unsafe {
        ffi::mbedtls_base64_decode(ptr::null_mut(), 0, &mut len, token.as_ptr(), token.len())
    };
    if rc == 0 {
        // A null buffer is answered with success only for a token that spells no byte.
        return Ok(Some(alloc::vec::Vec::new()));
    }
    if rc != ffi::BASE64_BUFFER_TOO_SMALL {
        return Ok(None);
    }
    let mut out = alloc::vec::Vec::new();
    out.try_reserve_exact(len)?;
    out.resize(len, 0);
    // SAFETY: `out` is the `len` bytes the first call asked for; `token` and `len` as above.
    let rc = unsafe {
        ffi::mbedtls_base64_decode(
            out.as_mut_ptr(),
            out.len(),
            &mut len,
            token.as_ptr(),
            token.len(),
        )
    };
    Ok((rc == 0 && len == out.len()).then_some(out))
}

/// The most bytes the certificate of a made identity is, DER: [`make_identity_der`]'s buffer.
pub const MADE_CERT_DER_MAX: usize = 1024;

/// The most bytes the key of a made identity is, SEC1 DER (a P-256 key is 121).
pub const MADE_KEY_DER_MAX: usize = 256;

/// An identity made to be provisioned to the device that makes it, written out once: a P-256 key
/// and a certificate self-signed over it whose subject and issuer are `subject`, the certificate
/// as DER into `cert` and the key as SEC1 DER into `key`, each handed back as the part of its
/// buffer it fills. Armoured as PEM ([`pem`]), the two are what [`Identity::from_pem`] reads, so a
/// node that is provisioned with them proves the zid their key names.
///
/// This is the one door through which a key leaves the library, and it leaves only into the
/// caller's buffer: the key store's copy is destroyed before this returns, so `key` holds the only
/// one. The caller writes it to the device's own file and wipes the buffer. On a failure `key` is
/// wiped. Before [`start`], [`TlsError::State`].
pub fn make_identity_der<'c, 'k>(
    subject: &CStr,
    cert: &'c mut [u8],
    key: &'k mut [u8],
) -> Result<(&'c [u8], &'k [u8]), TlsError> {
    let (mut cert_len, mut key_len) = (0usize, 0usize);
    // SAFETY: `subject` is NUL-terminated; both buffers are live and writable for their lengths,
    // and the two lengths are live out-pointers.
    check(unsafe {
        ffi::wz_tls_identity_make_der(
            subject.as_ptr(),
            cert.as_mut_ptr(),
            cert.len(),
            &mut cert_len,
            key.as_mut_ptr(),
            key.len(),
            &mut key_len,
        )
    })?;
    Ok((&cert[..cert_len], &key[..key_len]))
}

/// What a PEM block holds, which names its armour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PemLabel {
    /// An X.509 certificate.
    Certificate,
    /// An elliptic-curve private key, SEC1 (RFC 5915): what [`make_identity_der`] writes.
    EcPrivateKey,
}

impl PemLabel {
    const fn name(self) -> &'static str {
        match self {
            Self::Certificate => "CERTIFICATE",
            Self::EcPrivateKey => "EC PRIVATE KEY",
        }
    }
}

/// `der` armoured as PEM (RFC 7468), each line handed to `line` without its newline. Written with
/// no allocation, for an image's console or a file written a line at a time.
pub fn pem(label: PemLabel, der: &[u8], mut line: impl FnMut(fmt::Arguments<'_>)) {
    line(format_args!("-----BEGIN {}-----", label.name()));
    // 48 bytes of DER are one 64-character line of base64, PEM's line length.
    for chunk in der.chunks(48) {
        line(format_args!("{}", Base64(chunk)));
    }
    line(format_args!("-----END {}-----", label.name()));
}

/// Bytes in standard base64 (RFC 4648, with padding).
struct Base64<'a>(&'a [u8]);

impl fmt::Display for Base64<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const ALPHABET: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        for group in self.0.chunks(3) {
            let b = [
                group[0],
                group.get(1).copied().unwrap_or(0),
                group.get(2).copied().unwrap_or(0),
            ];
            let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
            for i in 0..4 {
                if i <= group.len() {
                    let index = (n >> (18 - 6 * i)) & 0x3f;
                    fmt::Write::write_char(f, char::from(ALPHABET[index as usize]))?;
                } else {
                    fmt::Write::write_char(f, '=')?;
                }
            }
        }
        Ok(())
    }
}

/// Where a program keeps its identity for as long as it runs: a `static` the image declares, made
/// once and lent for the program, which is the borrow a [`crate::stream::TlsDial`] holds.
pub struct IdentitySlot {
    /// Turned on by the one fill that makes the identity, before it is made, so two fills at once
    /// make one identity and the other is refused rather than lent the winner's; turned off again
    /// when the make fails, which leaves the slot to a later fill.
    claimed: AtomicBool,
    /// Written once, by the fill that holds the claim, and read only by that fill.
    cell: OnceCell<Identity>,
}

// SAFETY: single-threaded by contract, as the library is without `host-lock`: the slot and the
// identity it lends are reached from one thread.
#[cfg(not(feature = "host-lock"))]
unsafe impl Sync for IdentitySlot {}
// SAFETY: `cell` is reached only by the fill that won `claimed` (an atomic read-modify-write, so
// one fill at a time holds it), which writes it once and reads it back; a later fill is refused at
// the claim and never reaches it, and a claim given back after a failed make left it untouched.
// What leaves the slot is a shared borrow of the identity, which is `Sync` under `host-lock`.
#[cfg(feature = "host-lock")]
unsafe impl Sync for IdentitySlot {}

impl IdentitySlot {
    /// An empty slot.
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        Self {
            claimed: AtomicBool::new(false),
            cell: OnceCell::new(),
        }
    }

    /// Generate the program's identity ([`Identity::generate`]) into the slot and lend it. A
    /// second call is [`TlsError::State`]: a program has one identity.
    pub fn generate(&'static self, subject: &CStr) -> Result<&'static Identity, TlsError> {
        self.fill(|| Identity::generate(subject))
    }

    /// Take the program's identity from what was provisioned to it ([`Identity::from_pem`]: the
    /// certificate chain and its key, PEM) into the slot and lend it. The texts are parsed into the
    /// channel's own memory, so the caller may wipe them once this returns. A second call is
    /// [`TlsError::State`], as for [`Self::generate`].
    pub fn from_pem(
        &'static self,
        chain: &CStr,
        key: &CStr,
    ) -> Result<&'static Identity, TlsError> {
        self.fill(|| Identity::from_pem(chain, key))
    }

    /// Make the identity with `make` into the slot, unless a fill holds the claim or already made
    /// it. A failed make gives the claim back.
    fn fill(
        &'static self,
        make: impl FnOnce() -> Result<Identity, TlsError>,
    ) -> Result<&'static Identity, TlsError> {
        if self
            .claimed
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return Err(TlsError::State);
        }
        let made = make();
        if made.is_err() {
            self.claimed.store(false, Ordering::Release);
        }
        self.cell.set(made?).map_err(|_| TlsError::State)?;
        self.cell.get().ok_or(TlsError::State)
    }
}

impl Drop for Identity {
    fn drop(&mut self) {
        // SAFETY: this identity's own pointer, freed once; a session borrowing it cannot outlive
        // it (`Session<'id, _>`).
        unsafe { ffi::wz_tls_identity_free(self.raw.as_ptr()) }
    }
}

/// The roots a chain session verifies a peer's certificate against, and the time it holds the
/// chain's validity dates to.
pub struct Trust {
    raw: NonNull<ffi::Trust>,
}

// SAFETY: as `Identity`'s: the trust owns its C object alone, and every call that reaches it,
// its drop's included, holds the library's lock.
#[cfg(feature = "host-lock")]
unsafe impl Send for Trust {}
// SAFETY: as `Send`. A shared trust is read by the sessions that borrow it and written by
// `Trust::set_now`, each a call under the lock, so no two of them overlap.
#[cfg(feature = "host-lock")]
unsafe impl Sync for Trust {}

impl Trust {
    /// The certificates of `roots` (PEM, one or more) as the trust anchors. `now` is the Unix
    /// time (seconds) every certificate of a chain must be valid at; `None` is a device that has
    /// no clock, for which no date is a verdict (the library is built without one).
    pub fn roots(roots: &CStr, now: Option<i64>) -> Result<Self, TlsError> {
        let roots = roots.to_bytes_with_nul();
        let mut raw = ptr::null_mut();
        // SAFETY: a live out-pointer and a NUL-terminated buffer read for its length.
        check(unsafe {
            ffi::wz_tls_trust_from_pem(
                &mut raw,
                roots.as_ptr(),
                roots.len(),
                c_int::from(now.is_some()),
                now.unwrap_or(0),
            )
        })?;
        NonNull::new(raw)
            .map(|raw| Trust { raw })
            .ok_or(TlsError::State)
    }

    /// Move the time every certificate of a chain is held to (`now` as in [`Trust::roots`]). A
    /// program that lives long and dials again states the time of each dial, so a certificate
    /// that expired while it ran is refused at the next handshake and not accepted for as long as
    /// the program lives. The change is the next handshake's: not for a session in its
    /// handshake, which the library's lock (`host-lock`) or a single thread keeps apart.
    pub fn set_now(&self, now: Option<i64>) {
        // SAFETY: this trust's own live pointer; the C side writes two plain fields.
        unsafe {
            ffi::wz_tls_trust_set_now(
                self.raw.as_ptr(),
                c_int::from(now.is_some()),
                now.unwrap_or(0),
            );
        }
    }
}

impl Drop for Trust {
    fn drop(&mut self) {
        // SAFETY: this trust's own pointer, freed once; a session borrowing it cannot outlive it
        // (`Session<'id, _>`).
        unsafe { ffi::wz_tls_trust_free(self.raw.as_ptr()) }
    }
}

/// The most bytes of a pre-shared key a session holds: Mbed TLS's bound in a build whose hashes are
/// SHA-256 alone (`MBEDTLS_PSK_MAX_LEN`, `vendor/mbedtls/include/mbedtls/ssl.h` @
/// `#define MBEDTLS_PSK_MAX_LEN 32 /* 256 bits */`).
#[cfg(feature = "psk")]
pub const PSK_KEY_MAX: usize = 32;

/// The most bytes of the identity a pre-shared key is named by.
#[cfg(feature = "psk")]
pub const PSK_IDENTITY_MAX: usize = 128;

/// The versions of TLS a stream session of a pre-shared key offers and takes
/// ([`Session::open_psk`]).
#[cfg(feature = "psk")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PskVersions {
    /// TLS 1.3 alone.
    Tls13,
    /// TLS 1.3, and TLS 1.2 with a peer that speaks no TLS 1.3: a session on TLS 1.2 has no
    /// forward secrecy. Two ends that speak TLS 1.3 run it whichever of these each states.
    #[cfg(feature = "psk-legacy-suite")]
    FromTls12,
}

#[cfg(feature = "psk")]
impl PskVersions {
    /// `key` as the C side reads it for a session of these versions.
    fn stated_of(self, key: ffi::PskRef) -> ffi::PskRef {
        match self {
            Self::Tls13 => key,
            #[cfg(feature = "psk-legacy-suite")]
            Self::FromTls12 => ffi::PskRef { tls12: 1, ..key },
        }
    }
}

/// A pre-shared key (RFC 4279) and the identity it is named by, each held in a buffer of its own
/// (nothing here allocates). The key's bytes are wiped when the value is dropped.
#[cfg(feature = "psk")]
pub struct Psk {
    key: Held<PSK_KEY_MAX>,
    identity: Held<PSK_IDENTITY_MAX>,
}

/// At most `N` bytes in a buffer of their own.
#[cfg(feature = "psk")]
struct Held<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

#[cfg(feature = "psk")]
impl<const N: usize> Held<N> {
    /// Whether the buffer takes `bytes`, at least one of them.
    const fn fits(bytes: &[u8]) -> bool {
        !bytes.is_empty() && bytes.len() <= N
    }

    /// `bytes`, which the buffer takes ([`Self::fits`]).
    const fn of(bytes: &[u8]) -> Self {
        let mut held = Self {
            bytes: [0; N],
            len: bytes.len(),
        };
        held.bytes
            .split_at_mut(bytes.len())
            .0
            .copy_from_slice(bytes);
        held
    }
}

#[cfg(feature = "psk")]
impl Psk {
    /// The key `key` named by `identity`. A key or an identity of no bytes, or one longer than
    /// its buffer ([`PSK_KEY_MAX`], [`PSK_IDENTITY_MAX`]), is [`TlsError::NoTrust`].
    pub const fn new(key: &[u8], identity: &[u8]) -> Result<Self, TlsError> {
        if !Self::fits(key, identity) {
            return Err(TlsError::NoTrust);
        }
        Ok(Self::filled(key, identity))
    }

    /// The key `key` named by `identity` that a program's build states, made when it compiles so
    /// that the program lends it from a `static`: a key or an identity [`Self::new`] refuses
    /// stops the build (and panics where it is made at run time).
    pub const fn stated(key: &[u8], identity: &[u8]) -> Self {
        assert!(
            Self::fits(key, identity),
            "a pre-shared key or its identity is empty or longer than its buffer"
        );
        Self::filled(key, identity)
    }

    /// Whether `key` and `identity` each hold at least one byte and fit their buffers.
    const fn fits(key: &[u8], identity: &[u8]) -> bool {
        Held::<PSK_KEY_MAX>::fits(key) && Held::<PSK_IDENTITY_MAX>::fits(identity)
    }

    /// The value of `key` and `identity`, which fit their buffers ([`Self::fits`]).
    const fn filled(key: &[u8], identity: &[u8]) -> Self {
        Self {
            key: Held::of(key),
            identity: Held::of(identity),
        }
    }

    /// The key and its identity as the C side reads them, borrowed from this value, beside what
    /// configures a session of them.
    fn raw(&self, configure: ffi::PskConfigure) -> ffi::PskRef {
        ffi::PskRef {
            key: self.key.bytes.as_ptr(),
            key_len: self.key.len,
            identity: self.identity.bytes.as_ptr(),
            identity_len: self.identity.len,
            #[cfg(feature = "psk-legacy-suite")]
            tls12: 0,
            configure,
        }
    }

    /// The identity the key is named by.
    pub fn identity(&self) -> &[u8] {
        &self.identity.bytes[..self.identity.len]
    }
}

#[cfg(feature = "psk")]
impl Drop for Psk {
    // One body for every holder of a key: its loop is written out byte by byte.
    #[inline(never)]
    fn drop(&mut self) {
        for byte in &mut self.key.bytes {
            // SAFETY: a live byte of this value's own buffer; the volatile write keeps the wipe
            // from being dropped as a store nothing reads.
            unsafe { ptr::write_volatile(byte, 0) };
        }
    }
}

/// The largest datagram a DTLS session sends, UDP's and IP's headers aside: every record and every
/// fragment of a handshake flight fits one ([`Session::dial_dtls_psk`]).
#[cfg(feature = "dtls")]
pub const DTLS_DATAGRAM_MAX: usize = ffi::DTLS_DATAGRAM_MAX;

/// The longest transport address a DTLS server binds its cookies to ([`Session::accept_dtls_psk`]).
#[cfg(feature = "dtls")]
pub const DTLS_PEER_MAX: usize = ffi::DTLS_PEER_MAX;

/// The key a DTLS server's cookies (RFC 6347 section 4.2.1) are made and checked with: one for a
/// listener and every session it accepts, a fresh random key in the PSA key store, destroyed when
/// the value is dropped. A session keeps the key's id and borrows nothing: one that outlives the
/// cookies fails every cookie, as the key store refuses a destroyed key.
#[cfg(feature = "dtls")]
pub struct Cookies {
    raw: NonNull<ffi::Cookies>,
}

// SAFETY: as `Identity`'s: the cookies own their C object alone, and every call that reaches it
// holds the library's lock.
#[cfg(all(feature = "dtls", feature = "host-lock"))]
unsafe impl Send for Cookies {}
// SAFETY: as `Send`; a session opened with the cookies reads them inside its open, under the lock.
#[cfg(all(feature = "dtls", feature = "host-lock"))]
unsafe impl Sync for Cookies {}

#[cfg(feature = "dtls")]
impl Cookies {
    /// A new cookie key. Before [`start`], [`TlsError::State`].
    pub fn new() -> Result<Self, TlsError> {
        let mut raw = ptr::null_mut();
        // SAFETY: a live out-pointer.
        check(unsafe { ffi::wz_tls_cookies_new(&mut raw) })?;
        NonNull::new(raw)
            .map(|raw| Cookies { raw })
            .ok_or(TlsError::State)
    }
}

#[cfg(feature = "dtls")]
impl Drop for Cookies {
    fn drop(&mut self) {
        // SAFETY: these cookies' own pointer, freed once; no session holds it past its open.
        unsafe { ffi::wz_tls_cookies_free(self.raw.as_ptr()) }
    }
}

/// What the calls of a session of `T` are each handed: a transport of the type `T` names. A type
/// that is a [`Transport`] names itself; [`AnyTransport`] names whichever transport a call has.
pub trait Handed {
    /// The transport one call is handed, borrowed for `'t`.
    type At<'t>: Transport + ?Sized + 't
    where
        Self: 't;
}

impl<T: Transport> Handed for T {
    type At<'t>
        = T
    where
        T: 't;
}

/// The transport of a session whose calls are each handed whatever transport the caller has, as a
/// [`Lent`] that lives for the call: the session of a channel the stream over it hands the stream
/// below to (`stream::MbedChannel`).
pub enum AnyTransport {}

impl Handed for AnyTransport {
    type At<'t> = Lent<'t>;
}

wz_session_core::thin_fn! {
    /// [`Transport::send`] of a lent transport.
    struct SendCall: Fn(buf: &[u8]) -> Io;
}

wz_session_core::thin_fn! {
    /// [`Transport::recv`] of a lent transport.
    struct RecvCall: Fn(buf: &mut [u8]) -> Io;
}

/// A transport of any type, lent for one call as its two calls: what a `&dyn Transport` is but for
/// its table of functions, which a library loaded at any address writes as it is loaded.
pub struct Lent<'t> {
    send: SendCall<'t>,
    recv: RecvCall<'t>,
}

impl<'t> Lent<'t> {
    /// `io`, lent for as long as this value lives.
    pub fn of<T: Transport>(io: &'t T) -> Self {
        Self {
            send: SendCall::over(io, |io, buf| io.send(buf)),
            recv: RecvCall::over(io, |io, buf| io.recv(buf)),
        }
    }
}

impl Transport for Lent<'_> {
    fn send(&self, buf: &[u8]) -> Io {
        self.send.call(buf)
    }

    fn recv(&self, buf: &mut [u8]) -> Io {
        self.recv.call(buf)
    }
}

/// The transport a session's call was handed, from the context the library hands back: the place
/// of the `&T::At` the call holds, which is a reference whatever the transport's type.
///
/// # Safety
/// `ctx` is the context [`Session::with_io`] set for the call under way, which outlives `'a`.
unsafe fn transport<'a, T: Handed + 'a>(ctx: *mut c_void) -> &'a T::At<'a> {
    // SAFETY: the session sets `ctx` to the place of a live `&T::At` for the duration of the
    // call that reaches here (`Session::with_io`); its lifetime is that call's, which `'a` is
    // within.
    unsafe { *(ctx as *const &'a T::At<'a>) }
}

unsafe extern "C" fn send_on<T: Handed>(ctx: *mut c_void, buf: *const u8, len: usize) -> c_int {
    // SAFETY: `ctx` is the call's (`transport`), and `buf` is readable for `len` bytes.
    let (io, buf) = unsafe { (transport::<T>(ctx), core::slice::from_raw_parts(buf, len)) };
    io_result(io.send(buf))
}

/// The datagrams a DTLS session runs over: each [`Transport::send`] takes one whole datagram and
/// each [`Transport::recv`] returns one, and the clock times the retransmission of a flight the
/// peer did not answer.
#[cfg(feature = "dtls")]
pub trait Datagrams: Transport {
    /// Milliseconds of a monotonic clock.
    fn now_ms(&self) -> u64;
}

#[cfg(feature = "dtls")]
unsafe extern "C" fn now_on<T: Datagrams>(ctx: *mut c_void) -> u64 {
    // SAFETY: the library reads the clock only inside a call the session makes with `ctx` set
    // (`Session::with_io`).
    unsafe { transport::<T>(ctx) }.now_ms()
}

unsafe extern "C" fn recv_on<T: Handed>(ctx: *mut c_void, buf: *mut u8, len: usize) -> c_int {
    // SAFETY: as `send_on`, with `buf` writable for `len` bytes.
    let (io, buf) = unsafe {
        (
            transport::<T>(ctx),
            core::slice::from_raw_parts_mut(buf, len),
        )
    };
    io_result(io.recv(buf))
}

fn io_result(io: Io) -> c_int {
    match io {
        // A record is at most 2^14 bytes and its header, so a count always fits.
        Io::Done(n) => c_int::try_from(n).unwrap_or(c_int::MAX),
        Io::WouldBlock => ffi::IO_WOULD_BLOCK,
        Io::Failed => ffi::IO_FAILED,
    }
}

// Which end a session is, what a call came to, and the transport a call reaches: the stream over
// every channel names them (`wz_runtime_coop::tls_stream`), so a session's calls answer in its
// terms and run over the stream it hands them.
pub use wz_runtime_coop::tls_stream::{Io, Role, Step, Transport, Want};

/// A call's result: a count, a wait, or an error.
fn step(rc: c_int) -> Result<Step<usize>, TlsError> {
    match rc {
        ffi::WANT_READ => Ok(Step::Wait(Want::Read)),
        ffi::WANT_WRITE => Ok(Step::Wait(Want::Write)),
        rc => check(rc).map(|n| Step::Done(n as usize)),
    }
}

/// An opening of `role` that answers who the peer is by `answer`, over a byte stream, every
/// pointer null: each opener fills what its answer reads.
fn opening(role: Role, answer: c_int) -> ffi::Opening {
    ffi::Opening {
        role: match role {
            Role::Client => ffi::CLIENT,
            Role::Server => ffi::SERVER,
        },
        transport: ffi::STREAM,
        answer,
        own: ptr::null(),
        trust: ptr::null(),
        name: ptr::null(),
        #[cfg(feature = "psk")]
        psk: ptr::null(),
        #[cfg(feature = "dtls")]
        server: ptr::null(),
        #[cfg(feature = "dtls")]
        now_ms: None,
    }
}

/// What a client knows its server by ([`Session::open_chain`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerName<'a> {
    /// A host name: sent as the server's name and matched against the certificate's names.
    Host(&'a CStr),
    /// The address dialled: matched against the certificate's IP addresses and never sent, as
    /// no address is a server name (RFC 6066 section 3). The scope of a link-local end is no
    /// part of what a certificate can name, so it is not read.
    Address(IpAddr),
}

/// Who the peer of a stream session is answered by, and what that answer reads
/// ([`Session::open_by`]).
pub(crate) enum Answer<'id, 'n> {
    /// The zid of the key the peer proves, this end presenting the identity
    /// ([`Session::open`]).
    Zid(&'id Identity),
    /// A certificate chain against roots ([`Session::open_chain`]).
    Chain {
        own: Option<&'id Identity>,
        trust: Option<&'id Trust>,
        name: Option<ServerName<'n>>,
        check_name: bool,
    },
    /// A pre-shared key both ends prove, on one of the versions ([`Session::open_psk`]).
    #[cfg(feature = "psk")]
    Psk(&'n Psk, PskVersions, ffi::PskConfigure),
}

/// The bytes of `at` in network order, as a certificate's IP address holds them, and how many
/// of the 16 are its own: 4 for IPv4, 16 for IPv6.
fn address_octets(at: IpAddr) -> ([u8; 16], usize) {
    let mut octets = [0; 16];
    match at {
        IpAddr::V4(v4) => {
            octets[..4].copy_from_slice(&v4.octets());
            (octets, 4)
        }
        IpAddr::V6(v6) => (v6.octets(), 16),
    }
}

/// One TLS 1.3 session over the transport each call is handed (of the type `T` names,
/// [`Handed`]), presenting the identity it borrows. Opened by [`Session::open`] no chain is the verdict: once the handshake is done,
/// [`Session::peer_zid`] is the zid of the key the peer proved, for the caller to pin. Opened by
/// [`Session::open_chain`] the verdict is a certificate chain against roots, and the handshake
/// fails when it does not verify.
pub struct Session<'id, T: Handed> {
    raw: NonNull<ffi::Session>,
    _borrows: PhantomData<(&'id Identity, &'id Trust)>,
    _transport: PhantomData<fn(&T)>,
}

// SAFETY: a session owns its C object alone, and reaches it through `&mut self` or through a
// read, each a call under the library's lock (`ffi`), so a session moved to another thread is
// used there one call at a time and the library keeps no state of the thread it left (as
// `Identity`'s `Send` says). The transport it calls back is the one each call hands it, cleared
// before the call returns (`Session::with_io`), and the identity and the trust it borrows are
// `Sync` in this build. Not `Sync`: what shares a session between threads is the lock its
// holder keeps it under (`stream::SessionCell`).
#[cfg(feature = "host-lock")]
unsafe impl<T: Handed> Send for Session<'_, T> {}

impl<'id, T: Handed> Session<'id, T> {
    /// A session of `role` presenting `own`, the peer pinned by the zid of its key.
    pub fn open(role: Role, own: &'id Identity) -> Result<Self, TlsError> {
        Self::open_by(role, Answer::Zid(own))
    }

    /// A session of `role` whose peer is verified by a certificate chain.
    ///
    /// A client verifies the server's chain against `trust` (required) and presents `own` when it
    /// has one, which is mutual TLS. It knows the server by `name` ([`ServerName`]): a host name
    /// is sent whether or not it is checked, and the certificate must cover the name only when
    /// `check_name`, a mismatch alone forgiven otherwise; `None` sends no name and checks none.
    /// A server presents `own` (required) and, given a `trust`, requires the client's chain to
    /// verify against it; with none it asks the client for no certificate. A server reads neither
    /// `name` nor `check_name`. A role missing what it needs is [`TlsError::NoTrust`].
    pub fn open_chain(
        role: Role,
        own: Option<&'id Identity>,
        trust: Option<&'id Trust>,
        name: Option<ServerName<'_>>,
        check_name: bool,
    ) -> Result<Self, TlsError> {
        Self::open_by(
            role,
            Answer::Chain {
                own,
                trust,
                name,
                check_name,
            },
        )
    }

    /// A session of `role` whose ends prove the pre-shared key `psk` and present no certificate:
    /// TLS 1.3's external key with the ephemeral exchange beside it (`psk_dhe_ke`) and the suite
    /// TLS_AES_128_GCM_SHA256 alone; a hello of the key alone (`psk_ke`) is refused. Under
    /// `PskVersions::FromTls12` a peer that speaks no TLS 1.3 is met on TLS 1.2 and
    /// TLS_PSK_WITH_AES_128_GCM_SHA256. The open copies the key and
    /// its identity, so the session borrows neither. A client names the key by its identity and
    /// a server requires that identity; a peer of another key or identity fails the handshake.
    /// The peer has no zid of a key ([`Session::peer_zid`] is
    /// [`TlsError::NoPeerCertificate`]): the key it proved is the verdict.
    #[cfg(feature = "psk")]
    pub fn open_psk(role: Role, psk: &Psk, versions: PskVersions) -> Result<Self, TlsError> {
        Self::open_by(role, Answer::Psk(psk, versions, ffi::wz_tls_conf_psk))
    }

    /// A stream session of `role` that answers who the peer is by `answer`: the one opening every
    /// opener and every policy of a stream (`stream::MbedPolicy`) makes, so which answer a session
    /// takes is chosen once, here, and the C side reads it from the opening.
    pub(crate) fn open_by(role: Role, answer: Answer<'id, '_>) -> Result<Self, TlsError> {
        let mut how = opening(role, ffi::BY_ZID);
        let (octets, octets_len) = match answer {
            Answer::Chain {
                name: Some(ServerName::Address(at)),
                ..
            } => address_octets(at),
            _ => ([0; 16], 0),
        };
        let raw_name;
        #[cfg(feature = "psk")]
        let key;
        match answer {
            Answer::Zid(own) => how.own = own.raw.as_ptr(),
            Answer::Chain {
                own,
                trust,
                name,
                check_name,
            } => {
                raw_name = name.map(|name| ffi::ServerName {
                    host: match name {
                        ServerName::Host(host) => host.as_ptr(),
                        ServerName::Address(_) => ptr::null(),
                    },
                    address: octets.as_ptr(),
                    address_len: octets_len,
                    check: c_int::from(check_name),
                });
                how.answer = ffi::BY_CHAIN;
                how.own = own.map_or(ptr::null(), |id| id.raw.as_ptr());
                how.trust = trust.map_or(ptr::null(), |t| t.raw.as_ptr());
                how.name = raw_name.as_ref().map_or(ptr::null(), ptr::from_ref);
            }
            #[cfg(feature = "psk")]
            Answer::Psk(psk, versions, configure) => {
                key = versions.stated_of(psk.raw(configure));
                how.answer = ffi::BY_PSK;
                how.psk = &key;
            }
        }
        Self::open_as(&how)
    }

    /// A datagram session of `psk`: a client's, or with `server` the accepting end's, bound to
    /// the listener's cookies and the client's transport address.
    #[cfg(feature = "dtls")]
    fn open_dtls_psk(
        role: Role,
        psk: &Psk,
        server: Option<(&Cookies, &[u8])>,
    ) -> Result<Self, TlsError>
    where
        T: Datagrams,
    {
        let raw = psk.raw(ffi::wz_tls_conf_psk);
        let server = server.map(|(cookies, peer)| ffi::DtlsServer {
            cookies: cookies.raw.as_ptr().cast_const(),
            peer: peer.as_ptr(),
            peer_len: peer.len(),
        });
        Self::open_as(&ffi::Opening {
            transport: ffi::DATAGRAMS,
            psk: &raw,
            server: server.as_ref().map_or(ptr::null(), ptr::from_ref),
            now_ms: Some(now_on::<T>),
            ..opening(role, ffi::BY_PSK)
        })
    }

    /// Open the session `how` states over this session's transport callbacks.
    fn open_as(how: &ffi::Opening) -> Result<Self, TlsError> {
        let io = ffi::Io {
            ctx: ptr::null_mut(),
            send: send_on::<T>,
            recv: recv_on::<T>,
        };
        let mut raw = ptr::null_mut();
        // SAFETY: a live out-pointer; every pointer of `how` is null or live through the call,
        // an identity and a trust borrowed for the session's `'id` by the opener's signature,
        // cookies whose key's id, a name, a key and a peer address the library copies; an `Io`
        // it copies; and a clock it calls only inside a call that holds the transport.
        check(unsafe { ffi::wz_tls_session_open(&mut raw, how, &io) })?;
        NonNull::new(raw)
            .map(|raw| Session {
                raw,
                _borrows: PhantomData,
                _transport: PhantomData,
            })
            .ok_or(TlsError::State)
    }

    /// Run `call` with the session pointed at `io`, and point it nowhere after: the transport
    /// is reached only from inside a call that holds it.
    fn with_io<'t, R>(&mut self, io: &'t T::At<'t>, call: impl FnOnce(*mut ffi::Session) -> R) -> R
    where
        T: 't,
    {
        let s = self.raw.as_ptr();
        // SAFETY: a live session; `io`, and the place of it the context names, outlive the call
        // below, and the context is cleared before `io`'s borrow ends.
        unsafe { ffi::wz_tls_session_set_io_ctx(s, (&raw const io).cast_mut().cast()) };
        let out = call(s);
        // SAFETY: as above.
        unsafe { ffi::wz_tls_session_set_io_ctx(s, ptr::null_mut()) };
        out
    }

    /// Advance the handshake. Done once both ends proved their keys.
    pub fn handshake<'t>(&mut self, io: &'t T::At<'t>) -> Result<Step<()>, TlsError>
    where
        T: 't,
    {
        // SAFETY: a live session, pointed at a live transport.
        let rc = self.with_io(io, |s| unsafe { ffi::wz_tls_session_handshake(s) });
        step(rc).map(|done| match done {
            Step::Done(_) => Step::Done(()),
            Step::Wait(want) => Step::Wait(want),
        })
    }

    /// Why the handshake that just failed with `error` ended, where one end refused the other.
    #[cfg(feature = "vendored")]
    pub(crate) fn refusal(&self, error: TlsError) -> Option<crate::refusal::Refusal> {
        let mut seen = ffi::Refused::default();
        // SAFETY: a live session, and a place for the answer.
        unsafe { ffi::wz_tls_session_refused(self.raw.as_ptr(), &mut seen) };
        crate::refusal::Refusal::of(error, &seen)
    }

    /// The zid of the key the peer's certificate carries, once the handshake is done.
    pub fn peer_zid(&self) -> Result<Zid, TlsError> {
        let mut zid = [0u8; ffi::ZID_BYTES];
        // SAFETY: a live session and a 16-byte buffer.
        check(unsafe { ffi::wz_tls_session_peer_zid(self.raw.as_ptr(), zid.as_mut_ptr()) })?;
        Ok(zid)
    }

    /// Lend `read` the DER of the end certificate the peer presented, which the session keeps for
    /// its life; nothing for a peer that presented none.
    pub fn lend_peer_end(&self, read: &mut dyn FnMut(&[u8])) {
        let (mut der, mut len) = (ptr::null(), 0);
        // SAFETY: a live session and two places for its answer.
        let rc = unsafe { ffi::wz_tls_session_peer_end(self.raw.as_ptr(), &mut der, &mut len) };
        if rc == 0 && !der.is_null() {
            // SAFETY: the session keeps the certificate's `len` bytes at `der` while it lives,
            // and it is borrowed for the read.
            read(unsafe { core::slice::from_raw_parts(der, len) });
        }
    }

    /// The negotiated cipher suite, once the handshake is done.
    pub fn suite(&self) -> Option<&'static CStr> {
        // SAFETY: a live session; the name is a string of the library's static suite table, or
        // null.
        let name = unsafe { ffi::wz_tls_session_suite(self.raw.as_ptr()) };
        // SAFETY: a non-null name is NUL-terminated and lives for the program.
        (!name.is_null()).then(|| unsafe { CStr::from_ptr(name) })
    }

    /// Protect and send some of `buf`: how many bytes were taken.
    pub fn write<'t>(&mut self, io: &'t T::At<'t>, buf: &[u8]) -> Result<Step<usize>, TlsError>
    where
        T: 't,
    {
        // SAFETY: a live session pointed at a live transport, `buf` readable for its length.
        let rc = self.with_io(io, |s| unsafe {
            ffi::wz_tls_session_write(s, buf.as_ptr(), buf.len())
        });
        step(rc)
    }

    /// Read application data into `buf`: how many bytes, 0 when the peer ended the session.
    pub fn read<'t>(&mut self, io: &'t T::At<'t>, buf: &mut [u8]) -> Result<Step<usize>, TlsError>
    where
        T: 't,
    {
        // SAFETY: a live session pointed at a live transport, `buf` writable for its length.
        let rc = self.with_io(io, |s| unsafe {
            ffi::wz_tls_session_read(s, buf.as_mut_ptr(), buf.len())
        });
        step(rc)
    }

    /// Whether the session holds bytes a read returns without the transport.
    pub fn pending(&self) -> bool {
        // SAFETY: a live session; the call reads only its buffers.
        unsafe { ffi::wz_tls_session_pending(self.raw.as_ptr()) != 0 }
    }

    /// Tell the peer the session ends; best effort.
    pub fn close_notify<'t>(&mut self, io: &'t T::At<'t>)
    where
        T: 't,
    {
        // SAFETY: a live session pointed at a live transport.
        self.with_io(io, |s| unsafe { ffi::wz_tls_session_close_notify(s) });
    }
}

/// DTLS 1.2 (RFC 6347) over datagrams, whose ends prove one pre-shared key as
/// [`Session::open_psk`]'s do, on TLS 1.2's suite of a key, TLS_PSK_WITH_AES_128_GCM_SHA256. Each datagram either end sends holds at most
/// [`DTLS_DATAGRAM_MAX`] bytes, and a write of application data is one record, refused whole when
/// it is longer than [`Session::payload_max`]: a datagram is sent whole or not at all.
#[cfg(feature = "dtls")]
impl<'id, T: Datagrams> Session<'id, T> {
    /// The dialling end of a datagram session of `psk`.
    pub fn dial_dtls_psk(psk: &Psk) -> Result<Self, TlsError> {
        Self::open_dtls_psk(Role::Client, psk, None)
    }

    /// The accepting end of a datagram session of `psk`, for the client whose transport address
    /// is `peer` (1 to [`DTLS_PEER_MAX`] bytes; another length is [`TlsError::Code`] of the
    /// library's bad input). It requires a cookie made with `cookies` for `peer` of every client
    /// hello: one without is answered with a HelloVerifyRequest and nothing more
    /// ([`Session::cookie_requests`]), so a hello from a forged address costs the server no state
    /// and draws no flight larger than the hello.
    pub fn accept_dtls_psk(psk: &Psk, cookies: &Cookies, peer: &[u8]) -> Result<Self, TlsError> {
        Self::open_dtls_psk(Role::Server, psk, Some((cookies, peer)))
    }

    /// Milliseconds until the retransmission timer runs out, `Some(0)` once it has: the longest
    /// to wait for a datagram before asking the handshake again, which then sends the flight the
    /// peer did not answer. `None` while no timer runs.
    pub fn timer_ms(&mut self, io: &T) -> Option<u64> {
        // SAFETY: a live session pointed at a live transport, whose clock the call reads.
        let left = self.with_io(io, |s| unsafe { ffi::wz_tls_dtls_timer_ms(s) });
        u64::try_from(left).ok()
    }

    /// How many HelloVerifyRequests this server session has sent.
    pub fn cookie_requests(&self) -> u32 {
        // SAFETY: a live session; the call reads one counter.
        unsafe { ffi::wz_tls_dtls_cookie_requests(self.raw.as_ptr()) }
    }

    /// The most bytes of application data one write carries, once the handshake is done: one
    /// record of [`DTLS_DATAGRAM_MAX`] bytes at most, less what the record adds.
    pub fn payload_max(&self) -> usize {
        // SAFETY: a live session; the call reads its configuration.
        let max = unsafe { ffi::wz_tls_dtls_payload_max(self.raw.as_ptr()) };
        usize::try_from(max).unwrap_or(0)
    }
}

impl<T: Handed> Drop for Session<'_, T> {
    fn drop(&mut self) {
        // SAFETY: this session's own pointer, freed once.
        unsafe { free_session(self.raw) }
    }
}

/// Give the C side's session back, under the library's lock. One body whatever the session's
/// transport: a port's memory ends one for each place of its peers.
///
/// # Safety
/// `raw` is a live session's, which nothing reaches after.
#[inline(never)]
unsafe fn free_session(raw: NonNull<ffi::Session>) {
    // SAFETY: the caller's contract.
    unsafe { ffi::wz_tls_session_free(raw.as_ptr()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::net::{Ipv4Addr, Ipv6Addr};

    /// An address is handed to the library as the bytes a certificate's IP address holds: the
    /// four of IPv4, the sixteen of IPv6, an IPv4-mapped IPv6 address being sixteen, as a
    /// certificate that names it holds it.
    #[test]
    fn an_address_is_handed_on_as_the_bytes_a_certificate_holds() {
        let (v4, len) = address_octets(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 7)));
        assert_eq!((&v4[..len], len), (&[192, 0, 2, 7][..], 4));
        let at = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1);
        assert_eq!(address_octets(IpAddr::V6(at)), (at.octets(), 16));
        let mapped = Ipv4Addr::LOCALHOST.to_ipv6_mapped();
        assert_eq!(address_octets(IpAddr::V6(mapped)).1, 16);
    }

    /// A transport no byte crosses: the openings below are refused or opened, never stepped.
    #[cfg(feature = "vendored")]
    struct Nowhere;

    #[cfg(feature = "vendored")]
    impl Transport for Nowhere {
        fn send(&self, _: &[u8]) -> Io {
            Io::WouldBlock
        }

        fn recv(&self, _: &mut [u8]) -> Io {
            Io::WouldBlock
        }
    }

    /// A lent transport is the one it was made of: each call reaches that transport's own, with the
    /// bytes it was handed, and answers what it answered. Turned red by a `Lent` that hands on
    /// another place, or one of its calls for the other.
    #[test]
    fn a_lent_transport_calls_the_one_it_was_made_of() {
        struct Echo(core::cell::Cell<usize>);
        impl Transport for Echo {
            fn send(&self, buf: &[u8]) -> Io {
                self.0.set(self.0.get() + buf.len());
                Io::Done(buf.len())
            }
            fn recv(&self, buf: &mut [u8]) -> Io {
                buf.fill(0x5a);
                Io::Failed
            }
        }
        let echo = Echo(core::cell::Cell::new(1));
        let lent = Lent::of(&echo);
        assert_eq!(lent.send(&[1, 2, 3]), Io::Done(3));
        assert_eq!(echo.0.get(), 4);
        let mut read = [0; 2];
        assert_eq!(lent.recv(&mut read), Io::Failed);
        assert_eq!((read, echo.0.get()), ([0x5a; 2], 4));
    }

    /// An opening the C side does not make is refused before a session is made: an answer no
    /// build knows, a transport no build knows, datagrams answered by a certificate (or any
    /// datagrams, in a build without them), and a key a build without keys does not read. Turned
    /// red by an opener that reads an answer or a transport it does not know as another
    /// (`opening_refused` in `csrc/wz_tls.c`).
    #[cfg(feature = "vendored")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn an_opening_no_build_makes_is_refused() {
        const BAD_INPUT: i32 = -135;
        let _library = crate::tests::library();
        let own = Identity::generate(c"CN=wz-opening").expect("an identity");
        let by_zid = || ffi::Opening {
            own: own.raw.as_ptr(),
            ..opening(Role::Client, ffi::BY_ZID)
        };
        let refusal = |how: ffi::Opening| Session::<Nowhere>::open_as(&how).err();
        assert_eq!(refusal(by_zid()), None, "CONTROL: a pinned client opens");
        assert_eq!(
            refusal(ffi::Opening {
                answer: 3,
                ..by_zid()
            }),
            Some(TlsError::Code(BAD_INPUT)),
            "an answer no build knows"
        );
        for transport in [1, 2] {
            assert_eq!(
                refusal(ffi::Opening {
                    transport,
                    ..by_zid()
                }),
                Some(TlsError::Code(BAD_INPUT)),
                "transport {transport} by the zid of a key"
            );
        }
        #[cfg(feature = "psk")]
        let keyless = TlsError::NoTrust;
        #[cfg(not(feature = "psk"))]
        let keyless = TlsError::Code(BAD_INPUT);
        assert_eq!(
            refusal(ffi::Opening {
                answer: 2,
                ..by_zid()
            }),
            Some(keyless),
            "an answer by a key, none handed"
        );
        assert_eq!(
            refusal(ffi::Opening {
                own: ptr::null(),
                ..by_zid()
            }),
            Some(TlsError::NoTrust),
            "a pinned client presenting nothing"
        );
    }
}
