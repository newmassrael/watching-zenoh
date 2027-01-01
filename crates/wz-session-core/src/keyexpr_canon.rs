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

use crate::bounded::{BoundedString, Profile, Storage};
use crate::caps;
use crate::keyexpr_match::MAX_KEYEXPR_CHUNKS;

mod pass;

#[cfg(test)]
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

/// Whether `input` is in canon form, its own canonical form: what [`canon_status`] answers of it,
/// for a text of any length. Nothing is bounded or written. The two dialects write some texts
/// otherwise and keep the same ones as they are, so this is the answer in both.
pub fn is_canon(input: &str) -> bool {
    canon_status(input.as_bytes()).is_ok()
}

/// Whether `input` spells a key expression, in canon form or not: whether the canonizer, with no bound,
/// writes a canonical form of it. Nothing is written.
pub fn spells_a_key(input: &str) -> bool {
    write_canonical(input, KeyexprDialect::Pico, usize::MAX, &mut |_: &str| true).is_ok()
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
/// written. `Ok` exactly where the canonizer, with no bound, writes the text back as it is, with what
/// the walk read of its bytes, each of which it reads once.
///
/// Two steps of zenoh-pico's walk are not taken: they are zenoh-pico defects, and upstream zenoh
/// 1.10.2 answers as this walk and the canon pass do (cell
/// `z_keyexpr_is_canon 0 scene-chunk-of-one-byte`). A chunk of one byte other than `*` is judged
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
pub fn canon_status(text: &[u8]) -> Result<CanonBytes, CanonStop> {
    let (judged_from, past_ascii) = plain_chunks(text);
    let Some(from) = judged_from else {
        return Ok(CanonBytes::read(past_ascii));
    };
    let mut rest = text.get(from..).unwrap_or_default();
    // The bit past ASCII of the bytes read so far.
    let mut read = u8::from(past_ascii).wrapping_shl(7);
    // A plain chunk is not a `**`.
    let mut after_double = false;
    loop {
        let chunk = rest;
        if let [b'*', past @ ..] = chunk {
            let (double, past) = match past {
                [b'*', past @ ..] => (true, past),
                _ => (false, past),
            };
            if !matches!(past, [] | [b'/', ..]) {
                return Err(CanonStop::Refused(KeyexprCanonError::StarsInChunk));
            }
            if after_double {
                return Err(if double {
                    CanonStop::DoubleStarAfterDoubleStar
                } else {
                    CanonStop::SingleStarAfterDoubleStar
                });
            }
            after_double = double;
            rest = past;
        } else {
            let mut in_dollar = 0;
            while let [byte, past @ ..] = rest {
                if *byte == b'/' {
                    break;
                }
                read |= *byte;
                in_dollar = pass::judge(in_dollar, *byte).map_err(CanonStop::Refused)?;
                rest = past;
            }
            match (in_dollar, chunk.len().wrapping_sub(rest.len())) {
                (_, 0) => return Err(CanonStop::Refused(KeyexprCanonError::EmptyChunk)),
                (1, _) => return Err(CanonStop::Refused(KeyexprCanonError::ContainsUnboundDollar)),
                // Two bytes that end a `$*` are it.
                (3, 2) => return Err(CanonStop::LoneDollarStar),
                _ => after_double = false,
            }
        }
        match rest {
            [_, past @ ..] => rest = past,
            [] => return Ok(CanonBytes::read(!read.is_ascii())),
        }
    }
}

/// Where the chunks of `text` a walk has to judge start: every chunk before there is not empty and
/// holds none of the bytes a chunk is judged by (`*`, `$`, `#`, `?`), so the canon form keeps it as
/// it is. `None` where all of them are such chunks. Beside it, whether a byte past ASCII was read.
///
/// Read a word at a time, every byte of it by the same few steps on the word, as nearly every key a
/// program names is such chunks alone; a text shorter than a word is left to the walk.
#[inline(always)]
fn plain_chunks(text: &[u8]) -> (Option<usize>, bool) {
    const WORD: usize = size_of::<usize>();
    /// `byte` in every byte of a word.
    const fn every(byte: u8) -> usize {
        usize::from_ne_bytes([byte; WORD])
    }
    let mut rest = text;
    let mut read = 0;
    // Whether a `/` lies before the word's first byte, as that byte's high bit. The text starts as
    // after one: an empty chunk is a `/` there.
    let mut before = 0x80;
    let whole = loop {
        let Some(word) = rest.first_chunk::<WORD>() else {
            break false;
        };
        // The first byte lowest, whatever the machine's order.
        let word = usize::from_le_bytes(*word);
        read |= word;
        // A byte below `-`: `#`, `$` and `*` are, and a letter, a digit, `-`, `.` and `_` are not.
        let low = word.wrapping_sub(every(b'-')) & !word & every(0x80);
        // `/` and `?` differ in one bit; the high bit of each byte that is either.
        let other = (word | every(0x10)) ^ every(b'?');
        let either = !((other & every(0x7f)).wrapping_add(every(0x7f)) | other | every(0x7f));
        let question = either.wrapping_shr(3) & word & every(0x10);
        let twice = either & (either.wrapping_shl(8) | before);
        if low | question | twice != 0 {
            break false;
        }
        // The last byte's bit, as the next word's first byte has it.
        before = either.wrapping_shr(usize::BITS.wrapping_sub(8));
        let mut step = rest.len().wrapping_sub(WORD);
        if step == 0 {
            // A text that ends with a `/` ends with an empty chunk.
            break before == 0;
        }
        if step < WORD {
            // The text's last word, read over the end of this one, which judged what lies before it.
            before = 0;
        } else {
            step = WORD;
        }
        rest = rest.get(step..).unwrap_or_default();
    };
    let past_ascii = read & every(0x80) != 0;
    if whole {
        return (None, past_ascii);
    }
    // The walk judges from the start of the chunk the word belongs to.
    let ahead = text.len().wrapping_sub(rest.len());
    let from = text
        .get(..ahead)
        .and_then(|ahead| ahead.iter().rposition(|byte| *byte == b'/'));
    (Some(from.map_or(0, |end| end.wrapping_add(1))), past_ascii)
}

/// What [`canon_status`] read of a text in canon form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanonBytes {
    /// ASCII bytes alone, so the text is UTF-8.
    Ascii,
    /// A byte past ASCII, which the walk does not read as UTF-8.
    PastAscii,
}

impl CanonBytes {
    /// What a walk of a whole text read, `past_ascii` whether a byte past ASCII among it.
    fn read(past_ascii: bool) -> Self {
        if past_ascii {
            Self::PastAscii
        } else {
            Self::Ascii
        }
    }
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
    if is_canon(superset) {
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
    let mut room = core::mem::MaybeUninit::<[u8; caps::MAX_KEYEXPR_BYTES]>::uninit();
    match canonize_parts_as(
        &[superset.as_bytes()],
        crate::bounded::zeroed_room(&mut room),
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
    if is_canon(&text) {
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
/// so every byte written lies before the bytes the pass has still to read.
pub fn canonize_in_place(
    text: &mut [u8],
    dialect: KeyexprDialect,
) -> Result<usize, KeyexprCanonError> {
    write_form(None, text, dialect)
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
    write_form(Some(parts), out, dialect)
}

/// The form written into `room` of the text `parts` make, or of the text `room` holds where there
/// are none: the one writer into bytes, and the length of the form.
fn write_form(
    parts: Option<&[&[u8]]>,
    room: &mut [u8],
    dialect: KeyexprDialect,
) -> Result<usize, KeyexprCanonError> {
    let mut out = IntoRoom {
        parts,
        at: 0,
        last: 0,
        room,
        len: 0,
    };
    canon_pass(&mut out, dialect, usize::MAX)?;
    Ok(out.len)
}

/// How a key made of parts takes a text that is not in canon form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartsForm {
    /// The canonical form is the key.
    Canonized,
    /// Only a text that is its own canonical form is a key: concatenation, which rewrites nothing.
    AsGiven,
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
/// [`canonize_parts_into`] writes it and taken as `form` says, as text. The one body every
/// builder of a key from parts (a concatenation, a join, a canonizing constructor) holds its
/// text to, so each keeps only what it stores; nothing is copied or allocated.
pub fn canonize_parts_as<'o>(
    parts: &[&[u8]],
    out: &'o mut [u8],
    dialect: KeyexprDialect,
    form: PartsForm,
) -> Result<&'o str, PartsRefusal> {
    let len = canonize_parts_into(parts, out, dialect).map_err(PartsRefusal::Canon)?;
    // The writer's length is never past the room it wrote.
    let canon = out.get(..len).unwrap_or_default();
    if form == PartsForm::AsGiven && !spelled_by(parts, canon) {
        return Err(PartsRefusal::NotAsGiven);
    }
    core::str::from_utf8(canon).map_err(|_| PartsRefusal::NotText)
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

/// The form written into `room` from its first byte, of a text in parts read in order as one text, or
/// of the text the room itself holds.
struct IntoRoom<'p, 'b, 'o> {
    /// The parts not read to their end; `None` where the room holds the text.
    parts: Option<&'p [&'b [u8]]>,
    /// The next byte to read, of the first part left or of the room.
    at: usize,
    last: u8,
    room: &'o mut [u8],
    len: usize,
}

impl IntoRoom<'_, '_, '_> {
    fn put(&mut self, bytes: &[u8]) -> bool {
        let end = self.len.saturating_add(bytes.len());
        debug_assert!(
            self.parts.is_some() || end <= self.at,
            "the form of a text in the room is written over bytes not read yet"
        );
        // Cut by the length copied, and not by where it ends, so that the two are seen to be one
        // length and the copy has no end that panics.
        let free = self.room.get_mut(self.len..).unwrap_or_default();
        match free.get_mut(..bytes.len()) {
            Some(dst) => {
                dst.copy_from_slice(bytes);
                self.len = end;
                true
            }
            None => false,
        }
    }
}

impl FormOut for IntoRoom<'_, '_, '_> {
    fn read(&mut self) -> Option<u8> {
        let byte = loop {
            let Some(parts) = self.parts else {
                break *self.room.get(self.at)?;
            };
            let (part, rest) = parts.split_first()?;
            if let Some(&byte) = part.get(self.at) {
                break byte;
            }
            self.parts = Some(rest);
            self.at = 0;
        };
        self.at = self.at.saturating_add(1);
        self.last = byte;
        Some(byte)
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
    /// A writer that keeps nothing: the shape is read off the pass.
    struct Nothing;

    impl FormOut for Nothing {
        fn read(&mut self) -> Option<u8> {
            None
        }

        fn keep(&mut self) -> bool {
            true
        }

        fn spell(&mut self, _spelling: &'static str) -> bool {
            true
        }
    }

    let mut nothing = Nothing;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// [`canon_status`] stops where zenoh-pico's walk stops, at the first chunk that needs a
    /// rewrite or is refused, so a refusal later in the text is not answered before a rewrite
    /// earlier in it; it is `Ok` exactly where the canonizer writes the text back as it is; and it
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
            assert_eq!(canon_status(text.as_bytes()).map(|_| ()), status, "{text}");
            assert_eq!(
                status.is_ok(),
                canonize_keyexpr_in(text, KeyexprDialect::Pico)
                    .is_ok_and(|form| form.as_str() == text),
                "{text}: the canon pass agrees"
            );
        }
        assert_eq!(
            canon_status(b"a/\xff"),
            Ok(CanonBytes::PastAscii),
            "any bytes, as zenoh-pico reads them"
        );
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
                assert_eq!(is_canon(input), compared, "{input:?} {dialect:?}");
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

    /// The writer into a room writes the form from the room's first byte and no byte past it; a form
    /// past the room is refused as past the capacity. Turned red by a form that starts past the
    /// room's first byte, or a piece written past it.
    #[test]
    fn a_form_written_into_a_room_is_its_first_bytes_and_no_more() {
        let parts: [&[u8]; 3] = [b"home/te", b"mp/$", b"*$*x"];
        let mut room = [0xa5u8; 32];
        let len = canonize_parts_into(&parts, &mut room, KeyexprDialect::Pico).expect("a key");
        assert_eq!(&room[..len], b"home/temp/$*x");
        assert!(room[len..].iter().all(|&byte| byte == 0xa5), "{room:?}");

        let mut short = [0u8; 12];
        assert_eq!(
            canonize_parts_into(&parts, &mut short, KeyexprDialect::Pico),
            Err(KeyexprCanonError::ExceedsCapacity)
        );
        let refused: [&[u8]; 2] = [b"a?", b"b"];
        assert_eq!(
            canonize_parts_into(&refused, &mut room, KeyexprDialect::Pico),
            Err(KeyexprCanonError::ContainsSharpOrQmark)
        );
    }

    /// The writer over the text it reads holds the pass to its property, that no byte is written
    /// before it is read: a write ahead of the reading is caught where it is made. Every text the
    /// tests canonize in place runs under it. Turned red by the assertion left out, or by one that
    /// counts a write of parts, whose text no write touches, as this one.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "written over bytes not read yet")]
    fn a_write_ahead_of_the_reading_of_the_same_bytes_is_caught() {
        let writer = |parts, room| IntoRoom {
            parts,
            at: 0,
            last: 0,
            room,
            len: 0,
        };
        let (mut apart, mut over) = (*b"....", *b"a/b.");
        let whole: [&[u8]; 1] = [b"a/b"];
        let mut out = writer(Some(&whole), &mut apart);
        assert!(out.spell("**"), "CONTROL: a text apart from the room");
        let mut out = writer(None, &mut over);
        assert_eq!(out.read(), Some(b'a'));
        assert!(out.keep(), "CONTROL: the byte just read");
        out.spell("/");
    }

    /// A key made of parts is its form under `Canonized`, and under `AsGiven` only when the
    /// parts already spell the form; a refusal of the canonizer is named under both, and a form
    /// that is not text is refused. Turned red by `spelled_by` reading one part too few, or
    /// the `AsGiven` check run under `Canonized`.
    #[test]
    fn a_key_of_parts_is_taken_as_its_form_says() {
        let mut room = [0u8; 32];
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
        let mut tight = [0u8; 3];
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

        use super::super::{
            caps, exceeds_byte_bound, BoundedString, ChunkShape, KeyexprCanonError, KeyexprDialect,
            Storage, MAX_KEYEXPR_CHUNKS,
        };

        /// `src` written over the start of `dst`, as many bytes as both hold, and how many that is.
        fn write_bytes(dst: &mut [MaybeUninit<u8>], src: &[u8]) -> usize {
            let n = src.len().min(dst.len());
            // SAFETY: `n` bytes are read from `src` and written into `dst`, each holding at least that
            // many, and a shared and an exclusive borrow do not overlap.
            unsafe {
                core::ptr::copy_nonoverlapping(src.as_ptr(), dst.as_mut_ptr().cast::<u8>(), n)
            };
            n
        }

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
        /// can disagree on a text. It holds places and counts and no borrow of the text, which it is handed at each step.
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

        /// The canon check as it stepped the walk, with no bound.
        pub(super) fn is_canon_walked(input: &str, dialect: KeyexprDialect) -> bool {
            let mut rest = input;
            let walked = walk_canonical(input, dialect, false, &mut |piece: &str| match rest
                .strip_prefix(piece)
            {
                Some(after) => {
                    rest = after;
                    Ok(())
                }
                None => Err(KeyexprCanonError::ExceedsCapacity),
            });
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
    /// with both bounds, the canon check, the writer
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
                is_canon(text),
                old::is_canon_walked(text, dialect),
                "the canon check, {label}"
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
    /// is the reading that writes it, so a text is read in one pass whichever writer asks.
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

    /// The status of a text's walk is the one each chunk judged apart gives, and one in canon
    /// form is told ASCII exactly where every byte of it is: over every text of up to five bytes of
    /// an alphabet holding each byte the grammar names, a two-byte character's halves and a byte no
    /// UTF-8 text has. Turned red by a wild chunk told by its first bytes alone,
    /// by a run of wild chunks kept open across a literal one, or by a byte past ASCII the walk
    /// passes unread.
    #[test]
    fn a_text_is_judged_by_its_chunks_and_its_bytes_in_one_walk() {
        fn by_chunks(text: &[u8]) -> Result<(), CanonStop> {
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
                        let in_dollar = chunk
                            .iter()
                            .try_fold(0, |in_dollar, &byte| pass::judge(in_dollar, byte))
                            .map_err(CanonStop::Refused)?;
                        if in_dollar == 1 {
                            let unbound = KeyexprCanonError::ContainsUnboundDollar;
                            return Err(CanonStop::Refused(unbound));
                        }
                        after_double = false;
                    }
                }
            }
            Ok(())
        }
        const BYTES: [u8; 8] = [b'a', b'/', b'*', b'$', b'#', 0xc3, 0xa9, 0xff];
        let (mut canon, mut past_ascii) = (0_usize, 0_usize);
        for len in 0..=5_u32 {
            for nth in 0..BYTES.len().pow(len) {
                let mut left = nth;
                let mut text = std::vec::Vec::new();
                for _ in 0..len {
                    text.push(BYTES[left % BYTES.len()]);
                    left /= BYTES.len();
                }
                let status = by_chunks(&text);
                let read = if text.is_ascii() {
                    CanonBytes::Ascii
                } else {
                    CanonBytes::PastAscii
                };
                assert_eq!(
                    canon_status(&text),
                    status.clone().map(|()| read),
                    "{text:x?}"
                );
                canon += usize::from(status.is_ok());
                past_ascii += usize::from(status.is_ok() && read == CanonBytes::PastAscii);
            }
        }
        assert!(
            canon > past_ascii && past_ascii > 0,
            "CONTROL: both kinds are met"
        );

        // The same texts of up to three bytes with plain ones around them, so that each of its
        // bytes is met at every place of a word, across two, and in the last word read again.
        const AHEAD: &[u8] = b"demo/x-1.y_z/temp";
        const AFTER: &[u8] = b"room/12/ab";
        let mut long = 0_usize;
        for len in 0..=3_u32 {
            for nth in 0..BYTES.len().pow(len) {
                let mut left = nth;
                let mut middle = std::vec::Vec::new();
                for _ in 0..len {
                    middle.push(BYTES[left % BYTES.len()]);
                    left /= BYTES.len();
                }
                for ahead in 0..=AHEAD.len() {
                    for after in 0..=AFTER.len() {
                        let text = [&AHEAD[..ahead], &middle, &AFTER[..after]].concat();
                        let read = CanonBytes::read(!text.is_ascii());
                        assert_eq!(
                            canon_status(&text),
                            by_chunks(&text).map(|()| read),
                            "{text:x?}"
                        );
                        long += usize::from(plain_chunks(&text).0.is_none());
                    }
                }
            }
        }
        assert!(long > 100, "CONTROL: some are read by words alone: {long}");
    }

    /// A text of plain chunks is read by words alone, and of any other the walk judges the chunk it is
    /// held up by and those after it. Turned red by a word that takes a letter, a digit, `-`, `.`,
    /// `_`, `~`, `@` or a byte past ASCII for one a chunk is judged by, by an empty chunk read past,
    /// or by a walk that starts inside a chunk.
    #[test]
    fn a_plain_key_is_read_by_words_alone() {
        let cases: [(&str, Option<usize>); 7] = [
            ("demo/example/zenoh-rs-pub", None),
            ("0123456789/ABCXYZabcxyz/-._~@/~", None),
            ("caf\u{e9}/salle12\u{b0}/t", None),
            ("demo/example/*", Some(5)),
            ("demo/example/a//b", Some(5)),
            ("demo/example/", Some(5)),
            ("a", Some(0)),
        ];
        for (text, judged_from) in cases {
            let past_ascii = !text.is_ascii();
            assert_eq!(
                plain_chunks(text.as_bytes()),
                (judged_from, past_ascii),
                "{text}"
            );
        }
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
                    is_canon(text),
                    canonize_keyexpr_as::<crate::bounded::Heap>(text, dialect)
                        .is_ok_and(|canon| canon.as_str() == text),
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
            assert_eq!(is_canon(text), canon, "{text}");
        }
    }

    /// Every text judged canon intersects itself, so a get covers a reply keyed with its own text
    /// with nothing split, but for a key deeper than the fixed backing holds, which its matcher
    /// refuses whatever made the key. Turned red by a canon check that takes a text the matchers
    /// refuse (an empty chunk).
    #[cfg(feature = "alloc")]
    #[test]
    fn a_canon_key_intersects_itself() {
        use crate::keyexpr_match::{keyexpr_intersects, REFUSES_DEEP_KEYS};
        let mut canon = 0usize;
        let mut agree = |text: &str| {
            if is_canon(text) {
                canon = canon.saturating_add(1);
                let held = !REFUSES_DEEP_KEYS || text.split('/').count() <= MAX_KEYEXPR_CHUNKS;
                assert_eq!(keyexpr_intersects(text, text), held, "{text:?}");
            }
        };
        for text in canon_corpus() {
            agree(&text);
        }
        walk_alphabet(&mut agree);
        assert!(canon > 0);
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
    /// dropped. Each input here is put to zenoh-pico's own `_z_keyexpr_canonize` beside this
    /// one, and the two answers held equal, by `canon_agrees_with_pico_on_a_star_after_a_double_star`
    /// (`crates/wz-integration-tests/tests/system/files/layer3_keyexpr_canon.rs`): the
    /// expectation stated here is the same answer, kept so a run of this crate alone reads it.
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
    /// run at a `$*` chunk, so the `**` stays in front. Held to zenoh-pico's own answer by
    /// `canon_agrees_with_pico_on_a_star_after_a_double_star`.
    #[test]
    fn the_pico_dialect_does_not_fold_a_dollar_star_into_the_run() {
        assert_eq!(canonize_keyexpr("**/$*/temp").unwrap(), "**/*/temp");
        assert_eq!(canonize_keyexpr("**/$*$*/temp").unwrap(), "**/*/temp");
    }

    /// …and zenoh-c folds it, so the `*` comes out in front. Held to the real `libzenohc`'s
    /// answer by the `canonize[**/$*/temp]` line of `zenoh_c_pure_function_oracle.rs`.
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

    /// A text the canonizer rewrites spells a key as one in canon form does, wherever the first rewrite
    /// lies; one it refuses spells none, a refusal behind a rewrite as well. Turned red by a look that
    /// stops at the first rewrite.
    #[test]
    fn a_text_spells_a_key_whether_or_not_it_is_canon() {
        for key in ["a", "a/b", "**", "a/**/**/b", "**/*", "a/$*/b"] {
            assert!(spells_a_key(key), "{key}");
        }
        for text in ["", "/", "a//b", "/a", "a/", "**/**//b", "a/$*/", "a#b"] {
            assert!(!spells_a_key(text), "{text}");
        }
    }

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
    /// texts are put to the real `libzenohc` of the pin (`z_view_keyexpr_from_str`, the
    /// constructor the drop-in stands in for) and to the drop-in by the `view_walk` lines of
    /// `zenoh_c_pure_function_oracle.rs`, which hold the two to the same count and the same
    /// texts. The number is kept here so a run of this crate alone reads it; a change that moves
    /// it has moved away from upstream, which that oracle names.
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
