// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where the documents wz serves that upstream does not are keyed.
//!
//! Every such document lives under one root, [`WZ_EXTENSION_ROOT`], outside upstream's `@/`
//! admin namespace: a query for upstream's admin space (`@/**`) cannot intersect any key under
//! it, so upstream's answers are the bytes they were before wz added a document. The root is a
//! key every peer on the network reads, so it is an interface and is spelled in the public
//! namespace of wz's interfaces (`zext`), as the C names and the schema keywords are. The keys are
//! here, and not with the admin space's code, so that a host that serves one of them without
//! the rest of the admin space (a pico node serving its resource snapshot) names the key from
//! one place and cannot spell it differently from the host that serves the same document
//! through the full admin space. Everything else, a test and a reader included, derives the key
//! from the items here rather than spelling it.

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

/// `zext/@/<zid>/<document>`: the key of a document of the node `zid_hex`.
fn document_key(zid_hex: &str, document: &str) -> String {
    let mut key = String::from(DOCUMENT_SPACE);
    key.push('/');
    key.push_str(zid_hex);
    key.push('/');
    key.push_str(document);
    key
}

/// The key the capacity report is served at: `zext/@/<zid>/capacity`.
pub fn capacity_report_key(zid_hex: &str) -> String {
    document_key(zid_hex, "capacity")
}

/// The key the node's resource snapshot is served at: `zext/@/<zid>/snapshot`.
pub fn snapshot_key(zid_hex: &str) -> String {
    document_key(zid_hex, "snapshot")
}

#[cfg(test)]
mod tests {
    use super::*;

    // The literal is the wire's: a peer that asks for a document spells these bytes, so the test
    // states them rather than deriving them from the items it checks.
    #[test]
    fn the_documents_are_keyed_under_the_wz_root_by_the_nodes_zid() {
        assert_eq!(WZ_EXTENSION_ROOT, "zext");
        assert_eq!(DOCUMENT_SPACE, "zext/@");
        assert_eq!(capacity_report_key("a1b2"), "zext/@/a1b2/capacity");
        assert_eq!(snapshot_key("a1b2"), "zext/@/a1b2/snapshot");
        assert!(capacity_report_key("x").starts_with(DOCUMENT_SPACE));
    }
}
