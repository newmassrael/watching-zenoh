// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The chunks of the keys an advanced publisher or subscriber declares its parts on, and the key
//! such a key is made of.
//!
//! An advanced entity on a key `K` declares its cache's queryable, its token and its heartbeat's
//! publisher on `K/@adv/<kind>/<zid>/<id>/<metadata>`. The session's zid and the entity's id are in
//! it, so no program can list the key ahead: what judges a key by a list judges such a key by `K`
//! ([`base_of_publisher_key`]). The advanced plane writes these keys and reads them back with the
//! chunks named here.

use crate::ascii_split::{rsplit_once, split, AsciiSep};

/// The chunk that begins what an advanced entity adds to its own key (zenoh's `KE_ADV_PREFIX`).
pub const KE_ADV_PREFIX: &str = "@adv";

/// The kind chunk of a publisher's key: `@adv/pub/...`.
pub const KE_ADV_PUB: &str = "pub";

/// The id chunk of a publisher that numbers nothing, in the place of its entity's id: a chunk the
/// publisher writes and the subscriber compares, so it is spelled once.
/// Upstream's is `zenoh-ext/src/advanced_cache.rs` @ `pub(crate) static KE_UHLC: &keyexpr = ke!("uhlc");`.
pub const KE_ADV_UHLC: &str = "uhlc";

const CHUNK: AsciiSep<1> = AsciiSep::of_char('/');

/// The hex digits of the longest zid.
const ZID_DIGITS: usize = 32;

/// The key `K` of the advanced publisher whose own key `key` is,
/// `K/@adv/pub/<zid>/<id>/<metadata>`: `None` for a key of any other shape. The last `@adv` of the
/// key begins what the publisher added to its own, whose metadata may be of several chunks.
pub fn base_of_publisher_key(key: &str) -> Option<&str> {
    let mut before = key;
    let base = loop {
        let (rest, chunk) = rsplit_once(before, CHUNK)?;
        if chunk == KE_ADV_PREFIX {
            break rest;
        }
        before = rest;
    };
    // What follows `base/@adv/`: `before` ends at the `@adv`.
    let added = key.get(before.len().saturating_add(1)..)?;
    let mut chunks = split(added, CHUNK);
    let publisher = chunks.next()? == KE_ADV_PUB;
    let zid = chunks.next()?;
    let id = chunks.next()?;
    let metadata = chunks.next()?;
    (publisher && spells_zid(zid) && spells_id(id) && !metadata.is_empty()).then_some(base)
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

    /// A publisher's key answers the key it is made of, with an id or without, whatever its
    /// metadata, and of two `@adv` the last begins it. Turned red by a reader that takes the first
    /// `@adv`, or that holds the metadata to one chunk.
    #[test]
    fn a_publishers_key_answers_the_key_it_is_made_of() {
        for (key, base) in [
            ("a/b/@adv/pub/2e/7/_", "a/b"),
            (
                "a/@adv/pub/0123456789abcdef0123456789abcdef/4294967295/_",
                "a",
            ),
            ("a/@adv/pub/2e/uhlc/_", "a"),
            ("a/@adv/pub/2e/7/room/left", "a"),
            ("a/@adv/pub/1/7/_/@adv/pub/2e/9/_", "a/@adv/pub/1/7/_"),
        ] {
            assert_eq!(base_of_publisher_key(key), Some(base), "{key}");
        }
    }

    /// A key short of a chunk, of another kind, or whose zid or id is none is no publisher's.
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
            "a/@adv/sub/2e/7/_",
            "a/@adv/pub/*/7/_",
            "a/@adv/pub//7/_",
            "a/@adv/pub/0123456789abcdef0123456789abcdef0/7/_",
            "a/@adv/pub/2e/*/_",
            "a/@adv/pub/2e/+7/_",
            "a/@adv/pub/2e//_",
            "a/@adv/pub/2e/4294967296/_",
            "a/x@adv/pub/2e/7/_",
        ] {
            assert_eq!(base_of_publisher_key(key), None, "{key}");
        }
    }
}
