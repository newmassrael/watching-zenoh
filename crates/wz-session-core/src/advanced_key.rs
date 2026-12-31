// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The chunks of the keys an advanced publisher or subscriber declares its parts on, and the key
//! such a key is made of.
//!
//! An advanced entity on a key `K` declares its cache's queryable, its token and its heartbeat's
//! publisher on `K/@adv/<kind>/<zid>/<id>/<metadata>`. The session's zid and the entity's id are in
//! it, so no program can list the key ahead: what judges a key by a list judges such a key by `K`
//! ([`base_of_derived_key`]). The advanced plane writes these keys and reads them back with the
//! chunks named here.

use crate::ascii_split::{rsplit_once, split, AsciiSep};

/// The chunk that begins what an advanced entity adds to its own key (zenoh's `KE_ADV_PREFIX`).
pub const KE_ADV_PREFIX: &str = "@adv";

/// The kind chunk of a publisher's key: `@adv/pub/...`.
pub const KE_ADV_PUB: &str = "pub";

/// The kind chunk of a subscriber's key: `@adv/sub/...`, its token's when it opts into detection.
pub const KE_ADV_SUB: &str = "sub";

/// The id chunk of a publisher that numbers nothing, in the place of its entity's id: a chunk the
/// publisher writes and the subscriber compares, so it is spelled once.
/// Upstream's is `zenoh-ext/src/advanced_cache.rs` @ `pub(crate) static KE_UHLC: &keyexpr = ke!("uhlc");`.
pub const KE_ADV_UHLC: &str = "uhlc";

const CHUNK: AsciiSep<1> = AsciiSep::of_char('/');

/// The chunk that stands for every chunk from its place on.
const EVERY: &str = "**";

/// The hex digits of the longest zid.
const ZID_DIGITS: usize = 32;

/// The key `K` that `key` is made of, where `key` is one an advanced publisher or subscriber on
/// `K` declares or asks with: `K/@adv/<kind>/<zid>/<id>/<metadata>`, or such a key that a `**` ends
/// after any of its chunks. `None` for a key of any other shape. The last `@adv` of the key begins
/// what was added to `K`, whose metadata may be of several chunks.
pub fn base_of_derived_key(key: &str) -> Option<&str> {
    let (base, added) = split_at_added(key)?;
    let mut chunks = split(added, CHUNK);
    for spells in [spells_kind, spells_zid, spells_id] {
        let chunk = chunks.next()?;
        if chunk == EVERY {
            return chunks.next().is_none().then_some(base);
        }
        if !spells(chunk) {
            return None;
        }
    }
    chunks
        .next()
        .filter(|chunk| !chunk.is_empty())
        .map(|_| base)
}

/// A publisher's kind or a subscriber's, or either, as a get of a publisher's cache asks.
fn spells_kind(chunk: &str) -> bool {
    matches!(chunk, KE_ADV_PUB | KE_ADV_SUB | "*")
}

/// The key expression `K` such that `pattern` meets a key derived of a key `K` meets:
/// [`base_of_derived_key`] of a pattern, any of whose chunks may be wild. `None` for one that meets
/// no such key; `@adv` is met by no wildcard, so a pattern that names none is such a one.
pub fn base_of_derived_pattern(pattern: &str) -> Option<&str> {
    let (base, added) = split_at_added(pattern)?;
    let mut chunks = split(added, CHUNK);
    for spells in [spells_kind, spells_zid, spells_id, spells_metadata] {
        let chunk = chunks.next()?;
        if chunk == EVERY {
            break;
        }
        if !spells(chunk) && !crate::keyexpr_match::is_wild(chunk) {
            return None;
        }
    }
    Some(base)
}

/// The two sides of the last `@adv` chunk of `key`: the key it is made of, and what follows the
/// chunk. `None` where either is none.
fn split_at_added(key: &str) -> Option<(&str, &str)> {
    let mut before = key;
    loop {
        let (rest, chunk) = rsplit_once(before, CHUNK)?;
        if chunk == KE_ADV_PREFIX {
            // `before` ends at the `@adv`.
            return Some((rest, key.get(before.len().saturating_add(1)..)?));
        }
        before = rest;
    }
}

fn spells_metadata(chunk: &str) -> bool {
    !chunk.is_empty()
}

fn spells_zid(chunk: &str) -> bool {
    (1..=ZID_DIGITS).contains(&chunk.len()) && chunk.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn spells_id(chunk: &str) -> bool {
    chunk == KE_ADV_UHLC
        || (chunk.bytes().all(|byte| byte.is_ascii_digit()) && chunk.parse::<u32>().is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each key an advanced entity declares or asks with answers the key it is made of: a
    /// publisher's with an id or without, a subscriber's, whatever the metadata, and each pattern
    /// over them; of two `@adv` the last begins it. Turned red by a reader that knows a publisher's
    /// alone, that takes the first `@adv`, or that holds the metadata to one chunk.
    #[test]
    fn a_derived_key_answers_the_key_it_is_made_of() {
        for (key, base) in [
            ("a/b/@adv/pub/2e/7/_", "a/b"),
            (
                "a/@adv/pub/0123456789abcdef0123456789abcdef/4294967295/_",
                "a",
            ),
            ("a/@adv/pub/2e/uhlc/_", "a"),
            ("a/@adv/sub/2e/7/_", "a"),
            ("a/b/@adv/pub/**", "a/b"),
            ("a/@adv/**", "a"),
            ("a/@adv/*/2e/**", "a"),
            ("a/@adv/*/2e/7/**", "a"),
            ("a/@adv/pub/2e/7/room/left", "a"),
            ("a/@adv/pub/1/7/_/@adv/pub/2e/9/_", "a/@adv/pub/1/7/_"),
        ] {
            assert_eq!(base_of_derived_key(key), Some(base), "{key}");
        }
    }

    /// A pattern that meets a derived key answers the key expression it is made of, whichever of its
    /// chunks are wild, and one that meets none answers none. Turned red by a reader that asks each
    /// chunk spelled, or that takes an `@adv` whatever follows it.
    #[test]
    fn a_pattern_over_derived_keys_answers_what_it_is_made_of() {
        for (declared, base) in [
            ("a/b/@adv/pub/2e/7/_", Some("a/b")),
            ("a/b/@adv/sub/2e/uhlc/room/left", Some("a/b")),
            ("a/*/@adv/pub/**", Some("a/*")),
            ("a/@adv/**", Some("a")),
            ("**/@adv/*/2e/7/**", Some("**")),
            ("a/@adv/*/*/*/*", Some("a")),
            ("a/@adv/pub/2e/7", None),
            ("a/@adv/pub", None),
            ("a/@adv", None),
            ("a/@adv/x/**", None),
            ("a/@adv/pub/x/7/_", None),
            ("a/@adv/pub/2e/x/_", None),
            ("a/@adv/pub/2e/7/", None),
            ("@adv/pub/2e/7/_", None),
            ("a/**", None),
        ] {
            assert_eq!(base_of_derived_pattern(declared), base, "{declared}");
        }
    }

    /// A key short of a chunk, of another kind, or whose zid or id is none is made of none.
    /// Turned red by a reader that takes a key for the `@adv` in it alone.
    #[test]
    fn a_key_of_another_shape_is_made_of_none() {
        for key in [
            "",
            "a/b",
            "@adv/pub/2e/7/_",
            "a/@adv",
            "a/@adv/pub",
            "a/@adv/pub/2e/7",
            "a/@adv/pub/2e/7/",
            "a/@adv/other/2e/7/_",
            "a/@adv/pub/**/_",
            "a/@adv/pub/*/7/_",
            "a/@adv/pub//7/_",
            "a/@adv/pub/0123456789abcdef0123456789abcdef0/7/_",
            "a/@adv/pub/2e/*/_",
            "a/@adv/pub/2e/+7/_",
            "a/@adv/pub/2e//_",
            "a/@adv/pub/2e/4294967296/_",
            "a/x@adv/pub/2e/7/_",
        ] {
            assert_eq!(base_of_derived_key(key), None, "{key}");
        }
    }
}
