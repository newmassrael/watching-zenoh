// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where the keys wz puts on the wire that upstream does not are rooted.
//!
//! Every such key lives under one root, [`WZ_EXTENSION_ROOT`]: the documents wz serves and the key
//! a new link's barrier asks about. The root is outside upstream's `@/` admin namespace: a query
//! for upstream's admin space (`@/**`) cannot intersect any key under it, so upstream's answers
//! are the bytes they were before wz added a key. The legs wz adds inside a node's admin space,
//! [`ADMIN_SURFACE_LEG`] and [`ADMIN_LIMITS_LEG`], start with the root as their chunk, so no name
//! upstream gives a leg of its own can be one of them. The root is a key every peer on the network
//! reads, so it is an interface and is spelled in the public namespace of wz's interfaces
//! (`zext`), as the C names and the schema keywords are. The keys are here, and not with the code
//! that serves or asks about them, so that a host that serves one of them without the rest of the
//! admin space (a pico node serving its resource snapshot) names the key from one place and cannot
//! spell it differently from the host that serves the same document through the full admin space.
//! Everything else, a test and a reader included, derives the key from the items here rather than
//! spelling it.

#[cfg(feature = "alloc")]
use alloc::string::String;

/// The root as a literal, so that [`DOCUMENT_SPACE`] is built from the one spelling at compile
/// time.
macro_rules! extension_root {
    () => {
        "zext"
    };
}

/// The root of the keys wz serves that upstream does not. Outside `@/`, so a query for upstream's
/// admin space (`@/**`) cannot intersect any key under it and upstream's answers are the bytes
/// they were before wz added one.
pub const WZ_EXTENSION_ROOT: &str = extension_root!();

/// `zext/@`: the space the documents of every node are keyed in, one chunk per node's zid below
/// it. The `@` chunk is verbatim, as upstream's admin root is: a wildcard never stands for it, so
/// `zext/**` reaches nothing here and a client asks for the `@` space on purpose.
pub const DOCUMENT_SPACE: &str = concat!(extension_root!(), "/@");

/// `zext/surface`: the leg below a node's admin root (`@/<zid>/<whatami>/zext/surface`) where
/// the node describes its own admin space. Inside `@/`, because it describes that space; its
/// first chunk is the root, because upstream registers no handler under it.
pub const ADMIN_SURFACE_LEG: &str = concat!(extension_root!(), "/surface");

/// `zext/limits`: the legs below a node's admin root (`@/<zid>/<whatami>/zext/limits/<plane>`)
/// where a node that routes reports, for each plane of its tables, the limit it holds the plane to,
/// the rows it holds and the rows it refused. Inside `@/`, because the tables are the node's; its
/// first chunk is the root, because upstream bounds no such table and registers no handler under it.
pub const ADMIN_LIMITS_LEG: &str = concat!(extension_root!(), "/limits");

/// `zext/@/<zid>/<document>`: the key of a document of the node `zid_hex`.
#[cfg(feature = "alloc")]
fn document_key(zid_hex: &str, document: &str) -> String {
    let mut key = String::from(DOCUMENT_SPACE);
    key.push('/');
    key.push_str(zid_hex);
    key.push('/');
    key.push_str(document);
    key
}

/// `zext/link/barrier`: the key a new link's barrier asks a liveliness get about. No node declares a
/// token on it, so every node, `zenohd` included, answers the get with its final alone. Outside
/// [`DOCUMENT_SPACE`], so the get reaches no document either.
pub const LINK_BARRIER_KEY: &str = concat!(extension_root!(), "/link/barrier");

/// `@zext/close`: the key a session asks a peer about ahead of a link's Close, to learn that the peer
/// read all before it (`close-confirm`). The question is the peer's transport's and never its
/// program's: the chunk is verbatim, so no wildcard a program declares, `**` among them, stands for it
/// (`commons/zenoh-keyexpr/src/key_expr/intersect/classical.rs` @ `fn chunk_intersect<const STAR_DSL: bool>(`,
/// `vendor/zenoh-pico/include/zenoh-pico/session/keyexpr_match_template.h` @
/// `const char _Z_VERBATIM = '@';`), and a
/// node that has nothing on a key answers a query on it with its Final alone.
pub const CLOSE_KEY: &str = concat!("@", extension_root!(), "/close");

/// The key the capacity report is served at: `zext/@/<zid>/capacity`.
#[cfg(feature = "alloc")]
pub fn capacity_report_key(zid_hex: &str) -> String {
    document_key(zid_hex, "capacity")
}

/// The key the node's resource snapshot is served at: `zext/@/<zid>/snapshot`.
#[cfg(feature = "alloc")]
pub fn snapshot_key(zid_hex: &str) -> String {
    document_key(zid_hex, "snapshot")
}

#[cfg(test)]
mod tests {
    use super::*;

    // The literal is the wire's: a peer that asks for a document spells these bytes, so the test
    // states them rather than deriving them from the items it checks.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_documents_are_keyed_under_the_wz_root_by_the_nodes_zid() {
        assert_eq!(WZ_EXTENSION_ROOT, "zext");
        assert_eq!(DOCUMENT_SPACE, "zext/@");
        assert_eq!(capacity_report_key("a1b2"), "zext/@/a1b2/capacity");
        assert_eq!(snapshot_key("a1b2"), "zext/@/a1b2/snapshot");
        assert!(capacity_report_key("x").starts_with(DOCUMENT_SPACE));
    }

    // Stated as the wire's bytes for the reason above; outside the documents' space, so the
    // barrier's get is answered by no document.
    #[test]
    fn the_link_barrier_key_is_under_the_root_outside_the_documents() {
        assert_eq!(LINK_BARRIER_KEY, "zext/link/barrier");
        assert!(!LINK_BARRIER_KEY.starts_with(DOCUMENT_SPACE));
    }

    // Stated as the wire's bytes; its first chunk is verbatim, which no wildcard stands for.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_close_key_is_a_verbatim_chunk_of_the_root() {
        assert_eq!(CLOSE_KEY, "@zext/close");
        for asked in ["**", "*/close", "**/close", "zext/**", "@*/close", "*/**"] {
            let meets = crate::pubsub::keyexpr_intersects(asked, CLOSE_KEY);
            assert!(!meets, "{asked} meets {CLOSE_KEY}");
        }
    }

    // The leg a consumer asks every node for (`@/*/*/zext/surface`), stated as the wire's bytes.
    #[test]
    fn the_admin_surface_leg_starts_with_the_root() {
        assert_eq!(ADMIN_SURFACE_LEG, "zext/surface");
    }

    // Stated as the wire's bytes, as the surface leg is.
    #[test]
    fn the_admin_limits_leg_starts_with_the_root() {
        assert_eq!(ADMIN_LIMITS_LEG, "zext/limits");
    }
}
