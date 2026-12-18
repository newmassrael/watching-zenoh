// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R221 — zenoh keyexpr canonicalization mirror.
//!
//! Mirrors the structural canonicalization performed by zenoh-pico's
//! `_z_keyexpr_canonize` (`vendor/zenoh-pico/src/session/keyexpr.c`
//! lines 313-433) so wz-side subscriber and queryable pattern
//! registrations agree byte-for-byte with the canonical wire form
//! a peer's `Declare(DeclKexpr)` emits. The canonical form is also
//! the form the inbound dispatch path matches against, so non-
//! canonical local registrations would silently miss legitimately
//! matching peer pushes.
//!
//! ## Scope (structural-only)
//!
//! `_z_keyexpr_canonize` is a three-pass structural transform —
//! there is no lowercase folding, no Unicode normalization, no NFC.
//! The grammar it enforces is byte-level:
//!
//! 1. **Singleify**: runs of `$*$*$*...` collapse to one `$*`
//!    (read as one token where the text holds them and written once).
//! 2. **Chunk-level canon**: per-chunk validation + rewriting:
//!    - lone `$*` chunk → `*` chunk
//!    - a wild RUN is reordered: every `*` first, then at most one
//!      `**`. R311y564 replaced "`*` after `**` → drop the `*`"
//!      here, which was a different LANGUAGE rather than a different
//!      spelling — `a/**/b` matches `a/b` and `a/**/*/b` does not, so
//!      absorbing widened the keyexpr. Both references disagree with
//!      the old rule and agree with this one; measured, not read.
//!    - `**` after `**` → collapse into the run's single `**`
//!    - `**$*` and similar mixed shapes are rejected by the per-
//!      char state machine the one pass reads each chunk with
//! 3. **Per-char validation** rejects `#`, `?`, unbound `$`, bare
//!    `*` mid-chunk, `$$`, `$**`, and similar grammar violations.
//!
//! ## Why mirror this
//!
//! zenoh-pico canonicalizes both at `z_keyexpr_from_substr` time
//! (user-supplied registration string) and again at encode time
//! (before going on the wire). wz currently skips canonicalization
//! on local registrations, so a user passing `home/$*` to
//! `SubscriberRegistry::register` would store `["home", "$*"]` as
//! pattern chunks. The R220 chunk matcher handles `$*`-as-a-chunk
//! by treating it equivalently to `*`, so behavior is correct, but
//! the stored form drifts from what zenoh-pico would produce for
//! the same registration. R221 closes that drift.
//!
//! ## Non-breaking integration
//!
//! [`canonize_keyexpr`] returns `Result<String, KeyexprCanonError>`
//! so callers can decide whether to reject invalid patterns or
//! fall back to raw. The current registry call sites
//! (`crate::pubsub::SubscriberRegistry::register` and
//! `crate::query::QueryableRegistry::register`) wrap with
//! `canonize_keyexpr(...).unwrap_or_else(|_| pattern.to_string())`
//! — canon success replaces the stored chunks with the canonical
//! form, canon failure stores the raw pattern unchanged. Tightening
//! to `Result`-returning `register` is a future round (R222 cluster
//! API rewrite).

use core::fmt;
use core::mem::MaybeUninit;

use crate::bounded::{BoundedString, Profile, Storage};
use crate::caps;
use crate::keyexpr_match::MAX_KEYEXPR_CHUNKS;

mod pass;

#[cfg(any(feature = "storage-profile", test))]
use pass::ChunkShape;
use pass::{canon_pass, write_canonical, FormOut};
pub use pass::{KeyexprCanonError, KeyexprDialect};

/// Canonicalize a zenoh keyexpr.
///
/// Returns the canonical byte-equivalent form on success, or a
/// [`KeyexprCanonError`] if the input violates the structural
/// grammar.
///
/// The output is a fresh [`BoundedString`] even when the input was
/// already canonical — callers that want to skip re-storing on the
/// already-canonical hot path can wrap with an equality check
/// (`canonize_keyexpr(s)? == s`). The text is read once, byte by byte,
/// and the canonical form is written as it is read, with no buffer in
/// between; since canon only ever shrinks or preserves length (collapsing
/// runs, dropping redundant `*`/`**` chunks), the output is bounded by
/// the input size. On the no-alloc backing an input longer than
/// [`MAX_KEYEXPR_BYTES`](caps::MAX_KEYEXPR_BYTES) (or deeper than
/// [`MAX_KEYEXPR_CHUNKS`]) surfaces as [`KeyexprCanonError::ExceedsCapacity`].
///
/// # Examples
///
/// ```
/// use wz_session_core::keyexpr_canon::canonize_keyexpr;
///
/// // Already-canonical input is returned unchanged.
/// assert_eq!(canonize_keyexpr("home/temp").unwrap(), "home/temp");
///
/// // Lone `$*` chunk canonicalizes to `*`.
/// assert_eq!(canonize_keyexpr("home/$*/temp").unwrap(), "home/*/temp");
///
/// // `$*$*$*` runs collapse to single `$*`.
/// assert_eq!(canonize_keyexpr("home/$*$*$*foo").unwrap(), "home/$*foo");
///
/// // A `*` after `**` is REORDERED, not absorbed — the two say
/// // different things (`a/**/b` matches `a/b`; `a/**/*/b` does not).
/// assert_eq!(canonize_keyexpr("home/**/*/temp").unwrap(), "home/*/**/temp");
///
/// // Invalid grammar returns a typed error.
/// assert!(canonize_keyexpr("home/foo?bar").is_err());
/// ```
pub fn canonize_keyexpr(
    input: &str,
) -> Result<BoundedString<{ caps::MAX_KEYEXPR_BYTES }>, KeyexprCanonError> {
    canonize_keyexpr_in(input, KeyexprDialect::Pico)
}

/// [`canonize_keyexpr`] in an explicit dialect.
pub fn canonize_keyexpr_in(
    input: &str,
    dialect: KeyexprDialect,
) -> Result<BoundedString<{ caps::MAX_KEYEXPR_BYTES }>, KeyexprCanonError> {
    canonize_keyexpr_as::<Profile>(input, dialect)
}

/// The chunks a form may have on `P`, whose working policy enforces the bound or does not.
const fn chunk_bound<P: Storage>() -> usize {
    if <P::Scratch as Storage>::ENFORCES_CAPACITY {
        MAX_KEYEXPR_CHUNKS
    } else {
        usize::MAX
    }
}

/// [`canonize_keyexpr_in`] over a storage policy `P`: the OUTPUT is held by `P`, so what a
/// table of that policy stores a keyexpr pattern in is written once where it is made and not
/// copied into place afterwards, and the bound that refuses an over-long input is the policy's
/// own: it is refused as [`KeyexprCanonError::ExceedsCapacity`] where `P` enforces
/// [`MAX_KEYEXPR_BYTES`](caps::MAX_KEYEXPR_BYTES) (or its working policy enforces
/// [`MAX_KEYEXPR_CHUNKS`]), and taken where it does not.
pub fn canonize_keyexpr_as<P: Storage>(
    input: &str,
    dialect: KeyexprDialect,
) -> Result<BoundedString<{ caps::MAX_KEYEXPR_BYTES }, P>, KeyexprCanonError> {
    if exceeds_byte_bound::<P, { caps::MAX_KEYEXPR_BYTES }>(input) {
        return Err(KeyexprCanonError::ExceedsCapacity);
    }
    let mut out = BoundedString::default();
    write_canonical(input, dialect, chunk_bound::<P>(), &mut |piece: &str| {
        out.push_str(piece).is_ok()
    })?;
    Ok(out)
}

/// The verdict [`canonize_keyexpr_in`] gives `input`, without the canonical form: the same
/// refusal, of the same kind, for the same text, and `Ok` where it would canonize. Nothing is
/// written, so a caller that needs only the verdict (an outbound declaration's check) holds no
/// buffer and allocates nothing on any profile.
pub fn canon_verdict(input: &str, dialect: KeyexprDialect) -> Result<(), KeyexprCanonError> {
    if is_plain_canon(input) {
        return Ok(());
    }
    verdict_walk(input, dialect).map(|_| ())
}

/// Whether `input` is a text of literal chunks that is its own canonical form, read in one pass
/// over its bytes: every chunk holds a byte, no byte is `*`, `$`, `#` or `?`, and the byte and
/// chunk bounds the pass applies admit it. Such a text has no wild run, no `$*` and no chunk the
/// dialects split on, so [`canon_pass`] hands it back as it is in both dialects, and with no `**`
/// chunk no zenoh-pico canonizer aborts on it. `false` says only that the pass is to judge the
/// text, and gives no refusal of its own, so every refusal is still the pass's.
// The pass reads a byte at a time through a writer's calls, which suits a key judged once; a key
// a session names is judged at the door and again for each face it is announced on, and is mostly
// literal.
fn is_plain_canon(input: &str) -> bool {
    if exceeds_byte_bound::<Profile, { caps::MAX_KEYEXPR_BYTES }>(input) {
        return false;
    }
    let mut chunks = 1usize;
    let mut in_chunk = false;
    for &byte in input.as_bytes() {
        match byte {
            b'*' | b'$' | b'#' | b'?' => return false,
            b'/' if !in_chunk => return false,
            b'/' => {
                chunks = chunks.saturating_add(1);
                in_chunk = false;
            }
            _ => in_chunk = true,
        }
    }
    in_chunk && chunks <= chunk_bound::<Profile>()
}

/// The pass [`canon_verdict`] runs, writing nothing: its reader, with what it followed on the
/// way, or the refusal that stopped it.
fn verdict_walk(input: &str, dialect: KeyexprDialect) -> Result<OfText<'_>, KeyexprCanonError> {
    if exceeds_byte_bound::<Profile, { caps::MAX_KEYEXPR_BYTES }>(input) {
        return Err(KeyexprCanonError::ExceedsCapacity);
    }
    let mut read = OfText::new(input.as_bytes(), None);
    canon_pass(&mut read, dialect, chunk_bound::<Profile>())?;
    Ok(read)
}

/// The length of `input`'s canonical form in `dialect`, written nowhere: the length
/// [`canonize_into`] writes, refused with its refusals, for a text of any length and any number of
/// chunks. What a holder that keeps the form where nothing of it is written yet asks room of.
pub fn canon_len(input: &str, dialect: KeyexprDialect) -> Result<usize, KeyexprCanonError> {
    let mut read = OfText::new(input.as_bytes(), None);
    canon_pass(&mut read, dialect, usize::MAX)?;
    Ok(read.len)
}

/// Whether `kept` is `input`'s canonical form in `dialect`: held to the form byte by byte as the
/// pass writes it, so the form is written nowhere, for a text of any length and any number of
/// chunks. `false` for a text the pass refuses. What finds a form a holder keeps already, from the
/// text it was made of.
pub fn is_form_of(kept: &[u8], input: &str, dialect: KeyexprDialect) -> bool {
    let mut against = OfText::new(input.as_bytes(), Some(kept));
    let walked = canon_pass(&mut against, dialect, usize::MAX);
    walked.is_ok() && against.len == kept.len()
}

/// Whether `input` is already the canonical form `dialect` writes: what comparing
/// [`canonize_keyexpr_in`]'s answer with `input` says, decided as the pass writes each byte,
/// against the text where it lies, so nothing is written and nothing is allocated on any profile.
/// `false` for a text the pass refuses.
pub fn is_canon(input: &str, dialect: KeyexprDialect) -> bool {
    is_plain_canon(input) || is_canon_walked(input, dialect)
}

/// Why zenoh-pico's canon walk stops on a text: a rewrite its canonizer makes there, or a refusal.
/// Each is one of zenoh-pico's `zp_keyexpr_canon_status_t`
/// (`vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @
/// `Z_KEYEXPR_CANON_LONE_DOLLAR_STAR = -1,`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CanonStop {
    /// A chunk `$*`, which the canon form writes `*` (`Z_KEYEXPR_CANON_LONE_DOLLAR_STAR`).
    LoneDollarStar,
    /// A `*` chunk after a `**` one, which the canon form writes `*/**`
    /// (`Z_KEYEXPR_CANON_SINGLE_STAR_AFTER_DOUBLE_STAR`).
    SingleStarAfterDoubleStar,
    /// A `**` chunk after a `**` one, which the canon form writes `**`
    /// (`Z_KEYEXPR_CANON_DOUBLE_STAR_AFTER_DOUBLE_STAR`).
    DoubleStarAfterDoubleStar,
    /// A text no rewrite makes a key of.
    Refused(KeyexprCanonError),
}

/// The status zenoh-pico's canon walk answers of `text`: read a chunk at a time from the left and
/// stopped at the first chunk that needs a rewrite or is refused, its shape judged before its
/// bytes, as zenoh-pico's `_z_keyexpr_is_canon` answers it
/// (`vendor/zenoh-pico/src/session/keyexpr.c` @
/// `zp_keyexpr_canon_status_t __zp_canon_prefix(const char *start, size_t *len) {`). Its bytes are
/// any, as zenoh-pico reads them, each judged as the canon pass judges it; nothing is bounded or
/// written. `Ok` exactly where [`is_canon`] holds in the pico dialect, for a text of any length.
///
/// Two steps of zenoh-pico's walk are not taken: they are zenoh-pico defects, and upstream zenoh
/// 1.10.2 answers as this walk and the canon pass do. A chunk of one byte other than `*` is judged
/// as any other chunk is, where zenoh-pico passes it unread
/// (`vendor/zenoh-pico/src/session/keyexpr.c` @
/// `chunk_start = _z_cptr_char_offset(chunk_end, 1);`), so `a/#` is refused, as upstream refuses
/// a `#` in any chunk (line 873 at 1.10.2,
/// `commons/zenoh-keyexpr/src/key_expr/borrowed.rs` @
/// `b'#' | b'?' => return Err(SharpOrQMark.into_err(value)),`) and a lone `$` chunk in its tests
/// (line 1159, `commons/zenoh-keyexpr/src/key_expr/borrowed.rs` @
/// `#[test_case("demo/$/test", UnboundDollar; "Contain unbounded dollar")]`). And such a chunk ends
/// a wild run as any literal chunk does, where zenoh-pico's walk keeps the run open across it, so
/// `**/a/*` is in canon form, as upstream judges a `**` chunk against the chunk right after it
/// alone (line 829, `commons/zenoh-keyexpr/src/key_expr/borrowed.rs` @
/// `Some(&b'/') if matches!(bytes.get(i + 3), Some(b'*')) => {`).
pub fn canon_status(text: &[u8]) -> Result<(), CanonStop> {
    let mut after_double = false;
    for chunk in text.split(|&byte| byte == b'/') {
        match chunk {
            [] => return Err(CanonStop::Refused(KeyexprCanonError::EmptyChunk)),
            b"*" if after_double => return Err(CanonStop::SingleStarAfterDoubleStar),
            b"**" if after_double => return Err(CanonStop::DoubleStarAfterDoubleStar),
            b"**" => after_double = true,
            b"*" => {}
            b"$*" => return Err(CanonStop::LoneDollarStar),
            _ => {
                let mut in_dollar = 0;
                for &byte in chunk {
                    in_dollar = pass::judge(in_dollar, byte).map_err(CanonStop::Refused)?;
                }
                if in_dollar == 1 {
                    return Err(CanonStop::Refused(KeyexprCanonError::ContainsUnboundDollar));
                }
                after_double = false;
            }
        }
    }
    Ok(())
}

/// A key text judged to be in canon form: made by [`CanonKey::judge`], which judges it, so a door
/// handed one does not judge the text again. Where a holder keeps the text and its judgement apart
/// (a query's key, judged the first time a reply names it), [`CanonKey::judged_before`] makes it
/// again from the text without the walk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanonKey<'a> {
    text: &'a str,
}

impl<'a> CanonKey<'a> {
    /// `text` as a canon key of `dialect`, or `None` where [`is_canon`] refuses it.
    pub fn judge(text: &'a str, dialect: KeyexprDialect) -> Option<Self> {
        is_canon(text, dialect).then_some(Self { text })
    }

    /// `text`, which a [`Self::judge`] took before, made a canon key again without the walk.
    ///
    /// # Safety
    /// `text` is the text of a key [`Self::judge`] returned, or holds the same bytes: a holder of
    /// a key reads it as canon and judges nothing, so a text not in canon form passed here would
    /// go where every door refuses one.
    pub const unsafe fn judged_before(text: &'a str) -> Self {
        Self { text }
    }

    /// The key's text.
    pub const fn as_str(self) -> &'a str {
        self.text
    }
}

/// [`is_canon`] as the pass answers it, for any text: the form is held to the text byte by byte
/// as it is written, and the pass stops at the first byte the text does not hold.
fn is_canon_walked(input: &str, dialect: KeyexprDialect) -> bool {
    if exceeds_byte_bound::<Profile, { caps::MAX_KEYEXPR_BYTES }>(input) {
        return false;
    }
    let mut against = OfText::new(input.as_bytes(), Some(input.as_bytes()));
    let walked = canon_pass(&mut against, dialect, chunk_bound::<Profile>());
    walked.is_ok() && against.len == input.len()
}

/// The canonical form of `input` written into `out` from its first byte, and its length: the
/// form [`canonize_keyexpr_in`] gives, refused with its refusals, bounded only by `out`. A text
/// of any length is read, so a long text whose form is short is taken, and a form longer than
/// `out` is refused as [`KeyexprCanonError::ExceedsCapacity`]. No chunk count is bounded and
/// nothing is allocated, on any profile. The bytes of `out` past the length are not written; on
/// a refusal, what was written before it is not specified.
pub fn canonize_into(
    input: &str,
    out: &mut [u8],
    dialect: KeyexprDialect,
) -> Result<usize, KeyexprCanonError> {
    canonize_parts_into(core::slice::from_ref(&input.as_bytes()), out, dialect)
}

/// Whether every key `subset` names is one `superset` names, read on `superset`'s canon form: the
/// inclusion the matcher answers for keys in canon form
/// ([`crate::keyexpr_match::keyexpr_includes`]), which it does not answer alike for a superset
/// that is not (`**/*` over `a/**`, a lone `$*` chunk over `*`). A key a program declared as it
/// was given is held so, and asked here where the inclusion of it decides; one with no canon
/// form, or whose form is past [`caps::MAX_KEYEXPR_BYTES`], includes nothing. The subset is read
/// as it is, which the matcher answers alike for a text and its canon form.
#[cfg(feature = "keyexpr-includes")]
pub fn keyexpr_includes_as_canon(superset: &str, subset: &str) -> bool {
    if is_canon(superset, KeyexprDialect::Pico) {
        return crate::keyexpr_match::keyexpr_includes(superset, subset);
    }
    includes_by_form(superset, subset)
}

/// [`keyexpr_includes_as_canon`] of a superset not in canon form: its form, in a room of the bound
/// on this frame alone, so the frame of an inclusion of a canon key holds no room.
#[cfg(feature = "keyexpr-includes")]
#[cold]
#[inline(never)]
fn includes_by_form(superset: &str, subset: &str) -> bool {
    let mut room = [MaybeUninit::<u8>::uninit(); caps::MAX_KEYEXPR_BYTES];
    match canonize_parts_as(
        &[superset.as_bytes()],
        &mut room,
        KeyexprDialect::Pico,
        PartsForm::Canonized,
    ) {
        Ok(form) => crate::keyexpr_match::keyexpr_includes(form, subset),
        Err(_) => false,
    }
}

/// The canon form of `text`, a key a router received: `text` itself where it is in canon form,
/// its canon form otherwise, written over it, and `None` where it has none (an empty chunk), as
/// zenoh routes such a key nowhere. A router routes a message by this form; a declaration is held
/// under it or under its text as it came, as the router's policy says, and the inclusion of either
/// is read on the canon form ([`keyexpr_includes_as_canon`]).
#[cfg(feature = "alloc")]
pub fn into_canon_form(text: alloc::string::String) -> Option<alloc::string::String> {
    if is_canon(&text, KeyexprDialect::Pico) {
        return Some(text);
    }
    let mut bytes = text.into_bytes();
    let len = canonize_in_place(&mut bytes, KeyexprDialect::Pico).ok()?;
    bytes.truncate(len);
    // Every cut the pass makes is at an ASCII byte, so a form of a text is a text.
    alloc::string::String::from_utf8(bytes).ok()
}

/// The canonical form of `text` written over `text` from its first byte, and its length: the
/// form [`canonize_keyexpr_in`] gives, refused with its refusals, for a text of any length,
/// with no capacity bound on any profile and nothing allocated. The bytes past the length are
/// not specified, nor are any bytes after a refusal.
///
/// The grammar is a byte grammar and every cut the pass makes is at an ASCII byte, so a text
/// that is UTF-8 is UTF-8 after it, and a text that is not is canonized byte for byte.
///
/// It is the pass's own property that makes this sound: the form never grows past what is read,
/// so every byte written lies before the bytes the pass has still to read. A write past them is
/// refused rather than made; no text reaches that refusal.
pub fn canonize_in_place(
    text: &mut [u8],
    dialect: KeyexprDialect,
) -> Result<usize, KeyexprCanonError> {
    let mut over = OverText {
        text,
        at: 0,
        len: 0,
    };
    canon_pass(&mut over, dialect, usize::MAX)?;
    Ok(over.len)
}

/// The canonical form of the text `parts` make, read in order as one text, written into `out`
/// from its first byte, and its length: what [`canonize_into`] gives the text the parts would
/// make joined, with no copy of that text made, so a key built of pieces (a key and a suffix, two
/// keys and the `/` between them) is canonized where its pieces lie. A chunk may lie across a
/// part's end and is judged as the one chunk it is. Refused as
/// [`KeyexprCanonError::ExceedsCapacity`] only when the form is longer than `out`; no length of
/// the parts is bounded and nothing is allocated, on any profile.
pub fn canonize_parts_into(
    parts: &[&[u8]],
    out: &mut [u8],
    dialect: KeyexprDialect,
) -> Result<usize, KeyexprCanonError> {
    // SAFETY: `MaybeUninit<u8>` has the layout of `u8`, and the writer writes only initialized
    // bytes through the view, so every byte of `out` is still initialized when it is read again.
    let room = unsafe { &mut *(core::ptr::from_mut(out) as *mut [MaybeUninit<u8>]) };
    canonize_parts_uninit(parts, room, dialect).map(<[u8]>::len)
}

/// [`canonize_parts_into`] into room whose bytes need not be initialized, and the form written
/// there: no byte of `out` past the form is read or written, so a caller that keeps the room on
/// its stack does not fill it before the pass, as an initialized buffer of the bound would make it.
pub fn canonize_parts_uninit<'o>(
    parts: &[&[u8]],
    out: &'o mut [MaybeUninit<u8>],
    dialect: KeyexprDialect,
) -> Result<&'o [u8], KeyexprCanonError> {
    let mut room = IntoRoom {
        parts,
        part: 0,
        at: 0,
        last: 0,
        room: &mut *out,
        len: 0,
    };
    canon_pass(&mut room, dialect, usize::MAX)?;
    let len = room.len;
    // SAFETY: the bytes of `out` before `len` were each written by the room's `put`, which
    // writes the form from its first byte on with no gap; the slice borrows `out` for as long as
    // it is read.
    Ok(unsafe { core::slice::from_raw_parts(out.as_ptr().cast::<u8>(), len) })
}

/// How a key made of parts takes a text that is not in canon form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartsForm {
    /// The canonical form is the key.
    Canonized,
    /// Only a text that is its own canonical form is a key: concatenation, which rewrites nothing.
    AsGiven,
    /// Every text is a key as it is written, in canon form or not, as zenoh-pico's owned key
    /// copies its text unjudged: only the room's bound and UTF-8 are held to it.
    Verbatim,
}

/// Why [`canonize_parts_as`] made no key of its parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PartsRefusal {
    /// The canonizer refused the text for this cause, under either form.
    Canon(KeyexprCanonError),
    /// Under [`PartsForm::AsGiven`], a text with a canonical form that is not that form.
    NotAsGiven,
    /// A form that is not UTF-8, which only parts that are not UTF-8 make.
    NotText,
}

/// The key the text `parts` make, read in order as one text, written into `out` as
/// [`canonize_parts_uninit`] writes it and taken as `form` says, as text. The one body every
/// builder of a key from parts (a concatenation, a join, a canonizing constructor) holds its
/// text to, so each keeps only what it stores; nothing is copied or allocated.
pub fn canonize_parts_as<'o>(
    parts: &[&[u8]],
    out: &'o mut [MaybeUninit<u8>],
    dialect: KeyexprDialect,
    form: PartsForm,
) -> Result<&'o str, PartsRefusal> {
    if form == PartsForm::Verbatim {
        return verbatim_parts(parts, out);
    }
    let canon = canonize_parts_uninit(parts, out, dialect).map_err(PartsRefusal::Canon)?;
    if form == PartsForm::AsGiven && !spelled_by(parts, canon) {
        return Err(PartsRefusal::NotAsGiven);
    }
    core::str::from_utf8(canon).map_err(|_| PartsRefusal::NotText)
}

/// The text `parts` make, written one after another into `out` and taken as it is
/// ([`PartsForm::Verbatim`]): refused for a text longer than `out` holds, as the canonizer refuses
/// a form past its room, and for one that is not UTF-8.
fn verbatim_parts<'o>(
    parts: &[&[u8]],
    out: &'o mut [MaybeUninit<u8>],
) -> Result<&'o str, PartsRefusal> {
    if parts.iter().map(|part| part.len()).sum::<usize>() > out.len() {
        return Err(PartsRefusal::Canon(KeyexprCanonError::ExceedsCapacity));
    }
    let mut at = 0usize;
    for part in parts {
        at = at.saturating_add(write_bytes(out.get_mut(at..).unwrap_or_default(), part));
    }
    // SAFETY: the bytes of `out` before `at` were each written above, from its first byte on
    // with no gap; the slice borrows `out` for as long as it is read.
    let written = unsafe { core::slice::from_raw_parts(out.as_ptr().cast::<u8>(), at) };
    core::str::from_utf8(written).map_err(|_| PartsRefusal::NotText)
}

/// Whether `form` is the text `parts` make, read part by part where each lies, so the text is
/// not copied to be compared.
fn spelled_by(parts: &[&[u8]], form: &[u8]) -> bool {
    let mut rest = form;
    for part in parts {
        match rest.strip_prefix(*part) {
            Some(after) => rest = after,
            None => return false,
        }
    }
    rest.is_empty()
}

/// `src` written over the start of `dst`, as many bytes as both hold, and how many that is.
fn write_bytes(dst: &mut [MaybeUninit<u8>], src: &[u8]) -> usize {
    let n = src.len().min(dst.len());
    // SAFETY: `n` bytes are read from `src` and written into `dst`, each holding at least that
    // many, and a shared and an exclusive borrow do not overlap.
    unsafe { core::ptr::copy_nonoverlapping(src.as_ptr(), dst.as_mut_ptr().cast::<u8>(), n) };
    n
}

/// Whether `P` refuses `input` for its length before any chunk is judged: the length of the
/// text with every run of `$*` written once, which is the longest the canonical form can be,
/// past `CAPACITY`, the bytes the output's type holds
/// ([`MAX_KEYEXPR_BYTES`](caps::MAX_KEYEXPR_BYTES)), on a policy that enforces it. Judged first,
/// as a text too long for the output is refused whatever its chunks say.
fn exceeds_byte_bound<P: Storage, const CAPACITY: usize>(input: &str) -> bool {
    P::ENFORCES_CAPACITY && input.len() > CAPACITY && collapsed_len(input) > CAPACITY
}

/// The length of `input` with every run of consecutive `$*` tokens written as one, as
/// zenoh-pico's `__zp_singleify(start, len, "$*")` writes it
/// (`vendor/zenoh-pico/src/session/keyexpr.c` lines 220-259). The collapse is
/// substring-level and does not see chunk boundaries, but a `$*` holds no `/`, so a run is
/// always inside one chunk.
fn collapsed_len(input: &str) -> usize {
    // At most the input's length, so neither sum saturates.
    let mut len = 0usize;
    let mut rest = input.as_bytes();
    let mut after_token = false;
    loop {
        match rest {
            [b'$', b'*', tail @ ..] => {
                if !after_token {
                    len = len.saturating_add(2);
                }
                after_token = true;
                rest = tail;
            }
            [_, tail @ ..] => {
                len = len.saturating_add(1);
                after_token = false;
                rest = tail;
            }
            [] => return len,
        }
    }
}

/// The form of a text that lies in one place, held to bytes it is judged against (the text itself
/// for the canon check, a kept form for [`is_form_of`]) or to nothing (the verdict, the length):
/// nothing is written.
struct OfText<'t> {
    text: &'t [u8],
    at: usize,
    /// The bytes of the form so far, each the held bytes' own at its place where some are held.
    len: usize,
    against: Option<&'t [u8]>,
    /// The bytes of the chunk read so far.
    #[cfg(feature = "storage-profile")]
    chunk_len: usize,
    /// zenoh-pico's abort, followed over the chunks read so far.
    #[cfg(feature = "storage-profile")]
    pico_abort: PicoAbortWatch,
}

impl<'t> OfText<'t> {
    fn new(text: &'t [u8], against: Option<&'t [u8]>) -> Self {
        Self {
            text,
            at: 0,
            len: 0,
            against,
            #[cfg(feature = "storage-profile")]
            chunk_len: 0,
            #[cfg(feature = "storage-profile")]
            pico_abort: PicoAbortWatch::START,
        }
    }

    fn put(&mut self, bytes: &[u8]) -> bool {
        let end = self.len.saturating_add(bytes.len());
        if self
            .against
            .is_some_and(|held| held.get(self.len..end) != Some(bytes))
        {
            return false;
        }
        self.len = end;
        true
    }
}

impl FormOut for OfText<'_> {
    fn read(&mut self) -> Option<u8> {
        let byte = *self.text.get(self.at)?;
        self.at = self.at.saturating_add(1);
        #[cfg(feature = "storage-profile")]
        if byte != b'/' {
            self.chunk_len = self.chunk_len.saturating_add(1);
        }
        Some(byte)
    }

    #[cfg(feature = "storage-profile")]
    fn settle(&mut self, ended: Option<ChunkShape>) -> bool {
        if let Some(shape) = ended {
            self.pico_abort = self.pico_abort.see(shape, self.chunk_len);
            self.chunk_len = 0;
        }
        true
    }

    fn keep(&mut self) -> bool {
        match self.at.checked_sub(1).and_then(|at| self.text.get(at)) {
            Some(&byte) => self.put(&[byte]),
            None => false,
        }
    }

    fn spell(&mut self, spelling: &'static str) -> bool {
        self.put(spelling.as_bytes())
    }
}

/// The form written over the text it is read from.
struct OverText<'t> {
    text: &'t mut [u8],
    at: usize,
    len: usize,
}

impl OverText<'_> {
    /// `bytes` written at the end of the form; refused past the bytes already read, which the
    /// pass's property promises no form reaches, rather than written where the pass has still
    /// to read.
    fn put(&mut self, bytes: &[u8]) -> bool {
        let end = self.len.saturating_add(bytes.len());
        if end > self.at {
            return false;
        }
        match self.text.get_mut(self.len..end) {
            Some(dst) => {
                dst.copy_from_slice(bytes);
                self.len = end;
                true
            }
            None => false,
        }
    }
}

impl FormOut for OverText<'_> {
    fn read(&mut self) -> Option<u8> {
        let byte = *self.text.get(self.at)?;
        self.at = self.at.saturating_add(1);
        Some(byte)
    }

    fn keep(&mut self) -> bool {
        match self.at.checked_sub(1).and_then(|at| self.text.get(at)) {
            Some(&byte) => self.put(&[byte]),
            None => false,
        }
    }

    fn spell(&mut self, spelling: &'static str) -> bool {
        self.put(spelling.as_bytes())
    }
}

/// The form of a text in parts, read in order as one text, written into a caller's room.
struct IntoRoom<'p, 'b, 'o> {
    parts: &'p [&'b [u8]],
    part: usize,
    at: usize,
    last: u8,
    room: &'o mut [MaybeUninit<u8>],
    len: usize,
}

impl IntoRoom<'_, '_, '_> {
    fn put(&mut self, bytes: &[u8]) -> bool {
        let end = self.len.saturating_add(bytes.len());
        match self.room.get_mut(self.len..end) {
            Some(dst) => {
                write_bytes(dst, bytes);
                self.len = end;
                true
            }
            None => false,
        }
    }
}

impl FormOut for IntoRoom<'_, '_, '_> {
    fn read(&mut self) -> Option<u8> {
        loop {
            let part = self.parts.get(self.part)?;
            if let Some(&byte) = part.get(self.at) {
                self.at = self.at.saturating_add(1);
                self.last = byte;
                return Some(byte);
            }
            self.part = self.part.saturating_add(1);
            self.at = 0;
        }
    }

    fn keep(&mut self) -> bool {
        let byte = self.last;
        self.put(&[byte])
    }

    fn spell(&mut self, spelling: &'static str) -> bool {
        self.put(spelling.as_bytes())
    }
}

/// The shape the pass reads `chunk` as, or the refusal it gives it: the pass over the one chunk,
/// writing nothing.
#[cfg(test)]
fn chunk_shape(chunk: &[u8]) -> Result<ChunkShape, KeyexprCanonError> {
    let mut nothing = OfText::new(&[], None);
    let mut pass = pass::Pass::new(KeyexprDialect::Pico, usize::MAX);
    for &byte in chunk {
        pass.byte(byte, &mut nothing)?;
    }
    pass.shape()
}

// ──────────────────────────────────────────────────────────────────
// The VALIDATOR — "is this text a key expression", and where it is not.
//
// Everything above answers "what is the canonical form of this text".
// What a caller holding a key expression somebody TYPED needs is the
// other question, and before this section three places answered it
// three ways: the C drop-in compared the canonical form to the text,
// the payload-declaration reader refused an empty pattern and a
// leading or trailing `/` and nothing else, and nothing in between
// agreed. They split on `demo//pose`, `a?b`, `**x`, `a*b`,
// `demo/**/**` and `demo/$*/pose`, so an editor built on the second
// was told a pattern was fine that the first refuses.
// ──────────────────────────────────────────────────────────────────

/// Why a text is not a key expression, in upstream's own eight words.
///
/// The set is the one `zenoh-keyexpr` refuses with, enumerated at
/// `commons/zenoh-keyexpr/src/key_expr/borrowed.rs` @ `enum KeyExprError {`,
/// so a reason here names the same rule the reference library would have
/// named. It is deliberately NOT [`KeyexprCanonError`]: that type is the
/// zenoh-pico canonizer's status vocabulary, in which `**/*`, `**/**` and a
/// lone `$*` are not refusals at all but REWRITES, so it has no word for
/// them. A validator answers the question the other way round: those three
/// are exactly the shapes that are not canonical and so are not key
/// expressions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyexprFault {
    /// A `/`-delimited chunk is empty: `a//b`, a leading `/`, a trailing `/`,
    /// or the empty text.
    EmptyChunk,
    /// A `*` that is not a whole `*` or `**` chunk and does not follow `$`:
    /// `a*b`, `*a`, `**a`.
    StarInChunk,
    /// `**/*`. The canonical spelling is `*/**`.
    SingleStarAfterDoubleStar,
    /// `**/**`. The canonical spelling is `**`.
    DoubleStarAfterDoubleStar,
    /// A chunk that is nothing but `$*`. The canonical spelling is `*`.
    LoneDollarStar,
    /// A `$` right after a completed `$*`: `a$*$b`, `a$*$*b`.
    DollarAfterDollar,
    /// A `#` or a `?`, which are not allowed anywhere in a key expression.
    SharpOrQuestionMark,
    /// A `$` that is not the start of a `$*`: `a$`, `$b`.
    UnboundDollar,
}

impl KeyexprFault {
    /// Every fault, so a consumer's vocabulary and a test's walk of it are
    /// the same list rather than two.
    pub const ALL: [Self; 8] = [
        Self::EmptyChunk,
        Self::StarInChunk,
        Self::SingleStarAfterDoubleStar,
        Self::DoubleStarAfterDoubleStar,
        Self::LoneDollarStar,
        Self::DollarAfterDollar,
        Self::SharpOrQuestionMark,
        Self::UnboundDollar,
    ];

    /// The word a machine reads. Snake case, stable, one per fault.
    pub const fn word(self) -> &'static str {
        match self {
            Self::EmptyChunk => "empty_chunk",
            Self::StarInChunk => "star_in_chunk",
            Self::SingleStarAfterDoubleStar => "single_star_after_double_star",
            Self::DoubleStarAfterDoubleStar => "double_star_after_double_star",
            Self::LoneDollarStar => "lone_dollar_star",
            Self::DollarAfterDollar => "dollar_after_dollar",
            Self::SharpOrQuestionMark => "sharp_or_question_mark",
            Self::UnboundDollar => "unbound_dollar",
        }
    }

    /// The sentence a person reads.
    ///
    /// Written here and not copied from upstream's messages, because upstream's
    /// message for a lone `$*` is the empty-chunk message pasted
    /// (`commons/zenoh-keyexpr/src/key_expr/borrowed.rs` @
    /// `Self::LoneDollarStar => anyhow!(`), which tells the author of
    /// `demo/$*/pose` that a chunk of theirs is empty. The other seven say what
    /// upstream's say.
    pub const fn sentence(self) -> &'static str {
        match self {
            Self::EmptyChunk => {
                "empty chunk: `//`, a leading `/` and a trailing `/` are not allowed"
            }
            Self::StarInChunk => "`*` may only be a whole chunk (`*` or `**`) or follow a `$`",
            Self::SingleStarAfterDoubleStar => "`**/*` must be written `*/**`",
            Self::DoubleStarAfterDoubleStar => "`**/**` must be written `**`",
            Self::LoneDollarStar => "a chunk that is only `$*` must be written `*`",
            Self::DollarAfterDollar => "`$` is not allowed after `$*`; `$*$*` must be written `$*`",
            Self::SharpOrQuestionMark => "`#` and `?` are not allowed in a key expression",
            Self::UnboundDollar => "`$` is only allowed as `$*`",
        }
    }
}

/// The first place a text stops being a key expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyexprRefusal {
    /// The `/`-delimited chunk the fault is in, counted from 0. For a trailing
    /// `/` it is the empty chunk after it.
    pub chunk: usize,
    /// The BYTE offset into the text: the offending byte for a character fault,
    /// the chunk's first byte for a fault in the chunk's shape, and the text's
    /// length for a trailing `/`, where there is no byte to point at.
    pub offset: usize,
    /// Which rule.
    pub fault: KeyexprFault,
}

crate::nested_pieces!(KeyexprRefusal);

impl crate::text_out::Pieces for KeyexprRefusal {
    fn put_to(&self, out: &mut dyn crate::text_out::PieceOut) {
        crate::put_pieces!(
            out,
            "chunk ",
            self.chunk,
            ", byte ",
            self.offset,
            ": ",
            self.fault.sentence()
        );
    }
}

impl fmt::Display for KeyexprRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        crate::text_out::show(self, f)
    }
}

impl core::error::Error for KeyexprRefusal {}

/// Is `text` a key expression, and if not, where does it first stop being one.
///
/// "Key expression" means CANONICAL, as it does for the reference library:
/// `zenoh-keyexpr` validates in canon form and a text that merely canonizes is
/// refused (`commons/zenoh-keyexpr/src/key_expr/borrowed.rs` @
/// `impl<'a> TryFrom<&'a str> for &'a keyexpr {`). This is that validator
/// restated, check for check and arm for arm, with the one change that it
/// counts the chunk and the byte so a refusal can say where.
///
/// Where a text has several faults the EARLIEST by position is reported, which
/// is the one a caret belongs under. Upstream reports a trailing `/` before it
/// reads the first byte, so on a text with two faults the two may name
/// different ones; the verdict, accepted or refused, is the same for every
/// text, and the test that holds that walks every text over a small alphabet.
///
/// The wildcards `*`, `**` and `$*` are all legal: this validates key
/// EXPRESSIONS, which is what a subscription or a declaration pattern is, and
/// not literal keys.
///
/// No allocation, so it is usable on every profile this module is.
///
/// ```
/// use wz_session_core::keyexpr_canon::{validate_keyexpr, KeyexprFault};
///
/// assert!(validate_keyexpr("demo/**").is_ok());
/// assert!(validate_keyexpr("a/*/**").is_ok());
///
/// let refusal = validate_keyexpr("demo//pose").unwrap_err();
/// assert_eq!((refusal.chunk, refusal.offset), (1, 5));
/// assert_eq!(refusal.fault, KeyexprFault::EmptyChunk);
///
/// // Not canonical, so not a key expression: `**/*` is spelled `*/**`.
/// assert_eq!(
///     validate_keyexpr("a/**/*").unwrap_err().fault,
///     KeyexprFault::SingleStarAfterDoubleStar
/// );
/// ```
pub fn validate_keyexpr(text: &str) -> Result<(), KeyexprRefusal> {
    use KeyexprFault as Fault;
    let bytes = text.as_bytes();
    // The chunk being read, and the index of its first byte.
    let mut chunk = 0usize;
    let mut chunk_start = 0usize;
    let mut i = 0usize;
    let refuse = |chunk: usize, offset: usize, fault: KeyexprFault| {
        Err(KeyexprRefusal {
            chunk,
            offset,
            fault,
        })
    };
    // Offsets and counts below are of the text's bytes and chunks, so no sum saturates; a read
    // past the end is `None` from `get`.
    let at = |i: usize, ahead: usize| bytes.get(i.saturating_add(ahead)).copied();
    while let Some(byte) = bytes.get(i) {
        match *byte {
            // `/` closes the chunk; at the start of one it closes an empty one.
            b'/' if i == chunk_start => return refuse(chunk, i, Fault::EmptyChunk),
            b'/' => {
                i = i.saturating_add(1);
                chunk_start = i;
                chunk = chunk.saturating_add(1);
            }
            // A `*` after a `$` is consumed together with it by the `$` arm,
            // so one that arrives here mid-chunk has nothing to bind to.
            b'*' if i != chunk_start => return refuse(chunk, i, Fault::StarInChunk),
            // A `*` at the start of a chunk must be the whole chunk, `*` or
            // `**`, and a `**` may not be followed by a chunk that is `*` or
            // `**` (those are spelled `*/**` and `**`).
            b'*' => match at(i, 1) {
                None => break,
                Some(b'/') => {
                    i = i.saturating_add(2);
                    chunk_start = i;
                    chunk = chunk.saturating_add(1);
                }
                Some(b'*') => match at(i, 2) {
                    None => break,
                    Some(b'/') if at(i, 3) == Some(b'*') => {
                        // The chunk after `**/` starts with a `*`; which of
                        // three faults it is depends on what follows it.
                        let fault = match (at(i, 4), at(i, 5)) {
                            (None | Some(b'/'), _) => Fault::SingleStarAfterDoubleStar,
                            (Some(b'*'), None | Some(b'/')) => Fault::DoubleStarAfterDoubleStar,
                            _ => Fault::StarInChunk,
                        };
                        return refuse(chunk.saturating_add(1), i.saturating_add(3), fault);
                    }
                    Some(b'/') => {
                        i = i.saturating_add(3);
                        chunk_start = i;
                        chunk = chunk.saturating_add(1);
                    }
                    Some(_) => return refuse(chunk, i, Fault::StarInChunk),
                },
                Some(_) => return refuse(chunk, i, Fault::StarInChunk),
            },
            // A `$` must start a `$*`.
            b'$' if at(i, 1) != Some(b'*') => return refuse(chunk, i, Fault::UnboundDollar),
            b'$' => match at(i, 2) {
                Some(b'$') => return refuse(chunk, i.saturating_add(2), Fault::DollarAfterDollar),
                // A `$*` that is a whole chunk.
                Some(b'/') | None if i == chunk_start => {
                    return refuse(chunk, chunk_start, Fault::LoneDollarStar)
                }
                None => break,
                Some(_) => i = i.saturating_add(2),
            },
            b'#' | b'?' => return refuse(chunk, i, Fault::SharpOrQuestionMark),
            _ => i = i.saturating_add(1),
        }
    }
    // The last byte was a `/` (or there are no bytes): the chunk it opens is
    // empty. Upstream tests this before reading anything; here position decides
    // which fault comes first.
    if chunk_start == bytes.len() {
        return refuse(chunk, bytes.len(), Fault::EmptyChunk);
    }
    Ok(())
}

// ──────────────────────────────────────────────────────────────────
// R300 — outbound-side gate guarding zenoh-pico bug #3 (SIGABRT)
//
// R311gb (Track 2) — this whole section stays `alloc`-gated: it guards
// the outbound DECLARE *wire emit* path (consumed by the AP-only
// `session_glue` send-declare builders), which is AP-retention per the
// Track 2 borrow boundary. Only the inbound canon core above is
// no-alloc.
// ──────────────────────────────────────────────────────────────────

#[cfg(feature = "alloc")]
use alloc::string::String;

/// The text an outbound-keyexpr refusal quotes ([`OutboundKeyexprError`]): a `String`
/// on the heap profile, and on a build with no allocator a text of
/// `DIAGNOSTIC_TEXT_BYTES`. It is DIAGNOSTIC: what a person reads in the refusal's
/// message, never a value anything acts on, so a quote longer than the bound is cut at
/// a character boundary rather than refused. The bound is small because the refusal
/// is returned by value, and a keyexpr's whole 256 bytes twice would make every
/// `Result` that can carry it large.
#[cfg(feature = "alloc")]
pub type DiagnosticText = String;
/// See the heap form of this alias.
#[cfg(all(feature = "storage-profile", not(feature = "alloc")))]
pub type DiagnosticText = heapless::String<DIAGNOSTIC_TEXT_BYTES>;

/// How much of a keyexpr a refusal quotes on a build with no allocator.
#[cfg(all(feature = "storage-profile", not(feature = "alloc")))]
pub const DIAGNOSTIC_TEXT_BYTES: usize = 48;

/// `text` as a [`DiagnosticText`], or the empty text when the heap has no room for the copy: the
/// refusal that quotes it stands without the quote, and a full heap never ends the program here.
#[cfg(feature = "alloc")]
fn diagnostic_text(text: &str) -> DiagnosticText {
    let mut out = DiagnosticText::new();
    // Refused, `out` is left empty, which is the answer.
    let _ = crate::bounded::push_heap_text(&mut out, text);
    out
}

/// `text` as a [`DiagnosticText`], cut at the last character boundary that fits.
#[cfg(all(feature = "storage-profile", not(feature = "alloc")))]
fn diagnostic_text(text: &str) -> DiagnosticText {
    let mut end = text.len().min(DIAGNOSTIC_TEXT_BYTES);
    // 0 is a boundary, so the walk stops there at the latest.
    while !text.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    let mut out = DiagnosticText::new();
    // Cannot fail: `end` is at most the capacity.
    let _ = out.push_str(text.get(..end).unwrap_or_default());
    out
}

/// Errors returned by [`check_outbound_keyexpr_pico_safe`] when an
/// outbound DECLARE-side keyexpr (after mapping-table reconstruction)
/// would either fail the structural canon or trip a known buggy
/// zenoh-pico canon path on the receive side.
///
/// ## Scope
///
/// This error type sits one layer above [`KeyexprCanonError`]:
///
/// * [`KeyexprCanonError`] is the faithful mirror of zenoh-pico's
///   `zp_keyexpr_canon_status_t` — "what does pico's canon reject".
/// * [`OutboundKeyexprError`] adds a wz-side defensive variant
///   ([`OutboundKeyexprError::PicoBugThreeFamily`]) that detects
///   keyexpr shapes pico's canon ACCEPTS structurally but then
///   CRASHES on at canonical rewrite time (R299 fixture documented
///   bug #3 — `vendor/zenoh-pico/src/session/keyexpr.c:340`
///   `assert(false)` SIGABRT).
///
/// The gate is NARROW (R300 scope): only the SIGABRT-prone shape
/// (`** chunk` + literal chunk(s) + `*`-shape chunk) is rejected.
/// The wire-interop-drift shapes (R299 bug #1 / bug #2 — wrong
/// output but no crash) remain allowed; rejecting those is the
/// architectural carry \[R299 #3\] that requires a separate decision
/// round.
///
/// ## Where the SIGABRT comes from
///
/// pico's `__zp_canon_prefix` case-1 branch (single-byte chunk that
/// is NOT `*` while `in_big_wild = true`) takes the
/// `else { advance; continue; }` path which SKIPS the post-walk
/// `in_big_wild = false` reset. A subsequent `*`-shape chunk then
/// re-enters case-1 with stale `in_big_wild` and returns
/// `SINGLE_STAR_AFTER_DOUBLE_STAR` with `*len` pointing at the `/`
/// between the literal and the `*`. Main canonize then fails the
/// `chunk_end - reader == 2` precondition and triggers
/// `assert(false)`, aborting the receiving process via SIGABRT.
///
/// R311y544 — this paragraph used to say the trigger fires on
/// multi-char literals as well (`**/foo/*`, `**/abc/*/def`), citing
/// the R299 fixture `canon_known_pico_anomaly_double_star_literal_star_aborts`
/// as empirical. That fixture never called pico on them; it says in so
/// many words that it cannot, because an in-process abort would take
/// the test binary with it. A SUBPROCESS can, and does
/// (`layer3_keyexpr_canon::canon_pico_abort_family_is_single_byte_chunks_only_measured`):
/// a real `_z_keyexpr_canonize` canonizes both of those to themselves.
///
/// Only a chunk of length ONE holds the window open, because
/// `case 1:` (`keyexpr.c:130-138`) is the only branch that reaches the
/// reset-skipping `else { advance; continue; }`. Anything longer falls
/// through to the char-walk and runs `in_big_wild = false`
/// (`keyexpr.c:206`). The window must ALSO have at least one
/// intervening chunk: with the closer adjacent to the `**`, pico's
/// `pos - 3` offset addresses the `**` chunk correctly and the result
/// is bug #1 (wrong output) rather than an abort.
#[cfg(feature = "storage-profile")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutboundKeyexprError {
    /// Input failed the structural keyexpr grammar (empty chunk,
    /// reserved character, unbound `$`, bare `*` mid-chunk, …). The
    /// inner [`KeyexprCanonError`] carries the specific
    /// pico-`zp_keyexpr_canon_status_t` mirror code.
    NotCanonical(KeyexprCanonError),
    /// Input would crash zenoh-pico's `_z_keyexpr_canonize` on the
    /// receive side via SIGABRT (R299 bug #3 family). The shape is
    /// `** chunk` followed by at least one non-`*`-shape chunk
    /// followed by a `*`-shape chunk (single `*`, `**`, or any
    /// `$*`-only run that canonizes to `*`).
    PicoBugThreeFamily {
        /// The full input keyexpr (post mapping-table
        /// reconstruction), preserved verbatim for diagnostics.
        keyexpr: DiagnosticText,
        /// The trailing `*`-shape chunk that closed the bug window.
        offending_chunk: DiagnosticText,
    },
}

#[cfg(feature = "storage-profile")]
impl fmt::Display for OutboundKeyexprError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotCanonical(inner) => {
                write!(f, "outbound keyexpr non-canonical: {inner}")
            }
            Self::PicoBugThreeFamily {
                keyexpr,
                offending_chunk,
            } => write!(
                f,
                "outbound keyexpr `{keyexpr}` would crash zenoh-pico via \
                 SIGABRT (R299 bug #3 — `**` chunk followed by literal \
                 then `*`-shape chunk `{offending_chunk}`)"
            ),
        }
    }
}

#[cfg(feature = "storage-profile")]
impl core::error::Error for OutboundKeyexprError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::NotCanonical(inner) => Some(inner),
            Self::PicoBugThreeFamily { .. } => None,
        }
    }
}

/// Check whether an outbound DECLARE-side keyexpr is safe to send to
/// a zenoh-pico peer.
///
/// Returns `Ok(())` when the input is both structurally canonical
/// (per [`canonize_keyexpr`]) and outside the R299-documented
/// SIGABRT pattern family. Returns
/// [`OutboundKeyexprError::NotCanonical`] when the input violates
/// the keyexpr grammar, and
/// [`OutboundKeyexprError::PicoBugThreeFamily`] when the input would
/// trigger the receive-side `assert(false)` at
/// `vendor/zenoh-pico/src/session/keyexpr.c:340`.
///
/// The input is expected to be the FULL reconstructed keyexpr — the
/// caller (e.g. `crate::session_glue::SessionLinkActions` outbound
/// DECLARE paths) must resolve `(mapping_id, suffix)` to a literal
/// before invoking this check; otherwise a cross-boundary bug #3
/// pattern (prefix=`"**"` + suffix=`"/c/*"`) slips through.
///
/// # Examples
///
/// ```
/// use wz_session_core::keyexpr_canon::{
///     check_outbound_keyexpr_pico_safe, OutboundKeyexprError,
/// };
///
/// // Safe — no `**` chunk.
/// assert!(check_outbound_keyexpr_pico_safe("home/temp").is_ok());
///
/// // Safe — `**` directly followed by `*` (R299 bug #1, no crash;
/// // wire-interop drift deferred to architectural carry R299 #3).
/// assert!(check_outbound_keyexpr_pico_safe("**/*").is_ok());
///
/// // Reject — `**` + literal + `*` (R299 bug #3, SIGABRT on pico).
/// assert!(matches!(
///     check_outbound_keyexpr_pico_safe("**/c/*"),
///     Err(OutboundKeyexprError::PicoBugThreeFamily { .. }),
/// ));
/// ```
// Out of line: what makes a refusal's text is laid out here and not at each caller.
#[cfg(feature = "storage-profile")]
#[inline(never)]
pub fn check_outbound_keyexpr_pico_safe(input: &str) -> Result<(), OutboundKeyexprError> {
    if is_outbound_pico_safe(input) {
        return Ok(());
    }
    outbound_walked(input)
}

/// Whether [`check_outbound_keyexpr_pico_safe`] answers `Ok` for `input`: the same verdict for a
/// caller that tells no one why, with no refusal's text made to be dropped.
// Out of line: every door and the tables ask it.
#[cfg(feature = "storage-profile")]
#[inline(never)]
pub fn is_outbound_pico_safe(input: &str) -> bool {
    is_plain_canon(input) || matches!(offending_chunk(input), Ok(None))
}

/// [`check_outbound_keyexpr_pico_safe`] as the pass answers it, for any text.
#[cfg(feature = "storage-profile")]
fn outbound_walked(input: &str) -> Result<(), OutboundKeyexprError> {
    match offending_chunk(input).map_err(OutboundKeyexprError::NotCanonical)? {
        Some(offending) => Err(OutboundKeyexprError::PicoBugThreeFamily {
            keyexpr: diagnostic_text(input),
            offending_chunk: diagnostic_text(offending),
        }),
        None => Ok(()),
    }
}

/// The chunk of `input` zenoh-pico's rewrite aborts on, or the refusal of a text not in canon
/// form.
// Out of line: the check that quotes its refusal and the one that answers yes or no walk the text
// through this one body.
#[cfg(feature = "storage-profile")]
#[inline(never)]
fn offending_chunk(input: &str) -> Result<Option<&'static str>, KeyexprCanonError> {
    // The structural verdict and the abort shape are read in one walk of the text. The verdict
    // comes first: the wire emit path uses the raw suffix verbatim (R300 NARROW scope; pre-emit
    // canonization is the R299 carry #3 architectural decision), so no canonical form is built
    // and the check allocates nothing.
    match verdict_walk(input, KeyexprDialect::Pico)?.pico_abort {
        PicoAbortWatch::Aborts(offending) => Ok(Some(offending)),
        PicoAbortWatch::Open { .. } | PicoAbortWatch::Safe => Ok(None),
    }
}

/// The bug #3 family, followed a chunk at a time as the pass judges each one: a direct
/// model of pico's `__zp_canon_prefix` chunk loop
/// (`vendor/zenoh-pico/src/session/keyexpr.c:121-209`), because that loop is what decides
/// whether the abort fires.
///
/// ONLY a chunk of length 1 keeps the window open. pico reaches the reset-skipping
/// `else { advance; continue; }` exclusively from `case 1:` (`keyexpr.c:130-138`); every chunk
/// of length >= 2 that is not `**` falls through to the char-walk and runs
/// `in_big_wild = false` (`keyexpr.c:206`). R311y544 measured this rather than reading it:
/// `layer3_keyexpr_canon::canon_pico_abort_family_is_single_byte_chunks_only_measured` runs the
/// real `_z_keyexpr_canonize` in a subprocess and pins the outcome for each shape, including the
/// `**/ab/*` vs `**/a/*` boundary; `**/foo/*` and `**/abc/*/def` canonize to themselves on a
/// real pico.
///
/// The closer must be an exact `*` or `**`. A `$*`-shape closer takes pico's LONE_DOLLAR_STAR
/// branch, whose offset addresses the `$*` chunk itself, so it cannot trip the assert
/// (measured: `**/c/$*` returns `**/c/*`).
///
/// The model stops at the first chunk for which pico's loop leaves `Z_KEYEXPR_CANON_SUCCESS`,
/// because that is where `__zp_canon_prefix` returns. Past that point control is in the rewrite
/// loop (`keyexpr.c:342-422`), which carries no assert, so nothing later in the keyexpr can
/// abort.
#[cfg(feature = "storage-profile")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PicoAbortWatch {
    /// pico's loop is still running.
    Open {
        /// pico's `in_big_wild`, set by a `**` chunk.
        big_wild: bool,
        /// Whether a chunk has passed since that `**` while the window stayed open. It is
        /// what separates an ABORT from bug #1: pico's rewrite offset is `pos(closer) - 3`,
        /// which addresses the `**` chunk exactly when the closer is adjacent to it, and lands
        /// mid-keyexpr otherwise (`keyexpr.c:132` / `:147` vs the `chunk_end - reader == 2`
        /// precondition at `:330`).
        intervening: bool,
    },
    /// pico's loop returned on a chunk that does not abort.
    Safe,
    /// pico's loop returns on this closer and the rewrite aborts.
    Aborts(&'static str),
}

#[cfg(feature = "storage-profile")]
impl PicoAbortWatch {
    const START: Self = Self::Open {
        big_wild: false,
        intervening: false,
    };

    /// The watch once pico's loop has read one more chunk, of `shape` and `len` bytes as the
    /// text holds it.
    fn see(self, shape: ChunkShape, len: usize) -> Self {
        let Self::Open {
            big_wild,
            intervening,
        } = self
        else {
            return self;
        };
        match shape {
            // SINGLE_STAR_AFTER_DOUBLE_STAR or DOUBLE_STAR_AFTER_DOUBLE_STAR: the loop ends here.
            ChunkShape::SingleStar | ChunkShape::DoubleStar if big_wild => {
                if !intervening {
                    Self::Safe
                } else if shape == ChunkShape::DoubleStar {
                    Self::Aborts("**")
                } else {
                    Self::Aborts("*")
                }
            }
            ChunkShape::DoubleStar => Self::Open {
                big_wild: true,
                intervening: false,
            },
            // pico's `case 1:` else-branch with the window closed: nothing to carry.
            ChunkShape::SingleStar => self,
            // LONE_DOLLAR_STAR, whose offset addresses this chunk itself.
            ChunkShape::LoneDollarStar => Self::Safe,
            // pico's `case 1:`: advance without resetting the window.
            ChunkShape::Mixed if len == 1 => Self::Open {
                big_wild,
                intervening: big_wild,
            },
            // Any longer chunk reaches the char-walk, which resets it.
            ChunkShape::Mixed => Self::START,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`canon_status`] stops where zenoh-pico's walk stops, at the first chunk that needs a
    /// rewrite or is refused, so a refusal later in the text is not answered before a rewrite
    /// earlier in it; it is `Ok` exactly where the pico dialect's [`is_canon`] holds; and it
    /// answers as upstream zenoh where zenoh-pico's walk is defective, so a chunk of one byte is
    /// judged (`a/#`, `a/$`) and ends a wild run (`**/a/*`). Turned red by a rewrite answered as a refusal,
    /// by the chunks read in another order, or by a status that disagrees with the canon pass.
    #[test]
    fn canon_status_stops_where_picos_walk_stops() {
        use CanonStop::{
            DoubleStarAfterDoubleStar, LoneDollarStar, Refused, SingleStarAfterDoubleStar,
        };
        use KeyexprCanonError as E;
        let cases: [(&str, Result<(), CanonStop>); 21] = [
            ("a/b", Ok(())),
            ("*/**", Ok(())),
            ("a/**/bc/*", Ok(())),
            ("demo/$*x", Ok(())),
            ("**/a/*", Ok(())),
            ("a/$*", Err(LoneDollarStar)),
            ("**/$*", Err(LoneDollarStar)),
            ("a/**/*", Err(SingleStarAfterDoubleStar)),
            ("a/**/**", Err(DoubleStarAfterDoubleStar)),
            ("a/$*/b#", Err(LoneDollarStar)),
            ("a/$*/", Err(LoneDollarStar)),
            ("a#/$*", Err(Refused(E::ContainsSharpOrQmark))),
            ("a//$*", Err(Refused(E::EmptyChunk))),
            ("", Err(Refused(E::EmptyChunk))),
            ("a/b/", Err(Refused(E::EmptyChunk))),
            ("a*b", Err(Refused(E::StarsInChunk))),
            ("a$*$*", Err(Refused(E::DollarAfterDollarOrStar))),
            ("a$b", Err(Refused(E::ContainsUnboundDollar))),
            ("a/$", Err(Refused(E::ContainsUnboundDollar))),
            ("a/#", Err(Refused(E::ContainsSharpOrQmark))),
            ("a/?/$*", Err(Refused(E::ContainsSharpOrQmark))),
        ];
        for (text, status) in cases {
            assert_eq!(canon_status(text.as_bytes()), status, "{text}");
            assert_eq!(
                status.is_ok(),
                is_canon(text, KeyexprDialect::Pico),
                "{text}: the canon pass agrees"
            );
        }
        assert_eq!(
            canon_status(b"a/\xff"),
            Ok(()),
            "any bytes, as zenoh-pico reads them"
        );
    }

    /// The length of a form, written nowhere, is the length the canonizer writes, for texts it
    /// keeps, rewrites, shortens past the byte bound and refuses, in both dialects. Turned red by
    /// `canon_len` counting a byte the pass does not write, or bounding the text's length.
    #[test]
    fn a_forms_length_is_the_length_the_canonizer_writes() {
        let long = alloc::format!("a/{}b", "$*".repeat(caps::MAX_KEYEXPR_BYTES));
        let inputs = [
            "home/temp",
            "home/$*/temp",
            "home/$*$*$*foo",
            "home/**/*/temp",
            "a/**/**/b",
            long.as_str(),
            "home//temp",
            "home/foo?bar",
            "",
        ];
        for dialect in [KeyexprDialect::Pico, KeyexprDialect::ZenohC] {
            for input in inputs {
                let mut out = alloc::vec![0u8; input.len()];
                assert_eq!(
                    canon_len(input, dialect),
                    canonize_into(input, &mut out, dialect),
                    "{input:?} in {dialect:?}"
                );
            }
        }
        assert_eq!(
            canon_len(&long, KeyexprDialect::Pico),
            Ok(5),
            "past the bound"
        );
    }

    /// A kept form is found from the text it was made of, and no other bytes are: not the text
    /// where it is not its own form, not a form of another text of the same length, not a form cut
    /// short, and nothing for a text with no form. Turned red by `is_form_of` judging the text
    /// against itself, or taking a form that the text's form only begins with.
    #[test]
    fn a_kept_form_is_found_from_the_text_alone() {
        let dialect = KeyexprDialect::Pico;
        assert!(is_form_of(b"home/*/temp", "home/$*/temp", dialect));
        assert!(is_form_of(b"home/*/**/temp", "home/**/*/temp", dialect));
        assert!(
            is_form_of(b"home/temp", "home/temp", dialect),
            "its own form"
        );
        assert!(
            !is_form_of(b"home/$*/temp", "home/$*/temp", dialect),
            "not its form"
        );
        assert!(
            !is_form_of(b"home/*/tamp", "home/$*/temp", dialect),
            "another text"
        );
        assert!(!is_form_of(b"home/*", "home/$*/temp", dialect), "cut short");
        assert!(!is_form_of(b"home/temp/x", "home/temp", dialect), "longer");
        assert!(!is_form_of(b"home//temp", "home//temp", dialect), "no form");
    }

    /// The canon check answers what comparing the canonizer's answer with the text answers, in
    /// both dialects: for canonical texts, texts the canonizer rewrites (a `$*` chunk, a run of
    /// `$*`, a wild run out of order, the split between the dialects), and texts it refuses.
    #[test]
    fn the_canon_check_is_the_canonizer_compared_with_the_text() {
        let inputs = [
            "home/temp",
            "a",
            "home/*/temp",
            "home/$*/temp",
            "home/$*$*$*foo",
            "home/$*foo",
            "home/**/*/temp",
            "home/*/**/temp",
            "**/$*/temp",
            "*/**/temp",
            "**/*",
            "*/**",
            "home//temp",
            "/home",
            "home/",
            "home/foo?bar",
            "foo$bar",
            "",
        ];
        let mut canon = 0usize;
        for dialect in [KeyexprDialect::Pico, KeyexprDialect::ZenohC] {
            for input in inputs {
                let compared =
                    canonize_keyexpr_in(input, dialect).is_ok_and(|form| form.as_str() == input);
                assert_eq!(is_canon(input, dialect), compared, "{input:?} {dialect:?}");
                canon = canon.saturating_add(usize::from(compared));
            }
        }
        // Both answers are met, so a check that always said one of them would fail.
        assert!(canon > 0 && canon < inputs.len().saturating_mul(2));
    }

    /// The writer into a buffer and the writer over the text give the canonizer's answer, form
    /// and refusal, in both dialects, for canonical texts, texts the canonizer rewrites and texts
    /// it refuses.
    #[test]
    fn the_three_writers_give_one_answer() {
        let inputs = [
            "home/temp",
            "home/$*/temp",
            "home/$*$*$*foo",
            "home/**/*/temp",
            "**/$*/temp",
            "**/*",
            "a/**/**",
            "$*$*/$*",
            "home//temp",
            "home/",
            "home/foo?bar",
            "foo$bar",
            "",
        ];
        for dialect in [KeyexprDialect::Pico, KeyexprDialect::ZenohC] {
            for input in inputs {
                let formed = canonize_keyexpr_in(input, dialect);
                let mut out = [0u8; 32];
                let into = canonize_into(input, &mut out, dialect);
                let mut text = [0u8; 32];
                text[..input.len()].copy_from_slice(input.as_bytes());
                let in_place = canonize_in_place(&mut text[..input.len()], dialect);
                match formed {
                    Ok(form) => {
                        let form = form.as_str().as_bytes();
                        assert_eq!(into, Ok(form.len()), "{input:?} {dialect:?}");
                        assert_eq!(&out[..form.len()], form, "{input:?} {dialect:?}");
                        assert_eq!(in_place, Ok(form.len()), "{input:?} {dialect:?}");
                        assert_eq!(&text[..form.len()], form, "{input:?} {dialect:?}");
                    }
                    Err(refused) => {
                        assert_eq!(into, Err(refused.clone()), "{input:?} {dialect:?}");
                        assert_eq!(in_place, Err(refused), "{input:?} {dialect:?}");
                    }
                }
            }
        }
    }

    /// A key in pieces canonizes as the key the pieces make: a chunk that lies across a piece's
    /// end, a `$*` run cut between two pieces, and a wild run joined across a `/` of its own
    /// piece; an empty piece is read as nothing, and a refusal is the joined key's.
    #[test]
    fn a_key_in_pieces_canonizes_as_the_key_they_make() {
        let cases: [(&[&str], Result<&str, KeyexprCanonError>); 6] = [
            (&["home/te", "mp/$", "*$*x"], Ok("home/temp/$*x")),
            (&["a/$", "*", "/b"], Ok("a/*/b")),
            (&["a/**", "/", "*/b"], Ok("a/*/**/b")),
            (&["", "a", ""], Ok("a")),
            (&["a/", "/b"], Err(KeyexprCanonError::EmptyChunk)),
            (&["a?", "b"], Err(KeyexprCanonError::ContainsSharpOrQmark)),
        ];
        for (pieces, expected) in cases {
            let mut parts: [&[u8]; 3] = [&[]; 3];
            for (slot, piece) in parts.iter_mut().zip(pieces) {
                *slot = piece.as_bytes();
            }
            let mut out = [0u8; 32];
            let written =
                canonize_parts_into(&parts[..pieces.len()], &mut out, KeyexprDialect::Pico)
                    .map(|len| &out[..len]);
            assert_eq!(written, expected.map(str::as_bytes), "{pieces:?}");
        }
        let mut short = [0u8; 4];
        let parts: [&[u8]; 2] = [b"home", b"/temp"];
        assert_eq!(
            canonize_parts_into(&parts, &mut short, KeyexprDialect::Pico),
            Err(KeyexprCanonError::ExceedsCapacity)
        );
    }

    /// The writer into room of no set bytes gives the form the writer into a buffer gives, as a
    /// view of the room's first bytes, and writes no byte past the form; a form past the room is
    /// refused as past the capacity. Turned red by a form read from past what was written, or a
    /// piece written past it.
    #[test]
    fn a_form_written_into_unset_room_is_its_first_bytes_and_no_more() {
        let parts: [&[u8]; 3] = [b"home/te", b"mp/$", b"*$*x"];
        let mut out = [0u8; 32];
        let len = canonize_parts_into(&parts, &mut out, KeyexprDialect::Pico).expect("a key");
        let mut room = [MaybeUninit::new(0xa5u8); 32];
        let form = canonize_parts_uninit(&parts, &mut room, KeyexprDialect::Pico).expect("a key");
        assert_eq!(form, b"home/temp/$*x");
        assert_eq!(form, &out[..len]);
        // SAFETY: every byte of the room was set before the walk, which writes only bytes.
        let after = room.map(|byte| unsafe { byte.assume_init() });
        assert_eq!(&after[..len], b"home/temp/$*x");
        assert!(after[len..].iter().all(|&byte| byte == 0xa5), "{after:?}");

        let mut short = [MaybeUninit::<u8>::uninit(); 12];
        assert_eq!(
            canonize_parts_uninit(&parts, &mut short, KeyexprDialect::Pico),
            Err(KeyexprCanonError::ExceedsCapacity)
        );
        let refused: [&[u8]; 2] = [b"a?", b"b"];
        assert_eq!(
            canonize_parts_uninit(&refused, &mut room, KeyexprDialect::Pico),
            Err(KeyexprCanonError::ContainsSharpOrQmark)
        );
    }

    /// A key made of parts is its form under `Canonized`, and under `AsGiven` only when the
    /// parts already spell the form; a refusal of the canonizer is named under both, and a form
    /// that is not text is refused. Turned red by `spelled_by` reading one part too few, or
    /// the `AsGiven` check run under `Canonized`.
    #[test]
    fn a_key_of_parts_is_taken_as_its_form_says() {
        let mut room = [MaybeUninit::<u8>::uninit(); 32];
        let rewritten: [&[u8]; 2] = [b"a/x$*", b"$*/b"];
        assert_eq!(
            canonize_parts_as(
                &rewritten,
                &mut room,
                KeyexprDialect::Pico,
                PartsForm::Canonized
            ),
            Ok("a/x$*/b")
        );
        assert_eq!(
            canonize_parts_as(
                &rewritten,
                &mut room,
                KeyexprDialect::Pico,
                PartsForm::AsGiven
            ),
            Err(PartsRefusal::NotAsGiven)
        );
        let canon: [&[u8]; 3] = [b"a/b", b"/", b"c"];
        for form in [PartsForm::Canonized, PartsForm::AsGiven] {
            assert_eq!(
                canonize_parts_as(&canon, &mut room, KeyexprDialect::Pico, form),
                Ok("a/b/c")
            );
        }
        let short: [&[u8]; 2] = [b"a/b", b"c"];
        assert_eq!(
            canonize_parts_as(&short, &mut room, KeyexprDialect::Pico, PartsForm::AsGiven),
            Ok("a/bc")
        );
        let refused: [&[u8]; 2] = [b"a", b"//b"];
        for form in [PartsForm::Canonized, PartsForm::AsGiven] {
            assert_eq!(
                canonize_parts_as(&refused, &mut room, KeyexprDialect::Pico, form),
                Err(PartsRefusal::Canon(KeyexprCanonError::EmptyChunk))
            );
        }
        let mut tight = [MaybeUninit::<u8>::uninit(); 3];
        assert_eq!(
            canonize_parts_as(
                &canon,
                &mut tight,
                KeyexprDialect::Pico,
                PartsForm::Canonized
            ),
            Err(PartsRefusal::Canon(KeyexprCanonError::ExceedsCapacity))
        );
        let bytes: [&[u8]; 1] = [b"a/\xff"];
        assert_eq!(
            canonize_parts_as(
                &bytes,
                &mut room,
                KeyexprDialect::Pico,
                PartsForm::Canonized
            ),
            Err(PartsRefusal::NotText)
        );
    }

    /// Under `Verbatim` a key of parts is their text as written, whether or not it is in canon
    /// form, or has one; it is refused only past the room and where it is not UTF-8. Turned red by
    /// a `Verbatim` that canonizes, judges the text, or writes a part over the one before it.
    #[test]
    fn a_key_of_parts_taken_verbatim_is_their_text() {
        let mut room = [MaybeUninit::<u8>::uninit(); 32];
        for (parts, text) in [
            ([b"a/**".as_slice(), b"/**/b"], "a/**/**/b"),
            ([b"a/", b"$*"], "a/$*"),
            ([b"a", b"//b"], "a//b"),
            ([b"a/b", b"/"], "a/b/"),
            ([b"a/b", b"/c"], "a/b/c"),
        ] {
            assert_eq!(
                canonize_parts_as(&parts, &mut room, KeyexprDialect::Pico, PartsForm::Verbatim),
                Ok(text)
            );
        }
        let mut tight = [MaybeUninit::<u8>::uninit(); 4];
        assert_eq!(
            canonize_parts_as(
                &[b"a/b".as_slice(), b"/c"],
                &mut tight,
                KeyexprDialect::Pico,
                PartsForm::Verbatim
            ),
            Err(PartsRefusal::Canon(KeyexprCanonError::ExceedsCapacity))
        );
        assert_eq!(
            canonize_parts_as(
                &[b"a/\xff".as_slice()],
                &mut room,
                KeyexprDialect::Pico,
                PartsForm::Verbatim
            ),
            Err(PartsRefusal::NotText)
        );
    }

    /// The matcher relates a key not in canon form as its canon form in every relation but one: of
    /// a set of probes, literal and wild, each is matched and met by the one exactly as by the
    /// other, and covered alike where the text is the covered side; as the covering side, three
    /// inclusions differ, which an inclusion asked of a key held as given reads on its form
    /// ([`keyexpr_includes_as_canon`]). A text with no canon form (an empty chunk) meets nothing.
    /// Turned red by any further relation the matcher answers otherwise for a repeated `**`, a
    /// `*` after `**` or a lone `$*` chunk than for the chunk the canonizer writes for it.
    #[cfg(all(
        feature = "keyexpr-wildcard-single",
        feature = "keyexpr-wildcard-double",
        feature = "keyexpr-dollar-star",
        feature = "keyexpr-includes"
    ))]
    #[test]
    fn a_key_not_in_canon_form_relates_as_its_canon_form() {
        use crate::keyexpr_match::{keyexpr_includes, keyexpr_intersects, keyexpr_matches};
        const PROBES: [&str; 16] = [
            "a", "a/b", "a/x/b", "a/x/y/b", "a/b/c", "x/b", "b", "a/x", "a/*", "a/**", "**",
            "a/*/b", "@x/b", "a/@x/b", "a/x$*", "*/b",
        ];
        let mut differ = alloc::vec::Vec::new();
        for (given, canon) in [
            ("a/**/**/b", "a/**/b"),
            ("**/**/b", "**/b"),
            ("**/*", "*/**"),
            ("a/**/*", "a/*/**"),
            ("a/$*", "a/*"),
            ("a/$*/b", "a/*/b"),
        ] {
            let mut text = [0u8; 16];
            text[..given.len()].copy_from_slice(given.as_bytes());
            let len =
                canonize_in_place(&mut text[..given.len()], KeyexprDialect::Pico).expect("a form");
            assert_eq!(&text[..len], canon.as_bytes(), "{given}");
            for probe in PROBES {
                for (relation, of_given, of_canon) in [
                    (
                        "meets",
                        keyexpr_intersects(given, probe),
                        keyexpr_intersects(canon, probe),
                    ),
                    (
                        "matches",
                        keyexpr_matches(given, probe),
                        keyexpr_matches(canon, probe),
                    ),
                    (
                        "covers",
                        keyexpr_includes(given, probe),
                        keyexpr_includes(canon, probe),
                    ),
                    (
                        "is covered by",
                        keyexpr_includes(probe, given),
                        keyexpr_includes(probe, canon),
                    ),
                ] {
                    if of_given != of_canon {
                        differ.push(alloc::format!("{given} {relation} {probe}: {of_given}"));
                    }
                }
            }
        }
        // The matcher reads a superset as it is, and these alone it answers otherwise than for the
        // canon form: an inclusion asked of a key held as given reads its form
        // ([`keyexpr_includes_as_canon`]).
        assert_eq!(
            differ,
            [
                "**/* covers a/**: false",
                "a/$* covers a/*: false",
                "a/$*/b covers a/*/b: false",
            ],
            "{differ:#?}"
        );
        for given in ["a//b", "a/b/", "/a/b"] {
            let mut text = [0u8; 16];
            text[..given.len()].copy_from_slice(given.as_bytes());
            assert!(
                canonize_in_place(&mut text[..given.len()], KeyexprDialect::Pico).is_err(),
                "{given}"
            );
            for probe in PROBES {
                assert!(!keyexpr_intersects(given, probe), "{given} meets {probe}");
            }
        }
    }

    /// The inclusion read on a superset's canon form answers for a superset not in canon form what
    /// it answers for its form, where the matcher alone answers otherwise, and a superset with no
    /// form includes nothing. Turned red by `keyexpr_includes_as_canon` asking the matcher of the
    /// text as given.
    #[cfg(all(
        feature = "keyexpr-wildcard-single",
        feature = "keyexpr-wildcard-double",
        feature = "keyexpr-dollar-star",
        feature = "keyexpr-includes"
    ))]
    #[test]
    fn an_inclusion_is_read_on_the_supersets_canon_form() {
        use crate::keyexpr_match::keyexpr_includes;
        for (given, canon, subset) in [
            ("**/*", "*/**", "a/**"),
            ("a/$*", "a/*", "a/*"),
            ("a/$*/b", "a/*/b", "a/*/b"),
        ] {
            assert!(
                !keyexpr_includes(given, subset),
                "the matcher alone: {given}"
            );
            assert!(keyexpr_includes(canon, subset), "{canon}");
            assert!(
                keyexpr_includes_as_canon(given, subset),
                "{given} over {subset}"
            );
            assert!(keyexpr_includes_as_canon(canon, subset), "CONTROL {canon}");
        }
        assert!(!keyexpr_includes_as_canon("a//b", "a//b"));
        assert!(
            !keyexpr_includes_as_canon("a/*", "b/*"),
            "CONTROL: no inclusion"
        );
    }

    /// A received key is held as its canon form: a key in canon form as it came, one that is not
    /// rewritten, one with no form refused. Turned red by `into_canon_form` passing a text on
    /// unjudged or keeping one with an empty chunk.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_received_key_is_held_as_its_canon_form() {
        use alloc::string::ToString;
        for (given, held) in [
            ("a/b", Some("a/b")),
            ("a/**/**/b", Some("a/**/b")),
            ("**/*", Some("*/**")),
            ("a/$*", Some("a/*")),
            ("a//b", None),
            ("a/b/", None),
        ] {
            assert_eq!(
                into_canon_form(given.to_string()).as_deref(),
                held,
                "{given}"
            );
        }
    }

    /// A text longer than any key a bounded profile holds is taken when its form is short: the
    /// writers bound the form, not the text.
    #[test]
    fn a_long_text_whose_form_is_short_is_taken() {
        let mut text = [b'$'; 2 * caps::MAX_KEYEXPR_BYTES + 4];
        text[..2].copy_from_slice(b"a/");
        for pair in text[2..2 * caps::MAX_KEYEXPR_BYTES + 2]
            .as_chunks_mut::<2>()
            .0
        {
            *pair = *b"$*";
        }
        text[2 * caps::MAX_KEYEXPR_BYTES + 2..].copy_from_slice(b"/b");
        let input = core::str::from_utf8(&text).expect("ASCII");
        for dialect in [KeyexprDialect::Pico, KeyexprDialect::ZenohC] {
            let mut out = [0u8; 5];
            assert_eq!(
                canonize_into(input, &mut out, dialect),
                Ok(5),
                "{dialect:?}"
            );
            assert_eq!(&out, b"a/*/b", "{dialect:?}");
            let mut over = text;
            assert_eq!(canonize_in_place(&mut over, dialect), Ok(5), "{dialect:?}");
            assert_eq!(&over[..5], b"a/*/b", "{dialect:?}");
        }
    }

    /// A form one byte past the buffer is refused as past the capacity, and one that fits is
    /// taken; a refused text that fits is refused for its grammar.
    #[test]
    fn a_form_past_the_buffer_is_refused() {
        let mut short = [0u8; 8];
        assert_eq!(
            canonize_into("home/temp", &mut short, KeyexprDialect::Pico),
            Err(KeyexprCanonError::ExceedsCapacity)
        );
        let mut exact = [0u8; 9];
        assert_eq!(
            canonize_into("home/temp", &mut exact, KeyexprDialect::Pico),
            Ok(9)
        );
        assert_eq!(&exact, b"home/temp");
        assert_eq!(
            canonize_into("a?b", &mut short, KeyexprDialect::Pico),
            Err(KeyexprCanonError::ContainsSharpOrQmark)
        );
    }

    // ── The one walk answers what the canonizer written as two passes answered ──

    #[cfg(feature = "alloc")]
    use alloc::string::String;
    #[cfg(feature = "alloc")]
    use alloc::{borrow::ToOwned, format, vec, vec::Vec};

    /// The walk the one pass replaced, kept whole as the oracle the pass is held to: a pull
    /// iterator over the text read at random places, which judges a chunk before it writes it,
    /// and the five writers as they stepped it.
    #[cfg(feature = "alloc")]
    mod old {
        use core::mem::MaybeUninit;

        use alloc::borrow::ToOwned;
        use alloc::string::String;

        #[cfg(feature = "storage-profile")]
        use super::super::PicoAbortWatch;
        use super::super::{
            caps, exceeds_byte_bound, write_bytes, BoundedString, ChunkShape, KeyexprCanonError,
            KeyexprDialect, Profile, Storage, MAX_KEYEXPR_CHUNKS,
        };

        /// The text the walk reads a byte at a time: the parts of a text, in order, read as the one text
        /// they make with no copy of it made. A text that lies in one place is one part. Every walk reads
        /// this one type, so the walk is built once for every writer and for a key in pieces
        /// ([`canonize_parts_into`]) alike.
        struct Parts<'p, 'b>(&'p [&'b [u8]]);

        impl Parts<'_, '_> {
            /// How many bytes the text holds.
            fn bytes_len(&self) -> usize {
                self.0
                    .iter()
                    .fold(0usize, |sum, part| sum.saturating_add(part.len()))
            }

            /// The byte at `at`, `None` past the end. Out of line: the walk reads a byte at a dozen
            /// places and a key is canonized where it is declared, not per message, so one call each
            /// costs less than the walk over the parts written out at every place.
            #[inline(never)]
            fn byte(&self, at: usize) -> Option<u8> {
                let mut at = at;
                for part in self.0 {
                    match part.get(at) {
                        Some(byte) => return Some(*byte),
                        None => at = at.saturating_sub(part.len()),
                    }
                }
                None
            }

            /// Fill `dst` with the bytes of the text from `from`, as many as `dst` holds, and how many
            /// were written: fewer than `dst` holds when the text ends first, the rest of `dst` left as
            /// it was.
            fn copy_into(&self, from: usize, dst: &mut [MaybeUninit<u8>]) -> usize {
                let mut skip = from;
                let mut written = 0usize;
                for part in self.0 {
                    let Some(rest) = dst.get_mut(written..).filter(|rest| !rest.is_empty()) else {
                        break;
                    };
                    let Some(here) = part.get(skip..) else {
                        skip = skip.saturating_sub(part.len());
                        continue;
                    };
                    skip = 0;
                    written = written.saturating_add(write_bytes(rest, here));
                }
                written
            }
        }

        /// Whether a `$*` token starts at byte `i` of `text`.
        fn is_dollar_star_at(text: &Parts<'_, '_>, i: usize) -> bool {
            text.byte(i) == Some(b'$') && text.byte(i.saturating_add(1)) == Some(b'*')
        }

        /// Whether the bytes `start..end` of `text` are one or more `$*` tokens and nothing else: the
        /// chunk whose collapsed form is a lone `$*`.
        fn is_dollar_star_run_in(text: &Parts<'_, '_>, start: usize, end: usize) -> bool {
            let len = end.saturating_sub(start);
            len > 0 && len & 1 == 0 && (start..end).step_by(2).all(|i| is_dollar_star_at(text, i))
        }

        /// One piece of the canonical form: a span of the text, where it lies, or a spelling the walk
        /// writes itself. A span is given by its place and not borrowed, so a caller that writes the
        /// form over the text it reads ([`canonize_in_place`]) holds no borrow of the text between steps.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        enum Piece {
            /// The bytes `from..to` of the text.
            Text { from: usize, to: usize },
            /// A spelling of the canonical form that the text need not hold where it is written.
            Fixed(&'static str),
        }

        /// What the walk writes once the wild run held before it is written.
        #[derive(Debug, Clone, Copy)]
        enum AfterRun {
            /// The literal chunk `start..end` of the text.
            Chunk { start: usize, end: usize },
            /// A lone `$*` chunk that ends the run (the pico dialect), written `*`.
            Star,
            /// The end of the text.
            End,
        }

        /// Where the walk is between two pieces.
        #[derive(Debug, Clone, Copy)]
        enum Step {
            /// Read and judge the next chunk.
            Read,
            /// Write the wild run held, then what follows it.
            Run(AfterRun),
            /// Count the literal chunk `start..end` and write the `/` before it.
            Open { start: usize, end: usize },
            /// Write the literal chunk from `from` to `end`.
            Chunk { from: usize, end: usize },
            /// Every piece is written, or the text was refused.
            Done,
        }

        /// The canonical form of a text, a piece at a time ([`Self::next`]): every `/`-separated
        /// chunk is judged by [`analyze_chunk`] and written in its canonical form (a `$*` run written
        /// once, a lone `$*` as `*`), and a wild RUN of `*` / `**` chunks is held as two counts and
        /// written, when the run ends, as every `*` first and then at most one `**`. `chunk_bound`
        /// refuses an output of more than [`MAX_KEYEXPR_CHUNKS`] chunks, at the chunk that would pass it.
        ///
        /// Every writer of the form steps this one walk (the canonizer, the verdict, the canon check,
        /// the writer into a caller's buffer and the writer over the text itself), so no two of them
        /// can disagree on a text, and the outbound check reads the chunks it judges from the same
        /// walk. It holds places and counts and no borrow of the text, which it is handed at each step.
        ///
        /// The form never grows: each chunk written stands for a chunk read that is at least as long,
        /// and each `/` for a `/` read. So when a piece is handed out, everything written before it
        /// fits in the bytes the walk has read, and a span it hands out starts at or after the end of
        /// what is written. That is what lets [`canonize_in_place`] write the form over the text.
        ///
        /// # R311y564 — the run rule REPLACES an absorb rule that was wrong
        ///
        /// This walk used to drop any `*` that followed a `**`, and
        /// said so: "`*` after `**` is absorbed". That is a different
        /// LANGUAGE, not a different spelling. `a/**/b` matches `a/b`,
        /// while `a/**/*/b` requires at least one chunk between them — so
        /// absorbing the `*` widened every such keyexpr, silently, in both
        /// C ABIs and on the wire.
        ///
        /// The rule upstream actually applies is a REORDER: within a
        /// maximal run of `*` / `**` chunks, every `*` is emitted first and
        /// the `**`s collapse into one. The arity is preserved (`n` single
        /// wilds stay `n`) and the super-wild ends up last, which is the
        /// canonical form both references produce.
        ///
        /// MEASURED on both, not read off either implementation: the real
        /// `libzenohc.so` and the real `libzenohpico.so` were each handed
        /// `home/**/*/temp` and each answered `home/*/**/temp`, where wz
        /// answered `home/**/temp`. The two ABIs' pure-function oracles
        /// now drive that comparison on every run.
        pub(super) struct CanonWalk {
            dialect: KeyexprDialect,
            chunk_bound: bool,
            /// Where the chunk not yet read starts; `None` once the last chunk is read.
            next_chunk: Option<usize>,
            /// The chunks written so far.
            written: usize,
            /// The wild run held: how many `*` chunks it has, and whether it has a `**`.
            singles: usize,
            double: bool,
            step: Step,
            /// What a zenoh-pico canonizer would do with the chunks read so far.
            #[cfg(feature = "storage-profile")]
            pub(super) pico_abort: PicoAbortWatch,
        }

        impl CanonWalk {
            fn new(dialect: KeyexprDialect, chunk_bound: bool) -> Self {
                Self {
                    dialect,
                    chunk_bound,
                    next_chunk: Some(0),
                    written: 0,
                    singles: 0,
                    double: false,
                    step: Step::Read,
                    #[cfg(feature = "storage-profile")]
                    pico_abort: PicoAbortWatch::START,
                }
            }

            /// The next piece of the canonical form of `text`, or its refusal, and `None` once the
            /// form is all handed out or a refusal was. `text` is the same text at every step, but for
            /// the bytes before the start of the last span handed out, which the caller may have
            /// written the form over.
            fn next(&mut self, text: &Parts<'_, '_>) -> Option<Result<Piece, KeyexprCanonError>> {
                let stepped = self.step_on(text);
                if matches!(stepped, Some(Err(_))) {
                    self.step = Step::Done;
                }
                stepped
            }

            fn step_on(
                &mut self,
                text: &Parts<'_, '_>,
            ) -> Option<Result<Piece, KeyexprCanonError>> {
                let text_len = text.bytes_len();
                loop {
                    match self.step {
                        Step::Done => return None,
                        Step::Read => {
                            let Some(start) = self.next_chunk else {
                                // A keyexpr may END in a wild run, so the run is written at the end too.
                                self.step = Step::Run(AfterRun::End);
                                continue;
                            };
                            let mut end = start;
                            while text.byte(end).is_some_and(|byte| byte != b'/') {
                                end = end.saturating_add(1);
                            }
                            self.next_chunk = if end < text_len {
                                Some(end.saturating_add(1))
                            } else {
                                None
                            };
                            let shape = match analyze_span(text, start, end) {
                                Ok(shape) => shape,
                                Err(refused) => return Some(Err(refused)),
                            };
                            #[cfg(feature = "storage-profile")]
                            {
                                self.pico_abort =
                                    self.pico_abort.see(shape, end.saturating_sub(start));
                            }
                            // The ONE case the two dialects split on — see [`KeyexprDialect`]: pico ends
                            // the wild run at a `$*` chunk and writes `*` after whatever the run held;
                            // zenoh-c folds it into the run.
                            match shape {
                                ChunkShape::SingleStar => {
                                    self.singles = self.singles.saturating_add(1)
                                }
                                ChunkShape::LoneDollarStar
                                    if self.dialect == KeyexprDialect::ZenohC =>
                                {
                                    self.singles = self.singles.saturating_add(1);
                                }
                                ChunkShape::DoubleStar => self.double = true,
                                ChunkShape::LoneDollarStar => self.step = Step::Run(AfterRun::Star),
                                ChunkShape::Mixed => {
                                    self.step = Step::Run(AfterRun::Chunk { start, end })
                                }
                            }
                        }
                        Step::Run(after) => {
                            if self.singles > 0 {
                                self.singles = self.singles.saturating_sub(1);
                                return Some(self.fixed_chunk("*", "/*"));
                            }
                            if self.double {
                                self.double = false;
                                return Some(self.fixed_chunk("**", "/**"));
                            }
                            match after {
                                AfterRun::Chunk { start, end } => {
                                    self.step = Step::Open { start, end }
                                }
                                AfterRun::Star => {
                                    self.step = Step::Read;
                                    return Some(self.fixed_chunk("*", "/*"));
                                }
                                AfterRun::End => {
                                    self.step = Step::Done;
                                    return None;
                                }
                            }
                        }
                        Step::Open { start, end } => {
                            let first = self.written == 0;
                            if let Err(refused) = self.count_chunk() {
                                return Some(Err(refused));
                            }
                            self.step = Step::Chunk { from: start, end };
                            if !first {
                                return Some(Ok(Piece::Fixed("/")));
                            }
                        }
                        Step::Chunk { from, end } => {
                            // A run of `$*` is written up to its first token and the rest of the run is
                            // stepped over. A `$*` holds no `/`, so no run reaches past the chunk; every
                            // place below is inside the text, so the sums do not saturate.
                            let mut at = from;
                            while at < end {
                                if is_dollar_star_at(text, at) {
                                    let first_end = at.saturating_add(2);
                                    let mut run_end = first_end;
                                    while is_dollar_star_at(text, run_end) {
                                        run_end = run_end.saturating_add(2);
                                    }
                                    if run_end > first_end {
                                        self.step = Step::Chunk { from: run_end, end };
                                        return Some(Ok(Piece::Text {
                                            from,
                                            to: first_end,
                                        }));
                                    }
                                    at = run_end;
                                } else {
                                    at = at.saturating_add(1);
                                }
                            }
                            self.step = Step::Read;
                            return Some(Ok(Piece::Text { from, to: end }));
                        }
                    }
                }
            }

            /// Count one more chunk of the form, refused past the chunk bound where there is one.
            fn count_chunk(&mut self) -> Result<(), KeyexprCanonError> {
                if self.chunk_bound && self.written >= MAX_KEYEXPR_CHUNKS {
                    return Err(KeyexprCanonError::ExceedsCapacity);
                }
                // At most `MAX_KEYEXPR_CHUNKS` where it is bounded, and a count of chunks of a text.
                self.written = self.written.saturating_add(1);
                Ok(())
            }

            /// A chunk the walk spells itself: `bare` as the first chunk, `after_another` (with its
            /// `/`) after one.
            fn fixed_chunk(
                &mut self,
                bare: &'static str,
                after_another: &'static str,
            ) -> Result<Piece, KeyexprCanonError> {
                let first = self.written == 0;
                self.count_chunk()?;
                Ok(Piece::Fixed(if first { bare } else { after_another }))
            }
        }

        /// The canonical form of `input`, handed to `sink` a piece at a time as [`CanonWalk`] reads
        /// the text. Not generic over the sink: one copy of the walk serves every policy.
        fn walk_canonical(
            input: &str,
            dialect: KeyexprDialect,
            chunk_bound: bool,
            sink: &mut dyn FnMut(&str) -> Result<(), KeyexprCanonError>,
        ) -> Result<(), KeyexprCanonError> {
            let whole = input.as_bytes();
            let text = Parts(core::slice::from_ref(&whole));
            let mut walk = CanonWalk::new(dialect, chunk_bound);
            while let Some(piece) = walk.next(&text) {
                // A span starts and ends at a `/`, at a `$*` or at an end of the text, each an ASCII
                // byte, so it is cut at char boundaries.
                let piece = match piece? {
                    Piece::Text { from, to } => input.get(from..to).unwrap_or_default(),
                    Piece::Fixed(spelling) => spelling,
                };
                sink(piece)?;
            }
            Ok(())
        }

        /// Per-chunk validation + shape classification, of the chunk as the text holds it: a `$*`
        /// right after a `$*` is read as the one token the canonical form collapses the run to, so
        /// the verdict and the shape are those of the collapsed chunk.
        ///
        /// Mirrors zenoh-pico's per-chunk state machine in
        /// `__zp_canon_prefix` (`vendor/zenoh-pico/src/session/keyexpr.c`
        /// lines 113-218). The state values match zenoh-pico's `in_dollar`
        /// encoding (0 = normal, 1 = after `$`, 3 = after `$*`); the
        /// non-contiguous 2-skip keeps the cross-reference mechanical
        /// instead of having to mentally re-encode states.
        fn analyze_span(
            text: &Parts<'_, '_>,
            start: usize,
            end: usize,
        ) -> Result<ChunkShape, KeyexprCanonError> {
            let len = end.saturating_sub(start);
            if len == 0 {
                return Err(KeyexprCanonError::EmptyChunk);
            }
            let first = text.byte(start);
            if len == 1 && first == Some(b'*') {
                return Ok(ChunkShape::SingleStar);
            }
            if len == 2 && first == Some(b'*') && text.byte(start.saturating_add(1)) == Some(b'*') {
                return Ok(ChunkShape::DoubleStar);
            }
            if is_dollar_star_run_in(text, start, end) {
                return Ok(ChunkShape::LoneDollarStar);
            }
            let mut at = start;
            let mut state: u8 = 0;
            while at < end {
                let Some(byte) = text.byte(at) else {
                    break;
                };
                // The rest of a `$*` run, which the canonical form writes once.
                if state == 3 && at.saturating_add(1) < end && is_dollar_star_at(text, at) {
                    at = at.saturating_add(2);
                    continue;
                }
                match byte {
                    b'#' | b'?' => return Err(KeyexprCanonError::ContainsSharpOrQmark),
                    b'$' => {
                        if state != 0 {
                            return Err(KeyexprCanonError::DollarAfterDollarOrStar);
                        }
                        state = 1;
                    }
                    b'*' => {
                        if state != 1 {
                            return Err(KeyexprCanonError::StarsInChunk);
                        }
                        state = 3;
                    }
                    _ => {
                        if state == 1 {
                            return Err(KeyexprCanonError::ContainsUnboundDollar);
                        }
                        state = 0;
                    }
                }
                at = at.saturating_add(1);
            }
            if state == 1 {
                return Err(KeyexprCanonError::ContainsUnboundDollar);
            }
            Ok(ChunkShape::Mixed)
        }

        /// [`analyze_span`] of a whole chunk.
        pub(super) fn analyze_chunk(chunk: &[u8]) -> Result<ChunkShape, KeyexprCanonError> {
            analyze_span(&Parts(core::slice::from_ref(&chunk)), 0, chunk.len())
        }

        /// `canonize_keyexpr_as` as it stepped the walk.
        pub(super) fn canonize<P: Storage>(
            input: &str,
            dialect: KeyexprDialect,
        ) -> Result<String, KeyexprCanonError> {
            if exceeds_byte_bound::<P, { caps::MAX_KEYEXPR_BYTES }>(input) {
                return Err(KeyexprCanonError::ExceedsCapacity);
            }
            let mut out: BoundedString<{ caps::MAX_KEYEXPR_BYTES }, P> = BoundedString::default();
            walk_canonical(
                input,
                dialect,
                <P::Scratch as Storage>::ENFORCES_CAPACITY,
                &mut |piece: &str| {
                    out.push_str(piece)
                        .map_err(|_| KeyexprCanonError::ExceedsCapacity)
                },
            )?;
            Ok(out.as_str().to_owned())
        }

        /// `verdict_walk` as it stepped the walk.
        pub(super) fn verdict(
            input: &str,
            dialect: KeyexprDialect,
        ) -> Result<CanonWalk, KeyexprCanonError> {
            if exceeds_byte_bound::<Profile, { caps::MAX_KEYEXPR_BYTES }>(input) {
                return Err(KeyexprCanonError::ExceedsCapacity);
            }
            let whole = input.as_bytes();
            let text = Parts(core::slice::from_ref(&whole));
            let mut walk = CanonWalk::new(
                dialect,
                <<Profile as Storage>::Scratch as Storage>::ENFORCES_CAPACITY,
            );
            while let Some(piece) = walk.next(&text) {
                piece?;
            }
            Ok(walk)
        }

        /// `is_canon_walked` as it stepped the walk.
        pub(super) fn is_canon_walked(input: &str, dialect: KeyexprDialect) -> bool {
            if exceeds_byte_bound::<Profile, { caps::MAX_KEYEXPR_BYTES }>(input) {
                return false;
            }
            let mut rest = input;
            let walked = walk_canonical(
                input,
                dialect,
                <<Profile as Storage>::Scratch as Storage>::ENFORCES_CAPACITY,
                &mut |piece: &str| match rest.strip_prefix(piece) {
                    Some(after) => {
                        rest = after;
                        Ok(())
                    }
                    None => Err(KeyexprCanonError::ExceedsCapacity),
                },
            );
            walked.is_ok() && rest.is_empty()
        }

        /// `canonize_in_place` as it stepped the walk.
        pub(super) fn in_place(
            text: &mut [u8],
            dialect: KeyexprDialect,
        ) -> Result<usize, KeyexprCanonError> {
            let mut walk = CanonWalk::new(dialect, false);
            let mut len = 0usize;
            loop {
                let read: &[u8] = &*text;
                let Some(piece) = walk.next(&Parts(core::slice::from_ref(&read))) else {
                    break;
                };
                len = match piece? {
                    Piece::Text { from, to } => match (
                        len.checked_add(to.saturating_sub(from)),
                        text.get_mut(len..to),
                        from.checked_sub(len),
                    ) {
                        (Some(end), Some(span), Some(skip)) if skip <= span.len() => {
                            span.copy_within(skip.., 0);
                            end
                        }
                        _ => return Err(KeyexprCanonError::ExceedsCapacity),
                    },
                    Piece::Fixed(spelling) => {
                        let end = len
                            .checked_add(spelling.len())
                            .ok_or(KeyexprCanonError::ExceedsCapacity)?;
                        text.get_mut(len..end)
                            .ok_or(KeyexprCanonError::ExceedsCapacity)?
                            .copy_from_slice(spelling.as_bytes());
                        end
                    }
                };
            }
            Ok(len)
        }

        /// `canonize_parts_into` as it stepped the walk.
        pub(super) fn parts_into(
            parts: &[&[u8]],
            out: &mut [u8],
            dialect: KeyexprDialect,
        ) -> Result<usize, KeyexprCanonError> {
            let text = Parts(parts);
            let mut walk = CanonWalk::new(dialect, false);
            let mut len = 0usize;
            while let Some(piece) = walk.next(&text) {
                let piece = piece?;
                let count = match piece {
                    Piece::Text { from, to } => to.saturating_sub(from),
                    Piece::Fixed(spelling) => spelling.len(),
                };
                let end = len
                    .checked_add(count)
                    .ok_or(KeyexprCanonError::ExceedsCapacity)?;
                let dst = out
                    .get_mut(len..end)
                    .ok_or(KeyexprCanonError::ExceedsCapacity)?;
                // SAFETY: `MaybeUninit<u8>` has the layout of `u8`, and only initialized bytes
                // are written through the view.
                let dst = unsafe { &mut *(core::ptr::from_mut(dst) as *mut [MaybeUninit<u8>]) };
                let written = match piece {
                    Piece::Text { from, .. } => text.copy_into(from, dst),
                    Piece::Fixed(spelling) => write_bytes(dst, spelling.as_bytes()),
                };
                if written != count {
                    return Err(KeyexprCanonError::ExceedsCapacity);
                }
                len = end;
            }
            Ok(len)
        }
    }

    /// The canonizer as it was written before it read the text once: every `$*` run collapsed
    /// into a buffer of the policy, that buffer's chunks walked into a list of the working
    /// policy, and the list joined. Kept as the oracle the one walk is held to, refusals and
    /// their kinds included.
    #[cfg(feature = "alloc")]
    fn reference_canonize<P: Storage>(
        input: &str,
        dialect: KeyexprDialect,
    ) -> Result<BoundedString<{ caps::MAX_KEYEXPR_BYTES }, P>, KeyexprCanonError> {
        use crate::bounded::BoundedVec;

        fn flush<S: crate::bounded::SeqsGrow>(
            out: &mut BoundedVec<&str, MAX_KEYEXPR_CHUNKS, S>,
            singles: usize,
            has_double: bool,
        ) -> Result<(), KeyexprCanonError> {
            for _ in 0..singles {
                out.push("*")
                    .map_err(|_| KeyexprCanonError::ExceedsCapacity)?;
            }
            if has_double {
                out.push("**")
                    .map_err(|_| KeyexprCanonError::ExceedsCapacity)?;
            }
            Ok(())
        }

        const DSL: &str = "$*";
        let mut collapsed: BoundedString<{ caps::MAX_KEYEXPR_BYTES }, P> = BoundedString::default();
        let mut cursor = 0;
        while cursor < input.len() {
            let rest = &input[cursor..];
            if rest.starts_with(DSL) {
                collapsed
                    .push_str(DSL)
                    .map_err(|_| KeyexprCanonError::ExceedsCapacity)?;
                cursor += DSL.len();
                while input[cursor..].starts_with(DSL) {
                    cursor += DSL.len();
                }
            } else {
                let next_char = rest.chars().next().expect("non-empty remainder");
                collapsed
                    .push(next_char)
                    .map_err(|_| KeyexprCanonError::ExceedsCapacity)?;
                cursor += next_char.len_utf8();
            }
        }
        let mut chunks: BoundedVec<&str, MAX_KEYEXPR_CHUNKS, P::Scratch> = BoundedVec::default();
        let mut singles = 0usize;
        let mut has_double = false;
        for chunk in collapsed.as_str().split('/') {
            let shape = old::analyze_chunk(chunk.as_bytes())?;
            let folds_into_run = match shape {
                ChunkShape::SingleStar => true,
                ChunkShape::LoneDollarStar => dialect == KeyexprDialect::ZenohC,
                _ => false,
            };
            if folds_into_run {
                singles += 1;
                continue;
            }
            match shape {
                ChunkShape::DoubleStar => has_double = true,
                _ => {
                    flush(&mut chunks, singles, has_double)?;
                    singles = 0;
                    has_double = false;
                    let literal = if shape == ChunkShape::LoneDollarStar {
                        "*"
                    } else {
                        chunk
                    };
                    chunks
                        .push(literal)
                        .map_err(|_| KeyexprCanonError::ExceedsCapacity)?;
                }
            }
        }
        flush(&mut chunks, singles, has_double)?;
        let mut out = BoundedString::default();
        for (i, c) in chunks.iter().enumerate() {
            if i > 0 {
                out.push('/')
                    .map_err(|_| KeyexprCanonError::ExceedsCapacity)?;
            }
            out.push_str(c)
                .map_err(|_| KeyexprCanonError::ExceedsCapacity)?;
        }
        Ok(out)
    }

    /// The texts the walk is held to the reference on beyond the alphabet walk: literals, empty
    /// chunks, `?` and `#`, `$*` runs inside and across chunks, a text past the byte bound
    /// whose collapsed form fits and one whose collapsed form does not, a bad chunk ahead of a
    /// text past the byte bound, chunk counts at, past and far past the chunk bound, a bad chunk
    /// behind the chunk bound, and characters of more than one byte.
    #[cfg(feature = "alloc")]
    fn canon_corpus() -> Vec<String> {
        let mut texts: Vec<String> = [
            "demo/doc",
            "a",
            "home/temp",
            "a/b/c/d/e/f",
            "",
            "/",
            "a/",
            "/a",
            "a//b",
            "a?b",
            "a#b",
            "a/b?/c",
            "home/*/temp",
            "home/**/temp",
            "home/**/*/temp",
            "a/$*/b",
            "a$*$*b",
            "a$b",
            "$",
            "a/**/**",
            "$*$*",
            "$*$*/$*",
            "$*$",
            "$*$*$",
            "a$*$*$*b/**/**/*",
            "**/$*$*/a",
            "x$*$*/y$*$*z/**",
            "\u{e9}/$*$*\u{e9}",
            "a\u{e9}$*$*b/\u{e9}$",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        texts.push("x".repeat(caps::MAX_KEYEXPR_BYTES));
        texts.push("x".repeat(caps::MAX_KEYEXPR_BYTES + 1));
        texts.push("$*".repeat(caps::MAX_KEYEXPR_BYTES));
        texts.push(format!("a{}", "$*".repeat(caps::MAX_KEYEXPR_BYTES)));
        texts.push("ab$*$*".repeat(caps::MAX_KEYEXPR_BYTES / 2));
        texts.push(format!("a?/{}", "x".repeat(caps::MAX_KEYEXPR_BYTES)));
        for chunks in [
            MAX_KEYEXPR_CHUNKS - 1,
            MAX_KEYEXPR_CHUNKS,
            MAX_KEYEXPR_CHUNKS + 1,
        ] {
            texts.push(vec!["a"; chunks].join("/"));
            texts.push(vec!["*"; chunks].join("/"));
            texts.push(vec!["$*$*"; chunks].join("/"));
        }
        // A bad chunk behind the chunk bound: the bound is reached first on a policy that
        // enforces it, the bad chunk first where it does not.
        let mut behind = vec!["a"; MAX_KEYEXPR_CHUNKS + 1];
        behind.push("");
        texts.push(behind.join("/"));
        let mut behind_q = vec!["a"; MAX_KEYEXPR_CHUNKS + 1];
        behind_q.push("b?");
        texts.push(behind_q.join("/"));
        texts
    }

    /// Every text of up to six bytes over the alphabet that reaches every arm of the walk
    /// (`a`, `*`, `$`, `/`, `#`, `?`), handed to `each` in turn.
    #[cfg(feature = "alloc")]
    fn walk_alphabet(mut each: impl FnMut(&str)) {
        const ALPHABET: [u8; 6] = *b"a*$/#?";
        let mut buf = [0u8; 6];
        for len in 0..=buf.len() {
            let mut counter = [0usize; 6];
            loop {
                for (slot, digit) in buf[..len].iter_mut().zip(counter) {
                    *slot = ALPHABET[digit];
                }
                each(core::str::from_utf8(&buf[..len]).expect("ASCII"));
                let mut at = 0;
                while at < len {
                    counter[at] += 1;
                    if counter[at] < ALPHABET.len() {
                        break;
                    }
                    counter[at] = 0;
                    at += 1;
                }
                if at == len {
                    break;
                }
            }
        }
    }

    /// The one walk's answer is the reference's on `text`, in both dialects, on the policy `P`.
    #[cfg(feature = "alloc")]
    fn walk_agrees_with_the_reference_on<P: Storage>(text: &str) {
        for dialect in [KeyexprDialect::Pico, KeyexprDialect::ZenohC] {
            let walked = canonize_keyexpr_as::<P>(text, dialect).map(|o| o.as_str().to_owned());
            let reference = reference_canonize::<P>(text, dialect).map(|o| o.as_str().to_owned());
            assert_eq!(
                format!("{walked:?}"),
                format!("{reference:?}"),
                "{text:?}: {} bytes, {} chunks, {dialect:?}",
                text.len(),
                text.split('/').count()
            );
        }
    }

    #[cfg(feature = "alloc")]
    fn walk_agrees_with_the_reference<P: Storage>() {
        for text in canon_corpus() {
            walk_agrees_with_the_reference_on::<P>(&text);
        }
        walk_alphabet(walk_agrees_with_the_reference_on::<P>);
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn the_walk_agrees_with_the_reference_on_a_heap_policy() {
        walk_agrees_with_the_reference::<crate::bounded::Heap>();
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn the_walk_agrees_with_the_reference_on_a_static_policy() {
        walk_agrees_with_the_reference::<crate::bounded::Static>();
    }

    /// The policy a session lends its tables from at open: the walk keeps no buffer of its own,
    /// so a wild key canonizes as it does on the static policy.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_walk_agrees_with_the_reference_on_a_lent_policy() {
        walk_agrees_with_the_reference::<crate::bounded::Lent>();
    }

    /// The writer into a buffer as long as the text and the writer over the text give what the
    /// canonizer of a policy with no bound gives, form and refusal, on every text the walk is held
    /// to: so the form never needs more room than the text it is written from.
    #[cfg(feature = "alloc")]
    fn writers_agree_on(text: &str) {
        for dialect in [KeyexprDialect::Pico, KeyexprDialect::ZenohC] {
            let formed = canonize_keyexpr_as::<crate::bounded::Heap>(text, dialect)
                .map(|form| form.as_str().as_bytes().to_vec());
            let mut out = vec![0u8; text.len()];
            let into = canonize_into(text, &mut out, dialect).map(|len| out[..len].to_vec());
            let mut over = text.as_bytes().to_vec();
            let in_place = canonize_in_place(&mut over, dialect).map(|len| over[..len].to_vec());
            assert_eq!(into, formed, "{text:?} {dialect:?}");
            assert_eq!(in_place, formed, "{text:?} {dialect:?}");
        }
    }

    /// The writer of a key in pieces gives what the writer into a buffer gives the whole key, on
    /// `text` cut into two and three pieces at the given places, in both dialects.
    #[cfg(feature = "alloc")]
    fn pieces_agree_on(text: &str, cuts: &[usize]) {
        let bytes = text.as_bytes();
        for dialect in [KeyexprDialect::Pico, KeyexprDialect::ZenohC] {
            let mut whole = vec![0u8; bytes.len()];
            let expected =
                canonize_into(text, &mut whole, dialect).map(|len| whole[..len].to_vec());
            for &first in cuts {
                for &second in cuts.iter().filter(|&&second| second >= first) {
                    let parts = [&bytes[..first], &bytes[first..second], &bytes[second..]];
                    let mut out = vec![0u8; bytes.len()];
                    let got = canonize_parts_into(&parts, &mut out, dialect)
                        .map(|len| out[..len].to_vec());
                    assert_eq!(
                        got, expected,
                        "{text:?} cut at {first}, {second} {dialect:?}"
                    );
                }
            }
        }
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn a_key_in_pieces_agrees_with_the_whole_key_on_every_text() {
        walk_alphabet(|text| {
            let cuts: Vec<usize> = (0..=text.len()).collect();
            pieces_agree_on(text, &cuts);
        });
        for text in canon_corpus() {
            let len = text.len();
            let cuts = [0, 1.min(len), len / 2, len.saturating_sub(1), len];
            pieces_agree_on(&text, &cuts);
        }
    }

    /// A fixed-seed generator (xorshift64) of texts over the pieces that reach every arm of the
    /// pass and of the walk it replaced: literals, a character of two bytes, `@`, `*`, `**`,
    /// `$`, `$*` and `/`, with `#` and `?` now and then. A red names a text that is the same
    /// on every run.
    #[cfg(feature = "alloc")]
    struct Texts(u64);

    #[cfg(feature = "alloc")]
    impl Texts {
        const PIECES: [&'static str; 13] = [
            "a", "b", "ab", "\u{e9}", "@", "*", "*", "**", "$", "$*", "$*", "/", "/",
        ];

        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }

        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }

        /// Up to sixteen pieces; one text in sixty-four is three to five such texts joined by
        /// `/`, past the chunk bound now and then.
        fn text(&mut self) -> String {
            let mut text = String::new();
            let joined = if self.below(64) == 0 {
                3 + self.below(3)
            } else {
                1
            };
            for at in 0..joined {
                if at > 0 {
                    text.push('/');
                }
                for _ in 0..self.below(17) {
                    let piece = match self.below(100) {
                        0 => "#",
                        1 => "?",
                        _ => Self::PIECES[self.below(Self::PIECES.len())],
                    };
                    text.push_str(piece);
                }
            }
            text
        }
    }

    /// The pass writes what the walk wrote on `text`, form and refusal and the refusal's kind,
    /// through every writer, in both dialects: the canonizer on a policy with no bound and on one
    /// with both bounds, the canon check, the verdict (and the pico abort it reads), the writer
    /// into rooms of the text's length, half of it and three bytes, the writer of the text cut
    /// into three parts at `cuts`, and the writer over the text.
    #[cfg(feature = "alloc")]
    fn pass_agrees_with_the_walk_on(text: &str, cuts: (usize, usize)) {
        let bytes = text.as_bytes();
        for dialect in [KeyexprDialect::Pico, KeyexprDialect::ZenohC] {
            let label = format!("{text:?} {dialect:?}");
            assert_eq!(
                canonize_keyexpr_as::<crate::bounded::Heap>(text, dialect)
                    .map(|form| form.as_str().to_owned()),
                old::canonize::<crate::bounded::Heap>(text, dialect),
                "the canonizer, no bound, {label}"
            );
            assert_eq!(
                canonize_keyexpr_as::<crate::bounded::Static>(text, dialect)
                    .map(|form| form.as_str().to_owned()),
                old::canonize::<crate::bounded::Static>(text, dialect),
                "the canonizer, both bounds, {label}"
            );
            assert_eq!(
                is_canon_walked(text, dialect),
                old::is_canon_walked(text, dialect),
                "the canon check, {label}"
            );
            assert_eq!(
                verdict_walk(text, dialect).map(|_| ()),
                old::verdict(text, dialect).map(|_| ()),
                "the verdict, {label}"
            );
            #[cfg(feature = "storage-profile")]
            assert_eq!(
                verdict_walk(text, dialect).map(|pass| pass.pico_abort),
                old::verdict(text, dialect).map(|walk| walk.pico_abort),
                "the pico abort, {label}"
            );
            for room in [bytes.len(), bytes.len() / 2, 3] {
                let mut new_room = vec![0u8; room];
                let mut old_room = vec![0u8; room];
                assert_eq!(
                    canonize_into(text, &mut new_room, dialect).map(|len| new_room[..len].to_vec()),
                    old::parts_into(&[bytes], &mut old_room, dialect)
                        .map(|len| old_room[..len].to_vec()),
                    "the writer into {room} bytes, {label}"
                );
            }
            let (first, second) = (cuts.0.min(cuts.1), cuts.0.max(cuts.1));
            let parts = [&bytes[..first], &bytes[first..second], &bytes[second..]];
            let mut new_room = vec![0u8; bytes.len()];
            let mut old_room = vec![0u8; bytes.len()];
            assert_eq!(
                canonize_parts_into(&parts, &mut new_room, dialect)
                    .map(|len| new_room[..len].to_vec()),
                old::parts_into(&parts, &mut old_room, dialect).map(|len| old_room[..len].to_vec()),
                "the writer of parts cut at {first} and {second}, {label}"
            );
            let mut new_over = bytes.to_vec();
            let mut old_over = bytes.to_vec();
            assert_eq!(
                canonize_in_place(&mut new_over, dialect).map(|len| new_over[..len].to_vec()),
                old::in_place(&mut old_over, dialect).map(|len| old_over[..len].to_vec()),
                "the writer over the text, {label}"
            );
        }
    }

    /// The pass writes what the walk it replaced wrote on 40,000 generated texts, the corpus and
    /// every text of the alphabet walk.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_pass_writes_what_the_walk_wrote() {
        let mut texts = Texts(0x2545_f491_4f6c_dd1d);
        for _ in 0..40_000 {
            let text = texts.text();
            let cuts = (texts.below(text.len() + 1), texts.below(text.len() + 1));
            pass_agrees_with_the_walk_on(&text, cuts);
        }
        for text in canon_corpus() {
            pass_agrees_with_the_walk_on(&text, (text.len() / 3, text.len() / 2));
        }
        walk_alphabet(|text| pass_agrees_with_the_walk_on(text, (1.min(text.len()), text.len())));
    }

    /// How many bytes of a text the canonical form's reader handed out while `write` ran.
    #[cfg(feature = "alloc")]
    fn bytes_read_by(write: impl FnOnce()) -> usize {
        pass::BYTES_READ.with(|read| read.set(0));
        write();
        pass::BYTES_READ.with(core::cell::Cell::get)
    }

    /// Every writer of the form reads each byte of the text once: the reading that judges a chunk
    /// is the reading that writes it, so a text is read in one pass whichever writer asks. The
    /// texts hold a wildcard, so the canon check and the verdict read them through the pass and
    /// not through the literal scan ahead of it.
    #[cfg(feature = "alloc")]
    #[test]
    fn every_writer_reads_each_byte_of_the_text_once() {
        let canonical = ["a/*/**/b", "*/**", "x$*y/z", "@a/*", "a/*/b/$*c"];
        let rewritten = [
            "home/$*/temp",
            "a/**/*/b",
            "x$*$*y/**/**",
            "$*$*/a/*",
            "*/**/c/$*",
        ];
        for text in canonical.iter().chain(&rewritten) {
            let len = text.len();
            let bytes = text.as_bytes();
            let parts = [
                &bytes[..len / 3],
                &bytes[len / 3..len / 2],
                &bytes[len / 2..],
            ];
            for dialect in [KeyexprDialect::Pico, KeyexprDialect::ZenohC] {
                let label = format!("{text:?} {dialect:?}");
                let read = bytes_read_by(|| {
                    let _ = canonize_keyexpr_in(text, dialect);
                });
                assert_eq!(read, len, "the canonizer, {label}");
                let mut room = vec![0u8; len];
                let read = bytes_read_by(|| {
                    let _ = canonize_into(text, &mut room, dialect);
                });
                assert_eq!(read, len, "the writer into a buffer, {label}");
                let read = bytes_read_by(|| {
                    let _ = canonize_parts_into(&parts, &mut room, dialect);
                });
                assert_eq!(read, len, "the writer of a key in parts, {label}");
                let mut over = bytes.to_vec();
                let read = bytes_read_by(|| {
                    let _ = canonize_in_place(&mut over, dialect);
                });
                assert_eq!(read, len, "the writer over the text, {label}");
                let read = bytes_read_by(|| {
                    let _ = canon_verdict(text, dialect);
                });
                assert_eq!(read, len, "the verdict, {label}");
            }
        }
        for text in canonical {
            for dialect in [KeyexprDialect::Pico, KeyexprDialect::ZenohC] {
                let mut canon = false;
                let read = bytes_read_by(|| canon = is_canon(text, dialect));
                assert!(canon, "{text:?} {dialect:?} is canonical");
                assert_eq!(read, text.len(), "the canon check, {text:?} {dialect:?}");
            }
        }
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn the_writers_agree_with_the_canonizer_on_every_text() {
        for text in canon_corpus() {
            writers_agree_on(&text);
        }
        walk_alphabet(writers_agree_on);
    }

    /// The verdict is the canonizer's, refusal kind included, on every text the walk is held to,
    /// in both dialects: the outbound check that asks it refuses exactly what a canonize refuses.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_verdict_is_the_canonizers_without_the_output() {
        let agree = |text: &str| {
            for dialect in [KeyexprDialect::Pico, KeyexprDialect::ZenohC] {
                assert_eq!(
                    canon_verdict(text, dialect),
                    canonize_keyexpr_in(text, dialect).map(|_| ()),
                    "{text:?}, {dialect:?}"
                );
            }
        };
        for text in canon_corpus() {
            agree(&text);
        }
        walk_alphabet(agree);
    }

    /// A text is judged its own canonical form exactly when the canonizer writes it back as it is,
    /// in both dialects, a refused text being no canonical form. Turned red by a comparison that
    /// reads a prefix of the canonical form as the whole of it, or the other way round.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_text_is_canonical_exactly_when_the_canonizer_writes_it_back() {
        let agree = |text: &str| {
            for dialect in [KeyexprDialect::Pico, KeyexprDialect::ZenohC] {
                assert_eq!(
                    is_canon(text, dialect),
                    canonize_keyexpr_in(text, dialect).is_ok_and(|canon| canon.as_str() == text),
                    "{text:?}, {dialect:?}"
                );
            }
        };
        for text in canon_corpus() {
            agree(&text);
        }
        walk_alphabet(agree);
        for (text, canon) in [
            ("a/b", true),
            ("a/**/*", false),
            ("a/*/**", true),
            ("a//b", false),
        ] {
            assert_eq!(is_canon(text, KeyexprDialect::Pico), canon, "{text}");
        }
    }

    /// The one pass takes a text of literal chunks and nothing else: an empty text, an empty
    /// chunk at either end or between two, and a chunk with a `*`, a `$`, a `#` or a `?` are
    /// left to the walk. Turned red by a pass that reads `/` after `/` as a chunk, or any of
    /// those four bytes as a literal one.
    #[test]
    fn the_one_pass_takes_literal_chunks_only() {
        for text in ["thr", "a/b/c", "home/temp", "\u{e9}/x"] {
            assert!(is_plain_canon(text), "{text:?}");
        }
        for text in [
            "", "/", "a/", "/a", "a//b", "a/*", "**", "a/$*", "a$b", "a#b", "a?b",
        ] {
            assert!(!is_plain_canon(text), "{text:?}");
        }
    }

    /// A canon key is made of exactly the texts the canon check takes, its text as it was given.
    /// Turned red by a judgement that takes a text the check refuses (`a//b`, `a/**/*`).
    #[test]
    fn a_canon_key_is_made_of_a_text_the_check_takes() {
        for text in ["thr", "a/b", "a/*/**"] {
            let key = CanonKey::judge(text, KeyexprDialect::Pico).expect("canon");
            assert_eq!(key.as_str(), text);
        }
        for text in ["", "a//b", "a/**/*", "a/", "a#b"] {
            assert_eq!(
                CanonKey::judge(text, KeyexprDialect::Pico),
                None,
                "{text:?}"
            );
        }
        // SAFETY: `a/b` is the text of the key judged above.
        let again = unsafe { CanonKey::judged_before("a/b") };
        assert_eq!(Some(again), CanonKey::judge("a/b", KeyexprDialect::Pico));
    }

    /// Every text judged canon intersects itself, in both dialects, which is what lets a reply
    /// keyed with its query's own canon key be covered with nothing split
    /// (`crate::reply_acceptance::canon_reply_intersects`). Turned red by a canon check that takes
    /// a text the matchers refuse (an empty chunk, or more chunks than the fixed backing holds).
    #[cfg(feature = "alloc")]
    #[test]
    fn a_canon_key_intersects_itself() {
        let mut canon = 0usize;
        let mut agree = |text: &str| {
            for dialect in [KeyexprDialect::Pico, KeyexprDialect::ZenohC] {
                if let Some(key) = CanonKey::judge(text, dialect) {
                    canon = canon.saturating_add(1);
                    assert!(
                        crate::keyexpr_match::keyexpr_intersects(key.as_str(), key.as_str()),
                        "{text:?} {dialect:?}"
                    );
                }
            }
        };
        for text in canon_corpus() {
            agree(&text);
        }
        walk_alphabet(&mut agree);
        assert!(canon > 0);
    }

    /// Each judgement of a text answers as the walk answers it, in both dialects: the canon check,
    /// the verdict and the outbound check. A text the one pass takes the walk finds canonical and
    /// keeps as it is; any other is the walk's to judge. Turned red by a pass that takes an empty
    /// chunk (`a//b`), a `*` or a `$` as a literal byte, or that drops the chunk bound (the corpus
    /// holds texts at and past it).
    #[cfg(feature = "alloc")]
    #[test]
    fn a_plain_text_is_judged_by_one_pass_as_the_walk_judges_it() {
        let mut plain = 0usize;
        let mut other = 0usize;
        let mut agree = |text: &str| {
            let taken = is_plain_canon(text);
            for dialect in [KeyexprDialect::Pico, KeyexprDialect::ZenohC] {
                if taken {
                    assert!(is_canon_walked(text, dialect), "{text:?} {dialect:?}");
                }
                assert_eq!(
                    is_canon(text, dialect),
                    is_canon_walked(text, dialect),
                    "{text:?} {dialect:?}"
                );
                assert_eq!(
                    canon_verdict(text, dialect),
                    verdict_walk(text, dialect).map(|_| ()),
                    "{text:?} {dialect:?}"
                );
            }
            #[cfg(feature = "storage-profile")]
            assert_eq!(
                check_outbound_keyexpr_pico_safe(text),
                outbound_walked(text),
                "{text:?}"
            );
            #[cfg(feature = "storage-profile")]
            assert_eq!(
                is_outbound_pico_safe(text),
                outbound_walked(text).is_ok(),
                "{text:?}"
            );
            if taken {
                plain = plain.saturating_add(1);
            } else {
                other = other.saturating_add(1);
            }
        };
        for text in canon_corpus() {
            agree(&text);
        }
        walk_alphabet(&mut agree);
        // Both answers are met, so a pass that took every text or none would fail.
        assert!(
            plain > 0 && other > 0,
            "{plain} taken, {other} left to the walk"
        );
    }

    /// A wild key, which only the passes canonize, is taken whole into a key of the lent policy.
    #[test]
    fn a_wild_key_canonizes_into_a_key_of_the_lent_policy() {
        for (text, canon) in [("demo/**", "demo/**"), ("a/**/*", "a/*/**")] {
            let key = canonize_keyexpr_as::<crate::bounded::Lent>(text, KeyexprDialect::Pico)
                .expect("a wild key fits a row");
            assert_eq!(key.as_str(), canon, "{text}");
        }
    }

    // ── Identity (already-canonical input passes through) ──

    #[test]
    fn canon_identity_on_pure_literal() {
        assert_eq!(canonize_keyexpr("home/temp").unwrap(), "home/temp");
        assert_eq!(
            canonize_keyexpr("sensors/room1/temp").unwrap(),
            "sensors/room1/temp"
        );
    }

    #[test]
    fn canon_identity_on_canonical_wildcards() {
        assert_eq!(canonize_keyexpr("home/*/temp").unwrap(), "home/*/temp");
        assert_eq!(canonize_keyexpr("home/**").unwrap(), "home/**");
        assert_eq!(canonize_keyexpr("**/temp").unwrap(), "**/temp");
        assert_eq!(canonize_keyexpr("home/**/temp").unwrap(), "home/**/temp");
        assert_eq!(canonize_keyexpr("home/$*foo$*").unwrap(), "home/$*foo$*");
    }

    // ── Singleify ($*$* run collapse) ──

    #[test]
    fn canon_singleify_collapses_dsl_runs() {
        assert_eq!(canonize_keyexpr("home/$*$*$*foo").unwrap(), "home/$*foo");
        assert_eq!(
            canonize_keyexpr("home/foo$*$*bar").unwrap(),
            "home/foo$*bar"
        );
        assert_eq!(canonize_keyexpr("home/$*$*").unwrap(), "home/*");
    }

    // ── Lone $* chunk → * chunk ──

    #[test]
    fn canon_lone_dollar_star_chunk_becomes_single_star() {
        assert_eq!(canonize_keyexpr("home/$*/temp").unwrap(), "home/*/temp");
        assert_eq!(canonize_keyexpr("$*").unwrap(), "*");
        assert_eq!(canonize_keyexpr("$*/temp").unwrap(), "*/temp");
    }

    // ── Wild-run reorder (R311y564) ──

    /// A `*` inside a wild run is REORDERED before the `**`, never
    /// dropped. Every expectation here was read off the real
    /// `libzenohpico.so` by a C probe, not derived from this
    /// implementation — the rule this replaced was self-consistent
    /// and wrong, so a hand-written expectation is what let it live.
    #[test]
    fn canon_reorders_a_single_star_ahead_of_a_double_star() {
        assert_eq!(
            canonize_keyexpr("home/**/*/temp").unwrap(),
            "home/*/**/temp"
        );
        assert_eq!(canonize_keyexpr("**/*").unwrap(), "*/**");
        assert_eq!(canonize_keyexpr("a/**/*/*/b").unwrap(), "a/*/*/**/b");
    }

    /// The ONE case the two references split on: pico ENDS the wild
    /// run at a `$*` chunk, so the `**` stays in front.
    #[test]
    fn the_pico_dialect_does_not_fold_a_dollar_star_into_the_run() {
        assert_eq!(canonize_keyexpr("**/$*/temp").unwrap(), "**/*/temp");
        assert_eq!(canonize_keyexpr("**/$*$*/temp").unwrap(), "**/*/temp");
    }

    /// …and zenoh-c folds it, so the `*` comes out in front.
    #[test]
    fn the_zenoh_c_dialect_folds_a_dollar_star_into_the_run() {
        assert_eq!(
            canonize_keyexpr_in("**/$*/temp", KeyexprDialect::ZenohC).unwrap(),
            "*/**/temp"
        );
        // Everything the two agree on stays agreed.
        assert_eq!(
            canonize_keyexpr_in("home/**/*/temp", KeyexprDialect::ZenohC).unwrap(),
            "home/*/**/temp"
        );
    }

    #[test]
    fn canon_collapses_a_double_star_run_into_one() {
        assert_eq!(canonize_keyexpr("home/**/**/temp").unwrap(), "home/**/temp");
        assert_eq!(canonize_keyexpr("**/**").unwrap(), "**");
        assert_eq!(canonize_keyexpr("**/**/**").unwrap(), "**");
    }

    // ── Mixed canon (singleify + chunk rules combined) ──

    #[test]
    fn canon_combines_singleify_and_chunk_rules() {
        assert_eq!(
            canonize_keyexpr("home/$*$*/$*/temp").unwrap(),
            "home/*/*/temp"
        );
    }

    // ── Error: structural grammar violations ──

    #[test]
    fn canon_rejects_empty_chunk() {
        assert_eq!(
            canonize_keyexpr("home//temp"),
            Err(KeyexprCanonError::EmptyChunk)
        );
        assert_eq!(
            canonize_keyexpr("/home"),
            Err(KeyexprCanonError::EmptyChunk)
        );
        assert_eq!(
            canonize_keyexpr("home/"),
            Err(KeyexprCanonError::EmptyChunk)
        );
        assert_eq!(canonize_keyexpr(""), Err(KeyexprCanonError::EmptyChunk));
    }

    #[test]
    fn canon_rejects_sharp_or_qmark() {
        assert_eq!(
            canonize_keyexpr("home/foo#bar"),
            Err(KeyexprCanonError::ContainsSharpOrQmark)
        );
        assert_eq!(
            canonize_keyexpr("home/foo?bar"),
            Err(KeyexprCanonError::ContainsSharpOrQmark)
        );
    }

    #[test]
    fn canon_rejects_unbound_dollar() {
        assert_eq!(
            canonize_keyexpr("home/foo$"),
            Err(KeyexprCanonError::ContainsUnboundDollar)
        );
        assert_eq!(
            canonize_keyexpr("home/foo$bar"),
            Err(KeyexprCanonError::ContainsUnboundDollar)
        );
    }

    #[test]
    fn canon_rejects_bare_star_mid_chunk() {
        // `foo*bar` is invalid — `*` must be standalone or paired
        // with `$`.
        assert_eq!(
            canonize_keyexpr("home/foo*bar"),
            Err(KeyexprCanonError::StarsInChunk)
        );
        // `***` is invalid — the third star is unpaired.
        assert_eq!(
            canonize_keyexpr("home/***"),
            Err(KeyexprCanonError::StarsInChunk)
        );
    }

    #[test]
    fn canon_rejects_dollar_after_dollar_or_star() {
        // `$$` is two consecutive dollars; the second is unbound.
        assert_eq!(
            canonize_keyexpr("home/$$"),
            Err(KeyexprCanonError::DollarAfterDollarOrStar)
        );
        // `$*$` — after the completed `$*` (state=3) a new `$`
        // arrives while still in non-zero state.
        assert_eq!(
            canonize_keyexpr("home/foo$*$"),
            Err(KeyexprCanonError::DollarAfterDollarOrStar)
        );
    }

    // ── the shape the pass reads a chunk as (internal) ──

    #[test]
    fn the_pass_reads_the_canonical_chunk_shapes() {
        assert_eq!(chunk_shape(b"*").unwrap(), ChunkShape::SingleStar);
        assert_eq!(chunk_shape(b"**").unwrap(), ChunkShape::DoubleStar);
        assert_eq!(chunk_shape(b"$*").unwrap(), ChunkShape::LoneDollarStar);
        assert_eq!(chunk_shape(b"foo").unwrap(), ChunkShape::Mixed);
        assert_eq!(chunk_shape(b"pre$*suf").unwrap(), ChunkShape::Mixed);
        assert_eq!(chunk_shape(b""), Err(KeyexprCanonError::EmptyChunk));
        assert_eq!(chunk_shape(b"*a"), Err(KeyexprCanonError::StarsInChunk));
        assert_eq!(chunk_shape(b"**#"), Err(KeyexprCanonError::StarsInChunk));
        assert_eq!(
            chunk_shape(b"a#"),
            Err(KeyexprCanonError::ContainsSharpOrQmark)
        );
    }

    /// A chunk is judged as the canonical form will hold it: a `$*` run is one token, so a
    /// chunk of nothing but `$*` tokens is a lone `$*`, a run followed by a literal is mixed,
    /// and a `$` after a run is unbound to the same rule as after one token.
    #[test]
    fn the_pass_reads_a_dollar_star_run_as_one_token() {
        assert_eq!(chunk_shape(b"$*$*").unwrap(), ChunkShape::LoneDollarStar);
        assert_eq!(chunk_shape(b"$*$*$*").unwrap(), ChunkShape::LoneDollarStar);
        assert_eq!(chunk_shape(b"$*$*a").unwrap(), ChunkShape::Mixed);
        assert_eq!(chunk_shape(b"a$*$*b").unwrap(), ChunkShape::Mixed);
        assert_eq!(
            chunk_shape(b"$*$*$"),
            Err(KeyexprCanonError::DollarAfterDollarOrStar)
        );
        assert_eq!(
            chunk_shape(b"$*$"),
            Err(KeyexprCanonError::DollarAfterDollarOrStar)
        );
        assert_eq!(
            chunk_shape(b"$$*"),
            Err(KeyexprCanonError::DollarAfterDollarOrStar)
        );
        assert_eq!(
            chunk_shape(b"a$"),
            Err(KeyexprCanonError::ContainsUnboundDollar)
        );
    }

    /// The zenoh-c form canonizes to itself, a collapsed `$*` run included: its walk folds a
    /// lone `$*` into the wild run, so the run it writes is already in order.
    #[test]
    fn the_zenoh_c_form_is_idempotent() {
        for text in [
            "home/foo$*bar",
            "a$*$*$*b/**/*/$*$*",
            "**/*/a",
            "$*$*/x",
            "**/$*/temp",
        ] {
            let once = canonize_keyexpr_in(text, KeyexprDialect::ZenohC).unwrap();
            let twice = canonize_keyexpr_in(once.as_str(), KeyexprDialect::ZenohC).unwrap();
            assert_eq!(twice.as_str(), once.as_str(), "{text}");
        }
        assert_eq!(
            canonize_keyexpr_in("a$*$*$*b/**/*/$*$*", KeyexprDialect::ZenohC).unwrap(),
            "a$*b/*/*/**"
        );
    }

    /// The pico form is not always its own canonical form, and wz writes it as pico does: a lone
    /// `$*` ends the wild run and is written `*` after it, so a `**` that preceded it stays in
    /// front of a `*`, which a second pass reorders. The one-pass walk and the two-pass
    /// reference write the same first form (`the_pico_dialect_does_not_fold_a_dollar_star_into_the_run`
    /// is the shape pico was measured on); a form with no lone `$*` after a run is idempotent.
    #[test]
    fn the_pico_form_after_a_lone_dollar_star_is_reordered_by_a_second_pass() {
        let once = canonize_keyexpr("a$*$*$*b/**/*/$*$*").unwrap();
        assert_eq!(once.as_str(), "a$*b/*/**/*");
        assert_eq!(canonize_keyexpr(once.as_str()).unwrap(), "a$*b/*/*/**");
        for text in ["home/foo$*bar", "**/*/a", "$*$*/x", "a/**/*/*/b"] {
            let once = canonize_keyexpr(text).unwrap();
            let twice = canonize_keyexpr(once.as_str()).unwrap();
            assert_eq!(twice.as_str(), once.as_str(), "{text}");
        }
    }

    // ── R300 — check_outbound_keyexpr_pico_safe ────────────────

    #[cfg(feature = "alloc")]
    #[test]
    fn outbound_safe_for_canonical_literal_keyexpr() {
        assert!(check_outbound_keyexpr_pico_safe("home/temp").is_ok());
        assert!(check_outbound_keyexpr_pico_safe("a/b/c").is_ok());
        assert!(check_outbound_keyexpr_pico_safe("liveliness/devA").is_ok());
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn outbound_safe_for_canonical_wildcard_keyexpr() {
        assert!(check_outbound_keyexpr_pico_safe("home/*/temp").is_ok());
        assert!(check_outbound_keyexpr_pico_safe("**/temp").is_ok());
        assert!(check_outbound_keyexpr_pico_safe("home/**").is_ok());
        assert!(check_outbound_keyexpr_pico_safe("home/**/temp").is_ok());
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn outbound_safe_for_bug_one_family_immediate_star_after_double_star() {
        // R299 bug #1 patterns — pico canon produces wrong output
        // (`*/**` etc.) but does NOT SIGABRT. R300 NARROW scope
        // allows these; wire-interop drift is the R299 carry #3
        // architectural decision.
        assert!(check_outbound_keyexpr_pico_safe("**/*").is_ok());
        assert!(check_outbound_keyexpr_pico_safe("home/**/*/temp").is_ok());
        assert!(check_outbound_keyexpr_pico_safe("**/$*/temp").is_ok());
        assert!(check_outbound_keyexpr_pico_safe("**/$*").is_ok());
        assert!(check_outbound_keyexpr_pico_safe("**/**").is_ok());
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn outbound_rejects_bug_three_family_double_star_literal_star() {
        // R299 bug #3 — `**` + SINGLE-BYTE chunk(s) + `*`-shape chunk.
        // Pico SIGABRTs on receive canonize; R300 rejects pre-emit.
        //
        // R311y544 removed `**/foo/*` and `**/abc/*/def` from this list.
        // They were here on the strength of the word "empirically" in
        // this module's doc, and the fixture it cited never called pico
        // on them. A subprocess probe does, and a real
        // `_z_keyexpr_canonize` canonizes both to themselves — a
        // multi-byte chunk reaches pico's char-walk, which resets
        // `in_big_wild`. They now live in
        // `outbound_allows_multi_byte_chunk_after_double_star` below.
        let cases = [("**/c/*", "*"), ("**/a/b/*", "*")];
        for (input, expected_offending) in cases {
            match check_outbound_keyexpr_pico_safe(input) {
                Err(OutboundKeyexprError::PicoBugThreeFamily {
                    keyexpr,
                    offending_chunk,
                }) => {
                    assert_eq!(keyexpr, input, "keyexpr field mismatch for `{}`", input);
                    assert_eq!(
                        offending_chunk, expected_offending,
                        "offending_chunk mismatch for `{}`",
                        input,
                    );
                }
                other => panic!(
                    "expected PicoBugThreeFamily for `{}`, got {:?}",
                    input, other
                ),
            }
        }
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn outbound_rejects_bug_three_family_with_dsl_or_double_star_trailing() {
        // Bug #3 also fires when the closer is `**` rather than `*` —
        // pico's DOUBLE_STAR_AFTER_DOUBLE_STAR takes the same rewrite
        // path with the same off-by-a-chunk offset.
        assert!(matches!(
            check_outbound_keyexpr_pico_safe("**/c/**"),
            Err(OutboundKeyexprError::PicoBugThreeFamily { .. }),
        ));
        // A `$*`-shape closer does NOT. R311y544 measured it: pico
        // takes the LONE_DOLLAR_STAR branch, whose offset addresses the
        // `$*` chunk itself, so the `chunk_end - reader == 2`
        // precondition holds and no assert fires — `**/c/$*` comes back
        // as `**/c/*`. Refusing it was a false positive.
        assert!(check_outbound_keyexpr_pico_safe("**/c/$*").is_ok());
        assert!(check_outbound_keyexpr_pico_safe("**/c/$*$*").is_ok());
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn outbound_allows_multi_byte_chunk_after_double_star() {
        // R311y544 — the half of the gate that was wrong, and the
        // reason it mattered: `<base>/@adv/pub/**` for a `**`-tailed
        // base is exactly this shape, and refusing it disabled the
        // advanced subscriber's entire recovery plane for upstream's
        // own default keyexpr.
        //
        // Only pico's `case 1:` (chunk length 1) skips the
        // `in_big_wild = false` reset. Every chunk of length >= 2 that
        // is not `**` falls through to the char-walk and closes the
        // window. Measured, not read, by
        // `layer3_keyexpr_canon::canon_pico_abort_family_is_single_byte_chunks_only_measured`.
        assert!(check_outbound_keyexpr_pico_safe("**/foo/*").is_ok());
        assert!(check_outbound_keyexpr_pico_safe("**/abc/*/def").is_ok());
        // The boundary: two bytes is already enough.
        assert!(check_outbound_keyexpr_pico_safe("**/ab/*").is_ok());
        assert!(matches!(
            check_outbound_keyexpr_pico_safe("**/a/*"),
            Err(OutboundKeyexprError::PicoBugThreeFamily { .. }),
        ));
        // An opened window is CLOSED again by a later long chunk.
        assert!(check_outbound_keyexpr_pico_safe("**/a/foo/*").is_ok());
        // The three derived `@adv` channels for a `**`-tailed base.
        assert!(check_outbound_keyexpr_pico_safe("demo/example/**/@adv/pub/**").is_ok());
        assert!(check_outbound_keyexpr_pico_safe("demo/example/**/@adv/**").is_ok());
        assert!(
            check_outbound_keyexpr_pico_safe("demo/example/**/@adv/*/a0b1c2d3e4f5/1/**").is_ok()
        );
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn outbound_rejects_structurally_invalid_keyexpr() {
        // Grammar violations pass through to NotCanonical. The
        // inner KeyexprCanonError variant mirrors pico's
        // zp_keyexpr_canon_status_t.
        assert_eq!(
            check_outbound_keyexpr_pico_safe("home//temp"),
            Err(OutboundKeyexprError::NotCanonical(
                KeyexprCanonError::EmptyChunk,
            )),
        );
        assert_eq!(
            check_outbound_keyexpr_pico_safe("home/foo?bar"),
            Err(OutboundKeyexprError::NotCanonical(
                KeyexprCanonError::ContainsSharpOrQmark,
            )),
        );
        assert_eq!(
            check_outbound_keyexpr_pico_safe("home/foo$"),
            Err(OutboundKeyexprError::NotCanonical(
                KeyexprCanonError::ContainsUnboundDollar,
            )),
        );
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn outbound_mixed_chunk_after_double_star_closes_the_bug_window() {
        // A Mixed chunk (literal + `$*` + literal) is NOT star-shape,
        // and it is longer than one byte, so on pico it reaches the
        // char-walk and CLOSES the window rather than holding it open.
        // R311y544 renamed and corrected this test: it previously
        // asserted the opposite for `**/foo$*bar/*`, which a real pico
        // canonizes to itself.
        assert!(check_outbound_keyexpr_pico_safe("**/foo$*bar").is_ok());
        assert!(check_outbound_keyexpr_pico_safe("**/foo$*bar/temp").is_ok());
        assert!(check_outbound_keyexpr_pico_safe("**/foo$*bar/*").is_ok());
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn outbound_conservatively_rejects_double_star_after_literal_segment() {
        // A `**` closer aborts as surely as a `*` one, so these stay
        // rejected — but they are now rejected on a MEASUREMENT rather
        // than on conservatism. This comment used to end "narrowing
        // this false-positive zone ... is a future round, pending an
        // empirical fork-based pico abort probe"; R311y544 built that
        // probe (`probe_pico_canon`, a subprocess rather than a fork)
        // and did the narrowing. What survives here is the part the
        // probe CONFIRMED: a single-byte chunk between the `**` and
        // the closer really does hold pico's window open.
        assert!(matches!(
            check_outbound_keyexpr_pico_safe("**/a/**"),
            Err(OutboundKeyexprError::PicoBugThreeFamily { .. }),
        ));
        assert!(matches!(
            check_outbound_keyexpr_pico_safe("**/a/**/b"),
            Err(OutboundKeyexprError::PicoBugThreeFamily { .. }),
        ));
        assert!(matches!(
            check_outbound_keyexpr_pico_safe("**/a/**/b/*"),
            Err(OutboundKeyexprError::PicoBugThreeFamily { .. }),
        ));
    }

    /// The outbound check as it was written before it read the text once: the canon verdict,
    /// then a second walk of the raw chunks split at `/`. Kept as the oracle the one walk is
    /// held to.
    #[cfg(feature = "alloc")]
    fn reference_outbound(input: &str) -> Result<(), OutboundKeyexprError> {
        canonize_keyexpr_in(input, KeyexprDialect::Pico)
            .map_err(OutboundKeyexprError::NotCanonical)?;
        let star_run =
            |chunk: &str| !chunk.is_empty() && chunk.as_bytes().chunks(2).all(|t| t == b"$*");
        let mut big_wild_open = false;
        let mut intervening = false;
        for chunk in input.split('/') {
            let abort = |offending: &str| {
                Err(OutboundKeyexprError::PicoBugThreeFamily {
                    keyexpr: input.to_owned(),
                    offending_chunk: offending.to_owned(),
                })
            };
            if chunk == "**" {
                if big_wild_open {
                    return if intervening { abort(chunk) } else { Ok(()) };
                }
                big_wild_open = true;
                intervening = false;
            } else if chunk == "*" {
                if big_wild_open {
                    return if intervening { abort(chunk) } else { Ok(()) };
                }
            } else if star_run(chunk) {
                return Ok(());
            } else if chunk.len() == 1 {
                intervening = big_wild_open;
            } else {
                big_wild_open = false;
                intervening = false;
            }
        }
        Ok(())
    }

    /// The outbound check that reads the text once answers what the canon verdict followed by a
    /// split walk of the raw chunks answered, refusal and offending chunk included, on every text
    /// the canon walk is held to and on the abort shapes with longer chunks.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_outbound_check_in_one_walk_agrees_with_the_two_walks() {
        let agree = |text: &str| {
            assert_eq!(
                check_outbound_keyexpr_pico_safe(text),
                reference_outbound(text),
                "{text:?}"
            );
        };
        for text in [
            "**/a/$*$*/*",
            "**/ab/a/*",
            "x/**/a/b/c/**",
            "**/a$*b/a/*",
            "**/a/*/b/**",
            "**/a/**/a/*",
        ] {
            agree(text);
        }
        for text in canon_corpus() {
            agree(&text);
        }
        walk_alphabet(agree);
        // The alphabet reaches the abort shape, so the agreement covers it.
        let mut aborts = 0usize;
        walk_alphabet(|text| {
            aborts += usize::from(matches!(
                check_outbound_keyexpr_pico_safe(text),
                Err(OutboundKeyexprError::PicoBugThreeFamily { .. })
            ));
        });
        assert!(aborts > 0);
    }

    /// A grammar fault behind the abort shape is the refusal the check gives: the whole text is
    /// judged before the shape is. Turned red by a check that answers from the abort shape as
    /// soon as it is read.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_grammar_fault_behind_the_abort_shape_is_the_refusal() {
        assert_eq!(
            check_outbound_keyexpr_pico_safe("**/c/*/b?"),
            Err(OutboundKeyexprError::NotCanonical(
                KeyexprCanonError::ContainsSharpOrQmark,
            )),
        );
        assert_eq!(
            check_outbound_keyexpr_pico_safe("**/c/**/b//d"),
            Err(OutboundKeyexprError::NotCanonical(
                KeyexprCanonError::EmptyChunk,
            )),
        );
        // Control: the same shape with no fault behind it is the abort.
        assert!(matches!(
            check_outbound_keyexpr_pico_safe("**/c/*/b"),
            Err(OutboundKeyexprError::PicoBugThreeFamily { .. })
        ));
    }

    /// The chunks the abort shape is read from are the shapes the canon walk judges: a run of
    /// `$*` is a lone `$*`, which ends pico's loop, and a chunk with a `$*` and a literal is
    /// a longer chunk, which closes the window.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_abort_shape_reads_a_dollar_star_run_as_one_chunk_shape() {
        assert_eq!(check_outbound_keyexpr_pico_safe("**/c/$*$*$*/*"), Ok(()));
        assert_eq!(check_outbound_keyexpr_pico_safe("**/c/$*x/*"), Ok(()));
        assert!(matches!(
            check_outbound_keyexpr_pico_safe("**/c/d/*"),
            Err(OutboundKeyexprError::PicoBugThreeFamily { .. })
        ));
    }

    // ── The validator ──

    use KeyexprFault as Fault;

    /// Every case of upstream's own table for `keyexpr::new`, transcribed from
    /// `commons/zenoh-keyexpr/src/key_expr/borrowed.rs` @
    /// `fn test_keyexpr_new(key_str: &str, error: impl Into<Option<KeyExprError>>)`
    /// at the pinned version: the text, and `None` for "accepted" or the fault.
    /// Each of these has exactly one fault, so position cannot make the
    /// reason differ from upstream's.
    const UPSTREAM_CASES: [(&str, Option<Fault>); 22] = [
        ("", Some(Fault::EmptyChunk)),
        ("demo/example/test", None),
        ("demo/*", None),
        ("demo/**", None),
        ("demo/*/*/test", None),
        ("demo/*/**/test", None),
        ("demo/example$*/test", None),
        ("demo/example$*-$*/test", None),
        ("/demo/example/test", Some(Fault::EmptyChunk)),
        ("demo/example/test/", Some(Fault::EmptyChunk)),
        ("demo/$*/test", Some(Fault::LoneDollarStar)),
        ("demo/$*", Some(Fault::LoneDollarStar)),
        ("demo/example$*", None),
        ("demo/**/*/test", Some(Fault::SingleStarAfterDoubleStar)),
        ("demo/**/**/test", Some(Fault::DoubleStarAfterDoubleStar)),
        ("demo//test", Some(Fault::EmptyChunk)),
        ("demo/exam*ple/test", Some(Fault::StarInChunk)),
        ("demo/example$*$/test", Some(Fault::DollarAfterDollar)),
        ("demo/example$*$*/test", Some(Fault::DollarAfterDollar)),
        ("demo/example#/test", Some(Fault::SharpOrQuestionMark)),
        ("demo/example?/test", Some(Fault::SharpOrQuestionMark)),
        ("demo/$/test", Some(Fault::UnboundDollar)),
    ];

    #[test]
    fn the_validator_gives_upstreams_own_verdict_and_reason_on_upstreams_own_cases() {
        for (text, want) in UPSTREAM_CASES {
            assert_eq!(
                validate_keyexpr(text).err().map(|r| r.fault),
                want,
                "{text:?}"
            );
        }
    }

    /// The fifteen patterns a consumer put to both the declaration door and the
    /// C drop-in, with the verdict and the place. The verdicts were measured on
    /// a `libzenohc` build as well as read off the pinned source; the places are
    /// this module's own contract (see [`KeyexprRefusal`]).
    #[test]
    fn the_fifteen_patterns_a_consumer_measured_are_judged_and_placed() {
        // (pattern, None for accepted | Some((chunk, offset, fault)))
        type Place = (usize, usize, Fault);
        let cases: [(&str, Option<Place>); 15] = [
            ("demo//pose", Some((1, 5, Fault::EmptyChunk))),
            ("a?b", Some((0, 1, Fault::SharpOrQuestionMark))),
            ("**x", Some((0, 0, Fault::StarInChunk))),
            ("/demo", Some((0, 0, Fault::EmptyChunk))),
            ("demo/", Some((1, 5, Fault::EmptyChunk))),
            ("demo/**", None),
            ("demo/*/pose", None),
            ("demo/robots/1/pose", None),
            ("demo/$*/pose", Some((1, 5, Fault::LoneDollarStar))),
            ("demo/**/**", Some((2, 8, Fault::DoubleStarAfterDoubleStar))),
            // The four upstream ACCEPTS the consumer asked about by name.
            ("a/**/b/**", None),
            ("a/*/**", None),
            ("**/a", None),
            ("a$*b", None),
            // `a*b` is the fifteenth and it is a refusal.
            ("a*b", Some((0, 1, Fault::StarInChunk))),
        ];
        for (text, want) in cases {
            assert_eq!(
                validate_keyexpr(text)
                    .err()
                    .map(|r| (r.chunk, r.offset, r.fault)),
                want,
                "{text:?}"
            );
        }
    }

    /// One text per fault with its chunk and byte, including the cases whose
    /// place is the least obvious: a fault in a LATER chunk, a `$*` that fills
    /// a chunk, the chunk after a `**/`, and a trailing `/`.
    #[test]
    fn a_refusal_names_the_chunk_and_the_byte() {
        let cases: [(&str, usize, usize, Fault); 17] = [
            // After a `*/` and after a `**/`, which each advance the chunk count
            // by their own arm.
            ("*/a*b", 1, 3, Fault::StarInChunk),
            ("**/a*b", 1, 4, Fault::StarInChunk),
            ("a/b//c", 2, 4, Fault::EmptyChunk),
            ("a/b/", 2, 4, Fault::EmptyChunk),
            ("", 0, 0, Fault::EmptyChunk),
            ("a/b*c", 1, 3, Fault::StarInChunk),
            ("a/**c", 1, 2, Fault::StarInChunk),
            ("**/*x", 1, 3, Fault::StarInChunk),
            ("a/**/*", 2, 5, Fault::SingleStarAfterDoubleStar),
            ("a/**/*/b", 2, 5, Fault::SingleStarAfterDoubleStar),
            ("a/**/**/b", 2, 5, Fault::DoubleStarAfterDoubleStar),
            ("x/$*", 1, 2, Fault::LoneDollarStar),
            ("x/$*/y", 1, 2, Fault::LoneDollarStar),
            ("a$*$b", 0, 3, Fault::DollarAfterDollar),
            ("a/b$*$*c", 1, 5, Fault::DollarAfterDollar),
            ("a/b#", 1, 3, Fault::SharpOrQuestionMark),
            ("a/b$c", 1, 3, Fault::UnboundDollar),
        ];
        for (text, chunk, offset, fault) in cases {
            let got = validate_keyexpr(text).expect_err(text);
            assert_eq!(
                (got.chunk, got.offset, got.fault),
                (chunk, offset, fault),
                "{text:?}"
            );
        }
    }

    /// A text with two faults is placed at the EARLIER one, which is where a
    /// caret goes, although upstream looks at a trailing `/` first.
    #[test]
    fn the_earliest_fault_by_position_is_the_one_reported() {
        let got = validate_keyexpr("a?/").expect_err("two faults");
        assert_eq!((got.offset, got.fault), (1, Fault::SharpOrQuestionMark));
        let got = validate_keyexpr("a*b/c//").expect_err("two faults");
        assert_eq!((got.offset, got.fault), (1, Fault::StarInChunk));
    }

    #[test]
    fn every_fault_has_its_own_word_and_its_own_sentence() {
        for (i, a) in Fault::ALL.iter().enumerate() {
            assert!(!a.sentence().is_empty());
            for b in &Fault::ALL[i + 1..] {
                assert_ne!(a.word(), b.word());
                assert_ne!(a.sentence(), b.sentence());
            }
        }
        // And upstream's table reaches all eight: a fault no input produces
        // would be a word a consumer branches on that nothing ever sends.
        let mut reached = [false; 8];
        for (text, _) in UPSTREAM_CASES {
            if let Err(r) = validate_keyexpr(text) {
                let at = Fault::ALL
                    .iter()
                    .position(|f| *f == r.fault)
                    .expect("listed");
                reached[at] = true;
            }
        }
        assert!(reached.iter().all(|r| *r), "{reached:?}");
    }

    /// THE CONTROL for moving the C drop-in onto this validator: the texts it
    /// accepted before are the texts accepted now, and no others.
    ///
    /// The drop-in used to ask "is the zenoh-c canonical form of this text the
    /// text itself". This walks EVERY text of up to seven bytes over the
    /// alphabet that can reach every arm (`a`, `*`, `$`, `/`, `#`, `?`), 335,923
    /// of them, and holds the two questions to the same answer on each. A
    /// disagreement on any text means the move changed what the drop-in accepts.
    ///
    /// ⚠ The number of texts accepted, 239, is not this test's own: the same
    /// texts were put once to a real `libzenohc` built from zenoh-c 1.10.1
    /// (`z_view_keyexpr_from_str`, the constructor the drop-in stands in for) and
    /// it accepted 239 and the SAME 239, none more and none fewer. That run
    /// cannot be repeated from this tree, since the oracle is machine-local, so
    /// it is recorded here as the number the assertion below holds this
    /// validator to. A change that moves it has moved away from upstream, or
    /// upstream moved and the pin with it.
    #[test]
    fn the_validator_accepts_exactly_the_texts_that_are_their_own_zenoh_c_canonical_form() {
        const ALPHABET: [u8; 6] = *b"a*$/#?";
        let mut buf = [0u8; 7];
        let mut walked = 0usize;
        let mut accepted = 0usize;
        for len in 0..=buf.len() {
            let mut counter = [0usize; 7];
            loop {
                for (slot, digit) in buf[..len].iter_mut().zip(counter) {
                    *slot = ALPHABET[digit];
                }
                let text = core::str::from_utf8(&buf[..len]).expect("ASCII");
                let canonical = canonize_keyexpr_in(text, KeyexprDialect::ZenohC)
                    .map(|c| c.as_str() == text)
                    .unwrap_or(false);
                let valid = validate_keyexpr(text).is_ok();
                assert_eq!(valid, canonical, "{text:?}");
                walked += 1;
                accepted += usize::from(valid);
                // Advance the base-6 counter; done when it wraps.
                let mut at = 0;
                while at < len {
                    counter[at] += 1;
                    if counter[at] < ALPHABET.len() {
                        break;
                    }
                    counter[at] = 0;
                    at += 1;
                }
                if at == len {
                    break;
                }
            }
        }
        assert_eq!(walked, 335_923, "the walk covers the whole space");
        // A comparison that accepted nothing, or everything, would pass for the
        // wrong reason; this is the number the real library accepts.
        assert_eq!(accepted, 239, "of {walked}");
    }
}
