// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The VIEW keyexpr — a keyexpr that borrows the caller's string.
//!
//! zenoh-c's `z_view_keyexpr_from_str` ALIASES the `const char*` it is given
//! rather than copying it, and upstream's `z_put.c` relies on that: the string it
//! passes is `args.keyexpr`, which outlives the put. So does this one: a view is
//! the address and the length of the caller's bytes, kept in the view's own
//! 32 bytes, and it allocates nothing.
//!
//! An earlier form stored an owned copy on the heap behind the handle, as the
//! safe direction to differ in. It was not: a view has no release call (zenoh-c's
//! is a plain struct, there is no `z_view_keyexpr_drop`), so every view leaked its
//! copy, which a consumer's address-sanitizer sweep found as 56 bytes per call in
//! nine test targets. A copy that nothing can free is not a superset of the
//! contract.
//!
//! The contract is therefore zenoh-c's: the caller's string must outlive every
//! use of the view, and a program that changes its buffer after constructing the
//! view sees the change. A call that KEEPS the keyexpr (a declaration, a
//! subscription) copies it itself, as it did before.

use std::ffi::{c_char, CStr};
#[cfg(feature = "os-host")]
use std::sync::Arc;

use wz_capi_port::WireKey;

use crate::abi::{
    is_view_alias_handle, z_loaned_keyexpr_t, z_moved_keyexpr_t, z_owned_keyexpr_t,
    z_view_keyexpr_t, Handle,
};
use crate::ffi::guarded;
use crate::result::{ZResult, Z_EINVAL, Z_ENULL, Z_EPARSE, Z_OK};

/// What an owned keyexpr's handle holds (a view holds none): a key with its own text, a key
/// `z_declare_keyexpr` declared or a copy of one, which reads its text and its id at the
/// declaration's row, or a key that extends a declared one, which keeps its own text beside the
/// declaration it begins with. The keys made of a declared one share its declaration, as upstream's
/// do (`zenoh/src/api/key_expr.rs` @ `pub(crate) enum KeyExprInner<'a> {`).
pub(crate) enum KeyexprState {
    /// A key no declaration of this library holds: its own text, sent literal.
    Own(String),
    /// A key its declaration covers whole.
    #[cfg(feature = "os-host")]
    Declared(Arc<KeyDeclaration>),
    /// A key that begins with the one `declaration` covers and goes on past it, sent as the
    /// declaration's id and the bytes that follow.
    #[cfg(feature = "os-host")]
    Extended {
        text: String,
        declaration: Arc<KeyDeclaration>,
    },
}

/// A declaration `z_declare_keyexpr` made on `engine`'s session, the session it holds, and its hold
/// of it. The keys made of the declared one share this value, and the last to go gives the hold
/// back, which retracts the declaration unless an entity's row holds it still, as upstream's
/// declaration undeclares itself when its last holder drops it (`zenoh/src/api/key_expr.rs` @
/// `let _ = self.undeclare();`). The declaration's row keeps the key whole, and stands while the
/// hold counts it: the session's close leaves its rows where they lie
/// ([`SessionTables::close_keyexpr_counts`](wz_session_core::session_tables::SessionTables::close_keyexpr_counts)).
#[cfg(feature = "os-host")]
pub(crate) struct KeyDeclaration {
    engine: crate::session::EngineHold,
    hold: wz_capi_port::KeyHold,
}

#[cfg(feature = "os-host")]
impl KeyDeclaration {
    /// The declared key, read at the declaration's row.
    fn key(&self) -> &str {
        // SAFETY: the hold was taken of `engine`'s session, of the build's engine type, which this
        // keeps standing, and it is given back only as this goes.
        self.hold
            .row_address()
            .map_or("", |at| unsafe { crate::session::Engine::key_held(at) })
    }

    /// Whether `engine`'s session made the declaration: its id names nothing on another's.
    fn is_on(&self, engine: &crate::session::Engine) -> bool {
        std::ptr::eq::<crate::session::Engine>(&*self.engine, engine)
    }
}

#[cfg(feature = "os-host")]
impl Drop for KeyDeclaration {
    fn drop(&mut self) {
        std::mem::replace(&mut self.hold, wz_capi_port::KeyHold::NONE).release(&*self.engine);
    }
}

impl KeyexprState {
    /// A key no declaration of this library holds.
    pub(crate) fn new(keyexpr: String) -> Self {
        Self::Own(keyexpr)
    }

    /// The key's text: its own, or its declaration's row's key.
    pub(crate) fn text(&self) -> &str {
        match self {
            Self::Own(text) => text,
            #[cfg(feature = "os-host")]
            Self::Declared(declaration) => declaration.key(),
            #[cfg(feature = "os-host")]
            Self::Extended { text, .. } => text,
        }
    }

    /// The declaration the key begins with, whichever session made it.
    #[cfg(feature = "os-host")]
    fn declaration(&self) -> Option<&Arc<KeyDeclaration>> {
        match self {
            Self::Own(_) => None,
            Self::Declared(declaration) | Self::Extended { declaration, .. } => Some(declaration),
        }
    }

    /// `literal`, a key made of this one, sharing its declaration while it begins with the key
    /// that covers. A join whose canonical form no longer does is named by its text: the id would
    /// name another key's head.
    fn made_into(&self, literal: String) -> Self {
        #[cfg(feature = "os-host")]
        if let Some(declaration) = self.declaration() {
            let covered = declaration.key();
            if literal == covered {
                return Self::Declared(Arc::clone(declaration));
            }
            if literal.starts_with(covered) {
                return Self::Extended {
                    text: literal,
                    declaration: Arc::clone(declaration),
                };
            }
        }
        Self::Own(literal)
    }

    /// How a write of `engine`'s session names the key: by its declaration's id and the bytes past
    /// what it covers where that session made it, and by its text otherwise, as upstream names a
    /// key by its declaration only on the session that declared it
    /// (`zenoh/src/api/key_expr.rs` @ `Some(d) if d.session == *session => WireExpr {`).
    #[cfg(feature = "os-host")]
    fn wire(&self, engine: &crate::session::Engine) -> WireKey {
        let Some(declaration) = self.declaration().filter(|made| made.is_on(engine)) else {
            return WireKey::literal();
        };
        // SAFETY: the hold was taken of the declaration's session, which it keeps standing.
        match unsafe { declaration.hold.mapping_id() } {
            // The session closed: the id names nothing any more.
            0 => WireKey::literal(),
            id => WireKey::aliased_tail(
                id,
                self.text().len().saturating_sub(declaration.key().len()),
            ),
        }
    }
}

/// The key a declaration of this ABI answers its accessor with (`z_subscriber_keyexpr` and the
/// rest), where the engine's record of the declaration keeps it: a loaned keyexpr that aliases the
/// text the record's words `words` lend
/// ([`KeyLoan`](wz_session_core::session_tables::KeyLoan)), so the declaration's state keeps no
/// copy of its key, and the gravestone for a record that lends none. Kept by value in the boxed
/// state, so the address an accessor hands out lives as long as the declaration, which is
/// upstream's contract for those accessors.
///
/// # Safety
/// `words`, when some, are a loan the engine wrote in a record that stands while the value is read.
pub(crate) unsafe fn lent_key(
    words: Option<std::ptr::NonNull<[usize; wz_session_core::session_tables::KEY_LOAN_WORDS]>>,
) -> z_loaned_keyexpr_t {
    match words {
        // SAFETY: the caller's: the engine wrote the loan, whose text stays where the record keeps
        // it while the record stands.
        Some(words) => z_loaned_keyexpr_t::alias(unsafe {
            wz_session_core::session_tables::KeyLoan::lent_text(words)
        }),
        None => z_loaned_keyexpr_t::null_value(),
    }
}

/// The address an accessor hands out for `key`, a declaration's lent key ([`lent_key`]), while
/// its record stands (`standing`); null for the gravestone and for a record its session's close
/// let go of, whose text the key no longer reaches.
pub(crate) fn lent_key_at(key: &z_loaned_keyexpr_t, standing: bool) -> *const z_loaned_keyexpr_t {
    if !standing || key.handle.is_null() {
        return std::ptr::null();
    }
    key
}

/// Read the keyexpr behind a loaned handle.
///
/// # Safety
/// `ke` must be null or a valid loaned keyexpr whose handle is live.
pub(crate) unsafe fn keyexpr_str<'a>(ke: *const z_loaned_keyexpr_t) -> Option<&'a str> {
    if ke.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*ke).handle };
    if handle.is_null() {
        return None;
    }
    if is_view_alias_handle(handle) {
        // SAFETY: the caller's contract — a view's string is live while it is used.
        return unsafe { (*ke).alias_text() };
    }
    // SAFETY: a live `Box<KeyexprState>` this crate leaked.
    Some(unsafe { &*(handle as *const KeyexprState) }.text())
}

/// Construct a view keyexpr from a NUL-terminated string (zenoh-c
/// `z_view_keyexpr_from_str`).
///
/// # Safety
/// `this_` must be valid and writable; `expr` must be NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn z_view_keyexpr_from_str(
    this_: *mut z_view_keyexpr_t,
    expr: *const c_char,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // Always initialise the out-param before any fallible work, so a caller
        // that ignores the code sees a gravestone rather than a stale stack value.
        unsafe { *this_ = z_view_keyexpr_t::null_value() };
        // A NULL string is an invalid keyexpr, not a missing out-param: zenoh-c answers
        // `Z_EINVAL` and leaves the view empty (`z_view_keyexpr_from_substr`).
        if expr.is_null() {
            return Z_EINVAL;
        }
        // SAFETY: the caller's contract.
        let Ok(text) = (unsafe { CStr::from_ptr(expr) }).to_str() else {
            return Z_EINVAL;
        };
        // R311y564 — the CHECKED constructor REFUSES a non-canonical keyexpr,
        // which is what upstream does: the real `libzenohc.so` answers -1 for
        // `home/**/*/x` and for `home/$*/x` as well as for `home//x`. The
        // `_unchecked` sibling exists precisely because this one refuses, so
        // accepting everything here made the pair meaningless.
        if let Err(code) = require_canonical(text) {
            return code;
        }
        unsafe { *this_ = z_view_keyexpr_t::alias(text) };
        Z_OK
    })
}

/// Borrow a view keyexpr (zenoh-c `z_view_keyexpr_loan`).
///
/// # Safety
/// `this_` must be null or a valid view keyexpr.
#[no_mangle]
pub unsafe extern "C" fn z_view_keyexpr_loan(
    this_: *const z_view_keyexpr_t,
) -> *const z_loaned_keyexpr_t {
    this_ as *const z_loaned_keyexpr_t
}

/// Construct a view keyexpr WITHOUT canonicity validation (zenoh-c
/// `z_view_keyexpr_from_str_unchecked`).
///
/// Upstream returns `void`: the whole point of the export is that the caller has
/// asserted the string is already canonical, so there is no verdict to report.
/// `z_pong.c` uses it for its compile-time literal.
///
/// wz still refuses a NULL or non-UTF-8 pointer, because those are not "skipped
/// validation" but an unreadable argument — there is no keyexpr to alias at all.
/// The out-param is left in its gravestone state on that path, which is what a
/// caller's later `z_loan` reads as invalid.
///
/// # Safety
/// `this_` must be null or valid and writable; `s` must be null or
/// NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn z_view_keyexpr_from_str_unchecked(
    this_: *mut z_view_keyexpr_t,
    s: *const c_char,
) {
    if this_.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    unsafe { *this_ = z_view_keyexpr_t::null_value() };
    if s.is_null() {
        return;
    }
    // SAFETY: as above. NOT delegated to the checked constructor any more:
    // since R311y564 that one REFUSES a non-canonical keyexpr, and the whole
    // contract of this export is that the caller has already asserted
    // canonicity and wants no verdict.
    let Ok(text) = (unsafe { CStr::from_ptr(s) }).to_str() else {
        return;
    };
    // SAFETY: the slot was gravestoned above.
    unsafe { *this_ = z_view_keyexpr_t::alias(text) };
}

/// Construct a view keyexpr from a pointer plus LENGTH (zenoh-c
/// `z_view_keyexpr_from_substr`).
///
/// The length form rather than the NUL-terminated one, which `z_get.c` uses to
/// take a keyexpr out of the middle of a `keyexpr?parameters` selector its own
/// argument parser split — so the source bytes are NOT terminated at `len` and
/// reading them as a C string would swallow the parameters.
///
/// # Safety
/// `this_` must be valid and writable; `expr` must be null or point at `len`
/// readable bytes.
#[no_mangle]
pub unsafe extern "C" fn z_view_keyexpr_from_substr(
    this_: *mut z_view_keyexpr_t,
    expr: *const c_char,
    len: usize,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // The gravestone before any fallible work.
        unsafe { *this_ = z_view_keyexpr_t::null_value() };
        if expr.is_null() {
            return Z_EINVAL;
        }
        // SAFETY: the caller's contract — `len` readable bytes at `expr`.
        let bytes = unsafe { std::slice::from_raw_parts(expr as *const u8, len) };
        let Ok(text) = std::str::from_utf8(bytes) else {
            return Z_EINVAL;
        };
        if let Err(code) = require_canonical(text) {
            return code;
        }
        unsafe { *this_ = z_view_keyexpr_t::alias(text) };
        Z_OK
    })
}

/// `true` iff the two keyexprs INTERSECT (zenoh-c `z_keyexpr_intersects`).
///
/// Intersection, not inclusion and not equality: `z_storage.c` uses it to decide
/// which of its stored keys a wildcard query covers, so `demo/**` must intersect
/// `demo/a` in BOTH argument orders. Routed through the one matching SSOT
/// ([`wz_session_core::keyexpr_match`]) that the reply gate uses, rather than
/// re-derived.
///
/// # Safety
/// `left` and `right` must be null or valid loaned keyexprs.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_intersects(
    left: *const z_loaned_keyexpr_t,
    right: *const z_loaned_keyexpr_t,
) -> bool {
    crate::ffi::guard_val(false, || {
        // SAFETY: the caller's contract, delegated.
        let (Some(a), Some(b)) = (unsafe { keyexpr_str(left) }, unsafe { keyexpr_str(right) })
        else {
            return false;
        };
        wz_session_core::keyexpr_match::keyexpr_intersects(a, b)
    })
}

// --- the OWNED keyexpr family (R311y564) ------------------------------------
//
// Everything below produces or consumes a `z_owned_keyexpr_t`. It shares
// `KeyexprState` with the view family above, so `keyexpr_str` reads all three
// shapes; what differs is that a drop here FREES.

/// Build an owned keyexpr around `text`, writing it into `slot`.
///
/// # Safety
/// `slot` must be valid and writable.
unsafe fn install_owned(slot: *mut z_owned_keyexpr_t, text: String) {
    // SAFETY: the caller's contract.
    unsafe { install_state(slot, KeyexprState::new(text)) };
}

/// Write an owned keyexpr holding `state` into `slot`.
///
/// # Safety
/// `slot` must be valid and writable.
unsafe fn install_state(slot: *mut z_owned_keyexpr_t, state: KeyexprState) {
    let handle = Box::into_raw(Box::new(state)) as Handle;
    // SAFETY: the caller's contract.
    unsafe { *slot = z_owned_keyexpr_t::from_handle(handle) };
}

/// Read `len` bytes at `s` as UTF-8, or `None` for a null pointer / bad UTF-8.
///
/// # Safety
/// `s` must be null, or point at `len` readable bytes.
unsafe fn substr(s: *const c_char, len: usize) -> Option<&'static str> {
    if s.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let bytes = unsafe { std::slice::from_raw_parts(s as *const u8, len) };
    std::str::from_utf8(bytes).ok()
}

/// Canonize `text` in the ZENOH-C dialect, mapping wz's typed error onto the
/// code the real library returns.
///
/// Two facts here were MEASURED against `libzenohc.so` rather than chosen.
/// (1) The dialect: zenoh-c and zenoh-pico produce different canonical forms
/// for a `$*` inside a wild run, so this crate cannot use the default
/// (pico) one — see
/// [`KeyexprDialect`](wz_session_core::keyexpr_canon::KeyexprDialect).
/// (2) The code: upstream answers `-1` for EVERY canon failure — empty chunk,
/// reserved character, bare star mid-chunk — where wz's typed errors would
/// naturally have mapped onto distinct ones. A drop-in that returned `-2`
/// would break a caller comparing against `Z_EINVAL`.
pub(crate) fn canonize(text: &str) -> Result<String, ZResult> {
    wz_session_core::keyexpr_canon::canonize_keyexpr_in(
        text,
        wz_session_core::keyexpr_canon::KeyexprDialect::ZenohC,
    )
    .map(|canon| canon.as_str().to_owned())
    .map_err(|_| Z_EINVAL)
}

/// Construct an owned keyexpr from a NUL-terminated string (zenoh-c
/// `z_keyexpr_from_str`).
///
/// # Safety
/// `this_` must be valid and writable; `expr` must be null or NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_from_str(
    this_: *mut z_owned_keyexpr_t,
    expr: *const c_char,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // The gravestone before any fallible work.
        unsafe { *this_ = z_owned_keyexpr_t::null_value() };
        // A NULL string is an invalid keyexpr (zenoh-c: `Z_EINVAL`), not a missing out-param.
        if expr.is_null() {
            return Z_EINVAL;
        }
        // SAFETY: the caller's contract.
        let Ok(text) = (unsafe { CStr::from_ptr(expr) }).to_str() else {
            return Z_EINVAL;
        };
        if let Err(code) = require_canonical(text) {
            return code;
        }
        // SAFETY: `this_` is valid and currently a gravestone.
        unsafe { install_owned(this_, text.to_owned()) };
        Z_OK
    })
}

/// Construct an owned keyexpr from a counted string (zenoh-c
/// `z_keyexpr_from_substr`).
///
/// # Safety
/// `this_` must be valid and writable; `expr` must be null or point at `len`
/// readable bytes.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_from_substr(
    this_: *mut z_owned_keyexpr_t,
    expr: *const c_char,
    len: usize,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        unsafe { *this_ = z_owned_keyexpr_t::null_value() };
        // SAFETY: the caller's contract.
        let Some(text) = (unsafe { substr(expr, len) }) else {
            return Z_EINVAL;
        };
        if let Err(code) = require_canonical(text) {
            return code;
        }
        // SAFETY: as above.
        unsafe { install_owned(this_, text.to_owned()) };
        Z_OK
    })
}

/// Construct an owned keyexpr, CANONIZING the caller's buffer in place
/// (zenoh-c `z_keyexpr_from_str_autocanonize`).
///
/// The buffer is rewritten because upstream rewrites it: its `expr` is `char*`,
/// not `const char*`, and the canonical form is never longer than the input, so
/// the shortening is written back and the string re-terminated.
///
/// # Safety
/// `this_` must be valid and writable; `expr` must be null or a valid,
/// WRITABLE NUL-terminated buffer.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_from_str_autocanonize(
    this_: *mut z_owned_keyexpr_t,
    expr: *mut c_char,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        unsafe { *this_ = z_owned_keyexpr_t::null_value() };
        if expr.is_null() {
            return Z_EINVAL;
        }
        // SAFETY: the caller's contract.
        let Ok(text) = (unsafe { CStr::from_ptr(expr) }).to_str() else {
            return Z_EINVAL;
        };
        match canonize(text) {
            // SAFETY: `this_` is valid and currently a gravestone.
            Ok(canon) => {
                unsafe { install_owned(this_, canon) };
                Z_OK
            }
            Err(code) => code,
        }
    })
}

/// The counted form of [`z_keyexpr_from_str_autocanonize`] (zenoh-c
/// `z_keyexpr_from_substr_autocanonize`).
///
/// `len` is IN-OUT: the caller passes the input length and reads back the
/// canonical one.
///
/// # Safety
/// `this_` must be valid and writable; `start` must be null or point at `*len`
/// readable and writable bytes; `len` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_from_substr_autocanonize(
    this_: *mut z_owned_keyexpr_t,
    start: *mut c_char,
    len: *mut usize,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        unsafe { *this_ = z_owned_keyexpr_t::null_value() };
        if len.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract. The caller's BUFFER is deliberately
        // left alone — measured: the real `libzenohc.so` returns the canonical
        // form in the owned value and leaves `start` / `*len` untouched, and
        // only the VIEW autocanonize rewrites in place (it has to, because the
        // view aliases that buffer).
        let Some(text) = (unsafe { substr(start, *len) }) else {
            return Z_EINVAL;
        };
        match canonize(text) {
            // SAFETY: `this_` is valid and currently a gravestone.
            Ok(canon) => {
                unsafe { install_owned(this_, canon) };
                Z_OK
            }
            Err(code) => code,
        }
    })
}

/// `Ok` iff `text` is a key expression: non-empty and CANONICAL.
///
/// The verdict is `wz_session_core::keyexpr_canon::validate_keyexpr`, the
/// one validator the payload-declaration reader and the dissection library's
/// pattern door ask as well, so the constructors, [`z_keyexpr_is_canon`] and a
/// declaration cannot disagree about what a key expression is. It replaced
/// "canonizing it changes nothing", which gave the same answers (a test in
/// that module walks every text of up to seven bytes over the alphabet that
/// reaches each arm and holds the two to each other) but could say nothing
/// about WHERE a text fails, and a second reader of the grammar next to it was
/// how the declaration door came to accept six patterns this one refuses.
///
/// Every refusal is `Z_EINVAL`, as before: upstream answers `-1` for each way
/// a keyexpr can be wrong, and a drop-in comparing against it would break on a
/// finer code.
fn require_canonical(text: &str) -> Result<(), ZResult> {
    wz_session_core::keyexpr_canon::validate_keyexpr(text).map_err(|_| Z_EINVAL)
}

/// Canonize a keyexpr IN PLACE (zenoh-c `z_keyexpr_canonize`).
///
/// `len` is in-out. The rewrite is safe in place because canonization only ever
/// REMOVES chunks (`**/*` -> `**`) or shortens them (`$*$*` -> `$*`) — it never
/// grows — which is the same property upstream relies on for the `char*`
/// signature.
///
/// # Safety
/// `start` must be null or point at `*len` readable and writable bytes; `len`
/// must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_canonize(start: *mut c_char, len: *mut usize) -> ZResult {
    guarded(|| {
        if len.is_null() {
            return Z_ENULL;
        }
        // zenoh-c: "Key expression can not be constructed from null string", `Z_EINVAL`.
        if start.is_null() {
            return Z_EINVAL;
        }
        // SAFETY: the caller's contract.
        let Some(text) = (unsafe { substr(start, *len) }) else {
            return Z_EPARSE;
        };
        let canon = match canonize(text) {
            Ok(canon) => canon,
            Err(code) => return code,
        };
        debug_assert!(canon.len() <= text.len(), "canonization must not grow");
        // SAFETY: `canon.len() <= *len`, so the copy stays inside the caller's
        // buffer; the two regions may overlap, hence `copy` rather than
        // `copy_nonoverlapping`.
        unsafe {
            std::ptr::copy(canon.as_ptr(), start as *mut u8, canon.len());
            // The bytes the shortening freed are zeroed, as zenoh's in-place canonizer does
            // (`bytes[length..].fill(0)`): a caller that treats the buffer as a C string reads
            // the canonical text and a terminator, not the canonical text and a stale tail.
            std::ptr::write_bytes(
                (start as *mut u8).add(canon.len()),
                0,
                text.len() - canon.len(),
            );
            *len = canon.len();
        }
        Z_OK
    })
}

/// The NUL-terminated form of [`z_keyexpr_canonize`] (zenoh-c
/// `z_keyexpr_canonize_null_terminated`).
///
/// Re-terminates the buffer at the canonical length, so the caller's `char*`
/// stays a valid C string.
///
/// # Safety
/// `start` must be null or a valid, WRITABLE NUL-terminated buffer.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_canonize_null_terminated(start: *mut c_char) -> ZResult {
    guarded(|| {
        if start.is_null() {
            return Z_EINVAL;
        }
        // SAFETY: the caller's contract.
        let mut len = unsafe { CStr::from_ptr(start) }.to_bytes().len();
        // SAFETY: as above — `len` bytes are readable and writable.
        let code = unsafe { z_keyexpr_canonize(start, &mut len) };
        if code == Z_OK {
            // SAFETY: `len` is the canonical length, which is <= the original,
            // so the terminator lands inside the caller's buffer.
            unsafe { *start.add(len) = 0 };
        }
        code
    })
}

/// `Z_OK` iff `start[..len]` is already canonical (zenoh-c `z_keyexpr_is_canon`).
///
/// A RESULT rather than a bool, which is upstream's shape: the non-zero value
/// distinguishes "not canonical" from "not a keyexpr at all".
///
/// # Safety
/// `start` must be null or point at `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_is_canon(start: *const c_char, len: usize) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract.
        let Some(text) = (unsafe { substr(start, len) }) else {
            return if start.is_null() { Z_ENULL } else { Z_EPARSE };
        };
        // A VALID but non-canonical keyexpr and an ungrammatical one both
        // answer `-1` upstream; measured, and the reason `require_canonical`
        // maps every refusal onto the same code.
        match require_canonical(text) {
            Ok(()) => Z_OK,
            Err(code) => code,
        }
    })
}

/// String equality of two keyexprs (zenoh-c `z_keyexpr_equals`).
///
/// Equality, NOT intersection and NOT inclusion — `demo/**` equals only
/// `demo/**`. The three relations are separate exports because a caller
/// choosing between them is choosing between different answers.
///
/// # Safety
/// Both arguments must be null or valid loaned keyexprs.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_equals(
    left: *const z_loaned_keyexpr_t,
    right: *const z_loaned_keyexpr_t,
) -> bool {
    crate::ffi::guard_val(false, || {
        // SAFETY: the caller's contract.
        let (Some(a), Some(b)) = (unsafe { keyexpr_str(left) }, unsafe { keyexpr_str(right) })
        else {
            return false;
        };
        a == b
    })
}

/// `true` iff every key `right` matches is also matched by `left` (zenoh-c
/// `z_keyexpr_includes`).
///
/// Routed through the same matching SSOT as [`z_keyexpr_intersects`], so
/// inclusion and intersection cannot disagree about the grammar.
///
/// # Safety
/// Both arguments must be null or valid loaned keyexprs.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_includes(
    left: *const z_loaned_keyexpr_t,
    right: *const z_loaned_keyexpr_t,
) -> bool {
    crate::ffi::guard_val(false, || {
        // SAFETY: the caller's contract.
        let (Some(a), Some(b)) = (unsafe { keyexpr_str(left) }, unsafe { keyexpr_str(right) })
        else {
            return false;
        };
        wz_session_core::keyexpr_match::keyexpr_includes(a, b)
    })
}

/// `Z_KEYEXPR_INTERSECTION_LEVEL_DISJOINT` = 0 — no key matches both.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
pub const Z_KEYEXPR_INTERSECTION_LEVEL_DISJOINT: std::ffi::c_int = 0;
/// `Z_KEYEXPR_INTERSECTION_LEVEL_INTERSECTS` = 1 — some key matches both.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
pub const Z_KEYEXPR_INTERSECTION_LEVEL_INTERSECTS: std::ffi::c_int = 1;
/// `Z_KEYEXPR_INTERSECTION_LEVEL_INCLUDES` = 2 — every key matching the right
/// also matches the left.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
pub const Z_KEYEXPR_INTERSECTION_LEVEL_INCLUDES: std::ffi::c_int = 2;
/// `Z_KEYEXPR_INTERSECTION_LEVEL_EQUALS` = 3 — the two accept the same keys.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
pub const Z_KEYEXPR_INTERSECTION_LEVEL_EQUALS: std::ffi::c_int = 3;

/// The strongest set relation that holds between two keyexprs (zenoh-c
/// `z_keyexpr_relation_to`).
///
/// R311y568. The three predicates this crate already exports —
/// [`z_keyexpr_intersects`], [`z_keyexpr_includes`], [`z_keyexpr_equals`] —
/// answer the same question one bit at a time; this collapses them into
/// upstream's four-level ladder, which is what a router-shaped C program
/// switches on.
///
/// Routed through those SAME three rather than re-deriving the relation, so the
/// ladder and the predicates cannot disagree: a pair this reports as `EQUALS`
/// is exactly a pair `z_keyexpr_equals` accepts. The ladder is checked from the
/// STRONGEST end down, because the levels nest — equal implies includes implies
/// intersects — and reporting the first level that holds from the weak end would
/// answer `INTERSECTS` for an equal pair.
///
/// UNSTABLE-gated, because upstream gates it: `zenoh_commons.h:3697` wraps the
/// declaration in `#if defined(Z_FEATURE_UNSTABLE_API)`, so a zenoh-c built
/// without that axis neither declares nor defines it. That arm is the one
/// `zenoh-c-no-unstable-api` selects, and R2278 measured that it is NOT what a
/// consumer installs — the published archive is the `unstable-shm` build — so
/// this gate serves an arm wz can be BUILT for rather than the shipped one.
/// Exporting it unconditionally — which
/// this did for the length of one damage probe — makes wz's surface a SUPERSET
/// of the reference's on that arm, and the drop-in census cannot see that: it
/// measures reference-minus-wz and is blind by construction to the other
/// direction. R311y568 added the reverse assertion for exactly this.
///
/// # Safety
/// `left` and `right` must be null or valid loaned keyexprs.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_relation_to(
    left: *const z_loaned_keyexpr_t,
    right: *const z_loaned_keyexpr_t,
) -> std::ffi::c_int {
    crate::ffi::guard_val(Z_KEYEXPR_INTERSECTION_LEVEL_DISJOINT, || {
        // SAFETY: the caller's contract, delegated to the three predicates.
        unsafe {
            if z_keyexpr_equals(left, right) {
                Z_KEYEXPR_INTERSECTION_LEVEL_EQUALS
            } else if z_keyexpr_includes(left, right) {
                Z_KEYEXPR_INTERSECTION_LEVEL_INCLUDES
            } else if z_keyexpr_intersects(left, right) {
                Z_KEYEXPR_INTERSECTION_LEVEL_INTERSECTS
            } else {
                Z_KEYEXPR_INTERSECTION_LEVEL_DISJOINT
            }
        }
    })
}

/// Concatenate `left` with the raw bytes `right` (zenoh-c `z_keyexpr_concat`).
///
/// NO separator is inserted — that is what distinguishes this from
/// [`z_keyexpr_join`], and it is why `demo/` + `example` is the caller's job to
/// spell. The result is taken only as it is: one in canon form is the key, and
/// any other text is refused with `Z_EGENERIC`, as zenoh makes a concatenation
/// with `OwnedKeyExpr::try_from` (`zenoh/src/api/key_expr.rs` @
/// `key_expr: OwnedKeyExpr::try_from(format!("{self}{s}"))?,`) and zenoh-c
/// answers each refusal of it. A `*` meeting a `*` at the seam is refused too,
/// whatever the result is (`zenoh/src/api/key_expr.rs` @
/// `if self.ends_with('*') && s.starts_with('*') {`). `Z_EINVAL` for bytes that
/// are not UTF-8, and `Z_ENULL` for an argument that is not there.
///
/// # Safety
/// `this_` must be valid and writable; `left` must be null or a valid loaned
/// keyexpr; `right_start` must be null or point at `right_len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_concat(
    this_: *mut z_owned_keyexpr_t,
    left: *const z_loaned_keyexpr_t,
    right_start: *const c_char,
    right_len: usize,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        unsafe { *this_ = z_owned_keyexpr_t::null_value() };
        // SAFETY: the caller's contract.
        let Some(a) = (unsafe { keyexpr_str(left) }) else {
            return Z_ENULL;
        };
        if right_start.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        let Some(b) = (unsafe { substr(right_start, right_len) }) else {
            return Z_EINVAL;
        };
        let text = format!("{a}{b}");
        if (a.ends_with('*') && b.starts_with('*')) || require_canonical(&text).is_err() {
            return crate::result::Z_EGENERIC;
        }
        // SAFETY: `this_` is valid and currently a gravestone; `left` as the caller's contract.
        unsafe { install_state(this_, made_of(left, text)) };
        Z_OK
    })
}

/// Join two keyexprs with a `/` (zenoh-c `z_keyexpr_join`).
///
/// The joined text is canonized, and one no canonizing makes a key of is `Z_EGENERIC`: zenoh-c
/// answers every refusal of a join with it, where its constructors answer `Z_EINVAL`
/// (`src/keyexpr.rs` @ `match left.join(right.as_str()) {`, 1.10.2).
///
/// # Safety
/// `this_` must be valid and writable; both keyexprs must be null or valid
/// loaned keyexprs.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_join(
    this_: *mut z_owned_keyexpr_t,
    left: *const z_loaned_keyexpr_t,
    right: *const z_loaned_keyexpr_t,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        unsafe { *this_ = z_owned_keyexpr_t::null_value() };
        // SAFETY: the caller's contract.
        let (Some(a), Some(b)) = (unsafe { keyexpr_str(left) }, unsafe { keyexpr_str(right) })
        else {
            return Z_ENULL;
        };
        match canonize(&format!("{a}/{b}")) {
            // SAFETY: `this_` is valid and currently a gravestone; `left` as the caller's contract.
            Ok(text) => {
                unsafe { install_state(this_, made_of(left, text)) };
                Z_OK
            }
            Err(_) => crate::result::Z_EGENERIC,
        }
    })
}

/// Deep-copy a keyexpr into an owned one (zenoh-c `z_keyexpr_clone`).
///
/// A COPY, not a handle share: the source may be a view over a caller's buffer, which the clone
/// outlives. A declared source's declaration is shared (`zenoh-c/src/keyexpr.rs` @
/// `.write(this.as_rust_type_ref().clone());`), and stands until the last key that shares it is
/// undeclared or dropped, the source or a clone, so the clone's id names it whichever goes first.
///
/// # Safety
/// `dst` must be valid and writable; `this_` must be null or a valid loaned
/// keyexpr.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_clone(
    dst: *mut z_owned_keyexpr_t,
    this_: *const z_loaned_keyexpr_t,
) {
    crate::ffi::guard_val((), || {
        if dst.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        unsafe { *dst = z_owned_keyexpr_t::null_value() };
        // SAFETY: as above.
        let Some(text) = (unsafe { keyexpr_str(this_) }) else {
            return;
        };
        // SAFETY: `dst` is valid and currently a gravestone; `this_` as the caller's contract.
        unsafe { install_state(dst, made_of(this_, text.to_owned())) };
    });
}

/// Borrow an owned keyexpr (zenoh-c `z_keyexpr_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned keyexpr.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_loan(
    this_: *const z_owned_keyexpr_t,
) -> *const z_loaned_keyexpr_t {
    this_ as *const z_loaned_keyexpr_t
}

/// Free an owned keyexpr (zenoh-c `z_keyexpr_drop`).
///
/// Frees the state and gravestones the caller's slot. The last key of a declaration to go gives it
/// back to its session, as upstream's does (`KeyDeclaration`); `z_undeclare_keyexpr` differs in
/// answering whether the session it names could.
///
/// # Safety
/// `this_` must be null or a valid, writable moved keyexpr.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_drop(this_: *mut z_moved_keyexpr_t) {
    crate::abi::owned_row!(
        drop z_owned_keyexpr_t,
        z_moved_keyexpr_t,
        z_internal_keyexpr_null,
        z_internal_keyexpr_check,
        z_keyexpr_drop,
    );
    // SAFETY: the caller's contract; a live handle that is no view's alias is a leaked
    // `Box<KeyexprState>`.
    unsafe {
        crate::abi::retire(this_, |v| {
            if !is_view_alias_handle(v.handle) {
                drop(Box::from_raw(v.handle as *mut KeyexprState));
            }
        })
    };
}

/// `true` iff the owned keyexpr holds a value (zenoh-c
/// `z_internal_keyexpr_check`).
///
/// # Safety
/// `this_` must be null or a valid owned keyexpr.
#[no_mangle]
pub unsafe extern "C" fn z_internal_keyexpr_check(this_: *const z_owned_keyexpr_t) -> bool {
    crate::ffi::guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Zero an owned keyexpr (zenoh-c `z_internal_keyexpr_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned keyexpr.
#[no_mangle]
pub unsafe extern "C" fn z_internal_keyexpr_null(this_: *mut z_owned_keyexpr_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_keyexpr_t::null_value() };
    }
}

/// Gravestone a view keyexpr (zenoh-c `z_view_keyexpr_empty`).
///
/// # Safety
/// `this_` must be null or a valid, writable view keyexpr.
#[no_mangle]
pub unsafe extern "C" fn z_view_keyexpr_empty(this_: *mut z_view_keyexpr_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_view_keyexpr_t::null_value() };
    }
}

/// `true` iff the view keyexpr is the gravestone (zenoh-c
/// `z_view_keyexpr_is_empty`).
///
/// # Safety
/// `this_` must be null or a valid view keyexpr.
#[no_mangle]
pub unsafe extern "C" fn z_view_keyexpr_is_empty(this_: *const z_view_keyexpr_t) -> bool {
    crate::ffi::guard_val(true, || {
        // SAFETY: the caller's contract.
        this_.is_null() || unsafe { (*this_).handle }.is_null()
    })
}

/// Construct a view keyexpr, canonizing the caller's buffer in place (zenoh-c
/// `z_view_keyexpr_from_str_autocanonize`).
///
/// # Safety
/// `this_` must be valid and writable; `expr` must be null or a valid, WRITABLE
/// NUL-terminated buffer.
#[no_mangle]
pub unsafe extern "C" fn z_view_keyexpr_from_str_autocanonize(
    this_: *mut z_view_keyexpr_t,
    expr: *mut c_char,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        unsafe { *this_ = z_view_keyexpr_t::null_value() };
        // SAFETY: the caller's contract.
        let code = unsafe { z_keyexpr_canonize_null_terminated(expr) };
        if code != Z_OK {
            return code;
        }
        // SAFETY: still NUL-terminated after the in-place rewrite.
        unsafe { z_view_keyexpr_from_str(this_, expr) }
    })
}

/// The counted form of [`z_view_keyexpr_from_str_autocanonize`] (zenoh-c
/// `z_view_keyexpr_from_substr_autocanonize`).
///
/// # Safety
/// `this_` must be valid and writable; `start` must be null or point at `*len`
/// readable and writable bytes; `len` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_view_keyexpr_from_substr_autocanonize(
    this_: *mut z_view_keyexpr_t,
    start: *mut c_char,
    len: *mut usize,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        unsafe { *this_ = z_view_keyexpr_t::null_value() };
        if len.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        let code = unsafe { z_keyexpr_canonize(start, len) };
        if code != Z_OK {
            return code;
        }
        // SAFETY: `*len` now holds the canonical length.
        unsafe { z_view_keyexpr_from_substr(this_, start, *len) }
    })
}

/// The counted, UNVALIDATED view constructor (zenoh-c
/// `z_view_keyexpr_from_substr_unchecked`).
///
/// Upstream returns `void` — the caller has asserted canonicity, so there is no
/// verdict to report. See [`z_view_keyexpr_from_str_unchecked`] for why an
/// unreadable pointer still leaves a gravestone rather than a half-built view.
///
/// # Safety
/// `this_` must be null or valid and writable; `start` must be null or point at
/// `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn z_view_keyexpr_from_substr_unchecked(
    this_: *mut z_view_keyexpr_t,
    start: *const c_char,
    len: usize,
) {
    if this_.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    unsafe { *this_ = z_view_keyexpr_t::null_value() };
    // SAFETY: as above — see the NUL-terminated sibling for why this does not
    // delegate to the checked constructor.
    let Some(text) = (unsafe { substr(start, len) }) else {
        return;
    };
    // SAFETY: the slot was gravestoned above.
    unsafe { *this_ = z_view_keyexpr_t::alias(text) };
}

/// The state behind a loaned keyexpr that is not a view, `None` for null, a gravestone and a view,
/// which is never declared.
///
/// # Safety
/// `ke` must be null or a valid loaned keyexpr whose handle is live.
unsafe fn state_of<'a>(ke: *const z_loaned_keyexpr_t) -> Option<&'a KeyexprState> {
    if ke.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*ke).handle };
    if handle.is_null() || is_view_alias_handle(handle) {
        return None;
    }
    // SAFETY: a live `KeyexprState` this crate leaked.
    Some(unsafe { &*(handle as *const KeyexprState) })
}

/// `literal`, a key made of the one `from` lends ([`KeyexprState::made_into`]): with its own text
/// alone where that is a view.
///
/// # Safety
/// `from` must be null or a valid loaned keyexpr whose handle is live.
unsafe fn made_of(from: *const z_loaned_keyexpr_t, literal: String) -> KeyexprState {
    // SAFETY: the caller's contract.
    match unsafe { state_of(from) } {
        Some(state) => state.made_into(literal),
        None => KeyexprState::new(literal),
    }
}

/// How a write of `engine`'s session names the key `ke` lends ([`KeyexprState::wire`]): by its text
/// for a view.
///
/// # Safety
/// `ke` must be null or a valid loaned keyexpr whose handle is live.
#[cfg(feature = "os-host")]
pub(crate) unsafe fn keyexpr_wire(
    ke: *const z_loaned_keyexpr_t,
    engine: &crate::session::Engine,
) -> WireKey {
    // SAFETY: the caller's contract.
    unsafe { state_of(ke) }.map_or_else(WireKey::literal, |state| state.wire(engine))
}

/// The id a write of `engine`'s session names the key `ke` lends by, `None` for one it names by its
/// text: how a test reads [`keyexpr_wire`].
///
/// # Safety
/// `ke` must be null or a valid loaned keyexpr whose handle is live.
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
pub(crate) unsafe fn keyexpr_mapping(
    ke: *const z_loaned_keyexpr_t,
    engine: &crate::session::Engine,
) -> Option<wz_session_core::wire_id::ExprId> {
    // SAFETY: the caller's contract.
    let wire = unsafe { keyexpr_wire(ke, engine) };
    (!wire.is_literal()).then_some(wire.mapping_id)
}

/// The declaration that covers the key `ke` lends whole, as a declaration of an entity on
/// `engine`'s session names the caller's (`KeyStated`'s `held`): its id, its row and the key's
/// length. `None` for a view, a key no one declared, one declared on another session, whose id
/// names nothing on this one, and one its declaration covers in part, which the entity declares
/// whole as it does a key no one declared.
///
/// # Safety
/// `ke` must be null or a valid loaned keyexpr whose handle is live.
#[cfg(feature = "os-host")]
pub(crate) unsafe fn held_declaration(
    ke: *const z_loaned_keyexpr_t,
    engine: &crate::session::Engine,
) -> Option<wz_capi_port::HeldDeclaration> {
    // SAFETY: the caller's contract.
    let KeyexprState::Declared(declaration) = (unsafe { state_of(ke) })? else {
        return None;
    };
    if !declaration.is_on(engine) {
        return None;
    }
    Some(wz_capi_port::HeldDeclaration {
        declaration: wz_session_core::session_tables::KeyexprRef {
            // SAFETY: the hold was taken of `engine`'s session, which the caller holds.
            id: unsafe { declaration.hold.mapping_id() },
            row: declaration.hold.row(),
        },
        prefix_len: declaration.key().len(),
    })
}

/// Declare a keyexpr, binding it to a numerical id on every connected peer
/// (zenoh-c `z_declare_keyexpr`).
///
/// The id is announced on every live face and REPLAYED onto faces that connect
/// later, so a program that declares before its first peer still publishes aliased
/// to that peer.
///
/// Returns `Z_EINVAL` when the session has no id left to bind. Refusing beats
/// wrapping: a reused id would silently re-point a peer's live alias at a
/// different keyexpr.
///
/// # Safety
/// `session` must be a valid loaned session; `declared_key_expr` must be valid
/// and writable; `key_expr` must be null or a valid loaned keyexpr.
#[no_mangle]
pub unsafe extern "C" fn z_declare_keyexpr(
    session: *const crate::abi::z_loaned_session_t,
    declared_key_expr: *mut z_owned_keyexpr_t,
    key_expr: *const z_loaned_keyexpr_t,
) -> ZResult {
    guarded(|| {
        if declared_key_expr.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *declared_key_expr = z_owned_keyexpr_t::null_value() };
        // SAFETY: as above.
        let (Some(held), Some(literal)) =
            (unsafe { crate::session::session_handle(session) }, unsafe {
                keyexpr_str(key_expr)
            })
        else {
            return Z_ENULL;
        };
        let state = match declared_on(held, literal) {
            Ok(state) => state,
            Err(code) => return code,
        };
        // SAFETY: the slot was gravestoned above.
        unsafe { install_state(declared_key_expr, state) };
        Z_OK
    })
}

/// [`z_declare_keyexpr`]'s declaration on the cooperative engine's session: a hold of the
/// declaration, taken through the port and kept by the keys that share it ([`KeyDeclaration`]).
/// A session with no id left, or closed, binds nothing.
#[cfg(feature = "os-host")]
fn declared_on(
    held: &crate::session::SessionHandle,
    literal: &str,
) -> Result<KeyexprState, ZResult> {
    use wz_capi_port::SessionApi;
    let engine = held.engine();
    let hold = engine.acquire_keyexpr(literal).map_err(|_| Z_EINVAL)?;
    Ok(KeyexprState::Declared(Arc::new(KeyDeclaration {
        engine,
        hold,
    })))
}

/// Retract a keyexpr declaration (zenoh-c `z_undeclare_keyexpr`).
///
/// Consumes the moved value on EVERY path including the error ones — the state
/// is taken and the caller's slot gravestoned before the session is even
/// resolved, so a program that undeclares against a dead session still ends up
/// with a value it may safely drop again.
///
/// zenoh-c's answers, in its order (`zenoh-c/src/keyexpr.rs` @
/// `tracing::debug!("Attempted to undeclare dropped keyexpr");`): `Z_EINVAL` for a dropped
/// key, before the session is looked at, and `Z_EGENERIC` for any key the session refuses to
/// undeclare, one no declaration made among them (`zenoh/src/api/key_expr.rs` @
/// `Failed to undeclare {}, make sure`), and the session's own key once the session is closed
/// (`undeclared_on`).
///
/// # Safety
/// `session` must be a valid loaned session; `key_expr` must be null or a
/// valid, writable moved keyexpr.
#[no_mangle]
pub unsafe extern "C" fn z_undeclare_keyexpr(
    session: *const crate::abi::z_loaned_session_t,
    key_expr: *mut z_moved_keyexpr_t,
) -> ZResult {
    guarded(|| {
        if key_expr.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        let handle = unsafe { (*key_expr)._this.handle };
        unsafe { (*key_expr)._this = z_owned_keyexpr_t::null_value() };
        if handle.is_null() {
            return Z_EINVAL;
        }
        // A view moved as an owned key holds no declaration, and nothing of it is the key's to free.
        let state = if is_view_alias_handle(handle) {
            None
        } else {
            // SAFETY: every owned keyexpr's handle is a `Box::into_raw`.
            Some(unsafe { Box::from_raw(handle as *mut KeyexprState) })
        };
        // SAFETY: the caller's contract.
        let Some(held) = (unsafe { crate::session::session_handle(session) }) else {
            return Z_ENULL;
        };
        undeclared_on(held, state)
    })
}

/// [`z_undeclare_keyexpr`]'s retraction on the cooperative engine's session: the key goes, and the
/// last key of its declaration gives the hold back to the session that made it
/// ([`KeyDeclaration`]), on every path. A key no declaration covers whole, and one declared on
/// another session, are refused with zenoh's `Z_EGENERIC` (`zenoh/src/api/key_expr.rs` @
/// `as it was declared by another Session`). A closed session cannot tell its peers of the
/// retraction: the last key is refused with `Z_EGENERIC` too, and one whose declaration another key
/// shares answers `Z_OK`, as zenoh asks the closed session for its primitives for the last holder
/// alone (`zenoh/src/api/key_expr.rs` @
/// `Arc::get_mut(&mut d).map(|d| d.undeclare()).unwrap_or(Ok(()))`, and its `undeclare_prefix`,
/// `zenoh/src/api/session.rs` @ `trace!("undedeclare_prefix({expr_id})");`). An entity's hold of the
/// declaration is its row's, which this does not count among the sharers.
#[cfg(feature = "os-host")]
fn undeclared_on(
    held: &crate::session::SessionHandle,
    state: Option<Box<KeyexprState>>,
) -> ZResult {
    let Some(KeyexprState::Declared(declaration)) = state.map(|state| *state) else {
        return crate::result::Z_EGENERIC;
    };
    if !declaration.is_on(held.engine_ref()) {
        return crate::result::Z_EGENERIC;
    }
    let Some(last) = Arc::into_inner(declaration) else {
        return Z_OK;
    };
    drop(last);
    if held.engine_ref().is_closed() {
        return crate::result::Z_EGENERIC;
    }
    Z_OK
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::Z_EGENERIC;

    /// The substring constructor stops at `len` rather than at a NUL — the
    /// property `z_get.c` depends on when it points at the middle of a
    /// `keyexpr?parameters` selector.
    #[test]
    fn the_substr_constructor_stops_at_the_length_not_at_a_nul() {
        let selector = c"demo/example/**?value=1";
        let mut view = z_view_keyexpr_t::null_value();
        // SAFETY: `selector` is a live C string and `view` a live local.
        unsafe {
            assert_eq!(
                z_view_keyexpr_from_substr(&mut view, selector.as_ptr(), 15),
                Z_OK
            );
            let loaned = z_view_keyexpr_loan(&view);
            assert_eq!(
                keyexpr_str(loaned),
                Some("demo/example/**"),
                "the constructor read past its length into the parameters"
            );
        }
    }

    /// A view is the caller's bytes and nothing else: no heap block behind the handle (so
    /// there is nothing a view could leak), the same text read through the loan, and a change
    /// the caller makes to its buffer afterwards is what the view reads — zenoh-c's contract.
    #[test]
    fn a_view_aliases_the_callers_bytes_and_owns_nothing() {
        let mut buffer = *b"demo/a/b\0";
        // The caller's pointer, which it keeps writing through after the view exists.
        let bytes = buffer.as_mut_ptr();
        let mut view = z_view_keyexpr_t::null_value();
        // SAFETY: `buffer` is a live NUL-terminated buffer and `view` a live local.
        unsafe {
            assert_eq!(z_view_keyexpr_from_str(&mut view, bytes.cast()), Z_OK);
            assert!(
                is_view_alias_handle(view.handle),
                "a view's handle is the mark, not a heap block"
            );
            assert_eq!(keyexpr_str(z_view_keyexpr_loan(&view)), Some("demo/a/b"));
            assert!(!z_view_keyexpr_is_empty(&view));

            *bytes.add(5) = b'x';
            assert_eq!(
                keyexpr_str(z_view_keyexpr_loan(&view)),
                Some("demo/x/b"),
                "the view reads the caller's buffer, which is the caller's to change"
            );

            // A bitwise copy of a view is as good as the original: nothing in it is owned.
            let copy = std::ptr::read(&view);
            assert_eq!(keyexpr_str(z_view_keyexpr_loan(&copy)), Some("demo/x/b"));
        }
    }

    /// A concatenation is taken only as it is, as zenoh-c takes it: a result in canon form is the
    /// key, and one that is not is refused with `Z_EGENERIC` and the destination left null, never
    /// rewritten. A `*` meeting a `*` at the seam is refused even where the result is canon, and
    /// bytes that are not UTF-8 are `Z_EINVAL`. A join canonizes what it makes.
    /// Turned red by a concatenation that canonizes its result, that keeps one not in canon form,
    /// or that drops the seam rule, and by a join that refuses what it could canonize.
    #[test]
    fn a_concatenation_is_taken_only_as_it_is_and_a_join_is_canonized() {
        // SAFETY: the views alias literals, each key is a live local, and each key made is dropped
        // once.
        unsafe {
            let concat = |left: &CStr, right: &[u8]| {
                let mut view = z_view_keyexpr_t::null_value();
                assert_eq!(z_view_keyexpr_from_str(&mut view, left.as_ptr()), Z_OK);
                let mut made = z_owned_keyexpr_t::null_value();
                let rc = z_keyexpr_concat(
                    &mut made,
                    z_view_keyexpr_loan(&view),
                    right.as_ptr().cast(),
                    right.len(),
                );
                let text = keyexpr_str(z_keyexpr_loan(&made)).map(str::to_owned);
                z_keyexpr_drop((&mut made as *mut z_owned_keyexpr_t).cast());
                (rc, text)
            };
            for (left, right, whole) in [
                (c"a/b", "c", "a/bc"),
                (c"a/b", "/c", "a/b/c"),
                (c"a/*", "/b", "a/*/b"),
                (c"a/b", "/**/c/*", "a/b/**/c/*"),
            ] {
                assert_eq!(
                    concat(left, right.as_bytes()),
                    (Z_OK, Some(whole.to_owned())),
                    "{whole}"
                );
            }
            for (left, right) in [
                (c"a/**", "/*"),
                (c"a/b", "/$*"),
                (c"a/b", "//c"),
                (c"a/b", "/"),
                (c"a/*", "*/b"),
            ] {
                assert_eq!(
                    concat(left, right.as_bytes()),
                    (Z_EGENERIC, None),
                    "{left:?} and {right}"
                );
            }
            assert_eq!(concat(c"a/b", b"/\xff"), (Z_EINVAL, None));

            let mut left = z_view_keyexpr_t::null_value();
            let mut right = z_view_keyexpr_t::null_value();
            assert_eq!(z_view_keyexpr_from_str(&mut left, c"a/**".as_ptr()), Z_OK);
            assert_eq!(z_view_keyexpr_from_str(&mut right, c"*".as_ptr()), Z_OK);
            let mut made = z_owned_keyexpr_t::null_value();
            assert_eq!(
                z_keyexpr_join(
                    &mut made,
                    z_view_keyexpr_loan(&left),
                    z_view_keyexpr_loan(&right)
                ),
                Z_OK
            );
            assert_eq!(keyexpr_str(z_keyexpr_loan(&made)), Some("a/*/**"));
            z_keyexpr_drop((&mut made as *mut z_owned_keyexpr_t).cast());

            // A key no canonizing makes one of, which an unchecked view alone can hold.
            let mut ill_formed = z_view_keyexpr_t::null_value();
            z_view_keyexpr_from_str_unchecked(&mut ill_formed, c"a//b".as_ptr());
            for (left, right) in [(&left, &ill_formed), (&ill_formed, &right)] {
                let mut made = z_owned_keyexpr_t::null_value();
                assert_eq!(
                    z_keyexpr_join(
                        &mut made,
                        z_view_keyexpr_loan(left),
                        z_view_keyexpr_loan(right)
                    ),
                    Z_EGENERIC
                );
                assert!(!z_internal_keyexpr_check(&made), "nothing is left behind");
            }
        }
    }

    /// All four constructors alias, and the counted ones alias exactly `len` bytes.
    #[test]
    fn every_view_constructor_aliases() {
        let text = c"demo/example/**?value=1";
        let mut views = [
            z_view_keyexpr_t::null_value(),
            z_view_keyexpr_t::null_value(),
            z_view_keyexpr_t::null_value(),
            z_view_keyexpr_t::null_value(),
        ];
        // SAFETY: `text` is a live C string and the views live locals.
        unsafe {
            assert_eq!(
                z_view_keyexpr_from_str(&mut views[0], c"demo/a".as_ptr()),
                Z_OK
            );
            z_view_keyexpr_from_str_unchecked(&mut views[1], c"demo/b".as_ptr());
            assert_eq!(
                z_view_keyexpr_from_substr(&mut views[2], text.as_ptr(), 15),
                Z_OK
            );
            z_view_keyexpr_from_substr_unchecked(&mut views[3], text.as_ptr(), 12);
            let expected = ["demo/a", "demo/b", "demo/example/**", "demo/example"];
            for (view, want) in views.iter().zip(expected) {
                assert!(is_view_alias_handle(view.handle), "{want} is not an alias");
                assert_eq!(keyexpr_str(z_view_keyexpr_loan(view)), Some(want));
            }
        }
    }

    /// The bytes are re-read on every use, so a buffer the caller turns into something that
    /// is not UTF-8 reads as no keyexpr and not as undefined behaviour.
    #[test]
    fn a_view_over_bytes_that_stopped_being_utf8_reads_as_nothing() {
        let mut buffer = *b"demo/a/b\0";
        let bytes = buffer.as_mut_ptr();
        let mut view = z_view_keyexpr_t::null_value();
        // SAFETY: a live buffer and view.
        unsafe {
            assert_eq!(z_view_keyexpr_from_str(&mut view, bytes.cast()), Z_OK);
            *bytes.add(6) = 0xFF;
            assert_eq!(keyexpr_str(z_view_keyexpr_loan(&view)), None);
        }
    }

    /// The gravestone is still the one thing `is_empty` answers true for.
    #[test]
    fn the_empty_view_is_still_empty_and_an_alias_is_not() {
        let mut view = z_view_keyexpr_t::null_value();
        // SAFETY: a live view and a live C string.
        unsafe {
            assert!(z_view_keyexpr_is_empty(&view));
            assert_eq!(z_view_keyexpr_from_str(&mut view, c"demo/a".as_ptr()), Z_OK);
            assert!(!z_view_keyexpr_is_empty(&view));
            z_view_keyexpr_empty(&mut view);
            assert!(z_view_keyexpr_is_empty(&view));
            assert_eq!(keyexpr_str(z_view_keyexpr_loan(&view)), None);
        }
    }

    /// Intersection is SYMMETRIC and is not equality — the two properties
    /// `z_storage.c`'s wildcard get rests on.
    #[test]
    fn keyexpr_intersection_is_symmetric_and_is_not_equality() {
        let mut wild = z_view_keyexpr_t::null_value();
        let mut concrete = z_view_keyexpr_t::null_value();
        let mut other = z_view_keyexpr_t::null_value();
        // SAFETY: live locals and live C strings.
        unsafe {
            assert_eq!(
                z_view_keyexpr_from_str(&mut wild, c"demo/**".as_ptr()),
                Z_OK
            );
            assert_eq!(
                z_view_keyexpr_from_str(&mut concrete, c"demo/a/b".as_ptr()),
                Z_OK
            );
            assert_eq!(
                z_view_keyexpr_from_str(&mut other, c"other/a".as_ptr()),
                Z_OK
            );
            let (w, c, o) = (
                z_view_keyexpr_loan(&wild),
                z_view_keyexpr_loan(&concrete),
                z_view_keyexpr_loan(&other),
            );
            assert!(z_keyexpr_intersects(w, c));
            assert!(z_keyexpr_intersects(c, w), "intersection must be symmetric");
            assert!(!z_keyexpr_intersects(w, o));
            assert!(!z_keyexpr_intersects(std::ptr::null(), c));
            assert!(!z_keyexpr_intersects(c, std::ptr::null()));
        }
    }

    /// A key `z_declare_keyexpr` declared holds its declaration and no text of its own: its text
    /// and its id are read at the declaration's row, the one the session names the key by, and its
    /// text still is once the session is closed, whose close leaves the row where it lies. A key no
    /// declaration made holds its own text and names no id, and a declaration the closed session
    /// refuses leaves a gravestone. Turned red by a declared key read as no text or no id
    /// (`KeyexprState::text`, `KeyexprState::wire`), or one that keeps a copy of its own.
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_declared_key_reads_its_text_and_id_at_its_row_and_an_own_key_its_own() {
        use crate::session::quiet_peer::{close, engine_of, open};
        use crate::session::{z_close, z_session_loan, z_session_loan_mut};
        use wz_capi_port::KeyHolds;

        const KEY: &str = "wz/keyexpr/declared";
        let moved = |key: &mut z_owned_keyexpr_t| {
            (key as *mut z_owned_keyexpr_t).cast::<z_moved_keyexpr_t>()
        };
        // SAFETY: a session and keys this test makes, each a local, loaned for each call.
        unsafe {
            let mut session = open();
            let engine = engine_of(&session);
            let mut view = z_view_keyexpr_t::null_value();
            assert_eq!(
                z_view_keyexpr_from_str(&mut view, c"wz/keyexpr/declared".as_ptr()),
                Z_OK
            );
            let mut declared = z_owned_keyexpr_t::null_value();
            assert_eq!(
                z_declare_keyexpr(
                    z_session_loan(&session),
                    &mut declared,
                    z_view_keyexpr_loan(&view)
                ),
                Z_OK
            );
            let row = row_of(&declared);
            let id = engine.declared_prefix(row, KEY).map(|(id, _)| id);
            assert!(id.is_some(), "the session declares the key in the row");
            assert_eq!(
                keyexpr_mapping(z_keyexpr_loan(&declared), &engine),
                id,
                "the key names the row's id"
            );
            assert_eq!(
                keyexpr_mapping(z_view_keyexpr_loan(&view), &engine),
                None,
                "a view names no id"
            );
            assert_eq!(keyexpr_str(z_keyexpr_loan(&declared)), Some(KEY));

            let mut own = z_owned_keyexpr_t::null_value();
            assert_eq!(
                z_keyexpr_from_str(&mut own, c"wz/keyexpr/declared".as_ptr()),
                Z_OK
            );
            assert!(
                matches!(&*(own.handle as *const KeyexprState), KeyexprState::Own(_)),
                "a key no declaration made holds its own text"
            );
            assert_eq!(keyexpr_str(z_keyexpr_loan(&own)), Some(KEY));
            assert_eq!(
                keyexpr_mapping(z_keyexpr_loan(&own), &engine),
                None,
                "and names no id"
            );

            assert_eq!(
                z_close(z_session_loan_mut(&mut session), std::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(
                keyexpr_str(z_keyexpr_loan(&declared)),
                Some(KEY),
                "the closed session's row still keeps the key"
            );
            let mut refused = z_owned_keyexpr_t::null_value();
            assert_eq!(
                z_declare_keyexpr(
                    z_session_loan(&session),
                    &mut refused,
                    z_view_keyexpr_loan(&view)
                ),
                Z_EINVAL,
                "a closed session declares nothing"
            );
            assert!(!z_internal_keyexpr_check(&refused), "a gravestone");
            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(&session), moved(&mut declared)),
                crate::result::Z_EGENERIC,
                "the session's own key once the session is closed"
            );
            z_keyexpr_drop(moved(&mut own));
            close(session);
        }
    }

    /// The row of the declaration `key` holds, by which a test asks the session whether the
    /// declaration still stands.
    ///
    /// # Safety
    /// `key` is a live key `z_declare_keyexpr` made.
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    unsafe fn row_of(key: &z_owned_keyexpr_t) -> wz_session_core::session_tables::KeyexprHandle {
        let KeyexprState::Declared(declaration) = &*(key.handle as *const KeyexprState) else {
            panic!("a declared key holds its declaration and no text of its own");
        };
        declaration
            .hold
            .row()
            .expect("a hold of an open session names its row")
    }

    /// `text` declared on `session`.
    ///
    /// # Safety
    /// `session` is an open session.
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    unsafe fn declared(
        session: &crate::abi::z_owned_session_t,
        text: &std::ffi::CStr,
    ) -> z_owned_keyexpr_t {
        let mut view = z_view_keyexpr_t::null_value();
        assert_eq!(z_view_keyexpr_from_str(&mut view, text.as_ptr()), Z_OK);
        let mut key = z_owned_keyexpr_t::null_value();
        assert_eq!(
            z_declare_keyexpr(
                crate::session::z_session_loan(session),
                &mut key,
                z_view_keyexpr_loan(&view)
            ),
            Z_OK
        );
        key
    }

    /// `key` moved into the door that consumes it.
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    fn moved(key: &mut z_owned_keyexpr_t) -> *mut z_moved_keyexpr_t {
        (key as *mut z_owned_keyexpr_t).cast()
    }

    /// A key made of a declared one keeps its declaration, as zenoh's does: a copy
    /// (`zenoh-c/src/keyexpr.rs` @ `.write(this.as_rust_type_ref().clone());`) and what a
    /// concatenation or a join makes (`zenoh/src/api/key_expr.rs` @
    /// `declaration: self.declaration().clone(),`). The declaration stands past the undeclaration of
    /// the key it was made on, until the last key that shares it goes. A key its declaration covers
    /// in part is not one to undeclare. CONTROL: a view's copy holds none, and neither does a join
    /// whose canonical form no longer begins with the declared key. Turned red by a made key kept
    /// as its text alone, or by an undeclaration that retracts what another key still names.
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_key_made_of_a_declared_one_keeps_its_declaration() {
        use crate::session::quiet_peer::{close, engine_of, open};
        use crate::session::z_session_loan;
        use wz_capi_port::KeyHolds;

        const KEY: &str = "wz/keyexpr/shared";
        // SAFETY: a session and keys this test makes, each a local, loaned for each call.
        unsafe {
            let session = open();
            let engine = engine_of(&session);
            let mut key = declared(&session, c"wz/keyexpr/shared");
            let row = row_of(&key);
            let id = keyexpr_mapping(z_keyexpr_loan(&key), &engine);
            assert!(id.is_some(), "the declaration binds an id");

            let mut copy = z_owned_keyexpr_t::null_value();
            z_keyexpr_clone(&mut copy, z_keyexpr_loan(&key));
            let mut same = z_owned_keyexpr_t::null_value();
            assert_eq!(
                z_keyexpr_concat(&mut same, z_keyexpr_loan(&key), c"".as_ptr(), 0),
                Z_OK
            );
            let mut longer = z_owned_keyexpr_t::null_value();
            assert_eq!(
                z_keyexpr_concat(&mut longer, z_keyexpr_loan(&key), c"/a".as_ptr(), 2),
                Z_OK
            );
            let mut tail = z_view_keyexpr_t::null_value();
            assert_eq!(z_view_keyexpr_from_str(&mut tail, c"b".as_ptr()), Z_OK);
            let mut joined = z_owned_keyexpr_t::null_value();
            assert_eq!(
                z_keyexpr_join(
                    &mut joined,
                    z_keyexpr_loan(&longer),
                    z_view_keyexpr_loan(&tail)
                ),
                Z_OK
            );
            for (made, text) in [
                (&copy, KEY),
                (&same, KEY),
                (&longer, "wz/keyexpr/shared/a"),
                (&joined, "wz/keyexpr/shared/a/b"),
            ] {
                assert_eq!(keyexpr_str(z_keyexpr_loan(made)), Some(text));
                assert_eq!(keyexpr_mapping(z_keyexpr_loan(made), &engine), id, "{text}");
            }
            assert!(held_declaration(z_keyexpr_loan(&copy), &engine).is_some());
            assert!(
                held_declaration(z_keyexpr_loan(&longer), &engine).is_none(),
                "an entity over a key covered in part declares the key itself"
            );

            let mut plain = z_owned_keyexpr_t::null_value();
            z_keyexpr_clone(&mut plain, z_view_keyexpr_loan(&tail));
            assert_eq!(
                keyexpr_mapping(z_keyexpr_loan(&plain), &engine),
                None,
                "CONTROL: a view's copy"
            );
            let mut wild = declared(&session, c"wz/keyexpr/**");
            let mut star = z_view_keyexpr_t::null_value();
            assert_eq!(z_view_keyexpr_from_str(&mut star, c"*".as_ptr()), Z_OK);
            let mut turned = z_owned_keyexpr_t::null_value();
            assert_eq!(
                z_keyexpr_join(
                    &mut turned,
                    z_keyexpr_loan(&wild),
                    z_view_keyexpr_loan(&star)
                ),
                Z_OK
            );
            assert_eq!(
                keyexpr_str(z_keyexpr_loan(&turned)),
                Some("wz/keyexpr/*/**")
            );
            assert_eq!(
                keyexpr_mapping(z_keyexpr_loan(&turned), &engine),
                None,
                "CONTROL: a canonical form that begins with another key"
            );

            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(&session), moved(&mut key)),
                Z_OK
            );
            assert!(
                engine.declared_prefix(row, KEY).is_some(),
                "the keys made of it still name the declaration"
            );
            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(&session), moved(&mut longer)),
                crate::result::Z_EGENERIC,
                "a key its declaration covers in part"
            );
            for made in [&mut copy, &mut same] {
                z_keyexpr_drop(moved(made));
            }
            assert!(
                engine.declared_prefix(row, KEY).is_some(),
                "the last key stands"
            );
            z_keyexpr_drop(moved(&mut joined));
            assert!(
                engine.declared_prefix(row, KEY).is_none(),
                "the last key that shared the declaration let it go"
            );
            for other in [&mut plain, &mut wild, &mut turned] {
                z_keyexpr_drop(moved(other));
            }
            drop(engine);
            close(session);
        }
    }

    /// A key that goes gives its declaration back to the session that made it, as zenoh's
    /// declaration undeclares itself when it is dropped (`zenoh/src/api/key_expr.rs` @
    /// `let _ = self.undeclare();`): a key dropped, and one an undeclaration on another session
    /// refused, which consumes it all the same. CONTROL: each declaration stands before. Turned red
    /// by a key let go of without its hold, whose declaration no one could retract any more.
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_declared_key_that_goes_gives_its_declaration_back() {
        use crate::session::quiet_peer::{close, engine_of, open};
        use crate::session::z_session_loan;
        use wz_capi_port::KeyHolds;

        const KEY: &str = "wz/keyexpr/given-back";
        // SAFETY: sessions and keys this test makes, each a local, loaned for each call.
        unsafe {
            let (session, other) = (open(), open());
            let engine = engine_of(&session);
            let mut key = declared(&session, c"wz/keyexpr/given-back");
            let row = row_of(&key);
            assert!(engine.declared_prefix(row, KEY).is_some(), "CONTROL");
            z_keyexpr_drop(moved(&mut key));
            assert!(
                engine.declared_prefix(row, KEY).is_none(),
                "the dropped key"
            );

            let mut key = declared(&session, c"wz/keyexpr/given-back");
            let row = row_of(&key);
            assert!(engine.declared_prefix(row, KEY).is_some(), "CONTROL");
            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(&other), moved(&mut key)),
                crate::result::Z_EGENERIC,
                "a key another session declared"
            );
            assert!(
                engine.declared_prefix(row, KEY).is_none(),
                "the key the refused undeclaration consumed"
            );
            drop(engine);
            close(other);
            close(session);
        }
    }

    /// On a closed session the undeclaration of a key that shares its declaration answers `Z_OK`,
    /// and that of the last key `Z_EGENERIC`, as zenoh asks the session for its primitives for the
    /// last holder alone (`zenoh/src/api/key_expr.rs` @
    /// `Arc::get_mut(&mut d).map(|d| d.undeclare()).unwrap_or(Ok(()))`). Turned red by an
    /// undeclaration that asks the closed session whoever else holds the declaration.
    #[cfg(all(feature = "peer", feature = "listen-in-background"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_closed_session_refuses_the_undeclaration_of_the_last_key_alone() {
        use crate::session::quiet_peer::{close, open};
        use crate::session::{z_close, z_session_loan, z_session_loan_mut};

        // SAFETY: a session and keys this test makes, each a local, loaned for each call.
        unsafe {
            let mut session = open();
            let mut key = declared(&session, c"wz/keyexpr/closed");
            let mut copy = z_owned_keyexpr_t::null_value();
            z_keyexpr_clone(&mut copy, z_keyexpr_loan(&key));
            assert_eq!(
                z_close(z_session_loan_mut(&mut session), std::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(
                keyexpr_str(z_keyexpr_loan(&copy)),
                Some("wz/keyexpr/closed")
            );
            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(&session), moved(&mut key)),
                Z_OK,
                "a key whose declaration its copy shares"
            );
            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(&session), moved(&mut copy)),
                crate::result::Z_EGENERIC,
                "the last key"
            );
            close(session);
        }
    }
}
